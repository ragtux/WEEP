//! Highlighting from a tree the document already has, for a byte range
//! only (the rows in view), instead of tree-sitter-highlight's walk over
//! the whole text with a parse of its own.
//!
//! The spans are tree-sitter-highlight's for the same text, cut to the
//! range: the same query (its injection patterns included, so the capture
//! stream is the same) and the same rules, which for a layer without
//! injected languages and without locals are these. Captures come in
//! document order; one that starts at or after the innermost open
//! highlight's end closes it first. An injection pattern's match is
//! dropped whole. Several patterns capturing one node: the last one wins
//! and the earlier matches are dropped whole. A capture whose name maps to
//! no attribute opens nothing. WEEP's injection callback answers no
//! language, so tree-sitter-highlight never opens a second layer: the
//! code in a Markdown fence and Rust's macro bodies were never coloured
//! by another grammar, and are not here.

use crate::source::{NodeText, Source};
use crate::{Span, CAPTURES};
use std::ops::Range;
use tree_sitter::{ffi, Node, QueryCursor, StreamingIterator, Tree};
use tree_sitter_highlight::HighlightConfiguration;

/// What a configuration's query needs besides itself: where its highlight
/// patterns begin, and the attribute (an index into `CAPTURES`) each
/// capture name maps to.
pub(crate) struct TreeQuery {
    highlights_from: usize,
    attributes: Vec<Option<usize>>,
}

impl TreeQuery {
    /// For `config`, whose query was made with `injections` ahead of the
    /// highlight patterns (and no locals), and `names` its recognised
    /// capture names (`configure`'s list).
    pub(crate) fn new(config: &HighlightConfiguration, injections: &str, names: &[&str]) -> Self {
        let query = &config.query;
        let highlights_from = (0..query.pattern_count())
            .take_while(|&i| query.start_byte_for_pattern(i) < injections.len())
            .count();
        // tree-sitter-highlight's `configure`: the recognised name with the
        // most parts, all of them parts of the capture's name.
        let attributes = query
            .capture_names()
            .iter()
            .map(|capture| {
                let parts: Vec<&str> = capture.split('.').collect();
                let mut best = None;
                let mut best_len = 0;
                for (i, name) in names.iter().enumerate() {
                    let mut len = 0;
                    let mut matches = true;
                    for part in name.split('.') {
                        len += 1;
                        if !parts.contains(&part) {
                            matches = false;
                            break;
                        }
                    }
                    if matches && len > best_len {
                        best = Some(i);
                        best_len = len;
                    }
                }
                best
            })
            .collect();
        TreeQuery {
            highlights_from,
            attributes,
        }
    }
}

/// One capture as the loop keeps it past the cursor's next step.
struct Capture<'tree> {
    node: Node<'tree>,
    index: u32,
    pattern: usize,
    id: u32,
}

/// The spans of `tree` over `range` of `source`, cut to `range`, in order.
pub(crate) fn highlight_tree<'t, S: Source + ?Sized>(
    config: &HighlightConfiguration,
    q: &TreeQuery,
    tree: &'t Tree,
    source: &S,
    range: Range<usize>,
) -> Vec<Span> {
    let raw = QueryCursor::new().into_raw();
    // SAFETY: `raw` was just given up by a cursor and is owned again by
    // `cursor`, which outlives every use of `raw` below (a match id is
    // removed from the cursor that produced it, as `QueryMatch::remove`
    // does).
    let mut cursor = unsafe { QueryCursor::from_raw(raw) };
    cursor.set_byte_range(range.clone());
    let mut captures = cursor.captures(&config.query, tree.root_node(), NodeText(source));
    let mut peeked: Option<Option<Capture<'t>>> = None;
    let mut peek = |peeked: &mut Option<Option<Capture<'t>>>| -> bool {
        if peeked.is_none() {
            captures.advance();
            *peeked = Some(captures.get().map(|(m, i)| Capture {
                node: m.captures[*i].node,
                index: m.captures[*i].index,
                pattern: m.pattern_index,
                id: m.id(),
            }));
        }
        matches!(peeked, Some(Some(_)))
    };
    // SAFETY: see above.
    let remove = |id: u32| unsafe { ffi::ts_query_cursor_remove_match(raw, id) };

    let mut spans: Vec<Span> = Vec::new();
    // The open highlights: where each ends, and its attribute.
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    // The text from `at` up to `to` in the innermost open highlight.
    let emit = |at: &mut usize, to: usize, open: &[(usize, usize)], spans: &mut Vec<Span>| {
        if *at < to {
            if let Some(&(_, h)) = open.last() {
                let (start, end) = ((*at).max(range.start), to.min(range.end));
                if start < end {
                    spans.push(Span {
                        range: start..end,
                        attribute: CAPTURES[h].1,
                    });
                }
            }
            *at = to;
        }
    };
    loop {
        if peek(&mut peeked) {
            let start = peeked
                .as_ref()
                .and_then(Option::as_ref)
                .expect("peeked")
                .node
                .start_byte();
            if let Some(&(end, _)) = open.last() {
                if end <= start {
                    emit(&mut at, end, &open, &mut spans);
                    open.pop();
                    continue;
                }
            }
        } else {
            if let Some(&(end, _)) = open.last() {
                emit(&mut at, end, &open, &mut spans);
                open.pop();
                continue;
            }
            break;
        }
        let mut capture = peeked.take().flatten().expect("peeked");
        if capture.pattern < q.highlights_from {
            remove(capture.id);
            continue;
        }
        // Later patterns on the same node take its place.
        while peek(&mut peeked) {
            let next = peeked.as_ref().and_then(Option::as_ref).expect("peeked");
            if next.node != capture.node {
                break;
            }
            let following = peeked.take().flatten().expect("peeked");
            remove(capture.id);
            capture = following;
        }
        if let Some(h) = q.attributes[capture.index as usize] {
            let r = capture.node.byte_range();
            emit(&mut at, r.start, &open, &mut spans);
            open.push((r.end, h));
        }
        if at >= range.end && open.is_empty() {
            break;
        }
    }
    spans
}

/// `base` with `over` laid on it: `over`'s spans whole, and of `base`'s
/// what no span of `over` covers. Both sorted and without overlaps, as the
/// result is (an embedded language's spans over its host's).
pub(crate) fn overlay(base: Vec<Span>, over: Vec<Span>) -> Vec<Span> {
    if over.is_empty() {
        return base;
    }
    let mut out = Vec::with_capacity(base.len() + over.len());
    let mut over = over.into_iter().peekable();
    for span in base {
        let mut at = span.range.start;
        while let Some(next) = over.peek() {
            if next.range.start >= span.range.end {
                break;
            }
            if at < next.range.start {
                out.push(Span {
                    range: at..next.range.start,
                    attribute: span.attribute,
                });
            }
            at = at.max(next.range.end);
            if next.range.end > span.range.end {
                // It runs on over the next base span: kept for that one.
                break;
            }
            out.extend(over.next());
        }
        if at < span.range.end {
            out.push(Span {
                range: at..span.range.end,
                attribute: span.attribute,
            });
        }
    }
    out.extend(over);
    out.sort_by_key(|s| s.range.start);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(range: Range<usize>, attribute: &'static str) -> Span {
        Span { range, attribute }
    }

    #[test]
    fn a_layers_spans_lie_over_the_hosts() {
        let base = vec![span(0..4, "a"), span(6..20, "b"), span(30..40, "c")];
        let over = vec![span(2..3, "x"), span(8..10, "y"), span(18..32, "z")];
        assert_eq!(
            overlay(base.clone(), over),
            [
                span(0..2, "a"),
                span(2..3, "x"),
                span(3..4, "a"),
                span(6..8, "b"),
                span(8..10, "y"),
                span(10..18, "b"),
                span(18..32, "z"),
                span(32..40, "c"),
            ]
        );
        assert_eq!(overlay(base.clone(), Vec::new()), base);
        // Past the last base span, and between two.
        assert_eq!(
            overlay(
                vec![span(0..2, "a"), span(10..12, "b")],
                vec![span(4..6, "x"), span(20..22, "y")]
            ),
            [
                span(0..2, "a"),
                span(4..6, "x"),
                span(10..12, "b"),
                span(20..22, "y")
            ]
        );
    }
}
