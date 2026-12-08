//! Every problem WEEP knows in a workspace (M12, the Problems tool;
//! `problems_tool.rs` draws it, `workspace/problems.rs` fills it). Plain
//! data, no gpui.
//!
//! Three layers, each kept by file:
//!
//! - **published**: what a language server published for a file, by the
//!   server (its row's id and the folder it runs in). A server publishes
//!   for files that are not open (rust-analyzer's check does, for the
//!   whole workspace); a publish replaces that server's list for the file
//!   and an empty one takes it away, as the server means it. What a server
//!   answered when asked (`textDocument/diagnostic`) is a list of its own
//!   beside that: rust-analyzer does both for one file, its check's
//!   problems only in what it publishes. A server that stops takes all of
//!   its lists with it.
//! - **open**: an open document's problems as the document has them: moved
//!   through the edits, the parser's syntax problems and what is not a
//!   server's (the SQL inspections) included, each with the source that
//!   set it.
//! - **build**: the latest build's compiler messages.
//!
//! One problem is shown once ([`Store::files`]): an open file's problems
//! are the document's, and of what was published for it only the lists of
//! servers the document holds nothing from are added (a file opened after
//! a check ran, before its server published for it again); a build's
//! message that a server or the document already reports on the same line
//! is left out.
//!
//! The view's side is here too: the counts, the severity filter, the
//! order and the rows ([`rows`]).

use crate::document::Severity;
use crate::editor::problems::ProblemSort;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// One problem at a place in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// 0-based.
    pub line: u32,
    /// 0-based, in chars (a closed file's is in the units its server
    /// counts in, which are chars wherever UTF-32 was agreed on).
    pub column: u32,
    pub severity: Severity,
    pub message: String,
    /// Who says so: the server's own word (`rustc`, `clippy`, `eslint`),
    /// else the server's or the checker's name; empty when unknown.
    pub source: String,
    /// `E0308`, `unused_mut`, `no-var`.
    pub code: Option<String>,
}

impl Entry {
    /// The message's first line, what two reports of one problem share
    /// (a server appends the span's label to the compiler's message).
    fn headline(&self) -> String {
        let first = self.message.lines().map(str::trim).find(|l| !l.is_empty());
        first.unwrap_or_default().to_lowercase()
    }

    /// The source and the code as a row shows them: `rustc E0308`.
    pub fn origin(&self) -> String {
        match (&self.code, self.source.is_empty()) {
            // `clippy::needless_return` names its tool itself.
            (Some(code), false) if code.starts_with(&format!("{}::", self.source)) => code.clone(),
            (Some(code), false) => format!("{} {code}", self.source),
            (Some(code), true) => code.clone(),
            (None, _) => self.source.clone(),
        }
    }

    /// `:line:column`, 1-based.
    pub fn place(&self) -> String {
        format!(":{}:{}", self.line + 1, self.column + 1)
    }
}

/// A running server: its row's id and the folder it was started in.
pub type ServerKey = (String, PathBuf);

/// One server's list for a file.
#[derive(Clone, Debug)]
struct Published {
    server: ServerKey,
    /// The list was asked for (a pull), so the server never takes it back
    /// by itself: it goes when the file closes.
    pulled: bool,
    entries: Vec<Entry>,
}

/// An open document's problems.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenFile {
    pub entries: Vec<Entry>,
    /// The ids of the servers the document holds problems from (an empty
    /// list of a server that published is held too).
    pub servers: Vec<String>,
}

/// A file with its problems, as the tool lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileProblems {
    pub path: PathBuf,
    pub entries: Vec<Entry>,
}

#[derive(Default)]
pub struct Store {
    published: BTreeMap<PathBuf, Vec<Published>>,
    open: BTreeMap<PathBuf, OpenFile>,
    build: BTreeMap<PathBuf, Vec<Entry>>,
}

impl Store {
    /// `server` published `entries` for `path`, or with `pulled` answered
    /// a request with them: they replace its last list of that kind
    /// there, and none takes the list away. Whether anything changed.
    pub fn publish(
        &mut self,
        path: &Path,
        server: ServerKey,
        pulled: bool,
        entries: Vec<Entry>,
    ) -> bool {
        let lists = self.published.entry(path.to_path_buf()).or_default();
        let at = lists
            .iter()
            .position(|p| p.server == server && p.pulled == pulled);
        let changed = match (at, entries.is_empty()) {
            (None, true) => false,
            (Some(ix), true) => {
                lists.remove(ix);
                true
            }
            (Some(ix), false) => {
                let same = lists[ix].entries == entries;
                lists[ix].entries = entries;
                !same
            }
            (None, false) => {
                lists.push(Published {
                    server,
                    pulled,
                    entries,
                });
                true
            }
        };
        if lists.is_empty() {
            self.published.remove(path);
        }
        changed
    }

    /// The server of `id` in `root` stopped: its lists go.
    pub fn server_stopped(&mut self, id: &str, root: &Path) -> bool {
        self.retain_published(|p| !(p.server.0 == id && p.server.1 == root))
    }

    /// Every server stopped (Smart Mode went off, or the servers start
    /// over).
    pub fn servers_stopped(&mut self) -> bool {
        let had = !self.published.is_empty();
        self.published.clear();
        had
    }

    /// The last tab on `path` closed: the lists that were asked for go
    /// (their server will not take them back); what a server published by
    /// itself stays until it says otherwise.
    pub fn closed(&mut self, path: &Path) -> bool {
        let Some(lists) = self.published.get_mut(path) else {
            return false;
        };
        let before = lists.len();
        lists.retain(|p| !p.pulled);
        let changed = lists.len() != before;
        if lists.is_empty() {
            self.published.remove(path);
        }
        changed
    }

    fn retain_published(&mut self, keep: impl Fn(&Published) -> bool) -> bool {
        let mut changed = false;
        self.published.retain(|_, lists| {
            let before = lists.len();
            lists.retain(&keep);
            changed |= lists.len() != before;
            !lists.is_empty()
        });
        changed
    }

    /// The open documents' problems, all of them: a file not named is not
    /// open any more.
    pub fn set_open(&mut self, open: BTreeMap<PathBuf, OpenFile>) -> bool {
        let changed = self.open != open;
        self.open = open;
        changed
    }

    /// A build ended with these messages: they replace the last build's.
    pub fn set_build(&mut self, messages: Vec<(PathBuf, Entry)>) -> bool {
        let mut build: BTreeMap<PathBuf, Vec<Entry>> = BTreeMap::new();
        for (path, entry) in messages {
            let entries = build.entry(path).or_default();
            if !entries.contains(&entry) {
                entries.push(entry);
            }
        }
        let changed = self.build != build;
        self.build = build;
        changed
    }

    /// `path`'s text was edited: what the last build said of it is of
    /// another text (the lines no longer match, the problem may be gone).
    pub fn edited(&mut self, path: &Path) -> bool {
        self.build.remove(path).is_some()
    }

    /// Files were deleted, renamed or moved: what is kept for a path that
    /// `exists` no longer finds goes (a server publishes again under a
    /// new name).
    pub fn forget_missing(&mut self, exists: impl Fn(&Path) -> bool) -> bool {
        let before = self.published.len() + self.build.len();
        self.published.retain(|path, _| exists(path));
        self.build.retain(|path, _| exists(path));
        before != self.published.len() + self.build.len()
    }

    /// Every file with a problem, by path, each file's problems by line
    /// and column, one problem once.
    pub fn files(&self) -> Vec<FileProblems> {
        let mut paths: Vec<&PathBuf> = self
            .published
            .keys()
            .chain(self.open.keys())
            .chain(self.build.keys())
            .collect();
        paths.sort();
        paths.dedup();
        paths
            .into_iter()
            .filter_map(|path| {
                let entries = self.merged(path);
                (!entries.is_empty()).then(|| FileProblems {
                    path: path.clone(),
                    entries,
                })
            })
            .collect()
    }

    fn merged(&self, path: &Path) -> Vec<Entry> {
        let mut entries: Vec<Entry> = Vec::new();
        let open = self.open.get(path);
        if let Some(open) = open {
            entries.extend(open.entries.iter().cloned());
        }
        for list in self.published.get(path).into_iter().flatten() {
            // The document has this server's problems itself.
            if open.is_some_and(|o| o.servers.contains(&list.server.0)) {
                continue;
            }
            for entry in &list.entries {
                if !entries.contains(entry) {
                    entries.push(entry.clone());
                }
            }
        }
        // A build's message a server (or the document) reports too: the
        // same line, the same first line of words.
        let known: HashSet<(u32, String)> =
            entries.iter().map(|e| (e.line, e.headline())).collect();
        for entry in self.build.get(path).into_iter().flatten() {
            if !known.contains(&(entry.line, entry.headline())) {
                entries.push(entry.clone());
            }
        }
        entries.sort_by_key(|e| (e.line, e.column));
        entries
    }
}

// ---- the view's side ----------------------------------------------------------------

/// How many problems of each kind there are; weak warnings and infos
/// count together, as the problems widget's grey tag has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub errors: usize,
    pub warnings: usize,
    pub others: usize,
}

impl Counts {
    pub fn of(files: &[FileProblems]) -> Counts {
        let mut counts = Counts::default();
        for entry in files.iter().flat_map(|f| &f.entries) {
            match Kind::of(entry.severity) {
                Kind::Error => counts.errors += 1,
                Kind::Warning => counts.warnings += 1,
                Kind::Other => counts.others += 1,
            }
        }
        counts
    }

    pub fn total(&self) -> usize {
        self.errors + self.warnings + self.others
    }

    pub fn get(&self, kind: Kind) -> usize {
        match kind {
            Kind::Error => self.errors,
            Kind::Warning => self.warnings,
            Kind::Other => self.others,
        }
    }
}

/// The three kinds the header counts and the filter tells apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Error,
    Warning,
    /// Weak warnings and infos.
    Other,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Error, Kind::Warning, Kind::Other];

    pub fn of(severity: Severity) -> Kind {
        match severity {
            Severity::Error => Kind::Error,
            Severity::Warning => Kind::Warning,
            Severity::Weak | Severity::Info => Kind::Other,
        }
    }

    /// "1 error", "3 warnings", "2 weak warnings".
    pub fn counted(self, n: usize) -> String {
        let word = match self {
            Kind::Error => "error",
            Kind::Warning => "warning",
            Kind::Other => "weak warning",
        };
        if n == 1 {
            format!("1 {word}")
        } else {
            format!("{n} {word}s")
        }
    }
}

/// Which kinds are listed. All of them to begin with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filter {
    pub errors: bool,
    pub warnings: bool,
    pub others: bool,
}

impl Default for Filter {
    fn default() -> Filter {
        Filter {
            errors: true,
            warnings: true,
            others: true,
        }
    }
}

impl Filter {
    pub fn shows(&self, kind: Kind) -> bool {
        match kind {
            Kind::Error => self.errors,
            Kind::Warning => self.warnings,
            Kind::Other => self.others,
        }
    }

    /// Errors are always listed (both IDEs probed hide every kind but
    /// them).
    pub fn toggle(&mut self, kind: Kind) {
        match kind {
            Kind::Error => {}
            Kind::Warning => self.warnings = !self.warnings,
            Kind::Other => self.others = !self.others,
        }
    }
}

/// A row of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// A file's row: its index in the files, how many of its problems the
    /// filter lets through, and whether its problems are shown.
    File {
        file: usize,
        count: usize,
        open: bool,
    },
    /// One problem: its file's index and its own among the file's entries.
    Problem { file: usize, entry: usize },
}

fn severity_rank(severity: Severity) -> u8 {
    match severity {
        Severity::Error => 0,
        Severity::Warning => 1,
        Severity::Weak => 2,
        Severity::Info => 3,
    }
}

/// The rows for `files`: each file with a problem `filter` lets through,
/// then (unless the file is in `collapsed`) those problems, by place or
/// the worst first (the problems widget's two orders).
pub fn rows(
    files: &[FileProblems],
    filter: Filter,
    sort: ProblemSort,
    collapsed: &HashSet<PathBuf>,
) -> Vec<Row> {
    let mut rows = Vec::new();
    for (file, f) in files.iter().enumerate() {
        let mut shown: Vec<usize> = (0..f.entries.len())
            .filter(|&i| filter.shows(Kind::of(f.entries[i].severity)))
            .collect();
        if shown.is_empty() {
            continue;
        }
        if sort == ProblemSort::Severity {
            // Stable: the place decides within a severity.
            shown.sort_by_key(|&i| severity_rank(f.entries[i].severity));
        }
        let open = !collapsed.contains(&f.path);
        rows.push(Row::File {
            file,
            count: shown.len(),
            open,
        });
        if open {
            rows.extend(shown.into_iter().map(|entry| Row::Problem { file, entry }));
        }
    }
    rows
}

/// A file's row in words: its name, and the folder it is in under `root`
/// (empty for a file at the root; the whole folder for one outside).
pub fn file_label(path: &Path, root: &Path) -> (String, String) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());
    let folder = path.parent().unwrap_or(Path::new(""));
    let folder = folder.strip_prefix(root).unwrap_or(folder);
    (name, folder.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(line: u32, severity: Severity, message: &str, source: &str) -> Entry {
        Entry {
            line,
            column: 4,
            severity,
            message: message.to_string(),
            source: source.to_string(),
            code: None,
        }
    }

    fn ra() -> ServerKey {
        ("rust-analyzer".to_string(), PathBuf::from("/w"))
    }

    fn eslint() -> ServerKey {
        ("eslint".to_string(), PathBuf::from("/w"))
    }

    fn words(store: &Store) -> Vec<String> {
        let files = store.files();
        let all = files.iter().flat_map(|f| {
            f.entries
                .iter()
                .map(move |e| format!("{}{} {}", f.path.display(), e.place(), e.message))
        });
        all.collect()
    }

    #[test]
    fn a_server_publishes_for_closed_files_and_takes_back_what_it_clears() {
        let mut store = Store::default();
        let (a, b) = (Path::new("/w/src/a.rs"), Path::new("/w/src/b.rs"));
        let unused = entry(2, Severity::Warning, "unused variable: `x`", "rustc");
        let wrong = entry(7, Severity::Error, "mismatched types", "rustc");
        assert!(store.publish(b, ra(), false, vec![wrong.clone()]));
        assert!(store.publish(a, ra(), false, vec![wrong.clone(), unused.clone()]));
        // Files by path, a file's problems by place.
        assert_eq!(
            words(&store),
            [
                "/w/src/a.rs:3:5 unused variable: `x`",
                "/w/src/a.rs:8:5 mismatched types",
                "/w/src/b.rs:8:5 mismatched types",
            ]
        );
        // The same list again changes nothing; a new one replaces the old.
        assert!(!store.publish(b, ra(), false, vec![wrong.clone()]));
        assert!(store.publish(a, ra(), false, vec![unused]));
        assert_eq!(store.files()[0].entries.len(), 1);
        // An empty list clears the file, and one for a file never named
        // is nothing.
        assert!(store.publish(a, ra(), false, Vec::new()));
        assert!(!store.publish(a, ra(), false, Vec::new()));
        assert_eq!(words(&store), ["/w/src/b.rs:8:5 mismatched types"]);
    }

    #[test]
    fn a_server_that_stops_takes_its_own_lists_only() {
        let mut store = Store::default();
        let a = Path::new("/w/a.js");
        store.publish(
            a,
            ("typescript".into(), "/w".into()),
            false,
            vec![entry(1, Severity::Error, "no such name", "ts")],
        );
        store.publish(
            a,
            eslint(),
            true,
            vec![entry(3, Severity::Warning, "unexpected var", "eslint")],
        );
        // The same server in another folder is another process.
        assert!(!store.server_stopped("typescript", Path::new("/elsewhere")));
        assert!(store.server_stopped("typescript", Path::new("/w")));
        assert_eq!(words(&store), ["/w/a.js:4:5 unexpected var"]);
        assert!(store.servers_stopped());
        assert!(store.files().is_empty());
        assert!(!store.servers_stopped());
    }

    #[test]
    fn an_open_file_is_counted_once_and_a_closed_one_keeps_what_was_published() {
        let mut store = Store::default();
        let a = Path::new("/w/src/a.rs");
        let wrong = entry(7, Severity::Error, "mismatched types", "rustc");
        store.publish(a, ra(), false, vec![wrong.clone()]);
        // The file opens; its server has not published for it again yet:
        // the document has the parser's problem alone, and the check's
        // stays.
        let syntax = entry(1, Severity::Error, "Syntax error", "syntax");
        let opened = OpenFile {
            entries: vec![syntax.clone()],
            servers: Vec::new(),
        };
        assert!(store.set_open(BTreeMap::from([(a.to_path_buf(), opened)])));
        assert_eq!(store.files()[0].entries.len(), 2);
        // The server published: the document holds its problems, moved two
        // lines down by an edit. The published list is not counted beside.
        let moved = Entry {
            line: 9,
            ..wrong.clone()
        };
        let held = OpenFile {
            entries: vec![moved],
            servers: vec!["rust-analyzer".into()],
        };
        store.set_open(BTreeMap::from([(a.to_path_buf(), held.clone())]));
        assert_eq!(words(&store), ["/w/src/a.rs:10:5 mismatched types"]);
        // The same snapshot again is no change.
        assert!(!store.set_open(BTreeMap::from([(a.to_path_buf(), held)])));
        // A document that holds a server's empty list hides its stale one.
        let clean = OpenFile {
            entries: Vec::new(),
            servers: vec!["rust-analyzer".into()],
        };
        store.set_open(BTreeMap::from([(a.to_path_buf(), clean)]));
        assert!(store.files().is_empty());
        // Closed: what the server last published is there again, once.
        store.set_open(BTreeMap::new());
        assert_eq!(words(&store), ["/w/src/a.rs:8:5 mismatched types"]);
    }

    #[test]
    fn a_pulled_list_goes_when_its_file_closes() {
        let mut store = Store::default();
        let a = Path::new("/w/a.js");
        store.publish(
            a,
            eslint(),
            true,
            vec![entry(3, Severity::Warning, "unexpected var", "eslint")],
        );
        store.publish(
            a,
            ("typescript".into(), "/w".into()),
            false,
            vec![entry(1, Severity::Error, "no such name", "ts")],
        );
        assert!(store.closed(a));
        assert_eq!(words(&store), ["/w/a.js:2:5 no such name"]);
        assert!(!store.closed(a));
        assert!(!store.closed(Path::new("/w/b.js")));
    }

    /// rust-analyzer publishes its own diagnostics with its check's and
    /// answers `textDocument/diagnostic` with its own alone.
    #[test]
    fn an_asked_for_list_leaves_what_the_same_server_published() {
        let mut store = Store::default();
        let a = Path::new("/w/src/a.rs");
        let dead = entry(
            6,
            Severity::Warning,
            "function `oops` is never used",
            "rustc",
        );
        let syntax = entry(11, Severity::Error, "expected an item", "rust-analyzer");
        assert!(store.publish(a, ra(), false, vec![dead.clone(), syntax.clone()]));
        // The answer: the server's own, which shows once.
        assert!(store.publish(a, ra(), true, vec![syntax]));
        assert_eq!(store.files()[0].entries.len(), 2);
        // An empty answer takes back only what was answered.
        assert!(store.publish(a, ra(), true, Vec::new()));
        assert!(!store.publish(a, ra(), true, Vec::new()));
        assert_eq!(
            words(&store),
            [
                "/w/src/a.rs:7:5 function `oops` is never used",
                "/w/src/a.rs:12:5 expected an item"
            ]
        );
        // The file closes: what the server published by itself stays.
        assert!(!store.closed(a));
        assert_eq!(store.files()[0].entries.len(), 2);
        // The server stops: both kinds go.
        store.publish(a, ra(), true, vec![dead]);
        assert!(store.server_stopped("rust-analyzer", Path::new("/w")));
        assert!(store.files().is_empty());
    }

    #[test]
    fn a_builds_message_is_left_out_where_a_server_says_the_same() {
        let mut store = Store::default();
        let (a, b) = (PathBuf::from("/w/src/a.rs"), PathBuf::from("/w/src/b.rs"));
        // The server appends the span's label to the compiler's words.
        let served = entry(
            7,
            Severity::Error,
            "mismatched types\nexpected `u32`, found `&str`",
            "rustc",
        );
        store.publish(&a, ra(), false, vec![served]);
        let built = Entry {
            column: 17,
            ..entry(7, Severity::Error, "mismatched types", "cargo")
        };
        let other = entry(9, Severity::Warning, "unused import", "cargo");
        let messages = vec![
            (a.clone(), built.clone()),
            (a.clone(), other.clone()),
            // Cargo prints a message once per target that compiles the file.
            (a.clone(), other.clone()),
            (b.clone(), built.clone()),
        ];
        assert!(store.set_build(messages.clone()));
        assert!(!store.set_build(messages));
        assert_eq!(
            words(&store),
            [
                "/w/src/a.rs:8:5 mismatched types\nexpected `u32`, found `&str`",
                "/w/src/a.rs:10:5 unused import",
                "/w/src/b.rs:8:18 mismatched types",
            ]
        );
        // An edit to a file: the build knew another text.
        assert!(store.edited(&a));
        assert!(!store.edited(&a));
        assert_eq!(store.files().len(), 2);
        assert_eq!(store.files()[0].entries.len(), 1);
        // The next build replaces the last, and a clean one clears it.
        assert!(store.set_build(Vec::new()));
        assert_eq!(store.files().len(), 1);
    }

    #[test]
    fn deleted_and_renamed_files_are_forgotten() {
        let mut store = Store::default();
        let (a, b) = (PathBuf::from("/w/a.rs"), PathBuf::from("/w/b.rs"));
        let e = entry(0, Severity::Error, "e", "rustc");
        store.publish(&a, ra(), false, vec![e.clone()]);
        store.publish(&b, ra(), false, vec![e.clone()]);
        store.set_build(vec![(a.clone(), entry(3, Severity::Warning, "w", "cargo"))]);
        assert!(!store.forget_missing(|_| true));
        assert!(store.forget_missing(|p| p != a));
        assert_eq!(words(&store), ["/w/b.rs:1:5 e"]);
    }

    #[test]
    fn counts_the_filter_and_the_two_orders() {
        let files = vec![
            FileProblems {
                path: "/w/a.rs".into(),
                entries: vec![
                    entry(1, Severity::Weak, "hint", "rustc"),
                    entry(2, Severity::Warning, "warn", "rustc"),
                    entry(5, Severity::Error, "late", "rustc"),
                    entry(6, Severity::Info, "info", "rustc"),
                    entry(8, Severity::Error, "later", "rustc"),
                ],
            },
            FileProblems {
                path: "/w/b.rs".into(),
                entries: vec![entry(0, Severity::Warning, "warn", "clippy")],
            },
        ];
        let counts = Counts::of(&files);
        assert_eq!(
            counts,
            Counts {
                errors: 2,
                warnings: 2,
                others: 2
            }
        );
        assert_eq!(counts.total(), 6);
        assert_eq!(Kind::Error.counted(counts.errors), "2 errors");
        assert_eq!(Kind::Other.counted(1), "1 weak warning");

        let none = HashSet::new();
        let all = rows(&files, Filter::default(), ProblemSort::LineNumber, &none);
        assert_eq!(all.len(), 8);
        assert_eq!(
            all[0],
            Row::File {
                file: 0,
                count: 5,
                open: true
            }
        );
        // The worst first, by place within a severity.
        let entries = |rows: &[Row]| -> Vec<usize> {
            rows.iter()
                .filter_map(|r| match r {
                    Row::Problem { file: 0, entry } => Some(*entry),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(entries(&all), [0, 1, 2, 3, 4]);
        let worst = rows(&files, Filter::default(), ProblemSort::Severity, &none);
        assert_eq!(entries(&worst), [2, 4, 1, 0, 3]);
        // Errors alone: the file without one is not listed.
        let mut filter = Filter::default();
        filter.toggle(Kind::Warning);
        filter.toggle(Kind::Other);
        // Errors cannot be hidden.
        filter.toggle(Kind::Error);
        assert!(filter.errors);
        let errors = rows(&files, filter, ProblemSort::LineNumber, &none);
        assert_eq!(
            errors,
            [
                Row::File {
                    file: 0,
                    count: 2,
                    open: true
                },
                Row::Problem { file: 0, entry: 2 },
                Row::Problem { file: 0, entry: 4 },
            ]
        );
        // A closed file keeps its row and its count.
        let closed = HashSet::from([PathBuf::from("/w/a.rs")]);
        let folded = rows(&files, Filter::default(), ProblemSort::LineNumber, &closed);
        assert_eq!(
            folded,
            [
                Row::File {
                    file: 0,
                    count: 5,
                    open: false
                },
                Row::File {
                    file: 1,
                    count: 1,
                    open: true
                },
                Row::Problem { file: 1, entry: 0 },
            ]
        );
    }

    #[test]
    fn a_rows_words() {
        let root = Path::new("/w");
        assert_eq!(
            file_label(Path::new("/w/src/bin/a.rs"), root),
            ("a.rs".to_string(), "src/bin".to_string())
        );
        assert_eq!(
            file_label(Path::new("/w/a.rs"), root),
            ("a.rs".to_string(), String::new())
        );
        assert_eq!(
            file_label(Path::new("/elsewhere/a.rs"), root),
            ("a.rs".to_string(), "/elsewhere".to_string())
        );
        let mut e = entry(7, Severity::Error, "mismatched types", "rustc");
        assert_eq!(e.origin(), "rustc");
        e.code = Some("E0308".into());
        assert_eq!(e.origin(), "rustc E0308");
        assert_eq!(e.place(), ":8:5");
        e.source.clear();
        assert_eq!(e.origin(), "E0308");
        e.source = "clippy".into();
        e.code = Some("clippy::needless_return".into());
        assert_eq!(e.origin(), "clippy::needless_return");
    }
}
