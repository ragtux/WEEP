//! Fleet's `npm` and `node` rows of `.fleet/run.json` (the web pack,
//! `docs/web/package.md`), with Fleet's field names
//! (`fleet.plugins.javascript.frontend :: documentation.yaml`):
//!
//! - `npm`, "launching npm, yarn and pnpm commands": `command` ("command to
//!   run"; `run` when absent), `scripts` ("Whitespace-separated list of
//!   scripts to apply with the 'run' command"), `packageFile` ("Path to
//!   package.json file if it's outside of workspace root or working
//!   directory"), `commandArguments` ("Arguments passed to the command"),
//!   `packageManagerOptions` ("Arguments passed to the package manager
//!   executable"), `packageManagerExecutable` ("Path to an npm
//!   executable") and `packageManagerKind` ("npm, yarn or pnpm. Detected
//!   automatically if not specified").
//! - `node`, "launching Node.js": `file` ("File to run"), `nodeOptions`,
//!   `appOptions` and `nodeExecutablePath`.
//!
//! Fleet's data gives the names and these sentences, not the values'
//! types or the command lines, so these are estimates: each list is read
//! as one string split into words the way a shell splits them, or as an
//! array of strings; an `npm` row runs `<manager> <options> <command>
//! <script> -- <arguments>` (the `--` for npm alone, which needs it), a row
//! with several scripts runs them one after the other through the shell
//! and stops at the first that fails; a `node` row runs `node <nodeOptions>
//! <file> <appOptions>`. `bun` is a fourth `packageManagerKind`, WEEP's
//! own value.
//!
//! The program is a bare name (`npm`, `node`) unless the row gives a path,
//! so the run starts under the workspace's Node.js toolchain
//! (`weep_toolchain::command`, as every `Run` does).
//!
//! [`package_manager`] is the detection: `package.json`'s `packageManager`
//! (Corepack's field) or `devEngines.packageManager`, then the lock file
//! present, from the package's folder up to the workspace's; npm otherwise.

use crate::config::RunConfig;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// A package manager: what installs a `package.json`'s dependencies and
/// runs its scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PackageManager {
    Npm,
    Yarn,
    Pnpm,
    Bun,
}

impl PackageManager {
    pub const ALL: [PackageManager; 4] = [
        PackageManager::Npm,
        PackageManager::Yarn,
        PackageManager::Pnpm,
        PackageManager::Bun,
    ];

    /// Its program's name, and `packageManagerKind`'s value for it.
    pub fn name(self) -> &'static str {
        match self {
            PackageManager::Npm => "npm",
            PackageManager::Yarn => "yarn",
            PackageManager::Pnpm => "pnpm",
            PackageManager::Bun => "bun",
        }
    }

    pub fn from_name(name: &str) -> Option<PackageManager> {
        PackageManager::ALL
            .into_iter()
            .find(|m| m.name().eq_ignore_ascii_case(name.trim()))
    }

    /// The lock files it writes, the current one first.
    pub fn lock_files(self) -> &'static [&'static str] {
        match self {
            PackageManager::Npm => &["package-lock.json", "npm-shrinkwrap.json"],
            PackageManager::Yarn => &["yarn.lock"],
            PackageManager::Pnpm => &["pnpm-lock.yaml"],
            PackageManager::Bun => &["bun.lock", "bun.lockb"],
        }
    }

    /// The arguments that run a script with arguments of its own. npm
    /// alone needs `--` before them (it would read them itself).
    pub fn run_args(self, script: &str, arguments: &[String]) -> Vec<String> {
        let mut out = vec!["run".to_string(), script.to_string()];
        if !arguments.is_empty() {
            if self == PackageManager::Npm {
                out.push("--".into());
            }
            out.extend(arguments.iter().cloned());
        }
        out
    }
}

/// The package manager of a package, and what said so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detected {
    pub manager: PackageManager,
    /// `packageManager`, a lock file's name, or `default`.
    pub from: String,
    /// The version `packageManager` names.
    pub version: Option<String>,
    /// The lock file found, wherever the choice came from.
    pub lock: Option<PathBuf>,
}

/// The lock files in the order they are looked for in one folder.
const LOCKS: [(&str, PackageManager); 6] = [
    ("pnpm-lock.yaml", PackageManager::Pnpm),
    ("yarn.lock", PackageManager::Yarn),
    ("bun.lock", PackageManager::Bun),
    ("bun.lockb", PackageManager::Bun),
    ("package-lock.json", PackageManager::Npm),
    ("npm-shrinkwrap.json", PackageManager::Npm),
];

/// `name@version` of `packageManager` (a hash may follow the version), or
/// `devEngines.packageManager`'s `name` and `version`.
fn declared(package_json: &Path) -> Option<(PackageManager, Option<String>)> {
    let text = std::fs::read_to_string(package_json).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    if let Some(field) = json.get("packageManager").and_then(Value::as_str) {
        let (name, version) = match field.rsplit_once('@') {
            Some((name, version)) if !name.is_empty() => (name, Some(version)),
            _ => (field, None),
        };
        if let Some(manager) = PackageManager::from_name(name) {
            let version = version
                .map(|v| v.split('+').next().unwrap_or(v).to_string())
                .filter(|v| !v.is_empty());
            return Some((manager, version));
        }
    }
    let dev = json.get("devEngines")?.get("packageManager")?;
    let manager = PackageManager::from_name(dev.get("name")?.as_str()?)?;
    let version = dev
        .get("version")
        .and_then(Value::as_str)
        .map(str::to_string);
    Some((manager, version))
}

/// The package manager of the package in `dir`, a folder of the workspace
/// at `top`: from `dir` up to `top`, the nearest folder whose
/// `package.json` names one or that holds a lock file (a monorepo's lock
/// is at its root). A folder outside `top` is looked at alone. npm when
/// nothing says otherwise.
pub fn package_manager(dir: &Path, top: &Path) -> Detected {
    let folders: Vec<&Path> = if dir.starts_with(top) {
        dir.ancestors().take_while(|a| a.starts_with(top)).collect()
    } else {
        vec![dir]
    };
    let lock_in = |folder: &Path| {
        LOCKS
            .iter()
            .map(|(name, manager)| (folder.join(name), *manager, *name))
            .find(|(path, _, _)| path.is_file())
    };
    let mut choice: Option<(PackageManager, String, Option<String>)> = None;
    let mut lock: Option<(PathBuf, PackageManager, &str)> = None;
    for folder in folders {
        if choice.is_none() {
            if let Some((manager, version)) = declared(&folder.join("package.json")) {
                choice = Some((manager, "packageManager".into(), version));
            }
        }
        if lock.is_none() {
            lock = lock_in(folder);
        }
        if choice.is_none() {
            if let Some((_, manager, name)) = &lock {
                choice = Some((*manager, name.to_string(), None));
            }
        }
        if choice.is_some() && lock.is_some() {
            break;
        }
    }
    let (manager, from, version) = choice.unwrap_or((PackageManager::Npm, "default".into(), None));
    Detected {
        manager,
        from,
        version,
        // Another manager's lock is not this one's.
        lock: lock.filter(|(_, m, _)| *m == manager).map(|(p, _, _)| p),
    }
}

/// Splits a command line's worth of options into words: blanks separate,
/// single and double quotes keep blanks, a backslash keeps the next char
/// (outside single quotes).
pub fn split_words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut open = false;
    let mut quote: Option<char> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('\''), c) => word.push(c),
            (_, '\\') => {
                // Windows paths keep their backslashes.
                if cfg!(windows) {
                    word.push('\\');
                } else if let Some(next) = chars.next() {
                    word.push(next);
                }
                open = true;
            }
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                open = true;
            }
            (None, c) if c.is_whitespace() => {
                if open {
                    out.push(std::mem::take(&mut word));
                    open = false;
                }
            }
            (None, c) => {
                word.push(c);
                open = true;
            }
        }
    }
    if open {
        out.push(word);
    }
    out
}

/// A word as the shell reads it back whole.
fn quoted(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c));
    if plain {
        word.to_string()
    } else if cfg!(windows) {
        format!("\"{}\"", word.replace('"', "\\\""))
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// A row's field as words: a string split as a shell would, or an array
/// of strings taken as they are. `x` expands Fleet's variables.
pub fn words(config: &RunConfig, key: &str, x: &dyn Fn(&str) -> String) -> Vec<String> {
    match config.rest.get(key) {
        Some(Value::String(s)) => split_words(&x(s)),
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(x).collect(),
        _ => Vec::new(),
    }
}

/// Whether a `node` row passes `--test` among its `nodeOptions`: Node's
/// own test runner's row, which the tests lane builds
/// (`testing::web::row_command`).
pub fn passes_test(config: &RunConfig) -> bool {
    config.kind == "node"
        && words(config, "nodeOptions", &|s| s.to_string())
            .iter()
            .any(|w| w == "--test")
}

/// The fields a `node` row shares with the rows of the test runners that
/// run under node (`vitest`, `jest`, `mocha`, and a `node` row passing
/// `--test`), Fleet's names, read here once for both
/// ([`node_line`], `testing::web::row_command`), with Fleet's variables
/// expanded by `x`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeFields {
    /// `file`, as written (relative to the row's folder or absolute).
    pub file: Option<String>,
    /// `nodeOptions`: node's own options, before the file.
    pub node_options: Vec<String>,
    /// `appOptions`: the program's arguments, after the file.
    pub app_options: Vec<String>,
    /// `nodeExecutablePath`: the node to run instead of the workspace's.
    pub executable: Option<String>,
}

/// [`NodeFields`] of a row.
pub fn node_fields(config: &RunConfig, x: &dyn Fn(&str) -> String) -> NodeFields {
    NodeFields {
        file: text(config, "file", x),
        node_options: words(config, "nodeOptions", x),
        app_options: words(config, "appOptions", x),
        executable: text(config, "nodeExecutablePath", x),
    }
}

fn text(config: &RunConfig, key: &str, x: &dyn Fn(&str) -> String) -> Option<String> {
    config
        .rest
        .get(key)
        .and_then(Value::as_str)
        .map(|s| x(s.trim()))
        .filter(|s| !s.is_empty())
}

fn under(root: &Path, path: &str) -> PathBuf {
    let p = Path::new(path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    }
}

/// What a row of one of these types runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub program: String,
    pub args: Vec<String>,
    /// The folder it runs in when the row names no `workingDir`: the
    /// folder of its `packageFile`.
    pub dir: Option<PathBuf>,
}

/// The package manager an `npm` row runs: its `packageManagerKind`, else
/// the one detected for the row's package.
pub fn manager_of(config: &RunConfig, root: &Path) -> Result<PackageManager, String> {
    let same = |t: &str| t.to_string();
    if let Some(kind) = text(config, "packageManagerKind", &same) {
        return PackageManager::from_name(&kind).ok_or_else(|| {
            format!(
                "'{}': '{kind}' is no package manager WEEP runs (npm, yarn, pnpm, bun)",
                config.name
            )
        });
    }
    Ok(package_manager(&package_dir(config, root, &same), root).manager)
}

/// The folder of the row's package: its `packageFile`'s, else its
/// `workingDir`, else the workspace's.
fn package_dir(config: &RunConfig, root: &Path, x: &dyn Fn(&str) -> String) -> PathBuf {
    if let Some(file) = text(config, "packageFile", x) {
        let file = under(root, &file);
        return file.parent().map(Path::to_path_buf).unwrap_or(file);
    }
    match config.working_dir.as_deref().filter(|d| !d.is_empty()) {
        Some(dir) => under(root, &x(dir)),
        None => root.to_path_buf(),
    }
}

/// What an `npm` row runs. `x` expands Fleet's variables.
pub fn npm_line(
    config: &RunConfig,
    root: &Path,
    x: &dyn Fn(&str) -> String,
) -> Result<Line, String> {
    let manager = manager_of(config, root)?;
    let program =
        text(config, "packageManagerExecutable", x).unwrap_or_else(|| manager.name().to_string());
    let options = words(config, "packageManagerOptions", x);
    let mut command = words(config, "command", x);
    if command.is_empty() {
        command.push("run".into());
    }
    let scripts = words(config, "scripts", x);
    let arguments = words(config, "commandArguments", x);
    let runs = matches!(command.as_slice(), [c] if c == "run" || c == "run-script");
    let dir = text(config, "packageFile", x).map(|_| package_dir(config, root, x));
    let one = |script: Option<&String>| -> Vec<String> {
        let mut args = options.clone();
        match script {
            Some(script) if runs => args.extend(manager.run_args(script, &arguments)),
            _ => {
                args.extend(command.iter().cloned());
                args.extend(arguments.iter().cloned());
            }
        }
        args
    };
    if runs && scripts.len() > 1 {
        // Several scripts: one after the other, the next only when the
        // one before it succeeded.
        let line = scripts
            .iter()
            .map(|script| {
                std::iter::once(program.clone())
                    .chain(one(Some(script)))
                    .map(|w| quoted(&w))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join(" && ");
        let (shell, flag) = if cfg!(windows) {
            ("cmd", "/c")
        } else {
            ("sh", "-c")
        };
        return Ok(Line {
            program: shell.into(),
            args: vec![flag.into(), line],
            dir,
        });
    }
    Ok(Line {
        program,
        args: one(scripts.first()),
        dir,
    })
}

/// What a `node` row runs.
pub fn node_line(
    config: &RunConfig,
    _root: &Path,
    x: &dyn Fn(&str) -> String,
) -> Result<Line, String> {
    let fields = node_fields(config, x);
    let program = fields.executable.unwrap_or_else(|| "node".to_string());
    let mut args = fields.node_options;
    match fields.file {
        Some(file) => args.push(file),
        // `node` alone reads a program from its input, and a run has none.
        None if args.is_empty() => return Err(format!("'{}' has no file", config.name)),
        None => {}
    }
    args.extend(fields.app_options);
    Ok(Line {
        program,
        args,
        dir: None,
    })
}

/// The `npm` row that runs one script of the `package.json` at
/// `package_file`, in the workspace at `root`: what a script's run icon
/// and its row in the build tool's tool start. The package manager is not
/// written into it: it is detected when the row runs.
pub fn script_row(name: &str, script: &str, package_file: &Path, root: &Path) -> Value {
    let mut row = serde_json::Map::new();
    row.insert("type".into(), "npm".into());
    row.insert("name".into(), name.into());
    row.insert("command".into(), "run".into());
    row.insert("scripts".into(), quoted(script).into());
    // Fleet's rule for the field: only where the file is not the
    // workspace's own.
    if package_file.parent() != Some(root) {
        let file = package_file.strip_prefix(root).unwrap_or(package_file);
        row.insert("packageFile".into(), file.display().to_string().into());
    }
    Value::Object(row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, Run};
    use std::time::{Duration, Instant};

    fn row(json: &str) -> RunConfig {
        serde_json::from_str(json).unwrap()
    }

    fn line(json: &str, root: &Path) -> (String, Vec<String>) {
        let c = row(json).command(root, None).unwrap();
        (c.program, c.args)
    }

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn options_split_as_a_shell_splits_them() {
        assert_eq!(split_words("  a  b\tc "), ["a", "b", "c"]);
        assert_eq!(
            split_words(r#"--name "two words" 'it''s' x"#),
            ["--name", "two words", "its", "x"]
        );
        assert_eq!(split_words(r#"--max-old-space-size=4096"#).len(), 1);
        assert_eq!(split_words(r#"a "" b"#), ["a", "", "b"]);
        assert!(split_words("   ").is_empty());
        if !cfg!(windows) {
            assert_eq!(split_words(r"one\ word"), ["one word"]);
            assert_eq!(quoted("it's"), r"'it'\''s'");
        }
        assert_eq!(quoted("build:dev"), "build:dev");
    }

    #[test]
    fn the_package_manager_is_the_one_the_project_uses() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let pkg = root.join("packages/app");
        std::fs::create_dir_all(&pkg).unwrap();
        let detect = |folder: &Path| {
            let d = package_manager(folder, root);
            (d.manager.name(), d.from, d.version)
        };
        assert_eq!(detect(root), ("npm", "default".into(), None));
        // A lock file at the root is the members' too.
        std::fs::write(root.join("pnpm-lock.yaml"), "").unwrap();
        assert_eq!(detect(&pkg), ("pnpm", "pnpm-lock.yaml".into(), None));
        assert_eq!(
            package_manager(&pkg, root).lock,
            Some(root.join("pnpm-lock.yaml"))
        );
        // `packageManager` wins over a lock file, wherever each is.
        std::fs::write(
            root.join("package.json"),
            r#"{"packageManager": "yarn@4.1.0+sha256.abc"}"#,
        )
        .unwrap();
        assert_eq!(
            detect(&pkg),
            ("yarn", "packageManager".into(), Some("4.1.0".into()))
        );
        // The other manager's lock is not yarn's.
        assert_eq!(package_manager(&pkg, root).lock, None);
        // The nearest folder that says anything.
        std::fs::write(pkg.join("bun.lock"), "{}").unwrap();
        assert_eq!(detect(&pkg), ("bun", "bun.lock".into(), None));
        std::fs::write(
            pkg.join("package.json"),
            r#"{"devEngines": {"packageManager": {"name": "npm", "version": "^11"}}}"#,
        )
        .unwrap();
        assert_eq!(
            detect(&pkg),
            ("npm", "packageManager".into(), Some("^11".into()))
        );
        // A folder outside the workspace is looked at alone.
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("yarn.lock"), "").unwrap();
        let inner = other.path().join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        assert_eq!(detect(other.path()).0, "yarn");
        assert_eq!(detect(&inner).0, "npm");
        for m in PackageManager::ALL {
            assert_eq!(PackageManager::from_name(m.name()), Some(m));
            assert!(!m.lock_files().is_empty());
        }
        assert_eq!(PackageManager::from_name("deno"), None);
    }

    #[test]
    fn an_npm_row_runs_its_script_through_the_projects_manager() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(
            line(r#"{"type": "npm", "name": "dev", "scripts": "dev"}"#, root),
            ("npm".into(), args(&["run", "dev"]))
        );
        // npm needs `--` before a script's own arguments.
        assert_eq!(
            line(
                r#"{"type": "npm", "name": "t", "command": "run", "scripts": "test",
                    "commandArguments": "--watch 'a b'"}"#,
                root
            ),
            ("npm".into(), args(&["run", "test", "--", "--watch", "a b"]))
        );
        // Another command than `run` takes the arguments as its own.
        assert_eq!(
            line(
                r#"{"type": "npm", "name": "i", "command": "install",
                    "commandArguments": ["--save-dev", "left pad"],
                    "packageManagerOptions": "--loglevel=error"}"#,
                root
            ),
            (
                "npm".into(),
                args(&["--loglevel=error", "install", "--save-dev", "left pad"])
            )
        );
        // The kind said, and the executable given.
        assert_eq!(
            line(
                r#"{"type": "npm", "name": "b", "scripts": "build", "commandArguments": "--prod",
                    "packageManagerKind": "pnpm"}"#,
                root
            ),
            ("pnpm".into(), args(&["run", "build", "--prod"]))
        );
        assert_eq!(
            line(
                r#"{"type": "npm", "name": "b", "scripts": "build",
                    "packageManagerExecutable": "$PROJECT_DIR$/tools/npm"}"#,
                root
            )
            .0,
            format!("{}/tools/npm", root.display())
        );
        let bad = row(r#"{"type": "npm", "name": "b", "packageManagerKind": "deno"}"#);
        assert!(bad.command(root, None).unwrap_err().contains("'deno'"));
        // Detected from the lock file beside the row's package, which is
        // also where it runs.
        let app = root.join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("yarn.lock"), "").unwrap();
        let member = row(
            r#"{"type": "npm", "name": "m", "scripts": "build", "packageFile": "app/package.json"}"#,
        );
        let c = member.command(root, None).unwrap();
        assert_eq!(
            (c.program.as_str(), c.cwd.as_path()),
            ("yarn", app.as_path())
        );
        assert_eq!(c.display, "yarn run build");
        // The row's own folder wins as the place to run.
        let moved = row(
            r#"{"type": "npm", "name": "m", "scripts": "build", "packageFile": "app/package.json",
                "workingDir": "elsewhere"}"#,
        );
        assert_eq!(
            moved.command(root, None).unwrap().cwd,
            root.join("elsewhere")
        );
        // With no script, the command stands alone (`npm run` lists them).
        assert_eq!(
            line(r#"{"type": "npm", "name": "l"}"#, root),
            ("npm".into(), args(&["run"]))
        );
    }

    #[test]
    fn several_scripts_run_one_after_the_other() {
        let dir = tempfile::tempdir().unwrap();
        let (program, a) = line(
            r#"{"type": "npm", "name": "all", "scripts": "lint build", "commandArguments": "-s"}"#,
            dir.path(),
        );
        if cfg!(windows) {
            assert_eq!(program, "cmd");
        } else {
            assert_eq!(program, "sh");
            assert_eq!(a, ["-c", "npm run lint -- -s && npm run build -- -s"]);
        }
    }

    #[test]
    fn a_node_row_runs_its_file() {
        let root = Path::new("/w");
        assert_eq!(
            line(
                r#"{"type": "node", "name": "main", "file": "src/main.js",
                    "nodeOptions": "--enable-source-maps --max-old-space-size=512",
                    "appOptions": "--port 8080"}"#,
                root
            ),
            (
                "node".into(),
                args(&[
                    "--enable-source-maps",
                    "--max-old-space-size=512",
                    "src/main.js",
                    "--port",
                    "8080"
                ])
            )
        );
        let c = row(
            r#"{"type": "node", "name": "x", "file": "$PROJECT_DIR$/a.mjs",
                "nodeExecutablePath": "/opt/node/bin/node", "workingDir": "sub",
                "environment": {"PORT": "1"}}"#,
        )
        .command(root, None)
        .unwrap();
        assert_eq!(c.program, "/opt/node/bin/node");
        assert_eq!(c.args, ["/w/a.mjs"]);
        assert_eq!(c.cwd, Path::new("/w/sub"));
        assert_eq!(c.env, [("PORT".to_string(), "1".to_string())]);
        assert_eq!(c.display, "/opt/node/bin/node /w/a.mjs");
        // Options alone will do (`-e`); nothing at all will not.
        assert_eq!(
            line(
                r#"{"type": "node", "name": "e", "nodeOptions": "-p 1+1"}"#,
                root
            )
            .1,
            ["-p", "1+1"]
        );
        let empty = row(r#"{"type": "node", "name": "nothing"}"#);
        assert_eq!(
            empty.command(root, None).unwrap_err(),
            "'nothing' has no file"
        );
    }

    #[test]
    fn a_scripts_row_names_its_package_only_below_the_root() {
        let root = Path::new("/w");
        let own = script_row("dev", "dev", &root.join("package.json"), root);
        assert_eq!(
            own,
            serde_json::json!({"type": "npm", "name": "dev", "command": "run", "scripts": "dev"})
        );
        let member = script_row(
            "app > dev",
            "dev",
            &root.join("packages/app/package.json"),
            root,
        );
        assert_eq!(member["packageFile"], "packages/app/package.json");
        assert_eq!(member["name"], "app > dev");
        // A script's name is one word to the row, whatever is in it.
        let odd = script_row("x", "say hi", &root.join("package.json"), root);
        let config: RunConfig = serde_json::from_value(odd).unwrap();
        let c = config.command(root, None).unwrap();
        assert_eq!(c.args, ["run", "say hi"]);
    }

    /// A scratch home and npm cache for a real run: npm writes its logs
    /// and its update check below them.
    fn scratch_env(scratch: &Path) -> Vec<(String, String)> {
        let dir = |name: &str| {
            let d = scratch.join(name);
            std::fs::create_dir_all(&d).unwrap();
            d.display().to_string()
        };
        vec![
            ("HOME".into(), dir("home")),
            ("USERPROFILE".into(), dir("home")),
            ("npm_config_cache".into(), dir("npm-cache")),
            ("XDG_CACHE_HOME".into(), dir("cache")),
            ("XDG_CONFIG_HOME".into(), dir("config")),
            ("XDG_DATA_HOME".into(), dir("data")),
            ("npm_config_update_notifier".into(), "false".into()),
            ("npm_config_fund".into(), "false".into()),
            ("npm_config_audit".into(), "false".into()),
            ("NO_UPDATE_NOTIFIER".into(), "1".into()),
        ]
    }

    fn on_path(name: &str) -> bool {
        weep_toolchain::find_on(name, std::env::var_os("PATH").as_deref()).is_some()
    }

    fn finish(mut run: Run) -> (Vec<String>, Option<i32>) {
        let started = Instant::now();
        let mut lines = Vec::new();
        loop {
            for event in run.poll() {
                match event {
                    Event::Line(l) | Event::Stderr(l) => lines.push(l),
                    Event::Exited(code) => return (lines, code),
                }
            }
            assert!(
                started.elapsed() < Duration::from_secs(120),
                "no exit: {lines:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn run_row(json: &str, root: &Path, scratch: &Path) -> (Vec<String>, Option<i32>) {
        let mut command = row(json).command(root, None).unwrap();
        command.env.extend(scratch_env(scratch));
        finish(Run::spawn(&command, || {}).unwrap())
    }

    /// The real `node` and `npm`: a `node` row, an `npm` row with a
    /// script's arguments, a member's script in its own folder, several
    /// scripts stopping at the one that fails. Skipped without them.
    #[test]
    fn real_node_and_npm_run_the_rows() {
        if !on_path("node") || !on_path("npm") {
            eprintln!("skipped: no node and npm on PATH");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(
            root.join("package.json"),
            r#"{"name": "fixture", "version": "1.0.0", "private": true, "scripts": {
                "hello": "node main.js from-script",
                "fail": "node -e \"process.exit(3)\"",
                "after": "node main.js after"}}"#,
        )
        .unwrap();
        std::fs::write(
            root.join("main.js"),
            "console.log(['ran', ...process.argv.slice(2), process.env.LEVEL ?? '-'].join(' '));\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("packages/app")).unwrap();
        std::fs::write(
            root.join("packages/app/package.json"),
            r#"{"name": "app", "scripts": {"where": "node -e \"console.log(process.cwd())\""}}"#,
        )
        .unwrap();

        let (lines, code) = run_row(
            r#"{"type": "node", "name": "main", "file": "main.js", "appOptions": "a 'b c'",
                "environment": {"LEVEL": "9"}}"#,
            &root,
            scratch.path(),
        );
        assert_eq!(
            (lines.as_slice(), code),
            (&["ran a b c 9".to_string()][..], Some(0))
        );

        let (lines, code) = run_row(
            r#"{"type": "npm", "name": "hello", "scripts": "hello", "commandArguments": "extra"}"#,
            &root,
            scratch.path(),
        );
        assert_eq!(code, Some(0), "{lines:?}");
        assert!(
            lines.iter().any(|l| l == "ran from-script extra -"),
            "{lines:?}"
        );

        let member = script_row(
            "app > where",
            "where",
            &root.join("packages/app/package.json"),
            &root,
        );
        let (lines, code) = run_row(&member.to_string(), &root, scratch.path());
        assert_eq!(code, Some(0), "{lines:?}");
        // As real paths: Windows' has a prefix node does not print.
        let app = std::fs::canonicalize(root.join("packages/app")).unwrap();
        assert!(
            lines
                .iter()
                .any(|l| std::fs::canonicalize(l).is_ok_and(|p| p == app)),
            "{lines:?}"
        );

        let (lines, code) = run_row(
            r#"{"type": "npm", "name": "chain", "scripts": "hello fail after"}"#,
            &root,
            scratch.path(),
        );
        assert_eq!(code, Some(3), "{lines:?}");
        assert!(lines.iter().any(|l| l == "ran from-script -"), "{lines:?}");
        assert!(!lines.iter().any(|l| l == "ran after -"), "{lines:?}");
    }

    /// pnpm, yarn and bun, where one is on PATH (`nix-shell -p pnpm yarn
    /// bun`): the same script through each.
    #[test]
    fn the_other_managers_run_a_script_where_they_are_installed() {
        if !on_path("node") {
            eprintln!("skipped: no node on PATH");
            return;
        }
        for manager in [
            PackageManager::Pnpm,
            PackageManager::Yarn,
            PackageManager::Bun,
        ] {
            if !on_path(manager.name()) {
                eprintln!("skipped: no {} on PATH", manager.name());
                continue;
            }
            let dir = tempfile::tempdir().unwrap();
            let scratch = tempfile::tempdir().unwrap();
            let root = std::fs::canonicalize(dir.path()).unwrap();
            std::fs::write(
                root.join("package.json"),
                r#"{"name": "fixture", "version": "1.0.0", "private": true,
                    "scripts": {"say": "node -e \"console.log('said', process.argv[1])\""}}"#,
            )
            .unwrap();
            // The lock file is what says which manager runs it.
            std::fs::write(root.join(manager.lock_files()[0]), "").unwrap();
            let config = row(
                r#"{"type": "npm", "name": "say", "scripts": "say", "commandArguments": "word"}"#,
            );
            assert_eq!(manager_of(&config, &root), Ok(manager));
            let mut command = config.command(&root, None).unwrap();
            assert_eq!(command.program, manager.name());
            command.env.extend(scratch_env(scratch.path()));
            let (lines, code) = finish(Run::spawn(&command, || {}).unwrap());
            assert_eq!(code, Some(0), "{}: {lines:?}", manager.name());
            assert!(
                lines.iter().any(|l| l == "said word"),
                "{}: {lines:?}",
                manager.name()
            );
        }
    }
}
