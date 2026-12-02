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
