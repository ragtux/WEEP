//! What the editor draws beside the text for M9 (`docs/rust-tools.md`, the
//! editor lane), as plain functions the element calls:
//!
//! - **Line-end notes**: after a row's last glyph, the worst problem that
//!   starts on the row (its message's first line), then the labels of the
//!   related spans on it (`annotations::SpanLabel`: "value moved here"),
//!   each in its severity's colour, two cells
//!   after the text and two cells apart. What does not fit before the
//!   view's right edge is cut with `…`, never wrapped; under four cells of
//!   room nothing is drawn. A soft-wrapped row carries them on its last
//!   display row, a folded block's head after the block's tail.
//!   `weep.editor.showInlineProblems`.
//! - **Gutter marks** (`annotations::GutterMark`): one per row, in the run
//!   icon's place (a run icon or a breakpoint on the row hides it): an
//!   arrow down for an item with implementations, an arrow up for one
//!   that implements a trait's, a loop for a recursive call.
//!   `weep.editor.showGutterMarks`.
//! - **Coverage stripes**: a thin bar at the gutter's right edge, green,
//!   yellow or red. `weep.coverage.showInGutter`.
//!
//! All of it is WEEP's own (Fleet has none of these): the forms and
//! colours are estimates (`docs/fleet-probe.md`).

use crate::annotations::{Covered, GutterMark, MarkKind};
use crate::document::Severity;
use crate::theme::Theme;
use gpui::Hsla;
use std::collections::BTreeMap;

/// The cells between a row's text and its first note, and between notes.
pub const NOTE_GAP: usize = 2;
/// The fewest cells a note is cut down to.
const NOTE_MIN: usize = 4;

/// One note at a row's end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub severity: Severity,
    pub text: String,
}

/// A message as a note shows it: its first line with text, blanks run
/// together (rustc's messages carry their notes on further lines).
pub fn first_line(message: &str) -> String {
    message
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .find(|l| !l.is_empty())
        .unwrap_or_default()
}

/// The notes of each row, in the order they are drawn: the worst of the
/// row's problems (the first of equals), then the labels in the order
/// given. Each of `problems` and `labels` is a row with a severity and the
/// words; one without words is left out.
pub fn row_notes<S: AsRef<str>>(
    problems: &[(usize, Severity, S)],
    labels: &[(usize, Severity, S)],
) -> BTreeMap<usize, Vec<Note>> {
    let mut worst: BTreeMap<usize, (Severity, String)> = BTreeMap::new();
    for (row, severity, message) in problems {
        let text = first_line(message.as_ref());
        if text.is_empty() {
            continue;
        }
        match worst.get(row) {
            Some((s, _)) if s <= severity => {}
            _ => {
                worst.insert(*row, (*severity, text));
            }
        }
    }
    let mut notes: BTreeMap<usize, Vec<Note>> = worst
        .into_iter()
        .map(|(row, (severity, text))| (row, vec![Note { severity, text }]))
        .collect();
    for (row, severity, message) in labels {
        let text = first_line(message.as_ref());
        if !text.is_empty() {
            notes.entry(*row).or_default().push(Note {
                severity: *severity,
                text,
            });
        }
    }
    notes
}

/// `notes` cut to `cols` cells, the gap before each included (so the
/// result starts with [`NOTE_GAP`] spaces): each piece with its severity.
/// The first that does not fit ends in `…` when at least [`NOTE_MIN`] of
/// its cells do, and nothing follows it.
pub fn clip_notes(notes: &[Note], cols: usize) -> Vec<(String, Severity)> {
    let mut out = Vec::new();
    let mut left = cols;
    for note in notes {
        if left < NOTE_GAP + NOTE_MIN {
            break;
        }
        let room = left - NOTE_GAP;
        let len = note.text.chars().count();
        let gap = " ".repeat(NOTE_GAP);
        if len <= room {
            out.push((gap + &note.text, note.severity));
            left = room - len;
        } else {
            let cut: String = note.text.chars().take(room - 1).collect();
            out.push((format!("{gap}{}…", cut.trim_end()), note.severity));
            break;
        }
    }
    out
}

/// A severity's colour for a note (the problem's underline colour). A
/// warning's is the terminal's yellow text
/// (`terminal.ansiColors.foreground.ansiYellow`): Fleet's light
/// `problem.warning` underline (`#CD984D`) is a line's colour, 2.6:1 as text
/// on the white island; the dark theme's two yellows are nearly one. A
/// weak warning's is `text.secondary`: Fleet's light `problem.warning.weak`
/// underline (`#C3C5C9`) is 1.7:1 as text on white (dark `#646B71` 3.3:1),
/// where `text.secondary` is 4.7:1 in light and 5.6:1 in dark.
pub fn note_color(severity: Severity, theme: &Theme) -> Hsla {
    match severity {
        Severity::Error => theme.problem_error_underline,
        Severity::Warning => theme.terminal_fg[3],
        Severity::Weak => theme.text_secondary,
        Severity::Info => theme.problem_info_underline,
    }
}

/// The mark each row shows, by row: of several on a row the first kind in
/// [`MarkKind`]'s order (implemented, implementing, recursive), then the
/// first in the text. `marks` come with their rows.
pub fn row_marks(marks: Vec<(usize, GutterMark)>) -> Vec<(usize, GutterMark)> {
    let mut by_row: BTreeMap<usize, GutterMark> = BTreeMap::new();
    for (row, mark) in marks {
        match by_row.get(&row) {
            Some(shown) if (shown.kind, shown.offset) <= (mark.kind, mark.offset) => {}
            _ => {
                by_row.insert(row, mark);
            }
        }
    }
    by_row.into_iter().collect()
}

/// A mark's icon in the Fleet skin (WEEP's drawings), its glyph in the tui
/// skin, and its colour.
pub fn mark_look(kind: MarkKind, theme: &Theme) -> (&'static str, &'static str, Hsla) {
    match kind {
        MarkKind::Implemented => ("icons/weep/mark-implemented.svg", "↓", theme.icon_green),
        MarkKind::Implementing => ("icons/weep/mark-implementing.svg", "↑", theme.icon_green),
        MarkKind::Recursive => ("icons/weep/mark-recursive.svg", "∞", theme.icon_blue),
    }
}

/// A coverage stripe's colour.
pub fn coverage_color(covered: Covered, theme: &Theme) -> Hsla {
    match covered {
        Covered::Full => theme.icon_green,
        Covered::Partial => theme.icon_yellow,
        Covered::Missed => theme.icon_red,
    }
}

// ---- the view's side ------------------------------------------------------------

use super::EditorView;
use crate::annotations::{CoverageStore, FileCoverage};
use crate::breakpoints::BreakpointStore;
use crate::document::Document;
use crate::tooltip::Tooltip;
use gpui::{div, prelude::*, AnyElement, App, Context, Entity};

/// A coverage run `document` has not looked at yet: the store's generation
/// and the file's coverage in it (none: the run did not measure the file).
pub fn new_coverage(document: &Entity<Document>, cx: &App) -> Option<(u64, Option<FileCoverage>)> {
    let store = CoverageStore::try_global(cx)?;
    let store = store.read(cx);
    let doc = document.read(cx);
    if doc.coverage_generation() == Some(store.generation()) {
        return None;
    }
    let file = doc.path.as_deref().and_then(|p| store.file(p)).cloned();
    Some((store.generation(), file))
}

impl EditorView {
    /// Repaints when a coverage run ends or is cleared.
    pub(super) fn watch_coverage(&mut self, cx: &mut Context<Self>) {
        if let Some(store) = CoverageStore::try_global(cx) {
            cx.observe(&store, |_, _, cx| cx.notify()).detach();
        }
    }

    /// The gutter marks' tooltips: a spot over each mark in view that says
    /// the mark's words under the pointer (a breakpoint on the row hides
    /// the mark, and so its words).
    pub(super) fn render_mark_tips(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !self.options.gutter_marks || self.gutter_marks.is_empty() {
            return Vec::new();
        }
        let breakpoints: Vec<usize> = match self.document.read(cx).path.as_deref() {
            Some(path) if self.options.show_breakpoints => BreakpointStore::global(cx)
                .read(cx)
                .in_file(path)
                .iter()
                .map(|b| b.line)
                .collect(),
            _ => Vec::new(),
        };
        let lh = self.line_height();
        let height = self.last_bounds.size.height;
        let sticky = lh * self.sticky_rows.len() as f32;
        let x = self.text_offset() + self.run_icon_left();
        let width = gpui::px(self.tm.icon_size);
        self.gutter_marks
            .iter()
            .filter(|(row, mark)| !mark.tooltip.is_empty() && !breakpoints.contains(row))
            .filter(|(row, _)| {
                self.map
                    .rows
                    .get(*row)
                    .is_some_and(|r| !r.segments.is_empty())
            })
            .filter_map(|(row, mark)| {
                let y = self.map.top(self.map.display_row(*row, 0)) - self.scroll_y;
                if y < sticky || y + lh > height {
                    return None;
                }
                Some(
                    div()
                        .id(("gutter-mark-tip", *row))
                        .absolute()
                        .left(x)
                        .top(y)
                        .w(width)
                        .h(lh)
                        .cursor_pointer()
                        .tooltip(Tooltip::text(mark.tooltip.clone()))
                        .into_any_element(),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(severity: Severity, text: &str) -> Note {
        Note {
            severity,
            text: text.into(),
        }
    }

    #[test]
    fn a_message_is_its_first_line_of_text() {
        assert_eq!(
            first_line("unused variable: `x`\n`#[warn(unused_variables)]` on by default"),
            "unused variable: `x`"
        );
        assert_eq!(
            first_line("\n  borrow of\tmoved   value "),
            "borrow of moved value"
        );
        assert_eq!(first_line(" \n"), "");
    }

    #[test]
    fn a_row_shows_its_worst_problem_then_its_labels() {
        let notes = row_notes(
            &[
                (3, Severity::Warning, "unused variable"),
                (3, Severity::Error, "mismatched types\nexpected u8"),
                (3, Severity::Error, "a second error"),
                (5, Severity::Weak, "could be simpler"),
                (6, Severity::Error, " "),
            ],
            &[
                (1, Severity::Info, "value moved here"),
                (3, Severity::Info, "expected due to this"),
                (5, Severity::Info, "borrowed here"),
            ],
        );
        assert_eq!(
            notes.get(&3).unwrap(),
            &[
                note(Severity::Error, "mismatched types"),
                note(Severity::Info, "expected due to this")
            ]
        );
        assert_eq!(
            notes.get(&1).unwrap(),
            &[note(Severity::Info, "value moved here")]
        );
        assert_eq!(
            notes.get(&5).unwrap(),
            &[
                note(Severity::Weak, "could be simpler"),
                note(Severity::Info, "borrowed here")
            ]
        );
        assert!(!notes.contains_key(&6));
    }

    #[test]
    fn notes_are_cut_not_wrapped() {
        let notes = [
            note(Severity::Error, "mismatched types"),
            note(Severity::Info, "expected due to this"),
        ];
        let text = |cols| -> String {
            clip_notes(&notes, cols)
                .into_iter()
                .map(|(t, _)| t)
                .collect()
        };
        // Room for both: 2 + 16 + 2 + 20.
        assert_eq!(text(40), "  mismatched types  expected due to this");
        assert_eq!(text(80), text(40));
        // The second is cut, its `…` in the last cell.
        assert_eq!(text(30), "  mismatched types  expected…");
        assert_eq!(text(30).chars().count(), 29);
        assert_eq!(text(39), "  mismatched types  expected due to th…");
        // Under four cells of it: left out.
        assert_eq!(text(23), "  mismatched types");
        // The first cut; nothing after it.
        assert_eq!(text(12), "  mismatche…");
        assert_eq!(text(6), "  mis…");
        assert_eq!(text(5), "");
        assert_eq!(text(0), "");
        // A cut on a blank does not leave it before the `…`.
        let spaced = [note(Severity::Error, "ab cd ef gh")];
        assert_eq!(clip_notes(&spaced, 9)[0].0, "  ab cd…");
    }

    #[test]
    fn a_row_has_one_mark() {
        let mark = |offset, kind| GutterMark {
            offset,
            kind,
            tooltip: String::new(),
        };
        let rows = row_marks(vec![
            (4, mark(40, MarkKind::Recursive)),
            (2, mark(20, MarkKind::Implementing)),
            (4, mark(44, MarkKind::Implemented)),
            (2, mark(12, MarkKind::Implementing)),
        ]);
        assert_eq!(
            rows,
            [
                (2, mark(12, MarkKind::Implementing)),
                (4, mark(44, MarkKind::Implemented))
            ]
        );
    }
}
