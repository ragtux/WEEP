//! Inlay hints inside the lines (`editor.showInlayHints`): the display map
//! keeps them by row and column, and a [`DisplayLine`] has them in the text
//! it gives the shaper, never in the buffer. What maps columns to display
//! bytes, cells or rows with hints in between is here.
//!
//! The order at a column is: what ends there, the hints of the text before
//! (types), the hints of the text after (parameter names), what starts
//! there. The caret at that column is before the first of them when that
//! one is the text before's, else after the last: `x|: i32`, `k: |1`.

use super::*;
use weep_lsp::inlay::{Hint, Side};

/// What a cursor's goal columns count, hints included: the cells of the
/// carets' display rows, or those of their whole rows, as carets are added
/// by. The two are one where lines do not wrap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Goals {
    #[default]
    Rows,
    Segments,
}

/// A hint on its row, as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LineHint {
    row: usize,
    /// The char column it is at.
    column: usize,
    side: Side,
    /// Its label with a space for each padding.
    text: String,
    /// The columns it takes (a char each, as the map counts the text's).
    cells: usize,
}

/// A view's hints, sorted by row, column and side.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Hints {
    list: Arc<Vec<LineHint>>,
    color: Hsla,
}

/// A hint's text in at most `room` columns: its label is cut short with
/// `…` when it or the room asks for it, or `None` with no room for that.
fn hint_text(hint: &Hint, room: usize) -> Option<String> {
    let padding = usize::from(hint.padding_left) + usize::from(hint.padding_right);
    let room = room.saturating_sub(padding).min(INLAY_HINT_MAX_CHARS);
    let len = hint.label.chars().count();
    if len > room && room < 2 {
        return None;
    }
    let mut text = String::with_capacity(hint.label.len() + padding);
    if hint.padding_left {
        text.push(' ');
    }
    if len > room {
        text.extend(hint.label.chars().take(room - 1));
        text.push('…');
    } else {
        text.push_str(&hint.label);
    }
    if hint.padding_right {
        text.push(' ');
    }
    Some(text)
}

impl Hints {
    /// The document's hints in `buffer`. Where lines wrap at `wrap_cols`,
    /// the hints that stay on one display row with a char take at most a
    /// third of it on either side, so they fit there with the char.
    pub(super) fn new(
        hints: &[Hint],
        buffer: &Buffer,
        wrap_cols: Option<usize>,
        color: Hsla,
    ) -> Hints {
        let most = wrap_cols.map_or(usize::MAX, |cols| cols / 3);
        let mut list: Vec<LineHint> = Vec::with_capacity(hints.len());
        let mut room = most;
        for (i, hint) in hints.iter().enumerate() {
            let previous = i.checked_sub(1).map(|i| &hints[i]);
            if previous.is_none_or(|p| (p.offset, p.side) != (hint.offset, hint.side)) {
                room = most;
            }
            let Some(text) = hint_text(hint, room) else {
                continue;
            };
            let cells = text.chars().count();
            room -= cells;
            let at = buffer.offset_to_point(hint.offset);
            list.push(LineHint {
                row: at.row,
                column: at.column,
                side: hint.side,
                text,
                cells,
            });
        }
        Hints {
            list: Arc::new(list),
            color,
        }
    }

    pub(super) fn set_color(&mut self, color: Hsla) {
        self.color = color;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// A row's hints.
    pub(super) fn row(&self, row: usize) -> &[LineHint] {
        let start = self.list.partition_point(|h| h.row < row);
        let rest = &self.list[start..];
        &rest[..rest.partition_point(|h| h.row == row)]
    }
}

/// The hints of a row of `len` chars that show when its columns `cols` do:
/// each is with the text it belongs to, and at the row's ends alone.
fn hints_with<'a>(hints: &'a [LineHint], cols: &Range<usize>, len: usize) -> &'a [LineHint] {
    let shown = |h: &LineHint| match h.side {
        Side::Previous => {
            (cols.start < h.column && h.column <= cols.end) || (h.column == 0 && cols.start == 0)
        }
        Side::Next => cols.contains(&h.column) || (h.column == len && cols.end == len),
    };
    let start = hints.iter().position(shown).unwrap_or(hints.len());
    let rest = &hints[start..];
    &rest[..rest.iter().take_while(|h| shown(h)).count()]
}

/// The last column a caret on a display row of `cols` can be at: the end
/// of one whose row `continues` is the next one's start, where the caret is
/// drawn.
fn last_column(cols: &Range<usize>, continues: bool) -> usize {
    cols.end - usize::from(continues && cols.end > cols.start)
}

/// The part of a selection on one display row: the columns from the row's
/// first char, and whether it goes on before and after the row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RowSelection {
    pub(super) cols: Range<usize>,
    before: bool,
    pub(super) after: bool,
}

/// What `selection` has of a display row that shows the chars `row` (both
/// offsets); a row that `continues` has no line break to select, so one
/// from its end on is all on the next.
pub(super) fn selection_on_row(
    selection: &Range<usize>,
    row: &Range<usize>,
    continues: bool,
) -> Option<RowSelection> {
    if selection.is_empty()
        || selection.start > row.end
        || selection.end < row.start
        || (continues && selection.start == row.end)
    {
        return None;
    }
    Some(RowSelection {
        cols: selection.start.max(row.start) - row.start..selection.end.min(row.end) - row.start,
        before: selection.start < row.start,
        after: selection.end > row.end,
    })
}

/// How many of `hints` are before the caret at `column`.
fn hints_before_caret(hints: &[LineHint], column: usize) -> usize {
    let first = hints.partition_point(|h| h.column < column);
    match hints.get(first) {
        Some(h) if h.column == column && h.side == Side::Next => {
            hints.partition_point(|h| h.column <= column)
        }
        _ => first,
    }
}

fn cells(hints: &[LineHint]) -> usize {
    hints.iter().map(|h| h.cells).sum()
}

/// The column of cells the caret at char column `column` is drawn at, on a
/// display row that starts at char column `start` and shows `hints`.
fn caret_cell(hints: &[LineHint], start: usize, column: usize) -> usize {
    column.saturating_sub(start) + cells(&hints[..hints_before_caret(hints, column)])
}

/// The char column at a column of cells (a hint's cells are its column):
/// `caret_cell` the other way. It may be past the row's end.
fn column_at_cell(hints: &[LineHint], start: usize, cell: usize) -> usize {
    let mut shift = 0;
    for hint in hints {
        let from = hint.column.saturating_sub(start) + shift;
        if cell < from {
            break;
        }
        if cell <= from + hint.cells {
            return hint.column;
        }
        shift += hint.cells;
    }
    start + cell - shift
}

/// The cells of hints that stay on one display row with each of a row's
/// `len` chars, for `wrap_points` (none at all without hints).
pub(super) fn cells_by_char(hints: &[LineHint], len: usize) -> Vec<usize> {
    if hints.is_empty() || len == 0 {
        return Vec::new();
    }
    let mut out = vec![0; len];
    for hint in hints {
        let with = match hint.side {
            Side::Previous => hint.column.saturating_sub(1),
            Side::Next => hint.column,
        };
        out[with.min(len - 1)] += hint.cells;
    }
    out
}

impl DisplayMap {
    /// The char columns a segment's text shows: a folded row's end where
    /// its fold starts.
    pub(super) fn shown_cols(&self, buffer: &Buffer, row: usize, seg: usize) -> Range<usize> {
        let cols = self.segment_range(buffer, row, seg);
        match self.fold_at_head(row) {
            Some(fold) => {
                let head = fold.inner.start.saturating_sub(buffer.line_to_char(row));
                cols.start..head.min(cols.end)
            }
            None => cols,
        }
    }

    fn hints_in(&self, buffer: &Buffer, row: usize, cols: &Range<usize>) -> &[LineHint] {
        let hints = self.hints.row(row);
        if hints.is_empty() {
            return hints;
        }
        hints_with(hints, cols, buffer.line_len(row))
    }

    /// The columns `cols` of buffer row `row`, whose text is `source`, with
    /// their hints.
    pub(super) fn display_line(
        &self,
        buffer: &Buffer,
        row: usize,
        source: &str,
        cols: &Range<usize>,
    ) -> DisplayLine {
        let text = &source[byte_of_col(source, cols.start)..byte_of_col(source, cols.end)];
        let hints = self.hints_in(buffer, row, cols);
        let mut line =
            DisplayLine::with_hints(text, cols.start, buffer.indent.width, hints, cols.start);
        line.hint_color = self.hints.color;
        line
    }

    /// A folded block's text after its mark: the last row's from char
    /// column `column` on, with its hints.
    pub(super) fn display_tail(
        &self,
        buffer: &Buffer,
        row: usize,
        source: &str,
        column: usize,
    ) -> DisplayLine {
        let cols = column..buffer.line_len(row).max(column);
        let hints = self.hints_in(buffer, row, &cols);
        let text = &source[byte_of_col(source, column)..];
        let mut line = DisplayLine::with_hints(text, 0, weep_text::TAB_WIDTH, hints, column);
        line.hint_color = self.hints.color;
        line
    }

    /// The display row's line that shows `at` (the whole segment when a
    /// fold hides it) and its column there.
    pub(super) fn display_line_at(&self, buffer: &Buffer, at: TextPoint) -> (DisplayLine, usize) {
        let seg = self.segment_of(at.row, at.column);
        let shown = self.shown_cols(buffer, at.row, seg);
        let cols = if at.column <= shown.end {
            shown
        } else {
            self.segment_range(buffer, at.row, seg)
        };
        let source = buffer.line(at.row);
        let line = self.display_line(buffer, at.row, &source, &cols);
        (line, at.column.saturating_sub(cols.start))
    }

    /// Moves the carets by `delta` display rows, each to its own goal.
    pub(super) fn move_carets(
        &self,
        cursor: &mut Cursor,
        goals: &mut Goals,
        buffer: &Buffer,
        delta: isize,
        select: bool,
    ) {
        let now = match self.wrap_cols {
            Some(_) => Goals::Segments,
            None => Goals::Rows,
        };
        let kept = std::mem::replace(goals, now) == now;
        if kept && self.is_identity() && self.hints.is_empty() {
            match (delta.signum(), delta.unsigned_abs()) {
                (-1, 1) => cursor.move_up(buffer, select),
                (1, 1) => cursor.move_down(buffer, select),
                (-1, n) => cursor.move_page(buffer, n, true, select),
                (_, n) => cursor.move_page(buffer, n, false, select),
            }
            return;
        }
        cursor.move_each(buffer, select, |buffer, selection, goal| {
            let goal = goal.filter(|_| kept);
            let (head, goal) = self.move_rows(buffer, selection.head, goal, delta);
            (head, Some(goal))
        });
    }

    /// A caret on the row above (-1) or below (1), under the caret there.
    pub(super) fn add_caret(
        &self,
        cursor: &mut Cursor,
        goals: &mut Goals,
        buffer: &Buffer,
        delta: isize,
    ) {
        let kept = std::mem::replace(goals, Goals::Rows) == Goals::Rows;
        cursor.add_caret_row(
            buffer,
            delta,
            |at, goal| {
                let goal = goal.filter(|_| kept);
                goal.unwrap_or_else(|| self.hints.cell_in_row(at))
            },
            |row, cell| self.hints.column_in_row(row, cell),
        );
    }

    /// Whether the buffer row goes on after its segment `seg`.
    pub(super) fn continues(&self, row: usize, seg: usize) -> bool {
        self.rows
            .get(row)
            .is_some_and(|r| seg + 1 < r.segments.len())
    }

    /// Where a caret at `head` goes by `delta` display rows, aiming for the
    /// column of cells `goal` (its own without one): the new offset and
    /// the cell it aims for. Past the first or last row, the text's end.
    pub(super) fn move_rows(
        &self,
        buffer: &Buffer,
        head: usize,
        goal: Option<usize>,
        delta: isize,
    ) -> (usize, usize) {
        let last_display = self.total.saturating_sub(1) as isize;
        let point = buffer.offset_to_point(head);
        let seg = self.segment_of(point.row, point.column);
        let goal = goal.unwrap_or_else(|| {
            let cols = self.shown_cols(buffer, point.row, seg);
            let hints = self.hints_in(buffer, point.row, &cols);
            caret_cell(hints, cols.start, point.column)
        });
        let d = self.display_row(point.row, point.column) as isize;
        let mut target = (d + delta).clamp(0, last_display);
        // Past an interline block's rows, to the text on its far side.
        while self.is_gap(target as usize) {
            let next = target + delta.signum();
            if !(0..=last_display).contains(&next) {
                target = d;
                break;
            }
            target = next;
        }
        if target == d {
            let end = if delta < 0 { 0 } else { buffer.len_chars() };
            return (end, goal);
        }
        let (row, seg) = self.at(target as usize);
        let range = self.segment_range(buffer, row, seg);
        let hints = self.hints_in(buffer, row, &self.shown_cols(buffer, row, seg));
        let last = last_column(&range, self.continues(row, seg));
        let column = column_at_cell(hints, range.start, goal).min(last);
        (buffer.point_to_offset(TextPoint::new(row, column)), goal)
    }
}

/// A row's caret column in cells and back, as if it did not wrap, for the
/// carets added above and below.
impl Hints {
    pub(super) fn cell_in_row(&self, at: TextPoint) -> usize {
        caret_cell(self.row(at.row), 0, at.column)
    }

    pub(super) fn column_in_row(&self, row: usize, cell: usize) -> usize {
        column_at_cell(self.row(row), 0, cell)
    }
}

/// A hint in a display line's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct HintSpan {
    /// Its bytes in the text.
    bytes: Range<usize>,
    /// The char it is at, from the line's first.
    column: usize,
    side: Side,
}

/// Puts the first of `hints` that are at `column` into `text`, and leaves
/// the others in `hints`.
pub(super) fn put_hints<'a>(
    text: &mut String,
    spans: &mut Vec<HintSpan>,
    hints: &mut &'a [LineHint],
    column: usize,
    first: usize,
) {
    let list: &'a [LineHint] = hints;
    let mut left = list;
    while let Some((hint, rest)) = left.split_first() {
        if hint.column > column {
            break;
        }
        let start = text.len();
        text.push_str(&hint.text);
        spans.push(HintSpan {
            bytes: start..text.len(),
            column: column - first,
            side: hint.side,
        });
        left = rest;
    }
    *hints = left;
}

impl DisplayLine {
    /// The first hint at char `column`.
    fn first_hint_at(&self, column: usize) -> Option<&HintSpan> {
        let first = self.hints.partition_point(|h| h.column < column);
        self.hints.get(first).filter(|h| h.column == column)
    }

    /// The hint that has the display byte `byte` in it.
    pub(super) fn hint_at(&self, byte: usize) -> Option<&HintSpan> {
        let after = self.hints.partition_point(|h| h.bytes.end <= byte);
        self.hints.get(after).filter(|h| h.bytes.start <= byte)
    }

    /// Where the hints at `column` let the caret be, when there are any.
    pub(super) fn caret_by_hints(&self, column: usize) -> Option<usize> {
        self.first_hint_at(column)
            .filter(|h| h.side == Side::Previous)
            .map(|h| h.bytes.start)
    }

    /// The char a hint with the boundary `byte` in it or at its ends is at.
    pub(super) fn column_by_hints(&self, byte: usize) -> Option<usize> {
        let after = self.hints.partition_point(|h| h.bytes.end < byte);
        self.hints
            .get(after)
            .filter(|h| h.bytes.start <= byte)
            .map(|h| h.column)
    }

    /// The display bytes of the chars from `a` to `b`, without the hints
    /// at their ends (those between two of them are in it).
    pub(super) fn display_range(&self, a: usize, b: usize) -> Range<usize> {
        let last = self.char_to_display.len() - 1;
        let (a, b) = (a.min(last), b.min(last));
        let start = self.char_to_display[a];
        if b <= a {
            return start..start;
        }
        let end = match self.first_hint_at(b) {
            Some(hint) => hint.bytes.start,
            None => self.char_to_display[b],
        };
        start..end
    }

    /// The char a click at the display byte `byte` puts the caret before,
    /// on the line of the display row of `cols`. Past the last char of a
    /// row that `continues`, that is the next row's start; with a hint
    /// there, which is this row's, the last char, to stay on it.
    pub(super) fn clicked_column(
        &self,
        byte: usize,
        cols: &Range<usize>,
        continues: bool,
    ) -> usize {
        let column = self.char_for_display_byte(byte);
        if self.first_hint_at(cols.len()).is_some() {
            (cols.start + column).min(last_column(cols, continues))
        } else {
            cols.start + column
        }
    }

    /// The display bytes of a selection from caret to caret, the hints
    /// between them in it; where it goes on before or after the line, the
    /// hints at that end too.
    pub(super) fn selected_bytes(&self, selection: &RowSelection) -> Range<usize> {
        let RowSelection {
            cols: Range { start: a, end: b },
            before,
            after,
        } = *selection;
        if a == b && !after {
            let caret = self.display_byte_for_char(a);
            return caret..caret;
        }
        let start = if before {
            0
        } else {
            self.display_byte_for_char(a)
        };
        let end = if after {
            self.text.len()
        } else {
            self.display_byte_for_char(b)
        };
        start..end
    }

    /// The char at a display byte, for what is under the pointer: none on
    /// a hint.
    fn char_under(&self, byte: usize) -> Option<usize> {
        match self.hint_at(byte) {
            Some(_) => None,
            None => Some(self.char_for_display_byte(byte)),
        }
    }

    /// The column of cells that column `column` of the line's own text is
    /// drawn at, past the hints before it and, with `at`, the ones there.
    pub(super) fn drawn_column(&self, column: usize, at: bool) -> usize {
        let mut shift = 0;
        let mut from = 0;
        let mut own = 0;
        for hint in &self.hints {
            own += self.text[from..hint.bytes.start].chars().count();
            if own > column || (own == column && !at) {
                break;
            }
            shift += self.text[hint.bytes.clone()].chars().count();
            from = hint.bytes.end;
        }
        column + shift
    }
}

/// `runs` with the line's hints in `hint`'s style, whatever the spans
/// around them have.
pub(super) fn style_hints(
    runs: Vec<TextRun>,
    hints: &[HintSpan],
    hint: impl Fn(usize) -> TextRun,
) -> Vec<TextRun> {
    let mut out = Vec::with_capacity(runs.len() + 2 * hints.len());
    let mut hints = hints.iter().peekable();
    let mut at = 0;
    for run in runs {
        let end = at + run.len;
        while at < end {
            while hints.peek().is_some_and(|h| h.bytes.end <= at) {
                hints.next();
            }
            let (stop, in_hint) = match hints.peek() {
                Some(h) if h.bytes.start <= at => (h.bytes.end.min(end), true),
                Some(h) => (h.bytes.start.min(end), false),
                None => (end, false),
            };
            out.push(if in_hint {
                hint(stop - at)
            } else {
                TextRun {
                    len: stop - at,
                    ..run.clone()
                }
            });
            at = stop;
        }
    }
    out
}

/// A row with hints as the last frame drew its first segment, for what is
/// under the pointer.
pub(super) struct HintedRow {
    pub(super) row: usize,
    pub(super) line: DisplayLine,
    pub(super) shaped: ShapedLine,
}

impl EditorView {
    /// The char column under `x` (from the text's left) on a row's first
    /// segment, `usize::MAX` past its end and `None` on a hint. A monospace
    /// column on a row without hints.
    pub(super) fn column_under(&self, row: usize, x: Pixels) -> Option<usize> {
        if !self.map.hints.row(row).is_empty() {
            if let Some(hinted) = self.hinted_rows.iter().find(|h| h.row == row) {
                let wraps = self.map.rows.get(row).is_some_and(|r| r.segments.len() > 1);
                return match hinted.shaped.index_for_x(x) {
                    Some(byte) => hinted.line.char_under(byte),
                    None if wraps => None,
                    None => Some(usize::MAX),
                };
            }
        }
        Some((x / self.space_px.max(px(1.))).floor() as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hint(offset: usize, label: &str, side: Side) -> Hint {
        Hint {
            offset,
            label: label.into(),
            side,
            padding_left: false,
            padding_right: false,
        }
    }

    fn previous(offset: usize, label: &str) -> Hint {
        hint(offset, label, Side::Previous)
    }

    fn next(offset: usize, label: &str) -> Hint {
        hint(offset, label, Side::Next)
    }

    fn map(buffer: &Buffer, hints: &[Hint], wrap_cols: Option<usize>) -> DisplayMap {
        let mut map = DisplayMap {
            hints: Hints::new(hints, buffer, wrap_cols, Hsla::default()),
            lh: 20.,
            lens_h: 20.,
            ..Default::default()
        };
        map.rebuild(buffer, wrap_cols);
        map
    }

    /// The text of a one-row buffer with its hints.
    fn line(text: &str, hints: &[Hint]) -> DisplayLine {
        let buffer = Buffer::new(text);
        let len = buffer.line_len(0);
        map(&buffer, hints, None).display_line(&buffer, 0, &buffer.line(0), &(0..len))
    }

    fn selected(line: &DisplayLine, a: usize, b: usize, before: bool, after: bool) -> Range<usize> {
        line.selected_bytes(&RowSelection {
            cols: a..b,
            before,
            after,
        })
    }

    /// Every char's caret comes back as that char, the carets go up, and
    /// every byte of a hint (its ends too) is its char.
    fn check_round_trips(line: &DisplayLine) {
        let chars = line.char_to_display.len();
        let carets: Vec<usize> = (0..chars).map(|c| line.display_byte_for_char(c)).collect();
        for (column, byte) in carets.iter().enumerate() {
            assert!(line.text.is_char_boundary(*byte));
            assert_eq!(line.char_for_display_byte(*byte), column, "{}", line.text);
            let start = line.char_to_display[column];
            assert_eq!(line.char_for_display_byte(start), column, "{}", line.text);
        }
        assert!(carets.windows(2).all(|c| c[0] < c[1]), "{}", line.text);
        for hint in &line.hints {
            for byte in hint.bytes.start..=hint.bytes.end {
                assert_eq!(line.char_for_display_byte(byte), hint.column);
            }
        }
        // Back from any byte to a char whose caret is there, or around it.
        for byte in 0..=line.text.len() {
            let column = line.char_for_display_byte(byte);
            let again = line.char_for_display_byte(line.display_byte_for_char(column));
            assert_eq!(again, column);
        }
    }

    #[test]
    fn a_line_without_hints_is_as_it_was() {
        for text in ["", "abc", "\ta\tb", "é😀\t漢字", "   "] {
            for (start, width) in [(0, 4), (3, 4), (2, 8)] {
                let plain = DisplayLine::with_start_column(text, start, width);
                assert!(plain.hints.is_empty());
                for (column, byte) in plain.char_to_display.iter().enumerate() {
                    assert_eq!(plain.display_byte_for_char(column), *byte);
                }
                let len = plain.char_to_display.len() - 1;
                for a in 0..=len {
                    for b in a..=len {
                        let (x, y) = (plain.char_to_display[a], plain.char_to_display[b]);
                        assert_eq!(plain.display_range(a, b), x..y);
                        assert_eq!(selected(&plain, a, b, false, false), x..y);
                    }
                    let to = plain.char_to_display[a];
                    assert_eq!(selected(&plain, 0, a, true, false), 0..to);
                    let all = to..plain.text.len();
                    assert_eq!(selected(&plain, a, len, false, true), all);
                }
                assert_eq!(plain.drawn_column(5, true), 5);
                check_round_trips(&plain);
            }
        }
    }

    #[test]
    fn the_caret_stays_beside_the_text_a_hint_belongs_to() {
        // let x|: i32 = f(k: |1);
        let l = line("let x = f(1);", &[previous(5, ": i32"), next(10, "k: ")]);
        assert_eq!(l.text, "let x: i32 = f(k: 1);");
        assert_eq!(l.display_byte_for_char(5), 5);
        assert_eq!(l.display_byte_for_char(6), 11);
        assert_eq!(l.display_byte_for_char(10), 18);
        assert_eq!(l.display_byte_for_char(9), 14);
        // Anywhere on a hint is its char.
        assert_eq!(l.char_for_display_byte(8), 5);
        assert_eq!(l.char_for_display_byte(16), 10);
        assert_eq!(l.char_under(8), None);
        assert_eq!(l.char_under(10), Some(5));
        assert_eq!(l.char_under(4), Some(4));
        check_round_trips(&l);
    }

    #[test]
    fn several_hints_at_one_char() {
        let hints = [
            previous(1, "AA"),
            previous(1, "B"),
            next(1, "CC"),
            next(1, "D"),
        ];
        let l = line("xy", &hints);
        assert_eq!(l.text, "xAABCCDy");
        assert_eq!(l.display_byte_for_char(1), 1);
        assert_eq!(l.char_to_display, vec![0, 7, 8]);
        check_round_trips(&l);
        let l = line("xy", &hints[2..]);
        assert_eq!(l.text, "xCCDy");
        assert_eq!(l.display_byte_for_char(1), 4);
        check_round_trips(&l);
    }

    #[test]
    fn hints_at_a_lines_ends() {
        for (first, caret) in [(previous(0, "ab"), 0), (next(0, "ab"), 2)] {
            for (last, end) in [(previous(1, "cd"), 3), (next(1, "cd"), 5)] {
                let l = line("x", &[first.clone(), last]);
                assert_eq!(l.text, "abxcd");
                assert_eq!(l.display_byte_for_char(0), caret);
                assert_eq!(l.display_byte_for_char(1), end);
                assert_eq!(l.display_byte_for_char(9), end);
                check_round_trips(&l);
            }
            let l = line("", &[first]);
            assert_eq!(l.text, "ab");
            assert_eq!(l.display_byte_for_char(0), caret);
            check_round_trips(&l);
        }
    }

    #[test]
    fn tabs_and_wide_chars_around_hints() {
        // A tab is as wide as without the hint before it.
        let l = line(
            "\ta\t漢😀é",
            &[next(1, "n: "), previous(2, "→"), next(3, "ü")],
        );
        assert_eq!(l.text, "    n: a→   ü漢😀é");
        assert_eq!(l.tabs, vec![0..4, 11..14]);
        check_round_trips(&l);
        for hints in 0..64usize {
            let some: Vec<Hint> = (0..6)
                .filter(|i| hints & (1 << i) != 0)
                .flat_map(|i| [previous(i, "ñ"), next(i, "漢x")])
                .collect();
            check_round_trips(&line("\ta漢\té", &some[..]));
        }
    }

    #[test]
    fn ranges_leave_out_the_hints_at_their_ends() {
        // f(k: 1|: T, 2)
        let l = line("f(1, 2)", &[next(2, "k: "), previous(3, ": T")]);
        assert_eq!(l.text, "f(k: 1: T, 2)");
        let text = |a, b| &l.text[l.display_range(a, b)];
        assert_eq!(text(2, 3), "1");
        assert_eq!(text(1, 2), "(");
        assert_eq!(text(3, 4), ",");
        // Across them: all in one piece.
        assert_eq!(text(1, 4), "(k: 1: T,");
        assert_eq!(text(0, 99), l.text);
        // A missing token after the line's last hint.
        let l = line("f()", &[previous(3, ": T")]);
        assert_eq!(l.display_range(3, 3), 6..6);
    }

    #[test]
    fn selections_go_from_caret_to_caret() {
        // k: 1: T|
        let l = line("1", &[next(0, "k: "), previous(1, ": T")]);
        let text = |a, b, before, after| &l.text[selected(&l, a, b, before, after)];
        assert_eq!(text(0, 1, false, false), "1");
        assert_eq!(text(0, 1, true, false), "k: 1");
        assert_eq!(text(0, 1, false, true), "1: T");
        assert_eq!(text(0, 1, true, true), "k: 1: T");
        // From the line's end to the next line, with its hints between.
        assert_eq!(text(1, 1, false, true), ": T");
        // Up to the line's start: nothing of this line.
        assert_eq!(text(0, 0, true, false), "");
        assert_eq!(text(0, 0, false, false), "");
    }

    #[test]
    fn columns_of_the_indent_move_past_its_hints() {
        // Guides at 0 and 4 are before the parameter name at 8.
        let l = line("        x", &[next(8, "k: ")]);
        assert_eq!(l.drawn_column(0, true), 0);
        assert_eq!(l.drawn_column(4, true), 4);
        assert_eq!(l.drawn_column(8, false), 8);
        assert_eq!(l.drawn_column(8, true), 11);
        let l = line("\t\tx", &[next(0, "a"), next(1, "bb")]);
        assert_eq!(l.drawn_column(0, true), 1);
        assert_eq!(l.drawn_column(0, false), 0);
        assert_eq!(l.drawn_column(4, true), 7);
        assert_eq!(l.drawn_column(4, false), 5);
        assert_eq!(l.drawn_column(8, false), 11);
    }

    #[test]
    fn labels_are_padded_and_cut_short() {
        let mut h = next(0, "name:");
        assert_eq!(hint_text(&h, usize::MAX).unwrap(), "name:");
        h.padding_right = true;
        assert_eq!(hint_text(&h, usize::MAX).unwrap(), "name: ");
        h.padding_left = true;
        assert_eq!(hint_text(&h, 7).unwrap(), " name: ");
        assert_eq!(hint_text(&h, 6).unwrap(), " nam… ");
        assert_eq!(hint_text(&h, 4).unwrap(), " n… ");
        assert_eq!(hint_text(&h, 3), None);
        assert_eq!(hint_text(&h, 0), None);
        h.label = ":".into();
        assert_eq!(hint_text(&h, 3).unwrap(), " : ");
        h.label = "é".repeat(INLAY_HINT_MAX_CHARS);
        let whole = hint_text(&h, usize::MAX).unwrap();
        assert_eq!(whole.chars().count(), INLAY_HINT_MAX_CHARS + 2);
        assert!(!whole.contains('…'));
        h.label.push('é');
        let cut = hint_text(&h, usize::MAX).unwrap();
        assert_eq!(cut.chars().count(), INLAY_HINT_MAX_CHARS + 2);
        assert!(cut.ends_with("é… "));
    }

    #[test]
    fn rows_have_their_own_hints() {
        let buffer = Buffer::new("ab\n\ncd");
        let hints = [next(1, "a"), next(3, "b"), previous(4, "c"), next(6, "d")];
        let hints = Hints::new(&hints, &buffer, None, Hsla::default());
        let row = |row| {
            let hints = hints.row(row).iter();
            hints
                .map(|h| (h.column, h.text.as_str()))
                .collect::<Vec<_>>()
        };
        assert_eq!(row(0), vec![(1, "a")]);
        assert_eq!(row(1), vec![(0, "b")]);
        assert_eq!(row(2), vec![(0, "c"), (2, "d")]);
        assert_eq!(row(3), vec![]);
        assert!(Hints::default().row(0).is_empty());
        assert!(Hints::default().is_empty());
    }

    #[test]
    fn cells_and_columns_go_both_ways() {
        let buffer = Buffer::new("abcdef");
        let hints = [
            next(0, "xx"),
            previous(2, "yyy"),
            next(2, "z"),
            next(4, "w"),
            previous(6, "vv"),
        ];
        let hints = Hints::new(&hints, &buffer, None, Hsla::default());
        // xx|a|b|yyyzc|dw|e|f|vv
        let cells: Vec<usize> = (0..=6)
            .map(|c| hints.cell_in_row(TextPoint::new(0, c)))
            .collect();
        assert_eq!(cells, vec![2, 3, 4, 9, 11, 12, 13]);
        let column = |cell| hints.column_in_row(0, cell);
        for (c, cell) in cells.iter().enumerate() {
            assert_eq!(column(*cell), c);
        }
        assert_eq!(column(0), 0);
        assert_eq!((4..=8).map(column).collect::<Vec<_>>(), vec![2; 5]);
        assert_eq!((10..=11).map(column).collect::<Vec<_>>(), vec![4; 2]);
        // Past the row's end it counts on, for the caller to stop.
        assert_eq!((13..=16).map(column).collect::<Vec<_>>(), [6, 6, 6, 7]);
        // The cells are where the shaper's line has the carets.
        let line = map_line(&buffer, &hints);
        for (c, cell) in cells.iter().enumerate() {
            assert_eq!(line.display_byte_for_char(c), *cell);
        }
    }

    fn map_line(buffer: &Buffer, hints: &Hints) -> DisplayLine {
        let map = DisplayMap {
            hints: hints.clone(),
            ..Default::default()
        };
        map.display_line(buffer, 0, &buffer.line(0), &(0..buffer.line_len(0)))
    }

    #[test]
    fn a_wrapped_rows_hints_stay_with_their_text() {
        let text = "let total = add(first, second) + more(of, the, same);";
        let buffer = Buffer::new(text);
        let hints = [
            previous(0, "0"),
            next(0, "1"),
            previous(9, ": u32"),
            next(16, "a: "),
            previous(21, "+"),
            next(21, "-"),
            next(23, "b: "),
            previous(30, "?"),
            next(37, "c: "),
            previous(text.len(), ": T"),
            next(text.len(), "!"),
        ];
        for cols in 9..60 {
            let map = map(&buffer, &hints, Some(cols));
            let all = map.hints.row(0).len();
            let mut seen = 0;
            let mut chars = 0;
            for seg in 0..map.rows[0].segments.len() {
                let range = map.segment_range(&buffer, 0, seg);
                assert_eq!(range.start, chars);
                chars = range.end;
                let line = map.display_line(&buffer, 0, text, &range);
                seen += line.hints.len();
                let width = line.text.chars().count();
                assert!(width <= cols, "{width} in {cols}: {:?}", line.text);
                check_round_trips(&line);
                for h in &line.hints {
                    let column = range.start + h.column;
                    match h.side {
                        Side::Previous => assert!(column == 0 || h.column > 0),
                        Side::Next => assert!(column == text.len() || column < range.end),
                    }
                }
            }
            assert_eq!((seen, chars), (all, text.len()), "at {cols}");
        }
    }

    #[test]
    fn hints_never_leave_a_wrapped_row_without_room() {
        // However many and long, with a char's own cell they fit a row.
        let buffer = Buffer::new("ab");
        let long = "n".repeat(50);
        let hints = [
            previous(1, &long),
            previous(1, &long),
            next(1, &long),
            next(1, "k:"),
        ];
        for cols in 1..40 {
            let map = map(&buffer, &hints, Some(cols));
            for seg in 0..map.rows[0].segments.len() {
                let range = map.segment_range(&buffer, 0, seg);
                let line = map.display_line(&buffer, 0, "ab", &range);
                assert!(line.text.chars().count() <= cols, "{:?}", line.text);
            }
        }
    }

    #[test]
    fn wrapping_without_hints_is_as_it_was() {
        for text in ["", "a b c d e f g", "\tone\ttwo three", "abcdefghij kl"] {
            for cols in 1..12 {
                let plain = wrap_points(text, 4, cols, &[]);
                let none = cells_by_char(&[], text.chars().count());
                assert!(none.is_empty());
                let zeros = vec![0; text.chars().count()];
                assert_eq!(wrap_points(text, 4, cols, &zeros), plain);
            }
        }
        // One hint of 3 on `b` sends it to the next row.
        assert_eq!(wrap_points("a b c", 4, 5, &[]), vec![0]);
        assert_eq!(wrap_points("a b c", 4, 5, &[0, 0, 3, 0, 0]), vec![0, 2, 4]);
    }

    #[test]
    fn a_folded_rows_hints_are_those_of_its_shown_text() {
        let text = "fn f() {\n    g(1);\n}";
        let buffer = Buffer::new(text);
        let close = text.len() - 1;
        let hints = [
            previous(7, "A"),
            previous(8, "B"),
            next(8, "C"),
            next(15, "n: "),
            previous(close, "D"),
            next(close, "E"),
            previous(close + 1, " // fn f"),
        ];
        let mut map = map(&buffer, &hints, None);
        // One that hides ` {`'s end too, so the head ends inside its row.
        for (inner, head) in [(7..close, "fn f() A"), (8..close, "fn f() A{BC")] {
            map.folds = vec![Folded {
                start_row: 0,
                end_row: 2,
                inner: inner.clone(),
            }];
            map.rebuild(&buffer, None);
            let cols = map.shown_cols(&buffer, 0, 0);
            assert_eq!(cols, 0..inner.start);
            let line = map.display_line(&buffer, 0, "fn f() {", &cols);
            assert_eq!(line.text, head);
            check_round_trips(&line);
            let (at, column) = map.display_line_at(&buffer, TextPoint::new(0, 3));
            assert_eq!((at.text.as_str(), column), (head, 3));
            let tail = map.display_tail(&buffer, 2, "}", 0);
            assert_eq!(tail.text, "DE} // fn f");
            check_round_trips(&tail);
        }
        // Inside a row, what is before the tail's text is hidden with it.
        let buffer = Buffer::new("x {\ny })");
        let hints = [previous(6, "A"), next(6, "B"), previous(8, "C")];
        let map = self::map(&buffer, &hints, None);
        let tail = map.display_tail(&buffer, 1, "y })", 2);
        assert_eq!(tail.text, "B})C");
        check_round_trips(&tail);
    }

    #[test]
    fn rows_keep_a_caret_under_itself() {
        let text = "let a = f(1);\nlet bb = g(2);\n\nabcdefghijklmnopqrstuvwxyz";
        let buffer = Buffer::new(text);
        // let a: i32 = f(k: 1);
        // let bb = g(2);
        let hints = [previous(5, ": i32"), next(10, "k: ")];
        let map = map(&buffer, &hints, None);
        // After `k: ` is under cell 18, past the second row's end.
        let (second, goal) = map.move_rows(&buffer, 10, None, 1);
        assert_eq!(goal, 18);
        assert_eq!(buffer.offset_to_point(second), TextPoint::new(1, 14));
        let (empty, goal) = map.move_rows(&buffer, second, Some(goal), 1);
        assert_eq!(buffer.offset_to_point(empty), TextPoint::new(2, 0));
        let (last, goal) = map.move_rows(&buffer, empty, Some(goal), 1);
        assert_eq!(buffer.offset_to_point(last), TextPoint::new(3, 18));
        // And back to where it was.
        let (back, _) = map.move_rows(&buffer, last, Some(goal), -3);
        assert_eq!(back, 10);
        // Up into a hint is the char it is at.
        for cell in 5..=10 {
            let (up, _) = map.move_rows(&buffer, 14 + cell, None, -1);
            assert_eq!(up, 5, "from {cell}");
        }
        let (up, _) = map.move_rows(&buffer, 14 + 11, None, -1);
        assert_eq!(up, 6);
        // Past the ends.
        assert_eq!(map.move_rows(&buffer, 10, None, -1).0, 0);
        assert_eq!(map.move_rows(&buffer, last, None, 1).0, text.len());
    }

    #[test]
    fn rows_without_hints_keep_the_char_column() {
        let buffer = Buffer::new("\tabc\nabcdef\nab");
        let map = map(&buffer, &[], None);
        let mut cursor = Cursor::new(&buffer);
        for head in 0..=buffer.len_chars() {
            for (delta, up) in [(1, false), (-1, true), (2, false), (-2, true)] {
                cursor.set_cursor(&buffer, head);
                cursor.move_page(&buffer, 1 + usize::from(delta % 2 == 0), up, false);
                let (moved, _) = map.move_rows(&buffer, head, None, delta);
                assert_eq!(moved, cursor.selection.head, "{head} by {delta}");
            }
        }
    }

    #[test]
    fn every_wrapped_row_can_be_moved_to() {
        let text = "aaaa bbbbbb cc dddddddd e\nffffffffffffffffffff g";
        let buffer = Buffer::new(text);
        let hints = [previous(4, ": T"), next(5, "n: "), previous(14, "?")];
        for hints in [&hints[..], &[]] {
            for cols in 9..30 {
                let map = map(&buffer, hints, Some(cols));
                for head in 0..=text.len() {
                    let at = buffer.offset_to_point(head);
                    let d = map.display_row(at.row, at.column);
                    for (delta, target) in [(1, d + 1), (-1, d.wrapping_sub(1))] {
                        if target >= map.total {
                            continue;
                        }
                        // Also when it aims far past the row's end.
                        for goal in [None, Some(0), Some(99)] {
                            let (moved, _) = map.move_rows(&buffer, head, goal, delta);
                            let to = buffer.offset_to_point(moved);
                            assert_eq!(map.display_row(to.row, to.column), target);
                        }
                    }
                }
            }
        }
    }

    fn heads(cursor: &Cursor) -> Vec<usize> {
        cursor.selections().iter().map(|s| s.head).collect()
    }

    /// The row and column of the only caret.
    fn at(cursor: &Cursor, buffer: &Buffer) -> (usize, usize) {
        assert_eq!(cursor.selections().len(), 1);
        let at = cursor.cursor_point(buffer);
        (at.row, at.column)
    }

    #[test]
    fn the_primary_carets_goal_wins_where_carets_meet() {
        let wide = "abcdefghijklmnopqrstuvwxyz";
        let buffer = Buffer::new(&format!("{wide}\nab\n{wide}"));
        let code_vision = |mut map: DisplayMap| {
            map.lenses = vec![2];
            map.rebuild(&buffer, None);
            map
        };
        let elsewhere = [next(buffer.len_chars(), "n")];
        for map in [
            map(&buffer, &[], None),
            code_vision(map(&buffer, &[], None)),
            map(&buffer, &elsewhere, None),
            map(&buffer, &[], Some(40)),
        ] {
            for (first, primary) in [(20, 5), (5, 20)] {
                for select in [false, true] {
                    let mut cursor = Cursor::new(&buffer);
                    let mut goals = Goals::default();
                    cursor.set_cursor(&buffer, first);
                    cursor.add_caret_at(&buffer, primary);
                    map.move_carets(&mut cursor, &mut goals, &buffer, 1, select);
                    assert_eq!(at(&cursor, &buffer), (1, 2));
                    map.move_carets(&mut cursor, &mut goals, &buffer, 1, select);
                    assert_eq!(at(&cursor, &buffer), (2, primary));
                }
            }
        }
    }

    #[test]
    fn each_caret_keeps_its_own_goal() {
        let buffer = Buffer::new("abcdef\nabcdef\nx\nx\nabcdef\nabcdef");
        for hints in [
            &[][..],
            &[next(0, "n: "), previous(buffer.len_chars(), ": T")],
        ] {
            let map = map(&buffer, hints, None);
            let mut cursor = Cursor::new(&buffer);
            let mut goals = Goals::default();
            cursor.set_cursor(&buffer, buffer.point_to_offset(TextPoint::new(1, 5)));
            cursor.add_caret_at(&buffer, buffer.point_to_offset(TextPoint::new(2, 0)));
            for _ in 0..3 {
                map.move_carets(&mut cursor, &mut goals, &buffer, 1, false);
            }
            let found: Vec<TextPoint> = heads(&cursor)
                .into_iter()
                .map(|head| buffer.offset_to_point(head))
                .collect();
            assert_eq!(found, [TextPoint::new(4, 5), TextPoint::new(5, 0)]);
        }
    }

    #[test]
    fn added_and_moved_carets_share_their_goals() {
        // The second caret is on the short row, aiming for cell 5.
        let buffer = Buffer::new("abcdef\nx\nabcdef\nabcdef");
        let hints = [previous(buffer.len_chars(), ": T")];
        let plain = map(&buffer, &[], None);
        let hinted = map(&buffer, &hints, None);
        // Also when the hints come or go in between.
        for maps in [
            [&plain, &plain],
            [&hinted, &hinted],
            [&plain, &hinted],
            [&hinted, &plain],
        ] {
            let mut cursor = Cursor::new(&buffer);
            let mut goals = Goals::default();
            cursor.set_cursor(&buffer, 5);
            maps[0].add_caret(&mut cursor, &mut goals, &buffer, 1);
            assert_eq!(heads(&cursor), [5, 8]);
            maps[1].move_carets(&mut cursor, &mut goals, &buffer, 1, false);
            assert_eq!(heads(&cursor), [8, 14]);
            maps[0].move_carets(&mut cursor, &mut goals, &buffer, 1, false);
            assert_eq!(heads(&cursor), [14, 21]);
            // And the other way round.
            cursor.set_cursor(&buffer, 5);
            maps[0].move_carets(&mut cursor, &mut goals, &buffer, 1, false);
            assert_eq!(heads(&cursor), [8]);
            maps[1].add_caret(&mut cursor, &mut goals, &buffer, 1);
            assert_eq!(heads(&cursor), [8, 14]);
        }
        // A horizontal move forgets it.
        let mut cursor = Cursor::new(&buffer);
        let mut goals = Goals::default();
        cursor.set_cursor(&buffer, 5);
        hinted.move_carets(&mut cursor, &mut goals, &buffer, 1, false);
        cursor.move_left(&buffer, false);
        hinted.move_carets(&mut cursor, &mut goals, &buffer, 1, false);
        assert_eq!(heads(&cursor), [9]);
    }

    #[test]
    fn a_goal_in_one_count_is_never_read_in_the_other() {
        let buffer = Buffer::new("aaaa bbbb cccc\naaaa bbbb cccc\naaaa bbbb cccc");
        // `aaaa bbbb ` and `cccc`.
        let wrapped = map(&buffer, &[], Some(10));
        let whole = map(&buffer, &[], None);
        assert_eq!(wrapped.rows[0].segments, vec![0, 10]);
        let mut cursor = Cursor::new(&buffer);
        let mut goals = Goals::default();
        // Added by the row's columns (12), moved by the segment's (2).
        cursor.set_cursor(&buffer, 12);
        wrapped.add_caret(&mut cursor, &mut goals, &buffer, 1);
        assert_eq!((heads(&cursor), goals), (vec![12, 27], Goals::Rows));
        wrapped.move_carets(&mut cursor, &mut goals, &buffer, 1, false);
        assert_eq!((heads(&cursor), goals), (vec![17, 32], Goals::Segments));
        // And back: 2 on the second row, not its first segment's end.
        wrapped.move_carets(&mut cursor, &mut goals, &buffer, 1, false);
        assert_eq!(heads(&cursor), vec![27, 42]);
        wrapped.add_caret(&mut cursor, &mut goals, &buffer, -1);
        assert_eq!((heads(&cursor), goals), (vec![12, 27, 42], Goals::Rows));
        // Wrapping goes off.
        cursor.set_cursor(&buffer, 12);
        wrapped.move_carets(&mut cursor, &mut goals, &buffer, 2, false);
        assert_eq!(heads(&cursor), vec![27]);
        whole.move_carets(&mut cursor, &mut goals, &buffer, 1, false);
        assert_eq!((heads(&cursor), goals), (vec![42], Goals::Rows));
    }

    #[test]
    fn a_click_on_a_wrapped_rows_last_hint_stays_on_the_row() {
        let text = "aaaa bbbb cccc";
        let buffer = Buffer::new(text);
        let click = |hints: &[Hint], cols: usize, seg: usize, byte: usize| {
            let map = map(&buffer, hints, Some(cols));
            let range = map.segment_range(&buffer, 0, seg);
            let line = map.display_line(&buffer, 0, text, &range);
            let continues = map.continues(0, seg);
            let column = line.clicked_column(byte, &range, continues);
            let there = map.display_row(0, column);
            (line.text, column, there)
        };
        // A type ends the first row, its last char a blank.
        let hints = [previous(10, ":T")];
        for byte in 10..=12 {
            let expected = ("aaaa bbbb :T".to_string(), 9, 0);
            assert_eq!(click(&hints, 12, 0, byte), expected);
        }
        assert_eq!(click(&hints, 12, 0, 3).1, 3);
        // On the row the text ends on, its end is one.
        let hints = [previous(14, ":T")];
        for byte in 4..=6 {
            let expected = ("cccc:T".to_string(), 14, 1);
            assert_eq!(click(&hints, 10, 1, byte), expected);
        }
        // Without a hint at the end, a click there is as it was.
        for hints in [&[][..], &[next(0, "n")], &[next(10, "n")]] {
            let (line, column, there) = click(hints, 11, 0, 99);
            assert!(line.ends_with("bbbb "));
            assert_eq!((column, there), (10, 1));
        }
    }

    #[test]
    fn a_selection_from_a_wrap_point_is_on_the_next_row_alone() {
        let on = |selection: Range<usize>, row: Range<usize>, continues| {
            selection_on_row(&selection, &row, continues).map(|s| (s.cols, s.before, s.after))
        };
        // Rows of 10..20, and 20..25 after its wrap point.
        assert_eq!(on(20..22, 10..20, true), None);
        assert_eq!(on(20..22, 20..25, false), Some((0..2, false, false)));
        // One that comes up to it or goes over it is on both.
        assert_eq!(on(15..20, 10..20, true), Some((5..10, false, false)));
        assert_eq!(on(19..22, 10..20, true), Some((9..10, false, true)));
        assert_eq!(on(19..22, 20..25, false), Some((0..2, true, false)));
        // From a line's real end its break is selected, with its hints.
        let end = selection_on_row(&(20..22), &(10..20), false).unwrap();
        assert_eq!((end.cols.clone(), end.after), (10..10, true));
        let l = line("abcdefghij", &[previous(10, ": T")]);
        assert_eq!(&l.text[l.selected_bytes(&end)], ": T");
        // An empty line's too.
        assert_eq!(on(5..9, 5..5, false), Some((0..0, false, true)));
        // Nothing, or on other rows.
        assert_eq!(on(12..12, 10..20, false), None);
        assert_eq!(on(21..22, 10..20, false), None);
        assert_eq!(on(2..9, 10..20, false), None);
    }

    #[test]
    fn only_the_hints_take_their_style() {
        let run = |len: usize, l: f32| TextRun {
            len,
            font: gpui::font("mono"),
            color: gpui::hsla(0., 0., l, 1.),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let styled = |runs: &[(usize, f32)], hints: &[(usize, usize)]| {
            let spans: Vec<HintSpan> = hints
                .iter()
                .map(|(start, end)| HintSpan {
                    bytes: *start..*end,
                    column: 0,
                    side: Side::Next,
                })
                .collect();
            let runs = runs.iter().map(|(len, l)| run(*len, *l)).collect();
            style_hints(runs, &spans, |len| run(len, 1.))
                .iter()
                .map(|r| (r.len, r.color.l))
                .collect::<Vec<_>>()
        };
        // Inside a run, across two, at both ends, and two in a row.
        assert_eq!(
            styled(&[(5, 0.5)], &[(2, 4)]),
            vec![(2, 0.5), (2, 1.), (1, 0.5)]
        );
        assert_eq!(
            styled(&[(3, 0.5), (3, 0.25)], &[(2, 4)]),
            vec![(2, 0.5), (1, 1.), (1, 1.), (2, 0.25)]
        );
        assert_eq!(
            styled(&[(6, 0.5)], &[(0, 1), (3, 4), (4, 6)]),
            vec![(1, 1.), (2, 0.5), (1, 1.), (2, 1.)]
        );
    }
}
