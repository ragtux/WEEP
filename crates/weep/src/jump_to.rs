//! Fleet's `goto/line` (M7): a card in the Goto popup's frame titled "Jump
//! to", a 28 px field and, for a bad value, "doesn't match the
//! (+/-)line:(+/-)column pattern" under a dot (thirteenth pass). Nothing
//! else of the card was measured: the spacing is the Goto frame's and the
//! Run & Debug popup's, and the rest (the dot, the colours, when the error
//! shows, the placeholder) is estimated, as is how a value is read past the
//! pattern's text. `docs/fleet-probe.md` ("Jump to, built without Fleet")
//! lists the estimates.
//!
//! Reading a value is plain functions, tested.

use crate::actions::{PopupCancel, PopupConfirm};
use crate::input::{InputEvent, TextInput};
use crate::list_popup::{tui_cols, tui_input_row, tui_top};
use crate::search_tool::frame;
use crate::skin::{self, Cell, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    deferred, div, point, prelude::*, px, AnyElement, App, BoxShadow, Context, Entity,
    EventEmitter, FocusHandle, Focusable, FontWeight, SharedString, Window,
};
use weep_text::Point as TextPoint;

const TITLE: &str = "Jump to";
/// Estimate (Fleet's placeholder is unprobed).
const PLACEHOLDER: &str = "Line:Column";
const BAD_VALUE: &str = "doesn't match the (+/-)line:(+/-)column pattern";

// ---- the value ---------------------------------------------------------------------

/// A line or a column as typed: a plain number counts from 1, a signed one
/// from the caret's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coord {
    At(usize),
    Forward(usize),
    Back(usize),
}

impl Coord {
    /// ASCII digits after an optional sign. A number too big for `usize`
    /// still fits the pattern: it saturates, and `resolve` clamps it.
    fn parse(text: &str) -> Option<Coord> {
        let (coord, digits): (fn(usize) -> Coord, &str) = match text.as_bytes().first()? {
            b'+' => (Coord::Forward, &text[1..]),
            b'-' => (Coord::Back, &text[1..]),
            _ => (Coord::At, text),
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        // Digits alone fail to parse only by overflowing.
        Some(coord(digits.parse().unwrap_or(usize::MAX)))
    }

    /// The 0-based coordinate, from the caret's 0-based one, at most `max`.
    /// A plain 0 is the first, as 1 is.
    fn resolve(self, caret: usize, max: usize) -> usize {
        match self {
            Coord::At(n) => n.saturating_sub(1),
            Coord::Forward(n) => caret.saturating_add(n),
            Coord::Back(n) => caret.saturating_sub(n),
        }
        .min(max)
    }
}

/// A value that fits the pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    line: Coord,
    column: Coord,
}

impl Target {
    /// `(+/-)line:(+/-)column`, with no spaces. The column, or the colon
    /// and the column, may be left out, which means column 1 (for a signed
    /// line too); the line may not. Everything here past the pattern's text
    /// is an estimate.
    pub fn parse(text: &str) -> Option<Target> {
        let (line, column) = text.split_once(':').unwrap_or((text, ""));
        Some(Target {
            line: Coord::parse(line)?,
            column: if column.is_empty() {
                Coord::At(1)
            } else {
                Coord::parse(column)?
            },
        })
    }

    /// The 0-based row and column it names with the caret at `caret`: the
    /// line is clamped to the text's `line_count` lines, then the column to
    /// that line's length (`line_len`; its end is a column too).
    pub fn resolve(
        self,
        caret: TextPoint,
        line_count: usize,
        line_len: impl Fn(usize) -> usize,
    ) -> TextPoint {
        let row = self.line.resolve(caret.row, line_count.saturating_sub(1));
        let column = self.column.resolve(caret.column, line_len(row));
        TextPoint::new(row, column)
    }
}

/// The error under the field. An empty field has none, though Enter does
/// nothing there either.
fn error(text: &str) -> Option<&'static str> {
    (!text.is_empty() && Target::parse(text).is_none()).then_some(BAD_VALUE)
}

// ---- the card ----------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum JumpToEvent {
    /// Enter on a value that fits the pattern.
    Jump(Target),
    Cancel,
}

pub struct JumpTo {
    input: Entity<TextInput>,
    focus_handle: FocusHandle,
}

impl EventEmitter<JumpToEvent> for JumpTo {}

impl Focusable for JumpTo {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl JumpTo {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            let mut input = TextInput::new(PLACEHOLDER, cx);
            // The card draws its own `›` cell in the tui skin.
            input.tui_prompt = false;
            input
        });
        cx.subscribe(&input, Self::on_input).detach();
        JumpTo {
            input,
            focus_handle: cx.focus_handle(),
        }
    }

    fn on_input(&mut self, _: Entity<TextInput>, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            // The error follows the text.
            InputEvent::Changed => cx.notify(),
            InputEvent::Submit { .. } => self.jump(cx),
            InputEvent::Cancel => cx.emit(JumpToEvent::Cancel),
            InputEvent::Tab { .. } => {}
        }
    }

    /// Enter: nothing happens on a bad or an empty value.
    fn jump(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = Target::parse(self.input.read(cx).text()) {
            cx.emit(JumpToEvent::Jump(target));
        }
    }

    fn confirm(&mut self, _: &PopupConfirm, _: &mut Window, cx: &mut Context<Self>) {
        self.jump(cx);
    }

    fn cancel(&mut self, _: &PopupCancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(JumpToEvent::Cancel);
    }
}

impl Render for JumpTo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if Skin::current(cx) == Skin::Tui {
            return self.render_tui(window, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let viewport = window.viewport_size();
        let width = px(m.goto_width).min(viewport.width - px(m.island_margin) * 2.);
        let left = (viewport.width - width) / 2.;
        let focused = self.input.read(cx).is_focused(window);
        // The title's and the error's left edge: a Goto row's text.
        let text_x = px(m.goto_pad + m.popup_row_pad_x - 1.);
        let error = error(self.input.read(cx).text());
        let close = cx.entity();
        deferred(
            div()
                .id("jump-to")
                .key_context("Popup")
                .track_focus(&self.focus_handle)
                .on_action(cx.listener(Self::confirm))
                .on_action(cx.listener(Self::cancel))
                .on_mouse_down_out(move |_, _, cx| {
                    close.update(cx, |_, cx| cx.emit(JumpToEvent::Cancel));
                })
                .occlude()
                .absolute()
                .left(left)
                .top(px(m.goto_top))
                .w(width)
                .flex()
                .flex_col()
                .rounded(px(m.popup_radius))
                .border_1()
                .border_color(theme.popup_border)
                .bg(theme.popup_goto_bg)
                .font_family(theme.ui_font.clone())
                .text_size(px(m.ui_font_size))
                .text_color(theme.popup_text)
                .shadow(vec![BoxShadow {
                    color: theme.shadow_medium,
                    offset: point(px(0.), px(m.popup_shadow_offset_y)),
                    blur_radius: px(m.popup_shadow_blur),
                    spread_radius: px(0.),
                }])
                .child(
                    div()
                        .h(px(m.run_popup_title_height))
                        .pb(px(m.run_popup_title_lift))
                        .px(text_x)
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(TITLE),
                )
                .child(
                    div()
                        .px(px(m.goto_pad - 1.))
                        .pb(px(m.goto_list_field_gap))
                        .flex_shrink_0()
                        .flex()
                        .child(
                            frame(focused, window, &theme, &m)
                                .h(px(m.goto_field_height))
                                .pl(px(m.goto_pad))
                                // Filled as the card under it, not as an island.
                                .when(focused, |d| d.bg(theme.popup_goto_bg.blend(theme.input_bg)))
                                .child(div().flex_1().min_w_0().h_full().child(self.input.clone())),
                        ),
                )
                .children(error.map(|error| {
                    div()
                        .px(text_x)
                        .pb(px(m.goto_bottom_pad))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .text_color(theme.text_dangerous)
                        .child(
                            div()
                                .size(px(m.tree_badge_dot))
                                .rounded_full()
                                .bg(theme.text_dangerous),
                        )
                        .child(
                            div()
                                .h(px(m.goto_row_pitch))
                                .flex()
                                .items_center()
                                .child(div().min_w_0().truncate().child(error)),
                        )
                })),
        )
        .into_any_element()
    }
}

// ---- the tui skin ------------------------------------------------------------------

impl JumpTo {
    /// A Goto box (`docs/tui-skin.md`, Jump to): the title in the top edge,
    /// the field as a `›` row and the keys in the bottom edge; a bad value
    /// adds a rule and a `● error` row.
    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let bg = theme.popup_goto_bg;
        let cols = tui_cols(m.goto_width, cell, window);
        let focused = self.input.read(cx).is_focused(window);
        let error = error(self.input.read(cx).text());
        // The frame's two rows and the field, then the rule and the error.
        let rows = if error.is_some() { 5 } else { 3 };
        let rules = if error.is_some() { vec![2] } else { Vec::new() };
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .child(tui_input_row(
                "›",
                focused,
                self.input.clone(),
                Vec::new(),
                &theme,
                cell,
            ))
            .children(error.map(|error| {
                div()
                    // Past the rule's row.
                    .mt(px(cell.h))
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .pl(cell.cols(1))
                    .whitespace_nowrap()
                    .text_color(theme.text_dangerous)
                    .child(SharedString::from(skin::fit_text(
                        &format!("● {error}"),
                        cols.saturating_sub(4),
                    )))
            }))
            .into_any_element();
        let close = cx.entity();
        deferred(
            div()
                .id("jump-to")
                .key_context("Popup")
                .track_focus(&self.focus_handle)
                .on_action(cx.listener(Self::confirm))
                .on_action(cx.listener(Self::cancel))
                .on_mouse_down_out(move |_, _, cx| {
                    close.update(cx, |_, cx| cx.emit(JumpToEvent::Cancel));
                })
                .absolute()
                .left(skin::centred_x(window.viewport_size().width, cols, cell))
                .top(cell.rows(tui_top(cell, &m)))
                .child(
                    skin::boxed(
                        cell,
                        cols,
                        rows,
                        vec![skin::title(TITLE, theme.text_primary)],
                        rules,
                        body,
                        bg,
                        theme.border_focused,
                        &theme,
                        m,
                    )
                    .occlude()
                    .child(skin::edge_strip(
                        cell,
                        rows - 1,
                        2,
                        cols.saturating_sub(4),
                        skin::hints(&[("↵", "jump"), ("esc", "close")], &theme),
                        bg,
                    )),
                ),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines of 10, 0, 4 and 20 chars, the caret at row 2, column 3.
    fn go(text: &str) -> Option<(usize, usize)> {
        let lens = [10, 0, 4, 20];
        Target::parse(text)
            .map(|t| t.resolve(TextPoint::new(2, 3), lens.len(), |row| lens[row]))
            .map(|p| (p.row, p.column))
    }

    #[test]
    fn plain_values_count_from_one() {
        assert_eq!(go("1:1"), Some((0, 0)));
        assert_eq!(go("4:12"), Some((3, 11)));
        assert_eq!(go("004:012"), Some((3, 11)));
    }

    #[test]
    fn a_missing_column_is_the_first() {
        assert_eq!(go("3"), Some((2, 0)));
        // Also while the column is still to be typed.
        assert_eq!(go("3:"), Some((2, 0)));
        assert_eq!(go("+1"), Some((3, 0)));
        assert_eq!(go("-1:"), Some((1, 0)));
    }

    #[test]
    fn signed_values_count_from_the_caret() {
        assert_eq!(go("+1:+2"), Some((3, 5)));
        assert_eq!(go("-2:-1"), Some((0, 2)));
        // Each on its own.
        assert_eq!(go("+1:2"), Some((3, 1)));
        assert_eq!(go("1:+2"), Some((0, 5)));
        // Zero is the caret's own line and column.
        assert_eq!(go("+0:-0"), Some((2, 3)));
    }

    #[test]
    fn a_plain_zero_is_the_first() {
        assert_eq!(go("0"), Some((0, 0)));
        assert_eq!(go("4:0"), Some((3, 0)));
    }

    #[test]
    fn out_of_range_values_clamp() {
        assert_eq!(go("99"), Some((3, 0)));
        assert_eq!(go("+99:+99"), Some((3, 20)));
        assert_eq!(go("-99:-99"), Some((0, 0)));
        // The column to the line jumped to, its end included.
        assert_eq!(go("3:5"), Some((2, 4)));
        assert_eq!(go("3:6"), Some((2, 4)));
        assert_eq!(go("2:+1"), Some((1, 0)));
    }

    #[test]
    fn overflowing_values_clamp() {
        let huge = "9".repeat(40);
        assert_eq!(go(&format!("{huge}:{huge}")), Some((3, 20)));
        assert_eq!(go(&format!("+{huge}:+{huge}")), Some((3, 20)));
        assert_eq!(go(&format!("-{huge}:-{huge}")), Some((0, 0)));
        let max = usize::MAX;
        assert_eq!(go(&format!("+{max}:+{max}")), Some((3, 20)));
    }

    #[test]
    fn an_empty_text_has_its_one_position() {
        let target = Target::parse("+5:7").unwrap();
        let at = target.resolve(TextPoint::new(0, 0), 1, |_| 0);
        assert_eq!((at.row, at.column), (0, 0));
    }

    #[test]
    fn bad_values() {
        let no_line = [":", ":5", ":+5"];
        let signs = ["+", "-", "+:1", "1:+", "1:-", "++1", "+-1", "1+", "1:2-"];
        let parts = ["1:2:3", "1::2", "1:2:", "1,2", "1.5"];
        let chars = ["0x10", "a", "1:a", "é", "é1", "１２"];
        let spaces = [" ", "\t", " 1:2", "1:2 ", "1 :2", "1: 2", "+ 1", "1 2"];
        for text in no_line
            .iter()
            .chain(&signs)
            .chain(&parts)
            .chain(&chars)
            .chain(&spaces)
        {
            assert_eq!(go(text), None, "{text:?}");
            assert_eq!(error(text), Some(BAD_VALUE), "{text:?}");
        }
    }

    #[test]
    fn the_error_shows_for_a_bad_value_only() {
        // Nothing to jump to, and nothing wrong yet.
        assert_eq!(go(""), None);
        assert_eq!(error(""), None);
        assert_eq!(error("29:5"), None);
        assert_eq!(error("-3"), None);
        assert_eq!(
            error("x"),
            Some("doesn't match the (+/-)line:(+/-)column pattern")
        );
    }
}
