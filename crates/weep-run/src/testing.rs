//! Test runs, free of gpui: what the Tests tool is made of (M9).
//!
//! - [`TestPlan`] ([`command`]): from a configuration's resolved
//!   [`crate::Command`] that runs tests (`cargo test`, `cargo bench`,
//!   `cargo nextest run`; a `cargo` row, or what a gutter icon generates),
//!   the command to start so that results come in a form a program reads,
//!   the listing of its tests, and the rerun of the failed ones.
//! - [`Parser`] ([`event`]): the run's output, line by line, as
//!   [`TestEvent`]s: cargo's build messages, libtest's JSON or text from
//!   one binary after another, nextest's JSON, doctests, benches.
//! - [`TestTree`] ([`tree`]): package, binary, module path, test; states,
//!   counts, times, output; the same node ids through every rerun.
//! - [`failure`]: a failed test's panic place and, for `assert_eq!` and
//!   its kin, the two values (`run/test/show-comparison-failure`).
//! - [`Runner`] ([`command`]): what the Tests tool asks of a test runner,
//!   found by the name a language's row gives it (`weep_lang`, M11);
//!   [`LIBTEST`] is Rust's and the only one.
//!
//! A run, as the app does it:
//!
//! ```no_run
//! # use weep_run::testing::*;
//! # use weep_run::{Command, Event, Run};
//! # fn run(command: Command, helper_dir: &std::path::Path, tree: &mut TestTree) -> Option<()> {
//! let setup = Setup {
//!     helper: install_helper(helper_dir).ok(),
//!     triple: host_triple(&command),
//! };
//! let plan = TestPlan::new(&command, &setup)?;
//! let mut parser = plan.parser();
//! let mut run = Run::spawn(&plan.command, || {}).ok()?;
//! tree.begin_run(Rerun::All);
//! while !run.exited() {
//!     for event in run.poll() {
//!         let events = match event {
//!             Event::Line(line) => parser.feed(Stream::Stdout, &line),
//!             Event::Stderr(line) => parser.feed(Stream::Stderr, &line),
//!             Event::Exited(_) => parser.finish(),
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
pub mod tree;

#[cfg(test)]
mod tests;

pub use command::{
    captured, helper_main, host_triple, install_helper, is_test, runner, runners, to_nextest,
    Reporting, Runner, Setup, TestPlan, Tool, LIBTEST,
};
pub use event::{Binary, BinaryKind, Outcome, Parser, Stream, Summary, TestEvent};
pub use failure::{Assertion, Comparison, Failure, Location, Panic};
pub use tree::{
    BenchResult, BinaryData, Counts, FailedTest, Node, NodeId, NodeKind, Rerun, State, TestData,
    TestTree,
};
