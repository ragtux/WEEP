//! Fleet's "Reset to default" in its Settings tool (`docs/fleet-probe.md`,
//! "Reset to default"): which rows carry the modified mark and the reset
//! button, what a reset writes, and its tooltip's words. Measured in Fleet
//! 1.48: a row is marked while the scope's value differs from Fleet's
//! default (a key written with the default value is not marked); a reset
//! writes the default into the scope's own file, the key kept in its place,
//! in the workspace scope too (Fleet's default, not the user's value); the
//! tooltip is "Reset to default: " and the default as the row shows it.

use serde_json::Value;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;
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

    #[test]
    fn the_user_scope_writes_the_default_into_weeps_file_over_fleets() {
        let dir = scratch("write");
        let paths = crate::Paths {
            weep: dir.join("weep.json"),
            fleet: dir.join("fleet.json"),
        };
        std::fs::write(&paths.fleet, r#"{"autoSave": "Off"}"#).unwrap();
        std::fs::write(&paths.weep, r#"{"editor.fontSize": 15}"#).unwrap();
        let mut s = Settings::load(&paths);
        assert!(modified(s.get("autoSave"), &json!("OnFocus")));
        let Reset::Write(v) = reset("autoSave", &json!("OnFocus")) else {
            panic!("a known default is written");
        };
        s.set("autoSave", v);
        s.save(&paths.weep).unwrap();
        let again = Settings::load(&paths);
        assert_eq!(again.str("autoSave"), Some("OnFocus"));
        assert!(!modified(again.get("autoSave"), &json!("OnFocus")));
        assert_eq!(again.f64("editor.fontSize"), Some(15.0));
        // Fleet's file is never written.
        assert_eq!(
            std::fs::read_to_string(&paths.fleet).unwrap(),
            r#"{"autoSave": "Off"}"#
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_taken_out_of_weeps_file_falls_back_to_fleets() {
        let dir = scratch("remove");
        let paths = crate::Paths {
            weep: dir.join("weep.json"),
            fleet: dir.join("fleet.json"),
        };
        std::fs::write(&paths.fleet, r#"{"terminal.caretShape": "Block"}"#).unwrap();
        std::fs::write(
            &paths.weep,
            r#"{"terminal.caretShape": "Underline", "terminal.profile.default": "zsh", "theme": "light"}"#,
        )
        .unwrap();
        let mut s = Settings::load(&paths);
        s.unset("terminal.caretShape");
        s.unset("terminal.profile.default");
        // At once in the merged view, Fleet's value where its file has one.
        assert_eq!(s.str("terminal.caretShape"), Some("Block"));
        assert_eq!(s.get("terminal.profile.default"), None);
        assert!(!s.is_own("terminal.caretShape"));
        // A reload before the save keeps the removal.
        s.reload(&paths);
        assert_eq!(s.str("terminal.caretShape"), Some("Block"));
        s.save(&paths.weep).unwrap();
        let file: Value =
            serde_json::from_str(&std::fs::read_to_string(&paths.weep).unwrap()).unwrap();
        assert_eq!(file, json!({"theme": "light"}));
        // Set again after a removal, the key is written.
        s.set("terminal.profile.default", json!("bash"));
        s.save(&paths.weep).unwrap();
        assert_eq!(
            Settings::load(&paths).str("terminal.profile.default"),
            Some("bash")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_workspace_scope_writes_fleets_default_not_the_users_value() {
        let root = scratch("workspace");
        std::fs::create_dir_all(root.join(".fleet")).unwrap();
        std::fs::write(
            crate::workspace::file(&root),
            r#"{"autoSave": "AfterDelay", "editor.lineSpacing": 2.0}"#,
        )
        .unwrap();
        let user = Settings::parse(r#"{"autoSave": "Off"}"#).unwrap();
        let layer = crate::workspace::read(&root).unwrap();
        assert!(modified(layer.get("autoSave"), &json!("OnFocus")));
        let Reset::Write(v) = reset("autoSave", &json!("OnFocus")) else {
            panic!("a known default is written");
        };
        crate::workspace::set_key(&root, "autoSave", Some(v)).unwrap();
        let layer = crate::workspace::read(&root).unwrap();
        assert_eq!(layer.get("autoSave"), Some(&json!("OnFocus")));
        assert_eq!(layer.get("editor.lineSpacing"), Some(&json!(2.0)));
        assert!(!modified(layer.get("autoSave"), &json!("OnFocus")));
        assert_eq!(user.with_workspace(&layer).str("autoSave"), Some("OnFocus"));
        // `Reset::Remove` takes the key out of the workspace's file.
        crate::workspace::set_key(&root, "editor.lineSpacing", None).unwrap();
        assert!(!crate::workspace::read(&root)
            .unwrap()
            .contains_key("editor.lineSpacing"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
