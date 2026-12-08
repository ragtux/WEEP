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
    let tooltip: SharedString = format!("Select {} Toolchain...", kind.name).into();
    let text = if found.chosen_missing(chosen) {
        format!("{}: not found", kind.name)
    } else {
        match found.effective(chosen) {
            Some(t) => display_name(kind, t.version.as_deref()),
            None => format!("No {} toolchain", kind.name),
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
            weep_toolchain::activate(&self.root, kind.id, None);
            return;
        };
        // Files only: fast enough to apply before the first server starts.
        let found = match state.discovery.take() {
            Some(d) if d.find(&key).is_some() => d,
            _ => kind.discover_with(&self.root, Some(&key)),
        };
        let toolchain = found.find(&key).cloned();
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
                    state.discovery = Some(
                        state
                            .kind
                            .discover_with(&self.root, state.chosen.as_deref()),
                    );
                }
                if smart {
                    self.probe_toolchains(ix, cx);
                }
            }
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
                // The choice applied keeps its toolchain (now with a version).
                if let Some(key) = &state.chosen {
                    if let Some(t) = found.find(key) {
                        weep_toolchain::activate(&this.root, kind.id, Some(t.clone()));
                    }
                }
                state.discovery = Some(found);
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
        let root = self.root.clone();
        let state = &mut self.toolchains.kinds[ix];
        let kind = state.kind;
        let found = state
            .discovery
            .get_or_insert_with(|| kind.discover_with(&root, state.chosen.as_deref()))
            .clone();
        let items = popup_items(kind, &found, state.chosen.as_deref());
        let add = format!("Add {} Toolchain...", kind.name);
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
                    this.edit_toolchains_setting(cx);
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
                &format!("No {} toolchain there", kind.name),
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
        let toolchain = chosen
            .as_deref()
            .and_then(|k| state.discovery.as_ref()?.find(k).cloned());
        weep_toolchain::activate(&self.root, kind_id, toolchain);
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
        // Another kind's: its own programs and line.
        let node = Kind {
            id: "node",
            name: "Node.js",
            programs: &["node"],
            install: |version| format!("nvm install {version}"),
            ..*kind
        };
        assert_eq!(
            no_toolchain_words(&node, Path::new("/n")),
            "/n holds no bin/node"
        );
        assert_eq!(
            status_words(&node, &Discovery::default(), None)
                .text
                .as_ref(),
            "No Node.js toolchain"
        );
        assert_eq!((node.install)("22"), "nvm install 22");
    }
}
