//! The seam's second user (M12), which lives in the tests only: a runner
//! for a line protocol a shell script speaks, nothing of libtest's in it.
//! It is here so that [`super::runner`]'s shapes are used by two runners
//! and not drawn after one: its suites are files with no row above them,
//! its names split at `/`, its failures say `expected` and `actual`, it
//! lists, reruns the failed tests by name, falls back to a second form
//! and debugs one test as a `command` row. The tests at the end run the
//! script as the Tests tool runs cargo, through the traits alone.
//!
//! The protocol, a line each (`--report`; fields parted by tabs):
//!
//! ```text
//! suite <file> <count>            a file of tests starts
//! list <name> <path>:<line>       (--list) a test and its place
//! listed                          (--list) the file named all its tests
//! start <name>
//! out <name> <text>               a line of the test's output
//! ok <name> <ms> | fail <name> <ms> | skip <name> <why>
//! end <ms>                        the file is done
//! garbled                         the form cannot be read: ask `--plain`
//! ```
//!
//! `--plain` is the same without `start` lines and times.

use super::event::{Outcome, Stream, Suite, Summary, TestEvent};
use super::failure::{Assertion, Comparison, Failure, Location};
use super::runner::{Dialect, Plan, Prepared, Reader, Runner, TestId, TestPath};
use super::tree::TestTree;
use crate::config::{Command, RunConfig};
use std::path::PathBuf;
use std::time::Duration;

/// The script's name: what makes a command this runner's.
const SCRIPT: &str = "checks.sh";

fn script_at(command: &Command) -> Option<usize> {
    command
        .args
        .iter()
        .position(|a| a == SCRIPT || a.ends_with(&format!("/{SCRIPT}")))
}

fn is_test(command: &Command) -> bool {
    command.program == "sh" && script_at(command).is_some()
}

/// `expected: 1`, `actual: 2` and `at checks/math.txt:3` among a failed
/// test's output.
fn failure(output: &str, message: Option<&str>) -> Option<Failure> {
    let field = |key: &str| {
        output
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .map(|v| v.trim().to_string())
    };
    let location = field("at ").and_then(|place| Location::parse(&format!("{place}:1")));
    let comparison = match (field("expected:"), field("actual:")) {
        (Some(left), Some(right)) => Some(Comparison {
            kind: Assertion::Eq,
            left,
            right,
            message: None,
        }),
        _ => None,
    };
    let message = message
        .map(str::to_string)
        .or_else(|| output.lines().next().map(str::to_string))?;
    Some(Failure {
        location,
        message,
        comparison,
    })
}

pub const DIALECT: Dialect = Dialect {
    path: |name| TestPath::split(name, "/"),
    failure,
    sides: ("expected", "actual"),
    bench_unit: "ms",
    ..Dialect::PLAIN
};

#[derive(Clone, Debug, PartialEq)]
pub struct LinesPlan {
    command: Command,
    source: Command,
    plain: bool,
    listing: bool,
}

impl LinesPlan {
    fn new(source: &Command, plain: bool, listing: bool) -> Option<LinesPlan> {
        let at = script_at(source).filter(|_| source.program == "sh")?;
        let mut command = source.clone();
        let form = if plain { "--plain" } else { "--report" };
        command.args.insert(at + 1, form.to_string());
        if listing {
            command.args.insert(at + 2, "--list".to_string());
        }
        Some(LinesPlan {
            command,
            source: source.clone(),
            plain,
            listing,
        })
    }
}

impl Plan for LinesPlan {
    fn command(&self) -> &Command {
        &self.command
    }

    fn source(&self) -> &Command {
        &self.source
    }

    fn reader(&self) -> Box<dyn Reader> {
        Box::new(LinesReader {
            root: self.command.cwd.clone(),
            suites: Vec::new(),
            current: None,
        })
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
        let mut source = self.source.clone();
        // The script's own arguments end where its filters start.
        if let Some(at) = source.args.iter().position(|a| a == "--only") {
            source.args.truncate(at);
        }
        source.args.push("--only".into());
        source.args.extend(
            failed
                .iter()
                .map(|t| format!("{}:{}", t.suite.name, t.name)),
        );
        Some(Box::new(LinesPlan::new(&source, self.plain, false)?))
    }

    fn fallback(&self, tree: &TestTree) -> Option<(Box<dyn Plan>, String)> {
        if !tree.unreadable() || self.plain {
            return None;
        }
        let plan = LinesPlan::new(&self.source, true, false)?;
        Some((
            Box::new(plan),
            "The report was garbled; running again in the plain form.".to_string(),
        ))
    }

    fn list(&self) -> Option<Box<dyn Plan>> {
        (!self.listing && !self.plain)
            .then(|| LinesPlan::new(&self.source, false, true))
            .flatten()
            .map(|p| Box::new(p) as Box<dyn Plan>)
    }

    fn boxed(&self) -> Box<dyn Plan> {
        Box::new(self.clone())
    }
}

#[derive(Debug)]
struct LinesReader {
    /// The folder the script runs in: its files' names are relative to it.
    root: PathBuf,
    suites: Vec<String>,
    current: Option<usize>,
}

impl Reader for LinesReader {
    fn feed(&mut self, stream: Stream, line: &str) -> Vec<TestEvent> {
        let text = || {
            vec![TestEvent::Text {
                stream,
                line: line.to_string(),
            }]
        };
        if stream == Stream::Stderr {
            return text();
        }
        let mut fields = line.split('\t');
        let (word, a, b) = (fields.next(), fields.next(), fields.next());
        let ms = |text: Option<&str>| text.and_then(|t| t.parse().ok()).map(Duration::from_millis);
        if let (Some("suite"), Some(file)) = (word, a) {
            let suite = match self.suites.iter().position(|s| s == file) {
                Some(index) => index,
                None => {
                    self.suites.push(file.to_string());
                    self.suites.len() - 1
                }
            };
            self.current = Some(suite);
            let dir = self.root.join(file).parent().map(|p| p.to_path_buf());
            let mut out = vec![TestEvent::Suite {
                suite,
                info: Suite {
                    dir,
                    ..Suite::named(file)
                },
            }];
            // A listing names tests and runs none.
            if let Some(test_count) = b.and_then(|c| c.parse().ok()) {
                out.push(TestEvent::SuiteStarted { suite, test_count });
            }
            return out;
        }
        if word == Some("garbled") {
            return vec![TestEvent::Unreadable];
        }
        let Some(suite) = self.current else {
            return text();
        };
        let name = a.unwrap_or_default().to_string();
        let event = match word {
            Some("list") => TestEvent::Discovered {
                suite,
                name,
                ignored: false,
                message: None,
                location: b.and_then(|place| Location::parse(&format!("{place}:1"))),
            },
            Some("listed") => TestEvent::SuiteFinished {
                suite,
                summary: Summary::default(),
                listed: true,
            },
            Some("start") => TestEvent::Started { suite, name },
            Some("out") => TestEvent::Output {
                suite,
                name,
                text: format!("{}\n", b.unwrap_or_default()),
            },
            Some("ok" | "fail") => TestEvent::Finished {
                suite,
                name,
                outcome: if word == Some("ok") {
                    Outcome::Passed
                } else {
                    Outcome::Failed
                },
                duration: ms(b),
                output: None,
                message: None,
            },
            Some("skip") => TestEvent::Finished {
                suite,
                name,
                outcome: Outcome::Ignored,
                duration: None,
                output: None,
                message: b.map(str::to_string),
            },
            Some("end") => TestEvent::SuiteFinished {
                suite,
                summary: Summary {
                    duration: ms(a),
                    ..Summary::default()
                },
                listed: false,
            },
            _ => return text(),
        };
        vec![event]
    }

    fn finish(&mut self) -> Vec<TestEvent> {
        Vec::new()
    }
}

/// The line protocol's runner. `weep.tests.runner` = `quiet` runs the
/// script with `-q`.
pub const LINES: Runner = Runner {
    id: "lines",
    is_test,
    variants: &[("loud", "checks.sh"), ("quiet", "checks.sh -q")],
    prepare: |command, variant| {
        let mut command = command.clone();
        if variant == Some("quiet") {
            command.args.push("-q".into());
        }
        command
    },
    setup: |_, _, _| Prepared::nothing(),
    reruns_failed: true,
    plan: |command, _| Some(Box::new(LinesPlan::new(command, false, false)?)),
    debug_one: |origin, test| {
        let at = script_at(origin)?;
        let mut args = origin.args[..=at].to_vec();
        args.push("--only".into());
        args.push(format!("{}:{}", test.suite.name, test.name));
        Some(RunConfig {
            name: format!("check {}", test.name),
            kind: "command".into(),
            program: Some(origin.program.clone()),
            args,
            cargo_args: Vec::new(),
            working_dir: Some(origin.cwd.to_string_lossy().into_owned()),
            environment: Default::default(),
            environment_file: None,
            depends_on: Vec::new(),
            allow_parallel_run: false,
            rest: Default::default(),
            line: None,
        })
    },
    claims_source: |_| None,
    from_source: |_, _, _| Vec::new(),
};

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testing::{runner, runners, NodeId, NodeKind, Rerun, State};
    use crate::{Event, Run};
    use std::path::Path;
    use std::time::Instant;

    /// The fixture: two files of checks. `math.txt` has `sums/add` (passes
    /// with output), `sums/sub` (fails: expected 1, actual 2; passes once
    /// the file `mended` is there) and `skipped` (skipped with a reason);
    /// `io.txt` has `read`. With a file `garble` beside it, `--report`
    /// says `garbled` and nothing else.
    const CHECKS: &str = r#"#!/bin/sh
form=$1; shift
list=; only=; quiet=
while [ $# -gt 0 ]; do
  case "$1" in
    --list) list=1 ;;
    -q) quiet=1 ;;
    --only) shift; only=" $* "; break ;;
  esac
  shift
done
t=$(printf '\t')
if [ "$form" = "--report" ] && [ -e garble ]; then echo garbled; exit 2; fi
wanted() { [ -z "$only" ] || case "$only" in *" $1 "*) true ;; *) false ;; esac; }
start() { [ "$form" = "--plain" ] || echo "start$t$1"; }
ms() { [ "$form" = "--plain" ] || printf '%s' "$t$1"; }
if [ -n "$list" ]; then
  echo "suite${t}checks/math.txt"
  echo "list${t}sums/add${t}checks/math.txt:1"
  echo "list${t}sums/sub${t}checks/math.txt:2"
  echo "list${t}skipped${t}checks/math.txt:3"
  echo listed
  echo "suite${t}checks/io.txt"
  echo "list${t}read${t}checks/io.txt:1"
  echo listed
  exit 0
fi
[ -n "$quiet" ] || echo "checking"
failed=0
echo "suite${t}checks/math.txt${t}3"
if wanted checks/math.txt:sums/add; then
  start sums/add
  echo "out${t}sums/add${t}1 + 1 is 2"
  echo "ok${t}sums/add$(ms 3)"
fi
if wanted checks/math.txt:sums/sub; then
  start sums/sub
  if [ -e mended ]; then
    echo "ok${t}sums/sub$(ms 2)"
  else
    echo "out${t}sums/sub${t}2 - 1 went wrong"
    echo "out${t}sums/sub${t}expected: 1"
    echo "out${t}sums/sub${t}actual: 2"
    echo "out${t}sums/sub${t}at math.txt:2"
    echo "fail${t}sums/sub$(ms 4)"
    failed=1
  fi
fi
if wanted checks/math.txt:skipped; then
  echo "skip${t}skipped${t}not today"
fi
echo "end${t}9"
if wanted checks/io.txt:read; then
  echo "suite${t}checks/io.txt${t}1"
  start read
  echo "ok${t}read$(ms 1)"
  echo "end${t}1"
fi
echo "a warning" >&2
exit $failed
"#;

    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("checks")).unwrap();
        std::fs::write(dir.path().join(SCRIPT), CHECKS).unwrap();
        std::fs::write(dir.path().join("checks/math.txt"), "add\nsub\nskipped\n").unwrap();
        std::fs::write(dir.path().join("checks/io.txt"), "read\n").unwrap();
        dir
    }

    fn command(root: &Path) -> Command {
        Command {
            program: "sh".into(),
            args: vec![SCRIPT.into()],
            cwd: root.to_path_buf(),
            env: Vec::new(),
            display: format!("sh {SCRIPT}"),
        }
    }

    /// One run as the Tests tool does it (`test_tool.rs`), with nothing
    /// but the seam in hand: the console's lines and the exit code.
    fn run(plan: &dyn Plan, tree: &mut TestTree, rerun: Rerun) -> (Vec<String>, Option<i32>) {
        let mut reader = plan.reader();
        let mut process = Run::spawn(plan.command(), || {}).unwrap();
        let mut console = vec![plan.source().display.clone()];
        let mut code = None;
        let started = Instant::now();
        tree.begin_run(rerun);
        while !process.exited() {
            assert!(started.elapsed() < Duration::from_secs(60), "{console:?}");
            for event in process.poll() {
                let events = match event {
                    Event::Line(line) => reader.feed(Stream::Stdout, &line),
                    Event::Stderr(line) => reader.feed(Stream::Stderr, &line),
                    Event::Exited(exit) => {
                        code = exit;
                        reader.finish()
                    }
                };
                for event in events {
                    match event {
                        TestEvent::Text { line, .. } => console.push(line),
                        event => {
                            tree.apply(&event);
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        tree.finish_run(true);
        (console, code)
    }

    fn rows(tree: &TestTree) -> Vec<String> {
        fn walk(tree: &TestTree, id: NodeId, depth: usize, out: &mut Vec<String>) {
            for child in tree.children(id) {
                let node = tree.node(*child);
                out.push(format!(
                    "{}{} {:?}",
                    "  ".repeat(depth),
                    node.name,
                    node.state
                ));
                walk(tree, *child, depth + 1, out);
            }
        }
        let mut out = Vec::new();
        walk(tree, tree.root(), 0, &mut out);
        out
    }

    fn by_name(tree: &TestTree, name: &str) -> NodeId {
        tree.tests()
            .into_iter()
            .find(|id| tree.node(*id).test.as_ref().unwrap().full_name == name)
            .unwrap_or_else(|| panic!("no test {name}: {:#?}", rows(tree)))
    }

    #[test]
    fn both_runners_are_found_by_name_and_each_takes_its_own_commands() {
        let ids: Vec<&str> = runners().iter().map(|r| r.id).collect();
        assert_eq!(&ids[..2], ["libtest", "lines"]);
        let dir = fixture();
        let checks = command(dir.path());
        let cargo = Command {
            program: "cargo".into(),
            args: vec!["test".into()],
            ..checks.clone()
        };
        let claims = |command: &Command| -> Vec<&str> {
            runners()
                .iter()
                .filter(|r| (r.is_test)(command))
                .map(|r| r.id)
                .collect()
        };
        assert_eq!(claims(&checks), ["lines"]);
        assert_eq!(claims(&cargo), ["libtest"]);
        // Each runner knows its own values of `weep.tests.runner`; another
        // runner's value changes nothing.
        let lines = runner("lines").unwrap();
        assert_eq!((lines.prepare)(&checks, Some("nextest")), checks);
        assert_eq!((lines.prepare)(&checks, Some("quiet")).args, [SCRIPT, "-q"]);
        let libtest = runner("libtest").unwrap();
        assert_eq!((libtest.prepare)(&cargo, Some("quiet")), cargo);
        assert!(libtest.variants.iter().any(|(v, _)| *v == "nextest"));
        // What one runner prepared is nothing to the other.
        let prepared = (lines.setup)(None, None, &checks);
        assert!((libtest.plan)(&checks, &prepared).is_none());
        assert!((libtest.plan)(&cargo, &prepared).is_some());
        assert!((lines.plan)(&cargo, &prepared).is_none());
    }

    #[test]
    fn a_script_of_checks_runs_lists_and_reruns_through_the_seam() {
        let dir = fixture();
        let root = dir.path();
        let runner = runner("lines").unwrap();
        let source = command(root);
        let prepared = (runner.setup)(None, None, &source);
        let plan = (runner.plan)(&(runner.prepare)(&source, None), &prepared).unwrap();
        let mut tree = TestTree::new(plan.dialect());
        let (console, code) = run(plan.as_ref(), &mut tree, Rerun::All);
        assert_eq!(code, Some(1));
        // The console: the configuration's own command and what was no event.
        assert_eq!(console, ["sh checks.sh", "checking", "a warning"]);
        // Files as suites right under the run, names split at `/`.
        assert_eq!(
            rows(&tree),
            [
                "checks/math.txt Failed",
                "  sums Failed",
                "    add Passed",
                "    sub Failed",
                "  skipped Ignored",
                "checks/io.txt Passed",
                "  read Passed",
            ]
        );
        let top = tree.children(tree.root());
        assert!(top.iter().all(|id| tree.node(*id).kind == NodeKind::Suite));
        assert_eq!(tree.duration(top[0]), Some(Duration::from_millis(9)));
        let counts = tree.counts();
        assert_eq!((counts.passed, counts.failed, counts.ignored), (2, 1, 1));
        assert_eq!(tree.build_ok(), None);
        let add = by_name(&tree, "sums/add");
        assert_eq!(tree.node(add).test.as_ref().unwrap().output, "1 + 1 is 2\n");
        assert_eq!(tree.node(add).duration, Some(Duration::from_millis(3)));
        let skipped = tree.node(by_name(&tree, "skipped")).test.clone().unwrap();
        assert_eq!(skipped.message.as_deref(), Some("not today"));
        // The failure in this runner's words, and its place under the
        // suite's folder.
        let sub = by_name(&tree, "sums/sub");
        let failure = tree.failure(sub).unwrap();
        let comparison = failure.comparison.unwrap();
        assert_eq!(
            (comparison.left.as_str(), comparison.right.as_str()),
            ("1", "2")
        );
        assert_eq!(tree.dialect().sides, ("expected", "actual"));
        assert_eq!(
            (tree.dialect().texts)(&comparison),
            ("1".to_string(), "2".to_string())
        );
        assert_eq!(tree.jump(sub), Some((root.join("checks/math.txt"), 2, 1)));
        // Without a place from a listing, a passed test has none.
        assert_eq!(tree.jump(add), None);

        // The listing, silent, after the run: each test's place.
        let list = plan.list().unwrap();
        assert!(list.list().is_none());
        let before = rows(&tree);
        let (_, code) = run(list.as_ref(), &mut tree, Rerun::Partial);
        assert_eq!(code, Some(0));
        assert_eq!(rows(&tree), before);
        assert_eq!(tree.jump(add), Some((root.join("checks/math.txt"), 1, 1)));

        // One test to debug: a `command` row of the script narrowed to it.
        let config = (runner.debug_one)(&source, &tree.test_id(sub).unwrap()).unwrap();
        assert_eq!(config.kind, "command");
        assert_eq!(config.args, [SCRIPT, "--only", "checks/math.txt:sums/sub"]);

        // The failed test alone, mended meanwhile: the ids stay.
        std::fs::write(root.join("mended"), "").unwrap();
        assert!(plan.reruns_failed());
        let failed = tree.failed();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].suite.name, "checks/math.txt");
        let again = plan.rerun_failed(&failed).unwrap();
        assert_eq!(
            again.command().args,
            [SCRIPT, "--report", "--only", "checks/math.txt:sums/sub"]
        );
        let (console, code) = run(again.as_ref(), &mut tree, Rerun::Failed);
        assert_eq!(code, Some(0), "{console:?}");
        assert_eq!(by_name(&tree, "sums/sub"), sub);
        assert_eq!(tree.node(sub).state, State::Passed);
        assert_eq!(tree.node(add).state, State::Passed);
        let counts = tree.counts();
        assert_eq!((counts.passed, counts.failed, counts.ignored), (3, 0, 1));
        assert!(plan.rerun_failed(&tree.failed()).is_none());
    }

    #[test]
    fn a_garbled_report_falls_back_to_the_runners_other_form() {
        let dir = fixture();
        let root = dir.path();
        std::fs::write(root.join("garble"), "").unwrap();
        let runner = runner("lines").unwrap();
        let plan = (runner.plan)(&command(root), &Prepared::nothing()).unwrap();
        let mut tree = TestTree::new(plan.dialect());
        let (_, code) = run(plan.as_ref(), &mut tree, Rerun::All);
        assert_eq!(code, Some(2));
        assert!(tree.unreadable());
        assert_eq!(tree.counts().total(), 0);
        let (other, note) = plan.fallback(&tree).unwrap();
        assert!(note.contains("plain form"));
        assert_eq!(other.command().args, [SCRIPT, "--plain"]);
        // The other form has no further one, and no listing.
        assert!(other.fallback(&tree).is_none());
        assert!(other.list().is_none());
        let (_, code) = run(other.as_ref(), &mut tree, Rerun::All);
        assert_eq!(code, Some(1));
        assert!(!tree.unreadable());
        assert!(plan.fallback(&tree).is_none());
        let counts = tree.counts();
        assert_eq!((counts.passed, counts.failed, counts.ignored), (2, 1, 1));
        // The plain form has no times but the suite's.
        let add = by_name(&tree, "sums/add");
        assert_eq!(tree.node(add).duration, None);
        // Its failed tests rerun in the form that last ran.
        let again = other.rerun_failed(&tree.failed()).unwrap();
        assert_eq!(
            again.command().args,
            [SCRIPT, "--plain", "--only", "checks/math.txt:sums/sub"]
        );
    }
}
