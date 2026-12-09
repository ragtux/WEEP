//! What the other lanes hand the editor to draw (M9, `docs/rust-tools.md`):
//! the labels on a problem's related spans, the gutter's marks on
//! implemented, implementing and recursive items, a macro's expansion, and
//! the lines a coverage run reached. The types and where they are kept
//! only; the editor lane draws them.
//!
//! Three homes, by what the data is about:
//!
//! - **A document's text at a version** ([`SpanLabel`], [`GutterMark`]):
//!   char offsets as a language server answered them, kept in the
//!   document's [`Annotations`] (`Document::set_span_labels`,
//!   `set_gutter_marks`) with the buffer version they were computed at, and
//!   read moved through the edits made since ([`Layer::current`]), as the
//!   code vision rows are.
//! - **A file on disk** ([`FileCoverage`]): 0-based lines of the file as it
//!   was when the run measured it, kept for every path in the app's
//!   [`CoverageStore`], whether or not the file is open.
//! - **One moment** ([`MacroExpansion`]): handed straight to the view
//!   (`EditorView::show_macro_expansion`, `editor/expansion.rs`).
//!
//! A problem's message at the end of its line needs no hand-off: the
//! document already holds the problems (`Document::problems`), and the
//! editor derives the line's message from them.
//!
//! Everything above the store is free of gpui and tested here.

use crate::document::Severity;
use gpui::{App, AppContext as _, Context, Entity, Global};
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use weep_text::{Buffer, Edit};

// ---- positions that follow edits ------------------------------------------------

/// Something placed by char offsets, which an edit moves.
pub trait Follow {
    /// This after `edit`.
    fn follow(&mut self, edit: &Edit);
}

fn follow_range(range: &mut Range<usize>, edit: &Edit) {
    range.start = edit.adjust(range.start);
    range.end = edit.adjust(range.end).max(range.start);
}

/// A label on a span related to a problem (LSP's `relatedInformation`, as
/// rustc's "value moved here"): the span's char range in this document, the
/// words, and the problem it belongs to by that problem's range (`primary`,
/// in this document too; `None` when the problem is in another file), for a
/// connector between the two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpanLabel {
    pub range: Range<usize>,
    pub text: String,
    pub severity: Severity,
    pub primary: Option<Range<usize>>,
}

impl Follow for SpanLabel {
    fn follow(&mut self, edit: &Edit) {
        follow_range(&mut self.range, edit);
        if let Some(primary) = &mut self.primary {
            follow_range(primary, edit);
        }
    }
}

/// What a gutter mark says about the item on its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MarkKind {
    /// A type or a member that is implemented, extended or overridden
    /// somewhere (a trait and its items, an interface, a class and their
    /// members): a click lists the places.
    Implemented,
    /// A member that implements or overrides another type's: a click goes
    /// to that member.
    Implementing,
    /// A call of the function it is in.
    Recursive,
}

/// A mark in the gutter on the line holding `offset` (the item's name, or
/// the recursive call: the offset a click asks the server about).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GutterMark {
    pub offset: usize,
    pub kind: MarkKind,
    /// The words of its tooltip.
    pub tooltip: String,
}

impl Follow for GutterMark {
    fn follow(&mut self, edit: &Edit) {
        self.offset = edit.adjust(self.offset);
    }
}

/// The web pack: a colour written in the text, as a server found it
/// (`weep_lsp::color`): its char range and its red, green, blue and alpha.
/// The editor underlines the text in the colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColourSwatch {
    pub range: Range<usize>,
    pub rgba: [u8; 4],
}

impl Follow for ColourSwatch {
    fn follow(&mut self, edit: &Edit) {
        follow_range(&mut self.range, edit);
    }
}

/// One kind of annotation for a document: the items with the buffer
/// version their offsets are in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layer<T> {
    at: Option<(u64, Vec<T>)>,
}

impl<T> Default for Layer<T> {
    fn default() -> Self {
        Layer { at: None }
    }
}

impl<T: Follow + Clone + PartialEq> Layer<T> {
    /// Replaces the items with ones in the offsets of buffer `version`.
    /// Whether anything a view shows may have changed.
    pub fn set(&mut self, version: u64, items: Vec<T>) -> bool {
        let same = matches!(&self.at, Some((v, old)) if *v == version && *old == items);
        self.at = Some((version, items));
        !same
    }

    /// Forgets the items. Whether there were any.
    pub fn clear(&mut self) -> bool {
        self.at.take().is_some_and(|(_, items)| !items.is_empty())
    }

    /// The items in the buffer's current text: moved through the edits made
    /// since their version, none when the edit log no longer reaches back
    /// to it.
    pub fn current(&self, buffer: &Buffer) -> Vec<T> {
        let Some((at, items)) = &self.at else {
            return Vec::new();
        };
        match buffer.edits_since(*at) {
            Some(edits) => moved(items, &edits),
            None => Vec::new(),
        }
    }
}

/// `items` after `edits`, oldest first.
pub fn moved<T: Follow + Clone>(items: &[T], edits: &[Edit]) -> Vec<T> {
    let mut items = items.to_vec();
    for edit in edits {
        for item in &mut items {
            item.follow(edit);
        }
    }
    items
}

/// One kind of annotation that each of several servers on a file gives
/// (M11): a [`Layer`] per server, by its row's id, each replaced by that
/// server's next answer alone and read together in the order the servers
/// first gave theirs. A server has a second layer for what it gave when
/// asked (`set_pulled`, as `Document`'s problems have a second list): the
/// two replace only themselves, and an item both hold is read once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sourced<T> {
    /// By the source and whether the layer was asked for.
    layers: Vec<((&'static str, bool), Layer<T>)>,
}

impl<T> Default for Sourced<T> {
    fn default() -> Self {
        Sourced { layers: Vec::new() }
    }
}

impl<T: Follow + Clone + PartialEq> Sourced<T> {
    /// Replaces `source`'s items with ones in the offsets of buffer
    /// `version`; the other sources' stay. Whether anything a view shows
    /// may have changed.
    pub fn set(&mut self, source: &'static str, version: u64, items: Vec<T>) -> bool {
        self.set_layer((source, false), version, items)
    }

    /// `set` for what `source` gave when asked: its other items stay.
    pub fn set_pulled(&mut self, source: &'static str, version: u64, items: Vec<T>) -> bool {
        self.set_layer((source, true), version, items)
    }

    fn set_layer(&mut self, key: (&'static str, bool), version: u64, items: Vec<T>) -> bool {
        match self.layers.iter_mut().find(|(k, _)| *k == key) {
            Some((_, layer)) => layer.set(version, items),
            None => {
                let shows = !items.is_empty();
                let mut layer = Layer::default();
                layer.set(version, items);
                self.layers.push((key, layer));
                shows
            }
        }
    }

    /// Forgets `source`'s items (its server left). Whether there were any.
    pub fn drop_source(&mut self, source: &str) -> bool {
        let mut had = false;
        self.layers.retain_mut(|((s, _), layer)| {
            let leaves = *s == source;
            had |= leaves && layer.clear();
            !leaves
        });
        had
    }

    /// Forgets everything. Whether there was anything.
    pub fn clear(&mut self) -> bool {
        let layers = std::mem::take(&mut self.layers);
        layers
            .into_iter()
            .fold(false, |had, (_, mut l)| l.clear() | had)
    }

    /// Every source's items in the buffer's current text.
    pub fn current(&self, buffer: &Buffer) -> Vec<T> {
        let mut all: Vec<T> = Vec::new();
        for (_, layer) in &self.layers {
            for item in layer.current(buffer) {
                if !all.contains(&item) {
                    all.push(item);
                }
            }
        }
        all
    }
}

/// A document's annotations (`Document::annotations`), each kind set by the
/// lane that asks for it and cleared with the server's other state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Annotations {
    /// M11: per server, since each labels its own diagnostics' spans.
    pub labels: Sourced<SpanLabel>,
    pub marks: Layer<GutterMark>,
    /// The web pack: the colours a server found in the text.
    pub colours: Layer<ColourSwatch>,
}

impl Annotations {
    /// Forgets everything. Whether there was anything.
    pub fn clear(&mut self) -> bool {
        // Each must run: `|`, not `||`.
        self.labels.clear() | self.marks.clear() | self.colours.clear()
    }
}

// ---- a macro's expansion -------------------------------------------------------

/// What `weep/expand-macro` shows: the macro's name, its recursive
/// expansion as text, and the call's char range in the document the popup
/// stands at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroExpansion {
    pub name: String,
    pub text: String,
    pub range: Range<usize>,
}

// ---- coverage ------------------------------------------------------------------

/// How much of a line a coverage run reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Covered {
    /// Every region of the line ran.
    Full,
    /// Some did.
    Partial,
    /// None did.
    Missed,
}

/// One instrumented line: 0-based, in the file as the run measured it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineCoverage {
    pub line: usize,
    pub covered: Covered,
    /// How often it ran (the most of its regions).
    pub hits: u64,
}

/// A file's coverage: its instrumented lines, sorted by line, one each.
/// A line that is not listed holds no code the run could reach.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileCoverage {
    lines: Vec<LineCoverage>,
}

impl FileCoverage {
    /// From lines in any order; of two for one line the later wins.
    pub fn new(mut lines: Vec<LineCoverage>) -> FileCoverage {
        lines.reverse();
        lines.sort_by_key(|l| l.line);
        lines.dedup_by_key(|l| l.line);
        FileCoverage { lines }
    }

    pub fn lines(&self) -> &[LineCoverage] {
        &self.lines
    }

    /// The lines that ran (fully or partly) and the instrumented lines.
    pub fn totals(&self) -> (usize, usize) {
        let ran = self
            .lines
            .iter()
            .filter(|l| l.covered != Covered::Missed)
            .count();
        (ran, self.lines.len())
    }
}

/// A file's coverage held against an open buffer, so that the stripes stay
/// on their lines through later edits (the editor lane's choice, recorded
/// in `docs/rust-tools.md`). Made while the buffer holds the text the run
/// measured (`Document::set_coverage` refuses an unsaved buffer); each
/// instrumented line is kept by the offset of its end and by its text.
///
/// - Text typed or deleted before a line moves it; so does a line break
///   put before it or after it.
/// - A line whose own text changes loses its stripe: what is there now is
///   not what ran. An undo that brings the text back brings the stripe back.
/// - Once the buffer's edit log no longer reaches back, there are none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverageAnchors {
    version: u64,
    lines: Vec<AnchoredLine>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AnchoredLine {
    /// The char offset of the line's end (before its line break).
    end: usize,
    /// Its text, to know it again.
    text: u64,
    line: LineCoverage,
}

fn text_mark(line: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    line.trim().hash(&mut hasher);
    hasher.finish()
}

impl CoverageAnchors {
    /// `file`'s lines on `buffer`'s rows as they are now; a line past the
    /// buffer's end is left out.
    pub fn new(file: &FileCoverage, buffer: &Buffer) -> CoverageAnchors {
        let rows = buffer.line_count();
        let lines = file
            .lines()
            .iter()
            .filter(|l| l.line < rows)
            .map(|l| AnchoredLine {
                end: buffer.line_to_char(l.line) + buffer.line_len(l.line),
                text: text_mark(&buffer.line(l.line)),
                line: *l,
            })
            .collect();
        CoverageAnchors {
            version: buffer.version(),
            lines,
        }
    }

    /// The coverage of the buffer's rows as they are now (`line` is the
    /// row), sorted by row, one each.
    pub fn rows(&self, buffer: &Buffer) -> Vec<LineCoverage> {
        let Some(edits) = buffer.edits_since(self.version) else {
            return Vec::new();
        };
        let len = buffer.len_chars();
        let mut rows: Vec<LineCoverage> = self
            .lines
            .iter()
            .filter_map(|anchored| {
                let end = edits.iter().fold(anchored.end, |o, e| e.adjust(o)).min(len);
                let row = buffer.offset_to_point(end).row;
                (text_mark(&buffer.line(row)) == anchored.text).then_some(LineCoverage {
                    line: row,
                    ..anchored.line
                })
            })
            .collect();
        rows.sort_by_key(|l| l.line);
        rows.dedup_by_key(|l| l.line);
        rows
    }
}

/// The last coverage run's result for every file it measured, by absolute
/// path, and a counter bumped whenever it is replaced (a view compares it
/// to know its stripes are stale).
#[derive(Default)]
pub struct CoverageStore {
    files: BTreeMap<PathBuf, FileCoverage>,
    generation: u64,
}

struct GlobalCoverage(Entity<CoverageStore>);

impl Global for GlobalCoverage {}

impl CoverageStore {
    /// Makes the app's store (`main.rs`).
    pub fn init(cx: &mut App) {
        let store = cx.new(|_| CoverageStore::default());
        cx.set_global(GlobalCoverage(store));
    }

    pub fn global(cx: &App) -> Entity<CoverageStore> {
        cx.global::<GlobalCoverage>().0.clone()
    }

    /// The store, when the app made one (a view in a test has none).
    pub fn try_global(cx: &App) -> Option<Entity<CoverageStore>> {
        cx.try_global::<GlobalCoverage>().map(|g| g.0.clone())
    }

    /// A run finished: its files replace the last run's.
    pub fn set(&mut self, files: BTreeMap<PathBuf, FileCoverage>, cx: &mut Context<Self>) {
        self.files = files;
        self.generation += 1;
        cx.notify();
    }

    /// `weep/coverage/clear`.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if !self.files.is_empty() {
            self.files.clear();
            self.generation += 1;
            cx.notify();
        }
    }

    pub fn file(&self, path: &Path) -> Option<&FileCoverage> {
        self.files.get(path)
    }

    /// Every measured file in path order (the coverage table's rows).
    pub fn files(&self) -> impl Iterator<Item = (&Path, &FileCoverage)> {
        self.files.iter().map(|(p, f)| (p.as_path(), f))
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(offset: usize) -> GutterMark {
        GutterMark {
            offset,
            kind: MarkKind::Implemented,
            tooltip: "Has implementations".into(),
        }
    }

    #[test]
    fn a_layer_follows_the_edits_since_its_version() {
        let mut buffer = Buffer::new("trait A {}\nimpl A for B {}\n");
        let mut marks = Layer::default();
        assert!(marks.current(&buffer).is_empty());
        assert!(marks.set(buffer.version(), vec![mark(6), mark(16)]));
        // The same answer again changes nothing.
        assert!(!marks.set(buffer.version(), vec![mark(6), mark(16)]));
        assert_eq!(marks.current(&buffer), [mark(6), mark(16)]);
        // A line typed above moves both; text typed between moves the second.
        buffer.set_text("// a\ntrait A {}\nimpl A for B {}\n");
        buffer.set_text("// a\ntrait A {}\n// b\nimpl A for B {}\n");
        assert_eq!(marks.current(&buffer), [mark(11), mark(26)]);
        assert!(marks.clear());
        assert!(!marks.clear());
        assert!(marks.current(&buffer).is_empty());
    }

    #[test]
    fn a_label_keeps_its_span_and_its_problems() {
        let label = SpanLabel {
            range: 10..14,
            text: "value moved here".into(),
            severity: Severity::Info,
            primary: Some(30..34),
        };
        // Five chars typed between the two: only the problem's range moves.
        let edit = Edit {
            version: 1,
            offset: 20,
            old_len: 0,
            new_len: 5,
        };
        let after = moved(std::slice::from_ref(&label), &[edit]);
        assert_eq!(after[0].range, 10..14);
        assert_eq!(after[0].primary, Some(35..39));
        // The span deleted with what is around it: empty, where the text closed.
        let edit = Edit {
            version: 2,
            offset: 8,
            old_len: 10,
            new_len: 0,
        };
        let after = moved(&[label], &[edit]);
        assert_eq!(after[0].range, 8..8);
        assert_eq!(after[0].primary, Some(20..24));
    }

    #[test]
    fn annotations_clear_every_layer() {
        let mut a = Annotations::default();
        assert!(!a.clear());
        a.marks.set(0, vec![mark(1)]);
        a.labels.set(
            "server",
            0,
            vec![SpanLabel {
                range: 0..1,
                text: "moved here".into(),
                severity: Severity::Info,
                primary: None,
            }],
        );
        assert!(a.clear());
        assert!(!a.clear());
        let buffer = Buffer::new("ab");
        assert!(a.marks.current(&buffer).is_empty() && a.labels.current(&buffer).is_empty());
    }

    #[test]
    fn each_servers_labels_are_its_own() {
        let label = |range: Range<usize>, text: &str| SpanLabel {
            range,
            text: text.into(),
            severity: Severity::Info,
            primary: None,
        };
        let mut buffer = Buffer::new("let a = b;\nlet c = d;\n");
        let v1 = buffer.version();
        let mut labels = Sourced::default();
        assert!(!labels.set("lint", v1, Vec::new()));
        assert!(labels.set("types", v1, vec![label(4..5, "declared here")]));
        assert!(labels.set("lint", v1, vec![label(15..16, "first set here")]));
        // Each server's labels together, in the order the servers first
        // answered (an empty answer too).
        let both = [
            label(15..16, "first set here"),
            label(4..5, "declared here"),
        ];
        assert_eq!(labels.current(&buffer), both);
        // A server's next answer replaces its own labels alone, and may be
        // for a later text: each moves through the edits since its own.
        buffer.set_text("// x\nlet a = b;\nlet c = d;\n");
        let v2 = buffer.version();
        assert!(labels.set("lint", v2, vec![label(5..8, "unused")]));
        let got = labels.current(&buffer);
        assert_eq!(got, [label(5..8, "unused"), label(9..10, "declared here")]);
        // The same answer again changes nothing; an empty one clears its own.
        assert!(!labels.set("lint", v2, vec![label(5..8, "unused")]));
        assert!(labels.set("types", v2, Vec::new()));
        assert_eq!(labels.current(&buffer), [label(5..8, "unused")]);
        // What a server gave when asked leaves what it gave by itself, a
        // label both hold is there once, and an empty answer clears the
        // asked-for ones alone.
        let asked = vec![label(5..8, "unused"), label(0..1, "asked")];
        assert!(labels.set_pulled("lint", v2, asked));
        let got = labels.current(&buffer);
        assert_eq!(got, [label(5..8, "unused"), label(0..1, "asked")]);
        assert!(labels.set_pulled("lint", v2, Vec::new()));
        assert_eq!(labels.current(&buffer), [label(5..8, "unused")]);
        assert!(labels.set_pulled("lint", v2, vec![label(0..1, "asked")]));
        // A server that left takes its labels with it.
        assert!(labels.drop_source("lint"));
        assert!(!labels.drop_source("lint"));
        assert!(labels.current(&buffer).is_empty());
        assert!(!labels.clear());
    }

    #[test]
    fn coverage_stays_on_its_lines_through_edits() {
        let line = |line, covered| LineCoverage {
            line,
            covered,
            hits: 1,
        };
        let text = "fn a() {\n    one();\n    two();\n}\n";
        let mut buffer = Buffer::new(text);
        let file = FileCoverage::new(vec![
            line(0, Covered::Full),
            line(1, Covered::Partial),
            line(2, Covered::Missed),
            // Past the buffer's end: left out.
            line(40, Covered::Full),
        ]);
        let anchors = CoverageAnchors::new(&file, &buffer);
        assert_eq!(anchors.rows(&buffer), file.lines()[..3]);
        // A line put above moves all three.
        buffer.set_text("// top\nfn a() {\n    one();\n    two();\n}\n");
        let rows: Vec<usize> = anchors.rows(&buffer).iter().map(|l| l.line).collect();
        assert_eq!(rows, [1, 2, 3]);
        // A line break after `one();` (a new empty row under it) keeps it.
        buffer.set_text("// top\nfn a() {\n    one();\n\n    two();\n}\n");
        let rows: Vec<(usize, Covered)> = anchors
            .rows(&buffer)
            .iter()
            .map(|l| (l.line, l.covered))
            .collect();
        assert_eq!(
            rows,
            [
                (1, Covered::Full),
                (2, Covered::Partial),
                (4, Covered::Missed)
            ]
        );
        // `two();` changed: its stripe goes, the others stay.
        buffer.set_text("// top\nfn a() {\n    one();\n\n    three();\n}\n");
        let rows: Vec<usize> = anchors.rows(&buffer).iter().map(|l| l.line).collect();
        assert_eq!(rows, [1, 2]);
        // Changed back: it is the line that ran again.
        buffer.set_text("// top\nfn a() {\n    one();\n\n    two();\n}\n");
        assert_eq!(anchors.rows(&buffer).len(), 3);
        // Reindented only: the same line.
        buffer.set_text("// top\nfn a() {\n  one();\n\n    two();\n}\n");
        assert_eq!(anchors.rows(&buffer).len(), 3);
    }

    #[test]
    fn a_files_coverage_is_one_entry_per_line() {
        let line = |line, covered, hits| LineCoverage {
            line,
            covered,
            hits,
        };
        let file = FileCoverage::new(vec![
            line(7, Covered::Missed, 0),
            line(2, Covered::Full, 3),
            line(4, Covered::Partial, 1),
            line(7, Covered::Full, 2),
        ]);
        let lines: Vec<usize> = file.lines().iter().map(|l| l.line).collect();
        assert_eq!(lines, [2, 4, 7]);
        // The later of two entries for a line wins.
        assert_eq!(file.lines()[2], line(7, Covered::Full, 2));
        assert_eq!(file.totals(), (3, 3));
        let file = FileCoverage::new(vec![line(0, Covered::Missed, 0), line(1, Covered::Full, 1)]);
        assert_eq!(file.totals(), (1, 2));
        assert_eq!(FileCoverage::default().totals(), (0, 0));
    }
}
