//! The macro expansion popup (M9, the editor lane; `docs/rust-tools.md`):
//! `weep/expand-macro` asks the server in the workspace
//! (`workspace/smart/marks.rs`, the lsp lane), which hands the answer to
//! [`EditorView::show_macro_expansion`].
//!
//! The popup stands under the macro call (above it without room below) in
//! the documentation popup's frame: a title row, "Expansion of `name!`"
//! with the rows on show when there are more than fit, a separator, and the
//! expansion highlighted as Rust in the editor's font, a line a row, long
//! lines cut at the frame. It scrolls by rows: the wheel over it, and Up,
//! Down, Page Up and Page Down while it is open. Escape, an edit or a click
//! in the text closes it. The tui skin draws the same as a box on the grid,
//! the title set into its top edge.
//!
//! WEEP's own: Fleet has no such popup, so the words and the form are
//! estimates; the sizes are the documentation popup's (`smart_popup_*`).

use super::{styled_line, EditorView, LineSpans};
use crate::annotations::MacroExpansion;
use crate::skin::{self, Cell, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    div, point, prelude::*, px, AnyElement, Context, ScrollWheelEvent, SharedString, StyledText,
    Window,
};
use std::ops::Range;
use weep_syntax::{Highlighter, Language};

/// An expansion on show: its lines with their highlight spans (source bytes
/// from each line's start) and the first row shown.
pub struct Expansion {
    expansion: MacroExpansion,
    lines: Vec<(String, LineSpans)>,
    scroll: usize,
}

/// `text` by lines, each with the spans that overlap it, in bytes from the
/// line's start. `spans` are sorted byte ranges in `text`. A last empty
/// line (the text ending in a line break) is left out.
pub fn split_lines(text: &str, spans: &[(Range<usize>, &'static str)]) -> Vec<(String, LineSpans)> {
    let mut lines = Vec::new();
    let mut start = 0;
    for piece in text.split('\n') {
        let line = piece.strip_suffix('\r').unwrap_or(piece);
        let end = start + line.len();
        let line_spans = spans
            .iter()
            .filter(|(r, _)| r.start < end && r.end > start)
            .map(|(r, a)| (r.start.max(start) - start..r.end.min(end) - start, *a))
            .collect();
        lines.push((line.to_string(), line_spans));
        start += piece.len() + 1;
    }
    if lines.len() > 1 && lines.last().is_some_and(|(l, _)| l.is_empty()) {
        lines.pop();
    }
    lines
}

/// The first row shown after scrolling by `delta` rows: never past the
/// row that puts the last line at the bottom.
pub fn scrolled(scroll: usize, delta: isize, total: usize, visible: usize) -> usize {
    let max = total.saturating_sub(visible);
    scroll.saturating_add_signed(delta).min(max)
}

/// The title: the macro's name, and the rows on show when not all are.
pub fn title(name: &str, scroll: usize, visible: usize, total: usize) -> String {
    let name = name.trim_end_matches('!');
    let what = if name.is_empty() {
        "Macro expansion".to_string()
    } else {
        format!("Expansion of {name}!")
    };
    if total > visible {
        let last = (scroll + visible).min(total);
        format!("{what}  {}-{last} of {total}", scroll + 1)
    } else {
        what
    }
}

impl EditorView {
    /// The server's expansion of the macro call at `expansion.range`: shown
    /// in a popup at the call until Escape, an edit or a click in the text.
    pub fn show_macro_expansion(&mut self, expansion: MacroExpansion, cx: &mut Context<Self>) {
        let spans: Vec<(Range<usize>, &'static str)> = Highlighter::new()
            .highlight(Language::Rust, expansion.text.as_bytes())
            .into_iter()
            .map(|s| (s.range, s.attribute))
            .collect();
        let lines = split_lines(&expansion.text, &spans);
        self.close_smart_popups(cx);
        self.macro_expansion = Some(Expansion {
            expansion,
            lines,
            scroll: 0,
        });
        cx.notify();
    }

    /// Closes the popup. Whether one was open.
    pub fn close_macro_expansion(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.macro_expansion.take().is_some();
        if open {
            cx.notify();
        }
        open
    }

    /// The rows the popup shows at most: the documentation popup's height
    /// in its lines, less the title's two (cells on the tui grid).
    fn macro_expansion_rows(&self, cx: &Context<Self>) -> usize {
        let m = cx.global::<Metrics>();
        let line = match self.tm.cell {
            Some(cell) => cell.h,
            None => m.smart_popup_line,
        };
        (((m.smart_popup_max_height - 2. * m.smart_popup_pad_y) / line) as usize)
            .saturating_sub(2)
            .max(3)
    }

    /// Scrolls the open popup by `delta` rows (a page with `pages`).
    /// Whether one is open: the keys that scroll it do nothing else then.
    pub(super) fn scroll_macro_expansion(
        &mut self,
        delta: isize,
        pages: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let visible = self.macro_expansion_rows(cx);
        let Some(open) = self.macro_expansion.as_mut() else {
            return false;
        };
        let delta = if pages {
            delta * visible.saturating_sub(1).max(1) as isize
        } else {
            delta
        };
        let to = scrolled(open.scroll, delta, open.lines.len(), visible);
        if to != open.scroll {
            open.scroll = to;
            cx.notify();
        }
        true
    }

    /// The popup, when an expansion is on show.
    pub(super) fn render_macro_expansion(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (at, name, total, scroll) = {
            let open = self.macro_expansion.as_ref()?;
            (
                open.expansion.range.start,
                open.expansion.name.clone(),
                open.lines.len(),
                open.scroll,
            )
        };
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let bounds = self.last_bounds;
        let anchor = self.char_bounds(at, false, window, cx);
        let max_rows = self.macro_expansion_rows(cx);
        let visible = total.min(max_rows);
        let scroll = scrolled(scroll, 0, total, visible);
        let heading = title(&name, scroll, visible, total);
        let open = self.macro_expansion.as_ref()?;
        let shown: Vec<(SharedString, Vec<gpui::TextRun>)> = open.lines[scroll..scroll + visible]
            .iter()
            .map(|(line, spans)| {
                let (text, runs) = styled_line(line, spans, &theme, cx);
                (SharedString::from(text), runs)
            })
            .collect();
        let widest = open
            .lines
            .iter()
            .map(|(l, _)| Cell::text_cols(l))
            .max()
            .unwrap_or(0)
            .max(Cell::text_cols(&heading));
        let on_wheel = cx.listener(|this, event: &ScrollWheelEvent, _, cx| {
            let lh = this.line_height();
            let dy = event.delta.pixel_delta(lh).y;
            // Whole rows: a touchpad's deltas, and the parts a gliding
            // notch comes in (`wheel.rs`), gather until they make one.
            let (rows, rest) = super::whole_steps(this.scroll_rest.y, dy, f32::from(lh));
            this.scroll_rest.y = rest;
            let rows = rows as isize;
            if rows != 0 {
                this.scroll_macro_expansion(-rows, false, cx);
            }
            cx.stop_propagation();
        });
        let code_rows = |row_h: gpui::Pixels| {
            shown.into_iter().map(move |(text, runs)| {
                div()
                    .h(row_h)
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(StyledText::new(text).with_runs(runs))
            })
        };
        if Skin::current(cx) == Skin::Tui {
            let cell = Cell::current(cx);
            let all_cols = Cell::fit(bounds.size.width, cell.w);
            let all_rows = Cell::fit(bounds.size.height, cell.h);
            let cols = (widest + 4)
                .clamp(16, all_cols.max(16))
                .min(all_cols.max(4));
            let rows = visible + 2;
            let above = Cell::fit(anchor.origin.y, cell.h);
            let below = all_rows.saturating_sub(above + 1);
            let x = (anchor.origin.x - cell.cols(2))
                .min(cell.cols(all_cols.saturating_sub(cols)))
                .max(px(0.));
            let y = if below >= rows || above < rows {
                anchor.origin.y + px(cell.h)
            } else {
                anchor.origin.y - cell.rows(rows)
            };
            let body = div()
                .flex()
                .flex_col()
                .pl(cell.cols(1))
                .text_color(theme.editor_text)
                .children(code_rows(px(cell.h)))
                .into_any_element();
            let strip = vec![skin::title(heading, theme.text_secondary)];
            return Some(
                div()
                    .id("macro-expansion")
                    .absolute()
                    .left(x)
                    .top(y)
                    .occlude()
                    .on_scroll_wheel(on_wheel)
                    .child(skin::boxed(
                        cell,
                        cols,
                        rows,
                        strip,
                        Vec::new(),
                        body,
                        theme.popup_bg,
                        theme.popup_border,
                        &theme,
                        m,
                    ))
                    .into_any_element(),
            );
        }
        let lh = self.line_height();
        let row_h = px(m.smart_popup_line);
        // The frame's border, the padding, the title, the separator's row.
        let height = row_h * (visible as f32 + 1.)
            + px(2. * m.smart_popup_pad_y + m.smart_popup_pad_y + 1. + 2.);
        let gap = px(m.completion_gap_y);
        let under = anchor.origin.y + lh + gap;
        let y = if under + height <= bounds.size.height {
            under
        } else {
            Self::place_above(anchor, height, bounds, lh, gap)
        };
        // As wide as its widest line up to the documentation popup's width,
        // moved left of the call when the view's right edge is nearer.
        let width = (self.space_px * widest as f32 + px(2. * m.smart_popup_pad_x + 2.))
            .min(px(m.smart_popup_max_width))
            .min(bounds.size.width);
        let x = anchor.origin.x.min(bounds.size.width - width).max(px(0.));
        Some(
            Self::frame(&theme, &m, point(x, y))
                .id("macro-expansion")
                .w(width)
                .overflow_hidden()
                .px(px(m.smart_popup_pad_x))
                .py(px(m.smart_popup_pad_y))
                .flex()
                .flex_col()
                .on_scroll_wheel(on_wheel)
                .child(
                    div()
                        .h(row_h)
                        .line_height(row_h)
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(heading)),
                )
                .child(
                    div()
                        .h(px(1.))
                        .flex_shrink_0()
                        .my(px(m.smart_popup_pad_y / 2.))
                        .bg(theme.popup_separator),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .font_family(theme.mono_font.clone())
                        .text_size(px(self.tm.font_size))
                        .line_height(row_h)
                        .text_color(theme.editor_text)
                        .children(code_rows(row_h)),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_are_split_by_line() {
        let text = "fn a() {\n    b();\r\n}\n";
        // `fn` 0..2, a block comment-like span over two lines 7..14, `}` 19..20.
        let spans = [
            (0..2, "keyword"),
            (7..14, "comment"),
            (19..20, "punctuation"),
        ];
        let lines = split_lines(text, &spans);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].0, "fn a() {");
        assert_eq!(lines[0].1, [(0..2, "keyword"), (7..8, "comment")]);
        // The second line starts at byte 9; the `\r` is not part of it.
        assert_eq!(lines[1].0, "    b();");
        assert_eq!(lines[1].1, [(0..5, "comment")]);
        assert_eq!(lines[2].0, "}");
        assert_eq!(lines[2].1, [(0..1, "punctuation")]);
        assert_eq!(split_lines("", &[]), [(String::new(), Vec::new())]);
        assert_eq!(split_lines("a\n\nb", &[]).len(), 3);
    }

    #[test]
    fn scrolling_stops_at_both_ends() {
        assert_eq!(scrolled(0, 3, 40, 10), 3);
        assert_eq!(scrolled(3, -5, 40, 10), 0);
        assert_eq!(scrolled(28, 9, 40, 10), 30);
        // All of it fits: nowhere to go.
        assert_eq!(scrolled(0, 4, 6, 10), 0);
        assert_eq!(scrolled(7, 0, 6, 10), 0);
    }

    #[test]
    fn the_title_names_the_macro_and_the_rows() {
        assert_eq!(title("vec", 0, 3, 3), "Expansion of vec!");
        assert_eq!(
            title("println!", 0, 14, 40),
            "Expansion of println!  1-14 of 40"
        );
        assert_eq!(
            title("println", 26, 14, 40),
            "Expansion of println!  27-40 of 40"
        );
        assert_eq!(title("", 0, 2, 2), "Macro expansion");
    }
}
