//! A snippet session: the inserted snippet's tabstops, kept on the same
//! text while the user types, and Tab and Shift+Tab between them.
//!
//! Every caret gets its own copy of the snippet (an instance), and a
//! tabstop's ranges are all its occurrences in all instances: moving to it
//! selects every one, so typing edits the linked occurrences together with
//! the ordinary multi-caret commands. The ranges follow the buffer's edit
//! log ([`Buffer::edits_since`]) the way a view's selections do, with one
//! difference: the current tabstop's ranges (and those holding them) take
//! text typed at either of their ends, the others do not, and an edit that
//! deletes a tabstop strictly inside it removes that tabstop (a nested
//! placeholder typed over). A transformed mirror (`${1/…/…/}`) is
//! rewritten from its tabstop's text when the session leaves that tabstop,
//! as VS Code does.
//!
//! The session ends on `$0`, on Tab past the last tabstop when the snippet
//! has no `$0` (the carets stay where that tabstop was; Fleet, the forms
//! probe's `snippets-rust-tab-past-last-ends.png`), when a caret leaves the
//! snippet's text, on Escape, when the insertion is undone, and when
//! another edit loses track of it. An explicit `$0` is framed from the
//! start, as Fleet does (`snippets-rust-for-expanded-with-final-stop.png`).

use crate::buffer::{Buffer, Edit};
use crate::editor::{Cursor, Selection};
use crate::snippet::{CaretVars, Environment, Expansion, Layout, Snippet, Transform};
use std::ops::Range;

#[derive(Clone, Debug)]
struct Stop {
    index: u32,
    /// Its occurrences; those a removal swallowed are gone.
    ranges: Vec<Placed>,
    choices: Vec<String>,
}

#[derive(Clone, Debug)]
struct Placed {
    instance: usize,
    range: Range<usize>,
    /// The tabstops whose placeholders hold this one.
    parents: Vec<u32>,
}

#[derive(Clone, Debug)]
struct Mirror {
    index: u32,
    instance: usize,
    range: Range<usize>,
    transform: Transform,
}

/// One snippet session over one buffer.
#[derive(Clone, Debug)]
pub struct Session {
    /// Ordered as Tab visits them: 1, 2, … then 0.
    stops: Vec<Stop>,
    mirrors: Vec<Mirror>,
    /// Each instance's whole text.
    bounds: Vec<Range<usize>>,
    /// The instance the primary caret is in.
    primary: usize,
    current: usize,
    seen_version: u64,
    /// The undo stack's depth with the insertion on it.
    undo_depth: usize,
    lost: bool,
}

/// Where a jump left the carets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Jump {
    /// On a tabstop; the session goes on.
    Stop,
    /// On `$0` or past the last tabstop: the session is over.
    Finished,
    /// Nowhere to go (Shift+Tab on the first tabstop).
    Stayed,
}

/// Where `pos` lands after `edit`. `right`: text put exactly at `pos`
/// comes before it (the end of a range that grows).
fn shift(pos: usize, e: &Edit, right: bool) -> usize {
    let end = e.offset + e.old_len;
    if pos < e.offset || (pos == e.offset && e.old_len > 0) {
        pos
    } else if pos >= end && pos != e.offset {
        pos + e.new_len - e.old_len
    } else if e.old_len == 0 || pos != e.offset {
        // At a pure insertion, or inside the removed text.
        if right {
            e.offset + e.new_len
        } else {
            e.offset
        }
    } else {
        pos
    }
}

/// `r` after `e`; `None` when a removal swallowed it. `inclusive`: text
/// put at either end joins it.
pub(crate) fn adjust(r: &Range<usize>, e: &Edit, inclusive: bool) -> Option<Range<usize>> {
    let end = e.offset + e.old_len;
    if e.old_len > 0 && e.offset == r.start && end == r.end {
        // Typed over exactly.
        return Some(e.offset..e.offset + e.new_len);
    }
    // Swallowed: a removal over the range, or strictly around an empty one.
    let swallowed = e.offset <= r.start
        && r.end <= end
        && (r.start < r.end || (e.offset < r.start && r.start < end));
    if !inclusive && e.old_len > 0 && swallowed {
        return None;
    }
    let start = shift(r.start, e, !inclusive);
    let stop = shift(r.end, e, inclusive);
    Some(if stop < start {
        start..start
    } else {
        start..stop
    })
}

/// Which of `prefixes` ends at `at`, the longest when several do, as its
/// index and its length in chars. A prefix that starts with a word char
/// must start a word (`xfor` names no `for`); one may hold spaces (`if let`).
pub fn prefix_before(buffer: &Buffer, at: usize, prefixes: &[&str]) -> Option<(usize, usize)> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let longest = prefixes.iter().map(|p| p.chars().count()).max()?;
    let text = buffer.slice(at.saturating_sub(longest)..at);
    let mut best: Option<(usize, usize)> = None;
    for (ix, p) in prefixes.iter().enumerate() {
        let len = p.chars().count();
        if len == 0 || len > at || !text.ends_with(p) {
            continue;
        }
        let start = at - len;
        let starts_word = p.chars().next().is_some_and(word);
        if starts_word && start > 0 && buffer.char_at(start - 1).is_some_and(word) {
            continue;
        }
        if best.is_none_or(|(_, l)| len > l) {
            best = Some((ix, len));
        }
    }
    best
}

fn contains(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

impl Session {
    /// A session over snippets just inserted: `instances` are each copy's
    /// start in the buffer and its expansion, `primary` the one the primary
    /// caret is in. `None` when the snippet has no tabstop to visit
    /// (nothing but `$0`, or plain text).
    pub fn new(
        buffer: &Buffer,
        instances: &[(usize, Expansion)],
        primary: usize,
    ) -> Option<Session> {
        let mut stops: Vec<Stop> = Vec::new();
        let mut mirrors = Vec::new();
        let mut bounds = Vec::new();
        for (instance, (start, expansion)) in instances.iter().enumerate() {
            let len = expansion.text.chars().count();
            bounds.push(*start..start + len);
            let abs = |r: &Range<usize>| start + r.start..start + r.end;
            for s in &expansion.stops {
                if let Some(t) = &s.transform {
                    mirrors.push(Mirror {
                        index: s.index,
                        instance,
                        range: abs(&s.range),
                        transform: t.clone(),
                    });
                    continue;
                }
                let stop = match stops.iter_mut().find(|t| t.index == s.index) {
                    Some(stop) => stop,
                    None => {
                        stops.push(Stop {
                            index: s.index,
                            ranges: Vec::new(),
                            choices: Vec::new(),
                        });
                        stops.last_mut().expect("just pushed")
                    }
                };
                stop.ranges.push(Placed {
                    instance,
                    range: abs(&s.range),
                    parents: s.parents.clone(),
                });
                if stop.choices.is_empty() {
                    stop.choices = s.choices.clone();
                }
            }
        }
        stops.sort_by_key(|s| if s.index == 0 { u32::MAX } else { s.index });
        if stops.iter().all(|s| s.index == 0) {
            return None;
        }
        Some(Session {
            stops,
            mirrors,
            bounds,
            primary: primary.min(instances.len().saturating_sub(1)),
            current: 0,
            seen_version: buffer.version(),
            undo_depth: buffer.undo_depth(),
            lost: false,
        })
    }

    /// Catches up with the edits made since it last looked.
    pub fn sync(&mut self, buffer: &Buffer) {
        if self.seen_version == buffer.version() {
            return;
        }
        let Some(edits) = buffer.edits_since(self.seen_version) else {
            self.lost = true;
            return;
        };
        // A parent of the current tabstop (in the same copy) grows with it.
        let grows: Vec<(usize, u32)> = self
            .stops
            .get(self.current)
            .map(|s| {
                s.ranges
                    .iter()
                    .flat_map(|p| p.parents.iter().map(|&j| (p.instance, j)))
                    .collect()
            })
            .unwrap_or_default();
        for e in &edits {
            for (ix, stop) in self.stops.iter_mut().enumerate() {
                let on = ix == self.current;
                let index = stop.index;
                stop.ranges.retain_mut(|p| {
                    let inclusive = on || grows.contains(&(p.instance, index));
                    match adjust(&p.range, e, inclusive) {
                        Some(r) => {
                            p.range = r;
                            true
                        }
                        None => false,
                    }
                });
            }
            self.mirrors = self
                .mirrors
                .drain(..)
                .filter_map(|mut m| {
                    m.range = adjust(&m.range, e, false)?;
                    Some(m)
                })
                .collect();
            for b in &mut self.bounds {
                *b = adjust(b, e, true).unwrap_or(b.start..b.start);
            }
        }
        self.seen_version = buffer.version();
    }

    /// Whether the session still holds: its insertion not undone, its
    /// place not lost, and every selection inside one copy of the snippet.
    pub fn holds(&self, buffer: &Buffer, selections: &[Selection]) -> bool {
        !self.lost
            && self.seen_version == buffer.version()
            && buffer.undo_depth() >= self.undo_depth
            && selections.iter().all(|s| {
                let r = s.range();
                self.bounds.iter().any(|b| contains(b, &r))
            })
    }

    /// The current tabstop's number.
    pub fn current_index(&self) -> u32 {
        self.stops.get(self.current).map_or(0, |s| s.index)
    }

    /// The current tabstop's choices and the primary copy's range of it.
    pub fn choices(&self) -> Option<(Vec<String>, Range<usize>)> {
        let stop = self.stops.get(self.current)?;
        if stop.choices.is_empty() {
            return None;
        }
        let range = stop
            .ranges
            .iter()
            .find(|p| p.instance == self.primary)
            .or(stop.ranges.first())?
            .range
            .clone();
        Some((stop.choices.clone(), range))
    }

    /// Every tabstop's ranges for painting, `$0` included, `true` for the
    /// active one: the current tabstop's first occurrence in each copy (a
    /// linked occurrence after it is framed as the others are, as Fleet
    /// draws `snippets-js-linked-tabstops.png`). Transformed mirrors are not
    /// framed.
    pub fn boxes(&self) -> Vec<(Range<usize>, bool)> {
        let mut out = Vec::new();
        for (ix, stop) in self.stops.iter().enumerate() {
            let mut seen: Vec<usize> = Vec::new();
            for p in &stop.ranges {
                let first = !seen.contains(&p.instance);
                seen.push(p.instance);
                out.push((p.range.clone(), ix == self.current && first));
            }
        }
        out.sort_by_key(|(r, _)| (r.start, r.end));
        out
    }

    /// The selections the current tabstop puts the carets on, and which of
    /// them is the primary.
    pub fn selections(&self) -> (Vec<Selection>, usize) {
        let Some(stop) = self.stops.get(self.current) else {
            return (Vec::new(), 0);
        };
        let primary = stop
            .ranges
            .iter()
            .position(|p| p.instance == self.primary)
            .unwrap_or(0);
        let sels = stop
            .ranges
            .iter()
            .map(|p| Selection {
                anchor: p.range.start,
                head: p.range.end,
            })
            .collect();
        (sels, primary)
    }

    /// The mirrors of the tabstop being left, rewritten: the edits to make.
    fn mirror_edits(&self, buffer: &Buffer) -> Vec<(Range<usize>, String)> {
        let Some(stop) = self.stops.get(self.current) else {
            return Vec::new();
        };
        self.mirrors
            .iter()
            .filter(|m| m.index == stop.index)
            .filter_map(|m| {
                let source = stop
                    .ranges
                    .iter()
                    .find(|p| p.instance == m.instance)
                    .or(stop.ranges.first())?;
                let text = m.transform.apply(&buffer.slice(source.range.clone()));
                (buffer.slice(m.range.clone()) != text).then(|| (m.range.clone(), text))
            })
            .collect()
    }

    /// The next (or previous) tabstop that still has a range.
    fn step(&self, forward: bool) -> Option<usize> {
        let mut ix = self.current;
        loop {
            ix = if forward { ix + 1 } else { ix.checked_sub(1)? };
            let stop = self.stops.get(ix)?;
            if !stop.ranges.is_empty() {
                return Some(ix);
            }
        }
    }
}

impl Cursor {
    /// Inserts `snippet` at every selection as one undo step, each copy
    /// expanded for its caret (its line's indentation, its selection for
    /// `TM_SELECTED_TEXT`), and puts the carets on the first tabstop. The
    /// session, if the snippet has tabstops to visit; else the carets end
    /// on `$0` or after the text.
    pub fn insert_snippet(
        &mut self,
        buffer: &mut Buffer,
        snippet: &Snippet,
        env: &Environment,
    ) -> Option<Session> {
        self.place_snippet(buffer, snippet, env, 0)
    }

    /// Fleet's `insert-snippet` and Tab after a prefix: `snippet` in place of
    /// the `prefix_len` chars before every caret (the prefix that named it),
    /// as one undo step, so one undo takes it back to the prefix. The
    /// caller checked that every caret is empty with the prefix before it
    /// ([`prefix_before`]).
    pub fn expand_snippet_prefix(
        &mut self,
        buffer: &mut Buffer,
        snippet: &Snippet,
        env: &Environment,
        prefix_len: usize,
    ) -> Option<Session> {
        self.place_snippet(buffer, snippet, env, prefix_len)
    }

    fn place_snippet(
        &mut self,
        buffer: &mut Buffer,
        snippet: &Snippet,
        env: &Environment,
        prefix_len: usize,
    ) -> Option<Session> {
        self.sync(buffer);
        let primary_rank = self.primary_order();
        let count = self.selections().len();
        let mut placed: Vec<(usize, usize, usize, Expansion)> = Vec::new();
        self.run_edit(buffer, false, |buffer, tx, i, sel| {
            let selected = buffer.slice(sel.range());
            let range = sel.range();
            let range = range.start.saturating_sub(prefix_len)..range.end;
            let point = buffer.offset_to_point(range.start);
            let line = buffer.line(point.row);
            let line_indent: String = line
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            let caret = CaretVars {
                selected,
                line: line.trim_end_matches(['\n', '\r']).to_string(),
                word: {
                    let w = crate::editor::word_range_at(buffer, range.start);
                    buffer.slice(w)
                },
                row: point.row,
                index: i,
            };
            let resolve = |name: &str| env.resolve(name, &caret);
            let layout = Layout {
                line_indent,
                tab: buffer.indent.unit(),
            };
            let expansion = snippet.expand(&resolve, &layout);
            buffer.replace_in(tx, range.clone(), &expansion.text);
            let len = expansion.text.chars().count();
            placed.push((i, range.start, range.len(), expansion));
            Selection::caret(range.start + len)
        });
        // Done last in the text first: a copy moves by what the copies
        // before it added.
        placed.sort_by_key(|(i, ..)| *i);
        let mut delta: isize = 0;
        let mut instances: Vec<(usize, Expansion)> = Vec::with_capacity(count);
        for (_, start, removed, expansion) in placed {
            let at = (start as isize + delta) as usize;
            delta += expansion.text.chars().count() as isize - removed as isize;
            instances.push((at, expansion));
        }
        match Session::new(buffer, &instances, primary_rank) {
            Some(session) => {
                let (sels, primary) = session.selections();
                self.set_selections(buffer, sels, primary);
                Some(session)
            }
            None => {
                // No tabstop to visit: each caret on its `$0`, else after the text.
                let sels: Vec<Selection> = instances
                    .iter()
                    .map(|(at, e)| {
                        let end = e.text.chars().count();
                        let to = e
                            .stops
                            .iter()
                            .find(|s| s.index == 0)
                            .map_or(end..end, |s| s.range.clone());
                        Selection {
                            anchor: at + to.start,
                            head: at + to.end,
                        }
                    })
                    .collect();
                self.set_selections(buffer, sels, primary_rank);
                None
            }
        }
    }

    /// Tab (`forward`) or Shift+Tab in a session: the tabstop being left
    /// gets its mirrors rewritten (an undo step of its own when anything
    /// changes), then every caret goes onto the next tabstop's ranges.
    pub fn snippet_jump(
        &mut self,
        buffer: &mut Buffer,
        session: &mut Session,
        forward: bool,
    ) -> Jump {
        self.sync(buffer);
        session.sync(buffer);
        let edits = session.mirror_edits(buffer);
        if !edits.is_empty() {
            self.replace_ranges_in_place(buffer, edits);
            session.sync(buffer);
        }
        let Some(next) = session.step(forward) else {
            if forward {
                // Past the last one with nothing left: end where the carets are.
                session.current = session.stops.len();
                return Jump::Finished;
            }
            return Jump::Stayed;
        };
        session.current = next;
        let (sels, primary) = session.selections();
        self.set_selections(buffer, sels, primary);
        if session.current_index() == 0 {
            // `$0` (its placeholder selected, as VS Code does): the end.
            return Jump::Finished;
        }
        Jump::Stop
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snippet::parse;

    fn insert(text: &str, carets: &[usize], body: &str) -> (Buffer, Cursor, Option<Session>) {
        let mut b = Buffer::new(text);
        let mut c = Cursor::new(&b);
        let sels: Vec<Selection> = carets.iter().map(|&o| Selection::caret(o)).collect();
        let last = sels.len() - 1;
        c.set_selections(&b, sels, last);
        let s = c.insert_snippet(&mut b, &parse(body), &Environment::default());
        (b, c, s)
    }

    fn selected(b: &Buffer, c: &Cursor) -> Vec<String> {
        c.selections().iter().map(|s| b.slice(s.range())).collect()
    }

    #[test]
    fn tab_visits_the_stops_then_ends_on_zero() {
        let (mut b, mut c, s) = insert("", &[0], "fn ${1:name}(${2:args}) {\n\t$0\n}");
        let mut s = s.expect("a session");
        assert_eq!(b.text(), "fn name(args) {\n    \n}");
        assert_eq!(selected(&b, &c), vec!["name"]);
        c.insert(&mut b, "run");
        assert_eq!(c.snippet_jump(&mut b, &mut s, true), Jump::Stop);
        assert_eq!(selected(&b, &c), vec!["args"]);
        assert_eq!(c.snippet_jump(&mut b, &mut s, false), Jump::Stop);
        assert_eq!(selected(&b, &c), vec!["run"]);
        c.snippet_jump(&mut b, &mut s, true);
        assert_eq!(c.snippet_jump(&mut b, &mut s, true), Jump::Finished);
        assert_eq!(c.cursor(), "fn run(args) {\n    ".chars().count());
    }

    #[test]
    fn linked_tabstops_edit_together() {
        let (mut b, mut c, s) = insert("", &[0], "let ${1:x} = 1; $1 + $1");
        let mut s = s.unwrap();
        assert_eq!(selected(&b, &c), vec!["x", "x", "x"]);
        c.insert(&mut b, "a");
        c.insert(&mut b, "b");
        assert_eq!(b.text(), "let ab = 1; ab + ab");
        s.sync(&b);
        assert_eq!(
            s.boxes(),
            vec![(4..6, true), (12..14, false), (17..19, false)]
        );
        // Typing over the selections is a step, the typing after it joins
        // a step, and the insertion is one more.
        c.undo(&mut b);
        assert_eq!(b.text(), "let a = 1; a + a");
        c.undo(&mut b);
        assert_eq!(b.text(), "let x = 1; x + x");
        s.sync(&b);
        assert!(s.holds(&b, &c.selections()));
        c.undo(&mut b);
        assert_eq!(b.text(), "");
        s.sync(&b);
        assert!(!s.holds(&b, &c.selections()));
    }

    #[test]
    fn empty_stops_grow_and_neighbours_stay_apart() {
        let (mut b, mut c, s) = insert("", &[0], "($1$2)");
        let mut s = s.unwrap();
        c.insert(&mut b, "a");
        c.snippet_jump(&mut b, &mut s, true);
        c.insert(&mut b, "b");
        assert_eq!(b.text(), "(ab)");
        c.snippet_jump(&mut b, &mut s, false);
        assert_eq!(selected(&b, &c), vec!["a"]);
    }

    #[test]
    fn typing_over_a_placeholder_drops_its_nested_stops() {
        let (mut b, mut c, s) = insert("", &[0], "f(${1:a, ${2:b}})$0");
        let mut s = s.unwrap();
        assert_eq!(selected(&b, &c), vec!["a, b"]);
        c.insert(&mut b, "z");
        // Stop 2 went with the text; Tab goes on to $0.
        assert_eq!(c.snippet_jump(&mut b, &mut s, true), Jump::Finished);
        assert_eq!(b.text(), "f(z)");
        assert_eq!(c.cursor(), 4);
    }

    #[test]
    fn nested_stop_typed_into_grows_its_parent() {
        let (mut b, mut c, s) = insert("", &[0], "${1:a ${2:b}}.");
        let mut s = s.unwrap();
        c.snippet_jump(&mut b, &mut s, true);
        assert_eq!(selected(&b, &c), vec!["b"]);
        c.insert(&mut b, "xy");
        s.sync(&b);
        assert_eq!(s.boxes(), vec![(0..4, false), (2..4, true)]);
        c.snippet_jump(&mut b, &mut s, false);
        assert_eq!(selected(&b, &c), vec!["a xy"]);
    }

    #[test]
    fn several_carets_each_get_a_copy() {
        let (mut b, mut c, s) = insert("1\n  2\n", &[1, 5], "<${1:t}>$1</$1>");
        let mut s = s.unwrap();
        assert_eq!(b.text(), "1<t>t</t>\n  2<t>t</t>\n");
        assert_eq!(selected(&b, &c), vec!["t"; 6]);
        c.insert(&mut b, "p");
        assert_eq!(b.text(), "1<p>p</p>\n  2<p>p</p>\n");
        // No `$0`: Tab past the last tabstop ends the session, the carets
        // where they were.
        assert_eq!(c.snippet_jump(&mut b, &mut s, true), Jump::Finished);
        let heads: Vec<usize> = c.selections().iter().map(|s| s.head).collect();
        assert_eq!(heads, vec![3, 5, 8, 15, 17, 20]);
        // The primary stays in the copy of the caret that was primary.
        assert_eq!(c.cursor(), 15);
    }

    #[test]
    fn prefixes_before_the_caret() {
        let b = Buffer::new("x if let\nxfor for");
        let p = ["for", "let", "if let", "f"];
        assert_eq!(prefix_before(&b, 8, &p), Some((2, 6)));
        assert_eq!(prefix_before(&b, 13, &p), None);
        assert_eq!(prefix_before(&b, 17, &p), Some((0, 3)));
        assert_eq!(prefix_before(&b, 0, &p), None);
        assert_eq!(prefix_before(&b, 2, &[]), None);
    }

    #[test]
    fn a_prefix_expands_and_one_undo_brings_it_back() {
        let mut b = Buffer::new("  for");
        let mut c = Cursor::new(&b);
        c.set_cursor(&b, 5);
        let s = c.expand_snippet_prefix(
            &mut b,
            &parse("for ${1:x} in ${2:xs} {\n\t$0\n}"),
            &Environment::default(),
            3,
        );
        let mut s = s.unwrap();
        assert_eq!(b.text(), "  for x in xs {\n      \n  }");
        assert_eq!(selected(&b, &c), vec!["x"]);
        // `$0` is framed from the start, inactive.
        assert_eq!(
            s.boxes(),
            vec![(6..7, true), (11..13, false), (22..22, false)]
        );
        c.snippet_jump(&mut b, &mut s, true);
        assert_eq!(c.snippet_jump(&mut b, &mut s, true), Jump::Finished);
        assert_eq!(c.cursor(), 22);
        c.undo(&mut b);
        assert_eq!(b.text(), "  for");
    }

    #[test]
    fn copies_take_their_line_indent_and_selection() {
        let mut b = Buffer::new("    x");
        let mut c = Cursor::new(&b);
        c.select(&b, 4, 5);
        let s = c.insert_snippet(
            &mut b,
            &parse("if ${1:c} {\n\t${TM_SELECTED_TEXT}\n}"),
            &Environment::default(),
        );
        assert!(s.is_some());
        assert_eq!(b.text(), "    if c {\n        x\n    }");
        // One undo step takes the whole insertion back.
        c.undo(&mut b);
        assert_eq!(b.text(), "    x");
    }

    #[test]
    fn a_final_placeholder_ends_selected() {
        let (mut b, mut c, s) = insert("", &[0], "f(${1:x}) {${0:body}}");
        let mut s = s.unwrap();
        assert_eq!(c.snippet_jump(&mut b, &mut s, true), Jump::Finished);
        assert_eq!(selected(&b, &c), vec!["body"]);
    }

    #[test]
    fn no_stops_no_session() {
        let (b, c, s) = insert("ab", &[1], "<$0>");
        assert!(s.is_none());
        assert_eq!(b.text(), "a<>b");
        assert_eq!(c.cursor(), 2);
        let (_, c, s) = insert("", &[0], "plain");
        assert!(s.is_none());
        assert_eq!(c.cursor(), 5);
    }

    #[test]
    fn mirrors_are_rewritten_on_leaving() {
        let (mut b, mut c, s) = insert("", &[0], "${1:name}: ${1/(.*)/${1:/upcase}/}$0");
        let mut s = s.unwrap();
        assert_eq!(b.text(), "name: NAME");
        c.insert(&mut b, "id");
        assert_eq!(b.text(), "id: NAME");
        assert_eq!(c.snippet_jump(&mut b, &mut s, true), Jump::Finished);
        assert_eq!(b.text(), "id: ID");
        assert_eq!(c.cursor(), 6);
    }

    #[test]
    fn leaving_the_text_or_editing_elsewhere() {
        let (mut b, mut c, s) = insert("x\n", &[0], "a(${1:b})");
        let mut s = s.unwrap();
        assert!(s.holds(&b, &c.selections()));
        c.set_cursor(&b, b.len_chars());
        assert!(!s.holds(&b, &c.selections()));
        c.set_cursor(&b, 3);
        assert!(s.holds(&b, &c.selections()));
        // An edit before the snippet moves it along.
        c.set_cursor(&b, 0);
        c.insert(&mut b, ">>");
        s.sync(&b);
        assert_eq!(s.boxes(), vec![(4..5, true)]);
    }

    #[test]
    fn choices_are_offered_for_the_primary() {
        let (_, _, s) = insert("", &[0], "#[derive(${1|Debug,Clone|})]");
        let s = s.unwrap();
        assert_eq!(
            s.choices(),
            Some((vec!["Debug".to_string(), "Clone".to_string()], 9..14))
        );
    }
}
