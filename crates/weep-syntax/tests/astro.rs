//! Astro's components (the web pack's step 7, `docs/web/astro.md`): the
//! highlight query on Fleet's keys, the frontmatter, scripts and styles as
//! layers, the `{…}` expressions as TSX fragments, folds and symbols.

use weep_syntax::{Highlighter, Language, SyntaxTree};

const PAGE: &str = r#"---
import Layout from '../layouts/Layout.astro';
import * as UI from '../ui';
const { items = [1, 2] } = Astro.props;
const title: string = "Home";
---
<Layout title={title} client:load>
  <UI.Button set:html={title} class:list={["a", { b: true }]} />
  <h1 class="big" data-x=`x${title}`>{title.toUpperCase()}</h1>
  <ul>
    {items.map((i) => (
      <li id="row">{i * 2}</li>
    ))}
  </ul>
  {items.length > 1 && <p>many</p>}
  <my-el></my-el>
</Layout>
<script is:inline>
  var plain = 1;
</script>
<script>
  const n: number = 1;
</script>
<script type="application/ld+json">{"@type": "Thing"}</script>
<style lang="scss">
  $pad: 4px;
  h1 { padding: $pad; }
</style>
"#;

fn at(text: &str, needle: &str) -> usize {
    text.find(needle).unwrap_or_else(|| panic!("{needle}"))
}

/// The keys painting the first byte of `needle`.
fn paint(needle: &str) -> Vec<&'static str> {
    let spans = Highlighter::new().highlight(Language::Astro, PAGE.as_bytes());
    let at = at(PAGE, needle);
    let over = spans
        .iter()
        .filter(|s| s.range.start <= at && at < s.range.end);
    over.map(|s| s.attribute).collect()
}

#[test]
fn the_markup_paints_on_fleets_keys() {
    assert_eq!(paint("h1 class"), ["tagName.html"]);
    assert_eq!(paint("class=\"big"), ["attributeName.html"]);
    assert_eq!(paint("\"big\""), ["attributeValue.html"]);
    assert_eq!(paint("my-el>"), ["tagName.custom.html"]);
    assert_eq!(paint("<h1"), ["tag.html"]);
    // A component paints as a TSX file's does, a dotted one too.
    assert_eq!(paint("Layout title"), ["identifier.type"]);
    assert_eq!(paint("UI.Button"), ["identifier.type"]);
    // A directive is an instruction to the compiler; a plain attribute
    // with a colon in it is none.
    assert_eq!(paint("client:load"), ["metadata"]);
    assert_eq!(paint("set:html"), ["metadata"]);
    assert_eq!(paint("class:list"), ["metadata"]);
    assert_eq!(paint("is:inline"), ["metadata"]);
    assert_eq!(paint("data-x"), ["attributeName.html"]);
    // The fences and the braces.
    assert_eq!(paint("---\nimport"), ["punctuation"]);
    assert_eq!(paint("{title}"), ["punctuation"]);
}

#[test]
fn the_frontmatter_scripts_and_styles_are_layers_by_their_kind() {
    let tree = SyntaxTree::parse(Language::Astro, PAGE).unwrap();
    let whole: Vec<Language> = tree
        .layers()
        .iter()
        .filter(|l| !l.is_fragment())
        .map(|l| l.language())
        .collect();
    assert_eq!(
        whole,
        [
            Language::TypeScript,
            Language::JavaScript,
            Language::TypeScript,
            Language::Json,
            Language::Scss
        ]
    );
    assert_eq!(
        tree.language_at(at(PAGE, "const title")),
        Language::TypeScript
    );
    assert_eq!(
        tree.language_at(at(PAGE, "var plain")),
        Language::JavaScript
    );
    assert_eq!(tree.language_at(at(PAGE, "const n")), Language::TypeScript);
    assert_eq!(tree.language_at(at(PAGE, "\"@type\"")), Language::Json);
    assert_eq!(tree.language_at(at(PAGE, "$pad:")), Language::Scss);
    assert_eq!(paint("import Layout"), ["keyword"]);
    assert_eq!(paint("string = "), ["identifier.type"]);
    assert_eq!(paint("var plain"), ["keyword"]);
    assert_eq!(paint("h1 { padding"), ["selector.tag.css"]);
}

#[test]
fn an_expression_is_tsx_pieces_around_the_elements_in_it() {
    let tree = SyntaxTree::parse(Language::Astro, PAGE).unwrap();
    let fragments: Vec<(Language, &str)> = tree
        .layers()
        .iter()
        .filter(|l| l.is_fragment())
        .map(|l| {
            assert_eq!(l.ranges().len(), 1);
            (l.language(), &PAGE[l.ranges()[0].clone()])
        })
        .collect();
    let texts: Vec<&str> = fragments.iter().map(|(_, t)| *t).collect();
    assert_eq!(
        texts,
        [
            "title",
            "title",
            "[\"a\", { b: true }]",
            "`x${title}`",
            "title.toUpperCase()",
            "items.map((i) => (\n      ",
            "i * 2",
            "\n    ))",
            "items.length > 1 && ",
        ]
    );
    assert!(fragments.iter().all(|(l, _)| *l == Language::Tsx));
    // Coloured as TSX: a call, a number, a template literal's parts.
    assert_eq!(paint("toUpperCase"), ["identifier.function.call"]);
    assert_eq!(paint("2}</li>"), ["number"]);
    assert_eq!(paint("`x$"), ["string"]);
    // A call an element cuts in two is no call to the piece before it:
    // its name paints as a field.
    assert_eq!(paint("map((i)"), ["identifier.field"]);
    assert_eq!(paint("items.length"), ["identifier.variable"]);
    // The elements inside stay the markup's.
    assert_eq!(paint("li id"), ["tagName.html"]);
    assert_eq!(paint("id=\"row"), ["attributeName.html"]);
    // The pieces are no whole program, and their errors unsaid: a page
    // with expressions has no syntax error.
    assert!(tree.errors().is_empty(), "{:?}", tree.errors());
    assert!(tree.problems().is_empty(), "{:?}", tree.problems());
    // A comment toggle in an expression takes the markup's marks.
    assert_eq!(tree.language_at(at(PAGE, "toUpperCase")), Language::Astro);
    assert!(tree
        .layer_at(at(PAGE, "toUpperCase"))
        .unwrap()
        .is_fragment());
}

#[test]
fn a_script_layers_own_errors_are_still_said() {
    let text = "---\nconst = ;\n---\n<p>{a +}</p>\n";
    let tree = SyntaxTree::parse(Language::Astro, text).unwrap();
    let errors = tree.errors();
    // The frontmatter's, not the expression's.
    assert!(!errors.is_empty());
    assert!(
        errors.iter().all(|e| e.end <= at(text, "\n---\n<p>") + 1),
        "{errors:?}"
    );
}

#[test]
fn the_frontmatter_an_expression_and_elements_fold() {
    let tree = SyntaxTree::parse(Language::Astro, PAGE).unwrap();
    let folds = tree.folds(PAGE);
    let row = |needle: &str| PAGE[..at(PAGE, needle)].matches('\n').count();
    let has = |start: usize, end: usize| {
        folds
            .iter()
            .any(|f| f.start_row == start && f.end_row == end)
    };
    // The frontmatter from its first fence to its second.
    assert!(has(0, 5), "{folds:?}");
    // The `{…}` over three rows, by its braces.
    assert!(has(row("{items.map"), row("))}")), "{folds:?}");
    assert!(has(row("<Layout"), row("</Layout>")), "{folds:?}");
    assert!(has(row("<style"), row("</style>")), "{folds:?}");
}

#[test]
fn the_symbols_are_the_markups_and_the_frontmatters() {
    let tree = SyntaxTree::parse(Language::Astro, PAGE).unwrap();
    let symbols = tree.symbols(PAGE);
    let names: Vec<&str> = symbols.iter().map(|s| s.name.as_str()).collect();
    // The frontmatter's declarations, the elements, those inside an
    // expression too.
    assert!(names.contains(&"title"), "{names:?}");
    for name in ["Layout", "UI.Button", "h1.big", "li#row", "p", "n"] {
        assert!(names.contains(&name), "{name}: {names:?}");
    }
}
