//! The Tests tool (M9, the tests lane; `docs/rust-tools.md`): a test run's
//! results as a tree, fed by `weep_run::testing`. M12: the tool is every
//! runner's. It holds a `Runner`, its `Plan`s and a `Reader` behind their
//! traits and a `TestTree` of suites, groups and tests, and names no
//! runner, language or build tool: what a row is called, how a name
//! splits, why a test failed and what a comparison's sides are called
//! come from the runner (`Dialect`). Fleet has no such tool:
//! its form is WEEP's own, built from pieces measured elsewhere (the tree's
//! rows and washes, the Breakpoints tool's title row, the Debug tool's
//! toolbar buttons and splitter, the run tool's output text), and every
//! arrangement of them here is an estimate (`docs/fleet-probe.md`, M9).
//!
//! - A title row: the counts by state (`9 failed` in the danger colour,
//!   `9 passed`, `1 ignored`), the tests done of those known, the time; at
//!   its right the buttons: Rerun, Rerun Failed, Stop, previous and next
//!   failed test, Show Difference, Debug.
//! - Under it a line that fills as tests end while the run goes on.
//! - The tree: the run's row (the configuration's name), then what the
//!   runner groups its suites by (libtest: the package; a lone one is
//!   left out), the suites (libtest: the test binaries), the groups a
//!   test's name gives (libtest: modules), the tests; each with its
//!   state's icon and its time at the row's right.
//! - Beside the tree (under it in a narrow panel) the selected row's text
//!   in the run tool's font: a test's captured output (not while it runs),
//!   the outputs under a module, the whole run's console for the run's row.
//!
//! The view owns the run's process (`weep_run::Run`), its reader and the
//! [`TestTree`], which lives as long as the same configuration is run
//! again, so the expanded rows and the selection, kept by node id, stay.
//! After a whole run of a runner that can list (`Plan::list`; libtest's
//! through WEEP's helper) a second, silent process names the tests, which
//! gives each its place in the source for the jump. A run whose results
//! could not be read starts over in the runner's other form
//! (`Plan::fallback`; libtest's text where the binaries refuse the JSON
//! flags).
//!
//! Keys, while the tool has the focus (read from the key events: the tool
//! binds nothing): arrows move and fold, Enter jumps to a test (where it
//! failed, else where it stands) or folds a group, Home and End.
//!
//! What a row shows, what the header says and where the keys go are plain
//! functions, tested below.

use crate::assets::icon;
use crate::empty_state::EmptyState;
use crate::git_tool::tui_list;
use crate::run_tool::wrap_hanging;
use crate::rust_tools::{ToolEvent, ToolShell};
use crate::settings::AppSettings;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use crate::tooltip::Tooltip;
use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use futures::StreamExt;
use gpui::{
    div, prelude::*, px, relative, AnyElement, App, Context, ElementId, EventEmitter, FocusHandle,
    Focusable, Hsla, Render, ScrollHandle, SharedString, Task, Window,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use weep_run::testing::{
    Comparison, Counts, Dialect, NodeId, NodeKind, Plan, Reader, Rerun, Runner, State, Stream,
    TestEvent, TestId, TestTree,
};
use weep_run::{Command, Event, Run, RunConfig};

/// The tree's share of the tool's width beside the output (estimate).
const TREE_SHARE: f32 = 0.4;
/// Narrower than this many pixels at zoom 1 (cells in the tui skin), the
/// output goes under the tree (estimate).
const STACK_BELOW: f32 = 560.;
const TUI_STACK_BELOW: usize = 64;

/// What the tool asks of the workspace besides [`ToolEvent`].
#[derive(Clone, Debug, PartialEq)]
pub enum TestToolEvent {
    /// Open the file at the 1-based line and column.
    Jump {
        path: PathBuf,
        line: u32,
        column: u32,
    },
    /// `run/test/show-comparison-failure` for the selected test.
    Compare,
    /// Debug this configuration (one test of the run). Boxed: a
    /// configuration is far larger than the other variants.
    Debug(Box<RunConfig>),
    /// Rerun a configuration with `dependsOn`: the workspace runs its
    /// dependencies again first (a run tab), then the tests.
    RerunChain(Box<RunConfig>),
}

// ---- the plain part ----------------------------------------------------------

/// One row of the tree as shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: NodeId,
    pub depth: usize,
    /// `None` for a test; else whether its children are shown.
    pub expanded: Option<bool>,
    pub name: String,
    pub state: State,
    pub time: Option<Duration>,
}

/// The rows to show: the run's own row named `title`, and under it the
/// tree without the rows inside a collapsed one. A single row above the
/// suites (libtest: the one package) is left out: its suites stand right
/// under the run.
pub fn tree_rows(tree: &TestTree, title: &str, collapsed: &HashSet<NodeId>) -> Vec<Row> {
    fn walk(
        tree: &TestTree,
        id: NodeId,
        depth: usize,
        collapsed: &HashSet<NodeId>,
        out: &mut Vec<Row>,
    ) {
        let node = tree.node(id);
        let test = node.kind == NodeKind::Test;
        let open = !collapsed.contains(&id);
        out.push(Row {
            id,
            depth,
            expanded: (!test).then_some(open),
            name: node.name.clone(),
            state: node.state,
            time: tree.duration(id),
        });
        if !test && open {
            for child in tree.children(id) {
                walk(tree, *child, depth + 1, collapsed, out);
            }
        }
    }
    let root = tree.root();
    let open = !collapsed.contains(&root);
    let empty = tree.counts().total() == 0;
    let mut out = vec![Row {
        id: root,
        depth: 0,
        expanded: Some(open),
        name: title.to_string(),
        // An empty tree's counts say "passed" of nothing.
        state: if empty {
            State::Queued
        } else {
            tree.node(root).state
        },
        time: tree.duration(root),
    }];
    if !open {
        return out;
    }
    let top = tree.children(root);
    let lone = top.len() == 1 && tree.node(top[0]).kind == NodeKind::Above;
    let top = if lone { tree.children(top[0]) } else { top };
    for child in top {
        walk(tree, *child, 1, collapsed, &mut out);
    }
    out
}

/// A time as a row shows it: `0 ms`, `12 ms`, `1.25 s`, `2 m 05 s`.
pub fn format_duration(time: Duration) -> String {
    let ms = time.as_millis();
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.2} s", time.as_secs_f64())
    } else {
        let secs = time.as_secs();
        format!("{} m {:02} s", secs / 60, secs % 60)
    }
}

/// How a part of the header reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Bad,
    Good,
    Dim,
}

/// The header's counts, the states that have tests only: `9 failed`,
/// `9 passed`, `1 ignored`, `2 stopped`.
pub fn summary(counts: &Counts) -> Vec<(String, Tone)> {
    [
        (counts.failed, "failed", Tone::Bad),
        (counts.passed, "passed", Tone::Good),
        (counts.ignored, "ignored", Tone::Dim),
        (counts.stopped, "stopped", Tone::Dim),
    ]
    .into_iter()
    .filter(|(n, _, _)| *n > 0)
    .map(|(n, word, tone)| (format!("{n} {word}"), tone))
    .collect()
}

/// The tests that reached an end, of those the run has: what the tree
/// knows, or what the suites announced when that is more.
pub fn progress(counts: &Counts, announced: usize) -> (usize, usize) {
    let done = counts.done();
    (done, counts.total().max(announced).max(done))
}

/// The header's last words: `12 of 19 tests`, `19 tests`, with the time.
pub fn totals(counts: &Counts, announced: usize, running: bool, time: Option<Duration>) -> String {
    let (done, total) = progress(counts, announced);
    let tests = |n: usize| if n == 1 { "test" } else { "tests" };
    let mut text = if running {
        format!("{done} of {total} {}", tests(total))
    } else {
        format!("{total} {}", tests(total))
    };
    if let Some(time) = time {
        text.push_str(", ");
        // A running clock in tenths, not in milliseconds.
        if running {
            text.push_str(&format!("{:.1} s", time.as_secs_f64()));
        } else {
            text.push_str(&format_duration(time));
        }
    }
    text
}

/// The row `delta` rows from the selected one, kept inside the list; the
/// first row when nothing is selected.
pub fn moved(rows: &[Row], selected: Option<NodeId>, delta: isize) -> Option<NodeId> {
    if rows.is_empty() {
        return None;
    }
    let at = rows.iter().position(|r| Some(r.id) == selected);
    let to = match at {
        Some(at) => (at as isize + delta).clamp(0, rows.len() as isize - 1),
        None => 0,
    };
    rows.get(to.max(0) as usize).map(|r| r.id)
}

/// The next failed test after the selected row (before it, going back),
/// around the end; `tests` are the tree's tests in row order.
pub fn next_failed(
    tests: &[(NodeId, State)],
    selected: Option<NodeId>,
    forward: bool,
) -> Option<NodeId> {
    let n = tests.len();
    let at = tests.iter().position(|(id, _)| Some(*id) == selected);
    let order: Vec<usize> = match (at, forward) {
        (Some(at), true) => (1..=n).map(|d| (at + d) % n).collect(),
        (Some(at), false) => (1..=n).map(|d| (at + n - d) % n).collect(),
        (None, true) => (0..n).collect(),
        (None, false) => (0..n).rev().collect(),
    };
    order
        .into_iter()
        .map(|ix| tests[ix])
        .find(|(_, state)| *state == State::Failed)
        .map(|(id, _)| id)
}

/// How a line of the output pane reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutKind {
    Plain,
    /// The tool's own words, a test's name over its output.
    Dim,
    /// stderr of the run's console.
    Error,
}

/// What the output pane shows for a node: a test's state in words where
/// it has no result, its output, the runner's note; for a group the outputs
/// of the tests under it, each under its name.
pub fn node_output(tree: &TestTree, id: NodeId) -> Vec<(String, OutKind)> {
    let node = tree.node(id);
    let Some(test) = &node.test else {
        let mut out = Vec::new();
        let mut stack: Vec<NodeId> = tree.children(id).iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let node = tree.node(id);
            match &node.test {
                Some(test) if node.state != State::Running && !test.output.is_empty() => {
                    out.push((test.full_name.clone(), OutKind::Dim));
                    out.extend(test.output.lines().map(|l| (l.to_string(), OutKind::Plain)));
                    out.push((String::new(), OutKind::Plain));
                }
                Some(_) => {}
                None => stack.extend(tree.children(id).iter().rev()),
            }
        }
        if out.is_empty() {
            out.push(("No output".to_string(), OutKind::Dim));
        }
        return out;
    };
    let words = match node.state {
        // The output there is the last run's until the result comes.
        State::Running => return vec![("Running".to_string(), OutKind::Dim)],
        State::Queued => Some("Not run yet".to_string()),
        State::Stopped => Some("The run ended before the test did".to_string()),
        State::Ignored => Some(match &test.message {
            Some(why) => format!("Ignored: {why}"),
            None => "Ignored".to_string(),
        }),
        State::Passed | State::Failed => None,
    };
    let mut out: Vec<(String, OutKind)> = words.into_iter().map(|w| (w, OutKind::Dim)).collect();
    if let Some(bench) = &test.bench {
        out.push((
            format!(
                "{:.2} {} (+/- {:.2})",
                bench.median,
                tree.dialect().bench_unit,
                bench.deviation
            ),
            OutKind::Plain,
        ));
    }
    out.extend(test.output.lines().map(|l| (l.to_string(), OutKind::Plain)));
    if node.state != State::Ignored {
        out.extend(test.message.iter().map(|m| (m.clone(), OutKind::Dim)));
    }
    if out.is_empty() {
        out.push(("No output".to_string(), OutKind::Dim));
    }
    out
}

/// The configuration that debugs one test of the run whose own command
/// is `origin`, as the run's runner makes it (libtest's: `cargo test`
/// narrowed to the test's package, target and exact name, which the
/// debugger builds and launches). `None` where the runner has nothing to
/// launch for it (a doctest, a run that is not cargo's own tests).
pub fn debug_config(runner: &Runner, origin: &Command, test: &TestId) -> Option<RunConfig> {
    (runner.debug_one)(origin, test)
}

/// The diff tab's title for a failed comparison of test `name`, its two
/// sides called as the runner calls them: `tests::fails: left and right`.
pub fn comparison_title(name: &str, dialect: &Dialect) -> String {
    format!("{name}: {} and {}", dialect.sides.0, dialect.sides.1)
}

// ---- the view ----------------------------------------------------------------

/// A process of the tool with the reader of its lines.
struct Proc {
    run: Run,
    reader: Box<dyn Reader>,
    _pump: Task<()>,
}

/// The run the tool shows.
struct Session {
    /// The configuration's name: the run's row.
    name: String,
    /// The runner that follows it.
    runner: &'static Runner,
    /// The configuration's own command, before `weep.tests.runner`.
    origin: Command,
    /// The whole configuration's run.
    base: Box<dyn Plan>,
    /// `base` in the runner's other form, once a run fell back to it.
    other: Option<Box<dyn Plan>>,
    /// What runs now: `base`, its failed tests, or its fallback.
    plan: Box<dyn Plan>,
    /// `plan` runs some of the tests only (the failed ones).
    partial: bool,
    /// The run.json row when it has `dependsOn`: a Rerun starts its
    /// dependencies again first.
    chained: Option<RunConfig>,
}

pub struct TestTool {
    shell: ToolShell,
    tree: TestTree,
    session: Option<Session>,
    run: Option<Proc>,
    /// The silent listing after a run.
    lister: Option<Proc>,
    /// The run's console: the lines that are no events, stderr's marked.
    console: Vec<(SharedString, bool)>,
    /// The process ended with this code (`None` inside: a signal).
    exit: Option<Option<i32>>,
    error: Option<String>,
    /// Stop was pressed.
    stopping: bool,
    /// The run fell back to the runner's other form already.
    fell_back: bool,
    started: Option<Instant>,
    elapsed: Option<Duration>,
    /// Tests the suites said they run.
    announced: usize,
    selected: Option<NodeId>,
    collapsed: HashSet<NodeId>,
    /// Bring the selected row into view at the next frame.
    reveal: bool,
    tree_scroll: ScrollHandle,
    out_scroll: ScrollHandle,
    tui_tree_scroll: RowScroll,
    tui_out_scroll: RowScroll,
    /// The tool's and the output pane's widths as last laid out.
    width: Rc<std::cell::Cell<f32>>,
    out_width: Rc<std::cell::Cell<f32>>,
    _clock: Option<Task<()>>,
}

impl EventEmitter<ToolEvent> for TestTool {}
impl EventEmitter<TestToolEvent> for TestTool {}

impl Focusable for TestTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

impl Drop for TestTool {
    fn drop(&mut self) {
        self.kill();
    }
}

/// The tool with nothing to show.
fn nothing() -> EmptyState {
    EmptyState {
        icon: "weep/tests",
        glyph: "✓",
        title: "Tests",
        description: "Run a test configuration or a test's run icon to see the results here",
        button: None,
    }
}

impl TestTool {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        // The tests do not outlive WEEP.
        cx.on_app_quit(|this: &mut Self, _| {
            this.kill();
            async {}
        })
        .detach();
        TestTool {
            shell: ToolShell::new(cx),
            tree: TestTree::new(Dialect::PLAIN),
            session: None,
            run: None,
            lister: None,
            console: Vec::new(),
            exit: None,
            error: None,
            stopping: false,
            fell_back: false,
            started: None,
            elapsed: None,
            announced: 0,
            selected: None,
            collapsed: HashSet::new(),
            reveal: false,
            tree_scroll: ScrollHandle::new(),
            out_scroll: ScrollHandle::new(),
            tui_tree_scroll: RowScroll::default(),
            tui_out_scroll: RowScroll::default(),
            width: Default::default(),
            out_width: Default::default(),
            _clock: None,
        }
    }

    /// The focus, the tui grid and the tui scroll bars (the tools' shell,
    /// `rust_tools.rs`).
    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    fn kill(&self) {
        for process in self.run.iter().chain(self.lister.iter()) {
            process.run.kill();
        }
    }

    pub fn running(&self) -> bool {
        self.run.as_ref().is_some_and(|p| !p.run.exited())
    }

    /// Ends the run's processes without a word, as the app quits or the
    /// tool's window closes (`workspace/closing.rs`; a run tab's
    /// `stop_process`).
    pub fn stop_process(&self) {
        self.kill();
    }

    /// Runs configuration `name` with `runner`: `origin` is its own
    /// command and `plan` what starts for it; `chained` the row when its
    /// dependencies ran first (Rerun runs them again). The same name with
    /// the same runner again keeps the tree, and with it the rows' ids;
    /// another configuration starts a new one.
    pub fn start(
        &mut self,
        name: String,
        runner: &'static Runner,
        origin: Command,
        plan: Box<dyn Plan>,
        chained: Option<RunConfig>,
        cx: &mut Context<Self>,
    ) {
        let same = self
            .session
            .as_ref()
            .is_some_and(|s| s.name == name && s.runner.id == runner.id);
        if !same {
            self.tree = TestTree::new(plan.dialect());
            self.selected = None;
            self.collapsed.clear();
        }
        self.session = Some(Session {
            name,
            runner,
            origin,
            base: plan.boxed(),
            other: None,
            plan,
            partial: false,
            chained,
        });
        self.fell_back = false;
        self.begin(Rerun::All, cx);
    }

    /// The whole configuration again; one with `dependsOn` through the
    /// workspace, its dependencies first.
    pub fn rerun(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        if let Some(config) = session.chained.clone() {
            cx.emit(TestToolEvent::RerunChain(Box::new(config)));
            return;
        }
        session.plan = session.base.boxed();
        session.other = None;
        session.partial = false;
        self.fell_back = false;
        self.begin(Rerun::All, cx);
    }

    /// `weep/tests/rerun-failed`: the last run's failed tests only.
    pub fn rerun_failed(&mut self, cx: &mut Context<Self>) {
        let failed = self.tree.failed();
        let Some(session) = &mut self.session else {
            return;
        };
        // From the form that last ran, which may be the fallback.
        let from = session.other.as_ref().unwrap_or(&session.base);
        let Some(plan) = from.rerun_failed(&failed) else {
            return;
        };
        session.plan = plan;
        session.partial = true;
        self.begin(Rerun::Failed, cx);
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if self.running() {
            self.stopping = true;
            self.kill();
            cx.notify();
        }
    }

    /// Whether there is anything to rerun, and failed tests among it.
    pub fn can_rerun(&self) -> bool {
        self.session.is_some()
    }

    pub fn can_rerun_failed(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.base.reruns_failed())
            && !self.running()
            && self.tree.counts().failed > 0
    }

    /// The failed comparison to show for `run/test/show-comparison-failure`:
    /// the selected test's, else the first failed test's that has one;
    /// with the test's name.
    pub fn comparison(&self) -> Option<(String, Comparison)> {
        let of = |id: NodeId| {
            let comparison = self.tree.failure(id)?.comparison?;
            let name = self.tree.node(id).test.as_ref()?.full_name.clone();
            Some((name, comparison))
        };
        self.selected
            .and_then(of)
            .or_else(|| self.tree.tests().into_iter().find_map(of))
    }

    /// The toolbar's buttons for the shown run.
    fn buttons(&self) -> Vec<Button> {
        Button::shown(self.session.as_ref().is_none_or(|s| s.runner.reruns_failed))
    }

    /// How the shown run's tests read: what a comparison's sides are
    /// called and how they show.
    pub fn dialect(&self) -> Dialect {
        self.tree.dialect()
    }

    /// The selected test as a configuration to debug.
    fn debug_selected(&self) -> Option<RunConfig> {
        let test = self.tree.test_id(self.selected?)?;
        let session = self.session.as_ref()?;
        debug_config(session.runner, &session.origin, &test)
    }

    fn begin(&mut self, rerun: Rerun, cx: &mut Context<Self>) {
        self.kill();
        self.run = None;
        self.lister = None;
        self.console.clear();
        self.exit = None;
        self.error = None;
        self.stopping = false;
        self.announced = 0;
        self.elapsed = None;
        self.started = Some(Instant::now());
        self.tui_out_scroll.reset();
        let Some(plan) = self.session.as_ref().map(|s| s.plan.boxed()) else {
            return;
        };
        self.tree.begin_run(rerun);
        self.console
            .push((plan.source().display.clone().into(), false));
        match self.spawn(plan.as_ref(), false, cx) {
            Ok(process) => {
                self.run = Some(process);
                self._clock = Some(cx.spawn(async move |this, cx| loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let running = this.update(cx, |view, cx| {
                        cx.notify();
                        view.running()
                    });
                    if !matches!(running, Ok(true)) {
                        break;
                    }
                }));
            }
            Err(error) => {
                self.error = Some(error);
                self.exit = Some(None);
                self.elapsed = Some(Duration::ZERO);
                self.tree.finish_run(false);
            }
        }
        if self.selected.is_none() {
            self.selected = Some(self.tree.root());
        }
        cx.notify();
    }

    fn spawn(
        &self,
        plan: &dyn Plan,
        listing: bool,
        cx: &mut Context<Self>,
    ) -> Result<Proc, String> {
        let (tx, rx) = unbounded::<()>();
        let run = Run::spawn(plan.command(), move || {
            let _ = tx.unbounded_send(());
        })?;
        Ok(Proc {
            run,
            reader: plan.reader(),
            _pump: Self::pump(rx, listing, cx),
        })
    }

    /// Drains a process's events whenever its threads wake the view.
    fn pump(mut rx: UnboundedReceiver<()>, listing: bool, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                let go_on = this.update(cx, |view, cx| view.drain(listing, cx));
                if !matches!(go_on, Ok(true)) {
                    break;
                }
            }
        })
    }

    fn drain(&mut self, listing: bool, cx: &mut Context<Self>) -> bool {
        let slot = if listing {
            &mut self.lister
        } else {
            &mut self.run
        };
        let Some(process) = slot else {
            return false;
        };
        let lines = process.run.poll();
        if lines.is_empty() {
            return true;
        }
        let mut events = Vec::new();
        let mut exit = None;
        for line in lines {
            match line {
                Event::Line(line) => events.extend(process.reader.feed(Stream::Stdout, &line)),
                Event::Stderr(line) => events.extend(process.reader.feed(Stream::Stderr, &line)),
                Event::Exited(code) => {
                    events.extend(process.reader.finish());
                    exit = Some(code);
                }
            }
        }
        for event in events {
            match event {
                // A listing's own lines are nobody's to read.
                TestEvent::Text { .. } if listing => {}
                TestEvent::Text { stream, line } => {
                    self.console.push((line.into(), stream == Stream::Stderr))
                }
                event => {
                    if let TestEvent::SuiteStarted { test_count, .. } = &event {
                        self.announced += test_count;
                    }
                    self.tree.apply(&event);
                }
            }
        }
        if let Some(code) = exit {
            if listing {
                self.lister = None;
            } else {
                self.ended(code, cx);
            }
        }
        cx.notify();
        exit.is_none()
    }

    /// The run's process ended.
    fn ended(&mut self, code: Option<i32>, cx: &mut Context<Self>) {
        self.tree.finish_run(!self.stopping);
        self.exit = Some(code);
        self.elapsed = self.started.map(|s| s.elapsed());
        let Some((plan, base, partial)) = self
            .session
            .as_ref()
            .map(|s| (s.plan.boxed(), s.base.boxed(), s.partial))
        else {
            return;
        };
        // The results could not be read (libtest's binaries would not
        // speak JSON): the same run in the runner's other form.
        let fallback = (!self.fell_back && !self.stopping)
            .then(|| plan.fallback(&self.tree))
            .flatten();
        if let Some((other, note)) = fallback {
            self.fell_back = true;
            // The whole configuration in that form, for its failed tests.
            let whole = base.fallback(&self.tree).map(|(plan, _)| plan);
            if let Some(session) = &mut self.session {
                session.plan = other;
                session.other = whole;
            }
            let mut console = std::mem::take(&mut self.console);
            self.begin(Rerun::All, cx);
            console.push((note.into(), false));
            console.push((SharedString::default(), false));
            console.append(&mut self.console);
            self.console = console;
            return;
        }
        // Where each test stands, for the jump.
        let whole = !partial && !self.fell_back;
        if whole && !self.stopping && self.tree.build_ok() == Some(true) {
            if let Some(list) = base.list() {
                self.lister = self.spawn(list.as_ref(), true, cx).ok();
            }
        }
        // A finished run with failures shows the first of them.
        let root = self.tree.root();
        let gone = self
            .selected
            .is_some_and(|id| id != root && self.tree.find(&self.tree.key(id)).is_none());
        if self.selected.is_none() || self.selected == Some(root) || gone {
            self.selected = next_failed(&self.test_states(), None, true).or(Some(root));
            self.reveal = true;
        }
    }

    fn test_states(&self) -> Vec<(NodeId, State)> {
        self.tree
            .tests()
            .into_iter()
            .map(|id| (id, self.tree.node(id).state))
            .collect()
    }

    fn title(&self) -> String {
        self.session
            .as_ref()
            .map(|s| s.name.clone())
            .unwrap_or_default()
    }

    fn rows(&self) -> Vec<Row> {
        tree_rows(&self.tree, &self.title(), &self.collapsed)
    }

    fn time(&self) -> Option<Duration> {
        if self.running() {
            self.started.map(|s| s.elapsed())
        } else {
            self.elapsed
        }
    }

    fn select(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if self.selected != Some(id) {
            self.selected = Some(id);
            self.out_scroll = ScrollHandle::new();
            self.tui_out_scroll.reset();
        }
        self.reveal = true;
        cx.notify();
    }

    fn toggle(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if !self.collapsed.remove(&id) {
            self.collapsed.insert(id);
        }
        cx.notify();
    }

    /// Enter and the double click: a test's place, a group's fold.
    fn open(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if self.tree.node(id).kind != NodeKind::Test {
            self.toggle(id, cx);
            return;
        }
        if let Some((path, line, column)) = self.tree.jump(id) {
            cx.emit(TestToolEvent::Jump { path, line, column });
        }
    }

    fn click(&mut self, id: NodeId, count: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.focus_handle().focus(window, cx);
        self.select(id, cx);
        if count == 2 {
            self.open(id, cx);
        }
    }

    /// Selects a test wherever it is, its rows unfolded above it.
    fn show(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let mut at = self.tree.node(id).parent;
        while let Some(up) = at {
            self.collapsed.remove(&up);
            at = self.tree.node(up).parent;
        }
        self.select(id, cx);
    }

    fn go_failed(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(id) = next_failed(&self.test_states(), self.selected, forward) {
            self.show(id, cx);
        }
    }

    /// Left on an open group folds it; on a test or a folded group it
    /// goes up to the parent's row.
    fn left(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows();
        let Some(selected) = self.selected.or(rows.first().map(|r| r.id)) else {
            return;
        };
        let row = rows.iter().find(|r| r.id == selected);
        match row.and_then(|r| r.expanded) {
            Some(true) => self.toggle(selected, cx),
            _ => {
                let parent = (0..rows.len())
                    .rev()
                    .skip_while(|ix| rows[*ix].id != selected)
                    .find(|ix| row.is_some_and(|r| rows[*ix].depth < r.depth));
                if let Some(ix) = parent {
                    self.select(rows[ix].id, cx);
                }
            }
        }
    }

    /// Right unfolds a folded group, steps into an open one.
    fn right(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows();
        let Some(selected) = self.selected.or(rows.first().map(|r| r.id)) else {
            return;
        };
        let row = rows.iter().find(|r| r.id == selected);
        match row.and_then(|r| r.expanded) {
            Some(false) => self.toggle(selected, cx),
            Some(true) => {
                if let Some(next) = moved(&rows, Some(selected), 1) {
                    self.select(next, cx);
                }
            }
            None => {}
        }
    }

    /// The output pane's lines for the selected row.
    fn output(&self) -> Vec<(SharedString, OutKind)> {
        let root = self.tree.root();
        match self.selected {
            Some(id) if id != root => node_output(&self.tree, id)
                .into_iter()
                .map(|(text, kind)| (text.into(), kind))
                .collect(),
            _ => {
                let mut lines: Vec<(SharedString, OutKind)> = Vec::new();
                for (ix, (text, err)) in self.console.iter().enumerate() {
                    let kind = match (ix, err) {
                        // The command line, as the run tool shows its own.
                        (0, _) => OutKind::Dim,
                        (_, true) => OutKind::Error,
                        (_, false) => OutKind::Plain,
                    };
                    lines.push((text.clone(), kind));
                }
                if let Some(error) = &self.error {
                    lines.push((format!("Could not start: {error}").into(), OutKind::Error));
                }
                lines
            }
        }
    }

    /// How the run stands, in a word, for the tui rule.
    fn state_word(&self, theme: &Theme) -> (String, Hsla) {
        if self.running() {
            return ("running".into(), theme.text_secondary);
        }
        if self.error.is_some() {
            return ("could not start".into(), theme.text_dangerous);
        }
        match (self.stopping, self.exit) {
            (true, Some(_)) => ("stopped".into(), theme.text_dangerous),
            (_, Some(Some(0))) => ("passed".into(), theme.text_positive),
            (_, Some(Some(_))) if self.tree.counts().failed > 0 => {
                ("failed".into(), theme.text_dangerous)
            }
            (_, Some(Some(code))) => (format!("exit {code}"), theme.text_dangerous),
            (_, Some(None)) => ("killed".into(), theme.text_dangerous),
            (_, None) => (String::new(), theme.text_secondary),
        }
    }
}

/// How the tui skin's buttons show on row 1: with their labels
/// (`[ ▶ Rerun ]`), as their glyphs in brackets (`[ ▶ ]`), or as bare
/// glyphs (`▶`), whichever is the widest that fits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TuiButtons {
    Labels,
    Glyphs,
    Bare,
}

/// The cells `buttons` take in `form`, a blank cell before each.
fn tui_buttons_cols(buttons: &[Button], form: TuiButtons) -> usize {
    buttons
        .iter()
        .map(|b| 1 + Cell::text_cols(&b.tui_text(form)))
        .sum()
}

/// The form of row 1's buttons in a row `cols` cells wide that starts with
/// a blank cell and `totals_cols` cells of totals: the labels while the
/// totals keep their room, else the bracketed glyphs while they fit (the
/// totals cut), else the bare glyphs.
fn tui_buttons_form(cols: usize, totals_cols: usize, buttons: &[Button]) -> TuiButtons {
    if 1 + totals_cols + tui_buttons_cols(buttons, TuiButtons::Labels) <= cols {
        TuiButtons::Labels
    } else if tui_buttons_cols(buttons, TuiButtons::Glyphs) < cols {
        TuiButtons::Glyphs
    } else {
        TuiButtons::Bare
    }
}

/// The toolbar's buttons, left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Rerun,
    RerunFailed,
    Stop,
    Previous,
    Next,
    Compare,
    Debug,
}

impl Button {
    const ALL: [Button; 7] = [
        Button::Rerun,
        Button::RerunFailed,
        Button::Stop,
        Button::Previous,
        Button::Next,
        Button::Compare,
        Button::Debug,
    ];

    /// The buttons a run's toolbar has: all of them, but Rerun Failed
    /// only where the run's runner can run chosen tests alone
    /// (`Runner::reruns_failed`; the IDEs' trees have it for the runners
    /// that filter and not for the others).
    fn shown(reruns_failed: bool) -> Vec<Button> {
        Button::ALL
            .into_iter()
            .filter(|b| reruns_failed || *b != Button::RerunFailed)
            .collect()
    }

    fn id(self) -> &'static str {
        match self {
            Button::Rerun => "tests-rerun",
            Button::RerunFailed => "tests-rerun-failed",
            Button::Stop => "tests-stop",
            Button::Previous => "tests-previous",
            Button::Next => "tests-next",
            Button::Compare => "tests-compare",
            Button::Debug => "tests-debug",
        }
    }

    fn tooltip(self) -> &'static str {
        match self {
            Button::Rerun => "Rerun",
            Button::RerunFailed => "Rerun Failed Tests",
            Button::Stop => "Stop",
            Button::Previous => "Previous Failed Test",
            Button::Next => "Next Failed Test",
            Button::Compare => "Show Difference",
            Button::Debug => "Debug Test",
        }
    }

    /// The icon and its colour when the button is on.
    fn icon(self, theme: &Theme) -> (&'static str, Hsla) {
        match self {
            Button::Rerun => ("expui/run/rerun", theme.icon_primary),
            Button::RerunFailed => ("expui/run/rerun", theme.icon_red),
            Button::Stop => ("expui/run/stop", theme.icon_red),
            Button::Previous => ("weep/arrow-up", theme.icon_primary),
            Button::Next => ("weep/arrow-down", theme.icon_primary),
            Button::Compare => ("weep/diff", theme.icon_primary),
            Button::Debug => ("expui/run/debug", theme.icon_primary),
        }
    }

    /// The tui skin's glyph, the label's first char.
    fn glyph(self) -> &'static str {
        match self {
            Button::Rerun | Button::RerunFailed => "▶",
            Button::Stop => "■",
            Button::Previous => "↑",
            Button::Next => "↓",
            Button::Compare => "±",
            Button::Debug => "●",
        }
    }

    /// What the tui skin's button shows in `form`.
    fn tui_text(self, form: TuiButtons) -> String {
        match form {
            TuiButtons::Labels => format!("[ {} ]", self.label()),
            TuiButtons::Glyphs => format!("[ {} ]", self.glyph()),
            TuiButtons::Bare => self.glyph().to_string(),
        }
    }

    /// The tui skin's label.
    fn label(self) -> &'static str {
        match self {
            Button::Rerun => "▶ Rerun",
            Button::RerunFailed => "▶ Failed",
            Button::Stop => "■ Stop",
            Button::Previous => "↑",
            Button::Next => "↓",
            Button::Compare => "± Diff",
            Button::Debug => "● Debug",
        }
    }
}

impl TestTool {
    fn enabled(&self, button: Button) -> bool {
        let failed = self.tree.counts().failed > 0;
        match button {
            Button::Rerun => self.can_rerun(),
            Button::RerunFailed => self.can_rerun_failed(),
            Button::Stop => self.running(),
            Button::Previous | Button::Next => failed,
            Button::Compare => self
                .selected
                .and_then(|id| self.tree.failure(id))
                .is_some_and(|f| f.comparison.is_some()),
            Button::Debug => self.debug_selected().is_some(),
        }
    }

    fn press(&mut self, button: Button, cx: &mut Context<Self>) {
        if !self.enabled(button) {
            return;
        }
        match button {
            Button::Rerun => self.rerun(cx),
            Button::RerunFailed => self.rerun_failed(cx),
            Button::Stop => self.stop(cx),
            Button::Previous => self.go_failed(false, cx),
            Button::Next => self.go_failed(true, cx),
            Button::Compare => cx.emit(TestToolEvent::Compare),
            Button::Debug => {
                if let Some(config) = self.debug_selected() {
                    cx.emit(TestToolEvent::Debug(Box::new(config)));
                }
            }
        }
    }
}

/// A state's icon and colour (the Fleet skin): a check, a cross, a ring
/// for what has not run. Estimates all.
fn state_icon(state: State, theme: &Theme) -> (&'static str, Hsla) {
    match state {
        // gpui paints an icon as a one-colour mask, so expui's filled
        // status discs would lose their marks: the marks alone.
        State::Passed => ("weep/check", theme.icon_green),
        State::Failed => ("expui/general/close", theme.icon_red),
        State::Running => ("expui/general/refresh", theme.icon_blue),
        State::Ignored => ("expui/general/hide", theme.icon_secondary),
        State::Queued => ("weep/circle", theme.icon_secondary),
        State::Stopped => ("expui/run/stop", theme.icon_secondary),
    }
}

/// A state's glyph and colour (the tui skin).
fn state_glyph(state: State, theme: &Theme) -> (&'static str, Hsla) {
    match state {
        State::Passed => ("✓", theme.text_positive),
        State::Failed => ("×", theme.text_dangerous),
        State::Running => ("●", theme.link),
        State::Ignored => ("○", theme.text_secondary),
        State::Queued => ("·", theme.text_secondary),
        State::Stopped => ("■", theme.text_secondary),
    }
}

fn tone_color(tone: Tone, theme: &Theme) -> Hsla {
    match tone {
        Tone::Bad => theme.text_dangerous,
        Tone::Good => theme.text_positive,
        Tone::Dim => theme.text_secondary,
    }
}

fn out_color(kind: OutKind, theme: &Theme) -> Hsla {
    match kind {
        OutKind::Plain => theme.text_primary,
        OutKind::Dim => theme.text_secondary,
        // The run tool's stderr.
        OutKind::Error => theme.terminal_fg[1],
    }
}

/// Measures its parent's width into `width` while painting.
fn measure_width(width: &Rc<std::cell::Cell<f32>>) -> impl IntoElement {
    let width = width.clone();
    gpui::canvas(
        move |bounds, window, _| {
            let w = f32::from(bounds.size.width);
            if (width.get() - w).abs() > 0.01 {
                width.set(w);
                skin::redraw(window);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

impl crate::list::ListKeys for TestTool {
    fn list_len(&mut self, _: &mut Context<Self>) -> usize {
        self.rows().len()
    }
    fn list_cursor(&mut self, _: &mut Context<Self>) -> Option<usize> {
        let selected = self.selected?;
        self.rows().iter().position(|r| r.id == selected)
    }
    fn list_set_cursor(&mut self, ix: usize, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.rows().get(ix).map(|r| r.id) {
            self.select(id, cx);
        }
    }
    fn list_left(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.left(cx);
    }
    fn list_right(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.right(cx);
    }
    fn list_confirm(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let first = self.rows().first().map(|r| r.id);
        if let Some(selected) = self.selected.or(first) {
            self.open(selected, cx);
        }
    }
}

impl Render for TestTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = crate::list::keys(self.shell.list_root("TestTool", cx), cx);
        if self.session.is_none() {
            let empty = self.shell.empty(nothing(), cx);
            return root.child(empty);
        }
        let rows = self.rows();
        if self.selected.is_none() {
            self.selected = rows.first().map(|r| r.id);
        }
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(rows, window, cx)
        } else {
            self.render_fleet(rows, window, cx)
        };
        root.child(body)
    }
}

impl TestTool {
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
        let running = self.running();
        let counts = self.tree.counts();

        // The title row: the Breakpoints tool's, with the Debug tool's
        // toolbar buttons at its right.
        let mut words: Vec<AnyElement> = Vec::new();
        for (text, tone) in summary(&counts) {
            // The counts give way, ending in `…`, only once the totals
            // after them are gone (theirs is the far larger shrink factor).
            words.push(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .mr(px(m.debug_toolbar_gap))
                    .text_color(tone_color(tone, &theme))
                    .child(crate::label::fitted(text))
                    .into_any_element(),
            );
        }
        // The totals give way first, cut with `…` (`label::fitted`), so
        // they never reach the buttons in a narrow panel.
        let mut last = div()
            .min_w_0()
            .overflow_hidden()
            .text_color(theme.text_secondary);
        // Flexbox shrinks by factor times width: the totals go first, the
        // counts (factor 1) keep their words until the totals are gone.
        last.style().flex_shrink = Some(1000.);
        words.push(
            last.child(crate::label::fitted(totals(
                &counts,
                self.announced,
                running,
                self.time(),
            )))
            .into_any_element(),
        );
        let buttons: Vec<AnyElement> = self
            .buttons()
            .into_iter()
            .map(|button| {
                let on = self.enabled(button);
                let (path, color) = button.icon(&theme);
                let press = entity.clone();
                div()
                    .id(button.id())
                    .size(px(m.debug_toolbar_button))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(m.button_radius))
                    .tooltip(Tooltip::text(button.tooltip()))
                    .when(on, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(theme.ghost_hovered))
                            .on_click(move |_, _, cx| {
                                press.update(cx, |this, cx| this.press(button, cx));
                            })
                    })
                    .child(icon(
                        path,
                        m.icon_size,
                        if on { color } else { theme.text_disabled },
                    ))
                    .into_any_element()
            })
            .collect();
        let header = div()
            .flex_shrink_0()
            .mt(px(m.breakpoints_top))
            .mx(px(m.panel_pad_x))
            .h(px(m.breakpoints_header))
            .pl(px(m.debug_row_pad))
            .pr(px(m.debug_row_pad))
            .flex()
            .items_center()
            .whitespace_nowrap()
            .text_size(px(m.ui_font_size))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    // The buttons' own gap between the words and the first
                    // button, kept when the words are cut.
                    .mr(px(m.debug_toolbar_gap))
                    .flex()
                    .children(words),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .gap(px(m.debug_toolbar_gap))
                    .children(buttons),
            );

        // The Debug tool's splitter as the line the run fills.
        let (done, total) = progress(&counts, self.announced);
        let share = if total == 0 {
            0.
        } else {
            done as f32 / total as f32
        };
        let bar = div()
            .flex_shrink_0()
            .h(px(m.debug_splitter))
            .mx(px(m.panel_pad_x))
            .bg(theme.background_primary)
            .when(running, |d| {
                d.child(div().h_full().w(relative(share)).bg(if counts.failed > 0 {
                    theme.icon_red
                } else {
                    theme.icon_green
                }))
            });

        if self.reveal {
            self.reveal = false;
            if let Some(ix) = rows.iter().position(|r| Some(r.id) == self.selected) {
                self.tree_scroll.scroll_to_item(ix);
            }
        }
        let selected_id = self.selected;
        let tree_rows: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(ix, row)| {
                let selected = Some(row.id) == selected_id;
                let id = row.id;
                let click = entity.clone();
                let fold = entity.clone();
                let chevron = div()
                    .id(ElementId::NamedInteger("tests-fold".into(), ix as u64))
                    .size(px(m.icon_size))
                    .flex_shrink_0()
                    .when_some(row.expanded, |d, open| {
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
                            fold.update(cx, |this, cx| this.toggle(id, cx));
                        })
                    });
                let (path, color) = state_icon(row.state, &theme);
                div()
                    .id(ElementId::NamedInteger("tests-row".into(), ix as u64))
                    .h(px(m.tree_row_height))
                    .flex_shrink_0()
                    .py(px(m.tree_row_inset))
                    .on_click(move |e, window, cx| {
                        let count = e.click_count();
                        click.update(cx, |this, cx| this.click(id, count, window, cx));
                    })
                    .child(
                        div()
                            .size_full()
                            .pl(px(m.debug_row_pad + row.depth as f32 * m.tree_indent))
                            .pr(px(m.debug_row_pad))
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
                            .child(chevron)
                            .child(icon(path, m.icon_size, color))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(theme.list_text)
                                    .child(SharedString::from(row.name)),
                            )
                            .when_some(row.time, |d, time| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(theme.list_text_secondary)
                                        .child(SharedString::from(format_duration(time))),
                                )
                            }),
                    )
                    .into_any_element()
            })
            .collect();

        let zoom = m.zoom.max(0.01);
        let stacked = self.width.get() > 0. && self.width.get() / zoom < STACK_BELOW;
        let tree = div()
            .id("tests-tree")
            .min_w_0()
            .min_h_0()
            .px(px(m.panel_pad_x))
            .pt(px(m.debug_splitter_gap))
            .overflow_y_scroll()
            .track_scroll(&self.tree_scroll)
            .flex()
            .flex_col()
            .text_size(px(m.ui_font_size))
            .children(tree_rows)
            .map(|d| {
                if stacked {
                    d.h(relative(0.5)).flex_shrink_0()
                } else {
                    d.w(relative(TREE_SHARE)).flex_shrink_0().h_full()
                }
            });

        // The output: the run tool's text and wrap.
        let (font_size, line_height) = m.terminal_text(&cx.global::<AppSettings>().settings);
        let advance = {
            let text = cx.text_system();
            let id = text.resolve_font(&gpui::font(theme.mono_font.clone()));
            text.advance(id, px(font_size), 'W')
                .map(|s| f32::from(s.width))
                .unwrap_or(font_size * 0.6)
        };
        let room = self.out_width.get() - 2. * m.run_tool_pad_x;
        let cols =
            (room > 0. && advance > 0.).then(|| (((room + 0.5) / advance).floor() as usize).max(1));
        let mut lines: Vec<AnyElement> = Vec::new();
        for (text, kind) in self.output() {
            let color = out_color(kind, &theme);
            let line = |text: SharedString| {
                div()
                    .flex_shrink_0()
                    .w_full()
                    .min_h(px(line_height))
                    .overflow_hidden()
                    .text_color(color)
                    .whitespace_nowrap()
                    .child(text)
                    .into_any_element()
            };
            match cols {
                Some(cols) => lines.extend(
                    wrap_hanging(&text, cols)
                        .into_iter()
                        .map(|row| line(row.into())),
                ),
                None => lines.push(line(text)),
            }
        }
        let output = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .relative()
            .child(measure_width(&self.out_width))
            .child(
                div()
                    .id("tests-output")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.out_scroll)
                    .px(px(m.run_tool_pad_x))
                    .py(px(m.debug_splitter_gap))
                    .flex()
                    .flex_col()
                    .font_family(theme.mono_font.clone())
                    .text_size(px(font_size))
                    .line_height(px(line_height))
                    .children(lines),
            );
        let splitter = div().flex_shrink_0().bg(theme.background_primary).map(|d| {
            if stacked {
                d.h(px(m.debug_splitter)).mx(px(m.panel_pad_x))
            } else {
                d.w(px(m.debug_splitter)).my(px(m.debug_splitter_gap))
            }
        });
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .child(measure_width(&self.width))
            .child(header)
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(stacked, |d| d.flex_col())
                    .child(tree)
                    .child(splitter)
                    .child(output),
            )
            .into_any_element()
    }

    /// The tool in the tui skin: row 1 the tests done and the time with the
    /// buttons at its right end, a rule with the run's state and the
    /// counts set in, then the tree and
    /// the output as two lists with a line between them (the output under
    /// the tree on a narrow grid).
    fn render_tui(
        &mut self,
        rows: Vec<Row>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let (cols, grid_rows) = self.shell.tui_grid();
        let bars = self.shell.tui_bars();
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        let running = self.running();
        let counts = self.tree.counts();
        let gap = || div().w(px(cell.w)).flex_shrink_0();

        // Row 1: the tests done and the time, the buttons at its right,
        // as glyphs where their labels would not fit.
        let totals_text = totals(&counts, self.announced, running, self.time());
        let buttons = self.buttons();
        let form = tui_buttons_form(cols, Cell::text_cols(&totals_text), &buttons);
        let totals_room = cols.saturating_sub(1 + tui_buttons_cols(&buttons, form));
        let totals_text = skin::fit_text(&totals_text, totals_room);
        let mut header = div()
            .h(px(cell.h))
            .w(cell.cols(cols))
            .flex_shrink_0()
            .flex()
            .whitespace_nowrap()
            .child(gap())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(totals_text)),
            );
        for button in buttons {
            let on = self.enabled(button);
            let press = entity.clone();
            let text = button.tui_text(form);
            // Without its word, Rerun Failed's `▶` is told from Rerun's by
            // its colour, as the Fleet skin's icon.
            let red = on && form != TuiButtons::Labels && button == Button::RerunFailed;
            header = header.child(gap()).child(
                div()
                    .id(button.id())
                    .flex_shrink_0()
                    .w(cell.cols(Cell::text_cols(&text)))
                    .h(px(cell.h))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .text_color(if !on {
                        theme.text_disabled
                    } else if red {
                        theme.text_dangerous
                    } else {
                        theme.button_secondary_text
                    })
                    .hover(|s| s.bg(theme.button_secondary_bg_hovered))
                    .child(SharedString::from(text))
                    .on_click(move |_, _, cx| {
                        press.update(cx, |this, cx| this.press(button, cx));
                    }),
            );
        }
        // The rule: the run's state, then the counts.
        let (state, state_color) = self.state_word(&theme);
        let mut strip: Vec<AnyElement> = Vec::new();
        if !state.is_empty() {
            strip.push(skin::title(state, state_color));
        }
        strip.extend(
            summary(&counts)
                .into_iter()
                .map(|(text, tone)| skin::title(text, tone_color(tone, &theme))),
        );
        let rule = skin::section(cell, cols, strip, theme.border, theme.island_background, m);

        let body_rows = grid_rows.saturating_sub(2);
        let stacked = cols < TUI_STACK_BELOW;
        let (tree_cols, tree_visible, out_cols, out_visible) = if stacked {
            let top = body_rows / 2;
            (cols, top, cols, body_rows.saturating_sub(top + 1))
        } else {
            let left = ((cols as f32 * TREE_SHARE) as usize).clamp(20.min(cols), cols);
            (left, body_rows, cols.saturating_sub(left + 1), body_rows)
        };

        // The tree.
        let total = rows.len();
        if self.reveal {
            self.reveal = false;
            let at = rows.iter().position(|r| Some(r.id) == self.selected);
            crate::file_tree::reveal_rows(&mut self.tui_tree_scroll, at, total, tree_visible);
        }
        self.tui_tree_scroll.top = self
            .tui_tree_scroll
            .top
            .min(total.saturating_sub(tree_visible));
        let top = self.tui_tree_scroll.top;
        let selected_id = self.selected;
        let tree_rows: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .skip(top)
            .take(tree_visible)
            .map(|(at, row)| {
                let selected = Some(row.id) == selected_id;
                let id = row.id;
                let click = entity.clone();
                let fold = entity.clone();
                let (glyph, color) = state_glyph(row.state, &theme);
                let time = row.time.map(format_duration).unwrap_or_default();
                let indent = 1 + 2 * row.depth;
                let room = tree_cols.saturating_sub(indent + 4 + Cell::text_cols(&time) + 2);
                let name = skin::fit_text(&row.name, room);
                let chevron = match row.expanded {
                    Some(true) => "▾",
                    Some(false) => "▸",
                    None => "",
                };
                div()
                    .id(ElementId::NamedInteger(
                        "tests-row".into(),
                        (at - top) as u64,
                    ))
                    .h(px(cell.h))
                    .w(cell.cols(tree_cols))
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
                        click.update(cx, |this, cx| this.click(id, count, window, cx));
                    })
                    .child(div().w(cell.cols(indent)).flex_shrink_0())
                    .child(
                        div()
                            .id(ElementId::NamedInteger(
                                "tests-fold".into(),
                                (at - top) as u64,
                            ))
                            .w(cell.cols(2))
                            .flex_shrink_0()
                            .text_color(theme.text_secondary)
                            .child(chevron)
                            .when(row.expanded.is_some(), |d| {
                                d.on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    fold.update(cx, |this, cx| this.toggle(id, cx));
                                })
                            }),
                    )
                    .child(
                        div()
                            .w(cell.cols(2))
                            .flex_shrink_0()
                            .text_color(color)
                            .child(glyph),
                    )
                    .child(
                        div()
                            .text_color(theme.list_text)
                            .child(SharedString::from(name)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_color(theme.list_text_secondary)
                            .child(SharedString::from(time)),
                    )
                    .child(gap())
                    .into_any_element()
            })
            .collect();
        let tree = tui_list(
            "tests-tree",
            &entity,
            |this: &mut TestTool| &mut this.tui_tree_scroll,
            top,
            total,
            tree_cols,
            tree_visible,
            div()
                .flex()
                .flex_col()
                .children(tree_rows)
                .into_any_element(),
            cell,
            &bars,
        );

        // The output, wrapped on its columns as the run tool wraps.
        let text_cols = out_cols.saturating_sub(2);
        let lines: Vec<(SharedString, OutKind)> = self
            .output()
            .into_iter()
            .flat_map(|(text, kind)| {
                if text_cols == 0 {
                    return vec![(text, kind)];
                }
                wrap_hanging(&text, text_cols)
                    .into_iter()
                    .map(|row| (SharedString::from(row), kind))
                    .collect()
            })
            .collect();
        let out_total = lines.len();
        self.tui_out_scroll.top = self
            .tui_out_scroll
            .top
            .min(out_total.saturating_sub(out_visible));
        let out_top = self.tui_out_scroll.top;
        let out_rows: Vec<AnyElement> = lines
            .into_iter()
            .skip(out_top)
            .take(out_visible)
            .map(|(text, kind)| {
                div()
                    .h(px(cell.h))
                    .w(cell.cols(out_cols))
                    .flex_shrink_0()
                    .flex()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_color(out_color(kind, &theme))
                    .child(gap())
                    .child(text)
                    .into_any_element()
            })
            .collect();
        let output = tui_list(
            "tests-output",
            &entity,
            |this: &mut TestTool| &mut this.tui_out_scroll,
            out_top,
            out_total,
            out_cols,
            out_visible,
            div()
                .flex()
                .flex_col()
                .children(out_rows)
                .into_any_element(),
            cell,
            &bars,
        );
        let body = if stacked {
            div()
                .flex()
                .flex_col()
                .child(tree)
                .child(skin::rule(cell, cols, theme.border, m))
                .child(output)
        } else {
            div()
                .flex()
                .child(tree)
                .child(skin::vrule(cell, body_rows, theme.border, m))
                .child(output)
        };
        div()
            .flex()
            .flex_col()
            .child(header)
            .child(rule)
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use weep_run::testing::command::DIALECT;
    use weep_run::testing::{Binary, BinaryKind, Outcome, Suite};

    fn binary(package: &str, name: &str, kind: BinaryKind) -> TestEvent {
        TestEvent::Suite {
            suite: match (package, kind) {
                ("fx-a", BinaryKind::Lib) => 0,
                ("fx-a", _) => 1,
                _ => 2,
            },
            info: Binary {
                package: Some(package.into()),
                manifest_dir: None,
                name: name.into(),
                kind,
                executable: None,
            }
            .suite(),
        }
    }

    fn finished(binary: usize, name: &str, outcome: Outcome, output: &str) -> TestEvent {
        TestEvent::Finished {
            suite: binary,
            name: name.into(),
            outcome,
            duration: Some(Duration::from_millis(12)),
            output: (!output.is_empty()).then(|| output.to_string()),
            message: None,
        }
    }

    /// One package: a lib with a module and a doctest.
    fn tree() -> TestTree {
        let mut tree = TestTree::new(DIALECT);
        tree.begin_run(Rerun::All);
        tree.apply(&binary("fx-a", "fx_a", BinaryKind::Lib));
        tree.apply(&finished(0, "tests::passes", Outcome::Passed, "hello\n"));
        tree.apply(&finished(
            0,
            "tests::fails",
            Outcome::Failed,
            "\nthread 'tests::fails' (1) panicked at src/lib.rs:3:5:\nassertion `left == right` failed\n  left: \"a\\nb\"\n right: \"a\\nc\"\n",
        ));
        tree.apply(&finished(0, "top", Outcome::Failed, "boom\n"));
        tree.apply(&binary("fx-a", "fx_a", BinaryKind::Doc));
        tree.apply(&finished(
            1,
            "src/lib.rs - add (line 3)",
            Outcome::Passed,
            "",
        ));
        tree.finish_run(true);
        tree
    }

    fn shown(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| {
                let mark = match r.expanded {
                    Some(true) => "v ",
                    Some(false) => "> ",
                    None => "",
                };
                format!("{}{mark}{} {:?}", "  ".repeat(r.depth), r.name, r.state)
            })
            .collect()
    }

    #[test]
    fn the_rows_are_the_run_and_its_tree_without_a_lone_package() {
        let tree = tree();
        let rows = tree_rows(&tree, "cargo test", &HashSet::new());
        assert_eq!(
            shown(&rows),
            [
                "v cargo test Failed",
                "  v fx_a Failed",
                "    v tests Failed",
                "      fails Failed",
                "      passes Passed",
                "    top Failed",
                "  v fx_a (doc-tests) Passed",
                "    add (line 3) Passed",
            ]
        );
        assert_eq!(rows[0].id, tree.root());
        assert_eq!(rows[3].time, Some(Duration::from_millis(12)));
        // Collapsed rows hide what is under them, and say so.
        let collapsed: HashSet<NodeId> = [rows[2].id, rows[6].id].into();
        assert_eq!(
            shown(&tree_rows(&tree, "cargo test", &collapsed)),
            [
                "v cargo test Failed",
                "  v fx_a Failed",
                "    > tests Failed",
                "    top Failed",
                "  > fx_a (doc-tests) Passed",
            ]
        );
        let collapsed: HashSet<NodeId> = [tree.root()].into();
        assert_eq!(
            shown(&tree_rows(&tree, "cargo test", &collapsed)),
            ["> cargo test Failed"]
        );
    }

    #[test]
    fn two_packages_keep_their_rows_and_an_empty_tree_waits() {
        let mut tree = tree();
        tree.begin_run(Rerun::Partial);
        tree.apply(&binary("fx-b", "fx_b", BinaryKind::Lib));
        tree.apply(&finished(2, "b_ok", Outcome::Passed, ""));
        tree.finish_run(true);
        let rows = shown(&tree_rows(&tree, "all", &HashSet::new()));
        assert_eq!(rows[1], "  v fx-a Failed");
        assert_eq!(rows[2], "    v fx_a Failed");
        assert_eq!(rows[rows.len() - 3], "  v fx-b Passed");

        let rows = tree_rows(&TestTree::new(DIALECT), "all", &HashSet::new());
        assert_eq!(shown(&rows), ["v all Queued"]);
    }

    #[test]
    fn times_read_in_their_unit() {
        let ms = Duration::from_millis;
        assert_eq!(format_duration(Duration::from_micros(300)), "0 ms");
        assert_eq!(format_duration(ms(12)), "12 ms");
        assert_eq!(format_duration(ms(999)), "999 ms");
        assert_eq!(format_duration(ms(1250)), "1.25 s");
        assert_eq!(format_duration(ms(125_000)), "2 m 05 s");
    }

    #[test]
    fn the_header_counts_what_there_is() {
        let counts = tree().counts();
        assert_eq!(
            summary(&counts),
            [
                ("2 failed".to_string(), Tone::Bad),
                ("2 passed".to_string(), Tone::Good)
            ]
        );
        assert_eq!(summary(&Counts::default()), []);
        let time = Some(Duration::from_millis(1250));
        assert_eq!(totals(&counts, 0, false, time), "4 tests, 1.25 s");
        // While it runs: those done of those announced.
        let running = Counts {
            passed: 3,
            running: 2,
            ..Counts::default()
        };
        assert_eq!(progress(&running, 19), (3, 19));
        assert_eq!(progress(&running, 0), (3, 5));
        assert_eq!(totals(&running, 19, true, time), "3 of 19 tests, 1.2 s");
        let one = Counts {
            passed: 1,
            ..Counts::default()
        };
        assert_eq!(totals(&one, 1, false, None), "1 test");
    }

    #[test]
    fn the_selection_moves_inside_the_rows() {
        let tree = tree();
        let rows = tree_rows(&tree, "t", &HashSet::new());
        let id = |ix: usize| Some(rows[ix].id);
        assert_eq!(moved(&rows, None, 1), id(0));
        assert_eq!(moved(&rows, id(0), 1), id(1));
        assert_eq!(moved(&rows, id(0), -1), id(0));
        assert_eq!(moved(&rows, id(6), 10), id(7));
        assert_eq!(moved(&rows, id(3), isize::MIN / 2), id(0));
        assert_eq!(moved(&[], None, 1), None);
    }

    #[test]
    fn the_failed_tests_are_gone_through_in_order_and_around() {
        let tree = tree();
        let tests: Vec<(NodeId, State)> = tree
            .tests()
            .into_iter()
            .map(|id| (id, tree.node(id).state))
            .collect();
        let name = |id: Option<NodeId>| id.map(|id| tree.node(id).name.clone());
        let first = next_failed(&tests, None, true);
        assert_eq!(name(first).as_deref(), Some("fails"));
        let second = next_failed(&tests, first, true);
        assert_eq!(name(second).as_deref(), Some("top"));
        assert_eq!(next_failed(&tests, second, true), first);
        assert_eq!(next_failed(&tests, first, false), second);
        assert_eq!(
            name(next_failed(&tests, None, false)).as_deref(),
            Some("top")
        );
        // From a row that is no test: from the start.
        assert_eq!(next_failed(&tests, Some(tree.root()), true), first);
        let passed: Vec<(NodeId, State)> = tests
            .iter()
            .filter(|(_, s)| *s == State::Passed)
            .copied()
            .collect();
        assert_eq!(next_failed(&passed, None, true), None);
        assert_eq!(next_failed(&[], None, true), None);
    }

    #[test]
    fn the_output_is_the_tests_or_the_groups() {
        let mut tree = tree();
        let rows = tree_rows(&tree, "t", &HashSet::new());
        let texts = |tree: &TestTree, id: NodeId| -> Vec<String> {
            node_output(tree, id).into_iter().map(|(t, _)| t).collect()
        };
        assert_eq!(texts(&tree, rows[4].id), ["hello"]);
        assert_eq!(texts(&tree, rows[7].id), ["No output"]);
        // A module: its tests' outputs under their names.
        let module = node_output(&tree, rows[2].id);
        assert_eq!(module[0], ("tests::fails".to_string(), OutKind::Dim));
        assert!(module.contains(&("tests::passes".to_string(), OutKind::Dim)));
        assert!(module.contains(&("hello".to_string(), OutKind::Plain)));
        assert_eq!(texts(&tree, rows[6].id), ["No output"]);

        // While a test runs again its last output is not shown.
        tree.begin_run(Rerun::Partial);
        tree.apply(&binary("fx-a", "fx_a", BinaryKind::Lib));
        tree.apply(&TestEvent::Started {
            suite: 0,
            name: "tests::passes".into(),
        });
        assert_eq!(texts(&tree, rows[4].id), ["Running"]);
        assert!(!node_output(&tree, rows[2].id).contains(&("hello".to_string(), OutKind::Plain)));
        tree.apply(&TestEvent::Finished {
            suite: 0,
            name: "tests::passes".into(),
            outcome: Outcome::Ignored,
            duration: None,
            output: None,
            message: Some("too slow".into()),
        });
        tree.finish_run(false);
        assert_eq!(texts(&tree, rows[4].id), ["Ignored: too slow"]);
    }

    #[test]
    fn a_comparison_shows_as_its_runner_reads_it() {
        let tree = tree();
        let rows = tree_rows(&tree, "t", &HashSet::new());
        let comparison = tree.failure(rows[3].id).unwrap().comparison.unwrap();
        // libtest's: a string's `Debug` as its text, the sides by name.
        let dialect = tree.dialect();
        assert_eq!(
            (dialect.texts)(&comparison),
            ("a\nb".to_string(), "a\nc".to_string())
        );
        let numbers = Comparison {
            kind: weep_run::testing::Assertion::Eq,
            left: "3".into(),
            right: "\"3\"".into(),
            message: None,
        };
        assert_eq!(
            (dialect.texts)(&numbers),
            ("3".to_string(), "\"3\"".to_string())
        );
        assert_eq!(
            comparison_title("tests::fails", &dialect),
            "tests::fails: left and right"
        );
        // Another runner's words and values, as they are.
        let other = Dialect {
            sides: ("expected", "actual"),
            ..Dialect::PLAIN
        };
        assert_eq!(
            comparison_title("sums/sub", &other),
            "sums/sub: expected and actual"
        );
        assert_eq!(
            (other.texts)(&numbers),
            ("3".to_string(), "\"3\"".to_string())
        );
    }

    /// A runner with no row above its suites, names split at `/` and no
    /// kinds: files of tests, as a JavaScript runner or the tests' line
    /// protocol has them.
    fn files() -> TestTree {
        let dialect = Dialect {
            path: |name| weep_run::testing::TestPath::split(name, "/"),
            bench_unit: "ops/s",
            ..Dialect::PLAIN
        };
        let mut tree = TestTree::new(dialect);
        tree.begin_run(Rerun::All);
        for (suite, file) in ["checks/math.txt", "checks/io.txt"].iter().enumerate() {
            tree.apply(&TestEvent::Suite {
                suite,
                info: Suite::named(file),
            });
        }
        tree.apply(&TestEvent::Started {
            suite: 0,
            name: "sums/add".into(),
        });
        tree.apply(&TestEvent::Output {
            suite: 0,
            name: "sums/add".into(),
            text: "1 + 1 is 2\n".into(),
        });
        tree.apply(&finished(0, "sums/add", Outcome::Passed, ""));
        tree.apply(&finished(0, "sums/sub", Outcome::Failed, "went wrong\n"));
        tree.apply(&finished(1, "read", Outcome::Passed, ""));
        tree.apply(&TestEvent::Bench {
            suite: 1,
            name: "speed".into(),
            median: 12.5,
            deviation: 0.5,
            mib_per_second: None,
        });
        tree.finish_run(true);
        tree
    }

    #[test]
    fn another_runners_tree_shows_by_the_same_rules() {
        let tree = files();
        let rows = tree_rows(&tree, "checks", &HashSet::new());
        // Suites right under the run: a lone suite would stay too, only a
        // lone row above the suites is left out.
        assert_eq!(
            shown(&rows),
            [
                "v checks Failed",
                "  v checks/math.txt Failed",
                "    v sums Failed",
                "      add Passed",
                "      sub Failed",
                "  v checks/io.txt Passed",
                "    read Passed",
                "    speed Passed",
            ]
        );
        let texts = |id: NodeId| -> Vec<String> {
            node_output(&tree, id).into_iter().map(|l| l.0).collect()
        };
        // What a test said while it ran stays with its result.
        assert_eq!(texts(rows[3].id), ["1 + 1 is 2"]);
        assert_eq!(texts(rows[4].id), ["went wrong"]);
        // A benchmark in the runner's unit.
        assert_eq!(texts(rows[7].id), ["12.50 ops/s (+/- 0.50)"]);
        // The keys and the walk to the failed test are the tree's own.
        let states: Vec<(NodeId, State)> = tree
            .tests()
            .into_iter()
            .map(|id| (id, tree.node(id).state))
            .collect();
        assert_eq!(next_failed(&states, None, true), Some(rows[4].id));
        assert_eq!(summary(&tree.counts())[0].0, "1 failed");
        // A plain dialect finds no place and no comparison in the output.
        assert_eq!(tree.failure(rows[4].id), None);
        assert_eq!(tree.jump(rows[4].id), None);
        let one = files();
        let lone = tree_rows(
            &one,
            "checks",
            &HashSet::from([one.children(one.root())[1]]),
        );
        assert_eq!(lone[5].expanded, Some(false));
    }

    #[test]
    fn rerun_failed_is_a_button_only_of_a_runner_that_filters() {
        assert_eq!(Button::shown(true), Button::ALL);
        let without = Button::shown(false);
        assert_eq!(without.len(), Button::ALL.len() - 1);
        assert!(!without.contains(&Button::RerunFailed));
        assert_eq!(without[..2], [Button::Rerun, Button::Stop]);
        // Rust's runner filters.
        let libtest = weep_run::testing::runner("libtest").unwrap();
        assert!(libtest.reruns_failed);
    }

    #[test]
    fn a_narrow_tui_row_drops_the_labels_then_the_brackets() {
        let all = Button::ALL;
        assert_eq!(tui_buttons_cols(&all, TuiButtons::Labels), 71);
        assert_eq!(tui_buttons_cols(&all, TuiButtons::Glyphs), 42);
        assert_eq!(tui_buttons_cols(&all, TuiButtons::Bare), 14);
        assert_eq!(Button::RerunFailed.tui_text(TuiButtons::Glyphs), "[ ▶ ]");
        assert_eq!(Button::Debug.tui_text(TuiButtons::Bare), "●");
        // `2 of 2 tests, 0.4 s` is 19 cells.
        assert_eq!(tui_buttons_form(91, 19, &all), TuiButtons::Labels);
        assert_eq!(tui_buttons_form(90, 19, &all), TuiButtons::Glyphs);
        assert_eq!(tui_buttons_form(43, 19, &all), TuiButtons::Glyphs);
        assert_eq!(tui_buttons_form(42, 19, &all), TuiButtons::Bare);
        assert_eq!(tui_buttons_form(10, 19, &all), TuiButtons::Bare);
        // Without Rerun Failed, labels fit sooner.
        let six = Button::shown(false);
        assert_eq!(tui_buttons_form(78, 19, &six), TuiButtons::Labels);
    }

    #[test]
    fn one_test_becomes_a_configuration_to_debug() {
        let origin = Command {
            program: "cargo".into(),
            args: ["test", "--workspace", "--features", "x", "old"]
                .map(String::from)
                .to_vec(),
            cwd: PathBuf::from("/w"),
            env: vec![("A".into(), "1".into())],
            display: String::new(),
        };
        let test = |kind: BinaryKind, binary: &str| TestId {
            suite: Binary {
                package: Some("fx-a".into()),
                manifest_dir: None,
                name: binary.into(),
                kind,
                executable: None,
            }
            .suite(),
            name: "tests::fails".into(),
        };
        // The runner is the one the run's command is a test run of.
        let runner = crate::pack::test_runner_of(&origin).unwrap();
        let debug = |origin: &Command, test: &TestId| debug_config(runner, origin, test);
        let config = debug(&origin, &test(BinaryKind::Lib, "fx_a")).unwrap();
        assert_eq!(config.kind, "cargo");
        assert_eq!(config.name, "test tests::fails");
        assert_eq!(
            config.cargo_args,
            [
                "test",
                "--features",
                "x",
                "-p",
                "fx-a",
                "--lib",
                "--",
                "tests::fails",
                "--exact"
            ]
        );
        assert_eq!(config.working_dir.as_deref(), Some("/w"));
        assert_eq!(config.environment.get("A").map(String::as_str), Some("1"));
        // What the debugger launches is the one target the row names.
        assert!(weep_run::cargo::debugs_its_target(&config.cargo_args));
        let integ = debug(&origin, &test(BinaryKind::Test, "integ")).unwrap();
        assert!(integ.cargo_args.contains(&"integ".to_string()));
        assert!(weep_run::cargo::debugs_its_target(&integ.cargo_args));
        // rustdoc runs a doctest; nextest's run is not cargo's.
        assert_eq!(debug(&origin, &test(BinaryKind::Doc, "fx_a")), None);
        let nextest = Command {
            args: ["nextest", "run"].map(String::from).to_vec(),
            ..origin.clone()
        };
        assert_eq!(debug(&nextest, &test(BinaryKind::Lib, "fx_a")), None);
    }
}
