//! Svelte's components (the Svelte lane of the web pack's step 7,
//! `docs/web/svelte.md`): the colours on Fleet's keys, the `{…}`
//! expressions as TypeScript fragment layers (`weep.fragment`), the blocks' folds and the
//! snippets as symbols.

use weep_syntax::{Highlighter, Language, SyntaxTree};

const PAGE: &str = r#"<script lang="ts">
  import Row from './Row.svelte';
  let { items = [] }: { items: string[] } = $props();
  let count = $state(0);
  let double = $derived(count * 2);
</script>

<svelte:head><title>List</title></svelte:head>

{#each items as item, i (item)}
  <li class:active={i === count} bind:value={count} on:click={() => count++} {...rest}>
    {item} {@html "<b>" + item + "</b>"}
  </li>
{:else}
  <p>none</p>
{/each}

{#await load() then value}
  {value}
{:catch error}
  {error.message}
{/await}

{#if count > 1}
  <Row label="n {count + 1}" use:tip={{ text: 'x', at: 'top' }} />
{:else if count === 1}
  <p>one</p>
{:else}
  <p>{count.}</p>
{/if}

{#key count}<b>k</b>{/key}

{#snippet row(a, b)}
  <td>{a}</td>
{/snippet}
{@render row(1, 2)}
{@const x = count * 2}
{@debug count}

<style>
  li { color: red; }
</style>
"#;

fn at(needle: &str) -> usize {
    PAGE.find(needle).unwrap_or_else(|| panic!("{needle}"))
}

/// The keys painted at the first `needle`, innermost last.
fn attr(needle: &str) -> Vec<&'static str> {
    let spans = Highlighter::new().highlight(Language::Svelte, PAGE.as_bytes());
    let at = at(needle);
    spans
        .iter()
        .filter(|s| s.range.start <= at && at < s.range.end)
        .map(|s| s.attribute)
        .collect()
}

#[test]
fn blocks_tags_and_components_have_fleets_keys() {
    // A block's or a tag's word with its sigil is a keyword, its braces
    // punctuation.
    assert_eq!(attr("#each"), ["keyword"]);
    assert_eq!(attr("each items"), ["keyword"]);
    assert_eq!(attr(":else}\n  <p>none"), ["keyword"]);
    assert_eq!(attr("/each"), ["keyword"]);
    assert_eq!(attr("@html"), ["keyword"]);
    assert_eq!(attr("@render"), ["keyword"]);
    assert_eq!(attr("@const"), ["keyword"]);
    assert_eq!(attr("as item"), ["keyword"]);
    assert_eq!(attr("{#each"), ["punctuation"]);
    // The names a block binds are parameters; a snippet's name a function.
    assert_eq!(attr("item, i"), ["identifier.parameter"]);
    assert_eq!(attr("error}"), ["identifier.parameter"]);
    assert_eq!(attr("a, b)}"), ["identifier.parameter"]);
    assert_eq!(attr("row(a"), ["identifier.function.call"]);
    // A component and Svelte's own elements are custom tags; HTML's stay.
    assert_eq!(attr("Row label"), ["tagName.custom.html"]);
    assert_eq!(attr("svelte:head>"), ["tagName.custom.html"]);
    assert_eq!(attr("title>List"), ["tagName.html"]);
    // A directive is one attribute name in the grammar.
    assert_eq!(attr("class:active"), ["attributeName.html"]);
    assert_eq!(attr("bind:value"), ["attributeName.html"]);
    assert_eq!(attr("on:click"), ["attributeName.html"]);
    assert_eq!(attr("use:tip"), ["attributeName.html"]);
    // A shorthand attribute's name is a variable.
    assert_eq!(attr("...rest"), ["identifier.variable"]);
}

#[test]
fn expressions_are_typescript_layers() {
    // In text, in an attribute, in a directive's value, in a block's
    // condition, in a tag.
    assert_eq!(attr("=== count").last(), Some(&"punctuation.operator"));
    assert_eq!(attr("++").last(), Some(&"punctuation.operator"));
    assert_eq!(attr("\"<b>\" + item").last(), Some(&"string"));
    assert_eq!(attr("> 1}").last(), Some(&"punctuation.operator"));
    assert_eq!(attr("'x', at").last(), Some(&"string"));
    assert_eq!(attr("message").last(), Some(&"identifier.field"));
    // Inside a quoted attribute the expression is the code's, the rest the
    // value's.
    assert_eq!(attr("n {count + 1}"), ["attributeValue.html"]);
    assert_eq!(attr("+ 1}\" use").last(), Some(&"punctuation.operator"));
    assert_eq!(attr("1}\" use").last(), Some(&"number"));
    // Runes are calls in the script.
    assert!(attr("$state(0)").contains(&"identifier.function.call"));
    assert!(attr("$derived(").contains(&"identifier.function.call"));
    let tree = SyntaxTree::parse(Language::Svelte, PAGE).unwrap();
    let layers: Vec<(Language, &str)> = tree
        .layers()
        .iter()
        .map(|l| (l.language(), &PAGE[l.ranges()[0].clone()]))
        .collect();
    for code in [
        "items ",
        "i === count",
        "() => count++",
        "\"<b>\" + item + \"</b>\"",
        "count > 1",
        "count + 1",
        "{ text: 'x', at: 'top' }",
        "count === 1",
        "row(1, 2)",
        "x = count * 2",
        "error.message",
    ] {
        assert!(
            layers.contains(&(Language::TypeScript, code)),
            "{code}: {layers:?}"
        );
    }
    // The bound names, `{#await … then …}`'s one node and the shorthand
    // attribute are no layers.
    for text in ["item, i (item)", "load() then value", "...rest", "a, b"] {
        assert!(!layers.iter().any(|(_, t)| *t == text), "{text}");
    }
    // Quiet: an object literal and a half-typed expression make no problem
    // (the server says what is wrong), the script's own errors still do.
    assert!(tree.errors().is_empty(), "{:?}", tree.errors());
    let broken = PAGE.replace("let count = $state(0);", "let count = = 1;");
    let tree = SyntaxTree::parse(Language::Svelte, &broken).unwrap();
    assert!(!tree.errors().is_empty());
    // A comment toggled on a line of markup takes the markup's marks.
    let tree = SyntaxTree::parse(Language::Svelte, PAGE).unwrap();
    assert_eq!(tree.language_at(at("i === count")), Language::Svelte);
    assert_eq!(tree.language_at(at("let count")), Language::TypeScript);
    assert_eq!(tree.language_at(at("li {")), Language::Css);
}

#[test]
fn blocks_and_branches_fold() {
    let tree = SyntaxTree::parse(Language::Svelte, PAGE).unwrap();
    let folds = tree.folds(PAGE);
    let row = |needle: &str| PAGE[..at(needle)].matches('\n').count();
    let has = |from: &str, to: &str| {
        folds
            .iter()
            .any(|f| f.start_row == row(from) && f.end_row == row(to))
    };
    // The block whole, each branch after the first on its own (but
    // `{#each}`'s `{:else}`, which the grammar gives its tag alone).
    assert!(has("{#each", "{/each"), "{folds:?}");
    assert!(has("{#if", "{/if"), "{folds:?}");
    assert!(has("{:else if", "{:else}\n  <p>{count"), "{folds:?}");
    assert!(has("{#await", "{/await"), "{folds:?}");
    assert!(has("{:catch", "{/await"), "{folds:?}");
    assert!(has("{#snippet", "{/snippet"), "{folds:?}");
    // The block's fold hides what is between its two tags.
    let each = folds
        .iter()
        .find(|f| f.start_row == row("{#each") && f.end_row == row("{/each"))
        .unwrap();
    assert!(PAGE[each.inner.clone()].starts_with("\n  <li"));
    assert!(PAGE[each.inner.clone()].ends_with("</p>\n"));
}

#[test]
fn snippets_and_elements_in_blocks_are_symbols() {
    let tree = SyntaxTree::parse(Language::Svelte, PAGE).unwrap();
    let symbols = tree.symbols(PAGE);
    let rows: Vec<(String, usize)> = symbols
        .iter()
        .map(|s| (s.signature.clone(), s.depth))
        .collect();
    let has = |name: &str, depth: usize| rows.contains(&(name.to_string(), depth));
    assert!(has("row(a, b)", 0), "{rows:?}");
    assert!(has("td", 1), "{rows:?}");
    assert!(has("li", 0), "{rows:?}");
    assert!(has("p", 0), "{rows:?}");
    assert!(has("Row", 0), "{rows:?}");
    assert!(has("svelte:head", 0), "{rows:?}");
    assert!(has("title", 1), "{rows:?}");
    // The script's own, under its row; nothing of the expressions (the
    // arrow function of `on:click`).
    assert!(rows.iter().any(|(n, _)| n.starts_with("count")), "{rows:?}");
    assert!(!rows.iter().any(|(n, _)| n.contains("=>")), "{rows:?}");
}
