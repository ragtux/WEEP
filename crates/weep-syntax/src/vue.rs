//! Vue's single-file components (the web pack's step 7,
//! `docs/web/frameworks.md`; the Vue lane's file): `tree-sitter-vue-next`,
//! a host grammar whose template is HTML's nodes, with WEEP's own queries
//! on Fleet's keys. The base lane's queries are the least that works: the
//! page's colours as HTML's, a `<script>`'s and a `<style>`'s own language
//! as a layer by the `lang` attribute. The template's `{{ }}` and
//! directive values are no layers yet (decision 9: the Vue lane measures
//! layers against semantic tokens first).

/// The highlight query: HTML's, then the template's own syntax.
pub(crate) fn highlights() -> String {
    format!("{}\n{}", crate::markup::HTML_HIGHLIGHTS, VUE_HIGHLIGHTS)
}

const VUE_HIGHLIGHTS: &str = r##"
["{{" "}}"] @punctuation
(directive_attribute (directive_name) @attribute.html)
(directive_attribute ["@" ":" "#" "."] @attribute.html)
(directive_attribute (directive_value) @attribute.html)
(directive_modifier) @attribute.html
"##;

/// The injections: a `<script>` is JavaScript, a `<style>` CSS, unless
/// `lang` names another (`ts`, `tsx`, `scss`, `less`, `postcss`); a
/// template in another language (`pug`) stays text.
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
"#;
