//! The Snapshots tool (M10, the history lane): Fleet's
//! `new-snapshots-tool` / `jump-to-snapshots-tool`, "to inspect the local
//! history snapshots" (`fleet.plugins.localHistory.frontend`'s
//! documentation.yaml). The store is `weep-history`; the workspace answers
//! the tool's events (`workspace/snapshots.rs`).
//!
//! Fleet builds the tool on a commit list (`LocalHistoryCommitList`, with
//! row menus, a restore button and file plaques by their class names; no
//! shot shows it), so the rows here are the History tool's commit rows
//! (`git_commit_*`): a dot, the files the snapshot changed as the first
//! line (`weep_history::summary`) and its time in Fleet's date form as the
//! second. Newest first, for the whole workspace.
//!
//! - A click selects a row and opens the snapshot against the workspace as
//!   a diff tab; Up and Down move, Enter opens.
//! - The selected row shows a Restore button at its right (Fleet's
//!   `RestoreActionButton`; its place is an estimate); the right-click menu
//!   has Show Changes, Restore and Delete; the Delete key deletes.
//! - No snapshots: Fleet's empty tool with a button that takes one.
//!
//! The tui skin: one row per snapshot, `● summary … time`, the selected one
//! filled, `[ Restore ]` at its right end; the empty state as rows.

use crate::empty_state::{EmptyButton, EmptyState};
use crate::git_tool::tui_list;
use crate::rust_tools::ToolShell;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, ElementId, EventEmitter, FocusHandle, Focusable,
    KeyBinding, MouseButton, Pixels, Point, Render, ScrollHandle, SharedString, Window,
};
use std::rc::Rc;
use weep_history::Snapshot;

gpui::actions!(snapshots_tool, [DeleteSnapshot]);

/// What the tool asks of the workspace, by snapshot id.
#[derive(Clone, Debug)]
pub enum SnapshotsEvent {
    /// Show the snapshot against the workspace.
    Open(String),
    Restore(String),
    Delete(String),
    /// The row's menu at this window position.
    Menu(String, Point<Pixels>),
    /// The empty state's button: take a snapshot now.
    Make,
}

pub struct SnapshotsTool {
    shell: ToolShell,
    snapshots: Vec<Snapshot>,
    /// The list has been read once (before that the tool shows nothing,
    /// not the empty state).
    loaded: bool,
    selected: usize,
    scroll: ScrollHandle,
    tui_scroll: RowScroll,
    reveal: bool,
}

impl EventEmitter<SnapshotsEvent> for SnapshotsTool {}

impl Focusable for SnapshotsTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

fn bind_keys(cx: &mut App) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BOUND: AtomicBool = AtomicBool::new(false);
    if BOUND.swap(true, Ordering::SeqCst) {
        return;
    }
    let ctx = Some("SnapshotsTool");
    cx.bind_keys([
        KeyBinding::new("delete", DeleteSnapshot, ctx),
        KeyBinding::new("backspace", DeleteSnapshot, ctx),
    ]);
}

/// The tool with no snapshot (estimate: Fleet's words unseen).
fn nothing(cx: &mut Context<SnapshotsTool>) -> EmptyState {
    let this = cx.weak_entity();
    EmptyState {
        icon: "weep/snapshot",
        // `◶`: the tui font has `◶` and not `◷` (rule 3).
        glyph: "◶",
        title: "No snapshots",
        description: "Make a local history snapshot to keep the workspace as it is now",
        button: Some(EmptyButton {
            id: "snapshots-make",
            label: "Make Snapshot",
            chord: crate::keymap::hint_for(cx, "local-history/make-snapshot"),
            on_click: Rc::new(move |_, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(SnapshotsEvent::Make));
            }),
        }),
    }
}

impl SnapshotsTool {
    pub fn new(cx: &mut Context<Self>) -> Self {
        bind_keys(cx);
        SnapshotsTool {
            shell: ToolShell::new(cx),
            snapshots: Vec::new(),
            loaded: false,
            selected: 0,
            scroll: ScrollHandle::new(),
            tui_scroll: RowScroll::default(),
            reveal: false,
        }
    }

    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    /// The list read from the store, newest first; the selection stays on
    /// its snapshot when it is still there, else on the newest.
    pub fn set_snapshots(&mut self, snapshots: Vec<Snapshot>, cx: &mut Context<Self>) {
        let was = self.snapshots.get(self.selected).map(|s| s.id.clone());
        let first = self.snapshots.first().map(|s| s.id.clone());
        self.snapshots = snapshots;
        self.loaded = true;
        let new_first = self.snapshots.first().map(|s| s.id.clone());
        self.selected = if new_first != first {
            0
        } else {
            was.and_then(|id| self.snapshots.iter().position(|s| s.id == id))
                .unwrap_or(self.selected)
                .min(self.snapshots.len().saturating_sub(1))
        };
        self.reveal = true;
        cx.notify();
    }

    /// M12: every snapshot, newest first (Goto's snapshot rows).
    pub fn snapshots(&self) -> &[Snapshot] {
        &self.snapshots
    }

    /// M12: Goto chose snapshot `id`: its row selected and in view.
    pub fn select_id(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(ix) = self.snapshots.iter().position(|s| s.id == id) {
            self.selected = ix;
            self.reveal = true;
            cx.notify();
        }
    }

    pub fn snapshot(&self, id: &str) -> Option<&Snapshot> {
        self.snapshots.iter().find(|s| s.id == id)
    }

    fn selected_id(&self) -> Option<String> {
        self.snapshots.get(self.selected).map(|s| s.id.clone())
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_id() {
            cx.emit(SnapshotsEvent::Open(id));
        }
    }

    fn delete(&mut self, _: &DeleteSnapshot, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_id() {
            cx.emit(SnapshotsEvent::Delete(id));
        }
    }

    fn click(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix;
        if let Some(id) = self.selected_id() {
            cx.emit(SnapshotsEvent::Open(id));
        }
        cx.notify();
    }

    fn menu(&mut self, ix: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.selected = ix;
        if let Some(id) = self.selected_id() {
            cx.emit(SnapshotsEvent::Menu(id, at));
        }
        cx.notify();
    }

    fn restore_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_id() {
            cx.emit(SnapshotsEvent::Restore(id));
        }
    }
}

impl crate::list::ListKeys for SnapshotsTool {
    fn list_len(&mut self, _: &mut Context<Self>) -> usize {
        self.snapshots.len()
    }
    fn list_cursor(&mut self, _: &mut Context<Self>) -> Option<usize> {
        Some(self.selected)
    }
    fn list_set_cursor(&mut self, ix: usize, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = ix;
        self.reveal = true;
        cx.notify();
    }
    fn list_confirm(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.confirm(cx);
    }
    fn list_context_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected < self.snapshots.len() {
            let at = self.shell.anchor.at(window.mouse_position());
            self.menu(self.selected, at, cx);
        }
    }
}

impl Render for SnapshotsTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.selected >= self.snapshots.len() {
            self.selected = self.snapshots.len().saturating_sub(1);
        }
        let root = crate::list::keys(self.shell.list_root("SnapshotsTool", cx), cx)
            .on_action(cx.listener(Self::delete));
        if !self.loaded {
            return root;
        }
        if self.snapshots.is_empty() {
            let empty = self.shell.empty(nothing(cx), cx);
            return root.child(empty);
        }
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(window, cx)
        } else {
            self.render_fleet(window, cx)
        };
        root.child(body)
    }
}

impl SnapshotsTool {
    fn render_fleet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        let anchor = self.shell.anchor.clone();
        if self.reveal {
            self.reveal = false;
            self.scroll.scroll_to_item(self.selected);
        }
        let selected = self.selected;
        let rows: Vec<AnyElement> = self
            .snapshots
            .iter()
            .enumerate()
            .map(|(ix, s)| {
                let is_selected = ix == selected;
                let click = entity.clone();
                let menu = entity.clone();
                let restore = entity.clone();
                let time = weep_history::format_time(s.time, s.offset);
                div()
                    .id(ElementId::NamedInteger("snapshot".into(), ix as u64))
                    .h(px(m.git_commit_row))
                    .flex_shrink_0()
                    .relative()
                    .pl(px(m.git_commit_text_x))
                    .pr(px(m.debug_row_pad))
                    .flex()
                    .items_center()
                    .rounded(px(m.tree_row_radius))
                    .cursor_pointer()
                    .when(is_selected && focused, |d| d.bg(theme.list_bg_focused))
                    .when(is_selected && !focused, |d| d.bg(theme.list_bg_selected))
                    .when(!is_selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                    .on_click(move |_, _, cx| click.update(cx, |this, cx| this.click(ix, cx)))
                    .on_mouse_down(MouseButton::Right, move |e, _, cx| {
                        let at = e.position;
                        menu.update(cx, |this, cx| this.menu(ix, at, cx));
                    })
                    .when(is_selected, |d| d.child(anchor.child()))
                    .child(
                        div()
                            .absolute()
                            .left(px(m.git_commit_dot_x))
                            .top(px((m.git_commit_row - m.git_commit_dot) / 2.))
                            .size(px(m.git_commit_dot))
                            .rounded_full()
                            .bg(theme.text_tertiary),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(m.git_commit_line))
                                    .flex()
                                    .items_center()
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_color(theme.text_primary)
                                    .child(SharedString::from(weep_history::summary(s))),
                            )
                            .child(
                                div()
                                    .h(px(m.git_commit_line))
                                    .flex()
                                    .items_center()
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_color(theme.text_secondary)
                                    .child(SharedString::from(time)),
                            ),
                    )
                    .when(is_selected, |d| {
                        d.child(
                            crate::dialog::button(
                                ElementId::NamedInteger("snapshot-restore".into(), ix as u64),
                                "Restore".into(),
                                crate::dialog::ButtonKind::Secondary,
                                false,
                                &theme,
                                &m,
                            )
                            .flex_shrink_0()
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                restore.update(cx, |this, cx| this.restore_selected(cx));
                            }),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        div()
            .id("snapshots")
            .size_full()
            .pt(px(m.git_field_top))
            .px(px(m.panel_pad_x))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .children(rows)
            .into_any_element()
    }

    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let cell = Cell::current(cx);
        let (cols, rows) = self.shell.tui_grid();
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        let anchor = self.shell.anchor.clone();
        let total = self.snapshots.len();
        if self.reveal {
            self.reveal = false;
            crate::file_tree::reveal_rows(&mut self.tui_scroll, Some(self.selected), total, rows);
        }
        self.tui_scroll.top = self.tui_scroll.top.min(total.saturating_sub(rows));
        let top = self.tui_scroll.top;
        let selected = self.selected;
        let children: Vec<AnyElement> = self
            .snapshots
            .iter()
            .enumerate()
            .skip(top)
            .take(rows)
            .map(|(ix, s)| {
                let is_selected = ix == selected;
                let click = entity.clone();
                let menu = entity.clone();
                let restore = entity.clone();
                let time = weep_history::format_time(s.time, s.offset);
                let button = if is_selected { "[ Restore ]" } else { "" };
                let tail = Cell::text_cols(&time) + 1 + Cell::text_cols(button) + 1;
                // A blank cell between the summary (its `…` when cut) and
                // the time.
                let room = cols.saturating_sub(3 + 1 + tail);
                let summary = skin::fit_text(&weep_history::summary(s), room);
                div()
                    .id(ElementId::NamedInteger(
                        "snapshot".into(),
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
                    .on_click(move |_, _, cx| click.update(cx, |this, cx| this.click(ix, cx)))
                    .on_mouse_down(MouseButton::Right, move |e, _, cx| {
                        let at = e.position;
                        menu.update(cx, |this, cx| this.menu(ix, at, cx));
                    })
                    .when(is_selected, |d| d.child(anchor.child()))
                    .child(
                        div()
                            .w(cell.cols(3))
                            .flex_shrink_0()
                            .text_color(theme.text_tertiary)
                            .child(" ● "),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(theme.list_text)
                            .child(SharedString::from(summary)),
                    )
                    .child(div().w(px(cell.w)).flex_shrink_0())
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(theme.list_text_secondary)
                            .child(SharedString::from(time)),
                    )
                    .child(div().w(px(cell.w)).flex_shrink_0())
                    .when(is_selected, |d| {
                        d.child(
                            skin::button("snapshot-restore", "Restore", false, &theme, cell)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    restore.update(cx, |this, cx| this.restore_selected(cx));
                                }),
                        )
                        .child(div().w(px(cell.w)).flex_shrink_0())
                    })
                    .into_any_element()
            })
            .collect();
        tui_list(
            "snapshots",
            &entity,
            |this: &mut SnapshotsTool| &mut this.tui_scroll,
            top,
            total,
            cols,
            rows,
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
}
