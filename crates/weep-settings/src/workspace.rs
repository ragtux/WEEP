//! M10: the workspace's own settings, Fleet's `.fleet/settings.json` in the
//! workspace's folder (the Settings tool's workspace scope; the forms probe
//! saw Fleet's "Edit in settings.json" there open that file). A key the
//! workspace's file sets overrides the user's (WEEP's file over Fleet's) for
//! that workspace, for every key, as Fleet's scopes do; the rest of the
//! user's settings still apply. `toolchains` reads its own way
//! (`crate::toolchains`): per kind, not per key.

use crate::{parse_object, Settings};
use anyhow::{Context, Result};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The workspace's settings file.
pub fn file(root: &Path) -> PathBuf {
    root.join(".fleet").join("settings.json")
}

/// The workspace file's keys; none when it has no file. One that cannot be
/// read as settings is an error naming it.
pub fn read(root: &Path) -> Result<Map<String, Value>> {
    let path = file(root);
    match std::fs::read_to_string(&path) {
        Ok(text) => parse_object(&text).with_context(|| path.display().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

/// When the workspace file last changed (`None`: there is none).
pub fn stamp(root: &Path) -> Option<SystemTime> {
    std::fs::metadata(file(root))
        .and_then(|m| m.modified())
        .ok()
}

impl Settings {
    /// These settings with a workspace's keys over them: each key the
    /// layer sets wins, the others stay. What WEEP's own file sets (the
    /// Global scope's modified marks) is unchanged.
    pub fn with_workspace(&self, layer: &Map<String, Value>) -> Settings {
        let mut out = self.clone();
        for (k, v) in layer {
            out.values.insert(k.clone(), v.clone());
        }
        out
    }

    /// WEEP's file over Fleet's, then the workspace's over both.
    pub fn load_for_workspace(paths: &crate::Paths, root: &Path) -> Settings {
        let user = Settings::load(paths);
        match read(root) {
            Ok(layer) => user.with_workspace(&layer),
            Err(e) => {
                eprintln!("weep: {e:#}; ignored");
                user
            }
        }
    }
}

/// `map` with `key` set to `value`, or taken out for `None`.
pub fn with_key(
    mut map: Map<String, Value>,
    key: &str,
    value: Option<Value>,
) -> Map<String, Value> {
    match value {
        Some(v) => {
            map.insert(key.to_string(), v);
        }
        None => {
            map.remove(key);
        }
    }
    map
}

/// Writes `key` into the workspace's file (`None` takes it out), keeping
/// its other keys. A missing file is created with its folder unless there
/// is nothing to write; a file left with no key is removed; one that cannot
/// be read as settings is left alone and named in the error.
pub fn set_key(root: &Path, key: &str, value: Option<Value>) -> Result<()> {
    let path = file(root);
    let exists = path.exists();
    if !exists && value.is_none() {
        return Ok(());
    }
    let map = with_key(read(root)?, key, value);
    if map.is_empty() {
        if exists {
            std::fs::remove_file(&path).with_context(|| path.display().to_string())?;
        }
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    }
    let text = serde_json::to_string_pretty(&Value::Object(map))? + "\n";
    std::fs::write(&path, text).with_context(|| path.display().to_string())
}

/// Where the caret goes for `key` in a settings file's text: just inside
/// its value's brackets, or at the start of any other value.
pub fn key_offset(text: &str, key: &str) -> Option<usize> {
    let at = text.find(&format!("\"{key}\""))?;
    let colon = at + text[at..].find(':')?;
    let rest = &text[colon + 1..];
    let start = colon + 1 + (rest.len() - rest.trim_start().len());
    let inside = matches!(text[start..].chars().next(), Some('[' | '{'));
    Some(text[..start].chars().count() + usize::from(inside))
}

/// "Edit in settings.json" in the workspace scope: the workspace's file,
/// made to hold `key` (with `empty` as its value when it had none; the rest
/// kept), its path and the caret's char offset (`None` for no key, or for a
/// file that could not be read as settings and was left alone).
pub fn prepare_edit(root: &Path, key: Option<(&str, Value)>) -> Result<(PathBuf, Option<usize>)> {
    let path = file(root);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).with_context(|| path.display().to_string()),
    };
    let Some((key, empty)) = key else {
        if text.is_none() {
            write_map(&path, &Map::new())?;
        }
        return Ok((path, None));
    };
    let map = match &text {
        Some(text) => match parse_object(text) {
            Ok(map) => map,
            Err(_) => return Ok((path, None)),
        },
        None => Map::new(),
    };
    if map.contains_key(key) {
        let text = text.unwrap_or_default();
        return Ok((path, key_offset(&text, key)));
    }
    let text = write_map(&path, &with_key(map, key, Some(empty)))?;
    Ok((path, key_offset(&text, key)))
}

fn write_map(path: &Path, map: &Map<String, Value>) -> Result<String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    }
    let text = serde_json::to_string_pretty(&Value::Object(map.clone()))? + "\n";
    std::fs::write(path, &text).with_context(|| path.display().to_string())?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "weep-settings-workspace-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_workspace_key_overrides_the_users_for_any_key() {
        let user = Settings::parse(r#"{"autoSave": "OnFocus", "editor.tabSize": 2}"#).unwrap();
        let layer = json!({"autoSave": "Off", "editor.formatOnSave": true});
        let both = user.with_workspace(layer.as_object().unwrap());
        assert_eq!(both.str("autoSave"), Some("Off"));
        assert_eq!(both.usize("editor.tabSize"), Some(2));
        assert!(both.editor_format_on_save());
        // The Global scope's modified marks are the user's file's alone.
        assert!(!both.is_own("editor.formatOnSave"));
        assert!(both.is_own("autoSave"));
        assert_eq!(user.str("autoSave"), Some("OnFocus"));
    }

    #[test]
    fn keys_are_written_and_taken_out_keeping_the_rest() {
        let root = scratch("set");
        set_key(&root, "autoSave", None).unwrap();
        assert!(!file(&root).exists(), "nothing to write makes no file");
        set_key(&root, "autoSave", Some(json!("Off"))).unwrap();
        set_key(&root, "editor.formatOnSave", Some(json!(true))).unwrap();
        let map = read(&root).unwrap();
        assert_eq!(map.get("autoSave"), Some(&json!("Off")));
        assert_eq!(map.get("editor.formatOnSave"), Some(&json!(true)));
        set_key(&root, "autoSave", None).unwrap();
        assert_eq!(read(&root).unwrap().len(), 1);
        set_key(&root, "editor.formatOnSave", None).unwrap();
        assert!(!file(&root).exists(), "an emptied file goes");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unreadable_file_is_left_alone() {
        let root = scratch("bad");
        std::fs::create_dir_all(root.join(".fleet")).unwrap();
        std::fs::write(file(&root), "{ not json").unwrap();
        assert!(set_key(&root, "autoSave", Some(json!("Off"))).is_err());
        assert_eq!(std::fs::read_to_string(file(&root)).unwrap(), "{ not json");
        assert_eq!(
            prepare_edit(&root, Some(("files.exclude", json!([]))))
                .unwrap()
                .1,
            None
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_caret_goes_inside_the_value() {
        let text = "{\n  \"files.exclude\": [],\n  \"autoSave\": \"Off\"\n}\n";
        let list = key_offset(text, "files.exclude").unwrap();
        assert_eq!(text.chars().nth(list - 1), Some('['));
        let word = key_offset(text, "autoSave").unwrap();
        assert_eq!(text.chars().nth(word), Some('"'));
        assert_eq!(key_offset(text, "missing"), None);
    }

    #[test]
    fn edit_in_settings_json_adds_the_key_once() {
        let root = scratch("edit");
        let (path, at) = prepare_edit(&root, Some(("files.exclude", json!([])))).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.chars().nth(at.unwrap() - 1), Some('['));
        set_key(&root, "autoSave", Some(json!("Off"))).unwrap();
        let (_, again) = prepare_edit(&root, Some(("files.exclude", json!([])))).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.chars().nth(again.unwrap() - 1), Some('['));
        assert_eq!(read(&root).unwrap().len(), 2);
        let (_, none) = prepare_edit(&root, None).unwrap();
        assert_eq!(none, None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_workspace_with_no_file_gets_an_empty_one_to_edit() {
        let root = scratch("empty");
        let (path, at) = prepare_edit(&root, None).unwrap();
        assert_eq!(at, None);
        assert_eq!(read(&root).unwrap().len(), 0);
        assert!(path.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
