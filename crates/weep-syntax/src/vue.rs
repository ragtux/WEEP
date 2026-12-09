//! Vue's single-file components (the web pack's step 7,
//! `docs/web/frameworks.md`; the Vue lane's file, `docs/web/vue.md`):
//! `tree-sitter-vue-next`, a host grammar whose template is HTML's nodes,
//! with WEEP's own queries on Fleet's keys, as Fleet 1.48 paints a
//! component in Preview (measured under `xprobe.py`): the page's colours
//! as HTML's; a directive's name, argument, `@`, `#` and modifiers as an
//! attribute's name and its `:` as text; a directive's value a TypeScript
//! layer of its own; an interpolation's text the template's text, its
//! braces punctuation; a `<script>`'s and a `<style>`'s language a layer
//! by the `lang` attribute.
//!
//! Decision 9: the directive values are many small layers (one each),
//! measured against none and one combined (`tests/vue.rs`,
//! `template_expressions_cost`; the numbers in `docs/web/vue.md`). Their
//! syntax errors are no problems (`weep.no-errors`): `item of items`,
//! `{ 'a-b': c }` are no TypeScript program, and Vue's server says what is
//! wrong in a template. A server's semantic tokens lie over all of it in
//! Smart Mode.

/// The highlight query: HTML's, then the template's own syntax.
pub(crate) fn highlights() -> String {
    format!("{}\n{}", crate::markup::HTML_HIGHLIGHTS, VUE_HIGHLIGHTS)
}

const VUE_HIGHLIGHTS: &str = r##"
["{{" "}}"] @punctuation
(directive_attribute (directive_name) @attribute.html)
(directive_attribute ["@" "#"] @attribute.html)
(directive_attribute ":" @punctuation)
(directive_attribute (directive_value) @attribute.html)
(directive_attribute (dynamic_directive_value) @attribute.html)
(directive_modifiers) @attribute.html
"##;

/// The injections: a `<script>` is JavaScript, a `<style>` CSS, unless
/// `lang` names another (`ts`, `tsx`, `scss`, `less`, `postcss`); a
/// template in another language (`pug`) stays text. A directive's value
/// is TypeScript (a superset near enough for a JavaScript component's
/// expressions), its errors left out.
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
 (#eq? @_name "lang"))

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

((directive_attribute
  (quoted_attribute_value
    (attribute_value) @injection.content))
 (#set! injection.language "typescript")
 (#set! weep.no-errors))
"#;
