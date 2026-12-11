//! The settings in the app: the merged [`weep_settings::Settings`] as a global,
//! the [`Metrics`] and [`Theme`] globals derived from it, a once-a-second
//! poll of both files for live reload, and the `zoom-*` actions, which Fleet
//! persists as `zoomLevel` in the settings file. The [`Skin`] global follows
//! `weep.skin`, WEEP's own key.

use crate::skin::Skin;
use crate::theme::{Metrics, Theme, ThemeSource};
use gpui::{App, Global};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use weep_settings::{Paths, Settings, Watcher, ZOOM_MAX, ZOOM_MIN, ZOOM_STEP};

/// What the command line fixed for this run, overriding the files.
#[derive(Clone, Debug, Default)]
pub struct Overrides {
    pub theme: Option<ThemeSource>,
    pub zoom: Option<f32>,
    pub skin: Option<Skin>,
}

pub struct AppSettings {
    pub settings: Settings,
    pub paths: Option<Paths>,
    pub overrides: Overrides,
    watcher: Option<Watcher>,
    theme_name: String,
    /// The last save's error, until a save works: the same one is shown once.
    save_error: Option<String>,
    /// M10: each open workspace's `.fleet/settings.json` over the user's
    /// settings (the Settings tool's workspace scope).
    workspaces: HashMap<PathBuf, WorkspaceLayer>,
}

/// A workspace's own keys and the settings they make with the user's.
pub struct WorkspaceLayer {
    pub keys: serde_json::Map<String, serde_json::Value>,
    stamp: Option<SystemTime>,
    pub effective: Settings,
}

impl WorkspaceLayer {
    fn read(root: &Path, user: &Settings) -> WorkspaceLayer {
        let keys = weep_settings::workspace::read(root).unwrap_or_else(|e| {
            eprintln!("weep: {e:#}; ignored");
            Default::default()
        });
        WorkspaceLayer {
            effective: user.with_workspace(&keys),
            stamp: weep_settings::workspace::stamp(root),
            keys,
        }
    }
}

impl Global for AppSettings {}

impl AppSettings {
    pub fn zoom(&self) -> f32 {
        self.overrides
            .zoom
            .unwrap_or_else(|| self.settings.zoom_level())
    }

    pub fn skin(&self) -> Skin {
        self.overrides
            .skin
            .unwrap_or_else(|| Skin::parse(self.settings.weep_skin()).unwrap_or_default())
    }

    fn theme_source(&self) -> ThemeSource {
        self.overrides
            .theme
            .clone()
            .unwrap_or_else(|| ThemeSource::parse(self.settings.theme()))
    }

    /// A key set from the Settings tool wins over its command-line override.
    fn drop_override(&mut self, key: &str) {
        match key {
            "zoomLevel" => self.overrides.zoom = None,
            "theme" => self.overrides.theme = None,
            "weep.skin" => self.overrides.skin = None,
            _ => {}
        }
    }
}

/// Loads the files, sets the `AppSettings`, `Metrics` and `Theme` globals.
pub fn init(overrides: Overrides, cx: &mut App) {
    let paths = Paths::for_machine();
    let settings = paths.as_ref().map(Settings::load).unwrap_or_default();
    let watcher = paths.clone().map(Watcher::new);
    let app = AppSettings {
        settings,
        paths,
        overrides,
        watcher,
        theme_name: String::new(),
        save_error: None,
        workspaces: HashMap::new(),
    };
    let theme = load_theme(&app.theme_source());
    let theme_name = app.theme_source_name();
    cx.set_global(Metrics::at(app.zoom()));
    cx.set_global(app.skin());
    cx.set_global(theme);
    let mut app = app;
    app.theme_name = theme_name;
    cx.set_global(app);
}

impl AppSettings {
    fn theme_source_name(&self) -> String {
        format!("{:?}", self.theme_source())
    }
}

fn load_theme(source: &ThemeSource) -> Theme {
    match Theme::load(source) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("weep: {e:#}; using the bundled dark theme");
            Theme::load(&ThemeSource::Bundled("dark".into())).expect("bundled dark theme")
        }
    }
}

/// Re-reads the files and applies what changed: the theme, the zoom, the
/// editor font. Every window is redrawn.
pub fn reload(cx: &mut App) {
    let paths = cx.global::<AppSettings>().paths.clone();
    if let Some(paths) = paths {
        cx.global_mut::<AppSettings>().settings.reload(&paths);
    }
    apply(cx);
}

/// Each workspace's settings again over the user's; `reread` reads the
/// workspace files that changed on disk too. True when a workspace file had.
fn relayer(app: &mut AppSettings, reread: bool) -> bool {
    let mut changed = false;
    let user = app.settings.clone();
    for (root, layer) in app.workspaces.iter_mut() {
        if reread && weep_settings::workspace::stamp(root) != layer.stamp {
            *layer = WorkspaceLayer::read(root, &user);
            changed = true;
        } else {
            layer.effective = user.with_workspace(&layer.keys);
        }
    }
    changed
}

/// M10: a workspace window opened on `root`: its `.fleet/settings.json` is
/// read, and followed while the app runs.
pub fn register_workspace(root: &Path, cx: &mut App) {
    let app = cx.global_mut::<AppSettings>();
    if !app.workspaces.contains_key(root) {
        let layer = WorkspaceLayer::read(root, &app.settings);
        app.workspaces.insert(root.to_path_buf(), layer);
    }
}

/// The settings that apply in the workspace on `root`: its own file's keys
/// over the user's (the user's alone for a workspace not registered).
pub fn for_root<'a>(cx: &'a App, root: &Path) -> &'a Settings {
    let app = cx.global::<AppSettings>();
    app.workspaces
        .get(root)
        .map(|l| &l.effective)
        .unwrap_or(&app.settings)
}

/// The settings for a file: those of the workspace that holds it (the
/// deepest root), else the user's.
pub fn for_path<'a>(cx: &'a App, path: &Path) -> &'a Settings {
    let app = cx.global::<AppSettings>();
    app.workspaces
        .iter()
        .filter(|(root, _)| path.starts_with(root))
        .max_by_key(|(root, _)| root.components().count())
        .map(|(_, l)| &l.effective)
        .unwrap_or(&app.settings)
}

/// The root of the workspace that holds `path` (the deepest), if any.
pub fn root_of(cx: &App, path: &Path) -> Option<PathBuf> {
    cx.global::<AppSettings>()
        .workspaces
        .keys()
        .filter(|root| path.starts_with(root))
        .max_by_key(|root| root.components().count())
        .cloned()
}

/// The workspace file's own value of `key`, if it sets one.
pub fn workspace_value<'a>(cx: &'a App, root: &Path, key: &str) -> Option<&'a serde_json::Value> {
    cx.global::<AppSettings>()
        .workspaces
        .get(root)
        .and_then(|l| l.keys.get(key))
}

/// The Settings tool's workspace scope wrote a value (`None` takes the key
/// out): into the workspace's `.fleet/settings.json`, then applied.
pub fn set_workspace_value(root: &Path, key: &str, value: Option<serde_json::Value>, cx: &mut App) {
    if let Err(e) = weep_settings::workspace::set_key(root, key, value) {
        let error = format!("{e:#}");
        eprintln!("weep: cannot save settings: {error}");
        crate::workspace::notify_settings_error(error, cx);
    }
    let app = cx.global_mut::<AppSettings>();
    let layer = WorkspaceLayer::read(root, &app.settings);
    app.workspaces.insert(root.to_path_buf(), layer);
    apply(cx);
}

/// Derives the globals from the current settings and redraws.
pub fn apply(cx: &mut App) {
    // M10: the workspaces' settings follow the user's.
    relayer(cx.global_mut::<AppSettings>(), false);
    let (source, name, zoom, font) = {
        let app = cx.global::<AppSettings>();
        (
            app.theme_source(),
            app.theme_source_name(),
            app.zoom(),
            app.settings.editor_font_family().map(str::to_string),
        )
    };
    if cx.global::<AppSettings>().theme_name != name {
        let theme = load_theme(&source);
        cx.set_global(theme);
        cx.global_mut::<AppSettings>().theme_name = name;
    }
    let mono: gpui::SharedString = font
        .map(Into::into)
        .unwrap_or_else(|| crate::assets::MONO_FONT.into());
    if cx.global::<Theme>().mono_font != mono {
        cx.global_mut::<Theme>().mono_font = mono;
    }
    let metrics = Metrics::at(zoom);
    if *cx.global::<Metrics>() != metrics {
        cx.set_global(metrics);
    }
    let skin = cx.global::<AppSettings>().skin();
    if Skin::current(cx) != skin {
        cx.set_global(skin);
    }
    cx.refresh_windows();
}

/// Polls both settings files once a second; a change reloads them. The
/// look itself only reads the global: taking it mutably tells every
/// observer of the settings, and some repaint, so an idle window drew a
/// frame a second.
pub fn watch(cx: &mut App) {
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(Duration::from_secs(1)).await;
        let changed = cx.update(|cx| {
            let app = cx.global::<AppSettings>();
            app.watcher.as_ref().is_some_and(Watcher::has_changed)
        }) && cx.update(|cx| {
            cx.global_mut::<AppSettings>()
                .watcher
                .as_mut()
                .is_some_and(Watcher::changed)
        });
        if changed {
            cx.update(reload);
        } else if cx.update(|cx| workspace_files_changed(cx.global::<AppSettings>()))
            && cx.update(|cx| relayer(cx.global_mut::<AppSettings>(), true))
        {
            // M10: a workspace's own file changed.
            cx.update(apply);
        }
    })
    .detach();
}

/// Whether a workspace's own settings file was written since it was read.
fn workspace_files_changed(app: &AppSettings) -> bool {
    app.workspaces
        .iter()
        .any(|(root, layer)| weep_settings::workspace::stamp(root) != layer.stamp)
}

/// Writes the changed keys to WEEP's file. A failure (the file there cannot
/// be read, so it is not overwritten) leaves the change for this session and
/// is told on stderr, and in a window unless it is the one told last.
fn save(cx: &mut App) {
    let app = cx.global_mut::<AppSettings>();
    let Some(paths) = app.paths.clone() else {
        return;
    };
    match app.settings.save(&paths.weep) {
        Ok(()) => {
            app.save_error = None;
            // What else the files hold now counts too, so settling the
            // watcher hides no change made outside. It settles first: one
            // made while the files are read is then still reported.
            if let Some(w) = app.watcher.as_mut() {
                w.settle();
            }
            app.settings.reload(&paths);
        }
        Err(e) => {
            let error = format!("{e:#}");
            eprintln!("weep: cannot save settings: {error}");
            if app.save_error.as_ref() != Some(&error) {
                app.save_error = Some(error.clone());
                crate::workspace::notify_settings_error(error, cx);
            }
        }
    }
}

/// The Settings tool wrote a value: into WEEP's file, then applied.
pub fn set_value(key: &str, value: serde_json::Value, cx: &mut App) {
    {
        let app = cx.global_mut::<AppSettings>();
        app.drop_override(key);
        app.settings.set(key, value);
    }
    save(cx);
    apply(cx);
}

/// The Settings tool's "Reset to default" in the global scope
/// (`weep_settings::reset::apply_global`): the default written into WEEP's
/// file, or the key taken out of it where WEEP has none to write.
pub fn reset_value(key: &str, default: &serde_json::Value, cx: &mut App) {
    {
        let app = cx.global_mut::<AppSettings>();
        app.drop_override(key);
        weep_settings::reset::apply_global(&mut app.settings, key, default);
    }
    save(cx);
    apply(cx);
}

/// The same in a workspace's scope (`weep_settings::reset::apply_workspace`).
pub fn reset_workspace_value(root: &Path, key: &str, default: &serde_json::Value, cx: &mut App) {
    if let Err(e) = weep_settings::reset::apply_workspace(root, key, default) {
        let error = format!("{e:#}");
        eprintln!("weep: cannot save settings: {error}");
        crate::workspace::notify_settings_error(error, cx);
    }
    let app = cx.global_mut::<AppSettings>();
    let layer = WorkspaceLayer::read(root, &app.settings);
    app.workspaces.insert(root.to_path_buf(), layer);
    apply(cx);
}

/// A workspace's own `.fleet/settings.json` keys, as last read.
pub fn workspace_keys<'a>(
    cx: &'a App,
    root: &Path,
) -> Option<&'a serde_json::Map<String, serde_json::Value>> {
    cx.global::<AppSettings>()
        .workspaces
        .get(root)
        .map(|l| &l.keys)
}

/// `zoom-in`, `zoom-out`, `reset-zoom`: one step of `zoomLevel`, written to
/// WEEP's settings file as Fleet writes it to its own.
pub fn set_zoom(zoom: f32, cx: &mut App) {
    let zoom = (zoom.clamp(ZOOM_MIN, ZOOM_MAX) * 100.).round() / 100.;
    {
        let app = cx.global_mut::<AppSettings>();
        app.overrides.zoom = None;
        app.settings.set("zoomLevel", serde_json::json!(zoom));
    }
    save(cx);
    apply(cx);
}

pub fn zoom_in(cx: &mut App) {
    let z = cx.global::<AppSettings>().zoom();
    set_zoom(z + ZOOM_STEP, cx);
}

pub fn zoom_out(cx: &mut App) {
    let z = cx.global::<AppSettings>().zoom();
    set_zoom(z - ZOOM_STEP, cx);
}

pub fn reset_zoom(cx: &mut App) {
    set_zoom(1.0, cx);
}

/// The path of WEEP's own settings file, for `edit-settings-file`.
pub fn settings_file(cx: &App) -> Option<std::path::PathBuf> {
    cx.global::<AppSettings>()
        .paths
        .as_ref()
        .map(|p| p.weep.clone())
}

/// The path of WEEP's own keymap file, for `edit-keymap-file`.
pub fn keymap_file() -> Option<std::path::PathBuf> {
    weep_settings::weep_config_dir().map(|d| d.join("keymap.json"))
}
