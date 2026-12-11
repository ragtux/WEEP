//! The Search tool: `find-in-path` and `replace-in-path` in the panel, in
//! Fleet's form (M10, the search-forms lane; `docs/fleet-probe.md`, "M10
//! forms: search-forms"). One field, focused on opening, its placeholder
//! "Search (Alt+Up for history)" in the UI face, Aa · W · .* inside; a
//! chevron at its left opens a Replace field and "Replace All". Under it a
//! row with the counter ("8 results in 1 file") and a sliders button whose
//! menu holds "Filter: Scope, File Mask" (each adds its field: "In folder"
//! with a folder button, "File mask: *.*") and "Group By: Folder". The
//! results are a row per match under file rows with count badges; nothing
//! typed says "Type a search query to find text in files", nothing found
//! "Nothing found", centred in the space below. The panel tab's title
//! becomes the query (`workspace`). Fleet's stored query has `text`,
//! `caseSensitive`, `words`, `regex`, a `mask`, a `path`, a `limit` of 100
//! and a `searchMode` (its local storage); the engine is `weep-search`'s
//! `grep`, the tool's plain logic its `tool` module. The tool searches as
//! the query changes, on a background thread, with the open documents'
//! unsaved text in place of the disk's.

use crate::actions::{GoToNextHistoryItem, GoToPrevHistoryItem, PopupDown, PopupUp};
use crate::assets::{file_icon, icon};
use crate::input::{InputEvent, TextInput};
use crate::settings::AppSettings;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{metrics, Metrics, Theme};
use crate::tooltip::Tooltip;
use gpui::{
    canvas, deferred, div, point, prelude::*, px, AnyElement, App, BoxShadow, Context, Div,
    ElementId, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, HighlightStyle,
    PathPromptOptions, ScrollHandle, SharedString, Stateful, StyledText, Task, Window,
};
use std::cell::Cell as Shared;
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use weep_search::{
    counter, match_window, result_rows, FileMatches, GrepOptions, GrepQuery, QueryHistory,
    ResultRow, Results,
};

/// Fleet's stored result limit.
const RESULT_LIMIT: usize = 100;
/// How long after the last keystroke the search starts (estimate).
const DEBOUNCE_MS: u64 = 150;

/// Fleet's words (`search-tool-fleet-*`).
const PLACEHOLDER: &str = "Search (Alt+Up for history)";
const EMPTY_QUERY: &str = "Type a search query to find text in files";
const NOTHING_FOUND: &str = "Nothing found";

#[derive(Clone, Debug)]
pub enum SearchToolEvent {
    /// Open the file at the match: `range` is the byte range inside the line.
    OpenMatch {
        path: PathBuf,
        row: usize,
        range: Range<usize>,
        split: bool,
        /// Space on the row (Fleet's `select`): the match in the preview
        /// tab, the focus left in the list (the keyboard probe, §2).
        preview: bool,
    },
    /// Replace every match of the current query in the listed files.
    ReplaceAll {
        query: GrepQuery,
        replacement: String,
        files: Vec<PathBuf>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Toggle {
    Case,
    Word,
    Regex,
}

/// The sliders menu's check rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    Scope,
    Mask,
    Folder,
}

/// Supplies the open documents' current text, by path.
pub type Overrides = Rc<dyn Fn(&mut App) -> Vec<(PathBuf, String)>>;

pub struct SearchTool {
    /// The stops besides the fields and the list (`focus_cycle.rs`): Aa,
    /// W, .*, Replace All, the options button.
    toggle_focus: [FocusHandle; 3],
    replace_all_focus: FocusHandle,
    sliders_focus: FocusHandle,
    root: PathBuf,
    pub query: Entity<TextInput>,
    pub replace: Entity<TextInput>,
    /// "In folder": the path scope (Filter: Scope).
    scope: Entity<TextInput>,
    /// "File mask: *.*" (Filter: File Mask).
    mask: Entity<TextInput>,
    pub replace_mode: bool,
    case_sensitive: bool,
    whole_word: bool,
    regex: bool,
    scope_on: bool,
    mask_on: bool,
    group_by_folder: bool,
    menu_open: bool,
    history: QueryHistory,
    results: Results,
    /// Folded rows: a file's full path, a folder's path relative to the root
    /// (empty for the root's row).
    collapsed: HashSet<PathBuf>,
    selected: Option<ResultRow>,
    error: Option<String>,
    searching: bool,
    generation: u64,
    pending: Option<Task<()>>,
    /// The open documents' current text, searched instead of the disk's.
    overrides: Overrides,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    /// The results' width as last laid out, for how much of a line shows.
    width: Rc<Shared<f32>>,
    /// The tui skin's body in whole cells, as last laid out.
    tui_grid: Rc<std::cell::Cell<(usize, usize)>>,
    /// The lists' scroll bars on the island's frame (the tui skin).
    tui_bars: crate::skin::FrameBars,
    /// The tui skin's first shown result: the results scroll by whole rows (rule 6).
    tui_scroll: RowScroll,
    /// A result row the tui skin brings into view when it next lays out.
    tui_reveal: Option<usize>,
}

impl EventEmitter<SearchToolEvent> for SearchTool {}

impl Focusable for SearchTool {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.read(cx).focus_handle(cx)
    }
}

impl SearchTool {
    pub fn new(root: PathBuf, overrides: Overrides, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| TextInput::new(PLACEHOLDER, cx));
        let replace = cx.new(|cx| TextInput::new("Replace", cx));
        let scope = cx.new(|cx| TextInput::new("In folder", cx));
        let mask = cx.new(|cx| TextInput::new("File mask: *.*", cx));
        cx.subscribe(&query, Self::on_query_input).detach();
        cx.subscribe(&replace, Self::on_replace_input).detach();
        cx.subscribe(&scope, Self::on_filter_input).detach();
        cx.subscribe(&mask, Self::on_filter_input).detach();
        SearchTool {
            root,
            query,
            replace,
            scope,
            mask,
            replace_mode: false,
            case_sensitive: false,
            whole_word: false,
            regex: false,
            scope_on: false,
            mask_on: false,
            group_by_folder: false,
            menu_open: false,
            history: QueryHistory::default(),
            results: Results::default(),
            collapsed: HashSet::new(),
            selected: None,
            error: None,
            searching: false,
            generation: 0,
            pending: None,
            overrides,
            focus_handle: cx.focus_handle(),
            toggle_focus: [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()],
            replace_all_focus: cx.focus_handle(),
            sliders_focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            width: Rc::default(),
            tui_grid: Rc::default(),
            tui_bars: Default::default(),
            tui_scroll: RowScroll::default(),
            tui_reveal: None,
        }
    }

    /// `find-in-path` / `replace-in-path`: seeds the query with `seed` (the
    /// editor's one-line selection) and focuses the field.
    pub fn show(
        &mut self,
        with_replace: bool,
        seed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace_mode = self.replace_mode || with_replace;
        match seed.filter(|s| !s.is_empty() && !s.contains('\n')) {
            Some(text) => self.query.update(cx, |q, cx| {
                q.set_text(&text, cx);
                q.select_all(cx);
            }),
            None => self.query.update(cx, |q, cx| q.select_all(cx)),
        }
        self.query.read(cx).focus_handle(cx).focus(window, cx);
        self.schedule_search(cx);
        cx.notify();
    }

    pub fn query_text(&self, cx: &App) -> String {
        self.query.read(cx).text().to_string()
    }

    /// The panel tab's title: the query once one is typed (Fleet's tab
    /// shows it after a magnifier), else none.
    pub fn tab_title(&self, cx: &App) -> Option<SharedString> {
        let text = self.query_text(cx);
        (!text.is_empty()).then(|| text.into())
    }

    fn options(&self, cx: &App) -> GrepOptions {
        let settings = &cx.global::<AppSettings>().settings;
        GrepOptions {
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            regex: self.regex,
            mask: if self.mask_on {
                self.mask.read(cx).text().to_string()
            } else {
                String::new()
            },
            path: if self.scope_on {
                self.scope.read(cx).text().to_string()
            } else {
                String::new()
            },
            exclude: settings.files_exclude(),
            search_big_files: settings.ff_search_in_big_unindexed_files(),
            limit: RESULT_LIMIT,
        }
    }

    fn current_query(&self, cx: &App) -> Result<GrepQuery, String> {
        GrepQuery::new(&self.query_text(cx), self.options(cx))
    }

    /// Searches once the field has been quiet for `DEBOUNCE_MS`.
    fn schedule_search(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.pending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(DEBOUNCE_MS))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.search_now(cx);
                }
            });
        }));
    }

    /// Runs the search on the background executor; the results land here.
    pub fn search_now(&mut self, cx: &mut Context<Self>) {
        // A search of its own: one still running (or a debounced one still
        // waiting) no longer lands.
        self.generation += 1;
        let query = match self.current_query(cx) {
            Ok(q) => q,
            Err(message) => {
                self.results = Results::default();
                self.error = (!message.is_empty()).then_some(message);
                self.searching = false;
                self.selected = None;
                cx.notify();
                return;
            }
        };
        self.error = None;
        self.searching = true;
        let root = self.root.clone();
        let overrides = (self.overrides)(cx);
        let generation = self.generation;
        let text = self.query_text(cx);
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move { Results::search(query, &root, &overrides) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                // A query searched goes into the history, unless Alt+Up put
                // it in the field.
                if this.history.shown() != Some(text.as_str()) {
                    this.history.record(&text);
                }
                this.results = found;
                this.searching = false;
                this.selected = this.rows().first().cloned();
                this.scroll.scroll_to_item(0);
                this.tui_scroll.reset();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn on_query_input(&mut self, _: Entity<TextInput>, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Changed => {
                self.history.stop();
                self.schedule_search(cx);
            }
            InputEvent::Submit { shift } => {
                if self.results.is_empty() {
                    self.generation += 1;
                    self.search_now(cx);
                } else {
                    self.open_selected(*shift, cx);
                }
            }
            InputEvent::Tab { shift } => self.defer_step(!*shift, cx),
            InputEvent::Cancel => {}
        }
    }

    fn on_replace_input(
        &mut self,
        _: Entity<TextInput>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Submit { .. } => self.replace_all(cx),
            InputEvent::Tab { shift } => self.defer_step(!*shift, cx),
            _ => {}
        }
    }

    fn on_filter_input(
        &mut self,
        input: Entity<TextInput>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Changed => self.schedule_search(cx),
            InputEvent::Submit { .. } => {
                self.generation += 1;
                self.search_now(cx);
            }
            InputEvent::Tab { shift } => {
                let _ = input;
                self.defer_step(!*shift, cx)
            }
            InputEvent::Cancel => {}
        }
    }

    /// Tab's stops, top to bottom and around: the query field and its
    /// three toggles, the replace field and Replace All, the folder and
    /// mask fields, the options button, the results.
    fn focus_stops(&self, cx: &App) -> Vec<FocusHandle> {
        let field = |input: &Entity<TextInput>| input.read(cx).focus_handle(cx);
        let mut out = vec![field(&self.query)];
        out.extend(self.toggle_focus.iter().cloned());
        if self.replace_mode {
            out.push(field(&self.replace));
            out.push(self.replace_all_focus.clone());
        }
        if self.scope_on {
            out.push(field(&self.scope));
        }
        if self.mask_on {
            out.push(field(&self.mask));
        }
        out.push(self.sliders_focus.clone());
        if !self.rows().is_empty() {
            out.push(self.focus_handle.clone());
        }
        out
    }

    /// Tab from a field: the next stop once the key's event is over.
    fn defer_step(&self, forward: bool, cx: &mut Context<Self>) {
        let this = cx.entity();
        cx.defer(move |cx| {
            if let Some(window) = cx.windows().first().copied() {
                let _ = window.update(cx, |_, window, cx| {
                    let stops = this.read(cx).focus_stops(cx);
                    crate::focus_cycle::step(&stops, forward, window, cx);
                });
            }
        });
    }

    fn focus_next(
        &mut self,
        _: &crate::focus_cycle::FocusNext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stops = self.focus_stops(cx);
        crate::focus_cycle::step(&stops, true, window, cx);
        cx.notify();
    }

    fn focus_prev(
        &mut self,
        _: &crate::focus_cycle::FocusPrev,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stops = self.focus_stops(cx);
        crate::focus_cycle::step(&stops, false, window, cx);
        cx.notify();
    }

    fn toggle(&mut self, which: Toggle, cx: &mut Context<Self>) {
        match which {
            Toggle::Case => self.case_sensitive = !self.case_sensitive,
            Toggle::Word => self.whole_word = !self.whole_word,
            Toggle::Regex => self.regex = !self.regex,
        }
        self.generation += 1;
        self.search_now(cx);
    }

    /// A check row of the sliders menu: the menu stays open, as Fleet's.
    fn toggle_filter(&mut self, which: Filter, cx: &mut Context<Self>) {
        match which {
            Filter::Scope => {
                self.scope_on = !self.scope_on;
                if !self.scope.read(cx).is_empty() {
                    self.refresh(cx);
                }
            }
            Filter::Mask => {
                self.mask_on = !self.mask_on;
                if !self.mask.read(cx).is_empty() {
                    self.refresh(cx);
                }
            }
            Filter::Folder => {
                self.group_by_folder = !self.group_by_folder;
                self.selected = self.rows().first().cloned();
            }
        }
        cx.notify();
    }

    /// The folder button of "In folder": the platform's folder picker; a
    /// folder inside the workspace is written relative to it.
    fn pick_scope(&mut self, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        let root = self.root.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = answer.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let text = path
                .strip_prefix(&root)
                .map(Path::to_path_buf)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            let _ = this.update(cx, |this, cx| {
                this.scope.update(cx, |s, cx| s.set_text_at_end(&text, cx));
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// Alt+Up: the query before (Fleet's `go-to-prev-history-item`).
    fn history_prev(&mut self, _: &GoToPrevHistoryItem, _: &mut Window, cx: &mut Context<Self>) {
        let current = self.query_text(cx);
        if let Some(text) = self.history.older(&current).map(str::to_string) {
            self.set_query(&text, cx);
        }
    }

    /// Alt+Down: the query after, then what was typed before stepping.
    fn history_next(&mut self, _: &GoToNextHistoryItem, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.history.newer().map(str::to_string) {
            self.set_query(&text, cx);
        }
    }

    fn set_query(&mut self, text: &str, cx: &mut Context<Self>) {
        self.query.update(cx, |q, cx| q.set_text_at_end(text, cx));
        self.schedule_search(cx);
        cx.notify();
    }

    /// The chevron: the Replace row comes and goes; the field keeps the
    /// focus (Fleet's does).
    fn toggle_replace(&mut self, cx: &mut Context<Self>) {
        self.replace_mode = !self.replace_mode;
        cx.notify();
    }

    fn replace_all(&mut self, cx: &mut Context<Self>) {
        let Some((query, files)) = self.results.to_replace() else {
            return;
        };
        cx.emit(SearchToolEvent::ReplaceAll {
            query,
            replacement: self.replace.read(cx).text().to_string(),
            files,
        });
    }

    /// After a replacement or a disk change: the same query again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.query_text(cx).is_empty() {
            self.generation += 1;
            self.search_now(cx);
        }
    }

    fn rows(&self) -> Vec<ResultRow> {
        result_rows(
            self.results.files(),
            &self.root,
            self.group_by_folder,
            &|p| self.collapsed.contains(p),
        )
    }

    fn total_matches(&self) -> usize {
        self.results.files().iter().map(FileMatches::count).sum()
    }

    /// The selected row's place among `rows`.
    fn cursor(&self, rows: &[ResultRow]) -> Option<usize> {
        let s = self.selected.as_ref()?;
        rows.iter().position(|r| r == s)
    }

    fn set_cursor(&mut self, rows: &[ResultRow], ix: usize, cx: &mut Context<Self>) {
        let Some(row) = rows.get(ix) else {
            return;
        };
        self.selected = Some(row.clone());
        self.scroll.scroll_to_item(ix);
        self.tui_reveal = Some(ix);
        cx.notify();
    }

    /// Up and Down from the fields too (the tool's since M3), by the
    /// lists' one stepping (`list.rs`).
    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let rows = self.rows();
        let mv = if delta < 0 {
            crate::list::Move::Up
        } else {
            crate::list::Move::Down
        };
        if let Some(to) = crate::list::step(self.cursor(&rows), rows.len(), mv, 1) {
            self.set_cursor(&rows, to, cx);
        }
    }

    fn up(&mut self, _: &PopupUp, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, cx);
    }
    fn down(&mut self, _: &PopupDown, _: &mut Window, cx: &mut Context<Self>) {
        self.step(1, cx);
    }

    fn activate(&mut self, row: ResultRow, split: bool, cx: &mut Context<Self>) {
        self.selected = Some(row);
        self.open_selected(split, cx);
    }

    /// The results as the shared rows draw them; a click activates a row.
    fn result_list(&self, focused: bool, cx: &Context<Self>) -> ResultList<'_> {
        let entity = cx.entity();
        ResultList {
            id: "search-row",
            root: &self.root,
            files: self.results.files(),
            collapsed: &self.collapsed,
            selected: self.selected.as_ref(),
            focused,
            width: self.width.get(),
            on_click: Rc::new(move |row, split, cx| {
                entity.update(cx, |this, cx| this.activate(row, split, cx))
            }),
        }
    }

    fn open_selected(&mut self, split: bool, cx: &mut Context<Self>) {
        self.open_row(split, false, cx);
    }

    /// The selected match opened (`preview`: in the preview tab, the focus
    /// staying here), or a header folded.
    fn open_row(&mut self, split: bool, preview: bool, cx: &mut Context<Self>) {
        let Some(row) = self.selected.clone() else {
            return;
        };
        match row {
            ResultRow::Match {
                file, line, range, ..
            } => {
                let file = &self.results.files()[file];
                let line = &file.lines[line];
                cx.emit(SearchToolEvent::OpenMatch {
                    path: file.path.clone(),
                    row: line.row,
                    range: line.ranges.get(range).cloned().unwrap_or(0..0),
                    split,
                    preview,
                });
            }
            header => {
                if let Some(key) = fold_key(self.results.files(), &header) {
                    if !self.collapsed.remove(&key) {
                        self.collapsed.insert(key);
                    }
                }
                cx.notify();
            }
        }
    }

    /// The counter: an error, or Fleet's count once a query is typed.
    fn counter(&self, theme: &Theme, cx: &App) -> (SharedString, gpui::Hsla) {
        if let Some(err) = &self.error {
            return (err.clone().into(), theme.text_dangerous);
        }
        if self.query_text(cx).is_empty() {
            return ("".into(), theme.line_number);
        }
        let text = counter(self.total_matches(), self.results.files().len());
        // The counter's ink is `#7C7D7F` on the island: the alpha of
        // `editor.lineNumber.default` (M10 forms).
        (text.into(), theme.line_number)
    }

    /// The empty state's words, when there is no result to list.
    fn empty_text(&self, cx: &App) -> Option<&'static str> {
        if self.error.is_some() || !self.results.is_empty() {
            return None;
        }
        if self.query_text(cx).is_empty() {
            Some(EMPTY_QUERY)
        } else if self.searching {
            None
        } else {
            Some(NOTHING_FOUND)
        }
    }

    /// The sliders menu (`search-tool-fleet-sliders-*`): two groups under
    /// their headers, a check before each row that is on.
    fn render_menu(&self, theme: &Theme, m: &Metrics, cx: &Context<Self>) -> AnyElement {
        let entity = cx.entity();
        let header = |text: &'static str| {
            div()
                .h(px(m.search_menu_header))
                .pl(px(m.menu_row_pad_x))
                .flex()
                .items_center()
                .text_color(theme.text_secondary)
                .child(text)
        };
        let row = |id: &'static str, label: &'static str, on: bool, which: Filter| {
            let entity = entity.clone();
            div()
                .id(id)
                .relative()
                .h(px(m.menu_row_height))
                .flex()
                .items_center()
                .rounded(px(m.tree_row_radius))
                .cursor_pointer()
                .text_color(theme.popup_text)
                .hover(|s| s.bg(theme.list_bg_focused))
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| this.toggle_filter(which, cx))
                })
                .when(on, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(px(m.search_menu_check_x - m.panel_pad_x))
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .child(icon("weep/check", m.icon_size, theme.icon_primary)),
                    )
                })
                .child(
                    div()
                        .pl(px(m.search_menu_label_x - m.panel_pad_x))
                        .child(label),
                )
        };
        let dismiss = entity.clone();
        deferred(
            div()
                .id("search-sliders-menu")
                .occlude()
                .absolute()
                .top_0()
                .left(px(m.search_sliders_button + m.search_menu_gap))
                .w(px(m.search_menu_width))
                .p(px(m.panel_pad_x))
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
                .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                    window.prevent_default()
                })
                .on_mouse_down_out(move |_, _, cx| {
                    dismiss.update(cx, |this, cx| {
                        this.menu_open = false;
                        cx.notify();
                    })
                })
                .child(header("Filter"))
                .child(row(
                    "search-filter-scope",
                    "Scope",
                    self.scope_on,
                    Filter::Scope,
                ))
                .child(row(
                    "search-filter-mask",
                    "File Mask",
                    self.mask_on,
                    Filter::Mask,
                ))
                .child(header("Group By"))
                .child(row(
                    "search-group-folder",
                    "Folder",
                    self.group_by_folder,
                    Filter::Folder,
                )),
        )
        .with_priority(1)
        .into_any_element()
    }
}

/// A 20 px toggle button, as the find bar's, holding a 16 px glyph: Fleet's
/// Aa, W and .* are drawings on the icon grid with 1 px strokes, not text
/// (the A 9 wide where Inter's is 8 at the same height; seventeenth pass),
/// hence WEEP's own `weep/match-case`, `weep/whole-word` and `weep/regex`.
pub fn toggle_button(
    id: &'static str,
    glyph: &'static str,
    on: bool,
    theme: &Theme,
    m: &Metrics,
) -> Stateful<Div> {
    let (color, hovered) = if on {
        (theme.toggle_on_text, theme.toggle_on_text)
    } else {
        (theme.toggle_off_text, theme.toggle_off_text_hovered)
    };
    div()
        .id(id)
        .w(px(m.find_bar_toggle))
        .h(px(m.find_bar_toggle))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(m.button_radius))
        .cursor_pointer()
        .border_1()
        .group(id)
        .map(|d| {
            if on {
                d.bg(theme.toggle_on_bg)
                    .border_color(theme.toggle_on_border)
                    .hover(|s| s.bg(theme.toggle_on_bg_hovered))
            } else {
                d.bg(theme.toggle_off_bg)
                    .border_color(gpui::transparent_black())
                    .hover(|s| s.bg(theme.toggle_off_bg_hovered))
                    .active(|s| s.bg(theme.toggle_off_bg_pressed))
            }
        })
        .child(icon(glyph, m.icon_size, color).group_hover(id, move |s| s.text_color(hovered)))
}

/// A field's frame with the focus ring (batch 5's find field).
pub fn frame(focused: bool, window: &Window, theme: &Theme, m: &Metrics) -> Div {
    div()
        .h(px(m.search_field_height))
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .pl(px(m.find_bar_pad_left))
        .pr(px(m.find_bar_pad_right))
        .rounded(px(m.input_radius))
        .bg(theme.input_bg)
        .map(|d| {
            if focused {
                // The ring as a border outside the field's (a 0-blur shadow
                // paints nothing under wgpu, M10 pass); the field stays clear.
                let border = crate::theme::device_line(window, m.input_focus_border);
                d.relative()
                    .border(border)
                    .border_color(theme.input_focus_border)
                    .child(crate::dialog::focus_ring(
                        border,
                        m.focus_outline,
                        m.input_radius,
                        theme.input_focus_outline,
                    ))
            } else {
                d.border(px(1.)).border_color(theme.input_border)
            }
        })
}

impl Render for SearchTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if Skin::current(cx) == Skin::Tui {
            return self.render_tui(window, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let entity = cx.entity();
        let focused = |input: &Entity<TextInput>| input.read(cx).is_focused(window);
        let (query_focused, replace_focused, scope_focused, mask_focused) = (
            focused(&self.query),
            focused(&self.replace),
            focused(&self.scope),
            focused(&self.mask),
        );
        let toggle_focus = self.toggle_focus.clone();
        let toggle = |id, label, on, which: Toggle| {
            let entity = entity.clone();
            let press = entity.clone();
            let handle = &toggle_focus[which as usize];
            crate::focus_cycle::ring(
                crate::focus_cycle::stop(
                    toggle_button(id, label, on, &theme, &m).on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| this.toggle(which, cx))
                    }),
                    handle,
                    move |_, cx| press.update(cx, |this, cx| this.toggle(which, cx)),
                ),
                handle.is_focused(window),
                m.button_radius,
                &theme,
                &m,
            )
        };
        let chevron = {
            let entity = entity.clone();
            div()
                .id("search-toggle-replace")
                .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                    window.prevent_default()
                })
                .size(px(m.search_tool_chevron_box))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(m.button_radius))
                .cursor_pointer()
                .hover(|s| s.bg(theme.ghost_hovered))
                .tooltip(Tooltip::text("Toggle Replace"))
                .on_click(move |_, _, cx| entity.update(cx, |this, cx| this.toggle_replace(cx)))
                .child(icon(
                    if self.replace_mode {
                        "expui/general/chevronDown"
                    } else {
                        "expui/general/chevronRight"
                    },
                    m.icon_size,
                    theme.icon_primary,
                ))
        };
        // A row of the fields: the chevron's column, then the field.
        let field_row = |lead: Option<AnyElement>| {
            div().flex().items_center().child(
                div()
                    .w(px(m.search_tool_field_x - m.search_tool_chevron_x))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .children(lead),
            )
        };
        let query_row = field_row(Some(chevron.into_any_element())).child(
            frame(query_focused, window, &theme, &m)
                .h(px(m.search_query_height))
                .child(div().flex_1().min_w_0().h_full().child(self.query.clone()))
                .child(div().w(px(m.find_bar_separator_gap_left)).flex_shrink_0())
                .child(toggle(
                    "search-case",
                    "weep/match-case",
                    self.case_sensitive,
                    Toggle::Case,
                ))
                .child(div().w(px(m.find_bar_toggle_gap)).flex_shrink_0())
                .child(toggle(
                    "search-word",
                    "weep/whole-word",
                    self.whole_word,
                    Toggle::Word,
                ))
                .child(div().w(px(m.find_bar_toggle_gap)).flex_shrink_0())
                .child(toggle(
                    "search-regex",
                    "weep/regex",
                    self.regex,
                    Toggle::Regex,
                )),
        );
        let replace_row = self.replace_mode.then(|| {
            let all = entity.clone();
            field_row(None)
                .child(
                    frame(replace_focused, window, &theme, &m)
                        .h(px(m.search_query_height))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .child(self.replace.clone()),
                        ),
                )
                .child(div().w(px(m.search_replace_all_gap)).flex_shrink_0())
                .child({
                    let press = all.clone();
                    crate::focus_cycle::stop(
                        crate::dialog::button(
                            "search-replace-all",
                            "Replace All".into(),
                            crate::dialog::ButtonKind::Secondary,
                            self.replace_all_focus.is_focused(window),
                            &theme,
                            &m,
                        )
                        .px(px(m.search_replace_all_pad_x))
                        .on_click(move |_, _, cx| all.update(cx, |this, cx| this.replace_all(cx))),
                        &self.replace_all_focus,
                        move |_, cx| press.update(cx, |this, cx| this.replace_all(cx)),
                    )
                })
        });
        let scope_row = self.scope_on.then(|| {
            let pick = entity.clone();
            field_row(None).child(
                frame(scope_focused, window, &theme, &m)
                    .h(px(m.search_filter_height))
                    .child(div().flex_1().min_w_0().h_full().child(self.scope.clone()))
                    .child(
                        div()
                            .id("search-scope-pick")
                            .size(px(m.find_bar_toggle))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(m.button_radius))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.ghost_hovered))
                            .on_click(move |_, _, cx| {
                                pick.update(cx, |this, cx| this.pick_scope(cx))
                            })
                            .child(icon("weep/folder-outline", m.icon_size, theme.icon_primary)),
                    ),
            )
        });
        let mask_row = self.mask_on.then(|| {
            field_row(None).child(
                frame(mask_focused, window, &theme, &m)
                    .h(px(m.search_filter_height))
                    .child(div().flex_1().min_w_0().h_full().child(self.mask.clone())),
            )
        });
        let (counter, counter_color) = self.counter(&theme, cx);
        let sliders = {
            let entity = entity.clone();
            let press = entity.clone();
            let sliders_focused = self.sliders_focus.is_focused(window);
            div()
                .relative()
                .flex_shrink_0()
                .child(crate::focus_cycle::ring(
                    crate::focus_cycle::stop(
                        div()
                            .id("search-sliders")
                            .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .size(px(m.search_sliders_button))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(m.button_radius))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.ghost_hovered))
                            .when(self.menu_open, |d| d.bg(theme.ghost_hovered))
                            .on_click(move |_, _, cx| {
                                entity.update(cx, |this, cx| {
                                    this.menu_open = !this.menu_open;
                                    cx.notify();
                                })
                            })
                            .child(icon(
                                "weep/sliders-outline",
                                m.icon_size,
                                theme.icon_primary,
                            )),
                        &self.sliders_focus,
                        move |_, cx| {
                            press.update(cx, |this, cx| {
                                this.menu_open = !this.menu_open;
                                cx.notify();
                            })
                        },
                    ),
                    sliders_focused,
                    m.button_radius,
                    &theme,
                    &m,
                ))
                .when(self.menu_open, |d| {
                    d.child(self.render_menu(&theme, &m, cx))
                })
        };
        let counter_row = div()
            .mt(px(m.search_counter_top))
            .h(px(m.search_counter_row))
            .pl(px(m.panel_pad_x - m.search_tool_chevron_x))
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(counter_color)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(counter),
            )
            .child(sliders);
        // The list holds the focus once clicked (Fleet's selection turns
        // `listItem.background.focused` and the field lets go).
        let list_focused = self.focus_handle.is_focused(window);
        let list = self.result_list(list_focused, cx);
        let rows: Vec<_> = self
            .rows()
            .into_iter()
            .enumerate()
            .map(|(ix, row)| list.row(ix, &row, &theme, &m))
            .collect();
        let empty = self.empty_text(cx);
        let width = self.width.clone();
        crate::list::keys(div(), cx)
            .key_context(crate::list::context("SearchTool"))
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::focus_next))
            .on_action(cx.listener(Self::focus_prev))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::history_prev))
            .on_action(cx.listener(Self::history_next))
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_shrink_0()
                    .pl(px(m.search_tool_chevron_x))
                    .pr(px(m.panel_pad_x))
                    .pt(px(m.search_tool_top))
                    .flex()
                    .flex_col()
                    .gap(px(m.search_field_gap))
                    .child(query_row)
                    .children(replace_row)
                    .children(scope_row)
                    .children(mask_row),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .pl(px(m.search_tool_chevron_x))
                    .pr(px(m.panel_pad_x))
                    .child(counter_row),
            )
            .child(
                div()
                    .id("search-results")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .mt(px(m.search_results_top))
                    .px(px(m.panel_pad_x))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    // The rows first: `scroll_to_item` counts children, so row
                    // `ix` must be child `ix` (the width probe after them).
                    .children(rows)
                    .child(
                        canvas(
                            move |bounds, _, _| width.set(f32::from(bounds.size.width)),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(px(0.)),
                    )
                    .when_some(empty, |d, text| {
                        d.child(
                            div()
                                .flex_1()
                                .pb(px(m.search_empty_lift))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(theme.text_tertiary)
                                .child(text),
                        )
                    }),
            )
            .into_any_element()
    }
}

// ---- the tui skin ------------------------------------------------------------

/// The fields' label column in the tui skin: a chevron cell, a gap, the
/// label in four cells, a gap.
const TUI_LABEL: usize = 7;
/// The sliders menu's group labels in the tui skin (" Group By" and a gap).
const TUI_MENU_LABEL: usize = 10;

impl SearchTool {
    /// The tool in the tui skin: the find and replace fields, and the folder
    /// and mask fields its filters turn on, as rows with their labels in a
    /// fixed column and the toggles after the query; a rule with the count
    /// set in and `[≡]` (the sliders menu) at its right end, the menu's
    /// two groups of checks as rows under it while open; then the results
    /// as a tree with
    /// the Files tool's guides. Everything is whole cells.
    /// The scroll bars this view's lists set on its island's frame.
    pub fn tui_bars(&self) -> crate::skin::FrameBars {
        self.tui_bars.clone()
    }

    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        self.tui_bars.clear();
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let cols = self.tui_grid.get().0;
        let entity = cx.entity();
        let field = |label: &'static str,
                     chevron: Option<gpui::AnyElement>,
                     input: Entity<TextInput>,
                     focused: bool| {
            div()
                .h(px(cell.h))
                .w_full()
                .flex()
                .flex_shrink_0()
                .child(div().w(px(cell.w)).flex_shrink_0().children(chevron))
                .child(
                    div()
                        .w(cell.cols(TUI_LABEL - 1))
                        .flex_shrink_0()
                        .text_color(if focused {
                            theme.text_primary
                        } else {
                            theme.text_tertiary
                        })
                        .child(SharedString::from(format!(" {label}"))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(cell.h))
                        .bg(theme.input_bg)
                        .child(input),
                )
        };
        // Tab's stops (`focus_stops`) are tracked here as in the Fleet
        // branch, the focused one filled; untracked, Tab from the field put
        // the focus on a handle no element held and the keys went nowhere.
        let toggle_focus = self.toggle_focus.clone();
        let toggle = |id: &'static str, label: &'static str, on: bool, which: Toggle| {
            let entity = entity.clone();
            let press = entity.clone();
            let handle = &toggle_focus[which as usize];
            crate::focus_cycle::tui_fill(
                crate::focus_cycle::stop(
                    skin::toggle(id, label, on, &theme, cell).on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| this.toggle(which, cx))
                    }),
                    handle,
                    move |_, cx| press.update(cx, |this, cx| this.toggle(which, cx)),
                ),
                handle.is_focused(window),
                &theme,
            )
        };
        let check = |id: &'static str, label: &'static str, on: bool, which: Filter| {
            let entity = entity.clone();
            div()
                .id(id)
                .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                    window.prevent_default()
                })
                .flex_shrink_0()
                .flex()
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|s| s.bg(theme.list_bg_hovered))
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| this.toggle_filter(which, cx))
                })
                .child(SharedString::from(format!(
                    "{} {label}",
                    skin::checkbox(on)
                )))
        };
        let gap = || div().w(px(cell.w)).flex_shrink_0();
        let chevron = {
            let entity = entity.clone();
            div()
                .id("search-toggle-replace")
                .w(px(cell.w))
                .h(px(cell.h))
                .cursor_pointer()
                .text_color(theme.icon_secondary)
                .hover(|s| s.bg(theme.list_bg_hovered))
                .on_click(move |_, _, cx| entity.update(cx, |this, cx| this.toggle_replace(cx)))
                .child(if self.replace_mode { "▾" } else { "▸" })
                .into_any_element()
        };
        let query_row = field(
            "find",
            Some(chevron),
            self.query.clone(),
            self.query.read(cx).is_focused(window),
        )
        .child(gap())
        .child(toggle(
            "search-case",
            "Aa",
            self.case_sensitive,
            Toggle::Case,
        ))
        .child(gap())
        .child(toggle("search-word", "W", self.whole_word, Toggle::Word))
        .child(gap())
        .child(toggle("search-regex", ".*", self.regex, Toggle::Regex));
        let replace_row = self.replace_mode.then(|| {
            let all = entity.clone();
            field(
                "repl",
                None,
                self.replace.clone(),
                self.replace.read(cx).is_focused(window),
            )
            .child(gap())
            .child({
                let press = all.clone();
                crate::focus_cycle::tui_fill(
                    crate::focus_cycle::stop(
                        skin::button("search-replace-all", "Replace All", false, &theme, cell)
                            .on_click(move |_, _, cx| {
                                all.update(cx, |this, cx| this.replace_all(cx))
                            }),
                        &self.replace_all_focus,
                        move |_, cx| press.update(cx, |this, cx| this.replace_all(cx)),
                    ),
                    self.replace_all_focus.is_focused(window),
                    &theme,
                )
            })
        });
        let scope_row = self.scope_on.then(|| {
            field(
                "dir",
                None,
                self.scope.clone(),
                self.scope.read(cx).is_focused(window),
            )
        });
        let mask_row = self.mask_on.then(|| {
            field(
                "mask",
                None,
                self.mask.clone(),
                self.mask.read(cx).is_focused(window),
            )
        });
        let (counter, counter_color) = self.counter(&theme, cx);
        let menu_mark = {
            let entity = entity.clone();
            let press = entity.clone();
            let mark = div()
                .id("search-sliders")
                .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                    window.prevent_default()
                })
                .absolute()
                .top_0()
                .right(cell.cols(1))
                .h(px(cell.h))
                .flex_shrink_0()
                .whitespace_nowrap()
                .cursor_pointer()
                .bg(theme.island_background)
                .text_color(theme.icon_primary)
                .hover(|s| s.bg(theme.list_bg_hovered))
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| {
                        this.menu_open = !this.menu_open;
                        cx.notify();
                    })
                })
                .child("[≡]");
            crate::focus_cycle::tui_fill(
                crate::focus_cycle::stop(mark, &self.sliders_focus, move |_, cx| {
                    press.update(cx, |this, cx| {
                        this.menu_open = !this.menu_open;
                        cx.notify();
                    })
                }),
                self.sliders_focus.is_focused(window),
                &theme,
            )
        };
        let heading = skin::section(
            cell,
            cols,
            if counter.is_empty() {
                Vec::new()
            } else {
                vec![skin::title(counter, counter_color)]
            },
            theme.border,
            theme.island_background,
            m,
        )
        .child(menu_mark);
        let menu_line = |label: &'static str| {
            div()
                .h(px(cell.h))
                .flex_shrink_0()
                .flex()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_color(theme.text_primary)
                .child(
                    div()
                        .w(cell.cols(TUI_MENU_LABEL))
                        .flex_shrink_0()
                        .text_color(theme.text_tertiary)
                        .child(label),
                )
        };
        // The menu's two groups as two rows under the rule.
        let menu_rows = self.menu_open.then(|| {
            [
                menu_line(" Filter")
                    .child(check(
                        "search-filter-scope",
                        "Scope",
                        self.scope_on,
                        Filter::Scope,
                    ))
                    .child(gap())
                    .child(check(
                        "search-filter-mask",
                        "File Mask",
                        self.mask_on,
                        Filter::Mask,
                    )),
                menu_line(" Group By").child(check(
                    "search-group-folder",
                    "Folder",
                    self.group_by_folder,
                    Filter::Folder,
                )),
            ]
        });
        // The fields, the rule and the menu's row above the results, one row
        // each; the results show the rows that fit below them from
        // `tui_scroll.top`, moved by whole rows (rule 6).
        let above = 2
            + self.replace_mode as usize
            + self.scope_on as usize
            + self.mask_on as usize
            + 2 * self.menu_open as usize;
        let all_rows = self.rows();
        let total = all_rows.len();
        let fit = self.tui_grid.get().1;
        let visible = if fit == 0 {
            total
        } else {
            fit.saturating_sub(above).max(1)
        };
        let reveal = self.tui_reveal.take();
        crate::file_tree::reveal_rows(&mut self.tui_scroll, reveal, total, visible);
        let top = self.tui_scroll.top;
        let bar = {
            let entity = cx.entity();
            self.tui_bars.add(top, visible, total, move |to, cx| {
                entity.update(cx, |this, cx| {
                    this.tui_scroll.top = to;
                    cx.notify();
                })
            })
        };
        let list = self.result_list(self.focus_handle.is_focused(window), cx);
        let rows: Vec<gpui::AnyElement> = all_rows
            .iter()
            .enumerate()
            .skip(top)
            .take(visible)
            .enumerate()
            .map(|(slot, (ix, row))| {
                let last = all_rows
                    .get(ix + 1)
                    .is_none_or(|next| next.depth() < row.depth());
                list.tui_row(row, (slot, last), cell, &theme, &m)
            })
            .collect();
        let empty = self.empty_text(cx);
        crate::list::keys(div(), cx)
            .key_context(crate::list::context("SearchTool"))
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::focus_next))
            .on_action(cx.listener(Self::focus_prev))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::history_prev))
            .on_action(cx.listener(Self::history_next))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family(theme.mono_font.clone())
            .text_size(px(cell.font_size))
            .line_height(px(cell.h))
            .child(skin::measure(cell, &self.tui_grid))
            .child(query_row)
            .children(replace_row)
            .children(scope_row)
            .children(mask_row)
            .child(heading)
            .children(menu_rows.into_iter().flatten())
            .child(
                div()
                    .id("search-results")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_scroll(cx.listener(move |this, e, _, cx| {
                        if this.tui_scroll.wheel(e, cell, total, visible) {
                            cx.notify();
                        }
                    }))
                    // The scroll bar is the panel frame's right edge (workspace).
                    .child(bar)
                    .children(rows)
                    .when_some(empty, |d, text| {
                        d.child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(theme.text_tertiary)
                                .child(text),
                        )
                    }),
            )
            .into_any_element()
    }
}

// ---- the result rows, shared with the TODO tool (M12) ------------------------

/// The key a header row folds under: a folder's path relative to the root
/// (empty for the root's row), a file's full path; none for a match.
impl crate::list::ListKeys for SearchTool {
    fn list_len(&mut self, _: &mut Context<Self>) -> usize {
        self.rows().len()
    }
    fn list_cursor(&mut self, _: &mut Context<Self>) -> Option<usize> {
        self.cursor(&self.rows())
    }
    fn list_set_cursor(&mut self, ix: usize, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows();
        self.set_cursor(&rows, ix, cx);
    }
    /// The fields above keep their keys: the list's act only while the
    /// list itself has the focus.
    fn list_focus(&self) -> Option<FocusHandle> {
        Some(self.focus_handle.clone())
    }
    fn list_confirm(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.open_row(false, false, cx);
    }
    fn list_alternative_confirm(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.open_row(true, false, cx);
    }
    /// Space: the match in the preview tab, the focus staying in the
    /// results (the keyboard probe, §2).
    fn list_select(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.open_row(false, true, cx);
    }
}

pub fn fold_key(files: &[FileMatches], row: &ResultRow) -> Option<PathBuf> {
    match row {
        ResultRow::Folder { dir, .. } => Some(dir.clone()),
        ResultRow::File { file, .. } => Some(files[*file].path.clone()),
        ResultRow::Match { .. } => None,
    }
}

/// What a click on a row does: the row, and whether Shift was held.
pub type OnRow = Rc<dyn Fn(ResultRow, bool, &mut App)>;

/// A tool's results as the Search tool draws them (a file row with its
/// count badge, a row per match with the match filled), for any list of
/// [`FileMatches`]: the Search tool's and the TODO tool's (M12).
pub struct ResultList<'a> {
    /// The rows' element ids' name.
    pub id: &'static str,
    pub root: &'a Path,
    pub files: &'a [FileMatches],
    pub collapsed: &'a HashSet<PathBuf>,
    pub selected: Option<&'a ResultRow>,
    /// The list has the focus (the selection's fill is the focused one).
    pub focused: bool,
    /// The list's width as last laid out, for how much of a line shows.
    pub width: f32,
    pub on_click: OnRow,
}

impl ResultList<'_> {
    /// A file's name and the folder it is in, relative to the root.
    fn rel(&self, path: &Path) -> (String, Option<String>) {
        let rel = path
            .strip_prefix(self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        match rel.rsplit_once('/') {
            Some((dir, name)) => (name.to_string(), Some(dir.to_string())),
            None => (rel, None),
        }
    }

    /// A folder row's name: the workspace's for the root, else the path.
    fn folder_name(&self, dir: &Path) -> String {
        if dir.as_os_str().is_empty() {
            self.root
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| self.root.to_string_lossy().to_string())
        } else {
            dir.to_string_lossy().replace('\\', "/")
        }
    }

    fn is_collapsed(&self, row: &ResultRow) -> bool {
        fold_key(self.files, row).is_some_and(|k| self.collapsed.contains(&k))
    }

    /// The count badge: a 16 px pill in `search.counter.background`.
    fn badge(count: usize, theme: &Theme, m: &Metrics) -> Div {
        div()
            .h(px(m.search_badge))
            .min_w(px(m.search_badge))
            .px(px(m.search_badge / 4.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(theme.search_counter_bg)
            .text_color(theme.text_primary)
            .text_size(px(m.search_badge_font))
            .child(SharedString::from(count.to_string()))
    }

    /// A row in the Fleet skin.
    pub fn row(&self, ix: usize, row: &ResultRow, theme: &Theme, m: &Metrics) -> Stateful<Div> {
        match row {
            ResultRow::Match {
                file, line, range, ..
            } => self.match_row(ix, row, (*file, *line, *range), theme, m),
            _ => self.header_row(ix, row, theme, m),
        }
    }

    /// A row's frame: 26 apart, the selection 24 tall inside it.
    fn row_frame(
        &self,
        ix: usize,
        row: &ResultRow,
        theme: &Theme,
        m: &Metrics,
    ) -> (Stateful<Div>, Div) {
        let selected = self.selected == Some(row);
        let on_click = self.on_click.clone();
        let clicked = row.clone();
        let outer = div()
            .id(ElementId::NamedInteger(self.id.into(), ix as u64))
            .h(px(m.search_result_row))
            .py(px(m.search_result_fill_inset))
            .flex_shrink_0()
            .cursor_pointer()
            .on_click(move |event, _, cx| on_click(clicked.clone(), event.modifiers().shift, cx));
        let inner = div()
            .size_full()
            .flex()
            .items_center()
            .rounded(px(m.tree_row_radius))
            .whitespace_nowrap()
            .overflow_hidden()
            .when(selected, |d| {
                d.bg(if self.focused {
                    theme.list_bg_focused
                } else {
                    theme.list_bg_selected
                })
            })
            .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)));
        (outer, inner)
    }

    fn header_row(&self, ix: usize, row: &ResultRow, theme: &Theme, m: &Metrics) -> Stateful<Div> {
        let (outer, inner) = self.row_frame(ix, row, theme, m);
        let collapsed = self.is_collapsed(row);
        let (glyph, name, dir, count, bold) = match row {
            ResultRow::Folder { dir, count, .. } => (
                "weep/folder-outline",
                self.folder_name(dir),
                None,
                *count,
                false,
            ),
            ResultRow::File { file, .. } => {
                let f = &self.files[*file];
                let (name, dir) = self.rel(&f.path);
                (file_icon(&name), name, dir, f.count(), true)
            }
            ResultRow::Match { .. } => unreachable!("a match row is not a header"),
        };
        let indent = m.search_result_chevron_x + m.search_result_header_indent * row.depth() as f32;
        outer.child(
            inner
                .pl(px(indent))
                .pr(px(m.search_badge_right))
                .gap(px(m.tree_icon_gap))
                .child(icon(
                    if collapsed {
                        "expui/general/chevronRight"
                    } else {
                        "expui/general/chevronDown"
                    },
                    m.icon_size,
                    theme.icon_secondary,
                ))
                .child(icon(glyph, m.icon_size, theme.icon_secondary))
                // A long name is cut off with no ellipsis, as Fleet's.
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_color(theme.list_text)
                        .when(bold, |d| {
                            d.flex_shrink_0().font_weight(FontWeight::SEMIBOLD)
                        })
                        .child(SharedString::from(name)),
                )
                .children(dir.map(|d| {
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_color(theme.list_text_secondary)
                        .child(crate::label::fitted(d))
                }))
                .child(div().flex_1().min_w_0())
                .child(Self::badge(count, theme, m)),
        )
    }

    /// A match's row; `at` is the file's index, the line's in it and the
    /// match's in the line.
    fn match_row(
        &self,
        ix: usize,
        row: &ResultRow,
        at: (usize, usize, usize),
        theme: &Theme,
        m: &Metrics,
    ) -> Stateful<Div> {
        let (file, line, range) = at;
        let (outer, inner) = self.row_frame(ix, row, theme, m);
        let line = &self.files[file].lines[line];
        let x = m.search_result_line_x + m.search_result_line_indent * row.depth() as f32;
        // The line without its indent; the match shifts with it, and a line
        // too long for the row starts where its match shows.
        let trimmed_start = line.text.len() - line.text.trim_start().len();
        let text = &line.text[trimmed_start..];
        let r = line.ranges.get(range).cloned().unwrap_or(0..0);
        let r = r.start.saturating_sub(trimmed_start)..r.end.saturating_sub(trimmed_start);
        let advance = m.ui_font_size * metrics::SEARCH_CHAR_ADVANCE;
        // The width is the list's with its padding at both sides.
        let width = ((self.width - 2. * m.panel_pad_x - x) / advance).max(0.) as usize;
        let skip = match_window(text, r.clone(), width, metrics::SEARCH_MATCH_MARGIN);
        let skip_bytes = text.char_indices().nth(skip).map_or(text.len(), |(b, _)| b);
        let shown: String = text[skip_bytes..].chars().take(400).collect();
        let (start, end) = (
            r.start.saturating_sub(skip_bytes),
            r.end.saturating_sub(skip_bytes).min(shown.len()),
        );
        let highlights = match_highlight(&shown, start..end, theme);
        outer.child(
            inner.pl(px(x)).child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_color(theme.list_text)
                    .child(StyledText::new(shown).with_highlights(highlights)),
            ),
        )
    }

    /// A result row in the tui skin: a header `▾ ◆ name  dir` with its count
    /// at the right end, or a match `├─ 12│ text with the match filled`.
    /// Its id is its place on screen, whether it shows a file or a line, so
    /// the hover gpui keeps per element stays with the pointer when the rows
    /// scroll or fold under it.
    pub fn tui_row(
        &self,
        row: &ResultRow,
        (slot, last): (usize, bool),
        cell: Cell,
        theme: &Theme,
        m: &Metrics,
    ) -> gpui::AnyElement {
        let selected = self.selected == Some(row);
        let on_click = self.on_click.clone();
        let clicked = row.clone();
        let base = div()
            .id(ElementId::NamedInteger(self.id.into(), slot as u64))
            .h(px(cell.h))
            .flex_shrink_0()
            .flex()
            .whitespace_nowrap()
            .overflow_hidden()
            .cursor_pointer()
            .when(selected, |d| {
                d.bg(if self.focused {
                    theme.list_bg_focused
                } else {
                    theme.list_bg_selected
                })
            })
            .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
            .on_click(move |event, _, cx| on_click(clicked.clone(), event.modifiers().shift, cx))
            .child(div().w(cell.cols(2 * row.depth())).flex_shrink_0());
        let mark = |text: &'static str, color| {
            div()
                .w(px(cell.w))
                .flex_shrink_0()
                .text_color(color)
                .child(text)
        };
        if let ResultRow::Match {
            file, line, range, ..
        } = row
        {
            let line = &self.files[*file].lines[*line];
            let trimmed_start = line.text.len() - line.text.trim_start().len();
            let text: String = line.text[trimmed_start..].chars().take(300).collect();
            let r = line.ranges.get(*range).cloned().unwrap_or(0..0);
            let (start, end) = (
                r.start.saturating_sub(trimmed_start),
                r.end.saturating_sub(trimmed_start).min(text.len()),
            );
            let highlights = match_highlight(&text, start..end, theme);
            let digits = self
                .files
                .iter()
                .flat_map(|f| f.lines.iter().map(|l| l.row + 1))
                .max()
                .unwrap_or(1)
                .to_string()
                .len()
                .max(2);
            let number = format!("{:>digits$}", line.row + 1);
            return base
                .child(skin::guides(
                    cell,
                    Vec::new(),
                    last,
                    theme.text_tertiary,
                    *m,
                ))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(theme.line_number)
                        .child(SharedString::from(number)),
                )
                .child(skin::vrule(cell, 1, theme.border, *m))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_color(theme.list_text)
                        .child(StyledText::new(text).with_highlights(highlights)),
                )
                .into_any_element();
        }
        let collapsed = self.is_collapsed(row);
        let (glyph, glyph_color, name, dir, count) = match row {
            ResultRow::Folder { dir, count, .. } => (
                "▪",
                theme.icon_secondary,
                self.folder_name(dir),
                None,
                *count,
            ),
            ResultRow::File { file, .. } => {
                let f = &self.files[*file];
                let (name, dir) = self.rel(&f.path);
                let (glyph, color) = skin::file_glyph(&name, theme);
                (glyph, color, name, dir, f.count())
            }
            ResultRow::Match { .. } => unreachable!(),
        };
        base.child(mark(
            if collapsed { "▸" } else { "▾" },
            theme.icon_secondary,
        ))
        // `▾ ◆ name`: a blank cell between the chevron and the glyph, as
        // the Bookmarks and Symbols tools' rows have.
        .child(div().w(px(cell.w)).flex_shrink_0())
        .child(mark(glyph, glyph_color))
        .child(div().w(px(cell.w)).flex_shrink_0())
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_color(theme.list_text)
                .child(SharedString::from(name)),
        )
        .children(dir.map(|d| {
            div()
                .ml(cell.cols(2))
                .min_w_0()
                .overflow_hidden()
                .text_color(theme.text_tertiary)
                .child(SharedString::from(d))
        }))
        .child(div().flex_1().min_w(px(cell.w)))
        .child(
            div()
                .flex_shrink_0()
                .text_color(theme.text_tertiary)
                .child(SharedString::from(count.to_string())),
        )
        .into_any_element()
    }
}

/// The match's fill in a row's text: `search.match.*`, when the range is
/// a non-empty one on character boundaries.
fn match_highlight(
    text: &str,
    range: Range<usize>,
    theme: &Theme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let ok = range.start < range.end
        && text.is_char_boundary(range.start)
        && text.is_char_boundary(range.end);
    ok.then(|| {
        (
            range,
            HighlightStyle {
                color: Some(theme.search_match_text),
                background_color: Some(theme.search_match_bg),
                ..Default::default()
            },
        )
    })
    .into_iter()
    .collect()
}
