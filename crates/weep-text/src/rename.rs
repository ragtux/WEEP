//! An inline rename in the text itself, as Fleet does it (M10, the
//! rename-forms lane; `docs/fleet-probe.md`, "M10 forms: rename"): the name
//! is edited where it stands, by the editor's own commands, so wrapping,
//! hints, carets, clicks and the input method need nothing of their own.
//!
//! [`Rename`] keeps the name's range on the buffer through its edit log, as
//! a view's selections and a snippet's current tabstop do (the same step,
//! `session::adjust`): text typed at either end of the name joins it. The
//! symbol's other occurrences follow the same log and keep the old name.
//! The rename no longer holds once an edit lands outside the name (from
//! this view, another one or the disk), an undo goes past the step it
//! started at, or a caret leaves the name.
//!
//! Enter puts the old name back by undoing the rename's own steps
//! ([`Rename::restore`]): the text is again the one the server was asked
//! about, and those steps leave the undo stack, so the server's edit,
//! applied next, is the rename's single undo step. Escape and a click
//! outside end it with the typed text kept, as Fleet does.

use crate::buffer::Buffer;
use crate::editor::{Cursor, Selection};
use crate::session::adjust;
use std::ops::Range;

/// Why a rename stopped holding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    /// An edit outside the name.
    Outside,
    /// Undone past the step the rename started at.
    Undone,
    /// The edit log no longer reaches back to where it looked last.
    Untracked,
}

/// A rename being typed: the name's range in the buffer and what it was.
#[derive(Clone, Debug)]
pub struct Rename {
    name: Range<usize>,
    old: String,
    others: Vec<Range<usize>>,
    start_version: u64,
    seen_version: u64,
    /// The undo stack's depth when it started: its own steps are above.
    undo_depth: usize,
    lost: Option<Lost>,
}

fn inside(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

impl Rename {
    /// Starts a rename of the name at `name` for `cursor`'s view: one caret,
    /// the name selected (`select`, `rename.selectOnRename`) or the caret
    /// where it was in it (else at its end), and a new typing group, so the
    /// rename's steps are its own.
    pub fn start(buffer: &Buffer, cursor: &mut Cursor, name: Range<usize>, select: bool) -> Rename {
        cursor.sync(buffer);
        let len = buffer.len_chars();
        let name = name.start.min(len)..name.end.min(len);
        let head = cursor.selection.head;
        if select {
            cursor.select(buffer, name.start, name.end);
        } else if (name.start..=name.end).contains(&head) {
            cursor.set_cursor(buffer, head);
        } else {
            cursor.set_cursor(buffer, name.end);
        }
        cursor.commit();
        Rename {
            old: buffer.slice(name.clone()),
            name,
            others: Vec::new(),
            start_version: buffer.version(),
            seen_version: buffer.version(),
            undo_depth: buffer.undo_depth(),
            lost: None,
        }
    }

    /// Catches up with the edits made since it last looked.
    pub fn sync(&mut self, buffer: &Buffer) {
        if self.seen_version == buffer.version() {
            return;
        }
        match buffer.edits_since(self.seen_version) {
            Some(edits) => {
                for e in &edits {
                    let changed = e.offset..e.offset + e.old_len;
                    if !inside(&self.name, &changed) {
                        self.lost.get_or_insert(Lost::Outside);
                    }
                    self.name = adjust(&self.name, e, true).unwrap_or(e.offset..e.offset);
                    self.others = self
                        .others
                        .drain(..)
                        .filter_map(|r| adjust(&r, e, false))
                        .collect();
                }
            }
            None => {
                self.lost.get_or_insert(Lost::Untracked);
            }
        }
        if buffer.undo_depth() < self.undo_depth {
            self.lost.get_or_insert(Lost::Undone);
        }
        self.seen_version = buffer.version();
    }

    /// Why it no longer holds for these `selections` (after [`Self::sync`]),
    /// or `None` while it does: every selection inside the name.
    pub fn lost(&self, selections: &[Selection]) -> Option<Lost> {
        self.lost.or_else(|| {
            let out = selections.iter().any(|s| !inside(&self.name, &s.range()));
            out.then_some(Lost::Outside)
        })
    }

    /// The name's range now.
    pub fn name(&self) -> Range<usize> {
        self.name.clone()
    }

    /// The name it had.
    pub fn old(&self) -> &str {
        &self.old
    }

    /// The name as typed so far.
    pub fn typed(&self, buffer: &Buffer) -> String {
        buffer.slice(self.name.clone())
    }

    /// The other occurrences, where they are now.
    pub fn others(&self) -> &[Range<usize>] {
        &self.others
    }

    /// The other occurrences as they were in the text the rename started
    /// on: they are moved past the edits since (the typing in the name).
    pub fn set_others(&mut self, buffer: &Buffer, mut others: Vec<Range<usize>>) {
        if let Some(edits) = buffer.edits_since(self.start_version) {
            for e in &edits {
                others = others
                    .into_iter()
                    .filter_map(|r| adjust(&r, e, false))
                    .collect();
            }
        }
        let len = buffer.len_chars();
        others.retain(|r| r.end <= len && !inside(&self.name, r));
        self.others = others;
    }

    /// `selection` kept inside the name: the caret keys stop at its ends
    /// (Fleet: Home goes to the name's start, End to its end, Left there
    /// stays).
    pub fn confine(&self, selection: Selection) -> Selection {
        let clamp = |at: usize| at.clamp(self.name.start, self.name.end);
        Selection {
            anchor: clamp(selection.anchor),
            head: clamp(selection.head),
        }
    }

    /// Escape's first step: a selection in the name becomes a caret at its
    /// head (Fleet drops the preselected name's selection, the rename goes
    /// on). `false` when there was none to drop: Escape then ends it.
    pub fn drop_selection(&self, buffer: &Buffer, cursor: &mut Cursor) -> bool {
        cursor.sync(buffer);
        if cursor.has_multiple() || cursor.selection.is_empty() {
            return false;
        }
        let head = cursor.selection.head;
        cursor.set_cursor(buffer, head);
        true
    }

    /// Enter's first step: the rename's own steps undone, so the text is
    /// the one it started on, and taken off the undo stack (a redo brings
    /// them back until the next edit). `true` when the name is the old one
    /// again; the rename is over either way.
    pub fn restore(&mut self, buffer: &mut Buffer, cursor: &mut Cursor) -> bool {
        self.sync(buffer);
        if self.lost.is_some() {
            return false;
        }
        cursor.sync(buffer);
        while buffer.undo_depth() > self.undo_depth {
            cursor.undo(buffer);
        }
        self.sync(buffer);
        self.lost.is_none() && self.typed(buffer) == self.old
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "let index = 1;\nindex + index\n";

    /// A rename of the first `index`, the others set, the name selected.
    fn renaming() -> (Buffer, Cursor, Rename) {
        let b = Buffer::new(TEXT);
        let mut c = Cursor::new(&b);
        c.set_cursor(&b, 6);
        let mut r = Rename::start(&b, &mut c, 4..9, true);
        r.set_others(&b, vec![15..20, 23..28]);
        (b, c, r)
    }

    fn sels(c: &Cursor) -> Vec<Selection> {
        c.selections()
    }

    #[test]
    fn typing_edits_the_name_where_it_stands() {
        let (mut b, mut c, mut r) = renaming();
        assert_eq!(c.selection.range(), 4..9);
        c.insert(&mut b, "id");
        c.insert(&mut b, "x");
        r.sync(&b);
        assert_eq!(b.text(), "let idx = 1;\nindex + index\n");
        assert_eq!(r.typed(&b), "idx");
        assert_eq!(r.old(), "index");
        assert_eq!(r.lost(&sels(&c)), None);
        // The others keep the old name and move with the line.
        assert_eq!(r.others(), [13..18, 21..26]);
        // Typed at the name's start joins it too.
        c.set_cursor(&b, 4);
        c.insert(&mut b, "_");
        r.sync(&b);
        assert_eq!(r.typed(&b), "_idx");
        // Deleting it all leaves an empty name that typing fills again.
        c.select(&b, 4, 8);
        c.backspace(&mut b);
        c.insert(&mut b, "n");
        r.sync(&b);
        assert_eq!(r.typed(&b), "n");
        assert_eq!(r.lost(&sels(&c)), None);
    }

    #[test]
    fn enter_puts_the_old_name_back_and_leaves_one_undo_step() {
        let (mut b, mut c, mut r) = renaming();
        let depth = b.undo_depth();
        c.insert(&mut b, "id");
        c.set_cursor(&b, 4);
        c.insert(&mut b, "x");
        r.sync(&b);
        assert_eq!(r.typed(&b), "xid");
        assert!(r.restore(&mut b, &mut c));
        assert_eq!(b.text(), TEXT);
        assert_eq!(b.undo_depth(), depth);
        // The server's edit, applied next, is the one step to undo.
        c.replace_ranges_in_place(
            &mut b,
            vec![
                (4..9, "xid".into()),
                (15..20, "xid".into()),
                (23..28, "xid".into()),
            ],
        );
        assert_eq!(b.text(), "let xid = 1;\nxid + xid\n");
        c.undo(&mut b);
        assert_eq!(b.text(), TEXT);
        c.redo(&mut b);
        assert_eq!(b.text(), "let xid = 1;\nxid + xid\n");
    }

    #[test]
    fn undo_and_redo_inside_the_rename() {
        let (mut b, mut c, mut r) = renaming();
        c.insert(&mut b, "ab");
        c.commit();
        c.insert(&mut b, "c");
        c.undo(&mut b);
        r.sync(&b);
        assert_eq!(r.typed(&b), "ab");
        c.redo(&mut b);
        r.sync(&b);
        assert_eq!(r.typed(&b), "abc");
        // Back to where it started: the old name, still renaming.
        c.undo(&mut b);
        c.undo(&mut b);
        r.sync(&b);
        assert_eq!(r.typed(&b), "index");
        let mut held = sels(&c);
        held.iter_mut().for_each(|s| *s = r.confine(*s));
        assert_eq!(r.lost(&held), None);
    }

    #[test]
    fn undo_past_its_start_ends_it() {
        let mut b = Buffer::new("a = 1\n");
        let mut c = Cursor::new(&b);
        c.set_cursor(&b, 6);
        c.insert(&mut b, "b");
        let mut r = Rename::start(&b, &mut c, 0..1, true);
        c.undo(&mut b);
        r.sync(&b);
        assert_eq!(r.lost(&sels(&c)), Some(Lost::Outside));
        let mut b = Buffer::new("a = 1\n");
        let mut c = Cursor::new(&b);
        c.set_cursor(&b, 1);
        c.insert(&mut b, "b");
        let mut r = Rename::start(&b, &mut c, 0..2, true);
        // That step was inside the name: the depth tells.
        c.undo(&mut b);
        r.sync(&b);
        assert_eq!(r.lost(&sels(&c)), Some(Lost::Undone));
    }

    #[test]
    fn an_edit_elsewhere_or_a_caret_outside_ends_it() {
        // Another view types after the name.
        let (mut b, c, mut r) = renaming();
        let mut other = Cursor::new(&b);
        other.set_cursor(&b, 14);
        other.insert(&mut b, ";");
        r.sync(&b);
        assert_eq!(r.lost(&sels(&c)), Some(Lost::Outside));
        // Another view typing inside the name is the rename's typing.
        let (mut b, c, mut r) = renaming();
        let mut other = Cursor::new(&b);
        other.set_cursor(&b, 6);
        other.insert(&mut b, "Z");
        r.sync(&b);
        assert_eq!(r.typed(&b), "inZdex");
        let mut c = c;
        c.sync(&b);
        assert_eq!(r.lost(&sels(&c)), None);
        // A reload from disk that changes another line.
        let (mut b, c, mut r) = renaming();
        b.set_text("let index = 1;\nindex - index\n");
        r.sync(&b);
        assert_eq!(r.lost(&sels(&c)), Some(Lost::Outside));
        // A caret moved out, or a second caret added.
        let (b, mut c, mut r) = renaming();
        r.sync(&b);
        c.set_cursor(&b, 12);
        assert_eq!(r.lost(&sels(&c)), Some(Lost::Outside));
        c.set_cursor(&b, 5);
        assert_eq!(r.lost(&sels(&c)), None);
        c.set_selections(&b, vec![Selection::caret(5), Selection::caret(16)], 0);
        assert_eq!(r.lost(&sels(&c)), Some(Lost::Outside));
        // Restoring a lost rename does nothing.
        let (mut b, mut c, mut r) = renaming();
        c.insert(&mut b, "q");
        let mut other = Cursor::new(&b);
        other.set_cursor(&b, 0);
        other.insert(&mut b, "// ");
        let before = b.text();
        assert!(!r.restore(&mut b, &mut c));
        assert_eq!(b.text(), before);
    }

    #[test]
    fn escape_first_drops_the_selection_then_ends() {
        let (b, mut c, r) = renaming();
        assert!(r.drop_selection(&b, &mut c));
        assert_eq!(c.selection, Selection::caret(9));
        assert!(!r.drop_selection(&b, &mut c));
    }

    #[test]
    fn the_caret_keys_stop_at_the_names_ends() {
        let (_, _, r) = renaming();
        assert_eq!(r.confine(Selection::caret(0)), Selection::caret(4));
        assert_eq!(r.confine(Selection::caret(14)), Selection::caret(9));
        let s = Selection {
            anchor: 6,
            head: 12,
        };
        assert_eq!(r.confine(s), Selection { anchor: 6, head: 9 });
    }

    #[test]
    fn without_preselection_the_caret_stays_in_the_name() {
        let b = Buffer::new(TEXT);
        let mut c = Cursor::new(&b);
        c.set_cursor(&b, 6);
        let r = Rename::start(&b, &mut c, 4..9, false);
        assert_eq!(c.selection, Selection::caret(6));
        c.set_cursor(&b, 0);
        let _ = Rename::start(&b, &mut c, 4..9, false);
        assert_eq!(c.selection, Selection::caret(9));
        assert_eq!(r.name(), 4..9);
    }

    #[test]
    fn the_others_answered_late_move_past_the_typing() {
        let (mut b, mut c, mut r) = renaming();
        r.set_others(&b, Vec::new());
        c.insert(&mut b, "ab");
        r.sync(&b);
        // The server's answer is about the text the rename started on.
        r.set_others(&b, vec![4..9, 15..20, 23..28]);
        assert_eq!(r.others(), [12..17, 20..25]);
    }

    #[test]
    fn nothing_typed_leaves_the_buffer_as_it_was() {
        let (mut b, mut c, mut r) = renaming();
        let (version, dirty) = (b.version(), b.is_dirty());
        assert!(r.drop_selection(&b, &mut c));
        assert!(r.restore(&mut b, &mut c));
        assert_eq!((b.version(), b.is_dirty()), (version, dirty));
    }
}
