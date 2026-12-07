//! Call hierarchy in the workspace (M9, the lsp lane; `docs/rust-tools.md`):
//! `weep/call-hierarchy` asks the server about the function at the caret
//! (`textDocument/prepareCallHierarchy`) and shows its callers in the Call
//! Hierarchy tool (`hierarchy_tool.rs`, `self.rust_tools.hierarchy`); each
//! node the tool opens is asked for here (`callHierarchy/incomingCalls` or
//! `outgoingCalls`, through `weep_lsp::hierarchy`), and a row's click opens
//! its call site.
//!
//! M12: `weep/type-hierarchy` asks about the type at the caret
//! (`textDocument/prepareTypeHierarchy`) and shows its subtypes in the
//! same tool, whose button switches to the supertypes; asked of the first
//! server of the file that says it has a type hierarchy
//! (`Workspace::answering`), and where none does the action says so in a
//! notification and the tool is not shown.

use super::*;
use crate::hierarchy_tool::{Direction, HierarchyEvent};
use weep_lsp::hierarchy::{
    self as h, CallHierarchyIncomingCalls, CallHierarchyOutgoingCalls, TypeHierarchySubtypes,
    TypeHierarchySupertypes,
};

/// The call hierarchy's actions on the workspace's root.
pub(in crate::workspace) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::call_hierarchy))
        .on_action(cx.listener(Workspace::type_hierarchy))
        .on_action(cx.listener(Workspace::call_hierarchy_jump_to_tool))
}

impl Workspace {
    pub(in crate::workspace) fn init_hierarchy(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tool = self.rust_tools.hierarchy.clone();
        cx.subscribe(
            &tool,
            |this, tool, event: &HierarchyEvent, cx| match event {
                HierarchyEvent::Load {
                    node,
                    item,
                    direction,
                } => {
                    let generation = tool.read(cx).generation;
                    this.load_calls(tool, generation, *node, (**item).clone(), *direction, cx);
                }
                HierarchyEvent::Open(path, range) => {
                    let enc = this
                        .hierarchy_server()
                        .map(|ix| this.encoding_of(ix))
                        .unwrap_or_default();
                    let (chars, _) = this.target_range(path, *range, enc, cx);
                    this.record_history(cx);
                    this.goto_position(path.clone(), chars, cx);
                }
            },
        )
        .detach();
    }

    /// The server the hierarchy is asked of: the one that prepared it
    /// (its items' `data` is that server's own), while it runs and is
    /// ready. A server started again in its place is another process.
    fn hierarchy_server(&self) -> Option<usize> {
        let (id, root) = self.smart.hierarchy.as_ref()?;
        self.smart
            .servers
            .iter()
            .position(|s| s.row.id == *id && s.root == *root && !s.exited && s.ready)
    }

    fn load_calls(
        &mut self,
        tool: Entity<crate::hierarchy_tool::HierarchyTool>,
        generation: u64,
        node: usize,
        item: h::Item,
        direction: Direction,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self.hierarchy_server() else {
            tool.update(cx, |t, cx| t.loaded(generation, node, None, cx));
            return;
        };
        let reply = move |_: &mut Workspace,
                          result: Result<Value, ResponseError>,
                          cx: &mut Context<Workspace>| {
            let calls = result.ok().map(|v| match direction {
                Direction::Callers => h::incoming(&v),
                Direction::Callees => h::outgoing(&v),
                Direction::Supertypes | Direction::Subtypes => h::type_rows(&v),
            });
            tool.update(cx, |t, cx| t.loaded(generation, node, calls, cx));
        };
        match direction {
            Direction::Callers => {
                self.request::<CallHierarchyIncomingCalls>(server, h::incoming_params(&item), reply)
            }
            Direction::Callees => {
                self.request::<CallHierarchyOutgoingCalls>(server, h::outgoing_params(&item), reply)
            }
            Direction::Supertypes => {
                self.request::<TypeHierarchySupertypes>(server, h::supertypes_params(&item), reply)
            }
            Direction::Subtypes => {
                self.request::<TypeHierarchySubtypes>(server, h::subtypes_params(&item), reply)
            }
        }
    }

    /// `weep/type-hierarchy`: the subtypes of the type at the active
    /// editor's caret, in the tool.
    fn type_hierarchy(&mut self, _: &TypeHierarchy, _: &mut Window, cx: &mut Context<Self>) {
        const TITLE: &str = "Type Hierarchy";
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let Some(path) = editor.read(cx).path(cx) else {
            return;
        };
        let Some(server) = self.answering(&path, method::<h::TypeHierarchyPrepare>()) else {
            self.notify_nothing_answers(TITLE, "a type hierarchy", &path, cx);
            return;
        };
        let Some(located) = self.locate_at(server, &editor, None, cx) else {
            return;
        };
        let s = &self.smart.servers[server];
        let key = (s.row.id, s.root.clone());
        self.request::<h::TypeHierarchyPrepare>(
            server,
            h::type_prepare_params(located.uri, located.position),
            move |this, result, cx| {
                let items = result.map(|v| h::types(&v)).unwrap_or_default();
                let Some(item) = items.into_iter().next() else {
                    let message = Some("No type at the caret".to_string());
                    this.notify(Level::Info, TITLE, message, cx);
                    return;
                };
                // Its supertypes and subtypes are asked of the same server.
                this.smart.hierarchy = Some(key);
                let tool = this.rust_tools.hierarchy.clone();
                tool.update(cx, |t, cx| t.show(item, Direction::Subtypes, cx));
                this.jump_to_tool_later(Tool::CallHierarchy, cx);
            },
        );
    }

    /// `weep/call-hierarchy`: the callers of the function at the active
    /// editor's caret, in the tool.
    fn call_hierarchy(&mut self, _: &CallHierarchy, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            self.jump_to_tool(Tool::CallHierarchy, window, cx);
            return;
        };
        let Some(located) = self.locate(&editor, None, method::<h::CallHierarchyPrepare>(), cx)
        else {
            self.jump_to_tool(Tool::CallHierarchy, window, cx);
            return;
        };
        let server = located.server;
        let s = &self.smart.servers[server];
        if !s.client.capabilities().is_some_and(h::provided) {
            let name = s.client.name().to_string();
            self.notify(
                Level::Info,
                "Call Hierarchy",
                Some(format!("{name} does not provide a call hierarchy")),
                cx,
            );
            return;
        }
        let key = (s.row.id, s.root.clone());
        self.request::<h::CallHierarchyPrepare>(
            server,
            h::prepare_params(located.uri, located.position),
            move |this, result, cx| {
                let items = result.map(|v| h::items(&v)).unwrap_or_default();
                let Some(item) = items.into_iter().next() else {
                    this.notify(
                        Level::Info,
                        "Call Hierarchy",
                        Some("No function at the caret".into()),
                        cx,
                    );
                    return;
                };
                // Its callers and callees are asked of the same server.
                this.smart.hierarchy = Some(key);
                let tool = this.rust_tools.hierarchy.clone();
                tool.update(cx, |t, cx| t.show(item, Direction::Callers, cx));
                this.jump_to_tool_later(Tool::CallHierarchy, cx);
            },
        );
    }

    /// Shows `tool` after the current update (an answer has no window).
    fn jump_to_tool_later(&self, tool: Tool, cx: &mut Context<Self>) {
        let window = self.window;
        let ws = cx.entity();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                ws.update(cx, |this, cx| this.jump_to_tool(tool, window, cx));
            });
        });
    }

    /// `weep/call-hierarchy/jump-to-tool`.
    fn call_hierarchy_jump_to_tool(
        &mut self,
        _: &CallHierarchyJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::CallHierarchy, window, cx);
    }
}
