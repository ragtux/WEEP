//! The Query Output tool (the databases pack, step 5; `docs/roadmap.md`):
//! what the SQL console's runs gave. One panel tool, made by the first run
//! (rule 4: not offered before), with a strip of tabs of its own: the
//! **Log**, and a tab per result shown.
//!
//! - **The log** is `weep_db::log`'s entries as the workspace hands them
//!   over ([`LogEntry`]): the time, the statement's line
//!   (`connection> statement`), what it gave in words, the server's
//!   notices under it. An entry that failed is in the error colour, and
//!   where the database said where in the file, a click (or Enter) on the
//!   entry goes there ([`OutputEvent::OpenAt`]). The text is not selected
//!   by the pointer (the Run tool's output is not either): an entry is
//!   selected whole and copied with Ctrl+C or its menu, which also copies
//!   the whole log and clears it. A long line is cut at the tool's edge;
//!   the entry's tooltip and its copy have all of it. The log follows its
//!   end until an entry is selected.
//! - **A result tab** hosts a `DataGrid` (`data_grid.rs`). The next run
//!   that gives rows is shown in the first tab that is not pinned
//!   ([`reused`], tested); the pin on a tab keeps it, so the next result
//!   opens another. A tab's cross closes it.
//!
//! A result's grid edits (step 7, `data_grid.rs`); while it holds pending
//! changes its tab says how many, is kept like a pinned one (the next
//! result opens another tab), and its cross asks first
//! ([`PendingEvent::AskClose`], answered by `workspace/grid_edits.rs`).
//!
//! Fleet has no such tool. The words, the icon, the panel and the tab
//! strip are WEEP's own (estimates, `docs/fleet-probe.md`): the strip is
//! the Breakpoints header's row with chips in the file tree's wash, the
//! log's text the Run tool's (the terminal's font and line).

use crate::actions::QueryOutputCopy;
use crate::assets::icon;
use crate::data_grid::{DataGrid, GridEvent};
use crate::database_store::{ConnectionId, RequestId};
use crate::empty_state::EmptyState;
use crate::git_tool::tui_list;
use crate::menu::MenuEntry;
use crate::rust_tools::{ToolEvent, ToolShell};
use crate::scrollbar::scrollbar;
use crate::settings::AppSettings;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use crate::tooltip::Tooltip;
use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, App, ClipboardItem, Context, ElementId, Entity,
    EntityId, EventEmitter, FocusHandle, Focusable, Global, Hsla, KeyBinding, MouseButton,
    MouseDownEvent, Pixels, Point, Render, SharedString, Subscription, UniformListScrollHandle,
    Window,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

/// One entry of the log, in the words it is shown in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogEntry {
    /// `HH:MM:SS.mmm`.
    pub time: String,
    /// `connection> statement`, for a statement.
    pub heading: Option<String>,
    /// What happened, a line each.
    pub lines: Vec<String>,
    /// The server's notices, a line each.
    pub notices: Vec<String>,
    pub failed: bool,
    /// Where in which file the error points (a char offset).
    pub target: Option<(PathBuf, usize)>,
}

/// How a painted line of the log is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineTone {
    /// The statement's line.
    Heading,
    Words,
    Error,
    Notice,
}

/// One painted line: the time before an entry's first, nothing before the
/// others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub entry: usize,
    pub time: Option<String>,
    pub text: String,
    pub tone: LineTone,
}

/// The log's entries as the lines painted, in order.
pub fn log_lines(entries: &[LogEntry]) -> Vec<LogLine> {
    let mut out = Vec::new();
    for (ix, entry) in entries.iter().enumerate() {
        let mut first = true;
        let mut push = |text: &str, tone: LineTone| {
            out.push(LogLine {
                entry: ix,
                time: std::mem::take(&mut first).then(|| entry.time.clone()),
                text: text.to_string(),
                tone,
            });
        };
        if let Some(heading) = &entry.heading {
            push(heading, LineTone::Heading);
        }
        let tone = if entry.failed {
            LineTone::Error
        } else {
            LineTone::Words
        };
        for line in entry.lines.iter().flat_map(|l| l.lines()) {
            push(line, tone);
        }
        for line in entry.notices.iter().flat_map(|l| l.lines()) {
            push(line, LineTone::Notice);
        }
    }
    out
}

/// An entry as text, for the clipboard: the time before its first line.
pub fn entry_text(entry: &LogEntry) -> String {
    let mut lines: Vec<&str> = Vec::new();
    lines.extend(entry.heading.as_deref());
    lines.extend(entry.lines.iter().map(String::as_str));
    lines.extend(entry.notices.iter().map(String::as_str));
    format!("{} {}", entry.time, lines.join("\n"))
}

/// The whole log as text.
pub fn log_text(entries: &[LogEntry]) -> String {
    let texts: Vec<String> = entries.iter().map(entry_text).collect();
    texts.join("\n")
}

/// The result tab the next result is shown in: the first that is not
/// pinned (`pinned` is the tabs' pins in order); none makes a new tab.
pub fn reused(pinned: &[bool]) -> Option<usize> {
    pinned.iter().position(|pinned| !pinned)
}

/// The most chars of a result tab's title.
pub const TITLE_CHARS: usize = 24;

/// A result tab's title: the statement's first line, cut short.
pub fn result_title(sql: &str) -> String {
    weep_db::log::first_line(sql, TITLE_CHARS)
}

/// A result's tab.
pub struct ResultTab {
    pub grid: Entity<DataGrid>,
    pub title: SharedString,
    pub pinned: bool,
}

/// A result tab's title with its count of pending changes.
pub fn tab_title(title: &str, pending: usize) -> String {
    match pending {
        0 => title.to_string(),
        n => format!("{title} ({n})"),
    }
}

/// The tab the next result takes: the first neither pinned nor holding
/// pending changes.
pub fn reused_with(pinned: &[bool], pending: &[usize]) -> Option<usize> {
    let held: Vec<bool> = pinned
        .iter()
        .enumerate()
        .map(|(ix, pinned)| *pinned || pending.get(ix).is_some_and(|n| *n > 0))
        .collect();
    reused(&held)
}

/// What a result's grid edits, for the workspace (`workspace/grid_edits.rs`):
/// the connection and the statement it came from.
#[derive(Clone, Debug)]
pub struct EditSource {
    pub connection: ConnectionId,
    pub sql: String,
    /// The catalog the target was found in (its address), so a catalog
    /// read again finds it again.
    pub catalog: usize,
}

/// What the tool asks of the workspace about a grid's pending changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingEvent {
    /// The cross of a tab whose grid holds pending changes.
    AskClose { tab: usize, count: usize },
}

/// What the tool asks of the workspace beside a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputEvent {
    /// Go to this char of this file (an error's place).
    OpenAt { path: PathBuf, offset: usize },
    /// A result tab was closed: its grid, by entity.
    Closed(EntityId),
    /// The log's rows were all removed.
    Cleared,
}

struct KeysBound;
impl Global for KeysBound {}

fn bind_keys_once(cx: &mut App) {
    if cx.has_global::<KeysBound>() {
        return;
    }
    cx.set_global(KeysBound);
    let c = Some("QueryOutput");
    let copy = if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    };
    cx.bind_keys([KeyBinding::new(copy, QueryOutputCopy, c)]);
}

pub struct QueryOutput {
    shell: ToolShell,
    entries: Vec<LogEntry>,
    tabs: Vec<ResultTab>,
    /// The result tab shown; none is the log.
    active: Option<usize>,
    /// The selected entry of the log.
    selected: Option<usize>,
    /// Bring the log's end (or the selected entry) into view at the next
    /// frame.
    reveal: bool,
    scroll: UniformListScrollHandle,
    tui_scroll: RowScroll,
    /// What the strip says at its right end: an open or failed transaction.
    status: Option<(SharedString, bool)>,
    /// Pending changes per result grid (step 7).
    pending: HashMap<EntityId, usize>,
    /// What each result grid edits, and the submits out, by request.
    pub(crate) sources: HashMap<EntityId, EditSource>,
    pub(crate) submits: HashMap<RequestId, EntityId>,
    /// The user said yes to closing the window with changes pending.
    pub(crate) close_confirmed: bool,
    _grids: HashMap<EntityId, Subscription>,
}

impl EventEmitter<ToolEvent> for QueryOutput {}
impl EventEmitter<OutputEvent> for QueryOutput {}
impl EventEmitter<PendingEvent> for QueryOutput {}

impl Focusable for QueryOutput {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.active.and_then(|ix| self.tabs.get(ix)) {
            Some(tab) => tab.grid.read(cx).focus_handle(cx),
            None => self.shell.focus_handle(),
        }
    }
}

impl QueryOutput {
    pub fn new(cx: &mut Context<Self>) -> Self {
        bind_keys_once(cx);
        QueryOutput {
            shell: ToolShell::new(cx),
            entries: Vec::new(),
            tabs: Vec::new(),
            active: None,
            selected: None,
            reveal: false,
            scroll: UniformListScrollHandle::new(),
            tui_scroll: RowScroll::default(),
            status: None,
            pending: HashMap::new(),
            sources: HashMap::new(),
            submits: HashMap::new(),
            close_confirmed: false,
            _grids: HashMap::new(),
        }
    }

    /// A grid's count of pending changes, as it says.
    pub fn pending_of(&self, grid: EntityId) -> usize {
        self.pending.get(&grid).copied().unwrap_or(0)
    }

    /// Every result tab's count of pending changes, by title.
    pub fn pending_tabs(&self) -> Vec<(String, usize)> {
        self.tabs
            .iter()
            .map(|tab| (tab.title.to_string(), self.pending_of(tab.grid.entity_id())))
            .filter(|(_, n)| *n > 0)
            .collect()
    }

    /// Closes a tab without asking (the answer to
    /// [`PendingEvent::AskClose`]).
    pub fn close_tab_now(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.close_tab(ix, cx);
    }

    /// The focus, the tui grid and the tui scroll bars (`rust_tools.rs`).
    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    /// Adds an entry at the log's end. The most entries kept are
    /// `weep_db::log::LIMIT`.
    pub fn push(&mut self, entry: LogEntry, cx: &mut Context<Self>) {
        self.entries.push(entry);
        if self.entries.len() > weep_db::log::LIMIT {
            self.entries.remove(0);
            self.selected = self.selected.and_then(|ix| ix.checked_sub(1));
        }
        self.reveal = true;
        cx.notify();
    }

    /// The transaction's line at the strip's right end; `bad` for a failed
    /// one.
    pub fn set_status(&mut self, status: Option<(SharedString, bool)>, cx: &mut Context<Self>) {
        if self.status != status {
            self.status = status;
            cx.notify();
        }
    }

    /// The grid the next result is shown in, where a tab is free: one with
    /// pending changes is kept as a pinned one is.
    pub fn free_grid(&self) -> Option<Entity<DataGrid>> {
        let pinned: Vec<bool> = self.tabs.iter().map(|tab| tab.pinned).collect();
        let pending: Vec<usize> = self
            .tabs
            .iter()
            .map(|tab| self.pending_of(tab.grid.entity_id()))
            .collect();
        reused_with(&pinned, &pending).map(|ix| self.tabs[ix].grid.clone())
    }

    /// Shows `grid` under `title`: its tab where it has one, else a new
    /// one. With `focus`, the tab is brought to the front.
    pub fn show_result(
        &mut self,
        grid: Entity<DataGrid>,
        title: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let title = title.into();
        let ix = match self.tabs.iter().position(|tab| tab.grid == grid) {
            Some(ix) => {
                self.tabs[ix].title = title;
                ix
            }
            None => {
                let id = grid.entity_id();
                let sub = cx.subscribe(&grid, move |this, _, event: &GridEvent, cx| {
                    if let GridEvent::Pending(count) = event {
                        this.pending.insert(id, *count);
                        cx.notify();
                    }
                });
                self._grids.insert(id, sub);
                self.tabs.push(ResultTab {
                    grid,
                    title,
                    pinned: false,
                });
                self.tabs.len() - 1
            }
        };
        self.active = Some(ix);
        cx.notify();
    }

    /// A result tab's grid, by its entity.
    pub fn grid_of(&self, id: EntityId) -> Option<Entity<DataGrid>> {
        let tab = self.tabs.iter().find(|tab| tab.grid.entity_id() == id)?;
        Some(tab.grid.clone())
    }

    /// Shows the log.
    pub fn show_log(&mut self, cx: &mut Context<Self>) {
        self.active = None;
        self.reveal = true;
        cx.notify();
    }

    /// A tab's cross: one whose grid holds pending changes asks first.
    fn ask_close_tab(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(ix) else { return };
        let count = self.pending_of(tab.grid.entity_id());
        if count > 0 {
            cx.emit(PendingEvent::AskClose { tab: ix, count });
        } else {
            self.close_tab(ix, cx);
        }
    }

    fn close_tab(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(ix);
        let id = tab.grid.entity_id();
        self.pending.remove(&id);
        self.sources.remove(&id);
        self.submits.retain(|_, grid| *grid != id);
        self._grids.remove(&id);
        self.active = match self.active {
            Some(active) if active == ix => None,
            Some(active) if active > ix => Some(active - 1),
            other => other,
        };
        cx.emit(OutputEvent::Closed(tab.grid.entity_id()));
        cx.notify();
    }

    fn toggle_pin(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get_mut(ix) {
            tab.pinned = !tab.pinned;
            cx.notify();
        }
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.entries.len() {
            self.selected = Some(ix);
            self.reveal = true;
            cx.notify();
        }
    }

    /// Goes to the place an entry's error points at.
    fn open(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some((path, offset)) = self.entries.get(ix).and_then(|e| e.target.clone()) {
            cx.emit(OutputEvent::OpenAt { path, offset });
        }
    }

    fn copy(&mut self, _: &QueryOutputCopy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self.selected.and_then(|ix| self.entries.get(ix)) {
            cx.write_to_clipboard(ClipboardItem::new_string(entry_text(entry)));
        }
    }

    fn click(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.focus_handle().focus(window, cx);
        self.select(ix, cx);
        self.open(ix, cx);
    }

    fn entry_menu(&mut self, ix: Option<usize>, at: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(ix) = ix {
            self.select(ix, cx);
        }
        let entity = cx.entity();
        let mut entries = Vec::new();
        if let Some(text) = ix.and_then(|ix| self.entries.get(ix)).map(entry_text) {
            entries.push(MenuEntry::custom("Copy", move |_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            }));
        }
        let all = log_text(&self.entries);
        entries.push(MenuEntry::custom("Copy All", move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(all.clone()));
        }));
        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::custom("Clear", move |_, cx| {
            entity.update(cx, |this, cx| {
                this.entries.clear();
                this.selected = None;
                cx.emit(OutputEvent::Cleared);
                cx.notify();
            });
        }));
        cx.emit(ToolEvent::menu(at, entries));
    }
}

/// The tool before anything ran (it is made by the first run, so this
/// shows only once its log was cleared).
fn nothing() -> EmptyState {
    EmptyState {
        icon: "weep/console",
        glyph: "⌸",
        title: "Query Output",
        description: "Run a statement of a .sql file to see what it gave here",
        button: None,
    }
}

fn tone_color(tone: LineTone, theme: &Theme) -> Hsla {
    match tone {
        LineTone::Heading => theme.text_primary,
        LineTone::Words => theme.text_secondary,
        LineTone::Error => theme.text_dangerous,
        LineTone::Notice => theme.text_tertiary,
    }
}

impl crate::list::ListKeys for QueryOutput {
    fn list_len(&mut self, _: &mut Context<Self>) -> usize {
        self.entries.len()
    }
    fn list_cursor(&mut self, _: &mut Context<Self>) -> Option<usize> {
        self.selected
    }
    fn list_set_cursor(&mut self, ix: usize, _: &mut Window, cx: &mut Context<Self>) {
        self.select(ix, cx);
    }
    fn list_confirm(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected {
            self.open(ix, cx);
        }
    }
    fn list_context_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.shell.anchor.at(window.mouse_position());
        self.entry_menu(self.selected, at, cx);
    }
}

impl Render for QueryOutput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = crate::list::keys(self.shell.list_root("QueryOutput", cx), cx)
            .on_action(cx.listener(Self::copy));
        if self.active.is_some_and(|ix| ix >= self.tabs.len()) {
            self.active = None;
        }
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(window, cx)
        } else {
            self.render_fleet(window, cx)
        };
        root.child(body)
    }
}

impl QueryOutput {
    fn render_fleet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let entity = cx.entity();
        let focused = self.shell.focus_handle().is_focused(window);
        let chip = |id: ElementId, selected: bool| {
            div()
                .id(id)
                .h(px(m.tree_row_height - 2. * m.tree_row_inset))
                .flex_shrink_0()
                .px(px(m.debug_section_pad_x))
                .flex()
                .items_center()
                .gap(px(m.tree_icon_gap))
                .rounded(px(m.tree_row_radius))
                .cursor_pointer()
                .whitespace_nowrap()
                .text_color(if selected {
                    theme.text_primary
                } else {
                    theme.text_secondary
                })
                .when(selected, |d| d.bg(theme.list_bg_selected))
                .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
        };
        let small = |id: ElementId, path: &'static str, tip: &'static str, on: bool| {
            div()
                .id(id)
                .size(px(m.icon_size))
                .flex_shrink_0()
                .rounded(px(m.button_radius))
                .hover(|s| s.bg(theme.ghost_hovered))
                .tooltip(Tooltip::text(tip))
                .child(icon(
                    path,
                    m.icon_size,
                    if on {
                        theme.icon_primary
                    } else {
                        theme.icon_secondary
                    },
                ))
        };
        let mut strip = div()
            .flex_shrink_0()
            .h(px(m.breakpoints_header))
            .mt(px(m.breakpoints_top))
            .mx(px(m.panel_pad_x))
            .flex()
            .items_center()
            .gap(px(m.tree_icon_gap))
            .overflow_hidden()
            .child(
                chip("query-output-log".into(), self.active.is_none())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_log(cx);
                        this.shell.focus_handle().focus(window, cx);
                    }))
                    .child("Log"),
            );
        for (ix, tab) in self.tabs.iter().enumerate() {
            let named = |name: &'static str| ElementId::NamedInteger(name.into(), ix as u64);
            let pin_tip = if tab.pinned {
                "Unpin"
            } else {
                "Pin: the next result opens another tab"
            };
            strip = strip.child(
                chip(named("query-output-tab"), self.active == Some(ix))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.active = Some(ix);
                        let handle = this.focus_handle(cx);
                        handle.focus(window, cx);
                        cx.notify();
                    }))
                    .child(SharedString::from(tab_title(
                        &tab.title,
                        self.pending_of(tab.grid.entity_id()),
                    )))
                    .child(
                        small(
                            named("query-output-pin"),
                            "expui/general/pin",
                            pin_tip,
                            tab.pinned,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_pin(ix, cx);
                        })),
                    )
                    .child(
                        small(
                            named("query-output-close"),
                            "expui/general/closeSmall",
                            "Close",
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.ask_close_tab(ix, cx);
                        })),
                    ),
            );
        }
        strip = strip.child(div().flex_1());
        if let Some((text, bad)) = &self.status {
            strip = strip.child(
                div()
                    .flex_shrink_0()
                    .pr(px(m.debug_section_pad_x))
                    .whitespace_nowrap()
                    .text_color(if *bad {
                        theme.text_dangerous
                    } else {
                        theme.text_secondary
                    })
                    .child(text.clone()),
            );
        }
        let body: AnyElement = match self.active.and_then(|ix| self.tabs.get(ix)) {
            Some(tab) => div()
                .flex_1()
                .min_h_0()
                .child(tab.grid.clone())
                .into_any_element(),
            None if self.entries.is_empty() => div()
                .flex_1()
                .min_h_0()
                .child(self.shell.empty(nothing(), cx))
                .into_any_element(),
            None => {
                let (font_size, line_height) =
                    m.terminal_text(&cx.global::<AppSettings>().settings);
                let lines = Rc::new(log_lines(&self.entries));
                if std::mem::take(&mut self.reveal) {
                    let to = match self.selected {
                        Some(entry) => lines.iter().position(|line| line.entry == entry),
                        None => lines.len().checked_sub(1),
                    };
                    if let Some(to) = to {
                        self.scroll
                            .scroll_to_item(to, gpui::ScrollStrategy::Nearest);
                    }
                }
                let entries = Rc::new(self.entries.clone());
                let anchor = self.shell.anchor.clone();
                let selected = self.selected;
                let row_theme = theme.clone();
                let rows = lines.clone();
                let menu = entity.clone();
                let list = uniform_list("query-output-lines", lines.len(), move |range, _, _| {
                    range
                        .map(|ix| {
                            let line = &rows[ix];
                            let entry = line.entry;
                            let chosen = selected == Some(entry);
                            let goes = entries[entry].target.is_some();
                            let (click, menu) = (entity.clone(), entity.clone());
                            div()
                                .id(ElementId::NamedInteger(
                                    "query-output-line".into(),
                                    ix as u64,
                                ))
                                .h(px(line_height))
                                .w_full()
                                .px(px(m.run_tool_pad_x))
                                .flex()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .when(goes, |d| d.cursor_pointer())
                                .when(chosen && focused, |d| d.bg(row_theme.list_bg_focused))
                                .when(chosen && !focused, |d| d.bg(row_theme.list_bg_selected))
                                .when(line.text.chars().count() > LONG_LINE, |d| {
                                    d.tooltip(Tooltip::text(line.text.clone()))
                                })
                                .on_click(move |_, window, cx| {
                                    click.update(cx, |this, cx| this.click(entry, window, cx));
                                })
                                .on_mouse_down(
                                    MouseButton::Right,
                                    move |e: &MouseDownEvent, window, cx| {
                                        let at = e.position;
                                        menu.update(cx, |this, cx| {
                                            this.shell.focus_handle().focus(window, cx);
                                            this.entry_menu(Some(entry), at, cx)
                                        });
                                    },
                                )
                                .when(chosen, |d| d.child(anchor.child()))
                                .child(
                                    div()
                                        .w(px(TIME_COLUMNS * font_size * 0.6))
                                        .flex_shrink_0()
                                        .text_color(row_theme.text_tertiary)
                                        .child(SharedString::from(
                                            line.time.clone().unwrap_or_default(),
                                        )),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .truncate()
                                        .text_color(tone_color(line.tone, &row_theme))
                                        .child(SharedString::from(line.text.clone())),
                                )
                                .into_any_element()
                        })
                        .collect()
                })
                .track_scroll(&self.scroll)
                .size_full();
                let base = self.scroll.0.borrow().base_handle.clone();
                div()
                    .id("query-output-log-body")
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .font_family(theme.mono_font.clone())
                    .text_size(px(font_size))
                    .line_height(px(line_height))
                    .on_mouse_down(MouseButton::Right, move |e: &MouseDownEvent, _, cx| {
                        let at = e.position;
                        menu.update(cx, |this, cx| this.entry_menu(None, at, cx));
                    })
                    .child(list)
                    .child(scrollbar(
                        "query-output-scrollbar",
                        &base,
                        m.scrollbar_thumb,
                        &theme,
                        &m,
                    ))
                    .into_any_element()
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(strip)
            .child(body)
            .into_any_element()
    }

    /// The tool in the tui skin: a row of the tabs (`Log`, then each
    /// result's title with `*` where pinned and `×` to close; the shown one
    /// in the primary colour), the transaction's words at its right end,
    /// then the log on whole rows or the result's grid.
    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let cell = Cell::current(cx);
        let (cols, grid_rows) = self.shell.tui_grid();
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        let m = *cx.global::<Metrics>();
        let within = self.shell.focus_handle().contains_focused(window, cx);
        let gap = || div().w(px(cell.w)).flex_shrink_0();
        let label = |selected: bool| {
            div()
                .flex_shrink_0()
                .cursor_pointer()
                .text_color(if selected {
                    theme.text_primary
                } else {
                    theme.text_secondary
                })
                .hover(|s| s.bg(theme.list_bg_hovered))
        };
        // The shown tab's title: filled as a selected tab is (rule 4).
        let shown = |selected: bool| {
            label(selected).when(selected, |d| {
                d.bg(if within {
                    theme.tab_bg_selected_focused
                } else {
                    theme.tab_bg_selected
                })
                .text_color(theme.tab_text_selected)
            })
        };
        let mut strip = div()
            .h(px(cell.h))
            .w(cell.cols(cols))
            .flex_shrink_0()
            .flex()
            .whitespace_nowrap()
            .overflow_hidden()
            .child(gap())
            .child(
                shown(self.active.is_none())
                    .id("query-output-log")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_log(cx);
                        this.shell.focus_handle().focus(window, cx);
                    }))
                    .child("Log"),
            );
        for (ix, tab) in self.tabs.iter().enumerate() {
            let named = |name: &'static str| ElementId::NamedInteger(name.into(), ix as u64);
            strip = strip
                .child(gap())
                // Lines are geometry (rule 2): a painted `│`, not the glyph.
                .child(skin::vrule(cell, 1, theme.separator, m))
                .child(gap())
                .child(
                    shown(self.active == Some(ix))
                        .id(named("query-output-tab"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.active = Some(ix);
                            let handle = this.focus_handle(cx);
                            handle.focus(window, cx);
                            cx.notify();
                        }))
                        .child(SharedString::from(tab_title(
                            &tab.title,
                            self.pending_of(tab.grid.entity_id()),
                        ))),
                )
                .child(gap())
                .child(
                    label(tab.pinned)
                        .id(named("query-output-pin"))
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_pin(ix, cx)))
                        .child(if tab.pinned { "*" } else { "·" }),
                )
                .child(gap())
                .child(
                    label(false)
                        .id(named("query-output-close"))
                        .on_click(cx.listener(move |this, _, _, cx| this.ask_close_tab(ix, cx)))
                        .child("×"),
                );
        }
        strip = strip.child(div().flex_1());
        if let Some((text, bad)) = &self.status {
            strip = strip
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(if *bad {
                            theme.text_dangerous
                        } else {
                            theme.text_secondary
                        })
                        .child(text.clone()),
                )
                .child(gap());
        }
        let visible = grid_rows.saturating_sub(1);
        let body: AnyElement = match self.active.and_then(|ix| self.tabs.get(ix)) {
            Some(tab) => div()
                .w(cell.cols(cols))
                .h(cell.rows(visible))
                .child(tab.grid.clone())
                .into_any_element(),
            None if self.entries.is_empty() => div()
                .w(cell.cols(cols))
                .h(cell.rows(visible))
                .child(self.shell.empty(nothing(), cx))
                .into_any_element(),
            None => {
                let lines = log_lines(&self.entries);
                let total = lines.len();
                if std::mem::take(&mut self.reveal) {
                    let to = match self.selected {
                        Some(entry) => lines.iter().position(|line| line.entry == entry),
                        None => total.checked_sub(1),
                    };
                    crate::file_tree::reveal_rows(&mut self.tui_scroll, to, total, visible);
                }
                self.tui_scroll.top = self.tui_scroll.top.min(total.saturating_sub(visible));
                let top = self.tui_scroll.top;
                let anchor = self.shell.anchor.clone();
                let time_cols = TIME_COLUMNS as usize;
                let children: Vec<AnyElement> = lines
                    .iter()
                    .enumerate()
                    .skip(top)
                    .take(visible)
                    .map(|(ix, line)| {
                        let entry = line.entry;
                        let chosen = self.selected == Some(entry);
                        let (click, menu) = (entity.clone(), entity.clone());
                        let room = cols.saturating_sub(time_cols + 2);
                        div()
                            .id(ElementId::NamedInteger(
                                "query-output-line".into(),
                                (ix - top) as u64,
                            ))
                            .h(px(cell.h))
                            .w(cell.cols(cols))
                            .flex_shrink_0()
                            .flex()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .when(chosen && focused, |d| d.bg(theme.list_bg_focused))
                            .when(chosen && !focused, |d| d.bg(theme.list_bg_selected))
                            .on_click(move |_, window, cx| {
                                click.update(cx, |this, cx| this.click(entry, window, cx));
                            })
                            .on_mouse_down(
                                MouseButton::Right,
                                move |e: &MouseDownEvent, window, cx| {
                                    let at = e.position;
                                    menu.update(cx, |this, cx| {
                                        this.shell.focus_handle().focus(window, cx);
                                        this.entry_menu(Some(entry), at, cx)
                                    });
                                },
                            )
                            .when(chosen, |d| d.child(anchor.child()))
                            .child(gap())
                            .child(
                                div()
                                    .w(cell.cols(time_cols))
                                    .flex_shrink_0()
                                    .text_color(theme.text_tertiary)
                                    .child(SharedString::from(
                                        line.time.clone().unwrap_or_default(),
                                    )),
                            )
                            .child(
                                div()
                                    .text_color(tone_color(line.tone, &theme))
                                    .child(SharedString::from(skin::fit_text(&line.text, room))),
                            )
                            .into_any_element()
                    })
                    .collect();
                tui_list(
                    "query-output-list",
                    &entity,
                    |this: &mut QueryOutput| &mut this.tui_scroll,
                    top,
                    total,
                    cols,
                    visible,
                    div()
                        .flex()
                        .flex_col()
                        .children(children)
                        .into_any_element(),
                    cell,
                    &self.shell.tui_bars(),
                )
                .into_any_element()
            }
        };
        div()
            .flex()
            .flex_col()
            .child(strip)
            .child(body)
            .into_any_element()
    }
}

/// The time's column in the log, in the mono font's chars: `HH:MM:SS.mmm`
/// and a gap.
const TIME_COLUMNS: f32 = 14.;

/// The chars from which a line of the log gets a tooltip with all of it.
const LONG_LINE: usize = 60;

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(time: &str, heading: Option<&str>, lines: &[&str]) -> LogEntry {
        LogEntry {
            time: time.to_string(),
            heading: heading.map(str::to_string),
            lines: lines.iter().map(|l| l.to_string()).collect(),
            ..LogEntry::default()
        }
    }

    #[test]
    fn an_entry_is_its_lines_with_the_time_on_the_first() {
        let mut failed = entry(
            "10:00:01.250",
            Some("shop> select * from nowhere"),
            &["[42P01] relation \"nowhere\" does not exist\nat line 3, column 15"],
        );
        failed.failed = true;
        failed.notices = vec!["notice: about to fail".into()];
        let entries = [
            entry(
                "10:00:00.000",
                None,
                &["connected to SQLite 3.50.2 in 1 ms"],
            ),
            failed,
        ];
        let lines = log_lines(&entries);
        let seen: Vec<(usize, Option<&str>, &str, LineTone)> = lines
            .iter()
            .map(|l| (l.entry, l.time.as_deref(), l.text.as_str(), l.tone))
            .collect();
        assert_eq!(
            seen,
            [
                (
                    0,
                    Some("10:00:00.000"),
                    "connected to SQLite 3.50.2 in 1 ms",
                    LineTone::Words
                ),
                (
                    1,
                    Some("10:00:01.250"),
                    "shop> select * from nowhere",
                    LineTone::Heading
                ),
                (
                    1,
                    None,
                    "[42P01] relation \"nowhere\" does not exist",
                    LineTone::Error
                ),
                (1, None, "at line 3, column 15", LineTone::Error),
                (1, None, "notice: about to fail", LineTone::Notice),
            ]
        );
    }

    #[test]
    fn the_clipboard_takes_an_entry_or_the_log() {
        let a = entry("10:00:00.000", Some("shop> select 1"), &["1 row in 0 ms"]);
        let b = entry("10:00:02.000", None, &["disconnected"]);
        assert_eq!(entry_text(&a), "10:00:00.000 shop> select 1\n1 row in 0 ms");
        assert_eq!(
            log_text(&[a, b]),
            "10:00:00.000 shop> select 1\n1 row in 0 ms\n10:00:02.000 disconnected"
        );
    }

    #[test]
    fn the_next_result_takes_the_first_tab_not_pinned() {
        assert_eq!(reused(&[]), None);
        assert_eq!(reused(&[false]), Some(0));
        assert_eq!(reused(&[true]), None);
        assert_eq!(reused(&[true, false, false]), Some(1));
    }

    #[test]
    fn a_tab_with_pending_changes_is_kept_and_counts_them() {
        assert_eq!(reused_with(&[false, false], &[2, 0]), Some(1));
        assert_eq!(reused_with(&[false], &[1]), None);
        assert_eq!(reused_with(&[true, false], &[]), Some(1));
        assert_eq!(tab_title("items", 0), "items");
        assert_eq!(tab_title("items", 3), "items (3)");
    }

    #[test]
    fn a_result_tab_is_named_by_its_statement() {
        assert_eq!(result_title("select 1;"), "select 1");
        let long = result_title("select customers.name, sum(orders.total) from customers");
        assert!(long.chars().count() <= TITLE_CHARS + 1, "{long}");
        assert!(long.ends_with('…'));
    }
}
