//! Vue (the Vue lane's; `docs/web/vue.md`): `@vue/language-server` beside
//! vtsls with `@vue/typescript-plugin` (the hybrid mode), the relay between
//! them done by hand as `workspace/smart/frameworks.rs` does it. What each
//! server answers in a component's script and template, the diagnostics of
//! both, references and rename across `.vue` and `.ts` files, the plugin
//! given by a settings change after vtsls started, and a Vue 2 project.
//!
//! Needs vtsls on `PATH` (`nix-shell -p vtsls`) and
//! `WEEP_TEST_NODE_MODULES` holding `@vue/language-server` and
//! `typescript@6`; skipped without them.

use super::*;
use crate::client::Event;
use crate::relay;
use serde_json::json;
use std::time::{Duration, Instant};

const APP: &str = "<script setup lang=\"ts\">
import MyButton from './MyButton.vue'
import { useCount } from './store'
const count: number = useCount()
</script>
<template>
  <div>{{ count }} <My</div>
  <MyButton label=\"go\" />
  <p v-else class=\"card\">{{ nope }}</p>
</template>
<style scoped>
.card { color: red }
</style>
";

const BUTTON: &str = "<script setup lang=\"ts\">
defineProps<{ label: string }>()
</script>
<template><button>{{ label }}</button></template>
";

const STORE: &str = "export function useCount(): number {
  return 1
}
";

const MAIN: &str = "import { useCount } from './store'
import App from './App.vue'
export const n: number = useCount()
export { App }
";

const TSCONFIG: &str = r#"{"compilerOptions": {"target": "ES2022", "module": "ESNext",
"moduleResolution": "Bundler", "strict": true, "jsx": "preserve", "noEmit": true},
"include": ["*.vue", "*.ts"]}"#;

/// The two servers on one project, the relay between them run by hand.
struct Pair {
    vue: Harness,
    types: Harness,
    root: PathBuf,
    /// The commands relayed so far, and how many answers had a body.
    relayed: Vec<String>,
    bodies: usize,
    _dir: tempfile::TempDir,
}

/// Which server a request goes to.
#[derive(Clone, Copy)]
enum To {
    Vue,
    Types,
}

impl Pair {
    /// vtsls (with the plugin from its start, or without: given later by
    /// [`Pair::give_plugin`]) and the Vue server on `files`; `None` when
    /// either is missing.
    fn start(files: &[(&str, &str)], plugin_at_start: bool) -> Option<Pair> {
        Pair::start_with(files, plugin_at_start, node_modules())
    }

    /// [`Pair::start`] on a project whose `node_modules` is `modules`
    /// (linked), when it holds `vue`: without it every binding of a
    /// template is `any`.
    fn start_with(
        files: &[(&str, &str)],
        plugin_at_start: bool,
        modules: Option<PathBuf>,
    ) -> Option<Pair> {
        let (Some(vtsls), Some(vue_program)) = (
            servers::find_on_path("vtsls"),
            program("vue-language-server"),
        ) else {
            eprintln!("skipped: no vtsls on PATH or no vue-language-server");
            return None;
        };
        let Some(modules) = modules.filter(|m| m.join("vue").is_dir()) else {
            eprintln!("skipped: no vue in the test's node_modules");
            return None;
        };
        let (dir, root) = project(files);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&modules, root.join("node_modules")).unwrap();
        // Windows links a folder only with the privilege for it (or in
        // developer mode): without it the test is skipped as without Vue.
        #[cfg(windows)]
        {
            let linked = std::os::windows::fs::symlink_dir(&modules, root.join("node_modules"));
            if let Err(e) = linked {
                eprintln!("skipped: node_modules could not be linked: {e}");
                return None;
            }
        }
        let plugins = plugins(&root, &vue_program);
        let at = plugins_at();
        let types = start_with("typescript", vtsls, &root, |config| {
            if plugin_at_start {
                servers::set_plugins(config, at, plugins)
            }
        });
        let vue = start("vue", vue_program, &root);
        Some(Pair {
            vue,
            types,
            root,
            relayed: Vec::new(),
            bodies: 0,
            _dir: dir,
        })
    }

    /// The plugin given by a settings change (sent whole), as the app does
    /// when a component comes into a workspace whose vtsls runs.
    fn give_plugin(&mut self) {
        let program = program("vue-language-server").unwrap();
        let mut config = self.types.client.config().clone();
        servers::set_plugins(&mut config, plugins_at(), plugins(&self.root, &program));
        self.types.client.set_config(config);
    }

    /// `name` opened in both servers (a `.ts` file in vtsls only, as the
    /// app does: the Vue server's row has no TypeScript language).
    fn open(&mut self, name: &str) -> Url {
        let path = self.root.join(name);
        let text = std::fs::read_to_string(&path).unwrap();
        let uri = open(&mut self.types, &path, &text);
        if name.ends_with(".vue") {
            open(&mut self.vue, &path, &text);
        }
        uri
    }

    /// Runs the relay for `secs`, or until `want`'s answer comes; that
    /// answer (`Value::Null` for an error).
    fn pump(&mut self, secs: u64, want: Option<(To, crate::RequestId)>) -> Option<Value> {
        let deadline = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < deadline {
            for event in self.vue.drain() {
                match event {
                    Event::Notification { method, params } if method == relay::REQUEST => {
                        for request in relay::requests(&params) {
                            let id = self.types.client.request_raw(
                                "workspace/executeCommand",
                                relay::execute_params(&request),
                            );
                            let answer = self.types.response(id, 60);
                            let back = relay::response_params(
                                &request.id,
                                answer.as_ref().map_err(|_| ()),
                            );
                            if !back[0][1].is_null() {
                                self.bodies += 1;
                            }
                            self.relayed.push(request.command);
                            self.vue.client.notify_raw(relay::RESPONSE, back);
                        }
                    }
                    Event::Response { id, result } => {
                        if let Some((To::Vue, want)) = want {
                            if id == want {
                                return Some(result.unwrap_or(Value::Null));
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let Some((To::Types, want)) = want {
                let got = self.types.drain().into_iter().find_map(|e| match e {
                    Event::Response { id, result } if id == want => {
                        Some(result.unwrap_or(Value::Null))
                    }
                    _ => None,
                });
                if got.is_some() {
                    return got;
                }
            } else {
                self.types.settle(0);
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        None
    }

    /// `method` of `to` at `params`, the relay running meanwhile; asked
    /// again until `good` (a server answers empty while it loads).
    fn ask(
        &mut self,
        to: To,
        method: &str,
        params: Value,
        secs: u64,
        good: impl Fn(&Value) -> bool,
    ) -> Value {
        let deadline = Instant::now() + Duration::from_secs(secs);
        loop {
            let harness = match to {
                To::Vue => &mut self.vue,
                To::Types => &mut self.types,
            };
            let id = harness.client.request_raw(method, params.clone());
            let answer = self.pump(60, Some((to, id))).unwrap_or(Value::Null);
            if good(&answer) || Instant::now() >= deadline {
                return answer;
            }
            self.pump(1, None);
        }
    }

    /// The diagnostics `to` published for `uri` within `secs`, the last
    /// set; the relay running meanwhile.
    fn published(
        &mut self,
        to: To,
        uri: &Url,
        secs: u64,
        good: impl Fn(&[String]) -> bool,
    ) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(secs);
        let mut last = Vec::new();
        while Instant::now() < deadline {
            self.pump(1, None);
            let harness = match to {
                To::Vue => &mut self.vue,
                To::Types => &mut self.types,
            };
            for e in &harness.events {
                if let Event::Diagnostics(p) = e {
                    if &p.uri == uri {
                        last = p.diagnostics.iter().map(|d| d.message.clone()).collect();
                    }
                }
            }
            if good(&last) {
                break;
            }
        }
        last
    }
}

fn plugins_at() -> &'static str {
    weep_lang::server("typescript").unwrap().programs[0]
        .plugins_at
        .unwrap()
}

/// The `globalPlugins` list vtsls is given: Vue's plugin where the app
/// finds it (beside the server here).
fn plugins(root: &Path, vue_program: &Path) -> Value {
    let plugin = weep_lang::server("vue")
        .unwrap()
        .ts_plugin
        .as_ref()
        .unwrap();
    let location = servers::plugin_location(plugin.name, root, Some(vue_program), None)
        .expect("the plugin beside the server");
    servers::global_plugins(&[(plugin, location)])
}

fn at(uri: &Url, text: &str, marker: &str) -> Value {
    let (line, character) = after(text, marker);
    json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}})
}

fn labels(answer: &Value) -> Vec<String> {
    answer
        .get("items")
        .or(Some(answer))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|i| i["label"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The files a list of locations (or a workspace edit's changes) names.
fn files(answer: &Value) -> Vec<String> {
    let mut out: Vec<String> = match answer {
        Value::Array(items) => items
            .iter()
            .filter_map(|l| l.get("uri").or(l.get("targetUri"))?.as_str())
            .map(|u| u.rsplit('/').next().unwrap().to_string())
            .collect(),
        Value::Object(edit) => {
            let mut uris: Vec<String> = edit
                .get("changes")
                .and_then(Value::as_object)
                .map(|c| c.keys().cloned().collect())
                .unwrap_or_default();
            if let Some(docs) = edit.get("documentChanges").and_then(Value::as_array) {
                uris.extend(
                    docs.iter()
                        .filter_map(|d| d["textDocument"]["uri"].as_str().map(str::to_string)),
                );
            }
            uris.iter()
                .map(|u| u.rsplit('/').next().unwrap().to_string())
                .collect()
        }
        _ => Vec::new(),
    };
    out.sort();
    out.dedup();
    out
}

fn the_project() -> Vec<(&'static str, &'static str)> {
    vec![
        ("App.vue", APP),
        ("MyButton.vue", BUTTON),
        ("store.ts", STORE),
        ("main.ts", MAIN),
        ("tsconfig.json", TSCONFIG),
        ("package.json", "{\"name\": \"p\", \"private\": true}"),
    ]
}

#[test]
fn the_vue_server_asks_the_type_server_through_the_client() {
    let Some(mut pair) = Pair::start(&the_project(), true) else {
        return;
    };
    let app = pair.open("App.vue");
    pair.pump(20, None);
    assert!(
        pair.relayed.iter().any(|c| c.starts_with("_vue:")),
        "no request relayed: {:?}",
        pair.relayed
    );
    assert!(pair.bodies > 0, "no answer had a body: {:?}", pair.relayed);

    // The script: vtsls through the plugin.
    let has = |s: &'static str| move |v: &Value| v.to_string().contains(s);
    let hover = pair.ask(
        To::Types,
        "textDocument/hover",
        at(&app, APP, "const cou"),
        60,
        has("number"),
    );
    assert!(hover.to_string().contains("number"), "{hover}");
    let definition = pair.ask(
        To::Types,
        "textDocument/definition",
        at(&app, APP, "const count: number = useC"),
        30,
        |v| !files(v).is_empty(),
    );
    assert_eq!(files(&definition), ["store.ts"]);
    // The template's expressions: vtsls too, the Vue server's own hover
    // being `null` there (the app asks the two in turn).
    let hover = pair.ask(
        To::Types,
        "textDocument/hover",
        at(&app, APP, "{{ cou"),
        30,
        has("count"),
    );
    assert!(hover.to_string().contains("number"), "{hover}");
    let vue_hover = pair.ask(
        To::Vue,
        "textDocument/hover",
        at(&app, APP, "{{ cou"),
        5,
        |_| true,
    );
    assert!(vue_hover.is_null(), "{vue_hover}");
    let definition = pair.ask(
        To::Types,
        "textDocument/definition",
        at(&app, APP, "<div>{{ cou"),
        30,
        |v| !files(v).is_empty(),
    );
    assert_eq!(files(&definition), ["App.vue"]);
    // A component's tag goes to its file.
    let definition = pair.ask(
        To::Types,
        "textDocument/definition",
        at(&app, APP, "  <MyBu"),
        30,
        |v| !files(v).is_empty(),
    );
    assert!(
        files(&definition).contains(&"MyButton.vue".to_string()),
        "{definition}"
    );

    // The template's names: the Vue server's, which asks vtsls for the
    // components through the relay; HTML's elements beside them.
    let completion = pair.ask(
        To::Vue,
        "textDocument/completion",
        at(&app, APP, "<My"),
        30,
        |v| labels(v).iter().any(|l| l == "MyButton"),
    );
    let names = labels(&completion);
    assert!(names.iter().any(|l| l == "MyButton"), "{names:?}");
    assert!(
        pair.relayed.iter().any(|c| c == "_vue:getComponentNames"),
        "{:?}",
        pair.relayed
    );
    // An expression's completion in the template is vtsls'.
    let completion = pair.ask(
        To::Types,
        "textDocument/completion",
        at(&app, APP, "{{ cou"),
        30,
        |v| labels(v).iter().any(|l| l == "count"),
    );
    assert!(labels(&completion).iter().any(|l| l == "count"));
}

#[test]
fn directives_are_the_vue_servers_and_both_servers_say_whats_wrong() {
    let text = "<script setup lang=\"ts\">
const count: number = 1
</script>
<template>
  <div v->{{ count }}</div>
  <p v-else>{{ nope }}</p>
</template>
";
    let mut files = the_project();
    files[0] = ("App.vue", text);
    let Some(mut pair) = Pair::start(&files, true) else {
        return;
    };
    let app = pair.open("App.vue");
    pair.pump(10, None);
    // A directive's name: the Vue server's.
    let completion = pair.ask(
        To::Vue,
        "textDocument/completion",
        at(&app, text, "<div v-"),
        30,
        |v| labels(v).iter().any(|l| l == "v-if"),
    );
    let names = labels(&completion);
    assert!(names.iter().any(|l| l == "v-if"), "{names:?}");
    assert!(names.iter().any(|l| l == "v-for"), "{names:?}");
    // The template's types: vtsls', published.
    let types = pair.published(To::Types, &app, 60, |d| {
        d.iter().any(|m| m.contains("nope"))
    });
    assert!(types.iter().any(|m| m.contains("nope")), "{types:?}");
    // The template's own rules: the Vue server's, asked for (pull,
    // registered after the handshake, not advertised).
    assert!(crate::pull::pulls(&pair.vue.client));
    let answer = pair.ask(
        To::Vue,
        "textDocument/diagnostic",
        json!({"textDocument": {"uri": app}}),
        30,
        |v| crate::pull::items(v).is_some_and(|i| !i.is_empty()),
    );
    let own: Vec<String> = crate::pull::items(&answer)
        .unwrap_or_default()
        .into_iter()
        .map(|d| d.message)
        .collect();
    assert!(
        own.iter().any(|m| m.contains("Legal directive name")),
        "{own:?}"
    );
    assert!(own.iter().any(|m| m.contains("v-else")), "{own:?}");
}

#[test]
fn references_and_rename_cross_vue_and_ts_files() {
    let Some(mut pair) = Pair::start(&the_project(), true) else {
        return;
    };
    let app = pair.open("App.vue");
    let store = pair.open("store.ts");
    pair.open("main.ts");
    pair.pump(10, None);
    let mut params = at(&store, STORE, "function useC");
    params["context"] = json!({"includeDeclaration": true});
    let references = pair.ask(To::Types, "textDocument/references", params, 60, |v| {
        files(v).contains(&"App.vue".to_string())
    });
    assert_eq!(files(&references), ["App.vue", "main.ts", "store.ts"]);
    // From the component, the same.
    let mut params = at(&app, APP, "const count: number = useC");
    params["context"] = json!({"includeDeclaration": true});
    let references = pair.ask(
        To::Types,
        "textDocument/references",
        params.clone(),
        30,
        |v| files(v).len() == 3,
    );
    assert_eq!(files(&references), ["App.vue", "main.ts", "store.ts"]);
    // The Vue server's own answer there (the app lays every server's
    // references together).
    let theirs = pair.ask(To::Vue, "textDocument/references", params, 10, |_| true);
    assert_eq!(files(&theirs), Vec::<String>::new());
    // A scoped style's class: vtsls' too (the plugin knows the template's
    // `class` that uses it), the Vue server's nothing. Seen with 3.4.1: the
    // Vue server answers no references in hybrid mode; the app asks every
    // server that says it answers and lays the answers together all the
    // same.
    let mut params = at(&app, APP, ".car");
    params["context"] = json!({"includeDeclaration": true});
    let types = pair.ask(
        To::Types,
        "textDocument/references",
        params.clone(),
        30,
        |v| v.as_array().is_some_and(|a| a.len() == 2),
    );
    assert_eq!(types.as_array().map(Vec::len), Some(2), "{types}");
    let vue = pair.ask(To::Vue, "textDocument/references", params, 10, |_| true);
    assert!(files(&vue).is_empty(), "{vue}");
    // A component's references: its import and its tag, vtsls'.
    let mut params = at(&app, APP, "  <MyBu");
    params["context"] = json!({"includeDeclaration": false});
    let types = pair.ask(
        To::Types,
        "textDocument/references",
        params.clone(),
        30,
        |v| v.as_array().is_some_and(|a| a.len() == 2),
    );
    assert_eq!(types.as_array().map(Vec::len), Some(2), "{types}");
    let vue = pair.ask(To::Vue, "textDocument/references", params, 10, |_| true);
    assert!(files(&vue).is_empty(), "{vue}");
    // Rename across both kinds of file.
    let mut params = at(&store, STORE, "function useC");
    params["newName"] = json!("useTotal");
    let edit = pair.ask(To::Types, "textDocument/rename", params, 30, |v| {
        files(v).contains(&"App.vue".to_string())
    });
    assert_eq!(files(&edit), ["App.vue", "main.ts", "store.ts"]);
}

#[test]
fn the_plugin_given_after_vtsls_started_is_loaded() {
    let Some(mut pair) = Pair::start(&the_project(), false) else {
        return;
    };
    // A `.ts` file first, as in a workspace whose first component comes
    // later: vtsls runs without the plugin.
    pair.open("main.ts");
    pair.pump(5, None);
    pair.give_plugin();
    let app = pair.open("App.vue");
    pair.pump(10, None);
    let hover = pair.ask(
        To::Types,
        "textDocument/hover",
        at(&app, APP, "const cou"),
        60,
        |v| v.to_string().contains("number"),
    );
    assert!(hover.to_string().contains("number"), "{hover}");
    let again = super::hover(&mut pair.types, &app, after(APP, "const cou"));
    assert!(again.is_some_and(|h| h.contains("number")));
    // And the relay answers: the plugin's commands are vtsls' now.
    let completion = pair.ask(
        To::Vue,
        "textDocument/completion",
        at(&app, APP, "<My"),
        30,
        |v| labels(v).iter().any(|l| l == "MyButton"),
    );
    assert!(labels(&completion).iter().any(|l| l == "MyButton"));
    assert!(pair.bodies > 0, "{:?}", pair.relayed);
}

/// A Vue 2 project (`vue` 2.7 installed, named by
/// `WEEP_TEST_VUE2_NODE_MODULES`; the Options API): what the v3 servers do
/// with it (`docs/web/vue.md`, "Vue 2").
#[test]
fn a_vue_2_component() {
    let text = "<template>
  <div>{{ message }} <My</div>
</template>
<script>
import { defineComponent } from 'vue'
import MyButton from './MyButton.vue'
export default defineComponent({
  components: { MyButton },
  data() { return { message: 'hi' } }
})
</script>
";
    let files = vec![
        ("App.vue", text),
        ("MyButton.vue", BUTTON),
        ("tsconfig.json", TSCONFIG),
        (
            "package.json",
            "{\"name\": \"p\", \"private\": true, \"dependencies\": {\"vue\": \"^2.7.16\"}}",
        ),
    ];
    let vue2 = std::env::var_os("WEEP_TEST_VUE2_NODE_MODULES").map(PathBuf::from);
    let Some(mut pair) = Pair::start_with(&files, true, vue2) else {
        return;
    };
    let app = pair.open("App.vue");
    pair.pump(10, None);
    let completion = pair.ask(
        To::Vue,
        "textDocument/completion",
        at(&app, text, "<My"),
        20,
        |v| labels(v).iter().any(|l| l == "div"),
    );
    let hover = pair.ask(
        To::Types,
        "textDocument/hover",
        at(&app, text, "{{ mess"),
        20,
        |v| v.to_string().contains("message"),
    );
    // The servers still serve it: nothing fails or is refused, the
    // template's expressions are typed from the component's options, its
    // elements completed. Seen with vue 2.7.16: the components the
    // `components` option registers are not among the names offered.
    assert!(hover.to_string().contains("message: string"), "{hover}");
    assert!(labels(&completion).iter().any(|l| l == "div"));
}

/// A component whose `<i18n lang="json">` block names its schema by an
/// `http:` address, which Volar's JSON service reads through request-light.
fn i18n(port: u16) -> String {
    format!(
        "<template><p>hi</p></template>\n<i18n lang=\"json\">\n{{\n  \"$schema\": \"http://127.0.0.1:{port}/i18n.schema.json\",\n  \"en\": {{ \"hello\": \"Hello\" }}\n}}\n</i18n>\n"
    )
}

/// Opens the component on the Vue server (alone: the JSON service needs no
/// TypeScript server) with the `http` section as `proxy` says, asks about
/// its i18n block at once, and counts the reads of the schema's address.
fn i18n_schema_reads(user: Value, proxy: Proxy) -> Option<usize> {
    let Some(vue_program) = program("vue-language-server") else {
        eprintln!("skipped: no vue-language-server");
        return None;
    };
    let listener = Listener::start();
    let text = i18n(listener.port);
    let (_dir, root) = project(&[
        ("App.vue", &text),
        ("package.json", "{\"name\": \"p\", \"private\": true}"),
    ]);
    let command = command_of("vue", vue_program, &root);
    let user = user.as_object().cloned().unwrap_or_default();
    let mut h = start_proxied(command, &root, &user, proxy);
    let uri = open(&mut h, &root.join("App.vue"), &text);
    // Asked at once, and twice more; the relay's requests answered `null`
    // as the app answers them with no TypeScript server running.
    for _ in 0..3 {
        let asked = json!({
            "textDocument": {"uri": uri},
            "position": position(&uri, after(&text, "\"hel")).position,
        });
        h.client.request_raw("textDocument/hover", asked);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            for event in h.drain() {
                if let Event::Notification { method, params } = event {
                    if method == relay::REQUEST {
                        for request in relay::requests(&params) {
                            let back = relay::response_params(&request.id, Err(()));
                            h.client.notify_raw(relay::RESPONSE, back);
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    Some(listener.count())
}

/// Decision 3 for Vue, and its race: the component opened and asked about
/// before the server has its `http` section reads nothing (the proxy in
/// its environment); the control without it reads the schema, as the
/// user's own downloads on do.
#[test]
fn a_components_http_schema_goes_to_the_dead_proxy_from_the_first_open() {
    let Some(answered) = i18n_schema_reads(json!({}), Proxy::Answered) else {
        return;
    };
    assert_eq!(answered, 0);
    assert_eq!(i18n_schema_reads(json!({}), Proxy::Unanswered), Some(0));
    let bare = i18n_schema_reads(json!({}), Proxy::UnansweredBare).unwrap();
    assert!(bare > 0, "the control read nothing: the block is not read");
    let on = json!({"weep.json.schemaDownload.enable": true});
    assert!(i18n_schema_reads(on, Proxy::Answered).unwrap() > 0);
}
