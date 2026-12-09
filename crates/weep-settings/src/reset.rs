//! Fleet's "Reset to default" in its Settings tool (`docs/fleet-probe.md`,
//! "Reset to default"): which rows carry the modified mark and the reset
//! button, what a reset writes, and its tooltip's words. Measured in Fleet
//! 1.48: a row is marked while the scope's value differs from Fleet's
//! default (a key written with the default value is not marked); a reset
//! writes the default into the scope's own file, the key kept in its place,
//! in the workspace scope too (Fleet's default, not the user's value); the
//! tooltip is "Reset to default: " and the default as the row shows it.

use crate::Settings;
use serde_json::{Map, Value};
use std::path::Path;

/// The keys whose default depends on the machine, so no one value can be
/// written for it: `terminal.profile.default` (the first shell found when
/// unset; the Settings page's `pwsh` is Windows'). WEEP's own rule, as
/// Fleet's form for these was not seen.
pub const PLATFORM_DEFAULTS: &[&str] = &["terminal.profile.default"];

/// What a reset does to the scope's file.
#[derive(Clone, Debug, PartialEq)]
pub enum Reset {
    /// Writes the default as the key's value (Fleet's way).
    Write(Value),
    /// Takes the key out of the file: its default is unknown (`null` in the
    /// Settings schema) or depends on the machine (WEEP's own).
    Remove,
}

/// Whether two values are the same setting: numbers by value (`13` and
/// `13.0` are one size), arrays and objects element by element.
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, a)| y.get(k).is_some_and(|b| same(a, b)))
        }
        _ => a == b,
    }
}

/// Whether a row shows the modified mark and, under the pointer, the reset
/// button: the scope's value (`None`: the scope does not set the key)
/// differs from the default. A default of `null` is unknown: any value set
/// differs.
pub fn modified(value: Option<&Value>, default: &Value) -> bool {
    value.is_some_and(|v| !same(v, default))
}

/// What resetting `key`, whose default is `default`, does to the scope's file.
pub fn reset(key: &str, default: &Value) -> Reset {
    if default.is_null() || PLATFORM_DEFAULTS.contains(&key) {
        Reset::Remove
    } else {
        Reset::Write(default.clone())
    }
}

/// A default as the tooltip names it when the row has no label for it:
/// a string without its quotes, anything else as JSON (`13.0`, `false`, `[]`).
pub fn value_text(default: &Value) -> String {
    match default {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The reset button's tooltip: "Reset to default: On focus change", or
/// "Reset to default" alone where the default cannot be named.
pub fn tooltip(default: Option<&str>) -> String {
    match default {
        Some(d) => format!("Reset to default: {d}"),
        None => "Reset to default".to_string(),
    }
}

/// The tooltip of a global reset that takes the key out of WEEP's file
/// while Fleet's file sets it: what applies then is Fleet's file's value,
/// not the default (WEEP's own words).
pub const TOOLTIP_TO_FLEETS: &str = "Reset to the value in Fleet's settings.json";

/// The Settings tool's two scopes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The user's settings: WEEP's file over Fleet's.
    Global,
    /// A workspace's `.fleet/settings.json`.
    Workspace,
}

/// The value a row's mark is judged by (`modified`). In the workspace
/// scope, the workspace file's own (`workspace`; Fleet's rule). In the
/// global scope, the merged value where a reset writes the default, as
/// WEEP's file wins over Fleet's; but where a reset can only take the key
/// out (`Reset::Remove`), WEEP's own file's value alone: a value from
/// Fleet's file is one WEEP neither writes nor can cover with a default,
/// so a mark on it would stay through every reset (WEEP's own rule,
/// `docs/fleet-probe.md`, "Reset to default").
pub fn marked_value<'a>(
    scope: Scope,
    user: &'a Settings,
    workspace: Option<&'a Map<String, Value>>,
    key: &str,
    default: &Value,
) -> Option<&'a Value> {
    match scope {
        Scope::Workspace => workspace.and_then(|w| w.get(key)),
        Scope::Global => match reset(key, default) {
            Reset::Write(_) => user.get(key),
            Reset::Remove => user.own_value(key),
        },
    }
}

/// Whether a row shows the modified mark in `scope` (`marked_value`).
pub fn marked(
    scope: Scope,
    user: &Settings,
    workspace: Option<&Map<String, Value>>,
    key: &str,
    default: &Value,
) -> bool {
    modified(marked_value(scope, user, workspace, key, default), default)
}

/// A reset in the global scope: the default set in WEEP's file, which
/// wins over Fleet's, or the key taken out of it (`reset`); the caller
/// saves.
pub fn apply_global(user: &mut Settings, key: &str, default: &Value) {
    match reset(key, default) {
        Reset::Write(v) => user.set(key, v),
        Reset::Remove => user.unset(key),
    }
}

/// A reset in the workspace scope: Fleet's default, never the user's
/// value, written into the workspace's `.fleet/settings.json`, or the key
/// taken out of it.
pub fn apply_workspace(root: &Path, key: &str, default: &Value) -> anyhow::Result<()> {
    let value = match reset(key, default) {
        Reset::Write(v) => Some(v),
        Reset::Remove => None,
    };
    crate::workspace::set_key(root, key, value)
}

/// The reset button's tooltip in `scope`: `TOOLTIP_TO_FLEETS` where a
/// global reset takes the key out while Fleet's file sets it, else
/// `tooltip` with the default named (`named`).
pub fn tooltip_in(
    scope: Scope,
    user: &Settings,
    key: &str,
    default: &Value,
    named: Option<&str>,
) -> String {
    let to_fleets =
        scope == Scope::Global && reset(key, default) == Reset::Remove && user.in_fleets_file(key);
    if to_fleets {
        TOOLTIP_TO_FLEETS.to_string()
    } else {
        tooltip(named)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_row_is_modified_while_its_value_differs_from_the_default() {
        // Fleet: "autoSave": "Off" marked; written back as "OnFocus", unmarked.
        assert!(modified(Some(&json!("Off")), &json!("OnFocus")));
        assert!(!modified(Some(&json!("OnFocus")), &json!("OnFocus")));
        assert!(!modified(None, &json!("OnFocus")));
        // A size written as a whole number is the default's 13.0.
        assert!(!modified(Some(&json!(13)), &json!(13.0)));
        assert!(modified(Some(&json!(15)), &json!(13.0)));
        assert!(modified(Some(&json!([100])), &json!([])));
        assert!(!modified(Some(&json!([])), &json!([])));
        // An unknown default: anything set is modified.
        assert!(modified(Some(&json!(["target"])), &Value::Null));
    }

    #[test]
    fn a_reset_writes_the_default_unless_it_is_unknown_or_the_machines() {
        assert_eq!(
            reset("autoSave", &json!("OnFocus")),
            Reset::Write(json!("OnFocus"))
        );
        assert_eq!(reset("editor.guides", &json!([])), Reset::Write(json!([])));
        assert_eq!(reset("terminal.caretShape", &Value::Null), Reset::Remove);
        assert_eq!(
            reset("terminal.profile.default", &json!("pwsh")),
            Reset::Remove
        );
    }

    #[test]
    fn the_tooltip_names_the_default_as_fleet_does() {
        assert_eq!(
            tooltip(Some("On focus change")),
            "Reset to default: On focus change"
        );
        assert_eq!(
            tooltip(Some(&value_text(&json!(13.0)))),
            "Reset to default: 13.0"
        );
        assert_eq!(
            tooltip(Some(&value_text(&json!(false)))),
            "Reset to default: false"
        );
        assert_eq!(
            tooltip(Some(&value_text(&json!([])))),
            "Reset to default: []"
        );
        assert_eq!(
            tooltip(Some(&value_text(&json!("docker")))),
            "Reset to default: docker"
        );
        assert_eq!(tooltip(None), "Reset to default");
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("weep-settings-reset-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn files(name: &str, fleet: &str, weep: &str) -> (std::path::PathBuf, crate::Paths) {
        let dir = scratch(name);
        let paths = crate::Paths {
            weep: dir.join("weep.json"),
            fleet: dir.join("fleet.json"),
        };
        std::fs::write(&paths.fleet, fleet).unwrap();
        std::fs::write(&paths.weep, weep).unwrap();
        (dir, paths)
    }

    fn global(s: &Settings, key: &str, default: &Value) -> bool {
        marked(Scope::Global, s, None, key, default)
    }

    #[test]
    fn the_user_scope_writes_the_default_into_weeps_file_over_fleets() {
        let (dir, paths) = files(
            "write",
            r#"{"autoSave": "Off", "editor.fontSize": 17}"#,
            r#"{"editor.fontSize": 15}"#,
        );
        let default = json!("OnFocus");
        let mut s = Settings::load(&paths);
        // Fleet's file alone sets `autoSave`: marked, as WEEP's default
        // written into its own file covers Fleet's.
        assert!(global(&s, "autoSave", &default));
        apply_global(&mut s, "autoSave", &default);
        assert!(!global(&s, "autoSave", &default));
        // Both files set the size: reset, the default wins over Fleet's 17.
        assert!(global(&s, "editor.fontSize", &json!(13.0)));
        apply_global(&mut s, "editor.fontSize", &json!(13.0));
        assert!(!global(&s, "editor.fontSize", &json!(13.0)));
        // A reload before the save keeps both.
        s.reload(&paths);
        assert!(!global(&s, "autoSave", &default));
        assert!(!global(&s, "editor.fontSize", &json!(13.0)));
        s.save(&paths.weep).unwrap();
        let again = Settings::load(&paths);
        assert_eq!(again.str("autoSave"), Some("OnFocus"));
        assert!(!global(&again, "autoSave", &default));
        assert_eq!(again.f64("editor.fontSize"), Some(13.0));
        assert!(!global(&again, "editor.fontSize", &json!(13.0)));
        // Fleet's file is never written.
        assert_eq!(
            std::fs::read_to_string(&paths.fleet).unwrap(),
            r#"{"autoSave": "Off", "editor.fontSize": 17}"#
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_taken_out_of_weeps_file_falls_back_to_fleets() {
        let (dir, paths) = files(
            "remove",
            r#"{"terminal.caretShape": "Block"}"#,
            r#"{"terminal.caretShape": "Underline", "terminal.profile.default": "zsh", "theme": "light"}"#,
        );
        let caret = Value::Null;
        let profile = json!("pwsh");
        let mut s = Settings::load(&paths);
        assert!(global(&s, "terminal.caretShape", &caret));
        assert!(global(&s, "terminal.profile.default", &profile));
        apply_global(&mut s, "terminal.caretShape", &caret);
        apply_global(&mut s, "terminal.profile.default", &profile);
        // At once in the merged view, Fleet's value where its file has one;
        // the marks go, Fleet's value being no value of WEEP's file.
        assert_eq!(s.str("terminal.caretShape"), Some("Block"));
        assert_eq!(s.get("terminal.profile.default"), None);
        assert!(!s.is_own("terminal.caretShape"));
        assert!(!global(&s, "terminal.caretShape", &caret));
        assert!(!global(&s, "terminal.profile.default", &profile));
        // A reload before the save keeps the removal and the marks off.
        s.reload(&paths);
        assert_eq!(s.str("terminal.caretShape"), Some("Block"));
        assert!(!global(&s, "terminal.caretShape", &caret));
        assert!(!global(&s, "terminal.profile.default", &profile));
        s.save(&paths.weep).unwrap();
        let file: Value =
            serde_json::from_str(&std::fs::read_to_string(&paths.weep).unwrap()).unwrap();
        assert_eq!(file, json!({"theme": "light"}));
        let again = Settings::load(&paths);
        assert!(!global(&again, "terminal.caretShape", &caret));
        assert!(!global(&again, "terminal.profile.default", &profile));
        // Set again after a removal, the key is written and marked.
        s.set("terminal.profile.default", json!("bash"));
        assert!(global(&s, "terminal.profile.default", &profile));
        s.save(&paths.weep).unwrap();
        let again = Settings::load(&paths);
        assert_eq!(again.str("terminal.profile.default"), Some("bash"));
        assert!(global(&again, "terminal.profile.default", &profile));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_global_reset_of_an_unknown_default_leaves_the_row_unmarked_over_fleets_file() {
        // The review's case: `files.exclude` (default `null`) set in both
        // files. Taken out of WEEP's file, Fleet's value applies again; the
        // row is unmarked, and its button says whose value comes back.
        let (dir, paths) = files(
            "fleets",
            r#"{"files.exclude": ["dist"], "terminal.profiles": [{"name": "x"}]}"#,
            r#"{"files.exclude": ["target"]}"#,
        );
        let unknown = Value::Null;
        let mut s = Settings::load(&paths);
        assert!(global(&s, "files.exclude", &unknown));
        assert_eq!(
            tooltip_in(Scope::Global, &s, "files.exclude", &unknown, None),
            TOOLTIP_TO_FLEETS
        );
        // Fleet's file alone: no mark (nothing of WEEP's to take out).
        assert!(!global(&s, "terminal.profiles", &unknown));
        apply_global(&mut s, "files.exclude", &unknown);
        assert_eq!(s.get("files.exclude"), Some(&json!(["dist"])));
        assert!(!global(&s, "files.exclude", &unknown));
        s.reload(&paths);
        assert!(!global(&s, "files.exclude", &unknown));
        s.save(&paths.weep).unwrap();
        assert!(!global(&Settings::load(&paths), "files.exclude", &unknown));
        // Without Fleet's file setting it, the default's own words.
        assert_eq!(
            tooltip_in(Scope::Global, &s, "weep.todo.patterns", &unknown, None),
            "Reset to default"
        );
        assert_eq!(
            tooltip_in(Scope::Workspace, &s, "files.exclude", &unknown, None),
            "Reset to default"
        );
        assert_eq!(
            tooltip_in(
                Scope::Global,
                &s,
                "autoSave",
                &json!("OnFocus"),
                Some("On focus change")
            ),
            "Reset to default: On focus change"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_workspace_scope_writes_fleets_default_not_the_users_value() {
        let root = scratch("workspace");
        std::fs::create_dir_all(root.join(".fleet")).unwrap();
        std::fs::write(
            crate::workspace::file(&root),
            r#"{"autoSave": "AfterDelay", "editor.lineSpacing": 2.0, "files.exclude": ["x"]}"#,
        )
        .unwrap();
        let default = json!("OnFocus");
        // The user's own "Off" plays no part in the workspace's mark.
        let user = Settings::parse(r#"{"autoSave": "Off", "editor.lineSpacing": 3.0}"#).unwrap();
        let mark = |key: &str, default: &Value| {
            let layer = crate::workspace::read(&root).unwrap();
            marked(Scope::Workspace, &user, Some(&layer), key, default)
        };
        assert!(mark("autoSave", &default));
        assert!(mark("files.exclude", &Value::Null));
        // Unset in the workspace's file: unmarked there, whatever the user's.
        assert!(!mark("editor.fontSize", &json!(13.0)));
        apply_workspace(&root, "autoSave", &default).unwrap();
        let layer = crate::workspace::read(&root).unwrap();
        assert_eq!(layer.get("autoSave"), Some(&json!("OnFocus")));
        assert_eq!(layer.get("editor.lineSpacing"), Some(&json!(2.0)));
        assert!(!mark("autoSave", &default));
        assert_eq!(user.with_workspace(&layer).str("autoSave"), Some("OnFocus"));
        // `Reset::Remove` takes the key out of the workspace's file; the
        // user's own file is not touched.
        apply_workspace(&root, "files.exclude", &Value::Null).unwrap();
        assert!(!crate::workspace::read(&root)
            .unwrap()
            .contains_key("files.exclude"));
        assert!(!mark("files.exclude", &Value::Null));
        assert_eq!(user.str("autoSave"), Some("Off"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
