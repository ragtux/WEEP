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
//!
//! A stop Tab reaches inside a scrolled region is brought into its view
//! ([`step`] marks it, [`stop`] and [`reveal`] move the scroll): the view
//! puts [`scrolls`] before the region and [`scrolls_end`] after it, gpui
//! scrolling nothing to a focused element by itself.

use crate::theme::{Metrics, Theme};
use gpui::{
    div, px, App, Bounds, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels,
    Styled, Window,
};
use std::cell::RefCell;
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
            PENDING.with(|p| *p.borrow_mut() = Some(stops[to].clone()));
            // Drawn twice: a stop that was out of view (a row-scrolled tui
            // page) is in the tree only from the next frame on, and what
            // asks whether the focus is inside its component (the island's
            // frame) reads the tree of the frame before. A next frame's
            // callback runs before that frame is drawn, hence two.
            window.refresh();
            window.on_next_frame(|window, _| window.on_next_frame(|window, _| window.refresh()));
            true
        }
        None => false,
    }
}

/// `element` as a stop: it takes the focus on `handle` and `press` runs on
/// Enter and Space while it has it (a click is the caller's own).
pub fn stop<E: InteractiveElement + ParentElement>(
    element: E,
    handle: &FocusHandle,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> E {
    element
        .child(reveal(handle))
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

thread_local! {
    /// The stop [`step`] last moved the focus to, until it is in view.
    static PENDING: RefCell<Option<FocusHandle>> = const { RefCell::new(None) };
    /// The scrolled regions being laid out around the element now laid out,
    /// innermost last ([`scrolls`], [`scrolls_end`]).
    static SCROLLS: RefCell<Vec<gpui::ScrollHandle>> = const { RefCell::new(Vec::new()) };
}

/// A sibling put just before a region scrolled by `scroll`: while the
/// region is laid out, a stop inside it that Tab reaches is scrolled into
/// its view. [`scrolls_end`] goes just after the region.
pub fn scrolls(scroll: &gpui::ScrollHandle) -> impl IntoElement {
    let scroll = scroll.clone();
    gpui::canvas(
        move |_, _, _| SCROLLS.with(|s| s.borrow_mut().push(scroll.clone())),
        |_, _, _, _| {},
    )
    .absolute()
}

/// The sibling after a region [`scrolls`] opened.
pub fn scrolls_end() -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {
            SCROLLS.with(|s| s.borrow_mut().pop());
        },
        |_, _, _, _| {},
    )
    .absolute()
}

/// How far a region's scroll moves so that a box `top`..`bottom` (window
/// y, as laid out) shows in its view `view_top`..`view_bottom`: none when
/// it does, else the least that brings it in, its top first when it is
/// taller than the view.
pub fn reveal_shift(top: f32, bottom: f32, view_top: f32, view_bottom: f32) -> f32 {
    if top < view_top || bottom - top > view_bottom - view_top {
        view_top - top
    } else if bottom > view_bottom {
        view_bottom - bottom
    } else {
        0.
    }
}

/// The tui skin's [`reveal_shift`]: the first of `visible` rows a view
/// scrolled by whole rows shows once `row` is brought into it from `top`.
pub fn reveal_row(top: usize, row: usize, visible: usize) -> usize {
    if row < top {
        row
    } else if visible > 0 && row >= top + visible {
        row + 1 - visible
    } else {
        top
    }
}

/// A child of a stop held by `handle` (a field's frame, or put in by
/// [`stop`]): when Tab has just moved the focus to it, the scrolled region
/// round it ([`scrolls`]) brings its parent into view, once.
pub fn reveal(handle: &FocusHandle) -> impl IntoElement {
    let handle = handle.clone();
    gpui::canvas(
        move |b, window, _| {
            let pending = PENDING.with(|p| p.borrow().as_ref() == Some(&handle));
            if !pending {
                return;
            }
            PENDING.with(|p| p.borrow_mut().take());
            let Some(scroll) = SCROLLS.with(|s| s.borrow().last().cloned()) else {
                return;
            };
            let view = scroll.bounds();
            let shift = reveal_shift(
                f32::from(b.top()),
                f32::from(b.bottom()),
                f32::from(view.top()),
                f32::from(view.bottom()),
            );
            if shift == 0. {
                return;
            }
            let offset = scroll.offset();
            let max = f32::from(scroll.max_offset().y);
            let y = (f32::from(offset.y) + shift).clamp(-max, 0.);
            scroll.set_offset(gpui::point(offset.x, px(y)));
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
        let key =
            |s: &str| gpui::Keystroke::parse_with_os(s, gpui::OperatingSystem::Linux).unwrap();
        assert!(is_press_key(&key("enter")));
        assert!(is_press_key(&key("space")));
        assert!(!is_press_key(&key("ctrl-enter")));
        assert!(!is_press_key(&key("shift-space")));
        assert!(!is_press_key(&key("tab")));
    }

    #[test]
    fn a_stop_scrolls_in_by_the_least() {
        // In view: no move.
        assert_eq!(reveal_shift(120., 140., 100., 300.), 0.);
        // Below: its bottom to the view's bottom.
        assert_eq!(reveal_shift(310., 330., 100., 300.), -30.);
        // Above: its top to the view's top.
        assert_eq!(reveal_shift(60., 80., 100., 300.), 40.);
        // Taller than the view: its top first.
        assert_eq!(reveal_shift(250., 500., 100., 300.), -150.);
    }

    #[test]
    fn a_row_scrolls_in_by_whole_rows() {
        assert_eq!(reveal_row(10, 12, 5), 10);
        assert_eq!(reveal_row(10, 15, 5), 11);
        assert_eq!(reveal_row(10, 3, 5), 3);
        assert_eq!(reveal_row(0, 40, 0), 0);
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
