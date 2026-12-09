//! libtest's side of the seam ([`super::runner`]): [`LIBTEST`], Rust's
//! runner, its [`TestPlan`] and how its names read ([`DIALECT`]).
//!
//! The command a test run really starts. A configuration says
//! `cargo test -p x -- name`; what runs has to report each test in a form
//! a program reads. On a stable toolchain libtest's JSON
//! (`--format=json -Z unstable-options`) is refused unless the test binary
//! itself runs with `RUSTC_BOOTSTRAP=1`. Three ways to get results, and the
//! one WEEP takes:
//!
//! - **A runner for the test binaries** ([`Reporting::Json`], with a
//!   helper). `--config target.<triple>.runner=[helper, --weep-test-runner]`
//!   makes cargo start each test binary through WEEP's helper, which sets
//!   the variable for that process alone and prints a marker line naming
//!   the binary ([`super::event::BINARY_MARKER`]). Doctests are run by
//!   rustdoc, which checks the flag itself, so the helper is `RUSTDOC`
//!   too and passes everything on to the real one. Nothing is rebuilt:
//!   the compiler never sees the variable. This is what WEEP does.
//! - **The variable on cargo itself.** One line, but every rustc of the
//!   build then accepts unstable features, and crates whose build scripts
//!   watch `RUSTC_BOOTSTRAP` are rebuilt, back and forth with every build
//!   from a terminal or from rust-analyzer. Not offered.
//! - **libtest's text** ([`Reporting::Human`]). Needs nothing and reads
//!   well enough (results, output of failed and passed tests, counts), but
//!   has no per-test time and names its binaries only on stderr. It is the
//!   fallback: without a helper, or when the runner cannot be WEEP's (a
//!   project's own `runner`, a run that says
//!   [`super::TestEvent::Unreadable`]).
//!
//! nextest has its own JSON (`--message-format libtest-json-plus` under
//! `NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1`) and needs no helper.
//!
//! The helper is a shell script on Unix ([`install_helper`]); anywhere,
//! a program that calls [`helper_main`] first thing (WEEP itself on
//! Windows) serves as one.

use super::event::{BinaryKind, Parser, BINARY_MARKER, DOC_MARKER};
use super::failure::{self, Location};
use super::runner::{Dialect, Plan, Prepared, Reader, Runner, TestId, TestPath};
use super::tree::TestTree;
use crate::config::{Command, RunConfig};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The helper's first argument as a runner; the test executable and its
/// arguments follow.
pub const RUNNER_FLAG: &str = "--weep-test-runner";
/// The rustdoc the helper stands in for (empty: the one on `PATH`); set
/// for the whole cargo invocation, next to `RUSTDOC`.
pub const RUSTDOC_VAR: &str = "WEEP_TEST_RUSTDOC";
/// Set by the helper for rustdoc and what it starts: a doctest's
/// executable gets no marker of its own.
const IN_RUSTDOC_VAR: &str = "WEEP_TEST_IN_RUSTDOC";

/// What starts the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// `cargo test`.
    Test,
    /// `cargo bench`.
    Bench,
    /// `cargo nextest run`.
    Nextest,
}

/// How the results come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reporting {
    /// libtest's JSON events (nextest's rendition for nextest).
    Json,
    /// libtest's text.
    Human,
}

/// A failed test of cargo's, as [`TestPlan::rerun_failed`] takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailedTest {
    pub package: Option<String>,
    pub binary: String,
    pub kind: BinaryKind,
    /// libtest's name.
    pub name: String,
}

impl FailedTest {
    /// The test of a tree's suite ([`super::Binary::suite`]).
    pub fn of(test: &TestId) -> FailedTest {
        FailedTest {
            package: test.suite.above.first().cloned(),
            binary: test.suite.name.clone(),
            kind: BinaryKind::of_word(test.suite.kind),
            name: test.name.clone(),
        }
    }
}

/// A doctest's name in parts: `a/src/lib.rs - module::add (line 7)`.
struct DocName<'a> {
    file: &'a str,
    /// `module::add`; empty for the crate's own documentation.
    item: &'a str,
    line: u32,
}

fn doc_name(name: &str) -> Option<DocName<'_>> {
    let (file, rest) = name.split_once(" - ")?;
    let rest = rest.strip_suffix(')')?;
    let (item, line) = rest.rsplit_once("(line ")?;
    Some(DocName {
        file,
        item: item.trim_end(),
        line: line.parse().ok()?,
    })
}

/// The file a doctest stands in, for a rerun's filter.
fn doc_file(name: &str) -> Option<&str> {
    doc_name(name).map(|d| d.file)
}

/// libtest's name in parts: the module path as groups and the test's own
/// name (`tests::nested::inner`); a doctest (`a/src/lib.rs - m::add (line
/// 7)`) under its item's path, named by item and line, standing at its
/// file's line.
pub fn test_path(name: &str) -> TestPath {
    let Some(doc) = doc_name(name) else {
        return TestPath::split(name, "::");
    };
    let mut groups: Vec<String> = doc
        .item
        .split("::")
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let leaf = match groups.pop() {
        Some(item) => format!("{item} (line {})", doc.line),
        None => format!("(line {})", doc.line),
    };
    TestPath {
        groups,
        leaf,
        location: Some(Location {
            path: doc.file.to_string(),
            line: doc.line,
            column: 1,
        }),
    }
}

/// How libtest's tests read: `::` paths and doctests' names, Rust's
/// panics and `assert_eq!`'s two sides.
pub const DIALECT: Dialect = Dialect {
    path: test_path,
    failure: failure::failure,
    texts: failure::texts,
    sides: ("left", "right"),
    bench_unit: "ns/iter",
};

/// What the machine offers a run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    /// The helper program ([`install_helper`], or one calling
    /// [`helper_main`]); without one cargo's tests report as text.
    pub helper: Option<PathBuf>,
    /// The host's target triple ([`host_triple`]), which the runner is
    /// set for when the arguments name no `--target`.
    pub triple: Option<String>,
}

/// One argument of a command line with the value it takes, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Word {
    /// As written: `--bin x` is two tokens, `--bin=x` one.
    tokens: Vec<String>,
    /// `--bin`; `None` for a positional argument.
    flag: Option<String>,
    value: Option<String>,
}

/// cargo's flags that take a value (and nextest's own).
const CARGO_VALUES: &[&str] = &[
    "-p",
    "--package",
    "--bin",
    "--example",
    "--test",
    "--bench",
    "-F",
    "--features",
    "--target",
    "--target-dir",
    "--profile",
    "-j",
    "--jobs",
    "--manifest-path",
    "--color",
    "--config",
    "-Z",
    "-C",
    "--exclude",
    "--lockfile-path",
    "--message-format",
    // nextest
    "-E",
    "--filterset",
    "-P",
    "--cargo-profile",
    "--partition",
    "--test-threads",
    "--retries",
    "--max-fail",
    "--run-ignored",
    "--failure-output",
    "--success-output",
    "--status-level",
    "--final-status-level",
    "--cargo-message-format",
    "--message-format-version",
    "--config-file",
    "--tool-config-file",
    "--archive-file",
    "--archive-format",
    "--extract-to",
    "--workspace-remap",
    "--target-dir-remap",
    "--show-progress",
    "--no-tests",
    "--build-jobs",
    "--user-config-file",
];

/// libtest's flags that take a value.
const LIBTEST_VALUES: &[&str] = &[
    "--skip",
    "--test-threads",
    "--format",
    "--color",
    "--logfile",
    "-Z",
    "--shuffle-seed",
];

/// The flags that choose packages and targets, which a rerun of the
/// failed tests replaces.
const SELECTORS: &[&str] = &[
    "-p",
    "--package",
    "--workspace",
    "--all",
    "--exclude",
    "--lib",
    "--bins",
    "--bin",
    "--tests",
    "--test",
    "--benches",
    "--bench",
    "--examples",
    "--example",
    "--doc",
    "--all-targets",
    "-E",
    "--filterset",
];

fn words(args: &[String], values: &[&str]) -> Vec<Word> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if !arg.starts_with('-') || arg == "-" {
            out.push(Word {
                tokens: vec![arg.clone()],
                flag: None,
                value: None,
            });
            continue;
        }
        if let Some((flag, value)) = arg.split_once('=').filter(|(f, _)| f.starts_with("--")) {
            out.push(Word {
                tokens: vec![arg.clone()],
                flag: Some(flag.to_string()),
                value: Some(value.to_string()),
            });
            continue;
        }
        let mut word = Word {
            tokens: vec![arg.clone()],
            flag: Some(arg.clone()),
            value: None,
        };
        if values.contains(&arg.as_str()) && i < args.len() {
            word.tokens.push(args[i].clone());
            word.value = Some(args[i].clone());
            i += 1;
        }
        out.push(word);
    }
    out
}

fn is_flag(word: &Word, names: &[&str]) -> bool {
    word.flag.as_deref().is_some_and(|f| names.contains(&f))
}

fn tokens(words: &[Word]) -> impl Iterator<Item = String> + '_ {
    words.iter().flat_map(|w| w.tokens.iter().cloned())
}

/// A test run's arguments in parts.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Invocation {
    /// A toolchain (`+nightly`) and cargo's own flags before the subcommand.
    pre: Vec<String>,
    /// `test`, `t`, `bench`, or `nextest run`, as written.
    sub: Vec<String>,
    tool: Tool,
    /// Between the subcommand and `--`.
    head: Vec<Word>,
    /// After `--`: the test binaries' arguments.
    tail: Vec<Word>,
}

impl Invocation {
    fn parse(args: &[String]) -> Option<Invocation> {
        let mut i = 0;
        while i < args.len() && (args[i].starts_with('+') || args[i].starts_with('-')) {
            if CARGO_VALUES.contains(&args[i].as_str()) {
                i += 1;
            }
            i += 1;
        }
        let pre = args.get(..i)?.to_vec();
        let (tool, len) = match args.get(i).map(String::as_str)? {
            "test" | "t" => (Tool::Test, 1),
            "bench" => (Tool::Bench, 1),
            "nextest" if matches!(args.get(i + 1).map(String::as_str), Some("run" | "r")) => {
                (Tool::Nextest, 2)
            }
            _ => return None,
        };
        let rest = &args[i + len..];
        let split = rest.iter().position(|a| a == "--");
        let (head, tail) = match split {
            Some(at) => (&rest[..at], &rest[at + 1..]),
            None => (rest, &rest[rest.len()..]),
        };
        Some(Invocation {
            pre,
            sub: args[i..i + len].to_vec(),
            tool,
            head: words(head, CARGO_VALUES),
            tail: words(tail, LIBTEST_VALUES),
        })
    }

    fn head_has(&self, names: &[&str]) -> bool {
        self.head.iter().any(|w| is_flag(w, names))
    }
}

fn is_cargo(program: &str) -> bool {
    Path::new(program)
        .file_stem()
        .is_some_and(|stem| stem == "cargo")
}

/// Whether `command` runs tests in a way the Tests tool follows:
/// `cargo test`, `cargo bench` or `cargo nextest run`.
pub fn is_test(command: &Command) -> bool {
    is_cargo(&command.program) && Invocation::parse(&command.args).is_some()
}

/// The same tests through nextest (`weep.tests.runner`): `cargo test ...`
/// as `cargo nextest run ...`, cargo's flags under the names nextest has
/// for them (`--profile` is `--cargo-profile`, `--jobs` is `--build-jobs`)
/// and of libtest's arguments those nextest takes. `None` for what
/// nextest cannot run: doctests (`--doc`), benches, anything that is not
/// `cargo test`.
pub fn to_nextest(command: &Command) -> Option<Command> {
    if !is_cargo(&command.program) {
        return None;
    }
    let inv = Invocation::parse(&command.args)?;
    if inv.tool != Tool::Test || inv.head_has(&["--doc"]) {
        return None;
    }
    let mut args = inv.pre.clone();
    args.extend(["nextest", "run"].map(String::from));
    for word in &inv.head {
        let renamed = match word.flag.as_deref() {
            Some("--profile") => Some("--cargo-profile"),
            Some("-j" | "--jobs") => Some("--build-jobs"),
            Some("--message-format") => continue,
            _ => None,
        };
        match (renamed, &word.value) {
            (Some(flag), Some(value)) => {
                args.push(flag.to_string());
                args.push(value.clone());
            }
            _ => args.extend(word.tokens.iter().cloned()),
        }
    }
    let mut tail = Vec::new();
    for word in &inv.tail {
        match word.flag.as_deref() {
            None | Some("--exact" | "--ignored" | "--include-ignored" | "--skip") => {
                tail.extend(word.tokens.iter().cloned())
            }
            Some("--nocapture" | "--no-capture") => args.push("--no-capture".into()),
            Some("--test-threads") => {
                if let Some(threads) = &word.value {
                    args.push("--test-threads".into());
                    args.push(threads.clone());
                }
            }
            _ => {}
        }
    }
    if !tail.is_empty() {
        args.push("--".into());
        args.extend(tail);
    }
    Some(Command {
        program: command.program.clone(),
        display: display(&command.program, &args),
        args,
        cwd: command.cwd.clone(),
        env: command.env.clone(),
    })
}

/// A test run: the command to start and how to read it.
#[derive(Clone, Debug, PartialEq)]
pub struct TestPlan {
    /// What to start ([`crate::Run::spawn`]).
    pub command: Command,
    pub tool: Tool,
    pub reporting: Reporting,
    /// The run only names the tests (`--list`).
    pub listing: bool,
    /// The configuration's own command, which the plan was made from.
    pub source: Command,
    setup: Setup,
    invocation: Invocation,
}

/// The arguments as one line, quoted where a shell would need it.
fn display(program: &str, args: &[String]) -> String {
    let quote = |arg: &str| {
        let plain = !arg.is_empty()
            && arg
                .chars()
                .all(|c| c.is_alphanumeric() || "-_=./:,+@%".contains(c));
        if plain {
            arg.to_string()
        } else {
            format!("'{}'", arg.replace('\'', "'\\''"))
        }
    };
    std::iter::once(program.to_string())
        .chain(args.iter().map(|a| quote(a)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A TOML string: literal when it can be, so that a Windows path stays
/// readable.
fn toml_string(text: &str) -> String {
    if !text.contains('\'') && !text.chars().any(char::is_control) {
        return format!("'{text}'");
    }
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl TestPlan {
    /// The plan for a configuration's resolved `command`
    /// ([`crate::RunConfig::command`]); `None` when it runs no tests
    /// ([`is_test`]). cargo's tests report as JSON when `setup` has a
    /// helper, else as text; nextest's always as JSON.
    pub fn new(command: &Command, setup: &Setup) -> Option<TestPlan> {
        if !is_cargo(&command.program) {
            return None;
        }
        let invocation = Invocation::parse(&command.args)?;
        Some(Self::build(command, setup, invocation, false))
    }

    /// The same run reported as text: for a run whose test binaries
    /// refused the JSON flags ([`super::TestTree::unreadable`]).
    pub fn human(&self) -> TestPlan {
        Self::build(
            &self.source,
            &Setup::default(),
            self.invocation.clone(),
            false,
        )
    }

    /// Whether a run of this plan can be followed by one of its failed
    /// tests alone ([`TestPlan::rerun_failed`]): not a bench's.
    pub fn reruns_failed(&self) -> bool {
        self.tool != Tool::Bench
    }

    /// The same run in another form, with what to tell, when this one's
    /// results could not be read as `tree` has them: libtest's text where
    /// the test binaries refused the JSON flags
    /// ([`super::TestTree::unreadable`]).
    pub fn fallback(&self, tree: &TestTree) -> Option<(TestPlan, &'static str)> {
        (tree.unreadable() && self.reporting == Reporting::Json).then(|| {
            (
                self.human(),
                "The test binaries refused libtest's JSON flags; running again in the text format.",
            )
        })
    }

    /// The run that names this plan's tests without running them
    /// (`--list`), each with its place in the source. Only cargo's tests
    /// with a helper have one.
    pub fn list(&self) -> Option<TestPlan> {
        (self.tool == Tool::Test && self.reporting == Reporting::Json && !self.listing)
            .then(|| Self::build(&self.source, &self.setup, self.invocation.clone(), true))
    }

    /// A parser for this run's output.
    pub fn parser(&self) -> Parser {
        Parser::new(
            self.reporting == Reporting::Json && self.tool != Tool::Nextest,
            self.tool == Tool::Nextest,
        )
    }

    fn build(source: &Command, setup: &Setup, invocation: Invocation, listing: bool) -> TestPlan {
        let tool = invocation.tool;
        let reporting = if tool == Tool::Nextest || setup.helper.is_some() {
            Reporting::Json
        } else {
            Reporting::Human
        };
        let mut env = source.env.clone();
        let mut args = invocation.pre.clone();
        args.extend(invocation.sub.iter().cloned());
        // The run prints its own formats.
        let head: Vec<Word> = invocation
            .head
            .iter()
            .filter(|w| !is_flag(w, &["--message-format"]))
            .cloned()
            .collect();
        args.extend(tokens(&head));
        let mut tail: Vec<Word> = invocation.tail.clone();
        match tool {
            Tool::Nextest => {
                if !invocation.head_has(&["--no-fail-fast", "--fail-fast", "--max-fail"]) {
                    args.push("--no-fail-fast".into());
                }
                args.push("--message-format".into());
                args.push("libtest-json-plus".into());
                env.retain(|(k, _)| k != "NEXTEST_EXPERIMENTAL_LIBTEST_JSON");
                env.push(("NEXTEST_EXPERIMENTAL_LIBTEST_JSON".into(), "1".into()));
            }
            Tool::Test | Tool::Bench => {
                // One binary's failure must not hide the others' tests.
                if !invocation.head_has(&["--no-fail-fast", "--no-run"]) {
                    args.push("--no-fail-fast".into());
                }
                // The artifacts say which package and target a binary is.
                args.push("--message-format=json-render-diagnostics".into());
                // What would change the format, or what the run adds itself.
                tail.retain(|w| {
                    let formats = is_flag(
                        w,
                        &[
                            "--format",
                            "-q",
                            "--quiet",
                            "--show-output",
                            "--report-time",
                            "--list",
                        ],
                    );
                    let unstable = w.tokens == ["-Zunstable-options"]
                        || (is_flag(w, &["-Z"]) && w.value.as_deref() == Some("unstable-options"));
                    !formats && !unstable
                });
                if let (Reporting::Json, Some(helper)) = (reporting, &setup.helper) {
                    let helper = helper.to_string_lossy().into_owned();
                    let target = invocation
                        .head
                        .iter()
                        .find(|w| is_flag(w, &["--target"]))
                        .and_then(|w| w.value.clone())
                        .filter(|t| !t.ends_with(".json"))
                        .or_else(|| setup.triple.clone());
                    let key = match target {
                        Some(triple) => format!("target.{triple}.runner"),
                        None => "target.'cfg(all())'.runner".to_string(),
                    };
                    args.push("--config".into());
                    args.push(format!(
                        "{key}=[{}, {}]",
                        toml_string(&helper),
                        toml_string(RUNNER_FLAG)
                    ));
                    let real = source
                        .env
                        .iter()
                        .find(|(k, _)| k == "RUSTDOC")
                        .map(|(_, v)| v.clone())
                        .or_else(|| std::env::var("RUSTDOC").ok())
                        .unwrap_or_default();
                    env.retain(|(k, _)| k != "RUSTDOC" && k != RUSTDOC_VAR);
                    env.push(("RUSTDOC".into(), helper));
                    env.push((RUSTDOC_VAR.into(), real));
                }
            }
        }
        let mut after: Vec<String> = tokens(&tail).collect();
        if tool != Tool::Nextest {
            match (reporting, listing) {
                (Reporting::Json, true) => after.extend(
                    ["--list", "--format=json", "-Z", "unstable-options"].map(String::from),
                ),
                (Reporting::Json, false) => after.extend(
                    [
                        "--format=json",
                        "-Z",
                        "unstable-options",
                        "--show-output",
                        "--report-time",
                    ]
                    .map(String::from),
                ),
                (Reporting::Human, _) => after.push("--show-output".into()),
            }
        }
        if !after.is_empty() {
            args.push("--".into());
            args.extend(after);
        }
        TestPlan {
            command: Command {
                program: source.program.clone(),
                display: display(&source.program, &args),
                args,
                cwd: source.cwd.clone(),
                env,
            },
            tool,
            reporting,
            listing,
            source: source.clone(),
            setup: setup.clone(),
            invocation,
        }
    }

    /// The run of only `failed` ([`super::TestTree::failed`], each through
    /// [`FailedTest::of`]), as one
    /// command however many binaries and packages they are in; `None`
    /// without any, or for benches.
    ///
    /// cargo: the packages by `-p`, the targets by `--lib`, `--test x`
    /// and the like, the tests by name with `--exact`; every chosen binary
    /// gets every name and runs those it has. Doctests cannot be chosen
    /// next to other targets, so with one among them all targets of the
    /// packages run. rustdoc splits its filters at spaces, which every
    /// doctest's name has: a failed doctest's file is rerun whole, and
    /// without the helper (which takes `--exact` away for rustdoc) the
    /// other names are then no longer exact either.
    ///
    /// nextest: one filterset naming each test with its binary.
    pub fn rerun_failed(&self, failed: &[FailedTest]) -> Option<TestPlan> {
        if failed.is_empty() || self.tool == Tool::Bench {
            return None;
        }
        let inv = &self.invocation;
        let known = failed.iter().all(|f| f.package.is_some());
        let mut packages: Vec<&str> = failed.iter().filter_map(|f| f.package.as_deref()).collect();
        packages.sort_unstable();
        packages.dedup();
        // The first positional argument of `cargo test` is a filter.
        let keeps = |w: &Word| w.flag.is_some() && !(known && is_flag(w, SELECTORS));
        let mut args = inv.pre.clone();
        args.extend(inv.sub.iter().cloned());
        let kept_tail = inv
            .tail
            .iter()
            .filter(|w| w.flag.is_some() && !is_flag(w, &["--exact", "--skip"]));
        if self.tool == Tool::Nextest {
            let head = inv
                .head
                .iter()
                .filter(|w| w.flag.is_some() && !is_flag(w, SELECTORS));
            args.extend(head.flat_map(|w| w.tokens.iter().cloned()));
            let mut tests: Vec<String> = failed
                .iter()
                .filter(|f| f.kind != BinaryKind::Doc)
                .map(|f| {
                    let package = f
                        .package
                        .as_ref()
                        .map(|p| format!("package(={p}) & "))
                        .unwrap_or_default();
                    format!("({package}binary(={}) & test(={}))", f.binary, f.name)
                })
                .collect();
            tests.dedup();
            if tests.is_empty() {
                return None;
            }
            args.push("-E".into());
            args.push(tests.join(" | "));
            let tail: Vec<String> = kept_tail.flat_map(|w| w.tokens.iter().cloned()).collect();
            if !tail.is_empty() {
                args.push("--".into());
                args.extend(tail);
            }
        } else {
            args.extend(
                inv.head
                    .iter()
                    .filter(|w| keeps(w))
                    .flat_map(|w| w.tokens.iter().cloned()),
            );
            let docs = failed.iter().any(|f| f.kind == BinaryKind::Doc);
            let only_docs = failed.iter().all(|f| f.kind == BinaryKind::Doc);
            if known {
                for package in &packages {
                    args.push("-p".into());
                    args.push(package.to_string());
                }
                let mut targets: Vec<(BinaryKind, &str)> =
                    failed.iter().map(|f| (f.kind, f.binary.as_str())).collect();
                targets.sort_unstable();
                targets.dedup();
                if only_docs {
                    args.push("--doc".into());
                } else if !docs && targets.iter().all(|(k, _)| *k != BinaryKind::Unknown) {
                    if targets.iter().any(|(k, _)| *k == BinaryKind::Lib) {
                        args.push("--lib".into());
                    }
                    for (kind, name) in targets {
                        let flag = match kind {
                            BinaryKind::Bin => "--bin",
                            BinaryKind::Test => "--test",
                            BinaryKind::Bench => "--bench",
                            BinaryKind::Example => "--example",
                            BinaryKind::Lib | BinaryKind::Doc | BinaryKind::Unknown => continue,
                        };
                        args.push(flag.into());
                        args.push(name.to_string());
                    }
                }
            }
            let mut names: Vec<&str> = failed
                .iter()
                .map(|f| match f.kind {
                    BinaryKind::Doc => doc_file(&f.name).unwrap_or(&f.name),
                    _ => f.name.as_str(),
                })
                // rustdoc would split it into filters of their own.
                .filter(|n| !n.contains(char::is_whitespace))
                .collect();
            names.sort_unstable();
            names.dedup();
            args.push("--".into());
            args.extend(names.into_iter().map(str::to_string));
            let json = self.reporting == Reporting::Json;
            if !only_docs && (!docs || json) {
                args.push("--exact".into());
            }
            args.extend(kept_tail.flat_map(|w| w.tokens.iter().cloned()));
        }
        let source = Command {
            program: self.source.program.clone(),
            display: display(&self.source.program, &args),
            args,
            cwd: self.source.cwd.clone(),
            env: self.source.env.clone(),
        };
        let invocation = Invocation::parse(&source.args)?;
        Some(Self::build(&source, &self.setup, invocation, false))
    }
}

impl Plan for TestPlan {
    fn command(&self) -> &Command {
        &self.command
    }

    fn source(&self) -> &Command {
        &self.source
    }

    fn reader(&self) -> Box<dyn Reader> {
        Box::new(self.parser())
    }

    fn dialect(&self) -> Dialect {
        DIALECT
    }

    fn reruns_failed(&self) -> bool {
        TestPlan::reruns_failed(self)
    }

    fn rerun_failed(&self, failed: &[TestId]) -> Option<Box<dyn Plan>> {
        let failed: Vec<FailedTest> = failed.iter().map(FailedTest::of).collect();
        let plan = TestPlan::rerun_failed(self, &failed)?;
        Some(Box::new(plan))
    }

    fn fallback(&self, tree: &TestTree) -> Option<(Box<dyn Plan>, String)> {
        let (plan, note) = TestPlan::fallback(self, tree)?;
        Some((Box::new(plan), note.to_string()))
    }

    fn list(&self) -> Option<Box<dyn Plan>> {
        let plan = TestPlan::list(self)?;
        Some(Box::new(plan))
    }

    fn boxed(&self) -> Box<dyn Plan> {
        Box::new(self.clone())
    }
}

/// Rust's: `cargo test`, `cargo bench` and `cargo nextest run`, read as
/// libtest's JSON or text, or nextest's JSON.
pub const LIBTEST: Runner = Runner {
    id: "libtest",
    is_test,
    variants: &[("cargo", "cargo test"), ("nextest", "cargo nextest")],
    prepare,
    setup: |cache, own, command| Prepared::new(setup(cache, own, command)),
    reruns_failed: true,
    plan: |command, prepared| {
        let none = Setup::default();
        let plan = TestPlan::new(command, prepared.get::<Setup>().unwrap_or(&none))?;
        Some(Box::new(plan))
    },
    debug_one: |origin, test| debug_one(origin, &FailedTest::of(test)),
    // rust-analyzer names a file's tests (its runnables).
    claims_source: |_| None,
    from_source: |_, _, _| Vec::new(),
};

/// `command` with the tests' output captured: without `--nocapture` among
/// the test binary's arguments. rust-analyzer ends every runnable of a
/// source file's run icon in it, and with it libtest hands a failed test's
/// panic to the console instead of the test: the output pane would say "No
/// output" and the assert would have no comparison. The Tests tool shows
/// each test's output itself (`--show-output`), so nothing is lost.
pub fn captured(command: &Command) -> Command {
    let mut command = command.clone();
    if let Some(separator) = command.args.iter().position(|a| a == "--") {
        let mut tail = command.args.split_off(separator + 1);
        tail.retain(|a| a != "--nocapture" && a != "--no-capture");
        if tail.is_empty() {
            // Nothing left for the test binary: no bare `--`.
            command.args.pop();
        }
        command.args.extend(tail);
    }
    command
}

/// [`Runner::prepare`]: [`captured`], and under `weep.tests.runner` =
/// `nextest` its nextest form where nextest can run it ([`to_nextest`]).
fn prepare(command: &Command, variant: Option<&str>) -> Command {
    let command = captured(command);
    match variant {
        Some("nextest") => to_nextest(&command).unwrap_or(command),
        _ => command,
    }
}

/// [`Runner::setup`]: the helper, written into the cache folder where a
/// shell runs the script, else WEEP itself ([`helper_main`]), and the
/// host's triple for its runner.
fn setup(cache: Option<&Path>, own: Option<&Path>, command: &Command) -> Setup {
    let helper = if cfg!(unix) {
        cache.and_then(|dir| install_helper(dir).ok())
    } else {
        // No shell script there: WEEP answers as the helper itself.
        own.map(Path::to_path_buf)
    };
    // The triple is only for the helper's runner.
    let triple = helper.as_ref().and_then(|_| host_triple(command));
    Setup { helper, triple }
}

/// [`Runner::debug_one`]: `cargo test` narrowed to the test's package,
/// target and exact name, which the debugger builds and launches. `None`
/// where no executable is left to launch (a doctest) or the run is not
/// cargo's own tests.
fn debug_one(origin: &Command, test: &FailedTest) -> Option<RunConfig> {
    if matches!(test.kind, BinaryKind::Doc | BinaryKind::Unknown) || test.package.is_none() {
        return None;
    }
    let plan = TestPlan::new(origin, &Default::default())?;
    if plan.tool != Tool::Test {
        return None;
    }
    let one = plan.rerun_failed(std::slice::from_ref(test))?.source;
    Some(RunConfig {
        name: format!("test {}", test.name),
        kind: "cargo".into(),
        program: None,
        args: Vec::new(),
        cargo_args: one.args,
        working_dir: Some(one.cwd.to_string_lossy().into_owned()),
        environment: one.env.into_iter().collect(),
        environment_file: None,
        depends_on: Vec::new(),
        allow_parallel_run: false,
        rest: Default::default(),
        line: None,
    })
}

/// The host's target triple, from `rustc -vV` run as `command` would run
/// cargo (its directory and environment). Starts a process: ask once.
pub fn host_triple(command: &Command) -> Option<String> {
    // M10: the rustc of the toolchain chosen for the folder.
    let mut rustc = weep_toolchain::command("rustc", &["-vV"], &command.cwd);
    rustc
        .current_dir(&command.cwd)
        .envs(command.env.iter().map(|(k, v)| (k, v)))
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        rustc.creation_flags(0x0800_0000);
    }
    let output = rustc.output().ok()?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("host: "))
        .map(|t| t.trim().to_string())
}

/// The helper as a shell script: what [`helper_main`] does.
pub const HELPER_SCRIPT: &str = r#"#!/bin/sh
# WEEP's test helper (weep-run, testing/command.rs). cargo starts each test
# binary through it (`<helper> --weep-test-runner <executable> <args>`) and
# runs it in place of rustdoc. It names the binary on stdout and gives the
# test process RUSTC_BOOTSTRAP=1, which libtest's JSON output needs on a
# stable toolchain.
if [ "$1" = "--weep-test-runner" ]; then
  shift
  if [ -z "$WEEP_TEST_IN_RUSTDOC" ]; then
    printf '##weep-test-binary\t%s\t%s\t%s\n' "$CARGO_PKG_NAME" "$CARGO_MANIFEST_DIR" "$1"
  fi
  if [ -n "$WEEP_TEST_RUSTDOC" ]; then
    RUSTDOC=$WEEP_TEST_RUSTDOC
    export RUSTDOC
  else
    unset RUSTDOC
  fi
  unset WEEP_TEST_RUSTDOC WEEP_TEST_IN_RUSTDOC
  RUSTC_BOOTSTRAP=1 exec "$@"
fi
real=${WEEP_TEST_RUSTDOC:-rustdoc}
testing=
for a in "$@"; do
  if [ "$a" = "--test" ]; then testing=1; fi
done
if [ -z "$testing" ]; then
  exec "$real" "$@"
fi
printf '##weep-test-doc\t%s\t%s\t%s\n' "$CARGO_PKG_NAME" "$CARGO_MANIFEST_DIR" "$CARGO_CRATE_NAME"
# rustdoc splits a filter at its spaces, so no doctest's name is ever
# matched exactly: `--exact` is for the other binaries of the run.
n=$#
while [ "$n" -gt 0 ]; do
  a=$1
  shift
  n=$((n - 1))
  if [ "$a" = "--test-args" ] && [ "$n" -gt 0 ] && [ "$1" = "--exact" ]; then
    shift
    n=$((n - 1))
    continue
  fi
  set -- "$@" "$a"
done
WEEP_TEST_IN_RUSTDOC=1 RUSTC_BOOTSTRAP=1 exec "$real" "$@"
"#;

/// Writes [`HELPER_SCRIPT`] into `dir` (made if missing) as an executable
/// file and gives its path; a file that is already right is left alone.
/// Unix only: elsewhere the helper is a program calling [`helper_main`].
pub fn install_helper(dir: &Path) -> Result<PathBuf, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("weep-test-helper");
        let executable =
            |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o111 == 0o111);
        if std::fs::read_to_string(&path).is_ok_and(|text| text == HELPER_SCRIPT)
            && executable(&path)
        {
            return Ok(path);
        }
        let error = |e: std::io::Error| format!("{}: {e}", path.display());
        std::fs::create_dir_all(dir).map_err(error)?;
        // Whole or not at all: another window may start a run meanwhile.
        let temp = dir.join(format!("weep-test-helper.{}", std::process::id()));
        std::fs::write(&temp, HELPER_SCRIPT).map_err(error)?;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755)).map_err(error)?;
        std::fs::rename(&temp, &path).map_err(error)?;
        Ok(path)
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Err("the test helper script needs a Unix shell".into())
    }
}

/// What the helper does with its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
struct HelperCall {
    /// The line to print on stdout first.
    marker: Option<String>,
    program: OsString,
    args: Vec<OsString>,
    set: Vec<(&'static str, OsString)>,
    unset: Vec<&'static str>,
}

fn helper_call(args: &[OsString], var: &dyn Fn(&str) -> Option<OsString>) -> Option<HelperCall> {
    let text = |name: &str| {
        var(name)
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let real = var(RUSTDOC_VAR).filter(|v| !v.is_empty());
    if args.first().is_some_and(|a| a == RUNNER_FLAG) {
        let program = args.get(1)?.clone();
        let marker = var(IN_RUSTDOC_VAR).is_none().then(|| {
            format!(
                "{BINARY_MARKER}\t{}\t{}\t{}",
                text("CARGO_PKG_NAME"),
                text("CARGO_MANIFEST_DIR"),
                program.to_string_lossy()
            )
        });
        let mut set = vec![("RUSTC_BOOTSTRAP", OsString::from("1"))];
        let mut unset = vec![RUSTDOC_VAR, IN_RUSTDOC_VAR];
        match real {
            Some(real) => set.push(("RUSTDOC", real)),
            None => unset.push("RUSTDOC"),
        }
        return Some(HelperCall {
            marker,
            program,
            args: args[2..].to_vec(),
            set,
            unset,
        });
    }
    // As rustdoc only inside a test run, which sets the variable.
    var(RUSTDOC_VAR)?;
    let program = real.unwrap_or_else(|| OsString::from("rustdoc"));
    if !args.iter().any(|a| a == "--test") {
        return Some(HelperCall {
            marker: None,
            program,
            args: args.to_vec(),
            set: Vec::new(),
            unset: Vec::new(),
        });
    }
    let mut kept = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--test-args" && args.get(i + 1).is_some_and(|a| a == "--exact") {
            i += 2;
            continue;
        }
        kept.push(args[i].clone());
        i += 1;
    }
    Some(HelperCall {
        marker: Some(format!(
            "{DOC_MARKER}\t{}\t{}\t{}",
            text("CARGO_PKG_NAME"),
            text("CARGO_MANIFEST_DIR"),
            text("CARGO_CRATE_NAME")
        )),
        program,
        args: kept,
        set: vec![
            ("RUSTC_BOOTSTRAP", OsString::from("1")),
            (IN_RUSTDOC_VAR, OsString::from("1")),
        ],
        unset: Vec::new(),
    })
}

/// For a program that is its own test helper (WEEP on Windows, where
/// there is no shell script): call it first thing in `main` with the
/// arguments after the program's name. `None` means this is no helper
/// call and the program goes on as itself; otherwise the helper's work is
/// done and the value is the exit code to end with.
///
/// It is a helper call when the first argument is [`RUNNER_FLAG`] (cargo
/// running a test binary) or when [`RUSTDOC_VAR`] is set (cargo running
/// the program as `RUSTDOC`). The test process itself gets neither
/// variable, so a test that starts the program gets the program.
pub fn helper_main(args: &[OsString]) -> Option<i32> {
    let call = helper_call(args, &|name| std::env::var_os(name))?;
    if let Some(marker) = &call.marker {
        use std::io::Write;
        let mut stdout = std::io::stdout();
        let _ = writeln!(stdout, "{marker}");
        let _ = stdout.flush();
    }
    let mut command = std::process::Command::new(&call.program);
    command.args(&call.args);
    for (name, value) in &call.set {
        command.env(name, value);
    }
    for name in &call.unset {
        command.env_remove(name);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = command.exec();
        eprintln!("{}: {error}", call.program.to_string_lossy());
        Some(127)
    }
    #[cfg(not(unix))]
    {
        match command.status() {
            Ok(status) => Some(status.code().unwrap_or(1)),
            Err(error) => {
                eprintln!("{}: {error}", call.program.to_string_lossy());
                Some(127)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{runner, runners};

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn a_runner_is_found_by_the_tables_name() {
        assert_eq!(runner("libtest").map(|r| r.id), Some("libtest"));
        assert!(runner("pytest").is_none());
        let libtest = runner("libtest").unwrap();
        assert!((libtest.is_test)(&cargo(&["test", "-p", "x"])));
        assert!(!(libtest.is_test)(&cargo(&["build"])));
        // What the runner prepared is its own `Setup`; another's is none.
        let setup = Prepared::new(Setup {
            helper: Some("/h/weep-test-helper".into()),
            triple: None,
        });
        let plan = (libtest.plan)(&cargo(&["test"]), &setup).unwrap();
        assert!(plan.command().args.iter().any(|a| a == "--format=json"));
        let plan = (libtest.plan)(&cargo(&["test"]), &Prepared::nothing()).unwrap();
        assert!(!plan.command().args.iter().any(|a| a == "--format=json"));
        assert_eq!(plan.source(), &cargo(&["test"]));
        assert!((libtest.plan)(&cargo(&["run"]), &setup).is_none());
        // Every name is one runner's.
        for r in runners() {
            assert_eq!(runner(r.id).map(|x| x.id), Some(r.id));
        }
    }

    #[test]
    fn a_run_icons_tests_are_captured() {
        // rust-analyzer's runnable of a test module.
        let ra = cargo(&[
            "test",
            "--package",
            "good",
            "--lib",
            "--",
            "tests",
            "--nocapture",
        ]);
        assert_eq!(
            captured(&ra).args,
            ["test", "--package", "good", "--lib", "--", "tests"]
        );
        // Of a whole target: nothing is left after `--`.
        let all = cargo(&["test", "--package", "good", "--lib", "--", "--nocapture"]);
        assert_eq!(captured(&all).args, ["test", "--package", "good", "--lib"]);
        // Other arguments stay, and a line without the flag as it is.
        let exact = cargo(&[
            "test",
            "--",
            "tests::adds",
            "--exact",
            "--no-capture",
            "--skip",
            "slow",
        ]);
        assert_eq!(
            captured(&exact).args,
            ["test", "--", "tests::adds", "--exact", "--skip", "slow"]
        );
        let plain = cargo(&["test", "--nocapture-is-not-cargo's"]);
        assert_eq!(captured(&plain).args, plain.args);
    }

    #[test]
    fn the_runner_setting_turns_a_cargo_test_into_nextests() {
        let test = cargo(&["test", "-p", "x"]);
        assert_eq!(prepare(&test, None), test);
        assert_eq!(prepare(&test, Some("cargo")), test);
        assert_eq!(
            prepare(&test, Some("nextest")).args,
            ["nextest", "run", "-p", "x"]
        );
        // nextest runs no doctests: those stay cargo's.
        let doc = cargo(&["test", "--doc"]);
        assert_eq!(prepare(&doc, Some("nextest")), doc);
        // Either way the output is the tool's.
        let loud = cargo(&["test", "--", "--nocapture"]);
        assert_eq!(prepare(&loud, None).args, ["test"]);
    }

    #[test]
    fn the_text_form_is_the_fallback_of_refused_json() {
        let setup = Setup {
            helper: Some(PathBuf::from("/h/weep-test-helper")),
            triple: Some("x86_64-unknown-linux-gnu".into()),
        };
        let plan = TestPlan::new(&cargo(&["test"]), &setup).unwrap();
        assert_eq!(plan.reporting, Reporting::Json);
        let mut tree = crate::testing::TestTree::new(DIALECT);
        assert!(plan.fallback(&tree).is_none());
        tree.begin_run(crate::testing::Rerun::All);
        tree.apply(&crate::testing::TestEvent::Unreadable);
        let (text, _) = plan.fallback(&tree).unwrap();
        assert_eq!(text, plan.human());
        // The text form has none.
        assert!(text.fallback(&tree).is_none());
    }

    fn cargo(args: &[&str]) -> Command {
        Command {
            program: "cargo".into(),
            args: strings(args),
            cwd: PathBuf::from("/w"),
            env: vec![("A".into(), "1".into())],
            display: String::new(),
        }
    }

    fn setup() -> Setup {
        Setup {
            helper: Some(PathBuf::from("/h/weep-test-helper")),
            triple: Some("x86_64-unknown-linux-gnu".into()),
        }
    }

    const RUNNER: &str =
        "target.x86_64-unknown-linux-gnu.runner=['/h/weep-test-helper', '--weep-test-runner']";

    #[test]
    fn test_runs_are_told_from_other_commands() {
        for args in [
            &["test"][..],
            &["t", "-p", "x"],
            &["+nightly", "test"],
            &["--color", "always", "test"],
            &["bench"],
            &["nextest", "run"],
            &["nextest", "r", "-p", "x"],
        ] {
            assert!(is_test(&cargo(args)), "{args:?}");
        }
        for args in [
            &["run"][..],
            &["build", "--tests"],
            &["nextest", "list"],
            &["nextest"],
            &[],
            &["--color", "test"],
        ] {
            assert!(!is_test(&cargo(args)), "{args:?}");
        }
        let mut other = cargo(&["test"]);
        other.program = "cross".into();
        assert!(!is_test(&other));
        other.program = "/nix/store/x/bin/cargo".into();
        assert!(is_test(&other));
        assert_eq!(TestPlan::new(&cargo(&["run"]), &setup()), None);
    }

    #[test]
    fn a_cargo_test_gets_the_helper_and_the_json_flags() {
        let source = cargo(&[
            "+stable",
            "test",
            "-p",
            "fx-a",
            "--message-format=short",
            "adds",
            "--",
            "--format",
            "pretty",
            "--test-threads=1",
            "-Z",
            "unstable-options",
            "--skip",
            "slow",
        ]);
        let plan = TestPlan::new(&source, &setup()).unwrap();
        assert_eq!(
            (plan.tool, plan.reporting, plan.listing),
            (Tool::Test, Reporting::Json, false)
        );
        assert_eq!(
            plan.command.args,
            strings(&[
                "+stable",
                "test",
                "-p",
                "fx-a",
                "adds",
                "--no-fail-fast",
                "--message-format=json-render-diagnostics",
                "--config",
                RUNNER,
                "--",
                "--test-threads=1",
                "--skip",
                "slow",
                "--format=json",
                "-Z",
                "unstable-options",
                "--show-output",
                "--report-time",
            ])
        );
        assert_eq!(plan.command.cwd, PathBuf::from("/w"));
        assert_eq!(plan.command.env[0], ("A".to_string(), "1".to_string()));
        assert!(plan
            .command
            .env
            .contains(&("RUSTDOC".to_string(), "/h/weep-test-helper".to_string())));
        assert!(plan.command.env.iter().any(|(k, _)| k == RUSTDOC_VAR));
        assert_eq!(plan.source, source);
        assert!(plan
            .command
            .display
            .starts_with("cargo +stable test -p fx-a adds"));
        assert!(plan.command.display.contains("'target.x86_64"));

        // The listing of the same tests.
        let list = plan.list().unwrap();
        assert!(list.listing);
        let tail = list.command.args.iter().skip_while(|a| *a != "--").skip(1);
        assert_eq!(
            tail.cloned().collect::<Vec<_>>(),
            strings(&[
                "--test-threads=1",
                "--skip",
                "slow",
                "--list",
                "--format=json",
                "-Z",
                "unstable-options"
            ])
        );
        assert_eq!(list.list(), None);
    }

    #[test]
    fn the_runner_is_set_for_the_runs_target() {
        let runner = |args: &[&str], setup: &Setup| {
            let plan = TestPlan::new(&cargo(args), setup).unwrap();
            let at = plan.command.args.iter().position(|a| a == "--config");
            plan.command.args[at.unwrap() + 1].clone()
        };
        assert_eq!(runner(&["test"], &setup()), RUNNER);
        assert!(
            runner(&["test", "--target", "aarch64-apple-darwin"], &setup())
                .starts_with("target.aarch64-apple-darwin.runner=")
        );
        assert!(runner(&["test", "--target=wasm32-wasip1"], &setup())
            .starts_with("target.wasm32-wasip1.runner="));
        let unknown = Setup {
            triple: None,
            ..setup()
        };
        assert!(runner(&["test"], &unknown).starts_with("target.'cfg(all())'.runner="));
        // A path TOML's literal string cannot hold.
        let odd = Setup {
            helper: Some(PathBuf::from("/it's/helper")),
            ..setup()
        };
        assert!(runner(&["test"], &odd).ends_with(r#"=["/it's/helper", '--weep-test-runner']"#));
        let windows = Setup {
            helper: Some(PathBuf::from(r"C:\Program Files\WEEP\weep.exe")),
            ..setup()
        };
        assert!(runner(&["test"], &windows)
            .ends_with(r"=['C:\Program Files\WEEP\weep.exe', '--weep-test-runner']"));
    }

    #[test]
    fn without_a_helper_the_text_is_read() {
        let source = cargo(&["test", "--no-fail-fast", "--", "--format=terse", "adds"]);
        let plan = TestPlan::new(&source, &Setup::default()).unwrap();
        assert_eq!(plan.reporting, Reporting::Human);
        assert_eq!(
            plan.command.args,
            strings(&[
                "test",
                "--no-fail-fast",
                "--message-format=json-render-diagnostics",
                "--",
                "adds",
                "--show-output"
            ])
        );
        assert_eq!(plan.command.env, source.env);
        assert_eq!(plan.list(), None);
        // And a JSON plan falls back to the same.
        let json = TestPlan::new(&source, &setup()).unwrap();
        assert_eq!(json.human().command, plan.command);
    }

    #[test]
    fn nextest_reports_by_itself() {
        let plan = TestPlan::new(
            &cargo(&["nextest", "run", "-p", "fx-a", "adds", "--", "--ignored"]),
            &Setup::default(),
        )
        .unwrap();
        assert_eq!(
            (plan.tool, plan.reporting),
            (Tool::Nextest, Reporting::Json)
        );
        assert_eq!(
            plan.command.args,
            strings(&[
                "nextest",
                "run",
                "-p",
                "fx-a",
                "adds",
                "--no-fail-fast",
                "--message-format",
                "libtest-json-plus",
                "--",
                "--ignored"
            ])
        );
        assert!(plan.command.env.contains(&(
            "NEXTEST_EXPERIMENTAL_LIBTEST_JSON".to_string(),
            "1".to_string()
        )));
        assert!(!plan.command.env.iter().any(|(k, _)| k == "RUSTDOC"));
        let capped = TestPlan::new(&cargo(&["nextest", "run", "--max-fail", "3"]), &setup());
        assert!(!capped
            .unwrap()
            .command
            .args
            .contains(&"--no-fail-fast".into()));
    }

    #[test]
    fn a_cargo_test_becomes_a_nextest_run() {
        let nextest = |args: &[&str]| to_nextest(&cargo(args)).map(|c| c.args);
        assert_eq!(
            nextest(&[
                "+stable",
                "test",
                "--package",
                "fx-a",
                "--lib",
                "--profile=ci",
                "-j",
                "4",
                "--message-format=json",
                "adds",
                "--",
                "tests::passes",
                "--exact",
                "--show-output",
                "--test-threads=2",
                "--nocapture",
                "--skip",
                "slow",
                "--format",
                "json",
            ]),
            Some(strings(&[
                "+stable",
                "nextest",
                "run",
                "--package",
                "fx-a",
                "--lib",
                "--cargo-profile",
                "ci",
                "--build-jobs",
                "4",
                "adds",
                "--test-threads",
                "2",
                "--no-capture",
                "--",
                "tests::passes",
                "--exact",
                "--skip",
                "slow",
            ]))
        );
        assert_eq!(nextest(&["test"]), Some(strings(&["nextest", "run"])));
        assert_eq!(nextest(&["test", "--doc"]), None);
        assert_eq!(nextest(&["bench"]), None);
        assert_eq!(nextest(&["nextest", "run"]), None);
        assert_eq!(nextest(&["run"]), None);
    }

    fn failed(package: &str, binary: &str, kind: BinaryKind, name: &str) -> FailedTest {
        FailedTest {
            package: Some(package.into()),
            binary: binary.into(),
            kind,
            name: name.into(),
        }
    }

    /// The rerun's own arguments: what a configuration would say.
    fn rerun(args: &[&str], setup: &Setup, failed: &[FailedTest]) -> Vec<String> {
        let plan = TestPlan::new(&cargo(args), setup).unwrap();
        plan.rerun_failed(failed).unwrap().source.args
    }

    #[test]
    fn the_failed_tests_rerun_by_name_in_their_targets() {
        let tests = [
            failed("fx-a", "fx_a", BinaryKind::Lib, "tests::fails_eq"),
            failed("fx-a", "integ", BinaryKind::Test, "integ_fail"),
            failed("fx-a", "fx_a", BinaryKind::Lib, "tests::plain_panic"),
            failed("fx-b", "fx_b", BinaryKind::Lib, "tests::b_fails"),
            failed("fx-b", "tool", BinaryKind::Bin, "main_fails"),
        ];
        assert_eq!(
            rerun(
                &[
                    "test",
                    "--workspace",
                    "--exclude",
                    "fx-c",
                    "--features",
                    "x",
                    "--lib",
                    "old_filter",
                    "--",
                    "other_filter",
                    "--include-ignored",
                    "--skip",
                    "slow",
                    "--test-threads=1",
                ],
                &setup(),
                &tests
            ),
            strings(&[
                "test",
                "--features",
                "x",
                "-p",
                "fx-a",
                "-p",
                "fx-b",
                "--lib",
                "--bin",
                "tool",
                "--test",
                "integ",
                "--",
                "integ_fail",
                "main_fails",
                "tests::b_fails",
                "tests::fails_eq",
                "tests::plain_panic",
                "--exact",
                "--include-ignored",
                "--test-threads=1",
            ])
        );
        // The rerun is a plan like any other.
        let plan = TestPlan::new(&cargo(&["test"]), &setup()).unwrap();
        let again = plan.rerun_failed(&tests[..1]).unwrap();
        assert_eq!(again.reporting, Reporting::Json);
        assert!(again.command.args.contains(&RUNNER.to_string()));
        assert!(again.command.args.contains(&"--format=json".to_string()));
        assert_eq!(plan.rerun_failed(&[]), None);
        let bench = TestPlan::new(&cargo(&["bench"]), &setup()).unwrap();
        assert_eq!(bench.rerun_failed(&tests), None);
    }

    #[test]
    fn failed_doctests_rerun_by_file() {
        let doc = failed(
            "fx-a",
            "fx_a",
            BinaryKind::Doc,
            "a/src/lib.rs - add (line 7)",
        );
        let other = failed(
            "fx-a",
            "fx_a",
            BinaryKind::Doc,
            "a/src/lib.rs - sub (line 20)",
        );
        let unit = failed("fx-a", "fx_a", BinaryKind::Lib, "tests::fails_eq");
        assert_eq!(
            rerun(
                &["test", "--workspace"],
                &setup(),
                &[doc.clone(), other.clone()]
            ),
            strings(&["test", "-p", "fx-a", "--doc", "--", "a/src/lib.rs"])
        );
        // With other tests no target can be chosen; the helper takes
        // `--exact` away for rustdoc.
        assert_eq!(
            rerun(
                &["test", "--workspace"],
                &setup(),
                &[doc.clone(), unit.clone()]
            ),
            strings(&[
                "test",
                "-p",
                "fx-a",
                "--",
                "a/src/lib.rs",
                "tests::fails_eq",
                "--exact"
            ])
        );
        // Without the helper nothing would, and no doctest would run.
        assert_eq!(
            rerun(&["test", "--workspace"], &Setup::default(), &[doc, unit]),
            strings(&[
                "test",
                "-p",
                "fx-a",
                "--",
                "a/src/lib.rs",
                "tests::fails_eq"
            ])
        );
    }

    #[test]
    fn an_unknown_package_keeps_the_configurations_choice() {
        let tests = [FailedTest {
            package: None,
            binary: "fx_a".into(),
            kind: BinaryKind::Unknown,
            name: "tests::fails_eq".into(),
        }];
        assert_eq!(
            rerun(
                &["test", "-p", "fx-a", "--lib", "old"],
                &Setup::default(),
                &tests
            ),
            strings(&[
                "test",
                "-p",
                "fx-a",
                "--lib",
                "--",
                "tests::fails_eq",
                "--exact"
            ])
        );
    }

    #[test]
    fn nextest_reruns_through_a_filterset() {
        let tests = [
            failed("fx-a", "fx_a", BinaryKind::Lib, "tests::fails_eq"),
            failed("fx-a", "integ", BinaryKind::Test, "integ_fail"),
        ];
        assert_eq!(
            rerun(
                &["nextest", "run", "--workspace", "-E", "test(x)", "old", "--", "--ignored", "f"],
                &Setup::default(),
                &tests
            ),
            strings(&[
                "nextest",
                "run",
                "-E",
                "(package(=fx-a) & binary(=fx_a) & test(=tests::fails_eq)) | (package(=fx-a) & binary(=integ) & test(=integ_fail))",
                "--",
                "--ignored",
            ])
        );
    }

    #[test]
    fn the_helper_knows_its_two_callers() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        let os = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        // Not a helper call: the program is itself.
        assert_eq!(helper_call(&os(&["--theme", "dark"]), &env(&[])), None);
        assert_eq!(helper_call(&os(&[]), &env(&[])), None);

        let cargo_env: &[(&str, &str)] = &[
            ("CARGO_PKG_NAME", "fx-a"),
            ("CARGO_MANIFEST_DIR", "/w/a"),
            ("CARGO_CRATE_NAME", "fx_a"),
            ("WEEP_TEST_RUSTDOC", ""),
        ];
        let run = helper_call(
            &os(&[
                RUNNER_FLAG,
                "/w/target/debug/deps/fx_a-0123",
                "--format=json",
            ]),
            &env(cargo_env),
        )
        .unwrap();
        assert_eq!(
            run.marker.as_deref(),
            Some("##weep-test-binary\tfx-a\t/w/a\t/w/target/debug/deps/fx_a-0123")
        );
        assert_eq!(
            run.program,
            OsString::from("/w/target/debug/deps/fx_a-0123")
        );
        assert_eq!(run.args, os(&["--format=json"]));
        assert_eq!(run.set, [("RUSTC_BOOTSTRAP", OsString::from("1"))]);
        // The test's own environment is as it would be without WEEP.
        assert_eq!(run.unset, [RUSTDOC_VAR, IN_RUSTDOC_VAR, "RUSTDOC"]);

        let doc = helper_call(
            &os(&[
                "--crate-name",
                "fx_a",
                "--test",
                "a/src/lib.rs",
                "--test-args",
                "a/src/lib.rs",
                "--test-args",
                "--exact",
                "--test-args",
                "--format=json",
            ]),
            &env(cargo_env),
        )
        .unwrap();
        assert_eq!(
            doc.marker.as_deref(),
            Some("##weep-test-doc\tfx-a\t/w/a\tfx_a")
        );
        assert_eq!(doc.program, OsString::from("rustdoc"));
        assert_eq!(
            doc.args,
            os(&[
                "--crate-name",
                "fx_a",
                "--test",
                "a/src/lib.rs",
                "--test-args",
                "a/src/lib.rs",
                "--test-args",
                "--format=json",
            ])
        );
        assert!(doc.set.contains(&(IN_RUSTDOC_VAR, OsString::from("1"))));

        // A doctest's executable, started by rustdoc: no marker; and the
        // user's own rustdoc is handed back.
        let inner: &[(&str, &str)] = &[
            ("WEEP_TEST_RUSTDOC", "/my/rustdoc"),
            ("WEEP_TEST_IN_RUSTDOC", "1"),
        ];
        let run = helper_call(&os(&[RUNNER_FLAG, "/tmp/rust_out"]), &env(inner)).unwrap();
        assert_eq!(run.marker, None);
        assert!(run
            .set
            .contains(&("RUSTDOC", OsString::from("/my/rustdoc"))));
        // rustdoc for something that is no test passes straight through.
        let plain = helper_call(&os(&["--version"]), &env(inner)).unwrap();
        assert_eq!(
            (plain.marker, plain.program, plain.set.len()),
            (None, OsString::from("/my/rustdoc"), 0)
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_helper_script_is_installed_once() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = install_helper(&dir.path().join("helpers")).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), HELPER_SCRIPT);
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o755
        );
        let written = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(install_helper(&dir.path().join("helpers")).unwrap(), path);
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            written
        );
        // A stale one is replaced.
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        install_helper(&dir.path().join("helpers")).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), HELPER_SCRIPT);
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
    }
}
