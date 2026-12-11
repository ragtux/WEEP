//! Fleet's lists by keys, built once for every tool that lists rows (the
//! keyboard probe, `kbd-probe`: Fleet's keymap has no context conditions,
//! the focused component decides what a chord does). A list's element
//! carries the `List` key context, where the keymap binds Fleet's own ids
//! (`keymap.rs`, `list_bindings`): `arrow-up`, `arrow-down`, `arrow-left`,
//! `arrow-right`, `home`, `end`, `page-up`, `page-down`, `confirm` (Enter),
//! `select` and `toggle` (both Space), `alternative-confirm` (Shift+Enter),
//! `open-in-tab` (Ctrl+Enter), `navigate/edit` (F4, Ctrl+Down) and
//! `show-context-menu` (Shift+F10, Menu: the row's menu under the row,
//! [`Anchor`]). A user's
//! keymap that moves one of these ids moves it in every list.
//!
//! A view implements [`ListKeys`] and passes its list element through
//! [`keys`]: the moves are [`step`]'s, the rest the view's own, and what a
//! view leaves out goes on to the next binding of the chord or the next
//! view up (`cx.propagate()`), as a chord Fleet's focused component does
//! not take does nothing there.

use gpui::{
    point, px, App, Bounds, Context, FocusHandle, InteractiveElement, IntoElement, KeyContext,
    Pixels, Point, ScrollHandle, Window,
};
use std::cell::Cell;
use std::rc::Rc;

/// The key context a list's element carries beside its own name.
pub const CONTEXT: &str = "List";

/// The rows PageUp and PageDown move (the Tests tool's since M9; an
/// estimate: Fleet's tree fit its view in the probe).
pub const PAGE: usize = 10;

gpui::actions!(
    list,
    [
        Up,
        Down,
        Left,
        Right,
        Home,
        End,
        PageUp,
        PageDown,
        Confirm,
        Select,
        Toggle,
        AlternativeConfirm,
        OpenInTab,
        NavigateEdit,
        ContextMenu
    ]
);

/// Where a list's lead row was last laid out: `show-context-menu` hangs
/// the row's menu under it, where a right click gives the pointer's place
/// (the keyboard probe, §6: Fleet's opens by the row). The view puts
/// [`Anchor::child`] in its selected row.
#[derive(Clone, Default)]
pub struct Anchor(Rc<Cell<Bounds<Pixels>>>);

impl Anchor {
    /// The child that records its row's place.
    pub fn child(&self) -> impl IntoElement {
        crate::focus_cycle::bounds(self.0.clone())
    }

    /// The menu's place: under the row's left end, or `fallback` before
    /// the row was ever laid out.
    pub fn at(&self, fallback: Point<Pixels>) -> Point<Pixels> {
        let b = self.0.get();
        if b.size.height > px(0.) {
            b.bottom_left()
        } else {
            fallback
        }
    }
}

/// A move of the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
}

/// The row `mv` goes to from `selected` among `len` rows, kept inside the
/// list (Fleet's lists and trees stop at their ends). With nothing
/// selected, End and Up go to the last row and the others to the first;
/// `None` for an empty list. `page` is the rows a page moves.
pub fn step(selected: Option<usize>, len: usize, mv: Move, page: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let last = len - 1;
    let Some(at) = selected.map(|s| s.min(last)) else {
        return Some(match mv {
            Move::End | Move::Up => last,
            _ => 0,
        });
    };
    Some(match mv {
        Move::Up => at.saturating_sub(1),
        Move::Down => (at + 1).min(last),
        Move::Home => 0,
        Move::End => last,
        Move::PageUp => at.saturating_sub(page.max(1)),
        Move::PageDown => (at + page.max(1)).min(last),
    })
}

/// The row one step from `selected` among `len` rows, around the ends (a
/// menu's Up from its first item goes to its last, Fleet's context menu,
/// `kbd-probe` §6). With nothing selected, forward goes to the first row
/// and back to the last.
pub fn wrap(selected: Option<usize>, len: usize, forward: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match (selected.map(|s| s.min(len - 1)), forward) {
        (Some(at), true) => (at + 1) % len,
        (Some(at), false) => (at + len - 1) % len,
        (None, true) => 0,
        (None, false) => len - 1,
    })
}

/// The row one step from `selected` among the selectable `rows` (their
/// indices, in order; a popup's headers and separators are left out),
/// around the ends as [`wrap`]; from a row not among them, as from none.
pub fn wrap_among(rows: &[usize], selected: Option<usize>, forward: bool) -> Option<usize> {
    let at = selected.and_then(|s| rows.iter().position(|r| *r == s));
    wrap(at, rows.len(), forward).map(|i| rows[i])
}

/// How far down a view with no rows to select (a run's output, memory, a
/// preview) is after a list key: a `line` for an arrow, a `view` for a
/// page, an end for Home and End, inside `0..=max`. `y` is how far down
/// it is now.
pub fn scrolled(y: f32, max: f32, view: f32, line: f32, mv: Move) -> f32 {
    let to = match mv {
        Move::Up => y - line,
        Move::Down => y + line,
        Move::PageUp => y - view.max(line),
        Move::PageDown => y + view.max(line),
        Move::Home => 0.,
        Move::End => max,
    };
    to.clamp(0., max.max(0.))
}

/// [`scrolled`] for a view scrolled by whole rows (the tui skin): its new
/// top row among `total` rows of which `visible` show.
pub fn rows_scrolled(top: usize, total: usize, visible: usize, mv: Move) -> usize {
    let max = total.saturating_sub(visible);
    let page = visible.saturating_sub(1).max(1);
    let to = match mv {
        Move::Up => top.saturating_sub(1),
        Move::Down => top + 1,
        Move::PageUp => top.saturating_sub(page),
        Move::PageDown => top + page,
        Move::Home => 0,
        Move::End => max,
    };
    to.min(max)
}

/// `element` (with the [`CONTEXT`] key context and a focus) scrolled by
/// Fleet's list ids, `f` moving it: a view that only scrolls. With
/// `focus`, the keys act only while that handle itself is focused (a
/// field in the view keeps its arrows).
pub fn scroll_keys<E: InteractiveElement>(
    element: E,
    focus: Option<FocusHandle>,
    f: impl Fn(Move, &mut Window, &mut App) + 'static,
) -> E {
    let f = Rc::new(f);
    let on = move |mv: Move| {
        let f = f.clone();
        let focus = focus.clone();
        move |window: &mut Window, cx: &mut App| {
            if focus.as_ref().is_none_or(|h| h.is_focused(window)) {
                f(mv, window, cx);
            } else {
                cx.propagate();
            }
        }
    };
    let (up, down, home, end) = (on(Move::Up), on(Move::Down), on(Move::Home), on(Move::End));
    let (page_up, page_down) = (on(Move::PageUp), on(Move::PageDown));
    element
        .on_action(move |_: &Up, w, cx| up(w, cx))
        .on_action(move |_: &Down, w, cx| down(w, cx))
        .on_action(move |_: &Home, w, cx| home(w, cx))
        .on_action(move |_: &End, w, cx| end(w, cx))
        .on_action(move |_: &PageUp, w, cx| page_up(w, cx))
        .on_action(move |_: &PageDown, w, cx| page_down(w, cx))
}

/// [`scroll_keys`]' mover for a gpui scroll handle, lines `line` px apart.
pub fn scroll_handle(scroll: ScrollHandle, line: f32) -> impl Fn(Move, &mut Window, &mut App) {
    move |mv, window, _| {
        let offset = scroll.offset();
        let y = -f32::from(offset.y);
        let max = f32::from(scroll.max_offset().y);
        let view = f32::from(scroll.bounds().size.height);
        let to = scrolled(y, max, view, line, mv);
        scroll.set_offset(point(offset.x, px(-to)));
        window.refresh();
    }
}

/// [`scroll_keys`]' mover for a view in either skin: the Fleet skin's
/// `scroll` by lines `line` px apart, the tui skin's rows (the view's
/// `RowScroll` through `rows`) by whole rows among `extent`, the (total,
/// visible) rows it last laid out.
pub fn skin_scroller<T: 'static>(
    entity: gpui::Entity<T>,
    scroll: ScrollHandle,
    line: f32,
    extent: Rc<Cell<(usize, usize)>>,
    rows: fn(&mut T) -> &mut crate::skin::RowScroll,
) -> impl Fn(Move, &mut Window, &mut App) {
    let fleet = scroll_handle(scroll, line);
    move |mv, window, cx| {
        if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
            let (total, visible) = extent.get();
            entity.update(cx, |this, cx| {
                let at = rows(this);
                at.top = rows_scrolled(at.top, total, visible, mv);
                cx.notify();
            });
        } else {
            fleet(mv, window, cx);
        }
    }
}

/// `name`'s key context with [`CONTEXT`] beside it ("ProblemsTool List").
pub fn context(name: &str) -> KeyContext {
    KeyContext::parse(&format!("{name} {CONTEXT}")).unwrap_or_default()
}

/// What a list view answers. The three required methods give the rows and
/// the selection; every key's method has a default that passes the chord
/// on, so a view takes only the keys its rows mean something for.
pub trait ListKeys: Sized + 'static {
    /// How many rows the list shows.
    fn list_len(&mut self, cx: &mut Context<Self>) -> usize;
    /// The selected row's index, if any.
    fn list_cursor(&mut self, cx: &mut Context<Self>) -> Option<usize>;
    /// Selects row `ix` (and scrolls it into view).
    fn list_set_cursor(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>);
    /// The rows a page moves.
    fn list_page(&self) -> usize {
        PAGE
    }
    /// The list's own focus, for a list whose element holds other things
    /// that take keys (an embedded editor, a grid): the list's keys act
    /// only while this handle itself is focused and pass on otherwise, so
    /// Space and the arrows stay the editor's. None: the keys act wherever
    /// the focus is inside the element.
    fn list_focus(&self) -> Option<FocusHandle> {
        None
    }
    /// Left: fold the row, or go to its parent.
    fn list_left(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.propagate();
    }
    /// Right: unfold the row, or go to its first child.
    fn list_right(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.propagate();
    }
    /// `confirm` (Enter): the row's own action, usually opening it.
    fn list_confirm(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.propagate();
    }
    /// `select` (Space): Fleet's results tools preview the row and keep the
    /// focus in the list.
    fn list_select(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.propagate();
    }
    /// `toggle` (Space): a row's check box (the Git tool's staging).
    fn list_toggle(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.propagate();
    }
    /// `alternative-confirm` (Shift+Enter): open in a split to the right.
    fn list_alternative_confirm(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.propagate();
    }
    /// `open-in-tab` (Ctrl+Enter).
    fn list_open_in_tab(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.propagate();
    }
    /// `show-context-menu` (Shift+F10): the selected row's menu, under the
    /// row ([`Anchor`]), with no item highlighted.
    fn list_context_menu(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.propagate();
    }
    /// `navigate/edit` (F4, Ctrl+Down): the row's source in the editor,
    /// focused. What Enter does unless the view says otherwise.
    fn list_navigate_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.list_confirm(window, cx);
    }
    /// Vim mode's `/` (`weep.vim.lists`): the list's type-to-search opens,
    /// where it has one; whether it did (false: the key goes on).
    fn list_search(&mut self, _: &mut Window, _: &mut Context<Self>) -> bool {
        false
    }
}

/// Vim mode's keys in a list (`weep.vim.lists`, WEEP's own; on with vim
/// mode): j and k a row, gg and G the ends, Ctrl+D and Ctrl+U half a
/// page, `/` the type-to-search. Plain keys and chords no list binds, so
/// they come as key events after the bindings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VimListKey {
    Move(Move, usize),
    /// The first `g` of `gg`.
    G,
    Search,
}

/// What a key is in a list under vim mode, `g_pending` after a first `g`;
/// None for a key vim leaves to the list.
pub fn vim_list_key(key: &gpui::Keystroke, g_pending: bool, page: usize) -> Option<VimListKey> {
    let m = &key.modifiers;
    if m.alt || m.platform || m.function {
        return None;
    }
    let half = (page / 2).max(1);
    if m.control {
        return match key.key.as_str() {
            "d" if !m.shift => Some(VimListKey::Move(Move::Down, half)),
            "u" if !m.shift => Some(VimListKey::Move(Move::Up, half)),
            _ => None,
        };
    }
    match key.key_char.as_deref()? {
        "j" => Some(VimListKey::Move(Move::Down, 1)),
        "k" => Some(VimListKey::Move(Move::Up, 1)),
        "G" => Some(VimListKey::Move(Move::End, 1)),
        "g" if g_pending => Some(VimListKey::Move(Move::Home, 1)),
        "g" => Some(VimListKey::G),
        "/" => Some(VimListKey::Search),
        _ => None,
    }
}

thread_local! {
    /// The list whose `g` waits for a second one.
    static G_PENDING: std::cell::Cell<Option<gpui::EntityId>> = const { std::cell::Cell::new(None) };
}

/// One key event in a list with vim mode on: moved, searched or passed on.
fn vim_key<T: ListKeys>(
    this: &mut T,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    if !crate::vim::lists(cx) || !active(this, window) {
        return;
    }
    // A field or an editor inside the list types its own keys.
    let typing = window
        .context_stack()
        .iter()
        .any(|c| c.contains("Input") || c.contains("Editor") || c.contains("Terminal"));
    if typing {
        return;
    }
    let id = cx.entity_id();
    let pending = G_PENDING.with(|g| g.take()) == Some(id);
    let Some(key) = vim_list_key(&event.keystroke, pending, this.list_page()) else {
        return;
    };
    match key {
        VimListKey::G => G_PENDING.with(|g| g.set(Some(id))),
        VimListKey::Move(mv, times) => {
            for _ in 0..times {
                moved(this, mv, window, cx);
            }
        }
        VimListKey::Search => {
            if !this.list_search(window, cx) {
                return;
            }
        }
    }
    cx.stop_propagation();
}

fn moved<T: ListKeys>(this: &mut T, mv: Move, window: &mut Window, cx: &mut Context<T>) {
    let len = this.list_len(cx);
    let at = this.list_cursor(cx);
    if let Some(to) = step(at, len, mv, this.list_page()) {
        this.list_set_cursor(to, window, cx);
    }
}

/// `this`'s list holds the keys now (see [`ListKeys::list_focus`]).
fn active<T: ListKeys>(this: &T, window: &Window) -> bool {
    this.list_focus().is_none_or(|h| h.is_focused(window))
}

/// One key's listener: `f` when the list holds the keys, else the chord
/// goes on.
fn on<T: ListKeys, A: gpui::Action>(
    f: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> impl Fn(&mut T, &A, &mut Window, &mut Context<T>) + 'static {
    move |this, _, window, cx| {
        if active(this, window) {
            f(this, window, cx)
        } else {
            cx.propagate()
        }
    }
}

/// `element` answering the list's keys through `T`'s [`ListKeys`]. The
/// caller gives it the key context ([`context`]) and the focus.
pub fn keys<T: ListKeys, E: InteractiveElement>(element: E, cx: &mut Context<T>) -> E {
    element
        .on_action(cx.listener(on::<T, Up>(|t, w, cx| moved(t, Move::Up, w, cx))))
        .on_action(cx.listener(on::<T, Down>(|t, w, cx| moved(t, Move::Down, w, cx))))
        .on_action(cx.listener(on::<T, Home>(|t, w, cx| moved(t, Move::Home, w, cx))))
        .on_action(cx.listener(on::<T, End>(|t, w, cx| moved(t, Move::End, w, cx))))
        .on_action(cx.listener(on::<T, PageUp>(|t, w, cx| moved(t, Move::PageUp, w, cx))))
        .on_action(cx.listener(on::<T, PageDown>(|t, w, cx| {
            moved(t, Move::PageDown, w, cx)
        })))
        .on_action(cx.listener(on::<T, Left>(T::list_left)))
        .on_action(cx.listener(on::<T, Right>(T::list_right)))
        .on_action(cx.listener(on::<T, Confirm>(T::list_confirm)))
        .on_action(cx.listener(on::<T, Select>(T::list_select)))
        .on_action(cx.listener(on::<T, Toggle>(T::list_toggle)))
        .on_action(cx.listener(on::<T, AlternativeConfirm>(T::list_alternative_confirm)))
        .on_action(cx.listener(on::<T, OpenInTab>(T::list_open_in_tab)))
        .on_action(cx.listener(on::<T, NavigateEdit>(T::list_navigate_edit)))
        .on_key_down(cx.listener(vim_key::<T>))
        .on_action(cx.listener(on::<T, ContextMenu>(T::list_context_menu)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_stop_at_the_ends() {
        assert_eq!(step(Some(0), 5, Move::Up, PAGE), Some(0));
        assert_eq!(step(Some(4), 5, Move::Down, PAGE), Some(4));
        assert_eq!(step(Some(2), 5, Move::Down, PAGE), Some(3));
        assert_eq!(step(Some(2), 5, Move::Up, PAGE), Some(1));
        assert_eq!(step(Some(2), 5, Move::Home, PAGE), Some(0));
        assert_eq!(step(Some(2), 5, Move::End, PAGE), Some(4));
    }

    #[test]
    fn a_page_moves_its_rows_and_stops_at_the_ends() {
        assert_eq!(step(Some(3), 30, Move::PageDown, 10), Some(13));
        assert_eq!(step(Some(25), 30, Move::PageDown, 10), Some(29));
        assert_eq!(step(Some(13), 30, Move::PageUp, 10), Some(3));
        assert_eq!(step(Some(3), 30, Move::PageUp, 10), Some(0));
        // A page of nothing still moves a row.
        assert_eq!(step(Some(3), 30, Move::PageDown, 0), Some(4));
    }

    #[test]
    fn nothing_selected_starts_at_an_end() {
        assert_eq!(step(None, 5, Move::Down, PAGE), Some(0));
        assert_eq!(step(None, 5, Move::Home, PAGE), Some(0));
        assert_eq!(step(None, 5, Move::PageDown, PAGE), Some(0));
        assert_eq!(step(None, 5, Move::Up, PAGE), Some(4));
        assert_eq!(step(None, 5, Move::End, PAGE), Some(4));
        assert_eq!(step(None, 0, Move::Down, PAGE), None);
        assert_eq!(step(Some(3), 0, Move::Down, PAGE), None);
    }

    #[test]
    fn a_selection_past_the_rows_comes_back_in() {
        // The rows shrank under the selection (a refresh).
        assert_eq!(step(Some(9), 3, Move::Up, PAGE), Some(1));
        assert_eq!(step(Some(9), 3, Move::Down, PAGE), Some(2));
    }

    #[test]
    fn wrapping_goes_around() {
        assert_eq!(wrap(Some(2), 3, true), Some(0));
        assert_eq!(wrap(Some(0), 3, false), Some(2));
        assert_eq!(wrap(Some(1), 3, true), Some(2));
        assert_eq!(wrap(None, 3, true), Some(0));
        assert_eq!(wrap(None, 3, false), Some(2));
        assert_eq!(wrap(None, 0, true), None);
    }

    #[test]
    fn vim_keys_in_a_list() {
        let k = |s: &str| gpui::Keystroke::parse_with_os(s, gpui::OperatingSystem::Linux).unwrap();
        let typed = |c: &str| gpui::Keystroke {
            modifiers: gpui::Modifiers {
                shift: c.chars().all(|c| c.is_uppercase()),
                ..Default::default()
            },
            key: c.to_lowercase(),
            key_char: Some(c.into()),
        };
        assert_eq!(
            vim_list_key(&typed("j"), false, 10),
            Some(VimListKey::Move(Move::Down, 1))
        );
        assert_eq!(
            vim_list_key(&typed("k"), false, 10),
            Some(VimListKey::Move(Move::Up, 1))
        );
        assert_eq!(
            vim_list_key(&typed("G"), false, 10),
            Some(VimListKey::Move(Move::End, 1))
        );
        assert_eq!(vim_list_key(&typed("g"), false, 10), Some(VimListKey::G));
        assert_eq!(
            vim_list_key(&typed("g"), true, 10),
            Some(VimListKey::Move(Move::Home, 1))
        );
        assert_eq!(
            vim_list_key(&typed("/"), false, 10),
            Some(VimListKey::Search)
        );
        assert_eq!(
            vim_list_key(&k("ctrl-d"), false, 10),
            Some(VimListKey::Move(Move::Down, 5))
        );
        assert_eq!(
            vim_list_key(&k("ctrl-u"), false, 3),
            Some(VimListKey::Move(Move::Up, 1))
        );
        assert_eq!(vim_list_key(&typed("x"), false, 10), None);
        assert_eq!(vim_list_key(&k("alt-j"), false, 10), None);
        assert_eq!(vim_list_key(&k("ctrl-shift-d"), false, 10), None);
    }

    #[test]
    fn wrapping_skips_what_cannot_be_selected() {
        // Rows 0 and 3 are headers.
        let rows = [1, 2, 4];
        assert_eq!(wrap_among(&rows, Some(1), true), Some(2));
        assert_eq!(wrap_among(&rows, Some(2), true), Some(4));
        assert_eq!(wrap_among(&rows, Some(4), true), Some(1));
        assert_eq!(wrap_among(&rows, Some(1), false), Some(4));
        assert_eq!(wrap_among(&rows, None, true), Some(1));
        assert_eq!(wrap_among(&rows, Some(0), false), Some(4));
        assert_eq!(wrap_among(&[], Some(0), true), None);
    }

    #[test]
    fn a_view_scrolls_by_lines_pages_and_ends() {
        assert_eq!(scrolled(0., 100., 40., 10., Move::Down), 10.);
        assert_eq!(scrolled(0., 100., 40., 10., Move::Up), 0.);
        assert_eq!(scrolled(50., 100., 40., 10., Move::PageDown), 90.);
        assert_eq!(scrolled(90., 100., 40., 10., Move::PageDown), 100.);
        assert_eq!(scrolled(30., 100., 40., 10., Move::PageUp), 0.);
        assert_eq!(scrolled(30., 100., 40., 10., Move::End), 100.);
        assert_eq!(scrolled(30., 100., 40., 10., Move::Home), 0.);
        // Nothing to scroll.
        assert_eq!(scrolled(0., 0., 40., 10., Move::Down), 0.);
        assert_eq!(scrolled(0., -5., 40., 10., Move::End), 0.);
    }

    #[test]
    fn rows_scroll_by_whole_rows() {
        assert_eq!(rows_scrolled(0, 50, 10, Move::Down), 1);
        assert_eq!(rows_scrolled(0, 50, 10, Move::Up), 0);
        assert_eq!(rows_scrolled(0, 50, 10, Move::PageDown), 9);
        assert_eq!(rows_scrolled(38, 50, 10, Move::PageDown), 40);
        assert_eq!(rows_scrolled(20, 50, 10, Move::End), 40);
        assert_eq!(rows_scrolled(20, 50, 10, Move::Home), 0);
        assert_eq!(rows_scrolled(5, 3, 10, Move::Down), 0);
    }

    #[test]
    fn the_context_names_both() {
        let c = context("ProblemsTool");
        assert!(c.contains("ProblemsTool"));
        assert!(c.contains("List"));
    }
}
