//! The word-level highlights inside a changed block of the Changed Files
//! tab (M10 diff forms; `diff.*.word` in Fleet's theme). Fleet's card shows
//! `let v3 = 3;` against `let v3 = 333; // changed` with `3;` and
//! `333; // changed` highlighted (the git probe's hunk-01): the words are
//! matched first, then the punctuation next to a matched word (or a text's
//! end) on either side of each gap; what is left between is one fragment.
//! The rule is read off that one shot and IntelliJ's by-word comparison it
//! resembles: an estimate past it.

use crate::{diff_lines, LineOp};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A run of letters, digits and `_`.
    Word,
    /// A run of whitespace, newlines included.
    Space,
    /// Any other char, one token each.
    Punct,
}

#[derive(Clone, Debug)]
struct Token {
    range: Range<usize>,
    kind: Kind,
}

fn kind_of(c: char) -> Kind {
    if c.is_alphanumeric() || c == '_' {
        Kind::Word
    } else if c.is_whitespace() {
        Kind::Space
    } else {
        Kind::Punct
    }
}

fn tokens(text: &str) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    for (i, c) in text.char_indices() {
        let kind = kind_of(c);
        let end = i + c.len_utf8();
        match out.last_mut() {
            Some(last) if last.kind == kind && kind != Kind::Punct => last.range.end = end,
            _ => out.push(Token {
                range: i..end,
                kind,
            }),
        }
    }
    out
}

/// One changed piece of a block: byte ranges in the old and the new text;
/// an empty range is where the other side's piece would go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordChange {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

/// The changed pieces of two texts (a change's old lines and its new ones,
/// joined with `\n`), in order.
pub fn word_diff(old: &str, new: &str) -> Vec<WordChange> {
    let (a, b) = (tokens(old), tokens(new));
    let words = |text: &str, toks: &[Token]| -> (Vec<usize>, Vec<String>) {
        let ix: Vec<usize> = (0..toks.len())
            .filter(|&i| toks[i].kind == Kind::Word)
            .collect();
        let s = ix
            .iter()
            .map(|&i| text[toks[i].range.clone()].to_string())
            .collect();
        (ix, s)
    };
    let (a_ix, a_words) = words(old, &a);
    let (b_ix, b_words) = words(new, &b);
    // The matched words, as token indices, between a start and an end.
    let mut anchors: Vec<(Option<usize>, Option<usize>)> = vec![(None, None)];
    for op in diff_lines(&a_words, &b_words) {
        if let LineOp::Keep(i, j) = op {
            anchors.push((Some(a_ix[i]), Some(b_ix[j])));
        }
    }
    anchors.push((None, None));
    let mut out = Vec::new();
    for pair in anchors.windows(2) {
        let (lo, hi) = (pair[0], pair[1]);
        let ga = lo.0.map_or(0, |i| i + 1)..hi.0.unwrap_or(a.len());
        let gb = lo.1.map_or(0, |i| i + 1)..hi.1.unwrap_or(b.len());
        // The gap's tokens without whitespace, which never counts.
        let solid = |toks: &[Token], r: Range<usize>| -> Vec<usize> {
            r.filter(|&i| toks[i].kind != Kind::Space).collect()
        };
        let (sa, sb) = (solid(&a, ga.clone()), solid(&b, gb.clone()));
        if sa.is_empty() && sb.is_empty() {
            continue;
        }
        let same = |i: usize, j: usize| {
            a[i].kind == Kind::Punct
                && b[j].kind == Kind::Punct
                && old[a[i].range.clone()] == new[b[j].range.clone()]
        };
        // Punctuation equal on both sides next to the gap's ends.
        let mut prefix = 0;
        while prefix < sa.len() && prefix < sb.len() && same(sa[prefix], sb[prefix]) {
            prefix += 1;
        }
        let mut suffix = 0;
        while suffix < sa.len() - prefix
            && suffix < sb.len() - prefix
            && same(sa[sa.len() - 1 - suffix], sb[sb.len() - 1 - suffix])
        {
            suffix += 1;
        }
        let rest_a = &sa[prefix..sa.len() - suffix];
        let rest_b = &sb[prefix..sb.len() - suffix];
        if rest_a.is_empty() && rest_b.is_empty() {
            continue;
        }
        // An empty side sits after the prefix, or after the gap's anchor.
        let range = |toks: &[Token], rest: &[usize], solid: &[usize], gap: &Range<usize>| match (
            rest.first(),
            rest.last(),
        ) {
            (Some(&f), Some(&l)) => toks[f].range.start..toks[l].range.end,
            _ => {
                let p = match prefix.checked_sub(1) {
                    Some(p) => toks[solid[p]].range.end,
                    None if gap.start > 0 => toks[gap.start - 1].range.end,
                    None => 0,
                };
                p..p
            }
        };
        out.push(WordChange {
            old: range(&a, rest_a, &sa, &ga),
            new: range(&b, rest_b, &sb, &gb),
        });
    }
    out
}

/// The parts of byte `ranges` of `text` on each of its lines (split at
/// `\n`), relative to the line's start, without the whitespace at their
/// ends; a line no range touches gets none.
pub fn line_pieces(text: &str, ranges: &[Range<usize>]) -> Vec<Vec<Range<usize>>> {
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        let end = start + line.len();
        let mut pieces = Vec::new();
        for r in ranges {
            let (s, e) = (r.start.max(start), r.end.min(end));
            if s >= e {
                continue;
            }
            let piece = &text[s..e];
            let lead = piece.len() - piece.trim_start().len();
            let trail = piece.len() - piece.trim_end().len();
            if lead + trail < piece.len() {
                pieces.push(s + lead - start..e - trail - start);
            }
        }
        out.push(pieces);
        start = end + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(old: &str, new: &str) -> Vec<(String, String)> {
        word_diff(old, new)
            .into_iter()
            .map(|c| (old[c.old].to_string(), new[c.new].to_string()))
            .collect()
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.to_string(), b.to_string())
    }

    /// Fleet's shot (hunk-01): the changed number and what follows it up to
    /// the line's end, the `;` included, as one piece on each side.
    #[test]
    fn highlights_as_fleets_shot_does() {
        assert_eq!(
            pieces("    let v3 = 3;", "    let v3 = 333; // changed"),
            vec![pair("3;", "333; // changed")]
        );
    }

    #[test]
    fn punctuation_beside_a_matched_word_or_an_end_is_kept() {
        assert_eq!(pieces("x = 3;", "x = 4;"), vec![pair("3", "4")]);
        assert_eq!(
            pieces("foo(a, b)", "bar(a, c)"),
            vec![pair("foo", "bar"), pair("b", "c")]
        );
    }

    #[test]
    fn an_insertion_is_empty_on_the_old_side() {
        let changes = word_diff("let a = 1;", "let mut a = 1;");
        assert_eq!(changes.len(), 1);
        assert!(changes[0].old.is_empty());
        assert_eq!(&"let mut a = 1;"[changes[0].new.clone()], "mut");
        // After `let` and its space: where `mut` would go.
        assert_eq!(changes[0].old.start, 3);
    }

    #[test]
    fn equal_texts_and_whitespace_alone_have_no_pieces() {
        assert!(word_diff("a b", "a b").is_empty());
        assert!(word_diff("a  b", "a b").is_empty());
        assert!(word_diff("", "").is_empty());
    }

    #[test]
    fn nothing_in_common_is_one_piece() {
        assert_eq!(
            pieces("alpha", "beta gamma"),
            vec![pair("alpha", "beta gamma")]
        );
        let changes = word_diff("", "new");
        assert_eq!(
            changes,
            vec![WordChange {
                old: 0..0,
                new: 0..3
            }]
        );
    }

    #[test]
    fn pieces_split_at_lines_without_their_indentation() {
        let text = "a = 1;\n    b = 2;";
        // One range from `1` through `2`.
        let r = 4..text.len() - 1;
        assert_eq!(line_pieces(text, &[r]), vec![vec![4..6], vec![4..9]]);
        assert_eq!(line_pieces("x\ny", &[]), vec![vec![], vec![]]);
    }

    #[test]
    fn a_block_of_lines_is_compared_as_one() {
        let old = "fn f() {\n    one();\n}";
        let new = "fn f() {\n    two();\n}";
        assert_eq!(pieces(old, new), vec![pair("one", "two")]);
    }
}
