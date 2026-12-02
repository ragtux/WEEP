//! Links in a terminal's text and in a run's output, as Fleet 1.48's
//! terminal finds them (terminal-port lane, Linux): URLs (`http`, `https`),
//! OSC 8 hyperlinks a program wrote round its text, and the paths of
//! existing files with their `:line` or `:line:column`
//! ([`weep_search::position::line_suffix`], Goto's parser).
//!
//! Fleet shows two kinds. A URL and a relative path with a line
//! (`lib/mod.rs:1:4`, against the shell's folder) are underlined in the
//! text's own colour and a click opens them ([`Kind::Underlined`]). An
//! absolute path (`/home/x/src/main.rs`, with or without a line) is drawn in
//! the `link` colour, not underlined, and opens on Ctrl+click
//! ([`Kind::Path`]). Fleet left alone a bare name (`main.rs:3:5`), a
//! relative path without a line (`lib/mod.rs`), one starting with `./` or
//! `../`, and a path that does not exist; so does this. The caller says what
//! exists, so the scan is tested without a disk.
//!
//! [`find_links`] reads one line of text; [`grid_links`] reads the visible
//! grid of a [`Snapshot`], a line wrapped over several rows read as one
//! line, a wide character as one character over its two cells.

use crate::terminal::{Cell, Snapshot};
use regex::Regex;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use weep_search::position::line_suffix;

/// Where a link goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Opened by the system (the browser).
    Url(String),
    /// Opened in the editor, at the 1-based line and column printed.
    File {
        path: PathBuf,
        position: Option<(usize, usize)>,
    },
}

/// How Fleet shows a link and what opens it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Underlined in the text's colour; a click opens it.
    Underlined,
    /// In the `link` colour; Ctrl+click (Cmd on macOS) opens it.
    Path,
}

/// A link on one line: the chars it covers (not bytes), its target, its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub range: Range<usize>,
    pub target: Target,
    pub kind: Kind,
}

/// Where relative paths are looked for and what exists: `bases` in order
/// (the first that has the file wins), `home` for `~`, `is_file` the test
/// (the disk's in the app, a list in the tests).
pub struct Resolver<'a> {
    pub bases: &'a [PathBuf],
    pub home: Option<&'a Path>,
    pub is_file: &'a dyn Fn(&Path) -> bool,
}

impl Resolver<'_> {
    /// The disk's test: a regular file (a folder is no link).
    pub fn disk(path: &Path) -> bool {
        path.is_file()
    }

    /// The file an absolute (or `~/`) path names, if it exists.
    fn absolute(&self, raw: &str) -> Option<PathBuf> {
        let path = if let Some(rest) = raw.strip_prefix("~/") {
            self.home?.join(rest)
        } else if is_absolute(raw) {
            PathBuf::from(raw)
        } else {
            return None;
        };
        (self.is_file)(&path).then_some(path)
    }

    /// The file a relative path names under the first base that has it.
    fn relative(&self, raw: &str) -> Option<PathBuf> {
        self.bases
            .iter()
            .map(|b| b.join(raw))
            .find(|p| (self.is_file)(p))
    }
}

fn is_absolute(raw: &str) -> bool {
    raw.starts_with('/') || (cfg!(windows) && Path::new(raw).is_absolute())
}

/// The user's home folder, for `~`.
pub fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)\b(?:https?|file)://[^\s<>"'`{}|\\^]+"#).expect("the URL pattern")
    })
}

/// Whether `s` ends in a char to drop: the sentence's punctuation, or a
/// closing bracket it did not open (`(see https://x.org/a)`; Wikipedia's
/// `..._(film)` keeps its own). Fleet dropped `.` after a URL and the
/// brackets round one.
fn trailing_junk(s: &str, also: &str) -> bool {
    let Some(last) = s.chars().last() else {
        return false;
    };
    let unopened = |open: char, close: char| {
        last == close && s.matches(close).count() > s.matches(open).count()
    };
    ".,:;!?".contains(last)
        || also.contains(last)
        || unopened('(', ')')
        || unopened('[', ']')
        || unopened('{', '}')
}

/// `%XX` escapes of a `file://` URL's path decoded.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Where a URL goes and how it shows: a `file://` URL naming an existing
/// file is that path (the editor, Ctrl+click: Fleet drew
/// `file:///etc/hostname` as it draws a path); every other URL is the
/// system's, underlined.
pub fn url_link(url: &str, resolver: &Resolver) -> (Target, Kind) {
    if url.len() > 7 && url[..7].eq_ignore_ascii_case("file://") {
        let rest = &url[7..];
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        let (path, position) = line_suffix(rest);
        let mut path = percent_decode(path);
        // `file:///C:/x` on Windows.
        if cfg!(windows) && path.starts_with('/') && path.get(2..3) == Some(":") {
            path.remove(0);
        }
        if let Some(path) = resolver.absolute(&path) {
            return (Target::File { path, position }, Kind::Path);
        }
    }
    (Target::Url(url.to_string()), Kind::Underlined)
}

/// The chars that end a word that may be a path.
fn is_delimiter(c: char) -> bool {
    c.is_whitespace() || "\"'`<>|".contains(c)
}

/// The path a word names, as Fleet takes one: an absolute path of an
/// existing file, with or without a line; or a relative one that starts
/// with a name (no `./`, `../` or `~`), has a folder in it and a line.
fn path_link(word: &str, resolver: &Resolver) -> Option<(Target, Kind)> {
    let (path, position) = line_suffix(word);
    if path.is_empty() {
        return None;
    }
    if is_absolute(path) || path.starts_with("~/") {
        let path = resolver.absolute(path)?;
        return Some((Target::File { path, position }, Kind::Path));
    }
    let first = path.chars().next()?;
    let has_folder = path.contains('/') || (cfg!(windows) && path.contains('\\'));
    if position.is_none() || !has_folder || !(first.is_alphanumeric() || first == '_') {
        return None;
    }
    let path = resolver.relative(path)?;
    Some((Target::File { path, position }, Kind::Underlined))
}

/// The links on one line of text, in order: URLs first claim their chars,
/// then each remaining word that names an existing file. Ranges are chars.
pub fn find_links(text: &str, resolver: &Resolver) -> Vec<Link> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let char_of = |byte: usize| chars.partition_point(|(b, _)| *b < byte);
    let mut links: Vec<Link> = Vec::new();
    for m in url_regex().find_iter(text) {
        let mut url = m.as_str();
        while trailing_junk(url, "'\"") {
            url = &url[..url.len() - url.chars().last().map_or(1, char::len_utf8)];
        }
        if url.len() <= url.find("://").map_or(0, |i| i + 3) {
            continue;
        }
        let (target, kind) = url_link(url, resolver);
        links.push(Link {
            range: char_of(m.start())..char_of(m.start() + url.len()),
            target,
            kind,
        });
    }
    let urls: Vec<Range<usize>> = links.iter().map(|l| l.range.clone()).collect();
    let text_of =
        |r: &Range<usize>| -> String { chars[r.clone()].iter().map(|(_, c)| *c).collect() };
    let mut i = 0;
    while i < chars.len() {
        if is_delimiter(chars[i].1) {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && !is_delimiter(chars[i].1) {
            i += 1;
        }
        let mut word = start..i;
        if urls
            .iter()
            .any(|u| u.start < word.end && word.start < u.end)
        {
            continue;
        }
        // Brackets round it and the sentence's punctuation after it.
        while word.start < word.end && "([{".contains(chars[word.start].1) {
            word.start += 1;
        }
        while word.start < word.end && trailing_junk(&text_of(&word), "") {
            word.end -= 1;
        }
        if word.start >= word.end {
            continue;
        }
        if let Some((target, kind)) = path_link(&text_of(&word), resolver) {
            links.push(Link {
                range: word,
                target,
                kind,
            });
        }
    }
    links.sort_by_key(|l| l.range.start);
    links
}

/// A link on the visible grid: the cells it covers on each row it crosses
/// (a wide character's spacer included), its target and its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridLink {
    pub spans: Vec<(usize, Range<usize>)>,
    pub target: Target,
    pub kind: Kind,
}

impl GridLink {
    pub fn contains(&self, row: usize, col: usize) -> bool {
        self.spans
            .iter()
            .any(|(r, cols)| *r == row && cols.contains(&col))
    }
}

/// The links on the visible grid (its rows as the snapshot counts them):
/// the program's OSC 8 hyperlinks, and the URLs and paths [`find_links`]
/// reads in each line, a line wrapped over rows read whole. A detected link
/// inside a hyperlink gives way to it.
pub fn grid_links(snapshot: &Snapshot, resolver: &Resolver) -> Vec<GridLink> {
    let mut out = Vec::new();
    let mut row = 0;
    while row < snapshot.rows {
        let first = row;
        while row + 1 < snapshot.rows && snapshot.wrapped.get(row).copied().unwrap_or(false) {
            row += 1;
        }
        let last = row;
        row += 1;
        // The line's text, each char with its row (`None` past the view's
        // edges: the snapshot's lead and tail rows), cells and hyperlink.
        let cols = snapshot.cols;
        let mut rows: Vec<(Option<usize>, &[Cell])> = Vec::new();
        if first == 0 {
            rows.extend(snapshot.lead.chunks(cols.max(1)).map(|r| (None, r)));
        }
        for r in first..=last {
            let start = (r * cols).min(snapshot.cells.len());
            let end = ((r + 1) * cols).min(snapshot.cells.len());
            rows.push((Some(r), &snapshot.cells[start..end]));
        }
        if last + 1 == snapshot.rows && snapshot.wrapped.get(last).copied().unwrap_or(false) {
            rows.extend(snapshot.tail.chunks(cols.max(1)).map(|r| (None, r)));
        }
        let mut text = String::new();
        let mut cells: Vec<(Option<usize>, Range<usize>, Option<u16>)> = Vec::new();
        for (r, row_cells) in rows {
            for (col, cell) in row_cells.iter().enumerate() {
                if cell.flags.spacer {
                    continue;
                }
                let width = if cell.flags.wide { 2 } else { 1 };
                text.push(cell.c);
                cells.push((r, col..(col + width).min(cols), cell.hyperlink));
            }
        }
        // The cells of a link on the rows shown; none for one wholly past
        // the edges.
        let spans_of = |range: Range<usize>| -> Vec<(usize, Range<usize>)> {
            let mut spans: Vec<(usize, Range<usize>)> = Vec::new();
            for (r, cols, _) in &cells[range] {
                let Some(r) = r else { continue };
                match spans.last_mut() {
                    Some((lr, lc)) if *lr == *r && lc.end == cols.start => lc.end = cols.end,
                    _ => spans.push((*r, cols.clone())),
                }
            }
            spans
        };
        let mut claimed: Vec<Range<usize>> = Vec::new();
        let mut i = 0;
        while i < cells.len() {
            let Some(id) = cells[i].2 else {
                i += 1;
                continue;
            };
            let start = i;
            while i < cells.len() && cells[i].2 == Some(id) {
                i += 1;
            }
            if let Some(uri) = snapshot.hyperlinks.get(id as usize) {
                claimed.push(start..i);
                let spans = spans_of(start..i);
                if !spans.is_empty() {
                    let (target, _) = url_link(uri, resolver);
                    out.push(GridLink {
                        spans,
                        target,
                        kind: Kind::Underlined,
                    });
                }
            }
        }
        for link in find_links(&text, resolver) {
            if claimed
                .iter()
                .any(|c| c.start < link.range.end && link.range.start < c.end)
            {
                continue;
            }
            let spans = spans_of(link.range);
            if !spans.is_empty() {
                out.push(GridLink {
                    spans,
                    target: link.target,
                    kind: link.kind,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::{Cell, CellFlags, Color, Modes};

    fn files(list: &'static [&'static str]) -> impl Fn(&Path) -> bool {
        move |p: &Path| list.iter().any(|f| Path::new(f) == p)
    }

    fn with<R>(list: &'static [&'static str], f: impl FnOnce(&Resolver) -> R) -> R {
        let bases = vec![PathBuf::from("/ws/src"), PathBuf::from("/ws")];
        let is_file = files(list);
        let resolver = Resolver {
            bases: &bases,
            home: Some(Path::new("/home/u")),
            is_file: &is_file,
        };
        f(&resolver)
    }

    fn file(path: &str, position: Option<(usize, usize)>) -> Target {
        Target::File {
            path: PathBuf::from(path),
            position,
        }
    }

    const FILES: &[&str] = &[
        "/ws/src/main.rs",
        "/ws/src/lib/mod.rs",
        "/ws/notes.txt",
        "/ws/Cargo.toml",
        "/etc/hostname",
        "/home/u/x.txt",
    ];

    /// The lines of Fleet's probe, with what Fleet made of each (the shell
    /// in `src`).
    #[test]
    fn fleets_rules() {
        with(FILES, |r| {
            let one = |text: &str| find_links(text, r);
            // rustc's arrow: relative, a folder and a line: underlined.
            let l = one("   --> lib/mod.rs:1:4");
            assert_eq!(l.len(), 1);
            assert_eq!(l[0].range, 7..21);
            assert_eq!(l[0].target, file("/ws/src/lib/mod.rs", Some((1, 4))));
            assert_eq!(l[0].kind, Kind::Underlined);
            // What Fleet left alone.
            for text in [
                "see main.rs:3:5 here",
                "c lib/mod.rs d",
                "g ../notes.txt:1 h",
                "i ./main.rs:2 j",
                "k ../Cargo.toml l",
                "a nope/x.rs:1:2 b",
                "k Cargo.toml:1 l",
            ] {
                assert_eq!(one(text), vec![], "{text}");
            }
            // An absolute path, with a line or not: the link colour.
            let l = one("e /ws/src/main.rs:2:1 f");
            assert_eq!(l[0].target, file("/ws/src/main.rs", Some((2, 1))));
            assert_eq!(l[0].kind, Kind::Path);
            let l = one("e /etc/hostname f");
            assert_eq!(l[0].range, 2..15);
            assert_eq!(l[0].target, file("/etc/hostname", None));
            assert_eq!(l[0].kind, Kind::Path);
            assert_eq!(one("/etc/nope:1"), vec![]);
            // Under the home folder.
            assert_eq!(one("~/x.txt")[0].target, file("/home/u/x.txt", None));
        });
    }

    #[test]
    fn urls_end_before_the_punctuation_round_them() {
        with(FILES, |r| {
            let l = find_links("o http://localhost:8080/x?y=1. p", r);
            assert_eq!(l.len(), 1);
            assert_eq!(
                l[0].target,
                Target::Url("http://localhost:8080/x?y=1".into())
            );
            assert_eq!(l[0].range, 2..29);
            assert_eq!(l[0].kind, Kind::Underlined);
            let l = find_links("q (https://example.org/b) r", r);
            assert_eq!(l[0].target, Target::Url("https://example.org/b".into()));
            let l = find_links("https://en.wikipedia.org/wiki/X_(film), y", r);
            assert_eq!(
                l[0].target,
                Target::Url("https://en.wikipedia.org/wiki/X_(film)".into())
            );
            let l = find_links("'https://example.org/c'", r);
            assert_eq!(l[0].target, Target::Url("https://example.org/c".into()));
        });
    }

    #[test]
    fn a_file_url_to_an_existing_file_is_its_path() {
        with(FILES, |r| {
            let l = find_links("file:///etc/hostname zz", r);
            assert_eq!(l[0].target, file("/etc/hostname", None));
            assert_eq!(l[0].kind, Kind::Path);
            let l = find_links("file:///ws/src/main.rs:3", r);
            assert_eq!(l[0].target, file("/ws/src/main.rs", Some((3, 1))));
            let l = find_links("file:///gone", r);
            assert_eq!(l[0].target, Target::Url("file:///gone".into()));
        });
    }

    #[test]
    fn brackets_and_punctuation_round_a_path_are_not_part_of_it() {
        with(FILES, |r| {
            let l = find_links("(lib/mod.rs:3), and", r);
            assert_eq!(l[0].range, 1..13);
            let l = find_links("at /etc/hostname.", r);
            assert_eq!(l[0].range, 3..16);
        });
    }

    #[test]
    fn relative_paths_try_each_base_in_order() {
        with(&["/ws/src/a/b.rs", "/ws/a/b.rs", "/ws/c/d.rs"], |r| {
            let l = find_links("a/b.rs:1 c/d.rs:2", r);
            assert_eq!(l[0].target, file("/ws/src/a/b.rs", Some((1, 1))));
            assert_eq!(l[1].target, file("/ws/c/d.rs", Some((2, 1))));
        });
    }

    #[test]
    fn ranges_are_chars_not_bytes() {
        with(FILES, |r| {
            let l = find_links("é→ https://example.org/", r);
            assert_eq!(l[0].range, 3..23);
        });
    }

    fn grid(cols: usize, rows: &[(&str, bool)]) -> Snapshot {
        let blank = Cell {
            c: ' ',
            fg: Color::Foreground,
            bg: Color::Background,
            flags: CellFlags::default(),
            selected: false,
            hyperlink: None,
        };
        let mut cells = vec![blank; cols * rows.len()];
        for (r, (text, _)) in rows.iter().enumerate() {
            let mut col = 0;
            for c in text.chars() {
                let wide = c == '漢';
                cells[r * cols + col].c = c;
                cells[r * cols + col].flags.wide = wide;
                col += 1;
                if wide {
                    cells[r * cols + col].flags.spacer = true;
                    col += 1;
                }
            }
        }
        Snapshot {
            cols,
            rows: rows.len(),
            cells,
            cursor: None,
            display_offset: 0,
            above: 0,
            first_y: 0.,
            history: 0,
            modes: Modes::default(),
            matches: Vec::new(),
            wrapped: rows.iter().map(|(_, w)| *w).collect(),
            hyperlinks: Vec::new(),
            lead: Vec::new(),
            tail: Vec::new(),
        }
    }

    #[test]
    fn a_path_wrapped_over_two_rows_is_one_link() {
        with(FILES, |r| {
            let snap = grid(10, &[("x /ws/src/", true), ("main.rs:2 ", false)]);
            let links = grid_links(&snap, r);
            assert_eq!(links.len(), 1);
            assert_eq!(links[0].spans, vec![(0, 2..10), (1, 0..9)]);
            assert_eq!(links[0].target, file("/ws/src/main.rs", Some((2, 1))));
            assert!(links[0].contains(1, 3));
            assert!(!links[0].contains(1, 9));
        });
    }

    /// `rows` as the cells of rows past an edge.
    fn edge(cols: usize, rows: &[&str]) -> Vec<Cell> {
        let rows: Vec<(&str, bool)> = rows.iter().map(|r| (*r, true)).collect();
        grid(cols, &rows).cells
    }

    #[test]
    fn a_line_the_views_edges_cut_is_read_whole() {
        with(FILES, |r| {
            // The path's first row is above the view: its rest is still a
            // link, on the rows shown only (the walk: plain text before).
            let mut snap = grid(10, &[("main.rs:2 ", false), ("next      ", false)]);
            snap.lead = edge(10, &["x /ws/src/"]);
            let links = grid_links(&snap, r);
            assert_eq!(links.len(), 1);
            assert_eq!(links[0].spans, vec![(0, 0..9)]);
            assert_eq!(links[0].target, file("/ws/src/main.rs", Some((2, 1))));
            // An underlined URL going on below the view.
            let mut snap = grid(10, &[("top       ", false), ("see https:", true)]);
            snap.tail = edge(10, &["//a.org/xy", "z end     "]);
            let links = grid_links(&snap, r);
            assert_eq!(links.len(), 1);
            assert_eq!(links[0].spans, vec![(1, 4..10)]);
            assert_eq!(links[0].target, Target::Url("https://a.org/xyz".into()));
            assert_eq!(links[0].kind, Kind::Underlined);
            // The tail is read only when the last row wraps on, the lead only
            // into the first row; a link wholly past the edges is none.
            let mut snap = grid(10, &[("https://b.", false)]);
            snap.tail = edge(10, &["org/      "]);
            assert_eq!(
                grid_links(&snap, r)[0].target,
                Target::Url("https://b".into())
            );
            let mut snap = grid(10, &[("bc        ", false)]);
            snap.lead = edge(10, &["see https:", "//c.org/ a"]);
            assert!(grid_links(&snap, r).is_empty());
            // A program's hyperlink cut by the top keeps its URI.
            let mut snap = grid(10, &[("rest here ", false)]);
            snap.lead = edge(10, &["link text "]);
            for col in 0..10 {
                snap.lead[col].hyperlink = Some(0);
            }
            for col in 0..4 {
                snap.cells[col].hyperlink = Some(0);
            }
            snap.hyperlinks = vec!["https://d.org/".into()];
            let links = grid_links(&snap, r);
            assert_eq!(links[0].spans, vec![(0, 0..4)]);
            assert_eq!(links[0].target, Target::Url("https://d.org/".into()));
        });
    }

    #[test]
    fn a_wide_character_counts_its_two_cells() {
        with(FILES, |r| {
            let snap = grid(30, &[("漢 https://example.org/", false)]);
            let links = grid_links(&snap, r);
            assert_eq!(links[0].spans, vec![(0, 3..23)]);
        });
    }

    #[test]
    fn a_programs_hyperlink_wins_over_what_its_text_reads_as() {
        with(FILES, |r| {
            let mut snap = grid(30, &[("docs https://a.org/ end", false)]);
            for col in 0..19 {
                snap.cells[col].hyperlink = Some(0);
            }
            snap.hyperlinks = vec!["https://b.org/".into()];
            let links = grid_links(&snap, r);
            assert_eq!(links.len(), 1);
            assert_eq!(links[0].spans, vec![(0, 0..19)]);
            assert_eq!(links[0].target, Target::Url("https://b.org/".into()));
        });
    }
}
