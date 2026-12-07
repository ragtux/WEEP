//! The TODO tool's scan (M12): every TODO and FIXME in the workspace's
//! comments, on the Search tool's walk (`.gitignore` and `files.exclude`
//! apply, binary and big files are skipped, open documents' unsaved text
//! is read instead of the disk's) and in its result shape
//! ([`FileMatches`]), so the tool lists them with the Search tool's rows
//! and counter ([`crate::tool`]).
//!
//! - [`TodoPatterns`]: the patterns, `\btodo\b.*` and `\bfixme\b.*` unless
//!   the `weep.todo.patterns` setting gives others; regexes, matched
//!   without regard to case unless a pattern says `(?-i)`. Both are the
//!   IDEs' defaults, case-insensitive in both (the live probe,
//!   `../jetbrains-probe/platform/reports/01-common-tools-live.md`, 4).
//! - [`Comments`]: where a match counts. The caller says, per file: the
//!   comment spans of its syntax tree, the spans [`comment_spans`] finds
//!   from a language's comment marks, or everywhere for a file of no known
//!   language. A match counts when it starts inside a comment.
//! - [`scan`] walks the workspace, can be cancelled, and asks for a file's
//!   comments only when a pattern matched somewhere in it; [`scan_file`]
//!   is the one-file rescan after an edit or a save, and [`put_file`]
//!   lays its result into the list in path order.

use crate::files::walk;
use crate::grep::{read_text, FileMatches, LineMatch};
use regex::{Regex, RegexBuilder};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// The patterns with no `weep.todo.patterns` setting.
pub const DEFAULT_PATTERNS: [&str; 2] = [r"\btodo\b.*", r"\bfixme\b.*"];

/// The compiled patterns, one alternation.
#[derive(Clone, Debug)]
pub struct TodoPatterns {
    re: Option<Regex>,
}

impl Default for TodoPatterns {
    fn default() -> Self {
        let patterns: Vec<String> = DEFAULT_PATTERNS.iter().map(|p| p.to_string()).collect();
        TodoPatterns::new(&patterns).expect("the default patterns compile")
    }
}

impl TodoPatterns {
    /// Compiles `patterns`, each a regex matched without regard to case.
    /// An empty list matches nothing; a pattern that does not compile is
    /// an error naming it, with the regex crate's last line.
    pub fn new(patterns: &[String]) -> Result<TodoPatterns, String> {
        let mut parts = Vec::new();
        for p in patterns.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
            let compiled = RegexBuilder::new(p).case_insensitive(true).build();
            if let Err(e) = compiled {
                let why = e.to_string();
                let why = why
                    .lines()
                    .last()
                    .unwrap_or("bad pattern")
                    .trim()
                    .to_string();
                return Err(format!("TODO pattern {p:?}: {why}"));
            }
            parts.push(format!("(?:{p})"));
        }
        if parts.is_empty() {
            return Ok(TodoPatterns { re: None });
        }
        let re = RegexBuilder::new(&parts.join("|"))
            .case_insensitive(true)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(TodoPatterns { re: Some(re) })
    }

    /// From the setting's value: `None` (no setting) is the default.
    pub fn from_setting(patterns: Option<&[String]>) -> Result<TodoPatterns, String> {
        match patterns {
            Some(p) => TodoPatterns::new(p),
            None => Ok(TodoPatterns::default()),
        }
    }

    /// Whether any pattern matches somewhere in `text`.
    pub fn is_match(&self, text: &str) -> bool {
        self.re.as_ref().is_some_and(|re| re.is_match(text))
    }

    /// The non-empty matches in one line, as byte ranges.
    pub fn find_in_line(&self, line: &str) -> Vec<Range<usize>> {
        let Some(re) = &self.re else {
            return Vec::new();
        };
        re.find_iter(line)
            .filter(|m| m.end() > m.start())
            .map(|m| m.range())
            .collect()
    }
}

/// Where a file's matches count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Comments {
    /// Anywhere: a file of no known language, or of one with no comment
    /// marks, where WEEP cannot tell a comment.
    Everywhere,
    /// Inside these byte ranges of the file's text (in order).
    Spans(Vec<Range<usize>>),
}

impl Comments {
    /// The span holding byte `at`, as `start..end`; `0..usize::MAX` for
    /// [`Comments::Everywhere`].
    fn span_at(&self, at: usize) -> Option<Range<usize>> {
        match self {
            Comments::Everywhere => Some(0..usize::MAX),
            Comments::Spans(spans) => {
                let ix = spans.partition_point(|s| s.end <= at);
                spans.get(ix).filter(|s| s.start <= at).cloned()
            }
        }
    }

    /// Whether byte `at` of the text is in a comment.
    pub fn contains(&self, at: usize) -> bool {
        self.span_at(at).is_some()
    }
}

/// A language's comment marks, from its row in the language table (the
/// line mark without the space the comment toggle writes after it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommentMarks<'a> {
    pub line: Option<&'a str>,
    pub block: Option<(&'a str, &'a str)>,
}

impl CommentMarks<'_> {
    pub fn is_empty(&self) -> bool {
        self.line.is_none() && self.block.is_none()
    }
}

/// The comments of `text` by its marks alone, for a language with no
/// grammar: a line mark to the end of its line, a block from its opening
/// mark to its closing one (not nested; an open block runs to the end).
/// Double-quoted strings are stepped over (a backslash escapes), so a mark
/// inside one starts nothing; other quotes are not, a `'` being a Rust
/// lifetime as often as a string's.
pub fn comment_spans(text: &str, marks: CommentMarks) -> Vec<Range<usize>> {
    let line = marks.line.map(str::trim).filter(|m| !m.is_empty());
    let block = marks
        .block
        .filter(|(open, close)| !open.is_empty() && !close.is_empty());
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &text[i..];
        if line.is_some_and(|m| rest.starts_with(m)) {
            let end = rest.find('\n').map_or(text.len(), |n| i + n);
            out.push(i..end);
            i = end;
            continue;
        }
        if let Some((open, close)) = block.filter(|(open, _)| rest.starts_with(open)) {
            let body = i + open.len();
            let end = text[body..]
                .find(close)
                .map_or(text.len(), |at| body + at + close.len());
            out.push(i..end);
            i = end;
            continue;
        }
        if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                i += if bytes[i] == b'\\' { 2 } else { 1 };
            }
            i += 1;
            continue;
        }
        // To the next character.
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    out
}

/// The matches in `line` (which starts at byte `start` of the text) within
/// its comments, as byte ranges in the line: each comment's part of the
/// line is searched on its own, so a match ends at the comment's end (a
/// `.*` pattern runs no further than its `*/`) and code before a comment
/// (`let todo = 1; // TODO`) cannot swallow the comment's match.
fn in_comments(
    patterns: &TodoPatterns,
    line: &str,
    start: usize,
    comments: &Comments,
) -> Vec<Range<usize>> {
    let end = start + line.len();
    let parts: Vec<Range<usize>> = match comments {
        Comments::Everywhere => std::iter::once(0..line.len()).collect(),
        Comments::Spans(spans) => {
            let first = spans.partition_point(|s| s.end <= start);
            spans[first..]
                .iter()
                .take_while(|s| s.start < end)
                .map(|s| s.start.max(start) - start..s.end.min(end) - start)
                .filter(|r| r.start < r.end)
                .collect()
        }
    };
    let mut out = Vec::new();
    for part in parts {
        let Some(text) = line.get(part.clone()) else {
            continue;
        };
        for r in patterns.find_in_line(text) {
            let end = r.start + trim_close(&text[r.clone()]).len();
            if end > r.start {
                out.push(part.start + r.start..part.start + end);
            }
        }
    }
    out
}

/// A match without the block comment's closing mark it ran into (`*/`,
/// `-->`) and the blanks before it.
fn trim_close(text: &str) -> &str {
    let trimmed = text.trim_end();
    ["*/", "-->"]
        .iter()
        .find_map(|close| trimmed.strip_suffix(close))
        .map_or(trimmed, str::trim_end)
}

/// The matches in `text` that start in a comment, a [`LineMatch`] per line
/// (rows by `\n`, as the Search tool counts them). A TODO's row is the line
/// it starts on, as both IDEs list a block comment's TODO by its first line.
pub fn scan_text(patterns: &TodoPatterns, text: &str, comments: &Comments) -> Vec<LineMatch> {
    let mut out = Vec::new();
    let mut start = 0;
    for (row, raw) in text.split('\n').enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let ranges = in_comments(patterns, line, start, comments);
        if !ranges.is_empty() {
            out.push(LineMatch {
                row,
                text: line.to_string(),
                ranges,
            });
        }
        start += raw.len() + 1;
    }
    out
}

/// What the editor paints with `comment.todo` in `text` (byte ranges, in
/// order, never overlapping): from each match that starts in a comment to
/// the end of that comment on the match's line, and then, as both IDEs
/// take a TODO by default ("treat indented text on the following lines as
/// part of the same TODO"), each following line whose comment text starts
/// further right than the TODO did, from that text to the comment's end on
/// its line, until a line that is not such or holds a TODO of its own.
pub fn todo_spans(patterns: &TodoPatterns, text: &str, comments: &Comments) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        lines.push((start, line));
        start += raw.len() + 1;
    }
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut push = |range: Range<usize>| match out.last_mut() {
        Some(last) if last.end >= range.start => last.end = last.end.max(range.end),
        _ => out.push(range),
    };
    // The column a TODO started at, while its next lines may carry it on.
    let mut open: Option<usize> = None;
    for &(start, line) in &lines {
        let line_end = start + line.len();
        let found = in_comments(patterns, line, start, comments);
        if found.is_empty() {
            if let Some(column) = open {
                // The line's first letter or digit, in a comment, right of
                // the TODO's column.
                let first = line.char_indices().find(|(_, c)| c.is_alphanumeric());
                let carried = first.and_then(|(at, _)| {
                    let col = line[..at].chars().count();
                    let span = comments.span_at(start + at)?;
                    let end = span.end.min(line_end) - start;
                    let kept = trim_close(line.get(at..end)?).len();
                    (col > column && kept > 0).then(|| start + at..start + at + kept)
                });
                match carried {
                    Some(range) => {
                        push(range);
                        continue;
                    }
                    None => open = None,
                }
            }
            continue;
        }
        open = None;
        for r in found {
            let at = start + r.start;
            let Some(span) = comments.span_at(at) else {
                continue;
            };
            let comment_end = span.end.min(line_end);
            let kept = trim_close(&text[at..comment_end]).len();
            push(at..at + kept.max(r.len()));
            // Only a TODO whose comment runs to its line's end goes on below.
            open = (comment_end == line_end).then(|| line[..r.start].chars().count());
        }
    }
    out
}

/// How a scan reads the workspace: Search's walk options.
#[derive(Clone, Debug, Default)]
pub struct ScanOptions {
    /// `files.exclude`.
    pub exclude: Vec<String>,
    /// `ff.searchInBigUnindexedFiles`.
    pub search_big_files: bool,
}

/// One file's TODOs: `None` when it has none. `comments` is asked only
/// when a pattern matched somewhere in the text.
pub fn scan_file(
    patterns: &TodoPatterns,
    path: &Path,
    text: &str,
    comments: &dyn Fn(&Path, &str) -> Comments,
) -> Option<FileMatches> {
    if !patterns.is_match(text) {
        return None;
    }
    let lines = scan_text(patterns, text, &comments(path, text));
    (!lines.is_empty()).then(|| FileMatches {
        path: path.to_path_buf(),
        lines,
    })
}

/// Every TODO under `root`, files in path order. `overrides` holds the open
/// documents' text by path. `None` once `cancelled` says so (it is asked
/// before each file).
pub fn scan(
    root: &Path,
    patterns: &TodoPatterns,
    options: &ScanOptions,
    overrides: &[(PathBuf, String)],
    comments: &dyn Fn(&Path, &str) -> Comments,
    cancelled: &dyn Fn() -> bool,
) -> Option<Vec<FileMatches>> {
    let mut paths: Vec<PathBuf> = walk(root, &options.exclude)
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .map(|e| e.into_path())
        .collect();
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        if cancelled() {
            return None;
        }
        let text = match overrides.iter().find(|(p, _)| *p == path) {
            Some((_, t)) => t.clone(),
            None => match read_text(&path, options.search_big_files) {
                Some(t) => t,
                None => continue,
            },
        };
        if let Some(found) = scan_file(patterns, &path, &text, comments) {
            out.push(found);
        }
    }
    Some(out)
}

/// Lays one file's rescan into `files` (kept in path order): replaced,
/// added, or, with `None`, removed.
pub fn put_file(files: &mut Vec<FileMatches>, path: &Path, found: Option<FileMatches>) {
    match files.binary_search_by(|f| f.path.as_path().cmp(path)) {
        Ok(ix) => match found {
            Some(f) => files[ix] = f,
            None => {
                files.remove(ix);
            }
        },
        Err(ix) => {
            if let Some(f) = found {
                files.insert(ix, f);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn patterns(p: &[&str]) -> TodoPatterns {
        TodoPatterns::new(&p.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
    }

    const RUST: CommentMarks = CommentMarks {
        line: Some("// "),
        block: Some(("/*", "*/")),
    };

    #[test]
    fn the_default_patterns_take_todo_and_fixme_in_any_case_as_words() {
        let p = TodoPatterns::default();
        // One item to the line's end, as the IDEs' `.*` has it.
        assert_eq!(p.find_in_line("// TODO: x, fixme too"), vec![3..21]);
        assert_eq!(p.find_in_line("// Todo later"), vec![3..13]);
        assert_eq!(p.find_in_line("// a FIXME"), vec![5..10]);
        assert!(p.find_in_line("// TODOS and autofixme").is_empty());
        assert!(p.find_in_line("todo!()").len() == 1);
    }

    #[test]
    fn the_setting_replaces_the_patterns() {
        let p = TodoPatterns::from_setting(Some(&["\\bHACK\\b".to_string()])).unwrap();
        assert_eq!(p.find_in_line("// hack, TODO"), vec![3..7]);
        assert!(TodoPatterns::from_setting(None).unwrap().is_match("todo"));
        // An empty list finds nothing; a blank pattern is no pattern.
        let none = TodoPatterns::from_setting(Some(&[" ".to_string()])).unwrap();
        assert!(!none.is_match("TODO") && none.find_in_line("TODO").is_empty());
        // Case on request.
        let strict = patterns(&["(?-i)TODO"]);
        assert!(strict.find_in_line("todo").is_empty());
        assert_eq!(strict.find_in_line("TODO"), vec![0..4]);
        // A bad one names itself.
        let err = TodoPatterns::new(&["(".to_string()]).unwrap_err();
        assert!(err.starts_with("TODO pattern \"(\""), "{err}");
    }

    #[test]
    fn comments_by_their_marks() {
        let text = "let a = \"// no\"; // yes\n/* one\ntwo */ x /* open";
        let spans = comment_spans(text, RUST);
        let got: Vec<&str> = spans.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(got, ["// yes", "/* one\ntwo */", "/* open"]);
        // An escaped quote does not end the string.
        let text = r#"s = "a \" // b"; # c"#;
        let toml = CommentMarks {
            line: Some("# "),
            block: None,
        };
        let got: Vec<&str> = comment_spans(text, toml)
            .iter()
            .map(|r| &text[r.clone()])
            .collect();
        assert_eq!(got, ["# c"]);
        // HTML's comments in Markdown, multi-byte text around them.
        let md = CommentMarks {
            line: None,
            block: Some(("<!--", "-->")),
        };
        let text = "é <!-- TODO --> ü";
        assert_eq!(comment_spans(text, md), vec![3..16]);
        assert!(comment_spans("x", CommentMarks::default()).is_empty());
        assert!(CommentMarks::default().is_empty());
    }

    #[test]
    fn only_matches_in_comments_count() {
        let p = TodoPatterns::default();
        let text = "fn todo() {}\r\n// TODO one\nlet s = \"TODO\"; /* FIXME */ todo!();\n";
        let comments = Comments::Spans(comment_spans(text, RUST));
        let found = scan_text(&p, text, &comments);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].row, found[0].text.as_str()), (1, "// TODO one"));
        assert_eq!(found[0].ranges, vec![3..11]);
        assert_eq!(found[1].row, 2);
        // Cut at the comment's end, without its closing mark.
        assert_eq!(found[1].ranges, vec![19..24]);
        let md = "<!-- TODO: intro -->";
        let marks = CommentMarks {
            line: None,
            block: Some(("<!--", "-->")),
        };
        let found = scan_text(&p, md, &Comments::Spans(comment_spans(md, marks)));
        assert_eq!(&md[found[0].ranges[0].clone()], "TODO: intro");
        // A file WEEP cannot read comments in keeps every match, each to
        // its line's end.
        let all = scan_text(&p, text, &Comments::Everywhere);
        assert_eq!(all.iter().map(|l| l.ranges.len()).sum::<usize>(), 3);
    }

    #[test]
    fn the_editor_paints_from_the_match_to_the_comments_end_on_its_line() {
        let p = TodoPatterns::default();
        let text = "x // a TODO b FIXME\n/* TODO here\nnext */ todo";
        let comments = Comments::Spans(comment_spans(text, RUST));
        let spans = todo_spans(&p, text, &comments);
        let got: Vec<&str> = spans.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(got, ["TODO b FIXME", "TODO here"]);
        // Indented lines below carry it on (the IDEs' default), in a block
        // or in line comments, until a line that is not indented further,
        // is not a comment, or holds a TODO of its own.
        let text = "// TODO: one\n//   two\n//  three\n// four\n/* FIXME a\n     b */\n//  TODO c\n//      d\nlet x;\n//      e";
        let comments = Comments::Spans(comment_spans(text, RUST));
        let got: Vec<String> = todo_spans(&p, text, &comments)
            .into_iter()
            .map(|r| text[r].to_string())
            .collect();
        assert_eq!(
            got,
            ["TODO: one", "two", "three", "FIXME a", "b", "TODO c", "d"]
        );
        assert_eq!(
            todo_spans(&p, "todo x\nno", &Comments::Everywhere),
            vec![0..6]
        );
    }

    #[test]
    fn a_rescan_keeps_the_files_in_path_order() {
        let file = |p: &str| FileMatches {
            path: PathBuf::from(p),
            lines: vec![LineMatch {
                row: 0,
                text: "TODO".into(),
                ranges: std::iter::once(0..4).collect(),
            }],
        };
        let mut files = vec![file("/w/a"), file("/w/c")];
        put_file(&mut files, Path::new("/w/b"), Some(file("/w/b")));
        put_file(&mut files, Path::new("/w/c"), None);
        put_file(&mut files, Path::new("/w/z"), None);
        let mut a = file("/w/a");
        a.lines[0].row = 9;
        put_file(&mut files, Path::new("/w/a"), Some(a));
        let paths: Vec<_> = files.iter().map(|f| f.path.clone()).collect();
        assert_eq!(paths, [PathBuf::from("/w/a"), PathBuf::from("/w/b")]);
        assert_eq!(files[0].lines[0].row, 9);
    }

    #[test]
    fn scans_the_workspace_as_search_walks_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        // `.gitignore` counts in a repository, as git has it.
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git/TODO"), "TODO in git's folder\n").unwrap();
        fs::write(root.join(".gitignore"), "target/\n").unwrap();
        fs::write(root.join("src/a.rs"), "// TODO a\nlet todo = 1;\n").unwrap();
        fs::write(root.join("src/b.rs"), "fn b() {}\n").unwrap();
        fs::write(root.join("notes.txt"), "todo: anything\n").unwrap();
        fs::write(root.join("target/x.rs"), "// TODO ignored\n").unwrap();
        fs::write(root.join("bin.dat"), b"TODO\0").unwrap();
        // Rust's marks for `.rs`, every match elsewhere; asked only of the
        // files with a match.
        let asked = std::cell::RefCell::new(Vec::new());
        let comments = |path: &Path, text: &str| {
            asked.borrow_mut().push(path.to_path_buf());
            if path.extension().is_some_and(|e| e == "rs") {
                Comments::Spans(comment_spans(text, RUST))
            } else {
                Comments::Everywhere
            }
        };
        let p = TodoPatterns::default();
        // Git's own folder is never walked; `.gitignore` is a file with no TODO.
        let found = scan(root, &p, &ScanOptions::default(), &[], &comments, &|| false).unwrap();
        let paths: Vec<_> = found.iter().map(|f| f.path.clone()).collect();
        assert_eq!(paths, [root.join("notes.txt"), root.join("src/a.rs")]);
        assert_eq!(found[1].lines.len(), 1);
        assert!(!asked.borrow().contains(&root.join("src/b.rs")));
        // `files.exclude` and an open document's unsaved text.
        let options = ScanOptions {
            exclude: vec!["notes.txt".into()],
            ..Default::default()
        };
        let open = [(root.join("src/b.rs"), "// FIXME now\n".to_string())];
        let found = scan(root, &p, &options, &open, &comments, &|| false).unwrap();
        let paths: Vec<_> = found.iter().map(|f| f.path.clone()).collect();
        assert_eq!(paths, [root.join("src/a.rs"), root.join("src/b.rs")]);
        // Cancelled.
        assert!(scan(root, &p, &options, &[], &comments, &|| true).is_none());
        // One file.
        let one = scan_file(&p, &root.join("x.rs"), "// todo\n", &comments).unwrap();
        assert_eq!(one.count(), 1);
        assert!(scan_file(&p, &root.join("x.rs"), "todo()\n", &comments).is_none());
    }
}
