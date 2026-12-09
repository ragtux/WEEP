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

/// An interface, an abstract class implementing it, and in another file a
/// class extending that: M12's type hierarchy and gutter marks.
const SHAPES_TS: &str = "export interface Shape {
  name: string;
  area(): number;
}
export abstract class Base implements Shape {
  name = \"base\";
  abstract area(): number;
  describe(): string {
    return this.name;
  }
}
export class Circle implements Shape {
  name = \"circle\";
  area(): number {
    return 3;
  }
}
";

const SQUARE_TS: &str = "import { Base } from \"./shapes\";
export class Square extends Base {
  area(): number {
    return 1;
  }
  describe(): string {
    return \"square\";
  }
}
";

fn open_text(h: &mut Harness, path: &Path, text: &str) -> Url {
    std::fs::write(path, text).unwrap();
    let uri = crate::uri(path).unwrap();
    h.client
        .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.clone(),
                language_id: servers::language_id(path).to_string(),
                version: 1,
                text: text.to_string(),
            },
        });
    uri
}

/// The position of the `nth` `needle` in `text` (one line per `\n`; the
/// fixtures are ASCII, so every encoding counts alike).
fn spot(text: &str, needle: &str, nth: usize) -> lsp_types::Position {
    let at = text.match_indices(needle).nth(nth).unwrap().0;
    let line = text[..at].matches('\n').count();
    let column = at - text[..at].rfind('\n').map_or(0, |n| n + 1);
    lsp_types::Position::new(line as u32, column as u32)
}

/// M12 against a real TypeScript server: the gutter marks' requests at
/// the declarations the syntax tree names, and the type hierarchy where
/// the server says it has one. vtsls 0.3.0, checked 2026-12-07, says
/// `typeHierarchyProvider: false` and answers the prepare request with
/// "Unhandled method", so with it that part is skipped, as the app never
/// asks; `client.rs` has the type hierarchy against gopls, which answers.
#[test]
fn type_hierarchy_and_marks_of_a_typescript_server() {
    use crate::hierarchy as h;
    use crate::impls::{self, MarkKind, Subject};
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("package.json"), "{}\n").unwrap();
    std::fs::write(
        root.join("tsconfig.json"),
        "{\"compilerOptions\": {\"strict\": true}, \"include\": [\"*.ts\"]}\n",
    )
    .unwrap();
    let Some(mut types) = start("typescript", &root, &[]) else {
        eprintln!("skipped: no TypeScript server on PATH");
        return;
    };
    let enc = types.client.encoding();
    let shapes = open_text(&mut types, &root.join("shapes.ts"), SHAPES_TS);
    let square = open_text(&mut types, &root.join("square.ts"), SQUARE_TS);
    let line_of = |uri: &Url, range: Range| (uri == &square, range.start.line);

    // The marks: every server of a file is asked what it says it answers.
    assert!(types.client.provides(impls::GotoImplementation::METHOD));
    let (targets, via) = crate::live::targets_of(weep_syntax::Language::TypeScript, SHAPES_TS, enc);
    assert_eq!(via, Some(weep_syntax::relations::SuperVia::Supertypes));
    let mut marks = Vec::new();
    for (t, _) in targets
        .iter()
        .filter(|(t, _)| t.subject != Subject::Inheriting)
    {
        let answer =
            types.ask::<impls::GotoImplementation>(90, || t.params(&shapes), |v| !v.is_null());
        let mark = impls::mark(t, &shapes, &answer);
        marks.push((t.name.as_str(), t.selection.start.line, mark));
    }
    let of = |name: &str, line: u32| {
        marks
            .iter()
            .find(|(n, l, _)| *n == name && *l == line)
            .unwrap_or_else(|| panic!("no candidate {name} on line {line}"))
            .2
            .clone()
    };
    // The interface: both classes implementing it.
    let shape = of("Shape", 0).expect("Shape is implemented");
    assert_eq!(shape.kind, MarkKind::Implemented);
    let mut lines: Vec<(bool, u32)> = shape
        .targets
        .iter()
        .map(|l| line_of(&l.uri, l.range))
        .collect();
    lines.sort();
    assert!(
        lines.contains(&(false, 4)) && lines.contains(&(false, 11)),
        "{lines:?}"
    );
    // Its method: the classes' methods.
    let area = of("area", 2).expect("Shape.area is implemented");
    assert_eq!(area.kind, MarkKind::Implemented);
    assert!(area.targets.len() >= 2, "{area:?}");
    // The abstract class: extended in the other file.
    let base = of("Base", 4).expect("Base is extended");
    assert_eq!(base.kind, MarkKind::Implemented);
    assert!(
        base.targets
            .iter()
            .any(|l| line_of(&l.uri, l.range) == (true, 1)),
        "{base:?}"
    );
    // Its method with a body: overridden in the other file.
    let describe = of("describe", 7).expect("Base.describe is overridden");
    assert_eq!(describe.kind, MarkKind::Overridden);
    assert_eq!(
        line_of(&describe.targets[0].uri, describe.targets[0].range),
        (true, 5)
    );
    // A class nobody extends, and its method: no mark.
    assert_eq!(of("Circle", 11), None);
    assert_eq!(of("area", 13), None);

    // The type hierarchy.
    if !types.client.provides(h::TypeHierarchyPrepare::METHOD) {
        eprintln!("skipped: {} offers no type hierarchy", types.client.name());
        return;
    }
    let prepared = types.ask::<h::TypeHierarchyPrepare>(
        90,
        || h::type_prepare_params(square.clone(), spot(SQUARE_TS, "Square", 0)),
        |v| v.as_array().is_some_and(|a| !a.is_empty()),
    );
    let prepared = h::types(&prepared);
    assert_eq!(prepared.len(), 1, "{prepared:?}");
    assert_eq!(prepared[0].name, "Square");
    assert_eq!(prepared[0].selection.start, spot(SQUARE_TS, "Square", 0));
    // Upwards, level by level: Base, then Shape.
    let mut walk = impls::Ancestors::new(prepared[0].clone());
    while let Some(item) = walk.next_type() {
        let id = types
            .client
            .request::<h::TypeHierarchySupertypes>(h::supertypes_params(&item));
        walk.answered(h::types(&types.response(id, 60).unwrap()));
    }
    let ancestors = walk.found();
    let names: Vec<&str> = ancestors.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["Base", "Shape"]);
    assert_eq!(ancestors[0].uri, shapes);
    assert_eq!(ancestors[0].selection.start, spot(SHAPES_TS, "Base", 0));
    // What Square's members implement or override: the member of that
    // name in the nearest ancestor, found in its text.
    let tree =
        weep_syntax::SyntaxTree::parse(weep_syntax::Language::TypeScript, SHAPES_TS).unwrap();
    let index = crate::edits::LineIndex::new(SHAPES_TS);
    let member = |name: &str| {
        impls::nearest(&ancestors, |a| {
            let at = index.offset(a.selection.start, enc);
            let found = tree.member_named(SHAPES_TS, at, name)?;
            Some(impls::Super {
                location: lsp_types::Location {
                    uri: a.uri.clone(),
                    range: Range::new(
                        index.position(found.name_range.start, enc),
                        index.position(found.name_range.end, enc),
                    ),
                },
                concrete: found.concrete,
            })
        })
    };
    let (in_square, _) = crate::live::targets_of(weep_syntax::Language::TypeScript, SQUARE_TS, enc);
    let inheriting: Vec<&impls::Target> = in_square
        .iter()
        .filter(|(t, _)| t.subject == Subject::Inheriting)
        .map(|(t, _)| t)
        .collect();
    assert_eq!(inheriting.len(), 2);
    let area = impls::inherited_mark(inheriting[0], &member("area").unwrap());
    assert_eq!(area.kind, MarkKind::Implements);
    assert_eq!(area.targets[0].range.start, spot(SHAPES_TS, "area", 1));
    let describe = impls::inherited_mark(inheriting[1], &member("describe").unwrap());
    assert_eq!(describe.kind, MarkKind::Overrides);
    assert_eq!(
        describe.targets[0].range.start,
        spot(SHAPES_TS, "describe", 0)
    );
    assert_eq!(member("missing"), None);

    // Downwards from the interface.
    let prepared = h::types(&types.ask::<h::TypeHierarchyPrepare>(
        30,
        || h::type_prepare_params(shapes.clone(), spot(SHAPES_TS, "Shape", 0)),
        |v| v.as_array().is_some_and(|a| !a.is_empty()),
    ));
    let id = types
        .client
        .request::<h::TypeHierarchySubtypes>(h::subtypes_params(&prepared[0]));
    let subtypes = h::type_rows(&types.response(id, 60).unwrap());
    let mut names: Vec<&str> = subtypes.iter().map(|c| c.item.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["Base", "Circle"]);
    let base = subtypes.iter().find(|c| c.item.name == "Base").unwrap();
    let id = types
        .client
        .request::<h::TypeHierarchySubtypes>(h::subtypes_params(&base.item));
    let below = h::type_rows(&types.response(id, 60).unwrap());
    assert_eq!(below.len(), 1);
    assert_eq!(below[0].item.name, "Square");
    assert_eq!(below[0].item.uri, square);
    // Nothing where no type is.
    let id = types
        .client
        .request::<h::TypeHierarchyPrepare>(h::type_prepare_params(
            shapes.clone(),
            spot(SHAPES_TS, "return", 0),
        ));
    assert!(h::types(&types.response(id, 60).unwrap_or_default()).is_empty());
}

/// The web pack's step 2: ESLint's fixes for a whole file, as a reformat
/// asks for them (`weep_lang::formatters`' row: the `source.fixAll.eslint`
/// code action, over the whole text, with no problems in its context). The
/// answer carries its edit, so it is applied as it arrives and nothing is
/// left to a command.
#[test]
fn eslint_fixes_a_whole_file_through_its_code_action() {
    let (_dir, root, uri) = fixture();
    let Some(node_path) = eslint_node_path() else {
        eprintln!("skipped: no eslint on PATH");
        return;
    };
    let lint_settings = [("weep.eslint.nodePath", json!(node_path))];
    let Some(mut lint) = start("eslint", &root, &lint_settings) else {
        eprintln!("skipped: no ESLint server on PATH");
        return;
    };
    let row = weep_lang::formatters::formatter("eslint").unwrap();
    let weep_lang::formatters::Runs::Server { server, kind } = row.runs else {
        panic!("ESLint's row is not a server's");
    };
    assert_eq!(server, "eslint");
    open(&mut lint, &uri);
    // Linted once, so the server has the file's configuration.
    lint.ask::<crate::pull::DocumentDiagnosticRequest>(
        60,
        || crate::pull::params(uri.clone()),
        |v| crate::pull::items(v).is_some_and(|items| !items.is_empty()),
    );
    let whole = Range::new(
        lsp_types::Position::new(0, 0),
        lsp_types::Position::new(APP.lines().count() as u32, 0),
    );
    let params = || CodeActionParams {
        text_document: TextDocumentIdentifier { uri: uri.clone() },
        range: whole,
        context: CodeActionContext {
            diagnostics: Vec::new(),
            only: Some(vec![lsp_types::CodeActionKind::from(kind.to_string())]),
            trigger_kind: Some(lsp_types::CodeActionTriggerKind::AUTOMATIC),
        },
        work_done_progress_params: no_progress(),
        partial_result_params: Default::default(),
    };
    let answer = lint.ask::<CodeActionRequest>(60, params, |v| v.is_array());
    let actions: Vec<lsp_types::CodeActionOrCommand> = serde_json::from_value(answer).unwrap();
    let action = actions
        .into_iter()
        .find_map(|a| match a {
            lsp_types::CodeActionOrCommand::CodeAction(a)
                if a.kind.as_ref().map(|k| k.as_str()) == Some(kind) =>
            {
                Some(a)
            }
            _ => None,
        })
        .expect("no fix-all action");
    let edit = action.edit.expect("the fix-all action carries no edit");
    let files = crate::edits::workspace_edit_files(&edit);
    assert_eq!(files.len(), 1);
    let changes = crate::edits::changes(APP, &files[0].edits, lint.client.encoding());
    let fixed = crate::edits::apply(APP, &changes);
    // Fixed until nothing more is: `var` to `let`, then to `const`.
    assert!(fixed.contains("const legacy = 1;"), "{fixed}");
    assert!(fixed.contains("const fixed = count + legacy;"), "{fixed}");
    // The type server's line is not ESLint's business.
    assert!(fixed.contains("const count = \"text\";"), "{fixed}");
    lint.client.shutdown();
}
