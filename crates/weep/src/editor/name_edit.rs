//! The name being typed in an inline rename, apart from any buffer: its
//! text, the selection and the input method's composition, and where the
//! field that shows it goes. Nothing here knows gpui or a document, so
//! nothing here can change one.

use std::ops::Range;

/// A name and its selection, all in bytes of `text` on char boundaries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameEdit {
    text: String,
    /// The end of the selection that stays, and the one the caret is at.
    anchor: usize,
    head: usize,
    /// What the input method is still composing.
    marked: Option<Range<usize>>,
}

/// Where a key moves the caret to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `text` on one line: each break or other control char is a space, as
/// many UTF-16 units as it was. (The server refuses a name with a space.)
fn one_line(text: &str) -> String {
    let space = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    text.chars()
        .map(|c| if space(c) { ' ' } else { c })
        .collect()
}

/// The byte of `text` at a UTF-16 offset: its end when past it, the char's
/// start inside a surrogate pair.
fn byte_of_utf16(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        units += c.len_utf16();
        if units > offset {
            return byte;
        }
    }
    text.len()
}

fn utf16_of_byte(text: &str, byte: usize) -> usize {
    text[..byte].encode_utf16().count()
}

/// A UTF-16 range of `text` in bytes, the smaller end first.
fn bytes_of_utf16(text: &str, range: &Range<usize>) -> Range<usize> {
    let (a, b) = (
        byte_of_utf16(text, range.start),
        byte_of_utf16(text, range.end),
    );
    a.min(b)..a.max(b)
}

impl NameEdit {
    /// `name`, all selected without a `caret` (`rename.selectOnRename`),
    /// else with the caret that many chars in.
    pub fn new(name: &str, caret: Option<usize>) -> NameEdit {
        let text = one_line(name);
        let end = text.len();
        let (anchor, head) = match caret {
            None => (0, end),
            Some(chars) => {
                let at = text.char_indices().nth(chars).map_or(end, |(byte, _)| byte);
                (at, at)
            }
        };
        NameEdit {
            text,
            anchor,
            head,
            marked: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn head(&self) -> usize {
        self.head
    }

    pub fn marked(&self) -> Option<&Range<usize>> {
        self.marked.as_ref()
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn selected_text(&self) -> &str {
        &self.text[self.selection()]
    }

    /// Whether the selection's caret is at its start.
    pub fn reversed(&self) -> bool {
        self.head < self.anchor
    }

    /// Keeps what was being composed as it is.
    pub fn unmark(&mut self) {
        self.marked = None;
    }

    /// Enter: whether it confirms the name. One that still reaches WEEP
    /// while something is being composed only ends the composition.
    pub fn enter(&mut self) -> bool {
        self.marked.take().is_none()
    }

    fn previous(&self, at: usize) -> usize {
        let before = self.text[..at].chars().next_back();
        at - before.map_or(0, char::len_utf8)
    }

    fn next(&self, at: usize) -> usize {
        let after = self.text[at..].chars().next();
        at + after.map_or(0, char::len_utf8)
    }

    /// Past the spaces, then the word or the run of other chars, to the
    /// left of `at`.
    fn word_left(&self, at: usize) -> usize {
        let rest = self.text[..at].trim_end();
        let Some(last) = rest.chars().next_back() else {
            return 0;
        };
        let run = |c: char| !c.is_whitespace() && is_word(c) == is_word(last);
        rest.trim_end_matches(run).len()
    }

    /// Past the word or the run of other chars, then the spaces, to the
    /// right of `at`.
    fn word_right(&self, at: usize) -> usize {
        let rest = &self.text[at..];
        let Some(first) = rest.chars().next() else {
            return at;
        };
        let run = |c: char| !c.is_whitespace() && is_word(c) == is_word(first);
        let after = rest.trim_start_matches(run).trim_start();
        self.text.len() - after.len()
    }

    /// Moves the caret, with `select` the selection's end. Without it,
    /// Left and Right go to the end of a selection there is.
    pub fn go(&mut self, to: Move, select: bool) {
        self.unmark();
        let selection = self.selection();
        self.head = match to {
            Move::Left if !select && !selection.is_empty() => selection.start,
            Move::Right if !select && !selection.is_empty() => selection.end,
            Move::Left => self.previous(self.head),
            Move::Right => self.next(self.head),
            Move::WordLeft => self.word_left(self.head),
            Move::WordRight => self.word_right(self.head),
            Move::Home => 0,
            Move::End => self.text.len(),
        };
        if !select {
            self.anchor = self.head;
        }
    }

    /// A click or a drag to `byte`; any byte inside a char is its start.
    pub fn go_to(&mut self, byte: usize, select: bool) {
        self.unmark();
        let mut at = byte.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        self.head = at;
        if !select {
            self.anchor = at;
        }
    }

    pub fn select_all(&mut self) {
        self.unmark();
        (self.anchor, self.head) = (0, self.text.len());
    }

    fn replace(&mut self, range: Range<usize>, text: &str) {
        let at = range.start + text.len();
        self.text.replace_range(range, text);
        (self.anchor, self.head) = (at, at);
        self.marked = None;
    }

    /// Typed or pasted text in place of the selection.
    pub fn insert(&mut self, text: &str) {
        self.replace(self.selection(), &one_line(text));
    }

    /// The clipboard's text, without the blanks around it (a copied line's
    /// break is not part of a name).
    pub fn paste(&mut self, text: &str) {
        self.insert(text.trim());
    }

    /// Deletes the selection, else what `to` moves over.
    pub fn delete(&mut self, to: Move) {
        self.unmark();
        if self.selection().is_empty() {
            self.go(to, true);
        }
        self.replace(self.selection(), "");
    }

    // ---- the platform's text input, in UTF-16 ------------------------------

    pub fn selection_utf16(&self) -> Range<usize> {
        self.to_utf16(&self.selection())
    }

    pub fn marked_utf16(&self) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.to_utf16(range))
    }

    pub fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        utf16_of_byte(&self.text, range.start)..utf16_of_byte(&self.text, range.end)
    }

    pub fn bytes_at(&self, range: &Range<usize>) -> Range<usize> {
        bytes_of_utf16(&self.text, range)
    }

    /// What the input method's text replaces: the range it names, what it
    /// is composing, or the selection.
    fn input_range(&self, range: Option<&Range<usize>>) -> Range<usize> {
        range
            .map(|range| self.bytes_at(range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection())
    }

    /// Text from the keyboard or the input method, in full.
    pub fn input(&mut self, range: Option<&Range<usize>>, text: &str) {
        self.replace(self.input_range(range), &one_line(text));
    }

    /// Text the input method is composing; it selects `selected` of it,
    /// counted from the start of `text`, not of the name.
    pub fn compose(
        &mut self,
        range: Option<&Range<usize>>,
        text: &str,
        selected: Option<&Range<usize>>,
    ) {
        let text = one_line(text);
        let range = self.input_range(range);
        let start = range.start;
        self.replace(range, &text);
        if !text.is_empty() {
            self.marked = Some(start..start + text.len());
        }
        if let Some(selected) = selected {
            let selected = bytes_of_utf16(&text, selected);
            (self.anchor, self.head) = (start + selected.start, start + selected.end);
        }
    }
}

// ---- the field's place -------------------------------------------------------

/// Where the field is across: over the old name's `name` from its first
/// char, as wide as it or as the new one needs. Past the end of `area` it
/// moves left, and it is never wider than `area`.
pub fn field_span(name: &Range<f32>, needs: f32, area: &Range<f32>) -> Range<f32> {
    let room = (area.end - area.start).max(0.);
    let width = needs.max(name.end - name.start).min(room);
    let left = name.start.min(area.end - width).max(area.start);
    left..left + width
}

/// How far a name that `needs` more than the field's `width` is scrolled,
/// `from` where it was: the caret's span shows, and no empty end does.
pub fn field_scroll(caret: &Range<f32>, needs: f32, width: f32, from: f32) -> f32 {
    let mut scroll = from;
    if caret.end > scroll + width {
        scroll = caret.end - width;
    }
    if caret.start < scroll {
        scroll = caret.start;
    }
    scroll.clamp(0., (needs - width).max(0.))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name with its caret at `|`, and the rest of a selection up to `^`.
    fn name(shown: &str) -> NameEdit {
        let text: String = shown.chars().filter(|c| !"|^".contains(*c)).collect();
        let at = |mark: char| {
            let byte = shown.find(mark)?;
            Some(byte - shown[..byte].matches(['|', '^']).count())
        };
        let head = at('|').expect("a caret");
        NameEdit {
            text,
            anchor: at('^').unwrap_or(head),
            head,
            marked: None,
        }
    }

    fn shown(name: &NameEdit) -> String {
        let mut marks = vec![(name.head, '|')];
        if name.anchor != name.head {
            marks.push((name.anchor, '^'));
        }
        marks.sort_unstable();
        let mut out = name.text.clone();
        for (byte, mark) in marks.into_iter().rev() {
            out.insert(byte, mark);
        }
        out
    }

    #[track_caller]
    fn check(from: &str, to: &str, edit: impl FnOnce(&mut NameEdit)) {
        let mut name = name(from);
        edit(&mut name);
        assert_eq!(shown(&name), to);
    }

    #[test]
    fn the_name_is_preselected_or_keeps_the_caret() {
        assert_eq!(shown(&NameEdit::new("größe", None)), "^größe|");
        for (chars, expected) in [(0, "|größe"), (3, "grö|ße"), (5, "größe|"), (9, "größe|")]
        {
            assert_eq!(shown(&NameEdit::new("größe", Some(chars))), expected);
        }
    }

    #[test]
    fn typing_replaces_the_selection() {
        check("^old|", "new|", |n| n.insert("new"));
        check("|old^", "n|", |n| n.insert("n"));
        check("ab|cd", "abé|cd", |n| n.insert("é"));
        check("a^b😀|c", "ax|c", |n| n.insert("x"));
    }

    #[test]
    fn what_is_pasted_stays_on_one_line() {
        check("^old|", "new|", |n| n.paste("  new\r\n"));
        check("a|", "ab c|", |n| n.paste("b\nc"));
        check("|", "a  b c d|", |n| n.insert("a\r\nb\tc\u{2028}d"));
        assert_eq!(NameEdit::new("a\nb", None).text(), "a b");
    }

    #[test]
    fn deleting_takes_whole_chars() {
        check("aé|b", "a|b", |n| n.delete(Move::Left));
        check("a|😀b", "a|b", |n| n.delete(Move::Right));
        check("|ab", "|ab", |n| n.delete(Move::Left));
        check("ab|", "ab|", |n| n.delete(Move::Right));
        check("|", "|", |n| n.delete(Move::Left));
        // A selection goes, whichever way it was made.
        check("a|bc^d", "a|d", |n| n.delete(Move::Left));
        check("a^bc|d", "a|d", |n| n.delete(Move::Right));
        check("one two|", "one |", |n| n.delete(Move::WordLeft));
    }

    #[test]
    fn the_caret_moves_by_chars_and_to_the_ends() {
        check("a😀|b", "a|😀b", |n| n.go(Move::Left, false));
        check("a|😀b", "a😀|b", |n| n.go(Move::Right, false));
        check("|ab", "|ab", |n| n.go(Move::Left, false));
        check("ab|", "ab|", |n| n.go(Move::Right, false));
        check("ab|c", "|abc", |n| n.go(Move::Home, false));
        check("a|bc", "abc|", |n| n.go(Move::End, false));
        // Out of a selection, to its end on that side.
        check("a|bc^d", "a|bcd", |n| n.go(Move::Left, false));
        check("a|bc^d", "abc|d", |n| n.go(Move::Right, false));
    }

    #[test]
    fn the_selection_grows_and_turns_around() {
        check("ab|c", "a|b^c", |n| n.go(Move::Left, true));
        check("a|b^c", "ab|c", |n| n.go(Move::Right, true));
        check("ab|c", "|ab^c", |n| n.go(Move::Home, true));
        check("|ab^c", "ab^c|", |n| n.go(Move::End, true));
        check("a|b", "^ab|", |n| n.select_all());
        check("a|b^c", "a|bc", |n| n.go_to(1, false));
        check("a^b|c", "|a^bc", |n| n.go_to(0, true));
        // Never inside a char, nor past the end.
        check("|é", "|é", |n| n.go_to(1, false));
        check("|é", "é|", |n| n.go_to(9, false));
    }

    #[test]
    fn words_are_moved_over_and_deleted() {
        check("max_len|", "|max_len", |n| n.go(Move::WordLeft, false));
        check("r#ty|", "r#|ty", |n| n.go(Move::WordLeft, false));
        check("r#|ty", "r|#ty", |n| n.go(Move::WordLeft, false));
        check("|r#ty", "r|#ty", |n| n.go(Move::WordRight, false));
        check("|é é", "é |é", |n| n.go(Move::WordRight, false));
        check("é é|", "é |é", |n| n.go(Move::WordLeft, false));
        check("  |", "|  ", |n| n.go(Move::WordLeft, false));
        check("a|", "a|", |n| n.go(Move::WordRight, false));
    }

    #[test]
    fn utf16_offsets_are_not_bytes() {
        let name = name("é^😀|z");
        assert_eq!(name.selection(), 2..6);
        assert_eq!(name.selection_utf16(), 1..3);
        assert_eq!(name.bytes_at(&(1..3)), 2..6);
        assert_eq!(name.bytes_at(&(3..4)), 6..7);
        // Inside the pair is the pair's start; past the end is the end.
        assert_eq!(name.bytes_at(&(2..99)), 2..7);
        assert_eq!(name.bytes_at(&(Range { start: 3, end: 1 })), 2..6);
        assert!(!name.reversed());
        assert!(super::tests::name("a|b^").reversed());
    }

    #[test]
    fn a_composition_is_replaced_until_it_is_done() {
        let mut name = name("é|z");
        name.compose(None, "か", Some(&(1..1)));
        assert_eq!(shown(&name), "éか|z");
        assert_eq!(name.marked_utf16(), Some(1..2));
        // The selection is counted from the composed text's start, though
        // the chars before it have other lengths.
        name.compose(None, "かな", Some(&(0..1)));
        assert_eq!(shown(&name), "é^か|なz");
        assert_eq!(name.marked(), Some(&(2..8)));
        name.compose(None, "😀な", Some(&(2..3)));
        assert_eq!(shown(&name), "é😀^な|z");
        name.input(None, "仮名");
        assert_eq!(shown(&name), "é仮名|z");
        assert_eq!(name.marked(), None);
        // A range it names goes before both.
        name.input(Some(&(0..1)), "e");
        assert_eq!(shown(&name), "e|仮名z");
    }

    #[test]
    fn a_composition_can_be_given_up() {
        let mut name = name("a^b|c");
        name.compose(None, "x", None);
        assert_eq!(shown(&name), "ax|c");
        name.compose(None, "", None);
        assert_eq!((shown(&name).as_str(), name.marked()), ("a|c", None));
        // Anything else that edits or moves keeps it as it is.
        name.compose(None, "yz", None);
        name.go(Move::Left, false);
        name.insert("-");
        assert_eq!((shown(&name).as_str(), name.marked()), ("ay-|zc", None));
        name.compose(None, "w", None);
        name.delete(Move::Left);
        assert_eq!((shown(&name).as_str(), name.marked()), ("ay-|zc", None));
    }

    #[test]
    fn enter_first_ends_a_composition() {
        let mut name = name("a|");
        name.compose(None, "b", None);
        assert!(!name.enter());
        assert_eq!(shown(&name), "ab|");
        assert!(name.enter());
    }

    #[test]
    fn the_field_covers_the_old_name_and_stays_in_view() {
        let area = 100. ..300.;
        // The old name's width at least, more as the new one needs it.
        assert_eq!(field_span(&(120. ..160.), 10., &area), 120. ..160.);
        assert_eq!(field_span(&(120. ..160.), 90., &area), 120. ..210.);
        // Left when there is no room on the right, and no wider than all.
        assert_eq!(field_span(&(250. ..290.), 90., &area), 210. ..300.);
        assert_eq!(field_span(&(250. ..290.), 900., &area), 100. ..300.);
        // A name scrolled out at a side.
        assert_eq!(field_span(&(40. ..80.), 50., &area), 100. ..150.);
        assert_eq!(field_span(&(400. ..440.), 50., &area), 250. ..300.);
        // A view with no room at all.
        assert_eq!(field_span(&(0. ..40.), 50., &(100. ..90.)), 100. ..100.);
    }

    #[test]
    fn a_long_name_scrolls_with_its_caret() {
        // All of it fits.
        assert_eq!(field_scroll(&(48. ..50.), 50., 50., 0.), 0.);
        assert_eq!(field_scroll(&(0. ..2.), 20., 50., 30.), 0.);
        // At its end, back inside the view, then out at the left.
        assert_eq!(field_scroll(&(98. ..100.), 100., 50., 0.), 50.);
        assert_eq!(field_scroll(&(60. ..62.), 98., 50., 48.), 48.);
        assert_eq!(field_scroll(&(10. ..12.), 98., 50., 48.), 10.);
        // Shorter now: no empty end.
        assert_eq!(field_scroll(&(58. ..60.), 60., 50., 40.), 10.);
        for caret in 0..100 {
            let caret = caret as f32;
            let scroll = field_scroll(&(caret..caret + 2.), 102., 30., 20.);
            assert!(scroll <= caret && caret + 2. <= scroll + 30.);
        }
    }
}
