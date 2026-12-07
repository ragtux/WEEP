//! The TODO tool (M12, the common tools; `docs/roadmap.md`, "TODO | A TODO
//! tool on Text Search's engine"): every TODO and FIXME in the comments of
//! the workspace's files, in the Search tool's form. Fleet has no TODO
//! tool, id or key, so the tool, its actions and its setting are WEEP's own
//! (`docs/weep-ids.md`).
//!
//! - The scan is `weep-search`'s `todo` (the Search tool's walk: git's
//!   ignores and `files.exclude` apply, the open documents' unsaved text is
//!   read), on the background executor, cancelled by a newer one. Only a
//!   file with a match is asked for its comments ([`comments_of`]): the
//!   syntax tree's comment nodes where WEEP has a grammar, else the comment
//!   marks of the file's row in the language table, else every match.
//! - It scans the first time the tool is drawn, on its refresh button
//!   (`weep/todo/refresh`), when files are created, moved or deleted, and
//!   when `weep.todo.patterns` changes; an open file edited or saved is
//!   scanned again alone (`workspace/todo.rs`).
//! - The rows are the Search tool's (`search_tool::ResultList`): a file row
//!   with its count badge, a row per match with the match filled; the
//!   counter over them is the Search tool's words. A click or Enter opens
//!   the match, Shift in a split; a file row folds.
//! - Nothing found: Fleet's empty tool with a Refresh button.
//!
//! The tui skin: a rule with the counter set in and `[Refresh]` at its right end,
//! the rows as the Search tool's tui rows, the empty state as rows.

use crate::actions::{PopupConfirm, PopupDown, PopupUp};
use crate::assets::icon;
use crate::empty_state::{EmptyButton, EmptyState};
use crate::rust_tools::ToolShell;
use crate::search_tool::{fold_key, Overrides, ResultList};
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use crate::tooltip::Tooltip;
use gpui::{
    canvas, div, prelude::*, px, AnyElement, App, Context, EventEmitter, FocusHandle, Focusable,
    KeyBinding, ScrollHandle, SharedString, Task, Window,
};
use std::cell::Cell as Shared;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use weep_search::todo::{
    comment_spans, put_file, scan, scan_file, CommentMarks, Comments, ScanOptions, TodoPatterns,
};
use weep_search::{counter, result_rows, FileMatches, ResultRow};

/// How long an open file rests after an edit before it is scanned again
/// (estimate, `docs/fleet-probe.md`, "M12: the TODO tool").
const RESCAN_MS: u64 = 300;

#[derive(Clone, Debug)]
pub enum TodoEvent {
    /// Open the file at the match: `range` is the byte range inside the line.
    OpenMatch {
        path: PathBuf,
        row: usize,
        range: Range<usize>,
        split: bool,
    },
}

/// Where a file's TODOs count: in the comments of its syntax tree when
/// WEEP has a grammar for it, else in those its language's comment marks
/// give, else (no known language, or one with no marks) everywhere.
pub fn comments_of(path: &Path, text: &str) -> Comments {
    if let Some(language) = weep_syntax::Language::from_path(path) {
        if let Some(tree) = weep_syntax::SyntaxTree::parse(language, text) {
            return Comments::Spans(tree.comments(text));
        }
    }
    let marks = weep_lang::of_path(path).map(|row| CommentMarks {
        line: row.line_comment,
        block: row.block_comment,
    });
    match marks.filter(|m| !m.is_empty()) {
        Some(marks) => Comments::Spans(comment_spans(text, marks)),
        None => Comments::Everywhere,
    }
}

/// The patterns and the walk's options the settings give for `root`.
fn settings_for(root: &Path, cx: &App) -> (Result<TodoPatterns, String>, ScanOptions) {
    let settings = crate::settings::for_root(cx, root);
    let patterns = TodoPatterns::from_setting(settings.weep_todo_patterns().as_deref());
    let options = ScanOptions {
        exclude: settings.files_exclude(),
        search_big_files: settings.ff_search_in_big_unindexed_files(),
    };
    (patterns, options)
}

pub struct TodoTool {
    shell: ToolShell,
    root: PathBuf,
    files: Vec<FileMatches>,
    /// The patterns of the last scan, for one file's rescan.
    patterns: Option<TodoPatterns>,
    /// `weep.todo.patterns` as last read, to notice a change.
    setting: Option<Vec<String>>,
    /// The first scan was asked for (the tool was drawn).
    started: bool,
    /// A scan has landed: before that the tool shows no empty state.
    scanned: bool,
    scanning: bool,
    error: Option<String>,
    generation: u64,
    cancel: Arc<AtomicBool>,
    /// One file's rescan waiting for the edits to rest, by path.
    rescans: HashMap<PathBuf, Task<()>>,
    collapsed: HashSet<PathBuf>,
    selected: Option<ResultRow>,
    overrides: Overrides,
    scroll: ScrollHandle,
    width: Rc<Shared<f32>>,
    tui_scroll: RowScroll,
    tui_reveal: Option<usize>,
}

impl EventEmitter<TodoEvent> for TodoTool {}

impl Focusable for TodoTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

fn bind_keys(cx: &mut App) {
    static BOUND: AtomicBool = AtomicBool::new(false);
    if BOUND.swap(true, Ordering::SeqCst) {
        return;
    }
    let ctx = Some("TodoTool");
    cx.bind_keys([
        KeyBinding::new("up", PopupUp, ctx),
        KeyBinding::new("down", PopupDown, ctx),
        KeyBinding::new("enter", PopupConfirm, ctx),
    ]);
}

/// Nothing found (WEEP's words: Fleet has no such tool).
fn nothing(cx: &mut Context<TodoTool>) -> EmptyState {
    let this = cx.weak_entity();
    EmptyState {
        icon: "expui/toolwindows/todo",
        // `□`: the tui font has no `☐` (rule 3).
        glyph: "□",
        title: "No TODO items",
        description: "TODO and FIXME comments in the workspace's files are listed here",
        button: Some(EmptyButton {
            id: "todo-refresh-empty",
            label: "Refresh",
            chord: crate::keymap::hint_for(cx, "weep/todo/refresh"),
            on_click: Rc::new(move |_, cx| {
                let _ = this.update(cx, |this, cx| this.refresh(cx));
            }),
        }),
    }
}

impl TodoTool {
    pub fn new(root: PathBuf, overrides: Overrides, cx: &mut Context<Self>) -> Self {
        bind_keys(cx);
        // A change of `weep.todo.patterns` scans again (once scanned).
        cx.observe_global::<crate::settings::AppSettings>(|this, cx| {
            let setting = crate::settings::for_root(cx, &this.root).weep_todo_patterns();
            if setting != this.setting && this.scanned {
                this.refresh(cx);
            }
        })
        .detach();
        TodoTool {
            shell: ToolShell::new(cx),
            root,
            files: Vec::new(),
            patterns: None,
            setting: None,
            started: false,
            scanned: false,
            scanning: false,
            error: None,
            generation: 0,
            cancel: Arc::default(),
            rescans: HashMap::new(),
            collapsed: HashSet::new(),
            selected: None,
            overrides,
            scroll: ScrollHandle::new(),
            width: Rc::default(),
            tui_scroll: RowScroll::default(),
            tui_reveal: None,
        }
    }

    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    /// Whether a scan has run (the tool follows edits only then).
    pub fn is_scanned(&self) -> bool {
        self.scanned
    }

    /// Scans the whole workspace again; one still running is cancelled.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.started = true;
        self.generation += 1;
        self.cancel.store(true, Ordering::Relaxed);
        self.rescans.clear();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();
        self.setting = crate::settings::for_root(cx, &self.root).weep_todo_patterns();
        let (patterns, options) = settings_for(&self.root, cx);
        let patterns = match patterns {
            Ok(p) => p,
            Err(message) => {
                self.error = Some(message);
                self.files.clear();
                self.patterns = None;
                self.scanning = false;
                self.scanned = true;
                self.selected = None;
                cx.notify();
                return;
            }
        };
        self.error = None;
        self.patterns = Some(patterns.clone());
        self.scanning = true;
        let root = self.root.clone();
        let overrides = (self.overrides)(cx);
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    scan(
                        &root,
                        &patterns,
                        &options,
                        &overrides,
                        &comments_of,
                        &|| cancel.load(Ordering::Relaxed),
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(files) = found else { return };
                if this.generation != generation {
                    return;
                }
                this.files = files;
                this.scanning = false;
                this.scanned = true;
                this.keep_selection();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// An open file was edited or saved: it alone is scanned again once
    /// its edits rest, with `text` (its document's).
    pub fn file_changed(&mut self, path: PathBuf, text: String, cx: &mut Context<Self>) {
        if !self.scanned || !path.starts_with(&self.root) {
            return;
        }
        let Some(patterns) = self.patterns.clone() else {
            return;
        };
        let generation = self.generation;
        let key = path.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(RESCAN_MS))
                .await;
            let scanned = path.clone();
            let found = cx
                .background_spawn(async move { scan_file(&patterns, &path, &text, &comments_of) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.rescans.remove(&scanned);
                // A whole scan since reads the file itself.
                if this.generation != generation {
                    return;
                }
                put_file(&mut this.files, &scanned, found);
                this.keep_selection();
                cx.notify();
            });
        });
        self.rescans.insert(key, task);
    }

    fn rows(&self) -> Vec<ResultRow> {
        result_rows(&self.files, &self.root, false, &|p| {
            self.collapsed.contains(p)
        })
    }

    /// The selection stays on its row when the list still has it, else
    /// goes to the first.
    fn keep_selection(&mut self) {
        let rows = self.rows();
        if !self.selected.as_ref().is_some_and(|s| rows.contains(s)) {
            self.selected = rows.first().cloned();
        }
    }

    fn total(&self) -> usize {
        self.files.iter().map(FileMatches::count).sum()
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let rows = self.rows();
        if rows.is_empty() {
            return;
        }
        let pos = self
            .selected
            .as_ref()
            .and_then(|s| rows.iter().position(|r| r == s))
            .map(|p| p as isize)
            .unwrap_or(-1);
        let next = (pos + delta).clamp(0, rows.len() as isize - 1) as usize;
        self.selected = Some(rows[next].clone());
        self.scroll.scroll_to_item(next);
        self.tui_reveal = Some(next);
        cx.notify();
    }

    fn up(&mut self, _: &PopupUp, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, cx);
    }

    fn down(&mut self, _: &PopupDown, _: &mut Window, cx: &mut Context<Self>) {
        self.step(1, cx);
    }

    fn confirm(&mut self, _: &PopupConfirm, _: &mut Window, cx: &mut Context<Self>) {
        self.open_selected(false, cx);
    }

    fn activate(&mut self, row: ResultRow, split: bool, cx: &mut Context<Self>) {
        self.selected = Some(row);
        self.open_selected(split, cx);
    }

    /// A match opens; a file row folds or unfolds.
    fn open_selected(&mut self, split: bool, cx: &mut Context<Self>) {
        let Some(row) = self.selected.clone() else {
            return;
        };
        if let ResultRow::Match {
            file, line, range, ..
        } = row
        {
            let file = &self.files[file];
            let line = &file.lines[line];
            cx.emit(TodoEvent::OpenMatch {
                path: file.path.clone(),
                row: line.row,
                range: line.ranges.get(range).cloned().unwrap_or(0..0),
                split,
            });
        } else if let Some(key) = fold_key(&self.files, &row) {
            if !self.collapsed.remove(&key) {
                self.collapsed.insert(key);
            }
        }
        cx.notify();
    }

    fn result_list(&self, focused: bool, cx: &Context<Self>) -> ResultList<'_> {
        let entity = cx.entity();
        ResultList {
            id: "todo-row",
            root: &self.root,
            files: &self.files,
            collapsed: &self.collapsed,
            selected: self.selected.as_ref(),
            focused,
            width: self.width.get(),
            on_click: Rc::new(move |row, split, cx| {
                entity.update(cx, |this, cx| this.activate(row, split, cx))
            }),
        }
    }

    /// The counter: a pattern's error, or the Search tool's words once a
    /// scan has landed.
    fn counter(&self, theme: &Theme) -> (SharedString, gpui::Hsla) {
        if let Some(err) = &self.error {
            return (err.clone().into(), theme.text_dangerous);
        }
        if !self.scanned {
            return ("".into(), theme.line_number);
        }
        (
            counter(self.total(), self.files.len()).into(),
            theme.line_number,
        )
    }
}

impl Render for TodoTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The first scan waits for the tool to be shown.
        if !self.started {
            self.refresh(cx);
        }
        let root = self
            .shell
            .root("TodoTool", cx)
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::confirm));
        let empty = self.scanned && !self.scanning && self.error.is_none() && self.files.is_empty();
        if empty {
            let state = self.shell.empty(nothing(cx), cx);
            return root.child(state);
        }
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(window, cx)
        } else {
            self.render_fleet(window, cx)
        };
        root.child(body)
    }
}

impl TodoTool {
    /// The Search tool's counter row and result list, the refresh button
    /// where its sliders button is.
    fn render_fleet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let (counter, counter_color) = self.counter(&theme);
        let refresh = div()
            .id("todo-refresh")
            .size(px(m.search_sliders_button))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(m.button_radius))
            .cursor_pointer()
            .hover(|s| s.bg(theme.ghost_hovered))
            .tooltip(Tooltip::text("Refresh"))
            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)))
            .child(icon(
                "expui/general/refresh",
                m.icon_size,
                theme.icon_primary,
            ));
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
            .child(refresh);
        let list = self.result_list(self.shell.focus_handle().is_focused(window), cx);
        let rows: Vec<_> = self
            .rows()
            .into_iter()
            .enumerate()
            .map(|(ix, row)| list.row(ix, &row, &theme, &m))
            .collect();
        let width = self.width.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .child(
                div()
                    .flex_shrink_0()
                    .pl(px(m.search_tool_chevron_x))
                    .pr(px(m.panel_pad_x))
                    .child(counter_row),
            )
            .child(
                div()
                    .id("todo-results")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .mt(px(m.search_results_top))
                    .px(px(m.panel_pad_x))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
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
                    .children(rows),
            )
            .into_any_element()
    }

    /// A rule with the counter set in and `[Refresh]` at its right end (the
    /// Problems tool's `[Sort]`: the tui font has no `↻`, rule 3), then the
    /// rows that fit, moved by whole rows.
    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let (cols, fit) = self.shell.tui_grid();
        let (counter, counter_color) = self.counter(&theme);
        let refresh = div()
            .id("todo-refresh")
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
            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)))
            .child("[Refresh]");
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
        .child(refresh);
        let all_rows = self.rows();
        let total = all_rows.len();
        let visible = if fit == 0 {
            total
        } else {
            fit.saturating_sub(1).max(1)
        };
        let reveal = self.tui_reveal.take();
        crate::file_tree::reveal_rows(&mut self.tui_scroll, reveal, total, visible);
        self.tui_scroll.top = self.tui_scroll.top.min(total.saturating_sub(visible));
        let top = self.tui_scroll.top;
        let bar = {
            let entity = cx.entity();
            self.shell
                .tui_bars()
                .add(top, visible, total, move |to, cx| {
                    entity.update(cx, |this, cx| {
                        this.tui_scroll.top = to;
                        cx.notify();
                    })
                })
        };
        let list = self.result_list(self.shell.focus_handle().is_focused(window), cx);
        let rows: Vec<AnyElement> = all_rows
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
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(heading)
            .child(
                div()
                    .id("todo-results")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_scroll_wheel(cx.listener(move |this, e, _, cx| {
                        if this.tui_scroll.wheel(e, cell, total, visible) {
                            cx.notify();
                        }
                    }))
                    .child(bar)
                    .children(rows),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(path: &str, text: &str) -> Vec<String> {
        let patterns = TodoPatterns::default();
        weep_search::todo::scan_text(&patterns, text, &comments_of(Path::new(path), text))
            .into_iter()
            .map(|l| l.text.trim().to_string())
            .collect()
    }

    /// A grammar's tree, else the row's marks, else every match.
    #[test]
    fn a_files_comments_come_from_what_weep_knows_of_its_language() {
        let rust = "// TODO a\nfn todo() { let s = \"TODO\"; } /* FIXME b */\n";
        assert_eq!(
            kept("src/x.rs", rust),
            ["// TODO a", "fn todo() { let s = \"TODO\"; } /* FIXME b */"]
        );
        assert_eq!(
            kept("x.ts", "const todo = 'TODO'; // fixme\n"),
            ["const todo = 'TODO'; // fixme"]
        );
        assert!(kept("x.ts", "const todo = 'TODO';\n").is_empty());
        assert_eq!(kept("Cargo.toml", "a = \"TODO\" # TODO\n").len(), 1);
        assert_eq!(kept("q.sql", "select 'todo'; -- TODO\n").len(), 1);
        assert_eq!(
            kept("README.md", "TODO prose\n<!-- TODO -->\n"),
            ["<!-- TODO -->"]
        );
        // JSON has no comments: none counts.
        assert!(kept("package.json", "{\"todo\": \"TODO\"}\n").is_empty());
        // No grammar and no marks, or no known language: every match.
        assert_eq!(kept("t.csv", "id,todo\n").len(), 1);
        assert_eq!(kept("notes.txt", "TODO one\nfixme two\n").len(), 2);
    }
}
