//! Where Vim's motions go, as plain functions of a [`Buffer`] and a char
//! offset. A buffer's text ending in a line break has, for Vim, no empty
//! row after it: [`last_row`] is the last row Vim knows.

use weep_text::{Buffer, Point};

/// The char at `at`, a line break past the end.
pub fn ch(b: &Buffer, at: usize) -> char {
    b.char_at(at).unwrap_or('\n')
}

/// The last row Vim has: the empty row after a final line break is not one.
pub fn last_row(b: &Buffer) -> usize {
    let n = b.line_count();
    if n > 1 && b.char_at(b.len_chars() - 1) == Some('\n') {
        n - 2
    } else {
        n - 1
    }
}

pub fn row_of(b: &Buffer, at: usize) -> usize {
    b.offset_to_point(at).row
}

pub fn col_of(b: &Buffer, at: usize) -> usize {
    b.offset_to_point(at).column
}

pub fn line_start(b: &Buffer, row: usize) -> usize {
    b.line_to_char(row.min(b.line_count() - 1))
}

/// The offset of `row`'s line break (or the text's end).
pub fn line_end(b: &Buffer, row: usize) -> usize {
    let row = row.min(b.line_count() - 1);
    b.line_to_char(row) + b.line_len(row)
}

/// `row` with its line break: what a linewise operator takes.
pub fn line_with_break(b: &Buffer, row: usize) -> std::ops::Range<usize> {
    let start = line_start(b, row);
    let end = if row + 1 < b.line_count() {
        b.line_to_char(row + 1)
    } else {
        b.len_chars()
    };
    start..end
}

/// The text of rows `first..=last` with their line breaks, and where it
/// lies: the last row of a text without a final break takes the break
/// before it instead, so the rows go whole.
pub fn rows_range(b: &Buffer, first: usize, last: usize) -> std::ops::Range<usize> {
    let start = line_start(b, first);
    let end = line_with_break(b, last).end;
    let ends_in_break = end > start && b.char_at(end - 1) == Some('\n');
    if !ends_in_break && first > 0 {
        start - 1..end
    } else {
        start..end
    }
}

pub fn is_blank_char(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// The first char of `row` that is not a space or a tab.
pub fn first_non_blank(b: &Buffer, row: usize) -> usize {
    let start = line_start(b, row);
    let end = line_end(b, row);
    let mut at = start;
    while at < end && is_blank_char(ch(b, at)) {
        at += 1;
    }
    at
}

/// The last non-blank char of `row`, its start on a blank row (`g_`).
pub fn last_non_blank(b: &Buffer, row: usize) -> usize {
    let start = line_start(b, row);
    let mut at = line_end(b, row);
    while at > start && is_blank_char(ch(b, at - 1)) {
        at -= 1;
    }
    at.saturating_sub(1).max(start)
}

/// Where a normal-mode caret may stand near `at`: on a char of a row, not
/// on its line break unless the row is empty, never on the row after a
/// final line break.
pub fn clamp_normal(b: &Buffer, at: usize) -> usize {
    let at = at.min(b.len_chars());
    let row = row_of(b, at).min(last_row(b));
    let start = line_start(b, row);
    let len = b.line_len(row);
    if len == 0 {
        start
    } else {
        at.clamp(start, start + len - 1)
    }
}

/// The offset at `row` and `column`, the column clamped for normal mode
/// (`usize::MAX` is the row's last char).
pub fn at_column(b: &Buffer, row: usize, column: usize) -> usize {
    let row = row.min(last_row(b));
    let len = b.line_len(row);
    line_start(b, row) + column.min(len.saturating_sub(1))
}

pub fn point(b: &Buffer, at: usize) -> Point {
    b.offset_to_point(at)
}

/// Vim's char class: 0 blank (line breaks too), 1 punctuation, 2 a
/// keyword char; with `big` everything not blank is 1.
pub fn class(c: char, big: bool) -> u8 {
    if c.is_whitespace() {
        0
    } else if big {
        1
    } else if c.is_alphanumeric() || c == '_' {
        2
    } else {
        1
    }
}

pub fn is_keyword(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// An empty row starts at `at` (Vim stops on one, as on a word).
fn empty_line_at(b: &Buffer, at: usize) -> bool {
    ch(b, at) == '\n' && (at == 0 || ch(b, at - 1) == '\n') && at < b.len_chars()
}

/// `w`/`W` once: the next word's start, or an empty row's.
pub fn word_forward(b: &Buffer, at: usize, big: bool) -> usize {
    let len = b.len_chars();
    if at >= len {
        return len;
    }
    let mut p = at;
    let start = class(ch(b, p), big);
    p += 1;
    if start != 0 {
        while p < len && class(ch(b, p), big) == start {
            p += 1;
        }
    }
    while p < len && class(ch(b, p), big) == 0 {
        if empty_line_at(b, p) {
            break;
        }
        p += 1;
    }
    p
}

/// `e`/`E` once: the end of this word if not on it, else of the next.
pub fn word_end(b: &Buffer, at: usize, big: bool) -> usize {
    let len = b.len_chars();
    let mut p = at + 1;
    while p < len && class(ch(b, p), big) == 0 {
        p += 1;
    }
    if p >= len {
        return len.saturating_sub(1).max(at);
    }
    let c = class(ch(b, p), big);
    while p + 1 < len && class(ch(b, p + 1), big) == c {
        p += 1;
    }
    p
}

/// `b`/`B` once.
pub fn word_back(b: &Buffer, at: usize, big: bool) -> usize {
    if at == 0 {
        return 0;
    }
    let mut p = at - 1;
    while class(ch(b, p), big) == 0 {
        if empty_line_at(b, p) {
            return p;
        }
        if p == 0 {
            return 0;
        }
        p -= 1;
    }
    let c = class(ch(b, p), big);
    while p > 0 && class(ch(b, p - 1), big) == c {
        p -= 1;
    }
    p
}

/// `ge`/`gE` once: the end of the previous word.
pub fn word_end_back(b: &Buffer, at: usize, big: bool) -> usize {
    if at == 0 {
        return 0;
    }
    let mut p = at;
    let start = class(ch(b, p), big);
    if start != 0 {
        while class(ch(b, p), big) == start {
            if p == 0 {
                return 0;
            }
            p -= 1;
        }
    } else {
        p -= 1;
    }
    while class(ch(b, p), big) == 0 {
        if empty_line_at(b, p) {
            break;
        }
        if p == 0 {
            return 0;
        }
        p -= 1;
    }
    p
}

/// A row with nothing on it: where `{` and `}` stop.
pub fn row_is_empty(b: &Buffer, row: usize) -> bool {
    b.line_len(row) == 0
}

/// A row of blanks only: where `ip` and `ap` divide.
pub fn row_is_blank(b: &Buffer, row: usize) -> bool {
    b.line(row).chars().all(is_blank_char)
}

/// `}` once: the next empty row after some text, or the text's last char.
pub fn paragraph_forward(b: &Buffer, at: usize) -> usize {
    let last = last_row(b);
    let mut row = row_of(b, at);
    while row < last && row_is_empty(b, row) {
        row += 1;
    }
    while row < last && !row_is_empty(b, row) {
        row += 1;
    }
    if row_is_empty(b, row) && row > row_of(b, at) {
        line_start(b, row)
    } else {
        line_end(b, last).saturating_sub(if b.line_len(last) > 0 { 1 } else { 0 })
    }
}

/// `{` once.
pub fn paragraph_backward(b: &Buffer, at: usize) -> usize {
    let mut row = row_of(b, at);
    while row > 0 && row_is_empty(b, row) {
        row -= 1;
    }
    while row > 0 && !row_is_empty(b, row) {
        row -= 1;
    }
    line_start(b, row)
}

/// Whether a sentence starts at `at`: after `.`, `!` or `?` (and closing
/// `)]"'`) and white space, at a paragraph's start, or an empty row.
pub fn sentence_starts_at(b: &Buffer, at: usize) -> bool {
    let len = b.len_chars();
    if at >= len {
        return false;
    }
    if empty_line_at(b, at) {
        return true;
    }
    let c = ch(b, at);
    if c.is_whitespace() {
        return false;
    }
    if at == 0 {
        return true;
    }
    let mut p = at;
    let mut breaks = 0;
    while p > 0 && ch(b, p - 1).is_whitespace() {
        if ch(b, p - 1) == '\n' {
            breaks += 1;
        }
        p -= 1;
    }
    if p == at {
        return false;
    }
    if p == 0 || breaks >= 2 {
        return true;
    }
    while p > 0 && matches!(ch(b, p - 1), ')' | ']' | '"' | '\'') {
        p -= 1;
    }
    p > 0 && matches!(ch(b, p - 1), '.' | '!' | '?')
}

/// `)` once.
pub fn sentence_forward(b: &Buffer, at: usize) -> usize {
    let len = b.len_chars();
    let mut p = at + 1;
    while p < len {
        if sentence_starts_at(b, p) {
            return p;
        }
        p += 1;
    }
    len.saturating_sub(1)
}

/// `(` once.
pub fn sentence_backward(b: &Buffer, at: usize) -> usize {
    let mut p = at;
    while p > 0 {
        p -= 1;
        if sentence_starts_at(b, p) {
            return p;
        }
    }
    0
}

/// `f`, `t`, `F`, `T` `count` times on the caret's row.
pub fn find_in_line(
    b: &Buffer,
    at: usize,
    target: char,
    forward: bool,
    till: bool,
    count: usize,
    repeat: bool,
) -> Option<usize> {
    let row = row_of(b, at);
    let start = line_start(b, row);
    let end = line_end(b, row);
    let mut p = at;
    for i in 0..count {
        // `;` after `t` steps over the char it stopped before.
        let skip = till && repeat && i == 0;
        loop {
            if forward {
                p += 1;
                if p >= end {
                    return None;
                }
            } else {
                if p <= start {
                    return None;
                }
                p -= 1;
            }
            if ch(b, p) == target {
                let adjacent = if forward { p == at + 1 } else { p + 1 == at };
                if skip && adjacent {
                    continue;
                }
                break;
            }
        }
    }
    Some(if till {
        if forward {
            p - 1
        } else {
            p + 1
        }
    } else {
        p
    })
}

const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

/// `%`: the bracket matching the first bracket at or after `at` on its row.
pub fn matching(b: &Buffer, at: usize) -> Option<usize> {
    let end = line_end(b, row_of(b, at));
    let mut p = at;
    while p < end {
        let c = ch(b, p);
        for (open, close) in PAIRS {
            if c == open {
                return scan_unmatched(b, p + 1, open, close, true);
            }
            if c == close {
                return scan_unmatched(b, p, open, close, false);
            }
        }
        p += 1;
    }
    None
}

/// The first `close` after `from` (forward) or `open` before it (backward)
/// that the brackets between leave unmatched (`])`, `[(`, and `%`).
pub fn scan_unmatched(
    b: &Buffer,
    from: usize,
    open: char,
    close: char,
    forward: bool,
) -> Option<usize> {
    let len = b.len_chars();
    let mut depth = 0usize;
    if forward {
        let mut p = from;
        while p < len {
            let c = ch(b, p);
            if c == open {
                depth += 1;
            } else if c == close {
                if depth == 0 {
                    return Some(p);
                }
                depth -= 1;
            }
            p += 1;
        }
    } else {
        let mut p = from;
        while p > 0 {
            p -= 1;
            let c = ch(b, p);
            if c == close {
                depth += 1;
            } else if c == open {
                if depth == 0 {
                    return Some(p);
                }
                depth -= 1;
            }
        }
    }
    None
}

/// `[[`, `]]`, `[]`, `][`: the next row (or previous) starting with `{`
/// (or `}` for `[]` and `][`), the text's ends otherwise.
pub fn section(b: &Buffer, at: usize, forward: bool, brace: char) -> usize {
    let last = last_row(b);
    let mut row = row_of(b, at);
    loop {
        if forward {
            if row >= last {
                return line_start(b, last);
            }
            row += 1;
        } else {
            if row == 0 {
                return 0;
            }
            row -= 1;
        }
        if b.line(row).starts_with(brace) {
            return line_start(b, row);
        }
    }
}

/// The number under or after `at` on its row, for Ctrl+A and Ctrl+X: its
/// range (a `-` before decimal digits included) and its radix.
pub fn number_at(b: &Buffer, at: usize) -> Option<(std::ops::Range<usize>, u32)> {
    let row = row_of(b, at);
    let line: Vec<char> = b.line(row).chars().collect();
    let start = line_start(b, row);
    let col = at - start;
    let mut i = 0;
    while i < line.len() {
        let c = line[i];
        if !c.is_ascii_digit() {
            i += 1;
            continue;
        }
        let radix = match line.get(i + 1) {
            Some('x' | 'X')
                if c == '0' && line.get(i + 2).is_some_and(|d| d.is_ascii_hexdigit()) =>
            {
                16
            }
            Some('b' | 'B') if c == '0' && line.get(i + 2).is_some_and(|d| d.is_digit(2)) => 2,
            _ => 10,
        };
        let mut end = if radix == 10 { i } else { i + 2 };
        while end < line.len() && line[end].is_digit(radix) {
            end += 1;
        }
        if end > col {
            let begin = if radix == 10 && i > 0 && line[i - 1] == '-' {
                i - 1
            } else {
                i
            };
            return Some((start + begin..start + end, radix));
        }
        i = end;
    }
    None
}

/// The number `text` (from [`number_at`]) plus `delta`, written in the same
/// radix and, for hex and binary, the same width and case.
pub fn add_to_number(text: &str, radix: u32, delta: i64) -> Option<String> {
    if radix == 10 {
        let n: i64 = text.parse().ok()?;
        return Some(n.wrapping_add(delta).to_string());
    }
    let digits = &text[2..];
    let n = u64::from_str_radix(digits, radix).ok()?;
    let new = n.wrapping_add(delta as u64);
    let upper = digits.chars().any(|c| c.is_ascii_uppercase());
    let body = match radix {
        16 if upper => format!("{new:X}"),
        16 => format!("{new:x}"),
        _ => format!("{new:b}"),
    };
    let width = digits.len();
    let body = if body.len() < width {
        format!("{}{body}", "0".repeat(width - body.len()))
    } else {
        body
    };
    Some(format!("{}{body}", &text[..2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        let b = Buffer::new("foo.bar  baz\n\nqux");
        assert_eq!(word_forward(&b, 0, false), 3);
        assert_eq!(word_forward(&b, 3, false), 4);
        assert_eq!(word_forward(&b, 0, true), 9);
        assert_eq!(word_forward(&b, 9, false), 13);
        assert_eq!(word_forward(&b, 13, false), 14);
        assert_eq!(word_end(&b, 0, false), 2);
        assert_eq!(word_end(&b, 2, false), 3);
        assert_eq!(word_end(&b, 0, true), 6);
        assert_eq!(word_back(&b, 14, false), 13);
        assert_eq!(word_back(&b, 13, false), 9);
        assert_eq!(word_back(&b, 9, true), 0);
        assert_eq!(word_end_back(&b, 9, false), 6);
        assert_eq!(word_end_back(&b, 14, false), 13);
    }

    #[test]
    fn rows_and_clamps() {
        let b = Buffer::new("ab\ncd\n");
        assert_eq!(last_row(&b), 1);
        assert_eq!(clamp_normal(&b, 2), 1);
        assert_eq!(clamp_normal(&b, 6), 4);
        assert_eq!(rows_range(&b, 1, 1), 3..6);
        let b = Buffer::new("ab\ncd");
        assert_eq!(rows_range(&b, 1, 1), 2..5);
        assert_eq!(rows_range(&b, 0, 1), 0..5);
    }

    #[test]
    fn paragraphs_and_sentences() {
        let b = Buffer::new("a\nb\n\nc\n");
        assert_eq!(paragraph_forward(&b, 0), 4);
        assert_eq!(paragraph_forward(&b, 4), 5);
        assert_eq!(paragraph_backward(&b, 5), 4);
        assert_eq!(paragraph_backward(&b, 4), 0);
        let b = Buffer::new("One. Two!  Three\nfour.");
        assert_eq!(sentence_forward(&b, 0), 5);
        assert_eq!(sentence_forward(&b, 5), 11);
        assert_eq!(sentence_backward(&b, 11), 5);
        assert_eq!(sentence_backward(&b, 7), 5);
    }

    #[test]
    fn finds_and_brackets() {
        let b = Buffer::new("a(b[c]d)e");
        assert_eq!(find_in_line(&b, 0, 'd', true, false, 1, false), Some(6));
        assert_eq!(find_in_line(&b, 0, 'd', true, true, 1, false), Some(5));
        assert_eq!(find_in_line(&b, 5, 'd', true, true, 1, true), None);
        assert_eq!(find_in_line(&b, 8, '(', false, true, 1, false), Some(2));
        assert_eq!(matching(&b, 0), Some(7));
        assert_eq!(matching(&b, 7), Some(1));
        assert_eq!(matching(&b, 3), Some(5));
        assert_eq!(scan_unmatched(&b, 4, '(', ')', true), Some(7));
    }

    #[test]
    fn numbers() {
        let b = Buffer::new("x = -12 + 0x0f");
        assert_eq!(number_at(&b, 0), Some((4..7, 10)));
        assert_eq!(number_at(&b, 8), Some((10..14, 16)));
        assert_eq!(number_at(&b, 13), Some((10..14, 16)));
        assert_eq!(add_to_number("-12", 10, 13).as_deref(), Some("1"));
        assert_eq!(add_to_number("0x0f", 16, 1).as_deref(), Some("0x10"));
        assert_eq!(add_to_number("0xFF", 16, 1).as_deref(), Some("0x100"));
        assert_eq!(add_to_number("0b011", 2, 1).as_deref(), Some("0b100"));
    }
}
