//! The terminal's find bar: every match of a query in the grid, the screen
//! and the scrollback, through Alacritty's own regex search over the cells
//! (`term::search`: wrapped lines are one line to it, a wide character one
//! character). The matches are grid ranges, kept right as output arrives by
//! scanning again; the current one is followed across the scan by its line's
//! text, as the lines move up into the scrollback.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Direction, Line, Point};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use alacritty_terminal::term::Term;
use std::ops::Range;

/// The find bar's toggles, as the editor's bar has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

/// What the bar's counter shows: the current match (0-based) of `count`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchStatus {
    pub current: Option<usize>,
    pub count: usize,
}

/// A match's part on one row of the viewport, for painting: the columns it
/// covers (a wide character's spacer included) and whether it is current.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchSpan {
    pub row: usize,
    pub cols: Range<usize>,
    pub current: bool,
}

/// What the find bar hides of the grid when it lies over it: the top
/// `rows` rows from column `from_col` to the right edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cover {
    pub rows: usize,
    pub from_col: usize,
}

/// How many lines the view goes back so that a current match on viewport
/// row `row`, over the columns `cols` of that row, is not under `cover`
/// (seen on a screen: the bar hid a match in the grid's top-right corner,
/// counted as in view). Only as far as the scrollback goes, `history_above`
/// lines; none for a match the bar does not hide.
pub fn lines_to_uncover(
    row: usize,
    cols: &Range<usize>,
    cover: Cover,
    history_above: usize,
) -> usize {
    if row < cover.rows && cols.end > cover.from_col {
        (cover.rows - row).min(history_above)
    } else {
        0
    }
}

/// Where the current match was: its start, its line's text and the
/// scrollback's length then, to find it again after the grid moved.
#[derive(Clone, Debug)]
struct Anchor {
    start: Point,
    line_text: String,
    history: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct Search {
    regex: RegexSearch,
    options: SearchOptions,
    matches: Vec<Match>,
    current: Option<usize>,
    anchor: Option<Anchor>,
}

/// The pattern the grid's regex search runs: the query escaped unless it
/// is a regex, with the case decided here rather than by Alacritty's
/// smart case. Whole words are checked on the cells after the match
/// (`is_whole_word`), as the editor's bar checks its neighbours.
fn pattern(query: &str, options: SearchOptions) -> String {
    let body = if options.regex {
        query.to_string()
    } else {
        regex::escape(query)
    };
    let case = if options.case_sensitive { "-i" } else { "i" };
    format!("(?{case}:{body})")
}

/// The editor's message for a bad pattern: the last line of the regex
/// crate's error.
fn error_message(query: &str, options: SearchOptions) -> Option<String> {
    if !options.regex {
        return None;
    }
    regex::Regex::new(query).err().map(|e| {
        e.to_string()
            .lines()
            .last()
            .unwrap_or("bad pattern")
            .trim()
            .to_string()
    })
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The text of a grid line (one row, wrapped or not), for the anchor.
fn line_text<T>(term: &Term<T>, line: Line) -> String {
    if line < term.topmost_line() || line > term.bottommost_line() {
        return String::new();
    }
    let row = &term.grid()[line];
    (0..term.columns()).map(|c| row[Column(c)].c).collect()
}

/// The character before `point` in reading order (across a wrap), if any.
fn char_before<T>(term: &Term<T>, point: Point) -> Option<char> {
    if point.column.0 > 0 {
        let cell = &term.grid()[point.line][point.column - 1];
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) && point.column.0 > 1 {
            return Some(term.grid()[point.line][point.column - 2].c);
        }
        return Some(cell.c);
    }
    let above = Line(point.line.0 - 1);
    if above < term.topmost_line() {
        return None;
    }
    let last = term.grid()[above][term.last_column()].clone();
    last.flags
        .contains(Flags::WRAPLINE)
        .then_some(last.c)
        .filter(|_| !last.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER))
}

/// The character after `point` in reading order (across a wrap), if any.
fn char_after<T>(term: &Term<T>, point: Point) -> Option<char> {
    let row = &term.grid()[point.line];
    let mut col = point.column;
    if row[col].flags.contains(Flags::WIDE_CHAR) {
        col += 1;
    }
    if col < term.last_column() {
        return Some(row[col + 1].c);
    }
    if !row[term.last_column()].flags.contains(Flags::WRAPLINE) {
        return None;
    }
    let below = Line(point.line.0 + 1);
    if below > term.bottommost_line() {
        return None;
    }
    Some(term.grid()[below][Column(0)].c)
}

fn is_whole_word<T>(term: &Term<T>, m: &Match) -> bool {
    let first = term.grid()[m.start().line][m.start().column].c;
    let last = term.grid()[m.end().line][m.end().column].c;
    let before = char_before(term, *m.start());
    let after = char_after(term, *m.end());
    let joined_before = is_word(first) && before.is_some_and(is_word);
    let joined_after = is_word(last) && after.is_some_and(is_word);
    !joined_before && !joined_after
}

impl Search {
    /// Compiles `query`; `Err` holds the bar's message (empty for an empty
    /// query, which has nothing to show).
    pub(crate) fn new(query: &str, options: SearchOptions) -> Result<Search, String> {
        if query.is_empty() {
            return Err(String::new());
        }
        if let Some(message) = error_message(query, options) {
            return Err(message);
        }
        let regex = RegexSearch::new(&pattern(query, options)).map_err(|e| e.to_string())?;
        Ok(Search {
            regex,
            options,
            matches: Vec::new(),
            current: None,
            anchor: None,
        })
    }

    /// Every match in the grid, top (oldest scrollback) to bottom.
    fn scan<T>(&mut self, term: &Term<T>) {
        let start = Point::new(term.topmost_line(), Column(0));
        let end = Point::new(term.bottommost_line(), term.last_column());
        let found: Vec<Match> =
            RegexIter::new(start, end, Direction::Right, term, &mut self.regex).collect();
        self.matches = if self.options.whole_word {
            found
                .into_iter()
                .filter(|m| is_whole_word(term, m))
                .collect()
        } else {
            found
        };
    }

    /// A new query's first scan: the current match is the first at or after
    /// `origin` (the previous query's current match), else the oldest, the
    /// first in the scrollback (Fleet: "1" then "17" over `seq 1 200` is 1/12
    /// on line 17, M10 editor forms).
    pub(crate) fn seat<T>(&mut self, term: &Term<T>, origin: Option<Point>) {
        self.scan(term);
        self.current = if self.matches.is_empty() {
            None
        } else {
            let after = origin.and_then(|o| self.matches.iter().position(|m| *m.start() >= o));
            Some(after.unwrap_or(0))
        };
        self.set_anchor(term);
    }

    /// The grid changed (output, a resize, a clear): scans again and finds
    /// the current match where its line went. Lines only move up, by as
    /// many as the scrollback grew, so the match at its old column on a
    /// line with the same text, at or above that row, is it; else the
    /// first match after its old place, else the last.
    pub(crate) fn rescan<T>(&mut self, term: &Term<T>) {
        self.scan(term);
        let Some(anchor) = self.anchor.clone() else {
            self.current = None;
            return;
        };
        if self.matches.is_empty() {
            self.current = None;
            return;
        }
        let grown = term.history_size() as i32 - anchor.history as i32;
        let moved = Point::new(anchor.start.line - grown.max(0), anchor.start.column);
        let same = |m: &Match, at: Line| {
            m.start().line == at
                && m.start().column == anchor.start.column
                && line_text(term, at) == anchor.line_text
        };
        let found = self
            .matches
            .iter()
            .position(|m| same(m, moved.line))
            .or_else(|| {
                self.matches
                    .iter()
                    .rposition(|m| m.start().line <= anchor.start.line && same(m, m.start().line))
            })
            .or_else(|| self.matches.iter().position(|m| *m.start() >= moved))
            .unwrap_or(self.matches.len() - 1);
        self.current = Some(found);
        self.set_anchor(term);
    }

    fn set_anchor<T>(&mut self, term: &Term<T>) {
        self.anchor = self.current_match().map(|m| Anchor {
            start: *m.start(),
            line_text: line_text(term, m.start().line),
            history: term.history_size(),
        });
    }

    /// Next (`forward`, toward newer output) or previous, round the ends.
    pub(crate) fn step<T>(&mut self, term: &Term<T>, forward: bool) {
        let n = self.matches.len();
        if n == 0 {
            return;
        }
        self.current = Some(match self.current {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if forward => 0,
            None => n - 1,
        });
        self.set_anchor(term);
    }

    pub(crate) fn current_match(&self) -> Option<&Match> {
        self.current.and_then(|i| self.matches.get(i))
    }

    pub(crate) fn status(&self) -> SearchStatus {
        SearchStatus {
            current: self.current,
            count: self.matches.len(),
        }
    }

    /// The matches' parts on the viewport's rows.
    /// The matches on the rows painted: the `above` rows of the scrollback
    /// over the screen (pixel scrolling) and the screen's, counted from the
    /// first painted.
    pub(crate) fn spans<T>(&self, term: &Term<T>, above: usize) -> Vec<MatchSpan> {
        let offset = term.grid().display_offset() as i32 + above as i32;
        let rows = term.screen_lines() as i32 + above as i32;
        let top = Line(-offset);
        let bottom = Line(rows - 1 - offset);
        let last = term.last_column();
        // The matches are in grid order: skip those ending above the view.
        let first = self.matches.partition_point(|m| m.end().line < top);
        let mut spans = Vec::new();
        for (i, m) in self.matches.iter().enumerate().skip(first) {
            if m.start().line > bottom {
                break;
            }
            let mut end = *m.end();
            if term.grid()[end.line][end.column]
                .flags
                .contains(Flags::WIDE_CHAR)
                && end.column < last
            {
                end.column += 1;
            }
            let mut line = m.start().line.max(top);
            while line <= end.line.min(bottom) {
                let from = if line == m.start().line {
                    m.start().column.0
                } else {
                    0
                };
                let to = if line == end.line {
                    end.column.0
                } else {
                    last.0
                };
                spans.push(MatchSpan {
                    row: (line.0 + offset) as usize,
                    cols: from..to + 1,
                    current: self.current == Some(i),
                });
                line += 1;
            }
        }
        spans
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::test::{mock_term, TermSize};
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    fn opts() -> SearchOptions {
        SearchOptions::default()
    }

    fn starts(search: &Search) -> Vec<(i32, usize)> {
        search
            .matches
            .iter()
            .map(|m| (m.start().line.0, m.start().column.0))
            .collect()
    }

    /// A terminal of `cols` x `rows` keeping `history` lines, fed `bytes`.
    fn fed(cols: usize, rows: usize, history: usize, bytes: &[u8]) -> Term<VoidListener> {
        let config = Config {
            scrolling_history: history,
            ..Config::default()
        };
        let mut term = Term::new(config, &TermSize::new(cols, rows), VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, bytes);
        term
    }

    #[test]
    fn a_match_under_the_bar_is_scrolled_out_from_under_it() {
        // The bar over the top two rows from column 60 of 100.
        let cover = Cover {
            rows: 2,
            from_col: 60,
        };
        // Under it: down to the bar's last row, as far as the scrollback goes.
        assert_eq!(lines_to_uncover(0, &(90..96), cover, 50), 2);
        assert_eq!(lines_to_uncover(1, &(55..61), cover, 50), 1);
        assert_eq!(lines_to_uncover(0, &(90..96), cover, 1), 1);
        assert_eq!(lines_to_uncover(0, &(90..96), cover, 0), 0);
        // Beside it, below it, or the bar closed.
        assert_eq!(lines_to_uncover(0, &(10..60), cover, 50), 0);
        assert_eq!(lines_to_uncover(2, &(90..96), cover, 50), 0);
        assert_eq!(lines_to_uncover(0, &(90..96), Cover::default(), 50), 0);
    }

    #[test]
    fn finds_ignoring_case_unless_asked() {
        let term = mock_term("Foo foo\r\nFOO bar\r\nnothing");
        let mut s = Search::new("foo", opts()).unwrap();
        s.seat(&term, None);
        assert_eq!(starts(&s), vec![(0, 0), (0, 4), (1, 0)]);
        // An uppercase query does not turn Alacritty's smart case on.
        let mut s = Search::new("FOO", opts()).unwrap();
        s.seat(&term, None);
        assert_eq!(s.status().count, 3);
        let mut s = Search::new(
            "foo",
            SearchOptions {
                case_sensitive: true,
                ..opts()
            },
        )
        .unwrap();
        s.seat(&term, None);
        assert_eq!(starts(&s), vec![(0, 4)]);
    }

    #[test]
    fn plain_text_is_not_a_regex() {
        let term = mock_term("a.b axb\r\n(x)");
        let mut s = Search::new("a.b", opts()).unwrap();
        s.seat(&term, None);
        assert_eq!(starts(&s), vec![(0, 0)]);
        let mut s = Search::new("(x)", opts()).unwrap();
        s.seat(&term, None);
        assert_eq!(starts(&s), vec![(1, 0)]);
        let regex = SearchOptions {
            regex: true,
            ..opts()
        };
        let mut s = Search::new("a.b", regex).unwrap();
        s.seat(&term, None);
        assert_eq!(starts(&s), vec![(0, 0), (0, 4)]);
        assert!(Search::new("(", regex).unwrap_err().contains("unclosed"));
        assert_eq!(Search::new("", opts()).unwrap_err(), "");
    }

    #[test]
    fn whole_words_check_the_neighbours() {
        let term = mock_term("cat concat cat_ cats (cat)\r\n-x- x");
        let words = SearchOptions {
            whole_word: true,
            ..opts()
        };
        let mut s = Search::new("cat", words).unwrap();
        s.seat(&term, None);
        assert_eq!(starts(&s), vec![(0, 0), (0, 22)]);
        // A query edged with punctuation matches where it stands alone.
        let mut s = Search::new("-x-", words).unwrap();
        s.seat(&term, None);
        assert_eq!(starts(&s), vec![(1, 0)]);
    }

    #[test]
    fn a_wrapped_line_is_one_line() {
        // "hello" wraps after "hel" on a three-column grid.
        let term = mock_term("hel\nlo \r\nxyz");
        let mut s = Search::new("hello", opts()).unwrap();
        s.seat(&term, None);
        assert_eq!(s.status().count, 1);
        let spans = s.spans(&term, 0);
        assert_eq!(
            spans,
            vec![
                MatchSpan {
                    row: 0,
                    cols: 0..3,
                    current: true
                },
                MatchSpan {
                    row: 1,
                    cols: 0..2,
                    current: true
                },
            ]
        );
    }

    #[test]
    fn a_wide_character_spans_its_two_cells() {
        let term = mock_term("a汉字b");
        let mut s = Search::new("汉字", opts()).unwrap();
        s.seat(&term, None);
        assert_eq!(s.status().count, 1);
        assert_eq!(s.spans(&term, 0)[0].cols, 1..5);
    }

    #[test]
    fn steps_round_and_seats_at_the_oldest() {
        let term = mock_term("x\r\nx\r\n-\r\nx");
        let mut s = Search::new("x", opts()).unwrap();
        s.seat(&term, None);
        assert_eq!(s.status().current, Some(0));
        s.step(&term, false);
        assert_eq!(s.status().current, Some(2));
        s.step(&term, true);
        assert_eq!(s.status().current, Some(0));
        s.step(&term, true);
        assert_eq!(s.status().current, Some(1));
        // A changed query starts from the current match.
        let origin = s.current_match().map(|m| *m.start());
        s.seat(&term, origin);
        assert_eq!(s.status().current, Some(1));
    }

    #[test]
    fn searches_the_scrollback_and_follows_output() {
        let mut text = Vec::new();
        for i in 0..30 {
            text.extend_from_slice(format!("line {i}\r\n").as_bytes());
        }
        let mut term = fed(20, 5, 100, &text);
        assert!(term.history_size() > 20);
        let mut s = Search::new("line 1", opts()).unwrap();
        s.seat(&term, None);
        // line 1 and line 10–19, all in the scrollback.
        assert_eq!(s.status().count, 11);
        assert!(s.matches.iter().all(|m| m.start().line.0 < 0));
        // Not in view: no spans; the oldest one is current.
        assert!(s.spans(&term, 0).is_empty());
        assert_eq!(s.status().current, Some(0));
        s.step(&term, false);
        s.step(&term, false);
        s.step(&term, false);
        let current = s.current_match().unwrap().clone();
        assert_eq!(line_text(&term, current.start().line).trim_end(), "line 17");

        // More output pushes every line up; the current match stays on "line 17".
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"line 1x\r\nmore\r\nmore\r\n");
        s.rescan(&term);
        assert_eq!(s.status().count, 12);
        let now = s.current_match().unwrap();
        assert_eq!(line_text(&term, now.start().line).trim_end(), "line 17");
        assert_eq!(now.start().line, current.start().line - 3);

        // Scrolled to it, it is painted as current.
        term.scroll_to_point(*s.current_match().unwrap().start());
        let spans = s.spans(&term, 0);
        assert!(spans.iter().any(|sp| sp.current && sp.cols == (0..6)));
    }

    #[test]
    fn follows_the_current_match_once_the_scrollback_is_full() {
        let mut text = Vec::new();
        for i in 0..40 {
            text.extend_from_slice(format!("row {i}\r\n").as_bytes());
        }
        let mut term = fed(20, 4, 10, &text);
        assert_eq!(term.history_size(), 10);
        let mut s = Search::new("row 3", opts()).unwrap();
        s.seat(&term, None);
        // Only row 30–39 are left of the forty; the oldest is current.
        assert_eq!(s.status().count, 10);
        s.step(&term, false);
        s.step(&term, false);
        s.step(&term, false);
        assert_eq!(
            line_text(&term, s.current_match().unwrap().start().line).trim_end(),
            "row 37"
        );
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"x\r\ny\r\n");
        s.rescan(&term);
        assert_eq!(
            line_text(&term, s.current_match().unwrap().start().line).trim_end(),
            "row 37"
        );
        // The line the match was on scrolled away: the next one takes over.
        let mut s = Search::new("row 30", opts()).unwrap();
        s.seat(&term, None);
        assert_eq!(s.status().count, 1);
        parser.advance(&mut term, b"a\r\nb\r\nc\r\nd\r\n");
        s.rescan(&term);
        assert_eq!(
            s.status(),
            SearchStatus {
                current: None,
                count: 0
            }
        );
    }
}
