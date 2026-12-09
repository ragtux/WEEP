//! Svelte (the Svelte lane's; `docs/web/frameworks.md`):
//! `svelte-language-server`, its own TypeScript inside.
//!
//! Needs `WEEP_TEST_NODE_MODULES` holding `svelte-language-server` (or
//! `svelteserver` on `PATH`); skipped without.

use super::*;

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
