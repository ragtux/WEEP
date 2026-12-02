//! A selection follows the shaped text's outline across adjoining display rows.

use super::{inlay, DisplayLine, LaidOutRow, Prepaint};
use crate::theme::Theme;
use gpui::{point, px, Bounds, Path, PathBuilder, Pixels, Point, ShapedLine, Window};
use std::ops::Range;

fn text_span(
    selection: &Range<usize>,
    chars: &Range<usize>,
    line: &DisplayLine,
    shaped: &ShapedLine,
    continues: bool,
    newline: Pixels,
) -> Option<Range<Pixels>> {
    let part = inlay::selection_on_row(selection, chars, continues)?;
    let bytes = line.selected_bytes(&part);
    let start = shaped.x_for_index(bytes.start);
    let mut end = shaped.x_for_index(bytes.end);
    if part.after && !continues {
        end += newline;
    }
    (start < end).then_some(start..end)
}

fn row_span(
    selection: &Range<usize>,
    chars: Range<usize>,
    row: &LaidOutRow,
    prepaint: &Prepaint,
    empty_line_width: Pixels,
) -> Option<Range<Pixels>> {
    let newline = if chars.is_empty() {
        empty_line_width
    } else {
        prepaint.space_width
    };
    let mut span = text_span(
        selection,
        &chars,
        &row.line,
        &row.shaped,
        row.continues,
        if row.folded.is_some() {
            px(0.)
        } else {
            newline
        },
    );
    if let Some(fold) = &row.folded {
        let mark = row.shaped.x_for_index(fold.at);
        let tail_x = mark + prepaint.space_width * prepaint.tm.folded_mark_cells;
        let mut include = |start, end| {
            let range = span.get_or_insert(start..end);
            range.start = range.start.min(start);
            range.end = range.end.max(end);
        };
        if selection.start < fold.tail_start && selection.end > chars.end {
            include(mark, tail_x);
        }
        let tail_chars = fold.tail_line.char_to_display.len() - 1;
        let tail = fold.tail_start..fold.tail_start + tail_chars;
        if let Some(part) = text_span(
            selection,
            &tail,
            &fold.tail_line,
            &fold.tail,
            false,
            prepaint.space_width,
        ) {
            include(tail_x + part.start, tail_x + part.end);
        }
    }
    span
}

pub(super) fn paint(
    prepaint: &Prepaint,
    buffer_rows: &[(usize, usize)],
    text_x: Pixels,
    viewport: Bounds<Pixels>,
    theme: &Theme,
    window: &mut Window,
) {
    let radius = px(prepaint.tm.selection_radius);
    let scale = window.scale_factor();
    let snap = |v: Pixels| (v * scale).round() / scale;
    let empty_line_width = snap(px(prepaint.tm.selection_empty_line_width));
    let y = |display| snap(viewport.top() + prepaint.map.top(display) - prepaint.scroll_y);
    let color = if prepaint.focused {
        theme.selection_focused
    } else {
        theme.selection
    };
    let mut rows = Vec::new();
    for (selection, _) in &prepaint.selections {
        let selection = selection.range();
        if selection.is_empty() {
            continue;
        }
        rows.clear();
        for (row, &(start, end)) in prepaint.rows.iter().zip(buffer_rows) {
            let Some(span) = row_span(&selection, start..end, row, prepaint, empty_line_width)
            else {
                continue;
            };
            let origin = if row.continuation {
                text_x + px(prepaint.tm.wrap_indent)
            } else {
                text_x
            };
            // Keep neighboring curves outside the clip but never allocate a
            // screen-sized path for the invisible part of a very long line.
            let left = snap(origin + span.start).max(viewport.left() - radius * 2.);
            let right = snap(origin + span.end).min(viewport.right() + radius * 2.);
            if left < right {
                rows.push(Strip {
                    left,
                    right,
                    top: y(row.display),
                    bottom: y(row.display + 1),
                });
            }
        }
        for group in rows.chunk_by(joined) {
            if let Ok(path) = rounded_outline(&outline(group), radius) {
                window.paint_path(path, color);
            }
        }
    }
}

// Keep both snapped endpoints. Reconstructing the bottom from origin + height
// can round it away from the next row's top on a fractional-DPI display.
struct Strip {
    left: Pixels,
    right: Pixels,
    top: Pixels,
    bottom: Pixels,
}

fn joined(a: &Strip, b: &Strip) -> bool {
    a.bottom == b.top && a.left < b.right && b.left < a.right
}

/// Walk clockwise around the union. A shared vertical edge stays straight
/// through any number of rows, and every width change contributes two turns.
fn outline(rows: &[Strip]) -> Vec<Point<Pixels>> {
    let first = &rows[0];
    let last = &rows[rows.len() - 1];
    let mut points = vec![point(first.left, first.top), point(first.right, first.top)];
    for (a, b) in rows.iter().zip(&rows[1..]) {
        if a.right != b.right {
            points.extend([point(a.right, a.bottom), point(b.right, a.bottom)]);
        }
    }
    points.extend([
        point(last.right, last.bottom),
        point(last.left, last.bottom),
    ]);
    for (a, b) in rows.iter().zip(&rows[1..]).rev() {
        if a.left != b.left {
            points.extend([point(b.left, a.bottom), point(a.left, a.bottom)]);
        }
    }
    points
}

/// Short steps share the available length between their two corner arcs.
fn corner(
    a: Point<Pixels>,
    b: Point<Pixels>,
    c: Point<Pixels>,
    radius: Pixels,
) -> (Point<Pixels>, Point<Pixels>) {
    let incoming = a - b;
    let outgoing = c - b;
    let before = incoming.x.abs() + incoming.y.abs();
    let after = outgoing.x.abs() + outgoing.y.abs();
    let radius = radius.min(before / 2.).min(after / 2.);
    (
        b + incoming * (radius / before),
        b + outgoing * (radius / after),
    )
}

fn rounded_outline(points: &[Point<Pixels>], radius: Pixels) -> anyhow::Result<Path<Pixels>> {
    let n = points.len();
    let (start, _) = corner(points[n - 1], points[0], points[1], radius);
    // PathBuilder tessellates concave steps. Path::line_to would emit a
    // triangle fan from the first corner across the empty space between rows.
    let mut path = PathBuilder::fill();
    path.move_to(start);
    for i in 0..n {
        let vertex = points[i];
        let (entry, exit) = corner(points[(i + n - 1) % n], vertex, points[(i + 1) % n], radius);
        if i > 0 {
            path.line_to(entry);
        }
        path.curve_to(exit, vertex);
    }
    path.close();
    path.build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }
    fn row(x0: f32, x1: f32, y: f32) -> Strip {
        Strip {
            left: px(x0),
            right: px(x1),
            top: px(y),
            bottom: px(y + 26.),
        }
    }

    #[test]
    fn blank_line_connects_the_full_height_of_the_selection() {
        let rows = [row(0., 18., 0.), row(0., 4., 26.), row(0., 36., 52.)];
        let outline = outline(&rows);
        assert_eq!(
            outline,
            [
                p(0., 0.),
                p(18., 0.),
                p(18., 26.),
                p(4., 26.),
                p(4., 52.),
                p(36., 52.),
                p(36., 78.),
                p(0., 78.)
            ]
        );
        assert_eq!(
            corner(outline[2], outline[3], outline[4], px(4.)),
            (p(8., 26.), p(4., 30.))
        );
        assert_eq!(
            corner(outline[3], outline[4], outline[5], px(4.)),
            (p(4., 48.), p(8., 52.))
        );
    }

    #[test]
    fn rasterized_blank_line_is_four_pixels_wide_between_rounded_joins() {
        let rows = [row(0., 18., 0.), row(0., 4., 26.), row(0., 36., 52.)];
        let mesh = rounded_outline(&outline(&rows), px(4.)).unwrap();
        let covered = |x: usize, y: usize| {
            let sample = p(x as f32 + 0.5, y as f32 + 0.5);
            mesh.vertices.chunks_exact(3).any(|triangle| {
                let edge = |i: usize, j: usize| {
                    let a = triangle[i].xy_position;
                    let b = triangle[j].xy_position;
                    f32::from(b.x - a.x) * f32::from(sample.y - a.y)
                        - f32::from(b.y - a.y) * f32::from(sample.x - a.x)
                };
                let signs = [edge(0, 1), edge(1, 2), edge(2, 0)];
                signs.iter().any(|&s| s != 0.)
                    && (signs.iter().all(|&s| s >= 0.) || signs.iter().all(|&s| s <= 0.))
            })
        };
        for y in 30..48 {
            let pixels: Vec<_> = (0..36).filter(|&x| covered(x, y)).collect();
            assert_eq!(pixels, [0, 1, 2, 3], "scanline {y}");
        }
        assert!(covered(4, 26));
        assert!(covered(4, 51));
        assert!(!covered(12, 26));
    }

    #[test]
    fn partial_and_wrapped_rows_follow_both_edges_and_leave_interline_gaps() {
        let rows = [
            row(20., 50., 0.),
            row(5., 50., 26.),
            row(5., 23., 52.),
            row(23., 42., 78.),
            row(5., 45., 118.),
        ];
        let groups: Vec<_> = rows.chunk_by(joined).collect();
        assert_eq!(
            groups.iter().map(|g| g.len()).collect::<Vec<_>>(),
            [3, 1, 1]
        );
        assert_eq!(
            outline(groups[0]),
            [
                p(20., 0.),
                p(50., 0.),
                p(50., 52.),
                p(23., 52.),
                p(23., 78.),
                p(5., 78.),
                p(5., 26.),
                p(20., 26.)
            ]
        );
        assert_eq!(
            corner(p(5., 26.), p(5., 0.), p(7., 0.), px(4.)),
            (p(5., 1.), p(6., 0.))
        );
    }
}
