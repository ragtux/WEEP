//! The tests lane's side of the workspace (M9, `docs/rust-tools.md`): a
//! test configuration or a test's run icon starts a run whose results the
//! Tests tool (`test_tool.rs`) shows as a tree, through `weep_run::testing`.
//! Which runner follows a configuration is the language table's to say
//! (M11, `pack.rs`): the configuration's `"type"` names its test runner
//! (M12: a runner hangs on a run.json type, of which a language may have
//! several), and that runner says whether the command runs tests, what is
//! started for it and how its lines are read. Nothing here or in the tool
//! is a runner's by name; the table has Rust's (`cargo` rows: libtest and
//! nextest) and the web pack's four (`vitest`, `jest`, `mocha` rows and
//! `node` rows that pass `--test`).
//!
//! - [`actions`], from `Workspace::render`: `weep/tests/jump-to-tool`,
//!   `weep/tests/rerun-failed` and Fleet's
//!   `run/test/show-comparison-failure`. Rule 4: WEEP's own two answer
//!   only in a workspace that holds a file of a language with a test
//!   runner ([`offered`]), from the keymap as in Goto's Actions
//!   ([`hidden`]); Fleet's id is Fleet's and always there.
//! - `Workspace::init_tests`, from `Workspace::new`: what the tool asks
//!   (open a test's place, show a comparison, debug a test).
//! - `Workspace::run_as_tests`, from `launch_config` (`runs.rs`) before a
//!   configuration's command starts in a run tab: a configuration its
//!   type's runner takes as a test run (`pack::test_runner_for`; libtest's
//!   are `cargo test`, `cargo bench` and `cargo nextest run`) goes to the
//!   Tests tool instead, which
//!   is shown without taking the focus (estimate: a test started from the
//!   editor's gutter leaves the caret where it is). Rows of run.json and
//!   the source files' run icons both come through it; a debug session
//!   does not. A test configuration with `dependsOn` runs its
//!   dependencies first in a run tab, as any chain does (`runs.rs`), and
//!   the tests only once they all ended well; the tool's Rerun runs them
//!   again first, Rerun Failed does not (estimate). Fleet 1.48, which has
//!   no Tests tool, ran `prep` then `cargo test` as two blocks of one run
//!   tab (the run-gaps probe).
//!
//! What a run needs from the machine is asked of the runner once a window
//! ([`TestsState`], `Runner::setup`) and kept as the runner made it
//! (`Prepared`). libtest's: WEEP's test helper,
//! written into WEEP's cache folder ([`cache_dir`]: `$XDG_CACHE_HOME/weep`,
//! `~/Library/Caches/weep` on macOS), and the host's target triple
//! (`rustc -vV`). Where there is no shell for the script (Windows), WEEP's
//! own executable is the helper: `main` calls `testing::helper_main` first
//! thing. Without a helper the tests report as text.
//! `weep.tests.runner` is handed to the runner (`Runner::prepare`), each
//! of which knows its own values (`Runner::variants`) and passes over
//! another's: libtest's `nextest` turns a `cargo test` into `cargo nextest
//! run` where nextest can run it.

use super::*;
use crate::diff_view::{DiffSource, DiffView};
use crate::test_tool::{comparison_title, TestTool, TestToolEvent};
use weep_run::testing::{Prepared, Runner};
use weep_run::RunConfig;

/// The workspace's side of the Tests tool.
#[derive(Default)]
pub(super) struct TestsState {
    /// What the machine offers each runner's runs (libtest: the helper and
    /// the host's triple), by the runner's name, once asked for.
    setups: Vec<(&'static str, Prepared)>,
}

/// WEEP's cache folder from the environment's values: `$XDG_CACHE_HOME/weep`
/// when that is an absolute path, else under the home folder,
/// `Library/Caches/weep` on macOS and `.cache/weep` elsewhere. `None`
/// without either.
pub(super) fn cache_dir_from(
    xdg: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
    macos: bool,
) -> Option<PathBuf> {
    let absolute = |v: std::ffi::OsString| Some(PathBuf::from(v)).filter(|p| p.is_absolute());
    if let Some(xdg) = xdg.and_then(absolute) {
        return Some(xdg.join("weep"));
    }
    let home = home.and_then(absolute)?;
    Some(if macos {
        home.join("Library").join("Caches").join("weep")
    } else {
        home.join(".cache").join("weep")
    })
}

/// WEEP's cache folder on this machine.
pub(super) fn cache_dir() -> Option<PathBuf> {
    cache_dir_from(
        std::env::var_os("XDG_CACHE_HOME"),
        std::env::var_os("HOME"),
        cfg!(target_os = "macos"),
    )
}

/// The start of the Tests tool's own action ids, for Goto to leave them
/// out of a workspace with no test runner.
pub(super) const ACTIONS: &str = "weep/tests/";

/// Rule 4 for Goto's Actions: the starts of the ids left out, given
/// whether the workspace holds a file of a language with a test runner
/// (`pack::Present`). Fleet's `run/test/show-comparison-failure` is not
/// WEEP's to hide.
pub fn hidden(offered: bool) -> Vec<&'static str> {
    if offered {
        Vec::new()
    } else {
        vec![ACTIONS]
    }
}

/// The lane's actions on the workspace's root. `offered`: a language with
/// a test runner is present; without one WEEP's own two are not bound, so
/// a chord for them falls through as an unbound one does.
pub(super) fn actions(d: Div, offered: bool, cx: &Context<Workspace>) -> Div {
    let d = d.on_action(cx.listener(Workspace::test_show_comparison_failure));
    if !offered {
        return d;
    }
    d.on_action(cx.listener(Workspace::tests_jump_to_tool))
        .on_action(cx.listener(Workspace::tests_rerun_failed))
}

impl Workspace {
    /// The Tests tool's view.
    fn tests_tool(&self) -> &Entity<TestTool> {
        &self.rust_tools.tests
    }

    /// Whether the Tests tool is offered here (rule 4): a language with a
    /// test runner is present.
    pub(super) fn offers_tests(&self) -> bool {
        self.present.offers(Tool::Tests)
    }

    /// The Tests tool's actions Goto leaves out of this workspace.
    pub(super) fn hidden_test_actions(&self) -> Vec<&'static str> {
        hidden(self.offers_tests())
    }

    pub(super) fn init_tests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tool = self.tests_tool().clone();
        cx.subscribe_in(&tool, window, Self::on_test_tool_event)
            .detach();
    }

    fn on_test_tool_event(
        &mut self,
        _: &Entity<TestTool>,
        event: &TestToolEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TestToolEvent::Jump { path, line, column } => {
                self.open_path(path.clone(), false, cx);
                // The tool's places count from 1, the editor's from 0.
                let (row, col) = (
                    line.saturating_sub(1) as usize,
                    column.saturating_sub(1) as usize,
                );
                if let Some(editor) = self.active_editor().cloned() {
                    editor.update(cx, |e, cx| e.goto(row, col, cx));
                }
                self.focus_active_editor(cx);
            }
            TestToolEvent::Compare => self.show_test_comparison(cx),
            TestToolEvent::Debug(config) => self.debug_config(config, cx),
            TestToolEvent::RerunChain(config) => {
                // The row as run.json has it now, as a run tab's Rerun.
                let configs = self.run_configurations_or_notify(cx);
                let config = configs
                    .into_iter()
                    .find(|c| c.name == config.name)
                    .unwrap_or_else(|| (**config).clone());
                self.launch_config(&config, cx);
            }
        }
    }

    /// What the machine offers `runner`'s runs, asked for at its first.
    fn test_setup(&mut self, runner: &'static Runner, command: &weep_run::Command) -> Prepared {
        if let Some((_, setup)) = self.tests.setups.iter().find(|(id, _)| *id == runner.id) {
            return setup.clone();
        }
        let own = std::env::current_exe().ok();
        let setup = (runner.setup)(cache_dir().as_deref(), own.as_deref(), command);
        self.tests.setups.push((runner.id, setup.clone()));
        setup
    }

    /// Whether `config` is a test configuration, which the Tests tool runs
    /// rather than a run tab.
    pub(super) fn is_test_config(&self, config: &RunConfig, cx: &App) -> bool {
        self.config_command(config, cx)
            .is_ok_and(|origin| crate::pack::test_runner_for(&config.kind, &origin).is_some())
    }

    /// Whether the Tests tool runs `config` itself (a test configuration),
    /// rather than a run tab its command. Its `dependsOn` has run by now
    /// (`launch_config`): a Rerun in the tool runs them again.
    pub(super) fn run_as_tests(&mut self, config: &RunConfig, cx: &mut Context<Self>) -> bool {
        let Ok(origin) = self.config_command(config, cx) else {
            // `launch_config` says what is wrong with it.
            return false;
        };
        let Some(runner) = crate::pack::test_runner_for(&config.kind, &origin) else {
            return false;
        };
        let variant = Self::settings(cx)
            .str("weep.tests.runner")
            .map(str::to_string);
        let command = (runner.prepare)(&origin, variant.as_deref());
        let setup = self.test_setup(runner, &command);
        let Some(plan) = (runner.plan)(&command, &setup) else {
            return false;
        };
        let name = config.name.clone();
        let chained = (!config.depends_on.is_empty()).then(|| config.clone());
        self.tests_tool().clone().update(cx, |tool, cx| {
            tool.start(name, runner, origin, plan, chained, cx)
        });
        self.reveal_tests_tool(cx);
        true
    }

    /// Shows the Tests tool without taking the focus: in the panel holding
    /// it, else in its own (`workbench::tool_side`).
    fn reveal_tests_tool(&mut self, cx: &mut Context<Self>) {
        // Dragged among the editor's tabs: shown there.
        if let Some((p, ix)) = self.hosted_tool(|t| t.tool == Tool::Tests) {
            self.panes[p].active = Some(ix);
            cx.notify();
            return;
        }
        let side = self
            .side_showing(Tool::Tests)
            .unwrap_or_else(|| workbench::tool_side(Tool::Tests));
        let panel = self.panel_mut(side);
        let ix = match panel.seek(|t| t.tool == Tool::Tests) {
            Some(ix) => ix,
            None => {
                panel.tools.push(ToolTab::single(Tool::Tests));
                panel.tools.len() - 1
            }
        };
        panel.active = ix;
        panel.open = true;
        self.save_layout();
        cx.notify();
    }

    /// The selected failed comparison (else the run's first) as a diff
    /// tab: its two sides in the runner's order and by its names for them
    /// (libtest's `left` and `right`).
    fn show_test_comparison(&mut self, cx: &mut Context<Self>) {
        let tool = self.tests_tool().read(cx);
        let dialect = tool.dialect();
        let Some((name, comparison)) = tool.comparison() else {
            self.notify_error(
                "Show Difference",
                "No failed test of the last run compares two values.".to_string(),
                cx,
            );
            return;
        };
        let (left, right) = (dialect.texts)(&comparison);
        let title = comparison_title(&name, &dialect);
        let source = DiffSource::texts(title.clone(), None, left, right);
        let view = cx.new(|cx| DiffView::custom(title, vec![source], cx));
        self.open_diff_tab(view, cx);
    }

    /// `weep/tests/jump-to-tool`.
    fn tests_jump_to_tool(
        &mut self,
        _: &TestsJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::Tests, window, cx);
    }

    /// `weep/tests/rerun-failed`: the last run's failed tests again.
    fn tests_rerun_failed(
        &mut self,
        _: &TestsRerunFailed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::Tests, window, cx);
        self.tests_tool()
            .clone()
            .update(cx, |tool, cx| tool.rerun_failed(cx));
    }

    /// `run/test/show-comparison-failure` (Fleet's id): the selected failed
    /// test's assert as a diff of left and right.
    fn test_show_comparison_failure(
        &mut self,
        _: &TestShowComparisonFailure,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_test_comparison(cx);
    }
}

#[cfg(test)]
mod unit {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn the_cache_folder_follows_xdg_then_home() {
        // Absolute paths as this platform spells them: with a drive on Windows.
        let root = if cfg!(windows) { "C:" } else { "" };
        let os = |s: &str| Some(OsString::from(s.replace('~', root)));
        let path = |s: &str| Some(PathBuf::from(s.replace('~', root)));
        assert_eq!(
            cache_dir_from(os("~/scratch/cache"), os("~/home/u"), false),
            path("~/scratch/cache/weep")
        );
        assert_eq!(
            cache_dir_from(os("~/scratch/cache"), os("~/Users/u"), true),
            path("~/scratch/cache/weep")
        );
        assert_eq!(
            cache_dir_from(None, os("~/home/u"), false),
            path("~/home/u/.cache/weep")
        );
        assert_eq!(
            cache_dir_from(None, os("~/Users/u"), true),
            path("~/Users/u/Library/Caches/weep")
        );
        // The XDG specification: a relative value is ignored.
        assert_eq!(
            cache_dir_from(os("cache"), os("~/home/u"), false),
            path("~/home/u/.cache/weep")
        );
        assert_eq!(cache_dir_from(os(""), None, false), None);
    }

    #[test]
    fn the_tools_own_actions_wait_for_a_language_with_a_runner() {
        use crate::keymap::ACTION_IDS;
        use crate::pack::Present;
        let listed = |offered: bool| -> Vec<&str> {
            let hidden = hidden(offered);
            ACTION_IDS
                .iter()
                .copied()
                .filter(|id| !hidden.iter().any(|start| id.starts_with(start)))
                .filter(|id| id.starts_with(ACTIONS) || id.starts_with("run/test/"))
                .collect()
        };
        let mut all = listed(true);
        all.sort_unstable();
        assert_eq!(
            all,
            [
                "run/test/show-comparison-failure",
                "weep/tests/jump-to-tool",
                "weep/tests/rerun-failed"
            ]
        );
        // Without a runner only Fleet's own id stays.
        assert_eq!(listed(false), ["run/test/show-comparison-failure"]);
        // What "offered" is: a file, or a manifest, of a language whose
        // row names a test runner.
        let present = |paths: &[&str]| {
            let entries: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
            Present::of(&entries).offers(Tool::Tests)
        };
        assert!(present(&["src/lib.rs"]) && present(&["Cargo.toml"]));
        assert!(!present(&[]) && !present(&["data.sql", "notes.md"]));
        // A `package.json` alone makes JavaScript present, with its runners.
        assert!(present(&["data.sql", "package.json", "notes.md"]));
        // The web pack: a JavaScript or TypeScript file brings its runners.
        assert!(present(&["web/app.ts"]) && present(&["web/app.jsx"]));
    }

    #[test]
    fn the_settings_list_names_the_runners_own_values() {
        // `weep.tests.runner`'s dropdown (`settings_schema.rs`) lists what
        // the runners of the table say they take.
        use crate::settings_schema::{Kind, SECTIONS};
        let own: Vec<(String, &str)> = crate::pack::test_runner_variants()
            .into_iter()
            .map(|(value, words)| (format!("\"{value}\""), words))
            .collect();
        let listed: Vec<(String, &str)> = SECTIONS
            .iter()
            .flat_map(|s| s.groups)
            .flat_map(|g| g.items)
            .filter(|i| i.key == "weep.tests.runner")
            .flat_map(|i| match i.kind {
                Kind::Dropdown(options) => options.to_vec(),
                _ => Vec::new(),
            })
            .map(|(value, words)| (value.to_string(), words))
            .collect();
        assert!(!own.is_empty());
        assert_eq!(listed, own);
    }
}
