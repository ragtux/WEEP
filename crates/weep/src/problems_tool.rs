//! The Problems tool (M12, the common tools): every problem WEEP knows in
//! the workspace, by file. What it lists is [`crate::problem_store`]'s
//! (the servers' publishes for files open or not, the open documents' own
//! problems, the last build's messages, one problem once);
//! `workspace/problems.rs` fills it and answers [`ProblemsEvent`].
//!
//! - The header counts the problems as the problems widget's header does:
//!   a tag per kind in the widget's colours ("2 errors", "1 warning",
//!   "3 weak warnings", infos among the last). A click on the warnings'
//!   or the weak warnings' tag takes its kind out of the list or puts it
//!   back (the filter; errors cannot be hidden, as in both IDEs probed);
//!   a kind left out keeps its count, without the tag's fill. The sliders button opens the
//!   widget's "Sort by" menu (Line Number, Severity), the same choice.
//! - A file's row: the chevron, the file's icon and name, its folder under
//!   the workspace in the secondary colour, and how many problems of it
//!   are listed. A problem's row: the widget's outline icon of its
//!   severity, the message on one line, who reports it (`rustc E0308`) in
//!   the secondary colour, and `:line:column` at the right. The whole
//!   message is the row's tooltip.
//! - A click selects a row (both IDEs: a click selects only); Enter or a
//!   double click goes to a problem's place, or folds a file, as a click
//!   on its chevron does. Up and Down move, Left closes a file or goes to
//!   it, Right opens it.
//!
//! The tool starts nothing: it reads what the servers, checks and builds
//! already running have sent (rule 4 of admission), and with none shows
//! Fleet's empty tool. Fleet 1.48 has no such tool (its `actions.txt` has
//! `editor/go-to-next-problem` and the widget alone; the "Problems Panel"
//! in its documentation is rust-analyzer's own text): the rows are the
//! Breakpoints and Debug tools' tree rows, the tags and icons the problems
//! widget's, the layout and words estimates (`docs/fleet-probe.md`, M12).

use crate::actions::{PopupConfirm, PopupDown, PopupLeft, PopupRight, PopupUp};
use crate::assets::{file_icon, icon};
use crate::document::Severity;
use crate::editor::problems::{one_line, problem_sort, severity_glyph_text, severity_icon};
use crate::empty_state::EmptyState;
use crate::git_tool::tui_list;
use crate::problem_store::{file_label, rows, Counts, Entry, FileProblems, Filter, Kind, Row};
use crate::rust_tools::ToolShell;
use crate::scrollbar::scrollbar;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use crate::tooltip::Tooltip;
use gpui::{
    canvas, div, point, prelude::*, px, uniform_list, AnyElement, App, Bounds, Context, ElementId,
    EventEmitter, FocusHandle, Focusable, Hsla, KeyBinding, Pixels, Point, Render, SharedString,
    UniformListScrollHandle, Window,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

/// What the tool asks of the workspace.
#[derive(Clone, Debug)]
pub enum ProblemsEvent {
    /// Go to the 0-based `line` and `column` of `path`.
    Open {
        path: PathBuf,
        line: u32,
        column: u32,
    },
    /// The "Sort by" menu, its top right corner at `at`.
    SortMenu { at: Point<Pixels> },
}

/// A row's identity through a new list: its file, and for a problem its
/// place and words.
type RowKey = (PathBuf, Option<(u32, u32, String)>);

pub struct ProblemsTool {
    shell: ToolShell,
    /// The workspace's folder.
    root: PathBuf,
    files: Rc<Vec<FileProblems>>,
    counts: Counts,
    filter: Filter,
    /// The files whose problems are folded away.
    collapsed: HashSet<PathBuf>,
    selected: usize,
    scroll: UniformListScrollHandle,
    tui_scroll: RowScroll,
    reveal: bool,
    /// Where the sliders button was last laid out, for its menu.
    sort_anchor: Rc<std::cell::Cell<Bounds<Pixels>>>,
}

impl EventEmitter<ProblemsEvent> for ProblemsTool {}

impl Focusable for ProblemsTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

/// The tool with no problem to list. The title is the words of Fleet's
/// status badge on a clean file ("No problems found").
fn nothing() -> EmptyState {
    EmptyState {
        icon: "weep/check",
        glyph: "✓",
        title: "No problems found",
        description: "Problems that language servers, checks and builds report in the workspace are listed here",
        button: None,
    }
}

/// The tool's keys (bound once, from the first tool made).
fn bind_keys(cx: &mut App) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BOUND: AtomicBool = AtomicBool::new(false);
    if BOUND.swap(true, Ordering::SeqCst) {
        return;
    }
    let ctx = Some("ProblemsTool");
    cx.bind_keys([
        KeyBinding::new("up", PopupUp, ctx),
        KeyBinding::new("down", PopupDown, ctx),
        KeyBinding::new("left", PopupLeft, ctx),
        KeyBinding::new("right", PopupRight, ctx),
        KeyBinding::new("enter", PopupConfirm, ctx),
    ]);
}

/// A kind's tag in the problems widget's colours: fill, hovered fill, text.
fn tag_colors(kind: Kind, theme: &Theme) -> (Hsla, Hsla, Hsla) {
    match kind {
        Kind::Error => (
            theme.problems_error_tag_bg,
            theme.problems_error_tag_bg_hovered,
            theme.problems_error_tag_text,
        ),
        Kind::Warning => (
            theme.problems_warning_tag_bg,
            theme.problems_warning_tag_bg_hovered,
            theme.problems_warning_tag_text,
        ),
        Kind::Other => (
            theme.problems_weak_tag_bg,
            theme.problems_weak_tag_bg,
            theme.problems_weak_tag_text,
        ),
    }
}

/// The tui skin's colour of a severity's glyph (the widget's icons').
fn glyph_color(severity: Severity, theme: &Theme) -> Hsla {
    match severity {
        Severity::Error => theme.icon_red,
        Severity::Warning => theme.icon_yellow,
        Severity::Weak => theme.icon_secondary,
        Severity::Info => theme.icon_blue,
    }
}

impl ProblemsTool {
    pub fn new(root: PathBuf, cx: &mut Context<Self>) -> Self {
        bind_keys(cx);
        ProblemsTool {
            shell: ToolShell::new(cx),
            root,
            files: Rc::new(Vec::new()),
            counts: Counts::default(),
            filter: Filter::default(),
            collapsed: HashSet::new(),
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            tui_scroll: RowScroll::default(),
            reveal: false,
            sort_anchor: Default::default(),
        }
    }

    /// The focus, the tui grid and the tui scroll bars (`rust_tools.rs`).
    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    /// The workspace's problems, read again: the selected row stays on
    /// its problem (or its file) where that is still listed.
    pub fn set_files(&mut self, files: Vec<FileProblems>, cx: &mut Context<Self>) {
        if *self.files == files {
            return;
        }
        let sort = problem_sort(cx);
        let key = self.key_of(self.selected, sort);
        self.counts = Counts::of(&files);
        // A file without problems any more is open again when it has some.
        self.collapsed
            .retain(|path| files.iter().any(|f| f.path == *path));
        self.files = Rc::new(files);
        let now = self.rows(sort);
        let kept = key.and_then(|key| {
            (0..now.len()).find(|&ix| self.key_in(&now, ix).as_ref() == Some(&key))
        });
        self.selected = kept.unwrap_or(self.selected.min(now.len().saturating_sub(1)));
        cx.notify();
    }

    fn rows(&self, sort: crate::editor::problems::ProblemSort) -> Vec<Row> {
        rows(&self.files, self.filter, sort, &self.collapsed)
    }

    fn key_of(&self, ix: usize, sort: crate::editor::problems::ProblemSort) -> Option<RowKey> {
        self.key_in(&self.rows(sort), ix)
    }

    fn key_in(&self, rows: &[Row], ix: usize) -> Option<RowKey> {
        Some(match rows.get(ix)? {
            Row::File { file, .. } => (self.files[*file].path.clone(), None),
            Row::Problem { file, entry } => {
                let f = &self.files[*file];
                let e = &f.entries[*entry];
                (f.path.clone(), Some((e.line, e.column, e.message.clone())))
            }
        })
    }

    fn toggle_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let sort = problem_sort(cx);
        let key = self.key_of(self.selected, sort);
        self.filter.toggle(kind);
        let now = self.rows(sort);
        let kept = key.and_then(|key| {
            (0..now.len()).find(|&ix| self.key_in(&now, ix).as_ref() == Some(&key))
        });
        self.selected = kept.unwrap_or(0);
        self.reveal = true;
        cx.notify();
    }

    fn toggle_file(&mut self, file: usize, cx: &mut Context<Self>) {
        let Some(path) = self.files.get(file).map(|f| f.path.clone()) else {
            return;
        };
        if !self.collapsed.remove(&path) {
            self.collapsed.insert(path);
        }
        cx.notify();
    }

    fn open(&mut self, file: usize, entry: usize, cx: &mut Context<Self>) {
        let Some(f) = self.files.get(file) else {
            return;
        };
        let Some(e) = f.entries.get(entry) else {
            return;
        };
        cx.emit(ProblemsEvent::Open {
            path: f.path.clone(),
            line: e.line,
            column: e.column,
        });
    }

    /// A click selects (both IDEs probed: a click selects only, Enter
    /// opens); the second of a double click does what Enter does. A click
    /// on a file's chevron folds it.
    fn click(&mut self, ix: usize, count: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows(problem_sort(cx)).get(ix).cloned() else {
            return;
        };
        self.selected = ix;
        if count >= 2 {
            match row {
                Row::File { file, .. } => self.toggle_file(file, cx),
                Row::Problem { file, entry } => self.open(file, entry, cx),
            }
        }
        cx.notify();
    }

    fn sort_menu(&mut self, cx: &mut Context<Self>) {
        // Under the button, the menu's right edge on the button's (the
        // widget's menu hangs 3.5 under its own).
        let b = self.sort_anchor.get();
        let at = point(b.origin.x + b.size.width, b.origin.y + b.size.height);
        cx.emit(ProblemsEvent::SortMenu { at });
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix;
        self.reveal = true;
        cx.notify();
    }

    fn up(&mut self, _: &PopupUp, _: &mut Window, cx: &mut Context<Self>) {
        self.select(self.selected.saturating_sub(1), cx);
    }

    fn down(&mut self, _: &PopupDown, _: &mut Window, cx: &mut Context<Self>) {
        let n = self.rows(problem_sort(cx)).len();
        self.select((self.selected + 1).min(n.saturating_sub(1)), cx);
    }

    fn right(&mut self, _: &PopupRight, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows(problem_sort(cx));
        match rows.get(self.selected) {
            Some(Row::File {
                file, open: false, ..
            }) => self.toggle_file(*file, cx),
            Some(Row::File { open: true, .. }) => {
                self.select((self.selected + 1).min(rows.len().saturating_sub(1)), cx)
            }
            _ => {}
        }
    }

    fn left(&mut self, _: &PopupLeft, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows(problem_sort(cx));
        match rows.get(self.selected) {
            Some(Row::File {
                file, open: true, ..
            }) => self.toggle_file(*file, cx),
            Some(Row::Problem { file, .. }) => {
                let own = rows
                    .iter()
                    .position(|r| matches!(r, Row::File { file: f, .. } if f == file));
                if let Some(at) = own {
                    self.select(at, cx);
                }
            }
            _ => {}
        }
    }

    fn confirm(&mut self, _: &PopupConfirm, _: &mut Window, cx: &mut Context<Self>) {
        match self.rows(problem_sort(cx)).get(self.selected) {
            Some(Row::File { file, .. }) => self.toggle_file(*file, cx),
            Some(Row::Problem { file, entry }) => self.open(*file, *entry, cx),
            None => {}
        }
    }
}

impl Render for ProblemsTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows(problem_sort(cx));
        if self.selected >= rows.len() {
            self.selected = rows.len().saturating_sub(1);
        }
        let root = self
            .shell
            .root("ProblemsTool", cx)
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::confirm));
        if self.counts.total() == 0 {
            let empty = self.shell.empty(nothing(), cx);
            return root.child(empty);
        }
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(rows, window, cx)
        } else {
            self.render_fleet(rows, window, cx)
        };
        root.child(body)
    }
}

/// What a row's click and its drawing need, shared with the list's rows.
struct RowContext {
    files: Rc<Vec<FileProblems>>,
    root: PathBuf,
    selected: usize,
    focused: bool,
    theme: Theme,
    m: Metrics,
    entity: gpui::Entity<ProblemsTool>,
}

/// A problem's tooltip: the whole message, then who reports it.
fn tooltip_of(e: &Entry) -> String {
    let origin = e.origin();
    if origin.is_empty() {
        e.message.trim_end().to_string()
    } else {
        format!("{}\n{origin}", e.message.trim_end())
    }
}

fn fleet_row(ix: usize, row: &Row, c: &RowContext) -> AnyElement {
    let (theme, m) = (&c.theme, &c.m);
    let is_selected = ix == c.selected;
    let click = c.entity.clone();
    let outer = div()
        .id(ElementId::NamedInteger("problems-row".into(), ix as u64))
        .h(px(m.tree_row_height))
        .w_full()
        .flex_shrink_0()
        .py(px(m.tree_row_inset))
        .on_click(move |e, _, cx| {
            let count = e.click_count();
            click.update(cx, |this, cx| this.click(ix, count, cx));
        });
    let inner = div()
        .size_full()
        .pr(px(m.debug_row_pad))
        .flex()
        .items_center()
        .gap(px(m.debug_chevron_gap))
        .rounded(px(m.tree_row_radius))
        .cursor_pointer()
        .whitespace_nowrap()
        .overflow_hidden()
        .when(is_selected && c.focused, |d| d.bg(theme.list_bg_focused))
        .when(is_selected && !c.focused, |d| d.bg(theme.list_bg_selected))
        .when(!is_selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)));
    let secondary = |text: String| {
        div()
            .flex_shrink_0()
            .text_color(theme.list_text_secondary)
            .child(SharedString::from(text))
    };
    match row {
        Row::File { file, count, open } => {
            let f = &c.files[*file];
            let (name, folder) = file_label(&f.path, &c.root);
            let chevron = if *open {
                "expui/general/chevronDown"
            } else {
                "expui/general/chevronRight"
            };
            let fold = c.entity.clone();
            let file = *file;
            outer
                .child(
                    inner
                        .pl(px(m.debug_row_pad))
                        .child(
                            div()
                                .id(ElementId::NamedInteger(
                                    "problems-chevron".into(),
                                    ix as u64,
                                ))
                                .size(px(m.icon_size))
                                .flex_shrink_0()
                                .child(icon(chevron, m.icon_size, theme.icon_primary))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    fold.update(cx, |this, cx| {
                                        this.selected = ix;
                                        this.toggle_file(file, cx);
                                    });
                                }),
                        )
                        .child(icon(file_icon(&name), m.icon_size, theme.icon_primary))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(theme.list_text)
                                .child(SharedString::from(name)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_color(theme.list_text_secondary)
                                .child(SharedString::from(folder)),
                        )
                        .child(secondary(count.to_string())),
                )
                .into_any_element()
        }
        Row::Problem { file, entry } => {
            let e = &c.files[*file].entries[*entry];
            let origin = e.origin();
            outer
                .tooltip(Tooltip::text(tooltip_of(e)))
                .child(
                    inner
                        // Under the file's name: past the chevron.
                        .pl(px(m.debug_row_pad + m.debug_indent))
                        .child(severity_icon(e.severity, false, theme, m))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_color(theme.list_text)
                                .child(SharedString::from(one_line(&e.message))),
                        )
                        .when(!origin.is_empty(), |d| d.child(secondary(origin)))
                        .child(secondary(e.place())),
                )
                .into_any_element()
        }
    }
}

impl ProblemsTool {
    fn render_fleet(
        &mut self,
        rows: Vec<Row>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let entity = cx.entity();
        if self.reveal {
            self.reveal = false;
            self.scroll
                .scroll_to_item(self.selected, gpui::ScrollStrategy::Nearest);
        }
        // The widget's tags (its `box_20`), one per kind that has a
        // problem; a kind the filter leaves out keeps its words without
        // the fill.
        let tags = Kind::ALL
            .into_iter()
            .filter(|kind| self.counts.get(*kind) > 0)
            .map(|kind| {
                let (bg, hovered, text) = tag_colors(kind, &theme);
                let shown = self.filter.shows(kind);
                let toggle = entity.clone();
                div()
                    .id(ElementId::NamedInteger("problems-kind".into(), kind as u64))
                    .h(px(m.file_status_size))
                    .min_w(px(m.file_status_size))
                    .flex_shrink_0()
                    .rounded(px(m.file_status_radius))
                    .px(px(m.file_status_tag_pad_x))
                    .flex()
                    .items_center()
                    .justify_center()
                    .map(|d| {
                        if shown && kind == Kind::Error {
                            d.bg(bg).text_color(text)
                        } else if shown {
                            d.bg(bg).hover(move |s| s.bg(hovered)).text_color(text)
                        } else {
                            d.hover(|s| s.bg(theme.ghost_hovered))
                                .text_color(theme.text_tertiary)
                        }
                    })
                    .when(kind != Kind::Error, |d| {
                        d.cursor_pointer()
                            .tooltip(Tooltip::text(if shown { "Hide" } else { "Show" }))
                            .on_click(move |_, _, cx| {
                                toggle.update(cx, |this, cx| this.toggle_kind(kind, cx));
                            })
                    })
                    .child(SharedString::from(kind.counted(self.counts.get(kind))))
            });
        let anchor = self.sort_anchor.clone();
        let sort = entity.clone();
        let header = div()
            .flex_shrink_0()
            .h(px(m.breakpoints_header))
            .mt(px(m.breakpoints_top))
            .mx(px(m.panel_pad_x))
            .pl(px(m.debug_section_pad_x))
            .pr(px(m.debug_section_pad_x))
            .flex()
            .items_center()
            .gap(px(m.problems_tag_gap))
            .overflow_hidden()
            .children(tags)
            .child(div().flex_1())
            .child(
                div()
                    .id("problems-sort")
                    .relative()
                    .size(px(m.file_status_size))
                    .flex_shrink_0()
                    .rounded(px(m.file_status_radius))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.ghost_hovered))
                    .on_click(move |_, _, cx| sort.update(cx, |this, cx| this.sort_menu(cx)))
                    .child(
                        canvas(move |bounds, _, _| anchor.set(bounds), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .child(icon("weep/sliders", m.icon_size, theme.icon_secondary)),
            );
        let total = rows.len();
        let context = Rc::new(RowContext {
            files: self.files.clone(),
            root: self.root.clone(),
            selected: self.selected,
            focused: self.shell.focus_handle().is_focused(window),
            theme: theme.clone(),
            m,
            entity,
        });
        let rows = Rc::new(rows);
        let list = uniform_list("problems-rows", total, move |range, _window, _cx| {
            range.map(|ix| fleet_row(ix, &rows[ix], &context)).collect()
        })
        .track_scroll(&self.scroll)
        .size_full();
        let base = self.scroll.0.borrow().base_handle.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(div().size_full().px(px(m.panel_pad_x)).child(list))
                    .child(scrollbar(
                        "problems-scrollbar",
                        &base,
                        m.scrollbar_thumb,
                        &theme,
                        &m,
                    )),
            )
            .into_any_element()
    }

    /// The tool on the grid: ` 2 errors  1 warning        [Sort] `, then
    /// a row per file (`▾ name folder  count`) and per problem
    /// (`   ✗ message  rustc E0308 :8:5`).
    fn render_tui(
        &mut self,
        rows: Vec<Row>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let cell = Cell::current(cx);
        let (cols, grid_rows) = self.shell.tui_grid();
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        let visible = grid_rows.saturating_sub(1);
        let total = rows.len();
        if self.reveal {
            self.reveal = false;
            crate::file_tree::reveal_rows(
                &mut self.tui_scroll,
                Some(self.selected),
                total,
                visible,
            );
        }
        self.tui_scroll.top = self.tui_scroll.top.min(total.saturating_sub(visible));
        let top = self.tui_scroll.top;
        let tags = Kind::ALL
            .into_iter()
            .filter(|kind| self.counts.get(*kind) > 0)
            .map(|kind| {
                // No fill on the grid: the words in the kind's icon colour,
                // as the editor's status counts are.
                let text = match kind {
                    Kind::Error => theme.icon_red,
                    Kind::Warning => theme.icon_yellow,
                    Kind::Other => theme.text_secondary,
                };
                let shown = self.filter.shows(kind);
                let toggle = entity.clone();
                div()
                    .id(ElementId::NamedInteger("problems-kind".into(), kind as u64))
                    .flex_shrink_0()
                    .mr(cell.cols(2))
                    .text_color(if shown { text } else { theme.text_tertiary })
                    .when(kind != Kind::Error, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(theme.list_bg_hovered))
                            .on_click(move |_, _, cx| {
                                toggle.update(cx, |this, cx| this.toggle_kind(kind, cx));
                            })
                    })
                    .child(SharedString::from(kind.counted(self.counts.get(kind))))
            });
        let anchor = self.sort_anchor.clone();
        let sort = entity.clone();
        let header = div()
            .h(px(cell.h))
            .w(cell.cols(cols))
            .flex_shrink_0()
            .flex()
            .whitespace_nowrap()
            .overflow_hidden()
            .child(div().w(px(cell.w)).flex_shrink_0())
            .children(tags)
            .child(div().flex_1())
            .child(
                div()
                    .id("problems-sort")
                    .relative()
                    .flex_shrink_0()
                    .text_color(theme.text_secondary)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.list_bg_hovered))
                    .on_click(move |_, _, cx| sort.update(cx, |this, cx| this.sort_menu(cx)))
                    .child(
                        canvas(move |bounds, _, _| anchor.set(bounds), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .child("[Sort]"),
            )
            .child(div().w(px(cell.w)).flex_shrink_0());
        let selected = self.selected;
        let children: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .skip(top)
            .take(visible)
            .map(|(ix, row)| {
                let is_selected = ix == selected;
                let click = entity.clone();
                let line = div()
                    .id(ElementId::NamedInteger(
                        "problems-row".into(),
                        (ix - top) as u64,
                    ))
                    .h(px(cell.h))
                    .w(cell.cols(cols))
                    .flex_shrink_0()
                    .flex()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .cursor_pointer()
                    .when(is_selected && focused, |d| d.bg(theme.list_bg_focused))
                    .when(is_selected && !focused, |d| d.bg(theme.list_bg_selected))
                    .when(!is_selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                    .on_click(move |e, _, cx| {
                        let count = e.click_count();
                        click.update(cx, |this, cx| this.click(ix, count, cx));
                    });
                let text = |color: Hsla, s: String| {
                    div()
                        .flex_shrink_0()
                        .text_color(color)
                        .child(SharedString::from(s))
                };
                match row {
                    Row::File { file, count, open } => {
                        let (name, folder) = file_label(&self.files[*file].path, &self.root);
                        let count = count.to_string();
                        // ` ▾ name folder` ... `count `.
                        let room = cols.saturating_sub(3 + Cell::text_cols(&count) + 2);
                        let name = skin::fit_text(&name, room);
                        let left = room.saturating_sub(Cell::text_cols(&name) + 1);
                        let folder = skin::fit_text(&folder, left);
                        line.child(text(
                            theme.icon_primary,
                            (if *open { " ▾ " } else { " ▸ " }).to_string(),
                        ))
                        .child(text(theme.list_text, name))
                        .when(!folder.is_empty(), |d| {
                            d.child(text(theme.list_text_secondary, format!(" {folder}")))
                        })
                        .child(div().flex_1())
                        .child(text(theme.list_text_secondary, format!("{count} ")))
                        .into_any_element()
                    }
                    Row::Problem { file, entry } => {
                        let e = &self.files[*file].entries[*entry];
                        let place = e.place();
                        let origin = e.origin();
                        // `   ✗ message` ... ` origin` ` :8:5 `.
                        let room = cols.saturating_sub(5 + Cell::text_cols(&place) + 2);
                        // The place always; the origin while the message
                        // keeps half the row.
                        let origin = skin::fit_text(&origin, room / 2);
                        let origin_cols = match Cell::text_cols(&origin) {
                            0 => 0,
                            n => n + 1,
                        };
                        let message =
                            skin::fit_text(&one_line(&e.message), room.saturating_sub(origin_cols));
                        line.child(text(
                            glyph_color(e.severity, &theme),
                            format!("   {} ", severity_glyph_text(e.severity)),
                        ))
                        .child(text(theme.list_text, message))
                        .child(div().flex_1())
                        .when(!origin.is_empty(), |d| {
                            d.child(text(theme.list_text_secondary, format!(" {origin}")))
                        })
                        .child(text(theme.list_text_secondary, format!(" {place} ")))
                        .into_any_element()
                    }
                }
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .child(header)
            .child(tui_list(
                "problems-list",
                &entity,
                |this: &mut ProblemsTool| &mut this.tui_scroll,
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
            ))
            .into_any_element()
    }
}
