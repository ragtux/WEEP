//! A formatter's output as edits of the text it was given. A tool answers
//! with the whole new text; replacing the whole document would send every
//! caret to its end and drop folds and marks. The edits here touch only
//! what changed: a line diff first (`weep_git::diff_lines`, Myers'), then
//! within each changed run of lines a diff of its chars by the same
//! algorithm, so a caret between two chars that both texts keep stays
//! between them.

use std::borrow::Cow;
use std::ops::Range;
use weep_git::{diff_lines, LineOp};

/// A tool's answer as the buffer holds text: CRLF endings made LF (the
/// buffer keeps LF and writes the file's ending on save), and whether the
/// tool chose CRLF, which the caller then sets as the file's ending. An LF
/// answer chooses nothing: the tool was given LF.
pub fn tool_text(new: &str) -> (Cow<'_, str>, bool) {
    (weep_text::normalise_endings(new), new.contains("\r\n"))
}

/// The edits that turn `old` into `new`: char ranges of `old` with their
/// replacements, in order and not overlapping. None when they are equal.
pub fn minimal_edits(old: &str, new: &str) -> Vec<(Range<usize>, String)> {
    if old == new {
        return Vec::new();
    }
    let a: Vec<&str> = old.split_inclusive('\n').collect();
    let b: Vec<&str> = new.split_inclusive('\n').collect();
    // The char offset each old line starts at.
    let mut starts = Vec::with_capacity(a.len() + 1);
    let mut at = 0;
    for line in &a {
        starts.push(at);
        at += line.chars().count();
    }
    starts.push(at);
    let mut edits = Vec::new();
    // A run of changed lines: old lines [a0, a1), new lines [b0, b1).
    let flush = |a0: usize, a1: usize, b0: usize, b1: usize, edits: &mut Vec<_>| {
        if a0 == a1 && b0 == b1 {
            return;
        }
        let from: String = a[a0..a1].concat();
        let to: String = b[b0..b1].concat();
        for (range, text) in char_edits(&from, &to) {
            edits.push((starts[a0] + range.start..starts[a0] + range.end, text));
        }
    };
    // The ops cover both texts in order: what lies between two kept lines
    // is one changed run.
    let (mut a0, mut b0) = (0, 0);
    for op in diff_lines(&a, &b) {
        if let LineOp::Keep(i, j) = op {
            flush(a0, i, b0, j, &mut edits);
            a0 = i + 1;
            b0 = j + 1;
        }
    }
    flush(a0, a.len(), b0, b.len(), &mut edits);
    edits
}

/// The edits of one changed run, by a diff of its chars; past the diff's
/// limit, one replacement with the common head and tail left out.
fn char_edits(from: &str, to: &str) -> Vec<(Range<usize>, String)> {
    let a: Vec<char> = from.chars().collect();
    let b: Vec<char> = to.chars().collect();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    // The pending edit: where it starts in `a`, how far it reaches, what it puts.
    let mut open: Option<(usize, usize, String)> = None;
    let close = |open: &mut Option<(usize, usize, String)>, edits: &mut Vec<_>| {
        if let Some((start, end, text)) = open.take() {
            edits.push((start..end, text));
        }
    };
    // `at`: how far into `a` the ops have come.
    let mut at = 0;
    for op in diff_lines(&a, &b) {
        match op {
            LineOp::Keep(i, _) => {
                close(&mut open, &mut edits);
                at = i + 1;
            }
            LineOp::Remove(i) => {
                let e = open.get_or_insert((i, i, String::new()));
                e.1 = i + 1;
                at = i + 1;
            }
            LineOp::Add(j) => {
                let e = open.get_or_insert((at, at, String::new()));
                e.2.push(b[j]);
            }
        }
    }
    close(&mut open, &mut edits);
    // `diff_lines` gives up past its limit with every char removed and
    // added: one edit, which keeps the common ends.
    if edits.len() == 1 && edits[0].0 == (0..a.len()) && !a.is_empty() && !b.is_empty() {
        let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let tail = a[head..]
            .iter()
            .rev()
            .zip(b[head..].iter().rev())
            .take_while(|(x, y)| x == y)
            .count();
        return vec![(
            head..a.len() - tail,
            b[head..b.len() - tail].iter().collect(),
        )];
    }
    edits
}

/// `edits` applied to `text` (for tests, and for a caller that wants the
/// result without a buffer).
pub fn apply(text: &str, edits: &[(Range<usize>, String)]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    for (range, insert) in edits {
        out.extend(&chars[at..range.start]);
        out.push_str(insert);
        at = range.end;
    }
    out.extend(&chars[at..]);
    out
}

/// A char offset moved through `edits` as the editor moves a caret: after
/// an edit it shifts by the edit's change of length, inside one it goes to
/// the edit's end (tests: where a caret lands).
pub fn moved(offset: usize, edits: &[(Range<usize>, String)]) -> usize {
    let mut delta: isize = 0;
    for (range, insert) in edits {
        let len = insert.chars().count() as isize;
        if offset < range.start {
            break;
        }
        if offset >= range.end {
            delta += len - (range.end - range.start) as isize;
        } else {
            return (range.start as isize + delta + len) as usize;
        }
    }
    (offset as isize + delta) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(old: &str, new: &str) -> Vec<(Range<usize>, String)> {
        let edits = minimal_edits(old, new);
        assert_eq!(apply(old, &edits), new, "{edits:?}");
        for pair in edits.windows(2) {
            assert!(pair[0].0.end <= pair[1].0.start, "{edits:?}");
        }
        edits
    }

    #[test]
    fn equal_texts_need_no_edit() {
        assert!(minimal_edits("a\nb\n", "a\nb\n").is_empty());
    }

    #[test]
    fn a_reformatted_line_changes_only_its_spaces() {
        let old = "function f() {\n   const   s =largest( [ 1,2 ] )\n  return s\n}\n";
        let new = "function f() {\n  const s = largest([1, 2]);\n  return s;\n}\n";
        let edits = check(old, new);
        // Every edit is small: spaces, a bracket's space, a semicolon.
        assert!(
            edits.iter().all(|(r, t)| r.len() <= 3 && t.len() <= 2),
            "{edits:?}"
        );
        // A caret inside `largest` stays inside it.
        let at = old.find("rgest").unwrap();
        let caret = old[..at].chars().count();
        let after = moved(caret, &edits);
        assert_eq!(&new[after..after + 5], "rgest");
    }

    #[test]
    fn lines_added_and_removed_keep_the_rest() {
        let old = "a\nb\nc\nd\n";
        let edits = check(old, "a\nc\nX\nd\n");
        // `a`, `c` and `d` are not touched.
        let d = old.find('d').unwrap();
        assert_eq!(moved(d, &edits), "a\nc\nX\n".len());
        check("", "x\n");
        check("x\n", "");
        check("no newline", "no newline\n");
        check("a\r\nb", "a\nb\n");
        check("ünï\ncödé\n", "ünï\n  cödé\n");
    }

    #[test]
    fn a_tools_crlf_answer_becomes_the_files_ending_not_carriage_returns() {
        // The buffer holds LF; a tool told to write CRLF (`endOfLine`)
        // answers with it. The edit must not put `\r` into the buffer.
        let old = "let a = 1\nlet b = 2\n";
        let (new, crlf) = tool_text("let a = 1;\r\nlet b = 2;\r\n");
        assert!(crlf);
        let edits = check(old, &new);
        assert!(edits.iter().all(|(_, t)| !t.contains('\r')), "{edits:?}");
        assert_eq!(apply(old, &edits), "let a = 1;\nlet b = 2;\n");
        // An LF answer says nothing about the file's ending.
        let (new, crlf) = tool_text("a\n");
        assert_eq!((new.as_ref(), crlf), ("a\n", false));
    }

    #[test]
    fn a_large_change_falls_back_to_one_trimmed_edit() {
        let old: String = (0..3000)
            .map(|i| if i % 2 == 0 { 'a' } else { 'b' })
            .collect();
        let new: String = (0..3000)
            .map(|i| if i % 3 == 0 { 'c' } else { 'a' })
            .collect();
        check(&old, &new);
    }
}
