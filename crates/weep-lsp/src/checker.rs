//! A language's checker, by the name the language table gives it
//! (`weep_lang::Language::checker`; `docs/roadmap.md`, M12): what a server
//! runs over the project beside its own analysis (a check on save, a
//! linter), as the status bar's item and its menu ask for it. One of the
//! three slots every IDE fills per language ("The fact that sorts
//! everything"); rust-analyzer's flycheck ([`crate::flycheck`]) is the
//! first to fill it.
//!
//! A [`Checker`] says which server's row runs it, reads its [`State`] off
//! that server's client, starts and stops it, and names the settings keys
//! that steer it; nothing in the app names flycheck.

use crate::flycheck::{self, CancelFlycheck, RunFlycheck, RunFlycheckParams};
use crate::Client;
use lsp_types::TextDocumentIdentifier;
use serde_json::Value;

/// What a checker is doing, in the words the status item shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// The checker's name as it runs now (`cargo check`, `Clippy`).
    pub name: String,
    /// The command line behind it, for the tooltip (`cargo clippy`).
    pub line: String,
    /// The value of [`Checker::command_key`] in use.
    pub command: String,
    /// Whether it runs by itself on a save.
    pub on_save: bool,
    /// What it is on now when it runs (a crate's name; empty before the
    /// first is reported).
    pub running: Option<String>,
}

/// A command a checker may run instead of its default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    /// The action that chooses it.
    pub action: &'static str,
    /// What [`Checker::command_key`] becomes.
    pub value: &'static str,
}

/// One checker.
#[derive(Clone, Copy, Debug)]
pub struct Checker {
    /// The table's name for it.
    pub id: &'static str,
    /// The server that runs it (`weep_lang::Server::id`), and its name in
    /// the tooltip.
    pub server: &'static str,
    /// Its state, read off the server's client.
    pub state: fn(&Client) -> State,
    /// Check now: the document's project, or everything.
    pub run: fn(&mut Client, Option<TextDocumentIdentifier>),
    /// Stop the check that runs.
    pub cancel: fn(&mut Client),
    /// The settings key that names its command, and the commands offered.
    pub command_key: &'static str,
    pub commands: &'static [Command],
    /// The settings key that turns the check on save on and off.
    pub on_save_key: &'static str,
}

/// Every checker WEEP knows.
pub fn checkers() -> &'static [Checker] {
    static CHECKERS: [Checker; 1] = [FLYCHECK];
    &CHECKERS
}

/// The checker with this name.
pub fn checker(id: &str) -> Option<&'static Checker> {
    checkers().iter().find(|c| c.id == id)
}

/// rust-analyzer's check on save.
pub const FLYCHECK: Checker = Checker {
    id: "flycheck",
    server: "rust-analyzer",
    state: |client| flycheck_state(client.config(), client.flycheck()),
    run: |client, document| {
        client.notify::<RunFlycheck>(RunFlycheckParams {
            text_document: document,
        })
    },
    cancel: |client| client.notify::<CancelFlycheck>(()),
    command_key: "rust-analyzer.check.command",
    commands: &[
        Command {
            action: "weep/linter/use-check",
            value: "check",
        },
        Command {
            action: "weep/linter/use-clippy",
            value: "clippy",
        },
    ],
    on_save_key: "rust-analyzer.checkOnSave",
};

/// The linter's name for a `check.command` value.
pub fn flycheck_name(command: &str) -> String {
    match command.trim() {
        "check" | "" => "cargo check".into(),
        "clippy" => "Clippy".into(),
        other => format!("cargo {other}"),
    }
}

/// Flycheck's state from the server's configuration and the check's
/// progress.
pub fn flycheck_state(config: &Value, status: &flycheck::Status) -> State {
    let command = flycheck::command(config);
    State {
        name: flycheck_name(&command),
        line: format!("cargo {}", command.trim()),
        on_save: flycheck::on_save(config),
        running: status
            .running()
            .next()
            .map(|(_, r)| r.current.clone().unwrap_or_default()),
        command,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_checker_is_found_by_the_tables_name() {
        let c = checker("flycheck").unwrap();
        assert_eq!(c.server, "rust-analyzer");
        assert_eq!(c.command_key, "rust-analyzer.check.command");
        assert_eq!(c.on_save_key, "rust-analyzer.checkOnSave");
        let values: Vec<&str> = c.commands.iter().map(|c| c.value).collect();
        assert_eq!(values, ["check", "clippy"]);
        assert!(checker("eslint").is_none());
    }

    #[test]
    fn flychecks_state_is_the_configuration_and_the_progress() {
        let mut status = flycheck::Status::default();
        let idle = flycheck_state(&json!({}), &status);
        assert_eq!(
            (idle.name.as_str(), idle.line.as_str(), idle.on_save),
            ("cargo check", "cargo check", true)
        );
        assert_eq!(idle.running, None);
        let config = json!({"check": {"command": "clippy"}, "checkOnSave": false});
        status.progress("rust-analyzer/flycheck/0", "cargo clippy", None, false);
        let started = flycheck_state(&config, &status);
        assert_eq!(started.name, "Clippy");
        assert_eq!(started.command, "clippy");
        assert!(!started.on_save);
        assert_eq!(started.running.as_deref(), Some(""));
        status.progress("rust-analyzer/flycheck/0", "", Some("app (bin)"), false);
        assert_eq!(
            flycheck_state(&config, &status).running.as_deref(),
            Some("app (bin)")
        );
        assert_eq!(flycheck_name("build"), "cargo build");
    }
}
