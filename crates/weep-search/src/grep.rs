//! `find-in-path` and `replace-in-path`: the Search tool's query over every
//! text file in the workspace. Fleet's stored query has `text`,
//! `caseSensitive`, `words`, `regex`, a `mask` (file patterns), a `path`
//! (a folder to search under) and a `limit` of 100 (its local storage,
//! `docs/fleet-probe.md`); the same fields are here.

use crate::files::walk;
use regex::{Regex, RegexBuilder};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Files past this size are skipped unless `search_big_files` is on
/// (`ff.searchInBigUnindexedFiles`); Fleet's own threshold is not
/// documented, so this is an estimate.
pub const BIG_FILE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GrepOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
    /// Comma-separated file patterns (`*.rs, *.toml`); empty for all.
    pub mask: String,
    /// A folder under the root to search in; empty for the whole workspace.
    pub path: String,
    /// `files.exclude`.
    pub exclude: Vec<String>,
    pub search_big_files: bool,
    /// Stop after this many matching lines (Fleet stores 100); 0 for no limit.
    pub limit: usize,
}

#[derive(Clone, Debug)]
pub struct GrepQuery {
    re: Regex,
    masks: Vec<Regex>,
    pub options: GrepOptions,
}

/// One matching line: its 0-based row, its text (without the line ending)
/// and the matched byte ranges inside that text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineMatch {
    pub row: usize,
    pub text: String,
    pub ranges: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMatches {
    pub path: PathBuf,
    pub lines: Vec<LineMatch>,
}

impl FileMatches {
    pub fn count(&self) -> usize {
        self.lines.iter().map(|l| l.ranges.len()).sum()
    }
}

/// A search's results together with the query that found them. They only
/// change together, so acting on a listed match never uses a query built
/// from fields edited since (a newer search still waiting or running).
#[derive(Clone, Debug, Default)]
pub struct Results {
    query: Option<GrepQuery>,
    files: Vec<FileMatches>,
}

impl Results {
    /// Runs `query` (see [`GrepQuery::search`]).
    pub fn search(query: GrepQuery, root: &Path, overrides: &[(PathBuf, String)]) -> Results {
        let files = query.search(root, overrides);
        Results {
            query: Some(query),
            files,
        }
    }

    pub fn files(&self) -> &[FileMatches] {
        &self.files
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The query that found them.
    pub fn query(&self) -> Option<&GrepQuery> {
        self.query.as_ref()
    }

    /// What Replace All acts on: that query and the files listed. `None`
    /// when nothing is listed.
    pub fn to_replace(&self) -> Option<(GrepQuery, Vec<PathBuf>)> {
        let query = self.query.clone().filter(|_| !self.files.is_empty())?;
        Some((query, self.files.iter().map(|f| f.path.clone()).collect()))
    }
}

fn glob_to_regex(glob: &str) -> Option<Regex> {
    let mut out = String::from("^");
    for c in glob.trim().chars() {
        match c {
            '*' => out.push_str(".*"),
            '?' => out.push('.'),
            c => out.push_str(&regex::escape(&c.to_string())),
        }
    }
    out.push('$');
    RegexBuilder::new(&out).case_insensitive(true).build().ok()
}

/// How the folder field spells `path`, a folder inside `root` (the Files
/// tool's "Find in Files..." on a folder): relative to the root with `/`,
/// empty for the root itself; `None` outside it. Fleet wrote `src` for the
/// fixture's `src` ("Ported leftovers: audit-port" in `docs/fleet-probe.md`).
pub fn scope_text(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    Some(
        relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

impl GrepQuery {
    /// Compiles `pattern` with the options; an empty pattern or a bad regex
    /// is an error with the message the tool shows (empty for an empty pattern).
    pub fn new(pattern: &str, options: GrepOptions) -> Result<GrepQuery, String> {
        if pattern.is_empty() {
            return Err(String::new());
        }
        let mut source = if options.regex {
            pattern.to_string()
        } else {
            regex::escape(pattern)
        };
        let compile = |source: &str| {
            RegexBuilder::new(source)
                .case_insensitive(!options.case_sensitive)
                .build()
                .map_err(|e| {
                    e.to_string()
                        .lines()
                        .last()
                        .unwrap_or("bad pattern")
                        .trim()
                        .to_string()
                })
        };
        // On its own first, as the find bar does.
        let mut re = compile(&source)?;
        if options.whole_word {
            source = format!("(?:^|[^\\w])({source})(?:[^\\w]|$)");
            re = compile(&source)?;
        }
        let masks = options
            .mask
            .split(',')
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .filter_map(glob_to_regex)
            .collect();
        Ok(GrepQuery { re, masks, options })
    }

    /// The matched byte ranges in one line (the capture for whole words).
    pub fn find_in_line(&self, line: &str) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        if self.options.whole_word {
            let mut start = 0;
            while start <= line.len() {
                let Some(caps) = self.re.captures_at(line, start) else {
                    break;
                };
                // A match without a word in it counts as an empty word.
                let whole = caps.get(0).map_or(start, |m| m.end());
                let g = caps.get(1).map_or(whole..whole, |g| g.range());
                if g.is_empty() {
                    // Over one whole character.
                    start = g.end + line[g.end..].chars().next().map_or(1, char::len_utf8);
                    continue;
                }
                // The lookaround consumed a neighbour; resume at the match's end.
                start = g.end;
                out.push(g);
            }
        } else {
            for m in self.re.find_iter(line) {
                if m.end() > m.start() {
                    out.push(m.start()..m.end());
                }
            }
        }
        out
    }

    /// Whether the file mask admits `name`.
    pub fn mask_allows(&self, name: &str) -> bool {
        self.masks.is_empty() || self.masks.iter().any(|m| m.is_match(name))
    }

    /// The replacement for one range `find_in_line` found in `line`, with
    /// `$1` groups expanded in regex mode; literal otherwise. The groups are
    /// those of the match where it stands: its neighbours count (`\b`, `^`,
    /// whole words).
    pub fn replacement_for(&self, line: &str, range: Range<usize>, replacement: &str) -> String {
        if !self.options.regex {
            return replacement.to_string();
        }
        // A whole word's match starts at the neighbour before it, and the
        // word is its first group: the pattern's own come after.
        let (from, shift) = if self.options.whole_word {
            let before = line[..range.start].char_indices().next_back();
            (before.map_or(0, |(at, _)| at), 1)
        } else {
            (range.start, 0)
        };
        let caps = self.re.captures_at(line, from);
        match caps.filter(|c| c.get(shift).is_some_and(|m| m.range() == range)) {
            Some(caps) => {
                let mut out = String::new();
                caps.expand(&number_groups(replacement, shift), &mut out);
                out
            }
            None => replacement.to_string(),
        }
    }
}

/// `$1y` → `${1}y`: the regex crate reads `$1y` as a group named `1y`, while
/// Fleet's replacement field means group 1 followed by a `y`. Each number
/// (`${1}` too) goes up by `shift`; `$$` stays (it is a `$`).
fn number_groups(replacement: &str, shift: usize) -> String {
    let mut out = String::with_capacity(replacement.len() + 4);
    let mut rest = replacement;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        if let Some(next) = after.strip_prefix('$') {
            out.push_str("$$");
            rest = next;
            continue;
        }
        let braced = after.strip_prefix('{');
        let name = braced.unwrap_or(after);
        let digits = name.len() - name.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (number, next) = name.split_at(digits);
        let next = match braced {
            Some(_) => next.strip_prefix('}'),
            None => Some(next),
        };
        match (number.parse::<usize>(), next) {
            (Ok(number), Some(next)) => {
                out.push_str(&format!("${{{}}}", number.saturating_add(shift)));
                rest = next;
            }
            _ => {
                out.push('$');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

impl GrepQuery {
    /// Searches `text` (one file's contents); rows are 0-based.
    pub fn search_text(&self, text: &str) -> Vec<LineMatch> {
        let mut out = Vec::new();
        for (row, raw) in text.split('\n').enumerate() {
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            let ranges = self.find_in_line(line);
            if !ranges.is_empty() {
                out.push(LineMatch {
                    row,
                    text: line.to_string(),
                    ranges,
                });
            }
        }
        out
    }

    /// Searches every text file under the root (or the options' `path`),
    /// honouring `.gitignore`, `files.exclude` and the mask, skipping binary
    /// files (a NUL in the first 8 KB) and, unless asked, big ones. Files are
    /// visited in path order; the result holds at most `limit` matching lines.
    /// `overrides` supplies the current text of files open in the editor,
    /// whose unsaved contents must be searched instead of the disk's.
    pub fn search(&self, root: &Path, overrides: &[(PathBuf, String)]) -> Vec<FileMatches> {
        let start = if self.options.path.trim().is_empty() {
            root.to_path_buf()
        } else {
            root.join(self.options.path.trim())
        };
        let mut paths: Vec<PathBuf> = walk(&start, &self.options.exclude)
            .flatten()
            .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
            .map(|e| e.into_path())
            .collect();
        paths.sort();
        let mut out = Vec::new();
        let mut lines_found = 0;
        let limit = if self.options.limit == 0 {
            usize::MAX
        } else {
            self.options.limit
        };
        for path in paths {
            if lines_found >= limit {
                break;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if !self.mask_allows(&name) {
                continue;
            }
            let text = match overrides.iter().find(|(p, _)| *p == path) {
                Some((_, t)) => t.clone(),
                None => {
                    if !self.options.search_big_files {
                        if let Ok(meta) = std::fs::metadata(&path) {
                            if meta.len() > BIG_FILE_BYTES {
                                continue;
                            }
                        }
                    }
                    let Ok(bytes) = std::fs::read(&path) else {
                        continue;
                    };
                    if bytes.iter().take(8192).any(|b| *b == 0) {
                        continue;
                    }
                    match String::from_utf8(bytes) {
                        Ok(t) => t,
                        Err(_) => continue,
                    }
                }
            };
            let mut lines = self.search_text(&text);
            if lines.is_empty() {
                continue;
            }
            if lines_found + lines.len() > limit {
                lines.truncate(limit - lines_found);
            }
            lines_found += lines.len();
            out.push(FileMatches { path, lines });
        }
        out
    }

    /// The text with every match replaced (regex groups expanded), or `None`
    /// when nothing matched.
    pub fn replace_in_text(&self, text: &str, replacement: &str) -> Option<String> {
        let mut changed = false;
        let mut out = String::with_capacity(text.len());
        let mut first = true;
        for raw in text.split('\n') {
            if !first {
                out.push('\n');
            }
            first = false;
            let (line, cr) = match raw.strip_suffix('\r') {
                Some(l) => (l, true),
                None => (raw, false),
            };
            let ranges = self.find_in_line(line);
            if ranges.is_empty() {
                out.push_str(raw);
                continue;
            }
            changed = true;
            let mut last = 0;
            for r in ranges {
                out.push_str(&line[last..r.start]);
                out.push_str(&self.replacement_for(line, r.clone(), replacement));
                last = r.end;
            }
            out.push_str(&line[last..]);
            if cr {
                out.push('\r');
            }
        }
        changed.then_some(out)
    }
}

/// Row `row` of `text` as the search counts rows: by `\n` alone, never by
/// a rope's line breaks (a lone CR, VT, FF, NEL, LS and PS also break a
/// rope's lines). The last row when `text` has fewer; the byte its line
/// starts at, and the line without its `\n` and the CR before it.
fn search_row(text: &str, row: usize) -> (usize, &str) {
    let mut start = 0;
    let mut last = (0, "");
    for (ix, raw) in text.split('\n').enumerate() {
        last = (start, raw.strip_suffix('\r').unwrap_or(raw));
        if ix == row {
            break;
        }
        start += raw.len() + 1;
    }
    last
}

/// A search's row and byte range inside that row, as char offsets into
/// `text`. A match the text no longer has is clamped: a missing row to the
/// last one, the range to the row's end, and an end inside a character back
/// to its start.
pub fn match_chars(text: &str, row: usize, range: &Range<usize>) -> Range<usize> {
    let (start, line) = search_row(text, row);
    let clamp = |byte: usize| {
        let mut byte = byte.min(line.len());
        while !line.is_char_boundary(byte) {
            byte -= 1;
        }
        start + byte
    };
    let (a, b) = (clamp(range.start), clamp(range.end));
    let from = text[..a].chars().count();
    from..from + text[a..b.max(a)].chars().count()
}

impl GrepQuery {
    /// Whether searching `text` now still finds exactly this match (a
    /// stored one, before it is replaced).
    pub fn still_matches(&self, text: &str, row: usize, range: &Range<usize>) -> bool {
        text.split('\n')
            .nth(row)
            .map(|raw| raw.strip_suffix('\r').unwrap_or(raw))
            .is_some_and(|line| self.find_in_line(line).contains(range))
    }

    /// Replace One of a stored match: its char range in `text` as it is now
    /// and what replaces it, as `replacements` has them. `None` when it no
    /// longer matches there.
    pub fn replace_one(
        &self,
        text: &str,
        row: usize,
        range: &Range<usize>,
        replacement: &str,
    ) -> Option<(Range<usize>, String)> {
        if !self.still_matches(text, row, range) {
            return None;
        }
        let (_, line) = search_row(text, row);
        let with = self.replacement_for(line, range.clone(), replacement);
        Some((match_chars(text, row, range), with))
    }

    /// Every match in `text` with its replacement, as char ranges: the
    /// edits that change an open document as `replace_in_text` does a file.
    pub fn replacements(&self, text: &str, replacement: &str) -> Vec<(Range<usize>, String)> {
        let mut out = Vec::new();
        let mut row_start = 0;
        for raw in text.split('\n') {
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            for range in self.find_in_line(line) {
                let from = row_start + line[..range.start].chars().count();
                let to = from + line[range.clone()].chars().count();
                out.push((from..to, self.replacement_for(line, range, replacement)));
            }
            row_start += raw.chars().count() + 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn q(p: &str, f: impl FnOnce(&mut GrepOptions)) -> GrepQuery {
        let mut o = GrepOptions::default();
        f(&mut o);
        GrepQuery::new(p, o).unwrap()
    }

    #[test]
    fn lines_and_ranges() {
        let g = q("rec", |_| {});
        let m = g.search_text("Record\nno\nrec rec\r\n");
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].row, 0);
        assert_eq!(m[0].ranges, vec![0..3]);
        assert_eq!(m[1].row, 2);
        assert_eq!(m[1].text, "rec rec");
        assert_eq!(m[1].ranges, vec![0..3, 4..7]);
    }

    #[test]
    fn toggles() {
        assert!(q("Rec", |o| o.case_sensitive = true)
            .search_text("record")
            .is_empty());
        let w = q("rec", |o| o.whole_word = true);
        assert!(w.search_text("record").is_empty());
        assert_eq!(w.search_text("a rec. rec")[0].ranges, vec![2..5, 7..10]);
        let r = q("r(e)c", |o| o.regex = true);
        assert_eq!(r.search_text("rec")[0].ranges, vec![0..3]);
        assert_eq!(r.replacement_for("rec", 0..3, "x$1y"), "xey");
        assert!(GrepQuery::new(
            "(",
            GrepOptions {
                regex: true,
                ..Default::default()
            }
        )
        .is_err());
    }

    #[test]
    fn groups_are_those_of_the_match_in_its_line() {
        for (pattern, whole_word, line, replacement, expected) in [
            // What the match's own text would not match, or otherwise.
            (r"\B(o+)\b", false, "foo o", "<$1>", "f<oo> o"),
            (r"\bo|(o)", false, "foo", "<$1>", "f<o><o>"),
            (r"^(a)|(a)", false, "aa", "<$1-$2>", "<a-><-a>"),
            (r"(a)$|(a)", false, "aa", "<$1-$2>", "<-a><a->"),
            // Whole words: `$1` is the pattern's first group, not the word,
            // and `$0` has no neighbours.
            (r"(f)(o+)", true, "a foo-foo", "$2$1", "a oof-oof"),
            (r"f(o)o", true, "(foo)", "[$0]", "([foo])"),
            (
                r"(\w)\w*",
                true,
                "\u{e9}a b\u{e9}",
                "${1}1$11",
                "\u{e9}1 b1",
            ),
            // Only the neighbours make it the second alternative.
            (r"(a)|(ab)", true, "ab a", "<$1-$2>", "<-ab> <a->"),
            (r"(?P<x>a)(b)", true, " ab", "$2${x}$x", " baa"),
            (r"(a)", false, "a", "$$1 $", "$1 $"),
            (r"(a)", true, "a", "$$1 ${1 $", "$1 ${1 $"),
        ] {
            let g = q(pattern, |o| {
                o.regex = true;
                o.whole_word = whole_word;
            });
            assert_eq!(
                g.replace_in_text(line, replacement).as_deref(),
                Some(expected),
                "{pattern:?} in {line:?}"
            );
        }
    }

    #[test]
    fn replace_one_expands_as_replace_all() {
        let alphabet = ['a', 'b', ' ', '\u{e9}'];
        for pattern in [
            r"\b(a)|(a)\b|(a)",
            "(a)|(ab)|(b)",
            "^(a+)|(b+)$|(\u{e9})",
            "(a*)(b?)",
            r"(\W)(a)",
        ] {
            for whole_word in [false, true] {
                let g = q(pattern, |o| {
                    o.regex = true;
                    o.whole_word = whole_word;
                });
                for n in 0..alphabet.len().pow(5) {
                    let line: String = (0..5)
                        .map(|i| alphabet[n / alphabet.len().pow(i) % alphabet.len()])
                        .collect();
                    let text = format!("\u{c}\r\n{line}\r\n");
                    let with = "<$0|$1|$2|$3>";
                    let mut one = Vec::new();
                    for range in g.find_in_line(&line) {
                        let (at, with) = g.replace_one(&text, 1, &range, with).unwrap();
                        // The match was found again: nothing is left as typed.
                        let expanded = format!("<{}|", &line[range]);
                        assert!(with.starts_with(&expanded), "{pattern:?} in {line:?}");
                        one.push((at, with));
                    }
                    assert_eq!(one, g.replacements(&text, with), "{pattern:?} in {line:?}");
                }
            }
        }
        // Literal without regex, and nothing once the match is gone.
        let g = q("foo", |_| {});
        let one = |text| g.replace_one(text, 1, &(2..5), "$0");
        assert_eq!(one("x\n\u{e9}foo"), Some((3..6, "$0".to_string())));
        assert_eq!(one("x\n\u{e9}fo"), None);
        assert_eq!(one("x"), None);
    }

    /// The whole-word loop as it was, stepping one byte over an empty word.
    fn byte_steps(q: &GrepQuery, line: &str) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut start = 0;
        while start <= line.len() {
            let Some(g) = q.re.captures_at(line, start).and_then(|c| c.get(1)) else {
                break;
            };
            if g.is_empty() {
                start = g.end() + 1;
            } else {
                out.push(g.range());
                start = g.end();
            }
        }
        out
    }

    #[test]
    fn empty_words_step_over_whole_characters() {
        let alphabet = ['a', 'x', ' ', '\u{e9}', '\u{1F600}'];
        for pattern in ["a*", "^", r"\B", "()", "x*", "a?", "a*x*", "\u{e9}*"] {
            let g = q(pattern, |o| {
                o.whole_word = true;
                o.regex = true;
            });
            for len in 0..=4u32 {
                for n in 0..alphabet.len().pow(len) {
                    let line: String = (0..len)
                        .map(|i| alphabet[n / alphabet.len().pow(i) % alphabet.len()])
                        .collect();
                    assert_eq!(
                        g.find_in_line(&line),
                        byte_steps(&g, &line),
                        "{pattern:?} in {line:?}"
                    );
                }
            }
        }
        let g = q("a*", |o| {
            o.whole_word = true;
            o.regex = true;
        });
        assert_eq!(g.find_in_line("aaa bbb"), vec![0..3]);
    }

    #[test]
    fn a_pattern_must_compile_on_its_own() {
        for pattern in ["a)|(b", "a)(b", ")(", "a)"] {
            let new = |whole_word| {
                let options = GrepOptions {
                    whole_word,
                    regex: true,
                    ..Default::default()
                };
                GrepQuery::new(pattern, options).map(|g| g.find_in_line("b a"))
            };
            let plain = new(false).unwrap_err();
            assert!(!plain.is_empty());
            assert_eq!(new(true), Err(plain), "{pattern}");
        }
        assert_eq!(
            q("a)|(b", |o| o.whole_word = true).find_in_line("x a)|(b y"),
            vec![2..7]
        );
        let g = q("(a)|(b)", |o| {
            o.whole_word = true;
            o.regex = true;
        });
        assert_eq!(g.find_in_line("b a"), vec![0..1, 2..3]);
    }

    #[test]
    fn mask_and_replace() {
        let g = q("a", |o| o.mask = "*.rs, Cargo.*".into());
        assert!(g.mask_allows("main.rs"));
        assert!(g.mask_allows("Cargo.toml"));
        assert!(!g.mask_allows("notes.txt"));
        let g = q("foo", |_| {});
        assert_eq!(
            g.replace_in_text("foo bar\r\nfoo\n", "baz").as_deref(),
            Some("baz bar\r\nbaz\n")
        );
        assert_eq!(g.replace_in_text("bar", "baz"), None);
    }

    /// `edits` (char ranges, ascending) made in `text`.
    fn apply(text: &str, edits: &[(Range<usize>, String)]) -> String {
        let mut chars: Vec<char> = text.chars().collect();
        for (range, with) in edits.iter().rev() {
            chars.splice(range.clone(), with.chars());
        }
        chars.into_iter().collect()
    }

    #[test]
    fn rows_count_newlines_only() {
        let g = q("foo", |_| {});
        for (text, row, at) in [
            ("a\u{c}b\nfoo\n", 1, 4),
            ("a\rb\nfoo\n", 1, 4),
            ("a\u{2028}b\nfoo\n", 1, 4),
            ("a\u{b}b\u{85}c\u{2029}d\nfoo\n", 1, 8),
            ("\u{1F600}\u{c}\n\u{1F600}foo\n", 1, 4),
            ("a\r\n\rfoo\r\n", 1, 4),
        ] {
            let found = g.search_text(text);
            assert_eq!(found.len(), 1, "{text:?}");
            assert_eq!(found[0].row, row, "{text:?}");
            let range = &found[0].ranges[0];
            assert_eq!(match_chars(text, row, range), at..at + 3, "{text:?}");
            assert!(g.still_matches(text, row, range));
            // An open document and a file on disk get the same result.
            let edited = apply(text, &g.replacements(text, "BAR"));
            assert_eq!(edited, text.replace("foo", "BAR"));
            assert_eq!(g.replace_in_text(text, "BAR"), Some(edited));
        }
    }

    #[test]
    fn replace_all_uses_the_query_that_found_the_results() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("a.rs"), "foo bar food\n").unwrap();
        fs::write(root.join("b.txt"), "foo bar\n").unwrap();
        assert!(Results::default().to_replace().is_none());

        let rs = |p: &str, whole_word| {
            q(p, |o| {
                o.mask = "*.rs".into();
                o.whole_word = whole_word;
            })
        };
        let listed = Results::search(rs("foo", false), root, &[]);
        // The field now says `bar`, or whole-word is on, or the mask is
        // empty, and that search has not landed: none of them counts.
        let newer = [rs("bar", false), rs("foo", true), q("foo", |_| {})];
        let (query, files) = listed.to_replace().unwrap();
        assert_eq!(files, vec![root.join("a.rs")]);
        assert_eq!(query.options, listed.query().unwrap().options);
        let text = "foo bar food\n";
        assert_eq!(
            query.replace_in_text(text, "X").as_deref(),
            Some("X bar Xd\n")
        );
        assert_eq!(apply(text, &query.replacements(text, "X")), "X bar Xd\n");
        for q in &newer[..2] {
            assert_ne!(q.replace_in_text(text, "X").as_deref(), Some("X bar Xd\n"));
        }
        // An edit since the search: what no longer matches is left alone.
        assert_eq!(query.replace_in_text("fo bar\n", "X"), None);
        assert!(query.replacements("fo bar\n", "X").is_empty());

        // Results and query are replaced together; no match, no replacement.
        let listed = Results::search(rs("absent", false), root, &[]);
        assert!(listed.is_empty() && listed.to_replace().is_none());
    }

    #[test]
    fn a_stored_match_that_no_longer_fits() {
        // Past the last row, past the row's end, inside a character.
        assert_eq!(match_chars("ab\ncd", 9, &(1..8)), 4..5);
        assert_eq!(match_chars("ab\r\ncd", 0, &(1..8)), 1..2);
        assert_eq!(match_chars("\u{1F600}x", 0, &(2..5)), 0..2);
        assert_eq!(match_chars("", 3, &(1..2)), 0..0);
        let g = q("foo", |o| o.whole_word = true);
        assert!(g.still_matches("a foo", 0, &(2..5)));
        assert!(!g.still_matches("a foobar", 0, &(2..5)));
        assert!(!g.still_matches("foo", 0, &(2..5)));
        assert!(!g.still_matches("foo", 1, &(0..3)));
    }

    #[test]
    fn walks_the_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/a.rs"), "needle one\nhay\nneedle two\n").unwrap();
        fs::write(root.join("b.txt"), "needle three\n").unwrap();
        fs::write(root.join("bin.dat"), b"need\0le").unwrap();
        let g = q("needle", |o| o.limit = 100);
        let found = g.search(root, &[]);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].path, root.join("b.txt"));
        assert_eq!(found[1].lines.len(), 2);
        let g = q("needle", |o| o.mask = "*.rs".into());
        assert_eq!(g.search(root, &[]).len(), 1);
        let g = q("needle", |o| o.limit = 1);
        let found = g.search(root, &[]);
        assert_eq!(found.iter().map(|f| f.lines.len()).sum::<usize>(), 1);
        // An open file's unsaved text replaces the disk's.
        let g = q("fresh", |_| {});
        let found = g.search(root, &[(root.join("b.txt"), "fresh\n".into())]);
        assert_eq!(found.len(), 1);
        let g = q("needle", |o| o.path = "src".into());
        assert_eq!(g.search(root, &[]).len(), 1);
    }

    /// The `path` forms Fleet's "In folder" field took: a file searched on
    /// its own, `..` and an absolute path searched even outside the
    /// workspace, a missing one finding nothing.
    #[test]
    fn the_path_takes_a_file_a_parent_or_an_absolute_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("w");
        fs::create_dir_all(root.join("src/deep")).unwrap();
        fs::write(root.join("src/a.rs"), "needle\n").unwrap();
        fs::write(root.join("src/deep/b.rs"), "needle\n").unwrap();
        fs::write(dir.path().join("outside.rs"), "needle\n").unwrap();
        let found = |path: &str| -> Vec<PathBuf> {
            q("needle", |o| o.path = path.into())
                .search(&root, &[])
                .into_iter()
                .map(|f| f.path)
                .collect()
        };
        assert_eq!(
            found(""),
            [root.join("src/a.rs"), root.join("src/deep/b.rs")]
        );
        assert_eq!(found(" src/a.rs "), [root.join("src/a.rs")]);
        assert_eq!(found("src/deep"), [root.join("src/deep/b.rs")]);
        assert_eq!(found("..").len(), 3);
        assert_eq!(found(&dir.path().display().to_string()).len(), 3);
        assert!(found("missing").is_empty());
        // The mask still applies to a file named on its own.
        let g = q("needle", |o| {
            o.path = "src/a.rs".into();
            o.mask = "*.txt".into();
        });
        assert!(g.search(&root, &[]).is_empty());
    }

    #[test]
    fn a_folder_is_spelled_relative_to_the_root() {
        let root = Path::new("/w");
        assert_eq!(
            scope_text(root, Path::new("/w/src/deep")).as_deref(),
            Some("src/deep")
        );
        assert_eq!(scope_text(root, root).as_deref(), Some(""));
        assert_eq!(scope_text(root, Path::new("/elsewhere")), None);
    }
}
