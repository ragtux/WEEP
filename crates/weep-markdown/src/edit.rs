//! Fleet's `markdown/*` actions as edits on the text: one replacement and
//! the selection after it, in char offsets (as `weep-text` counts them).
//!
//! What each does was read off Fleet 1.48 on Linux (a probe on a scratch
//! file, the text read back from disk; `docs/fleet-probe.md`, "Ported
//! leftovers: markdown-port"):
//!
//! - bold `**`, italic `_` (`*` inside a word), strikethrough `~~`: a
//!   selection is wrapped and
//!   stays selected inside the markers; a selection inside markers, or one
//!   holding them at both ends, loses them (italic takes `*` or `_` off).
//!   With nothing selected the empty pair goes in at the caret, the caret
//!   between, even inside a word or inside markers already there.
//! - code: a selection within a line is wrapped in backticks (or loses
//!   them); one across lines is fenced (` ``` ` on lines of their own, a
//!   line break added where the selection starts or ends inside a line),
//!   the text left selected; nothing selected inserts a backtick pair.
//! - link: a selection becomes `[text]()`, a URL among them, the caret in
//!   the parentheses; nothing selected inserts `[]()` with the caret in the
//!   parentheses, except that a caret inside a link's text takes the link
//!   off and leaves its text.

use std::ops::Range;

/// Char ranges and their new text, made together.
pub type Replacements = Vec<(Range<usize>, String)>;

/// Replace `range` with `text`, then select `selection`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub selection: Range<usize>,
}

/// How many `c` run back from `at` (exclusive) and forward from `at`.
fn run_before(chars: &[char], at: usize, c: char) -> usize {
    chars[..at].iter().rev().take_while(|x| **x == c).count()
}

fn run_after(chars: &[char], at: usize, c: char) -> usize {
    chars[at..].iter().take_while(|x| **x == c).count()
}

/// Whether runs of `left` and `right` marker chars hold a marker `k` long:
/// a single-char marker needs an odd run (`*a*`, `***a***`, but not the
/// bold `**a**`); a double one at least two.
fn holds(left: usize, right: usize, k: usize) -> bool {
    if k == 1 {
        left % 2 == 1 && right % 2 == 1
    } else {
        left >= k && right >= k
    }
}

fn ordered(len: usize, selection: Range<usize>) -> (usize, usize) {
    let (a, b) = (selection.start.min(len), selection.end.min(len));
    (a.min(b), a.max(b))
}

/// The marker off a selection, when the selection is inside it or holds it
/// at both ends; `alternates` are the chars the marker may be written with.
fn unwrap(chars: &[char], start: usize, end: usize, k: usize, alternates: &[char]) -> Option<Edit> {
    for &c in alternates {
        // Around the selection: `**|sel|**`.
        let (l, r) = (run_before(chars, start, c), run_after(chars, end, c));
        if start < end && holds(l, r, k) {
            let inner: String = chars[start..end].iter().collect();
            return Some(Edit {
                range: start - k..end + k,
                text: inner,
                selection: start - k..end - k,
            });
        }
        // Inside the selection: `|**sel**|`.
        if end - start > 2 * k {
            let (l, r) = (
                run_after(&chars[..end], start, c),
                run_before(chars, end, c).min(end - start),
            );
            if l < end - start && holds(l, r, k) {
                let inner: String = chars[start + k..end - k].iter().collect();
                let n = inner.chars().count();
                return Some(Edit {
                    range: start..end,
                    text: inner,
                    selection: start..start + n,
                });
            }
        }
    }
    None
}

/// `markdown/toggle-bold` (`**`), `toggle-italic` (`_`) and
/// `toggle-strikethrough` (`~~`).
pub fn toggle_wrap(text: &str, selection: Range<usize>, marker: &str) -> Edit {
    let chars: Vec<char> = text.chars().collect();
    let (start, end) = ordered(chars.len(), selection);
    let mchars: Vec<char> = marker.chars().collect();
    let k = mchars.len();
    // Italic is `*` or `_`, whichever it was written with.
    let alternates: &[char] = if k == 1 && "*_".contains(mchars[0]) {
        &['*', '_']
    } else {
        &mchars[..1]
    };
    if let Some(e) = unwrap(&chars, start, end, k, alternates) {
        return e;
    }
    let inner: String = chars[start..end].iter().collect();
    Edit {
        range: start..end,
        text: format!("{marker}{inner}{marker}"),
        selection: start + k..end + k,
    }
}

/// `markdown/toggle-italic`: `_`, or `*` where a letter or digit touches
/// the selection's ends (an underscore does not emphasise inside a word).
pub fn toggle_italic(text: &str, selection: Range<usize>) -> Edit {
    let chars: Vec<char> = text.chars().collect();
    let (start, end) = ordered(chars.len(), selection.clone());
    let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric());
    let inside = word(start.checked_sub(1).and_then(|i| chars.get(i))) || word(chars.get(end));
    toggle_wrap(text, selection, if inside { "*" } else { "_" })
}

/// `markdown/create-code`.
pub fn create_code(text: &str, selection: Range<usize>) -> Edit {
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let (start, end) = ordered(len, selection);
    if !chars[start..end].contains(&'\n') {
        return toggle_wrap(text, start..end, "`");
    }
    let inner: String = chars[start..end].iter().collect();
    let before = if start > 0 && chars[start - 1] != '\n' {
        "\n"
    } else {
        ""
    };
    let after = if end < len && chars[end] != '\n' {
        "\n"
    } else {
        ""
    };
    let open = start + before.len() + 4;
    let n = inner.chars().count();
    Edit {
        range: start..end,
        text: format!("{before}```\n{inner}\n```{after}"),
        selection: open..open + n,
    }
}

/// The link `[text](dest)` whose text holds `at`, on `at`'s line: its whole
/// range and its text's.
fn link_at(chars: &[char], at: usize) -> Option<(Range<usize>, Range<usize>)> {
    let line_start = chars[..at]
        .iter()
        .rposition(|c| *c == '\n')
        .map_or(0, |i| i + 1);
    let line_end = chars[at..]
        .iter()
        .position(|c| *c == '\n')
        .map_or(chars.len(), |i| at + i);
    let open = (line_start..at).rev().find(|&i| chars[i] == '[')?;
    if chars[open..at].contains(&']') {
        return None;
    }
    let close = (at..line_end).find(|&i| chars[i] == ']')?;
    if chars[at..close].contains(&'[') || chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let paren = (close + 2..line_end).find(|&i| chars[i] == ')')?;
    Some((open..paren + 1, open + 1..close))
}

/// `markdown/create-link`.
pub fn create_link(text: &str, selection: Range<usize>) -> Edit {
    let chars: Vec<char> = text.chars().collect();
    let (start, end) = ordered(chars.len(), selection);
    if start == end {
        if let Some((whole, inner)) = link_at(&chars, start) {
            let text: String = chars[inner.clone()].iter().collect();
            let caret = start - 1;
            return Edit {
                range: whole,
                text,
                selection: caret..caret,
            };
        }
        return Edit {
            range: start..end,
            text: "[]()".into(),
            selection: start + 3..start + 3,
        };
    }
    let inner: String = chars[start..end].iter().collect();
    let caret = start + 1 + (end - start) + 2;
    Edit {
        range: start..end,
        text: format!("[{inner}]()"),
        selection: caret..caret,
    }
}

/// One edit per selection (several carets), as replacements to make
/// together and the selections after them, each moved past the edits
/// before it. `None` when two edits would overlap.
pub fn for_each(
    text: &str,
    selections: &[Range<usize>],
    edit: impl Fn(&str, Range<usize>) -> Edit,
) -> Option<(Replacements, Vec<Range<usize>>)> {
    let mut edits: Vec<Edit> = selections.iter().map(|s| edit(text, s.clone())).collect();
    edits.sort_by_key(|e| (e.range.start, e.range.end));
    if edits.windows(2).any(|w| w[0].range.end > w[1].range.start) {
        return None;
    }
    let mut shift: isize = 0;
    let mut after = Vec::with_capacity(edits.len());
    for e in &edits {
        let moved = |x: usize| (x as isize + shift).max(0) as usize;
        after.push(moved(e.selection.start)..moved(e.selection.end));
        shift += e.text.chars().count() as isize - e.range.len() as isize;
    }
    let replacements = edits.into_iter().map(|e| (e.range, e.text)).collect();
    Some((replacements, after))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Applies an edit and marks the selection after it with `[` `]`
    /// (one `|` when empty).
    fn apply(text: &str, e: &Edit) -> String {
        let chars: Vec<char> = text.chars().collect();
        let mut out: String = chars[..e.range.start].iter().collect();
        out.push_str(&e.text);
        out.extend(&chars[e.range.end..]);
        let mut chars: Vec<char> = out.chars().collect();
        if e.selection.is_empty() {
            chars.insert(e.selection.start, '|');
        } else {
            chars.insert(e.selection.end, '}');
            chars.insert(e.selection.start, '{');
        }
        chars.into_iter().collect()
    }

    /// `text` with the selection marked as [`apply`] marks it, run through `f`.
    fn run(marked: &str, f: impl Fn(&str, Range<usize>) -> Edit) -> String {
        let (text, sel) = if let Some(at) = marked.find('|') {
            let at_c = marked[..at].chars().count();
            (marked.replacen('|', "", 1), at_c..at_c)
        } else {
            let s = marked[..marked.find('{').unwrap()].chars().count();
            let e = marked[..marked.find('}').unwrap()].chars().count() - 1;
            (marked.replacen('{', "", 1).replacen('}', "", 1), s..e)
        };
        apply(&text, &f(&text, sel))
    }

    fn bold(m: &str) -> String {
        run(m, |t, s| toggle_wrap(t, s, "**"))
    }
    fn italic(m: &str) -> String {
        run(m, toggle_italic)
    }

    /// The cases read off Fleet (`docs/fleet-probe.md`).
    #[test]
    fn bold_as_fleet_does_it() {
        assert_eq!(bold("alpha {beta} gamma"), "alpha **{beta}** gamma");
        assert_eq!(bold("alpha **{beta}** gamma"), "alpha {beta} gamma");
        assert_eq!(bold("{alpha beta gamma}"), "**{alpha beta gamma}**");
        // No selection: the pair at the caret, inside a word or markers too.
        assert_eq!(bold("alpha be|ta gamma"), "alpha be**|**ta gamma");
        assert_eq!(bold("alpha | gamma"), "alpha **|** gamma");
        assert_eq!(bold("alpha **be|ta** gamma"), "alpha **be**|**ta** gamma");
        // Kept from the old estimates: markers selected with the text.
        assert_eq!(bold("a {**bc**} d"), "a {bc} d");
        assert_eq!(bold("{***x***}"), "{*x*}");
    }

    #[test]
    fn italic_is_an_underscore_and_takes_either_off() {
        assert_eq!(italic("alpha {beta} gamma"), "alpha _{beta}_ gamma");
        assert_eq!(italic("alpha *{beta}* gamma"), "alpha {beta} gamma");
        assert_eq!(italic("alpha _{beta}_ gamma"), "alpha {beta} gamma");
        assert_eq!(italic("alpha {beta gamma}"), "alpha _{beta gamma}_");
        // No selection: `_` between spaces, `*` inside a word (Fleet's).
        assert_eq!(italic("alpha | gamma"), "alpha _|_ gamma");
        assert_eq!(italic("alpha be|ta gamma"), "alpha be*|*ta gamma");
        assert_eq!(italic("_b|eta_"), "_b*|*eta_");
        assert_eq!(italic("*b|eta*"), "*b*|*eta*");
        assert_eq!(italic("**|beta**"), "***|*beta**");
        // `**x**` is bold: italic goes around it.
        assert_eq!(italic("**{x}**"), "**_{x}_**");
    }

    #[test]
    fn strikethrough_and_multibyte() {
        assert_eq!(
            run("é {ü} ö", |t, s| toggle_wrap(t, s, "~~")),
            "é ~~{ü}~~ ö"
        );
        assert_eq!(run("~~{ü}~~", |t, s| toggle_wrap(t, s, "~~")), "{ü}");
        assert_eq!(
            run("~~b|eta~~", |t, s| toggle_wrap(t, s, "~~")),
            "~~b~~|~~eta~~"
        );
    }

    #[test]
    fn code_inline_or_fenced() {
        assert_eq!(
            run("alpha {beta} gamma", create_code),
            "alpha `{beta}` gamma"
        );
        assert_eq!(
            run("alpha `{beta}` gamma", create_code),
            "alpha {beta} gamma"
        );
        assert_eq!(run("{one two}", create_code), "`{one two}`");
        assert_eq!(run("alpha be|ta", create_code), "alpha be`|`ta");
        assert_eq!(run("`b|eta`", create_code), "`b`|`eta`");
        // Whole lines are fenced; a selection inside lines gets its own.
        assert_eq!(
            run("x\n{one two\nthree four}\ny", create_code),
            "x\n```\n{one two\nthree four}\n```\ny"
        );
        assert_eq!(
            run("two {three\nfour f}ive", create_code),
            "two \n```\n{three\nfour f}\n```\nive"
        );
    }

    #[test]
    fn links() {
        assert_eq!(
            run("alpha {beta} gamma", create_link),
            "alpha [beta](|) gamma"
        );
        // A URL is text like any other.
        assert_eq!(
            run("see {https://x.org} now", create_link),
            "see [https://x.org](|) now"
        );
        assert_eq!(run("alpha be|ta", create_link), "alpha be[](|)ta");
        // A caret in a link's text takes the link off.
        assert_eq!(
            run("alpha [be|ta]() gamma", create_link),
            "alpha be|ta gamma"
        );
        assert_eq!(run("a [x|](u) b", create_link), "a x| b");
        assert_eq!(run("a [x] |b", create_link), "a [x] [](|)b");
    }

    #[test]
    fn every_caret_gets_its_edit() {
        let text = "alpha beta gamma\nalpha beta gamma\n";
        let (edits, after) =
            for_each(text, &[8..8, 25..25], |t, s| toggle_wrap(t, s, "**")).unwrap();
        assert_eq!(edits, vec![(8..8, "****".into()), (25..25, "****".into())]);
        assert_eq!(after, vec![10..10, 31..31]);
        // Overlapping edits are refused.
        assert!(for_each("a b", &[0..1, 0..1], |t, s| toggle_wrap(t, s, "**")).is_none());
    }
}
