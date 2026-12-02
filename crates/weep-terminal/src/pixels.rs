//! Pixel scrolling over Alacritty's whole-line scrollback, as Fleet's
//! terminal scrolls (M10 leftovers, `terminal-scroll` shots on Linux): the
//! scrollback and the screen are one column of rows, `line` px each, seen
//! through a view `view` px tall. The view's place is `back`, the pixels it
//! sits above its lowest place, so that
//!
//! - with the column taller than the view, the last row's bottom is on the
//!   view's bottom at `back` 0 and the part row left over shows at the top,
//!   from the scrollback (Fleet, `seq 1 200`: twelve rows in a view of eleven
//!   and 18 px, the top one cut by 4);
//! - with the column shorter (no scrollback, a full-screen program's
//!   screen), the rows start at the view's top and the slack is below;
//! - a wheel notch moves `back` by 30 px, not a whole row, so a part row
//!   shows at the top and at the bottom.
//!
//! Alacritty keeps the whole lines (its display offset); [`Placement`] says
//! which offset and where its rows lie, and [`row_at`] maps a pixel back to
//! a row for clicks and selections. Nothing here knows gpui.

/// Where the rows lie for one `back`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Alacritty's display offset: whole lines scrolled back.
    pub offset: usize,
    /// The pixels beyond `offset` lines (`0 <= frac < line`).
    pub frac: f32,
    /// `back` within its range (`offset * line + frac`).
    pub back: f32,
    /// Rows from the scrollback above Alacritty's screen that show, wholly
    /// or in part, over its first row.
    pub above: usize,
    /// The top of the screen's first row below the view's top (the rows
    /// above it are at `shift - line`, `shift - 2 line`, ...).
    pub shift: f32,
}

impl Placement {
    /// The top of the first row painted (the topmost row above the
    /// screen, else the screen's first), from the view's top: zero or less.
    pub fn first_y(&self, line: f32) -> f32 {
        self.shift - self.above as f32 * line
    }
}

/// How far back the view can go: the column's height past the view's.
pub fn max_back(history: usize, rows: usize, line: f32, view: f32) -> f32 {
    ((history + rows) as f32 * line - view).max(0.)
}

/// The rows' places for a view `back` px above its lowest place, with
/// `history` lines of scrollback over a screen of `rows`. `back` is clamped
/// to its range. A `line` of zero (no view measured yet) places whole lines
/// only.
pub fn place(back: f32, history: usize, rows: usize, line: f32, view: f32) -> Placement {
    if line <= 0. {
        let offset = (back.max(0.) as usize).min(history);
        return Placement {
            offset,
            frac: 0.,
            back: offset as f32,
            above: 0,
            shift: 0.,
        };
    }
    let most = max_back(history, rows, line, view);
    let back = back.clamp(0., most);
    // A hair under a whole row counts as the row (float sums of 30s and 22s).
    let lines = ((back + 1e-3) / line).floor();
    let offset = (lines.max(0.) as usize).min(history);
    let frac = (back - offset as f32 * line).max(0.);
    // The column's top over the view's: how far the view is scrolled from
    // the column's first row.
    let top = ((history + rows) as f32 * line - view - back).max(0.);
    let shift = (history - offset) as f32 * line - top;
    let above = (((shift - 1e-3) / line).ceil().max(0.) as usize).min(history - offset);
    Placement {
        offset,
        frac,
        back,
        above,
        shift,
    }
}

/// The row under `y` px from the view's top: negative for the rows above
/// Alacritty's screen, clamped to the rows painted (`-above ..= rows - 1`).
pub fn row_at(y: f32, placement: &Placement, rows: usize, line: f32) -> i32 {
    if line <= 0. {
        return 0;
    }
    let row = ((y - placement.shift) / line).floor() as i32;
    row.clamp(-(placement.above as i32), rows.max(1) as i32 - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Fleet's view on Linux: rows of 22 in 260 px (11 rows and 18 over).
    const LINE: f32 = 22.;
    const VIEW: f32 = 260.;

    #[test]
    fn at_the_bottom_the_last_row_is_on_the_view_s_bottom() {
        let p = place(0., 190, 11, LINE, VIEW);
        assert_eq!(p.offset, 0);
        assert_eq!(p.frac, 0.);
        // The 18 px over the eleven rows: one part row of the scrollback.
        assert_eq!(p.shift, 18.);
        assert_eq!(p.above, 1);
        assert_eq!(p.first_y(LINE), -4.);
        // The screen's last row ends on the view's bottom.
        assert_eq!(p.shift + 11. * LINE, VIEW);
    }

    #[test]
    fn notches_of_thirty_leave_part_rows() {
        // Fleet's shots: cap tops at 514 + 22k, then 522 after one notch,
        // 530 after two, 524 after four, 532 after five.
        let top_of = |back: f32| {
            let p = place(back, 190, 11, LINE, VIEW);
            p.first_y(LINE).rem_euclid(LINE)
        };
        assert_eq!(top_of(0.), 18.);
        assert_eq!(top_of(30.), 4.);
        assert_eq!(top_of(60.), 12.);
        assert_eq!(top_of(120.), 6.);
        assert_eq!(top_of(150.), 14.);
        let p = place(30., 190, 11, LINE, VIEW);
        assert_eq!((p.offset, p.frac), (1, 8.));
        assert_eq!(p.shift, 26.);
        // Two rows over the screen: one whole, one cut by 18.
        assert_eq!(p.above, 2);
        assert_eq!(p.first_y(LINE), -18.);
    }

    #[test]
    fn no_further_than_the_first_row() {
        let most = max_back(20, 11, LINE, VIEW);
        assert_eq!(most, 31. * LINE - VIEW);
        let p = place(10_000., 20, 11, LINE, VIEW);
        assert_eq!(p.back, most);
        // The scrollback's first row is on the view's top.
        assert_eq!(p.first_y(LINE), 0.);
        assert_eq!(p.offset + p.above, 20);
        let p = place(-50., 20, 11, LINE, VIEW);
        assert_eq!(p.back, 0.);
    }

    #[test]
    fn a_short_column_starts_at_the_top() {
        // A fresh shell or a full-screen program: no scrollback, the slack
        // under the rows (Fleet's `less`: cap tops at 518, 6 under the top).
        let p = place(0., 0, 11, LINE, VIEW);
        assert_eq!((p.offset, p.above, p.shift), (0, 0, 0.));
        assert_eq!(place(40., 0, 11, LINE, VIEW).back, 0.);
    }

    #[test]
    fn a_pixel_maps_to_its_row() {
        let p = place(30., 190, 11, LINE, VIEW);
        // The part row at the top, then the one above the screen, then the screen.
        assert_eq!(row_at(0., &p, 11, LINE), -2);
        assert_eq!(row_at(5., &p, 11, LINE), -1);
        assert_eq!(row_at(25.9, &p, 11, LINE), -1);
        assert_eq!(row_at(26., &p, 11, LINE), 0);
        assert_eq!(row_at(259., &p, 11, LINE), 10);
        // Off the ends: the nearest row painted.
        assert_eq!(row_at(-40., &p, 11, LINE), -2);
        assert_eq!(row_at(900., &p, 11, LINE), 10);
    }

    #[test]
    fn whole_lines_without_a_view() {
        let p = place(3., 10, 5, 0., 0.);
        assert_eq!((p.offset, p.above, p.shift), (3, 0, 0.));
    }
}
