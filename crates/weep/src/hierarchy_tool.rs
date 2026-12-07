//! The Hierarchy tool (M9, the lsp lane; `docs/rust-tools.md`): the
//! callers or the callees of a function as a tree, each level asked of the
//! language server when it is first opened (`workspace/smart/hierarchy.rs`
//! answers [`HierarchyEvent::Load`]). M12: the same tree holds a type's
//! supertypes or subtypes (the type hierarchy, of any server that has
//! one), so the tool is "Hierarchy" and its header says which it shows.
//!
//! - The header names the function and the direction; its button switches
//!   between callers and callees (the tree starts over from the function),
//!   or for a type between its supertypes and its subtypes.
//! - A row: the chevron, the function's name, its file and line in the
//!   secondary colour, and its signature as the tooltip. A function that
//!   is its own ancestor in the tree (recursion) gets no chevron, so the
//!   tree ends there.
//! - A click selects a row and opens its call site ([`HierarchyTree::jump`]);
//!   a double click or the chevron opens or closes it. Up and Down move,
//!   Right opens, Left closes or goes to the parent, Enter opens the site.
//!
//! The tree is [`HierarchyTree`], plain data with tests. Sizes are the
//! Breakpoints and Debug tools' tree rows (`tree_row_*`, `debug_*`); the
//! header is the Breakpoints tool's. Fleet has no such tool: the layout and
//! words are estimates (`docs/fleet-probe.md`, M9).

use crate::actions::{PopupConfirm, PopupDown, PopupLeft, PopupRight, PopupUp};
use crate::assets::icon;
use crate::empty_state::EmptyState;
use crate::git_tool::tui_list;
use crate::rust_tools::{ToolEvent, ToolShell};
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use crate::tooltip::Tooltip;
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, ElementId, EventEmitter, FocusHandle, Focusable,
    KeyBinding, Render, ScrollHandle, SharedString, Window,
};
use std::path::{Path, PathBuf};
use weep_lsp::hierarchy::{Call, Item};
use weep_lsp::lsp_types::Range as LspRange;

/// Which calls, or which types, the tree lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Who calls the function (`callHierarchy/incomingCalls`).
    Callers,
    /// What the function calls (`callHierarchy/outgoingCalls`).
    Callees,
    /// What the type extends or implements (`typeHierarchy/supertypes`).
    Supertypes,
    /// What extends or implements the type (`typeHierarchy/subtypes`).
    Subtypes,
}

impl Direction {
    /// The direction the header's button switches to: the other one of
    /// the same hierarchy.
    pub fn other(self) -> Direction {
        match self {
            Direction::Callers => Direction::Callees,
            Direction::Callees => Direction::Callers,
            Direction::Supertypes => Direction::Subtypes,
            Direction::Subtypes => Direction::Supertypes,
        }
    }

    /// The name of what it lists, as the header's button and title say it.
    pub fn noun(self) -> &'static str {
        match self {
            Direction::Callers => "Callers",
            Direction::Callees => "Callees",
            Direction::Supertypes => "Supertypes",
            Direction::Subtypes => "Subtypes",
        }
    }
}

/// One function in the tree.
#[derive(Clone, Debug)]
pub struct Node {
    pub item: Item,
    /// The calls that tie it to its parent: in its own file for a caller,
    /// in the parent's file for a callee.
    pub sites: Vec<LspRange>,
    pub parent: Option<usize>,
    /// `None` until asked for.
    pub children: Option<Vec<usize>>,
    pub expanded: bool,
    pub loading: bool,
    /// The same function as an ancestor: not opened again.
    pub repeat: bool,
}

/// A row as drawn: the node, its depth, and its chevron (`None`: none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub node: usize,
    pub depth: usize,
    pub chevron: Option<bool>,
}

/// The tree of calls, from one function.
#[derive(Clone, Debug)]
pub struct HierarchyTree {
    pub direction: Direction,
    pub nodes: Vec<Node>,
}

impl HierarchyTree {
    /// The tree of `item`'s callers or callees, its first level asked for.
    pub fn new(item: Item, direction: Direction) -> HierarchyTree {
        HierarchyTree {
            direction,
            nodes: vec![Node {
                item,
                sites: Vec::new(),
                parent: None,
                children: None,
                expanded: true,
                loading: true,
                repeat: false,
            }],
        }
    }

    pub fn root(&self) -> &Item {
        &self.nodes[0].item
    }

    /// The rows shown, depth first.
    pub fn rows(&self) -> Vec<Row> {
        let mut out = Vec::new();
        self.walk(0, 0, &mut out);
        out
    }

    fn walk(&self, ix: usize, depth: usize, out: &mut Vec<Row>) {
        let node = &self.nodes[ix];
        let chevron = match &node.children {
            _ if node.repeat => None,
            Some(c) if c.is_empty() => None,
            _ => Some(node.expanded),
        };
        out.push(Row {
            node: ix,
            depth,
            chevron,
        });
        if node.expanded {
            for &c in node.children.iter().flatten() {
                self.walk(c, depth + 1, out);
            }
        }
    }

    /// Opens or closes `ix`; `true` when its children must be asked for
    /// (it is then marked as loading).
    pub fn toggle(&mut self, ix: usize) -> bool {
        let Some(node) = self.nodes.get_mut(ix) else {
            return false;
        };
        if node.repeat {
            return false;
        }
        if node.expanded {
            node.expanded = false;
            return false;
        }
        self.expand(ix)
    }

    /// Opens `ix`; `true` when its children must be asked for.
    pub fn expand(&mut self, ix: usize) -> bool {
        let Some(node) = self.nodes.get_mut(ix) else {
            return false;
        };
        if node.repeat {
            return false;
        }
        node.expanded = true;
        if node.children.is_none() && !node.loading {
            node.loading = true;
            return true;
        }
        false
    }

    /// The answer for `ix`'s children.
    pub fn loaded(&mut self, ix: usize, calls: Vec<Call>) {
        if ix >= self.nodes.len() {
            return;
        }
        let mut children = Vec::new();
        for call in calls {
            let repeat = self.is_ancestor_or_self(ix, &call.item);
            self.nodes.push(Node {
                item: call.item,
                sites: call.sites,
                parent: Some(ix),
                children: None,
                expanded: false,
                loading: false,
                repeat,
            });
            children.push(self.nodes.len() - 1);
        }
        let node = &mut self.nodes[ix];
        node.children = Some(children);
        node.loading = false;
    }

    /// The asking failed: `ix` is shown with no children.
    pub fn failed(&mut self, ix: usize) {
        self.loaded(ix, Vec::new());
    }

    fn is_ancestor_or_self(&self, mut ix: usize, item: &Item) -> bool {
        loop {
            if self.nodes[ix].item.same(item) {
                return true;
            }
            match self.nodes[ix].parent {
                Some(p) => ix = p,
                None => return false,
            }
        }
    }

    /// Where a row's click goes: the first call site (a caller's in its own
    /// file, a callee's in its parent's), else the function's name.
    pub fn jump(&self, ix: usize) -> Option<(PathBuf, LspRange)> {
        let node = self.nodes.get(ix)?;
        let own = || Some((node.item.path.clone()?, node.item.selection));
        let Some(site) = node.sites.first() else {
            return own();
        };
        match self.direction {
            Direction::Callees => {
                let parent = &self.nodes[node.parent?];
                Some((parent.item.path.clone()?, *site))
            }
            // A type has no sites.
            _ => Some((node.item.path.clone()?, *site)),
        }
    }

    /// The header's words.
    pub fn title(&self) -> String {
        format!("{} of {}", self.direction.noun(), self.root().name)
    }
}

/// A row's place: the file's name and the 1-based line of the function.
pub fn place(item: &Item) -> String {
    let file = item
        .path
        .as_deref()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    format!("{file}:{}", item.selection.start.line + 1)
}

/// What the tool asks of the workspace.
#[derive(Clone, Debug)]
pub enum HierarchyEvent {
    /// Ask for `node`'s callers or callees.
    Load {
        node: usize,
        /// Boxed: an item is far larger than the other variant.
        item: Box<Item>,
        direction: Direction,
    },
    /// Open `path` at the server's `range`.
    Open(PathBuf, LspRange),
}

/// The tree's indent per level in the tui skin, in cells (the Debug tool's).
const TUI_INDENT: usize = 2;

pub struct HierarchyTool {
    shell: ToolShell,
    /// The workspace's folder.
    root: PathBuf,
    tree: Option<HierarchyTree>,
    /// Bumped with each new tree: an answer for an older one is dropped.
    pub generation: u64,
    selected: usize,
    scroll: ScrollHandle,
    tui_scroll: RowScroll,
    reveal: bool,
}

impl EventEmitter<ToolEvent> for HierarchyTool {}
impl EventEmitter<HierarchyEvent> for HierarchyTool {}

impl Focusable for HierarchyTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

/// The tool with nothing to show.
fn nothing() -> EmptyState {
    EmptyState {
        icon: "weep/hierarchy",
        glyph: "≡",
        title: "Hierarchy",
        description:
            "Place the caret on a function and run Call Hierarchy to see its callers and callees, or on a type and run Type Hierarchy to see its supertypes and subtypes",
        button: None,
    }
}

/// The tool's keys (bound once, from the first tool made: `main.rs` is
/// shared).
fn bind_keys(cx: &mut App) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BOUND: AtomicBool = AtomicBool::new(false);
    if BOUND.swap(true, Ordering::SeqCst) {
        return;
    }
    let ctx = Some("CallHierarchyTool");
    cx.bind_keys([
        KeyBinding::new("up", PopupUp, ctx),
        KeyBinding::new("down", PopupDown, ctx),
        KeyBinding::new("left", PopupLeft, ctx),
        KeyBinding::new("right", PopupRight, ctx),
        KeyBinding::new("enter", PopupConfirm, ctx),
    ]);
}

impl HierarchyTool {
    pub fn new(root: PathBuf, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        bind_keys(cx);
        HierarchyTool {
            shell: ToolShell::new(cx),
            root,
            tree: None,
            generation: 0,
            selected: 0,
            scroll: ScrollHandle::new(),
            tui_scroll: RowScroll::default(),
            reveal: false,
        }
    }

    /// The focus, the tui grid and the tui scroll bars (`rust_tools.rs`).
    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    /// Shows the tree of `item`'s calls and asks for its first level.
    pub fn show(&mut self, item: Item, direction: Direction, cx: &mut Context<Self>) {
        self.generation += 1;
        self.tree = Some(HierarchyTree::new(item.clone(), direction));
        self.selected = 0;
        self.reveal = true;
        cx.emit(HierarchyEvent::Load {
            node: 0,
            item: Box::new(item),
            direction,
        });
        cx.notify();
    }

    /// The answer for `node`'s children, `None` when the asking failed.
    pub fn loaded(
        &mut self,
        generation: u64,
        node: usize,
        calls: Option<Vec<Call>>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation {
            return;
        }
        if let Some(tree) = &mut self.tree {
            match calls {
                Some(calls) => tree.loaded(node, calls),
                None => tree.failed(node),
            }
            cx.notify();
        }
    }

    fn switch_direction(&mut self, cx: &mut Context<Self>) {
        if let Some(tree) = &self.tree {
            let item = tree.root().clone();
            let direction = tree.direction.other();
            self.show(item, direction, cx);
        }
    }

    fn toggle(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(tree) = &mut self.tree else { return };
        if tree.toggle(ix) {
            let (item, direction) = (tree.nodes[ix].item.clone(), tree.direction);
            cx.emit(HierarchyEvent::Load {
                node: ix,
                item: Box::new(item),
                direction,
            });
        }
        cx.notify();
    }

    fn open(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some((path, range)) = self.tree.as_ref().and_then(|t| t.jump(ix)) {
            cx.emit(HierarchyEvent::Open(path, range));
        }
    }

    fn click(&mut self, row: usize, count: usize, cx: &mut Context<Self>) {
        let Some(node) = self.rows().get(row).map(|r| r.node) else {
            return;
        };
        self.selected = row;
        if count >= 2 {
            self.toggle(node, cx);
        } else {
            self.open(node, cx);
        }
        cx.notify();
    }

    fn rows(&self) -> Vec<Row> {
        self.tree.as_ref().map(|t| t.rows()).unwrap_or_default()
    }

    fn up(&mut self, _: &PopupUp, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.selected.saturating_sub(1);
        self.reveal = true;
        cx.notify();
    }

    fn down(&mut self, _: &PopupDown, _: &mut Window, cx: &mut Context<Self>) {
        let n = self.rows().len();
        self.selected = (self.selected + 1).min(n.saturating_sub(1));
        self.reveal = true;
        cx.notify();
    }

    fn right(&mut self, _: &PopupRight, _: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows().get(self.selected).cloned() else {
            return;
        };
        if row.chevron == Some(false) {
            self.toggle(row.node, cx);
        } else if row.chevron == Some(true) {
            let n = self.rows().len();
            self.selected = (self.selected + 1).min(n.saturating_sub(1));
            self.reveal = true;
            cx.notify();
        }
    }

    fn left(&mut self, _: &PopupLeft, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows();
        let Some(row) = rows.get(self.selected).cloned() else {
            return;
        };
        if row.chevron == Some(true) {
            self.toggle(row.node, cx);
            return;
        }
        let parent = self.tree.as_ref().and_then(|t| t.nodes[row.node].parent);
        if let Some(at) = parent.and_then(|p| rows.iter().position(|r| r.node == p)) {
            self.selected = at;
            self.reveal = true;
            cx.notify();
        }
    }

    fn confirm(&mut self, _: &PopupConfirm, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.rows().get(self.selected).cloned() {
            self.open(row.node, cx);
        }
    }
}

impl Render for HierarchyTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows();
        if self.selected >= rows.len() {
            self.selected = rows.len().saturating_sub(1);
        }
        let root = self
            .shell
            .root("CallHierarchyTool", cx)
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::confirm));
        if self.tree.is_none() {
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

impl HierarchyTool {
    /// A row's tooltip: the signature, then the file under the root.
    fn tooltip(&self, item: &Item) -> String {
        let file = item
            .path
            .as_deref()
            .map(|p| {
                p.strip_prefix(&self.root)
                    .unwrap_or(p)
                    .display()
                    .to_string()
            })
            .unwrap_or_default();
        match &item.detail {
            Some(d) => format!("{d}\n{file}:{}", item.selection.start.line + 1),
            None => format!("{file}:{}", item.selection.start.line + 1),
        }
    }

    fn render_fleet(
        &mut self,
        rows: Vec<Row>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let tree = self.tree.as_ref().expect("a tree");
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        if self.reveal {
            self.reveal = false;
            self.scroll.scroll_to_item(self.selected);
        }
        let switch = entity.clone();
        let other = format!("Show {}", tree.direction.other().noun());
        let header = div()
            .flex_shrink_0()
            .h(px(m.breakpoints_header))
            .mt(px(m.breakpoints_top))
            .mx(px(m.panel_pad_x))
            .pl(px(m.debug_section_pad_x))
            .pr(px(m.debug_section_pad_x))
            .flex()
            .items_center()
            .gap(px(m.breakpoints_count_gap))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(SharedString::from(tree.title())),
            )
            .child(
                div()
                    .id("hierarchy-switch")
                    .flex_shrink_0()
                    .px(px(m.debug_row_pad))
                    .rounded(px(m.tree_row_radius))
                    .cursor_pointer()
                    .text_color(theme.text_secondary)
                    .hover(|s| s.bg(theme.list_bg_hovered))
                    .child(SharedString::from(other))
                    .on_click(move |_, _, cx| {
                        switch.update(cx, |this, cx| this.switch_direction(cx));
                    }),
            );
        let selected = self.selected;
        let children: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .map(|(ix, row)| {
                let node = &tree.nodes[row.node];
                let is_selected = ix == selected;
                let click = entity.clone();
                let chevron_click = entity.clone();
                let node_ix = row.node;
                let chevron = div()
                    .id(ElementId::NamedInteger(
                        "hierarchy-chevron".into(),
                        ix as u64,
                    ))
                    .size(px(m.icon_size))
                    .flex_shrink_0()
                    .when_some(row.chevron, |d, open| {
                        d.child(icon(
                            if open {
                                "expui/general/chevronDown"
                            } else {
                                "expui/general/chevronRight"
                            },
                            m.icon_size,
                            theme.icon_primary,
                        ))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            chevron_click.update(cx, |this, cx| this.toggle(node_ix, cx));
                        })
                    });
                let mut secondary = place(&node.item);
                if node.loading {
                    secondary.push_str("  loading…");
                }
                if node.sites.len() > 1 {
                    secondary.push_str(&format!("  {} calls", node.sites.len()));
                }
                div()
                    .id(ElementId::NamedInteger("hierarchy-row".into(), ix as u64))
                    .h(px(m.tree_row_height))
                    .flex_shrink_0()
                    .py(px(m.tree_row_inset))
                    .tooltip(Tooltip::text(self.tooltip(&node.item)))
                    .on_click(move |e, _, cx| {
                        let count = e.click_count();
                        click.update(cx, |this, cx| this.click(ix, count, cx));
                    })
                    .child(
                        div()
                            .size_full()
                            .pl(px(m.debug_row_pad + row.depth as f32 * m.debug_indent))
                            .pr(px(m.debug_row_pad))
                            .flex()
                            .items_center()
                            .gap(px(m.debug_chevron_gap))
                            .rounded(px(m.tree_row_radius))
                            .cursor_pointer()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .when(is_selected && focused, |d| d.bg(theme.list_bg_focused))
                            .when(is_selected && !focused, |d| d.bg(theme.list_bg_selected))
                            .when(!is_selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                            .child(chevron)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(theme.list_text)
                                    .child(SharedString::from(node.item.name.clone())),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_color(theme.list_text_secondary)
                                    .child(SharedString::from(secondary)),
                            ),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .id("hierarchy-list")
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

    fn render_tui(
        &mut self,
        rows: Vec<Row>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let cell = Cell::current(cx);
        let (cols, grid_rows) = self.shell.tui_grid();
        let tree = self.tree.as_ref().expect("a tree");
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
        let other = format!("[{}]", tree.direction.other().noun());
        let switch = entity.clone();
        let title_room = cols.saturating_sub(Cell::text_cols(&other) + 3);
        let header = div()
            .h(px(cell.h))
            .w(cell.cols(cols))
            .flex_shrink_0()
            .flex()
            .whitespace_nowrap()
            .overflow_hidden()
            .child(div().w(px(cell.w)).flex_shrink_0())
            .child(
                div()
                    .text_color(theme.text_primary)
                    .child(SharedString::from(skin::fit_text(
                        &tree.title(),
                        title_room,
                    ))),
            )
            .child(div().flex_1())
            .child(
                div()
                    .id("hierarchy-switch")
                    .text_color(theme.text_secondary)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.list_bg_hovered))
                    .child(SharedString::from(other))
                    .on_click(move |_, _, cx| {
                        switch.update(cx, |this, cx| this.switch_direction(cx));
                    }),
            )
            .child(div().w(px(cell.w)).flex_shrink_0());
        let selected = self.selected;
        let children: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .skip(top)
            .take(visible)
            .map(|(ix, row)| {
                let node = &tree.nodes[row.node];
                let is_selected = ix == selected;
                let click = entity.clone();
                let indent = 1 + row.depth * TUI_INDENT;
                let glyph = match row.chevron {
                    Some(true) => "▾ ",
                    Some(false) => "▸ ",
                    None => "  ",
                };
                let room = cols.saturating_sub(indent + 2 + 1);
                let name = skin::fit_text(&node.item.name, room);
                let mut secondary = place(&node.item);
                if node.loading {
                    secondary.push_str(" loading…");
                }
                let secondary =
                    skin::fit_text(&secondary, room.saturating_sub(Cell::text_cols(&name) + 1));
                div()
                    .id(ElementId::NamedInteger(
                        "hierarchy-row".into(),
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
                    })
                    .child(div().w(cell.cols(indent)).flex_shrink_0())
                    .child(
                        div()
                            .w(cell.cols(2))
                            .flex_shrink_0()
                            .text_color(theme.icon_primary)
                            .child(glyph),
                    )
                    .child(
                        div()
                            .text_color(theme.list_text)
                            .child(SharedString::from(name)),
                    )
                    .when(!secondary.is_empty(), |d| {
                        d.child(
                            div()
                                .text_color(theme.list_text_secondary)
                                .child(SharedString::from(format!(" {secondary}"))),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .child(header)
            .child(tui_list(
                "hierarchy-list",
                &entity,
                |this: &mut HierarchyTool| &mut this.tui_scroll,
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The fixtures' folder as this platform spells an absolute path: a
    /// file URI has no path on Windows without a drive.
    const SRC: &str = if cfg!(windows) { "C:/w/src" } else { "/w/src" };

    fn src(file: &str) -> PathBuf {
        PathBuf::from(format!("{SRC}/{file}"))
    }

    fn item(name: &str, file: &str, line: u32) -> Item {
        let uri = format!("file:///{}/{file}", SRC.trim_start_matches('/'));
        let r =
            json!({"start": {"line": line, "character": 3}, "end": {"line": line, "character": 7}});
        weep_lsp::hierarchy::items(&json!([{"name": name, "kind": 12,
            "uri": uri, "range": r, "selectionRange": r}]))
        .remove(0)
    }

    fn site(line: u32) -> LspRange {
        serde_json::from_value(
            json!({"start": {"line": line, "character": 4}, "end": {"line": line, "character": 8}}),
        )
        .unwrap()
    }

    #[test]
    fn callers_open_level_by_level_and_stop_at_recursion() {
        let fact = item("fact", "main.rs", 15);
        let mut tree = HierarchyTree::new(fact.clone(), Direction::Callers);
        assert_eq!(tree.title(), "Callers of fact");
        // The root waits for its first level.
        assert!(tree.nodes[0].loading);
        tree.loaded(
            0,
            vec![
                Call {
                    item: fact.clone(),
                    sites: vec![site(19)],
                },
                Call {
                    item: item("helper", "lib.rs", 22),
                    sites: vec![site(23), site(24)],
                },
            ],
        );
        let rows = tree.rows();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].chevron, Some(true));
        // `fact` calling itself is not opened again.
        assert_eq!(rows[1].chevron, None);
        assert!(!tree.toggle(rows[1].node));
        // `helper` is asked for once.
        let helper = rows[2].node;
        assert_eq!(rows[2].chevron, Some(false));
        assert!(tree.toggle(helper));
        assert!(!tree.expand(helper), "already loading");
        tree.loaded(
            helper,
            vec![Call {
                item: item("main", "main.rs", 30),
                sites: vec![site(31)],
            }],
        );
        assert_eq!(tree.rows().len(), 4);
        assert_eq!(tree.rows()[3].depth, 2);
        // Closed, its children hide; opened again, nothing is asked.
        assert!(!tree.toggle(helper));
        assert_eq!(tree.rows().len(), 3);
        assert!(!tree.toggle(helper));
        assert_eq!(tree.rows().len(), 4);
        // A caller's site is in its own file.
        assert_eq!(tree.jump(helper), Some((src("lib.rs"), site(23))));
        // The root jumps to its name.
        assert_eq!(tree.jump(0).unwrap().1.start.line, 15);
    }

    #[test]
    fn a_callees_site_is_in_its_callers_file() {
        let main = item("main", "main.rs", 30);
        let mut tree = HierarchyTree::new(main, Direction::Callees);
        tree.loaded(
            0,
            vec![Call {
                item: item("helper", "lib.rs", 22),
                sites: vec![site(31)],
            }],
        );
        assert_eq!(tree.jump(1), Some((src("main.rs"), site(31))));
        // A failed level shows as empty, without a chevron.
        tree.expand(1);
        tree.failed(1);
        assert_eq!(tree.rows()[1].chevron, None);
        assert_eq!(place(tree.root()), "main.rs:31");
        assert_eq!(Direction::Callers.other(), Direction::Callees);
    }

    #[test]
    fn a_types_tree_switches_between_supertypes_and_subtypes() {
        let square = item("Square", "square.ts", 1);
        let mut tree = HierarchyTree::new(square.clone(), Direction::Supertypes);
        assert_eq!(tree.title(), "Supertypes of Square");
        assert_eq!(tree.direction.other(), Direction::Subtypes);
        assert_eq!(Direction::Subtypes.other(), Direction::Supertypes);
        assert_eq!(Direction::Subtypes.noun(), "Subtypes");
        let types = |names: &[(&str, u32)]| -> Vec<Call> {
            let rows = names.iter().map(|(name, line)| Call {
                item: item(name, "shapes.ts", *line),
                sites: Vec::new(),
            });
            rows.collect()
        };
        tree.loaded(0, types(&[("Base", 4)]));
        assert!(tree.toggle(1));
        // A server answering the type itself among its supertypes ends
        // the branch there.
        let mut above = types(&[("Shape", 0)]);
        above.push(Call {
            item: square,
            sites: Vec::new(),
        });
        tree.loaded(1, above);
        let rows = tree.rows();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[2].depth, 2);
        assert_eq!(rows[3].chevron, None);
        // A type's row opens the type's name, in its own file.
        let (path, range) = tree.jump(2).unwrap();
        assert_eq!(path, src("shapes.ts"));
        assert_eq!(range.start.line, 0);
        // An interface with nothing above: no chevron once asked.
        tree.expand(2);
        tree.loaded(2, Vec::new());
        assert_eq!(tree.rows()[2].chevron, None);
    }
}
