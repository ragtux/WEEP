//! The tests of a run configuration as a tree, whatever runner ran them
//! (M12): the rows a runner groups its suites by ([`NodeKind::Above`];
//! libtest: the package), the suite ([`NodeKind::Suite`]; libtest: the
//! test binary), the groups a test's name gives ([`NodeKind::Group`];
//! libtest: the module path), the test. Each test has a state, a
//! duration, its output; each node above counts its tests by state. Events
//! ([`TestEvent`]) change it one at a time; how a name splits into rows
//! and why a failed test failed is the runner's [`Dialect`] to say.
//!
//! A node keeps its [`NodeId`] for as long as the tree lives, through any
//! number of runs: a rerun finds its tests by their names, and one that is
//! gone and comes back gets its old id. So a view may hold ids for its
//! expanded rows and its selection; [`TestTree::key`] gives a text for the
//! same that outlives the tree.
//!
//! A run goes [`TestTree::begin_run`], [`TestTree::apply`] per event,
//! [`TestTree::finish_run`]. A listing and the run after it may
//! be one run for the tree: the listed tests wait as queued.

use super::event::{Outcome, Suite, TestEvent};
use super::failure::{Failure, Location};
use super::runner::{Dialect, TestId};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

/// A node's place in its tree; never reused for another node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    /// Known and not started in this run.
    Queued,
    Running,
    Passed,
    Failed,
    Ignored,
    /// The run ended before the test did, or before it started: the
    /// process was stopped, its suite crashed, or the build failed.
    Stopped,
}

/// How many tests under a node are in each state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub queued: usize,
    pub running: usize,
    pub passed: usize,
    pub failed: usize,
    pub ignored: usize,
    pub stopped: usize,
}

impl Counts {
    pub fn total(&self) -> usize {
        self.queued + self.running + self.passed + self.failed + self.ignored + self.stopped
    }

    /// Tests that reached an end in the run.
    pub fn done(&self) -> usize {
        self.passed + self.failed + self.ignored
    }

    fn slot(&mut self, state: State) -> &mut usize {
        match state {
            State::Queued => &mut self.queued,
            State::Running => &mut self.running,
            State::Passed => &mut self.passed,
            State::Failed => &mut self.failed,
            State::Ignored => &mut self.ignored,
            State::Stopped => &mut self.stopped,
        }
    }

    /// The state of a node with these tests under it: running while any
    /// runs, then the worst of what is there.
    pub fn state(&self) -> State {
        if self.running > 0 {
            State::Running
        } else if self.failed > 0 {
            State::Failed
        } else if self.stopped > 0 {
            State::Stopped
        } else if self.queued > 0 {
            State::Queued
        } else if self.passed > 0 || self.ignored == 0 {
            State::Passed
        } else {
            State::Ignored
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeKind {
    Root,
    /// A row the runner groups its suites by ([`Suite::above`]).
    Above,
    Suite,
    /// A row between a suite and its tests, from a test's name
    /// ([`super::TestPath::groups`]).
    Group,
    Test,
}

/// A benchmark's result, in the unit of the runner's [`Dialect`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BenchResult {
    pub median: f64,
    pub deviation: f64,
    pub mib_per_second: Option<f64>,
}

/// What a test node holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TestData {
    /// The runner's name for it, which its events carry and its filters
    /// take (libtest: `tests::nested::inner`, `a/src/lib.rs - add (line 7)`).
    pub full_name: String,
    /// The captured output (stdout and stderr together, where the runner
    /// captures them so). While the test runs again this is still the last
    /// run's.
    pub output: String,
    /// Why it was ignored, or the runner's note on the result.
    pub message: Option<String>,
    /// Where the test is: from a listing its name's place, else what its
    /// name says ([`super::TestPath::location`]).
    pub location: Option<Location>,
    pub bench: Option<BenchResult>,
    /// Why it failed, where the runner said so itself
    /// ([`TestEvent::Failure`]); else the dialect reads the output.
    pub failure: Option<Failure>,
    /// Running longer than the runner thinks right ([`TestEvent::Timeout`]).
    pub slow: bool,
    /// Reset for this run and not heard of since.
    stale: bool,
    /// The output is this run's: a runner may send it while the test
    /// runs ([`TestEvent::Output`]), before the result.
    fresh: bool,
    /// The result it had when this run started it.
    prior: Option<State>,
}

/// What a suite's node holds.
#[derive(Clone, Debug, PartialEq)]
pub struct SuiteData {
    pub info: Suite,
    /// The runner's own time for the whole suite, which may run tests
    /// side by side; `None` until it finished in this run.
    pub suite_time: Option<Duration>,
    /// Introduced in this run.
    announced: bool,
    /// A suite of it started in this run (not a mere listing).
    ran: bool,
    /// Its suite came to its end in this run.
    finished: bool,
    /// It named all its tests in this run (a listing).
    listed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    /// What a row shows: a suite's label, a group's name, the test's own.
    pub name: String,
    pub parent: Option<NodeId>,
    /// Groups before tests, each by name (a number in a name by its
    /// value); suites and the rows above them in the order they first ran.
    pub children: Vec<NodeId>,
    /// A test's own state; above a test, what its counts say.
    pub state: State,
    /// The tests under the node (a test counts itself).
    pub counts: Counts,
    /// A test's own time.
    pub duration: Option<Duration>,
    pub test: Option<TestData>,
    pub suite: Option<SuiteData>,
    /// Gone from the tree; its id waits for the name to come back.
    removed: bool,
}

/// Which tests a run starts over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rerun {
    /// The whole configuration: every test waits again, and one the run
    /// does not bring back is gone.
    All,
    /// The failed and stopped tests only.
    Failed,
    /// Some of the tests (one from the gutter, in a tree that has more):
    /// nothing waits, each test starts over as the run reaches it.
    Partial,
}

#[derive(Debug)]
pub struct TestTree {
    nodes: Vec<Node>,
    /// How the runner's tests read.
    dialect: Dialect,
    /// Every row above a test by parent, kind and name.
    groups: HashMap<(NodeId, NodeKind, String), NodeId>,
    /// Tests by suite and the runner's name.
    tests: HashMap<(NodeId, String), NodeId>,
    /// The reader's suite numbers in this run.
    suites: HashMap<usize, NodeId>,
    running: bool,
    build_ok: Option<bool>,
    unreadable: bool,
}

/// Names in order, a run of digits as its number: `add (line 9)` before
/// `add (line 13)`.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        let number = |chars: &mut std::iter::Peekable<std::str::Chars>| {
            let mut n = 0u64;
            while let Some(d) = chars.peek().and_then(|c| c.to_digit(10)) {
                n = n.saturating_mul(10).saturating_add(u64::from(d));
                chars.next();
            }
            n
        };
        let order = match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                number(&mut a).cmp(&number(&mut b))
            }
            (Some(x), Some(y)) => {
                a.next();
                b.next();
                x.cmp(&y)
            }
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

impl TestTree {
    /// An empty tree for the tests of a runner whose names read as
    /// `dialect` says ([`super::Plan::dialect`]).
    pub fn new(dialect: Dialect) -> TestTree {
        TestTree {
            dialect,
            nodes: vec![Node {
                kind: NodeKind::Root,
                name: String::new(),
                parent: None,
                children: Vec::new(),
                state: State::Passed,
                counts: Counts::default(),
                duration: None,
                test: None,
                suite: None,
                removed: false,
            }],
            groups: HashMap::new(),
            tests: HashMap::new(),
            suites: HashMap::new(),
            running: false,
            build_ok: None,
            unreadable: false,
        }
    }

    /// How the runner's tests read.
    pub fn dialect(&self) -> Dialect {
        self.dialect
    }

    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0 as usize]
    }

    fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.0 as usize]
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.node(id).children
    }

    /// The whole tree's counts.
    pub fn counts(&self) -> Counts {
        self.node(self.root()).counts
    }

    /// Between [`TestTree::begin_run`] and [`TestTree::finish_run`].
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Whether the run's build succeeded; `None` before the runner said
    /// (one without a build may never).
    pub fn build_ok(&self) -> Option<bool> {
        self.build_ok
    }

    /// This run's results could not be read ([`TestEvent::Unreadable`]):
    /// its plan may know another form ([`super::Plan::fallback`]).
    pub fn unreadable(&self) -> bool {
        self.unreadable
    }

    /// Every test in the tree, in row order.
    pub fn tests(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![self.root()];
        while let Some(id) = stack.pop() {
            let node = self.node(id);
            if node.kind == NodeKind::Test {
                out.push(id);
            }
            stack.extend(node.children.iter().rev());
        }
        out
    }

    /// The node's time: a test's own, a suite's as the runner measured
    /// it, else the sum below.
    pub fn duration(&self, id: NodeId) -> Option<Duration> {
        let node = self.node(id);
        if node.kind == NodeKind::Test {
            return node.duration;
        }
        if let Some(time) = node.suite.as_ref().and_then(|b| b.suite_time) {
            return Some(time);
        }
        node.children
            .iter()
            .filter_map(|c| self.duration(*c))
            .reduce(|a, b| a + b)
    }

    /// The suite a node belongs to.
    pub fn suite_of(&self, id: NodeId) -> Option<&SuiteData> {
        let mut at = Some(id);
        while let Some(id) = at {
            let node = self.node(id);
            if node.suite.is_some() {
                return node.suite.as_ref();
            }
            at = node.parent;
        }
        None
    }

    /// The node's names from the root down, joined: the same node has the
    /// same key in another tree of the same configuration.
    pub fn key(&self, id: NodeId) -> String {
        let mut parts = Vec::new();
        let mut at = Some(id);
        while let Some(id) = at {
            let node = self.node(id);
            let part = match node.kind {
                NodeKind::Root => break,
                NodeKind::Above => format!("a:{}", node.name),
                NodeKind::Suite => match &node.suite {
                    Some(suite) => format!("s:{}:{}", suite.info.kind, suite.info.name),
                    None => format!("s::{}", node.name),
                },
                NodeKind::Group => format!("g:{}", node.name),
                NodeKind::Test => format!(
                    "t:{}",
                    node.test
                        .as_ref()
                        .map_or(node.name.as_str(), |t| t.full_name.as_str())
                ),
            };
            parts.push(part);
            at = node.parent;
        }
        parts.reverse();
        parts.join("\u{1f}")
    }

    /// The node with that [`TestTree::key`].
    pub fn find(&self, key: &str) -> Option<NodeId> {
        (0..self.nodes.len() as u32)
            .map(NodeId)
            .find(|id| !self.node(*id).removed && *id != self.root() && self.key(*id) == key)
    }

    /// Why a failed test failed, as the runner's [`Dialect`] reads its
    /// output: the place and message, the two sides of a comparison.
    pub fn failure(&self, id: NodeId) -> Option<Failure> {
        let node = self.node(id);
        let test = node.test.as_ref()?;
        if node.state != State::Failed {
            return None;
        }
        test.failure
            .clone()
            .or_else(|| (self.dialect.failure)(&test.output, test.message.as_deref()))
    }

    /// The file and 1-based line and column to open for a test: where it
    /// failed when it did and the file is at hand, else where it stands.
    pub fn jump(&self, id: NodeId) -> Option<(PathBuf, u32, u32)> {
        let dir = self.suite_of(id)?.info.dir.clone()?;
        let failed = self.failure(id).and_then(|f| f.location);
        let stands = self.node(id).test.as_ref()?.location.clone();
        failed
            .into_iter()
            .chain(stands)
            .find_map(|l| Some((l.resolve(&dir)?, l.line, l.column)))
    }

    /// A test as a plan takes it ([`super::Plan::rerun_failed`],
    /// [`super::Runner::debug_one`]); `None` for a node that is no test.
    pub fn test_id(&self, id: NodeId) -> Option<TestId> {
        Some(TestId {
            suite: self.suite_of(id)?.info.clone(),
            name: self.node(id).test.as_ref()?.full_name.clone(),
        })
    }

    /// The failed tests, for [`super::Plan::rerun_failed`].
    pub fn failed(&self) -> Vec<TestId> {
        self.tests()
            .into_iter()
            .filter(|id| self.node(*id).state == State::Failed)
            .filter_map(|id| self.test_id(id))
            .collect()
    }

    /// A run starts.
    pub fn begin_run(&mut self, rerun: Rerun) {
        self.running = true;
        self.build_ok = None;
        self.unreadable = false;
        self.suites.clear();
        for node in &mut self.nodes {
            if let Some(suite) = &mut node.suite {
                suite.announced = false;
                suite.ran = false;
                suite.finished = false;
                suite.listed = false;
            }
        }
        for id in self.tests() {
            if let Some(test) = &mut self.node_mut(id).test {
                test.fresh = false;
            }
            let state = self.node(id).state;
            let again = match rerun {
                Rerun::All => true,
                Rerun::Failed => matches!(state, State::Failed | State::Stopped),
                Rerun::Partial => false,
            };
            if again {
                self.reset(id);
                self.set_state(id, State::Queued);
                if let Some(test) = &mut self.node_mut(id).test {
                    test.stale = true;
                }
            }
        }
    }

    /// The run's process ended; `completed` when by itself (whatever its
    /// exit code), not when it was stopped. What was still running is
    /// stopped; but a test left "running" in a suite that reported its
    /// end did not run (nextest says "started" of tests it then skips):
    /// it is as it was before, or gone if it was not there. A test that waited from before the run and was not heard
    /// of is gone if its suite ran to its end or listed its tests, or
    /// never came up in a run that built everything; else it is stopped. One a listing brought
    /// stays queued unless its suite went on to run.
    pub fn finish_run(&mut self, completed: bool) {
        self.running = false;
        let whole = completed && self.build_ok != Some(false);
        for id in self.tests() {
            let node = self.node(id);
            let stale = node.test.as_ref().is_some_and(|t| t.stale);
            let suite = self.suite_of(id);
            let (announced, ran, finished) = suite.map_or((false, false, false), |b| {
                (b.announced, b.ran, b.finished || b.listed)
            });
            let prior = node.test.as_ref().and_then(|t| t.prior);
            match node.state {
                State::Running if completed && finished => match prior {
                    Some(state) => self.set_state(id, state),
                    None => self.remove(id),
                },
                State::Running => self.set_state(id, State::Stopped),
                State::Queued if stale => {
                    if finished || (!announced && whole) {
                        self.remove(id);
                    } else {
                        self.set_state(id, State::Stopped);
                    }
                }
                State::Queued if ran => self.set_state(id, State::Stopped),
                _ => {}
            }
            if let Some(test) = &mut self.node_mut(id).test {
                test.stale = false;
                test.prior = None;
            }
        }
    }

    /// Takes one event in; false when it changed nothing a view shows.
    pub fn apply(&mut self, event: &TestEvent) -> bool {
        match event {
            TestEvent::Text { .. } => false,
            TestEvent::BuildFinished { success } => {
                self.build_ok = Some(*success);
                true
            }
            TestEvent::Unreadable => {
                self.unreadable = true;
                true
            }
            TestEvent::Suite { suite, info } => {
                let id = self.suite_node(info);
                self.suites.insert(*suite, id);
                true
            }
            TestEvent::SuiteStarted { suite, .. } => {
                let id = self.suite(*suite);
                if let Some(data) = &mut self.node_mut(id).suite {
                    data.ran = true;
                    data.finished = false;
                    data.suite_time = None;
                }
                true
            }
            TestEvent::SuiteFinished {
                suite,
                summary,
                listed,
            } => {
                let id = self.suite(*suite);
                if let Some(data) = &mut self.node_mut(id).suite {
                    if *listed {
                        data.listed = true;
                    } else {
                        data.finished = true;
                        data.ran = true;
                        data.suite_time = summary.duration;
                    }
                }
                true
            }
            TestEvent::Discovered {
                suite,
                name,
                message,
                location,
                ..
            } => {
                let id = self.test(*suite, name);
                let test = self.node_mut(id).test.get_or_insert_with(TestData::default);
                test.stale = false;
                if location.is_some() {
                    test.location = location.clone();
                }
                if message.is_some() {
                    test.message = message.clone();
                }
                true
            }
            TestEvent::Started { suite, name } => {
                let id = self.test(*suite, name);
                let state = self.node(id).state;
                let prior = matches!(state, State::Passed | State::Failed | State::Ignored)
                    .then_some(state);
                if state != State::Running {
                    // Kept until the result: nextest may take the start back.
                    if let Some(test) = &mut self.node_mut(id).test {
                        test.prior = prior;
                        test.stale = false;
                        test.slow = false;
                    }
                    self.set_state(id, State::Running);
                }
                true
            }
            TestEvent::Finished {
                suite,
                name,
                outcome,
                duration,
                output,
                message,
            } => {
                let id = self.test(*suite, name);
                let state = match outcome {
                    Outcome::Passed => State::Passed,
                    Outcome::Failed => State::Failed,
                    Outcome::Ignored => State::Ignored,
                };
                // What the test said while it ran, where the result brings
                // no output of its own.
                let said = self.node_mut(id).test.as_mut().and_then(|test| {
                    (test.fresh && output.is_none()).then(|| std::mem::take(&mut test.output))
                });
                self.reset(id);
                self.set_state(id, state);
                let node = self.node_mut(id);
                node.duration = *duration;
                if let Some(test) = &mut node.test {
                    test.stale = false;
                    test.slow = false;
                    test.fresh = true;
                    if let Some(output) = output.clone().or(said) {
                        test.output = output;
                    }
                    if message.is_some() {
                        test.message = message.clone();
                    }
                }
                true
            }
            TestEvent::Output { suite, name, text } => {
                let id = self.test(*suite, name);
                if let Some(test) = &mut self.node_mut(id).test {
                    // Until now it showed the last run's.
                    if !std::mem::replace(&mut test.fresh, true) {
                        test.output.clear();
                    }
                    test.output.push_str(text);
                }
                true
            }
            TestEvent::Failure {
                suite,
                name,
                failure,
            } => {
                let id = self.test(*suite, name);
                if let Some(test) = &mut self.node_mut(id).test {
                    test.failure = Some(failure.clone());
                }
                true
            }
            TestEvent::Timeout { suite, name } => {
                let id = self.test(*suite, name);
                if let Some(test) = &mut self.node_mut(id).test {
                    test.slow = true;
                }
                true
            }
            TestEvent::Bench {
                suite,
                name,
                median,
                deviation,
                mib_per_second,
            } => {
                let id = self.test(*suite, name);
                self.set_state(id, State::Passed);
                if let Some(test) = &mut self.node_mut(id).test {
                    test.stale = false;
                    test.bench = Some(BenchResult {
                        median: *median,
                        deviation: *deviation,
                        mib_per_second: *mib_per_second,
                    });
                }
                true
            }
        }
    }

    /// What a test has from a run, cleared for the next.
    fn reset(&mut self, id: NodeId) {
        let node = self.node_mut(id);
        node.duration = None;
        if let Some(test) = &mut node.test {
            test.output.clear();
            test.bench = None;
            test.failure = None;
            test.slow = false;
            test.stale = false;
            // An ignored test's reason is all it has; a listing or the
            // result brings it again.
            test.message = None;
        }
    }

    fn set_state(&mut self, id: NodeId, state: State) {
        let old = self.node(id).state;
        if old == state {
            return;
        }
        self.node_mut(id).state = state;
        let mut at = Some(id);
        while let Some(id) = at {
            let node = self.node_mut(id);
            *node.counts.slot(old) -= 1;
            *node.counts.slot(state) += 1;
            if node.kind != NodeKind::Test {
                node.state = node.counts.state();
            }
            at = node.parent;
        }
    }

    /// Puts `id` among its parent's children (again), and the parent
    /// among its own.
    fn attach(&mut self, id: NodeId) {
        let Some(parent) = self.node(id).parent else {
            return;
        };
        self.node_mut(id).removed = false;
        if self.node(parent).children.contains(&id) {
            return;
        }
        let before = |tree: &TestTree, a: NodeId, b: NodeId| {
            let (a, b) = (tree.node(a), tree.node(b));
            let tests = (a.kind == NodeKind::Test, b.kind == NodeKind::Test);
            tests
                .0
                .cmp(&tests.1)
                .then_with(|| natural(&a.name, &b.name))
                == Ordering::Less
        };
        let ordered = matches!(self.node(id).kind, NodeKind::Group | NodeKind::Test);
        let at = if ordered {
            self.node(parent)
                .children
                .partition_point(|c| before(self, *c, id))
        } else {
            self.node(parent).children.len()
        };
        self.node_mut(parent).children.insert(at, id);
        if self.node(parent).removed {
            self.attach(parent);
        }
    }

    /// Takes a test out, and every node above that is left empty.
    fn remove(&mut self, id: NodeId) {
        let state = self.node(id).state;
        let mut at = self.node(id).parent;
        while let Some(up) = at {
            let node = self.node_mut(up);
            *node.counts.slot(state) -= 1;
            node.state = node.counts.state();
            at = node.parent;
        }
        let mut gone = id;
        loop {
            self.node_mut(gone).removed = true;
            let Some(parent) = self.node(gone).parent else {
                break;
            };
            self.node_mut(parent).children.retain(|c| *c != gone);
            if parent == self.root() || !self.node(parent).children.is_empty() {
                break;
            }
            gone = parent;
        }
        // A removed test counts nothing, wherever it comes back.
        let node = self.node_mut(id);
        node.counts = Counts::default();
    }

    fn group(&mut self, parent: NodeId, kind: NodeKind, name: &str) -> NodeId {
        let key = (parent, kind, name.to_string());
        let id = match self.groups.get(&key) {
            Some(id) => *id,
            None => {
                let id = NodeId(self.nodes.len() as u32);
                self.nodes.push(Node {
                    kind,
                    name: name.to_string(),
                    parent: Some(parent),
                    children: Vec::new(),
                    state: State::Passed,
                    counts: Counts::default(),
                    duration: None,
                    test: None,
                    suite: None,
                    removed: true,
                });
                self.groups.insert(key, id);
                id
            }
        };
        if self.node(id).removed {
            self.attach(id);
        }
        id
    }

    /// The node of a suite the run introduces, under the rows it names.
    fn suite_node(&mut self, info: &Suite) -> NodeId {
        let mut parent = self.root();
        for above in &info.above {
            parent = self.group(parent, NodeKind::Above, above);
        }
        let key = format!("{}:{}", info.kind, info.name);
        let id = self.group(parent, NodeKind::Suite, &key);
        let node = self.node_mut(id);
        node.name = info.label.clone();
        match &mut node.suite {
            Some(data) => {
                data.info = info.clone();
                data.announced = true;
            }
            None => {
                node.suite = Some(SuiteData {
                    info: info.clone(),
                    suite_time: None,
                    announced: true,
                    ran: false,
                    finished: false,
                    listed: false,
                })
            }
        }
        id
    }

    /// The node of the reader's suite `index`; one of no name for a
    /// number nobody introduced.
    fn suite(&mut self, index: usize) -> NodeId {
        if let Some(id) = self.suites.get(&index) {
            return *id;
        }
        let id = self.suite_node(&Suite::named("tests"));
        self.suites.insert(index, id);
        id
    }

    /// The node of a test of suite `index`, made (queued) when new.
    fn test(&mut self, index: usize, full_name: &str) -> NodeId {
        let suite = self.suite(index);
        let key = (suite, full_name.to_string());
        if let Some(id) = self.tests.get(&key).copied() {
            if self.node(id).removed {
                self.revive(id);
            }
            return id;
        }
        let path = (self.dialect.path)(full_name);
        let mut parent = suite;
        for group in &path.groups {
            parent = self.group(parent, NodeKind::Group, group);
        }
        let (leaf, location) = (path.leaf, path.location);
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(Node {
            kind: NodeKind::Test,
            name: leaf,
            parent: Some(parent),
            children: Vec::new(),
            state: State::Queued,
            counts: Counts::default(),
            duration: None,
            test: Some(TestData {
                full_name: full_name.to_string(),
                location,
                ..TestData::default()
            }),
            suite: None,
            removed: true,
        });
        self.tests.insert(key, id);
        self.revive(id);
        id
    }

    /// Puts a test (back) into the tree, queued.
    fn revive(&mut self, id: NodeId) {
        self.attach(id);
        self.node_mut(id).state = State::Queued;
        let mut at = Some(id);
        while let Some(up) = at {
            let node = self.node_mut(up);
            node.counts.queued += 1;
            if node.kind != NodeKind::Test {
                node.state = node.counts.state();
            }
            at = node.parent;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::command::{FailedTest, DIALECT};
    use crate::testing::event::{Binary, BinaryKind, Summary};

    fn binary(package: &str, name: &str, kind: BinaryKind) -> Binary {
        Binary {
            package: Some(package.into()),
            manifest_dir: None,
            name: name.into(),
            kind,
            executable: None,
        }
    }

    fn announce(tree: &mut TestTree, index: usize, package: &str, name: &str, kind: BinaryKind) {
        tree.apply(&TestEvent::Suite {
            suite: index,
            info: binary(package, name, kind).suite(),
        });
        tree.apply(&TestEvent::SuiteStarted {
            suite: index,
            test_count: 0,
        });
    }

    fn started(tree: &mut TestTree, binary: usize, name: &str) {
        tree.apply(&TestEvent::Started {
            suite: binary,
            name: name.into(),
        });
    }

    fn finished(tree: &mut TestTree, binary: usize, name: &str, outcome: Outcome) {
        tree.apply(&TestEvent::Finished {
            suite: binary,
            name: name.into(),
            outcome,
            duration: Some(Duration::from_millis(10)),
            output: Some(format!("output of {name}\n")),
            message: None,
        });
    }

    fn suite_end(tree: &mut TestTree, binary: usize) {
        tree.apply(&TestEvent::SuiteFinished {
            suite: binary,
            summary: Summary {
                duration: Some(Duration::from_millis(15)),
                ..Summary::default()
            },
            listed: false,
        });
    }

    /// The tree as indented rows: `name state`.
    fn rows(tree: &TestTree) -> Vec<String> {
        fn walk(tree: &TestTree, id: NodeId, depth: usize, out: &mut Vec<String>) {
            for child in tree.children(id) {
                let node = tree.node(*child);
                out.push(format!(
                    "{}{} {:?}",
                    "  ".repeat(depth),
                    node.name,
                    node.state
                ));
                walk(tree, *child, depth + 1, out);
            }
        }
        let mut out = Vec::new();
        walk(tree, tree.root(), 0, &mut out);
        out
    }

    fn first_run(tree: &mut TestTree) {
        tree.begin_run(Rerun::All);
        tree.apply(&TestEvent::BuildFinished { success: true });
        announce(tree, 0, "fx-a", "fx_a", BinaryKind::Lib);
        for name in ["tests::b", "tests::a", "tests::nested::inner", "top"] {
            started(tree, 0, name);
        }
        finished(tree, 0, "tests::a", Outcome::Passed);
        finished(tree, 0, "tests::b", Outcome::Failed);
        finished(tree, 0, "tests::nested::inner", Outcome::Ignored);
        finished(tree, 0, "top", Outcome::Passed);
        suite_end(tree, 0);
        announce(tree, 1, "fx-a", "fx_a", BinaryKind::Doc);
        finished(tree, 1, "a/src/lib.rs - m::add (line 7)", Outcome::Failed);
        finished(tree, 1, "a/src/lib.rs - (line 1)", Outcome::Passed);
        suite_end(tree, 1);
        announce(tree, 2, "fx-b", "integ", BinaryKind::Test);
        finished(tree, 2, "it", Outcome::Passed);
        suite_end(tree, 2);
        tree.finish_run(true);
    }

    #[test]
    fn events_build_the_tree() {
        let mut tree = TestTree::new(DIALECT);
        tree.begin_run(Rerun::All);
        announce(&mut tree, 0, "fx-a", "fx_a", BinaryKind::Lib);
        started(&mut tree, 0, "tests::b");
        started(&mut tree, 0, "tests::a");
        assert!(tree.is_running());
        assert_eq!(
            rows(&tree),
            [
                "fx-a Running",
                "  fx_a Running",
                "    tests Running",
                "      a Running",
                "      b Running"
            ]
        );
        finished(&mut tree, 0, "tests::a", Outcome::Passed);
        assert_eq!(tree.counts().running, 1);
        assert_eq!(tree.counts().passed, 1);
        tree.finish_run(true);

        let mut tree = TestTree::new(DIALECT);
        first_run(&mut tree);
        assert_eq!(
            rows(&tree),
            [
                "fx-a Failed",
                "  fx_a Failed",
                "    tests Failed",
                "      nested Ignored",
                "        inner Ignored",
                "      a Passed",
                "      b Failed",
                "    top Passed",
                "  fx_a (doc-tests) Failed",
                "    m Failed",
                "      add (line 7) Failed",
                "    (line 1) Passed",
                "fx-b Passed",
                "  integ Passed",
                "    it Passed",
            ]
        );
        let counts = tree.counts();
        assert_eq!(
            (counts.passed, counts.failed, counts.ignored, counts.total()),
            (4, 2, 1, 7)
        );
        assert_eq!(counts.done(), 7);
        assert!(!tree.is_running());
        // A binary's time is libtest's, a package's the sum, a module's
        // its tests'.
        let package = tree.children(tree.root())[0];
        let lib = tree.children(package)[0];
        let module = tree.children(lib)[0];
        assert_eq!(tree.duration(lib), Some(Duration::from_millis(15)));
        assert_eq!(tree.duration(package), Some(Duration::from_millis(30)));
        assert_eq!(tree.duration(module), Some(Duration::from_millis(30)));
        // A doctest stands where its name says.
        let doc = tree
            .tests()
            .into_iter()
            .find(|id| tree.node(*id).name == "add (line 7)")
            .unwrap();
        assert_eq!(
            tree.node(doc).test.as_ref().unwrap().location,
            Location::parse("a/src/lib.rs:7:1")
        );
        let failed: Vec<FailedTest> = tree.failed().iter().map(FailedTest::of).collect();
        assert_eq!(
            failed,
            [
                FailedTest {
                    package: Some("fx-a".into()),
                    binary: "fx_a".into(),
                    kind: BinaryKind::Lib,
                    name: "tests::b".into()
                },
                FailedTest {
                    package: Some("fx-a".into()),
                    binary: "fx_a".into(),
                    kind: BinaryKind::Doc,
                    name: "a/src/lib.rs - m::add (line 7)".into()
                },
            ]
        );
    }

    #[test]
    fn ids_and_keys_survive_a_rerun() {
        let mut tree = TestTree::new(DIALECT);
        first_run(&mut tree);
        let ids: Vec<(NodeId, String)> = (1..tree.nodes.len() as u32)
            .map(|i| (NodeId(i), tree.key(NodeId(i))))
            .collect();
        let before = rows(&tree);
        tree.begin_run(Rerun::All);
        assert_eq!(tree.counts().queued, 7);
        assert_eq!(tree.counts().total(), 7);
        // Nothing of the last run is left on a waiting test.
        let b = tree.find("a:fx-a\u{1f}s:lib:fx_a\u{1f}g:tests\u{1f}t:tests::b");
        let b = b.unwrap();
        assert_eq!(tree.node(b).state, State::Queued);
        assert_eq!(tree.node(b).test.as_ref().unwrap().output, "");
        assert_eq!(tree.node(b).duration, None);
        first_run(&mut tree);
        assert_eq!(rows(&tree), before);
        for (id, key) in &ids {
            assert_eq!(&tree.key(*id), key);
            assert_eq!(tree.find(key), Some(*id));
        }
        // The same keys in a tree built anew.
        let mut other = TestTree::new(DIALECT);
        first_run(&mut other);
        for (_, key) in &ids {
            assert!(other.find(key).is_some(), "{key}");
        }
    }

    #[test]
    fn a_test_that_is_gone_leaves_and_comes_back_as_itself() {
        let mut tree = TestTree::new(DIALECT);
        first_run(&mut tree);
        let inner = tree
            .find("a:fx-a\u{1f}s:lib:fx_a\u{1f}g:tests\u{1f}g:nested\u{1f}t:tests::nested::inner")
            .unwrap();
        let nested = tree.node(inner).parent.unwrap();
        // The second run has neither `nested::inner` nor the package fx-b.
        tree.begin_run(Rerun::All);
        tree.apply(&TestEvent::BuildFinished { success: true });
        announce(&mut tree, 0, "fx-a", "fx_a", BinaryKind::Lib);
        for name in ["tests::a", "tests::b", "top"] {
            finished(&mut tree, 0, name, Outcome::Passed);
        }
        suite_end(&mut tree, 0);
        announce(&mut tree, 1, "fx-a", "fx_a", BinaryKind::Doc);
        finished(&mut tree, 1, "a/src/lib.rs - (line 1)", Outcome::Passed);
        suite_end(&mut tree, 1);
        tree.finish_run(true);
        assert_eq!(
            rows(&tree),
            [
                "fx-a Passed",
                "  fx_a Passed",
                "    tests Passed",
                "      a Passed",
                "      b Passed",
                "    top Passed",
                "  fx_a (doc-tests) Passed",
                "    (line 1) Passed",
            ]
        );
        assert_eq!(tree.counts().total(), 4);
        assert_eq!(tree.counts().passed, 4);
        assert_eq!(tree.find(&tree.key(inner)), None);
        // It comes back with its id, and its module with its own.
        tree.begin_run(Rerun::All);
        announce(&mut tree, 0, "fx-a", "fx_a", BinaryKind::Lib);
        started(&mut tree, 0, "tests::nested::inner");
        assert_eq!(tree.find(&tree.key(inner)), Some(inner));
        assert_eq!(tree.node(inner).state, State::Running);
        assert!(tree
            .children(tree.node(nested).parent.unwrap())
            .contains(&nested));
        assert_eq!(tree.node(nested).counts.running, 1);
        assert_eq!(tree.counts().total(), 5);
    }

    #[test]
    fn a_stopped_run_stops_what_did_not_end() {
        let mut tree = TestTree::new(DIALECT);
        first_run(&mut tree);
        tree.begin_run(Rerun::All);
        tree.apply(&TestEvent::BuildFinished { success: true });
        announce(&mut tree, 0, "fx-a", "fx_a", BinaryKind::Lib);
        started(&mut tree, 0, "tests::a");
        finished(&mut tree, 0, "top", Outcome::Passed);
        // Killed here: `a` ran, `b` and `inner` waited in a binary that
        // did not end, the other binaries never started.
        tree.finish_run(false);
        let counts = tree.counts();
        assert_eq!((counts.passed, counts.stopped, counts.total()), (1, 6, 7));
        assert_eq!(tree.node(tree.root()).state, State::Stopped);

        // A build that fails runs nothing: nothing is thrown away.
        tree.begin_run(Rerun::All);
        tree.apply(&TestEvent::BuildFinished { success: false });
        tree.finish_run(true);
        assert_eq!(tree.counts().stopped, 7);
        assert_eq!(tree.build_ok(), Some(false));

        // A binary that crashes: its tests stop, the others' results stand.
        tree.begin_run(Rerun::All);
        tree.apply(&TestEvent::BuildFinished { success: true });
        announce(&mut tree, 0, "fx-a", "fx_a", BinaryKind::Lib);
        started(&mut tree, 0, "tests::a");
        announce(&mut tree, 2, "fx-b", "integ", BinaryKind::Test);
        finished(&mut tree, 2, "it", Outcome::Passed);
        suite_end(&mut tree, 2);
        tree.finish_run(true);
        let counts = tree.counts();
        // The doctests were never reached in a run that built everything:
        // cargo did not run them, so they are gone with their target.
        assert_eq!((counts.passed, counts.stopped, counts.total()), (1, 4, 5));
    }

    #[test]
    fn a_start_without_a_run_is_taken_back() {
        // cargo-nextest 0.9.136 reports "started" for tests it skips, and
        // the binary's end before its tests'.
        let mut tree = TestTree::new(DIALECT);
        first_run(&mut tree);
        let before = rows(&tree);
        tree.begin_run(Rerun::Partial);
        announce(&mut tree, 0, "fx-a", "fx_a", BinaryKind::Lib);
        suite_end(&mut tree, 0);
        started(&mut tree, 0, "tests::nested::inner");
        started(&mut tree, 0, "tests::b");
        started(&mut tree, 0, "tests::new");
        started(&mut tree, 0, "tests::a");
        finished(&mut tree, 0, "tests::a", Outcome::Passed);
        assert_eq!(tree.counts().running, 3);
        tree.finish_run(true);
        assert_eq!(rows(&tree), before);
        let b = tree.find("a:fx-a\u{1f}s:lib:fx_a\u{1f}g:tests\u{1f}t:tests::b");
        let b = tree.node(b.unwrap()).test.as_ref().unwrap();
        assert_eq!(b.output, "output of tests::b\n");
        // Stopped by hand, they are stopped like any other.
        tree.begin_run(Rerun::Partial);
        announce(&mut tree, 0, "fx-a", "fx_a", BinaryKind::Lib);
        suite_end(&mut tree, 0);
        started(&mut tree, 0, "tests::b");
        tree.finish_run(false);
        assert_eq!(tree.counts().stopped, 1);
    }

    #[test]
    fn rerunning_the_failed_leaves_the_others() {
        let mut tree = TestTree::new(DIALECT);
        first_run(&mut tree);
        tree.begin_run(Rerun::Failed);
        let counts = tree.counts();
        assert_eq!((counts.queued, counts.passed, counts.ignored), (2, 4, 1));
        tree.apply(&TestEvent::BuildFinished { success: true });
        // Every binary of the package runs, most with nothing to do.
        announce(&mut tree, 0, "fx-a", "fx_a", BinaryKind::Lib);
        finished(&mut tree, 0, "tests::b", Outcome::Passed);
        suite_end(&mut tree, 0);
        announce(&mut tree, 1, "fx-a", "fx_a", BinaryKind::Doc);
        // The doctest's file is rerun whole.
        finished(
            &mut tree,
            1,
            "a/src/lib.rs - m::add (line 7)",
            Outcome::Failed,
        );
        finished(&mut tree, 1, "a/src/lib.rs - (line 1)", Outcome::Passed);
        suite_end(&mut tree, 1);
        tree.finish_run(true);
        let counts = tree.counts();
        assert_eq!(
            (counts.passed, counts.failed, counts.ignored, counts.total()),
            (5, 1, 1, 7)
        );
        assert_eq!(tree.failed().len(), 1);
    }

    #[test]
    fn a_partial_run_touches_only_its_tests() {
        let mut tree = TestTree::new(DIALECT);
        first_run(&mut tree);
        let before = tree.counts();
        tree.begin_run(Rerun::Partial);
        assert_eq!(tree.counts(), before);
        tree.apply(&TestEvent::BuildFinished { success: true });
        announce(&mut tree, 0, "fx-a", "fx_a", BinaryKind::Lib);
        started(&mut tree, 0, "tests::b");
        finished(&mut tree, 0, "tests::b", Outcome::Passed);
        suite_end(&mut tree, 0);
        tree.finish_run(true);
        let counts = tree.counts();
        assert_eq!((counts.passed, counts.failed, counts.total()), (5, 1, 7));
    }

    #[test]
    fn a_listing_fills_the_tree_before_the_run() {
        let mut tree = TestTree::new(DIALECT);
        tree.begin_run(Rerun::All);
        tree.apply(&TestEvent::Suite {
            suite: 0,
            info: binary("fx-a", "fx_a", BinaryKind::Lib).suite(),
        });
        for (name, line) in [("tests::a", 3), ("tests::b", 4), ("tests::c", 5)] {
            tree.apply(&TestEvent::Discovered {
                suite: 0,
                name: name.into(),
                ignored: false,
                message: None,
                location: Some(Location {
                    path: "src/lib.rs".into(),
                    line,
                    column: 8,
                }),
            });
        }
        tree.apply(&TestEvent::SuiteFinished {
            suite: 0,
            summary: Summary::default(),
            listed: true,
        });
        assert_eq!(tree.counts().queued, 3);
        // Listing alone: they wait.
        tree.finish_run(true);
        assert_eq!(tree.counts().queued, 3);

        // The listing and the run as one: a listed test the run does not
        // reach is stopped, and a test from before that is not listed is
        // gone.
        tree.begin_run(Rerun::All);
        tree.apply(&TestEvent::Suite {
            suite: 0,
            info: binary("fx-a", "fx_a", BinaryKind::Lib).suite(),
        });
        for name in ["tests::a", "tests::b"] {
            tree.apply(&TestEvent::Discovered {
                suite: 0,
                name: name.into(),
                ignored: false,
                message: None,
                location: None,
            });
        }
        tree.apply(&TestEvent::SuiteFinished {
            suite: 0,
            summary: Summary::default(),
            listed: true,
        });
        announce(&mut tree, 0, "fx-a", "fx_a", BinaryKind::Lib);
        finished(&mut tree, 0, "tests::a", Outcome::Passed);
        tree.finish_run(true);
        assert_eq!(
            rows(&tree),
            [
                "fx-a Stopped",
                "  fx_a Stopped",
                "    tests Stopped",
                "      a Passed",
                "      b Stopped"
            ]
        );
        // The place a listing gave stays through runs.
        let a = tree.tests()[0];
        assert_eq!(
            tree.node(a)
                .test
                .as_ref()
                .unwrap()
                .location
                .as_ref()
                .unwrap()
                .line,
            3
        );
    }

    #[test]
    fn a_failed_test_tells_why_and_where() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/src")).unwrap();
        std::fs::write(dir.path().join("a/src/lib.rs"), "").unwrap();
        let mut tree = TestTree::new(DIALECT);
        tree.begin_run(Rerun::All);
        tree.apply(&TestEvent::Suite {
            suite: 0,
            info: Binary {
                manifest_dir: Some(dir.path().join("a")),
                ..binary("fx-a", "fx_a", BinaryKind::Lib)
            }
            .suite(),
        });
        tree.apply(&TestEvent::Discovered {
            suite: 0,
            name: "t".into(),
            ignored: false,
            message: None,
            location: Location::parse("a/src/lib.rs:3:8"),
        });
        let t = tree.tests()[0];
        let file = dir.path().join("a/src/lib.rs");
        assert_eq!(tree.jump(t), Some((file.clone(), 3, 8)));
        assert_eq!(tree.failure(t), None);
        tree.apply(&TestEvent::Finished {
            suite: 0,
            name: "t".into(),
            outcome: Outcome::Failed,
            duration: None,
            output: Some(
                "\nthread 't' (1) panicked at a/src/lib.rs:19:29:\nassertion `left == right` failed\n  left: 3\n right: 4\n".into(),
            ),
            message: None,
        });
        tree.finish_run(true);
        let failure = tree.failure(t).unwrap();
        let comparison = failure.comparison.unwrap();
        assert_eq!(
            (comparison.left.as_str(), comparison.right.as_str()),
            ("3", "4")
        );
        assert_eq!(tree.jump(t), Some((file, 19, 29)));
    }

    #[test]
    fn output_of_the_text_format_and_benches_land_on_their_tests() {
        let mut tree = TestTree::new(DIALECT);
        tree.begin_run(Rerun::All);
        announce(&mut tree, 0, "bn", "bn", BinaryKind::Lib);
        tree.apply(&TestEvent::Finished {
            suite: 0,
            name: "t".into(),
            outcome: Outcome::Failed,
            duration: None,
            output: None,
            message: None,
        });
        tree.apply(&TestEvent::Output {
            suite: 0,
            name: "t".into(),
            text: "boom\n".into(),
        });
        tree.apply(&TestEvent::Started {
            suite: 0,
            name: "slow".into(),
        });
        tree.apply(&TestEvent::Timeout {
            suite: 0,
            name: "slow".into(),
        });
        tree.apply(&TestEvent::Bench {
            suite: 0,
            name: "sums".into(),
            median: 0.25,
            deviation: 0.0,
            mib_per_second: None,
        });
        let by_name = |tree: &TestTree, name: &str| {
            let id = tree
                .tests()
                .into_iter()
                .find(|id| tree.node(*id).name == name)
                .unwrap();
            tree.node(id).clone()
        };
        assert_eq!(by_name(&tree, "t").test.unwrap().output, "boom\n");
        assert!(by_name(&tree, "slow").test.unwrap().slow);
        let sums = by_name(&tree, "sums");
        assert_eq!(sums.state, State::Passed);
        assert_eq!(sums.test.unwrap().bench.unwrap().median, 0.25);
        assert!(!tree.unreadable());
        tree.apply(&TestEvent::Unreadable);
        assert!(tree.unreadable());
    }
}
