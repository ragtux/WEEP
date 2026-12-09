//! The web pack's markup servers (`docs/web/markup.md`) against the real
//! ones: the HTML, CSS and JSON servers VS Code ships, each started from
//! its row of the language table as the app starts it. What is held here:
//! the settings each needs to work at all (a section answered as an
//! object, the JSON server's pushed), formatting on offer, the problems of
//! a style sheet, of a `<style>` and a `<script>` inside HTML and of a JSON
//! file, colours and links, and that a schema's address reaches WEEP as a
//! request and never the network.
//!
//! Skipped when the servers are not installed (`nix-shell -p
//! vscode-langservers-extracted` supplies the three).

use crate::client::{no_progress, text_position, Event};
use crate::live::Harness;
use crate::schemas::{self, Answer};
use crate::servers;
use lsp_types::notification::DidOpenTextDocument;
use lsp_types::request::{
    Completion, Formatting, HoverRequest, LinkedEditingRange, Rename, Request,
};
use lsp_types::{
    CompletionParams, Diagnostic, DidOpenTextDocumentParams, DocumentFormattingParams,
    FormattingOptions, HoverParams, LinkedEditingRangeParams, RenameParams, TextDocumentIdentifier,
    TextDocumentItem, Url,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A row's server as the app starts it, with `user` as the settings file.
fn start(id: &str, root: &Path, user: &[(&str, Value)]) -> Option<Harness> {
    let row = weep_lang::server(id).unwrap();
    let command = match servers::find(row, root, None) {
        Ok(command) => command,
        Err(missing) => {
            eprintln!("skipped: {}", missing.summary());
            return None;
        }
    };
    let settings: serde_json::Map<String, Value> = user
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    let config = servers::config(row, &settings);
    let sections = servers::sections(row, &settings);
    Some(Harness::start_command(&command, root, config, sections))
}

fn folder() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    (dir, root)
}

/// Writes `text` to `name` under `root` and opens it in the server, by
/// the language id the table gives the file.
fn open(h: &mut Harness, root: &Path, name: &str, text: &str) -> Url {
    let path = root.join(name);
    std::fs::write(&path, text).unwrap();
    let uri = crate::uri(&path).unwrap();
    h.client
        .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.clone(),
                language_id: servers::language_id(&path).to_string(),
                version: 1,
                text: text.to_string(),
            },
        });
    uri
}

/// The file's problems: what the server publishes for it after it was
/// opened. The three advertise `textDocument/diagnostic` to every client
/// and answer it only to one that declared the capability, which WEEP
/// does not (`crate::pull`): they publish, and the app's question gets an
/// error it passes over. A `vscode/content` request that arrives
/// meanwhile is answered by `content`, and its address kept in `asked`:
/// the JSON server holds its problems back until then.
fn problems(
    h: &mut Harness,
    uri: &Url,
    asked: &mut Vec<String>,
    content: &dyn Fn(&str) -> Answer,
) -> Vec<Diagnostic> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        for event in h.client.poll() {
            match event {
                Event::Content { id, uri } => {
                    let answer = match content(&uri) {
                        Answer::Text(text) => Ok(Value::String(text)),
                        Answer::Refused(why) => Err(crate::ResponseError::new(1, why)),
                        Answer::Fetch => panic!("{uri} would be fetched"),
                    };
                    asked.push(uri);
                    h.client.respond(id, answer);
                }
                Event::Diagnostics(published) if &published.uri == uri => {
                    return published.diagnostics;
                }
                _ => {}
            }
        }
        assert!(Instant::now() < deadline, "no diagnostics for {uri}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn no_content(uri: &str) -> Answer {
    panic!("the server asked for {uri}")
}

fn messages(found: &[Diagnostic]) -> Vec<String> {
    let line = |d: &Diagnostic| {
        format!(
            "{}:{}",
            d.source.as_deref().unwrap_or_default(),
            d.message.lines().next().unwrap_or_default()
        )
    };
    found.iter().map(line).collect()
}

fn format(h: &mut Harness, uri: &Url) -> Vec<lsp_types::TextEdit> {
    let answer = h.ask::<Formatting>(
        60,
        || DocumentFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: no_progress(),
        },
        |v| v.is_array(),
    );
    serde_json::from_value(answer).unwrap()
}

fn colours(h: &mut Harness, uri: &Url) -> Vec<String> {
    let answer = h.ask::<crate::color::DocumentColor>(
        60,
        || crate::color::params(uri.clone()),
        |v| v.is_array(),
    );
    crate::color::swatches(&answer)
        .iter()
        .map(|s| s.hex())
        .collect()
}

fn links(h: &mut Harness, uri: &Url) -> Vec<crate::links::Link> {
    let answer = h.ask::<crate::links::DocumentLinkRequest>(
        60,
        || crate::links::params(uri.clone()),
        |v| v.is_array(),
    );
    crate::links::links(&answer)
}

const SHEET: &str = "@import \"other.css\";
:root { --main: #3366cc; }
.card { colr: red; color: var(--main); background: rgb(10 20 30 / 50%) }
";

#[test]
fn the_css_server_reads_css_scss_and_less() {
    let (_dir, root) = folder();
    let Some(mut css) = start("css", &root, &[]) else {
        return;
    };
    // What the app routes by.
    for method in [
        Formatting::METHOD,
        Rename::METHOD,
        HoverRequest::METHOD,
        Completion::METHOD,
        crate::color::DocumentColor::METHOD,
        crate::links::DocumentLinkRequest::METHOD,
    ] {
        assert!(css.client.provides(method), "{method}");
    }
    // Advertised, and answered with "unhandled" (see `problems`).
    assert!(css.client.capabilities().is_some_and(crate::pull::provided));
    let mut asked = Vec::new();
    let uri = open(&mut css, &root, "style.css", SHEET);
    // Its section is answered as an object: the server fails on `null`,
    // and then reports nothing at all.
    let found = messages(&problems(&mut css, &uri, &mut asked, &no_content));
    assert_eq!(found, ["css:Unknown property: 'colr'"]);
    assert_eq!(colours(&mut css, &uri), ["#3366cc", "#ff0000", "#0a141e80"]);
    let import = links(&mut css, &uri);
    assert_eq!(import.len(), 1);
    assert_eq!(
        import[0].target,
        crate::links::Target::File(root.join("other.css"), None)
    );
    let edits = format(&mut css, &uri);
    assert!(
        edits
            .iter()
            .any(|e| e.new_text.contains(".card {\n  colr: red;")),
        "{edits:?}"
    );
    // A custom property is renamed where it is declared and where it is used.
    let rename = css.ask::<Rename>(
        60,
        || RenameParams {
            text_document_position: text_position(uri.clone(), 1, 10),
            new_name: "--brand".into(),
            work_done_progress_params: no_progress(),
        },
        |v| !v.is_null(),
    );
    assert_eq!(rename["changes"][uri.as_str()].as_array().unwrap().len(), 2);
    // The dialects, each by its own section.
    let scss = open(
        &mut css,
        &root,
        "a.scss",
        "$c: #ff0000;\n.a { .b { color: $c; colr: 1 } }\n",
    );
    let found = messages(&problems(&mut css, &scss, &mut asked, &no_content));
    assert_eq!(found, ["scss:Unknown property: 'colr'"]);
    let less = open(
        &mut css,
        &root,
        "a.less",
        "@c: #ff0000;\n.a { .b { color: @c; colr: 1 } }\n",
    );
    let found = messages(&problems(&mut css, &less, &mut asked, &no_content));
    assert_eq!(found, ["less:Unknown property: 'colr'"]);
    // A setting of the user's reaches it: the lint rule turned off.
    css.client.shutdown();
    let quiet = [("weep.css.lint.unknownProperties", json!("ignore"))];
    let mut css = start("css", &root, &quiet).unwrap();
    let uri = open(&mut css, &root, "style.css", SHEET);
    let found = problems(&mut css, &uri, &mut asked, &no_content);
    assert!(found.is_empty(), "{found:?}");
    css.client.shutdown();
}

const PAGE: &str = "<!doctype html>
<html>
<head>
<link rel=\"stylesheet\" href=\"style.css\">
<style>
.card { colr: red; color: #3366cc; }
</style>
<script>
const n = 1;
n.toFixed(;
</script>
</head>
<body><div class=\"card\"><p>hi</p></div>
</body>
</html>
";

#[test]
fn the_html_server_reads_a_style_and_a_script_inside_a_page() {
    let (_dir, root) = folder();
    let Some(mut html) = start("html", &root, &[]) else {
        return;
    };
    for method in [
        Formatting::METHOD,
        Rename::METHOD,
        HoverRequest::METHOD,
        Completion::METHOD,
        crate::color::DocumentColor::METHOD,
        crate::links::DocumentLinkRequest::METHOD,
    ] {
        assert!(html.client.provides(method), "{method}");
    }
    let mut asked = Vec::new();
    let uri = open(&mut html, &root, "index.html", PAGE);
    // The style's CSS and the script's JavaScript are its own business.
    let found = messages(&problems(&mut html, &uri, &mut asked, &no_content));
    assert_eq!(
        found,
        ["css:Unknown property: 'colr'", "javascript:')' expected."]
    );
    assert_eq!(colours(&mut html, &uri), ["#ff0000", "#3366cc"]);
    let href = links(&mut html, &uri);
    assert_eq!(href.len(), 1);
    assert_eq!(
        href[0].target,
        crate::links::Target::File(root.join("style.css"), None)
    );
    // Completion inside the style is CSS's, inside the script JavaScript's.
    let labels = |h: &mut Harness, line: u32, character: u32| -> Vec<String> {
        let answer = h.ask::<Completion>(
            60,
            || CompletionParams {
                text_document_position: text_position(uri.clone(), line, character),
                work_done_progress_params: no_progress(),
                partial_result_params: Default::default(),
                context: None,
            },
            |v| !v.is_null(),
        );
        let items = answer.get("items").unwrap_or(&answer).as_array().cloned();
        let label = |i: &Value| i["label"].as_str().map(str::to_string);
        items.unwrap_or_default().iter().filter_map(label).collect()
    };
    let in_style = labels(&mut html, 5, 9);
    assert!(
        in_style.contains(&"color".to_string()),
        "{:?}",
        &in_style[..in_style.len().min(8)]
    );
    let in_script = labels(&mut html, 9, 2);
    assert!(in_script.contains(&"toFixed".to_string()), "{in_script:?}");
    let hover = html.ask::<HoverRequest>(
        60,
        || HoverParams {
            text_document_position_params: text_position(uri.clone(), 12, 8),
            work_done_progress_params: no_progress(),
        },
        |v| !v.is_null(),
    );
    assert!(crate::markup::hover_markdown(&serde_json::from_value(hover).unwrap()).contains("div"));
    // A tag's two names are one edit (left for the app: linked editing).
    let linked = html.ask::<LinkedEditingRange>(
        60,
        || LinkedEditingRangeParams {
            text_document_position_params: text_position(uri.clone(), 12, 8),
            work_done_progress_params: no_progress(),
        },
        |v| !v.is_null(),
    );
    assert_eq!(linked["ranges"].as_array().unwrap().len(), 2);
    // The whole page formatted, the embedded languages with it.
    let edits = format(&mut html, &uri);
    let text = edits
        .iter()
        .map(|e| e.new_text.as_str())
        .collect::<String>();
    assert!(text.contains("    .card {\n      colr: red;"), "{text}");
    assert!(text.contains("    const n = 1;"), "{text}");
    html.client.shutdown();
}

#[test]
fn the_json_server_formats_validates_and_asks_weep_for_a_schema() {
    let (dir, root) = folder();
    let Some(mut json) = start("json", &root, &[]) else {
        return;
    };
    let row = weep_lang::server("json").unwrap();
    // Without `provideFormatter` it would offer none.
    assert!(json.client.provides(Formatting::METHOD));
    assert!(json.client.provides(HoverRequest::METHOD));
    assert!(!json.client.provides(Rename::METHOD));
    let config = json.client.config().clone();
    let cache = dir.path().join("cache");
    let decide = |uri: &str| schemas::decide(uri, &config, row.defaults, Some(&cache));
    let mut asked = Vec::new();
    // A `package.json`: WEEP's own association names a schema on the web.
    // The server asks WEEP for it and is given the empty one: the syntax
    // error is reported, and nothing about a schema.
    let package = open(
        &mut json,
        &root,
        "package.json",
        "{\"name\": 1,\n \"x\": }\n",
    );
    let found = messages(&problems(&mut json, &package, &mut asked, &decide));
    assert_eq!(found, ["json:Value expected"]);
    assert_eq!(asked, ["https://json.schemastore.org/package.json"]);
    // A file that names its own: refused, and the file says why.
    let own = "{\"$schema\": \"https://example.org/own.schema.json\", \"a\": 1}\n";
    let named = open(&mut json, &root, "named.json", own);
    let found = messages(&problems(&mut json, &named, &mut asked, &decide));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("Unable to load schema"), "{found:?}");
    assert!(
        found[0].contains("weep.json.schemaDownload.enable"),
        "{found:?}"
    );
    assert_eq!(asked.last().unwrap(), "https://example.org/own.schema.json");
    // A schema kept from an earlier fetch answers without the network.
    let kept = "https://example.org/kept.schema.json";
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(
        schemas::cache_file(&cache, kept),
        "{\"properties\": {\"port\": {\"type\": \"number\"}}}",
    )
    .unwrap();
    let text = format!("{{\"$schema\": \"{kept}\", \"port\": \"eighty\"}}\n");
    let cached = open(&mut json, &root, "cached.json", &text);
    let found = messages(&problems(&mut json, &cached, &mut asked, &decide));
    assert_eq!(found, [":Incorrect type. Expected \"number\"."]);
    // A schema in a file beside it is read by the server itself, and the
    // JSON Schema drafts are built in: neither is asked for.
    let before = asked.len();
    std::fs::write(
        root.join("local.schema.json"),
        "{\"$schema\": \"http://json-schema.org/draft-07/schema#\", \"required\": [\"name\"]}",
    )
    .unwrap();
    let local = open(
        &mut json,
        &root,
        "local.json",
        "{\"$schema\": \"./local.schema.json\"}\n",
    );
    let found = messages(&problems(&mut json, &local, &mut asked, &decide));
    assert_eq!(found, [":Missing property \"name\"."]);
    let draft = "{\"$schema\": \"http://json-schema.org/draft-07/schema#\", \"type\": 5}\n";
    let meta = open(&mut json, &root, "meta.json", draft);
    let found = problems(&mut json, &meta, &mut asked, &decide);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(asked.len(), before, "{asked:?}");
    // Comments are JSON's errors and no error in the files that take them.
    let commented = "{\n  // note\n  \"a\": 1\n}\n";
    let plain = open(&mut json, &root, "plain.json", commented);
    assert!(!problems(&mut json, &plain, &mut asked, &decide).is_empty());
    let config_file = open(&mut json, &root, "tsconfig.json", commented);
    let found = problems(&mut json, &config_file, &mut asked, &decide);
    assert!(found.is_empty(), "{found:?}");
    // Formatting.
    let edits = format(&mut json, &named);
    assert!(edits.iter().any(|e| e.new_text.contains('\n')), "{edits:?}");
    json.client.shutdown();
}
