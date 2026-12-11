//! A `package.json` as a project of the build tool's tool
//! (`weep_cargo::build::Project`): the package with its scripts, and the
//! packages of its workspaces nested below it, each with its own.
//!
//! Reading starts no process: the files are read as they are. The
//! workspaces are `package.json`'s `workspaces` (an array, or an object's
//! `packages`: npm, Yarn, Bun) and `pnpm-workspace.yaml`'s `packages`,
//! each a folder or a pattern (`packages/*`, `apps/**`, `!apps/old`); a
//! folder with a `package.json` among them is a member. `node_modules`
//! and folders whose names start with a dot are never looked into.
//!
//! A script runs as Fleet's `npm` row (`weep_run::node::script_row`):
//! `command` `run`, `scripts` the script, `packageFile` the package's own
//! file, so it runs in the package's folder through the package manager
//! the project uses, detected when it starts. Its Debug starts the same
//! row under the language's debug adapter, which debugs the command line
//! and every Node process it starts (the app's `js_debug`).

use crate::manifest::Manifest;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use weep_cargo::build::{
    Action, ActionKind, Choices, Icon, Launch, Loaded, Node, Place, Project, Words,
};
use weep_run::node::{package_manager, script_row, Detected};

/// The file a project is read from.
pub const MANIFEST: &str = "package.json";

/// No more members than this are read (an estimate: a monorepo of
/// hundreds of packages would fill the tool with rows nobody scrolls).
const MEMBER_LIMIT: usize = 200;
/// How deep a `**` looks.
const GLOB_DEPTH: usize = 6;

/// What the tool says for npm's kind of project. WEEP's own words
/// (estimates).
pub const WORDS: Words = Words {
    name: "npm",
    icon: "weep/npm",
    // In the bundled JetBrains Mono (checked against its `cmap`), beside
    // cargo's filled one.
    glyph: "◇",
    units: "Packages",
    options: "More",
    empty: "Open a folder with a package.json to see its scripts",
    failed: "package.json was not read",
    loading: "Reading package.json…",
    refused: "Not changed",
};

/// One package: its folder, name, version and scripts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub dir: PathBuf,
    pub name: String,
    pub version: String,
    /// Each script's name and command line, in the file's order.
    pub scripts: Vec<(String, String)>,
}

impl Package {
    fn read(dir: &Path) -> Result<Package, String> {
        let file = dir.join(MANIFEST);
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        // A file JSON refuses is said so (the tool shows the error); the
        // tolerant reader is for the editor's half-typed text.
        serde_json::from_str::<Value>(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(Package::of(dir, &Manifest::parse(&text)))
    }

    fn of(dir: &Path, manifest: &Manifest) -> Package {
        let folder = || {
            dir.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        Package {
            dir: dir.to_path_buf(),
            name: manifest
                .name
                .clone()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(folder),
            version: manifest.version.clone().unwrap_or_default(),
            scripts: manifest
                .scripts
                .iter()
                .map(|s| (s.name.clone(), s.command.clone().unwrap_or_default()))
                .collect(),
        }
    }

    pub fn file(&self) -> PathBuf {
        self.dir.join(MANIFEST)
    }
}

/// A `package.json` and its workspaces' packages.
#[derive(Clone, Debug)]
pub struct NpmProject {
    package: Package,
    members: Vec<Package>,
    /// How many members were left unread for the limit.
    unread: usize,
    manager: Detected,
}

/// Reads the project of the `package.json` in `dir`.
pub fn load(dir: &Path) -> Loaded {
    Ok(Arc::new(NpmProject::read(dir)?))
}

impl NpmProject {
    pub fn read(dir: &Path) -> Result<NpmProject, String> {
        let package = Package::read(dir)?;
        let text = std::fs::read_to_string(package.file()).unwrap_or_default();
        let mut patterns = Manifest::parse(&text).workspaces;
        if let Ok(yaml) = std::fs::read_to_string(dir.join("pnpm-workspace.yaml")) {
            patterns.extend(pnpm_workspace_packages(&yaml));
        }
        let mut dirs = member_dirs(dir, &patterns);
        let unread = dirs.len().saturating_sub(MEMBER_LIMIT);
        dirs.truncate(MEMBER_LIMIT);
        // A member that does not read is left out: the root's scripts
        // still show.
        let members = dirs.iter().filter_map(|d| Package::read(d).ok()).collect();
        Ok(NpmProject {
            manager: package_manager(dir, dir),
            package,
            members,
            unread,
        })
    }

    pub fn package(&self) -> &Package {
        &self.package
    }

    pub fn members(&self) -> &[Package] {
        &self.members
    }

    /// The package manager its scripts run through.
    pub fn manager(&self) -> &Detected {
        &self.manager
    }

    fn packages(&self) -> impl Iterator<Item = &Package> {
        std::iter::once(&self.package).chain(&self.members)
    }

    /// A package's folder within the project, `.` for the project's own.
    fn rel(&self, package: &Package) -> String {
        match package.dir.strip_prefix(&self.package.dir) {
            Ok(rel) if rel.as_os_str().is_empty() => ".".into(),
            Ok(rel) => rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/"),
            Err(_) => package.dir.display().to_string(),
        }
    }

    fn package_node(&self, package: &Package) -> Node {
        let rel = self.rel(package);
        let mut children: Vec<Node> = package
            .scripts
            .iter()
            .map(|(name, command)| Node {
                id: script_id(&rel, name),
                label: name.clone(),
                note: command.clone(),
                icon: Some(Icon::Script),
                tip: Some(command.clone()).filter(|c| !c.is_empty()),
                file: Some(package.file()),
                actions: vec![
                    Action {
                        id: "run",
                        kind: ActionKind::Run,
                        label: format!("Run '{name}'"),
                    },
                    Action {
                        id: "debug",
                        kind: ActionKind::Debug,
                        label: format!("Debug '{name}'"),
                    },
                ],
                ..Node::default()
            })
            .collect();
        if rel == "." {
            children.extend(self.members.iter().map(|m| self.package_node(m)));
        }
        Node {
            id: format!("package:{rel}"),
            label: package.name.clone(),
            note: package.version.clone(),
            icon: Some(Icon::Unit),
            tip: Some(if rel == "." {
                package.dir.display().to_string()
            } else {
                rel
            }),
            file: Some(package.file()),
            children,
            ..Node::default()
        }
    }
}

fn script_id(rel: &str, name: &str) -> String {
    format!("script:{rel}\t{name}")
}

impl Project for NpmProject {
    fn root(&self) -> &Path {
        &self.package.dir
    }

    fn covers(&self, manifest: &Path) -> bool {
        // Its own and its members'. And whatever is installed below it:
        // a dependency's `package.json` is no project of the workspace
        // (the file index leaves `node_modules` out only where git
        // ignores it).
        let installed = manifest
            .strip_prefix(&self.package.dir)
            .is_ok_and(|rel| rel.components().any(|c| c.as_os_str() == "node_modules"));
        installed || self.packages().any(|p| p.file() == manifest)
    }

    fn tree(&self, _: &Choices) -> Vec<Node> {
        vec![self.package_node(&self.package)]
    }

    fn launch(&self, _: &Choices, node: &str, action: &str) -> Option<Launch> {
        // Run and Debug start the same row: the debugger debugs what it
        // runs.
        if action != "run" && action != "debug" {
            return None;
        }
        let (rel, script) = node.strip_prefix("script:")?.split_once('\t')?;
        let package = self.packages().find(|p| self.rel(p) == rel)?;
        package.scripts.iter().find(|(name, _)| name == script)?;
        let name = if rel == "." {
            script.to_string()
        } else {
            format!("{}: {script}", package.name)
        };
        // The file by its whole path: the project does not know where the
        // workspace's root is, and the row must run in the package.
        Some(Launch {
            row: script_row(&name, script, &package.file(), Path::new("")),
            debug: true,
        })
    }

    fn notes(&self, _: &Choices) -> Vec<String> {
        let mut notes = Vec::new();
        if self.manager.from != "default" {
            notes.push(format!(
                "Scripts run through {} ({})",
                self.manager.manager.name(),
                self.manager.from
            ));
        }
        if self.unread > 0 {
            notes.push(format!(
                "{} more workspace packages not read (the first {MEMBER_LIMIT} are)",
                self.unread
            ));
        }
        notes
    }
}

/// The scripts of a `package.json`'s text as places that start them: the
/// gutter's run icons. `manifest` is the file's path, `root` the
/// workspace's.
pub fn places(manifest: &Path, root: &Path, text: &str) -> Vec<Place> {
    Manifest::parse(text)
        .scripts
        .into_iter()
        // What is no command line is no script to run.
        .filter(|s| s.command.is_some() && !s.name.is_empty())
        .map(|s| Place {
            launch: Launch {
                row: script_row(&s.name, &s.name, manifest, root),
                debug: true,
            },
            name: s.name_range,
        })
        .collect()
}

/// The items of `packages:` in a `pnpm-workspace.yaml`.
pub fn pnpm_workspace_packages(yaml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in yaml.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !line.starts_with([' ', '\t', '-']) {
            inside = trimmed.trim_end() == "packages:";
            continue;
        }
        if !inside {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix('-') {
            let item = item.split(" #").next().unwrap_or(item).trim();
            let item = item.trim_matches(['\'', '"']);
            if !item.is_empty() {
                out.push(item.to_string());
            }
        }
    }
    out
}

/// Whether one path segment matches a pattern's segment (`*` any run of
/// chars, `?` one).
fn segment_matches(pattern: &str, name: &str) -> bool {
    fn go(p: &[char], n: &[char]) -> bool {
        match (p.first(), n.first()) {
            (None, None) => true,
            (Some('*'), _) => go(&p[1..], n) || (!n.is_empty() && go(p, &n[1..])),
            (Some('?'), Some(_)) => go(&p[1..], &n[1..]),
            (Some(a), Some(b)) if a == b => go(&p[1..], &n[1..]),
            _ => false,
        }
    }
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    go(&p, &n)
}

/// Whether a relative path (as segments) matches a pattern's segments
/// (`**` any number of folders).
fn path_matches(pattern: &[&str], path: &[&str]) -> bool {
    match (pattern.first(), path.first()) {
        (None, None) => true,
        (Some(&"**"), _) => {
            path_matches(&pattern[1..], path)
                || (!path.is_empty() && path_matches(pattern, &path[1..]))
        }
        (Some(p), Some(n)) if segment_matches(p, n) => path_matches(&pattern[1..], &path[1..]),
        _ => false,
    }
}

fn segments(pattern: &str) -> Vec<&str> {
    pattern
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect()
}

/// The folders below `root` that match the workspaces' patterns and hold
/// a `package.json`, sorted, each once; a pattern after `!` takes folders
/// out.
pub fn member_dirs(root: &Path, patterns: &[String]) -> Vec<PathBuf> {
    fn walk(
        dir: &Path,
        rel: &mut Vec<String>,
        pattern: &[&str],
        depth: usize,
        out: &mut Vec<Vec<String>>,
    ) {
        let Some((first, rest)) = pattern.split_first() else {
            if dir.join(MANIFEST).is_file() && !rel.is_empty() {
                out.push(rel.clone());
            }
            return;
        };
        if *first == "**" {
            // No folder at all, then each folder below.
            walk(dir, rel, rest, depth, out);
            if depth == 0 {
                return;
            }
        }
        let wild = first.contains(['*', '?']);
        if !wild {
            rel.push(first.to_string());
            walk(&dir.join(first), rel, rest, depth, out);
            rel.pop();
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n != "node_modules" && !n.starts_with('.'))
            .collect();
        names.sort();
        for name in names {
            rel.push(name.clone());
            if *first == "**" {
                walk(&dir.join(&name), rel, pattern, depth - 1, out);
            } else if segment_matches(first, &name) {
                walk(&dir.join(&name), rel, rest, depth, out);
            }
            rel.pop();
        }
    }
    let mut found: Vec<Vec<String>> = Vec::new();
    for pattern in patterns.iter().filter(|p| !p.starts_with('!')) {
        walk(
            root,
            &mut Vec::new(),
            &segments(pattern),
            GLOB_DEPTH,
            &mut found,
        );
    }
    let excluded: Vec<Vec<&str>> = patterns
        .iter()
        .filter_map(|p| p.strip_prefix('!'))
        .map(segments)
        .collect();
    found.retain(|rel| {
        let path: Vec<&str> = rel.iter().map(String::as_str).collect();
        !excluded.iter().any(|x| path_matches(x, &path))
    });
    found.sort();
    found.dedup();
    found
        .into_iter()
        .map(|rel| {
            rel.iter()
                .fold(root.to_path_buf(), |dir, part| dir.join(part))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use weep_cargo::build::{discover, find, load_all};

    fn write(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn monorepo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            root,
            "package.json",
            r#"{"name": "mono", "version": "2.0.0", "private": true,
                "workspaces": ["packages/*", "tools/gen", "!packages/old"],
                "scripts": {"build": "tsc -b", "test": "node --test"}}"#,
        );
        write(
            root,
            "packages/app/package.json",
            r#"{"name": "@mono/app", "version": "0.1.0", "scripts": {"dev": "vite"}}"#,
        );
        write(
            root,
            "packages/lib/package.json",
            r#"{"name": "@mono/lib"}"#,
        );
        write(root, "packages/old/package.json", r#"{"name": "old"}"#);
        write(root, "packages/notes/README.md", "");
        write(root, "packages/app/node_modules/dep/package.json", "{}");
        write(
            root,
            "tools/gen/package.json",
            r#"{"scripts": {"run": "node gen.js"}}"#,
        );
        write(
            root,
            "examples/one/package.json",
            r#"{"name": "one", "scripts": {"go": "node ."}}"#,
        );
        dir
    }

    #[test]
    fn workspace_patterns_name_the_members() {
        let dir = monorepo();
        let root = dir.path();
        let rel = |patterns: &[&str]| -> Vec<String> {
            let patterns: Vec<String> = patterns.iter().map(|p| p.to_string()).collect();
            member_dirs(root, &patterns)
                .iter()
                .map(|d| {
                    // By its parts: the folders are the platform's paths.
                    let parts = d.strip_prefix(root).unwrap().components();
                    parts
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .collect()
        };
        assert_eq!(
            rel(&["packages/*"]),
            ["packages/app", "packages/lib", "packages/old"]
        );
        assert_eq!(
            rel(&["packages/*", "!packages/old", "./tools/gen/"]),
            ["packages/app", "packages/lib", "tools/gen"]
        );
        // Any depth, never into node_modules, the root itself never.
        assert_eq!(
            rel(&["**"]),
            [
                "examples/one",
                "packages/app",
                "packages/lib",
                "packages/old",
                "tools/gen"
            ]
        );
        assert_eq!(rel(&["**/o*"]), ["examples/one", "packages/old"]);
        assert_eq!(rel(&["packages/a?p"]), ["packages/app"]);
        assert_eq!(rel(&["**", "!packages/**"]), ["examples/one", "tools/gen"]);
        assert!(rel(&["nothing/*", "packages/notes"]).is_empty());
        assert_eq!(
            pnpm_workspace_packages(
                "# ours\npackages:\n  - 'packages/*'\n  - \"apps/**\" # all\n  - '!**/test/**'\ncatalog:\n  - nope\n  react: ^18\n"
            ),
            ["packages/*", "apps/**", "!**/test/**"]
        );
    }

    #[test]
    fn a_package_json_is_a_project_of_the_common_tool() {
        let dir = monorepo();
        let root = dir.path();
        let project = NpmProject::read(root).unwrap();
        assert_eq!(project.root(), root);
        assert_eq!(project.manager().manager.name(), "npm");
        let tree = project.tree(&Value::Null);
        assert_eq!(tree.len(), 1);
        let top = &tree[0];
        assert_eq!(
            (top.label.as_str(), top.note.as_str(), top.icon),
            ("mono", "2.0.0", Some(Icon::Unit))
        );
        assert_eq!(
            top.file.as_deref(),
            Some(root.join("package.json").as_path())
        );
        let rows: Vec<(&str, &str, Option<Icon>)> = top
            .children
            .iter()
            .map(|n| (n.label.as_str(), n.note.as_str(), n.icon))
            .collect();
        // Its scripts in the file's order, then the members; a folder
        // name where a member has no name of its own.
        assert_eq!(
            rows,
            [
                ("build", "tsc -b", Some(Icon::Script)),
                ("test", "node --test", Some(Icon::Script)),
                ("@mono/app", "0.1.0", Some(Icon::Unit)),
                ("@mono/lib", "", Some(Icon::Unit)),
                ("gen", "", Some(Icon::Unit)),
            ]
        );
        let app = &top.children[2];
        assert_eq!(app.children.len(), 1);
        assert_eq!(app.children[0].label, "dev");
        assert!(top.children[3].children.is_empty());
        // No check boxes, no presets, no settings.
        assert!(project.presets().is_empty() && project.settings(&Value::Null).is_empty());
        assert!(project.toggle(&mut Value::Null, &top.id).is_err());
        let build = find(&tree, "script:.\tbuild").unwrap();
        assert_eq!(
            build.primary().map(|a| a.label.as_str()),
            Some("Run 'build'")
        );
        assert_eq!(
            build.action(ActionKind::Debug).map(|a| a.label.as_str()),
            Some("Debug 'build'")
        );
        assert!(project.notes(&Value::Null).is_empty());

        // A script starts as Fleet's `npm` row, in its own package.
        let launch = project
            .launch(&Value::Null, "script:.\tbuild", "run")
            .unwrap();
        // The debugger debugs the row's command line as it is.
        assert!(launch.debug);
        let debug = project.launch(&Value::Null, "script:.\tbuild", "debug");
        assert_eq!(debug.map(|l| l.row), Some(launch.row.clone()));
        assert_eq!(launch.row["type"], "npm");
        assert_eq!(launch.row["name"], "build");
        assert_eq!(launch.row["scripts"], "build");
        let dev = project
            .launch(&Value::Null, "script:packages/app\tdev", "run")
            .unwrap();
        assert_eq!(dev.row["name"], "@mono/app: dev");
        let config: weep_run::RunConfig = serde_json::from_value(dev.row).unwrap();
        let command = config.command(root, None).unwrap();
        assert_eq!(command.cwd, root.join("packages/app"));
        assert_eq!(command.display, "npm run dev");
        for (node, action) in [
            ("script:.\tnone", "run"),
            ("script:.\tbuild", "test"),
            ("package:.", "run"),
            ("script:elsewhere\tdev", "run"),
        ] {
            assert!(
                project.launch(&Value::Null, node, action).is_none(),
                "{node}"
            );
        }

        // The members' manifests are the project's; another package below
        // the root is a project of its own.
        assert!(project.covers(&root.join("package.json")));
        assert!(project.covers(&root.join("packages/app/package.json")));
        assert!(!project.covers(&root.join("packages/old/package.json")));
        assert!(!project.covers(&root.join("examples/one/package.json")));
        // What is installed is nobody's project.
        assert!(project.covers(&root.join("node_modules/dep/package.json")));
        assert!(project.covers(&root.join("packages/app/node_modules/@s/dep/package.json")));
        let files = [
            "packages/app/package.json",
            "package.json",
            "examples/one/package.json",
            "packages/lib/package.json",
            "tools/gen/package.json",
            "packages/old/package.json",
        ];
        let manifests: Vec<PathBuf> = discover(files, &[MANIFEST])
            .iter()
            .map(|m| root.join(m))
            .collect();
        let (read, left) = load_all(&manifests, 8, &load);
        assert_eq!(left, 0);
        let roots: Vec<String> = read
            .iter()
            .map(|(_, l)| {
                let p = l.as_ref().unwrap();
                p.root().strip_prefix(root).unwrap().display().to_string()
            })
            .collect();
        assert_eq!(roots, ["", "examples/one", "packages/old"]);
    }

    #[test]
    fn pnpms_workspace_file_and_the_manager_note() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            root,
            "package.json",
            r#"{"name": "p", "scripts": {"x": "echo x"}}"#,
        );
        write(root, "pnpm-workspace.yaml", "packages:\n  - 'apps/*'\n");
        write(root, "pnpm-lock.yaml", "lockfileVersion: '9.0'\n");
        write(
            root,
            "apps/web/package.json",
            r#"{"name": "web", "scripts": {"dev": "vite"}}"#,
        );
        let project = NpmProject::read(root).unwrap();
        assert_eq!(project.members().len(), 1);
        assert_eq!(project.manager().manager.name(), "pnpm");
        assert_eq!(
            project.notes(&Value::Null),
            ["Scripts run through pnpm (pnpm-lock.yaml)"]
        );
        let dev = project
            .launch(&Value::Null, "script:apps/web\tdev", "run")
            .unwrap();
        let config: weep_run::RunConfig = serde_json::from_value(dev.row).unwrap();
        assert_eq!(config.command(root, None).unwrap().display, "pnpm run dev");
    }

    #[test]
    fn a_file_json_refuses_is_an_error_with_its_place() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).unwrap_err().contains("package.json"));
        write(dir.path(), "package.json", "{\"scripts\": {\"a\": \"b\",}}");
        let error = load(dir.path()).unwrap_err();
        assert!(
            error.contains("package.json") && error.contains("line 1"),
            "{error}"
        );
        // A member that does not read is left out, the rest stays.
        write(dir.path(), "package.json", r#"{"workspaces": ["a", "b"]}"#);
        write(dir.path(), "a/package.json", "{");
        write(dir.path(), "b/package.json", "{}");
        let project = NpmProject::read(dir.path()).unwrap();
        assert_eq!(project.members().len(), 1);
        assert_eq!(project.members()[0].name, "b");
    }

    #[test]
    fn scripts_are_places_in_the_text() {
        let text = "{\n  \"scripts\": {\n    \"dev\": \"node x\",\n    \"n\": 3,\n    \"build:all\": \"tsc\"\n  }\n}\n";
        let root = Path::new("/w");
        let places = places(&root.join("web/package.json"), root, text);
        assert_eq!(places.len(), 2);
        let name = |p: &Place| -> String {
            text.chars()
                .skip(p.name.start)
                .take(p.name.end - p.name.start)
                .collect()
        };
        assert_eq!(name(&places[0]), "dev");
        assert_eq!(name(&places[1]), "build:all");
        assert_eq!(places[1].launch.row["scripts"], "build:all");
        assert_eq!(places[1].launch.row["packageFile"], "web/package.json");
        assert_eq!(places[1].launch.row["type"], "npm");
        // The workspace's own file needs no `packageFile`.
        let own = super::places(&root.join("package.json"), root, text);
        assert!(own[0].launch.row.get("packageFile").is_none());
        // A text still being typed gives what it can.
        assert_eq!(
            super::places(
                &root.join("package.json"),
                root,
                "{\"scripts\": {\"a\": \"b\", \"c"
            )
            .len(),
            1
        );
    }
}
