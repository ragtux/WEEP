//! Linux: the frame of a window WEEP decorates itself.
//!
//! On Wayland (and on X11 under a compositing manager) WEEP asks for
//! client-side decorations, so the toolbar is the window's caption
//! (`toolbar::Caption::Linux`). What the system's frame did is then the
//! app's own: a band along each edge and corner that resizes the window, and
//! Fleet's hairline round it (`docs/fleet-probe.md`, "The Linux caption").
//! A compositor that insists on its own decorations gets none of this.
//!
//! Which band lies where is a plain function, tested.

use crate::theme::Theme;
use gpui::{
    canvas, point, px, quad, size, AnyElement, App, BorderStyle, Bounds, Corners, CursorStyle,
    Decorations, DispatchPhase, Edges, Global, HitboxBehavior, IntoElement, MouseButton,
    MouseDownEvent, Pixels, ResizeEdge, Styled, Tiling, Window, WindowBackgroundAppearance,
    WindowDecorations, WindowId,
};
use std::collections::HashMap;

/// `weep.window.customTitleBar`, on Linux.
fn wanted(cx: &App) -> bool {
    cfg!(target_os = "linux")
        && cx
            .global::<crate::settings::AppSettings>()
            .settings
            .weep_custom_title_bar()
}

/// What a window about to open asks for.
pub fn request(cx: &App) -> Option<WindowDecorations> {
    cfg!(target_os = "linux").then(|| decorations(wanted(cx)))
}

fn decorations(custom: bool) -> WindowDecorations {
    if custom {
        WindowDecorations::Client
    } else {
        WindowDecorations::Server
    }
}

/// Round corners need a window that lets what is behind it show there:
/// only Wayland is asked (an X11 window is transparent only with a
/// compositing manager and a visual to match, not tried).
fn can_round(cx: &App) -> bool {
    cfg!(target_os = "linux") && cx.compositor_name() == "Wayland"
}

/// The background a window about to open has.
pub fn background(cx: &App) -> WindowBackgroundAppearance {
    if can_round(cx) && wanted(cx) {
        WindowBackgroundAppearance::Transparent
    } else {
        WindowBackgroundAppearance::Opaque
    }
}

/// What each window was last asked to be, so a changed setting asks once.
#[derive(Default)]
struct Asked(HashMap<WindowId, bool>);

impl Global for Asked {}

/// Follows `weep.window.customTitleBar` in an open window: called as its
/// root renders. The compositor may still refuse.
fn follow_setting(window: &mut Window, cx: &mut App) {
    if !cfg!(target_os = "linux") {
        return;
    }
    let want = wanted(cx);
    let id = window.window_handle().window_id();
    let asked = &mut cx.default_global::<Asked>().0;
    // The window opened with the setting as it was then.
    let last = *asked.entry(id).or_insert(want);
    if last == want {
        return;
    }
    asked.insert(id, want);
    window.request_decorations(decorations(want));
    if can_round(cx) {
        window.set_background_appearance(background(cx));
    }
}

/// The radius of each of the window's corners, from the top left clockwise:
/// round where WEEP decorates the window and both sides at the corner are
/// free.
fn corner_radii(window: &Window, cx: &App) -> [f32; 4] {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return [0.; 4];
    };
    if !can_round(cx) || !wanted(cx) || window.is_maximized() || window.is_fullscreen() {
        return [0.; 4];
    }
    radii(
        Sides::free(tiling),
        crate::theme::metrics::WINDOW_CORNER_RADIUS,
    )
}

/// A corner is round when both its sides are free.
fn radii(sides: Sides, radius: f32) -> [f32; 4] {
    let r = |a: bool, b: bool| if a && b { radius } else { 0. };
    [
        r(sides.top, sides.left),
        r(sides.top, sides.right),
        r(sides.bottom, sides.right),
        r(sides.bottom, sides.left),
    ]
}

fn corners(radii: [f32; 4]) -> Corners<Pixels> {
    Corners {
        top_left: px(radii[0]),
        top_right: px(radii[1]),
        bottom_right: px(radii[2]),
        bottom_left: px(radii[3]),
    }
}

/// A window's root with the window's corners: its background ends there.
/// Also where an open window follows the setting.
pub fn rounded<E: Styled>(root: E, window: &mut Window, cx: &mut App) -> E {
    follow_setting(window, cx);
    let radii = corner_radii(window, cx);
    if radii == [0.; 4] {
        return root;
    }
    root.rounded_tl(px(radii[0]))
        .rounded_tr(px(radii[1]))
        .rounded_br(px(radii[2]))
        .rounded_bl(px(radii[3]))
}

/// Whether WEEP decorates this window: Linux, and the compositor agreed.
pub fn client_decorated(window: &Window) -> bool {
    cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Client { .. })
}

/// The window's sides that take part: not one tiled against a screen edge or
/// another window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sides {
    pub top: bool,
    pub left: bool,
    pub right: bool,
    pub bottom: bool,
}

impl Sides {
    #[cfg(test)]
    const ALL: Sides = Sides {
        top: true,
        left: true,
        right: true,
        bottom: true,
    };

    fn free(tiling: Tiling) -> Self {
        Sides {
            top: !tiling.top,
            left: !tiling.left,
            right: !tiling.right,
            bottom: !tiling.bottom,
        }
    }
}

/// The resize bands of a `w` x `h` window as `(x, y, width, height, edge)`:
/// a strip `band` deep along each free side, whose ends within `corner` of a
/// window corner resize both ways when the other side there is free too.
pub fn bands(
    w: f32,
    h: f32,
    band: f32,
    corner: f32,
    sides: Sides,
) -> Vec<(f32, f32, f32, f32, ResizeEdge)> {
    use ResizeEdge::*;
    let mut out = Vec::new();
    let corner_x = corner.min(w / 2.);
    let corner_y = corner.min(h / 2.);
    let pick = |other: bool, both: ResizeEdge, alone: ResizeEdge| if other { both } else { alone };
    // A horizontal strip at `y`: its left end, middle and right end.
    let mut across = |y: f32, alone: ResizeEdge, at_left: ResizeEdge, at_right: ResizeEdge| {
        out.push((0., y, corner_x, band, pick(sides.left, at_left, alone)));
        out.push((corner_x, y, w - 2. * corner_x, band, alone));
        out.push((
            w - corner_x,
            y,
            corner_x,
            band,
            pick(sides.right, at_right, alone),
        ));
    };
    if sides.top {
        across(0., Top, TopLeft, TopRight);
    }
    if sides.bottom {
        across(h - band, Bottom, BottomLeft, BottomRight);
    }
    // A vertical strip at `x`: its top end, middle and bottom end.
    let mut down = |x: f32, alone: ResizeEdge, at_top: ResizeEdge, at_bottom: ResizeEdge| {
        out.push((x, 0., band, corner_y, pick(sides.top, at_top, alone)));
        out.push((x, corner_y, band, h - 2. * corner_y, alone));
        out.push((
            x,
            h - corner_y,
            band,
            corner_y,
            pick(sides.bottom, at_bottom, alone),
        ));
    };
    if sides.left {
        down(0., Left, TopLeft, BottomLeft);
    }
    if sides.right {
        down(w - band, Right, TopRight, BottomRight);
    }
    out
}

fn cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

/// The frame over a window's content, as its root's last child: nothing
/// where the system decorates the window, or while it is maximised or full
/// screen.
pub fn render(theme: &Theme, window: &Window, cx: &App) -> Option<AnyElement> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let Decorations::Client { tiling } = window.window_decorations() else {
        return None;
    };
    if window.is_maximized() || window.is_fullscreen() {
        return None;
    }
    let sides = Sides::free(tiling);
    let round = corners(corner_radii(window, cx));
    let line = theme.border;
    let band = crate::theme::metrics::RESIZE_BAND;
    let corner = crate::theme::metrics::RESIZE_CORNER;
    Some(
        canvas(
            move |bounds, window, _| {
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                bands(w, h, band, corner, sides)
                    .into_iter()
                    .map(|(x, y, bw, bh, edge)| {
                        let at =
                            Bounds::new(bounds.origin + point(px(x), px(y)), size(px(bw), px(bh)));
                        // What lies under the band is not hovered or clicked.
                        (window.insert_hitbox(at, HitboxBehavior::BlockMouse), edge)
                    })
                    .collect::<Vec<_>>()
            },
            move |bounds, hitboxes, window, _| {
                // Fleet's hairline: one device pixel inside each free edge,
                // round the corners.
                let one = |on: bool| {
                    if on {
                        px(1. / window.scale_factor())
                    } else {
                        px(0.)
                    }
                };
                window.paint_quad(quad(
                    bounds,
                    round,
                    gpui::transparent_black(),
                    Edges {
                        top: one(sides.top),
                        right: one(sides.right),
                        bottom: one(sides.bottom),
                        left: one(sides.left),
                    },
                    line,
                    BorderStyle::Solid,
                ));

                for (hitbox, edge) in &hitboxes {
                    window.set_cursor_style(cursor(*edge), hitbox);
                }
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || e.button != MouseButton::Left {
                        return;
                    }
                    if let Some((_, edge)) = hitboxes.iter().find(|(h, _)| h.is_hovered(window)) {
                        window.start_window_resize(*edge);
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ResizeEdge::*;

    fn at(bands: &[(f32, f32, f32, f32, ResizeEdge)], x: f32, y: f32) -> Option<ResizeEdge> {
        // The last band laid is the one in front.
        bands
            .iter()
            .rev()
            .find(|(bx, by, w, h, _)| x >= *bx && x < bx + w && y >= *by && y < by + h)
            .map(|b| b.4)
    }

    #[test]
    fn a_free_window_resizes_from_every_edge_and_corner() {
        let b = bands(800., 600., 5., 14., Sides::ALL);
        assert_eq!(at(&b, 400., 2.), Some(Top));
        assert_eq!(at(&b, 400., 598.), Some(Bottom));
        assert_eq!(at(&b, 2., 300.), Some(Left));
        assert_eq!(at(&b, 798., 300.), Some(Right));
        assert_eq!(at(&b, 2., 2.), Some(TopLeft));
        assert_eq!(at(&b, 10., 2.), Some(TopLeft));
        assert_eq!(at(&b, 2., 10.), Some(TopLeft));
        assert_eq!(at(&b, 790., 2.), Some(TopRight));
        assert_eq!(at(&b, 798., 590.), Some(BottomRight));
        assert_eq!(at(&b, 2., 590.), Some(BottomLeft));
        // Past the band, and past a corner's reach along it.
        assert_eq!(at(&b, 400., 5.), None);
        assert_eq!(at(&b, 14., 2.), Some(Top));
        assert_eq!(at(&b, 10., 10.), None);
    }

    #[test]
    fn a_tiled_side_has_no_band_and_makes_no_corner() {
        let sides = Sides {
            left: false,
            ..Sides::ALL
        };
        let b = bands(800., 600., 5., 14., sides);
        assert_eq!(at(&b, 2., 300.), None);
        assert_eq!(at(&b, 2., 2.), Some(Top));
        assert_eq!(at(&b, 2., 598.), Some(Bottom));
        assert_eq!(at(&b, 798., 2.), Some(TopRight));
        let none = Sides {
            top: false,
            left: false,
            right: false,
            bottom: false,
        };
        assert!(bands(800., 600., 5., 14., none).is_empty());
    }

    #[test]
    fn a_corner_is_round_only_between_two_free_sides() {
        assert_eq!(radii(Sides::ALL, 10.), [10.; 4]);
        let sides = Sides {
            left: false,
            ..Sides::ALL
        };
        assert_eq!(radii(sides, 10.), [0., 10., 10., 0.]);
    }

    #[test]
    fn a_window_smaller_than_two_corners_keeps_its_bands_inside() {
        let b = bands(20., 20., 5., 14., Sides::ALL);
        assert!(b
            .iter()
            .all(|(x, y, w, h, _)| *x >= 0. && *y >= 0. && x + w <= 20. && y + h <= 20.));
        assert_eq!(at(&b, 2., 2.), Some(TopLeft));
        assert_eq!(at(&b, 18., 18.), Some(BottomRight));
    }
}
