//! The output of a test run, a line at a time, as events.
//!
//! [`TestEvent`], [`Suite`], [`Outcome`], [`Summary`] and [`Stream`] are
//! every runner's (M12): what a [`super::Reader`] makes of a run's lines
//! and the [`super::TestTree`] takes in. The rest of the file is libtest's
//! reader, [`Parser`], with its [`Binary`] and [`BinaryKind`]. In a run of
//! cargo's four things arrive mixed:
//!
//! - cargo's JSON build messages on stdout (`{"reason": ...}`), before the
//!   first test binary starts;
//! - libtest's JSON on stdout (`{ "type": "suite" | "test" | "bench", ... }`),
//!   from one binary after another, and nextest's rendition of it from
//!   several at once (`"name": "<package>::<binary>$<test>"`);
//! - libtest's own text on stdout (`running 2 tests`, `test a ... ok`,
//!   `---- a stdout ----`, `test result: ...`), which is all there is when
//!   the JSON could not be asked for;
//! - which binary runs. The JSON does not say, and cargo says it on stderr
//!   (`Running unittests src/lib.rs (target/debug/deps/a-0123)`), which
//!   reaches the reader through another pipe and so in no fixed order
//!   against stdout. WEEP's helper ([`super::command`]) therefore prints a
//!   marker line on stdout as it starts each binary. Without the helper
//!   the stderr lines are taken one per suite, in order, and a suite whose
//!   line has not come yet waits for it.
//!
//! Every other line is passed on as [`TestEvent::Text`].

use super::failure::{Failure, Location};
use crate::cargo::{self, Artifact, Message};
use serde_json::Value;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;

/// The first word of the helper's line before a test executable:
/// `<marker>\t<package>\t<manifest dir>\t<executable>`.
pub const BINARY_MARKER: &str = "##weep-test-binary";
/// And before a crate's doctests: `<marker>\t<package>\t<manifest dir>\t<crate>`.
pub const DOC_MARKER: &str = "##weep-test-doc";
/// rustc's and libtest's refusal of `-Z unstable-options` on a stable
/// toolchain: the test binary did not get `RUSTC_BOOTSTRAP` (another
/// runner won, or a target the helper was not set for).
const REFUSED: &str = "the option `Z` is only accepted on the nightly compiler";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// What kind of target a test binary was built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BinaryKind {
    Lib,
    Bin,
    /// An integration test (`tests/x.rs`).
    Test,
    Bench,
    Example,
    /// A crate's doctests, which rustdoc runs.
    Doc,
    Unknown,
}

/// A test binary of the run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binary {
    /// The package's name; unknown only when neither the helper nor the
    /// build's artifacts told.
    pub package: Option<String>,
    /// The package's directory, which the test runs in.
    pub manifest_dir: Option<PathBuf>,
    /// The target's name (`fx_a`, `integ`); the crate's for doctests.
    pub name: String,
    pub kind: BinaryKind,
    pub executable: Option<PathBuf>,
}

impl BinaryKind {
    /// The kind as a [`Suite`] carries it.
    pub fn word(self) -> &'static str {
        match self {
            BinaryKind::Lib => "lib",
            BinaryKind::Bin => "bin",
            BinaryKind::Test => "test",
            BinaryKind::Bench => "bench",
            BinaryKind::Example => "example",
            BinaryKind::Doc => "doc",
            BinaryKind::Unknown => "",
        }
    }

    /// The kind [`BinaryKind::word`] names.
    pub fn of_word(word: &str) -> BinaryKind {
        match word {
            "lib" => BinaryKind::Lib,
            "bin" => BinaryKind::Bin,
            "test" => BinaryKind::Test,
            "bench" => BinaryKind::Bench,
            "example" => BinaryKind::Example,
            "doc" => BinaryKind::Doc,
            _ => BinaryKind::Unknown,
        }
    }
}

impl Binary {
    /// The binary as the suite of the run it is: under its package's row,
    /// a crate's doctests named as such.
    pub fn suite(&self) -> Suite {
        Suite {
            above: self.package.iter().cloned().collect(),
            name: self.name.clone(),
            kind: self.kind.word(),
            label: match self.kind {
                BinaryKind::Doc => format!("{} (doc-tests)", self.name),
                _ => self.name.clone(),
            },
            dir: self.manifest_dir.clone(),
        }
    }
}

/// A suite of a run: what a runner runs and reports as one (libtest's
/// test binary, a file of tests, a package of Go's).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Suite {
    /// The rows above the suite's, outermost first: what the runner
    /// groups its suites by (libtest: the package). A lone outermost row
    /// is left out by the tool.
    pub above: Vec<String>,
    /// Its name as the runner's own arguments take it (a target's name, a
    /// file's path).
    pub name: String,
    /// The runner's word for the kind of suite it is, where one name may
    /// be two suites (libtest's `lib` and `doc` of one crate); empty
    /// where the runner has no kinds.
    pub kind: &'static str,
    /// What its row shows.
    pub label: String,
    /// The folder the places of its tests are relative to.
    pub dir: Option<PathBuf>,
}

impl Suite {
    /// A suite right under the run's row, shown by its name.
    pub fn named(name: &str) -> Suite {
        Suite {
            name: name.to_string(),
            label: name.to_string(),
            ..Suite::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed,
    Ignored,
}

/// A suite's own count at its end (libtest's line at the end of a binary).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub passed: usize,
    pub failed: usize,
    pub ignored: usize,
    pub measured: usize,
    pub filtered_out: usize,
    pub duration: Option<Duration>,
}

/// One thing the run said. `suite` counts the run's suites from 0, in the
/// order [`TestEvent::Suite`] introduced them.
#[derive(Clone, Debug, PartialEq)]
pub enum TestEvent {
    /// What the runner builds before its tests ended; without success no
    /// test runs. A runner with no build says nothing, or success.
    BuildFinished {
        success: bool,
    },
    /// A suite starts (or is first heard of); said again, it brings what
    /// became known of it since.
    Suite {
        suite: usize,
        info: Suite,
    },
    /// The suite runs `test_count` tests (after its filters).
    SuiteStarted {
        suite: usize,
        test_count: usize,
    },
    /// A test the suite has (a listing), with its name's place in the
    /// source when the runner knows it.
    Discovered {
        suite: usize,
        name: String,
        ignored: bool,
        message: Option<String>,
        location: Option<Location>,
    },
    Started {
        suite: usize,
        name: String,
    },
    Finished {
        suite: usize,
        name: String,
        outcome: Outcome,
        /// Where the runner measures it (libtest's `--report-time`).
        duration: Option<Duration>,
        /// The test's captured output; `None` where the runner gives it
        /// apart ([`TestEvent::Output`]) or not at all.
        output: Option<String>,
        /// Why it was ignored, or the runner's note on the result.
        message: Option<String>,
    },
    /// More of a test's captured output (libtest's text format prints it
    /// only at the binary's end).
    Output {
        suite: usize,
        name: String,
        text: String,
    },
    /// Why a failed test failed, from a runner that says so itself (a
    /// reporter's message, place and the two sides of a comparison) and
    /// not only in the output, where the [`super::Dialect`] would look.
    /// After the test's [`TestEvent::Finished`].
    Failure {
        suite: usize,
        name: String,
        failure: Failure,
    },
    /// The test runs longer than the runner thinks right (libtest: 60
    /// seconds); it goes on.
    Timeout {
        suite: usize,
        name: String,
    },
    /// A benchmark's result, in the unit of the runner's
    /// [`super::Dialect`] (libtest: nanoseconds per iteration).
    Bench {
        suite: usize,
        name: String,
        median: f64,
        deviation: f64,
        mib_per_second: Option<f64>,
    },
    /// The suite is done: with its counts, or, for a listing, having
    /// named all its tests (`listed`).
    SuiteFinished {
        suite: usize,
        summary: Summary,
        listed: bool,
    },
    /// The run's results cannot be read in this form: it has none, and
    /// the plan may know another ([`super::Plan::fallback`]; libtest's
    /// binaries refusing the JSON flags).
    Unreadable,
    /// Any other line, for the console.
    Text {
        stream: Stream,
        line: String,
    },
}

/// Reads the lines of one run of libtest's (or nextest's).
#[derive(Debug, Default)]
pub struct Parser {
    /// The helper marks each binary on stdout; cargo's stderr lines are
    /// then left alone.
    markers: bool,
    /// nextest's names carry their binary.
    nextest: bool,
    artifacts: Vec<Artifact>,
    binaries: Vec<Binary>,
    /// The binary whose suite the stdout lines belong to.
    current: Option<usize>,
    /// It was announced and its suite has not started.
    fresh: bool,
    /// Binaries cargo announced on stderr whose suites have not started.
    announced: VecDeque<Binary>,
    /// Stdout lines of a suite whose announcement has not come.
    held: Vec<String>,
    /// Inside a suite of the text format.
    in_suite: bool,
    /// The test whose output block (`---- name stdout ----`) is open.
    block: Option<(String, String)>,
}

impl super::Reader for Parser {
    fn feed(&mut self, stream: Stream, line: &str) -> Vec<TestEvent> {
        Parser::feed(self, stream, line)
    }

    fn finish(&mut self) -> Vec<TestEvent> {
        Parser::finish(self)
    }
}

impl Parser {
    /// A parser for a run whose binaries the helper marks (`markers`), or
    /// which nextest runs.
    pub fn new(markers: bool, nextest: bool) -> Parser {
        Parser {
            markers,
            nextest,
            ..Parser::default()
        }
    }

    /// The run's binaries so far; an event's `binary` indexes them.
    pub fn binaries(&self) -> &[Binary] {
        &self.binaries
    }

    /// The events of one line (without its newline).
    pub fn feed(&mut self, stream: Stream, line: &str) -> Vec<TestEvent> {
        let mut out = Vec::new();
        match stream {
            Stream::Stdout => {
                if self.held.is_empty() {
                    self.stdout(line, &mut out);
                } else {
                    self.held.push(line.to_string());
                }
            }
            Stream::Stderr => self.stderr(line, &mut out),
        }
        out
    }

    /// The process ended: what was still waiting comes out, a suite
    /// without an announcement under a binary of no name.
    pub fn finish(&mut self) -> Vec<TestEvent> {
        let mut out = Vec::new();
        while !self.held.is_empty() {
            self.announced.push_back(Binary {
                package: None,
                manifest_dir: None,
                name: "tests".into(),
                kind: BinaryKind::Unknown,
                executable: None,
            });
            self.release(&mut out);
        }
        self.close_block(true, &mut out);
        out
    }

    fn release(&mut self, out: &mut Vec<TestEvent>) {
        let held = std::mem::take(&mut self.held);
        for line in held {
            if self.held.is_empty() {
                self.stdout(&line, out);
            } else {
                self.held.push(line);
            }
        }
    }

    fn stderr(&mut self, line: &str, out: &mut Vec<TestEvent>) {
        let plain = strip_ansi(line);
        let text = plain.trim();
        if text.contains(REFUSED) {
            out.push(TestEvent::Unreadable);
        }
        if !self.markers && !self.nextest {
            let announced = if let Some(rest) = text.strip_prefix("Running ") {
                rest.strip_suffix(')')
                    .and_then(|r| r.rsplit_once(" ("))
                    .map(|(_, exe)| self.executable(PathBuf::from(exe), None, None))
            } else {
                text.strip_prefix("Doc-tests ")
                    .map(|name| self.doctests(name.trim(), None, None))
            };
            if let Some(binary) = announced {
                self.announced.push_back(binary);
                out.push(TestEvent::Text {
                    stream: Stream::Stderr,
                    line: line.to_string(),
                });
                self.release(out);
                return;
            }
        }
        out.push(TestEvent::Text {
            stream: Stream::Stderr,
            line: line.to_string(),
        });
    }

    fn stdout(&mut self, line: &str, out: &mut Vec<TestEvent>) {
        if let Some(rest) = line.strip_prefix(BINARY_MARKER) {
            let mut fields = rest.split('\t').skip(1);
            let (package, dir) = (fields.next(), fields.next());
            if let Some(exe) = fields.next() {
                self.close_block(true, out);
                let binary = self.executable(PathBuf::from(exe), package, dir);
                self.announce(binary, out);
                return;
            }
        }
        if let Some(rest) = line.strip_prefix(DOC_MARKER) {
            let mut fields = rest.split('\t').skip(1);
            let (package, dir) = (fields.next(), fields.next());
            if let Some(name) = fields.next() {
                self.close_block(true, out);
                let binary = self.doctests(name, package, dir);
                self.announce(binary, out);
                return;
            }
        }
        let trimmed = line.trim();
        if trimmed.starts_with('{') {
            if let Some(message) = cargo::parse_message(trimmed) {
                match message {
                    Message::Artifact(artifact) => {
                        self.artifacts.push(artifact);
                    }
                    Message::Finished { success } => out.push(TestEvent::BuildFinished { success }),
                    Message::Other => {}
                }
                return;
            }
            if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                if self.libtest(line, &value, out) {
                    return;
                }
            }
        }
        if self.human(line, trimmed, out) {
            return;
        }
        out.push(TestEvent::Text {
            stream: Stream::Stdout,
            line: line.to_string(),
        });
    }

    /// The binary an executable is: by the build's artifacts, else by its
    /// file's name without cargo's hash.
    fn executable(&self, exe: PathBuf, package: Option<&str>, dir: Option<&str>) -> Binary {
        let file = exe.file_name();
        let artifact = self.artifacts.iter().rev().find(|a| {
            a.executable
                .as_ref()
                .is_some_and(|e| *e == exe || (exe.is_relative() && e.file_name() == file))
        });
        let stem = exe
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = match stem.rsplit_once('-') {
            Some((name, hash))
                if hash.len() == 16 && hash.chars().all(|c| c.is_ascii_hexdigit()) =>
            {
                name.to_string()
            }
            _ => stem,
        };
        let non_empty = |s: Option<&str>| s.filter(|s| !s.is_empty()).map(str::to_string);
        Binary {
            package: non_empty(package).or_else(|| artifact.map(Artifact::package_name)),
            manifest_dir: non_empty(dir).map(PathBuf::from).or_else(|| {
                artifact.and_then(|a| a.manifest_path.parent().map(|p| p.to_path_buf()))
            }),
            name: artifact.map(|a| a.target_name.clone()).unwrap_or(name),
            kind: artifact.map(kind_of).unwrap_or(BinaryKind::Unknown),
            executable: Some(artifact.and_then(|a| a.executable.clone()).unwrap_or(exe)),
        }
    }

    /// A crate's doctests; the package by the library of that name the
    /// build made, when the helper did not say.
    fn doctests(&self, name: &str, package: Option<&str>, dir: Option<&str>) -> Binary {
        let artifact = self.artifacts.iter().rev().find(|a| {
            kind_of(a) == BinaryKind::Lib && !a.test && a.target_name.replace('-', "_") == name
        });
        let non_empty = |s: Option<&str>| s.filter(|s| !s.is_empty()).map(str::to_string);
        Binary {
            package: non_empty(package).or_else(|| artifact.map(Artifact::package_name)),
            manifest_dir: non_empty(dir).map(PathBuf::from).or_else(|| {
                artifact.and_then(|a| a.manifest_path.parent().map(|p| p.to_path_buf()))
            }),
            name: name.to_string(),
            kind: BinaryKind::Doc,
            executable: None,
        }
    }

    /// Makes `binary` the current one; one heard of before keeps its number.
    fn announce(&mut self, binary: Binary, out: &mut Vec<TestEvent>) -> usize {
        let known = self.binaries.iter().position(|b| {
            b.package == binary.package && b.kind == binary.kind && b.name == binary.name
        });
        let index = known.unwrap_or(self.binaries.len());
        if known.is_none() {
            self.binaries.push(binary.clone());
        }
        out.push(TestEvent::Suite {
            suite: index,
            info: binary.suite(),
        });
        self.current = Some(index);
        self.fresh = true;
        self.in_suite = false;
        index
    }

    /// The binary a starting suite belongs to; `None` when its
    /// announcement has not come and the line has to wait.
    fn suite_binary(&mut self, out: &mut Vec<TestEvent>) -> Option<usize> {
        if self.fresh {
            self.fresh = false;
            return self.current;
        }
        if let Some(binary) = self.announced.pop_front() {
            let index = self.announce(binary, out);
            self.fresh = false;
            return Some(index);
        }
        if self.markers {
            // A suite the helper did not mark: no name to give it.
            let binary = Binary {
                package: None,
                manifest_dir: None,
                name: "tests".into(),
                kind: BinaryKind::Unknown,
                executable: None,
            };
            let index = self.announce(binary, out);
            self.fresh = false;
            return Some(index);
        }
        None
    }

    /// The binary of a nextest event and the test's own name.
    fn nextest_test(&mut self, name: &str, out: &mut Vec<TestEvent>) -> (usize, String) {
        let Some((prefix, test)) = name.split_once('$') else {
            let index = self
                .current
                .unwrap_or_else(|| self.nextest_binary(None, "tests", BinaryKind::Unknown, out));
            return (index, name.to_string());
        };
        let (package, binary) = match prefix.split_once("::") {
            Some((package, binary)) => (Some(package), binary),
            None => (None, prefix),
        };
        let known = self.binaries.iter().position(|b| {
            b.name == binary && b.package.as_deref() == package && b.kind != BinaryKind::Doc
        });
        let index =
            known.unwrap_or_else(|| self.nextest_binary(package, binary, BinaryKind::Unknown, out));
        (index, test.to_string())
    }

    fn nextest_binary(
        &mut self,
        package: Option<&str>,
        name: &str,
        kind: BinaryKind,
        out: &mut Vec<TestEvent>,
    ) -> usize {
        if let Some(index) = self
            .binaries
            .iter()
            .position(|b| b.name == name && b.package.as_deref() == package)
        {
            return index;
        }
        let binary = Binary {
            package: package.map(str::to_string),
            manifest_dir: None,
            name: name.to_string(),
            kind,
            executable: None,
        };
        self.announce(binary, out)
    }

    /// A line of libtest's JSON; false when it is some other JSON.
    fn libtest(&mut self, line: &str, value: &Value, out: &mut Vec<TestEvent>) -> bool {
        let text = |key: &str| value.get(key).and_then(Value::as_str);
        let count = |key: &str| value.get(key).and_then(Value::as_u64).unwrap_or(0) as usize;
        let seconds = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_f64)
                .filter(|s| s.is_finite() && *s >= 0.0)
                .map(Duration::from_secs_f64)
        };
        let (Some(kind), event) = (text("type"), text("event")) else {
            return false;
        };
        match (kind, event) {
            ("suite", Some(event)) => {
                let binary = if self.nextest {
                    let meta = value.get("nextest");
                    let field = |key: &str| meta.and_then(|m| m.get(key)).and_then(Value::as_str);
                    let kind = match field("kind") {
                        Some("lib" | "proc-macro") => BinaryKind::Lib,
                        Some("bin") => BinaryKind::Bin,
                        Some("test") => BinaryKind::Test,
                        Some("bench") => BinaryKind::Bench,
                        Some("example") => BinaryKind::Example,
                        _ => BinaryKind::Unknown,
                    };
                    let name = field("test_binary").unwrap_or("tests").to_string();
                    let index = self.nextest_binary(field("crate"), &name, kind, out);
                    // A binary first heard of through a test has no kind yet.
                    if kind != BinaryKind::Unknown
                        && self.binaries[index].kind == BinaryKind::Unknown
                    {
                        self.binaries[index].kind = kind;
                        out.push(TestEvent::Suite {
                            suite: index,
                            info: self.binaries[index].suite(),
                        });
                    }
                    index
                } else if matches!(event, "started" | "discovery") {
                    match self.suite_binary(out) {
                        Some(index) => index,
                        None => {
                            self.held.push(line.to_string());
                            return true;
                        }
                    }
                } else {
                    match self.current {
                        Some(index) => index,
                        None => return false,
                    }
                };
                match event {
                    "started" => out.push(TestEvent::SuiteStarted {
                        suite: binary,
                        test_count: count("test_count"),
                    }),
                    "discovery" => {}
                    "completed" => out.push(TestEvent::SuiteFinished {
                        suite: binary,
                        summary: Summary::default(),
                        listed: true,
                    }),
                    "ok" | "failed" => out.push(TestEvent::SuiteFinished {
                        suite: binary,
                        summary: Summary {
                            passed: count("passed"),
                            failed: count("failed"),
                            ignored: count("ignored"),
                            measured: count("measured"),
                            filtered_out: count("filtered_out"),
                            duration: seconds("exec_time"),
                        },
                        listed: false,
                    }),
                    _ => return false,
                }
                true
            }
            ("test" | "bench", _) => {
                let Some(name) = text("name") else {
                    return false;
                };
                let (binary, name) = if self.nextest {
                    self.nextest_test(name, out)
                } else {
                    match self.current {
                        Some(index) => (index, name.to_string()),
                        None => return false,
                    }
                };
                if kind == "bench" {
                    let number = |key: &str| value.get(key).and_then(Value::as_f64);
                    out.push(TestEvent::Bench {
                        suite: binary,
                        name,
                        median: number("median").unwrap_or(0.0),
                        deviation: number("deviation").unwrap_or(0.0),
                        mib_per_second: number("mib_per_second"),
                    });
                    return true;
                }
                let message = text("message")
                    .or(text("ignore_message"))
                    .filter(|m| !m.is_empty())
                    .map(str::to_string);
                let outcome = match event {
                    Some("started") => {
                        out.push(TestEvent::Started {
                            suite: binary,
                            name,
                        });
                        return true;
                    }
                    Some("timeout") => {
                        out.push(TestEvent::Timeout {
                            suite: binary,
                            name,
                        });
                        return true;
                    }
                    Some("discovered") => {
                        let line = count("start_line") as u32;
                        let location = text("source_path")
                            .filter(|p| !p.is_empty() && line > 0)
                            .map(|path| Location {
                                path: path.to_string(),
                                line,
                                column: count("start_col") as u32,
                            });
                        out.push(TestEvent::Discovered {
                            suite: binary,
                            name,
                            ignored: value.get("ignore").and_then(Value::as_bool) == Some(true),
                            message,
                            location,
                        });
                        return true;
                    }
                    Some("ok") => Outcome::Passed,
                    Some("failed") => Outcome::Failed,
                    Some("ignored") => Outcome::Ignored,
                    _ => return false,
                };
                out.push(TestEvent::Finished {
                    suite: binary,
                    name,
                    outcome,
                    duration: seconds("exec_time"),
                    output: text("stdout").map(str::to_string),
                    message,
                });
                true
            }
            _ => false,
        }
    }

    /// Ends the open output block. libtest prints the output, a newline,
    /// and one more after the section's `last` block.
    fn close_block(&mut self, last: bool, out: &mut Vec<TestEvent>) {
        if let (Some((name, text)), Some(binary)) = (self.block.take(), self.current) {
            let mut text = text;
            for _ in 0..1 + usize::from(last) {
                if text.ends_with('\n') {
                    text.pop();
                }
            }
            out.push(TestEvent::Output {
                suite: binary,
                name,
                text,
            });
        }
    }

    /// A line of libtest's text format. Such a line is shown as well, so
    /// it comes out as [`TestEvent::Text`] next to what it means; false
    /// when it means nothing.
    fn human(&mut self, line: &str, trimmed: &str, out: &mut Vec<TestEvent>) -> bool {
        let shown = |out: &mut Vec<TestEvent>| {
            out.push(TestEvent::Text {
                stream: Stream::Stdout,
                line: line.to_string(),
            })
        };
        if let Some(count) = running_tests(trimmed) {
            let Some(binary) = self.suite_binary(out) else {
                self.held.push(line.to_string());
                return true;
            };
            self.in_suite = true;
            self.block = None;
            out.push(TestEvent::SuiteStarted {
                suite: binary,
                test_count: count,
            });
            shown(out);
            return true;
        }
        let (true, Some(binary)) = (self.in_suite, self.current) else {
            return false;
        };
        if let Some(name) = line
            .strip_prefix("---- ")
            .and_then(|l| l.strip_suffix(" stdout ----"))
        {
            self.close_block(false, out);
            self.block = Some((name.to_string(), String::new()));
            shown(out);
            return true;
        }
        if matches!(trimmed, "failures:" | "successes:") && trimmed == line {
            self.close_block(true, out);
            shown(out);
            return true;
        }
        if let Some(summary) = line.strip_prefix("test result: ").and_then(result_line) {
            self.close_block(true, out);
            self.in_suite = false;
            out.push(TestEvent::SuiteFinished {
                suite: binary,
                summary,
                listed: false,
            });
            shown(out);
            return true;
        }
        if let Some((_, text)) = &mut self.block {
            text.push_str(line);
            text.push('\n');
            shown(out);
            return true;
        }
        let Some(event) = test_line(line, binary) else {
            return false;
        };
        out.push(event);
        shown(out);
        true
    }
}

fn kind_of(artifact: &Artifact) -> BinaryKind {
    let is = |kind: &str| artifact.kinds.iter().any(|k| k == kind);
    if is("test") {
        BinaryKind::Test
    } else if is("bench") {
        BinaryKind::Bench
    } else if is("example") {
        BinaryKind::Example
    } else if is("bin") {
        BinaryKind::Bin
    } else if artifact.kinds.is_empty() {
        BinaryKind::Unknown
    } else {
        BinaryKind::Lib
    }
}

/// `running 2 tests`, `running 1 test`.
fn running_tests(line: &str) -> Option<usize> {
    let rest = line.strip_prefix("running ")?;
    let (count, word) = rest.split_once(' ')?;
    matches!(word, "test" | "tests")
        .then(|| count.parse().ok())
        .flatten()
}

/// `test <name> ... ok`, `FAILED`, `ignored, <reason>`, `ok <0.001s>`,
/// `bench: 52.65 ns/iter (+/- 2.44) = 19692 MB/s`.
fn test_line(line: &str, binary: usize) -> Option<TestEvent> {
    let rest = line.strip_prefix("test ")?;
    let (name, result) = rest.rsplit_once(" ... ")?;
    let mut name = name.trim_end();
    // What libtest and rustdoc add to a name in this format only.
    for suffix in [" - should panic", " - compile fail", " - compile"] {
        name = name.strip_suffix(suffix).unwrap_or(name);
    }
    let name = name.to_string();
    let result = result.trim();
    if let Some(bench) = result.strip_prefix("bench:") {
        let number = |text: &str| text.trim().replace(',', "").parse::<f64>().ok();
        let (median, rest) = bench.split_once("ns/iter")?;
        let deviation = rest
            .split_once("(+/-")
            .and_then(|(_, r)| r.split_once(')'))
            .and_then(|(d, _)| number(d));
        let mib_per_second = rest
            .split_once("= ")
            .and_then(|(_, r)| number(r.trim_end_matches("MB/s")));
        return Some(TestEvent::Bench {
            suite: binary,
            name,
            median: number(median)?,
            deviation: deviation.unwrap_or(0.0),
            mib_per_second,
        });
    }
    // `ok <0.001s>` with `--report-time`.
    let (word, duration) = match result.split_once(" <") {
        Some((word, time)) => (
            word,
            time.strip_suffix("s>")
                .and_then(|t| t.parse::<f64>().ok())
                .filter(|s| s.is_finite() && *s >= 0.0)
                .map(Duration::from_secs_f64),
        ),
        None => (result, None),
    };
    let (outcome, message) = match word {
        "ok" => (Outcome::Passed, None),
        "FAILED" => (Outcome::Failed, None),
        "ignored" => (Outcome::Ignored, None),
        _ => (
            Outcome::Ignored,
            Some(word.strip_prefix("ignored, ")?.to_string()),
        ),
    };
    Some(TestEvent::Finished {
        suite: binary,
        name,
        outcome,
        duration,
        output: None,
        message,
    })
}

/// What follows `test result: `: `ok. 3 passed; 9 failed; 2 ignored;
/// 0 measured; 0 filtered out; finished in 0.00s`.
fn result_line(rest: &str) -> Option<Summary> {
    let (_, counts) = rest.split_once(". ")?;
    let mut summary = Summary::default();
    let mut any = false;
    for part in counts.split("; ") {
        if let Some(time) = part.strip_prefix("finished in ") {
            summary.duration = time
                .trim()
                .strip_suffix('s')
                .and_then(|t| t.parse::<f64>().ok())
                .filter(|s| s.is_finite() && *s >= 0.0)
                .map(Duration::from_secs_f64);
            continue;
        }
        let (number, what) = part.split_once(' ')?;
        let number = number.parse().ok()?;
        match what.trim() {
            "passed" => summary.passed = number,
            "failed" => summary.failed = number,
            "ignored" => summary.ignored = number,
            "measured" => summary.measured = number,
            "filtered out" => summary.filtered_out = number,
            _ => continue,
        }
        any = true;
    }
    any.then_some(summary)
}

/// The line without terminal escapes (`cargo --color=always`).
fn strip_ansi(line: &str) -> String {
    if !line.contains('\u{1b}') {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        if chars.next() == Some('[') {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_all(parser: &mut Parser, lines: &[(Stream, &str)]) -> Vec<TestEvent> {
        let mut out = Vec::new();
        for (stream, line) in lines {
            out.extend(parser.feed(*stream, line));
        }
        out.extend(parser.finish());
        out
    }

    fn meaningful(events: Vec<TestEvent>) -> Vec<TestEvent> {
        events
            .into_iter()
            .filter(|e| !matches!(e, TestEvent::Text { .. }))
            .collect()
    }

    const ARTIFACT: &str = r#"{"reason":"compiler-artifact","package_id":"path+file:///w/a#fx-a@0.1.0","manifest_path":"/w/a/Cargo.toml","target":{"kind":["lib"],"crate_types":["lib"],"name":"fx_a","src_path":"/w/a/src/lib.rs","edition":"2021","doc":true,"doctest":true,"test":true},"profile":{"opt_level":"0","debuginfo":2,"debug_assertions":true,"overflow_checks":true,"test":true},"features":[],"filenames":["/w/target/debug/deps/fx_a-a31b3bb8b9b812c7"],"executable":"/w/target/debug/deps/fx_a-a31b3bb8b9b812c7","fresh":true}"#;
    const LIB: &str = r#"{"reason":"compiler-artifact","package_id":"path+file:///w/a#fx-a@0.1.0","manifest_path":"/w/a/Cargo.toml","target":{"kind":["lib"],"crate_types":["lib"],"name":"fx_a","src_path":"/w/a/src/lib.rs","edition":"2021","doc":true,"doctest":true,"test":true},"profile":{"opt_level":"0","debuginfo":2,"debug_assertions":true,"overflow_checks":true,"test":false},"features":[],"filenames":["/w/target/debug/libfx_a.rlib"],"executable":null,"fresh":true}"#;

    #[test]
    fn the_helpers_markers_name_the_binaries() {
        let mut parser = Parser::new(true, false);
        let events = feed_all(
            &mut parser,
            &[
                (Stream::Stdout, ARTIFACT),
                (
                    Stream::Stdout,
                    r#"{"reason":"build-finished","success":true}"#,
                ),
                // cargo's own line, which the marker makes needless.
                (
                    Stream::Stderr,
                    "     Running unittests src/lib.rs (target/debug/deps/fx_a-a31b3bb8b9b812c7)",
                ),
                (
                    Stream::Stdout,
                    "##weep-test-binary\tfx-a\t/w/a\t/w/target/debug/deps/fx_a-a31b3bb8b9b812c7",
                ),
                (
                    Stream::Stdout,
                    r#"{ "type": "suite", "event": "started", "test_count": 2 }"#,
                ),
                (
                    Stream::Stdout,
                    r#"{ "type": "test", "event": "started", "name": "tests::a" }"#,
                ),
                (
                    Stream::Stdout,
                    r#"{ "type": "test", "name": "tests::a", "event": "ok", "exec_time": 0.5, "stdout": "hello\n" }"#,
                ),
                (
                    Stream::Stdout,
                    r#"{ "type": "test", "name": "tests::b", "event": "ignored", "message": "too slow" }"#,
                ),
                (Stream::Stdout, "a line of its own"),
                (
                    Stream::Stdout,
                    r#"{ "type": "suite", "event": "ok", "passed": 1, "failed": 0, "ignored": 1, "measured": 0, "filtered_out": 3, "exec_time": 0.75 }"#,
                ),
                (Stream::Stdout, "##weep-test-doc\tfx-a\t/w/a\tfx_a"),
                (
                    Stream::Stdout,
                    r#"{ "type": "suite", "event": "started", "test_count": 0 }"#,
                ),
            ],
        );
        let texts: Vec<&TestEvent> = events
            .iter()
            .filter(|e| matches!(e, TestEvent::Text { .. }))
            .collect();
        assert_eq!(texts.len(), 2, "{texts:?}");
        let events = meaningful(events);
        // The build's artifacts stay the parser's own.
        assert_eq!(events[0], TestEvent::BuildFinished { success: true });
        let events = [&events[..1], &events[..]].concat();
        assert_eq!(
            events[2],
            TestEvent::Suite {
                suite: 0,
                info: Binary {
                    package: Some("fx-a".into()),
                    manifest_dir: Some("/w/a".into()),
                    name: "fx_a".into(),
                    kind: BinaryKind::Lib,
                    executable: Some("/w/target/debug/deps/fx_a-a31b3bb8b9b812c7".into()),
                }
                .suite()
            }
        );
        assert_eq!(
            events[3],
            TestEvent::SuiteStarted {
                suite: 0,
                test_count: 2
            }
        );
        assert_eq!(
            events[5],
            TestEvent::Finished {
                suite: 0,
                name: "tests::a".into(),
                outcome: Outcome::Passed,
                duration: Some(Duration::from_millis(500)),
                output: Some("hello\n".into()),
                message: None,
            }
        );
        assert!(matches!(
            &events[6],
            TestEvent::Finished { outcome: Outcome::Ignored, message: Some(m), .. } if m == "too slow"
        ));
        assert_eq!(
            events[7],
            TestEvent::SuiteFinished {
                suite: 0,
                summary: Summary {
                    passed: 1,
                    ignored: 1,
                    filtered_out: 3,
                    duration: Some(Duration::from_millis(750)),
                    ..Summary::default()
                },
                listed: false,
            }
        );
        assert!(matches!(
            &events[8],
            TestEvent::Suite { suite: 1, info } if info.kind == BinaryKind::Doc.word() && info.name == "fx_a"
        ));
        assert_eq!(parser.binaries().len(), 2);
    }

    #[test]
    fn a_binary_without_an_artifact_is_named_by_its_file() {
        let mut parser = Parser::new(true, false);
        let events = parser.feed(
            Stream::Stdout,
            "##weep-test-binary\tpkg\t/w\t/w/target/debug/deps/integ-c008ac2c8a0dd8f0",
        );
        assert!(matches!(
            &events[0],
            TestEvent::Suite { info, .. } if info.name == "integ" && info.kind == BinaryKind::Unknown.word()
        ));
    }

    const HUMAN: &[&str] = &[
        "",
        "running 4 tests",
        "test tests::ignored_why ... ignored, too slow",
        "test tests::fails ... FAILED",
        "test tests::should - should panic ... ok",
        "test tests::passes ... ok",
        "",
        "successes:",
        "",
        "---- tests::passes stdout ----",
        "hello out",
        "",
        "",
        "successes:",
        "    tests::passes",
        "",
        "failures:",
        "",
        "---- tests::fails stdout ----",
        "",
        "thread 'tests::fails' (1) panicked at a/src/lib.rs:19:29:",
        "boom",
        "",
        "",
        "failures:",
        "    tests::fails",
        "",
        "test result: FAILED. 2 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.25s",
        "",
    ];

    #[test]
    fn the_text_format_gives_the_same_events() {
        let mut parser = Parser::new(false, false);
        let mut lines = vec![
            (Stream::Stdout, ARTIFACT),
            (Stream::Stdout, LIB),
            (
                Stream::Stderr,
                "\u{1b}[1m\u{1b}[32m     Running\u{1b}[0m unittests src/lib.rs (target/debug/deps/fx_a-a31b3bb8b9b812c7)",
            ),
        ];
        lines.extend(HUMAN.iter().map(|l| (Stream::Stdout, *l)));
        lines.push((Stream::Stderr, "   Doc-tests fx_a"));
        lines.push((Stream::Stdout, "running 1 test"));
        lines.push((
            Stream::Stdout,
            "test a/src/lib.rs - add (line 3) - compile fail ... ok",
        ));
        let all = feed_all(&mut parser, &lines);
        // Every line of text is still there for the console.
        let texts = all
            .iter()
            .filter(|e| matches!(e, TestEvent::Text { .. }))
            .count();
        assert_eq!(texts, lines.len() - 2);
        let events = meaningful(all);
        // Two artifacts came before these, which stay the parser's own.
        let events = [&events[..1], &events[..1], &events[..]].concat();
        assert!(matches!(
            &events[2],
            TestEvent::Suite { suite: 0, info }
                if info.above == ["fx-a"] && info.kind == BinaryKind::Lib.word()
                    && info.dir.as_deref() == Some(std::path::Path::new("/w/a"))
        ));
        assert_eq!(
            events[3],
            TestEvent::SuiteStarted {
                suite: 0,
                test_count: 4
            }
        );
        let finished: Vec<(String, Outcome, Option<String>)> = events
            .iter()
            .filter_map(|e| match e {
                TestEvent::Finished {
                    name,
                    outcome,
                    message,
                    ..
                } => Some((name.clone(), *outcome, message.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            finished,
            vec![
                (
                    "tests::ignored_why".into(),
                    Outcome::Ignored,
                    Some("too slow".into())
                ),
                ("tests::fails".into(), Outcome::Failed, None),
                ("tests::should".into(), Outcome::Passed, None),
                ("tests::passes".into(), Outcome::Passed, None),
                ("a/src/lib.rs - add (line 3)".into(), Outcome::Passed, None),
            ]
        );
        let outputs: Vec<(&str, &str)> = events
            .iter()
            .filter_map(|e| match e {
                TestEvent::Output { name, text, .. } => Some((name.as_str(), text.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(
            outputs,
            vec![
                ("tests::passes", "hello out\n"),
                (
                    "tests::fails",
                    "\nthread 'tests::fails' (1) panicked at a/src/lib.rs:19:29:\nboom\n"
                ),
            ]
        );
        assert!(events.iter().any(|e| matches!(
            e,
            TestEvent::SuiteFinished { suite: 0, summary, listed: false }
                if summary.failed == 1 && summary.passed == 2
                    && summary.duration == Some(Duration::from_millis(250))
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            TestEvent::Suite { suite: 1, info }
                if info.kind == BinaryKind::Doc.word() && info.above == ["fx-a"]
        )));
    }

    #[test]
    fn a_suite_waits_for_its_announcement() {
        // Stdout overtakes stderr: the first binary's whole output arrives
        // before cargo's line about it.
        let mut parser = Parser::new(false, false);
        let mut events = Vec::new();
        for line in ["running 1 test", "test a ... ok"] {
            events.extend(parser.feed(Stream::Stdout, line));
        }
        assert!(events.is_empty());
        events.extend(parser.feed(
            Stream::Stderr,
            "     Running tests/one.rs (target/debug/deps/one-c008ac2c8a0dd8f0)",
        ));
        events.extend(parser.feed(
            Stream::Stderr,
            "     Running tests/two.rs (target/debug/deps/two-c008ac2c8a0dd8f0)",
        ));
        events.extend(parser.feed(
            Stream::Stdout,
            "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s",
        ));
        events.extend(parser.feed(Stream::Stdout, "running 1 test"));
        events.extend(parser.feed(Stream::Stdout, "test b ... FAILED"));
        // A suite nobody announces gets a name at the end.
        events.extend(parser.feed(Stream::Stdout, "running 1 test"));
        events.extend(parser.feed(Stream::Stdout, "test c ... ok"));
        events.extend(parser.finish());
        let seen: Vec<(usize, String)> = events
            .iter()
            .filter_map(|e| match e {
                TestEvent::Finished {
                    suite: binary,
                    name,
                    ..
                } => Some((*binary, name.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            seen,
            vec![(0, "a".into()), (1, "b".into()), (2, "c".into())]
        );
        let names: Vec<&str> = parser.binaries().iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["one", "two", "tests"]);
    }

    #[test]
    fn benches_and_timings_are_read_in_both_formats() {
        let mut parser = Parser::new(true, false);
        let events = feed_all(
            &mut parser,
            &[
                (
                    Stream::Stdout,
                    "##weep-test-binary\tbn\t/w\t/w/target/release/deps/bn-0123456789abcdef",
                ),
                (
                    Stream::Stdout,
                    r#"{ "type": "suite", "event": "started", "test_count": 2 }"#,
                ),
                (
                    Stream::Stdout,
                    r#"{ "type": "bench", "name": "bytes", "median": 52.669536781471265, "deviation": 2.813573142925719, "mib_per_second": 19692 }"#,
                ),
                (
                    Stream::Stdout,
                    r#"{ "type": "test", "event": "timeout", "name": "slow" }"#,
                ),
                (
                    Stream::Stdout,
                    r#"{ "type": "suite", "event": "ok", "passed": 0, "failed": 0, "ignored": 0, "measured": 1, "filtered_out": 0, "exec_time": 3.0 }"#,
                ),
                (
                    Stream::Stdout,
                    "##weep-test-binary\tbn\t/w\t/w/target/release/deps/other-0123456789abcdef",
                ),
                (Stream::Stdout, "running 2 tests"),
                (
                    Stream::Stdout,
                    "test bytes ... bench:       1,052.65 ns/iter (+/- 2.44) = 19692 MB/s",
                ),
                (
                    Stream::Stdout,
                    "test sums  ... bench:           0.25 ns/iter (+/- 0.00)",
                ),
                (Stream::Stdout, "test t ... ok <0.125s>"),
            ],
        );
        let events = meaningful(events);
        assert!(events.contains(&TestEvent::Bench {
            suite: 0,
            name: "bytes".into(),
            median: 52.669536781471265,
            deviation: 2.813573142925719,
            mib_per_second: Some(19692.0),
        }));
        assert!(events.contains(&TestEvent::Timeout {
            suite: 0,
            name: "slow".into()
        }));
        assert!(events.contains(&TestEvent::Bench {
            suite: 1,
            name: "bytes".into(),
            median: 1052.65,
            deviation: 2.44,
            mib_per_second: Some(19692.0),
        }));
        assert!(events.contains(&TestEvent::Bench {
            suite: 1,
            name: "sums".into(),
            median: 0.25,
            deviation: 0.0,
            mib_per_second: None,
        }));
        assert!(events.iter().any(|e| matches!(
            e,
            TestEvent::Finished { name, duration: Some(d), .. }
                if name == "t" && *d == Duration::from_millis(125)
        )));
    }

    #[test]
    fn a_listing_gives_each_tests_place() {
        let mut parser = Parser::new(true, false);
        let events = feed_all(
            &mut parser,
            &[
                (
                    Stream::Stdout,
                    "##weep-test-binary\tfx-a\t/w/a\t/w/target/debug/deps/fx_a-a31b3bb8b9b812c7",
                ),
                (
                    Stream::Stdout,
                    r#"{ "type": "suite", "event": "discovery" }"#,
                ),
                (
                    Stream::Stdout,
                    r#"{ "type": "test", "event": "discovered", "name": "tests::ignored_why", "ignore": true, "ignore_message": "too slow", "source_path": "a/src/lib.rs", "start_line": 33, "start_col": 39, "end_line": 33, "end_col": 50 }"#,
                ),
                (
                    Stream::Stdout,
                    r#"{ "type": "test", "event": "discovered", "name": "a/src/lib.rs - add (line 3)", "ignore": false, "ignore_message": "", "source_path": "", "start_line": 0, "start_col": 0, "end_line": 0, "end_col": 0 }"#,
                ),
                (
                    Stream::Stdout,
                    r#"{ "type": "suite", "event": "completed", "tests": 2, "benchmarks": 0, "total": 2, "ignored": 1 }"#,
                ),
            ],
        );
        let events = meaningful(events);
        assert_eq!(
            events[1],
            TestEvent::Discovered {
                suite: 0,
                name: "tests::ignored_why".into(),
                ignored: true,
                message: Some("too slow".into()),
                location: Location::parse("a/src/lib.rs:33:39"),
            }
        );
        assert!(matches!(
            &events[2],
            TestEvent::Discovered {
                location: None,
                ignored: false,
                message: None,
                ..
            }
        ));
        assert!(matches!(
            events[3],
            TestEvent::SuiteFinished { listed: true, .. }
        ));
    }

    #[test]
    fn nextest_names_carry_their_binary() {
        // cargo-nextest 0.9.136, `--message-format libtest-json-plus`:
        // suites overlap, and one is reported started and finished twice.
        let mut parser = Parser::new(false, true);
        let events = feed_all(
            &mut parser,
            &[
                (
                    Stream::Stdout,
                    r#"{"type":"suite","event":"started","test_count":14,"nextest":{"crate":"fx-a","test_binary":"fx_a","kind":"lib"}}"#,
                ),
                (
                    Stream::Stdout,
                    r#"{"type":"test","event":"started","name":"fx-a::fx_a$tests::fails_eq"}"#,
                ),
                (
                    Stream::Stdout,
                    r#"{"type":"suite","event":"started","test_count":2,"nextest":{"crate":"fx-a","test_binary":"integ","kind":"test"}}"#,
                ),
                (
                    Stream::Stdout,
                    r#"{"type":"test","event":"started","name":"fx-a::integ$integ_ok"}"#,
                ),
                (
                    Stream::Stdout,
                    r#"{"type":"test","event":"failed","name":"fx-a::fx_a$tests::fails_eq","exec_time":0.00535581,"stdout":"boom\n"}"#,
                ),
                (
                    Stream::Stdout,
                    r#"{"type":"test","event":"ok","name":"fx-a::integ$integ_ok","exec_time":0.006563684}"#,
                ),
                (
                    Stream::Stdout,
                    r#"{"type":"suite","event":"failed","passed":2,"failed":8,"ignored":2,"measured":0,"filtered_out":0,"exec_time":0.059833678,"nextest":{"crate":"fx-a","test_binary":"fx_a","kind":"lib"}}"#,
                ),
                (
                    Stream::Stdout,
                    r#"{"type":"suite","event":"started","test_count":14,"nextest":{"crate":"fx-a","test_binary":"fx_a","kind":"lib"}}"#,
                ),
                (
                    Stream::Stdout,
                    r#"{"type":"test","event":"ok","name":"fx-a::fx_a$tests::nested::inner","exec_time":0.007333506}"#,
                ),
                (
                    Stream::Stdout,
                    r#"{"type":"test","event":"ok","name":"fx-b::fx_b$tests::b_ok","exec_time":0.007}"#,
                ),
                // nextest's own report, where libtest's lines are quoted.
                (Stream::Stderr, "    test tests::fails_eq ... FAILED"),
                (Stream::Stderr, "    running 1 test"),
            ],
        );
        let events = meaningful(events);
        let names: Vec<(Option<&str>, &str, BinaryKind)> = parser
            .binaries()
            .iter()
            .map(|b| (b.package.as_deref(), b.name.as_str(), b.kind))
            .collect();
        assert_eq!(
            names,
            [
                (Some("fx-a"), "fx_a", BinaryKind::Lib),
                (Some("fx-a"), "integ", BinaryKind::Test),
                (Some("fx-b"), "fx_b", BinaryKind::Unknown),
            ]
        );
        let finished: Vec<(usize, &str, Outcome)> = events
            .iter()
            .filter_map(|e| match e {
                TestEvent::Finished {
                    suite: binary,
                    name,
                    outcome,
                    ..
                } => Some((*binary, name.as_str(), *outcome)),
                _ => None,
            })
            .collect();
        assert_eq!(
            finished,
            [
                (0, "tests::fails_eq", Outcome::Failed),
                (1, "integ_ok", Outcome::Passed),
                (0, "tests::nested::inner", Outcome::Passed),
                (2, "tests::b_ok", Outcome::Passed),
            ]
        );
        let announced = events
            .iter()
            .filter(|e| matches!(e, TestEvent::Suite { .. }))
            .count();
        assert_eq!(announced, 3);
    }

    #[test]
    fn a_refused_flag_is_told() {
        let mut parser = Parser::new(true, false);
        let events = parser.feed(
            Stream::Stderr,
            "error: the option `Z` is only accepted on the nightly compiler",
        );
        assert_eq!(events[0], TestEvent::Unreadable);
        assert!(matches!(events[1], TestEvent::Text { .. }));
    }
}
