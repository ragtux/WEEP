//! rust-analyzer's `experimental/runnables` as plain data: what Fleet's
//! Smart Mode shows as the gutter's run icons (`fn main`, tests, test
//! modules, doctests, benches). lsp-types has no types for it. A server
//! that answers it says so in its experimental capabilities
//! (`"runnables": {"kinds": ["cargo"]}`); the client declares nothing.
//!
//! What rust-analyzer 2026-06-01 sends: `cargo` runnables, and `shell`
//! ones (although `kinds` lists only `cargo`) when its
//! `runnables.*.overrideCommand` settings give the whole command; one
//! without a `location` belongs to the package, not to a line ("cargo
//! check --workspace"). While its workspace loads it answers with none,
//! or with a "content modified" error.

use lsp_types::request::Request;
use lsp_types::{Location, LocationLink, ServerCapabilities, TextDocumentIdentifier};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `experimental/runnables`. The answer is left as JSON for [`parse`].
pub enum Runnables {}

impl Request for Runnables {
    type Params = RunnablesParams;
    type Result = Value;
    const METHOD: &'static str = "experimental/runnables";
}

/// The whole document's runnables (no `position`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunnablesParams {
    pub text_document: TextDocumentIdentifier,
}

/// Whether the server answers [`Runnables`].
pub fn supported(capabilities: &ServerCapabilities) -> bool {
    capabilities
        .experimental
        .as_ref()
        .and_then(|e| e.get("runnables"))
        .is_some_and(|r| r.is_object() || r == &Value::Bool(true))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runnable {
    /// "run debuggee", "test tests::adds", "test-mod tests", "doctest add",
    /// "bench b"; a file that is its own test module has a bare "test-mod ".
    pub label: String,
    /// Where it stands in a file: the function's or module's name (the
    /// whole file, or the documented item, for one without a name there).
    pub location: Option<Location>,
    /// The directory to run in; `workspaceRoot` from servers that send no
    /// `cwd`.
    pub cwd: Option<String>,
    /// Added to the inherited environment, in the variables' order.
    pub environment: Vec<(String, String)>,
    pub command: RunnableCommand,
}

/// What runs, always as separate arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunnableCommand {
    /// `cargo <cargo_args> -- <executable_args>`. An argument may be empty:
    /// a whole file's tests are filtered by "".
    Cargo {
        cargo_args: Vec<String>,
        executable_args: Vec<String>,
        /// What runs in place of `cargo` (`rust-analyzer.runnables.command`):
        /// words, the first of them the program.
        override_cargo: Option<String>,
    },
    /// A program and its arguments.
    Shell { program: String, args: Vec<String> },
}

/// The answer's runnables. One of an unknown kind, or whose command cannot
/// be read whole, is left out: running a part of it would be worse.
pub fn parse(answer: &Value) -> Vec<Runnable> {
    answer
        .as_array()
        .map(|items| items.iter().filter_map(runnable).collect())
        .unwrap_or_default()
}

fn runnable(item: &Value) -> Option<Runnable> {
    let args = item.get("args")?;
    let text = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
    };
    let command = match item.get("kind")?.as_str()? {
        "cargo" => {
            let mut cargo_args = strings(args.get("cargoArgs"))?;
            if cargo_args.is_empty() {
                return None;
            }
            // Older servers keep the user's `runnables.extraArgs` apart.
            cargo_args.extend(strings(args.get("cargoExtraArgs"))?);
            RunnableCommand::Cargo {
                cargo_args,
                executable_args: strings(args.get("executableArgs"))?,
                override_cargo: text("overrideCargo"),
            }
        }
        "shell" => RunnableCommand::Shell {
            program: text("program")?,
            args: strings(args.get("args"))?,
        },
        _ => return None,
    };
    let environment = args
        .get("environment")
        .and_then(Value::as_object)
        .map(|vars| {
            vars.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    Some(Runnable {
        label: item
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        location: item.get("location").and_then(location),
        cwd: text("cwd").or_else(|| text("workspaceRoot")),
        environment,
        command,
    })
}

/// A list of strings; none when it is missing, `None` when it holds
/// anything else.
fn strings(value: Option<&Value>) -> Option<Vec<String>> {
    match value {
        None | Some(Value::Null) => Some(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| v.as_str().map(str::to_string))
            .collect(),
        Some(_) => None,
    }
}

/// A `LocationLink`'s target, or a plain `Location`.
fn location(value: &Value) -> Option<Location> {
    if let Ok(link) = LocationLink::deserialize(value) {
        return Some(Location::new(link.target_uri, link.target_selection_range));
    }
    Location::deserialize(value).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cargo(label: &str, args: Value) -> Value {
        json!({"label": label, "kind": "cargo", "args": args})
    }

    #[test]
    fn a_server_says_it_has_runnables() {
        let with = |experimental| ServerCapabilities {
            experimental,
            ..Default::default()
        };
        assert!(supported(&with(Some(
            json!({"runnables": {"kinds": ["cargo"]}})
        ))));
        assert!(!supported(&with(Some(json!({"ssr": true})))));
        assert!(!supported(&with(Some(json!({"runnables": null})))));
        assert!(!supported(&with(Some(json!({"runnables": false})))));
        assert!(!supported(&with(None)));
    }

    #[test]
    fn a_cargo_runnable_reads_whole() {
        // rust-analyzer 2026-06-01's, its paths shortened.
        let answer = json!([{
            "label": "test tests::adds",
            "location": {
                "targetUri": "file:///w/src/lib.rs",
                "targetRange": {
                    "start": {"line": 10, "character": 4}, "end": {"line": 11, "character": 43}
                },
                "targetSelectionRange": {
                    "start": {"line": 11, "character": 7}, "end": {"line": 11, "character": 11}
                }
            },
            "kind": "cargo",
            "args": {
                "environment": {"RUSTC_TOOLCHAIN": "/rustc"},
                "cwd": "/w",
                "overrideCargo": null,
                "workspaceRoot": "/w",
                "cargoArgs": ["test", "--package", "fix-ture", "--lib"],
                "executableArgs": ["tests::adds", "--exact", "--nocapture"]
            }
        }]);
        let found = parse(&answer);
        assert_eq!(found.len(), 1);
        let r = &found[0];
        assert_eq!(r.label, "test tests::adds");
        // The name's line, not the attribute's.
        assert_eq!(r.location.as_ref().unwrap().range.start.line, 11);
        assert_eq!(r.cwd.as_deref(), Some("/w"));
        assert_eq!(
            r.environment,
            vec![("RUSTC_TOOLCHAIN".to_string(), "/rustc".to_string())]
        );
        let RunnableCommand::Cargo {
            cargo_args,
            executable_args,
            override_cargo,
        } = &r.command
        else {
            panic!("{r:?}");
        };
        assert_eq!(cargo_args, &["test", "--package", "fix-ture", "--lib"]);
        assert_eq!(executable_args, &["tests::adds", "--exact", "--nocapture"]);
        assert_eq!(override_cargo, &None);
    }

    #[test]
    fn a_shell_runnable_is_a_program_and_arguments() {
        let found = parse(&json!([{
            "label": "test it",
            "kind": "shell",
            "args": {
                "environment": {}, "cwd": "/w",
                "program": "my runner", "args": ["a b", "", "$HOME"]
            }
        }]));
        assert_eq!(
            found[0].command,
            RunnableCommand::Shell {
                program: "my runner".into(),
                args: vec!["a b".into(), String::new(), "$HOME".into()],
            }
        );
    }

    #[test]
    fn missing_fields_have_defaults() {
        let found = parse(&json!([
            {"kind": "cargo", "args": {"cargoArgs": ["run"]}},
            cargo("x", json!({
                "cargoArgs": ["test"], "cargoExtraArgs": ["--release"],
                "executableArgs": ["", "--nocapture"],
                "workspaceRoot": "/w", "overrideCargo": "wrap it",
                "environment": {"A": "1", "B": 2}
            })),
        ]));
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[0],
            Runnable {
                label: String::new(),
                location: None,
                cwd: None,
                environment: Vec::new(),
                command: RunnableCommand::Cargo {
                    cargo_args: vec!["run".into()],
                    executable_args: Vec::new(),
                    override_cargo: None,
                },
            }
        );
        assert_eq!(found[1].cwd.as_deref(), Some("/w"));
        assert_eq!(found[1].environment, vec![("A".into(), "1".into())]);
        assert_eq!(
            found[1].command,
            RunnableCommand::Cargo {
                cargo_args: vec!["test".into(), "--release".into()],
                executable_args: vec![String::new(), "--nocapture".into()],
                override_cargo: Some("wrap it".into()),
            }
        );
    }

    #[test]
    fn what_cannot_be_read_is_left_out() {
        let found = parse(&json!([
            {"label": "new", "kind": "buck", "args": {"target": "//x"}},
            {"label": "no kind", "args": {"cargoArgs": ["run"]}},
            {"label": "no args", "kind": "cargo"},
            cargo("no subcommand", json!({"cargoArgs": []})),
            cargo("not a string", json!({"cargoArgs": ["test", 1]})),
            cargo("not a list", json!({"cargoArgs": ["test"], "executableArgs": "a b"})),
            {"label": "no program", "kind": "shell", "args": {"args": ["x"]}},
            "not an object",
            cargo("good", json!({"cargoArgs": ["run"]})),
        ]));
        let labels: Vec<&str> = found.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["good"]);
        assert!(parse(&Value::Null).is_empty());
        assert!(parse(&json!({"runnables": []})).is_empty());
    }

    #[test]
    fn a_location_is_a_link_or_a_location() {
        let range = json!({
            "start": {"line": 3, "character": 0}, "end": {"line": 3, "character": 4}
        });
        let plain = location(&json!({"uri": "file:///w/a.rs", "range": range}));
        assert_eq!(plain.unwrap().range.start.line, 3);
        assert_eq!(location(&json!({"targetUri": "file:///w/a.rs"})), None);
        assert_eq!(location(&Value::Null), None);
    }
}
