//! Which bytes of a file are checked, and how they split into words.
//!
//! A file is checked by regions: prose (a plain text file whole, the text
//! of a Markdown file), and in code the comments and the string literals
//! the syntax tree finds (the app hands those in; this crate has no
//! grammar). Inside a region some runs are never checked:
//!
//! - everywhere: a URL, an address and a `www.` name;
//! - in a Markdown file: code spans and blocks, raw HTML, autolinks, the
//!   front matter (the parser hands only the text runs);
//! - in comments and strings: a `code span` in backticks and a fenced block,
//!   and a run between spaces that reads as code (`foo_bar`, `a::b`,
//!   `file.rs`, `f(x)`, `x->y`, `a/b`);
//! - in strings: a string with no space in it (a key, a path, a mime type,
//!   an identifier), escapes (`\n`) and placeholders without spaces
//!   (`{name}`, `${x}`).
//!
//! Words: letters, marks and digits make a word, an apostrophe between two
//! of them joins it, everything else splits (`self-awarness` is two words).
//! A word with a digit, one letter or all in capitals (`HTTP`) is never
//! checked; a word in camel case is checked by its humps (`parseHtmlDocumnt`
//! has `Documnt` wrong), each hump by the same rules.

use std::ops::Range;

/// What a checked region of a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Region {
    /// A plain text file, the text of a Markdown file, a commit message.
    Prose,
    /// A comment in code.
    Comment,
    /// A string literal in code.
    String,
}

/// The prose regions of a Markdown file: the text runs CommonMark (with
/// GFM's tables, task lists and strikethrough, and front matter) finds,
/// outside code, HTML and autolinks. Byte ranges, sorted.
pub fn markdown_ranges(src: &str) -> Vec<Range<usize>> {
    use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS;
    let mut out: Vec<Range<usize>> = Vec::new();
    // Inside a code block, a metadata block or an autolink (nested depth).
    let mut skip = 0usize;
    for (event, range) in Parser::new_ext(src, opts).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(_)) | Event::Start(Tag::MetadataBlock(_)) => skip += 1,
            Event::End(TagEnd::CodeBlock) | Event::End(TagEnd::MetadataBlock(_)) => {
                skip = skip.saturating_sub(1)
            }
            Event::Start(Tag::Link {
                link_type: LinkType::Autolink | LinkType::Email,
                ..
            }) => skip += 1,
            Event::End(TagEnd::Link) if skip > 0 => skip -= 1,
            Event::Text(_) if skip == 0 && range.start < range.end && range.end <= src.len() => {
                match out.last_mut() {
                    Some(last) if last.end == range.start => last.end = range.end,
                    _ => out.push(range),
                }
            }
            _ => {}
        }
    }
    out
}

/// Calls `f` with the byte range (in `text`) of every word to check in the
/// region `range` of `text`. For a camel-case word each hump comes on its
/// own; [`Speller`](crate::Speller) checks the whole word first.
pub fn for_each_word(
    text: &str,
    range: Range<usize>,
    region: Region,
    mut f: impl FnMut(Range<usize>, &[Range<usize>]),
) {
    let Some(s) = text.get(range.clone()) else {
        return;
    };
    let base = range.start;
    if region == Region::String && !s.chars().any(char::is_whitespace) {
        return;
    }
    let masked = masked(s, region);
    let mut humps: Vec<Range<usize>> = Vec::new();
    for_each_raw_word(s, &masked, |at, w| {
        if !is_checked(w) {
            return;
        }
        humps.clear();
        camel_humps(w, |h| {
            let hw = &w[h.clone()];
            if is_checked(hw) {
                humps.push(base + at + h.start..base + at + h.end);
            }
        });
        if humps.is_empty() {
            return;
        }
        f(base + at..base + at + w.len(), &humps);
    });
}

/// Whether a word is checked at all: a letter in it, no digit, more than
/// one letter, not all in capitals, not longer than Hunspell takes.
pub fn is_checked(word: &str) -> bool {
    let mut letters = 0usize;
    let mut lower = false;
    for c in word.chars() {
        if c.is_numeric() {
            return false;
        }
        if c.is_alphabetic() {
            letters += 1;
            lower |= c.is_lowercase();
        }
    }
    letters > 1 && lower && word.len() <= 100
}

/// The humps of a camel-case word, as ranges in it: `parseHtmlDocument` is
/// `parse`, `Html`, `Document`; `HTMLParser` is `HTML`, `Parser`; a word
/// with no inner capital is one hump. An apostrophe stays in its hump.
pub fn camel_humps(word: &str, mut f: impl FnMut(Range<usize>)) {
    let chars: Vec<(usize, char)> = word.char_indices().collect();
    let mut start = 0usize;
    for i in 1..chars.len() {
        let (at, c) = chars[i];
        let prev = chars[i - 1].1;
        let next = chars.get(i + 1).map(|p| p.1);
        let cut = c.is_uppercase()
            && (prev.is_lowercase()
                || (prev.is_uppercase() && next.is_some_and(char::is_lowercase)));
        if cut {
            f(start..at);
            start = at;
        }
    }
    if start < word.len() {
        f(start..word.len());
    }
}

/// Characters that join two word characters into one word: apostrophes.
fn is_joiner(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '\u{02bc}' | '\u{00ad}')
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || is_mark(c)
}

/// Combining marks (a decomposed accent stays in its word).
fn is_mark(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036f | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff | 0xfe20..=0xfe2f)
}

/// The words of `s` outside the masked byte ranges, with their offsets.
fn for_each_raw_word<'a>(s: &'a str, masked: &[Range<usize>], mut f: impl FnMut(usize, &'a str)) {
    let mut m = 0usize;
    let is_masked = |i: usize, m: &mut usize| {
        while *m < masked.len() && masked[*m].end <= i {
            *m += 1;
        }
        masked.get(*m).is_some_and(|r| r.start <= i)
    };
    let mut it = s.char_indices().peekable();
    while let Some((start, c)) = it.next() {
        if !is_word_char(c) || is_masked(start, &mut m) {
            continue;
        }
        let mut end = start + c.len_utf8();
        loop {
            match it.peek().copied() {
                Some((i, c)) if is_word_char(c) && !is_masked(i, &mut m) => {
                    it.next();
                    end = i + c.len_utf8();
                }
                Some((i, c)) if is_joiner(c) => {
                    // A joiner counts only with a word character after it.
                    let after = i + c.len_utf8();
                    let next = s[after..].chars().next();
                    if next.is_some_and(is_word_char) && !is_masked(after, &mut m) {
                        it.next();
                        end = after;
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
        f(start, &s[start..end]);
    }
}

/// The byte ranges of `s` that are never checked, sorted and merged.
fn masked(s: &str, region: Region) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    if region != Region::Prose {
        backticks(s, &mut out);
    }
    // Escapes and placeholders split runs as spaces do (`wrold\nnext`).
    let mut splits: Vec<Range<usize>> = Vec::new();
    if region == Region::String {
        escapes_and_placeholders(s, &mut splits);
    }
    let mut k = 0usize;
    let mut in_split = |i: usize| {
        while k < splits.len() && splits[k].end <= i {
            k += 1;
        }
        splits.get(k).is_some_and(|r| r.start <= i)
    };
    // Runs between whitespace.
    let mut start = None;
    for (i, c) in s.char_indices().chain(std::iter::once((s.len(), ' '))) {
        let space = c.is_whitespace() || in_split(i);
        match (space, start) {
            (false, None) => start = Some(i),
            (true, Some(st)) => {
                if is_unchecked_run(&s[st..i], region) {
                    out.push(st..i);
                }
                start = None;
            }
            _ => {}
        }
    }
    out.extend(splits);
    out.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(out.len());
    for r in out {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

/// A run between spaces that is a URL or an address, or (in code text)
/// reads as code.
fn is_unchecked_run(run: &str, region: Region) -> bool {
    let lower = run.to_ascii_lowercase();
    if lower.contains("://") || lower.starts_with("www.") || lower.starts_with("mailto:") {
        return true;
    }
    if let Some(at) = run.find('@') {
        if run[at + 1..].contains('.') && at > 0 {
            return true;
        }
    }
    if region == Region::Prose {
        return false;
    }
    let core = run
        .trim_start_matches(['(', '[', '{', '"', '\'', '<', '*'])
        .trim_end_matches(|c: char| {
            matches!(
                c,
                ')' | ']' | '}' | '"' | '\'' | '>' | '.' | ',' | ';' | ':' | '!' | '?' | '*'
            )
        });
    if core.contains("::") || core.contains("->") || core.contains("=>") {
        return true;
    }
    let chars: Vec<char> = core.chars().collect();
    chars.iter().enumerate().any(|(i, &c)| {
        let inner = i > 0 && i + 1 < chars.len();
        match c {
            '_' | '/' | '\\' | '=' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '#' | '$'
            | '|' | '&' | '^' | '~' | '`' => true,
            // `self.speller`, `file.rs`, `e.g`: a dot between word characters.
            '.' => inner && is_word_char(chars[i - 1]) && is_word_char(chars[i + 1]),
            _ => false,
        }
    })
}

/// `code` spans and ``` fences in a comment or string.
fn backticks(s: &str, out: &mut Vec<Range<usize>>) {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] != b'`' {
            i += 1;
            continue;
        }
        let mut n = 0;
        while i + n < b.len() && b[i + n] == b'`' {
            n += 1;
        }
        let fence = &s[i..i + n];
        match s[i + n..].find(fence) {
            Some(close) => {
                let end = i + n + close + n;
                out.push(i..end);
                i = end;
            }
            None => {
                // An unclosed fence runs to the end; an unclosed span is a backtick.
                if n >= 3 {
                    out.push(i..s.len());
                    return;
                }
                i += n;
            }
        }
    }
}

/// `\n`, `\u{..}`, `\x41`, and `{name}` / `${x}` / `%s` placeholders.
fn escapes_and_placeholders(s: &str, out: &mut Vec<Range<usize>>) {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        match b[i] {
            b'\\' if i + 1 < b.len() => {
                let mut end = i + 1 + s[i + 1..].chars().next().map_or(1, char::len_utf8);
                let kind = b[i + 1];
                if matches!(kind, b'u' | b'x' | b'U') {
                    if b.get(end) == Some(&b'{') {
                        end = s[end..].find('}').map_or(end, |c| end + c + 1);
                    } else {
                        while end < b.len() && b[end].is_ascii_hexdigit() {
                            end += 1;
                        }
                    }
                }
                out.push(i..end);
                i = end;
            }
            b'{' => match s[i..].find('}') {
                Some(close) if !s[i..i + close].chars().any(char::is_whitespace) => {
                    let start = if i > 0 && b[i - 1] == b'$' { i - 1 } else { i };
                    out.push(start..i + close + 1);
                    i += close + 1;
                }
                _ => i += 1,
            },
            b'%' if b.get(i + 1).is_some_and(u8::is_ascii_alphabetic) => {
                out.push(i..i + 2);
                i += 2;
            }
            _ => i += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str, region: Region) -> Vec<String> {
        let mut out = Vec::new();
        for_each_word(text, 0..text.len(), region, |w, humps| {
            if humps.len() == 1 && humps[0] == w {
                out.push(text[w].to_string());
            } else {
                let parts: Vec<&str> = humps.iter().map(|h| &text[h.clone()]).collect();
                out.push(format!("{}={}", &text[w], parts.join("+")));
            }
        });
        out
    }

    #[test]
    fn prose_breaks_at_spaces_hyphens_and_punctuation() {
        assert_eq!(
            words(
                "Teh self-awarness, don't 'quoted' wrold. I HTTP v2 x86 a recieve's",
                Region::Prose
            ),
            [
                "Teh",
                "self",
                "awarness",
                "don't",
                "quoted",
                "wrold",
                "recieve's"
            ]
        );
        assert_eq!(
            words(
                "see https://exampel.com/pth or www.foo.org or me@exampel.org now",
                Region::Prose
            ),
            ["see", "or", "or", "now"]
        );
        // Prose keeps `a/b` and `file.rs` as words: it is no code.
        assert_eq!(words("and/or teh", Region::Prose), ["and", "or", "teh"]);
    }

    #[test]
    fn camel_case_is_checked_by_humps() {
        assert_eq!(
            words("parseHtmlDocumnt HTMLParser iPhone", Region::Comment),
            [
                "parseHtmlDocumnt=parse+Html+Documnt",
                "HTMLParser=Parser",
                "iPhone=Phone"
            ]
        );
    }

    #[test]
    fn code_in_comments_is_skipped() {
        assert_eq!(
            words(
                "// Thsi calls `foo_bar(x)` and self.speller, foo_bar, a::b, x->y, Vec<T> (see below).\n/// ```\n/// let wrold = 1;\n/// ```\n",
                Region::Comment
            ),
            ["Thsi", "calls", "and", "see", "below"]
        );
    }

    #[test]
    fn strings_need_a_space_and_skip_escapes_and_placeholders() {
        assert!(words("\"devDependencies\"", Region::String).is_empty());
        assert!(words("\"application/json\"", Region::String).is_empty());
        assert_eq!(
            words(
                "\"Helo wrold\\nnext {count} ${name} %s {not a placeholder}\"",
                Region::String
            ),
            ["Helo", "wrold", "next", "not", "placeholder"]
        );
    }

    #[test]
    fn markdown_checks_text_runs_only() {
        let src = "---\ntitel: x\n---\n# Haed **bold**\n\nA `cdoe` and <https://exampel.com> and [lnik](https://u.rl/pth) <span tittle=\"x\">spn</span>.\n\n```\nfensed\n```\n\n| tabble | b |\n|---|---|\n";
        let got: Vec<&str> = markdown_ranges(src).into_iter().map(|r| &src[r]).collect();
        let all = got.join("|");
        for no in ["titel", "cdoe", "exampel", "u.rl", "fensed", "tittle"] {
            assert!(!all.contains(no), "{no} is not checked: {all}");
        }
        for yes in ["Haed", "bold", "A ", "lnik", "spn", "tabble"] {
            assert!(all.contains(yes), "{yes} is checked: {all}");
        }
    }

    #[test]
    fn checked_words() {
        for no in ["I", "x", "HTTP", "v2", "x86", "42nd", "19", ""] {
            assert!(!is_checked(no), "{no}");
        }
        for yes in ["the", "Teh", "it's", "naïve"] {
            assert!(is_checked(yes), "{yes}");
        }
    }
}
