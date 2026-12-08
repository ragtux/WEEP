//! The build tool's tool (M9 as the Cargo tool, the cargo lane; M12 for any
//! build tool; `docs/rust-tools.md`): what the build tools of the workspace
//! read at their manifests, from `weep_cargo::build` through
//! `workspace/cargo.rs`. With cargo: the workspace's packages, their
//! targets and their features as check boxes that write
//! `rust-analyzer.cargo.features`.
//!
//! The workspace hands the view a [`BuildModel`] (each project read, its
//! choices, what to say under the tree) and the view asks for what it
//! cannot do itself through [`BuildEvent`]: start a node's action, tick a
//! check box, apply a preset, read the manifests again. It asks to open a
//! file or show a menu through [`ToolEvent`].
//!
//! The tree ([`tree_rows`], tested) is the projects' own
//! (`weep_cargo::build::Node`): a node with children folds (chevron,
//! icon, label, note), a node with a check box ticks (one something else
//! keeps on shows the reason and cannot be unticked), a node with actions
//! starts the first on a double click or Enter and offers Run and Debug at
//! its right end and all of them in its right-click menu. One project shows
//! its nodes alone, as the Cargo tool always did; several (a repository
//! with two build tools, or two packages no workspace joins) each get a
//! row of their own over their nodes, named by their folder. Nothing in
//! here names a build tool: the words and the icon are the build tool's
//! (`weep_cargo::build::Words`). Fleet has no such tool: the layout reuses
//! the Breakpoints tool's measured rows (`tree_row_height`, the 16 px
//! chevron box, Git's check box) and its header; the icons and the words
//! are estimates (`docs/fleet-probe.md`, M9 cargo).

use crate::actions::{PopupConfirm, PopupDown, PopupLeft, PopupRight, PopupUp};
use crate::assets::icon;
use crate::debug_tool::section_title;
use crate::empty_state::{EmptyButton, EmptyState};
use crate::git_tool::{checkbox, tui_list, CheckState};
use crate::menu::MenuEntry;
use crate::rust_tools::{ToolEvent, ToolShell};
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use crate::tooltip::Tooltip;
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, ElementId, EventEmitter, FocusHandle, Focusable,
    Global, Hsla, KeyBinding, MouseButton, MouseDownEvent, Pixels, Point, Render, ScrollHandle,
    SharedString, Window,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use weep_cargo::build::{ActionKind, Choices, Icon, Node, Project, Words};

/// Where reading the manifests stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum BuildStatus {
    /// The workspace has no manifest of a build tool.
    #[default]
    NoManifest,
    Loading,
    /// Reading failed: the build tool's words (leaked once per error, for
    /// the empty tool's `&'static str`).
    Failed(&'static str),
    Ready,
}

/// One project in the tool.
#[derive(Clone, Debug)]
pub struct Shown {
    /// Its build tool's words.
    pub words: Words,
    pub project: Arc<dyn Project>,
    pub choices: Choices,
    /// Its row's label where several projects are shown: its folder in the
    /// workspace.
    pub title: String,
}

/// What the workspace shows in the tool.
#[derive(Clone, Default)]
pub struct BuildModel {
    pub status: BuildStatus,
    /// The words of the build tool the empty tool speaks for: the first of
    /// a language present.
    pub words: Option<Words>,
    /// The projects last read (kept while a refresh runs).
    pub projects: Vec<Shown>,
    /// What to say under the tree (cargo: where rust-analyzer's run icons
    /// will build otherwise than the features say).
    pub notes: Vec<String>,
}

/// What the tool asks of the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildEvent {
    Refresh,
    /// Start an action of a node, by the project's place in the model.
    Launch {
        project: usize,
        node: String,
        action: &'static str,
        debug: bool,
    },
    /// A click on a node's check box.
    Toggle {
        project: usize,
        node: String,
    },
    /// A bulk change of a project's choices (the tool's "⋯" menu).
    Preset {
        project: usize,
        id: &'static str,
    },
}

/// What a row folds: its project's root and the node's id (empty for the
/// project's own row).
pub type Fold = (PathBuf, String);

/// A row of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The project's place in the model.
    pub project: usize,
    /// How far in the row sits (levels of the tree).
    pub depth: usize,
    /// `Some` for a row that folds: whether it is open.
    pub open: Option<bool>,
    /// The project's own row (shown when there are several).
    pub header: bool,
    /// The node, without its children.
    pub node: Node,
}

/// The trees of the projects as rows, with `open` unfolded. One project
/// shows its nodes alone; of several, each has a row over its nodes
/// (`titles`: its label and note).
pub fn tree_rows(
    projects: &[(PathBuf, &[Node])],
    titles: &[(String, String)],
    open: &BTreeSet<Fold>,
) -> Vec<Row> {
    fn push(
        rows: &mut Vec<Row>,
        project: usize,
        root: &PathBuf,
        depth: usize,
        node: &Node,
        open: &BTreeSet<Fold>,
    ) {
        let folds = !node.children.is_empty();
        let is_open = folds && open.contains(&(root.clone(), node.id.clone()));
        rows.push(Row {
            project,
            depth,
            open: folds.then_some(is_open),
            header: false,
            node: Node {
                children: Vec::new(),
                ..node.clone()
            },
        });
        if is_open {
            for child in &node.children {
                push(rows, project, root, depth + 1, child, open);
            }
        }
    }
    let several = projects.len() > 1;
    let mut rows = Vec::new();
    for (ix, (root, nodes)) in projects.iter().enumerate() {
        let mut depth = 0;
        if several {
            let is_open = open.contains(&(root.clone(), String::new()));
            let (label, note) = titles.get(ix).cloned().unwrap_or_default();
            rows.push(Row {
                project: ix,
                depth: 0,
                open: Some(is_open),
                header: true,
                node: Node {
                    label,
                    note,
                    icon: Some(Icon::Unit),
                    ..Node::default()
                },
            });
            if !is_open {
                continue;
            }
            depth = 1;
        }
        for node in nodes.iter() {
            push(&mut rows, ix, root, depth, node, open);
        }
    }
    rows
}

/// The folds open when a project is first shown: its own row, and a lone
/// top node (a lone package).
pub fn first_open(root: &Path, nodes: &[Node]) -> BTreeSet<Fold> {
    let mut open = BTreeSet::from([(root.to_path_buf(), String::new())]);
    if let [node] = nodes {
        open.insert((root.to_path_buf(), node.id.clone()));
    }
    open
}

/// The folds of "Expand All" (`open`: every node with children) and of
/// "Collapse All" (none); the projects' own rows are open in both.
pub fn all_folds(projects: &[(PathBuf, &[Node])], open: bool) -> BTreeSet<Fold> {
    fn folds(root: &PathBuf, node: &Node, into: &mut BTreeSet<Fold>) {
        if !node.children.is_empty() {
            into.insert((root.clone(), node.id.clone()));
            for child in &node.children {
                folds(root, child, into);
            }
        }
    }
    let mut all = BTreeSet::new();
    for (root, nodes) in projects {
        all.insert((root.clone(), String::new()));
        if open {
            for node in nodes.iter() {
                folds(root, node, &mut all);
            }
        }
    }
    all
}

/// A node's icon (an estimate: Fleet has no such tool) and its glyph in
/// the tui skin. A build tool's unit shows the build tool's own icon, an
/// example its source file's.
pub fn node_icon(node: &Node, words: &Words) -> (&'static str, &'static str) {
    match node.icon {
        Some(Icon::Unit) => (words.icon, words.glyph),
        Some(Icon::Library) => ("expui/nodes/module", "□"),
        Some(Icon::Macro) => ("expui/nodes/function", "□"),
        Some(Icon::Program) => ("weep/console", "■"),
        Some(Icon::Example) => {
            let name = node.file.as_ref().and_then(|f| f.file_name());
            match name.and_then(|n| n.to_str()) {
                Some(name) => (crate::assets::file_icon(name), "○"),
                None => ("weep/file-text", "○"),
            }
        }
        Some(Icon::Test) => ("weep/tests", "✓"),
        Some(Icon::Bench) => ("weep/stacks", "±"),
        Some(Icon::BuildStep) => ("expui/toolwindows/build", "⋯"),
        Some(Icon::Script) => ("weep/console", "$"),
        Some(Icon::Options) => ("weep/sliders", "≡"),
        Some(Icon::Group) | None => ("expui/nodes/module", " "),
    }
}

/// The words of the tool where no build tool speaks (a tab kept from
/// another workspace): WEEP's own, estimates.
const NO_TOOL: Words = Words {
    name: "Build",
    icon: "expui/toolwindows/build",
    glyph: "◆",
    units: "Projects",
    options: "More",
    empty: "Nothing in this workspace has a build tool WEEP reads",
    failed: "The build tool's manifest was not read",
    loading: "Reading…",
    refused: "Not changed",
};

/// The tool with nothing to show.
fn nothing(words: &Words) -> EmptyState {
    EmptyState {
        icon: words.icon,
        glyph: words.glyph,
        title: words.name,
        description: words.empty,
        button: None,
    }
}

fn failed(words: &Words, error: &'static str) -> EmptyState {
    EmptyState {
        icon: words.icon,
        glyph: words.glyph,
        title: words.failed,
        description: error,
        button: Some(EmptyButton {
            id: "cargo-refresh-empty",
            label: "Refresh",
            chord: None,
            on_click: Rc::new(|window, cx| {
                window.dispatch_action(Box::new(crate::actions::CargoRefresh), cx)
            }),
        }),
    }
}

/// The tools' list keys, bound once for the app.
struct KeysBound;
impl Global for KeysBound {}

pub(crate) fn bind_keys_once(cx: &mut App) {
    if cx.has_global::<KeysBound>() {
        return;
    }
    cx.set_global(KeysBound);
    for context in ["CargoTool", "CoverageTool"] {
        let c = Some(context);
        cx.bind_keys([
            KeyBinding::new("up", PopupUp, c),
            KeyBinding::new("down", PopupDown, c),
            KeyBinding::new("left", PopupLeft, c),
            KeyBinding::new("right", PopupRight, c),
            KeyBinding::new("enter", PopupConfirm, c),
            KeyBinding::new("space", PopupConfirm, c),
        ]);
    }
}

pub struct CargoTool {
    shell: ToolShell,
    model: BuildModel,
    /// Each project's tree under its choices, in the model's order.
    trees: Vec<Vec<Node>>,
    open: BTreeSet<Fold>,
    /// The projects whose folds were set up (their roots).
    shown: BTreeSet<PathBuf>,
    selected: usize,
    reveal: bool,
    scroll: ScrollHandle,
    tui_scroll: RowScroll,
}

impl EventEmitter<ToolEvent> for CargoTool {}
impl EventEmitter<BuildEvent> for CargoTool {}

impl Focusable for CargoTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

impl CargoTool {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        bind_keys_once(cx);
        CargoTool {
            shell: ToolShell::new(cx),
            model: BuildModel::default(),
            trees: Vec::new(),
            open: BTreeSet::new(),
            shown: BTreeSet::new(),
            selected: 0,
            reveal: false,
            scroll: ScrollHandle::new(),
            tui_scroll: RowScroll::default(),
        }
    }

    /// The focus, the tui grid and the tui scroll bars (`rust_tools.rs`).
    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    /// The workspace's news: what to show.
    pub fn set_model(&mut self, model: BuildModel, cx: &mut Context<Self>) {
        self.trees = model
            .projects
            .iter()
            .map(|p| p.project.tree(&p.choices))
            .collect();
        for (p, tree) in model.projects.iter().zip(&self.trees) {
            let root = p.project.root().to_path_buf();
            if !self.shown.contains(&root) {
                self.open.extend(first_open(&root, tree));
                self.shown.insert(root);
                self.selected = 0;
            }
        }
        self.model = model;
        cx.notify();
    }

    /// The words the tool speaks with: the first project's build tool's,
    /// else the build tool's of a language present.
    fn words(&self) -> Words {
        self.model
            .projects
            .first()
            .map(|p| p.words)
            .or(self.model.words)
            .unwrap_or(NO_TOOL)
    }

    fn rows(&self) -> Vec<Row> {
        let projects: Vec<(PathBuf, &[Node])> = self
            .model
            .projects
            .iter()
            .zip(&self.trees)
            .map(|(p, tree)| (p.project.root().to_path_buf(), tree.as_slice()))
            .collect();
        let titles: Vec<(String, String)> = self
            .model
            .projects
            .iter()
            .map(|p| (p.title.clone(), p.words.name.to_string()))
            .collect();
        tree_rows(&projects, &titles, &self.open)
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix;
        self.reveal = true;
        cx.notify();
    }

    fn up(&mut self, _: &PopupUp, _: &mut Window, cx: &mut Context<Self>) {
        let ix = self.selected.saturating_sub(1);
        self.select(ix, cx);
    }

    fn down(&mut self, _: &PopupDown, _: &mut Window, cx: &mut Context<Self>) {
        let last = self.rows().len().saturating_sub(1);
        let ix = (self.selected + 1).min(last);
        self.select(ix, cx);
    }

    /// Left folds the row (or goes to its parent), Right unfolds it.
    fn left(&mut self, _: &PopupLeft, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows();
        let Some(row) = rows.get(self.selected) else {
            return;
        };
        if let (Some(fold), Some(true)) = (self.fold_of(row), row.open) {
            self.open.remove(&fold);
            cx.notify();
            return;
        }
        let depth = row.depth;
        if let Some(parent) = rows[..self.selected].iter().rposition(|r| r.depth < depth) {
            self.select(parent, cx);
        }
    }

    fn right(&mut self, _: &PopupRight, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows();
        if let Some(fold) = rows.get(self.selected).and_then(|r| self.fold_of(r)) {
            self.open.insert(fold);
            cx.notify();
        }
    }

    fn confirm(&mut self, _: &PopupConfirm, _: &mut Window, cx: &mut Context<Self>) {
        self.activate(self.selected, cx);
    }

    /// What the row folds, when it folds.
    fn fold_of(&self, row: &Row) -> Option<Fold> {
        row.open?;
        let root = self.model.projects.get(row.project)?.project.root();
        Some((root.to_path_buf(), row.node.id.clone()))
    }

    /// Enter, or a double click: a fold folds or unfolds, a check box is
    /// ticked or unticked, a node with an action starts its first.
    fn activate(&mut self, ix: usize, cx: &mut Context<Self>) {
        let rows = self.rows();
        let Some(row) = rows.get(ix) else {
            return;
        };
        if row.open.is_some() {
            self.toggle_fold(row, cx);
        } else if row.node.check.is_some() {
            self.toggle_check(row, cx);
        } else {
            self.launch(row, ActionKind::Run, cx);
        }
    }

    fn toggle_fold(&mut self, row: &Row, cx: &mut Context<Self>) {
        if let Some(fold) = self.fold_of(row) {
            if !self.open.remove(&fold) {
                self.open.insert(fold);
            }
            cx.notify();
        }
    }

    /// Starts the row's first action of `kind`.
    fn launch(&mut self, row: &Row, kind: ActionKind, cx: &mut Context<Self>) {
        let action = match kind {
            ActionKind::Run => row.node.primary().filter(|a| a.kind == ActionKind::Run),
            ActionKind::Debug => row.node.action(ActionKind::Debug),
        };
        if let Some(action) = action {
            cx.emit(BuildEvent::Launch {
                project: row.project,
                node: row.node.id.clone(),
                action: action.id,
                debug: kind == ActionKind::Debug,
            });
        }
    }

    fn toggle_check(&mut self, row: &Row, cx: &mut Context<Self>) {
        if row.node.check.is_some_and(|c| c.can_toggle) {
            cx.emit(BuildEvent::Toggle {
                project: row.project,
                node: row.node.id.clone(),
            });
        }
    }

    fn click(&mut self, ix: usize, count: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.focus_handle().focus(window, cx);
        self.select(ix, cx);
        let rows = self.rows();
        match rows.get(ix) {
            // A fold opens on one click, as the file tree's folders do.
            Some(row) if row.open.is_some() => self.toggle_fold(row, cx),
            Some(_) if count == 2 => self.activate(ix, cx),
            _ => {}
        }
    }

    /// A right click on a node that starts something or has a file: its
    /// actions, its source.
    fn row_menu(&mut self, ix: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.select(ix, cx);
        let rows = self.rows();
        let Some(row) = rows.get(ix).cloned() else {
            return;
        };
        if row.node.actions.is_empty() && row.node.file.is_none() {
            return;
        }
        let entity = cx.entity();
        let mut entries = Vec::new();
        for action in &row.node.actions {
            let e = entity.clone();
            let event = BuildEvent::Launch {
                project: row.project,
                node: row.node.id.clone(),
                action: action.id,
                debug: action.kind == ActionKind::Debug,
            };
            entries.push(MenuEntry::custom(action.label.clone(), move |_, cx| {
                let event = event.clone();
                e.update(cx, |_, cx| cx.emit(event));
            }));
        }
        if let Some(src) = row.node.file.clone() {
            entries.push(MenuEntry::Separator);
            let e = entity.clone();
            entries.push(MenuEntry::custom("Open Source File", move |_, cx| {
                let path = src.clone();
                e.update(cx, |_, cx| {
                    cx.emit(ToolEvent::Open {
                        path,
                        line: 0,
                        focus: true,
                    })
                });
            }));
        }
        cx.emit(ToolEvent::menu(at, entries));
    }

    /// The "⋯" menu: the presets of the selected row's project, and
    /// Refresh.
    fn more_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let entity = cx.entity();
        let project = self
            .rows()
            .get(self.selected)
            .map(|r| r.project)
            .unwrap_or(0);
        let mut entries = Vec::new();
        if let Some(p) = self.model.projects.get(project) {
            for preset in p.project.presets() {
                let e = entity.clone();
                let id = preset.id;
                entries.push(MenuEntry::custom(preset.label, move |_, cx| {
                    e.update(cx, |_, cx| cx.emit(BuildEvent::Preset { project, id }));
                }));
            }
            if !entries.is_empty() {
                entries.push(MenuEntry::Separator);
            }
        }
        // Both IDEs' build tool windows have the two beside reload (the
        // live pass, `01-common-tools-live.md`, 9).
        let e = entity.clone();
        entries.push(MenuEntry::custom("Expand All", move |_, cx| {
            e.update(cx, |this, cx| this.fold_all(true, cx));
        }));
        let e = entity.clone();
        entries.push(MenuEntry::custom("Collapse All", move |_, cx| {
            e.update(cx, |this, cx| this.fold_all(false, cx));
        }));
        entries.push(MenuEntry::Separator);
        let e = entity.clone();
        entries.push(MenuEntry::custom("Refresh", move |_, cx| {
            e.update(cx, |_, cx| cx.emit(BuildEvent::Refresh));
        }));
        cx.emit(ToolEvent::menu(at, entries));
    }

    /// "Expand All" and "Collapse All": every fold of every project (a
    /// project's own row stays open).
    fn fold_all(&mut self, open: bool, cx: &mut Context<Self>) {
        let projects: Vec<(PathBuf, &[Node])> = self
            .model
            .projects
            .iter()
            .zip(&self.trees)
            .map(|(p, tree)| (p.project.root().to_path_buf(), tree.as_slice()))
            .collect();
        self.open = all_folds(&projects, open);
        self.selected = 0;
        self.reveal = true;
        cx.notify();
    }

    /// How many units the header counts: the projects' top nodes.
    fn count(&self) -> usize {
        self.trees.iter().map(Vec::len).sum()
    }
}

impl Render for CargoTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = self
            .shell
            .root("CargoTool", cx)
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::confirm));
        let words = self.words();
        let empty = match (&self.model.status, self.model.projects.is_empty()) {
            (BuildStatus::NoManifest, _) => Some(nothing(&words)),
            (BuildStatus::Failed(e), true) => Some(failed(&words, e)),
            _ => None,
        };
        if let Some(empty) = empty {
            let empty = self.shell.empty(empty, cx);
            return root.child(empty);
        }
        let rows = self.rows();
        if self.selected >= rows.len() {
            self.selected = rows.len().saturating_sub(1);
        }
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(rows, window, cx)
        } else {
            self.render_fleet(rows, window, cx)
        };
        root.child(body)
    }
}

impl CargoTool {
    /// The status under the header: loading, or a failed refresh.
    fn status_line(&self) -> Option<(String, bool)> {
        match &self.model.status {
            BuildStatus::Loading => Some((self.words().loading.into(), false)),
            BuildStatus::Failed(e) => Some((e.lines().next().unwrap_or("").to_string(), true)),
            _ => None,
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
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        if self.reveal {
            self.reveal = false;
            self.scroll.scroll_to_item(self.selected);
        }
        let count = self.count();
        let words = self.words();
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
                .child(icon(path, m.icon_size, theme.icon_primary))
        };
        let more = entity.clone();
        let header = div()
            .flex_shrink_0()
            .h(px(m.breakpoints_header))
            .mt(px(m.breakpoints_top))
            .mx(px(m.panel_pad_x))
            .pl(px(m.debug_section_pad_x))
            .flex()
            .items_center()
            .child(section_title(words.units, &theme, &m))
            .child(
                div()
                    .ml(px(m.breakpoints_count_gap))
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(count.to_string())),
            )
            .child(div().flex_1())
            .child(
                tool_button("cargo-refresh", "expui/run/rerun", "Refresh")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(BuildEvent::Refresh))),
            )
            .child(
                tool_button("cargo-more", "expui/general/moreHorizontal", words.options)
                    .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        let at = e.position;
                        more.update(cx, |this, cx| this.more_menu(at, cx));
                    }),
            );
        let status = self.status_line().map(|(text, bad)| {
            div()
                .flex_shrink_0()
                .mx(px(m.panel_pad_x))
                .px(px(m.debug_section_pad_x))
                .truncate()
                .text_color(if bad {
                    theme.text_dangerous
                } else {
                    theme.text_secondary
                })
                .child(SharedString::from(text))
        });
        let selected_ix = self.selected;
        let mut children: Vec<AnyElement> = Vec::new();
        for (ix, row) in rows.iter().enumerate() {
            let selected = ix == selected_ix;
            let (label, note) = (row.node.label.clone(), row.node.note.clone());
            let indent = row.depth as f32 * m.tree_indent;
            let click = entity.clone();
            let menu = entity.clone();
            let row_words = self
                .model
                .projects
                .get(row.project)
                .map(|p| p.words)
                .unwrap_or(words);
            let chevron = |open: bool| {
                div().size(px(m.icon_size)).flex_shrink_0().child(icon(
                    if open {
                        "expui/general/chevronDown"
                    } else {
                        "expui/general/chevronRight"
                    },
                    m.icon_size,
                    theme.icon_primary,
                ))
            };
            let spacer = || div().size(px(m.icon_size)).flex_shrink_0();
            let mut lead: Vec<AnyElement> = Vec::new();
            let mut trail: Vec<AnyElement> = Vec::new();
            let mut label_color = theme.list_text;
            // A fold's chevron, else the chevron's room; then the check
            // box, else the node's icon.
            lead.push(match row.open {
                Some(open) => chevron(open).into_any_element(),
                None => spacer().into_any_element(),
            });
            if let Some(check) = row.node.check {
                let state = if check.on {
                    CheckState::All
                } else {
                    CheckState::Off
                };
                let (e, r) = (entity.clone(), row.clone());
                let check_box = checkbox(
                    ElementId::NamedInteger("cargo-feature".into(), ix as u64),
                    state,
                    &theme,
                    &m,
                )
                .when(!check.can_toggle, |d| d.opacity(0.5).cursor_default())
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    e.update(cx, |this, cx| this.toggle_check(&r, cx));
                });
                lead.push(
                    div()
                        .size(px(m.icon_size))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(check_box)
                        .into_any_element(),
                );
                if !check.can_toggle {
                    label_color = theme.list_text_secondary;
                }
            } else if row.node.icon.is_some() {
                lead.push(
                    icon(
                        node_icon(&row.node, &row_words).0,
                        m.icon_size,
                        theme.icon_primary,
                    )
                    .into_any_element(),
                );
            }
            // Run and Debug at the row's end, shown on hover or on the
            // selected row.
            let button = |id: &'static str, path: &'static str, color: Hsla, tip: &'static str| {
                div()
                    .id(ElementId::NamedInteger(id.into(), ix as u64))
                    .size(px(m.icon_size + 4. * m.zoom))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(m.button_radius))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.ghost_hovered))
                    .tooltip(Tooltip::text(tip))
                    .child(icon(path, m.icon_size, color))
            };
            let runs = row
                .node
                .primary()
                .is_some_and(|a| a.kind == ActionKind::Run);
            if runs {
                let (e, r) = (entity.clone(), row.clone());
                trail.push(
                    button("cargo-run", "weep/run-gutter", theme.icon_green, "Run")
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            e.update(cx, |this, cx| this.launch(&r, ActionKind::Run, cx));
                        })
                        .into_any_element(),
                );
            }
            if row.node.action(ActionKind::Debug).is_some() {
                let (e, r) = (entity.clone(), row.clone());
                trail.push(
                    button("cargo-debug", "expui/run/debug", theme.icon_green, "Debug")
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            e.update(cx, |this, cx| this.launch(&r, ActionKind::Debug, cx));
                        })
                        .into_any_element(),
                );
            }
            let tip: Option<String> = row.node.tip.clone();
            let group: SharedString = format!("cargo-row-{ix}").into();
            let el = div()
                .id(ElementId::NamedInteger("cargo-row".into(), ix as u64))
                .h(px(m.tree_row_height))
                .flex_shrink_0()
                .py(px(m.tree_row_inset))
                .group(group.clone())
                .on_click(move |e, window, cx| {
                    let count = e.click_count();
                    click.update(cx, |this, cx| this.click(ix, count, window, cx));
                })
                .on_mouse_down(MouseButton::Right, move |e: &MouseDownEvent, _, cx| {
                    let at = e.position;
                    menu.update(cx, |this, cx| this.row_menu(ix, at, cx));
                })
                .when_some(tip, |d, t| d.tooltip(Tooltip::text(t)))
                .child(
                    div()
                        .size_full()
                        .pl(px(m.debug_row_pad + indent))
                        .pr(px(m.git_checkbox_right))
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
                        .children(lead)
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(label_color)
                                .child(SharedString::from(label)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_color(theme.list_text_secondary)
                                .child(SharedString::from(note)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_shrink_0()
                                .when(!selected, |d| {
                                    d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
                                })
                                .children(trail),
                        ),
                );
            children.push(el.into_any_element());
        }
        let caveats = self.model.notes.iter().map(|c| {
            div()
                .flex_shrink_0()
                .mx(px(m.panel_pad_x))
                .px(px(m.debug_section_pad_x))
                .py(px(m.tree_row_inset))
                .text_color(theme.text_tertiary)
                .child(SharedString::from(c.clone()))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .children(status)
            .child(
                div()
                    .id("cargo-list")
                    .flex_1()
                    .min_h_0()
                    .px(px(m.panel_pad_x))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .children(children),
            )
            .children(caveats)
            .into_any_element()
    }

    /// The tool in the tui skin: ` Packages 3` with `[ Refresh ] [⋯]` at
    /// its right end, the status row while there is one, then the tree on
    /// whole rows (two cells a level, `▸ ▾` chevrons, a target's kind glyph,
    /// `▶` and `●` at a target's right end, `[x]` check boxes, a locked one
    /// in `text_disabled`), the caveats in `text_tertiary` under it.
    fn render_tui(
        &mut self,
        rows: Vec<Row>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let cell = Cell::current(cx);
        let (cols, grid_rows) = self.shell.tui_grid();
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        let gap = || div().w(px(cell.w)).flex_shrink_0();
        let count = self.count();
        let words = self.words();
        let more = entity.clone();
        let header = div()
            .h(px(cell.h))
            .w(cell.cols(cols))
            .flex_shrink_0()
            .flex()
            .whitespace_nowrap()
            .overflow_hidden()
            .child(gap())
            .child(
                div()
                    .text_color(theme.text_primary)
                    .child(SharedString::from(format!("{} ", words.units))),
            )
            .child(
                div()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(count.to_string())),
            )
            .child(div().flex_1())
            .child(
                skin::button("cargo-refresh", "Refresh", false, &theme, cell)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(BuildEvent::Refresh))),
            )
            .child(gap())
            .child(
                skin::button("cargo-more", "⋯", false, &theme, cell).on_mouse_down(
                    MouseButton::Left,
                    move |e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        let at = e.position;
                        more.update(cx, |this, cx| this.more_menu(at, cx));
                    },
                ),
            )
            .child(gap());
        let status = self.status_line().map(|(text, bad)| {
            div()
                .h(px(cell.h))
                .flex_shrink_0()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_color(if bad {
                    theme.text_dangerous
                } else {
                    theme.text_secondary
                })
                .child(SharedString::from(format!(
                    " {}",
                    skin::fit_text(&text, cols.saturating_sub(1))
                )))
        });
        let caveats: Vec<String> = self
            .model
            .notes
            .iter()
            .map(|c| format!(" {}", skin::fit_text(c, cols.saturating_sub(1))))
            .collect();
        let visible = grid_rows.saturating_sub(1 + usize::from(status.is_some()) + caveats.len());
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
            .iter()
            .enumerate()
            .skip(top)
            .take(visible)
            .map(|(ix, row)| {
                let selected = ix == self.selected;
                let (label, note) = (row.node.label.clone(), row.node.note.clone());
                let click = entity.clone();
                let menu = entity.clone();
                let indent = 1 + 2 * row.depth;
                let row_words = self
                    .model
                    .projects
                    .get(row.project)
                    .map(|p| p.words)
                    .unwrap_or(words);
                // A fold's chevron, else the check box, else the node's
                // glyph.
                let (mark, mark_color): (&str, Hsla) = match (row.open, row.node.check) {
                    (Some(open), _) => (if open { "▾" } else { "▸" }, theme.text_secondary),
                    (None, Some(check)) => (
                        skin::checkbox(check.on),
                        if check.can_toggle {
                            theme.text_secondary
                        } else {
                            theme.text_disabled
                        },
                    ),
                    (None, None) => (node_icon(&row.node, &row_words).1, theme.text_secondary),
                };
                let mark_cols = Cell::text_cols(mark) + 1;
                let mut trail: Vec<AnyElement> = Vec::new();
                let mut trail_cols = 0;
                let cell_button = |id: &'static str, glyph: &'static str, color: Hsla| {
                    div()
                        .id(ElementId::NamedInteger(id.into(), ix as u64))
                        .w(cell.cols(2))
                        .flex_shrink_0()
                        .text_color(color)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.list_bg_hovered))
                        .child(glyph)
                };
                let runs = row
                    .node
                    .primary()
                    .is_some_and(|a| a.kind == ActionKind::Run);
                if runs {
                    let (e, r) = (entity.clone(), row.clone());
                    trail.push(
                        cell_button("cargo-run", "▶", theme.icon_green)
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                e.update(cx, |this, cx| this.launch(&r, ActionKind::Run, cx));
                            })
                            .into_any_element(),
                    );
                    trail_cols += 2;
                }
                if row.node.action(ActionKind::Debug).is_some() {
                    let (e, r) = (entity.clone(), row.clone());
                    trail.push(
                        cell_button("cargo-debug", "●", theme.icon_green)
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                e.update(cx, |this, cx| this.launch(&r, ActionKind::Debug, cx));
                            })
                            .into_any_element(),
                    );
                    trail_cols += 2;
                }
                let room = cols.saturating_sub(indent + mark_cols + trail_cols + 1);
                let label = skin::fit_text(&label, room);
                let note_room = room.saturating_sub(Cell::text_cols(&label) + 1);
                let note = skin::fit_text(&note, note_room);
                let locked = row.node.check.is_some_and(|c| !c.can_toggle);
                let mut mark_el = div()
                    .id(ElementId::NamedInteger("cargo-mark".into(), ix as u64))
                    .w(cell.cols(mark_cols))
                    .flex_shrink_0()
                    .text_color(mark_color)
                    .child(mark);
                if let (None, Some(check)) = (row.open, row.node.check) {
                    let (e, r) = (entity.clone(), row.clone());
                    mark_el = mark_el.when(check.can_toggle, |d| {
                        d.cursor_pointer().on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            e.update(cx, |this, cx| this.toggle_check(&r, cx));
                        })
                    });
                }
                div()
                    .id(ElementId::NamedInteger("cargo-row".into(), ix as u64))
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
                    .on_click(move |e, window, cx| {
                        let count = e.click_count();
                        click.update(cx, |this, cx| this.click(ix, count, window, cx));
                    })
                    .on_mouse_down(MouseButton::Right, move |e: &MouseDownEvent, _, cx| {
                        let at = e.position;
                        menu.update(cx, |this, cx| this.row_menu(ix, at, cx));
                    })
                    .child(div().w(cell.cols(indent)).flex_shrink_0())
                    .child(mark_el)
                    .child(
                        div()
                            .text_color(if locked {
                                theme.list_text_secondary
                            } else {
                                theme.list_text
                            })
                            .child(SharedString::from(label)),
                    )
                    .when(!note.is_empty(), |d| {
                        d.child(
                            div()
                                .text_color(theme.list_text_secondary)
                                .child(SharedString::from(format!(" {note}"))),
                        )
                    })
                    .child(div().flex_1())
                    .children(trail)
                    .child(gap())
                    .into_any_element()
            })
            .collect();
        let list = tui_list(
            "cargo-list",
            &entity,
            |this: &mut CargoTool| &mut this.tui_scroll,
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
            .children(caveats.into_iter().map(|c| {
                div()
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_color(theme.text_tertiary)
                    .child(SharedString::from(c))
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use weep_cargo::build::{Action, Check, Launch};
    use weep_cargo::project::CargoProject;

    /// A workspace of two packages, as `cargo metadata` describes one.
    fn cargo() -> CargoProject {
        let json = r#"{"packages":[
            {"id":"a","name":"app","version":"0.1.0","manifest_path":"/w/app/Cargo.toml",
             "targets":[{"name":"app","kind":["bin"],"src_path":"/w/app/src/main.rs"},
                        {"name":"it","kind":["test"],"src_path":"/w/app/tests/it.rs"},
                        {"name":"app","kind":["lib"],"src_path":"/w/app/src/lib.rs"},
                        {"name":"demo","kind":["example"],"src_path":"/w/app/examples/demo.rs"}],
             "features":{},"dependencies":[
               {"name":"core","path":"/w/core","kind":null,"uses_default_features":false}]},
            {"id":"c","name":"core","version":"0.2.0","manifest_path":"/w/core/Cargo.toml",
             "targets":[{"name":"core","kind":["lib"],"src_path":"/w/core/src/lib.rs"},
                        {"name":"build-script-build","kind":["custom-build"],"src_path":"/w/core/build.rs"}],
             "features":{"default":["fancy"],"fancy":[],"extra":["fancy"]},"dependencies":[]}],
          "workspace_members":["a","c"],"workspace_root":"/w","target_directory":"/w/target"}"#;
        CargoProject(weep_cargo::metadata::parse(json).unwrap())
    }

    /// The second user of the tree (`docs/roadmap.md`, M12): a build tool
    /// of named scripts, as a `package.json` has them: no features, no
    /// target kinds, nothing to debug.
    #[derive(Debug)]
    struct Scripts(PathBuf, &'static [(&'static str, &'static str)]);

    impl Project for Scripts {
        fn root(&self) -> &Path {
            &self.0
        }

        fn covers(&self, manifest: &Path) -> bool {
            manifest == self.0.join("scripts.json")
        }

        fn tree(&self, _: &Choices) -> Vec<Node> {
            vec![Node {
                id: "site".into(),
                label: "site".into(),
                note: "1.0.0".into(),
                icon: Some(Icon::Unit),
                children: self
                    .1
                    .iter()
                    .map(|(name, line)| Node {
                        id: format!("script:{name}"),
                        label: name.to_string(),
                        note: line.to_string(),
                        icon: Some(Icon::Script),
                        actions: vec![Action {
                            id: "run",
                            kind: ActionKind::Run,
                            label: format!("Run '{name}'"),
                        }],
                        ..Node::default()
                    })
                    .collect(),
                ..Node::default()
            }]
        }

        fn launch(&self, _: &Choices, _: &str, _: &str) -> Option<Launch> {
            None
        }
    }

    const SCRIPTS: Words = Words {
        name: "Scripts",
        icon: "weep/console",
        glyph: "$",
        ..NO_TOOL
    };

    fn fold(root: &str, id: &str) -> Fold {
        (PathBuf::from(root), id.to_string())
    }

    fn cargo_rows(open: &[Fold]) -> Vec<Row> {
        let tree = cargo().tree(&Choices::Null);
        tree_rows(
            &[(PathBuf::from("/w"), &tree)],
            &[],
            &open.iter().cloned().collect(),
        )
    }

    fn labels(rows: &[Row]) -> Vec<(usize, &str, &str)> {
        rows.iter()
            .map(|r| (r.depth, r.node.label.as_str(), r.node.note.as_str()))
            .collect()
    }

    #[test]
    fn packages_fold_their_targets_and_features() {
        // One project: its packages alone, folded, no row of its own.
        assert_eq!(
            labels(&cargo_rows(&[])),
            [(0, "app", "0.1.0"), (0, "core", "0.2.0")]
        );
        assert!(cargo_rows(&[])
            .iter()
            .all(|r| r.open == Some(false) && !r.header));
        // app: lib before bin before example before test, as the tool
        // groups kinds; no features group for a package without features.
        let open = cargo_rows(&[fold("/w", "p/app")]);
        assert_eq!(
            labels(&open),
            [
                (0, "app", "0.1.0"),
                (1, "app", "lib"),
                (1, "app", "bin"),
                (1, "demo", "example"),
                (1, "it", "test"),
                (0, "core", "0.2.0"),
            ]
        );
        // A target does not fold; it starts something.
        assert!(open[1..5].iter().all(|r| r.open.is_none()));
        assert_eq!(open[2].node.actions.len(), 3);
        // core: its features group counts what is on; unfolded, one check
        // box per feature, `default` first, `fancy` locked by it.
        let core = cargo_rows(&[fold("/w", "p/core"), fold("/w", "f/core")]);
        assert_eq!(
            labels(&core)[4..],
            [
                (1, "Features", "2 of 3 on"),
                (2, "default", "fancy"),
                (2, "extra", "fancy"),
                (2, "fancy", "listed by default"),
            ]
        );
        assert_eq!(core[4].open, Some(true));
        let checks: Vec<Check> = core[5..].iter().filter_map(|r| r.node.check).collect();
        let check = |on, can_toggle| Check { on, can_toggle };
        assert_eq!(
            checks,
            [check(true, true), check(false, true), check(true, false)]
        );
        // A row keeps its node without the children.
        assert!(core.iter().all(|r| r.node.children.is_empty()));
    }

    #[test]
    fn a_lone_package_starts_open() {
        let root = PathBuf::from("/w");
        let tree = cargo().tree(&Choices::Null);
        assert_eq!(first_open(&root, &tree), BTreeSet::from([fold("/w", "")]));
        assert_eq!(
            first_open(&root, &tree[..1]),
            BTreeSet::from([fold("/w", ""), fold("/w", "p/app")])
        );
    }

    #[test]
    fn expand_all_and_collapse_all() {
        let tree = cargo().tree(&Choices::Null);
        let projects: Vec<(PathBuf, &[Node])> = vec![(PathBuf::from("/w"), &tree)];
        assert_eq!(
            all_folds(&projects, true),
            BTreeSet::from([
                fold("/w", ""),
                fold("/w", "p/app"),
                fold("/w", "p/core"),
                fold("/w", "f/core"),
            ])
        );
        assert_eq!(
            tree_rows(&projects, &[], &all_folds(&projects, true)).len(),
            12
        );
        assert_eq!(
            all_folds(&projects, false),
            BTreeSet::from([fold("/w", "")])
        );
        assert_eq!(
            tree_rows(&projects, &[], &all_folds(&projects, false)).len(),
            2
        );
    }

    /// Two build tools in one repository: each project under a row of its
    /// own, the scripts drawn by the same rows as cargo's targets.
    #[test]
    fn several_projects_each_get_a_row() {
        let cargo_tree = cargo().tree(&Choices::Null);
        let scripts = Scripts(
            PathBuf::from("/w/web"),
            &[("build", "vite build"), ("test", "vitest run")],
        );
        let scripts_tree = scripts.tree(&Choices::Null);
        let projects: Vec<(PathBuf, &[Node])> = vec![
            (PathBuf::from("/w"), &cargo_tree),
            (scripts.root().to_path_buf(), &scripts_tree),
        ];
        let titles = vec![
            (".".to_string(), "Cargo".to_string()),
            ("web".to_string(), "Scripts".to_string()),
        ];
        let folded = tree_rows(&projects, &titles, &BTreeSet::new());
        assert_eq!(labels(&folded), [(0, ".", "Cargo"), (0, "web", "Scripts")]);
        assert!(folded.iter().all(|r| r.header && r.open == Some(false)));
        // As first shown: both rows open, and the scripts' lone unit.
        let mut open = first_open(&projects[0].0, projects[0].1);
        open.extend(first_open(&projects[1].0, projects[1].1));
        let rows = tree_rows(&projects, &titles, &open);
        assert_eq!(
            labels(&rows),
            [
                (0, ".", "Cargo"),
                (1, "app", "0.1.0"),
                (1, "core", "0.2.0"),
                (0, "web", "Scripts"),
                (1, "site", "1.0.0"),
                (2, "build", "vite build"),
                (2, "test", "vitest run"),
            ]
        );
        let projects_of: Vec<usize> = rows.iter().map(|r| r.project).collect();
        assert_eq!(projects_of, [0, 0, 0, 1, 1, 1, 1]);
        // A script runs and has nothing to debug or tick.
        let build = &rows[5];
        assert_eq!(build.node.primary().map(|a| a.id), Some("run"));
        assert!(build.node.action(ActionKind::Debug).is_none() && build.node.check.is_none());
        assert_eq!(node_icon(&build.node, &SCRIPTS), ("weep/console", "$"));
        // A unit shows its own build tool's icon.
        assert_eq!(node_icon(&rows[4].node, &SCRIPTS).0, "weep/console");
        assert_eq!(
            node_icon(&rows[1].node, &weep_cargo::CARGO.words),
            ("weep/cargo", "◆")
        );
    }

    #[test]
    fn nodes_keep_the_cargo_tools_icons() {
        let rows = cargo_rows(&[fold("/w", "p/app"), fold("/w", "p/core")]);
        let words = weep_cargo::CARGO.words;
        let icons: Vec<&str> = rows.iter().map(|r| node_icon(&r.node, &words).0).collect();
        assert_eq!(
            icons,
            [
                "weep/cargo",
                "expui/nodes/module",
                "weep/console",
                "weep/file-rust",
                "weep/tests",
                "weep/cargo",
                "expui/nodes/module",
                "expui/toolwindows/build",
                "weep/sliders",
            ]
        );
        // The empty tool speaks with the build tool's words.
        assert_eq!(nothing(&words).title, "Cargo");
        assert_eq!(failed(&words, "x").title, "cargo metadata failed");
        assert_eq!(nothing(&NO_TOOL).title, "Build");
    }
}
