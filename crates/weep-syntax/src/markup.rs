//! The web pack's markup (`docs/web/markup.md`): the highlight queries of
//! HTML, CSS, SCSS and Less on Fleet's `textAttributes` keys, and the
//! symbols their files declare.
//!
//! Fleet 1.48's own colours and Symbols rows for these four were not
//! seen: the keys each node paints as and the rows below are estimates
//! (HTML's three are Fleet's keys for exactly these: `tagName.html`,
//! `attributeName.html`, `attributeValue.html`).

use crate::symbols::{symbol, Crumb, Shows, Symbol, SymbolKind};
use tree_sitter::Node;

/// HTML: WEEP's own patterns on the grammar's seven, with the attribute's
/// two keys, the quotes of a value painted with it, and entities.
pub(crate) const HTML_HIGHLIGHTS: &str = r#"
(tag_name) @tag
(erroneous_end_tag_name) @tag
(doctype) @constant
(attribute_name) @attribute.html
(quoted_attribute_value) @string.html
(attribute_value) @string.html
(entity) @escape
(comment) @comment
["<" ">" "</" "/>"] @punctuation.bracket
"=" @punctuation.delimiter
"#;

/// CSS: the grammar's own query with its captures set on Fleet's keys
/// (a class or an id is a type, a property a field, a pseudo-class or an
/// attribute an attribute name, a unit part of its number, `and` and
/// `not` keywords, a colour a number with its `#`), and its two
/// custom-property patterns again at the end: the last matching pattern
/// wins, and they stand before `(property_name) @property` in the
/// grammar's file.
pub(crate) fn css_highlights() -> String {
    let mut query = tree_sitter_css::HIGHLIGHTS_QUERY.to_string();
    for (theirs, ours) in [
        ("(class_name) @property", "(class_name) @type"),
        ("(id_name) @property", "(id_name) @type"),
        ("(unit) @type", "(unit) @number"),
        ("\"and\" @operator", "\"and\" @keyword"),
        ("\"or\" @operator", "\"or\" @keyword"),
        ("\"not\" @operator", "\"not\" @keyword"),
        ("\"only\" @operator", "\"only\" @keyword"),
        ("@attribute", "@attribute.html"),
        ("(color_value) @string.special", "(color_value) @number"),
    ] {
        query = query.replace(theirs, ours);
    }
    query.push_str(CSS_VARIABLES);
    query
}

const CSS_VARIABLES: &str = r##"
((property_name) @variable
 (#match? @variable "^--"))
((plain_value) @variable
 (#match? @variable "^--"))
(color_value "#" @number)
"##;

/// A dialect's own query after CSS's, its Neovim capture names set on the
/// ones `CAPTURES` knows. A plain value stays text, as in CSS.
fn dialect(own: &str) -> String {
    let mut own = own.replace(" @spell", "");
    for (theirs, ours) in [
        ("@keyword.function", "@keyword"),
        ("@keyword.return", "@keyword"),
        ("@keyword.import", "@keyword"),
        ("@keyword.repeat", "@keyword"),
        ("(plain_value) @string", ""),
    ] {
        own = own.replace(theirs, ours);
    }
    format!("{}\n{own}\n{CSS_VARIABLES}", css_highlights())
}

/// SCSS: CSS's query, then the grammar's own (`$variables`, mixins,
/// functions, the control rules, `//` comments).
pub(crate) fn scss_highlights() -> String {
    dialect(tree_sitter_scss::HIGHLIGHTS_QUERY)
}

/// Less: the same with its grammar's own.
pub(crate) fn less_highlights() -> String {
    dialect(tree_sitter_less::HIGHLIGHTS_QUERY)
}

/// `text` with every run of white space one space.
fn collapsed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// HTML's symbols: every element as a tag row with its id and classes
/// (`div#app.card`), nested as the elements are. Rows of the Symbols tool;
/// one with an id is found by Goto too. No crumb.
pub(crate) fn walk_html(node: Node<'_>, text: &str, depth: usize, out: &mut Vec<Symbol>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if !matches!(child.kind(), "element" | "script_element" | "style_element") {
            continue;
        }
        let Some(tag) = child
            .named_child(0)
            .filter(|t| matches!(t.kind(), "start_tag" | "self_closing_tag"))
        else {
            walk_html(child, text, depth, out);
            continue;
        };
        let Some(name) = tag.named_child(0).filter(|n| n.kind() == "tag_name") else {
            continue;
        };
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
        row.crumb = Crumb::Skip;
        out.push(row);
        walk_html(child, text, depth + 1, out);
    }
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
