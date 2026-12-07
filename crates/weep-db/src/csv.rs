//! A CSV or TSV file as pages for the grid (`grid.rs`), read tolerantly.
//!
//! The file is read once from start to end ([`Csv::scan`] for bytes in
//! memory, [`CsvFile::open`] for a file, 64 KB at a time): that pass finds
//! the delimiter, counts the records, decides whether the first is a header
//! and which columns hold numbers, and keeps the byte offset of every
//! [`PAGE_ROWS`]th record. A page is then parsed from its own bytes alone.
//! So a file of any size costs one sequential read and 16 bytes of memory
//! per 500 rows; only [`CsvFile`] keeps the text itself out of memory, one
//! page at a time. There is no limit on the file's size here; one record is
//! held whole while it is read, so a file that is a single record (a quote
//! opened and never closed) is read whole.
//!
//! What "tolerant" means, each tested below:
//! - the delimiter is the one of `,` `;` tab `|` that splits the first
//!   records ([`SAMPLE_RECORDS`] within [`SAMPLE_BYTES`]) most evenly into
//!   two fields or more; none does: a comma (a tab for a `.tsv` file), one
//!   column;
//! - a field in quotes may hold the delimiter, line ends and `""` for a
//!   quote; a quote inside an unquoted field is a quote; what follows a
//!   closing quote before the delimiter is kept; a quote never closed ends
//!   with the file;
//! - records end in LF, CRLF or a lone CR; an empty line is no record;
//! - a UTF-8 byte order mark is skipped, and bytes that are not UTF-8 show
//!   as U+FFFD;
//! - rows may be ragged: the columns are as many as the longest record's
//!   fields, and a field a shorter row lacks is `NULL`, not an empty text;
//! - the first record is the header when the file has two records or more
//!   and its fields are all filled, all different and none a number (a
//!   guess: a file of nothing but text with no header is taken to have one;
//!   [`Csv::set_header`] is the user's say). Without a header the columns
//!   are `column1`, `column2`...; a header's empty or missing name likewise;
//! - a column whose filled fields are all numbers gives them as
//!   [`Value::Number`] (the text kept as written), so they sit right; an
//!   empty field there stays an empty text. A number is digits with an
//!   optional sign, fraction and exponent; `007` is a text.

use crate::grid::PAGE_ROWS;
use crate::value::{Column, ResultSet, Value};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// The delimiters tried, in the order that settles a tie.
pub const DELIMITERS: [char; 4] = [',', ';', '\t', '|'];
/// How much of the file's start the delimiter is found in.
pub const SAMPLE_BYTES: usize = 64 * 1024;
pub const SAMPLE_RECORDS: usize = 50;
/// A file is read this much at a time.
const CHUNK_BYTES: usize = 64 * 1024;

/// What the user or the file's name already settles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// The delimiter, when it is not to be found out.
    pub delimiter: Option<char>,
    /// Whether the first record is the header, when it is not to be guessed.
    pub header: Option<bool>,
    /// A `.tsv` file: a tab wins a tie and is the delimiter of one column.
    pub tsv: bool,
}

impl Options {
    /// For a file by its name: `.tsv` and `.tab` prefer the tab.
    pub fn for_path(path: &Path) -> Options {
        Options {
            tsv: matches!(extension(path).as_deref(), Some("tsv" | "tab")),
            ..Options::default()
        }
    }
}

fn extension(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

/// Whether the grid offers to show the file as a table, by its name.
pub fn is_table_file(path: &Path) -> bool {
    matches!(extension(path).as_deref(), Some("csv" | "tsv" | "tab"))
}

/// Whether a field is a number: an optional sign, digits with an optional
/// fraction, an optional exponent; spaces round it do not count. A whole
/// part of several digits starting with 0 (`007`, a code, not a count) is
/// not.
pub fn is_number(field: &str) -> bool {
    let s = field.trim_matches(' ');
    let s = s.strip_prefix(['+', '-']).unwrap_or(s);
    let (mantissa, exponent) = match s.split_once(['e', 'E']) {
        Some((m, e)) => (m, Some(e)),
        None => (s, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(e) = exponent {
        if !digits(e.strip_prefix(['+', '-']).unwrap_or(e)) {
            return false;
        }
    }
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (mantissa, None),
    };
    if whole.len() > 1 && whole.starts_with('0') {
        return false;
    }
    match fraction {
        // `.5` and `5.` are numbers, `.` is not.
        Some(f) => {
            (digits(whole) || whole.is_empty())
                && (digits(f) || f.is_empty())
                && !(whole.is_empty() && f.is_empty())
        }
        None => digits(whole),
    }
}

/// One record's fields: their bytes one after another and where each ends.
#[derive(Default)]
struct Record {
    bytes: Vec<u8>,
    ends: Vec<usize>,
    /// A field was in quotes (so one empty field is still a record).
    quoted: bool,
}

impl Record {
    fn clear(&mut self) {
        self.bytes.clear();
        self.ends.clear();
        self.quoted = false;
    }

    fn len(&self) -> usize {
        self.ends.len()
    }

    fn field(&self, ix: usize) -> &[u8] {
        let start = if ix == 0 { 0 } else { self.ends[ix - 1] };
        &self.bytes[start..self.ends[ix]]
    }

    fn text(&self, ix: usize) -> String {
        String::from_utf8_lossy(self.field(ix)).into_owned()
    }

    /// An empty line.
    fn is_blank(&self) -> bool {
        self.ends.len() == 1 && self.bytes.is_empty() && !self.quoted
    }
}

/// Reads the record starting at `data[0]` into `record`: the bytes it took
/// with its line end, or None when the data ends inside it and more may
/// follow (`eof` false).
fn read_record(data: &[u8], delimiter: u8, eof: bool, record: &mut Record) -> Option<usize> {
    record.clear();
    let mut ix = 0;
    // At a field's first byte.
    let mut start = true;
    let mut quoted = false;
    loop {
        let Some(&byte) = data.get(ix) else {
            if !eof {
                return None;
            }
            record.ends.push(record.bytes.len());
            return Some(ix);
        };
        if quoted {
            if byte != b'"' {
                record.bytes.push(byte);
                ix += 1;
                continue;
            }
            match data.get(ix + 1) {
                Some(b'"') => {
                    record.bytes.push(b'"');
                    ix += 2;
                }
                // The quote may be the first of two.
                None if !eof => return None,
                _ => {
                    quoted = false;
                    ix += 1;
                }
            }
            continue;
        }
        match byte {
            b'"' if start => {
                quoted = true;
                record.quoted = true;
                start = false;
                ix += 1;
            }
            b'\n' => {
                record.ends.push(record.bytes.len());
                return Some(ix + 1);
            }
            b'\r' => {
                let end = match data.get(ix + 1) {
                    Some(b'\n') => ix + 2,
                    Some(_) => ix + 1,
                    None if eof => ix + 1,
                    // A line feed may follow.
                    None => return None,
                };
                record.ends.push(record.bytes.len());
                return Some(end);
            }
            byte if byte == delimiter => {
                record.ends.push(record.bytes.len());
                start = true;
                ix += 1;
            }
            byte => {
                record.bytes.push(byte);
                start = false;
                ix += 1;
            }
        }
    }
}

/// The delimiter that splits the sample's records most evenly into two
/// fields or more: the largest share of records with the commonest field
/// count, then the larger count, then the order of [`DELIMITERS`] (the tab
/// first for a `.tsv`). `whole` says the sample is the whole file, so its
/// last record counts.
pub fn detect_delimiter(sample: &[u8], whole: bool, tsv: bool) -> char {
    let mut candidates = DELIMITERS.to_vec();
    if tsv {
        candidates.retain(|c| *c != '\t');
        candidates.insert(0, '\t');
    }
    let mut best: Option<(char, f64, usize)> = None;
    let mut record = Record::default();
    for candidate in candidates.iter().copied() {
        let mut counts: Vec<usize> = Vec::new();
        let mut at = 0;
        while counts.len() < SAMPLE_RECORDS && at < sample.len() {
            let Some(took) = read_record(&sample[at..], candidate as u8, whole, &mut record) else {
                break;
            };
            at += took;
            if !record.is_blank() {
                counts.push(record.len());
            }
        }
        let Some(mode) = counts
            .iter()
            .copied()
            .max_by_key(|n| (counts.iter().filter(|c| *c == n).count(), *n))
        else {
            continue;
        };
        if mode < 2 {
            continue;
        }
        let share = counts.iter().filter(|c| **c == mode).count() as f64 / counts.len() as f64;
        let better = match best {
            None => true,
            Some((_, s, m)) => share > s || (share == s && mode > m),
        };
        if better {
            best = Some((candidate, share, mode));
        }
    }
    match best {
        Some((delimiter, _, _)) => delimiter,
        None if tsv => '\t',
        None => ',',
    }
}

/// What one pass over a file found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Csv {
    pub delimiter: char,
    /// The first record is the columns' names.
    header: bool,
    /// The first record's fields.
    first: Vec<String>,
    /// Per column over the records after the first: a filled field was
    /// seen, and every filled field was a number.
    filled: Vec<bool>,
    numbers: Vec<bool>,
    /// Records in all, the first among them.
    records: usize,
    /// Where every [`PAGE_ROWS`]th record starts, counted from the first
    /// record (no header) and from the second (a header).
    offsets: [Vec<u64>; 2],
    /// Where the last record ends.
    end: u64,
}

impl Csv {
    /// Reads `bytes`, a whole file's.
    pub fn scan(bytes: &[u8], options: Options) -> Csv {
        // A slice never fails to read.
        Csv::read(bytes, options).unwrap_or_default()
    }

    /// Reads a file from its start to its end, keeping one record at a time.
    pub fn read(mut reader: impl Read, options: Options) -> io::Result<Csv> {
        let mut buffer: Vec<u8> = Vec::new();
        let mut eof = false;
        let mut fill = |buffer: &mut Vec<u8>, eof: &mut bool, upto: usize| -> io::Result<()> {
            let mut chunk = vec![0; CHUNK_BYTES];
            while !*eof && buffer.len() < upto {
                match reader.read(&mut chunk) {
                    Ok(0) => *eof = true,
                    Ok(n) => buffer.extend_from_slice(&chunk[..n]),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(e),
                }
            }
            Ok(())
        };
        fill(&mut buffer, &mut eof, SAMPLE_BYTES)?;
        // Where `buffer` starts in the file.
        let mut base = 0u64;
        if buffer.starts_with(&[0xef, 0xbb, 0xbf]) {
            buffer.drain(..3);
            base = 3;
        }
        let delimiter = options
            .delimiter
            .filter(char::is_ascii)
            .unwrap_or_else(|| detect_delimiter(&buffer, eof, options.tsv));
        let mut csv = Csv {
            delimiter,
            end: base,
            ..Csv::default()
        };
        let mut record = Record::default();
        loop {
            let mut at = 0;
            while at < buffer.len() {
                let Some(took) = read_record(&buffer[at..], delimiter as u8, eof, &mut record)
                else {
                    break;
                };
                if !record.is_blank() {
                    csv.add(base + at as u64, &record);
                    csv.end = base + (at + took) as u64;
                }
                at += took;
            }
            buffer.drain(..at);
            base += at as u64;
            if eof {
                break;
            }
            let want = buffer.len() + CHUNK_BYTES;
            fill(&mut buffer, &mut eof, want)?;
        }
        csv.header = options.header.unwrap_or_else(|| csv.looks_like_header());
        Ok(csv)
    }

    fn add(&mut self, offset: u64, record: &Record) {
        let ix = self.records;
        self.records += 1;
        if ix % PAGE_ROWS == 0 {
            self.offsets[0].push(offset);
        }
        if ix % PAGE_ROWS == 1 {
            self.offsets[1].push(offset);
        }
        if ix == 0 {
            self.first = (0..record.len()).map(|i| record.text(i)).collect();
            return;
        }
        if record.len() > self.filled.len() {
            self.filled.resize(record.len(), false);
            self.numbers.resize(record.len(), true);
        }
        for col in 0..record.len() {
            let field = record.field(col);
            if field.is_empty() {
                continue;
            }
            self.filled[col] = true;
            if self.numbers[col] {
                // A number is short; the cap spares a megabyte field the
                // check.
                self.numbers[col] =
                    field.len() <= 64 && std::str::from_utf8(field).is_ok_and(is_number);
            }
        }
    }

    /// The guess: two records or more, and the first's fields all filled,
    /// all different and none a number.
    fn looks_like_header(&self) -> bool {
        self.records >= 2
            && !self.first.is_empty()
            && self.first.iter().enumerate().all(|(ix, name)| {
                !name.trim().is_empty() && !is_number(name) && !self.first[..ix].contains(name)
            })
    }

    pub fn has_header(&self) -> bool {
        self.header
    }

    /// The user's say on the first record: the names or a row.
    pub fn set_header(&mut self, header: bool) {
        self.header = header;
    }

    /// Rows of data: the records but the header.
    pub fn rows(&self) -> usize {
        self.records - usize::from(self.header && self.records > 0)
    }

    /// Pages of [`PAGE_ROWS`]; an empty file has one, empty.
    pub fn pages(&self) -> usize {
        self.rows().div_ceil(PAGE_ROWS).max(1)
    }

    fn column_count(&self) -> usize {
        self.first.len().max(self.filled.len())
    }

    /// Whether a column's fields are numbers, the first record among them
    /// when it is a row.
    fn is_numeric(&self, col: usize) -> bool {
        let rest = self.numbers.get(col).copied().unwrap_or(true);
        let rest_filled = self.filled.get(col).copied().unwrap_or(false);
        if self.header {
            return rest && rest_filled;
        }
        match self.first.get(col).filter(|f| !f.is_empty()) {
            Some(first) => rest && is_number(first),
            None => rest && rest_filled,
        }
    }

    /// The columns: the header's names, `columnN` where it has none or
    /// there is no header. A CSV file names no types.
    pub fn columns(&self) -> Vec<Column> {
        (0..self.column_count())
            .map(|col| {
                let name = match self.first.get(col).filter(|_| self.header) {
                    Some(name) if !name.trim().is_empty() => name.clone(),
                    _ => format!("column{}", col + 1),
                };
                Column {
                    name,
                    ..Column::default()
                }
            })
            .collect()
    }

    /// The bytes page `page` (from 0) is parsed from.
    pub fn page_bytes(&self, page: usize) -> Range<u64> {
        let offsets = &self.offsets[usize::from(self.header)];
        let start = offsets.get(page).copied().unwrap_or(self.end);
        let end = offsets.get(page + 1).copied().unwrap_or(self.end);
        start..end
    }

    /// Page `page` from its bytes (`page_bytes` of the file).
    pub fn parse_page(&self, page: usize, bytes: &[u8]) -> ResultSet {
        let numeric: Vec<bool> = (0..self.column_count())
            .map(|col| self.is_numeric(col))
            .collect();
        let mut rows = Vec::new();
        let mut record = Record::default();
        let mut at = 0;
        while at < bytes.len() && rows.len() < PAGE_ROWS {
            let Some(took) = read_record(&bytes[at..], self.delimiter as u8, true, &mut record)
            else {
                break;
            };
            at += took;
            if record.is_blank() {
                continue;
            }
            rows.push(
                (0..record.len())
                    .map(|col| {
                        let text = record.text(col);
                        match numeric.get(col) == Some(&true) && is_number(&text) {
                            true => Value::Number(text.trim_matches(' ').to_string()),
                            false => Value::Text(text),
                        }
                    })
                    .collect(),
            );
        }
        ResultSet {
            columns: self.columns(),
            rows,
            more: page + 1 < self.pages(),
        }
    }

    /// Page `page` of a file held in memory (the bytes `scan` read).
    pub fn page(&self, page: usize, bytes: &[u8]) -> ResultSet {
        let range = self.page_bytes(page);
        let (start, end) = (range.start as usize, range.end as usize);
        self.parse_page(page, bytes.get(start..end).unwrap_or_default())
    }
}

/// A CSV file on disk, a page of it in memory at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CsvFile {
    pub path: PathBuf,
    pub csv: Csv,
}

impl CsvFile {
    /// Reads the file through once (`Csv::read`).
    pub fn open(path: &Path, options: Options) -> io::Result<CsvFile> {
        let csv = Csv::read(File::open(path)?, options)?;
        Ok(CsvFile {
            path: path.to_path_buf(),
            csv,
        })
    }

    /// Reads page `page` from the file. A file changed since `open` gives
    /// what its bytes at the old offsets parse as: open it again.
    pub fn page(&self, page: usize) -> io::Result<ResultSet> {
        let range = self.csv.page_bytes(page);
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(range.start))?;
        let mut bytes = Vec::new();
        file.take(range.end - range.start).read_to_end(&mut bytes)?;
        Ok(self.csv.parse_page(page, &bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{Cell, Grid};

    fn scan(text: &str) -> (Csv, ResultSet) {
        let csv = Csv::scan(text.as_bytes(), Options::default());
        let page = csv.page(0, text.as_bytes());
        (csv, page)
    }

    fn names(result: &ResultSet) -> Vec<&str> {
        result.columns.iter().map(|c| c.name.as_str()).collect()
    }

    fn text(s: &str) -> Value {
        Value::Text(s.into())
    }

    fn number(s: &str) -> Value {
        Value::Number(s.into())
    }

    #[test]
    fn a_plain_file_with_a_header() {
        let (csv, page) = scan("id,name,city\n1,alice,Paris\n2,bob,Rome\n");
        assert_eq!(csv.delimiter, ',');
        assert!(csv.has_header());
        assert_eq!(csv.rows(), 2);
        assert_eq!(names(&page), ["id", "name", "city"]);
        assert_eq!(
            page.rows,
            [
                vec![number("1"), text("alice"), text("Paris")],
                vec![number("2"), text("bob"), text("Rome")],
            ]
        );
        assert!(!page.more);
        assert!(page.columns.iter().all(|c| c.type_name.is_empty()));
    }

    #[test]
    fn the_delimiter_is_found() {
        assert_eq!(scan("a;b;c\n1;2;3\n").0.delimiter, ';');
        assert_eq!(scan("a\tb\n1\t2\n").0.delimiter, '\t');
        assert_eq!(scan("a|b|c\n1|2|3\n").0.delimiter, '|');
        // Commas inside semicolon-separated fields (decimal commas).
        assert_eq!(scan("name;price\nx;1,5\ny;2,25\nz;3\n").0.delimiter, ';');
        // A delimiter inside quotes does not count.
        assert_eq!(scan("a;b\n\"x,y,z\";1\n\"p,q\";2\n").0.delimiter, ';');
        // One column: a comma, or a tab for a .tsv file.
        assert_eq!(scan("alpha\nbeta\n").0.delimiter, ',');
        assert_eq!(detect_delimiter(b"alpha\nbeta\n", true, true), '\t');
        // A tie goes by the order, the tab first for a .tsv.
        assert_eq!(detect_delimiter(b"a,b\tc\n1,2\t3\n", true, false), ',');
        assert_eq!(detect_delimiter(b"a,b\tc\n1,2\t3\n", true, true), '\t');
        // The sample's cut-off last record does not count.
        assert_eq!(detect_delimiter(b"a;b\n1;2\n3,4,5,6", false, false), ';');
        // The user's delimiter is taken as given.
        let options = Options {
            delimiter: Some('|'),
            ..Options::default()
        };
        assert_eq!(Csv::scan(b"a,b|c\n", options).delimiter, '|');
        assert!(Options::for_path(Path::new("x/data.TSV")).tsv);
        assert!(!Options::for_path(Path::new("data.csv")).tsv);
        assert!(is_table_file(Path::new("a.csv")) && is_table_file(Path::new("a.tsv")));
        assert!(!is_table_file(Path::new("a.txt")) && !is_table_file(Path::new("csv")));
    }

    #[test]
    fn quotes_hold_delimiters_line_ends_and_quotes() {
        let (csv, page) = scan("a,b\n\"x,y\",\"two\nlines\"\n\"say \"\"hi\"\"\",\"\"\n");
        assert_eq!(csv.rows(), 2);
        assert_eq!(
            page.rows,
            [
                vec![text("x,y"), text("two\nlines")],
                vec![text("say \"hi\""), text("")],
            ]
        );
    }

    #[test]
    fn stray_quotes_are_kept() {
        // Inside an unquoted field, and after a closing quote.
        let (_, page) = scan("a,b\n5\" disk,\"big\" one\nit's,\"un\"\"closed\n");
        assert_eq!(page.rows[0], [text("5\" disk"), text("big one")]);
        // Never closed: to the file's end.
        assert_eq!(page.rows[1], [text("it's"), text("un\"closed\n")]);
    }

    #[test]
    fn line_ends_of_every_kind_and_no_empty_records() {
        let (csv, page) = scan("a,b\r\n1,2\r\n\r\n3,4\r5,6\n\n\n7,8");
        assert_eq!(csv.rows(), 4);
        assert_eq!(
            page.rows,
            [
                vec![number("1"), number("2")],
                vec![number("3"), number("4")],
                vec![number("5"), number("6")],
                vec![number("7"), number("8")],
            ]
        );
        // A quoted empty field alone is a record.
        let (csv, page) = scan("a\n\"\"\nx\n");
        assert_eq!(csv.rows(), 2);
        assert_eq!(page.rows[0], [text("")]);
    }

    #[test]
    fn a_byte_order_mark_is_skipped() {
        let (_, page) = scan("\u{feff}id,name\n1,x\n");
        assert_eq!(names(&page), ["id", "name"]);
        assert_eq!(page.rows, [vec![number("1"), text("x")]]);
    }

    #[test]
    fn bytes_that_are_not_utf8_show_as_such() {
        let bytes = b"name,n\ncaf\xe9,1\n";
        let csv = Csv::scan(bytes, Options::default());
        assert_eq!(csv.page(0, bytes).rows[0][0], text("caf\u{fffd}"));
    }

    #[test]
    fn ragged_rows_keep_every_field() {
        let (_, page) = scan("a,b\n1\n1,2,3,4\n1,2\n");
        assert_eq!(names(&page), ["a", "b", "column3", "column4"]);
        let grid = Grid::new(page, 0, None);
        // A field the row lacks is NULL; one it has is not.
        assert_eq!(grid.value(Cell { row: 0, col: 1 }), Some(&Value::Null));
        assert_eq!(grid.value(Cell { row: 1, col: 3 }), Some(&number("4")));
        assert_eq!(grid.value(Cell { row: 2, col: 3 }), Some(&Value::Null));
    }

    #[test]
    fn the_header_is_guessed() {
        // Numbers in the first record: a row.
        let (csv, page) = scan("1,2\n3,4\n");
        assert!(!csv.has_header());
        assert_eq!(names(&page), ["column1", "column2"]);
        assert_eq!(page.rows.len(), 2);
        // An empty name, or the same name twice: a row.
        assert!(!scan("a,,c\n1,2,3\n").0.has_header());
        assert!(!scan("a,a\n1,2\n").0.has_header());
        // One record: a row.
        let (csv, page) = scan("a,b\n");
        assert!(!csv.has_header());
        assert_eq!(page.rows, [vec![text("a"), text("b")]]);
        // Nothing but text: taken for a header.
        assert!(scan("name,city\nalice,Paris\n").0.has_header());
        // An empty file.
        let (csv, page) = scan("");
        assert_eq!((csv.rows(), csv.pages()), (0, 1));
        assert!(page.columns.is_empty() && page.rows.is_empty() && !page.more);
    }

    #[test]
    fn the_user_decides_the_header() {
        let source = "name,score\nalice,10\nbob,7\n";
        let mut csv = Csv::scan(source.as_bytes(), Options::default());
        assert!(csv.has_header());
        csv.set_header(false);
        let page = csv.page(0, source.as_bytes());
        assert_eq!(names(&page), ["column1", "column2"]);
        assert_eq!(page.rows.len(), 3);
        // With "score" among its fields the second column is text.
        assert_eq!(page.rows[1], [text("alice"), text("10")]);
        csv.set_header(true);
        assert_eq!(
            csv.page(0, source.as_bytes()).rows[0],
            [text("alice"), number("10")]
        );
        // Asked for from the start.
        let options = Options {
            header: Some(true),
            ..Options::default()
        };
        let csv = Csv::scan(b"1,2\n3,4\n", options);
        assert_eq!(names(&csv.page(0, b"1,2\n3,4\n")), ["1", "2"]);
    }

    #[test]
    fn numbers_are_told_from_texts() {
        for yes in [
            "0", "42", "-7", "+3", "1.5", ".5", "5.", "1e9", "-2.5E-3", " 12 ", "0.25",
        ] {
            assert!(is_number(yes), "{yes}");
        }
        for no in [
            "", " ", "abc", "007", "1,5", "1.2.3", "--1", "e5", "1e", ".", "0x1f", "12a", "NaN",
            "1 000", "-",
        ] {
            assert!(!is_number(no), "{no}");
        }
        // One text in a column makes the column text; an empty field does not.
        let (_, page) = scan("a,b,c\n1,1,007\n,x,008\n3,3,009\n");
        assert_eq!(page.rows[0], [number("1"), text("1"), text("007")]);
        assert_eq!(page.rows[1], [text(""), text("x"), text("008")]);
        // The spaces round a number are left out of it.
        let (_, page) = scan("a,b\n 1,x\n2 ,y\n");
        assert_eq!(page.rows[0][0], number("1"));
    }

    fn big(rows: usize) -> String {
        let mut text = String::from("id,name,note\r\n");
        for ix in 0..rows {
            text.push_str(&format!("{ix},name {ix},\"note, {ix}\nsecond line\"\r\n"));
        }
        text
    }

    #[test]
    fn pages_are_parsed_from_their_own_bytes() {
        let source = big(1234);
        let csv = Csv::scan(source.as_bytes(), Options::default());
        assert_eq!((csv.rows(), csv.pages()), (1234, 3));
        let first = csv.page(0, source.as_bytes());
        assert_eq!(first.rows.len(), PAGE_ROWS);
        assert!(first.more);
        assert_eq!(first.rows[0][0], number("0"));
        let second = csv.page(1, source.as_bytes());
        assert_eq!(second.rows[0][0], number("500"));
        assert_eq!(second.rows[499][1], text("name 999"));
        let last = csv.page(2, source.as_bytes());
        assert_eq!(last.rows.len(), 234);
        assert!(!last.more);
        assert_eq!(last.rows[233][2], text("note, 1233\nsecond line"));
        // Past the end: nothing.
        assert!(csv.page(3, source.as_bytes()).rows.is_empty());
        // A page's bytes are a small part of the file.
        let range = csv.page_bytes(1);
        assert!(range.start > 0 && (range.end - range.start) < source.len() as u64 / 2);
        // Without a header every page starts a record earlier.
        let mut plain = csv.clone();
        plain.set_header(false);
        assert_eq!(plain.rows(), 1235);
        assert_eq!(plain.page(1, source.as_bytes()).rows[0][0], text("499"));
    }

    #[test]
    fn exactly_full_pages_have_no_page_after() {
        let source = big(1000);
        let csv = Csv::scan(source.as_bytes(), Options::default());
        assert_eq!(csv.pages(), 2);
        assert!(csv.page(0, source.as_bytes()).more);
        assert!(!csv.page(1, source.as_bytes()).more);
    }

    /// A reader that hands out a few bytes at a time, so every record,
    /// quote pair and CRLF is cut somewhere.
    struct Drip<'a>(&'a [u8], usize);

    impl Read for Drip<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.1.min(buf.len()).min(self.0.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    #[test]
    fn a_file_read_in_pieces_is_the_same_file() {
        // Larger than the sample and the chunk, so records span reads.
        let source = format!("\u{feff}{}", big(6000));
        assert!(source.len() > 3 * CHUNK_BYTES);
        let whole = Csv::scan(source.as_bytes(), Options::default());
        for step in [1usize << 16, 4099, 7] {
            let dripped = Csv::read(Drip(source.as_bytes(), step), Options::default()).unwrap();
            assert_eq!(dripped, whole, "step {step}");
        }
        assert_eq!(whole.rows(), 6000);
        assert_eq!(
            whole.page(11, source.as_bytes()).rows[499][0],
            number("5999")
        );
    }

    #[test]
    fn a_file_on_disk_is_read_a_page_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.tsv");
        let mut source = String::from("id\tword\n");
        for ix in 0..100_000 {
            source.push_str(&format!("{ix}\tw{ix}\n"));
        }
        std::fs::write(&path, &source).unwrap();
        let file = CsvFile::open(&path, Options::for_path(&path)).unwrap();
        assert_eq!(file.csv.delimiter, '\t');
        assert_eq!((file.csv.rows(), file.csv.pages()), (100_000, 200));
        let last = file.page(199).unwrap();
        assert_eq!(last.rows.len(), PAGE_ROWS);
        assert_eq!(last.rows[499], [number("99999"), text("w99999")]);
        assert!(!last.more);
        let grid = Grid::new(last, 199, Some(file.csv.rows()));
        assert_eq!(grid.paging.label(), "99,501–100,000 of 100,000");
        assert_eq!(grid.row_number(499), 100_000);
        assert!(CsvFile::open(&dir.path().join("none.csv"), Options::default()).is_err());
    }

    #[test]
    fn what_the_grid_exports_reads_back_the_same() {
        let (_, page) = scan("a,b\n\"x,y\",\"two\r\nlines\"\n\"say \"\"hi\"\"\", padded \n");
        let rows = page.rows.clone();
        let exported = Grid::new(page, 0, None).export_csv(None);
        let (_, again) = scan(&exported);
        assert_eq!(again.rows, rows);
        assert_eq!(names(&again), ["a", "b"]);
    }
}
