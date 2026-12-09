//! Svelte (the Svelte lane's; `docs/web/svelte.md`):
//! `svelte-language-server`, its own TypeScript inside, and
//! `typescript-svelte-plugin` in vtsls.
//!
//! Needs `WEEP_TEST_NODE_MODULES` holding `svelte-language-server`,
//! `typescript-svelte-plugin` and `typescript@6` (or `svelteserver` on
//! `PATH`); skipped without. The plugin's test needs vtsls on `PATH`
//! (`nix-shell -p vtsls`); the Svelte 4 project's test a `node_modules`
//! holding `svelte@4`, named by `WEEP_TEST_SVELTE4`.

use super::*;
use crate::client::Event;
use serde_json::json;

const APP: &str = "<script lang=\"ts\">
  let count: number = 0;
  count.toF
</script>
<button>{count}</button>
";

#[test]
fn the_svelte_server_completes_a_components_script() {
    let Some(server) = program("svelteserver") else {
        eprintln!("skipped: no svelteserver");
        return;
    };
    let (_dir, root) = project(&[
        ("App.svelte", APP),
        ("package.json", "{\"name\": \"p\", \"private\": true}"),
    ]);
    let mut h = start("svelte", server, &root);
    let uri = open(&mut h, &root.join("App.svelte"), APP);
    let labels = labels(&mut h, &uri, after(APP, "count.toF"), 60);
    assert!(labels.iter().any(|l| l == "toFixed"), "{labels:?}");
}

/// A Svelte 5 page: runes, a child component, a script module, and in each
/// of the three parts something to complete, hover, follow and report.
const PAGE: &str = "<script lang=\"ts\">
  import Child from './Child.svelte';
  import { greet } from './lib';
  let count: number = $state(0);
  let bad: number = \"x\";
</script>

<Child name=\"a\" />
<button onclick={() => count++}>{count.toFixed()} {greet(\"x\")}</button>
<img src=\"a.png\">
{nope}
{count.toPr}

<style>
  button { colo: red; }
  .unused { color: red; }
</style>
";

const CHILD: &str = "<script lang=\"ts\">
  let { name }: { name: string } = $props();
</script>
<p>{name}</p>
";

const LIB: &str = "export function greet(n: string): string {
  return n;
}
";

const TSCONFIG: &str = r#"{"compilerOptions": {"target": "ES2022", "module": "ESNext",
"moduleResolution": "Bundler", "strict": true, "noEmit": true, "verbatimModuleSyntax": true},
"include": ["**/*.ts", "**/*.svelte"]}"#;

const PACKAGE: &str = r#"{"name": "p", "private": true, "type": "module"}"#;

/// The project's `node_modules/svelte` linked to `svelte`'s folder.
fn link_svelte(root: &Path, svelte: &Path) {
    let modules = root.join("node_modules");
    std::fs::create_dir_all(&modules).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(svelte, modules.join("svelte")).unwrap();
    #[cfg(not(unix))]
    let _ = svelte;
}

/// The last diagnostics published for `uri` once `done` holds for them,
/// within `secs` (the server publishes several times while it loads).
fn diagnostics(
    h: &mut Harness,
    uri: &Url,
    secs: u64,
    done: impl Fn(&[lsp_types::Diagnostic]) -> bool,
) -> Vec<lsp_types::Diagnostic> {
    let mut last = Vec::new();
    let found = h.wait(secs, |e| match e {
        Event::Diagnostics(p) if &p.uri == uri => {
            last = p.diagnostics.clone();
            done(&p.diagnostics).then_some(())
        }
        _ => None,
    });
    let _ = found;
    last
}

/// The diagnostics last published for `uri` after a few quiet seconds,
/// `got` when none came since.
fn settled(
    h: &mut Harness,
    uri: &Url,
    got: Vec<lsp_types::Diagnostic>,
) -> Vec<lsp_types::Diagnostic> {
    h.settle(3);
    h.drain()
        .into_iter()
        .filter_map(|e| match e {
            Event::Diagnostics(p) if &p.uri == uri => Some(p.diagnostics),
            _ => None,
        })
        .next_back()
        .unwrap_or(got)
}

fn messages(d: &[lsp_types::Diagnostic]) -> Vec<String> {
    d.iter()
        .map(|d| {
            format!(
                "{}:{} {}",
                d.range.start.line,
                d.source.clone().unwrap_or_default(),
                d.message.lines().next().unwrap_or_default()
            )
        })
        .collect()
}

/// A request by its method, answered within a minute.
fn ask(h: &mut Harness, method: &str, params: Value) -> Value {
    let id = h.client.request_raw(method, params);
    h.response(id, 60).unwrap_or(Value::Null)
}

fn at(uri: &Url, (line, character): (u32, u32)) -> Value {
    json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}})
}

/// The files a definition's answer points into.
fn targets(answer: &Value) -> Vec<String> {
    let list = match answer {
        Value::Array(list) => list.clone(),
        Value::Null => Vec::new(),
        one => vec![one.clone()],
    };
    list.iter()
        .filter_map(|l| l.get("targetUri").or(l.get("uri")).and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

#[test]
fn a_svelte_5_page_answers_in_its_script_markup_and_style() {
    let (Some(server), Some(modules)) = (program("svelteserver"), node_modules()) else {
        eprintln!("skipped: no svelteserver or no WEEP_TEST_NODE_MODULES");
        return;
    };
    let (_dir, root) = project(&[
        ("src/App.svelte", PAGE),
        ("src/Child.svelte", CHILD),
        ("src/lib.ts", LIB),
        ("tsconfig.json", TSCONFIG),
        ("package.json", PACKAGE),
    ]);
    link_svelte(&root, &modules.join("svelte"));
    let mut h = start("svelte", server, &root);
    let uri = open(&mut h, &root.join("src/App.svelte"), PAGE);
    // The problems of all three parts, the compiler's and TypeScript's.
    let found = diagnostics(&mut h, &uri, 90, |d| {
        let m = messages(d).join("\n");
        m.contains("nope") && m.contains("unused") && m.contains("alt")
    });
    let m = messages(&found).join("\n");
    assert!(
        m.contains("4:ts Type 'string' is not assignable to type 'number'"),
        "{m}"
    );
    assert!(m.contains("10:ts Cannot find name 'nope'"), "{m}");
    assert!(m.contains("9:svelte") && m.contains("alt"), "{m}");
    assert!(m.contains("14:css") || m.contains("15:svelte"), "{m}");
    // Completion in the script, the markup and the style.
    let markup = labels(&mut h, &uri, after(PAGE, "{count.toPr"), 60);
    assert!(markup.iter().any(|l| l == "toPrecision"), "{markup:?}");
    let style = labels(&mut h, &uri, after(PAGE, "button { colo"), 60);
    assert!(style.iter().any(|l| l == "color"), "{style:?}");
    let tag = labels(&mut h, &uri, after(PAGE, "<Chi"), 60);
    assert!(tag.iter().any(|l| l == "Child"), "{tag:?}");
    // Hover in the markup, the script and the style.
    let markup = hover(&mut h, &uri, after(PAGE, "{cou")).unwrap_or_default();
    assert!(markup.contains("number"), "{markup}");
    let script = hover(&mut h, &uri, after(PAGE, "let b")).unwrap_or_default();
    assert!(script.contains("number"), "{script}");
    let style = hover(&mut h, &uri, after(PAGE, ".unused { co")).unwrap_or_default();
    assert!(style.to_lowercase().contains("color"), "{style}");
    // Definition: a component's tag to its file, an import to the module.
    let child = ask(
        &mut h,
        "textDocument/definition",
        at(&uri, after(PAGE, "<Chi")),
    );
    assert!(
        targets(&child).iter().any(|t| t.ends_with("Child.svelte")),
        "{child}"
    );
    let greet = ask(
        &mut h,
        "textDocument/definition",
        at(&uri, after(PAGE, "{gre")),
    );
    assert!(
        targets(&greet).iter().any(|t| t.ends_with("lib.ts")),
        "{greet}"
    );
    // `html/tag`: what closing a tag would insert (WEEP has no hook for
    // it yet: `docs/web/svelte.md`).
    let typed = PAGE.replace("{nope}", "<div>{nope}");
    h.client
        .notify::<lsp_types::notification::DidChangeTextDocument>(
            lsp_types::DidChangeTextDocumentParams {
                text_document: lsp_types::VersionedTextDocumentIdentifier {
                    uri: uri.clone(),
                    version: 2,
                },
                content_changes: vec![lsp_types::TextDocumentContentChangeEvent {
                    range: None,
                    range_length: None,
                    text: typed.clone(),
                }],
            },
        );
    let closing = ask(&mut h, "html/tag", at(&uri, after(&typed, "<div>")));
    assert_eq!(closing, json!("$0</div>"));
}

#[test]
fn settings_reach_the_server_at_the_start_and_on_change() {
    let (Some(server), Some(modules)) = (program("svelteserver"), node_modules()) else {
        eprintln!("skipped: no svelteserver or no WEEP_TEST_NODE_MODULES");
        return;
    };
    let page = "<script lang=\"ts\">\n  let n = 1;\n</script>\n<img src=\"a.png\">{n}\n";
    let (_dir, root) = project(&[
        ("App.svelte", page),
        ("tsconfig.json", TSCONFIG),
        ("package.json", PACKAGE),
    ]);
    link_svelte(&root, &modules.join("svelte"));
    // A warning the user's settings silence, sent at the start
    // (`initializationOptions.configuration`).
    let ignore = json!({"plugin": {"svelte": {"compilerWarnings": {
        "a11y_missing_attribute": "ignore"
    }}}});
    let mut h = start_with("svelte", server, &root, |config| *config = ignore.clone());
    let uri = open(&mut h, &root.join("App.svelte"), page);
    let first = diagnostics(&mut h, &uri, 60, |_| true);
    let last = settled(&mut h, &uri, first);
    assert!(
        !messages(&last).join("\n").contains("alt"),
        "{:?}",
        messages(&last)
    );
    // Changed to an error: pushed whole (`workspace/didChangeConfiguration`),
    // read at the next check of the file. (The server lays what it is sent
    // over what it had: a key dropped from the settings keeps its value
    // until the server starts again, but `compilerWarnings`, which it takes
    // whole.)
    h.client
        .set_config(json!({"plugin": {"svelte": {"compilerWarnings": {
            "a11y_missing_attribute": "error"
        }}}}));
    h.client
        .notify::<lsp_types::notification::DidChangeTextDocument>(
            lsp_types::DidChangeTextDocumentParams {
                text_document: lsp_types::VersionedTextDocumentIdentifier {
                    uri: uri.clone(),
                    version: 2,
                },
                content_changes: vec![lsp_types::TextDocumentContentChangeEvent {
                    range: None,
                    range_length: None,
                    text: format!("{page}\n"),
                }],
            },
        );
    let error = |d: &lsp_types::Diagnostic| {
        d.message.contains("alt") && d.severity == Some(lsp_types::DiagnosticSeverity::ERROR)
    };
    let now = diagnostics(&mut h, &uri, 60, |d| d.iter().any(error));
    assert!(now.iter().any(error), "{:?}", messages(&now));
}

/// A Svelte 4 component: `export let`, `$:`, `on:click`, a slot.
const LEGACY: &str = "<script lang=\"ts\">
  export let name: string;
  let count = 0;
  $: doubled = count * 2;
</script>

<button on:click={() => count++}>{name} {doubled.toFi}</button>
<slot />
";

#[test]
fn a_svelte_4_project_is_read_as_svelte_4() {
    let (Some(server), Some(svelte4)) = (
        program("svelteserver"),
        std::env::var_os("WEEP_TEST_SVELTE4").map(PathBuf::from),
    ) else {
        eprintln!("skipped: no svelteserver or no WEEP_TEST_SVELTE4");
        return;
    };
    let (_dir, root) = project(&[
        ("Legacy.svelte", LEGACY),
        ("tsconfig.json", TSCONFIG),
        ("package.json", PACKAGE),
    ]);
    link_svelte(&root, &svelte4.join("svelte"));
    let mut h = start("svelte", server, &root);
    let uri = open(&mut h, &root.join("Legacy.svelte"), LEGACY);
    let labels = labels(&mut h, &uri, after(LEGACY, "doubled.toFi"), 60);
    assert!(labels.iter().any(|l| l == "toFixed"), "{labels:?}");
    let doubled = hover(&mut h, &uri, after(LEGACY, "{doub")).unwrap_or_default();
    assert!(doubled.contains("number"), "{doubled}");
    // Nothing of Svelte 4's syntax is a problem.
    let found = diagnostics(&mut h, &uri, 30, |_| true);
    h.settle(2);
    let m = messages(&found);
    assert!(
        !m.iter()
            .any(|m| m.contains("deprecated") || m.contains("legacy")),
        "{m:?}"
    );
}

#[test]
fn a_project_without_svelte_is_read_with_the_servers_own() {
    let Some(server) = program("svelteserver") else {
        eprintln!("skipped: no svelteserver");
        return;
    };
    let (_dir, root) = project(&[("App.svelte", APP), ("package.json", PACKAGE)]);
    let mut h = start("svelte", server, &root);
    let uri = open(&mut h, &root.join("App.svelte"), APP);
    let labels = labels(&mut h, &uri, after(APP, "count.toF"), 60);
    assert!(labels.iter().any(|l| l == "toFixed"), "{labels:?}");
    h.settle(2);
    // What it says: nothing shown to the user (`window/showMessage`).
    let said: Vec<String> = h
        .drain()
        .into_iter()
        .filter_map(|e| match e {
            Event::Message { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert!(said.is_empty(), "{said:?}");
}

const USES: &str = "<script lang=\"ts\">
  import * as lib from './lib';
  lib.b
</script>
";

#[test]
fn script_files_edited_and_created_reach_the_server() {
    let Some(server) = program("svelteserver") else {
        eprintln!("skipped: no svelteserver");
        return;
    };
    let (_dir, root) = project(&[
        ("Uses.svelte", USES),
        ("lib.ts", "export const a = 1;\n"),
        ("tsconfig.json", TSCONFIG),
        ("package.json", PACKAGE),
    ]);
    let mut h = start("svelte", server, &root);
    let uri = open(&mut h, &root.join("Uses.svelte"), USES);
    let place = after(USES, "lib.b");
    let before = labels(&mut h, &uri, place, 60);
    assert!(!before.iter().any(|l| l == "bee"), "{before:?}");
    // Edited and not saved: only `$/onDidChangeTsOrJsFile` with the text
    // tells the server.
    let lib = crate::uri(&root.join("lib.ts")).unwrap();
    let edited = "export const a = 1;\nexport const bee = 2;\n";
    h.client.notify_raw(
        "$/onDidChangeTsOrJsFile",
        json!({"uri": lib, "changes": [{"text": edited}]}),
    );
    let after_edit = labels(&mut h, &uri, place, 60);
    assert!(after_edit.iter().any(|l| l == "bee"), "{after_edit:?}");
    // A file created on the disk: the server's own watcher sees it.
    let more = "<script lang=\"ts\">\n  import { c } from './more';\n  c.toF\n</script>\n";
    std::fs::write(root.join("more.ts"), "export const c = 3;\n").unwrap();
    std::fs::write(root.join("More.svelte"), more).unwrap();
    h.settle(2);
    let more_uri = open(&mut h, &root.join("More.svelte"), more);
    let found = labels(&mut h, &more_uri, after(more, "c.toF"), 60);
    assert!(found.iter().any(|l| l == "toFixed"), "{found:?}");
}

/// The page a script file imports, through vtsls with
/// `typescript-svelte-plugin`.
const COUNTER: &str = "<script lang=\"ts\" module>
  export function makeCounter(start: number) {
    return start + 1;
  }
</script>
<script lang=\"ts\">
  let n = makeCounter(1);
</script>
<p>{n}</p>
";

const MAIN: &str = "import { makeCounter } from './Counter.svelte';
const total: number = makeCounter(2);
console.log(total);
";

#[test]
fn script_files_see_components_through_the_typescript_plugin() {
    let (Some(vtsls), Some(svelte_program), Some(modules)) = (
        servers::find_on_path("vtsls"),
        program("svelteserver"),
        node_modules(),
    ) else {
        eprintln!("skipped: no vtsls on PATH, no svelteserver or no WEEP_TEST_NODE_MODULES");
        return;
    };
    let (_dir, root) = project(&[
        ("src/Counter.svelte", COUNTER),
        ("src/main.ts", MAIN),
        ("tsconfig.json", TSCONFIG),
        ("package.json", PACKAGE),
    ]);
    link_svelte(&root, &modules.join("svelte"));
    let row = weep_lang::server("svelte").unwrap();
    let plugin = row.ts_plugin.as_ref().unwrap();
    let location = servers::plugin_location(plugin.name, &root, Some(&svelte_program), None)
        .expect("the plugin beside the server");
    let plugins = servers::global_plugins(&[(plugin, location)]);
    let at_ = weep_lang::server("typescript").unwrap().programs[0]
        .plugins_at
        .unwrap();
    // As a user who wants a rename to reach the declaration, not to alias
    // the import (`typescript.preferences.useAliasesForRenames`, true by
    // default as in VS Code).
    let row = weep_lang::server("typescript").unwrap();
    let mut command = crate::ServerCommand {
        name: row.name.into(),
        program: vtsls,
        args: row.programs[0].args.iter().map(|a| a.to_string()).collect(),
        row: Some(row),
        init_patch: None,
        env: Vec::new(),
    };
    let workspace =
        serde_json::from_str(r#"{"weep.typescript.preferences.useAliasesForRenames": false}"#)
            .unwrap();
    let (mut config, sections) = servers::trusted(row, &workspace, &serde_json::Map::new());
    servers::set_plugins(&mut config, at_, plugins);
    command.set_init_settings(&config, &sections);
    let mut types = Harness::start_command(&command, &root, config, sections);
    let main = open(&mut types, &root.join("src/main.ts"), MAIN);
    // Go to definition from the script file lands in the component.
    let place = after(MAIN, "const total: number = makeC");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
    let found = loop {
        let answer = ask(&mut types, "textDocument/definition", at(&main, place));
        let found = targets(&answer);
        if found.iter().any(|t| t.ends_with("Counter.svelte"))
            || std::time::Instant::now() >= deadline
        {
            break found;
        }
        types.settle(1);
    };
    assert!(
        found.iter().any(|t| t.ends_with("Counter.svelte")),
        "{found:?}"
    );
    // Renamed in the script file: the component's declaration is renamed
    // too.
    let edit = ask(
        &mut types,
        "textDocument/rename",
        json!({"textDocument": {"uri": main}, "position": {"line": place.0, "character": place.1},
               "newName": "createCounter"}),
    );
    let text = edit.to_string();
    assert!(text.contains("Counter.svelte"), "{text}");
    assert!(text.contains("main.ts"), "{text}");
}
