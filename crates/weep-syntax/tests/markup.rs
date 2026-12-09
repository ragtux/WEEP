//! The web pack's markup (`docs/web/markup.md`): HTML with the CSS of a
//! `<style>` and the JavaScript of a `<script>` as layers of their own
//! grammars, and the three style sheet languages.

use std::path::Path;
use weep_syntax::{Highlighter, InputEdit, Language, Point, SymbolKind, SyntaxTree};

const PAGE: &str = "<!doctype html>
<html>
<head>
  <style>
    /* look */
    .card {
      color: #3366cc;
    }
  </style>
  <script>
    // count
    function add(a, b) {
      return [a, b];
    }
  </script>
</head>
<body>
  <!-- note -->
  <div id=\"app\" class=\"card wide\">
    <p>Hello &amp; bye</p>
  </div>
</body>
</html>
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

fn layer_languages(text: &str) -> Vec<Language> {
    let tree = SyntaxTree::parse(Language::Html, text).unwrap();
    tree.layers().iter().map(|l| l.language()).collect()
}

#[test]
fn the_markup_files_have_their_grammars_and_comment_marks() {
    let of = |p: &str| Language::from_path(Path::new(p));
    assert_eq!(of("index.html"), Some(Language::Html));
    assert_eq!(of("a.HTM"), Some(Language::Html));
    assert_eq!(of("style.css"), Some(Language::Css));
    assert_eq!(of("a.scss"), Some(Language::Scss));
    assert_eq!(of("a.less"), Some(Language::Less));
    assert_eq!(of("tsconfig.json"), Some(Language::Json));
    assert_eq!(Language::Html.display_name(), "HTML");
    assert_eq!(Language::Less.display_name(), "Less");
    assert_eq!(Language::Html.line_comment(), None);
    assert_eq!(Language::Html.block_comment(), Some(("<!--", "-->")));
    assert_eq!(Language::Css.line_comment(), None);
    assert_eq!(Language::Css.block_comment(), Some(("/*", "*/")));
    assert_eq!(Language::Scss.line_comment(), Some("// "));
    assert_eq!(Language::Less.line_comment(), Some("// "));
}

#[test]
fn a_style_and_a_script_are_layers_of_their_own_grammars() {
    let tree = SyntaxTree::parse(Language::Html, PAGE).unwrap();
    assert_eq!(tree.language(), Language::Html);
    let layers = tree.layers();
    assert_eq!(
        layers.iter().map(|l| l.language()).collect::<Vec<_>>(),
        [Language::Css, Language::JavaScript]
    );
    // A layer is the element's text, between its tags.
    let style = at(PAGE, "<style>") + "<style>".len()..at(PAGE, "</style>");
    let script = at(PAGE, "<script>") + "<script>".len()..at(PAGE, "</script>");
    assert_eq!(layers[0].ranges(), std::slice::from_ref(&style));
    assert_eq!(layers[1].ranges(), std::slice::from_ref(&script));
    // The grammar a place is written in: what a comment toggle goes by.
    assert_eq!(tree.language_at(at(PAGE, "<html>")), Language::Html);
    assert_eq!(tree.language_at(at(PAGE, ".card")), Language::Css);
    assert_eq!(tree.language_at(at(PAGE, "function")), Language::JavaScript);
    assert_eq!(tree.language_at(at(PAGE, "<div")), Language::Html);
    // Both ends of the text are in the layer; the tags are HTML.
    assert_eq!(tree.language_at(style.start), Language::Css);
    assert_eq!(tree.language_at(style.end), Language::Css);
    assert_eq!(tree.language_at(style.start - 1), Language::Html);
    assert_eq!(tree.language_at(style.end + 1), Language::Html);
    assert_eq!(tree.language_at(script.end), Language::JavaScript);
    // A file without embedded languages has no layers.
    assert!(SyntaxTree::parse(Language::Css, ".a {}")
        .unwrap()
        .layers()
        .is_empty());
    assert!(SyntaxTree::parse(Language::Rust, "fn a() {}")
        .unwrap()
        .layers()
        .is_empty());
}

#[test]
fn a_type_or_lang_attribute_names_the_language() {
    let script = |open: &str| layer_languages(&format!("{open}let a = {{}};</script>"));
    assert_eq!(script("<script>"), [Language::JavaScript]);
    assert_eq!(script("<script type=\"module\">"), [Language::JavaScript]);
    assert_eq!(
        script("<script type=text/javascript>"),
        [Language::JavaScript]
    );
    assert_eq!(script("<script type='application/json'>"), [Language::Json]);
    assert_eq!(script("<script type=\"importmap\">"), [Language::Json]);
    assert_eq!(script("<script lang=\"ts\">"), [Language::TypeScript]);
    assert_eq!(script("<script async defer>"), [Language::JavaScript]);
    // Another attribute's value names nothing.
    assert_eq!(script("<script src=\"ts\">"), [Language::JavaScript]);
    // A kind WEEP has no grammar for stays HTML's text.
    assert_eq!(script("<script type=\"text/x-template\">"), []);
    let style = |open: &str| layer_languages(&format!("{open}.a {{ b: c }}</style>"));
    assert_eq!(style("<style>"), [Language::Css]);
    assert_eq!(style("<style type=\"text/css\">"), [Language::Css]);
    assert_eq!(style("<style lang=\"scss\">"), [Language::Scss]);
    assert_eq!(style("<style lang=\"less\">"), [Language::Less]);
    // An empty element has no text to be a layer.
    assert_eq!(layer_languages("<style></style><script></script>"), []);
    // The names an injection may use.
    for (name, language) in [
        ("JS", Language::JavaScript),
        (" text/javascript; charset=utf-8 ", Language::JavaScript),
        ("tsx", Language::Tsx),
        ("application/ld+json", Language::Json),
        ("css", Language::Css),
        ("html", Language::Html),
        ("rust", Language::Rust),
    ] {
        assert_eq!(Language::from_injection(name), Some(language), "{name}");
    }
    assert_eq!(Language::from_injection("regex"), None);
    assert_eq!(Language::from_injection(""), None);
}

#[test]
fn each_range_is_coloured_by_its_grammar() {
    let html = |needle: &str| attr(PAGE, Language::Html, needle);
    // HTML's own, on Fleet's three keys.
    assert_eq!(html("head>"), ["tagName.html"]);
    assert_eq!(html("id="), ["attributeName.html"]);
    assert_eq!(html("\"app\""), ["attributeValue.html"]);
    assert_eq!(html("app\""), ["attributeValue.html"]);
    assert_eq!(html("<!-- note"), ["comment"]);
    assert_eq!(html("&amp;"), ["entityReference.html"]);
    assert_eq!(html("<div"), ["tag.html"]);
    assert_eq!(html("<!doctype"), ["tag.html"]);
    assert_eq!(html("Hello"), [] as [&str; 0]);
    let custom = "<my-card kind=x></my-card>";
    assert_eq!(
        attr(custom, Language::Html, "my-card"),
        ["tagName.custom.html"]
    );
    assert_eq!(attr(custom, Language::Html, "x>"), ["attributeValue.html"]);
    // The style's CSS.
    assert_eq!(html("/* look"), ["comment"]);
    assert_eq!(html("card {"), ["selector.class.css"]);
    assert_eq!(html("color:"), ["propertyName.css"]);
    assert_eq!(html("#3366cc"), ["hex.css"]);
    assert_eq!(html("3366cc"), ["hex.css"]);
    // The script's JavaScript.
    assert_eq!(html("// count"), ["comment"]);
    assert_eq!(html("function"), ["keyword"]);
    assert_eq!(html("add("), ["identifier.function.call"]);
    assert_eq!(html("a, b)"), ["identifier.parameter"]);
    assert_eq!(html("return"), ["keyword"]);
    // The tags round them stay HTML.
    assert_eq!(html("style>"), ["tagName.html"]);
    assert_eq!(html("script>"), ["tagName.html"]);
}

#[test]
fn a_range_of_a_page_is_painted_as_the_whole_is() {
    let tree = SyntaxTree::parse(Language::Html, PAGE).unwrap();
    let h = Highlighter::new();
    let whole = h.highlight_tree(&tree, PAGE, 0..PAGE.len());
    assert_eq!(
        whole,
        Highlighter::new().highlight(Language::Html, PAGE.as_bytes())
    );
    for (start, end) in [
        (0, 40),
        (at(PAGE, ".card") + 2, at(PAGE, "add")),
        (100, 101),
    ] {
        let cut: Vec<_> = whole
            .iter()
            .filter_map(|s| {
                let r = s.range.start.max(start)..s.range.end.min(end);
                (r.start < r.end).then_some((r, s.attribute))
            })
            .collect();
        let got: Vec<_> = h
            .highlight_tree(&tree, PAGE, start..end)
            .into_iter()
            .map(|s| (s.range, s.attribute))
            .collect();
        assert_eq!(got, cut, "{start}..{end}");
    }
}

#[test]
fn elements_and_embedded_blocks_fold() {
    let tree = SyntaxTree::parse(Language::Html, PAGE).unwrap();
    let row = |needle: &str| PAGE[..at(PAGE, needle)].matches('\n').count();
    let folds: Vec<(usize, usize)> = tree
        .folds(PAGE)
        .iter()
        .map(|f| (f.start_row, f.end_row))
        .collect();
    for (head, last) in [
        ("<html>", "</html>"),
        ("<head>", "</head>"),
        ("<style>", "</style>"),
        // The CSS block and the JavaScript function's body, by their own
        // grammars.
        (".card {", "    }\n  </style>"),
        ("<script>", "</script>"),
        ("function add", "    }\n  </script>"),
        ("<body>", "</body>"),
        ("<div id", "</div>"),
    ] {
        assert!(folds.contains(&(row(head), row(last))), "{head}: {folds:?}");
    }
    // One row holds no fold.
    assert!(!folds.iter().any(|(start, _)| *start == row("<p>")));
    // An element folds from the end of its start tag to its end tag.
    let html = tree.folds(PAGE)[0].clone();
    assert_eq!(html.inner, at(PAGE, "<html>") + 6..at(PAGE, "</html>"));
    // A comment over several rows folds between its marks.
    let text = "<p>a</p>\n<!-- one\ntwo -->\n";
    let tree = SyntaxTree::parse(Language::Html, text).unwrap();
    let folds = tree.folds(text);
    assert_eq!(folds.len(), 1);
    assert_eq!(folds[0].inner, at(text, " one")..at(text, "-->"));
}

#[test]
fn brackets_comments_and_selections_go_by_the_layer() {
    let tree = SyntaxTree::parse(Language::Html, PAGE).unwrap();
    // A bracket pair inside the script, and one inside the style.
    let open = at(PAGE, "[a, b]");
    assert_eq!(tree.matching_bracket(open), Some((open, open + 5)));
    let brace = at(PAGE, "{\n      color");
    assert_eq!(
        tree.matching_bracket(brace),
        Some((brace, at(PAGE, "}\n  </style>")))
    );
    // Every comment, in order: the CSS one, the JavaScript one, HTML's.
    let comments: Vec<&str> = tree.comments(PAGE).into_iter().map(|r| &PAGE[r]).collect();
    assert_eq!(comments, ["/* look */", "// count", "<!-- note -->"]);
    // A selection grows through the script's own nodes, then out into
    // the page's.
    let name = at(PAGE, "a, b]");
    let mut range = name..name;
    let mut steps = Vec::new();
    while let Some(next) = tree.expand(range.clone()) {
        steps.push(
            PAGE[next.clone()]
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string(),
        );
        range = next;
        assert!(steps.len() < 30);
    }
    assert_eq!(steps[0], "a");
    assert_eq!(steps[1], "[a, b]");
    assert!(
        steps.contains(&"function add(a, b) {".to_string()),
        "{steps:?}"
    );
    assert!(steps.contains(&"<script>".to_string()), "{steps:?}");
    assert_eq!(steps.last().map(String::as_str), Some("<!doctype html>"));
    // And shrinks back into the layer.
    let call = at(PAGE, "[a, b]")..at(PAGE, "[a, b]") + 6;
    assert_eq!(tree.shrink(call, name), Some(name..name + 1));
}

#[test]
fn a_scripts_syntax_errors_are_reported_and_the_markups_are_not() {
    let text = "<p>a < b</p>\n<style>.a { b: }</style>\n<script>let = ;</script>\n";
    let tree = SyntaxTree::parse(Language::Html, text).unwrap();
    let problems = tree.problems();
    assert!(!problems.is_empty());
    let script = at(text, "<script>")..at(text, "</script>");
    for p in &problems {
        assert!(
            script.start <= p.range.start && p.range.end <= script.end,
            "{p:?}"
        );
    }
    assert_eq!(tree.errors().len(), problems.len());
    // The page alone, and a style sheet, report none.
    let page = SyntaxTree::parse(Language::Html, "<p>a < b</p><p").unwrap();
    assert!(page.problems().is_empty());
    let sheet = SyntaxTree::parse(Language::Css, ".a { b: }}").unwrap();
    assert!(sheet.tree().root_node().has_error() && sheet.problems().is_empty());
}

#[test]
fn the_symbols_of_a_page_are_its_elements_with_the_embedded_ones_inside() {
    let tree = SyntaxTree::parse(Language::Html, PAGE).unwrap();
    let rows: Vec<(usize, String, SymbolKind)> = tree
        .symbols(PAGE)
        .into_iter()
        .map(|s| (s.depth, s.signature, s.kind))
        .collect();
    let row = |depth: usize, name: &str, kind| (depth, name.to_string(), kind);
    assert_eq!(
        rows,
        [
            row(0, "html", SymbolKind::Tag),
            row(1, "head", SymbolKind::Tag),
            row(2, "style", SymbolKind::Tag),
            row(3, ".card", SymbolKind::Class),
            row(2, "script", SymbolKind::Tag),
            row(3, "add(a, b)", SymbolKind::Function),
            row(1, "body", SymbolKind::Tag),
            row(2, "div#app.card.wide", SymbolKind::Tag),
            row(3, "p", SymbolKind::Tag),
        ]
    );
    // Source order, as the outline needs it.
    let starts: Vec<usize> = tree.symbols(PAGE).iter().map(|s| s.start).collect();
    assert!(starts.windows(2).all(|w| w[0] <= w[1]), "{starts:?}");
    // The crumb inside an element is its tag's name, inside a style's
    // rule the rule's selectors, inside a script's function its name.
    let crumb = |needle: &str| weep_syntax::crumb_at(&tree.symbols(PAGE), at(PAGE, needle));
    assert_eq!(crumb("Hello"), Some("p".to_string()));
    assert_eq!(crumb("    <p>"), Some("div".to_string()));
    assert_eq!(crumb("color:"), Some(".card".to_string()));
    assert_eq!(crumb("return"), Some("add".to_string()));
    // An element with an id is found by Goto; the others are the tool's.
    let symbols = tree.symbols(PAGE);
    let found: Vec<&str> = symbols
        .iter()
        .filter(|s| s.shows.goto && s.kind == SymbolKind::Tag)
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(found, ["div#app.card.wide"]);
}

fn point(text: &str, byte: usize) -> Point {
    let head = &text[..byte];
    Point::new(
        head.matches('\n').count(),
        byte - head.rfind('\n').map_or(0, |i| i + 1),
    )
}

/// Replaces `start..end` of `text` with `new`, telling `tree`.
fn edit(tree: &mut SyntaxTree, text: &mut String, start: usize, end: usize, new: &str) {
    let before = (point(text, start), point(text, end));
    text.replace_range(start..end, new);
    tree.edit(&InputEdit {
        start_byte: start,
        old_end_byte: end,
        new_end_byte: start + new.len(),
        start_position: before.0,
        old_end_position: before.1,
        new_end_position: point(text, start + new.len()),
    });
}

#[test]
fn layers_follow_the_edits_before_and_after_a_parse() {
    let mut text = PAGE.to_string();
    let mut tree = SyntaxTree::parse(Language::Html, &text).unwrap();
    // Typed above both: told the edit, not yet parsed again, the layers
    // are where their text now is (what a view paints meanwhile).
    edit(&mut tree, &mut text, 0, 0, "<!-- top -->\n");
    assert_eq!(tree.language_at(at(&text, ".card")), Language::Css);
    assert_eq!(
        tree.language_at(at(&text, "function")),
        Language::JavaScript
    );
    assert_eq!(tree.language_at(at(&text, "<div")), Language::Html);
    // Typed inside the style: its range grows with it.
    let inside = at(&text, "color:");
    edit(&mut tree, &mut text, inside, inside, "margin: 0;\n      ");
    let style = at(&text, "<style>") + 7..at(&text, "</style>");
    assert_eq!(tree.layers()[0].ranges(), [style]);
    tree.reparse_source(text.as_str());
    let fresh = SyntaxTree::parse(Language::Html, &text).unwrap();
    assert_eq!(tree.folds(&text), fresh.folds(&text));
    assert_eq!(tree.symbols(&text), fresh.symbols(&text));
    let h = Highlighter::new();
    assert_eq!(
        h.highlight_tree(&tree, text.as_str(), 0..text.len()),
        h.highlight_tree(&fresh, text.as_str(), 0..text.len())
    );
    // The style's closing tag deleted: its layer goes at the edit, and
    // the parse makes of the rest what a fresh one does.
    let close = at(&text, "</style>");
    edit(&mut tree, &mut text, close, close + 8, "");
    tree.reparse_source(text.as_str());
    let fresh = SyntaxTree::parse(Language::Html, &text).unwrap();
    let languages = |t: &SyntaxTree| -> Vec<_> {
        let layers = t.layers().iter();
        layers
            .map(|l| (l.language(), l.ranges().to_vec()))
            .collect()
    };
    assert_eq!(languages(&tree), languages(&fresh));
    // A script typed into a page that had none.
    let mut text = "<p>a</p>\n".to_string();
    let mut tree = SyntaxTree::parse(Language::Html, &text).unwrap();
    assert!(tree.layers().is_empty());
    let end = text.len();
    edit(
        &mut tree,
        &mut text,
        end,
        end,
        "<script>let a = 1;</script>\n",
    );
    tree.reparse_source(text.as_str());
    assert_eq!(tree.language_at(at(&text, "let")), Language::JavaScript);
    // A fork is parsed on another thread with layers of its own.
    let mut fork = tree.fork().unwrap();
    edit(&mut fork, &mut text, 0, 0, "<style>a{}</style>");
    fork.reparse_source(text.as_str());
    assert_eq!(fork.layers().len(), 2);
    assert_eq!(tree.layers().len(), 1);
}

#[test]
fn style_sheets_are_coloured_folded_and_outlined() {
    let css = "@import \"a.css\";\n:root { --main: #3366cc; }\n/* c */\n.card, #app > p:hover {\n  color: var(--main);\n  margin: 0 1.5em !important;\n}\n@media (min-width: 40em) {\n  .card { display: grid; }\n}\n@keyframes spin {\n  from { top: 0 }\n}\n";
    let a = |needle: &str| attr(css, Language::Css, needle);
    assert_eq!(a("@import"), ["keyword.css"]);
    assert_eq!(a("\"a.css\""), ["string.css"]);
    assert_eq!(a("--main:"), ["propertyName.css"]);
    assert_eq!(a("min-width"), ["attributeName.css"]);
    assert_eq!(a("/* c */"), ["comment"]);
    assert_eq!(a("card,"), ["selector.class.css"]);
    assert_eq!(a("app >"), ["selector.id.css"]);
    assert_eq!(a("p:hover"), ["selector.tag.css"]);
    assert_eq!(a("hover"), ["selector.pseudo.css"]);
    assert_eq!(a("color:"), ["propertyName.css"]);
    assert_eq!(a("var("), ["identifier.function.css"]);
    assert_eq!(a("--main)"), ["identifier.variable.css"]);
    assert_eq!(a("1.5em"), ["number.css"]);
    assert_eq!(a("em !"), ["number.unit.css"]);
    assert_eq!(a("!important"), ["keyword.important.css"]);
    assert_eq!(a("@media"), ["keyword.css"]);
    assert_eq!(a("from"), ["keyword.css"]);
    assert_eq!(a("grid"), ["propertyValue.css"]);
    assert_eq!(a("{\n  color"), ["punctuation.css"]);
    let tree = SyntaxTree::parse(Language::Css, css).unwrap();
    let folds: Vec<(usize, usize)> = tree
        .folds(css)
        .iter()
        .map(|f| (f.start_row, f.end_row))
        .collect();
    assert_eq!(folds, [(3, 6), (7, 9), (10, 12)]);
    let rows = |language: Language, text: &str| -> Vec<(usize, String, SymbolKind)> {
        let tree = SyntaxTree::parse(language, text).unwrap();
        let symbols = tree.symbols(text).into_iter();
        symbols.map(|s| (s.depth, s.signature, s.kind)).collect()
    };
    let row = |depth: usize, name: &str, kind| (depth, name.to_string(), kind);
    assert_eq!(
        rows(Language::Css, css),
        [
            row(0, ":root", SymbolKind::Class),
            row(1, "--main", SymbolKind::Variable),
            row(0, ".card, #app > p:hover", SymbolKind::Class),
            row(0, "@media (min-width: 40em)", SymbolKind::Module),
            row(1, ".card", SymbolKind::Class),
            row(0, "@keyframes spin", SymbolKind::Function),
            row(1, "from", SymbolKind::Class),
        ]
    );
    // The two dialects: CSS's colours and their own words.
    let scss = "// note\n$main: #3366cc;\n@mixin card($r) { border-radius: $r; }\n.card {\n  color: $main;\n  @include card(2px);\n  &:hover { color: red; }\n}\n";
    let s = |needle: &str| attr(scss, Language::Scss, needle);
    assert_eq!(s("// note"), ["comment"]);
    assert_eq!(s("@mixin"), ["keyword.css"]);
    assert_eq!(s("@include"), ["keyword.css"]);
    assert_eq!(s("card($r)"), ["mixin.css"]);
    assert_eq!(s("card(2px)"), ["mixin.css"]);
    assert_eq!(s("card {"), ["selector.class.css"]);
    assert_eq!(s("color:"), ["propertyName.css"]);
    assert_eq!(s("$main;"), ["identifier.variable.css"]);
    assert_eq!(s("red"), ["propertyValue.css"]);
    assert_eq!(
        rows(Language::Scss, scss),
        [
            row(0, "$main", SymbolKind::Variable),
            row(0, "@mixin card($r)", SymbolKind::Function),
            row(0, ".card", SymbolKind::Class),
            row(1, "&:hover", SymbolKind::Class),
        ]
    );
    let less = "// note\n@main: #3366cc;\n.card {\n  color: @main;\n  &:hover { color: red; }\n}\n";
    let l = |needle: &str| attr(less, Language::Less, needle);
    assert_eq!(l("// note"), ["comment"]);
    assert_eq!(l("card {"), ["selector.class.css"]);
    assert_eq!(l("color:"), ["propertyName.css"]);
    assert_eq!(l("@main;"), ["identifier.variable.css"]);
    assert_eq!(
        rows(Language::Less, less),
        [
            row(0, "@main", SymbolKind::Variable),
            row(0, ".card", SymbolKind::Class),
            row(1, "&:hover", SymbolKind::Class),
        ]
    );
}
