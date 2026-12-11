//! The Settings tool (`open-settings`): Fleet's settings pages as a tab in
//! the editor island. A 720 px column centred in the island holds the
//! search field, the scope row (Global, the workspace, Plugins), a section
//! tree on the left and the cards of controls on the right, which scroll
//! under the fixed tree. Every control writes its key to WEEP's
//! `settings.json` at once (`settings::set_value`), as Fleet's do. Measured
//! in batch 8 (`docs/fleet-probe.md`, seventh pass; `theme.rs::metrics`
//! `SETTINGS_*`). The schema of pages, keys and defaults is
//! `settings_schema.rs`.

use crate::actions::{EditKeymapFile, EditSettingsFile, PopupPageDown, PopupPageUp};
use crate::assets::icon;
use crate::input::{InputEvent, TextInput};
use crate::scrollbar::scrollbar;
use crate::search_tool::frame;
use crate::settings::{self, AppSettings};
use crate::settings_schema::{option_label, values_equal, Group, Item, Kind, Section, SECTIONS};
use crate::skin::{self, Cell, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    deferred, div, point, prelude::*, px, App, Bounds, BoxShadow, Context, DispatchPhase,
    ElementId, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, HighlightStyle, Hitbox,
    HitboxBehavior, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent,
    ScrollHandle, SharedString, StyledText, Window,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use weep_settings::reset;

/// A row of the section tree: a section, or one of its titled groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TreeRow {
    Section(usize),
    Group(usize, usize),
}

impl TreeRow {
    fn section(self) -> usize {
        match self {
            TreeRow::Section(s) | TreeRow::Group(s, _) => s,
        }
    }
}

/// What a page scrolled to `row`'s part does to the list, the page having
/// been in section `was`: the row to select, and whether its section's
/// groups are shown first. A collapsed section opens when the page comes
/// into it; collapsed while the page is in it, it stays so and is the row.
fn entered(row: TreeRow, was: Option<usize>, collapsed: bool) -> (TreeRow, bool) {
    let section = row.section();
    let open = collapsed && was != Some(section);
    if collapsed && !open {
        (TreeRow::Section(section), false)
    } else {
        (row, open)
    }
}

/// Whether the search `query` finds a row labelled `label` in a group
/// titled `title`: in either, ignoring case, so "reformat" shows the whole
/// "On reformat" group (WEEP's reading; Fleet's search was not probed on
/// a group's title).
fn found(query: &str, label: &str, title: Option<&str>) -> bool {
    let query = query.to_lowercase();
    query.is_empty()
        || label.to_lowercase().contains(&query)
        || title.is_some_and(|t| t.to_lowercase().contains(&query))
}

/// The page list's row for a page scrolled to `at`: the last of `starts`
/// (each listed row with where its part of the page begins, in the page's
/// order) at or above it, the first while the page is above them all.
fn row_at(starts: &[(TreeRow, f32)], at: f32) -> Option<TreeRow> {
    starts
        .iter()
        .take_while(|(_, start)| *start <= at)
        .last()
        .or(starts.first())
        .map(|(row, _)| *row)
}

/// Where on the page `row_at` reads, for a page scrolled to `y` of `max` in
/// a view `view` long: the view's top, moving down through the view over
/// the last view's length of the scroll, so the rows of the page's end,
/// which never reach the top, are selected in turn and the last at the end.
fn probe(y: f32, max: f32, view: f32) -> f32 {
    let span = view.min(max);
    if span <= 0. {
        return y;
    }
    y + view * ((y - (max - span)) / span).clamp(0., 1.)
}

/// Whether the page list shows in a pane `pane` wide: while the column,
/// the pane less `inset` at each side, has its whole width `column`; a pane
/// not laid out yet (0) counts as wide.
fn list_fits(pane: f32, inset: f32, column: f32) -> bool {
    pane <= 0. || pane - 2. * inset >= column - 0.5
}

/// M10: which settings the page shows and writes: the user's (WEEP's file
/// over Fleet's) or the workspace's own `.fleet/settings.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Global,
    Workspace,
}

/// M10: what the page asks of its workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsViewEvent {
    /// "Edit in settings.json" in the workspace scope: the workspace's file,
    /// with the key in it (none: the link under the page list).
    EditWorkspaceFile(Option<&'static str>),
}

/// M10: a toolchain kind present in the workspace, and the name of the
/// toolchain in use ("Rust 1.95.0").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolchainRow {
    pub kind: &'static str,
    pub label: SharedString,
}

/// The workspace's toolchain rows, asked for at each frame.
pub type ToolchainRows = Rc<dyn Fn(&App) -> Vec<ToolchainRow>>;

/// The web pack's step 2: whether the "On reformat" rows show, asked at each frame.
pub type FormattingPresent = Rc<dyn Fn(&App) -> bool>;

/// The registry lookups' keys whose rows show (the build tools present),
/// asked at each frame.
pub type LookupsPresent = Rc<dyn Fn(&App) -> Vec<&'static str>>;

pub struct SettingsView {
    search: Entity<TextInput>,
    /// M10: the workspace's folder, and the scope shown.
    root: PathBuf,
    scope: Scope,
    toolchains: Option<ToolchainRows>,
    /// The kinds of `toolchains` as last asked (`matches` reads them).
    present_kinds: Vec<&'static str>,
    /// The web pack's step 2: whether the workspace holds a file a
    /// formatter row runs on, asked at each frame, and the last answer:
    /// the "On reformat" rows show only then.
    formatting: Option<FormattingPresent>,
    formatting_present: bool,
    /// The registry lookups' rows that show, asked at each frame, and the
    /// last answer; without it none does.
    lookups: Option<LookupsPresent>,
    lookups_present: Vec<&'static str>,
    query: String,
    root_name: SharedString,
    selected: TreeRow,
    /// The sections of the scope shown whose groups the page list hides
    /// (the chevron's click; the page itself keeps them).
    collapsed: HashSet<usize>,
    /// Whether the page list shows: only while the pane has room for the
    /// whole column, so the list never narrows the page (WEEP's own; Fleet
    /// keeps the list in a narrow pane). Set at each frame.
    list_shown: bool,
    /// The pane's width as last laid out (the Fleet skin), 0 before.
    pane_width: Rc<std::cell::Cell<f32>>,
    /// The text fields, one per key, made when first shown.
    fields: HashMap<&'static str, Entity<TextInput>>,
    field_kinds: HashMap<&'static str, Kind>,
    /// The field that had the focus in the last frame, and its text when
    /// the focus came: a field left with another text is set, as Enter
    /// sets it (`follow_field_focus`).
    focused_field: Option<(&'static str, String)>,
    /// The key of the open dropdown; its list hangs under the control.
    dropdown: Option<&'static str>,
    content_scroll: ScrollHandle,
    tree_scroll: ScrollHandle,
    /// The page's scroll the selected row was last taken from, or set by:
    /// the selection follows the page once it is elsewhere (WEEP's own;
    /// Fleet's list was not seen to follow), in pixels and in tui rows.
    scroll_seen: f32,
    tui_seen: usize,
    /// The section the page was last in: scrolled into another, that one's
    /// groups show in the list again (`entered`).
    page_section: Option<usize>,
    focus_handle: FocusHandle,
    /// The page list as a stop (`list.rs` walks it), each check box's and
    /// drop-down's own, and the page's stops in the order the last frame
    /// drew them (`focus_cycle.rs`).
    tree_focus: FocusHandle,
    control_focus: HashMap<&'static str, FocusHandle>,
    page_stops: Vec<FocusHandle>,
    focused_control: Option<&'static str>,
    /// "Reset to default": the key of the modified row under the pointer
    /// and of the reset button under it (the button sits outside the row,
    /// so each keeps its own), each button's stop, and the one focused.
    reset_row: Option<&'static str>,
    reset_hover: Option<&'static str>,
    reset_focus: HashMap<&'static str, FocusHandle>,
    focused_reset: Option<&'static str>,
    /// The text field with the focus, for the reset button's showing.
    focused_field_now: Option<&'static str>,
    /// The tui skin's grid as last laid out, columns by rows of cells.
    tui_grid: Rc<std::cell::Cell<(usize, usize)>>,
    /// The lists' scroll bars on the island's frame (the tui skin).
    tui_bars: crate::skin::FrameBars,
    /// The tui skin's page and page list, scrolled by whole rows (rule 6).
    tui_scroll: skin::RowScroll,
    tui_tree_scroll: skin::RowScroll,
    /// Rows of the page and of the list, and the rows each shows, as last
    /// laid out (indexed by `TuiBar`).
    tui_extent: [(usize, usize); 2],
    /// The scroll bar being dragged.
    tui_drag: Option<TuiBar>,
}

/// The tui skin's two scroll bars: the page's, on the frame's right edge,
/// and the page list's, on the rule beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TuiBar {
    Page = 0,
    List = 1,
}

impl EventEmitter<SettingsViewEvent> for SettingsView {}

impl Focusable for SettingsView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.read(cx).focus_handle(cx)
    }
}

/// The stop after `at` among `stops` in Tab's order, around the end: where
/// the focus goes from a reset button that goes with its reset. `None`
/// when `at` is not a stop or is the only one.
fn after_stop<'a, T: PartialEq>(stops: &'a [T], at: &T) -> Option<&'a T> {
    let ix = stops.iter().position(|s| s == at)?;
    let next = crate::focus_cycle::next(Some(ix), stops.len(), true)?;
    (next != ix).then(|| &stops[next])
}

/// Fleet's default of a row, as JSON (`null`: unknown).
fn default_of(item: &Item) -> Value {
    serde_json::from_str(item.default).unwrap_or(Value::Null)
}

/// The current value of a key: the settings' merged value, else the schema's default.
fn current(item: &Item, cx: &App) -> Value {
    cx.global::<AppSettings>()
        .settings
        .get(item.key)
        .cloned()
        .unwrap_or_else(|| serde_json::from_str(item.default).unwrap_or(Value::Null))
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

impl SettingsView {
    pub fn new(
        root_name: impl Into<SharedString>,
        root: PathBuf,
        toolchains: Option<ToolchainRows>,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            let mut input = TextInput::new("Search", cx);
            input.pass_tab = true;
            input
        });
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Changed = event {
                this.query = this.search.read(cx).text().to_string();
                cx.notify();
            }
        })
        .detach();
        SettingsView {
            search,
            root,
            scope: Scope::Global,
            toolchains,
            present_kinds: Vec::new(),
            formatting: None,
            formatting_present: false,
            lookups: None,
            lookups_present: Vec::new(),
            query: String::new(),
            root_name: root_name.into(),
            selected: TreeRow::Section(0),
            collapsed: HashSet::new(),
            list_shown: true,
            pane_width: Rc::new(std::cell::Cell::new(0.)),
            fields: HashMap::new(),
            field_kinds: HashMap::new(),
            focused_field: None,
            dropdown: None,
            content_scroll: ScrollHandle::new(),
            tree_scroll: ScrollHandle::new(),
            scroll_seen: 0.,
            tui_seen: 0,
            page_section: Some(0),
            focus_handle: cx.focus_handle(),
            tree_focus: cx.focus_handle(),
            control_focus: HashMap::new(),
            page_stops: Vec::new(),
            focused_control: None,
            reset_row: None,
            reset_hover: None,
            reset_focus: HashMap::new(),
            focused_reset: None,
            focused_field_now: None,
            tui_grid: Rc::new(std::cell::Cell::new((0, 0))),
            tui_bars: Default::default(),
            tui_scroll: skin::RowScroll::default(),
            tui_tree_scroll: skin::RowScroll::default(),
            tui_extent: [(0, 0); 2],
            tui_drag: None,
        }
    }

    /// M10: the scope's pages.
    fn sections(&self) -> &'static [Section] {
        match self.scope {
            Scope::Global => SECTIONS,
            Scope::Workspace => crate::settings_schema::workspace_sections(),
        }
    }

    /// M10: shows `scope`'s pages from their top.
    pub fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if self.scope == scope {
            return;
        }
        self.scope = scope;
        // The fields hold the other scope's values.
        self.fields.clear();
        self.dropdown = None;
        self.reset_row = None;
        self.reset_hover = None;
        self.selected = TreeRow::Section(0);
        self.collapsed.clear();
        self.content_scroll.set_offset(point(px(0.), px(0.)));
        self.scroll_seen = 0.;
        self.tui_seen = 0;
        self.page_section = Some(0);
        self.tui_scroll.reset();
        self.tui_tree_scroll.reset();
        cx.notify();
    }

    /// The web pack's step 2: what says whether the "On reformat" rows
    /// show (rule 4 of admission); without it they never do.
    pub fn with_formatting(mut self, present: FormattingPresent) -> Self {
        self.formatting = Some(present);
        self
    }

    /// What says which registry lookups' rows show (rule 4 of admission);
    /// without it none does.
    pub fn with_lookups(mut self, present: LookupsPresent) -> Self {
        self.lookups = Some(present);
        self
    }

    fn toolchain_rows(&self, cx: &App) -> Vec<ToolchainRow> {
        self.toolchains.as_ref().map(|f| f(cx)).unwrap_or_default()
    }

    /// A key's value in the scope shown: the workspace's own, else what
    /// applies there (the user's, else the default).
    fn value_of(&self, item: &Item, cx: &App) -> Value {
        match self.scope {
            Scope::Global => current(item, cx),
            Scope::Workspace => settings::workspace_value(cx, &self.root, item.key)
                .cloned()
                .unwrap_or_else(|| current(item, cx)),
        }
    }

    fn reset_scope(&self) -> reset::Scope {
        match self.scope {
            Scope::Global => reset::Scope::Global,
            Scope::Workspace => reset::Scope::Workspace,
        }
    }

    /// The modified mark and the reset button: the scope's value differs
    /// from Fleet's default (the user's settings, or the workspace's own
    /// file; Linux probe 2026-12-09, "Reset to default"); in the global
    /// scope, a key WEEP has no default to write for by WEEP's own file
    /// alone (`reset::marked_value`).
    fn modified(&self, item: &Item, cx: &App) -> bool {
        if matches!(item.kind, Kind::Toolchain(_)) {
            return false;
        }
        reset::marked(
            self.reset_scope(),
            &cx.global::<AppSettings>().settings,
            settings::workspace_keys(cx, &self.root),
            item.key,
            &default_of(item),
        )
    }

    /// "Reset to default": Fleet's default written into the scope's file,
    /// or the key taken out where WEEP has no default to write
    /// (`reset::apply_global`, `reset::apply_workspace`); a field shows
    /// the value now in force.
    fn reset(&mut self, item: &'static Item, cx: &mut Context<Self>) {
        let key = item.key;
        let default = default_of(item);
        match self.scope {
            Scope::Global => settings::reset_value(key, &default, cx),
            Scope::Workspace => settings::reset_workspace_value(&self.root, key, &default, cx),
        }
        cx.notify();
        if self.dropdown == Some(key) {
            self.dropdown = None;
        }
        // The button goes with the mark and hears no leave.
        self.reset_row = None;
        self.reset_hover = None;
        if let Some(input) = self.fields.get(key).cloned() {
            let text = value_text(&self.value_of(item, cx));
            input.update(cx, |i, cx| i.set_text_at_end(&text, cx));
            if let Some((k, was)) = &mut self.focused_field {
                if *k == key {
                    *was = text;
                }
            }
        }
    }

    /// Enter or Space on the reset button: the reset, then the stop after
    /// the button takes the focus, as the button is gone with the mark: the
    /// row's control, or on a row with none (a link's) the next row's stop.
    fn reset_by_key(&mut self, item: &'static Item, window: &mut Window, cx: &mut Context<Self>) {
        let after = self.stop_after_reset(item.key, cx);
        self.reset(item, cx);
        if let Some(handle) = after {
            window.focus(&handle, cx);
        }
    }

    /// The stop after `key`'s reset button in Tab's order, around the end
    /// (`after_stop`).
    fn stop_after_reset(
        &mut self,
        key: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<FocusHandle> {
        let button = self.reset_focus.get(key)?.clone();
        let tui = if Skin::current(cx) == Skin::Tui {
            self.tui_stops(cx)
        } else {
            Vec::new()
        };
        let stops = self.focus_stops(&tui, cx);
        after_stop(&stops, &button).cloned()
    }

    /// The reset button's tooltip: "Reset to default: " and the default as
    /// the row shows it (a drop-down's option, else its JSON); WEEP's own
    /// words where a global reset brings Fleet's file's value back
    /// (`reset::tooltip_in`).
    fn reset_tooltip(&self, item: &Item, cx: &App) -> String {
        let default = default_of(item);
        let named = match item.kind {
            Kind::Dropdown(options) => Some(option_label(options, &default)),
            _ if default.is_null() || reset::PLATFORM_DEFAULTS.contains(&item.key) => None,
            _ => Some(reset::value_text(&default)),
        };
        reset::tooltip_in(
            self.reset_scope(),
            &cx.global::<AppSettings>().settings,
            item.key,
            &default,
            named.as_deref(),
        )
    }

    /// Whether a modified row's reset button shows: under the pointer (the
    /// row's label and control, or the button), as Fleet's; and, WEEP's
    /// own, while the button or the row's control has the focus.
    fn reset_shown(&self, key: &'static str) -> bool {
        [
            self.reset_row,
            self.reset_hover,
            self.focused_reset,
            self.focused_control,
            self.focused_field_now,
        ]
        .contains(&Some(key))
    }

    /// Follows the pointer into and out of a modified row (`button`
    /// false) or its reset button.
    fn hover_reset(
        &self,
        key: &'static str,
        button: bool,
        cx: &Context<Self>,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let entity = cx.entity();
        move |hovered, _, cx| {
            entity.update(cx, |this, cx| {
                let slot = if button {
                    &mut this.reset_hover
                } else {
                    &mut this.reset_row
                };
                if *hovered {
                    *slot = Some(key);
                } else if *slot == Some(key) {
                    *slot = None;
                }
                cx.notify();
            })
        }
    }

    /// Fleet's "Reset to default" (Linux probe 2026-12-09): a 16 px ghost
    /// button left of a modified row's card edge, its icon only while it
    /// shows (`reset_shown`). A Tab stop just before the row's control
    /// (WEEP's own: Fleet's button takes no focus); made before the
    /// control's stop.
    fn reset_button(
        &mut self,
        item: &'static Item,
        modified: bool,
        theme: &Theme,
        m: &Metrics,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if !modified {
            return None;
        }
        let key = item.key;
        let handle = self
            .reset_focus
            .entry(key)
            .or_insert_with(|| cx.focus_handle())
            .clone();
        self.page_stops.push(handle.clone());
        let focused = self.focused_reset == Some(key);
        let (click, press) = (cx.entity(), cx.entity());
        let button = div()
            .id(ElementId::Name(format!("settings-reset-{key}").into()))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(m.settings_reset_radius))
            .cursor_pointer()
            // `ghostButton.off.background.hovered` (#FFFFFF16 measured).
            .hover(|s| s.bg(theme.ghost_hovered))
            .active(|s| s.bg(theme.ghost_pressed))
            .on_hover(self.hover_reset(key, true, cx))
            .on_click(move |_, _, cx| click.update(cx, |this, cx| this.reset(item, cx)))
            .tooltip(crate::tooltip::Tooltip::text(self.reset_tooltip(item, cx)))
            .when(self.reset_shown(key), |d| {
                d.child(icon("weep/reset", m.icon_size, theme.icon_primary))
            });
        let button = crate::focus_cycle::stop(button, &handle, move |window, cx| {
            press.update(cx, |this, cx| this.reset_by_key(item, window, cx))
        });
        // Placed by a wrapper: the ring makes the button itself relative.
        Some(
            div()
                .absolute()
                .left(px(-(m.settings_reset_gap + m.settings_reset_box)))
                .top(px((m.settings_row - m.settings_reset_box) / 2.))
                .size(px(m.settings_reset_box))
                .child(crate::focus_cycle::ring(
                    button,
                    focused,
                    m.settings_reset_radius,
                    theme,
                    m,
                ))
                .into_any_element(),
        )
    }

    /// "Edit in settings.json": WEEP's file (Global), else the workspace's.
    fn edit_link(
        &self,
        key: Option<&'static str>,
        cx: &Context<Self>,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        let scope = self.scope;
        let entity = cx.entity();
        move |_, window, cx| match scope {
            Scope::Global => window.dispatch_action(Box::new(EditSettingsFile), cx),
            Scope::Workspace => entity.update(cx, |_, cx| {
                cx.emit(SettingsViewEvent::EditWorkspaceFile(key))
            }),
        }
    }

    /// Whether `item` of `group` shows: present, and the query found in
    /// its label or in its group's title (a group found by its title shows
    /// all its rows).
    fn matches(&self, group: &Group, item: &Item) -> bool {
        if let Kind::Toolchain(kind) = item.kind {
            // A kind's row only while a file of it is in the workspace.
            if !self.present_kinds.contains(&kind) {
                return false;
            }
        }
        if !self.formatting_present && crate::settings_schema::formatting_key(item.key) {
            return false;
        }
        if crate::pack::is_lookups_key(item.key) && !self.lookups_present.contains(&item.key) {
            return false;
        }
        found(&self.query, item.label, group.title)
    }

    fn group_count(&self, section: usize, group: usize) -> usize {
        let group = &self.sections()[section].groups[group];
        group
            .items
            .iter()
            .filter(|i| self.matches(group, i))
            .count()
    }

    fn section_count(&self, section: usize) -> usize {
        (0..self.sections()[section].groups.len())
            .map(|g| self.group_count(section, g))
            .sum()
    }

    fn total_count(&self) -> usize {
        (0..self.sections().len())
            .map(|s| self.section_count(s))
            .sum()
    }

    /// The height of one item row in a card.
    fn item_height(item: &Item, m: &Metrics) -> f32 {
        m.settings_row
            + item
                .description
                .map(|_| 2. * m.settings_description_line)
                .unwrap_or(0.)
    }

    /// Where a section (or a group inside it) starts in the content column.
    fn offset_of(&self, row: TreeRow, m: &Metrics) -> f32 {
        let mut y = 0.;
        for (s, section) in self.sections().iter().enumerate() {
            if self.section_count(s) == 0 {
                continue;
            }
            if row == TreeRow::Section(s) {
                return y;
            }
            y += m.settings_title_top + m.settings_title_line + m.settings_title_gap;
            y += m.settings_card_pad;
            let mut first = true;
            for (g, group) in section.groups.iter().enumerate() {
                if self.group_count(s, g) == 0 {
                    continue;
                }
                if row == TreeRow::Group(s, g) {
                    let lead = if first {
                        m.settings_card_pad + m.settings_title_gap
                    } else {
                        m.settings_group_spacer
                    };
                    return (y - lead).max(0.);
                }
                if group.title.is_some() {
                    if first {
                        first = false;
                    } else {
                        y += m.settings_group_spacer;
                    }
                    y += m.settings_group_top + m.settings_group_title_line + m.settings_group_gap;
                }
                for item in group.items.iter().filter(|i| self.matches(group, i)) {
                    y += Self::item_height(item, m);
                }
            }
            y += m.settings_card_pad + m.settings_card_gap;
        }
        y
    }

    /// Scrolls to the group titled `title` (`terminal/select-default-profile`
    /// lands on Tools > Terminal).
    pub fn show_group(&mut self, title: &str, cx: &mut Context<Self>) {
        for (s, section) in self.sections().iter().enumerate() {
            for (g, group) in section.groups.iter().enumerate() {
                if group.title == Some(title) {
                    self.collapsed.remove(&s);
                    self.select(TreeRow::Group(s, g), cx);
                    return;
                }
            }
        }
    }

    /// The chevron's click: hides or shows a section's groups in the page
    /// list. As in Fleet it neither selects the section nor scrolls the page.
    fn toggle_section(&mut self, section: usize, cx: &mut Context<Self>) {
        if !self.collapsed.remove(&section) {
            self.collapsed.insert(section);
        }
        cx.notify();
    }

    fn select(&mut self, row: TreeRow, cx: &mut Context<Self>) {
        self.selected = row;
        // A collapsed section clicked stays so until the page is scrolled:
        // the first scroll from here counts as coming into it.
        self.page_section = None;
        let m = *cx.global::<Metrics>();
        if Skin::current(cx) == Skin::Tui {
            // The page's top row becomes the section's title or the group's
            // heading (`render_tui_content` keeps it inside the page).
            let cell = Cell::current(cx);
            let width = self.tui_content_cols(cell);
            let lines = self.tui_lines(width);
            let top = lines
                .iter()
                .position(|l| match (l, row) {
                    (TuiLine::Section(a), TreeRow::Section(b)) => *a == b,
                    (TuiLine::Group(a, b, _), TreeRow::Group(c, d)) => (*a, *b) == (c, d),
                    _ => false,
                })
                .unwrap_or(0);
            // Where the page will stand, so the row clicked stays the
            // selected one until the page is scrolled (`tui_follow`).
            let top = top.min(lines.len().saturating_sub(self.tui_visible()));
            self.tui_scroll.top = top;
            self.tui_seen = top;
            cx.notify();
            return;
        }
        let mut y = self.offset_of(row, &m);
        // The same in pixels, once the page has been laid out.
        let max = f32::from(self.content_scroll.max_offset().y);
        if max > 0. {
            y = y.min(max);
        }
        self.content_scroll.set_offset(point(px(0.), px(-y)));
        self.scroll_seen = y;
        cx.notify();
    }

    /// The rows the page list shows, in its order: each section with a
    /// match and, unless it is collapsed, its titled groups with one.
    fn tree_rows(&self) -> Vec<TreeRow> {
        self.rows(true)
    }

    /// The same with `folded` false: the collapsed sections' groups too.
    fn rows(&self, folded: bool) -> Vec<TreeRow> {
        let mut rows = Vec::new();
        for (s, section) in self.sections().iter().enumerate() {
            if self.section_count(s) == 0 {
                continue;
            }
            rows.push(TreeRow::Section(s));
            if folded && self.collapsed.contains(&s) {
                continue;
            }
            for (g, group) in section.groups.iter().enumerate() {
                if group.title.is_some() && self.group_count(s, g) > 0 {
                    rows.push(TreeRow::Group(s, g));
                }
            }
        }
        rows
    }

    /// The page has scrolled to `row`'s part: the row to select, its
    /// section's groups shown again when the page came into it (`entered`).
    fn enter(&mut self, row: TreeRow) -> TreeRow {
        let section = row.section();
        let (row, open) = entered(row, self.page_section, self.collapsed.contains(&section));
        self.page_section = Some(section);
        if open {
            self.collapsed.remove(&section);
        }
        row
    }

    /// Called each frame: once the page has been scrolled, selects the
    /// listed row whose part of the page is at its top, and brings that row
    /// into the list's view.
    fn follow_scroll(&mut self, m: &Metrics) {
        let y = -f32::from(self.content_scroll.offset().y);
        if (y - self.scroll_seen).abs() < 0.5 {
            return;
        }
        self.scroll_seen = y;
        let starts: Vec<(TreeRow, f32)> = self
            .rows(false)
            .into_iter()
            .map(|row| (row, self.offset_of(row, m)))
            .collect();
        // A part counts from where its title has come to the page's top
        // edge, the margin over it gone by.
        let lead = m.settings_title_top + m.settings_title_line;
        let at = probe(
            y,
            f32::from(self.content_scroll.max_offset().y),
            f32::from(self.content_scroll.bounds().size.height),
        );
        let Some(row) = row_at(&starts, at + lead) else {
            return;
        };
        let row = self.enter(row);
        if row != self.selected {
            self.selected = row;
            if let Some(ix) = self.tree_rows().iter().position(|r| *r == row) {
                self.tree_scroll.scroll_to_item(ix);
            }
        }
    }

    fn set(&mut self, key: &str, value: Value, cx: &mut Context<Self>) {
        match self.scope {
            Scope::Global => settings::set_value(key, value, cx),
            // M10: into the workspace's `.fleet/settings.json`.
            Scope::Workspace => settings::set_workspace_value(&self.root, key, Some(value), cx),
        }
        cx.notify();
    }

    fn field(&mut self, item: &Item, cx: &mut Context<Self>) -> Entity<TextInput> {
        if let Some(f) = self.fields.get(item.key) {
            return f.clone();
        }
        let text = value_text(&self.value_of(item, cx));
        let key = item.key;
        let kind = item.kind;
        let input = cx.new(|cx| {
            let mut i = TextInput::new("", cx);
            i.set_text_at_end(&text, cx);
            i.pass_tab = true;
            i
        });
        cx.subscribe(&input, move |this, _, event: &InputEvent, cx| {
            if let InputEvent::Submit { .. } = event {
                this.commit_field(key, cx);
            }
        })
        .detach();
        self.fields.insert(item.key, input.clone());
        self.field_kinds.insert(item.key, kind);
        input
    }

    /// A field's text into its key: a number field's only when it is one.
    fn commit_field(&mut self, key: &'static str, cx: &mut Context<Self>) {
        let (Some(input), Some(kind)) = (self.fields.get(key), self.field_kinds.get(key)) else {
            return;
        };
        let text = input.read(cx).text().trim().to_string();
        let value = match kind {
            Kind::Number => match text.parse::<f64>() {
                Ok(n) => serde_json::Number::from_f64(n)
                    .map(Value::Number)
                    .unwrap_or(Value::Null),
                Err(_) => return,
            },
            _ => Value::String(text),
        };
        if let Some((k, was)) = &mut self.focused_field {
            if *k == key {
                *was = input.read(cx).text().to_string();
            }
        }
        self.set(key, value, cx);
    }

    /// Called each frame: a field the focus has left since the last one is
    /// set if its text changed, so a value typed and left without Enter is
    /// not lost (estimate: when Fleet's fields apply was not measured).
    fn follow_field_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self
            .fields
            .iter()
            .find(|(_, f)| f.read(cx).is_focused(window))
            .map(|(k, f)| (*k, f.read(cx).text().to_string()));
        let before = self.focused_field.as_ref().map(|(k, _)| *k);
        if before == now.as_ref().map(|(k, _)| *k) {
            return;
        }
        let left = std::mem::replace(&mut self.focused_field, now);
        if let Some((key, was)) = left {
            let changed = self
                .fields
                .get(key)
                .is_some_and(|f| f.read(cx).text() != was);
            if changed {
                let entity = cx.entity();
                window.defer(cx, move |_, cx| {
                    entity.update(cx, |this, cx| this.commit_field(key, cx));
                });
            }
        }
    }

    // ---- rendering --------------------------------------------------------------------

    fn render_tree(&self, theme: &Theme, m: &Metrics, cx: &Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        for (s, section) in self.sections().iter().enumerate() {
            let count = self.section_count(s);
            if count == 0 {
                continue;
            }
            // M10: a titled group hidden (a toolchain kind not present)
            // leaves no chevron.
            let titled = (0..section.groups.len())
                .any(|g| section.groups[g].title.is_some() && self.group_count(s, g) > 0);
            let open = !self.collapsed.contains(&s);
            // A section's own count only while its groups do not show theirs.
            let groups_shown = titled && open;
            let searching = !self.query.is_empty();
            rows.push(self.tree_row(
                TreeRow::Section(s),
                section.title,
                titled.then_some(open),
                0,
                (searching && !groups_shown).then_some(count),
                theme,
                m,
                &entity,
            ));
            if titled && open {
                for (g, group) in section.groups.iter().enumerate() {
                    let n = self.group_count(s, g);
                    if n == 0 {
                        continue;
                    }
                    if let Some(title) = group.title {
                        rows.push(self.tree_row(
                            TreeRow::Group(s, g),
                            title,
                            None,
                            1,
                            (!self.query.is_empty()).then_some(n),
                            theme,
                            m,
                            &entity,
                        ));
                    }
                }
            }
        }
        div()
            .id("settings-tree")
            .w(px(m.settings_tree_width))
            .flex_shrink_0()
            .h_full()
            .pt(px(m.settings_tree_top))
            .overflow_y_scroll()
            .track_scroll(&self.tree_scroll)
            .flex()
            .flex_col()
            .children(rows)
            // M10: the workspace scope ends its list with the link to its
            // file (`settings-workspace-scope.png`).
            .when(self.scope == Scope::Workspace, |d| {
                d.child(
                    div()
                        .id("settings-tree-edit")
                        .mt(px(m.settings_tree_link_gap))
                        .pl(px(m.settings_tree_link_pad))
                        .flex_shrink_0()
                        .text_color(theme.link)
                        .cursor_pointer()
                        .on_click(self.edit_link(None, cx))
                        .child("Edit in settings.json"),
                )
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn tree_row(
        &self,
        row: TreeRow,
        label: &'static str,
        // A section with groups: whether they show.
        chevron: Option<bool>,
        depth: usize,
        count: Option<usize>,
        theme: &Theme,
        m: &Metrics,
        entity: &Entity<SettingsView>,
    ) -> gpui::AnyElement {
        let selected = self.selected == row;
        let entity = entity.clone();
        let toggle = entity.clone();
        let id = match row {
            TreeRow::Section(s) => ElementId::NamedInteger("settings-section".into(), s as u64),
            TreeRow::Group(s, g) => {
                ElementId::NamedInteger("settings-group".into(), (s * 100 + g) as u64)
            }
        };
        div()
            .h(px(m.settings_tree_row))
            .flex_shrink_0()
            .py(px((m.settings_tree_row - m.settings_tree_wash) / 2.))
            .child(
                div()
                    .id(id)
                    .h_full()
                    .relative()
                    .pl(px(
                        m.settings_tree_pad_x + depth as f32 * m.settings_tree_indent
                    ))
                    .pr(px(m.popup_row_pad_x))
                    .flex()
                    .items_center()
                    .gap(px(m.popup_row_icon_gap))
                    .rounded(px(m.popup_row_radius))
                    .cursor_pointer()
                    .whitespace_nowrap()
                    .text_color(theme.list_text)
                    .when(selected, |d| d.bg(theme.list_bg_selected))
                    .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                    .on_click(move |_, _, cx| entity.update(cx, |this, cx| this.select(row, cx)))
                    .when_some(chevron, |d, open| {
                        let entity = toggle.clone();
                        let TreeRow::Section(section) = row else {
                            return d;
                        };
                        d.child(
                            div()
                                .id("settings-section-chevron")
                                .absolute()
                                .left(px(m.settings_tree_chevron_x))
                                .size(px(m.icon_size))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    entity.update(cx, |this, cx| this.toggle_section(section, cx))
                                })
                                .child(icon(
                                    if open {
                                        "expui/general/chevronDown"
                                    } else {
                                        "expui/general/chevronRight"
                                    },
                                    m.icon_size,
                                    theme.icon_secondary,
                                )),
                        )
                    })
                    .child(label)
                    .children(count.map(|n| {
                        div()
                            .text_color(theme.text_secondary)
                            .child(SharedString::from(n.to_string()))
                    })),
            )
            .into_any_element()
    }

    fn highlighted(&self, text: &str, theme: &Theme) -> StyledText {
        let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
        if !self.query.is_empty() {
            let lower = text.to_lowercase();
            let q = self.query.to_lowercase();
            let mut from = 0;
            while let Some(pos) = lower[from..].find(&q) {
                let start = from + pos;
                highlights.push((
                    start..start + q.len(),
                    HighlightStyle {
                        color: Some(theme.search_match_text),
                        background_color: Some(theme.search_match_bg),
                        ..Default::default()
                    },
                ));
                from = start + q.len().max(1);
                if from >= lower.len() {
                    break;
                }
            }
        }
        StyledText::new(SharedString::from(text.to_string())).with_highlights(highlights)
    }

    fn render_item(
        &mut self,
        item: &'static Item,
        theme: &Theme,
        m: &Metrics,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let entity = cx.entity();
        let value = self.value_of(item, cx);
        let modified = self.modified(item, cx);
        // Before the control's own stop: Tab reaches it first.
        let reset = self.reset_button(item, modified, theme, m, cx);
        let mark = modified.then(|| {
            div()
                .absolute()
                .left_0()
                .top(px((m.settings_row - m.settings_modified_height) / 2.))
                .w(px(m.settings_modified_width))
                .h(px(m.settings_modified_height))
                .bg(theme.settings_modified)
        });
        let indent = if item.indent {
            m.settings_card_pad_x
        } else {
            0.
        };
        let label = self.highlighted(item.label, theme);
        let control: gpui::AnyElement = match item.kind {
            Kind::Checkbox => {
                let on = value.as_bool().unwrap_or(false);
                let key = item.key;
                let toggle = entity.clone();
                let press = entity.clone();
                let handle = self.control_stop(key, cx);
                let focused = self.focused_control == Some(key);
                return div()
                    .min_h(px(Self::item_height(item, m)))
                    .relative()
                    .child(crate::focus_cycle::reveal(&handle))
                    .children(mark)
                    .children(reset)
                    .pl(px(m.settings_card_pad_x + indent))
                    .pr(px(m.settings_card_pad_right))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(crate::focus_cycle::stop(
                        div()
                            .id(ElementId::Name(
                                format!("settings-check-{}", item.key).into(),
                            ))
                            .when(modified, |d| d.on_hover(self.hover_reset(key, false, cx)))
                            .flex()
                            .items_center()
                            .gap(px(m.settings_checkbox_gap))
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                toggle.update(cx, |this, cx| this.set(key, Value::Bool(!on), cx))
                            })
                            .child(crate::focus_cycle::check_ring(
                                div()
                                    .size(px(m.settings_checkbox))
                                    .flex_shrink_0()
                                    .rounded(px(3. * m.zoom))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .map(|d| {
                                        if on {
                                            d.bg(theme.checkbox_on_bg)
                                        } else {
                                            d.bg(theme.checkbox_off_bg)
                                                .border_1()
                                                .border_color(theme.checkbox_off_border)
                                        }
                                    })
                                    .when(on, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .size(px(m.settings_checkbox))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_color(theme.checkbox_icon)
                                                .text_size(px(11. * m.zoom))
                                                .font_weight(FontWeight::BOLD)
                                                .child("✓"),
                                        )
                                    }),
                                focused,
                                on,
                                3. * m.zoom,
                                theme,
                                m,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(theme.text_primary)
                                    .child(label),
                            ),
                        &handle,
                        move |_, cx| {
                            press.update(cx, |this, cx| this.set(key, Value::Bool(!on), cx))
                        },
                    ))
                    .children(item.description.map(|d| {
                        div()
                            .pl(px(m.settings_checkbox + m.settings_checkbox_gap))
                            .line_height(px(m.settings_description_line))
                            .text_color(theme.text_secondary)
                            .child(d)
                    }))
                    .into_any_element();
            }
            Kind::Dropdown(options) => {
                let key = item.key;
                let open = entity.clone();
                let list = (self.dropdown == Some(key))
                    .then(|| self.render_options(item, options, &value, theme, m, cx));
                let handle = self.control_stop(key, cx);
                let focused = self.focused_control == Some(key);
                let (press, up, down) = (entity.clone(), entity.clone(), entity.clone());
                // Enter and Space open and close the list; Up and Down set
                // the option before or after (`step_option`).
                let control = div()
                    .id(ElementId::Name(
                        format!("settings-drop-{}", item.key).into(),
                    ))
                    .flex_1()
                    .min_w_0()
                    .relative()
                    .children(list)
                    .h(px(m.settings_control_height))
                    .px(px(m.settings_control_pad_x))
                    .flex()
                    .items_center()
                    .rounded(px(m.button_radius))
                    .border_1()
                    .border_color(theme.dropdown_border)
                    .bg(theme.dropdown_bg)
                    .text_color(theme.dropdown_text)
                    .cursor_pointer()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .on_click(move |_, _, cx| {
                        open.update(cx, |this, cx| {
                            this.dropdown = match this.dropdown {
                                Some(k) if k == key => None,
                                _ => Some(key),
                            };
                            cx.notify();
                        })
                    })
                    .child(
                        div()
                            .flex_1()
                            .child(SharedString::from(option_label(options, &value))),
                    )
                    .child(icon(
                        "expui/general/chevronDown",
                        m.icon_size,
                        theme.icon_secondary,
                    ));
                let control = crate::focus_cycle::stop(control, &handle, move |_, cx| {
                    press.update(cx, |this, cx| {
                        this.dropdown = match this.dropdown {
                            Some(k) if k == key => None,
                            _ => Some(key),
                        };
                        cx.notify();
                    })
                })
                .key_context(crate::list::context(crate::focus_cycle::STOP))
                .on_action(move |_: &crate::list::Up, _, cx| {
                    up.update(cx, |this, cx| this.step_option(item, options, false, cx))
                })
                .on_action(move |_: &crate::list::Down, _, cx| {
                    down.update(cx, |this, cx| this.step_option(item, options, true, cx))
                });
                crate::focus_cycle::ring(control, focused, m.button_radius, theme, m)
                    .into_any_element()
            }
            Kind::Text | Kind::Number => {
                let input = self.field(item, cx);
                let handle = input.read(cx).focus_handle(cx);
                self.page_stops.push(handle.clone());
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(m.settings_control_height))
                    .px(px(m.settings_control_pad_x))
                    .flex()
                    .items_center()
                    .rounded(px(m.button_radius))
                    .border_1()
                    .border_color(theme.input_border)
                    .bg(theme.input_bg)
                    .relative()
                    .child(crate::focus_cycle::reveal(&handle))
                    .child(div().flex_1().min_w_0().h_full().child(input))
                    .into_any_element()
            }
            Kind::Link => div()
                .id(ElementId::Name(
                    format!("settings-link-{}", item.key).into(),
                ))
                .text_color(theme.link)
                .cursor_pointer()
                .on_click(self.edit_link(Some(item.key), cx))
                .child("Edit in settings.json")
                .into_any_element(),
            // M10: the toolchain in use; a click opens the selector.
            Kind::Toolchain(kind) => {
                let label = self
                    .toolchain_rows(cx)
                    .into_iter()
                    .find(|r| r.kind == kind)
                    .map(|r| r.label)
                    .unwrap_or_default();
                div()
                    .id(ElementId::Name(format!("settings-toolchain-{kind}").into()))
                    .flex_1()
                    .min_w_0()
                    .h(px(m.settings_control_height))
                    .px(px(m.settings_control_pad_x))
                    .flex()
                    .items_center()
                    .rounded(px(m.button_radius))
                    .border_1()
                    .border_color(theme.dropdown_border)
                    .bg(theme.dropdown_bg)
                    .text_color(theme.dropdown_text)
                    .cursor_pointer()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(crate::actions::SelectToolchain), cx)
                    })
                    .child(div().flex_1().child(label))
                    .child(icon(
                        "expui/general/chevronDown",
                        m.icon_size,
                        theme.icon_secondary,
                    ))
                    .into_any_element()
            }
        };
        let keymap = item.key == "keymap";
        let key = item.key;
        div()
            .h(px(m.settings_row))
            .pl(px(m.settings_card_pad_x + indent))
            .pr(px(m.settings_card_pad_right))
            .flex_shrink_0()
            .relative()
            .children(mark)
            .children(reset)
            .flex()
            .items_center()
            .child(
                // The reset button's hover zone: the label and the control
                // at the control's height, as Fleet's (not the card's
                // padding at either side).
                div()
                    .id(ElementId::Name(format!("settings-zone-{key}").into()))
                    .when(modified, |d| d.on_hover(self.hover_reset(key, false, cx)))
                    .flex_1()
                    .min_w_0()
                    .h(px(m.settings_control_height))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .min_w(px(m.settings_label_width - indent))
                            .flex_shrink_0()
                            .pr(px(m.settings_label_gap))
                            .whitespace_nowrap()
                            .text_color(theme.text_primary)
                            .child(label),
                    )
                    .child(control),
            )
            .when(keymap, |d| {
                // Fleet's pencil after the keymap: `edit-keymap-file`.
                d.child(
                    div()
                        .id("settings-edit-keymap")
                        .absolute()
                        .right(px(m.settings_label_gap))
                        .size(px(m.goto_icon_button))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(m.button_radius))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.ghost_hovered))
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(EditKeymapFile), cx)
                        })
                        .child(icon(
                            "expui/general/edit",
                            m.icon_size,
                            theme.icon_secondary,
                        )),
                )
            })
            .into_any_element()
    }

    fn render_content(
        &mut self,
        theme: &Theme,
        m: &Metrics,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut blocks: Vec<gpui::AnyElement> = Vec::new();
        for (s, section) in self.sections().iter().enumerate() {
            if self.section_count(s) == 0 {
                continue;
            }
            let mut card: Vec<gpui::AnyElement> = Vec::new();
            // M10: the spacer goes between titled groups only; an untitled
            // first group (the workspace's "Add toolchain") has none after
            // it, as `offset_of` counts (`toolchains-settings-workspace-full.png`).
            let mut titled_before = false;
            for (g, group) in section.groups.iter().enumerate() {
                if self.group_count(s, g) == 0 {
                    continue;
                }
                if let Some(title) = group.title {
                    if std::mem::replace(&mut titled_before, true) {
                        card.push(div().h(px(m.settings_group_spacer)).into_any_element());
                    }
                    card.push(
                        div()
                            .h(px(m.settings_group_title_line))
                            .mt(px(m.settings_group_top))
                            .mb(px(m.settings_group_gap))
                            .pl(px(m.settings_card_pad_x))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .text_size(px(m.settings_group_title_size))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(self.highlighted(title, theme))
                            .into_any_element(),
                    );
                }
                for item in group.items.iter() {
                    if self.matches(group, item) {
                        card.push(self.render_item(item, theme, m, cx));
                    }
                }
            }
            blocks.push(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .mt(px(m.settings_title_top))
                            .h(px(m.settings_title_line))
                            .mb(px(m.settings_title_gap))
                            .pl(px(m.settings_title_pad_x))
                            .flex()
                            .items_center()
                            .text_size(px(m.settings_title_size))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(section.title),
                    )
                    .child(
                        div()
                            .py(px(m.settings_card_pad))
                            .rounded(px(m.settings_card_radius))
                            .bg(theme.background_secondary)
                            .flex()
                            .flex_col()
                            .children(card),
                    )
                    .child(div().h(px(m.settings_card_gap)))
                    .into_any_element(),
            );
        }
        if blocks.is_empty() {
            blocks.push(
                div()
                    .mt(px(m.settings_title_top))
                    .text_color(theme.text_secondary)
                    .child("Nothing matches")
                    .into_any_element(),
            );
        }
        // The page reaches into the gap before it by the reset buttons'
        // room, so its scroll's clip leaves them drawn (left of the cards).
        let gutter = if self.list_shown {
            m.settings_reset_gap + m.settings_reset_box
        } else {
            0.
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .child(crate::focus_cycle::scrolls(&self.content_scroll))
            .ml(px(-gutter))
            .child(
                div()
                    .id("settings-content")
                    .size_full()
                    .pl(px(gutter))
                    .overflow_y_scroll()
                    .track_scroll(&self.content_scroll)
                    .flex()
                    .flex_col()
                    .children(blocks),
            )
            .child(crate::focus_cycle::scrolls_end())
            .child(scrollbar(
                "settings-scrollbar",
                &self.content_scroll,
                m.settings_scrollbar,
                theme,
                m,
            ))
    }

    /// M10: a scope's chip in the scope row: filled with a border while
    /// shown (Fleet's selected tab), else the label alone where the chip's
    /// text would be; a click shows the scope. The search's count rides on
    /// the shown one.
    fn scope_chip(
        &self,
        scope: Scope,
        label: SharedString,
        count: Option<usize>,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let shown = self.scope == scope;
        let entity = cx.entity();
        div()
            .id(match scope {
                Scope::Global => "settings-scope-global",
                Scope::Workspace => "settings-scope-workspace",
            })
            .h(px(m.settings_scope_height))
            .min_w_0()
            // M10: in a narrow pane the workspace's name is cut, "Global"
            // and "Plugins" stay whole (`fixes/f02.png`).
            .when(scope == Scope::Global, |d| d.flex_shrink_0())
            .px(px(m.settings_scope_pad_x))
            .flex()
            .items_center()
            .gap(px(m.settings_checkbox_gap))
            .rounded(px(m.button_radius))
            .border_1()
            .whitespace_nowrap()
            .overflow_hidden()
            .cursor_pointer()
            .map(|d| {
                if shown {
                    d.border_color(theme.tab_border_selected_focused)
                        .bg(theme.tab_bg_selected_focused)
                        .text_color(theme.tab_text_selected)
                        .font_weight(FontWeight::SEMIBOLD)
                } else {
                    d.border_color(gpui::transparent_black())
                        .text_color(theme.text_primary)
                        .hover(|s| s.bg(theme.list_bg_hovered))
                }
            })
            .on_click(move |_, _, cx| entity.update(cx, |this, cx| this.set_scope(scope, cx)))
            .child(label)
            .children(count.filter(|_| shown).map(|n| {
                div()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(n.to_string()))
            }))
    }

    fn page(&mut self, dir: f32, cx: &mut Context<Self>) {
        if Skin::current(cx) == Skin::Tui {
            // Whole rows: a page less one row.
            let (total, visible) = self.tui_extent[TuiBar::Page as usize];
            let step = visible.saturating_sub(1).max(1);
            let top = self.tui_scroll.top;
            let top = if dir > 0. {
                top + step
            } else {
                top.saturating_sub(step)
            };
            self.tui_scroll.top = top.min(total.saturating_sub(visible));
            cx.notify();
            return;
        }
        let step = (self.content_scroll.bounds().size.height - px(40.)).max(px(40.));
        let max = self.content_scroll.max_offset().y;
        let y = (self.content_scroll.offset().y - step * dir).clamp(-max, px(0.));
        self.content_scroll.set_offset(point(px(0.), y));
        cx.notify();
    }

    fn page_down(&mut self, _: &PopupPageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.page(1., cx);
    }

    fn page_up(&mut self, _: &PopupPageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.page(-1., cx);
    }

    /// The open dropdown's list, hung under its control (ninth pass).
    fn render_options(
        &self,
        item: &'static Item,
        options: &'static [(&'static str, &'static str)],
        value: &Value,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let key = item.key;
        let entity = cx.entity();
        let close = entity.clone();
        let rows = options.iter().enumerate().map(|(ix, (json, label))| {
            let chosen = serde_json::from_str::<Value>(json)
                .map(|v| values_equal(&v, value))
                .unwrap_or(false);
            let entity = entity.clone();
            let json = *json;
            div()
                .id(ElementId::NamedInteger("settings-option".into(), ix as u64))
                .h(px(m.settings_option_wash))
                .px(px(m.popup_row_pad_x))
                .flex_shrink_0()
                .flex()
                .items_center()
                .rounded(px(m.popup_row_radius))
                .cursor_pointer()
                .whitespace_nowrap()
                .text_color(theme.list_text)
                .when(chosen, |d| d.bg(theme.list_bg_focused))
                .hover(|s| s.bg(theme.list_bg_hovered))
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| {
                        if let Ok(v) = serde_json::from_str::<Value>(json) {
                            this.set(key, v, cx);
                        }
                        this.dropdown = None;
                        cx.notify();
                    })
                })
                .child(*label)
        });
        // The frame, its pads and the rows.
        let height = 2.
            + 2. * m.settings_options_pad
            + 4.
            + options.len() as f32 * m.settings_option_wash
            + options.len().saturating_sub(1) as f32 * m.settings_option_gap;
        let gap = px(m.settings_options_gap);
        let control_height = px(m.settings_control_height);
        let margin = px(m.island_margin);
        let trigger = Rc::new(std::cell::Cell::new(Bounds::default()));
        let outside = trigger.clone();
        let list = crate::menu_placement::overlay(
            div()
                .id("settings-dropdown")
                .occlude()
                .size_full()
                .overflow_y_scroll()
                .pt(px(m.settings_options_pad))
                .pb(px(m.settings_options_pad + 4.))
                .px(px(m.settings_options_pad_x))
                .gap(px(m.settings_option_gap))
                .flex()
                .flex_col()
                .rounded(px(m.popup_radius))
                .border_1()
                .border_color(theme.popup_border)
                .bg(theme.popup_bg)
                .shadow(vec![BoxShadow {
                    color: theme.shadow_medium,
                    offset: point(px(0.), px(m.popup_shadow_offset_y)),
                    blur_radius: px(m.popup_shadow_blur),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .on_mouse_down_out(move |event, _, cx| {
                    // A press on the control is its own click, which closes it.
                    if outside.get().contains(&event.position) {
                        return;
                    }
                    close.update(cx, |this, cx| {
                        this.dropdown = None;
                        cx.notify();
                    })
                })
                .children(rows),
            // `slot` is where the list hangs when it opens downwards; the
            // control is the row above it. With no room under it for the
            // list, the list opens above the control.
            move |slot, viewport| {
                let above = Bounds::new(
                    point(slot.left(), slot.top() - gap - control_height),
                    gpui::size(slot.size.width, control_height),
                );
                trigger.set(above);
                crate::menu_placement::dropdown(
                    above,
                    gpui::size(slot.size.width, px(height)),
                    crate::menu_placement::inside(viewport.size, margin),
                    gap,
                )
            },
        );
        // The slot the list hangs from: as wide as the control and the
        // overhang on both sides, under the control and the gap.
        div()
            .absolute()
            .left(px(-m.settings_options_overhang))
            .right(px(-m.settings_options_overhang))
            .top(px(m.settings_control_height + m.settings_options_gap))
            .h(px(0.))
            .child(list)
    }
}

impl SettingsView {
    /// A check box's, drop-down's or link's stop, made when first drawn,
    /// and put in the page's order.
    fn control_stop(&mut self, key: &'static str, cx: &mut Context<Self>) -> FocusHandle {
        let handle = self
            .control_focus
            .entry(key)
            .or_insert_with(|| cx.focus_handle())
            .clone();
        self.page_stops.push(handle.clone());
        handle
    }

    /// Tab's stops (the keyboard probe's `v-sttabs`: the search field, the
    /// page list, then the page's controls top to bottom); Fleet's Plugins
    /// link and its two ringless stops have no WEEP counterpart. The tui
    /// skin draws only the page's rows in view, so its controls come from
    /// the page's rows (`tui_stops`), in the same order.
    fn focus_stops(&self, tui: &[(FocusHandle, usize)], cx: &App) -> Vec<FocusHandle> {
        let mut out = vec![self.search.read(cx).focus_handle(cx)];
        if self.list_shown {
            out.push(self.tree_focus.clone());
        }
        if Skin::current(cx) == Skin::Tui {
            out.extend(tui.iter().map(|(h, _)| h.clone()));
        } else {
            out.extend(self.page_stops.iter().cloned());
        }
        out
    }

    /// The tui page's stops with the page row each is on, every one and
    /// not only those in view: a modified row's mark (the reset button,
    /// `docs/tui-skin.md`) and then its check box, drop-down or field.
    fn tui_stops(&mut self, cx: &mut Context<Self>) -> Vec<(FocusHandle, usize)> {
        let width = self.tui_content_cols(Cell::current(cx));
        let lines = self.tui_lines(width);
        let mut out = Vec::new();
        for (row, line) in lines.iter().enumerate() {
            let TuiLine::Item(item) = line else {
                continue;
            };
            if self.modified(item, cx) {
                let reset = self
                    .reset_focus
                    .entry(item.key)
                    .or_insert_with(|| cx.focus_handle())
                    .clone();
                out.push((reset, row));
            }
            let handle = match item.kind {
                Kind::Checkbox | Kind::Dropdown(_) => self
                    .control_focus
                    .entry(item.key)
                    .or_insert_with(|| cx.focus_handle())
                    .clone(),
                Kind::Text | Kind::Number => self.field(item, cx).read(cx).focus_handle(cx),
                _ => continue,
            };
            out.push((handle, row));
        }
        out
    }

    fn step_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.dropdown = None;
        let tui = if Skin::current(cx) == Skin::Tui {
            self.tui_stops(cx)
        } else {
            Vec::new()
        };
        let stops = self.focus_stops(&tui, cx);
        crate::focus_cycle::step(&stops, forward, window, cx);
        // The tui page is drawn by rows from its scroll: the control Tab
        // reached is brought into the page's view before it is drawn.
        let at = crate::focus_cycle::current(&stops, window, cx);
        if let Some((_, row)) = at.and_then(|at| tui.iter().find(|(h, _)| *h == stops[at])) {
            let (total, visible) = self.tui_extent[TuiBar::Page as usize];
            let top = crate::focus_cycle::reveal_row(self.tui_scroll.top, *row, visible);
            self.tui_scroll.top = top.min(total.saturating_sub(visible));
        }
        cx.notify();
    }

    fn focus_next(
        &mut self,
        _: &crate::focus_cycle::FocusNext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_focus(true, window, cx);
    }

    fn focus_prev(
        &mut self,
        _: &crate::focus_cycle::FocusPrev,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_focus(false, window, cx);
    }

    /// Up or Down on a focused drop-down: the option before or after the
    /// one set, set at once (open or not).
    fn step_option(
        &mut self,
        item: &'static Item,
        options: &'static [(&'static str, &'static str)],
        forward: bool,
        cx: &mut Context<Self>,
    ) {
        let value = self.value_of(item, cx);
        let at = options.iter().position(|(json, _)| {
            serde_json::from_str::<Value>(json).is_ok_and(|v| values_equal(&v, &value))
        });
        let to = crate::list::step(
            at,
            options.len(),
            if forward {
                crate::list::Move::Down
            } else {
                crate::list::Move::Up
            },
            1,
        );
        if let Some(v) = to
            .filter(|to| Some(*to) != at)
            .and_then(|to| serde_json::from_str::<Value>(options[to].0).ok())
        {
            self.set(item.key, v, cx);
        }
    }
}

/// The page list walks with the keys while it holds the focus: Up and
/// Down select a section or group and bring its part of the page up, Left
/// and Right hide and show a section's groups.
impl crate::list::ListKeys for SettingsView {
    fn list_len(&mut self, _: &mut Context<Self>) -> usize {
        self.tree_rows().len()
    }
    fn list_cursor(&mut self, _: &mut Context<Self>) -> Option<usize> {
        self.tree_rows().iter().position(|r| *r == self.selected)
    }
    fn list_set_cursor(&mut self, ix: usize, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.tree_rows().get(ix).copied() {
            self.select(row, cx);
        }
    }
    fn list_focus(&self) -> Option<FocusHandle> {
        Some(self.tree_focus.clone())
    }
    fn list_left(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        match self.selected {
            TreeRow::Section(s) if !self.collapsed.contains(&s) => self.toggle_section(s, cx),
            TreeRow::Group(s, _) => self.select(TreeRow::Section(s), cx),
            _ => {}
        }
    }
    fn list_right(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let TreeRow::Section(s) = self.selected {
            if self.collapsed.contains(&s) {
                self.toggle_section(s, cx);
            }
        }
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let focused = self.search.read(cx).is_focused(window);
        self.follow_field_focus(window, cx);
        self.focused_control = self
            .control_focus
            .iter()
            .find(|(_, h)| h.is_focused(window))
            .map(|(k, _)| *k);
        self.page_stops.clear();
        self.focused_field_now = self
            .fields
            .iter()
            .find(|(_, f)| f.read(cx).is_focused(window))
            .map(|(k, _)| *k);
        self.focused_reset = self
            .reset_focus
            .iter()
            .find(|(_, h)| h.is_focused(window))
            .map(|(k, _)| *k);
        // M10: the toolchain kinds in the workspace, for `matches`.
        self.present_kinds = self.toolchain_rows(cx).iter().map(|r| r.kind).collect();
        self.formatting_present = self.formatting.as_ref().is_some_and(|f| f(cx));
        self.lookups_present = self.lookups.as_ref().map(|f| f(cx)).unwrap_or_default();
        let count = (!self.query.is_empty()).then(|| self.total_count());
        if Skin::current(cx) == Skin::Tui {
            return self
                .render_tui(count, &theme, &m, window, cx)
                .into_any_element();
        }
        self.follow_scroll(&m);
        self.list_shown = list_fits(
            self.pane_width.get(),
            m.settings_column_inset,
            m.settings_column_width,
        );
        // The pane's width for the next frame; drawn again at once when it
        // changes whether the list fits.
        let measure = {
            let seen = self.pane_width.clone();
            let shown = self.list_shown;
            let (inset, column) = (m.settings_column_inset, m.settings_column_width);
            let id = cx.entity_id();
            gpui::canvas(
                move |bounds, _, cx| {
                    let width = f32::from(bounds.size.width);
                    seen.set(width);
                    if list_fits(width, inset, column) != shown {
                        cx.notify(id);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full()
        };
        div()
            .relative()
            .child(measure)
            .key_context("SettingsTool")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::focus_next))
            .on_action(cx.listener(Self::focus_prev))
            .size_full()
            .flex()
            .justify_center()
            // M10: in a pane narrower than the column, the column takes the
            // pane less this inset at each side (`fixes/f01.png`, 528 px).
            .px(px(m.settings_column_inset))
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .text_color(theme.text_primary)
            .child(
                div()
                    .w_full()
                    .max_w(px(m.settings_column_width))
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    // The search field, 32 under the tab row, with the focus ring.
                    .child(
                        div()
                            .mt(px(m.settings_field_top))
                            .flex_shrink_0()
                            .flex()
                            .child(
                                frame(focused, window, &theme, &m)
                                    .h(px(m.settings_field_height))
                                    .pl(px(m.settings_control_pad_x))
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
                                            .child(self.search.clone()),
                                    ),
                            ),
                    )
                    // The scope row: Global, the workspace, Plugins.
                    .child(
                        div()
                            .mt(px(m.settings_scope_gap))
                            .h(px(m.settings_scope_height))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            // M10: either scope is a chip; the one shown
                            // is filled (`f-ws-0.png`, `f-ws-1.png`).
                            .child(self.scope_chip(
                                Scope::Global,
                                SharedString::from("Global"),
                                count,
                                &theme,
                                &m,
                                cx,
                            ))
                            .child(div().w(px(m.settings_scope_chip_gap)).flex_shrink_0())
                            .child(self.scope_chip(
                                Scope::Workspace,
                                self.root_name.clone(),
                                count,
                                &theme,
                                &m,
                                cx,
                            ))
                            .child(div().flex_1())
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(theme.link)
                                    .child("Plugins"),
                            ),
                    )
                    .child(
                        div()
                            // The separator's place; it is painted below,
                            // over the page.
                            .mt(px(m.settings_separator_gap))
                            .h(px(1.))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .relative()
                            .flex()
                            .gap(px(m.settings_content_gap))
                            .when(self.list_shown, |d| {
                                let tree_focused = self.tree_focus.is_focused(window);
                                let tree = crate::list::keys(
                                    div()
                                        .key_context(crate::list::context("SettingsTree"))
                                        .track_focus(&self.tree_focus)
                                        .h_full()
                                        .flex_shrink_0()
                                        .rounded(px(m.popup_row_radius))
                                        .child(self.render_tree(&theme, &m, cx)),
                                    cx,
                                );
                                d.child(crate::focus_cycle::ring(
                                    tree,
                                    tree_focused,
                                    m.popup_row_radius,
                                    &theme,
                                    &m,
                                ))
                            })
                            .child(self.render_content(&theme, &m, cx))
                            // The separator, after the page: at a zoom that
                            // puts its edge between device pixels, a card
                            // scrolled under it painted over the line.
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .top(px(-1.))
                                    .h(px(1.))
                                    .bg(theme.separator),
                            ),
                    ),
            )
            .into_any_element()
    }
}

// ---- the tui skin -----------------------------------------------------------------------

/// One row of the page in the tui skin.
#[derive(Clone, Debug)]
enum TuiLine {
    /// A section's title, bold.
    Section(usize),
    /// A group's heading: a rule with the title set in.
    Group(usize, usize, &'static str),
    Item(&'static Item),
    /// A line of an item's description, under its label.
    Description(String, bool),
    Blank,
}

/// The page list's width in cells.
const TUI_TREE_COLS: usize = 24;
/// A dropdown's or a field's width in cells.
const TUI_VALUE_COLS: usize = 24;
/// The search field's least width in cells (M10, estimate).
const TUI_MIN_FIELD_COLS: usize = 12;

/// The workspace chip's name in cells on row 0 of a view `cols` wide, the
/// rest of the row taking `others` (the other chips, the name's padding and
/// count): at most 20, giving way to the field down to 4.
fn tui_name_cols(cols: usize, others: usize) -> usize {
    cols.saturating_sub(3 + others + TUI_MIN_FIELD_COLS)
        .clamp(4, 20)
}

/// `text` wrapped on words into lines of at most `width` chars.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

/// `text` cut to `width` chars, the last one an ellipsis when cut.
fn fit(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    let mut out: String = text.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}

impl SettingsView {
    /// The page list's columns for a view `cols` wide.
    fn tui_tree_cols(&self) -> usize {
        if self.list_shown {
            TUI_TREE_COLS
        } else {
            0
        }
    }

    /// The page's columns: right of the list, its rule and a blank column,
    /// and one cell in from the frame.
    fn tui_content_cols(&self, _cell: Cell) -> usize {
        let cols = self.tui_grid.get().0;
        if !self.list_shown {
            // One cell in from the frame at each side.
            return cols.saturating_sub(2);
        }
        cols.saturating_sub(self.tui_tree_cols() + 3)
    }

    /// The rows the page and the list show: under the search row and its
    /// rule.
    fn tui_visible(&self) -> usize {
        self.tui_grid.get().1.saturating_sub(2)
    }

    /// The page as rows: each section's title, its groups' headings, the
    /// items and their descriptions wrapped to `width`.
    fn tui_lines(&self, width: usize) -> Vec<TuiLine> {
        let mut lines = Vec::new();
        for (s, section) in self.sections().iter().enumerate() {
            if self.section_count(s) == 0 {
                continue;
            }
            if !lines.is_empty() {
                lines.push(TuiLine::Blank);
            }
            lines.push(TuiLine::Section(s));
            for (g, group) in section.groups.iter().enumerate() {
                if self.group_count(s, g) == 0 {
                    continue;
                }
                if let Some(title) = group.title {
                    lines.push(TuiLine::Blank);
                    lines.push(TuiLine::Group(s, g, title));
                }
                for item in group.items.iter().filter(|i| self.matches(group, i)) {
                    lines.push(TuiLine::Item(item));
                    if let Some(d) = item.description {
                        let indent = 2 + if item.indent { 2 } else { 0 };
                        for line in wrap(d, width.saturating_sub(indent + 1).max(8)) {
                            lines.push(TuiLine::Description(line, item.indent));
                        }
                    }
                }
            }
        }
        lines
    }

    /// The scroll of the page (`TuiBar::Page`) or of the list.
    fn tui_rows_mut(&mut self, bar: TuiBar) -> &mut skin::RowScroll {
        match bar {
            TuiBar::Page => &mut self.tui_scroll,
            TuiBar::List => &mut self.tui_tree_scroll,
        }
    }

    /// A click or a drag at window `y` on a scroll bar (`bounds`): the
    /// thumb centres there, on a whole row.
    fn tui_bar_to(
        &mut self,
        bar: TuiBar,
        y: Pixels,
        bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if bounds.size.height <= px(0.) {
            return;
        }
        let (total, visible) = self.tui_extent[bar as usize];
        let frac = ((y - bounds.origin.y) / bounds.size.height).clamp(0., 1.);
        let top = (frac * total as f32 - visible as f32 / 2.).round().max(0.) as usize;
        self.tui_rows_mut(bar).top = top.min(total.saturating_sub(visible));
        cx.notify();
    }

    /// What the tab sets on its island's frame in the tui skin: the rule
    /// under the search row (`├──┤`), the rule between the page list and
    /// the page from it to the bottom edge (`┬ │ ┴`), and the page's
    /// scroll bar on the right edge.
    pub fn tui_edges(&self, cell: Cell, theme: &Theme, m: Metrics) -> skin::Edges {
        skin::Edges {
            rules_from_top: vec![2],
            vrules: if self.list_shown {
                vec![(self.tui_tree_cols() + 1, 2)]
            } else {
                Vec::new()
            },
            right: Some(self.tui_bars.edge(cell, theme.scrollbar_thumb, m)),
            ..Default::default()
        }
    }

    fn render_tui(
        &mut self,
        count: Option<usize>,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.tui_bars.clear();
        let cell = Cell::current(cx);
        let cols = self.tui_grid.get().0;
        // The list only while the view is three lists wide (it took a third
        // of a narrower one before).
        self.list_shown = cols == 0 || cols >= 3 * TUI_TREE_COLS;
        let visible = self.tui_visible();
        let tree_cols = self.tui_tree_cols();
        let list_shown = self.list_shown;
        let width = self.tui_content_cols(cell);
        let measure = skin::measure(cell, &self.tui_grid);
        // The page first: its scroll picks the list's selected row.
        let content = self.render_tui_content(width, visible, cell, theme, m, cx);
        let tree_focused = self.tree_focus.is_focused(window);
        let tree = self.render_tui_tree(tree_cols, visible, tree_focused, cell, theme, cx);
        // Row 0: one cell in, the search field (its first cell the mark:
        // a painted lens, or the input's `›` while focused), then the scope: `Global`
        // filled, the workspace, Plugins, ending one cell in.
        let global = match count.filter(|_| self.scope == Scope::Global) {
            Some(n) => format!(" Global {n} "),
            None => " Global ".to_string(),
        };
        let plugins = " Plugins";
        // M10: in a narrow pane the workspace's name gives way, so the field
        // keeps `TUI_MIN_FIELD_COLS` (it went to nothing under the chips).
        let root_count = count
            .filter(|_| self.scope == Scope::Workspace)
            .map(|n| format!("{n} "))
            .unwrap_or_default();
        let name_cols = tui_name_cols(
            cols,
            Cell::text_cols(&global) + Cell::text_cols(plugins) + 2 + root_count.chars().count(),
        );
        let root = format!(" {} {root_count}", fit(&self.root_name, name_cols));
        let scope_cols =
            Cell::text_cols(&global) + Cell::text_cols(&root) + Cell::text_cols(plugins);
        let field_cols = cols.saturating_sub(scope_cols + 3);
        let searching = self.search.read(cx).is_focused(window);
        let search = div()
            .h(px(cell.h))
            .w(cell.cols(cols))
            .flex()
            .whitespace_nowrap()
            .child(div().w(cell.cols(1)).flex_shrink_0())
            .child(
                div()
                    .relative()
                    .w(cell.cols(field_cols))
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .child(self.search.clone())
                    .when(!searching, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .w(cell.cols(1))
                                // The toolbar's painted lens: the font has
                                // no `⌕` (rule 3).
                                .child(crate::toolbar::paint_search(cell, theme.text_tertiary)),
                        )
                    }),
            )
            .child(div().w(cell.cols(1)).flex_shrink_0())
            // M10: the scope shown is filled, the other is a click away.
            .child(self.tui_scope(Scope::Global, global, theme, cx))
            .child(self.tui_scope(Scope::Workspace, root, theme, cx))
            .child(div().flex_shrink_0().text_color(theme.link).child(plugins));
        // The page's scroll bar is the frame's right edge (`tui_edges`).
        let page_bar = {
            let (total, page_rows) = self.tui_extent[TuiBar::Page as usize];
            let entity = cx.entity();
            div()
                .absolute()
                .left_0()
                .top(cell.rows(2))
                .w(cell.cols(1))
                .h(cell.rows(visible))
                .child(
                    self.tui_bars
                        .add(self.tui_scroll.top, page_rows, total, move |to, cx| {
                            entity.update(cx, |this, cx| {
                                this.tui_scroll.top = to;
                                cx.notify();
                            })
                        }),
                )
        };
        let list_bar = self
            .tui_bar(TuiBar::List, cell, cx)
            .absolute()
            .left(cell.cols(tree_cols))
            .top(cell.rows(2))
            .w(cell.cols(1))
            .h(cell.rows(visible));
        div()
            .key_context("SettingsTool")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::focus_next))
            .on_action(cx.listener(Self::focus_prev))
            .size_full()
            .relative()
            .font_family(theme.mono_font.clone())
            .text_size(px(cell.font_size))
            .line_height(px(cell.h))
            .text_color(theme.text_primary)
            .child(measure)
            .child(div().absolute().top_0().left_0().child(search))
            .when(list_shown, |d| {
                d.child(
                    crate::list::keys(
                        div()
                            .id("settings-tree-tui")
                            .key_context(crate::list::context("SettingsTree"))
                            .track_focus(&self.tree_focus),
                        cx,
                    )
                    .absolute()
                    .left_0()
                    .top(cell.rows(2))
                    .w(cell.cols(tree_cols))
                    .h(cell.rows(visible))
                    .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
                        let (total, visible) = this.tui_extent[TuiBar::List as usize];
                        if this.tui_tree_scroll.wheel(ev, cell, total, visible) {
                            cx.notify();
                        }
                    }))
                    .child(tree),
                )
                .child(list_bar)
            })
            .child(
                div()
                    .id("settings-page-tui")
                    .absolute()
                    .left(cell.cols(if list_shown { tree_cols + 2 } else { 1 }))
                    .top(cell.rows(2))
                    .w(cell.cols(width))
                    .h(cell.rows(visible))
                    .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
                        let (total, visible) = this.tui_extent[TuiBar::Page as usize];
                        if this.tui_scroll.wheel(ev, cell, total, visible) {
                            cx.notify();
                        }
                    }))
                    .child(content),
            )
            .child(page_bar)
    }

    /// M10: a scope in the tui scope row: filled while shown.
    fn tui_scope(
        &self,
        scope: Scope,
        text: String,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let shown = self.scope == scope;
        let entity = cx.entity();
        div()
            .id(match scope {
                Scope::Global => "settings-scope-global",
                Scope::Workspace => "settings-scope-workspace",
            })
            .flex_shrink_0()
            .cursor_pointer()
            .map(|d| {
                if shown {
                    d.bg(theme.tab_bg_selected_focused)
                        .text_color(theme.tab_text_selected)
                        .font_weight(FontWeight::BOLD)
                } else {
                    d.text_color(theme.text_primary)
                        .hover(|s| s.bg(theme.list_bg_hovered))
                }
            })
            .on_click(move |_, _, cx| entity.update(cx, |this, cx| this.set_scope(scope, cx)))
            .child(SharedString::from(text))
    }

    /// A scroll bar in a one-cell column: the thumb in whole rows on the
    /// line the column carries (the frame's right edge for the page, the
    /// list's rule for the list); a click or a drag scrolls.
    fn tui_bar(&self, bar: TuiBar, cell: Cell, cx: &Context<Self>) -> gpui::Canvas<Hitbox> {
        let entity = cx.entity();
        gpui::canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, cx| {
                let m = *cx.global::<Metrics>();
                let theme = cx.global::<Theme>().clone();
                let (top, (total, visible), dragging) = {
                    let this = entity.read(cx);
                    let top = match bar {
                        TuiBar::Page => this.tui_scroll.top,
                        TuiBar::List => this.tui_tree_scroll.top,
                    };
                    (
                        top,
                        this.tui_extent[bar as usize],
                        this.tui_drag == Some(bar),
                    )
                };
                if total <= visible {
                    return;
                }
                let thumb = if dragging {
                    theme.scrollbar_thumb_pressed
                } else if hitbox.is_hovered(window) {
                    theme.scrollbar_thumb_hovered
                } else {
                    theme.scrollbar_thumb
                };
                skin::paint_scrollbar(
                    window,
                    bounds,
                    cell,
                    top as f32,
                    visible as f32,
                    total as f32,
                    None,
                    thumb,
                    &m,
                );
                let (down, moved, up) = (entity.clone(), entity.clone(), entity.clone());
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && ev.button == MouseButton::Left
                        && hitbox.is_hovered(window)
                    {
                        down.update(cx, |this, cx| {
                            this.tui_drag = Some(bar);
                            this.tui_bar_to(bar, ev.position.y, bounds, cx);
                        });
                    }
                });
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble
                        && ev.pressed_button == Some(MouseButton::Left)
                        && moved.read(cx).tui_drag == Some(bar)
                    {
                        moved.update(cx, |this, cx| {
                            this.tui_bar_to(bar, ev.position.y, bounds, cx)
                        });
                    }
                });
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble
                        && ev.button == MouseButton::Left
                        && up.read(cx).tui_drag == Some(bar)
                    {
                        up.update(cx, |this, cx| {
                            this.tui_drag = None;
                            cx.notify();
                        });
                    }
                });
            },
        )
    }

    /// The page list: a row per section and titled group, the selected one
    /// filled; `visible` rows from the list's scroll.
    fn render_tui_tree(
        &mut self,
        cols: usize,
        visible: usize,
        focused: bool,
        cell: Cell,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        // `mark`: a section with groups and whether they show; its three
        // cells take the click that hides or shows them.
        let mut selected_at = None;
        let mut push = |row: TreeRow, mark: Option<bool>, text: String, count: Option<usize>| {
            let selected = self.selected == row;
            if selected {
                selected_at = Some(rows.len());
            }
            let entity = entity.clone();
            let toggle = entity.clone();
            let id = match row {
                TreeRow::Section(s) => ElementId::NamedInteger("settings-section".into(), s as u64),
                TreeRow::Group(s, g) => {
                    ElementId::NamedInteger("settings-group".into(), (s * 100 + g) as u64)
                }
            };
            let count = count.map(|n| format!(" {n}")).unwrap_or_default();
            let lead = if mark.is_some() { 3 } else { 0 };
            let room = cols.saturating_sub(count.chars().count() + 1 + lead);
            rows.push(
                div()
                    .id(id)
                    .h(px(cell.h))
                    .w(cell.cols(cols))
                    .flex_shrink_0()
                    .flex()
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .text_color(theme.list_text)
                    .when(selected, |d| {
                        d.font_weight(FontWeight::BOLD).map(|d| {
                            if focused {
                                d.bg(theme.list_bg_focused)
                                    .text_color(theme.list_text_focused)
                            } else {
                                d.bg(theme.list_bg_selected)
                            }
                        })
                    })
                    .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                    .on_click(move |_, _, cx| entity.update(cx, |this, cx| this.select(row, cx)))
                    .when_some(mark, |d, open| {
                        let TreeRow::Section(section) = row else {
                            return d;
                        };
                        d.child(
                            div()
                                .id("settings-section-mark")
                                .flex_shrink_0()
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    toggle.update(cx, |this, cx| this.toggle_section(section, cx))
                                })
                                .child(if open { " ▾ " } else { " ▸ " }),
                        )
                    })
                    .child(SharedString::from(fit(&text, room)))
                    .child(
                        div()
                            .text_color(theme.text_secondary)
                            .child(SharedString::from(count)),
                    )
                    .into_any_element(),
            );
        };
        for (s, section) in self.sections().iter().enumerate() {
            let count = self.section_count(s);
            if count == 0 {
                continue;
            }
            let titled = (0..section.groups.len())
                .any(|g| section.groups[g].title.is_some() && self.group_count(s, g) > 0);
            let open = !self.collapsed.contains(&s);
            // A section's own count only while its groups do not show theirs.
            let groups_shown = titled && open;
            let searching = !self.query.is_empty();
            let lead = if titled { "" } else { "   " };
            push(
                TreeRow::Section(s),
                titled.then_some(open),
                format!("{lead}{}", section.title),
                (searching && !groups_shown).then_some(count),
            );
            if titled && open {
                for (g, group) in section.groups.iter().enumerate() {
                    let n = self.group_count(s, g);
                    if let (Some(title), true) = (group.title, n > 0) {
                        push(
                            TreeRow::Group(s, g),
                            None,
                            format!("     {title}"),
                            (!self.query.is_empty()).then_some(n),
                        );
                    }
                }
            }
        }
        let total = rows.len();
        self.tui_extent[TuiBar::List as usize] = (total, visible);
        let scroll = &mut self.tui_tree_scroll;
        // The selected row into view when it changed (the page scrolled).
        if let Some(at) = selected_at {
            scroll.follow(at, total, visible);
        }
        scroll.top = scroll.top.min(total.saturating_sub(visible));
        let top = scroll.top;
        div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .children(rows.into_iter().skip(top).take(visible))
    }

    /// The page: the rows of `tui_lines`, `width` cells wide, `visible` of
    /// them from the page's scroll.
    fn render_tui_content(
        &mut self,
        width: usize,
        visible: usize,
        cell: Cell,
        theme: &Theme,
        m: &Metrics,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lines = self.tui_lines(width);
        let total = lines.len();
        self.tui_extent[TuiBar::Page as usize] = (total, visible);
        self.tui_scroll.top = self.tui_scroll.top.min(total.saturating_sub(visible));
        let top = self.tui_scroll.top;
        // The page scrolled: the listed row whose part is at its top.
        if top != self.tui_seen {
            self.tui_seen = top;
            let starts: Vec<(TreeRow, f32)> = lines
                .iter()
                .enumerate()
                .filter_map(|(i, line)| match line {
                    TuiLine::Section(s) => Some((TreeRow::Section(*s), i as f32)),
                    TuiLine::Group(s, g, _) => Some((TreeRow::Group(*s, *g), i as f32)),
                    _ => None,
                })
                .collect();
            let max = total.saturating_sub(visible);
            if let Some(row) = row_at(&starts, probe(top as f32, max as f32, visible as f32)) {
                self.selected = self.enter(row);
            }
        }
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        let row = || {
            div()
                .h(px(cell.h))
                .w(cell.cols(width))
                .flex()
                .flex_shrink_0()
                .whitespace_nowrap()
        };
        for (i, line) in lines.into_iter().enumerate().skip(top).take(visible) {
            rows.push(match line {
                TuiLine::Blank => row().into_any_element(),
                TuiLine::Section(s) => row()
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(self.sections()[s].title)
                    .into_any_element(),
                TuiLine::Group(_, _, title) => skin::section(
                    cell,
                    width,
                    vec![div()
                        .flex_shrink_0()
                        .text_color(theme.text_primary)
                        .font_weight(FontWeight::BOLD)
                        .child(self.highlighted(&format!(" {title} "), theme))
                        .into_any_element()],
                    theme.border,
                    theme.island_background,
                    *m,
                )
                .into_any_element(),
                TuiLine::Description(text, indent) => row()
                    .pl(cell.cols(2 + if indent { 2 } else { 0 }))
                    .text_color(theme.text_secondary)
                    .child(text)
                    .into_any_element(),
                TuiLine::Item(item) => {
                    // The rows a dropdown's box has under and over its row.
                    let at = i - top;
                    let room = (visible.saturating_sub(at + 1), at + 2);
                    self.render_tui_item(item, width, room, cell, theme, m, cx)
                }
            });
        }
        if rows.is_empty() {
            rows.push(
                row()
                    .text_color(theme.text_tertiary)
                    .child("Nothing matches")
                    .into_any_element(),
            );
        }
        div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .children(rows)
    }

    /// A setting as a row: `● Label ........ value`, the mark when the key is
    /// set in WEEP's file, the leader dots in `text_tertiary`, the value
    /// right-aligned (`[x]`, `[ dark      ▾ ]`, a field). `room` is the rows
    /// under and over the row, for a dropdown's box.
    #[allow(clippy::too_many_arguments)]
    fn render_tui_item(
        &mut self,
        item: &'static Item,
        width: usize,
        room: (usize, usize),
        cell: Cell,
        theme: &Theme,
        m: &Metrics,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let entity = cx.entity();
        let value = self.value_of(item, cx);
        let modified = self.modified(item, cx);
        let indent = if item.indent { 2 } else { 0 };
        let key = item.key;
        let value_cols = TUI_VALUE_COLS.min(width / 2).max(8);
        let keymap = key == "keymap";
        // A check box or drop-down holding the focus (Tab) is filled as a
        // focused row; Enter and Space press it as in the Fleet skin.
        let focused = self.focused_control == Some(key);
        let (control, control_cols): (gpui::AnyElement, usize) = match item.kind {
            Kind::Checkbox => {
                let on = value.as_bool().unwrap_or(false);
                let handle = self.control_stop(key, cx);
                let press = entity.clone();
                (
                    crate::focus_cycle::tui_fill(
                        crate::focus_cycle::stop(
                            div()
                                .text_color(if on {
                                    theme.text_primary
                                } else {
                                    theme.text_secondary
                                })
                                .child(skin::checkbox(on)),
                            &handle,
                            move |_, cx| {
                                press.update(cx, |this, cx| this.set(key, Value::Bool(!on), cx))
                            },
                        ),
                        focused,
                        theme,
                    )
                    .into_any_element(),
                    3,
                )
            }
            Kind::Dropdown(options) => {
                let cols = if keymap {
                    value_cols.saturating_sub(9).max(8)
                } else {
                    value_cols
                };
                let text = fit(&option_label(options, &value), cols - 6);
                let pad = cols - 6 - text.chars().count();
                let open = entity.clone();
                let list = (self.dropdown == Some(key)).then(|| {
                    self.render_tui_options(item, options, &value, cols, room, cell, theme, m, cx)
                });
                let handle = self.control_stop(key, cx);
                let (press, up, down) = (entity.clone(), entity.clone(), entity.clone());
                let drop = div()
                    .id(ElementId::Name(format!("settings-drop-{key}").into()))
                    .relative()
                    .w(cell.cols(cols))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .text_color(theme.dropdown_text)
                    .hover(|s| s.bg(theme.list_bg_hovered))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        open.update(cx, |this, cx| {
                            this.dropdown = match this.dropdown {
                                Some(k) if k == key => None,
                                _ => Some(key),
                            };
                            cx.notify();
                        })
                    })
                    .child(SharedString::from(format!(
                        "[ {text}{} ▾ ]",
                        " ".repeat(pad)
                    )))
                    .children(list);
                // Enter and Space open and close the list, Up and Down set
                // the option before or after, as in the Fleet skin.
                let drop = crate::focus_cycle::stop(drop, &handle, move |_, cx| {
                    press.update(cx, |this, cx| {
                        this.dropdown = match this.dropdown {
                            Some(k) if k == key => None,
                            _ => Some(key),
                        };
                        cx.notify();
                    })
                })
                .key_context(crate::list::context(crate::focus_cycle::STOP))
                .on_action(move |_: &crate::list::Up, _, cx| {
                    up.update(cx, |this, cx| this.step_option(item, options, false, cx))
                })
                .on_action(move |_: &crate::list::Down, _, cx| {
                    down.update(cx, |this, cx| this.step_option(item, options, true, cx))
                });
                (
                    crate::focus_cycle::tui_fill(drop, focused, theme).into_any_element(),
                    cols,
                )
            }
            Kind::Text | Kind::Number => {
                let input = self.field(item, cx);
                // `[›value       ]`: the field between brackets, on
                // `input_bg`; its first cell is the input's `›` mark.
                (
                    div()
                        .w(cell.cols(value_cols))
                        .h(px(cell.h))
                        .flex()
                        .flex_shrink_0()
                        .text_color(theme.text_secondary)
                        .child(div().w(cell.cols(1)).flex_shrink_0().child("["))
                        .child(
                            div()
                                .w(cell.cols(value_cols - 2))
                                .h(px(cell.h))
                                .flex_shrink_0()
                                .child(input),
                        )
                        .child(div().w(cell.cols(1)).flex_shrink_0().child("]"))
                        .into_any_element(),
                    value_cols,
                )
            }
            Kind::Link => (
                div()
                    .id(ElementId::Name(format!("settings-link-{key}").into()))
                    .text_color(theme.link)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.list_bg_hovered))
                    .on_click(self.edit_link(Some(key), cx))
                    .child("Edit in settings.json")
                    .into_any_element(),
                21,
            ),
            // M10: `[ Rust 1.95.0 ▾ ]`, a click opens the selector.
            Kind::Toolchain(kind) => {
                let label = self
                    .toolchain_rows(cx)
                    .into_iter()
                    .find(|r| r.kind == kind)
                    .map(|r| r.label.to_string())
                    .unwrap_or_default();
                let text = fit(&label, value_cols - 6);
                let pad = value_cols - 6 - text.chars().count();
                (
                    div()
                        .id(ElementId::Name(format!("settings-toolchain-{kind}").into()))
                        .w(cell.cols(value_cols))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .text_color(theme.dropdown_text)
                        .hover(|s| s.bg(theme.list_bg_hovered))
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(crate::actions::SelectToolchain), cx)
                        })
                        .child(SharedString::from(format!(
                            "[ {text}{} ▾ ]",
                            " ".repeat(pad)
                        )))
                        .into_any_element(),
                    value_cols,
                )
            }
        };
        let extra = if keymap { 9 } else { 0 };
        let label_cols = Cell::text_cols(item.label);
        let room = width.saturating_sub(2 + indent + 2 + control_cols + extra);
        let label_cols = label_cols.min(room);
        let dots = room - label_cols;
        let label: gpui::AnyElement = if label_cols < Cell::text_cols(item.label) {
            SharedString::from(fit(item.label, label_cols)).into_any_element()
        } else {
            self.highlighted(item.label, theme).into_any_element()
        };
        let toggle = entity.clone();
        let checkbox = matches!(item.kind, Kind::Checkbox);
        let on = value.as_bool().unwrap_or(false);
        let mark = self.tui_mark(item, modified, 2 + indent, cell, theme, cx);
        div()
            .id(ElementId::Name(format!("settings-row-{key}").into()))
            .when(modified, |d| d.on_hover(self.hover_reset(key, false, cx)))
            .h(px(cell.h))
            .w(cell.cols(width))
            .flex()
            .flex_shrink_0()
            .whitespace_nowrap()
            .when(checkbox, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(theme.list_bg_hovered))
                    .on_click(move |_, _, cx| {
                        toggle.update(cx, |this, cx| this.set(key, Value::Bool(!on), cx))
                    })
            })
            .child(mark)
            .child(
                div()
                    .w(cell.cols(label_cols))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_color(theme.text_primary)
                    .child(label),
            )
            .child(
                div()
                    .w(cell.cols(dots + 2))
                    .flex_shrink_0()
                    .text_color(theme.text_tertiary)
                    .child(SharedString::from(if dots > 0 {
                        format!(" {} ", ".".repeat(dots))
                    } else {
                        String::new()
                    })),
            )
            .child(control)
            .when(keymap, |d| {
                d.child(div().w(cell.cols(1)).flex_shrink_0()).child(
                    skin::button("settings-edit-keymap", "Edit", false, theme, cell).on_click(
                        |_, window, cx| window.dispatch_action(Box::new(EditKeymapFile), cx),
                    ),
                )
            })
            .into_any_element()
    }

    /// A row's first cells in the tui skin: `●` in `settings_modified` on a
    /// modified row, which turns into the reset button `↩` in
    /// `text_primary` while the row is under the pointer or the button has
    /// the focus (filled then, as a focused stop); a click or Enter resets.
    fn tui_mark(
        &mut self,
        item: &'static Item,
        modified: bool,
        cols: usize,
        cell: Cell,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let place = div().w(cell.cols(cols)).flex_shrink_0();
        if !modified {
            return place.into_any_element();
        }
        let key = item.key;
        let handle = self
            .reset_focus
            .entry(key)
            .or_insert_with(|| cx.focus_handle())
            .clone();
        self.page_stops.push(handle.clone());
        let shown = self.reset_shown(key);
        let focused = self.focused_reset == Some(key);
        let (click, press) = (cx.entity(), cx.entity());
        let mark = place
            .id(ElementId::Name(format!("settings-reset-{key}").into()))
            .on_hover(self.hover_reset(key, true, cx))
            .map(|d| {
                if shown {
                    d.text_color(theme.text_primary)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.list_bg_hovered))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            click.update(cx, |this, cx| this.reset(item, cx))
                        })
                        .tooltip(crate::tooltip::Tooltip::text(self.reset_tooltip(item, cx)))
                        .child("↩")
                } else {
                    d.text_color(theme.settings_modified).child("●")
                }
            });
        let mark = crate::focus_cycle::stop(mark, &handle, move |window, cx| {
            press.update(cx, |this, cx| this.reset_by_key(item, window, cx))
        });
        crate::focus_cycle::tui_fill(mark, focused, theme).into_any_element()
    }

    /// The open dropdown's options as a box under its control (over it
    /// when the page has no room below and more above), the chosen one
    /// filled.
    #[allow(clippy::too_many_arguments)]
    fn render_tui_options(
        &self,
        item: &'static Item,
        options: &'static [(&'static str, &'static str)],
        value: &Value,
        cols: usize,
        room: (usize, usize),
        cell: Cell,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let key = item.key;
        let entity = cx.entity();
        let close = entity.clone();
        let rows = options.iter().enumerate().map(|(ix, (json, label))| {
            let chosen = serde_json::from_str::<Value>(json)
                .map(|v| values_equal(&v, value))
                .unwrap_or(false);
            let entity = entity.clone();
            let json = *json;
            div()
                .id(ElementId::NamedInteger("settings-option".into(), ix as u64))
                .h(px(cell.h))
                .flex_shrink_0()
                .pl(cell.cols(1))
                .cursor_pointer()
                .whitespace_nowrap()
                .text_color(theme.popup_text)
                .when(chosen, |d| {
                    d.bg(theme.list_bg_focused)
                        .text_color(theme.list_text_focused)
                })
                .when(!chosen, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    entity.update(cx, |this, cx| {
                        if let Ok(v) = serde_json::from_str::<Value>(json) {
                            this.set(key, v, cx);
                        }
                        this.dropdown = None;
                        cx.notify();
                    })
                })
                .child(SharedString::from(fit(label, cols.saturating_sub(4))))
        });
        let body = div().flex().flex_col().children(rows).into_any_element();
        let height = options.len() + 2;
        let (below, above) = room;
        let top = if height > below && above > below {
            -cell.rows(height)
        } else {
            px(cell.h)
        };
        deferred(
            div()
                .id("settings-dropdown")
                .occlude()
                .absolute()
                .top(top)
                .left_0()
                .on_mouse_down_out(move |_, _, cx| {
                    close.update(cx, |this, cx| {
                        this.dropdown = None;
                        cx.notify();
                    })
                })
                .child(skin::boxed(
                    cell,
                    cols,
                    height,
                    Vec::new(),
                    Vec::new(),
                    body,
                    theme.popup_bg,
                    theme.popup_border,
                    theme,
                    *m,
                )),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyboard_reset_hands_the_focus_to_the_stop_after_the_button() {
        // search, list, [reset, field], [reset of a link row], check box
        let stops = [
            "search",
            "list",
            "reset-a",
            "field-a",
            "reset-link",
            "box-c",
        ];
        // A row with a control: its control.
        assert_eq!(after_stop(&stops, &"reset-a"), Some(&"field-a"));
        // A link row (no stop of its own): the next row's stop.
        assert_eq!(after_stop(&stops, &"reset-link"), Some(&"box-c"));
        // The last stop goes around to the first.
        assert_eq!(after_stop(&stops, &"box-c"), Some(&"search"));
        assert_eq!(after_stop(&stops, &"gone"), None);
        assert_eq!(after_stop(&["reset"], &"reset"), None);
    }

    #[test]
    fn a_search_finds_a_label_or_its_groups_title() {
        assert!(found("", "Anything", None));
        assert!(found("SAVE", "Reformat code on save", Some("Editor")));
        assert!(found("reformat", "Prettier", Some("On reformat")));
        assert!(!found("reformat", "Font size", Some("Font")));
        assert!(!found("reformat", "Font size", None));
    }

    #[test]
    fn the_selected_row_follows_the_page() {
        let starts = [
            (TreeRow::Section(0), 0.),
            (TreeRow::Group(0, 1), 120.),
            (TreeRow::Section(1), 300.),
        ];
        assert_eq!(row_at(&starts, 0.), Some(TreeRow::Section(0)));
        assert_eq!(row_at(&starts, 119.), Some(TreeRow::Section(0)));
        assert_eq!(row_at(&starts, 120.), Some(TreeRow::Group(0, 1)));
        assert_eq!(row_at(&starts, 900.), Some(TreeRow::Section(1)));
        // Above the first (a search hid the page's start): the first.
        assert_eq!(row_at(&starts[1..], 0.), Some(TreeRow::Group(0, 1)));
        assert_eq!(row_at(&[], 0.), None);
    }

    #[test]
    fn the_list_shows_while_the_column_is_whole() {
        assert!(list_fits(0., 6., 720.));
        assert!(list_fits(1200., 6., 720.));
        assert!(list_fits(732., 6., 720.));
        assert!(!list_fits(731., 6., 720.));
        assert!(!list_fits(528., 6., 720.));
    }

    #[test]
    fn a_collapsed_section_opens_when_the_page_comes_into_it() {
        let group = TreeRow::Group(2, 1);
        // Open already: the row as it is.
        assert_eq!(entered(group, Some(1), false), (group, false));
        assert_eq!(entered(group, Some(2), false), (group, false));
        // Collapsed, the page coming from another section: opened.
        assert_eq!(entered(group, Some(1), true), (group, true));
        assert_eq!(entered(group, None, true), (group, true));
        // Collapsed while the page is in it: it stays, and is the row.
        assert_eq!(entered(group, Some(2), true), (TreeRow::Section(2), false));
    }

    #[test]
    fn the_page_end_is_read_down_the_view() {
        // A page 1000 long in a view of 400: the top until the last 400.
        assert_eq!(probe(0., 600., 400.), 0.);
        assert_eq!(probe(200., 600., 400.), 200.);
        assert_eq!(probe(400., 600., 400.), 600.);
        // At the end, the page's end: past every row's start.
        assert_eq!(probe(600., 600., 400.), 1000.);
        // A page scrolling less than a view: over all of its scroll.
        assert_eq!(probe(0., 100., 400.), 0.);
        assert_eq!(probe(100., 100., 400.), 500.);
        // Not laid out yet, or nothing to scroll.
        assert_eq!(probe(0., 0., 0.), 0.);
    }

    #[test]
    fn the_workspace_name_gives_way_to_the_field() {
        // " Global " and " Plugins" (16) and the name's padding (2).
        assert_eq!(tui_name_cols(120, 18), 20);
        // A 50-cell pane: 50 - 3 - 18 - 12 = 17 for the name.
        assert_eq!(tui_name_cols(50, 18), 17);
        assert_eq!(tui_name_cols(20, 18), 4);
    }
}
