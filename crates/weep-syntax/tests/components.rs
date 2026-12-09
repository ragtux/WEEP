//! The web pack's step 7 (`docs/web/frameworks.md`): Vue, Svelte and Astro
//! components as hosts of HTML's nodes with script and style layers. The
//! base lane's minimum; each framework lane adds its own cases here or in
//! a file of its own.

use std::path::Path;
use weep_syntax::{Highlighter, Language, SyntaxTree};

const VUE: &str = "<script setup lang=\"ts\">
import MyButton from './MyButton.vue'
const count: number = 1
</script>

<template>
  <div class=\"card\">
    <!-- a note -->
    <MyButton :label=\"title\" @click=\"count++\" />
    {{ count }}
  </div>
</template>

<style scoped lang=\"scss\">
.card {
  $pad: 4px;
  padding: $pad;
}
</style>
";

const SVELTE: &str = "<script lang=\"ts\">
  let count: number = 0;
</script>

{#if count > 1}
  <button on:click={() => count++}>{count}</button>
{:else}
  <p>none</p>
{/if}

<style>
  button { color: red; }
</style>
";

const ASTRO: &str = "---
import Layout from '../layouts/Layout.astro';
const title: string = \"Home\";
---
<Layout title={title}>
  <h1 class=\"big\">{title}</h1>
</Layout>
<script>
  const n: number = 1;
</script>
<style lang=\"less\">
  h1 { color: blue; }
</style>
";

fn at(text: &str, needle: &str) -> usize {
    text.find(needle).unwrap_or_else(|| panic!("{needle}"))
}

fn attr(text: &str, language: Language, needle: &str) -> Vec<&'static str> {
    let spans = Highlighter::new().highlight(language, text.as_bytes());
    let at = at(text, needle);
    let over = spans
        .iter()
        .filter(|s| s.range.start <= at && at < s.range.end);
    over.map(|s| s.attribute).collect()
}

#[test]
fn a_component_has_its_frameworks_grammar() {
    let of = |p: &str| Language::from_path(Path::new(p));
    assert_eq!(of("src/App.vue"), Some(Language::Vue));
    assert_eq!(of("src/routes/+page.svelte"), Some(Language::Svelte));
    assert_eq!(of("src/pages/index.astro"), Some(Language::Astro));
    assert_eq!(Language::Vue.display_name(), "Vue");
    for language in [Language::Vue, Language::Svelte, Language::Astro] {
        assert_eq!(language.block_comment(), Some(("<!--", "-->")));
        // The markup's errors are the servers' to say, as HTML's are.
        assert!(!language.reports_syntax_errors());
    }
    assert_eq!(Language::from_injection("postcss"), Some(Language::Scss));
    assert_eq!(Language::from_injection("pug"), None);
    assert_eq!(Language::from_injection("stylus"), None);
}

#[test]
fn a_vue_components_script_and_style_are_layers_by_their_lang() {
    let tree = SyntaxTree::parse(Language::Vue, VUE).unwrap();
    let layers: Vec<Language> = tree.layers().iter().map(|l| l.language()).collect();
    // The script, the two directives' values (the Vue lane's), the style.
    assert_eq!(
        layers,
        [
            Language::TypeScript,
            Language::TypeScript,
            Language::TypeScript,
            Language::Scss
        ]
    );
    assert_eq!(
        tree.language_at(at(VUE, "const count")),
        Language::TypeScript
    );
    assert_eq!(tree.language_at(at(VUE, "$pad:")), Language::Scss);
    assert_eq!(tree.language_at(at(VUE, "<div")), Language::Vue);
    // A script's own syntax errors still count, the markup's do not.
    assert!(tree.errors().is_empty(), "{:?}", tree.errors());
    let vue = |needle| attr(VUE, Language::Vue, needle);
    assert_eq!(vue("div class"), ["tagName.html"]);
    assert_eq!(vue("class=\""), ["attributeName.html"]);
    assert_eq!(vue("const count"), ["keyword"]);
    assert!(vue("<!--").contains(&"comment"));
    // The template and the style fold, by HTML's rule.
    let folds = tree.folds(VUE);
    assert!(folds.len() >= 3, "{folds:?}");
}

#[test]
fn a_svelte_components_script_and_style_are_layers() {
    let tree = SyntaxTree::parse(Language::Svelte, SVELTE).unwrap();
    let layers: Vec<Language> = tree.layers().iter().map(|l| l.language()).collect();
    // The script, the three `{…}` expressions (the Svelte lane's
    // `tests/svelte.rs`), the style.
    assert_eq!(
        layers,
        [
            Language::TypeScript,
            Language::TypeScript,
            Language::TypeScript,
            Language::TypeScript,
            Language::Css
        ]
    );
    assert_eq!(
        tree.language_at(at(SVELTE, "let count")),
        Language::TypeScript
    );
    assert_eq!(tree.language_at(at(SVELTE, "button {")), Language::Css);
    let svelte = |needle| attr(SVELTE, Language::Svelte, needle);
    assert_eq!(svelte("if count"), ["keyword"]);
    assert_eq!(svelte("button on"), ["tagName.html"]);
    assert_eq!(svelte("let count"), ["keyword"]);
}

#[test]
fn an_astro_components_frontmatter_and_script_are_typescript() {
    let tree = SyntaxTree::parse(Language::Astro, ASTRO).unwrap();
    // The expressions' TSX fragments are `tests/astro.rs`'.
    let layers: Vec<Language> = tree
        .layers()
        .iter()
        .filter(|l| !l.is_fragment())
        .map(|l| l.language())
        .collect();
    assert_eq!(
        layers,
        [Language::TypeScript, Language::TypeScript, Language::Less]
    );
    assert_eq!(
        tree.language_at(at(ASTRO, "const title")),
        Language::TypeScript
    );
    assert_eq!(tree.language_at(at(ASTRO, "const n")), Language::TypeScript);
    assert_eq!(tree.language_at(at(ASTRO, "h1 {")), Language::Less);
    assert_eq!(tree.language_at(at(ASTRO, "<h1")), Language::Astro);
    let astro = |needle| attr(ASTRO, Language::Astro, needle);
    assert_eq!(astro("import Layout"), ["keyword"]);
    assert_eq!(astro("h1 class"), ["tagName.html"]);
}
