//! Svelte's components (the web pack's step 7, `docs/web/frameworks.md`;
//! the Svelte lane's file): `tree-sitter-svelte-ng`, a host grammar whose
//! markup is HTML's nodes, with WEEP's own queries on Fleet's keys. The
//! base lane's queries are the least that works: the markup's colours as
//! HTML's, the blocks' words as keywords, a `<script>`'s and a `<style>`'s
//! own language as a layer by the `lang` attribute. The `{…}` expressions
//! are no layers yet (decision 9: the Svelte lane measures first).

/// The highlight query: HTML's, then the blocks and tags of Svelte.
pub(crate) fn highlights() -> String {
    format!("{}\n{}", crate::markup::HTML_HIGHLIGHTS, SVELTE_HIGHLIGHTS)
}

const SVELTE_HIGHLIGHTS: &str = r#"
["{" "}"] @punctuation
[
  "if" "else" "each" "as" "await" "then" "catch" "key" "html" "const" "debug"
  "render" "snippet"
] @keyword
"#;

/// The injections: a `<script>` is JavaScript, a `<style>` CSS, unless
/// `lang` (or `type`) names another (`ts`, `scss`, `less`, `postcss`).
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
"#;
