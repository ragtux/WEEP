//! M11's proof against the real servers: a TypeScript server and ESLint
//! together on one file, each started from its row of the language table,
//! as the app starts them. What `workspace/smart.rs` does with two servers
//! is done here by hand: the same text to both, each one's diagnostics,
//! a request to the first that answers its method, code actions from both.
//!
//! Skipped when a server, or the `eslint` package the ESLint server lints
//! with, is not installed (`nix-shell -p vtsls vscode-langservers-extracted
//! eslint` supplies all three).

use crate::client::{no_progress, text_position, Event};
use crate::live::Harness;
use crate::servers;
use lsp_types::notification::DidOpenTextDocument;
use lsp_types::request::{CodeActionRequest, HoverRequest, Request};
use lsp_types::{
    CodeActionContext, CodeActionParams, Diagnostic, DidOpenTextDocumentParams, HoverParams, Range,
    TextDocumentIdentifier, TextDocumentItem, Url,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Checked by TypeScript (`@ts-check`): line 2 assigns a string to a
/// number. Linted by ESLint: line 3's `var`, line 4's `let` never
/// reassigned.
const APP: &str = "// @ts-check
/** @type {number} */
const count = \"text\";
var legacy = 1;
let fixed = count + legacy;
console.log(fixed);
";

const ESLINT_CONFIG: &str = "export default [
  { files: [\"**/*.js\"], rules: { \"no-var\": \"error\", \"prefer-const\": \"error\" } },
];
";

/// The folder holding the `eslint` package of the `eslint` on `PATH` (its
/// `node_modules`), which the server is pointed at as `nodePath`: above the
/// program npm links, or `lib/node_modules` beside the `bin` of a wrapper
/// script (nixpkgs').
fn eslint_node_path() -> Option<PathBuf> {
    let bin = std::fs::canonicalize(servers::find_on_path("eslint")?).ok()?;
    let above = bin
        .ancestors()
        .find(|a| a.file_name().is_some_and(|n| n == "node_modules"))
        .map(Path::to_path_buf);
    let beside = bin.parent()?.parent()?.join("lib").join("node_modules");
    above.or_else(|| beside.join("eslint").is_dir().then_some(beside))
}

fn fixture() -> (tempfile::TempDir, PathBuf, Url) {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("eslint.config.mjs"), ESLINT_CONFIG).unwrap();
    std::fs::write(root.join("package.json"), "{\"type\": \"module\"}\n").unwrap();
    let file = root.join("app.js");
    std::fs::write(&file, APP).unwrap();
    let uri = crate::uri(&file).unwrap();
    (dir, root, uri)
}

/// A row's server as the app starts it, with `user` as the settings file.
fn start(id: &str, root: &Path, user: &[(&str, Value)]) -> Option<Harness> {
    let row = weep_lang::server(id).unwrap();
    let command = servers::find(row, root, None).ok()?;
    let settings: serde_json::Map<String, Value> = user
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    let config = servers::config(row, &settings);
    let sections = servers::sections(row, &settings);
    Some(Harness::start_command(&command, root, config, sections))
}

fn open(h: &mut Harness, uri: &Url) {
    let path = crate::path(uri).unwrap();
    h.client
        .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.clone(),
                language_id: servers::language_id(&path).to_string(),
                version: 1,
                text: APP.to_string(),
            },
        });
}

/// The first diagnostics for `uri` that are not empty.
fn diagnostics(h: &mut Harness, uri: &Url, secs: u64) -> Vec<Diagnostic> {
    h.wait(secs, |e| match e {
        Event::Diagnostics(p) if &p.uri == uri && !p.diagnostics.is_empty() => {
            Some(p.diagnostics.clone())
        }
        _ => None,
    })
    .unwrap_or_default()
}

fn code_actions(h: &mut Harness, uri: &Url, range: Range, own: Vec<Diagnostic>) -> Vec<String> {
    let params = || CodeActionParams {
        text_document: TextDocumentIdentifier { uri: uri.clone() },
        range,
        context: CodeActionContext {
            diagnostics: own.clone(),
            only: None,
            // As the app asks (Alt+Enter).
            trigger_kind: Some(lsp_types::CodeActionTriggerKind::INVOKED),
        },
        work_done_progress_params: no_progress(),
        partial_result_params: Default::default(),
    };
    let answer = h.ask::<CodeActionRequest>(60, params, |v| v.is_array());
    let titles = answer.as_array().unwrap().iter();
    titles
        .filter_map(|a| a.get("title").and_then(Value::as_str).map(str::to_string))
        .collect()
}

#[test]
fn a_type_server_and_a_linter_on_one_file() {
    let (_dir, root, uri) = fixture();
    let Some(node_path) = eslint_node_path() else {
        eprintln!("skipped: no eslint on PATH");
        return;
    };
    let Some(mut types) = start("typescript", &root, &[]) else {
        eprintln!("skipped: no TypeScript server on PATH");
        return;
    };
    let lint_settings = [("weep.eslint.nodePath", json!(node_path))];
    let Some(mut lint) = start("eslint", &root, &lint_settings) else {
        eprintln!("skipped: no ESLint server on PATH");
        return;
    };
    // What a request is routed by: each says what it answers.
    assert!(types.client.provides(HoverRequest::METHOD));
    assert!(!lint.client.provides(HoverRequest::METHOD));
    assert!(types.client.provides(CodeActionRequest::METHOD));
    assert!(lint.client.provides(CodeActionRequest::METHOD));

    // The same text to both: each publishes its own problems.
    open(&mut types, &uri);
    open(&mut lint, &uri);
    let typed = diagnostics(&mut types, &uri, 90);
    let messages: Vec<&str> = typed.iter().map(|d| d.message.as_str()).collect();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("not assignable to type 'number'")),
        "{messages:?}"
    );
    assert!(
        typed.iter().all(|d| d.source.as_deref() == Some("ts")),
        "{typed:?}"
    );
    // The linter says nothing by itself: it is asked (`pull`).
    assert!(lint
        .client
        .capabilities()
        .is_some_and(crate::pull::provided));
    assert!(!types
        .client
        .capabilities()
        .is_some_and(crate::pull::provided));
    let report = lint.ask::<crate::pull::DocumentDiagnosticRequest>(
        60,
        || crate::pull::params(uri.clone()),
        |v| crate::pull::items(v).is_some_and(|items| !items.is_empty()),
    );
    let linted = crate::pull::items(&report).unwrap();
    let rules: Vec<String> = linted
        .iter()
        .filter_map(|d| match d.code.as_ref()? {
            lsp_types::NumberOrString::String(s) => Some(s.clone()),
            lsp_types::NumberOrString::Number(n) => Some(n.to_string()),
        })
        .collect();
    assert!(rules.contains(&"no-var".to_string()), "{linted:?}");
    assert!(rules.contains(&"prefer-const".to_string()), "{linted:?}");
    assert!(
        linted.iter().all(|d| d.source.as_deref() == Some("eslint")),
        "{linted:?}"
    );

    // Hover goes to the one that answers it.
    let hover = types.ask::<HoverRequest>(
        60,
        || HoverParams {
            text_document_position_params: text_position(uri.clone(), 2, 7),
            work_done_progress_params: no_progress(),
        },
        |v| !v.is_null(),
    );
    assert!(
        crate::markup::hover_markdown(&serde_json::from_value(hover).unwrap()).contains("count")
    );

    // Code actions come from both, each told its own problems: the
    // linter's fix for `var`, and whatever the type server offers there.
    let var_line = linted.iter().find(|d| d.message.contains("var")).unwrap();
    let own = vec![var_line.clone()];
    let from_lint = code_actions(&mut lint, &uri, var_line.range, own);
    assert!(
        from_lint.iter().any(|t| t.contains("no-var")),
        "{from_lint:?}"
    );
    let type_error = typed
        .iter()
        .find(|d| d.message.contains("not assignable"))
        .unwrap();
    let from_types = code_actions(&mut types, &uri, type_error.range, vec![type_error.clone()]);
    assert!(
        !from_types.iter().any(|t| t.contains("no-var")),
        "{from_types:?}"
    );
    // On the linter's line the type server is asked too, with no problem
    // of its own there: it answers all the same (the app waits for both).
    let there = code_actions(&mut types, &uri, var_line.range, Vec::new());
    assert!(!there.iter().any(|t| t.contains("no-var")), "{there:?}");
    // After an edit the linter is asked again and answers for the new text.
    let fixed = APP.replace("var legacy", "let legacy");
    lint.client
        .notify::<lsp_types::notification::DidChangeTextDocument>(
            lsp_types::DidChangeTextDocumentParams {
                text_document: lsp_types::VersionedTextDocumentIdentifier {
                    uri: uri.clone(),
                    version: 2,
                },
                content_changes: vec![lsp_types::TextDocumentContentChangeEvent {
                    range: None,
                    range_length: None,
                    text: fixed,
                }],
            },
        );
    let again = lint.ask::<crate::pull::DocumentDiagnosticRequest>(
        60,
        || crate::pull::params(uri.clone()),
        |v| crate::pull::items(v).is_some(),
    );
    let again = crate::pull::items(&again).unwrap();
    let messages: Vec<&str> = again.iter().map(|d| d.message.as_str()).collect();
    assert!(
        !messages.iter().any(|m| m.contains("Unexpected var")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("'legacy' is never reassigned")),
        "{messages:?}"
    );
    types.client.shutdown();
    lint.client.shutdown();
}

#[test]
fn a_typescript_file_is_checked_without_a_linter_set_up() {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let file = root.join("shape.ts");
    let text = "interface Shape { area(): number }\nconst s: Shape = { area: () => \"big\" };\n";
    std::fs::write(&file, text).unwrap();
    std::fs::write(
        root.join("tsconfig.json"),
        "{\"compilerOptions\": {\"strict\": true}}\n",
    )
    .unwrap();
    let Some(mut types) = start("typescript", &root, &[]) else {
        eprintln!("skipped: no TypeScript server on PATH");
        return;
    };
    let uri = crate::uri(&file).unwrap();
    types
        .client
        .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.clone(),
                language_id: servers::language_id(&file).to_string(),
                version: 1,
                text: text.to_string(),
            },
        });
    let typed = diagnostics(&mut types, &uri, 90);
    assert!(
        typed
            .iter()
            .any(|d| d.message.contains("not assignable to type 'number'")),
        "{typed:?}"
    );
    // What the app paints and lists from: tokens, symbols, hints.
    for method in [
        "textDocument/semanticTokens/full",
        "textDocument/documentSymbol",
        "textDocument/completion",
        "textDocument/definition",
        "textDocument/rename",
        "textDocument/formatting",
        "textDocument/inlayHint",
    ] {
        assert!(types.client.provides(method), "{method}");
    }
    types.client.shutdown();
}

/// The processes below `pid`, by their command lines (Linux's `/proc`).
#[cfg(target_os = "linux")]
fn descendants(pid: u32) -> Vec<String> {
    let mut parents = std::collections::HashMap::new();
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let Some(child) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        // "pid (comm) state ppid ...": the name may hold spaces and brackets.
        let stat = std::fs::read_to_string(entry.path().join("stat")).unwrap_or_default();
        let after = stat.rsplit_once(") ").map(|(_, rest)| rest).unwrap_or("");
        if let Some(parent) = after.split(' ').nth(1).and_then(|p| p.parse::<u32>().ok()) {
            parents.insert(child, parent);
        }
    }
    let below = |mut at: u32| loop {
        match parents.get(&at) {
            Some(&parent) if parent == pid => return true,
            Some(&parent) if parent > 1 => at = parent,
            _ => return false,
        }
    };
    let mut lines = Vec::new();
    for &child in parents.keys().filter(|c| below(**c)) {
        let raw = std::fs::read(format!("/proc/{child}/cmdline")).unwrap_or_default();
        lines.push(String::from_utf8_lossy(&raw).replace('\0', " "));
    }
    lines
}

/// Rule 4 of admission, on the real server: a file that imports a package
/// it has no types for makes a TypeScript server start its typings
/// installer, which runs `npm install @types/...` by itself. With the
/// row's settings it must not start; with the user's key it does.
#[cfg(target_os = "linux")]
#[test]
fn the_type_server_downloads_no_types_unasked() {
    let installer = |user: &[(&str, Value)]| -> Option<bool> {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let file = root.join("view.js");
        let text = "import { useState } from \"react\";\nexport const s = useState;\n";
        std::fs::write(&file, text).unwrap();
        let mut types = start("typescript", &root, user)?;
        let uri = crate::uri(&file).unwrap();
        types
            .client
            .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
                text_document: TextDocumentItem {
                    uri: uri.clone(),
                    language_id: servers::language_id(&file).to_string(),
                    version: 1,
                    text: text.to_string(),
                },
            });
        // The project is loaded once a request about the file is answered.
        types.ask::<HoverRequest>(
            60,
            || HoverParams {
                text_document_position_params: text_position(uri.clone(), 1, 14),
                work_done_progress_params: no_progress(),
            },
            |_| true,
        );
        types.settle(3);
        let below = descendants(types.client.pid());
        types.client.shutdown();
        Some(below.iter().any(|line| line.contains("typingsInstaller")))
    };
    let Some(by_default) = installer(&[]) else {
        eprintln!("skipped: no TypeScript server on PATH");
        return;
    };
    assert!(!by_default, "the typings installer ran unasked");
}
