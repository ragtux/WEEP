//! The settings in the app: the merged [`weep_settings::Settings`] as a global,
//! the [`Metrics`] and [`Theme`] globals derived from it, a once-a-second
//! poll of both files for live reload, and the `zoom-*` actions, which Fleet
//! persists as `zoomLevel` in the settings file. The [`Skin`] global follows
//! `weep.skin`, WEEP's own key.

use crate::skin::Skin;
use crate::theme::{Metrics, Theme, ThemeSource};
use gpui::{App, Global};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
pub use weep_settings::{in_project_scope, project_file};
use weep_settings::{Paths, ProjectSettings, Settings, Watcher, ZOOM_MAX, ZOOM_MIN, ZOOM_STEP};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Global,
    Project,
}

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
    projects: HashMap<PathBuf, OpenProject>,
    theme_name: String,
    /// The last save's error, until a save works: the same one is shown once.
    save_error: Option<String>,
}

impl Global for AppSettings {}

struct OpenProject {
    settings: ProjectSettings,
    windows: usize,
}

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

    fn reload_projects(&mut self) {
        for project in self.projects.values_mut() {
            project.settings.reload(&self.settings);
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
        projects: HashMap::new(),
        theme_name: String::new(),
        save_error: None,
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
    let app = cx.global_mut::<AppSettings>();
    if let Some(paths) = &app.paths {
        app.settings.reload(paths);
    }
    app.reload_projects();
    apply(cx);
}

/// Derives the globals from the current settings and redraws.
pub fn apply(cx: &mut App) {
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

/// Polls the global and open projects' settings files once a second.
pub fn watch(cx: &mut App) {
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(Duration::from_secs(1)).await;
        cx.update(|cx| {
            let app = cx.global_mut::<AppSettings>();
            if app.watcher.as_mut().is_some_and(Watcher::changed) {
                reload(cx);
                return;
            }
            let mut changed = false;
            for project in app.projects.values_mut() {
                changed |= project.settings.reload_if_changed(&app.settings);
            }
            if changed {
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

/// Writes the changed keys to WEEP's file. A failure (the file there cannot
/// be read, so it is not overwritten) leaves the change for this session and
/// is told on stderr, and in a window unless it is the one told last.
fn save(cx: &mut App) {
    let app = cx.global_mut::<AppSettings>();
    let Some(paths) = &app.paths else {
        app.reload_projects();
        return;
    };
    let result = app.settings.save(&paths.weep);
    if result.is_ok() {
        if let Some(watcher) = &mut app.watcher {
            watcher.settle();
        }
        app.settings.reload(paths);
    }
    app.reload_projects();
    report_save(result, cx);
}

fn report_save(result: anyhow::Result<()>, cx: &mut App) {
    let app = cx.global_mut::<AppSettings>();
    match result {
        Ok(()) => app.save_error = None,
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

pub fn register_project(root: &Path, cx: &mut App) {
    let app = cx.global_mut::<AppSettings>();
    let project = app
        .projects
        .entry(root.to_owned())
        .or_insert_with(|| OpenProject {
            settings: ProjectSettings::open(root, &app.settings),
            windows: 0,
        });
    project.windows += 1;
}

pub fn unregister_project(root: &Path, cx: &mut App) {
    let projects = &mut cx.global_mut::<AppSettings>().projects;
    if let Some(project) = projects.get_mut(root) {
        project.windows -= 1;
        if project.windows == 0 {
            projects.remove(root);
        }
    }
}

pub fn scoped<'a>(root: &Path, scope: Scope, cx: &'a App) -> &'a Settings {
    let app = cx.global::<AppSettings>();
    if scope == Scope::Project {
        if let Some(project) = app.projects.get(root) {
            return project.settings.settings();
        }
    }
    &app.settings
}

pub fn set_scoped(root: &Path, scope: Scope, key: &str, value: Value, cx: &mut App) {
    if scope == Scope::Global {
        set_value(key, value, cx);
        return;
    }
    let app = cx.global_mut::<AppSettings>();
    let result = match app.projects.get_mut(root) {
        Some(project) => project.settings.set(key, value, &app.settings),
        None => ProjectSettings::open(root, &app.settings).set(key, value, &app.settings),
    };
    report_save(result, cx);
    cx.refresh_windows();
}

/// The Settings tool wrote a value: into WEEP's file, then applied.
pub fn set_value(key: &str, value: serde_json::Value, cx: &mut App) {
    {
        let app = cx.global_mut::<AppSettings>();
        if key == "zoomLevel" {
            app.overrides.zoom = None;
        }
        if key == "theme" {
            app.overrides.theme = None;
        }
        if key == "weep.skin" {
            app.overrides.skin = None;
        }
        app.settings.set(key, value);
    }
    save(cx);
    apply(cx);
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
