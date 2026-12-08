//! M12: the author as code vision (`weep.editor.showCodeAuthor`, WEEP's own
//! key: Fleet's code vision names no author). Over a declaration the
//! IDEs name who wrote it; WEEP lays that name into the declaration's code
//! vision row: one more entry after the server's lenses when a server's
//! lens is on the line, else a row of its own. The rows need no server:
//! the declarations are the syntax outline's (functions, methods, types),
//! the lines git's blame of the file, run once per file off the main
//! thread and kept per document, HEAD and the file's modification time
//! (`workspace/authors.rs`). A click on the entry toggles the blame column
//! (`git/toggle-blame`).
//!
//! Plain functions, tested without gpui; the rule that picks the author is
//! `weep_git::code_author`.

use std::ops::Range;
use weep_git::BlameLine;
use weep_syntax::SymbolKind;
use weep_text::Edit;

/// The command id an author entry carries: a click on it is the blame
/// column's own action, Fleet's id.
pub const COMMAND: &str = "git/toggle-blame";

/// Whether a symbol of `kind` gets an author entry: the declarations the
/// IDEs give one (the live probe, section 8: RustRover's `mod`, trait,
/// struct, `impl`, fn, method, const, enum; WebStorm's class, interface,
/// function, method, const, enum), and their likes (static, type alias,
/// macro); not fields, variants, keys, tables or headings.
pub fn is_declaration(kind: SymbolKind) -> bool {
    matches!(
        kind,
        SymbolKind::Function
            | SymbolKind::Method
            | SymbolKind::Struct
            | SymbolKind::Class
            | SymbolKind::Enum
            | SymbolKind::Trait
            | SymbolKind::Impl
            | SymbolKind::Module
            | SymbolKind::Constant
            | SymbolKind::Static
            | SymbolKind::Type
            | SymbolKind::Macro
    )
}

/// For each row of the current text, the blame line it came from: each
/// blamed line's start (a char offset in the text the blame was read
/// against) moved through the edits made since. A row no blamed line
/// reaches (typed since) has none: it is the user's uncommitted work.
pub fn rows_blamed(
    starts: &[usize],
    edits: &[Edit],
    rows: usize,
    row_of: impl Fn(usize) -> usize,
) -> Vec<Option<usize>> {
    // A line's start stays with its text: text inserted right at it (a
    // line typed above, Enter at a row's start) goes before it.
    let follow = |o: usize, e: &Edit| {
        if e.old_len == 0 && o == e.offset {
            o + e.new_len
        } else {
            e.adjust(o)
        }
    };
    let mut out = vec![None; rows];
    let mut at: Vec<Option<usize>> = vec![None; rows];
    for (ix, start) in starts.iter().enumerate() {
        let moved = edits.iter().fold(*start, &follow);
        let row = row_of(moved);
        if let (Some(slot), Some(was)) = (out.get_mut(row), at.get_mut(row)) {
            // Two starts on one row: a deleted line's collapses onto the
            // next one's (the same offset), and the later line is the one
            // left; two lines joined keep the first's.
            if slot.is_none() || *was == Some(moved) {
                *slot = Some(ix);
                *was = Some(moved);
            }
        }
    }
    out
}

/// The author entries of a text: for each declaration (its rows and the
/// char offset its entry hangs on), the label of who wrote its lines, in
/// the order given; one per row, the outermost declaration's. A row the
/// blame does not reach is uncommitted work. None at all when the blame is
/// empty (git could not blame the file: untracked, or no commit yet).
pub fn entries(
    declarations: &[(Range<usize>, usize)],
    blamed: &[Option<usize>],
    lines: &[BlameLine],
) -> Vec<(usize, usize, String)> {
    let mut out: Vec<(usize, usize, String)> = Vec::new();
    if lines.is_empty() {
        return out;
    }
    for (rows, offset) in declarations {
        if out.iter().any(|(row, _, _)| *row == rows.start) {
            continue;
        }
        let of_rows = blamed
            .get(rows.start..rows.end.min(blamed.len()))
            .unwrap_or_default()
            .iter()
            .map(|ix| ix.and_then(|ix| lines.get(ix)));
        if let Some(author) = weep_git::code_author(of_rows) {
            out.push((rows.start, *offset, author.label()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(author: &str) -> BlameLine {
        BlameLine {
            short_id: "abc1234".into(),
            author: author.into(),
            date: "2026-01-01T00:00".into(),
            tz: "+0000".into(),
            summary: String::new(),
            uncommitted: author.is_empty(),
            time: 0,
        }
    }

    fn edit(offset: usize, old_len: usize, new_len: usize) -> Edit {
        Edit {
            version: 0,
            offset,
            old_len,
            new_len,
        }
    }

    /// "ab\ncd\nef\n": rows start at 0, 3, 6 (and 9, the empty last).
    fn row_of(text: &str) -> impl Fn(usize) -> usize + '_ {
        move |offset| text.chars().take(offset).filter(|c| *c == '\n').count()
    }

    #[test]
    fn blamed_rows_follow_the_edits() {
        let starts = [0, 3, 6];
        assert_eq!(
            rows_blamed(&starts, &[], 4, row_of("ab\ncd\nef\n")),
            [Some(0), Some(1), Some(2), None]
        );
        // A line typed after the first: "ab\nnew\ncd\nef\n".
        let typed = [edit(3, 0, 4)];
        assert_eq!(
            rows_blamed(&starts, &typed, 5, row_of("ab\nnew\ncd\nef\n")),
            [Some(0), None, Some(1), Some(2), None]
        );
        // The second line deleted: "ab\nef\n".
        let deleted = [edit(3, 3, 0)];
        assert_eq!(
            rows_blamed(&starts, &deleted, 3, row_of("ab\nef\n")),
            [Some(0), Some(2), None]
        );
        // Enter at the end of the first line, then a word: "ab\nnew\ncd\nef\n".
        let entered = [edit(2, 0, 1), edit(3, 0, 3)];
        assert_eq!(
            rows_blamed(&starts, &entered, 5, row_of("ab\nnew\ncd\nef\n")),
            [Some(0), None, Some(1), Some(2), None]
        );
        // The first two lines joined: "abcd\nef\n".
        let joined = [edit(2, 1, 0)];
        assert_eq!(
            rows_blamed(&starts, &joined, 3, row_of("abcd\nef\n")),
            [Some(0), Some(2), None]
        );
    }

    #[test]
    fn each_declaration_is_named_by_its_lines() {
        let lines = [
            line("Ada Quill"),
            line("Ada Quill"),
            line("Bo Marsh"),
            line(""),
            line(""),
        ];
        let blamed = [Some(0), Some(1), Some(2), Some(3), Some(4), None];
        let declarations = [
            (0..3, 0),
            // A method on the struct's first row: the struct's entry stays.
            (0..1, 4),
            (2..3, 20),
            // Only uncommitted lines, one typed since the blame.
            (3..6, 30),
        ];
        assert_eq!(
            entries(&declarations, &blamed, &lines),
            [
                (0, 0, "Ada Quill +1".to_string()),
                (2, 20, "Bo Marsh".to_string()),
                (3, 30, "new *".to_string()),
            ]
        );
        assert!(entries(&[(9..12, 0)], &blamed, &lines).is_empty());
        // A file git could not blame shows nothing.
        assert!(entries(&declarations, &[None; 6], &[]).is_empty());
    }

    #[test]
    fn only_functions_and_types_are_declarations() {
        assert!(is_declaration(SymbolKind::Function));
        assert!(is_declaration(SymbolKind::Struct));
        assert!(is_declaration(SymbolKind::Impl));
        assert!(!is_declaration(SymbolKind::Field));
        assert!(is_declaration(SymbolKind::Constant));
        assert!(is_declaration(SymbolKind::Module));
        assert!(!is_declaration(SymbolKind::Variant));
        assert!(!is_declaration(SymbolKind::Heading));
        assert!(!is_declaration(SymbolKind::Key));
    }
}
