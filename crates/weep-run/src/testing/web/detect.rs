//! Which test runner a project has, read from its files and never by
//! running anything: what the test file imports, the runners'
//! configuration files, `package.json`'s own keys and its dependencies.
//! Running tests is the user's click.

use super::Kind;
use std::path::{Path, PathBuf};

/// The configuration files that say a folder's project runs a runner,
/// by their name before the extension.
const CONFIGS: [(Kind, &[&str]); 3] = [
    (Kind::Vitest, &["vitest.config", "vitest.workspace"]),
    (Kind::Jest, &["jest.config"]),
    (Kind::Mocha, &[".mocharc"]),
];

/// The extensions a configuration file has.
const EXTENSIONS: [&str; 10] = [
    "ts", "mts", "cts", "js", "mjs", "cjs", "json", "jsonc", "yaml", "yml",
];

/// The packages that are a runner, in the order they are asked when a
/// manifest names several.
const PACKAGES: [(Kind, &str); 3] = [
    (Kind::Vitest, "vitest"),
    (Kind::Jest, "jest"),
    (Kind::Mocha, "mocha"),
];

/// The modules whose import says which runner a file's tests are for.
const IMPORTS: [(Kind, &str); 4] = [
    (Kind::Node, "node:test"),
    (Kind::Vitest, "vitest"),
    (Kind::Jest, "@jest/globals"),
    (Kind::Mocha, "mocha"),
];

/// The folders from `file`'s own up to `root` (the file's own folders
/// alone for a file outside the root).
fn folders<'a>(file: &'a Path, root: &'a Path) -> impl Iterator<Item = &'a Path> {
    let inside = file.starts_with(root);
    file.ancestors()
        .skip(1)
        .take_while(move |dir| !inside || dir.starts_with(root))
}

/// The folder of the project `file` is in: the nearest one from the
/// file's up to the workspace's `root` that holds a `package.json`, else
/// the root.
pub fn project_dir(file: &Path, root: &Path) -> PathBuf {
    folders(file, root)
        .find(|dir| dir.join("package.json").is_file())
        .unwrap_or(root)
        .to_path_buf()
}

/// The runner a folder's own files name: a configuration file, a key of
/// its `package.json`, a dependency.
fn of_folder(dir: &Path) -> Option<Kind> {
    for (kind, stems) in CONFIGS {
        for stem in stems {
            if EXTENSIONS
                .iter()
                .any(|ext| dir.join(format!("{stem}.{ext}")).is_file())
            {
                return Some(kind);
            }
        }
    }
    let text = std::fs::read_to_string(dir.join("package.json")).ok()?;
    of_manifest(&text)
}

/// The runner a `package.json` names: its `jest` or `mocha` key, else
/// the first of the runners among its dependencies.
pub fn of_manifest(text: &str) -> Option<Kind> {
    let manifest: serde_json::Value = serde_json::from_str(text).ok()?;
    for (kind, key) in [(Kind::Jest, "jest"), (Kind::Mocha, "mocha")] {
        if manifest.get(key).is_some_and(|v| v.is_object()) {
            return Some(kind);
        }
    }
    let depends = |package: &str| {
        ["devDependencies", "dependencies", "peerDependencies"]
            .iter()
            .any(|section| manifest.get(section).and_then(|s| s.get(package)).is_some())
    };
    PACKAGES
        .into_iter()
        .find(|(_, package)| depends(package))
        .map(|(kind, _)| kind)
}

/// The runner of the tests in `file`: the one its `imports` name, else
/// the one of its project, looked for from the file's folder up to the
/// workspace's `root`. `None`: no runner is known, and the file gets no
/// run icons.
pub fn detect(file: &Path, root: &Path, imports: &[String]) -> Option<Kind> {
    let imported = IMPORTS
        .into_iter()
        .find(|(_, module)| imports.iter().any(|i| i == module))
        .map(|(kind, _)| kind);
    imported.or_else(|| folders(file, root).find_map(of_folder))
}

/// The runner of the project in `dir`, looked for up to `root`.
pub fn detect_dir(dir: &Path, root: &Path) -> Option<Kind> {
    detect(&dir.join("package.json"), root, &[])
}
