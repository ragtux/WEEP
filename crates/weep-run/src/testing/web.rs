//! The web pack's test runners (`docs/roadmap.md`, "The packs", entry 3,
//! step 5): Vitest, Jest, Mocha and Node's own (`node --test`), each a
//! [`Runner`] behind the seam ([`super::runner`]).
//!
//! - **The rows.** Fleet's `vitest`, `jest` and `mocha` run.json types
//!   with Fleet's field names (`file`, `testNames`, `nodeOptions`,
//!   `vitestOptions` / `jestOptions` / `mochaOptions`), and Fleet's `node`
//!   type (`file`, `nodeOptions`, `appOptions`, `nodeExecutablePath`),
//!   whose row is a test run when `--test` is among its `nodeOptions`:
//!   Fleet has no type for Node's own runner, and `node --test x` is a
//!   `node` row. [`row_command`] makes the command of a row: the
//!   project's own runner (`node_modules/vitest/vitest.mjs`,
//!   `node_modules/jest/bin/jest.js`, `node_modules/mocha/bin/mocha.js`)
//!   started by node, in the project's folder. A runner that is not
//!   installed is an error naming it; nothing is fetched.
//! - **The reporters.** One small JavaScript file per runner
//!   (`web/reporters/`), WEEP's own, written from each runner's public
//!   reporter interface, compiled in and written into WEEP's cache folder
//!   at the first run ([`install_reporters`], as libtest's helper is).
//!   The plan passes it to the user's run ([`WebPlan`]). All four speak
//!   one protocol ([`protocol`]): a line of JSON after a marker on the
//!   run's standard output.
//! - **The fallback** ([`fallback`]), when no reporter could be written
//!   or the reporter said nothing (a runner older than its interface, a
//!   reporter that died): the same run with the runner's own machine
//!   output. Jest's and Vitest's JSON arrive in a file at the end, Mocha's
//!   `json-stream` streams without groups or places, Node's TAP streams.
//! - **Which runner a project has** ([`detect`]): from what a test file
//!   imports, the runners' configuration files and `package.json`'s
//!   dependencies. Nothing is run to find out.
//! - **The gutter** ([`Runner::from_source`]): the tests a file's syntax
//!   tree shows (`weep-syntax`'s `tests`) as in-memory rows of the
//!   project's runner, narrowed by an anchored name pattern.
//!
//! A run that watches (`--watch`) is not followed: it goes to a run tab.

pub mod detect;
pub mod fallback;
pub mod protocol;

use super::event::Suite;
use super::runner::{
    Dialect, Plan, Prepared, Reader, Runner, SourceFile, SourceTest, TestId, TestPath,
};
use super::tree::TestTree;
use crate::config::{Command, RunConfig};
use std::path::{Path, PathBuf};

pub use detect::{detect, project_dir};

/// What parts a test's name in its events: the titles from the outermost
/// group to the test, as Jest prints them.
pub const SEPARATOR: &str = " \u{203a} ";

/// The four runners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Vitest,
    Jest,
    Mocha,
    /// Node's own (`node --test`).
    Node,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Vitest, Kind::Jest, Kind::Mocha, Kind::Node];

    /// The runner's name in the language table.
    pub const fn id(self) -> &'static str {
        match self {
            Kind::Vitest => "vitest",
            Kind::Jest => "jest",
            Kind::Mocha => "mocha",
            Kind::Node => "node-test",
        }
    }

    /// Fleet's run.json type of its rows.
    pub fn run_type(self) -> &'static str {
        match self {
            Kind::Vitest => "vitest",
            Kind::Jest => "jest",
            Kind::Mocha => "mocha",
            Kind::Node => "node",
        }
    }

    /// The kind of a run.json type.
    pub fn of_run_type(kind: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.run_type() == kind)
    }

    /// The npm package and, in it, the file node starts; none for Node's
    /// own.
    fn entry(self) -> Option<(&'static str, &'static str)> {
        match self {
            Kind::Vitest => Some(("vitest", "vitest.mjs")),
            Kind::Jest => Some(("jest", "bin/jest.js")),
            Kind::Mocha => Some(("mocha", "bin/mocha.js")),
            Kind::Node => None,
        }
    }

    /// Fleet's field for the runner's own options.
    fn options_key(self) -> &'static str {
        match self {
            Kind::Vitest => "vitestOptions",
            Kind::Jest => "jestOptions",
            Kind::Mocha => "mochaOptions",
            Kind::Node => "appOptions",
        }
    }

    /// The option that takes a name pattern, and its other spellings
    /// (each with whether its value is the next argument).
    fn pattern_flags(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Kind::Vitest | Kind::Jest => ("--testNamePattern", &["--testNamePattern", "-t"]),
            Kind::Mocha => ("--grep", &["--grep", "-g", "--fgrep", "-f"]),
            Kind::Node => ("--test-name-pattern", &["--test-name-pattern"]),
        }
    }

    /// How the runner names a test for its pattern where its version is
    /// not known: Vitest 2 joined the titles with spaces after a leading
    /// one, later ones with ` > `, so both are taken.
    pub(crate) fn style(self) -> Style {
        match self {
            Kind::Vitest => Style {
                joint: "(?: > | )",
                start: "^ ?",
            },
            _ => Style {
                joint: " ",
                start: "^",
            },
        }
    }

    /// [`Kind::style`] in the project at `dir`: Vitest 3 and later (its
    /// `node_modules/vitest/package.json` read) join with ` > ` alone, so
    /// a group's pattern cannot take a sibling whose title goes on
    /// (`parse` and `parse errors`).
    pub(crate) fn style_in(self, dir: &Path) -> Style {
        if self == Kind::Vitest && vitest_major(dir).is_some_and(|major| major >= 3) {
            return Style {
                joint: " > ",
                start: "^",
            };
        }
        self.style()
    }

    /// The reporter's file ([`REPORTERS`]).
    fn reporter(self) -> &'static str {
        match self {
            Kind::Vitest => "weep-vitest-reporter.mjs",
            Kind::Jest => "weep-jest-reporter.cjs",
            Kind::Mocha => "weep-mocha-reporter.cjs",
            Kind::Node => "weep-node-reporter.mjs",
        }
    }

    /// Arguments that make a command something the Tests tool does not
    /// follow: a run that never ends, or one that runs no tests.
    fn not_followed(self) -> &'static [&'static str] {
        match self {
            Kind::Vitest => &["--watch", "-w", "--ui", "--standalone"],
            Kind::Jest => &[
                "--watch",
                "--watchAll",
                "--listTests",
                "--showConfig",
                "--init",
                "--clearCache",
            ],
            Kind::Mocha => &["--watch", "-w", "--dry-run"],
            Kind::Node => &["--watch"],
        }
    }
}

/// The reporters, by file name: compiled in, written out by
/// [`install_reporters`].
pub const REPORTERS: [(&str, &str); 4] = [
    (
        "weep-vitest-reporter.mjs",
        include_str!("web/reporters/weep-vitest-reporter.mjs"),
    ),
    (
        "weep-jest-reporter.cjs",
        include_str!("web/reporters/weep-jest-reporter.cjs"),
    ),
    (
        "weep-mocha-reporter.cjs",
        include_str!("web/reporters/weep-mocha-reporter.cjs"),
    ),
    (
        "weep-node-reporter.mjs",
        include_str!("web/reporters/weep-node-reporter.mjs"),
    ),
];

/// The folder of the reporters under WEEP's cache folder.
const REPORTERS_DIR: &str = "test-reporters";

/// Writes the reporters into `cache`'s `test-reporters` folder (made if
/// missing) and gives that folder; a file that is already right is left
/// alone, so another window's run keeps reading it.
pub fn install_reporters(cache: &Path) -> Result<PathBuf, String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = cache.join(REPORTERS_DIR);
    let error = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(&dir).map_err(error)?;
    for (name, text) in REPORTERS {
        let path = dir.join(name);
        if std::fs::read_to_string(&path).is_ok_and(|have| have == text) {
            continue;
        }
        // Whole or not at all: another window, or another run of this
        // one, may write or read it meanwhile.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let count = NEXT.fetch_add(1, Ordering::Relaxed);
        let temp = dir.join(format!("{name}.{}.{count}", std::process::id()));
        std::fs::write(&temp, text).map_err(error)?;
        if let Err(e) = std::fs::rename(&temp, &path) {
            let _ = std::fs::remove_file(&temp);
            // Someone else put the right one there first.
            if !std::fs::read_to_string(&path).is_ok_and(|have| have == text) {
                return Err(error(e));
            }
        }
    }
    Ok(dir)
}

/// What the machine offers these runners' runs ([`Runner::setup`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    /// The folder the reporters were written to; `None` when they could
    /// not be (no cache folder, a read-only disk): the runs then use the
    /// runners' own output.
    pub reporters: Option<PathBuf>,
    /// Where a fallback's report file goes: the cache folder, else the
    /// system's temporary one.
    pub scratch: PathBuf,
}

fn setup(cache: Option<&Path>) -> Setup {
    let reporters = cache.and_then(|dir| install_reporters(dir).ok());
    Setup {
        scratch: reporters.clone().unwrap_or_else(std::env::temp_dir),
        reporters,
    }
}

/// The node program of a test row that names none: the bare name, which
/// every process this crate starts resolves under the workspace's
/// Node.js toolchain when it starts (`Run::spawn` and the coverer go
/// through `weep_toolchain::command`: the chosen or pinned node, its
/// `bin` first on `PATH`), as `crate::node`'s rows do. The debugger
/// resolves it the same way (`weep_toolchain::resolve`). Kept bare so the
/// run tab's command line reads `node ...`.
pub fn node_program(_root: &Path) -> String {
    "node".to_string()
}

/// Whether `program` is node, however it is spelled.
fn is_node(program: &str) -> bool {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let name = name.strip_suffix(".exe").unwrap_or(name);
    name.eq_ignore_ascii_case("node") || name.eq_ignore_ascii_case("nodejs")
}

/// Where the runner's own file is among `args`: the argument that is a
/// path into its package (`.../vitest/vitest.mjs`); for Node's own the
/// `--test` option.
fn entry_at(kind: Kind, args: &[String]) -> Option<usize> {
    match kind.entry() {
        Some((package, file)) => {
            let tail = format!("{package}/{file}");
            args.iter().position(|a| {
                let a = a.replace('\\', "/");
                a == tail || a.ends_with(&format!("/{tail}"))
            })
        }
        None => {
            // Node's options come before the script.
            let options = args.iter().take_while(|a| a.starts_with('-'));
            let at = options.clone().position(|a| a == "--test")?;
            Some(at)
        }
    }
}

/// [`Runner::is_test`] of `kind`: node starting the runner's own file (or
/// `node --test`), in a form that ends by itself.
fn is_test(kind: Kind, command: &Command) -> bool {
    if !is_node(&command.program) {
        return false;
    }
    let Some(at) = entry_at(kind, &command.args) else {
        return false;
    };
    let rest = &command.args[at + 1..];
    let stays = |a: &String| {
        kind.not_followed()
            .iter()
            .any(|f| a == f || a.starts_with(&format!("{f}=")))
    };
    if command.args.iter().any(stays) {
        return false;
    }
    // Vitest's other commands.
    let other = ["watch", "dev", "bench", "init", "list", "related"];
    !(kind == Kind::Vitest && rest.first().is_some_and(|a| other.contains(&a.as_str())))
}

/// A field of a row that is a list of words: an array of strings as it
/// is, or one string split as a shell splits it (Fleet's schema says
/// "command line options" without saying which; both are read). The
/// package lane's reading of the `node` row's fields (`crate::node`).
pub fn words(row: &RunConfig, key: &str) -> Vec<String> {
    crate::node::words(row, key, &|s| s.to_string())
}

/// `testNames`: an array of titles, or one title.
fn names(row: &RunConfig) -> Vec<String> {
    match row.rest.get("testNames") {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        Some(serde_json::Value::String(text)) if !text.is_empty() => vec![text.clone()],
        _ => Vec::new(),
    }
}

pub use crate::node::split_words;

/// `text` with every character a regular expression reads as its own
/// escaped.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\^$.*+?()[]{}|/-".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// How a runner joins a test's titles into the name its pattern is
/// matched against, as regular expressions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Style {
    /// Between two titles.
    joint: &'static str,
    /// Before the first.
    start: &'static str,
}

/// The major version of the Vitest installed for the project at `dir`.
fn vitest_major(dir: &Path) -> Option<u64> {
    let manifest = dir
        .ancestors()
        .map(|d| d.join("node_modules/vitest/package.json"))
        .find(|p| p.is_file())?;
    let text = std::fs::read_to_string(manifest).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    json.get("version")?
        .as_str()?
        .split('.')
        .next()?
        .parse()
        .ok()
}

/// What a pattern ends with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// One test: the name ends there.
    Test,
    /// A group: its tests' names go on.
    Group,
    /// Either (a row's `testNames`, which do not say).
    Either,
}

/// The pattern for the titles `parts` (each already a regular
/// expression), outermost first.
fn pattern(style: Style, parts: &[String], end: End) -> String {
    let joint = style.joint;
    let body = parts.join(joint);
    let end = match end {
        End::Test => "$".to_string(),
        End::Group => joint.to_string(),
        End::Either => format!("(?:{joint}|$)"),
    };
    format!("{}{body}{end}", style.start)
}

/// A group's pattern kept from the siblings whose titles go on from its
/// own after a space (`parse` beside `parse errors`), where the runner
/// joins titles with a space: `rests` are what follows in theirs, each
/// already a regular expression. JavaScript's regular expressions read
/// the look-ahead. A test of the group whose title starts as a sibling's
/// rest (`parse` › `errors x`) is left out with them: the name alone
/// cannot tell them apart.
fn group_pattern(style: Style, parts: &[String], rests: &[String]) -> String {
    let base = pattern(style, parts, End::Group);
    if rests.is_empty() || !style.joint.contains(' ') || style.joint == " > " {
        return base;
    }
    format!("{base}(?!(?:{})(?:{}|$))", rests.join("|"), style.joint)
}

/// The pattern that matches exactly the tests `names` (their names as
/// the events carry them, [`SEPARATOR`] between the titles).
fn pattern_of_tests(style: Style, names: &[&str]) -> String {
    let joint = style.joint;
    let each: Vec<String> = names
        .iter()
        .map(|name| {
            name.split(SEPARATOR)
                .map(escape)
                .collect::<Vec<_>>()
                .join(joint)
        })
        .collect();
    match each.as_slice() {
        [one] => format!("{}{one}$", style.start),
        many => format!("{}(?:{})$", style.start, many.join("|")),
    }
}

/// What a row resolves to before its working directory and environment
/// are laid on (`RunConfig::command`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowCommand {
    pub program: String,
    pub args: Vec<String>,
    /// Where it runs when the row names no `workingDir`: the project's
    /// folder (the nearest `package.json` above the file), which is where
    /// a runner looks for its configuration.
    pub cwd: Option<PathBuf>,
}

/// Whether rows of this run.json type are made into commands here (a
/// `node` row only when it passes `--test`, `crate::node::passes_test`;
/// any other is the package lane's `crate::node::node_line`). The fields
/// the two share are read once, by `crate::node::node_fields`.
pub fn is_row(kind: &str) -> bool {
    Kind::of_run_type(kind).is_some()
}

/// The command of a `vitest`, `jest`, `mocha` or `node` row in workspace
/// `root`; `expand` lays Fleet's variables into a string. The error names
/// what is missing.
pub fn row_command(
    row: &RunConfig,
    root: &Path,
    expand: &dyn Fn(&str) -> String,
) -> Result<RowCommand, String> {
    let kind = Kind::of_run_type(&row.kind)
        .ok_or_else(|| format!("WEEP cannot run '{}' configurations", row.kind))?;
    let fields = crate::node::node_fields(row, expand);
    let file = fields.file.as_deref().map(|f| {
        let p = Path::new(f);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            root.join(p)
        }
    });
    let own_dir = row
        .working_dir
        .as_deref()
        .filter(|d| !d.is_empty())
        .map(|d| {
            let d = expand(d);
            let p = Path::new(&d);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                root.join(p)
            }
        });
    // The project: the row's folder, else the file's, else the root.
    let project = match (&own_dir, &file) {
        (Some(dir), _) => dir.clone(),
        (None, Some(file)) => project_dir(file, root),
        (None, None) => root.to_path_buf(),
    };
    // The runner's own options (`appOptions` for Node's own runner).
    let options = crate::node::words(row, kind.options_key(), expand);
    let program = fields.executable.unwrap_or_else(|| node_program(root));
    let names: Vec<String> = names(row).iter().map(|n| escape(n)).collect();
    let name_pattern = (!names.is_empty()).then(|| {
        let (flag, _) = kind.pattern_flags();
        format!(
            "{flag}={}",
            pattern(kind.style_in(&project), &names, End::Either)
        )
    });
    let file_arg = file.as_ref().map(|f| f.to_string_lossy().into_owned());
    let mut args = fields.node_options;
    match kind.entry() {
        Some((package, entry)) => {
            let found = project
                .ancestors()
                .map(|dir| dir.join("node_modules").join(package))
                .find(|dir| dir.join(entry).is_file())
                .ok_or_else(|| {
                    format!(
                        "'{}': {package} is not installed in {} (no node_modules/{package} there \
                         or above it)",
                        row.name,
                        project.display()
                    )
                })?;
            args.push(found.join(entry).to_string_lossy().into_owned());
            if kind == Kind::Vitest
                && !options
                    .iter()
                    .any(|a| a == "--run" || kind.not_followed().contains(&a.as_str()))
            {
                // A run that ends, as the IDEs start it.
                args.push("--run".into());
            }
            args.extend(options);
            args.extend(name_pattern);
            match (kind, file_arg) {
                // Jest reads a bare argument as a pattern over paths.
                (Kind::Jest, Some(file)) => {
                    args.push("--runTestsByPath".into());
                    args.push(file);
                }
                (_, Some(file)) => args.push(file),
                (_, None) => {}
            }
        }
        None => {
            // Node's own: its options, the file, the program's arguments.
            if args.iter().any(|a| a == "--test") {
                args.extend(name_pattern);
            }
            args.extend(file_arg);
            args.extend(options);
        }
    }
    Ok(RowCommand {
        program,
        args,
        cwd: own_dir.is_none().then_some(project),
    })
}

/// How a plan's run reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Through WEEP's reporter.
    Reporter,
    /// The runner's own machine output.
    Own,
}

/// A run of one of the four runners.
#[derive(Clone, Debug, PartialEq)]
pub struct WebPlan {
    pub kind: Kind,
    pub form: Form,
    command: Command,
    source: Command,
    setup: Setup,
    /// The fallback's report file (Jest's and Vitest's JSON).
    report: Option<PathBuf>,
}

/// A file name no other run has: the process, a count.
fn report_file(scratch: &Path, kind: Kind) -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    scratch.join(format!(
        "weep-{}-report-{}-{}.json",
        kind.id(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

/// A path as node's `--test-reporter` and `import()` take it on every
/// platform: a `file:` URL.
fn file_url(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    if !text.starts_with('/') {
        out.push('/');
    }
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl WebPlan {
    /// The plan for `source`, a command [`is_test`] takes; with the
    /// reporter where `setup` has it and `form` asks for it.
    fn new(kind: Kind, source: &Command, setup: &Setup, form: Form) -> Option<WebPlan> {
        if !is_test(kind, source) {
            return None;
        }
        entry_at(kind, &source.args)?;
        let form = match (&setup.reporters, form) {
            (Some(_), Form::Reporter) => Form::Reporter,
            _ => Form::Own,
        };
        let reporter = setup
            .reporters
            .as_ref()
            .map(|dir| dir.join(kind.reporter()))
            .filter(|_| form == Form::Reporter);
        let mut report = None;
        let mut extra: Vec<String> = Vec::new();
        match (kind, &reporter) {
            (Kind::Vitest, Some(reporter)) => {
                extra.push(format!("--reporter={}", reporter.display()));
                extra.push("--includeTaskLocation".into());
            }
            (Kind::Jest, Some(reporter)) => {
                extra.push(format!("--reporters={}", reporter.display()));
                extra.push("--testLocationInResults".into());
                // With one file Jest would write the tests' console
                // through; kept, it comes with the file's result.
                extra.push("--verbose=false".into());
            }
            (Kind::Mocha, Some(reporter)) => {
                extra.push(format!("--reporter={}", reporter.display()));
            }
            (Kind::Node, Some(reporter)) => {
                extra.push(format!("--test-reporter={}", file_url(reporter)));
                extra.push("--test-reporter-destination=stdout".into());
            }
            (Kind::Vitest, None) => {
                let file = report_file(&setup.scratch, kind);
                extra.push("--reporter=json".into());
                extra.push(format!("--outputFile={}", file.display()));
                extra.push("--includeTaskLocation".into());
                report = Some(file);
            }
            (Kind::Jest, None) => {
                let file = report_file(&setup.scratch, kind);
                extra.push("--json".into());
                extra.push(format!("--outputFile={}", file.display()));
                extra.push("--testLocationInResults".into());
                report = Some(file);
            }
            (Kind::Mocha, None) => extra.push("--reporter=json-stream".into()),
            (Kind::Node, None) => {
                extra.push("--test-reporter=tap".into());
                extra.push("--test-reporter-destination=stdout".into());
            }
        }
        let mut command = source.clone();
        if kind == Kind::Vitest && !command.args.iter().any(|a| a == "--run" || a == "run") {
            extra.insert(0, "--run".into());
        }
        // Mocha takes one reporter: the row's own gives way to ours.
        if kind == Kind::Mocha {
            command.args = without_options(&command.args, &["--reporter", "-R"]);
        }
        let insert_at = entry_at(kind, &command.args)? + 1;
        command.args.splice(insert_at..insert_at, extra);
        Some(WebPlan {
            kind,
            form,
            command,
            source: source.clone(),
            setup: setup.clone(),
            report,
        })
    }

    /// `source` with its name pattern replaced by `pattern`.
    fn narrowed(&self, pattern: &str) -> Option<Command> {
        let kind = self.kind;
        let (flag, spellings) = kind.pattern_flags();
        let mut source = self.source.clone();
        let mut args = without_options(&source.args, spellings);
        let at = entry_at(kind, &args)?;
        args.insert(at + 1, format!("{flag}={pattern}"));
        source.display = std::iter::once(source.program.as_str())
            .chain(args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ");
        source.args = args;
        Some(source)
    }
}

/// `args` without the options `spellings` and their values, written as
/// `--option value` or `--option=value`.
fn without_options(args: &[String], spellings: &[&str]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut skip = false;
    for arg in args {
        if std::mem::take(&mut skip) {
            continue;
        }
        if spellings.contains(&arg.as_str()) {
            skip = true;
            continue;
        }
        if spellings.iter().any(|s| arg.starts_with(&format!("{s}="))) {
            continue;
        }
        out.push(arg.clone());
    }
    out
}

impl Plan for WebPlan {
    fn command(&self) -> &Command {
        &self.command
    }

    fn source(&self) -> &Command {
        &self.source
    }

    fn reader(&self) -> Box<dyn Reader> {
        let root = self.command.cwd.clone();
        match (self.form, self.kind) {
            (Form::Reporter, _) => Box::new(protocol::ProtocolReader::new(root)),
            (Form::Own, Kind::Vitest | Kind::Jest) => Box::new(fallback::JsonFileReader::new(
                root,
                self.report.clone().unwrap_or_default(),
            )),
            (Form::Own, Kind::Mocha) => Box::new(fallback::MochaStreamReader::new(root)),
            (Form::Own, Kind::Node) => Box::new(fallback::TapReader::new(root)),
        }
    }

    fn dialect(&self) -> Dialect {
        DIALECT
    }

    fn reruns_failed(&self) -> bool {
        true
    }

    fn rerun_failed(&self, failed: &[TestId]) -> Option<Box<dyn Plan>> {
        if failed.is_empty() {
            return None;
        }
        // A file that failed as a whole has no test to name: all again.
        if failed
            .iter()
            .any(|t| t.name.starts_with(protocol::FILE_ROW))
        {
            return Some(self.boxed());
        }
        let names: Vec<&str> = failed.iter().map(|t| t.name.as_str()).collect();
        let style = self.kind.style_in(&self.source.cwd);
        let source = self.narrowed(&pattern_of_tests(style, &names))?;
        let plan = WebPlan::new(self.kind, &source, &self.setup, self.form)?;
        Some(Box::new(plan))
    }

    fn fallback(&self, tree: &TestTree) -> Option<(Box<dyn Plan>, String)> {
        if !tree.unreadable() || self.form == Form::Own {
            return None;
        }
        let plan = WebPlan::new(self.kind, &self.source, &self.setup, Form::Own)?;
        Some((
            Box::new(plan),
            "WEEP's test reporter said nothing; running again with the runner's own report."
                .to_string(),
        ))
    }

    fn list(&self) -> Option<Box<dyn Plan>> {
        // The reporters say each test's place as it runs.
        None
    }

    fn boxed(&self) -> Box<dyn Plan> {
        // A new report file for each run.
        match WebPlan::new(self.kind, &self.source, &self.setup, self.form) {
            Some(plan) => Box::new(plan),
            None => Box::new(self.clone()),
        }
    }
}

/// Names split at [`SEPARATOR`]; failures as the reporters say them
/// ([`super::TestEvent::Failure`]), `expected` on the left as the IDEs'
/// comparison has it.
pub const DIALECT: Dialect = Dialect {
    path: |name| TestPath::split(name, SEPARATOR),
    failure: |_, _| None,
    sides: ("expected", "actual"),
    bench_unit: "ms",
    ..Dialect::PLAIN
};

/// A row of `kind`'s type in memory, for `file` in project `dir`,
/// narrowed by a name pattern when one is given.
pub fn generated(
    kind: Kind,
    name: String,
    file: &Path,
    dir: &Path,
    pattern: Option<String>,
) -> RunConfig {
    let mut rest = serde_json::Map::new();
    rest.insert(
        "file".into(),
        serde_json::Value::String(file.to_string_lossy().into_owned()),
    );
    let mut options: Vec<serde_json::Value> = Vec::new();
    if kind == Kind::Node {
        options.push("--test".into());
    }
    if let Some(pattern) = pattern {
        let (flag, _) = kind.pattern_flags();
        options.push(format!("{flag}={pattern}").into());
    }
    if !options.is_empty() {
        let key = match kind {
            Kind::Node => "nodeOptions",
            _ => kind.options_key(),
        };
        rest.insert(key.into(), serde_json::Value::Array(options));
    }
    RunConfig {
        name,
        kind: kind.run_type().into(),
        program: None,
        args: Vec::new(),
        cargo_args: Vec::new(),
        working_dir: Some(dir.to_string_lossy().into_owned()),
        environment: Default::default(),
        environment_file: None,
        depends_on: Vec::new(),
        allow_parallel_run: false,
        rest,
        line: None,
    }
}

/// [`Runner::claims_source`] of `kind`: the file's project, when `kind`
/// is the runner it has.
fn claims_source(kind: Kind, file: &SourceFile) -> Option<PathBuf> {
    (detect(file.path, file.root, file.imports) == Some(kind))
        .then(|| project_dir(file.path, file.root))
}

/// [`Runner::from_source`] of `kind`: a row for each test the tree found,
/// narrowed to it by an anchored name pattern.
fn from_source(
    kind: Kind,
    file: &SourceFile,
    dir: &Path,
    tests: &[SourceTest],
) -> Vec<Option<RunConfig>> {
    let style = kind.style_in(dir);
    let texts =
        |t: &SourceTest| -> Vec<String> { t.titles.iter().map(|t| t.text.clone()).collect() };
    tests
        .iter()
        .map(|test| {
            let own = test.titles.last()?;
            let parts: Vec<String> = test
                .titles
                .iter()
                .map(|t| t.pattern.clone().unwrap_or_else(|| escape(&t.text)))
                .collect();
            let pattern = if test.group {
                // The siblings (the same outer titles) whose own title goes
                // on from this one's after a space.
                let depth = test.titles.len() - 1;
                let outer = &texts(test)[..depth];
                let lead = format!("{} ", own.text);
                let mut rests: Vec<String> = tests
                    .iter()
                    .filter(|t| t.titles.len() > depth && texts(t)[..depth] == *outer)
                    .filter_map(|t| t.titles[depth].text.strip_prefix(&lead))
                    .filter(|rest| !rest.is_empty())
                    .map(escape)
                    .collect();
                rests.sort();
                rests.dedup();
                group_pattern(style, &parts, &rests)
            } else {
                pattern(style, &parts, End::Test)
            };
            Some(generated(
                kind,
                own.text.clone(),
                file.path,
                dir,
                Some(pattern),
            ))
        })
        .collect()
}

/// [`Runner::debug_one`] of `kind`: the row that runs the one test, of
/// the same type as the run it came from.
// The debugger starts this row's own command ([`row_command`]: node, the
// project's runner, the anchored name pattern, the file) under
// vscode-js-debug (the app's `js_debug::start`); the runners start their
// tests in child processes (Vitest's pool, Jest's workers), which the
// adapter's child sessions follow.
fn debug_one(kind: Kind, origin: &Command, test: &TestId) -> Option<RunConfig> {
    let file = file_of(&test.suite, &origin.cwd)?;
    let leaf = test.name.rsplit(SEPARATOR).next().unwrap_or(&test.name);
    Some(generated(
        kind,
        leaf.to_string(),
        &file,
        &origin.cwd,
        Some(pattern_of_tests(kind.style_in(&origin.cwd), &[&test.name])),
    ))
}

/// The file a suite of these runners is.
fn file_of(suite: &Suite, cwd: &Path) -> Option<PathBuf> {
    if suite.name.is_empty() || suite.name == fallback::ONE_SUITE {
        return None;
    }
    let path = Path::new(&suite.name);
    Some(if path.is_absolute() {
        path.to_path_buf()
    } else {
        suite.dir.as_deref().unwrap_or(cwd).join(path)
    })
}

macro_rules! runner {
    ($name:ident, $kind:expr, $doc:literal) => {
        #[doc = $doc]
        pub const $name: Runner = Runner {
            id: $kind.id(),
            is_test: |command| is_test($kind, command),
            variants: &[],
            prepare: |command, _| command.clone(),
            setup: |cache, _, _| Prepared::new(setup(cache)),
            reruns_failed: true,
            plan: |command, prepared| {
                let none = Setup {
                    reporters: None,
                    scratch: std::env::temp_dir(),
                };
                let setup = prepared.get::<Setup>().unwrap_or(&none);
                Some(Box::new(WebPlan::new(
                    $kind,
                    command,
                    setup,
                    Form::Reporter,
                )?))
            },
            debug_one: |origin, test| debug_one($kind, origin, test),
            claims_source: |file| claims_source($kind, file),
            from_source: |file, dir, tests| from_source($kind, file, dir, tests),
        };
    };
}

runner!(VITEST, Kind::Vitest, "Vitest, on `vitest` rows.");
runner!(JEST, Kind::Jest, "Jest, on `jest` rows.");
runner!(MOCHA, Kind::Mocha, "Mocha, on `mocha` rows.");
runner!(
    NODE_TEST,
    Kind::Node,
    "Node's own test runner, on `node` rows that pass `--test`."
);

/// The row that runs every test of the project in `dir`, by the runner
/// its files name ([`detect::detect_dir`], looked for up to `root`);
/// `None` when they name none.
pub fn whole_project(dir: &Path, root: &Path) -> Option<RunConfig> {
    let kind = detect::detect_dir(dir, root)?;
    let mut rest = serde_json::Map::new();
    if kind == Kind::Node {
        rest.insert("nodeOptions".into(), serde_json::json!(["--test"]));
    }
    Some(RunConfig {
        rest,
        ..generated(kind, "tests".into(), dir, dir, None)
    })
}

/// A test run under coverage: what to start, where its lcov report will
/// be, and what the run is called.
#[derive(Clone, Debug, PartialEq)]
pub struct Covered {
    pub command: Command,
    pub lcov: PathBuf,
    pub through: String,
}

/// `source` (a command one of the four runners takes) with coverage
/// measured into `out` as lcov: each runner's own flags (Vitest's
/// `--coverage`, which needs the project's `@vitest/coverage-v8` or
/// `-istanbul`; Jest's; Node's `--experimental-test-coverage`), and for
/// Mocha, which measures nothing itself, the project's `c8` or `nyc`
/// around it. A package that is missing is the runner's to say (or, for
/// Mocha, said here); nothing is installed.
pub fn covered(source: &Command, out: &Path) -> Result<Covered, String> {
    let kind = Kind::ALL
        .into_iter()
        .find(|kind| is_test(*kind, source))
        .ok_or_else(|| format!("'{}' runs no tests", source.display))?;
    let at = entry_at(kind, &source.args).ok_or("no runner")?;
    let dir = out.to_string_lossy();
    let mut command = source.clone();
    let through;
    match kind {
        Kind::Vitest => {
            let flags = [
                "--coverage.enabled".to_string(),
                "--coverage.reporter=lcov".to_string(),
                format!("--coverage.reportsDirectory={dir}"),
            ];
            command.args.splice(at + 1..at + 1, flags);
            through = "vitest --coverage";
        }
        Kind::Jest => {
            let flags = [
                "--coverage".to_string(),
                "--coverageReporters=lcov".to_string(),
                format!("--coverageDirectory={dir}"),
            ];
            command.args.splice(at + 1..at + 1, flags);
            through = "jest --coverage";
        }
        Kind::Node => {
            let flags = [
                "--experimental-test-coverage".to_string(),
                "--test-reporter=lcov".to_string(),
                format!(
                    "--test-reporter-destination={}",
                    out.join("lcov.info").display()
                ),
            ];
            command.args.splice(at + 1..at + 1, flags);
            through = "node --experimental-test-coverage";
        }
        Kind::Mocha => {
            let tools = [
                ("c8", "bin/c8.js", "--reports-dir"),
                ("nyc", "bin/nyc.js", "--report-dir"),
            ];
            let found = tools.iter().find_map(|(package, entry, flag)| {
                let entry = source
                    .cwd
                    .ancestors()
                    .map(|d| d.join("node_modules").join(package).join(entry))
                    .find(|p| p.is_file())?;
                Some((*package, entry, *flag))
            });
            let Some((package, entry, flag)) = found else {
                return Err(format!(
                    "Mocha measures no coverage itself: it needs c8 or nyc, and neither is \
                     installed in {} (no node_modules/c8 or node_modules/nyc there or above it)",
                    source.cwd.display()
                ));
            };
            let mut args = vec![
                entry.to_string_lossy().into_owned(),
                "--reporter=lcov".to_string(),
                format!("{flag}={dir}"),
                source.program.clone(),
            ];
            args.append(&mut command.args);
            command.args = args;
            through = if package == "c8" {
                "c8 mocha"
            } else {
                "nyc mocha"
            };
        }
    }
    command.display = std::iter::once(command.program.as_str())
        .chain(command.args.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(" ");
    Ok(Covered {
        command,
        lcov: out.join("lcov.info"),
        through: through.to_string(),
    })
}

#[cfg(test)]
mod tests;
