//! Astro (the Astro lane's; `docs/web/astro.md`): `@astrojs/language-server`,
//! which cannot start without a TypeScript (`typescript.tsdk`, the row's
//! `Tsdk::InitOption`).
//!
//! Needs `WEEP_TEST_NODE_MODULES` holding `@astrojs/language-server` and
//! `typescript@6`; skipped without.

use super::*;
use crate::client::Event;
use lsp_types::request::GotoDefinition;
use lsp_types::GotoDefinitionParams;
use serde_json::json;

const PAGE: &str = "---
const title: string = \"x\";
title.toU
---
<h1>{title}</h1>
";

#[test]
fn the_astro_server_starts_with_a_typescript_and_completes_the_frontmatter() {
    let Some(server) = program("astro-ls") else {
        eprintln!("skipped: no astro-ls");
        return;
    };
    let (_dir, root) = project(&[
        ("src/pages/index.astro", PAGE),
        ("package.json", "{\"name\": \"p\", \"private\": true}"),
    ]);
    // `start` tells it of the TypeScript beside it; it would not become
    // ready otherwise.
    let mut h = start("astro", server, &root);
    let uri = open(&mut h, &root.join("src/pages/index.astro"), PAGE);
    let labels = labels(&mut h, &uri, after(PAGE, "title.toU"), 60);
    assert!(labels.iter().any(|l| l == "toUpperCase"), "{labels:?}");
}

const TSCONFIG: &str = r#"{"compilerOptions": {"target": "ES2022", "module": "ESNext",
"moduleResolution": "Bundler", "strict": true, "noEmit": true},
"include": ["src/**/*"]}"#;

const CARD: &str = "---
interface Props { label: string }
const { label } = Astro.props;
---
<p>{label}</p>
";

/// A page: a component imported in the frontmatter, an expression in the
/// markup, a script; a type error in each of the three.
const INDEX: &str = "---
import Card from '../components/Card.astro';
const title: string = \"Home\";
const wrong: number = \"one\";
---
<Card label={title} />
<h1>{title.toLowerCase()} {missing}</h1>
<script>
  const count: number = 1;
  count.toFix;
  const bad: string = 2;
</script>
";

#[test]
fn the_astro_server_answers_in_the_frontmatter_the_markup_and_a_script() {
    let Some(server) = program("astro-ls") else {
        eprintln!("skipped: no astro-ls");
        return;
    };
    let (_dir, root) = project(&[
        ("src/pages/index.astro", INDEX),
        ("src/components/Card.astro", CARD),
        ("tsconfig.json", TSCONFIG),
        // No `astro` in it: the server says nothing of a missing Astro.
        ("package.json", "{\"name\": \"p\", \"private\": true}"),
    ]);
    let mut h = start("astro", server, &root);
    let page = root.join("src/pages/index.astro");
    let uri = open(&mut h, &page, INDEX);

    // Completion in the markup's expression and in the script.
    let template = labels(&mut h, &uri, after(INDEX, "{title.toLower"), 60);
    assert!(template.iter().any(|l| l == "toLowerCase"), "{template:?}");
    let script = labels(&mut h, &uri, after(INDEX, "count.toFix"), 60);
    assert!(script.iter().any(|l| l == "toFixed"), "{script:?}");

    // Hover in the frontmatter and in the markup.
    let front = hover(&mut h, &uri, after(INDEX, "const tit")).unwrap_or_default();
    assert!(front.contains("title: string"), "{front}");
    let markup = hover(&mut h, &uri, after(INDEX, "{title.toLowerC")).unwrap_or_default();
    assert!(markup.contains("toLowerCase"), "{markup}");

    // Definition of the component, from the frontmatter and from the tag.
    for at in [after(INDEX, "import Car"), after(INDEX, "<Car")] {
        let answer = h.ask::<GotoDefinition>(
            60,
            || GotoDefinitionParams {
                text_document_position_params: position(&uri, at),
                work_done_progress_params: no_progress(),
                partial_result_params: Default::default(),
            },
            |v| !v.is_null() && v.as_array().is_none_or(|a| !a.is_empty()),
        );
        assert!(answer.to_string().contains("Card.astro"), "{answer}");
    }

    // The type errors of the three parts, pushed.
    let messages = h
        .wait(90, |e| match e {
            Event::Diagnostics(p) if p.uri == uri && p.diagnostics.len() >= 3 => Some(
                p.diagnostics
                    .iter()
                    .map(|d| (d.range.start.line, d.message.clone()))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .expect("diagnostics");
    let line = |needle: &str| after(INDEX, needle).0;
    for needle in ["const wrong", "{missing", "const bad"] {
        assert!(
            messages.iter().any(|(l, _)| *l == line(needle)),
            "{needle}: {messages:?}"
        );
    }
    // Nothing said in a window.
    let said: Vec<String> = h
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Message { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(said.is_empty(), "{said:?}");
}

/// A content entry whose frontmatter names its schema by an `http:`
/// address (YAML's modeline), which Volar reads through request-light.
fn post(port: u16) -> String {
    format!(
        "---\n# yaml-language-server: $schema=http://127.0.0.1:{port}/post.schema.json\ntitle: 1\n---\nText.\n"
    )
}

/// Starts Astro's server on a content collection's entry (with
/// `contentIntellisense`, which WEEP leaves off, so that its YAML service
/// runs at all) with the `http` section `user`'s settings give, asks about
/// the entry, and counts the connections a listener at the schema's
/// address saw.
fn schema_reads(user: Value) -> usize {
    let server = program("astro-ls").unwrap();
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // Each request answered with an empty schema, and counted.
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            count.fetch_add(1, Ordering::SeqCst);
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let body = "{}";
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let (_dir, root) = project(&[
        ("src/content/blog/post.md", &post(port)),
        ("package.json", "{\"name\": \"p\", \"private\": true}"),
    ]);
    let entry = root.join("src/content/blog/post.md");
    let key = crate::uri(&entry).unwrap().to_string().to_lowercase();
    let collections = json!({"collections": [{"name": "blog"}], "entries": {key: "blog"}});
    let folder = root.join(".astro/collections");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("collections.json"), collections.to_string()).unwrap();
    std::fs::write(folder.join("blog.schema.json"), "{\"type\": \"object\"}").unwrap();

    let row = weep_lang::server("astro").unwrap();
    let mut command = crate::ServerCommand {
        name: row.name.into(),
        program: server.clone(),
        args: vec!["--stdio".into()],
        row: Some(row),
        init_patch: Some(json!({"contentIntellisense": true})),
    };
    command.set_tsdk(&servers::tsdk(&root, Some(&server), None).unwrap());
    let none = serde_json::Map::new();
    let user = user.as_object().cloned().unwrap_or_default();
    let (config, sections) = servers::trusted(row, &none, &user);
    let mut h = Harness::start_command(&command, &root, config, sections);
    let uri = open(&mut h, &entry, &post(port));
    for _ in 0..3 {
        let _ = hover(&mut h, &uri, after(&post(port), "tit"));
        h.settle(2);
    }
    seen.load(Ordering::SeqCst)
}

#[test]
fn volars_http_reading_goes_to_the_dead_proxy_unless_downloads_are_on() {
    if program("astro-ls").is_none() {
        eprintln!("skipped: no astro-ls");
        return;
    }
    // WEEP's settings: the schema is asked of no one.
    assert_eq!(schema_reads(json!({})), 0);
    // The user's own downloads on: the same entry reads it.
    assert!(schema_reads(json!({"weep.json.schemaDownload.enable": true})) > 0);
}

const DATA: &str = "export const greeting: string = \"hi\";\n";

const UTIL: &str = "import Card from './components/Card.astro';
export const Shown = Card;
";

const HOME: &str = "---
import { greeting } from '../lib/data';
---
<p>{greeting}</p>
";

/// The edits of a rename answer, as `(file name, new text)`.
fn renamed(answer: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut add = |uri: &str, edits: &Value| {
        let name = uri.rsplit('/').next().unwrap_or_default().to_string();
        for e in edits.as_array().into_iter().flatten() {
            out.push((
                name.clone(),
                e["newText"].as_str().unwrap_or_default().into(),
            ));
        }
    };
    if let Some(changes) = answer["changes"].as_object() {
        for (uri, edits) in changes {
            add(uri, edits);
        }
    }
    for change in answer["documentChanges"].as_array().into_iter().flatten() {
        add(
            change["textDocument"]["uri"].as_str().unwrap_or_default(),
            &change["edits"],
        );
    }
    out.sort();
    out
}

fn rename(h: &mut Harness, uri: &Url, at: (u32, u32), name: &str) -> Value {
    let params = || lsp_types::RenameParams {
        text_document_position: position(uri, at),
        new_name: name.into(),
        work_done_progress_params: no_progress(),
    };
    h.ask::<lsp_types::request::Rename>(60, params, |v| !v.is_null())
}

/// `@astrojs/ts-plugin` in vtsls: a `.ts` file sees the `.astro` files it
/// imports, its definition goes into them, and a rename in a `.ts` file
/// reaches the `.astro` files that import from it.
#[test]
fn the_ts_plugin_lets_script_files_see_components() {
    let (Some(vtsls), Some(astro)) = (servers::find_on_path("vtsls"), program("astro-ls")) else {
        eprintln!("skipped: no vtsls on PATH or no astro-ls");
        return;
    };
    let (_dir, root) = project(&[
        ("src/components/Card.astro", CARD),
        ("src/lib/data.ts", DATA),
        ("src/util.ts", UTIL),
        ("src/pages/index.astro", HOME),
        ("tsconfig.json", TSCONFIG),
        ("package.json", "{\"name\": \"p\", \"private\": true}"),
    ]);
    let codes_of = |types: &mut Harness, util: &Url| {
        types
            .wait(90, |e| match e {
                Event::Diagnostics(p) if p.uri == *util => Some(
                    p.diagnostics
                        .iter()
                        .map(|d| format!("{:?} {}", d.code, d.message))
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            })
            .expect("util.ts' diagnostics")
    };
    // Without the plugin the import is unknown to TypeScript (2307).
    let mut bare = start("typescript", vtsls.clone(), &root);
    let util = open(&mut bare, &root.join("src/util.ts"), UTIL);
    let codes = codes_of(&mut bare, &util);
    assert!(codes.iter().any(|c| c.contains("2307")), "{codes:?}");
    drop(bare);
    let row = weep_lang::server("astro").unwrap();
    let plugin = row.ts_plugin.as_ref().unwrap();
    let location = servers::plugin_location(plugin.name, &root, Some(&astro), None)
        .expect("the plugin beside the server");
    let plugins = servers::global_plugins(&[(plugin, location)]);
    let at = weep_lang::server("typescript").unwrap().programs[0]
        .plugins_at
        .unwrap();
    let mut types = start_with("typescript", vtsls, &root, |config| {
        servers::set_plugins(config, at, plugins)
    });
    let util = open(&mut types, &root.join("src/util.ts"), UTIL);
    // The import resolves: no "Cannot find module" (2307).
    let codes = codes_of(&mut types, &util);
    assert!(!codes.iter().any(|c| c.contains("2307")), "{codes:?}");
    // Its definition is in the component.
    let answer = types.ask::<GotoDefinition>(
        60,
        || GotoDefinitionParams {
            text_document_position_params: position(&util, after(UTIL, "= Car")),
            work_done_progress_params: no_progress(),
            partial_result_params: Default::default(),
        },
        |v| v.to_string().contains("Card.astro"),
    );
    assert!(answer.to_string().contains("Card.astro"), "{answer}");
    // A rename in the `.ts` file reaches the page that imports it.
    let data = open(&mut types, &root.join("src/lib/data.ts"), DATA);
    let edits = renamed(&rename(
        &mut types,
        &data,
        after(DATA, "const gree"),
        "hello",
    ));
    assert!(
        edits.iter().any(|(f, _)| f == "index.astro"),
        "vtsls: {edits:?}"
    );
    // From the page, Astro's server renames as TypeScript does an import:
    // the page's name, the module's kept (`greeting as hello`).
    let mut page = start("astro", astro, &root);
    let home = open(&mut page, &root.join("src/pages/index.astro"), HOME);
    let edits = renamed(&rename(&mut page, &home, after(HOME, "{gree"), "hello"));
    assert_eq!(
        edits,
        [
            ("index.astro".to_string(), "greeting as hello".to_string()),
            ("index.astro".to_string(), "hello".to_string())
        ]
    );
}

/// The server's `window/showMessage` texts so far.
fn said(h: &Harness) -> Vec<String> {
    h.events
        .iter()
        .filter_map(|e| match e {
            Event::Message { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// The two warnings the row says in WEEP's words (`Server::messages`) are
/// the server's own: a missing Astro where `package.json` names it, at the
/// start; a missing Prettier plugin only when asked to format.
#[test]
fn the_servers_warnings_are_the_ones_the_row_rewords() {
    let Some(server) = program("astro-ls") else {
        eprintln!("skipped: no astro-ls");
        return;
    };
    let (_dir, root) = project(&[
        ("src/pages/index.astro", INDEX),
        ("tsconfig.json", TSCONFIG),
        (
            "package.json",
            "{\"name\": \"p\", \"private\": true, \"dependencies\": {\"astro\": \"^5\"}}",
        ),
    ]);
    let row = weep_lang::server("astro").unwrap();
    let reworded = |text: &str| row.messages.iter().position(|m| text.starts_with(m.starts));
    let mut h = start("astro", server, &root);
    let uri = open(&mut h, &root.join("src/pages/index.astro"), INDEX);
    let _ = labels(&mut h, &uri, after(INDEX, "{title.toLower"), 60);
    h.settle(2);
    let before = said(&h);
    assert_eq!(before.len(), 1, "{before:?}");
    assert_eq!(reworded(&before[0]), Some(0), "{before:?}");
    // Its Prettier has no Astro plugin beside it: nothing formatted.
    let id = h.client.request_raw(
        "textDocument/formatting",
        json!({"textDocument": {"uri": uri}, "options": {"tabSize": 2, "insertSpaces": true}}),
    );
    assert_eq!(h.response(id, 60).ok(), Some(Value::Null));
    h.settle(2);
    let after = said(&h);
    assert_eq!(after.len(), 2, "{after:?}");
    assert_eq!(reworded(&after[1]), Some(1), "{after:?}");
}

/// The TypeScript the server is told of: the project's own where it has
/// one it can load (6 or older), the one beside the server where the
/// project's cannot be (TypeScript 7 has no `typescript.js`).
#[cfg(unix)]
#[test]
fn the_server_loads_the_projects_typescript_where_it_can() {
    let (Some(server), Some(modules)) = (program("astro-ls"), node_modules()) else {
        eprintln!("skipped: no astro-ls in WEEP_TEST_NODE_MODULES");
        return;
    };
    let beside = modules.join("typescript").join("lib");
    // A project with a usable TypeScript (the scratch one, linked in).
    let (_dir, root) = project(&[
        ("src/pages/index.astro", PAGE),
        ("package.json", "{\"name\": \"p\", \"private\": true}"),
    ]);
    std::fs::create_dir_all(root.join("node_modules")).unwrap();
    std::os::unix::fs::symlink(
        modules.join("typescript"),
        root.join("node_modules/typescript"),
    )
    .unwrap();
    assert_eq!(
        servers::tsdk(&root, Some(&server), None),
        Some(root.join("node_modules/typescript/lib"))
    );
    let mut h = start("astro", server.clone(), &root);
    let uri = open(&mut h, &root.join("src/pages/index.astro"), PAGE);
    let own = labels(&mut h, &uri, after(PAGE, "title.toU"), 60);
    assert!(own.iter().any(|l| l == "toUpperCase"), "{own:?}");
    drop(h);
    // A project with TypeScript 7's folder: the server's own.
    let (_dir7, root7) = project(&[
        ("src/pages/index.astro", PAGE),
        ("node_modules/typescript/lib/tsc.js", ""),
        ("package.json", "{\"name\": \"p\", \"private\": true}"),
    ]);
    let chosen = servers::tsdk(&root7, Some(&server), None).unwrap();
    assert_eq!(
        chosen.canonicalize().unwrap(),
        beside.canonicalize().unwrap()
    );
    let mut h = start("astro", server, &root7);
    let uri = open(&mut h, &root7.join("src/pages/index.astro"), PAGE);
    let theirs = labels(&mut h, &uri, after(PAGE, "title.toU"), 60);
    assert!(theirs.iter().any(|l| l == "toUpperCase"), "{theirs:?}");
}
