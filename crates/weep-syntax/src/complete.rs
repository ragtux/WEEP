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
//! members, else the same line below. JavaScript, TypeScript and TSX take
//! Rust's form with their own words: the block heads are `if`, `else`, `for`,
//! `while`, `do`, `switch`, `try`, `catch`, `finally`, `function`, `class`,
//! `interface`, `enum` and `namespace` (and a method in a class body), the
//! lists whose items end `,` are arguments, parameters, arrays, objects,
//! patterns, imports and exports and an enum's body; anything else ends `;`.
//! A line inside JSX (an element begun on another line, or one the tree
//! could not close) only opens the line below. SQL closes strings and
//! brackets (a `(` at the line's end opens an indented line inside it, with
//! the `)` below) and adds no terminator: where a statement ends is the
//! script's to say.
//!
//! A statement over several lines is read from where the tree says it
//! starts (the item of the nearest block, or of the nearest list that closes
//! after the caret's line): brackets it left open on earlier lines are
//! closed too, inline after the caret's code when the opener had more on its
//! line, else on a line of their own at the opener's indentation (after a
//! `,`, in Rust and TOML), and its head decides the terminator or the body.
//! Inside a string or a comment nothing is done.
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
/// `language`; `tree` is `text`'s (the statement's extent and Rust's lists
/// are read off it), `unit` one level of indentation. `None`: nothing to do
/// (the caret is inside a string or a comment).
pub fn complete_statement(
    language: Language,
    text: &str,
    tree: Option<&SyntaxTree>,
    caret: usize,
    unit: &str,
) -> Option<StatementEdit> {
    let caret = caret.min(text.len());
    if let Some(tree) = tree {
        if inside_string_or_comment(language, text, tree, caret) {
            return None;
        }
        if is_web(language) && inside_jsx(text, tree, caret) {
            let (start, line_end, _) = line_bounds(text, caret);
            let line = &text[start..line_end];
            let text = format!("\n{}", &line[..line.len() - line.trim_start().len()]);
            return Some(StatementEdit {
                range: line_end..line_end,
                caret: text.len(),
                text,
            });
        }
        if let Some(edit) = several_lines(language, text, tree, caret, unit) {
            return Some(edit);
        }
    }
    Some(complete_line(language, text, tree, caret, unit))
}

/// The line holding byte `at`: its start, the end of its text (before a
/// `\r`) and the end before its `\n`.
fn line_bounds(text: &str, at: usize) -> (usize, usize, usize) {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    let line_end = if text[start..end].ends_with('\r') {
        end - 1
    } else {
        end
    };
    (start, line_end, end)
}

/// Whether the caret is inside a string or a comment, where there is no
/// statement to finish: a closed string (or one from an earlier line), a
/// comment with no code before it on its line. A string the caret's line
/// leaves open is the line's to close, and a comment after code leaves the
/// code to finish.
fn inside_string_or_comment(
    language: Language,
    text: &str,
    tree: &SyntaxTree,
    caret: usize,
) -> bool {
    let (start, line_end, _) = line_bounds(text, caret);
    let from = caret.saturating_sub(1).max(start);
    let Some(mut node) = tree
        .tree()
        .root_node()
        .descendant_for_byte_range(from, caret)
    else {
        return false;
    };
    loop {
        let kind = node.kind();
        let (a, b) = (node.start_byte(), node.end_byte());
        // SQL's `/* */` comment is its grammar's `marginalia`.
        if kind.contains("comment") || kind == "marginalia" {
            let inside = a < caret && (caret < b || !text[a..b].trim_end().ends_with("*/"));
            let code_before = a >= start && !text[start..a].trim().is_empty();
            return inside && !code_before;
        }
        let string = match language {
            Language::Rust => matches!(
                kind,
                "string_literal" | "raw_string_literal" | "char_literal"
            ),
            Language::Json | Language::Toml => kind == "string",
            Language::JavaScript | Language::TypeScript | Language::Tsx => {
                matches!(kind, "string" | "template_string" | "regex")
            }
            Language::C | Language::Cpp => {
                matches!(
                    kind,
                    "string_literal" | "raw_string_literal" | "char_literal"
                )
            }
            Language::Sql => kind == "literal" && text[a..b].starts_with(['\'', '"']),
            Language::Markdown
            | Language::Html
            | Language::Css
            | Language::Scss
            | Language::Less
            | Language::Vue
            | Language::Svelte
            | Language::Astro => false,
        };
        if string {
            if !(a < caret && caret < b) {
                return false;
            }
            if a >= start {
                // Opened on this line and left open (or a TOML `"""`): the
                // line's logic closes it, or leaves it alone.
                let line = scan(&text[start..line_end], language);
                if line.quote.is_some() || line.multiline {
                    return false;
                }
            }
            return true;
        }
        match node.parent() {
            Some(parent) => node = parent,
            None => return false,
        }
    }
}

fn is_web(language: Language) -> bool {
    matches!(
        language,
        Language::JavaScript | Language::TypeScript | Language::Tsx
    )
}

/// Whether the caret's line is JSX's: its last code char is in an element
/// that starts on an earlier line, ends on a later one, or that the tree
/// could not close (a line of markup takes no `;`).
fn inside_jsx(text: &str, tree: &SyntaxTree, caret: usize) -> bool {
    let (start, line_end, _) = line_bounds(text, caret);
    let code = text[start..line_end].trim_end();
    let first = start + (code.len() - code.trim_start().len());
    let Some(last) = (start + code.len()).checked_sub(1).filter(|&l| l >= first) else {
        return false;
    };
    let Some(mut node) = tree
        .tree()
        .root_node()
        .descendant_for_byte_range(last, last + 1)
    else {
        return false;
    };
    loop {
        if node.kind().starts_with("jsx_")
            && (node.start_byte() < first
                || node.end_byte() > line_end
                || node.has_error()
                || node.parent().is_some_and(|p| p.is_error()))
        {
            return true;
        }
        match node.parent() {
            Some(parent) => node = parent,
            None => return false,
        }
    }
}

/// Rust's lists: their items end `,`.
const RUST_LISTS: &[&str] = &[
    "match_block",
    "field_declaration_list",
    "field_initializer_list",
    "enum_variant_list",
    "arguments",
    "array_expression",
    "tuple_expression",
    "parameters",
    "tuple_pattern",
    "struct_pattern",
    "use_list",
    "token_tree",
    "ordered_field_declaration_list",
];

/// Rust's blocks: their items end `;`.
const RUST_BLOCKS: &[&str] = &["block", "source_file", "declaration_list"];

/// The web languages' lists: their items end `,` (a type's `<…>` too, though
/// only a bracket's list holds a statement over several lines).
const WEB_LISTS: &[&str] = &[
    "arguments",
    "formal_parameters",
    "array",
    "object",
    "array_pattern",
    "object_pattern",
    "named_imports",
    "export_clause",
    "enum_body",
    "tuple_type",
    "type_arguments",
    "type_parameters",
];

/// The web languages' blocks: their items end `;` (an interface's members
/// and an object type's too). A `case`'s statements have no closer of
/// their own, so they count as the file's.
const WEB_BLOCKS: &[&str] = &[
    "statement_block",
    "class_body",
    "switch_body",
    "interface_body",
    "object_type",
];
const WEB_ROOTS: &[&str] = &["program", "switch_case", "switch_default"];

/// The nearest list or block around the line that starts at byte `first`
/// (only one around it counts, not one it starts), by its kind.
fn container_around(language: Language, tree: &SyntaxTree, first: usize) -> Option<&'static str> {
    let kinds: [&[&str]; 3] = match language {
        Language::Rust => [RUST_LISTS, RUST_BLOCKS, &[]],
        Language::JavaScript | Language::TypeScript | Language::Tsx => {
            [WEB_LISTS, WEB_BLOCKS, WEB_ROOTS]
        }
        Language::C
        | Language::Cpp
        | Language::Json
        | Language::Toml
        | Language::Markdown
        | Language::Html
        | Language::Css
        | Language::Scss
        | Language::Less
        | Language::Vue
        | Language::Svelte
        | Language::Astro
        | Language::Sql => return None,
    };
    let mut node = tree
        .tree()
        .root_node()
        .descendant_for_byte_range(first, first)?;
    loop {
        let kind = node.kind();
        let around = node.start_byte() < first || node.parent().is_none();
        if around && kinds.iter().any(|k| k.contains(&kind)) {
            return Some(kind);
        }
        node = node.parent()?;
    }
}

/// Where the statement the caret's line belongs to starts: the item of the
/// nearest block, or of the nearest list closing after the line (a list the
/// line's statement leaves open is part of it). `None` where the tree has no
/// such parent (its error recovery made the root an error).
fn statement_start(
    language: Language,
    tree: &SyntaxTree,
    first: usize,
    line_end: usize,
) -> Option<usize> {
    let mut node = tree
        .tree()
        .root_node()
        .descendant_for_byte_range(first, first)?;
    loop {
        let parent = node.parent()?;
        let kind = parent.kind();
        let (root, container) = match language {
            Language::Rust => (
                kind == "source_file",
                matches!(kind, "block" | "declaration_list") || RUST_LISTS.contains(&kind),
            ),
            Language::Json => (kind == "document", matches!(kind, "object" | "array")),
            Language::Toml => (
                matches!(kind, "document" | "table" | "table_array_element"),
                matches!(kind, "array" | "inline_table"),
            ),
            Language::JavaScript | Language::TypeScript | Language::Tsx => (
                WEB_ROOTS.contains(&kind),
                WEB_BLOCKS.contains(&kind) || WEB_LISTS.contains(&kind),
            ),
            Language::C
            | Language::Cpp
            | Language::Markdown
            | Language::Html
            | Language::Css
            | Language::Scss
            | Language::Less
            | Language::Vue
            | Language::Svelte
            | Language::Astro
            | Language::Sql => return None,
        };
        if root || (container && closes_after(parent, line_end)) {
            return Some(node.start_byte());
        }
        node = parent;
    }
}

/// Whether `node` ends with a real closer at or after byte `at`.
fn closes_after(node: tree_sitter::Node, at: usize) -> bool {
    let Some(last) = node.child(node.child_count().saturating_sub(1)) else {
        return false;
    };
    matches!(last.kind(), ")" | "]" | "}") && !last.is_missing() && last.start_byte() >= at
}

/// A statement that starts on an earlier line (`None`: the caret's line
/// alone decides, as for a single line).
fn several_lines(
    language: Language,
    text: &str,
    tree: &SyntaxTree,
    caret: usize,
    unit: &str,
) -> Option<StatementEdit> {
    let (start, line_end, end) = line_bounds(text, caret);
    let line = &text[start..line_end];
    let lead = line.len() - line.trim_start().len();
    let rest = line.trim_start();
    // A blank line, or one that closes something: the line's logic.
    if rest.is_empty() || rest.starts_with([')', ']', '}']) {
        return None;
    }
    let in_tree = statement_start(language, tree, start + lead, line_end)?;
    let mut item = in_tree;
    // The tree's recovery may join statements a missing closer left open: a
    // later line as far left as the statement's own, not a closer or a
    // method's dot, starts another.
    let mut item_lead = indent_of(text, item);
    let mut at = line_bounds(text, item).2 + 1;
    while at <= start && at < text.len() {
        let (from, to, next) = line_bounds(text, at);
        let l = &text[from..to];
        let rest = l.trim_start();
        let lead = l.len() - rest.len();
        if !rest.is_empty() && lead <= item_lead && !rest.starts_with([')', ']', '}', '.']) {
            item = from + lead;
            item_lead = lead;
        }
        at = next + 1;
    }
    if item >= start {
        return None;
    }
    // The brackets and strings from the statement's start to the line's end.
    let mut open = Vec::new();
    let mut from = item;
    let last = loop {
        let (_, to, next) = line_bounds(text, from);
        let s = scan_from(&text[from..to], language, open, from);
        if to >= line_end {
            break s;
        }
        if s.multiline || s.quote.is_some() {
            return None;
        }
        open = s.open;
        from = next + 1;
    };
    if last.multiline {
        return None;
    }
    let (inner, outer): (Vec<_>, Vec<_>) = last.open.iter().partition(|&&(_, at)| at >= start);
    let item_line = line_bounds(text, item);
    let item_indent = {
        let l = &text[item_line.0..item_line.1];
        &l[..l.len() - l.trim_start().len()]
    };
    let head = text[item..item_line.1].trim();
    let code = &line[..last.code_end];
    let tail = line[last.code_end..].trim_end();
    let range = start + last.code_end..line_end;
    if outer.is_empty() {
        // Nothing left open above: a block head over several lines takes its
        // body; anything else is the line's.
        let finished = !inner.is_empty()
            || last.quote.is_some()
            || ends_with_any(code.trim_end(), &[";", ",", "{", "}"]);
        if takes_body(language, Some(tree), item, head)
            && !finished
            && !text[item..line_end].contains('{')
        {
            let text = format!(" {{{tail}\n{item_indent}{unit}");
            let caret = text.len();
            return Some(StatementEdit {
                range,
                text: format!("{text}\n{item_indent}}}"),
                caret,
            });
        }
        return None;
    }
    // A block's brace is no list's: the tree lost the statement.
    if (language == Language::Rust || is_web(language))
        && outer.iter().any(|&&(open, at)| {
            let before = text[line_bounds(text, at).0..at].trim();
            open == '{'
                && (before.is_empty()
                    || takes_body(language, Some(tree), at, before)
                    || ends_with_any(before, &[")", "=>", "else"])
                    || (is_web(language) && matches!(last_word(before), "try" | "finally" | "do")))
        })
    {
        return None;
    }
    // A bracket closed further down: the line is inside it, the line's
    // logic. One that ends its line is closed by a closer at its line's
    // indentation; another as the tree says.
    let root = tree.tree().root_node();
    let closed_below = outer.iter().any(|&&(open, at)| {
        let (_, opener_end, _) = line_bounds(text, at);
        if text[at + 1..opener_end].trim().is_empty() {
            closer_below(text, end, indent_of(text, at), closer(open), item_lead)
        } else {
            root.descendant_for_byte_range(at, at + 1)
                .and_then(|n| n.parent())
                .is_some_and(|list| closes_after(list, line_end))
        }
    });
    if closed_below {
        return None;
    }
    // The caret line's own string and brackets first, then the earlier
    // lines' from the innermost out.
    let mut insert = String::new();
    if let Some(quote) = last.quote {
        insert.push_str(quote);
    }
    for &&(open, at) in inner.iter().rev() {
        if open == '{' && text[at + 1..].starts_with(' ') {
            insert.push(' ');
        }
        insert.push_str(closer(open));
    }
    let trailing_comma = matches!(language, Language::Rust | Language::Toml) || is_web(language);
    let mut tail_at = None;
    for &&(open, at) in outer.iter().rev() {
        let (opener_start, opener_end, _) = line_bounds(text, at);
        let after = text[at + 1..opener_end].trim_start();
        let ends_line = after.is_empty()
            || after.starts_with("//")
            || (language == Language::Toml && after.starts_with('#'));
        if ends_line {
            let before = format!("{}{insert}", code.trim_end());
            if trailing_comma && !before.ends_with([',', '(', '[', '{']) {
                insert.push(',');
            }
            tail_at.get_or_insert(insert.len());
            let opener_line = &text[opener_start..opener_end];
            let indent = &opener_line[..opener_line.len() - opener_line.trim_start().len()];
            insert.push('\n');
            insert.push_str(indent);
            insert.push_str(closer(open));
        } else {
            if open == '{' && text[at + 1..].starts_with(' ') {
                insert.push(' ');
            }
            insert.push_str(closer(open));
        }
    }
    // The comment after the caret's code stays on its line.
    let tail_len = if tail_at.is_some() { tail.len() } else { 0 };
    match language {
        Language::Rust | Language::JavaScript | Language::TypeScript | Language::Tsx => {
            if takes_body(language, Some(tree), item, head) {
                insert.push_str(&format!(" {{\n{item_indent}{unit}"));
                let caret = insert.len() + tail_len;
                insert.push_str(&format!("\n{item_indent}}}"));
                let text = with_tail(insert, tail, tail_at);
                return Some(StatementEdit { range, text, caret });
            }
            // The tree's statement says where it sits (a list or a block).
            insert.push(if list_item(language, Some(tree), in_tree) {
                ','
            } else {
                ';'
            });
        }
        Language::Json => {
            let next = next_code_line(&text[end..]);
            if next.is_some_and(|(_, rest)| !rest.starts_with(['}', ']'])) {
                insert.push(',');
            }
        }
        Language::C
        | Language::Cpp
        | Language::Toml
        | Language::Markdown
        | Language::Html
        | Language::Css
        | Language::Scss
        | Language::Less
        | Language::Vue
        | Language::Svelte
        | Language::Astro
        | Language::Sql => {}
    }
    let caret = insert.len() + tail_len;
    Some(StatementEdit {
        range,
        text: with_tail(insert, tail, tail_at),
        caret,
    })
}

/// The indentation's length of the line holding byte `at`.
fn indent_of(text: &str, at: usize) -> usize {
    let (from, to, _) = line_bounds(text, at);
    let l = &text[from..to];
    l.len() - l.trim_start().len()
}

/// Whether a line after byte `from` starts with `close` at indentation
/// `lead`, before one as far left as `stop` that starts something else.
fn closer_below(text: &str, from: usize, lead: usize, close: &str, stop: usize) -> bool {
    for l in text[from..].split('\n').skip(1) {
        let rest = l.trim();
        if rest.is_empty() {
            continue;
        }
        let at = l.len() - l.trim_start().len();
        if at == lead && rest.starts_with(close) {
            return true;
        }
        if at < lead || (at <= stop && !rest.starts_with([')', ']', '}'])) {
            return false;
        }
    }
    false
}

/// `insert` with the line's trailing comment kept on the caret's line: at
/// `at` (before the first closer moved to a line of its own), else after.
fn with_tail(insert: String, tail: &str, at: Option<usize>) -> String {
    if tail.is_empty() {
        return insert;
    }
    match at {
        Some(at) => format!("{}{tail}{}", &insert[..at], &insert[at..]),
        None => format!("{insert}{tail}"),
    }
}

/// The single-line form: the caret's line alone, with the tree's lists.
fn complete_line(
    language: Language,
    text: &str,
    tree: Option<&SyntaxTree>,
    caret: usize,
    unit: &str,
) -> StatementEdit {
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
        Language::Rust | Language::JavaScript | Language::TypeScript | Language::Tsx => {
            let first = start + indent.len();
            if takes_body(language, tree, first, &finished)
                && !ends_with_any(&finished, &[";", "}", "{"])
            {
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
            let complete = match (language, insert.is_empty()) {
                (Language::Rust, true) => rust_complete(&finished),
                (Language::Rust, false) => finished.starts_with('#'),
                (_, true) => web_complete(&finished),
                (_, false) => finished.starts_with('@'),
            };
            if !complete {
                insert.push(if list_item(language, tree, first) {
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
        Language::C
        | Language::Cpp
        | Language::Toml
        | Language::Markdown
        | Language::Html
        | Language::Css
        | Language::Scss
        | Language::Less
        | Language::Vue
        | Language::Svelte
        | Language::Astro
        | Language::Sql => {}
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
/// value, SQL's `(` (a table's columns, a function's arguments).
fn is_block_opener(language: Language, open: char, code: &str) -> bool {
    match language {
        Language::Rust
        | Language::C
        | Language::Cpp
        | Language::JavaScript
        | Language::TypeScript
        | Language::Tsx => open == '{',
        Language::Json => open == '{' || open == '[',
        Language::Toml => code.contains('='),
        Language::Sql => open == '(',
        Language::Markdown
        | Language::Html
        | Language::Css
        | Language::Scss
        | Language::Less
        | Language::Vue
        | Language::Svelte
        | Language::Astro => false,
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

/// Whether the line starting at byte `first` is an item of a list (a match
/// arm, a field, an argument, an element, an object's member): the nearest
/// enclosing list or block decides.
fn list_item(language: Language, tree: Option<&SyntaxTree>, first: usize) -> bool {
    tree.and_then(|tree| container_around(language, tree, first))
        .is_some_and(|kind| RUST_LISTS.contains(&kind) || WEB_LISTS.contains(&kind))
}

/// Whether `code`, a statement's head starting at byte `first`, takes a
/// block body.
fn takes_body(language: Language, tree: Option<&SyntaxTree>, first: usize, code: &str) -> bool {
    match language {
        Language::Rust => is_rust_head(code),
        Language::JavaScript | Language::TypeScript | Language::Tsx => {
            let in_class =
                tree.and_then(|t| container_around(language, t, first)) == Some("class_body");
            is_web_head(code, in_class)
        }
        Language::C
        | Language::Cpp
        | Language::Json
        | Language::Toml
        | Language::Markdown
        | Language::Html
        | Language::Css
        | Language::Scss
        | Language::Less
        | Language::Vue
        | Language::Svelte
        | Language::Astro
        | Language::Sql => false,
    }
}

/// The web languages' block heads: a line starting with one of these (after
/// a `}` and the qualifiers) takes a body, unless a statement already
/// follows its condition (`if (a) b()`); in a class body a method's head (a
/// `(` before any `=`) does too. Nothing abstract or declared does.
fn is_web_head(code: &str, in_class: bool) -> bool {
    let closed = code.starts_with('}');
    let mut code = code.trim_start_matches('}').trim_start();
    let mut bodiless = false;
    loop {
        let word = first_word(code);
        match word {
            "export" | "default" | "async" | "static" | "public" | "private" | "protected"
            | "override" | "readonly" | "get" | "set" => {}
            "declare" | "abstract" => bodiless = true,
            _ => break,
        }
        code = code[word.len()..].trim_start();
    }
    let word = first_word(code);
    let rest = code[word.len()..].trim_start();
    match word {
        // A do-while's `} while (x)` ends `;`.
        "while" if closed => false,
        "if" | "for" | "while" | "switch" | "catch" => {
            let rest = rest.strip_prefix("await").map_or(rest, str::trim_start);
            after_parens(rest).is_none_or(|after| after.trim().is_empty())
        }
        "else" => rest.is_empty() || is_web_head(rest, false),
        "do" | "try" | "finally" => rest.is_empty(),
        "function" | "class" | "interface" | "enum" | "namespace" => !bodiless,
        _ if !in_class || bodiless => false,
        _ => match (code.find('('), code.find('=')) {
            (Some(paren), Some(eq)) => paren < eq,
            (Some(_), None) => true,
            _ => false,
        },
    }
}

/// The leading word of `code` (empty when it starts with another char).
fn first_word(code: &str) -> &str {
    let end = code
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .unwrap_or(code.len());
    &code[..end]
}

/// What follows the parenthesised group `code` starts with (`None`: it does
/// not start with one, or the group is not closed on the line).
fn after_parens(code: &str) -> Option<&str> {
    if !code.starts_with('(') {
        return None;
    }
    let mut depth = 0usize;
    for (i, c) in code.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&code[i + 1..]);
                }
            }
            _ => {}
        }
    }
    None
}

/// A web line that needs no terminator: one ending a statement, a block or
/// a list item, a decorator, or one that goes on below (an operator, an
/// arrow).
fn web_complete(code: &str) -> bool {
    if code.starts_with('@') {
        return true;
    }
    if ends_with_any(code, &["++", "--"]) {
        return false;
    }
    ends_with_any(
        code,
        &[
            ";", ",", "}", "{", "=", "=>", "+", "-", "*", "/", "%", "&", "|", ".", ":", "^", "?",
        ],
    )
}

/// The last word of `code`.
fn last_word(code: &str) -> &str {
    code.rsplit(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .next()
        .unwrap_or("")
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
    scan_from(line, language, Vec::new(), 0)
}

/// [`scan`] with brackets still open from earlier lines, the line starting
/// at byte `base` (the offsets are `base`'s).
fn scan_from(line: &str, language: Language, open: Vec<(char, usize)>, base: usize) -> Scan {
    let bytes = line.as_bytes();
    let mut out = Scan {
        open,
        ..Scan::default()
    };
    let mut code_end = line.len();
    let mut i = 0;
    let mut prev_ident = false;
    while i < bytes.len() {
        let b = bytes[i];
        let rest = &line[i..];
        let comment = match language {
            Language::Rust
            | Language::Json
            | Language::JavaScript
            | Language::TypeScript
            | Language::Tsx
            | Language::C
            | Language::Cpp => rest.starts_with("//"),
            Language::Toml => b == b'#',
            Language::Sql => rest.starts_with("--"),
            Language::Markdown
            | Language::Html
            | Language::Css
            | Language::Scss
            | Language::Less
            | Language::Vue
            | Language::Svelte
            | Language::Astro => false,
        };
        if comment {
            code_end = i;
            break;
        }
        if (matches!(
            language,
            Language::Rust | Language::C | Language::Cpp | Language::Sql
        ) || is_web(language))
            && rest.starts_with("/*")
        {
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
        // C++'s raw string runs to its own closer, whatever quotes it
        // holds, and over lines: one left open is nothing to close.
        if language == Language::Cpp && b == b'"' {
            if let Some(close) = cpp_raw_closer(line, i) {
                match rest[1..].find(&close) {
                    Some(e) => {
                        i += 1 + e + close.len();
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
        }
        // A `'` between the digits of a number (C++14's and C23's digit
        // separator, `1'000`) is no quote.
        if matches!(language, Language::C | Language::Cpp)
            && b == b'\''
            && digit_separator(bytes, i)
        {
            i += 1;
            continue;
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
            // SQL doubles a quote inside a string (`'it''s'`): two strings
            // here, which open and close alike.
            (Language::Toml | Language::Sql, b'\'') => Some((1, "'", false)),
            (
                Language::C
                | Language::Cpp
                | Language::JavaScript
                | Language::TypeScript
                | Language::Tsx,
                b'\'',
            ) => Some((1, "'", true)),
            (Language::JavaScript | Language::TypeScript | Language::Tsx, b'`') => {
                Some((1, "`", true))
            }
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
            b'(' | b'[' | b'{' => out.open.push((b as char, base + i)),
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

/// The closer of the C++ raw string whose opening quote is at byte `quote`
/// of `line` (`R"delim(` ends at `)delim"`), `None` when the quote opens
/// an ordinary string: `R` stands right before it, alone or after an
/// encoding prefix (`u8`, `u`, `U`, `L`), and is no identifier's end.
fn cpp_raw_closer(line: &str, quote: usize) -> Option<String> {
    let bytes = line.as_bytes();
    let word = bytes[..quote]
        .iter()
        .rev()
        .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
        .count();
    if !matches!(&line[quote - word..quote], "R" | "u8R" | "uR" | "UR" | "LR") {
        return None;
    }
    let after = &line[quote + 1..];
    let delimiter = &after[..after.find('(')?];
    let plain = |c: char| !c.is_whitespace() && !matches!(c, ')' | '\\' | '"');
    (delimiter.len() <= 16 && delimiter.chars().all(plain)).then(|| format!("){delimiter}\""))
}

/// Whether the `'` at `at` separates digits of a number: a digit (a hex
/// one too) on both sides, in a word that starts with a digit (`1'000`,
/// `0xFF'FF`; `u8'a'` and `L'a'` start with a letter).
fn digit_separator(bytes: &[u8], at: usize) -> bool {
    let part = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'\'');
    let before = bytes[..at].iter().rev().take_while(|b| part(b)).count();
    before > 0
        && bytes[at - before].is_ascii_digit()
        && bytes[at - 1].is_ascii_hexdigit()
        && bytes.get(at + 1).is_some_and(u8::is_ascii_hexdigit)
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
        let edit =
            complete_statement(language, &text, tree.as_ref(), caret, "    ").expect("an edit");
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
    fn c_and_cpp_close_strings_and_brackets_but_no_number_or_raw_string() {
        let (c, cpp) = (Language::C, Language::Cpp);
        for (language, text, done) in [
            // Ordinary strings, characters and brackets, as before.
            (c, "    puts(\"hi|\n", "    puts(\"hi\")|\n"),
            (cpp, "    puts(\"hi|\n", "    puts(\"hi\")|\n"),
            (c, "    char q = 'x|\n", "    char q = 'x'|\n"),
            (
                cpp,
                "    f(')', L'a', u8'b'|\n",
                "    f(')', L'a', u8'b')|\n",
            ),
            (
                c,
                "    f(\"a\\\"b\", '\\''|\n",
                "    f(\"a\\\"b\", '\\'')|\n",
            ),
            (cpp, "    int v[] = {1, 2|\n", "    int v[] = {1, 2}|\n"),
            // A digit separator is no quote.
            (cpp, "    foo(1'000|\n", "    foo(1'000)|\n"),
            (
                c,
                "    foo(0xFF'FF, 1'000'000|\n",
                "    foo(0xFF'FF, 1'000'000)|\n",
            ),
            (cpp, "    g(1'0, 'a|\n", "    g(1'0, 'a')|\n"),
            // A raw string keeps its quotes and brackets to itself.
            (cpp, "    f(R\"(a\"b)\"|\n", "    f(R\"(a\"b)\")|\n"),
            (
                cpp,
                "    f(u8R\"x(a)\"(b)x\"|\n",
                "    f(u8R\"x(a)\"(b)x\")|\n",
            ),
            (cpp, "    f(LR\"(()\", \"s|\n", "    f(LR\"(()\", \"s\")|\n"),
            // An identifier that ends in R opens an ordinary string.
            (cpp, "    f(VAR\"(a|\n", "    f(VAR\"(a\")|\n"),
        ] {
            assert_eq!(run(language, text), done, "{language:?} {text}");
        }
        // Nothing is added to a finished line with either of them, nor to
        // a raw string left open (it may go on over lines).
        for (language, line) in [
            (cpp, "    auto n = 1'000;"),
            (c, "    long n = 0x1'F;"),
            (cpp, "    auto s = R\"(a\"b)\";"),
            (cpp, "    auto s = UR\"d(a)\" )d\";"),
            (cpp, "    auto s = R\"(a\"b"),
        ] {
            let done = run(language, &format!("{line}|\n"));
            assert_eq!(done.replace('|', "").trim_end(), line, "{language:?}");
        }
    }

    #[cfg(feature = "sql")]
    #[test]
    fn sql_closes_strings_and_brackets_and_adds_no_terminator() {
        let sql = |text: &str| run(Language::Sql, text);
        // A complete line: the line below.
        assert_eq!(sql("SELECT 1|\n"), "SELECT 1\n|\n");
        // A string and a bracket left open are closed.
        assert_eq!(
            sql("SELECT count(name, 'it''s|\n"),
            "SELECT count(name, 'it''s')|\n"
        );
        // A `(` at the line's end opens a line inside it.
        assert_eq!(sql("CREATE TABLE t (|\n"), "CREATE TABLE t (\n    |\n)\n");
        // Comments are no code: a quote or bracket in one is left alone.
        assert_eq!(sql("SELECT 1 -- it's (|\n"), "SELECT 1 -- it's (\n|\n");
        assert_eq!(sql("SELECT 1 /* ( */ + (2|\n"), "SELECT 1 /* ( */ + (2)|\n");
        // Inside a string or a comment nothing is done.
        let text = "SELECT 'a b'\n-- note\n";
        for at in [text.find("a b").unwrap() + 1, text.find("note").unwrap()] {
            let tree = SyntaxTree::parse(Language::Sql, text);
            assert_eq!(
                complete_statement(Language::Sql, text, tree.as_ref(), at, "    "),
                None
            );
        }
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

    /// `text` with a `|` per caret, each completed on the text before any
    /// (as the editor plans them), applied from the last; `None`'s carets
    /// stay where they were.
    fn run_all(language: Language, text: &str) -> String {
        run_with(language, text, "    ")
    }

    /// [`run_all`] with `unit` as one level of indentation.
    fn run_with(language: Language, text: &str, unit: &str) -> String {
        let mut carets = Vec::new();
        let mut plain = String::new();
        for (i, part) in text.split('|').enumerate() {
            if i > 0 {
                carets.push(plain.len());
            }
            plain.push_str(part);
        }
        let tree = SyntaxTree::parse(language, &plain);
        let mut edits: Vec<(Range<usize>, String)> = carets
            .iter()
            .map(
                |&at| match complete_statement(language, &plain, tree.as_ref(), at, unit) {
                    Some(e) => (
                        e.range,
                        format!("{}|{}", &e.text[..e.caret], &e.text[e.caret..]),
                    ),
                    None => (at..at, "|".to_string()),
                },
            )
            .collect();
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        let mut out = plain;
        for (range, text) in edits {
            out.replace_range(range, &text);
        }
        out
    }

    fn rust_all(text: &str) -> String {
        run_all(Language::Rust, text)
    }

    /// `fn main() { … }` round `body` (its lines indented four).
    fn in_main(body: &str) -> String {
        format!("fn main() {{\n{body}}}\n")
    }

    #[test]
    fn a_statement_over_several_lines_is_read_whole() {
        // A call whose arguments run over lines: its `(` closed, then `;`.
        assert_eq!(
            rust_all(&in_main("    foo(1,\n        2|\n")),
            in_main("    foo(1,\n        2);|\n")
        );
        // A `let` with a multi-line initialiser, its `(` ending its line:
        // the closer on a line of its own, after a `,`.
        assert_eq!(
            rust_all(&in_main(
                "    let x = foo(\n        1,\n        2|\n    let y = 3;\n"
            )),
            in_main("    let x = foo(\n        1,\n        2,\n    );|\n    let y = 3;\n")
        );
        assert_eq!(
            rust_all(&in_main("    let v = vec![\n        1,\n        2|\n")),
            in_main("    let v = vec![\n        1,\n        2,\n    ];|\n")
        );
        // A method chain.
        assert_eq!(
            rust_all(&in_main("    let x = a\n        .b()\n        .c()|\n")),
            in_main("    let x = a\n        .b()\n        .c();|\n")
        );
        // A struct literal.
        assert_eq!(
            rust_all(&in_main(
                "    let s = S {\n        a: 1,\n        b: 2|\n    let t = 3;\n"
            )),
            in_main("    let s = S {\n        a: 1,\n        b: 2,\n    };|\n    let t = 3;\n")
        );
        // A match arm takes the `,`.
        assert_eq!(
            rust_all(&in_main(
                "    match x {\n        Some(y) => y,\n        None => foo(1,\n            2|\n    }\n"
            )),
            in_main(
                "    match x {\n        Some(y) => y,\n        None => foo(1,\n            2),|\n    }\n"
            )
        );
        // A block head over two lines takes its body at its own indentation.
        assert_eq!(
            rust_all(&in_main("    if a &&\n        b|\n")),
            in_main("    if a &&\n        b {\n        |\n    }\n")
        );
        // A comment after the code stays on the caret's line.
        assert_eq!(
            rust_all(&in_main("    let v = vec![\n        1 // one|\n")),
            in_main("    let v = vec![\n        1, // one\n    ];|\n")
        );
    }

    #[test]
    fn what_is_closed_below_or_above_stays() {
        // An unclosed block several lines up: the statement is the line's.
        assert_eq!(
            rust_all("fn main() {\n    if x {\n        g();\n        h()|\n"),
            "fn main() {\n    if x {\n        g();\n        h();|\n"
        );
        // A list closed below at its opener's indentation: an item of it.
        assert_eq!(
            rust_all(&in_main("    g(\n        h(1|\n    );\n")),
            in_main("    g(\n        h(1),|\n    );\n")
        );
    }

    #[test]
    fn several_carets_finish_their_own_statements() {
        assert_eq!(
            rust_all(&in_main("    foo(1,\n        2|\n    bar(3,\n        4|\n")),
            in_main("    foo(1,\n        2);|\n    bar(3,\n        4);|\n")
        );
        assert_eq!(
            rust_all(&in_main(
                "    let x = a\n        .b()|\n    let v = vec![\n        1|\n"
            )),
            in_main("    let x = a\n        .b();|\n    let v = vec![\n        1,\n    ];|\n")
        );
    }

    #[test]
    fn json_and_toml_over_several_lines() {
        let json = |t: &str| run_all(Language::Json, t);
        assert_eq!(
            json("{\n  \"a\": [\n    1,\n    2|\n  \"b\": 1\n}\n"),
            "{\n  \"a\": [\n    1,\n    2\n  ],|\n  \"b\": 1\n}\n"
        );
        let toml = |t: &str| run_all(Language::Toml, t);
        assert_eq!(
            toml("a = [\n  1,\n  2|\nb = 1\n"),
            "a = [\n  1,\n  2,\n]|\nb = 1\n"
        );
    }

    #[test]
    fn nothing_inside_a_string_or_a_comment() {
        for t in [
            in_main("    let s = \"one\n    two|\n    three\";\n"),
            in_main("    /* a\n    foo(1|\n    */\n"),
            in_main("    // foo(1|\n"),
            in_main("    let s = \"ab|c\";\n"),
            in_main("    let c = '|x';\n"),
        ] {
            assert_eq!(rust_all(&t), t);
        }
        for t in ["{\n  \"a\": \"x|y\"\n}\n", "{\n  // a(|\n}\n"] {
            assert_eq!(run_all(Language::Json, t), t);
        }
        for t in ["a = \"x|y\"\n", "# [c|\n", "s = \"\"\"\none(|\n\"\"\"\n"] {
            assert_eq!(run_all(Language::Toml, t), t);
        }
        // The string the line leaves open is still closed; a comment after
        // code still lets the code be finished.
        assert_eq!(rust("    let s = \"ab|\n"), "    let s = \"ab\";|\n");
        assert_eq!(rust("    let x = 1 // on|e\n"), "    let x = 1;| // one\n");
    }

    /// The web tests are written with a two-space unit.
    fn js(text: &str) -> String {
        run_with(Language::JavaScript, text, "  ")
    }

    fn ts(text: &str) -> String {
        run_with(Language::TypeScript, text, "  ")
    }

    fn tsx(text: &str) -> String {
        run_with(Language::Tsx, text, "  ")
    }

    #[test]
    fn web_statements_take_a_semicolon() {
        assert_eq!(
            js("function f() {\n  const x = 1|\n}\n"),
            "function f() {\n  const x = 1;|\n}\n"
        );
        assert_eq!(js("fo|o(1)\n"), "foo(1);|\n");
        assert_eq!(js("let x = 1 // one|\n"), "let x = 1;| // one\n");
        assert_eq!(js("i++|\n"), "i++;|\n");
        assert_eq!(js("return|\n"), "return;|\n");
        assert_eq!(js("import a from \"a\"|\n"), "import a from \"a\";|\n");
        for l in [Language::TypeScript, Language::Tsx] {
            assert_eq!(
                run_with(l, "let a: Array<string>|\n", "  "),
                "let a: Array<string>;|\n"
            );
        }
    }

    #[test]
    fn web_brackets_and_strings_are_closed() {
        assert_eq!(js("foo(bar(1, 'x|\n"), "foo(bar(1, 'x'));|\n");
        assert_eq!(js("const s = `a ${b}|\n"), "const s = `a ${b}`;|\n");
        assert_eq!(js("const v = [1, 2|\n"), "const v = [1, 2];|\n");
        assert_eq!(js("const o = { a: 1|\n"), "const o = { a: 1 };|\n");
        assert_eq!(js("f(\")\", ')'|\n"), "f(\")\", ')');|\n");
        assert_eq!(js("f(/* ( */ 1|\n"), "f(/* ( */ 1);|\n");
    }

    #[test]
    fn web_block_heads_get_a_body() {
        let body = |head: &str| js(&format!("function f() {{\n  {head}|\n}}\n"));
        for (head, done) in [
            ("if (x > 1", "if (x > 1)"),
            ("} else if (y", "} else if (y)"),
            ("} else", "} else"),
            ("for (let i = 0; i < n; i++", "for (let i = 0; i < n; i++)"),
            ("for await (const x of xs", "for await (const x of xs)"),
            ("while (it.next(", "while (it.next())"),
            ("switch (x", "switch (x)"),
            ("try", "try"),
            ("} catch (e", "} catch (e)"),
            ("} finally", "} finally"),
            ("do", "do"),
        ] {
            assert_eq!(
                body(head),
                format!("function f() {{\n  {done} {{\n    |\n  }}\n}}\n"),
                "{head}"
            );
        }
        assert_eq!(
            js("export async function g(a, b|\n"),
            "export async function g(a, b) {\n  |\n}\n"
        );
        assert_eq!(js("class A extends B|\n"), "class A extends B {\n  |\n}\n");
        assert_eq!(
            ts("export interface Shape|\n"),
            "export interface Shape {\n  |\n}\n"
        );
        assert_eq!(ts("enum E|\n"), "enum E {\n  |\n}\n");
        // A method in a class body; a field is a statement.
        assert_eq!(
            js("class A {\n  foo(a|\n}\n"),
            "class A {\n  foo(a) {\n    |\n  }\n}\n"
        );
        assert_eq!(
            ts("class A {\n  private x: number = f(1|\n}\n"),
            "class A {\n  private x: number = f(1);|\n}\n"
        );
        // A body that is there already, a do-while's end, a declaration.
        assert_eq!(js("if (a) b()|\n"), "if (a) b();|\n");
        assert_eq!(js("} while (x|\n"), "} while (x);|\n");
        assert_eq!(
            ts("declare function g(a: string|\n"),
            "declare function g(a: string);|\n"
        );
        assert_eq!(
            ts("abstract class A {\n  abstract area(): number|\n}\n"),
            "abstract class A {\n  abstract area(): number;|\n}\n"
        );
    }

    #[test]
    fn web_lines_open_blocks_and_lines_below() {
        assert_eq!(js("function f() {|\n"), "function f() {\n  |\n}\n");
        assert_eq!(js("if (x) {|\n}\n"), "if (x) {\n  |\n}\n");
        assert_eq!(js("let x = 1;|\n"), "let x = 1;\n|\n");
        assert_eq!(js("  }|\n"), "  }\n  |\n");
        assert_eq!(js("const f = (a) =>|\n"), "const f = (a) =>\n|\n");
        assert_eq!(js("let x = a +|\n"), "let x = a +\n|\n");
        assert_eq!(js("@decorator()|\n"), "@decorator()\n|\n");
        assert_eq!(
            js("switch (x) {\n  case 1:|\n}\n"),
            "switch (x) {\n  case 1:\n  |\n}\n"
        );
    }

    #[test]
    fn web_list_items_take_a_comma() {
        assert_eq!(
            js("const o = {\n  a: 1|\n  b: 2,\n};\n"),
            "const o = {\n  a: 1,|\n  b: 2,\n};\n"
        );
        assert_eq!(js("f(\n  g(1|\n);\n"), "f(\n  g(1),|\n);\n");
        assert_eq!(
            ts("enum E {\n  A|\n  B,\n}\n"),
            "enum E {\n  A,|\n  B,\n}\n"
        );
        // An interface's members end `;`.
        assert_eq!(
            ts("interface I {\n  a: string|\n}\n"),
            "interface I {\n  a: string;|\n}\n"
        );
        assert_eq!(
            js("import {\n  a|\n} from \"m\";\n"),
            "import {\n  a,|\n} from \"m\";\n"
        );
    }

    #[test]
    fn a_web_statement_over_several_lines_is_read_whole() {
        assert_eq!(js("foo(1,\n  2|\n"), "foo(1,\n  2);|\n");
        assert_eq!(
            js("const x = foo(\n  1,\n  2|\nconst y = 3;\n"),
            "const x = foo(\n  1,\n  2,\n);|\nconst y = 3;\n"
        );
        assert_eq!(
            js("const o = {\n  a: 1,\n  b: 2|\n"),
            "const o = {\n  a: 1,\n  b: 2,\n};|\n"
        );
        assert_eq!(
            js("const x = a\n  .b()\n  .c()|\n"),
            "const x = a\n  .b()\n  .c();|\n"
        );
        assert_eq!(
            js("function f() {\n  if (a &&\n    b|\n}\n"),
            "function f() {\n  if (a &&\n    b) {\n    |\n  }\n}\n"
        );
        // A block left open above: the line's.
        assert_eq!(
            js("function f() {\n  if (x) {\n    g();\n    h()|\n"),
            "function f() {\n  if (x) {\n    g();\n    h();|\n"
        );
        // A `case`'s statement.
        assert_eq!(
            js("switch (x) {\n  case 1:\n    foo(1,\n      2|\n}\n"),
            "switch (x) {\n  case 1:\n    foo(1,\n      2);|\n}\n"
        );
    }

    #[test]
    fn jsx_lines_and_web_strings_are_left_alone() {
        let jsx = "function f() {\n  return (\n    <div>\n      <p>Don't|\n    </div>\n  );\n}\n";
        assert_eq!(js(jsx), jsx.replace("Don't|\n", "Don't\n      |\n"));
        let t = "function f() {\n  return <div>|\n}\n";
        assert_eq!(tsx(t), t.replace("<div>|\n", "<div>\n  |\n"));
        // A complete element on its line is a value like another.
        assert_eq!(tsx("const a = <div />|\n"), "const a = <div />;|\n");
        for t in [
            "const s = 'ab|c';\n",
            "const s = `one\ntw|o`;\n",
            "/* a\nfoo(1|\n*/\n",
            "// foo(1|\n",
        ] {
            assert_eq!(js(t), t);
        }
    }
}
