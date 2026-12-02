//! `complete-statement` (Fleet's id; IntelliJ's Complete Current Statement)
//! without a language server: finish the statement on the caret's line and
//! move on, from the line's own text and, for Rust, the syntax tree.
//!
//! Rust: an unclosed string and the `(`/`[` (and a `{` not at the line's
//! end) are closed; a block head (`if`, `while`, `for`, `loop`, `match`,
//! `fn`, `impl`, `struct`, `enum`, `trait`, `else`) without a body gets
//! ` {`, an indented line for the caret and `}`; another statement gets the
//! `;` it lacks, or the `,` a match arm, field, argument or element takes
//! (by the tree's enclosing list), the caret at the line's end; a line
//! ending in `{` opens an indented line inside the block (with the `}` when
//! none follows); a complete line opens a line below at its indentation.
//! JSON and TOML close strings and brackets, JSON adds the `,` between two
//! members, else the same line below.
//!
//! Fleet's exact behaviour is unprobed: this is IntelliJ's, as an estimate
//! (`docs/fleet-probe.md`).

use crate::{Language, SyntaxTree};
use std::ops::Range;

/// One caret's edit: `range` (bytes of the text before) becomes `text`, and
/// the caret goes `caret` bytes into `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatementEdit {
    pub range: Range<usize>,
    pub text: String,
    pub caret: usize,
}

/// What [`complete_statement`] does at byte `caret` of `text` in
/// `language`; `tree` is `text`'s (Rust reads its lists off it), `unit` one
/// level of indentation.
pub fn complete_statement(
    language: Language,
    text: &str,
    tree: Option<&SyntaxTree>,
    caret: usize,
    unit: &str,
) -> StatementEdit {
    let caret = caret.min(text.len());
    let start = text[..caret].rfind('\n').map_or(0, |i| i + 1);
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    let line = text[start..end]
        .strip_suffix('\r')
        .unwrap_or(&text[start..end]);
    let line_end = start + line.len();
    let indent = &line[..line.len() - line.trim_start().len()];
    let next = next_code_line(&text[end..]);
    let scan = scan(line, language);
    let code = &line[..scan.code_end];
    // What follows the code on the line (a comment), kept after an insert.
    let tail = line[scan.code_end..].trim_end();
    let below = |insert: &str| -> StatementEdit {
        let text = format!("{insert}{tail}\n{indent}");
        StatementEdit {
            range: start + scan.code_end..line_end,
            caret: text.len(),
            text,
        }
    };
    if scan.multiline || code.trim().is_empty() {
        let text = format!("\n{indent}");
        return StatementEdit {
            range: line_end..line_end,
            caret: text.len(),
            text,
        };
    }
    // A line ending in an opener: an indented line inside, and the closer
    // when the next line neither is inside nor closes it.
    if let Some(&(open, at)) = scan.open.last() {
        if scan.quote.is_none() && at + 1 == scan.code_end && is_block_opener(language, open, code)
        {
            let close = closer(open);
            let inner = format!("{indent}{unit}");
            let closed = next.is_some_and(|(lead, rest)| {
                lead.len() > indent.len() || (lead == indent && rest.starts_with(close))
            });
            let mut text = format!("{tail}\n{inner}");
            let caret = text.len();
            if !closed {
                text.push_str(&format!("\n{indent}{close}"));
            }
            return StatementEdit {
                range: start + scan.code_end..line_end,
                text,
                caret,
            };
        }
    }
    let mut insert = String::new();
    if let Some(quote) = scan.quote {
        insert.push_str(quote);
    }
    for &(open, at) in scan.open.iter().rev() {
        if open == '{' && line[at + 1..].starts_with(' ') {
            insert.push(' ');
        }
        insert.push_str(closer(open));
    }
    let finished = format!("{}{insert}", code.trim_start());
    match language {
        Language::Rust => {
            if is_rust_head(&finished) && !ends_with_any(&finished, &[";", "}", "{"]) {
                let text = format!("{insert} {{{tail}\n{indent}{unit}");
                let caret = text.len();
                let text = format!("{text}\n{indent}}}");
                return StatementEdit {
                    range: start + scan.code_end..line_end,
                    text,
                    caret,
                };
            }
            // A line just closed ends with its closer, which ends nothing.
            let complete = if insert.is_empty() {
                rust_complete(&finished)
            } else {
                finished.starts_with('#')
            };
            if !complete {
                let first = start + indent.len();
                insert.push(if rust_list_item(tree, first) {
                    ','
                } else {
                    ';'
                });
            }
        }
        Language::Json => {
            let continues = next.is_some_and(|(_, rest)| !rest.starts_with(['}', ']']));
            if continues && !ends_with_any(&finished, &[",", "{", "[", ":"]) {
                insert.push(',');
            }
        }
        Language::Toml | Language::Markdown => {}
    }
    if insert.is_empty() {
        return below("");
    }
    let range = start + scan.code_end..line_end;
    let caret = insert.len();
    let text = format!("{insert}{tail}");
    StatementEdit { range, text, caret }
}

/// The indentation and the rest of the first line after the caret's with
/// any code on it.
fn next_code_line(after: &str) -> Option<(&str, &str)> {
    after
        .split('\n')
        .skip(1)
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .find(|l| !l.trim().is_empty())
        .map(|l| {
            let rest = l.trim_start();
            (&l[..l.len() - rest.len()], rest)
        })
}

fn closer(open: char) -> &'static str {
    match open {
        '(' => ")",
        '[' => "]",
        _ => "}",
    }
}

/// Whether an opener at the line's end starts lines inside it: Rust's `{`
/// (a `(` or `[` there is closed instead), JSON's `{` and `[`, TOML's in a
/// value.
fn is_block_opener(language: Language, open: char, code: &str) -> bool {
    match language {
        Language::Rust => open == '{',
        Language::Json => open == '{' || open == '[',
        Language::Toml => code.contains('='),
        Language::Markdown => false,
    }
}

fn ends_with_any(code: &str, ends: &[&str]) -> bool {
    ends.iter().any(|e| code.ends_with(e))
}

/// Rust's block heads: a line starting with one of these (after a `}` and
/// the qualifiers) takes a body.
fn is_rust_head(code: &str) -> bool {
    let code = code.trim_start_matches('}').trim_start();
    let mut words = code.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '"'));
    let mut word = words.next().unwrap_or("");
    loop {
        match word {
            "pub" | "async" | "const" | "unsafe" | "extern" | "default" | "crate" | "super"
            | "\"C\"" | "\"Rust\"" | "" => {}
            "if" | "while" | "for" | "loop" | "match" | "fn" | "impl" | "trait" | "enum"
            | "else" => return true,
            // A tuple struct ends `;`.
            "struct" => return !code.ends_with(')'),
            _ => return false,
        }
        match words.next() {
            Some(w) => word = w,
            None => return code.trim_end().ends_with("unsafe"),
        }
    }
}

/// A Rust line that needs no terminator: one ending a statement, a block or
/// a list item, an attribute, or one that goes on below (an operator).
fn rust_complete(code: &str) -> bool {
    code.starts_with("#[")
        || code.starts_with("#!")
        || ends_with_any(
            code,
            &[
                // Not `*`: `use a::*` ends a statement.
                ";", ",", "}", "{", "=", "+", "-", "/", "%", "&", "|", ".", ":", "!", "^",
            ],
        )
}

/// Whether the Rust line starting at byte `first` is an item of a list (a
/// match arm, a field, an argument, an element): the nearest enclosing
/// list or block decides.
fn rust_list_item(tree: Option<&SyntaxTree>, first: usize) -> bool {
    let Some(tree) = tree else {
        return false;
    };
    let Some(mut node) = tree
        .tree()
        .root_node()
        .descendant_for_byte_range(first, first)
    else {
        return false;
    };
    loop {
        // Only a list or block around the line counts, not one it starts.
        let around = node.start_byte() < first || node.kind() == "source_file";
        match node.kind() {
            "match_block"
            | "field_declaration_list"
            | "field_initializer_list"
            | "enum_variant_list"
            | "arguments"
            | "array_expression"
            | "tuple_expression"
            | "parameters"
            | "tuple_pattern"
            | "struct_pattern"
            | "use_list"
            | "token_tree"
            | "ordered_field_declaration_list"
                if around =>
            {
                return true
            }
            "block" | "source_file" | "declaration_list" if around => return false,
            _ => {}
        }
        match node.parent() {
            Some(parent) => node = parent,
            None => return false,
        }
    }
}

/// A line's brackets and strings as far as the line shows them.
#[derive(Debug, Default)]
struct Scan {
    /// The brackets still open at the line's end, with their byte offsets.
    open: Vec<(char, usize)>,
    /// The closing quote of a string still open at the line's end.
    quote: Option<&'static str>,
    /// Where the code ends: before a trailing comment and whitespace.
    code_end: usize,
    /// A string or comment the line does not end (TOML's `"""`, Rust's
    /// `/*`): nothing is closed.
    multiline: bool,
}

fn scan(line: &str, language: Language) -> Scan {
    let bytes = line.as_bytes();
    let mut out = Scan::default();
    let mut code_end = line.len();
    let mut i = 0;
    let mut prev_ident = false;
    while i < bytes.len() {
        let b = bytes[i];
        let rest = &line[i..];
        let comment = match language {
            Language::Rust | Language::Json => rest.starts_with("//"),
            Language::Toml => b == b'#',
            Language::Markdown => false,
        };
        if comment {
            code_end = i;
            break;
        }
        if language == Language::Rust && rest.starts_with("/*") {
            match rest[2..].find("*/") {
                Some(e) => {
                    i += 2 + e + 2;
                    continue;
                }
                None => {
                    out.multiline = true;
                    code_end = i;
                    break;
                }
            }
        }
        // Strings: Rust's raw ones, TOML's multi-line and literal ones.
        let string = match (language, b) {
            (Language::Rust, b'r') if !prev_ident => {
                let hashes = rest[1..].bytes().take_while(|&c| c == b'#').count();
                (rest[1 + hashes..].starts_with('"')).then(|| {
                    let close: &'static str = RAW_CLOSERS[hashes.min(RAW_CLOSERS.len() - 1)];
                    (2 + hashes, close, false)
                })
            }
            (Language::Rust, b'\'') => {
                // A char literal, not a lifetime.
                let chars: Vec<char> = rest.chars().take(4).collect();
                let literal = chars.get(1) == Some(&'\\') || chars.get(2) == Some(&'\'');
                literal.then_some((1, "'", true))
            }
            (Language::Toml, _) if rest.starts_with("\"\"\"") || rest.starts_with("'''") => {
                let quote = &rest[..3];
                match rest[3..].find(quote) {
                    Some(e) => {
                        i += 3 + e + 3;
                        prev_ident = false;
                        continue;
                    }
                    None => {
                        out.multiline = true;
                        code_end = line.len();
                        break;
                    }
                }
            }
            (Language::Toml, b'\'') => Some((1, "'", false)),
            (_, b'"') => Some((1, "\"", true)),
            _ => None,
        };
        if let Some((skip, close, escapes)) = string {
            let body = &line[i + skip..];
            match find_close(body, close, escapes) {
                Some(e) => {
                    i += skip + e + close.len();
                    prev_ident = false;
                    continue;
                }
                None => {
                    out.quote = Some(close);
                    code_end = line.len();
                    out.code_end = code_end;
                    return out;
                }
            }
        }
        match b {
            b'(' | b'[' | b'{' => out.open.push((b as char, i)),
            b')' | b']' | b'}' => {
                let want = match b {
                    b')' => '(',
                    b']' => '[',
                    _ => '{',
                };
                if out.open.last().is_some_and(|&(o, _)| o == want) {
                    out.open.pop();
                }
            }
            _ => {}
        }
        prev_ident = b.is_ascii_alphanumeric() || b == b'_';
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    out.code_end = line[..code_end].trim_end().len();
    out
}

const RAW_CLOSERS: [&str; 4] = ["\"", "\"#", "\"##", "\"###"];

/// The offset of `close` in `body`, past escaped chars when `escapes`.
fn find_close(body: &str, close: &str, escapes: bool) -> Option<usize> {
    let bytes = body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if escapes && bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if body[i..].starts_with(close) {
            return Some(i);
        }
        i += body[i..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` with `|` as the caret, completed; the result with `|` at the
    /// new caret.
    fn run(language: Language, text: &str) -> String {
        let caret = text.find('|').expect("a caret");
        let text = text.replacen('|', "", 1);
        let tree = SyntaxTree::parse(language, &text);
        let edit = complete_statement(language, &text, tree.as_ref(), caret, "    ");
        let mut out = text.clone();
        let inserted = format!("{}|{}", &edit.text[..edit.caret], &edit.text[edit.caret..]);
        out.replace_range(edit.range, &inserted);
        out
    }

    fn rust(text: &str) -> String {
        run(Language::Rust, text)
    }

    #[test]
    fn a_missing_semicolon_is_added() {
        assert_eq!(
            rust("fn main() {\n    let x = 1|\n}\n"),
            "fn main() {\n    let x = 1;|\n}\n"
        );
        assert_eq!(
            rust("fn main() {\n    fo|o(1)\n}\n"),
            "fn main() {\n    foo(1);|\n}\n"
        );
        // Trailing blanks go; a comment stays after the semicolon.
        assert_eq!(rust("    let |x = 1   \n"), "    let x = 1;|\n");
        assert_eq!(rust("    let x = 1 // one|\n"), "    let x = 1;| // one\n");
    }

    #[test]
    fn brackets_and_strings_are_closed() {
        assert_eq!(
            rust("fn main() {\n    foo(bar(1, \"x|\n}\n"),
            "fn main() {\n    foo(bar(1, \"x\"));|\n}\n"
        );
        assert_eq!(
            rust("    let v = vec![1, 2|\n"),
            "    let v = vec![1, 2];|\n"
        );
        assert_eq!(
            rust("    let s = S { a: 1|\n"),
            "    let s = S { a: 1 };|\n"
        );
        // A `)` inside a string or a char does not count.
        assert_eq!(rust("    f(\")\", ')'|\n"), "    f(\")\", ')');|\n");
        assert_eq!(
            rust("    let s = r#\"a\"b\"#|\n"),
            "    let s = r#\"a\"b\"#;|\n"
        );
        // A lifetime is no char literal.
        assert_eq!(
            rust("    let r: &'a str = x|\n"),
            "    let r: &'a str = x;|\n"
        );
    }

    #[test]
    fn block_heads_get_a_body() {
        let body = |head: &str| rust(&format!("fn f() {{\n    {head}|\n}}\n"));
        assert_eq!(
            body("if x > 1"),
            "fn f() {\n    if x > 1 {\n        |\n    }\n}\n"
        );
        assert_eq!(
            body("while let Some(x) = it.next("),
            "fn f() {\n    while let Some(x) = it.next() {\n        |\n    }\n}\n"
        );
        assert_eq!(
            body("for x in xs"),
            "fn f() {\n    for x in xs {\n        |\n    }\n}\n"
        );
        assert_eq!(body("loop"), "fn f() {\n    loop {\n        |\n    }\n}\n");
        assert_eq!(
            body("match x"),
            "fn f() {\n    match x {\n        |\n    }\n}\n"
        );
        assert_eq!(
            body("} else"),
            "fn f() {\n    } else {\n        |\n    }\n}\n"
        );
        assert_eq!(rust("pub fn g(a: u8|"), "pub fn g(a: u8) {\n    |\n}");
        assert_eq!(
            rust("impl Foo for Bar|\n"),
            "impl Foo for Bar {\n    |\n}\n"
        );
        assert_eq!(rust("struct X|\n"), "struct X {\n    |\n}\n");
        assert_eq!(
            rust("pub(crate) enum E|\n"),
            "pub(crate) enum E {\n    |\n}\n"
        );
        // A tuple struct and a module declaration end with `;`.
        assert_eq!(rust("struct P(u8, u8|\n"), "struct P(u8, u8);|\n");
        assert_eq!(rust("mod tests|\n"), "mod tests;|\n");
    }

    #[test]
    fn a_line_ending_in_a_brace_opens_the_block() {
        // No closer follows: one is added.
        assert_eq!(rust("fn f() {|\n"), "fn f() {\n    |\n}\n");
        // An empty body: a line inside it.
        assert_eq!(rust("fn f() {|\n}\n"), "fn f() {\n    |\n}\n");
        // A body with lines: a line at its top.
        assert_eq!(
            rust("    if x {|\n        y();\n    }\n"),
            "    if x {\n        |\n        y();\n    }\n"
        );
    }

    #[test]
    fn a_complete_statement_opens_a_line_below() {
        assert_eq!(
            rust("fn main() {\n    let |x = 1;\n}\n"),
            "fn main() {\n    let x = 1;\n    |\n}\n"
        );
        assert_eq!(rust("    }|\n"), "    }\n    |\n");
        assert_eq!(rust("    |\n"), "    \n    |\n");
        // A line that goes on below gets nothing.
        assert_eq!(rust("    let x = a +|\n"), "    let x = a +\n    |\n");
        assert_eq!(rust("#[derive(Debug)]|\n"), "#[derive(Debug)]\n|\n");
    }

    #[test]
    fn list_items_take_a_comma() {
        assert_eq!(
            rust("fn f() {\n    match x {\n        Some(y) => y|\n        None => 0,\n    }\n}\n"),
            "fn f() {\n    match x {\n        Some(y) => y,|\n        None => 0,\n    }\n}\n"
        );
        assert_eq!(
            rust("struct S {\n    a: u8|\n}\n"),
            "struct S {\n    a: u8,|\n}\n"
        );
        assert_eq!(
            rust("fn f() {\n    g(\n        h(1|\n    );\n}\n"),
            "fn f() {\n    g(\n        h(1),|\n    );\n}\n"
        );
        assert_eq!(
            rust("fn f() {\n    let s = S {\n        a: 1|\n    };\n}\n"),
            "fn f() {\n    let s = S {\n        a: 1,|\n    };\n}\n"
        );
        // A statement inside an arm's block is a statement.
        assert_eq!(
            rust(
                "fn f() {\n    match x {\n        _ => {\n            g()|\n        }\n    }\n}\n"
            ),
            "fn f() {\n    match x {\n        _ => {\n            g();|\n        }\n    }\n}\n"
        );
        // A continuation line of a statement in a block.
        assert_eq!(
            rust("fn f() {\n    let x = a\n        .b()|\n}\n"),
            "fn f() {\n    let x = a\n        .b();|\n}\n"
        );
    }

    #[test]
    fn crlf_lines_keep_their_ending() {
        assert_eq!(
            rust("fn f() {\r\n    g()|\r\n}\r\n"),
            "fn f() {\r\n    g();|\r\n}\r\n"
        );
    }

    #[test]
    fn json_closes_and_separates() {
        let json = |t: &str| run(Language::Json, t);
        // A member before another takes a comma.
        assert_eq!(
            json("{\n  \"a\": 1|\n  \"b\": 2\n}\n"),
            "{\n  \"a\": 1,|\n  \"b\": 2\n}\n"
        );
        // The last one does not: a line below.
        assert_eq!(
            json("{\n  \"a\": 1,\n  \"b\": 2|\n}\n"),
            "{\n  \"a\": 1,\n  \"b\": 2\n  |\n}\n"
        );
        assert_eq!(json("{\n  \"a\": [1, 2|\n}\n"), "{\n  \"a\": [1, 2]|\n}\n");
        assert_eq!(
            json("{\n  \"a\": \"x|\n  \"b\": 2\n}\n"),
            "{\n  \"a\": \"x\",|\n  \"b\": 2\n}\n"
        );
        // An opener at the end: a line inside and its closer.
        assert_eq!(
            json("{\n  \"a\": [|\n  \"b\": 2\n}\n"),
            "{\n  \"a\": [\n      |\n  ]\n  \"b\": 2\n}\n"
        );
        assert_eq!(json("{|\n}\n"), "{\n    |\n}\n");
    }

    #[test]
    fn toml_closes_or_opens_a_line() {
        let toml = |t: &str| run(Language::Toml, t);
        assert_eq!(toml("[package|\n"), "[package]|\n");
        assert_eq!(toml("[[bin|\n"), "[[bin]]|\n");
        assert_eq!(toml("name = \"weep|\n"), "name = \"weep\"|\n");
        assert_eq!(toml("xs = [1, 2|\n"), "xs = [1, 2]|\n");
        assert_eq!(toml("name = \"weep\"|\n"), "name = \"weep\"\n|\n");
        assert_eq!(
            toml("name = \"weep\" # the app|\n"),
            "name = \"weep\" # the app\n|\n"
        );
        assert_eq!(toml("xs = [|\n"), "xs = [\n    |\n]\n");
        // A multi-line string is left alone.
        assert_eq!(toml("s = \"\"\"a|\n"), "s = \"\"\"a\n|\n");
    }
}
