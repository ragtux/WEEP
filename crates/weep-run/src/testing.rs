//! Test runs, free of gpui: what the Tests tool is made of (M9), in a
//! shape every runner's (M12).
//!
//! The common part, which the tool and the workspace use and nothing else:
//!
//! - [`Runner`] ([`runner`]): what the Tests tool asks of a test runner,
//!   found by the name the language table gives a `run.json` type
//!   (`weep_lang`): is this command a test run, the command the tool
//!   starts for it, what the machine offers ([`Prepared`]), the [`Plan`].
//! - [`Plan`]: the command to start so that results come in a form a
//!   program reads, the [`Reader`] of its lines, how its tests read
//!   ([`Dialect`]), the listing of its tests, the rerun of the failed
//!   ones, the same run in another form.
//! - [`TestEvent`] and [`Suite`] ([`event`]): what a reader makes of the
//!   run's output, line by line.
//! - [`TestTree`] ([`tree`]): the rows above a suite, the suite, the
//!   groups a test's name gives, the test; states, counts, times, output;
//!   the same node ids through every rerun.
//! - [`Failure`], [`Comparison`], [`Location`] ([`failure`]): why a failed
//!   test failed, as the runner's dialect reads its output
//!   (`run/test/show-comparison-failure`).
//!
//! libtest's part, Rust's runner [`LIBTEST`]:
//!
//! - [`TestPlan`] ([`command`]): `cargo test`, `cargo bench` and `cargo
//!   nextest run` (a `cargo` row, or what a gutter icon generates), with
//!   WEEP's helper ([`Setup`]) for libtest's JSON on a stable toolchain.
//! - [`Parser`] ([`event`]): cargo's build messages, libtest's JSON or
//!   text from one [`Binary`] after another, nextest's JSON, doctests,
//!   benches.
//! - [`failure`]'s functions: a panic's place and, for `assert_eq!` and
//!   its kin, the two values.
//!
//! A second runner lives in the tests (`lines.rs`: a line protocol a
//! shell script speaks), so that the common part has two users.
//!
//! A run, as the app does it:
//!
//! ```no_run
//! # use weep_run::testing::*;
//! # use weep_run::{Command, Event, Run};
//! # fn run(runner: &Runner, command: Command, cache: &std::path::Path) -> Option<()> {
//! let command = (runner.prepare)(&command, None);
//! let prepared = (runner.setup)(Some(cache), None, &command);
//! let plan = (runner.plan)(&command, &prepared)?;
//! let mut tree = TestTree::new(plan.dialect());
//! let mut reader = plan.reader();
//! let mut run = Run::spawn(plan.command(), || {}).ok()?;
//! tree.begin_run(Rerun::All);
//! while !run.exited() {
//!     for event in run.poll() {
//!         let events = match event {
//!             Event::Line(line) => reader.feed(Stream::Stdout, &line),
//!             Event::Stderr(line) => reader.feed(Stream::Stderr, &line),
//!             Event::Exited(_) => reader.finish(),
//!         };
//!         for event in &events {
//!             tree.apply(event);
//!         }
//!     }
//! }
//! tree.finish_run(true);
//! let again = plan.rerun_failed(&tree.failed());
//! # Some(()) }
//! ```

pub mod command;
pub mod event;
pub mod failure;
pub mod runner;
pub mod tree;
pub mod web;

#[cfg(test)]
mod lines;
#[cfg(test)]
mod tests;

pub use command::{
    captured, helper_main, host_triple, install_helper, is_test, to_nextest, FailedTest, Reporting,
    Setup, TestPlan, Tool, LIBTEST,
};
pub use event::{Binary, BinaryKind, Outcome, Parser, Stream, Suite, Summary, TestEvent};
pub use failure::{Assertion, Comparison, Failure, Location, Panic};
pub use runner::{
    runner, runners, Dialect, Plan, Prepared, Reader, Runner, SourceFile, SourceTest, SourceTitle,
    TestId, TestPath,
};
pub use tree::{
    BenchResult, Counts, Node, NodeId, NodeKind, Rerun, State, SuiteData, TestData, TestTree,
};
