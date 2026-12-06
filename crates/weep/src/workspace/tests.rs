//! The tests lane's side of the workspace (M9, `docs/rust-tools.md`): a
//! test configuration or a test's run icon starts a run whose results the
//! Tests tool (`test_tool.rs`) shows as a tree, through `weep_run::testing`.
//! Which runner follows a configuration is the language table's to say
//! (M11, `pack.rs`): the row of the configuration's `"type"` names its
//! test runner, and that runner says whether the command runs tests, what
//! is started for it and how its lines are read. Rust's (`cargo` rows:
//! libtest and nextest) is the only one.
//!
//! - [`actions`], from `Workspace::render`: `weep/tests/jump-to-tool`,
//!   `weep/tests/rerun-failed` and Fleet's
//!   `run/test/show-comparison-failure`.
//! - `Workspace::init_tests`, from `Workspace::new`: what the tool asks
//!   (open a test's place, show a comparison, debug a test).
//! - `Workspace::run_as_tests`, from `launch_config` (`runs.rs`) before a
//!   configuration's command starts in a run tab: a configuration its
//!   language's runner takes as a test run (`pack::test_runner_for`; for
//!   Rust `cargo test`, `cargo bench` or `cargo nextest run`,
//!   `weep_run::testing::is_test`) goes to the Tests tool instead, which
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
//! ([`TestsState`], `Runner::setup`). libtest's: WEEP's test helper,
//! written into WEEP's cache folder ([`cache_dir`]: `$XDG_CACHE_HOME/weep`,
//! `~/Library/Caches/weep` on macOS), and the host's target triple
//! (`rustc -vV`). Where there is no shell for the script (Windows), WEEP's
//! own executable is the helper: `main` calls `testing::helper_main` first
//! thing. Without a helper the tests report as text.
//! `weep.tests.runner` is handed to the runner (`Runner::prepare`):
//! `nextest` turns a `cargo test` into `cargo nextest run` where nextest
//! can run it.

use super::*;
use crate::diff_view::{DiffSource, DiffView};
use crate::test_tool::{comparison_texts, TestTool, TestToolEvent};
use weep_run::testing::{Runner, Setup};
use weep_run::RunConfig;

/// The workspace's side of the Tests tool.
#[derive(Default)]
pub(super) struct TestsState {
    /// What the machine offers each runner's runs (libtest: the helper and
    /// the host's triple), by the runner's name, once asked for.
    setups: Vec<(&'static str, Setup)>,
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

/// The lane's actions on the workspace's root.
pub(super) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::tests_jump_to_tool))
        .on_action(cx.listener(Workspace::tests_rerun_failed))
        .on_action(cx.listener(Workspace::test_show_comparison_failure))
}

impl Workspace {
    pub(super) fn init_tests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tool = self.rust_tools.tests.clone();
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
    fn test_setup(&mut self, runner: &'static Runner, command: &weep_run::Command) -> Setup {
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
        self.rust_tools
            .tests
            .update(cx, |tool, cx| tool.start(name, origin, plan, chained, cx));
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
    /// tab: what the test had on the left, what it expected on the right.
    fn show_test_comparison(&mut self, cx: &mut Context<Self>) {
        let Some((name, comparison)) = self.rust_tools.tests.read(cx).comparison() else {
            self.notify_error(
                "Show Difference",
                "No failed test of the last run compares two values.".to_string(),
                cx,
            );
            return;
        };
        let (left, right) = comparison_texts(&comparison);
        let title = format!("{name}: left and right");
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
        self.rust_tools
            .tests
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
}
