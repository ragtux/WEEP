//! Fleet's `toolchains` key (M10): "Enable toolchains for the folder or its
//! subfolders" (Fleet's `documentation.yaml`, `docs/fleet-probe.md`,
//! "Toolchains"). Fleet's data gives the key and that sentence, not the
//! value's form, so the form is an estimate made to match the sentence and
//! the toolchain protocol's names (a toolchain has a kind and a key):
//!
//! ```json
//! "toolchains": [
//!     {"kind": "rust", "key": "stable-x86_64-unknown-linux-gnu"}
//! ]
//! ```
//!
//! One entry per kind; the first of a kind counts. A key is what the kind
//! names a toolchain by (rustup's name, `PATH`) or an absolute folder that
//! holds one. "The folder" is the workspace: its `.fleet/settings.json`
//! holds the choice and `select-toolchain` writes it there. The same key in
//! the user's settings (WEEP's file over Fleet's) is the choice of every
//! workspace whose own file has none for the kind.
//!
//! The forms probe settled where the key lives (Fleet's "Edit in
//! settings.json" opens the workspace's `.fleet/settings.json` with
//! `"toolchains": []`, [`prepare_workspace_edit`]) but not its entries:
//! Fleet writes nothing on a choice, keeping the binding in its workspace
//! store, which WEEP does not have. Writing the entry is WEEP's departure.

use crate::{parse_object, Settings};
use anyhow::{Context, Result};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// The key's name.
pub const KEY: &str = "toolchains";

/// One `toolchains` entry: a toolchain of a kind enabled for the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolchainEntry {
    pub kind: String,
    pub key: String,
}

/// The entries of a `toolchains` value; anything not of the form is left
/// out (the rest of the file still applies).
pub fn entries(value: Option<&Value>) -> Vec<ToolchainEntry> {
    let Some(Value::Array(items)) = value else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let kind = item.get("kind")?.as_str()?.trim();
            let key = item.get("key")?.as_str()?.trim();
            (!kind.is_empty() && !key.is_empty()).then(|| ToolchainEntry {
                kind: kind.into(),
                key: key.into(),
            })
        })
        .collect()
}

/// The key of `kind` among `entries`, the first one's.
pub fn key_of<'a>(entries: &'a [ToolchainEntry], kind: &str) -> Option<&'a str> {
    entries
        .iter()
        .find(|e| e.kind == kind)
        .map(|e| e.key.as_str())
}

impl Settings {
    /// `toolchains` in the user's settings: the choice of every workspace
    /// whose own `.fleet/settings.json` makes none. Default empty.
    pub fn toolchains(&self) -> Vec<ToolchainEntry> {
        entries(self.get("toolchains"))
    }
}

/// The workspace's own settings file, Fleet's `.fleet/settings.json`.
pub fn workspace_file(root: &Path) -> PathBuf {
    root.join(".fleet").join("settings.json")
}

/// The workspace file's `toolchains`; none when it has no file.
pub fn read_workspace(root: &Path) -> Result<Vec<ToolchainEntry>> {
    let path = workspace_file(root);
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let map = parse_object(&text).with_context(|| path.display().to_string())?;
            Ok(entries(map.get(KEY)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

/// The choice for `kind` in a workspace: its own file's, else the user's.
pub fn chosen(workspace: &[ToolchainEntry], user: &[ToolchainEntry], kind: &str) -> Option<String> {
    key_of(workspace, kind)
        .or_else(|| key_of(user, kind))
        .map(str::to_string)
}

/// `value` with `kind`'s entry set to `key`, or taken out for `None`; the
/// other kinds' entries and anything unrecognised stay where they were.
pub fn with_choice(value: Option<&Value>, kind: &str, key: Option<&str>) -> Option<Value> {
    let mut items = match value {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let is_kind = |item: &Value| item.get("kind").and_then(Value::as_str) == Some(kind);
    let at = items.iter().position(is_kind);
    items.retain(|item| !is_kind(item));
    if let Some(key) = key {
        let entry = json!({"kind": kind, "key": key});
        items.insert(at.unwrap_or(items.len()).min(items.len()), entry);
    }
    (!items.is_empty()).then_some(Value::Array(items))
}

/// The `[` of the `toolchains` value in a settings file's text, as a char
/// offset just inside it, where the caret goes.
pub fn value_offset(text: &str) -> Option<usize> {
    let key = text.find("\"toolchains\"")?;
    let bracket = key + text[key..].find('[')?;
    Some(text[..bracket].chars().count() + 1)
}

/// What Fleet's "Edit in settings.json" does for the key (the forms probe:
/// the workspace's `.fleet/settings.json` opened with `"toolchains": []`
/// inserted and the caret in the brackets): the file made to hold the key
/// (an empty list when it had none; the rest kept), its path and the
/// caret's char offset.
pub fn prepare_workspace_edit(root: &Path) -> Result<(PathBuf, Option<usize>)> {
    let path = workspace_file(root);
    let mut map = match std::fs::read_to_string(&path) {
        Ok(text) => {
            let map = parse_object(&text).with_context(|| path.display().to_string())?;
            if map.contains_key(KEY) {
                return Ok((path, value_offset(&text)));
            }
            map
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Map::new(),
        Err(e) => return Err(e).with_context(|| path.display().to_string()),
    };
    map.insert(KEY.into(), Value::Array(Vec::new()));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    }
    let text = serde_json::to_string_pretty(&Value::Object(map))? + "\n";
    std::fs::write(&path, &text).with_context(|| path.display().to_string())?;
    Ok((path, value_offset(&text)))
}

/// Writes the choice for `kind` into the workspace's `.fleet/settings.json`
/// (`None` takes it out), keeping its other keys. A missing file is created
/// with its folder, unless there is nothing to write; one that cannot be
/// read as settings is left alone and named in the error; one the entry
/// was all of is removed. Fleet's
/// comments in that file do not survive the write (as in WEEP's own).
pub fn write_workspace(root: &Path, kind: &str, key: Option<&str>) -> Result<()> {
    let path = workspace_file(root);
    let mut map = match std::fs::read_to_string(&path) {
        Ok(text) => parse_object(&text).with_context(|| path.display().to_string())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if key.is_none() {
                return Ok(());
            }
            Map::new()
        }
        Err(e) => return Err(e).with_context(|| path.display().to_string()),
    };
    match with_choice(map.get(KEY), kind, key) {
        Some(v) => {
            map.insert(KEY.into(), v);
        }
        None => {
            if map.remove(KEY).is_some() && map.is_empty() {
                // Nothing else was in it: no empty file is left behind.
                return std::fs::remove_file(&path).with_context(|| path.display().to_string());
            }
        }
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    }
    let text = serde_json::to_string_pretty(&Value::Object(map))?;
    std::fs::write(&path, text + "\n").with_context(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_in_settings_json_inserts_the_key() {
        let tmp = tempfile::tempdir().unwrap();
        let (path, at) = prepare_workspace_edit(tmp.path()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "{\n  \"toolchains\": []\n}\n");
        assert_eq!(text.chars().nth(at.unwrap()), Some(']'));
        // Other keys stay; a key already there is left as it is.
        std::fs::write(&path, "{\"a\": 1}").unwrap();
        prepare_workspace_edit(tmp.path()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"a\": 1") && text.contains("\"toolchains\": []"));
        write_workspace(tmp.path(), "rust", Some("stable")).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();
        let (_, at) = prepare_workspace_edit(tmp.path()).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        assert_eq!(before.chars().nth(at.unwrap() - 1), Some('['));
    }

    #[test]
    fn entries_of_the_value() {
        let v = json!([
            {"kind": "rust", "key": "stable"},
            {"kind": "python"},
            "junk",
            {"kind": "rust", "key": "nightly"}
        ]);
        let e = entries(Some(&v));
        assert_eq!(e.len(), 2);
        assert_eq!(key_of(&e, "rust"), Some("stable"));
        assert!(entries(Some(&json!({"rust": "stable"}))).is_empty());
        assert!(entries(None).is_empty());
    }

    #[test]
    fn the_workspace_wins_over_the_user() {
        let ws = entries(Some(&json!([{"kind": "rust", "key": "PATH"}])));
        let user = entries(Some(
            &json!([{"kind": "rust", "key": "stable"}, {"kind": "go", "key": "1.22"}]),
        ));
        assert_eq!(chosen(&ws, &user, "rust").as_deref(), Some("PATH"));
        assert_eq!(chosen(&ws, &user, "go").as_deref(), Some("1.22"));
        assert_eq!(chosen(&[], &[], "rust"), None);
        let s = Settings::parse(r#"{"toolchains": [{"kind": "rust", "key": "beta"}]}"#).unwrap();
        assert_eq!(key_of(&s.toolchains(), "rust"), Some("beta"));
    }

    #[test]
    fn a_choice_replaces_its_kinds_entry_only() {
        let v = json!([{"kind": "go", "key": "1.22"}, {"kind": "rust", "key": "a"}, 7]);
        let set = with_choice(Some(&v), "rust", Some("b")).unwrap();
        assert_eq!(
            set,
            json!([{"kind": "go", "key": "1.22"}, {"kind": "rust", "key": "b"}, 7])
        );
        let cleared = with_choice(Some(&v), "rust", None).unwrap();
        assert_eq!(cleared, json!([{"kind": "go", "key": "1.22"}, 7]));
        assert_eq!(with_choice(None, "rust", None), None);
    }

    #[test]
    fn the_workspace_file_keeps_its_other_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        // Nothing to take out of a missing file: none is made.
        write_workspace(root, "rust", None).unwrap();
        assert!(!workspace_file(root).exists());
        std::fs::create_dir_all(root.join(".fleet")).unwrap();
        std::fs::write(
            workspace_file(root),
            "{\n  // Fleet's comment\n  \"rust-analyzer.checkOnSave\": false,\n}\n",
        )
        .unwrap();
        write_workspace(root, "rust", Some("stable")).unwrap();
        assert_eq!(read_workspace(root).unwrap()[0].key, "stable");
        // A file the entry was all of goes with it.
        let alone = tempfile::tempdir().unwrap();
        write_workspace(alone.path(), "rust", Some("stable")).unwrap();
        write_workspace(alone.path(), "rust", None).unwrap();
        assert!(!workspace_file(alone.path()).exists());
        let text = std::fs::read_to_string(workspace_file(root)).unwrap();
        assert!(text.contains("\"rust-analyzer.checkOnSave\": false"));
        write_workspace(root, "rust", None).unwrap();
        let text = std::fs::read_to_string(workspace_file(root)).unwrap();
        assert!(!text.contains("toolchains") && text.contains("checkOnSave"));
        // A file that is not settings is left alone.
        std::fs::write(workspace_file(root), "not json").unwrap();
        assert!(write_workspace(root, "rust", Some("x")).is_err());
        assert_eq!(
            std::fs::read_to_string(workspace_file(root)).unwrap(),
            "not json"
        );
    }
}
