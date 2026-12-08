//! Context menus and the main menu: Fleet's popup (`popup.*`) holding a
//! column of `listItem.*` rows, each a label with its shortcut in
//! `text.secondary` at the right, separators between groups, and submenus
//! that open beside the row (`Open In ›`, the main menu's `File ›`).
//! Opened at the pointer (right click, `show-context-menu`) or under a
//! toolbar button (the main menu); a row dispatches its action to the view
//! that had the focus before the menu opened.
//!
//! Batch 7 measured these (`docs/fleet-probe.md`, sixth pass): the popup's
//! top-left corner at the pointer, 6 px padding, 28 px rows with 8 px row
//! padding, a 12 px separator block, the width following the longest row.
//!
//! A filter menu (`ContextMenu::with_filter`, the History tool's chips, M10
//! git pass) starts with a field: typing keeps the rows whose label holds
//! the text, a section's label ("Recent") stays while a row under it does,
//! and the rows a `search` gives for the text follow. Its geometry is
//! `metrics::FILTER_MENU_*`.

use crate::actions::{PopupCancel, PopupConfirm, PopupDown, PopupLeft, PopupRight, PopupUp};
use crate::assets::icon;
use crate::input::{InputEvent, TextInput};
use crate::scrollbar::popup_list;
use crate::skin::{self, Cell, Skin};
use crate::theme::{Metrics, Theme};
use std::rc::Rc;

use gpui::{
    deferred, div, point, prelude::*, px, Action, AnyElement, App, Bounds, BoxShadow, Context,
    ElementId, Entity, EventEmitter, FocusHandle, Focusable, Font, FontFeatures, FontStyle,
    FontWeight, Hsla, Pixels, Point, ScrollHandle, ScrollWheelEvent, SharedString, Size,
    Subscription, TextRun, WeakEntity, Window,
};

/// What a data row runs when chosen.
pub type SelectFn = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct MenuItem {
    pub label: SharedString,
    pub shortcut: Option<SharedString>,
    pub action: Box<dyn Action>,
    pub enabled: bool,
    /// Runs instead of `action` (a row made from data, such as a branch).
    pub on_select: Option<SelectFn>,
    /// An icon before the label (the gutter run icon's menu: Fleet's green
    /// run and debug icons, twenty-fourth pass).
    pub icon: Option<MenuIcon>,
    /// What else the row carries (the branch menu's rows).
    pub extra: RowExtra,
}

/// What a row carries besides its label (M10, the branch-menu lane: the
/// branch tag's rows, `docs/fleet-probe.md` "M10 forms: branch-menu").
#[derive(Clone, Default)]
pub struct RowExtra {
    /// Text after the label in `text.secondary` (a branch's "↑0 ↓0").
    pub detail: Option<SharedString>,
    /// A dot in the icon's place (the current branch, 4.67 px), or, with
    /// `icon_room`, an empty icon place keeping the labels in a column.
    pub dot: Option<Hsla>,
    pub icon_room: bool,
    /// The label's colour instead of the list's (Delete in red).
    pub color: Option<Hsla>,
    /// The rows of the "⋮" button at the row's right end, shown while the
    /// row is hovered or selected; a click (or Right) opens them beside the
    /// row as a submenu.
    pub more: Option<Rc<Vec<MenuEntry>>>,
    /// A tooltip over the row, not over its "⋮" ("Checkout 'feature'").
    pub tooltip: Option<SharedString>,
    /// A title row with its chord (the workspace menu's "Recent workspaces
    /// Ctrl+Alt+W"): label and chord in `text.secondary`, never selected
    /// (the row is made disabled).
    pub title: bool,
}

/// A row's icon: an asset (`expui/run/run`) in `color`, 16 px at the row's
/// left padding with the popup's 4 px gap to the label (twenty-fourth pass:
/// the run icon's menu, label ink 20 px after the row's padding); the tui
/// skin puts `glyph` in a cell of its own instead.
#[derive(Clone)]
pub struct MenuIcon {
    pub path: SharedString,
    pub color: Hsla,
    pub glyph: &'static str,
}

pub enum MenuEntry {
    Item(MenuItem),
    Separator,
    /// A row with a chevron that opens `entries` beside it; with `filter`,
    /// a filter menu headed by a search row with that placeholder (the
    /// branch menu's "Remote Branches ›", remote-01).
    Submenu {
        label: SharedString,
        entries: Vec<MenuEntry>,
        filter: Option<SharedString>,
    },
    /// A line of help in `text.tertiary` closing the menu, never selected
    /// (the gutter run icon's "⇧Click on icon to Run, ⌥Click to Debug",
    /// right under the last row with no separator; twenty-fourth pass).
    Hint(SharedString),
    /// M10: a title over the rows after it in `text.secondary`, never
    /// selected (the problems widget's "Sort by"; `MENU_HEADER_HEIGHT`).
    Header(SharedString),
    /// A filter menu's group label with a rule after it ("Recent", the
    /// History tool's path chip); its rows sit further in. Never selected.
    Section(SharedString),
}

impl MenuEntry {
    /// A row for a Fleet action id: its title and chord from the keymap.
    pub fn action(id: &str, cx: &App) -> Option<MenuEntry> {
        let action = crate::keymap::action_for(id)?;
        Some(MenuEntry::Item(MenuItem {
            label: crate::keymap::action_title(id).into(),
            shortcut: crate::keymap::hint_for(cx, id).map(Into::into),
            action,
            enabled: true,
            on_select: None,
            icon: None,
            extra: RowExtra::default(),
        }))
    }

    /// A row that runs a closure (the branch tag's menu lists branches).
    pub fn custom(
        label: impl Into<SharedString>,
        f: impl Fn(&mut Window, &mut App) + 'static,
    ) -> MenuEntry {
        MenuEntry::Item(MenuItem {
            label: label.into(),
            shortcut: None,
            action: Box::new(PopupCancel),
            enabled: true,
            on_select: Some(Rc::new(f)),
            icon: None,
            extra: RowExtra::default(),
        })
    }

    /// A row with its own label (the id gives the action and the chord).
    pub fn labelled(label: impl Into<SharedString>, id: &str, cx: &App) -> Option<MenuEntry> {
        let mut entry = Self::action(id, cx)?;
        if let MenuEntry::Item(item) = &mut entry {
            item.label = label.into();
        }
        Some(entry)
    }

    /// A greyed row that does nothing (a feature of a later milestone).
    pub fn disabled(label: impl Into<SharedString>) -> MenuEntry {
        MenuEntry::Item(MenuItem {
            label: label.into(),
            shortcut: None,
            action: Box::new(PopupCancel),
            enabled: false,
            on_select: None,
            icon: None,
            extra: RowExtra::default(),
        })
    }

    pub fn submenu(label: impl Into<SharedString>, entries: Vec<MenuEntry>) -> MenuEntry {
        MenuEntry::Submenu {
            label: label.into(),
            entries,
            filter: None,
        }
    }

    /// A submenu headed by a search row filtering its rows (`placeholder`,
    /// Fleet's "Search").
    pub fn filtered_submenu(
        label: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        entries: Vec<MenuEntry>,
    ) -> MenuEntry {
        MenuEntry::Submenu {
            label: label.into(),
            entries,
            filter: Some(placeholder.into()),
        }
    }

    /// The row's extras, when it is a row.
    pub fn extra_mut(&mut self) -> Option<&mut RowExtra> {
        match self {
            MenuEntry::Item(i) => Some(&mut i.extra),
            _ => None,
        }
    }

    fn clone_entry(&self) -> MenuEntry {
        match self {
            MenuEntry::Item(i) => MenuEntry::Item(MenuItem {
                label: i.label.clone(),
                shortcut: i.shortcut.clone(),
                action: i.action.boxed_clone(),
                enabled: i.enabled,
                on_select: i.on_select.clone(),
                icon: i.icon.clone(),
                extra: i.extra.clone(),
            }),
            MenuEntry::Separator => MenuEntry::Separator,
            MenuEntry::Hint(text) => MenuEntry::Hint(text.clone()),
            MenuEntry::Header(text) => MenuEntry::Header(text.clone()),
            MenuEntry::Section(text) => MenuEntry::Section(text.clone()),
            MenuEntry::Submenu {
                label,
                entries,
                filter,
            } => MenuEntry::Submenu {
                label: label.clone(),
                entries: entries.iter().map(MenuEntry::clone_entry).collect(),
                filter: filter.clone(),
            },
        }
    }

    fn selectable(&self) -> bool {
        match self {
            MenuEntry::Item(i) => i.enabled,
            MenuEntry::Separator
            | MenuEntry::Hint(_)
            | MenuEntry::Header(_)
            | MenuEntry::Section(_) => false,
            MenuEntry::Submenu { .. } => true,
        }
    }

    /// The text a filter matches: a row's or a submenu's label.
    fn label(&self) -> Option<&SharedString> {
        match self {
            MenuEntry::Item(i) => Some(&i.label),
            MenuEntry::Submenu { label, .. } => Some(label),
            _ => None,
        }
    }
}

/// The rows of `all` a filter menu shows for `query`: every row whose label
/// holds it (ignoring case), a section while a row under it stays, and no
/// separators or hints once something is typed. An empty query keeps all.
pub fn filter_entries(all: &[MenuEntry], query: &str) -> Vec<MenuEntry> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return all.iter().map(MenuEntry::clone_entry).collect();
    }
    let mut out: Vec<MenuEntry> = Vec::new();
    let mut section: Option<&MenuEntry> = None;
    for entry in all {
        match entry {
            MenuEntry::Section(_) => section = Some(entry),
            MenuEntry::Separator | MenuEntry::Hint(_) => {}
            _ => {
                if entry
                    .label()
                    .is_some_and(|l| l.to_lowercase().contains(&query))
                {
                    if let Some(head) = section.take() {
                        out.push(head.clone_entry());
                    }
                    out.push(entry.clone_entry());
                }
            }
        }
    }
    out
}

/// What a query adds to a filter menu's rows (the path chip: the tracked
/// files that match).
pub type SearchFn = Rc<dyn Fn(&str) -> Vec<MenuEntry>>;

/// A filter menu's field and every row it filters.
struct MenuFilter {
    input: Entity<TextInput>,
    all: Vec<MenuEntry>,
    search: Option<SearchFn>,
    /// Whether any row sits in a section (the frame then ends closer).
    sections: bool,
    /// The search row's form (a magnifier, the text, a rule under it; the
    /// branch menu's "Remote Branches ›", remote-01) instead of a boxed field.
    search_row: bool,
    _subscription: Subscription,
}

#[derive(Clone, Debug)]
pub enum MenuEvent {
    /// Escape or a click elsewhere closed this menu (a submenu's parent stays).
    Dismissed,
    /// A row ran its action: every menu in the chain closes.
    Activated,
}

pub struct ContextMenu {
    entries: Vec<MenuEntry>,
    /// Where the menu's top-left corner goes, in window coordinates; moved
    /// inside the window when it would not fit.
    position: Point<Pixels>,
    selected: Option<usize>,
    focus_handle: FocusHandle,
    /// The view to give the focus back to, and to dispatch the action on.
    return_focus: Option<FocusHandle>,
    /// The open submenu, and the row it belongs to.
    child: Option<(usize, Entity<ContextMenu>, Subscription)>,
    /// Where the last frame put the menu, for placing a submenu and for
    /// telling a click on the submenu from a click outside.
    laid: Bounds<Pixels>,
    /// The rows, which scroll when the menu is cut to the window's height.
    scroll: ScrollHandle,
    /// A submenu's parent menu and the row it opened from: the Fleet skin
    /// places the submenu beside that row each frame, and the parent gets
    /// the keys back when the submenu closes from the keyboard.
    parent: Option<(WeakEntity<ContextMenu>, usize)>,
    /// A filter menu's field (`with_filter`).
    filter: Option<MenuFilter>,
    /// The open child is the row's "⋮" menu, not a submenu row's.
    child_is_more: bool,
    /// The most the frame grows to (`with_max_width`); a row's detail is
    /// cut with "..." to fit (the workspace menu's recent paths).
    max_width: Option<f32>,
}

impl EventEmitter<MenuEvent> for ContextMenu {}

impl Focusable for ContextMenu {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        // A filter menu takes the keys in its field; the arrows, Enter and
        // Escape reach the menu through it.
        match &self.filter {
            Some(filter) => filter.input.read(cx).focus_handle(cx),
            None => self.focus_handle.clone(),
        }
    }
}

impl ContextMenu {
    pub fn new(
        entries: Vec<MenuEntry>,
        position: Point<Pixels>,
        return_focus: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) -> Self {
        // Fleet's menus start with no row selected; the first arrow key selects.
        ContextMenu {
            entries,
            position,
            selected: None,
            focus_handle: cx.focus_handle(),
            return_focus,
            child: None,
            laid: Bounds::default(),
            scroll: ScrollHandle::new(),
            parent: None,
            filter: None,
            child_is_more: false,
            max_width: None,
        }
    }

    /// The frame grows with its rows up to `width` (unzoomed), a row's
    /// detail then ending in "..." (the workspace menu).
    pub fn with_max_width(mut self, width: f32) -> Self {
        self.max_width = Some(width);
        self
    }

    /// A menu that starts with a field whose `placeholder` names what it
    /// filters ("Branch", "Path", "Author"); `search` adds rows for a query.
    pub fn with_filter(
        entries: Vec<MenuEntry>,
        placeholder: impl Into<SharedString>,
        search: Option<SearchFn>,
        position: Point<Pixels>,
        return_focus: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::filtered(
            entries,
            placeholder,
            search,
            false,
            position,
            return_focus,
            cx,
        )
    }

    /// A filter menu with its field as a boxed field (`with_filter`) or as
    /// Fleet's search row (`search_row`).
    fn filtered(
        entries: Vec<MenuEntry>,
        placeholder: impl Into<SharedString>,
        search: Option<SearchFn>,
        search_row: bool,
        position: Point<Pixels>,
        return_focus: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| TextInput::new(placeholder, cx));
        let subscription =
            cx.subscribe(
                &input,
                |this: &mut Self, _, event: &InputEvent, cx| match event {
                    InputEvent::Changed => this.refilter(cx),
                    InputEvent::Submit { .. } => this.submit_from_field(cx),
                    InputEvent::Cancel => this.dismiss_from_field(cx),
                    InputEvent::Tab { .. } => {}
                },
            );
        let sections = entries.iter().any(|e| matches!(e, MenuEntry::Section(_)));
        let mut menu = ContextMenu::new(
            entries.iter().map(MenuEntry::clone_entry).collect(),
            position,
            return_focus,
            cx,
        );
        menu.filter = Some(MenuFilter {
            input,
            all: entries,
            search,
            sections,
            search_row,
            _subscription: subscription,
        });
        menu
    }

    /// Whether the keys are with this menu (its frame or its field).
    fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus_handle.is_focused(window)
            || self
                .filter
                .as_ref()
                .is_some_and(|f| f.input.read(cx).is_focused(window))
    }

    /// The rows again for the field's text; the first row is selected while
    /// something is typed.
    fn refilter(&mut self, cx: &mut Context<Self>) {
        let Some(filter) = &self.filter else {
            return;
        };
        let query = filter.input.read(cx).text().to_string();
        let mut entries = filter_entries(&filter.all, &query);
        if let Some(search) = &filter.search {
            if !query.trim().is_empty() {
                entries.extend(search(&query));
            }
        }
        self.close_child(cx);
        self.scroll.set_offset(Point::default());
        self.entries = entries;
        self.selected = if query.trim().is_empty() {
            None
        } else {
            self.selectable_indices().first().copied()
        };
        cx.notify();
    }

    /// Enter in the field: the selected row, else the first.
    fn submit_from_field(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self
            .selected
            .or_else(|| self.selectable_indices().first().copied())
        else {
            return;
        };
        let entity = cx.entity();
        cx.defer(move |cx| {
            if let Some(window) = cx.active_window() {
                let _ = window.update(cx, |_, window, cx| {
                    entity.update(cx, |this, cx| this.activate(ix, window, cx));
                });
            }
        });
    }

    /// Escape in the field closes the menu. A search row with text clears
    /// it first, and a second Escape closes every menu in the chain (Fleet,
    /// remote-03, remote-05).
    fn dismiss_from_field(&mut self, cx: &mut Context<Self>) {
        if let Some(filter) = self.filter.as_ref().filter(|f| f.search_row) {
            if !filter.input.read(cx).is_empty() {
                // The row selected stays selected (remote-03).
                let kept = self
                    .selected
                    .and_then(|ix| self.entries.get(ix))
                    .and_then(MenuEntry::label)
                    .cloned();
                let input = filter.input.clone();
                input.update(cx, |i, cx| i.set_text_at_end("", cx));
                self.refilter(cx);
                self.selected = kept
                    .and_then(|label| self.entries.iter().position(|e| e.label() == Some(&label)));
                if let Some(ix) = self.selected {
                    self.scroll.scroll_to_item(ix);
                }
                return;
            }
            if self.parent.is_some() {
                let entity = cx.entity();
                cx.defer(move |cx| {
                    if let Some(window) = cx.active_window() {
                        let _ = window.update(cx, |_, window, cx| {
                            entity.update(cx, |this, cx| {
                                this.restore_focus(window, cx);
                                cx.emit(MenuEvent::Activated);
                            });
                        });
                    }
                });
                return;
            }
        }
        let entity = cx.entity();
        cx.defer(move |cx| {
            if let Some(window) = cx.active_window() {
                let _ = window.update(cx, |_, window, cx| {
                    entity.update(cx, |this, cx| this.dismiss(window, cx));
                });
            }
        });
    }

    fn selectable_indices(&self) -> Vec<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.selectable())
            .map(|(ix, _)| ix)
            .collect()
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let rows = self.selectable_indices();
        if rows.is_empty() {
            return;
        }
        let pos = self
            .selected
            .and_then(|s| rows.iter().position(|&e| e == s));
        let next = match (pos, forward) {
            (None, true) => 0,
            (None, false) => rows.len() - 1,
            (Some(p), true) => (p + 1) % rows.len(),
            (Some(p), false) => (p + rows.len() - 1) % rows.len(),
        };
        self.selected = Some(rows[next]);
        self.scroll.scroll_to_item(rows[next]);
        self.close_child(cx);
        cx.notify();
    }

    fn up(&mut self, _: &PopupUp, _: &mut Window, cx: &mut Context<Self>) {
        self.step(false, cx);
    }
    fn down(&mut self, _: &PopupDown, _: &mut Window, cx: &mut Context<Self>) {
        self.step(true, cx);
    }
    fn confirm(&mut self, _: &PopupConfirm, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected {
            self.activate(ix, window, cx);
        }
    }
    fn cancel(&mut self, _: &PopupCancel, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss(window, cx);
    }
    /// Right opens the selected submenu and moves the focus into it.
    /// On a row with a "⋮", Right opens its menu (estimate: Fleet's keys
    /// for it were not tried).
    fn right(&mut self, _: &PopupRight, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected {
            let opened = match self.entries.get(ix) {
                Some(MenuEntry::Submenu { .. }) => {
                    self.open_child(ix, cx);
                    true
                }
                Some(MenuEntry::Item(i)) if i.extra.more.is_some() => {
                    self.open_more(ix, cx);
                    true
                }
                _ => false,
            };
            if opened {
                if let Some((_, child, _)) = &self.child {
                    child.update(cx, |c, cx| {
                        if c.filter.is_none() {
                            c.selected = c.selectable_indices().first().copied();
                            if let Some(first) = c.selected {
                                c.scroll.scroll_to_item(first);
                            }
                        }
                        cx.notify();
                    });
                    let handle = child.read(cx).focus_handle(cx);
                    handle.focus(window, cx);
                }
            }
        }
    }
    /// Left closes a submenu and goes back to its parent.
    fn left(&mut self, _: &PopupLeft, window: &mut Window, cx: &mut Context<Self>) {
        if self.parent.is_some() {
            self.dismiss(window, cx);
        }
    }

    /// A menu opened without a view to go back to takes the one that had
    /// the focus as it opened: without it, Escape left the focus on the
    /// closed menu and no key reached the window (M10 walkthrough).
    pub fn return_focus_or(&mut self, focused: Option<FocusHandle>) {
        if self.return_focus.is_none() {
            self.return_focus = focused;
        }
    }

    /// The focus back to the view the menu came from. With none (a menu
    /// opened while nothing had the focus: the branch tag over an empty
    /// pane), the window is blurred: the closed menu's handle kept the keys
    /// from every binding (M10 branch-menu lane).
    fn restore_focus(&self, window: &mut Window, cx: &mut App) {
        match &self.return_focus {
            Some(handle) => handle.focus(window, cx),
            None => window.blur(),
        }
    }

    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_child(cx);
        if self.parent.is_none() {
            self.restore_focus(window, cx);
        } else if self.has_focus(window, cx) {
            // Left or Escape: the parent hears the keys again.
            if let Some(parent) = self.parent.as_ref().and_then(|(p, _)| p.upgrade()) {
                let handle = parent.read(cx).focus_handle.clone();
                handle.focus(window, cx);
            }
        }
        cx.emit(MenuEvent::Dismissed);
    }

    /// Runs row `ix`: the focus goes back first, so an editor action lands in
    /// the editor the menu was opened on. A submenu row opens its menu.
    fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.entries.get(ix) {
            Some(MenuEntry::Item(item)) if item.enabled => {
                let action = item.action.boxed_clone();
                let custom = item.on_select.clone();
                self.restore_focus(window, cx);
                match custom {
                    Some(f) => f(window, cx),
                    None => window.dispatch_action(action, cx),
                }
                cx.emit(MenuEvent::Activated);
            }
            Some(MenuEntry::Submenu { .. }) => self.open_child(ix, cx),
            _ => {}
        }
    }

    fn close_child(&mut self, cx: &mut Context<Self>) {
        if self.child.take().is_some() {
            self.child_is_more = false;
            cx.notify();
        }
    }

    /// The wheel over a scrolling menu closes its submenu, which would
    /// otherwise hang beside a row that moved.
    fn scroll_rows(&mut self, _: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.child.is_some() {
            self.close_child(cx);
            self.focus_handle(cx).focus(window, cx);
        }
    }

    /// Opens row `ix`'s "⋮" menu beside it, as a submenu.
    fn open_more(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.child_is_more && self.child.as_ref().is_some_and(|(o, _, _)| *o == ix) {
            return;
        }
        let Some(MenuEntry::Item(item)) = self.entries.get(ix) else {
            return;
        };
        let Some(more) = item.extra.more.clone() else {
            return;
        };
        let entries = more.iter().map(MenuEntry::clone_entry).collect();
        self.child.take();
        self.spawn_child(ix, entries, None, cx);
        self.child_is_more = true;
    }

    /// Opens row `ix`'s submenu beside it (its top at the row's top, its
    /// left where this menu ends).
    fn open_child(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some((open_ix, _, _)) = &self.child {
            if *open_ix == ix && !self.child_is_more {
                return;
            }
        }
        let Some(MenuEntry::Submenu {
            entries, filter, ..
        }) = self.entries.get(ix)
        else {
            return;
        };
        let entries: Vec<MenuEntry> = entries.iter().map(MenuEntry::clone_entry).collect();
        let filter = filter.clone();
        self.child.take();
        self.child_is_more = false;
        self.spawn_child(ix, entries, filter, cx);
    }

    /// A child menu for row `ix` beside it: a plain one, or a filter menu
    /// with Fleet's search row whose first row sits level with row `ix`
    /// (estimate: Fleet's "Remote Branches ›" hung 4.5 higher, remote-01).
    fn spawn_child(
        &mut self,
        ix: usize,
        entries: Vec<MenuEntry>,
        filter: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        // The tui skin places the submenu once, on cells: its first row
        // beside this row, its frame on this menu's right frame column. The
        // Fleet skin places it each frame from this menu (`placement`).
        let position = if Skin::current(cx) == Skin::Tui {
            let cell = Cell::current(cx);
            let position = point(
                self.laid.origin.x + self.laid.size.width - px(cell.w),
                self.laid.origin.y + cell.rows(ix),
            );
            match &filter {
                Some(_) => position - point(px(0.), cell.rows(2)),
                None => position,
            }
        } else {
            Point::default()
        };
        let return_focus = self.return_focus.clone();
        let parent = cx.weak_entity();
        let child = cx.new(|cx| {
            let mut menu = match filter {
                Some(placeholder) => ContextMenu::filtered(
                    entries,
                    placeholder,
                    None,
                    true,
                    position,
                    return_focus,
                    cx,
                ),
                None => ContextMenu::new(entries, position, return_focus, cx),
            };
            menu.parent = Some((parent, ix));
            menu
        });
        let subscription = cx.subscribe(&child, |this, _, event: &MenuEvent, cx| match event {
            MenuEvent::Activated => cx.emit(MenuEvent::Activated),
            MenuEvent::Dismissed => {
                this.child = None;
                this.child_is_more = false;
                cx.notify();
            }
        });
        self.child = Some((ix, child, subscription));
        self.selected = Some(ix);
        cx.notify();
    }

    /// The y offset of row `ix` inside the padded column.
    fn offset_of(&self, ix: usize, m: &Metrics) -> Pixels {
        let row = if self.boxed_filter() {
            m.filter_menu_row_height
        } else {
            m.menu_row_height
        };
        let mut y = px(0.);
        for e in self.entries.iter().take(ix) {
            y += match e {
                MenuEntry::Separator => px(1. + 2. * m.menu_separator_pad),
                MenuEntry::Hint(_) => px(m.menu_hint_height),
                MenuEntry::Header(_) => px(m.menu_header_height),
                MenuEntry::Section(_) => px(m.filter_menu_section_height),
                _ => px(row),
            };
        }
        y
    }

    /// A filter menu's frame above its rows (the field and the gap under
    /// it) and below them, from the frame's outer edges.
    fn filter_pads(&self, m: &Metrics) -> Option<(f32, f32)> {
        let filter = self.filter.as_ref()?;
        if filter.search_row {
            // remote-01: the frame's pad, the 24 px row, the pad, a rule,
            // the pad, then the rows; the pad under them.
            let top = 3. * m.popup_pad + m.popup_field_height + 1.;
            return Some((top, m.popup_pad));
        }
        let top = m.filter_menu_pad + m.filter_menu_field_height + m.filter_menu_field_gap;
        let bottom = if filter.sections {
            m.filter_menu_section_bottom_pad
        } else {
            m.filter_menu_bottom_pad
        };
        Some((top, bottom))
    }

    /// A filter menu with the boxed field (the History chips' form).
    fn boxed_filter(&self) -> bool {
        self.filter.as_ref().is_some_and(|f| !f.search_row)
    }

    /// The menu's height at the current metrics, its frame included, to
    /// keep it inside the window.
    fn height(&self, m: &Metrics) -> Pixels {
        let bottom = match self.filter_pads(m) {
            // The boxed field's pads are taken from the frame's outer edges.
            Some((_, bottom)) if self.boxed_filter() => bottom,
            Some((_, bottom)) => bottom + 1.,
            None => m.popup_pad + 1.,
        };
        self.row_inset(m) + self.offset_of(self.entries.len(), m) + px(bottom)
    }

    /// The first row's offset from the frame's outer top edge.
    fn row_inset(&self, m: &Metrics) -> Pixels {
        match self.filter_pads(m) {
            Some((top, _)) if self.boxed_filter() => px(top),
            Some((top, _)) => px(top + 1.),
            None => px(m.popup_pad + 1.),
        }
    }

    /// Where the Fleet skin puts the menu (`menu_placement::context_menu`):
    /// a root menu at its position; a submenu with its first row level with
    /// its opener row as scrolled now (a filter submenu's field above it),
    /// overlapping the parent by the frame's pad.
    fn placement(
        &self,
        desired: Size<Pixels>,
        viewport: Size<Pixels>,
        m: &Metrics,
        cx: &App,
    ) -> Bounds<Pixels> {
        let parent = self.parent.as_ref().and_then(|(menu, ix)| {
            let menu = menu.upgrade()?;
            let menu = menu.read(cx);
            let offset = menu.row_inset(m) + menu.offset_of(*ix, m) + menu.scroll.offset().y
                - self.row_inset(m);
            Some((menu.laid, offset))
        });
        crate::menu_placement::context_menu(
            self.position,
            desired,
            viewport,
            px(m.island_margin),
            parent,
            px(m.popup_pad),
        )
    }

    /// Whether `position` falls on this menu or any open submenu.
    pub fn contains(&self, position: Point<Pixels>, cx: &App) -> bool {
        self.laid.contains(&position)
            || self
                .child
                .as_ref()
                .is_some_and(|(_, c, _)| c.read(cx).contains(position, cx))
    }

    /// Whether a row keeps a dot's room (the branch menu): its submenu rows
    /// then start their labels there too ("Remote Branches ›", remote-01).
    fn dot_room(&self) -> bool {
        self.entries.iter().any(|e| match e {
            MenuEntry::Item(i) => i.extra.dot.is_some() || i.extra.icon_room,
            _ => false,
        })
    }

    /// The widest row: label, the gap, and the shortcut or the chevron.
    fn content_width(&self, theme: &Theme, m: &Metrics, window: &Window) -> Pixels {
        let font = Font {
            family: theme.ui_font.clone(),
            features: FontFeatures::default(),
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
            fallbacks: None,
        };
        let measure = |text: &SharedString| -> Pixels {
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color: theme.text_primary,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(text.clone(), px(m.ui_font_size), &[run], None)
                .width
                // A text's box is its shaped width rounded up.
                .ceil()
        };
        let mut widest = px(0.);
        let rows = match &self.filter {
            Some(filter) if filter.search_row => &filter.all,
            _ => &self.entries,
        };
        let room = self.dot_room();
        for e in rows {
            let w = match e {
                MenuEntry::Item(i) => {
                    measure(&i.label)
                        + if i.extra.dot.is_some() || i.extra.icon_room {
                            px(m.menu_dot_slot + m.popup_row_icon_gap)
                        } else if i.icon.is_some() {
                            px(m.icon_size + m.popup_row_icon_gap)
                        } else {
                            px(0.)
                        }
                        + i.extra
                            .detail
                            .as_ref()
                            .map(|d| px(m.menu_detail_gap) + measure(d))
                            .unwrap_or(px(0.))
                        + i.extra
                            .more
                            .as_ref()
                            .map(|_| px(m.menu_more_gap + m.menu_more_button))
                            .unwrap_or(px(0.))
                        + i.shortcut
                            .as_ref()
                            .map(|s| px(m.menu_shortcut_gap) + measure(s))
                            .unwrap_or(px(0.))
                }
                MenuEntry::Submenu { label, .. } => {
                    measure(label)
                        + px(m.menu_shortcut_gap)
                        + px(m.icon_size)
                        + if room {
                            px(m.menu_dot_slot + m.popup_row_icon_gap)
                        } else {
                            px(0.)
                        }
                }
                MenuEntry::Hint(text) | MenuEntry::Header(text) | MenuEntry::Section(text) => {
                    measure(text)
                }
                MenuEntry::Separator => px(0.),
            };
            widest = widest.max(w);
        }
        let section_indent = if self.filter.as_ref().is_some_and(|f| f.sections) {
            m.filter_menu_section_indent
        } else {
            0.
        };
        // The frame's 1 px border is outside the plain menu's pads (a boxed
        // filter's pads count from the outer edge). Without it the widest row
        // was 2 px short of its own text and its label ended in "…"
        // ("Toggle Bottom Pa…" in View). An estimate: Fleet's widest row not
        // measured (`docs/fleet-probe.md`).
        let border = if self.boxed_filter() { 0. } else { 2. };
        widest + px(2. * m.menu_row_pad_x + 2. * m.popup_pad + border + section_indent)
    }
}

impl Render for ContextMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if Skin::current(cx) == Skin::Tui {
            return self.render_tui(window, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let entity = cx.entity();
        let viewport = window.viewport_size();
        let min_width = if self.boxed_filter() {
            m.filter_menu_width
        } else if self.filter.is_some() {
            m.search_menu_min_width
        } else {
            m.menu_min_width
        };
        let mut width = self.content_width(&theme, &m, window).max(px(min_width));
        if let Some(max) = self.max_width {
            width = width.min(px(max * m.zoom).max(px(min_width)));
        }
        let height = self.height(&m);
        let row_height = if self.boxed_filter() {
            m.filter_menu_row_height
        } else {
            m.menu_row_height
        };
        // Rows under a section sit further in.
        let mut in_section = false;
        let room = self.dot_room();
        let indents: Vec<f32> = self
            .entries
            .iter()
            .map(|e| {
                if matches!(e, MenuEntry::Section(_)) {
                    in_section = true;
                }
                if in_section {
                    m.filter_menu_section_indent
                } else {
                    0.
                }
            })
            .collect();
        self.laid = self.placement(Size { width, height }, viewport, &m, cx);
        let rows = self
            .entries
            .iter()
            .enumerate()
            .map(|(ix, entry)| match entry {
                MenuEntry::Separator => div()
                    .id(ElementId::NamedInteger("menu-sep".into(), ix as u64))
                    .my(px(m.menu_separator_pad))
                    .h(px(1.))
                    .flex_shrink_0()
                    .bg(theme.popup_separator)
                    .into_any_element(),
                // The hint sits on a row's 28 px line but its box ends
                // `menu_hint_height` down, the line running into the
                // padding (Fleet's menu ends 26.5 under the hint's top).
                MenuEntry::Hint(text) => div()
                    .id(ElementId::NamedInteger("menu-hint".into(), ix as u64))
                    .h(px(m.menu_hint_height))
                    .flex_shrink_0()
                    .child(
                        div()
                            .h(px(m.menu_row_height))
                            .px(px(m.menu_row_pad_x))
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .text_color(theme.text_tertiary)
                            .child(text.clone()),
                    )
                    .into_any_element(),
                // Its text on a row's 28 px line at the top of a taller box.
                MenuEntry::Header(text) => div()
                    .id(ElementId::NamedInteger("menu-header".into(), ix as u64))
                    .h(px(m.menu_header_height))
                    .flex_shrink_0()
                    .child(
                        div()
                            .h(px(m.menu_row_height))
                            .px(px(m.menu_row_pad_x))
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .text_color(theme.text_secondary)
                            .child(text.clone()),
                    )
                    .into_any_element(),
                // A section: its label at the field's left, a rule to the
                // field's right edge (M10 git pass, `history-03`).
                MenuEntry::Section(text) => div()
                    .id(ElementId::NamedInteger("menu-section".into(), ix as u64))
                    .h(px(m.filter_menu_section_height))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px(px(m.filter_menu_pad - m.popup_pad))
                    .gap(px(m.filter_menu_section_rule_gap))
                    .child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_size(px(m.filter_menu_section_font))
                            .text_color(theme.text_tertiary)
                            .child(text.clone()),
                    )
                    .child(div().flex_1().h(px(1.)).bg(theme.popup_border))
                    .into_any_element(),
                MenuEntry::Item(_) | MenuEntry::Submenu { .. } => {
                    let (label, shortcut, enabled, submenu, row_icon) = match entry {
                        MenuEntry::Item(i) => (
                            i.label.clone(),
                            i.shortcut.clone(),
                            i.enabled,
                            false,
                            i.icon.clone(),
                        ),
                        MenuEntry::Submenu { label, .. } => (label.clone(), None, true, true, None),
                        MenuEntry::Separator
                        | MenuEntry::Hint(_)
                        | MenuEntry::Header(_)
                        | MenuEntry::Section(_) => {
                            unreachable!()
                        }
                    };
                    let extra = match entry {
                        MenuEntry::Item(i) => i.extra.clone(),
                        _ => RowExtra::default(),
                    };
                    let selected = self.selected == Some(ix);
                    let more_open =
                        self.child_is_more && self.child.as_ref().is_some_and(|(o, _, _)| *o == ix);
                    let entity = entity.clone();
                    // The "⋮" at the row's right end, on the hovered or
                    // selected row (diff-forms branch-12, -13; more-02):
                    // `MENU_MORE_BUTTON` square, `ghostButton.off.background.
                    // hovered` under the pointer.
                    let more = extra.more.as_ref().filter(|_| enabled).map(|_| {
                        let entity = entity.clone();
                        div()
                            .id(ElementId::NamedInteger("menu-more".into(), ix as u64))
                            .flex_shrink_0()
                            .size(px(m.menu_more_button))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(m.menu_more_radius))
                            .when(!selected, |d| d.invisible())
                            .hover(|s| s.bg(theme.ghost_hovered))
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                entity.update(cx, |this, cx| this.open_more(ix, cx));
                            })
                            .child(icon(
                                "expui/general/moreVertical",
                                m.icon_size,
                                theme.list_text_focused,
                            ))
                    });
                    let dot =
                        (extra.dot.is_some() || extra.icon_room || (submenu && room)).then(|| {
                            div()
                                .w(px(m.menu_dot_slot))
                                .h(px(m.icon_size))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .children(extra.dot.map(|color| {
                                    div().size(px(m.menu_dot)).rounded_full().bg(color)
                                }))
                        });
                    let label_color = extra
                        .color
                        .filter(|_| enabled)
                        .or(extra.title.then_some(theme.text_secondary));
                    let capped = self.max_width.is_some();
                    div()
                        .id(ElementId::NamedInteger("menu-row".into(), ix as u64))
                        .h(px(row_height))
                        .pl(px(m.menu_row_pad_x + indents[ix]))
                        .pr(px(m.menu_row_pad_x))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(m.menu_shortcut_gap))
                        .rounded(px(m.popup_row_radius))
                        .whitespace_nowrap()
                        .text_color(if enabled {
                            theme.list_text
                        } else {
                            theme.text_disabled
                        })
                        .when(enabled, |d| {
                            d.cursor_pointer()
                                .when(selected, |d| {
                                    d.bg(theme.list_bg_focused)
                                        .text_color(theme.list_text_focused)
                                })
                                .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                                .on_mouse_move({
                                    let entity = entity.clone();
                                    move |_, _, cx| {
                                        entity.update(cx, |this, cx| {
                                            if this.selected != Some(ix) {
                                                this.selected = Some(ix);
                                                cx.notify();
                                            }
                                            if submenu {
                                                this.open_child(ix, cx);
                                            } else if !more_open {
                                                this.close_child(cx);
                                            }
                                        })
                                    }
                                })
                                .on_click(move |_, window, cx| {
                                    entity.update(cx, |this, cx| this.activate(ix, window, cx))
                                })
                        })
                        .child(
                            div()
                                .id(ElementId::NamedInteger("menu-label".into(), ix as u64))
                                .flex_1()
                                // Cut to the window's width, the label ends in "…".
                                .min_w_0()
                                .overflow_hidden()
                                .h_full()
                                .flex()
                                .items_center()
                                .gap(px(m.popup_row_icon_gap))
                                .children(row_icon.map(|i| icon(&i.path, m.icon_size, i.color)))
                                .children(dot)
                                .child(
                                    div()
                                        .overflow_hidden()
                                        // A capped menu cuts the detail, not the name.
                                        .when(capped, |d| d.flex_shrink_0())
                                        .when_some(label_color, |d, c| d.text_color(c))
                                        .child(crate::label::fitted(label)),
                                )
                                .children(extra.detail.clone().map(|d| {
                                    div()
                                        .ml(px(m.menu_detail_gap - m.popup_row_icon_gap))
                                        .text_color(theme.text_secondary)
                                        .when(capped, |d| {
                                            d.min_w_0().overflow_hidden().text_overflow(
                                                gpui::TextOverflow::Truncate("...".into()),
                                            )
                                        })
                                        .child(d)
                                }))
                                .when_some(extra.tooltip.clone().filter(|_| enabled), |d, t| {
                                    d.tooltip(crate::tooltip::Tooltip::in_menu(t))
                                }),
                        )
                        .children(more)
                        .children(shortcut.map(|s| {
                            div()
                                .flex_shrink_0()
                                .text_color(if enabled || extra.title {
                                    theme.text_secondary
                                } else {
                                    theme.text_disabled
                                })
                                .child(s)
                        }))
                        .when(submenu, |d| {
                            d.child(icon(
                                "expui/general/chevronRight",
                                m.icon_size,
                                theme.text_secondary,
                            ))
                        })
                        .into_any_element()
                }
            });
        let close = entity.clone();
        let child = self.child.as_ref().map(|(_, c, _)| c.clone());
        // A filter menu's field heads the rows; the frame's pads count from
        // its outer edge, inside the 1 px border.
        let field = self.filter.as_ref().map(|filter| {
            if filter.search_row {
                // remote-01: the magnifier at the rows' text inset, the
                // text 4 after it, a 1 px `popup.separator` rule under the
                // 24 px row with the pads around it.
                return div()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(m.popup_field_height))
                            .pl(px(m.popup_row_pad_x))
                            .flex()
                            .items_center()
                            .gap(px(m.popup_row_icon_gap))
                            .child(icon(
                                "expui/general/search",
                                m.icon_size,
                                theme.icon_secondary,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .child(filter.input.clone()),
                            ),
                    )
                    .child(
                        div()
                            .my(px(m.popup_pad))
                            .h(px(1.))
                            .bg(theme.popup_separator),
                    );
            }
            let focused = filter.input.read(cx).is_focused(window);
            // The focus outline is a ring of its own around the field (2 px
            // `inputField.focusOutline`, history-02), drawn as a box behind it.
            let ring = if focused { m.focus_outline } else { 0. };
            let field = div()
                .size_full()
                .flex()
                .items_center()
                .px(px(m.filter_menu_field_pad_x))
                .rounded(px(m.input_radius))
                .map(|d| {
                    if focused {
                        d.bg(theme.popup_bg.blend(theme.input_bg))
                            .border(crate::theme::device_line(window, m.input_focus_border))
                            .border_color(theme.input_focus_border)
                    } else {
                        d.bg(theme.input_bg)
                            .border_1()
                            .border_color(theme.input_border)
                    }
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(filter.input.clone()),
                );
            div()
                .flex_shrink_0()
                .mx(px(m.filter_menu_pad - m.popup_pad - ring))
                .mt(px(-ring))
                .mb(px(m.filter_menu_field_gap - ring))
                .h(px(m.filter_menu_field_height + 2. * ring))
                .p(px(ring))
                .rounded(px(m.input_radius + ring))
                .when(focused, |d| d.bg(theme.input_focus_outline))
                .child(field)
        });
        let pads = self.filter_pads(&m);
        let frame = div()
            .id("context-menu")
            .key_context("Popup")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_mouse_down_out(move |event, window, cx| {
                close.update(cx, |this, cx| {
                    // A click on the open submenu is not a click outside.
                    if !this.contains(event.position, cx) {
                        this.dismiss(window, cx);
                    }
                });
            })
            .occlude()
            .absolute()
            .left(self.laid.left())
            .top(self.laid.top())
            .w(self.laid.size.width)
            .h(self.laid.size.height)
            .flex()
            .flex_col()
            .map(|d| match pads {
                Some(_) if !self.boxed_filter() => d.p(px(m.popup_pad)),
                Some((_, bottom)) => d
                    .pt(px(m.filter_menu_pad - 1.))
                    .pb(px(bottom - 1.))
                    .px(px(m.popup_pad - 1.)),
                None => d.p(px(m.popup_pad)),
            })
            .rounded(px(m.popup_radius))
            .border_1()
            .border_color(theme.popup_border)
            .bg(theme.popup_bg)
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .text_color(theme.popup_text)
            .shadow(vec![BoxShadow {
                color: theme.shadow_medium,
                offset: point(px(0.), px(m.popup_shadow_offset_y)),
                blur_radius: px(m.popup_shadow_blur),
                spread_radius: px(0.),
            }])
            .children(field)
            .child(
                // Cut to the window's height, the rows scroll.
                popup_list(
                    div()
                        .id("menu-rows")
                        .flex_1()
                        .w_full()
                        .flex()
                        .flex_col()
                        .on_scroll_wheel(cx.listener(Self::scroll_rows))
                        .children(rows),
                    "menu-scrollbar",
                    &self.scroll,
                    &theme,
                    &m,
                )
                .flex_1()
                .w_full(),
            );
        // The box in window coordinates, and an open submenu beside it (a
        // child of the box would be placed against the box's origin).
        deferred(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_0()
                .child(frame)
                .children(child),
        )
        .into_any_element()
    }
}

impl ContextMenu {
    /// The menu in the tui skin: a box of whole cells on the window's grid,
    /// a row per entry (`  Label      ⌘C `), separators as rules joining the
    /// frame, `▸` closing a submenu row, the selected row filled.
    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let entity = cx.entity();
        let focused = self.focus_handle.is_focused(window)
            || self
                .filter
                .as_ref()
                .is_some_and(|f| f.input.read(cx).is_focused(window));
        let inner = self
            .entries
            .iter()
            .map(|e| match e {
                MenuEntry::Item(i) => {
                    2 + Cell::text_cols(&i.label)
                        + if i.icon.is_some() || i.extra.dot.is_some() || i.extra.icon_room {
                            2
                        } else {
                            0
                        }
                        + i.extra
                            .detail
                            .as_ref()
                            .map(|d| 1 + Cell::text_cols(d))
                            .unwrap_or(0)
                        + i.extra.more.as_ref().map(|_| 3).unwrap_or(0)
                        + i.shortcut
                            .as_ref()
                            .map(|s| 3 + Cell::text_cols(s))
                            .unwrap_or(0)
                }
                MenuEntry::Submenu { label, .. } => {
                    2 + Cell::text_cols(label) + 3 + if self.dot_room() { 2 } else { 0 }
                }
                MenuEntry::Hint(text) | MenuEntry::Header(text) | MenuEntry::Section(text) => {
                    2 + Cell::text_cols(text)
                }
                MenuEntry::Separator => 0,
            })
            .max()
            .unwrap_or(0)
            .max(12);
        // A filter menu: its field on the first row, a rule under it, the
        // rows under a section one cell further in.
        let head = if self.filter.is_some() { 2 } else { 0 };
        let inner = if self.filter.is_some() {
            inner.max(20)
        } else {
            inner
        };
        let viewport = window.viewport_size();
        let max_cols = Cell::fit(viewport.width, cell.w).max(4);
        let max_rows = Cell::fit(viewport.height, cell.h).max(3);
        let cols = (inner + 2).min(max_cols);
        let rows = (self.entries.len() + head + 2).min(max_rows);
        let (width, height) = (cell.cols(cols), cell.rows(rows));
        let left = skin::floor_to(
            self.position.x.min(viewport.width - width).max(px(0.)),
            cell.w,
        );
        let top = skin::floor_to(
            self.position.y.min(viewport.height - height).max(px(0.)),
            cell.h,
        );
        self.laid = Bounds {
            origin: point(left, top),
            size: Size { width, height },
        };
        let mut rules: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| matches!(e, MenuEntry::Separator))
            .map(|(ix, _)| ix + 1 + head)
            .collect();
        if head > 0 {
            rules.insert(0, 2);
        }
        let room = self.dot_room();
        let mut in_section = false;
        let indents: Vec<bool> = self
            .entries
            .iter()
            .map(|e| {
                in_section |= matches!(e, MenuEntry::Section(_));
                in_section
            })
            .collect();
        let rows_el: Vec<AnyElement> = self
            .entries
            .iter()
            .enumerate()
            .map(|(ix, entry)| {
                let (label, shortcut, enabled, submenu, row_icon) = match entry {
                    MenuEntry::Separator => {
                        return div().h(px(cell.h)).flex_shrink_0().into_any_element();
                    }
                    // A dim row of its own, never selected.
                    MenuEntry::Hint(text) | MenuEntry::Header(text) | MenuEntry::Section(text) => {
                        return div()
                            .h(px(cell.h))
                            .w_full()
                            .flex_shrink_0()
                            .px(px(cell.w))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_color(theme.text_tertiary)
                            .child(text.clone())
                            .into_any_element();
                    }
                    MenuEntry::Item(i) => (
                        i.label.clone(),
                        i.shortcut.clone(),
                        i.enabled,
                        false,
                        i.icon.clone(),
                    ),
                    MenuEntry::Submenu { label, .. } => (label.clone(), None, true, true, None),
                };
                let selected = self.selected == Some(ix);
                let extra = match entry {
                    MenuEntry::Item(i) => i.extra.clone(),
                    _ => RowExtra::default(),
                };
                let more_open =
                    self.child_is_more && self.child.as_ref().is_some_and(|(o, _, _)| *o == ix);
                let entity = entity.clone();
                // The "⋮" in a cell at the row's end while the row is
                // selected; the dot as a glyph in the icon's cell.
                let more = extra.more.as_ref().filter(|_| enabled).map(|_| {
                    let entity = entity.clone();
                    div()
                        .id(ElementId::NamedInteger("menu-more".into(), ix as u64))
                        .flex_shrink_0()
                        .w(cell.cols(2))
                        .pl(px(cell.w))
                        .when(!selected, |d| d.invisible())
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            entity.update(cx, |this, cx| this.open_more(ix, cx));
                        })
                        .child("⋮")
                });
                let dot =
                    (extra.dot.is_some() || extra.icon_room || (submenu && room)).then(|| {
                        div()
                            .flex_shrink_0()
                            .w(cell.cols(2))
                            .when_some(extra.dot, |d, c| d.text_color(c).child("●"))
                    });
                let label_color = extra.color.filter(|_| enabled);
                let indent = if indents[ix] { 2. } else { 1. };
                div()
                    .id(ElementId::NamedInteger("menu-row".into(), ix as u64))
                    .h(px(cell.h))
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .pl(px(cell.w * indent))
                    .pr(px(cell.w))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_color(if enabled {
                        theme.list_text
                    } else {
                        theme.text_disabled
                    })
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .when(selected && focused, |d| {
                                d.bg(theme.list_bg_focused)
                                    .text_color(theme.list_text_focused)
                            })
                            .when(selected && !focused, |d| d.bg(theme.list_bg_selected))
                            .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                            .on_mouse_move({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        if this.selected != Some(ix) {
                                            this.selected = Some(ix);
                                            cx.notify();
                                        }
                                        if submenu {
                                            this.open_child(ix, cx);
                                        } else if !more_open {
                                            this.close_child(cx);
                                        }
                                    })
                                }
                            })
                            .on_click(move |_, window, cx| {
                                entity.update(cx, |this, cx| this.activate(ix, window, cx))
                            })
                    })
                    // An icon is a glyph in its cell, then a blank cell.
                    .children(row_icon.map(|i| {
                        div()
                            .flex_shrink_0()
                            .w(cell.cols(2))
                            .text_color(i.color)
                            .child(i.glyph)
                    }))
                    .children(dot)
                    .child(
                        div()
                            .id(ElementId::NamedInteger("menu-label".into(), ix as u64))
                            .flex_1()
                            .flex()
                            .overflow_hidden()
                            .child(
                                div()
                                    .when_some(label_color, |d, c| d.text_color(c))
                                    .child(label),
                            )
                            .children(extra.detail.clone().map(|d| {
                                div()
                                    .pl(px(cell.w))
                                    .text_color(theme.text_tertiary)
                                    .child(d)
                            }))
                            .when_some(extra.tooltip.clone().filter(|_| enabled), |d, t| {
                                d.tooltip(crate::tooltip::Tooltip::in_menu(t))
                            }),
                    )
                    .children(more)
                    .children(shortcut.map(|s| {
                        div()
                            .flex_shrink_0()
                            .pl(cell.cols(2))
                            .text_color(if enabled {
                                theme.text_tertiary
                            } else {
                                theme.text_disabled
                            })
                            .child(s)
                    }))
                    .when(submenu, |d| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .pl(cell.cols(2))
                                .text_color(theme.text_secondary)
                                .child("▸"),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        let field = self.filter.as_ref().map(|filter| {
            div()
                .h(px(cell.h))
                .w_full()
                .flex_shrink_0()
                .child(filter.input.clone())
        });
        let rule_row = field.as_ref().map(|_| div().h(px(cell.h)).flex_shrink_0());
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .children(field)
            .children(rule_row)
            .children(rows_el)
            .into_any_element();
        let close = entity.clone();
        let child = self.child.as_ref().map(|(_, c, _)| c.clone());
        let frame = skin::boxed(
            cell,
            cols,
            rows,
            Vec::new(),
            rules,
            body,
            theme.popup_bg,
            if focused {
                theme.border_focused
            } else {
                theme.border
            },
            &theme,
            m,
        )
        .id("context-menu")
        .key_context("Popup")
        .track_focus(&self.focus_handle)
        .on_action(cx.listener(Self::up))
        .on_action(cx.listener(Self::down))
        .on_action(cx.listener(Self::confirm))
        .on_action(cx.listener(Self::cancel))
        .on_action(cx.listener(Self::left))
        .on_action(cx.listener(Self::right))
        .on_mouse_down_out(move |event, window, cx| {
            close.update(cx, |this, cx| {
                if !this.contains(event.position, cx) {
                    this.dismiss(window, cx);
                }
            });
        })
        .occlude()
        .absolute()
        .left(left)
        .top(top)
        .text_color(theme.popup_text);
        // The box in window coordinates, and an open submenu beside it.
        deferred(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_0()
                .child(frame)
                .children(child),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(entries: &[MenuEntry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| match e {
                MenuEntry::Item(i) => i.label.to_string(),
                MenuEntry::Section(t) | MenuEntry::Header(t) => format!("[{t}]"),
                MenuEntry::Separator => "-".to_string(),
                MenuEntry::Hint(t) => format!("({t})"),
                MenuEntry::Submenu { label, .. } => format!("{label} >"),
            })
            .collect()
    }

    #[test]
    fn a_filter_keeps_matching_rows_and_their_sections() {
        let row = |label: &str| MenuEntry::custom(label.to_string(), |_, _| {});
        let all = vec![
            row("all users"),
            row("me"),
            MenuEntry::Separator,
            MenuEntry::Section("Recent".into()),
            row("hunks (git root)"),
            row("src/main.rs"),
            MenuEntry::Section("Other".into()),
            row("README.md"),
        ];
        assert_eq!(labels(&filter_entries(&all, "")).len(), all.len());
        assert_eq!(
            labels(&filter_entries(&all, "MAIN")),
            ["[Recent]", "src/main.rs"]
        );
        assert_eq!(
            labels(&filter_entries(&all, "r")),
            [
                "all users",
                "[Recent]",
                "hunks (git root)",
                "src/main.rs",
                "[Other]",
                "README.md"
            ]
        );
        assert!(filter_entries(&all, "zzz").is_empty());
        // A section never takes the selection.
        assert!(!MenuEntry::Section("Recent".into()).selectable());
    }

    #[test]
    fn a_hint_closes_a_menu_unselected() {
        // The run icon's menu: two rows with icons, then the hint, which
        // keyboard and pointer pass over.
        let row = |label: &str| {
            let mut entry = MenuEntry::custom(label.to_string(), |_, _| {});
            if let MenuEntry::Item(item) = &mut entry {
                item.icon = Some(MenuIcon {
                    path: "weep/run-gutter".into(),
                    color: gpui::black(),
                    glyph: "▶",
                });
            }
            entry
        };
        let entries = [
            row("Run 'debug fixture'"),
            row("Debug 'debug fixture'"),
            MenuEntry::Hint("⇧Click on icon to Run, ⌥Click to Debug".into()),
        ];
        let selectable: Vec<bool> = entries.iter().map(MenuEntry::selectable).collect();
        assert_eq!(selectable, [true, true, false]);
        let copy = entries[2].clone_entry();
        assert!(matches!(copy, MenuEntry::Hint(t) if t.starts_with("⇧Click")));
        let copy = entries[0].clone_entry();
        assert!(
            matches!(copy, MenuEntry::Item(i) if i.icon.as_ref().is_some_and(|i| i.glyph == "▶"))
        );
    }

    #[test]
    fn a_branch_row_keeps_its_extras_and_a_submenu_its_search() {
        // The branch menu's rows: detail, room, "⋮" rows and tooltip survive
        // the copies a filter and a child menu make.
        let mut row = MenuEntry::custom("feature", |_, _| {});
        if let Some(extra) = row.extra_mut() {
            extra.detail = Some("↑0 ↓0".into());
            extra.icon_room = true;
            extra.tooltip = Some("Checkout 'feature'".into());
            extra.more = Some(Rc::new(vec![
                MenuEntry::custom("Push", |_, _| {}),
                MenuEntry::Separator,
                MenuEntry::custom("Delete", |_, _| {}),
            ]));
        }
        let copy = row.clone_entry();
        let MenuEntry::Item(item) = &copy else {
            panic!("a row");
        };
        assert_eq!(item.extra.detail.as_deref(), Some("↑0 ↓0"));
        assert!(item.extra.icon_room && item.extra.dot.is_none());
        assert_eq!(item.extra.tooltip.as_deref(), Some("Checkout 'feature'"));
        assert_eq!(
            labels(item.extra.more.as_ref().unwrap()),
            ["Push", "-", "Delete"]
        );
        let remote = MenuEntry::filtered_submenu("Remote Branches", "Search", vec![row]);
        assert!(matches!(
            remote.clone_entry(),
            MenuEntry::Submenu { filter: Some(f), .. } if f == "Search"
        ));
        // The search row filters by the label, not the detail.
        let all = vec![copy, MenuEntry::custom("origin/main", |_, _| {})];
        assert_eq!(labels(&filter_entries(&all, "fea")), ["feature"]);
        assert!(filter_entries(&all, "↑0").is_empty());
    }
}

/// macOS: the rows of an in-window menu as the menu bar's items (a bar menu
/// per submenu of the main menu). A greyed row stays greyed; a row for an
/// action nothing in the focus path handles greys itself through the system.
/// Hints, headers and sections have no place in the bar.
pub fn native_items(entries: &[MenuEntry]) -> Vec<gpui::MenuItem> {
    let mut items: Vec<gpui::MenuItem> = Vec::new();
    for entry in entries {
        match entry {
            MenuEntry::Item(row) => items.push(gpui::MenuItem::Action {
                name: row.label.clone(),
                action: row.action.boxed_clone(),
                os_action: None,
                checked: false,
                disabled: !row.enabled,
            }),
            MenuEntry::Separator => {
                if !matches!(items.last(), None | Some(gpui::MenuItem::Separator)) {
                    items.push(gpui::MenuItem::Separator);
                }
            }
            MenuEntry::Submenu { label, entries, .. } => items.push(gpui::MenuItem::submenu(
                gpui::Menu::new(label.clone()).items(native_items(entries)),
            )),
            MenuEntry::Hint(_) | MenuEntry::Header(_) | MenuEntry::Section(_) => {}
        }
    }
    if matches!(items.last(), Some(gpui::MenuItem::Separator)) {
        items.pop();
    }
    items
}
