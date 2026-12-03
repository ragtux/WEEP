//! The linter in the workspace (M9, the lsp lane; `docs/rust-tools.md`):
//! rust-analyzer's check on save (flycheck) shown and steered.
//!
//! - **State**: the client keeps it from the check's progress
//!   (`Client::flycheck`, `weep_lsp::flycheck`). That progress is left out
//!   of the server's indexing progress (`server_event` in `smart.rs`), so a
//!   check does not make the lightning say "starting".
//! - **Status bar**: [`Workspace::linter_status`] draws the item left of the
//!   line ending in both skins: the linter's name (`cargo check` or
//!   `Clippy`), `checking <crate>` while a check runs, `off` when the check
//!   on save is off. A click opens [`Workspace::linter_status_clicked`]'s
//!   menu: run, cancel, the choice of command, the check on save.
//! - **Actions**: `weep/linter/run` and `weep/linter/cancel`
//!   (`rust-analyzer/runFlycheck`, `cancelFlycheck`); `weep/linter/use-check`
//!   and `weep/linter/use-clippy` write Fleet's own key
//!   `rust-analyzer.check.command`, which reaches the running server
//!   through [`Workspace::rust_analyzer_config_changed`].
//! - **Settings reaching a running server**: every change to the settings
//!   (WEEP's writes and edits of the file alike) compares each server's
//!   configuration with the one the settings make now and, when it
//!   differs, sends it (`Client::set_config`: `didChangeConfiguration`, then
//!   the server asks `workspace/configuration`, answered on the next poll,
//!   which its own request wakes). rust-analyzer takes the new values
//!   without a restart.

use super::*;
use weep_lsp::flycheck::{self as fc, CancelFlycheck, RunFlycheck, RunFlycheckParams};

/// What the status bar says about the linter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::workspace) struct LinterStatus {
    /// The item's words ("Clippy", "cargo check: checking app (bin)").
    pub text: SharedString,
    /// The words of its tooltip.
    pub tooltip: SharedString,
}

/// The linter's name for a `check.command` value.
pub(in crate::workspace) fn linter_name(command: &str) -> String {
    match command.trim() {
        "check" | "" => "cargo check".into(),
        "clippy" => "Clippy".into(),
        other => format!("cargo {other}"),
    }
}

/// The longest crate name the item shows before an ellipsis (an estimate:
/// the status bar's items are short).
const CRATE_CHARS: usize = 24;

/// The status item's words: `running` is the crate being checked (`Some("")`
/// before the first is reported) when a check runs.
pub(in crate::workspace) fn linter_words(
    command: &str,
    on_save: bool,
    running: Option<&str>,
) -> LinterStatus {
    let name = linter_name(command);
    let (text, tooltip) = match running {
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
            (
                text,
                format!("rust-analyzer is running {}", command_line(command)),
            )
        }
        None if !on_save => (
            format!("{name}: off"),
            "The check on save is off. Click to run it or turn it on".to_string(),
        ),
        None => (
            name,
            format!(
                "rust-analyzer runs {} on save. Click for the linter's options",
                command_line(command)
            ),
        ),
    };
    LinterStatus {
        text: text.into(),
        tooltip: tooltip.into(),
    }
}

fn command_line(command: &str) -> String {
    format!("cargo {}", command.trim())
}

impl Workspace {
    /// The running rust-analyzer, when there is one and it is ready.
    fn linter_server(&self) -> Option<usize> {
        self.smart
            .servers
            .iter()
            .position(|s| s.row.rust_analyzer && s.ready && !s.exited)
    }

    /// The status bar's linter item, while a Rust server runs.
    pub(in crate::workspace) fn linter_status(&self, _cx: &App) -> Option<LinterStatus> {
        if !self.smart.enabled {
            return None;
        }
        let server = &self.smart.servers[self.linter_server()?];
        let config = server.client.config();
        let status = server.client.flycheck();
        let running = status
            .running()
            .next()
            .map(|(_, r)| r.current.clone().unwrap_or_default());
        Some(linter_words(
            &fc::command(config),
            fc::on_save(config),
            running.as_deref(),
        ))
    }

    /// A click on the status bar's linter item, at `position` in the window:
    /// its menu.
    pub(in crate::workspace) fn linter_status_clicked(
        &mut self,
        position: Point<Pixels>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.linter_server() else {
            return;
        };
        let client = &self.smart.servers[ix].client;
        let running = client.flycheck().is_running();
        let command = fc::command(client.config());
        let on_save = fc::on_save(client.config());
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
        entries.extend(row("weep/linter/cancel", running, cx));
        entries.push(MenuEntry::Separator);
        entries.extend(row("weep/linter/use-check", command != "check", cx));
        entries.extend(row("weep/linter/use-clippy", command != "clippy", cx));
        entries.push(MenuEntry::Separator);
        let ws = cx.entity().downgrade();
        let label = if on_save {
            "Turn Off the Check on Save"
        } else {
            "Turn On the Check on Save"
        };
        entries.push(MenuEntry::custom(label, move |_, cx| {
            crate::settings::set_value("rust-analyzer.checkOnSave", Value::Bool(!on_save), cx);
            let _ = ws.update(cx, |this, cx| this.rust_analyzer_config_changed(cx));
        }));
        self.open_menu(entries, position, None, cx);
    }

    /// The settings may have changed: each server whose configuration
    /// differs from what they make now is told (`Client::set_config`). Also
    /// for whoever writes a `rust-analyzer.*` key (the Cargo tool's feature
    /// check boxes); a call that changes nothing sends nothing.
    pub(in crate::workspace) fn rust_analyzer_config_changed(&mut self, cx: &mut Context<Self>) {
        // The workspace's settings: its own file's keys over the user's.
        let settings = crate::settings::for_root(cx, &self.root).values().clone();
        let mut changed = false;
        // M11: every server's own keys, as its row names them.
        for server in self.smart.servers.iter_mut().filter(|s| !s.exited) {
            let config = weep_lsp::servers::config(server.row, &settings);
            let sections = weep_lsp::servers::sections(server.row, &settings);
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
        cx.observe_global::<AppSettings>(Self::rust_analyzer_config_changed)
            .detach();
    }

    /// `weep/linter/run`: check now, the active Rust file's workspace or all.
    fn linter_run(&mut self, _: &LinterRun, _: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.linter_server() else {
            return;
        };
        let document = self
            .active_editor()
            .and_then(|e| e.read(cx).path(cx))
            .filter(|p| self.smart.servers[ix].open.contains_key(p))
            .and_then(|p| weep_lsp::uri(&p))
            .map(|uri| lsp::TextDocumentIdentifier { uri });
        self.smart.servers[ix]
            .client
            .notify::<RunFlycheck>(RunFlycheckParams {
                text_document: document,
            });
        cx.notify();
    }

    /// `weep/linter/cancel`: stop the check that is running.
    fn linter_cancel(&mut self, _: &LinterCancel, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.linter_server() {
            self.smart.servers[ix].client.notify::<CancelFlycheck>(());
            cx.notify();
        }
    }

    /// `weep/linter/use-check`: `rust-analyzer.check.command` becomes `check`.
    fn linter_use_check(&mut self, _: &LinterUseCheck, _: &mut Window, cx: &mut Context<Self>) {
        self.set_check_command("check", cx);
    }

    /// `weep/linter/use-clippy`: `rust-analyzer.check.command` becomes `clippy`.
    fn linter_use_clippy(&mut self, _: &LinterUseClippy, _: &mut Window, cx: &mut Context<Self>) {
        self.set_check_command("clippy", cx);
    }

    fn set_check_command(&mut self, command: &str, cx: &mut Context<Self>) {
        crate::settings::set_value(
            "rust-analyzer.check.command",
            Value::String(command.into()),
            cx,
        );
        self.rust_analyzer_config_changed(cx);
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

    #[test]
    fn the_status_names_the_linter_and_what_it_does() {
        let idle = linter_words("check", true, None);
        assert_eq!(idle.text.as_ref(), "cargo check");
        assert!(idle.tooltip.contains("cargo check on save"));
        let clippy = linter_words("clippy", true, Some("app (bin)"));
        assert_eq!(clippy.text.as_ref(), "Clippy: checking app (bin)");
        assert_eq!(
            linter_words("clippy", true, Some("")).text.as_ref(),
            "Clippy: checking…"
        );
        assert_eq!(
            linter_words("check", false, None).text.as_ref(),
            "cargo check: off"
        );
        // A check run by hand while the on-save one is off says so.
        assert_eq!(
            linter_words("check", false, Some("x (lib)")).text.as_ref(),
            "cargo check: checking x (lib)"
        );
        let long = linter_words("check", true, Some("a-very-long-crate-name-indeed (lib)"));
        assert!(long.text.ends_with('…'));
        assert_eq!(linter_name("build"), "cargo build");
    }
}
