//! What a language's row gives the common tools (`docs/roadmap.md`, M11):
//! the one place where the names in the language table (`weep_lang`:
//! `test_runners`, `build_tool`, `manifests`, `adapter`, `run_types`,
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
//! | `test_runners` | `weep_run::testing::runner` | `Runner` of a run.json type: is this command a test run, the `Plan` that starts and reads it |
//! | `build_tool` | `weep_cargo::build_tool` | `BuildTool`: the packages, a build's messages, coverage |
//! | `build_tool`, `manifests` | `weep_crates::help` | `Help`: help in the manifest |
//! | `build_tool`, `run_types` | `weep_run::cargo::debug_build` | the build before a debug session |
//! | `adapter` | `weep_dap::find_adapter` | the adapter's command on this machine |
//! | `toolchain` | `weep_toolchain::kind` | `Kind` |
//! | `checker` | `weep_lsp::checker::checker` | `Checker`: the status bar's item for what a server runs over the project |
//!
//! Rust's are the only implementations (libtest, cargo, lldb-dap), so
//! what each hands back is still in its own shape; a second language adds
//! a row to the table and an entry to the lookup of the crate it is in.
//!
//! Rule 4 of admission is asked here too: [`Present`] is the languages a
//! workspace holds a file of, and [`Present::offers`] whether a tool that
//! stands on a rung of the ladder (`Tests` on a test runner, the build
//! tool's tool on a build tool) is offered there.
//!
//! M12: the three slots every IDE fills per language (the build tool's
//! tool, the toolchain's status item, the checker's) are a row's
//! `build_tool`, `toolchain` and `checker`, each shown only while the
//! language is present; the build tool's tool reads every manifest below
//! the root ([`build_tools_among`]), of every build tool present; and the
//! actions of a tool on a rung leave Goto and the keymap with it
//! ([`Present::hidden_actions`]).

use crate::workspace::Tool;
use std::path::{Path, PathBuf};
use weep_cargo::BuildTool;
use weep_dap::AdapterCommand;
use weep_lang::{Language, LANGUAGES};
use weep_run::testing::Runner;
use weep_run::Command;

/// Fleet's run.json type for a program started as it is: no language's.
pub const COMMAND: &str = "command";

/// The test runners of a language, in its row's order: one for each
/// run.json type that has one.
pub fn test_runners(row: &Language) -> impl Iterator<Item = &'static Runner> {
    row.test_runners
        .iter()
        .filter_map(|(_, name)| weep_run::testing::runner(name))
}

/// The test runner of the rows of a run.json `"type"`.
pub fn test_runner_of_run_type(kind: &str) -> Option<&'static Runner> {
    weep_lang::test_runner_of_run_type(kind).and_then(weep_run::testing::runner)
}

/// The build tool of a language.
pub fn build_tool(row: &Language) -> Option<&'static BuildTool> {
    row.build_tool.and_then(build_tool_named)
}

/// The build tool with this name, in whichever crate implements it
/// (cargo's in `weep-cargo`, where the neutral shape lives; the web
/// pack's in `weep-npm`).
pub fn build_tool_named(name: &str) -> Option<&'static BuildTool> {
    weep_cargo::build_tool(name).or_else(|| weep_npm::build_tool(name))
}

/// The manifest help of the build tool with this name, in whichever
/// crate implements it.
fn manifest_help_named(name: &str) -> Option<&'static weep_crates::Help> {
    weep_crates::help(name).or_else(|| weep_npm::manifest_help(name))
}

/// Whether `key` is a manifest help's switch for its registry lookups
/// (`weep.cargo.registryLookups`, `weep.npm.registryLookups`): its
/// settings row shows only where the build tool is present
/// ([`Present::lookups_keys`], rule 4 of admission).
pub fn is_lookups_key(key: &str) -> bool {
    weep_lang::LANGUAGES
        .iter()
        .filter_map(|row| row.build_tool.and_then(manifest_help_named))
        .any(|help| help.lookups_key == key)
}

/// The build tool that reads the file at `path` as its manifest.
pub fn build_tool_of_manifest(path: &Path) -> Option<&'static BuildTool> {
    weep_lang::of_manifest(path).and_then(build_tool)
}

/// The checker of a language: what the status bar's item shows.
pub fn checker(row: &Language) -> Option<&'static weep_lsp::checker::Checker> {
    row.checker.and_then(weep_lsp::checker::checker)
}

/// The first of `rows`' runners that says `command` runs its tests.
fn runner_claiming(
    rows: impl IntoIterator<Item = &'static Language>,
    command: &Command,
) -> Option<&'static Runner> {
    rows.into_iter()
        .flat_map(test_runners)
        .find(|r| (r.is_test)(command))
}

/// The runner whose tests `command` runs, whichever language's it is.
pub fn test_runner_of(command: &Command) -> Option<&'static Runner> {
    runner_claiming(LANGUAGES, command)
}

/// The runner the Tests tool follows a configuration with: `kind` is the
/// row's `"type"`, `command` what it resolves to. A type that is a
/// language's is asked of that type's runner alone (a language may have a
/// runner for each of several types); one that is no language's
/// (`command`) of each runner in the table's order. `None`: the
/// configuration runs in a run tab.
pub fn test_runner_for(kind: &str, command: &Command) -> Option<&'static Runner> {
    match weep_lang::of_run_type(kind) {
        Some(_) => test_runner_of_run_type(kind).filter(|r| (r.is_test)(command)),
        None => test_runner_of(command),
    }
}

/// The values `weep.tests.runner` takes, with the words a list shows for
/// each: every runner's own, in the table's order. The Settings page's
/// list is checked against it (`workspace/tests.rs`).
#[cfg(test)]
pub fn test_runner_variants() -> Vec<(&'static str, &'static str)> {
    let mut out: Vec<(&'static str, &'static str)> = Vec::new();
    for runner in LANGUAGES.iter().flat_map(test_runners) {
        for variant in runner.variants {
            if !out.contains(variant) {
                out.push(*variant);
            }
        }
    }
    out
}

/// The build tool whose rows a run.json `"type"` is.
pub fn build_tool_of_run_type(kind: &str) -> Option<&'static BuildTool> {
    weep_lang::of_run_type(kind).and_then(build_tool)
}

/// A build tool with the manifests it reads among a workspace's files.
#[derive(Clone, Debug)]
pub struct Manifests<T> {
    pub tool: T,
    /// Relative to the workspace's root, in the order they are read
    /// (`weep_cargo::build::discover`).
    pub paths: Vec<PathBuf>,
}

/// The manifests among `files` (relative paths) of each of `tools`, a
/// tool being what it is found by and the file names of its manifests.
/// Tools named twice (two languages with one build tool) are read once,
/// with the manifests of both; a tool with no manifest there is left out.
pub fn manifests_among<'a, T: Clone + PartialEq>(
    files: &[&'a str],
    tools: impl IntoIterator<Item = (T, &'a [&'a str])>,
) -> Vec<Manifests<T>> {
    let mut named: Vec<(T, Vec<&str>)> = Vec::new();
    for (tool, names) in tools {
        match named.iter_mut().find(|(t, _)| *t == tool) {
            Some((_, all)) => all.extend(names.iter().copied()),
            None => named.push((tool, names.to_vec())),
        }
    }
    named
        .into_iter()
        .map(|(tool, names)| Manifests {
            tool,
            paths: weep_cargo::build::discover(files.iter().copied(), &names),
        })
        .filter(|m| !m.paths.is_empty())
        .collect()
}

/// The build tools with a manifest among a workspace's files, at its root
/// or below it, in the table's order.
pub fn build_tools_among(files: &[&str]) -> Vec<Manifests<&'static BuildTool>> {
    let tools = LANGUAGES
        .iter()
        .filter_map(|row| Some((ById(build_tool(row)?), row.manifests)));
    manifests_among(files, tools)
        .into_iter()
        .map(|m| Manifests {
            tool: m.tool.0,
            paths: m.paths,
        })
        .collect()
}

/// What the build tool's tool is called and shown with where `tools` are
/// the build tools present: the one's own name and icon ("npm"), several
/// by all their names ("Cargo and npm") under the first's icon. `None`
/// where there is none: the tool keeps the name it has always had.
pub fn build_tool_title(tools: &[&'static BuildTool]) -> Option<(String, &'static str)> {
    let names: Vec<&str> = tools.iter().map(|t| t.words.name).collect();
    let name = match names.split_last()? {
        (one, []) => one.to_string(),
        (last, rest) => format!("{} and {last}", rest.join(", ")),
    };
    Some((name, tools.first()?.words.icon))
}

/// The titles of the build tool's tool's actions under that name, by
/// their ids (Goto's Actions).
pub fn build_tool_action_titles(name: &str) -> Vec<(&'static str, String)> {
    vec![
        ("weep/build/jump-to-tool", format!("Jump to {name} Tool")),
        ("weep/build/refresh", format!("Refresh {name} Projects")),
    ]
}

/// A build tool compared by its name.
#[derive(Clone, Copy)]
struct ById(&'static BuildTool);

impl PartialEq for ById {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}

/// The names of the files in a workspace's root folder itself, which are
/// known before the index is built (and whatever it leaves out).
pub fn root_files(root: &Path) -> Vec<String> {
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| !t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect()
}

/// The manifest help for the file at `path`: of the build tool whose
/// manifest it is.
pub fn manifest_help(path: &Path) -> Option<&'static weep_crates::Help> {
    weep_lang::of_manifest(path)?
        .build_tool
        .and_then(manifest_help_named)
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
/// missing and what brings it. The refusal of a type names the types
/// that are debugged among the languages `present` alone (rule 4 of
/// admission).
pub fn adapter(kind: &str, name: &str, present: &Present) -> Result<AdapterCommand, Refusal> {
    let Some(adapter) = adapter_name(kind) else {
        return Err(Refusal::Type(format!(
            "WEEP debugs {} configurations, not '{kind}' ('{name}')",
            present.debug_types()
        )));
    };
    weep_dap::find_adapter_in(adapter, adapters_dir().as_deref())
        .ok_or_else(|| Refusal::Adapter(weep_dap::missing_adapter(adapter)))
}

/// Whether a `command` row's program is launched, or a running process
/// attached to, with the formatters its adapter has for a language's
/// programs ([`weep_dap::has_formatters`]): neither names a language, so a language present whose own adapter is
/// the row's and whose toolchain has formatters for it stands in (a Rust
/// file in the workspace: Rust's for LLDB), and a workspace without one
/// gets none (rule 4 of admission; they can match another language's
/// types). A language's own row needs no asking: its build is its
/// language's.
pub fn command_formatters(present: &Present) -> bool {
    let Some(adapter) = adapter_name(COMMAND) else {
        return false;
    };
    present.0.iter().any(|row| {
        row.adapter == Some(adapter)
            && row
                .toolchain
                .is_some_and(|toolchain| weep_dap::has_formatters(adapter, toolchain))
    })
}

/// WEEP's own folder for debug adapters (rule 4 of admission: where an
/// adapter installed on the user's click goes): `adapters` in WEEP's
/// config folder.
pub fn adapters_dir() -> Option<PathBuf> {
    Some(weep_settings::weep_config_dir()?.join("adapters"))
}

/// The release WEEP can install, on the user's click, for the adapter of
/// a configuration of this `"type"` when that adapter is not on this
/// machine. `None`: the adapter is there, or comes no such way.
pub fn adapter_to_install(kind: &str) -> Option<&'static weep_dap::install::Release> {
    let name = adapter_name(kind)?;
    let own = adapters_dir()?;
    if weep_dap::find_adapter_in(name, Some(&own)).is_some() {
        return None;
    }
    // Installed, and still not found: what it runs on is missing, which
    // the adapter's own words say.
    weep_dap::install::release(name).filter(|r| r.installed(&own).is_none())
}

/// What makes a debug session's start out of a run.json row, for the
/// types whose adapter takes a configuration of its own rather than a
/// program to launch: the adapter's module, found by the adapter's name.
/// `None`: the row's command is launched (or built first, [`debug_build`]).
pub fn debug_start(kind: &str) -> Option<DebugStart> {
    match weep_lang::of_run_type(kind)?.adapter? {
        weep_dap::JS_DEBUG => Some(crate::js_debug::start),
        _ => None,
    }
}

/// [`debug_start`]'s function.
pub type DebugStart =
    fn(&weep_run::RunConfig, &crate::js_debug::Context) -> Result<weep_dap::Start, String>;

/// The adapter that attaches to a running process, whose language nobody
/// knows.
pub fn attach_adapter() -> Result<AdapterCommand, Refusal> {
    let name = weep_dap::NATIVE_ADAPTER;
    weep_dap::find_adapter(name).ok_or_else(|| Refusal::Adapter(weep_dap::missing_adapter(name)))
}

/// Web pack: the session that attaches to the running process `pid`
/// (program `process`) when it is a program of a language present whose
/// adapter attaches to its own (a Node process under js-debug): the
/// adapter's command and the start. `None`: the native adapter's
/// ([`attach_adapter`]), as for any process, or the language's adapter is
/// not on this machine.
pub fn attach_start(
    present: &Present,
    process: &str,
    pid: u32,
    root: &Path,
) -> Option<(AdapterCommand, weep_dap::Start)> {
    let mut names: Vec<&'static str> = present.0.iter().filter_map(|row| row.adapter).collect();
    names.dedup();
    names.into_iter().find_map(|name| {
        let start = weep_dap::attach_to(name, process, pid, root)?;
        let adapter = weep_dap::find_adapter_in(name, adapters_dir().as_deref())?;
        Some((adapter, start))
    })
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
    /// A build tool that runs tests under coverage.
    Coverage,
    /// A checker for the status bar's item.
    Checker,
    /// Web pack: a debugger of machine code (memory, disassembly, data
    /// breakpoints, the Rust panic's breakpoint): the adapter for native
    /// programs. Missing only where every language present that has an
    /// adapter has another one; a folder of no known language keeps the
    /// tools, as a `command` row is debugged natively.
    NativeDebug,
}

/// The starts of the action ids that are a tool's on a rung, for Goto and
/// the keymap to leave them out of a workspace where no language present
/// has the rung (rule 4 of admission). An old id (`weep/cargo/*`) is
/// an alias of its new one, the same action gated where it is handled.
pub const RUNG_ACTIONS: &[(&str, Rung)] = &[
    ("weep/build/", Rung::BuildTool),
    ("weep/coverage/", Rung::Coverage),
    ("weep/linter/", Rung::Checker),
    ("weep/debug/memory/", Rung::NativeDebug),
    ("weep/debug/disassembly/", Rung::NativeDebug),
    ("weep/debug/add-data-breakpoint", Rung::NativeDebug),
    ("weep/debug/show-in-memory", Rung::NativeDebug),
];

/// The rung a tool stands on; `None` for a tool that needs no language
/// (Fleet's own, the debugger's, Smart Mode's).
pub fn rung(tool: Tool) -> Option<Rung> {
    match tool {
        Tool::Tests => Some(Rung::TestRunner),
        Tool::Coverage => Some(Rung::Coverage),
        Tool::Cargo => Some(Rung::BuildTool),
        Tool::Memory | Tool::Disassembly => Some(Rung::NativeDebug),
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
        let top = root_files(root);
        Present(weep_lang::present(
            top.iter().chain(entries).map(String::as_str),
        ))
    }

    /// The run.json types debugged here, as a sentence names them: those
    /// of each present language and those sharing its toolchain and
    /// adapter (TypeScript brings JavaScript's types, C does not bring Cargo),
    /// in the table's order, then `command` ("'cargo' and 'command'").
    pub fn debug_types(&self) -> String {
        let mut types: Vec<&str> = LANGUAGES
            .iter()
            .filter(|row| row.adapter.is_some() && !row.run_types.is_empty())
            .filter(|row| {
                self.0.iter().any(|here| {
                    here.id == row.id
                        || (here.adapter == row.adapter
                            && here.toolchain.is_some()
                            && here.toolchain == row.toolchain)
                })
            })
            .flat_map(|row| row.run_types.iter().copied())
            .collect();
        types.push(COMMAND);
        let quoted: Vec<String> = types.iter().map(|t| format!("'{t}'")).collect();
        match quoted.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            _ => quoted.concat(),
        }
    }

    /// Whether a language present has this rung.
    pub fn has(&self, rung: Rung) -> bool {
        self.0.iter().any(|row| match rung {
            Rung::TestRunner => test_runners(row).next().is_some(),
            Rung::BuildTool => build_tool(row).is_some(),
            Rung::Coverage => build_tool(row).is_some_and(|t| t.coverage.is_some()),
            Rung::Checker => checker(row).is_some(),
            Rung::NativeDebug => row.adapter == Some(weep_dap::NATIVE_ADAPTER),
        }) || (rung == Rung::NativeDebug && self.0.iter().all(|row| row.adapter.is_none()))
    }

    /// Whether `tool` is offered in this workspace (the `+` chooser,
    /// Goto's Tools): always, but for a tool on a rung no language present
    /// has (rule 4 of admission).
    pub fn offers(&self, tool: Tool) -> bool {
        rung(tool).is_none_or(|rung| self.has(rung))
    }

    /// The starts of the action ids Goto leaves out here and the keymap
    /// does not answer: those of a tool on a rung no language present has.
    pub fn hidden_actions(&self) -> Vec<&'static str> {
        RUNG_ACTIONS
            .iter()
            .filter(|(_, rung)| !self.has(*rung))
            .map(|(start, _)| *start)
            .collect()
    }

    /// The build tools of the languages present, each once, in the
    /// table's order.
    pub fn build_tools(&self) -> Vec<&'static BuildTool> {
        let mut tools: Vec<&'static BuildTool> = Vec::new();
        for tool in self.0.iter().filter_map(|row| build_tool(row)) {
            if !tools.iter().any(|t| t.id == tool.id) {
                tools.push(tool);
            }
        }
        tools
    }

    /// The registry lookups' settings keys of the build tools present
    /// ([`is_lookups_key`]).
    pub fn lookups_keys(&self) -> Vec<&'static str> {
        self.0
            .iter()
            .filter_map(|row| row.build_tool.and_then(manifest_help_named))
            .map(|help| help.lookups_key)
            .collect()
    }

    /// What the build tool's tool is called here ([`build_tool_title`]).
    pub fn build_tool_title(&self) -> Option<(String, &'static str)> {
        build_tool_title(&self.build_tools())
    }

    /// The checkers of the languages present, each with its language, in
    /// the table's order.
    pub fn checkers(
        &self,
    ) -> impl Iterator<Item = (&'static Language, &'static weep_lsp::checker::Checker)> + '_ {
        self.0.iter().filter_map(|row| Some((*row, checker(row)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// A row with test runners (the web pack) and no build tool, checker,
    /// toolchain or adapter yet.
    fn web() -> &'static Language {
        weep_lang::language("typescript").unwrap()
    }

    fn rust() -> &'static Language {
        weep_lang::language("rust").unwrap()
    }

    #[test]
    fn rusts_row_reaches_todays_tools() {
        let runners: Vec<&str> = test_runners(rust()).map(|r| r.id).collect();
        assert_eq!(runners, ["libtest"]);
        assert_eq!(
            test_runner_of_run_type("cargo").map(|r| r.id),
            Some("libtest")
        );
        assert_eq!(build_tool(rust()).map(|t| t.id), Some("cargo"));
        assert_eq!(adapter_name("cargo"), Some(weep_dap::LLDB_DAP));
        assert!(debug_build("cargo").is_some());
        assert_eq!(
            manifest_help(Path::new("/w/a/Cargo.toml")).map(|h| h.build_tool),
            Some("cargo")
        );
        let kinds: Vec<&str> = toolchain_kinds().iter().map(|k| k.id).collect();
        assert_eq!(kinds, ["rust", "node"]);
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
            for (kind, name) in row.test_runners {
                assert!(
                    weep_run::testing::runner(name).is_some(),
                    "{}: no runner {name} for '{kind}' rows",
                    row.id
                );
            }
            if let Some(name) = row.build_tool {
                assert!(
                    build_tool(row).is_some(),
                    "{}: no build tool {name}",
                    row.id
                );
                assert!(!row.manifests.is_empty(), "{}: no manifest", row.id);
            }
            if let Some(name) = row.checker {
                let checker = checker(row).unwrap_or_else(|| panic!("{}: {name}", row.id));
                assert!(
                    row.servers.contains(&checker.server),
                    "{}: {name}'s server is not the row's",
                    row.id
                );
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
        let sql = weep_lang::language("sql").unwrap();
        assert!(test_runners(sql).next().is_none());
        assert!(test_runner_of_run_type("gradle").is_none());
        assert!(test_runner_of_run_type(COMMAND).is_none());
        // The web rows have a runner for each of their test types.
        let runners: Vec<&str> = test_runners(web()).map(|r| r.id).collect();
        assert_eq!(runners, ["vitest", "jest", "mocha", "node-test"]);
        assert_eq!(test_runner_of_run_type("jest").map(|r| r.id), Some("jest"));
        assert!(build_tool(web()).is_none());
        assert!(checker(web()).is_none());
        assert!(manifest_help(Path::new("/w/tsconfig.json")).is_none());
        assert!(manifest_help(Path::new("/w/Cargo.lock")).is_none());
        // A type no row has is no language's: not debugged, nothing built.
        for kind in ["gulp", "gradle", ""] {
            assert_eq!(adapter_name(kind), None, "{kind}");
            assert!(!debuggable(kind));
            assert!(debug_build(kind).is_none());
            assert!(build_tool_of_run_type(kind).is_none());
            assert_eq!(file_of_run_type(kind), None);
        }
    }

    /// The web pack's step 4: `package.json` reaches the second build
    /// tool and the second manifest help, each in its own crate, and the
    /// four web languages one toolchain kind.
    #[test]
    fn package_json_reaches_the_second_build_tool() {
        let js = weep_lang::language("javascript").unwrap();
        assert_eq!(build_tool(js).map(|t| t.id), Some("npm"));
        assert_eq!(build_tool_named("npm").map(|t| t.words.name), Some("npm"));
        assert_eq!(build_tool_named("cargo").map(|t| t.id), Some("cargo"));
        assert!(build_tool_named("gradle").is_none());
        let file = Path::new("/w/web/package.json");
        assert_eq!(manifest_help(file).map(|h| h.build_tool), Some("npm"));
        assert_eq!(
            manifest_help(file).map(|h| h.lookups_key),
            Some("weep.npm.registryLookups")
        );
        assert_eq!(build_tool_of_manifest(file).map(|t| t.id), Some("npm"));
        assert_eq!(
            build_tool_of_manifest(Path::new("/w/Cargo.toml")).map(|t| t.id),
            Some("cargo")
        );
        assert!(build_tool_of_manifest(Path::new("/w/package-lock.json")).is_none());
        // Fleet's `npm` and `node` rows are npm's kind of project's: run,
        // and debugged by the web languages' adapter, nothing built
        // first, JavaScript's icon.
        for kind in ["npm", "node"] {
            assert_eq!(build_tool_of_run_type(kind).map(|t| t.id), Some("npm"));
            assert_eq!(adapter_name(kind), Some(weep_dap::JS_DEBUG), "{kind}");
            assert!(debug_build(kind).is_none());
            assert_eq!(file_of_run_type(kind).as_deref(), Some("a.js"));
            // A `node` row may be Node's own test runner's (`--test`).
            let runner = test_runner_of_run_type(kind).map(|r| r.id);
            assert_eq!(runner, (kind == "node").then_some("node-test"), "{kind}");
        }
        // Coverage through the project's test runner (the web pack's
        // merge); no checker of its own, so that tool stays away.
        let here = present(&["package.json", "src/app.ts"]);
        assert!(here.has(Rung::BuildTool) && here.has(Rung::Coverage));
        assert!(!here.has(Rung::Checker));
        assert!(here.offers(Tool::Cargo) && here.offers(Tool::Coverage));
        let node = weep_toolchain::kind("node").unwrap();
        for path in ["a.js", "src/b.tsx", "c.mts", "d.cjs", "e.jsx"] {
            assert!(kind_owns(node, path) && node.owns(path), "{path}");
        }
        for path in ["package.json", "src/main.rs", "notes.md"] {
            assert!(!kind_owns(node, path), "{path}");
        }
    }

    #[test]
    fn the_build_tools_tool_is_called_by_the_build_tools_present() {
        let title = |paths: &[&str]| present(paths).build_tool_title();
        assert_eq!(title(&["README.md", "a.ts"]), None);
        assert_eq!(
            title(&["Cargo.toml"]),
            Some(("Cargo".to_string(), "weep/cargo"))
        );
        assert_eq!(
            title(&["web/package.json", "web/a.ts"]),
            Some(("npm".to_string(), "weep/npm"))
        );
        // Both, in the table's order, under the first's icon.
        assert_eq!(
            title(&["package.json", "Cargo.toml"]),
            Some(("Cargo and npm".to_string(), "weep/cargo"))
        );
        assert_eq!(
            build_tool_action_titles("npm"),
            [
                ("weep/build/jump-to-tool", "Jump to npm Tool".to_string()),
                ("weep/build/refresh", "Refresh npm Projects".to_string()),
            ]
        );
        // Every id it retitles is an action.
        for (id, _) in build_tool_action_titles("x") {
            assert!(crate::keymap::ACTION_IDS.contains(&id), "{id}");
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
        // The setting's values are the runners' own.
        assert_eq!(
            test_runner_variants(),
            [("cargo", "cargo test"), ("nextest", "cargo nextest")]
        );
        assert!(test_runner_for(COMMAND, &command("npm", &["test"])).is_none());
        // A language with several: each type's rows go to its own runner,
        // which says whether the command is a test run.
        let vitest = command("node", &["node_modules/vitest/vitest.mjs", "--run"]);
        let by = |kind: &str, command: &Command| test_runner_for(kind, command).map(|r| r.id);
        assert_eq!(by("vitest", &vitest), Some("vitest"));
        assert_eq!(by("jest", &vitest), None);
        assert_eq!(by(COMMAND, &vitest), Some("vitest"));
        assert_eq!(by("node", &command("node", &["--test"])), Some("node-test"));
        assert_eq!(by("node", &command("node", &["main.js"])), None);
        assert_eq!(test_runner_of(&test).map(|r| r.id), Some("libtest"));
        assert!(test_runner_of(&build).is_none());
    }

    #[test]
    fn manifests_are_found_at_the_root_and_below_it() {
        let found = |files: &[&str]| -> Vec<(&str, Vec<String>)> {
            build_tools_among(files)
                .into_iter()
                .map(|m| {
                    let paths = m.paths.iter().map(|p| p.display().to_string()).collect();
                    (m.tool.id, paths)
                })
                .collect()
        };
        assert_eq!(
            found(&["Cargo.toml", "README.md"]),
            [("cargo", vec!["Cargo.toml".to_string()])]
        );
        // A package in a folder below, beside a manifest no row reads.
        assert_eq!(
            found(&["go.mod", "Cargo.lock", "app/src/main.rs", "app/Cargo.toml"]),
            [("cargo", vec!["app/Cargo.toml".to_string()])]
        );
        assert!(found(&["go.mod", "Cargo.lock"]).is_empty());
        // The web pack: a repository with both shows both, each with its
        // own manifests, in the table's order.
        assert_eq!(
            found(&[
                "web/package.json",
                "Cargo.toml",
                "web/packages/ui/package.json",
                "package-lock.json"
            ]),
            [
                ("cargo", vec!["Cargo.toml".to_string()]),
                (
                    "npm",
                    vec![
                        "web/package.json".to_string(),
                        "web/packages/ui/package.json".to_string()
                    ]
                ),
            ]
        );
        assert!(found(&[]).is_empty());
        let dir = Scratch::new("root");
        assert!(root_files(dir.path()).is_empty());
        std::fs::write(dir.path().join("Cargo.toml"), "").unwrap();
        std::fs::create_dir(dir.path().join("src")).unwrap();
        assert_eq!(root_files(dir.path()), ["Cargo.toml"]);
    }

    /// The second user: a repository with two build tools shows both, each
    /// with its own manifests, and two languages naming one tool read it
    /// once.
    #[test]
    fn several_build_tools_are_read_side_by_side() {
        let files = [
            "web/package.json",
            "Cargo.toml",
            "package.json",
            "crates/a/Cargo.toml",
            "web/src/app.ts",
        ];
        let cargo: &[&str] = &["Cargo.toml"];
        let npm: &[&str] = &["package.json"];
        let found = manifests_among(&files, [("cargo", cargo), ("npm", npm), ("npm", npm)]);
        let found: Vec<(&str, Vec<&str>)> = found
            .iter()
            .map(|m| {
                (
                    m.tool,
                    m.paths.iter().map(|p| p.to_str().unwrap()).collect(),
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("cargo", vec!["Cargo.toml", "crates/a/Cargo.toml"]),
                ("npm", vec!["package.json", "web/package.json"]),
            ]
        );
        let go: &[&str] = &["go.mod"];
        assert_eq!(manifests_among(&files, [("go", go)]).len(), 0);
    }

    #[test]
    fn cargo_and_command_rows_are_debugged() {
        assert!(debuggable("cargo") && debuggable(COMMAND));
        assert!(debugs_its_language("cargo") && !debugs_its_language(COMMAND));
        assert_eq!(adapter_name(COMMAND), Some(weep_dap::NATIVE_ADAPTER));
        // A plain program is launched as it is.
        assert!(debug_build(COMMAND).is_none());
        // The refusal names the types of the languages present alone
        // (quiet): no web type in a Rust workspace, no `cargo` in a web
        // one, and a TypeScript file brings the JavaScript row's types.
        for (files, types) in [
            (&["src/main.rs"][..], "'cargo' and 'command'"),
            (&["main.c", "api.hpp"][..], "'command'"),
            (&["main.cpp", "Cargo.toml"][..], "'cargo' and 'command'"),
            (&["README.md"][..], "'command'"),
            (
                &["src/app.ts"][..],
                "'npm', 'node', 'nodeAttach', 'browser', 'vitest', 'jest', 'mocha' and 'command'",
            ),
        ] {
            assert_eq!(present(files).debug_types(), types);
            assert_eq!(
                adapter("gradle", "build all", &present(files)),
                Err(Refusal::Type(format!(
                    "WEEP debugs {types} configurations, not 'gradle' ('build all')"
                )))
            );
        }
        let (title, _) = Refusal::Adapter(String::new()).words();
        assert_eq!(title, "No debug adapter found");
    }

    #[test]
    fn a_tool_on_a_rung_waits_for_a_language_that_has_it() {
        let gated = [Tool::Tests, Tool::Coverage, Tool::Cargo];
        // What only a native debugger fills (web pack): gone where the
        // languages present are debugged by another adapter.
        let native = [Tool::Memory, Tool::Disassembly];
        // No file of a language with these rungs: none of the tools on
        // them, every other one. A web file brings the Tests tool alone
        // (its rows have test runners; the build tool comes with a
        // `package.json`) and takes the native debugger's.
        for (here, web) in [
            (present(&[]), false),
            (present(&["README.md", "data.sql"]), false),
            (present(&["README.md", "web/app.ts", "tsconfig.json"]), true),
        ] {
            for tool in Tool::ALL {
                let offered = !(gated.contains(&tool) || web && native.contains(&tool))
                    || (web && tool == Tool::Tests);
                assert_eq!(here.offers(tool), offered, "{tool:?}");
            }
            assert_eq!(here.has(Rung::TestRunner), web);
            assert!(!here.has(Rung::BuildTool));
            assert!(!here.has(Rung::Coverage));
            let hidden = here.hidden_actions();
            assert_eq!(
                hidden[..3],
                ["weep/build/", "weep/coverage/", "weep/linter/"]
            );
            assert_eq!(hidden.len(), if web { 7 } else { 3 });
            assert!(here.build_tools().is_empty() && here.checkers().next().is_none());
        }
        // A Rust file, or its manifest alone: all of today's.
        for here in [present(&["src/main.rs"]), present(&["Cargo.toml"])] {
            for tool in Tool::ALL {
                assert!(here.offers(tool), "{tool:?}");
            }
            assert!(here.hidden_actions().is_empty());
            let tools: Vec<&str> = here.build_tools().iter().map(|t| t.id).collect();
            assert_eq!(tools, ["cargo"]);
            let checkers: Vec<(&str, &str)> =
                here.checkers().map(|(row, c)| (row.id, c.id)).collect();
            assert_eq!(checkers, [("rust", "flycheck")]);
        }
    }

    /// Every id of a tool on a rung is under one of the starts, and Goto
    /// lists none of them where the rung is missing.
    #[test]
    fn a_rungs_actions_leave_goto_with_it() {
        use crate::keymap::ACTION_IDS;
        let own = |id: &&str| RUNG_ACTIONS.iter().any(|(start, _)| id.starts_with(start));
        let all: Vec<&str> = ACTION_IDS.iter().copied().filter(own).collect();
        assert_eq!(
            all,
            [
                "weep/linter/run",
                "weep/linter/cancel",
                "weep/linter/use-check",
                "weep/linter/use-clippy",
                "weep/debug/memory/jump-to-tool",
                "weep/debug/disassembly/jump-to-tool",
                "weep/debug/add-data-breakpoint",
                "weep/debug/show-in-memory",
                "weep/build/jump-to-tool",
                "weep/build/refresh",
                "weep/coverage/jump-to-tool",
                "weep/coverage/run",
                "weep/coverage/clear"
            ]
        );
        let listed = |here: &Present| -> usize {
            let hidden = here.hidden_actions();
            all.iter()
                .filter(|id| !hidden.iter().any(|start| id.starts_with(start)))
                .count()
        };
        assert_eq!(listed(&present(&["web/app.ts", "tsconfig.json"])), 0);
        // A `package.json`: the build tool's tool's two and coverage's
        // three (its test runner's coverage), nothing of the linter.
        assert_eq!(listed(&present(&["web/app.ts", "package.json"])), 5);
        assert_eq!(listed(&present(&["src/lib.rs"])), 13);
        // A folder of no language: the native debugger's four alone.
        assert_eq!(listed(&present(&["README.md"])), 4);
    }

    /// Web pack, lane `debug`.
    #[test]
    fn the_web_rows_are_debugged_by_their_own_adapter() {
        for id in [
            "typescript",
            "typescriptreact",
            "javascript",
            "javascriptreact",
        ] {
            let row = weep_lang::language(id).unwrap();
            assert_eq!(row.adapter, Some(weep_dap::JS_DEBUG), "{id}");
        }
        // Fleet's three types, read by the adapter's module, built by
        // nothing; and the other lanes' types (the web pack's merge), whose
        // run's command the module debugs, so no Debug row they show is
        // without a start.
        for kind in [
            "node",
            "nodeAttach",
            "browser",
            "npm",
            "vitest",
            "jest",
            "mocha",
        ] {
            assert_eq!(adapter_name(kind), Some(weep_dap::JS_DEBUG), "{kind}");
            assert!(debuggable(kind) && debugs_its_language(kind));
            assert!(debug_start(kind).is_some(), "{kind}");
            assert!(debug_build(kind).is_none());
        }
        // A row that is launched as a command has no such module.
        assert!(debug_start("cargo").is_none());
        assert!(debug_start(COMMAND).is_none());
    }

    #[test]
    fn a_native_debuggers_tools_wait_for_a_natively_debugged_language() {
        let native = |files: &[&str]| present(files).has(Rung::NativeDebug);
        assert!(native(&["app.ts", "lib.c"]));
        assert!(native(&["app.ts", "lib.cpp"]));
        // No language with an adapter: a `command` row is debugged natively.
        assert!(native(&[]));
        assert!(native(&["notes.md", "data.json"]));
        assert!(native(&["src/lib.rs"]));
        // Only languages another adapter debugs: nothing of LLDB's.
        assert!(!native(&["web/app.ts", "package.json"]));
        assert!(!native(&["main.js"]));
        assert!(native(&["main.js", "src/lib.rs"]));
        let js = present(&["main.js"]);
        assert!(!js.offers(Tool::Memory) && !js.offers(Tool::Disassembly));
        assert!(js.offers(Tool::Debug) && js.offers(Tool::Breakpoints));
        assert!(js.offers(Tool::ParallelStacks) && js.offers(Tool::DebuggerConsole));
        let hidden = js.hidden_actions();
        for id in [
            "weep/debug/memory/jump-to-tool",
            "weep/debug/disassembly/jump-to-tool",
            "weep/debug/add-data-breakpoint",
            "weep/debug/show-in-memory",
        ] {
            assert!(hidden.iter().any(|start| id.starts_with(start)), "{id}");
        }
        assert!(!hidden
            .iter()
            .any(|start| "weep/debug/parallel-stacks/jump-to-tool".starts_with(start)));
        let rust = present(&["src/lib.rs"]);
        assert!(rust.offers(Tool::Memory) && rust.offers(Tool::Disassembly));
        assert!(!rust
            .hidden_actions()
            .iter()
            .any(|s| s.starts_with("weep/debug/")));
    }

    #[test]
    fn a_command_row_gets_formatters_only_beside_their_language() {
        // A Rust file in the workspace: a program debugged through a
        // `command` row may be Rust's, as before the flag.
        assert!(command_formatters(&present(&["src/main.rs"])));
        assert!(command_formatters(&present(&["main.c", "Cargo.toml"])));
        assert!(command_formatters(&present(&["web/app.ts", "src/lib.rs"])));
        // None of it: a C or C++ program keeps LLDB's own summaries.
        assert!(!command_formatters(&present(&[])));
        assert!(!command_formatters(&present(&["main.c", "main.cpp"])));
        // Another language's adapter has none for a native program.
        assert!(!command_formatters(&present(&["app.ts", "package.json"])));
    }

    #[test]
    fn a_process_goes_to_the_adapter_of_a_language_present() {
        let root = Path::new("/w");
        // A Rust-only folder: every process is the native adapter's.
        assert!(attach_start(&present(&["src/lib.rs"]), "node", 7, root).is_none());
        // No JavaScript adapter on this machine: none either. With one, a
        // node process is its own, any other process is not.
        let js = present(&["main.js", "src/lib.rs"]);
        assert!(attach_start(&js, "cargo", 7, root).is_none());
        let found = attach_start(&js, "node", 7, root);
        let installed =
            weep_dap::find_adapter_in(weep_dap::JS_DEBUG, adapters_dir().as_deref()).is_some();
        assert_eq!(found.is_some(), installed);
        if let Some((adapter, start)) = found {
            assert_eq!(adapter.name, weep_dap::JS_DEBUG);
            assert!(start.is_attach());
        }
    }

    #[test]
    fn the_roots_own_files_count_before_the_index_has_them() {
        let dir = Scratch::new("coverage");
        let root = dir.path();
        assert!(!Present::at(root, &[]).offers(Tool::Cargo));
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        assert!(Present::at(root, &[]).offers(Tool::Cargo));
        assert!(Present::at(root, &[]).offers(Tool::Coverage));
        assert!(!Present::of(&[]).offers(Tool::Cargo));
    }
}
