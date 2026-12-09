//! The web pack's markup (`docs/web/markup.md`): the highlight queries of
//! HTML, CSS, SCSS and Less on Fleet's `textAttributes` keys, and the
//! symbols their files declare.
//!
//! The keys are Fleet's own: its theme files name a set for HTML
//! (`tagName.html`, `tagName.custom.html`, `tag.html`, `attributeName.html`,
//! `attributeValue.html`, `entityReference.html`) and one for CSS
//! (`selector.*.css`, `propertyName.css`, `propertyValue.css`,
//! `keyword.css`, `number.css`, `hex.css`, ...), with a colour each in
//! every bundled theme. Which node paints as which key is WEEP's reading
//! of the names, set against Fleet 1.48's own screen by eye
//! (`docs/web/markup.md`, "What was seen"). The Symbols rows below are
//! estimates: Fleet's were not seen.

use crate::symbols::{symbol, Crumb, Shows, Symbol, SymbolKind};
use tree_sitter::Node;

/// HTML: WEEP's own patterns on the grammar's seven: a tag's name (a
/// custom element's its own key), its brackets, an attribute's name and
/// its value with the quotes, an entity, a comment.
pub(crate) const HTML_HIGHLIGHTS: &str = r#"
(tag_name) @tag
((tag_name) @html.tag.custom
 (#match? @html.tag.custom "-"))
(erroneous_end_tag_name) @tag
(doctype) @html.bracket
(attribute_name) @attribute.html
(quoted_attribute_value) @string.html
(attribute_value) @string.html
(entity) @html.entity
(comment) @comment
["<" ">" "</" "/>"] @html.bracket
"#;

/// The captures of the style sheet grammars' own queries, each set on the
/// capture that paints as Fleet's key for it. In order: a longer name
/// before the one it starts with. The bare names carry the space before
/// them: `"@function"` is a token of SCSS, not a capture.
const CSS_CAPTURES: &[(&str, &str)] = &[
    // An attribute selector's text, before the dialects' plain values go.
    ("(plain_value) @string)", "(plain_value) @css.string)"),
    // The dialects' queries (Neovim's names). A plain value stays for
    // WEEP's own pattern below.
    (" @spell", ""),
    ("(plain_value) @string", ""),
    ("@keyword.function", "@css.keyword"),
    ("@keyword.return", "@css.keyword"),
    ("@keyword.import", "@css.keyword"),
    ("@keyword.repeat", "@css.keyword"),
    ("@variable.parameter", "@css.variable"),
    ("@punctuation.bracket", "@css.punctuation"),
    ("@punctuation.delimiter", "@css.punctuation"),
    // CSS's.
    ("(tag_name) @tag", "(tag_name) @css.selector.tag"),
    (
        "(nesting_selector) @tag",
        "(nesting_selector) @css.selector",
    ),
    (
        "(universal_selector) @tag",
        "(universal_selector) @css.selector",
    ),
    ("\"and\" @operator", "\"and\" @css.keyword"),
    ("\"or\" @operator", "\"or\" @css.keyword"),
    ("\"not\" @operator", "\"not\" @css.keyword"),
    ("\"only\" @operator", "\"only\" @css.keyword"),
    ("(class_name) @property", "(class_name) @css.selector.class"),
    ("(id_name) @property", "(id_name) @css.selector.id"),
    (
        "(namespace_name) @property",
        "(namespace_name) @css.selector",
    ),
    ("(tag_name) @attribute)", "(tag_name) @css.selector.pseudo)"),
    (
        "(class_name) @attribute)",
        "(class_name) @css.selector.pseudo)",
    ),
    (
        "(attribute_name) @attribute",
        "(attribute_name) @css.attribute",
    ),
    ("(important) @keyword", "(important) @css.keyword.important"),
    ("(color_value) @string.special", "(color_value) @css.hex"),
    ("(unit) @type", "(unit) @css.number.unit"),
    (" @property", " @css.property"),
    (" @function", " @css.function"),
    (" @keyword", " @css.keyword"),
    (" @string", " @css.string"),
    (" @number", " @css.number"),
    (" @operator", " @css.punctuation"),
    (" @variable", " @css.variable"),
];

fn on_fleets_keys(query: &str) -> String {
    let mut query = query.to_string();
    for (theirs, ours) in CSS_CAPTURES {
        query = query.replace(theirs, ours);
    }
    query
}

/// WEEP's patterns after the grammars' (the last matching pattern wins),
/// by what Fleet 1.48 was seen to paint (`docs/web/markup.md`): a value's
/// word (`red`, `grid`) is a property's value, the text of an attribute
/// selector a string again, a media feature's name an attribute's, a
/// custom property a variable where it is used (`var(--main)`; where it
/// is declared it is a property's name, as the grammar's later pattern
/// already has it), a colour its `#` too.
const CSS_OWN: &str = r##"
(plain_value) @css.value
(attribute_selector (plain_value) @css.string)
(feature_name) @css.attribute
((plain_value) @css.variable
 (#match? @css.variable "^--"))
(color_value "#" @css.hex)
"##;

/// CSS: the grammar's own query with its captures on Fleet's keys, then
/// WEEP's patterns.
pub(crate) fn css_highlights() -> String {
    format!(
        "{}\n{CSS_OWN}",
        on_fleets_keys(tree_sitter_css::HIGHLIGHTS_QUERY)
    )
}

/// A dialect: CSS's query, the grammar's own (`$variables`, mixins,
/// functions, the control rules, `//` comments), then WEEP's patterns.
fn dialect(own: &str) -> String {
    format!(
        "{}\n{}\n{CSS_OWN}",
        on_fleets_keys(tree_sitter_css::HIGHLIGHTS_QUERY),
        on_fleets_keys(own)
    )
}

pub(crate) fn scss_highlights() -> String {
    format!(
        "{}\n{SCSS_OWN}",
        dialect(tree_sitter_scss::HIGHLIGHTS_QUERY)
    )
}

/// SCSS's own: a mixin's name where it is declared and where it is
/// included paints with Fleet's `mixin.css`.
const SCSS_OWN: &str = r#"
(mixin_statement name: (identifier) @css.mixin)
(include_statement (identifier) @css.mixin)
"#;

pub(crate) fn less_highlights() -> String {
    dialect(tree_sitter_less::HIGHLIGHTS_QUERY)
}

/// `text` with every run of white space one space.
fn collapsed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// HTML's symbols: every element as a tag row with its id and classes
/// (`div#app.card`), nested as the elements are. Rows of the Symbols tool;
/// one with an id is found by Goto too. The crumb is the tag's name alone,
/// as Fleet's status bar has it (seen: `index.html / div`).
pub(crate) fn walk_html(node: Node<'_>, text: &str, depth: usize, out: &mut Vec<Symbol>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        // An expression in Astro's markup holds elements too.
        if child.kind() == "html_interpolation" {
            walk_html(child, text, depth, out);
            continue;
        }
        if !matches!(child.kind(), "element" | "script_element" | "style_element") {
            continue;
        }
        if let Some(inner) = html_element(child, text, depth, out) {
            walk_html(child, text, inner, out);
        }
    }
}

/// One element's row (an `element`, `script_element` or `style_element`
/// node at `depth`), pushed when it has a start tag with a name; the depth
/// its children stand at (its own without a start tag), `None` when they
/// have no rows (a start tag without a name). The step 7 hosts walk their
/// own nodes round it (`svelte::walk`).
pub(crate) fn html_element(
    child: Node<'_>,
    text: &str,
    depth: usize,
    out: &mut Vec<Symbol>,
) -> Option<usize> {
    let Some(tag) = child
        .named_child(0)
        .filter(|t| matches!(t.kind(), "start_tag" | "self_closing_tag"))
    else {
        return Some(depth);
    };
    let name = tag.named_child(0).filter(|n| n.kind() == "tag_name")?;
    let mut label = text[name.byte_range()].to_string();
    let mut has_id = false;
    let mut attributes = tag.walk();
    for attribute in tag.named_children(&mut attributes) {
        if attribute.kind() != "attribute" {
            continue;
        }
        let key = attribute
            .named_child(0)
            .map(|n| text[n.byte_range()].to_ascii_lowercase());
        let value = attribute.named_child(1).map(|v| {
            text[v.byte_range()]
                .trim_matches(|c| c == '"' || c == '\'')
                .to_string()
        });
        match (key.as_deref(), value) {
            (Some("id"), Some(id)) if !id.trim().is_empty() => {
                has_id = true;
                label.push('#');
                label.push_str(id.trim());
            }
            (Some("class"), Some(classes)) => {
                for class in classes.split_whitespace() {
                    label.push('.');
                    label.push_str(class);
                }
            }
            _ => {}
        }
    }
    let mut row = symbol(name, label, None, SymbolKind::Tag, child, depth, None);
    row.shows = Shows {
        goto: has_id,
        ..Shows::TOOL
    };
    // Fleet's status bar names the element by its tag alone (seen).
    row.crumb = Crumb::Text(text[name.byte_range()].to_string());
    out.push(row);
    Some(depth + 1)
}

/// A style sheet's symbols, for CSS, SCSS and Less: a rule by its
/// selectors, an at-rule with a block by its head (`@media (min-width:
/// 40em)`, `@keyframes spin`, `@mixin card($pad)`), nested as written, and
/// the custom properties and dialect variables declared.
pub(crate) fn walk_css(
    node: Node<'_>,
    text: &str,
    depth: usize,
    container: Option<&str>,
    out: &mut Vec<Symbol>,
) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let kind = child.kind();
        let mut blocks = child.walk();
        let block = child
            .named_children(&mut blocks)
            .find(|c| matches!(c.kind(), "block" | "keyframe_block_list"));
        match kind {
            "block" | "keyframe_block_list" => walk_css(child, text, depth, container, out),
            "declaration" => {
                let Some(name) = child.named_child(0) else {
                    continue;
                };
                let label = &text[name.byte_range()];
                if label.starts_with("--") || label.starts_with('$') || label.starts_with('@') {
                    let mut row = symbol(
                        name,
                        label.to_string(),
                        None,
                        SymbolKind::Variable,
                        child,
                        depth,
                        container,
                    );
                    row.shows = Shows::FOUND;
                    out.push(row);
                }
            }
            _ => {
                let Some(block) = block else {
                    continue;
                };
                // The head: what stands before the block.
                let head = child.start_byte()..block.start_byte();
                let label = collapsed(&text[head.clone()]);
                if label.is_empty() {
                    continue;
                }
                let symbol_kind = match kind {
                    "rule_set" | "keyframe_block" => SymbolKind::Class,
                    "keyframes_statement" | "mixin_statement" | "function_statement" => {
                        SymbolKind::Function
                    }
                    _ => SymbolKind::Module,
                };
                let name = child.named_child(0).unwrap_or(child);
                let mut row = symbol(
                    name,
                    label.clone(),
                    None,
                    symbol_kind,
                    child,
                    depth,
                    container,
                );
                // The whole head is what Goto selects.
                row.range = head.start..head.start + text[head].trim_end().len();
                if kind != "rule_set" {
                    row.shows = Shows::FOUND;
                }
                out.push(row);
                walk_css(block, text, depth + 1, Some(&label), out);
            }
        }
    }
}

#[cfg(test)]
mod corpus {
    use crate::{Language, SyntaxTree};

    /// Markup a browser takes, with whether the grammar reads it without
    /// an error node.
    pub(crate) const HTML: &[(&str, bool)] = &[
        ("<!DOCTYPE html><html><body><p>a</p></body></html>", true),
        ("<p>one<p>two", false),
        ("<ul><li>a<li>b</ul>", true),
        ("<a href=x.html class=b>x</a>", true),
        ("<input disabled><br><img src='a.png'>", true),
        ("<svg viewBox=\"0 0 1 1\"><path d=\"M0 0\"/></svg>", true),
        ("<my-element some-attr>x</my-element>", true),
        ("<p>1 & 2 &amp; 3</p>", false),
        ("<p>a < b</p>", false),
        ("<p>a <b and c</p>", false),
        ("<div><span></div>", true),
        ("<p>text</b></p>", true),
        (
            "<div @click=\"go\" :class=\"{a: b}\" v-if=\"a < b\">x</div>",
            true,
        ),
        ("<a href=\"x>broken</a>", false),
        ("<td width=100%>x</td>", true),
        ("<p>x</p", false),
        ("<template><slot name=a></slot></template>", true),
        ("<textarea><b>not a tag</textarea>", true),
        ("<title>a < b</title>", false),
    ];

    /// Style sheets browsers take.
    pub(crate) const CSS: &[(&str, bool)] = &[
        (".a { &:hover { color: red } .b { c: d } }", true),
        ("@container (min-width: 400px) { .a { b: c } }", true),
        ("@layer base, components;", true),
        ("@layer base { a { b: c } }", true),
        (".a { color: rgb(0 0 0 / 50%) }", true),
        (
            "@supports (display: grid) and (not (display: inline-grid)) { a { b: c } }",
            true,
        ),
        (":is(.a, .b) > c {}", true),
        ("a { inset: 0; aspect-ratio: 16 / 9; }", true),
        (
            "@property --x { syntax: '<length>'; inherits: false; initial-value: 0 }",
            true,
        ),
        (".a { width: calc(100% - (2 * var(--pad))) }", true),
        ("@media (width >= 600px) { a { b: c } }", false),
        (":root { --empty:; }", false),
        (":root { --json: { \"a\": 1 }; }", false),
        ("a::after { content: \"\\201C\" }", true),
        ("@import url(x.css) layer(base);", false),
        (".a { color: color-mix(in srgb, red 50%, blue) }", true),
        ("@scope (.a) to (.b) { c { d: e } }", true),
        (".grid { grid-template-areas: \"a b\" \"c d\"; }", true),
        ("a { background: url(data:image/png;base64,AAAA==) }", true),
        ("@font-face { unicode-range: U+0025-00FF, u+4??; }", true),
        (".a:has(> img) {}", true),
        (":nth-child(2n + 1 of .x) {}", true),
        ("@starting-style { a { b: c } }", true),
        ("a { color: red !important; margin: -1px auto 0 }", true),
        (
            "@media screen and (min-width: 40em), print { a { b: c } }",
            true,
        ),
        (
            "a { transition: opacity .3s cubic-bezier(.4, 0, .2, 1) }",
            true,
        ),
        ("a { font: italic bold 12px/30px Georgia, serif }", true),
        ("@keyframes x { 0%, 50% { a: b } to { a: c } }", true),
        ("a { width: 100PX; COLOR: RED }", true),
        ("@namespace svg url(http://www.w3.org/2000/svg);", true),
        (
            "a { filter: progid:DXImageTransform.Microsoft.gradient(startColorstr='#80000000') }",
            true,
        ),
        ("a { *zoom: 1; _height: 1px }", false),
    ];

    /// Why none of the four grammars' errors are problems
    /// (`Language::reports_syntax_errors`): what each misreads of text
    /// that is in use and that browsers, or the dialect's compiler, take.
    #[test]
    fn the_markup_grammars_misread_text_in_use() {
        let misread = |language: Language, corpus: &[(&str, bool)]| -> Vec<String> {
            let wrong = |(text, _): &&(&str, bool)| {
                let tree = SyntaxTree::parse(language, text).unwrap();
                // Whatever the grammar made of it, no problem is reported.
                assert!(tree.problems().is_empty() && tree.errors().is_empty());
                tree.tree().root_node().has_error()
            };
            corpus
                .iter()
                .filter(wrong)
                .map(|(t, _)| t.to_string())
                .collect()
        };
        let flagged = |corpus: &[(&str, bool)]| -> Vec<String> {
            let bad = corpus.iter().filter(|(_, clean)| !clean);
            bad.map(|(t, _)| t.to_string()).collect()
        };
        assert_eq!(misread(Language::Html, HTML), flagged(HTML));
        assert_eq!(misread(Language::Css, CSS), flagged(CSS));
        assert_eq!((flagged(HTML).len(), HTML.len()), (7, 19));
        assert_eq!((flagged(CSS).len(), CSS.len()), (5, 32));
        // The dialects' grammars read plain CSS, which each dialect takes
        // whole, worse than CSS's own does.
        assert_eq!(misread(Language::Scss, CSS).len(), 10);
        assert_eq!(misread(Language::Less, CSS).len(), 8);
    }
}
