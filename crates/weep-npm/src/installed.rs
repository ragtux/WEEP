//! Which version of a dependency a package has, without the network and
//! without starting anything: what is installed (`node_modules/<name>/
//! package.json`, in the package's folder or one above it, as Node
//! resolves), else what the lock file resolved.
//!
//! The lock files, each read by a small reader of WEEP's own that takes
//! what it needs and passes over the rest:
//!
//! - npm's `package-lock.json` and `npm-shrinkwrap.json`: `packages`
//!   (lockfile versions 2 and 3: `node_modules/<name>`, a workspace
//!   member's own under `<member>/node_modules/<name>`), else
//!   `dependencies` (version 1);
//! - pnpm's `pnpm-lock.yaml`: the importer's `dependencies`,
//!   `devDependencies` and `optionalDependencies` (`version:` under each
//!   name, or the version beside the name in the older form), with the
//!   peers' suffix taken off;
//! - Yarn's `yarn.lock`, classic (`name@range:` then `version "1.2.3"`)
//!   and Berry (`"name@npm:range":` then `version: 1.2.3`), by the name
//!   and the range asked for;
//! - Bun's `bun.lock` (text; `bun.lockb` is binary and not read): the
//!   `packages` entries, `"name": ["name@1.2.3", ...]`.

use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Where a version was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// `node_modules`: what is installed.
    Installed,
    /// A lock file, by its name: what an install would bring.
    Lock(String),
}

/// What a lock file resolved for one package's dependencies.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lock {
    /// The lock file's name.
    pub file: String,
    /// By dependency name.
    by_name: HashMap<String, String>,
    /// By name and the range asked for (Yarn's key).
    by_spec: HashMap<(String, String), String>,
}

impl Lock {
    /// Reads the lock file named `file` for the package in `importer`:
    /// its folder relative to the lock file's, with `/` between the
    /// parts, empty for the lock's own folder.
    pub fn parse(file: &str, text: &str, importer: &str) -> Lock {
        let mut lock = Lock {
            file: file.to_string(),
            ..Lock::default()
        };
        match file {
            "package-lock.json" | "npm-shrinkwrap.json" => lock.npm(text, importer),
            "pnpm-lock.yaml" => lock.pnpm(text, importer),
            "yarn.lock" => lock.yarn(text),
            "bun.lock" => lock.bun(text),
            _ => {}
        }
        lock
    }

    /// The version resolved for the dependency `name`, asked for as
    /// `spec`.
    pub fn resolved(&self, name: &str, spec: &str) -> Option<&str> {
        self.by_spec
            .get(&(name.to_string(), spec.trim().to_string()))
            .or_else(|| self.by_name.get(name))
            .map(String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty() && self.by_spec.is_empty()
    }

    fn npm(&mut self, text: &str, importer: &str) {
        let Ok(json) = serde_json::from_str::<Value>(text) else {
            return;
        };
        if let Some(packages) = json.get("packages").and_then(Value::as_object) {
            // The hoisted ones, then the member's own over them.
            let own = (!importer.is_empty()).then(|| format!("{importer}/node_modules/"));
            for prefix in std::iter::once("node_modules/".to_string()).chain(own) {
                for (key, entry) in packages {
                    let Some(name) = key.strip_prefix(&prefix) else {
                        continue;
                    };
                    // Not a dependency's own dependency.
                    if name.contains("node_modules/") {
                        continue;
                    }
                    if let Some(version) = entry.get("version").and_then(Value::as_str) {
                        self.by_name.insert(name.to_string(), version.to_string());
                    }
                }
            }
        }
        if self.by_name.is_empty() {
            if let Some(deps) = json.get("dependencies").and_then(Value::as_object) {
                for (name, entry) in deps {
                    if let Some(version) = entry.get("version").and_then(Value::as_str) {
                        self.by_name.insert(name.clone(), version.to_string());
                    }
                }
            }
        }
    }

    fn pnpm(&mut self, text: &str, importer: &str) {
        let importer = if importer.is_empty() { "." } else { importer };
        const TABLES: [&str; 3] = ["dependencies", "devDependencies", "optionalDependencies"];
        let key_of = |line: &str| -> Option<(String, String)> {
            let line = line.trim();
            let (key, value) = match line.strip_prefix(['\'', '"']) {
                // A quoted key (`'@scope/name':`).
                Some(rest) => {
                    let quote = line.chars().next()?;
                    let end = rest.find(quote)?;
                    (
                        &rest[..end],
                        rest[end + 1..].trim_start().strip_prefix(':')?,
                    )
                }
                None => line.split_once(':')?,
            };
            Some((
                key.trim().to_string(),
                value.trim().trim_matches(['\'', '"']).to_string(),
            ))
        };
        let indent = |line: &str| line.len() - line.trim_start().len();
        // With `importers:`, the importer's block; without (the form of
        // a single package), the top level.
        let has_importers = text.lines().any(|l| l == "importers:");
        let mut in_importers = false;
        let mut in_importer: Option<usize> =
            (!has_importers).then_some(0).filter(|_| importer == ".");
        let mut table: Option<usize> = None;
        let mut name: Option<(usize, String)> = None;
        for line in text.lines() {
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            let depth = indent(line);
            let Some((key, value)) = key_of(line) else {
                continue;
            };
            if has_importers {
                if depth == 0 {
                    in_importers = key == "importers";
                    in_importer = None;
                    table = None;
                    continue;
                }
                if !in_importers {
                    continue;
                }
                match in_importer {
                    Some(at) if depth > at => {}
                    _ => {
                        in_importer = (key == importer).then_some(depth);
                        table = None;
                        continue;
                    }
                }
            }
            let Some(base) = in_importer else {
                continue;
            };
            match table {
                Some(at) if depth > at => {}
                _ => {
                    let is_table = TABLES.contains(&key.as_str())
                        && value.is_empty()
                        && (has_importers || depth == base);
                    table = is_table.then_some(depth);
                    name = None;
                    continue;
                }
            }
            match &name {
                // Under a name: its `version:`.
                Some((at, dep)) if depth > *at => {
                    if key == "version" {
                        if let Some(version) = pnpm_version(&value) {
                            self.by_name.insert(dep.clone(), version);
                        }
                    }
                }
                _ => {
                    if value.is_empty() {
                        name = Some((depth, key));
                    } else {
                        // The older form: the version beside the name.
                        name = None;
                        if let Some(version) = pnpm_version(&value) {
                            self.by_name.insert(key, version);
                        }
                    }
                }
            }
        }
    }

    fn yarn(&mut self, text: &str) {
        let mut patterns: Vec<(String, String)> = Vec::new();
        for line in text.lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if !line.starts_with(' ') {
                // `"a@^1", a@~1.2:` (classic) or `"a@npm:^1, a@npm:~1.2":`
                // (Berry).
                patterns.clear();
                let header = line.trim_end_matches(':');
                for pattern in header.split(',') {
                    let pattern = pattern.trim().trim_matches('"');
                    let Some(at) = pattern.char_indices().skip(1).find(|(_, c)| *c == '@') else {
                        continue;
                    };
                    let (name, spec) = (&pattern[..at.0], &pattern[at.0 + 1..]);
                    let spec = spec.strip_prefix("npm:").unwrap_or(spec);
                    patterns.push((name.to_string(), spec.to_string()));
                }
                continue;
            }
            let entry = line.trim();
            let version = entry
                .strip_prefix("version ")
                .or_else(|| entry.strip_prefix("version:"))
                .map(|v| v.trim().trim_matches('"'));
            if let Some(version) = version {
                for (name, spec) in patterns.drain(..) {
                    // One version of a name: what its ranges share. With
                    // several, the name alone says nothing.
                    match self.by_name.get(&name) {
                        Some(known) if known != version => {
                            self.by_name.insert(name.clone(), String::new());
                        }
                        _ => {
                            self.by_name.insert(name.clone(), version.to_string());
                        }
                    }
                    self.by_spec.insert((name, spec), version.to_string());
                }
            }
        }
        self.by_name.retain(|_, v| !v.is_empty());
    }

    fn bun(&mut self, text: &str) {
        let mut in_packages = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("\"packages\"") {
                in_packages = true;
                continue;
            }
            if !in_packages {
                continue;
            }
            // `"name": ["name@1.2.3", ...`
            let Some(rest) = trimmed.strip_prefix('"') else {
                continue;
            };
            let Some((key, rest)) = rest.split_once('"') else {
                continue;
            };
            let Some(rest) = rest.trim_start().strip_prefix(':') else {
                continue;
            };
            let Some(rest) = rest.trim_start().strip_prefix('[') else {
                continue;
            };
            let Some(resolved) = rest.trim_start().strip_prefix('"') else {
                continue;
            };
            let resolved = resolved.split('"').next().unwrap_or("");
            // A package of a member's own (`member/name`) is not the
            // root's.
            if key.contains('/') && !(key.starts_with('@') && key.matches('/').count() == 1) {
                continue;
            }
            if let Some((_, version)) = resolved.rsplit_once('@') {
                let version = version.strip_prefix("npm:").unwrap_or(version);
                if version.starts_with(|c: char| c.is_ascii_digit()) {
                    self.by_name.insert(key.to_string(), version.to_string());
                }
            }
        }
    }
}

/// pnpm's version of a dependency: `1.2.3`, `1.2.3(react@18.0.0)` or the
/// older `1.2.3_react@18.0.0`; a `link:` is no version.
fn pnpm_version(value: &str) -> Option<String> {
    let value = value.trim();
    let version = value.split(['(', '_']).next().unwrap_or(value);
    let version = version.rsplit('/').next().unwrap_or(version);
    version
        .starts_with(|c: char| c.is_ascii_digit())
        .then(|| version.to_string())
}

/// The lock file that covers the package in `dir`, in the workspace at
/// `top`: the nearest one from `dir` up to `top` (`dir` alone when it is
/// outside `top`), whichever manager wrote it. `bun.lockb` is found and
/// not read.
pub fn lock_file(dir: &Path, top: &Path) -> Option<PathBuf> {
    const NAMES: [&str; 5] = [
        "pnpm-lock.yaml",
        "yarn.lock",
        "bun.lock",
        "package-lock.json",
        "npm-shrinkwrap.json",
    ];
    let folders: Vec<&Path> = if dir.starts_with(top) {
        dir.ancestors().take_while(|a| a.starts_with(top)).collect()
    } else {
        vec![dir]
    };
    folders.into_iter().find_map(|folder| {
        NAMES
            .iter()
            .map(|name| folder.join(name))
            .find(|path| path.is_file())
    })
}

/// The lock that covers the package in `dir`, read.
pub fn lock_for(dir: &Path, top: &Path) -> Option<Lock> {
    let path = lock_file(dir, top)?;
    let text = std::fs::read_to_string(&path).ok()?;
    let importer = dir
        .strip_prefix(path.parent()?)
        .ok()?
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/");
    Some(Lock::parse(path.file_name()?.to_str()?, &text, &importer))
}

/// The version of `name` installed for the package in `dir`: the
/// `version` of `node_modules/<name>/package.json` there or in a folder
/// above (a workspace hoists to its root).
pub fn in_node_modules(dir: &Path, name: &str) -> Option<String> {
    dir.ancestors().find_map(|folder| {
        let file = folder.join("node_modules").join(name).join("package.json");
        let text = std::fs::read_to_string(file).ok()?;
        let json: Value = serde_json::from_str(&text).ok()?;
        json.get("version")?.as_str().map(str::to_string)
    })
}

/// Whether anything is installed for the package in `dir` at all (a
/// `node_modules` there or above).
pub fn has_node_modules(dir: &Path) -> bool {
    dir.ancestors().any(|f| f.join("node_modules").is_dir())
}

/// The names installed for the package in `dir` (its own `node_modules`
/// and the folders' above), scoped ones as `@scope/name`, sorted.
pub fn installed_names(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let list = |folder: &Path| -> Vec<String> {
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.'))
            .collect()
    };
    for folder in dir.ancestors() {
        let modules = folder.join("node_modules");
        for name in list(&modules) {
            if name.starts_with('@') {
                for inner in list(&modules.join(&name)) {
                    names.push(format!("{name}/{inner}"));
                }
            } else {
                names.push(name);
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

/// The workspace's own packages, for the package in `dir` of the
/// workspace on `top`: the members of the npm, Yarn, pnpm or Bun workspace
/// it is in (the nearest folder up to `top` whose `package.json` has
/// `workspaces`, or that has a `pnpm-workspace.yaml`) with that root's own
/// name, and the names `node_modules` links to a folder outside any
/// `node_modules` (a member, `npm link`, a `file:` dependency). pnpm's
/// links into its own store are not such. Members are found by the
/// patterns' plain forms (`packages/*`, `packages/**`, a folder); a
/// pattern's `!` exclusions are not read.
pub fn own_packages(dir: &Path, top: &Path) -> Vec<String> {
    let within: Vec<&Path> = if dir.starts_with(top) {
        dir.ancestors().take_while(|a| a.starts_with(top)).collect()
    } else {
        vec![dir]
    };
    let name_of = |folder: &Path| -> Option<String> {
        let text = std::fs::read_to_string(folder.join("package.json")).ok()?;
        let json: Value = serde_json::from_str(&text).ok()?;
        json.get("name")?.as_str().map(str::to_string)
    };
    let mut names = Vec::new();
    let root = within.iter().find_map(|folder| {
        let patterns = workspace_patterns(folder);
        (!patterns.is_empty()).then(|| (folder.to_path_buf(), patterns))
    });
    if let Some((root, patterns)) = root {
        names.extend(name_of(&root));
        for pattern in patterns.iter().filter(|p| !p.starts_with('!')) {
            let pattern = pattern.trim_start_matches("./").trim_end_matches('/');
            let base = pattern
                .trim_end_matches("/**")
                .trim_end_matches("/*")
                .trim_end_matches('*');
            let members: Vec<PathBuf> = if base.len() < pattern.len() {
                std::fs::read_dir(root.join(base))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect()
            } else {
                vec![root.join(pattern)]
            };
            names.extend(members.iter().filter_map(|m| name_of(m)));
        }
    }
    // Links out of `node_modules`.
    let linked = |link: &Path| {
        std::fs::symlink_metadata(link).is_ok_and(|m| m.file_type().is_symlink())
            && std::fs::canonicalize(link)
                .is_ok_and(|real| !real.components().any(|c| c.as_os_str() == "node_modules"))
    };
    for folder in &within {
        let modules = folder.join("node_modules");
        for entry in std::fs::read_dir(&modules).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('@') {
                for inner in std::fs::read_dir(entry.path())
                    .into_iter()
                    .flatten()
                    .flatten()
                {
                    if linked(&inner.path()) {
                        let inner = inner.file_name().to_string_lossy().into_owned();
                        names.push(format!("{name}/{inner}"));
                    }
                }
            } else if !name.starts_with('.') && linked(&entry.path()) {
                names.push(name);
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

/// A workspace root's member patterns: `package.json`'s `workspaces`
/// (a list, or Yarn's `{"packages": [...]}`) and `pnpm-workspace.yaml`'s
/// `packages` list.
fn workspace_patterns(folder: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(json) = std::fs::read_to_string(folder.join("package.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    {
        let list = match json.get("workspaces") {
            Some(Value::Array(list)) => Some(list),
            Some(Value::Object(o)) => o.get("packages").and_then(Value::as_array),
            _ => None,
        };
        out.extend(
            list.into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string),
        );
    }
    if let Ok(text) = std::fs::read_to_string(folder.join("pnpm-workspace.yaml")) {
        let mut in_packages = false;
        for line in text.lines() {
            let body = line.trim();
            if !line.starts_with([' ', '\t', '-']) && !body.is_empty() {
                in_packages = body.trim_end() == "packages:";
                continue;
            }
            if let Some(item) = body.strip_prefix('-').filter(|_| in_packages) {
                out.push(item.trim().trim_matches(['"', '\'']).to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn npms_lock_in_its_three_versions() {
        let v3 = r#"{"name": "root", "lockfileVersion": 3, "packages": {
            "": {"name": "root", "dependencies": {"a": "^1"}},
            "node_modules/a": {"version": "1.4.0"},
            "node_modules/@scope/b": {"version": "2.0.1"},
            "node_modules/a/node_modules/c": {"version": "0.1.0"},
            "packages/app": {"name": "app"},
            "packages/app/node_modules/a": {"version": "3.0.0"},
            "node_modules/app": {"resolved": "packages/app", "link": true}}}"#;
        let root = Lock::parse("package-lock.json", v3, "");
        assert_eq!(root.resolved("a", "^1"), Some("1.4.0"));
        assert_eq!(root.resolved("@scope/b", "*"), Some("2.0.1"));
        assert_eq!(root.resolved("c", "*"), None, "a dependency's own");
        assert_eq!(root.resolved("app", "*"), None, "a link has no version");
        // A member's own copy wins over the hoisted one.
        let app = Lock::parse("package-lock.json", v3, "packages/app");
        assert_eq!(app.resolved("a", "^3"), Some("3.0.0"));
        assert_eq!(app.resolved("@scope/b", "*"), Some("2.0.1"));
        let v1 = r#"{"lockfileVersion": 1, "dependencies": {"a": {"version": "1.0.0",
            "dependencies": {"c": {"version": "9.9.9"}}}}}"#;
        let old = Lock::parse("npm-shrinkwrap.json", v1, "");
        assert_eq!(old.resolved("a", "*"), Some("1.0.0"));
        assert_eq!(old.resolved("c", "*"), None);
        assert!(Lock::parse("package-lock.json", "{", "").is_empty());
    }

    #[test]
    fn pnpms_lock_with_importers_and_without() {
        let v9 = "lockfileVersion: '9.0'\n\nsettings:\n  autoInstallPeers: true\n\nimporters:\n\n  .:\n    dependencies:\n      left-pad:\n        specifier: ^1.3.0\n        version: 1.3.0\n      '@scope/ui':\n        specifier: ^2\n        version: 2.1.0(react@18.3.1)\n    devDependencies:\n      typescript:\n        specifier: ~5.9.3\n        version: 5.9.3\n\n  packages/app:\n    dependencies:\n      left-pad:\n        specifier: ^1.1.0\n        version: 1.1.3\n      shared:\n        specifier: workspace:*\n        version: link:../shared\n\npackages:\n\n  left-pad@1.3.0:\n    resolution: {integrity: sha512-x}\n    version: 9.9.9\n";
        let root = Lock::parse("pnpm-lock.yaml", v9, "");
        assert_eq!(root.resolved("left-pad", "^1.3.0"), Some("1.3.0"));
        assert_eq!(root.resolved("@scope/ui", "^2"), Some("2.1.0"));
        assert_eq!(root.resolved("typescript", "~5.9.3"), Some("5.9.3"));
        assert_eq!(root.resolved("shared", "workspace:*"), None);
        let app = Lock::parse("pnpm-lock.yaml", v9, "packages/app");
        assert_eq!(app.resolved("left-pad", "^1.1.0"), Some("1.1.3"));
        assert_eq!(app.resolved("shared", "workspace:*"), None, "a link");
        assert_eq!(app.resolved("typescript", "*"), None);
        // The older single-package form.
        let v5 = "lockfileVersion: 5.4\n\nspecifiers:\n  left-pad: ^1.3.0\n  ui: ^2\n\ndependencies:\n  left-pad: 1.3.0\n\ndevDependencies:\n  ui: 2.1.0_react@17.0.2\n\npackages:\n\n  /left-pad/1.3.0:\n    resolution: {integrity: sha512-x}\n    dev: false\n";
        let old = Lock::parse("pnpm-lock.yaml", v5, "");
        assert_eq!(old.resolved("left-pad", "^1.3.0"), Some("1.3.0"));
        assert_eq!(old.resolved("ui", "^2"), Some("2.1.0"));
        assert_eq!(old.resolved("resolution", "*"), None);
    }

    #[test]
    fn yarns_lock_classic_and_berry() {
        let classic = "# yarn lockfile v1\n\n\n\"@scope/b@^2.0.0\":\n  version \"2.0.1\"\n  resolved \"https://registry.yarnpkg.com/x\"\n\na@^1.0.0, a@^1.2.0:\n  version \"1.4.0\"\n  dependencies:\n    c \"^0.1.0\"\n\na@^3.0.0:\n  version \"3.0.0\"\n\nc@^0.1.0:\n  version \"0.1.5\"\n";
        let lock = Lock::parse("yarn.lock", classic, "");
        assert_eq!(lock.resolved("a", "^1.2.0"), Some("1.4.0"));
        assert_eq!(lock.resolved("a", "^3.0.0"), Some("3.0.0"));
        // Two versions of one name: only the range asked for tells.
        assert_eq!(lock.resolved("a", "^2"), None);
        assert_eq!(lock.resolved("@scope/b", "^2.0.0"), Some("2.0.1"));
        // One version of a name answers whatever the range's spelling.
        assert_eq!(lock.resolved("c", "0.1.x"), Some("0.1.5"));
        let berry = "__metadata:\n  version: 8\n  cacheKey: 10c0\n\n\"a@npm:^1.0.0, a@npm:^1.2.0\":\n  version: 1.4.0\n  resolution: \"a@npm:1.4.0\"\n  checksum: 10c0/abc\n  languageName: node\n  linkType: hard\n\n\"@scope/b@npm:^2.0.0\":\n  version: 2.0.1\n  resolution: \"@scope/b@npm:2.0.1\"\n";
        let lock = Lock::parse("yarn.lock", berry, "");
        assert_eq!(lock.resolved("a", "^1.0.0"), Some("1.4.0"));
        assert_eq!(lock.resolved("@scope/b", "^2.0.0"), Some("2.0.1"));
    }

    #[test]
    fn buns_text_lock() {
        let text = "{\n  \"lockfileVersion\": 1,\n  \"workspaces\": {\n    \"\": {\n      \"name\": \"root\",\n      \"dependencies\": {\n        \"left-pad\": \"^1.3.0\",\n      },\n    },\n  },\n  \"packages\": {\n    \"left-pad\": [\"left-pad@1.3.0\", \"\", {}, \"sha512-x\"],\n\n    \"@scope/b\": [\"@scope/b@2.0.1\", \"\", { \"dependencies\": { \"c\": \"^1\" } }, \"sha512-y\"],\n\n    \"app/left-pad\": [\"left-pad@1.1.3\", \"\", {}, \"sha512-z\"],\n\n    \"shared\": [\"shared@workspace:packages/shared\"],\n  }\n}\n";
        let lock = Lock::parse("bun.lock", text, "");
        assert_eq!(lock.resolved("left-pad", "^1.3.0"), Some("1.3.0"));
        assert_eq!(lock.resolved("@scope/b", "*"), Some("2.0.1"));
        assert_eq!(lock.resolved("shared", "workspace:*"), None);
        assert!(Lock::parse("bun.lockb", "\0\0", "").is_empty());
    }

    #[test]
    fn what_is_installed_is_read_from_node_modules() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let put = |folder: &str, version: &str| {
            let d = root.join(folder);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(
                d.join("package.json"),
                format!(r#"{{"name": "x", "version": "{version}"}}"#),
            )
            .unwrap();
        };
        put("node_modules/a", "1.4.0");
        put("node_modules/@scope/b", "2.0.1");
        put("packages/app/node_modules/a", "3.0.0");
        std::fs::create_dir_all(root.join("node_modules/.bin")).unwrap();
        let app = root.join("packages/app");
        assert_eq!(in_node_modules(root, "a").as_deref(), Some("1.4.0"));
        assert_eq!(in_node_modules(&app, "a").as_deref(), Some("3.0.0"));
        // Hoisted to the root.
        assert_eq!(in_node_modules(&app, "@scope/b").as_deref(), Some("2.0.1"));
        assert_eq!(in_node_modules(root, "nothing"), None);
        assert!(has_node_modules(&app) && has_node_modules(root));
        assert_eq!(installed_names(&app), ["@scope/b", "a"]);
        // The nearest lock file, read for the member.
        std::fs::write(
            root.join("package-lock.json"),
            r#"{"packages": {"node_modules/a": {"version": "1.4.0"},
                "packages/app/node_modules/a": {"version": "3.0.0"}}}"#,
        )
        .unwrap();
        assert_eq!(lock_file(&app, root), Some(root.join("package-lock.json")));
        let lock = lock_for(&app, root).unwrap();
        assert_eq!(lock.file, "package-lock.json");
        assert_eq!(lock.resolved("a", "*"), Some("3.0.0"));
        assert_eq!(
            lock_for(root, root).unwrap().resolved("a", "*"),
            Some("1.4.0")
        );
        let empty = tempfile::tempdir().unwrap();
        assert!(lock_file(empty.path(), empty.path()).is_none());
    }

    fn on_path(name: &str) -> bool {
        weep_toolchain::find_on(name, std::env::var_os("PATH").as_deref()).is_some()
    }

    /// A package manager started in `dir` with a scratch home and scratch
    /// caches: nothing of the user's is read or written.
    fn manager(program: &str, args: &[&str], dir: &Path, scratch: &Path) -> bool {
        let sub = |name: &str| {
            let d = scratch.join(name);
            std::fs::create_dir_all(&d).unwrap();
            d
        };
        // By its whole path: Windows starts a bare name only as an `.exe`,
        // and the managers are `.cmd` files there.
        let found = weep_toolchain::find_on(program, std::env::var_os("PATH").as_deref())
            .unwrap_or_else(|| program.into());
        let out = std::process::Command::new(found)
            .args(args)
            .current_dir(dir)
            .env("HOME", sub("home"))
            .env("USERPROFILE", sub("home"))
            .env("npm_config_cache", sub("npm-cache"))
            .env("XDG_CACHE_HOME", sub("cache"))
            .env("XDG_CONFIG_HOME", sub("config"))
            .env("XDG_DATA_HOME", sub("data"))
            .env("XDG_STATE_HOME", sub("state"))
            .env("YARN_CACHE_FOLDER", sub("yarn-cache"))
            .env("BUN_INSTALL_CACHE_DIR", sub("bun-cache"))
            .env("npm_config_update_notifier", "false")
            .env("npm_config_fund", "false")
            .env("npm_config_audit", "false")
            .env("CI", "1")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap_or_else(|e| panic!("{program}: {e}"));
        if !out.status.success() {
            eprintln!(
                "{program} {args:?}: {}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        out.status.success()
    }

    /// The real npm, with no network: a package packed and installed from
    /// its tarball, in a workspace's member. What npm wrote is what the
    /// readers read. Skipped without npm.
    #[test]
    fn real_npm_installs_what_the_readers_read() {
        if !on_path("npm") || !on_path("node") {
            eprintln!("skipped: no node and npm on PATH");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let write = |file: &str, text: &str| {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "dep/package.json",
            r#"{"name": "dep", "version": "1.2.3", "main": "index.js"}"#,
        );
        write("dep/index.js", "module.exports = 1;\n");
        assert!(manager(
            "npm",
            &["pack", "--pack-destination", ".."],
            &root.join("dep"),
            scratch.path()
        ));
        assert!(root.join("dep-1.2.3.tgz").is_file());
        write(
            "ws/package.json",
            r#"{"name": "ws", "version": "1.0.0", "private": true, "workspaces": ["packages/*"],
                "dependencies": {"dep": "file:../dep-1.2.3.tgz"}}"#,
        );
        write(
            "ws/packages/app/package.json",
            r#"{"name": "app", "version": "0.1.0", "dependencies": {"dep": "file:../../../dep-1.2.3.tgz"}}"#,
        );
        let ws = root.join("ws");
        assert!(manager(
            "npm",
            &["install", "--offline"],
            &ws,
            scratch.path()
        ));
        let app = ws.join("packages/app");
        // Installed: hoisted to the workspace's root, found from the member.
        assert_eq!(in_node_modules(&ws, "dep").as_deref(), Some("1.2.3"));
        assert_eq!(in_node_modules(&app, "dep").as_deref(), Some("1.2.3"));
        assert!(installed_names(&app).contains(&"dep".to_string()));
        assert!(has_node_modules(&app));
        // Locked: npm's own lock, for the root and for the member.
        assert_eq!(lock_file(&app, &root), Some(ws.join("package-lock.json")));
        let lock = lock_for(&app, &root).unwrap();
        assert_eq!(lock.file, "package-lock.json");
        assert_eq!(lock.resolved("dep", "*"), Some("1.2.3"));
        assert_eq!(
            lock_for(&ws, &root).unwrap().resolved("dep", "*"),
            Some("1.2.3")
        );
        // The member itself is a link, which has no version.
        assert_eq!(lock.resolved("app", "*"), None);
        // And npm is the manager detected, by its lock.
        let detected = weep_run::node::package_manager(&app, &root);
        assert_eq!(
            (detected.manager.name(), detected.from.as_str()),
            ("npm", "package-lock.json")
        );
    }

    /// Each manager's real lock file for one registry package, read by
    /// its reader. Needs the network (the registry) and the managers:
    /// `WEEP_NPM_ONLINE=1`, with pnpm, yarn and bun through `nix-shell -p
    /// pnpm yarn bun`; whichever is absent is skipped.
    #[test]
    fn real_lock_files_of_every_manager() {
        if std::env::var_os("WEEP_NPM_ONLINE").is_none() {
            eprintln!("skipped: set WEEP_NPM_ONLINE=1 to install from registry.npmjs.org");
            return;
        }
        let cases: [(&str, &[&str], &str); 4] = [
            ("npm", &["install"], "package-lock.json"),
            ("pnpm", &["install"], "pnpm-lock.yaml"),
            ("yarn", &["install"], "yarn.lock"),
            ("bun", &["install", "--save-text-lockfile"], "bun.lock"),
        ];
        for (program, args, file) in cases {
            if !on_path(program) {
                eprintln!("skipped: no {program} on PATH");
                continue;
            }
            let dir = tempfile::tempdir().unwrap();
            let scratch = tempfile::tempdir().unwrap();
            let root = std::fs::canonicalize(dir.path()).unwrap();
            std::fs::write(
                root.join("package.json"),
                r#"{"name": "fixture", "version": "1.0.0", "private": true,
                    "dependencies": {"left-pad": "^1.1.0", "@types/left-pad": "1.2.0"}}"#,
            )
            .unwrap();
            assert!(manager(program, args, &root, scratch.path()), "{program}");
            let lock = lock_for(&root, &root).unwrap_or_else(|| panic!("{program}: no lock"));
            assert_eq!(lock.file, file, "{program}");
            assert_eq!(
                lock.resolved("left-pad", "^1.1.0"),
                Some("1.3.0"),
                "{program}"
            );
            assert_eq!(
                lock.resolved("@types/left-pad", "1.2.0"),
                Some("1.2.0"),
                "{program}"
            );
            assert_eq!(
                in_node_modules(&root, "left-pad").as_deref(),
                Some("1.3.0"),
                "{program}"
            );
            assert_eq!(
                weep_run::node::package_manager(&root, &root).manager.name(),
                program
            );
        }
    }
    /// The workspace's own packages are never the public registry's to
    /// be asked about: its members, and what `node_modules` links to
    /// outside any `node_modules`.
    #[cfg(unix)]
    #[test]
    fn a_workspaces_own_packages_are_its_members_and_links() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("work");
        let write = |path: &Path, text: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            &root.join("package.json"),
            r#"{"name": "@acme/root", "workspaces": ["packages/*", "tools/cli"]}"#,
        );
        write(
            &root.join("packages/utils/package.json"),
            r#"{"name": "@acme/utils"}"#,
        );
        write(
            &root.join("packages/web/package.json"),
            r#"{"name": "acme-web"}"#,
        );
        write(
            &root.join("tools/cli/package.json"),
            r#"{"name": "acme-cli"}"#,
        );
        // `npm link` to a folder of its own; pnpm's link into its store.
        write(
            &dir.path().join("linked/package.json"),
            r#"{"name": "mine"}"#,
        );
        write(
            &root.join("node_modules/.pnpm/left-pad@1.3.0/node_modules/left-pad/package.json"),
            r#"{"name": "left-pad"}"#,
        );
        std::fs::create_dir_all(root.join("node_modules/@acme")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("linked"), root.join("node_modules/mine"))
            .unwrap();
        std::os::unix::fs::symlink(
            root.join("node_modules/.pnpm/left-pad@1.3.0/node_modules/left-pad"),
            root.join("node_modules/left-pad"),
        )
        .unwrap();
        std::os::unix::fs::symlink(
            root.join("packages/utils"),
            root.join("node_modules/@acme/utils"),
        )
        .unwrap();
        let own = own_packages(&root.join("packages/web"), &root);
        assert_eq!(
            own,
            ["@acme/root", "@acme/utils", "acme-cli", "acme-web", "mine"]
        );
        // pnpm's list, and nothing above the workspace's root is read.
        let pnpm = dir.path().join("pnpm");
        write(
            &pnpm.join("pnpm-workspace.yaml"),
            "packages:\n  - 'libs/**'\n  - \"!**/test/**\"\n",
        );
        write(&pnpm.join("libs/a/package.json"), r#"{"name": "a-lib"}"#);
        assert_eq!(own_packages(&pnpm.join("libs/a"), &pnpm), ["a-lib"]);
        assert_eq!(
            own_packages(&pnpm.join("libs/a"), &pnpm.join("libs/a")),
            Vec::<String>::new()
        );
    }
}
