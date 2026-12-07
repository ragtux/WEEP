//! Where a dropdown or a context menu goes when the room under its trigger
//! or beside its parent runs out: plain functions of bounds, tested here.
//! The Fleet skin uses them; the tui skin keeps its own placement on cells
//! (`dropdown_cells` is `dropdown` there).

use gpui::{
    canvas, deferred, point, size, AvailableSpace, Bounds, IntoElement, Pixels, Point, Size, Styled,
};

/// Lays `menu` out after its trigger, so scrolling or resizing the window
/// moves both the anchor and the room around it in the same frame. The
/// returned element is placed inside the trigger (it fills it, absolutely);
/// `placement` gets the trigger's bounds and the window's.
pub(crate) fn overlay(
    menu: impl IntoElement,
    placement: impl FnOnce(Bounds<Pixels>, Bounds<Pixels>) -> Bounds<Pixels> + 'static,
) -> impl IntoElement {
    let mut menu = menu.into_any_element();
    deferred(
        canvas(
            move |anchor, window, cx| {
                let bounds = placement(
                    anchor,
                    Bounds::new(Default::default(), window.viewport_size()),
                );
                menu.prepaint_as_root(
                    bounds.origin,
                    bounds.size.map(AvailableSpace::Definite),
                    window,
                    cx,
                );
                menu
            },
            |_, mut menu, window, cx| menu.paint(window, cx),
        )
        .absolute()
        .inset_0(),
    )
}

/// The part of a window of `viewport` that keeps `margin` clear of its edges.
pub(crate) fn inside(viewport: Size<Pixels>, margin: Pixels) -> Bounds<Pixels> {
    let mx = margin.min(viewport.width / 2.);
    let my = margin.min(viewport.height / 2.);
    Bounds::new(
        point(mx, my),
        size(viewport.width - mx * 2., viewport.height - my * 2.),
    )
}

/// A dropdown's box: under the trigger when it fits, else on the side with
/// more room (above it, its bottom `gap` over the trigger), as tall as that
/// side allows; its left edge on the trigger's, kept inside `viewport`.
pub(crate) fn dropdown(
    trigger: Bounds<Pixels>,
    desired: Size<Pixels>,
    viewport: Bounds<Pixels>,
    gap: Pixels,
) -> Bounds<Pixels> {
    let width = desired.width.min(viewport.size.width);
    let left = trigger.left().clamp(
        viewport.left(),
        (viewport.right() - width).max(viewport.left()),
    );
    let below = (trigger.bottom() + gap).clamp(viewport.top(), viewport.bottom());
    let above = (trigger.top() - gap).clamp(viewport.top(), viewport.bottom());
    let room_below = viewport.bottom() - below;
    let room_above = above - viewport.top();
    let (top, height) = if desired.height <= room_below || room_below >= room_above {
        (below, desired.height.min(room_below))
    } else {
        let height = desired.height.min(room_above);
        (above - height, height)
    };
    Bounds::new(point(left, top), size(width, height))
}

/// The tui skin's dropdown on a grid of `grid` (columns, rows) cells, by
/// `dropdown`'s rule: a box of `desired` (columns, rows) whose corner is on
/// the trigger's first column, in the row under the trigger (`trigger`: its
/// column, its first row and the row after its last) when it fits there,
/// else on the side with more room (above: its last row over the trigger's
/// first), no taller than that side, and kept inside the grid's columns.
/// Returns the box's column, row and rows; its list scrolls in what it got.
pub(crate) fn dropdown_cells(
    trigger: (usize, usize, usize),
    desired: (usize, usize),
    grid: (usize, usize),
) -> (usize, usize, usize) {
    let (col, top, under) = trigger;
    let (cols, rows) = desired;
    let col = col.min(grid.0.saturating_sub(cols));
    let under = under.min(grid.1);
    let top = top.min(grid.1);
    let (room_below, room_above) = (grid.1 - under, top);
    if rows <= room_below || room_below >= room_above {
        (col, under, rows.min(room_below))
    } else {
        let rows = rows.min(room_above);
        (col, top - rows, rows)
    }
}

/// A context menu's box inside a window of `viewport`, `margin` clear of
/// its edges, no taller than the window allows (the rows scroll). A root
/// menu starts at `pointer` and is pushed back inside; a submenu (`parent`:
/// the parent's box and the opener row's offset from its top) goes right of
/// the parent, overlapping it by `overlap`, or left of it when the right has
/// less room than it needs and less than the left.
pub(crate) fn context_menu(
    pointer: Point<Pixels>,
    desired: Size<Pixels>,
    viewport: Size<Pixels>,
    margin: Pixels,
    parent: Option<(Bounds<Pixels>, Pixels)>,
    overlap: Pixels,
) -> Bounds<Pixels> {
    let mx = margin.min(viewport.width / 2.);
    let my = margin.min(viewport.height / 2.);
    let width = desired.width.min(viewport.width - mx * 2.);
    let height = desired.height.min(viewport.height - my * 2.);
    let origin = if let Some((parent, offset)) = parent {
        let right = parent.right() - overlap;
        let left_edge = parent.left() + overlap;
        let room_right = viewport.width - mx - right;
        let room_left = left_edge - mx;
        let x = if width <= room_right || room_right >= room_left {
            right
        } else {
            left_edge - width
        };
        point(x, parent.top() + offset)
    } else {
        pointer
    };
    Bounds::new(
        point(
            origin.x.min(viewport.width - width - mx).max(mx),
            origin.y.min(viewport.height - height - my).max(my),
        ),
        Size { width, height },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    #[test]
    fn a_tui_dropdown_stays_on_the_grid_and_keeps_the_rows_that_fit() {
        // A 24 x 30 box on a 100 x 40 grid.
        // Under a `+` in the top row: all of it.
        assert_eq!(dropdown_cells((30, 1, 2), (24, 30), (100, 40)), (30, 2, 30));
        // From the bottom panel's `+` (row 28): 11 rows under it, 28 over
        // it, so above, ending on the row over the `+`, cut to the room.
        assert_eq!(
            dropdown_cells((30, 28, 29), (24, 30), (100, 40)),
            (30, 0, 28)
        );
        // A short list fits above whole.
        assert_eq!(
            dropdown_cells((30, 28, 29), (24, 12), (100, 40)),
            (30, 16, 12)
        );
        // And under it when it fits there, however little room is left.
        assert_eq!(
            dropdown_cells((30, 28, 29), (24, 11), (100, 40)),
            (30, 29, 11)
        );
        // More room under than above: under, cut to it.
        assert_eq!(
            dropdown_cells((30, 10, 11), (24, 60), (100, 40)),
            (30, 11, 29)
        );
        // Kept inside the right edge, and inside a grid narrower than it.
        assert_eq!(dropdown_cells((90, 1, 2), (24, 5), (100, 40)), (76, 2, 5));
        assert_eq!(dropdown_cells((3, 1, 2), (24, 5), (20, 40)), (0, 2, 5));
        // A trigger off the grid's end leaves the box on it.
        assert_eq!(dropdown_cells((0, 45, 46), (24, 5), (100, 40)), (0, 35, 5));
    }

    #[test]
    fn dropdown_fits_on_the_available_side_and_inside_the_right_edge() {
        let viewport = Bounds::new(Point::default(), size(px(400.), px(300.)));
        let trigger = |y| Bounds::new(point(px(340.), px(y)), size(px(50.), px(20.)));
        let layout = |y, height| dropdown(trigger(y), size(px(160.), px(height)), viewport, px(4.));
        // Room under it: under it, pulled in from the right edge.
        assert_eq!(layout(20., 150.).origin, point(px(240.), px(44.)));
        // None under it: above it, its bottom 4 px over the trigger.
        let up = layout(255., 150.);
        assert_eq!(up.origin, point(px(240.), px(101.)));
        assert_eq!(up.bottom(), px(251.));
        // Taller than either side: the larger side, cut to it.
        let long = layout(160., 400.);
        assert_eq!(long.top(), px(0.));
        assert_eq!(long.bottom(), px(156.));
    }

    #[test]
    fn inside_keeps_the_margin_or_half_a_small_window() {
        let b = inside(size(px(400.), px(300.)), px(4.));
        assert_eq!(
            (b.left(), b.top(), b.right(), b.bottom()),
            (px(4.), px(4.), px(396.), px(296.))
        );
        let tiny = inside(size(px(6.), px(300.)), px(4.));
        assert_eq!((tiny.left(), tiny.size.width), (px(3.), px(0.)));
    }

    #[test]
    fn dropdown_stays_under_when_it_fits_or_under_has_more_room() {
        let viewport = Bounds::new(point(px(4.), px(4.)), size(px(392.), px(292.)));
        let trigger = Bounds::new(point(px(10.), px(100.)), size(px(50.), px(20.)));
        let fits = dropdown(trigger, size(px(100.), px(80.)), viewport, px(2.));
        assert_eq!(fits.origin, point(px(10.), px(122.)));
        let cut = dropdown(trigger, size(px(100.), px(250.)), viewport, px(2.));
        assert_eq!((cut.top(), cut.bottom()), (px(122.), px(296.)));
    }

    #[test]
    fn tall_context_menu_and_its_children_fit_the_viewport() {
        let viewport = size(px(500.), px(320.));
        let desired = size(px(160.), px(700.));
        let menu = context_menu(
            point(px(495.), px(298.)),
            desired,
            viewport,
            px(4.),
            None,
            px(4.),
        );
        assert_eq!(
            menu,
            Bounds::from_corners(point(px(336.), px(4.)), point(px(496.), px(316.)))
        );
        // No room right of the parent: left of it, overlapping it.
        let child = context_menu(
            Point::default(),
            size(px(140.), px(80.)),
            viewport,
            px(4.),
            Some((menu, px(270.))),
            px(4.),
        );
        assert_eq!(child.right(), menu.left() + px(4.));
        assert_eq!(child.bottom(), px(316.));
        // Wider than the window: as wide as it allows, at the row's height.
        let wide = context_menu(
            Point::default(),
            size(px(900.), px(80.)),
            viewport,
            px(4.),
            Some((menu, px(20.))),
            px(4.),
        );
        assert_eq!(
            (wide.left(), wide.right(), wide.top()),
            (px(4.), px(496.), px(24.))
        );
        // Room on the right: right of the parent.
        let parent = Bounds::new(point(px(4.), px(4.)), size(px(90.), px(60.)));
        let right = context_menu(
            Point::default(),
            size(px(80.), px(40.)),
            viewport,
            px(4.),
            Some((parent, px(16.))),
            px(4.),
        );
        assert_eq!(right.origin, point(px(90.), px(20.)));
    }
}
