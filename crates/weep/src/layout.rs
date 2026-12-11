//! The state a worksace was left with: which panels are open and how wide,
//! the recent files (what Fleet keeps as `RecentNavigationEntity` rows) and
//! whether the Goto preview is hidden (`GotoPanelViewState.isPreviewHidden`),
//! kept per workspace root in `~/.config/weep/layout.json` (Fleet keeps the
//! same in its local storage). The roots in the file, by when they were last
//! opened, are the recent workspaces.
//!
//! The workspace's breakpoints (M8) live in the same entry under
//! `breakpoints`, written on their own ([`Layout::save_breakpoints`]) and
//! kept when the rest of the entry is saved; so do its exception
//! breakpoints under `exceptionBreakpoints` ([`Layout::save_exceptions`]).

use crate::breakpoints::ExceptionBreakpoint;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelLayout {
    pub open: bool,
    pub size: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub left: PanelLayout,
    pub bottom: PanelLayout,
    pub right: PanelLayout,
    /// Most recent first.
    pub recent: Vec<PathBuf>,
    pub goto_preview_hidden: bool,
    /// The run configurations started, by name, most recent first (the Run
    /// & Debug popup's Recent section, M6).
    pub recent_runs: Vec<String>,
    /// Smart Mode (M7): on unless the lightning button turned it off for
    /// this workspace (Fleet keeps the choice per workspace too).
    pub smart_mode: bool,
    /// The zoom of the text of the split that was active (`zoom.rs`), 1 for
    /// none: the splits are not kept, so the one a workspace opens with
    /// takes it. `editorZoom`, WEEP's own key.
    pub editor_zoom: f32,
}

/// A breakpoint as `layout.json` keeps it (M8): the file relative to the
/// workspace root, the 0-based line, and what the user set on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedBreakpoint {
    pub path: PathBuf,
    pub line: usize,
    pub enabled: bool,
    pub condition: Option<String>,
    pub log_message: Option<String>,
    /// DAP's `hitCondition`, kept as `hitCondition`.
    pub hit_condition: Option<String>,
}

/// The entry's `breakpoints` array.
fn breakpoints_to_json(list: &[SavedBreakpoint]) -> Value {
    Value::Array(
        list.iter()
            .map(|b| {
                let mut o = Map::new();
                // Forward slashes, so a workspace on a shared disk reads the
                // same on every platform.
                let path = b
                    .path
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                o.insert("path".into(), Value::String(path));
                o.insert("line".into(), json!(b.line));
                o.insert("enabled".into(), Value::Bool(b.enabled));
                if let Some(c) = &b.condition {
                    o.insert("condition".into(), Value::String(c.clone()));
                }
                if let Some(l) = &b.log_message {
                    o.insert("logMessage".into(), Value::String(l.clone()));
                }
                if let Some(h) = &b.hit_condition {
                    o.insert("hitCondition".into(), Value::String(h.clone()));
                }
                Value::Object(o)
            })
            .collect(),
    )
}

fn breakpoints_from_json(value: Option<&Value>) -> Vec<SavedBreakpoint> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);
    items
        .iter()
        .filter_map(|v| {
            Some(SavedBreakpoint {
                path: PathBuf::from(v.get("path")?.as_str()?),
                line: v.get("line")?.as_u64()? as usize,
                enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                condition: text(v, "condition"),
                log_message: text(v, "logMessage"),
                hit_condition: text(v, "hitCondition"),
            })
        })
        .collect()
}

/// M12: the entry's `recentLocations` array (paths relative to the root,
/// with forward slashes as `breakpoints`' are).
fn locations_to_json(list: &[crate::recent_locations::Place]) -> Value {
    Value::Array(
        list.iter()
            .map(|p| {
                let path = p
                    .path
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                json!({"path": path, "line": p.line, "changed": p.changed, "at": p.at})
            })
            .collect(),
    )
}

fn locations_from_json(value: Option<&Value>) -> Vec<crate::recent_locations::Place> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|v| {
            Some(crate::recent_locations::Place {
                at: v.get("at").and_then(Value::as_u64).unwrap_or(0),
                ..crate::recent_locations::Place::new(
                    PathBuf::from(v.get("path")?.as_str()?),
                    v.get("line")?.as_u64()? as usize,
                    v.get("changed").and_then(Value::as_bool).unwrap_or(false),
                )
            })
        })
        .collect()
}

/// The name the build tool's choices had in an entry until 2026-12-09,
/// when the cargo-named ids of common things were renamed.
const OLD_BUILD_CHOICES: &str = "cargoFeatures";

/// The entry's build tool's choices: `buildChoices`, else what an older
/// WEEP wrote under [`OLD_BUILD_CHOICES`].
fn build_choices(entry: &Value) -> Option<Value> {
    entry
        .get("buildChoices")
        .or_else(|| entry.get(OLD_BUILD_CHOICES))
        .cloned()
}

/// The entry's `exceptionBreakpoints` array: `filter`, `label`, `enabled`.
fn exceptions_to_json(list: &[ExceptionBreakpoint]) -> Value {
    Value::Array(
        list.iter()
            .map(|e| json!({"filter": e.filter, "label": e.label, "enabled": e.enabled}))
            .collect(),
    )
}

fn exceptions_from_json(value: Option<&Value>) -> Vec<ExceptionBreakpoint> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|v| {
            let filter = v.get("filter")?.as_str()?.to_string();
            Some(ExceptionBreakpoint {
                label: v
                    .get("label")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| filter.clone()),
                enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(false),
                filter,
            })
        })
        .collect()
}

/// Writes `text` to a temporary file beside `path` and renames it over
/// `path`, so a kill mid-write leaves the old file or the new one, never
/// half of one (the session is written while WEEP runs).
fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn session_json(roots: &[PathBuf]) -> Value {
    Value::Array(
        roots
            .iter()
            .map(|p| Value::String(p.display().to_string()))
            .collect(),
    )
}

/// The roots of a `session.json`; anything else in it is skipped.
fn session_from_json(text: Option<&str>) -> Vec<PathBuf> {
    let value = text.and_then(|t| serde_json::from_str::<Value>(t).ok());
    let Some(Value::Array(items)) = value.as_ref().and_then(|v| v.get("workspaces")) else {
        return Vec::new();
    };
    let mut roots: Vec<PathBuf> = Vec::new();
    for root in items.iter().filter_map(Value::as_str).map(PathBuf::from) {
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Layout {
    /// A fresh Fleet window: the Files island open at 360, the others closed,
    /// the Goto preview shown (Fleet's stored default).
    pub fn fresh() -> Layout {
        use crate::theme::metrics::*;
        Layout {
            left: PanelLayout {
                open: true,
                size: LEFT_PANEL_WIDTH,
            },
            bottom: PanelLayout {
                open: false,
                size: BOTTOM_PANEL_HEIGHT,
            },
            right: PanelLayout {
                open: false,
                size: RIGHT_PANEL_WIDTH,
            },
            recent: Vec::new(),
            goto_preview_hidden: false,
            recent_runs: Vec::new(),
            smart_mode: true,
            editor_zoom: 1.,
        }
    }

    fn file() -> Option<PathBuf> {
        weep_settings::weep_config_dir().map(|d| d.join("layout.json"))
    }

    fn read_all() -> Map<String, Value> {
        Self::file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| match v {
                Value::Object(m) => Some(m),
                _ => None,
            })
            .unwrap_or_default()
    }

    pub fn load(root: &Path) -> Layout {
        let all = Self::read_all();
        let Some(entry) = all.get(&root.display().to_string()) else {
            return Layout::fresh();
        };
        let fresh = Layout::fresh();
        let panel = |name: &str, default: PanelLayout| -> PanelLayout {
            let Some(v) = entry.get(name) else {
                return default;
            };
            PanelLayout {
                open: v
                    .get("open")
                    .and_then(Value::as_bool)
                    .unwrap_or(default.open),
                size: v
                    .get("size")
                    .and_then(Value::as_f64)
                    .map(|s| s as f32)
                    .unwrap_or(default.size),
            }
        };
        let recent = entry
            .get("recent")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_str().map(PathBuf::from))
                    .collect()
            })
            .unwrap_or_default();
        Layout {
            left: panel("left", fresh.left),
            bottom: panel("bottom", fresh.bottom),
            right: panel("right", fresh.right),
            recent,
            goto_preview_hidden: entry
                .get("gotoPreviewHidden")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            recent_runs: entry
                .get("recentRuns")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            smart_mode: entry
                .get("smartMode")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            editor_zoom: entry
                .get("editorZoom")
                .and_then(Value::as_f64)
                .map(|z| {
                    use crate::zoom::{LOCAL_MAX, LOCAL_MIN};
                    (z as f32).clamp(LOCAL_MIN as f32 / 100., LOCAL_MAX as f32 / 100.)
                })
                .unwrap_or(1.),
        }
    }

    pub fn save(&self, root: &Path) {
        let Some(path) = Self::file() else { return };
        let mut all = Self::read_all();
        let entry = self.entry_json(all.get(&root.display().to_string()));
        all.insert(root.display().to_string(), entry);
        Self::write_all(&path, all);
    }

    /// The workspace's entry, keeping what `previous` holds that this
    /// struct does not (the breakpoints and exception breakpoints, M8; the
    /// Cargo tool's feature choices, M9).
    fn entry_json(&self, previous: Option<&Value>) -> Value {
        let panel = |p: PanelLayout| json!({"open": p.open, "size": p.size});
        let recent: Vec<Value> = self
            .recent
            .iter()
            .map(|p| Value::String(p.display().to_string()))
            .collect();
        let mut entry = json!({
            "left": panel(self.left),
            "bottom": panel(self.bottom),
            "right": panel(self.right),
            "recent": recent,
            "gotoPreviewHidden": self.goto_preview_hidden,
            "recentRuns": self.recent_runs,
            "smartMode": self.smart_mode,
            "opened": now_secs(),
        });
        if self.editor_zoom != 1. {
            // On whole percents (an f32's 1.2 is 1.2000000476837158).
            entry["editorZoom"] = json!((self.editor_zoom * 100.).round() as f64 / 100.);
        }
        for key in [
            "breakpoints",
            "exceptionBreakpoints",
            "notificationsMuted",
            "sqlConnections",
            "databaseTree",
            "recentLocations",
            "bookmarks",
            "workspaceName",
        ] {
            if let Some(b) = previous.and_then(|p| p.get(key)) {
                entry[key] = b.clone();
            }
        }
        // The build tool's choices, under the name they had until
        // 2026-12-09 too.
        if let Some(choices) = previous.and_then(build_choices) {
            entry["buildChoices"] = choices;
        }
        entry
    }

    /// The breakpoints `layout.json` holds for `root` (M8).
    pub fn load_breakpoints(root: &Path) -> Vec<SavedBreakpoint> {
        let all = Self::read_all();
        breakpoints_from_json(
            all.get(&root.display().to_string())
                .and_then(|e| e.get("breakpoints")),
        )
    }

    /// Writes `root`'s breakpoints, leaving the rest of its entry (a root
    /// the file did not know gets a fresh layout beside them).
    pub fn save_breakpoints(root: &Path, list: &[SavedBreakpoint]) {
        Self::save_key(root, "breakpoints", breakpoints_to_json(list));
    }

    /// The exception breakpoints `layout.json` holds for `root` (M8).
    pub fn load_exceptions(root: &Path) -> Vec<ExceptionBreakpoint> {
        let all = Self::read_all();
        exceptions_from_json(
            all.get(&root.display().to_string())
                .and_then(|e| e.get("exceptionBreakpoints")),
        )
    }

    /// Writes `root`'s exception breakpoints, as [`Self::save_breakpoints`].
    pub fn save_exceptions(root: &Path, list: &[ExceptionBreakpoint]) {
        Self::save_key(root, "exceptionBreakpoints", exceptions_to_json(list));
    }

    /// The build tool's tool's choices `layout.json` holds for `root`
    /// (M9's feature choices, since M12 any build tool's); `None` while
    /// the user has chosen none.
    pub fn load_cargo_features(root: &Path) -> Option<Value> {
        let all = Self::read_all();
        build_choices(all.get(&root.display().to_string())?)
    }

    /// Writes `root`'s build choices, as [`Self::save_breakpoints`], under
    /// `buildChoices` alone: the old name goes.
    pub fn save_cargo_features(root: &Path, value: Value) {
        Self::edit_entry(root, |entry| {
            entry["buildChoices"] = value;
            if let Value::Object(m) = entry {
                m.remove(OLD_BUILD_CHOICES);
            }
        });
    }

    /// M10: "Mute All Notifications" as the workspace was left with it
    /// (Fleet has no settings key for it; it is kept as the Goto preview's
    /// state is, per workspace).
    pub fn load_notifications_muted(root: &Path) -> bool {
        Self::read_all()
            .get(&root.display().to_string())
            .and_then(|e| e.get("notificationsMuted"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub fn save_notifications_muted(root: &Path, muted: bool) {
        Self::save_key(root, "notificationsMuted", Value::Bool(muted));
    }

    /// The databases pack: the connection each SQL file of `root` runs on
    /// (`workspace/console.rs` reads and writes the value's shape), kept
    /// here and not in the workspace's shared files.
    pub fn load_sql_connections(root: &Path) -> Option<Value> {
        let all = Self::read_all();
        all.get(&root.display().to_string())?
            .get("sqlConnections")
            .cloned()
    }

    pub fn save_sql_connections(root: &Path, value: Value) {
        Self::save_key(root, "sqlConnections", value);
    }

    /// The Database tool's folds and selection (the databases pack).
    pub fn load_database_tree(root: &Path) -> Option<Value> {
        let all = Self::read_all();
        all.get(&root.display().to_string())?
            .get("databaseTree")
            .cloned()
    }

    pub fn save_database_tree(root: &Path, value: Value) {
        Self::save_key(root, "databaseTree", value);
    }

    /// M12: the recent locations `layout.json` holds for `root`, newest
    /// first: `{ "path": relative, "line": 0-based, "changed": bool }`.
    pub fn load_recent_locations(root: &Path) -> Vec<crate::recent_locations::Place> {
        let all = Self::read_all();
        locations_from_json(
            all.get(&root.display().to_string())
                .and_then(|e| e.get("recentLocations")),
        )
    }

    pub fn save_recent_locations(root: &Path, list: &[crate::recent_locations::Place]) {
        Self::save_key(root, "recentLocations", locations_to_json(list));
    }

    /// M12: the workspace's bookmarks (`bookmarks.rs` reads and writes the
    /// array's rows).
    pub fn load_bookmarks(root: &Path) -> Option<Value> {
        let all = Self::read_all();
        all.get(&root.display().to_string())?
            .get("bookmarks")
            .cloned()
    }

    pub fn save_bookmarks(root: &Path, value: Value) {
        Self::save_key(root, "bookmarks", value);
    }

    /// The name "Rename Workspace..." gave `root` (Fleet keeps it with the
    /// recent workspace and shows it in the toolbar and the workspace menu).
    pub fn load_workspace_name(root: &Path) -> Option<String> {
        workspace_name_of(Self::read_all().get(&root.display().to_string()))
    }

    /// Every named workspace's name, by root, for the recent rows.
    pub fn workspace_names() -> std::collections::HashMap<PathBuf, String> {
        Self::read_all()
            .iter()
            .filter_map(|(root, v)| Some((PathBuf::from(root), workspace_name_of(Some(v))?)))
            .collect()
    }

    /// None (or an empty name) goes back to the folder's name.
    pub fn save_workspace_name(root: &Path, name: Option<&str>) {
        let name = name.map(str::trim).filter(|n| !n.is_empty());
        Self::save_key(
            root,
            "workspaceName",
            name.map_or(Value::Null, |n| Value::String(n.to_string())),
        );
    }

    fn save_key(root: &Path, name: &str, value: Value) {
        Self::edit_entry(root, |entry| entry[name] = value);
    }

    /// Changes `root`'s entry (a fresh layout for a root the file did not
    /// know) and writes the file.
    fn edit_entry(root: &Path, edit: impl FnOnce(&mut Value)) {
        let Some(path) = Self::file() else { return };
        let mut all = Self::read_all();
        let key = root.display().to_string();
        let mut entry = match all.remove(&key) {
            Some(Value::Object(m)) => Value::Object(m),
            _ => Layout::fresh().entry_json(None),
        };
        edit(&mut entry);
        all.insert(key, entry);
        Self::write_all(&path, all);
    }

    fn write_all(path: &Path, all: Map<String, Value>) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(&Value::Object(all)) {
            if let Err(e) = write_atomically(path, &(text + "\n")) {
                eprintln!("weep: cannot save {}: {e}", path.display());
            }
        }
    }

    /// M10: "Remove from Recents" on the startup page: the root's entry
    /// goes, and with it what the workspace was left with.
    pub fn forget(root: &Path) {
        let Some(path) = Self::file() else { return };
        let mut all = Self::read_all();
        if all.remove(&root.display().to_string()).is_some() {
            Self::write_all(&path, all);
        }
    }

    /// M10: `session.json` beside `layout.json`, the workspaces open when
    /// WEEP last quit (`restoreWorkspacesOnStartup` reopens them).
    fn session_file() -> Option<PathBuf> {
        weep_settings::weep_config_dir().map(|d| d.join("session.json"))
    }

    pub fn save_session(roots: &[PathBuf]) {
        let Some(path) = Self::session_file() else {
            return;
        };
        let mut all = Map::new();
        all.insert("workspaces".into(), session_json(roots));
        Self::write_all(&path, all);
    }

    /// The last session's workspaces still on disk, in the order they opened.
    pub fn session() -> Vec<PathBuf> {
        let text = Self::session_file().and_then(|p| std::fs::read_to_string(p).ok());
        session_from_json(text.as_deref())
            .into_iter()
            .filter(|p| p.is_dir())
            .collect()
    }

    /// Every workspace root the file knows, most recently opened first,
    /// those still on disk.
    pub fn recent_workspaces() -> Vec<PathBuf> {
        let all = Self::read_all();
        let mut roots: Vec<(u64, PathBuf)> = all
            .iter()
            .map(|(root, v)| {
                let opened = v.get("opened").and_then(Value::as_u64).unwrap_or(0);
                (opened, PathBuf::from(root))
            })
            .filter(|(_, p)| p.is_dir())
            .collect();
        roots.sort_by_key(|a| std::cmp::Reverse(a.0));
        roots.into_iter().map(|(_, p)| p).collect()
    }
}

fn workspace_name_of(entry: Option<&Value>) -> Option<String> {
    entry?
        .get("workspaceName")?
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workspace_name_is_read_only_when_given() {
        let entry = json!({"workspaceName": "  paper  "});
        assert_eq!(workspace_name_of(Some(&entry)).as_deref(), Some("paper"));
        assert_eq!(
            workspace_name_of(Some(&json!({"workspaceName": " "}))),
            None
        );
        assert_eq!(
            workspace_name_of(Some(&json!({"workspaceName": null}))),
            None
        );
        assert_eq!(workspace_name_of(Some(&json!({}))), None);
        assert_eq!(workspace_name_of(None), None);
    }

    #[test]
    fn a_session_round_trips_once_per_root() {
        let roots = vec![PathBuf::from("/w/a"), PathBuf::from("/w/b")];
        let text = json!({"workspaces": session_json(&roots)}).to_string();
        assert_eq!(session_from_json(Some(&text)), roots);
        let doubled = r#"{"workspaces": ["/w/a", 3, "/w/a", "/w/c"]}"#;
        assert_eq!(
            session_from_json(Some(doubled)),
            vec![PathBuf::from("/w/a"), PathBuf::from("/w/c")]
        );
        assert!(session_from_json(Some("not json")).is_empty());
        assert!(session_from_json(None).is_empty());
    }

    #[test]
    fn a_file_is_replaced_whole() {
        let dir = std::env::temp_dir().join(format!("weep-layout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.json");
        write_atomically(&path, "one\n").unwrap();
        write_atomically(&path, "two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two\n");
        // The temporary file was renamed, not left beside it.
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(names.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn saved() -> Vec<SavedBreakpoint> {
        vec![
            SavedBreakpoint {
                path: PathBuf::from("src").join("main.rs"),
                line: 0,
                enabled: true,
                condition: None,
                log_message: None,
                hit_condition: None,
            },
            SavedBreakpoint {
                path: PathBuf::from("Cargo.toml"),
                line: 41,
                enabled: false,
                condition: Some("i > 3".into()),
                log_message: Some("i = {i}".into()),
                hit_condition: Some("3".into()),
            },
        ]
    }

    #[test]
    fn breakpoints_round_trip() {
        let json = breakpoints_to_json(&saved());
        assert_eq!(json[0]["path"], "src/main.rs");
        assert_eq!(json[1]["logMessage"], "i = {i}");
        assert_eq!(json[1]["hitCondition"], "3");
        assert!(json[0].get("condition").is_none());
        assert!(json[0].get("hitCondition").is_none());
        let text = serde_json::to_string(&json).unwrap();
        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(breakpoints_from_json(Some(&back)), saved());
    }

    #[test]
    fn unreadable_breakpoints_are_skipped() {
        let json = json!([{"path": "a.rs"}, {"line": 2}, {"path": "b.rs", "line": 2}]);
        let back = breakpoints_from_json(Some(&json));
        assert_eq!(back.len(), 1);
        assert!(back[0].enabled);
        assert!(breakpoints_from_json(None).is_empty());
    }

    fn exceptions() -> Vec<ExceptionBreakpoint> {
        vec![
            ExceptionBreakpoint {
                filter: "rust_panic".into(),
                label: "Rust: on panic".into(),
                enabled: true,
            },
            ExceptionBreakpoint {
                filter: "cpp_throw".into(),
                label: "C++: on throw".into(),
                enabled: false,
            },
        ]
    }

    #[test]
    fn exception_breakpoints_round_trip() {
        let json = exceptions_to_json(&exceptions());
        assert_eq!(json[0]["filter"], "rust_panic");
        let text = serde_json::to_string(&json).unwrap();
        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(exceptions_from_json(Some(&back)), exceptions());
        // A row without a label shows its filter; one without a filter is skipped.
        let back = exceptions_from_json(Some(&json!([{"filter": "x"}, {"label": "y"}])));
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].label, "x");
        assert!(!back[0].enabled);
    }

    #[test]
    fn saving_the_layout_keeps_the_breakpoints() {
        let previous = json!({
            "left": {},
            "breakpoints": breakpoints_to_json(&saved()),
            "exceptionBreakpoints": exceptions_to_json(&exceptions()),
            "buildChoices": {"all": false, "enabled": ["serde"]},
            "notificationsMuted": true,
        });
        let entry = Layout::fresh().entry_json(Some(&previous));
        // M9: the build tool's choices are kept as they are.
        assert_eq!(entry.get("buildChoices"), previous.get("buildChoices"));
        // M10: so is the notifications' mute.
        assert_eq!(entry.get("notificationsMuted"), Some(&Value::Bool(true)));
        assert_eq!(breakpoints_from_json(entry.get("breakpoints")), saved());
        assert_eq!(
            exceptions_from_json(entry.get("exceptionBreakpoints")),
            exceptions()
        );
        assert!(Layout::fresh()
            .entry_json(None)
            .get("breakpoints")
            .is_none());
    }

    /// A split's zoom (`zoom.rs`) is kept only away from 100 %.
    #[test]
    fn the_editor_zoom_is_written_only_when_zoomed() {
        let entry = Layout::fresh().entry_json(None);
        assert!(entry.get("editorZoom").is_none());
        let zoomed = Layout {
            editor_zoom: 1.2,
            ..Layout::fresh()
        };
        assert_eq!(zoomed.entry_json(None)["editorZoom"], json!(1.2));
    }

    /// 2026-12-09: `cargoFeatures` became `buildChoices`; an entry an older
    /// WEEP wrote keeps its choices, read and carried under the new name.
    #[test]
    fn the_old_name_of_the_build_choices_still_loads() {
        let choices = json!({"all": false, "enabled": ["serde"]});
        let old = json!({"left": {}, "cargoFeatures": choices});
        assert_eq!(build_choices(&old), Some(choices.clone()));
        let entry = Layout::fresh().entry_json(Some(&old));
        assert_eq!(entry.get("buildChoices"), Some(&choices));
        assert!(entry.get("cargoFeatures").is_none());
        // Both: the new name's wins.
        let both = json!({"cargoFeatures": {"all": true}, "buildChoices": choices});
        assert_eq!(build_choices(&both), Some(choices));
        assert_eq!(build_choices(&json!({})), None);
    }
}
