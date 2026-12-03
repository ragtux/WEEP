//! The tests lane's side of the workspace (M9, `docs/rust-tools.md`): a
//! test configuration or a test's run icon starts a run whose results the
//! Tests tool (`test_tool.rs`) shows as a tree, through `weep_run::testing`.
//!
//! - [`actions`], from `Workspace::render`: `weep/tests/jump-to-tool`,
//!   `weep/tests/rerun-failed` and Fleet's
//!   `run/test/show-comparison-failure`.
//! - `Workspace::init_tests`, from `Workspace::new`: what the tool asks
//!   (open a test's place, show a comparison, debug a test).
//! - `Workspace::run_as_tests`, from `launch_config` (`runs.rs`) before a
//!   configuration's command starts in a run tab: a configuration that is
//!   `cargo test`, `cargo bench` or `cargo nextest run`
//!   (`weep_run::testing::is_test`) goes to the Tests tool instead, which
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
//! What a run needs from the machine is asked once a window
//! ([`TestsState`]): WEEP's test helper, written into WEEP's cache folder
//! ([`cache_dir`]: `$XDG_CACHE_HOME/weep`, `~/Library/Caches/weep` on
//! macOS), and the host's target triple (`rustc -vV`). Where there is no
//! shell for the script (Windows), WEEP's own executable is the helper:
//! `main` calls `testing::helper_main` first thing. Without a helper the
//! tests report as text.
//! `weep.tests.runner` = `nextest` turns a `cargo test` into
//! `cargo nextest run` where nextest can run it.

use super::*;
use crate::diff_view::{DiffSource, DiffView};
use crate::test_tool::{comparison_texts, TestTool, TestToolEvent};
use weep_run::testing::{self, Setup, TestPlan};
use weep_run::RunConfig;
use weep_settings::TestRunner;

/// The workspace's side of the Tests tool.
#[derive(Default)]
pub(super) struct TestsState {
    /// The helper and the host's triple, once asked for.
    setup: Option<Setup>,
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

/// The command the Tests tool runs for `command` under `runner`: itself,
/// or its nextest form where the setting asks for nextest and nextest can
/// run it.
pub(super) fn with_runner(command: &weep_run::Command, runner: TestRunner) -> weep_run::Command {
    match runner {
        TestRunner::Nextest => testing::to_nextest(command).unwrap_or_else(|| command.clone()),
        TestRunner::Cargo => command.clone(),
    }
}

/// `command` with the tests' output captured: without `--nocapture` among
/// the test binary's arguments. rust-analyzer ends every runnable of a
/// source file's run icon in it, and with it libtest hands a failed test's
/// panic to the console instead of the test: the output pane would say "No
/// output" and the assert would have no comparison. The Tests tool shows
/// each test's output itself (`--show-output`), so nothing is lost.
pub(super) fn captured(command: &weep_run::Command) -> weep_run::Command {
    let mut command = command.clone();
    if let Some(separator) = command.args.iter().position(|a| a == "--") {
        let mut tail = command.args.split_off(separator + 1);
        tail.retain(|a| a != "--nocapture" && a != "--no-capture");
        if tail.is_empty() {
            // Nothing left for the test binary: no bare `--`.
            command.args.pop();
        }
        command.args.extend(tail);
    }
    command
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

    /// The helper and the triple, asked for at the first test run.
    fn test_setup(&mut self, command: &weep_run::Command) -> Setup {
        if let Some(setup) = &self.tests.setup {
            return setup.clone();
        }
        let helper = if cfg!(unix) {
            cache_dir().and_then(|dir| testing::install_helper(&dir).ok())
        } else {
            // No shell script there: WEEP answers as the helper itself.
            std::env::current_exe().ok()
        };
        // The triple is only for the helper's runner.
        let triple = helper.as_ref().and_then(|_| testing::host_triple(command));
        let setup = Setup { helper, triple };
        self.tests.setup = Some(setup.clone());
        setup
    }

    /// Whether `config` is a test configuration, which the Tests tool runs
    /// rather than a run tab.
    pub(super) fn is_test_config(&self, config: &RunConfig, cx: &App) -> bool {
        self.config_command(config, cx)
            .is_ok_and(|origin| testing::is_test(&origin))
    }

    /// Whether the Tests tool runs `config` itself (a test configuration),
    /// rather than a run tab its command. Its `dependsOn` has run by now
    /// (`launch_config`): a Rerun in the tool runs them again.
    pub(super) fn run_as_tests(&mut self, config: &RunConfig, cx: &mut Context<Self>) -> bool {
        let Ok(origin) = self.config_command(config, cx) else {
            // `launch_config` says what is wrong with it.
            return false;
        };
        if !testing::is_test(&origin) {
            return false;
        }
        let command = with_runner(&captured(&origin), Self::settings(cx).weep_tests_runner());
        let setup = self.test_setup(&command);
        let Some(plan) = TestPlan::new(&command, &setup) else {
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
        let side = self
            .side_showing(Tool::Tests)
            .unwrap_or_else(|| workbench::tool_side(Tool::Tests));
        let panel = self.panel_mut(side);
        let ix = match panel.tools.iter().position(|t| t.tool == Tool::Tests) {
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
    fn a_run_icons_tests_are_captured() {
        let command = |args: &[&str]| weep_run::Command {
            program: "cargo".into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: PathBuf::from("/w"),
            env: Vec::new(),
            display: String::new(),
        };
        // rust-analyzer's runnable of a test module.
        let ra = command(&[
            "test",
            "--package",
            "good",
            "--lib",
            "--",
            "tests",
            "--nocapture",
        ]);
        assert_eq!(
            captured(&ra).args,
            ["test", "--package", "good", "--lib", "--", "tests"]
        );
        // Of a whole target: nothing is left after `--`.
        let all = command(&["test", "--package", "good", "--lib", "--", "--nocapture"]);
        assert_eq!(captured(&all).args, ["test", "--package", "good", "--lib"]);
        // Other arguments stay, and a line without the flag as it is.
        let exact = command(&[
            "test",
            "--",
            "tests::adds",
            "--exact",
            "--no-capture",
            "--skip",
            "slow",
        ]);
        assert_eq!(
            captured(&exact).args,
            ["test", "--", "tests::adds", "--exact", "--skip", "slow"]
        );
        let plain = command(&["test", "--nocapture-is-not-cargo's"]);
        assert_eq!(captured(&plain).args, plain.args);
    }

    #[test]
    fn the_cache_folder_follows_xdg_then_home() {
        let os = |s: &str| Some(OsString::from(s));
        assert_eq!(
            cache_dir_from(os("/scratch/cache"), os("/home/u"), false),
            Some(PathBuf::from("/scratch/cache/weep"))
        );
        assert_eq!(
            cache_dir_from(os("/scratch/cache"), os("/Users/u"), true),
            Some(PathBuf::from("/scratch/cache/weep"))
        );
        assert_eq!(
            cache_dir_from(None, os("/home/u"), false),
            Some(PathBuf::from("/home/u/.cache/weep"))
        );
        assert_eq!(
            cache_dir_from(None, os("/Users/u"), true),
            Some(PathBuf::from("/Users/u/Library/Caches/weep"))
        );
        // The XDG specification: a relative value is ignored.
        assert_eq!(
            cache_dir_from(os("cache"), os("/home/u"), false),
            Some(PathBuf::from("/home/u/.cache/weep"))
        );
        assert_eq!(cache_dir_from(os(""), None, false), None);
    }

    #[test]
    fn the_runner_setting_turns_a_cargo_test_into_nextests() {
        let command = |args: &[&str]| weep_run::Command {
            program: "cargo".into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: PathBuf::from("/w"),
            env: Vec::new(),
            display: String::new(),
        };
        let test = command(&["test", "-p", "x"]);
        assert_eq!(with_runner(&test, TestRunner::Cargo), test);
        assert_eq!(
            with_runner(&test, TestRunner::Nextest).args,
            ["nextest", "run", "-p", "x"]
        );
        // nextest runs no doctests: those stay cargo's.
        let doc = command(&["test", "--doc"]);
        assert_eq!(with_runner(&doc, TestRunner::Nextest), doc);
    }
}
