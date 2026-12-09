//! What the Tests tool asks of a test runner, whatever the language (M12):
//! the seam every runner is behind. A runner is found by the name the
//! language table gives a `run.json` type (`weep_lang`), and hands back
//! only these shapes:
//!
//! - [`Runner`]: is this command a test run, the command the tool starts
//!   for it, what the machine offers ([`Prepared`]), the [`Plan`], the
//!   configuration that debugs one test.
//! - [`Plan`]: what to start, the [`Reader`] of its lines, how its tests
//!   read ([`Dialect`]), and the runs that follow from it: the failed
//!   tests alone, the same in another form, a listing.
//! - [`Reader`]: the run's lines as [`super::TestEvent`]s.
//! - [`Dialect`]: a test's name in parts for the tree's rows, why a
//!   failed test failed, what the two sides of a comparison are called.
//!
//! libtest's ([`super::command`], [`super::event`]) was the first; the
//! tests' line protocol (`lines.rs`) keeps the seam honest; the web
//! pack's four ([`super::web`]: Vitest, Jest, Mocha and Node's own) hang
//! on the `vitest`, `jest`, `mocha` and `node` rows.

use super::event::{Stream, Suite, TestEvent};
use super::failure::{Comparison, Failure, Location};
use super::tree::TestTree;
use crate::config::{Command, RunConfig};
use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A test's name in parts, for its row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestPath {
    /// The rows between the suite's and the test's, outermost first
    /// (modules, `describe` blocks, a parent test).
    pub groups: Vec<String>,
    /// What the test's own row shows.
    pub leaf: String,
    /// Where the test stands, when its name says.
    pub location: Option<Location>,
}

impl TestPath {
    /// A name that is its own row, right under its suite.
    pub fn plain(name: &str) -> TestPath {
        TestPath {
            groups: Vec::new(),
            leaf: name.to_string(),
            location: None,
        }
    }

    /// A name split at `separator`: the last part is the test's.
    pub fn split(name: &str, separator: &str) -> TestPath {
        let mut groups: Vec<String> = name.split(separator).map(str::to_string).collect();
        let leaf = groups.pop().unwrap_or_default();
        TestPath {
            groups,
            leaf,
            location: None,
        }
    }
}

/// How a runner's tests read.
#[derive(Clone, Copy, Debug)]
pub struct Dialect {
    /// A test's name (the one its events carry and its filters take) in
    /// parts.
    pub path: fn(&str) -> TestPath,
    /// Why a failed test failed, from its output and the result's note:
    /// the place, the message, the two values of a comparison.
    pub failure: fn(&str, Option<&str>) -> Option<Failure>,
    /// The two sides of a comparison as a diff shows them.
    pub texts: fn(&Comparison) -> (String, String),
    /// What the two sides are called (`left` and `right`, `expected` and
    /// `actual`).
    pub sides: (&'static str, &'static str),
    /// The unit of a benchmark's numbers (`ns/iter`).
    pub bench_unit: &'static str,
}

impl Dialect {
    /// Names as they are, failures without a place, a comparison's sides
    /// as given.
    pub const PLAIN: Dialect = Dialect {
        path: TestPath::plain,
        failure: |_, _| None,
        texts: |c| (c.left.clone(), c.right.clone()),
        sides: ("left", "right"),
        bench_unit: "ns/iter",
    };
}

/// A test of the tree as a plan takes it: for the rerun of the failed
/// ones, for a debug session of one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestId {
    pub suite: Suite,
    /// The name its events carried.
    pub name: String,
}

/// What the machine offers a runner's runs ([`Runner::setup`]), kept by
/// the app from one run to the next. Each runner's own: only the runner
/// that made it reads it.
#[derive(Clone)]
pub struct Prepared(Arc<dyn Any + Send + Sync>);

impl Prepared {
    pub fn new<T: Any + Send + Sync>(value: T) -> Prepared {
        Prepared(Arc::new(value))
    }

    /// For a runner that needs nothing of the machine.
    pub fn nothing() -> Prepared {
        Prepared::new(())
    }

    pub fn get<T: Any>(&self) -> Option<&T> {
        self.0.downcast_ref()
    }
}

impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Prepared")
    }
}

/// A test, or a group of tests, as a source file's syntax tree shows it
/// (`describe` and `it` calls): what a run icon in the gutter stands for,
/// where no language server names the file's tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceTest {
    /// A group of tests (`describe`), not one test.
    pub group: bool,
    /// Its titles, outermost first; the last is its own.
    pub titles: Vec<SourceTitle>,
}

/// One title of a [`SourceTest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceTitle {
    /// As written in the source.
    pub text: String,
    /// A regular expression for the titles it has when run, where the
    /// source does not say them all (a template's values, a table's rows).
    pub pattern: Option<String>,
}

impl SourceTitle {
    /// A title that is the text written.
    pub fn exact(text: &str) -> SourceTitle {
        SourceTitle {
            text: text.to_string(),
            pattern: None,
        }
    }
}

/// The file a [`SourceTest`] was found in.
#[derive(Clone, Copy, Debug)]
pub struct SourceFile<'a> {
    pub path: &'a Path,
    /// The workspace's root.
    pub root: &'a Path,
    /// What the file imports (module names), which may name its runner.
    pub imports: &'a [String],
}

/// Reads the lines of one run.
pub trait Reader {
    /// The events of one line (without its newline).
    fn feed(&mut self, stream: Stream, line: &str) -> Vec<TestEvent>;
    /// The process ended: what was still waiting.
    fn finish(&mut self) -> Vec<TestEvent>;
}

/// A test run: the command to start and how to read it.
pub trait Plan: std::fmt::Debug {
    /// What to start ([`crate::Run::spawn`]).
    fn command(&self) -> &Command;
    /// The configuration's own command the plan was made from: what the
    /// console names.
    fn source(&self) -> &Command;
    /// A reader for this run's output.
    fn reader(&self) -> Box<dyn Reader>;
    /// How its tests read; the same for every plan of a runner.
    fn dialect(&self) -> Dialect;
    /// Whether a run of this plan can be followed by one of its failed
    /// tests alone.
    fn reruns_failed(&self) -> bool;
    /// The run of only `failed` ([`TestTree::failed`]); `None` without
    /// any, or where the runner cannot choose them.
    fn rerun_failed(&self, failed: &[TestId]) -> Option<Box<dyn Plan>>;
    /// The same run in another form, with what to tell, when this one's
    /// results could not be read as `tree` has them
    /// ([`TestTree::unreadable`]).
    fn fallback(&self, tree: &TestTree) -> Option<(Box<dyn Plan>, String)>;
    /// The run that names this plan's tests without running them, each
    /// with its place in the source; `None` where the runner has none. It
    /// is started after a whole run whose build succeeded
    /// ([`TestEvent::BuildFinished`]).
    fn list(&self) -> Option<Box<dyn Plan>>;
    /// A copy.
    fn boxed(&self) -> Box<dyn Plan>;
}

/// A test runner, by the name the language table gives a `run.json` type
/// (`weep_lang::Language::test_runners`): what the Tests tool asks of
/// one, whatever the language.
#[derive(Clone, Copy, Debug)]
pub struct Runner {
    /// The table's name for it.
    pub id: &'static str,
    /// Whether a configuration's resolved command runs tests in a way the
    /// Tests tool follows.
    pub is_test: fn(&Command) -> bool,
    /// The values of `weep.tests.runner` it knows, each with the words a
    /// list shows for it; the first is what it does without the setting.
    pub variants: &'static [(&'static str, &'static str)],
    /// The command the tool runs for a configuration's own: the tests'
    /// output left to the tool, and the variant `weep.tests.runner` names
    /// (the setting's value, if any) where the runner has it and it can
    /// run the command.
    pub prepare: fn(&Command, Option<&str>) -> Command,
    /// What the machine offers a run, asked once a window at the first
    /// one: WEEP's cache folder, the program WEEP itself is, and the
    /// command about to run. May start a process.
    pub setup: fn(Option<&Path>, Option<&Path>, &Command) -> Prepared,
    /// Whether the runner can run chosen tests alone at all: one that
    /// cannot is offered no Rerun Failed (the IDEs' trees have the button
    /// only for runners that filter). A plan of one that can may still
    /// refuse ([`Plan::reruns_failed`]: a run of benches).
    pub reruns_failed: bool,
    /// The plan for a prepared command; `None` when it runs no tests.
    pub plan: fn(&Command, &Prepared) -> Option<Box<dyn Plan>>,
    /// The configuration that debugs one test of the run whose own
    /// command is the given one; `None` where nothing is left to launch.
    pub debug_one: fn(&Command, &TestId) -> Option<RunConfig>,
    /// Whether the tests the syntax tree finds in a source file are this
    /// runner's, and then the folder of the file's project. Reads the
    /// project's files (its manifest, the runner's configuration) and
    /// starts nothing; asked when a file opens or is saved, not at every
    /// edit. `None` also where the runner leaves the gutter to a
    /// language server.
    pub claims_source: fn(&SourceFile) -> Option<PathBuf>,
    /// The configurations that run tests found in a source file this
    /// runner claimed, in the project folder it gave: one for each of
    /// them in order (`None`: not run by itself). Reads nothing.
    pub from_source: fn(&SourceFile, &Path, &[SourceTest]) -> Vec<Option<RunConfig>>,
}

/// Every test runner WEEP knows.
pub fn runners() -> &'static [Runner] {
    use super::web::{JEST, MOCHA, NODE_TEST, VITEST};
    #[cfg(not(test))]
    static RUNNERS: [Runner; 5] = [super::command::LIBTEST, VITEST, JEST, MOCHA, NODE_TEST];
    #[cfg(test)]
    static RUNNERS: [Runner; 6] = [
        super::command::LIBTEST,
        super::lines::LINES,
        VITEST,
        JEST,
        MOCHA,
        NODE_TEST,
    ];
    &RUNNERS
}

/// The runner with this name.
pub fn runner(id: &str) -> Option<&'static Runner> {
    runners().iter().find(|r| r.id == id)
}
