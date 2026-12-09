//! The tests a source file declares by calling a function, read off the
//! tree-sitter tree: `describe`, `it` and `test` with a title and a
//! callback, as Vitest, Jest, Mocha and Node's own runner have them
//! (Mocha's `context`, `specify` and `suite`; the `x` and `f` prefixes;
//! `.only`, `.skip`, `.todo`, `.concurrent`, `.each(table)(title, fn)` and
//! the tagged form). For the JavaScript and TypeScript grammars; another
//! grammar has none. The gutter's run icons stand on them where no
//! language server names a file's tests (the web pack, `docs/roadmap.md`).
//!
//! Only the shape is read: a call of one of the names whose first
//! argument is the title and which is given a function (a `.todo` needs
//! none). Whether the file's project has a runner at all is not the
//! tree's to say (`weep_run::testing::web::detect`); what the file
//! imports ([`SyntaxTree::imports`]) helps there.

use crate::structure::SyntaxTree;
use crate::Language;
use std::ops::Range;
use tree_sitter::Node;

/// One `describe` or `it` call. Ranges are bytes of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestCall {
    /// A group of tests (`describe`), not one test.
    pub group: bool,
    /// The title as written: a string's text, a template with its
    /// `${...}` left in, any other expression as its source.
    pub title: String,
    /// A regular expression for the titles the call has when run, when
    /// they are not the text written: a template's values, a table's
    /// placeholders (`%s`, `$name`), a title that is no literal.
    pub pattern: Option<String>,
    /// The function's name (`describe` of `describe.only`): the line the
    /// icon stands on.
    pub name_range: Range<usize>,
    /// The whole call.
    pub range: Range<usize>,
    /// The group it is in, as an index into the same list.
    pub parent: Option<usize>,
    /// `.skip`, `.todo` or an `x` prefix.
    pub skipped: bool,
    /// `.only` or an `f` prefix.
    pub only: bool,
}

/// The names that declare a group, and a test.
const GROUPS: [&str; 5] = ["describe", "suite", "context", "xdescribe", "fdescribe"];
const TESTS: [&str; 6] = ["it", "test", "specify", "xit", "xtest", "fit"];

/// Whether a grammar's files declare tests by such calls: the others
/// have none to look for.
pub fn reads(language: Language) -> bool {
    matches!(
        language,
        Language::JavaScript | Language::TypeScript | Language::Tsx
    )
}

impl SyntaxTree {
    /// The test calls of `text`, in source order, a group before what is
    /// in it.
    pub fn test_calls(&self, text: &str) -> Vec<TestCall> {
        let mut out = Vec::new();
        if reads(self.language()) {
            walk(self.tree().root_node(), text, None, &mut out);
        }
        out
    }

    /// The modules `text` imports: `import ... from 'x'`, `import 'x'`,
    /// `export ... from 'x'` and `require('x')`, in source order.
    pub fn imports(&self, text: &str) -> Vec<String> {
        let mut out = Vec::new();
        if reads(self.language()) {
            imports(self.tree().root_node(), text, &mut out);
        }
        out
    }
}

fn imports(node: Node<'_>, text: &str, out: &mut Vec<String>) {
    match node.kind() {
        "import_statement" | "export_statement" => {
            if let Some(source) = node.child_by_field_name("source") {
                out.extend(literal(source, text));
            }
            if node.kind() == "import_statement" {
                return;
            }
        }
        "call_expression" => {
            let function = node.child_by_field_name("function");
            let required = function
                .is_some_and(|f| f.kind() == "identifier" && &text[f.byte_range()] == "require");
            if required {
                let first = node
                    .child_by_field_name("arguments")
                    .and_then(|a| a.named_child(0));
                out.extend(first.and_then(|n| literal(n, text)));
            }
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        imports(child, text, out);
    }
}

/// The text of a string literal or of a template without values.
fn literal(node: Node<'_>, text: &str) -> Option<String> {
    match node.kind() {
        "string" => Some(unescaped(inner(node, text))),
        "template_string" if !has_substitution(node) => Some(unescaped(inner(node, text))),
        _ => None,
    }
}

/// A literal's source without its quotes.
fn inner<'a>(node: Node<'_>, text: &'a str) -> &'a str {
    let source = &text[node.byte_range()];
    if source.len() >= 2 {
        &source[1..source.len() - 1]
    } else {
        ""
    }
}

fn has_substitution(node: Node<'_>) -> bool {
    let mut cursor = node.walk();
    let found = node
        .named_children(&mut cursor)
        .any(|c| c.kind() == "template_substitution");
    found
}

/// A string literal's text with its escapes read.
fn unescaped(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('v') => out.push('\u{b}'),
            // A line continuation.
            Some('\n') => {}
            Some('x') => {
                let hex: String = chars.by_ref().take(2).collect();
                out.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
            }
            Some('u') => {
                let hex: String = if chars.peek() == Some(&'{') {
                    chars.next();
                    chars.by_ref().take_while(|c| *c != '}').collect()
                } else {
                    chars.by_ref().take(4).collect()
                };
                out.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// `text` with every character a regular expression reads as its own
/// escaped.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\^$.*+?()[]{}|/-".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// What a callee is: the function's name and the members after it
/// (`describe.skip.each` is `describe` with `skip` and `each`).
struct Callee<'a> {
    name: Node<'a>,
    members: Vec<&'a str>,
    /// Called once before the call with the title: `.each(table)(...)`.
    applied: bool,
}

fn callee<'a>(function: Node<'a>, text: &'a str) -> Option<Callee<'a>> {
    let mut members = Vec::new();
    let mut applied = false;
    let mut at = function;
    loop {
        match at.kind() {
            "identifier" => {
                members.reverse();
                return Some(Callee {
                    name: at,
                    members,
                    applied,
                });
            }
            "member_expression" => {
                let property = at.child_by_field_name("property")?;
                members.push(&text[property.byte_range()]);
                at = at.child_by_field_name("object")?;
            }
            // `it.each(table)` or `` it.each`table` `` before the call.
            "call_expression" if !applied => {
                applied = true;
                at = at.child_by_field_name("function")?;
            }
            // `it<T>(...)` in TypeScript.
            "instantiation_expression" | "parenthesized_expression" => {
                at = at.named_child(0)?;
            }
            _ => return None,
        }
    }
}

/// The title a call's first argument is, with the pattern of what it is
/// at run time when that is not the text itself. `table`: the call is a
/// row of a table, whose placeholders the runner fills.
fn title(node: Node<'_>, text: &str, table: bool) -> (String, Option<String>) {
    match node.kind() {
        "string" => {
            let title = unescaped(inner(node, text));
            let pattern = table.then(|| table_pattern(&title)).flatten();
            (title, pattern)
        }
        "template_string" => {
            let source = inner(node, text);
            if !has_substitution(node) {
                let title = unescaped(source);
                let pattern = table.then(|| table_pattern(&title)).flatten();
                return (title, pattern);
            }
            // The text between the values, each value anything.
            let start = node.start_byte() + 1;
            let mut pattern = String::new();
            let mut at = start;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() != "template_substitution" {
                    continue;
                }
                pattern.push_str(&escape(&unescaped(&text[at..child.start_byte()])));
                pattern.push_str(".*");
                at = child.end_byte();
            }
            let end = node.end_byte().saturating_sub(1).max(at);
            pattern.push_str(&escape(&unescaped(&text[at..end])));
            (source.to_string(), Some(pattern))
        }
        // A name worked out when the file runs.
        _ => (text[node.byte_range()].to_string(), Some(".*".to_string())),
    }
}

/// The pattern of a table row's title: `%s`, `%i` and their kin, `$name`
/// and `$a.b` stand for the row's values. `None` when it has none (every
/// row then has this title).
fn table_pattern(title: &str) -> Option<String> {
    let mut pattern = String::new();
    let mut plain = String::new();
    let mut found = false;
    let mut chars = title.chars().peekable();
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        if c == '%' && next == Some('%') {
            chars.next();
            plain.push('%');
        } else if c == '%' && next.is_some_and(|n| "sdifjoOp#$".contains(n)) {
            chars.next();
            found = true;
            pattern.push_str(&escape(&std::mem::take(&mut plain)));
            pattern.push_str(".*");
        } else if c == '$' && next.is_some_and(|n| n.is_alphabetic() || n == '_' || n == '#') {
            while chars
                .peek()
                .is_some_and(|n| n.is_alphanumeric() || "_.#".contains(*n))
            {
                chars.next();
            }
            found = true;
            pattern.push_str(&escape(&std::mem::take(&mut plain)));
            pattern.push_str(".*");
        } else {
            plain.push(c);
        }
    }
    pattern.push_str(&escape(&plain));
    found.then_some(pattern)
}

/// The test call `node` is, if it is one.
pub(crate) fn test_call(node: Node<'_>, text: &str, parent: Option<usize>) -> Option<TestCall> {
    let callee = callee(node.child_by_field_name("function")?, text)?;
    let name = &text[callee.name.byte_range()];
    let group = GROUPS.contains(&name);
    if !group && !TESTS.contains(&name) {
        return None;
    }
    let has = |member: &str| callee.members.contains(&member);
    let table = has("each") || has("for");
    // `it.each` alone declares nothing; and only a table (or a condition,
    // `skipIf(c)(...)`) is called before the call with the title.
    if callee.applied && !(table || has("skipIf") || has("runIf")) {
        return None;
    }
    if table && !callee.applied {
        return None;
    }
    let arguments = node.child_by_field_name("arguments")?;
    if arguments.kind() != "arguments" {
        return None;
    }
    let first = arguments.named_child(0)?;
    if matches!(first.kind(), "arrow_function" | "function_expression") {
        return None;
    }
    let mut cursor = arguments.walk();
    let given_function = arguments.named_children(&mut cursor).skip(1).any(|a| {
        matches!(
            a.kind(),
            "arrow_function" | "function_expression" | "function" | "generator_function"
        )
    });
    let todo = has("todo");
    if !given_function && !todo {
        return None;
    }
    let (title, pattern) = title(first, text, table);
    Some(TestCall {
        group,
        title,
        pattern,
        name_range: callee.name.byte_range(),
        range: node.byte_range(),
        parent,
        skipped: todo || has("skip") || name.starts_with('x'),
        only: has("only") || matches!(name, "fit" | "fdescribe"),
    })
}

fn walk(node: Node<'_>, text: &str, parent: Option<usize>, out: &mut Vec<TestCall>) {
    let mut inside = parent;
    if node.kind() == "call_expression" {
        if let Some(call) = test_call(node, text, parent) {
            let group = call.group;
            out.push(call);
            if !group {
                // A test holds no tests the tree could name.
                return;
            }
            inside = Some(out.len() - 1);
        }
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        walk(child, text, inside, out);
    }
}

/// The titles of call `index` from its outermost group to itself, each
/// with its pattern.
pub fn titles(calls: &[TestCall], index: usize) -> Vec<(&str, Option<&str>)> {
    let mut out = Vec::new();
    let mut at = Some(index);
    while let Some(i) = at {
        let Some(call) = calls.get(i) else { break };
        out.push((call.title.as_str(), call.pattern.as_deref()));
        at = call.parent;
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each call as `kind path [pattern] [flags]`, the path's titles
    /// parted by ` > `.
    fn seen(language: Language, text: &str) -> Vec<String> {
        let tree = SyntaxTree::parse(language, text).unwrap();
        let calls = tree.test_calls(text);
        calls
            .iter()
            .enumerate()
            .map(|(i, call)| {
                let path: Vec<&str> = titles(&calls, i).into_iter().map(|(t, _)| t).collect();
                let mut line = format!(
                    "{} {}",
                    if call.group { "group" } else { "test" },
                    path.join(" > ")
                );
                if let Some(pattern) = &call.pattern {
                    line.push_str(&format!(" /{pattern}/"));
                }
                if call.skipped {
                    line.push_str(" skipped");
                }
                if call.only {
                    line.push_str(" only");
                }
                // The name is the function's own.
                let name = &text[call.name_range.clone()];
                assert!(GROUPS.contains(&name) || TESTS.contains(&name), "{name}");
                assert!(call.range.start <= call.name_range.start);
                line
            })
            .collect()
    }

    const SPEC: &str = r#"import { describe, it, test, expect } from 'vitest'
import helper from "./helper.js"
const fs = require('node:fs')

describe('math', () => {
  it('adds', () => { expect(1 + 1).toBe(2) })
  it.skip('is skipped', async () => {})
  test.only("only this", function () {})
  it.todo('later')
  describe.concurrent(`nested`, () => {
    test('it\'s \u0041 "quoted" one', () => {})
    it.each([1, 2])('adds %i to $name.first (100%%)', (n) => {})
    test.each`
      a | b
      ${1} | ${2}
    `('sums $a and $b', ({ a, b }) => {})
    it(`value ${helper.name} of (${1 + 1})`, () => {})
  })
  describe.each([['a'], ['b']])('table %s', (name) => {
    it('inside', () => {})
  })
})

test('top level', () => {})
xit('off', () => {})
fdescribe('focused', () => { it(helper.title, () => {}) })
"#;

    #[test]
    fn describe_and_it_calls_are_found_with_their_groups() {
        assert_eq!(
            seen(Language::TypeScript, SPEC),
            [
                "group math",
                "test math > adds",
                "test math > is skipped skipped",
                "test math > only this only",
                "test math > later skipped",
                "group math > nested",
                "test math > nested > it's A \"quoted\" one",
                "test math > nested > adds %i to $name.first (100%%) /adds .* to .* \\(100%\\)/",
                "test math > nested > sums $a and $b /sums .* and .*/",
                "test math > nested > value ${helper.name} of (${1 + 1}) /value .* of \\(.*\\)/",
                "group math > table %s /table .*/",
                "test math > table %s > inside",
                "test top level",
                "test off skipped",
                "group focused only",
                "test focused > helper.title /.*/",
            ]
        );
        // The same text in the other grammars.
        assert_eq!(
            seen(Language::JavaScript, SPEC),
            seen(Language::TypeScript, SPEC)
        );
        assert_eq!(seen(Language::Tsx, SPEC), seen(Language::TypeScript, SPEC));
    }

    #[test]
    fn mochas_and_nodes_names_and_what_is_no_test() {
        let text = r#"const { suite, test } = require('node:test')
suite('outer', function () {
  context('when ready', () => {
    specify('it works', () => {})
  })
  test('with options', { timeout: 100 }, async (t) => {
    await t.test('a subtest', () => {})
  })
})
// Not tests: no title, no callback, another function, a bare table.
test(() => {})
test('just a call')
it.each([1, 2])
describe
check('named like one', () => {})
object.test('a method', () => {})
test.skipIf(process.env.CI)('conditional', () => {})
it<number>('typed', () => {})
"#;
        assert_eq!(
            seen(Language::TypeScript, text),
            [
                "group outer",
                "group outer > when ready",
                "test outer > when ready > it works",
                "test outer > with options",
                "test conditional",
                "test typed",
            ]
        );
        // JSX in the callbacks.
        let jsx =
            "describe('App', () => {\n  it('renders', () => { render(<App a={1}>x</App>) })\n})\n";
        assert_eq!(
            seen(Language::JavaScript, jsx),
            ["group App", "test App > renders"]
        );
        assert_eq!(
            seen(Language::Tsx, jsx),
            ["group App", "test App > renders"]
        );
        // Another grammar has none.
        assert!(seen(Language::Rust, "fn main() { test(\"a\", || {}); }").is_empty());
        assert!(seen(Language::Json, "{}").is_empty());
    }

    #[test]
    fn the_icon_stands_on_the_functions_name() {
        let text = "\n  describe.only('a', () => {\n    it('b', () => {})\n  })\n";
        let tree = SyntaxTree::parse(Language::JavaScript, text).unwrap();
        let calls = tree.test_calls(text);
        assert_eq!(&text[calls[0].name_range.clone()], "describe");
        assert_eq!(calls[0].name_range.start, 3);
        assert_eq!(&text[calls[1].name_range.clone()], "it");
        assert!(text[calls[0].range.clone()].ends_with("})"));
        assert_eq!(calls[1].parent, Some(0));
        assert_eq!(titles(&calls, 1), [("a", None), ("b", None)]);
    }

    #[test]
    fn imports_are_the_modules_a_file_names() {
        let text = r#"import a from 'node:test'
import 'side-effect'
import type { T } from "./types"
export { x } from `plain`
export const y = 1
const assert = require('node:assert')
const lazy = () => require("later")
const not = require(name)
"#;
        let tree = SyntaxTree::parse(Language::TypeScript, text).unwrap();
        assert_eq!(
            tree.imports(text),
            [
                "node:test",
                "side-effect",
                "./types",
                "node:assert",
                "later"
            ]
        );
        let none = SyntaxTree::parse(Language::Toml, "a = 1").unwrap();
        assert!(none.imports("a = 1").is_empty());
    }
}
