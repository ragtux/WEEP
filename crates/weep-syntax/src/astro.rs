//! Astro's components (the web pack's step 7, `docs/web/frameworks.md`;
//! the Astro lane's file, `docs/web/astro.md`): `tree-sitter-astro-next`,
//! a host grammar whose markup is HTML's nodes, with WEEP's own queries on
//! Fleet's keys.
//!
//! - The markup paints as HTML's (`markup::HTML_HIGHLIGHTS`); a component
//!   (`<Card>`, `<UI.Button>`: a capital or a dot) as a component of a TSX
//!   file paints (`identifier.type`); a directive (`client:load`,
//!   `set:html`, `is:inline`, `class:list`, `define:vars`, `transition:*`,
//!   `server:defer`) as `metadata`, the key of an instruction to the
//!   compiler (WEEP's reading: Fleet has nothing of Astro); the
//!   frontmatter's fences and the expressions' braces as punctuation.
//! - The frontmatter is a TypeScript layer; a `<script>` too (Astro's are),
//!   JavaScript with `is:inline` (Astro leaves it as written), the
//!   language its `type` names otherwise (`application/ld+json` JSON); a
//!   `<style>` CSS, or what `lang` names.
//! - The `{…}` expressions (in the markup and as attribute values, and a
//!   template literal value) are TSX layers, one per piece of an
//!   expression's own text, the elements inside it left to the host:
//!   `{items.map((i) => <li>{i}</li>)}` is `items.map((i) => `, `)` and,
//!   nested, `i`. The pieces are fragments (`layers`, `weep.fragment`):
//!   their syntax errors are unsaid (the server's diagnostics say what is
//!   wrong) and a comment toggle there takes the markup's marks. Measured
//!   for decision 9 in `docs/web/astro.md`.

/// The highlight query: HTML's, then Astro's own syntax (later patterns
/// win).
pub(crate) fn highlights() -> String {
    // The grammar has no node for an entity.
    let html = crate::markup::HTML_HIGHLIGHTS.replace("(entity) @html.entity\n", "");
    format!("{html}\n{ASTRO_HIGHLIGHTS}")
}

const ASTRO_HIGHLIGHTS: &str = r#"
"---" @punctuation
["{" "}"] @punctuation
((tag_name) @constructor
 (#match? @constructor "^[A-Z]|[.]"))
((attribute_name) @attribute
 (#match? @attribute "^(client|server|set|is|class|define|transition):"))
(attribute_backtick_string) @string.html
"#;

pub(crate) const INJECTIONS: &str = r#"
((frontmatter
  (frontmatter_js_block) @injection.content)
 (#set! injection.language "typescript"))

((script_element
  (raw_text) @injection.content)
 (#set! injection.language "typescript"))

((script_element
  (start_tag
    (attribute
      (attribute_name) @_name))
  (raw_text) @injection.content)
 (#eq? @_name "is:inline")
 (#set! injection.language "javascript"))

((script_element
  (start_tag
    (attribute
      (attribute_name) @_name
      [(attribute_value) @injection.language
       (quoted_attribute_value (attribute_value) @injection.language)]))
  (raw_text) @injection.content)
 (#eq? @_name "type"))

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

((html_interpolation
  (permissible_text) @injection.content)
 (#set! injection.language "tsx")
 (#set! weep.fragment))

((attribute_interpolation
  (attribute_js_expr) @injection.content)
 (#set! injection.language "tsx")
 (#set! weep.fragment))

((attribute_backtick_string) @injection.content
 (#set! injection.language "tsx")
 (#set! weep.fragment))
"#;
