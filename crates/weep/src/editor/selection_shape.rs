//! A selection's outline as Fleet draws it: one shape over its rows, not a
//! rounded rectangle per row. The edge is straight where neighbouring rows
//! line up, and rounded only where the outline turns: a convex corner where a
//! row sticks out past the row above or below it, a concave one (a small
//! fillet just outside the narrower row) in the inner turn. Both have the
//! same radius, cut to half the step when two rows' ends are closer than
//! twice the radius (`docs/fleet-probe.md`, "Selection").
//!
//! Each display row paints its own piece (`Piece`), so the rows keep their
//! painting order (the washes under, the text over); a piece holds its
//! row's rectangle, its convex corners and the fillets beside it, all within
//! the row's band. Plain functions, tested here.

/// What a selection covers of one display row, in x.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub left: f32,
    pub right: f32,
}

/// A row's part of the outline. Each corner is convex (its radius in
/// `convex`), concave (a fillet of radius `concave` outside the row, along
/// the row's top or bottom edge), or square (both 0). Corners in the order
/// top-left, top-right, bottom-right, bottom-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub left: f32,
    pub right: f32,
    pub convex: [f32; 4],
    pub concave: [f32; 4],
}

const TL: usize = 0;
const TR: usize = 1;
const BR: usize = 2;
const BL: usize = 3;

/// Ends closer than this are taken as lined up.
const EPSILON: f32 = 0.01;

/// The pieces of one selection's rows. `rows[i]` is what the selection has of
/// display row `i` (in order down the view); `joins[i]` says row `i` sits
/// right under row `i - 1` (nothing laid between them: no code vision row, no
/// interline block). `open` says the selection goes on above the first row
/// and below the last, out of view, so their outer corners stay square.
/// `radius` is the corner radius, `height` the rows' height.
pub fn pieces(
    rows: &[Option<Span>],
    joins: &[bool],
    open: (bool, bool),
    radius: f32,
    height: f32,
) -> Vec<Option<Piece>> {
    let radius = radius.min(height / 2.).max(0.);
    let neighbour = |i: usize, other: Option<usize>, open: bool| -> Neighbour {
        let row = rows[i].expect("a row with a span");
        match other {
            None if open => Neighbour::Same,
            None => Neighbour::None,
            Some(j) => match rows[j] {
                // Rows that do not overlap are separate shapes.
                Some(n) if n.left < row.right && row.left < n.right => Neighbour::Span(n),
                _ => Neighbour::None,
            },
        }
    };
    (0..rows.len())
        .map(|i| {
            let row = rows[i]?;
            if row.right <= row.left {
                return None;
            }
            let last = rows.len() - 1;
            let above = if i == 0 {
                neighbour(i, None, open.0)
            } else if joins[i] {
                neighbour(i, Some(i - 1), false)
            } else {
                Neighbour::None
            };
            let below = if i == last {
                neighbour(i, None, open.1)
            } else if joins[i + 1] {
                neighbour(i, Some(i + 1), false)
            } else {
                Neighbour::None
            };
            let mut piece = Piece {
                left: row.left,
                right: row.right,
                convex: [0.; 4],
                concave: [0.; 4],
            };
            side(row, above, radius, &mut piece, TL, TR);
            side(row, below, radius, &mut piece, BL, BR);
            // A narrow row (an empty line's stub) cannot hold two full corners
            // on one edge.
            let half = (row.right - row.left) / 2.;
            for r in &mut piece.convex {
                *r = r.min(half);
            }
            Some(piece)
        })
        .collect()
}

enum Neighbour {
    /// Nothing joins this edge: both corners are convex.
    None,
    /// The selection goes on past the view: both corners square.
    Same,
    Span(Span),
}

/// The two corners of one edge of `row` against the row on that side.
fn side(row: Span, other: Neighbour, radius: f32, piece: &mut Piece, left: usize, right: usize) {
    let n = match other {
        Neighbour::None => {
            piece.convex[left] = radius;
            piece.convex[right] = radius;
            return;
        }
        Neighbour::Same => return,
        Neighbour::Span(n) => n,
    };
    // The step on the left: positive when the neighbour sticks out further.
    let step = row.left - n.left;
    if step > EPSILON {
        piece.concave[left] = radius.min(step / 2.);
    } else if step < -EPSILON {
        piece.convex[left] = radius.min(-step / 2.);
    }
    let step = n.right - row.right;
    if step > EPSILON {
        piece.concave[right] = radius.min(step / 2.);
    } else if step < -EPSILON {
        piece.convex[right] = radius.min(-step / 2.);
    }
}

/// One step of an outline: a straight line to `to`, or a quarter circle to
/// `to` whose tangents meet at `corner`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Line { to: (f32, f32) },
    Arc { corner: (f32, f32), to: (f32, f32) },
}

/// A cubic Bézier's control points for a quarter circle from `from` to `to`
/// whose tangents meet at `corner`.
pub fn arc_controls(
    from: (f32, f32),
    corner: (f32, f32),
    to: (f32, f32),
) -> ((f32, f32), (f32, f32)) {
    // The usual 4/3 * tan(pi/8).
    const K: f32 = 0.552_284_8;
    (
        (
            from.0 + (corner.0 - from.0) * K,
            from.1 + (corner.1 - from.1) * K,
        ),
        (to.0 + (corner.0 - to.0) * K, to.1 + (corner.1 - to.1) * K),
    )
}

/// A piece's closed outline on the row from `top` to `bottom`: its start and
/// steps, clockwise from the top-left (y grows downwards).
pub fn outline(piece: &Piece, top: f32, bottom: f32) -> ((f32, f32), Vec<Step>) {
    let (x0, x1) = (piece.left, piece.right);
    let [vtl, vtr, vbr, vbl] = piece.convex;
    let [ctl, ctr, cbr, cbl] = piece.concave;
    let mut steps = Vec::with_capacity(12);
    // The top-left corner's two ends: where the left edge arrives and where
    // the top edge leaves.
    let (left_end, top_start) = if ctl > 0. {
        ((x0, top + ctl), (x0 - ctl, top))
    } else {
        ((x0, top + vtl), (x0 + vtl, top))
    };
    let start = top_start;
    // The top-right corner.
    if ctr > 0. {
        steps.push(Step::Line {
            to: (x1 + ctr, top),
        });
        steps.push(Step::Arc {
            corner: (x1, top),
            to: (x1, top + ctr),
        });
    } else {
        steps.push(Step::Line {
            to: (x1 - vtr, top),
        });
        if vtr > 0. {
            steps.push(Step::Arc {
                corner: (x1, top),
                to: (x1, top + vtr),
            });
        }
    }
    // The bottom-right corner.
    if cbr > 0. {
        steps.push(Step::Line {
            to: (x1, bottom - cbr),
        });
        steps.push(Step::Arc {
            corner: (x1, bottom),
            to: (x1 + cbr, bottom),
        });
    } else {
        steps.push(Step::Line {
            to: (x1, bottom - vbr),
        });
        if vbr > 0. {
            steps.push(Step::Arc {
                corner: (x1, bottom),
                to: (x1 - vbr, bottom),
            });
        }
    }
    // The bottom-left corner.
    if cbl > 0. {
        steps.push(Step::Line {
            to: (x0 - cbl, bottom),
        });
        steps.push(Step::Arc {
            corner: (x0, bottom),
            to: (x0, bottom - cbl),
        });
    } else {
        steps.push(Step::Line {
            to: (x0 + vbl, bottom),
        });
        if vbl > 0. {
            steps.push(Step::Arc {
                corner: (x0, bottom),
                to: (x0, bottom - vbl),
            });
        }
    }
    // Up the left edge and round the top-left corner back to the start.
    steps.push(Step::Line { to: left_end });
    if left_end != start {
        steps.push(Step::Arc {
            corner: (x0, top),
            to: start,
        });
    }
    (start, steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: f32 = 4.;
    const H: f32 = 22.;

    fn span(left: f32, right: f32) -> Option<Span> {
        Some(Span { left, right })
    }

    fn all_joined(n: usize) -> Vec<bool> {
        (0..n).map(|i| i > 0).collect()
    }

    fn piece(rows: &[Option<Span>], i: usize) -> Piece {
        pieces(rows, &all_joined(rows.len()), (false, false), R, H)[i].unwrap()
    }

    #[test]
    fn a_lone_row_is_a_rounded_rectangle() {
        let p = piece(&[span(10., 100.)], 0);
        assert_eq!(p.convex, [R; 4]);
        assert_eq!(p.concave, [0.; 4]);
    }

    #[test]
    fn rows_starting_together_keep_a_straight_left_edge() {
        // Fleet's lines 24 and 25: "import subprocess" over "import sys".
        let rows = [span(0., 140.), span(0., 86.)];
        let top = piece(&rows, 0);
        let bottom = piece(&rows, 1);
        // The left edge goes straight down: square where the rows meet.
        assert_eq!(top.convex[BL], 0.);
        assert_eq!(bottom.convex[TL], 0.);
        assert_eq!(top.concave[BL], 0.);
        assert_eq!(bottom.concave[TL], 0.);
        // The upper row sticks out on the right: a convex corner there, and
        // the lower row's inner turn a fillet of the same radius.
        assert_eq!(top.convex[BR], R);
        assert_eq!(bottom.convex[TR], 0.);
        assert_eq!(bottom.concave[TR], R);
        // The outer corners.
        assert_eq!(top.convex[TL], R);
        assert_eq!(top.convex[TR], R);
        assert_eq!(bottom.convex[BL], R);
        assert_eq!(bottom.convex[BR], R);
    }

    #[test]
    fn a_longer_row_below_gets_the_fillet_above_it() {
        let rows = [span(0., 50.), span(0., 300.)];
        assert_eq!(piece(&rows, 0).concave[BR], R);
        assert_eq!(piece(&rows, 0).convex[BR], 0.);
        assert_eq!(piece(&rows, 1).convex[TR], R);
    }

    #[test]
    fn an_empty_rows_stub_is_joined_by_its_neighbours() {
        // Fleet's line 26: a 4 px stub between two longer rows.
        let rows = [span(0., 86.), span(0., 4.), span(0., 600.)];
        let stub = piece(&rows, 1);
        assert_eq!(stub.convex, [0.; 4]);
        assert_eq!(stub.concave, [0., R, R, 0.]);
        assert_eq!(piece(&rows, 0).convex[BR], R);
        assert_eq!(piece(&rows, 2).convex[TR], R);
    }

    #[test]
    fn a_stub_at_the_end_has_corners_cut_to_its_width() {
        let rows = [span(0., 86.), span(0., 4.)];
        let stub = piece(&rows, 1);
        assert_eq!(stub.convex[BL], 2.);
        assert_eq!(stub.convex[BR], 2.);
    }

    #[test]
    fn close_ends_halve_the_radius() {
        let rows = [span(0., 100.), span(0., 105.)];
        assert_eq!(piece(&rows, 0).concave[BR], 2.5);
        assert_eq!(piece(&rows, 1).convex[TR], 2.5);
    }

    #[test]
    fn a_first_row_starting_mid_line() {
        // The selection starts at column 10 and goes on to the next line.
        let rows = [span(78., 300.), span(0., 200.)];
        let first = piece(&rows, 0);
        let second = piece(&rows, 1);
        assert_eq!(first.convex[TL], R);
        assert_eq!(first.concave[BL], R);
        assert_eq!(second.convex[TL], R);
        assert_eq!(second.concave[TL], 0.);
        assert_eq!(first.convex[BR], R);
        assert_eq!(second.concave[TR], R);
    }

    #[test]
    fn rows_that_do_not_overlap_are_separate_shapes() {
        let rows = [span(200., 300.), span(0., 100.)];
        assert_eq!(piece(&rows, 0).convex, [R; 4]);
        assert_eq!(piece(&rows, 1).convex, [R; 4]);
    }

    #[test]
    fn something_laid_between_rows_is_not_bridged() {
        // A code vision row or the inline usages between the two.
        let rows = [span(0., 100.), span(0., 100.)];
        let out = pieces(&rows, &[false, false], (false, false), R, H);
        assert_eq!(out[0].unwrap().convex, [R; 4]);
        assert_eq!(out[1].unwrap().convex, [R; 4]);
        let out = pieces(&rows, &[false, true], (false, false), R, H);
        assert_eq!(out[0].unwrap().convex, [R, R, 0., 0.]);
    }

    #[test]
    fn rows_without_the_selection_break_it() {
        let rows = [span(0., 100.), None, span(0., 100.)];
        let out = pieces(&rows, &all_joined(3), (false, false), R, H);
        assert_eq!(out[1], None);
        assert_eq!(out[0].unwrap().convex, [R; 4]);
        assert_eq!(out[2].unwrap().convex, [R; 4]);
    }

    #[test]
    fn a_selection_going_on_out_of_view_has_square_ends() {
        let rows = [span(0., 100.), span(0., 50.)];
        let out = pieces(&rows, &all_joined(2), (true, true), R, H);
        assert_eq!(out[0].unwrap().convex, [0., 0., R, 0.]);
        assert_eq!(out[1].unwrap().convex, [0.; 4]);
        assert_eq!(out[1].unwrap().concave, [0., R, 0., 0.]);
    }

    #[test]
    fn wrapped_rows_join_at_their_indent() {
        // A soft-wrapped line: the continuation row starts at the wrap indent.
        let rows = [span(0., 500.), span(16., 120.)];
        let first = piece(&rows, 0);
        let next = piece(&rows, 1);
        assert_eq!(first.convex[BL], R);
        assert_eq!(next.concave[TL], R);
        assert_eq!(next.convex[TL], 0.);
    }

    #[test]
    fn the_radius_never_passes_half_the_row() {
        let out = pieces(&[span(0., 100.)], &[false], (false, false), 30., H);
        assert_eq!(out[0].unwrap().convex, [H / 2.; 4]);
    }

    #[test]
    fn an_outline_closes_on_its_start() {
        let rows = [span(0., 86.), span(0., 4.), span(0., 600.)];
        for i in 0..3 {
            let p = piece(&rows, i);
            let (start, steps) = outline(&p, 0., H);
            let end = match steps.last().unwrap() {
                Step::Line { to } | Step::Arc { to, .. } => *to,
            };
            assert_eq!(start, end, "row {i}");
        }
    }

    #[test]
    fn an_outline_reaches_its_fillets() {
        // The stub's top-right fillet reaches R past its right edge.
        let rows = [span(0., 86.), span(0., 4.), span(0., 600.)];
        let (_, steps) = outline(&piece(&rows, 1), 22., 44.);
        assert_eq!(steps[0], Step::Line { to: (8., 22.) });
        assert_eq!(
            steps[1],
            Step::Arc {
                corner: (4., 22.),
                to: (4., 26.)
            }
        );
        // A square rectangle is four lines.
        let p = Piece {
            left: 0.,
            right: 10.,
            convex: [0.; 4],
            concave: [0.; 4],
        };
        let (start, steps) = outline(&p, 0., 22.);
        assert_eq!(start, (0., 0.));
        assert_eq!(
            steps,
            vec![
                Step::Line { to: (10., 0.) },
                Step::Line { to: (10., 22.) },
                Step::Line { to: (0., 22.) },
                Step::Line { to: (0., 0.) },
            ]
        );
    }

    #[test]
    fn arc_controls_lie_on_the_tangents() {
        let (a, b) = arc_controls((0., 4.), (0., 0.), (4., 0.));
        assert_eq!(a.0, 0.);
        assert!((a.1 - 4. * (1. - 0.552_284_8)).abs() < 1e-5);
        assert_eq!(b.1, 0.);
    }
}
