//! The steps of a reformat, in order, as plain data: the app asks what
//! each tool would do for the file and gets the list to run. The same list
//! runs for `reformat-code` and, with Fleet's `editor.formatOnSave`, before
//! a save: in Fleet the tools' modes are "On reformat", and the save
//! reformats.
//!
//! The order is WebStorm's for its actions on save: the reformat, then
//! Stylelint's fix, ESLint's, Prettier. The reformat is the language
//! server's formatter, unless a tool that stands in for it runs on the
//! file (Prettier where the project has it, the owner's decision 5): then
//! that tool is the reformat, at its own place, last, so what the linters
//! fixed is formatted too.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use weep_lang::formatters::{Formatter, FORMATTERS};

/// One step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The language server's formatting (the first server on the file
    /// that provides it).
    Server,
    /// A tool's row.
    Tool(&'static Formatter),
}

/// The steps for a file. `runs` says whether a tool's row runs on it (its
/// mode, its glob, and the project having it: the app's to decide);
/// `server` whether a server on the file formats. With `range` (a
/// selection) only the reformat runs: on the range where the tool takes
/// one, else on the whole file, and no linter's fix.
pub fn plan(runs: impl Fn(&Formatter) -> bool, server: bool, range: bool) -> Vec<Step> {
    let tools: Vec<&'static Formatter> = FORMATTERS.iter().filter(|f| runs(f)).collect();
    let stands_in = tools.iter().any(|f| f.reformats);
    let mut steps = Vec::new();
    if server && !stands_in {
        steps.push(Step::Server);
    }
    for tool in tools {
        if range && !tool.reformats {
            continue;
        }
        steps.push(Step::Tool(tool));
    }
    steps
}

/// What has been said, so that a failure is not said on every save: a
/// tool's failure on a file once, until it succeeds there again; a missing
/// tool once a workspace.
#[derive(Debug, Default)]
pub struct Notices {
    failing: HashSet<(&'static str, PathBuf)>,
    missing: HashSet<&'static str>,
}

impl Notices {
    /// `tool` failed on `file`: whether to say so.
    pub fn failed(&mut self, tool: &'static str, file: &Path) -> bool {
        self.failing.insert((tool, file.to_path_buf()))
    }

    /// `tool` did its work on `file`: its next failure there is said.
    pub fn succeeded(&mut self, tool: &'static str, file: &Path) {
        self.failing.remove(&(tool, file.to_path_buf()));
    }

    /// `tool` is wanted and not found: whether to say so.
    pub fn missing(&mut self, tool: &'static str) -> bool {
        self.missing.insert(tool)
    }

    /// The settings changed: a missing tool may be said again.
    pub fn forget_missing(&mut self) {
        self.missing.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(steps: &[Step]) -> Vec<&'static str> {
        steps
            .iter()
            .map(|s| match s {
                Step::Server => "server",
                Step::Tool(f) => f.id,
            })
            .collect()
    }

    fn only(set: &'static [&'static str]) -> impl Fn(&Formatter) -> bool {
        move |f| set.contains(&f.id)
    }

    #[test]
    fn the_steps_run_in_webstorms_order() {
        let all = plan(|_| true, true, false);
        assert_eq!(ids(&all), ["stylelint", "eslint", "prettier"]);
        // Without Prettier the server formats, first.
        let some = plan(only(&["eslint", "stylelint"]), true, false);
        assert_eq!(ids(&some), ["server", "stylelint", "eslint"]);
        // A Rust file: its server alone; a file nothing formats: nothing.
        assert_eq!(ids(&plan(|_| false, true, false)), ["server"]);
        assert!(plan(|_| false, false, false).is_empty());
        // A style sheet: its language's server formats (the CSS server,
        // through its row), then Stylelint fixes, WebStorm's order; with no
        // server running, Stylelint alone.
        assert_eq!(
            ids(&plan(only(&["stylelint"]), true, false)),
            ["server", "stylelint"]
        );
        assert_eq!(
            ids(&plan(only(&["stylelint"]), false, false)),
            ["stylelint"]
        );
    }

    #[test]
    fn a_selection_is_only_reformatted() {
        assert_eq!(ids(&plan(|_| true, true, true)), ["prettier"]);
        assert_eq!(ids(&plan(only(&["eslint"]), true, true)), ["server"]);
    }

    #[test]
    fn a_failure_is_said_once_until_it_works_again() {
        let mut n = Notices::default();
        let file = Path::new("/w/a.ts");
        assert!(n.failed("prettier", file));
        assert!(!n.failed("prettier", file));
        assert!(n.failed("prettier", Path::new("/w/b.ts")));
        assert!(n.failed("stylelint", file));
        n.succeeded("prettier", file);
        assert!(n.failed("prettier", file));
        assert!(n.missing("prettier"));
        assert!(!n.missing("prettier"));
        n.forget_missing();
        assert!(n.missing("prettier"));
    }
}
