//! Astro (the Astro lane's; `docs/web/frameworks.md`):
//! `@astrojs/language-server`, which cannot start without a TypeScript
//! (`typescript.tsdk`, the row's `Tsdk::InitOption`).
//!
//! Needs `WEEP_TEST_NODE_MODULES` holding `@astrojs/language-server` and
//! `typescript@6`; skipped without.

use super::*;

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
