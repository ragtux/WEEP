//! M12, the structure lane: the Symbols in File tool in the workspace
//! (`structure_tool.rs`). Fleet's `jump-to-symbols-tree-tool` shows it and
//! moves the focus there; `new-symbols-tree-tool` does the same, WEEP's
//! tools being one view each. The tool follows the active editor, handed
//! over on each render as the find bar's is.

use super::*;

pub(super) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::symbols_tree_jump_to_tool))
        .on_action(cx.listener(Workspace::new_symbols_tree_tool))
        .on_action(cx.listener(Workspace::symbols_tree_sort_alphabetically))
        .on_action(cx.listener(Workspace::symbols_tree_follow_caret))
}

impl Workspace {
    /// The tool follows the active editor (none: its empty state).
    pub(super) fn follow_structure(&mut self, cx: &mut Context<Self>) {
        let editor = self.active_editor().cloned();
        self.structure
            .update(cx, |tool, cx| tool.follow(editor, cx));
    }

    /// `jump-to-symbols-tree-tool`.
    fn symbols_tree_jump_to_tool(
        &mut self,
        _: &SymbolsTreeJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.follow_structure(cx);
        self.jump_to_tool(Tool::Structure, window, cx);
    }

    /// `weep/symbols-tree/sort-alphabetically`: siblings by name, or back
    /// to source order (the IDEs' "Sort Alphabetically", off at first).
    fn symbols_tree_sort_alphabetically(
        &mut self,
        _: &SymbolsTreeSortAlphabetically,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.structure
            .update(cx, |tool, cx| tool.toggle_by_name(cx));
    }

    /// `weep/symbols-tree/follow-caret`: whether the caret's node is
    /// selected as the caret moves (on at first, as Fleet's tool does; the
    /// IDEs' "Always Select Opened Element", off there).
    fn symbols_tree_follow_caret(
        &mut self,
        _: &SymbolsTreeFollowCaret,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.structure.update(cx, |tool, cx| tool.toggle_follow(cx));
    }

    /// `new-symbols-tree-tool`: the same tool.
    fn new_symbols_tree_tool(
        &mut self,
        _: &NewSymbolsTreeTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.symbols_tree_jump_to_tool(&SymbolsTreeJumpToTool, window, cx);
    }
}
