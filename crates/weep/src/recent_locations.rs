//! M12, recent locations (the IDEs' Recent Locations; Fleet 1.48 has none):
//! the places the caret has recently been, and of those the ones where the
//! text was changed, newest first. A second view of where the user has been,
//! beside `back` and `forward` (`workspace/smart.rs`, "navigation"): a place
//! is recorded where that history records one (before a jump), where an
//! editor is left for another, when the list opens, and where an edit lands.
//!
//! A place is a file and a line. While the file's document is open the
//! place keeps a char offset in it, moved through the document's edit log
//! as breakpoints' lines are, so its line follows the edits above it. Two
//! places within [`NEAR_LINES`] of each other in one file are one place;
//! the list keeps [`MAX_PLACES`], the IDEs' default. Each place has the time
//! it was last recorded, shown relative to now. Plain
//! functions, no gpui; the app side is `workspace/recent_locations.rs` and
//! the Goto list `goto/locations.rs`.

use crate::breakpoints::moved_path;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use weep_text::Buffer;

/// At most this many places: the IDEs' default "Maximum number of recent
/// locations" (the live probe, `01-common-tools-live.md` section 5).
pub const MAX_PLACES: usize = 25;

/// Two places this many lines apart or closer, in one file, are one
/// (estimate: the live probe did not settle the IDEs' distance).
pub const NEAR_LINES: usize = 3;

/// Where a place is in the open document: a char offset on its line and the
/// buffer version that offset is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub offset: usize,
    pub version: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub path: PathBuf,
    /// 0-based.
    pub line: usize,
    /// The text was changed here (the "changed" list's places).
    pub changed: bool,
    /// When it was last recorded, in seconds since the Unix epoch (0: not known).
    pub at: u64,
    /// Its offset in the open document (none while the file is closed).
    pub anchor: Option<Anchor>,
}

impl Place {
    pub fn new(path: PathBuf, line: usize, changed: bool) -> Place {
        Place {
            path,
            line,
            changed,
            at: 0,
            anchor: None,
        }
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// How long ago a place was recorded, as its row says it (WEEP's words,
/// an estimate; the IDEs show a relative time there).
pub fn relative_time(at: u64, now: u64) -> String {
    if at == 0 {
        return String::new();
    }
    let s = now.saturating_sub(at);
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86_399 => format!("{} h ago", s / 3600),
        86_400..=172_799 => "yesterday".into(),
        _ => format!("{} days ago", s / 86_400),
    }
}

#[derive(Debug, Default)]
pub struct RecentLocations {
    /// Newest first.
    places: Vec<Place>,
    /// The version of each open document last seen, so an edit's place is
    /// found among the edits since.
    versions: HashMap<PathBuf, u64>,
    /// Changed since `layout.json` last had the list.
    dirty: Cell<bool>,
}

impl RecentLocations {
    pub fn new(places: Vec<Place>) -> RecentLocations {
        let mut list = RecentLocations::default();
        for place in places.into_iter().rev() {
            list.record(place.path, place.line, None, place.changed, place.at);
        }
        list.dirty.set(false);
        list
    }

    pub fn places(&self) -> &[Place] {
        &self.places
    }

    /// True once after the list changed (`layout.json` is written then).
    pub fn take_dirty(&self) -> bool {
        self.dirty.replace(false)
    }

    /// The caret was at `offset` in `buffer`, the document of `path`.
    pub fn visit(&mut self, path: &Path, buffer: &Buffer, offset: usize) {
        let offset = offset.min(buffer.len_chars());
        let line = buffer.offset_to_point(offset).row;
        let anchor = Anchor {
            offset,
            version: buffer.version(),
        };
        self.record(path.to_path_buf(), line, Some(anchor), false, now_secs());
    }

    /// A place at `line` of `path` (a document's place, or one read back).
    fn record(
        &mut self,
        path: PathBuf,
        line: usize,
        anchor: Option<Anchor>,
        changed: bool,
        at: u64,
    ) {
        let mut changed = changed;
        // The new place takes the places near it: their changes are its own.
        self.places.retain(|p| {
            let near = p.path == path && p.line.abs_diff(line) <= NEAR_LINES;
            if near {
                changed |= p.changed;
            }
            !near
        });
        self.places.insert(
            0,
            Place {
                path,
                line,
                changed,
                at,
                anchor,
            },
        );
        self.places.truncate(MAX_PLACES);
        self.dirty.set(true);
    }

    /// The document of `path` was opened: its places take anchors on their
    /// lines (clamped to the text), and its edits are followed from now.
    pub fn opened(&mut self, path: &Path, buffer: &Buffer) {
        let last = buffer.line_count().saturating_sub(1);
        for p in self.places.iter_mut().filter(|p| p.path == path) {
            p.line = p.line.min(last);
            p.anchor = Some(Anchor {
                offset: buffer.line_to_char(p.line),
                version: buffer.version(),
            });
        }
        self.versions.insert(path.to_path_buf(), buffer.version());
    }

    /// The document of `path` was edited: its places move through the
    /// edits, those that come together merge, and the last edit's place
    /// becomes the newest changed place. Nothing is recorded for a document
    /// whose earlier version was not seen (`opened` first).
    pub fn edited(&mut self, path: &Path, buffer: &Buffer) {
        let version = buffer.version();
        let Some(before) = self.versions.insert(path.to_path_buf(), version) else {
            self.opened(path, buffer);
            return;
        };
        if before == version {
            return;
        }
        self.follow(path, buffer);
        let Some(edits) = buffer.edits_since(before) else {
            return;
        };
        let Some(last) = edits.last() else {
            return;
        };
        let offset = (last.offset + last.new_len).min(buffer.len_chars());
        let line = buffer.offset_to_point(offset).row;
        let anchor = Anchor { offset, version };
        self.record(path.to_path_buf(), line, Some(anchor), true, now_secs());
    }

    /// Moves the places of `path` through the edits since their anchors;
    /// a place whose edits are no longer in the log stays on its line.
    fn follow(&mut self, path: &Path, buffer: &Buffer) {
        let version = buffer.version();
        let last = buffer.line_count().saturating_sub(1);
        let mut moved = false;
        for p in self.places.iter_mut().filter(|p| p.path == path) {
            let offset = match p.anchor {
                Some(a) if a.version == version => continue,
                Some(a) => match buffer.edits_since(a.version) {
                    Some(edits) => edits.iter().fold(a.offset, |o, e| e.adjust(o)),
                    None => buffer.line_to_char(p.line.min(last)),
                },
                None => buffer.line_to_char(p.line.min(last)),
            };
            let offset = offset.min(buffer.len_chars());
            let line = buffer.offset_to_point(offset).row;
            moved |= line != p.line;
            p.line = line;
            p.anchor = Some(Anchor { offset, version });
        }
        if moved {
            self.merge_near();
            self.dirty.set(true);
        }
    }

    /// After lines moved: of places that came near each other in one file,
    /// the newest stays, with the others' changes.
    fn merge_near(&mut self) {
        let mut kept: Vec<Place> = Vec::with_capacity(self.places.len());
        for p in std::mem::take(&mut self.places) {
            match kept
                .iter_mut()
                .find(|k| k.path == p.path && k.line.abs_diff(p.line) <= NEAR_LINES)
            {
                Some(k) => k.changed |= p.changed,
                None => kept.push(p),
            }
        }
        self.places = kept;
    }

    /// Delete on a row of the list: the place at `line` of `path`.
    pub fn remove(&mut self, path: &Path, line: usize) {
        let before = self.places.len();
        self.places.retain(|p| !(p.path == path && p.line == line));
        if self.places.len() != before {
            self.dirty.set(true);
        }
    }

    /// A file or folder moved from `from` to `to`: its places follow.
    pub fn renamed(&mut self, from: &Path, to: &Path) {
        for p in &mut self.places {
            if let Some(moved) = moved_path(&p.path, from, to) {
                p.path = moved;
                self.dirty.set(true);
            }
        }
        let versions = std::mem::take(&mut self.versions);
        self.versions = versions
            .into_iter()
            .map(|(path, v)| (moved_path(&path, from, to).unwrap_or(path), v))
            .collect();
    }

    /// The files gone from the disk take their places with them.
    pub fn retain_existing(&mut self, exists: impl Fn(&Path) -> bool) {
        let before = self.places.len();
        self.places.retain(|p| exists(&p.path));
        if self.places.len() != before {
            self.dirty.set(true);
        }
    }

    /// The places under `root`, by their paths relative to it, as
    /// `layout.json` keeps them; the others are not kept.
    pub fn saved_under(&self, root: &Path) -> Vec<Place> {
        self.places
            .iter()
            .filter_map(|p| {
                let rel = p.path.strip_prefix(root).ok()?;
                Some(Place {
                    at: p.at,
                    ..Place::new(rel.to_path_buf(), p.line, p.changed)
                })
            })
            .collect()
    }
}

/// Whether the list leaves out the place at `line` of `path`: the place
/// the caret is at now is not in the list of all places, though it is in
/// the changed ones' (both IDEs, the live probe).
pub fn hidden_here(
    path: &Path,
    line: usize,
    changed_only: bool,
    here: Option<(&Path, usize)>,
) -> bool {
    !changed_only && here.is_some_and(|(p, l)| p == path && l.abs_diff(line) <= NEAR_LINES)
}

/// One line of a place's code in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeLine {
    /// 0-based.
    pub row: usize,
    /// Without the indent the snippet's lines share.
    pub text: String,
    /// Byte ranges of `text` with the highlight key painted there.
    pub spans: Vec<(std::ops::Range<usize>, &'static str)>,
}

/// How many lines a place shows above and below its own: two, five lines
/// in all, as both IDEs (the live probe).
pub const CONTEXT_LINES: usize = 2;

/// The rows a place at `line` shows in a text of `line_count` lines: its
/// own and [`CONTEXT_LINES`] each side, blank ones at the edges dropped.
pub fn snippet_rows(
    line: usize,
    line_count: usize,
    is_blank: impl Fn(usize) -> bool,
) -> Vec<usize> {
    if line_count == 0 {
        return Vec::new();
    }
    let line = line.min(line_count - 1);
    let mut start = line.saturating_sub(CONTEXT_LINES);
    let mut end = (line + CONTEXT_LINES).min(line_count - 1);
    while start < line && is_blank(start) {
        start += 1;
    }
    while end > line && is_blank(end) {
        end -= 1;
    }
    (start..=end).collect()
}

/// A line as read for the list: its row, its text, its highlight spans.
pub type ReadLine = (usize, String, Vec<(std::ops::Range<usize>, &'static str)>);

/// The snippet's lines with the indent they all share cut, and their
/// spans (byte ranges of each whole line) cut with it.
pub fn dedent(lines: Vec<ReadLine>) -> Vec<CodeLine> {
    let indent = lines
        .iter()
        .filter(|(_, text, _)| !text.trim().is_empty())
        .map(|(_, text, _)| text.len() - text.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .into_iter()
        .map(|(row, text, spans)| {
            let cut = indent.min(text.len() - text.trim_start().len());
            let spans = spans
                .into_iter()
                .filter(|(r, _)| r.end > cut)
                .map(|(r, key)| (r.start.max(cut) - cut..r.end - cut, key))
                .collect();
            CodeLine {
                row,
                text: text[cut..].to_string(),
                spans,
            }
        })
        .collect()
}

/// A query against a place's row: the file's name (fuzzily, by the caller)
/// or the code (a case-insensitive substring). The byte ranges of the hit
/// in each code line, `None` when no line holds it.
pub fn code_hits(query: &str, lines: &[CodeLine]) -> Option<Vec<Vec<std::ops::Range<usize>>>> {
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    let needle = query.to_lowercase();
    let mut any = false;
    let hits = lines
        .iter()
        .map(|l| {
            let mut out = Vec::new();
            // Lowercasing may change byte lengths: search only when it does not.
            let hay = l.text.to_lowercase();
            if hay.len() == l.text.len() {
                let mut from = 0;
                while let Some(at) = hay[from..].find(&needle) {
                    let start = from + at;
                    out.push(start..start + needle.len());
                    from = start + needle.len().max(1);
                }
            }
            any |= !out.is_empty();
            out
        })
        .collect();
    any.then_some(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use weep_text::Cursor;

    fn buffer(lines: usize) -> Buffer {
        let text: String = (0..lines).map(|i| format!("line {i}\n")).collect();
        Buffer::new(&text)
    }

    fn lines(list: &RecentLocations) -> Vec<(String, usize, bool)> {
        list.places()
            .iter()
            .map(|p| (p.path.display().to_string(), p.line, p.changed))
            .collect()
    }

    #[test]
    fn newest_first_and_near_places_merge() {
        let b = buffer(100);
        let mut list = RecentLocations::default();
        let a = Path::new("/w/a.rs");
        list.visit(a, &b, b.line_to_char(10));
        list.visit(Path::new("/w/b.rs"), &b, b.line_to_char(10));
        list.visit(a, &b, b.line_to_char(12));
        assert_eq!(
            lines(&list),
            vec![("/w/a.rs".into(), 12, false), ("/w/b.rs".into(), 10, false)]
        );
        // Four lines off is another place.
        list.visit(a, &b, b.line_to_char(16));
        assert_eq!(list.places().len(), 3);
    }

    #[test]
    fn the_list_is_bounded() {
        let b = buffer(1000);
        let mut list = RecentLocations::default();
        for i in 0..MAX_PLACES + 10 {
            list.visit(Path::new("/w/a.rs"), &b, b.line_to_char(i * 10));
        }
        assert_eq!(list.places().len(), MAX_PLACES);
        assert_eq!(list.places()[0].line, (MAX_PLACES + 9) * 10);
    }

    #[test]
    fn places_follow_edits_and_an_edit_is_a_changed_place() {
        let mut b = buffer(40);
        let path = Path::new("/w/a.rs");
        let mut list = RecentLocations::default();
        list.opened(path, &b);
        list.visit(path, &b, b.line_to_char(30));
        // Three lines inserted at the top: the place moves down three.
        let mut ed = Cursor::new(&b);
        ed.replace_range(&mut b, 0..0, "x\ny\nz\n");
        list.edited(path, &b);
        assert_eq!(
            lines(&list),
            vec![("/w/a.rs".into(), 3, true), ("/w/a.rs".into(), 33, false)]
        );
        assert!(list.take_dirty());
        assert!(!list.take_dirty());
        // An edit by the visited place makes it changed, and newest.
        let at = b.line_to_char(33);
        ed.replace_range(&mut b, at..at, "!");
        list.edited(path, &b);
        assert_eq!(
            lines(&list),
            vec![("/w/a.rs".into(), 33, true), ("/w/a.rs".into(), 3, true)]
        );
    }

    #[test]
    fn places_brought_together_by_a_deletion_merge() {
        let mut b = buffer(40);
        let path = Path::new("/w/a.rs");
        let mut list = RecentLocations::default();
        list.opened(path, &b);
        list.visit(path, &b, b.line_to_char(30));
        list.visit(path, &b, b.line_to_char(10));
        // Lines 12..28 go: 30 comes to 14, near 10.
        let mut ed = Cursor::new(&b);
        let cut = b.line_to_char(12)..b.line_to_char(28);
        ed.replace_range(&mut b, cut, "");
        list.edited(path, &b);
        let shown: Vec<usize> = list.places().iter().map(|p| p.line).collect();
        assert_eq!(shown, vec![12]);
        assert!(list.places()[0].changed);
    }

    #[test]
    fn a_document_opened_anchors_its_places_again() {
        let mut b = buffer(20);
        let path = Path::new("/w/a.rs");
        let mut list = RecentLocations::new(vec![Place::new(path.into(), 50, false)]);
        assert!(!list.take_dirty());
        list.opened(path, &b);
        // Clamped to the text.
        let last = b.line_count() - 1;
        assert_eq!(list.places()[0].line, last);
        let mut ed = Cursor::new(&b);
        ed.replace_range(&mut b, 0..0, "\n\n\n\n\n\n");
        list.edited(path, &b);
        assert_eq!(list.places()[1].line, last + 6);
        // Opened again (a new document): its places anchor afresh.
        let fresh = Buffer::new(&b.text());
        list.opened(path, &fresh);
        assert_eq!(list.places()[1].line, last + 6);
    }

    #[test]
    fn remove_rename_and_deleted_files() {
        let b = buffer(20);
        let mut list = RecentLocations::default();
        list.visit(Path::new("/w/src/a.rs"), &b, 0);
        list.visit(Path::new("/w/b.rs"), &b, b.line_to_char(5));
        list.renamed(Path::new("/w/src"), Path::new("/w/lib"));
        assert_eq!(list.places()[1].path, Path::new("/w/lib/a.rs"));
        list.remove(Path::new("/w/b.rs"), 5);
        assert_eq!(list.places().len(), 1);
        list.retain_existing(|p| p != Path::new("/w/lib/a.rs"));
        assert!(list.places().is_empty());
    }

    #[test]
    fn saved_places_are_relative_and_read_back_in_order() {
        let b = buffer(200);
        let mut list = RecentLocations::default();
        list.visit(Path::new("/elsewhere/x.rs"), &b, 0);
        list.visit(Path::new("/w/a.rs"), &b, b.line_to_char(100));
        list.visit(Path::new("/w/b.rs"), &b, b.line_to_char(7));
        let saved = list.saved_under(Path::new("/w"));
        assert!(saved.iter().all(|p| p.at > 0));
        let stamp = |p: &Place| Place { at: 0, ..p.clone() };
        assert_eq!(
            saved.iter().map(stamp).collect::<Vec<_>>(),
            vec![
                Place::new("b.rs".into(), 7, false),
                Place::new("a.rs".into(), 100, false)
            ]
        );
        let back = RecentLocations::new(saved.clone());
        // The times come back with the places.
        assert_eq!(back.places()[1].at, saved[1].at);
        assert_eq!(back.places()[0].path, Path::new("b.rs"));
    }

    #[test]
    fn the_place_the_caret_is_at_is_only_in_the_changed_list() {
        let a = Path::new("/w/a.rs");
        let here = Some((a, 11));
        assert!(hidden_here(a, 10, false, here));
        assert!(!hidden_here(a, 10, true, here));
        assert!(!hidden_here(a, 20, false, here));
        assert!(!hidden_here(Path::new("/w/b.rs"), 11, false, here));
        assert!(!hidden_here(a, 10, false, None));
    }

    #[test]
    fn times_are_relative_to_now() {
        assert_eq!(relative_time(0, 100), "");
        assert_eq!(relative_time(1000, 1030), "just now");
        assert_eq!(relative_time(1000, 1000 + 125), "2 min ago");
        assert_eq!(relative_time(1000, 1000 + 7300), "2 h ago");
        assert_eq!(relative_time(1000, 1000 + 90_000), "yesterday");
        assert_eq!(relative_time(1000, 1000 + 5 * 86_400), "5 days ago");
    }

    #[test]
    fn a_snippet_is_its_line_and_the_lines_round_it_without_blank_edges() {
        let blank = |r: usize| r == 3 || r == 7;
        // Five lines; a blank one at an edge goes, one inside stays.
        assert_eq!(snippet_rows(5, 10, blank), vec![4, 5, 6]);
        assert_eq!(snippet_rows(2, 10, blank), vec![0, 1, 2, 3, 4]);
        assert_eq!(snippet_rows(0, 10, blank), vec![0, 1, 2]);
        assert_eq!(snippet_rows(9, 10, blank), vec![8, 9]);
        assert_eq!(snippet_rows(30, 10, blank), vec![8, 9]);
        assert!(snippet_rows(0, 0, blank).is_empty());
    }

    #[test]
    fn dedent_cuts_the_shared_indent_and_moves_the_spans() {
        let out = dedent(vec![
            (1, "    fn a() {".into(), vec![(4..6, "keyword")]),
            (2, "".into(), vec![]),
            (3, "        b();".into(), vec![(8..9, "function")]),
        ]);
        assert_eq!(out[0].text, "fn a() {");
        assert_eq!(out[0].spans, vec![(0..2, "keyword")]);
        assert_eq!(out[1].text, "");
        assert_eq!(out[2].text, "    b();");
        assert_eq!(out[2].spans, vec![(4..5, "function")]);
    }

    #[test]
    fn a_query_finds_code_case_insensitively() {
        let lines = dedent(vec![(0, "let Total = total + 1;".into(), vec![])]);
        assert_eq!(code_hits("total", &lines), Some(vec![vec![4..9, 12..17]]));
        assert_eq!(code_hits("nothing", &lines), None);
        assert_eq!(code_hits("  ", &lines), None);
    }
}
