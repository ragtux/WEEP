//! WEEP's cargo model, free of gpui (M9): what the Cargo tool, the build
//! output and the coverage table show, and the commands behind them.
//!
//! - [`metadata`]: `cargo metadata` as a workspace of member packages, their
//!   targets, features and direct dependencies, loaded on a worker thread;
//!   the cargo arguments a target row runs.
//! - [`features`]: the features chosen per package, what each enables, the
//!   rules of a checkbox, and the translation to rust-analyzer's
//!   `rust-analyzer.cargo.features` and `rust-analyzer.cargo.noDefaultFeatures`.
//! - [`messages`]: cargo's JSON messages (`--message-format=json` and
//!   `json-diagnostic-rendered-ansi`): diagnostics with spans, children and
//!   the compiler's suggested replacements as char-range fixes.
//! - [`coverage`]: the commands of a coverage run (`cargo llvm-cov`, or
//!   `-C instrument-coverage` with `llvm-profdata` and `llvm-cov`), the tools
//!   found, and lcov as per-line hits with per-file and total percentages.
//!
//! Every process goes through [`command::CargoCommand`] and, where the app
//! must not wait, [`job::Job`] (a worker thread that answers through a
//! channel and wakes its owner, as `weep-run`'s `Run` does).

pub mod command;
pub mod coverage;
pub mod features;
pub mod job;
pub mod messages;
pub mod metadata;

pub use command::CargoCommand;
pub use job::Job;

use std::path::Path;

/// A build tool, by the name the language table gives it
/// (`weep_lang::Language::build_tool`): what the build tool's tool, a run
/// tab and the Coverage tool ask of one. The workspace it reads
/// ([`metadata::Workspace`]: packages, their targets and features, the run
/// of a target) is cargo's own shape until a second build tool says what
/// of it is common.
#[derive(Clone, Copy, Debug)]
pub struct BuildTool {
    /// The table's name for it.
    pub id: &'static str,
    /// The workspace's packages from the manifests under a folder. Blocking.
    pub load: fn(&Path) -> Result<metadata::Workspace, String>,
    /// A build's arguments with the tool's machine-read messages asked
    /// for, where the arguments start a build and ask for no format of
    /// their own: a run tab reads the compiler's fixes from them.
    pub with_messages: fn(&[String]) -> Option<Vec<String>>,
    /// What a coverage run passes on from a test configuration's
    /// arguments; `None` when they run no tests.
    pub coverage_args: fn(&[String]) -> Option<Vec<String>>,
    /// A coverage run of everything: what the tool calls it, and its
    /// arguments.
    pub coverage_all: (&'static str, &'static [&'static str]),
    /// Runs the tests under coverage in a workspace root, building in its
    /// target directory. Blocking.
    pub coverage: fn(&Path, &Path, &[String]) -> Result<coverage::Outcome, coverage::CoverageError>,
}

/// Every build tool WEEP knows.
pub fn build_tools() -> &'static [BuildTool] {
    static TOOLS: [BuildTool; 1] = [CARGO];
    &TOOLS
}

/// The build tool with this name.
pub fn build_tool(id: &str) -> Option<&'static BuildTool> {
    build_tools().iter().find(|t| t.id == id)
}

/// Rust's.
pub const CARGO: BuildTool = BuildTool {
    id: "cargo",
    load: metadata::load_blocking,
    with_messages: messages::with_json_messages,
    coverage_args: coverage::test_args,
    coverage_all: ("cargo test --workspace", &["--workspace"]),
    coverage: cover,
};

/// [`BuildTool::coverage`]: by the route the machine's tools offer
/// ([`coverage::detect`]), with the toolchain chosen for the root (M10).
fn cover(
    root: &Path,
    target_directory: &Path,
    args: &[String],
) -> Result<coverage::Outcome, coverage::CoverageError> {
    let tools = coverage::detect(&coverage::Lookup::for_dir(root));
    coverage::run_blocking(&tools, root, target_directory, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_tool_is_found_by_the_tables_name() {
        let cargo = build_tool("cargo").unwrap();
        assert_eq!(cargo.id, "cargo");
        assert!(build_tool("npm").is_none());
        let args =
            |words: &[&str]| -> Vec<String> { words.iter().map(|w| w.to_string()).collect() };
        // A build asks for JSON messages; a line with its own format does not.
        assert!((cargo.with_messages)(&args(&["build"])).is_some());
        assert_eq!(
            (cargo.coverage_args)(&args(&["test", "-p", "x"])),
            Some(args(&["-p", "x"]))
        );
        assert_eq!((cargo.coverage_args)(&args(&["run"])), None);
        assert_eq!(cargo.coverage_all.0, "cargo test --workspace");
        for t in build_tools() {
            assert_eq!(build_tool(t.id).map(|x| x.id), Some(t.id));
        }
    }
}
