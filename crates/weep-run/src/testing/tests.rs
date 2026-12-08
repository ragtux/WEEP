//! The whole of it against real `cargo test` runs: a workspace of two
//! packages in a temporary directory, with unit tests that pass, fail,
//! panic and are ignored, an integration test and doctests.

use super::*;
use crate::{Command, Event, Run, RunConfig};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LIB_A: &str = r#"//! The crate's own documentation has a test too.
//!
//! ```
//! assert_eq!(fx_a::add(0, 0), 0);
//! ```

/// Adds.
///
/// ```
/// assert_eq!(fx_a::add(1, 2), 3);
/// ```
///
/// ```
/// assert_eq!(fx_a::add(1, 2), 4);
/// ```
pub fn add(a: i32, b: i32) -> i32 {
    a + b
}

pub mod shapes {
    /// ```should_panic
    /// fx_a::shapes::Square.side();
    /// ```
    pub struct Square;
    impl Square {
        pub fn side(&self) -> u32 {
            panic!("no side")
        }
    }
}

/// A value whose `Debug` breaks lines, as `{:#?}` does.
#[derive(PartialEq)]
pub struct Pretty(pub Vec<&'static str>);
impl std::fmt::Debug for Pretty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:#?}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes() {
        println!("hello out");
        eprintln!("hello err");
        assert_eq!(add(1, 2), 3);
    }
    #[test]
    fn fails_eq() {
        assert_eq!(add(1, 2), 4);
    }
    #[test]
    fn fails_ne() {
        assert_ne!(add(1, 2), 3, "sum of {} and {}", 1, 2);
    }
    #[test]
    fn fails_pretty() {
        println!("before");
        assert_eq!(Pretty(vec!["one", "two"]), Pretty(vec!["one", "2"]));
    }
    #[test]
    fn fails_text() {
        assert_eq!("line one\nline two", "line one\nline 2");
    }
    #[test]
    fn plain_panic() {
        panic!("boom");
    }
    #[test]
    fn result_err() -> Result<(), String> {
        Err("bad".into())
    }
    #[test]
    #[ignore = "too slow"]
    fn ignored_why() {}
    #[test]
    #[should_panic]
    fn should() {
        panic!("expected");
    }
    #[test]
    #[should_panic]
    fn should_not() {}
    mod nested {
        #[test]
        fn inner() {}
    }
}
"#;

const INTEG_A: &str = r#"#[test]
fn integ_ok() {
    assert_eq!(fx_a::add(2, 2), 4);
}
#[test]
fn integ_fail() {
    assert_eq!(fx_a::add(2, 2), 5);
}
"#;

const LIB_B: &str = r#"/// ```
/// assert_eq!(fx_b::two(), 2);
/// ```
pub fn two() -> i32 {
    2
}
#[cfg(test)]
mod tests {
    #[test]
    fn b_ok() {
        assert_eq!(super::two(), 2);
    }
}
"#;

fn manifest(name: &str, edition: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"{edition}\"\n")
}

/// A folder as cargo and git name it: links resolved (macOS's temporary
/// folder sits behind one), without the `\\?\` Windows resolves to, which
/// no tool prints or takes.
fn real(dir: &Path) -> PathBuf {
    let path = dir.canonicalize().unwrap();
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(plain) => PathBuf::from(plain),
        None => path,
    }
}

/// The workspace: package `fx-a` in `a` (edition 2021), `fx-b` in `b`
/// (edition 2024, whose doctests rustdoc builds as one).
fn workspace() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"a\", \"b\"]\nresolver = \"2\"\n",
    );
    write("a/Cargo.toml", &manifest("fx-a", "2021"));
    write("a/src/lib.rs", LIB_A);
    write("a/tests/integ.rs", INTEG_A);
    write("b/Cargo.toml", &manifest("fx-b", "2024"));
    write("b/src/lib.rs", LIB_B);
    dir
}

/// The 1-based line of the first line of `text` that contains `what`.
fn line_of(text: &str, what: &str) -> u32 {
    text.lines().position(|l| l.contains(what)).unwrap() as u32 + 1
}

fn cargo(root: &Path, args: &[&str]) -> Command {
    let config = RunConfig {
        name: "tests".into(),
        kind: "cargo".into(),
        program: None,
        args: Vec::new(),
        cargo_args: args.iter().map(|a| a.to_string()).collect(),
        working_dir: None,
        environment: Default::default(),
        environment_file: None,
        depends_on: Vec::new(),
        allow_parallel_run: false,
        rest: Default::default(),
        line: None,
    };
    config.command(root, None).unwrap()
}

/// Runs `plan` into `tree` as the app would; the events and the exit code.
fn run(plan: &dyn Plan, tree: &mut TestTree) -> (Vec<TestEvent>, Option<i32>) {
    let mut parser = plan.reader();
    let mut process = Run::spawn(plan.command(), || {}).unwrap();
    let mut events = Vec::new();
    let mut code = None;
    let started = Instant::now();
    while !process.exited() {
        assert!(
            started.elapsed() < Duration::from_secs(600),
            "the run did not end: {events:#?}"
        );
        for event in process.poll() {
            let new = match event {
                Event::Line(line) => parser.feed(Stream::Stdout, &line),
                Event::Stderr(line) => parser.feed(Stream::Stderr, &line),
                Event::Exited(exit) => {
                    code = exit;
                    parser.finish()
                }
            };
            for event in &new {
                tree.apply(event);
            }
            events.extend(new);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    (events, code)
}

/// The tree as indented rows: `name State`.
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

fn test<'a>(tree: &'a TestTree, package: &str, full_name: &str) -> (NodeId, &'a Node) {
    tree.tests()
        .into_iter()
        .map(|id| (id, tree.node(id)))
        .find(|(id, node)| {
            // rustdoc names a doctest by its file, with the platform's separator.
            node.test.as_ref().unwrap().full_name.replace('\\', "/") == full_name
                && tree
                    .suite_of(*id)
                    .unwrap()
                    .info
                    .above
                    .first()
                    .map(String::as_str)
                    == Some(package)
        })
        .unwrap_or_else(|| panic!("no test {full_name}: {:#?}", rows(tree)))
}

fn text(events: &[TestEvent], stream: Stream) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            TestEvent::Text { stream: s, line } if *s == stream => Some(format!("{line}\n")),
            _ => None,
        })
        .collect()
}

fn finished(events: &[TestEvent]) -> Vec<String> {
    let mut names: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            TestEvent::Finished { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    names.sort();
    names
}

/// The tree's failed tests as cargo's plan takes them.
fn failed_of(tree: &TestTree) -> Vec<FailedTest> {
    tree.failed().iter().map(FailedTest::of).collect()
}

/// What both formats must show of the workspace's first run.
const ROWS: &[&str] = &[
    "fx-a Failed",
    "  fx_a Failed",
    "    tests Failed",
    "      nested Passed",
    "        inner Passed",
    "      fails_eq Failed",
    "      fails_ne Failed",
    "      fails_pretty Failed",
    "      fails_text Failed",
    "      ignored_why Ignored",
    "      passes Passed",
    "      plain_panic Failed",
    "      result_err Failed",
    "      should Passed",
    "      should_not Failed",
    "  integ Failed",
    "    integ_fail Failed",
    "    integ_ok Passed",
    "  fx_a (doc-tests) Failed",
    "    shapes Passed",
    "      Square (line 21) Passed",
    "    (line 3) Passed",
    "    add (line 9) Passed",
    "    add (line 13) Failed",
    "fx-b Passed",
    "  fx_b Passed",
    "    tests Passed",
    "      b_ok Passed",
    "  fx_b (doc-tests) Passed",
    "    two (line 1) Passed",
];

fn check_first_run(tree: &TestTree, root: &Path) {
    assert_eq!(rows(tree), ROWS);
    let counts = tree.counts();
    assert_eq!(
        (counts.passed, counts.failed, counts.ignored, counts.total()),
        (9, 9, 1, 19)
    );
    assert_eq!(tree.build_ok(), Some(true));
    assert!(!tree.is_running());
    assert!(!tree.unreadable());
    let lib = root.join("a/src/lib.rs");

    // A passed test's output is kept, stdout and stderr as captured.
    let (_, passes) = test(tree, "fx-a", "tests::passes");
    assert_eq!(
        passes.test.as_ref().unwrap().output,
        "hello out\nhello err\n"
    );

    // assert_eq!: both sides, and the line to jump to.
    let (id, _) = test(tree, "fx-a", "tests::fails_eq");
    let failure = tree.failure(id).unwrap();
    let comparison = failure.comparison.unwrap();
    assert_eq!(
        (
            comparison.kind,
            comparison.left.as_str(),
            comparison.right.as_str()
        ),
        (Assertion::Eq, "3", "4")
    );
    assert_eq!(comparison.message, None);
    let line = line_of(LIB_A, "assert_eq!(add(1, 2), 4);");
    assert_eq!(tree.jump(id), Some((lib.clone(), line, 9)));

    // assert_ne! with its own message.
    let (id, _) = test(tree, "fx-a", "tests::fails_ne");
    let comparison = tree.failure(id).unwrap().comparison.unwrap();
    assert_eq!(comparison.kind, Assertion::Ne);
    assert_eq!(comparison.message.as_deref(), Some("sum of 1 and 2"));
    assert_eq!(
        (comparison.left.as_str(), comparison.right.as_str()),
        ("3", "3")
    );

    // Values over several lines; what the test printed before stays out.
    let (id, node) = test(tree, "fx-a", "tests::fails_pretty");
    assert!(node.test.as_ref().unwrap().output.starts_with("before\n"));
    let comparison = tree.failure(id).unwrap().comparison.unwrap();
    assert_eq!(comparison.left, "[\n    \"one\",\n    \"two\",\n]");
    assert_eq!(comparison.right, "[\n    \"one\",\n    \"2\",\n]");

    // Strings, to show as text.
    let (id, _) = test(tree, "fx-a", "tests::fails_text");
    let comparison = tree.failure(id).unwrap().comparison.unwrap();
    assert_eq!(
        failure::unquoted(&comparison.left).as_deref(),
        Some("line one\nline two")
    );
    assert_eq!(
        failure::unquoted(&comparison.right).as_deref(),
        Some("line one\nline 2")
    );

    // A panic of its own, a returned error, a missing panic.
    let (id, _) = test(tree, "fx-a", "tests::plain_panic");
    let failure = tree.failure(id).unwrap();
    assert_eq!(
        (failure.message.as_str(), failure.comparison),
        ("boom", None)
    );
    assert_eq!(
        tree.jump(id).map(|j| j.1),
        Some(line_of(LIB_A, "panic!(\"boom\")"))
    );
    let (id, _) = test(tree, "fx-a", "tests::result_err");
    let failure = tree.failure(id).unwrap();
    assert_eq!(failure.message, "Error: \"bad\"");
    let (id, _) = test(tree, "fx-a", "tests::should_not");
    let failure = tree.failure(id).unwrap();
    assert!(
        failure
            .message
            .starts_with("test did not panic as expected"),
        "{failure:?}"
    );
    assert_eq!(
        tree.jump(id).map(|j| j.1),
        Some(line_of(LIB_A, "fn should_not()"))
    );

    // An ignored test says why; a should_panic test that panics passed.
    let (_, ignored) = test(tree, "fx-a", "tests::ignored_why");
    assert_eq!(
        ignored.test.as_ref().unwrap().message.as_deref(),
        Some("too slow")
    );
    let (id, should) = test(tree, "fx-a", "tests::should");
    assert!(should.test.as_ref().unwrap().output.contains("expected"));
    assert_eq!(tree.failure(id), None);

    // The integration test, in its own file.
    let (id, _) = test(tree, "fx-a", "integ_fail");
    assert_eq!(tree.jump(id), Some((root.join("a/tests/integ.rs"), 7, 5)));
    let comparison = tree.failure(id).unwrap().comparison.unwrap();
    assert_eq!(
        (comparison.left.as_str(), comparison.right.as_str()),
        ("4", "5")
    );

    // A doctest: its values, and its place in the file.
    let sep = std::path::MAIN_SEPARATOR;
    let (id, node) = test(tree, "fx-a", "a/src/lib.rs - add (line 13)");
    assert_eq!(tree.suite_of(id).unwrap().info.kind, "doc");
    assert_eq!(
        node.test.as_ref().unwrap().location,
        Location::parse(&format!("a{sep}src{sep}lib.rs:13:1"))
    );
    let comparison = tree.failure(id).unwrap().comparison.unwrap();
    assert_eq!(
        (comparison.left.as_str(), comparison.right.as_str()),
        ("3", "4")
    );
    assert_eq!(tree.jump(id).map(|j| j.0), Some(lib));

    // The binaries know their packages' directories.
    let (id, _) = test(tree, "fx-b", "tests::b_ok");
    let binary = &tree.suite_of(id).unwrap().info;
    assert_eq!(
        (binary.name.as_str(), binary.kind, binary.dir.clone()),
        ("fx_b", "lib", Some(root.join("b")))
    );

    // What a rerun of the failed tests is given.
    let failed: Vec<FailedTest> = tree.failed().iter().map(FailedTest::of).collect();
    assert_eq!(failed.len(), 9);
    assert!(failed.contains(&FailedTest {
        package: Some("fx-a".into()),
        binary: "integ".into(),
        kind: BinaryKind::Test,
        name: "integ_fail".into(),
    }));
}

#[cfg(unix)]
fn setup(dir: &Path, command: &Command) -> Setup {
    Setup {
        helper: Some(install_helper(&dir.join("helper")).unwrap()),
        triple: Some(host_triple(command).expect("rustc -vV names the host")),
    }
}

#[cfg(unix)]
#[test]
fn a_workspace_reports_through_the_helper_and_reruns_its_failed_tests() {
    let dir = workspace();
    // macOS's temporary directory is behind a link, and cargo names the
    // real one.
    let root = real(dir.path());
    let source = cargo(&root, &["test", "--workspace"]);
    assert!(is_test(&source));
    let plan = TestPlan::new(&source, &setup(&root, &source)).unwrap();
    assert_eq!(plan.reporting, Reporting::Json);
    let mut tree = TestTree::new(command::DIALECT);
    tree.begin_run(Rerun::All);
    let (events, code) = run(&plan, &mut tree);
    tree.finish_run(true);
    assert_eq!(code, Some(101), "{}", text(&events, Stream::Stderr));
    check_first_run(&tree, &root);

    // Every test has its time, every binary libtest's.
    for id in tree.tests() {
        let node = tree.node(id);
        assert_eq!(
            node.duration.is_some(),
            node.state != State::Ignored,
            "{}",
            node.name
        );
    }
    let package = tree.children(tree.root())[0];
    for binary in tree.children(package) {
        assert!(tree
            .node(*binary)
            .suite
            .as_ref()
            .unwrap()
            .suite_time
            .is_some());
    }
    assert!(tree.duration(tree.root()).is_some());
    // The console gets cargo's lines; no JSON and no marker reach it.
    let out = text(&events, Stream::Stdout);
    assert!(
        !out.contains("##weep") && !out.contains("\"type\""),
        "{out}"
    );
    let err = text(&events, Stream::Stderr);
    assert!(err.contains("Running unittests src/lib.rs"), "{err}");
    assert!(err.contains("Doc-tests fx_a"), "{err}");

    // One test is mended and one is deleted; then the failed ones rerun.
    let ids: Vec<(NodeId, String)> = tree.tests().iter().map(|id| (*id, tree.key(*id))).collect();
    let mended = LIB_A
        .replace(
            "assert_eq!(add(1, 2), 4);\n    }",
            "assert_eq!(add(1, 2), 3);\n    }",
        )
        .replace(
            "    #[test]\n    fn plain_panic() {\n        panic!(\"boom\");\n    }\n",
            "",
        );
    assert_ne!(mended, LIB_A);
    assert!(!mended.contains("plain_panic"));
    std::fs::write(root.join("a/src/lib.rs"), &mended).unwrap();
    let again = plan.rerun_failed(&failed_of(&tree)).unwrap();
    assert_eq!(
        again.source.args[..4],
        ["test", "-p", "fx-a", "--"].map(String::from)
    );
    assert_eq!(
        again.source.args.last().map(String::as_str),
        Some("--exact")
    );
    tree.begin_run(Rerun::Failed);
    assert_eq!(tree.counts().queued, 9);
    let (events, code) = run(&again, &mut tree);
    tree.finish_run(true);
    assert_eq!(code, Some(101), "{}", text(&events, Stream::Stderr));
    // Exactly the failed tests ran, and the failed doctest's file.
    assert_eq!(
        finished(&events),
        [
            "a/src/lib.rs - (line 3)",
            "a/src/lib.rs - add (line 13)",
            "a/src/lib.rs - add (line 9)",
            "a/src/lib.rs - shapes::Square (line 21)",
            "integ_fail",
            "tests::fails_eq",
            "tests::fails_ne",
            "tests::fails_pretty",
            "tests::fails_text",
            "tests::result_err",
            "tests::should_not",
        ]
    );
    let mut expected: Vec<String> = ROWS
        .iter()
        .filter(|row| !row.contains("plain_panic"))
        .map(|row| row.to_string())
        .collect();
    let mended_row = expected
        .iter()
        .position(|r| r.contains("fails_eq"))
        .unwrap();
    expected[mended_row] = "      fails_eq Passed".into();
    assert_eq!(rows(&tree), expected);
    let counts = tree.counts();
    assert_eq!(
        (counts.passed, counts.failed, counts.ignored, counts.total()),
        (10, 7, 1, 18)
    );
    // The nodes are the same ones.
    for (id, key) in &ids {
        if key.contains("plain_panic") {
            assert_eq!(tree.find(key), None);
        } else {
            assert_eq!(tree.find(key), Some(*id));
        }
    }
    assert_eq!(tree.failed().len(), 7);
}

#[test]
fn the_same_workspace_reports_as_text_without_a_helper() {
    let dir = workspace();
    let root = real(dir.path());
    let source = cargo(&root, &["test", "--workspace"]);
    let plan = TestPlan::new(&source, &Setup::default()).unwrap();
    assert_eq!(plan.reporting, Reporting::Human);
    let mut tree = TestTree::new(command::DIALECT);
    tree.begin_run(Rerun::All);
    let (events, code) = run(&plan, &mut tree);
    tree.finish_run(true);
    assert_eq!(code, Some(101), "{}", text(&events, Stream::Stderr));
    check_first_run(&tree, &root);
    // libtest's own text is all still there for the console.
    let out = text(&events, Stream::Stdout);
    assert!(out.contains("test tests::passes ... ok"), "{out}");
    assert!(
        out.contains("test result: FAILED. 3 passed; 7 failed; 1 ignored"),
        "{out}"
    );
    assert!(!out.contains("\"reason\""), "{out}");
    // The text has no time for a test, only for a binary.
    let (id, node) = test(&tree, "fx-a", "tests::passes");
    assert_eq!(node.duration, None);
    assert!(tree.suite_of(id).unwrap().suite_time.is_some());

    // A run from the gutter, as rust-analyzer words it, into the same
    // tree: one test, the others as they were.
    let one = cargo(
        &root,
        &[
            "test",
            "--package",
            "fx-a",
            "--lib",
            "--",
            "tests::nested::inner",
            "--exact",
            "--show-output",
        ],
    );
    let plan = TestPlan::new(&one, &Setup::default()).unwrap();
    tree.begin_run(Rerun::Partial);
    let (events, code) = run(&plan, &mut tree);
    tree.finish_run(true);
    assert_eq!(code, Some(0), "{}", text(&events, Stream::Stderr));
    assert_eq!(finished(&events), ["tests::nested::inner"]);
    assert_eq!(rows(&tree), ROWS);
}

#[cfg(unix)]
#[test]
fn a_listing_names_the_tests_and_a_refused_run_falls_back() {
    let dir = workspace();
    let root = real(dir.path());
    let source = cargo(
        &root,
        &[
            "test",
            "-p",
            "fx-a",
            "--lib",
            "nested",
            "--",
            "--include-ignored",
        ],
    );
    let setup = setup(&root, &source);
    let plan = TestPlan::new(&source, &setup).unwrap();

    // The listing, then the run, as one run of the tree.
    let mut tree = TestTree::new(command::DIALECT);
    tree.begin_run(Rerun::All);
    let list = plan.list().unwrap();
    let (events, code) = run(&list, &mut tree);
    assert_eq!(code, Some(0), "{}", text(&events, Stream::Stderr));
    assert_eq!(
        rows(&tree),
        [
            "fx-a Queued",
            "  fx_a Queued",
            "    tests Queued",
            "      nested Queued",
            "        inner Queued"
        ]
    );
    let (id, node) = test(&tree, "fx-a", "tests::nested::inner");
    let line = line_of(LIB_A, "fn inner()");
    assert_eq!(
        node.test.as_ref().unwrap().location,
        Some(Location {
            path: "a/src/lib.rs".into(),
            line,
            column: 12
        })
    );
    assert_eq!(tree.jump(id), Some((root.join("a/src/lib.rs"), line, 12)));
    let (events, code) = run(&plan, &mut tree);
    tree.finish_run(true);
    assert_eq!(code, Some(0), "{}", text(&events, Stream::Stderr));
    assert_eq!(tree.node(id).state, State::Passed);
    assert_eq!(tree.counts().total(), 1);

    // A runner set for another target does not reach the test binary,
    // which then refuses the JSON flags; the text format still works.
    if std::env::var_os("RUSTC_BOOTSTRAP").is_some() {
        return;
    }
    let elsewhere = Setup {
        triple: Some("wasm32-unknown-unknown".into()),
        ..setup
    };
    let source = cargo(&root, &["test", "-p", "fx-b", "--lib"]);
    let plan = TestPlan::new(&source, &elsewhere).unwrap();
    let mut tree = TestTree::new(command::DIALECT);
    tree.begin_run(Rerun::All);
    let (_, code) = run(&plan, &mut tree);
    tree.finish_run(true);
    assert_eq!(code, Some(101));
    assert!(tree.unreadable());
    assert_eq!(tree.counts().total(), 0);
    let plan = plan.human();
    tree.begin_run(Rerun::All);
    let (events, code) = run(&plan, &mut tree);
    tree.finish_run(true);
    assert_eq!(code, Some(0), "{}", text(&events, Stream::Stderr));
    assert!(!tree.unreadable());
    assert_eq!(
        rows(&tree),
        [
            "fx-b Passed",
            "  fx_b Passed",
            "    tests Passed",
            "      b_ok Passed"
        ]
    );
}

#[test]
fn a_build_that_fails_runs_nothing_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let root: PathBuf = real(dir.path());
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("Cargo.toml"), manifest("broken", "2021")).unwrap();
    std::fs::write(
        root.join("src/lib.rs"),
        "#[test]\nfn t() {\n    let n: i32 = \"text\";\n}\n",
    )
    .unwrap();
    let plan = TestPlan::new(&cargo(&root, &["test"]), &Setup::default()).unwrap();
    let mut tree = TestTree::new(command::DIALECT);
    tree.begin_run(Rerun::All);
    let (events, code) = run(&plan, &mut tree);
    tree.finish_run(true);
    assert_eq!(code, Some(101));
    assert_eq!(tree.build_ok(), Some(false));
    assert_eq!(tree.counts().total(), 0);
    // The compiler's message is rendered for the console.
    let err = text(&events, Stream::Stderr);
    assert!(err.contains("mismatched types"), "{err}");
    // rustc names the file with the platform's separator.
    assert!(err.replace('\\', "/").contains("src/lib.rs:3:18"), "{err}");
}

/// Runs only where cargo-nextest is installed (`nix-shell -p cargo-nextest`).
#[test]
fn nextest_reports_and_reruns_where_it_is_installed() {
    let installed = std::process::Command::new("cargo")
        .args(["nextest", "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !installed {
        return;
    }
    let dir = workspace();
    let root = real(dir.path());
    let source = cargo(&root, &["nextest", "run", "--workspace"]);
    let plan = TestPlan::new(&source, &Setup::default()).unwrap();
    let mut tree = TestTree::new(command::DIALECT);
    tree.begin_run(Rerun::All);
    let (events, code) = run(&plan, &mut tree);
    tree.finish_run(true);
    assert_eq!(code, Some(100), "{}", text(&events, Stream::Stderr));
    // nextest runs no doctests.
    let expected: Vec<&str> = ROWS
        .iter()
        .copied()
        .filter(|row| !row.contains("(doc-tests)") && !row.contains("(line "))
        .filter(|row| *row != "    shapes Passed")
        .collect();
    assert_eq!(rows(&tree), expected);
    let (id, node) = test(&tree, "fx-a", "tests::fails_eq");
    assert!(node.duration.is_some());
    assert_eq!(tree.suite_of(id).unwrap().info.kind, "lib");
    let comparison = tree.failure(id).unwrap().comparison.unwrap();
    assert_eq!(
        (comparison.left.as_str(), comparison.right.as_str()),
        ("3", "4")
    );

    let again = plan.rerun_failed(&failed_of(&tree)).unwrap();
    tree.begin_run(Rerun::Failed);
    let (events, code) = run(&again, &mut tree);
    tree.finish_run(true);
    assert_eq!(code, Some(100), "{}", text(&events, Stream::Stderr));
    let ran: Vec<String> = finished(&events)
        .into_iter()
        .filter(|name| name != "tests::ignored_why")
        .collect();
    assert_eq!(
        ran,
        [
            "integ_fail",
            "tests::fails_eq",
            "tests::fails_ne",
            "tests::fails_pretty",
            "tests::fails_text",
            "tests::plain_panic",
            "tests::result_err",
            "tests::should_not",
        ]
    );
    assert_eq!(rows(&tree), expected);

    // A run from the gutter, turned into nextest's (`weep.tests.runner`).
    let one = cargo(
        &root,
        &[
            "test",
            "--package",
            "fx-a",
            "--lib",
            "--",
            "tests::nested::inner",
            "--exact",
            "--show-output",
        ],
    );
    let plan = TestPlan::new(&to_nextest(&one).unwrap(), &Setup::default()).unwrap();
    assert_eq!(plan.tool, Tool::Nextest);
    tree.begin_run(Rerun::Partial);
    let (events, code) = run(&plan, &mut tree);
    tree.finish_run(true);
    assert_eq!(code, Some(0), "{}", text(&events, Stream::Stderr));
    let ran: Vec<String> = finished(&events)
        .into_iter()
        .filter(|name| name != "tests::ignored_why")
        .collect();
    assert_eq!(ran, ["tests::nested::inner"]);
    assert_eq!(rows(&tree), expected);
}

/// The steps of a report (2026-12-07) that Rerun Failed left the tree
/// with the failed test alone while the header counted the passed one: a
/// package with one passing and one failing test, the whole run, the
/// listing after it, then the failed test again. The tree keeps the test
/// that did not run again with its last result, and counts it.
#[cfg(unix)]
#[test]
fn rerun_failed_keeps_the_passed_test_of_a_package_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = real(dir.path());
    std::fs::write(root.join("Cargo.toml"), manifest("tfx", "2021")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/lib.rs"),
        "#[cfg(test)]\nmod tests {\n    #[test]\n    fn passes() {}\n    #[test]\n    fn fails() {\n        panic!(\"no\");\n    }\n}\n",
    )
    .unwrap();
    let source = cargo(&root, &["test"]);
    let plan = TestPlan::new(&source, &setup(&root, &source)).unwrap();
    let mut tree = TestTree::new(command::DIALECT);
    tree.begin_run(Rerun::All);
    run(&plan, &mut tree);
    tree.finish_run(true);
    run(&plan.list().unwrap(), &mut tree);
    let rows_before = rows(&tree);
    let again = plan.rerun_failed(&failed_of(&tree)).unwrap();
    tree.begin_run(Rerun::Failed);
    let (events, _) = run(&again, &mut tree);
    tree.finish_run(true);
    assert_eq!(finished(&events), ["tests::fails"]);
    assert_eq!(rows(&tree), rows_before);
    assert_eq!(
        rows(&tree),
        [
            "tfx Failed",
            "  tfx Failed",
            "    tests Failed",
            "      fails Failed",
            "      passes Passed",
            "  tfx (doc-tests) Passed",
        ]
    );
    let counts = tree.counts();
    assert_eq!((counts.passed, counts.failed, counts.total()), (1, 1, 2));
}
