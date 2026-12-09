//! The checker in the workspace (M9 as the linter, the lsp lane; M12 for
//! any language's; `docs/rust-tools.md`): what a server runs over the
//! project beside its own analysis, shown and steered. With Rust that is
//! rust-analyzer's check on save (flycheck).
//!
//! - **The slot**: a language's row names its checker
//!   (`weep_lang::Language::checker`, found through `pack::checker` as a
//!   `weep_lsp::checker::Checker`), and the item shows while a language
//!   that has one is present in the workspace and the checker's server
//!   runs: the active file's language's first, else the first present.
//!   Nothing here names a checker.
//! - **State**: the checker reads it off its server's client
//!   (`Checker::state`). Flycheck's comes from the check's progress
//!   (`Client::flycheck`, `weep_lsp::flycheck`), which is left out of the
//!   server's indexing progress (`server_event` in `smart.rs`), so a check
//!   does not make the lightning say "starting".
//! - **Status bar**: [`Workspace::linter_status`] draws the item left of the
//!   line ending in both skins: the checker's name (`cargo check` or
//!   `Clippy`), `checking <crate>` while a check runs, `off` when the check
//!   on save is off. A click opens [`Workspace::linter_status_clicked`]'s
//!   menu: run, cancel, the choice of command, the check on save.
//! - **Actions**: `weep/linter/run` and `weep/linter/cancel`
//!   (`Checker::run`, `Checker::cancel`; flycheck:
//!   `rust-analyzer/runFlycheck`, `cancelFlycheck`); an action that
//!   chooses a command (`weep/linter/use-check`, `weep/linter/use-clippy`,
//!   the checker's `commands`) writes the checker's own key (Fleet's
//!   `rust-analyzer.check.command`), which reaches the running server
//!   through [`Workspace::server_config_changed`].
//! - **Settings reaching a running server**: every change to the settings
//!   (WEEP's writes and edits of the file alike) compares each server's
//!   configuration with the one the settings make now and, when it
//!   differs, sends it (`Client::set_config`: `didChangeConfiguration`, then
//!   the server asks `workspace/configuration`, answered on the next poll,
//!   which its own request wakes). rust-analyzer takes the new values
//!   without a restart.

use super::*;
use weep_lsp::checker::{Checker, State};

/// What the status bar says about the checker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::workspace) struct LinterStatus {
    /// The item's words ("Clippy", "cargo check: checking app (bin)").
    pub text: SharedString,
    /// The words of its tooltip.
    pub tooltip: SharedString,
}

/// The longest name of what is checked the item shows before an ellipsis
/// (an estimate: the status bar's items are short).
const CRATE_CHARS: usize = 24;

/// The status item's words for a checker's state; `server` is the name of
/// the server that runs it.
pub(in crate::workspace) fn linter_words(state: &State, server: &str) -> LinterStatus {
    let name = &state.name;
    let line = &state.line;
    let (text, tooltip) = match state.running.as_deref() {
        Some(current) => {
            let current = current.trim();
            let text = if current.is_empty() {
                format!("{name}: checking…")
            } else if current.chars().count() > CRATE_CHARS {
                let cut: String = current.chars().take(CRATE_CHARS - 1).collect();
                format!("{name}: checking {cut}…")
            } else {
                format!("{name}: checking {current}")
            };
            (text, format!("{server} is running {line}"))
        }
        None if !state.on_save => (
            format!("{name}: off"),
            "The check on save is off. Click to run it or turn it on".to_string(),
        ),
        None => (
            name.clone(),
            format!("{server} runs {line} on save. Click for the linter's options"),
        ),
    };
    LinterStatus {
        text: text.into(),
        tooltip: tooltip.into(),
    }
}

/// Which of `candidates` (a checker's language and whether its server
/// runs, in the table's order) the item is for: the active file's
/// language's when its server runs, else the first whose server does.
pub(in crate::workspace) fn checker_for(
    candidates: &[(&str, bool)],
    active: Option<&str>,
) -> Option<usize> {
    let running = |want: Option<&str>| {
        candidates
            .iter()
            .position(|(language, runs)| *runs && want.is_none_or(|w| w == *language))
    };
    active
        .and_then(|language| running(Some(language)))
        .or_else(|| running(None))
}

impl Workspace {
    /// The checker the item is for and its running server, when a language
    /// present has one and its server is ready.
    fn linter_server(&self, cx: &App) -> Option<(usize, &'static Checker)> {
        let found: Vec<(
            &'static weep_lang::Language,
            &'static Checker,
            Option<usize>,
        )> = self
            .present
            .checkers()
            .map(|(language, checker)| {
                let server = self
                    .smart
                    .servers
                    .iter()
                    .position(|s| s.row.id == checker.server && s.ready && !s.exited);
                (language, checker, server)
            })
            .collect();
        let candidates: Vec<(&str, bool)> = found
            .iter()
            .map(|(language, _, server)| (language.id, server.is_some()))
            .collect();
        let active = self
            .active_editor()
            .and_then(|e| e.read(cx).path(cx))
            .and_then(|p| weep_lang::of_path(&p))
            .map(|row| row.id);
        let (_, checker, server) = found.get(checker_for(&candidates, active)?)?;
        Some(((*server)?, checker))
    }

    /// The status bar's checker item, while a language present has a
    /// checker and its server runs.
    pub(in crate::workspace) fn linter_status(&self, cx: &App) -> Option<LinterStatus> {
        if !self.smart.enabled {
            return None;
        }
        let (ix, checker) = self.linter_server(cx)?;
        let server = &self.smart.servers[ix];
        Some(linter_words(
            &(checker.state)(&server.client),
            server.row.name,
        ))
    }

    /// A click on the status bar's checker item, at `position` in the
    /// window: its menu.
    pub(in crate::workspace) fn linter_status_clicked(
        &mut self,
        position: Point<Pixels>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((ix, checker)) = self.linter_server(cx) else {
            return;
        };
        let state = (checker.state)(&self.smart.servers[ix].client);
        let row = |id: &str, enabled: bool, cx: &App| {
            MenuEntry::action(id, cx).map(|mut e| {
                if let MenuEntry::Item(item) = &mut e {
                    item.enabled = enabled;
                }
                e
            })
        };
        let mut entries: Vec<MenuEntry> = Vec::new();
        entries.extend(row("weep/linter/run", true, cx));
        entries.extend(row("weep/linter/cancel", state.running.is_some(), cx));
        entries.push(MenuEntry::Separator);
        for command in checker.commands {
            entries.extend(row(command.action, state.command != command.value, cx));
        }
        if !checker.commands.is_empty() {
            entries.push(MenuEntry::Separator);
        }
        let ws = cx.entity().downgrade();
        let on_save = state.on_save;
        let label = if on_save {
            "Turn Off the Check on Save"
        } else {
            "Turn On the Check on Save"
        };
        let key = checker.on_save_key;
        entries.push(MenuEntry::custom(label, move |_, cx| {
            crate::settings::set_value(key, Value::Bool(!on_save), cx);
            let _ = ws.update(cx, |this, cx| this.server_config_changed(cx));
        }));
        self.open_menu(entries, position, None, cx);
    }

    /// The settings may have changed: each server whose configuration
    /// differs from what they make now is told (`Client::set_config`). Also
    /// for whoever writes a server's key (the build tool's tool's check
    /// boxes); a call that changes nothing sends nothing.
    pub(in crate::workspace) fn server_config_changed(&mut self, cx: &mut Context<Self>) {
        // The workspace's settings: its own file's keys over the user's,
        // what downloads the user's alone (`servers::USER_ONLY`).
        let settings = crate::settings::for_root(cx, &self.root).values().clone();
        let user = Self::settings(cx).values().clone();
        let mut changed = false;
        // M11: every server's own keys, as its row names them.
        for server in self.smart.servers.iter_mut().filter(|s| !s.exited) {
            let (mut config, sections) = weep_lsp::servers::trusted(server.row, &settings, &user);
            // The web pack's step 7: a TypeScript server's plugins stay.
            Self::keep_plugins(server, &mut config);
            if server.client.config() != &config || server.client.sections() != sections {
                server.client.set_sections(sections);
                server.client.set_config(config);
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    /// Follows the settings from now on (`watch_inlay_hints` starts it).
    pub(in crate::workspace) fn watch_server_config(&mut self, cx: &mut Context<Self>) {
        cx.observe_global::<AppSettings>(Self::server_config_changed)
            .detach();
    }

    /// `weep/linter/run`: check now, the active file's project or all.
    fn linter_run(&mut self, _: &LinterRun, _: &mut Window, cx: &mut Context<Self>) {
        let Some((ix, checker)) = self.linter_server(cx) else {
            cx.propagate();
            return;
        };
        let document = self
            .active_editor()
            .and_then(|e| e.read(cx).path(cx))
            .filter(|p| self.smart.servers[ix].open.contains_key(p))
            .and_then(|p| weep_lsp::uri(&p))
            .map(|uri| lsp::TextDocumentIdentifier { uri });
        (checker.run)(&mut self.smart.servers[ix].client, document);
        cx.notify();
    }

    /// `weep/linter/cancel`: stop the check that is running.
    fn linter_cancel(&mut self, _: &LinterCancel, _: &mut Window, cx: &mut Context<Self>) {
        match self.linter_server(cx) {
            Some((ix, checker)) => {
                (checker.cancel)(&mut self.smart.servers[ix].client);
                cx.notify();
            }
            None => cx.propagate(),
        }
    }

    /// `weep/linter/use-check`: the checker's command becomes the one the
    /// action chooses (flycheck: `rust-analyzer.check.command`, `check`).
    fn linter_use_check(&mut self, _: &LinterUseCheck, _: &mut Window, cx: &mut Context<Self>) {
        self.set_check_command("weep/linter/use-check", cx);
    }

    /// `weep/linter/use-clippy`: as above (`clippy`).
    fn linter_use_clippy(&mut self, _: &LinterUseClippy, _: &mut Window, cx: &mut Context<Self>) {
        self.set_check_command("weep/linter/use-clippy", cx);
    }

    /// Writes the command `action` chooses for the checker of a language
    /// present that offers it; with none, the action is not this
    /// workspace's.
    fn set_check_command(&mut self, action: &str, cx: &mut Context<Self>) {
        let chosen = self.present.checkers().find_map(|(_, checker)| {
            let command = checker.commands.iter().find(|c| c.action == action)?;
            Some((checker.command_key, command.value))
        });
        let Some((key, value)) = chosen else {
            cx.propagate();
            return;
        };
        crate::settings::set_value(key, Value::String(value.into()), cx);
        self.server_config_changed(cx);
    }
}

/// The linter's actions on the workspace's root.
pub(in crate::workspace) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::linter_run))
        .on_action(cx.listener(Workspace::linter_cancel))
        .on_action(cx.listener(Workspace::linter_use_check))
        .on_action(cx.listener(Workspace::linter_use_clippy))
}

#[cfg(test)]
mod tests {
    use super::*;
    use weep_lsp::checker::flycheck_name;

    /// Flycheck's state for a `check.command`.
    fn state(command: &str, on_save: bool, running: Option<&str>) -> State {
        State {
            name: flycheck_name(command),
            line: format!("cargo {command}"),
            command: command.into(),
            on_save,
            running: running.map(str::to_string),
        }
    }

    fn words(command: &str, on_save: bool, running: Option<&str>) -> LinterStatus {
        linter_words(&state(command, on_save, running), "rust-analyzer")
    }

    #[test]
    fn the_status_names_the_linter_and_what_it_does() {
        let idle = words("check", true, None);
        assert_eq!(idle.text.as_ref(), "cargo check");
        assert_eq!(
            idle.tooltip.as_ref(),
            "rust-analyzer runs cargo check on save. Click for the linter's options"
        );
        let clippy = words("clippy", true, Some("app (bin)"));
        assert_eq!(clippy.text.as_ref(), "Clippy: checking app (bin)");
        assert_eq!(
            clippy.tooltip.as_ref(),
            "rust-analyzer is running cargo clippy"
        );
        assert_eq!(
            words("clippy", true, Some("")).text.as_ref(),
            "Clippy: checking…"
        );
        assert_eq!(
            words("check", false, None).text.as_ref(),
            "cargo check: off"
        );
        // A check run by hand while the on-save one is off says so.
        assert_eq!(
            words("check", false, Some("x (lib)")).text.as_ref(),
            "cargo check: checking x (lib)"
        );
        let long = words("check", true, Some("a-very-long-crate-name-indeed (lib)"));
        assert!(long.text.ends_with('…'));
    }

    /// The second user: another language's checker fills the same item.
    #[test]
    fn another_checker_fills_the_same_item() {
        let eslint = State {
            name: "ESLint".into(),
            line: "eslint .".into(),
            command: String::new(),
            on_save: true,
            running: None,
        };
        let idle = linter_words(&eslint, "ESLint server");
        assert_eq!(idle.text.as_ref(), "ESLint");
        assert!(idle
            .tooltip
            .starts_with("ESLint server runs eslint . on save"));
        // Which language's: the active file's while its server runs, else
        // the first that does; none while no server runs.
        let both = [("rust", true), ("typescript", true)];
        assert_eq!(checker_for(&both, Some("typescript")), Some(1));
        assert_eq!(checker_for(&both, Some("markdown")), Some(0));
        assert_eq!(checker_for(&both, None), Some(0));
        let one = [("rust", false), ("typescript", true)];
        assert_eq!(checker_for(&one, Some("rust")), Some(1));
        assert_eq!(checker_for(&[("rust", false)], Some("rust")), None);
        assert_eq!(checker_for(&[], None), None);
    }
}
