//! Fleet's `focus-next` and `focus-prev` (Tab, Shift+Tab), built once. In
//! Fleet they move the focus only among the stops of the focused component
//! (a dialog, Goto, the find bar, a tool, Settings, the empty pane) and go
//! around its ends; they never move between the editor, the panels, the
//! tab rows, the toolbar and the status bar (the keyboard probe,
//! `kbd-probe` §1). So a component lists its own stops in order
//! ([`step`]), and gpui's window-wide tab stops are not used.
//!
//! A stop that is not a field or a list (a button, a chip, a check box,
//! an icon) is made by [`stop`]: it takes the focus, and Fleet's `confirm`
//! (Enter), `select` and `toggle` (Space) press it, bound by those ids in
//! the [`STOP`] context (`keymap.rs`). A stop holding the focus draws
//! Fleet's ring ([`ring`]: 1 px of `border.focused` inside, 2 px of
//! `focusOutline` outside, batch 2), a button its own kind's
//! (`dialog::button`, red-tinted on a dangerous one).
//!
//! A [`TextInput`](crate::input::TextInput) with `pass_tab` set lets Tab
//! go on to its component as `focus-next`, so a field is a stop like any
//! other.

use crate::theme::{Metrics, Theme};
use gpui::{
    div, px, App, Bounds, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels,
    Styled, Window,
};
use std::rc::Rc;

/// The key context of a stop made by [`stop`].
pub const STOP: &str = "FocusStop";

gpui::actions!(focus, [FocusNext, FocusPrev, Press]);

/// The stop after (`forward`) or before the one at `at` among `len`, around
/// the ends; from no stop, the first or the last.
pub fn next(at: Option<usize>, len: usize, forward: bool) -> Option<usize> {
    crate::list::wrap(at, len, forward)
}

/// Which of `stops` holds the focus: the one focused itself, else the one
/// the focus is inside of.
pub fn current(stops: &[FocusHandle], window: &Window, cx: &App) -> Option<usize> {
    stops
        .iter()
        .position(|h| h.is_focused(window))
        .or_else(|| stops.iter().position(|h| h.contains_focused(window, cx)))
}

/// Focuses the stop after (`forward`) or before the focused one among
/// `stops`, in their order, around the ends. False with no stop.
pub fn step(stops: &[FocusHandle], forward: bool, window: &mut Window, cx: &mut App) -> bool {
    let at = current(stops, window, cx);
    match next(at, stops.len(), forward) {
        Some(to) => {
            stops[to].focus(window, cx);
            true
        }
        None => false,
    }
}

/// `element` as a stop: it takes the focus on `handle` and `press` runs on
/// Enter and Space while it has it (a click is the caller's own).
pub fn stop<E: InteractiveElement>(
    element: E,
    handle: &FocusHandle,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> E {
    element
        .track_focus(handle)
        .key_context(STOP)
        .on_action(move |_: &Press, window, cx| press(window, cx))
        // gpui clicks a focused element on the release of Enter or Space
        // too: with `Press` already done on the key's press, that second
        // press shut a drop-down as it opened and ticked a check box twice
        // (the sweep's Settings drop-down that "did not draw"). The key's
        // release is the element's no more.
        .capture_key_up(|event: &gpui::KeyUpEvent, window, _| {
            if is_press_key(&event.keystroke) {
                window.prevent_default();
            }
        })
}

/// Enter or Space with no modifier: the keys gpui's keyboard click takes.
fn is_press_key(stroke: &gpui::Keystroke) -> bool {
    matches!(stroke.key.as_str(), "enter" | "space") && !stroke.modifiers.modified()
}

/// A child that keeps where its parent was last laid out in `cell`: a
/// stop that opens a menu hangs it under itself when a key presses it,
/// where a click would give the pointer's place.
pub fn bounds(cell: Rc<std::cell::Cell<Bounds<Pixels>>>) -> impl IntoElement {
    gpui::canvas(move |b, _, _| cell.set(b), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

/// A child of the focused stop that brings its parent into `scroll`'s
/// view once, when `pending` is set (Tab moved the focus to it): gpui
/// scrolls nothing to a focused element by itself.
pub fn reveal(scroll: gpui::ScrollHandle, pending: Rc<std::cell::Cell<bool>>) -> impl IntoElement {
    gpui::canvas(
        move |b, window, _| {
            if !pending.take() {
                return;
            }
            let view = scroll.bounds();
            let offset = scroll.offset();
            let shift = if b.top() < view.top() {
                view.top() - b.top()
            } else if b.bottom() > view.bottom() {
                view.bottom() - b.bottom()
            } else {
                return;
            };
            scroll.set_offset(gpui::point(offset.x, offset.y + shift));
            window.refresh();
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A stop's fill in the tui skin while it holds the focus, as a focused
/// list row's (`dialog::tui_button`'s): the tui skin draws no rings.
pub fn tui_fill<E: Styled>(element: E, focused: bool, theme: &Theme) -> E {
    if focused {
        element
            .bg(theme.list_bg_focused)
            .text_color(theme.list_text_focused)
    } else {
        element
    }
}

/// Fleet's focus ring on `element` (relatively positioned) while `focused`:
/// 1 px of `border.focused` just inside its box and 2 px of `focusOutline`
/// outside it, round by `radius`. Drawn as children, so the element's own
/// border and size stay as they are.
pub fn ring<E: Styled + ParentElement>(
    element: E,
    focused: bool,
    radius: f32,
    theme: &Theme,
    m: &Metrics,
) -> E {
    ring_in(
        element,
        focused,
        radius,
        (theme.border_focused, theme.focus_outline),
        m,
    )
}

/// [`ring`] on a ticked check box: `checkbox.on.focusBorder` inside and
/// `checkbox.on.focusOutline` outside.
pub fn check_ring<E: Styled + ParentElement>(
    element: E,
    focused: bool,
    on: bool,
    radius: f32,
    theme: &Theme,
    m: &Metrics,
) -> E {
    let colors = if on {
        (
            theme.checkbox_on_focus_border,
            theme.checkbox_on_focus_outline,
        )
    } else {
        (theme.border_focused, theme.focus_outline)
    };
    ring_in(element, focused, radius, colors, m)
}

fn ring_in<E: Styled + ParentElement>(
    element: E,
    focused: bool,
    radius: f32,
    (border, outline): (gpui::Hsla, gpui::Hsla),
    m: &Metrics,
) -> E {
    if !focused {
        return element;
    }
    element
        .relative()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .border_1()
                .border_color(border)
                .rounded(px(radius)),
        )
        .child(crate::dialog::focus_ring(
            px(0.),
            m.focus_outline,
            radius,
            outline,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_bare_enter_and_space_are_gpuis_clicks() {
        let key = |s: &str| gpui::Keystroke::parse(s).unwrap();
        assert!(is_press_key(&key("enter")));
        assert!(is_press_key(&key("space")));
        assert!(!is_press_key(&key("ctrl-enter")));
        assert!(!is_press_key(&key("shift-space")));
        assert!(!is_press_key(&key("tab")));
    }

    #[test]
    fn tab_goes_around_the_component() {
        assert_eq!(next(Some(0), 3, true), Some(1));
        assert_eq!(next(Some(2), 3, true), Some(0));
        assert_eq!(next(Some(0), 3, false), Some(2));
        assert_eq!(next(None, 3, true), Some(0));
        assert_eq!(next(None, 3, false), Some(2));
        assert_eq!(next(None, 0, true), None);
    }
}
