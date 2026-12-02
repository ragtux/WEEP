//! What the Search tool shows of a search, as plain values (M10, the
//! search-forms lane; `docs/fleet-probe.md`, "M10 forms: search-forms"):
//!
//! - [`counter`]: the line over the results, in Fleet's words ("8 results in
//!   1 file", "1 results in 1 file", "0 results").
//! - [`result_rows`]: the result tree. Fleet lists a row per *match* (a line
//!   with two matches is two rows, each showing its own); with "Group By:
//!   Folder" a folder row for the workspace heads them, and a folder that
//!   holds more than one matching file gets a row of its own under it.
//! - [`match_window`]: which part of a long line a match row shows, so the
//!   match is in view (Fleet shifts such a line left, with no ellipsis).
//! - [`QueryHistory`]: the queries the field's placeholder offers through
//!   Alt+Up ("Search (Alt+Up for history)"), `go-to-prev-history-item` and
//!   `go-to-next-history-item` in Fleet's keymap.

use crate::grep::FileMatches;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The line over the results: Fleet's words, its plural always "results"
/// (it printed "1 results in 1 file"), "file" or "files" by the count.
pub fn counter(matches: usize, files: usize) -> String {
    if matches == 0 {
        return "0 results".into();
    }
    let noun = if files == 1 { "file" } else { "files" };
    format!("{matches} results in {files} {noun}")
}

/// One row of the result tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResultRow {
    /// A folder (Group By: Folder): its path relative to the root (empty for
    /// the root itself), its depth and the matches under it.
    Folder {
        dir: PathBuf,
        depth: usize,
        count: usize,
    },
    /// A file: its index in the results and its depth.
    File { file: usize, depth: usize },
    /// A match: the file's index, the line's index in it, the match's index
    /// in that line, and the depth of the row.
    Match {
        file: usize,
        line: usize,
        range: usize,
        depth: usize,
    },
}

impl ResultRow {
    pub fn depth(&self) -> usize {
        match self {
            ResultRow::Folder { depth, .. }
            | ResultRow::File { depth, .. }
            | ResultRow::Match { depth, .. } => *depth,
        }
    }
}

/// The rows the results show: the files in their order (a folder row first
/// for the root and for each folder with more than one matching file, when
/// `group_by_folder`), each followed by its matches unless `collapsed` says
/// so. `collapsed` gets a folder's path relative to the root (empty for the
/// root) or a file's full path.
pub fn result_rows(
    files: &[FileMatches],
    root: &Path,
    group_by_folder: bool,
    collapsed: &dyn Fn(&Path) -> bool,
) -> Vec<ResultRow> {
    let mut rows = Vec::new();
    let push_file = |rows: &mut Vec<ResultRow>, f: usize, depth: usize| {
        rows.push(ResultRow::File { file: f, depth });
        if collapsed(&files[f].path) {
            return;
        }
        for (l, line) in files[f].lines.iter().enumerate() {
            for r in 0..line.ranges.len() {
                rows.push(ResultRow::Match {
                    file: f,
                    line: l,
                    range: r,
                    depth: depth + 1,
                });
            }
        }
    };
    if !group_by_folder {
        for f in 0..files.len() {
            push_file(&mut rows, f, 0);
        }
        return rows;
    }
    if files.is_empty() {
        return rows;
    }
    // Folders in the order of their first file; a folder of one file leaves
    // that file directly under the root.
    let mut dirs: BTreeMap<PathBuf, Vec<usize>> = BTreeMap::new();
    let mut order: Vec<PathBuf> = Vec::new();
    for (f, file) in files.iter().enumerate() {
        let dir = file
            .path
            .strip_prefix(root)
            .unwrap_or(&file.path)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        if !dirs.contains_key(&dir) {
            order.push(dir.clone());
        }
        dirs.entry(dir).or_default().push(f);
    }
    let total = files.iter().map(FileMatches::count).sum();
    rows.push(ResultRow::Folder {
        dir: PathBuf::new(),
        depth: 0,
        count: total,
    });
    if collapsed(Path::new("")) {
        return rows;
    }
    for dir in order {
        let members = &dirs[&dir];
        if dir.as_os_str().is_empty() || members.len() == 1 {
            for &f in members {
                push_file(&mut rows, f, 1);
            }
            continue;
        }
        let count = members.iter().map(|&f| files[f].count()).sum();
        rows.push(ResultRow::Folder {
            dir: dir.clone(),
            depth: 1,
            count,
        });
        if collapsed(&dir) {
            continue;
        }
        for &f in members {
            push_file(&mut rows, f, 2);
        }
    }
    rows
}

/// The part of `text` a match row shows when it holds `width` characters:
/// the char offset to start at. A match whose end fits stays at the line's
/// start; one further right moves the line left so the match ends `margin`
/// characters before the row's end (or starts at the row's start when it is
/// longer than the row).
pub fn match_window(
    text: &str,
    range: std::ops::Range<usize>,
    width: usize,
    margin: usize,
) -> usize {
    let start = text.get(..range.start).map_or(0, |s| s.chars().count());
    let end = text.get(..range.end).map_or(start, |s| s.chars().count());
    if width == 0 || end <= width {
        return 0;
    }
    let want = (end + margin).saturating_sub(width);
    want.min(start)
}

/// The query history behind Alt+Up and Alt+Down: the newest last, no
/// repeats, at most `HISTORY_LIMIT` (an estimate: Fleet's own limit was not
/// seen). A query typed on from the last one (or cut back to a prefix of it)
/// replaces it, so typing `Rec`, `Reco`, `Record` keeps one entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueryHistory {
    entries: Vec<String>,
    /// While stepping: the entry shown, and the text the field had before.
    cursor: Option<usize>,
    draft: String,
}

pub const HISTORY_LIMIT: usize = 50;

impl QueryHistory {
    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    /// A searched query goes in (stepping ends).
    pub fn record(&mut self, query: &str) {
        self.cursor = None;
        if query.trim().is_empty() {
            return;
        }
        if let Some(last) = self.entries.last() {
            if last == query {
                return;
            }
            if query.starts_with(last.as_str()) || last.starts_with(query) {
                self.entries.pop();
            }
        }
        self.entries.retain(|e| e != query);
        self.entries.push(query.to_string());
        if self.entries.len() > HISTORY_LIMIT {
            let extra = self.entries.len() - HISTORY_LIMIT;
            self.entries.drain(..extra);
        }
    }

    /// Alt+Up: the entry before the one shown (the newest at first), with
    /// `current` (the field's text) kept to come back to. `None` when there
    /// is nothing older.
    pub fn older(&mut self, current: &str) -> Option<&str> {
        let next = match self.cursor {
            None => {
                // The newest entry is what the field already shows after a
                // search: start one further back then.
                let mut ix = self.entries.len().checked_sub(1)?;
                if self.entries[ix] == current {
                    ix = ix.checked_sub(1)?;
                }
                self.draft = current.to_string();
                ix
            }
            Some(ix) => ix.checked_sub(1)?,
        };
        self.cursor = Some(next);
        Some(&self.entries[next])
    }

    /// Alt+Down: the entry after the one shown, then the text the field had
    /// before stepping began. `None` when not stepping.
    pub fn newer(&mut self) -> Option<&str> {
        let ix = self.cursor?;
        if ix + 1 < self.entries.len() {
            self.cursor = Some(ix + 1);
            Some(&self.entries[ix + 1])
        } else {
            self.cursor = None;
            Some(&self.draft)
        }
    }

    /// The entry Alt+Up or Alt+Down put in the field, while stepping: a
    /// search of it does not go into the history again.
    pub fn shown(&self) -> Option<&str> {
        self.cursor.map(|ix| self.entries[ix].as_str())
    }

    /// The field was edited by hand: stepping ends.
    pub fn stop(&mut self) {
        self.cursor = None;
    }
}

/// The link under Goto's "Nothing found" when the search had a filter:
/// Fleet's words, and the fields a click empties (the search then runs
/// again without them). The Search tool in a panel shows no link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Widen {
    /// "In folder" was set: "Search in the whole project".
    WholeProject,
    /// The file mask was set: "Search without file mask".
    WithoutMask,
    /// Both: "Search without filters".
    WithoutFilters,
}

impl Widen {
    /// What `folder` and `mask` (the fields' text) call for; None with
    /// neither set (Fleet's "Nothing found" stands alone then).
    pub fn of(folder: &str, mask: &str) -> Option<Widen> {
        match (!folder.trim().is_empty(), !mask.trim().is_empty()) {
            (true, true) => Some(Widen::WithoutFilters),
            (true, false) => Some(Widen::WholeProject),
            (false, true) => Some(Widen::WithoutMask),
            (false, false) => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Widen::WholeProject => "Search in the whole project",
            Widen::WithoutMask => "Search without file mask",
            Widen::WithoutFilters => "Search without filters",
        }
    }

    /// Whether a click empties the folder field and the mask field.
    pub fn clears(self) -> (bool, bool) {
        match self {
            Widen::WholeProject => (true, false),
            Widen::WithoutMask => (false, true),
            Widen::WithoutFilters => (true, true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grep::LineMatch;

    #[test]
    fn nothing_found_offers_to_drop_the_filters_set() {
        assert_eq!(Widen::of("", ""), None);
        assert_eq!(Widen::of("  ", ""), None);
        let folder = Widen::of("nope", "").unwrap();
        assert_eq!(folder.label(), "Search in the whole project");
        assert_eq!(folder.clears(), (true, false));
        let mask = Widen::of("", "*.zz").unwrap();
        assert_eq!(mask.label(), "Search without file mask");
        assert_eq!(mask.clears(), (false, true));
        let both = Widen::of("nope", "*.zz").unwrap();
        assert_eq!(both.label(), "Search without filters");
        assert_eq!(both.clears(), (true, true));
    }

    fn file(path: &str, lines: &[(usize, usize)]) -> FileMatches {
        FileMatches {
            path: PathBuf::from(path),
            lines: lines
                .iter()
                .map(|&(row, n)| LineMatch {
                    row,
                    text: "x".repeat(10),
                    ranges: (0..n).map(|i| i..i + 1).collect(),
                })
                .collect(),
        }
    }

    #[test]
    fn counter_in_fleets_words() {
        assert_eq!(counter(8, 1), "8 results in 1 file");
        assert_eq!(counter(1, 1), "1 results in 1 file");
        assert_eq!(counter(21, 8), "21 results in 8 files");
        assert_eq!(counter(0, 0), "0 results");
    }

    #[test]
    fn a_row_per_match() {
        let files = [file("/w/src/main.rs", &[(1, 1), (6, 2)])];
        let rows = result_rows(&files, Path::new("/w"), false, &|_| false);
        assert_eq!(rows.len(), 1 + 3);
        assert_eq!(rows[0], ResultRow::File { file: 0, depth: 0 });
        assert_eq!(
            rows[3],
            ResultRow::Match {
                file: 0,
                line: 1,
                range: 1,
                depth: 1
            }
        );
        let folded = result_rows(&files, Path::new("/w"), false, &|p| {
            p == Path::new("/w/src/main.rs")
        });
        assert_eq!(folded.len(), 1);
    }

    #[test]
    fn grouped_by_folder() {
        // As Fleet showed it: the root's row, a folder of several files with
        // its own row, a lone file in `src` straight under the root.
        let files = [
            file("/w/.git/hooks/a.sample", &[(0, 2)]),
            file("/w/.git/hooks/b.sample", &[(0, 1)]),
            file("/w/src/main.rs", &[(3, 1)]),
            file("/w/Cargo.toml", &[(0, 1)]),
        ];
        let rows = result_rows(&files, Path::new("/w"), true, &|_| false);
        assert_eq!(
            rows[0],
            ResultRow::Folder {
                dir: PathBuf::new(),
                depth: 0,
                count: 5
            }
        );
        assert_eq!(
            rows[1],
            ResultRow::Folder {
                dir: PathBuf::from(".git/hooks"),
                depth: 1,
                count: 3
            }
        );
        assert_eq!(rows[2], ResultRow::File { file: 0, depth: 2 });
        assert_eq!(rows[3].depth(), 3);
        let main = rows
            .iter()
            .position(|r| *r == ResultRow::File { file: 2, depth: 1 });
        assert!(main.is_some());
        assert!(rows.contains(&ResultRow::File { file: 3, depth: 1 }));
        // Folding a folder hides its files; folding the root hides all.
        let folded = result_rows(&files, Path::new("/w"), true, &|p| {
            p == Path::new(".git/hooks")
        });
        assert!(!folded.contains(&ResultRow::File { file: 0, depth: 2 }));
        let root = result_rows(&files, Path::new("/w"), true, &|p| p.as_os_str().is_empty());
        assert_eq!(root.len(), 1);
        assert!(result_rows(&[], Path::new("/w"), true, &|_| false).is_empty());
    }

    #[test]
    fn long_lines_shift_to_their_match() {
        let text = "index.insert(i, Record::new(i, &format!(\"record-{i}\")));";
        let first = text.find("Record").unwrap();
        assert_eq!(match_window(text, first..first + 6, 40, 4), 0);
        let second = text.find("record").unwrap();
        let start = match_window(text, second..second + 6, 40, 4);
        let end = text[..second + 6].chars().count();
        assert_eq!(start, end + 4 - 40);
        // A match longer than the row starts at the row's start.
        assert_eq!(match_window(text, 2..text.len(), 10, 4), 2);
        // Multi-byte text counts characters.
        assert_eq!(match_window("ééééé x", 11..12, 4, 0), 3);
    }

    #[test]
    fn history_steps_back_and_forth() {
        let mut h = QueryHistory::default();
        h.record("Rec");
        h.record("Record");
        h.record("impl");
        h.record("");
        assert_eq!(h.entries(), ["Record", "impl"]);
        // After a search the field shows the newest: Alt+Up goes one back.
        assert_eq!(h.older("impl"), Some("Record"));
        assert_eq!(h.shown(), Some("Record"));
        assert_eq!(h.older("Record"), None);
        assert_eq!(h.newer(), Some("impl"));
        assert_eq!(h.newer(), Some("impl"));
        assert_eq!(h.newer(), None);
        // From a fresh text: the newest first, and back to that text.
        assert_eq!(h.older("draft"), Some("impl"));
        assert_eq!(h.newer(), Some("draft"));
        // A query searched again moves to the end.
        h.record("Record");
        assert_eq!(h.entries(), ["impl", "Record"]);
        h.stop();
        assert_eq!(h.newer(), None);
    }

    #[test]
    fn history_is_bounded() {
        let mut h = QueryHistory::default();
        for i in 0..(HISTORY_LIMIT + 5) {
            h.record(&format!("q{i}x"));
        }
        assert_eq!(h.entries().len(), HISTORY_LIMIT);
        assert_eq!(h.entries()[0], "q5x");
    }
}
