//! The cargo lane's side of the workspace (M9, `docs/rust-tools.md`): the
//! Cargo tool (`cargo_tool.rs`: packages, targets, the feature check boxes
//! that write `rust-analyzer.cargo.features`), coverage runs (the table in
//! `coverage.rs`, the lines into `annotations::CoverageStore` for the
//! editor's gutter) and "apply fix" on a compiler suggestion in a run
//! tool's output (`run_tool.rs`), through `weep-cargo`.
//!
//! - **The workspace's packages**: `cargo metadata --no-deps` (it reads the
//!   manifests, builds nothing, writes no lockfile) on the background
//!   executor when the workspace opens with a `Cargo.toml` at its root, on
//!   `weep/cargo/refresh`, and when an open `Cargo.toml` is saved. A target's
//!   row runs through the same in-memory `RunConfig` path as a source file's
//!   run icons (`run_generated`, `debug_generated`), so the tests lane's
//!   `run_as_tests` sees it too.
//! - **Feature choices** are the workspace's: a change writes Fleet's
//!   `rust-analyzer.cargo.features` and `rust-analyzer.cargo.noDefaultFeatures`
//!   into the workspace's `.fleet/settings.json` (M10; a key that comes back
//!   to what the user's settings say is taken out of it again) and calls
//!   `rust_analyzer_config_changed`, the lsp lane's, so the workspace's
//!   running server reads them (its configuration comes from
//!   `settings::for_root`). The user's own values of the two keys are the
//!   fallback. `layout.json` (`cargoFeatures`) keeps the per-package detail
//!   the two keys cannot say (one package without its defaults, where
//!   rust-analyzer's `noDefaultFeatures` is for all); it is used only while
//!   it agrees with the workspace's keys, which win otherwise.
//! - **Coverage**: `weep/coverage/run` covers the test configuration at
//!   the caret's run icon, else the last run when it tested, else
//!   `cargo test --workspace`; the route `weep_cargo::coverage::detect`
//!   finds (cargo llvm-cov, else rustc's own instrumentation with
//!   llvm-profdata and llvm-cov) runs on the background executor; the
//!   report goes into the `CoverageStore`, and the run's state into the
//!   Coverage tool.
//! - **Apply fix**: a run tab answers its `RunViewEvent::ApplyFix` here
//!   (`apply_compiler_fix`): every part is placed before anything is
//!   written; an open document takes its part through its editor as one
//!   undo step, a closed file is rewritten on disk; a fix whose file
//!   changed since the build is refused, with a notification.
//!
//! Nothing here starts cargo for a build unasked (decision 5).
//!
//! M11: which build tool the workspace has is the language table's to say
//! (`pack.rs`): the language with one of its manifests at the root names
//! it, and its packages are read, its manifests' saves watched and its
//! coverage run through what `weep_cargo::build_tool` gives for that name.
//! What comes back is cargo's own shape (`weep_cargo::metadata::Workspace`,
//! the features), which this file and `cargo_tool.rs` draw as before.

use super::*;
use crate::annotations::{CoverageStore, Covered, FileCoverage, LineCoverage};
use crate::cargo_tool::{CargoModel, CargoStatus, CargoToolEvent, Preset};
use crate::coverage::CoverageStatus;
use crate::document::DocumentEvent;
use crate::run_icons::Generated;
use crate::run_tool::FixRequest;
use gpui::Subscription;
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use weep_cargo::coverage::{self as cov, LineStatus};
use weep_cargo::features::{FeatureState, RustAnalyzerFeatures};
use weep_cargo::messages::{self as cargo_messages, Fix};
use weep_cargo::metadata::{self, TargetKind, TargetRun};
use weep_run::RunConfig;

/// The workspace's side of the Cargo tool and of coverage.
#[derive(Default)]
pub(super) struct CargoState {
    model: CargoModel,
    /// Feature choices were set for this workspace (from layout.json or
    /// the settings) once its packages were first read.
    features_known: bool,
    /// The read in flight; a later one wins.
    loading: u64,
    /// The `Cargo.toml` documents whose saves are watched.
    manifests: HashSet<gpui::EntityId>,
    subscriptions: Vec<Subscription>,
    coverage_running: bool,
}

/// The lane's actions on the workspace's root.
pub(super) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::cargo_jump_to_tool))
        .on_action(cx.listener(Workspace::cargo_refresh))
        .on_action(cx.listener(Workspace::coverage_jump_to_tool))
        .on_action(cx.listener(Workspace::coverage_run))
        .on_action(cx.listener(Workspace::coverage_clear))
        .on_action(cx.listener(Workspace::run_apply_fix))
}

/// What the Coverage tool says where no language in the workspace has a
/// build tool that runs tests under coverage (WEEP's own words, estimate).
const NO_BUILD_TOOL: &str = "Nothing in this workspace runs tests under coverage.";

const FEATURES_KEY: &str = "rust-analyzer.cargo.features";
const NO_DEFAULT_KEY: &str = "rust-analyzer.cargo.noDefaultFeatures";

/// The two keys' values in one settings layer, `None` where it sets none.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct FeatureKeys {
    pub features: Option<serde_json::Value>,
    pub no_default: Option<serde_json::Value>,
}

/// What to write into the workspace's settings file so that rust-analyzer
/// reads `ra`, given the user's layer (`user`, the fallback) and the
/// workspace file's own (`workspace`): a value that differs from what the
/// user's layer gives is set (`Some`), a key the workspace file sets though
/// the user's layer already gives the value is taken out (`None`). An
/// absent key reads as rust-analyzer's default: `[]` and `false`.
pub(super) fn workspace_writes(
    user: &FeatureKeys,
    workspace: &FeatureKeys,
    ra: &RustAnalyzerFeatures,
) -> Vec<(&'static str, Option<serde_json::Value>)> {
    let mut writes = Vec::new();
    let pairs = [
        (
            FEATURES_KEY,
            &user.features,
            &workspace.features,
            ra.features_json(),
            serde_json::json!([]),
        ),
        (
            NO_DEFAULT_KEY,
            &user.no_default,
            &workspace.no_default,
            serde_json::Value::Bool(ra.no_default_features),
            serde_json::Value::Bool(false),
        ),
    ];
    for (key, user, own, wanted, default) in pairs {
        let inherited = user.clone().unwrap_or(default);
        if wanted == inherited {
            if own.is_some() {
                writes.push((key, None));
            }
        } else if own.as_ref() != Some(&wanted) {
            writes.push((key, Some(wanted)));
        }
    }
    writes
}

/// A target's run as the in-memory configuration the run icons use
/// (`type: cargo`), read through serde so fields `weep-run` adds keep
/// their defaults.
pub(super) fn run_config(run: &TargetRun) -> RunConfig {
    serde_json::from_value(run.row()).expect("a target's run configuration")
}

/// A coverage report as the store keeps it: absolute paths, 0-based
/// lines, a line with an untaken branch partial.
pub(super) fn store_files(report: &cov::Report) -> BTreeMap<PathBuf, FileCoverage> {
    report
        .files
        .iter()
        .map(|f| {
            let lines = f
                .lines
                .iter()
                .filter_map(|(line, hits)| {
                    let row = (*line as usize).checked_sub(1)?;
                    let covered = match f.row_status(row)? {
                        LineStatus::Covered => Covered::Full,
                        LineStatus::Partial => Covered::Partial,
                        LineStatus::NotCovered => Covered::Missed,
                    };
                    Some(LineCoverage {
                        line: row,
                        covered,
                        hits: *hits,
                    })
                })
                .collect();
            (f.path.clone(), FileCoverage::new(lines))
        })
        .collect()
}

/// What a coverage run by `tool` passes on from the first of `candidates`
/// that is a test configuration of the tool's (a row of its language's
/// type; cargo: what follows `cargo test`), else what covers the whole
/// workspace. With what the run is called.
pub(super) fn coverage_args(
    tool: &weep_cargo::BuildTool,
    candidates: &[RunConfig],
) -> (String, Vec<String>) {
    for c in candidates {
        let its = crate::pack::build_tool_of_run_type(&c.kind).is_some_and(|t| t.id == tool.id);
        if its {
            if let Some(args) = (tool.coverage_args)(&c.cargo_args) {
                return (format!("'{}'", c.name), args);
            }
        }
    }
    let (what, args) = tool.coverage_all;
    (what.into(), args.iter().map(|a| a.to_string()).collect())
}

/// An error's text for a view that keeps `&'static str` (the empty tool's
/// words): leaked, once per error.
fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

impl Workspace {
    pub(super) fn init_cargo(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let tool = self.rust_tools.cargo.clone();
        let sub = cx.subscribe(&tool, |this, _, event: &CargoToolEvent, cx| {
            this.on_cargo_tool_event(event.clone(), cx)
        });
        self.cargo.subscriptions.push(sub);
        // The saves of `Cargo.toml` documents, as they are opened.
        let sub = cx.observe_self(|this, cx| this.watch_manifests(cx));
        self.cargo.subscriptions.push(sub);
        self.load_cargo_metadata(cx);
    }

    /// Subscribes to the saves of each open manifest (`Cargo.toml`) not
    /// watched yet.
    fn watch_manifests(&mut self, cx: &mut Context<Self>) {
        let new: Vec<Entity<Document>> = self
            .documents
            .iter()
            .filter(|d| !self.cargo.manifests.contains(&d.entity_id()))
            .filter(|d| {
                // A build tool's manifest, whichever language's.
                d.read(cx)
                    .path
                    .as_ref()
                    .is_some_and(|p| weep_lang::of_manifest(p).is_some())
            })
            .cloned()
            .collect();
        for doc in new {
            self.cargo.manifests.insert(doc.entity_id());
            let sub = cx.subscribe(&doc, |this, _, event: &DocumentEvent, cx| {
                if matches!(event, DocumentEvent::Saved) {
                    this.load_cargo_metadata(cx);
                }
            });
            self.cargo.subscriptions.push(sub);
        }
    }

    /// Reads the workspace's packages again (a workspace without a build
    /// tool's manifest at its root, a `Cargo.toml`, has none).
    fn load_cargo_metadata(&mut self, cx: &mut Context<Self>) {
        let Some((_, tool)) = crate::pack::build_tool_at(&self.root) else {
            self.cargo.model.status = CargoStatus::NoManifest;
            self.cargo.model.workspace = None;
            self.push_cargo_model(cx);
            return;
        };
        self.cargo.loading += 1;
        let number = self.cargo.loading;
        self.cargo.model.status = CargoStatus::Loading;
        self.push_cargo_model(cx);
        let root = self.root.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { (tool.load)(&root) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.cargo.loading == number {
                    this.cargo_metadata_loaded(result, cx);
                }
            });
        })
        .detach();
    }

    fn cargo_metadata_loaded(
        &mut self,
        result: Result<metadata::Workspace, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(ws) => {
                self.cargo.model.status = CargoStatus::Ready;
                if !self.cargo.features_known {
                    self.cargo.features_known = true;
                    // The workspace's keys (its file's over the user's) say
                    // the choice; layout.json's copy adds the per-package
                    // detail while it agrees with them.
                    let s = settings::for_root(cx, &self.root);
                    let features = s
                        .get(FEATURES_KEY)
                        .cloned()
                        .unwrap_or(serde_json::json!([]));
                    let no_default = s.bool(NO_DEFAULT_KEY).unwrap_or(false);
                    let said = FeatureState::from_rust_analyzer(&ws, &features, no_default);
                    let says = said.to_rust_analyzer(&ws);
                    self.cargo.model.features = Layout::load_cargo_features(&self.root)
                        .map(|saved| FeatureState::from_json(&saved))
                        .filter(|saved| {
                            let ra = saved.to_rust_analyzer(&ws);
                            ra.features_json() == says.features_json()
                                && ra.no_default_features == says.no_default_features
                        })
                        .unwrap_or(said);
                    self.cargo.model.features.retain_known(&ws);
                    self.cargo.model.workspace = Some(Arc::new(ws));
                } else {
                    self.cargo.model.features.retain_known(&ws);
                    self.cargo.model.workspace = Some(Arc::new(ws));
                }
            }
            Err(e) => {
                // Paths in the workspace read short.
                let root = format!("{}/", self.root.display());
                self.cargo.model.status = CargoStatus::Failed(leak(e.replace(&root, "")));
            }
        }
        self.push_cargo_model(cx);
    }

    /// Hands the tool the model, with the caveats of the features'
    /// rust-analyzer form.
    fn push_cargo_model(&mut self, cx: &mut Context<Self>) {
        self.cargo.model.caveats = match &self.cargo.model.workspace {
            Some(ws) => self.cargo.model.features.to_rust_analyzer(ws).caveats,
            None => Vec::new(),
        };
        let model = self.cargo.model.clone();
        self.rust_tools
            .cargo
            .update(cx, |tool, cx| tool.set_model(model, cx));
    }

    /// Writes the keys rust-analyzer reads for the choices into the
    /// workspace's settings file, when they differ, and tells the server.
    fn write_rust_analyzer_features(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.cargo.model.workspace.clone() else {
            return;
        };
        let ra = self.cargo.model.features.to_rust_analyzer(&ws);
        let writes = {
            let user = Self::settings(cx);
            let user = FeatureKeys {
                features: user.get(FEATURES_KEY).cloned(),
                no_default: user.get(NO_DEFAULT_KEY).cloned(),
            };
            let own = FeatureKeys {
                features: settings::workspace_value(cx, &self.root, FEATURES_KEY).cloned(),
                no_default: settings::workspace_value(cx, &self.root, NO_DEFAULT_KEY).cloned(),
            };
            workspace_writes(&user, &own, &ra)
        };
        if writes.is_empty() {
            return;
        }
        for (key, value) in writes {
            settings::set_workspace_value(&self.root, key, value, cx);
        }
        // The lsp lane's: the running server reads its keys again.
        self.rust_analyzer_config_changed(cx);
    }

    /// New choices: written for rust-analyzer into the workspace's
    /// settings, their per-package detail kept in layout.json, shown.
    fn set_feature_state(&mut self, state: FeatureState, cx: &mut Context<Self>) {
        self.cargo.model.features = state;
        Layout::save_cargo_features(&self.root, self.cargo.model.features.to_json());
        self.write_rust_analyzer_features(cx);
        self.push_cargo_model(cx);
    }

    fn on_cargo_tool_event(&mut self, event: CargoToolEvent, cx: &mut Context<Self>) {
        let ws = self.cargo.model.workspace.clone();
        match event {
            CargoToolEvent::Refresh => self.load_cargo_metadata(cx),
            CargoToolEvent::Toggle { package, feature } => {
                let Some(ws) = ws else { return };
                let mut state = self.cargo.model.features.clone();
                match state.toggle(&ws, &package, &feature) {
                    Ok(()) => self.set_feature_state(state, cx),
                    Err(e) => self.notify_error("Feature not changed", e, cx),
                }
            }
            CargoToolEvent::Preset(preset) => {
                let Some(ws) = ws else { return };
                let mut state = self.cargo.model.features.clone();
                match preset {
                    Preset::AllFeatures => state.all_features(&ws),
                    Preset::NoDefaultFeatures => state.no_default_features(&ws),
                    Preset::Reset => state.reset(),
                }
                self.set_feature_state(state, cx);
            }
            CargoToolEvent::Run {
                package,
                kind,
                target,
                debug,
            } => self.run_cargo_target(&package, kind, &target, debug, false, cx),
            CargoToolEvent::Test {
                package,
                kind,
                target,
            } => self.run_cargo_target(&package, kind, &target, false, true, cx),
        }
    }

    /// Runs (or debugs, or tests) a target as its row says, with its
    /// package's chosen features.
    fn run_cargo_target(
        &mut self,
        package: &str,
        kind: TargetKind,
        target: &str,
        debug: bool,
        unit_tests: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(ws) = self.cargo.model.workspace.clone() else {
            return;
        };
        let Some(p) = ws.package(package) else { return };
        let Some(t) = p.target(kind, target) else {
            return;
        };
        let features = self.cargo.model.features.package_args(package);
        let run = if unit_tests {
            ws.test_target(p, t, &features)
        } else {
            ws.run_target(p, t, &features)
        };
        let Some(run) = run else { return };
        let config = run_config(&run);
        if debug {
            let debug = weep_run::cargo::debugs_its_target(&config.cargo_args);
            self.debug_generated(Generated { config, debug }, cx);
        } else {
            self.run_generated(config, cx);
        }
    }

    /// `weep/cargo/jump-to-tool`.
    fn cargo_jump_to_tool(
        &mut self,
        _: &CargoJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::Cargo, window, cx);
    }

    /// `weep/cargo/refresh`: `cargo metadata` again.
    fn cargo_refresh(&mut self, _: &CargoRefresh, window: &mut Window, cx: &mut Context<Self>) {
        self.jump_to_tool(Tool::Cargo, window, cx);
        self.load_cargo_metadata(cx);
    }

    /// `weep/coverage/jump-to-tool`.
    fn coverage_jump_to_tool(
        &mut self,
        _: &CoverageJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::Coverage, window, cx);
    }

    fn set_coverage_status(&mut self, status: CoverageStatus, cx: &mut Context<Self>) {
        self.rust_tools
            .coverage
            .update(cx, |tool, cx| tool.set_status(status, cx));
    }

    /// `weep/coverage/run`: the tests under coverage, its result into the
    /// table and `annotations::CoverageStore`.
    fn coverage_run(&mut self, _: &CoverageRun, window: &mut Window, cx: &mut Context<Self>) {
        self.jump_to_tool(Tool::Coverage, window, cx);
        if self.cargo.coverage_running {
            return;
        }
        let candidates: Vec<RunConfig> = self
            .run_icon_at_caret(cx)
            .map(|g| g.config)
            .into_iter()
            .chain(self.run_icons.last_run.clone())
            .collect();
        // The build tool with its manifest at the root, else of a language
        // the workspace holds a file of (M11).
        let Some(tool) = self.present.build_tool(&self.root) else {
            self.set_coverage_status(CoverageStatus::Failed(NO_BUILD_TOOL), cx);
            return;
        };
        let (what, args) = coverage_args(tool, &candidates);
        let (root, target_dir) = match &self.cargo.model.workspace {
            Some(ws) => (ws.root.clone(), ws.target_directory.clone()),
            None => (self.root.clone(), self.root.join("target")),
        };
        self.cargo.coverage_running = true;
        self.set_coverage_status(CoverageStatus::Running(what.clone()), cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                // M10: with the toolchain chosen for the workspace.
                .background_spawn(async move { (tool.coverage)(&root, &target_dir, &args) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.cargo.coverage_running = false;
                this.coverage_done(what, result, cx);
            });
        })
        .detach();
    }

    fn coverage_done(
        &mut self,
        what: String,
        result: Result<cov::Outcome, cov::CoverageError>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(outcome) => {
                let files = store_files(&outcome.report);
                CoverageStore::global(cx).update(cx, |s, cx| s.set(files, cx));
                let route = match outcome.route {
                    cov::Route::CargoLlvmCov => "cargo llvm-cov",
                    cov::Route::Bare => "-C instrument-coverage",
                };
                let status = CoverageStatus::Done {
                    what: format!("{what}, through {route}"),
                    tests_failed: outcome.tests_failed,
                };
                self.set_coverage_status(status, cx);
            }
            Err(e) => {
                self.set_coverage_status(CoverageStatus::Failed(leak(e.to_string())), cx);
            }
        }
    }

    /// `weep/coverage/clear`: the last run's result goes, and with it the
    /// gutter's stripes.
    fn coverage_clear(&mut self, _: &CoverageClear, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(store) = CoverageStore::try_global(cx) {
            store.update(cx, |store, cx| store.clear(cx));
        }
        if !self.cargo.coverage_running {
            self.set_coverage_status(CoverageStatus::Idle, cx);
        }
    }

    /// `weep/run/apply-fix`: the first fix the shown run tab offers (else
    /// the latest run tab's).
    fn run_apply_fix(&mut self, _: &RunApplyFix, _: &mut Window, cx: &mut Context<Self>) {
        let panel = self.panel(Side::Bottom);
        let shown = panel
            .tools
            .get(panel.active)
            .filter(|t| t.tool == Tool::Run)
            .and_then(|t| self.run_view(t.instance))
            .cloned();
        let views: Vec<Entity<RunView>> = shown
            .into_iter()
            .chain(self.runs.iter().rev().map(|(_, v)| v.clone()))
            .collect();
        for view in views {
            if view.update(cx, |v, cx| v.apply_first_fix(cx)) {
                return;
            }
        }
        self.notify(Level::Info, "No fix to apply", None, cx);
    }

    /// The document open at `path` (paths compared as they are on disk).
    fn cargo_document_at(&self, path: &Path, cx: &App) -> Option<Entity<Document>> {
        let same = |a: &Path| a == path || a.canonicalize().ok() == path.canonicalize().ok();
        self.documents
            .iter()
            .find(|d| d.read(cx).path.as_deref().is_some_and(same))
            .cloned()
    }

    /// An editor showing `document`, the active one first.
    fn cargo_editor_of(&self, document: &Entity<Document>, cx: &App) -> Option<Entity<EditorView>> {
        if let Some(e) = self.active_editor() {
            if &e.read(cx).document == document {
                return Some(e.clone());
            }
        }
        self.panes
            .iter()
            .flat_map(|p| p.tabs.iter().filter_map(|t| t.editor()))
            .find(|e| &e.read(cx).document == document)
            .cloned()
    }

    /// A run tab's [`RunViewEvent::ApplyFix`]: the fix applied, the tab
    /// told how it went.
    pub(super) fn apply_compiler_fix(&mut self, request: FixRequest, cx: &mut Context<Self>) {
        let result = self.try_compiler_fix(&request.fix, &request.root, cx);
        if let Err(e) = &result {
            self.notify_error("Fix not applied", e.clone(), cx);
        }
        if let Some(view) = request.view.upgrade() {
            view.update(cx, |v, cx| v.fix_done(request.index, result, cx));
        }
    }

    /// Places every part of `fix` first (an open document's in its text,
    /// a closed file's on disk, checked against what rustc read), then
    /// writes the closed files and edits the documents.
    fn try_compiler_fix(
        &mut self,
        fix: &Fix,
        root: &Path,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        enum Part {
            Open(Entity<Document>, Vec<(Range<usize>, String)>),
            Closed(cargo_messages::FileFix),
        }
        let mut parts = Vec::new();
        for file in fix.files() {
            let path = root.join(file);
            match self.cargo_document_at(&path, cx) {
                Some(doc) => {
                    let text = doc.read(cx).buffer.text();
                    let changes = fix.changes_in(file, &text).map_err(|e| e.to_string())?;
                    let edits = changes.into_iter().map(|c| (c.range, c.text)).collect();
                    parts.push(Part::Open(doc, edits));
                }
                None => parts.push(Part::Closed(
                    fix.file_change(root, file).map_err(|e| e.to_string())?,
                )),
            }
        }
        for part in &parts {
            if let Part::Closed(f) = part {
                let text = std::fs::read_to_string(&f.path)
                    .map_err(|e| format!("Cannot read {}: {e}", f.path.display()))?;
                std::fs::write(&f.path, cargo_messages::apply(&text, &f.changes))
                    .map_err(|e| format!("Cannot write {}: {e}", f.path.display()))?;
            }
        }
        for part in parts {
            if let Part::Open(doc, edits) = part {
                match self.cargo_editor_of(&doc, cx) {
                    Some(editor) => editor.update(cx, |e, cx| e.replace_ranges_in_place(edits, cx)),
                    None => {
                        let text = doc.read(cx).buffer.text();
                        let changes: Vec<cargo_messages::TextChange> = edits
                            .into_iter()
                            .map(|(range, text)| cargo_messages::TextChange { range, text })
                            .collect();
                        let new = cargo_messages::apply(&text, &changes);
                        doc.update(cx, |d, cx| d.edit(cx, |b| b.set_text(&new)));
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use weep_cargo::features::CargoFeatures;

    fn ra(features: CargoFeatures, no_default: bool) -> RustAnalyzerFeatures {
        RustAnalyzerFeatures {
            features,
            no_default_features: no_default,
            caveats: Vec::new(),
        }
    }

    fn keys(features: Option<serde_json::Value>, no_default: Option<bool>) -> FeatureKeys {
        FeatureKeys {
            features,
            no_default: no_default.map(serde_json::Value::Bool),
        }
    }

    #[test]
    fn only_keys_that_differ_are_written_into_the_workspace() {
        let none = ra(CargoFeatures::Selected(Vec::new()), false);
        let unset = keys(None, None);
        // Absent keys read as rust-analyzer's defaults.
        assert!(workspace_writes(&unset, &unset, &none).is_empty());
        let extra = ra(CargoFeatures::Selected(vec!["extra".into()]), true);
        assert_eq!(
            workspace_writes(&unset, &unset, &extra),
            vec![
                ("rust-analyzer.cargo.features", Some(json!(["extra"]))),
                ("rust-analyzer.cargo.noDefaultFeatures", Some(json!(true))),
            ]
        );
        // Already in the workspace's file: nothing.
        let own = keys(Some(json!(["extra"])), Some(true));
        assert!(workspace_writes(&unset, &own, &extra).is_empty());
        // Back to the defaults: the workspace's keys go, the user's apply.
        assert_eq!(
            workspace_writes(&unset, &own, &none),
            vec![
                ("rust-analyzer.cargo.features", None),
                ("rust-analyzer.cargo.noDefaultFeatures", None),
            ]
        );
    }

    #[test]
    fn the_user_s_keys_are_the_fallback() {
        // A global value from before M10 keeps working: no write while the
        // choice is what it says.
        let user = keys(Some(json!("all")), Some(false));
        let all = ra(CargoFeatures::All, false);
        assert!(workspace_writes(&user, &keys(None, None), &all).is_empty());
        // A workspace that wants the defaults says so over the user's "all".
        let none = ra(CargoFeatures::Selected(Vec::new()), false);
        assert_eq!(
            workspace_writes(&user, &keys(None, None), &none),
            vec![("rust-analyzer.cargo.features", Some(json!([])))]
        );
    }

    #[test]
    fn a_target_runs_as_a_cargo_configuration() {
        let run = TargetRun {
            name: "run app".into(),
            cargo_args: vec!["run".into(), "--package".into(), "app".into()],
            working_dir: PathBuf::from("/w"),
            debug: true,
        };
        let config = run_config(&run);
        assert_eq!(config.kind, "cargo");
        assert_eq!(config.name, "run app");
        assert_eq!(config.cargo_args, run.cargo_args);
        assert_eq!(config.working_dir.as_deref(), Some("/w"));
        assert!(config.program.is_none());
    }

    #[test]
    fn coverage_takes_the_first_test_configuration() {
        let config = |name: &str, kind: &str, args: &[&str]| {
            serde_json::from_value::<RunConfig>(json!({
                "name": name, "type": kind, "cargoArgs": args,
            }))
            .unwrap()
        };
        let run = config("run app", "cargo", &["run"]);
        let test = config("test adds", "cargo", &["test", "--lib", "--", "adds"]);
        let shell = config("x", "command", &["test"]);
        assert_eq!(
            coverage_args(&weep_cargo::CARGO, &[run.clone(), shell, test]),
            (
                "'test adds'".to_string(),
                vec!["--lib".into(), "--".into(), "adds".into()]
            )
        );
        assert_eq!(
            coverage_args(&weep_cargo::CARGO, &[run]),
            (
                "cargo test --workspace".to_string(),
                vec!["--workspace".to_string()]
            )
        );
    }

    #[test]
    fn reports_become_the_stores_lines() {
        let report = cov::parse_lcov(
            "SF:/w/src/lib.rs\nDA:1,3\nDA:2,0\nDA:4,1\nBRDA:4,0,0,1\nBRDA:4,0,1,0\nend_of_record\n",
        );
        let files = store_files(&report);
        let file = &files[Path::new("/w/src/lib.rs")];
        let lines: Vec<(usize, Covered, u64)> = file
            .lines()
            .iter()
            .map(|l| (l.line, l.covered, l.hits))
            .collect();
        assert_eq!(
            lines,
            [
                (0, Covered::Full, 3),
                (1, Covered::Missed, 0),
                (3, Covered::Partial, 1)
            ]
        );
    }
}
