//! The runners' own machine outputs, read when WEEP's reporter could not
//! be passed or said nothing. They are as uneven as the runners made
//! them, and the readers go only as far as each gives:
//!
//! - **Jest and Vitest** ([`JsonFileReader`]): `--json` / `--reporter=json`
//!   with `--outputFile`, one report in a file when the run has ended
//!   (the same shape from both). Nothing shows while the run goes on.
//!   Groups, places and times are there; the two sides of a comparison
//!   are not (the message holds the runner's own diff), and a test the
//!   name pattern left out is told as skipped.
//! - **Mocha** ([`MochaStreamReader`]): `--reporter json-stream`, a line a
//!   test as it ends. No groups (a test's full title is one string, so
//!   everything above its own title is one row), no places, no skipped
//!   tests, no comparison.
//! - **Node's own** ([`TapReader`]): `--test-reporter=tap`, streamed. No
//!   file per test (all in one suite), places only for failed tests, the
//!   two sides only where they are one line.
//!
//! Everything else the run prints is the console's.

use super::protocol::{finished, suite_name, Files};
use super::SEPARATOR;
use crate::testing::event::{Outcome, Stream, Suite, Summary, TestEvent};
use crate::testing::failure::{Assertion, Comparison, Failure, Location};
use crate::testing::runner::Reader;
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;

/// The name of the one suite of a run whose output names no files.
pub const ONE_SUITE: &str = "tests";

fn duration(ms: Option<f64>) -> Option<Duration> {
    ms.filter(|ms| ms.is_finite() && *ms >= 0.0)
        .map(|ms| Duration::from_secs_f64(ms / 1000.0))
}

/// Terminal colours taken out: Jest colours its messages whatever the
/// output is.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `text`'s first line: a message without its stack.
fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().to_string()
}

/// The first place in `stack` that lies in `file` (`file:line:column`).
fn place_in(stack: &str, file: &str) -> Option<Location> {
    stack.lines().find_map(|line| {
        let at = line.find(file)?;
        let rest = line[at + file.len()..].strip_prefix(':')?;
        let end = rest
            .find(|c: char| !c.is_ascii_digit() && c != ':')
            .unwrap_or(rest.len());
        Location::parse(&format!("{file}:{}", &rest[..end]))
    })
}

/// Reads Jest's or Vitest's JSON report from its file once the run ended.
#[derive(Debug)]
pub struct JsonFileReader {
    root: PathBuf,
    report: PathBuf,
}

impl JsonFileReader {
    pub fn new(root: PathBuf, report: PathBuf) -> JsonFileReader {
        JsonFileReader { root, report }
    }
}

/// The events of a whole report (`testResults[].assertionResults[]`).
pub fn json_report(report: &Value, root: PathBuf) -> Vec<TestEvent> {
    let mut out = Vec::new();
    let mut files = Files::new(root);
    let none = Vec::new();
    let results = report
        .get("testResults")
        .and_then(Value::as_array)
        .unwrap_or(&none);
    for result in results {
        let Some(file) = result.get("name").and_then(Value::as_str) else {
            continue;
        };
        let tests = result
            .get("assertionResults")
            .and_then(Value::as_array)
            .unwrap_or(&none);
        let suite = files.suite(file, Some(tests.len()), &mut out);
        for test in tests {
            let mut titles: Vec<&str> = test
                .get("ancestorTitles")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            titles.push(
                test.get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            );
            let name = titles.join(SEPARATOR);
            let outcome = match test.get("status").and_then(Value::as_str) {
                Some("passed") => Outcome::Passed,
                Some("failed") => Outcome::Failed,
                _ => Outcome::Ignored,
            };
            let place = test.get("location").and_then(|l| {
                Some(Location {
                    path: file.to_string(),
                    line: l.get("line")?.as_u64()? as u32,
                    column: l.get("column").and_then(Value::as_u64).unwrap_or(1) as u32,
                })
            });
            let errors: Vec<(String, Failure)> = test
                .get("failureMessages")
                .and_then(Value::as_array)
                .map(|messages| {
                    messages
                        .iter()
                        .filter_map(Value::as_str)
                        .map(plain)
                        .map(|text| {
                            let failure = Failure {
                                location: place_in(&text, file),
                                message: first_line(&text),
                                comparison: None,
                            };
                            (text, failure)
                        })
                        .collect()
                })
                .unwrap_or_default();
            out.push(TestEvent::Started {
                suite,
                name: name.clone(),
            });
            finished(
                suite,
                name,
                outcome,
                duration(test.get("duration").and_then(Value::as_f64)),
                None,
                place,
                &errors,
                &mut out,
            );
        }
        // A file that could not be run has a message and no tests.
        let message = result.get("message").and_then(Value::as_str).unwrap_or("");
        if tests.is_empty() && !message.is_empty() {
            let text = plain(message);
            let failure = Failure {
                location: None,
                message: first_line(&text),
                comparison: None,
            };
            let name = super::protocol::FILE_ROW.to_string();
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
                &[(text, failure)],
                &mut out,
            );
        }
        let times = (
            result.get("startTime").and_then(Value::as_f64),
            result.get("endTime").and_then(Value::as_f64),
        );
        out.push(TestEvent::SuiteFinished {
            suite,
            summary: Summary {
                duration: match times {
                    (Some(start), Some(end)) => duration(Some(end - start)),
                    _ => None,
                },
                ..Summary::default()
            },
            listed: false,
        });
    }
    out
}

impl Reader for JsonFileReader {
    fn feed(&mut self, stream: Stream, line: &str) -> Vec<TestEvent> {
        vec![TestEvent::Text {
            stream,
            line: line.to_string(),
        }]
    }

    fn finish(&mut self) -> Vec<TestEvent> {
        let text = std::fs::read_to_string(&self.report);
        let _ = std::fs::remove_file(&self.report);
        match text
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        {
            Some(report) => json_report(&report, self.root.clone()),
            // The run ended before it wrote its report: what it printed
            // says why.
            None => Vec::new(),
        }
    }
}

/// Reads Mocha's `json-stream`.
#[derive(Debug)]
pub struct MochaStreamReader {
    files: Files,
}

impl MochaStreamReader {
    pub fn new(root: PathBuf) -> MochaStreamReader {
        MochaStreamReader {
            files: Files::new(root),
        }
    }
}

impl Reader for MochaStreamReader {
    fn feed(&mut self, stream: Stream, line: &str) -> Vec<TestEvent> {
        let text = || {
            vec![TestEvent::Text {
                stream,
                line: line.to_string(),
            }]
        };
        if stream != Stream::Stdout || !line.starts_with("[\"") {
            return text();
        }
        let Ok(Value::Array(items)) = serde_json::from_str::<Value>(line) else {
            return text();
        };
        let (Some(kind), Some(data)) = (items.first().and_then(Value::as_str), items.get(1)) else {
            return text();
        };
        let outcome = match kind {
            "pass" => Outcome::Passed,
            "fail" => Outcome::Failed,
            "start" | "end" => return Vec::new(),
            _ => return text(),
        };
        let field = |key: &str| data.get(key).and_then(Value::as_str).unwrap_or_default();
        let (title, full) = (field("title"), field("fullTitle"));
        // What stands before the test's own title is its groups, in one.
        let above = full.strip_suffix(title).map(str::trim_end).unwrap_or("");
        let name = if above.is_empty() {
            full.to_string()
        } else {
            format!("{above}{SEPARATOR}{title}")
        };
        let file = field("file");
        let mut out = Vec::new();
        let suite = self.files.suite(
            if file.is_empty() { ONE_SUITE } else { file },
            None,
            &mut out,
        );
        let errors: Vec<(String, Failure)> = (outcome == Outcome::Failed)
            .then(|| {
                let message = field("err").to_string();
                let stack = field("stack");
                let failure = Failure {
                    location: place_in(stack, file).or_else(|| {
                        // A CommonJS file's frames are against the folder.
                        let short = suite_name(file, &self.files_root());
                        place_in(stack, &short).map(|l| Location {
                            path: file.to_string(),
                            ..l
                        })
                    }),
                    message: message.clone(),
                    comparison: None,
                };
                let text = if stack.is_empty() {
                    message
                } else {
                    stack.to_string()
                };
                (text, failure)
            })
            .into_iter()
            .collect();
        finished(
            suite,
            name,
            outcome,
            duration(data.get("duration").and_then(Value::as_f64)),
            None,
            None,
            &errors,
            &mut out,
        );
        out
    }

    fn finish(&mut self) -> Vec<TestEvent> {
        Vec::new()
    }
}

impl MochaStreamReader {
    fn files_root(&self) -> PathBuf {
        self.files.root().to_path_buf()
    }
}

/// A result line of TAP whose block may still come.
#[derive(Debug)]
struct Pending {
    name: String,
    outcome: Outcome,
    note: Option<String>,
    /// The column its block's lines start at.
    indent: usize,
    in_block: bool,
    is_suite: bool,
    took: Option<Duration>,
    location: Option<Location>,
    error: String,
    expected: Option<String>,
    actual: Option<String>,
    stack: String,
    /// The key of the block scalar being read (`error: |-`).
    scalar: Option<(&'static str, usize)>,
}

/// Reads Node's TAP (`node --test --test-reporter=tap`).
#[derive(Debug)]
pub struct TapReader {
    root: PathBuf,
    announced: bool,
    /// The open subtests' names, by nesting.
    open: Vec<String>,
    pending: Option<Pending>,
}

/// `'text'` or `"text"` without its quotes.
fn unquoted(value: &str) -> &str {
    let value = value.trim();
    for quote in ['\'', '"'] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|v| v.strip_suffix(quote))
        {
            return inner;
        }
    }
    value
}

impl TapReader {
    pub fn new(root: PathBuf) -> TapReader {
        TapReader {
            root,
            announced: false,
            open: Vec::new(),
            pending: None,
        }
    }

    fn announce(&mut self, out: &mut Vec<TestEvent>) {
        if !std::mem::replace(&mut self.announced, true) {
            out.push(TestEvent::Suite {
                suite: 0,
                info: Suite {
                    dir: Some(self.root.clone()),
                    ..Suite::named(ONE_SUITE)
                },
            });
            out.push(TestEvent::SuiteStarted {
                suite: 0,
                test_count: 0,
            });
        }
    }

    /// The result that was waiting for its block, as events.
    fn flush(&mut self, out: &mut Vec<TestEvent>) {
        let Some(p) = self.pending.take() else {
            return;
        };
        if p.is_suite {
            return;
        }
        self.announce(out);
        let errors: Vec<(String, Failure)> = (p.outcome == Outcome::Failed)
            .then(|| {
                let comparison = match (&p.expected, &p.actual) {
                    (Some(expected), Some(actual)) => Some(Comparison {
                        kind: Assertion::Eq,
                        left: expected.clone(),
                        right: actual.clone(),
                        message: None,
                    }),
                    _ => None,
                };
                let failure = Failure {
                    location: p.location.clone(),
                    message: p.error.trim_end().to_string(),
                    comparison,
                };
                let text = format!("{}\n{}", p.error.trim_end(), p.stack.trim_end());
                (text.trim().to_string(), failure)
            })
            .into_iter()
            .collect();
        finished(
            0, p.name, p.outcome, p.took, p.note,
            // A failed test's `location` is where the test stands.
            p.location, &errors, out,
        );
    }

    /// One line of a result's block.
    fn block_line(p: &mut Pending, line: &str) {
        let indent = line.len() - line.trim_start().len();
        if let Some((key, at)) = p.scalar {
            if indent > at || line.trim().is_empty() {
                let text = line.get(at + 2..).unwrap_or("").trim_end();
                let into = match key {
                    "error" => &mut p.error,
                    _ => &mut p.stack,
                };
                into.push_str(text);
                into.push('\n');
                return;
            }
            p.scalar = None;
        }
        let Some((key, value)) = line.trim().split_once(':') else {
            return;
        };
        // Only the block's own keys, not those of a value below them.
        if indent != p.indent {
            return;
        }
        let value = value.trim();
        match key {
            "duration_ms" => p.took = duration(value.parse().ok()),
            "type" => p.is_suite = unquoted(value) == "suite",
            "location" => p.location = Location::parse(unquoted(value)),
            "error" | "stack" => {
                let key = if key == "error" { "error" } else { "stack" };
                if value.starts_with('|') || value.starts_with('>') {
                    p.scalar = Some((key, indent));
                } else if key == "error" {
                    p.error = unquoted(value).to_string();
                } else {
                    p.stack = unquoted(value).to_string();
                }
            }
            // A value written on the line; one that is a structure has
            // nothing after the colon and is left to the message.
            "expected" if !value.is_empty() => p.expected = Some(unquoted(value).to_string()),
            "actual" if !value.is_empty() => p.actual = Some(unquoted(value).to_string()),
            _ => {}
        }
    }
}

impl Reader for TapReader {
    fn feed(&mut self, stream: Stream, line: &str) -> Vec<TestEvent> {
        let mut out = Vec::new();
        if stream != Stream::Stdout {
            out.push(TestEvent::Text {
                stream,
                line: line.to_string(),
            });
            return out;
        }
        let indent = line.len() - line.trim_start().len();
        let body = line.trim();
        if let Some(p) = &mut self.pending {
            if p.in_block {
                if body == "..." && indent == p.indent {
                    self.flush(&mut out);
                } else {
                    TapReader::block_line(p, line);
                }
                return out;
            }
            if body == "---" && indent == p.indent {
                p.in_block = true;
                return out;
            }
            // No block came.
            self.flush(&mut out);
        }
        let level = indent / 4;
        if let Some(name) = body.strip_prefix("# Subtest: ") {
            self.open.truncate(level);
            self.open.push(name.to_string());
            return out;
        }
        let result = body
            .strip_prefix("not ok ")
            .map(|rest| (Outcome::Failed, rest))
            .or_else(|| body.strip_prefix("ok ").map(|rest| (Outcome::Passed, rest)));
        if let Some((outcome, rest)) = result {
            // `<number> - <name> # SKIP <why>`
            let rest = rest.split_once(" - ").map(|(_, name)| name).unwrap_or(rest);
            let (title, directive) = match rest.rsplit_once(" # ") {
                Some((title, d)) if d.starts_with("SKIP") || d.starts_with("TODO") => {
                    (title, Some(d))
                }
                _ => (rest, None),
            };
            let note = directive
                .map(|d| d[4..].trim().to_string())
                .filter(|why| !why.is_empty());
            let mut titles: Vec<&str> = self.open.iter().take(level).map(String::as_str).collect();
            titles.push(title);
            self.pending = Some(Pending {
                name: titles.join(SEPARATOR),
                outcome: if directive.is_some() {
                    Outcome::Ignored
                } else {
                    outcome
                },
                note,
                indent: indent + 2,
                in_block: false,
                is_suite: false,
                took: None,
                location: None,
                error: String::new(),
                expected: None,
                actual: None,
                stack: String::new(),
                scalar: None,
            });
            return out;
        }
        // The plan, the version, the counts at the end.
        let tap = body.starts_with("TAP version")
            || body.starts_with("1..")
            || (body.starts_with("# ")
                && [
                    "tests",
                    "suites",
                    "pass",
                    "fail",
                    "cancelled",
                    "skipped",
                    "todo",
                ]
                .iter()
                .any(|w| body[2..].starts_with(&format!("{w} "))));
        if tap {
            return out;
        }
        if let Some(ms) = body.strip_prefix("# duration_ms ") {
            self.announce(&mut out);
            out.push(TestEvent::SuiteFinished {
                suite: 0,
                summary: Summary {
                    duration: duration(ms.trim().parse().ok()),
                    ..Summary::default()
                },
                listed: false,
            });
            return out;
        }
        // A `# ` line is what a test printed.
        out.push(TestEvent::Text {
            stream,
            line: body.strip_prefix("# ").unwrap_or(line).to_string(),
        });
        out
    }

    fn finish(&mut self) -> Vec<TestEvent> {
        let mut out = Vec::new();
        self.flush(&mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(events: &[TestEvent]) -> Vec<(String, Outcome)> {
        events
            .iter()
            .filter_map(|e| match e {
                TestEvent::Finished { name, outcome, .. } => Some((name.clone(), *outcome)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_json_report_is_read_whole() {
        let report: Value = serde_json::from_str(
            r#"{"testResults":[
              {"name":"/w/a.test.js","status":"failed","startTime":10,"endTime":40,"message":"",
               "assertionResults":[
                {"ancestorTitles":["math"],"title":"adds","status":"passed","duration":2,
                 "failureMessages":[],"location":{"line":2,"column":3}},
                {"ancestorTitles":["math","nested"],"title":"throws","status":"failed","duration":1,
                 "failureMessages":["Error: \u001b[31mboom\u001b[39m\n    at Object.<anonymous> (/w/a.test.js:12:13)"],
                 "location":null},
                {"ancestorTitles":[],"title":"later","status":"pending","failureMessages":[]}]},
              {"name":"/w/broken.test.js","status":"failed","message":"SyntaxError: nope",
               "assertionResults":[]}]}"#,
        )
        .unwrap();
        let events = json_report(&report, PathBuf::from("/w"));
        let sep = SEPARATOR;
        assert_eq!(
            names(&events),
            [
                (format!("math{sep}adds"), Outcome::Passed),
                (format!("math{sep}nested{sep}throws"), Outcome::Failed),
                ("later".to_string(), Outcome::Ignored),
                ("(file)".to_string(), Outcome::Failed),
            ]
        );
        let failure = events
            .iter()
            .find_map(|e| match e {
                TestEvent::Failure { failure, .. } => Some(failure.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(failure.message, "Error: boom");
        assert_eq!(
            failure.location.map(|l| (l.path, l.line, l.column)),
            Some(("/w/a.test.js".to_string(), 12, 13))
        );
        assert!(events.iter().any(|e| matches!(
            e,
            TestEvent::SuiteFinished { suite: 0, summary, .. }
                if summary.duration == Some(Duration::from_millis(30))
        )));
    }

    #[test]
    fn mochas_stream_has_one_row_above_a_test() {
        let mut reader = MochaStreamReader::new(PathBuf::from("/w"));
        assert!(reader
            .feed(Stream::Stdout, r#"["start",{"total":2}]"#)
            .is_empty());
        let events = reader.feed(
            Stream::Stdout,
            r#"["pass",{"title":"adds","fullTitle":"math nested adds","file":"/w/test/a.js","duration":3}]"#,
        );
        assert!(matches!(&events[0], TestEvent::Suite { info, .. } if info.name == "test/a.js"));
        assert_eq!(
            names(&events),
            [(format!("math nested{SEPARATOR}adds"), Outcome::Passed)]
        );
        let events = reader.feed(
            Stream::Stdout,
            r#"["fail",{"title":"top","fullTitle":"top","file":"/w/test/a.js","duration":1,"err":"boom","stack":"Error: boom\n    at Context.<anonymous> (test/a.js:14:13)"}]"#,
        );
        assert_eq!(names(&events), [("top".to_string(), Outcome::Failed)]);
        assert!(events.iter().any(|e| matches!(
            e,
            TestEvent::Failure { failure, .. }
                if failure.message == "boom"
                    && failure.location.as_ref().map(|l| (l.path.as_str(), l.line)) == Some(("/w/test/a.js", 14))
        )));
        // What a test printed.
        let events = reader.feed(Stream::Stdout, "about to fail");
        assert!(matches!(&events[0], TestEvent::Text { .. }));
    }

    const TAP: &str = "TAP version 13
# about to fail
# Subtest: math
    # Subtest: adds
    ok 1 - adds
      ---
      duration_ms: 0.5
      type: 'test'
      ...
    # Subtest: compares
    not ok 2 - compares
      ---
      duration_ms: 3
      type: 'test'
      location: '/w/math.test.mjs:8:3'
      failureType: 'testCodeFailure'
      error: |-
        Expected values to be strictly equal:

        1 !== 2

      code: 'ERR_ASSERTION'
      expected: 2
      actual: 1
      operator: 'strictEqual'
      stack: |-
        TestContext.<anonymous> (file:///w/math.test.mjs:10:12)
        Test.run (node:internal/test_runner/test:1402:25)
      ...
    # Subtest: is skipped
    ok 3 - is skipped # SKIP not today
      ---
      duration_ms: 0.1
      type: 'test'
      ...
    1..3
not ok 1 - math
  ---
  duration_ms: 9
  type: 'suite'
  location: '/w/math.test.mjs:4:1'
  failureType: 'subtestsFailed'
  error: '1 subtest failed'
  code: 'ERR_TEST_FAILURE'
  ...
# Subtest: top level
ok 2 - top level
1..2
# tests 4
# pass 2
# fail 1
# duration_ms 60.5
";

    #[test]
    fn nodes_tap_is_read_as_it_streams() {
        let mut reader = TapReader::new(PathBuf::from("/w"));
        let mut events = Vec::new();
        for line in TAP.lines() {
            events.extend(reader.feed(Stream::Stdout, line));
        }
        events.extend(reader.finish());
        let sep = SEPARATOR;
        assert_eq!(
            names(&events),
            [
                (format!("math{sep}adds"), Outcome::Passed),
                (format!("math{sep}compares"), Outcome::Failed),
                (format!("math{sep}is skipped"), Outcome::Ignored),
                ("top level".to_string(), Outcome::Passed),
            ]
        );
        let failure = events
            .iter()
            .find_map(|e| match e {
                TestEvent::Failure { failure, .. } => Some(failure.clone()),
                _ => None,
            })
            .unwrap();
        assert!(failure
            .message
            .starts_with("Expected values to be strictly equal:"));
        assert!(failure.message.ends_with("1 !== 2"));
        let comparison = failure.comparison.unwrap();
        assert_eq!(
            (comparison.left.as_str(), comparison.right.as_str()),
            ("2", "1")
        );
        assert_eq!(failure.location.map(|l| (l.line, l.column)), Some((8, 3)));
        assert!(events.iter().any(
            |e| matches!(e, TestEvent::Finished { message: Some(m), .. } if m == "not today")
        ));
        assert!(events
            .iter()
            .any(|e| matches!(e, TestEvent::Text { line, .. } if line == "about to fail")));
        assert!(events.iter().any(|e| matches!(
            e,
            TestEvent::SuiteFinished { summary, .. } if summary.duration == Some(Duration::from_micros(60500))
        )));
        // One suite, announced once.
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, TestEvent::Suite { .. }))
                .count(),
            1
        );
    }
}
