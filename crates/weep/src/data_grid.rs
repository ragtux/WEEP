//! The data grid: a page of a result or of a CSV file as a table
//! (`docs/roadmap.md`, the databases pack, step 6; read-only). Fleet has no
//! table, so the form is WEEP's own on Fleet's tokens: cells in the
//! editor's font and colour, the header and the row numbers in the line
//! numbers', lines in `separator`, the selection in the editor's
//! selection, the current cell framed in `border_focused`. Every size is an
//! estimate (the constants below; `docs/fleet-probe.md`).
//!
//! The model is `weep_db::grid::Grid` (what a cell shows, widths,
//! selection, copy, export, the page's sort, paging), all tested there; this
//! file draws it and turns the pointer and the keys into its calls. Only
//! the cells in view are shaped and painted, in one canvas over a
//! scrolling area as large as the page; the header row and the row numbers
//! stay in place. A column's right edge in the header is dragged to resize
//! it (a double click fits it to its content), a click on a header sorts
//! the loaded page by it (ascending, descending, as it came), and
//! Ctrl-click on one selects the column. The current cell's value, when the
//! cell cannot show it whole, is written out under the grid.
//!
//! # Hosting it
//!
//! Two hosts: an editor tab of a CSV file (`workspace/tables.rs`), and a
//! panel tool tab of a statement's result. A host makes the view from the
//! first page and answers its events:
//!
//! ```ignore
//! let grid = cx.new(|cx| DataGrid::for_result(result, cx));   // page 0
//! grid.update(cx, |g, _| g.set_export_name("orders"));        // "orders.csv"
//! cx.subscribe_in(&grid, window, |this, grid, event: &GridEvent, window, cx| match event {
//!     // Fetch that page (`weep_db::grid::PAGE_ROWS` rows from
//!     // `page * PAGE_ROWS`), then hand it over:
//!     //   grid.update(cx, |g, cx| g.set_page(result, page, None, cx));
//!     GridEvent::Page(request) => { /* request.target(current page, last) */ }
//!     // The workspace asks for a file name in the prompt under the
//!     // toolbar and writes the text there:
//!     GridEvent::Export { csv, name } => this.export_grid(csv.clone(), name, window, cx),
//! })
//! .detach();
//! ```
//!
//! - [`DataGrid::for_result`]`(result: ResultSet, cx) -> DataGrid`
//! - [`DataGrid::set_page`]`(&mut self, result: ResultSet, page: usize,
//!   total: Option<usize>, cx)`: another page (or the same statement run
//!   again); column widths and the sort are kept while the columns are the
//!   same, and `total` is the row count where the host knows it.
//! - [`DataGrid::set_export_name`], [`DataGrid::grid`], [`DataGrid::page`].
//! - `Workspace::host_grid(&grid, window, cx)` (`workspace/tables.rs`)
//!   answers `Export` alone, for a host that only pages.
//!
//! The view is `Focusable`; its key context is `DataGrid`, where the
//! `weep/grid/*` actions are bound (`keymap.rs`, `bind_keys_once` for
//! their default chords).
//!
//! The tui skin draws the same grid on character cells: a column is its
//! characters and a cell either side, the line between columns runs
//! through the centre of the right one, the selection and the current cell
//! are filled cells, and scrolling lands on whole cells.

use crate::actions::{
    GridAddRow, GridCopy, GridDeleteRows, GridEditCell, GridExportCsv, GridFirstPage, GridLastPage,
    GridNextPage, GridPreview, GridPreviousPage, GridRevert, GridRevertAll, GridSelectAll,
    GridSelectColumn, GridSelectRow, GridSetDefault, GridSetNull, GridSort, GridSubmit,
};
use crate::actions::{PopupDown, PopupUp};
use crate::assets::icon;
use crate::input::{InputEvent, TextInput};
use crate::scrollbar::{scrollbar, EmptyView};
use crate::settings::AppSettings;
use crate::skin::{self, Skin};
use crate::theme::{Metrics, Theme};
use crate::tooltip::Tooltip;
use gpui::{
    canvas, div, point, prelude::*, px, size, App, BorderStyle, Bounds, ClipboardItem, ContentMask,
    Context, DragMoveEvent, Entity, EntityId, EventEmitter, FocusHandle, Focusable, Font, Global,
    Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    Render, ScrollHandle, SharedString, StrikethroughStyle, Subscription, TextAlign, TextRun,
    Window,
};
use std::cell::Cell as StdCell;
use std::ops::Range;
use weep_db::edit::{self, Applied, Changes, Failed, NewValue, RowState, Statement, Target, Verb};
use weep_db::grid::{self, Cell, Direction, Grid, Kind, Move, Rect, Selection, Span};
use weep_db::{ResultSet, Value};

// Estimates, in Fleet-skin pixels at zoom 1 (`docs/fleet-probe.md`).
/// A cell's text from its column's edges.
pub const GRID_PAD_X: f32 = 8.;
/// What a row adds above and under the editor's line: 22 + 2 is a list
/// row's 24.
pub const GRID_ROW_PAD: f32 = 1.;
/// How far either side of a column's edge a press resizes it.
pub const GRID_EDGE_REACH: f32 = 4.;
/// Lines of the current cell's value under the grid.
pub const GRID_DETAIL_LINES: usize = 5;
/// The detail area's and the footer's inset, and the gap between the
/// footer's parts.
pub const GRID_FOOTER_PAD: f32 = 8.;
/// A footer button's square, its icon `icon_size`.
pub const GRID_FOOTER_BUTTON: f32 = 24.;
/// The footer's height.
pub const GRID_FOOTER_HEIGHT: f32 = 28.;
/// Lines of the preview of the statements the changes become.
pub const GRID_PREVIEW_LINES: usize = 6;

/// What the view asks its host.
#[derive(Clone, Debug, PartialEq)]
pub enum GridEvent {
    /// Another page is wanted.
    Page(PageRequest),
    /// CSV text to be written to a file the user names; `name` is the file
    /// name offered.
    Export { csv: String, name: String },
    /// The count of pending changes changed (step 7): the host shows it and
    /// keeps the grid from being reused while it is not 0.
    Pending(usize),
    /// Submit these statements (the host runs them through
    /// `weep_db::edit::submit` and answers with [`DataGrid::applied`]).
    Submit(Vec<Statement>),
    /// Another page is wanted while changes are pending: the host asks
    /// whether to drop them, then calls [`DataGrid::discard_and_page`].
    DiscardFor(PageRequest),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageRequest {
    First,
    Previous,
    Next,
    Last,
    /// The result's row count, asked on the paging label's click (no page
    /// changes; the host counts only when asked).
    Count,
}

impl PageRequest {
    /// The page asked for, from the one shown and the last one where that
    /// is known; None when there is nowhere to go.
    pub fn target(self, page: usize, last: Option<usize>) -> Option<usize> {
        let to = match self {
            PageRequest::First => 0,
            PageRequest::Previous => page.checked_sub(1)?,
            PageRequest::Next => page + 1,
            PageRequest::Last => last?,
            PageRequest::Count => return None,
        };
        (to != page && last.is_none_or(|last| to <= last)).then_some(to)
    }
}

impl EventEmitter<GridEvent> for DataGrid {}

/// The sizes a frame is laid out with, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Geo {
    char_w: f32,
    row_h: f32,
    header_h: f32,
    pad_l: f32,
    pad_r: f32,
    font_size: f32,
    /// The room the scroll bars take at the right and the bottom.
    bar_w: f32,
    bar_h: f32,
    reach: f32,
    tui: bool,
}

impl Geo {
    fn current(cx: &App) -> Geo {
        let m = cx.global::<Metrics>();
        if Skin::current(cx) == Skin::Tui {
            let cell = skin::Cell::current(cx);
            return Geo {
                char_w: cell.w,
                row_h: cell.h,
                header_h: cell.h,
                pad_l: cell.w,
                pad_r: cell.w,
                font_size: cell.font_size,
                bar_w: cell.w,
                bar_h: cell.h,
                reach: cell.w / 2.,
                tui: true,
            };
        }
        let settings = &cx.global::<AppSettings>().settings;
        let (font_size, line) = m.editor_text(settings);
        let theme = cx.global::<Theme>();
        let text = cx.text_system();
        let id = text.resolve_font(&gpui::font(theme.mono_font.clone()));
        let char_w = text
            .advance(id, px(font_size), 'W')
            .map(|s| f32::from(s.width))
            .unwrap_or(font_size * 0.6)
            .max(1.);
        let row_h = line + 2. * GRID_ROW_PAD * m.zoom;
        Geo {
            char_w,
            row_h,
            header_h: row_h,
            pad_l: GRID_PAD_X * m.zoom,
            pad_r: GRID_PAD_X * m.zoom,
            font_size,
            bar_w: m.scrollbar_thumb,
            bar_h: m.scrollbar_thumb,
            reach: GRID_EDGE_REACH * m.zoom,
            tui: false,
        }
    }

    /// A column of `chars` characters.
    fn width(&self, chars: usize) -> f32 {
        chars as f32 * self.char_w + self.pad_l + self.pad_r
    }
}

/// A frame's layout: what the pointer is tested against.
#[derive(Clone, Debug, PartialEq)]
struct Laid {
    geo: Geo,
    /// Where each column starts from the first one's left, and the last's
    /// end.
    offsets: Vec<f32>,
    /// The row numbers' column.
    number_w: f32,
    rows: usize,
}

impl Laid {
    fn of(grid: &Grid, geo: Geo) -> Laid {
        let widths: Vec<f32> = grid.widths().iter().map(|c| geo.width(*c)).collect();
        Laid {
            geo,
            offsets: grid::column_offsets(&widths),
            number_w: geo.width(grid.number_chars()),
            rows: grid.row_count(),
        }
    }

    fn cells_width(&self) -> f32 {
        self.offsets.last().copied().unwrap_or(0.)
    }

    fn cells_height(&self) -> f32 {
        self.rows as f32 * self.geo.row_h
    }

    /// The scrolled content: the frozen parts, the cells and the bars' room.
    fn content(&self) -> (f32, f32) {
        (
            self.number_w + self.cells_width() + self.geo.bar_w,
            self.geo.header_h + self.cells_height() + self.geo.bar_h,
        )
    }

    /// The room the cells show in, of a view `w` by `h`.
    fn room(&self, w: f32, h: f32) -> (f32, f32) {
        (
            (w - self.number_w - self.geo.bar_w).max(0.),
            (h - self.geo.header_h - self.geo.bar_h).max(0.),
        )
    }

    /// What is at `x`, `y` from the view's top left, scrolled by `scroll`.
    fn hit(&self, x: f32, y: f32, scroll: (f32, f32)) -> Hit {
        if x < 0. || y < 0. {
            return Hit::Nothing;
        }
        let in_header = y < self.geo.header_h;
        let in_numbers = x < self.number_w;
        let cx = x - self.number_w + scroll.0;
        let cy = y - self.geo.header_h + scroll.1;
        let col = grid::column_at(&self.offsets, cx).filter(|_| cx < self.cells_width());
        let row = Some((cy / self.geo.row_h).floor() as usize).filter(|r| *r < self.rows);
        match (in_header, in_numbers) {
            (true, true) => Hit::Corner,
            (true, false) => match grid::edge_at(&self.offsets, cx, self.geo.reach) {
                Some(col) => Hit::Edge(col),
                None => col.map_or(Hit::Nothing, Hit::Header),
            },
            (false, true) => row.map_or(Hit::Nothing, Hit::Number),
            (false, false) => match (row, col) {
                (Some(row), Some(col)) => Hit::Cell(Cell { row, col }),
                _ => Hit::Nothing,
            },
        }
    }

    /// The cell nearest `x`, `y`, for a drag that left the cells.
    fn nearest(&self, x: f32, y: f32, scroll: (f32, f32)) -> Option<Cell> {
        if self.rows == 0 {
            return None;
        }
        let cx = (x - self.number_w + scroll.0).max(0.);
        let cy = (y - self.geo.header_h + scroll.1).max(0.);
        Some(Cell {
            row: ((cy / self.geo.row_h).floor() as usize).min(self.rows - 1),
            col: grid::column_at(&self.offsets, cx)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Corner,
    Header(usize),
    /// The right edge of a column's header.
    Edge(usize),
    Number(usize),
    Cell(Cell),
    Nothing,
}

/// What a press started.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// Cells, rows or columns selected as the pointer moves.
    Select,
    /// A column's edge: where the press was and the width it had.
    Resize { col: usize, x: f32, chars: usize },
}

/// A header's two texts in a column `chars` wide: the name first, cut if
/// it must be, then the type where two characters or more of it fit after
/// a space; a sorted column keeps the mark's room at its right.
fn header_texts(name: &str, type_name: &str, chars: usize, sorted: bool) -> (String, String) {
    let room = chars.saturating_sub(if sorted { grid::SORT_MARK_CHARS } else { 0 });
    let name = skin::fit_text(name, room);
    let left = room.saturating_sub(name.chars().count() + 1);
    let type_name = match left >= 2 && !type_name.is_empty() {
        true => skin::fit_text(type_name, left),
        false => String::new(),
    };
    (name, type_name)
}

/// The current cell's value as the detail area's lines: wrapped at `cols`,
/// `max` lines at most, the last ending in `…` when there are more.
fn detail_lines(text: &str, cols: usize, max: usize) -> Vec<String> {
    let mut lines = skin::wrap(text, cols.max(1));
    if lines.len() > max {
        lines.truncate(max);
        if let Some(last) = lines.last_mut() {
            *last = skin::fit_text(&format!("{last}…"), cols.max(1));
            if !last.ends_with('…') {
                last.push('…');
            }
        }
    }
    lines
}

/// The file name offered for an export: the host's name with `.csv`,
/// characters a file name cannot hold replaced.
fn export_file_name(name: &str) -> String {
    let stem: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    match stem.is_empty() {
        true => "result.csv".into(),
        false => format!("{stem}.csv"),
    }
}

/// The tools' keys, bound once for the app: the default chords of the
/// `weep/grid/*` actions (a user's keymap.json may give others).
struct KeysBound;
impl Global for KeysBound {}

fn bind_keys_once(cx: &mut App) {
    if cx.has_global::<KeysBound>() {
        return;
    }
    cx.set_global(KeysBound);
    let c = Some("DataGrid");
    // `secondary-` (Ctrl, Cmd on macOS) is resolved by the host the app runs
    // on, so these chords are parsed with the app at hand.
    let key = |chord: &str, action: Box<dyn gpui::Action>| {
        crate::keymap::key_binding(chord, action, c, cx)
    };
    let keys = [
        key("secondary-c", Box::new(GridCopy)),
        key("secondary-a", Box::new(GridSelectAll)),
        key("shift-space", Box::new(GridSelectRow)),
        key("ctrl-space", Box::new(GridSelectColumn)),
        key("alt-pagedown", Box::new(GridNextPage)),
        key("alt-pageup", Box::new(GridPreviousPage)),
        key("alt-home", Box::new(GridFirstPage)),
        key("alt-end", Box::new(GridLastPage)),
        // Step 7, the grid's editing (an open cell editor's own keys, in
        // its `Input` context, come first).
        key("enter", Box::new(GridEditCell)),
        key("f2", Box::new(GridEditCell)),
        key("secondary-alt-n", Box::new(GridSetNull)),
        key("secondary-alt-d", Box::new(GridSetDefault)),
        key("alt-insert", Box::new(GridAddRow)),
        key("secondary-delete", Box::new(GridDeleteRows)),
        key("secondary-backspace", Box::new(GridDeleteRows)),
        key("secondary-alt-z", Box::new(GridRevert)),
        key("secondary-enter", Box::new(GridSubmit)),
    ];
    cx.bind_keys(keys.into_iter().flatten());
}

/// The editing of a result's grid (step 7): what can be edited, what is
/// pending, the cell editor that is open.
struct Editing {
    /// The table the rows are and how each is known, or why the result is
    /// read-only.
    target: Result<Target, String>,
    changes: Changes,
    editor: Option<CellEditor>,
    /// A line under the grid: why it is read-only (after an attempt to
    /// edit), a typed value refused, how a submit ended; `true` in the error
    /// colour.
    note: Option<(String, bool)>,
    /// The statements the changes become are shown under the grid.
    preview: bool,
    /// A submit is out: nothing changes until it answers.
    submitting: Option<Vec<Statement>>,
}

/// The cell editor in place: the row by its place among the rows as they
/// came, and the result column.
struct CellEditor {
    row: usize,
    col: usize,
    input: Entity<TextInput>,
    /// The text it opened with, where nothing was typed into it: kept
    /// as it is, the cell is not changed (a NULL stays one).
    initial: Option<String>,
    _events: Subscription,
}

/// How a submit's answer reads under the grid.
pub fn submit_words(count: usize, committed: bool) -> String {
    let changes = match count {
        1 => "1 change".to_string(),
        n => format!("{n} changes"),
    };
    match committed {
        true => format!("{changes} submitted and committed"),
        false => format!("{changes} submitted in the open transaction: commit or roll back"),
    }
}

/// A failed submit's words: which statement, the database's words, and
/// what stays applied.
pub fn failure_words(failed: &Failed, statements: &[Statement]) -> String {
    let what = match failed
        .statement
        .and_then(|ix| statements.get(ix).map(|s| (ix, s)))
    {
        Some((ix, statement)) => {
            let verb = match statement.verb {
                Verb::Update => "the update",
                Verb::Insert => "the insert",
                Verb::Delete => "the delete",
            };
            format!("Statement {} ({verb}) failed: ", ix + 1)
        }
        None => "The submit failed: ".to_string(),
    };
    let mut words = format!("{what}{}", failed.error);
    if failed.kept > 0 {
        words.push_str(&format!(
            ". The {} before it stay in the open transaction: roll back before submitting again",
            failed.kept
        ));
    } else {
        words.push_str(". Nothing was written; the changes are still pending");
    }
    words
}

pub struct DataGrid {
    grid: Grid,
    selection: Selection,
    /// The export's file name without `.csv`.
    export_name: String,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    /// The last frame's layout.
    laid: Option<Laid>,
    drag: Option<Drag>,
    /// The pointer is on a column's edge.
    on_edge: bool,
    /// Editing, for a result (none for a CSV file's table, which is
    /// read-only).
    edit: Option<Editing>,
}

impl Focusable for DataGrid {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// The horizontal thumb being dragged: whose, and where it was grabbed.
struct HThumbDrag {
    view: EntityId,
    grab: StdCell<Pixels>,
}

impl DataGrid {
    /// An empty grid, for a host whose first page is still being read.
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::for_result(ResultSet::default(), cx)
    }

    /// The grid on a result's first page.
    pub fn for_result(result: ResultSet, cx: &mut Context<Self>) -> Self {
        bind_keys_once(cx);
        DataGrid {
            grid: Grid::new(result, 0, None),
            selection: Selection::default(),
            export_name: String::new(),
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            laid: None,
            drag: None,
            on_edge: false,
            edit: None,
        }
    }

    /// Shows page `page` (from 0); `total` is the result's row count where
    /// the host knows it. The columns' widths and the sort stay while the
    /// columns are the same; another page starts at its top.
    pub fn set_page(
        &mut self,
        result: ResultSet,
        page: usize,
        total: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let mut grid = Grid::new(result, page, total);
        let same = grid.columns() == self.grid.columns();
        grid.keep_widths(&self.grid);
        if same {
            grid.set_sort(self.grid.sort());
        }
        let offset = self.scroll.offset();
        if page != self.grid.paging.page || !same {
            let x = if same { offset.x } else { px(0.) };
            self.scroll.set_offset(point(x, px(0.)));
            self.selection = Selection::at(Cell {
                row: 0,
                col: if same { self.selection.head.col } else { 0 },
            });
        }
        self.grid = grid;
        self.selection = self
            .selection
            .clamped(self.grid.row_count(), self.grid.column_count());
        self.drag = None;
        // What was pending was the rows that are gone (the host asks first).
        if let Some(edit) = &mut self.edit {
            let had = !edit.changes.is_empty();
            edit.changes.clear();
            edit.editor = None;
            edit.note = None;
            edit.submitting = None;
            if let Ok(target) = &edit.target {
                if let Err(why) = edit::check_rows(target, self.grid.page_rows()) {
                    edit.target = Err(why);
                }
            }
            if had {
                cx.emit(GridEvent::Pending(0));
            }
        }
        cx.notify();
    }

    /// The name an export is offered under, without `.csv`.
    pub fn set_export_name(&mut self, name: impl Into<String>) {
        self.export_name = name.into();
    }

    #[allow(dead_code)] // for a host (the console's result tab)
    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    /// The page shown, from 0.
    pub fn page(&self) -> usize {
        self.grid.paging.page
    }

    fn scrolled(&self) -> (f32, f32) {
        let offset = self.scroll.offset();
        (f32::from(-offset.x).max(0.), f32::from(-offset.y).max(0.))
    }

    fn rect(&self) -> Rect {
        self.selection
            .rect(self.grid.row_count(), self.grid.column_count())
    }

    /// Scrolls the current cell into view.
    fn reveal_head(&mut self) {
        let Some(laid) = &self.laid else { return };
        if self.grid.is_empty() || self.grid.column_count() == 0 {
            return;
        }
        let head = self
            .selection
            .clamped(self.grid.row_count(), self.grid.column_count())
            .head;
        let bounds = self.scroll.bounds();
        let (room_w, room_h) =
            laid.room(f32::from(bounds.size.width), f32::from(bounds.size.height));
        let (sx, sy) = self.scrolled();
        let x = match self.selection.span {
            Span::Rows | Span::All => sx,
            _ => grid::reveal(
                sx,
                room_w,
                laid.offsets[head.col],
                laid.offsets[head.col + 1],
            ),
        };
        let top = head.row as f32 * laid.geo.row_h;
        let y = match self.selection.span {
            Span::Columns | Span::All => sy,
            _ => grid::reveal(sy, room_h, top, top + laid.geo.row_h),
        };
        self.scroll.set_offset(point(px(-x), px(-y)));
    }

    /// Rows a Page Up or Down moves by: what shows, less one.
    fn page_rows(&self) -> usize {
        let Some(laid) = &self.laid else { return 1 };
        let bounds = self.scroll.bounds();
        let (_, room_h) = laid.room(0., f32::from(bounds.size.height));
        ((room_h / laid.geo.row_h).floor() as usize)
            .saturating_sub(1)
            .max(1)
    }

    fn move_by(&mut self, mv: Move, extend: bool, cx: &mut Context<Self>) {
        self.selection =
            self.selection
                .moved(mv, extend, self.grid.row_count(), self.grid.column_count());
        self.reveal_head();
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        if self.edit.as_ref().is_some_and(|e| e.editor.is_some()) {
            return;
        }
        if ks.modifiers.alt || ks.modifiers.platform && !cfg!(target_os = "macos") {
            return;
        }
        // Typing on a cell edits it, the typed text in place of the value.
        let plain = !ks.modifiers.control && !ks.modifiers.platform && !ks.modifiers.function;
        if let (true, Some(typed)) = (plain, ks.key_char.as_ref()) {
            let printable = !typed.is_empty() && typed.chars().all(|c| !c.is_control());
            // Not a space: Shift+Space and Ctrl+Space select.
            if printable && typed != " " && self.edit.is_some() {
                cx.stop_propagation();
                self.start_edit(Some(typed.clone()), window, cx);
                return;
            }
        }
        let jump = ks.modifiers.secondary(cx);
        let page = self.page_rows();
        let mv = match (ks.key.as_str(), jump) {
            ("left", false) => Move::Left,
            ("right", false) => Move::Right,
            ("up", false) => Move::Up,
            ("down", false) => Move::Down,
            ("left", true) | ("home", false) => Move::RowStart,
            ("right", true) | ("end", false) => Move::RowEnd,
            ("up", true) => Move::ColumnStart,
            ("down", true) => Move::ColumnEnd,
            ("home", true) => Move::First,
            ("end", true) => Move::Last,
            ("pageup", false) => Move::PageUp(page),
            ("pagedown", false) => Move::PageDown(page),
            ("escape", false) => {
                // Back to the current cell alone.
                let head = self.selection.head;
                if self.selection != Selection::at(head) {
                    self.selection = Selection::at(head);
                    cx.stop_propagation();
                    cx.notify();
                }
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        self.move_by(mv, ks.modifiers.shift, cx);
    }

    /// The pointer's place in the view.
    fn local(&self, position: Point<Pixels>) -> (f32, f32) {
        let bounds = self.scroll.bounds();
        (
            f32::from(position.x - bounds.origin.x),
            f32::from(position.y - bounds.origin.y),
        )
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.as_ref().is_some_and(|e| e.editor.is_some()) && !self.commit_edit(window, cx) {
            return;
        }
        self.focus_handle.focus(window, cx);
        let Some(laid) = self.laid.clone() else {
            return;
        };
        let (x, y) = self.local(event.position);
        let shift = event.modifiers.shift;
        self.drag = None;
        match laid.hit(x, y, self.scrolled()) {
            Hit::Corner => self.selection = Selection::all(),
            Hit::Edge(col) => {
                if event.click_count >= 2 {
                    self.grid.fit_width(col);
                } else {
                    self.drag = Some(Drag::Resize {
                        col,
                        x,
                        chars: self.grid.widths()[col],
                    });
                }
            }
            Hit::Header(col) => {
                if event.modifiers.secondary(cx) || shift {
                    self.selection = match (shift, self.selection.span) {
                        (true, Span::Columns) => Selection::columns(self.selection.anchor.col, col),
                        _ => Selection::columns(col, col),
                    };
                    self.drag = Some(Drag::Select);
                } else {
                    self.grid.toggle_sort(col);
                }
            }
            Hit::Number(row) => {
                self.selection = match (shift, self.selection.span) {
                    (true, Span::Rows) => Selection::rows(self.selection.anchor.row, row),
                    _ => Selection::rows(row, row),
                };
                self.drag = Some(Drag::Select);
            }
            Hit::Cell(cell) => {
                self.selection = match shift {
                    true => self.selection.extended_to(cell),
                    false => Selection::at(cell),
                };
                if event.click_count >= 2 && !shift && self.edit.is_some() {
                    self.start_edit(None, window, cx);
                } else {
                    self.drag = Some(Drag::Select);
                }
            }
            Hit::Nothing => {}
        }
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(laid) = self.laid.clone() else {
            return;
        };
        let (x, y) = self.local(event.position);
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
        }
        match self.drag {
            Some(Drag::Resize {
                col,
                x: from,
                chars,
            }) => {
                let delta = ((x - from) / laid.geo.char_w).round() as isize;
                let to = grid::resized(chars, delta);
                if self.grid.widths()[col] != to {
                    self.grid.set_width(col, to);
                    cx.notify();
                }
            }
            Some(Drag::Select) => {
                let Some(cell) = laid.nearest(x, y, self.scrolled()) else {
                    return;
                };
                let next = self.selection.extended_to(cell);
                if next != self.selection {
                    self.selection = next;
                    cx.notify();
                }
            }
            None => {
                let on_edge = matches!(laid.hit(x, y, self.scrolled()), Hit::Edge(_));
                if on_edge != self.on_edge {
                    self.on_edge = on_edge;
                    cx.notify();
                }
            }
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            cx.notify();
        }
    }

    fn copy(&mut self, _: &GridCopy, _: &mut Window, cx: &mut Context<Self>) {
        if self.grid.column_count() == 0 {
            return;
        }
        let text = self.grid.copy(&self.selection);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn select_all(&mut self, _: &GridSelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selection = Selection::all();
        cx.notify();
    }

    fn select_row(&mut self, _: &GridSelectRow, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rect().rows;
        if !rows.is_empty() {
            self.selection = Selection::rows(rows.start, rows.end - 1);
            cx.notify();
        }
    }

    fn select_column(&mut self, _: &GridSelectColumn, _: &mut Window, cx: &mut Context<Self>) {
        let cols = match self.grid.is_empty() {
            // An empty result's columns can still be selected, for their names.
            true => self.selection.rect(1, self.grid.column_count()).cols,
            false => self.rect().cols,
        };
        if !cols.is_empty() {
            self.selection = Selection::columns(cols.start, cols.end - 1);
            cx.notify();
        }
    }

    /// `weep/grid/sort`: the current cell's column, as a click on its header.
    fn sort(&mut self, _: &GridSort, _: &mut Window, cx: &mut Context<Self>) {
        if self.grid.column_count() > 0 {
            let col = self.selection.head.col.min(self.grid.column_count() - 1);
            self.grid.toggle_sort(col);
            cx.notify();
        }
    }

    fn request(&mut self, request: PageRequest, cx: &mut Context<Self>) {
        let paging = self.grid.paging;
        let possible = match request {
            PageRequest::First | PageRequest::Previous => paging.has_previous(),
            PageRequest::Next => paging.has_next(),
            // With no total yet the host counts first (the user asked).
            PageRequest::Last => {
                paging.has_next() && paging.last_page().is_none_or(|last| last != paging.page)
            }
            PageRequest::Count => paging.more && paging.total.is_none(),
        };
        if possible && request == PageRequest::Count {
            cx.emit(GridEvent::Page(request));
        } else if possible && self.pending() > 0 {
            cx.emit(GridEvent::DiscardFor(request));
        } else if possible {
            cx.emit(GridEvent::Page(request));
        }
    }

    /// `weep/grid/export-csv`: the selection when it is more than a cell,
    /// else the page.
    fn export(&mut self, _: &GridExportCsv, _: &mut Window, cx: &mut Context<Self>) {
        if self.grid.column_count() == 0 {
            return;
        }
        let rect = self.rect();
        let part =
            (!rect.is_one_cell() || self.selection.span != Span::Cells) && !rect.rows.is_empty();
        let csv = self.grid.export_csv(part.then_some(&self.selection));
        cx.emit(GridEvent::Export {
            csv,
            name: export_file_name(&self.export_name),
        });
    }

    /// What the canvas paints of this frame in `bounds`.
    fn frame(&self, bounds: Bounds<Pixels>, focused: bool, window: &Window, cx: &App) -> Frame {
        let theme = cx.global::<Theme>();
        let m = cx.global::<Metrics>();
        let geo = Geo::current(cx);
        let laid = Laid::of(&self.grid, geo);
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let (room_w, room_h) = laid.room(w, h);
        let (mut sx, mut sy) = self.scrolled();
        if geo.tui {
            // Whole cells (the skin's rule 6).
            sx = (sx / geo.char_w).round() * geo.char_w;
            sy = (sy / geo.row_h).round() * geo.row_h;
        }
        let cols = grid::visible_columns(&laid.offsets, sx, room_w);
        let rows = grid::visible_rows(laid.rows, geo.row_h, sy, room_h);
        let rect = self.rect();
        let head = (!self.grid.is_empty()).then(|| {
            self.selection
                .clamped(self.grid.row_count(), self.grid.column_count())
                .head
        });
        let sort = self.grid.sort();
        let headers = cols
            .clone()
            .map(|col| {
                let (name, type_name) = self.grid.header(col);
                let mark = sort.filter(|(c, _)| *c == col).map(|(_, d)| match d {
                    Direction::Ascending => "↑",
                    Direction::Descending => "↓",
                });
                let (name, type_name) =
                    header_texts(&name, &type_name, self.grid.widths()[col], mark.is_some());
                Header {
                    name,
                    type_name,
                    mark,
                    current: rect.cols.contains(&col) && !rect.rows.is_empty(),
                }
            })
            .collect();
        let numbers = rows
            .clone()
            .map(|row| {
                (
                    self.grid.row_number(row).to_string(),
                    rect.rows.contains(&row),
                )
            })
            .collect();
        let mut changed = Vec::new();
        let cells = cols
            .clone()
            .map(|col| {
                let chars = self.grid.widths()[col];
                rows.clone()
                    .map(|row| {
                        let (shown, edited) = self.shown_cell(row, col);
                        if edited {
                            changed.push(Cell { row, col });
                        }
                        (skin::fit_text(&shown.text, chars), shown.kind)
                    })
                    .collect()
            })
            .collect();
        let states = rows.clone().map(|row| self.marks(row)).collect();
        let editing = self
            .edit
            .as_ref()
            .and_then(|e| e.editor.as_ref())
            .and_then(|e| {
                Some(Cell {
                    row: self.grid.shown_row(e.row)?,
                    col: e.col,
                })
            });
        Frame {
            geo,
            laid,
            sx,
            sy,
            cols,
            rows,
            headers,
            numbers,
            cells,
            changed,
            states,
            editing,
            rect,
            head,
            focused,
            stroke: match geo.tui {
                true => skin::stroke(window, m),
                false => f32::from(crate::theme::device_line(window, m.zoom)),
            },
            font: gpui::font(theme.mono_font.clone()),
            colors: Colors {
                text: theme.editor_text,
                null: theme.text_disabled,
                header: theme.text_secondary,
                header_current: theme.text_primary,
                type_name: theme.text_tertiary,
                number: theme.line_number,
                number_current: theme.line_number_current,
                line: theme.separator,
                selection: match (geo.tui, focused) {
                    (true, _) => theme.list_bg_selected,
                    (false, true) => theme.selection_focused,
                    (false, false) => theme.selection,
                },
                head: match focused {
                    true => theme.border_focused,
                    false => theme.border,
                },
                head_fill: match focused {
                    true => theme.list_bg_focused,
                    false => theme.list_bg_selected,
                },
                changed: theme.diff_modified_bg,
                added: theme.diff_added_bg,
                deleted: theme.diff_deleted_bg,
                number_changed: theme.git_modified_text,
                number_added: theme.git_added_text,
                number_deleted: theme.git_deleted_text,
            },
        }
    }

    /// The horizontal scroll bar under the cells: `scrollbar`'s bar lying
    /// down; in the tui skin half a cell high in whole cells.
    fn hbar(
        &self,
        laid: &Laid,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let geo = laid.geo;
        let bounds = self.scroll.bounds();
        let (room_w, _) = laid.room(f32::from(bounds.size.width), 0.);
        let content = laid.cells_width();
        let (sx, _) = self.scrolled();
        if !geo.tui {
            let (view, handle) = (cx.entity_id(), self.scroll.clone());
            let (theme, m, left) = (theme.clone(), *m, laid.number_w);
            return skin::with_window(move |window, cx| {
                let source = crate::scrollbar::Source::Values {
                    extent: room_w,
                    content,
                    scroll: sx,
                    set: std::rc::Rc::new(move |to, _, cx| {
                        let y = handle.offset().y;
                        handle.set_offset(point(px(-to), y));
                        cx.notify(view);
                    }),
                };
                let thin = m.scrollbar_thumb;
                crate::scrollbar::bar(
                    "grid-hbar",
                    source,
                    gpui::Axis::Horizontal,
                    thin,
                    false,
                    &theme,
                    &m,
                    window,
                    cx,
                )
                .absolute()
                .bottom_0()
                .left(px(left))
                .w(px(room_w))
                .h(px(crate::scrollbar::zone(thin, &m)))
                .into_any_element()
            })
            .into_any_element();
        }
        let min = match geo.tui {
            true => geo.char_w,
            false => m.scrollbar_thumb_min,
        };
        let thumb = grid::thumb(sx, content, room_w, room_w, min);
        let (mut start, mut length) = thumb.unwrap_or((0., 0.));
        if geo.tui {
            start = (start / geo.char_w).round() * geo.char_w;
            length = ((length / geo.char_w).round() * geo.char_w).max(geo.char_w);
        }
        let view = cx.entity_id();
        let handle = self.scroll.clone();
        let thickness = match geo.tui {
            true => skin::floor_to(px(geo.bar_h / 2.), 1.),
            false => px(geo.bar_h),
        };
        div()
            .id("grid-hbar")
            .absolute()
            .bottom_0()
            .left(px(laid.number_w))
            .w(px(room_w))
            .h(px(geo.bar_h))
            .when(thumb.is_none(), |d| d.invisible())
            .on_drag_move(move |e: &DragMoveEvent<HThumbDrag>, _, cx| {
                let drag = e.drag(cx);
                if drag.view != view {
                    return;
                }
                let at = f32::from(e.event.position.x - e.bounds.origin.x - drag.grab.get());
                let to = grid::scroll_of_thumb(at, length, content, room_w, room_w);
                let y = handle.offset().y;
                handle.set_offset(point(px(-to), y));
                cx.notify(view);
            })
            .child(
                div()
                    .id("grid-hthumb")
                    .absolute()
                    .left(px(start))
                    .top(px((geo.bar_h - f32::from(thickness)) / 2.))
                    .w(px(length))
                    .h(thickness)
                    .rounded(thickness / 2.)
                    .bg(theme.scrollbar_thumb)
                    .on_drag(
                        HThumbDrag {
                            view,
                            grab: StdCell::new(px(0.)),
                        },
                        |drag: &HThumbDrag, grab: Point<Pixels>, _, cx| {
                            drag.grab.set(grab.x);
                            cx.new(|_| EmptyView)
                        },
                    ),
            )
            .into_any_element()
    }

    /// The current cell's value under the grid, when its cell does not show
    /// it whole.
    fn detail(&self, geo: Geo, theme: &Theme, m: &Metrics) -> Option<gpui::Div> {
        if self.grid.is_empty() || self.grid.column_count() == 0 {
            return None;
        }
        let head = self
            .selection
            .clamped(self.grid.row_count(), self.grid.column_count())
            .head;
        if !self.grid.is_clipped(head) {
            return None;
        }
        let text = self.grid.full_text(head)?;
        let pad = match geo.tui {
            true => geo.char_w,
            false => GRID_FOOTER_PAD * m.zoom,
        };
        let width = f32::from(self.scroll.bounds().size.width);
        let cols = (((width - 2. * pad) / geo.char_w).floor() as usize).max(8);
        let lines = detail_lines(&text, cols, GRID_DETAIL_LINES);
        if geo.tui {
            return Some(tui_area(
                geo,
                width,
                theme,
                m,
                lines
                    .into_iter()
                    .map(|line| {
                        div()
                            .h(px(geo.row_h))
                            .whitespace_nowrap()
                            .text_color(theme.editor_text)
                            // An empty line keeps its row.
                            .child(SharedString::from(if line.is_empty() {
                                " ".to_string()
                            } else {
                                line
                            }))
                            .into_any_element()
                    })
                    .collect(),
            ));
        }
        Some(
            div()
                .flex_shrink_0()
                .w_full()
                .px(px(pad))
                .when(!geo.tui, |d| d.py(px(pad / 2.)))
                .border_t(px(m.zoom.max(1.)))
                .border_color(theme.separator)
                .text_color(theme.editor_text)
                .overflow_hidden()
                .children(lines.into_iter().map(|line| {
                    div()
                        .h(px(geo.row_h
                            - if geo.tui {
                                0.
                            } else {
                                2. * GRID_ROW_PAD * m.zoom
                            }))
                        .whitespace_nowrap()
                        // An empty line keeps its row.
                        .child(SharedString::from(if line.is_empty() {
                            " ".to_string()
                        } else {
                            line
                        }))
                })),
        )
    }

    /// The paging controls, the rows shown, the sort's note and Export.
    fn footer(&self, geo: Geo, theme: &Theme, m: &Metrics, cx: &Context<Self>) -> gpui::Div {
        let paging = self.grid.paging;
        let entity = cx.entity();
        let button =
            |id: &'static str,
             glyph: &'static str,
             icon_path: &'static str,
             title: &'static str,
             enabled: bool,
             act: fn(&mut DataGrid, &mut Window, &mut Context<DataGrid>)| {
                let entity = entity.clone();
                let color = match enabled {
                    true => theme.icon_secondary,
                    false => theme.text_disabled,
                };
                let hovered = theme.ghost_hovered;
                let base = div()
                    .id(id)
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(color);
                let base = match geo.tui {
                    true => base
                        .h(px(geo.row_h))
                        .w(px(geo.char_w * (glyph.chars().count() + 2) as f32))
                        .child(SharedString::from(glyph)),
                    false => base
                        .size(px(GRID_FOOTER_BUTTON * m.zoom))
                        .rounded(px(m.md_layout_radius))
                        .child(icon(icon_path, m.icon_size, color)),
                };
                base.when(enabled, |d| {
                    d.cursor_pointer().hover(move |s| s.bg(hovered)).on_click(
                        move |_, window, cx| {
                            entity.update(cx, |this, cx| act(this, window, cx));
                        },
                    )
                })
                .tooltip(Tooltip::text(title))
            };
        let label = SharedString::from(paging.label());
        let note = self.grid.sort_note().map(SharedString::from);
        let gap = match geo.tui {
            true => geo.char_w,
            false => GRID_FOOTER_PAD * m.zoom,
        };
        let pages = div()
            .flex()
            .flex_shrink_0()
            .child(button(
                "grid-previous",
                "<",
                "expui/general/chevronLeft",
                "Previous Page",
                paging.has_previous(),
                |this, _, cx| this.request(PageRequest::Previous, cx),
            ))
            .child(button(
                "grid-next",
                ">",
                "expui/general/chevronRight",
                "Next Page",
                paging.has_next(),
                |this, _, cx| this.request(PageRequest::Next, cx),
            ))
            .child(button(
                "grid-last",
                ">|",
                "weep/last-page",
                "Last Page",
                paging.has_next(),
                |this, _, cx| this.request(PageRequest::Last, cx),
            ));
        let count = {
            // `1–500+`: a click counts the rows (the total only on asking).
            let counts = paging.more && paging.total.is_none();
            let entity = entity.clone();
            div()
                .id("grid-count")
                .flex_shrink_0()
                .child(label)
                .when(counts, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.text_color(theme.text_primary))
                        .on_click(move |_, _, cx| {
                            entity.update(cx, |this, cx| this.request(PageRequest::Count, cx))
                        })
                        .tooltip(Tooltip::text("Count Rows"))
                })
        };
        let note = note.map(|note| {
            div()
                .flex_shrink_0()
                .text_color(theme.text_tertiary)
                .child(note)
        });
        let edit = self.edit_buttons(geo, theme, m, cx);
        let export = button(
            "grid-export",
            "export",
            "expui/general/export",
            "Export to CSV...",
            self.grid.column_count() > 0,
            |this, window, cx| this.export(&GridExportCsv, window, cx),
        );
        if geo.tui {
            // Two groups on whole rows: the paging at the left, the edits
            // and Export at the right; a footer too narrow for both on
            // one row puts the right group on a row of its own.
            return div()
                .flex_shrink_0()
                .w_full()
                .flex()
                .flex_wrap()
                .gap_x(px(gap))
                .text_color(theme.text_secondary)
                .whitespace_nowrap()
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .h(px(geo.row_h))
                        .items_center()
                        .gap_x(px(gap))
                        .child(pages)
                        .child(count)
                        .children(note),
                )
                .child(
                    div()
                        .ml_auto()
                        .flex()
                        .flex_shrink_0()
                        .h(px(geo.row_h))
                        .items_center()
                        .children(edit)
                        .child(export),
                );
        }
        div()
            .flex_shrink_0()
            .w_full()
            .h(px(GRID_FOOTER_HEIGHT * m.zoom))
            .px(px(GRID_FOOTER_PAD * m.zoom / 2.))
            .flex()
            .items_center()
            .gap(px(gap))
            .border_t(px(m.zoom.max(1.)))
            .border_color(theme.separator)
            .text_color(theme.text_secondary)
            .whitespace_nowrap()
            .overflow_hidden()
            .child(pages)
            .child(count)
            .children(note)
            .child(div().flex_1())
            .children(edit)
            .child(export)
    }
}

// ---- editing (step 7) ---------------------------------------------------------------

impl DataGrid {
    /// Makes the grid a result's that edits: `target` is the table its rows
    /// are, or why it is read-only (`weep_db::edit::target`). Pending
    /// changes stay while the target is the same table's.
    pub fn set_target(&mut self, target: Result<Target, String>, cx: &mut Context<Self>) {
        let target = target.and_then(|t| {
            edit::check_rows(&t, self.grid.page_rows())?;
            Ok(t)
        });
        match &mut self.edit {
            Some(edit) => {
                let same = matches!((&edit.target, &target), (Ok(a), Ok(b)) if a == b);
                if !same && !edit.changes.is_empty() {
                    self.grid.remove_added_rows();
                    edit.changes.clear();
                    edit.editor = None;
                    cx.emit(GridEvent::Pending(0));
                }
                edit.target = target;
            }
            None => {
                self.edit = Some(Editing {
                    target,
                    changes: Changes::default(),
                    editor: None,
                    note: None,
                    preview: false,
                    submitting: None,
                })
            }
        }
        cx.notify();
    }

    /// Changes pending: the statements they become.
    pub fn pending(&self) -> usize {
        self.edit.as_ref().map_or(0, |e| e.changes.count())
    }

    /// Drops every pending change (the host asked).
    pub fn discard_changes(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.edit else { return };
        let had = !edit.changes.is_empty();
        edit.changes.clear();
        edit.editor = None;
        edit.submitting = None;
        self.grid.remove_added_rows();
        self.selection = self
            .selection
            .clamped(self.grid.row_count(), self.grid.column_count());
        if had {
            cx.emit(GridEvent::Pending(0));
        }
        cx.notify();
    }

    /// The changes dropped, then the page asked for (the host's answer to
    /// [`GridEvent::DiscardFor`]).
    pub fn discard_and_page(&mut self, request: PageRequest, cx: &mut Context<Self>) {
        self.discard_changes(cx);
        self.request(request, cx);
    }

    /// The submit could not be sent (no connection): the words, the
    /// changes still pending.
    pub fn not_submitted(&mut self, words: impl Into<String>, cx: &mut Context<Self>) {
        if let Some(edit) = &mut self.edit {
            edit.submitting = None;
            edit.note = Some((words.into(), true));
            cx.notify();
        }
    }

    /// A submit's answer: the rows the database now holds in place of the
    /// changes, or the failure's words with the changes still pending.
    pub fn applied(&mut self, result: Result<Applied, Failed>, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.edit else { return };
        let Some(statements) = edit.submitting.take() else {
            return;
        };
        match result {
            Err(failed) => {
                edit.note = Some((failure_words(&failed, &statements), true));
            }
            Ok(applied) => {
                for (statement, row) in statements.iter().zip(&applied.rows) {
                    if let Some(values) = row {
                        self.grid
                            .set_row(statement.row, &statement.returns, values.clone());
                    }
                }
                self.grid.keep_added_rows();
                let mut deleted: Vec<usize> = statements
                    .iter()
                    .filter(|s| s.verb == Verb::Delete)
                    .map(|s| s.row)
                    .collect();
                deleted.sort_unstable_by(|a, b| b.cmp(a));
                for row in deleted {
                    self.grid.delete_row(row);
                }
                edit.changes.clear();
                edit.preview = false;
                edit.note = Some((submit_words(statements.len(), applied.committed), false));
                self.selection = self
                    .selection
                    .clamped(self.grid.row_count(), self.grid.column_count());
                cx.emit(GridEvent::Pending(0));
            }
        }
        cx.notify();
    }

    /// The statements of the submit that is out.
    pub fn submitting_statements(&self) -> Vec<Statement> {
        self.edit
            .as_ref()
            .and_then(|e| e.submitting.clone())
            .unwrap_or_default()
    }

    /// The statements the pending changes become.
    pub fn statements(&self) -> Vec<Statement> {
        let Some(Editing {
            target: Ok(target),
            changes,
            ..
        }) = &self.edit
        else {
            return Vec::new();
        };
        let rows = self.grid.source_rows();
        edit::statements(target, changes, |row| rows.get(row).map(Vec::as_slice))
    }

    fn pending_changed(&mut self, before: usize, cx: &mut Context<Self>) {
        let now = self.pending();
        if now != before {
            cx.emit(GridEvent::Pending(now));
        }
        cx.notify();
    }

    /// Why the cell cannot be edited, where it cannot; `None` also for a
    /// grid that never edits.
    fn refusal(&self, row: usize, col: usize) -> Option<String> {
        let edit = self.edit.as_ref()?;
        let target = match &edit.target {
            Ok(target) => target,
            Err(why) => return Some(format!("Read-only: {why}")),
        };
        if edit.submitting.is_some() {
            return Some("A submit is running".into());
        }
        if edit.changes.row(row) == RowState::Deleted {
            return Some("The row is to be deleted: revert it to edit it".into());
        }
        target.why_not(col).map(|why| format!("Read-only: {why}"))
    }

    /// Says why nothing was edited, under the grid.
    fn refuse(&mut self, why: String, cx: &mut Context<Self>) {
        if let Some(edit) = &mut self.edit {
            edit.note = Some((why, false));
            cx.notify();
        }
    }

    /// The current cell, by its row's place among the rows as they came.
    fn head_source(&self) -> Option<(usize, usize)> {
        if self.grid.is_empty() || self.grid.column_count() == 0 {
            return None;
        }
        let head = self
            .selection
            .clamped(self.grid.row_count(), self.grid.column_count())
            .head;
        Some((self.grid.source_row(head.row)?, head.col))
    }

    /// What the cell holds now: its pending value, else the one loaded.
    fn current_value(&self, row: usize, col: usize) -> Option<NewValue> {
        let edit = self.edit.as_ref()?;
        if let Some(value) = edit.changes.cell(row, col) {
            return Some(value.clone());
        }
        let loaded = self.grid.source_rows().get(row)?.get(col)?.clone();
        match edit.changes.row(row) {
            RowState::Inserted => Some(NewValue::Default),
            _ => Some(NewValue::Value(loaded)),
        }
    }

    /// Opens the cell editor on the current cell; `typed` replaces the
    /// value (typing on a cell), else the value is there selected.
    fn start_edit(&mut self, typed: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.is_none() {
            return;
        }
        let Some((row, col)) = self.head_source() else {
            return;
        };
        if let Some(why) = self.refusal(row, col) {
            self.refuse(why, cx);
            return;
        }
        let text = match self.current_value(row, col) {
            Some(NewValue::Value(Value::Null)) | Some(NewValue::Default) | None => String::new(),
            Some(NewValue::Value(value)) => value.to_string(),
        };
        if typed.is_none() && text.contains(['\n', '\r']) {
            self.refuse(
                "A value over several lines is not edited in place: WEEP keeps its line ends"
                    .into(),
                cx,
            );
            return;
        }
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx);
            match &typed {
                Some(typed) => input.set_text_at_end(typed, cx),
                None => {
                    input.set_text(&text, cx);
                    input.select_all(cx);
                }
            }
            input
        });
        let events =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Submit { .. } => {
                        this.commit_edit(window, cx);
                    }
                    InputEvent::Tab { shift } => {
                        if this.commit_edit(window, cx) {
                            let mv = if *shift { Move::Left } else { Move::Right };
                            this.move_by(mv, false, cx);
                        }
                    }
                    InputEvent::Cancel => this.close_edit(window, cx),
                    InputEvent::Changed => {}
                },
            );
        input.read(cx).focus_handle(cx).focus(window, cx);
        if let Some(edit) = &mut self.edit {
            edit.note = None;
            edit.editor = Some(CellEditor {
                row,
                col,
                input,
                initial: typed.is_none().then_some(text),
                _events: events,
            });
        }
        self.reveal_head();
        cx.notify();
    }

    fn close_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = &mut self.edit {
            if edit.editor.take().is_some() {
                // The words of a value it refused go with it.
                edit.note = None;
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
        }
    }

    /// Takes the editor's text as the cell's value, checked by the
    /// column's type. False, with the words why, where it is refused (the
    /// editor stays open).
    fn commit_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let before = self.pending();
        let Some(edit) = &mut self.edit else {
            return true;
        };
        let Some(editor) = &edit.editor else {
            return true;
        };
        let (row, col) = (editor.row, editor.col);
        let text = editor.input.read(cx).text().to_string();
        if editor.initial.as_ref() == Some(&text) {
            edit.editor = None;
            self.focus_handle.focus(window, cx);
            cx.notify();
            return true;
        }
        let Ok(target) = &edit.target else {
            return true;
        };
        let Some(Some(column)) = target.columns.get(col) else {
            return true;
        };
        let loaded = self
            .grid
            .source_rows()
            .get(row)
            .and_then(|r| r.get(col))
            .cloned()
            .unwrap_or(Value::Null);
        match edit::parse(&text, column, &loaded, &target.driver) {
            Ok(value) => {
                edit.changes.set(row, col, NewValue::Value(value), &loaded);
                edit.editor = None;
                edit.note = None;
                self.focus_handle.focus(window, cx);
                self.pending_changed(before, cx);
                true
            }
            Err(words) => {
                edit.note = Some((words, true));
                cx.notify();
                false
            }
        }
    }

    /// The selection's cells, by their rows' places, that can be edited.
    fn selected_cells(&self) -> Vec<(usize, usize)> {
        let rect = self.rect();
        let mut cells = Vec::new();
        for shown in rect.rows.clone() {
            let Some(row) = self.grid.source_row(shown) else {
                continue;
            };
            for col in rect.cols.clone() {
                if self.refusal(row, col).is_none() {
                    cells.push((row, col));
                }
            }
        }
        cells
    }

    /// `weep/grid/set-null` and `weep/grid/set-default`: every editable
    /// cell of the selection.
    fn set_all(&mut self, value: NewValue, cx: &mut Context<Self>) {
        if self.edit.is_none() {
            return;
        }
        let cells = self.selected_cells();
        if cells.is_empty() {
            if let Some((row, col)) = self.head_source() {
                if let Some(why) = self.refusal(row, col) {
                    self.refuse(why, cx);
                }
            }
            return;
        }
        let before = self.pending();
        let rows = self.grid.source_rows().to_vec();
        if let Some(edit) = &mut self.edit {
            for (row, col) in cells {
                let loaded = rows
                    .get(row)
                    .and_then(|r| r.get(col))
                    .cloned()
                    .unwrap_or(Value::Null);
                edit.changes.set(row, col, value.clone(), &loaded);
            }
        }
        self.pending_changed(before, cx);
    }

    fn set_null(&mut self, _: &GridSetNull, _: &mut Window, cx: &mut Context<Self>) {
        self.set_all(NewValue::Value(Value::Null), cx);
    }

    fn set_default(&mut self, _: &GridSetDefault, _: &mut Window, cx: &mut Context<Self>) {
        self.set_all(NewValue::Default, cx);
    }

    fn edit_cell(&mut self, _: &GridEditCell, window: &mut Window, cx: &mut Context<Self>) {
        self.start_edit(None, window, cx);
    }

    /// Why the grid takes no row, where it does not.
    fn rows_refused(&self) -> Option<String> {
        let edit = self.edit.as_ref()?;
        match &edit.target {
            Err(why) => Some(format!("Read-only: {why}")),
            Ok(_) if edit.submitting.is_some() => Some("A submit is running".into()),
            Ok(_) => None,
        }
    }

    /// `weep/grid/add-row`: a row after the others, every cell its
    /// column's default until it is edited.
    fn add_row(&mut self, _: &GridAddRow, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.is_none() {
            return;
        }
        if let Some(why) = self.rows_refused() {
            self.refuse(why, cx);
            return;
        }
        let before = self.pending();
        let row = self.grid.push_row(Vec::new());
        if let Some(edit) = &mut self.edit {
            edit.changes.insert(row);
        }
        let col = match &self.edit {
            Some(Editing { target: Ok(t), .. }) => {
                (0..t.columns.len()).find(|c| t.editable(*c)).unwrap_or(0)
            }
            _ => 0,
        };
        if let Some(shown) = self.grid.shown_row(row) {
            self.selection = Selection::at(Cell { row: shown, col });
        }
        self.pending_changed(before, cx);
        self.reveal_head();
        let _ = window;
    }

    /// `weep/grid/delete-rows`: the selection's rows, deleted on submit (an
    /// added row goes at once).
    fn delete_rows(&mut self, _: &GridDeleteRows, _: &mut Window, cx: &mut Context<Self>) {
        if self.edit.is_none() {
            return;
        }
        if let Some(why) = self.rows_refused() {
            self.refuse(why, cx);
            return;
        }
        let before = self.pending();
        let mut rows: Vec<usize> = self
            .rect()
            .rows
            .filter_map(|shown| self.grid.source_row(shown))
            .collect();
        rows.sort_unstable_by(|a, b| b.cmp(a));
        for row in rows {
            let gone = self.edit.as_mut().is_some_and(|e| e.changes.delete(row));
            if gone {
                self.grid.remove_row(row);
            }
        }
        self.selection = self
            .selection
            .clamped(self.grid.row_count(), self.grid.column_count());
        self.pending_changed(before, cx);
    }

    /// `weep/grid/revert`: the selection's cells back as loaded; a row
    /// added or deleted among them, whole.
    fn revert(&mut self, _: &GridRevert, _: &mut Window, cx: &mut Context<Self>) {
        if self.edit.is_none() {
            return;
        }
        let before = self.pending();
        let rect = self.rect();
        let whole = matches!(self.selection.span, Span::Rows | Span::All);
        let mut rows: Vec<usize> = rect
            .rows
            .clone()
            .filter_map(|shown| self.grid.source_row(shown))
            .collect();
        rows.sort_unstable_by(|a, b| b.cmp(a));
        for row in rows {
            let Some(edit) = &mut self.edit else { break };
            let state = edit.changes.row(row);
            if whole || matches!(state, RowState::Inserted | RowState::Deleted) {
                if edit.changes.revert_row(row) {
                    self.grid.remove_row(row);
                }
            } else {
                for col in rect.cols.clone() {
                    edit.changes.revert_cell(row, col);
                }
            }
        }
        self.selection = self
            .selection
            .clamped(self.grid.row_count(), self.grid.column_count());
        self.pending_changed(before, cx);
    }

    fn revert_all(&mut self, _: &GridRevertAll, _: &mut Window, cx: &mut Context<Self>) {
        self.discard_changes(cx);
    }

    /// `weep/grid/submit`: the statements go to the host to run.
    fn submit(&mut self, _: &GridSubmit, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.as_ref().is_some_and(|e| e.editor.is_some()) && !self.commit_edit(window, cx) {
            return;
        }
        let statements = self.statements();
        let Some(edit) = &mut self.edit else { return };
        if statements.is_empty() || edit.submitting.is_some() {
            return;
        }
        edit.submitting = Some(statements.clone());
        edit.note = None;
        cx.emit(GridEvent::Submit(statements));
        cx.notify();
    }

    fn preview(&mut self, _: &GridPreview, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = &mut self.edit {
            if edit.target.is_ok() {
                edit.preview = !edit.preview;
                cx.notify();
            }
        }
    }

    /// The marks of a row in view: its state, and per column whether the
    /// cell has a pending value.
    fn marks(&self, row: usize) -> RowState {
        match &self.edit {
            Some(edit) => match self.grid.source_row(row) {
                Some(src) => edit.changes.row(src),
                None => RowState::Kept,
            },
            None => RowState::Kept,
        }
    }

    /// What a cell in view shows: its pending value where it has one.
    fn shown_cell(&self, row: usize, col: usize) -> (grid::CellText, bool) {
        let loaded = || {
            self.grid
                .text(Cell { row, col })
                .unwrap_or_else(|| grid::cell_text(&Value::Null))
        };
        let Some(edit) = &self.edit else {
            return (loaded(), false);
        };
        let Some(src) = self.grid.source_row(row) else {
            return (loaded(), false);
        };
        let default = || grid::CellText {
            text: "DEFAULT".into(),
            kind: Kind::Null,
            whole: true,
        };
        match edit.changes.cell(src, col) {
            Some(NewValue::Value(value)) => (grid::cell_text(value), true),
            Some(NewValue::Default) => (default(), true),
            None if edit.changes.row(src) == RowState::Inserted => match &edit.target {
                Ok(t) if t.editable(col) => (default(), false),
                _ => (
                    grid::CellText {
                        text: String::new(),
                        kind: Kind::Text,
                        whole: true,
                    },
                    false,
                ),
            },
            None => (loaded(), false),
        }
    }

    /// Where the cell editor goes, from the view's top left, and its size.
    fn editor_bounds(&self, laid: &Laid) -> Option<(f32, f32, f32, f32)> {
        let editor = self.edit.as_ref()?.editor.as_ref()?;
        let shown = self.grid.shown_row(editor.row)?;
        let (sx, sy) = self.scrolled();
        let x = laid.number_w + laid.offsets.get(editor.col).copied()? - sx;
        let w = laid.offsets.get(editor.col + 1).copied()? - laid.offsets[editor.col];
        let y = laid.geo.header_h + shown as f32 * laid.geo.row_h - sy;
        Some((x, y, w, laid.geo.row_h))
    }
}

impl DataGrid {
    /// The editing's part of the footer: the count of pending changes, Add
    /// Row, Delete Rows, Revert, the preview and Submit; for a read-only
    /// result a lock whose tooltip says why.
    fn edit_buttons(
        &self,
        geo: Geo,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let Some(edit) = &self.edit else {
            return Vec::new();
        };
        let entity = cx.entity();
        let tui = geo.tui;
        let icon_button =
            |id: &'static str,
             glyph: &'static str,
             path: &'static str,
             title: &'static str,
             enabled: bool,
             on: bool,
             act: fn(&mut DataGrid, &mut Window, &mut Context<DataGrid>)| {
                let entity = entity.clone();
                let color = match (enabled, on) {
                    (false, _) => theme.text_disabled,
                    (true, true) => theme.icon_primary,
                    (true, false) => theme.icon_secondary,
                };
                let hovered = theme.ghost_hovered;
                let base = div()
                    .id(id)
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(color);
                let base = match tui {
                    // A cell either side, as the paging buttons have, so the
                    // word stays on the grid; a toggle that is on is filled.
                    true => base
                        .h(px(geo.row_h))
                        .w(px(geo.char_w * (glyph.chars().count() + 2) as f32))
                        .when(on && enabled, |d| {
                            d.bg(theme.toggle_on_bg).text_color(theme.toggle_on_text)
                        })
                        .child(SharedString::from(glyph)),
                    false => base
                        .size(px(GRID_FOOTER_BUTTON * m.zoom))
                        .rounded(px(m.md_layout_radius))
                        .when(on, |d| d.bg(theme.ghost_hovered))
                        .child(icon(path, m.icon_size, color)),
                };
                base.when(enabled, |d| {
                    d.cursor_pointer().hover(move |s| s.bg(hovered)).on_click(
                        move |_, window, cx| {
                            entity.update(cx, |this, cx| act(this, window, cx));
                        },
                    )
                })
                .tooltip(Tooltip::text(title))
                .into_any_element()
            };
        let target = match &edit.target {
            Ok(target) => target,
            Err(why) => {
                let why = SharedString::from(format!("Read-only: {why}"));
                let lock = div()
                    .id("grid-read-only")
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.text_tertiary)
                    .tooltip(Tooltip::text(why));
                let lock = match tui {
                    true => lock.h(px(geo.row_h)).child("read-only"),
                    false => lock.size(px(GRID_FOOTER_BUTTON * m.zoom)).child(icon(
                        "expui/general/locked",
                        m.icon_size,
                        theme.icon_secondary,
                    )),
                };
                return vec![lock.into_any_element()];
            }
        };
        let _ = target;
        let pending = edit.changes.count();
        let busy = edit.submitting.is_some();
        let mut out = Vec::new();
        if pending > 0 || busy {
            let words = match (busy, pending) {
                (true, _) => "submitting…".to_string(),
                (false, 1) => "1 change".to_string(),
                (false, n) => format!("{n} changes"),
            };
            out.push(
                div()
                    .flex_shrink_0()
                    .text_color(theme.git_modified_text)
                    .child(SharedString::from(words))
                    .into_any_element(),
            );
        }
        out.push(icon_button(
            "grid-add-row",
            "+row",
            "expui/general/add",
            "Add Row (Alt+Insert)",
            !busy,
            false,
            |this, window, cx| this.add_row(&GridAddRow, window, cx),
        ));
        out.push(icon_button(
            "grid-delete-rows",
            "-row",
            "expui/general/delete",
            "Delete Rows",
            !busy && !self.grid.is_empty(),
            false,
            |this, window, cx| this.delete_rows(&GridDeleteRows, window, cx),
        ));
        out.push(icon_button(
            "grid-revert-all",
            "revert",
            "expui/general/undo",
            "Revert All Changes",
            !busy && pending > 0,
            false,
            |this, window, cx| this.revert_all(&GridRevertAll, window, cx),
        ));
        out.push(icon_button(
            "grid-preview",
            "sql",
            "expui/general/show",
            "Preview the Statements",
            pending > 0,
            edit.preview,
            |this, window, cx| this.preview(&GridPreview, window, cx),
        ));
        let enabled = pending > 0 && !busy;
        if tui {
            // The skin's button, `[ Submit ]`, filled while there is
            // something to submit.
            let cell = skin::Cell {
                w: geo.char_w,
                h: geo.row_h,
                font_size: geo.font_size,
            };
            let submit = skin::button("grid-submit", "Submit", enabled, theme, cell)
                .tooltip(Tooltip::text("Submit the Changes (Ctrl+Enter)"));
            let submit = match enabled {
                true => {
                    let entity = entity.clone();
                    submit.on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| this.submit(&GridSubmit, window, cx));
                    })
                }
                false => submit
                    .cursor_default()
                    .text_color(theme.text_disabled)
                    .hover(|s| s),
            };
            // A blank cell keeps it apart from a filled preview toggle.
            out.push(div().w(px(geo.char_w)).flex_shrink_0().into_any_element());
            out.push(submit.into_any_element());
            return out;
        }
        let hovered = theme.ghost_hovered;
        let submit = div()
            .id("grid-submit")
            .flex_shrink_0()
            .flex()
            .items_center()
            .whitespace_nowrap()
            .text_color(match enabled {
                true => theme.text_primary,
                false => theme.text_disabled,
            })
            .tooltip(Tooltip::text("Submit the Changes (Ctrl+Enter)"))
            .when(!tui, |d| {
                d.h(px(GRID_FOOTER_BUTTON * m.zoom))
                    .px(px(GRID_FOOTER_PAD * m.zoom))
                    .rounded(px(m.md_layout_radius))
                    .border(px(m.zoom.max(1.)))
                    .border_color(match enabled {
                        true => theme.border_focused,
                        false => theme.separator,
                    })
            })
            .child(match tui {
                true => "[Submit]",
                false => "Submit",
            })
            .when(enabled, |d| {
                let entity = entity.clone();
                d.cursor_pointer()
                    .hover(move |s| s.bg(hovered))
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| this.submit(&GridSubmit, window, cx));
                    })
            });
        out.push(submit.into_any_element());
        out
    }

    /// The line under the grid that says why something was not done or
    /// how a submit ended, and the preview of the statements.
    fn edit_area(&self, geo: Geo, theme: &Theme, m: &Metrics) -> Option<gpui::Div> {
        let edit = self.edit.as_ref()?;
        let preview = match edit.preview && edit.target.is_ok() {
            true => self.statements(),
            false => Vec::new(),
        };
        if edit.note.is_none() && preview.is_empty() {
            return None;
        }
        let pad = match geo.tui {
            true => geo.char_w,
            false => GRID_FOOTER_PAD * m.zoom,
        };
        let line_h = match geo.tui {
            true => geo.row_h,
            false => geo.row_h - 2. * GRID_ROW_PAD * m.zoom,
        };
        let width = f32::from(self.scroll.bounds().size.width);
        let cols = (((width - 2. * pad) / geo.char_w).floor() as usize).max(8);
        let mut lines: Vec<gpui::AnyElement> = Vec::new();
        if let Some((words, bad)) = &edit.note {
            let color = match bad {
                true => theme.text_dangerous,
                false => theme.text_secondary,
            };
            for line in detail_lines(words, cols, 3) {
                lines.push(
                    div()
                        .h(px(line_h))
                        .whitespace_nowrap()
                        .text_color(color)
                        .child(SharedString::from(line))
                        .into_any_element(),
                );
            }
        }
        let shown: Vec<String> = preview.iter().map(|s| format!("{};", s.sql)).collect();
        let mut rows = Vec::new();
        for text in &shown {
            rows.extend(skin::wrap(text, cols.max(1)));
        }
        if !rows.is_empty() {
            let more = rows.len() > GRID_PREVIEW_LINES;
            let height = rows.len().min(GRID_PREVIEW_LINES) as f32 * line_h;
            lines.push(
                div()
                    .id("grid-preview-lines")
                    .h(px(height))
                    .when(more, |d| d.overflow_y_scroll())
                    .text_color(theme.editor_text)
                    .children(rows.into_iter().map(|row| {
                        div()
                            .h(px(line_h))
                            .whitespace_nowrap()
                            .child(SharedString::from(if row.is_empty() {
                                " ".into()
                            } else {
                                row
                            }))
                    }))
                    .into_any_element(),
            );
        }
        if geo.tui {
            return Some(tui_area(geo, width, theme, m, lines));
        }
        Some(
            div()
                .flex_shrink_0()
                .w_full()
                .px(px(pad))
                .when(!geo.tui, |d| d.py(px(pad / 2.)))
                .border_t(px(m.zoom.max(1.)))
                .border_color(theme.separator)
                .overflow_hidden()
                .children(lines),
        )
    }

    /// The cell editor over its cell.
    fn editor_overlay(&self, laid: &Laid, theme: &Theme, m: &Metrics) -> Option<gpui::AnyElement> {
        let editor = self.edit.as_ref()?.editor.as_ref()?;
        let (x, y, w, h) = self.editor_bounds(laid)?;
        let geo = laid.geo;
        Some(
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w))
                .h(px(h))
                .flex()
                .items_center()
                .px(px(match geo.tui {
                    // The input's own `›` takes the column's first cell, so
                    // its text sits where the cell's text was.
                    true => 0.,
                    false => geo.pad_l - m.zoom.max(1.),
                }))
                .bg(theme.input_bg)
                .when(!geo.tui, |d| {
                    d.border(px(m.zoom.max(1.)))
                        .border_color(theme.input_focus_border)
                })
                .overflow_hidden()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(editor.input.clone()),
                )
                .into_any_element(),
        )
    }
}

/// An area under the grid in the tui skin (the cut cell's value, the edit's
/// words and preview): a rule through the centre of its first row, as the
/// run tool parts its command line from the output, then its rows a cell
/// in; no border on a row's edge, so the rows under it stay on the grid.
fn tui_area(
    geo: Geo,
    width: f32,
    theme: &Theme,
    m: &Metrics,
    lines: Vec<gpui::AnyElement>,
) -> gpui::Div {
    let cell = skin::Cell {
        w: geo.char_w,
        h: geo.row_h,
        font_size: geo.font_size,
    };
    let cols = (width / geo.char_w).floor().max(0.) as usize;
    div()
        .flex_shrink_0()
        .w_full()
        .overflow_hidden()
        .child(skin::rule(cell, cols, theme.separator, *m))
        .child(div().px(px(geo.char_w)).children(lines))
}

struct Header {
    name: String,
    type_name: String,
    mark: Option<&'static str>,
    /// The selection has cells in the column.
    current: bool,
}

struct Colors {
    text: Hsla,
    null: Hsla,
    header: Hsla,
    header_current: Hsla,
    type_name: Hsla,
    number: Hsla,
    number_current: Hsla,
    line: Hsla,
    selection: Hsla,
    /// The current cell's frame (Fleet skin) and fill (tui skin).
    head: Hsla,
    head_fill: Hsla,
    /// Step 7's marks: a cell with a pending value, a row added, a row to
    /// be deleted; the row numbers' colours for each.
    changed: Hsla,
    added: Hsla,
    deleted: Hsla,
    number_changed: Hsla,
    number_added: Hsla,
    number_deleted: Hsla,
}

/// One frame's cells in view, owned so the canvas can paint them.
struct Frame {
    geo: Geo,
    laid: Laid,
    sx: f32,
    sy: f32,
    cols: Range<usize>,
    rows: Range<usize>,
    headers: Vec<Header>,
    /// A row's number, and whether the selection has cells in the row.
    numbers: Vec<(String, bool)>,
    /// Per column in view, its cells in view.
    cells: Vec<Vec<(String, Kind)>>,
    /// The cells in view with a pending value.
    changed: Vec<Cell>,
    /// The rows in view's states among the pending changes.
    states: Vec<RowState>,
    /// The cell the editor is open on: its text is the editor's.
    editing: Option<Cell>,
    rect: Rect,
    head: Option<Cell>,
    focused: bool,
    stroke: f32,
    font: Font,
    colors: Colors,
}

impl Frame {
    fn text(&self, text: &str, color: Hsla, window: &mut Window) -> gpui::ShapedLine {
        self.struck(text, color, false, window)
    }

    /// A text, struck through for a row to be deleted.
    fn struck(
        &self,
        text: &str,
        color: Hsla,
        struck: bool,
        window: &mut Window,
    ) -> gpui::ShapedLine {
        let run = TextRun {
            len: text.len(),
            font: self.font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: struck.then(|| StrikethroughStyle {
                thickness: px(self.stroke.max(1.)),
                color: Some(color),
            }),
        };
        window.text_system().shape_line(
            SharedString::from(text.to_string()),
            px(self.geo.font_size),
            &[run],
            None,
        )
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let geo = self.geo;
        let (left, top) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let cells_x = left + self.laid.number_w;
        let cells_y = top + geo.header_h;
        let (room_w, room_h) = self.laid.room(w, h);
        let col_x = |col: usize| cells_x + self.laid.offsets[col] - self.sx;
        let row_y = |row: usize| cells_y + row as f32 * geo.row_h - self.sy;
        let area = |x: f32, y: f32, w: f32, h: f32| {
            Bounds::new(point(px(x), px(y)), size(px(w.max(0.)), px(h.max(0.))))
        };
        let cells_area = area(cells_x, cells_y, room_w, room_h);
        let rows_bottom = (cells_y + self.laid.cells_height() - self.sy).min(cells_y + room_h);
        // Where the line at a column's right is: the edge in the Fleet
        // skin, the centre of its last cell in the tui skin.
        let line_x = |col: usize| {
            let right = col_x(col + 1);
            match geo.tui {
                true => skin::snap(window, right - geo.char_w / 2.) - self.stroke / 2.,
                false => right - self.stroke,
            }
        };
        let lines: Vec<f32> = self.cols.clone().map(line_x).collect();

        // The pending changes' marks, under the selection.
        window.with_content_mask(Some(ContentMask { bounds: cells_area }), |window| {
            let across = self.laid.cells_width() - self.sx;
            for (jx, row) in self.rows.clone().enumerate() {
                let fill = match self.states[jx] {
                    RowState::Inserted => self.colors.added,
                    RowState::Deleted => self.colors.deleted,
                    _ => continue,
                };
                window.paint_quad(gpui::fill(
                    area(cells_x, row_y(row), across, geo.row_h),
                    fill,
                ));
            }
            for cell in &self.changed {
                let jx = cell.row - self.rows.start;
                if self.states[jx] == RowState::Inserted {
                    continue;
                }
                let width = self.laid.offsets[cell.col + 1] - self.laid.offsets[cell.col];
                window.paint_quad(gpui::fill(
                    area(col_x(cell.col), row_y(cell.row), width, geo.row_h),
                    self.colors.changed,
                ));
            }
        });

        // The selection and the current cell, under the text.
        window.with_content_mask(Some(ContentMask { bounds: cells_area }), |window| {
            let one = self.rect.is_one_cell();
            if !self.rect.rows.is_empty() && (!one || geo.tui) {
                let x0 = col_x(self.rect.cols.start);
                let x1 = cells_x + self.laid.offsets[self.rect.cols.end] - self.sx;
                let y0 = row_y(self.rect.rows.start);
                let y1 = row_y(self.rect.rows.end);
                window.paint_quad(gpui::fill(
                    area(x0, y0, x1 - x0, y1 - y0),
                    self.colors.selection,
                ));
            }
            if let Some(head) = self.head {
                let cell = area(
                    col_x(head.col),
                    row_y(head.row),
                    self.laid.offsets[head.col + 1] - self.laid.offsets[head.col],
                    geo.row_h,
                );
                if geo.tui {
                    window.paint_quad(gpui::fill(cell, self.colors.head_fill));
                } else {
                    let width = px((self.stroke * if self.focused { 2. } else { 1. }).max(1.));
                    window.paint_quad(gpui::quad(
                        cell,
                        px(0.),
                        gpui::transparent_black(),
                        width,
                        self.colors.head,
                        BorderStyle::Solid,
                    ));
                }
            }
        });

        // The cells, a column at a time so a wide glyph stays in its own.
        for (ix, col) in self.cols.clone().enumerate() {
            let x = col_x(col);
            let width = self.laid.offsets[col + 1] - self.laid.offsets[col];
            let clip = area(x, cells_y, width - geo.pad_r.min(width) / 2., room_h);
            window.with_content_mask(Some(ContentMask { bounds: cells_area }), |window| {
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    for (jx, row) in self.rows.clone().enumerate() {
                        let (text, kind) = &self.cells[ix][jx];
                        if text.is_empty() || self.editing == Some(Cell { row, col }) {
                            continue;
                        }
                        let color = match kind {
                            Kind::Null => self.colors.null,
                            _ => self.colors.text,
                        };
                        let struck = self.states[jx] == RowState::Deleted;
                        let line = self.struck(text, color, struck, window);
                        let tx = match kind.align() {
                            grid::Align::Left => x + geo.pad_l,
                            grid::Align::Right => {
                                (x + width - geo.pad_r - f32::from(line.width)).max(x + geo.pad_l)
                            }
                        };
                        let _ = line.paint(
                            point(px(tx), px(row_y(row))),
                            px(geo.row_h),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                });
            });
        }

        // The header row, over the cells' columns.
        let header_area = area(cells_x, top, room_w, geo.header_h);
        window.with_content_mask(
            Some(ContentMask {
                bounds: header_area,
            }),
            |window| {
                for (ix, col) in self.cols.clone().enumerate() {
                    let header = &self.headers[ix];
                    let x = col_x(col);
                    let width = self.laid.offsets[col + 1] - self.laid.offsets[col];
                    let color = match header.current {
                        true => self.colors.header_current,
                        false => self.colors.header,
                    };
                    let name = self.text(&header.name, color, window);
                    let after = x + geo.pad_l + f32::from(name.width) + geo.char_w;
                    let origin = point(px(x + geo.pad_l), px(top));
                    let _ = name.paint(origin, px(geo.header_h), TextAlign::Left, None, window, cx);
                    if !header.type_name.is_empty() {
                        let line = self.text(&header.type_name, self.colors.type_name, window);
                        let origin = point(px(after), px(top));
                        let _ =
                            line.paint(origin, px(geo.header_h), TextAlign::Left, None, window, cx);
                    }
                    if let Some(mark) = header.mark {
                        let line = self.text(mark, self.colors.header_current, window);
                        let mx = x + width - geo.pad_r - f32::from(line.width);
                        let origin = point(px(mx), px(top));
                        let _ =
                            line.paint(origin, px(geo.header_h), TextAlign::Left, None, window, cx);
                    }
                }
            },
        );

        // The row numbers.
        let numbers_area = area(left, cells_y, self.laid.number_w, room_h);
        window.with_content_mask(
            Some(ContentMask {
                bounds: numbers_area,
            }),
            |window| {
                for (jx, row) in self.rows.clone().enumerate() {
                    let (number, current) = &self.numbers[jx];
                    let color = match (self.states[jx], current) {
                        (RowState::Inserted, _) => self.colors.number_added,
                        (RowState::Deleted, _) => self.colors.number_deleted,
                        (RowState::Changed, _) => self.colors.number_changed,
                        (_, true) => self.colors.number_current,
                        (_, false) => self.colors.number,
                    };
                    let line = self.text(number, color, window);
                    let x = left + self.laid.number_w - geo.pad_r - f32::from(line.width);
                    let origin = point(px(x), px(row_y(row)));
                    let _ = line.paint(origin, px(geo.row_h), TextAlign::Left, None, window, cx);
                }
            },
        );

        // The lines: between columns, under the header, beside the numbers.
        let t = self.stroke;
        let full = area(
            left,
            top,
            self.laid.number_w + room_w,
            geo.header_h + room_h,
        );
        window.with_content_mask(Some(ContentMask { bounds: full }), |window| {
            for x in &lines {
                if *x >= cells_x - t {
                    window.paint_quad(gpui::fill(
                        area(*x, top, t, rows_bottom - top),
                        self.colors.line,
                    ));
                }
            }
            let (hy, nx) = match geo.tui {
                true => (
                    skin::snap(window, top + geo.header_h) - t / 2.,
                    skin::snap(window, left + self.laid.number_w - geo.char_w / 2.) - t / 2.,
                ),
                false => (top + geo.header_h - t, left + self.laid.number_w - t),
            };
            let mut across = (self.laid.number_w + self.laid.cells_width() - self.sx)
                .min(self.laid.number_w + room_w);
            if geo.tui && self.cols.end == self.laid.offsets.len().saturating_sub(1) {
                // The last column's line is in view: the rule ends on it
                // (`┤`), not half a cell past it.
                if let Some(x) = lines.last() {
                    across = across.min(*x + t - left);
                }
            }
            window.paint_quad(gpui::fill(area(left, hy, across, t), self.colors.line));
            window.paint_quad(gpui::fill(
                area(nx, top, t, rows_bottom - top),
                self.colors.line,
            ));
        });
    }
}

impl Render for DataGrid {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let geo = Geo::current(cx);
        let laid = Laid::of(&self.grid, geo);
        let (content_w, content_h) = laid.content();
        let focused = self.focus_handle.is_focused(window);
        let resizing = self.on_edge || matches!(self.drag, Some(Drag::Resize { .. }));
        let entity = cx.entity();
        let painted = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let frame = entity.read(cx).frame(bounds, focused, window, cx);
                frame.paint(bounds, window, cx);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let hbar = self.hbar(&laid, &theme, &m, cx);
        let detail = self.detail(geo, &theme, &m);
        let edit_area = self.edit_area(geo, &theme, &m);
        let overlay = self.editor_overlay(&laid, &theme, &m);
        let footer = self.footer(geo, &theme, &m, cx);
        self.laid = Some(laid);
        let body = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(
                div()
                    .id("grid-scroll")
                    .size_full()
                    .overflow_scroll()
                    .track_scroll(&self.scroll)
                    .when(resizing, |d| d.cursor_col_resize())
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
                    .on_mouse_move(cx.listener(Self::mouse_move))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
                    .child(div().w(px(content_w)).h(px(content_h))),
            )
            .child(painted)
            .children(overlay)
            .child(scrollbar(
                "grid-vbar",
                &self.scroll,
                m.scrollbar_thumb,
                &theme,
                &m,
            ))
            .child(hbar);
        div()
            .id("data-grid")
            .key_context("DataGrid")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::key_down))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::select_row))
            .on_action(cx.listener(Self::select_column))
            .on_action(cx.listener(Self::sort))
            .on_action(cx.listener(Self::export))
            // A host's own Up and Down (the Query Output tool binds them for
            // its log) are the grid's moves while it has the focus.
            .on_action(cx.listener(|this, _: &PopupUp, _, cx| this.move_by(Move::Up, false, cx)))
            .on_action(
                cx.listener(|this, _: &PopupDown, _, cx| this.move_by(Move::Down, false, cx)),
            )
            .on_action(cx.listener(Self::edit_cell))
            .on_action(cx.listener(Self::set_null))
            .on_action(cx.listener(Self::set_default))
            .on_action(cx.listener(Self::add_row))
            .on_action(cx.listener(Self::delete_rows))
            .on_action(cx.listener(Self::revert))
            .on_action(cx.listener(Self::revert_all))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::preview))
            .on_action(
                cx.listener(|this, _: &GridNextPage, _, cx| this.request(PageRequest::Next, cx)),
            )
            .on_action(cx.listener(|this, _: &GridPreviousPage, _, cx| {
                this.request(PageRequest::Previous, cx)
            }))
            .on_action(
                cx.listener(|this, _: &GridFirstPage, _, cx| this.request(PageRequest::First, cx)),
            )
            .on_action(
                cx.listener(|this, _: &GridLastPage, _, cx| this.request(PageRequest::Last, cx)),
            )
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.island_background)
            .font_family(theme.mono_font.clone())
            .text_size(px(geo.font_size))
            .child(body)
            .children(detail)
            .children(edit_area)
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geo() -> Geo {
        Geo {
            char_w: 8.,
            row_h: 24.,
            header_h: 24.,
            pad_l: 8.,
            pad_r: 8.,
            font_size: 13.,
            bar_w: 6.,
            bar_h: 6.,
            reach: 4.,
            tui: false,
        }
    }

    /// Three columns 56, 96 and 56 wide after row numbers 32 wide, 10 rows.
    fn laid() -> Laid {
        let geo = geo();
        Laid {
            geo,
            offsets: grid::column_offsets(&[geo.width(5), geo.width(10), geo.width(5)]),
            number_w: geo.width(2),
            rows: 10,
        }
    }

    #[test]
    fn the_pointer_finds_what_it_is_on() {
        let laid = laid();
        assert_eq!(laid.offsets, [0., 56., 152., 208.]);
        let at = |x, y| laid.hit(x, y, (0., 0.));
        assert_eq!(at(5., 5.), Hit::Corner);
        assert_eq!(at(40., 5.), Hit::Header(0));
        assert_eq!(at(32. + 100., 5.), Hit::Header(1));
        // Within reach of a column's right edge, from either side.
        assert_eq!(at(32. + 54., 5.), Hit::Edge(0));
        assert_eq!(at(32. + 58., 5.), Hit::Edge(0));
        assert_eq!(at(32. + 207., 5.), Hit::Edge(2));
        assert_eq!(at(5., 24. + 30.), Hit::Number(1));
        assert_eq!(at(40., 30.), Hit::Cell(Cell { row: 0, col: 0 }));
        assert_eq!(
            at(32. + 60., 24. + 239.),
            Hit::Cell(Cell { row: 9, col: 1 })
        );
        // An edge resizes from the header only.
        assert_eq!(at(32. + 55., 30.), Hit::Cell(Cell { row: 0, col: 0 }));
        // Past the last column and the last row: nothing.
        assert_eq!(at(32. + 300., 30.), Hit::Nothing);
        assert_eq!(at(40., 24. + 240.), Hit::Nothing);
        assert_eq!(at(32. + 300., 5.), Hit::Nothing);
        assert_eq!(at(-1., 5.), Hit::Nothing);
    }

    #[test]
    fn the_frozen_parts_do_not_scroll() {
        let laid = laid();
        let scroll = (60., 48.);
        assert_eq!(laid.hit(5., 5., scroll), Hit::Corner);
        // The header scrolls sideways only, the numbers up and down only.
        assert_eq!(laid.hit(40., 5., scroll), Hit::Header(1));
        assert_eq!(laid.hit(5., 30., scroll), Hit::Number(2));
        assert_eq!(
            laid.hit(40., 30., scroll),
            Hit::Cell(Cell { row: 2, col: 1 })
        );
    }

    #[test]
    fn a_drag_past_the_cells_keeps_to_the_nearest() {
        let laid = laid();
        let near = |x, y| laid.nearest(x, y, (0., 0.));
        assert_eq!(near(-50., -50.), Some(Cell { row: 0, col: 0 }));
        assert_eq!(near(5000., 5000.), Some(Cell { row: 9, col: 2 }));
        assert_eq!(near(32. + 60., 24. + 30.), Some(Cell { row: 1, col: 1 }));
        let empty = Laid { rows: 0, ..laid };
        assert_eq!(empty.nearest(40., 30., (0., 0.)), None);
    }

    #[test]
    fn the_content_holds_the_frozen_parts_and_the_bars() {
        let laid = laid();
        assert_eq!(laid.content(), (32. + 208. + 6., 24. + 240. + 6.));
        assert_eq!(laid.room(200., 100.), (162., 70.));
        assert_eq!(laid.room(10., 10.), (0., 0.));
    }

    #[test]
    fn a_header_shows_its_name_first() {
        let texts = |name, ty, chars, sorted| {
            let (n, t) = header_texts(name, ty, chars, sorted);
            format!("{n}|{t}")
        };
        assert_eq!(texts("id", "INTEGER", 12, false), "id|INTEGER");
        // The mark's room comes off a sorted column.
        assert_eq!(texts("id", "INTEGER", 12, true), "id|INTEGER");
        assert_eq!(texts("id", "INTEGER", 10, true), "id|INTE…");
        assert_eq!(texts("customer", "TEXT", 9, false), "customer|");
        assert_eq!(texts("customer_name", "TEXT", 9, false), "customer…|");
        assert_eq!(texts("id", "INTEGER", 5, false), "id|I…");
        assert_eq!(texts("id", "INTEGER", 4, false), "id|");
        assert_eq!(texts("id", "", 12, false), "id|");
        assert_eq!(texts("id", "INTEGER", 2, true), "|");
    }

    #[test]
    fn the_detail_is_a_few_wrapped_lines() {
        assert_eq!(detail_lines("one\ntwo", 20, 5), ["one", "two"]);
        let long = "word ".repeat(40);
        let lines = detail_lines(&long, 20, 3);
        assert_eq!(lines.len(), 3);
        assert!(lines[2].ends_with('…') && lines[2].chars().count() <= 20);
        assert!(lines[0].chars().count() <= 20);
        assert_eq!(detail_lines("fits", 20, 1), ["fits"]);
    }

    #[test]
    fn an_export_is_offered_a_file_name() {
        assert_eq!(export_file_name("orders"), "orders.csv");
        assert_eq!(export_file_name(""), "result.csv");
        assert_eq!(export_file_name("  "), "result.csv");
        assert_eq!(export_file_name("a/b: c?"), "a_b_ c_.csv");
    }

    #[test]
    fn a_page_request_names_its_page() {
        assert_eq!(PageRequest::Next.target(0, None), Some(1));
        assert_eq!(PageRequest::Next.target(3, Some(3)), None);
        assert_eq!(PageRequest::Previous.target(0, Some(3)), None);
        assert_eq!(PageRequest::Previous.target(2, None), Some(1));
        assert_eq!(PageRequest::First.target(2, None), Some(0));
        assert_eq!(PageRequest::First.target(0, None), None);
        assert_eq!(PageRequest::Last.target(1, Some(199)), Some(199));
        assert_eq!(PageRequest::Last.target(1, None), None);
        assert_eq!(PageRequest::Last.target(199, Some(199)), None);
    }
}
