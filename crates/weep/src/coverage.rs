//! The Coverage tool (M9, the cargo lane; `docs/rust-tools.md`): the last
//! coverage run as a table of files (`weep/coverage/run`), from a build
//! tool's `weep_cargo::build::Coverer` through `workspace/cargo.rs` (M12:
//! per-line hits per file, whichever build tool measured them; cargo's
//! llvm-cov routes are the first). The run's lines live
//! in `annotations::CoverageStore`, which this tool lists and the editor's
//! gutter draws as stripes.
//!
//! The table ([`table`], tested): a totals row, then a row per file by
//! path: the file's name and folder, the lines that ran out of those
//! instrumented, and the percentage, coloured by it (estimate: positive at
//! 80 % and up, dangerous under 50 %). A click opens the file at its first
//! line the run missed. Over the table, the run's state: what ran (the
//! configuration, the route), that it runs, that the tests failed (the
//! report covers what ran), or why it could not run, which, with nothing
//! measured yet, is the empty tool's text. Fleet has no coverage: the rows
//! are the Breakpoints tool's measured ones, the words and colours are
//! estimates (`docs/fleet-probe.md`, M9 cargo).

use crate::actions::{CoverageClear, CoverageRun, PopupConfirm, PopupDown, PopupUp};
use crate::annotations::{CoverageStore, Covered, FileCoverage};
use crate::debug_tool::section_title;
use crate::empty_state::{EmptyButton, EmptyState};
use crate::git_tool::tui_list;
use crate::rust_tools::{ToolEvent, ToolShell};
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use crate::tooltip::Tooltip;
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, ElementId, EventEmitter, FocusHandle, Focusable,
    Hsla, Render, ScrollHandle, SharedString, Subscription, Window,
};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Where coverage stands, as the workspace tells the tool.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum CoverageStatus {
    #[default]
    Idle,
    /// A run is going: what it runs.
    Running(String),
    /// The last run: what ran, and the tests' failure when they failed.
    Done {
        what: String,
        tests_failed: Option<String>,
    },
    /// The run could not go (leaked once per error, for the empty tool).
    Failed(&'static str),
}

/// A row of the table.
#[derive(Clone, Debug, PartialEq)]
pub struct TableRow {
    pub path: PathBuf,
    pub name: String,
    /// The folder, relative to the workspace.
    pub folder: String,
    pub ran: usize,
    pub total: usize,
    /// The first line (0-based) the run missed.
    pub first_missed: Option<usize>,
}

pub fn percent(ran: usize, total: usize) -> Option<f64> {
    (total > 0).then(|| ran as f64 * 100. / total as f64)
}

/// `70%`, `100%`, `66.7%`, `-` with nothing to count.
pub fn percent_text(ran: usize, total: usize) -> String {
    match percent(ran, total) {
        None => "-".into(),
        Some(p) if (p - p.round()).abs() < 0.05 => format!("{}%", p.round() as u64),
        Some(p) => format!("{p:.1}%"),
    }
}

/// How a percentage is coloured: `Some(true)` good, `Some(false)` bad.
pub fn grade(percent: Option<f64>) -> Option<bool> {
    match percent? {
        p if p >= 80. => Some(true),
        p if p < 50. => Some(false),
        _ => None,
    }
}

/// The table's rows for the store's files, by path, and the totals.
pub fn table<'a>(
    files: impl Iterator<Item = (&'a Path, &'a FileCoverage)>,
    root: &Path,
) -> (Vec<TableRow>, (usize, usize)) {
    let mut rows = Vec::new();
    let (mut ran_all, mut total_all) = (0, 0);
    for (path, file) in files {
        let (ran, total) = file.totals();
        ran_all += ran;
        total_all += total;
        let rel = path.strip_prefix(root).unwrap_or(path);
        let name = rel
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let folder = rel
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        rows.push(TableRow {
            path: path.to_path_buf(),
            name,
            folder,
            ran,
            total,
            first_missed: file
                .lines()
                .iter()
                .find(|l| l.covered == Covered::Missed)
                .map(|l| l.line),
        });
    }
    (rows, (ran_all, total_all))
}

/// What the empty tool says after a run that measured no file of the
/// workspace (the tests it ran reach none of them; WEEP's own words,
/// estimate). Before, such a run left the tool as it was before any run.
const NO_FILE: &str = "The last run measured no file of this workspace. Put the caret in a test to cover what it runs";

/// The empty tool's title and words for `status`.
fn empty_words(status: &CoverageStatus) -> (&'static str, &'static str) {
    match status {
        CoverageStatus::Failed(e) => ("Coverage cannot run", e),
        CoverageStatus::Done { .. } => ("Coverage", NO_FILE),
        CoverageStatus::Idle | CoverageStatus::Running(_) => (
            "Coverage",
            "Run with Coverage to see how much of each file the tests reach",
        ),
    }
}

fn nothing(status: &CoverageStatus) -> EmptyState {
    let (title, description) = empty_words(status);
    EmptyState {
        icon: "weep/coverage",
        glyph: "▌",
        title,
        description,
        button: Some(EmptyButton {
            id: "coverage-run-empty",
            label: "Run with Coverage",
            chord: None,
            on_click: Rc::new(|window, cx| window.dispatch_action(Box::new(CoverageRun), cx)),
        }),
    }
}

pub struct CoverageTool {
    shell: ToolShell,
    /// The workspace's folder.
    root: PathBuf,
    status: CoverageStatus,
    selected: usize,
    reveal: bool,
    scroll: ScrollHandle,
    tui_scroll: RowScroll,
    _store: Option<Subscription>,
}

impl EventEmitter<ToolEvent> for CoverageTool {}

impl Focusable for CoverageTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

impl CoverageTool {
    pub fn new(root: PathBuf, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::cargo_tool::bind_keys_once(cx);
        let store = CoverageStore::try_global(cx).map(|s| cx.observe(&s, |_, _, cx| cx.notify()));
        CoverageTool {
            shell: ToolShell::new(cx),
            root,
            status: CoverageStatus::Idle,
            selected: 0,
            reveal: false,
            scroll: ScrollHandle::new(),
            tui_scroll: RowScroll::default(),
            _store: store,
        }
    }

    /// The focus, the tui grid and the tui scroll bars (`rust_tools.rs`).
    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    pub fn set_status(&mut self, status: CoverageStatus, cx: &mut Context<Self>) {
        self.status = status;
        cx.notify();
    }

    fn table(&self, cx: &App) -> (Vec<TableRow>, (usize, usize)) {
        match CoverageStore::try_global(cx) {
            Some(store) => table(store.read(cx).files(), &self.root),
            None => (Vec::new(), (0, 0)),
        }
    }

    fn up(&mut self, _: &PopupUp, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.selected.saturating_sub(1);
        self.reveal = true;
        cx.notify();
    }

    fn down(&mut self, _: &PopupDown, _: &mut Window, cx: &mut Context<Self>) {
        let last = self.table(cx).0.len().saturating_sub(1);
        self.selected = (self.selected + 1).min(last);
        self.reveal = true;
        cx.notify();
    }

    fn confirm(&mut self, _: &PopupConfirm, _: &mut Window, cx: &mut Context<Self>) {
        self.open(self.selected, cx);
    }

    /// Opens row `ix`'s file at the first line the run missed.
    fn open(&mut self, ix: usize, cx: &mut Context<Self>) {
        let rows = self.table(cx).0;
        if let Some(row) = rows.get(ix) {
            cx.emit(ToolEvent::Open {
                path: row.path.clone(),
                line: row.first_missed.unwrap_or(0),
                focus: true,
            });
        }
    }

    fn click(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.focus_handle().focus(window, cx);
        self.selected = ix;
        cx.notify();
        self.open(ix, cx);
    }

    /// The state line over the table, and its colour.
    fn status_line(&self, theme: &Theme) -> Option<(String, Hsla)> {
        match &self.status {
            CoverageStatus::Idle => None,
            CoverageStatus::Running(what) => Some((
                format!("Running {what} under coverage…"),
                theme.text_secondary,
            )),
            CoverageStatus::Done {
                what,
                tests_failed: None,
            } => Some((what.clone(), theme.text_secondary)),
            CoverageStatus::Done {
                tests_failed: Some(why),
                ..
            } => {
                let first = why.lines().next().unwrap_or("");
                Some((
                    format!("Tests failed; the table covers what ran. {first}"),
                    theme.text_dangerous,
                ))
            }
            CoverageStatus::Failed(e) => Some((e.to_string(), theme.text_dangerous)),
        }
    }

    fn grade_color(p: Option<f64>, theme: &Theme) -> Hsla {
        match grade(p) {
            Some(true) => theme.text_positive,
            Some(false) => theme.text_dangerous,
            None => theme.list_text,
        }
    }
}

impl Render for CoverageTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = self
            .shell
            .root("CoverageTool", cx)
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::confirm));
        let (rows, totals) = self.table(cx);
        if rows.is_empty() && !matches!(self.status, CoverageStatus::Running(_)) {
            let empty = self.shell.empty(nothing(&self.status), cx);
            return root.child(empty);
        }
        if self.selected >= rows.len() {
            self.selected = rows.len().saturating_sub(1);
        }
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(rows, totals, window, cx)
        } else {
            self.render_fleet(rows, totals, window, cx)
        };
        root.child(body)
    }
}

impl CoverageTool {
    fn render_fleet(
        &mut self,
        rows: Vec<TableRow>,
        totals: (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        if self.reveal {
            self.reveal = false;
            self.scroll.scroll_to_item(self.selected);
        }
        let tool_button = |id: &'static str, path: &'static str, tip: &'static str| {
            div()
                .id(id)
                .size(px(m.run_tool_button))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(m.button_radius))
                .cursor_pointer()
                .hover(|s| s.bg(theme.ghost_hovered))
                .tooltip(Tooltip::text(tip))
                .child(crate::assets::icon(path, m.icon_size, theme.icon_primary))
        };
        // The numbers' columns, right-aligned (estimate: the mono font's
        // width of `9999/9999` and `100.0%`).
        let lines_w = px(m.ui_font_size * 5.);
        let pct_w = px(m.ui_font_size * 3.6);
        let numbers = |ran: usize, total: usize, bold: bool| {
            let p = percent(ran, total);
            div()
                .flex()
                .flex_shrink_0()
                .child(
                    div()
                        .w(lines_w)
                        .flex()
                        .justify_end()
                        .text_color(theme.list_text_secondary)
                        .child(SharedString::from(format!("{ran}/{total}"))),
                )
                .child(
                    div()
                        .w(pct_w)
                        .flex()
                        .justify_end()
                        .text_color(Self::grade_color(p, &theme))
                        .when(bold, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                        .child(SharedString::from(percent_text(ran, total))),
                )
        };
        let header = div()
            .flex_shrink_0()
            .h(px(m.breakpoints_header))
            .mt(px(m.breakpoints_top))
            .mx(px(m.panel_pad_x))
            .pl(px(m.debug_section_pad_x))
            .pr(px(m.debug_row_pad))
            .flex()
            .items_center()
            .child(section_title("Coverage", &theme, &m))
            .child(div().flex_1())
            .child(numbers(totals.0, totals.1, true))
            .child(div().w(px(m.debug_chevron_gap)))
            .child(
                tool_button("coverage-run", "expui/run/rerun", "Run with Coverage")
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(CoverageRun), cx)),
            )
            .child(
                tool_button("coverage-clear", "expui/general/delete", "Clear Coverage")
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(CoverageClear), cx)),
            );
        let status = self.status_line(&theme).map(|(text, color)| {
            div()
                .flex_shrink_0()
                .mx(px(m.panel_pad_x))
                .px(px(m.debug_section_pad_x))
                .truncate()
                .text_color(color)
                .child(SharedString::from(text))
        });
        let children: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(ix, row)| {
                let selected = ix == self.selected;
                let click = entity.clone();
                div()
                    .id(ElementId::NamedInteger("coverage-row".into(), ix as u64))
                    .h(px(m.tree_row_height))
                    .flex_shrink_0()
                    .py(px(m.tree_row_inset))
                    .on_click(move |_, window, cx| {
                        click.update(cx, |this, cx| this.click(ix, window, cx));
                    })
                    .tooltip(Tooltip::text(row.path.display().to_string()))
                    .child(
                        div()
                            .size_full()
                            .pl(px(m.debug_row_pad))
                            .pr(px(m.debug_row_pad))
                            .flex()
                            .items_center()
                            .gap(px(m.debug_chevron_gap))
                            .rounded(px(m.tree_row_radius))
                            .cursor_pointer()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .when(selected && focused, |d| d.bg(theme.list_bg_focused))
                            .when(selected && !focused, |d| d.bg(theme.list_bg_selected))
                            .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                            .child(crate::assets::icon(
                                crate::assets::file_icon(&row.name),
                                m.icon_size,
                                theme.icon_secondary,
                            ))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(theme.list_text)
                                    .child(SharedString::from(row.name.clone())),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_color(theme.list_text_secondary)
                                    .child(SharedString::from(row.folder.clone())),
                            )
                            .child(numbers(row.ran, row.total, false)),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .children(status)
            .child(
                div()
                    .id("coverage-list")
                    .flex_1()
                    .min_h_0()
                    .px(px(m.panel_pad_x))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .children(children),
            )
            .into_any_element()
    }

    /// The tui skin: ` Coverage  7/10  70%` with `[ Run ] [ Clear ]` at the
    /// right end, the state row, then a row per file ` lib.rs src  7/10 70%`
    /// with the numbers right-aligned in fixed columns.
    fn render_tui(
        &mut self,
        rows: Vec<TableRow>,
        totals: (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let cell = Cell::current(cx);
        let (cols, grid_rows) = self.shell.tui_grid();
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        let gap = || div().w(px(cell.w)).flex_shrink_0();
        // `9999/9999` and ` 100%`.
        let numbers = |ran: usize, total: usize| {
            let p = percent(ran, total);
            div()
                .flex()
                .flex_shrink_0()
                .child(
                    div()
                        .w(cell.cols(10))
                        .flex()
                        .justify_end()
                        .text_color(theme.list_text_secondary)
                        .child(SharedString::from(format!("{ran}/{total}"))),
                )
                .child(
                    div()
                        .w(cell.cols(7))
                        .flex()
                        .justify_end()
                        .text_color(Self::grade_color(p, &theme))
                        .child(SharedString::from(percent_text(ran, total))),
                )
        };
        let header = div()
            .h(px(cell.h))
            .w(cell.cols(cols))
            .flex_shrink_0()
            .flex()
            .whitespace_nowrap()
            .overflow_hidden()
            .child(gap())
            .child(div().text_color(theme.text_primary).child("Coverage"))
            .child(div().flex_1())
            .child(numbers(totals.0, totals.1))
            .child(gap())
            .child(
                skin::button("coverage-run", "Run", false, &theme, cell)
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(CoverageRun), cx)),
            )
            .child(gap())
            .child(
                skin::button("coverage-clear", "Clear", false, &theme, cell)
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(CoverageClear), cx)),
            )
            .child(gap());
        let status = self.status_line(&theme).map(|(text, color)| {
            div()
                .h(px(cell.h))
                .flex_shrink_0()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_color(color)
                .child(SharedString::from(format!(
                    " {}",
                    skin::fit_text(&text, cols.saturating_sub(1))
                )))
        });
        let visible = grid_rows.saturating_sub(1 + usize::from(status.is_some()));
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
        let children: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .skip(top)
            .take(visible)
            .map(|(ix, row)| {
                let selected = ix == self.selected;
                let click = entity.clone();
                let room = cols.saturating_sub(1 + 17 + 1);
                let name = skin::fit_text(&row.name, room);
                let folder =
                    skin::fit_text(&row.folder, room.saturating_sub(Cell::text_cols(&name) + 1));
                div()
                    .id(ElementId::NamedInteger("coverage-row".into(), ix as u64))
                    .h(px(cell.h))
                    .w(cell.cols(cols))
                    .flex_shrink_0()
                    .flex()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .cursor_pointer()
                    .when(selected && focused, |d| d.bg(theme.list_bg_focused))
                    .when(selected && !focused, |d| d.bg(theme.list_bg_selected))
                    .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                    .on_click(move |_, window, cx| {
                        click.update(cx, |this, cx| this.click(ix, window, cx));
                    })
                    .child(gap())
                    .child(
                        div()
                            .text_color(theme.list_text)
                            .child(SharedString::from(name)),
                    )
                    .when(!folder.is_empty(), |d| {
                        d.child(
                            div()
                                .text_color(theme.list_text_secondary)
                                .child(SharedString::from(format!(" {folder}"))),
                        )
                    })
                    .child(div().flex_1())
                    .child(numbers(row.ran, row.total))
                    .child(gap())
                    .into_any_element()
            })
            .collect();
        let list = tui_list(
            "coverage-list",
            &entity,
            |this: &mut CoverageTool| &mut this.tui_scroll,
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
        );
        div()
            .flex()
            .flex_col()
            .child(header)
            .children(status)
            .child(list)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotations::LineCoverage;

    #[test]
    fn a_run_that_measured_no_file_says_so() {
        let done = CoverageStatus::Done {
            what: "'util', through vitest --coverage".into(),
            tests_failed: None,
        };
        assert_eq!(empty_words(&done), ("Coverage", NO_FILE));
        let idle = empty_words(&CoverageStatus::Idle);
        assert_ne!(idle.1, NO_FILE);
        assert_eq!(
            empty_words(&CoverageStatus::Failed("no")),
            ("Coverage cannot run", "no")
        );
    }
    use std::collections::BTreeMap;

    fn file(lines: &[(usize, Covered)]) -> FileCoverage {
        FileCoverage::new(
            lines
                .iter()
                .map(|(line, covered)| LineCoverage {
                    line: *line,
                    covered: *covered,
                    hits: u64::from(*covered != Covered::Missed),
                })
                .collect(),
        )
    }

    #[test]
    fn the_table_lists_files_by_path_with_totals() {
        let files = BTreeMap::from([
            (
                PathBuf::from("/w/src/lib.rs"),
                file(&[
                    (0, Covered::Full),
                    (3, Covered::Missed),
                    (5, Covered::Partial),
                ]),
            ),
            (PathBuf::from("/w/src/a/b.rs"), file(&[(1, Covered::Full)])),
            (
                PathBuf::from("/elsewhere/x.rs"),
                file(&[(0, Covered::Missed)]),
            ),
        ]);
        let (rows, totals) = table(files.iter().map(|(p, f)| (p.as_path(), f)), Path::new("/w"));
        assert_eq!(totals, (3, 5));
        let names: Vec<(&str, &str)> = rows
            .iter()
            .map(|r| (r.name.as_str(), r.folder.as_str()))
            .collect();
        assert_eq!(
            names,
            [("x.rs", "/elsewhere"), ("b.rs", "src/a"), ("lib.rs", "src")]
        );
        let lib = &rows[2];
        assert_eq!((lib.ran, lib.total, lib.first_missed), (2, 3, Some(3)));
        assert_eq!(rows[1].first_missed, None);
    }

    #[test]
    fn percentages_read_short_and_are_graded() {
        assert_eq!(percent_text(7, 10), "70%");
        assert_eq!(percent_text(2, 3), "66.7%");
        assert_eq!(percent_text(3, 3), "100%");
        assert_eq!(percent_text(0, 0), "-");
        assert_eq!(grade(percent(8, 10)), Some(true));
        assert_eq!(grade(percent(7, 10)), None);
        assert_eq!(grade(percent(4, 10)), Some(false));
        assert_eq!(grade(None), None);
    }
}
