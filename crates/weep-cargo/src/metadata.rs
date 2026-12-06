//! `cargo metadata` as the Cargo tool's model: the workspace's member
//! packages with their targets, features and direct dependencies.
//!
//! It runs with `--no-deps`: the members and what their manifests declare,
//! read without resolving the dependency graph, so no lockfile is written
//! and no registry or network is touched (RustRover runs the full resolve
//! with `--all-features --filter-platform <host>`; WEEP needs neither:
//! features are computed by [`crate::features`] from the declarations, and
//! `--filter-platform` filters only the resolve). Checked against cargo
//! 1.95.0's output (`metadata` format version 1).

use crate::command::CargoCommand;
use crate::job::Job;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A workspace as `cargo metadata` describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub root: PathBuf,
    pub target_directory: PathBuf,
    /// The members, in the order cargo lists `workspace_members`.
    pub packages: Vec<Package>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    /// Cargo's package id (`path+file:///w/core#probe-core@0.2.0`).
    pub id: String,
    pub name: String,
    pub version: String,
    pub edition: String,
    pub manifest_path: PathBuf,
    /// Selected by a cargo command without `--package` run where `cargo
    /// metadata` ran: in the workspace root, `workspace.default-members`
    /// (every member when there are none); in a member's directory, that
    /// member alone (cargo 1.95 answers so).
    pub default_member: bool,
    pub targets: Vec<Target>,
    /// `[features]` as written, plus one `name = ["dep:name"]` per optional
    /// dependency no feature names with `dep:` (cargo's implicit features).
    pub features: BTreeMap<String, Vec<String>>,
    pub dependencies: Vec<Dependency>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TargetKind {
    Lib,
    ProcMacro,
    Bin,
    Example,
    Test,
    Bench,
    /// `build.rs` (cargo's `custom-build`).
    BuildScript,
}

impl TargetKind {
    /// From cargo's `kind` list: `lib`, `rlib`, `dylib`, `cdylib`,
    /// `staticlib`, `proc-macro`, `bin`, `example`, `test`, `bench`,
    /// `custom-build`.
    fn from_kinds(kinds: &[String]) -> Option<TargetKind> {
        kinds.iter().find_map(|k| {
            Some(match k.as_str() {
                "lib" | "rlib" | "dylib" | "cdylib" | "staticlib" => TargetKind::Lib,
                "proc-macro" => TargetKind::ProcMacro,
                "bin" => TargetKind::Bin,
                "example" => TargetKind::Example,
                "test" => TargetKind::Test,
                "bench" => TargetKind::Bench,
                "custom-build" => TargetKind::BuildScript,
                _ => return None,
            })
        })
    }

    /// The word cargo's selectors and the Cargo tool use.
    pub fn label(self) -> &'static str {
        match self {
            TargetKind::Lib => "lib",
            TargetKind::ProcMacro => "proc-macro",
            TargetKind::Bin => "bin",
            TargetKind::Example => "example",
            TargetKind::Test => "test",
            TargetKind::Bench => "bench",
            TargetKind::BuildScript => "build script",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub name: String,
    pub kind: TargetKind,
    /// Cargo's own kinds (`["cdylib", "rlib"]`, ...).
    pub kinds: Vec<String>,
    pub crate_types: Vec<String>,
    pub src_path: PathBuf,
    pub edition: String,
    /// `required-features`: features of its package it builds only with.
    pub required_features: Vec<String>,
    /// Built by `cargo test` by default.
    pub test: bool,
    pub doctest: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DependencyKind {
    Normal,
    Dev,
    Build,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dependency {
    /// The package's own name.
    pub name: String,
    /// `rename = { package = ... }`: the name the manifest gives it.
    pub rename: Option<String>,
    pub req: String,
    pub kind: DependencyKind,
    pub optional: bool,
    pub uses_default_features: bool,
    pub features: Vec<String>,
    /// A `[target.'cfg(...)'.dependencies]` platform.
    pub target: Option<String>,
    /// A path dependency's directory.
    pub path: Option<PathBuf>,
    /// `registry+https://...`, `git+...`; `None` for a path dependency.
    pub source: Option<String>,
}

impl Dependency {
    /// The name features use for it (`dep:key`, `key/feature`): its rename
    /// or its package name, as written in the manifest.
    pub fn key(&self) -> &str {
        self.rename.as_deref().unwrap_or(&self.name)
    }
}

impl Package {
    /// The directory of its `Cargo.toml`.
    pub fn dir(&self) -> &Path {
        self.manifest_path.parent().unwrap_or(Path::new(""))
    }

    pub fn target(&self, kind: TargetKind, name: &str) -> Option<&Target> {
        self.targets
            .iter()
            .find(|t| t.kind == kind && t.name == name)
    }

    /// The library target (lib or proc-macro).
    pub fn lib(&self) -> Option<&Target> {
        self.targets
            .iter()
            .find(|t| matches!(t.kind, TargetKind::Lib | TargetKind::ProcMacro))
    }

    /// Targets grouped as the Cargo tool lists them: by kind, then name.
    pub fn sorted_targets(&self) -> Vec<&Target> {
        let mut targets: Vec<&Target> = self.targets.iter().collect();
        targets.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
        targets
    }

    /// Its dependencies of `kind`, sorted by key.
    pub fn dependencies_of(&self, kind: DependencyKind) -> Vec<&Dependency> {
        let mut deps: Vec<&Dependency> = self
            .dependencies
            .iter()
            .filter(|d| d.kind == kind)
            .collect();
        deps.sort_by(|a, b| a.key().cmp(b.key()));
        deps
    }
}

impl Workspace {
    pub fn package(&self, name: &str) -> Option<&Package> {
        self.packages.iter().find(|p| p.name == name)
    }

    /// The member `dependency` (of `package`) is, when it is one: a path
    /// dependency on a member's directory.
    pub fn member_of(&self, dependency: &Dependency) -> Option<&Package> {
        let path = dependency.path.as_ref()?;
        self.packages
            .iter()
            .find(|p| p.dir() == path.as_path() && p.name == dependency.name)
    }

    /// The package whose directory holds `file` (the innermost one, for a
    /// member nested in another's directory).
    pub fn package_of_file(&self, file: &Path) -> Option<&Package> {
        self.packages
            .iter()
            .filter(|p| file.starts_with(p.dir()))
            .max_by_key(|p| p.dir().components().count())
    }

    /// The target whose root source file is `file`.
    pub fn target_of_file(&self, file: &Path) -> Option<(&Package, &Target)> {
        self.packages.iter().find_map(|p| {
            p.targets
                .iter()
                .find(|t| t.src_path == file)
                .map(|t| (p, t))
        })
    }
}

// The JSON, as cargo 1.95.0 writes it with `--format-version 1`.

#[derive(Deserialize)]
struct RawMetadata {
    packages: Vec<RawPackage>,
    workspace_members: Vec<String>,
    #[serde(default)]
    workspace_default_members: Option<Vec<String>>,
    workspace_root: PathBuf,
    target_directory: PathBuf,
}

#[derive(Deserialize)]
struct RawPackage {
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    edition: String,
    manifest_path: PathBuf,
    #[serde(default)]
    targets: Vec<RawTarget>,
    #[serde(default)]
    features: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    dependencies: Vec<RawDependency>,
}

#[derive(Deserialize)]
struct RawTarget {
    name: String,
    #[serde(default)]
    kind: Vec<String>,
    #[serde(default)]
    crate_types: Vec<String>,
    src_path: PathBuf,
    #[serde(default)]
    edition: String,
    #[serde(default, rename = "required-features")]
    required_features: Vec<String>,
    #[serde(default = "yes")]
    test: bool,
    #[serde(default)]
    doctest: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
struct RawDependency {
    name: String,
    #[serde(default)]
    rename: Option<String>,
    #[serde(default)]
    req: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    optional: bool,
    #[serde(default = "yes")]
    uses_default_features: bool,
    #[serde(default)]
    features: Vec<String>,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    source: Option<String>,
}

/// The command that reads the workspace holding `dir` (a directory with a
/// `Cargo.toml`, or below one). Colours off so an error reads as text.
pub fn command(dir: &Path) -> CargoCommand {
    CargoCommand::cargo(dir, &["metadata", "--format-version", "1", "--no-deps"])
        .env("CARGO_TERM_COLOR", "never")
}

/// `cargo metadata`'s output as a [`Workspace`].
pub fn parse(json: &str) -> Result<Workspace, String> {
    let raw: RawMetadata =
        serde_json::from_str(json).map_err(|e| format!("cargo metadata: {e}"))?;
    let defaults = raw.workspace_default_members.as_ref();
    let mut by_id: BTreeMap<String, RawPackage> = raw
        .packages
        .into_iter()
        .map(|p| (p.id.clone(), p))
        .collect();
    let packages = raw
        .workspace_members
        .iter()
        .filter_map(|id| by_id.remove(id))
        .map(|p| package(p, defaults))
        .collect();
    Ok(Workspace {
        root: raw.workspace_root,
        target_directory: raw.target_directory,
        packages,
    })
}

fn package(raw: RawPackage, defaults: Option<&Vec<String>>) -> Package {
    let dependencies: Vec<Dependency> = raw
        .dependencies
        .into_iter()
        .map(|d| Dependency {
            name: d.name,
            rename: d.rename,
            req: d.req,
            kind: match d.kind.as_deref() {
                Some("dev") => DependencyKind::Dev,
                Some("build") => DependencyKind::Build,
                _ => DependencyKind::Normal,
            },
            optional: d.optional,
            uses_default_features: d.uses_default_features,
            features: d.features,
            target: d.target,
            path: d.path,
            source: d.source,
        })
        .collect();
    let mut features = raw.features;
    // Cargo 1.95 lists the implicit features itself; older ones did not.
    let named_with_dep: Vec<String> = features
        .values()
        .flatten()
        .filter_map(|e| e.strip_prefix("dep:").map(str::to_string))
        .collect();
    for dep in dependencies.iter().filter(|d| d.optional) {
        let key = dep.key().to_string();
        if !named_with_dep.contains(&key) && !features.contains_key(&key) {
            features.insert(key.clone(), vec![format!("dep:{key}")]);
        }
    }
    Package {
        default_member: defaults.is_none_or(|d| d.contains(&raw.id)),
        id: raw.id,
        name: raw.name,
        version: raw.version,
        edition: raw.edition,
        manifest_path: raw.manifest_path,
        targets: raw
            .targets
            .into_iter()
            .filter_map(|t| {
                Some(Target {
                    kind: TargetKind::from_kinds(&t.kind)?,
                    name: t.name,
                    kinds: t.kind,
                    crate_types: t.crate_types,
                    src_path: t.src_path,
                    edition: t.edition,
                    required_features: t.required_features,
                    test: t.test,
                    doctest: t.doctest,
                })
            })
            .collect(),
        features,
        dependencies,
    }
}

/// Runs `cargo metadata` for the workspace at `dir` and waits for it.
pub fn load_blocking(dir: &Path) -> Result<Workspace, String> {
    let out = command(dir).output()?;
    if !out.success {
        return Err(out.failure());
    }
    parse(&out.stdout)
}

/// [`load_blocking`] on a worker thread; `wake` runs when the answer is in.
pub fn load(dir: &Path, wake: impl Fn() + Send + 'static) -> Job<Result<Workspace, String>> {
    let dir = dir.to_path_buf();
    Job::spawn(move || load_blocking(&dir), wake)
}

/// What a target row runs, as a `cargo` run configuration takes it: the
/// app makes it the in-memory `RunConfig` its run icons use (`type` cargo,
/// `cargoArgs`, `workingDir`) and asks `weep_run::cargo::debugs_its_target`
/// whether Debug applies; `debug` here is the same rule for these rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetRun {
    /// `run app`, `test integration`: the verb and the target, as
    /// rust-analyzer labels its runnables.
    pub name: String,
    pub cargo_args: Vec<String>,
    /// The workspace root (cargo picks the package with `--package`).
    pub working_dir: PathBuf,
    /// Leaves one executable that is what runs: a bin, an example, a test
    /// target, a lib's or bin's unit tests.
    pub debug: bool,
}

impl TargetRun {
    /// The `.fleet/run.json` row that runs it, as the in-memory
    /// configuration of a source file's run icons is: `type` cargo,
    /// `cargoArgs`, `workingDir`.
    pub fn row(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "type": "cargo",
            "cargoArgs": self.cargo_args,
            "workingDir": self.working_dir.display().to_string(),
        })
    }
}

impl Workspace {
    /// What double-clicking a target row runs: a bin or an example runs, a
    /// lib or proc-macro builds, a test target and a bench run theirs; a
    /// build script has none. `features` are the package's chosen features
    /// (see [`crate::features::FeatureState::package_args`]); a target's
    /// `required-features` are added to them, as cargo would otherwise
    /// refuse to build it.
    pub fn run_target(
        &self,
        package: &Package,
        target: &Target,
        features: &[String],
    ) -> Option<TargetRun> {
        let (verb, selector, debug) = match target.kind {
            TargetKind::Bin => ("run", "--bin", true),
            TargetKind::Example => ("run", "--example", true),
            TargetKind::Lib | TargetKind::ProcMacro => ("build", "--lib", false),
            TargetKind::Test => ("test", "--test", true),
            TargetKind::Bench => ("bench", "--bench", false),
            TargetKind::BuildScript => return None,
        };
        let mut args = vec![verb.to_string(), "--package".into(), package.name.clone()];
        args.push(selector.into());
        if selector != "--lib" {
            args.push(target.name.clone());
        }
        args.extend(with_required(features, &target.required_features));
        Some(TargetRun {
            name: format!("{verb} {}", target.name),
            cargo_args: args,
            working_dir: self.root.clone(),
            debug,
        })
    }

    /// The unit tests of a lib or bin target (`cargo test --lib`,
    /// `--bin x`); `None` for a target without them.
    pub fn test_target(
        &self,
        package: &Package,
        target: &Target,
        features: &[String],
    ) -> Option<TargetRun> {
        if !target.test {
            return None;
        }
        let mut args = vec!["test".to_string(), "--package".into(), package.name.clone()];
        match target.kind {
            TargetKind::Lib | TargetKind::ProcMacro => args.push("--lib".into()),
            TargetKind::Bin => {
                args.push("--bin".into());
                args.push(target.name.clone());
            }
            _ => return None,
        }
        args.extend(with_required(features, &target.required_features));
        Some(TargetRun {
            name: format!("test {}", target.name),
            cargo_args: args,
            working_dir: self.root.clone(),
            debug: true,
        })
    }
}

/// `features` (cargo flags for one package) with `required` added to its
/// `--features` list.
fn with_required(features: &[String], required: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut listed: Vec<String> = Vec::new();
    let mut i = 0;
    while i < features.len() {
        let arg = &features[i];
        if arg == "--features" || arg == "-F" {
            if let Some(v) = features.get(i + 1) {
                listed.extend(split_features(v));
            }
            i += 2;
            continue;
        }
        if let Some(v) = arg.strip_prefix("--features=") {
            listed.extend(split_features(v));
        } else {
            out.push(arg.clone());
        }
        i += 1;
    }
    for r in required {
        if !listed.contains(r) {
            listed.push(r.clone());
        }
    }
    if !listed.is_empty() {
        out.push("--features".into());
        out.push(listed.join(","));
    }
    out
}

fn split_features(list: &str) -> impl Iterator<Item = String> + '_ {
    list.split([',', ' '])
        .filter(|f| !f.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_features_join_the_chosen_ones() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            with_required(&[], &s(&["extra"])),
            s(&["--features", "extra"])
        );
        assert_eq!(
            with_required(
                &s(&["--no-default-features", "--features", "a,b"]),
                &s(&["b", "c"])
            ),
            s(&["--no-default-features", "--features", "a,b,c"])
        );
        assert_eq!(
            with_required(&s(&["--features=a b"]), &[]),
            s(&["--features", "a,b"])
        );
        assert!(with_required(&[], &[]).is_empty());
    }

    #[test]
    fn implicit_features_are_added_when_cargo_leaves_them_out() {
        // An older cargo's shape: no implicit feature for `opt`.
        let json = r#"{"packages":[{"id":"x","name":"x","version":"0.1.0","manifest_path":"/w/Cargo.toml",
            "features":{"f":["dep:named"]},
            "dependencies":[
              {"name":"opt","optional":true,"kind":null},
              {"name":"named","optional":true,"kind":null},
              {"name":"dev","kind":"dev","uses_default_features":false}
            ],
            "targets":[{"name":"x","kind":["cdylib","rlib"],"src_path":"/w/src/lib.rs"},
                       {"name":"odd","kind":["something-new"],"src_path":"/w/o.rs"}]}],
          "workspace_members":["x"],"workspace_root":"/w","target_directory":"/w/target"}"#;
        let ws = parse(json).unwrap();
        let p = &ws.packages[0];
        assert_eq!(p.features["opt"], vec!["dep:opt"]);
        assert!(!p.features.contains_key("named"));
        assert!(p.default_member);
        assert_eq!(p.targets.len(), 1);
        assert_eq!(p.targets[0].kind, TargetKind::Lib);
        assert_eq!(p.dependencies[2].kind, DependencyKind::Dev);
        assert!(!p.dependencies[2].uses_default_features);
        assert!(parse("{").unwrap_err().starts_with("cargo metadata"));
    }
}
