//! Formatting beside the language servers (the web pack's step 2,
//! `docs/web/format.md`), without gpui. The tools are rows of
//! `weep_lang::formatters`; this crate does what the app asks of them:
//!
//! - [`find`]: a project's own copy of a tool (the package its
//!   `package.json` lists, installed in a `node_modules` at or above it),
//!   the program the user names, or one on `PATH`, and Fleet's glob of the
//!   files a tool runs on ([`Glob`]).
//! - [`run`]: a tool's command line on unsaved text through standard input,
//!   on a worker thread answered through [`Running::poll`], with a timeout
//!   and a cancel that kills it, its errors read into one [`Failure`].
//! - [`edit`]: a tool's output as the smallest edits of the open text, so
//!   carets, folds and marks outside what changed stay where they were.
//! - [`plan`]: which steps a reformat takes for a file and in what order,
//!   and [`Notices`], which keeps a failure from being said on every save.
//!
//! No language's name is in it: what a tool is, is its row.

pub mod edit;
pub mod find;
pub mod plan;
pub mod run;

pub use edit::{minimal_edits, tool_text};
pub use find::{find, node_runtime, present, Found, Glob, Lookup};
pub use plan::{plan, Notices, Step};
pub use run::{start, Cancel, Failure, FailureKind, Outcome, Request, Running};

#[cfg(test)]
mod real;
