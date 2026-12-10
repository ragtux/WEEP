//! The build tools' side of the workspace (M9 as the cargo lane, M12 for
//! any build tool; `docs/rust-tools.md`): the build tool's tool
//! (`cargo_tool.rs`: with cargo, packages, targets, the feature check
//! boxes that write `rust-analyzer.cargo.features`), coverage runs (the
//! table in `coverage.rs`, the lines into `annotations::CoverageStore` for
//! the editor's gutter) and "apply fix" on a compiler suggestion in a run
//! tool's output (`run_tool.rs`), through `weep-cargo`.
//!
//! - **The projects**: every manifest of a build tool the language table
//!   names, at the workspace's root or below it (the root folder's own
//!   files and the file index, so what git ignores is not looked at), is
//!   read by its build tool on the background executor
//!   (`weep_cargo::build::load_all`: the shallowest first, a manifest a
//!   project already read covers is skipped, a workspace's members; no more
//!   than [`PROJECT_LIMIT`] a build tool). With cargo that is `cargo
//!   metadata --no-deps` (it reads the manifests, builds nothing, writes
//!   no lockfile). They are read when the workspace opens, when the index
//!   finds other manifests than were read, on `weep/build/refresh`, and
//!   when an open manifest is saved. A node's action runs through the same
//!   in-memory `RunConfig` path as a source file's run icons
//!   (`run_generated`, `debug_generated`), so the tests lane's
//!   `run_as_tests` sees it too.
//! - **Choices** (cargo's features) are the workspace's: a change writes
//!   the settings keys the project names (`Project::settings`; cargo:
//!   Fleet's `rust-analyzer.cargo.features` and
//!   `rust-analyzer.cargo.noDefaultFeatures`) into the workspace's
//!   `.fleet/settings.json` (M10; a key that comes back to what the user's
//!   settings say is taken out of it again) and calls
//!   `server_config_changed`, the lsp lane's, so the workspace's running
//!   server reads them. The user's own values of the keys are the
//!   fallback. `layout.json` (`cargoFeatures`) keeps the detail the keys
//!   cannot say (one package without its defaults, where rust-analyzer's
//!   `noDefaultFeatures` is for all); it is used only while it agrees with
//!   the workspace's keys, which win otherwise. Of several projects of one
//!   build tool the first is the one the keys and `layout.json` speak for;
//!   the others' choices last as long as the window and reach their own
//!   runs alone.
//! - **Coverage**: `weep/coverage/run` covers the test configuration at
//!   the caret's run icon, else the last run when it tested, else
//!   everything, with the build tool of the project the active file is in
//!   (else the first that measures coverage); the run is the build tool's
//!   (`weep_cargo::build::Coverer`; cargo: cargo llvm-cov, else rustc's
//!   own instrumentation with llvm-profdata and llvm-cov) on the
//!   background executor; its per-line hits go into the `CoverageStore`,
//!   and the run's state into the Coverage tool.
//! - **Apply fix**: a run tab answers its `RunViewEvent::ApplyFix` here
//!   (`apply_compiler_fix`): every part is placed before anything is
//!   written; an open document takes its part through its editor as one
//!   undo step, a closed file is rewritten on disk; a fix whose file
//!   changed since the build is refused, with a notification.
//! - **Quiet until needed** (rule 4): the two tools' actions answer, in
//!   Goto and from the keymap, only where a language present has the rung
//!   (`pack::Present::hidden_actions`).
//!
//! - **A manifest's own run icons** (the web pack): a manifest whose
//!   build tool names places in its text that start something
//!   (`BuildTool::places`; a `package.json`'s scripts) shows a run icon
//!   on each one's row, through the document's run icons as a source
//!   file's are (`run_icons::RunIcons::of_places`), so the gutter, its
//!   menu and the clicks are the same. The text is read again on every
//!   edit, saved or not; no process starts and no server is asked.
//!
//! Nothing here starts a build unasked (decision 5).
//!
//! Which build tools the workspace has is the language table's to say
//! (`pack.rs`). What each reads is a `weep_cargo::build::Project`, the
//! same shape for all, which `cargo_tool.rs` draws.

use super::*;
use crate::annotations::{CoverageStore, Covered, FileCoverage, LineCoverage};
use crate::cargo_tool::{BuildEvent, BuildModel, BuildStatus, Shown};
use crate::coverage::CoverageStatus;
use crate::document::DocumentEvent;
use crate::pack::Rung;
use crate::run_icons::Generated;
use crate::run_tool::FixRequest;
use gpui::Subscription;
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use weep_cargo::build::{self, Choices, Coverer, FileHits, Loaded, Setting};
use weep_cargo::messages::{self as cargo_messages, Fix};
use weep_cargo::BuildTool;
use weep_run::RunConfig;

/// How many projects of one build tool are read (an estimate: a
/// repository of fixtures may hold hundreds of manifests no workspace
/// joins, and each is a process).
pub(super) const PROJECT_LIMIT: usize = 8;

/// The workspace's side of the build tool's tool and of coverage.
#[derive(Default)]
pub(super) struct CargoState {
    model: BuildModel,
    /// The build tool of each project of the model, in its order.
    tools: Vec<&'static BuildTool>,
    /// The manifests last read (relative to the root, per build tool).
    read: Vec<(&'static str, Vec<PathBuf>)>,
    /// What the last read said beside its projects (what it left unread).
    read_notes: Vec<String>,
    /// The read in flight; a later one wins.
    loading: u64,
    /// The manifests' documents whose saves are watched.
    manifests: HashSet<gpui::EntityId>,
    subscriptions: Vec<Subscription>,
    coverage_running: bool,
    /// The open manifests whose own text names what to run (the web
    /// pack), each followed through its edits.
    places: Vec<(gpui::WeakEntity<Document>, Subscription, Subscription)>,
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

/// What to write into the workspace's settings file so that whoever reads
/// the keys reads `wanted`, given the user's layer (`user`, the fallback)
/// and the workspace file's own (`workspace`): a value that differs from
/// what the user's layer gives is set (`Some`), a key the workspace file
/// sets though the user's layer already gives the value is taken out
/// (`None`). An absent key reads as the setting's default.
pub(super) fn workspace_writes(
    user: &dyn Fn(&str) -> Option<serde_json::Value>,
    workspace: &dyn Fn(&str) -> Option<serde_json::Value>,
    wanted: &[Setting],
) -> Vec<(&'static str, Option<serde_json::Value>)> {
    let mut writes = Vec::new();
    for setting in wanted {
        let inherited = user(setting.key).unwrap_or_else(|| setting.default.clone());
        let own = workspace(setting.key);
        if setting.value == inherited {
            if own.is_some() {
                writes.push((setting.key, None));
            }
        } else if own.as_ref() != Some(&setting.value) {
            writes.push((setting.key, Some(setting.value.clone())));
        }
    }
    writes
}

/// A node's launch as the in-memory configuration the run icons use, read
/// through serde so fields `weep-run` adds keep their defaults.
pub(super) fn run_config(row: &serde_json::Value) -> Option<RunConfig> {
    serde_json::from_value(row.clone()).ok()
}

/// A coverage run's files as the store keeps them: a line that never ran
/// missed, one with an untaken branch partial.
pub(super) fn store_files(files: &[FileHits]) -> BTreeMap<PathBuf, FileCoverage> {
    files
        .iter()
        .map(|f| {
            let lines = f
                .lines
                .iter()
                .map(|l| LineCoverage {
                    line: l.line,
                    covered: match (l.hits, l.partial) {
                        (0, _) => Covered::Missed,
                        (_, true) => Covered::Partial,
                        (_, false) => Covered::Full,
                    },
                    hits: l.hits,
                })
                .collect();
            (f.path.clone(), FileCoverage::new(lines))
        })
        .collect()
}

/// What a coverage run by the build tool `tool` passes on from the first
/// of `candidates` that is a test configuration of the tool's (a row of
/// its language's type that its coverer says runs tests), else what covers
/// everything. With what the run is called.
pub(super) fn coverage_args(
    tool: &str,
    coverer: &Coverer,
    candidates: &[RunConfig],
) -> (String, Vec<String>) {
    for c in candidates {
        let its = crate::pack::build_tool_of_run_type(&c.kind).is_some_and(|t| t.id == tool);
        if !its {
            continue;
        }
        let row = serde_json::to_value(c).unwrap_or_default();
        if let Some(args) = (coverer.args)(&row) {
            return (format!("'{}'", c.name), args);
        }
    }
    let (what, args) = coverer.all;
    (what.into(), args.iter().map(|a| a.to_string()).collect())
}

/// Where the test configuration a coverage run takes from `candidates`
/// (the first that its build tool's coverer runs, as [`coverage_args`]
/// chooses) runs: its `file` (a test file, a `node` row's script), else
/// its `packageFile`, else its `workingDir`, against the workspace's
/// `root`. `None` when none is chosen or the row names no place; the
/// project is then the active file's.
pub(super) fn coverage_anchor(candidates: &[RunConfig], root: &Path) -> Option<PathBuf> {
    let chosen = candidates.iter().find(|c| {
        let row = serde_json::to_value(c).unwrap_or_default();
        crate::pack::build_tool_of_run_type(&c.kind)
            .and_then(|t| t.coverage)
            .is_some_and(|coverer| (coverer.args)(&row).is_some())
    })?;
    let text = |key: &str| {
        chosen
            .rest
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    let place = text("file")
        .or_else(|| text("packageFile"))
        .or_else(|| chosen.working_dir.clone())
        .filter(|p| !p.is_empty())?;
    let place = weep_run::config::expand_variables(&place, root, None);
    Some(root.join(place))
}

/// A project's label where several are shown: its folder in the workspace,
/// `.` for the workspace's own.
pub(super) fn project_title(workspace: &Path, project: &Path) -> String {
    match project.strip_prefix(workspace) {
        Ok(rel) if rel.as_os_str().is_empty() => ".".into(),
        Ok(rel) => rel.display().to_string(),
        Err(_) => project.display().to_string(),
    }
}

/// What one build tool read: each manifest with its project or the error,
/// and how many manifests the limit left unread.
pub(super) struct Read {
    tool: &'static BuildTool,
    projects: Vec<(PathBuf, Loaded)>,
    unread: usize,
}

/// Where the tool stands after a read, and what to say of it: the first
/// error (with paths in the workspace read short) while nothing else is
/// said, and the manifests the limit left out.
pub(super) fn read_status(
    workspace: &Path,
    errors: &[String],
    unread: usize,
) -> (Option<String>, Vec<String>) {
    let root = format!("{}/", workspace.display());
    let error = errors.first().map(|e| e.replace(&root, ""));
    let mut notes = Vec::new();
    if unread > 0 {
        let s = if unread == 1 { "" } else { "s" };
        notes.push(format!(
            "{unread} more manifest{s} not read (the first {PROJECT_LIMIT} of a build tool are)"
        ));
    }
    (error, notes)
}

/// An error's text for a view that keeps `&'static str` (the empty tool's
/// words): leaked, once per error.
fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// The build tools' manifests among the files of the root folder itself
/// and the index's `entries` (relative paths): a pass over every file.
pub(super) fn build_manifests_at(
    root: &Path,
    entries: &[String],
) -> Vec<crate::pack::Manifests<&'static BuildTool>> {
    let top = crate::pack::root_files(root);
    let files: Vec<&str> = top.iter().chain(entries).map(String::as_str).collect();
    crate::pack::build_tools_among(&files)
}

impl Workspace {
    pub(super) fn init_cargo(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let tool = self.rust_tools.cargo.clone();
        let sub = cx.subscribe(&tool, |this, _, event: &BuildEvent, cx| {
            this.on_build_event(event.clone(), cx)
        });
        self.cargo.subscriptions.push(sub);
        // The saves of the manifests' documents, as they are opened.
        let sub = cx.observe_self(|this, cx| this.watch_manifests(cx));
        self.cargo.subscriptions.push(sub);
        self.load_build_projects(cx);
    }

    /// A document was opened (`document_for`): a manifest whose build
    /// tool names what its text starts gets its run icons, now and after
    /// every edit.
    pub(super) fn manifest_places_opened(
        &mut self,
        doc: &Entity<Document>,
        cx: &mut Context<Self>,
    ) {
        let names_places = doc
            .read(cx)
            .path
            .as_deref()
            .and_then(crate::pack::build_tool_of_manifest)
            .is_some_and(|tool| tool.places.is_some());
        if !names_places {
            return;
        }
        let events = cx.subscribe(doc, |this, doc, event: &DocumentEvent, cx| {
            if matches!(event, DocumentEvent::Changed | DocumentEvent::Saved) {
                this.set_manifest_places(&doc, cx);
            }
        });
        // Smart Mode going off clears every document's run icons with the
        // server's: a manifest's own are put back.
        let observe = cx.observe(doc, |this, doc, cx| {
            if !doc.read(cx).has_run_icons() {
                this.set_manifest_places(&doc, cx);
            }
        });
        self.cargo.places.retain(|(d, _, _)| d.upgrade().is_some());
        self.cargo.places.push((doc.downgrade(), events, observe));
        self.set_manifest_places(doc, cx);
    }

    /// Reads a manifest's text for what it starts and hands the document
    /// the run icons.
    fn set_manifest_places(&mut self, doc: &Entity<Document>, cx: &mut Context<Self>) {
        let (path, version, text) = {
            let d = doc.read(cx);
            let Some(path) = d.path.clone() else {
                return;
            };
            (path, d.buffer.version(), d.buffer.text())
        };
        let Some(places) = crate::pack::build_tool_of_manifest(&path).and_then(|t| t.places) else {
            return;
        };
        let icons = crate::run_icons::RunIcons::of_places(
            &path,
            version,
            crate::run_icons::place_icons(places(&path, &self.root, &text)),
        );
        doc.update(cx, |d, cx| d.set_run_icons(icons, cx));
    }

    /// Subscribes to the saves of each open manifest not watched yet.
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
                    this.load_build_projects(cx);
                }
            });
            self.cargo.subscriptions.push(sub);
        }
    }

    /// The manifests of the build tools in the workspace: among the root
    /// folder's own files and the file index.
    fn build_manifests(&self) -> Vec<crate::pack::Manifests<&'static BuildTool>> {
        build_manifests_at(&self.root, self.file_index.entries())
    }

    /// The file index was rebuilt: the projects are read again when it
    /// holds other manifests than were read (a package in a folder below
    /// the root is known only now). `found`: [`build_manifests_at`] of the
    /// new index, read with the walk off the main thread.
    pub(super) fn build_tools_indexed(
        &mut self,
        found: Vec<crate::pack::Manifests<&'static BuildTool>>,
        cx: &mut Context<Self>,
    ) {
        let found: Vec<(&'static str, Vec<PathBuf>)> =
            found.into_iter().map(|m| (m.tool.id, m.paths)).collect();
        if found != self.cargo.read {
            self.load_build_projects(cx);
        }
    }

    /// Reads the workspace's projects again (a workspace without a build
    /// tool's manifest has none).
    fn load_build_projects(&mut self, cx: &mut Context<Self>) {
        let found = self.build_manifests();
        self.cargo.read = found.iter().map(|m| (m.tool.id, m.paths.clone())).collect();
        self.cargo.loading += 1;
        if found.is_empty() {
            self.cargo.model.status = BuildStatus::NoManifest;
            self.cargo.model.projects.clear();
            self.cargo.tools.clear();
            self.cargo.read_notes.clear();
            self.push_build_model(cx);
            return;
        }
        let number = self.cargo.loading;
        self.cargo.model.status = BuildStatus::Loading;
        self.push_build_model(cx);
        let root = self.root.clone();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_spawn(async move {
                    found
                        .into_iter()
                        .map(|m| {
                            let manifests: Vec<PathBuf> =
                                m.paths.iter().map(|p| root.join(p)).collect();
                            let (projects, unread) =
                                build::load_all(&manifests, PROJECT_LIMIT, &|dir| {
                                    (m.tool.load)(dir)
                                });
                            Read {
                                tool: m.tool,
                                projects,
                                unread,
                            }
                        })
                        .collect::<Vec<Read>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.cargo.loading == number {
                    this.build_projects_loaded(read, cx);
                }
            });
        })
        .detach();
    }

    fn build_projects_loaded(&mut self, read: Vec<Read>, cx: &mut Context<Self>) {
        let before: Vec<(Shown, &'static BuildTool)> =
            std::mem::take(&mut self.cargo.model.projects)
                .into_iter()
                .zip(std::mem::take(&mut self.cargo.tools))
                .collect();
        let mut errors = Vec::new();
        let mut unread = 0;
        for one in read {
            unread += one.unread;
            let mut first = true;
            for (manifest, loaded) in one.projects {
                let project = match loaded {
                    Ok(project) => project,
                    Err(e) => {
                        errors.push(e);
                        // What was read before stays while its manifest
                        // does not read.
                        let dir = manifest.parent().unwrap_or(Path::new(""));
                        if let Some((old, tool)) = before
                            .iter()
                            .find(|(old, tool)| tool.id == one.tool.id && old.project.root() == dir)
                        {
                            self.cargo.model.projects.push(old.clone());
                            self.cargo.tools.push(tool);
                            first = false;
                        }
                        continue;
                    }
                };
                let known = before
                    .iter()
                    .find(|(old, tool)| {
                        tool.id == one.tool.id && old.project.root() == project.root()
                    })
                    .map(|(old, _)| old.choices.clone());
                let choices = match known {
                    Some(mut choices) => {
                        project.retain(&mut choices);
                        choices
                    }
                    None => {
                        // The workspace's keys (its file's over the
                        // user's) say the choice; layout.json's copy adds
                        // the detail while it agrees with them, for the
                        // build tool's first project.
                        let s = settings::for_root(cx, &self.root);
                        let saved = first
                            .then(|| Layout::load_cargo_features(&self.root))
                            .flatten();
                        project.choices(&|key| s.get(key).cloned(), saved.as_ref())
                    }
                };
                first = false;
                self.cargo.model.projects.push(Shown {
                    words: one.tool.words,
                    title: project_title(&self.root, project.root()),
                    project,
                    choices,
                });
                self.cargo.tools.push(one.tool);
            }
        }
        let (error, notes) = read_status(&self.root, &errors, unread);
        self.cargo.model.status = match error {
            Some(e) => BuildStatus::Failed(leak(e)),
            None => BuildStatus::Ready,
        };
        self.cargo.read_notes = notes;
        self.push_build_model(cx);
    }

    /// Hands the tool the model, with what the projects say under the tree
    /// (cargo: the caveats of the features' rust-analyzer form).
    fn push_build_model(&mut self, cx: &mut Context<Self>) {
        self.cargo.model.words = self.present.build_tools().first().map(|t| t.words);
        let mut notes: Vec<String> = self
            .cargo
            .model
            .projects
            .iter()
            .flat_map(|p| p.project.notes(&p.choices))
            .collect();
        notes.extend(self.cargo.read_notes.iter().cloned());
        self.cargo.model.notes = notes;
        let model = self.cargo.model.clone();
        self.rust_tools
            .cargo
            .update(cx, |tool, cx| tool.set_model(model, cx));
    }

    /// Whether the project at `ix` is the one the settings keys and
    /// `layout.json` speak for: the first of its build tool.
    fn speaks_for_settings(&self, ix: usize) -> bool {
        let tools = &self.cargo.tools;
        tools
            .get(ix)
            .is_some_and(|tool| tools.iter().position(|t| t.id == tool.id) == Some(ix))
    }

    /// Writes the settings keys the project's choices are read from by
    /// others (cargo: rust-analyzer's) into the workspace's settings file,
    /// when they differ, and tells the servers.
    fn write_choice_settings(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(shown) = self.cargo.model.projects.get(ix) else {
            return;
        };
        let wanted = shown.project.settings(&shown.choices);
        let writes = {
            let user = Self::settings(cx);
            workspace_writes(
                &|key| user.get(key).cloned(),
                &|key| settings::workspace_value(cx, &self.root, key).cloned(),
                &wanted,
            )
        };
        if writes.is_empty() {
            return;
        }
        for (key, value) in writes {
            settings::set_workspace_value(&self.root, key, value, cx);
        }
        // The lsp lane's: the running server reads its keys again.
        self.server_config_changed(cx);
    }

    /// New choices: written into the workspace's settings for whoever
    /// reads them, their detail kept in layout.json, shown.
    fn set_choices(&mut self, ix: usize, choices: Choices, cx: &mut Context<Self>) {
        let Some(shown) = self.cargo.model.projects.get_mut(ix) else {
            return;
        };
        shown.choices = choices.clone();
        if self.speaks_for_settings(ix) {
            Layout::save_cargo_features(&self.root, choices);
            self.write_choice_settings(ix, cx);
        }
        self.push_build_model(cx);
    }

    fn on_build_event(&mut self, event: BuildEvent, cx: &mut Context<Self>) {
        match event {
            BuildEvent::Refresh => self.load_build_projects(cx),
            BuildEvent::Toggle { project, node } => {
                let Some(shown) = self.cargo.model.projects.get(project) else {
                    return;
                };
                let mut choices = shown.choices.clone();
                match shown.project.toggle(&mut choices, &node) {
                    Ok(()) => self.set_choices(project, choices, cx),
                    Err(e) => {
                        let title = shown.words.refused;
                        self.notify_error(title, e, cx)
                    }
                }
            }
            BuildEvent::Preset { project, id } => {
                let Some(shown) = self.cargo.model.projects.get(project) else {
                    return;
                };
                let mut choices = shown.choices.clone();
                shown.project.preset(&mut choices, id);
                self.set_choices(project, choices, cx);
            }
            BuildEvent::Launch {
                project,
                node,
                action,
                debug,
            } => {
                // What the node's action starts, with the project's
                // choices (cargo: the package's chosen features).
                let launch = self
                    .cargo
                    .model
                    .projects
                    .get(project)
                    .and_then(|shown| shown.project.launch(&shown.choices, &node, action));
                let Some(launch) = launch else { return };
                let Some(config) = run_config(&launch.row) else {
                    return;
                };
                if debug {
                    let debug = launch.debug;
                    self.debug_generated(Generated { config, debug }, cx);
                } else {
                    self.run_generated(config, cx);
                }
            }
        }
    }

    /// Whether an action of a tool on `rung` answers here; where no
    /// language present has the rung it is left to whoever else binds the
    /// key (rule 4 of admission).
    fn rung_answers(&self, rung: Rung, cx: &mut Context<Self>) -> bool {
        let answers = self.present.has(rung);
        if !answers {
            cx.propagate();
        }
        answers
    }

    /// The tools this workspace calls otherwise than by their own name:
    /// the build tool's tool, by the build tools present
    /// (`pack::build_tool_title`: "npm" in a web workspace, "Cargo and
    /// npm" where both are), for its tab, the `+` chooser and Goto's
    /// Tools.
    pub(super) fn tool_titles(&self) -> ToolTitles {
        self.present
            .build_tool_title()
            .map(|(name, icon)| (Tool::Cargo, name.into(), icon))
            .into_iter()
            .collect()
    }

    /// The titles of the build tool's tool's actions here, for Goto's
    /// Actions.
    pub(super) fn tool_action_titles(&self) -> Vec<(&'static str, String)> {
        self.present
            .build_tool_title()
            .map(|(name, _)| crate::pack::build_tool_action_titles(&name))
            .unwrap_or_default()
    }

    /// `weep/build/jump-to-tool`.
    fn cargo_jump_to_tool(
        &mut self,
        _: &CargoJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rung_answers(Rung::BuildTool, cx) {
            self.jump_to_tool(Tool::Cargo, window, cx);
        }
    }

    /// `weep/build/refresh`: the manifests read again.
    fn cargo_refresh(&mut self, _: &CargoRefresh, window: &mut Window, cx: &mut Context<Self>) {
        if self.rung_answers(Rung::BuildTool, cx) {
            self.jump_to_tool(Tool::Cargo, window, cx);
            self.load_build_projects(cx);
        }
    }

    /// `weep/coverage/jump-to-tool`.
    fn coverage_jump_to_tool(
        &mut self,
        _: &CoverageJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rung_answers(Rung::Coverage, cx) {
            self.jump_to_tool(Tool::Coverage, window, cx);
        }
    }

    fn set_coverage_status(&mut self, status: CoverageStatus, cx: &mut Context<Self>) {
        self.rust_tools
            .coverage
            .update(cx, |tool, cx| tool.set_status(status, cx));
    }

    /// What a coverage run runs with: the build tool of the project
    /// `anchor` is in (where the configuration run stands,
    /// [`coverage_anchor`]), else of the project the active file is in,
    /// else of the first project that measures coverage, with that
    /// project's root and where it builds; with no project read, the first
    /// build tool of a language present that measures it, at the
    /// workspace's root.
    fn coverage_target(
        &self,
        anchor: Option<PathBuf>,
        cx: &App,
    ) -> Option<(&'static BuildTool, Coverer, PathBuf, Option<PathBuf>)> {
        let covering: Vec<(&Shown, &'static BuildTool, Coverer)> = self
            .cargo
            .model
            .projects
            .iter()
            .zip(&self.cargo.tools)
            .filter_map(|(shown, tool)| Some((shown, *tool, tool.coverage?)))
            .collect();
        let roots: Vec<&Path> = covering.iter().map(|(s, ..)| s.project.root()).collect();
        let active = || self.active_editor().and_then(|e| e.read(cx).path(cx));
        let ix = anchor
            .and_then(|place| build::project_of(&place, &roots))
            .or_else(|| active().and_then(|file| build::project_of(&file, &roots)))
            .unwrap_or(0);
        if let Some((shown, tool, coverer)) = covering.get(ix) {
            let project = &shown.project;
            return Some((
                tool,
                *coverer,
                project.root().to_path_buf(),
                project.output_dir(),
            ));
        }
        let tool = self
            .present
            .build_tools()
            .into_iter()
            .find(|t| t.coverage.is_some())?;
        Some((tool, tool.coverage?, self.root.clone(), None))
    }

    /// `weep/coverage/run`: the tests under coverage, its result into the
    /// table and `annotations::CoverageStore`.
    fn coverage_run(&mut self, _: &CoverageRun, window: &mut Window, cx: &mut Context<Self>) {
        if !self.rung_answers(Rung::Coverage, cx) {
            return;
        }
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
        let anchor = coverage_anchor(&candidates, &self.root);
        let Some((tool, coverer, root, output)) = self.coverage_target(anchor, cx) else {
            self.set_coverage_status(CoverageStatus::Failed(NO_BUILD_TOOL), cx);
            return;
        };
        let (what, args) = coverage_args(tool.id, &coverer, &candidates);
        self.cargo.coverage_running = true;
        self.set_coverage_status(CoverageStatus::Running(what.clone()), cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                // M10: with the toolchain chosen for the workspace.
                .background_spawn(async move { (coverer.run)(&root, output.as_deref(), &args) })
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
        result: Result<build::Coverage, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(coverage) => {
                let files = store_files(&coverage.files);
                CoverageStore::global(cx).update(cx, |s, cx| s.set(files, cx));
                let status = CoverageStatus::Done {
                    what: format!("{what}, through {}", coverage.through),
                    tests_failed: coverage.tests_failed,
                };
                self.set_coverage_status(status, cx);
            }
            Err(e) => {
                self.set_coverage_status(CoverageStatus::Failed(leak(e)), cx);
            }
        }
    }

    /// `weep/coverage/clear`: the last run's result goes, and with it the
    /// gutter's stripes.
    fn coverage_clear(&mut self, _: &CoverageClear, _: &mut Window, cx: &mut Context<Self>) {
        if !self.rung_answers(Rung::Coverage, cx) {
            return;
        }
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
        self.every_tab()
            .filter_map(|t| t.editor())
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
    use serde_json::{json, Value};
    use weep_cargo::build::LineHits;
    use weep_cargo::project::{FEATURES_KEY, NO_DEFAULT_KEY};

    /// The two keys cargo's features are written to, as a project names
    /// them.
    fn wanted(features: Value, no_default: bool) -> Vec<Setting> {
        vec![
            Setting {
                key: FEATURES_KEY,
                value: features,
                default: json!([]),
            },
            Setting {
                key: NO_DEFAULT_KEY,
                value: Value::Bool(no_default),
                default: Value::Bool(false),
            },
        ]
    }

    fn layer(features: Option<Value>, no_default: Option<bool>) -> impl Fn(&str) -> Option<Value> {
        move |key| match key {
            FEATURES_KEY => features.clone(),
            NO_DEFAULT_KEY => no_default.map(Value::Bool),
            _ => None,
        }
    }

    #[test]
    fn only_keys_that_differ_are_written_into_the_workspace() {
        let none = wanted(json!([]), false);
        let unset = layer(None, None);
        // Absent keys read as their defaults.
        assert!(workspace_writes(&unset, &unset, &none).is_empty());
        let extra = wanted(json!(["extra"]), true);
        assert_eq!(
            workspace_writes(&unset, &unset, &extra),
            vec![
                ("rust-analyzer.cargo.features", Some(json!(["extra"]))),
                ("rust-analyzer.cargo.noDefaultFeatures", Some(json!(true))),
            ]
        );
        // Already in the workspace's file: nothing.
        let own = layer(Some(json!(["extra"])), Some(true));
        assert!(workspace_writes(&unset, &own, &extra).is_empty());
        // Back to the defaults: the workspace's keys go, the user's apply.
        assert_eq!(
            workspace_writes(&unset, &own, &none),
            vec![
                ("rust-analyzer.cargo.features", None),
                ("rust-analyzer.cargo.noDefaultFeatures", None),
            ]
        );
        // A project that writes no key (a script runner) writes nothing.
        assert!(workspace_writes(&unset, &own, &[]).is_empty());
    }

    #[test]
    fn the_user_s_keys_are_the_fallback() {
        // A global value from before M10 keeps working: no write while the
        // choice is what it says.
        let user = layer(Some(json!("all")), Some(false));
        let unset = layer(None, None);
        assert!(workspace_writes(&user, &unset, &wanted(json!("all"), false)).is_empty());
        // A workspace that wants the defaults says so over the user's "all".
        assert_eq!(
            workspace_writes(&user, &unset, &wanted(json!([]), false)),
            vec![("rust-analyzer.cargo.features", Some(json!([])))]
        );
    }

    #[test]
    fn a_launch_runs_as_a_configuration() {
        let row = json!({
            "name": "run app",
            "type": "cargo",
            "cargoArgs": ["run", "--package", "app"],
            "workingDir": "/w",
        });
        let config = run_config(&row).unwrap();
        assert_eq!(config.kind, "cargo");
        assert_eq!(config.name, "run app");
        assert_eq!(config.cargo_args, ["run", "--package", "app"]);
        assert_eq!(config.working_dir.as_deref(), Some("/w"));
        assert!(config.program.is_none());
        // A script runner's: a `command` row.
        let script = json!({"name": "build", "type": "command", "program": "sh",
            "args": ["-c", "make site"]});
        let config = run_config(&script).unwrap();
        assert_eq!((config.kind.as_str(), config.args.len()), ("command", 2));
        assert!(run_config(&json!("nope")).is_none());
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
        let cargo = &weep_cargo::CARGO;
        let coverer = cargo.coverage.unwrap();
        assert_eq!(
            coverage_args(cargo.id, &coverer, &[run.clone(), shell, test.clone()]),
            (
                "'test adds'".to_string(),
                vec!["--lib".into(), "--".into(), "adds".into()]
            )
        );
        assert_eq!(
            coverage_args(cargo.id, &coverer, &[run]),
            (
                "cargo test --workspace".to_string(),
                vec!["--workspace".to_string()]
            )
        );
        // Another build tool's coverer is not handed cargo's rows.
        let other = Coverer {
            args: |_| Some(vec!["never".into()]),
            all: ("every test", &["--all"]),
            run: |_, _, _| Err("not run".into()),
        };
        assert_eq!(
            coverage_args("scripts", &other, &[test]),
            ("every test".to_string(), vec!["--all".to_string()])
        );
    }

    #[test]
    fn coverage_runs_where_its_configuration_stands() {
        let row = |value: Value| serde_json::from_value::<RunConfig>(value).unwrap();
        let root = Path::new("/w");
        let node_test = row(
            json!({"name": "t", "type": "node", "file": "nodet/test/a.test.js",
            "nodeOptions": "--test"}),
        );
        let plain = row(json!({"name": "m", "type": "node", "file": "main.js"}));
        let vitest =
            row(json!({"name": "v", "type": "vitest", "file": "$PROJECT_DIR$/web/a.test.ts"}));
        let cargo = row(json!({"name": "c", "type": "cargo", "cargoArgs": ["test"],
            "workingDir": "crates/x"}));
        let bare = row(json!({"name": "c", "type": "cargo", "cargoArgs": ["test"]}));
        let anchor = |rows: &[RunConfig]| coverage_anchor(rows, root);
        // A row that runs no tests is passed over for the next.
        assert_eq!(
            anchor(&[plain.clone(), node_test]),
            Some(PathBuf::from("/w/nodet/test/a.test.js"))
        );
        assert_eq!(anchor(&[plain]), None);
        assert_eq!(anchor(&[vitest]), Some(PathBuf::from("/w/web/a.test.ts")));
        assert_eq!(anchor(&[cargo]), Some(PathBuf::from("/w/crates/x")));
        // No place named: the active file decides.
        assert_eq!(anchor(&[bare]), None);
        assert_eq!(anchor(&[]), None);
    }

    #[test]
    fn hits_become_the_stores_lines() {
        let line = |line, hits, partial| LineHits {
            line,
            hits,
            partial,
        };
        let files = store_files(&[FileHits {
            path: PathBuf::from("/w/src/lib.rs"),
            lines: vec![line(0, 3, false), line(1, 0, false), line(3, 1, true)],
        }]);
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

    #[test]
    fn a_project_is_named_by_its_folder() {
        let w = Path::new("/w");
        assert_eq!(project_title(w, Path::new("/w")), ".");
        assert_eq!(project_title(w, Path::new("/w/app")), "app");
        assert_eq!(project_title(w, Path::new("/w/tools/gen")), "tools/gen");
        assert_eq!(project_title(w, Path::new("/elsewhere")), "/elsewhere");
    }

    #[test]
    fn a_read_says_its_first_error_and_what_it_left() {
        let w = Path::new("/w");
        assert_eq!(read_status(w, &[], 0), (None, Vec::new()));
        let errors = vec![
            "error: failed to parse manifest at `/w/app/Cargo.toml`".to_string(),
            "second".to_string(),
        ];
        let (error, notes) = read_status(w, &errors, 2);
        assert_eq!(
            error.as_deref(),
            Some("error: failed to parse manifest at `app/Cargo.toml`")
        );
        assert_eq!(
            notes,
            ["2 more manifests not read (the first 8 of a build tool are)"]
        );
        assert!(read_status(w, &[], 1).1[0].starts_with("1 more manifest not"));
    }
}
