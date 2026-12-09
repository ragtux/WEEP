//! A rope-backed text buffer with a linear undo history.

use crate::indent::Indent;
use ropey::Rope;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::ops::Range;

/// A row and a column, both zero-based; the column counts chars, not bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Point {
    pub row: usize,
    pub column: usize,
}

impl Point {
    pub fn new(row: usize, column: usize) -> Self {
        Point { row, column }
    }
}

/// One replacement: `removed` was taken out at `offset` and `inserted` put in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub offset: usize,
    pub removed: String,
    pub inserted: String,
}

/// An undo step: the changes applied in order, with the selections to
/// restore on either side, as `(anchor, head)` char offsets, the primary
/// first. Empty when the step was not made through a cursor (a trim on
/// save): the cursor then keeps its own, moved past the change.
#[derive(Clone, Debug, Default)]
pub(crate) struct Transaction {
    pub changes: Vec<Change>,
    pub before: Vec<(usize, usize)>,
    pub after: Vec<(usize, usize)>,
}

/// One applied change as positions only, for a view that holds offsets into
/// the buffer (its selection) and must move them after someone else's edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edit {
    /// The buffer's version once this edit was applied.
    pub version: u64,
    pub offset: usize,
    pub old_len: usize,
    pub new_len: usize,
}

impl Edit {
    /// Where `pos` lands after this edit: shifted when it lay after the
    /// replaced range, pulled to the replacement's end when it lay inside.
    pub fn adjust(&self, pos: usize) -> usize {
        if pos <= self.offset {
            pos
        } else if pos >= self.offset + self.old_len {
            pos - self.old_len + self.new_len
        } else {
            self.offset + self.new_len
        }
    }
}

/// What a char is to what is beside it; the text's ends are blank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharKind {
    /// A space, a tab, a line break.
    Blank,
    /// A letter, a digit or `_`.
    Word,
    Other,
}

impl CharKind {
    fn of(c: Option<char>) -> CharKind {
        match c {
            Some(c) if c.is_alphanumeric() || c == '_' => CharKind::Word,
            Some(c) if !c.is_whitespace() => CharKind::Other,
            _ => CharKind::Blank,
        }
    }
}

/// Some text by its chars: its first, its last, and what all of them are
/// (`Other` when they differ).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub first: CharKind,
    pub last: CharKind,
    pub all: CharKind,
}

impl Piece {
    /// `None` without any text.
    fn of(text: &str) -> Option<Piece> {
        let mut kinds = text.chars().map(|c| CharKind::of(Some(c)));
        let first = kinds.next()?;
        let mut piece = Piece {
            first,
            last: first,
            all: first,
        };
        for kind in kinds {
            piece.last = kind;
            if kind != first {
                piece.all = CharKind::Other;
            }
        }
        Some(piece)
    }
}

/// What an [`Edit`] says nothing about: what its text and the chars on
/// either side of it are. An undo or a redo puts text back that may belong
/// to either side, where typed text belongs to the caret's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditText {
    pub removed: Option<Piece>,
    pub inserted: Option<Piece>,
    pub before: CharKind,
    pub after: CharKind,
    /// An undo or a redo.
    pub history: bool,
}

/// A place as a parser counts it: rows end at `\n` only (not at the other
/// breaks a rope's lines end at), and the column counts bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct BytePoint {
    pub row: usize,
    pub column: usize,
}

/// An [`Edit`] in bytes and [`BytePoint`]s: what an incremental parser is
/// told (tree-sitter's `InputEdit`). `start` and `old_end` are in the text
/// before the edit, `new_end` in the text after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteEdit {
    /// The buffer's version once this edit was applied.
    pub version: u64,
    pub start_byte: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    pub start: BytePoint,
    pub old_end: BytePoint,
    pub new_end: BytePoint,
}

/// How many recent edits a buffer remembers for views that catch up late.
const EDIT_LOG: usize = 512;

/// The text, its undo and redo stacks, and whether it differs from what was
/// last saved. One buffer may be shown by several views (the splits), each
/// with its own cursor, so nothing here belongs to a view.
#[derive(Clone, Debug)]
pub struct Buffer {
    rope: Rope,
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
    /// Bumped on every change.
    version: u64,
    /// The text as last saved (or opened): a rope clone shares its nodes.
    saved: Rope,
    /// The text differs from `saved`. M10: decided by the text, not by a
    /// count of edits, so undoing back to the saved text (or redoing to it
    /// after a save in the middle of the history) is clean again.
    dirty: bool,
    /// The last `EDIT_LOG` changes, oldest first, for `edits_since` (and
    /// in bytes for `byte_edits_since`).
    edits: VecDeque<(Edit, EditText, ByteEdit)>,
    /// The text holds (or held) a line break other than `\n`, where the
    /// rope's rows are not a parser's: [`BytePoint`]s are then counted.
    odd_breaks: bool,
    /// The line ending the file came with, written back on save.
    crlf: bool,
    /// How this document indents: the width of a level and tab stop, and
    /// whether a level is written as a tab. Every edit command reads it.
    pub indent: Indent,
}

/// A file's text as a [`Buffer`] opens it: CRLF endings become LF (a lone
/// CR stays). Offsets into a file that is not open count in this text.
pub fn normalise_endings(text: &str) -> Cow<'_, str> {
    if text.contains("\r\n") {
        text.replace("\r\n", "\n").into()
    } else {
        text.into()
    }
}

/// A line break of the rope's other than `\n` (`\r\n` arrives as `\n`).
fn is_odd_break(c: char) -> bool {
    matches!(
        c,
        '\r' | '\u{0B}' | '\u{0C}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

fn has_odd_breaks(rope: &Rope) -> bool {
    rope.chunks().any(|c| c.contains(is_odd_break))
}

/// The parser point of `byte`, counting the `\n` before it.
fn counted_point(rope: &Rope, byte: usize) -> BytePoint {
    let mut row = 0;
    let mut line_start = 0;
    let mut at = 0;
    for chunk in rope.byte_slice(..byte).chunks() {
        for (i, b) in chunk.bytes().enumerate() {
            if b == b'\n' {
                row += 1;
                line_start = at + i + 1;
            }
        }
        at += chunk.len();
    }
    BytePoint {
        row,
        column: byte - line_start,
    }
}

impl Default for Buffer {
    fn default() -> Self {
        Buffer::new("")
    }
}

impl Buffer {
    /// A buffer holding `text`. CRLF endings are normalised to LF in memory
    /// and remembered, so a Windows file is written back as it came.
    pub fn new(text: &str) -> Self {
        let crlf = text.contains("\r\n");
        let rope = Rope::from_str(&normalise_endings(text));
        Buffer {
            saved: rope.clone(),
            odd_breaks: has_odd_breaks(&rope),
            rope,
            undo: Vec::new(),
            redo: Vec::new(),
            version: 0,
            dirty: false,
            edits: VecDeque::new(),
            crlf,
            indent: Indent::default(),
        }
    }

    /// Replaces the whole text (a reload from disk), as one undo step. Only
    /// what differs is replaced: the start and the end the two texts share
    /// stay, and with them the carets, the breakpoints and the run icons on
    /// them (a reload once put every caret at the file's end).
    pub fn set_text(&mut self, text: &str) {
        let old: Vec<char> = self.rope.chars().collect();
        let new: Vec<char> = text.chars().collect();
        let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let room = old.len().min(new.len()) - prefix;
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(room)
            .take_while(|(a, b)| a == b)
            .count();
        let removed = prefix..old.len() - suffix;
        let inserted: String = new[prefix..new.len() - suffix].iter().collect();
        if removed.is_empty() && inserted.is_empty() {
            return;
        }
        let mut tx = Transaction {
            before: vec![(prefix, prefix)],
            after: vec![(prefix, prefix)],
            ..Default::default()
        };
        self.replace_in(&mut tx, removed, &inserted);
        self.push_transaction(tx);
    }

    pub fn set_indent(&mut self, indent: Indent) {
        self.indent = indent;
    }

    /// Which line ending the file is written with (`editor/change-line-endings`).
    pub fn set_crlf(&mut self, crlf: bool) {
        self.crlf = crlf;
    }

    /// Removes the spaces and tabs at the end of every line except the rows
    /// in `keep_rows` (the ones holding a caret, which Fleet leaves alone),
    /// as one undo step. Whether anything changed.
    pub fn trim_trailing_whitespace(&mut self, keep_rows: &[usize]) -> bool {
        let mut tx = Transaction::default();
        // Bottom up, so the offsets of rows not yet visited stay valid.
        for row in (0..self.line_count()).rev() {
            if keep_rows.contains(&row) {
                continue;
            }
            let line = self.rope.line(row);
            let len = self.line_len(row);
            let trailing = (0..len)
                .rev()
                .take_while(|&i| matches!(line.char(i), ' ' | '\t'))
                .count();
            if trailing > 0 {
                let end = self.rope.line_to_char(row) + len;
                self.replace_in(&mut tx, end - trailing..end, "");
            }
        }
        let changed = !tx.changes.is_empty();
        self.push_transaction(tx);
        changed
    }

    /// Adds the line break a non-empty file is missing at its end, as one
    /// undo step. Whether it was missing.
    pub fn ensure_final_newline(&mut self) -> bool {
        let len = self.rope.len_chars();
        if len == 0 || self.rope.char(len - 1) == '\n' {
            return false;
        }
        let mut tx = Transaction::default();
        self.replace_in(&mut tx, len..len, "\n");
        self.push_transaction(tx);
        true
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    /// The whole text with the file's own line endings, for writing out.
    pub fn text_for_file(&self) -> String {
        let text = self.rope.to_string();
        if self.crlf {
            text.replace('\n', "\r\n")
        } else {
            text
        }
    }

    /// The whole text with LF endings.
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn uses_crlf(&self) -> bool {
        self.crlf
    }

    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    /// The number of rows, counting the empty row after a trailing newline.
    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    /// Row `row`'s text without its line break.
    pub fn line(&self, row: usize) -> String {
        let line = self.rope.line(row);
        let len = self.line_len(row);
        line.slice(..len).to_string()
    }

    /// The chars in row `row` before its line break.
    pub fn line_len(&self, row: usize) -> usize {
        let line = self.rope.line(row);
        let mut len = line.len_chars();
        if len > 0 && line.char(len - 1) == '\n' {
            len -= 1;
        }
        len
    }

    /// The chars of the longest row, its line break left out: how far a
    /// view without soft wrap scrolls sideways. One pass over the rows.
    pub fn longest_line(&self) -> usize {
        self.rope
            .lines()
            .map(|line| {
                let len = line.len_chars();
                if len > 0 && line.char(len - 1) == '\n' {
                    len - 1
                } else {
                    len
                }
            })
            .max()
            .unwrap_or(0)
    }

    pub fn line_to_char(&self, row: usize) -> usize {
        self.rope.line_to_char(row)
    }

    pub fn line_to_byte(&self, row: usize) -> usize {
        self.rope.line_to_byte(row)
    }

    /// The row `byte` is in, the last one past the end.
    pub fn byte_to_row(&self, byte: usize) -> usize {
        self.rope.byte_to_line(byte.min(self.rope.len_bytes()))
    }

    pub fn char_to_byte(&self, offset: usize) -> usize {
        self.rope.char_to_byte(offset)
    }

    pub fn byte_to_char(&self, byte: usize) -> usize {
        self.rope.byte_to_char(byte)
    }

    pub fn char_at(&self, offset: usize) -> Option<char> {
        (offset < self.rope.len_chars()).then(|| self.rope.char(offset))
    }

    pub fn slice(&self, range: Range<usize>) -> String {
        self.rope.slice(range).to_string()
    }

    pub fn offset_to_point(&self, offset: usize) -> Point {
        let offset = offset.min(self.rope.len_chars());
        let row = self.rope.char_to_line(offset);
        Point::new(row, offset - self.rope.line_to_char(row))
    }

    /// The offset of `point`, with the row clamped to the text and the
    /// column clamped to the row's length.
    pub fn point_to_offset(&self, point: Point) -> usize {
        let row = point.row.min(self.line_count().saturating_sub(1));
        let column = point.column.min(self.line_len(row));
        self.rope.line_to_char(row) + column
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.rope.clone();
        self.dirty = false;
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// The edits applied after `version`, oldest first, or `None` when
    /// `version` is older than the log remembers (the caller then clamps).
    pub fn edits_since(&self, version: u64) -> Option<Vec<Edit>> {
        let edits = self.edits_with_text_since(version)?;
        Some(edits.into_iter().map(|(edit, _)| edit).collect())
    }

    /// `edits_since`, each edit with what its text was.
    pub fn edits_with_text_since(&self, version: u64) -> Option<Vec<(Edit, EditText)>> {
        if version >= self.version {
            return Some(Vec::new());
        }
        let (first, _, _) = self.edits.front()?;
        if first.version > version + 1 {
            return None;
        }
        Some(
            self.edits
                .iter()
                .filter(|(e, _, _)| e.version > version)
                .map(|(e, t, _)| (*e, *t))
                .collect(),
        )
    }

    /// `edits_since` in bytes and parser points, oldest first: what a
    /// syntax tree of version `version` is told to catch up incrementally.
    pub fn byte_edits_since(&self, version: u64) -> Option<Vec<ByteEdit>> {
        if version >= self.version {
            return Some(Vec::new());
        }
        let (first, _, _) = self.edits.front()?;
        if first.version > version + 1 {
            return None;
        }
        Some(
            self.edits
                .iter()
                .filter(|(e, _, _)| e.version > version)
                .map(|(_, _, b)| *b)
                .collect(),
        )
    }

    /// The byte at char `offset` and its parser point.
    fn byte_point(&self, offset: usize) -> (usize, BytePoint) {
        let byte = self.rope.char_to_byte(offset);
        if !self.odd_breaks {
            let row = self.rope.byte_to_line(byte);
            let column = byte - self.rope.line_to_byte(row);
            return (byte, BytePoint { row, column });
        }
        (byte, counted_point(&self.rope, byte))
    }

    /// Applies one change to the rope, without touching history.
    fn apply(&mut self, change: &Change, history: bool) {
        let old_len = change.removed.chars().count();
        let new_len = change.inserted.chars().count();
        if !self.odd_breaks && change.inserted.contains(is_odd_break) {
            self.odd_breaks = true;
        }
        let (start_byte, start) = self.byte_point(change.offset);
        let (old_end_byte, old_end) = self.byte_point(change.offset + old_len);
        let before = change.offset.checked_sub(1);
        let text = EditText {
            removed: Piece::of(&change.removed),
            inserted: Piece::of(&change.inserted),
            before: CharKind::of(before.and_then(|at| self.char_at(at))),
            after: CharKind::of(self.char_at(change.offset + old_len)),
            history,
        };
        if !change.removed.is_empty() {
            self.rope.remove(change.offset..change.offset + old_len);
        }
        if !change.inserted.is_empty() {
            self.rope.insert(change.offset, &change.inserted);
        }
        self.version += 1;
        // Texts of another length differ without a look at them.
        self.dirty = self.rope.len_bytes() != self.saved.len_bytes() || self.rope != self.saved;
        if self.edits.len() == EDIT_LOG {
            self.edits.pop_front();
        }
        let edit = Edit {
            version: self.version,
            offset: change.offset,
            old_len,
            new_len,
        };
        let (new_end_byte, new_end) = self.byte_point(change.offset + new_len);
        let bytes = ByteEdit {
            version: self.version,
            start_byte,
            old_end_byte,
            new_end_byte,
            start,
            old_end,
            new_end,
        };
        self.edits.push_back((edit, text, bytes));
    }

    /// Replaces `range` with `text`, recording the change into `tx`.
    pub(crate) fn replace_in(&mut self, tx: &mut Transaction, range: Range<usize>, text: &str) {
        let removed = self.rope.slice(range.clone()).to_string();
        let change = Change {
            offset: range.start,
            removed,
            inserted: text.to_string(),
        };
        self.apply(&change, false);
        tx.changes.push(change);
    }

    pub(crate) fn push_transaction(&mut self, tx: Transaction) {
        if tx.changes.is_empty() {
            return;
        }
        self.undo.push(tx);
        self.redo.clear();
    }

    /// The last transaction, for grouping consecutive typing into it.
    pub(crate) fn last_transaction_mut(&mut self) -> Option<&mut Transaction> {
        self.undo.last_mut()
    }

    /// Reverts the last transaction; returns the selections to restore (the
    /// primary first; empty when the step recorded none).
    pub(crate) fn undo(&mut self) -> Option<Vec<(usize, usize)>> {
        let tx = self.undo.pop()?;
        for change in tx.changes.iter().rev() {
            let inverse = Change {
                offset: change.offset,
                removed: change.inserted.clone(),
                inserted: change.removed.clone(),
            };
            self.apply(&inverse, true);
        }
        let before = tx.before.clone();
        self.redo.push(tx);
        Some(before)
    }

    pub(crate) fn redo(&mut self) -> Option<Vec<(usize, usize)>> {
        let tx = self.redo.pop()?;
        for change in &tx.changes {
            self.apply(change, true);
        }
        let after = tx.after.clone();
        self.undo.push(tx);
        Some(after)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// How many steps the undo stack holds. An undo lowers it by one and
    /// nothing else does, so a caller that keeps something per step (the
    /// app's breakpoints a step deleted) can tell an undo of step `n - 1`
    /// from any other edit.
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Makes every undo step above `depth` (an [`Buffer::undo_depth`] taken
    /// earlier) one step: their changes in order, the selections before the
    /// first and after the last. For a command made of several edits that
    /// one undo takes back whole (a modal editor's change and the typing
    /// after it). Nothing happens with one step or none above `depth`.
    pub fn merge_undo_steps(&mut self, depth: usize) {
        if self.undo.len() <= depth + 1 {
            return;
        }
        let mut steps = self.undo.split_off(depth);
        let mut merged = steps.remove(0);
        for step in steps {
            if merged.before.is_empty() {
                merged.before = step.before;
            }
            merged.changes.extend(step.changes);
            if !step.after.is_empty() {
                merged.after = step.after;
            }
        }
        self.undo.push(merged);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merged_steps_undo_as_one() {
        let mut b = Buffer::new("abc");
        let mut tx = Transaction::default();
        b.replace_in(&mut tx, 0..0, "x");
        b.push_transaction(tx);
        let depth = b.undo_depth();
        for (at, text) in [(1, "1"), (2, "2"), (3, "3")] {
            let mut tx = Transaction {
                before: vec![(at, at)],
                after: vec![(at + 1, at + 1)],
                ..Default::default()
            };
            b.replace_in(&mut tx, at..at, text);
            b.push_transaction(tx);
        }
        assert_eq!(b.text(), "x123abc");
        b.merge_undo_steps(depth);
        assert_eq!(b.undo_depth(), depth + 1);
        assert_eq!(b.undo(), Some(vec![(1, 1)]));
        assert_eq!(b.text(), "xabc");
        assert_eq!(b.redo(), Some(vec![(4, 4)]));
        assert_eq!(b.text(), "x123abc");
        // One step above the depth, or none, stays as it is.
        let depth = b.undo_depth();
        b.merge_undo_steps(depth);
        b.merge_undo_steps(depth - 1);
        assert_eq!(b.undo_depth(), depth);
    }

    #[test]
    fn set_text_replaces_only_what_differs() {
        // A line added at the end on disk: a caret on line 4 stays there.
        let mut b = Buffer::new("fn main() {\n    let a = 1;\n}\n");
        let v = b.version();
        b.set_text("fn main() {\n    let a = 1;\n}\n// more\n");
        let edits = b.edits_since(v).unwrap();
        assert_eq!(edits.len(), 1);
        assert_eq!(
            (edits[0].offset, edits[0].old_len, edits[0].new_len),
            (29, 0, 8)
        );
        assert_eq!(edits[0].adjust(16), 16);
        // Repeated chars where the texts meet are not counted twice.
        let mut b = Buffer::new("aaa");
        let v = b.version();
        b.set_text("aaaa");
        let e = &b.edits_since(v).unwrap()[0];
        assert_eq!((e.offset, e.old_len, e.new_len), (3, 0, 1));
        b.set_text("b");
        assert_eq!(b.text(), "b");
        // The same text is no edit; undo brings the old one back.
        let v = b.version();
        b.set_text("b");
        assert_eq!(b.version(), v);
        b.undo();
        assert_eq!(b.text(), "aaaa");
    }

    #[test]
    fn the_longest_line_is_counted_without_its_break() {
        assert_eq!(Buffer::new("").longest_line(), 0);
        assert_eq!(Buffer::new("ab\ncdef\n").longest_line(), 4);
        assert_eq!(Buffer::new("ab\nc").longest_line(), 2);
        assert_eq!(Buffer::new("a\r\nlonger").longest_line(), 6);
    }

    #[test]
    fn lines_and_points() {
        let b = Buffer::new("ab\ncde\n");
        assert_eq!(b.line_count(), 3);
        assert_eq!(b.line(0), "ab");
        assert_eq!(b.line(1), "cde");
        assert_eq!(b.line(2), "");
        assert_eq!(b.line_len(1), 3);
        assert_eq!(b.offset_to_point(4), Point::new(1, 1));
        assert_eq!(b.point_to_offset(Point::new(1, 99)), 6);
        assert_eq!(b.point_to_offset(Point::new(99, 0)), 7);
    }

    #[test]
    fn edits_say_what_their_text_was() {
        use CharKind::{Blank, Other, Word};
        let piece = |first, last, all| Some(Piece { first, last, all });
        assert_eq!(Piece::of(""), None);
        assert_eq!(Piece::of("\r\n \t\u{2028}"), piece(Blank, Blank, Blank));
        assert_eq!(Piece::of("é_1漢"), piece(Word, Word, Word));
        assert_eq!(Piece::of(" x"), piece(Blank, Word, Other));
        assert_eq!(Piece::of("x::"), piece(Word, Other, Other));

        let mut b = Buffer::new("x = 1");
        let start = b.version();
        let mut tx = Transaction::default();
        b.replace_in(&mut tx, 1..2, "");
        b.replace_in(&mut tx, 4..4, "\n");
        b.push_transaction(tx);
        b.undo();
        b.redo();
        let edits = b.edits_with_text_since(start).unwrap();
        let plain: Vec<Edit> = edits.iter().map(|(e, _)| *e).collect();
        assert_eq!(b.edits_since(start).unwrap(), plain);
        let deleted = EditText {
            removed: piece(Blank, Blank, Blank),
            inserted: None,
            before: Word,
            after: Other,
            history: false,
        };
        let ended = EditText {
            removed: None,
            inserted: piece(Blank, Blank, Blank),
            before: Word,
            after: Blank,
            history: false,
        };
        let back = |text: EditText, history| EditText { history, ..text };
        let undone = |text: EditText| EditText {
            removed: text.inserted,
            inserted: text.removed,
            history: true,
            ..text
        };
        let texts: Vec<EditText> = edits.iter().map(|(_, text)| *text).collect();
        assert_eq!(
            texts,
            vec![
                deleted,
                ended,
                undone(ended),
                undone(deleted),
                back(deleted, true),
                back(ended, true),
            ]
        );
    }

    #[test]
    fn edits_since_reports_each_change_once() {
        let mut b = Buffer::new("abc");
        let v0 = b.version();
        let mut tx = Transaction::default();
        b.replace_in(&mut tx, 1..2, "XY");
        b.replace_in(&mut tx, 0..0, "-");
        b.push_transaction(tx);
        let edits = b.edits_since(v0).unwrap();
        assert_eq!(edits.len(), 2);
        assert_eq!(
            (edits[0].offset, edits[0].old_len, edits[0].new_len),
            (1, 1, 2)
        );
        assert_eq!(
            (edits[1].offset, edits[1].old_len, edits[1].new_len),
            (0, 0, 1)
        );
        assert!(b.edits_since(b.version()).unwrap().is_empty());
        // A position after the replaced range shifts, one inside lands after it.
        assert_eq!(edits[0].adjust(3), 4);
        assert_eq!(edits[0].adjust(2), 3);
        assert_eq!(edits[0].adjust(1), 1);
        // Undo logs the inverse, so a view catching up sees both.
        b.undo();
        assert_eq!(b.edits_since(v0).unwrap().len(), 4);
        assert_eq!(b.text(), "abc");
    }

    #[test]
    fn undo_depth_drops_only_on_undo() {
        let mut b = Buffer::new("abc");
        assert_eq!(b.undo_depth(), 0);
        let mut tx = Transaction::default();
        b.replace_in(&mut tx, 0..1, "");
        b.push_transaction(tx);
        assert_eq!(b.undo_depth(), 1);
        b.undo();
        assert_eq!(b.undo_depth(), 0);
        b.redo();
        assert_eq!(b.undo_depth(), 1);
    }

    /// M10: dirty means the text differs from the saved one, however it got
    /// there.
    #[test]
    fn dirty_follows_the_saved_text_through_undo_and_redo() {
        let edit = |b: &mut Buffer, range: Range<usize>, text: &str| {
            let mut tx = Transaction::default();
            b.replace_in(&mut tx, range, text);
            b.push_transaction(tx);
        };
        let mut b = Buffer::new("abc");
        assert!(!b.is_dirty());
        edit(&mut b, 3..3, "d");
        assert!(b.is_dirty());
        b.undo();
        assert!(!b.is_dirty(), "undone back to the opened text");
        b.redo();
        assert!(b.is_dirty());
        // Saved in the middle of the history: "abcd" is clean.
        b.mark_saved();
        edit(&mut b, 4..4, "e");
        assert!(b.is_dirty());
        b.undo();
        assert!(!b.is_dirty(), "undone back to the saved text");
        b.undo();
        assert!(b.is_dirty(), "undone past the save");
        b.redo();
        assert!(!b.is_dirty(), "redone to the saved text");
        b.redo();
        assert!(b.is_dirty());
        // The same length, another text.
        b.undo();
        edit(&mut b, 0..1, "x");
        assert!(b.is_dirty());
        edit(&mut b, 0..1, "a");
        assert!(!b.is_dirty(), "typed back to the saved text");
    }

    #[test]
    fn crlf_round_trips() {
        let b = Buffer::new("a\r\nb\r\n");
        assert!(b.uses_crlf());
        assert_eq!(b.text(), "a\nb\n");
        assert_eq!(b.text_for_file(), "a\r\nb\r\n");
    }

    #[test]
    fn line_endings_can_be_changed() {
        let mut b = Buffer::new("a\nb");
        b.set_crlf(true);
        assert!(b.uses_crlf());
        assert_eq!(b.text_for_file(), "a\r\nb");
        b.set_crlf(false);
        assert_eq!(b.text_for_file(), "a\nb");
    }

    #[test]
    fn trim_trailing_whitespace_keeps_the_caret_rows_and_undoes_in_one_step() {
        let mut b = Buffer::new("a  \nb\t\nc   \n   ");
        assert!(b.trim_trailing_whitespace(&[1]));
        assert_eq!(b.text(), "a\nb\t\nc\n");
        assert!(!b.trim_trailing_whitespace(&[1]), "nothing left to trim");
        assert_eq!(b.undo(), Some(Vec::new()));
        assert_eq!(b.text(), "a  \nb\t\nc   \n   ");
        assert!(!b.can_undo());
    }

    #[test]
    fn final_newline_is_added_once() {
        let mut b = Buffer::new("a");
        assert!(b.ensure_final_newline());
        assert_eq!(b.text(), "a\n");
        assert!(!b.ensure_final_newline());
        assert!(
            !Buffer::new("").ensure_final_newline(),
            "an empty file stays empty"
        );
        b.undo();
        assert_eq!(b.text(), "a");
    }

    /// The point a parser gives `byte` of `text`: rows at `\n` only.
    fn point_in(text: &str, byte: usize) -> BytePoint {
        let head = &text[..byte];
        BytePoint {
            row: head.matches('\n').count(),
            column: byte - head.rfind('\n').map_or(0, |i| i + 1),
        }
    }

    #[test]
    fn byte_edits_tell_a_parser_each_change() {
        // A small generator of its own: the same edits every run.
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        let pieces = [
            "a", "é", "日本", "\n", "\r", "x\ny", "🙂", "", "\u{2028}", "  ",
        ];
        for start in ["", "fn a() {}\n", "été\n\nz", "a\rb\nc"] {
            let mut b = Buffer::new(start);
            for step in 0..400 {
                let before = b.text();
                let v = b.version();
                let len = b.len_chars();
                match next(10) {
                    0 if b.can_undo() => {
                        b.undo();
                    }
                    1 if b.can_redo() => {
                        b.redo();
                    }
                    _ => {
                        // One change per step, so an undo or a redo is one too.
                        let at = next(len + 1);
                        let end = (at + next(4)).min(len);
                        let mut tx = Transaction::default();
                        b.replace_in(&mut tx, at..end, pieces[next(pieces.len())]);
                        b.push_transaction(tx);
                    }
                }
                let after = b.text();
                let bytes = b.byte_edits_since(v).unwrap();
                let edits = b.edits_since(v).unwrap();
                assert!(bytes.len() <= 1, "step {step}");
                let (Some(e), Some(edit)) = (bytes.first(), edits.first()) else {
                    assert_eq!(before, after);
                    continue;
                };
                assert_eq!(e.version, b.version());
                assert_eq!(e.start, point_in(&before, e.start_byte), "step {step}");
                assert_eq!(e.old_end, point_in(&before, e.old_end_byte), "step {step}");
                assert_eq!(e.new_end, point_in(&after, e.new_end_byte), "step {step}");
                // The bytes say the same replacement the chars do.
                let inserted = b.slice(edit.offset..edit.offset + edit.new_len);
                let mut replayed = before[..e.start_byte].to_string();
                replayed.push_str(&inserted);
                assert_eq!(replayed.len(), e.new_end_byte, "step {step}");
                replayed.push_str(&before[e.old_end_byte..]);
                assert_eq!(replayed, after, "step {step}");
            }
        }
    }
}
