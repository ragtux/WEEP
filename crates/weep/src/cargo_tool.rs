//! The Cargo tool (M9, the cargo lane; `docs/rust-tools.md`): the workspace's
//! packages, their targets and their features as check boxes that write
//! `rust-analyzer.cargo.features`, from `weep_cargo::metadata` through
//! `workspace/cargo.rs`.
//!
//! The workspace hands the view a [`CargoModel`] (what `cargo metadata`
//! read, the feature choices, the caveats of their rust-analyzer form) and
//! the view asks for what it cannot do itself through [`CargoToolEvent`]:
//! run or debug a target, tick a feature, read the workspace again. It asks
//! to open a file or show a menu through [`ToolEvent`].
//!
//! The tree ([`tree_rows`], tested): a package (chevron, name, version),
//! under it its targets by kind (icon, name, kind) and a "Features" group
//! (chevron, how many are on) whose rows are check boxes; a feature kept on
//! by something else shows the reason and cannot be unticked. A target's
//! row runs it on a double click or Enter, and offers Run and Debug at its
//! right end and in its right-click menu. Fleet has no such tool: the
//! layout reuses the Breakpoints tool's measured rows (`tree_row_height`,
//! the 16 px chevron box, Git's check box) and its header; the icons and
//! the words are estimates (`docs/fleet-probe.md`, M9 cargo).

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
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use weep_cargo::features::{self, resolve, FeatureRow, FeatureState, Resolved};
use weep_cargo::metadata::{Target, TargetKind, Workspace};

/// Where reading the workspace stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum CargoStatus {
    /// The folder has no `Cargo.toml`.
    #[default]
    NoManifest,
    Loading,
    /// `cargo metadata` failed: cargo's words (leaked once per error, for
    /// the empty tool's `&'static str`).
    Failed(&'static str),
    Ready,
}

/// What the workspace shows in the tool.
#[derive(Clone, Default)]
pub struct CargoModel {
    pub status: CargoStatus,
    /// The last workspace read (kept while a refresh runs).
    pub workspace: Option<Arc<Workspace>>,
    pub features: FeatureState,
    /// Where rust-analyzer's run icons will build otherwise than the
    /// features say (`RustAnalyzerFeatures::caveats`).
    pub caveats: Vec<String>,
}

/// A bulk change of the feature choices (the tool's "⋯" menu).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    AllFeatures,
    NoDefaultFeatures,
    Reset,
}

/// What the tool asks of the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CargoToolEvent {
    Refresh,
    /// Run (or debug) a target, by package name, kind and target name.
    Run {
        package: String,
        kind: TargetKind,
        target: String,
        debug: bool,
    },
    /// A lib's or bin's unit tests.
    Test {
        package: String,
        kind: TargetKind,
        target: String,
    },
    Toggle {
        package: String,
        feature: String,
    },
    Preset(Preset),
}

/// What a tree row folds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fold {
    Package(String),
    Features(String),
}

/// A row of the tree; packages and targets by their index in the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Package {
        package: usize,
        open: bool,
    },
    Target {
        package: usize,
        target: usize,
    },
    Features {
        package: usize,
        open: bool,
        on: usize,
        total: usize,
    },
    Feature {
        package: usize,
        row: FeatureRow,
    },
}

impl Row {
    /// How far in the row sits (levels of the tree).
    pub fn depth(&self) -> usize {
        match self {
            Row::Package { .. } => 0,
            Row::Target { .. } | Row::Features { .. } => 1,
            Row::Feature { .. } => 2,
        }
    }

    pub fn package(&self) -> usize {
        match self {
            Row::Package { package, .. }
            | Row::Target { package, .. }
            | Row::Features { package, .. }
            | Row::Feature { package, .. } => *package,
        }
    }

    /// What the row folds, when it folds.
    pub fn fold(&self, ws: &Workspace) -> Option<Fold> {
        let name = ws.packages.get(self.package())?.name.clone();
        match self {
            Row::Package { .. } => Some(Fold::Package(name)),
            Row::Features { .. } => Some(Fold::Features(name)),
            _ => None,
        }
    }
}

/// The tree's rows with `open` unfolded: each package, then (open) its
/// targets as the Cargo tool groups them and its features group, then
/// (open) a check box per feature, `default` first.
pub fn tree_rows(
    ws: &Workspace,
    state: &FeatureState,
    resolved: &Resolved,
    open: &BTreeSet<Fold>,
) -> Vec<Row> {
    let mut rows = Vec::new();
    for (pix, p) in ws.packages.iter().enumerate() {
        let package_open = open.contains(&Fold::Package(p.name.clone()));
        rows.push(Row::Package {
            package: pix,
            open: package_open,
        });
        if !package_open {
            continue;
        }
        let mut targets: Vec<(usize, &Target)> = p.targets.iter().enumerate().collect();
        targets.sort_by(|a, b| (a.1.kind, &a.1.name).cmp(&(b.1.kind, &b.1.name)));
        rows.extend(targets.into_iter().map(|(tix, _)| Row::Target {
            package: pix,
            target: tix,
        }));
        if p.features.is_empty() {
            continue;
        }
        let feature_rows = state.rows(ws, resolved, &p.name);
        let features_open = open.contains(&Fold::Features(p.name.clone()));
        rows.push(Row::Features {
            package: pix,
            open: features_open,
            on: feature_rows.iter().filter(|r| r.enabled).count(),
            total: feature_rows.len(),
        });
        if features_open {
            rows.extend(
                feature_rows
                    .into_iter()
                    .map(|row| Row::Feature { package: pix, row }),
            );
        }
    }
    rows
}

/// The folds open when a workspace is first shown: a lone package.
pub fn first_open(ws: &Workspace) -> BTreeSet<Fold> {
    match ws.packages.as_slice() {
        [p] => BTreeSet::from([Fold::Package(p.name.clone())]),
        _ => BTreeSet::new(),
    }
}

/// A target kind's icon (an estimate: Fleet has no Cargo tool) and its
/// glyph in the tui skin.
pub fn kind_icon(kind: TargetKind) -> (&'static str, &'static str) {
    match kind {
        TargetKind::Lib => ("expui/nodes/module", "□"),
        TargetKind::ProcMacro => ("expui/nodes/function", "□"),
        TargetKind::Bin => ("weep/console", "■"),
        TargetKind::Example => ("weep/file-rust", "○"),
        TargetKind::Test => ("weep/tests", "✓"),
        TargetKind::Bench => ("weep/stacks", "±"),
        TargetKind::BuildScript => ("expui/toolwindows/build", "⋯"),
    }
}

/// Whether a target's row runs something (a build script's does not).
pub fn runs(kind: TargetKind) -> bool {
    kind != TargetKind::BuildScript
}

/// Whether the target debugs as it runs (one executable that is what runs).
pub fn debugs(kind: TargetKind) -> bool {
    matches!(
        kind,
        TargetKind::Bin | TargetKind::Example | TargetKind::Test
    )
}

/// A feature row's note: why a locked feature is on, else what it enables.
pub fn feature_note(row: &FeatureRow) -> String {
    if row.enabled && !row.can_toggle {
        let why: Vec<_> = row
            .why
            .iter()
            .filter(|w| **w != features::Why::Chosen)
            .cloned()
            .collect();
        features::describe(&why)
    } else {
        row.enables.join(", ")
    }
}

/// The tool with nothing to show.
fn nothing() -> EmptyState {
    EmptyState {
        icon: "weep/cargo",
        glyph: "◆",
        title: "Cargo",
        description: "Open a folder with a Cargo.toml to see its packages, targets and features",
        button: None,
    }
}

fn failed(error: &'static str) -> EmptyState {
    EmptyState {
        icon: "weep/cargo",
        glyph: "◆",
        title: "cargo metadata failed",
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
    model: CargoModel,
    resolved: Resolved,
    open: BTreeSet<Fold>,
    /// The workspace the folds were set up for (its root).
    shown: Option<PathBuf>,
    selected: usize,
    reveal: bool,
    scroll: ScrollHandle,
    tui_scroll: RowScroll,
}

impl EventEmitter<ToolEvent> for CargoTool {}
impl EventEmitter<CargoToolEvent> for CargoTool {}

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
            model: CargoModel::default(),
            resolved: Resolved::default(),
            open: BTreeSet::new(),
            shown: None,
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
    pub fn set_model(&mut self, model: CargoModel, cx: &mut Context<Self>) {
        if let Some(ws) = &model.workspace {
            self.resolved = resolve(ws, &model.features);
            if self.shown.as_ref() != Some(&ws.root) {
                self.open = first_open(ws);
                self.shown = Some(ws.root.clone());
                self.selected = 0;
            }
        }
        self.model = model;
        cx.notify();
    }

    fn rows(&self) -> Vec<Row> {
        match &self.model.workspace {
            Some(ws) => tree_rows(ws, &self.model.features, &self.resolved, &self.open),
            None => Vec::new(),
        }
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
        if let (Some(fold), true) = (self.fold_of(row), self.is_open(row)) {
            self.open.remove(&fold);
            cx.notify();
            return;
        }
        let depth = row.depth();
        if let Some(parent) = rows[..self.selected]
            .iter()
            .rposition(|r| r.depth() < depth)
        {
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

    fn fold_of(&self, row: &Row) -> Option<Fold> {
        row.fold(self.model.workspace.as_ref()?)
    }

    fn is_open(&self, row: &Row) -> bool {
        matches!(
            row,
            Row::Package { open: true, .. } | Row::Features { open: true, .. }
        )
    }

    /// Enter, or a double click: a fold folds or unfolds, a target runs, a
    /// feature is ticked or unticked.
    fn activate(&mut self, ix: usize, cx: &mut Context<Self>) {
        let rows = self.rows();
        let Some(row) = rows.get(ix) else {
            return;
        };
        match row {
            Row::Package { .. } | Row::Features { .. } => self.toggle_fold(row, cx),
            Row::Target { package, target } => self.run(*package, *target, false, cx),
            Row::Feature { package, row } => self.toggle_feature(*package, row, cx),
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

    fn target(&self, package: usize, target: usize) -> Option<(String, &Target)> {
        let p = self.model.workspace.as_ref()?.packages.get(package)?;
        Some((p.name.clone(), p.targets.get(target)?))
    }

    fn run(&mut self, package: usize, target: usize, debug: bool, cx: &mut Context<Self>) {
        let Some((package, t)) = self.target(package, target) else {
            return;
        };
        if !runs(t.kind) {
            return;
        }
        let event = CargoToolEvent::Run {
            package,
            kind: t.kind,
            target: t.name.clone(),
            debug,
        };
        cx.emit(event);
    }

    fn toggle_feature(&mut self, package: usize, row: &FeatureRow, cx: &mut Context<Self>) {
        if !row.can_toggle {
            return;
        }
        let Some(ws) = &self.model.workspace else {
            return;
        };
        let Some(p) = ws.packages.get(package) else {
            return;
        };
        cx.emit(CargoToolEvent::Toggle {
            package: p.name.clone(),
            feature: row.name.clone(),
        });
    }

    fn click(&mut self, ix: usize, count: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.focus_handle().focus(window, cx);
        self.select(ix, cx);
        let rows = self.rows();
        match rows.get(ix) {
            // A fold opens on one click, as the file tree's folders do.
            Some(row @ (Row::Package { .. } | Row::Features { .. })) => self.toggle_fold(row, cx),
            Some(_) if count == 2 => self.activate(ix, cx),
            _ => {}
        }
    }

    /// A right click on a target: Run, Debug, its unit tests, its source.
    fn row_menu(&mut self, ix: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.select(ix, cx);
        let rows = self.rows();
        let Some(Row::Target { package, target }) = rows.get(ix).cloned() else {
            return;
        };
        let Some((pname, t)) = self.target(package, target) else {
            return;
        };
        let (kind, name, src) = (t.kind, t.name.clone(), t.src_path.clone());
        let tests = t.test
            && matches!(
                kind,
                TargetKind::Lib | TargetKind::ProcMacro | TargetKind::Bin
            );
        let entity = cx.entity();
        let mut entries = Vec::new();
        if runs(kind) {
            let verb = match kind {
                TargetKind::Lib | TargetKind::ProcMacro => "Build",
                TargetKind::Test => "Test",
                TargetKind::Bench => "Bench",
                _ => "Run",
            };
            let e = entity.clone();
            entries.push(MenuEntry::custom(
                format!("{verb} '{name}'"),
                move |_, cx| {
                    e.update(cx, |this, cx| this.run(package, target, false, cx));
                },
            ));
        }
        if debugs(kind) {
            let e = entity.clone();
            entries.push(MenuEntry::custom(
                format!("Debug '{name}'"),
                move |_, cx| {
                    e.update(cx, |this, cx| this.run(package, target, true, cx));
                },
            ));
        }
        if tests {
            let e = entity.clone();
            let (p, n) = (pname.clone(), name.clone());
            entries.push(MenuEntry::custom("Run Unit Tests", move |_, cx| {
                let event = CargoToolEvent::Test {
                    package: p.clone(),
                    kind,
                    target: n.clone(),
                };
                e.update(cx, |_, cx| cx.emit(event));
            }));
        }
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
        cx.emit(ToolEvent::menu(at, entries));
    }

    /// The "⋯" menu: the presets and Refresh.
    fn more_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let entity = cx.entity();
        let preset = |label: &'static str, p: Preset| {
            let e = entity.clone();
            MenuEntry::custom(label, move |_, cx| {
                e.update(cx, |_, cx| cx.emit(CargoToolEvent::Preset(p)));
            })
        };
        let mut entries = Vec::new();
        if self.model.workspace.is_some() {
            entries.push(preset("Enable All Features", Preset::AllFeatures));
            entries.push(preset(
                "Disable Default Features",
                Preset::NoDefaultFeatures,
            ));
            entries.push(preset("Reset Features to Cargo's Defaults", Preset::Reset));
            entries.push(MenuEntry::Separator);
        }
        let e = entity.clone();
        entries.push(MenuEntry::custom("Refresh", move |_, cx| {
            e.update(cx, |_, cx| cx.emit(CargoToolEvent::Refresh));
        }));
        cx.emit(ToolEvent::menu(at, entries));
    }

    /// The row's label and its secondary text.
    fn texts(&self, row: &Row) -> (String, String) {
        let Some(ws) = &self.model.workspace else {
            return Default::default();
        };
        let p = &ws.packages[row.package()];
        match row {
            Row::Package { .. } => (p.name.clone(), p.version.clone()),
            Row::Target { target, .. } => {
                let t = &p.targets[*target];
                let mut kind = t.kind.label().to_string();
                if !t.required_features.is_empty() {
                    kind = format!("{kind}, needs {}", t.required_features.join(", "));
                }
                (t.name.clone(), kind)
            }
            Row::Features { on, total, .. } => ("Features".into(), format!("{on} of {total} on")),
            Row::Feature { row, .. } => (row.name.clone(), feature_note(row)),
        }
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
        let empty = match (&self.model.status, &self.model.workspace) {
            (CargoStatus::NoManifest, _) => Some(nothing()),
            (CargoStatus::Failed(e), None) => Some(failed(e)),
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
            CargoStatus::Loading => Some(("Reading the workspace…".into(), false)),
            CargoStatus::Failed(e) => Some((e.lines().next().unwrap_or("").to_string(), true)),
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
        let count = self
            .model
            .workspace
            .as_ref()
            .map(|w| w.packages.len())
            .unwrap_or(0);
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
            .child(section_title("Packages", &theme, &m))
            .child(
                div()
                    .ml(px(m.breakpoints_count_gap))
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(count.to_string())),
            )
            .child(div().flex_1())
            .child(
                tool_button("cargo-refresh", "expui/run/rerun", "Refresh")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CargoToolEvent::Refresh))),
            )
            .child(
                tool_button("cargo-more", "expui/general/moreHorizontal", "Features")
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
            let (label, note) = self.texts(row);
            let indent = row.depth() as f32 * m.tree_indent;
            let click = entity.clone();
            let menu = entity.clone();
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
            match row {
                Row::Package { open, .. } => {
                    lead.push(chevron(*open).into_any_element());
                    lead.push(
                        icon("weep/cargo", m.icon_size, theme.icon_primary).into_any_element(),
                    );
                }
                Row::Features { open, .. } => {
                    lead.push(chevron(*open).into_any_element());
                    lead.push(
                        icon("weep/sliders", m.icon_size, theme.icon_primary).into_any_element(),
                    );
                }
                Row::Target { package, target } => {
                    let (package, target) = (*package, *target);
                    let kind = self.target(package, target).map(|t| t.1.kind);
                    lead.push(spacer().into_any_element());
                    if let Some(kind) = kind {
                        lead.push(
                            icon(kind_icon(kind).0, m.icon_size, theme.icon_primary)
                                .into_any_element(),
                        );
                        // Run and Debug at the row's end, shown on hover or
                        // on the selected row.
                        let button = |id: &'static str,
                                      path: &'static str,
                                      color: Hsla,
                                      tip: &'static str| {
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
                        if runs(kind) {
                            let e = entity.clone();
                            trail.push(
                                button("cargo-run", "weep/run-gutter", theme.icon_green, "Run")
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        e.update(cx, |this, cx| {
                                            this.run(package, target, false, cx)
                                        });
                                    })
                                    .into_any_element(),
                            );
                        }
                        if debugs(kind) {
                            let e = entity.clone();
                            trail.push(
                                button("cargo-debug", "expui/run/debug", theme.icon_green, "Debug")
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        e.update(cx, |this, cx| {
                                            this.run(package, target, true, cx)
                                        });
                                    })
                                    .into_any_element(),
                            );
                        }
                    }
                }
                Row::Feature { package, row: f } => {
                    lead.push(spacer().into_any_element());
                    let state = if f.enabled {
                        CheckState::All
                    } else {
                        CheckState::Off
                    };
                    let (package, f2) = (*package, f.clone());
                    let e = entity.clone();
                    let check = checkbox(
                        ElementId::NamedInteger("cargo-feature".into(), ix as u64),
                        state,
                        &theme,
                        &m,
                    )
                    .when(!f.can_toggle, |d| d.opacity(0.5).cursor_default())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        e.update(cx, |this, cx| this.toggle_feature(package, &f2, cx));
                    });
                    lead.push(
                        div()
                            .size(px(m.icon_size))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(check)
                            .into_any_element(),
                    );
                    if !f.can_toggle {
                        label_color = theme.list_text_secondary;
                    }
                }
            }
            let tip: Option<String> = match row {
                Row::Feature { row: f, .. } if !f.enables.is_empty() => {
                    Some(format!("Enables {}", f.enables.join(", ")))
                }
                Row::Target { package, target } => {
                    let root = self.model.workspace.as_ref().map(|w| w.root.clone());
                    self.target(*package, *target).map(|t| {
                        let src = &t.1.src_path;
                        let rel = root.as_deref().and_then(|r| src.strip_prefix(r).ok());
                        rel.unwrap_or(src).display().to_string()
                    })
                }
                _ => None,
            };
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
        let caveats = self.model.caveats.iter().map(|c| {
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
        let count = self
            .model
            .workspace
            .as_ref()
            .map(|w| w.packages.len())
            .unwrap_or(0);
        let more = entity.clone();
        let header = div()
            .h(px(cell.h))
            .w(cell.cols(cols))
            .flex_shrink_0()
            .flex()
            .whitespace_nowrap()
            .overflow_hidden()
            .child(gap())
            .child(div().text_color(theme.text_primary).child("Packages "))
            .child(
                div()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(count.to_string())),
            )
            .child(div().flex_1())
            .child(
                skin::button("cargo-refresh", "Refresh", false, &theme, cell)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CargoToolEvent::Refresh))),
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
            .caveats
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
                let (label, note) = self.texts(row);
                let click = entity.clone();
                let menu = entity.clone();
                let indent = 1 + 2 * row.depth();
                let (mark, mark_color): (&str, Hsla) = match row {
                    Row::Package { open, .. } | Row::Features { open, .. } => {
                        (if *open { "▾" } else { "▸" }, theme.text_secondary)
                    }
                    Row::Target { package, target } => (
                        self.target(*package, *target)
                            .map(|t| kind_icon(t.1.kind).1)
                            .unwrap_or(" "),
                        theme.text_secondary,
                    ),
                    Row::Feature { row: f, .. } => (
                        skin::checkbox(f.enabled),
                        if f.can_toggle {
                            theme.text_secondary
                        } else {
                            theme.text_disabled
                        },
                    ),
                };
                let mark_cols = Cell::text_cols(mark) + 1;
                let mut trail: Vec<AnyElement> = Vec::new();
                let mut trail_cols = 0;
                if let Row::Target { package, target } = row {
                    let (package, target) = (*package, *target);
                    if let Some(kind) = self.target(package, target).map(|t| t.1.kind) {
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
                        if runs(kind) {
                            let e = entity.clone();
                            trail.push(
                                cell_button("cargo-run", "▶", theme.icon_green)
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        e.update(cx, |this, cx| {
                                            this.run(package, target, false, cx)
                                        });
                                    })
                                    .into_any_element(),
                            );
                            trail_cols += 2;
                        }
                        if debugs(kind) {
                            let e = entity.clone();
                            trail.push(
                                cell_button("cargo-debug", "●", theme.icon_green)
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        e.update(cx, |this, cx| {
                                            this.run(package, target, true, cx)
                                        });
                                    })
                                    .into_any_element(),
                            );
                            trail_cols += 2;
                        }
                    }
                }
                let room = cols.saturating_sub(indent + mark_cols + trail_cols + 1);
                let label = skin::fit_text(&label, room);
                let note_room = room.saturating_sub(Cell::text_cols(&label) + 1);
                let note = skin::fit_text(&note, note_room);
                let locked = matches!(row, Row::Feature { row: f, .. } if !f.can_toggle);
                let mut mark_el = div()
                    .id(ElementId::NamedInteger("cargo-mark".into(), ix as u64))
                    .w(cell.cols(mark_cols))
                    .flex_shrink_0()
                    .text_color(mark_color)
                    .child(mark);
                if let Row::Feature { package, row: f } = row {
                    let (package, f2) = (*package, f.clone());
                    let e = entity.clone();
                    mark_el = mark_el.when(f.can_toggle, |d| {
                        d.cursor_pointer().on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            e.update(cx, |this, cx| this.toggle_feature(package, &f2, cx));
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

    /// A workspace of two packages, as `cargo metadata` describes one.
    fn workspace() -> Workspace {
        let json = r#"{"packages":[
            {"id":"a","name":"app","version":"0.1.0","manifest_path":"/w/app/Cargo.toml",
             "targets":[{"name":"app","kind":["bin"],"src_path":"/w/app/src/main.rs"},
                        {"name":"it","kind":["test"],"src_path":"/w/app/tests/it.rs"},
                        {"name":"app","kind":["lib"],"src_path":"/w/app/src/lib.rs"}],
             "features":{},"dependencies":[
               {"name":"core","path":"/w/core","kind":null,"uses_default_features":false}]},
            {"id":"c","name":"core","version":"0.2.0","manifest_path":"/w/core/Cargo.toml",
             "targets":[{"name":"core","kind":["lib"],"src_path":"/w/core/src/lib.rs"},
                        {"name":"build-script-build","kind":["custom-build"],"src_path":"/w/core/build.rs"}],
             "features":{"default":["fancy"],"fancy":[],"extra":["fancy"]},"dependencies":[]}],
          "workspace_members":["a","c"],"workspace_root":"/w","target_directory":"/w/target"}"#;
        weep_cargo::metadata::parse(json).unwrap()
    }

    fn rows(open: &[Fold]) -> Vec<Row> {
        let ws = workspace();
        let state = FeatureState::default();
        let resolved = resolve(&ws, &state);
        tree_rows(&ws, &state, &resolved, &open.iter().cloned().collect())
    }

    #[test]
    fn packages_fold_their_targets_and_features() {
        assert_eq!(
            rows(&[]),
            vec![
                Row::Package {
                    package: 0,
                    open: false
                },
                Row::Package {
                    package: 1,
                    open: false
                }
            ]
        );
        // app: lib before bin before test, as the tool groups kinds; no
        // features group for a package without features.
        let open = rows(&[Fold::Package("app".into())]);
        let targets: Vec<usize> = open
            .iter()
            .filter_map(|r| match r {
                Row::Target { target, .. } => Some(*target),
                _ => None,
            })
            .collect();
        assert_eq!(targets, [2, 0, 1]);
        assert!(!open.iter().any(|r| matches!(r, Row::Features { .. })));
        // core: its features group counts what is on; unfolded, one check
        // box per feature, `default` first, `fancy` locked by it.
        let core = rows(&[Fold::Package("core".into()), Fold::Features("core".into())]);
        assert!(core.contains(&Row::Features {
            package: 1,
            open: true,
            on: 2,
            total: 3
        }));
        let features: Vec<(&str, bool, bool)> = core
            .iter()
            .filter_map(|r| match r {
                Row::Feature { row, .. } => Some((row.name.as_str(), row.enabled, row.can_toggle)),
                _ => None,
            })
            .collect();
        assert_eq!(
            features,
            [
                ("default", true, true),
                ("extra", false, true),
                ("fancy", true, false)
            ]
        );
        assert!(core
            .iter()
            .all(|r| r.package() == 1 || matches!(r, Row::Package { .. })));
    }

    #[test]
    fn a_lone_package_starts_open() {
        let ws = workspace();
        assert!(first_open(&ws).is_empty());
        let mut one = ws.clone();
        one.packages.truncate(1);
        assert_eq!(
            first_open(&one),
            BTreeSet::from([Fold::Package("app".into())])
        );
    }

    #[test]
    fn rows_say_what_a_feature_does_or_why_it_is_on() {
        let ws = workspace();
        let state = FeatureState::default();
        let resolved = resolve(&ws, &state);
        let rows = state.rows(&ws, &resolved, "core");
        let note = |name: &str| feature_note(rows.iter().find(|r| r.name == name).unwrap());
        assert_eq!(note("fancy"), "listed by default");
        assert_eq!(note("extra"), "fancy");
        assert_eq!(note("default"), "fancy");
        assert!(runs(TargetKind::Lib) && !runs(TargetKind::BuildScript));
        assert!(debugs(TargetKind::Test) && !debugs(TargetKind::Bench));
        assert_eq!(
            Row::Feature {
                package: 0,
                row: rows[0].clone()
            }
            .depth(),
            2
        );
    }
}
