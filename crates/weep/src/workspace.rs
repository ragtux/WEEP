//! The window: Fleet's shell. The toolbar across the top, then the islands
//! (the left, bottom and right tool panels when open, the editor splits in
//! the middle, each with its own tab row), then the status bar. Every size
//! comes from [`Metrics`], every colour from [`Theme`]; what was measured
//! where is in `docs/fleet-probe.md`.

use crate::actions::*;
use crate::assets::{file_icon, icon};
use crate::breakpoints::{moved_path, BreakpointStore};
use crate::document::Document;
use crate::editor::{EditorEvent, EditorView};
use crate::file_tree::{FileTree, FileTreeEvent};
use crate::find::{FindBar, FindBarEvent};
use crate::jump_to::{JumpTo, JumpToEvent};
use crate::layout::{Layout, PanelLayout};
use crate::popup::{Prompt, PromptEvent, PromptKind};
mod authors; // M12: the author as code vision (blame per file, off the main thread)
mod bookmarks; // M12: the Bookmarks tool, next and previous bookmark
mod branch_menu; // M10: the branch-menu lane (the branch tag's rows, "⋮", Remote Branches)
mod cargo; // M9: the cargo lane
pub mod closing;
mod console; // the databases pack: the SQL console (a .sql file run on a connection)
mod databases; // the databases pack: the connections' store, the Database tool, its actions
mod debug;
mod debug_tools; // M9: the dap lane
mod desktop; // Linux: the desktop entry's actions and its one offer
mod drag; // tab dragging: the live gap, the drop zones, splits and halves, crossing
pub(crate) mod empty_pane; // M10: the start-forms lane
mod folders; // files other programs create, delete or rename: the tree and Goto follow
mod git_forms; // M10: the git-forms lane (History chips, the main menu's Git rows)
mod goto_kinds; // M12 (lane 8): run configurations, Git and snapshots in Goto
mod grid_edits; // the databases pack, step 7: a result grid's edits submitted, the questions
mod junctions; // WEEP's own: resizing at the junctions of two gaps
mod manifest; // M9: the crates lane
mod markdown; // the Markdown preview and the markdown/* edits
mod panel_keys; // a panel's tool tabs by keys, the tab's menu by `show-context-menu`
mod problems; // M12: the Problems tool's side (the common tools)
mod recent_locations; // M12: the locations lane (`weep/recent-locations`)
mod runs;
mod smart;
mod snapshots; // M10: the history lane (local history, the Gallery tool)
mod snippets;
mod sql_complete;
mod structure; // M12: the Symbols in File tool // the databases pack: completion in a .sql file from the catalog
mod switch_files; // Ctrl+Tab's "Switch Files" (`switcher.rs`)
mod tab_strip; // a panel's tab row with more tabs than fit: it scrolls under its `+`
mod tables; // a CSV file as a table in its tab, a data grid's export // M10: `insert-snippet`
mod terminals;
mod test_icons; // the web pack: run icons from the syntax tree
mod tests; // M9: the tests lane
mod todo; // M12: the TODO tool
mod toolchains; // M10: Fleet's `toolchains` and `select-toolchain`
mod vim; // vim mode: the keys before the keymap, the effects, the status bar's pill
mod workbench;
mod workspace_menu; // the workspace menu: a click on the toolbar's workspace name
use crate::dialog::{ConfirmDialog, DialogButton};
use crate::diff_view::DiffView;
use crate::git_tool::{GitTool, HistoryTool};
use crate::goto::GotoPanel;
use crate::menu::ContextMenu;
use crate::notifications::{Level, Notifications};
use crate::run_popup::RunPopup;
use crate::run_tool::RunView;
use crate::scrollbar::{scrollbar, EmptyView};
use crate::search_tool::SearchTool;
use crate::settings::{self, AppSettings};
use crate::settings_view::SettingsView;
use crate::terminal::TerminalView;
use crate::theme::{metrics::EMPTY_PANEL_INSET, Metrics, Theme};
use crate::toolbar;
use crate::tooltip::Tooltip;
use gpui::AnyWindowHandle;
use gpui::{
    canvas, deferred, div, point, prelude::*, px, App, Bounds, BoxShadow, Context, Div,
    DragMoveEvent, ElementId, Entity, EntityId, FocusHandle, Focusable, FontWeight, KeyDownEvent,
    MouseButton, Pixels, Point, Render, ScrollHandle, SharedString, Stateful, Window,
};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use weep_search::FileIndex;
use weep_settings::AutoSave;

/// How many copied texts `editor/paste-from-history` offers.
const CLIPBOARD_HISTORY: usize = 20;

// ---- panels -------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Bottom,
    Right,
}

impl Side {
    const ALL: [Side; 3] = [Side::Left, Side::Bottom, Side::Right];

    pub(crate) fn index(self) -> usize {
        match self {
            Side::Left => 0,
            Side::Bottom => 1,
            Side::Right => 2,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Side::Left => "Left Panel",
            Side::Bottom => "Bottom Panel",
            Side::Right => "Right Panel",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Side::Left => "weep/panel-left-24",
            Side::Bottom => "weep/panel-bottom-24",
            Side::Right => "weep/panel-right-24",
        }
    }
}

/// The tools a panel can show, Fleet's names. The seven Fleet lacks are
/// M9's (`rust_tools.rs`: Call Hierarchy, Cargo, Coverage, Disassembly,
/// Memory, Parallel Stacks, Tests), named in WEEP's own words. Build Output and
/// Preview have no content yet and show their name; Problems is M12's
/// (`problems_tool.rs`). M10 adds
/// Snapshots (`snapshots_tool.rs`) and Fleet's devkit Gallery (`gallery_tool.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// M12: the workspace's bookmarks (`bookmarks_tool.rs`); WEEP's own.
    Bookmarks,
    Breakpoints,
    BuildOutput,
    CallHierarchy,
    Cargo,
    Coverage,
    /// The databases pack's explorer tree (`database_tool.rs`); WEEP's own.
    Database,
    Debug,
    DebuggerConsole,
    Disassembly,
    Files,
    Gallery,
    Git,
    History,
    Memory,
    Notifications,
    ParallelStacks,
    Preview,
    Problems,
    /// The databases pack: what the SQL console's runs gave, the log and
    /// the results (`query_output.rs`); WEEP's own.
    QueryOutput,
    Run,
    Search,
    Snapshots,
    /// M12: Fleet's Symbols tool ("Symbols in File" in its ids' words), the
    /// IDEs' Structure (`structure_tool.rs`).
    Structure,
    /// M12: the TODO comments of the workspace (`todo_tool.rs`); WEEP's own.
    Todo,
    Terminal,
    Tests,
    /// Not a tool: an editor tab dropped on a panel, shown there as a
    /// panel tab (`Workspace::docked`, by the tab's `instance`). Never
    /// offered by the chooser (it is not in `ALL`).
    Docked,
}

impl Tool {
    /// Alphabetical, as Fleet's chooser lists them, ignoring case
    /// ("Terminal", "Tests", "TODO").
    pub const ALL: [Tool; 27] = [
        Tool::Bookmarks,
        Tool::Breakpoints,
        Tool::BuildOutput,
        Tool::Cargo,
        Tool::Coverage,
        Tool::Database,
        Tool::Debug,
        Tool::DebuggerConsole,
        Tool::Disassembly,
        Tool::Files,
        Tool::Gallery,
        Tool::Git,
        // M12: "Hierarchy" (call and type hierarchy), "Call Hierarchy" before.
        Tool::CallHierarchy,
        Tool::History,
        Tool::Memory,
        Tool::Notifications,
        Tool::ParallelStacks,
        Tool::Preview,
        Tool::Problems,
        Tool::QueryOutput,
        Tool::Run,
        Tool::Search,
        Tool::Snapshots,
        Tool::Structure,
        Tool::Terminal,
        Tool::Tests,
        Tool::Todo,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Bookmarks => "Bookmarks",
            Tool::Breakpoints => "Breakpoints",
            Tool::BuildOutput => "Build Output",
            Tool::CallHierarchy => "Hierarchy",
            Tool::Cargo => "Cargo",
            Tool::Coverage => "Coverage",
            Tool::Database => "Database",
            Tool::Debug => "Debug",
            Tool::DebuggerConsole => "Debugger Console",
            Tool::Disassembly => "Disassembly",
            Tool::Files => "Files",
            Tool::Gallery => "Gallery",
            Tool::Git => "Git",
            Tool::History => "History",
            Tool::Memory => "Memory",
            Tool::Notifications => "Notifications",
            Tool::ParallelStacks => "Parallel Stacks",
            Tool::Preview => "Preview",
            Tool::Problems => "Problems",
            Tool::QueryOutput => "Query Output",
            Tool::Run => "Run",
            Tool::Search => "Search",
            Tool::Snapshots => "Snapshots",
            Tool::Structure => "Symbols",
            Tool::Todo => "TODO",
            Tool::Terminal => "Terminal",
            Tool::Tests => "Tests",
            // Its tab shows the file's name (`tool_tab_label`).
            Tool::Docked => "Tab",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Tool::Bookmarks => "expui/gutter/bookmark",
            Tool::Breakpoints => "weep/breakpoint",
            Tool::BuildOutput => "expui/toolwindows/build",
            Tool::CallHierarchy => "weep/hierarchy",
            Tool::Cargo => "weep/cargo",
            Tool::Coverage => "weep/coverage",
            Tool::Database => "weep/database",
            Tool::Debug => "expui/run/debug",
            Tool::DebuggerConsole => "weep/console",
            Tool::Disassembly => "weep/disassembly",
            Tool::Files => "expui/nodes/folder",
            Tool::Gallery => "expui/general/layout",
            Tool::Git => "expui/toolwindows/vcs",
            Tool::History => "expui/general/history",
            Tool::Memory => "weep/memory",
            Tool::Notifications => "expui/toolwindows/notifications",
            Tool::ParallelStacks => "weep/stacks",
            Tool::Preview => "weep/preview",
            Tool::Problems => "expui/toolwindows/problems",
            Tool::QueryOutput => "weep/console",
            Tool::Run => "expui/run/run",
            Tool::Search => "expui/toolwindows/find",
            Tool::Snapshots => "weep/snapshot",
            Tool::Structure => "expui/toolwindows/structure",
            Tool::Todo => "expui/toolwindows/todo",
            Tool::Terminal => "weep/terminal",
            Tool::Tests => "weep/tests",
            Tool::Docked => "expui/fileTypes/text",
        }
    }
}

/// A tool's tab in a panel. Most tools are one of a kind; terminals are
/// many, told apart by `instance` (M5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolTab {
    pub tool: Tool,
    pub instance: usize,
}

impl ToolTab {
    fn single(tool: Tool) -> ToolTab {
        ToolTab { tool, instance: 0 }
    }
}

/// A tab row's tabs as last laid out, in the order shown: each tab's index
/// in the row less the dragged tab (none for the live gap) and its bounds.
type Slots = Rc<std::cell::RefCell<Vec<(Option<usize>, Bounds<Pixels>)>>>;

/// The ids of splits and of panel halves: one counter, never reused.
fn next_island_id() -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// One island of a panel: the whole panel, or one of its two halves
/// (Fleet's `LeftPanelTop`, `RightPanelBottom`, ...), with its own tab row
/// and `+`.
struct Half {
    id: usize,
    tools: Vec<ToolTab>,
    active: usize,
    focus_handle: FocusHandle,
    /// The empty panel's "Open Tool" button, which takes focus when the panel opens.
    button_focus: FocusHandle,
    /// Where the `+` and the "Open Tool" button were last laid out, for the chooser.
    plus_anchor: Rc<Cell<Bounds<Pixels>>>,
    button_anchor: Rc<Cell<Bounds<Pixels>>>,
    /// The tui skin's grid as last laid out, columns by rows of cells.
    tui_grid: Rc<Cell<(usize, usize)>>,
    /// The island and its tab row as last laid out, for a dragged tab.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    slots: Slots,
    /// The tab row's scroll, for more tabs than fit (`workspace/tab_strip.rs`).
    tab_scroll: ScrollHandle,
    /// The active tab the row was last scrolled to: one that changes (or
    /// is clicked) is brought into view once, so the wheel can scroll it
    /// out again and a resize leaves the row where it is, as Fleet's.
    tab_revealed: Rc<Cell<Option<ToolTab>>>,
    /// When the wheel last scrolled the row: its scroll bar shows a while.
    tab_scrolled: Rc<Cell<Option<std::time::Instant>>>,
}

impl Half {
    fn new(tools: Vec<ToolTab>, cx: &mut App) -> Half {
        Half {
            id: next_island_id(),
            tools,
            active: 0,
            focus_handle: cx.focus_handle(),
            button_focus: cx.focus_handle(),
            plus_anchor: Rc::new(Cell::new(Bounds::default())),
            button_anchor: Rc::new(Cell::new(Bounds::default())),
            tui_grid: Rc::new(Cell::new((0, 0))),
            bounds: Rc::new(Cell::new(Bounds::default())),
            slots: Slots::default(),
            tab_scroll: ScrollHandle::new(),
            tab_revealed: Rc::new(Cell::new(None)),
            tab_scrolled: Rc::new(Cell::new(None)),
        }
    }
}

/// A panel: one island, or two halves (top and bottom for the left and
/// right panels, left and right for the bottom one; never more). What is
/// asked of the panel without naming a half goes to the current one, the
/// half last used (`Deref`).
/// What `toggle-*-panel` does to a panel (`Workspace::toggle_panel`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelToggle {
    Focus,
    Hide,
    ShowAndFocus,
}

/// Fleet's Alt+1 (the keyboard probe): open without the focus, focus it;
/// open with it, hide; hidden, show and focus. The toolbar's toggle buttons
/// (`by_button`) hide an open panel at once, focused or not, and show and
/// focus a hidden one (Linux probe, 2026-12-09: a click on the left toggle
/// with the editor focused hid the Files panel and the editor kept the
/// focus; a second click showed it with Files focused, a third hid it).
fn panel_toggle(open: bool, focused: bool, by_button: bool) -> PanelToggle {
    match (open, focused) {
        (false, _) => PanelToggle::ShowAndFocus,
        (true, false) if !by_button => PanelToggle::Focus,
        (true, _) => PanelToggle::Hide,
    }
}

#[cfg(test)]
mod panel_toggle_tests {
    use super::*;

    #[test]
    fn alt_1_focuses_then_hides_then_shows() {
        assert_eq!(panel_toggle(true, false, false), PanelToggle::Focus);
        assert_eq!(panel_toggle(true, true, false), PanelToggle::Hide);
        assert_eq!(panel_toggle(false, false, false), PanelToggle::ShowAndFocus);
        assert_eq!(panel_toggle(false, true, false), PanelToggle::ShowAndFocus);
    }

    #[test]
    fn the_toolbar_button_hides_an_open_panel_at_once() {
        assert_eq!(panel_toggle(true, false, true), PanelToggle::Hide);
        assert_eq!(panel_toggle(true, true, true), PanelToggle::Hide);
        assert_eq!(panel_toggle(false, false, true), PanelToggle::ShowAndFocus);
    }
}

struct Panel {
    open: bool,
    /// Width (left, right) or height (bottom), logical px at zoom 1.0.
    size: f32,
    halves: Vec<Half>,
    current: usize,
    /// The first half's share when there are two.
    ratio: f32,
    /// The panel as last laid out, for the splitter between its halves.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The drawer (`drawer.rs`): `open` followed once a frame, and the
    /// share of the panel showing in this frame, 0 shut to 1 open.
    drawer: crate::drawer::Drawer,
    shown: f32,
}

impl std::ops::Deref for Panel {
    type Target = Half;
    fn deref(&self) -> &Half {
        &self.halves[self.current.min(self.halves.len() - 1)]
    }
}

impl std::ops::DerefMut for Panel {
    fn deref_mut(&mut self) -> &mut Half {
        let current = self.current.min(self.halves.len() - 1);
        &mut self.halves[current]
    }
}

impl Panel {
    fn new(layout: PanelLayout, tools: Vec<Tool>, cx: &mut App) -> Panel {
        Panel {
            open: layout.open,
            size: layout.size,
            halves: vec![Half::new(
                tools.into_iter().map(ToolTab::single).collect(),
                cx,
            )],
            current: 0,
            ratio: 0.5,
            bounds: Rc::new(Cell::new(Bounds::default())),
            drawer: crate::drawer::Drawer::settled(layout.open),
            shown: if layout.open { 1. } else { 0. },
        }
    }

    /// The keyboard focus is in one of the panel's islands.
    fn contains_focused(&self, window: &Window, cx: &App) -> bool {
        self.halves
            .iter()
            .any(|h| h.focus_handle.contains_focused(window, cx))
    }

    fn all_tools(&self) -> impl Iterator<Item = &ToolTab> {
        self.halves.iter().flat_map(|h| h.tools.iter())
    }

    /// Makes the half holding a tab that `matches` the current one, and
    /// says where in it the tab is.
    fn seek(&mut self, matches: impl Fn(&ToolTab) -> bool) -> Option<usize> {
        let (half, ix) = self
            .halves
            .iter()
            .enumerate()
            .find_map(|(h, half)| Some((h, half.tools.iter().position(&matches)?)))?;
        self.current = half;
        Some(ix)
    }

    fn half_index(&self, id: usize) -> Option<usize> {
        self.halves.iter().position(|h| h.id == id)
    }

    /// Drops the half at `ix` of two: the panel is whole again.
    fn close_half(&mut self, ix: usize) {
        if self.halves.len() == 2 && ix < 2 {
            self.halves.remove(ix);
            self.current = 0;
            self.ratio = 0.5;
        }
    }

    fn layout(&self) -> PanelLayout {
        PanelLayout {
            open: self.open,
            size: self.size,
        }
    }
}

/// The `+` chooser (or the empty panel's "Open Tool" list).
struct Chooser {
    side: Side,
    /// The `+` or the "Open Tool" button it opened from; the box is placed
    /// from it each frame (`menu_placement::dropdown`, and
    /// `dropdown_cells` on the tui skin's grid).
    anchor: Bounds<Pixels>,
    /// The tui skin's list: its first row shown, and how many rows show.
    tui_scroll: Cell<crate::skin::RowScroll>,
    tui_visible: Cell<usize>,
    query: String,
    selected: usize,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    /// The tools offered in this workspace (`Workspace::offered_tools`).
    tools: Vec<Tool>,
    /// The tools called and shown otherwise here than by their own name
    /// and icon (`Workspace::tool_titles`: the build tool's tool).
    titles: ToolTitles,
}

impl CellRect {
    fn rect(self) -> crate::tiling::Rect {
        crate::tiling::Rect::new(self.x as f32, self.y as f32, self.w as f32, self.h as f32)
    }

    fn of(r: crate::tiling::Rect) -> CellRect {
        CellRect {
            x: r.x.round() as usize,
            y: r.y.round() as usize,
            w: r.w.round() as usize,
            h: r.h.round() as usize,
        }
    }

    /// The cells' pixels on the grid from `origin`.
    fn bounds(self, origin: Point<Pixels>, cell: crate::skin::Cell) -> Bounds<Pixels> {
        Bounds::new(
            point(origin.x + cell.cols(self.x), origin.y + cell.rows(self.y)),
            gpui::size(cell.cols(self.w), cell.rows(self.h)),
        )
    }
}

impl Chooser {
    fn matches(&self) -> Vec<Tool> {
        let q = self.query.to_lowercase();
        self.tools
            .iter()
            .copied()
            .filter(|t| q.is_empty() || self.label(*t).to_lowercase().contains(&q))
            .collect()
    }

    fn label(&self, tool: Tool) -> SharedString {
        tool_title(&self.titles, tool).0
    }

    fn icon(&self, tool: Tool) -> &'static str {
        tool_title(&self.titles, tool).1
    }
}

/// The tools a workspace calls and shows otherwise than by their own name
/// and icon: each with its name and icon there.
pub(crate) type ToolTitles = Vec<(Tool, SharedString, &'static str)>;

/// A tool's name and icon under `titles`.
pub(crate) fn tool_title(titles: &ToolTitles, tool: Tool) -> (SharedString, &'static str) {
    titles
        .iter()
        .find(|(t, _, _)| *t == tool)
        .map(|(_, label, icon)| (label.clone(), *icon))
        .unwrap_or_else(|| (tool.label().into(), tool.icon()))
}

/// `tools` in the order of the names they show under `titles`, ignoring
/// case, as Fleet's chooser lists them: the build tool's tool called "npm"
/// stands between Notifications and Parallel Stacks, not in Cargo's place.
fn by_title(mut tools: Vec<Tool>, titles: &ToolTitles) -> Vec<Tool> {
    tools.sort_by_cached_key(|t| tool_title(titles, *t).0.to_lowercase());
    tools
}

/// The value carried while a splitter is dragged.
struct SplitterDrag {
    side: Side,
}

// ---- the tui skin's window grid -------------------------------------------------

/// A rectangle of whole cells on the tui skin's window grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CellRect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

/// Where everything sits on the tui skin's grid: islands one empty cell
/// apart (the gap is the splitter), a cell of margin at the window's left
/// and right, the status bar on the last row.
#[derive(Debug, Default, PartialEq)]
struct TuiGeometry {
    left: Option<CellRect>,
    bottom: Option<CellRect>,
    right: Option<CellRect>,
    /// The editor region; the split tree lays the splits in it.
    centre: CellRect,
    splitters: Vec<(Side, CellRect)>,
    status: Option<CellRect>,
}

/// The fewest columns the editor keeps between the side panels.
const TUI_MIN_CENTRE: usize = 12;

/// The tool chooser's width in the tui skin, frame included.
const TUI_CHOOSER_COLS: usize = 24;

/// Lays the islands on a `cols` x `rows` grid. `panels` are the left,
/// bottom and right panels' wanted extents in cells, `None` when closed.
fn tui_geometry(cols: usize, rows: usize, panels: [Option<usize>; 3], status: bool) -> TuiGeometry {
    let status_rows = usize::from(status && rows > 1);
    let island_rows = rows - status_rows;
    let [left, bottom, right] = panels;
    let (mut lc, mut rc) = (left.unwrap_or(0), right.unwrap_or(0));
    let side = |n: usize| if n > 0 { n + 1 } else { 0 };
    let room = cols.saturating_sub(2 + TUI_MIN_CENTRE);
    while side(lc) + side(rc) > room && (lc > 4 || rc > 4) {
        if rc >= lc && rc > 4 {
            rc -= 1;
        } else {
            lc -= 1;
        }
    }
    if side(lc) + side(rc) > room {
        (lc, rc) = (0, 0);
    }
    let mut bc = bottom.unwrap_or(0);
    bc = bc.min(island_rows.saturating_sub(5));
    if bc < 3 {
        bc = 0;
    }
    let centre_x = 1 + side(lc);
    let centre_w = cols.saturating_sub(centre_x + 1 + side(rc));
    let pane_rows = island_rows.saturating_sub(side(bc));
    let mut g = TuiGeometry::default();
    if lc > 0 {
        g.left = Some(CellRect {
            x: 1,
            y: 0,
            w: lc,
            h: island_rows,
        });
        g.splitters.push((
            Side::Left,
            CellRect {
                x: 1 + lc,
                y: 0,
                w: 1,
                h: island_rows,
            },
        ));
    }
    if rc > 0 {
        let x = cols - 1 - rc;
        g.right = Some(CellRect {
            x,
            y: 0,
            w: rc,
            h: island_rows,
        });
        g.splitters.push((
            Side::Right,
            CellRect {
                x: x - 1,
                y: 0,
                w: 1,
                h: island_rows,
            },
        ));
    }
    if bc > 0 {
        g.bottom = Some(CellRect {
            x: centre_x,
            y: pane_rows + 1,
            w: centre_w,
            h: bc,
        });
        g.splitters.push((
            Side::Bottom,
            CellRect {
                x: centre_x,
                y: pane_rows,
                w: centre_w,
                h: 1,
            },
        ));
    }
    g.centre = CellRect {
        x: centre_x,
        y: 0,
        w: centre_w,
        h: pane_rows,
    };
    if status_rows > 0 {
        g.status = Some(CellRect {
            x: 0,
            y: island_rows,
            w: cols,
            h: 1,
        });
    }
    g
}

// ---- editor splits --------------------------------------------------------------

/// What a tab shows: a file in an editor, the Settings tool, a diff
/// (the Changed Files tab, `diff/two-files`, `diff/with-clipboard`), or a
/// panel's tool dropped among the editor's tabs.
enum TabView {
    Editor(Entity<EditorView>),
    Settings(Entity<SettingsView>),
    Diff(Entity<DiffView>),
    Tool(HostedTool),
}

/// A tool as an editor tab: Fleet lets a tool tab be dropped in a split
/// (History beside main.rs). The tool's view stays the workspace's one;
/// the tab only names it.
struct HostedTool {
    tab: ToolTab,
    /// The tab's identity among the tabs.
    key: Entity<EmptyView>,
    /// The tool's own focus, or this tab's for a tool that takes no keys
    /// (`own_focus`: the tab's body tracks it then).
    focus: FocusHandle,
    own_focus: bool,
    /// The tool's label, kept current by the workspace's render.
    title: SharedString,
}

struct Tab {
    view: TabView,
    /// A preview tab (`editor.previewTab`): italic title, replaced by the next
    /// single-click file, promoted by an edit or a double click.
    preview: bool,
}

impl Tab {
    fn editor(&self) -> Option<&Entity<EditorView>> {
        match &self.view {
            TabView::Editor(e) => Some(e),
            TabView::Settings(_) | TabView::Diff(_) | TabView::Tool(_) => None,
        }
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.view {
            TabView::Editor(e) => e.read(cx).focus_handle(cx),
            TabView::Settings(s) => s.read(cx).focus_handle(cx),
            TabView::Diff(d) => d.read(cx).focus_handle(cx),
            TabView::Tool(t) => t.focus.clone(),
        }
    }

    fn title(&self, cx: &App) -> String {
        match &self.view {
            TabView::Editor(e) => e.read(cx).title(cx),
            TabView::Settings(_) => "Settings".into(),
            TabView::Diff(d) => d.read(cx).title(),
            TabView::Tool(t) => t.title.to_string(),
        }
    }

    /// The tab's icon; the Changed Files tab has none (ninth pass).
    fn icon(&self, cx: &App) -> Option<&'static str> {
        match &self.view {
            TabView::Editor(e) => Some(file_icon(&e.read(cx).title(cx))),
            TabView::Settings(_) => Some("expui/general/settings"),
            // A tool's tab is its name alone, as in its panel.
            TabView::Diff(_) | TabView::Tool(_) => None,
        }
    }

    /// The tab's identity, whichever pane and place it is moved to.
    fn id(&self) -> EntityId {
        match &self.view {
            TabView::Editor(e) => e.entity_id(),
            TabView::Settings(s) => s.entity_id(),
            TabView::Diff(d) => d.entity_id(),
            TabView::Tool(t) => t.key.entity_id(),
        }
    }

    fn is_dirty(&self, cx: &App) -> bool {
        self.editor().is_some_and(|e| e.read(cx).is_dirty(cx))
    }

    /// M10: the file is gone from disk (Fleet strikes the title through).
    fn is_gone(&self, cx: &App) -> bool {
        self.editor()
            .is_some_and(|e| e.read(cx).document.read(cx).is_gone())
    }

    fn path(&self, cx: &App) -> Option<PathBuf> {
        self.editor().and_then(|e| e.read(cx).path(cx))
    }
}

struct Pane {
    /// The split's name in the split tree (`Workspace::splits`).
    id: usize,
    tabs: Vec<Tab>,
    active: Option<usize>,
    scroll: ScrollHandle,
    focus_handle: FocusHandle,
    /// The split's find and replace bar, over its active editor.
    find: Entity<FindBar>,
    /// The tui skin's grid as last laid out, columns by rows of cells.
    tui_grid: Rc<Cell<(usize, usize)>>,
    /// M10: the selected row of the empty pane's recent files.
    recent_selected: usize,
    /// The empty pane's three tiles as stops (`focus_cycle.rs`).
    tile_focus: [FocusHandle; 3],
    /// The island and its tab row as last laid out, for a dragged tab.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    slots: Slots,
    /// The split's own zoom of its editors' text (`zoom.rs`), 1 for none.
    zoom: f32,
}

impl Pane {
    fn new(cx: &mut Context<Workspace>) -> Pane {
        let find = cx.new(FindBar::new);
        cx.subscribe(&find, |this, _, event: &FindBarEvent, cx| match event {
            FindBarEvent::Closed => this.focus_active_editor(cx),
            FindBarEvent::Changed => cx.notify(),
            // The editor's bar searches by itself.
            FindBarEvent::Query { .. } | FindBarEvent::Step { .. } => {}
        })
        .detach();
        Pane {
            id: next_island_id(),
            tabs: Vec::new(),
            active: None,
            scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            find,
            tui_grid: Rc::new(Cell::new((0, 0))),
            recent_selected: 0,
            tile_focus: [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()],
            bounds: Rc::new(Cell::new(Bounds::default())),
            slots: Slots::default(),
            zoom: 1.,
        }
    }

    fn active_tab(&self) -> Option<&Tab> {
        self.active.and_then(|ix| self.tabs.get(ix))
    }
}

/// What the pointer drags: the tab inside Fleet's 2 px ring; a tool's tab
/// is its name in the ring. Fleet's ghost is the tab over a blur of what
/// lies under it (config.json's icon under main.rs's ghost is an orange
/// smudge); gpui has no backdrop blur, so WEEP's is opaque in the island's
/// colour with, on a tab row, the row's tabs it covers painted under it
/// blurred (`drag::Frost`, `drag_ghost::smudge`); over a split's body or a
/// panel nothing under it shows. Nothing shows until the press has become a
/// drag (`shown`).
struct TabGhost {
    title: SharedString,
    icon: Option<&'static str>,
    dirty: bool,
    /// A panel's tool tab: the name alone.
    tool: bool,
    shown: bool,
    /// The tab is its row's active one (it is in its own row).
    selected: bool,
    /// The pointer is over a filled drop zone, which tints the ghost too.
    tinted: bool,
    /// From where gpui puts the view (the pointer less its offset in the
    /// tab when gpui began the drag) to where Fleet's ghost lies.
    shift: Point<Pixels>,
    /// The row's tabs under it, seen through it.
    frost: drag::Frost,
}

impl Render for TabGhost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        if !self.shown {
            return div().into_any_element();
        }
        if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
            let (glyph, color) = if self.tool {
                (TUI_TOOL_GLYPH, theme.text_secondary)
            } else {
                crate::skin::file_glyph(&self.title, &theme)
            };
            return tui_ghost(glyph, color, &self.title, self.dirty, &theme, &m, cx);
        }
        // In its own row the tab is the selected one (semibold, white);
        // out of it another tab is, and the ghost is a plain tab.
        let text = if self.selected {
            theme.tab_text_selected
        } else {
            theme.tab_text
        };
        let fill = if self.tinted {
            theme.drag_bg
        } else {
            gpui::transparent_black()
        };
        let body = if self.tool {
            div()
                .h(px(m.panel_tab_height))
                .px(px(m.panel_tab_pad_x))
                .flex()
                .items_center()
                .rounded(px(m.panel_tab_radius))
                .bg(fill)
                .text_color(text)
                .child(crate::tool_tab::label(self.title.clone(), self.selected))
        } else {
            tab_body(
                self.title.clone(),
                self.icon,
                self.dirty,
                false,
                fill,
                text,
                &theme,
                &m,
            )
            .when(self.selected, |d| d.font_weight(FontWeight::SEMIBOLD))
        };
        div()
            .child(
                div()
                    .absolute()
                    .left(self.shift.x)
                    .top(self.shift.y)
                    .rounded(px(m.editor_tab_radius + m.editor_tab_drag_ring))
                    .border(px(m.editor_tab_drag_ring))
                    .border_color(theme.tab_drag_outline)
                    // Opaque: what lies under it shows only as the frost.
                    .bg(theme.island_background)
                    .font_family(theme.ui_font.clone())
                    .text_size(px(m.ui_font_size))
                    .children(self.frost.layer(self.shift, window, &theme, &m))
                    .child(body),
            )
            .into_any_element()
    }
}

/// A tool's glyph in the tui skin's editor tabs and ghosts.
const TUI_TOOL_GLYPH: &str = "▪";

/// What the pointer drags in the tui skin (a tab, the tree's rows): a
/// one-row box, ` ◆ name ● ` in a frame of `drag_border_highlight`.
pub(crate) fn tui_ghost(
    glyph: &'static str,
    color: gpui::Hsla,
    title: &str,
    dirty: bool,
    theme: &Theme,
    m: &Metrics,
    cx: &App,
) -> gpui::AnyElement {
    let cell = crate::skin::Cell::current(cx);
    let mut text = format!(" {title} ");
    if dirty {
        text.push_str("● ");
    }
    let cols = 2 + 2 + crate::skin::Cell::text_cols(&text);
    crate::skin::boxed(
        cell,
        cols,
        3,
        Vec::new(),
        Vec::new(),
        div()
            .flex()
            .whitespace_nowrap()
            .text_color(theme.text_primary)
            .child(
                div()
                    .w(cell.cols(2))
                    .text_color(color)
                    .child(format!(" {glyph}")),
            )
            .child(text)
            .into_any_element(),
        theme.popup_bg,
        theme.drag_border_highlight,
        theme,
        *m,
    )
    .into_any_element()
}

/// A tab's content: icon, title, the modified dot, the close box.
#[allow(clippy::too_many_arguments)]
fn tab_body(
    title: SharedString,
    icon_path: Option<&'static str>,
    dirty: bool,
    preview: bool,
    bg: gpui::Hsla,
    text: gpui::Hsla,
    theme: &Theme,
    m: &Metrics,
) -> Div {
    div()
        .h(px(m.editor_tab_height))
        .pl(px(m.editor_tab_pad_left))
        .pr(px(m.editor_tab_pad_right))
        .flex()
        .items_center()
        .rounded(px(m.editor_tab_radius))
        .bg(bg)
        .text_color(text)
        .children(icon_path.map(|icon_path| {
            div()
                .size(px(m.icon_size))
                .flex_shrink_0()
                .mr(px(m.editor_tab_icon_gap))
                .child(icon(icon_path, m.icon_size, theme.icon_secondary))
        }))
        .child(
            div()
                .whitespace_nowrap()
                .when(preview, |d| d.italic())
                .child(title),
        )
        .when(dirty, |d| {
            d.child(
                div()
                    .w(px(m.editor_tab_dot_box))
                    .h(px(m.icon_size))
                    .ml(px(m.editor_tab_close_gap))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(m.editor_tab_dot)).rounded_full().bg(text)),
            )
        })
        .child(
            div()
                .size(px(m.icon_size))
                .flex_shrink_0()
                .ml(px(m.editor_tab_close_gap))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(
                    "expui/general/closeSmall",
                    m.icon_size,
                    theme.tab_close_icon,
                )),
        )
}

/// The status bar's crumbs for a file: its path in the workspace, folder
/// by folder. M10: a file outside the workspace (a scratch file) shows its
/// name alone, where the absolute path began "/ /" (the root's component
/// printed as a crumb) and ran under the items on the right (estimate: Fleet
/// with a file outside its workspace not seen).
fn path_crumbs(path: &Path, root: &Path) -> Vec<String> {
    match path.strip_prefix(root) {
        Ok(rel) => rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect(),
        Err(_) => path
            .file_name()
            .map(|n| vec![n.to_string_lossy().to_string()])
            .unwrap_or_default(),
    }
}

// ---- the workspace --------------------------------------------------------------

pub struct Workspace {
    root: PathBuf,
    branch: Option<SharedString>,
    /// `showShortcuts`: the chord just pressed, shown in the overlay pill for
    /// a moment; the counter tells a stale timer from a fresh one.
    shortcut_hint: Option<SharedString>,
    shortcut_generation: u64,
    /// The files' documents in the order they were last shown, the latest
    /// first (`switcher.rs`).
    switch_used: Vec<EntityId>,
    /// Ctrl+Tab's "Switch Files" while it shows.
    switcher: Option<switch_files::SwitchFiles>,
    /// The git repository above the root, when git finds one (M4).
    repo: Option<weep_git::Repo>,
    /// Disk-poll ticks, for the slower git status refresh.
    disk_ticks: u32,
    /// A git refresh is reading on the background executor; one asked for
    /// meanwhile runs after it (`git_refresh_again`), never beside it.
    git_refreshing: bool,
    git_refresh_again: bool,
    /// M12: the authors' blame (`workspace/authors.rs`).
    authors: authors::Authors,
    file_tree: Entity<FileTree>,
    /// The editor splits in reading order (the split tree's leaves in
    /// order: `sync_panes` keeps it so), and where each lies.
    panes: Vec<Pane>,
    active_pane: usize,
    splits: crate::tiling::SplitTree,
    /// The editor region as last laid out, for the splitters and the band.
    editor_area: Rc<Cell<Bounds<Pixels>>>,
    panels: [Panel; 3],
    /// Paths of closed tabs, most recent last, for `tabs/reopen-closed-tab`.
    closed: Vec<PathBuf>,
    /// One document per open file, shared by every tab and split showing it.
    documents: Vec<Entity<Document>>,
    /// Polls the open files' modification times once a second (Fleet's
    /// "File has been changed on disk").
    disk_poll: Option<gpui::Task<()>>,
    /// The folders the disk poll looks at for files other programs create,
    /// delete or rename (`workspace/folders.rs`).
    folders: folders::Folders,
    chooser: Option<Chooser>,
    /// The prompt popup under the toolbar, when one is open.
    prompt: Option<Entity<Prompt>>,
    /// The "Jump to" card (`goto/line`), when it is open.
    jump_to: Option<Entity<JumpTo>>,
    /// Texts copied or cut in the editor, most recent first (`editor/paste-from-history`).
    clipboard_history: Vec<String>,
    /// Bumped on every edit; an `autoSave` timer saves only when it still matches.
    autosave_generation: u64,
    /// The tab being dragged, an editor's or a tool's (`workspace/drag.rs`),
    /// and where the last press on a tab was.
    drag: Option<drag::DragState>,
    tab_press: Option<Point<Pixels>>,
    /// The junction of two gaps hovered or dragged (`workspace/junctions.rs`).
    junctions: junctions::JunctionState,
    /// Editor tabs dropped on a panel, by the id their panel tab carries.
    docked: Vec<(usize, Tab)>,
    next_docked: usize,
    /// The docked tab holding the keyboard focus: the active tab then.
    docked_active: Option<usize>,
    /// M3: the Search tool, the notifications, the popups and their state.
    search_tool: Entity<SearchTool>,
    git_tool: Entity<GitTool>,
    history_tool: Entity<HistoryTool>,
    notifications: Entity<Notifications>,
    goto: Option<Entity<GotoPanel>>,
    /// What had the focus when Goto opened: it gets it back on Escape and
    /// for an action that is not the editor's.
    goto_return: Option<FocusHandle>,
    menu: Option<Entity<ContextMenu>>,
    /// The toolbar button the open menu hangs under, if one opened it.
    menu_button: Option<toolbar::Button>,
    /// The workspace's name in the toolbar and its menu (`workspace_menu.rs`).
    name_menu: workspace_menu::NameState,
    dialog: Option<Entity<ConfirmDialog>>,
    dialog_callback: Option<workbench::DialogCallback>,
    /// What autosave and late formatting leave alone (`workspace/closing.rs`).
    unwritten: closing::Unwritten<EntityId>,
    /// What the open dialog asks.
    asking: Option<closing::Asking>,
    /// The window is gone; something may still keep the workspace.
    window_closed: bool,
    /// Files shown in this workspace, most recent first (`goto/recent-file`).
    recent: Vec<PathBuf>,
    /// M12: the places the caret has been (`workspace/recent_locations.rs`),
    /// and the editor that was active, whose caret is a place once left.
    locations: crate::recent_locations::RecentLocations,
    locations_left: Option<gpui::WeakEntity<EditorView>>,
    goto_preview_hidden: bool,
    /// The Markdown previews beside Markdown files' editors.
    markdown: markdown::Previews,
    /// The tables in CSV files' tabs, and a grid's export being named.
    tables: tables::Tables,
    /// The workspace's files for `goto/file`, rebuilt when the disk changes.
    file_index: Arc<FileIndex>,
    /// The Notifications popup under the toolbar's bell is open.
    notifications_open: bool,
    /// How many times it has opened: a read waits for the opening that set it.
    notifications_opened: u64,
    /// M10: the popup holds the focus while open (Escape closes it, as
    /// Fleet's), and gives it back to what had it.
    notifications_focus: FocusHandle,
    notifications_return: Option<FocusHandle>,
    /// The terminals (M5), by the id their panel tab carries.
    terminals: Vec<(usize, Entity<TerminalView>)>,
    next_terminal: usize,
    /// The run tool's tabs (M6), by the id their panel tab carries; the
    /// Run & Debug popup while open; the recent runs' names, most recent first.
    runs: Vec<(usize, Entity<RunView>)>,
    next_run: usize,
    run_popup: Option<Entity<RunPopup>>,
    recent_runs: Vec<String>,
    /// Smart Mode (M7): the language servers, the navigation history, the
    /// usages popup.
    smart: smart::SmartMode,
    /// The source files' run icons (M7): the requests, what they last ran.
    run_icons: smart::runnables::State,
    /// The web pack: the documents whose tests the syntax tree names.
    test_icons: test_icons::State,
    /// M8: the debug sessions this workspace started, the last one debugged.
    debug: debug::DebugState,
    /// M8: the Debug, Breakpoints and Debugger Console tools' views.
    debug_views: crate::debug_tool::DebugViews,
    /// M8 (agent E): the floating debug panel, quick evaluate, the attach dialog.
    debug_panel: Entity<crate::debug_panel::DebugPanel>,
    /// M9: the Rust tools' views (`rust_tools.rs`), and each lane's own
    /// state in the workspace (`docs/rust-tools.md`).
    rust_tools: crate::rust_tools::RustTools,
    tests: tests::TestsState,
    cargo: cargo::CargoState,
    manifest: manifest::ManifestState,
    /// The databases pack: the SQL files inspected (`workspace/sql_complete.rs`).
    sql: sql_complete::SqlState,
    /// M11: the languages the workspace holds a file of (`pack.rs`), from
    /// the file index.
    present: crate::pack::Present,
    /// M10: the toolchains of the languages present, the choice, the list.
    toolchains: toolchains::ToolchainsState,
    /// M10: the Snapshots and Gallery tools' views (`workspace/snapshots.rs`).
    history: snapshots::HistoryState,
    /// M12: the Symbols in File tool's view (`workspace/structure.rs`).
    structure: Entity<crate::structure_tool::StructureTool>,
    /// M12: the Problems tool and its store (`workspace/problems.rs`).
    problems: problems::ProblemsState,
    /// M12: the Bookmarks tool (`workspace/bookmarks.rs`).
    bookmarks: Entity<crate::bookmarks_tool::BookmarksTool>,
    /// M12: the workspace had a bookmark at the last change (the tool opens
    /// by itself on the first).
    bookmarks_seen: bool,
    /// The databases pack: the connections' store and the Database tool
    /// (`workspace/databases.rs`).
    databases: databases::DatabasesState,
    /// The databases pack: the SQL console's runs and the Query Output
    /// tool (`workspace/console.rs`).
    console: console::ConsoleState,
    /// M12: the TODO tool (`workspace/todo.rs`).
    todo: todo::TodoState,
    /// This workspace's window, for deferred focus changes.
    window: AnyWindowHandle,
    focus_handle: FocusHandle,
    last_title: String,
    /// The panels' drawers take their place without a slide in the next
    /// frame: the window's first, and the one after a drag ended.
    drawers_hold: bool,
    /// A panel's gap or its edge of the window is being dragged: the one
    /// drag the drawers slide under (`follow_drawers`), and the side whose
    /// lines stay lit through it, the gap's and the edge's alike.
    splitter_dragged: Option<Side>,
    /// The tui skin's content area (under the toolbar) as last laid out:
    /// the window grid's origin and extent.
    tui_area: Rc<Cell<Bounds<Pixels>>>,
}

impl Focusable for Workspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Where the keyboard focus rests when nothing else has it (at startup,
/// after a popup or a panel closed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FocusRest {
    /// The active split's tab.
    Tab,
    /// The file tree.
    Tree,
    /// The active split itself, which is empty (its tiles and recent files
    /// take the keys).
    Pane,
}

/// The focus goes to the active tab; with none, to the file tree, but only
/// while it is on screen. A focus handle no element tracks has no place in
/// the window's dispatch tree: the keys then reach the window's root alone
/// and no binding of the workspace's answers until a click moves the focus
/// (seen after a restart with the left panel closed, empty, or showing
/// another tool than Files). Then the empty split takes it.
fn focus_rest(has_tab: bool, tree_shown: bool) -> FocusRest {
    match (has_tab, tree_shown) {
        (true, _) => FocusRest::Tab,
        (false, true) => FocusRest::Tree,
        (false, false) => FocusRest::Pane,
    }
}

#[cfg(test)]
mod focus_rest_tests {
    use super::{focus_rest, FocusRest};

    #[test]
    fn the_focus_rests_on_something_on_screen() {
        assert_eq!(focus_rest(true, true), FocusRest::Tab);
        assert_eq!(focus_rest(true, false), FocusRest::Tab);
        assert_eq!(focus_rest(false, true), FocusRest::Tree);
        // No tab and no file tree on screen: the empty split, never the
        // tree's handle, which nothing tracks then.
        assert_eq!(focus_rest(false, false), FocusRest::Pane);
    }
}

/// A path as the platform spells it, whatever separators the command line used.
fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text
    }
}

/// The branch `.git/HEAD` names, for the window title.
fn git_branch(root: &Path) -> Option<String> {
    let head = std::fs::read_to_string(root.join(".git").join("HEAD")).ok()?;
    let head = head.trim();
    if let Some(rest) = head.strip_prefix("ref: ") {
        return Some(rest.rsplit('/').next().unwrap_or(rest).to_string());
    }
    Some(head.chars().take(8).collect())
}

impl Workspace {
    pub fn new(
        root: PathBuf,
        open: Vec<PathBuf>,
        scratch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let file_tree = cx.new(|cx| FileTree::new(root.clone(), cx));
        cx.subscribe(
            &file_tree,
            |this, _tree, event: &FileTreeEvent, cx| match event {
                FileTreeEvent::Open { path, preview } => {
                    this.open_path(path.clone(), *preview, cx);
                    if !preview {
                        this.focus_active_editor(cx);
                    }
                }
                other => this.on_file_tree_event(other, cx),
            },
        )
        .detach();
        let layout = Layout::load(&root);
        let name_menu = workspace_menu::NameState::load(&root);
        let locations = Self::load_locations(&root);
        let panels = [
            Panel::new(
                layout.left,
                vec![Tool::Files, Tool::Search, Tool::Git, Tool::History],
                cx,
            ),
            Panel::new(layout.bottom, Vec::new(), cx),
            Panel::new(layout.right, Vec::new(), cx),
        ];
        let search_tool = Self::make_search_tool(root.clone(), cx);
        let repo = weep_git::Repo::discover(&root);
        let git_tool = cx.new(|cx| GitTool::new(repo.clone(), cx));
        let history_tool = cx.new(|cx| HistoryTool::new(repo.clone(), cx));
        // M9: the Rust tools' views (`rust_tools.rs`); what they ask (a file
        // opened, a menu) lands where the debugger tools' does.
        let rust_tools = crate::rust_tools::RustTools::new(root.clone(), window, cx);
        // M11: the languages of the root's own files, until the index is built.
        let present = crate::pack::Present::at(&root, &[]);
        cx.subscribe_in(&rust_tools.tests, window, Self::on_debug_view_event)
            .detach();
        cx.subscribe_in(&rust_tools.hierarchy, window, Self::on_debug_view_event)
            .detach();
        cx.subscribe_in(&rust_tools.cargo, window, Self::on_debug_view_event)
            .detach();
        cx.subscribe_in(&rust_tools.coverage, window, Self::on_debug_view_event)
            .detach();
        cx.subscribe_in(&rust_tools.memory, window, Self::on_debug_view_event)
            .detach();
        cx.subscribe_in(&rust_tools.disassembly, window, Self::on_debug_view_event)
            .detach();
        cx.subscribe_in(&rust_tools.stacks, window, Self::on_debug_view_event)
            .detach();
        // M8: the debugger tools' views; their file opens and menus land here.
        let debug_views = crate::debug_tool::DebugViews::new(root.clone(), window, cx);
        // Web pack: the Rust panic's breakpoint is listed where native
        // programs are debugged (`workbench.rs` sets it again once indexed).
        let native = present.has(crate::pack::Rung::NativeDebug);
        debug_views.breakpoints.update(cx, |b, _| b.native = native);
        cx.subscribe_in(&debug_views.debug, window, Self::on_debug_view_event)
            .detach();
        cx.subscribe_in(&debug_views.breakpoints, window, Self::on_debug_view_event)
            .detach();
        {
            let weak = cx.weak_entity();
            debug_views.breakpoints.update(cx, |tool, _| {
                tool.line_source = Some(Rc::new(move |path: &Path, line: usize, cx: &App| {
                    let this = weak.upgrade()?;
                    let doc = this
                        .read(cx)
                        .documents
                        .iter()
                        .find(|d| d.read(cx).path.as_deref() == Some(path))?
                        .clone();
                    let buffer = &doc.read(cx).buffer;
                    (line < buffer.line_count()).then(|| buffer.line(line))
                }));
            });
        }
        let history = snapshots::HistoryState::new(cx);
        let structure = cx.new(crate::structure_tool::StructureTool::new);
        let problems = problems::ProblemsState::new(root.clone(), cx);
        // M12: the Bookmarks tool, its line texts from the open documents.
        let bookmarks = bookmarks::new_tool(root.clone(), window, cx);
        let databases = databases::DatabasesState::new(root.clone(), cx);
        let console = console::ConsoleState::new(&root, cx);
        let todo = todo::TodoState::new(root.clone(), cx); // M12
                                                           // M10: the mute is kept with the workspace's layout.
        let muted = Layout::load_notifications_muted(&root);
        let mut first_pane = Pane::new(cx);
        // The splits are not kept, so the one a workspace opens with takes
        // the zoom of the split that was active (`zoom.rs`).
        first_pane.zoom = layout.editor_zoom;
        let mut this = Workspace {
            branch: git_branch(&root).map(Into::into),
            repo,
            shortcut_hint: None,
            switch_used: Vec::new(),
            switcher: None,
            shortcut_generation: 0,
            disk_ticks: 0,
            git_refreshing: false,
            git_refresh_again: false,
            authors: Default::default(),
            root,
            file_tree,
            splits: crate::tiling::SplitTree::new(first_pane.id),
            panes: vec![first_pane],
            active_pane: 0,
            editor_area: Rc::new(Cell::new(Bounds::default())),
            panels,
            closed: Vec::new(),
            documents: Vec::new(),
            disk_poll: None,
            folders: Default::default(),
            chooser: None,
            prompt: None,
            jump_to: None,
            clipboard_history: Vec::new(),
            autosave_generation: 0,
            drag: None,
            tab_press: None,
            junctions: Default::default(),
            docked: Vec::new(),
            next_docked: 0,
            docked_active: None,
            search_tool,
            git_tool,
            history_tool,
            notifications: cx.new(|_| {
                let mut n = Notifications::new();
                n.set_muted(muted);
                n
            }),
            goto: None,
            goto_return: None,
            menu: None,
            menu_button: None,
            name_menu,
            dialog: None,
            dialog_callback: None,
            unwritten: Default::default(),
            asking: None,
            window_closed: false,
            recent: layout.recent.clone(),
            locations,
            locations_left: None,
            goto_preview_hidden: layout.goto_preview_hidden,
            markdown: Default::default(),
            tables: Default::default(),
            file_index: Arc::new(FileIndex::default()),
            notifications_open: false,
            notifications_opened: 0,
            notifications_focus: cx.focus_handle(),
            notifications_return: None,
            terminals: Vec::new(),
            next_terminal: 0,
            runs: Vec::new(),
            next_run: 0,
            run_popup: None,
            recent_runs: layout.recent_runs.clone(),
            smart: smart::SmartMode::new(layout.smart_mode),
            run_icons: Default::default(),
            test_icons: Default::default(),
            debug: debug::DebugState::default(),
            debug_views,
            debug_panel: cx.new(crate::debug_panel::DebugPanel::new), // M8 (agent E)
            rust_tools,
            tests: Default::default(),
            cargo: Default::default(),
            manifest: Default::default(),
            sql: Default::default(),
            present,
            toolchains: Default::default(),
            history,
            structure,
            problems,
            bookmarks,
            bookmarks_seen: false,
            databases,
            console,
            todo,
            window: window.window_handle(),
            focus_handle: cx.focus_handle(),
            last_title: String::new(),
            drawers_hold: true,
            splitter_dragged: None,
            tui_area: Rc::new(Cell::new(Bounds::default())),
        };
        this.window_opened(window, cx);
        this.init_workbench(window, cx);
        // M9: each lane wires its own tools (`docs/rust-tools.md`).
        this.init_tests(window, cx);
        this.init_hierarchy(window, cx);
        this.init_problems(cx); // M12
        this.init_debug_tools(window, cx);
        this.init_cargo(window, cx);
        // M10: the chosen toolchains apply before a file opens (and so
        // before a server or a run starts).
        this.init_toolchains(cx);
        // M10: local history.
        this.init_history(window, cx);
        // The databases pack: the store's events, whether the tool shows.
        this.init_databases(window, cx);
        this.init_console(window, cx);
        this.init_grid_edits(cx);
        // M12: the TODO tool.
        this.init_todo(window, cx);
        // M8: the workspace's breakpoints, loaded from and saved to layout.json.
        crate::breakpoints::persist(this.root.clone(), cx);
        // M12: the bookmarks the same way, and the tool's events.
        this.init_bookmarks(window, cx);
        // `launchTerminalOnOpen`: a shell in the bottom panel, the editor keeping the focus.
        if Self::settings(cx).launch_terminal_on_open() {
            this.new_terminal(None, false, window, cx);
        }
        this.refresh_git(cx);
        if cfg!(target_os = "macos") {
            this.set_native_menus(cx);
        }
        this.watch_disk(cx);
        // Linux: the desktop entry offered once, when none is found.
        this.offer_desktop_entry(cx);
        this.watch_shortcuts(cx);
        this.watch_vim_keys(cx);
        this.watch_drag_escape(cx);
        this.watch_inlay_hints(cx);
        // `autoSave: "OnFocus"`: every dirty document is written when the
        // window loses the focus.
        cx.observe_window_activation(window, |this, window, cx| {
            // M10: the workspace's own `autoSave` wins.
            let auto_save = crate::settings::for_root(cx, &this.root).auto_save();
            if cfg!(target_os = "macos") && window.is_window_active() {
                this.set_native_menus(cx);
            }
            if !window.is_window_active() && auto_save == AutoSave::OnFocus {
                this.autosave(cx);
            }
        })
        .detach();
        for path in open {
            this.open_path(path, false, cx);
        }
        if scratch {
            this.open_scratch(cx);
        }
        if this.panes[0].active.is_some() {
            this.focus_active_editor(cx);
        } else {
            // The file tree when a panel shows it, else the empty split: a
            // restored layout may show no Files tool (`focus_rest`).
            this.focus_editor_now(window, cx);
        }
        this
    }

    fn settings(cx: &App) -> &weep_settings::Settings {
        &cx.global::<AppSettings>().settings
    }

    fn layout(&self) -> Layout {
        Layout {
            left: self.panels[0].layout(),
            bottom: self.panels[1].layout(),
            right: self.panels[2].layout(),
            recent: self.recent.clone(),
            goto_preview_hidden: self.goto_preview_hidden,
            recent_runs: self.recent_runs.clone(),
            smart_mode: self.smart.enabled,
            editor_zoom: self.panes.get(self.active_pane).map_or(1., |p| p.zoom),
        }
    }

    fn save_layout(&self) {
        self.layout().save(&self.root);
        self.save_locations();
    }

    fn panel(&self, side: Side) -> &Panel {
        &self.panels[side.index()]
    }

    fn panel_mut(&mut self, side: Side) -> &mut Panel {
        &mut self.panels[side.index()]
    }

    // ---- tabs ---------------------------------------------------------------

    fn find_tab(&self, path: &Path, cx: &App) -> Option<(usize, usize)> {
        self.panes.iter().enumerate().find_map(|(p, pane)| {
            pane.tabs
                .iter()
                .position(|t| t.path(cx).as_deref() == Some(path))
                .map(|ix| (p, ix))
        })
    }

    /// The document for `path`, shared with every tab already showing it,
    /// else read from disk. `None` when the file cannot be read as text.
    fn document_for(&mut self, path: &Path, cx: &mut Context<Self>) -> Option<Entity<Document>> {
        if let Some(doc) = self
            .documents
            .iter()
            .find(|d| d.read(cx).path.as_deref() == Some(path))
        {
            return Some(doc.clone());
        }
        // M10: past `localBigFileMinimumThreshold` the file is not read;
        // its editor shows Fleet's empty state (`file_states.rs`).
        if let Some(bytes) = Self::big_file_size(path, cx) {
            let doc = cx.new(|cx| {
                let settings = &cx.global::<AppSettings>().settings;
                let mut doc = Document::new(Some(path.to_path_buf()), "", settings);
                doc.set_too_big(Some(bytes));
                doc
            });
            self.documents.push(doc.clone());
            return Some(doc);
        }
        let text = match std::fs::read(path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(_) => {
                    self.notify_error(
                        "Not a text file",
                        format!("{} is not UTF-8 text", path.display()),
                        cx,
                    );
                    return None;
                }
            },
            Err(e) => {
                self.notify_error("Cannot read file", format!("{}: {e}", path.display()), cx);
                return None;
            }
        };
        let doc = cx.new(|cx| {
            let settings = &cx.global::<AppSettings>().settings;
            Document::new(Some(path.to_path_buf()), &text, settings)
        });
        self.documents.push(doc.clone());
        self.diff_follow_document(&doc, cx);
        self.locations_follow_document(&doc, cx);
        self.smart_document_opened(&doc, cx);
        // The web pack's step 7: a save of a file a marker reads.
        self.frameworks_document_opened(&doc, cx);
        // M9: a Cargo.toml's completion and hints (the crates lane).
        self.manifest_document_opened(&doc, cx);
        // The web pack: a `package.json`'s scripts as run icons.
        self.manifest_places_opened(&doc, cx);
        // The databases pack: a SQL file's inspections.
        self.sql_document_opened(&doc, cx);
        // M12: the TODO tool follows its edits.
        self.todo_document_opened(&doc, cx);
        // The web pack: run icons on the tests the syntax tree shows.
        self.test_icons_document_opened(&doc, cx);
        Some(doc)
    }

    /// Drops the documents no tab shows any more (their server hears `didClose`).
    fn prune_documents(&mut self, cx: &App) {
        let shown: Vec<Entity<Document>> = self
            .every_tab()
            .filter_map(|t| t.editor())
            .map(|e| e.read(cx).document.clone())
            .collect();
        // A document no tab shows stays while it holds edits: a change
        // reverted from the Changed Files tab edits the file's document
        // and leaves it unsaved, as Fleet does (auto save writes it).
        let kept = |d: &Entity<Document>| shown.contains(d) || d.read(cx).is_dirty();
        let gone: Vec<PathBuf> = self
            .documents
            .iter()
            .filter(|d| !kept(d))
            .filter_map(|d| d.read(cx).path.clone())
            .collect();
        self.documents.retain(|d| kept(d));
        for path in gone {
            self.smart_document_closed(&path);
        }
    }

    fn new_editor(
        &mut self,
        document: Entity<Document>,
        cx: &mut Context<Self>,
    ) -> Entity<EditorView> {
        let editor = cx.new(|cx| EditorView::new(document, cx));
        cx.subscribe(&editor, |this, editor, event: &EditorEvent, cx| {
            match event {
                EditorEvent::Changed => {
                    // An edit promotes a preview tab to a real one.
                    for pane in &mut this.panes {
                        for tab in &mut pane.tabs {
                            if tab.editor() == Some(&editor) {
                                tab.preview = false;
                            }
                        }
                    }
                    this.schedule_autosave(cx);
                }
                EditorEvent::Copied(text) => this.remember_copied(text),
                EditorEvent::ContextMenu(position) => {
                    this.editor_context_menu(&editor, *position, cx)
                }
                // M8: the gutter's breakpoint menu (editor.rs, B).
                EditorEvent::BreakpointMenu {
                    position,
                    path,
                    line,
                } => this.breakpoint_context_menu(&editor, *position, path, *line, cx),
                // M12: the gutter's menu elsewhere (`workspace/bookmarks.rs`).
                EditorEvent::GutterMenu {
                    position,
                    path,
                    line,
                } => this.gutter_bookmark_menu(&editor, *position, path, *line, cx),
                EditorEvent::Saved => this.refresh_git(cx),
                EditorEvent::ShowDiff => {
                    let path = editor.read(cx).path(cx);
                    this.open_changed_files(path, cx);
                }
                EditorEvent::RunIcon {
                    config,
                    anchor,
                    shift,
                    alt,
                } => this.run_icon_click(&editor, *config, *anchor, *shift, *alt, cx),
                // M9: a gutter mark's click (the lsp lane answers it).
                EditorEvent::GutterMark { mark, anchor } => {
                    this.gutter_mark_clicked(&editor, mark, *anchor, cx)
                }
                // M10: the problems widget's sort menu.
                EditorEvent::ProblemsSortMenu { at } => this.problems_sort_menu(&editor, *at, cx),
                // Vim mode: what the engine asked of the workspace (`workspace/vim.rs`).
                EditorEvent::Vim(effects) => this.vim_effects(&editor, effects.clone(), cx),
                EditorEvent::CloseInterline
                | EditorEvent::Completion { .. }
                | EditorEvent::SignatureHelp
                | EditorEvent::Hover { .. }
                | EditorEvent::GoToDefinition { .. }
                | EditorEvent::ProblemFixes(_)
                | EditorEvent::ApplyProblemFix { .. }
                | EditorEvent::QuickFixPreview { .. }
                | EditorEvent::ApplyQuickFix { .. }
                | EditorEvent::ResolveCompletion(_)
                | EditorEvent::CodeVision { .. }
                | EditorEvent::Rename(_)
                | EditorEvent::Accepted { .. } => this.on_smart_editor_event(&editor, event, cx),
            }
            cx.notify()
        })
        .detach();
        self.smart_editor_created(&editor, cx);
        self.markdown_editor_created(&editor, cx);
        self.console_editor_created(&editor, cx);
        editor
    }

    /// `autoSave`: `autoSave.delay` ms after the last edit, every dirty
    /// document is written.
    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        let settings = crate::settings::for_root(cx, &self.root); // M10
        if settings.auto_save() != AutoSave::AfterDelay {
            return;
        }
        let delay = Duration::from_millis(settings.auto_save_delay_ms());
        self.autosave_generation += 1;
        let generation = self.autosave_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                if this.autosave_generation == generation {
                    this.autosave(cx);
                }
            });
        })
        .detach();
    }

    fn remember_copied(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.clipboard_history.retain(|t| t != text);
        self.clipboard_history.insert(0, text.to_string());
        self.clipboard_history.truncate(CLIPBOARD_HISTORY);
    }

    /// `localBigFileMinimumThreshold`: a file this big is not read; its
    /// size, when it is.
    fn big_file_size(path: &Path, cx: &App) -> Option<u64> {
        let threshold = Self::settings(cx).local_big_file_minimum_threshold_mb();
        std::fs::metadata(path)
            .ok()
            .map(|m| m.len())
            .filter(|len| *len as f64 >= threshold * 1024. * 1024.)
    }

    /// Opens `path` in the active split: in a preview tab (replacing the
    /// current preview) when `preview`, else in a tab of its own. An already
    /// open file is activated instead, and promoted when `preview` is false.
    pub fn open_path(&mut self, path: PathBuf, preview: bool, cx: &mut Context<Self>) {
        // A file whose tab was dropped on a panel is shown there.
        let docked = self
            .docked
            .iter()
            .find(|(_, tab)| tab.path(cx).as_deref() == Some(path.as_path()))
            .and_then(|(_, tab)| self.docked_place(tab.id()));
        if let Some((side, h, ix)) = docked {
            let panel = self.panel_mut(side);
            panel.open = true;
            panel.current = h;
            panel.active = ix;
            if let Some(tab) = self.docked_tab(self.panel(side).tools[ix].instance) {
                let handle = tab.focus_handle(cx);
                self.focus_later(handle, cx);
            }
            cx.notify();
            return;
        }
        if let Some((p, ix)) = self.find_tab(&path, cx) {
            self.active_pane = p;
            self.panes[p].active = Some(ix);
            if !preview {
                self.panes[p].tabs[ix].preview = false;
            }
            self.panes[p].scroll.scroll_to_item(ix);
            self.after_activate(cx);
            return;
        }
        self.open_path_unchecked(path, preview, cx);
    }

    fn open_path_unchecked(&mut self, path: PathBuf, preview: bool, cx: &mut Context<Self>) {
        let Some(document) = self.document_for(&path, cx) else {
            return;
        };
        let editor = self.new_editor(document, cx);
        let p = self.active_pane;
        let pane = &mut self.panes[p];
        let existing_preview = pane.tabs.iter().position(|t| t.preview && !t.is_dirty(cx));
        match (preview, existing_preview) {
            (true, Some(ix)) => {
                pane.tabs[ix].view = TabView::Editor(editor);
                pane.active = Some(ix);
            }
            _ => {
                pane.tabs.push(Tab {
                    view: TabView::Editor(editor),
                    preview,
                });
                pane.active = Some(pane.tabs.len() - 1);
            }
        }
        let ix = pane.active.unwrap_or(0);
        pane.scroll.scroll_to_item(ix);
        self.prune_documents(cx);
        self.after_activate(cx);
    }

    /// Opens a file WEEP owns (settings, keymap), creating it with `template` first.
    fn open_own_file(&mut self, path: Option<PathBuf>, template: &str, cx: &mut Context<Self>) {
        let Some(path) = path else { return };
        if !path.exists() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(e) = std::fs::write(&path, template) {
                self.notify_error("Cannot create file", format!("{}: {e}", path.display()), cx);
                return;
            }
        }
        self.open_path(path, false, cx);
        self.focus_active_editor(cx);
    }

    /// After a tab became active: the tree follows (`files.selectOpenedFile`).
    fn after_activate(&mut self, cx: &mut Context<Self>) {
        self.locations_activated(cx);
        if let Some(path) = self.active_editor().and_then(|e| e.read(cx).path(cx)) {
            self.touch_recent(&path);
            self.file_tree.update(cx, |tree, cx| {
                if tree.select_path(&path) {
                    cx.notify();
                }
            });
        }
        cx.notify();
    }

    fn active_editor(&self) -> Option<&Entity<EditorView>> {
        // An editor tab dropped on a panel is the active one while it has
        // the keyboard focus.
        let docked = self.docked_active.and_then(|id| self.docked_tab(id));
        if let Some(editor) = docked.and_then(Tab::editor) {
            return Some(editor);
        }
        self.panes
            .get(self.active_pane)
            .and_then(Pane::active_tab)
            .and_then(Tab::editor)
    }

    fn focus_active_editor(&self, cx: &mut Context<Self>) {
        if let Some(editor) = self.active_editor() {
            let handle = editor.read(cx).focus_handle(cx);
            self.focus_later(handle, cx);
        }
    }

    /// The active tab's focus, whatever it shows; with no tab the file
    /// tree's while a panel shows it, else the empty split's own
    /// (`focus_rest`): always something on screen, so the keys have a path.
    fn active_focus_handle(&self, cx: &App) -> FocusHandle {
        let pane = self.panes.get(self.active_pane);
        let tab = pane.and_then(Pane::active_tab);
        match focus_rest(tab.is_some(), self.file_tree_shown()) {
            FocusRest::Tab => tab.map(|tab| tab.focus_handle(cx)),
            FocusRest::Tree => None,
            FocusRest::Pane => pane.map(|pane| pane.focus_handle.clone()),
        }
        .unwrap_or_else(|| self.file_tree.read(cx).focus_handle(cx))
    }

    /// Whether the file tree is on screen: Files is the tab shown in an
    /// open panel (or in one of its halves).
    fn file_tree_shown(&self) -> bool {
        self.panels.iter().any(|panel| {
            panel.open
                && panel
                    .halves
                    .iter()
                    .any(|half| half.tools.get(half.active).map(|t| t.tool) == Some(Tool::Files))
        })
    }

    fn focus_editor_now(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.active_focus_handle(cx).focus(window, cx);
    }

    /// After a popup or a dialog closed: the active editor gets the focus.
    /// Without one, the active tab (as when Goto closes, whatever it shows:
    /// Changed Files and Settings have no editor) or the file tree, unless
    /// a click that closed it already moved the focus from `closed`.
    fn focus_after(&self, closed: FocusHandle, cx: &mut Context<Self>) {
        if self.active_editor().is_some() {
            self.focus_active_editor(cx);
            return;
        }
        let target = self.active_focus_handle(cx);
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                // The focus may be in the closed dialog's field, which has
                // a handle of its own below `closed`.
                if closed.contains_focused(window, cx) {
                    target.focus(window, cx);
                }
            });
        });
    }

    fn activate_tab(
        &mut self,
        pane: usize,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if pane >= self.panes.len() || ix >= self.panes[pane].tabs.len() {
            return;
        }
        self.active_pane = pane;
        self.panes[pane].active = Some(ix);
        self.panes[pane].scroll.scroll_to_item(ix);
        self.focus_editor_now(window, cx);
        self.after_activate(cx);
    }

    /// Closes one tab, asking first when that would lose unsaved edits.
    fn close_tab_at(&mut self, p: usize, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.panes.get(p).and_then(|pane| pane.tabs.get(ix)) {
            self.close_tabs(vec![tab.id()], window, cx);
        }
    }

    /// Takes the tab out, asking nothing; the caller moves the focus and
    /// calls `after_activate`.
    fn remove_tab(&mut self, p: usize, ix: usize, cx: &mut Context<Self>) {
        let tab = self.panes[p].tabs.remove(ix);
        if let Some(path) = tab.path(cx) {
            self.closed.push(path);
        }
        // A tool among the editor's tabs: its shell or run ends with its tab.
        if let TabView::Tool(hosted) = &tab.view {
            self.tool_tab_gone(hosted.tab, cx);
        }
        drop(tab);
        self.prune_documents(cx);
        let pane = &mut self.panes[p];
        pane.active = if pane.tabs.is_empty() {
            None
        } else {
            Some(
                pane.active
                    .map(|a| {
                        if a > ix {
                            a - 1
                        } else {
                            a.min(pane.tabs.len() - 1)
                        }
                    })
                    .unwrap_or(0),
            )
        };
        if pane.tabs.is_empty() && self.panes.len() > 1 && Self::settings(cx).close_empty_split() {
            self.remove_pane(p);
        }
    }

    fn remove_pane(&mut self, p: usize) {
        let pane = self.panes.remove(p);
        self.splits.remove(pane.id);
        self.active_pane = active_after_removal(self.active_pane, p, self.panes.len());
    }

    /// Over a split showing an editor, Ctrl with the wheel zooms the
    /// split's text (`zoom.rs`).
    fn zoom_canvas(&self, id: usize, cx: &Context<Self>) -> impl IntoElement {
        let (get, set) = (cx.entity().downgrade(), cx.entity().downgrade());
        let target = crate::zoom::Target {
            kind: crate::zoom::Kind::Editor,
            get: Rc::new(move |cx| {
                get.upgrade()
                    .and_then(|w| {
                        let w = w.read(cx);
                        w.pane_index(id).map(|p| w.panes[p].zoom)
                    })
                    .unwrap_or(1.)
            }),
            set: Rc::new(move |zoom, cx| {
                let _ = set.update(cx, |this, cx| this.set_pane_zoom(id, zoom, cx));
            }),
        };
        gpui::canvas(
            |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
            move |_, hitbox, window, cx| crate::wheel::zoom_target(&hitbox, target, window, cx),
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn set_pane_zoom(&mut self, id: usize, zoom: f32, cx: &mut Context<Self>) {
        if let Some(p) = self.pane_index(id) {
            self.panes[p].zoom = zoom;
            self.save_layout();
            cx.notify();
        }
    }

    /// "Reset all" of the zoom indicator, in this window: every split's and
    /// terminal's zoom back to 100 %.
    fn reset_text_zoom(&mut self, cx: &mut Context<Self>) {
        for pane in &mut self.panes {
            pane.zoom = 1.;
        }
        for (_, view) in &self.terminals {
            view.update(cx, |v, cx| v.set_zoom(1., cx));
        }
        self.save_layout();
        cx.notify();
    }

    fn pane_index(&self, id: usize) -> Option<usize> {
        self.panes.iter().position(|pane| pane.id == id)
    }

    /// A new, empty split on `edge`'s side of split `p`, the two taking
    /// halves of what `p` had. Says where the new one is; the active split
    /// stays the active one.
    fn insert_pane(
        &mut self,
        p: usize,
        edge: crate::tiling::Edge,
        cx: &mut Context<Self>,
    ) -> usize {
        let mut pane = Pane::new(cx);
        // A new split reads as large as the one it came from.
        pane.zoom = self.panes[p].zoom;
        let id = pane.id;
        let active = self.panes[self.active_pane].id;
        self.splits.split(self.panes[p].id, edge, id);
        self.panes.push(pane);
        // The splits lie in the tree's reading order.
        let order = self.splits.leaves();
        self.panes
            .sort_by_key(|pane| order.iter().position(|i| *i == pane.id));
        self.active_pane = self.pane_index(active).unwrap_or(0);
        self.pane_index(id).unwrap_or(0)
    }

    fn move_tab(
        &mut self,
        from: (usize, usize),
        to_pane: usize,
        to_ix: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let (fp, fi) = from;
        if fp >= self.panes.len() || fi >= self.panes[fp].tabs.len() || to_pane >= self.panes.len()
        {
            return;
        }
        let tab = self.panes[fp].tabs.remove(fi);
        let pane = &mut self.panes[fp];
        pane.active = if pane.tabs.is_empty() {
            None
        } else {
            Some(
                pane.active
                    .map(|a| {
                        if a > fi {
                            a - 1
                        } else {
                            a.min(pane.tabs.len() - 1)
                        }
                    })
                    .unwrap_or(0),
            )
        };
        let target = &mut self.panes[to_pane];
        let to_ix = tab_insert_index(fp == to_pane, fi, to_ix, target.tabs.len());
        target.tabs.insert(to_ix, tab);
        target.active = Some(to_ix);
        self.active_pane = to_pane;
        if self.panes[fp].tabs.is_empty()
            && fp != to_pane
            && self.panes.len() > 1
            && Self::settings(cx).close_empty_split()
        {
            self.remove_pane(fp);
            if to_pane > fp {
                self.active_pane = to_pane - 1;
            }
        }
        self.after_activate(cx);
    }

    // ---- actions --------------------------------------------------------------

    fn save(&mut self, _: &Save, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.active_editor().cloned() {
            self.save_editor(&editor, cx);
        }
    }

    fn save_all(&mut self, _: &SaveAll, _: &mut Window, cx: &mut Context<Self>) {
        let tabs = self.every_tab();
        // The active editor first: its carets' rows are not trimmed.
        let editors = self
            .active_editor()
            .into_iter()
            .chain(tabs.filter_map(|t| t.editor()))
            .map(|e| (e.clone(), e.read(cx).document.entity_id()));
        for editor in one_per_document(editors) {
            self.save_editor(&editor, cx);
        }
    }

    fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_focused_terminal(window, cx) {
            return;
        }
        let p = self.active_pane;
        if let Some(ix) = self.panes[p].active {
            self.close_tab_at(p, ix, window, cx);
        }
    }

    /// The tabs of pane `p` that `which` picks, the last first (the order
    /// they close in).
    fn tab_ids(&self, p: usize, which: impl Fn(usize, &Tab) -> bool) -> Vec<EntityId> {
        let tabs = self.panes[p].tabs.iter().enumerate().rev();
        tabs.filter(|(ix, tab)| which(*ix, tab))
            .map(|(_, tab)| tab.id())
            .collect()
    }

    fn close_other_tabs(
        &mut self,
        _: &CloseOtherTabs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.active_pane;
        let Some(keep) = self.panes[p].active else {
            return;
        };
        let tabs = self.tab_ids(p, |ix, _| ix != keep);
        self.close_tabs(tabs, window, cx);
    }

    fn close_tabs_to_the_right(
        &mut self,
        _: &CloseTabsToTheRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.active_pane;
        let Some(keep) = self.panes[p].active else {
            return;
        };
        let tabs = self.tab_ids(p, |ix, _| ix > keep);
        self.close_tabs(tabs, window, cx);
    }

    fn close_saved_tabs(
        &mut self,
        _: &CloseSavedTabs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.active_pane;
        let tabs = self.tab_ids(p, |_, tab| !tab.is_dirty(cx));
        self.close_tabs(tabs, window, cx);
    }

    fn reopen_closed_tab(
        &mut self,
        _: &ReopenClosedTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self.closed.pop() {
            self.open_path(path, false, cx);
            self.focus_editor_now(window, cx);
        }
    }

    fn close_window(&mut self, _: &CloseWindow, _: &mut Window, cx: &mut Context<Self>) {
        self.close_window_command(cx);
    }

    fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.active_pane;
        if let Some(ix) = self.panes[p].active {
            let n = self.panes[p].tabs.len();
            self.activate_tab(p, (ix + 1) % n, window, cx);
        }
    }

    fn prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.active_pane;
        if let Some(ix) = self.panes[p].active {
            let n = self.panes[p].tabs.len();
            self.activate_tab(p, (ix + n - 1) % n, window, cx);
        }
    }

    /// Alt+1, Alt+2, Alt+3 as Fleet's (the keyboard probe, §6): an open
    /// panel without the focus takes it, one holding it hides, a hidden one
    /// shows and takes it. `by_button`: the toolbar's toggle, which hides an
    /// open panel whatever holds the focus (`panel_toggle`).
    fn toggle_panel(
        &mut self,
        side: Side,
        by_button: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = self.panel(side);
        let focused = panel.open && panel.contains_focused(window, cx);
        match panel_toggle(panel.open, focused, by_button) {
            PanelToggle::Hide => {
                self.panel_mut(side).open = false;
                // Only a panel that held the focus hands it to the editor:
                // a button's click leaves it where it was, as Fleet's.
                if focused {
                    self.focus_editor_now(window, cx);
                }
            }
            PanelToggle::Focus | PanelToggle::ShowAndFocus => {
                let panel = self.panel_mut(side);
                panel.open = true;
                if panel.tools.is_empty() {
                    // Fleet gives the empty panel's button the keyboard focus (batch 2).
                    panel.button_focus.focus(window, cx);
                } else {
                    let active = panel.active;
                    self.focus_tool_tab(side, active, window, cx);
                }
            }
        }
        self.save_layout();
        cx.notify();
    }

    fn toggle_left(&mut self, _: &ToggleLeftPanel, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_panel(Side::Left, false, window, cx);
    }
    fn toggle_bottom(
        &mut self,
        _: &ToggleBottomPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_panel(Side::Bottom, false, window, cx);
    }
    fn toggle_right(&mut self, _: &ToggleRightPanel, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_panel(Side::Right, false, window, cx);
    }
    fn hide_all(&mut self, _: &HideAllPanels, window: &mut Window, cx: &mut Context<Self>) {
        for panel in &mut self.panels {
            panel.open = false;
        }
        self.focus_editor_now(window, cx);
        self.save_layout();
        cx.notify();
    }
    /// `hide-active-panel`: the panel holding the keyboard focus closes.
    fn hide_active(&mut self, _: &HideActivePanel, window: &mut Window, cx: &mut Context<Self>) {
        let focused = Side::ALL
            .into_iter()
            .find(|s| self.panel(*s).open && self.panel(*s).contains_focused(window, cx));
        if let Some(side) = focused {
            self.panel_mut(side).open = false;
            self.focus_editor_now(window, cx);
            self.save_layout();
            cx.notify();
        }
    }
    fn focus_editor(&mut self, _: &FocusEditor, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_editor_now(window, cx);
    }
    /// `new-file`: a scratch file when `createScratchOnNewFile` is on, else a
    /// prompt for the name of a file in the Files tree's selected folder (the
    /// active file's folder, or the root).
    fn new_file(&mut self, _: &NewFile, window: &mut Window, cx: &mut Context<Self>) {
        if Self::settings(cx).create_scratch_on_new_file() {
            self.open_scratch(cx);
            self.focus_editor_now(window, cx);
            return;
        }
        let dir = self.target_dir(window, cx);
        self.open_prompt(PromptKind::NewFile { dir }, "", Vec::new(), window, cx);
    }

    /// The folder a new file goes into: the Files tree's selection when the
    /// tree has the focus, else the active file's folder, else the root.
    fn target_dir(&self, window: &Window, cx: &App) -> PathBuf {
        let tree = self.file_tree.read(cx);
        if tree.focus_handle(cx).contains_focused(window, cx) {
            if let Some(dir) = tree.selected_dir() {
                return dir;
            }
        }
        self.active_editor()
            .and_then(|e| e.read(cx).path(cx))
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| self.root.clone())
    }

    /// Where scratch files live: `scratches/` in WEEP's config folder.
    fn scratch_dir() -> Option<PathBuf> {
        weep_settings::weep_config_dir().map(|d| d.join("scratches"))
    }

    /// `--scratch` and `createScratchOnNewFile`: a fresh `scratch_N.txt`.
    fn open_scratch(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = Self::scratch_dir() else {
            return;
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.notify_error(
                "Cannot create folder",
                format!("{}: {e}", dir.display()),
                cx,
            );
            return;
        }
        let path = (1..)
            .map(|n| dir.join(format!("scratch_{n}.txt")))
            .find(|p| !p.exists())
            .expect("a free scratch name");
        if let Err(e) = std::fs::write(&path, "") {
            self.notify_error("Cannot create file", format!("{}: {e}", path.display()), cx);
            return;
        }
        self.open_path(path, false, cx);
    }

    /// The file an action on "the current file" means: the Files tree's
    /// selected row when the tree has the focus, else the active tab's file.
    fn target_file(&self, window: &Window, cx: &App) -> Option<PathBuf> {
        let tree = self.file_tree.read(cx);
        if tree.focus_handle(cx).contains_focused(window, cx) {
            return tree.selected_path();
        }
        self.active_editor().and_then(|e| e.read(cx).path(cx))
    }

    fn open_prompt(
        &mut self,
        kind: PromptKind,
        initial: &str,
        items: Vec<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = cx.new(|cx| Prompt::new(kind, initial, items, cx));
        cx.subscribe(&prompt, |this, prompt, event: &PromptEvent, cx| {
            if this.prompt.as_ref() != Some(&prompt) {
                return;
            }
            match event {
                PromptEvent::Confirm { text, index } => {
                    let kind = prompt.read(cx).kind.clone();
                    // Fleet's branch prompt stays open over a name that
                    // exists and says so under the field (branch-09).
                    if matches!(kind, PromptKind::NewBranch { .. }) {
                        if let Some(error) = this.branch_name_error(text) {
                            prompt.update(cx, |p, cx| p.set_error(error, cx));
                            return;
                        }
                    }
                    // `open`: a path that is not there keeps the prompt,
                    // with Fleet's words under the field.
                    // A grid's export: a name that cannot be written
                    // keeps the prompt, with the reason under the field.
                    if let PromptKind::ExportPath { base } = &kind {
                        if let Err(error) = this.export_entered(base, text, cx) {
                            prompt.update(cx, |p, cx| p.set_error(error, cx));
                            return;
                        }
                        this.prompt = None;
                        this.focus_active_editor(cx);
                        cx.notify();
                        return;
                    }
                    if let PromptKind::OpenPath { base } = &kind {
                        if !this.open_entered_path(&base.clone(), text, cx) {
                            prompt.update(cx, |p, cx| p.set_error(crate::open_path::NOT_FOUND, cx));
                            return;
                        }
                        this.prompt = None;
                        this.focus_active_editor(cx);
                        cx.notify();
                        return;
                    }
                    this.prompt = None;
                    this.confirm_prompt(kind, text.clone(), *index, cx);
                }
                PromptEvent::Cancel => {
                    this.prompt = None;
                    this.focus_active_editor(cx);
                }
            }
            cx.notify();
        })
        .detach();
        prompt.read(cx).focus_handle(cx).focus(window, cx);
        self.prompt = Some(prompt);
        self.jump_to = None;
        cx.notify();
    }

    fn confirm_prompt(
        &mut self,
        kind: PromptKind,
        text: String,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        match kind {
            PromptKind::NewFile { dir } => {
                let name = text.trim();
                if !name.is_empty() {
                    let path = dir.join(name);
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    if path.exists() {
                        self.notify_error("File exists", path.display().to_string(), cx);
                    } else if let Err(e) = std::fs::write(&path, "") {
                        self.notify_error(
                            "Cannot create file",
                            format!("{}: {e}", path.display()),
                            cx,
                        );
                    } else {
                        self.files_changed(cx);
                        self.open_path(path, false, cx);
                    }
                }
            }
            PromptKind::NewFolder { dir } => {
                let name = text.trim();
                if !name.is_empty() {
                    let path = dir.join(name);
                    match std::fs::create_dir_all(&path) {
                        Ok(()) => {
                            self.files_changed(cx);
                            self.file_tree.update(cx, |tree, _| {
                                tree.select_path(&path);
                            });
                        }
                        Err(e) => self.notify_error(
                            "Cannot create folder",
                            format!("{}: {e}", path.display()),
                            cx,
                        ),
                    }
                }
            }
            PromptKind::Rename { path } => {
                let name = text.trim();
                if !name.is_empty() {
                    let to = path.with_file_name(name);
                    if to != path {
                        match std::fs::rename(&path, &to) {
                            Ok(()) => self.path_renamed(&path, to, cx),
                            Err(e) => self.notify_error(
                                "Cannot rename",
                                format!("{}: {e}", path.display()),
                                cx,
                            ),
                        }
                    }
                }
            }
            PromptKind::LineEndings => {
                if let Some(editor) = self.active_editor().cloned() {
                    editor.update(cx, |e, cx| e.set_crlf(index == 1, cx));
                }
            }
            PromptKind::NewBranch { from } => {
                self.create_branch(weep_git::sanitize_branch_name(&text), from, cx)
            }
            // M10: "Add Rust Toolchain..." (`workspace/toolchains.rs`).
            PromptKind::ToolchainFolder { kind } => self.add_toolchain_folder(kind, &text, cx),
            // Handled as it is entered (`open_entered_path`).
            PromptKind::OpenPath { .. } | PromptKind::ExportPath { .. } => {}
            PromptKind::PasteHistory => {
                if let (Some(text), Some(editor)) = (
                    self.clipboard_history.get(index).cloned(),
                    self.active_editor().cloned(),
                ) {
                    editor.update(cx, |e, cx| e.paste_text(&text, cx));
                }
            }
        }
        self.focus_active_editor(cx);
    }

    /// After a file or a folder was renamed or moved on disk: whatever was
    /// kept under its old path follows (the documents and their tabs, the
    /// breakpoints, the recent and closed files, the navigation history,
    /// the language servers), and the tree reloads.
    fn path_renamed(&mut self, from: &Path, to: PathBuf, cx: &mut Context<Self>) {
        if let Some(store) = BreakpointStore::try_global(cx) {
            store.update(cx, |store, cx| store.rename_path(from, &to, cx));
        }
        // M12: and the bookmarks.
        if let Some(store) = crate::bookmarks::BookmarkStore::try_global(cx) {
            store.update(cx, |store, cx| store.rename_path(from, &to, cx));
        }
        self.smart_path_renamed(from, &to);
        for doc in self.documents.clone() {
            let moved = doc
                .read(cx)
                .path
                .as_deref()
                .and_then(|path| moved_path(path, from, &to));
            if moved.is_some() {
                doc.update(cx, |d, cx| d.set_path(moved, cx));
                self.smart_document_opened(&doc, cx);
            }
        }
        self.smart_refresh_editors(cx);
        for path in self.recent.iter_mut().chain(&mut self.closed) {
            if let Some(moved) = moved_path(path, from, &to) {
                *path = moved;
            }
        }
        self.locations.renamed(from, &to);
        // A recent file the moved one took the place of.
        let mut seen = std::collections::HashSet::new();
        self.recent.retain(|path| seen.insert(path.clone()));
        self.save_layout();
        self.files_changed(cx);
        self.file_tree.update(cx, |tree, _| {
            tree.select_path(&to);
        });
        cx.notify();
    }

    /// M8: a debugger tool opens a frame's or a breakpoint's line, or shows
    /// a menu (the variables' right click, the thread chooser).
    fn on_debug_view_event<V>(
        &mut self,
        _: &Entity<V>,
        event: &crate::debug_tool::DebugViewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            crate::debug_tool::DebugViewEvent::Open { path, line, focus } => {
                let focused = window.focused(cx);
                self.open_path(path.clone(), false, cx);
                if let Some(editor) = self.active_editor().cloned() {
                    editor.update(cx, |e, cx| e.goto(*line, 0, cx));
                }
                if *focus {
                    self.focus_active_editor(cx);
                } else if let Some(handle) = focused {
                    handle.focus(window, cx);
                }
            }
            crate::debug_tool::DebugViewEvent::Menu { position, entries } => {
                let entries = std::mem::take(&mut *entries.borrow_mut());
                let focus = window.focused(cx);
                self.open_menu(entries, *position, focus, cx);
            }
        }
    }

    /// `goto/line`: the "Jump to" card.
    fn goto_line(&mut self, _: &GotoLine, window: &mut Window, cx: &mut Context<Self>) {
        // With no editor the card still opens and says so (Fleet's "Open a
        // file to go to a line").
        let file = self.active_editor().map(|editor| {
            let document = editor.read(cx).document.read(cx);
            (document.title(), document.buffer.line_count())
        });
        let jump_to = cx.new(|cx| JumpTo::new(file, cx));
        cx.subscribe(&jump_to, Self::on_jump_to_event).detach();
        jump_to.read(cx).focus_handle(cx).focus(window, cx);
        self.jump_to = Some(jump_to);
        // It takes the place of the Goto panel or of a prompt.
        self.goto = None;
        self.prompt = None;
        cx.notify();
    }

    fn on_jump_to_event(
        &mut self,
        jump_to: Entity<JumpTo>,
        event: &JumpToEvent,
        cx: &mut Context<Self>,
    ) {
        if self.jump_to.as_ref() != Some(&jump_to) {
            return;
        }
        self.jump_to = None;
        if let (JumpToEvent::Jump(target), Some(editor)) = (event, self.active_editor().cloned()) {
            // Fleet's `back` returns from a `goto/line` (M10 pass).
            self.record_history(cx);
            editor.update(cx, |e, cx| {
                let caret = e.cursor_position(cx);
                let buffer = &e.document.read(cx).buffer;
                let to = target.resolve(caret, buffer.line_count(), |row| buffer.line_len(row));
                e.goto(to.row, to.column, cx);
            });
        }
        self.focus_active_editor(cx);
        cx.notify();
    }

    fn rename_file(&mut self, _: &RenameFile, window: &mut Window, cx: &mut Context<Self>) {
        // In the tree, a compact chain's underlined name alone (F2 there).
        let tree = self.file_tree.read(cx);
        let in_tree = tree.focus_handle(cx).contains_focused(window, cx);
        let path = match in_tree {
            true => tree.rename_target(),
            false => self.target_file(window, cx),
        };
        let Some(path) = path else {
            return;
        };
        if self
            .file_tree
            .update(cx, |tree, cx| tree.start_rename(&path, window, cx))
        {
            return;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.open_prompt(PromptKind::Rename { path }, &name, Vec::new(), window, cx);
    }

    /// `files/delete`: Fleet removes a file at once, no dialog (ninth pass),
    /// and asks first for a folder ("Delete Folder", M10 pass); WEEP sends
    /// them to the system trash (every selected row when the tree has the
    /// focus) and closes their tabs.
    fn delete_file(&mut self, _: &DeleteFile, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.target_files(window, cx);
        let folders = paths.iter().filter(|p| p.is_dir()).count();
        if folders == 0 {
            for path in &paths {
                self.delete_path(path, cx);
            }
            return;
        }
        let name = |p: &Path| {
            p.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default()
        };
        // Fleet's words for one folder; several rows are WEEP's (estimate).
        let (title, what) = match paths.as_slice() {
            [one] => ("Delete Folder", format!("'{}'", name(one))),
            _ => ("Delete", format!("{} items", paths.len())),
        };
        self.confirm(
            title.into(),
            Some(format!("Do you want to delete {what}? This action cannot be undone.").into()),
            vec![
                DialogButton::dangerous("Delete"),
                DialogButton::secondary("Cancel"),
            ],
            cx,
            move |this, choice, cx| {
                if choice == 0 {
                    for path in &paths {
                        this.delete_path(path, cx);
                    }
                }
            },
        );
    }

    fn delete_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        let result = trash::delete(path).map_err(|e| std::io::Error::other(e.to_string()));
        if let Err(e) = result {
            self.notify_error("Cannot delete", format!("{}: {e}", path.display()), cx);
            return;
        }
        // M12: its bookmarks go with it.
        if let Some(store) = crate::bookmarks::BookmarkStore::try_global(cx) {
            store.update(cx, |store, cx| store.remove_under(path, cx));
        }
        for p in 0..self.panes.len() {
            for ix in (0..self.panes[p].tabs.len()).rev() {
                let under = self.panes[p].tabs[ix]
                    .path(cx)
                    .is_some_and(|f| f == path || f.starts_with(path));
                if under {
                    self.panes[p].tabs.remove(ix);
                    let pane = &mut self.panes[p];
                    pane.active = if pane.tabs.is_empty() {
                        None
                    } else {
                        Some(pane.active.unwrap_or(0).min(pane.tabs.len() - 1))
                    };
                }
            }
        }
        // Its tabs dropped on panels go too.
        let docked: Vec<EntityId> = self
            .docked
            .iter()
            .filter(|(_, tab)| {
                tab.path(cx)
                    .is_some_and(|f| f == path || f.starts_with(path))
            })
            .map(|(_, tab)| tab.id())
            .collect();
        for id in docked {
            self.remove_docked(id, cx);
        }
        self.closed.retain(|c| c != path);
        self.prune_documents(cx);
        self.files_changed(cx);
        self.focus_active_editor(cx);
        cx.notify();
    }

    fn change_line_endings(
        &mut self,
        _: &ChangeLineEndings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_editor().is_none() {
            return;
        }
        self.open_prompt(
            PromptKind::LineEndings,
            "",
            vec!["LF".into(), "CRLF".into()],
            window,
            cx,
        );
    }

    fn paste_from_history(
        &mut self,
        _: &PasteFromHistory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_editor().is_none() || self.clipboard_history.is_empty() {
            return;
        }
        let items = self
            .clipboard_history
            .iter()
            .map(|t| {
                let one_line: String = t.lines().next().unwrap_or("").chars().take(120).collect();
                if t.contains('\n') {
                    format!("{one_line} …").into()
                } else {
                    one_line.into()
                }
            })
            .collect();
        self.open_prompt(PromptKind::PasteHistory, "", items, window, cx);
    }

    // ---- find and replace ------------------------------------------------------

    fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_text_hidden(cx) {
            return;
        }
        let bar = self.panes[self.active_pane].find.clone();
        bar.update(cx, |bar, cx| bar.show(false, window, cx));
    }
    fn replace(&mut self, _: &Replace, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_text_hidden(cx) {
            return;
        }
        let bar = self.panes[self.active_pane].find.clone();
        bar.update(cx, |bar, cx| bar.show(true, window, cx));
    }
    fn replace_one(&mut self, _: &ReplaceOne, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_text_hidden(cx) {
            return;
        }
        let bar = self.panes[self.active_pane].find.clone();
        bar.update(cx, |bar, cx| bar.replace_one(cx));
    }
    fn replace_all(&mut self, _: &ReplaceAll, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_text_hidden(cx) {
            return;
        }
        let bar = self.panes[self.active_pane].find.clone();
        bar.update(cx, |bar, cx| bar.replace_all(cx));
    }
    fn next_occurrence(&mut self, _: &NextOccurrence, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_text_hidden(cx) {
            return;
        }
        let bar = self.panes[self.active_pane].find.clone();
        bar.update(cx, |bar, cx| bar.next(cx));
    }
    fn prev_occurrence(&mut self, _: &PrevOccurrence, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_text_hidden(cx) {
            return;
        }
        let bar = self.panes[self.active_pane].find.clone();
        bar.update(cx, |bar, cx| bar.prev(cx));
    }
    fn quit(&mut self, _: &Quit, _: &mut Window, cx: &mut Context<Self>) {
        self.request_quit(cx);
    }

    /// `split-right`: a new split to the right of the active one, holding a
    /// second view on the active tab's document (same buffer, its own caret),
    /// which takes the focus.
    fn split_right(&mut self, _: &SplitRight, window: &mut Window, cx: &mut Context<Self>) {
        self.split_active(crate::tiling::Edge::Right, window, cx);
    }

    /// `split-down`: the same, the new split below the active one.
    fn split_down(&mut self, _: &SplitDown, window: &mut Window, cx: &mut Context<Self>) {
        self.split_active(crate::tiling::Edge::Bottom, window, cx);
    }

    /// A new split at `edge` of the active one, holding a second view of
    /// its active file (`split-right`, `split-down`, Vim's `:sp` and `:vs`).
    fn split_active(
        &mut self,
        edge: crate::tiling::Edge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.active_pane;
        let source = self.panes[p]
            .active_tab()
            .and_then(Tab::editor)
            .map(|e| e.read(cx).document.clone());
        let new = self.insert_pane(p, edge, cx);
        if let Some(document) = source {
            let editor = self.new_editor(document, cx);
            let pane = &mut self.panes[new];
            pane.tabs.push(Tab {
                view: TabView::Editor(editor),
                preview: false,
            });
            pane.active = Some(0);
        }
        self.active_pane = new;
        self.focus_editor_now(window, cx);
        cx.notify();
    }

    /// `unsplit`: the active split's tabs join the one to its left (or right).
    fn unsplit(&mut self, _: &Unsplit, window: &mut Window, cx: &mut Context<Self>) {
        if self.panes.len() < 2 {
            return;
        }
        let p = self.active_pane;
        let target = if p > 0 { p - 1 } else { 1 };
        let pane = self.panes.remove(p);
        self.splits.remove(pane.id);
        let target = if target > p { target - 1 } else { target };
        let dest = &mut self.panes[target];
        let first = dest.tabs.len();
        dest.tabs.extend(pane.tabs);
        if let Some(a) = pane.active {
            dest.active = Some(first + a);
        } else if dest.active.is_none() && !dest.tabs.is_empty() {
            dest.active = Some(0);
        }
        self.active_pane = target;
        self.focus_editor_now(window, cx);
        self.after_activate(cx);
    }

    fn focus_pane(&mut self, p: usize, window: &mut Window, cx: &mut Context<Self>) {
        if p < self.panes.len() {
            self.active_pane = p;
            self.focus_editor_now(window, cx);
            self.after_activate(cx);
        }
    }
    fn focus_next_split(
        &mut self,
        _: &FocusNextSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = (self.active_pane + 1) % self.panes.len();
        self.focus_pane(p, window, cx);
    }
    fn focus_previous_split(
        &mut self,
        _: &FocusPreviousSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let n = self.panes.len();
        self.focus_pane((self.active_pane + n - 1) % n, window, cx);
    }
    fn focus_first_split(
        &mut self,
        _: &FocusFirstSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_pane(0, window, cx);
    }
    fn focus_last_split(
        &mut self,
        _: &FocusLastSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_pane(self.panes.len() - 1, window, cx);
    }

    /// `focus-{left,right,top,bottom}-split`: the split beside the active
    /// one on that side, when there is one.
    fn focus_split_beside(
        &mut self,
        edge: crate::tiling::Edge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.panes[self.active_pane].id;
        let beside = self.splits.neighbour(id, edge);
        if let Some(p) = beside.and_then(|id| self.pane_index(id)) {
            self.focus_pane(p, window, cx);
        }
    }

    /// `move-tab-to-{left,right,top,bottom}-split`: the active tab joins the
    /// split beside its own on that side; with none there a new one opens
    /// (estimate, as `move-tab-to-next-split` past the last: Fleet's not
    /// probed), unless the tab is alone in its split.
    fn move_tab_beside(
        &mut self,
        edge: crate::tiling::Edge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.active_pane;
        let Some(ix) = self.panes[p].active else {
            return;
        };
        let beside = self.splits.neighbour(self.panes[p].id, edge);
        let to = match beside.and_then(|id| self.pane_index(id)) {
            Some(to) => to,
            None if self.panes[p].tabs.len() < 2 => return,
            None => self.insert_pane(p, edge, cx),
        };
        let p = self.active_pane;
        self.move_tab((p, ix), to, None, cx);
        self.focus_editor_now(window, cx);
    }
    fn focus_left_split(
        &mut self,
        _: &FocusLeftSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_split_beside(crate::tiling::Edge::Left, window, cx);
    }
    fn move_tab_left(
        &mut self,
        _: &MoveTabToLeftSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_tab_beside(crate::tiling::Edge::Left, window, cx);
    }
    fn focus_right_split(
        &mut self,
        _: &FocusRightSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_split_beside(crate::tiling::Edge::Right, window, cx);
    }
    fn move_tab_right(
        &mut self,
        _: &MoveTabToRightSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_tab_beside(crate::tiling::Edge::Right, window, cx);
    }
    fn focus_top_split(&mut self, _: &FocusTopSplit, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_split_beside(crate::tiling::Edge::Top, window, cx);
    }
    fn move_tab_top(&mut self, _: &MoveTabToTopSplit, window: &mut Window, cx: &mut Context<Self>) {
        self.move_tab_beside(crate::tiling::Edge::Top, window, cx);
    }
    fn focus_bottom_split(
        &mut self,
        _: &FocusBottomSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_split_beside(crate::tiling::Edge::Bottom, window, cx);
    }
    fn move_tab_bottom(
        &mut self,
        _: &MoveTabToBottomSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_tab_beside(crate::tiling::Edge::Bottom, window, cx);
    }

    /// Moves the active tab to another split; past the last split a new one opens.
    fn move_active_tab(&mut self, to: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.active_pane;
        let Some(ix) = self.panes[p].active else {
            return;
        };
        let to = match to {
            Some(to) => to,
            None => self.insert_pane(p, crate::tiling::Edge::Right, cx),
        };
        // The new split may lie before this one.
        let p = self.active_pane;
        if to == p {
            return;
        }
        self.move_tab((p, ix), to, None, cx);
        self.focus_editor_now(window, cx);
    }
    fn move_tab_next(
        &mut self,
        _: &MoveTabToNextSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.active_pane;
        let to = (p + 1 < self.panes.len()).then_some(p + 1);
        self.move_active_tab(to, window, cx);
    }
    fn move_tab_previous(
        &mut self,
        _: &MoveTabToPreviousSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.active_pane;
        if p == 0 {
            return;
        }
        self.move_active_tab(Some(p - 1), window, cx);
    }
    fn move_tab_first(
        &mut self,
        _: &MoveTabToFirstSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_active_tab(Some(0), window, cx);
    }
    fn move_tab_last(
        &mut self,
        _: &MoveTabToLastSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_active_tab(Some(self.panes.len() - 1), window, cx);
    }

    fn zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        settings::zoom_in(cx);
    }
    fn zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        settings::zoom_out(cx);
    }
    fn reset_zoom(&mut self, _: &ResetZoom, _: &mut Window, cx: &mut Context<Self>) {
        settings::reset_zoom(cx);
    }
    fn toggle_full_screen(
        &mut self,
        _: &ToggleFullScreen,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.toggle_fullscreen();
    }
    fn minimize_window(&mut self, _: &MinimizeWindow, window: &mut Window, _: &mut Context<Self>) {
        window.minimize_window();
    }
    fn edit_settings_file(&mut self, _: &EditSettingsFile, _: &mut Window, cx: &mut Context<Self>) {
        let path = settings::settings_file(cx);
        self.open_own_file(path, "{\n}\n", cx);
    }
    fn edit_keymap_file(&mut self, _: &EditKeymapFile, _: &mut Window, cx: &mut Context<Self>) {
        self.open_own_file(settings::keymap_file(), "{\n  \"keymap\": [\n  ]\n}\n", cx);
    }

    // ---- splitters --------------------------------------------------------------

    /// The pointer dragging the gap beside a panel: the island's edge follows
    /// it down to the panel's minimum, stays there while the pointer goes on,
    /// and collapses past the hold zone (batch 2; the hold, 2026-12-09).
    fn splitter_moved(
        &mut self,
        side: Side,
        pointer: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let m = *cx.global::<Metrics>();
        self.splitter_dragged = Some(side);
        if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
            return self.tui_splitter_moved(side, pointer, cx);
        }
        let viewport = window.viewport_size();
        let half = m.island_margin / 2.;
        let (size, min) = match side {
            Side::Left => (
                f32::from(pointer.x) - half - m.island_margin,
                m.panel_min_width,
            ),
            Side::Right => (
                f32::from(viewport.width) - m.island_margin - (f32::from(pointer.x) + half),
                m.panel_min_width,
            ),
            Side::Bottom => (
                f32::from(viewport.height) - m.status_bar_height - (f32::from(pointer.y) + half),
                m.panel_min_height,
            ),
        };
        // Outward the panel stops where the editor is at its least size; a
        // closed panel's bounds are last time's, so it opens as before.
        let panel = self.panel(side);
        let size = if panel.open && panel.shown >= 1. {
            let (p, e) = (panel.bounds.get().size, self.editor_area.get().size);
            let (laid, editor, editor_min) = match side {
                Side::Bottom => (
                    f32::from(p.height),
                    f32::from(e.height),
                    m.editor_min_height,
                ),
                _ => (f32::from(p.width), f32::from(e.width), m.editor_min_width),
            };
            let max = crate::tiling::panel_drag_max(laid, editor, editor_min, min);
            size.min(max)
        } else {
            size
        };
        self.panel_dragged_to(side, size, min, m.panel_collapse_size, m.zoom);
        cx.notify();
    }

    /// A panel's gap dragged so the panel would be `size` (zoomed pixels):
    /// it follows down to `min`, holds there through the hold zone and
    /// collapses once the pointer asks for less than `collapse`, with the
    /// drawer's slide (`tiling::panel_drag`). A collapse keeps `min` as the
    /// size it reopens at.
    fn panel_dragged_to(&mut self, side: Side, size: f32, min: f32, collapse: f32, zoom: f32) {
        let panel = self.panel_mut(side);
        match crate::tiling::panel_drag(size, min, collapse) {
            Some(size) => {
                panel.open = true;
                panel.size = size / zoom;
            }
            None => {
                if panel.open {
                    panel.open = false;
                    panel.size = min / zoom;
                }
            }
        }
    }

    /// The tui skin's grid: the content area's origin, columns and rows.
    fn tui_grid(&self, cell: crate::skin::Cell) -> (Point<Pixels>, usize, usize) {
        let area = self.tui_area.get();
        (
            area.origin,
            crate::skin::Cell::fit(area.size.width, cell.w),
            crate::skin::Cell::fit(area.size.height, cell.h),
        )
    }

    /// Where the islands sit on the tui skin's grid now.
    fn tui_layout(&self, cell: crate::skin::Cell, cx: &App) -> TuiGeometry {
        let m = cx.global::<Metrics>();
        let (_, cols, rows) = self.tui_grid(cell);
        let extent = |side: Side| {
            let panel = self.panel(side);
            panel.open.then(|| {
                let pitch = if side == Side::Bottom { cell.h } else { cell.w };
                ((panel.size * m.zoom / pitch).round() as usize).max(4)
            })
        };
        tui_geometry(
            cols,
            rows,
            [
                extent(Side::Left),
                extent(Side::Bottom),
                extent(Side::Right),
            ],
            Self::settings(cx).editor_show_status_bar(),
        )
    }

    /// A splitter dragged in the tui skin: the gap lands on the cell under
    /// the pointer, so a panel grows and shrinks by whole columns (rows).
    fn tui_splitter_moved(&mut self, side: Side, pointer: Point<Pixels>, cx: &mut Context<Self>) {
        let m = *cx.global::<Metrics>();
        let cell = crate::skin::Cell::current(cx);
        let (origin, cols, rows) = self.tui_grid(cell);
        let col = (f32::from(pointer.x - origin.x) / cell.w).floor().max(0.) as usize;
        let row = (f32::from(pointer.y - origin.y) / cell.h).floor().max(0.) as usize;
        let island_rows =
            rows.saturating_sub(usize::from(Self::settings(cx).editor_show_status_bar()));
        let (cells, pitch, min) = match side {
            Side::Left => (col.saturating_sub(1), cell.w, m.panel_min_width),
            Side::Right => (cols.saturating_sub(2 + col), cell.w, m.panel_min_width),
            Side::Bottom => (
                island_rows.saturating_sub(row + 1),
                cell.h,
                m.panel_min_height,
            ),
        };
        // The minimum and the collapse line in whole cells, so the panel
        // holds at a whole number of columns (rows) and the hold zone is
        // counted in cells.
        let whole = |px: f32| (px / pitch).ceil() * pitch;
        let size = cells as f32 * pitch;
        self.panel_dragged_to(side, size, whole(min), whole(m.panel_collapse_size), m.zoom);
        cx.notify();
    }

    // ---- the chooser ----------------------------------------------------------

    fn open_chooser(
        &mut self,
        side: Side,
        anchor: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chooser = Chooser {
            side,
            anchor,
            tui_scroll: Cell::default(),
            tui_visible: Cell::new(0),
            query: String::new(),
            selected: 0,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            tools: self.offered_tools(),
            titles: self.tool_titles(),
        };
        chooser.focus_handle.focus(window, cx);
        self.chooser = Some(chooser);
        cx.notify();
    }

    fn close_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chooser.take().is_some() {
            self.focus_editor_now(window, cx);
            cx.notify();
        }
    }

    /// The tools the `+` chooser and Goto's Tools list: every one, but for
    /// a tool that stands on a rung of the language ladder no language in
    /// the workspace has (M11, rule 4 of admission: no Tests, Coverage or
    /// build tool's tool before a file of a language with a test runner or
    /// a build tool is here).
    pub(in crate::workspace) fn offered_tools(&self) -> Vec<Tool> {
        let tools = Tool::ALL
            .iter()
            .copied()
            .filter(|t| self.present.offers(*t))
            // The Database tool waits for something of a database.
            .filter(|t| *t != Tool::Database || self.offers_databases())
            // The console's output is offered once something ran.
            .filter(|t| *t != Tool::QueryOutput || self.offers_query_output())
            .collect();
        by_title(tools, &self.tool_titles())
    }

    fn choose_tool(&mut self, side: Side, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        if tool == Tool::Terminal {
            // The last terminal, or a new shell (M5).
            self.terminal_jump_to_tool(&TerminalJumpToTool, window, cx);
            return;
        }
        // A tool dragged among the editor's tabs is shown there.
        if let Some((p, ix)) = self.hosted_tool(|t| t.tool == tool) {
            self.chooser = None;
            self.activate_tab(p, ix, window, cx);
            return;
        }
        // A tool already open stays in the panel (and the half) the user
        // put it in: there is one view of each.
        let side = self.side_showing(tool).unwrap_or(side);
        let panel = self.panel_mut(side);
        let ix = match panel.seek(|t| t.tool == tool) {
            Some(ix) => ix,
            None => {
                panel.tools.push(ToolTab::single(tool));
                panel.tools.len() - 1
            }
        };
        panel.active = ix;
        panel.open = true;
        self.chooser = None;
        self.focus_tool_tab(side, ix, window, cx);
        self.save_layout();
        cx.notify();
    }

    /// The panel with a tab of `tool`, if any.
    fn side_showing(&self, tool: Tool) -> Option<Side> {
        self.panels
            .iter()
            .position(|p| p.all_tools().any(|t| t.tool == tool))
            .map(|ix| Side::ALL[ix])
    }

    /// A tool's jump-to-tool action: its tab (made in the tool's own panel,
    /// `workbench::tool_side`, when there is none), shown and focused.
    fn jump_to_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_tool(workbench::tool_side(tool), tool, window, cx);
    }

    fn popup_up(&mut self, _: &PopupUp, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.chooser {
            c.selected = c.selected.saturating_sub(1);
            c.scroll.scroll_to_item(c.selected);
            cx.notify();
        }
    }
    fn popup_down(&mut self, _: &PopupDown, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.chooser {
            let n = c.matches().len();
            if n > 0 {
                c.selected = (c.selected + 1).min(n - 1);
                c.scroll.scroll_to_item(c.selected);
            }
            cx.notify();
        }
    }
    fn popup_confirm(&mut self, _: &PopupConfirm, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(c) = &self.chooser {
            let side = c.side;
            if let Some(tool) = c.matches().get(c.selected).copied() {
                self.choose_tool(side, tool, window, cx);
            }
        }
    }
    fn popup_cancel(&mut self, _: &PopupCancel, window: &mut Window, cx: &mut Context<Self>) {
        self.close_chooser(window, cx);
    }
    fn popup_backspace(&mut self, _: &PopupBackspace, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.chooser {
            c.query.pop();
            c.selected = 0;
            c.tui_scroll.take();
            cx.notify();
        }
    }
    fn popup_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = &mut self.chooser else { return };
        let ks = &event.keystroke;
        if ks.modifiers.control || ks.modifiers.alt || ks.modifiers.platform {
            return;
        }
        let typed = ks
            .key_char
            .clone()
            .or_else(|| (ks.key.chars().count() == 1).then(|| ks.key.clone()));
        if let Some(t) = typed {
            if t.chars().all(|ch| !ch.is_control()) {
                c.query.push_str(&t);
                c.selected = 0;
                c.tui_scroll.take();
                cx.notify();
            }
        }
    }

    // ---- rendering ------------------------------------------------------------

    fn island(&self, theme: &Theme, m: &Metrics) -> Div {
        div()
            .bg(theme.island_background)
            .rounded(px(m.island_radius))
            .overflow_hidden()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tab(
        &self,
        p: usize,
        ix: usize,
        slot: usize,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
        tui: Option<crate::skin::Cell>,
    ) -> Stateful<Div> {
        let pane = &self.panes[p];
        let tab = &pane.tabs[ix];
        let tab_id = tab.id();
        let is_tool = matches!(tab.view, TabView::Tool(_));
        let slots = pane.slots.clone();
        let selected = pane.active == Some(ix);
        // A stop inside the tab (a Changed Files card's button) keeps it focused.
        let focused = selected && tab.focus_handle(cx).contains_focused(window, cx);
        let title: SharedString = tab.title(cx).into();
        let dirty = tab.is_dirty(cx);
        let gone = tab.is_gone(cx);
        let preview = tab.preview;
        let icon_path = tab.icon(cx);
        let path_text: SharedString = tab
            .path(cx)
            .as_deref()
            .map(display_path)
            .unwrap_or_else(|| tab.title(cx))
            .into();
        let close_left = Self::settings(cx).tab_close_button_on_the_left();
        let entity = cx.entity();
        let ghost_title = title.clone();
        let (bg, border, text) = if focused {
            (
                theme.tab_bg_selected_focused,
                theme.tab_border_selected_focused,
                theme.tab_text_selected,
            )
        } else if selected {
            (
                theme.tab_bg_selected,
                theme.tab_border_selected,
                theme.tab_text_selected,
            )
        } else {
            (
                gpui::transparent_black(),
                gpui::transparent_black(),
                theme.tab_text,
            )
        };
        let close_hovered = theme.tab_close_icon_hovered;
        let activate = entity.clone();
        let close = entity.clone();
        let press = entity.clone();
        let middle = entity.clone();
        let right = entity.clone();
        div()
            .id(ElementId::NamedInteger(
                format!("tab-{p}").into(),
                ix as u64,
            ))
            .group("tab")
            .map(|d| match tui {
                // The fill is the label's own; the tab's last cell is the
                // frame's line between tabs (see the children below).
                Some(cell) => d
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .cursor_pointer(),
                None => d
                    .h(px(m.editor_tab_height))
                    .pl(px(m.editor_tab_pad_left))
                    .pr(px(m.editor_tab_pad_right))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .rounded(px(m.editor_tab_radius))
                    .border(crate::theme::device_line(window, m.editor_tab_border))
                    .border_color(border)
                    .bg(bg)
                    .text_color(text)
                    // The selected tab's label is semibold (`tool_tab::label`).
                    .cursor_pointer()
                    .when(!selected, |d| {
                        d.hover(|s| {
                            s.bg(theme.tab_bg_hovered)
                                .text_color(theme.tab_text_hovered)
                        })
                    }),
            })
            .relative()
            .child(drag::slot_canvas(&slots, slot))
            // Where the press was: the drag starts 6 px from it.
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                let at = event.position;
                press.update(cx, |this, _| this.tab_press = Some(at));
            })
            .on_drag(drag::TabDrag, move |_, offset, window, cx| {
                let ghost = cx.new(|_| TabGhost {
                    title: ghost_title.clone(),
                    icon: icon_path,
                    dirty,
                    tool: is_tool,
                    shown: false,
                    selected: true,
                    tinted: false,
                    shift: Point::default(),
                    frost: Default::default(),
                });
                let at = window.mouse_position();
                let width = slots.borrow().get(slot).map(|s| s.1.size.width);
                entity.update(cx, |this, cx| {
                    let what = drag::Dragged::Tab(tab_id);
                    this.drag_pressed(what, width, at, ghost.clone(), cx)
                });
                crate::drag_ghost::snapped(offset, ghost, cx)
            })
            .on_click(move |event, window, cx| {
                activate.update(cx, |this, cx| {
                    if event.click_count() >= 2 {
                        this.panes[p].tabs[ix].preview = false;
                    }
                    this.activate_tab(p, ix, window, cx);
                })
            })
            .on_mouse_down(MouseButton::Middle, move |_, window, cx| {
                middle.update(cx, |this, cx| this.close_tab_at(p, ix, window, cx));
            })
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                // The tab's menu, not the row's behind it.
                cx.stop_propagation();
                let position = event.position;
                right.update(cx, |this, cx| {
                    this.tab_context_menu(p, ix, position, window, cx)
                });
            })
            .tooltip(Tooltip::text(path_text))
            .map(|d| match tui {
                Some(cell) => {
                    let (glyph, glyph_color) = match &tab.view {
                        TabView::Editor(_) => crate::skin::file_glyph(&title, theme),
                        TabView::Settings(_) => ("≡", theme.text_secondary),
                        TabView::Diff(_) => ("±", theme.text_secondary),
                        TabView::Tool(_) => (TUI_TOOL_GLYPH, theme.text_secondary),
                    };
                    let cells = |n: usize| px(n as f32 * cell.w);
                    let gap = || div().w(cells(1)).flex_shrink_0();
                    // The close cell: `●` while dirty, inside the label, which
                    // the cross replaces on hover; a clean tab's cross takes
                    // the cell of line after it, so nothing is reserved.
                    let close_cell = div()
                        .id("tab-close")
                        .w(cells(1))
                        .h(px(cell.h))
                        .flex_shrink_0()
                        .relative()
                        .group("tab-close")
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            close.update(cx, |this, cx| this.close_tab_at(p, ix, window, cx));
                        })
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .invisible()
                                .group_hover("tab", |s| s.visible())
                                .when(!dirty, |d| {
                                    d.bg(theme.island_background)
                                        .text_color(theme.text_secondary)
                                })
                                .group_hover("tab-close", |s| {
                                    s.text_color(theme.tab_close_icon_hovered)
                                })
                                .child("×"),
                        );
                    let label = div()
                        .h(px(cell.h))
                        .flex()
                        .flex_shrink_0()
                        .map(|d| {
                            if focused {
                                d.bg(theme.tab_bg_selected_focused)
                                    .text_color(theme.tab_text_selected)
                            } else if selected {
                                d.bg(theme.tab_bg_selected)
                                    .text_color(theme.tab_text_selected)
                            } else {
                                d.bg(theme.island_background)
                                    .text_color(theme.text_secondary)
                                    .group_hover("tab", |s| s.text_color(theme.text_primary))
                            }
                        })
                        .when(selected, |d| d.font_weight(FontWeight::BOLD))
                        .child(gap())
                        .child(
                            div()
                                .w(cells(1))
                                .flex_shrink_0()
                                .when(!focused, |d| d.text_color(glyph_color))
                                .child(glyph),
                        )
                        .child(gap())
                        .child(
                            div()
                                .w(cells(title.chars().count()))
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .when(preview, |d| d.italic())
                                .when(gone, |d| d.line_through())
                                .child(title),
                        )
                        .child(gap());
                    if dirty {
                        d.child(
                            label
                                .child(
                                    close_cell.child(
                                        div().group_hover("tab", |s| s.invisible()).child("●"),
                                    ),
                                )
                                .child(gap()),
                        )
                        .child(gap())
                    } else {
                        d.child(label).child(close_cell)
                    }
                }
                None => d
                    .child(
                        div()
                            .size(px(m.icon_size))
                            .flex_shrink_0()
                            .mr(px(m.editor_tab_icon_gap))
                            .relative()
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .when(close_left, |d| d.group_hover("tab", |s| s.invisible()))
                                    .children(
                                        icon_path
                                            .map(|p| icon(p, m.icon_size, theme.icon_secondary)),
                                    ),
                            )
                            .when(close_left, |d| {
                                d.child(
                                    div()
                                        .id("tab-close-left")
                                        .group("tab-close-left")
                                        .absolute()
                                        .inset_0()
                                        .invisible()
                                        .group_hover("tab", |s| s.visible())
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_click({
                                            let close = close.clone();
                                            move |_, window, cx| {
                                                cx.stop_propagation();
                                                close.update(cx, |this, cx| {
                                                    this.close_tab_at(p, ix, window, cx)
                                                });
                                            }
                                        })
                                        .child(
                                            icon(
                                                "expui/general/closeSmall",
                                                m.icon_size,
                                                theme.tab_close_icon,
                                            )
                                            .group_hover("tab-close-left", move |s| {
                                                s.text_color(close_hovered)
                                            }),
                                        ),
                                )
                            }),
                    )
                    .child(
                        crate::tool_tab::label(title, selected)
                            .when(preview, |d| d.italic())
                            .when(gone, |d| d.line_through()),
                    )
                    // Fleet's dot beside the title, with the × on the left
                    // (`tabCloseButtonOnTheLeft`).
                    .when(dirty && close_left, |d| {
                        d.child(
                            div()
                                .w(px(m.editor_tab_dot_box))
                                .h(px(m.icon_size))
                                .ml(px(m.editor_tab_close_gap))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(div().size(px(m.editor_tab_dot)).rounded_full().bg(text)),
                        )
                    })
                    // On the right, VS Code's way (the owner's ask): a tab
                    // with unsaved changes has a solid dot in place of its
                    // ×, the × showing while the pointer is on the tab.
                    .when(!close_left, |d| {
                        d.child(
                            div()
                                .size(px(m.icon_size))
                                .flex_shrink_0()
                                .ml(px(m.editor_tab_close_gap))
                                .relative()
                                .when(dirty, |d| {
                                    d.child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .group_hover("tab", |s| s.invisible())
                                            .child(
                                                div().size(px(m.dirty_dot)).rounded_full().bg(text),
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .id("tab-close")
                                        .absolute()
                                        .inset_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(3. * m.zoom))
                                        .when(dirty, |d| {
                                            d.invisible().group_hover("tab", |s| s.visible())
                                        })
                                        .group("tab-close")
                                        .hover(|s| s.bg(theme.ghost_hovered))
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            close.update(cx, |this, cx| {
                                                this.close_tab_at(p, ix, window, cx)
                                            });
                                        })
                                        .child(
                                            icon(
                                                "expui/general/closeSmall",
                                                m.icon_size,
                                                theme.tab_close_icon,
                                            )
                                            .group_hover("tab-close", move |s| {
                                                s.text_color(close_hovered)
                                            }),
                                        ),
                                ),
                        )
                    }),
            })
    }

    fn render_tab_row(
        &self,
        p: usize,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let pane = &self.panes[p];
        // During a drag the dragged tab has left the row and the gap
        // lies where it would land.
        let tabs: Vec<gpui::AnyElement> = self
            .pane_row(p)
            .into_iter()
            .enumerate()
            .map(|(slot, shown)| match shown {
                crate::tiling::Slot::Tab { index, .. } => self
                    .render_tab(p, index, slot, theme, m, window, cx, None)
                    .into_any_element(),
                crate::tiling::Slot::Gap => {
                    self.render_gap(&pane.slots, slot, px(m.editor_tab_height))
                }
            })
            .collect();
        let overflow = pane.scroll.max_offset().x > px(0.);
        let offset = pane.scroll.offset().x;
        let arrow = |which: &'static str, path: &'static str, delta: f32| {
            let scroll = pane.scroll.clone();
            div()
                .id(which)
                .size(px(m.editor_tab_scroll_box))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_click(move |_, _, _| {
                    let o = scroll.offset();
                    let max = scroll.max_offset().x;
                    scroll.set_offset(point((o.x + px(delta)).clamp(-max, px(0.)), o.y));
                })
                .child(icon(path, m.icon_size, theme.text_tertiary))
        };
        let row_menu = cx.entity();
        div()
            .id(ElementId::NamedInteger("tab-row".into(), p as u64))
            .h(px(m.editor_tab_bar_height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .px(px(m.panel_pad_x))
            // Past the last tab: the row's own menu (a tab's stops here).
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                let position = event.position;
                row_menu.update(cx, |this, cx| {
                    this.tab_row_context_menu(p, position, window, cx)
                });
            })
            .when(overflow, |d| {
                d.child(arrow(
                    "tabs-left",
                    "expui/general/chevronLeft",
                    120. * m.zoom,
                ))
            })
            .child(
                div()
                    .id(ElementId::NamedInteger("tabs".into(), p as u64))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .track_scroll(&pane.scroll)
                    .flex()
                    .items_center()
                    .gap(px(m.editor_tab_gap))
                    .when(overflow, |d| d.pl(px(m.editor_tab_gap)))
                    .children(tabs),
            )
            .when(overflow && offset < px(0.), |d| d)
            .when(overflow, |d| {
                d.child(arrow(
                    "tabs-right",
                    "expui/general/chevronRight",
                    -120. * m.zoom,
                ))
            })
    }

    /// What a tab shows, in its split or (an editor tab dropped on a
    /// panel) in a panel, where it has no find bar.
    fn render_tab_view(
        &self,
        tab: &Tab,
        find: Option<&Entity<FindBar>>,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        match &tab.view {
            TabView::Editor(editor) => {
                // The tui skin's find bar is a command line under the
                // text (its rows end the body); Fleet's lies over the text, which
                // gains the bar's band above its first line (`Editor::top_inset`).
                let under = match find {
                    Some(find) if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui => {
                        let cell = crate::skin::Cell::current(cx);
                        cell.rows(find.read(cx).tui_rows())
                    }
                    _ => px(0.),
                };
                let bar = match find {
                    Some(find) => find.clone().into_any_element(),
                    None => div().into_any_element(),
                };
                let conflict = editor.read(cx).document.read(cx).conflict;
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child({
                        let text =
                            self.editor_with_preview(editor, bar, under, theme, m, window, cx);
                        // A CSV file's table in the text's place.
                        self.editor_or_table(editor, text, theme, m, cx)
                    })
                    .when(conflict, |d| {
                        d.child(self.render_banner(editor.clone(), theme, m))
                    })
            }
            TabView::Settings(settings) => {
                div().flex_1().min_h_0().relative().child(settings.clone())
            }
            TabView::Diff(diff) => div().flex_1().min_h_0().relative().child(diff.clone()),
            // A tool among the editor's tabs: its own view, as in a panel.
            TabView::Tool(tool) => div()
                .flex_1()
                .min_h_0()
                .relative()
                .when(tool.own_focus, |d| d.track_focus(&tool.focus))
                .child(self.tool_body(tool.tab, theme, m, window, cx)),
        }
    }

    fn render_pane(
        &self,
        p: usize,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let pane = &self.panes[p];
        let emptied = self.drag_emptied_pane() == Some(p);
        let body = match pane.active_tab() {
            // Its only tab dragged out of it, the split stays, blank, until
            // the release.
            Some(_) if emptied => div().flex_1().min_h_0(),
            Some(tab) => self.render_tab_view(tab, Some(&pane.find), theme, m, window, cx),
            None if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui => {
                self.render_tui_welcome(p, theme, cx)
            }
            // M10: Fleet's tiles over the recent files, laid over the whole
            // island (its column is placed from the island's top).
            None => div().flex_1().min_h_0(),
        };
        let show_tabs = Self::settings(cx).editor_show_tabs()
            && !Self::settings(cx).editor_distraction_free_mode();
        if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
            let cell = crate::skin::Cell::current(cx);
            let strip: Vec<gpui::AnyElement> = if show_tabs {
                vec![div()
                    .id(ElementId::NamedInteger("tui-tabs".into(), p as u64))
                    .flex()
                    // Past the last tab: the row's own menu, as Fleet's skin.
                    .on_mouse_down(MouseButton::Right, {
                        let row_menu = cx.entity();
                        move |event, window, cx| {
                            let position = event.position;
                            row_menu.update(cx, |this, cx| {
                                this.tab_row_context_menu(p, position, window, cx)
                            });
                        }
                    })
                    .overflow_x_scroll()
                    .track_scroll(&pane.scroll)
                    // Each tab ends in its cell of line, so tabs sit one cell apart.
                    // The dragged tab has left the strip; the gap is its cells.
                    .children(
                        self.pane_row(p)
                            .into_iter()
                            .enumerate()
                            .map(|(slot, shown)| match shown {
                                crate::tiling::Slot::Tab { index, .. } => self
                                    .render_tab(p, index, slot, theme, m, window, cx, Some(cell))
                                    .into_any_element(),
                                crate::tiling::Slot::Gap => {
                                    self.render_gap(&pane.slots, slot, px(cell.h))
                                }
                            }),
                    )
                    .into_any_element()]
            } else {
                Vec::new()
            };
            let focused = pane.focus_handle.contains_focused(window, cx);
            // The island's fill and place are the window grid's (`render_tui_area`).
            let empty = pane.active_tab().is_none();
            return div()
                .size_full()
                .track_focus(&pane.focus_handle)
                // The welcome's recent files take Up, Down and Enter.
                .when(empty, |d| Self::recent_keys(p, d, cx))
                .child(crate::skin::framed_edges(
                    cell,
                    &pane.tui_grid,
                    strip,
                    // The editor's badge and scroll bar sit on the frame.
                    // The find bar's rule joins the frame (`├──┤`).
                    match pane.active_tab().filter(|_| !emptied).map(|t| &t.view) {
                        Some(TabView::Editor(editor)) => {
                            let mut edges = crate::editor::EditorView::tui_edges(editor, cell, cx);
                            let find = pane.find.read(cx).tui_rows();
                            if find > 0 {
                                edges.rules_from_bottom.push(find);
                            }
                            edges
                        }
                        Some(TabView::Settings(settings)) => {
                            settings.read(cx).tui_edges(cell, theme, *m)
                        }
                        Some(TabView::Diff(diff)) => crate::skin::Edges {
                            right: Some(diff.read(cx).tui_bars().edge(
                                cell,
                                theme.scrollbar_thumb,
                                *m,
                            )),
                            ..Default::default()
                        },
                        Some(TabView::Tool(tool)) => {
                            self.tool_tui_edges(Some(tool.tab), cell, theme, m, cx)
                        }
                        None => crate::skin::Edges::default(),
                    },
                    body.size_full().into_any_element(),
                    theme,
                    *m,
                    focused,
                ))
                .into_any_element();
        }
        self.island(theme, m)
            .track_focus(&pane.focus_handle)
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .relative()
            .child(drag::bounds_canvas(&pane.bounds))
            .when(
                matches!(pane.active_tab().map(|t| &t.view), Some(TabView::Editor(_))),
                |d| d.child(self.zoom_canvas(pane.id, cx)),
            )
            .when(show_tabs, |d| {
                d.child(self.render_tab_row(p, theme, m, window, cx))
            })
            .child(body)
            // Fleet's emptied split has a cross where its row began (its
            // place an estimate: the empty half's cross).
            .when(emptied, |d| {
                let pad = (m.editor_tab_bar_height - m.editor_tab_height) / 2.;
                d.child(
                    div()
                        .absolute()
                        .top(px(pad))
                        .left(px(pad))
                        .size(px(m.editor_tab_height))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(
                            "expui/general/closeSmall",
                            m.icon_size,
                            theme.icon_secondary,
                        )),
                )
            })
            .when(pane.active_tab().is_none(), |d| {
                // The keys on the element that holds the pane's focus: a
                // key context under it is not on the dispatch path.
                Self::recent_keys(p, d, cx).child(self.render_empty_pane(p, theme, m, window, cx))
            })
            .into_any_element()
    }

    /// A panel's tab row: its tools, then the `+` that opens the chooser.
    /// The selected tab takes the `selectedFocused` colours while its panel
    /// has the focus, as the editor tabs do (batch 9: the terminal's tab is
    /// blue while the shell is focused, grey once the editor is). A
    /// terminal's tab carries the tool icon and a close cross.
    fn render_panel_tabs(
        &self,
        side: Side,
        h: usize,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let panel = &self.panel(side).halves[h];
        let entity = cx.entity();
        let panel_focused = panel.focus_handle.contains_focused(window, cx);
        // During a drag the dragged tab has left the row and the gap lies
        // where it would land, as in the editor's rows.
        let rows = self.half_row(side, h);
        let tabs = rows.into_iter().enumerate().map(|(slot, shown)| {
            let ix = match shown {
                crate::tiling::Slot::Tab { index, .. } => index,
                crate::tiling::Slot::Gap => {
                    return div()
                        .mr(px(m.panel_tab_margin_right))
                        .child(self.render_gap(&panel.slots, slot, px(m.panel_tab_height)))
                        .into_any_element();
                }
            };
            let tab = &panel.tools[ix];
            let slots = panel.slots.clone();
            let press = cx.entity();
            let drag_entity = cx.entity();
            let dragged = *tab;
            let selected = ix == panel.active;
            // `contains_focused` reads the last rendered frame; a terminal
            // focused as its panel opens is asked directly.
            let own_focus = tab.tool == Tool::Terminal
                && self
                    .terminal_view(tab.instance)
                    .is_some_and(|v| v.read(cx).focus_handle(cx).is_focused(window));
            let focused = selected && (panel_focused || own_focus);
            let entity = entity.clone();
            let menu_entity = cx.entity();
            let close_entity = cx.entity();
            let label = self.tool_tab_label(*tab, cx);
            let is_run = tab.tool == Tool::Run;
            // An editor tab dropped here keeps its icon and its close cross.
            let docked = (tab.tool == Tool::Docked).then(|| self.docked_tab(tab.instance));
            let docked_icon = docked
                .flatten()
                .map(|t| t.icon(cx).unwrap_or(Tool::Docked.icon()));
            let docked_dirty = docked.flatten().is_some_and(|t| t.is_dirty(cx));
            let is_terminal = tab.tool == Tool::Terminal || is_run || docked.is_some();
            let ghost_label = label.clone();
            // The icon, whether it failed, whether it runs (M8, batch 13).
            let run_icon = is_run.then(|| {
                self.run_view(tab.instance)
                    .map(|v| {
                        let v = v.read(cx);
                        (
                            crate::run_popup::kind_icon(v.kind()),
                            v.failed(cx),
                            v.running(cx),
                        )
                    })
                    .unwrap_or((Tool::Run.icon(), false, false))
            });
            let tooltip = if is_run {
                self.run_view(tab.instance).map(|v| {
                    let v = v.read(cx);
                    (label.clone(), v.kind().to_string())
                })
            } else if is_terminal {
                self.terminal_view(tab.instance).map(|v| {
                    let v = v.read(cx);
                    (
                        label.clone(),
                        format!("{} {}", v.profile().name, display_path(&self.root)),
                    )
                })
            } else {
                None
            };
            // The border is always laid out (transparent until focused), so
            // a text tab's measured padding is taken less its width.
            let border = f32::from(crate::theme::device_line(window, m.editor_tab_border));
            // A text tab keeps its box whether selected or not (Fleet's do).
            let (pad_left, pad_right) = if is_terminal {
                (m.panel_tab_icon_pad - border, 0.)
            } else {
                (m.panel_tab_pad_x - border, m.panel_tab_pad_x - border)
            };
            let (bg, border_color, text) = if focused {
                (
                    theme.tab_bg_selected_focused,
                    theme.tab_border_selected_focused,
                    theme.tab_text_selected,
                )
            } else if selected {
                // Fleet rings the selected tab of an unfocused panel in
                // `tab.border.selected` over its fill (M10 pass, `editor`).
                (
                    theme.tab_bg_selected,
                    theme.tab_border_selected,
                    theme.tab_text_selected,
                )
            } else {
                (
                    gpui::transparent_black(),
                    gpui::transparent_black(),
                    theme.tab_text,
                )
            };
            let close_hovered = theme.tab_close_icon_hovered;
            div()
                .id(ElementId::NamedInteger(
                    format!("panel-tab-{}-{}", side.index(), panel.id).into(),
                    ix as u64,
                ))
                .relative()
                .child(drag::slot_canvas(&slots, slot))
                .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                    let at = event.position;
                    press.update(cx, |this, _| this.tab_press = Some(at));
                })
                .on_drag(drag::TabDrag, move |_, offset, window, cx| {
                    let ghost = cx.new(|_| TabGhost {
                        title: ghost_label.clone(),
                        icon: None,
                        dirty: docked_dirty,
                        tool: true,
                        shown: false,
                        selected: true,
                        tinted: false,
                        shift: Point::default(),
                        frost: Default::default(),
                    });
                    let at = window.mouse_position();
                    let width = slots.borrow().get(slot).map(|s| s.1.size.width);
                    drag_entity.update(cx, |this, cx| {
                        let what = drag::Dragged::Tool(dragged);
                        this.drag_pressed(what, width, at, ghost.clone(), cx)
                    });
                    crate::drag_ghost::snapped(offset, ghost, cx)
                })
                .h(px(m.panel_tab_height))
                .pl(px(pad_left))
                .pr(px(pad_right))
                .when(is_terminal, |d| d.mr(px(m.panel_tab_close_margin)))
                .when(!is_terminal, |d| {
                    d.mr(px(m.panel_tab_margin_right))
                        .min_w(px(m.panel_tab_min_width))
                        .justify_center()
                })
                .flex_shrink_0()
                .flex()
                .items_center()
                .rounded(px(m.panel_tab_radius))
                .border(px(border))
                .border_color(border_color)
                .bg(bg)
                .text_color(text)
                .cursor_pointer()
                .when(!selected, |d| d.hover(|s| s.bg(theme.tab_bg_hovered)))
                .when_some(tooltip, |d, (title, detail)| {
                    // The terminal's on one line, as Fleet's (M10 editor forms).
                    if is_terminal {
                        d.tooltip(Tooltip::one_line(title, detail))
                    } else {
                        d.tooltip(Tooltip::with_detail(title, detail))
                    }
                })
                .on_click(move |_, window, cx| {
                    entity.update(cx, |this, cx| this.select_tool_tab(side, h, ix, window, cx))
                })
                .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                    let position = event.position;
                    menu_entity.update(cx, |this, cx| {
                        this.panel_mut(side).current = h;
                        this.panel_tab_menu(side, ix, position, cx)
                    });
                })
                .when(is_terminal, |d| {
                    let (path, failed, running) = run_icon.unwrap_or((
                        docked_icon.unwrap_or(Tool::Terminal.icon()),
                        false,
                        false,
                    ));
                    d.child(
                        div()
                            .size(px(m.icon_size))
                            .flex_shrink_0()
                            .relative()
                            .mr(px(m.panel_tab_icon_gap))
                            .child(icon(path, m.icon_size, theme.icon_secondary))
                            // M8 (batch 13): a green dot while it runs.
                            .when(running, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .right_0()
                                        .bottom_0()
                                        .size(px(m.run_tab_running_dot))
                                        .rounded_full()
                                        .bg(theme.icon_green),
                                )
                            })
                            .when(failed && !running, |d| {
                                // The red disc with its "!" in the island's colour.
                                let bar = m.run_tab_badge / 7.;
                                d.child(
                                    div()
                                        .absolute()
                                        .right_0()
                                        .bottom_0()
                                        .size(px(m.run_tab_badge))
                                        .rounded_full()
                                        .bg(theme.icon_red)
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(bar * 0.75))
                                        .child(
                                            div()
                                                .w(px(bar))
                                                .h(px(bar * 2.5))
                                                .bg(theme.island_background),
                                        )
                                        .child(div().size(px(bar)).bg(theme.island_background)),
                                )
                            }),
                    )
                })
                // M10: a Search tab titled by its query has a magnifier
                // before it (`search-tool-fleet-typed`).
                .when(
                    tab.tool == Tool::Search && label.as_ref() != Tool::Search.label(),
                    |d| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .mr(px(m.panel_tab_icon_gap))
                                .child(icon("expui/general/search", m.icon_size, text)),
                        )
                    },
                )
                // Semibold when selected, at the same width either way.
                .child(crate::tool_tab::label(label, selected))
                // A docked editor tab with unsaved edits keeps its dot, as
                // in the editor's row (`tab_body`).
                .when(docked_dirty, |d| {
                    d.child(
                        div()
                            .w(px(m.editor_tab_dot_box))
                            .h(px(m.icon_size))
                            .ml(px(m.editor_tab_close_gap))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().size(px(m.editor_tab_dot)).rounded_full().bg(text)),
                    )
                })
                .when(is_terminal, |d| {
                    d.child(
                        div()
                            .id("panel-tab-close")
                            .size(px(m.icon_size))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(3. * m.zoom))
                            .group("panel-tab-close")
                            // Fleet: no wash under the hovered cross, only the cross
                            // brighter, and "Close Tab Ctrl+F4" under it (M10 editor forms).
                            .map(|d| match crate::keymap::hint_for(cx, "close-tab") {
                                Some(chord) => {
                                    d.tooltip(Tooltip::with_shortcut("Close Tab", chord))
                                }
                                None => d.tooltip(Tooltip::text("Close Tab")),
                            })
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                close_entity.update(cx, |this, cx| {
                                    this.panel_mut(side).current = h;
                                    this.close_tool_tab(side, ix, window, cx)
                                });
                            })
                            .child(
                                icon(
                                    "expui/general/closeSmall",
                                    m.icon_size,
                                    theme.tab_close_icon,
                                )
                                .group_hover("panel-tab-close", move |s| {
                                    s.text_color(close_hovered)
                                }),
                            ),
                    )
                })
                .into_any_element()
        });
        let anchor = panel.plus_anchor.clone();
        let anchor_read = panel.plus_anchor.clone();
        let open = entity.clone();
        let tabs: Vec<gpui::AnyElement> = tabs.collect();
        // The tabs scroll when they do not fit, between the island's edge
        // and the `+`, which keeps its place (`tiling::RowScroll`; Fleet's
        // row, `docs/fleet-probe.md`, "A panel's tab row too narrow for
        // its tabs"). A cut end fades into the island's colour.
        let (row, at) = Self::tab_row_scroll(panel);
        let (cut_left, cut_right) = row.cut(at);
        let fade = |left: bool| {
            let (from, to) = if left { (1., 0.) } else { (0., 1.) };
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(m.panel_tab_fade))
                .map(|d| if left { d.left_0() } else { d.right_0() })
                .bg(gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(theme.island_background.opacity(from), 0.),
                    gpui::linear_color_stop(theme.island_background.opacity(to), 1.),
                ))
        };
        // Fleet's scroll bar of the row: a thin thumb along the island's
        // top edge for a while after the wheel moved the row.
        let bar_shown = panel.tab_scrolled.get().is_some_and(|at| {
            at.elapsed() < std::time::Duration::from_millis(crate::theme::metrics::PANEL_TAB_BAR_MS)
        });
        let bar_inset = m.panel_tab_bar_inset;
        let island_width = f32::from(panel.bounds.get().size.width);
        let thumb = row
            .thumb(at, island_width - bar_inset)
            .filter(|_| bar_shown);
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .relative()
            .pt(px(m.panel_header_pad_top))
            .pb(px(m.panel_header_pad_bottom))
            .pr(px(m.panel_tab_plus_right))
            .overflow_hidden()
            // A press on the row itself (between and under the tabs, down
            // to the tool's top edge) leaves the focus where it was, as
            // Fleet's does: the island's own focus took it before and held
            // no keys (the walk's dead click over a terminal's part row).
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(
                div()
                    .relative()
                    .min_w_0()
                    .flex()
                    .child(
                        div()
                            .id(ElementId::NamedInteger(
                                "panel-tabs".into(),
                                panel.id as u64,
                            ))
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(m.panel_tab_gap))
                            .pl(px(m.panel_pad_x))
                            .pr(px(m.panel_tab_plus_gap))
                            .overflow_hidden()
                            .track_scroll(&panel.tab_scroll)
                            .on_scroll(cx.listener(
                                move |this, event: &gpui::ScrollEvent, _, cx| {
                                    let line = crate::theme::metrics::PANEL_TAB_WHEEL_LINE;
                                    let line = line * cx.global::<Metrics>().zoom;
                                    this.tab_row_wheel(side, h, event, line, cx);
                                },
                            ))
                            .children(tabs),
                    )
                    .when(cut_left, |d| d.child(fade(true)))
                    .when(cut_right, |d| d.child(fade(false))),
            )
            .child(Self::tab_row_follow(
                cx.entity_id(),
                panel,
                self.half_active_slot(side, h),
                m.panel_pad_x,
                m.panel_pad_x,
                None,
            ))
            .when_some(thumb, |d, (start, len)| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(bar_inset + start))
                        .w(px(len))
                        .h(px(m.panel_tab_bar))
                        .bg(theme.scrollbar_thumb),
                )
            })
            .child(
                div()
                    .id(ElementId::NamedInteger(
                        "panel-plus".into(),
                        panel.id as u64,
                    ))
                    .size(px(m.panel_tab_height))
                    .flex_shrink_0()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(m.panel_tab_radius))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.ghost_hovered))
                    .on_click(move |_, window, cx| {
                        let bounds = anchor_read.get();
                        open.update(cx, |this, cx| {
                            this.panel_mut(side).current = h;
                            this.open_chooser(side, bounds, window, cx)
                        });
                    })
                    .child(
                        canvas(move |bounds, _, _| anchor.set(bounds), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .child(icon("expui/general/add", m.icon_size, theme.icon_secondary)),
            )
    }

    /// Fleet's empty panel: icon, title, hint and the "Open Tool" button (batch 2).
    fn render_empty_panel(
        &self,
        side: Side,
        h: usize,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let panel = &self.panel(side).halves[h];
        let in_halves = self.panel(side).halves.len() == 2;
        let close_half = cx.entity();
        let button_focused = panel.button_focus.is_focused(window);
        let entity = cx.entity();
        let anchor = panel.button_anchor.clone();
        let anchor_read = panel.button_anchor.clone();
        let ring = theme.focus_outline;
        let border_focused = theme.border_focused;
        let outline_width = m.focus_outline;
        div()
            .size_full()
            .flex()
            .items_center()
            .relative()
            // An empty half has a cross at its top-left that closes the
            // half (Fleet's; its place is an estimate: the row's padding in).
            .when(in_halves, |d| {
                d.child(
                    div()
                        .id(ElementId::NamedInteger(
                            "close-half".into(),
                            panel.id as u64,
                        ))
                        .absolute()
                        .top(px(m.panel_header_pad_top))
                        .left(px(m.panel_pad_x))
                        .size(px(m.panel_tab_height))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(m.panel_tab_radius))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.ghost_hovered))
                        .on_click(move |_, window, cx| {
                            close_half.update(cx, |this, cx| this.close_half(side, h, window, cx));
                        })
                        .child(icon(
                            "expui/general/closeSmall",
                            m.icon_size,
                            theme.icon_secondary,
                        )),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    // The content box is inset 15 % of the island's width on each side.
                    .mx(gpui::relative(EMPTY_PANEL_INSET))
                    .child(icon(side.icon(), m.empty_panel_icon, theme.icon_primary))
                    .child(
                        div()
                            .mt(px(m.empty_panel_gap_icon))
                            .text_size(px(m.empty_panel_title_size))
                            .line_height(px(m.empty_panel_title_line))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(side.title()),
                    )
                    .child(
                        div()
                            .mt(px(m.empty_panel_gap_title))
                            .line_height(px(m.empty_panel_text_line))
                            .text_color(theme.text_secondary)
                            .child("Open new tool or drag-n-drop tool from other panels"),
                    )
                    .child(
                        div()
                            .id(ElementId::NamedInteger("open-tool".into(), panel.id as u64))
                            .track_focus(&panel.button_focus)
                            .mt(px(m.empty_panel_gap_text))
                            .h(px(m.button_height))
                            .px(px(m.button_pad_x))
                            .relative()
                            .flex()
                            .items_center()
                            .gap(px(m.button_icon_gap))
                            .rounded(px(m.button_radius))
                            .border_1()
                            .border_color(theme.button_secondary_border)
                            .bg(theme.button_secondary_bg)
                            .text_color(theme.button_secondary_text)
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.button_secondary_bg_hovered))
                            .active(|s| s.bg(theme.button_secondary_bg_pressed))
                            .when(button_focused, |d| {
                                d.border_color(border_focused)
                                    .child(crate::dialog::focus_ring(
                                        px(1.),
                                        outline_width,
                                        m.button_radius,
                                        ring,
                                    ))
                            })
                            .on_click(move |_, window, cx| {
                                let bounds = anchor_read.get();
                                entity.update(cx, |this, cx| {
                                    this.panel_mut(side).current = h;
                                    this.open_chooser(side, bounds, window, cx)
                                });
                            })
                            .child(
                                canvas(move |bounds, _, _| anchor.set(bounds), |_, _, _, _| {})
                                    .absolute()
                                    .size_full(),
                            )
                            .child("Open Tool")
                            .child(
                                div()
                                    .w(px(m.button_chevron_box))
                                    .h(px(m.icon_size))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .overflow_hidden()
                                    .child(icon(
                                        "expui/general/chevronDown",
                                        m.icon_size,
                                        theme.icon_primary,
                                    )),
                            ),
                    ),
            )
    }

    /// A tool's view, wherever its tab is: in a panel, or among the
    /// editor's tabs.
    fn tool_body(
        &self,
        tab: ToolTab,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        match tab.tool {
            Tool::Files => self.file_tree.clone().into_any_element(),
            Tool::Search => self.search_tool.clone().into_any_element(),
            Tool::Git => self.git_tool.clone().into_any_element(),
            Tool::History => self.history_tool.clone().into_any_element(),
            // M10: the history lane.
            Tool::Snapshots => self.history.snapshots.clone().into_any_element(),
            Tool::Gallery => self.history.gallery.clone().into_any_element(),
            Tool::Problems => self.problems.tool.clone().into_any_element(), // M12
            Tool::Todo => self.todo.tool.clone().into_any_element(),         // M12
            Tool::Bookmarks => self.bookmarks.clone().into_any_element(),
            Tool::Database => self.databases.tool.clone().into_any_element(),
            Tool::Structure => self.structure.clone().into_any_element(),
            Tool::QueryOutput => self.console.output.clone().into_any_element(),
            Tool::Notifications => self.notifications_view().into_any_element(),
            Tool::Terminal => match self.terminal_view(tab.instance) {
                Some(view) => view.clone().into_any_element(),
                None => div().size_full().into_any_element(),
            },
            // The frame meter redraws the workspace even at a breakpoint.
            // Reuse unchanged tools until their observers or input dirty them.
            Tool::Run => match self.run_view(tab.instance) {
                Some(view) => gpui::AnyView::from(view.clone())
                    .cached(gpui::StyleRefinement::default().size_full())
                    .into_any_element(),
                None => div().size_full().into_any_element(),
            },
            // M8: the debugger tools.
            Tool::Debug => gpui::AnyView::from(self.debug_views.debug.clone())
                .cached(gpui::StyleRefinement::default().size_full())
                .into_any_element(),
            Tool::Breakpoints => self.debug_views.breakpoints.clone().into_any_element(),
            Tool::DebuggerConsole => self.debug_views.console.clone().into_any_element(),
            // An editor tab dropped on a panel: what it showed in its split.
            Tool::Docked => match self.docked_tab(tab.instance) {
                Some(tab) => self
                    .render_tab_view(tab, None, theme, m, window, cx)
                    .size_full()
                    .into_any_element(),
                None => div().size_full().into_any_element(),
            },
            // M9's tools (`rust_tools.rs`); the rest show their name.
            other => self.rust_tools.element(other).unwrap_or_else(|| {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.text_secondary)
                    .child(other.label())
                    .into_any_element()
            }),
        }
    }

    /// One island of a panel, the whole panel or a half: its tab row and
    /// the active tool, or the empty state. `share` is its part of the
    /// panel in the Fleet skin; the tui skin places it on the window grid.
    #[allow(clippy::too_many_arguments)]
    fn render_half(
        &self,
        side: Side,
        h: usize,
        share: f32,
        full: Option<f32>,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let panel = &self.panel(side).halves[h];
        let tui = crate::skin::Skin::current(cx) == crate::skin::Skin::Tui;
        let content: gpui::AnyElement = if panel.tools.is_empty() {
            if tui {
                self.render_tui_empty_panel(side, h, theme, m, window, cx)
            } else {
                self.render_empty_panel(side, h, theme, m, window, cx)
                    .into_any_element()
            }
        } else {
            let tab = panel
                .tools
                .get(panel.active)
                .copied()
                .unwrap_or(ToolTab::single(Tool::Files));
            let body = self.tool_body(tab, theme, m, window, cx);
            if tui {
                self.render_tui_panel(side, h, body, theme, m, window, cx)
            } else {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(self.render_panel_tabs(side, h, theme, m, window, cx))
                    .child(div().flex_1().min_h_0().child(body))
                    .into_any_element()
            }
        };
        if tui {
            // Placed and filled on the window grid by `render_tui_area`.
            // A press on the frame (its edges, the tab row's line) leaves
            // the focus where it was, as the Fleet skin's tab row does; the
            // tools inside take it themselves.
            return div()
                .size_full()
                .track_focus(&panel.focus_handle)
                .child(
                    div()
                        .size_full()
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .child(content),
                )
                .into_any_element();
        }
        // A drawer on its way: the island is as big as the drawer has out,
        // its corners round on every side, while what it holds keeps the
        // panel's whole size against the island's inner edge (the one at
        // the gap), the rest cut off at the island's outer edge.
        let content: gpui::AnyElement = match full {
            Some(size) => div()
                .absolute()
                .flex()
                .flex_col()
                .map(|d| match side {
                    Side::Bottom => d.top_0().left_0().right_0().h(px(size)),
                    Side::Left => d.top_0().bottom_0().right_0().w(px(size)),
                    Side::Right => d.top_0().bottom_0().left_0().w(px(size)),
                })
                .child(content)
                .into_any_element(),
            None => content,
        };
        let mut island = self
            .island(theme, m)
            .track_focus(&panel.focus_handle)
            .relative()
            .min_w_0()
            .min_h_0()
            .flex_basis(px(0.))
            .child(drag::bounds_canvas(&panel.bounds))
            .child(content);
        island.style().flex_grow = Some(share);
        island.into_any_element()
    }

    /// A panel in the Fleet skin: its island, or its two halves with the
    /// 8 px gap between them, which drags.
    fn render_panel(
        &self,
        side: Side,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let panel = self.panel(side);
        let size = panel.size * m.zoom;
        // While the drawer slides the islands are as big as it has out and
        // their contents keep the panel's whole size (`render_half`).
        let sliding = panel.shown < 1.;
        let full = sliding.then_some(size);
        let shown: Vec<usize> = (0..panel.halves.len()).collect();
        let mut children: Vec<gpui::AnyElement> = Vec::new();
        for (n, h) in shown.iter().copied().enumerate() {
            let share = match (shown.len(), n) {
                (2, 0) => panel.ratio,
                (2, _) => 1. - panel.ratio,
                _ => 1.,
            };
            if n == 1 {
                children.push(
                    div()
                        .id(ElementId::NamedInteger(
                            "half-splitter".into(),
                            side.index() as u64,
                        ))
                        .flex_shrink_0()
                        .relative()
                        .map(|d| match side {
                            Side::Bottom => d.w(px(m.island_margin)).h_full().cursor_col_resize(),
                            _ => d.h(px(m.island_margin)).w_full().cursor_row_resize(),
                        })
                        .child(
                            crate::resize_line::resize_line(
                                ElementId::NamedInteger("half-line".into(), side.index() as u64),
                                side == Side::Bottom,
                                theme,
                                m,
                            )
                            .lit(self.gap_lit(&crate::tiling::Gap::Half(side))),
                        )
                        .on_drag(drag::HalfDrag { side }, |_, _, _, cx| cx.new(|_| EmptyView))
                        .into_any_element(),
                );
            }
            children.push(self.render_half(side, h, share, full, theme, m, window, cx));
        }
        // The drawer on its way shows as much of the panel as it has out,
        // its inner edge (the one at the gap) moving with the gap.
        let extent = if sliding {
            (size * panel.shown).round()
        } else {
            size
        };
        // The window too small for everything: the panel gives way down to
        // its minimum once the editor is at its own (`render_fleet_area`).
        let min = match side {
            Side::Bottom => m.panel_min_height,
            _ => m.panel_min_width,
        }
        .min(extent);
        let mut column = div()
            .flex_shrink(1.)
            .flex_basis(px(extent))
            .relative()
            .flex()
            .map(|d| match side {
                Side::Bottom => d.min_h(px(min)).w_full(),
                _ => d.min_w(px(min)).h_full().flex_col(),
            })
            .child(drag::bounds_canvas(&panel.bounds))
            .children(children);
        column.style().flex_grow = Some(0.);
        column
    }

    /// Each panel's drawer follows its `open` (whatever set it), once a
    /// frame. No slide in the tui skin (its panels are whole cells), with
    /// `animationEnabled` off, in a window's first frame, nor while
    /// anything but a panel's gap is dragged (a tab holding the layout, a
    /// split resized) or in the frame after. While a drawer slides the window is drawn again.
    fn follow_drawers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A panel's own gap dragged past its minimum, or its edge of the
        // window dragged in, slides shut or open like any other close.
        if !cx.has_active_drag() {
            self.splitter_dragged = None;
        }
        let dragging =
            self.drag.is_some() || (cx.has_active_drag() && self.splitter_dragged.is_none());
        let animate = !dragging
            && !self.drawers_hold
            && crate::skin::Skin::current(cx) != crate::skin::Skin::Tui
            && cx.global::<AppSettings>().settings.animation_enabled();
        self.drawers_hold = dragging;
        let now = std::time::Instant::now();
        let mut sliding = false;
        for panel in &mut self.panels {
            panel.shown = panel.drawer.follow(panel.open, animate, now);
            sliding |= panel.drawer.sliding();
        }
        if sliding {
            window.request_animation_frame();
        }
    }

    /// A panel in the tui skin: a frame round the island's whole cells, the
    /// tool tabs set into its top edge as labels (the frame's line shows
    /// between them), and the tool inside, one cell in from every side and
    /// sized in whole cells. The grid is read back while painting, so a
    /// resize settles one frame later.
    #[allow(clippy::too_many_arguments)]
    fn render_tui_panel(
        &self,
        side: Side,
        h: usize,
        body: gpui::AnyElement,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        use crate::skin::Cell as Grid;
        let panel = &self.panel(side).halves[h];
        let cell = Grid::current(cx);
        let cols = panel.tui_grid.get().0;
        let panel_focused = panel.focus_handle.contains_focused(window, cx);
        // A tab is ` name ` set into the top edge, as the editor's tabs are:
        // the selected one filled (reverse video while the panel has the
        // focus), the others plain text on the line, one cell of line after
        // each. A closable tab's `×` takes that cell on hover.
        let label = |text: String, active: bool, focused: bool| {
            let chars = text.chars().count();
            div()
                .h(px(cell.h))
                .w(px(chars as f32 * cell.w))
                .flex_shrink_0()
                .whitespace_nowrap()
                .cursor_pointer()
                .map(|d| {
                    if focused {
                        d.bg(theme.tab_bg_selected_focused)
                            .text_color(theme.tab_text_selected)
                    } else if active {
                        d.bg(theme.tab_bg_selected)
                            .text_color(theme.tab_text_selected)
                    } else {
                        d.bg(theme.island_background)
                            .text_color(theme.text_secondary)
                            .hover(|s| s.text_color(theme.text_primary))
                    }
                })
                .when(active, |d| d.font_weight(FontWeight::BOLD))
                .child(text)
        };
        // Every tab is in the strip; when they do not fit they scroll by
        // whole cells in the room before the ` + `, which keeps its place
        // (the frame's top edge less two cells at either end and the
        // three of the `+`), as Fleet's row does (`workspace/tab_strip.rs`).
        let room = cols.saturating_sub(4).saturating_sub(3);
        let mut tabs: Vec<gpui::AnyElement> = Vec::new();
        for (slot, row) in self.half_row(side, h).into_iter().enumerate() {
            let ix = match row {
                crate::tiling::Slot::Tab { index, .. } => index,
                // The dragged tab's cells, where it would land.
                crate::tiling::Slot::Gap => {
                    tabs.push(self.render_gap(&panel.slots, slot, px(cell.h)));
                    continue;
                }
            };
            let tab = &panel.tools[ix];
            let slots = panel.slots.clone();
            let press = cx.entity();
            let drag_entity = cx.entity();
            let dragged = *tab;
            let active = ix == panel.active;
            let focused = active && panel_focused;
            let closable = matches!(tab.tool, Tool::Terminal | Tool::Run | Tool::Docked);
            // A docked editor tab with unsaved edits shows `●` in its close
            // cell until hovered, as in the editor's strip.
            let dirty = tab.tool == Tool::Docked
                && self
                    .docked_tab(tab.instance)
                    .is_some_and(|t| t.is_dirty(cx));
            // A run's tab: ` ▶ name ` while it runs, ` ■ name ` once done
            // (in the danger colour when it failed).
            let run = (tab.tool == Tool::Run)
                .then(|| self.run_view(tab.instance))
                .flatten()
                .map(|v| {
                    let v = v.read(cx);
                    if v.running(cx) {
                        ("▶", theme.text_positive)
                    } else if v.failed(cx) {
                        ("■", theme.text_dangerous)
                    } else {
                        ("■", theme.text_tertiary)
                    }
                });
            let name = self.tool_tab_label(*tab, cx).to_string();
            let select = cx.entity();
            let menu = cx.entity();
            let close = cx.entity();
            let group: SharedString =
                format!("tui-panel-tab-{}-{}-{ix}", side.index(), panel.id).into();
            let ghost_name: SharedString = name.clone().into();
            tabs.push(
                div()
                    .id(ElementId::NamedInteger(
                        format!("tui-panel-tab-{}-{}", side.index(), panel.id).into(),
                        ix as u64,
                    ))
                    .group(group.clone())
                    .flex()
                    .flex_shrink_0()
                    .relative()
                    .child(drag::slot_canvas(&slots, slot))
                    .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                        let at = event.position;
                        press.update(cx, |this, _| this.tab_press = Some(at));
                    })
                    .on_drag(drag::TabDrag, move |_, offset, window, cx| {
                        let ghost = cx.new(|_| TabGhost {
                            title: ghost_name.clone(),
                            icon: None,
                            dirty: false,
                            tool: true,
                            shown: false,
                            selected: true,
                            tinted: false,
                            shift: Point::default(),
                            frost: Default::default(),
                        });
                        let at = window.mouse_position();
                        let width = slots.borrow().get(slot).map(|s| s.1.size.width);
                        drag_entity.update(cx, |this, cx| {
                            let what = drag::Dragged::Tool(dragged);
                            this.drag_pressed(what, width, at, ghost.clone(), cx)
                        });
                        crate::drag_ghost::snapped(offset, ghost, cx)
                    })
                    .on_click(move |_, window, cx| {
                        select.update(cx, |this, cx| this.select_tool_tab(side, h, ix, window, cx))
                    })
                    .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                        let position = event.position;
                        menu.update(cx, |this, cx| {
                            this.panel_mut(side).current = h;
                            this.panel_tab_menu(side, ix, position, cx)
                        });
                    })
                    .map(|d| match run {
                        Some((glyph, color)) => d
                            .child(label(" ".into(), active, focused))
                            .child(
                                label(glyph.into(), active, focused)
                                    .when(!focused, |d| d.text_color(color)),
                            )
                            .child(label(format!(" {name} "), active, focused)),
                        None => d.child(label(format!(" {name} "), active, focused)),
                    })
                    .child(
                        div()
                            .id("tui-panel-tab-close")
                            .w(px(cell.w))
                            .h(px(cell.h))
                            .flex_shrink_0()
                            .relative()
                            .when(dirty, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .size_full()
                                        .text_color(theme.text_secondary)
                                        .group_hover(group.clone(), |s| s.invisible())
                                        .child("●"),
                                )
                            })
                            .when(closable, |d| {
                                d.child(
                                    div()
                                        .size_full()
                                        .invisible()
                                        .group_hover(group, |s| s.visible())
                                        .bg(theme.island_background)
                                        .text_color(theme.text_secondary)
                                        .hover(|s| s.text_color(theme.tab_close_icon_hovered))
                                        .child("×"),
                                )
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    close.update(cx, |this, cx| {
                                        this.panel_mut(side).current = h;
                                        this.close_tool_tab(side, ix, window, cx)
                                    });
                                })
                            }),
                    )
                    .into_any_element(),
            );
        }
        // A cut end shows `‹` or `›` in its outer cell, where Fleet fades.
        let (scrolled, at) = Self::tab_row_scroll(panel);
        let (cut_left, cut_right) = scrolled.cut(at);
        let mark = |glyph: &'static str, left: bool| {
            div()
                .absolute()
                .top_0()
                .map(|d| if left { d.left_0() } else { d.right_0() })
                .w(px(cell.w))
                .h(px(cell.h))
                .bg(theme.island_background)
                .text_color(theme.text_tertiary)
                .child(glyph)
        };
        let mut strip: Vec<gpui::AnyElement> = vec![div()
            .relative()
            .flex()
            .flex_shrink_0()
            .child(
                div()
                    .id(ElementId::NamedInteger(
                        "tui-panel-tabs".into(),
                        panel.id as u64,
                    ))
                    .flex()
                    .max_w(cell.cols(room))
                    .overflow_hidden()
                    .track_scroll(&panel.tab_scroll)
                    // A line of the wheel is a cell.
                    .on_scroll(cx.listener(move |this, event: &gpui::ScrollEvent, _, cx| {
                        this.tab_row_wheel(side, h, event, cell.w, cx);
                    }))
                    .children(tabs),
            )
            .when(cut_left, |d| d.child(mark("‹", true)))
            .when(cut_right, |d| d.child(mark("›", false)))
            .child(Self::tab_row_follow(
                cx.entity_id(),
                panel,
                self.half_active_slot(side, h),
                cell.w,
                0.,
                Some(cell.w),
            ))
            .into_any_element()];
        let anchor = panel.plus_anchor.clone();
        let anchor_read = panel.plus_anchor.clone();
        let open = cx.entity();
        strip.push(
            div()
                .id(ElementId::NamedInteger(
                    "tui-panel-plus".into(),
                    panel.id as u64,
                ))
                .relative()
                .on_click(move |_, window, cx| {
                    let bounds = anchor_read.get();
                    open.update(cx, |this, cx| {
                        this.panel_mut(side).current = h;
                        this.open_chooser(side, bounds, window, cx)
                    });
                })
                .child(
                    canvas(move |bounds, _, _| anchor.set(bounds), |_, _, _, _| {})
                        .absolute()
                        .size_full(),
                )
                .child(label(" + ".into(), false, false))
                .into_any_element(),
        );
        let tab = panel.tools.get(panel.active).copied();
        let edges = self.tool_tui_edges(tab, cell, theme, m, cx);
        crate::skin::framed_edges(
            cell,
            &panel.tui_grid,
            strip,
            edges,
            body,
            theme,
            *m,
            panel_focused,
        )
    }

    /// What a tool sets on its island's frame in the tui skin: its lists'
    /// scroll bar, a terminal's find rule.
    fn tool_tui_edges(
        &self,
        tab: Option<ToolTab>,
        cell: crate::skin::Cell,
        theme: &Theme,
        m: &Metrics,
        cx: &App,
    ) -> crate::skin::Edges {
        // A tool's lists set their scroll bars on the frame's right edge,
        // beside their rows, the thumb in whole rows.
        let bars = match tab.map(|t| t.tool) {
            Some(Tool::Files) => Some(self.file_tree.read(cx).tui_bars()),
            Some(Tool::Search) => Some(self.search_tool.read(cx).tui_bars()),
            Some(Tool::Git) => Some(self.git_tool.read(cx).tui_bars()),
            Some(Tool::History) => Some(self.history_tool.read(cx).tui_bars()),
            Some(Tool::Snapshots) => Some(self.history.snapshots.read(cx).shell().tui_bars()),
            Some(Tool::Gallery) => Some(self.history.gallery.read(cx).shell().tui_bars()),
            Some(Tool::Problems) => Some(self.problems.tool.read(cx).shell().tui_bars()),
            Some(Tool::Todo) => Some(self.todo.tool.read(cx).shell().tui_bars()), // M12
            Some(Tool::Bookmarks) => Some(self.bookmarks.read(cx).shell().tui_bars()),
            Some(Tool::Database) => Some(self.databases.tool.read(cx).shell().tui_bars()),
            Some(Tool::Structure) => Some(self.structure.read(cx).shell().tui_bars()),
            Some(Tool::QueryOutput) => Some(self.console.output.read(cx).shell().tui_bars()),
            Some(Tool::Run) => tab
                .and_then(|t| self.run_view(t.instance))
                .map(|v| v.read(cx).tui_bars()),
            // M8: the debugger tools' lists.
            Some(Tool::Debug) => Some(self.debug_views.debug.read(cx).tui_bars()),
            Some(Tool::Breakpoints) => Some(self.debug_views.breakpoints.read(cx).tui_bars()),
            Some(Tool::DebuggerConsole) => Some(self.debug_views.console.read(cx).tui_bars()),
            // M9's tools.
            Some(Tool::Docked) => {
                // An editor's badge and scroll bar sit on the frame.
                return match tab
                    .and_then(|t| self.docked_tab(t.instance))
                    .and_then(Tab::editor)
                {
                    Some(editor) => crate::editor::EditorView::tui_edges(editor, cell, cx),
                    None => crate::skin::Edges::default(),
                };
            }
            Some(other) => self.rust_tools.tui_bars(other, cx),
            None => None,
        };
        // A terminal's find bar is a command line under the grid; its rule
        // joins the frame (`├──┤`), as the editor's does.
        let find_rows = match tab {
            Some(ToolTab {
                tool: Tool::Terminal,
                instance,
            }) => self
                .terminal_view(instance)
                .map_or(0, |v| v.read(cx).find_tui_rows(cx)),
            _ => 0,
        };
        crate::skin::Edges {
            right: bars.map(|b| b.edge(cell, theme.scrollbar_thumb, *m)),
            rules_from_bottom: (find_rows > 0).then_some(find_rows).into_iter().collect(),
            ..Default::default()
        }
    }

    /// The 8 px gap beside a panel: the splitter (batch 2).
    fn render_splitter(&self, side: Side, theme: &Theme, m: &Metrics) -> impl IntoElement {
        // The gap comes and goes with the panel's drawer.
        let gap = px((m.island_margin * self.panel(side).shown).round());
        div()
            .id(ElementId::NamedInteger(
                "splitter".into(),
                side.index() as u64,
            ))
            .flex_shrink_0()
            .relative()
            .map(|d| match side {
                Side::Bottom => d.h(gap).w_full().cursor_row_resize(),
                _ => d.w(gap).h_full().cursor_col_resize(),
            })
            .child(
                crate::resize_line::resize_line(
                    ElementId::NamedInteger("splitter-line".into(), side.index() as u64),
                    side != Side::Bottom,
                    theme,
                    m,
                )
                .lit(self.gap_lit(&crate::tiling::Gap::Panel(side)))
                .held(self.splitter_dragged == Some(side)),
            )
            .on_drag(SplitterDrag { side }, |_, _, _, cx| cx.new(|_| EmptyView))
    }

    /// A closed panel's edge of the window: dragged from there the panel
    /// opens, as its gap dragged back does. The strip is the window's margin
    /// on the left and right; under the islands, where there is none, it is
    /// the first `PANEL_EDGE_GRIP` of the status bar (`below`), clear of the
    /// editor's bottom scroll bar, or the islands' last with no status bar
    /// (estimate: Fleet's strip is unmeasured).
    fn render_edge_grip(
        &self,
        side: Side,
        below: bool,
        theme: &Theme,
        m: &Metrics,
    ) -> impl IntoElement {
        div()
            .id(ElementId::NamedInteger(
                "panel-edge".into(),
                side.index() as u64,
            ))
            .absolute()
            // A press on the strip is the strip's alone: over the islands
            // the editor under it would start a selection that the drag
            // then stretches.
            .occlude()
            .map(|d| match side {
                Side::Left => d.left_0().top_0().bottom_0().w(px(m.island_margin)),
                Side::Right => d.right_0().top_0().bottom_0().w(px(m.island_margin_right)),
                Side::Bottom => d
                    .left_0()
                    .right_0()
                    .bottom(px(if below { -m.panel_edge_grip } else { 0. }))
                    .h(px(m.panel_edge_grip)),
            })
            .map(|d| match side {
                Side::Bottom => d.cursor_row_resize(),
                _ => d.cursor_col_resize(),
            })
            .child(
                crate::resize_line::resize_line(
                    ElementId::NamedInteger("panel-edge-line".into(), side.index() as u64),
                    side != Side::Bottom,
                    theme,
                    m,
                )
                .held(self.splitter_dragged == Some(side)),
            )
            .on_drag(SplitterDrag { side }, |_, _, _, cx| cx.new(|_| EmptyView))
    }

    fn render_chooser(
        &self,
        theme: &Theme,
        m: &Metrics,
        viewport: gpui::Size<Pixels>,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let chooser = self.chooser.as_ref()?;
        let side = chooser.side;
        let matches = chooser.matches();
        let entity = cx.entity();
        let rows = matches.iter().enumerate().map(|(ix, tool)| {
            let tool = *tool;
            let selected = ix == chooser.selected;
            let entity = entity.clone();
            div()
                .id(ElementId::NamedInteger("chooser-row".into(), ix as u64))
                .h(px(m.popup_row_height))
                .pl(px(m.popup_row_pad_x))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(m.popup_row_icon_gap))
                .rounded(px(m.popup_row_radius))
                .cursor_pointer()
                .text_color(theme.popup_text)
                .when(selected, |d| {
                    d.bg(theme.list_bg_focused)
                        .text_color(theme.list_text_focused)
                })
                .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                .on_click(move |_, window, cx| {
                    entity.update(cx, |this, cx| this.choose_tool(side, tool, window, cx));
                })
                .child(icon(chooser.icon(tool), m.icon_size, theme.icon_primary))
                .child(chooser.label(tool))
        });
        let close = entity.clone();
        let query: SharedString = chooser.query.clone().into();
        // Under the `+` when the list fits there, else above it, as Fleet
        // opens the bottom panel's (M10 pass, `terminal-linux`): the frame,
        // its pads, the field, the rule and the rows, up to the popup's cap.
        let height = (2.
            + 4. * m.popup_pad
            + m.popup_field_height
            + 1.
            + matches.len() as f32 * m.popup_row_height)
            .min(m.popup_max_height);
        let window_box = crate::menu_placement::inside(viewport, px(m.island_margin));
        let mut trigger = chooser.anchor;
        trigger.origin.x += px(m.popup_offset_x);
        let laid = crate::menu_placement::dropdown(
            trigger,
            gpui::size(px(m.popup_width), px(height)),
            window_box,
            px(m.popup_offset_y),
        );
        Some(deferred(
            div()
                .id("tool-chooser")
                .key_context("Popup")
                .track_focus(&chooser.focus_handle)
                .on_action(cx.listener(Self::popup_up))
                .on_action(cx.listener(Self::popup_down))
                .on_action(cx.listener(Self::popup_confirm))
                .on_action(cx.listener(Self::popup_cancel))
                .on_action(cx.listener(Self::popup_backspace))
                .on_key_down(cx.listener(Self::popup_key))
                .on_mouse_down_out(move |_, window, cx| {
                    close.update(cx, |this, cx| this.close_chooser(window, cx));
                })
                .absolute()
                .left(laid.left())
                .top(laid.top())
                .w(laid.size.width)
                .h(laid.size.height)
                .flex()
                .flex_col()
                .p(px(m.popup_pad))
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
                .child(
                    div()
                        .h(px(m.popup_field_height))
                        .flex_shrink_0()
                        .pl(px(m.popup_row_pad_x))
                        .flex()
                        .items_center()
                        .gap(px(m.popup_row_icon_gap))
                        .child(icon(
                            "expui/general/search",
                            m.icon_size,
                            theme.icon_secondary,
                        ))
                        .map(|d| {
                            if query.is_empty() {
                                d.child(div().text_color(theme.text_tertiary).child("Search"))
                            } else {
                                d.child(div().text_color(theme.popup_text).child(query.clone()))
                            }
                        })
                        .child(div().w(px(1.)).h(px(m.icon_size)).bg(theme.editor_caret)),
                )
                .child(
                    div()
                        .my(px(m.popup_pad))
                        .h(px(1.))
                        .flex_shrink_0()
                        .bg(theme.popup_separator),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(
                            div()
                                .id("chooser-list")
                                .w_full()
                                // The box's height less the field, then scrolling.
                                .h_full()
                                .overflow_y_scroll()
                                .track_scroll(&chooser.scroll)
                                .flex()
                                .flex_col()
                                .children(rows),
                        )
                        .child(scrollbar(
                            "chooser-scrollbar",
                            &chooser.scroll,
                            m.popup_scrollbar_thumb,
                            theme,
                            m,
                        )),
                ),
        ))
    }

    // ---- the tui skin's window --------------------------------------------------

    /// The content area in the tui skin: one grid of cells from its top-left
    /// corner, the islands placed on it one empty cell apart (each filling
    /// its whole cells), the gaps beside the panels as splitters, and the
    /// status bar on the last row. The grid is read back while painting, so
    /// a resize settles a frame later.
    fn render_tui_area(
        &mut self,
        theme: &Theme,
        m: &Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let cell = crate::skin::Cell::current(cx);
        let g = self.tui_layout(cell, cx);
        let measure = {
            let area = self.tui_area.clone();
            canvas(
                move |bounds, window, _| {
                    if area.get() != bounds {
                        area.set(bounds);
                        crate::skin::redraw(window);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        let place = |r: CellRect| {
            div()
                .absolute()
                .left(cell.cols(r.x))
                .top(cell.rows(r.y))
                .w(cell.cols(r.w))
                .h(cell.rows(r.h))
        };
        // An island fills its whole cells; its content gets half a cell of
        // slack so `framed` still counts whole cells after pixel snapping.
        let island = |r: CellRect, content: gpui::AnyElement| {
            place(r).bg(theme.island_background).child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px((r.w as f32 + 0.5) * cell.w))
                    .h(px((r.h as f32 + 0.5) * cell.h))
                    .child(content),
            )
        };
        let mut children: Vec<gpui::AnyElement> = vec![measure.into_any_element()];
        let origin = self.tui_area.get().origin;
        for (side, rect) in [
            (Side::Left, g.left),
            (Side::Bottom, g.bottom),
            (Side::Right, g.right),
        ] {
            let Some(r) = rect else { continue };
            // The panel's island, or its two halves a cell apart.
            let panel = self.panel(side);
            panel.bounds.set(r.bounds(origin, cell));
            let shown: Vec<usize> = (0..panel.halves.len()).collect();
            let rects = match shown.len() {
                2 => crate::tiling::half_rects(side, r.rect(), panel.ratio, 1., true).to_vec(),
                _ => vec![r.rect()],
            };
            for (h, hr) in shown.iter().copied().zip(rects.iter().copied()) {
                let hr = CellRect::of(hr);
                self.panel(side).halves[h]
                    .bounds
                    .set(hr.bounds(origin, cell));
                let half = self.render_half(side, h, 1., None, theme, m, window, cx);
                children.push(island(hr, half).into_any_element());
            }
            if let [a, b] = rects[..] {
                let gap = match side {
                    Side::Bottom => crate::tiling::Rect::new(a.right(), a.y, 1., a.h),
                    _ => crate::tiling::Rect::new(a.x, a.bottom(), a.w, 1.),
                };
                let _ = b;
                let lit = self.gap_lit(&crate::tiling::Gap::Half(side)).is_some();
                children.push(self.render_tui_splitter(
                    ("tui-half-splitter", side.index() as u64),
                    side == Side::Bottom,
                    CellRect::of(gap),
                    cell,
                    theme,
                    m,
                    lit,
                    move |d| {
                        d.on_drag(drag::HalfDrag { side }, |_, _, _, cx| cx.new(|_| EmptyView))
                    },
                ));
            }
        }
        // The splits as the tree lays them in the centre, a cell apart.
        let tree = self.splits.clone();
        self.editor_area.set(g.centre.bounds(origin, cell));
        for (id, r) in tree.layout(g.centre.rect(), 1., true) {
            let Some(p) = self.pane_index(id) else {
                continue;
            };
            let r = CellRect::of(r);
            self.panes[p].bounds.set(r.bounds(origin, cell));
            let pane = self.render_pane(p, theme, m, window, cx).into_any_element();
            children.push(island(r, pane).into_any_element());
        }
        for gap in tree.splitters(g.centre.rect(), 1., true) {
            let key = gap.path.iter().fold(1u64, |k, t| k * 2 + u64::from(*t));
            let path = gap.path.clone();
            let lit = self
                .gap_lit(&crate::tiling::Gap::Split(path.clone()))
                .is_some();
            children.push(self.render_tui_splitter(
                ("tui-split-gap", key),
                gap.axis == crate::tiling::Axis::Row,
                CellRect::of(gap.rect),
                cell,
                theme,
                m,
                lit,
                move |d| {
                    d.on_drag(drag::SplitDrag { path }, |_, _, _, cx| {
                        cx.new(|_| EmptyView)
                    })
                },
            ));
        }
        for (side, r) in g.splitters.iter().copied() {
            let lit = self.gap_lit(&crate::tiling::Gap::Panel(side)).is_some()
                || self.splitter_dragged == Some(side);
            children.push(self.render_tui_splitter(
                ("tui-splitter", side.index() as u64),
                side != Side::Bottom,
                r,
                cell,
                theme,
                m,
                lit,
                move |d| d.on_drag(SplitterDrag { side }, |_, _, _, cx| cx.new(|_| EmptyView)),
            ));
        }
        // The cells where two gaps cross (`workspace/junctions.rs`).
        let islands = crate::tiling::Islands {
            panels: [Side::Left, Side::Bottom, Side::Right].map(|side| {
                let r = match side {
                    Side::Left => g.left,
                    Side::Bottom => g.bottom,
                    Side::Right => g.right,
                }?;
                let halves = (self.panel(side).halves.len() == 2).then_some(self.panel(side).ratio);
                Some((r.rect(), halves))
            }),
            editor: g.centre.rect(),
        };
        children.extend(self.render_tui_junctions(
            islands,
            |d, r| {
                let r = CellRect::of(r);
                d.left(cell.cols(r.x))
                    .top(cell.rows(r.y))
                    .w(cell.cols(r.w))
                    .h(cell.rows(r.h))
            },
            cx,
        ));
        if let Some(r) = g.status {
            let bar = self.render_status_bar(theme, m, Some((cell, r.w)), cx);
            children.push(place(r).child(bar).into_any_element());
        }
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .font_family(theme.mono_font.clone())
            .text_size(px(cell.font_size))
            .line_height(px(cell.h))
            .children(children)
            .into_any_element()
    }

    /// The gap beside a panel in the tui skin, a column (a row under the
    /// editor) one cell wide: hovered, a double stroke through its centre
    /// in `border_focused`, from the islands' first row to their last; `lit`
    /// shows it so while a junction moving it is hovered or dragged.
    #[allow(clippy::too_many_arguments)]
    fn render_tui_splitter(
        &self,
        key: (&'static str, u64),
        vertical: bool,
        r: CellRect,
        cell: crate::skin::Cell,
        theme: &Theme,
        m: &Metrics,
        lit: bool,
        drag: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
    ) -> gpui::AnyElement {
        let group: SharedString = format!("{}-{}", key.0, key.1).into();
        let color = theme.border_focused;
        let m = *m;
        div()
            .id(ElementId::NamedInteger(key.0.into(), key.1))
            .group(group.clone())
            .absolute()
            .left(cell.cols(r.x))
            .top(cell.rows(r.y))
            .w(cell.cols(r.w))
            .h(cell.rows(r.h))
            .map(|d| {
                if vertical {
                    d.cursor_col_resize()
                } else {
                    d.cursor_row_resize()
                }
            })
            .map(drag)
            .child(
                div()
                    .size_full()
                    // Lit by a junction over it, else shown while hovered.
                    .when(!lit, |d| d.invisible().group_hover(group, |s| s.visible()))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                let t = 2. * crate::skin::stroke(window, &m);
                                let o = bounds.origin;
                                let (x, y, w, h) = if vertical {
                                    let x = crate::skin::snap(window, f32::from(o.x) + cell.w / 2.);
                                    let y = crate::skin::snap(window, f32::from(o.y) + cell.h / 2.);
                                    let h = crate::skin::snap(
                                        window,
                                        (r.h.saturating_sub(1)) as f32 * cell.h,
                                    );
                                    (x - t / 2., y, t, h)
                                } else {
                                    let x = crate::skin::snap(window, f32::from(o.x) + cell.w / 2.);
                                    let y = crate::skin::snap(window, f32::from(o.y) + cell.h / 2.);
                                    let w = crate::skin::snap(
                                        window,
                                        (r.w.saturating_sub(1)) as f32 * cell.w,
                                    );
                                    (x, y - t / 2., w, t)
                                };
                                window.paint_quad(gpui::fill(
                                    Bounds::new(point(px(x), px(y)), gpui::size(px(w), px(h))),
                                    color,
                                ));
                            },
                        )
                        .size_full(),
                    ),
            )
            .into_any_element()
    }

    /// The empty editor area in the tui skin: `WEEP` as a five-row banner of
    /// block cells, and under it the chords to start from, one per row
    /// (`⌘P  Go to file`), then the recent files, the block centred on whole
    /// cells.
    fn render_tui_welcome(&self, p: usize, theme: &Theme, cx: &Context<Self>) -> Div {
        // The recent files' width in cells when the chords are narrower
        // (WEEP's own: the tui skin has no Fleet size).
        const TUI_RECENT_COLS: usize = 64;
        // Each letter is 5 x 5 blocks; a block is two cells wide, so it is
        // near square on the 1:2.5 cell.
        const LETTERS: [[&str; 5]; 4] = [
            ["#...#", "#...#", "#.#.#", "#.#.#", ".#.#."],
            ["#####", "#....", "####.", "#....", "#####"],
            ["#####", "#....", "####.", "#....", "#####"],
            ["####.", "#...#", "####.", "#....", "#...."],
        ];
        const HINTS: [(&str, &str); 7] = [
            ("goto/file", "Go to file"),
            ("goto/everything", "Go to everything"),
            ("goto/action", "Actions"),
            ("new-file", "New file"),
            ("find-in-path", "Find in files"),
            ("show-recent-workspaces", "Recent workspaces"),
            ("open-settings", "Settings"),
        ];
        let cell = crate::skin::Cell::current(cx);
        let (cols, rows) = self.panes[p].tui_grid.get();
        let (cols, rows) = (cols.saturating_sub(2), rows.saturating_sub(2));
        let hints: Vec<(String, &str)> = HINTS
            .iter()
            .filter_map(|(id, label)| crate::keymap::hint_for(cx, id).map(|c| (c, *label)))
            .collect();
        let chord_w = hints
            .iter()
            .map(|(c, _)| crate::skin::Cell::text_cols(c))
            .max()
            .unwrap_or(0);
        let label_w = hints
            .iter()
            .map(|(_, l)| crate::skin::Cell::text_cols(l))
            .max()
            .unwrap_or(0);
        let hints_w = chord_w + 2 + label_w;
        let banner_w = 4 * 10 + 3 * 2;
        // The recent files under the chords (a blank row and a heading
        // first), as the Fleet skin's pane lists them; the banner gives way
        // to them when both do not fit.
        let recent = self
            .empty_pane_rows()
            .len()
            .min(crate::theme::metrics::RECENT_MAX_ROWS);
        let recent_block = if recent > 0 { 2 + recent } else { 0 };
        let banner = cols >= banner_w + 2 && rows >= 5 + 2 + hints.len() + recent_block;
        let recent = recent.min(rows.saturating_sub(if banner { 7 } else { 0 } + hints.len() + 2));
        let recent_block = if recent > 0 { 2 + recent } else { 0 };
        let height = if banner { 7 } else { 0 } + hints.len() + recent_block;
        let top = rows.saturating_sub(height) / 2;
        let mut d = div().size_full().relative();
        if banner {
            let color = theme.text_tertiary;
            let left = (cols - banner_w) / 2;
            d = d.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let o = bounds.origin;
                        for (k, letter) in LETTERS.iter().enumerate() {
                            for (row, line) in letter.iter().enumerate() {
                                for (col, ch) in line.chars().enumerate() {
                                    if ch != '#' {
                                        continue;
                                    }
                                    let c = k * 12 + col * 2;
                                    let x0 = crate::skin::snap(
                                        window,
                                        f32::from(o.x) + c as f32 * cell.w,
                                    );
                                    let x1 = crate::skin::snap(
                                        window,
                                        f32::from(o.x) + (c + 2) as f32 * cell.w,
                                    );
                                    let y0 = crate::skin::snap(
                                        window,
                                        f32::from(o.y) + row as f32 * cell.h,
                                    );
                                    let y1 = crate::skin::snap(
                                        window,
                                        f32::from(o.y) + (row + 1) as f32 * cell.h,
                                    );
                                    window.paint_quad(gpui::fill(
                                        Bounds::new(
                                            point(px(x0), px(y0)),
                                            gpui::size(px(x1 - x0), px(y1 - y0)),
                                        ),
                                        color,
                                    ));
                                }
                            }
                        }
                    },
                )
                .absolute()
                .left(cell.cols(left))
                .top(cell.rows(top))
                .w(cell.cols(banner_w))
                .h(cell.rows(5)),
            );
        }
        let left = cols.saturating_sub(hints_w) / 2;
        let first = top + if banner { 7 } else { 0 };
        if recent > 0 {
            // As wide as the chords, or `TUI_RECENT_COLS` when that is wider.
            let width = cols.saturating_sub(4).min(hints_w.max(TUI_RECENT_COLS));
            let place = (
                cols.saturating_sub(width) / 2,
                first + hints.len(),
                width,
                recent,
            );
            d = d.children(self.render_tui_recent(p, place, theme, cx));
        }
        d.children(hints.into_iter().enumerate().map(|(i, (chord, label))| {
            let pad = chord_w - crate::skin::Cell::text_cols(&chord);
            div()
                .absolute()
                .left(cell.cols(left + pad))
                .top(cell.rows(first + i))
                .h(px(cell.h))
                .flex()
                .whitespace_nowrap()
                .child(div().text_color(theme.text_tertiary).child(chord))
                .child(div().w(cell.cols(2)).flex_shrink_0())
                .child(div().text_color(theme.text_secondary).child(label))
        }))
    }

    /// An empty panel in the tui skin: its frame with the panel's name set
    /// in, the hint as rows and `[ Open Tool ▾ ]`, which opens the chooser.
    fn render_tui_empty_panel(
        &self,
        side: Side,
        h: usize,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let panel = &self.panel(side).halves[h];
        let in_halves = self.panel(side).halves.len() == 2;
        let cell = crate::skin::Cell::current(cx);
        let (cols, rows) = panel.tui_grid.get();
        let inner = cols.saturating_sub(4);
        let focused = panel.focus_handle.contains_focused(window, cx);
        // The hint wrapped on words into the body's columns, a cell in.
        let mut lines: Vec<String> = Vec::new();
        for word in "Open new tool or drag-n-drop tool from other panels".split(' ') {
            match lines.last_mut() {
                Some(line) if line.chars().count() + 1 + word.chars().count() <= inner => {
                    line.push(' ');
                    line.push_str(word);
                }
                _ => lines.push(word.to_string()),
            }
        }
        let height = lines.len() + 2;
        let top = rows.saturating_sub(2).saturating_sub(height) / 2;
        let entity = cx.entity();
        let anchor = panel.button_anchor.clone();
        let anchor_read = panel.button_anchor.clone();
        let button = crate::skin::button(
            ElementId::NamedInteger("open-tool".into(), panel.id as u64),
            "Open Tool ▾",
            false,
            theme,
            cell,
        )
        .track_focus(&panel.button_focus)
        .relative()
        .focus(|s| {
            s.bg(theme.list_bg_focused)
                .text_color(theme.list_text_focused)
        })
        .on_click(move |_, window, cx| {
            let bounds = anchor_read.get();
            entity.update(cx, |this, cx| {
                this.panel_mut(side).current = h;
                this.open_chooser(side, bounds, window, cx)
            });
        })
        .child(
            canvas(move |bounds, _, _| anchor.set(bounds), |_, _, _, _| {})
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
        );
        // An empty half's `×`, set into the frame before the title, closes
        // the half.
        let mut strip = Vec::new();
        if in_halves {
            let close = cx.entity();
            strip.push(
                div()
                    .id(ElementId::NamedInteger(
                        "close-half".into(),
                        panel.id as u64,
                    ))
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .bg(theme.island_background)
                    .text_color(theme.text_secondary)
                    .hover(|s| s.text_color(theme.tab_close_icon_hovered))
                    .on_click(move |_, window, cx| {
                        close.update(cx, |this, cx| this.close_half(side, h, window, cx));
                    })
                    .child(" × ")
                    .into_any_element(),
            );
        }
        strip.push(crate::skin::title(side.title(), theme.text_secondary));
        let body = div()
            .size_full()
            .pl(cell.cols(1))
            .pt(cell.rows(top))
            .flex()
            .flex_col()
            .children(lines.into_iter().map(|line| {
                div()
                    .h(px(cell.h))
                    .whitespace_nowrap()
                    .text_color(theme.text_secondary)
                    .child(line)
            }))
            .child(div().h(px(cell.h)))
            .child(div().flex().child(button));
        crate::skin::framed(
            cell,
            &panel.tui_grid,
            strip,
            body.into_any_element(),
            theme,
            *m,
            focused,
        )
    }

    /// The tool chooser in the tui skin: a box on the grid under the `+`
    /// (or the empty panel's button), or over it when the rows under it
    /// do not hold the list and those over it hold more, as the Fleet
    /// skin's (`menu_placement::dropdown_cells`): the query as an input
    /// row, a rule, then the tools, the selected one filled. With more
    /// tools than rows the list scrolls by rows (the wheel, the selection
    /// followed), its scroll bar on the frame's right edge.
    fn render_tui_chooser(
        &self,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let chooser = self.chooser.as_ref()?;
        let cell = crate::skin::Cell::current(cx);
        let side = chooser.side;
        let matches = chooser.matches();
        let entity = cx.entity();
        // On the grid: the corner on the cell under the anchor's first one,
        // a column kept free at the window's right edge as before.
        let (o, grid_cols, grid_rows) = self.tui_grid(cell);
        let on_grid = |v: Pixels, pitch: f32| (f32::from(v) / pitch).round().max(0.) as usize;
        let anchor = chooser.anchor;
        let (col, top_row, rows) = crate::menu_placement::dropdown_cells(
            (
                on_grid(anchor.left() - o.x, cell.w),
                on_grid(anchor.top() - o.y, cell.h),
                on_grid(anchor.bottom() - o.y, cell.h),
            ),
            (TUI_CHOOSER_COLS, matches.len().max(1) + 4),
            (grid_cols.saturating_sub(1), grid_rows),
        );
        // The frame's two rows, the query and the rule; the list has the rest.
        let visible = rows.saturating_sub(4);
        let total = matches.len();
        let mut scroll = chooser.tui_scroll.get();
        scroll.follow(chooser.selected, total, visible);
        chooser.tui_scroll.set(scroll);
        chooser.tui_visible.set(visible);
        let first = scroll.top;
        let row = |d: Div| d.h(px(cell.h)).flex().flex_shrink_0().whitespace_nowrap();
        let mut body: Vec<gpui::AnyElement> = Vec::new();
        let query: SharedString = chooser.query.clone().into();
        body.push(
            row(div())
                .child(
                    div()
                        .w(cell.cols(2))
                        .text_color(theme.input_focus_border)
                        .child("›"),
                )
                .map(|d| {
                    if query.is_empty() {
                        d.child(div().text_color(theme.input_hint).child("Search"))
                    } else {
                        d.child(div().text_color(theme.popup_text).child(query.clone()))
                    }
                })
                .into_any_element(),
        );
        body.push(div().h(px(cell.h)).into_any_element()); // the rule's row
        if matches.is_empty() {
            body.push(
                row(div())
                    .pl(cell.cols(1))
                    .text_color(theme.text_tertiary)
                    .child("Nothing found")
                    .into_any_element(),
            );
        }
        let listed = matches.iter().copied().enumerate();
        for (ix, tool) in listed.skip(first).take(visible) {
            let selected = ix == chooser.selected;
            let entity = entity.clone();
            body.push(
                row(div())
                    .id(ElementId::NamedInteger("chooser-row".into(), ix as u64))
                    .w_full()
                    .pl(cell.cols(1))
                    .cursor_pointer()
                    .text_color(theme.popup_text)
                    .when(selected, |d| {
                        d.bg(theme.list_bg_focused)
                            .text_color(theme.list_text_focused)
                    })
                    .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| this.choose_tool(side, tool, window, cx));
                    })
                    .child(chooser.label(tool))
                    .into_any_element(),
            );
        }
        let close = entity.clone();
        Some(
            deferred(
                div()
                    .id("tool-chooser")
                    .key_context("Popup")
                    .track_focus(&chooser.focus_handle)
                    .on_action(cx.listener(Self::popup_up))
                    .on_action(cx.listener(Self::popup_down))
                    .on_action(cx.listener(Self::popup_confirm))
                    .on_action(cx.listener(Self::popup_cancel))
                    .on_action(cx.listener(Self::popup_backspace))
                    .on_key_down(cx.listener(Self::popup_key))
                    .on_mouse_down_out(move |_, window, cx| {
                        close.update(cx, |this, cx| this.close_chooser(window, cx));
                    })
                    .on_scroll(cx.listener(move |this, event: &gpui::ScrollEvent, _, cx| {
                        let Some(c) = &this.chooser else { return };
                        let mut scroll = c.tui_scroll.get();
                        let total = c.matches().len();
                        if scroll.wheel(event, cell, total, c.tui_visible.get()) {
                            c.tui_scroll.set(scroll);
                            cx.notify();
                        }
                        cx.stop_propagation();
                    }))
                    .occlude()
                    .absolute()
                    .left(o.x + cell.cols(col))
                    .top(o.y + cell.rows(top_row))
                    .child(
                        crate::skin::boxed(
                            cell,
                            TUI_CHOOSER_COLS,
                            rows,
                            Vec::new(),
                            vec![2],
                            div().flex().flex_col().children(body).into_any_element(),
                            theme.popup_bg,
                            theme.popup_border,
                            theme,
                            *m,
                        )
                        // The list's scroll bar on the frame, beside its rows.
                        .when(total > visible && visible > 0, |d| {
                            let (thumb, m) = (theme.scrollbar_thumb, *m);
                            d.child(
                                canvas(
                                    |_, _, _| (),
                                    move |bounds, _, window, _| {
                                        crate::skin::paint_scrollbar(
                                            window,
                                            bounds,
                                            cell,
                                            first as f32,
                                            visible as f32,
                                            total as f32,
                                            None,
                                            thumb,
                                            &m,
                                        );
                                    },
                                )
                                .absolute()
                                .left(cell.cols(TUI_CHOOSER_COLS - 1))
                                .top(cell.rows(3))
                                .w(px(cell.w))
                                .h(cell.rows(visible)),
                            )
                        }),
                    ),
            )
            .into_any_element(),
        )
    }

    fn render_status_bar(
        &self,
        theme: &Theme,
        m: &Metrics,
        tui: Option<(crate::skin::Cell, usize)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut crumbs: Vec<SharedString> = Vec::new();
        let mut right: Vec<SharedString> = Vec::new();
        if let Some(editor) = self.active_editor().cloned() {
            let nav_bar = Self::settings(cx).editor_show_nav_bar();
            let carets = editor.update(cx, |e, cx| e.caret_count(cx));
            let (path, title, crlf, caret, language, chain) = editor.update(cx, |e, cx| {
                (
                    e.path(cx),
                    e.title(cx),
                    e.uses_crlf(cx),
                    e.cursor_position(cx),
                    e.language(cx),
                    if nav_bar { e.nav_chain(cx) } else { Vec::new() },
                )
            });
            if let Some(path) = &path {
                crumbs.extend(path_crumbs(path, &self.root).into_iter().map(Into::into));
            } else {
                crumbs.push(title.into());
            }
            // `editor.showNavBar`: the symbols around the caret follow the path
            // (thirteenth pass: "src / main.rs / Record").
            crumbs.extend(chain.into_iter().map(SharedString::from));
            // Fleet's order: line ending, caret, encoding, language (Windows probe).
            right.push(if crlf { "CRLF".into() } else { "LF".into() });
            // M10: several carets show their count instead (the forms probe's
            // `snippets-js-linked-tabstops.png`: "2 carets").
            right.push(if carets > 1 {
                format!("{carets} carets").into()
            } else {
                format!("{}:{}", caret.row + 1, caret.column + 1).into()
            });
            // Only UTF-8 text opens (`document_for`), so the encoding is fixed.
            right.push("UTF-8".into());
            right.push(
                language
                    .map(|l| l.display_name())
                    .unwrap_or("Plain text")
                    .into(),
            );
        }
        // Vim mode (`workspace/vim.rs`): the command line in place of the
        // bar's content, a message in place of the crumbs, the pending keys
        // before the caret's place, the pill and tag at the right end.
        let vim = self.vim_bar(cx);
        let vim_error = vim
            .as_ref()
            .and_then(|v| v.message.as_ref())
            .is_some_and(|m| m.1);
        if let Some(vim) = &vim {
            if let Some((text, _)) = vim.message.clone().filter(|m| !m.0.is_empty()) {
                crumbs = vec![text.into()];
            }
            if !vim.status.pending.is_empty() && right.len() > 1 {
                right[1] = format!("{}  {}", vim.status.pending, right[1]).into();
            }
        }
        let entity = cx.entity();
        if let Some((cell, cols)) = tui {
            if let Some(line) = vim
                .as_ref()
                .and_then(|v| v.command_line_tui(cell, cols, theme))
            {
                return line;
            }
            return self
                .render_tui_status_bar(cell, cols, crumbs, right, theme, cx)
                .into_any_element();
        }
        if let Some(line) = vim.as_ref().and_then(|v| v.command_line(theme, m)) {
            return line;
        }
        let linter = self.linter_status(cx);
        let toolchain = self.toolchain_status(cx);
        let sep = |theme: &Theme| {
            div()
                .px(px(7. * m.zoom))
                .text_color(theme.text_tertiary)
                .child("/")
        };
        div()
            .h(px(m.status_bar_height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .pl(px(m.island_margin + m.status_pad_x))
            .pr(px(m.island_margin + m.status_pad_right))
            .text_color(theme.status_text)
            .relative()
            .children(vim.as_ref().and_then(|v| v.output(theme, m, None)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .when(vim_error, |d| d.text_color(theme.text_dangerous))
                    .children(crumbs.into_iter().enumerate().flat_map(|(i, c)| {
                        let mut parts = Vec::new();
                        if i > 0 {
                            parts.push(sep(theme));
                        }
                        parts.push(div().child(c));
                        parts
                    })),
            )
            // M10: the crumbs give way (clipped) to the items on the right,
            // which keep their width; at least a gap between them.
            .child(div().flex_1().min_w(px(m.status_gap)))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(m.status_gap))
                    // M9: the linter's state, left of the line ending (the
                    // lsp lane's `linter_status`; nothing while it has none).
                    .children(linter.map(|status| {
                        let entity = entity.clone();
                        div()
                            .id("status-linter")
                            .cursor_pointer()
                            .tooltip(Tooltip::text(status.tooltip))
                            .on_click(move |event, window, cx| {
                                let position = event.position();
                                entity.update(cx, |this, cx| {
                                    this.linter_status_clicked(position, window, cx)
                                })
                            })
                            .child(status.text)
                    }))
                    .children(right.into_iter().enumerate().map(|(i, t)| {
                        // The line ending opens `editor/change-line-endings`.
                        let entity = entity.clone();
                        div()
                            .id(ElementId::NamedInteger("status".into(), i as u64))
                            .when(i == 0, |d| {
                                d.cursor_pointer().on_click(move |_, window, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.change_line_endings(&ChangeLineEndings, window, cx)
                                    })
                                })
                            })
                            .child(t)
                    }))
                    // M10: the toolchain in use at the right end, after the
                    // language (the forms probe: "JavaScript Node.js
                    // 24.22.3"), while a file of its language is in the
                    // workspace (`workspace/toolchains.rs`).
                    .children(toolchain.map(|status| {
                        let entity = entity.clone();
                        div()
                            .id("status-toolchain")
                            .cursor_pointer()
                            .tooltip(Tooltip::text(status.tooltip))
                            .on_click(move |_, window, cx| {
                                entity.update(cx, |this, cx| {
                                    this.toolchain_status_clicked(window, cx)
                                })
                            })
                            .child(status.text)
                    }))
                    // The databases pack: a SQL file's connection, the last
                    // item (`workspace/console.rs`); a click chooses it.
                    .children(self.console_status(cx).map(|status| {
                        let entity = entity.clone();
                        div()
                            .id("status-connection")
                            .cursor_pointer()
                            .when(status.bad, |d| d.text_color(theme.text_dangerous))
                            .tooltip(Tooltip::text(status.tooltip))
                            .on_click(move |_, window, cx| {
                                entity
                                    .update(cx, |this, cx| this.console_status_clicked(window, cx))
                            })
                            .child(status.text)
                    })),
            )
            .children(vim.as_ref().map(|v| v.pill(theme, m)))
            .into_any_element()
    }

    /// The status bar in the tui skin: one row of cells across the window
    /// grid, as tmux draws it. The workspace's name in reverse video from the
    /// islands' first column, the breadcrumbs, and on the right the line
    /// ending, caret, encoding and language as ` text ` segments between
    /// `│` rules; a segment that does something fills when hovered.
    fn render_tui_status_bar(
        &self,
        cell: crate::skin::Cell,
        cols: usize,
        crumbs: Vec<SharedString>,
        right: Vec<SharedString>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let linter = self.linter_status(cx);
        let toolchain = self.toolchain_status(cx);
        let before_toolchain = linter.is_some() || !right.is_empty();
        let cells = |n: usize| px(n as f32 * cell.w);
        let seg = |text: String| {
            div()
                .w(cells(text.chars().count()))
                .h(px(cell.h))
                .flex_shrink_0()
                .whitespace_nowrap()
                .child(text)
        };
        let rule = |text: &'static str| seg(text.into()).text_color(theme.text_tertiary);
        let name = format!(" {} ", self.file_tree.read(cx).root_name());
        let entity = cx.entity();
        // Vim mode: the pill and tag as cells at the end, a long message in
        // a box over the bar (`workspace/vim.rs`).
        let vim = self.vim_bar(cx);
        let vim_error = vim
            .as_ref()
            .and_then(|v| v.message.as_ref())
            .is_some_and(|m| m.1);
        let m = *cx.global::<Metrics>();
        div()
            .relative()
            .children(vim.as_ref().and_then(|v| v.output(theme, &m, Some(cell))))
            .w(cells(cols))
            .h(px(cell.h))
            .flex()
            .font_family(theme.mono_font.clone())
            .text_size(px(cell.font_size))
            .line_height(px(cell.h))
            .px(cells(1))
            .text_color(theme.status_text)
            .child(
                seg(name)
                    .bg(theme.list_bg_focused)
                    .text_color(theme.list_text_focused)
                    .font_weight(FontWeight::BOLD),
            )
            .child(div().w(cells(1)).flex_shrink_0())
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .overflow_hidden()
                    .when(vim_error, |d| d.text_color(theme.text_dangerous))
                    .children(crumbs.into_iter().enumerate().flat_map(|(i, c)| {
                        let mut parts = Vec::new();
                        if i > 0 {
                            parts.push(rule(" / "));
                        }
                        parts.push(seg(c.to_string()));
                        parts
                    })),
            )
            .child(div().flex_1().min_w(cells(1)))
            // M9: the linter's state as a segment before the others (the lsp
            // lane's `linter_status`; nothing while it has none).
            .children(linter.into_iter().flat_map(|status| {
                let entity = entity.clone();
                let has_right = !right.is_empty();
                let item = div()
                    .id("status-linter")
                    .flex_shrink_0()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.list_bg_hovered))
                    .on_click(move |event, window, cx| {
                        let position = event.position();
                        entity.update(cx, |this, cx| {
                            this.linter_status_clicked(position, window, cx)
                        })
                    })
                    .child(seg(format!(" {} ", status.text)));
                let mut parts = vec![item.into_any_element()];
                if has_right {
                    parts.push(rule("│").into_any_element());
                }
                parts
            }))
            .children(right.into_iter().enumerate().flat_map(|(i, t)| {
                let entity = entity.clone();
                let item = div()
                    .id(ElementId::NamedInteger("status".into(), i as u64))
                    .flex_shrink_0()
                    .when(i < 2, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(theme.list_bg_hovered))
                            .on_click(move |_, window, cx| {
                                entity.update(cx, |this, cx| {
                                    if i == 0 {
                                        this.change_line_endings(&ChangeLineEndings, window, cx)
                                    } else {
                                        this.goto_line(&GotoLine, window, cx)
                                    }
                                })
                            })
                    })
                    .child(seg(format!(" {t} ")));
                let mut parts = Vec::new();
                if i > 0 {
                    parts.push(rule("│").into_any_element());
                }
                parts.push(item.into_any_element());
                parts
            }))
            // M10: the toolchain in use as the last segment, after the
            // language (`workspace/toolchains.rs`; only while its language
            // is here).
            .children(toolchain.into_iter().flat_map(|status| {
                let entity = entity.clone();
                let item = div()
                    .id("status-toolchain")
                    .flex_shrink_0()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.list_bg_hovered))
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| this.toolchain_status_clicked(window, cx))
                    })
                    .child(seg(format!(" {} ", status.text)));
                let mut parts = Vec::new();
                if before_toolchain {
                    parts.push(rule("│").into_any_element());
                }
                parts.push(item.into_any_element());
                parts
            }))
            // The databases pack: a SQL file's connection as the last
            // segment (`workspace/console.rs`).
            .children(self.console_status(cx).into_iter().flat_map(|status| {
                let entity = entity.clone();
                let item = div()
                    .id("status-connection")
                    .flex_shrink_0()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.list_bg_hovered))
                    .when(status.bad, |d| d.text_color(theme.text_dangerous))
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| this.console_status_clicked(window, cx))
                    })
                    .child(seg(format!(" {} ", status.text)));
                [rule("│").into_any_element(), item.into_any_element()]
            }))
            .when_some(vim, |d, vim| {
                d.child(div().w(cells(1)).flex_shrink_0())
                    .children(vim.pill_tui(cell, theme))
            })
    }
    /// The content area in the Fleet skin: the left panel, the editor splits
    /// with the bottom panel under them, the right panel (batch 2).
    /// The editor region's splits as the tree nests them: a split's two
    /// parts share its room by its ratio, the 8 px gap between them drags.
    fn render_split_node(
        &self,
        node: &crate::tiling::Node,
        path: &mut Vec<bool>,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        use crate::tiling::{Axis, Node};
        let (axis, ratio, first, second) = match node {
            Node::Leaf(id) => {
                return match self.pane_index(*id) {
                    Some(p) => self.render_pane(p, theme, m, window, cx).into_any_element(),
                    None => div().into_any_element(),
                }
            }
            Node::Split {
                axis,
                ratio,
                first,
                second,
            } => (*axis, *ratio, first, second),
        };
        let part = |element: gpui::AnyElement, share: f32| {
            let mut part = div()
                .flex()
                .min_w_0()
                .min_h_0()
                .flex_basis(px(0.))
                .child(element);
            part.style().flex_grow = Some(share);
            part
        };
        let key = path.iter().fold(1u64, |k, t| k * 2 + u64::from(*t));
        let gap = div()
            .id(ElementId::NamedInteger("split-gap".into(), key))
            .flex_shrink_0()
            .relative()
            .map(|d| match axis {
                Axis::Row => d.w(px(m.island_margin)).h_full().cursor_col_resize(),
                Axis::Column => d.h(px(m.island_margin)).w_full().cursor_row_resize(),
            })
            .child(
                crate::resize_line::resize_line(
                    ElementId::NamedInteger("split-line".into(), key),
                    axis == Axis::Row,
                    theme,
                    m,
                )
                .lit(self.gap_lit(&crate::tiling::Gap::Split(path.clone()))),
            )
            .on_drag(drag::SplitDrag { path: path.clone() }, |_, _, _, cx| {
                cx.new(|_| EmptyView)
            });
        path.push(false);
        let a = self.render_split_node(first, path, theme, m, window, cx);
        path.pop();
        path.push(true);
        let b = self.render_split_node(second, path, theme, m, window, cx);
        path.pop();
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .when(axis == Axis::Column, |d| d.flex_col())
            .child(part(a, ratio))
            .child(gap)
            .child(part(b, 1. - ratio))
            .into_any_element()
    }

    fn render_fleet_area(
        &self,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let (theme, m) = (theme.clone(), *m);
        // A panel shows while its drawer does (`follow_drawers`).
        let left = self.panels[0].shown > 0.;
        let bottom = self.panels[1].shown > 0.;
        let right = self.panels[2].shown > 0.;
        let status_bar = Self::settings(cx).editor_show_status_bar();
        let tree = self.splits.clone();
        let panes = self.render_split_node(&tree.root, &mut Vec::new(), &theme, &m, window, cx);
        // Fleet's columns: the left panel, then the editor splits with the bottom
        // panel under them, then the right panel (batch 2).
        //
        // A window too small for them all gives way in Fleet's order (measured,
        // `metrics::EDITOR_MIN_WIDTH`): the editor first, down to its least
        // size; then the right panel down to its minimum, then pushed out past
        // the window's edge; only once it is gone the left panel, down to its
        // minimum; then the editor is cut at the window's edge. Below the
        // editor the bottom panel likewise gives way once the editor is at its
        // least height. Flex lays it: the editor grows from nothing and holds
        // its least size, each panel shrinks from its own size to its minimum,
        // and the editor with the right panel is one box, holding the editor's
        // least size and the right gap. Only the row as a whole cuts off what
        // overflows (at the window's edge and above the status bar), so a
        // gap's line lit by a junction runs on into the crossing gap uncut
        // (`resize_line.rs`, `junction_ends`).
        let centre = div()
            .flex_1()
            .min_w(px(m.editor_min_width))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h(px(m.editor_min_height))
                    .flex()
                    .relative()
                    .child(drag::bounds_canvas(&self.editor_area))
                    .child(panes),
            )
            .when(bottom, |d| {
                d.child(self.render_splitter(Side::Bottom, &theme, &m))
                    .child(self.render_panel(Side::Bottom, &theme, &m, window, cx))
            });
        // The right gap as `render_splitter` lays it, coming with the drawer.
        let right_gap = if right {
            (m.island_margin * self.panels[2].shown).round()
        } else {
            0.
        };
        // The window's right margin is the box's own padding, so what is cut
        // off runs into it to the window's edge, as Fleet's does: no margin
        // shows once the right panel or the editor is pushed past the edge.
        let rest = div()
            .flex_1()
            .min_w(px(m.editor_min_width + right_gap))
            .pr(px(m.island_margin_right))
            .flex()
            .child(centre)
            .when(right, |d| {
                d.child(self.render_splitter(Side::Right, &theme, &m))
                    .child(self.render_panel(Side::Right, &theme, &m, window, cx))
            });
        let middle = div()
            .flex_1()
            .min_h_0()
            .flex()
            .overflow_hidden()
            .when(left, |d| {
                d.child(self.render_panel(Side::Left, &theme, &m, window, cx))
                    .child(self.render_splitter(Side::Left, &theme, &m))
            })
            .child(rest);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .pl(px(m.island_margin))
            .relative()
            .child(middle)
            // A closed panel is pulled open from its edge of the window.
            .children(
                [
                    (Side::Left, left),
                    (Side::Bottom, bottom),
                    (Side::Right, right),
                ]
                .into_iter()
                .filter(|(_, shown)| !shown)
                .map(|(side, _)| self.render_edge_grip(side, status_bar, &theme, &m)),
            )
            .into_any_element()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The frame rate counter times the frame from here (nothing while
        // `weep.showFrameRate` is off).
        let frame_meter = crate::frame_meter::begin(window, cx);
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        // A drag that ended outside the window (gpui dropped it, nothing
        // was hit): a file's tab opens in a window of its own, any other
        // is back in its place.
        if self.drag.is_some() && !cx.has_active_drag() {
            self.drag_released_out(window, cx);
        }
        // A panel's half holding the focus is its current one; a docked
        // editor tab holding it is the active tab; tools among the editor's
        // tabs show their current names.
        self.sync_islands(window, cx);
        // M12: the Problems tool follows the open documents.
        self.problems_follow_documents(cx);
        // The split holding the focus is the active one.
        if let Some(p) = self
            .panes
            .iter()
            .position(|pane| pane.focus_handle.contains_focused(window, cx))
        {
            self.active_pane = p;
        }
        // Each split's editors draw its zoom of the text.
        for pane in &self.panes {
            for tab in &pane.tabs {
                if let Some(editor) = tab.editor() {
                    if editor.read(cx).text_zoom() != pane.zoom {
                        let zoom = pane.zoom;
                        editor.update(cx, |e, cx| e.set_text_zoom(zoom, cx));
                    }
                }
            }
        }
        // Each split's find bar searches the split's active editor.
        for pane in &self.panes {
            let editor = pane.active_tab().and_then(|t| t.editor().cloned());
            pane.find.update(cx, |bar, cx| bar.set_editor(editor, cx));
        }
        // M12: the Symbols in File tool follows the active editor.
        self.follow_structure(cx);
        // Ctrl+Tab's order of use follows it too.
        self.follow_switch_order(cx);
        let root_name = self.file_tree.read(cx).root_name();
        let title = match self.active_editor() {
            Some(e) => format!("{} — {}", e.read(cx).title(cx), root_name),
            None => root_name.clone(),
        };
        if title != self.last_title {
            window.set_window_title(&title);
            self.last_title = title;
        }
        self.keep_focus_off_hidden_text(window, cx);
        self.keep_focus_off_table_text(window, cx);
        self.follow_drawers(window, cx);
        self.follow_layout_groups(window, cx);
        let entity = cx.entity();
        let (smart, _) = self.smart_indicator();
        let smart_card_open = self.smart.card_open;
        let toolbar = toolbar::render(
            toolbar::ToolbarState {
                workspace_name: self.shown_workspace_name(cx).into(),
                name_menu: toolbar::NameMenu {
                    bounds: self.name_menu.bounds.clone(),
                    open: self.workspace_menu_open(),
                    rename: self.name_menu.rename.as_ref().map(|(i, _)| i.clone()),
                    on_click: {
                        let entity = entity.clone();
                        std::rc::Rc::new(move |window, cx| {
                            entity.update(cx, |this, cx| this.show_workspace_menu(window, cx))
                        })
                    },
                },
                branch: self.branch.clone(),
                left_open: self.panels[0].open,
                bottom_open: self.panels[1].open,
                right_open: self.panels[2].open,
                caption: toolbar::Caption::of(window),
                traffic_lights: cfg!(target_os = "macos") && !window.is_fullscreen(),
                maximized: window.is_maximized(),
                toggle_hints: workbench::toggle_hints(cx),
                unread_notifications: self.notifications.read(cx).unread(),
                notifications_muted: self.notifications.read(cx).muted(),
                notifications_open: self.notifications_open,
                smart,
                smart_card_open,
            },
            &theme,
            &m,
            {
                let entity = entity.clone();
                move |which, window, cx| {
                    entity.update(cx, |this, cx| {
                        this.toggle_panel(Side::ALL[which], true, window, cx)
                    })
                }
            },
            {
                let entity = entity.clone();
                move |at, window, cx| {
                    entity.update(cx, |this, cx| this.show_branches(at, window, cx))
                }
            },
            move |_, _, cx| entity.update(cx, |this, cx| this.lightning_clicked(cx)),
        );
        let tui = crate::skin::Skin::current(cx) == crate::skin::Skin::Tui;
        let content: gpui::AnyElement = if tui {
            self.render_tui_area(&theme, &m, window, cx)
        } else {
            self.render_fleet_area(&theme, &m, window, cx)
        };
        let chooser: Option<gpui::AnyElement> = if tui {
            self.render_tui_chooser(&theme, &m, cx)
        } else {
            self.render_chooser(&theme, &m, window.viewport_size(), cx)
                .map(|c| c.into_any_element())
        };
        let prompt = self.prompt.clone();
        let jump_to = self.jump_to.clone();
        let drop_overlay = self.render_drop_overlay(&theme, &m, cx);
        // The tui skin places its junctions on its grid (`render_tui_area`).
        let junctions = if tui {
            Vec::new()
        } else {
            self.render_fleet_junctions(cx)
        };
        div()
            .key_context("Workspace")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_all))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::close_other_tabs))
            .on_action(cx.listener(Self::close_tabs_to_the_right))
            .on_action(cx.listener(Self::close_saved_tabs))
            .on_action(cx.listener(Self::reopen_closed_tab))
            .on_action(cx.listener(Self::close_window))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::switch_to_next_file))
            .on_action(cx.listener(Self::switch_to_previous_file))
            .on_action(cx.listener(Self::prev_tab))
            .on_action(cx.listener(Self::toggle_left))
            .on_action(cx.listener(Self::toggle_bottom))
            .on_action(cx.listener(Self::toggle_right))
            .on_action(cx.listener(Self::hide_all))
            .on_action(cx.listener(Self::hide_active))
            .on_action(cx.listener(Self::focus_editor))
            .on_action(cx.listener(Self::new_file))
            .on_action(cx.listener(Self::split_right))
            .on_action(cx.listener(Self::split_down))
            .on_action(cx.listener(Self::move_tab_into_new_window))
            .on_action(cx.listener(Self::copy_tab_into_new_window))
            .on_action(cx.listener(Self::open_in_split))
            .on_action(cx.listener(Self::git_commit_jump_to_tool))
            .on_action(cx.listener(Self::git_file_history))
            .on_action(cx.listener(Self::git_history_jump_to_tool))
            .on_action(cx.listener(Self::git_toggle_blame))
            .on_action(cx.listener(Self::git_fetch))
            .on_action(cx.listener(Self::git_pull_and_push))
            .on_action(cx.listener(Self::git_init))
            .on_action(cx.listener(Self::git_push))
            .on_action(cx.listener(Self::git_pull))
            .on_action(cx.listener(Self::git_new_branch))
            .on_action(cx.listener(Self::git_branches))
            .on_action(cx.listener(Self::git_revert))
            .on_action(cx.listener(Self::git_show_diff))
            .on_action(cx.listener(Self::new_diff_tab))
            .on_action(cx.listener(Self::terminal_new_tool))
            .on_action(cx.listener(Self::terminal_toggle))
            .on_action(cx.listener(Self::terminal_jump_to_tool))
            .on_action(cx.listener(Self::terminal_new_with_profile))
            .on_action(cx.listener(Self::terminal_select_default_profile))
            .on_action(cx.listener(Self::terminal_edit_profiles))
            .on_action(cx.listener(Self::run_and_debug))
            .on_action(cx.listener(Self::run_in_context))
            .on_action(cx.listener(Self::rerun))
            .on_action(cx.listener(Self::stop_run_configurations))
            .on_action(cx.listener(Self::run_stop))
            .on_action(cx.listener(Self::run_edit_configurations))
            // M8: the debug sessions and the debugger tools.
            .on_action(cx.listener(Self::debug_in_context))
            .on_action(cx.listener(Self::debug_resume))
            .on_action(cx.listener(Self::debug_pause))
            .on_action(cx.listener(Self::debug_step_over))
            .on_action(cx.listener(Self::debug_step_into))
            .on_action(cx.listener(Self::debug_force_step_into))
            .on_action(cx.listener(Self::debug_step_out))
            .on_action(cx.listener(Self::debug_stop))
            .on_action(cx.listener(Self::debug_restart))
            .on_action(cx.listener(Self::debug_drop_frame))
            .on_action(cx.listener(Self::debugger_attach_to_process))
            .on_action(cx.listener(Self::debug_quick_evaluate))
            .on_action(cx.listener(Self::debug_jump_to_tool))
            .on_action(cx.listener(Self::debug_new_tool))
            .on_action(cx.listener(Self::debug_breakpoints_jump_to_tool))
            .on_action(cx.listener(Self::new_breakpoints_tool))
            .on_action(cx.listener(Self::debug_console_jump_to_tool))
            .on_action(cx.listener(Self::debug_console_new_tool))
            .on_action(cx.listener(Self::diff_two_files))
            .on_action(cx.listener(Self::diff_with_clipboard))
            .on_action(cx.listener(Self::unsplit))
            .on_action(cx.listener(Self::focus_next_split))
            .on_action(cx.listener(Self::focus_previous_split))
            .on_action(cx.listener(Self::focus_first_split))
            .on_action(cx.listener(Self::focus_last_split))
            .on_action(cx.listener(Self::move_tab_next))
            .on_action(cx.listener(Self::move_tab_previous))
            .on_action(cx.listener(Self::move_tab_first))
            .on_action(cx.listener(Self::move_tab_last))
            .on_action(cx.listener(Self::focus_left_split))
            .on_action(cx.listener(Self::move_tab_left))
            .on_action(cx.listener(Self::focus_right_split))
            .on_action(cx.listener(Self::move_tab_right))
            .on_action(cx.listener(Self::focus_top_split))
            .on_action(cx.listener(Self::move_tab_top))
            .on_action(cx.listener(Self::focus_bottom_split))
            .on_action(cx.listener(Self::move_tab_bottom))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .map(|d| Self::markdown_actions(d, cx))
            .map(|d| Self::table_actions(d, cx))
            .on_action(cx.listener(Self::reset_zoom))
            .on_action(|_: &ToggleFrameRate, _, cx| crate::frame_meter::toggle(cx))
            .on_action(cx.listener(Self::toggle_full_screen))
            .on_action(cx.listener(Self::minimize_window))
            .on_action(cx.listener(Self::edit_settings_file))
            .on_action(cx.listener(Self::edit_keymap_file))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::replace))
            .on_action(cx.listener(Self::replace_one))
            .on_action(cx.listener(Self::replace_all))
            .on_action(cx.listener(Self::next_occurrence))
            .on_action(cx.listener(Self::prev_occurrence))
            .on_action(cx.listener(Self::goto_line))
            .on_action(cx.listener(Self::rename_file))
            .on_action(cx.listener(Self::delete_file))
            .on_action(cx.listener(Self::change_line_endings))
            .on_action(cx.listener(Self::paste_from_history))
            .on_action(cx.listener(Self::goto_everything))
            .on_action(cx.listener(Self::goto_file))
            .on_action(cx.listener(Self::goto_symbol))
            .on_action(cx.listener(Self::goto_action))
            .on_action(cx.listener(Self::goto_tool))
            .on_action(cx.listener(Self::goto_recent_file))
            .on_action(cx.listener(Self::goto_git))
            .on_action(cx.listener(Self::recent_locations))
            .on_action(cx.listener(Self::recent_changed_locations))
            .on_action(cx.listener(Self::show_file_symbols))
            .on_action(cx.listener(Self::toggle_goto_preview))
            .on_action(cx.listener(Self::show_recent_workspaces))
            .on_action(cx.listener(Self::rename_workspace))
            .on_action(cx.listener(Self::open_path_prompt))
            .on_action(cx.listener(Self::insert_live_template))
            .on_action(cx.listener(Self::find_in_path))
            .on_action(cx.listener(Self::replace_in_path))
            .on_action(cx.listener(Self::search_jump_to_tool))
            .on_action(cx.listener(Self::files_jump_to_tool))
            .on_action(cx.listener(Self::new_folder))
            .on_action(cx.listener(Self::toggle_hidden_files))
            .on_action(cx.listener(Self::open_in_associated_application))
            .on_action(cx.listener(Self::show_in_file_manager))
            .on_action(cx.listener(Self::copy_path))
            .on_action(cx.listener(Self::show_context_menu))
            .on_action(cx.listener(Self::show_main_menu))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::toggle_notifications))
            .on_action(cx.listener(Self::clear_notifications))
            .on_action(cx.listener(Self::next_tool_tab))
            .on_action(cx.listener(Self::prev_tool_tab))
            .on_action(cx.listener(Self::close_active_tool_tab))
            .on_action(cx.listener(|this, _: &ShowSmartMode, _, cx| this.lightning_clicked(cx)))
            .on_action(cx.listener(|this, _: &ShowWorkspaceMenu, window, cx| {
                this.show_workspace_menu(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CaptionClose, _, cx| this.request_close(cx)))
            .when(cfg!(target_os = "linux"), |d| {
                d.on_action(cx.listener(Self::install_desktop_entry))
                    .on_action(cx.listener(Self::uninstall_desktop_entry))
            })
            .on_action(cx.listener(Self::make_snapshot))
            .on_action(cx.listener(Self::close_all_tabs))
            .on_action(cx.listener(Self::copy_relative_path))
            .on_action(cx.listener(Self::about))
            .on_action(cx.listener(Self::completion))
            .on_action(cx.listener(Self::smart_completion))
            .on_action(cx.listener(Self::show_parameter_info))
            .on_action(cx.listener(Self::show_documentation))
            .on_action(cx.listener(Self::go_to_declaration))
            .on_action(cx.listener(Self::go_to_type_declaration))
            .on_action(cx.listener(Self::find_usages))
            .on_action(cx.listener(Self::rename_symbol))
            .on_action(cx.listener(Self::quick_fixes))
            .on_action(cx.listener(Self::apply_primary_quick_fix))
            .on_action(cx.listener(Self::reformat_code))
            .on_action(cx.listener(Self::optimize_imports))
            .on_action(cx.listener(Self::back))
            .on_action(cx.listener(Self::forward))
            // M9: each lane's own actions, registered in its own file.
            .map(|d| tests::actions(d, self.offers_tests(), cx))
            .map(|d| smart::hierarchy::actions(d, cx))
            .map(|d| smart::flycheck::actions(d, cx))
            .map(|d| smart::marks::actions(d, cx))
            .map(|d| debug_tools::actions(d, cx))
            .map(|d| cargo::actions(d, cx))
            .map(|d| toolchains::actions(d, cx))
            // M10: the history lane.
            .map(|d| snapshots::actions(d, cx))
            // M12: the Symbols in File tool.
            .map(|d| structure::actions(d, cx))
            // M12: the Problems tool.
            .map(|d| problems::actions(d, cx))
            // M12: the TODO tool.
            .map(|d| todo::actions(d, cx))
            .map(|d| bookmarks::actions(d, cx))
            // The databases pack.
            .map(|d| databases::actions(d, cx))
            .map(|d| console::actions(d, cx))
            .on_drag_move(
                cx.listener(|this, e: &DragMoveEvent<SplitterDrag>, window, cx| {
                    let side = e.drag(cx).side;
                    this.splitter_moved(side, e.event.position, window, cx);
                }),
            )
            .on_drop(cx.listener(|this, _: &SplitterDrag, _, _| this.save_layout()))
            // A dragged tab, an editor's or a tool's: every motion and the
            // release come here (`workspace/drag.rs`).
            .on_drag_move(
                cx.listener(|this, e: &DragMoveEvent<drag::TabDrag>, window, cx| {
                    this.drag_moved(e.event.position, window, cx);
                }),
            )
            .on_drop(
                cx.listener(|this, _: &drag::TabDrag, window, cx| this.drag_dropped(window, cx)),
            )
            // The gap between two splits, or between a panel's halves.
            .on_drag_move(
                cx.listener(|this, e: &DragMoveEvent<drag::SplitDrag>, _, cx| {
                    let path = e.drag(cx).path.clone();
                    this.split_gap_moved(&path, e.event.position, cx);
                }),
            )
            .on_drag_move(
                cx.listener(|this, e: &DragMoveEvent<drag::HalfDrag>, _, cx| {
                    let side = e.drag(cx).side;
                    this.half_gap_moved(side, e.event.position, cx);
                }),
            )
            // A junction: every gap meeting there at once (`workspace/junctions.rs`).
            .on_drag_move(cx.listener(
                |this, e: &DragMoveEvent<junctions::JunctionDrag>, window, cx| {
                    let junction = e.drag(cx).junction.clone();
                    this.junction_moved(junction, e.event.position, window, cx);
                },
            ))
            .on_drop(
                cx.listener(|this, _: &junctions::JunctionDrag, _, cx| this.junction_dropped(cx)),
            )
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme.background_primary)
            .map(|d| crate::window_frame::rounded(d, window, cx))
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .text_color(theme.text_primary)
            // Before a press closes the popup it lands outside of: which
            // toolbar button's popup is open, for that button's click. The
            // window's own listener, painted before every popup's: a div's
            // hears no press on an occluding button.
            .child({
                let this = cx.weak_entity();
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        window.on_mouse_event(move |_: &gpui::MouseDownEvent, phase, _, cx| {
                            if phase == gpui::DispatchPhase::Capture {
                                let open = this
                                    .read_with(cx, |this, cx| this.toolbar_popup(cx))
                                    .unwrap_or_default();
                                cx.set_global(toolbar::PressedOver(open));
                            }
                        });
                    },
                )
                .absolute()
                .size_0()
            })
            // The wheel, heard before any view: a notch glides (`wheel.rs`).
            .child(crate::wheel::listener())
            .child(toolbar)
            .child(content)
            .children(junctions)
            .children(drop_overlay)
            // M8 (agent E): the floating debug panel and its popups, over the window.
            .child(crate::debug_panel::DebugPanel::over(
                &self.debug_panel,
                self.active_editor(),
                cx,
            ))
            // The tui skin's status bar is a row of its grid (`render_tui_area`).
            .when(!tui && Self::settings(cx).editor_show_status_bar(), |d| {
                d.child(self.render_status_bar(&theme, &m, None, cx))
            })
            .children(chooser)
            .children(prompt)
            .children(jump_to)
            .children(self.render_workbench_overlays(&theme, &m, cx.entity(), window, cx))
            .children(
                self.switcher
                    .as_ref()
                    .map(|s| s.popup.clone().into_any_element()),
            )
            .children(crate::zoom::render(window, cx))
            .children(frame_meter)
            // Linux, client-side decorations: the border and the resize bands.
            .children(crate::window_frame::render(&theme, window, cx))
    }
}

/// Splits what the command line named into the folder to open and the
/// files to show: a file opens its parent folder with the file in a tab.
pub fn resolve_args(paths: &[PathBuf]) -> (PathBuf, Vec<PathBuf>) {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let absolute = |p: &Path| {
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            cwd.join(p)
        }
    };
    let mut root: Option<PathBuf> = None;
    let mut files = Vec::new();
    for p in paths {
        let p = absolute(p);
        if p.is_dir() {
            root.get_or_insert(p);
        } else {
            if root.is_none() {
                root = p.parent().map(Path::to_path_buf);
            }
            files.push(p);
        }
    }
    (root.unwrap_or(cwd), files)
}

/// Every window's splits and terminals back to their unzoomed text
/// (`zoom.rs`'s "Reset all").
pub fn reset_text_zoom(cx: &mut App) {
    for window in cx.windows() {
        if let Some(window) = window.downcast::<Workspace>() {
            let _ = window.update(cx, |this, _, cx| this.reset_text_zoom(cx));
        }
    }
}

/// A settings change could not be written: told in the active window.
pub fn notify_settings_error(error: String, cx: &mut App) {
    // Later: the window may be the one in the middle of an update.
    cx.defer(move |cx| {
        let window = cx
            .active_window()
            .into_iter()
            .chain(cx.windows())
            .find_map(|w| w.downcast::<Workspace>());
        if let Some(window) = window {
            let _ = window.update(cx, |this, _, cx| {
                this.notify(Level::Error, "Cannot save settings", Some(error), cx);
            });
        }
    });
}

/// Where a tab moved from index `from` lands among the `len` tabs left in
/// the target pane: `to` counts the tabs as they were before the move (so
/// in the tab's own pane an index past it is one less now), and no index
/// appends (the drop on the row's empty end).
fn tab_insert_index(same_pane: bool, from: usize, to: Option<usize>, len: usize) -> usize {
    match to {
        Some(ix) if same_pane && ix > from => ix - 1,
        Some(ix) => ix,
        None => len,
    }
    .min(len)
}

/// The active split once split `removed` is gone and `len` are left: the
/// same split when it stays (one place further left when the removed one
/// lay before it), the next one (or the one before, at the end) when it was
/// the removed one.
fn active_after_removal(active: usize, removed: usize, len: usize) -> usize {
    let last = len.saturating_sub(1);
    if active > removed {
        (active - 1).min(last)
    } else {
        active.min(last)
    }
}

/// The first of the views of each document.
fn one_per_document<View, Id: PartialEq>(views: impl Iterator<Item = (View, Id)>) -> Vec<View> {
    let mut seen = Vec::new();
    let first = views.filter_map(|(view, document)| {
        let first = !seen.contains(&document);
        first.then(|| {
            seen.push(document);
            view
        })
    });
    first.collect()
}

#[cfg(test)]
mod chooser_order_tests {
    use super::{by_title, Tool, ToolTitles};

    #[test]
    fn the_build_tools_tool_stands_where_its_name_sorts() {
        let tools = Tool::ALL.to_vec();
        let titled = |name: &str| -> ToolTitles { vec![(Tool::Cargo, name.into(), "weep/npm")] };
        // Its own names keep the table's order.
        assert_eq!(by_title(tools.clone(), &Vec::new()), tools);
        assert_eq!(by_title(tools.clone(), &titled("Cargo and npm")), tools);
        let npm = by_title(tools, &titled("npm"));
        let at = |tool| npm.iter().position(|t| *t == tool).unwrap();
        assert_eq!(at(Tool::Cargo), at(Tool::Notifications) + 1);
        assert_eq!(at(Tool::ParallelStacks), at(Tool::Cargo) + 1);
        assert_eq!(at(Tool::Coverage), at(Tool::BuildOutput) + 1);
    }
}

#[cfg(test)]
mod save_all_tests {
    use super::one_per_document;

    #[test]
    fn a_document_in_several_tabs_is_saved_once() {
        // The active view, then every tab (it again among them).
        let views = [("b2", 2), ("a1", 1), ("b1", 2), ("c1", 3), ("b2", 2)];
        assert_eq!(one_per_document(views.into_iter()), ["b2", "a1", "c1"]);
        assert!(one_per_document::<(), u8>(std::iter::empty()).is_empty());
    }
}

#[cfg(test)]
mod pane_removal_tests {
    use super::active_after_removal;

    #[test]
    fn the_active_split_stays_active_when_another_goes() {
        // [A, B, C] with C active, A removed: C is now at 1 (was 0).
        assert_eq!(active_after_removal(2, 0, 2), 1);
        assert_eq!(active_after_removal(2, 1, 2), 1);
        assert_eq!(active_after_removal(1, 0, 2), 0);
        assert_eq!(active_after_removal(0, 2, 2), 0);
        assert_eq!(active_after_removal(3, 1, 3), 2);
    }

    #[test]
    fn the_removed_active_split_hands_over_to_its_neighbour() {
        // The next one takes it, or the one before at the end.
        assert_eq!(active_after_removal(1, 1, 2), 1);
        assert_eq!(active_after_removal(2, 2, 2), 1);
        assert_eq!(active_after_removal(0, 0, 1), 0);
    }
}

#[cfg(test)]
mod tab_move_tests {
    use super::tab_insert_index;

    #[test]
    fn a_drop_on_the_empty_end_appends() {
        // Tab 0 of three, dropped on its own row's end: after the other two.
        assert_eq!(tab_insert_index(true, 0, None, 2), 2);
        assert_eq!(tab_insert_index(false, 0, None, 4), 4);
    }

    #[test]
    fn an_index_past_the_tab_counts_it() {
        // Tab 0 of three dropped before tab 2: between the other two.
        assert_eq!(tab_insert_index(true, 0, Some(2), 2), 1);
        assert_eq!(tab_insert_index(true, 2, Some(0), 2), 0);
        assert_eq!(tab_insert_index(false, 0, Some(2), 3), 2);
        assert_eq!(tab_insert_index(false, 0, Some(9), 3), 3);
    }
}

#[cfg(test)]
mod tui_grid_tests {
    use super::*;

    #[test]
    fn islands_sit_one_cell_apart() {
        let g = tui_geometry(120, 40, [Some(30), Some(10), None], true);
        let left = g.left.unwrap();
        assert_eq!((left.x, left.w, left.h), (1, 30, 39));
        let bottom = g.bottom.unwrap();
        // Two panes over the bottom panel, a gap row between.
        let mut tree = crate::tiling::SplitTree::new(1);
        tree.split(1, crate::tiling::Edge::Right, 2);
        let panes: Vec<CellRect> = tree
            .layout(g.centre.rect(), 1., true)
            .into_iter()
            .map(|(_, r)| CellRect::of(r))
            .collect();
        assert_eq!(panes[0].x, 32);
        assert_eq!(panes[0].h + 1, bottom.y);
        assert_eq!(bottom.y + bottom.h, 39);
        assert_eq!(panes[1].x, panes[0].x + panes[0].w + 1);
        assert_eq!(panes[1].x + panes[1].w, 119);
        assert_eq!(g.status.unwrap().y, 39);
    }

    #[test]
    fn side_panels_shrink_for_the_editor() {
        let g = tui_geometry(60, 20, [Some(40), None, Some(40)], false);
        let (l, r) = (g.left.unwrap(), g.right.unwrap());
        assert!(g.centre.w >= TUI_MIN_CENTRE);
        assert_eq!(r.x + r.w, 59);
        assert_eq!(l.x + l.w + 1, g.centre.x);
        assert_eq!(g.centre.x + g.centre.w + 1, r.x);
    }
}

#[cfg(test)]
mod crumb_tests {
    use super::path_crumbs;
    use std::path::Path;

    #[test]
    fn a_file_outside_the_workspace_shows_its_name() {
        let root = Path::new("/w/fixture");
        assert_eq!(
            path_crumbs(Path::new("/w/fixture/src/main.rs"), root),
            ["src", "main.rs"]
        );
        // M10: no crumb of the root's "/".
        assert_eq!(
            path_crumbs(Path::new("/home/u/.local/share/weep/scratch.rs"), root),
            ["scratch.rs"]
        );
    }
}
