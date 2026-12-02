//! rust-analyzer's flycheck: the `cargo check` (or `cargo clippy`) it runs
//! on save and whose compiler messages arrive as diagnostics with the
//! source `rustc` or `clippy` (`related` reads them). What WEEP's linter
//! status shows and its menu controls.
//!
//! What rust-analyzer 2026-06-01 does, checked against it:
//!
//! - **Control** is three notifications, [`RunFlycheck`], [`CancelFlycheck`]
//!   and [`ClearFlycheck`]. The last two take no parameters, and must be sent
//!   with `params` null: the server reads them as `()`, so the `{}` its
//!   documentation shows is dropped as malformed. Run works with the
//!   on-save check off; with a document it checks that document's
//!   workspace, else every one.
//! - **Progress** comes as `$/progress` with the token
//!   `rust-analyzer/flycheck/<n>` (`n` counts the workspaces from 0), the
//!   title the command as typed (`cargo check`, `cargo clippy`; with more
//!   than one workspace, ` (#<n+1>)` after it), a report per crate checked
//!   (`lspfx (bin)`, `build-script-build (custom-build)`) and an end when the
//!   check finishes or is cancelled. Cancelling a check in flight reports
//!   its end too. Each check also sends `workspace/diagnostic/refresh`.
//! - **When it runs**: once after the workspace loads, then on every
//!   `didSave` while `checkOnSave` is true, and on [`RunFlycheck`].
//! - **Settings**: `check.command` picks the cargo subcommand (`check`,
//!   `clippy`); `checkOnSave` (a bool) turns the on-save check off. A change
//!   reaches the running server by `workspace/didChangeConfiguration`
//!   ([`crate::Client::set_config`]): it answers by asking
//!   `workspace/configuration` again and uses the new values from the next
//!   check on, without a restart.
//! - **Clearing**: the check's diagnostics go at once with
//!   [`ClearFlycheck`]; a new check replaces each file's when its first
//!   message for that file arrives.

use lsp_types::notification::Notification;
use lsp_types::TextDocumentIdentifier;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// `rust-analyzer/runFlycheck`: check now.
pub enum RunFlycheck {}

impl Notification for RunFlycheck {
    type Params = RunFlycheckParams;
    const METHOD: &'static str = "rust-analyzer/runFlycheck";
}

/// The document whose workspace is checked; `None` checks every workspace.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunFlycheckParams {
    pub text_document: Option<TextDocumentIdentifier>,
}

/// `rust-analyzer/cancelFlycheck`: stop the checks in flight. Sent with
/// `()` (null params).
pub enum CancelFlycheck {}

impl Notification for CancelFlycheck {
    type Params = ();
    const METHOD: &'static str = "rust-analyzer/cancelFlycheck";
}

/// `rust-analyzer/clearFlycheck`: drop the check's diagnostics. Sent with
/// `()` (null params).
pub enum ClearFlycheck {}

impl Notification for ClearFlycheck {
    type Params = ();
    const METHOD: &'static str = "rust-analyzer/clearFlycheck";
}

/// The start of a flycheck progress token.
pub const TOKEN_PREFIX: &str = "rust-analyzer/flycheck/";

/// Whether a progress token is a check's (and not the workspace loading,
/// indexing or building, which the indexing status shows).
pub fn is_flycheck(token: &str) -> bool {
    token.starts_with(TOKEN_PREFIX)
}

/// The cargo subcommand the check runs: the config's `check.command`, else
/// rust-analyzer's default `check`. `config` is the server's settings
/// subtree ([`crate::client::config_from_settings`]).
pub fn command(config: &Value) -> String {
    config
        .pointer("/check/command")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .unwrap_or("check")
        .to_string()
}

/// Whether the server checks on save: the config's `checkOnSave`, true
/// unless it is `false`.
pub fn on_save(config: &Value) -> bool {
    config.get("checkOnSave").and_then(Value::as_bool) != Some(false)
}

/// `config` with `check.command` set (`check`, `clippy`), for
/// [`crate::Client::set_config`].
pub fn with_command(config: &Value, command: &str) -> Value {
    with(config, &["check", "command"], Value::String(command.into()))
}

/// `config` with `checkOnSave` set.
pub fn with_on_save(config: &Value, on: bool) -> Value {
    with(config, &["checkOnSave"], Value::Bool(on))
}

fn with(config: &Value, path: &[&str], value: Value) -> Value {
    let mut root = config.clone();
    if !root.is_object() {
        root = Value::Object(Default::default());
    }
    let mut node = &mut root;
    for (i, key) in path.iter().enumerate() {
        let map = node.as_object_mut().expect("an object");
        if i + 1 == path.len() {
            map.insert(key.to_string(), value);
            break;
        }
        let entry = map
            .entry(key.to_string())
            .or_insert_with(|| Value::Object(Default::default()));
        if !entry.is_object() {
            *entry = Value::Object(Default::default());
        }
        node = entry;
    }
    root
}

/// One check in flight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    /// The progress title: the command as typed (`cargo clippy`).
    pub title: String,
    /// The crate last reported (`lspfx (bin)`), if any yet.
    pub current: Option<String>,
}

/// What the checks are doing, kept from the progress the server reports.
/// [`crate::Client`] keeps one ([`crate::Client::flycheck`]); the app reads
/// it when an [`crate::Event::Progress`] arrives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    running: BTreeMap<String, Running>,
    /// How many checks ended since the server started.
    pub finished: u32,
    /// The title of the last check that ran.
    pub last_title: Option<String>,
}

impl Status {
    /// Takes one progress step; `false` when the token is not a check's.
    pub fn progress(
        &mut self,
        token: &str,
        title: &str,
        message: Option<&str>,
        done: bool,
    ) -> bool {
        if !is_flycheck(token) {
            return false;
        }
        if done {
            if let Some(r) = self.running.remove(token) {
                self.last_title = Some(r.title);
            }
            self.finished += 1;
        } else {
            let entry = self.running.entry(token.to_string()).or_insert(Running {
                title: title.to_string(),
                current: None,
            });
            if !title.is_empty() {
                entry.title = title.to_string();
            }
            if let Some(m) = message {
                entry.current = Some(m.to_string());
            }
        }
        true
    }

    /// Whether a check is running.
    pub fn is_running(&self) -> bool {
        !self.running.is_empty()
    }

    /// The checks in flight, by token.
    pub fn running(&self) -> impl Iterator<Item = (&str, &Running)> {
        self.running.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Forgets the checks in flight (the server exited).
    pub fn reset(&mut self) {
        self.running.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn control_notifications_send_null_params() {
        assert_eq!(serde_json::to_value(()).unwrap(), Value::Null);
        assert_eq!(
            serde_json::to_value(RunFlycheckParams::default()).unwrap(),
            json!({"textDocument": null})
        );
    }

    #[test]
    fn settings_read_and_write() {
        let none = json!({});
        assert_eq!(command(&none), "check");
        assert!(on_save(&none));
        let clippy = with_command(&none, "clippy");
        assert_eq!(clippy, json!({"check": {"command": "clippy"}}));
        assert_eq!(command(&clippy), "clippy");
        let off = with_on_save(&clippy, false);
        assert!(!on_save(&off));
        assert_eq!(command(&off), "clippy");
        assert_eq!(command(&json!({"check": {"command": " "}})), "check");
        assert_eq!(
            with_command(&json!({"check": true}), "check"),
            json!({"check": {"command": "check"}})
        );
        assert_eq!(command(&Value::Null), "check");
        assert_eq!(
            with_on_save(&Value::Null, true),
            json!({"checkOnSave": true})
        );
    }

    #[test]
    fn status_follows_only_flycheck_tokens() {
        let mut s = Status::default();
        assert!(!s.progress("rustAnalyzer/Indexing", "Indexing", None, false));
        assert!(!s.is_running());
        let t = "rust-analyzer/flycheck/0";
        assert!(s.progress(t, "cargo check", None, false));
        assert!(s.progress(t, "", Some("lspfx (bin)"), false));
        let (_, r) = s.running().next().unwrap();
        assert_eq!(r.title, "cargo check");
        assert_eq!(r.current.as_deref(), Some("lspfx (bin)"));
        assert!(s.progress(t, "", None, true));
        assert!(!s.is_running());
        assert_eq!(s.finished, 1);
        assert_eq!(s.last_title.as_deref(), Some("cargo check"));
    }
}
