//! What the build tool's tool and the Coverage tool ask of any build tool
//! (`docs/roadmap.md`, M12): nothing in here names one.
//!
//! - A [`Project`] is what a build tool reads at one manifest: a tree of
//!   [`Node`]s (cargo: packages, their targets, their features; a script
//!   runner: its scripts), each with what it can start ([`Action`]) and,
//!   where it is a choice, a check box ([`Check`]). The choices are the
//!   project's own to read and change; the app keeps them as JSON
//!   ([`Choices`]) and shows what [`Project::tree`] makes of them.
//! - A [`Launch`] is what an action starts: a `.fleet/run.json` row, which
//!   the app runs as it runs any other.
//! - [`Coverage`] is a coverage run's result: per file, per line, the hits
//!   ([`FileHits`], [`LineHits`]); [`Coverer`] is how a build tool makes
//!   one.
//! - [`Words`] is what the tool says and shows for one build tool: its
//!   name, its icon, the empty tool's text.
//!
//! [`discover`] and [`uncovered`] say which manifests of a workspace are
//! read: every one a project read before does not already cover.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A project's choices (cargo: the features chosen per package), in the
/// form their build tool reads and writes; `Null` is "nothing chosen".
pub type Choices = Value;

/// What a node's row shows before its label. The app has a picture and a
/// terminal glyph for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    /// A unit of the build tool (a package, a module): the tool's own icon.
    Unit,
    Library,
    Macro,
    Program,
    Example,
    Test,
    Bench,
    /// Something the build runs for itself (a build script).
    BuildStep,
    /// A named command line (a script, a task).
    Script,
    /// A group of choices (features, profiles).
    Options,
    /// Any other group.
    Group,
}

/// How an action starts what it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionKind {
    Run,
    Debug,
}

/// Something a node starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    /// The action's name within its node (`run`, `debug`, `test`).
    pub id: &'static str,
    pub kind: ActionKind,
    /// The menu row's words (`Run 'app'`).
    pub label: String,
}

/// A node's check box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Check {
    pub on: bool,
    /// Whether a click changes it (a choice something else keeps on does
    /// not).
    pub can_toggle: bool,
}

/// A row of a project's tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    /// Its name within the project, stable across reads: what folds,
    /// toggles and launches are asked by.
    pub id: String,
    pub label: String,
    /// The secondary text after the label.
    pub note: String,
    pub icon: Option<Icon>,
    /// The row's tooltip.
    pub tip: Option<String>,
    /// The file "Open Source File" opens.
    pub file: Option<PathBuf>,
    /// What it starts; the first is what a double click or Enter starts.
    pub actions: Vec<Action>,
    pub check: Option<Check>,
    /// A node with children folds.
    pub children: Vec<Node>,
}

impl Node {
    /// The node with this id, in this node or below it.
    pub fn find(&self, id: &str) -> Option<&Node> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(id))
    }

    /// The action that starts with a double click.
    pub fn primary(&self) -> Option<&Action> {
        self.actions.first()
    }

    /// The action of this kind, the first of several.
    pub fn action(&self, kind: ActionKind) -> Option<&Action> {
        self.actions.iter().find(|a| a.kind == kind)
    }
}

/// The node with this id in a tree.
pub fn find<'a>(nodes: &'a [Node], id: &str) -> Option<&'a Node> {
    nodes.iter().find_map(|n| n.find(id))
}

/// What an action starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    /// The `.fleet/run.json` row that runs it (`name`, `type` and the
    /// type's own fields).
    pub row: Value,
    /// Whether a debug session of the row launches what it runs (one
    /// executable that is what runs).
    pub debug: bool,
}

/// A place in a manifest's own text that starts something (a script's
/// entry): the gutter shows a run icon on its line, as on a run.json
/// row's.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// The chars of its name in the text. The icon follows them through
    /// edits and goes when one touches them, until the text is read again.
    pub name: std::ops::Range<usize>,
    pub launch: Launch,
}

/// The places of a manifest's text: the manifest's path, the workspace's
/// root, the text as the editor has it (saved or not). Reads nothing else
/// and starts nothing.
pub type Places = fn(&Path, &Path, &str) -> Vec<Place>;

/// A bulk change of the choices (the tool's "⋯" menu).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
}

/// A settings key the choices are written to, for whoever else reads them
/// (cargo's features: the language server's keys).
#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub key: &'static str,
    /// What the choices make it.
    pub value: Value,
    /// What an absent key means.
    pub default: Value,
}

/// What a build tool read at one manifest.
pub trait Project: Send + Sync + std::fmt::Debug {
    /// The folder the build tool takes as the project's root.
    fn root(&self) -> &Path;

    /// Whether the manifest at `path` was read as part of this project (a
    /// member's), so that it is not read again as a project of its own.
    fn covers(&self, manifest: &Path) -> bool;

    /// Where the build tool builds (cargo's target directory).
    fn output_dir(&self) -> Option<PathBuf> {
        None
    }

    /// The tree under `choices`.
    fn tree(&self, choices: &Choices) -> Vec<Node>;

    /// The choices a project starts with: what the settings say
    /// ([`Project::settings`]' keys, through `setting`), with `saved` (what
    /// [`Project::toggle`] last left, kept by the app) in their place
    /// while it says the same.
    fn choices(&self, _setting: &dyn Fn(&str) -> Option<Value>, _saved: Option<&Value>) -> Choices {
        Value::Null
    }

    /// `choices` without what the project no longer has.
    fn retain(&self, _choices: &mut Choices) {}

    /// A click on the check box of the node `node`.
    fn toggle(&self, _choices: &mut Choices, _node: &str) -> Result<(), String> {
        Err("Nothing to choose here".into())
    }

    fn presets(&self) -> &'static [Preset] {
        &[]
    }

    /// The preset `id` applied.
    fn preset(&self, _choices: &mut Choices, _id: &str) {}

    /// What the action `action` of the node `node` starts.
    fn launch(&self, choices: &Choices, node: &str, action: &str) -> Option<Launch>;

    /// The settings keys the choices are written to.
    fn settings(&self, _choices: &Choices) -> Vec<Setting> {
        Vec::new()
    }

    /// What to say under the tree (where the settings' form of the choices
    /// says less than the choices).
    fn notes(&self, _choices: &Choices) -> Vec<String> {
        Vec::new()
    }
}

/// What the tool says and shows for one build tool. The words are WEEP's
/// own (estimates, `docs/fleet-probe.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Words {
    /// The build tool's name (`Cargo`).
    pub name: &'static str,
    /// The asset of its icon and its glyph in the tui skin.
    pub icon: &'static str,
    pub glyph: &'static str,
    /// The header over the tree: what its top rows are (`Packages`).
    pub units: &'static str,
    /// The tooltip of the "⋯" button (`Features`).
    pub options: &'static str,
    /// The empty tool's text where no manifest was found.
    pub empty: &'static str,
    /// The empty tool's title where reading failed.
    pub failed: &'static str,
    /// While it reads.
    pub loading: &'static str,
    /// The notification's title when a check box is refused.
    pub refused: &'static str,
}

/// One line of one file in a coverage run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineHits {
    /// 0-based.
    pub line: usize,
    pub hits: u64,
    /// It ran, but a branch on it never went one of its ways.
    pub partial: bool,
}

/// One file of a coverage run: the lines that hold code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHits {
    pub path: PathBuf,
    pub lines: Vec<LineHits>,
}

/// What a finished coverage run left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    pub files: Vec<FileHits>,
    /// How it was measured, for the tool's status line (`cargo llvm-cov`).
    pub through: String,
    /// The tests failed (the lines cover what ran): the build tool's words.
    pub tests_failed: Option<String>,
}

/// A coverage run: the project's root, where it builds, the arguments.
pub type CoverageRun = fn(&Path, Option<&Path>, &[String]) -> Result<Coverage, String>;

/// How a build tool runs tests under coverage.
#[derive(Clone, Copy, Debug)]
pub struct Coverer {
    /// What a coverage run passes on from a `.fleet/run.json` row of the
    /// build tool's type; `None` when the row runs no tests.
    pub args: fn(&Value) -> Option<Vec<String>>,
    /// A coverage run of everything: what the tool calls it, and its
    /// arguments.
    pub all: (&'static str, &'static [&'static str]),
    /// Runs the tests under coverage in a project's root, building where
    /// the project builds ([`Project::output_dir`]). Blocking. The error
    /// is what the tool shows.
    pub run: CoverageRun,
}

/// What reading a manifest gives.
pub type Loaded = Result<Arc<dyn Project>, String>;

/// The manifests among a workspace's files, shallowest first and by path
/// within a depth, each once: the order they are read in, so that a
/// project's root is read before its members. `names` are the file names
/// that are manifests; `files` are paths relative to the workspace's root.
pub fn discover<'a>(files: impl IntoIterator<Item = &'a str>, names: &[&str]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = files
        .into_iter()
        .map(Path::new)
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| names.contains(&n))
        })
        .map(Path::to_path_buf)
        .collect();
    found.sort_by(|a, b| {
        (a.components().count(), a.as_path()).cmp(&(b.components().count(), b.as_path()))
    });
    found.dedup();
    found
}

/// Reads the projects of `manifests` (absolute, in [`discover`]'s order)
/// with `load`: a manifest a project read before covers is skipped, and no
/// more than `limit` are read. What it gives: each read manifest with its
/// project or the error, and how many manifests were left unread for the
/// limit.
pub fn load_all(
    manifests: &[PathBuf],
    limit: usize,
    load: &dyn Fn(&Path) -> Loaded,
) -> (Vec<(PathBuf, Loaded)>, usize) {
    let mut read: Vec<(PathBuf, Loaded)> = Vec::new();
    let mut left = 0;
    for manifest in manifests {
        let covered = read.iter().any(|(_, loaded)| match loaded {
            Ok(project) => project.covers(manifest),
            Err(_) => false,
        });
        if covered {
            continue;
        }
        if read.len() >= limit {
            left += 1;
            continue;
        }
        let dir = manifest.parent().unwrap_or(Path::new(""));
        let loaded = load(dir);
        // Read from a member's folder, a build tool may answer with the
        // project above it, which an earlier manifest's error hid: once.
        let again = match &loaded {
            Ok(project) => read
                .iter()
                .any(|(_, l)| matches!(l, Ok(p) if p.root() == project.root())),
            Err(_) => false,
        };
        if !again {
            read.push((manifest.clone(), loaded));
        }
    }
    (read, left)
}

/// The project a file belongs to: the one with the innermost root holding
/// it. `roots` are the projects' roots.
pub fn project_of(file: &Path, roots: &[&Path]) -> Option<usize> {
    roots
        .iter()
        .enumerate()
        .filter(|(_, root)| file.starts_with(root))
        .max_by_key(|(_, root)| root.components().count())
        .map(|(ix, _)| ix)
}

/// A second build tool, small enough to live in tests (`docs/roadmap.md`,
/// M12: the common shape has two users): a manifest of named scripts,
/// `scripts.json`, as `{"name": "site", "version": "1.0.0", "scripts":
/// {"build": "make site"}, "members": ["docs"]}`. No features, no target
/// kinds, no debugging; a script runs as a `command` row.
#[cfg(test)]
pub(crate) mod scripts {
    use super::*;

    #[derive(Debug)]
    pub struct Scripts {
        root: PathBuf,
        name: String,
        version: String,
        scripts: Vec<(String, String)>,
        members: Vec<String>,
    }

    pub fn load(dir: &Path) -> Loaded {
        let text = std::fs::read_to_string(dir.join("scripts.json"))
            .map_err(|e| format!("scripts.json: {e}"))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("scripts.json: {e}"))?;
        let word = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        Ok(Arc::new(Scripts {
            root: dir.to_path_buf(),
            name: word("name"),
            version: word("version"),
            scripts: v
                .get("scripts")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .map(|(k, line)| (k.clone(), line.as_str().unwrap_or("").to_string()))
                .collect(),
            members: v
                .get("members")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|m| m.as_str().map(str::to_string))
                .collect(),
        }))
    }

    impl Project for Scripts {
        fn root(&self) -> &Path {
            &self.root
        }

        fn covers(&self, manifest: &Path) -> bool {
            manifest == self.root.join("scripts.json")
                || self
                    .members
                    .iter()
                    .any(|m| manifest == self.root.join(m).join("scripts.json"))
        }

        fn tree(&self, _: &Choices) -> Vec<Node> {
            vec![Node {
                id: self.name.clone(),
                label: self.name.clone(),
                note: self.version.clone(),
                icon: Some(Icon::Unit),
                children: self
                    .scripts
                    .iter()
                    .map(|(name, line)| Node {
                        id: format!("script:{name}"),
                        label: name.clone(),
                        note: line.clone(),
                        icon: Some(Icon::Script),
                        actions: vec![Action {
                            id: "run",
                            kind: ActionKind::Run,
                            label: format!("Run '{name}'"),
                        }],
                        ..Node::default()
                    })
                    .collect(),
                ..Node::default()
            }]
        }

        fn launch(&self, _: &Choices, node: &str, action: &str) -> Option<Launch> {
            let name = node.strip_prefix("script:")?;
            let (_, line) = self.scripts.iter().find(|(n, _)| n == name)?;
            (action == "run").then(|| Launch {
                row: serde_json::json!({
                    "name": name,
                    "type": "command",
                    "program": "sh",
                    "args": ["-c", line],
                    "workingDir": self.root.display().to_string(),
                }),
                debug: false,
            })
        }
    }

    pub const WORDS: Words = Words {
        name: "Scripts",
        icon: "weep/console",
        glyph: "$",
        units: "Projects",
        options: "More",
        empty: "Open a folder with a scripts.json to see its scripts",
        failed: "scripts.json was not read",
        loading: "Reading the scripts…",
        refused: "Not changed",
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifests_are_read_from_the_root_down() {
        let files = [
            "crates/b/Cargo.toml",
            "README.md",
            "Cargo.toml",
            "crates/a/Cargo.toml",
            "web/package.json",
            "crates/a/src/Cargo.toml.rs",
            "fixtures/deep/one/Cargo.toml",
            "Cargo.toml",
        ];
        let found = discover(files, &["Cargo.toml"]);
        let found: Vec<&str> = found.iter().map(|p| p.to_str().unwrap()).collect();
        assert_eq!(
            found,
            [
                "Cargo.toml",
                "crates/a/Cargo.toml",
                "crates/b/Cargo.toml",
                "fixtures/deep/one/Cargo.toml"
            ]
        );
        assert!(discover(files, &["go.mod"]).is_empty());
        assert_eq!(
            discover(files, &["package.json", "Cargo.toml"]).len(),
            5,
            "a tool with two manifest names"
        );
    }

    #[test]
    fn a_file_is_of_the_innermost_project() {
        let roots = [Path::new("/w"), Path::new("/w/web"), Path::new("/x")];
        assert_eq!(project_of(Path::new("/w/src/a.rs"), &roots), Some(0));
        assert_eq!(project_of(Path::new("/w/web/src/a.ts"), &roots), Some(1));
        assert_eq!(project_of(Path::new("/y/a"), &roots), None);
        assert_eq!(project_of(Path::new("/w"), &[]), None);
    }

    /// The second user: a manifest of scripts read into the same tree, its
    /// members covered, its scripts started as `command` rows.
    #[test]
    fn a_manifest_of_scripts_is_a_project_too() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("scripts.json"),
            r#"{"name": "site", "version": "1.0.0", "members": ["docs"],
                "scripts": {"build": "make site", "test": "make check"}}"#,
        )
        .unwrap();
        for (folder, name) in [("docs", "docs"), ("tools/gen", "gen")] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
            std::fs::write(
                root.join(folder).join("scripts.json"),
                format!(r#"{{"name": "{name}", "scripts": {{"run": "./{name}"}}}}"#),
            )
            .unwrap();
        }
        std::fs::create_dir_all(root.join("broken")).unwrap();
        std::fs::write(root.join("broken/scripts.json"), "{").unwrap();
        let files = [
            "tools/gen/scripts.json",
            "docs/scripts.json",
            "scripts.json",
            "broken/scripts.json",
            "docs/index.md",
        ];
        let manifests: Vec<PathBuf> = discover(files, &["scripts.json"])
            .iter()
            .map(|m| root.join(m))
            .collect();
        let (read, left) = load_all(&manifests, 8, &scripts::load);
        assert_eq!(left, 0);
        // The root's, the broken one's error, and the one no project
        // covers; `docs` is the root's member.
        let names: Vec<String> = read
            .iter()
            .map(|(_, l)| match l {
                Ok(p) => p.tree(&Value::Null)[0].label.clone(),
                Err(e) => e.split(':').next().unwrap().to_string(),
            })
            .collect();
        assert_eq!(names, ["site", "scripts.json", "gen"]);

        let site = read[0].1.as_ref().unwrap();
        let tree = site.tree(&Value::Null);
        assert_eq!(tree.len(), 1);
        assert_eq!(
            (tree[0].note.as_str(), tree[0].icon),
            ("1.0.0", Some(Icon::Unit))
        );
        let rows: Vec<(&str, &str)> = tree[0]
            .children
            .iter()
            .map(|n| (n.label.as_str(), n.note.as_str()))
            .collect();
        assert_eq!(rows, [("build", "make site"), ("test", "make check")]);
        // No check boxes, no presets, nothing written to the settings.
        assert!(tree[0].children.iter().all(|n| n.check.is_none()));
        assert!(site.presets().is_empty() && site.settings(&Value::Null).is_empty());
        assert!(site.toggle(&mut Value::Null, "script:build").is_err());
        let build = find(&tree, "script:build").unwrap();
        assert_eq!(
            build.primary().map(|a| a.label.as_str()),
            Some("Run 'build'")
        );
        assert!(build.action(ActionKind::Debug).is_none());
        let launch = site.launch(&Value::Null, "script:build", "run").unwrap();
        assert_eq!(launch.row["type"], "command");
        assert_eq!(launch.row["args"][1], "make site");
        assert!(!launch.debug);
        assert!(site.launch(&Value::Null, "script:build", "debug").is_none());
        assert!(site.launch(&Value::Null, "site", "run").is_none());
        assert_eq!(scripts::WORDS.name, "Scripts");

        // The limit: the rest is counted, not read.
        let (read, left) = load_all(&manifests, 1, &scripts::load);
        assert_eq!((read.len(), left), (1, 2));
    }
}
