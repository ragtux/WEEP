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
//! M12: what the tools draw is no longer cargo's shape. [`build`] is what
//! the build tool's tool and the Coverage tool ask of any build tool (a
//! tree of nodes with what each starts and its check boxes, a coverage
//! run as per-line hits), [`project`] cargo's side of it, and
//! [`BuildTool`] the row a build tool is found by.
//!
//! Every process goes through [`command::CargoCommand`] and, where the app
//! must not wait, [`job::Job`] (a worker thread that answers through a
//! channel and wakes its owner, as `weep-run`'s `Run` does).

pub mod build;
pub mod command;
pub mod coverage;
pub mod features;
pub mod job;
pub mod messages;
pub mod metadata;
pub mod project;
pub mod runner_cover;

pub use command::CargoCommand;
pub use job::Job;

use std::path::Path;

/// A build tool, by the name the language table gives it
/// (`weep_lang::Language::build_tool`): what the build tool's tool, a run
/// tab and the Coverage tool ask of one. What it reads is a
/// [`build::Project`], the same shape for every build tool.
#[derive(Clone, Copy, Debug)]
pub struct BuildTool {
    /// The table's name for it.
    pub id: &'static str,
    /// What the tool says and shows for it.
    pub words: build::Words,
    /// The project of the manifest in a folder. Blocking.
    pub load: fn(&Path) -> build::Loaded,
    /// A build's arguments with the tool's machine-read messages asked
    /// for, where the arguments start a build and ask for no format of
    /// their own: a run tab reads the compiler's fixes from them.
    pub with_messages: fn(&[String]) -> Option<Vec<String>>,
    /// How it runs tests under coverage, when it can.
    pub coverage: Option<build::Coverer>,
    /// What in its manifest's own text starts something, for the gutter's
    /// run icons (a `package.json`'s scripts); `None` where a manifest
    /// names nothing to run (cargo's targets are the tool's rows and the
    /// language server's runnables).
    pub places: Option<build::Places>,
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
    words: project::WORDS,
    load: project::load,
    with_messages: messages::with_json_messages,
    coverage: Some(project::COVERER),
    places: None,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_tool_is_found_by_the_tables_name() {
        let cargo = build_tool("cargo").unwrap();
        assert_eq!(cargo.id, "cargo");
        assert_eq!(cargo.words.name, "Cargo");
        assert!(build_tool("npm").is_none());
        let args =
            |words: &[&str]| -> Vec<String> { words.iter().map(|w| w.to_string()).collect() };
        // A build asks for JSON messages; a line with its own format does not.
        assert!((cargo.with_messages)(&args(&["build"])).is_some());
        let coverage = cargo.coverage.unwrap();
        assert_eq!(coverage.all.0, "cargo test --workspace");
        for t in build_tools() {
            assert_eq!(build_tool(t.id).map(|x| x.id), Some(t.id));
        }
    }

    /// The second user of the shape (`build::scripts`, tests only): a
    /// build tool with no messages and no coverage is a row like cargo's.
    #[test]
    fn a_build_tool_without_coverage_is_a_row_too() {
        let scripts = BuildTool {
            id: "scripts",
            words: build::scripts::WORDS,
            load: build::scripts::load,
            with_messages: |_| None,
            coverage: None,
            places: None,
        };
        assert!(scripts.coverage.is_none());
        assert!((scripts.load)(Path::new("/nonexistent")).is_err());
        assert_eq!(scripts.words.units, "Projects");
    }
}
