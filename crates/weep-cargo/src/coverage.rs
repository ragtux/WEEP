//! Coverage of a test run: the commands, the tools they need, and lcov as
//! per-line hits with per-file and total percentages.
//!
//! Two routes, both on LLVM's source-based coverage:
//! - `cargo llvm-cov --ignore-run-fail --lcov --output-path <file> [args]`, when the
//!   `cargo-llvm-cov` subcommand is installed. It finds `llvm-cov` and
//!   `llvm-profdata` through `LLVM_COV` and `LLVM_PROFDATA` (set here from
//!   the tools found) or rustup's `llvm-tools` component.
//! - The bare route: `cargo test` with `RUSTFLAGS=-C instrument-coverage`
//!   and `LLVM_PROFILE_FILE` into a directory of its own (and a target
//!   directory of its own, so the normal build is left alone), then
//!   `llvm-profdata merge -sparse`, then `llvm-cov export --format=lcov`
//!   over the test executables the build lists.
//!
//! Either needs an `llvm-cov` and `llvm-profdata` of the LLVM rustc was
//! built with (the profile format changes between major versions), found
//! through those variables, the toolchain's `llvm-tools`, or `PATH`.
//! Doctests are not covered (that needs a nightly rustdoc). Branch
//! coverage needs nightly too (`cargo llvm-cov --branch`); lcov's branch
//! records are read when present.

use crate::command::{find_on_path, is_executable, CargoCommand};
use crate::messages::{parse_line, Message};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Why coverage cannot run, as the app shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoverageError {
    /// `rustc -vV` failed or named no LLVM version.
    NoRustc(String),
    /// `llvm-cov` or `llvm-profdata` was found nowhere; `looked` names
    /// where.
    MissingTool {
        tool: &'static str,
        looked: Vec<String>,
    },
    /// Its LLVM major version is not rustc's.
    VersionMismatch {
        tool: &'static str,
        path: PathBuf,
        tool_llvm: String,
        rustc_llvm: String,
    },
    /// A step failed.
    Failed { step: String, detail: String },
    /// The tests left no profile (none ran, or none was instrumented).
    NoProfiles(PathBuf),
}

impl std::fmt::Display for CoverageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CoverageError::NoRustc(e) => write!(f, "Cannot ask rustc for its LLVM version: {e}"),
            CoverageError::MissingTool { tool, looked } => write!(
                f,
                "{tool} was not found (looked in {}). Install rustup's llvm-tools component, \
                 or set {} to an {tool} of rustc's LLVM",
                looked.join(", "),
                env_var(tool)
            ),
            CoverageError::VersionMismatch {
                tool,
                path,
                tool_llvm,
                rustc_llvm,
            } => write!(
                f,
                "{} is LLVM {tool_llvm} but rustc uses LLVM {rustc_llvm}: set {} to an {tool} \
                 of LLVM {}",
                path.display(),
                env_var(tool),
                major(rustc_llvm)
            ),
            CoverageError::Failed { step, detail } => write!(f, "{step} failed: {detail}"),
            CoverageError::NoProfiles(dir) => {
                write!(
                    f,
                    "The tests wrote no coverage profile in {}",
                    dir.display()
                )
            }
        }
    }
}

fn env_var(tool: &str) -> &'static str {
    if tool == "llvm-cov" {
        "LLVM_COV"
    } else {
        "LLVM_PROFDATA"
    }
}

fn major(version: &str) -> &str {
    version.split('.').next().unwrap_or(version)
}

/// An LLVM tool found, with its version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    pub path: PathBuf,
    pub llvm_version: String,
}

/// What was found on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tools {
    /// rustc's `LLVM version`.
    pub rustc_llvm: Result<String, CoverageError>,
    pub llvm_cov: Result<Tool, CoverageError>,
    pub llvm_profdata: Result<Tool, CoverageError>,
    /// The `cargo-llvm-cov` executable, when installed.
    pub cargo_llvm_cov: Option<PathBuf>,
}

/// Where to look: the parts of the environment detection reads.
#[derive(Clone, Debug, Default)]
pub struct Lookup {
    pub path: Option<OsString>,
    pub llvm_cov: Option<OsString>,
    pub llvm_profdata: Option<OsString>,
    pub cargo_home: Option<PathBuf>,
    pub rustc: PathBuf,
}

impl Lookup {
    /// This process's environment.
    pub fn from_env() -> Lookup {
        let cargo_home = std::env::var_os("CARGO_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".cargo")));
        Lookup {
            path: std::env::var_os("PATH"),
            llvm_cov: std::env::var_os("LLVM_COV"),
            llvm_profdata: std::env::var_os("LLVM_PROFDATA"),
            cargo_home,
            rustc: std::env::var_os("RUSTC")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("rustc")),
        }
    }
}

impl Lookup {
    /// This process's environment as a process in `dir` gets it under the
    /// toolchain chosen for the folder (M10): its `rustc`, its `PATH`.
    pub fn for_dir(dir: &Path) -> Lookup {
        let mut lookup = Lookup::from_env();
        let resolved = weep_toolchain::resolve(Path::new("rustc"), &[] as &[&str], dir);
        if !resolved.applied.is_empty() {
            lookup.rustc = resolved.program;
            if let Some((_, path)) = resolved.env.iter().find(|(k, _)| k == "PATH") {
                lookup.path = Some(path.clone());
            }
            if let Some((_, rustc)) = resolved.env.iter().find(|(k, _)| k == "RUSTC") {
                lookup.rustc = PathBuf::from(rustc);
            }
        }
        lookup
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// The `LLVM version` line's value in `rustc -vV` or `llvm-cov --version`.
fn llvm_version(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let l = l.trim();
        let rest = l
            .strip_prefix("LLVM version:")
            .or_else(|| l.strip_prefix("LLVM version"))?;
        Some(rest.trim().to_string())
    })
}

fn tool_version(path: &Path) -> Option<String> {
    let cmd = CargoCommand {
        program: path.to_path_buf(),
        args: vec!["--version".into()],
        cwd: std::env::temp_dir(),
        env: Vec::new(),
    };
    let out = cmd.output().ok()?;
    llvm_version(&out.stdout).or_else(|| llvm_version(&out.stderr))
}

/// Finds the tools (runs `rustc -vV`, `rustc --print sysroot` and each
/// tool's `--version`: call it off the UI thread, through [`crate::Job`]).
pub fn detect(lookup: &Lookup) -> Tools {
    let rustc = |args: &[&str]| -> Result<String, String> {
        let cmd = CargoCommand {
            program: lookup.rustc.clone(),
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: std::env::temp_dir(),
            env: Vec::new(),
        };
        let out = cmd.output()?;
        if out.success {
            Ok(out.stdout)
        } else {
            Err(out.failure())
        }
    };
    let vv = rustc(&["-vV"]);
    let rustc_llvm = match &vv {
        Ok(text) => llvm_version(text)
            .ok_or_else(|| CoverageError::NoRustc("no LLVM version in rustc -vV".into())),
        Err(e) => Err(CoverageError::NoRustc(e.clone())),
    };
    let host = vv
        .as_ref()
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("host: ")))
        .map(str::to_string);
    let sysroot = rustc(&["--print", "sysroot"])
        .ok()
        .map(|s| PathBuf::from(s.trim()));
    // rustup's llvm-tools component.
    let tools_dir = match (&sysroot, &host) {
        (Some(root), Some(host)) => Some(root.join("lib/rustlib").join(host).join("bin")),
        _ => None,
    };
    let find = |tool: &'static str, var: &Option<OsString>| -> Result<Tool, CoverageError> {
        let mut looked = Vec::new();
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(v) = var {
            looked.push(env_var(tool).to_string());
            candidates.push(PathBuf::from(v));
        }
        if let Some(dir) = &tools_dir {
            looked.push("the toolchain's llvm-tools".into());
            let exe = if cfg!(windows) {
                format!("{tool}.exe")
            } else {
                tool.to_string()
            };
            candidates.push(dir.join(exe));
        }
        looked.push("PATH".into());
        if let Some(p) = find_on_path(tool, lookup.path.as_deref()) {
            candidates.push(p);
        }
        // A versioned name on PATH (`llvm-cov-21`, as Debian installs them).
        if let Ok(v) = &rustc_llvm {
            let versioned = format!("{tool}-{}", major(v));
            if let Some(p) = find_on_path(&versioned, lookup.path.as_deref()) {
                candidates.push(p);
            }
        }
        let mut mismatch = None;
        for path in candidates.into_iter().filter(|p| is_executable(p)) {
            let Some(version) = tool_version(&path) else {
                continue;
            };
            match &rustc_llvm {
                Ok(r) if major(r) != major(&version) => {
                    mismatch.get_or_insert(CoverageError::VersionMismatch {
                        tool,
                        path,
                        tool_llvm: version,
                        rustc_llvm: r.clone(),
                    });
                }
                _ => {
                    return Ok(Tool {
                        path,
                        llvm_version: version,
                    })
                }
            }
        }
        Err(mismatch.unwrap_or(CoverageError::MissingTool { tool, looked }))
    };
    let llvm_cov = find("llvm-cov", &lookup.llvm_cov);
    let llvm_profdata = find("llvm-profdata", &lookup.llvm_profdata);
    let cargo_llvm_cov = find_on_path("cargo-llvm-cov", lookup.path.as_deref()).or_else(|| {
        let bin = lookup.cargo_home.as_ref()?.join("bin");
        find_on_path("cargo-llvm-cov", Some(bin.as_os_str()))
    });
    Tools {
        rustc_llvm,
        llvm_cov,
        llvm_profdata,
        cargo_llvm_cov,
    }
}

/// How a coverage run goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    CargoLlvmCov,
    Bare,
}

impl Tools {
    /// The route available (`cargo llvm-cov` first), or what is missing.
    pub fn route(&self) -> Result<Route, CoverageError> {
        self.rustc_llvm.clone()?;
        self.llvm_cov.clone()?;
        self.llvm_profdata.clone()?;
        Ok(if self.cargo_llvm_cov.is_some() {
            Route::CargoLlvmCov
        } else {
            Route::Bare
        })
    }

    fn llvm_env(&self) -> Vec<(String, String)> {
        let mut env = Vec::new();
        if let Ok(t) = &self.llvm_cov {
            env.push(("LLVM_COV".into(), t.path.display().to_string()));
        }
        if let Ok(t) = &self.llvm_profdata {
            env.push(("LLVM_PROFDATA".into(), t.path.display().to_string()));
        }
        env
    }

    /// `cargo llvm-cov --ignore-run-fail --lcov --output-path <lcov> <args>` in `root`, the
    /// tools passed through `LLVM_COV` and `LLVM_PROFDATA`. `args` select
    /// what is tested (`--workspace`, `--package x`, features, `-- filter`).
    pub fn cargo_llvm_cov(&self, root: &Path, lcov: &Path, args: &[String]) -> CargoCommand {
        // `--ignore-run-fail`: a failed test still leaves its report, and
        // cargo-llvm-cov then exits with 0, cargo's words on stderr.
        let mut cmd = CargoCommand::cargo(
            root,
            &["llvm-cov", "--ignore-run-fail", "--lcov", "--output-path"],
        )
        .arg(lcov.display().to_string())
        .args(args.iter().cloned());
        cmd.env.extend(self.llvm_env());
        cmd
    }
}

/// The bare route's steps for one run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarePlan {
    pub root: PathBuf,
    /// The instrumented build's own target directory.
    pub target_dir: PathBuf,
    /// Where the tests write their `.profraw` files.
    pub profiles: PathBuf,
    /// `cargo test` arguments after `test` (selection, features, `-- filter`).
    pub args: Vec<String>,
    pub llvm_cov: PathBuf,
    pub llvm_profdata: PathBuf,
    /// `RUSTFLAGS` to keep (the environment's), the coverage flag added.
    pub rustflags: Option<String>,
}

/// Source files left out of a report: the standard library's and the
/// registry's.
pub const IGNORE_FILENAMES: &str =
    r"(/|\\)(\.cargo(/|\\)(registry|git)|rustc(/|\\)[0-9a-f]{40})(/|\\)";

impl BarePlan {
    /// The plan for `cargo test <args>` in `root`, building into
    /// `<target_directory>/weep-coverage`.
    pub fn new(
        root: &Path,
        target_directory: &Path,
        tools: &Tools,
        args: &[String],
    ) -> Result<BarePlan, CoverageError> {
        let llvm_cov = tools.llvm_cov.clone()?.path;
        let llvm_profdata = tools.llvm_profdata.clone()?.path;
        let target_dir = target_directory.join("weep-coverage");
        Ok(BarePlan {
            root: root.to_path_buf(),
            profiles: target_dir.join("profraw"),
            target_dir,
            args: args.to_vec(),
            llvm_cov,
            llvm_profdata,
            rustflags: std::env::var("RUSTFLAGS").ok().filter(|s| !s.is_empty()),
        })
    }

    fn env(&self) -> Vec<(String, String)> {
        let flags = match &self.rustflags {
            Some(f) => format!("{f} -C instrument-coverage"),
            None => "-C instrument-coverage".into(),
        };
        vec![
            ("RUSTFLAGS".into(), flags),
            (
                "CARGO_TARGET_DIR".into(),
                self.target_dir.display().to_string(),
            ),
            (
                "LLVM_PROFILE_FILE".into(),
                self.profiles
                    .join("weep-%p-%m.profraw")
                    .display()
                    .to_string(),
            ),
        ]
    }

    /// The test run, whose output the run tool shows. Clear the profiles
    /// first ([`BarePlan::clear_profiles`]).
    pub fn test_command(&self) -> CargoCommand {
        let mut cmd = CargoCommand::cargo(&self.root, &["test"]).args(self.args.iter().cloned());
        cmd.env = self.env();
        cmd
    }

    /// The same build again, without running, for its executables
    /// (`--message-format=json`; fresh after [`BarePlan::test_command`]).
    pub fn objects_command(&self) -> CargoCommand {
        // A test filter after `--` has no place in a build.
        let (before, _) = split_at_dashes(&self.args);
        let mut cmd = CargoCommand::cargo(&self.root, &["test", "--no-run"])
            .args(before.iter().cloned())
            .arg("--message-format=json");
        cmd.env = self.env();
        cmd
    }

    /// Deletes the profiles of an earlier run and makes the directory.
    pub fn clear_profiles(&self) -> std::io::Result<()> {
        if self.profiles.is_dir() {
            for entry in std::fs::read_dir(&self.profiles)? {
                let path = entry?.path();
                if path
                    .extension()
                    .is_some_and(|e| e == "profraw" || e == "profdata")
                {
                    std::fs::remove_file(path)?;
                }
            }
        }
        std::fs::create_dir_all(&self.profiles)
    }

    /// The `.profraw` files the tests wrote, sorted.
    pub fn profile_files(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&self.profiles)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "profraw"))
            .collect();
        files.sort();
        files
    }

    pub fn profdata(&self) -> PathBuf {
        self.profiles.join("weep.profdata")
    }

    pub fn merge_command(&self, profiles: &[PathBuf]) -> CargoCommand {
        CargoCommand {
            program: self.llvm_profdata.clone(),
            args: ["merge", "-sparse"]
                .iter()
                .map(|s| s.to_string())
                .chain(profiles.iter().map(|p| p.display().to_string()))
                .chain(["-o".to_string(), self.profdata().display().to_string()])
                .collect(),
            cwd: self.root.clone(),
            env: Vec::new(),
        }
    }

    /// `llvm-cov export --format=lcov` over `objects` (the first one bare,
    /// the others after `--object`).
    pub fn export_command(&self, objects: &[PathBuf]) -> CargoCommand {
        let mut args = vec![
            "export".to_string(),
            "--format=lcov".into(),
            format!("--instr-profile={}", self.profdata().display()),
            format!("--ignore-filename-regex={IGNORE_FILENAMES}"),
        ];
        for (i, o) in objects.iter().enumerate() {
            if i > 0 {
                args.push("--object".into());
            }
            args.push(o.display().to_string());
        }
        CargoCommand {
            program: self.llvm_cov.clone(),
            args,
            cwd: self.root.clone(),
            env: Vec::new(),
        }
    }

    /// After the test run: lists the executables, merges the profiles and
    /// exports lcov; the report keeps files under the workspace root.
    /// Blocking: run it through [`crate::Job`].
    pub fn finish(&self) -> Result<Report, CoverageError> {
        let failed = |step: &str, detail: String| CoverageError::Failed {
            step: step.into(),
            detail,
        };
        let out = self
            .objects_command()
            .output()
            .map_err(|e| failed("cargo test --no-run", e))?;
        if !out.success {
            return Err(failed("cargo test --no-run", out.failure()));
        }
        let objects = test_executables(&out.stdout);
        if objects.is_empty() {
            return Err(failed(
                "cargo test --no-run",
                "the build lists no test executable".into(),
            ));
        }
        let profiles = self.profile_files();
        if profiles.is_empty() {
            return Err(CoverageError::NoProfiles(self.profiles.clone()));
        }
        let out = self
            .merge_command(&profiles)
            .output()
            .map_err(|e| failed("llvm-profdata merge", e))?;
        if !out.success {
            return Err(failed("llvm-profdata merge", out.stderr.trim().to_string()));
        }
        let out = self
            .export_command(&objects)
            .output()
            .map_err(|e| failed("llvm-cov export", e))?;
        if !out.success {
            return Err(failed("llvm-cov export", out.stderr.trim().to_string()));
        }
        let mut report = parse_lcov(&out.stdout);
        report.retain_under(&self.root);
        Ok(report)
    }
}

/// The arguments `cargo test` takes after `test` for a `cargo` run row
/// that tests (`test --package a --lib -- adds`): what a coverage run of
/// it passes; `None` for a row that does not run `cargo test`.
pub fn test_args(cargo_args: &[String]) -> Option<Vec<String>> {
    let first = cargo_args.first()?;
    matches!(first.as_str(), "test" | "t").then(|| cargo_args[1..].to_vec())
}

/// What a finished coverage run left.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub report: Report,
    pub route: Route,
    /// The tests failed (the report covers what ran): cargo's words.
    pub tests_failed: Option<String>,
}

/// Runs the tests under coverage by the route `tools` offer and reads the
/// report, its files kept to those under `root`. Blocking: run it through
/// [`crate::Job`]. `target_directory` is the workspace's (`cargo
/// metadata`'s); the run builds in its `weep-coverage` folder.
pub fn run_blocking(
    tools: &Tools,
    root: &Path,
    target_directory: &Path,
    args: &[String],
) -> Result<Outcome, CoverageError> {
    let route = tools.route()?;
    let failed = |step: &str, detail: String| CoverageError::Failed {
        step: step.into(),
        detail,
    };
    match route {
        Route::CargoLlvmCov => {
            let dir = target_directory.join("weep-coverage");
            std::fs::create_dir_all(&dir).map_err(|e| failed("cargo llvm-cov", e.to_string()))?;
            let lcov = dir.join("lcov.info");
            let _ = std::fs::remove_file(&lcov);
            let out = tools
                .cargo_llvm_cov(root, &lcov, args)
                .output()
                .map_err(|e| failed("cargo llvm-cov", e))?;
            let text = std::fs::read_to_string(&lcov).ok();
            let Some(text) = text else {
                return Err(failed("cargo llvm-cov", out.failure()));
            };
            let mut report = parse_lcov(&text);
            report.retain_under(root);
            // With `--ignore-run-fail` the exit code no longer tells.
            let tests_failed = !out.success
                || crate::messages::strip_ansi(&out.stderr)
                    .lines()
                    .any(|l| l.starts_with("error: test failed"));
            Ok(Outcome {
                report,
                route,
                tests_failed: tests_failed.then(|| out.failure()),
            })
        }
        Route::Bare => {
            let plan = BarePlan::new(root, target_directory, tools, args)?;
            plan.clear_profiles()
                .map_err(|e| failed("cargo test", e.to_string()))?;
            let out = plan
                .test_command()
                .output()
                .map_err(|e| failed("cargo test", e))?;
            let tests_failed = (!out.success).then(|| out.failure());
            match plan.finish() {
                Ok(report) => Ok(Outcome {
                    report,
                    route,
                    tests_failed,
                }),
                // A build that failed explains more than the missing report.
                Err(_) if tests_failed.is_some() => {
                    Err(failed("cargo test", tests_failed.unwrap_or_default()))
                }
                Err(e) => Err(e),
            }
        }
    }
}

/// The arguments before a `--` and those after it.
fn split_at_dashes(args: &[String]) -> (&[String], &[String]) {
    match args.iter().position(|a| a == "--") {
        Some(i) => (&args[..i], &args[i + 1..]),
        None => (args, &[]),
    }
}

/// The test executables in `cargo test --no-run --message-format=json`'s
/// output, each once.
pub fn test_executables(stdout: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for line in stdout.lines() {
        if let Message::Artifact(a) = parse_line(line) {
            if let (true, Some(exe)) = (a.test, a.executable) {
                if !out.contains(&exe) {
                    out.push(exe);
                }
            }
        }
    }
    out
}

/// One `BRDA` record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub line: u32,
    pub block: String,
    pub branch: String,
    /// `None` for lcov's `-`: the branch's line never ran.
    pub taken: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub line: u32,
    pub hits: u64,
}

/// A line as the gutter marks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineStatus {
    Covered,
    /// Ran, but a branch on it never went one of its ways.
    Partial,
    NotCovered,
}

/// The coverage of one source file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileCoverage {
    pub path: PathBuf,
    /// 1-based line -> hits (`DA`).
    pub lines: BTreeMap<u32, u64>,
    pub branches: Vec<Branch>,
    pub functions: Vec<Function>,
}

/// Found and hit counts, with the percentage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub found: usize,
    pub hit: usize,
}

impl Count {
    /// `None` when there is nothing to count.
    pub fn percent(&self) -> Option<f64> {
        (self.found > 0).then(|| self.hit as f64 * 100.0 / self.found as f64)
    }

    fn add(&mut self, other: Count) {
        self.found += other.found;
        self.hit += other.hit;
    }
}

/// The counts of a file or of a whole report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub lines: Count,
    pub branches: Count,
    pub functions: Count,
}

impl FileCoverage {
    pub fn summary(&self) -> Summary {
        Summary {
            lines: Count {
                found: self.lines.len(),
                hit: self.lines.values().filter(|h| **h > 0).count(),
            },
            branches: Count {
                found: self.branches.len(),
                hit: self
                    .branches
                    .iter()
                    .filter(|b| b.taken.is_some_and(|t| t > 0))
                    .count(),
            },
            functions: Count {
                found: self.functions.len(),
                hit: self.functions.iter().filter(|f| f.hits > 0).count(),
            },
        }
    }

    /// A 0-based row's status; `None` for a row with no code.
    pub fn row_status(&self, row: usize) -> Option<LineStatus> {
        let line = u32::try_from(row + 1).ok()?;
        let hits = *self.lines.get(&line)?;
        if hits == 0 {
            return Some(LineStatus::NotCovered);
        }
        let partial = self
            .branches
            .iter()
            .any(|b| b.line == line && b.taken.is_none_or(|t| t == 0));
        Some(if partial {
            LineStatus::Partial
        } else {
            LineStatus::Covered
        })
    }

    /// A 0-based row's hit count.
    pub fn row_hits(&self, row: usize) -> Option<u64> {
        self.lines.get(&u32::try_from(row + 1).ok()?).copied()
    }

    fn merge(&mut self, other: FileCoverage) {
        for (line, hits) in other.lines {
            *self.lines.entry(line).or_default() += hits;
        }
        for b in other.branches {
            match self
                .branches
                .iter_mut()
                .find(|x| x.line == b.line && x.block == b.block && x.branch == b.branch)
            {
                Some(x) => {
                    x.taken = match (x.taken, b.taken) {
                        (None, None) => None,
                        (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
                    }
                }
                None => self.branches.push(b),
            }
        }
        for f in other.functions {
            match self.functions.iter_mut().find(|x| x.name == f.name) {
                Some(x) => x.hits += f.hits,
                None => self.functions.push(f),
            }
        }
    }
}

/// A coverage report: files sorted by path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub files: Vec<FileCoverage>,
}

impl Report {
    pub fn file(&self, path: &Path) -> Option<&FileCoverage> {
        self.files.iter().find(|f| f.path == path)
    }

    pub fn totals(&self) -> Summary {
        let mut total = Summary::default();
        for f in &self.files {
            let s = f.summary();
            total.lines.add(s.lines);
            total.branches.add(s.branches);
            total.functions.add(s.functions);
        }
        total
    }

    /// Keeps the files under `root` (the workspace's own sources).
    pub fn retain_under(&mut self, root: &Path) {
        self.files.retain(|f| f.path.starts_with(root));
    }
}

/// An lcov tracefile (`geninfo`'s format, as `llvm-cov export
/// --format=lcov` and `cargo llvm-cov --lcov` write it). Records for the
/// same file are merged (hits added); unknown lines are skipped; a record
/// left without `end_of_record` still counts.
pub fn parse_lcov(text: &str) -> Report {
    let mut files: BTreeMap<PathBuf, FileCoverage> = BTreeMap::new();
    let mut current: Option<FileCoverage> = None;
    // FN lines name a function; FNDA lines give its hits.
    let mut function_lines: BTreeMap<String, u32> = BTreeMap::new();
    let finish = |file: Option<FileCoverage>, files: &mut BTreeMap<PathBuf, FileCoverage>| {
        if let Some(file) = file {
            match files.get_mut(&file.path) {
                Some(existing) => existing.merge(file),
                None => {
                    files.insert(file.path.clone(), file);
                }
            }
        }
    };
    for line in text.lines() {
        let line = line.trim();
        if line == "end_of_record" {
            finish(current.take(), &mut files);
            function_lines.clear();
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key == "SF" {
            finish(current.take(), &mut files);
            function_lines.clear();
            current = Some(FileCoverage {
                path: PathBuf::from(value),
                ..FileCoverage::default()
            });
            continue;
        }
        let Some(file) = current.as_mut() else {
            continue;
        };
        let fields: Vec<&str> = value.split(',').collect();
        match key {
            "DA" => {
                if let (Some(Ok(l)), Some(Ok(h))) = (
                    fields.first().map(|s| s.parse::<u32>()),
                    fields.get(1).map(|s| s.trim().parse::<u64>()),
                ) {
                    *file.lines.entry(l).or_default() += h;
                }
            }
            "BRDA" if fields.len() >= 4 => {
                if let Ok(l) = fields[0].parse::<u32>() {
                    file.branches.push(Branch {
                        line: l,
                        block: fields[1].to_string(),
                        branch: fields[2..fields.len() - 1].join(","),
                        taken: fields[fields.len() - 1].parse().ok(),
                    });
                }
            }
            // `FN:<line>,<name>`, or lcov 2's `FN:<line>,<end line>,<name>`.
            "FN" => {
                if let Some((first, rest)) = value.split_once(',') {
                    if let Ok(l) = first.parse::<u32>() {
                        let name = match rest.split_once(',') {
                            Some((end, name)) if end.parse::<u32>().is_ok() => name,
                            _ => rest,
                        };
                        function_lines.insert(name.to_string(), l);
                    }
                }
            }
            "FNDA" => {
                if let Some((hits, name)) = value.split_once(',') {
                    if let Ok(hits) = hits.parse::<u64>() {
                        let line = function_lines.get(name).copied().unwrap_or(0);
                        match file.functions.iter_mut().find(|f| f.name == name) {
                            Some(f) => f.hits += hits,
                            None => file.functions.push(Function {
                                name: name.to_string(),
                                line,
                                hits,
                            }),
                        }
                    }
                }
            }
            _ => {}
        }
    }
    finish(current.take(), &mut files);
    Report {
        files: files.into_values().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_from_rustc_and_llvm() {
        let rustc = "rustc 1.95.0\nhost: x86_64-unknown-linux-gnu\nLLVM version: 21.1.8\n";
        assert_eq!(llvm_version(rustc).as_deref(), Some("21.1.8"));
        let tool = "LLVM (http://llvm.org/):\n  LLVM version 21.1.8\n  Optimized build.\n";
        assert_eq!(llvm_version(tool).as_deref(), Some("21.1.8"));
        assert_eq!(llvm_version("nothing"), None);
    }

    #[test]
    fn errors_say_what_to_do() {
        let e = CoverageError::MissingTool {
            tool: "llvm-cov",
            looked: vec!["LLVM_COV".into(), "PATH".into()],
        };
        let text = e.to_string();
        assert!(text.contains("LLVM_COV, PATH"), "{text}");
        assert!(text.contains("llvm-tools"), "{text}");
        let e = CoverageError::VersionMismatch {
            tool: "llvm-profdata",
            path: "/usr/bin/llvm-profdata".into(),
            tool_llvm: "18.1.0".into(),
            rustc_llvm: "21.1.8".into(),
        };
        assert!(e
            .to_string()
            .contains("LLVM_PROFDATA to an llvm-profdata of LLVM 21"));
    }

    #[test]
    fn nothing_found_is_an_error_value() {
        let lookup = Lookup {
            path: Some(OsString::new()),
            rustc: PathBuf::from("/no/such/rustc"),
            ..Lookup::default()
        };
        let tools = detect(&lookup);
        assert!(matches!(tools.rustc_llvm, Err(CoverageError::NoRustc(_))));
        assert!(matches!(
            tools.llvm_cov,
            Err(CoverageError::MissingTool {
                tool: "llvm-cov",
                ..
            })
        ));
        assert!(tools.cargo_llvm_cov.is_none());
        assert!(tools.route().is_err());
    }

    #[test]
    fn lcov_records_merge_and_count() {
        // Hand-written: two records for one file (two test executables),
        // lcov 2's FN with an end line, BRDA with `-`, a junk line.
        let text = "TN:\nSF:/w/src/lib.rs\nFN:1,f\nFN:5,9,g\nFNDA:1,f\nFNDA:0,g\nDA:1,1\nDA:2,0\n\
                    BRDA:1,0,0,1\nBRDA:1,0,1,0\nBRDA:2,0,0,-\nBRF:3\nBRH:1\nLF:2\nLH:1\n\
                    end_of_record\nSF:/w/src/lib.rs\nFNDA:2,g\nDA:2,3\nDA:3,0\nwhat\nend_of_record\n\
                    SF:/elsewhere/x.rs\nDA:1,1\n";
        let mut report = parse_lcov(text);
        assert_eq!(report.files.len(), 2);
        let lib = report.file(Path::new("/w/src/lib.rs")).unwrap();
        assert_eq!(lib.lines, BTreeMap::from([(1, 1), (2, 3), (3, 0)]));
        assert_eq!(
            lib.functions,
            vec![
                Function {
                    name: "f".into(),
                    line: 1,
                    hits: 1
                },
                Function {
                    name: "g".into(),
                    line: 5,
                    hits: 2
                }
            ]
        );
        let s = lib.summary();
        assert_eq!(s.lines, Count { found: 3, hit: 2 });
        assert_eq!(s.branches, Count { found: 3, hit: 1 });
        assert_eq!(s.functions, Count { found: 2, hit: 2 });
        assert_eq!(lib.row_status(0), Some(LineStatus::Partial));
        assert_eq!(lib.row_status(1), Some(LineStatus::Partial));
        assert_eq!(lib.row_status(2), Some(LineStatus::NotCovered));
        assert_eq!(lib.row_status(3), None);
        assert_eq!(lib.row_hits(1), Some(3));
        assert_eq!(report.totals().lines, Count { found: 4, hit: 3 });
        report.retain_under(Path::new("/w"));
        assert_eq!(report.files.len(), 1);
        assert_eq!(Count::default().percent(), None);
        assert_eq!(Count { found: 4, hit: 3 }.percent(), Some(75.0));
    }

    #[test]
    fn the_bare_route_keeps_its_own_target_and_profiles() {
        let tool = |p: &str| {
            Ok(Tool {
                path: PathBuf::from(p),
                llvm_version: "21.1.8".into(),
            })
        };
        let tools = Tools {
            rustc_llvm: Ok("21.1.8".into()),
            llvm_cov: tool("/t/llvm-cov"),
            llvm_profdata: tool("/t/llvm-profdata"),
            cargo_llvm_cov: None,
        };
        assert_eq!(tools.route(), Ok(Route::Bare));
        let args: Vec<String> = ["--workspace", "--", "adds"].map(String::from).to_vec();
        let mut plan =
            BarePlan::new(Path::new("/w"), Path::new("/w/target"), &tools, &args).unwrap();
        plan.rustflags = Some("-D warnings".into());
        // Joined paths carry the platform's separator: compared with `/`.
        let slashes = |s: Option<&str>| s.map(|s| s.replace('\\', "/"));
        let test = plan.test_command();
        assert_eq!(test.args, vec!["test", "--workspace", "--", "adds"]);
        assert_eq!(
            test.env_value("RUSTFLAGS"),
            Some("-D warnings -C instrument-coverage")
        );
        assert_eq!(
            slashes(test.env_value("CARGO_TARGET_DIR")).as_deref(),
            Some("/w/target/weep-coverage")
        );
        assert_eq!(
            slashes(test.env_value("LLVM_PROFILE_FILE")).as_deref(),
            Some("/w/target/weep-coverage/profraw/weep-%p-%m.profraw")
        );
        let objects = plan.objects_command();
        assert_eq!(
            objects.args,
            vec!["test", "--no-run", "--workspace", "--message-format=json"]
        );
        let merge = plan.merge_command(&[PathBuf::from("/p/a.profraw")]);
        assert_eq!(
            merge.display().replace('\\', "/"),
            "/t/llvm-profdata merge -sparse /p/a.profraw -o /w/target/weep-coverage/profraw/weep.profdata"
        );
        let export = plan.export_command(&[PathBuf::from("/a"), PathBuf::from("/b")]);
        assert_eq!(export.args[0], "export");
        assert_eq!(&export.args[4..], ["/a", "--object", "/b"]);
        let llvm_cov = tools.cargo_llvm_cov(Path::new("/w"), Path::new("/w/lcov.info"), &[]);
        assert_eq!(
            llvm_cov.display(),
            "cargo llvm-cov --ignore-run-fail --lcov --output-path /w/lcov.info"
        );
        assert_eq!(llvm_cov.env_value("LLVM_COV"), Some("/t/llvm-cov"));
    }
}
