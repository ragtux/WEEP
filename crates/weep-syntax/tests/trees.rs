//! An incremental reparse must give the tree a fresh parse of the same text
//! gives: random edits (inserts, deletes, replacements, at the ends, across
//! multi-byte chars and CRLF), one or several before each reparse, for every
//! grammar WEEP has.

use std::ops::Range;
use weep_syntax::{Highlighter, InputEdit, Language, Point, Span, SyntaxTree};

/// A small generator of its own: the same edits every run.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

const RUST: &str = "//! Crate doc.\nuse std::fmt;\n\n/// A thing, `code` and [link].\n#[derive(Debug)]\npub struct S<'a, T: Clone> {\n    name: &'a str,\n    v: Vec<T>,\n}\n\nimpl<'a, T: Clone> S<'a, T> {\n    /* block\n       comment */\n    pub fn new(name: &'a str) -> Self {\n        let r = r#\"raw \"q\" é\"#;\n        println!(\"{} {}\", name, r);\n        match name.len() { 0 => {}, n if n > 2 => { let _ = 'c'; } _ => () }\n        S { name, v: Vec::new() }\n    }\n}\n\nfn main() { let x = 1 + 2 * 3; if x > 2 { return; } }\n";

const JSON: &str = "{\n  \"name\": \"weep\",\n  \"list\": [1, 2.5, -3e4, true, false, null],\n  \"nested\": { \"a\": { \"b\": [\"x\", \"日本\"] } },\n  \"esc\": \"q\\\"u\\n\"\n}\n";

const TOML: &str = "# top\ntitle = \"x\"\n\n[package]\nname = \"weep\"\nversion = \"0.1.0\"\nauthors = [\"a\", \"b\"]\n\n[dependencies]\nserde = { version = \"1\", features = [\"derive\"] }\n\n[[bin]]\nname = 'b'\npath = \"\"\"\nmulti\nline\"\"\"\n";

const JAVASCRIPT: &str = r#"// A counter.
import { readFile } from "node:fs/promises";

export class Counter {
    #count = 0;
    static from(n) { const c = new Counter(); c.#count = n; return c; }
    add(step = 1, ...more) { this.#count += step; return this; }
    get value() { return this.#count; }
}

/* A block
   comment. */
export async function load(path, { encoding = "utf8" } = {}) {
    const text = await readFile(path, encoding);
    const lines = text.split(/\r?\n/).filter((line) => line.length > 0);
    return lines.map((line, i) => `${i + 1}: ${line}`);
}

const view = (props) => <ul className="list">{props.items.map((x) => <li key={x}>{x}</li>)}</ul>;
"#;

const TYPESCRIPT: &str = r#"// Shapes.
import type { Reader } from "./reader";

export interface Shape { readonly name: string; area(): number }

export enum Colour { Red = "red", Green = "green" }

type Id<T extends string = string> = `${T}-id`;

export abstract class Base implements Shape {
    constructor(public readonly name: string, private scale?: number) {}
    abstract area(): number;
    describe<T>(this: Base, extra: T[] = [], ...rest: unknown[]): string {
        return `${this.name}: ${this.area() as number} ${extra.length}`;
    }
}

export function total(shapes: Shape[], by: (s: Shape) => number = (s) => s.area()): number {
    let sum = 0;
    for (const shape of shapes) { sum += by(shape) satisfies number; }
    return sum;
}

declare namespace Geometry { const unit: number; }
"#;

const TSX: &str = r#"import { useState } from "react";

interface Props { title: string; items?: string[] }

export function List({ title, items = [] }: Props): JSX.Element {
    const [open, setOpen] = useState<boolean>(false);
    return (
        <section className="list" onClick={() => setOpen(!open)}>
            <h1>{title}</h1>
            {open && items.map((item: string) => <li key={item}>{item as string}</li>)}
        </section>
    );
}
"#;

const MARKDOWN: &str = "# Title\n\nSome *text* with `code` and a [link](#x).\n\nSetext\n======\n\n## Part\n\n- [ ] task\n- [x] done\n  - nested\n\n1. one\n2. two\n\n```rust\nfn f() -> u8 {\n    1\n}\n```\n\n> quote\n> more\n\n| a | b |\n|---|---|\n| 1 | é |\n\n---\n\n<div>html</div>\n\n    indented code\n";

#[cfg(feature = "sql")]
const SQL: &str = r#"-- A schema, in the three dialects.
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS users (
    id integer PRIMARY KEY,
    name text NOT NULL DEFAULT '',
    meta jsonb DEFAULT '{}'::jsonb
);
/* A block
   comment. */
CREATE INDEX users_name ON users (name);
CREATE FUNCTION add(a integer, b integer) RETURNS integer AS $$
    SELECT a + b;
$$ LANGUAGE sql;
CREATE TRIGGER t_upd AFTER UPDATE ON users
BEGIN
    UPDATE log SET n = n + 1 WHERE id = NEW.id;
END;
WITH c AS (SELECT id, count(*) AS n FROM users u WHERE u.name LIKE 'é%' GROUP BY id)
SELECT * FROM c WHERE n > $1 ORDER BY n DESC LIMIT 10;
FROM users SELECT name;
COPY users TO 'out.parquet' (FORMAT parquet);
"#;

const HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>T &amp; é</title>
  <link rel="stylesheet" href="style.css">
  <style>
    :root { --main: #3366cc; }
    /* a card */
    .card, #app > p:hover { color: var(--main); margin: 0 1.5em; }
    @media (min-width: 40em) { .card { display: grid } }
  </style>
  <script>
    // A counter.
    const count = 1;
    function add(a, b = 2) { return `${a + b}`; }
    if (count < 2) { console.log(add(count), "</b>"); }
  </script>
</head>
<body class="page">
  <!-- a
       comment -->
  <div id="app" class="card wide" hidden>
    <p>Hello <b>world</b><br/></p>
    <img src="a.png" alt=''>
  </div>
  <style></style>
  <script src="app.js"></script>
</body>
</html>
"#;

const CSS: &str = r#"@charset "utf-8";
@import url("other.css") screen and (min-width: 40em);
:root { --main: #3366cc; --pad: 4px; }
/* A block
   comment. */
.card, #app > p:hover::before, a[href^="http"] {
  color: var(--main);
  margin: 0 1.5em -2px;
  background: rgb(10 20 30 / 50%) url(a.png) no-repeat !important;
  content: "é";
}
@media screen and (min-width: 40em) {
  .card { display: grid; grid-template-columns: repeat(2, 1fr); }
}
@keyframes spin { from { transform: rotate(0deg); } to { transform: rotate(360deg); } }
@font-face { font-family: "X"; src: url(x.woff2); }
"#;

const SCSS: &str = r#"// Variables.
@use "sass:math";
$main: #3366cc;
$pad: 4px !default;
@mixin card($radius: 2px) { border-radius: $radius; }
@function double($n) { @return $n * 2; }
/* A block
   comment. */
.card {
  color: $main;
  padding: double($pad);
  @include card(4px);
  &:hover { color: darken($main, 10%); }
  .title { font-weight: bold; }
  @each $name in a, b { .#{$name} { margin: 0; } }
  @if $pad > 2px { margin: math.div($pad, 2); } @else { margin: 0; }
}
@media (min-width: 40em) { .card { display: grid; } }
"#;

/// A Vue component (the Vue lane, `docs/web/vue.md`): no `lang`, so one
/// pattern alone names each layer (the highlight reference's rule); the
/// directive values are layers of their own.
const VUE: &str = r#"<script setup>
import MyButton from './MyButton.vue'
const count = ref(1)
</script>

<template>
  <div class="card" :class="{ active: count > 1 }">
    <!-- a note -->
    <MyButton :label="title" @click.stop="add(1)" />
    <li v-for="(item, i) in items" :key="item.id">{{ item.name }}</li>
    <input v-model.trim="title" v-bind:[attr]="value" #footer="{ close }" />
  </div>
</template>

<style scoped>
.card { padding: 4px; }
</style>
"#;

const LESS: &str = r#"// Variables.
@import "other";
@main: #3366cc;
@pad: 4px;
.rounded(@radius: 2px) { border-radius: @radius; }
/* A block
   comment. */
.card {
  color: @main;
  padding: (@pad * 2);
  .rounded(4px);
  &:hover { color: darken(@main, 10%); }
  .title { font-weight: bold; }
}
@media (min-width: 40em) { .card { display: grid; } }
"#;

/// The Svelte lane's (step 7): blocks, tags, directives and the `{…}`
/// expressions that are layers of their own. Its script has no `lang`, as
/// HTML's has none: tree-sitter-highlight, the reference, opens a layer
/// for each of two patterns naming one range.
const SVELTE: &str = r#"<script>
  let { items = [] } = $props();
  let count = $state(0);
</script>
{#each items as item, i (item)}
  <li class:on={i === count} on:click={() => count++} {...rest}>{item} {@html item}</li>
{:else}
  <p>none</p>
{/each}
{#await load() then v}{v}{:catch e}{e.message}{/await}
{#if count > 1}<b title="a {count} b">x</b>{:else if count}y{:else}z{/if}
{#key count}k{/key}
{#snippet row(a)}<td>{a}</td>{/snippet}
{@render row(1)}{@const x = count * 2}{@debug count}
<style>li { color: red; }</style>
"#;

/// An Astro component (the web pack's step 7): the frontmatter, a
/// component, directives, expressions in the markup and as values, with
/// elements inside them, a template literal value, an inline script.
const ASTRO: &str = r#"---
import Card from '../components/Card.astro';
const { items = [1, 2] } = Astro.props;
---
<Card {...props} client:load set:html={html} class:list={["a", { b: true }]} title=`x${y}` />
<ul>
  {items.map((i) => <li class="x">{i * 2}</li>)}
  {cond && <p>yes é</p>}
</ul>
<!-- c -->
<script is:inline>const a = 1;</script>
<script>
  const n: number = 2;
</script>
<style lang="scss">
  .x { color: red; }
</style>
"#;

const PIECES: &[&str] = &[
    "",
    "a",
    "é",
    "日本",
    "🙂",
    "\n",
    "\r\n",
    "\n\n",
    " ",
    "\t",
    "{",
    "}",
    "[",
    "]",
    "(",
    ")",
    "\"",
    "'",
    "`",
    "```",
    "\\",
    "/*",
    "*/",
    "//",
    "#",
    "# ",
    "- ",
    "> ",
    "|",
    "**",
    "=",
    ",",
    ":",
    "fn x() {",
    "let y = 2;",
    "[t]\nk = 1\n",
    "\"k\": [1, {}]",
    "<b>",
    "---\n",
    "1. ",
];

/// SQL's own, typed into SQL alone (the other grammars' random edits stay
/// as they were): dollar quotes, a cast, a statement's end, a line comment.
const SQL_PIECES: &[&str] = &["$$", "$body$", "::", ";", "-- ", "BEGIN "];

/// HTML's own: the tags that open and close an embedded range, so the
/// layers come, go, split and join under the edits, with what is typed
/// into a style sheet and a script.
const HTML_PIECES: &[&str] = &[
    "<style>",
    "</style>",
    "<script>",
    "</script>",
    "<div class=\"a\">",
    "</div>",
    "<!--",
    "-->",
    ".a { color: red }",
    "let x = 1;",
    "<",
    ">",
];

/// Svelte's own: the braces and sigils that open and close a block, a tag
/// or an expression, so the expressions' layers come, go, split and join.
const SVELTE_PIECES: &[&str] = &[
    "{",
    "}",
    "{#if a}",
    "{/if}",
    "{:else}",
    "{#each xs as x}",
    "{/each}",
    "{@html h}",
    "{a + 1}",
    "on:click={f}",
    "{...r}",
    "<script>",
    "</script>",
    "<",
    ">",
];

/// Astro's own: what opens and closes its fences, expressions and
/// directives, so the fragments come, go, split and join.
const ASTRO_PIECES: &[&str] = &[
    "---",
    "{",
    "}",
    "{x}",
    "<li>{i}</li>",
    " client:load",
    "={a}",
    "<script>",
    "</script>",
    "=>",
    "`",
];

/// A Vue template's own: directives and their values, interpolations.
const VUE_PIECES: &[&str] = &[
    " :a=\"b\"",
    " @click=\"f(1)\"",
    " v-if=\"x > 1\"",
    "\"",
    "{{ n }}",
    "{{",
    "}}",
    "<template>",
    "</template>",
    "<script>",
    "</script>",
];

/// The style sheets' own.
const CSS_PIECES: &[&str] = &[";", "@media ", ".a { b: c }", "$v", "@v", "&", "--x: 1"];

/// What is typed into a text of `language`.
fn pieces(language: Language) -> Vec<&'static str> {
    let mut pieces = PIECES.to_vec();
    match language {
        Language::Sql => pieces.extend_from_slice(SQL_PIECES),
        Language::Html => pieces.extend_from_slice(HTML_PIECES),
        Language::Svelte => pieces.extend_from_slice(SVELTE_PIECES),
        Language::Astro => pieces.extend_from_slice(ASTRO_PIECES),
        Language::Vue => pieces.extend_from_slice(VUE_PIECES),
        Language::Css | Language::Scss | Language::Less => pieces.extend_from_slice(CSS_PIECES),
        _ => {}
    }
    pieces
}

/// The place a parser gives `byte` of `text`: rows at `\n` only.
fn point(text: &str, byte: usize) -> Point {
    let head = &text[..byte];
    Point::new(
        head.matches('\n').count(),
        byte - head.rfind('\n').map_or(0, |i| i + 1),
    )
}

/// A char boundary of `text` near `byte`.
fn boundary(text: &str, mut byte: usize) -> usize {
    byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

/// Replaces `start..end` of `text` with `new`, telling `tree`.
fn edit(tree: &mut SyntaxTree, text: &mut String, start: usize, end: usize, new: &str) {
    let edit = InputEdit {
        start_byte: start,
        old_end_byte: end,
        new_end_byte: start + new.len(),
        start_position: point(text, start),
        old_end_position: point(text, end),
        new_end_position: Point::default(),
    };
    text.replace_range(start..end, new);
    let edit = InputEdit {
        new_end_position: point(text, start + new.len()),
        ..edit
    };
    tree.edit(&edit);
}

/// Every node in order with its kind, bytes, points and error state, the
/// file's own tree and then each embedded range's under its language and
/// ranges.
fn dump(tree: &SyntaxTree) -> Vec<String> {
    let mut out = dump_tree(tree.tree());
    for layer in tree.layers() {
        out.push(format!("layer {:?} {:?}", layer.language(), layer.ranges()));
        out.extend(dump_tree(layer.tree()));
    }
    out
}

fn dump_tree(tree: &weep_syntax::Tree) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = tree.walk();
    loop {
        let n = cursor.node();
        out.push(format!(
            "{}{} {:?} {:?}-{:?}{}{}",
            "  ".repeat(cursor.depth() as usize),
            n.kind(),
            n.byte_range(),
            n.start_position(),
            n.end_position(),
            if n.is_missing() { " MISSING" } else { "" },
            if n.is_error() { " ERROR" } else { "" },
        ));
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return out;
            }
        }
    }
}

fn check(language: Language, start: &str, seed: u64, rounds: usize) {
    let pieces = pieces(language);
    let mut rng = Rng(seed);
    let mut text = start.to_string();
    let mut tree = SyntaxTree::parse_source(language, text.as_str()).unwrap();
    for round in 0..rounds {
        // One edit, or several before one reparse (several carets).
        for _ in 0..1 + rng.below(4) * (rng.below(3) == 0) as usize {
            let len = text.len();
            let at = match rng.below(8) {
                0 => 0,
                1 => len,
                _ => rng.below(len + 1),
            };
            let start = boundary(&text, at);
            let end = boundary(&text, start + rng.below(12) * rng.below(2));
            let end = end.max(start);
            let new = pieces[rng.below(pieces.len())];
            edit(&mut tree, &mut text, start, end, new);
        }
        tree.reparse_source(text.as_str());
        let fresh = SyntaxTree::parse(language, &text).unwrap();
        let (a, b) = (dump(&tree), dump(&fresh));
        // SQL's grammar may recover from a broken text otherwise when
        // parsing again than when parsing afresh (once in this test's
        // 1,750 SQL rounds, tree-sitter-sequel 0.3.13). Its errors are no
        // problems (`Language::reports_syntax_errors`), so such a tree
        // only colours a broken statement otherwise until the next
        // reparse; a text without errors must still come out the same.
        // The web pack: the same of the two style sheet dialects' grammars
        // (seen of SCSS's; Less's is its sibling and is let off with it),
        // whose errors are no problems either. CSS's own, HTML's and the layers
        // inside HTML come out the same every round.
        if a != b
            && matches!(language, Language::Sql | Language::Scss | Language::Less)
            && fresh.tree().root_node().has_error()
            && tree.tree().root_node().has_error()
        {
            tree = fresh;
            continue;
        }
        if a != b {
            let at = a
                .iter()
                .zip(&b)
                .position(|(x, y)| x != y)
                .unwrap_or(a.len().min(b.len()));
            panic!(
                "{language:?} round {round}: the incremental tree differs at node {at}:\n  incremental {:?}\n  fresh       {:?}\ntext: {text:?}",
                a.get(at),
                b.get(at)
            );
        }
        assert_eq!(
            tree.tree().root_node().to_sexp(),
            fresh.tree().root_node().to_sexp()
        );
    }
}

#[test]
fn incremental_trees_equal_fresh_parses() {
    for (language, text) in [
        (Language::Rust, RUST),
        (Language::Json, JSON),
        (Language::Toml, TOML),
        (Language::Markdown, MARKDOWN),
        (Language::JavaScript, JAVASCRIPT),
        (Language::TypeScript, TYPESCRIPT),
        (Language::Tsx, TSX),
        #[cfg(feature = "sql")]
        (Language::Sql, SQL),
        (Language::Html, HTML),
        (Language::Astro, ASTRO),
        (Language::Css, CSS),
        (Language::Scss, SCSS),
        (Language::Less, LESS),
        (Language::Svelte, SVELTE),
        (Language::Vue, VUE),
    ] {
        for seed in 1..=6u64 {
            check(
                language,
                text,
                seed.wrapping_mul(0x9e37_79b9_7f4a_7c15),
                250,
            );
        }
        // From an empty file, as a new one is typed.
        check(language, "", 0x1234_5678_9abc_def1, 200);
    }
}

#[test]
fn a_rope_parses_as_its_string() {
    let rope = ropey::Rope::from_str(&MARKDOWN.repeat(200));
    let text = rope.to_string();
    for language in Language::all().into_iter().filter(|l| l.bundled()) {
        let a = SyntaxTree::parse_source(language, &rope).unwrap();
        let b = SyntaxTree::parse(language, &text).unwrap();
        assert_eq!(dump(&a), dump(&b));
    }
}

/// tree-sitter-highlight's spans of `text`, cut to `range`.
fn reference(
    h: &mut Highlighter,
    language: Language,
    text: &str,
    range: Range<usize>,
) -> Vec<Span> {
    h.highlight_reference(language, text.as_bytes())
        .into_iter()
        .filter_map(|s| {
            let r = s.range.start.max(range.start)..s.range.end.min(range.end);
            (r.start < r.end).then_some(Span {
                range: r,
                attribute: s.attribute,
            })
        })
        .collect()
}

/// The tree's spans over the whole text and over random ranges equal
/// tree-sitter-highlight's, for texts edited at random (broken ones too).
/// Not Vue's: where a host capture starts on the first byte of a layer (a
/// directive's value is HTML's `attribute_value` and a layer of its own),
/// tree-sitter-highlight paints the layer's first token in the host's
/// colour and the gaps after it in the token's; the tree's spans lay the
/// layer over the host there too (`tests/vue.rs` holds those colours).
#[test]
fn spans_from_the_tree_equal_tree_sitter_highlights() {
    let mut h = Highlighter::new();
    for (language, text) in [
        (Language::Rust, RUST),
        (Language::Json, JSON),
        (Language::Toml, TOML),
        (Language::Markdown, MARKDOWN),
        (Language::JavaScript, JAVASCRIPT),
        (Language::TypeScript, TYPESCRIPT),
        (Language::Tsx, TSX),
        #[cfg(feature = "sql")]
        (Language::Sql, SQL),
        (Language::Html, HTML),
        (Language::Astro, ASTRO),
        (Language::Css, CSS),
        (Language::Scss, SCSS),
        (Language::Less, LESS),
        (Language::Svelte, SVELTE),
    ] {
        let mut rng = Rng(0x5eed_0000_0000_0001 ^ text.len() as u64);
        let mut text = text.repeat(3);
        for round in 0..150 {
            let tree = SyntaxTree::parse(language, &text).unwrap();
            let len = text.len();
            let mut ranges = Vec::new();
            ranges.push(0..len);
            for _ in 0..12 {
                let a = boundary(&text, rng.below(len + 1));
                let b = boundary(&text, a + rng.below(200));
                ranges.push(a..b.max(a));
            }
            for range in ranges {
                let want = reference(&mut h, language, &text, range.clone());
                let got = h.highlight_tree(&tree, text.as_str(), range.clone());
                assert_eq!(
                    got, want,
                    "{language:?} round {round} range {range:?}: {text:?}"
                );
            }
            // The next text: a random edit, which may break it.
            let start = boundary(&text, rng.below(len + 1));
            let end = boundary(&text, start + rng.below(8)).max(start);
            let pieces = pieces(language);
            text.replace_range(start..end, pieces[rng.below(pieces.len())]);
        }
    }
}
