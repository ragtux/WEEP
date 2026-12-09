//! What M9's tools share (`docs/rust-tools.md`): the Tests, Call Hierarchy,
//! Cargo, Coverage, Memory, Disassembly and Parallel Stacks tools are each a
//! view in a file of its lane's (`test_tool.rs`, `hierarchy_tool.rs`,
//! `cargo_tool.rs`, `coverage.rs`, `memory_tool.rs`, `disassembly_tool.rs`,
//! `stacks_tool.rs`), and the workspace reaches all of them through here, so
//! that filling one in touches no shared file.
//!
//! - [`ToolShell`] is what every such view holds: its focus, the tui skin's
//!   measured grid and the scroll bars its lists set on the island's frame.
//!   [`ToolShell::root`] is the view's root element in either skin (the key
//!   context, the focus, the tui grid's font and measure) and
//!   [`ToolShell::empty`] Fleet's empty tool in it (`empty_state.rs`).
//! - [`ToolEvent`] is what a tool asks of the workspace: open a file at a
//!   line, show a menu. It is the debugger tools' event, answered by the
//!   same `Workspace::on_debug_view_event`.
//! - [`RustTools`] is the set a workspace keeps, with the three things the
//!   workspace needs of a tool by its [`Tool`]: the element, the focus
//!   handle and the tui scroll bars.
//!
//! M11: none of the seven is Rust's by name any more. Which runner the
//! Tests tool follows, which build tool the Cargo tool reads and Coverage
//! runs with, and which adapter the debugger's three tools sit on come
//! from the language table through `pack.rs`; Tests, Coverage and the
//! build tool's tool are offered only where a language present has that
//! rung (`pack::Present::offers`). The file's and the set's names are
//! M9's and stay until the M12 tools move in beside them.
//!
//! Fleet has none of these tools: their names, icons, words and the panel
//! each opens in (`workbench::tool_side`) are WEEP's own, estimates all
//! (`docs/fleet-probe.md`). Their sizes are the measured empty tool's.

use crate::cargo_tool::CargoTool;
use crate::coverage::CoverageTool;
use crate::disassembly_tool::DisassemblyTool;
use crate::empty_state::EmptyState;
use crate::hierarchy_tool::HierarchyTool;
use crate::memory_tool::MemoryTool;
use crate::skin::{self, Cell, FrameBars, Skin};
use crate::stacks_tool::StacksTool;
use crate::test_tool::TestTool;
use crate::theme::{Metrics, Theme};
use crate::workspace::Tool;
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Div, Entity, FocusHandle, Focusable, Window,
};
use std::path::PathBuf;
use std::rc::Rc;

/// What a tool asks of the workspace (the debugger tools' event).
pub use crate::debug_tool::DebugViewEvent as ToolEvent;

/// What every M9 tool view holds.
pub struct ToolShell {
    focus_handle: FocusHandle,
    /// The tui skin's grid as last measured, columns by rows of cells.
    tui_grid: Rc<std::cell::Cell<(usize, usize)>>,
    tui_bars: FrameBars,
    /// Where the selected row was laid out, for its menu by keys.
    pub anchor: crate::list::Anchor,
}

impl ToolShell {
    pub fn new(cx: &mut App) -> ToolShell {
        ToolShell {
            focus_handle: cx.focus_handle(),
            tui_grid: Default::default(),
            tui_bars: Default::default(),
            anchor: Default::default(),
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    /// The scroll bars the view's lists set on its island's frame in the
    /// tui skin (`FrameBars::add` while rendering).
    pub fn tui_bars(&self) -> FrameBars {
        self.tui_bars.clone()
    }

    /// The tui grid the view last had, columns by rows.
    pub fn tui_grid(&self) -> (usize, usize) {
        self.tui_grid.get()
    }

    /// The view's root in the current skin: it fills the tool's area, has
    /// the key context and the focus, and in the tui skin sets the grid's
    /// font, measures the grid and forgets the last frame's scroll bars.
    /// The caller adds its `on_action`s and its body.
    pub fn root(&self, key_context: &'static str, cx: &App) -> Div {
        self.root_in(gpui::KeyContext::parse(key_context).unwrap_or_default(), cx)
    }

    /// [`ToolShell::root`] for a view that is a list: its key context has
    /// `List` beside the view's name, for Fleet's list keys (`list.rs`;
    /// the caller passes the root through `list::keys`).
    pub fn list_root(&self, key_context: &'static str, cx: &App) -> Div {
        self.root_in(crate::list::context(key_context), cx)
    }

    fn root_in(&self, key_context: gpui::KeyContext, cx: &App) -> Div {
        let root = div()
            .key_context(key_context)
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .overflow_hidden();
        if Skin::current(cx) != Skin::Tui {
            return root;
        }
        self.tui_bars.clear();
        let theme = cx.global::<Theme>();
        let cell = Cell::current(cx);
        root.flex()
            .flex_col()
            .font_family(theme.mono_font.clone())
            .text_size(px(cell.font_size))
            .line_height(px(cell.h))
            .child(skin::measure(cell, &self.tui_grid))
    }

    /// Fleet's empty tool in the current skin, for [`ToolShell::root`].
    pub fn empty(&self, state: EmptyState, cx: &App) -> AnyElement {
        let theme = cx.global::<Theme>();
        if Skin::current(cx) == Skin::Tui {
            let (cols, rows) = self.tui_grid.get();
            state.tui(Cell::current(cx), cols, rows, theme)
        } else {
            state.fleet(theme, cx.global::<Metrics>())
        }
    }
}

/// The M9 tools a workspace shows, one view each (every tab of a tool
/// shows the same view, as the debugger tools' do).
pub struct RustTools {
    pub tests: Entity<TestTool>,
    pub hierarchy: Entity<HierarchyTool>,
    pub cargo: Entity<CargoTool>,
    pub coverage: Entity<CoverageTool>,
    pub memory: Entity<MemoryTool>,
    pub disassembly: Entity<DisassemblyTool>,
    pub stacks: Entity<StacksTool>,
}

/// One arm per tool, the same expression on each one's view.
macro_rules! each_tool {
    ($self:ident, $tool:ident, |$view:ident| $body:expr) => {
        match $tool {
            Tool::Tests => Some({
                let $view = &$self.tests;
                $body
            }),
            Tool::CallHierarchy => Some({
                let $view = &$self.hierarchy;
                $body
            }),
            Tool::Cargo => Some({
                let $view = &$self.cargo;
                $body
            }),
            Tool::Coverage => Some({
                let $view = &$self.coverage;
                $body
            }),
            Tool::Memory => Some({
                let $view = &$self.memory;
                $body
            }),
            Tool::Disassembly => Some({
                let $view = &$self.disassembly;
                $body
            }),
            Tool::ParallelStacks => Some({
                let $view = &$self.stacks;
                $body
            }),
            _ => None,
        }
    };
}

impl RustTools {
    /// `root` is the workspace's folder.
    pub fn new<V: 'static>(root: PathBuf, window: &mut Window, cx: &mut Context<V>) -> RustTools {
        RustTools {
            tests: cx.new(|cx| TestTool::new(window, cx)),
            hierarchy: cx.new(|cx| HierarchyTool::new(root.clone(), window, cx)),
            cargo: cx.new(|cx| CargoTool::new(window, cx)),
            coverage: cx.new(|cx| CoverageTool::new(root.clone(), window, cx)),
            memory: cx.new(|cx| MemoryTool::new(window, cx)),
            disassembly: cx.new(|cx| DisassemblyTool::new(window, cx)),
            stacks: cx.new(|cx| StacksTool::new(window, cx)),
        }
    }

    /// Whether `tool` is one of these.
    #[cfg(test)]
    pub fn has(tool: Tool) -> bool {
        matches!(
            tool,
            Tool::Tests
                | Tool::CallHierarchy
                | Tool::Cargo
                | Tool::Coverage
                | Tool::Memory
                | Tool::Disassembly
                | Tool::ParallelStacks
        )
    }

    /// The tool's view as a panel's body.
    pub fn element(&self, tool: Tool) -> Option<AnyElement> {
        each_tool!(self, tool, |view| view.clone().into_any_element())
    }

    /// What takes the keys when the tool's tab is focused.
    pub fn focus_handle(&self, tool: Tool, cx: &App) -> Option<FocusHandle> {
        each_tool!(self, tool, |view| view.read(cx).focus_handle(cx))
    }

    /// The scroll bars the tool's lists set on its island's frame (tui).
    pub fn tui_bars(&self, tool: Tool, cx: &App) -> Option<FrameBars> {
        each_tool!(self, tool, |view| view.read(cx).shell().tui_bars())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every tool here has a panel to open in and a place in the chooser.
    #[test]
    fn the_rust_tools_are_seven_of_the_workspaces() {
        let ours: Vec<Tool> = Tool::ALL
            .iter()
            .copied()
            .filter(|t| RustTools::has(*t))
            .collect();
        assert_eq!(ours.len(), 7);
        // The chooser lists tools by name, ignoring case, as a reader
        // expects: "Terminal", "Tests", "TODO".
        let labels: Vec<&str> = Tool::ALL.iter().map(|t| t.label()).collect();
        let mut sorted = labels.clone();
        sorted.sort_by_key(|l| l.to_lowercase());
        assert_eq!(labels, sorted);
        let at = |name| labels.iter().position(|l| *l == name).unwrap();
        assert!(at("Terminal") < at("Tests") && at("Tests") < at("TODO"));
    }
}
