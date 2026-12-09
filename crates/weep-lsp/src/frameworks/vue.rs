//! Vue (the Vue lane's; `docs/web/frameworks.md`): `@vue/language-server`
//! beside vtsls with `@vue/typescript-plugin`, the relay between them done
//! by hand as `workspace/smart.rs` does it.
//!
//! Needs vtsls on `PATH` (`nix-shell -p vtsls`) and
//! `WEEP_TEST_NODE_MODULES` holding `@vue/language-server` and
//! `typescript@6`; skipped without them.

use super::*;
use crate::client::Event;
use crate::relay;
use serde_json::json;

const APP: &str = "<script setup lang=\"ts\">
import MyButton from './MyButton.vue'
const count: number = 1
</script>
<template>
  <div>{{ count }} <My</div>
</template>
";

const BUTTON: &str = "<script setup lang=\"ts\">
defineProps<{ label: string }>()
</script>
<template><button>{{ label }}</button></template>
";

const TSCONFIG: &str = r#"{"compilerOptions": {"target": "ES2022", "module": "ESNext",
"moduleResolution": "Bundler", "strict": true, "jsx": "preserve", "noEmit": true},
"include": ["*.vue", "src/**/*"]}"#;

/// Passes the Vue server's `tsserver/request`s on to vtsls and their
/// answers back, for `secs` or until the Vue server answers `want`; the
/// commands relayed, how many answers had a body, and `want`'s answer.
fn relay_for(
    vue: &mut Harness,
    types: &mut Harness,
    secs: u64,
    want: Option<crate::RequestId>,
) -> (Vec<String>, usize, Option<Value>) {
    let mut commands = Vec::new();
    let mut bodies = 0;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    while std::time::Instant::now() < deadline {
        for event in vue.drain() {
            match event {
                Event::Notification { method, params } if method == relay::REQUEST => {
                    for request in relay::requests(&params) {
                        let id = types.client.request_raw(
                            "workspace/executeCommand",
                            relay::execute_params(&request),
                        );
                        let answer = types.response(id, 60);
                        let back =
                            relay::response_params(&request.id, answer.as_ref().map_err(|_| ()));
                        if !back[0][1].is_null() {
                            bodies += 1;
                        }
                        commands.push(request.command);
                        vue.client.notify_raw(relay::RESPONSE, back);
                    }
                }
                Event::Response { id, result } if Some(id) == want => {
                    return (commands, bodies, result.ok());
                }
                _ => {}
            }
        }
        types.settle(0);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    (commands, bodies, None)
}

#[test]
fn the_vue_server_asks_the_type_server_through_the_client() {
    let (Some(vtsls), Some(vue_program)) = (
        servers::find_on_path("vtsls"),
        program("vue-language-server"),
    ) else {
        eprintln!("skipped: no vtsls on PATH or no vue-language-server");
        return;
    };
    let (_dir, root) = project(&[
        ("App.vue", APP),
        ("MyButton.vue", BUTTON),
        ("tsconfig.json", TSCONFIG),
        ("package.json", "{\"name\": \"p\", \"private\": true}"),
    ]);
    let vue_row = weep_lang::server("vue").unwrap();
    let plugin = vue_row.ts_plugin.as_ref().unwrap();
    let location = servers::plugin_location(plugin.name, &root, Some(&vue_program), None)
        .expect("the plugin beside the server");
    let plugins = servers::global_plugins(&[(plugin, location)]);
    let at = weep_lang::server("typescript").unwrap().programs[0]
        .plugins_at
        .unwrap();
    let mut types = start_with("typescript", vtsls, &root, |config| {
        servers::set_plugins(config, at, plugins)
    });
    let mut vue = start("vue", vue_program, &root);
    let app = root.join("App.vue");
    let types_uri = open(&mut types, &app, APP);
    let vue_uri = open(&mut vue, &app, APP);
    assert_eq!(types_uri, vue_uri);
    let (commands, bodies, _) = relay_for(&mut vue, &mut types, 20, None);
    assert!(
        commands.iter().any(|c| c.starts_with("_vue:")),
        "no request relayed: {commands:?}"
    );
    assert!(bodies > 0, "no answer had a body: {commands:?}");
    // The script's types are vtsls' (through the plugin).
    let hover = hover(&mut types, &types_uri, after(APP, "const cou"));
    assert!(hover.is_some_and(|h| h.contains("number")));
    // The template's components are the Vue server's, which asks the
    // type server for them: relayed while the completion is open.
    let at = after(APP, "<My");
    let id = vue
        .client
        .request::<lsp_types::request::Completion>(CompletionParams {
            text_document_position: position(&vue_uri, at),
            work_done_progress_params: no_progress(),
            partial_result_params: Default::default(),
            context: None,
        });
    let (_, _, answer) = relay_for(&mut vue, &mut types, 30, Some(id));
    let answer = answer.unwrap_or(json!(null));
    let text = answer.to_string();
    assert!(
        text.contains("MyButton"),
        "{}",
        &text[..text.len().min(400)]
    );
}
