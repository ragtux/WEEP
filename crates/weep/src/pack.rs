//! What a language's row gives the common tools (`docs/roadmap.md`, M11):
//! the one place where the names in the language table (`weep_lang`:
//! `test_runner`, `build_tool`, `manifests`, `adapter`, `run_types`,
//! `toolchain`) reach the code behind them. A tool asks here with what it
//! has in hand (a run.json row's `"type"`, a command, a file, the
//! workspace's root, the languages present) and gets what to use, or
//! nothing; no tool names a language's runner, build tool or adapter.
//!
//! Each name is looked up in the crate that implements it, as a toolchain
//! kind is in `weep_toolchain`:
//!
//! | The row's field | Found by | Is |
//! | --- | --- | --- |
//! | `test_runner` | `weep_run::testing::runner` | `Runner`: is this command a test run, the plan that starts and reads it |
//! | `build_tool` | `weep_cargo::build_tool` | `BuildTool`: the packages, a build's messages, coverage |
//! | `build_tool`, `manifests` | `weep_crates::help` | `Help`: help in the manifest |
//! | `build_tool`, `run_types` | `weep_run::cargo::debug_build` | the build before a debug session |
//! | `adapter` | `weep_dap::find_adapter` | the adapter's command on this machine |
//! | `toolchain` | `weep_toolchain::kind` | `Kind` |
//!
//! Rust's are the only implementations (libtest, cargo, lldb-dap), so
//! what each hands back is still in its own shape; a second language adds
//! a row to the table and an entry to the lookup of the crate it is in.
//!
//! Rule 4 of admission is asked here too: [`Present`] is the languages a
//! workspace holds a file of, and [`Present::offers`] whether a tool that
//! stands on a rung of the ladder (`Tests` on a test runner, the build
//! tool's tool on a build tool) is offered there.

use crate::workspace::Tool;
use std::path::Path;
use weep_cargo::BuildTool;
use weep_dap::AdapterCommand;
use weep_lang::{Language, LANGUAGES};
use weep_run::testing::Runner;
use weep_run::Command;

/// Fleet's run.json type for a program started as it is: no language's.
pub const COMMAND: &str = "command";

/// The test runner of a language.
pub fn test_runner(row: &Language) -> Option<&'static Runner> {
    row.test_runner.and_then(weep_run::testing::runner)
}

/// The build tool of a language.
pub fn build_tool(row: &Language) -> Option<&'static BuildTool> {
    row.build_tool.and_then(weep_cargo::build_tool)
}

/// The first of `rows`' runners that says `command` runs its tests.
fn runner_claiming(
    rows: impl IntoIterator<Item = &'static Language>,
    command: &Command,
) -> Option<&'static Runner> {
    rows.into_iter()
        .filter_map(test_runner)
        .find(|r| (r.is_test)(command))
}

/// The runner whose tests `command` runs, whichever language's it is.
pub fn test_runner_of(command: &Command) -> Option<&'static Runner> {
    runner_claiming(LANGUAGES, command)
}

/// The runner the Tests tool follows a configuration with: `kind` is the
/// row's `"type"`, `command` what it resolves to. A type that is a
/// language's is asked of that language's runner alone; one that is no
/// language's (`command`) of each runner in the table's order. `None`: the
/// configuration runs in a run tab.
pub fn test_runner_for(kind: &str, command: &Command) -> Option<&'static Runner> {
    match weep_lang::of_run_type(kind) {
        Some(row) => runner_claiming([row], command),
        None => test_runner_of(command),
    }
}

/// The build tool whose rows a run.json `"type"` is.
pub fn build_tool_of_run_type(kind: &str) -> Option<&'static BuildTool> {
    weep_lang::of_run_type(kind).and_then(build_tool)
}

/// The build tool of the workspace at `root`: of the first language with
/// one of its manifests there. `holds` says whether the root has a file of
/// that name.
pub fn build_tool_in(
    holds: &dyn Fn(&str) -> bool,
) -> Option<(&'static Language, &'static BuildTool)> {
    LANGUAGES.iter().find_map(|row| {
        let tool = build_tool(row)?;
        row.manifests
            .iter()
            .any(|m| holds(m))
            .then_some((row, tool))
    })
}

/// [`build_tool_in`] against the disk.
pub fn build_tool_at(root: &Path) -> Option<(&'static Language, &'static BuildTool)> {
    build_tool_in(&|name| root.join(name).is_file())
}

/// The manifest help for the file at `path`: of the build tool whose
/// manifest it is.
pub fn manifest_help(path: &Path) -> Option<&'static weep_crates::Help> {
    weep_lang::of_manifest(path)?
        .build_tool
        .and_then(weep_crates::help)
}

/// The name of the adapter that debugs a configuration of this `"type"`:
/// its language's, and for a `command` row the one for a program of no
/// known language. `None`: WEEP cannot debug the type.
pub fn adapter_name(kind: &str) -> Option<&'static str> {
    match weep_lang::of_run_type(kind) {
        Some(row) => row.adapter,
        None => (kind == COMMAND).then_some(weep_dap::NATIVE_ADAPTER),
    }
}

/// The adapter for a configuration of this `"type"` on this machine, or
/// what to say: that the type is not debugged, or that its adapter is
/// missing and what brings it.
pub fn adapter(kind: &str, name: &str) -> Result<AdapterCommand, Refusal> {
    let Some(adapter) = adapter_name(kind) else {
        return Err(Refusal::Type(format!(
            "WEEP debugs {} configurations, not '{kind}' ('{name}')",
            debug_types()
        )));
    };
    weep_dap::find_adapter(adapter)
        .ok_or_else(|| Refusal::Adapter(weep_dap::missing_adapter(adapter)))
}

/// The adapter that attaches to a running process, whose language nobody
/// knows.
pub fn attach_adapter() -> Result<AdapterCommand, Refusal> {
    let name = weep_dap::NATIVE_ADAPTER;
    weep_dap::find_adapter(name).ok_or_else(|| Refusal::Adapter(weep_dap::missing_adapter(name)))
}

/// Why a configuration is not debugged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No adapter is known for its type.
    Type(String),
    /// The adapter is not on this machine.
    Adapter(String),
}

impl Refusal {
    /// The notification's title and text.
    pub fn words(self) -> (&'static str, String) {
        match self {
            Refusal::Type(text) => ("Cannot debug", text),
            Refusal::Adapter(text) => ("No debug adapter found", text),
        }
    }
}

/// Whether WEEP debugs a configuration type at all.
pub fn debuggable(kind: &str) -> bool {
    adapter_name(kind).is_some()
}

/// Whether a type is a language's own with an adapter (a `cargo` row),
/// not a plain program's.
pub fn debugs_its_language(kind: &str) -> bool {
    weep_lang::of_run_type(kind).is_some_and(|row| row.adapter.is_some())
}

/// The types WEEP debugs, as a sentence names them: the languages' own in
/// the table's order, then `command` ("'cargo' and 'command'").
pub fn debug_types() -> String {
    let mut types: Vec<&str> = LANGUAGES
        .iter()
        .filter(|row| row.adapter.is_some())
        .flat_map(|row| row.run_types.iter().copied())
        .collect();
    types.push(COMMAND);
    let quoted: Vec<String> = types.iter().map(|t| format!("'{t}'")).collect();
    match quoted.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => quoted.concat(),
    }
}

/// The build a debug session of a configuration of this `"type"` starts
/// with: its build tool's, where the tool builds what is then launched.
/// `None`: the row's program is launched as it is.
pub fn debug_build(kind: &str) -> Option<weep_run::cargo::BuildOf> {
    weep_lang::of_run_type(kind)?
        .build_tool
        .and_then(weep_run::cargo::debug_build)
}

/// A file name of the language a run.json `"type"` is of, for the icon a
/// configuration of the type shows: its language's file icon.
pub fn file_of_run_type(kind: &str) -> Option<String> {
    let ext = weep_lang::of_run_type(kind)?.extensions.first()?;
    Some(format!("a.{ext}"))
}

/// Whether the file at `path` is of a language whose tools run under the
/// toolchain kind `kind`.
pub fn kind_owns(kind: &weep_toolchain::Kind, path: &str) -> bool {
    weep_lang::of_path(Path::new(path)).is_some_and(|row| row.toolchain == Some(kind.id))
}

/// The toolchain kinds of the table's languages, each once, in the
/// table's order.
pub fn toolchain_kinds() -> Vec<&'static weep_toolchain::Kind> {
    let mut kinds: Vec<&'static weep_toolchain::Kind> = Vec::new();
    for row in LANGUAGES {
        if let Some(kind) = row.toolchain.and_then(weep_toolchain::kind) {
            if !kinds.iter().any(|k| k.id == kind.id) {
                kinds.push(kind);
            }
        }
    }
    kinds
}

/// What of a language's row a tool stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rung {
    TestRunner,
    BuildTool,
}

/// The rung a tool stands on; `None` for a tool that needs no language
/// (Fleet's own, the debugger's, Smart Mode's).
pub fn rung(tool: Tool) -> Option<Rung> {
    match tool {
        Tool::Tests | Tool::Coverage => Some(Rung::TestRunner),
        Tool::Cargo => Some(Rung::BuildTool),
        _ => None,
    }
}

/// The languages present in a workspace (`weep_lang::present`): those it
/// holds a file or a manifest of.
#[derive(Clone, Debug, Default)]
pub struct Present(Vec<&'static Language>);

impl Present {
    /// From a list of files alone.
    #[cfg(test)]
    pub fn of(entries: &[String]) -> Present {
        Present(weep_lang::present(entries.iter().map(String::as_str)))
    }

    /// From the index and the files of the root folder itself, which are
    /// known before the index is built (and whatever it leaves out).
    pub fn at(root: &Path, entries: &[String]) -> Present {
        let top: Vec<String> = std::fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| !t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        Present(weep_lang::present(
            top.iter().chain(entries).map(String::as_str),
        ))
    }

    /// Whether a language present has this rung.
    pub fn has(&self, rung: Rung) -> bool {
        self.0.iter().any(|row| match rung {
            Rung::TestRunner => test_runner(row).is_some(),
            Rung::BuildTool => build_tool(row).is_some(),
        })
    }

    /// Whether `tool` is offered in this workspace (the `+` chooser,
    /// Goto's Tools): always, but for a tool on a rung no language present
    /// has (rule 4 of admission).
    pub fn offers(&self, tool: Tool) -> bool {
        rung(tool).is_none_or(|rung| self.has(rung))
    }

    /// The build tool a coverage run uses: the one with a manifest at the
    /// root, else the first of a language present (a project whose
    /// manifest sits in a folder below).
    pub fn build_tool(&self, root: &Path) -> Option<&'static BuildTool> {
        build_tool_at(root)
            .map(|(_, tool)| tool)
            .or_else(|| self.0.iter().find_map(|row| build_tool(row)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn command(program: &str, args: &[&str]) -> Command {
        Command {
            program: program.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: PathBuf::from("/w"),
            env: Vec::new(),
            display: String::new(),
        }
    }

    /// An empty folder of the test's own, removed when it ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("weep-pack-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn present(paths: &[&str]) -> Present {
        let entries: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
        Present::of(&entries)
    }

    /// A row with nothing above rung 1: what the web languages are today.
    fn web() -> &'static Language {
        weep_lang::language("typescript").unwrap()
    }

    fn rust() -> &'static Language {
        weep_lang::language("rust").unwrap()
    }

    #[test]
    fn rusts_row_reaches_todays_tools() {
        assert_eq!(test_runner(rust()).map(|r| r.id), Some("libtest"));
        assert_eq!(build_tool(rust()).map(|t| t.id), Some("cargo"));
        assert_eq!(adapter_name("cargo"), Some(weep_dap::LLDB_DAP));
        assert!(debug_build("cargo").is_some());
        assert_eq!(
            manifest_help(Path::new("/w/a/Cargo.toml")).map(|h| h.build_tool),
            Some("cargo")
        );
        let kinds: Vec<&str> = toolchain_kinds().iter().map(|k| k.id).collect();
        assert_eq!(kinds, ["rust"]);
        // The kind's files are the files of the languages that name it.
        let kind = toolchain_kinds()[0];
        for path in ["src/main.rs", "A.RS", "Cargo.toml", "web/app.ts", "notes"] {
            assert_eq!(kind_owns(kind, path), kind.owns(path), "{path}");
        }
        assert_eq!(file_of_run_type("cargo").as_deref(), Some("a.rs"));
    }

    #[test]
    fn every_name_in_the_table_is_implemented() {
        for row in LANGUAGES {
            if let Some(name) = row.test_runner {
                assert!(test_runner(row).is_some(), "{}: no runner {name}", row.id);
            }
            if let Some(name) = row.build_tool {
                assert!(
                    build_tool(row).is_some(),
                    "{}: no build tool {name}",
                    row.id
                );
                assert!(!row.manifests.is_empty(), "{}: no manifest", row.id);
            }
            if let Some(name) = row.toolchain {
                assert!(weep_toolchain::kind(name).is_some(), "{}: {name}", row.id);
            }
            if let Some(name) = row.adapter {
                // Known by name, installed or not.
                assert!(weep_dap::known_adapter(name), "{}: {name}", row.id);
            }
        }
    }

    #[test]
    fn a_row_without_a_rung_yields_nothing_of_it() {
        assert!(test_runner(web()).is_none());
        assert!(build_tool(web()).is_none());
        assert!(manifest_help(Path::new("/w/package.json")).is_none());
        assert!(manifest_help(Path::new("/w/Cargo.lock")).is_none());
        // A type no row has is no language's: not debugged, nothing built.
        for kind in ["npm", "jest", "gradle", ""] {
            assert_eq!(adapter_name(kind), None, "{kind}");
            assert!(!debuggable(kind));
            assert!(debug_build(kind).is_none());
            assert!(build_tool_of_run_type(kind).is_none());
            assert_eq!(file_of_run_type(kind), None);
        }
    }

    #[test]
    fn a_configuration_goes_to_its_languages_runner() {
        let test = command("cargo", &["test", "-p", "x"]);
        let build = command("cargo", &["build"]);
        // A `cargo` row, and a `command` row that starts cargo itself.
        assert_eq!(
            test_runner_for("cargo", &test).map(|r| r.id),
            Some("libtest")
        );
        assert_eq!(
            test_runner_for(COMMAND, &test).map(|r| r.id),
            Some("libtest")
        );
        assert!(test_runner_for("cargo", &build).is_none());
        assert!(test_runner_for(COMMAND, &command("npm", &["test"])).is_none());
        assert_eq!(test_runner_of(&test).map(|r| r.id), Some("libtest"));
        assert!(test_runner_of(&build).is_none());
    }

    #[test]
    fn the_build_tool_is_the_one_with_a_manifest_at_the_root() {
        let at = |names: &'static [&'static str]| {
            build_tool_in(&|name| names.contains(&name)).map(|(row, tool)| (row.id, tool.id))
        };
        assert_eq!(at(&["Cargo.toml", "README.md"]), Some(("rust", "cargo")));
        assert_eq!(at(&["package.json", "Cargo.lock"]), None);
        assert_eq!(at(&[]), None);
        let dir = Scratch::new("root");
        assert!(build_tool_at(dir.path()).is_none());
        std::fs::write(dir.path().join("Cargo.toml"), "").unwrap();
        assert_eq!(build_tool_at(dir.path()).map(|(_, t)| t.id), Some("cargo"));
    }

    #[test]
    fn cargo_and_command_rows_are_debugged() {
        assert!(debuggable("cargo") && debuggable(COMMAND));
        assert!(debugs_its_language("cargo") && !debugs_its_language(COMMAND));
        assert_eq!(adapter_name(COMMAND), Some(weep_dap::NATIVE_ADAPTER));
        // A plain program is launched as it is.
        assert!(debug_build(COMMAND).is_none());
        assert_eq!(debug_types(), "'cargo' and 'command'");
        assert_eq!(
            adapter("gradle", "build all"),
            Err(Refusal::Type(
                "WEEP debugs 'cargo' and 'command' configurations, not 'gradle' ('build all')"
                    .into()
            ))
        );
        let (title, _) = Refusal::Adapter(String::new()).words();
        assert_eq!(title, "No debug adapter found");
    }

    #[test]
    fn a_tool_on_a_rung_waits_for_a_language_that_has_it() {
        let gated = [Tool::Tests, Tool::Coverage, Tool::Cargo];
        // No file of Rust: none of its tools, every other one.
        for here in [
            present(&[]),
            present(&["README.md", "web/app.ts", "package.json"]),
        ] {
            for tool in Tool::ALL {
                assert_eq!(here.offers(tool), !gated.contains(&tool), "{tool:?}");
            }
            assert!(!here.has(Rung::TestRunner) && !here.has(Rung::BuildTool));
        }
        // A Rust file, or its manifest alone: all of today's.
        for here in [present(&["src/main.rs"]), present(&["Cargo.toml"])] {
            for tool in Tool::ALL {
                assert!(here.offers(tool), "{tool:?}");
            }
        }
    }

    #[test]
    fn coverage_runs_with_the_build_tool_at_the_root_or_of_a_language_present() {
        let dir = Scratch::new("coverage");
        let root = dir.path();
        assert!(present(&["notes.md"]).build_tool(root).is_none());
        // Its manifest in a folder below.
        let nested = present(&["app/Cargo.toml", "app/src/main.rs"]);
        assert_eq!(nested.build_tool(root).map(|t| t.id), Some("cargo"));
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        assert_eq!(
            Present::default().build_tool(root).map(|t| t.id),
            Some("cargo")
        );
        // The root's own files count before the index has them.
        assert!(Present::at(root, &[]).offers(Tool::Cargo));
        assert!(!Present::of(&[]).offers(Tool::Cargo));
    }
}
