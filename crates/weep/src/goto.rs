//! The Goto panel: Fleet's one popup for `goto/everything`, `goto/file`,
//! `goto/symbol`, `show-file-symbols`, `goto/action`, `goto/tool`,
//! `find-in-path` and `replace-in-path` (its Text Search tab), the recent
//! files, and `show-recent-workspaces`.
//!
//! Measured in batch 6 and 7 (`docs/fleet-probe.md`, sixth pass): a 680 px
//! popup under the toolbar with a row of tab chips (Goto, Actions, Tools,
//! Text Search) and two icon buttons at the top, the field under them, then
//! per tab: Goto has three filter buttons (Files, Symbols, Symbols in File),
//! a section header ("Recent" for an empty query, "Found" otherwise) and
//! the rows; Actions lists the actions with their shortcuts at the right;
//! Tools shows the "Active" tools, a separator, then every tool under "New";
//! Text Search adds the folder and file-mask fields, a results count and one
//! row per match with `file:line` at the right. A preview of the selected
//! file sits at the bottom of the popup (`toggle-goto-preview`, shown by
//! default as Fleet stores it). Fleet's local storage gives the view state
//! (`GotoPanelViewState`) and the recent rows (`RecentNavigationEntity`).

use crate::actions::{
    PopupBackTab, PopupCancel, PopupDown, PopupPageDown, PopupPageUp, PopupTab, PopupUp,
};
use crate::assets::{file_icon, icon};
use crate::dialog::{button, ButtonKind};
use crate::document::Document;
use crate::editor::EditorView;
use crate::input::{InputEvent, TextInput};
use crate::keymap::{action_title, hint_for, is_plain_key, ACTION_IDS};
use crate::list_popup::{icon_glyph, tui_row, tui_scrollbar, TuiRow};
use crate::scrollbar::popup_scrollbar;
use crate::search_tool::{frame, toggle_button, Overrides};
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{metrics::GOTO_PREVIEW_SHARE, Metrics, Theme};
use crate::tooltip::Tooltip;
use crate::workspace::Tool;
use gpui::{
    deferred, div, point, prelude::*, px, App, BoxShadow, Context, ElementId, Entity, EventEmitter,
    FocusHandle, Focusable, FontWeight, HighlightStyle, Pixels, ScrollHandle, SharedString,
    StyledText, Task, Window,
};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use weep_search::position::line_suffix;
use weep_search::{
    fuzzy_match, match_chars, FileIndex, FileMatches, FuzzyMatch, GrepOptions, GrepQuery, Results,
};
use weep_syntax::{Symbol, SymbolKind};

// M12 (lane 8): run configurations, Git's branches and commits, snapshots
// and snippets in Goto.
mod kinds;
pub use kinds::{bind_keys, RunRow};

// M12: the Recent Locations list (the locations lane).
mod locations;
pub use locations::LocationRow;

/// Fleet's result limit (its Search tool stores 100).
const MAX_ROWS: usize = 100;
/// How long after the last keystroke a text search starts (estimate).
const DEBOUNCE_MS: u64 = 150;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GotoMode {
    Everything,
    Files,
    Symbols,
    /// `show-file-symbols`: the active file's outline with signatures.
    SymbolsInFile,
    Actions,
    Tools,
    /// `find-in-path` and `replace-in-path`.
    TextSearch,
    /// `show-recent-workspaces`: a popup of its own shape, titled.
    Workspaces,
    /// M10, WEEP's own `weep/insert-live-template`: the file's snippets, titled.
    Snippets,
    /// M12, WEEP's own `weep/goto/git`: the branches and commits, titled.
    Git,
    /// M12, WEEP's own `weep/recent-locations`: the places the caret has
    /// been, titled, with their code (`goto/locations.rs`).
    RecentLocations,
}

/// What a `goto/*` chord does to the open panel. Batch 13: Go to Action's
/// chord on the Actions tab closes it, as the chord of the list shown does.
/// Another list's chord shows that list with an empty field (estimate: not
/// probed in Fleet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reopen {
    Close,
    Switch,
}

/// The tab chips across the top, in Fleet's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Goto,
    Actions,
    Tools,
    TextSearch,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Goto, Tab::Actions, Tab::Tools, Tab::TextSearch];

    fn label(self) -> &'static str {
        match self {
            Tab::Goto => "Goto",
            Tab::Actions => "Actions",
            Tab::Tools => "Tools",
            Tab::TextSearch => "Text Search",
        }
    }

    fn mode(self) -> GotoMode {
        match self {
            Tab::Goto => GotoMode::Everything,
            Tab::Actions => GotoMode::Actions,
            Tab::Tools => GotoMode::Tools,
            Tab::TextSearch => GotoMode::TextSearch,
        }
    }
}

/// The filter buttons under the field on the Goto tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    Files,
    Symbols,
    SymbolsInFile,
}

impl Filter {
    const ALL: [Filter; 3] = [Filter::Files, Filter::Symbols, Filter::SymbolsInFile];

    fn label(self) -> &'static str {
        match self {
            Filter::Files => "Files",
            Filter::Symbols => "Symbols",
            Filter::SymbolsInFile => "Symbols in File",
        }
    }

    fn mode(self) -> GotoMode {
        match self {
            Filter::Files => GotoMode::Files,
            Filter::Symbols => GotoMode::Symbols,
            Filter::SymbolsInFile => GotoMode::SymbolsInFile,
        }
    }
}

impl GotoMode {
    fn tab(self) -> Tab {
        match self {
            GotoMode::Everything
            | GotoMode::Files
            | GotoMode::Symbols
            | GotoMode::SymbolsInFile
            | GotoMode::Workspaces
            | GotoMode::Snippets
            | GotoMode::Git
            | GotoMode::RecentLocations => Tab::Goto,
            GotoMode::Actions => Tab::Actions,
            GotoMode::Tools => Tab::Tools,
            GotoMode::TextSearch => Tab::TextSearch,
        }
    }

    fn filter(self) -> Option<Filter> {
        match self {
            GotoMode::Files => Some(Filter::Files),
            GotoMode::Symbols => Some(Filter::Symbols),
            GotoMode::SymbolsInFile => Some(Filter::SymbolsInFile),
            _ => None,
        }
    }

    /// The field's hint, Fleet's wording where the shots show it.
    fn placeholder(self) -> &'static str {
        match self {
            GotoMode::Everything => "Search files, classes, functions, and symbols",
            GotoMode::Files => "Search files",
            GotoMode::Symbols => "Search symbols",
            GotoMode::SymbolsInFile => "Search symbols in the current file",
            GotoMode::Actions => "Search actions",
            GotoMode::Tools => "Search tools",
            GotoMode::TextSearch => "Search in files",
            GotoMode::Workspaces => "Search workspaces",
            // Estimate: Fleet's snippet list was never shot.
            GotoMode::Snippets => "Search snippets",
            // WEEP's own list (Fleet has none).
            GotoMode::Git => "Search branches and commit hashes",
            // Estimate: WEEP's own list.
            GotoMode::RecentLocations => "Search files and code",
        }
    }

    /// A list of its own shape: a title in place of the tab chips, no
    /// filter buttons, Tab does not switch lists.
    fn title(self) -> Option<&'static str> {
        match self {
            GotoMode::Workspaces => Some("Recent Workspaces"),
            // WEEP's own list (Fleet has none): its action's title.
            GotoMode::Snippets => Some("Insert Live Template"),
            GotoMode::Git => Some("Branches and Commits"),
            GotoMode::RecentLocations => Some("Recent Locations"),
            _ => None,
        }
    }

    /// What a `goto/*` chord for `asked` does while the panel shows `self`.
    pub fn reopen(self, asked: GotoMode) -> Reopen {
        if self == asked {
            Reopen::Close
        } else {
            Reopen::Switch
        }
    }

    /// Whether the popup keeps its full height (a preview or an outline).
    fn full_height(self) -> bool {
        matches!(
            self,
            GotoMode::Everything
                | GotoMode::Files
                | GotoMode::Symbols
                | GotoMode::SymbolsInFile
                | GotoMode::TextSearch
                | GotoMode::RecentLocations
        )
    }

    fn has_preview(self) -> bool {
        matches!(
            self,
            GotoMode::Everything
                | GotoMode::Files
                | GotoMode::Symbols
                | GotoMode::TextSearch
                | GotoMode::RecentLocations
        )
    }
}

/// Whether a click on a row goes to it. As the owner saw in Fleet
/// (2026-12-08): in a list beside its preview a single click selects the row
/// and shows its preview, and a double click goes; a list with no preview
/// showing goes on one click (with the preview hidden: an estimate).
fn click_goes(previewing: bool, clicks: usize) -> bool {
    !previewing || clicks >= 2
}

#[derive(Clone, Debug)]
pub enum GotoTarget {
    File(PathBuf),
    /// A symbol: the file and the byte range of its name.
    Symbol {
        path: PathBuf,
        range: Range<usize>,
    },
    /// A Fleet action id.
    Action(String),
    Tool(Tool),
    Workspace(PathBuf),
    /// M10: a snippet to insert at the active editor's carets.
    Snippet(Box<weep_settings::SnippetDef>),
    /// M12: a run.json row by name, run (or debugged, Alt+Enter).
    Run {
        name: String,
        kind: String,
        debug: bool,
    },
    /// M12: a branch (`main`, `origin/feature`), shown in History.
    Branch(String),
    /// M12: a commit, with its place in HEAD's log as Goto read it.
    Commit {
        id: String,
        index: usize,
    },
    /// M12: a snapshot of the Snapshots tool, by id.
    Snapshot(String),
    /// A text match: the file, its 0-based row, the byte range in the line.
    TextMatch {
        path: PathBuf,
        row: usize,
        range: Range<usize>,
    },
}

/// One row of the list.
#[derive(Clone)]
enum Row {
    Header(SharedString),
    Separator,
    Item(GotoItem),
    /// M12: a line of code under a recent location's row.
    Code(locations::CodeRow),
}

#[derive(Clone)]
pub struct GotoItem {
    pub title: SharedString,
    /// Shown after the title in `listItem.text.secondary` (a file's folder).
    pub detail: Option<SharedString>,
    /// Shown right-aligned in `text.secondary` (a symbol's file, an action's
    /// shortcut, a match's `file:line`, a workspace's path).
    pub right: Option<SharedString>,
    /// Shown after `right`, two blanks apart, and kept whole when the
    /// column is cut: `right` gives way first (a recent location's time
    /// after its enclosing symbol).
    pub right_tail: Option<SharedString>,
    pub icon: Option<&'static str>,
    /// A symbol's kind: its row draws the kind's badge in the icon's place
    /// (`structure_tool::badge`, as the Symbols tool does).
    pub kind: Option<SymbolKind>,
    pub target: GotoTarget,
    score: i32,
    /// Highlighted byte ranges in `title`.
    highlights: Vec<Range<usize>>,
    /// Outline depth and whether the row holds members (Symbols in File).
    depth: usize,
    container: bool,
    /// An action that cannot be used where the focus was: greyed, under
    /// the usable ones, and nothing on Enter (Fleet's Actions list).
    disabled: bool,
}

/// What the workspace hands the panel to search.
pub struct GotoSources {
    pub root: PathBuf,
    pub files: Arc<FileIndex>,
    /// Files opened before, most recent first.
    pub recent: Vec<PathBuf>,
    /// The caret of each open file (the active tab's where a file is open
    /// in several): a file's preview shows it there.
    pub file_carets: HashMap<PathBuf, weep_text::Point>,
    /// The open documents' symbols as Goto searches them, the active file
    /// first.
    pub symbols: Vec<(PathBuf, Vec<Symbol>)>,
    /// The active file's rows in the Symbols tool, which `show-file-symbols`
    /// lists too (Fleet's popup is its tool's tree; seen in Smart Mode).
    pub outline: Vec<Symbol>,
    pub tools: Vec<Tool>,
    /// The tools called and shown otherwise in this workspace than by
    /// their own name and icon (the build tool's tool, by the build tools
    /// present), and the titles of their actions there, by id.
    pub tool_titles: crate::workspace::ToolTitles,
    pub action_titles: Vec<(&'static str, String)>,
    /// The tools in a panel right now, in panel order (the Tools tab's "Active").
    pub active_tools: Vec<Tool>,
    pub workspaces: Vec<PathBuf>,
    /// M10: the active file's snippets (`weep/insert-live-template`).
    pub snippets: Vec<weep_settings::SnippetDef>,
    /// M12: whether an editor is active (the snippet rows need one).
    pub has_editor: bool,
    /// M12: run.json's rows.
    pub runs: Vec<RunRow>,
    /// M12: the workspace's repository; read only once a query asks.
    pub repo: Option<weep_git::Repo>,
    /// M12: the Snapshots tool's snapshots, newest first.
    pub snapshots: Vec<weep_history::Snapshot>,
    pub preview_hidden: bool,
    /// `goto_panel.showShortcuts`: the Actions tab's shortcut column.
    pub show_shortcuts: bool,
    /// `ff.previewAndPrioritiseFileSymbolsInGotoEverywhere`.
    pub symbols_first: bool,
    /// The open documents' unsaved text, for the Text Search tab.
    pub overrides: Overrides,
    pub exclude: Vec<String>,
    pub search_big_files: bool,
    /// The actions left out of the Actions list, by the start of their ids:
    /// those of a tool the workspace has nothing for yet (rule 4 of
    /// admission; `weep/database/` before a database file is here).
    pub hidden_actions: Vec<&'static str>,
    /// The actions nothing would take where the focus was when the panel
    /// opened: the Actions list greys them and lists them last.
    pub unavailable_actions: std::collections::HashSet<&'static str>,
    /// M12: the recent locations, newest first, and whether the list
    /// shows only the changed ones; where the caret is (file, line).
    pub locations: Vec<LocationRow>,
    pub changed_only: bool,
    pub here: Option<(PathBuf, usize)>,
}

#[derive(Clone, Debug)]
pub enum GotoEvent {
    /// Enter (or a click): open the target; `split` for Shift+Enter.
    Open {
        target: GotoTarget,
        split: bool,
    },
    Cancel,
    /// `toggle-goto-preview` flipped the preview; the workspace remembers it.
    PreviewToggled(bool),
    /// Text Search: replace every match of the query in the listed files.
    ReplaceAll {
        query: GrepQuery,
        replacement: String,
        files: Vec<PathBuf>,
    },
    /// Text Search: replace the selected match alone.
    ReplaceOne {
        /// The query that found the match.
        query: GrepQuery,
        path: PathBuf,
        row: usize,
        range: Range<usize>,
        replacement: String,
    },
    /// M12: Delete on a recent location's row: the workspace forgets it.
    RemoveLocation {
        path: PathBuf,
        line: usize,
    },
}

/// Where the preview shows its file: a file at its open editor's caret (at
/// its start when it is not open), a symbol's name, a text match.
#[derive(Clone, Debug, PartialEq)]
enum PreviewLocation {
    File(Option<weep_text::Point>),
    Symbol(Range<usize>),
    TextMatch(usize, Range<usize>),
}

impl GotoTarget {
    fn preview_location(
        &self,
        carets: &HashMap<PathBuf, weep_text::Point>,
    ) -> Option<(&Path, PreviewLocation)> {
        match self {
            Self::File(path) => Some((path, PreviewLocation::File(carets.get(path).copied()))),
            Self::Symbol { path, range } => Some((path, PreviewLocation::Symbol(range.clone()))),
            Self::TextMatch { path, row, range } => {
                Some((path, PreviewLocation::TextMatch(*row, range.clone())))
            }
            _ => None,
        }
    }
}

/// What keeps the preview's scroll (WEEP's rule, an estimate): the preview
/// moves only when the selected row shows another place. (Rows the pointer
/// crosses never take the selection: they are only washed.)
#[derive(Debug, Default)]
struct PreviewPlace {
    shown: Option<(PathBuf, PreviewLocation)>,
}

impl PreviewPlace {
    /// Whether the preview moves to `at` in `path`: not when it shows that
    /// place already.
    fn place(&mut self, path: &Path, at: &PreviewLocation) -> bool {
        if self
            .shown
            .as_ref()
            .is_some_and(|(p, a)| p == path && a == at)
        {
            return false;
        }
        self.shown = Some((path.to_path_buf(), at.clone()));
        true
    }

    /// The preview is gone; the next one is placed afresh.
    fn clear(&mut self) {
        self.shown = None;
    }
}

/// Gives the panel a document to preview: an open one, or one read for the purpose.
pub type OpenDocument = Rc<dyn Fn(&Path, &mut App) -> Option<Entity<Document>>>;

/// The Text Search tab's state.
struct TextSearch {
    replace: Entity<TextInput>,
    folder: Entity<TextInput>,
    mask: Entity<TextInput>,
    replace_mode: bool,
    case_sensitive: bool,
    whole_word: bool,
    regex: bool,
    results: Results,
    error: Option<String>,
    searching: bool,
    generation: u64,
    pending: Option<Task<()>>,
}

pub struct GotoPanel {
    mode: GotoMode,
    input: Entity<TextInput>,
    sources: GotoSources,
    rows: Vec<Row>,
    selected: usize,
    scroll: ScrollHandle,
    focus_handle: FocusHandle,
    /// The selected file shown read-only under the list.
    preview: Option<(PathBuf, Entity<EditorView>)>,
    preview_place: PreviewPlace,
    open_document: OpenDocument,
    search: TextSearch,
    /// The tui skin's list, scrolled in whole rows.
    tui_scroll: RowScroll,
    /// M12: the branches and commits, read once a query asks.
    git: kinds::GitObjects,
    /// Tab's stops besides the field (`focus_cycle.rs`, the keyboard
    /// probe §1): the three filter chips, the preview, the preview toggle
    /// and the open-in-window icon.
    stops: [FocusHandle; 6],
    /// The preview was drawn in the last frame: a stop only then.
    preview_shown: bool,
}

/// [`GotoPanel::stops`]' places.
const STOP_PREVIEW: usize = 3;
const STOP_TOGGLE: usize = 4;
const STOP_WINDOW: usize = 5;

impl EventEmitter<GotoEvent> for GotoPanel {}

impl Focusable for GotoPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string())
}

/// `src/main.rs` → ("main.rs", Some("src")).
fn split_rel(rel: &str) -> (String, Option<String>) {
    match rel.rsplit_once('/') {
        Some((dir, name)) => (name.to_string(), Some(dir.to_string())),
        None => (rel.to_string(), None),
    }
}

/// Char positions of a match turned into byte ranges of the title.
fn byte_ranges(title: &str, positions: &[usize]) -> Vec<Range<usize>> {
    let offsets: Vec<usize> = title
        .char_indices()
        .map(|(b, _)| b)
        .chain(std::iter::once(title.len()))
        .collect();
    positions
        .iter()
        .filter(|p| **p + 1 < offsets.len())
        .map(|&p| offsets[p]..offsets[p + 1])
        .collect()
}

impl GotoPanel {
    pub fn new(
        mode: GotoMode,
        sources: GotoSources,
        initial: &str,
        open_document: OpenDocument,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            let mut input = TextInput::new(mode.placeholder(), cx);
            // The popup draws its own prompt cell in the tui skin.
            input.tui_prompt = false;
            // Tab walks the popup's stops (`popup_tab`).
            input.pass_tab = true;
            input
        });
        if !initial.is_empty() {
            input.update(cx, |i, cx| {
                i.set_text(initial, cx);
                i.select_all(cx);
            });
        }
        cx.subscribe(&input, Self::on_input).detach();
        let replace = cx.new(|cx| {
            let mut input = TextInput::new("Replace", cx);
            // The popup draws its own prompt cell in the tui skin.
            input.tui_prompt = false;
            input.pass_tab = true;
            input
        });
        let folder = cx.new(|cx| {
            let mut input = TextInput::new("In folder", cx);
            // The popup draws its own prompt cell in the tui skin.
            input.tui_prompt = false;
            input.pass_tab = true;
            input
        });
        let mask = cx.new(|cx| {
            let mut input = TextInput::new("File mask: *.*", cx);
            input.pass_tab = true;
            input
        });
        cx.subscribe(&replace, Self::on_replace_input).detach();
        cx.subscribe(&folder, Self::on_scope_input).detach();
        cx.subscribe(&mask, Self::on_scope_input).detach();
        let mut panel = GotoPanel {
            mode,
            input,
            sources,
            rows: Vec::new(),
            selected: 0,
            scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            preview: None,
            preview_place: PreviewPlace::default(),
            tui_scroll: RowScroll::default(),
            git: Default::default(),
            stops: std::array::from_fn(|_| cx.focus_handle()),
            preview_shown: false,
            open_document,
            search: TextSearch {
                replace,
                folder,
                mask,
                replace_mode: false,
                case_sensitive: false,
                whole_word: false,
                regex: false,
                results: Results::default(),
                error: None,
                searching: false,
                generation: 0,
                pending: None,
            },
        };
        panel.refilter(cx);
        panel
    }

    pub fn query(&self, cx: &App) -> String {
        self.input.read(cx).text().to_string()
    }

    /// Switches the list (a tab or filter click, Tab, or another `goto/*`
    /// chord while open).
    pub fn set_mode(&mut self, mode: GotoMode, cx: &mut Context<Self>) {
        if self.mode != mode {
            self.mode = mode;
            self.input
                .update(cx, |i, cx| i.set_placeholder(mode.placeholder(), cx));
            self.refilter(cx);
        }
    }

    pub fn mode(&self) -> GotoMode {
        self.mode
    }

    pub fn replace_mode(&self) -> bool {
        self.search.replace_mode
    }

    /// Another list's `goto/*` chord while open: that list, the field
    /// emptied ([`Reopen::Switch`]).
    pub fn switch_to(&mut self, mode: GotoMode, cx: &mut Context<Self>) {
        self.input.update(cx, |i, cx| i.set_text("", cx));
        self.selected = 0;
        if self.mode == mode {
            self.refilter(cx);
        } else {
            self.set_mode(mode, cx);
        }
    }

    /// Text Search scoped to `folder` (the Files tool's "Find in Files..."
    /// on a folder): its path relative to the workspace in the "In folder"
    /// field, as Fleet fills it.
    pub fn set_folder(&mut self, folder: &Path, cx: &mut Context<Self>) {
        if let Some(text) = weep_search::scope_text(&self.sources.root, folder) {
            self.search
                .folder
                .update(cx, |f, cx| f.set_text_at_end(&text, cx));
            self.schedule_search(cx);
        }
    }

    /// `replace-in-path`: the Text Search tab with its Replace field.
    pub fn set_replace_mode(&mut self, on: bool, cx: &mut Context<Self>) {
        self.search.replace_mode = on;
        cx.notify();
    }

    pub fn toggle_preview(&mut self, cx: &mut Context<Self>) {
        self.sources.preview_hidden = !self.sources.preview_hidden;
        self.update_preview(cx);
        cx.emit(GotoEvent::PreviewToggled(self.sources.preview_hidden));
        cx.notify();
    }

    fn on_input(&mut self, _: Entity<TextInput>, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Changed => self.refilter(cx),
            InputEvent::Submit { shift } => {
                if self.mode == GotoMode::TextSearch && self.rows.is_empty() {
                    self.search_now(cx);
                } else {
                    self.open_selected(*shift, cx);
                }
            }
            InputEvent::Cancel => cx.emit(GotoEvent::Cancel),
            // The field passes Tab on (`pass_tab`): `popup_tab` walks.
            InputEvent::Tab { .. } => {}
        }
    }

    /// Tab's stops in the probe's order (§1): the field, the filter chips
    /// (the Goto tab), the preview with its badge, the preview toggle, the
    /// open-in-window icon; the Tools and Actions lists have no other stop
    /// than the field. Text Search keeps its fields' own order.
    fn focus_stops(&self, cx: &App) -> Vec<FocusHandle> {
        let mut out = vec![self.input.read(cx).focus_handle(cx)];
        if self.mode == GotoMode::TextSearch {
            let s = &self.search;
            if s.replace_mode {
                out.push(s.replace.read(cx).focus_handle(cx));
            }
            out.push(s.folder.read(cx).focus_handle(cx));
            out.push(s.mask.read(cx).focus_handle(cx));
        }
        if self.mode.tab() == Tab::Goto && self.mode.title().is_none() {
            out.extend(self.stops[..3].iter().cloned());
        }
        if self.preview_shown {
            out.push(self.stops[STOP_PREVIEW].clone());
        }
        if self.mode.has_preview() && self.mode.title().is_none() {
            out.push(self.stops[STOP_TOGGLE].clone());
            out.push(self.stops[STOP_WINDOW].clone());
        }
        out
    }

    fn tab_stop(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let stops = self.focus_stops(cx);
        crate::focus_cycle::step(&stops, forward, window, cx);
        cx.notify();
    }

    fn popup_tab(&mut self, _: &PopupTab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_stop(true, window, cx);
    }

    fn popup_back_tab(&mut self, _: &PopupBackTab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_stop(false, window, cx);
    }

    /// A chip pressed by Space or Enter: it is the filter (or, on, it
    /// turns off), and the field has the focus again (the probe, §2).
    fn press_filter(&mut self, filter: Filter, window: &mut Window, cx: &mut Context<Self>) {
        let mode = if self.mode.filter() == Some(filter) {
            GotoMode::Everything
        } else {
            filter.mode()
        };
        self.set_mode(mode, cx);
        self.focus_handle(cx).focus(window, cx);
    }

    fn on_replace_input(
        &mut self,
        _: Entity<TextInput>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Submit { .. } => self.replace_all(cx),
            InputEvent::Cancel => cx.emit(GotoEvent::Cancel),
            InputEvent::Tab { .. } | InputEvent::Changed => {}
        }
    }

    fn on_scope_input(&mut self, _: Entity<TextInput>, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Changed => self.schedule_search(cx),
            InputEvent::Submit { .. } => self.search_now(cx),
            InputEvent::Cancel => cx.emit(GotoEvent::Cancel),
            InputEvent::Tab { .. } => {}
        }
    }

    fn open_selected(&mut self, split: bool, cx: &mut Context<Self>) {
        if let Some(Row::Item(item)) = self.rows.get(self.selected) {
            if item.disabled {
                return;
            }
            let line = match self.mode {
                GotoMode::Everything | GotoMode::Files => line_suffix(&self.query(cx)).1,
                _ => None,
            };
            let target = match (&item.target, line) {
                (GotoTarget::File(path), Some((line, column))) => GotoTarget::TextMatch {
                    path: path.clone(),
                    row: line.saturating_sub(1),
                    // The column's byte in the line (clamped to the line).
                    range: column - 1..column - 1,
                },
                (target, _) => target.clone(),
            };
            cx.emit(GotoEvent::Open { target, split });
        }
    }

    fn item_indices(&self) -> Vec<usize> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, r)| matches!(r, Row::Item(_)))
            .map(|(ix, _)| ix)
            .collect()
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        if !matches!(self.rows.get(ix), Some(Row::Item(_))) {
            return;
        }
        self.selected = ix;
        self.scroll.scroll_to_item(ix);
        self.update_preview(cx);
        cx.notify();
    }

    /// A click on row `ix`: beside a shown preview the first click selects
    /// the row, which shows its preview, and the second goes to it
    /// ([`click_goes`]); elsewhere one click goes.
    fn click(&mut self, ix: usize, clicks: usize, shift: bool, cx: &mut Context<Self>) {
        let previewing = self.mode.has_preview() && !self.sources.preview_hidden;
        if click_goes(previewing, clicks) {
            self.selected = ix;
            self.open_selected(shift, cx);
        } else if self.selected != ix {
            self.select(ix, cx);
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let items = self.item_indices();
        if items.is_empty() {
            return;
        }
        let pos = items
            .iter()
            .position(|&i| i == self.selected)
            .map(|p| p as isize)
            .unwrap_or(0);
        let next = (pos + delta).clamp(0, items.len() as isize - 1) as usize;
        self.select(items[next], cx);
        // A recent location's code under its row comes into view with it.
        if self.mode == GotoMode::RecentLocations && delta > 0 {
            self.scroll.scroll_to_item(self.location_end(items[next]));
        }
    }

    fn up(&mut self, _: &PopupUp, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, cx);
    }
    fn down(&mut self, _: &PopupDown, _: &mut Window, cx: &mut Context<Self>) {
        self.step(1, cx);
    }
    fn page_up(&mut self, _: &PopupPageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-10, cx);
    }
    fn page_down(&mut self, _: &PopupPageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.step(10, cx);
    }

    // ---- the lists ---------------------------------------------------------------

    fn item(title: String, m: &FuzzyMatch, target: GotoTarget) -> GotoItem {
        let highlights = byte_ranges(&title, &m.positions);
        GotoItem {
            title: title.into(),
            detail: None,
            right: None,
            right_tail: None,
            icon: None,
            kind: None,
            target,
            score: m.score,
            highlights,
            depth: 0,
            container: false,
            disabled: false,
        }
    }

    fn file_item(&self, rel: &str, m: FuzzyMatch) -> GotoItem {
        let (name, dir) = split_rel(rel);
        let name_start = rel.chars().count() - name.chars().count();
        let positions: Vec<usize> = m
            .positions
            .iter()
            .filter(|p| **p >= name_start)
            .map(|p| p - name_start)
            .collect();
        let mut item = Self::item(
            name.clone(),
            &FuzzyMatch {
                score: m.score,
                positions,
            },
            GotoTarget::File(self.sources.files.absolute(rel)),
        );
        item.icon = Some(file_icon(&name));
        item.detail = dir.map(Into::into);
        item
    }

    fn recent_items(&self, query: &str) -> Vec<GotoItem> {
        let root = &self.sources.root;
        self.sources
            .recent
            .iter()
            .filter(|p| p.exists())
            .filter_map(|path| {
                let name = file_name(path);
                let m = fuzzy_match(query, &name)?;
                let rel = path
                    .strip_prefix(root)
                    .ok()
                    .and_then(|r| r.parent())
                    .map(|d| d.to_string_lossy().replace('\\', "/"))
                    .filter(|d| !d.is_empty());
                let mut item = Self::item(name.clone(), &m, GotoTarget::File(path.clone()));
                item.icon = Some(file_icon(&name));
                item.detail = rel.map(Into::into);
                // Recent files lead the empty list; with a query they rank with the rest.
                item.score += 10;
                Some(item)
            })
            .collect()
    }

    fn file_items(&self, query: &str, limit: usize) -> Vec<GotoItem> {
        self.sources
            .files
            .matches(query, limit)
            .into_iter()
            .map(|(rel, m)| self.file_item(rel, m))
            .collect()
    }

    fn symbol_items(&self, query: &str) -> Vec<GotoItem> {
        let mut out = Vec::new();
        for (file_ix, (path, symbols)) in self.sources.symbols.iter().enumerate() {
            let file = file_name(path);
            for s in symbols {
                let Some(m) = fuzzy_match(query, &s.name) else {
                    continue;
                };
                let mut item = Self::item(
                    s.name.clone(),
                    &m,
                    GotoTarget::Symbol {
                        path: path.clone(),
                        range: s.range.clone(),
                    },
                );
                item.icon = Some(s.kind.icon());
                item.kind = Some(s.kind);
                item.right = Some(file.clone().into());
                // The active file's symbols come first on a tie.
                item.score -= file_ix as i32;
                out.push(item);
            }
        }
        out
    }

    /// The active file's outline: the Symbols tool's rows in source order
    /// with their signatures, indented by depth; a query filters it.
    fn outline_items(&self, query: &str) -> Vec<GotoItem> {
        let Some((path, _)) = self.sources.symbols.first() else {
            return Vec::new();
        };
        let symbols = &self.sources.outline;
        let mut out = Vec::new();
        for (ix, s) in symbols.iter().enumerate() {
            let Some(m) = fuzzy_match(query, &s.signature) else {
                continue;
            };
            let has_members = symbols.get(ix + 1).is_some_and(|n| n.depth > s.depth);
            let mut item = Self::item(
                s.signature.clone(),
                &m,
                GotoTarget::Symbol {
                    path: path.clone(),
                    range: s.range.clone(),
                },
            );
            item.icon = Some(s.kind.icon());
            item.kind = Some(s.kind);
            item.depth = s.depth;
            // A chevron only where rows follow (Fleet's popup: none on a
            // struct with no fields; seen).
            item.container = has_members;
            // Source order, not score order.
            item.score = -(ix as i32);
            out.push(item);
        }
        out
    }

    fn action_items(&self, query: &str, cx: &App) -> Vec<GotoItem> {
        ACTION_IDS
            .iter()
            .filter(|id| !is_plain_key(id))
            .filter(|id| {
                let hidden = &self.sources.hidden_actions;
                !hidden.iter().any(|start| id.starts_with(start))
            })
            .filter_map(|id| {
                let title = self
                    .sources
                    .action_titles
                    .iter()
                    .find(|(of, _)| **of == **id)
                    .map(|(_, title)| title.clone())
                    .unwrap_or_else(|| action_title(id));
                let m = fuzzy_match(query, &title)?;
                let mut item = Self::item(title, &m, GotoTarget::Action(id.to_string()));
                item.disabled = self.sources.unavailable_actions.contains(*id);
                if self.sources.show_shortcuts {
                    item.right = hint_for(cx, id).map(Into::into);
                }
                Some(item)
            })
            .collect()
    }

    fn tool_item(titles: &crate::workspace::ToolTitles, tool: Tool, m: &FuzzyMatch) -> GotoItem {
        let (label, icon) = crate::workspace::tool_title(titles, tool);
        let mut item = Self::item(label.to_string(), m, GotoTarget::Tool(tool));
        item.icon = Some(icon);
        item
    }

    fn workspace_items(&self, query: &str) -> Vec<GotoItem> {
        self.sources
            .workspaces
            .iter()
            .filter_map(|path| {
                let name = file_name(path);
                let m = fuzzy_match(query, &name)?;
                let mut item = Self::item(name, &m, GotoTarget::Workspace(path.clone()));
                item.right = Some(path.display().to_string().into());
                Some(item)
            })
            .collect()
    }

    /// M10: the snippets by their name (the first prefix), else by their
    /// description, the description shown after the name. With no query
    /// they keep their order (the bundled ones, then the user's).
    fn snippet_items(&self, query: &str) -> Vec<GotoItem> {
        self.sources
            .snippets
            .iter()
            .filter_map(|s| {
                let target = GotoTarget::Snippet(Box::new(s.clone()));
                let mut item = match fuzzy_match(query, s.name()) {
                    Some(m) => Self::item(s.name().to_string(), &m, target),
                    None => {
                        let m = fuzzy_match(query, &s.description)?;
                        let mut item = Self::item(s.name().to_string(), &m, target);
                        item.highlights.clear();
                        item.score -= 1000;
                        item
                    }
                };
                if !s.description.is_empty() {
                    item.detail = Some(s.description.clone().into());
                }
                Some(item)
            })
            .collect()
    }

    fn sorted(mut items: Vec<GotoItem>) -> Vec<GotoItem> {
        // The actions that cannot be used come after all that can (Fleet's
        // Actions list, seen with an empty query; with one, an estimate).
        items.sort_by(|a, b| {
            a.disabled
                .cmp(&b.disabled)
                .then_with(|| b.score.cmp(&a.score))
                .then_with(|| a.title.cmp(&b.title))
        });
        items.truncate(MAX_ROWS);
        items
    }

    /// The Actions list whole: Fleet's scrolls to its last action and on
    /// through the ones that cannot be used (seen), and the table is a few
    /// hundred rows at most.
    fn sorted_actions(mut items: Vec<GotoItem>) -> Vec<GotoItem> {
        items.sort_by(|a, b| {
            a.disabled
                .cmp(&b.disabled)
                .then_with(|| b.score.cmp(&a.score))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        items
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let query = self.query(cx);
        let q = match self.mode {
            GotoMode::Everything | GotoMode::Files => line_suffix(query.trim()).0,
            _ => query.trim(),
        };
        let mut rows: Vec<Row> = Vec::new();
        // The row to start on when not the first (M12, Recent Locations).
        let mut start: Option<usize> = None;
        let push_items = |rows: &mut Vec<Row>, items: Vec<GotoItem>| {
            rows.extend(items.into_iter().map(Row::Item));
        };
        match self.mode {
            GotoMode::Everything | GotoMode::Files | GotoMode::Symbols => {
                let (files, symbols) = match self.mode {
                    GotoMode::Files => (true, false),
                    GotoMode::Symbols => (false, true),
                    _ => (true, true),
                };
                if q.is_empty() {
                    let mut items = Vec::new();
                    if symbols && self.sources.symbols_first {
                        if let Some((path, syms)) = self.sources.symbols.first() {
                            items.extend(syms.iter().map(|s| {
                                let mut item = Self::item(
                                    s.name.clone(),
                                    &FuzzyMatch {
                                        score: 0,
                                        positions: Vec::new(),
                                    },
                                    GotoTarget::Symbol {
                                        path: path.clone(),
                                        range: s.range.clone(),
                                    },
                                );
                                item.icon = Some(s.kind.icon());
                                item.kind = Some(s.kind);
                                item.right = Some(file_name(path).into());
                                item
                            }));
                        }
                    }
                    if files {
                        items.extend(self.recent_items(q));
                    }
                    if !items.is_empty() {
                        rows.push(Row::Header("Recent".into()));
                        push_items(&mut rows, items);
                    }
                } else {
                    let mut items = Vec::new();
                    if files {
                        items.extend(self.file_items(q, MAX_ROWS));
                    }
                    if symbols {
                        items.extend(self.symbol_items(q));
                    }
                    let items = Self::sorted(items);
                    // M12: a branch starting with the query leads; the
                    // other kinds follow "Found".
                    let (lead, after) = if self.mode == GotoMode::Everything {
                        self.kind_rows(q, cx)
                    } else {
                        Default::default()
                    };
                    rows.extend(lead);
                    if !items.is_empty() {
                        rows.push(Row::Header("Found".into()));
                        push_items(&mut rows, items);
                    }
                    rows.extend(after);
                }
            }
            GotoMode::SymbolsInFile => {
                let mut items = self.outline_items(q);
                if !q.is_empty() {
                    items = Self::sorted(items);
                }
                push_items(&mut rows, items);
            }
            GotoMode::Actions => {
                push_items(&mut rows, Self::sorted_actions(self.action_items(q, cx)))
            }
            GotoMode::Tools => {
                let active: Vec<GotoItem> = self
                    .sources
                    .active_tools
                    .iter()
                    .filter_map(|t| {
                        let titles = &self.sources.tool_titles;
                        let (label, _) = crate::workspace::tool_title(titles, *t);
                        fuzzy_match(q, &label).map(|m| Self::tool_item(titles, *t, &m))
                    })
                    .collect();
                let all: Vec<GotoItem> = self
                    .sources
                    .tools
                    .iter()
                    .filter_map(|t| {
                        let titles = &self.sources.tool_titles;
                        let (label, _) = crate::workspace::tool_title(titles, *t);
                        fuzzy_match(q, &label).map(|m| Self::tool_item(titles, *t, &m))
                    })
                    .collect();
                if !active.is_empty() {
                    rows.push(Row::Header("Active".into()));
                    push_items(&mut rows, active);
                    rows.push(Row::Separator);
                }
                if !all.is_empty() {
                    rows.push(Row::Header("New".into()));
                    push_items(&mut rows, all);
                }
            }
            GotoMode::Workspaces => push_items(&mut rows, Self::sorted(self.workspace_items(q))),
            GotoMode::Snippets => {
                let mut items = self.snippet_items(q);
                if !q.is_empty() {
                    // Best first, the file's order among equals.
                    items.sort_by_key(|i| std::cmp::Reverse(i.score));
                }
                push_items(&mut rows, items);
            }
            GotoMode::Git => rows.extend(self.git_rows(q, cx)),
            GotoMode::TextSearch => {
                self.rows.clear();
                self.selected = 0;
                self.schedule_search(cx);
                cx.notify();
                return;
            }
            GotoMode::RecentLocations => {
                let (list, from) = self.location_rows(q);
                rows = list;
                start = from;
            }
        }
        self.rows = rows;
        self.selected = self.item_indices().first().copied().unwrap_or(0);
        if let Some(start) = start {
            self.selected = start;
        }
        self.scroll.scroll_to_item(0);
        self.tui_scroll.reset();
        self.update_preview(cx);
        cx.notify();
    }

    // ---- text search ------------------------------------------------------------------

    fn grep_query(&self, cx: &App) -> Result<GrepQuery, String> {
        let s = &self.search;
        GrepQuery::new(
            &self.query(cx),
            GrepOptions {
                case_sensitive: s.case_sensitive,
                whole_word: s.whole_word,
                regex: s.regex,
                mask: s.mask.read(cx).text().to_string(),
                path: s.folder.read(cx).text().to_string(),
                exclude: self.sources.exclude.clone(),
                search_big_files: self.sources.search_big_files,
                limit: MAX_ROWS,
            },
        )
    }

    fn schedule_search(&mut self, cx: &mut Context<Self>) {
        if self.mode != GotoMode::TextSearch {
            return;
        }
        self.search.generation += 1;
        let generation = self.search.generation;
        self.search.pending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(DEBOUNCE_MS))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.search.generation == generation {
                    this.search_now(cx);
                }
            });
        }));
    }

    fn search_now(&mut self, cx: &mut Context<Self>) {
        // A search of its own: one still running (or a debounced one still
        // waiting) no longer lands.
        self.search.generation += 1;
        let query = match self.grep_query(cx) {
            Ok(q) => q,
            Err(message) => {
                self.search.results = Results::default();
                self.search.error = (!message.is_empty()).then_some(message);
                self.search.searching = false;
                self.rows.clear();
                self.drop_preview();
                cx.notify();
                return;
            }
        };
        self.search.error = None;
        self.search.searching = true;
        let root = self.sources.root.clone();
        let overrides = (self.sources.overrides)(cx);
        let generation = self.search.generation;
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move { Results::search(query, &root, &overrides) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.search.generation != generation {
                    return;
                }
                this.search.results = found;
                this.search.searching = false;
                this.rows = this.match_rows();
                this.selected = 0;
                this.scroll.scroll_to_item(0);
                this.tui_scroll.reset();
                this.update_preview(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// One row per match, as Fleet lists them: the line without its indent,
    /// the match highlighted, `file:line` at the right.
    fn match_rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for file in self.search.results.files() {
            let name = file_name(&file.path);
            for line in &file.lines {
                let trimmed_start = line.text.len() - line.text.trim_start().len();
                let text: String = line.text[trimmed_start..].chars().take(300).collect();
                for r in &line.ranges {
                    let Some(start) = r.start.checked_sub(trimmed_start) else {
                        continue;
                    };
                    let end = r.end.saturating_sub(trimmed_start).min(text.len());
                    let mut highlights = Vec::new();
                    if start < end && text.is_char_boundary(start) && text.is_char_boundary(end) {
                        highlights.push(start..end);
                    }
                    rows.push(Row::Item(GotoItem {
                        title: text.clone().into(),
                        detail: None,
                        right: Some(format!("{name}:{}", line.row + 1).into()),
                        right_tail: None,
                        icon: None,
                        kind: None,
                        target: GotoTarget::TextMatch {
                            path: file.path.clone(),
                            row: line.row,
                            range: r.clone(),
                        },
                        score: 0,
                        highlights,
                        depth: 0,
                        container: false,
                        disabled: false,
                    }));
                }
            }
        }
        rows
    }

    fn toggle_search_option(&mut self, which: usize, cx: &mut Context<Self>) {
        match which {
            0 => self.search.case_sensitive = !self.search.case_sensitive,
            1 => self.search.whole_word = !self.search.whole_word,
            2 => self.search.regex = !self.search.regex,
            _ => {
                self.search.replace_mode = !self.search.replace_mode;
                cx.notify();
                return;
            }
        }
        self.search_now(cx);
    }

    fn replace_all(&mut self, cx: &mut Context<Self>) {
        let Some((query, files)) = self.search.results.to_replace() else {
            return;
        };
        cx.emit(GotoEvent::ReplaceAll {
            query,
            replacement: self.search.replace.read(cx).text().to_string(),
            files,
        });
    }

    fn replace_one(&mut self, cx: &mut Context<Self>) {
        if let Some(Row::Item(GotoItem {
            target: GotoTarget::TextMatch { path, row, range },
            ..
        })) = self.rows.get(self.selected)
        {
            let Some(query) = self.search.results.query().cloned() else {
                return;
            };
            cx.emit(GotoEvent::ReplaceOne {
                query,
                path: path.clone(),
                row: *row,
                range: range.clone(),
                replacement: self.search.replace.read(cx).text().to_string(),
            });
        }
    }

    /// After a replacement the same query runs again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.mode == GotoMode::TextSearch {
            self.schedule_search(cx);
        }
    }

    fn count_text(&self, cx: &App) -> SharedString {
        if let Some(err) = &self.search.error {
            return err.clone().into();
        }
        if self.search.searching {
            return "Searching…".into();
        }
        if self.query(cx).trim().is_empty() {
            return "".into();
        }
        let results: usize = self
            .search
            .results
            .files()
            .iter()
            .map(FileMatches::count)
            .sum();
        let files = self.search.results.files().len();
        if results == 0 {
            "No results".into()
        } else {
            format!("{results} results in {files} files").into()
        }
    }

    // ---- the preview ---------------------------------------------------------------

    fn drop_preview(&mut self) {
        self.preview = None;
        self.preview_place.clear();
    }

    /// Shows the selected row's file in the preview: its own read-only view
    /// on the document, so the file's editor keeps its caret and scroll. The
    /// view stays (and keeps its scroll) while the row shows the same place.
    fn update_preview(&mut self, cx: &mut Context<Self>) {
        if self.sources.preview_hidden || !self.mode.has_preview() {
            self.drop_preview();
            return;
        }
        let Some(Row::Item(item)) = self.rows.get(self.selected) else {
            self.drop_preview();
            return;
        };
        let Some((path, at)) = item.target.preview_location(&self.sources.file_carets) else {
            self.drop_preview();
            return;
        };
        let path = path.to_path_buf();
        let editor = match &self.preview {
            Some((p, e)) if *p == path => e.clone(),
            _ => {
                self.preview_place.clear();
                let Some(document) = (self.open_document)(&path, cx) else {
                    self.drop_preview();
                    return;
                };
                let editor = cx.new(|cx| {
                    let mut e = EditorView::new(document, cx);
                    e.read_only = true;
                    e
                });
                self.preview = Some((path.clone(), editor.clone()));
                editor
            }
        };
        if !self.preview_place.place(&path, &at) {
            return;
        }
        editor.update(cx, |e, cx| match at {
            PreviewLocation::File(caret) => {
                let caret = caret.unwrap_or_default();
                e.goto(caret.row, caret.column, cx);
            }
            PreviewLocation::Symbol(range) => e.select_bytes(range, cx),
            PreviewLocation::TextMatch(row, range) => {
                let text = e.document.read(cx).buffer.text();
                let chars = match_chars(&text, row, &range);
                e.select_range(chars, cx);
            }
        });
    }

    /// The preview's breadcrumb: the path from the root, then the symbol.
    fn breadcrumb(&self) -> Vec<SharedString> {
        let Some(Row::Item(item)) = self.rows.get(self.selected) else {
            return Vec::new();
        };
        let (path, tail) = match &item.target {
            GotoTarget::File(p) => (p, None),
            GotoTarget::Symbol { path, .. } => (path, Some(item.title.clone())),
            GotoTarget::TextMatch { path, .. } => (path, None),
            _ => return Vec::new(),
        };
        let rel = path.strip_prefix(&self.sources.root).unwrap_or(path);
        let mut crumbs: Vec<SharedString> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string().into())
            .collect();
        crumbs.extend(tail);
        crumbs
    }

    // ---- rendering -------------------------------------------------------------------

    fn render_row(
        &self,
        ix: usize,
        row: &Row,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        match row {
            Row::Header(text) => div()
                .h(px(m.goto_header_height))
                .px(px(m.popup_row_pad_x))
                .flex_shrink_0()
                .flex()
                .items_center()
                .text_color(theme.text_secondary)
                .child(text.clone())
                .into_any_element(),
            Row::Separator => div()
                .mt(px(m.goto_separator_above - 2.))
                .mb(px(m.goto_separator_below))
                .h(px(1.))
                .flex_shrink_0()
                .bg(theme.popup_separator)
                .into_any_element(),
            Row::Code(code) => self.render_code_row(ix, code, theme, m, cx),
            Row::Item(item) => {
                let selected = ix == self.selected;
                let entity = cx.entity();
                // A disabled action's title is the shortcut column's grey
                // (measured in Fleet Dark: 154 against the hint's 153).
                let text_color = if item.disabled {
                    theme.list_text_secondary
                } else if selected {
                    theme.list_text_focused
                } else {
                    theme.list_text
                };
                let highlights: Vec<(Range<usize>, HighlightStyle)> = item
                    .highlights
                    .iter()
                    .map(|r| {
                        (
                            r.clone(),
                            HighlightStyle {
                                color: Some(theme.search_match_text),
                                background_color: Some(theme.search_match_bg),
                                ..Default::default()
                            },
                        )
                    })
                    .collect();
                let styled = StyledText::new(item.title.clone()).with_highlights(highlights);
                let indent = item.depth as f32 * m.goto_tree_indent;
                let outline = self.mode == GotoMode::SymbolsInFile;
                div()
                    .h(px(m.goto_row_pitch))
                    .flex_shrink_0()
                    .child(
                        div()
                            .id(ElementId::NamedInteger("goto-row".into(), ix as u64))
                            .h(px(m.goto_row_height))
                            .pl(px(m.popup_row_pad_x + indent))
                            .pr(px(m.popup_row_pad_x))
                            .flex()
                            .items_center()
                            .gap(px(m.popup_row_icon_gap))
                            .rounded(px(m.popup_row_radius))
                            .cursor_pointer()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_color(text_color)
                            // The selection stays where a key or a click
                            // put it in every list: a row under the pointer
                            // is only washed. Fleet's Actions gave it the
                            // selection (`goto-hover`, 2026-12-07); the owner
                            // has it stay there and in Tools (2026-12-08).
                            .when(selected, |d| d.bg(theme.list_bg_focused))
                            .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                            .on_click(move |event, _, cx| {
                                let shift = event.modifiers().shift;
                                let clicks = event.click_count();
                                entity.update(cx, |this, cx| {
                                    this.click(ix, clicks, shift, cx);
                                })
                            })
                            .when(outline, |d| {
                                d.child(div().size(px(m.icon_size)).flex_shrink_0().when(
                                    item.container,
                                    |d| {
                                        d.child(icon(
                                            "expui/general/chevronDown",
                                            m.icon_size,
                                            theme.icon_secondary,
                                        ))
                                    },
                                ))
                            })
                            .children(match item.kind {
                                Some(kind) => Some(
                                    crate::structure_tool::badge(kind, m, theme).into_any_element(),
                                ),
                                None => item.icon.map(|path| {
                                    icon(path, m.icon_size, theme.icon_secondary).into_any_element()
                                }),
                            })
                            .child(div().flex_shrink_0().child(styled))
                            .children(item.detail.clone().map(|d| {
                                div()
                                    .ml(px(m.popup_row_icon_gap))
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_color(theme.list_text_secondary)
                                    .child(crate::label::fitted(d))
                            }))
                            .child(div().flex_1())
                            .when(item.right.is_some() || item.right_tail.is_some(), |d| {
                                // The tail (a recent location's time) stays
                                // whole; `right` takes the ellipsis.
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .max_w(px(m.goto_width * 0.6))
                                        .flex()
                                        .overflow_hidden()
                                        .text_color(theme.text_secondary)
                                        .children(item.right.clone().map(|r| {
                                            div()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .child(crate::label::fitted(r))
                                        }))
                                        .children(item.right_tail.clone().map(|t| {
                                            let t = if item.right.is_some() {
                                                format!("  {t}")
                                            } else {
                                                t.to_string()
                                            };
                                            div().flex_shrink_0().child(SharedString::from(t))
                                        })),
                                )
                            }),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_tabs(
        &self,
        window: &Window,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let current = self.mode.tab();
        let preview_hint = hint_for(cx, "toggle-goto-preview");
        let toggle = entity.clone();
        let press_toggle = entity.clone();
        let toggle_focused = self.stops[STOP_TOGGLE].is_focused(window);
        let window_focused = self.stops[STOP_WINDOW].is_focused(window);
        div()
            .pt(px(m.goto_tab_top - 1.))
            .px(px(m.goto_pad - 1.))
            .h(px(m.goto_tab_top - 1. + m.goto_tab_height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(m.goto_tab_gap))
            .children(Tab::ALL.into_iter().enumerate().map(|(ix, tab)| {
                let selected = tab == current;
                let entity = entity.clone();
                div()
                    .id(ElementId::NamedInteger("goto-tab".into(), ix as u64))
                    .h(px(m.goto_tab_height))
                    .px(px(m.goto_tab_pad_x))
                    .flex()
                    .items_center()
                    .rounded(px(m.panel_tab_radius))
                    .border(px(m.editor_tab_border))
                    .cursor_pointer()
                    .whitespace_nowrap()
                    .map(|d| {
                        if selected {
                            d.bg(theme.tab_bg_selected_focused)
                                .border_color(theme.tab_border_selected_focused)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.tab_text_selected)
                        } else {
                            d.border_color(gpui::transparent_black())
                                .text_color(theme.tab_text)
                                .hover(|s| s.bg(theme.tab_bg_hovered))
                        }
                    })
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| {
                            this.set_mode(tab.mode(), cx);
                            this.focus_handle(cx).focus(window, cx);
                        })
                    })
                    .child(tab.label())
            }))
            .child(div().flex_1())
            .child(crate::focus_cycle::ring(
                crate::focus_cycle::stop(
                    div()
                        .id("goto-preview-toggle")
                        .size(px(m.goto_icon_button))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(m.button_radius))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.ghost_hovered))
                        .map(|d| match preview_hint {
                            Some(h) => d.tooltip(Tooltip::with_detail("Toggle Preview", h)),
                            None => d.tooltip(Tooltip::text("Toggle Preview")),
                        })
                        .on_click(move |_, _, cx| {
                            toggle.update(cx, |this, cx| this.toggle_preview(cx))
                        })
                        .child(icon(
                            "weep/panel-bottom",
                            m.icon_size,
                            if self.sources.preview_hidden {
                                theme.icon_secondary
                            } else {
                                theme.icon_primary
                            },
                        )),
                    &self.stops[STOP_TOGGLE],
                    move |_, cx| press_toggle.update(cx, |this, cx| this.toggle_preview(cx)),
                ),
                toggle_focused,
                m.button_radius,
                theme,
                m,
            ))
            // A stop as Fleet's open-in-panel icon is, though it does
            // nothing yet.
            .child(crate::focus_cycle::ring(
                crate::focus_cycle::stop(
                    div()
                        .id("goto-open-window")
                        .size(px(m.goto_icon_button))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(m.button_radius))
                        .tooltip(Tooltip::text("Open in Window (not yet)"))
                        .child(icon(
                            "expui/general/layout",
                            m.icon_size,
                            theme.icon_secondary,
                        )),
                    &self.stops[STOP_WINDOW],
                    |_, _| {},
                ),
                window_focused,
                m.button_radius,
                theme,
                m,
            ))
    }

    fn render_filters(
        &self,
        window: &Window,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let current = self.mode.filter();
        div()
            .mt(px(m.goto_chip_top_gap + m.focus_outline))
            .px(px(m.goto_pad - 1.))
            .h(px(m.goto_chip_height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(m.goto_chip_gap))
            .children(Filter::ALL.into_iter().enumerate().map(|(ix, filter)| {
                let on = current == Some(filter);
                let entity = entity.clone();
                let press = entity.clone();
                let handle = &self.stops[ix];
                let chip = button(
                    ElementId::NamedInteger("goto-filter".into(), ix as u64),
                    filter.label().into(),
                    if on {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Secondary
                    },
                    handle.is_focused(window),
                    theme,
                    m,
                );
                crate::focus_cycle::stop(chip, handle, move |window, cx| {
                    press.update(cx, |this, cx| this.press_filter(filter, window, cx))
                })
                .on_click(move |_, window, cx| {
                    entity.update(cx, |this, cx| {
                        // The chip that is on turns off: back to everything.
                        let mode = if on {
                            GotoMode::Everything
                        } else {
                            filter.mode()
                        };
                        this.set_mode(mode, cx);
                        this.focus_handle(cx).focus(window, cx);
                    })
                })
            }))
    }

    fn render_field(
        &self,
        focused: bool,
        window: &Window,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let text_search = self.mode == GotoMode::TextSearch;
        let entity = cx.entity();
        let toggle = |id: &'static str, label: &'static str, on: bool, which: usize| {
            let entity = entity.clone();
            toggle_button(id, label, on, theme, m).on_click(move |_, _, cx| {
                entity.update(cx, |this, cx| this.toggle_search_option(which, cx))
            })
        };
        let replace_toggle = {
            let entity = entity.clone();
            div()
                .id("goto-replace-toggle")
                .size(px(m.find_bar_toggle))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(m.button_radius))
                .cursor_pointer()
                .when(self.search.replace_mode, |d| d.bg(theme.toggle_on_bg))
                .when(!self.search.replace_mode, |d| {
                    d.hover(|s| s.bg(theme.toggle_off_bg_hovered))
                })
                .tooltip(Tooltip::text("Replace"))
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| this.toggle_search_option(3, cx))
                })
                .child(icon(
                    "expui/actions/replace",
                    m.icon_size,
                    if self.search.replace_mode {
                        theme.toggle_on_text
                    } else {
                        theme.icon_primary
                    },
                ))
        };
        div()
            .mt(px(m.goto_tab_field_gap))
            .px(px(m.goto_pad - 1.))
            .flex_shrink_0()
            .flex()
            .child(
                frame(focused, window, theme, m)
                    .pl(px(m.goto_pad))
                    .child(div().flex_1().min_w_0().h_full().child(self.input.clone()))
                    .when(text_search, |d| {
                        d.child(toggle(
                            "goto-case",
                            "weep/match-case",
                            self.search.case_sensitive,
                            0,
                        ))
                        .child(div().w(px(m.find_bar_toggle_gap)).flex_shrink_0())
                        .child(toggle(
                            "goto-word",
                            "weep/whole-word",
                            self.search.whole_word,
                            1,
                        ))
                        .child(div().w(px(m.find_bar_toggle_gap)).flex_shrink_0())
                        .child(toggle("goto-regex", "weep/regex", self.search.regex, 2))
                        .child(div().w(px(m.find_bar_toggle_gap)).flex_shrink_0())
                        .child(replace_toggle)
                    }),
            )
    }

    fn render_search_fields(
        &self,
        window: &Window,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let mut out: Vec<gpui::AnyElement> = Vec::new();
        let s = &self.search;
        if s.replace_mode {
            let focused = s.replace.read(cx).is_focused(window);
            out.push(
                div()
                    .mt(px(m.goto_chip_top_gap + m.focus_outline))
                    .px(px(m.goto_pad - 1.))
                    .flex_shrink_0()
                    .flex()
                    .child(
                        frame(focused, window, theme, m)
                            .pl(px(m.goto_pad))
                            .child(div().flex_1().min_w_0().h_full().child(s.replace.clone())),
                    )
                    .into_any_element(),
            );
        }
        let folder_focused = s.folder.read(cx).is_focused(window);
        let mask_focused = s.mask.read(cx).is_focused(window);
        let gap = if s.replace_mode {
            m.goto_block_gap
        } else {
            m.goto_chip_top_gap + m.focus_outline
        };
        out.push(
            div()
                .mt(px(gap))
                .px(px(m.goto_pad - 1.))
                .flex_shrink_0()
                .flex()
                .gap(px(m.goto_block_gap))
                .child(
                    // Fleet: the folder field 492 wide beside the 164 px mask (batch 7).
                    frame(folder_focused, window, theme, m)
                        .flex_none()
                        .w(px(m.goto_width
                            - 2. * m.goto_pad
                            - m.search_mask_width
                            - m.goto_block_gap
                            - 2.))
                        .flex_basis(px(m.goto_width
                            - 2. * m.goto_pad
                            - m.search_mask_width
                            - m.goto_block_gap
                            - 2.))
                        .pl(px(m.goto_pad))
                        .child(div().flex_1().min_w_0().h_full().child(s.folder.clone()))
                        .child(icon(
                            "expui/nodes/folder",
                            m.icon_size,
                            theme.icon_secondary,
                        )),
                )
                .child(
                    frame(mask_focused, window, theme, m)
                        .flex_none()
                        .w(px(m.search_mask_width))
                        .flex_basis(px(m.search_mask_width))
                        .pl(px(m.goto_pad))
                        .child(div().flex_1().min_w_0().h_full().child(s.mask.clone())),
                )
                .into_any_element(),
        );
        out.push(
            div()
                .h(px(if self.search_idle(cx) || self.search_nothing(cx) {
                    0.
                } else {
                    m.search_count_row
                }))
                .overflow_hidden()
                .px(px(m.goto_pad - 1. + m.popup_row_pad_x))
                .flex_shrink_0()
                .flex()
                .items_center()
                .text_color(if s.error.is_some() {
                    theme.text_dangerous
                } else {
                    theme.text_secondary
                })
                .whitespace_nowrap()
                .child(self.count_text(cx))
                .into_any_element(),
        );
        out
    }

    /// The vertical space the blocks above the list take, inside the border.
    /// With nothing typed and nothing found, Fleet's Text Search popup is
    /// just its fields (ninth pass): no count row, list or preview.
    fn search_idle(&self, cx: &App) -> bool {
        self.mode == GotoMode::TextSearch
            && self.search.results.is_empty()
            && self.input.read(cx).text().trim().is_empty()
    }

    /// Text Search with a query and no match (or none yet while the next
    /// search runs): Fleet's popup shrinks to "Nothing found" under the
    /// fields, with no count row (start-gaps lane).
    fn search_nothing(&self, cx: &App) -> bool {
        self.mode == GotoMode::TextSearch
            && self.search.results.is_empty()
            && self.search.error.is_none()
            && !self.input.read(cx).text().trim().is_empty()
    }

    /// The link under "Nothing found" when a filter is set.
    fn widen(&self, cx: &App) -> Option<weep_search::Widen> {
        weep_search::Widen::of(
            self.search.folder.read(cx).text(),
            self.search.mask.read(cx).text(),
        )
    }

    /// The link's click: the filters it names emptied, the search run again.
    fn widen_search(&mut self, widen: weep_search::Widen, cx: &mut Context<Self>) {
        let (folder, mask) = widen.clears();
        if folder {
            self.search
                .folder
                .update(cx, |f, cx| f.set_text_at_end("", cx));
        }
        if mask {
            self.search
                .mask
                .update(cx, |f, cx| f.set_text_at_end("", cx));
        }
        self.search_now(cx);
    }

    fn list_top(&self, m: &Metrics, idle: bool) -> f32 {
        let mut y =
            m.goto_tab_top - 1. + m.goto_tab_height + m.goto_tab_field_gap + m.goto_field_height;
        match self.mode {
            GotoMode::Everything
            | GotoMode::Files
            | GotoMode::Symbols
            | GotoMode::SymbolsInFile
            | GotoMode::RecentLocations => {
                y += m.goto_chip_top_gap + m.focus_outline + m.goto_chip_height + m.goto_block_gap;
            }
            GotoMode::TextSearch => {
                if self.search.replace_mode {
                    y += m.goto_chip_top_gap
                        + m.focus_outline
                        + m.goto_field_height
                        + m.goto_block_gap;
                } else {
                    y += m.goto_chip_top_gap + m.focus_outline;
                }
                y += m.goto_field_height + if idle { 0. } else { m.search_count_row };
            }
            // A list led by a header ("Active" in Tools) starts 6 under the
            // ring, as the filter buttons do; a bare list 10 (M10 pass).
            GotoMode::Tools => {
                y += m.goto_chip_top_gap + m.focus_outline;
            }
            GotoMode::Actions | GotoMode::Workspaces | GotoMode::Snippets | GotoMode::Git => {
                y += m.goto_list_field_gap + m.focus_outline;
            }
        }
        y
    }

    fn rows_height(&self, m: &Metrics) -> f32 {
        self.rows
            .iter()
            .map(|r| match r {
                Row::Header(_) => m.goto_header_height,
                Row::Separator => m.goto_separator_above - 2. + 1. + m.goto_separator_below,
                Row::Item(_) => m.goto_row_pitch,
                Row::Code(_) => m.goto_code_row_pitch,
            })
            .sum()
    }
}

impl Render for GotoPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if Skin::current(cx) == Skin::Tui {
            return self.render_tui(window, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let mut m = *cx.global::<Metrics>();
        // The chips' border on whole device pixels, as the tabs' (theme.rs, EDITOR_TAB_BORDER).
        m.editor_tab_border = f32::from(crate::theme::device_line(window, m.editor_tab_border));
        let viewport = window.viewport_size();
        let margin = px(m.island_margin);
        let width = px(m.goto_width).min(viewport.width - margin * 2.);
        let left = (viewport.width - width) / 2.;
        let max_height = px(m.goto_max_height).min(viewport.height - px(m.goto_top) - margin);
        let idle = self.search_idle(cx);
        let nothing = self.search_nothing(cx);
        let list_top = self.list_top(&m, idle || nothing);
        let rows_height = self.rows_height(&m);
        let full = self.mode.full_height() && !idle && !nothing;
        let height = if nothing {
            px(list_top + m.search_nothing_height + 2.).min(max_height)
        } else if full {
            max_height
        } else {
            let bottom = if idle {
                m.search_idle_bottom_pad
            } else {
                m.goto_bottom_pad
            };
            px(list_top + rows_height + bottom + 2.).min(max_height)
        };
        let show_preview = full
            && !self.sources.preview_hidden
            && self.mode.has_preview()
            && !self.selected_is_kind();
        self.preview_shown = show_preview && self.preview.is_some();
        let preview_focused = self.stops[STOP_PREVIEW].is_focused(window);
        let replace_buttons = self.mode == GotoMode::TextSearch && self.search.replace_mode;
        // Under the list: the preview box and, in replace mode, the buttons.
        let inner_height = f32::from(height) - 2.;
        let below = if replace_buttons {
            m.button_height + 2. * m.goto_buttons_pad
        } else if show_preview {
            m.goto_preview_bottom_pad
        } else {
            0.
        };
        let avail = (inner_height - list_top - below).max(0.);
        let preview_height = if show_preview {
            (avail - m.goto_block_gap).max(0.) * GOTO_PREVIEW_SHARE
        } else {
            0.
        };
        let list_height = if nothing {
            m.search_nothing_height
        } else if full {
            (avail - preview_height - if show_preview { m.goto_block_gap } else { 0. }).max(0.)
        } else {
            // A list as tall as its rows (Tools, Actions) ends at the popup's
            // cap in a low window and scrolls from there.
            rows_height.min((avail - m.goto_bottom_pad).max(0.))
        };
        let field_focused = self.input.read(cx).is_focused(window);
        let rows: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .map(|(ix, row)| self.render_row(ix, row, &theme, &m, cx))
            .collect();
        let empty = self.rows.is_empty();
        let empty_text: SharedString = match self.mode {
            GotoMode::TextSearch => "".into(),
            // M12: the Git rows are still being read (WEEP's words).
            _ if self.git_reading() => "Reading branches and commits…".into(),
            _ => "Nothing found".into(),
        };
        // Text Search that found nothing: the words, and with a filter set
        // Fleet's link that drops it (`link.text.default`); blank while the
        // next search runs.
        let nothing_lines: Vec<gpui::AnyElement> = if nothing && !self.search.searching {
            let line = || {
                div()
                    .h(px(m.search_nothing_line))
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
            };
            let mut lines = vec![line()
                .text_color(theme.text_tertiary)
                .child("Nothing found")
                .into_any_element()];
            if let Some(widen) = self.widen(cx) {
                let click = cx.entity();
                lines.push(
                    line()
                        .id("goto-widen")
                        .text_color(theme.link)
                        .cursor_pointer()
                        .child(widen.label())
                        .on_click(move |_, _, cx| {
                            click.update(cx, |this, cx| this.widen_search(widen, cx))
                        })
                        .into_any_element(),
                );
            }
            lines
        } else {
            Vec::new()
        };
        let crumbs = self.breadcrumb();
        let preview = self.preview.clone();
        let close = cx.entity();
        let entity = cx.entity();
        deferred(
            div()
                .id("goto-panel")
                .key_context("Popup Goto")
                .track_focus(&self.focus_handle)
                .on_action(cx.listener(Self::up))
                .on_action(cx.listener(Self::down))
                .on_action(cx.listener(Self::page_up))
                .on_action(cx.listener(Self::page_down))
                .on_action(cx.listener(Self::debug_selected))
                .on_action(cx.listener(Self::popup_tab))
                .on_action(cx.listener(Self::popup_back_tab))
                .on_action(cx.listener(|_, _: &PopupCancel, _, cx| cx.emit(GotoEvent::Cancel)))
                .capture_action(cx.listener(Self::location_delete))
                .capture_action(cx.listener(Self::location_backspace))
                .on_mouse_down_out(move |_, _, cx| {
                    close.update(cx, |_, cx| cx.emit(GotoEvent::Cancel));
                })
                .occlude()
                .absolute()
                .left(left)
                .top(px(m.goto_top))
                .w(width)
                .h(height)
                .flex()
                .flex_col()
                .rounded(px(m.popup_radius))
                .border_1()
                .border_color(theme.popup_border)
                .bg(theme.popup_goto_bg)
                .font_family(theme.ui_font.clone())
                .text_size(px(m.ui_font_size))
                .text_color(theme.popup_text)
                .overflow_hidden()
                .shadow(vec![BoxShadow {
                    color: theme.shadow_medium,
                    offset: point(px(0.), px(m.popup_shadow_offset_y)),
                    blur_radius: px(m.popup_shadow_blur),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .map(|d| {
                    if let Some(title) = self.mode.title() {
                        d.child(
                            div()
                                .pt(px(m.goto_tab_top - 1.))
                                .px(px(m.goto_pad - 1. + m.goto_tab_pad_x))
                                .h(px(m.goto_tab_top - 1. + m.goto_tab_height))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_bright)
                                .child(title),
                        )
                    } else {
                        d.child(self.render_tabs(window, &theme, &m, cx))
                    }
                })
                .child(self.render_field(field_focused, window, &theme, &m, cx))
                .when(
                    self.mode.tab() == Tab::Goto && self.mode.title().is_none(),
                    |d| d.child(self.render_filters(window, &theme, &m, cx)),
                )
                .when(self.mode == GotoMode::RecentLocations, |d| {
                    d.child(self.render_location_chips(&theme, &m, cx))
                })
                .when(self.mode == GotoMode::TextSearch, |d| {
                    d.children(self.render_search_fields(window, &theme, &m, cx))
                })
                .child(
                    div()
                        .mt(px(match self.mode {
                            GotoMode::TextSearch => 0.,
                            GotoMode::Tools => m.goto_chip_top_gap + m.focus_outline,
                            GotoMode::Actions
                            | GotoMode::Workspaces
                            | GotoMode::Snippets
                            | GotoMode::Git => m.goto_list_field_gap + m.focus_outline,
                            _ => m.goto_block_gap,
                        }))
                        .px(px(m.goto_pad - 1.))
                        .h(px(list_height))
                        .flex_shrink_0()
                        .map(|d| {
                            if nothing {
                                d.pt(px(m.search_nothing_drop))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .children(nothing_lines)
                            } else if empty {
                                d.flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(theme.text_secondary)
                                    .child(empty_text)
                            } else {
                                d.relative()
                                    .child(
                                        div()
                                            .id("goto-list")
                                            .size_full()
                                            .overflow_y_scroll()
                                            .track_scroll(&self.scroll)
                                            .flex()
                                            .flex_col()
                                            .children(rows),
                                    )
                                    .child(popup_scrollbar(
                                        "goto-scrollbar",
                                        &self.scroll,
                                        &theme,
                                        &m,
                                    ))
                            }
                        }),
                )
                .when(show_preview, |d| {
                    let open = entity.clone();
                    let frame = crate::focus_cycle::stop(
                        div()
                            .mt(px(m.goto_block_gap))
                            .mx(px(m.goto_pad - 1.))
                            .h(px(preview_height))
                            .flex_shrink_0()
                            .relative()
                            .flex()
                            .flex_col()
                            .rounded(px(m.goto_preview_radius))
                            .bg(theme.island_background),
                        &self.stops[STOP_PREVIEW],
                        // Enter on the preview opened the item and closed
                        // Goto in the probe (§ Surprises, 4).
                        move |_, cx| open.update(cx, |this, cx| this.open_selected(false, cx)),
                    );
                    // Its ring, and the badge the probe saw on it.
                    let frame = crate::focus_cycle::ring(
                        frame,
                        preview_focused,
                        m.goto_preview_radius,
                        &theme,
                        &m,
                    )
                    .when(preview_focused, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(m.goto_pad))
                                .right(px(m.goto_pad))
                                .px(px(m.popup_row_pad_x))
                                .rounded(px(m.button_radius))
                                .border_1()
                                .border_color(theme.popup_border)
                                .bg(theme.popup_bg)
                                .text_color(theme.text_secondary)
                                .whitespace_nowrap()
                                .child("Press Enter to focus Editor"),
                        )
                    });
                    d.child(
                        frame.child(
                            div()
                                .size_full()
                                .flex()
                                .flex_col()
                                .rounded(px(m.goto_preview_radius))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .relative()
                                        .children(preview.clone().map(|(_, editor)| editor))
                                        // The field keeps the keyboard: clicks on the preview go
                                        // nowhere but to its scroll bar, the wheel scrolls it.
                                        .child(
                                            div()
                                                .absolute()
                                                .inset_0()
                                                .block_mouse_except_scroll()
                                                .on_mouse_down(
                                                    gpui::MouseButton::Left,
                                                    move |event, _, cx| {
                                                        if let Some((_, editor)) = &preview {
                                                            editor.update(cx, |e, cx| {
                                                                e.press_bar(event, cx);
                                                            });
                                                        }
                                                    },
                                                ),
                                        ),
                                )
                                .when(!crumbs.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .h(px(m.goto_preview_footer))
                                            .px(px(m.goto_pad + m.popup_row_pad_x))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .text_color(theme.text_secondary)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .children(crumbs.into_iter().enumerate().flat_map(
                                                |(i, c)| {
                                                    let mut parts = Vec::new();
                                                    if i > 0 {
                                                        parts.push(
                                                            div()
                                                                .px(px(7. * m.zoom))
                                                                .text_color(theme.text_tertiary)
                                                                .child("/"),
                                                        );
                                                    }
                                                    parts.push(div().child(c));
                                                    parts
                                                },
                                            )),
                                    )
                                }),
                        ),
                    )
                })
                .when(replace_buttons, |d| {
                    let one = entity.clone();
                    let all = entity.clone();
                    d.child(
                        div()
                            .mt(px(m.goto_buttons_pad))
                            .px(px(m.goto_pad - 1.))
                            .h(px(m.button_height))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .gap(px(m.goto_button_gap))
                            .child(
                                button(
                                    "goto-replace-one",
                                    "Replace".into(),
                                    ButtonKind::Secondary,
                                    false,
                                    &theme,
                                    &m,
                                )
                                .on_click(move |_, _, cx| {
                                    one.update(cx, |this, cx| this.replace_one(cx))
                                }),
                            )
                            .child(
                                button(
                                    "goto-replace-all",
                                    "Replace All".into(),
                                    ButtonKind::Secondary,
                                    false,
                                    &theme,
                                    &m,
                                )
                                .on_click(move |_, _, cx| {
                                    all.update(cx, |this, cx| this.replace_all(cx))
                                }),
                            ),
                    )
                }),
        )
        .into_any_element()
    }
}

impl GotoPanel {
    /// A pixel value for tests of the layout arithmetic.
    #[allow(dead_code)]
    fn px_of(v: f32) -> Pixels {
        px(v)
    }
}

// ---- the tui skin ------------------------------------------------------------------

impl GotoPanel {
    fn tui_glyph(item: &GotoItem, theme: &Theme) -> Option<(&'static str, gpui::Hsla)> {
        match &item.target {
            GotoTarget::File(_) => Some(skin::file_glyph(&item.title, theme)),
            // A match has no icon; a recent location (M12) its file's.
            GotoTarget::TextMatch { .. } => item.icon.map(|p| icon_glyph(p, theme)),
            GotoTarget::Workspace(_) => Some(("□", theme.text_secondary)),
            t => Self::kind_glyph(t, theme).or_else(|| item.icon.map(|p| icon_glyph(p, theme))),
        }
    }

    /// The tabs set into the top edge: ` Goto ` and the rest with a cell of
    /// frame line between them, the active one filled.
    fn render_tui_tabs(
        &self,
        theme: &Theme,
        cell: Cell,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let bg = theme.popup_goto_bg;
        if let Some(title) = self.mode.title() {
            return vec![skin::title(title, theme.text_primary)];
        }
        let current = self.mode.tab();
        let mut out = Vec::new();
        for (ix, tab) in Tab::ALL.into_iter().enumerate() {
            if ix > 0 {
                out.push(div().w(cell.cols(1)).flex_shrink_0().into_any_element());
            }
            let on = tab == current;
            let entity = cx.entity();
            let text = format!(" {} ", tab.label());
            out.push(
                div()
                    .id(ElementId::NamedInteger("goto-tab".into(), ix as u64))
                    .flex_shrink_0()
                    .w(cell.cols(Cell::text_cols(&text)))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .map(|d| {
                        if on {
                            d.bg(theme.tab_bg_selected_focused)
                                .text_color(theme.tab_text_selected)
                                .font_weight(FontWeight::BOLD)
                        } else {
                            d.bg(bg)
                                .text_color(theme.tab_text)
                                .hover(|s| s.bg(theme.tab_bg_hovered))
                        }
                    })
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| {
                            this.set_mode(tab.mode(), cx);
                            this.focus_handle(cx).focus(window, cx);
                        })
                    })
                    .child(SharedString::from(text))
                    .into_any_element(),
            );
        }
        out
    }

    /// The scope chips: ` Files  Symbols  Symbols in File `, the active one filled.
    fn render_tui_filters(&self, theme: &Theme, cell: Cell, cx: &Context<Self>) -> gpui::Div {
        let current = self.mode.filter();
        div()
            .h(px(cell.h))
            .flex_shrink_0()
            .flex()
            .pl(cell.cols(1))
            .children(
                Filter::ALL
                    .into_iter()
                    .enumerate()
                    .flat_map(|(ix, filter)| {
                        let on = current == Some(filter);
                        let entity = cx.entity();
                        let text = format!(" {} ", filter.label());
                        [
                            div()
                                .id(ElementId::NamedInteger("goto-filter".into(), ix as u64))
                                .flex_shrink_0()
                                .w(cell.cols(Cell::text_cols(&text)))
                                .whitespace_nowrap()
                                .cursor_pointer()
                                .map(|d| {
                                    if on {
                                        d.bg(theme.toggle_on_bg).text_color(theme.toggle_on_text)
                                    } else {
                                        d.text_color(theme.text_secondary)
                                            .hover(|s| s.bg(theme.list_bg_hovered))
                                    }
                                })
                                .on_click(move |_, window, cx| {
                                    entity.update(cx, |this, cx| {
                                        let mode = if on {
                                            GotoMode::Everything
                                        } else {
                                            filter.mode()
                                        };
                                        this.set_mode(mode, cx);
                                        this.focus_handle(cx).focus(window, cx);
                                    })
                                })
                                .child(SharedString::from(text))
                                .into_any_element(),
                            div().w(cell.cols(1)).flex_shrink_0().into_any_element(),
                        ]
                    }),
            )
    }

    /// The rows above the list, inside the frame: the query, the scope
    /// chips (Goto) or the replace and scope fields (Text Search).
    fn render_tui_head(
        &self,
        window: &Window,
        theme: &Theme,
        cell: Cell,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        use crate::list_popup::{tui_gap, tui_input_row, tui_toggle};
        let mut out = Vec::new();
        let entity = cx.entity();
        let s = &self.search;
        let mut trailing = Vec::new();
        if self.mode == GotoMode::TextSearch {
            let options = [
                ("Aa", s.case_sensitive, 0usize),
                ("W", s.whole_word, 1),
                (".*", s.regex, 2),
                ("↪", s.replace_mode, 3),
            ];
            for (label, on, which) in options {
                let entity = entity.clone();
                trailing.push(tui_gap(cell, 1));
                trailing.push(
                    tui_toggle(
                        ElementId::NamedInteger("goto-option".into(), which as u64),
                        label,
                        on,
                        theme,
                        cell,
                    )
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| this.toggle_search_option(which, cx))
                    })
                    .into_any_element(),
                );
            }
            trailing.push(tui_gap(cell, 1));
        }
        out.push(
            tui_input_row(
                "›",
                self.input.read(cx).is_focused(window),
                self.input.clone(),
                trailing,
                theme,
                cell,
            )
            .into_any_element(),
        );
        if self.mode.tab() == Tab::Goto && self.mode.title().is_none() {
            out.push(self.render_tui_filters(theme, cell, cx).into_any_element());
        }
        if self.mode == GotoMode::RecentLocations {
            out.push(
                self.render_tui_location_chips(theme, cell, cx)
                    .into_any_element(),
            );
        }
        if self.mode == GotoMode::TextSearch {
            if s.replace_mode {
                let one = entity.clone();
                let all = entity.clone();
                out.push(
                    tui_input_row(
                        "↪",
                        s.replace.read(cx).is_focused(window),
                        s.replace.clone(),
                        vec![
                            tui_gap(cell, 1),
                            skin::button("goto-replace-one", "Replace", false, theme, cell)
                                .on_click(move |_, _, cx| {
                                    one.update(cx, |this, cx| this.replace_one(cx))
                                })
                                .into_any_element(),
                            tui_gap(cell, 1),
                            skin::button("goto-replace-all", "All", false, theme, cell)
                                .on_click(move |_, _, cx| {
                                    all.update(cx, |this, cx| this.replace_all(cx))
                                })
                                .into_any_element(),
                        ],
                        theme,
                        cell,
                    )
                    .into_any_element(),
                );
            }
            let label = |text: &'static str| {
                div()
                    .flex_shrink_0()
                    .w(cell.cols(Cell::text_cols(text)))
                    .bg(theme.popup_goto_bg)
                    .text_color(theme.text_tertiary)
                    .child(text)
                    .into_any_element()
            };
            let scope_focused =
                s.folder.read(cx).is_focused(window) || s.mask.read(cx).is_focused(window);
            out.push(
                tui_input_row(
                    // The toolbar's painted lens: the font has no `⌕` (rule 3).
                    crate::toolbar::paint_search(
                        cell,
                        if scope_focused {
                            theme.input_focus_border
                        } else {
                            theme.text_tertiary
                        },
                    ),
                    scope_focused,
                    s.folder.clone(),
                    vec![
                        label(" mask "),
                        div()
                            .w(cell.cols(16))
                            .flex_shrink_0()
                            .h_full()
                            .child(s.mask.clone())
                            .into_any_element(),
                    ],
                    theme,
                    cell,
                )
                .into_any_element(),
            );
        }
        out
    }

    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        use crate::list_popup::{tui_heading, tui_max_rows, tui_top};
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let bg = theme.popup_goto_bg;
        let idle = self.search_idle(cx);
        let nothing = self.search_nothing(cx);
        let full = self.mode.full_height() && !idle && !nothing;
        let show_preview = full
            && !self.sources.preview_hidden
            && self.mode.has_preview()
            && !self.selected_is_kind();
        let all_cols = Cell::fit(window.viewport_size().width, cell.w);
        let share = if show_preview { 0.8 } else { 0.6 };
        let cols = ((all_cols as f32 * share).round() as usize)
            .max(48)
            .min(all_cols.saturating_sub(2))
            .max(12);
        // The rows to list: separators go (the next heading is a rule), and
        // a heading at the top is set into the frame's rule instead.
        let mut shown: Vec<usize> = (0..self.rows.len())
            .filter(|ix| !matches!(self.rows[*ix], Row::Separator))
            .collect();
        let mut rule_title: Option<SharedString> = None;
        if let Some(Row::Header(text)) = shown.first().map(|ix| &self.rows[*ix]) {
            rule_title = Some(text.clone());
            shown.remove(0);
        }
        if self.mode == GotoMode::TextSearch && !nothing {
            let count = self.count_text(cx);
            rule_title = (!count.is_empty()).then_some(count);
        }
        // Nothing found: its line, and the link's when a filter is set.
        let widen = if nothing { self.widen(cx) } else { None };
        let head = self.render_tui_head(window, &theme, cell, cx);
        let head_rows = head.len();
        let max_rows = tui_max_rows(cell, &m, window);
        let room = max_rows.saturating_sub(head_rows + 3).max(1);
        let list_rows = if idle {
            0
        } else if nothing {
            1 + usize::from(widen.is_some())
        } else if full {
            room
        } else {
            shown.len().clamp(1, room)
        };
        let rule_row = 1 + head_rows;
        let rows = if idle {
            head_rows + 2
        } else {
            rule_row + 1 + list_rows + 1
        };
        let list_cols = if show_preview {
            ((cols - 3) * 2 / 5).max(10)
        } else {
            cols - 2
        };
        let vcol = 1 + list_cols;
        let preview_cols = cols.saturating_sub(vcol + 2);
        let selected_pos = shown
            .iter()
            .position(|ix| *ix == self.selected)
            .unwrap_or(0);
        // M12: a recent location's code comes into view with its row.
        let follow = match self.mode {
            GotoMode::RecentLocations => {
                let end = self.location_end(self.selected);
                let end_pos = shown
                    .iter()
                    .position(|ix| *ix == end)
                    .unwrap_or(selected_pos);
                if end_pos >= self.tui_scroll.top + list_rows && selected_pos >= self.tui_scroll.top
                {
                    end_pos
                } else {
                    selected_pos
                }
            }
            _ => selected_pos,
        };
        self.tui_scroll.follow(follow, shown.len(), list_rows);
        let top = self.tui_scroll.top;
        let total = shown.len();
        let entity = cx.entity();
        let list: Vec<gpui::AnyElement> = shown
            .iter()
            .skip(top)
            .take(list_rows)
            .map(|&ix| match &self.rows[ix] {
                Row::Header(text) => tui_heading(text.clone(), list_cols, bg, &theme, cell, m),
                Row::Separator => div().into_any_element(),
                Row::Code(code) => self.render_tui_code_row(ix, code, list_cols, &theme, cell, cx),
                Row::Item(item) => {
                    let outline = self.mode == GotoMode::SymbolsInFile;
                    let mut row = TuiRow::text(item.title.clone());
                    row.glyph = Self::tui_glyph(item, &theme);
                    row.highlights = item.highlights.clone();
                    row.detail = item.detail.clone();
                    row.right = item.right.clone();
                    row.right_tail = item.right_tail.clone();
                    row.dim = item.disabled;
                    row.indent = if outline { item.depth * 2 } else { 0 };
                    let click = entity.clone();
                    tui_row(
                        ElementId::NamedInteger("goto-row".into(), ix as u64),
                        row,
                        list_cols,
                        ix == self.selected,
                        cell,
                        &theme,
                    )
                    .on_click(move |event, _, cx| {
                        let shift = event.modifiers().shift;
                        let clicks = event.click_count();
                        click.update(cx, |this, cx| this.click(ix, clicks, shift, cx))
                    })
                    .into_any_element()
                }
            })
            .collect();
        let empty = list.is_empty();
        let list_area = div()
            .id("goto-list")
            .w(cell.cols(list_cols))
            .h(cell.rows(list_rows))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .on_scroll(cx.listener(move |this, e, _, cx| {
                if this.tui_scroll.wheel(e, cell, total, list_rows) {
                    cx.notify();
                }
            }))
            .map(|d| {
                if nothing {
                    let click = entity.clone();
                    let searching = self.search.searching;
                    d.items_center()
                        .when(!searching, |d| {
                            d.child(
                                div()
                                    .h(px(cell.h))
                                    .text_color(theme.text_tertiary)
                                    .child("Nothing found"),
                            )
                        })
                        .children(widen.filter(|_| !searching).map(|widen| {
                            div()
                                .id("goto-widen")
                                .h(px(cell.h))
                                .text_color(theme.link)
                                .cursor_pointer()
                                .child(widen.label())
                                .on_click(move |_, _, cx| {
                                    click.update(cx, |this, cx| this.widen_search(widen, cx))
                                })
                        }))
                } else if empty && self.mode != GotoMode::TextSearch {
                    d.items_center()
                        .justify_center()
                        .text_color(theme.text_tertiary)
                        .child(if self.git_reading() {
                            "Reading branches and commits…"
                        } else {
                            "Nothing found"
                        })
                } else {
                    d.children(list)
                }
            });
        let preview = self.preview.clone().filter(|_| show_preview);
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .children(head)
            .when(!idle, |d| {
                d.child(div().h(px(cell.h)).flex_shrink_0()).child(
                    div().flex().child(list_area).when(show_preview, |d| {
                        d.child(div().w(cell.cols(1)).flex_shrink_0()).child(
                            div()
                                .relative()
                                .w(cell.cols(preview_cols))
                                .h(cell.rows(list_rows))
                                .flex_shrink_0()
                                .overflow_hidden()
                                .children(preview.map(|(_, editor)| editor))
                                // The field keeps the keyboard: clicks on the preview go
                                // nowhere, the wheel scrolls it.
                                .child(div().absolute().inset_0().block_mouse_except_scroll()),
                        )
                    }),
                )
            })
            .into_any_element();
        let frame_color = theme.border_focused;
        let vrule = show_preview.then(|| {
            gpui::canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    skin::paint_vrule(
                        window,
                        bounds.origin,
                        cell,
                        vcol,
                        rule_row,
                        rows - 1,
                        frame_color,
                        &m,
                    );
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        let toggle = entity.clone();
        let preview_mark = (self.mode.has_preview()).then(|| {
            let text = if self.sources.preview_hidden {
                " □ preview "
            } else {
                " ■ preview "
            };
            div()
                .id("goto-preview-toggle")
                .cursor_pointer()
                .whitespace_nowrap()
                .text_color(theme.text_secondary)
                .hover(|s| s.bg(theme.list_bg_hovered))
                .on_click(move |_, _, cx| toggle.update(cx, |this, cx| this.toggle_preview(cx)))
                .child(text)
                .into_any_element()
        });
        let crumbs = if show_preview {
            self.breadcrumb()
                .iter()
                .map(|c| c.to_string())
                .collect::<Vec<_>>()
                .join("/")
        } else {
            String::new()
        };
        let hint_cols = if show_preview {
            vcol.saturating_sub(3)
        } else {
            cols.saturating_sub(4)
        };
        let hints: &[(&str, &str)] = match self.mode {
            GotoMode::TextSearch if idle => &[("⏎", "search"), ("⇥", "next tab"), ("esc", "close")],
            GotoMode::Workspaces => &[("⏎", "open"), ("esc", "close")],
            GotoMode::Snippets => &[("⏎", "insert"), ("esc", "close")],
            GotoMode::Git => &[("⏎", "open"), ("esc", "close")],
            GotoMode::RecentLocations => &[("⏎", "open"), ("del", "remove"), ("esc", "close")],
            _ => &[("⏎", "open"), ("⇥", "next tab"), ("esc", "close")],
        };
        let tabs = self.render_tui_tabs(&theme, cell, cx);
        let close = cx.entity();
        let left = skin::centred_x(window.viewport_size().width, cols, cell);
        let boxed = skin::boxed(
            cell,
            cols,
            rows,
            Vec::new(),
            if idle { Vec::new() } else { vec![rule_row] },
            body,
            bg,
            frame_color,
            &theme,
            m,
        )
        .occlude()
        .children(vrule)
        .child(
            div()
                .absolute()
                .top_0()
                .left(cell.cols(2))
                .h(px(cell.h))
                .max_w(cell.cols(cols.saturating_sub(16)))
                .overflow_hidden()
                .flex()
                .children(tabs),
        )
        .when_some(preview_mark, |d, mark| {
            d.child(skin::edge_strip_end(cell, 0, vec![mark], bg))
        })
        .when_some(rule_title.filter(|_| !idle), |d, t| {
            d.child(skin::edge_strip(
                cell,
                rule_row,
                2,
                list_cols.saturating_sub(2),
                vec![skin::title(
                    skin::fit_text(&t, list_cols.saturating_sub(4)),
                    if self.search.error.is_some() {
                        theme.text_dangerous
                    } else {
                        theme.text_tertiary
                    },
                )],
                bg,
            ))
        })
        .child(skin::edge_strip(
            cell,
            rows - 1,
            2,
            hint_cols,
            skin::hints(hints, &theme),
            bg,
        ))
        .when(!crumbs.is_empty(), |d| {
            d.child(skin::edge_strip_end(
                cell,
                rows - 1,
                vec![skin::title(
                    skin::fit_text(&crumbs, preview_cols.saturating_sub(4)),
                    theme.text_secondary,
                )],
                bg,
            ))
        })
        .when(!idle, |d| {
            d.child(tui_scrollbar(
                cell,
                if show_preview { vcol } else { cols - 1 },
                rule_row + 1,
                rows - 1,
                top,
                list_rows,
                total,
                &theme,
                m,
            ))
        });
        deferred(
            div()
                .id("goto-panel")
                .key_context("Popup Goto")
                .track_focus(&self.focus_handle)
                .on_action(cx.listener(Self::up))
                .on_action(cx.listener(Self::down))
                .on_action(cx.listener(Self::page_up))
                .on_action(cx.listener(Self::page_down))
                .on_action(cx.listener(Self::debug_selected))
                .on_action(cx.listener(Self::popup_tab))
                .on_action(cx.listener(Self::popup_back_tab))
                .on_action(cx.listener(|_, _: &PopupCancel, _, cx| cx.emit(GotoEvent::Cancel)))
                .capture_action(cx.listener(Self::location_delete))
                .capture_action(cx.listener(Self::location_backspace))
                .on_mouse_down_out(move |_, _, cx| {
                    close.update(cx, |_, cx| cx.emit(GotoEvent::Cancel));
                })
                .absolute()
                .left(left)
                .top(cell.rows(tui_top(cell, &m)))
                .child(boxed),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beside_a_preview_one_click_selects_and_two_go() {
        assert!(!click_goes(true, 1));
        assert!(click_goes(true, 2));
        assert!(click_goes(true, 3));
        assert!(click_goes(false, 1));
    }

    #[test]
    fn an_open_files_preview_is_at_its_caret_and_a_closed_ones_at_its_start() {
        let open = PathBuf::from("src/main.rs");
        let closed = PathBuf::from("src/lib.rs");
        let caret = weep_text::Point::new(5, 10);
        let carets = HashMap::from([(open.clone(), caret)]);
        assert_eq!(
            GotoTarget::File(open.clone()).preview_location(&carets),
            Some((open.as_path(), PreviewLocation::File(Some(caret))))
        );
        assert_eq!(
            GotoTarget::File(closed.clone()).preview_location(&carets),
            Some((closed.as_path(), PreviewLocation::File(None)))
        );
        // A symbol or a match shows its own place, whatever the caret.
        let symbol = GotoTarget::Symbol {
            path: open.clone(),
            range: 80..89,
        };
        assert_eq!(
            symbol.preview_location(&carets),
            Some((open.as_path(), PreviewLocation::Symbol(80..89)))
        );
        let hit = GotoTarget::TextMatch {
            path: open.clone(),
            row: 18,
            range: 4..9,
        };
        assert_eq!(
            hit.preview_location(&carets),
            Some((open.as_path(), PreviewLocation::TextMatch(18, 4..9)))
        );
    }

    #[test]
    fn the_preview_keeps_its_scroll_while_its_row_shows_the_same_place() {
        let a = PathBuf::from("a.rs");
        let b = PathBuf::from("b.rs");
        let start = PreviewLocation::File(None);
        let mut place = PreviewPlace::default();
        assert!(place.place(&a, &start));
        // The same file again (the row reselected): no move, the scroll stays.
        assert!(!place.place(&a, &start));
        // Another place in it, or another file, moves it.
        assert!(place.place(&a, &PreviewLocation::Symbol(3..5)));
        assert!(place.place(&b, &PreviewLocation::Symbol(3..5)));
        // A preview gone and back is placed afresh.
        place.clear();
        assert!(place.place(&b, &PreviewLocation::Symbol(3..5)));
    }

    #[test]
    fn a_chord_closes_its_own_list_and_switches_to_another() {
        // Batch 13: Go to Action's chord on the Actions tab closes the panel.
        assert_eq!(GotoMode::Actions.reopen(GotoMode::Actions), Reopen::Close);
        assert_eq!(GotoMode::Files.reopen(GotoMode::Files), Reopen::Close);
        // Estimate: another list's chord shows that list.
        assert_eq!(GotoMode::Actions.reopen(GotoMode::Files), Reopen::Switch);
        assert_eq!(GotoMode::Everything.reopen(GotoMode::Files), Reopen::Switch);
        assert_eq!(GotoMode::Tools.reopen(GotoMode::Actions), Reopen::Switch);
    }
}
