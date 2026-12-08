//! Cargo behind the common build tool's shape (M12), with real cargo: the
//! projects of a folder whose packages sit below its root, found from its
//! manifests and read through `BuildTool::load`.

mod common;

use std::path::{Path, PathBuf};
use weep_cargo::build::{self, find, ActionKind, Icon};
use weep_cargo::CARGO;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn package(dir: &Path, name: &str, extra: &str) {
    write(
        &dir.join("Cargo.toml"),
        &format!("[package]\nname = \"{name}\"\nversion = \"0.3.0\"\nedition = \"2021\"\n{extra}"),
    );
    write(&dir.join("src/main.rs"), "fn main() {}\n");
}

/// A repository with no manifest at its root: a workspace of two members
/// in `app/`, and a package no workspace joins in `tools/gen/`.
#[test]
fn packages_below_the_root_are_read_as_projects() {
    let dir = tempfile::tempdir().unwrap();
    let root = common::resolved(dir.path());
    write(
        &root.join("app/Cargo.toml"),
        "[workspace]\nmembers = [\"cli\", \"lib\"]\nresolver = \"2\"\n",
    );
    package(&root.join("app/cli"), "cli", "");
    package(
        &root.join("app/lib"),
        "lib",
        "[features]\ndefault = []\nfast = []\n",
    );
    package(&root.join("tools/gen"), "gen", "");
    let files = [
        "README.md",
        "tools/gen/Cargo.toml",
        "app/lib/Cargo.toml",
        "app/Cargo.toml",
        "app/cli/Cargo.toml",
        "app/cli/src/main.rs",
    ];
    let manifests: Vec<PathBuf> = build::discover(files, &["Cargo.toml"])
        .iter()
        .map(|m| root.join(m))
        .collect();
    let (read, unread) = build::load_all(&manifests, 8, &CARGO.load);
    assert_eq!(unread, 0);
    // The workspace once, its members covered; the lone package beside it.
    let roots: Vec<PathBuf> = read
        .iter()
        .map(|(_, loaded)| loaded.as_ref().unwrap().root().to_path_buf())
        .collect();
    assert_eq!(roots, [root.join("app"), root.join("tools/gen")]);
    assert_eq!(read[0].0, root.join("app/Cargo.toml"));

    let app = read[0].1.as_ref().unwrap();
    assert_eq!(
        app.output_dir(),
        Some(common::target_dir(&root.join("app")))
    );
    let mut choices = app.choices(&|_| None, None);
    let tree = app.tree(&choices);
    let names: Vec<&str> = tree.iter().map(|n| n.label.as_str()).collect();
    assert_eq!(names, ["cli", "lib"]);
    assert!(tree
        .iter()
        .all(|n| n.icon == Some(Icon::Unit) && n.note == "0.3.0"));
    let bin = find(&tree, "t/cli/bin/cli").unwrap();
    // The tip is the path as the system writes it: `\` on Windows.
    assert_eq!(
        bin.tip.as_deref().map(Path::new),
        Some(Path::new("cli/src/main.rs"))
    );
    assert!(bin.action(ActionKind::Debug).is_some());
    let launch = app.launch(&choices, "t/cli/bin/cli", "run").unwrap();
    assert_eq!(
        launch.row["workingDir"],
        root.join("app").display().to_string()
    );
    // A feature ticked reaches the run of its package alone.
    app.toggle(&mut choices, "f/lib/fast").unwrap();
    let run = app.launch(&choices, "t/lib/bin/lib", "run").unwrap();
    let args: Vec<&str> = run.row["cargoArgs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a.as_str())
        .collect();
    assert_eq!(
        args,
        [
            "run",
            "--package",
            "lib",
            "--bin",
            "lib",
            "--features",
            "fast"
        ]
    );
    let other = app.launch(&choices, "t/cli/bin/cli", "run").unwrap();
    assert!(!other.row["cargoArgs"].to_string().contains("fast"));

    let gen = read[1].1.as_ref().unwrap();
    let tree = gen.tree(&serde_json::Value::Null);
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].label, "gen");
    // `--no-deps`: nothing was resolved, so no lockfile was written.
    assert!(!root.join("app/Cargo.lock").exists());
    assert!(!root.join("tools/gen/Cargo.lock").exists());

    // A manifest cargo cannot read is an error beside the others.
    write(&root.join("broken/Cargo.toml"), "[package\n");
    let mut all = manifests.clone();
    all.insert(0, root.join("broken/Cargo.toml"));
    let (read, _) = build::load_all(&all, 8, &CARGO.load);
    assert!(read[0].1.is_err());
    assert_eq!(read.len(), 3);
}
