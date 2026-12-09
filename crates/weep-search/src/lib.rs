//! Searching a workspace, kept free of gpui so it can be tested on its own.
//!
//! - [`fuzzy`]: the matcher behind the Goto panel's lists (files, symbols,
//!   actions, tools): a subsequence match scored the way Fleet's Goto ranks
//!   its rows, as far as the probes can tell (`docs/fleet-probe.md`, batch 6).
//! - [`files`]: the workspace's file list for `goto/file`, walked with the
//!   `ignore` crate so `.gitignore` and `files.exclude` apply as in Fleet.
//! - [`grep`]: `find-in-path` and `replace-in-path` over the same walk, with
//!   the Search tool's toggles (match case, words, regex), its file mask and
//!   path scope, and its result limit (Fleet stores 100).
//! - [`tool`]: what the Search tool shows of the results: Fleet's counter
//!   words, a row per match (grouped by folder on request), the part of a
//!   long line a row shows, and the query history behind Alt+Up.
//! - [`everywhere`] (M12): the kinds Goto lacked against the IDEs' Search
//!   Everywhere (run configurations, branches, commits, snapshots,
//!   snippets): their matching, the groups' order and the bounds.
//! - [`position`]: a path's `:line:column` ending (Goto's query, the
//!   terminal's links).
//! - [`todo`] (M12): the TODO tool's scan on the same walk, its patterns
//!   and the comment test, in the Search tool's result shape.
//! - [`watch`]: the folders the index walked and the Files tool shows,
//!   looked at on the disk poll, so files another program creates, deletes
//!   or renames show in the tree and in Goto.

pub mod everywhere;
pub mod files;
pub mod fuzzy;
pub mod grep;
pub mod position;
pub mod todo;
pub mod tool;
pub mod watch;

pub use files::FileIndex;
pub use fuzzy::{fuzzy_match, FuzzyMatch};
pub use grep::{match_chars, scope_text, FileMatches, GrepOptions, GrepQuery, LineMatch, Results};
pub use tool::{counter, match_window, result_rows, QueryHistory, ResultRow, Widen};
