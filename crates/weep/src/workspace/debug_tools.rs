//! The dap lane's side of the workspace beyond M8's `debug.rs` (M9,
//! `docs/rust-tools.md`): the Memory, Disassembly and Parallel Stacks tools
//! (`memory_tool.rs`, `disassembly_tool.rs`, `stacks_tool.rs`) and data
//! breakpoints.
//!
//! The skeleton: the actions are answered (a tool opens; the rest is the
//! lane's), and the hooks the shared files call are here:
//!
//! - [`actions`], from `Workspace::render`: the lane's `on_action`s.
//! - `Workspace::init_debug_tools`, from `Workspace::new`: subscriptions to
//!   the views (`self.rust_tools.memory`, `.disassembly`, `.stacks`).
//!
//! The three tools open in the panel `workbench::tool_side` names, and stay
//! where the user moved them.

use super::*;

/// The lane's actions on the workspace's root.
pub(super) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::debug_memory_jump_to_tool))
        .on_action(cx.listener(Workspace::debug_disassembly_jump_to_tool))
        .on_action(cx.listener(Workspace::debug_parallel_stacks_jump_to_tool))
        .on_action(cx.listener(Workspace::debug_add_data_breakpoint))
        .on_action(cx.listener(Workspace::debug_show_in_memory))
}

impl Workspace {
    pub(super) fn init_debug_tools(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// `weep/debug/memory/jump-to-tool`.
    fn debug_memory_jump_to_tool(
        &mut self,
        _: &DebugMemoryJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::Memory, window, cx);
    }

    /// `weep/debug/disassembly/jump-to-tool`.
    fn debug_disassembly_jump_to_tool(
        &mut self,
        _: &DebugDisassemblyJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::Disassembly, window, cx);
    }

    /// `weep/debug/parallel-stacks/jump-to-tool`.
    fn debug_parallel_stacks_jump_to_tool(
        &mut self,
        _: &DebugParallelStacksJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::ParallelStacks, window, cx);
    }

    /// The variable selected in the Debug tool and the active session, for
    /// the two actions that act on it.
    fn selected_debug_variable(
        &self,
        cx: &App,
    ) -> Option<(
        Entity<crate::debugger::DebugSession>,
        crate::debug_tool::TreeRow,
    )> {
        let session = crate::debugger::Debugger::global(cx).read(cx).active()?;
        if !session.read(cx).state.is_stopped() {
            return None;
        }
        let row = self.debug_views.debug.read(cx).selected_variable(cx)?;
        Some((session, row))
    }

    /// `weep/debug/add-data-breakpoint`: a data breakpoint that stops on a
    /// write of the variable selected in the Debug tool (DAP
    /// `dataBreakpointInfo`, then `setDataBreakpoints`). The row's menu
    /// offers Read and Read/Write as well; the Breakpoints tool lists it and
    /// changes its access.
    fn debug_add_data_breakpoint(
        &mut self,
        _: &DebugAddDataBreakpoint,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((session, row)) = self.selected_debug_variable(cx) else {
            return;
        };
        session.update(cx, |s, cx| {
            s.add_data_breakpoint(
                row.container,
                &row.name,
                row.expression.as_deref(),
                weep_dap::DataAccess::Write,
                cx,
            )
        });
    }

    /// `weep/debug/show-in-memory`: the Memory tool at the address of the
    /// variable selected in the Debug tool: its `memoryReference` when the
    /// adapter gave one, else its expression looked up (a pointer's value,
    /// or `&expression`).
    fn debug_show_in_memory(
        &mut self,
        _: &DebugShowInMemory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((session, row)) = self.selected_debug_variable(cx) else {
            self.jump_to_tool(Tool::Memory, window, cx);
            return;
        };
        let label = row.expression.clone().unwrap_or_else(|| row.name.clone());
        let known = (row.container > 0)
            .then(|| {
                session
                    .read(cx)
                    .client()
                    .and_then(|c| c.memory_reference(row.container, &row.name))
                    .and_then(weep_dap::memory::parse_address)
            })
            .flatten();
        let memory = self.rust_tools.memory.clone();
        memory.update(cx, |m, cx| match known {
            Some(address) => m.show(address, label, cx),
            None => m.show_expression(label, cx),
        });
        self.jump_to_tool(Tool::Memory, window, cx);
    }
}
