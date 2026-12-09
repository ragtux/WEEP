//! Vim's text objects (`iw`, `a(`, `it`, `ip`...) as the char range they
//! take around a caret, and whether they go by whole rows.

use crate::motion::*;
use std::ops::Range;
use weep_text::Buffer;

/// A text object's range; `linewise` for whole rows (`ip`, and `i{` whose
/// braces stand on rows of their own).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub linewise: bool,
}

fn chars(range: Range<usize>) -> Option<Span> {
    Some(Span {
        range,
        linewise: false,
    })
}

/// The object `name` (`w`, `W`, `s`, `p`, a bracket, a quote, `t`) around
/// `at`, `inner` for `i`, the `count`th enclosing for brackets and tags.
pub fn object(b: &Buffer, at: usize, name: char, inner: bool, count: usize) -> Option<Span> {
    let count = count.max(1);
    match name {
        'w' | 'W' => word(b, at, name == 'W', inner, count),
        's' => sentence(b, at, inner),
        'p' => paragraph(b, at, inner, count),
        '(' | ')' | 'b' => bracket(b, at, '(', ')', inner, count),
        '[' | ']' => bracket(b, at, '[', ']', inner, count),
        '{' | '}' | 'B' => bracket(b, at, '{', '}', inner, count),
        '<' | '>' => bracket(b, at, '<', '>', inner, count),
        '"' | '\'' | '`' => quote(b, at, name, inner),
        't' => tag(b, at, inner, count),
        _ => None,
    }
}

/// `iw`, `aw`: runs of one class on the caret's row.
fn word(b: &Buffer, at: usize, big: bool, inner: bool, count: usize) -> Option<Span> {
    let row = row_of(b, at);
    let start = line_start(b, row);
    let end = line_end(b, row);
    if start == end {
        return chars(start..start);
    }
    let class_at = |p: usize| class(ch(b, p), big);
    let run_end = |p: usize| {
        let c = class_at(p);
        let mut q = p;
        while q < end && class_at(q) == c {
            q += 1;
        }
        q
    };
    let mut from = at.min(end - 1);
    while from > start && class_at(from - 1) == class_at(at.min(end - 1)) {
        from -= 1;
    }
    let mut to = from;
    let mut leading_white = false;
    for i in 0..count {
        if to >= end {
            break;
        }
        let on_white = class_at(to) == 0;
        to = run_end(to);
        if !inner {
            if on_white {
                // White first: it and the word after it.
                if to < end {
                    to = run_end(to);
                }
            } else if to < end && class_at(to) == 0 {
                to = run_end(to);
            } else if i == 0 {
                leading_white = true;
            }
        }
    }
    if leading_white {
        // No white after the word: take the white before it instead.
        while from > start && class_at(from - 1) == 0 {
            from -= 1;
        }
    }
    chars(from..to)
}

/// `is`, `as`.
fn sentence(b: &Buffer, at: usize, inner: bool) -> Option<Span> {
    let len = b.len_chars();
    let start = if sentence_starts_at(b, at) {
        at
    } else {
        sentence_backward(b, at)
    };
    let mut next = start + 1;
    while next < len && !sentence_starts_at(b, next) {
        next += 1;
    }
    let mut end = next;
    if inner {
        while end > start && ch(b, end - 1).is_whitespace() {
            end -= 1;
        }
    }
    chars(start..end)
}

/// `ip`, `ap`: rows alike in being blank or not, with the blank rows after
/// them for `ap` (before, when none follow).
fn paragraph(b: &Buffer, at: usize, inner: bool, count: usize) -> Option<Span> {
    let last = last_row(b);
    let row = row_of(b, at).min(last);
    let blank = row_is_blank(b, row);
    let mut first = row;
    while first > 0 && row_is_blank(b, first - 1) == blank {
        first -= 1;
    }
    let extend = |end: &mut usize, kind: bool| {
        while *end < last && row_is_blank(b, *end + 1) == kind {
            *end += 1;
        }
    };
    let mut end = row;
    extend(&mut end, blank);
    let wanted = if inner { count } else { 2 * count };
    let mut runs = 1;
    let mut blank_after = false;
    while runs < wanted && end < last {
        end += 1;
        let kind = row_is_blank(b, end);
        blank_after |= kind;
        extend(&mut end, kind);
        runs += 1;
    }
    if !inner && !blank && !blank_after {
        while first > 0 && row_is_blank(b, first - 1) {
            first -= 1;
        }
    }
    Some(Span {
        range: line_start(b, first)..line_with_break(b, end).end,
        linewise: true,
    })
}

/// `i(`, `a(` and their kin: the `count`th pair enclosing `at` (a bracket
/// under the caret is its own pair).
fn bracket(
    b: &Buffer,
    at: usize,
    open: char,
    close: char,
    inner: bool,
    count: usize,
) -> Option<Span> {
    let c = ch(b, at);
    let mut from = if c == open {
        Some(at)
    } else {
        scan_unmatched(b, at, open, close, false)
    };
    for _ in 1..count {
        from = scan_unmatched(b, from?, open, close, false);
    }
    let from = from?;
    let to = scan_unmatched(b, from + 1, open, close, true)?;
    if !inner {
        return chars(from..to + 1);
    }
    let mut start = from + 1;
    let mut end = to;
    // A block whose braces close their rows: its inner rows, whole.
    if ch(b, start) == '\n' {
        let close_row = row_of(b, to);
        let close_start = line_start(b, close_row);
        if (close_start..to).all(|p| is_blank_char(ch(b, p))) && close_row > row_of(b, from) + 1 {
            start += 1;
            end = close_start;
            return Some(Span {
                range: start..end,
                linewise: true,
            });
        }
        start += 1;
    }
    if start > end {
        start = end;
    }
    chars(start..end)
}

/// `i"`, `a"`: the quoted text on the caret's row.
fn quote(b: &Buffer, at: usize, q: char, inner: bool) -> Option<Span> {
    let row = row_of(b, at);
    let start = line_start(b, row);
    let line: Vec<char> = b.line(row).chars().collect();
    let col = at - start;
    let quotes: Vec<usize> = (0..line.len())
        .filter(|&i| line[i] == q && (i == 0 || line[i - 1] != '\\'))
        .collect();
    // The pair holding the caret, a quote under it counted by its place.
    let mut pair = None;
    for p in quotes.chunks(2) {
        if p.len() == 2 && p[0] <= col && col <= p[1] {
            pair = Some((p[0], p[1]));
            break;
        }
    }
    if pair.is_none() {
        // Between two pairs, or before the first: the next pair on the row.
        let i = quotes.iter().position(|&p| p > col)?;
        let rest = &quotes[i..];
        if rest.len() >= 2 {
            pair = Some((rest[0], rest[1]));
        }
    }
    let (open, close) = pair?;
    if inner {
        return chars(start + open + 1..start + close);
    }
    let mut from = open;
    let mut to = close + 1;
    if to < line.len() && is_blank_char(line[to]) {
        while to < line.len() && is_blank_char(line[to]) {
            to += 1;
        }
    } else {
        while from > 0 && is_blank_char(line[from - 1]) {
            from -= 1;
        }
    }
    chars(start + from..start + to)
}

/// `it`, `at`: the `count`th element enclosing `at`, from its tags.
fn tag(b: &Buffer, at: usize, inner: bool, count: usize) -> Option<Span> {
    let text: Vec<char> = b.slice(0..b.len_chars()).chars().collect();
    // Every element as (open tag's range, close tag's range).
    let mut stack: Vec<(String, Range<usize>)> = Vec::new();
    let mut pairs: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if text[i] != '<' {
            i += 1;
            continue;
        }
        let Some(len) = text[i..].iter().position(|&c| c == '>') else {
            break;
        };
        let inside: String = text[i + 1..i + len].iter().collect();
        let range = i..i + len + 1;
        i += len + 1;
        if inside.starts_with('!') || inside.starts_with('?') || inside.ends_with('/') {
            continue;
        }
        if let Some(name) = inside.strip_prefix('/') {
            let name = name.trim().to_string();
            if let Some(k) = stack.iter().rposition(|(n, _)| *n == name) {
                let (_, open) = stack[k].clone();
                stack.truncate(k);
                pairs.push((open, range));
            }
        } else {
            let name: String = inside.chars().take_while(|c| !c.is_whitespace()).collect();
            if !name.is_empty() {
                stack.push((name, range));
            }
        }
    }
    let mut around: Vec<&(Range<usize>, Range<usize>)> = pairs
        .iter()
        .filter(|(open, close)| open.start <= at && at < close.end)
        .collect();
    around.sort_by_key(|(open, close)| close.end - open.start);
    let (open, close) = around.get(count - 1)?;
    if inner {
        chars(open.end..close.start)
    } else {
        chars(open.start..close.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(text: &str, at: usize, name: char, inner: bool) -> String {
        let b = Buffer::new(text);
        let span = object(&b, at, name, inner, 1).unwrap();
        b.slice(span.range)
    }

    #[test]
    fn words_and_quotes() {
        assert_eq!(obj("foo bar baz", 5, 'w', true), "bar");
        assert_eq!(obj("foo bar baz", 5, 'w', false), "bar ");
        assert_eq!(obj("foo bar", 5, 'w', false), " bar");
        assert_eq!(obj("foo bar", 3, 'w', true), " ");
        assert_eq!(obj("foo bar", 3, 'w', false), " bar");
        assert_eq!(obj("x = \"a b\" + 1", 6, '"', true), "a b");
        assert_eq!(obj("x = \"a b\" + 1", 0, '"', false), "\"a b\" ");
        assert_eq!(obj("x(\"a\")", 3, '"', true), "a");
    }

    #[test]
    fn brackets_and_tags() {
        assert_eq!(obj("f(a, (b))", 3, '(', true), "a, (b)");
        assert_eq!(obj("f(a, (b))", 6, 'b', false), "(b)");
        assert_eq!(obj("f(a, (b))", 1, ')', true), "a, (b)");
        let b = Buffer::new("fn f() {\n    a;\n    b;\n}\n");
        let span = object(&b, 15, '{', true, 1).unwrap();
        assert!(span.linewise);
        assert_eq!(b.slice(span.range), "    a;\n    b;\n");
        let b = Buffer::new("f(a, (b))");
        assert_eq!(
            b.slice(object(&b, 6, '(', true, 2).unwrap().range),
            "a, (b)"
        );
        assert_eq!(obj("<a><b>x</b> y</a>", 7, 't', true), "x");
        assert_eq!(
            obj("<a><b>x</b> y</a>", 12, 't', false),
            "<a><b>x</b> y</a>"
        );
    }

    #[test]
    fn paragraphs() {
        let t = "a\nb\n\n\nc\n";
        assert_eq!(obj(t, 0, 'p', true), "a\nb\n");
        assert_eq!(obj(t, 0, 'p', false), "a\nb\n\n\n");
        assert_eq!(obj(t, 6, 'p', false), "\n\nc\n");
        assert_eq!(obj(t, 4, 'p', true), "\n\n");
    }
}
