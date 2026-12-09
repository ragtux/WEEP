//! Toolchains in the workspace (M10): Fleet's `toolchains` key and its
//! `select-toolchain` action, for every kind the language table's rows
//! name (M11, `pack::toolchain_kinds`; Rust's today), each present with a
//! file of a language that names it. Fleet 1.48
//! shows toolchains for Node.js and TypeScript only; the forms probe gives
//! their form (`docs/fleet-probe.md`, "M10: toolchains"), and the Rust row
//! is WEEP's own in that form. M12: the item is the toolchain slot of
//! whichever language's row names a kind; what it and the selector say of
//! a kind (its name, the programs whose path a row shows, the line that
//! installs a missing one) is the kind's own (`weep_toolchain::Kind`).
//!
//! - **The choice**: the workspace's `.fleet/settings.json` `toolchains`
//!   entry for the kind, else the user's (`weep_settings::toolchains`). It
//!   is read when the workspace opens and applied at once
//!   (`weep_toolchain::activate`), before any file opens and so before any
//!   server or run starts: from then on every process of the kind's tools
//!   under the root starts with the chosen toolchain. Nothing chosen
//!   changes nothing. Fleet writes nothing on a choice (it keeps the
//!   binding in its workspace store); WEEP has no such store, so the entry
//!   is WEEP's, in the file Fleet's own "Edit in settings.json" opens for
//!   the key. A chosen toolchain this machine lacks is said in a
//!   notification.
//! - **Quiet until needed** (rule 4): the status bar item and the
//!   discovery behind it wait for a file of the kind in the workspace's
//!   file index. Discovery reads files only; the versions that need the
//!   toolchains run (`Kind::probe`) are asked for when Smart Mode is on (the
//!   server runs them anyway) or when the selector opens.
//! - **The status item** (Fleet's form): at the status bar's right end, the
//!   kind's name and the version ("Rust 1.95.0"), the tooltip "Select Rust
//!   Toolchain..." (Fleet: "Select Node.js Interpreter..."); a click opens
//!   the selector.
//! - **The selector** (`toolchain_popup.rs`, Fleet's "Toolchains"): the add
//!   row "Add Rust Toolchain..." (a folder asked in WEEP's prompt; Fleet
//!   opens its file chooser) with "Edit in settings.json" (the workspace's
//!   file opened with `"toolchains": []` in it, the caret in the brackets),
//!   then the toolchains of the current context's kind, the one in use
//!   checked. A choice is written (the detected one takes the entry out
//!   again, so the workspace follows rustup's own rules), applied, and the
//!   language servers restart.
//!
//! The web pack (`docs/web/package.md`) brought the second kind, Node.js,
//! and with it three things a kind now says of itself: its **noun** (the
//! item's tooltip and the add row read "Select Node.js Interpreter..."
//! and "Add Node.js Interpreter...", Fleet's own words, where Rust's read
//! "Toolchain"); its **list key** (Fleet's `nodejs.interpreters`: each
//! entry is a toolchain of the kind by its path, beside the ones found,
//! and the selector's "Edit in settings.json" opens the user's file at
//! that key, as Fleet's does for Node.js); and whether it **follows the
//! pin** (a bare `node` reads no `.nvmrc`, so where the user chose
//! nothing the detected toolchain is applied, once a file of the kind is
//! in the workspace).

use super::*;
use crate::toolchain_popup::{ToolchainItem, ToolchainPopup, ToolchainPopupEvent};
use gpui::AnyElement;
use weep_settings::toolchains as setting;
use weep_toolchain::{Discovery, Kind};

/// One kind's state in the workspace.
pub(super) struct KindState {
    kind: &'static Kind,
    /// A file of the kind is in the workspace.
    present: bool,
    /// What discovery found (with versions once probed).
    discovery: Option<Discovery>,
    probed: bool,
    probing: bool,
    /// The chosen key (the workspace's entry, else the user's).
    chosen: Option<String>,
    /// The chosen key came from the workspace's own file.
    chosen_here: bool,
    /// The missing choice was said once.
    reported: Option<String>,
}

/// The workspace's toolchains and the open selector.
pub(super) struct ToolchainsState {
    kinds: Vec<KindState>,
    popup: Option<(Entity<ToolchainPopup>, &'static str)>,
}

impl Default for ToolchainsState {
    fn default() -> Self {
        ToolchainsState {
            // M11: the kinds the language table's rows name.
            kinds: crate::pack::toolchain_kinds()
                .into_iter()
                .map(|kind| KindState {
                    kind,
                    present: false,
                    discovery: None,
                    probed: false,
                    probing: false,
                    chosen: None,
                    chosen_here: false,
                    reported: None,
                })
                .collect(),
            popup: None,
        }
    }
}

/// What the status bar says about the toolchain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::workspace) struct ToolchainStatus {
    pub text: SharedString,
    pub tooltip: SharedString,
}

/// A toolchain's name in Fleet's form: the kind's name and the version
/// ("Node.js 24.22.3"); the name alone before the version is known.
fn display_name(kind: &Kind, version: Option<&str>) -> String {
    match version {
        Some(v) => format!("{} {v}", kind.name),
        None => kind.name.to_string(),
    }
}

/// The status item's words for a kind's discovery and choice.
pub(in crate::workspace) fn status_words(
    kind: &Kind,
    found: &Discovery,
    chosen: Option<&str>,
) -> ToolchainStatus {
    // Fleet's pattern: "Select Node.js Interpreter...".
    let tooltip: SharedString = format!("Select {} {}...", kind.name, kind.noun).into();
    let text = if found.chosen_missing(chosen) {
        format!("{}: not found", kind.name)
    } else {
        match found.effective(chosen) {
            Some(t) => display_name(kind, t.version.as_deref()),
            None => format!("No {} {}", kind.name, kind.noun.to_lowercase()),
        }
    };
    ToolchainStatus {
        text: text.into(),
        tooltip,
    }
}

/// The selector's rows for a discovery: each toolchain in Fleet's form
/// (name and version, its program's path, the one in use checked), then a
/// pinned one nobody installed (WEEP's own row).
pub(in crate::workspace) fn popup_items(
    kind: &Kind,
    found: &Discovery,
    chosen: Option<&str>,
) -> Vec<ToolchainItem> {
    let current = found.effective(chosen).map(|t| t.key.clone());
    let mut items: Vec<ToolchainItem> = found
        .toolchains
        .iter()
        .map(|t| {
            // The first of the kind's programs the toolchain has.
            let program = kind.programs.iter().find_map(|p| t.tool(p));
            let path = match (program, &t.home) {
                (Some(p), _) => weep_toolchain::tilde(p),
                (None, Some(home)) => weep_toolchain::tilde(home),
                (None, None) => t.name.clone(),
            };
            ToolchainItem {
                key: t.key.clone(),
                name: display_name(kind, t.version.as_deref()),
                path,
                current: current.as_deref() == Some(t.key.as_str()),
                missing: false,
            }
        })
        .collect();
    if let Some(m) = &found.missing {
        let from = found.reason.as_deref().unwrap_or("the workspace");
        items.push(ToolchainItem {
            key: m.clone(),
            name: format!("{} {m}", kind.name),
            path: format!("not installed ({from})"),
            current: false,
            missing: true,
        });
    }
    items
}

/// What is said of a toolchain the workspace names and the machine lacks:
/// WEEP installs none, and the kind's line that does.
pub(in crate::workspace) fn missing_words(install: Option<&str>) -> String {
    match install {
        Some(line) => format!("WEEP installs no toolchain. To install it: {line}"),
        None => "WEEP installs no toolchain.".into(),
    }
}

/// What is said of a folder that holds no toolchain of `kind`: the
/// programs looked for there.
pub(in crate::workspace) fn no_toolchain_words(kind: &Kind, folder: &Path) -> String {
    let programs: Vec<String> = kind.programs.iter().map(|p| format!("bin/{p}")).collect();
    format!("{} holds no {}", folder.display(), programs.join(" or "))
}

/// The paths an entry list of a kind's own key holds (Fleet's
/// `nodejs.interpreters`). Fleet's data gives the key and "Node.js
/// interpreters", not the entries' shape, so this is an estimate: each
/// entry a path as a string, or an object with a `path`.
pub(in crate::workspace) fn listed_paths(value: Option<&serde_json::Value>) -> Vec<PathBuf> {
    value
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| match entry {
            serde_json::Value::String(path) => Some(path.as_str()),
            other => other.get("path").and_then(serde_json::Value::as_str),
        })
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// What to put into a settings file's text so that it holds `key` with an
/// empty list, when it does not yet: the char offset, the text to insert
/// there, and where the caret then goes (inside the brackets). `None`
/// when the text has the key (the caret then goes to it,
/// `weep_settings::workspace::key_offset`) or is no object to add to.
pub(in crate::workspace) fn list_key_insert(
    text: &str,
    key: &str,
) -> Option<(usize, String, usize)> {
    if text.contains(&format!("\"{key}\"")) {
        return None;
    }
    let brace = text.find('{')?;
    let at = text[..brace].chars().count() + 1;
    // The first member, or the only one.
    let alone = text[brace + 1..].trim_start().starts_with('}');
    let head = format!("\n  \"{key}\": [");
    let caret = at + head.chars().count();
    Some((
        at,
        format!("{head}]{}", if alone { "" } else { "," }),
        caret,
    ))
}

/// The toolchain applied for a kind: the chosen one where it is here;
/// with nothing chosen, the detected one for a kind whose programs do not
/// read the workspace's pin themselves, once a file of the kind is in the
/// workspace; else none (the processes run what they would without WEEP).
pub(in crate::workspace) fn applied(
    kind: &Kind,
    found: Option<&Discovery>,
    chosen: Option<&str>,
    present: bool,
) -> Option<weep_toolchain::Toolchain> {
    match chosen {
        Some(key) => found?.find(key).cloned(),
        None if kind.follows_pin && present => found?.effective(None).cloned(),
        None => None,
    }
}

/// The workspace entry a choice of `key` writes: none when, without one,
/// the workspace would use `key` anyway (the user's choice, else the
/// detected toolchain).
pub(in crate::workspace) fn entry_for(
    key: &str,
    user: Option<&str>,
    detected: Option<&str>,
) -> Option<String> {
    let without = user.or(detected);
    (without != Some(key)).then(|| key.to_string())
}

/// A folder as typed into the prompt: `~` for the home folder, relative to
/// the workspace otherwise.
fn typed_folder(text: &str, root: &Path) -> PathBuf {
    let text = text.trim();
    let path = match text.strip_prefix('~') {
        Some(rest) => match weep_toolchain::home() {
            Some(home) => home.join(rest.trim_start_matches(['/', '\\'])),
            None => PathBuf::from(text),
        },
        None => PathBuf::from(text),
    };
    if path.is_absolute() {
        path
    } else {
        root.join(path)
    }
}

impl Workspace {
    /// When the workspace opens: the choices read and applied, the
    /// settings followed.
    pub(super) fn init_toolchains(&mut self, cx: &mut Context<Self>) {
        for ix in 0..self.toolchains.kinds.len() {
            self.read_toolchain_choice(ix, cx);
        }
        cx.observe_global::<AppSettings>(|this, cx| {
            for ix in 0..this.toolchains.kinds.len() {
                let before = this.toolchains.kinds[ix].chosen.clone();
                this.read_toolchain_choice(ix, cx);
                if this.toolchains.kinds[ix].chosen != before {
                    this.restart_servers(cx);
                }
            }
        })
        .detach();
    }

    /// A kind's toolchains for this workspace: what its discovery finds
    /// (with a chosen folder), and the entries of its own list key in the
    /// settings (Fleet's `nodejs.interpreters`), each a toolchain by its
    /// path where one is there.
    fn discover_toolchains(
        &self,
        kind: &'static Kind,
        chosen: Option<&str>,
        cx: &App,
    ) -> Discovery {
        let mut found = kind.discover_with(&self.root, chosen);
        let Some(key) = kind.list_key else {
            return found;
        };
        let settings = settings::for_root(cx, &self.root);
        for path in listed_paths(settings.get(key)) {
            let path = typed_folder(&path.to_string_lossy(), &self.root);
            if let Some(mut toolchain) = (kind.from_folder)(&path) {
                if found.find(&toolchain.key).is_none() {
                    toolchain.source = key.to_string();
                    found.toolchains.push(toolchain);
                }
            }
        }
        found
    }

    /// Applies what [`applied`] says for the kind.
    fn apply_toolchain(&mut self, ix: usize) {
        let state = &self.toolchains.kinds[ix];
        let toolchain = applied(
            state.kind,
            state.discovery.as_ref(),
            state.chosen.as_deref(),
            state.present,
        );
        weep_toolchain::activate(&self.root, state.kind.id, toolchain);
    }

    /// Reads the kind's choice and applies it.
    fn read_toolchain_choice(&mut self, ix: usize, cx: &mut Context<Self>) {
        let kind = self.toolchains.kinds[ix].kind;
        let here = match setting::read_workspace(&self.root) {
            Ok(entries) => entries,
            Err(e) => {
                self.notify_error("Cannot read the workspace settings", format!("{e:#}"), cx);
                Vec::new()
            }
        };
        let user = Self::settings(cx).toolchains();
        let chosen = setting::chosen(&here, &user, kind.id);
        let state = &mut self.toolchains.kinds[ix];
        state.chosen_here = setting::key_of(&here, kind.id).is_some();
        if state.chosen == chosen && (chosen.is_none() || state.discovery.is_some()) {
            return;
        }
        state.chosen = chosen.clone();
        let Some(key) = chosen else {
            self.apply_toolchain(ix);
            return;
        };
        // Files only: fast enough to apply before the first server starts.
        let found = match state.discovery.take() {
            Some(d) if d.find(&key).is_some() => d,
            _ => self.discover_toolchains(kind, Some(&key), cx),
        };
        let toolchain = found.find(&key).cloned();
        let state = &mut self.toolchains.kinds[ix];
        state.discovery = Some(found);
        weep_toolchain::activate(&self.root, kind.id, toolchain.clone());
        if toolchain.is_none() && state.reported.as_deref() != Some(key.as_str()) {
            state.reported = Some(key.clone());
            self.notify_error(
                "Toolchain not found",
                format!(
                    "The {} toolchain \"{key}\" in the settings' \"toolchains\" is not on this machine; the detected one is used",
                    kind.name
                ),
                cx,
            );
        }
    }

    /// The file index was rebuilt: which kinds are present now.
    pub(super) fn toolchains_indexed(&mut self, cx: &mut Context<Self>) {
        let index = self.file_index.clone();
        let smart = self.smart.enabled;
        for ix in 0..self.toolchains.kinds.len() {
            let state = &mut self.toolchains.kinds[ix];
            let present = index
                .entries()
                .iter()
                .any(|e| crate::pack::kind_owns(state.kind, e));
            if present == state.present {
                continue;
            }
            state.present = present;
            if present {
                if state.discovery.is_none() {
                    let (kind, chosen) = (state.kind, state.chosen.clone());
                    let found = self.discover_toolchains(kind, chosen.as_deref(), cx);
                    self.toolchains.kinds[ix].discovery = Some(found);
                }
                if smart {
                    self.probe_toolchains(ix, cx);
                }
            }
            // A kind that follows the workspace's pin: the detected
            // toolchain from now on, and none again once its files go.
            self.apply_toolchain(ix);
            cx.notify();
        }
    }

    /// Runs the kind's probe on the background executor; the versions land
    /// in the status item and an open selector.
    fn probe_toolchains(&mut self, ix: usize, cx: &mut Context<Self>) {
        let state = &mut self.toolchains.kinds[ix];
        if state.probed || state.probing {
            return;
        }
        let Some(mut found) = state.discovery.clone() else {
            return;
        };
        state.probing = true;
        let kind = state.kind;
        let root = self.root.clone();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    (kind.probe)(&root, &mut found);
                    found
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let state = &mut this.toolchains.kinds[ix];
                state.probing = false;
                state.probed = true;
                // A toolchain added meanwhile stays.
                let mut found = found;
                if let Some(old) = &state.discovery {
                    for t in &old.toolchains {
                        if found.find(&t.key).is_none() {
                            found.toolchains.push(t.clone());
                        }
                    }
                }
                // The toolchain applied is now the one with a version;
                // the detected one may be another now its version is
                // known (a pin the `PATH`'s satisfies after all).
                let before = applied(
                    kind,
                    state.discovery.as_ref(),
                    state.chosen.as_deref(),
                    state.present,
                )
                .map(|t| t.key);
                state.discovery = Some(found);
                this.apply_toolchain(ix);
                let state = &this.toolchains.kinds[ix];
                let after = applied(
                    kind,
                    state.discovery.as_ref(),
                    state.chosen.as_deref(),
                    state.present,
                )
                .map(|t| t.key);
                if before != after {
                    this.restart_servers(cx);
                }
                this.refresh_toolchain_popup(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The kind the current context means: the active file's when it has
    /// one present, else the first present.
    fn toolchain_context(&self, cx: &App) -> Option<usize> {
        let active = self.active_editor().and_then(|e| e.read(cx).path(cx));
        let kinds = &self.toolchains.kinds;
        active
            .and_then(|p| {
                kinds
                    .iter()
                    .position(|k| k.present && crate::pack::kind_owns(k.kind, &p.to_string_lossy()))
            })
            .or_else(|| kinds.iter().position(|k| k.present))
    }

    /// M10: the Settings tool's Toolchains rows: each kind with a file in
    /// the workspace, and its toolchain's name in the status item's words.
    pub(crate) fn toolchain_rows(&self, _cx: &App) -> Vec<crate::settings_view::ToolchainRow> {
        self.toolchains
            .kinds
            .iter()
            .filter(|k| k.present)
            .map(|k| crate::settings_view::ToolchainRow {
                kind: k.kind.id,
                label: match &k.discovery {
                    Some(found) => status_words(k.kind, found, k.chosen.as_deref()).text,
                    None => k.kind.name.into(),
                },
            })
            .collect()
    }

    /// M10: "Edit in settings.json" in the Settings tool's workspace scope:
    /// the workspace's `.fleet/settings.json` with `key` in it (a list, as
    /// each such key is), the caret in its value; `toolchains` as the
    /// selector's link does it.
    pub(super) fn edit_workspace_settings(
        &mut self,
        key: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        if key == Some(setting::KEY) {
            self.edit_toolchains_setting(cx);
            return;
        }
        let empty = key.map(|k| (k, serde_json::Value::Array(Vec::new())));
        match weep_settings::workspace::prepare_edit(&self.root, empty) {
            Ok((path, at)) => {
                self.open_path(path, false, cx);
                if let (Some(at), Some(editor)) = (at, self.active_editor().cloned()) {
                    editor.update(cx, |e, cx| e.select_range(at..at, cx));
                }
                self.focus_active_editor(cx);
            }
            Err(e) => self.notify_error("Cannot open the workspace settings", format!("{e:#}"), cx),
        }
    }

    /// The status bar's toolchain item, while a file of a kind is in the
    /// workspace.
    pub(in crate::workspace) fn toolchain_status(&self, cx: &App) -> Option<ToolchainStatus> {
        let state = &self.toolchains.kinds[self.toolchain_context(cx)?];
        let found = state.discovery.as_ref()?;
        Some(status_words(state.kind, found, state.chosen.as_deref()))
    }

    /// A click on the status item: the selector.
    pub(in crate::workspace) fn toolchain_status_clicked(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_toolchain(&SelectToolchain, window, cx);
    }

    /// `select-toolchain`: Fleet's "Toolchains" selector for the current
    /// context's kind.
    fn select_toolchain(&mut self, _: &SelectToolchain, _: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.toolchain_context(cx) else {
            self.notify(
                Level::Info,
                "No toolchains",
                Some("No file in this workspace is of a language with toolchains".into()),
                cx,
            );
            return;
        };
        let state = &self.toolchains.kinds[ix];
        let kind = state.kind;
        let found = match &state.discovery {
            Some(found) => found.clone(),
            None => self.discover_toolchains(kind, state.chosen.as_deref(), cx),
        };
        let state = &mut self.toolchains.kinds[ix];
        state.discovery = Some(found.clone());
        let items = popup_items(kind, &found, state.chosen.as_deref());
        let add = format!("Add {} {}...", kind.name, kind.noun);
        let popup = cx.new(|cx| ToolchainPopup::new(add, items, cx));
        cx.subscribe(&popup, |this, popup, event: &ToolchainPopupEvent, cx| {
            if this.toolchains.popup.as_ref().map(|(p, _)| p) != Some(&popup) {
                return;
            }
            let (_, kind) = this.toolchains.popup.take().expect("checked");
            match event {
                ToolchainPopupEvent::Choose(key) => this.choose_toolchain(kind, key, cx),
                ToolchainPopupEvent::Missing(channel) => {
                    let line = weep_toolchain::kind(kind).map(|k| (k.install)(channel));
                    this.notify(
                        Level::Info,
                        format!("{channel} is not installed"),
                        Some(missing_words(line.as_deref())),
                        cx,
                    );
                }
                ToolchainPopupEvent::Add => {
                    this.ask_toolchain_folder(kind, cx);
                    cx.notify();
                    return;
                }
                ToolchainPopupEvent::EditSettings => {
                    match weep_toolchain::kind(kind).and_then(|k| k.list_key) {
                        Some(key) => this.edit_toolchain_list(key, cx),
                        None => this.edit_toolchains_setting(cx),
                    }
                    cx.notify();
                    return;
                }
                ToolchainPopupEvent::Cancel => {}
            }
            this.focus_active_editor(cx);
            cx.notify();
        })
        .detach();
        let handle = popup.read(cx).focus_handle(cx);
        self.toolchains.popup = Some((popup, kind.id));
        self.focus_later(handle, cx);
        self.probe_toolchains(ix, cx);
        cx.notify();
    }

    /// The open selector's rows again, after a probe.
    fn refresh_toolchain_popup(&mut self, cx: &mut Context<Self>) {
        let Some((popup, kind_id)) = self.toolchains.popup.clone() else {
            return;
        };
        let Some(state) = self.toolchains.kinds.iter().find(|k| k.kind.id == kind_id) else {
            return;
        };
        let Some(found) = &state.discovery else {
            return;
        };
        let items = popup_items(state.kind, found, state.chosen.as_deref());
        popup.update(cx, |p, cx| p.set_items(items, cx));
    }

    /// "Add Rust Toolchain...": its folder, asked in the prompt under the
    /// toolbar (deferred: the prompt wants the window).
    fn ask_toolchain_folder(&mut self, kind: &'static str, cx: &mut Context<Self>) {
        let window = self.window;
        let this = cx.entity();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                this.update(cx, |this, cx| {
                    this.open_prompt(
                        PromptKind::ToolchainFolder { kind },
                        "",
                        Vec::new(),
                        window,
                        cx,
                    )
                })
            });
        });
    }

    /// The prompt's folder: a toolchain of `kind` there is added and chosen.
    pub(super) fn add_toolchain_folder(
        &mut self,
        kind_id: &'static str,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        if text.trim().is_empty() {
            return;
        }
        let Some(ix) = self
            .toolchains
            .kinds
            .iter()
            .position(|k| k.kind.id == kind_id)
        else {
            return;
        };
        let kind = self.toolchains.kinds[ix].kind;
        let folder = typed_folder(text, &self.root);
        let Some(toolchain) = (kind.from_folder)(&folder) else {
            self.notify_error(
                &format!("No {} {} there", kind.name, kind.noun.to_lowercase()),
                no_toolchain_words(kind, &folder),
                cx,
            );
            return;
        };
        let key = toolchain.key.clone();
        let state = &mut self.toolchains.kinds[ix];
        let found = state.discovery.get_or_insert_with(Discovery::default);
        if found.find(&key).is_none() {
            found.toolchains.push(toolchain);
        }
        state.probed = false;
        self.choose_toolchain(kind_id, &key, cx);
        self.probe_toolchains(ix, cx);
    }

    /// "Edit in settings.json": the workspace's `.fleet/settings.json` with
    /// the `toolchains` key in it, opened at its brackets.
    fn edit_toolchains_setting(&mut self, cx: &mut Context<Self>) {
        match setting::prepare_workspace_edit(&self.root) {
            Ok((path, at)) => {
                self.open_path(path, false, cx);
                if let (Some(at), Some(editor)) = (at, self.active_editor().cloned()) {
                    editor.update(cx, |e, cx| e.select_range(at..at, cx));
                }
                self.focus_active_editor(cx);
            }
            Err(e) => self.notify_error("Cannot open the workspace settings", format!("{e:#}"), cx),
        }
    }

    /// "Edit in settings.json" for a kind with a list key of its own
    /// (Fleet's `nodejs.interpreters`): the user's settings file, as
    /// Fleet's link opens it, with the key in it and the caret in its
    /// brackets. A file without the key gets it as an edit in the editor,
    /// not on disk: nothing is saved that the user did not save.
    fn edit_toolchain_list(&mut self, key: &'static str, cx: &mut Context<Self>) {
        self.open_own_file(settings::settings_file(cx), "{\n}\n", cx);
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let text = editor.read(cx).document.read(cx).buffer.text();
        let caret = match list_key_insert(&text, key) {
            Some((at, insert, caret)) => {
                editor.update(cx, |e, cx| e.replace_range(at..at, &insert, cx));
                Some(caret)
            }
            None => weep_settings::workspace::key_offset(&text, key),
        };
        if let Some(at) = caret {
            editor.update(cx, |e, cx| e.select_range(at..at, cx));
        }
        self.focus_active_editor(cx);
    }

    /// A row was chosen: written to the workspace's settings, applied, the
    /// servers restarted.
    fn choose_toolchain(&mut self, kind_id: &str, key: &str, cx: &mut Context<Self>) {
        let Some(ix) = self
            .toolchains
            .kinds
            .iter()
            .position(|k| k.kind.id == kind_id)
        else {
            return;
        };
        let user = Self::settings(cx).toolchains();
        let user_key = setting::key_of(&user, kind_id).map(str::to_string);
        let state = &self.toolchains.kinds[ix];
        let detected = state.discovery.as_ref().and_then(|d| d.detected.clone());
        let entry = entry_for(key, user_key.as_deref(), detected.as_deref());
        let here = entry.is_some();
        if here == state.chosen_here && entry.clone().or(user_key.clone()) == state.chosen {
            return;
        }
        if let Err(e) = setting::write_workspace(&self.root, kind_id, entry.as_deref()) {
            self.notify_error("Cannot save the toolchain", format!("{e:#}"), cx);
            return;
        }
        let chosen = entry.or(user_key);
        let state = &mut self.toolchains.kinds[ix];
        state.chosen_here = here;
        state.chosen = chosen.clone();
        self.apply_toolchain(ix);
        self.restart_servers(cx);
        cx.notify();
    }

    pub(super) fn toolchain_overlays(&self) -> Option<AnyElement> {
        self.toolchains
            .popup
            .as_ref()
            .map(|(p, _)| p.clone().into_any_element())
    }
}

/// The toolchain actions on the workspace's root.
pub(in crate::workspace) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::select_toolchain))
}

#[cfg(test)]
mod tests {
    use super::*;
    use weep_toolchain::Toolchain;

    fn found() -> Discovery {
        let t = |key: &str, version: Option<&str>, cargo: &str| Toolchain {
            kind: "rust",
            key: key.into(),
            name: key.into(),
            version: version.map(Into::into),
            tools: vec![("cargo".into(), PathBuf::from(cargo))],
            ..Toolchain::default()
        };
        Discovery {
            toolchains: vec![
                t(
                    "stable-x86_64-unknown-linux-gnu",
                    Some("1.100.0"),
                    "/r/stable/bin/cargo",
                ),
                t("PATH", Some("1.95.0"), "/usr/bin/cargo"),
            ],
            detected: Some("PATH".into()),
            reason: Some("PATH".into()),
            missing: None,
        }
    }

    #[test]
    fn the_status_item_is_the_name_and_the_version() {
        let kind = weep_toolchain::kind("rust").unwrap();
        let s = status_words(kind, &found(), None);
        assert_eq!(s.text.as_ref(), "Rust 1.95.0");
        assert_eq!(s.tooltip.as_ref(), "Select Rust Toolchain...");
        let s = status_words(kind, &found(), Some("stable-x86_64-unknown-linux-gnu"));
        assert_eq!(s.text.as_ref(), "Rust 1.100.0");
        let s = status_words(kind, &found(), Some("nightly"));
        assert_eq!(s.text.as_ref(), "Rust: not found");
        let s = status_words(kind, &Discovery::default(), None);
        assert_eq!(s.text.as_ref(), "No Rust toolchain");
    }

    #[test]
    fn the_rows_check_the_one_in_use() {
        let kind = weep_toolchain::kind("rust").unwrap();
        let items = popup_items(kind, &found(), None);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].name, "Rust 1.100.0");
        assert_eq!(items[0].path, "/r/stable/bin/cargo");
        assert!(!items[0].current && items[1].current);
        let mut missing = found();
        missing.missing = Some("1.70.0".into());
        missing.reason = Some("rust-toolchain.toml".into());
        let items = popup_items(kind, &missing, Some("stable-x86_64-unknown-linux-gnu"));
        assert!(items[0].current);
        assert_eq!(items[2].name, "Rust 1.70.0");
        assert!(items[2].missing && items[2].path.contains("rust-toolchain.toml"));
    }

    #[test]
    fn choosing_the_default_writes_no_entry() {
        assert_eq!(entry_for("PATH", None, Some("PATH")), None);
        assert_eq!(
            entry_for("stable", None, Some("PATH")).as_deref(),
            Some("stable")
        );
        // The user's own choice is what the workspace falls back to.
        assert_eq!(
            entry_for("PATH", Some("stable"), Some("PATH")).as_deref(),
            Some("PATH")
        );
        assert_eq!(entry_for("stable", Some("stable"), Some("PATH")), None);
    }

    #[test]
    fn a_typed_folder() {
        let root = Path::new("/w");
        assert_eq!(
            typed_folder(" /opt/rust ", root),
            PathBuf::from("/opt/rust")
        );
        assert_eq!(typed_folder("tc", root), PathBuf::from("/w/tc"));
        if let Some(home) = weep_toolchain::home() {
            assert_eq!(typed_folder("~/rust", root), home.join("rust"));
        }
    }

    /// M12: what the selector says of a kind is the kind's own.
    #[test]
    fn a_kinds_words_are_its_own() {
        let kind = crate::pack::toolchain_kinds()[0];
        assert_eq!(
            missing_words(Some(&(kind.install)("nightly"))),
            "WEEP installs no toolchain. To install it: rustup toolchain install nightly"
        );
        assert_eq!(missing_words(None), "WEEP installs no toolchain.");
        assert_eq!(
            no_toolchain_words(kind, Path::new("/opt/x")),
            "/opt/x holds no bin/cargo or bin/rustc"
        );
        // Another kind's: its own programs, line and noun (the web
        // pack's Node.js, in Fleet's words).
        let node = weep_toolchain::kind("node").unwrap();
        assert_eq!(
            no_toolchain_words(node, Path::new("/n")),
            "/n holds no bin/node"
        );
        let none = status_words(node, &Discovery::default(), None);
        assert_eq!(none.text.as_ref(), "No Node.js interpreter");
        assert_eq!(none.tooltip.as_ref(), "Select Node.js Interpreter...");
        assert!((node.install)("22").starts_with("nvm install 22"));
        let found = Discovery {
            toolchains: vec![Toolchain {
                kind: "node",
                key: "PATH".into(),
                version: Some("24.22.3".into()),
                tools: vec![("node".into(), PathBuf::from("/usr/bin/node"))],
                ..Toolchain::default()
            }],
            detected: Some("PATH".into()),
            ..Discovery::default()
        };
        // Fleet's item: "Node.js 24.22.3".
        assert_eq!(
            status_words(node, &found, None).text.as_ref(),
            "Node.js 24.22.3"
        );
        let items = popup_items(node, &found, None);
        assert_eq!(
            (items[0].name.as_str(), items[0].path.as_str()),
            ("Node.js 24.22.3", "/usr/bin/node")
        );
    }

    /// A kind whose programs do not read the workspace's pin gets the
    /// detected toolchain where nothing is chosen, but only with a file
    /// of the kind in the workspace; Rust's never does.
    #[test]
    fn the_detected_toolchain_is_applied_for_a_kind_that_follows_the_pin() {
        let node = weep_toolchain::kind("node").unwrap();
        let rust = weep_toolchain::kind("rust").unwrap();
        let t = |key: &str| Toolchain {
            key: key.into(),
            ..Toolchain::default()
        };
        let found = Discovery {
            toolchains: vec![t("PATH"), t("nvm:20.11.0")],
            detected: Some("nvm:20.11.0".into()),
            ..Discovery::default()
        };
        let key = |kind, chosen: Option<&str>, present| {
            applied(kind, Some(&found), chosen, present).map(|t| t.key)
        };
        assert_eq!(key(node, None, true).as_deref(), Some("nvm:20.11.0"));
        assert_eq!(key(node, None, false), None, "quiet until a file is there");
        assert_eq!(key(node, Some("PATH"), true).as_deref(), Some("PATH"));
        assert_eq!(key(node, Some("PATH"), false).as_deref(), Some("PATH"));
        assert_eq!(key(node, Some("gone"), true), None);
        assert_eq!(key(rust, None, true), None, "rustup's proxies read the pin");
        assert_eq!(key(rust, Some("PATH"), true).as_deref(), Some("PATH"));
        assert_eq!(applied(node, None, None, true), None);
    }

    #[test]
    fn fleets_interpreters_key_lists_paths() {
        let value = serde_json::json!([
            "/opt/node-22/bin/node",
            {"path": " ~/node "},
            {"name": "no path"},
            "",
            7
        ]);
        assert_eq!(
            listed_paths(Some(&value)),
            [
                PathBuf::from("/opt/node-22/bin/node"),
                PathBuf::from("~/node")
            ]
        );
        assert!(listed_paths(None).is_empty());
        assert!(listed_paths(Some(&serde_json::json!("x"))).is_empty());
        assert_eq!(
            weep_toolchain::kind("node").unwrap().list_key,
            Some("nodejs.interpreters")
        );
        assert_eq!(weep_toolchain::kind("rust").unwrap().list_key, None);
    }

    #[test]
    fn the_list_key_goes_into_the_settings_text_as_an_edit() {
        let key = "nodejs.interpreters";
        let apply = |text: &str| {
            let (at, insert, caret) = list_key_insert(text, key)?;
            let mut chars: Vec<char> = text.chars().collect();
            chars.splice(at..at, insert.chars());
            let out: String = chars.iter().collect();
            let before: String = chars[..caret].iter().collect();
            Some((out, before.ends_with('[')))
        };
        assert_eq!(
            apply("{\n}\n"),
            Some(("{\n  \"nodejs.interpreters\": []\n}\n".to_string(), true))
        );
        assert_eq!(
            apply("{\n  \"theme\": \"dark\"\n}\n"),
            Some((
                "{\n  \"nodejs.interpreters\": [],\n  \"theme\": \"dark\"\n}\n".to_string(),
                true
            ))
        );
        // Chars, not bytes, before the brace.
        assert!(
            apply("// für\n{}").is_some_and(|(out, caret)| out.starts_with("// für\n{\n") && caret)
        );
        // There already, or no object: nothing to insert.
        assert_eq!(apply("{\"nodejs.interpreters\": [\"/x\"]}"), None);
        assert_eq!(apply(""), None);
    }
}
