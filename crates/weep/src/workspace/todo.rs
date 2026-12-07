//! M12: the TODO tool in the workspace (`todo_tool.rs`).
//!
//! - `weep/todo/jump-to-tool` shows it (the bottom panel, where the IDEs
//!   keep theirs); `weep/todo/refresh` shows it and scans again.
//! - A row opens its match as the Search tool's do (Goto's text match).
//! - An open document edited or saved is scanned again alone; files
//!   created, moved or deleted scan the workspace again
//!   (`Workspace::files_changed`). Both only once the tool has scanned.

use super::*;
use crate::document::DocumentEvent;
use crate::goto::GotoTarget;
use crate::todo_tool::{TodoEvent, TodoTool};

pub(super) struct TodoState {
    pub(super) tool: Entity<TodoTool>,
}

impl TodoState {
    pub(super) fn new(root: PathBuf, cx: &mut Context<Workspace>) -> TodoState {
        let overrides = Workspace::overrides(cx);
        TodoState {
            tool: cx.new(|cx| TodoTool::new(root, overrides, cx)),
        }
    }
}

pub(super) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::todo_jump_to_tool))
        .on_action(cx.listener(Workspace::todo_refresh))
}

impl Workspace {
    pub(super) fn init_todo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tool = self.todo.tool.clone();
        cx.subscribe_in(&tool, window, Self::on_todo_event).detach();
    }

    fn on_todo_event(
        &mut self,
        _: &Entity<TodoTool>,
        event: &TodoEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TodoEvent::OpenMatch {
                path,
                row,
                range,
                split,
            } => self.open_goto_target(
                GotoTarget::TextMatch {
                    path: path.clone(),
                    row: *row,
                    range: range.clone(),
                },
                *split,
                window,
                cx,
            ),
        }
    }

    /// A document opened: its edits and saves reach the tool.
    pub(super) fn todo_document_opened(&mut self, doc: &Entity<Document>, cx: &mut Context<Self>) {
        cx.subscribe(doc, |this, doc, event: &DocumentEvent, cx| {
            if !matches!(event, DocumentEvent::Changed | DocumentEvent::Saved) {
                return;
            }
            if !this.todo.tool.read(cx).is_scanned() {
                return;
            }
            let (path, text) = {
                let doc = doc.read(cx);
                let Some(path) = doc.path.clone() else { return };
                (path, doc.buffer.text())
            };
            this.todo
                .tool
                .update(cx, |tool, cx| tool.file_changed(path, text, cx));
        })
        .detach();
    }

    /// Files came or went: the whole workspace again, once scanned.
    pub(super) fn todo_files_changed(&mut self, cx: &mut Context<Self>) {
        if self.todo.tool.read(cx).is_scanned() {
            self.todo_refresh_later(cx);
        }
    }

    /// `weep/todo/jump-to-tool`.
    fn todo_jump_to_tool(
        &mut self,
        _: &TodoJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::Todo, window, cx);
    }

    /// `weep/todo/refresh`.
    fn todo_refresh(&mut self, _: &TodoRefresh, window: &mut Window, cx: &mut Context<Self>) {
        self.jump_to_tool(Tool::Todo, window, cx);
        self.todo_refresh_later(cx);
    }

    /// A scan once this update of the workspace is over: the scan reads the
    /// open documents' unsaved text through the workspace
    /// (`Workspace::overrides`), which cannot be read while it is updated.
    fn todo_refresh_later(&mut self, cx: &mut Context<Self>) {
        let tool = self.todo.tool.clone();
        cx.defer(move |cx| tool.update(cx, |tool, cx| tool.refresh(cx)));
    }
}
