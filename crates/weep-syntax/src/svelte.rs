//! Svelte's components (the web pack's step 7, `docs/web/frameworks.md`;
//! the Svelte lane's file, `docs/web/svelte.md`): `tree-sitter-svelte-ng`,
//! a host grammar whose markup is HTML's nodes, with WEEP's own queries on
//! Fleet's keys.
//!
//! - **Colours**: the markup's as HTML's; a block's or a tag's word with
//!   its sigil (`{#if`, `{:else`, `{/each`, `{@html`) as a keyword, its
//!   braces as punctuation; a component (`<Button>`) and Svelte's own
//!   elements (`<svelte:head>`) as a custom tag; a snippet's name as a
//!   function; the names a block binds (`as item, i`, `{:then value}`, a
//!   snippet's parameters) as parameters. A directive (`on:click`,
//!   `bind:value`, `class:active`, `use:tooltip`) is one attribute name in
//!   the grammar, so it paints as an attribute's name.
//! - **Layers**: a `<script>` is JavaScript and a `<style>` CSS unless
//!   `lang` names another; every `{…}` that holds one expression (in text,
//!   in an attribute, a directive's value, a block's condition, the
//!   collection of `{#each}`, `{@html}`, `{@render}`, `{@const}`,
//!   `{@debug}`) is a TypeScript layer of its own (decision 9, measured:
//!   `docs/web/svelte.md`). TypeScript's grammar reads JavaScript too, and
//!   the markup is TypeScript wherever the script is. Those layers are
//!   quiet (`weep.fragment`): an object literal (`use:tip={{ text, at }}`)
//!   is no statement to the grammar, and a half-typed expression is the
//!   server's to report. Runes (`$state(0)`, `$derived(…)`) are calls in
//!   the script's layer and paint as calls.
//! - **Folds**: a block from the end of its opening tag to its closing
//!   tag, and each `{:else}`, `{:then}`, `{:catch}` branch on its own
//!   ([`fold`]); the elements as HTML's.
//! - **Symbols**: the elements as HTML's, inside blocks too, and each
//!   `{#snippet name(…)}` as a function ([`walk`]).

use crate::symbols::{Symbol, SymbolKind};
use crate::Fold;
use tree_sitter::Node;

/// The highlight query: HTML's, then the blocks and tags of Svelte.
pub(crate) fn highlights() -> String {
    format!("{}\n{}", crate::markup::HTML_HIGHLIGHTS, SVELTE_HIGHLIGHTS)
}

const SVELTE_HIGHLIGHTS: &str = r#"
["{" "}"] @punctuation
[(block_start_tag) (block_tag) (block_end_tag) (expression_tag) "as"] @keyword
(snippet_name) @function
((tag_name) @html.tag.custom
 (#match? @html.tag.custom "^([A-Z]|svelte:)"))
(each_start parameter: (svelte_raw_text) @variable.parameter)
(then_start (svelte_raw_text) @variable.parameter)
(catch_start (svelte_raw_text) @variable.parameter)
(snippet_start (svelte_raw_text) @variable.parameter)
(attribute_name (svelte_raw_text) @variable)
"#;

/// The injections: a `<script>` is JavaScript, a `<style>` CSS, unless
/// `lang` (or `type`) names another (`ts`, `scss`, `less`, `postcss`); the
/// `{…}` expressions TypeScript, quiet. Left as the host's text: the
/// parameters a block binds (`as item, i (item.id)`, `{:then value}`, a
/// snippet's), which are patterns, no expression; `{#await p then v}`,
/// whose one node holds the promise and the pattern together; the
/// shorthand attributes `{name}` and `{...rest}`.
pub(crate) const INJECTIONS: &str = r#"
((script_element
  (raw_text) @injection.content)
 (#set! injection.language "javascript"))

((script_element
  (start_tag
    (attribute
      (attribute_name) @_name
      [(attribute_value) @injection.language
       (quoted_attribute_value (attribute_value) @injection.language)]))
  (raw_text) @injection.content)
 (#any-of? @_name "type" "lang"))

((style_element
  (raw_text) @injection.content)
 (#set! injection.language "css"))

((style_element
  (start_tag
    (attribute
      (attribute_name) @_name
      [(attribute_value) @injection.language
       (quoted_attribute_value (attribute_value) @injection.language)]))
  (raw_text) @injection.content)
 (#any-of? @_name "type" "lang"))

([(expression (svelte_raw_text) @injection.content)
  (if_start (svelte_raw_text) @injection.content)
  (else_if_start (svelte_raw_text) @injection.content)
  (each_start identifier: (svelte_raw_text) @injection.content)
  (key_start (svelte_raw_text) @injection.content)
  (html_tag (svelte_raw_text) @injection.content)
  (render_tag (svelte_raw_text) @injection.content)
  (const_tag (svelte_raw_text) @injection.content)
  (debug_tag (svelte_raw_text) @injection.content)]
 (#set! injection.language "typescript")
 (#set! weep.fragment))
"#;

/// The blocks, and the branches inside them.
const BLOCKS: &[&str] = &[
    "if_statement",
    "each_statement",
    "await_statement",
    "key_statement",
    "snippet_statement",
];
const BRANCHES: &[&str] = &["else_if_block", "else_block", "then_block", "catch_block"];

/// A block's fold: from the end of its opening tag (`{#if x}`) to its
/// closing one (`{/if}`); a branch's from the end of its own tag
/// (`{:else}`) to the next branch's tag or the closing one.
pub(crate) fn fold(node: Node<'_>) -> Option<Fold> {
    let open = node.child(0)?;
    let close = if BLOCKS.contains(&node.kind()) {
        node.child(node.child_count() - 1)
            .filter(|c| c.kind().ends_with("_end"))?
    } else if BRANCHES.contains(&node.kind()) {
        // `{#each}`'s `{:else}` holds its tag alone (its nodes stand beside
        // it): one row, never asked.
        node.next_sibling()?
    } else {
        return None;
    };
    let start_row = open.end_position().row;
    let end_row = close.start_position().row;
    (end_row > start_row).then(|| Fold {
        start_row,
        end_row,
        inner: open.end_byte()..close.start_byte(),
        ends: open.end_byte() - 1..close.start_byte(),
    })
}

/// The symbols of a component's markup: its elements as HTML's, in and
/// out of blocks, and each snippet as a function.
pub(crate) fn walk(node: Node<'_>, text: &str, depth: usize, out: &mut Vec<Symbol>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "element" | "script_element" | "style_element" => {
                if let Some(inner) = crate::markup::html_element(child, text, depth, out) {
                    walk(child, text, inner, out);
                }
            }
            "snippet_statement" => {
                let start = child.child(0).filter(|s| s.kind() == "snippet_start");
                let name = start.and_then(|s| {
                    let mut c = s.walk();
                    let name = s
                        .named_children(&mut c)
                        .find(|n| n.kind() == "snippet_name");
                    name
                });
                let (Some(start), Some(name)) = (start, name) else {
                    walk(child, text, depth, out);
                    continue;
                };
                // `row(a, b)`: from the name to the `)` before the `}`.
                let signature = text[name.start_byte()..start.end_byte()]
                    .trim_end_matches('}')
                    .trim_end()
                    .to_string();
                out.push(crate::symbols::symbol(
                    name,
                    text[name.byte_range()].to_string(),
                    Some(signature),
                    SymbolKind::Function,
                    child,
                    depth,
                    None,
                ));
                walk(child, text, depth + 1, out);
            }
            kind if BLOCKS.contains(&kind) || BRANCHES.contains(&kind) => {
                walk(child, text, depth, out)
            }
            _ => {}
        }
    }
}
