//! Coverage measured by a test runner itself, not by a build tool's own
//! command (the web pack: Vitest, Jest, Mocha under c8 or nyc, Node's
//! own runner): the [`Coverer`] of `package.json`'s build tool
//! ([`crate::NPM`]), so the common Coverage tool reaches a web project as
//! it reaches cargo's. The run is the project's own runner with its
//! coverage flags and lcov asked for (`weep_run::testing::web::covered`),
//! and the report goes through the reader WEEP has
//! ([`coverage::parse_lcov`]) into the common shape ([`Coverage`]).
//!
//! A coverage package the project lacks (`@vitest/coverage-v8`, `c8`)
//! is an error with the runner's own words. Nothing is installed and
//! nothing offered, as the IDEs do.

use serde_json::Value;
use std::path::{Path, PathBuf};
use weep_cargo::build::{Coverage, Coverer};
use weep_cargo::{coverage, project};
use weep_run::testing::web;
use weep_run::RunConfig;

/// The coverer of the runners in `weep_run::testing::web`.
pub const COVERER: Coverer = Coverer {
    args: row_args,
    all: ("the project's tests", &[]),
    run: cover,
};

/// A test row (`vitest`, `jest`, `mocha`, a `node` row with `--test`)
/// passed on whole, as one argument of JSON: the run needs its file and
/// options, not a list of flags.
fn row_args(row: &Value) -> Option<Vec<String>> {
    let config: RunConfig = serde_json::from_value(row.clone()).ok()?;
    if !web::is_row(&config.kind)
        || (config.kind == "node" && !weep_run::node::passes_test(&config))
    {
        return None;
    }
    Some(vec![row.to_string()])
}

/// A folder no other run has, under the system's temporary one.
fn scratch() -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    std::env::temp_dir().join(format!(
        "weep-coverage-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

/// The last lines a run printed that say something: what a failed run
/// is told by.
fn last_words(stdout: &[u8], stderr: &[u8]) -> String {
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(stdout),
        String::from_utf8_lossy(stderr)
    );
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    let from = lines.len().saturating_sub(12);
    lines[from..].join("\n")
}

/// Runs the row `args` holds (else every test of the project at `root`)
/// under coverage. Blocking.
fn cover(root: &Path, _output: Option<&Path>, args: &[String]) -> Result<Coverage, String> {
    let config = match args.first() {
        Some(row) => serde_json::from_str::<RunConfig>(row).map_err(|e| e.to_string())?,
        None => web::whole_project(root, root)
            .ok_or_else(|| format!("No test runner is named in {}", root.display()))?,
    };
    let source = config.command(root, None)?;
    let out = scratch();
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let result = run(&source, &out);
    let _ = std::fs::remove_dir_all(&out);
    result
}

fn run(source: &weep_run::Command, out: &Path) -> Result<Coverage, String> {
    let covered = web::covered(source, out)?;
    let command = &covered.command;
    let mut process = weep_toolchain::command(&command.program, &command.args, &command.cwd);
    process
        .current_dir(&command.cwd)
        .envs(command.env.iter().map(|(k, v)| (k, v)))
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        process.creation_flags(0x0800_0000);
    }
    let output = process
        .output()
        .map_err(|e| format!("{}: {e}", command.program))?;
    let said = last_words(&output.stdout, &output.stderr);
    let Ok(text) = std::fs::read_to_string(&covered.lcov) else {
        // No report: the runner's own words say why (a coverage package
        // that is not installed, a project that does not load).
        return Err(match said.is_empty() {
            true => format!("{} wrote no coverage report", covered.through),
            false => said,
        });
    };
    let mut report = coverage::parse_lcov(&text);
    // The runners write paths against the folder they ran in.
    for file in &mut report.files {
        if file.path.is_relative() {
            file.path = command.cwd.join(&file.path);
        }
    }
    Ok(Coverage {
        files: project::file_hits(&report),
        through: covered.through,
        tests_failed: (!output.status.success()).then_some(said),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::sync::OnceLock;

    #[test]
    fn only_test_rows_are_covered() {
        let row = json!({"type": "vitest", "name": "unit", "file": "a.test.ts"});
        assert_eq!((COVERER.args)(&row), Some(vec![row.to_string()]));
        let node = json!({"type": "node", "name": "t", "nodeOptions": ["--test"]});
        assert!((COVERER.args)(&node).is_some());
        assert_eq!(
            (COVERER.args)(&json!({"type": "node", "file": "main.js"})),
            None
        );
        assert_eq!(
            (COVERER.args)(&json!({"type": "cargo", "cargoArgs": ["test"]})),
            None
        );
        assert_eq!(
            (COVERER.args)(&json!({"type": "command", "program": "x"})),
            None
        );
    }

    #[test]
    fn a_missing_coverage_tool_is_said_and_nothing_is_installed() {
        // Mocha with neither c8 nor nyc beside it.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("node_modules/mocha/bin")).unwrap();
        std::fs::write(root.join("node_modules/mocha/bin/mocha.js"), "").unwrap();
        std::fs::write(
            root.join("package.json"),
            r#"{"devDependencies":{"mocha":"*"}}"#,
        )
        .unwrap();
        let error = (COVERER.run)(root, None, &[]).unwrap_err();
        assert!(error.contains("needs c8 or nyc"), "{error}");
        assert!(!root.join("node_modules/c8").exists());
        // A project that names no runner.
        let bare = tempfile::tempdir().unwrap();
        let error = (COVERER.run)(bare.path(), None, &[]).unwrap_err();
        assert!(error.starts_with("No test runner is named in"), "{error}");
    }

    /// A scratch project with the real runners, installed once a test
    /// process (see `weep-run`'s `testing/web/tests.rs`): `Err` says why
    /// the tests are skipped. `WEEP_TEST_NODE_MODULES` names a
    /// `node_modules` that has `vitest`, `@vitest/coverage-v8`, `jest`,
    /// `mocha` and `c8`.
    struct Fixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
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

    const PACKAGES: [&str; 5] = ["vitest", "@vitest/coverage-v8", "jest", "mocha", "c8"];

    fn make_fixture() -> Result<Fixture, String> {
        if !has("node") {
            return Err("node is not on PATH".into());
        }
        let error = |e: std::io::Error| e.to_string();
        let dir = tempfile::tempdir().map_err(error)?;
        let base = dir.path().canonicalize().map_err(error)?;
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
        .chain([(
            "npm_config_update_notifier".to_string(),
            "false".to_string(),
        )])
        .collect();
        std::fs::create_dir_all(&home).map_err(error)?;
        std::fs::create_dir_all(&root).map_err(error)?;
        std::fs::write(root.join("package.json"), r#"{"private":true}"#).map_err(error)?;
        match std::env::var_os("WEEP_TEST_NODE_MODULES") {
            Some(modules) => {
                let modules = PathBuf::from(modules);
                if let Some(missing) = PACKAGES.iter().find(|p| !modules.join(p).is_dir()) {
                    return Err(format!("no {missing} in {}", modules.display()));
                }
                #[cfg(unix)]
                std::os::unix::fs::symlink(&modules, root.join("node_modules")).map_err(error)?;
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
                    .args(PACKAGES)
                    .current_dir(&root)
                    .envs(&env)
                    .stdin(std::process::Stdio::null())
                    .output()
                    .map_err(error)?;
                if !output.status.success() {
                    let said = String::from_utf8_lossy(&output.stderr);
                    let last = said.lines().last().unwrap_or_default();
                    return Err(format!("npm install failed (no network?): {last}"));
                }
            }
        }
        // One project a runner: a module with a branch one test takes and
        // a function none calls.
        let module = "export function sign(n) {\n  if (n < 0) {\n    return -1\n  }\n  return 1\n}\n\nexport function unused() {\n  return 0\n}\n";
        let common = "function sign(n) {\n  if (n < 0) {\n    return -1\n  }\n  return 1\n}\n\nfunction unused() {\n  return 0\n}\n\nmodule.exports = { sign, unused }\n";
        let projects: [(&str, &str, &str, &str, &str, &str); 4] = [
            (
                "vt",
                r#"{"private":true,"type":"module","devDependencies":{"vitest":"*"}}"#,
                "sign.js",
                module,
                "sign.test.js",
                "import { test, expect } from 'vitest'\nimport { sign } from './sign.js'\n\ntest('positive', () => {\n  expect(sign(2)).toBe(1)\n})\n",
            ),
            (
                "jt",
                r#"{"private":true,"devDependencies":{"jest":"*"},"jest":{"testEnvironment":"node"}}"#,
                "sign.js",
                common,
                "sign.test.js",
                "const { sign } = require('./sign.js')\n\ntest('positive', () => {\n  expect(sign(2)).toBe(1)\n})\n",
            ),
            (
                "mo",
                r#"{"private":true,"devDependencies":{"mocha":"*"},"mocha":{"spec":"*.test.js"}}"#,
                "sign.js",
                common,
                "sign.test.js",
                "const assert = require('node:assert')\nconst { sign } = require('./sign.js')\n\nit('positive', () => {\n  assert.strictEqual(sign(2), 1)\n})\n",
            ),
            (
                "nt",
                r#"{"private":true,"type":"module"}"#,
                "sign.js",
                module,
                "sign.test.js",
                "import { test } from 'node:test'\nimport assert from 'node:assert'\nimport { sign } from './sign.js'\n\ntest('positive', () => {\n  assert.strictEqual(sign(2), 1)\n})\n",
            ),
        ];
        for (folder, manifest, source, text, test, test_text) in projects {
            let dir = root.join(folder);
            std::fs::create_dir_all(&dir).map_err(error)?;
            std::fs::write(dir.join("package.json"), manifest).map_err(error)?;
            std::fs::write(dir.join(source), text).map_err(error)?;
            std::fs::write(dir.join(test), test_text).map_err(error)?;
        }
        Ok(Fixture {
            _dir: dir,
            root,
            env,
        })
    }

    /// The hits of `sign.js`'s lines (0-based) in a run of `row`.
    fn hits(
        fixture: &Fixture,
        folder: &str,
        row: Value,
    ) -> Result<(Coverage, Vec<(usize, u64)>), String> {
        let mut row = row;
        row["environment"] = json!(fixture.env);
        row["name"] = json!("cover");
        let args = (COVERER.args)(&row).expect("a test row");
        let coverage = (COVERER.run)(&fixture.root, None, &args)?;
        let file = fixture.root.join(folder).join("sign.js");
        let lines = coverage
            .files
            .iter()
            .find(|f| f.path == file)
            .map(|f| f.lines.iter().map(|l| (l.line, l.hits)).collect())
            .unwrap_or_default();
        Ok((coverage, lines))
    }

    fn covers(folder: &str, kind: &str, through: &str) {
        let Some(fixture) = fixture() else { return };
        let file = format!("{folder}/sign.test.js");
        let mut row = json!({"type": kind, "file": file});
        if kind == "node" {
            row["nodeOptions"] = json!(["--test"]);
        }
        let (coverage, lines) = hits(fixture, folder, row).unwrap();
        assert_eq!(coverage.through, through);
        assert_eq!(coverage.tests_failed, None);
        let of = |line: usize| {
            lines
                .iter()
                .find(|(l, _)| *l == line)
                .map(|(_, hits)| *hits)
        };
        // `return 1` ran, `return -1` and the unused function did not.
        assert!(of(4).is_some_and(|hits| hits > 0), "{lines:?}");
        assert_eq!(of(2), Some(0), "{lines:?}");
        assert_eq!(of(8), Some(0), "{lines:?}");
    }

    #[test]
    fn vitest_covers_through_the_projects_provider() {
        covers("vt", "vitest", "vitest --coverage");
    }

    #[test]
    fn jest_covers() {
        covers("jt", "jest", "jest --coverage");
    }

    #[test]
    fn mocha_covers_under_c8() {
        covers("mo", "mocha", "c8 mocha");
    }

    #[test]
    fn nodes_runner_covers() {
        covers("nt", "node", "node --experimental-test-coverage");
    }

    #[test]
    fn a_missing_coverage_package_fails_with_the_runners_words() {
        let Some(fixture) = fixture() else { return };
        // The istanbul provider is not installed.
        let row = json!({
            "type": "vitest",
            "file": "vt/sign.test.js",
            "vitestOptions": ["--coverage.provider=istanbul"],
        });
        let error = hits(fixture, "vt", row).unwrap_err();
        assert!(error.contains("@vitest/coverage-istanbul"), "{error}");
        assert!(!fixture
            .root
            .join("node_modules/@vitest/coverage-istanbul")
            .exists());
    }

    #[test]
    fn the_whole_project_is_the_row_of_the_runner_its_files_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("package.json"),
            r#"{"devDependencies":{"jest":"1"}}"#,
        )
        .unwrap();
        let row = web::whole_project(root, root).unwrap();
        assert_eq!(row.kind, "jest");
        assert_eq!(row.working_dir.as_deref(), root.to_str());
        // No file: the runner finds its tests itself.
        assert!(row.rest.get("file").is_none());
        let args = (COVERER.args)(&serde_json::to_value(&row).unwrap());
        assert!(args.is_some());
    }
}
