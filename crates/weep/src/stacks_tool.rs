//! The Parallel Stacks tool (M9, the dap lane; `docs/rust-tools.md`): every
//! thread's stack of the stopped debug session, the frames threads share
//! drawn once, in the right panel. Fleet has none; RustRover draws a graph
//! of boxes, WEEP a tree (words and sizes are estimates, `docs/fleet-probe.md`
//! M9; the rows are the Debug tool's).
//!
//! On each stop the client fetches every thread's stack in one go
//! (`Client::all_stacks`) and `weep_dap::parallel_stacks` merges them: a
//! group is a run of frames the same threads go through, outermost first,
//! headed by its threads (`3 threads: 2, 3, 4`); where the threads part,
//! each part is a child group one level in. A frame row reads `function
//! file:line` (the first thread's line, `…` when the threads' lines
//! differ); a click on it selects that thread and frame in the Debug tool
//! (and the editor follows), the selected one highlighted as there.
//!
//! The rows are a plain function ([`stack_rows`]), tested below.

use crate::debug_tool::Follow;
use crate::debugger::DebugSession;
use crate::empty_state::EmptyState;
use crate::memory_tool::{clip, styled, Tint};
use crate::rust_tools::{ToolEvent, ToolShell};
use crate::skin::{Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable,
    Render, ScrollHandle, Window,
};
use std::ops::Range;
use weep_dap::{parallel_stacks, Response, StackGroup, Thread, ThreadStack};

/// One row of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StackRow {
    /// A group's head: its threads.
    Threads { depth: usize, label: String },
    Frame {
        depth: usize,
        /// The function, as the adapter names it.
        name: String,
        /// `main.rs:14`, `main.rs:…` when the threads' lines differ, empty
        /// without a file.
        place: String,
        /// The thread and frame a click selects.
        thread: i64,
        frame_id: i64,
        /// The frame ids of every thread at this row, to find the selected.
        frame_ids: Vec<i64>,
        /// Library code (no file in the workspace): drawn dimmer.
        library: bool,
    },
}

/// A function's name without the legacy mangling's hash
/// (`m9fx::worker::h2a2a595c142a8b24` reads `m9fx::worker`).
pub fn short_name(name: &str) -> &str {
    match name.rsplit_once("::h") {
        Some((head, hash)) if hash.len() == 16 && hash.chars().all(|c| c.is_ascii_hexdigit()) => {
            head
        }
        _ => name,
    }
}

/// A thread's short name in a head: its index in the threads list (as the
/// Debug tool numbers them) and its name when it has one other than the
/// program's.
fn thread_name(id: i64, threads: &[Thread]) -> String {
    match threads.iter().position(|t| t.id == id) {
        Some(ix) => (ix + 1).to_string(),
        None => id.to_string(),
    }
}

/// The groups as rows, depth first; `library` tells library frames.
pub fn stack_rows(
    forest: &[StackGroup],
    threads: &[Thread],
    library: &dyn Fn(&weep_dap::StackFrame) -> bool,
) -> Vec<StackRow> {
    let mut rows = Vec::new();
    for g in forest {
        push_group(g, 0, threads, library, &mut rows);
    }
    rows
}

fn push_group(
    g: &StackGroup,
    depth: usize,
    threads: &[Thread],
    library: &dyn Fn(&weep_dap::StackFrame) -> bool,
    rows: &mut Vec<StackRow>,
) {
    let names: Vec<String> = g.threads.iter().map(|t| thread_name(*t, threads)).collect();
    // Estimate: the words.
    let label = match g.threads.len() {
        1 => {
            let name = threads
                .iter()
                .find(|t| t.id == g.threads[0])
                .map(|t| t.name.as_str())
                .unwrap_or("");
            format!("Thread {} \"{name}\"", names[0])
        }
        n => format!("{n} threads: {}", names.join(", ")),
    };
    rows.push(StackRow::Threads { depth, label });
    for f in &g.frames {
        let (thread, first) = &f.frames[0];
        let place = match &first.path {
            Some(path) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let same = f.frames.iter().all(|(_, x)| x.line == first.line);
                if same {
                    format!("{name}:{}", first.line + 1)
                } else {
                    format!("{name}:…")
                }
            }
            None => String::new(),
        };
        rows.push(StackRow::Frame {
            depth,
            name: short_name(&f.name).to_string(),
            place,
            thread: *thread,
            frame_id: first.id,
            frame_ids: f.frames.iter().map(|(_, x)| x.id).collect(),
            library: library(first),
        });
    }
    for c in &g.children {
        push_group(c, depth + 1, threads, library, rows);
    }
}

/// A row's text in `indent`-wide levels and its colours.
pub fn row_text(row: &StackRow, indent: usize) -> (String, Vec<(Range<usize>, Tint)>) {
    match row {
        StackRow::Threads { depth, label } => {
            let pad = " ".repeat(depth * indent);
            let text = format!("{pad}{label}");
            let len = text.len();
            (text, vec![(pad.len()..len, Tint::Secondary)])
        }
        StackRow::Frame {
            depth,
            name,
            place,
            library,
            ..
        } => {
            let pad = " ".repeat(depth * indent + indent);
            let mut text = format!("{pad}{name}");
            let mut runs = Vec::new();
            if *library {
                runs.push((pad.len()..text.len(), Tint::Secondary));
            }
            if !place.is_empty() {
                let start = text.len() + 2;
                text.push_str("  ");
                text.push_str(place);
                runs.push((start..text.len(), Tint::Secondary));
            }
            (text, runs)
        }
    }
}

pub struct StacksTool {
    shell: ToolShell,
    follow: Follow,
    /// The stop the stacks were read at.
    read_at: Option<u64>,
    stacks: Vec<ThreadStack>,
    error: Option<String>,
    scroll: ScrollHandle,
    tui_scroll: RowScroll,
    /// The tui skin's (total, visible) rows as last laid out, for the keys.
    tui_extent: std::rc::Rc<std::cell::Cell<(usize, usize)>>,
}

impl EventEmitter<ToolEvent> for StacksTool {}

impl Focusable for StacksTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

/// The tool with nothing to show.
fn nothing() -> EmptyState {
    EmptyState {
        icon: "weep/stacks",
        glyph: "⋮",
        title: "Parallel Stacks",
        description: "Stop in a debug session to see every thread's stack, shared frames once",
        button: None,
    }
}

impl StacksTool {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let follow = Follow::start(|t: &mut StacksTool| &mut t.follow, Self::switched, cx);
        StacksTool {
            shell: ToolShell::new(cx),
            follow,
            read_at: None,
            stacks: Vec::new(),
            error: None,
            scroll: ScrollHandle::new(),
            tui_scroll: RowScroll::default(),
            tui_extent: Default::default(),
        }
    }

    /// The focus, the tui grid and the tui scroll bars (`rust_tools.rs`).
    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    fn switched(&mut self, _cx: &mut Context<Self>) {
        self.read_at = None;
        self.stacks.clear();
        self.error = None;
    }

    fn session(&self, cx: &App) -> Option<Entity<DebugSession>> {
        self.follow
            .session
            .clone()
            .filter(|s| s.read(cx).state.is_stopped())
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx) else {
            return;
        };
        let stop = session.read(cx).stop_count;
        if self.read_at == Some(stop) {
            return;
        }
        self.read_at = Some(stop);
        let Some(rx) = session.update(cx, |s, _| s.request(|c| c.all_stacks())) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let answer = rx.await;
            let _ = this.update(cx, |this, cx| {
                if this.read_at != Some(stop) {
                    return;
                }
                match answer {
                    Ok(Ok(Response::AllStacks(stacks))) => {
                        this.stacks = stacks;
                        this.error = None;
                    }
                    Ok(Err(e)) => this.error = Some(e),
                    _ => this.error = Some("The adapter gave no stacks".into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn rows(&self, cx: &App) -> Vec<StackRow> {
        let threads = self
            .follow
            .session
            .as_ref()
            .map(|s| s.read(cx).threads.clone())
            .unwrap_or_default();
        // Thread order as the Debug tool lists them, ids for the rest.
        let mut names = threads;
        for st in &self.stacks {
            if !names.iter().any(|t| t.id == st.thread.id) {
                names.push(st.thread.clone());
            }
        }
        let session = self.follow.session.clone();
        let library = move |f: &weep_dap::StackFrame| {
            session
                .as_ref()
                .is_some_and(|s| s.read(cx).is_library_frame(f))
        };
        stack_rows(&parallel_stacks(&self.stacks), &names, &library)
    }

    /// The selected frame's id in the session, to highlight its row.
    fn selected_frame(&self, cx: &App) -> Option<i64> {
        self.session(cx).and_then(|s| s.read(cx).frame_id())
    }

    fn click(&mut self, row: &StackRow, cx: &mut Context<Self>) {
        let (
            Some(session),
            StackRow::Frame {
                thread, frame_id, ..
            },
        ) = (self.session(cx), row)
        else {
            return;
        };
        let (thread, frame_id) = (*thread, *frame_id);
        session.update(cx, |s, cx| s.select_thread_frame(thread, frame_id, cx));
    }
}

impl Render for StacksTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(cx);
        // The stacks scroll by Fleet's list keys (the sweep: nothing moved).
        let m = *cx.global::<crate::theme::Metrics>();
        let scroller = crate::list::skin_scroller(
            cx.entity(),
            self.scroll.clone(),
            m.tree_row_height,
            self.tui_extent.clone(),
            |t: &mut StacksTool| &mut t.tui_scroll,
        );
        let root = self
            .shell
            .list_root("StacksTool", cx)
            .map(|d| crate::list::scroll_keys(d, None, scroller));
        if self.session(cx).is_none() || (self.stacks.is_empty() && self.error.is_none()) {
            let empty = self.shell.empty(nothing(), cx);
            return root.child(empty);
        }
        let rows = self.rows(cx);
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(rows, window, cx)
        } else {
            self.render_fleet(rows, window, cx)
        };
        root.child(body)
    }
}

impl StacksTool {
    fn render_fleet(
        &mut self,
        rows: Vec<StackRow>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let selected = self.selected_frame(cx);
        let mut children: Vec<AnyElement> = Vec::new();
        if let Some(e) = &self.error {
            children.push(
                div()
                    .px(px(m.debug_row_pad))
                    .text_color(theme.text_dangerous)
                    .child(e.clone())
                    .into_any_element(),
            );
        }
        for (ix, row) in rows.into_iter().enumerate() {
            let (depth, is_frame) = match &row {
                StackRow::Threads { depth, .. } => (*depth, false),
                StackRow::Frame { depth, .. } => (*depth, true),
            };
            let current = matches!(&row, StackRow::Frame { frame_ids, .. }
                if selected.is_some_and(|s| frame_ids.contains(&s)));
            let (text, runs) = row_text(&row, 0);
            let indent = m.debug_indent * (depth + usize::from(is_frame)) as f32;
            let clicked = row.clone();
            children.push(
                div()
                    .id(("stacks-row", ix))
                    .flex_shrink_0()
                    .h(px(m.tree_row_height))
                    .py(px(m.tree_row_inset))
                    .px(px(m.debug_row_pad))
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .pl(px(m.debug_row_pad + indent))
                            .rounded(px(m.tree_row_radius))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .when(current, |d| d.bg(theme.list_bg_selected))
                            .when(is_frame && !current, |d| {
                                d.cursor_pointer().hover(|d| d.bg(theme.list_bg_hovered))
                            })
                            .when(!is_frame, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                            .child(styled(text, &runs, &theme)),
                    )
                    .when(is_frame, |d| {
                        d.on_click(cx.listener(move |t, _, _, cx| t.click(&clicked, cx)))
                    })
                    .into_any_element(),
            );
        }
        div()
            .id("stacks")
            .size_full()
            .pt(px(m.breakpoints_top))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(children)
            .into_any_element()
    }

    fn render_tui(
        &mut self,
        rows: Vec<StackRow>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let cell = Cell::current(cx);
        let (cols, grid_rows) = self.shell.tui_grid();
        let selected = self.selected_frame(cx);
        let visible = grid_rows.saturating_sub(1 + usize::from(self.error.is_some()));
        let total = rows.len();
        self.tui_extent.set((total, visible));
        self.tui_scroll.top = self.tui_scroll.top.min(total.saturating_sub(visible));
        let top = self.tui_scroll.top;
        let lines: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .skip(top)
            .take(visible)
            .map(|(ix, row)| {
                let (text, runs) = row_text(&row, TUI_INDENT);
                let (text, runs) = clip(&text, &runs, cols);
                let current = matches!(&row, StackRow::Frame { frame_ids, .. }
                    if selected.is_some_and(|s| frame_ids.contains(&s)));
                let is_frame = matches!(row, StackRow::Frame { .. });
                div()
                    .id(("stacks-row", ix))
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .when(current, |d| d.bg(theme.list_bg_selected))
                    .when(is_frame, |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(move |t, _, _, cx| t.click(&row, cx)))
                    })
                    .child(styled(text, &runs, &theme))
                    .into_any_element()
            })
            .collect();
        let error = self.error.clone().map(|e| {
            div()
                .h(px(cell.h))
                .text_color(theme.text_dangerous)
                .child(crate::skin::fit_text(&e, cols))
        });
        div()
            .flex()
            .flex_col()
            .children(error)
            .child(crate::git_tool::tui_list(
                "stacks-rows",
                &cx.entity(),
                |this: &mut StacksTool| &mut this.tui_scroll,
                top,
                total,
                cols,
                visible,
                div().flex().flex_col().children(lines).into_any_element(),
                cell,
                &self.shell.tui_bars(),
            ))
            .into_any_element()
    }
}

/// The tree's indent per level in the tui skin, in cells (the Debug tool's).
const TUI_INDENT: usize = 2;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use weep_dap::StackFrame;

    fn frame(id: i64, name: &str, line: usize) -> StackFrame {
        StackFrame {
            id,
            name: name.into(),
            path: name
                .starts_with("app::")
                .then(|| PathBuf::from("/src/main.rs")),
            line,
            column: 0,
            presentation_hint: None,
        }
    }

    fn stack(thread: i64, frames: &[(&str, usize)]) -> ThreadStack {
        ThreadStack {
            thread: Thread {
                id: thread,
                name: "app".into(),
            },
            frames: frames
                .iter()
                .enumerate()
                .map(|(i, (n, l))| frame(thread * 10 + i as i64, n, *l))
                .collect(),
        }
    }

    #[test]
    fn names_lose_their_hash() {
        assert_eq!(
            short_name("m9fx::worker::h2a2a595c142a8b24"),
            "m9fx::worker"
        );
        assert_eq!(
            short_name("std::rt::lang_start_internal"),
            "std::rt::lang_start_internal"
        );
        assert_eq!(short_name("a::hello"), "a::hello");
    }

    #[test]
    fn groups_become_rows_with_their_threads() {
        let stacks = vec![
            stack(100, &[("app::main", 21), ("_start", 0)]),
            stack(200, &[("sleep", 0), ("app::worker", 32), ("clone", 0)]),
            stack(300, &[("sleep", 0), ("app::worker", 29), ("clone", 0)]),
        ];
        let threads: Vec<Thread> = stacks.iter().map(|s| s.thread.clone()).collect();
        let rows = stack_rows(&parallel_stacks(&stacks), &threads, &|f| f.path.is_none());
        let text: Vec<String> = rows.iter().map(|r| row_text(r, 2).0).collect();
        assert_eq!(
            text,
            vec![
                "Thread 1 \"app\"",
                "  _start",
                "  app::main  main.rs:22",
                "2 threads: 2, 3",
                "  clone",
                "  app::worker  main.rs:…",
                "  sleep",
            ]
        );
        // A click on a shared frame selects the first thread's frame.
        let StackRow::Frame {
            thread,
            frame_id,
            frame_ids,
            ..
        } = &rows[5]
        else {
            panic!()
        };
        assert_eq!((*thread, *frame_id), (200, 2001));
        assert_eq!(frame_ids, &vec![2001, 3001]);
    }
}
