//! Settings in JetBrains Fleet's `settings.json` format: the same keys with the
//! same meaning, so a Fleet user's file carries over.
//!
//! WEEP reads its own file (`~/.config/weep/settings.json`, `%APPDATA%\weep` on
//! Windows) on top of Fleet's (`~/.config/JetBrains/Fleet/settings.json`,
//! `%APPDATA%\JetBrains\Fleet` on Windows): a key in WEEP's file wins, a key
//! only in Fleet's still applies, and a key in neither takes the default
//! Fleet's documentation or its Settings tool gives it. Fleet allows `//`
//! comments and trailing commas in the file, so the parser strips them.
//!
//! Every accessor below names the Fleet key it reads in its doc comment, and
//! `tools/fleet-probe/coverage.py` counts the quoted keys in this file.

use anyhow::{Context, Result};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

mod editorconfig;
mod git;
pub mod reset; // the Settings tool's "Reset to default"
mod snippets;
pub mod toolchains; // M10: Fleet's `toolchains` key
mod vim; // vim mode: Fleet's `vimEmulationEnabled` and WEEP's `weep.vim.*`
mod workbench;
pub mod workspace; // M10: the workspace scope, `.fleet/settings.json`
pub use editorconfig::{EditorConfig, EndOfLine};
pub use snippets::{
    language_id, parse_snippets, read_user_snippets, user_snippets_dir, SnippetDef,
};
pub use workbench::KeyboardNavigation;

/// Where the two files live on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub weep: PathBuf,
    pub fleet: PathBuf,
}

/// The per-user configuration root: `$XDG_CONFIG_HOME`, else `~/.config`
/// (`%APPDATA%` on Windows, which is also where Fleet keeps its own folder).
pub fn config_home() -> Option<PathBuf> {
    if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return Some(PathBuf::from(appdata));
        }
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".config")))
}

/// WEEP's own configuration folder (`settings.json`, `keymap.json`, `themes/`,
/// `layout.json`): `$WEEP_CONFIG_DIR` when set (the probes point it at a scratch
/// folder so a run starts from a fresh layout), else `weep` under the config home.
pub fn weep_config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("WEEP_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    Some(config_home()?.join("weep"))
}

/// Fleet's configuration folder on this machine.
pub fn fleet_config_dir() -> Option<PathBuf> {
    Some(config_home()?.join("JetBrains").join("Fleet"))
}

impl Paths {
    pub fn for_machine() -> Option<Paths> {
        Some(Paths {
            weep: weep_config_dir()?.join("settings.json"),
            fleet: fleet_config_dir()?.join("settings.json"),
        })
    }
}

/// How the Files tree opens a file or toggles a folder (`files.openFileMode`,
/// `files.toggleFolderMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickMode {
    Single,
    Double,
}

/// When an edited file is written by itself (`autoSave`): Fleet's General
/// page offers Off, On focus change and After delay and writes `"Off"`,
/// `"OnFocus"` and `"AfterDelay"` (ninth pass). Default `OnFocus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoSave {
    Off,
    OnFocus,
    AfterDelay,
}

/// Whether an indent is made of spaces or a tab (`editor.indentStyle`, and
/// EditorConfig's `indent_style`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndentStyle {
    Spaces,
    Tabs,
}

impl IndentStyle {
    /// Reads Fleet's spelling (`spaces`/`tabs`) or EditorConfig's (`space`/`tab`),
    /// in any case.
    pub fn parse(s: &str) -> Option<IndentStyle> {
        match s.trim().to_ascii_lowercase().as_str() {
            "space" | "spaces" => Some(IndentStyle::Spaces),
            "tab" | "tabs" => Some(IndentStyle::Tabs),
            _ => None,
        }
    }
}

/// How the gutter numbers lines (`editor.lineNumbers`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineNumbers {
    On,
    Off,
    Relative,
}

impl LineNumbers {
    pub fn parse(s: &str) -> Option<LineNumbers> {
        match s.trim().to_ascii_lowercase().as_str() {
            "on" => Some(LineNumbers::On),
            "off" => Some(LineNumbers::Off),
            "relative" => Some(LineNumbers::Relative),
            _ => None,
        }
    }
}

/// The caret's drawing (`editor.caretShape`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaretShape {
    Line,
    Block,
    Underline,
    /// `Outline`: a 1 px frame round the character cell (M10 pass, `caret-outline`).
    Outline,
    /// `VerticalThin`: the bar 1 px wide where `Vertical`'s is 2 (M10 pass, `caret-thin`).
    Thin,
}

impl CaretShape {
    /// Fleet's names, plus `bar` and `vertical` for the line caret.
    pub fn parse(s: &str) -> Option<CaretShape> {
        match s.trim().to_ascii_lowercase().as_str() {
            "line" | "bar" | "vertical" => Some(CaretShape::Line),
            "block" => Some(CaretShape::Block),
            "underline" | "underscore" => Some(CaretShape::Underline),
            "outline" => Some(CaretShape::Outline),
            "verticalthin" => Some(CaretShape::Thin),
            _ => None,
        }
    }

    /// The nearest of the three shapes every caret draws: the fields, the
    /// inline rename and the tui skin draw Outline as Block and Thin as Line.
    pub fn plain(self) -> CaretShape {
        match self {
            CaretShape::Outline => CaretShape::Block,
            CaretShape::Thin => CaretShape::Line,
            shape => shape,
        }
    }
}

/// What runs a test configuration for the Tests tool (`weep.tests.runner`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestRunner {
    /// `cargo test`.
    Cargo,
    /// `cargo nextest`.
    Nextest,
}

/// `rust-analyzer.cargo.features`: every feature, or the ones named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CargoFeatures {
    All,
    Listed(Vec<String>),
}

/// The merged settings: WEEP's values over Fleet's, as one JSON object.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    values: Map<String, Value>,
    /// The keys WEEP's own file set when it was last read or written.
    own: Map<String, Value>,
    /// The keys set since and not written yet (what `save` adds to the file).
    unsaved: Map<String, Value>,
    /// Fleet's own file's keys as last read: what a key taken out of
    /// WEEP's file falls back to (`unset`).
    fleet: Map<String, Value>,
    /// The keys taken out since and not written yet (what `save` removes
    /// from the file).
    removed: Vec<String>,
}

impl Settings {
    /// Parses one settings file's text.
    pub fn parse(text: &str) -> Result<Settings> {
        let values = parse_object(text)?;
        Ok(Settings {
            own: values.clone(),
            values,
            ..Settings::default()
        })
    }

    /// Reads WEEP's file over Fleet's; a missing file is simply empty, an
    /// unreadable one is reported and skipped so the app still starts.
    pub fn load(paths: &Paths) -> Settings {
        let read = |path: &Path| -> Map<String, Value> {
            match std::fs::read_to_string(path) {
                Ok(text) => match parse_object(&text) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("weep: {}: {e:#}; ignored", path.display());
                        Map::new()
                    }
                },
                Err(_) => Map::new(),
            }
        };
        let fleet = read(&paths.fleet);
        let mut values = fleet.clone();
        let own = read(&paths.weep);
        for (k, v) in &own {
            values.insert(k.clone(), v.clone());
        }
        Settings {
            values,
            own,
            fleet,
            ..Settings::default()
        }
    }

    /// Reads both files again (see [`Settings::load`]), keeping the keys set
    /// since and not written: those a failed save left for this session.
    pub fn reload(&mut self, paths: &Paths) {
        let unsaved = std::mem::take(&mut self.unsaved);
        let removed = std::mem::take(&mut self.removed);
        *self = Settings::load(paths);
        for key in &removed {
            self.take_out(key);
        }
        for (k, v) in &unsaved {
            self.values.insert(k.clone(), v.clone());
        }
        self.unsaved = unsaved;
        self.removed = removed;
    }

    /// The raw value of a key, if either file sets it.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    /// Every key with its merged value (a language server's `<name>.*`
    /// keys are handed to it as its configuration, M7).
    pub fn values(&self) -> &Map<String, Value> {
        &self.values
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(Value::as_bool)
    }

    /// A non-negative whole number (a JSON number or a numeric string).
    pub fn usize(&self, key: &str) -> Option<usize> {
        self.get(key).and_then(as_usize)
    }

    pub fn f64(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Value::as_f64)
    }

    /// Sets a key (in the merged view at once, in WEEP's own file with the
    /// next `save`).
    pub fn set(&mut self, key: &str, value: Value) {
        self.removed.retain(|k| k != key);
        self.values.insert(key.to_string(), value.clone());
        self.unsaved.insert(key.to_string(), value);
    }

    /// Takes a key out of WEEP's own file (with the next `save`): its
    /// value is Fleet's file's again, else none (the default). The
    /// Settings tool's reset of a key whose default WEEP cannot write
    /// (`reset::Reset::Remove`).
    pub fn unset(&mut self, key: &str) {
        self.unsaved.remove(key);
        if !self.removed.iter().any(|k| k == key) {
            self.removed.push(key.to_string());
        }
        self.take_out(key);
    }

    /// The merged view without WEEP's value of `key`.
    fn take_out(&mut self, key: &str) {
        match self.fleet.get(key) {
            Some(v) => self.values.insert(key.to_string(), v.clone()),
            None => self.values.remove(key),
        };
    }

    /// Writes the keys set since the last save into WEEP's file, over what
    /// it holds now; a missing one counts as empty and is created, with its
    /// folder. A file that is there but cannot be read as settings is left
    /// as it is: that is an error naming it and the reason, and the keys
    /// stay for the next save.
    pub fn save(&mut self, path: &Path) -> Result<()> {
        let mut own = match std::fs::read_to_string(path) {
            Ok(text) => parse_object(&text).with_context(|| path.display().to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Map::new(),
            Err(e) => return Err(e).with_context(|| path.display().to_string()),
        };
        for (k, v) in &self.unsaved {
            own.insert(k.clone(), v.clone());
        }
        for k in &self.removed {
            own.remove(k);
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
        }
        let text = serde_json::to_string_pretty(&Value::Object(own.clone()))?;
        std::fs::write(path, text + "\n").with_context(|| path.display().to_string())?;
        self.own = own;
        self.unsaved.clear();
        self.removed.clear();
        Ok(())
    }

    // ---- WEEP's own keys -------------------------------------------------------
    //
    // Fleet has no key for these, so they live under `weep.`, which no Fleet
    // key uses; Fleet never reads WEEP's file, so they cannot reach it.

    /// `weep.skin`: how WEEP draws itself, `fleet` (Fleet's look, the default)
    /// or `tui` (a terminal's look on a grid of character cells). An unknown
    /// value is `fleet`.
    pub fn weep_skin(&self) -> &str {
        match self.str("weep.skin") {
            Some(s @ ("fleet" | "tui")) => s,
            _ => "fleet",
        }
    }

    // M9, the Rust tools (`docs/weep-ids.md`): Fleet
    // has none of these surfaces, so their switches are WEEP's own too.

    /// `weep.cargo.registryLookups`: whether WEEP may ask crates.io for crate
    /// names and versions (`Cargo.toml` completion and version hints). Off
    /// by default: WEEP sends nothing by itself.
    pub fn weep_cargo_registry_lookups(&self) -> bool {
        self.bool("weep.cargo.registryLookups").unwrap_or(false)
    }

    /// `weep.npm.registryLookups` (the web pack): whether WEEP may ask the
    /// npm registry for package names and versions (`package.json`
    /// completion and version hints). Off by default: WEEP sends nothing
    /// by itself.
    pub fn weep_npm_registry_lookups(&self) -> bool {
        self.bool("weep.npm.registryLookups").unwrap_or(false)
    }

    /// `nodejs.interpreters` (Fleet's key, "Node.js interpreters"): the
    /// list as it is written; what an entry is, is the Node.js toolchain
    /// kind's to read.
    pub fn nodejs_interpreters(&self) -> Option<&Value> {
        self.get("nodejs.interpreters")
    }

    /// `weep.editor.showInlineProblems`: a problem's message after the end
    /// of its line, and the labels on its related spans. On by default.
    pub fn weep_editor_show_inline_problems(&self) -> bool {
        self.bool("weep.editor.showInlineProblems").unwrap_or(true)
    }

    /// `weep.mouseWheelZoom`: Ctrl with the wheel (Cmd on macOS) zooms the
    /// text under the pointer, with Alt too the window. On by default.
    pub fn weep_mouse_wheel_zoom(&self) -> bool {
        self.bool("weep.mouseWheelZoom").unwrap_or(true)
    }

    /// `weep.editor.showGutterMarks`: the gutter's marks on implemented,
    /// implementing and recursive items. On by default.
    pub fn weep_editor_show_gutter_marks(&self) -> bool {
        self.bool("weep.editor.showGutterMarks").unwrap_or(true)
    }

    /// `weep.editor.showCodeAuthor` (M12): the author from git's blame as a
    /// code vision entry over each declaration. Off by default: Fleet shows
    /// no author in its code vision rows.
    pub fn weep_editor_show_code_author(&self) -> bool {
        self.bool("weep.editor.showCodeAuthor").unwrap_or(false)
    }

    /// `animationEnabled` (Fleet's "Enable UI animations", on by default):
    /// a panel opened or closed slides to its size like a drawer.
    pub fn animation_enabled(&self) -> bool {
        self.bool("animationEnabled").unwrap_or(true)
    }

    /// `smoothScrolling` (Fleet's "Enables animated transition of scroll on
    /// mouse wheel events"): a wheel's notch glides to its place. Off by
    /// default: Fleet 1.48 with its defaults lands a notch in one frame
    /// (`docs/fleet-probe.md`, "Smooth scrolling").
    pub fn smooth_scrolling(&self) -> bool {
        self.bool("smoothScrolling").unwrap_or(false)
    }

    /// `scrollSensitivity` (Fleet's "multiplier to be used on the deltaX and
    /// deltaY of mouse wheel scroll events"), 1 by default; anything not a
    /// positive number is 1, and it is kept within 0.05 to 20.
    pub fn scroll_sensitivity(&self) -> f32 {
        match self.f64("scrollSensitivity") {
            Some(v) if v.is_finite() && v > 0. => v.clamp(0.05, 20.) as f32,
            _ => 1.,
        }
    }

    /// `weep.smoothScrolling.duration`: the milliseconds a notch's glide
    /// takes under `smoothScrolling` (150 by default, kept within 20 to
    /// 1000; Fleet has no key for it).
    pub fn weep_smooth_scrolling_duration(&self) -> f32 {
        match self.f64("weep.smoothScrolling.duration") {
            Some(v) if v.is_finite() => v.clamp(20., 1000.) as f32,
            _ => 150.,
        }
    }

    /// `weep.window.customTitleBar`: on Linux, WEEP decorates its windows
    /// itself where the compositor lets it (the toolbar as the caption, as
    /// Fleet draws its own); off, the system's title bar. WEEP's own key.
    pub fn weep_custom_title_bar(&self) -> bool {
        self.bool("weep.window.customTitleBar").unwrap_or(true)
    }

    /// `weep.showFrameRate`: the frame rate counter over the window's corner
    /// (frames painted in the last second, the last frame's time and the
    /// longest of that second, a graph of the rate). On by default while
    /// WEEP is in alpha (the owner, 2026-12-08); Fleet has no such overlay.
    pub fn weep_show_frame_rate(&self) -> bool {
        self.bool("weep.showFrameRate").unwrap_or(true)
    }

    /// `weep.coverage.showInGutter`: the last coverage run's stripes in the
    /// gutter. On by default (there are none until a run is asked for).
    pub fn weep_coverage_show_in_gutter(&self) -> bool {
        self.bool("weep.coverage.showInGutter").unwrap_or(true)
    }

    /// `weep.tests.runner`: what runs a test configuration for the Tests
    /// tool, `cargo` (`cargo test`, the default) or `nextest`
    /// (`cargo nextest`). An unknown value is `cargo`.
    pub fn weep_tests_runner(&self) -> TestRunner {
        match self.str("weep.tests.runner") {
            Some("nextest") => TestRunner::Nextest,
            _ => TestRunner::Cargo,
        }
    }

    /// `weep.todo.patterns` (M12): the TODO tool's patterns, regexes matched
    /// without regard to case. `None` without the key (or with a value that
    /// is not a list), for the tool's default (`\btodo\b.*`, `\bfixme\b.*`);
    /// items that are not strings are left out.
    pub fn weep_todo_patterns(&self) -> Option<Vec<String>> {
        match self.get("weep.todo.patterns") {
            Some(Value::Array(items)) => Some(
                items
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect(),
            ),
            _ => None,
        }
    }

    /// `weep.debugger.skipStdlibInStepping`: a step into std, core or alloc
    /// carries on out of them. Off by default.
    pub fn weep_debugger_skip_stdlib_in_stepping(&self) -> bool {
        self.bool("weep.debugger.skipStdlibInStepping")
            .unwrap_or(false)
    }

    /// `weep.debugger.skipDependenciesInStepping`: the same for the crates
    /// the workspace takes from a registry or git. Off by default.
    pub fn weep_debugger_skip_dependencies_in_stepping(&self) -> bool {
        self.bool("weep.debugger.skipDependenciesInStepping")
            .unwrap_or(false)
    }

    // ---- rust-analyzer's keys M9 reads and writes (Fleet's own) ----------------

    /// `rust-analyzer.check.command`: the cargo command the server checks
    /// with on save, `check` unless set (`clippy` is the other the linter
    /// control offers).
    pub fn rust_analyzer_check_command(&self) -> &str {
        match self.str("rust-analyzer.check.command") {
            Some(s) if !s.trim().is_empty() => s,
            _ => "check",
        }
    }

    /// `rust-analyzer.cargo.features`: the features the server (and the
    /// Cargo tool's check boxes) turn on, a list of names or `"all"`.
    /// None unless set.
    pub fn rust_analyzer_cargo_features(&self) -> CargoFeatures {
        match self.get("rust-analyzer.cargo.features") {
            Some(Value::String(s)) if s == "all" => CargoFeatures::All,
            Some(Value::Array(list)) => CargoFeatures::Listed(
                list.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect(),
            ),
            _ => CargoFeatures::Listed(Vec::new()),
        }
    }

    // ---- the keys M7 reads (Smart Mode) ----------------------------------------

    /// `completion.autoPopupDelay`: "the delay after which the completion
    /// popup appears if not invoked explicitly", in ms. The default is not
    /// in the documentation (estimate: 100).
    pub fn completion_auto_popup_delay_ms(&self) -> u64 {
        self.usize("completion.autoPopupDelay")
            .map(|n| n as u64)
            .unwrap_or(100)
    }

    /// `editor.semanticHighlighting`: "Highlight code based on its semantics".
    pub fn editor_semantic_highlighting(&self) -> bool {
        self.bool("editor.semanticHighlighting").unwrap_or(true)
    }

    /// `editor.formatOnSave` ("Reformat code on save", off by default).
    pub fn editor_format_on_save(&self) -> bool {
        self.bool("editor.formatOnSave").unwrap_or(false)
    }

    /// `rename.selectOnRename`: "whether an entire symbol should be selected
    /// when you invoke the Rename refactoring".
    pub fn rename_select_on_rename(&self) -> bool {
        self.bool("rename.selectOnRename").unwrap_or(true)
    }

    /// `editor.showNavBar`: "Show the navigation bar in the bottom part of
    /// the editor": the symbols around the caret after the path in the
    /// status bar, on by default (thirteenth pass).
    pub fn editor_show_nav_bar(&self) -> bool {
        self.bool("editor.showNavBar").unwrap_or(true)
    }

    /// `editor.showCodeVision` ("Show code interlines", on by default).
    pub fn editor_show_code_vision(&self) -> bool {
        self.bool("editor.showCodeVision").unwrap_or(true)
    }

    /// `editor.showInlayHints`: the documentation names the key alone. On
    /// by default (an estimate: Fleet showed hints in the thirteenth pass
    /// without the key set).
    pub fn editor_show_inlay_hints(&self) -> bool {
        self.bool("editor.showInlayHints").unwrap_or(true)
    }

    // M8: the floating debug panel.
    /// `editor.showFloatingDebugPanel`: the Settings page's "Show floating
    /// debug toolbar" (Run and Debug), off by default.
    pub fn editor_show_floating_debug_panel(&self) -> bool {
        self.bool("editor.showFloatingDebugPanel").unwrap_or(false)
    }

    // ---- the keys M1 reads ---------------------------------------------------

    /// `theme`: "Color theme to use for the whole Fleet application", by name.
    /// Fleet's default is `dark`.
    pub fn theme(&self) -> &str {
        self.str("theme").unwrap_or("dark")
    }

    /// `zoomLevel`: "Apply zoom to all Fleet panels. The value is a number
    /// between 0.7 and 2.0." Default 1.0; out-of-range values are clamped,
    /// to WEEP's wider range (`ZOOM_MAX`).
    pub fn zoom_level(&self) -> f32 {
        self.f64("zoomLevel")
            .map(|z| z as f32)
            .unwrap_or(1.0)
            .clamp(ZOOM_MIN, ZOOM_MAX)
    }

    /// `editor.fontSize`: "Editor font size in pixels". Fleet's default is 13
    /// (measured: JetBrains Mono at 13 px, `docs/fleet-probe.md`).
    pub fn editor_font_size(&self) -> f32 {
        self.f64("editor.fontSize")
            .map(|v| v as f32)
            .unwrap_or(13.0)
    }

    /// `editor.fontFamily`: "Editor font family". None means the bundled JetBrains Mono.
    pub fn editor_font_family(&self) -> Option<&str> {
        self.str("editor.fontFamily").filter(|s| !s.is_empty())
    }

    /// `editor.lineSpacing`: "the distance between the baselines is calculated
    /// as font size multiplied by the given number". None means Fleet's
    /// default, which the probe measured as 22 px at 13 px.
    pub fn editor_line_spacing(&self) -> Option<f32> {
        self.f64("editor.lineSpacing").map(|v| v as f32)
    }

    /// `editor.previewTab`: "Open a separate preview tab when selecting a file
    /// in the Files view". A fresh Fleet opened a preview tab, so the default is true.
    pub fn editor_preview_tab(&self) -> bool {
        self.bool("editor.previewTab").unwrap_or(true)
    }

    /// `markdown.preview.scroll.on.editor.selection`: "Adjusts Markdown
    /// document preview scroll position based on the current editor caret".
    /// Default true (estimate: Fleet's default is unread).
    pub fn markdown_preview_scroll_on_editor_selection(&self) -> bool {
        self.bool("markdown.preview.scroll.on.editor.selection")
            .unwrap_or(true)
    }

    /// `ff.tabCloseButtonOnTheLeft`: "Show tab close button on the left on hover
    /// in place of the tab icon". A fresh Fleet shows it on the right: default false.
    pub fn tab_close_button_on_the_left(&self) -> bool {
        self.bool("ff.tabCloseButtonOnTheLeft").unwrap_or(false)
    }

    /// `files.compactDirectories`: "single child folders will be combined into a
    /// single item". A fresh Fleet shows `outer / middle / inner`: default true.
    pub fn files_compact_directories(&self) -> bool {
        self.bool("files.compactDirectories").unwrap_or(true)
    }

    /// `files.selectOpenedFile`: "Select and scroll to the file in the Files
    /// tree that is opened in the editor". A fresh Fleet does: default true.
    pub fn files_select_opened_file(&self) -> bool {
        self.bool("files.selectOpenedFile").unwrap_or(true)
    }

    /// `files.openFileMode`: "open files in the Files tree with a single- or
    /// double-click". A single click opened a file in a fresh Fleet: default single.
    pub fn files_open_file_mode(&self) -> ClickMode {
        click_mode(self.str("files.openFileMode"), ClickMode::Single)
    }

    /// `files.toggleFolderMode`: "expand folders in the Files tree with a
    /// single- or double-click". Default double (a fresh Fleet's Settings
    /// page reads "Double click", docs/fleet-probe.md).
    pub fn files_toggle_folder_mode(&self) -> ClickMode {
        click_mode(self.str("files.toggleFolderMode"), ClickMode::Double)
    }

    /// `files.exclude`: "Listed files will be hidden from the Files tree", as
    /// glob-like names. A fresh Fleet hides `.git` and nothing else that the
    /// fixture showed, so that is the default.
    pub fn files_exclude(&self) -> Vec<String> {
        match self.get("files.exclude") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
            _ => vec![".git".to_string()],
        }
    }

    /// `editor.showStatusBar`: default true.
    pub fn editor_show_status_bar(&self) -> bool {
        self.bool("editor.showStatusBar").unwrap_or(true)
    }

    /// `editor.showTabs`: default true.
    pub fn editor_show_tabs(&self) -> bool {
        self.bool("editor.showTabs").unwrap_or(true)
    }

    /// `closeEmptySplit`: "Close empty split after closing the last remaining
    /// tab". Default true (estimate).
    pub fn close_empty_split(&self) -> bool {
        self.bool("closeEmptySplit").unwrap_or(true)
    }

    // ---- the keys M2 reads ---------------------------------------------------

    /// `editor.tabSize`: "The number of spaces corresponding to a tab". Fleet's
    /// default is 4; zero is not a tab size and falls back to it.
    pub fn editor_tab_size(&self) -> usize {
        self.usize("editor.tabSize").filter(|n| *n > 0).unwrap_or(4)
    }

    /// `editor.indentStyle`: "Indent using spaces or tabs. EditorConfig may
    /// override this option." Fleet's default is spaces.
    pub fn editor_indent_style(&self) -> IndentStyle {
        self.str("editor.indentStyle")
            .and_then(IndentStyle::parse)
            .unwrap_or(IndentStyle::Spaces)
    }

    /// `editor.autoDetectIndentation`: "Indent type and size is detected by the
    /// file content. Overrides tab size and indentation style settings.
    /// EditorConfig may override the detected settings." Default true (estimate).
    pub fn editor_auto_detect_indentation(&self) -> bool {
        self.bool("editor.autoDetectIndentation").unwrap_or(true)
    }

    /// `enableIndenter`: "Automatically indent code fragments on editing, for
    /// example, after using a line break, closing a brace, inserting a snippet,
    /// and so on". Fleet's default is true.
    pub fn enable_indenter(&self) -> bool {
        self.bool("enableIndenter").unwrap_or(true)
    }

    /// `trimTrailingSpacesOnSave`: "Remove whitespace at the end of the lines
    /// when the file is saved. The lines that currently have carets on them are
    /// not trimmed." Default false (estimate).
    pub fn trim_trailing_spaces_on_save(&self) -> bool {
        self.bool("trimTrailingSpacesOnSave").unwrap_or(true)
    }

    /// `autoSave`: "Automatically save the edited file": `Off`, `OnFocus` or
    /// `AfterDelay` (Fleet's spellings; a bool from an older WEEP file still
    /// reads as on or off). Default `OnFocus`.
    pub fn auto_save(&self) -> AutoSave {
        match self.get("autoSave") {
            Some(Value::Bool(false)) => AutoSave::Off,
            Some(Value::Bool(true)) => AutoSave::OnFocus,
            Some(Value::String(s)) => match s.to_ascii_lowercase().as_str() {
                "off" | "false" => AutoSave::Off,
                "afterdelay" | "after_delay" | "delay" => AutoSave::AfterDelay,
                _ => AutoSave::OnFocus,
            },
            _ => AutoSave::OnFocus,
        }
    }

    /// Whether WEEP's own file sets the key. Set and not written yet
    /// counts too; taken out and not written yet does not.
    pub fn is_own(&self, key: &str) -> bool {
        self.own_value(key).is_some()
    }

    /// The value WEEP's own file gives the key (set and not written yet
    /// included, taken out and not written yet excluded); `None` where only
    /// Fleet's file, or neither, sets it. The Settings tool's mark of a key
    /// WEEP has no default to write for (`reset::marked_value`).
    pub fn own_value(&self, key: &str) -> Option<&Value> {
        if let Some(v) = self.unsaved.get(key) {
            return Some(v);
        }
        if self.removed.iter().any(|k| k == key) {
            return None;
        }
        self.own.get(key)
    }

    /// Whether Fleet's own file, as last read, sets the key.
    pub fn in_fleets_file(&self, key: &str) -> bool {
        self.fleet.contains_key(key)
    }

    /// `autoSave.delay`: "Automatically save the edited file after a specified
    /// number of milliseconds since the last modification". Default 1000 (estimate).
    pub fn auto_save_delay_ms(&self) -> u64 {
        self.f64("autoSave.delay")
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v as u64)
            .unwrap_or(1000)
    }

    /// `createScratchOnNewFile`: "Always create a temporary file on invoking
    /// the New File action". Fleet's default is false.
    pub fn create_scratch_on_new_file(&self) -> bool {
        self.bool("createScratchOnNewFile").unwrap_or(true)
    }

    /// `localBigFileMinimumThreshold`: "Open local files of this size (in MB)
    /// and larger only after an additional confirmation". Default 20 MB (estimate).
    pub fn local_big_file_minimum_threshold_mb(&self) -> f64 {
        self.f64("localBigFileMinimumThreshold")
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(20.0)
    }

    /// `editor.softWrapEnabled`: "Enable soft wraps in the editor. When soft
    /// wraps are on, the content of the lines that exceed the editor width will
    /// be wrapped onto the next line without actually inserting line breaks in
    /// the file." Fleet's default is false.
    pub fn editor_soft_wrap_enabled(&self) -> bool {
        self.bool("editor.softWrapEnabled").unwrap_or(false)
    }

    /// `editor.guideToSoftWrapBy`: "Soft-wrap text based on the guides
    /// specified in the editor.guides setting". Fleet's default is false.
    pub fn editor_guide_to_soft_wrap_by(&self) -> bool {
        self.bool("editor.guideToSoftWrapBy").unwrap_or(false)
    }

    /// `editor.guides`: "Visual guides (rulers) in the editor. For example,
    /// `[80, 100]` will add two guides at characters 80 and 100 relative to the
    /// beginning of the line." A single integer is accepted too. Fleet's
    /// default is no guides.
    pub fn editor_guides(&self) -> Vec<usize> {
        match self.get("editor.guides") {
            Some(Value::Array(items)) => items.iter().filter_map(as_usize).collect(),
            Some(v) => as_usize(v).into_iter().collect(),
            None => Vec::new(),
        }
    }

    /// `editor.showVisualGuides`: "Show visual guides in the editor". Fleet's
    /// default is true.
    pub fn editor_show_visual_guides(&self) -> bool {
        self.bool("editor.showVisualGuides").unwrap_or(true)
    }

    /// `editor.showIndentGuides`: "Show indent guides in the editor". A fresh
    /// Fleet draws them (`docs/fleet-probe.md`): default true.
    pub fn editor_show_indent_guides(&self) -> bool {
        self.bool("editor.showIndentGuides").unwrap_or(true)
    }

    /// `editor.showFoldings`: "Show folding areas on the gutter". Fleet's
    /// default is true.
    pub fn editor_show_foldings(&self) -> bool {
        self.bool("editor.showFoldings").unwrap_or(true)
    }

    /// `editor.showScrollbarMarks`: "Show colored stripes on the vertical
    /// scrollbar that indicate warnings, errors, TODOs, and so on". Fleet's
    /// default is true.
    pub fn editor_show_scrollbar_marks(&self) -> bool {
        self.bool("editor.showScrollbarMarks").unwrap_or(true)
    }

    /// `editor.showStickyLines`: "Show current scope on the top of the editor".
    /// A fresh Fleet showed sticky lines (`docs/fleet-probe.md`, batch 5):
    /// default true.
    pub fn editor_show_sticky_lines(&self) -> bool {
        self.bool("editor.showStickyLines").unwrap_or(true)
    }

    /// `editor.stickyLinesMaxCount`: "Maximum number of sticky lines to show."
    /// Default 5 (estimate).
    pub fn editor_sticky_lines_max_count(&self) -> usize {
        self.usize("editor.stickyLinesMaxCount").unwrap_or(5)
    }

    /// `editor.renderWhitespace`: "Show spaces and tabs in the editor". A
    /// boolean, or a string: `none`/`off` (or empty) means off, any other
    /// value on. Fleet's default is false.
    pub fn editor_render_whitespace(&self) -> bool {
        match self.get("editor.renderWhitespace") {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => {
                let s = s.trim();
                !(s.is_empty()
                    || s.eq_ignore_ascii_case("none")
                    || s.eq_ignore_ascii_case("off")
                    || s.eq_ignore_ascii_case("false"))
            }
            _ => false,
        }
    }

    /// `editor.lineNumbers`: "Show line numbers in the gutter. Use "On" to
    /// render line numbers as an absolute value. Use "Off" to not show any line
    /// numbers. Use "Relative" to render line numbers as a distance in lines to
    /// caret position". Fleet's default is On.
    pub fn editor_line_numbers(&self) -> LineNumbers {
        self.str("editor.lineNumbers")
            .and_then(LineNumbers::parse)
            .unwrap_or(LineNumbers::On)
    }

    /// `editor.caretShape`: "Caret shape". Fleet writes `Vertical` (its
    /// default), `VerticalThin`, `Block`, `Outline` or `Underline`; WEEP draws
    /// each (`Vertical` also as `line` or `bar`).
    pub fn editor_caret_shape(&self) -> CaretShape {
        self.str("editor.caretShape")
            .and_then(CaretShape::parse)
            .unwrap_or(CaretShape::Line)
    }

    /// `editor.caretBlinkingEnabled`: "Enable caret blinking in the editor".
    /// Fleet's default is true.
    pub fn editor_caret_blinking_enabled(&self) -> bool {
        self.bool("editor.caretBlinkingEnabled").unwrap_or(true)
    }

    /// `editor.caretSmoothAnimation`: "Enable cursor smooth caret animation".
    /// Default false (estimate).
    pub fn editor_caret_smooth_animation(&self) -> bool {
        self.bool("editor.caretSmoothAnimation").unwrap_or(true)
    }

    /// `editor.activeLineHighlightEnabled`: "Highlight active line". Fleet's
    /// default is true.
    pub fn editor_active_line_highlight_enabled(&self) -> bool {
        self.bool("editor.activeLineHighlightEnabled")
            .unwrap_or(true)
    }

    /// `editor.distractionFreeMode`: "Hide editor tabs and move the code closer
    /// to the editor center". Fleet's default is false.
    pub fn editor_distraction_free_mode(&self) -> bool {
        self.bool("editor.distractionFreeMode").unwrap_or(false)
    }

    /// `editor.centerEditorHorizontally`: "Center editor area horizontally if
    /// viewport is wider than editor area". Fleet's default is false.
    pub fn editor_center_editor_horizontally(&self) -> bool {
        self.bool("editor.centerEditorHorizontally")
            .unwrap_or(false)
    }

    /// `editor.fontWeight`: "Editor text weight which will be used if no other
    /// weight is given by highlighting. For example, a value of 500 will raise
    /// the default font weight to medium, which is slightly heavier than normal
    /// (regular)." Default 400, regular.
    pub fn editor_font_weight(&self) -> f32 {
        self.f64("editor.fontWeight")
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v as f32)
            .unwrap_or(400.0)
    }

    /// `editor.fontFeatures`: "OpenType features that should be activated in
    /// the editor text. Use this to enable stylistic sets (ss01-ss20),
    /// character variants (cv01-cv99), slashed zero (zero), fractions (frac),
    /// and more." An array of feature tags, one tag (or several separated by
    /// commas or spaces), or an object `{ "ss01": true }` whose true keys are
    /// the features. Default none.
    pub fn editor_font_features(&self) -> Vec<String> {
        self.font_features_of("editor.fontFeatures")
    }

    /// A `*.fontFeatures` value as feature tags.
    fn font_features_of(&self, key: &str) -> Vec<String> {
        let tags = |s: &str| -> Vec<String> {
            s.split(|c: char| c == ',' || c.is_whitespace())
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .collect()
        };
        match self.get(key) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .flat_map(tags)
                .collect(),
            Some(Value::String(s)) => tags(s),
            Some(Value::Object(map)) => map
                .iter()
                .filter(|(_, v)| v.as_bool() == Some(true))
                .map(|(k, _)| k.clone())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// `editor.ligatures`: "Enable font ligatures". Default true (estimate).
    pub fn editor_ligatures(&self) -> bool {
        self.bool("editor.ligatures").unwrap_or(true)
    }

    /// `editor.honorCamelHumps`: "Expand/shrink selection in identifiers and
    /// literals respecting words written in camel or snake case". Default true
    /// (estimate).
    pub fn editor_honor_camel_humps(&self) -> bool {
        self.bool("editor.honorCamelHumps").unwrap_or(false)
    }

    /// `editor.useSelectionForSearch`: "Use selected text as initial query for
    /// Goto dialogs and editor search". Default true (estimate).
    pub fn editor_use_selection_for_search(&self) -> bool {
        self.bool("editor.useSelectionForSearch").unwrap_or(true)
    }

    /// `editor.showFileDetails`: "Show file details in the bottom part of the
    /// editor". Default true (estimate).
    pub fn editor_show_file_details(&self) -> bool {
        self.bool("editor.showFileDetails").unwrap_or(true)
    }

    // ---- M5: the terminal (`terminal.*`). The defaults were read off the
    // Settings tool's Terminal page (seventh pass); the keys the page does
    // not show are estimates and say so.

    /// `terminal.fontFamily`: "Font family". None means the editor's font
    /// (the page shows JetBrains Mono).
    pub fn terminal_font_family(&self) -> Option<&str> {
        self.str("terminal.fontFamily").filter(|s| !s.is_empty())
    }

    /// `terminal.fontSize`: "Font size in pixels". 13.
    pub fn terminal_font_size(&self) -> f32 {
        self.f64("terminal.fontSize")
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v as f32)
            .unwrap_or(13.0)
    }

    /// `terminal.lineSpacing`: "The distance between the baselines is
    /// calculated as font size multiplied by the given number." 1.7.
    pub fn terminal_line_spacing(&self) -> f32 {
        self.f64("terminal.lineSpacing")
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v as f32)
            .unwrap_or(1.7)
    }

    /// `terminal.fontWeight`: as `editor.fontWeight`, 400 (estimate).
    pub fn terminal_font_weight(&self) -> f32 {
        self.f64("terminal.fontWeight")
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v as f32)
            .unwrap_or(400.0)
    }

    /// `terminal.fontFeatures`: OpenType features, as `editor.fontFeatures`.
    pub fn terminal_font_features(&self) -> Vec<String> {
        self.font_features_of("terminal.fontFeatures")
    }

    /// `terminal.caretShape`: "Caret shape"; null is "Same as in the editor".
    pub fn terminal_caret_shape(&self) -> Option<CaretShape> {
        self.str("terminal.caretShape").and_then(CaretShape::parse)
    }

    /// `terminal.bell`: "Enable terminal bell". True.
    pub fn terminal_bell(&self) -> bool {
        self.bool("terminal.bell").unwrap_or(true)
    }

    /// `terminal.clearTerminalOnCmdK`: "Clear terminal on Cmd+K". False.
    pub fn terminal_clear_on_cmd_k(&self) -> bool {
        self.bool("terminal.clearTerminalOnCmdK").unwrap_or(false)
    }

    /// `terminal.copyOnSelection`: "Copy text from terminal on selection". False.
    pub fn terminal_copy_on_selection(&self) -> bool {
        self.bool("terminal.copyOnSelection").unwrap_or(false)
    }

    /// `terminal.enableFocusEditorOnEsc`: "Focus main panel on Esc". False.
    pub fn terminal_focus_editor_on_esc(&self) -> bool {
        self.bool("terminal.enableFocusEditorOnEsc")
            .unwrap_or(false)
    }

    /// `terminal.enableFocusPanelsInApps`: "Focus main panel on Esc in
    /// interactive programs like vim". False (estimate: not on the page).
    pub fn terminal_focus_panels_in_apps(&self) -> bool {
        self.bool("terminal.enableFocusPanelsInApps")
            .unwrap_or(false)
    }

    /// `terminal.useMacOptionAsMeta`: "Use Option as Meta key on macOS".
    /// False (estimate: not on the page).
    pub fn terminal_use_mac_option_as_meta(&self) -> bool {
        self.bool("terminal.useMacOptionAsMeta").unwrap_or(false)
    }

    /// `terminal.lineCapacity`: "Maximum number of lines in terminals before
    /// oldest lines are deleted". 10000 (estimate: not on the page).
    pub fn terminal_line_capacity(&self) -> usize {
        self.usize("terminal.lineCapacity")
            .filter(|v| *v > 0)
            .unwrap_or(10_000)
            .min(1_000_000)
    }

    /// `terminal.profiles`: "List of available shell profiles", rows of
    /// `{name, program, args}` (Fleet's `Profile`); the terminal crate parses them.
    pub fn terminal_profiles(&self) -> Option<&Value> {
        self.get("terminal.profiles")
    }

    /// `terminal.profile.default`: "Select default profile used in Terminal
    /// tool", a profile's name (the page shows `pwsh` on Windows). None means
    /// the first shell the machine has.
    pub fn terminal_profile_default(&self) -> Option<&str> {
        self.str("terminal.profile.default")
            .filter(|s| !s.is_empty())
    }

    /// `launchTerminalOnOpen`: "Start a terminal session when opening a
    /// workspace". False.
    pub fn launch_terminal_on_open(&self) -> bool {
        self.bool("launchTerminalOnOpen").unwrap_or(false)
    }

    // ---- M6: run configurations and problems ----------------------------------

    /// `run.recentConfigurationsSize`: "Size of recent configurations list in
    /// Run & Debug popup". Default 3 (the documentation gives none; Fleet
    /// 1.48 listed the last 3 of 4 runs, the run-gaps probe).
    pub fn run_recent_configurations_size(&self) -> usize {
        self.usize("run.recentConfigurationsSize").unwrap_or(3)
    }

    /// `run.environmentFile`: "Path to an environment file for all run
    /// configurations, if no other file is specified for the configuration".
    pub fn run_environment_file(&self) -> Option<&str> {
        self.str("run.environmentFile").filter(|s| !s.is_empty())
    }

    /// `editor.renderRunInGutter`: "Show run icons in the gutter". True.
    pub fn editor_render_run_in_gutter(&self) -> bool {
        self.bool("editor.renderRunInGutter").unwrap_or(true)
    }

    // M8: breakpoints in the gutter.
    /// `editor.showBreakpoints`: "Show breakpoints in the gutter". True
    /// (estimate: the documentation gives no default; Fleet shows them).
    pub fn editor_show_breakpoints(&self) -> bool {
        self.bool("editor.showBreakpoints").unwrap_or(true)
    }

    /// `ff.runIconsAfterLineNumbers`: "Display run icon right after line
    /// numbers in gutter". False: Fleet's icon replaces the number (batch 11).
    pub fn ff_run_icons_after_line_numbers(&self) -> bool {
        self.bool("ff.runIconsAfterLineNumbers").unwrap_or(false)
    }

    /// `editor.showFileStatus`: "Show the status indicator in the top-right
    /// corner of the editor. The status indicator shows the number of
    /// warnings and errors or a check mark if the file has none." True.
    pub fn editor_show_file_status(&self) -> bool {
        self.bool("editor.showFileStatus").unwrap_or(true)
    }

    /// `editor.markupWithoutSmartMode`: "Highlight basic syntax errors when
    /// Smart Mode is off". True.
    pub fn editor_markup_without_smart_mode(&self) -> bool {
        self.bool("editor.markupWithoutSmartMode").unwrap_or(true)
    }

    /// `spellchecker.daemon.enable`: "Enables spellchecking daemon". Off,
    /// as a fresh Fleet 1.48 has it (probed 2026-12-10).
    pub fn spellchecker_daemon_enable(&self) -> bool {
        self.bool("spellchecker.daemon.enable").unwrap_or(false)
    }

    /// `spellchecker.dictionaries.hunspell`: "List of custom dictionaries
    /// that will be used for the spellchecking in the Hunspell format", as
    /// paths (a leading `~` is the home folder). Empty by default; items
    /// that are not strings are left out.
    pub fn spellchecker_dictionaries_hunspell(&self) -> Vec<PathBuf> {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        match self.get("spellchecker.dictionaries.hunspell") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(
                    |s| match (s.strip_prefix("~/").or(s.strip_prefix("~\\")), &home) {
                        (Some(rest), Some(h)) => h.join(rest),
                        _ => PathBuf::from(s),
                    },
                )
                .collect(),
            _ => Vec::new(),
        }
    }

    /// `weep.autocorrect.enabled` (WEEP's own; Fleet has no autocorrect):
    /// a common misspelling is corrected as the space or punctuation after
    /// it is typed in a plain text or Markdown file, as Windows Notepad
    /// does. On by default, as Notepad's is.
    pub fn weep_autocorrect_enabled(&self) -> bool {
        self.bool("weep.autocorrect.enabled").unwrap_or(true)
    }

    /// `weep.autocorrect.replacements` (WEEP's own): a person's own pairs,
    /// `{"teh": "the"}`, over WEEP's list; an empty value takes one of
    /// WEEP's pairs away. Values that are not strings are left out.
    pub fn weep_autocorrect_replacements(&self) -> Vec<(String, String)> {
        match self.get("weep.autocorrect.replacements") {
            Some(Value::Object(map)) => map
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// `editor.showTooltipOnHover`: "Show a tooltip with error description
    /// when hovering over an error in the source code". True.
    pub fn editor_show_tooltip_on_hover(&self) -> bool {
        self.bool("editor.showTooltipOnHover").unwrap_or(true)
    }

    /// `editor.hoverTooltipDelayMs`: the Settings page's "Tooltip delay", 500.
    pub fn editor_hover_tooltip_delay_ms(&self) -> u64 {
        self.usize("editor.hoverTooltipDelayMs").unwrap_or(500) as u64
    }

    /// `quickFixes.preview.contextLines`: "Number of lines to show around
    /// changed lines in the Quick Fixes preview". 0: Fleet's preview showed
    /// the changed lines alone (M10, problems-forms pass; not on its
    /// Settings pages).
    pub fn quick_fixes_preview_context_lines(&self) -> usize {
        self.usize("quickFixes.preview.contextLines").unwrap_or(0)
    }

    /// `quickFixes.preview.mergeDeletesInserts`: "Merge consecutive
    /// insertions and deletions in the Quick Fixes preview". True: Fleet's
    /// preview showed a replaced word as the new one alone until the key
    /// was set false (M10, problems-forms pass).
    pub fn quick_fixes_preview_merge_deletes_inserts(&self) -> bool {
        self.bool("quickFixes.preview.mergeDeletesInserts")
            .unwrap_or(true)
    }
}

/// The range of `zoomLevel`: Fleet's documented 0.7 at the bottom, and 3.0
/// at the top where Fleet documents 2.0 (the owner's ask, 2026-12-10; a
/// Fleet reading the same file clamps what is past its 2.0).
pub const ZOOM_MIN: f32 = 0.7;
pub const ZOOM_MAX: f32 = 3.0;
/// One `zoom-in` or `zoom-out` step. Estimate: Fleet's step is not documented
/// and the probe has not measured it yet (`docs/fleet-probe.md`).
pub const ZOOM_STEP: f32 = 0.1;

fn click_mode(value: Option<&str>, default: ClickMode) -> ClickMode {
    match value.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("single") | Some("singleclick") | Some("single-click") => ClickMode::Single,
        Some("double") | Some("doubleclick") | Some("double-click") => ClickMode::Double,
        _ => default,
    }
}

/// A non-negative whole number, written as a JSON number or a numeric string.
fn as_usize(v: &Value) -> Option<usize> {
    match v {
        Value::Number(n) => n.as_u64().map(|n| n as usize).or_else(|| {
            n.as_f64()
                .filter(|f| f.is_finite() && *f >= 0.0 && f.fract() == 0.0)
                .map(|f| f as usize)
        }),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn parse_object(text: &str) -> Result<Map<String, Value>> {
    let text = strip_json5(text);
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(&text).context("settings JSON")? {
        Value::Object(map) => Ok(map),
        _ => anyhow::bail!("settings must be a JSON object"),
    }
}

/// Any JSON value in Fleet's lenient form (the snippet files).
fn parse_value(text: &str) -> Result<Value> {
    serde_json::from_str::<Value>(&strip_json5(text)).context("JSON")
}

/// Removes `//` line comments (outside strings) and trailing commas, which
/// Fleet accepts in its JSON files.
fn strip_json5(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut chars = src.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_string = !in_string;
                out.push(c);
            }
            '\\' if in_string => {
                out.push(c);
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            }
            '/' if !in_string && chars.peek() == Some(&'/') => {
                for n in chars.by_ref() {
                    if n == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            _ => out.push(c),
        }
    }
    let mut cleaned = String::with_capacity(out.len());
    let chars: Vec<char> = out.chars().collect();
    let mut i = 0;
    let mut in_string = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' && (i == 0 || chars[i - 1] != '\\') {
            in_string = !in_string;
        }
        if c == ',' && !in_string {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }
        cleaned.push(c);
        i += 1;
    }
    cleaned
}

/// Notices when either file changes on disk, by modification time, for a
/// caller that polls (the app asks once a second).
#[derive(Debug)]
pub struct Watcher {
    paths: Paths,
    stamps: [Option<SystemTime>; 2],
}

impl Watcher {
    pub fn new(paths: Paths) -> Watcher {
        let stamps = [stamp(&paths.fleet), stamp(&paths.weep)];
        Watcher { paths, stamps }
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// True once per change: the first call after a file was written,
    /// created or removed.
    pub fn changed(&mut self) -> bool {
        let now = [stamp(&self.paths.fleet), stamp(&self.paths.weep)];
        if now != self.stamps {
            self.stamps = now;
            true
        } else {
            false
        }
    }

    /// Whether a file was written since the last look, without taking the
    /// change (`changed` takes it).
    pub fn has_changed(&self) -> bool {
        [stamp(&self.paths.fleet), stamp(&self.paths.weep)] != self.stamps
    }

    /// Forgets the current state, so a write the app made itself is not
    /// reported back as a change.
    pub fn settle(&mut self) {
        self.stamps = [stamp(&self.paths.fleet), stamp(&self.paths.weep)];
    }
}

fn stamp(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn terminal_defaults_and_values() {
        let s = super::Settings::parse("{}").unwrap();
        assert_eq!(s.terminal_font_size(), 13.0);
        assert_eq!(s.terminal_line_spacing(), 1.7);
        assert_eq!(s.terminal_caret_shape(), None);
        assert!(s.terminal_bell());
        assert!(!s.terminal_copy_on_selection());
        assert_eq!(s.terminal_line_capacity(), 10_000);
        assert_eq!(s.terminal_profile_default(), None);
        assert!(!s.launch_terminal_on_open());
        let s = super::Settings::parse(
            r#"{"terminal.caretShape": "Block", "terminal.profile.default": "cmd",
                "terminal.lineCapacity": 500, "terminal.fontFeatures": ["ss01", "zero"],
                "terminal.profiles": [{"name": "x", "program": "x.exe"}]}"#,
        )
        .unwrap();
        assert_eq!(s.terminal_caret_shape(), Some(super::CaretShape::Block));
        assert_eq!(s.terminal_profile_default(), Some("cmd"));
        assert_eq!(s.terminal_line_capacity(), 500);
        assert_eq!(s.terminal_font_features(), vec!["ss01", "zero"]);
        assert!(s.terminal_profiles().is_some_and(|v| v.is_array()));
    }

    use super::*;

    #[test]
    fn rust_tool_keys_have_their_defaults() {
        let s = Settings::parse("{}").unwrap();
        assert!(!s.weep_cargo_registry_lookups());
        assert!(s.weep_editor_show_inline_problems());
        assert!(s.weep_editor_show_gutter_marks());
        assert!(!s.weep_editor_show_code_author());
        assert!(s.weep_coverage_show_in_gutter());
        assert_eq!(s.weep_tests_runner(), TestRunner::Cargo);
        assert!(!s.weep_debugger_skip_stdlib_in_stepping());
        assert!(!s.weep_debugger_skip_dependencies_in_stepping());
        let stepping = Settings::parse(
            r#"{"weep.debugger.skipStdlibInStepping": true,
                "weep.debugger.skipDependenciesInStepping": true}"#,
        )
        .unwrap();
        assert!(stepping.weep_debugger_skip_stdlib_in_stepping());
        assert!(stepping.weep_debugger_skip_dependencies_in_stepping());
        assert_eq!(s.rust_analyzer_check_command(), "check");
        assert_eq!(
            s.rust_analyzer_cargo_features(),
            CargoFeatures::Listed(Vec::new())
        );
        let s = Settings::parse(
            r#"{"weep.cargo.registryLookups": true, "weep.tests.runner": "nextest",
                "weep.editor.showInlineProblems": false,
                "rust-analyzer.check.command": "clippy",
                "rust-analyzer.cargo.features": ["serde", 3, "std"]}"#,
        )
        .unwrap();
        assert!(s.weep_cargo_registry_lookups());
        // The web pack's two: off and absent by default.
        assert!(!s.weep_npm_registry_lookups() && s.nodejs_interpreters().is_none());
        let web = Settings::parse(
            r#"{"weep.npm.registryLookups": true, "nodejs.interpreters": ["/opt/node/bin/node"]}"#,
        )
        .unwrap();
        assert!(web.weep_npm_registry_lookups());
        assert_eq!(
            web.nodejs_interpreters()
                .and_then(|v| v.as_array())
                .map(Vec::len),
            Some(1)
        );
        assert!(!s.weep_editor_show_inline_problems());
        assert_eq!(s.weep_tests_runner(), TestRunner::Nextest);
        assert_eq!(s.rust_analyzer_check_command(), "clippy");
        assert_eq!(
            s.rust_analyzer_cargo_features(),
            CargoFeatures::Listed(vec!["serde".into(), "std".into()])
        );
        let s = Settings::parse(
            r#"{"rust-analyzer.cargo.features": "all", "weep.tests.runner": "make",
                "rust-analyzer.check.command": " "}"#,
        )
        .unwrap();
        assert_eq!(s.rust_analyzer_cargo_features(), CargoFeatures::All);
        assert_eq!(s.weep_tests_runner(), TestRunner::Cargo);
        assert_eq!(s.rust_analyzer_check_command(), "check");
    }

    #[test]
    fn todo_patterns_are_a_list_or_the_default() {
        assert_eq!(Settings::parse("{}").unwrap().weep_todo_patterns(), None);
        let s = Settings::parse(r#"{"weep.todo.patterns": ["\\bHACK\\b", 3, "XXX"]}"#).unwrap();
        assert_eq!(
            s.weep_todo_patterns(),
            Some(vec!["\\bHACK\\b".to_string(), "XXX".to_string()])
        );
        let s = Settings::parse(r#"{"weep.todo.patterns": "TODO"}"#).unwrap();
        assert_eq!(s.weep_todo_patterns(), None);
    }

    #[test]
    fn animations_are_on_until_turned_off() {
        assert!(Settings::parse("{}").unwrap().animation_enabled());
        let s = Settings::parse(r#"{"animationEnabled": false}"#).unwrap();
        assert!(!s.animation_enabled());
    }

    #[test]
    fn smooth_scrolling_has_its_switch_its_time_and_the_wheels_multiplier() {
        let s = Settings::parse("{}").unwrap();
        assert!(!s.smooth_scrolling());
        assert_eq!(s.scroll_sensitivity(), 1.);
        assert_eq!(s.weep_smooth_scrolling_duration(), 150.);
        let s = Settings::parse(
            r#"{"smoothScrolling": true, "scrollSensitivity": 2.5,
                "weep.smoothScrolling.duration": 80}"#,
        )
        .unwrap();
        assert!(s.smooth_scrolling());
        assert_eq!(s.scroll_sensitivity(), 2.5);
        assert_eq!(s.weep_smooth_scrolling_duration(), 80.);
        let s = Settings::parse(r#"{"scrollSensitivity": 0, "weep.smoothScrolling.duration": 5}"#)
            .unwrap();
        assert_eq!(s.scroll_sensitivity(), 1.);
        assert_eq!(s.weep_smooth_scrolling_duration(), 20.);
        let s = Settings::parse(r#"{"scrollSensitivity": -3}"#).unwrap();
        assert_eq!(s.scroll_sensitivity(), 1.);
    }

    #[test]
    fn the_custom_title_bar_is_on_until_turned_off() {
        assert!(Settings::parse("{}").unwrap().weep_custom_title_bar());
        let s = Settings::parse(r#"{"weep.window.customTitleBar": false}"#).unwrap();
        assert!(!s.weep_custom_title_bar());
    }

    #[test]
    fn the_frame_rate_counter_is_on_until_turned_off() {
        assert!(Settings::parse("{}").unwrap().weep_show_frame_rate());
        let s = Settings::parse(r#"{"weep.showFrameRate": false}"#).unwrap();
        assert!(!s.weep_show_frame_rate());
    }

    #[test]
    fn weep_skin_defaults_to_fleet() {
        assert_eq!(Settings::parse("{}").unwrap().weep_skin(), "fleet");
        let s = Settings::parse(r#"{"weep.skin": "tui"}"#).unwrap();
        assert_eq!(s.weep_skin(), "tui");
        let s = Settings::parse(r#"{"weep.skin": "amber"}"#).unwrap();
        assert_eq!(s.weep_skin(), "fleet");
    }

    #[test]
    fn defaults_follow_fleet() {
        let s = Settings::parse("{}").unwrap();
        assert_eq!(s.theme(), "dark");
        assert_eq!(s.zoom_level(), 1.0);
        assert_eq!(s.editor_font_size(), 13.0);
        assert!(s.editor_preview_tab());
        assert!(!s.tab_close_button_on_the_left());
        assert!(s.files_compact_directories());
        assert_eq!(s.files_open_file_mode(), ClickMode::Single);
        assert_eq!(s.files_toggle_folder_mode(), ClickMode::Double);
        assert_eq!(s.files_exclude(), vec![".git".to_string()]);
        assert_eq!(s.editor_tab_size(), 4);
        assert_eq!(s.editor_indent_style(), IndentStyle::Spaces);
        assert!(s.editor_auto_detect_indentation());
        assert!(s.enable_indenter());
        // Batch 8 read these off Fleet's Settings pages (2026-11-02).
        assert!(s.trim_trailing_spaces_on_save());
        assert_eq!(s.auto_save(), AutoSave::OnFocus);
        assert!(!s.is_own("autoSave"));
        let s = Settings::parse(r#"{"autoSave": "AfterDelay"}"#).unwrap();
        assert_eq!(s.auto_save(), AutoSave::AfterDelay);
        assert!(s.is_own("autoSave"));
        let s = Settings::parse(r#"{"autoSave": "Off"}"#).unwrap();
        assert_eq!(s.auto_save(), AutoSave::Off);
        let s = Settings::parse(r#"{"autoSave": false}"#).unwrap();
        assert_eq!(s.auto_save(), AutoSave::Off);
        assert_eq!(s.auto_save_delay_ms(), 1000);
        assert!(s.create_scratch_on_new_file());
        assert_eq!(s.local_big_file_minimum_threshold_mb(), 20.0);
        assert!(!s.editor_soft_wrap_enabled());
        assert!(!s.editor_guide_to_soft_wrap_by());
        assert!(s.editor_guides().is_empty());
        assert!(s.editor_show_visual_guides());
        assert!(s.editor_show_indent_guides());
        assert!(s.editor_show_foldings());
        assert!(s.editor_show_scrollbar_marks());
        assert!(s.editor_show_sticky_lines());
        assert_eq!(s.editor_sticky_lines_max_count(), 5);
        assert!(!s.editor_render_whitespace());
        assert_eq!(s.editor_line_numbers(), LineNumbers::On);
        assert_eq!(s.editor_caret_shape(), CaretShape::Line);
        assert!(s.editor_caret_blinking_enabled());
        assert!(s.editor_caret_smooth_animation());
        assert!(s.editor_active_line_highlight_enabled());
        assert!(!s.editor_distraction_free_mode());
        assert!(!s.editor_center_editor_horizontally());
        assert_eq!(s.editor_font_weight(), 400.0);
        assert!(s.editor_font_features().is_empty());
        assert!(s.editor_ligatures());
        assert!(!s.editor_honor_camel_humps());
        assert!(s.editor_use_selection_for_search());
        assert!(s.editor_show_file_details());
    }

    #[test]
    fn spellchecker_and_autocorrect_keys() {
        let d = Settings::parse("{}").unwrap();
        assert!(!d.spellchecker_daemon_enable() && d.weep_autocorrect_enabled());
        assert!(d.spellchecker_dictionaries_hunspell().is_empty());
        assert!(d.weep_autocorrect_replacements().is_empty());
        let s = Settings::parse(
            r#"{
              "spellchecker.daemon.enable": true,
              "spellchecker.dictionaries.hunspell": ["/d/x.dic", 3, "", "rel.dic"],
              "weep.autocorrect.enabled": false,
              "weep.autocorrect.replacements": {"teh": "the", "n": 1},
            }"#,
        )
        .unwrap();
        assert!(s.spellchecker_daemon_enable() && !s.weep_autocorrect_enabled());
        assert_eq!(
            s.spellchecker_dictionaries_hunspell(),
            [PathBuf::from("/d/x.dic"), PathBuf::from("rel.dic")]
        );
        assert_eq!(
            s.weep_autocorrect_replacements(),
            [("teh".to_string(), "the".to_string())]
        );
    }

    #[test]
    fn m2_keys_accept_fleet_spellings_and_shapes() {
        let s = Settings::parse(
            r#"{
              "editor.tabSize": 2,
              "editor.indentStyle": "Tabs",
              "editor.lineNumbers": "relative",
              "editor.caretShape": "BLOCK",
              "editor.renderWhitespace": "all",
              "editor.guides": [80, 100],
              "editor.fontFeatures": ["ss01", "zero"],
              "editor.fontWeight": 500,
              "autoSave.delay": 250,
            }"#,
        )
        .unwrap();
        assert_eq!(s.editor_tab_size(), 2);
        assert_eq!(s.editor_indent_style(), IndentStyle::Tabs);
        assert_eq!(s.editor_line_numbers(), LineNumbers::Relative);
        assert_eq!(s.editor_caret_shape(), CaretShape::Block);
        assert!(s.editor_render_whitespace());
        assert_eq!(s.editor_guides(), vec![80, 100]);
        assert_eq!(s.editor_font_features(), vec!["ss01", "zero"]);
        assert_eq!(s.editor_font_weight(), 500.0);
        assert_eq!(s.auto_save_delay_ms(), 250);

        let s = Settings::parse(
            r#"{
              "editor.tabSize": 0,
              "editor.indentStyle": "space",
              "editor.lineNumbers": "Off",
              "editor.caretShape": "bar",
              "editor.renderWhitespace": "none",
              "editor.guides": 120,
              "editor.fontFeatures": { "ss01": true, "cv02": false, "frac": true }
            }"#,
        )
        .unwrap();
        assert_eq!(s.editor_tab_size(), 4, "zero is not a tab size");
        assert_eq!(s.editor_indent_style(), IndentStyle::Spaces);
        assert_eq!(s.editor_line_numbers(), LineNumbers::Off);
        assert_eq!(s.editor_caret_shape(), CaretShape::Line);
        assert!(!s.editor_render_whitespace());
        assert_eq!(s.editor_guides(), vec![120]);
        let mut features = s.editor_font_features();
        features.sort();
        assert_eq!(features, vec!["frac", "ss01"]);

        let s = Settings::parse(
            r#"{
              "editor.caretShape": "underline",
              "editor.renderWhitespace": true,
              "editor.fontFeatures": "ss02",
              "editor.lineNumbers": "nonsense"
            }"#,
        )
        .unwrap();
        assert_eq!(s.editor_caret_shape(), CaretShape::Underline);
        for (written, shape) in [
            ("Outline", CaretShape::Outline),
            ("VerticalThin", CaretShape::Thin),
        ] {
            let s = Settings::parse(&format!(r#"{{"editor.caretShape": "{written}"}}"#)).unwrap();
            assert_eq!(s.editor_caret_shape(), shape);
        }
        assert_eq!(CaretShape::Outline.plain(), CaretShape::Block);
        assert_eq!(CaretShape::Thin.plain(), CaretShape::Line);
        assert!(s.editor_render_whitespace());
        assert_eq!(s.editor_font_features(), vec!["ss02"]);
        assert_eq!(
            s.editor_line_numbers(),
            LineNumbers::On,
            "unknown falls back"
        );
    }

    #[test]
    fn reads_fleet_style_json_with_comments_and_clamps_zoom() {
        let s = Settings::parse(
            r#"{
              // a comment
              "theme": "light",
              "zoomLevel": 3.5,
              "editor.fontSize": 15,
              "files.openFileMode": "double",
              "files.exclude": ["**/.git", "*.log"],
            }"#,
        )
        .unwrap();
        assert_eq!(s.theme(), "light");
        assert_eq!(s.zoom_level(), ZOOM_MAX);
        assert_eq!(s.editor_font_size(), 15.0);
        assert_eq!(s.files_open_file_mode(), ClickMode::Double);
        assert_eq!(s.files_exclude(), vec!["**/.git", "*.log"]);
    }

    #[test]
    fn weep_file_overrides_fleet_file_and_saves_only_its_own_keys() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            weep: dir.path().join("weep/settings.json"),
            fleet: dir.path().join("fleet/settings.json"),
        };
        std::fs::create_dir_all(paths.fleet.parent().unwrap()).unwrap();
        std::fs::write(&paths.fleet, r#"{"theme": "light", "zoomLevel": 1.5}"#).unwrap();
        let mut s = Settings::load(&paths);
        assert_eq!(s.theme(), "light");
        assert_eq!(s.zoom_level(), 1.5);

        s.set("theme", Value::String("dark_purple".into()));
        s.save(&paths.weep).unwrap();
        let again = Settings::load(&paths);
        assert_eq!(again.theme(), "dark_purple");
        assert_eq!(again.zoom_level(), 1.5, "Fleet's key still applies");
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&paths.weep).unwrap()).unwrap();
        assert_eq!(written, serde_json::json!({"theme": "dark_purple"}));
    }

    #[test]
    fn watcher_reports_each_change_once() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            weep: dir.path().join("settings.json"),
            fleet: dir.path().join("fleet.json"),
        };
        let mut w = Watcher::new(paths.clone());
        assert!(!w.changed());
        std::fs::write(&paths.weep, "{}").unwrap();
        assert!(w.changed());
        assert!(!w.changed());
        w.settle();
        assert!(!w.changed());
    }

    #[test]
    fn a_broken_file_is_ignored_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            weep: dir.path().join("settings.json"),
            fleet: dir.path().join("missing.json"),
        };
        std::fs::write(&paths.weep, "{ not json").unwrap();
        let s = Settings::load(&paths);
        assert_eq!(s.theme(), "dark");
    }

    /// WEEP's file in a fresh folder, with no Fleet file.
    fn own_file() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            weep: dir.path().join("settings.json"),
            fleet: dir.path().join("missing.json"),
        };
        (dir, paths)
    }

    fn on_disk(paths: &Paths) -> Value {
        serde_json::from_str(&std::fs::read_to_string(&paths.weep).unwrap()).unwrap()
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_overwritten() {
        for bytes in [
            &b"{ \"theme\": \"light\", // mine\n"[..],
            &b"{\"theme\": \"\xff\xfe\"}"[..],
            &b"[1, 2]\n"[..],
        ] {
            // Broken before it was loaded, and only after.
            for broken_first in [true, false] {
                let (_dir, paths) = own_file();
                std::fs::write(&paths.weep, "{\"zoomLevel\": 1.5}").unwrap();
                if broken_first {
                    std::fs::write(&paths.weep, bytes).unwrap();
                }
                let mut s = Settings::load(&paths);
                std::fs::write(&paths.weep, bytes).unwrap();
                s.set("theme", Value::String("dark_purple".into()));
                for _ in 0..2 {
                    let error = format!("{:#}", s.save(&paths.weep).unwrap_err());
                    let path = paths.weep.display().to_string();
                    assert!(error.starts_with(&path), "{error}");
                    assert!(error.len() > path.len() + 2, "{error}");
                    assert_eq!(std::fs::read(&paths.weep).unwrap(), bytes);
                }
                assert_eq!(s.theme(), "dark_purple");
                assert!(s.is_own("theme"));
            }
        }
        // A read error other than "not found".
        let (_dir, paths) = own_file();
        std::fs::create_dir(&paths.weep).unwrap();
        let mut s = Settings::load(&paths);
        s.set("theme", Value::String("light".into()));
        assert!(s.save(&paths.weep).is_err());
        assert!(paths.weep.is_dir());
    }

    #[test]
    fn a_repaired_file_keeps_its_contents() {
        let (_dir, paths) = own_file();
        std::fs::write(&paths.weep, "{ not json").unwrap();
        let mut s = Settings::load(&paths);
        s.set("theme", Value::String("light".into()));
        assert!(s.save(&paths.weep).is_err());
        std::fs::write(&paths.weep, r#"{"zoomLevel": 1.5, "theme": "dark"}"#).unwrap();
        // The reload the repair causes keeps the change that is not saved.
        s.reload(&paths);
        assert_eq!(s.theme(), "light");
        assert_eq!(s.zoom_level(), 1.5);
        s.set("editor.fontSize", serde_json::json!(15));
        s.save(&paths.weep).unwrap();
        assert_eq!(
            std::fs::read_to_string(&paths.weep).unwrap(),
            "{\n  \"zoomLevel\": 1.5,\n  \"theme\": \"light\",\n  \"editor.fontSize\": 15\n}\n"
        );
    }

    #[test]
    fn a_save_sets_its_keys_on_what_is_on_disk_now() {
        let (_dir, paths) = own_file();
        std::fs::write(&paths.weep, r#"{"theme": "dark", "zoomLevel": 1.5}"#).unwrap();
        let mut s = Settings::load(&paths);
        // Edited by hand, not reloaded yet.
        std::fs::write(&paths.weep, r#"{"zoomLevel": 2.0, "autoSave": "Off"}"#).unwrap();
        s.set("theme", Value::String("light".into()));
        s.save(&paths.weep).unwrap();
        let expected = serde_json::json!({"zoomLevel": 2.0, "autoSave": "Off", "theme": "light"});
        assert_eq!(on_disk(&paths), expected);
        // A key already written is the file's again: a later edit of it stays.
        std::fs::write(&paths.weep, r#"{"theme": "dark"}"#).unwrap();
        s.set("zoomLevel", serde_json::json!(1.25));
        s.save(&paths.weep).unwrap();
        let expected = serde_json::json!({"theme": "dark", "zoomLevel": 1.25});
        assert_eq!(on_disk(&paths), expected);
        // Deleted: an empty one, what it held is not brought back.
        std::fs::remove_file(&paths.weep).unwrap();
        s.set("autoSave", Value::String("Off".into()));
        s.save(&paths.weep).unwrap();
        assert_eq!(on_disk(&paths), serde_json::json!({"autoSave": "Off"}));
    }
}
