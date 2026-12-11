//! The four runners against the real ones: Vitest, Jest and Mocha
//! installed by npm into a scratch folder (a scratch home and npm cache;
//! nothing of the user's is read or written), Node's own from the node on
//! `PATH`. Skipped with a message without node or npm, or when the
//! install fails (no network). `WEEP_TEST_NODE_MODULES` names a
//! `node_modules` folder that has `vitest`, `jest` and `mocha` already,
//! to run without the network.
//!
//! Each runner runs the same small project through the seam alone, as
//! the Tests tool does: a whole file from a run.json row, its failed
//! tests again, one test from the gutter's row, and the same in the
//! runner's own output.

use super::*;
use crate::testing::{runner, NodeId, Rerun, State, Stream, TestEvent};
use crate::{Event, Run};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The scratch project, made once a test process: `Err` says why the
/// tests are skipped.
struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    cache: PathBuf,
    env: BTreeMap<String, String>,
}

fn has(program: &str) -> bool {
    std::process::Command::new(program)
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn fixture() -> Option<&'static Fixture> {
    static FIXTURE: OnceLock<Result<Fixture, String>> = OnceLock::new();
    match FIXTURE.get_or_init(make_fixture) {
        Ok(fixture) => Some(fixture),
        Err(why) => {
            eprintln!("skipped: {why}");
            None
        }
    }
}

fn make_fixture() -> Result<Fixture, String> {
    if !has("node") {
        return Err("node is not on PATH".into());
    }
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    // macOS's temporary folder is a link; the runners print real paths.
    let base = dir.path().canonicalize().map_err(|e| e.to_string())?;
    let root = base.join("proj");
    let home = base.join("home");
    let env: BTreeMap<String, String> = [
        ("HOME", home.clone()),
        ("USERPROFILE", home.clone()),
        ("XDG_CACHE_HOME", home.join("cache")),
        ("XDG_CONFIG_HOME", home.join("config")),
        ("XDG_DATA_HOME", home.join("data")),
        ("npm_config_cache", base.join("npm-cache")),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string_lossy().into_owned()))
    .chain([
        (
            "npm_config_update_notifier".to_string(),
            "false".to_string(),
        ),
        ("NO_COLOR".to_string(), "1".to_string()),
    ])
    .collect();
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    std::fs::write(
        root.join("package.json"),
        r#"{"name":"weep-fixture","private":true}"#,
    )
    .map_err(|e| e.to_string())?;
    match std::env::var_os("WEEP_TEST_NODE_MODULES") {
        Some(modules) => {
            let modules = PathBuf::from(modules);
            if !modules.join("vitest").is_dir() {
                return Err(format!("no vitest in {}", modules.display()));
            }
            #[cfg(unix)]
            std::os::unix::fs::symlink(&modules, root.join("node_modules"))
                .map_err(|e| e.to_string())?;
            #[cfg(not(unix))]
            return Err("WEEP_TEST_NODE_MODULES needs symbolic links".into());
        }
        // Installing reaches the registry: only when asked, so that
        // `cargo test --workspace` and CI download nothing.
        None if std::env::var_os("WEEP_TEST_NPM_INSTALL").is_none_or(|v| v != "1") => {
            return Err(
                "set WEEP_TEST_NODE_MODULES to a node_modules with the runners, or \
                 WEEP_TEST_NPM_INSTALL=1 to npm install them into a scratch folder"
                    .into(),
            );
        }
        None => {
            let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
            if !has(npm) {
                return Err("npm is not on PATH".into());
            }
            let output = std::process::Command::new(npm)
                .args(["install", "--no-audit", "--no-fund", "--save-dev"])
                .args(["vitest", "jest", "mocha"])
                .current_dir(&root)
                .envs(&env)
                .stdin(std::process::Stdio::null())
                .output()
                .map_err(|e| e.to_string())?;
            if !output.status.success() {
                let said = String::from_utf8_lossy(&output.stderr);
                let last = said.lines().last().unwrap_or_default();
                return Err(format!("npm install failed (no network?): {last}"));
            }
        }
    }
    for kind in Kind::ALL {
        let dir = root.join(folder(kind));
        std::fs::create_dir_all(dir.join("test")).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("package.json"), manifest(kind)).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(file(kind)), source(kind)).map_err(|e| e.to_string())?;
        for (name, text) in more_files(kind) {
            std::fs::write(dir.join(name), text).map_err(|e| e.to_string())?;
        }
    }
    Ok(Fixture {
        cache: base.join("weep-cache"),
        _dir: dir,
        root,
        env,
    })
}

/// One test at a time in a runner's project: `mended` changes what its
/// tests do.
fn alone(kind: Kind) -> std::sync::MutexGuard<'static, ()> {
    static LOCKS: [std::sync::Mutex<()>; 4] = [
        std::sync::Mutex::new(()),
        std::sync::Mutex::new(()),
        std::sync::Mutex::new(()),
        std::sync::Mutex::new(()),
    ];
    LOCKS[kind as usize]
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn folder(kind: Kind) -> &'static str {
    match kind {
        Kind::Vitest => "vt",
        Kind::Jest => "jt",
        Kind::Mocha => "mo",
        Kind::Node => "nt",
    }
}

/// The test file, in its project's folder.
fn file(kind: Kind) -> &'static str {
    match kind {
        Kind::Vitest => "test/math.test.ts",
        Kind::Jest => "test/math.test.js",
        Kind::Mocha => "test/math.test.js",
        Kind::Node => "test/math.test.mjs",
    }
}

/// An ES module project for Vitest and Node's own, CommonJS for Jest and
/// Mocha (which also loads the `.mjs` file beside it).
fn manifest(kind: Kind) -> &'static str {
    match kind {
        Kind::Vitest => {
            r#"{"name":"vt","private":true,"type":"module","devDependencies":{"vitest":"*"}}"#
        }
        Kind::Jest => {
            r#"{"name":"jt","private":true,"devDependencies":{"jest":"*"},"jest":{"testEnvironment":"node"}}"#
        }
        Kind::Mocha => r#"{"name":"mo","private":true,"devDependencies":{"mocha":"*"}}"#,
        Kind::Node => r#"{"name":"nt","private":true,"type":"module"}"#,
    }
}

fn more_files(kind: Kind) -> Vec<(&'static str, &'static str)> {
    match kind {
        Kind::Mocha => vec![(
            "test/esm.test.mjs",
            "import assert from 'node:assert'\n\nit('is a module', () => {\n  assert.ok(true)\n})\n",
        )],
        Kind::Node => vec![(
            "test/common.test.cjs",
            "const { test } = require('node:test')\n\ntest('is common', () => {})\n",
        )],
        _ => Vec::new(),
    }
}

/// The same tests for each runner: `math` holds `adds` (passes, prints),
/// `compares objects` (fails on a comparison), `is skipped`, and `nested`
/// with `throws` (fails until a file `mended` is in the folder); `top
/// level` passes; `rows %i` is a table of two.
fn source(kind: Kind) -> String {
    let (head, equal, deep, each) = match kind {
        Kind::Vitest => (
            "import { describe, it, test, expect } from 'vitest'\nimport { existsSync } from 'node:fs'\n",
            "expect(1 + 1).toBe(2)",
            "expect({ a: 1, b: [1, 2] }).toEqual({ a: 1, b: [1, 3] })",
            "test.each([1, 2])('rows %i', (n) => {\n  expect(n).toBeGreaterThan(0)\n})\n",
        ),
        Kind::Jest => (
            "const { existsSync } = require('node:fs')\n",
            "expect(1 + 1).toBe(2)",
            "expect({ a: 1, b: [1, 2] }).toEqual({ a: 1, b: [1, 3] })",
            "test.each([1, 2])('rows %i', (n) => {\n  expect(n).toBeGreaterThan(0)\n})\n",
        ),
        Kind::Mocha => (
            "const assert = require('node:assert')\nconst { existsSync } = require('node:fs')\nconst test = it\n",
            "assert.strictEqual(1 + 1, 2)",
            "assert.deepStrictEqual({ a: 1, b: [1, 2] }, { a: 1, b: [1, 3] })",
            "",
        ),
        Kind::Node => (
            "import { describe, it, test } from 'node:test'\nimport assert from 'node:assert'\nimport { existsSync } from 'node:fs'\n",
            "assert.strictEqual(1 + 1, 2)",
            "assert.deepStrictEqual({ a: 1, b: [1, 2] }, { a: 1, b: [1, 3] })",
            "",
        ),
    };
    format!(
        "{head}
describe('math', () => {{
  it('adds', () => {{
    console.log('adding')
    {equal}
  }})
  it('compares objects', () => {{
    {deep}
  }})
  it.skip('is skipped', () => {{}})
  describe('nested', () => {{
    it('throws', () => {{
      if (!existsSync('mended')) throw new Error('boom')
    }})
  }})
}})

test('top level', () => {{
  {equal}
}})

{each}"
    )
}

/// A row of `kind`'s type for the fixture's file, with the scratch
/// environment.
fn row(fixture: &Fixture, kind: Kind) -> RunConfig {
    let mut config = generated(
        kind,
        "tests".into(),
        &fixture.root.join(folder(kind)).join(file(kind)),
        &fixture.root.join(folder(kind)),
        None,
    );
    // The folder comes from the file, as for a row a user wrote.
    config.working_dir = None;
    config.environment = fixture.env.clone();
    config
}

/// One run as the Tests tool does it: the console's lines and the exit
/// code.
fn run(plan: &dyn Plan, tree: &mut TestTree, rerun: Rerun) -> (Vec<String>, Option<i32>) {
    let mut reader = plan.reader();
    let mut process = Run::spawn(plan.command(), || {}).unwrap();
    let mut console = Vec::new();
    let mut code = None;
    let started = Instant::now();
    tree.begin_run(rerun);
    while !process.exited() {
        assert!(started.elapsed() < Duration::from_secs(180), "{console:#?}");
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

/// Every row as `depth name state`, sorted: the runners differ in the
/// order they run a file's tests.
fn rows(tree: &TestTree) -> Vec<String> {
    fn walk(tree: &TestTree, id: NodeId, above: &str, out: &mut Vec<String>) {
        for child in tree.children(id) {
            let node = tree.node(*child);
            let path = format!("{above}/{}", node.name);
            out.push(format!("{path} {:?}", node.state));
            walk(tree, *child, &path, out);
        }
    }
    let mut out = Vec::new();
    walk(tree, tree.root(), "", &mut out);
    out.sort();
    out
}

fn by_name(tree: &TestTree, name: &str) -> NodeId {
    let name = name.replace(" > ", SEPARATOR);
    tree.tests()
        .into_iter()
        .find(|id| tree.node(*id).test.as_ref().unwrap().full_name == name)
        .unwrap_or_else(|| panic!("no test {name}: {:#?}", rows(tree)))
}

fn plan_for(
    fixture: &Fixture,
    kind: Kind,
    config: &RunConfig,
    cache: Option<&Path>,
) -> Box<dyn Plan> {
    let source = config.command(&fixture.root, None).unwrap();
    let runner = runner(kind.id()).unwrap();
    assert!((runner.is_test)(&source), "{source:?}");
    // No other runner takes it.
    for other in Kind::ALL.into_iter().filter(|k| *k != kind) {
        assert!(!(crate::testing::runner(other.id()).unwrap().is_test)(
            &source
        ));
    }
    let prepared = (runner.setup)(cache, None, &source);
    (runner.plan)(&(runner.prepare)(&source, None), &prepared).unwrap()
}

/// The line (from 1) of the first line of `kind`'s source holding `text`.
fn line_of(kind: Kind, text: &str) -> u32 {
    source(kind)
        .lines()
        .position(|l| l.contains(text))
        .unwrap_or_else(|| panic!("no {text}")) as u32
        + 1
}

fn whole_file(kind: Kind) {
    let Some(fixture) = fixture() else { return };
    let _alone = alone(kind);
    let dir = fixture.root.join(folder(kind));
    let _ = std::fs::remove_file(dir.join("mended"));
    let config = row(fixture, kind);
    let plan = plan_for(fixture, kind, &config, Some(&fixture.cache));
    // The project's own runner, in the project's folder.
    assert_eq!(plan.command().cwd, dir);
    assert!(fixture
        .cache
        .join("test-reporters")
        .join(kind.reporter())
        .is_file());
    let mut tree = TestTree::new(plan.dialect());
    let (console, code) = run(plan.as_ref(), &mut tree, Rerun::All);
    assert!(!tree.unreadable(), "{console:#?}");
    assert_ne!(code, Some(0), "{console:#?}");
    let name = file(kind);
    let table = !matches!(kind, Kind::Mocha | Kind::Node);
    let mut want = vec![
        format!("/{name} Failed"),
        format!("/{name}/math Failed"),
        format!("/{name}/math/adds Passed"),
        format!("/{name}/math/compares objects Failed"),
        format!("/{name}/math/is skipped Ignored"),
        format!("/{name}/math/nested Failed"),
        format!("/{name}/math/nested/throws Failed"),
        format!("/{name}/top level Passed"),
    ];
    if table {
        want.push(format!("/{name}/rows 1 Passed"));
        want.push(format!("/{name}/rows 2 Passed"));
    }
    want.sort();
    assert_eq!(rows(&tree), want, "{console:#?}");
    let counts = tree.counts();
    let passed = if table { 4 } else { 2 };
    assert_eq!(
        (counts.passed, counts.failed, counts.ignored),
        (passed, 2, 1)
    );
    // The comparison: expected on the left, actual on the right, and the
    // place of the assertion in the test's file.
    let compares = by_name(&tree, "math > compares objects");
    let failure = tree.failure(compares).unwrap();
    let comparison = failure.comparison.clone().expect("a comparison");
    assert!(comparison.left.contains('3') && !comparison.left.contains('2'));
    assert!(comparison.right.contains('2') && !comparison.right.contains('3'));
    assert_eq!(tree.dialect().sides, ("expected", "actual"));
    let assertion = if matches!(kind, Kind::Vitest | Kind::Jest) {
        "toEqual"
    } else {
        "deepStrictEqual"
    };
    let (path, line, _) = tree.jump(compares).unwrap();
    assert_eq!(path, dir.join(name));
    assert_eq!(line, line_of(kind, assertion), "{failure:?}");
    // What the test threw is its output.
    let throws = by_name(&tree, "math > nested > throws");
    let output = &tree.node(throws).test.as_ref().unwrap().output;
    assert!(output.contains("boom"), "{output}");
    assert_eq!(tree.failure(throws).unwrap().message, "boom");
    // What a test printed: its own where the runner tells whose it is,
    // else the console's.
    let adds = by_name(&tree, "math > adds");
    let own = tree
        .node(adds)
        .test
        .as_ref()
        .unwrap()
        .output
        .contains("adding");
    let shared = console.iter().any(|l| l.contains("adding"));
    match kind {
        Kind::Vitest | Kind::Mocha => assert!(own && !shared, "{console:#?}"),
        Kind::Jest | Kind::Node => assert!(!own && shared, "{console:#?}"),
    }
    // No record reaches the console.
    assert!(!console.iter().any(|l| l.contains(protocol::MARK)));
    // A passed test's place, where the runner knows it.
    if kind != Kind::Mocha {
        let (path, line, _) = tree.jump(adds).unwrap();
        assert_eq!((path, line), (dir.join(name), line_of(kind, "it('adds'")));
    }
    assert!(tree.node(adds).duration.is_some());

    // The failed tests alone, one mended meanwhile.
    std::fs::write(dir.join("mended"), "").unwrap();
    let failed = tree.failed();
    assert_eq!(failed.len(), 2);
    let again = plan.rerun_failed(&failed).unwrap();
    let (console, _) = run(again.as_ref(), &mut tree, Rerun::Failed);
    assert_eq!(tree.node(throws).state, State::Passed, "{console:#?}");
    assert_eq!(tree.node(compares).state, State::Failed);
    // The others were not run again and keep their results.
    assert_eq!(tree.node(adds).state, State::Passed);
    let counts = tree.counts();
    assert_eq!(
        (counts.passed, counts.failed, counts.ignored),
        (passed + 1, 1, 1),
        "{:#?}",
        rows(&tree)
    );
    std::fs::remove_file(dir.join("mended")).unwrap();

    // One test to debug: a row of the same type, narrowed to it.
    let runner = runner(kind.id()).unwrap();
    let debug = (runner.debug_one)(plan.source(), &tree.test_id(throws).unwrap()).unwrap();
    assert_eq!(debug.kind, kind.run_type());
    assert_eq!(debug.name, "throws");
}

/// The gutter's row for one test, and for a group.
fn from_the_gutter(kind: Kind) {
    let Some(fixture) = fixture() else { return };
    let _alone = alone(kind);
    let dir = fixture.root.join(folder(kind));
    let path = dir.join(file(kind));
    let runner = runner(kind.id()).unwrap();
    let imports: Vec<String> = match kind {
        Kind::Vitest => vec!["vitest".into(), "node:fs".into()],
        Kind::Node => vec!["node:test".into(), "node:assert".into()],
        _ => vec!["node:fs".into()],
    };
    let source = SourceFile {
        path: &path,
        root: &fixture.root,
        imports: &imports,
    };
    let title = crate::testing::SourceTitle::exact;
    let tests = [
        SourceTest {
            group: false,
            titles: vec![title("math"), title("adds")],
        },
        SourceTest {
            group: true,
            titles: vec![title("math"), title("nested")],
        },
        SourceTest {
            group: false,
            titles: vec![crate::testing::SourceTitle {
                text: "rows %i".into(),
                pattern: Some("rows .*".into()),
            }],
        },
    ];
    // Only the project's runner claims the file.
    for other in Kind::ALL {
        let claimed = (crate::testing::runner(other.id()).unwrap().claims_source)(&source);
        assert_eq!(claimed, (other == kind).then(|| dir.clone()), "{other:?}");
    }
    let made = (runner.from_source)(&source, &dir, &tests);
    assert_eq!(made.len(), 3);
    let expect: [&[&str]; 3] = [
        &["math > adds"],
        &["math > nested > throws"],
        &["rows 1", "rows 2"],
    ];
    for (config, want) in made.into_iter().zip(expect) {
        if want[0].starts_with("rows") && matches!(kind, Kind::Mocha | Kind::Node) {
            continue;
        }
        let mut config = config.unwrap();
        assert_eq!(config.kind, kind.run_type());
        config.environment = fixture.env.clone();
        let plan = plan_for(fixture, kind, &config, Some(&fixture.cache));
        let mut tree = TestTree::new(plan.dialect());
        let (console, _) = run(plan.as_ref(), &mut tree, Rerun::All);
        let mut ran: Vec<String> = tree
            .tests()
            .into_iter()
            .map(|id| tree.node(id).test.as_ref().unwrap().full_name.clone())
            .collect();
        ran.sort();
        let want: Vec<String> = want.iter().map(|n| n.replace(" > ", SEPARATOR)).collect();
        assert_eq!(ran, want, "{:?} {console:#?}", plan.command().args);
    }
}

/// Without a cache folder no reporter is written: the runner's own
/// output is read.
fn own_output(kind: Kind) {
    let Some(fixture) = fixture() else { return };
    let _alone = alone(kind);
    let config = row(fixture, kind);
    let plan = plan_for(fixture, kind, &config, None);
    assert!(!plan
        .command()
        .args
        .iter()
        .any(|a| a.contains("weep-") && a.contains("reporter")));
    let mut tree = TestTree::new(plan.dialect());
    let (console, code) = run(plan.as_ref(), &mut tree, Rerun::All);
    assert_ne!(code, Some(0));
    assert!(!tree.unreadable());
    let counts = tree.counts();
    // Mocha's stream leaves skipped tests out.
    let ignored = if kind == Kind::Mocha { 0 } else { 1 };
    assert_eq!(
        (counts.failed, counts.ignored),
        (2, ignored),
        "{console:#?}"
    );
    assert!(counts.passed >= 2);
    let throws = tree
        .tests()
        .into_iter()
        .find(|id| tree.node(*id).name == "throws")
        .unwrap();
    assert_eq!(tree.node(throws).state, State::Failed);
    let failure = tree.failure(throws).unwrap();
    assert!(failure.message.contains("boom"), "{failure:?}");
    // It has no other form to fall back to.
    assert!(plan.fallback(&tree).is_none());
    // Its failed tests rerun in the same form.
    let again = plan.rerun_failed(&tree.failed()).unwrap();
    assert!(!again
        .command()
        .args
        .iter()
        .any(|a| a.contains("weep-") && a.contains("reporter")));
}

macro_rules! real {
    ($name:ident, $kind:expr) => {
        mod $name {
            use super::*;

            #[test]
            fn a_file_runs_and_its_failed_tests_run_again() {
                whole_file($kind);
            }

            #[test]
            fn a_test_and_a_group_run_from_the_gutter() {
                from_the_gutter($kind);
            }

            #[test]
            fn the_runners_own_output_is_the_fallback() {
                own_output($kind);
            }
        }
    };
}

/// The file of the other module kind beside the project's own (an ES
/// module in Mocha's CommonJS project, a CommonJS file in Node's ES
/// module one) runs through the same reporter.
fn other_module_kind(kind: Kind, file: &str, test: &str) {
    let Some(fixture) = fixture() else { return };
    let mut config = row(fixture, kind);
    let path = fixture.root.join(folder(kind)).join(file);
    config.rest.insert(
        "file".into(),
        serde_json::Value::String(path.to_string_lossy().into_owned()),
    );
    let plan = plan_for(fixture, kind, &config, Some(&fixture.cache));
    let mut tree = TestTree::new(plan.dialect());
    let (console, code) = run(plan.as_ref(), &mut tree, Rerun::All);
    assert_eq!(code, Some(0), "{console:#?}");
    assert_eq!(
        rows(&tree),
        [format!("/{file} Passed"), format!("/{file}/{test} Passed")]
    );
}

#[test]
fn mocha_runs_an_es_module_file() {
    other_module_kind(Kind::Mocha, "test/esm.test.mjs", "is a module");
}

#[test]
fn nodes_runner_runs_a_commonjs_file() {
    other_module_kind(Kind::Node, "test/common.test.cjs", "is common");
}

real!(vitest, Kind::Vitest);
real!(jest, Kind::Jest);
real!(mocha, Kind::Mocha);
real!(node_test, Kind::Node);

#[test]
fn a_silent_reporter_falls_back_to_the_runners_own_output() {
    let Some(fixture) = fixture() else { return };
    let _alone = alone(Kind::Mocha);
    // A reporter that says nothing, as one a runner never calls.
    let cache = fixture.root.join("silent-cache");
    let dir = install_reporters(&cache).unwrap();
    let setup = Setup {
        reporters: Some(dir.clone()),
        scratch: dir.clone(),
    };
    std::fs::write(
        dir.join(Kind::Mocha.reporter()),
        "module.exports = function Silent() {}\n",
    )
    .unwrap();
    let config = row(fixture, Kind::Mocha);
    let source = config.command(&fixture.root, None).unwrap();
    let plan = WebPlan::new(Kind::Mocha, &source, &setup, Form::Reporter).unwrap();
    let mut tree = TestTree::new(plan.dialect());
    run(&plan, &mut tree, Rerun::All);
    assert!(tree.unreadable());
    assert_eq!(tree.counts().total(), 0);
    let (other, note) = plan.fallback(&tree).unwrap();
    assert!(note.contains("own report"));
    run(other.as_ref(), &mut tree, Rerun::All);
    assert!(!tree.unreadable());
    assert_eq!(tree.counts().failed, 2);
}

fn command(args: &[&str]) -> Command {
    Command {
        program: "node".into(),
        args: args.iter().map(|a| a.to_string()).collect(),
        cwd: PathBuf::from("/w"),
        env: Vec::new(),
        display: String::new(),
    }
}

#[test]
fn each_runner_takes_its_own_commands_and_no_watch() {
    let claims = |command: &Command| -> Vec<&str> {
        crate::testing::runners()
            .iter()
            .filter(|r| (r.is_test)(command))
            .map(|r| r.id)
            .collect()
    };
    let vitest = "/w/node_modules/vitest/vitest.mjs";
    assert_eq!(claims(&command(&[vitest, "--run"])), ["vitest"]);
    assert_eq!(claims(&command(&[vitest, "run", "a.test.ts"])), ["vitest"]);
    assert_eq!(
        claims(&command(&[
            "--inspect",
            "C:\\w\\node_modules\\vitest\\vitest.mjs"
        ])),
        ["vitest"]
    );
    assert!(claims(&command(&[vitest, "--watch"])).is_empty());
    assert!(claims(&command(&[vitest, "bench"])).is_empty());
    let jest = "node_modules/jest/bin/jest.js";
    assert_eq!(claims(&command(&[jest])), ["jest"]);
    assert!(claims(&command(&[jest, "--watchAll"])).is_empty());
    assert!(claims(&command(&[jest, "--listTests"])).is_empty());
    let mocha = "node_modules/mocha/bin/mocha.js";
    assert_eq!(claims(&command(&[mocha, "test"])), ["mocha"]);
    assert!(claims(&command(&[mocha, "-w"])).is_empty());
    assert_eq!(claims(&command(&["--test"])), ["node-test"]);
    assert_eq!(claims(&command(&["--test", "a.test.js"])), ["node-test"]);
    assert!(claims(&command(&["--test", "--watch"])).is_empty());
    // A program's own `--test` argument is not node's.
    assert!(claims(&command(&["main.js", "--test"])).is_empty());
    assert!(claims(&command(&["main.js"])).is_empty());
    // Another program is not node.
    let mut other = command(&[vitest]);
    other.program = "deno".into();
    assert!(claims(&other).is_empty());
    other.program = "C:\\Program Files\\nodejs\\node.exe".into();
    assert_eq!(claims(&other), ["vitest"]);
}

#[test]
fn a_rows_fields_are_fleets_and_a_missing_runner_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let app = root.join("app");
    std::fs::create_dir_all(app.join("node_modules/jest/bin")).unwrap();
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(app.join("package.json"), "{}").unwrap();
    std::fs::write(app.join("node_modules/jest/bin/jest.js"), "").unwrap();
    let row = |text: &str| -> RunConfig { serde_json::from_str(text).unwrap() };
    let jest = row(r#"{"type":"jest","name":"unit","file":"app/src/a.test.js",
            "testNames":["math","adds (fast)"],"nodeOptions":"--max-old-space-size=512",
            "jestOptions":["--ci"]}"#);
    let command = jest.command(root, None).unwrap();
    assert_eq!(command.program, "node");
    // The project's folder: the nearest `package.json` above the file.
    assert_eq!(command.cwd, app);
    // Joined as the row's command joins them: Windows keeps each part's
    // own separators.
    let entry = app.join("node_modules").join("jest").join("bin/jest.js");
    let file = root.join("app/src/a.test.js");
    assert_eq!(
        command.args,
        [
            "--max-old-space-size=512",
            entry.to_str().unwrap(),
            "--ci",
            "--testNamePattern=^math adds \\(fast\\)(?: |$)",
            "--runTestsByPath",
            file.to_str().unwrap(),
        ]
    );
    // Vitest is not installed there: said, with nothing fetched.
    let vitest = row(r#"{"type":"vitest","name":"all","file":"app/src/a.test.ts"}"#);
    let error = vitest.command(root, None).unwrap_err();
    assert!(
        error.contains("'all': vitest is not installed in"),
        "{error}"
    );
    // A `node` row is a test run only with `--test`.
    let node = row(
        r#"{"type":"node","name":"n","file":"$PROJECT_DIR$/app/src/a.test.js",
            "nodeOptions":["--test"],"appOptions":"one 'two words'","workingDir":"app/src"}"#,
    );
    let command = node.command(root, None).unwrap();
    // The variable is put into the text as it stands.
    let file = format!("{}/app/src/a.test.js", root.display());
    assert_eq!(command.args, ["--test", &file, "one", "two words"]);
    assert_eq!(command.cwd, app.join("src"));
    assert!((NODE_TEST.is_test)(&command));
    let plain =
        row(r#"{"type":"node","name":"n","file":"app/main.js","nodeExecutablePath":"/opt/node"}"#);
    let command = plain.command(root, None).unwrap();
    assert_eq!(command.program, "/opt/node");
    assert!(!(NODE_TEST.is_test)(&command));
}

/// A group's run icon runs its own tests and not a sibling's whose title
/// goes on from its own (`parse` beside `parse errors`): Vitest 3 and later
/// by their ` > ` alone, the runners that join with a space by a
/// look-ahead.
#[test]
fn a_groups_pattern_takes_no_longer_siblings_tests() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.test.ts");
    let imports = vec!["vitest".to_string()];
    let source = SourceFile {
        path: &path,
        root: dir.path(),
        imports: &imports,
    };
    let title = crate::testing::SourceTitle::exact;
    let tests = [
        SourceTest {
            group: true,
            titles: vec![title("parse")],
        },
        SourceTest {
            group: true,
            titles: vec![title("parse errors")],
        },
        SourceTest {
            group: false,
            titles: vec![title("parse errors"), title("x")],
        },
    ];
    let options = |kind: Kind| -> Vec<String> {
        let made = (runner(kind.id()).unwrap().from_source)(&source, dir.path(), &tests);
        made.into_iter()
            .map(|c| {
                let c = c.unwrap();
                let flag = &words(&c, kind.options_key())[0];
                flag.split_once('=').unwrap().1.to_string()
            })
            .collect()
    };
    // No Vitest installed: either joint, the sibling kept out.
    let unknown = options(Kind::Vitest);
    assert_eq!(unknown[0], "^ ?parse(?: > | )(?!(?:errors)(?:(?: > | )|$))");
    assert_eq!(unknown[1], "^ ?parse errors(?: > | )");
    let jest = options(Kind::Jest);
    assert_eq!(jest[0], "^parse (?!(?:errors)(?: |$))");
    // Vitest 3: ` > ` alone needs no look-ahead.
    let vitest = dir.path().join("node_modules/vitest");
    std::fs::create_dir_all(&vitest).unwrap();
    std::fs::write(
        vitest.join("package.json"),
        r#"{"name":"vitest","version":"3.2.4"}"#,
    )
    .unwrap();
    let three = options(Kind::Vitest);
    assert_eq!(three[0], "^parse > ");
    assert_eq!(three[2], "^parse errors > x$");
    std::fs::write(
        vitest.join("package.json"),
        r#"{"name":"vitest","version":"2.1.9"}"#,
    )
    .unwrap();
    assert_eq!(options(Kind::Vitest), unknown);
    // The patterns as JavaScript reads them, where node is at hand (it
    // runs nothing but the expressions).
    if !has("node") {
        eprintln!("skipped: no node on PATH to read the patterns");
        return;
    }
    let check = |pattern: &str, name: &str| -> bool {
        let out = std::process::Command::new("node")
            .args([
                "-e",
                "process.stdout.write(String(new RegExp(process.argv[1]).test(process.argv[2])))",
                pattern,
                name,
            ])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout) == "true"
    };
    for (pattern, name, want) in [
        (&unknown[0], " parse errors x", false),
        (&unknown[0], " parse y", true),
        (&unknown[0], "parse > y", true),
        (&jest[0], "parse errors x", false),
        (&jest[0], "parse y", true),
        (&three[0], "parse errors > x", false),
        (&three[0], "parse > y", true),
    ] {
        assert_eq!(check(pattern, name), want, "{pattern} on {name:?}");
    }
}

#[test]
fn patterns_are_anchored_and_escaped() {
    let parts = |names: &[&str]| -> Vec<String> { names.iter().map(|n| escape(n)).collect() };
    assert_eq!(
        pattern(
            Kind::Vitest.style(),
            &parts(&["util", "adds 1+1"]),
            End::Test
        ),
        "^ ?util(?: > | )adds 1\\+1$"
    );
    assert_eq!(
        pattern(Kind::Vitest.style(), &parts(&["util"]), End::Group),
        "^ ?util(?: > | )"
    );
    assert_eq!(
        pattern(Kind::Jest.style(), &parts(&["a", "b"]), End::Test),
        "^a b$"
    );
    assert_eq!(
        pattern(Kind::Mocha.style(), &parts(&["a"]), End::Group),
        "^a "
    );
    let sep = SEPARATOR;
    assert_eq!(
        pattern_of_tests(Kind::Node.style(), &[&format!("a{sep}b"), "c (d)"]),
        "^(?:a b|c \\(d\\))$"
    );
    assert_eq!(split_words("a  'b c' \"d\" ''"), ["a", "b c", "d", ""]);
    // The failed tests' pattern takes the place of the run's own.
    let setup = Setup {
        reporters: None,
        scratch: PathBuf::from("/tmp"),
    };
    let source = command(&[
        "node_modules/mocha/bin/mocha.js",
        "--grep",
        "old",
        "-R",
        "dot",
        "test/a.js",
    ]);
    let plan = WebPlan::new(Kind::Mocha, &source, &setup, Form::Reporter).unwrap();
    // No reporter to pass: the runner's own stream, in place of the row's.
    assert_eq!(plan.form, Form::Own);
    assert_eq!(
        plan.command().args,
        [
            "node_modules/mocha/bin/mocha.js",
            "--reporter=json-stream",
            "--grep",
            "old",
            "test/a.js"
        ]
    );
    let failed = [TestId {
        suite: Suite::named("test/a.js"),
        name: format!("math{sep}adds"),
    }];
    let again = plan.rerun_failed(&failed).unwrap();
    assert_eq!(
        again.source().args,
        [
            "node_modules/mocha/bin/mocha.js",
            "--grep=^math adds$",
            "-R",
            "dot",
            "test/a.js"
        ]
    );
}

#[test]
fn the_runner_is_read_from_the_projects_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("package.json", r#"{"devDependencies":{"mocha":"^11"}}"#);
    write(
        "a/package.json",
        r#"{"devDependencies":{"jest":"^30","vitest":"^3"}}"#,
    );
    write(
        "b/package.json",
        r#"{"jest":{"testEnvironment":"node"},"dependencies":{"vitest":"1"}}"#,
    );
    write("c/package.json", r#"{"name":"c"}"#);
    write("c/vitest.config.mts", "");
    write("d/package.json", r#"{"name":"d"}"#);
    write("e/.mocharc.yml", "");
    write("e/package.json", r#"{"devDependencies":{"jest":"1"}}"#);
    let of = |file: &str, imports: &[&str]| {
        let imports: Vec<String> = imports.iter().map(|i| i.to_string()).collect();
        detect(&root.join(file), root, &imports)
    };
    // The nearest folder that says: a dependency, the first of several.
    assert_eq!(of("a/src/x.test.ts", &[]), Some(Kind::Vitest));
    // A key of the manifest before its dependencies.
    assert_eq!(of("b/x.test.js", &[]), Some(Kind::Jest));
    // A configuration file.
    assert_eq!(of("c/deep/er/x.test.ts", &[]), Some(Kind::Vitest));
    assert_eq!(of("e/x.test.js", &[]), Some(Kind::Mocha));
    // A project that says nothing: the workspace's own.
    assert_eq!(of("d/x.test.js", &[]), Some(Kind::Mocha));
    // What the file imports wins.
    assert_eq!(
        of("a/x.test.mjs", &["node:assert", "node:test"]),
        Some(Kind::Node)
    );
    assert_eq!(of("d/x.test.js", &["@jest/globals"]), Some(Kind::Jest));
    assert_eq!(
        project_dir(&root.join("c/deep/er/x.test.ts"), root),
        root.join("c")
    );
    assert_eq!(project_dir(&root.join("lone/x.js"), root), root);
    // Nothing above the workspace's root is read.
    let inner = root.join("c");
    assert_eq!(
        detect(&inner.join("x.test.ts"), &inner, &[]),
        Some(Kind::Vitest)
    );
    let bare = root.join("d");
    assert_eq!(detect(&bare.join("x.test.ts"), &bare, &[]), None);
    assert_eq!(detect::of_manifest("not json"), None);
}

#[test]
fn the_reporters_are_written_once_and_whole() {
    let dir = tempfile::tempdir().unwrap();
    let folder = install_reporters(dir.path()).unwrap();
    assert_eq!(folder, dir.path().join("test-reporters"));
    for (name, text) in REPORTERS {
        assert_eq!(std::fs::read_to_string(folder.join(name)).unwrap(), text);
        // WEEP's own: each says so, and none is a runner's file.
        assert!(text.contains("WEEP's reporter for"));
    }
    // An older copy is replaced, a right one left alone.
    std::fs::write(folder.join(REPORTERS[0].0), "old").unwrap();
    install_reporters(dir.path()).unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.join(REPORTERS[0].0)).unwrap(),
        REPORTERS[0].1
    );
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), REPORTERS.len());
    assert_eq!(file_url(Path::new("/a b/r.mjs")), "file:///a%20b/r.mjs");
    assert_eq!(file_url(Path::new("C:\\a\\r.mjs")), "file:///C:/a/r.mjs");
}
