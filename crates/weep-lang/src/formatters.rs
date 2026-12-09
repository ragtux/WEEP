//! The tools that format or fix a file beside its language server (the web
//! pack's step 2, `docs/web/format.md`): a row each, in the order a
//! reformat runs them, which is WebStorm's order of its on-save actions
//! (its `02-run-tools.md`, 6.6: Stylelint's fix, ESLint's fix, Prettier).
//! What a row runs on is decided by Fleet's own keys, not by a language:
//! its mode and its glob of files. The keys are named by Fleet's
//! `documentation.yaml`; the labels and defaults were seen on Fleet's
//! "On reformat" page (`docs/web/format.md`, "Ids and settings keys"); the
//! mode's JSON values (`Auto`, `Disabled`, `Enabled`) are an estimate, no
//! source WEEP may read naming them. A file whose language has no row
//! yet (CSS before the web pack's step 3) is still a Stylelint file by its
//! glob.
//!
//! In Fleet these are the "On reformat" tools: `reformat-code` runs them,
//! and `editor.formatOnSave` runs the reformat before a save.

use super::Install;

/// A tool's mode, Fleet's dropdown's three choices. The JSON spellings are
/// an estimate (`docs/web/format.md`): Fleet's page shows the labels
/// "If detected (run if found in the project)" and "Never", not the values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// "If detected": the tool runs where the project has it.
    Auto,
    /// "Never".
    Disabled,
    /// The tool runs on every file its glob takes, and a missing one is
    /// said.
    Enabled,
}

impl Mode {
    /// The value as `settings.json` holds it (an estimate).
    pub const fn key(self) -> &'static str {
        match self {
            Mode::Auto => "Auto",
            Mode::Disabled => "Disabled",
            Mode::Enabled => "Enabled",
        }
    }

    /// A value of the key; `None` for anything else (the row's default
    /// then holds).
    pub fn parse(value: &str) -> Option<Mode> {
        [Mode::Auto, Mode::Disabled, Mode::Enabled]
            .into_iter()
            .find(|m| m.key().eq_ignore_ascii_case(value))
    }
}

/// How a tool is run.
#[derive(Debug, PartialEq, Eq)]
pub enum Runs {
    /// Its command line, the file's unsaved text on standard input and the
    /// result on standard output.
    Cli(Cli),
    /// A code action of a server running on the file, whose kind fixes
    /// everything it can (ESLint's `source.fixAll.eslint`).
    Server {
        /// The server's row ([`crate::Server::id`]).
        server: &'static str,
        /// The code action kind asked for.
        kind: &'static str,
    },
}

/// A program of an npm package that takes the text on standard input.
#[derive(Debug, PartialEq, Eq)]
pub struct Cli {
    /// The package, its folder under `node_modules`.
    pub package: &'static str,
    /// The program's name (the package's `bin` entry, and on `PATH`).
    pub program: &'static str,
    /// Its arguments; `{file}` is the file's path, which the tool reads
    /// its configuration and ignore files for.
    pub args: &'static [&'static str],
    /// The arguments that limit it to a range of the text (start, end),
    /// each followed by an offset in UTF-16 units (JavaScript's string
    /// indices); `None` for a tool that takes no range.
    pub range: Option<(&'static str, &'static str)>,
    /// The exit codes whose standard output, when it is not empty, is the
    /// new text: Stylelint exits 2 when problems are left after its fixes
    /// and still prints the fixed text.
    pub text_exits: &'static [i32],
    /// An exit code that says the project has not configured the tool
    /// (Stylelint's 78): quiet where the mode is `Auto`.
    pub unconfigured_exit: Option<i32>,
    /// Whether an empty output after success leaves the text as it is
    /// (Stylelint prints nothing for an ignored file; Prettier prints the
    /// input back).
    pub empty_is_unchanged: bool,
}

/// One tool.
#[derive(Debug, PartialEq, Eq)]
pub struct Formatter {
    /// The row's key, for notices and the document's own tables.
    pub id: &'static str,
    /// What messages call it.
    pub name: &'static str,
    /// Fleet's mode key, and the mode where the key is not set.
    pub mode_key: &'static str,
    pub mode_default: Mode,
    /// Fleet's glob key (relative to the workspace's root), and its
    /// default as Fleet's page shows it, spaces and all.
    pub glob_key: &'static str,
    pub glob_default: &'static str,
    /// Fleet's key for a program the user names (an absolute path).
    pub binary_key: Option<&'static str>,
    pub runs: Runs,
    /// Whether it stands in for the language server's formatter where it
    /// runs (the owner's decision 5: Prettier where the project has it,
    /// else the server's formatter).
    pub reformats: bool,
    /// The line that adds it to a project, said once when the mode is
    /// `Enabled` and it is not found.
    pub install: Option<Install>,
}

impl Formatter {
    /// The command line tool, when it is one.
    pub fn cli(&self) -> Option<&Cli> {
        match &self.runs {
            Runs::Cli(cli) => Some(cli),
            Runs::Server { .. } => None,
        }
    }
}

/// Every tool, in the order a reformat runs them.
pub static FORMATTERS: &[Formatter] = &[
    Formatter {
        id: "stylelint",
        name: "Stylelint",
        mode_key: "nodejs.editor.formatOnSave.stylelint.mode",
        mode_default: Mode::Auto,
        glob_key: "nodejs.editor.formatOnSave.stylelint.glob",
        glob_default: "{**/*,*}.{css, less, scss}",
        binary_key: None,
        runs: Runs::Cli(Cli {
            package: "stylelint",
            program: "stylelint",
            // With `--fix` and the text on standard input, the fixed text
            // is the standard output and the problems left go to standard
            // error (checked against Stylelint 17).
            args: &["--fix", "--stdin-filename", "{file}"],
            range: None,
            text_exits: &[0, 2],
            unconfigured_exit: Some(78),
            empty_is_unchanged: true,
        }),
        reformats: false,
        install: Some(Install {
            line: "npm install --save-dev stylelint",
            into_folder: None,
        }),
    },
    Formatter {
        id: "eslint",
        name: "ESLint",
        mode_key: "nodejs.editor.formatOnSave.eslint.mode",
        mode_default: Mode::Auto,
        glob_key: "nodejs.editor.formatOnSave.eslint.glob",
        // Fleet's page shows `{**/*,*}.{js,ts,jsx,tsx}`; the web pack's
        // step 7 widens it to the components as WebStorm's does (the
        // owner's decision 4, a departure: `docs/web.md`).
        glob_default: "{**/*,*}.{js,ts,jsx,tsx,vue,svelte,astro}",
        binary_key: None,
        runs: Runs::Server {
            server: "eslint",
            kind: "source.fixAll.eslint",
        },
        reformats: false,
        // Its server's row says what is missing.
        install: None,
    },
    Formatter {
        id: "prettier",
        name: "Prettier",
        mode_key: "prettier.mode",
        // Fleet's page shows "Never" as its default; WEEP's is `Auto`, the
        // owner's decision 5 (WebStorm's "Automatic Prettier configuration", seen
        // as its default).
        mode_default: Mode::Auto,
        glob_key: "prettier.applicableFilesGlob",
        // Widened as ESLint's (decision 4 of step 7, a departure).
        glob_default: "{**/*,*}.{js,ts,jsx,tsx,vue,svelte,astro}",
        binary_key: Some("prettier.specificBinary"),
        runs: Runs::Cli(Cli {
            package: "prettier",
            program: "prettier",
            args: &["--stdin-filepath", "{file}"],
            range: Some(("--range-start", "--range-end")),
            text_exits: &[0],
            unconfigured_exit: None,
            empty_is_unchanged: false,
        }),
        reformats: true,
        install: Some(Install {
            line: "npm install --save-dev prettier",
            into_folder: None,
        }),
    },
];

/// The tool with this id.
pub fn formatter(id: &str) -> Option<&'static Formatter> {
    FORMATTERS.iter().find(|f| f.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mode_values_round_trip() {
        for mode in [Mode::Auto, Mode::Disabled, Mode::Enabled] {
            assert_eq!(Mode::parse(mode.key()), Some(mode));
        }
        assert_eq!(Mode::parse("enabled"), Some(Mode::Enabled));
        assert_eq!(Mode::parse("OnSave"), None);
    }

    #[test]
    fn the_rows_run_in_webstorms_order_and_name_real_servers() {
        let ids: Vec<&str> = FORMATTERS.iter().map(|f| f.id).collect();
        assert_eq!(ids, ["stylelint", "eslint", "prettier"]);
        for row in FORMATTERS {
            if let Runs::Server { server, .. } = row.runs {
                assert!(crate::server(server).is_some(), "{}", row.id);
            }
        }
        // One tool stands in for the server's formatter.
        assert_eq!(FORMATTERS.iter().filter(|f| f.reformats).count(), 1);
        assert!(formatter("prettier")
            .unwrap()
            .cli()
            .unwrap()
            .range
            .is_some());
    }
}
