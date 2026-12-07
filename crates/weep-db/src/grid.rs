//! The data grid as data: a page of a result (or of a CSV file, `csv.rs`)
//! with what each cell shows, the columns' widths, a selection, the copy
//! and the export of it, a sort of the loaded page and where the page is in
//! the whole. Read-only: nothing here changes a value.
//!
//! What a cell shows ([`cell_text`]):
//! - `NULL` is the word `NULL` with [`Kind::Null`], which the view draws
//!   dim; an empty string is an empty cell, so the two never look alike;
//! - numbers ([`Kind::Number`]) are right-aligned, everything else left;
//! - a text is one line: a line end shows as `↵` (`\r\n` as one), a tab as
//!   `⇥`, any other control character as its Unicode control picture
//!   (`␀`, `␛`), and past [`CELL_MAX_CHARS`] it is cut with `…`;
//! - bytes show as `\x` and the hex of the first [`BYTES_SHOWN`], then `…`
//!   and their count.
//!
//! A cell whose text is not its whole value says so (`whole`), and the view
//! shows the value itself ([`Grid::full_text`]) beside the grid.
//!
//! The sort is of the loaded page only, done here and not by the database:
//! [`Grid::sort_note`] gives the words that say so, and a sorted row keeps
//! the number it had, so the numbers show the page was shuffled.
//!
//! Lengths in the layout functions at the end are in any one unit (the view
//! passes pixels); widths of columns are kept in characters of a monospace
//! font, which is what the view draws cells in.

use crate::value::{Column, ResultSet, Value};
use std::cmp::Ordering;
use std::ops::Range;

/// Rows a page holds (`docs/roadmap.md`, the databases pack, step 6).
pub const PAGE_ROWS: usize = 500;
/// A cell's text is cut past this many characters.
pub const CELL_MAX_CHARS: usize = 200;
/// Bytes a cell shows of a blob.
pub const BYTES_SHOWN: usize = 16;
/// A column's width from its content, in characters, stays within these.
pub const COLUMN_MIN_CHARS: usize = 4;
pub const COLUMN_MAX_CHARS: usize = 40;
/// A dragged column's width stays within these.
pub const RESIZE_MIN_CHARS: usize = 2;
pub const RESIZE_MAX_CHARS: usize = 400;
/// The full value shown beside the grid is cut past this many characters.
pub const DETAIL_MAX_CHARS: usize = 4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
}

/// What a cell holds, for its colour and side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Null,
    Bool,
    Number,
    Text,
    Bytes,
}

impl Kind {
    pub fn align(self) -> Align {
        match self {
            Kind::Number => Align::Right,
            _ => Align::Left,
        }
    }
}

/// A cell as shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellText {
    pub text: String,
    pub kind: Kind,
    /// The text is the whole value, nothing cut and nothing replaced.
    pub whole: bool,
}

/// One line for a text: line ends, tabs and control characters made visible,
/// cut at `max` characters. The flag is false when anything was replaced or
/// cut.
fn one_line(text: &str, max: usize) -> (String, bool) {
    let mut out = String::new();
    let mut whole = true;
    let mut count = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if count == max {
            out.push('…');
            return (out, false);
        }
        count += 1;
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('↵');
                whole = false;
            }
            '\n' => {
                out.push('↵');
                whole = false;
            }
            '\t' => {
                out.push('⇥');
                whole = false;
            }
            c if (c as u32) < 0x20 => {
                out.push(char::from_u32(0x2400 + c as u32).unwrap_or('�'));
                whole = false;
            }
            '\u{7f}' => {
                out.push('␡');
                whole = false;
            }
            c => out.push(c),
        }
    }
    (out, whole)
}

/// What a cell shows of `value`.
pub fn cell_text(value: &Value) -> CellText {
    match value {
        Value::Null => CellText {
            text: "NULL".into(),
            kind: Kind::Null,
            whole: true,
        },
        Value::Bool(_) => CellText {
            text: value.to_string(),
            kind: Kind::Bool,
            whole: true,
        },
        Value::Int(_) | Value::Float(_) | Value::Number(_) => {
            let (text, whole) = one_line(&value.to_string(), CELL_MAX_CHARS);
            CellText {
                text,
                kind: Kind::Number,
                whole,
            }
        }
        Value::Text(text) | Value::Other(text) => {
            let (text, whole) = one_line(text, CELL_MAX_CHARS);
            CellText {
                text,
                kind: Kind::Text,
                whole,
            }
        }
        Value::Bytes(bytes) => {
            let mut text = String::from("\\x");
            for byte in bytes.iter().take(BYTES_SHOWN) {
                text.push_str(&format!("{byte:02x}"));
            }
            let whole = bytes.len() <= BYTES_SHOWN;
            if !whole {
                text.push_str(&format!("… ({} bytes)", bytes.len()));
            }
            CellText {
                text,
                kind: Kind::Bytes,
                whole,
            }
        }
    }
}

/// A column's width in characters from its header (the name, and the type
/// under or beside it) and its cells' texts, within the bounds.
pub fn column_chars(header: usize, cells: impl Iterator<Item = usize>) -> usize {
    cells
        .fold(header, usize::max)
        .clamp(COLUMN_MIN_CHARS, COLUMN_MAX_CHARS)
}

/// A column's width after a drag by `delta` characters.
pub fn resized(width: usize, delta: isize) -> usize {
    (width as isize + delta).clamp(RESIZE_MIN_CHARS as isize, RESIZE_MAX_CHARS as isize) as usize
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Cell {
    pub row: usize,
    pub col: usize,
}

/// What a selection is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Span {
    /// The rectangle between the anchor and the head.
    #[default]
    Cells,
    /// The whole rows between them.
    Rows,
    /// The whole columns between them.
    Columns,
    All,
}

/// A selection: from `anchor` to `head`, the head being the current cell
/// (the one the keys move and the detail area shows).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Cell,
    pub head: Cell,
    pub span: Span,
}

/// A selection's cells: rows and columns as shown (a sorted page's order).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rect {
    pub rows: Range<usize>,
    pub cols: Range<usize>,
}

impl Rect {
    pub fn contains(&self, cell: Cell) -> bool {
        self.rows.contains(&cell.row) && self.cols.contains(&cell.col)
    }

    pub fn is_one_cell(&self) -> bool {
        self.rows.len() == 1 && self.cols.len() == 1
    }
}

/// A key's move of the current cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    /// The row's first and last cell (Home, End).
    RowStart,
    RowEnd,
    /// The column's first and last cell.
    ColumnStart,
    ColumnEnd,
    /// The page's first and last cell (Ctrl+Home, Ctrl+End).
    First,
    Last,
    /// As many rows as the view shows.
    PageUp(usize),
    PageDown(usize),
}

impl Selection {
    pub fn at(cell: Cell) -> Selection {
        Selection {
            anchor: cell,
            head: cell,
            span: Span::Cells,
        }
    }

    /// The whole rows from `anchor` to `head` (a click and a drag on the
    /// row numbers).
    pub fn rows(anchor: usize, head: usize) -> Selection {
        Selection {
            anchor: Cell {
                row: anchor,
                col: 0,
            },
            head: Cell { row: head, col: 0 },
            span: Span::Rows,
        }
    }

    /// The whole columns from `anchor` to `head`.
    pub fn columns(anchor: usize, head: usize) -> Selection {
        Selection {
            anchor: Cell {
                row: 0,
                col: anchor,
            },
            head: Cell { row: 0, col: head },
            span: Span::Columns,
        }
    }

    pub fn all() -> Selection {
        Selection {
            span: Span::All,
            ..Selection::default()
        }
    }

    /// The selection kept inside a grid of `rows` by `cols`.
    pub fn clamped(mut self, rows: usize, cols: usize) -> Selection {
        let fit = |cell: Cell| Cell {
            row: cell.row.min(rows.saturating_sub(1)),
            col: cell.col.min(cols.saturating_sub(1)),
        };
        self.anchor = fit(self.anchor);
        self.head = fit(self.head);
        self
    }

    /// The cells selected in a grid of `rows` by `cols`; empty in an empty
    /// grid.
    pub fn rect(&self, rows: usize, cols: usize) -> Rect {
        if rows == 0 || cols == 0 {
            // A result of no rows still has columns to select and copy the
            // names of; nothing else.
            return Rect {
                rows: 0..0,
                cols: 0..0,
            };
        }
        let s = self.clamped(rows, cols);
        let between = |a: usize, b: usize| a.min(b)..a.max(b) + 1;
        match self.span {
            Span::Cells => Rect {
                rows: between(s.anchor.row, s.head.row),
                cols: between(s.anchor.col, s.head.col),
            },
            Span::Rows => Rect {
                rows: between(s.anchor.row, s.head.row),
                cols: 0..cols,
            },
            Span::Columns => Rect {
                rows: 0..rows,
                cols: between(s.anchor.col, s.head.col),
            },
            Span::All => Rect {
                rows: 0..rows,
                cols: 0..cols,
            },
        }
    }

    /// The selection after a key. Without `extend` it becomes the one cell
    /// the head moved to; with it the anchor stays and the span is kept
    /// (whole rows grow by rows, whole columns by columns), a selection of
    /// everything becoming cells from the first.
    pub fn moved(&self, mv: Move, extend: bool, rows: usize, cols: usize) -> Selection {
        if rows == 0 || cols == 0 {
            return *self;
        }
        let s = self.clamped(rows, cols);
        let (last_row, last_col) = (rows - 1, cols - 1);
        let Cell { mut row, mut col } = s.head;
        match mv {
            Move::Left => col = col.saturating_sub(1),
            Move::Right => col = (col + 1).min(last_col),
            Move::Up => row = row.saturating_sub(1),
            Move::Down => row = (row + 1).min(last_row),
            Move::RowStart => col = 0,
            Move::RowEnd => col = last_col,
            Move::ColumnStart => row = 0,
            Move::ColumnEnd => row = last_row,
            Move::First => (row, col) = (0, 0),
            Move::Last => (row, col) = (last_row, last_col),
            Move::PageUp(n) => row = row.saturating_sub(n.max(1)),
            Move::PageDown(n) => row = (row + n.max(1)).min(last_row),
        }
        let head = Cell { row, col };
        if !extend {
            return Selection::at(head);
        }
        match s.span {
            Span::All => Selection {
                anchor: Cell::default(),
                head,
                span: Span::Cells,
            },
            span => Selection {
                anchor: s.anchor,
                head,
                span,
            },
        }
    }

    /// A drag or a Shift+click to `cell`: the anchor stays.
    pub fn extended_to(&self, cell: Cell) -> Selection {
        Selection {
            anchor: self.anchor,
            head: cell,
            span: match self.span {
                Span::All => Span::Cells,
                span => span,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Ascending,
    Descending,
}

/// The order of two values in an ascending sort: `NULL` first, then
/// booleans, numbers by value, texts char by char (so case-sensitive and
/// not by locale), bytes.
pub fn compare(a: &Value, b: &Value) -> Ordering {
    fn rank(value: &Value) -> u8 {
        match value {
            Value::Null => 0,
            Value::Bool(_) => 1,
            Value::Int(_) | Value::Float(_) | Value::Number(_) => 2,
            Value::Text(_) | Value::Other(_) => 3,
            Value::Bytes(_) => 4,
        }
    }
    fn number(value: &Value) -> Option<f64> {
        match value {
            Value::Int(n) => Some(*n as f64),
            Value::Float(n) => Some(*n),
            Value::Number(text) => text.trim().parse().ok(),
            _ => None,
        }
    }
    match (a, b) {
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        // Two integers exactly, not through a float.
        (Value::Int(a), Value::Int(b)) => a.cmp(b),
        (Value::Bytes(a), Value::Bytes(b)) => a.cmp(b),
        _ if rank(a) == 2 && rank(b) == 2 => match (number(a), number(b)) {
            (Some(x), Some(y)) => x
                .partial_cmp(&y)
                // A NaN after every number.
                .unwrap_or_else(|| x.is_nan().cmp(&y.is_nan())),
            _ => a.to_string().cmp(&b.to_string()),
        },
        _ if rank(a) == 3 && rank(b) == 3 => a.to_string().cmp(&b.to_string()),
        _ => rank(a).cmp(&rank(b)),
    }
}

/// Where a page is in the whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Paging {
    /// The page, from 0.
    pub page: usize,
    /// Rows a full page holds.
    pub size: usize,
    /// Rows on this page.
    pub rows: usize,
    /// There are rows after this page.
    pub more: bool,
    /// Rows in all, where that is known (a CSV file's; a statement's is
    /// not, short of running it to its end).
    pub total: Option<usize>,
}

impl Paging {
    /// The number of the page's first row, from 1.
    pub fn first_row(&self) -> usize {
        self.page * self.size + 1
    }

    pub fn has_previous(&self) -> bool {
        self.page > 0
    }

    pub fn has_next(&self) -> bool {
        self.more
    }

    /// The last page, where the total is known.
    pub fn last_page(&self) -> Option<usize> {
        self.total
            .map(|total| total.saturating_sub(1) / self.size.max(1))
    }

    /// The rows shown, for the paging controls: `1–500 of 100,000`, with
    /// the total unknown `501–1,000+` while there are more and `501–730`
    /// on the last page; `0 rows` for none.
    pub fn label(&self) -> String {
        if self.rows == 0 {
            return match self.total {
                Some(0) | None if self.page == 0 => "0 rows".into(),
                _ => format!("no rows from {}", thousands(self.first_row())),
            };
        }
        let first = self.first_row();
        let last = first + self.rows - 1;
        let range = format!("{}–{}", thousands(first), thousands(last));
        match self.total {
            Some(total) => format!("{range} of {}", thousands(total)),
            None if self.more => format!("{range}+"),
            None => range,
        }
    }
}

/// A count with a comma between each three digits.
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (ix, c) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A page of a result, as the grid shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
    /// Each column's width in characters.
    widths: Vec<usize>,
    /// The columns whose width the user set (a drag).
    sized: Vec<bool>,
    /// The rows in shown order: indexes into `rows`.
    order: Vec<usize>,
    sort: Option<(usize, Direction)>,
    pub paging: Paging,
}

impl Grid {
    /// Page `page` (from 0) of a result fetched [`PAGE_ROWS`] at a time.
    pub fn new(result: ResultSet, page: usize, total: Option<usize>) -> Grid {
        Grid::paged(result, page, PAGE_ROWS, total)
    }

    /// Page `page` of a result fetched `size` rows at a time. A row shorter
    /// than the columns is filled with `NULL`; what a row has past them is
    /// dropped.
    pub fn paged(result: ResultSet, page: usize, size: usize, total: Option<usize>) -> Grid {
        let ResultSet {
            columns,
            mut rows,
            more,
        } = result;
        for row in &mut rows {
            row.resize(columns.len(), Value::Null);
        }
        let mut grid = Grid {
            paging: Paging {
                page,
                size,
                rows: rows.len(),
                more,
                total,
            },
            order: (0..rows.len()).collect(),
            widths: Vec::new(),
            sized: vec![false; columns.len()],
            sort: None,
            columns,
            rows,
        };
        grid.widths = (0..grid.columns.len())
            .map(|col| grid.content_chars(col))
            .collect();
        grid
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn column_count(&self) -> usize {
        self.columns.len()
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The value at a shown row and column.
    pub fn value(&self, cell: Cell) -> Option<&Value> {
        self.rows.get(*self.order.get(cell.row)?)?.get(cell.col)
    }

    /// The row's place among the rows as they came (the page's, then those
    /// added), of a shown row: what the edits are kept by.
    pub fn source_row(&self, row: usize) -> Option<usize> {
        self.order.get(row).copied()
    }

    /// The shown row of a row's place among the rows as they came.
    pub fn shown_row(&self, source: usize) -> Option<usize> {
        self.order.iter().position(|ix| *ix == source)
    }

    /// The rows as they came, the page's own and those added.
    pub fn source_rows(&self) -> &[Vec<Value>] {
        &self.rows
    }

    /// The rows of the page itself, without those added.
    pub fn page_rows(&self) -> &[Vec<Value>] {
        &self.rows[..self.paging.rows.min(self.rows.len())]
    }

    /// A row added by an edit, after every other whatever the sort; its
    /// place among the rows as they came.
    pub fn push_row(&mut self, mut values: Vec<Value>) -> usize {
        values.resize(self.columns.len(), Value::Null);
        self.rows.push(values);
        let source = self.rows.len() - 1;
        self.order.push(source);
        source
    }

    /// A row added by an edit taken away again: the rows after it move up.
    pub fn remove_row(&mut self, source: usize) {
        if source < self.paging.rows || source >= self.rows.len() {
            return;
        }
        self.rows.remove(source);
        self.order.retain(|ix| *ix != source);
        for ix in &mut self.order {
            if *ix > source {
                *ix -= 1;
            }
        }
    }

    /// The rows added by edits taken away.
    pub fn remove_added_rows(&mut self) {
        let page = self.paging.rows;
        self.rows.truncate(page);
        self.order.retain(|ix| *ix < page);
    }

    /// A row's values replaced (what the database holds after a submit);
    /// `cols` are the result columns `values` are for, the others kept.
    pub fn set_row(&mut self, source: usize, cols: &[usize], values: Vec<Value>) {
        if let Some(row) = self.rows.get_mut(source) {
            for (col, value) in cols.iter().zip(values) {
                if let Some(cell) = row.get_mut(*col) {
                    *cell = value;
                }
            }
        }
    }

    /// A row of the page deleted by a submit: it stays out of the rows from
    /// now on, those after it moving up.
    pub fn delete_row(&mut self, source: usize) {
        if source >= self.rows.len() {
            return;
        }
        self.rows.remove(source);
        if source < self.paging.rows {
            self.paging.rows -= 1;
            self.paging.total = self.paging.total.map(|total| total.saturating_sub(1));
        }
        self.order.retain(|ix| *ix != source);
        for ix in &mut self.order {
            if *ix > source {
                *ix -= 1;
            }
        }
    }

    /// The rows added by edits become rows of the page (after a submit
    /// wrote them), and of the result's count where that is known.
    pub fn keep_added_rows(&mut self) {
        let added = self.rows.len().saturating_sub(self.paging.rows);
        self.paging.total = self.paging.total.map(|total| total + added);
        self.paging.rows = self.rows.len();
    }

    /// What the cell shows.
    pub fn text(&self, cell: Cell) -> Option<CellText> {
        self.value(cell).map(cell_text)
    }

    /// The cell's value in full for the detail area: a text as it is (line
    /// ends and all), bytes as hex, cut past [`DETAIL_MAX_CHARS`] with the
    /// count of what is left out. None for a `NULL`.
    pub fn full_text(&self, cell: Cell) -> Option<String> {
        let value = self.value(cell)?;
        if value.is_null() {
            return None;
        }
        let text = value.to_string();
        let count = text.chars().count();
        if count <= DETAIL_MAX_CHARS {
            return Some(text);
        }
        let mut cut: String = text.chars().take(DETAIL_MAX_CHARS).collect();
        cut.push_str(&format!(
            "… ({} more characters)",
            thousands(count - DETAIL_MAX_CHARS)
        ));
        Some(cut)
    }

    /// Whether the cell's value is more than a column `chars` wide shows:
    /// cut or changed for the cell, or wider than the column.
    pub fn is_clipped(&self, cell: Cell) -> bool {
        let width = self.widths.get(cell.col).copied().unwrap_or(0);
        self.text(cell)
            .is_some_and(|t| !t.whole || t.text.chars().count() > width)
    }

    /// The number the shown row has in the whole, from 1: its place before
    /// any sort.
    pub fn row_number(&self, row: usize) -> usize {
        self.paging.first_row() + self.order.get(row).copied().unwrap_or(row)
    }

    /// The width of the row numbers' column in characters: the page's last
    /// number's digits (two at least).
    pub fn number_chars(&self) -> usize {
        let last = self.paging.first_row() + self.rows.len().saturating_sub(1);
        last.to_string().len().max(2)
    }

    /// A column's header as one line: its name, and its type where the
    /// database names one.
    pub fn header(&self, col: usize) -> (String, String) {
        match self.columns.get(col) {
            Some(column) => (
                one_line(&column.name, CELL_MAX_CHARS).0,
                one_line(&column.type_name, CELL_MAX_CHARS).0,
            ),
            None => Default::default(),
        }
    }

    /// The width a column's content asks for: the name with the type after
    /// a space and room for the sort mark, and every cell on the page.
    fn content_chars(&self, col: usize) -> usize {
        let (name, type_name) = self.header(col);
        let mut header = name.chars().count() + SORT_MARK_CHARS;
        if !type_name.is_empty() {
            header += 1 + type_name.chars().count();
        }
        column_chars(
            header,
            self.rows
                .iter()
                .map(|row| cell_text(&row[col]).text.chars().count()),
        )
    }

    pub fn widths(&self) -> &[usize] {
        &self.widths
    }

    /// A column dragged to `chars` wide.
    pub fn set_width(&mut self, col: usize, chars: usize) {
        if let Some(width) = self.widths.get_mut(col) {
            *width = chars.clamp(RESIZE_MIN_CHARS, RESIZE_MAX_CHARS);
            self.sized[col] = true;
        }
    }

    /// A column back to its content's width (a double click on its edge).
    pub fn fit_width(&mut self, col: usize) {
        if col < self.columns.len() {
            self.widths[col] = self.content_chars(col);
            self.sized[col] = false;
        }
    }

    /// The widths a page before this one had, where the columns are the
    /// same: a column the user sized keeps that width (a next page does not
    /// undo a drag), any other the wider of the two pages' content, so the
    /// columns only grow while paging.
    pub fn keep_widths(&mut self, before: &Grid) {
        if before.columns != self.columns {
            return;
        }
        for col in 0..self.widths.len() {
            self.widths[col] = match before.sized[col] {
                true => before.widths[col],
                false => self.widths[col].max(before.widths[col]),
            };
        }
        self.sized = before.sized.clone();
    }

    pub fn sort(&self) -> Option<(usize, Direction)> {
        self.sort
    }

    /// Sorts the loaded page by a column, rows that compare equal keeping
    /// the order they came in; None is that order again.
    pub fn set_sort(&mut self, sort: Option<(usize, Direction)>) {
        self.order = (0..self.rows.len()).collect();
        self.sort = sort.filter(|(col, _)| *col < self.columns.len());
        if let Some((col, direction)) = self.sort {
            let rows = &self.rows;
            self.order.sort_by(|a, b| {
                let order = compare(&rows[*a][col], &rows[*b][col]);
                match direction {
                    Direction::Ascending => order,
                    Direction::Descending => order.reverse(),
                }
            });
        }
    }

    /// A click on a column's header: ascending, then descending, then as
    /// it came.
    pub fn toggle_sort(&mut self, col: usize) {
        let next = match self.sort {
            Some((c, Direction::Ascending)) if c == col => Some((col, Direction::Descending)),
            Some((c, Direction::Descending)) if c == col => None,
            _ => Some((col, Direction::Ascending)),
        };
        self.set_sort(next);
    }

    /// The words beside the paging controls while the page is sorted: the
    /// sort is of the rows loaded, not the database's.
    pub fn sort_note(&self) -> Option<String> {
        let (col, direction) = self.sort?;
        let name = self.header(col).0;
        let arrow = match direction {
            Direction::Ascending => '↑',
            Direction::Descending => '↓',
        };
        let scope = match self.paging.has_next() || self.paging.has_previous() {
            true => "this page only",
            false => "in the grid",
        };
        Some(format!("sorted by {name} {arrow}, {scope}"))
    }

    /// The selection as text for the clipboard. One cell is its value as it
    /// is. More are rows of tab-separated values ending in a line feed
    /// each, as a spreadsheet pastes them: a value holding a tab, a line
    /// end or a quote goes in quotes with its quotes doubled. `NULL` is
    /// empty. Whole columns, and everything, start with the columns'
    /// names.
    pub fn copy(&self, selection: &Selection) -> String {
        let rect = selection.rect(self.rows.len(), self.columns.len());
        if rect.is_one_cell() && selection.span == Span::Cells {
            let cell = Cell {
                row: rect.rows.start,
                col: rect.cols.start,
            };
            return self.value(cell).map(Value::to_string).unwrap_or_default();
        }
        let cols = match selection.span {
            // An empty result's columns can still be copied by name.
            Span::Columns | Span::All if self.rows.is_empty() => {
                selection.rect(1, self.columns.len()).cols
            }
            _ => rect.cols.clone(),
        };
        let headers = matches!(selection.span, Span::Columns | Span::All);
        self.delimited(rect.rows, cols, headers, '\t', "\n", tsv_field)
    }

    /// The page, or the selection's cells, as CSV by RFC 4180: the
    /// columns' names first, a comma between fields, CRLF after each
    /// record, a field holding a comma, a quote or a line end in quotes
    /// with its quotes doubled (and one with a space at either end, which
    /// some readers would trim). `NULL` is an empty field, bytes `\x` and
    /// their hex.
    pub fn export_csv(&self, selection: Option<&Selection>) -> String {
        let all = Rect {
            rows: 0..self.rows.len(),
            cols: 0..self.columns.len(),
        };
        let rect = match selection {
            Some(s) => s.rect(self.rows.len(), self.columns.len()),
            None => all,
        };
        self.delimited(rect.rows, rect.cols, true, ',', "\r\n", csv_field)
    }

    fn delimited(
        &self,
        rows: Range<usize>,
        cols: Range<usize>,
        headers: bool,
        delimiter: char,
        end: &str,
        field: fn(&str) -> String,
    ) -> String {
        let mut out = String::new();
        let mut record = |fields: &mut dyn Iterator<Item = String>| {
            for (ix, text) in fields.enumerate() {
                if ix > 0 {
                    out.push(delimiter);
                }
                out.push_str(&text);
            }
            out.push_str(end);
        };
        if headers {
            record(&mut cols.clone().map(|col| field(&self.columns[col].name)));
        }
        for row in rows {
            record(&mut cols.clone().map(|col| {
                let value = &self.rows[self.order[row]][col];
                field(&value.to_string())
            }));
        }
        out
    }
}

/// Characters a header keeps for the sort mark after the name.
pub const SORT_MARK_CHARS: usize = 2;

/// A field of an RFC 4180 record.
pub fn csv_field(text: &str) -> String {
    let quote =
        text.contains([',', '"', '\n', '\r']) || text.starts_with(' ') || text.ends_with(' ');
    match quote {
        true => format!("\"{}\"", text.replace('"', "\"\"")),
        false => text.to_string(),
    }
}

/// A field of a tab-separated row for the clipboard.
fn tsv_field(text: &str) -> String {
    match text.contains(['\t', '"', '\n', '\r']) {
        true => format!("\"{}\"", text.replace('"', "\"\"")),
        false => text.to_string(),
    }
}

// ---- layout: plain numbers for the view --------------------------------

/// Where each column starts, and the end of the last: `widths.len() + 1`
/// offsets from 0.
pub fn column_offsets(widths: &[f32]) -> Vec<f32> {
    let mut offsets = Vec::with_capacity(widths.len() + 1);
    let mut x = 0.;
    offsets.push(x);
    for width in widths {
        x += width;
        offsets.push(x);
    }
    offsets
}

/// The columns any part of which shows in `extent` scrolled by `scroll`.
pub fn visible_columns(offsets: &[f32], scroll: f32, extent: f32) -> Range<usize> {
    let count = offsets.len().saturating_sub(1);
    if count == 0 || extent <= 0. {
        return 0..0;
    }
    let first = offsets[1..].partition_point(|end| *end <= scroll);
    let last = offsets[..count].partition_point(|start| *start < scroll + extent);
    first.min(count)..last.max(first).min(count)
}

/// The rows of height `row` any part of which shows.
pub fn visible_rows(count: usize, row: f32, scroll: f32, extent: f32) -> Range<usize> {
    if count == 0 || row <= 0. || extent <= 0. {
        return 0..0;
    }
    let first = ((scroll / row).floor().max(0.) as usize).min(count);
    let last = (((scroll + extent) / row).ceil().max(0.) as usize).min(count);
    first..last.max(first)
}

/// The column at `x` (from the first column's start), or the last when `x`
/// is past them all; None with no column or `x` before the first.
pub fn column_at(offsets: &[f32], x: f32) -> Option<usize> {
    let count = offsets.len().saturating_sub(1);
    if count == 0 || x < 0. {
        return None;
    }
    Some(offsets[1..].partition_point(|end| *end <= x).min(count - 1))
}

/// The column whose right edge is within `reach` of `x`: the one a press
/// there resizes. The nearer edge wins.
pub fn edge_at(offsets: &[f32], x: f32, reach: f32) -> Option<usize> {
    (1..offsets.len())
        .map(|ix| (ix - 1, (offsets[ix] - x).abs()))
        .filter(|(_, distance)| *distance <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(col, _)| col)
}

/// The scroll that shows `start..end` in `extent`, moved the least from
/// `scroll`; something larger than the room shows its start.
pub fn reveal(scroll: f32, extent: f32, start: f32, end: f32) -> f32 {
    if start < scroll || end - start > extent {
        start
    } else if end > scroll + extent {
        end - extent
    } else {
        scroll
    }
}

/// A scroll kept between 0 and what the content leaves over the room.
pub fn clamp_scroll(scroll: f32, content: f32, extent: f32) -> f32 {
    scroll.clamp(0., (content - extent).max(0.))
}

/// A scrollbar's thumb in a track of `track`: its start and length, None
/// when everything shows.
pub fn thumb(scroll: f32, content: f32, extent: f32, track: f32, min: f32) -> Option<(f32, f32)> {
    if content <= extent || extent <= 0. || track <= 0. {
        return None;
    }
    let length = (track * extent / content).max(min).min(track);
    let room = track - length;
    let fraction = (scroll / (content - extent)).clamp(0., 1.);
    Some((room * fraction, length))
}

/// The scroll a thumb dragged to `start` in its track stands for.
pub fn scroll_of_thumb(start: f32, length: f32, content: f32, extent: f32, track: f32) -> f32 {
    let room = track - length;
    if room <= 0. {
        return 0.;
    }
    (start / room).clamp(0., 1.) * (content - extent).max(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, type_name: &str) -> Column {
        Column {
            name: name.into(),
            type_name: type_name.into(),
            origin: None,
        }
    }

    fn text(s: &str) -> Value {
        Value::Text(s.into())
    }

    fn sample() -> Grid {
        Grid::new(
            ResultSet {
                columns: vec![column("id", "INTEGER"), column("name", "TEXT")],
                rows: vec![
                    vec![Value::Int(3), text("carol")],
                    vec![Value::Int(1), text("alice")],
                    vec![Value::Int(2), Value::Null],
                ],
                more: false,
            },
            0,
            None,
        )
    }

    #[test]
    fn null_is_not_an_empty_string() {
        let null = cell_text(&Value::Null);
        let empty = cell_text(&text(""));
        assert_eq!((null.text.as_str(), null.kind), ("NULL", Kind::Null));
        assert_eq!((empty.text.as_str(), empty.kind), ("", Kind::Text));
        // The text NULL is a text.
        assert_eq!(cell_text(&text("NULL")).kind, Kind::Text);
    }

    #[test]
    fn numbers_go_right_and_the_rest_left() {
        for value in [
            Value::Int(-7),
            Value::Float(1.5),
            Value::Number("12345678901234567890.5".into()),
        ] {
            assert_eq!(cell_text(&value).kind.align(), Align::Right, "{value:?}");
        }
        for value in [
            Value::Null,
            Value::Bool(true),
            text("12"),
            Value::Other("2026-12-06".into()),
            Value::Bytes(vec![1]),
        ] {
            assert_eq!(cell_text(&value).kind.align(), Align::Left, "{value:?}");
        }
        assert_eq!(cell_text(&Value::Float(1.0)).text, "1.0");
        assert_eq!(cell_text(&Value::Bool(false)).text, "false");
    }

    #[test]
    fn a_text_is_one_line_with_its_line_ends_shown() {
        let cell = cell_text(&text("a\nb\r\nc\rd\te\u{0}f\u{1b}g\u{7f}"));
        assert_eq!(cell.text, "a↵b↵c↵d⇥e␀f␛g␡");
        assert!(!cell.whole);
        assert!(cell_text(&text("plain")).whole);
    }

    #[test]
    fn a_long_text_is_cut() {
        let long = "é".repeat(CELL_MAX_CHARS + 1);
        let cell = cell_text(&text(&long));
        assert_eq!(cell.text.chars().count(), CELL_MAX_CHARS + 1);
        assert!(cell.text.ends_with('…'));
        assert!(!cell.whole);
        let fits = cell_text(&text(&"x".repeat(CELL_MAX_CHARS)));
        assert!(fits.whole && !fits.text.ends_with('…'));
    }

    #[test]
    fn bytes_show_their_start_and_count() {
        assert_eq!(cell_text(&Value::Bytes(vec![0, 255, 16])).text, "\\x00ff10");
        assert!(cell_text(&Value::Bytes(vec![0; BYTES_SHOWN])).whole);
        let cell = cell_text(&Value::Bytes(vec![0xab; 1000]));
        assert_eq!(
            cell.text,
            format!("\\x{}… (1000 bytes)", "ab".repeat(BYTES_SHOWN))
        );
        assert!(!cell.whole);
        assert_eq!(cell_text(&Value::Bytes(Vec::new())).text, "\\x");
    }

    #[test]
    fn widths_come_from_the_content_within_bounds() {
        assert_eq!(column_chars(2, [1, 2].into_iter()), COLUMN_MIN_CHARS);
        assert_eq!(column_chars(5, [1, 12, 3].into_iter()), 12);
        assert_eq!(column_chars(5, [1000].into_iter()), COLUMN_MAX_CHARS);
        assert_eq!(column_chars(9, std::iter::empty()), 9);
        let grid = sample();
        // "id INTEGER" and the sort mark's room; "name TEXT" likewise.
        assert_eq!(grid.widths(), &[12, 11]);
        assert_eq!(grid.number_chars(), 2);
    }

    #[test]
    fn a_dragged_width_stays_in_its_bounds_and_survives_a_page() {
        assert_eq!(resized(10, -3), 7);
        assert_eq!(resized(10, -30), RESIZE_MIN_CHARS);
        assert_eq!(resized(10, 5000), RESIZE_MAX_CHARS);
        let mut grid = sample();
        grid.set_width(1, 30);
        grid.set_width(0, 0);
        assert_eq!(grid.widths(), &[RESIZE_MIN_CHARS, 30]);
        let mut next = sample();
        next.keep_widths(&grid);
        assert_eq!(next.widths(), grid.widths());
        next.fit_width(1);
        assert_eq!(next.widths(), &[RESIZE_MIN_CHARS, 11]);
        // A column nobody sized grows with a page of wider content and
        // does not shrink again; a sized one stays.
        let page = |name: &str| {
            Grid::new(
                ResultSet {
                    columns: vec![column("id", "INTEGER"), column("name", "TEXT")],
                    rows: vec![vec![Value::Int(1), text(name)]],
                    more: true,
                },
                0,
                None,
            )
        };
        let first = page("a");
        let mut second = page("a name of twenty chars");
        second.keep_widths(&first);
        assert_eq!(second.widths(), &[12, 22]);
        let mut third = page("b");
        third.keep_widths(&second);
        assert_eq!(third.widths(), &[12, 22]);
        third.set_width(1, 6);
        let mut fourth = page("a name of twenty chars");
        fourth.keep_widths(&third);
        assert_eq!(fourth.widths(), &[12, 6]);
        // Other columns: the new page's own widths.
        let mut other = Grid::new(
            ResultSet {
                columns: vec![column("x", "")],
                rows: vec![],
                more: false,
            },
            0,
            None,
        );
        other.keep_widths(&grid);
        assert_eq!(other.widths(), &[COLUMN_MIN_CHARS]);
    }

    #[test]
    fn a_ragged_row_is_filled_with_null() {
        let grid = Grid::new(
            ResultSet {
                columns: vec![column("a", ""), column("b", "")],
                rows: vec![vec![text("1")], vec![text("1"), text("2"), text("3")]],
                more: false,
            },
            0,
            None,
        );
        assert_eq!(grid.value(Cell { row: 0, col: 1 }), Some(&Value::Null));
        assert_eq!(grid.value(Cell { row: 1, col: 2 }), None);
    }

    #[test]
    fn keys_move_the_cell_and_stop_at_the_edges() {
        let s = Selection::at(Cell { row: 1, col: 1 });
        let go = |s: &Selection, mv| s.moved(mv, false, 3, 2).head;
        assert_eq!(go(&s, Move::Left), Cell { row: 1, col: 0 });
        assert_eq!(go(&s, Move::Right), Cell { row: 1, col: 1 });
        assert_eq!(go(&s, Move::Up), Cell { row: 0, col: 1 });
        assert_eq!(go(&s, Move::Down), Cell { row: 2, col: 1 });
        assert_eq!(go(&s, Move::RowStart), Cell { row: 1, col: 0 });
        assert_eq!(go(&s, Move::RowEnd), Cell { row: 1, col: 1 });
        assert_eq!(go(&s, Move::ColumnStart), Cell { row: 0, col: 1 });
        assert_eq!(go(&s, Move::ColumnEnd), Cell { row: 2, col: 1 });
        assert_eq!(go(&s, Move::First), Cell { row: 0, col: 0 });
        assert_eq!(go(&s, Move::Last), Cell { row: 2, col: 1 });
        assert_eq!(go(&s, Move::PageUp(10)), Cell { row: 0, col: 1 });
        assert_eq!(go(&s, Move::PageDown(10)), Cell { row: 2, col: 1 });
        assert_eq!(go(&s, Move::PageDown(0)), Cell { row: 2, col: 1 });
        // Nothing to move in.
        assert_eq!(s.moved(Move::Down, false, 0, 2), s);
        // A selection left over from a longer page comes back inside.
        let far = Selection::at(Cell { row: 400, col: 9 });
        assert_eq!(go(&far, Move::Up), Cell { row: 1, col: 1 });
    }

    #[test]
    fn shift_grows_the_selection_from_its_anchor() {
        let s = Selection::at(Cell { row: 1, col: 1 });
        let grown = s
            .moved(Move::Down, true, 5, 4)
            .moved(Move::Right, true, 5, 4)
            .moved(Move::Right, true, 5, 4);
        assert_eq!(grown.anchor, Cell { row: 1, col: 1 });
        assert_eq!(
            grown.rect(5, 4),
            Rect {
                rows: 1..3,
                cols: 1..4
            }
        );
        // Backwards past the anchor.
        let back = s.moved(Move::First, true, 5, 4);
        assert_eq!(
            back.rect(5, 4),
            Rect {
                rows: 0..2,
                cols: 0..2
            }
        );
        // A plain move drops it.
        assert_eq!(
            grown.moved(Move::Left, false, 5, 4),
            Selection::at(Cell { row: 2, col: 2 })
        );
    }

    #[test]
    fn rows_columns_and_all() {
        assert_eq!(
            Selection::rows(3, 1).rect(5, 4),
            Rect {
                rows: 1..4,
                cols: 0..4
            }
        );
        assert_eq!(
            Selection::columns(2, 2).rect(5, 4),
            Rect {
                rows: 0..5,
                cols: 2..3
            }
        );
        assert_eq!(
            Selection::all().rect(5, 4),
            Rect {
                rows: 0..5,
                cols: 0..4
            }
        );
        // Whole rows grow by rows.
        let rows = Selection::rows(1, 1).moved(Move::Down, true, 5, 4);
        assert_eq!(rows.span, Span::Rows);
        assert_eq!(rows.rect(5, 4).rows, 1..3);
        // Everything, then Shift+arrow: cells from the first.
        let cells = Selection::all().moved(Move::Right, true, 5, 4);
        assert_eq!(
            cells.rect(5, 4),
            Rect {
                rows: 0..1,
                cols: 0..2
            }
        );
        // A drag keeps the anchor.
        let drag = Selection::at(Cell { row: 2, col: 2 }).extended_to(Cell { row: 0, col: 3 });
        assert_eq!(
            drag.rect(5, 4),
            Rect {
                rows: 0..3,
                cols: 2..4
            }
        );
        assert!(drag.rect(5, 4).contains(Cell { row: 1, col: 3 }));
        assert!(!drag.rect(5, 4).contains(Cell { row: 1, col: 1 }));
        // Nothing in an empty grid.
        assert!(Selection::all().rect(0, 4).rows.is_empty());
    }

    #[test]
    fn one_cell_copies_as_it_is() {
        let grid = Grid::new(
            ResultSet {
                columns: vec![column("a", "")],
                rows: vec![vec![text("two\nlines\t\"q\"")], vec![Value::Null]],
                more: false,
            },
            0,
            None,
        );
        assert_eq!(
            grid.copy(&Selection::at(Cell { row: 0, col: 0 })),
            "two\nlines\t\"q\""
        );
        assert_eq!(grid.copy(&Selection::at(Cell { row: 1, col: 0 })), "");
    }

    #[test]
    fn a_rectangle_copies_as_tab_separated_rows() {
        let grid = sample();
        let cells = Selection::at(Cell { row: 0, col: 0 }).extended_to(Cell { row: 2, col: 1 });
        assert_eq!(grid.copy(&cells), "3\tcarol\n1\talice\n2\t\n");
        // Whole rows have no header, whole columns and everything do.
        assert_eq!(grid.copy(&Selection::rows(1, 1)), "1\talice\n");
        assert_eq!(
            grid.copy(&Selection::columns(1, 1)),
            "name\ncarol\nalice\n\n"
        );
        assert_eq!(
            grid.copy(&Selection::all()),
            "id\tname\n3\tcarol\n1\talice\n2\t\n"
        );
        // What would break a row goes in quotes.
        let odd = Grid::new(
            ResultSet {
                columns: vec![column("a", ""), column("b", "")],
                rows: vec![vec![text("x\ty"), text("say \"hi\"")]],
                more: false,
            },
            0,
            None,
        );
        assert_eq!(
            odd.copy(&Selection::rows(0, 0)),
            "\"x\ty\"\t\"say \"\"hi\"\"\"\n"
        );
    }

    #[test]
    fn copy_follows_the_sorted_order() {
        let mut grid = sample();
        grid.toggle_sort(0);
        assert_eq!(grid.copy(&Selection::rows(0, 1)), "1\talice\n2\t\n");
    }

    #[test]
    fn export_is_rfc_4180() {
        let grid = Grid::new(
            ResultSet {
                columns: vec![column("id", "INTEGER"), column("note, with comma", "TEXT")],
                rows: vec![
                    vec![Value::Int(1), text("plain")],
                    vec![Value::Int(2), text("a,b")],
                    vec![Value::Int(3), text("say \"hi\"")],
                    vec![Value::Int(4), text("two\r\nlines")],
                    vec![Value::Int(5), Value::Null],
                    vec![Value::Int(6), text(" padded ")],
                    vec![Value::Float(1.0), Value::Bytes(vec![0xde, 0xad])],
                ],
                more: false,
            },
            0,
            None,
        );
        assert_eq!(
            grid.export_csv(None),
            "id,\"note, with comma\"\r\n\
             1,plain\r\n\
             2,\"a,b\"\r\n\
             3,\"say \"\"hi\"\"\"\r\n\
             4,\"two\r\nlines\"\r\n\
             5,\r\n\
             6,\" padded \"\r\n\
             1.0,\\xdead\r\n"
        );
        // A selection: its cells under their columns' names.
        let part = Selection::at(Cell { row: 1, col: 1 }).extended_to(Cell { row: 2, col: 1 });
        assert_eq!(
            grid.export_csv(Some(&part)),
            "\"note, with comma\"\r\n\"a,b\"\r\n\"say \"\"hi\"\"\"\r\n"
        );
        // An empty result exports its header.
        let empty = Grid::new(
            ResultSet {
                columns: vec![column("a", ""), column("b", "")],
                rows: vec![],
                more: false,
            },
            0,
            None,
        );
        assert_eq!(empty.export_csv(None), "a,b\r\n");
    }

    #[test]
    fn values_compare_by_kind_then_value() {
        let order = |a: &Value, b: &Value| compare(a, b);
        assert_eq!(order(&Value::Null, &Value::Int(-5)), Ordering::Less);
        assert_eq!(order(&Value::Int(10), &Value::Int(9)), Ordering::Greater);
        assert_eq!(order(&Value::Int(2), &Value::Float(2.5)), Ordering::Less);
        assert_eq!(
            order(&Value::Number("10".into()), &Value::Number("9".into())),
            Ordering::Greater
        );
        // Texts char by char: "10" before "9", upper case before lower.
        assert_eq!(order(&text("10"), &text("9")), Ordering::Less);
        assert_eq!(order(&text("Zed"), &text("apple")), Ordering::Less);
        assert_eq!(order(&Value::Int(99), &text("1")), Ordering::Less);
        assert_eq!(
            order(&Value::Int(i64::MAX), &Value::Int(i64::MAX - 1)),
            Ordering::Greater
        );
        assert_eq!(
            order(&Value::Float(f64::NAN), &Value::Float(1.0)),
            Ordering::Greater
        );
    }

    #[test]
    fn a_sort_is_of_the_page_and_says_so() {
        let mut grid = sample();
        assert_eq!(grid.sort_note(), None);
        grid.toggle_sort(0);
        let ids = |g: &Grid| {
            (0..3)
                .map(|row| g.text(Cell { row, col: 0 }).unwrap().text)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&grid), ["1", "2", "3"]);
        // A row keeps the number it came with.
        assert_eq!(
            (0..3).map(|r| grid.row_number(r)).collect::<Vec<_>>(),
            [2, 3, 1]
        );
        assert_eq!(
            grid.sort_note().as_deref(),
            Some("sorted by id ↑, in the grid")
        );
        grid.toggle_sort(0);
        assert_eq!(ids(&grid), ["3", "2", "1"]);
        grid.toggle_sort(0);
        assert_eq!(ids(&grid), ["3", "1", "2"]);
        assert_eq!(grid.sort(), None);
        // NULL first ascending; another column starts ascending.
        grid.toggle_sort(1);
        assert_eq!(ids(&grid), ["2", "1", "3"]);
        // With more pages the note names the page.
        grid.paging.more = true;
        assert_eq!(
            grid.sort_note().as_deref(),
            Some("sorted by name ↑, this page only")
        );
        // No such column: no sort.
        grid.set_sort(Some((9, Direction::Ascending)));
        assert_eq!(grid.sort(), None);
    }

    #[test]
    fn equal_rows_keep_their_order() {
        let mut grid = Grid::new(
            ResultSet {
                columns: vec![column("k", ""), column("v", "")],
                rows: vec![
                    vec![Value::Int(1), text("a")],
                    vec![Value::Int(0), text("b")],
                    vec![Value::Int(1), text("c")],
                    vec![Value::Int(0), text("d")],
                ],
                more: false,
            },
            0,
            None,
        );
        let vs = |g: &Grid| {
            (0..4)
                .map(|row| g.text(Cell { row, col: 1 }).unwrap().text)
                .collect::<String>()
        };
        grid.set_sort(Some((0, Direction::Ascending)));
        assert_eq!(vs(&grid), "bdac");
        grid.set_sort(Some((0, Direction::Descending)));
        assert_eq!(vs(&grid), "acbd");
    }

    #[test]
    fn paging_knows_where_it_is() {
        let page = |page, rows, more, total| Paging {
            page,
            size: PAGE_ROWS,
            rows,
            more,
            total,
        };
        let first = page(0, 500, true, None);
        assert_eq!(first.label(), "1–500+");
        assert!(first.has_next() && !first.has_previous());
        let second = page(1, 500, true, Some(100_000));
        assert_eq!(second.label(), "501–1,000 of 100,000");
        assert_eq!(second.first_row(), 501);
        assert_eq!(second.last_page(), Some(199));
        let last = page(2, 230, false, None);
        assert_eq!(last.label(), "1,001–1,230");
        assert!(!last.has_next() && last.has_previous());
        assert_eq!(page(0, 0, false, None).label(), "0 rows");
        assert_eq!(page(0, 0, false, Some(0)).label(), "0 rows");
        // A page past the end (the rows before it were exactly a page).
        assert_eq!(page(1, 0, false, None).label(), "no rows from 501");
        assert_eq!(page(0, 3, false, Some(3)).last_page(), Some(0));
        assert_eq!(page(0, 0, false, Some(0)).last_page(), Some(0));
        assert_eq!(page(0, 500, true, Some(1000)).last_page(), Some(1));
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn row_numbers_run_through_the_pages() {
        let grid = Grid::new(
            ResultSet {
                columns: vec![column("a", "")],
                rows: vec![vec![Value::Int(1)]; 500],
                more: true,
            },
            199,
            Some(100_000),
        );
        assert_eq!(grid.row_number(0), 99_501);
        assert_eq!(grid.row_number(499), 100_000);
        assert_eq!(grid.number_chars(), 6);
    }

    #[test]
    fn the_detail_shows_the_whole_value() {
        let long = "x".repeat(DETAIL_MAX_CHARS + 1234);
        let mut grid = Grid::new(
            ResultSet {
                columns: vec![column("a", ""), column("b", "")],
                rows: vec![
                    vec![text("two\nlines"), text(&long)],
                    vec![Value::Null, text("short")],
                    vec![text("fifteen chars.."), Value::Bytes(vec![7; 40])],
                ],
                more: false,
            },
            0,
            None,
        );
        let at = |row, col| Cell { row, col };
        assert_eq!(grid.full_text(at(0, 0)).as_deref(), Some("two\nlines"));
        assert!(grid.is_clipped(at(0, 0)));
        let cut = grid.full_text(at(0, 1)).unwrap();
        assert!(cut.ends_with("… (1,234 more characters)"));
        assert_eq!(grid.full_text(at(1, 0)), None);
        assert!(!grid.is_clipped(at(1, 0)));
        assert!(!grid.is_clipped(at(1, 1)));
        assert_eq!(
            grid.full_text(at(2, 1)).unwrap(),
            format!("\\x{}", "07".repeat(40))
        );
        // A value whole in its cell but wider than a narrowed column.
        assert!(!grid.is_clipped(at(2, 0)));
        grid.set_width(0, 5);
        assert!(grid.is_clipped(at(2, 0)));
    }

    #[test]
    fn only_the_columns_in_view() {
        let offsets = column_offsets(&[100., 50., 200., 80.]);
        assert_eq!(offsets, [0., 100., 150., 350., 430.]);
        assert_eq!(visible_columns(&offsets, 0., 120.), 0..2);
        assert_eq!(visible_columns(&offsets, 100., 50.), 1..2);
        assert_eq!(visible_columns(&offsets, 120., 300.), 1..4);
        assert_eq!(visible_columns(&offsets, 0., 5000.), 0..4);
        assert_eq!(visible_columns(&offsets, 430., 100.), 4..4);
        assert_eq!(visible_columns(&[0.], 0., 100.), 0..0);
        assert_eq!(visible_columns(&offsets, 0., 0.), 0..0);
    }

    #[test]
    fn only_the_rows_in_view() {
        assert_eq!(visible_rows(500, 24., 0., 240.), 0..10);
        assert_eq!(visible_rows(500, 24., 12., 240.), 0..11);
        assert_eq!(visible_rows(500, 24., 24. * 495., 240.), 495..500);
        assert_eq!(visible_rows(3, 24., 0., 240.), 0..3);
        assert_eq!(visible_rows(0, 24., 0., 240.), 0..0);
        assert_eq!(visible_rows(5, 24., 9999., 240.), 5..5);
    }

    #[test]
    fn a_point_finds_its_column_and_edge() {
        let offsets = column_offsets(&[100., 50., 200.]);
        assert_eq!(column_at(&offsets, 0.), Some(0));
        assert_eq!(column_at(&offsets, 99.9), Some(0));
        assert_eq!(column_at(&offsets, 100.), Some(1));
        assert_eq!(column_at(&offsets, 349.), Some(2));
        assert_eq!(column_at(&offsets, 5000.), Some(2));
        assert_eq!(column_at(&offsets, -1.), None);
        assert_eq!(column_at(&[0.], 5.), None);
        assert_eq!(edge_at(&offsets, 98., 4.), Some(0));
        assert_eq!(edge_at(&offsets, 103., 4.), Some(0));
        assert_eq!(edge_at(&offsets, 110., 4.), None);
        assert_eq!(edge_at(&offsets, 351., 4.), Some(2));
        assert_eq!(edge_at(&offsets, 2., 4.), None);
        // Two edges in reach: the nearer.
        let narrow = column_offsets(&[100., 4., 100.]);
        assert_eq!(edge_at(&narrow, 103., 4.), Some(1));
        assert_eq!(edge_at(&narrow, 101., 4.), Some(0));
    }

    #[test]
    fn a_cell_is_revealed_with_the_least_scroll() {
        assert_eq!(reveal(100., 300., 150., 250.), 100.);
        assert_eq!(reveal(100., 300., 50., 90.), 50.);
        assert_eq!(reveal(100., 300., 380., 420.), 120.);
        // Wider than the room: its start.
        assert_eq!(reveal(0., 300., 500., 900.), 500.);
        assert_eq!(clamp_scroll(500., 1000., 300.), 500.);
        assert_eq!(clamp_scroll(900., 1000., 300.), 700.);
        assert_eq!(clamp_scroll(-5., 1000., 300.), 0.);
        assert_eq!(clamp_scroll(50., 200., 300.), 0.);
    }

    #[test]
    fn the_thumb_and_the_scroll_agree() {
        assert_eq!(thumb(0., 200., 300., 300., 20.), None);
        assert_eq!(thumb(0., 1000., 250., 250., 20.), Some((0., 62.5)));
        assert_eq!(thumb(750., 1000., 250., 250., 20.), Some((187.5, 62.5)));
        // A long content keeps the thumb's least length.
        let (start, length) = thumb(5000., 100_000., 250., 250., 20.).unwrap();
        assert_eq!(length, 20.);
        let back = scroll_of_thumb(start, length, 100_000., 250., 250.);
        assert!((back - 5000.).abs() < 0.5);
        assert_eq!(scroll_of_thumb(999., 20., 1000., 250., 250.), 750.);
        assert_eq!(scroll_of_thumb(-5., 20., 1000., 250., 250.), 0.);
        assert_eq!(scroll_of_thumb(5., 250., 1000., 250., 250.), 0.);
    }

    #[test]
    fn rows_added_by_edits_stay_last_and_go_again() {
        let mut grid = sample();
        grid.toggle_sort(0);
        let added = grid.push_row(vec![Value::Int(9)]);
        assert_eq!(added, 3);
        // After the sorted page whatever the sort, filled to the columns.
        assert_eq!(grid.source_row(3), Some(3));
        assert_eq!(grid.value(Cell { row: 3, col: 1 }), Some(&Value::Null));
        assert_eq!(grid.page_rows().len(), 3);
        let second = grid.push_row(vec![Value::Int(10), text("x")]);
        grid.remove_row(added);
        assert_eq!(second - 1, 3);
        assert_eq!(grid.value(Cell { row: 3, col: 0 }), Some(&Value::Int(10)));
        // A row of the page is not taken away as an added one.
        grid.remove_row(0);
        assert_eq!(grid.row_count(), 4);
        grid.remove_added_rows();
        assert_eq!(grid.row_count(), 3);
        // The shown row 0 is the source row 1 (id 1, sorted first).
        assert_eq!(grid.shown_row(1), Some(0));
    }

    #[test]
    fn a_submit_writes_rows_back_into_the_page() {
        let mut grid = sample();
        grid.set_row(0, &[1], vec![text("caroline")]);
        assert_eq!(grid.value(Cell { row: 0, col: 1 }), Some(&text("caroline")));
        assert_eq!(grid.value(Cell { row: 0, col: 0 }), Some(&Value::Int(3)));
        grid.delete_row(1);
        assert_eq!(grid.row_count(), 2);
        assert_eq!(grid.page_rows().len(), 2);
        assert_eq!(grid.value(Cell { row: 1, col: 0 }), Some(&Value::Int(2)));
        grid.push_row(vec![Value::Int(4), text("dan")]);
        grid.keep_added_rows();
        assert_eq!(grid.page_rows().len(), 3);
    }

    #[test]
    fn a_submit_keeps_the_count_with_the_rows() {
        let mut grid = sample();
        grid.paging.total = Some(3);
        grid.push_row(vec![Value::Int(4), text("dan")]);
        grid.push_row(vec![Value::Int(5), text("eve")]);
        // Pending rows are not rows of the result yet.
        assert_eq!(grid.paging.label(), "1–3 of 3");
        grid.keep_added_rows();
        assert_eq!(grid.paging.label(), "1–5 of 5");
        grid.delete_row(0);
        assert_eq!(grid.paging.label(), "1–4 of 4");
        // A count nobody asked for stays unknown.
        let mut grid = sample();
        grid.paging.total = None;
        grid.push_row(vec![Value::Int(4), text("dan")]);
        grid.keep_added_rows();
        grid.delete_row(0);
        assert_eq!(grid.paging.total, None);
    }
}
