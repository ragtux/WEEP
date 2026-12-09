//! The Vue lane (`docs/web/vue.md`): a component's colours as Fleet 1.48
//! paints them in Preview (measured under `xprobe.py`), the directive
//! values as TypeScript layers whose syntax errors are no problems, and
//! decision 9's measurement (`template_expressions_cost`, ignored: run it
//! with `--release -- --ignored --nocapture`).

use std::time::Instant;
use weep_syntax::{Highlighter, InputEdit, Language, Point, SyntaxTree};

/// The probe's component (`docs/web/vue.md`, "Colours against Fleet").
const APP: &str = "<script setup lang=\"ts\">
import MyButton from './MyButton.vue'
const count = ref<number>(1)
</script>

<template>
  <div class=\"card\" :class=\"{ active: count > 1 }\">
    <MyButton :label=\"title\" @click.stop=\"add(1)\" />
    <p v-if=\"count > 2\">{{ count * 2 }} &amp; more</p>
    <li v-for=\"(item, i) of items\" :key=\"item.id\">{{ item.name }}</li>
    <input v-model.trim=\"title\" v-bind:[attr]=\"value\" />
    <template #footer=\"{ close }\"><a @click=\"close()\">Close</a></template>
  </div>
</template>
";

/// The keys of the spans over the `nth` (from 0) `needle` of `text`.
fn keys(text: &str, needle: &str, nth: usize) -> Vec<&'static str> {
    let at = text
        .match_indices(needle)
        .nth(nth)
        .unwrap_or_else(|| panic!("{needle}"))
        .0;
    let tree = SyntaxTree::parse(Language::Vue, text).unwrap();
    let spans = Highlighter::new().highlight_tree(&tree, text, 0..text.len());
    spans
        .iter()
        .filter(|s| s.range.start <= at && at < s.range.end)
        .map(|s| s.attribute)
        .collect()
}

#[test]
fn a_templates_colours_are_fleets() {
    let k = |needle| keys(APP, needle, 0);
    // Tags: a component's as an element's (Fleet: `MyButton` is
    // `tagName.html`; a name with a dash is `tagName.custom.html`).
    assert_eq!(k("MyButton :"), ["tagName.html"]);
    assert_eq!(k("div class"), ["tagName.html"]);
    // A directive: its name, argument, `@`, `#` and modifiers are the
    // attribute's name; `:` is punctuation (Fleet paints it as text).
    assert_eq!(k("v-if"), ["attributeName.html"]);
    assert_eq!(k("label="), ["attributeName.html"]);
    assert_eq!(k(":label"), ["punctuation"]);
    assert_eq!(k("@click.stop"), ["attributeName.html"]);
    assert_eq!(k(".stop"), ["attributeName.html"]);
    assert_eq!(k("#footer"), ["attributeName.html"]);
    assert_eq!(k("[attr]"), ["attributeName.html"]);
    assert_eq!(k("model.trim"), ["attributeName.html"]);
    // A plain attribute and its value. An entity is no node of the
    // grammar's template (Fleet paints `&amp;` as `entityReference.html`).
    assert_eq!(k("class=\"card"), ["attributeName.html"]);
    assert_eq!(k("card\""), ["attributeValue.html"]);
    assert!(k("&amp;").is_empty());
    // A directive's value: its quotes the attribute value's, its text
    // TypeScript's, the first token too.
    assert_eq!(k("\"add(1)"), ["attributeValue.html"]);
    assert_eq!(k("add(1)"), ["identifier.function.call"]);
    assert_eq!(k("1)"), ["number"]);
    assert_eq!(k("count > 2"), ["identifier.variable"]);
    assert_eq!(k("{ active"), ["punctuation"]);
    assert_eq!(k("items\""), ["identifier.variable"]);
    assert_eq!(k("close()"), ["identifier.function.call"]);
    // An interpolation is the text's (Fleet colours none of it in
    // Preview), its braces punctuation.
    assert_eq!(k("{{ count"), ["punctuation"]);
    assert!(k("count * 2").is_empty(), "{:?}", k("count * 2"));
    assert!(k("2 }}").is_empty());
    // The script, as before.
    assert_eq!(k("const count"), ["keyword"]);
}

#[test]
fn a_directives_value_is_a_layer_whose_errors_are_no_problems() {
    let tree = SyntaxTree::parse(Language::Vue, APP).unwrap();
    let layers: Vec<(Language, &str)> = tree
        .layers()
        .iter()
        .map(|l| (l.language(), &APP[l.ranges()[0].clone()]))
        .collect();
    let script = &APP[APP.find('>').unwrap() + 1..APP.find("</script>").unwrap()];
    assert_eq!(
        layers,
        [
            (Language::TypeScript, script),
            (Language::TypeScript, "{ active: count > 1 }"),
            (Language::TypeScript, "title"),
            (Language::TypeScript, "add(1)"),
            (Language::TypeScript, "count > 2"),
            (Language::TypeScript, "(item, i) of items"),
            (Language::TypeScript, "item.id"),
            (Language::TypeScript, "title"),
            (Language::TypeScript, "value"),
            (Language::TypeScript, "{ close }"),
            (Language::TypeScript, "close()"),
        ]
    );
    let at = |needle: &str| APP.find(needle).unwrap();
    assert_eq!(tree.language_at(at("add(1)")), Language::TypeScript);
    assert_eq!(tree.language_at(at("count * 2")), Language::Vue);
    assert_eq!(tree.language_at(at("click.stop")), Language::Vue);
    // `(item, i) of items` is no TypeScript: Vue's server says what is
    // wrong in a template, not the grammar.
    let of = tree
        .layers()
        .iter()
        .find(|l| l.ranges()[0].start == at("(item"));
    assert!(of.unwrap().tree().root_node().has_error());
    assert!(tree.errors().is_empty(), "{:?}", tree.errors());
    assert!(tree.problems().is_empty());
    // A script's own still count.
    let broken = APP.replace("ref<number>(1)", "ref<number>((1 +");
    let tree = SyntaxTree::parse(Language::Vue, &broken).unwrap();
    assert!(!tree.problems().is_empty());
}

#[test]
fn typing_in_a_directives_value_keeps_the_layers_a_fresh_parse_has() {
    let mut text = APP.to_string();
    let mut tree = SyntaxTree::parse(Language::Vue, &text).unwrap();
    let at = text.find("add(1)").unwrap() + 5;
    let start = point(&text, at);
    let edit = InputEdit {
        start_byte: at,
        old_end_byte: at,
        new_end_byte: at + 1,
        start_position: start,
        old_end_position: start,
        new_end_position: Point::new(start.row, start.column + 1),
    };
    text.insert(at, '0');
    tree.reparse_edited(&edit, &text);
    let fresh = SyntaxTree::parse(Language::Vue, &text).unwrap();
    let dump = |t: &SyntaxTree| -> Vec<(Vec<std::ops::Range<usize>>, String)> {
        t.layers()
            .iter()
            .map(|l| (l.ranges().to_vec(), l.tree().root_node().to_sexp()))
            .collect()
    };
    assert_eq!(dump(&tree), dump(&fresh));
    assert_eq!(keys(&text, "10)", 0), ["number"]);
}

/// A large component, as real ones are: a `<script setup lang="ts">`, a
/// template of `blocks` repeated sections dense with expressions, a style.
fn large(blocks: usize) -> String {
    let mut s = String::from("<script setup lang=\"ts\">\nimport { ref, computed } from 'vue'\nimport MyButton from './MyButton.vue'\n");
    for i in 0..60 {
        s.push_str(&format!(
            "const value{i} = ref<number>({i})\nconst label{i} = computed(() => `item ${{value{i}.value}}`)\n"
        ));
    }
    s.push_str("function select(id: number) { selected.value = id }\nfunction save(item: { id: number }) { console.log(item) }\n</script>\n\n<template>\n  <main class=\"page\">\n");
    for i in 0..blocks {
        s.push_str(&format!(
"    <section v-for=\"(item, index) in items{i}\" :key=\"item.id\" class=\"row\" :class=\"{{ active: item.id === selected, 'is-odd': index % 2 }}\">
      <MyButton :label=\"item.title\" @click.stop=\"select(item.id)\" :disabled=\"!item.enabled\" />
      <span v-if=\"item.count > 0\">{{{{ item.count }}}} of {{{{ total{i} }}}}</span>
      <span v-else-if=\"loading\">{{{{ t('loading') }}}}</span>
      <input v-model.trim=\"item.name\" @keyup.enter=\"save(item)\" />
      <template #footer=\"{{ close }}\"><a :href=\"`/items/${{item.id}}`\" @click=\"close()\">{{{{ item.link }}}}</a></template>
    </section>
"));
    }
    s.push_str("  </main>\n</template>\n\n<style scoped lang=\"scss\">\n");
    for i in 0..40 {
        s.push_str(&format!(
            ".row-{i} {{\n  $pad: {i}px;\n  padding: $pad;\n  &.active {{ color: red; }}\n}}\n"
        ));
    }
    s.push_str("</style>\n");
    s
}

fn point(text: &str, byte: usize) -> Point {
    let row = text[..byte].matches('\n').count();
    let col = byte - text[..byte].rfind('\n').map_or(0, |i| i + 1);
    Point::new(row, col)
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Decision 9's measurement (`docs/web/vue.md`): parse, reparse after one
/// keystroke in an expression, and the highlight of a screen of rows.
#[test]
#[ignore]
fn template_expressions_cost() {
    for blocks in [100, 400] {
        let mut text = large(blocks);
        let lines = text.lines().count();
        let mut best = [f64::MAX; 4];
        let mut layers = 0;
        for _ in 0..7 {
            let t = Instant::now();
            let mut tree = SyntaxTree::parse(Language::Vue, &text).unwrap();
            best[0] = best[0].min(ms(t));
            layers = tree.layers().len();
            // One char typed inside an expression in the middle.
            let at = text[text.len() / 2..].find("item.title").unwrap() + text.len() / 2 + 4;
            let edit = InputEdit {
                start_byte: at,
                old_end_byte: at,
                new_end_byte: at + 1,
                start_position: point(&text, at),
                old_end_position: point(&text, at),
                new_end_position: Point::new(point(&text, at).row, point(&text, at).column + 1),
            };
            text.insert(at, 'x');
            let t = Instant::now();
            tree.reparse_edited(&edit, &text);
            best[1] = best[1].min(ms(t));
            text.remove(at);
            let mut tree = SyntaxTree::parse(Language::Vue, &text).unwrap();
            // A newline typed in the template (every range after it moves).
            let at = text[text.len() / 2..].find("<section").unwrap() + text.len() / 2;
            let edit = InputEdit {
                start_byte: at,
                old_end_byte: at,
                new_end_byte: at + 1,
                start_position: point(&text, at),
                old_end_position: point(&text, at),
                new_end_position: Point::new(point(&text, at).row + 1, 0),
            };
            text.insert(at, '\n');
            let t = Instant::now();
            tree.reparse_edited(&edit, &text);
            best[2] = best[2].min(ms(t));
            text.remove(at);
            // A screen: 60 rows from the middle.
            let tree = SyntaxTree::parse(Language::Vue, &text).unwrap();
            let start = text[..text.len() / 2].rfind('\n').unwrap();
            let end = start + text[start..].match_indices('\n').nth(60).unwrap().0;
            let h = Highlighter::new();
            let t = Instant::now();
            let spans = h.highlight_tree(&tree, text.as_str(), start..end);
            best[3] = best[3].min(ms(t));
            assert!(!spans.is_empty());
        }
        println!(
            "{lines} lines, {} KB, {layers} layers: parse {:.2} ms, keystroke in an expression {:.2} ms, newline in the template {:.2} ms, 60 rows' highlight {:.2} ms",
            text.len() / 1024,
            best[0],
            best[1],
            best[2],
            best[3]
        );
    }
}
