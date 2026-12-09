//! The protocol WEEP's reporters speak, and its reader.
//!
//! A reporter writes records to the run's standard output, each one line:
//! [`MARK`], then a JSON object. Standard output, and not a socket, a
//! further descriptor or a file, because it is the one channel that is
//! there on every platform without WEEP opening anything (a child gets
//! descriptors 0 to 2 on Windows and no others; a socket needs a listener
//! and a thread per run; a file must be polled and has no end), and the
//! records keep their order against what the tests print. The runners
//! rewrite `console` and `process.stdout.write` in the processes that run
//! tests, not descriptor 1 of the process the reporter lives in, which
//! the reporters write with one synchronous call a record (Node's runner
//! hands a reporter's lines to the descriptor itself). A record may
//! follow text on its line (a test that printed without a newline): the
//! text before the mark is the console's.
//!
//! The records (`e` is the kind; `file` an absolute path; `path` the
//! titles from the outermost group to the test; `line` and `column`
//! count from 1):
//!
//! ```text
//! run       runner, version, root          the reporter is alive
//! file      file, count?                   a file of tests starts
//! found     file, path, line?, column?, skip?   a test the file has
//! suite     file, path, line?, column?     a group starts
//! suite-end file, path, ms?, errors?
//! start     file, path, line?, column?     a test starts
//! out       file?, path?, stream, text     output: a test's, a file's, the run's
//! end       file, path, state (pass | fail | skip), ms?, note?,
//!           line?, column?, errors         a test is done
//! file-end  file, ms?, errors              the file is done
//! done      errors                         the run is done
//! ```
//!
//! An error is `message`, `stack?`, `expected?` and `actual?` (the two
//! sides of an assertion, as text), `file?`, `line?`, `column?` (where it
//! was thrown in the test's file) and `hook?` (the hook that failed).
//! A reader passes over a kind or a field it does not know.

use crate::testing::event::{Outcome, Stream, Suite, Summary, TestEvent};
use crate::testing::failure::{Assertion, Comparison, Failure, Location};
use crate::testing::runner::Reader;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What a record's line starts with.
pub const MARK: &str = "##weep-test:";

/// The start of the name of the row a file gets when it failed as a
/// whole (it could not be loaded, a hook of it failed): it has no test
/// to hang the error on.
pub const FILE_ROW: &str = "(file)";

#[derive(Debug, Default, Deserialize)]
struct Record {
    e: String,
    file: Option<String>,
    path: Option<Vec<String>>,
    state: Option<String>,
    ms: Option<f64>,
    note: Option<String>,
    line: Option<u32>,
    column: Option<u32>,
    count: Option<usize>,
    skip: Option<bool>,
    stream: Option<String>,
    text: Option<String>,
    #[serde(default)]
    errors: Vec<ErrorRecord>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct ErrorRecord {
    message: Option<String>,
    stack: Option<String>,
    expected: Option<String>,
    actual: Option<String>,
    file: Option<String>,
    line: Option<u32>,
    column: Option<u32>,
    hook: Option<String>,
}

impl ErrorRecord {
    /// What the output pane shows for it: the stack, which starts with
    /// the message where the engine made it; else the message.
    fn text(&self) -> String {
        let message = self.message.clone().unwrap_or_default();
        match &self.stack {
            Some(stack) if stack.contains(message.trim()) => stack.clone(),
            Some(stack) if !message.is_empty() => format!("{message}\n{stack}"),
            Some(stack) => stack.clone(),
            None => message,
        }
    }

    fn failure(&self) -> Failure {
        let location = match (&self.file, self.line) {
            (Some(file), Some(line)) => Some(Location {
                path: file.clone(),
                line,
                column: self.column.unwrap_or(1),
            }),
            _ => None,
        };
        let comparison = match (&self.expected, &self.actual) {
            (Some(expected), Some(actual)) => Some(Comparison {
                kind: Assertion::Eq,
                left: expected.clone(),
                right: actual.clone(),
                message: None,
            }),
            _ => None,
        };
        Failure {
            location,
            message: self.message.clone().unwrap_or_default(),
            comparison,
        }
    }
}

fn duration(ms: Option<f64>) -> Option<Duration> {
    ms.filter(|ms| ms.is_finite() && *ms >= 0.0)
        .map(|ms| Duration::from_secs_f64(ms / 1000.0))
}

/// A file's name as its suite has it: against `root` when it is below
/// it, with `/` between the folders; else as it is.
pub(super) fn suite_name(file: &str, root: &Path) -> String {
    match Path::new(file).strip_prefix(root) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.to_string_lossy().replace('\\', "/"),
        _ => file.to_string(),
    }
}

/// The suites of a run: its files, in the order they were first heard of.
#[derive(Debug, Default)]
pub(super) struct Files {
    root: PathBuf,
    files: Vec<String>,
}

impl Files {
    pub(super) fn new(root: PathBuf) -> Files {
        Files {
            root,
            files: Vec::new(),
        }
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    /// The suite of `file`, with the events that introduce it when it is
    /// new (`count`: the tests it runs, when the runner says).
    pub(super) fn suite(
        &mut self,
        file: &str,
        count: Option<usize>,
        out: &mut Vec<TestEvent>,
    ) -> usize {
        if let Some(index) = self.files.iter().position(|f| f == file) {
            return index;
        }
        self.files.push(file.to_string());
        let suite = self.files.len() - 1;
        let name = suite_name(file, &self.root);
        out.push(TestEvent::Suite {
            suite,
            info: Suite {
                dir: Some(self.root.clone()),
                ..Suite::named(&name)
            },
        });
        out.push(TestEvent::SuiteStarted {
            suite,
            test_count: count.unwrap_or(0),
        });
        suite
    }
}

/// The events of a test that is done: its place, the errors as its
/// output, the result, why it failed.
#[allow(clippy::too_many_arguments)]
pub(super) fn finished(
    suite: usize,
    name: String,
    outcome: Outcome,
    took: Option<Duration>,
    note: Option<String>,
    place: Option<Location>,
    errors: &[(String, Failure)],
    out: &mut Vec<TestEvent>,
) {
    if place.is_some() {
        out.push(TestEvent::Discovered {
            suite,
            name: name.clone(),
            ignored: outcome == Outcome::Ignored,
            message: None,
            location: place,
        });
    }
    for (text, _) in errors {
        let mut text = text.clone();
        if !text.ends_with('\n') {
            text.push('\n');
        }
        out.push(TestEvent::Output {
            suite,
            name: name.clone(),
            text,
        });
    }
    out.push(TestEvent::Finished {
        suite,
        name: name.clone(),
        outcome,
        duration: took,
        output: None,
        message: note,
    });
    if outcome == Outcome::Failed {
        if let Some((_, failure)) = errors.first() {
            out.push(TestEvent::Failure {
                suite,
                name,
                failure: failure.clone(),
            });
        }
    }
}

/// Reads a run that reports through one of WEEP's reporters.
#[derive(Debug)]
pub struct ProtocolReader {
    files: Files,
    /// The reporter said it is alive.
    alive: bool,
}

impl ProtocolReader {
    pub fn new(root: PathBuf) -> ProtocolReader {
        ProtocolReader {
            files: Files::new(root),
            alive: false,
        }
    }

    fn record(&mut self, record: Record, out: &mut Vec<TestEvent>) {
        let name = record
            .path
            .as_ref()
            .filter(|p| !p.is_empty())
            .map(|p| p.join(super::SEPARATOR));
        let place = |file: &str| {
            record.line.map(|line| Location {
                path: file.to_string(),
                line,
                column: record.column.unwrap_or(1),
            })
        };
        match (record.e.as_str(), record.file.as_deref()) {
            ("run", _) => self.alive = true,
            ("file", Some(file)) => {
                self.files.suite(file, record.count, out);
            }
            ("found", Some(file)) => {
                let suite = self.files.suite(file, None, out);
                if let Some(name) = name {
                    out.push(TestEvent::Discovered {
                        suite,
                        name,
                        ignored: record.skip.unwrap_or(false),
                        message: None,
                        location: place(file),
                    });
                }
            }
            ("start", Some(file)) => {
                let suite = self.files.suite(file, None, out);
                if let Some(name) = name {
                    if let Some(location) = place(file) {
                        out.push(TestEvent::Discovered {
                            suite,
                            name: name.clone(),
                            ignored: false,
                            message: None,
                            location: Some(location),
                        });
                    }
                    out.push(TestEvent::Started { suite, name });
                }
            }
            ("out", file) => {
                let text = record.text.clone().unwrap_or_default();
                match (file, name) {
                    (Some(file), Some(name)) => {
                        let suite = self.files.suite(file, None, out);
                        out.push(TestEvent::Output { suite, name, text });
                    }
                    // A file's or the run's: the console's.
                    _ => {
                        let stream = match record.stream.as_deref() {
                            Some("stderr") => Stream::Stderr,
                            _ => Stream::Stdout,
                        };
                        out.extend(text.lines().map(|line| TestEvent::Text {
                            stream,
                            line: line.to_string(),
                        }));
                    }
                }
            }
            ("end", Some(file)) => {
                let suite = self.files.suite(file, None, out);
                let Some(name) = name else { return };
                let outcome = match record.state.as_deref() {
                    Some("pass") => Outcome::Passed,
                    Some("skip") => Outcome::Ignored,
                    _ => Outcome::Failed,
                };
                let errors: Vec<(String, Failure)> = record
                    .errors
                    .iter()
                    .map(|e| (e.text(), e.failure()))
                    .collect();
                finished(
                    suite,
                    name,
                    outcome,
                    duration(record.ms),
                    record.note.clone(),
                    place(file),
                    &errors,
                    out,
                );
            }
            ("file-end", Some(file)) => {
                let suite = self.files.suite(file, None, out);
                // What failed outside any test: a row of its own.
                for error in &record.errors {
                    let name = match &error.hook {
                        Some(hook) => format!("{FILE_ROW} {hook}"),
                        None => FILE_ROW.to_string(),
                    };
                    out.push(TestEvent::Started {
                        suite,
                        name: name.clone(),
                    });
                    finished(
                        suite,
                        name,
                        Outcome::Failed,
                        None,
                        None,
                        None,
                        &[(error.text(), error.failure())],
                        out,
                    );
                }
                if record.ms.is_some() || record.errors.is_empty() {
                    out.push(TestEvent::SuiteFinished {
                        suite,
                        summary: Summary {
                            duration: duration(record.ms),
                            ..Summary::default()
                        },
                        listed: false,
                    });
                }
            }
            ("done", _) => {
                // Errors no test owns (an unhandled rejection).
                for error in &record.errors {
                    out.extend(error.text().lines().map(|line| TestEvent::Text {
                        stream: Stream::Stderr,
                        line: line.to_string(),
                    }));
                }
            }
            // A group's start and end (the tree makes its groups from the
            // tests' paths), a kind from a newer reporter.
            _ => {}
        }
    }
}

impl Reader for ProtocolReader {
    fn feed(&mut self, stream: Stream, line: &str) -> Vec<TestEvent> {
        let mut out = Vec::new();
        let text = |line: &str, out: &mut Vec<TestEvent>| {
            out.push(TestEvent::Text {
                stream,
                line: line.to_string(),
            })
        };
        let at = (stream == Stream::Stdout)
            .then(|| line.find(MARK))
            .flatten();
        let Some(at) = at else {
            text(line, &mut out);
            return out;
        };
        if at > 0 {
            text(&line[..at], &mut out);
        }
        match serde_json::from_str::<Record>(&line[at + MARK.len()..]) {
            Ok(record) => self.record(record, &mut out),
            // Not a record after all: the console's.
            Err(_) => text(&line[at..], &mut out),
        }
        out
    }

    fn finish(&mut self) -> Vec<TestEvent> {
        if self.alive {
            Vec::new()
        } else {
            // The reporter never spoke: the run has no results in this form.
            vec![TestEvent::Unreadable]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(reader: &mut ProtocolReader, record: &str) -> Vec<TestEvent> {
        reader.feed(Stream::Stdout, &format!("{MARK}{record}"))
    }

    #[test]
    fn records_become_events_and_everything_else_is_the_consoles() {
        let root = PathBuf::from("/w/app");
        let mut reader = ProtocolReader::new(root.clone());
        assert!(feed(
            &mut reader,
            r#"{"e":"run","runner":"vitest","version":"9"}"#
        )
        .is_empty());
        let events = feed(
            &mut reader,
            r#"{"e":"file","file":"/w/app/test/a.test.ts","count":2}"#,
        );
        assert_eq!(
            events,
            [
                TestEvent::Suite {
                    suite: 0,
                    info: Suite {
                        dir: Some(root.clone()),
                        ..Suite::named("test/a.test.ts")
                    }
                },
                TestEvent::SuiteStarted {
                    suite: 0,
                    test_count: 2
                }
            ]
        );
        let events = feed(
            &mut reader,
            r#"{"e":"start","file":"/w/app/test/a.test.ts","path":["math","adds"],"line":4,"column":3}"#,
        );
        let name = format!("math{}adds", crate::testing::web::SEPARATOR);
        assert_eq!(
            events[1],
            TestEvent::Started {
                suite: 0,
                name: name.clone()
            }
        );
        // A test's output is its own; a file's goes to the console.
        let events = feed(
            &mut reader,
            r#"{"e":"out","file":"/w/app/test/a.test.ts","path":["math","adds"],"stream":"stdout","text":"hi\n"}"#,
        );
        assert_eq!(
            events,
            [TestEvent::Output {
                suite: 0,
                name: name.clone(),
                text: "hi\n".into()
            }]
        );
        let events = feed(
            &mut reader,
            r#"{"e":"out","file":"/w/app/test/a.test.ts","stream":"stderr","text":"one\ntwo\n"}"#,
        );
        assert_eq!(events.len(), 2);
        assert!(
            matches!(&events[0], TestEvent::Text { stream: Stream::Stderr, line } if line == "one")
        );
        // A failed test: the stack as output, the result, then why.
        let events = feed(
            &mut reader,
            r#"{"e":"end","file":"/w/app/test/a.test.ts","path":["math","adds"],"state":"fail","ms":2.5,"errors":[{"message":"expected 1 to be 2","stack":"AssertionError: expected 1 to be 2\n    at /w/app/test/a.test.ts:5:7","expected":"2","actual":"1","file":"/w/app/test/a.test.ts","line":5,"column":7}]}"#,
        );
        assert!(matches!(&events[0], TestEvent::Output { text, .. } if text.ends_with(":5:7\n")));
        assert!(matches!(
            &events[1],
            TestEvent::Finished { outcome: Outcome::Failed, duration: Some(d), .. } if *d == Duration::from_micros(2500)
        ));
        let TestEvent::Failure { failure, .. } = &events[2] else {
            panic!("{events:?}");
        };
        assert_eq!(failure.message, "expected 1 to be 2");
        let comparison = failure.comparison.clone().unwrap();
        assert_eq!(
            (comparison.left.as_str(), comparison.right.as_str()),
            ("2", "1")
        );
        assert_eq!(
            failure.location.as_ref().map(|l| (l.line, l.column)),
            Some((5, 7))
        );
        // Text before a record on its line, a line that is none, stderr.
        let events = reader.feed(
            Stream::Stdout,
            &format!("dots...{MARK}{{\"e\":\"done\",\"errors\":[]}}"),
        );
        assert_eq!(
            events,
            [TestEvent::Text {
                stream: Stream::Stdout,
                line: "dots...".into()
            }]
        );
        let events = reader.feed(Stream::Stderr, &format!("{MARK}{{\"e\":\"run\"}}"));
        assert!(matches!(&events[0], TestEvent::Text { .. }));
        let events = reader.feed(Stream::Stdout, &format!("{MARK}not json"));
        assert!(matches!(&events[0], TestEvent::Text { .. }));
        // A kind this reader does not know is passed over.
        assert!(feed(&mut reader, r#"{"e":"later","file":"/x","more":1}"#).is_empty());
        assert!(reader.finish().is_empty());
    }

    #[test]
    fn a_file_that_failed_as_a_whole_gets_a_row_and_a_silent_reporter_is_unreadable() {
        let mut reader = ProtocolReader::new(PathBuf::from("/w"));
        let events = feed(
            &mut reader,
            r#"{"e":"file-end","file":"/w/broken.test.js","errors":[{"message":"Unexpected token","stack":"SyntaxError: Unexpected token"}]}"#,
        );
        assert!(matches!(&events[0], TestEvent::Suite { .. }));
        assert!(events.iter().any(
            |e| matches!(e, TestEvent::Finished { name, outcome: Outcome::Failed, .. } if name == FILE_ROW)
        ));
        assert!(events
            .iter()
            .any(|e| matches!(e, TestEvent::Failure { failure, .. } if failure.message == "Unexpected token")));
        // No `run` record came.
        assert_eq!(reader.finish(), [TestEvent::Unreadable]);
        let mut silent = ProtocolReader::new(PathBuf::from("/w"));
        silent.feed(Stream::Stdout, "RUN v1");
        assert_eq!(silent.finish(), [TestEvent::Unreadable]);
    }
}
