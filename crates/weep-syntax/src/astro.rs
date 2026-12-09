//! Astro's components (the web pack's step 7, `docs/web/frameworks.md`;
//! the Astro lane's file): `tree-sitter-astro-next`, a host grammar whose
//! markup is HTML's nodes, with WEEP's own queries on Fleet's keys. The
//! base lane's queries are the least that works: the markup's colours as
//! HTML's, the frontmatter between its `---` and a `<script>` TypeScript
//! (Astro's scripts are), a `<style>` CSS unless `lang` names another.
//! The `{…}` expressions are no layers yet (TSX by the plan; the Astro
//! lane measures many small layers first, as decision 9 asks of Vue).

/// The highlight query: HTML's, then the frontmatter's fences and the
/// expressions' braces.
pub(crate) fn highlights() -> String {
    // The grammar has no node for an entity.
    let html = crate::markup::HTML_HIGHLIGHTS.replace("(entity) @html.entity\n", "");
    format!("{html}\n{ASTRO_HIGHLIGHTS}")
}

const ASTRO_HIGHLIGHTS: &str = r#"
"---" @punctuation
["{" "}"] @punctuation
"#;

pub(crate) const INJECTIONS: &str = r#"
((frontmatter
  (frontmatter_js_block) @injection.content)
 (#set! injection.language "typescript"))

((script_element
  (raw_text) @injection.content)
 (#set! injection.language "typescript"))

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
 (#eq? @_name "lang"))
"#;
