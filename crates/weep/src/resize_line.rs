//! Fleet's resize highlight: the line in the gap between two islands while the pointer is
//! over the gap or drags it (`highlight.resize.*`; `docs/fleet-probe.md`, "The resize
//! highlight"). A line `RESIZE_LINE` wide down the middle of the gap, its colour running
//! from the centre colour at the pointer to the edge colour at both ends, faded in on hover
//! and turned to the pressed colour while the button is down.
//!
//! The element fills its parent, which is the splitter (a `relative` div): it only paints
//! and watches the pointer, the drag itself stays with the splitter.

use crate::theme::{Metrics, Theme};
use gpui::{
    fill, linear_color_stop, linear_gradient, point, px, App, Bounds, DispatchPhase, Element,
    ElementId, GlobalElementId, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Position, Rgba, Style,
    Window,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

/// How long a change of state takes, in milliseconds: Fleet's centre pixel went from
/// hidden to hovered in about 95 ms, hovered to pressed and back in about 130, and out in
/// about 60, read at 100 Hz through a software renderer. An estimate.
const FADE_MS: f32 = 130.;

/// The pieces each side of the pointer is painted in.
const PIECES: usize = 12;

/// The states as levels the fade moves between.
const HIDDEN: f32 = 0.;
const HOVERED: f32 = 1.;
const PRESSED: f32 = 2.;

/// The level a splitter is heading for.
pub fn target(hovered: bool, pressed: bool, other_drag: bool) -> f32 {
    if pressed {
        PRESSED
    } else if hovered && !other_drag {
        HOVERED
    } else {
        HIDDEN
    }
}

/// The level `elapsed_ms` into a fade from `from` to `to`, easing out.
pub fn level(from: f32, to: f32, elapsed_ms: f32) -> f32 {
    let t = (elapsed_ms / FADE_MS).clamp(0., 1.);
    let eased = 1. - (1. - t) * (1. - t);
    from + (to - from) * eased
}

/// One end of the gradient as straight (not premultiplied) sRGB with alpha.
type Stop = [f32; 4];

/// The centre and edge stops of one state, made safe to interpolate whichever way the
/// renderer does it: over an opaque edge the centre is laid on the edge first, so both
/// stops are opaque; a fully transparent edge takes the centre's colour, so only alpha
/// runs along the line.
pub fn stops(centre: Stop, edge: Stop) -> (Stop, Stop) {
    if edge[3] >= 1. {
        let a = centre[3];
        let over = |i: usize| edge[i] + (centre[i] - edge[i]) * a;
        ([over(0), over(1), over(2), 1.], edge)
    } else if edge[3] <= 0. {
        (centre, [centre[0], centre[1], centre[2], 0.])
    } else {
        (centre, edge)
    }
}

fn mix(a: Stop, b: Stop, t: f32) -> Stop {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// The centre and edge stops at a level: the hovered pair fading in up to `HOVERED`, then
/// on to the pressed pair.
pub fn stops_at(level: f32, hovered: (Stop, Stop), pressed: (Stop, Stop)) -> (Stop, Stop) {
    if level <= HOVERED {
        let k = level.max(0.);
        let fade = |s: Stop| [s[0], s[1], s[2], s[3] * k];
        (fade(hovered.0), fade(hovered.1))
    } else {
        let t = (level - HOVERED).min(1.);
        (mix(hovered.0, pressed.0, t), mix(hovered.1, pressed.1, t))
    }
}

fn stop(c: Hsla) -> Stop {
    let c = Rgba::from(c);
    [c.r, c.g, c.b, c.a]
}

fn hsla(s: Stop) -> Hsla {
    Rgba {
        r: s[0],
        g: s[1],
        b: s[2],
        a: s[3],
    }
    .into()
}

/// What the element keeps between frames.
struct State {
    pressed: Cell<bool>,
    /// The fade: from which level, to which, since when.
    from: Cell<f32>,
    to: Cell<f32>,
    since: Cell<Instant>,
    /// The pointer along the line when it was last over it: where the line stays while it
    /// fades out.
    centre: Cell<Pixels>,
    /// Whether the last frame painted anything, so a pointer that left still gets a frame.
    shown: Cell<bool>,
}

pub struct ResizeLine {
    id: ElementId,
    /// The line runs top to bottom (the gap between two columns).
    vertical: bool,
    width: Pixels,
    hovered: (Stop, Stop),
    pressed: (Stop, Stop),
    /// Lit from outside: `Some(false)` hovered, `Some(true)` pressed (a junction over the
    /// gap, `workspace/junctions.rs`).
    lit: Option<bool>,
}

/// The highlight for a splitter; `vertical` when the gap is between a left and a right island.
pub fn resize_line(
    id: impl Into<ElementId>,
    vertical: bool,
    theme: &Theme,
    m: &Metrics,
) -> ResizeLine {
    // Both states end in the hovered edge: Fleet's pressed line reached the background at
    // its ends, not `highlight.resize.border.edge.pressed`.
    let edge = stop(theme.resize_edge_hovered);
    ResizeLine {
        id: id.into(),
        vertical,
        width: px(m.resize_line),
        hovered: stops(stop(theme.resize_center_hovered), edge),
        pressed: stops(stop(theme.resize_center_pressed), edge),
        lit: None,
    }
}

impl ResizeLine {
    /// Lights the line as if hovered (`Some(false)`) or pressed (`Some(true)`) though the
    /// pointer is not over its own gap: a junction over the gap's end or middle is. The
    /// line still peaks at the pointer, clamped to its ends.
    pub fn lit(mut self, lit: Option<bool>) -> Self {
        self.lit = lit;
        self
    }
}

impl IntoElement for ResizeLine {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for ResizeLine {
    type RequestLayoutState = ();
    type PrepaintState = gpui::Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        style.inset.top = px(0.).into();
        style.inset.right = px(0.).into();
        style.inset.bottom = px(0.).into();
        style.inset.left = px(0.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _layout: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(id) = id else { return };
        let now = Instant::now();
        let state = window.with_element_state::<Rc<State>, _>(id, |state, _| {
            let state = state.unwrap_or_else(|| {
                Rc::new(State {
                    pressed: Cell::new(false),
                    from: Cell::new(HIDDEN),
                    to: Cell::new(HIDDEN),
                    since: Cell::new(now),
                    centre: Cell::new(px(0.)),
                    shown: Cell::new(false),
                })
            });
            (state.clone(), state)
        });

        let hovered = hitbox.is_hovered(window) || self.lit.is_some();
        let pressed = state.pressed.get() || self.lit == Some(true);
        let goal = target(hovered, pressed, cx.has_active_drag());
        let elapsed = now.duration_since(state.since.get()).as_secs_f32() * 1000.;
        let at = level(state.from.get(), state.to.get(), elapsed);
        if goal != state.to.get() {
            state.from.set(at);
            state.to.set(goal);
            state.since.set(now);
        }
        if at != goal {
            window.request_animation_frame();
        }
        state.shown.set(at > HIDDEN || goal > HIDDEN);

        if goal > HIDDEN {
            let mouse = window.mouse_position();
            let (lo, hi, along) = if self.vertical {
                (bounds.top(), bounds.bottom(), mouse.y)
            } else {
                (bounds.left(), bounds.right(), mouse.x)
            };
            state.centre.set(along.max(lo).min(hi));
        }
        if at > HIDDEN {
            let (centre, edge) = stops_at(at, self.hovered, self.pressed);
            let c = state.centre.get();
            let (lo, hi) = if self.vertical {
                (bounds.top(), bounds.bottom())
            } else {
                (bounds.left(), bounds.right())
            };
            let across = if self.vertical {
                bounds.left() + (bounds.size.width - self.width) / 2.
            } else {
                bounds.top() + (bounds.size.height - self.width) / 2.
            };
            let angle = if self.vertical { 180. } else { 90. };
            // Each side in short pieces: Fleet's ramp is straight in sRGB values, gpui's
            // gradient between two stops is not.
            for (from, to) in [(lo, c), (hi, c)] {
                for n in 0..PIECES {
                    let (t0, t1) = (n as f32 / PIECES as f32, (n + 1) as f32 / PIECES as f32);
                    let (a, b) = (from + (to - from) * t0, from + (to - from) * t1);
                    let (ca, cb) = (hsla(mix(edge, centre, t0)), hsla(mix(edge, centre, t1)));
                    // A gradient runs down or right: order the piece that way.
                    let (a, b, ca, cb) = if a <= b {
                        (a, b, ca, cb)
                    } else {
                        (b, a, cb, ca)
                    };
                    if b <= a {
                        continue;
                    }
                    let part = if self.vertical {
                        Bounds::from_corners(point(across, a), point(across + self.width, b))
                    } else {
                        Bounds::from_corners(point(a, across), point(b, across + self.width))
                    };
                    window.paint_quad(fill(
                        part,
                        linear_gradient(
                            angle,
                            linear_color_stop(ca, 0.),
                            linear_color_stop(cb, 1.),
                        ),
                    ));
                }
            }
        }

        window.on_mouse_event({
            let (state, hitbox) = (state.clone(), hitbox.clone());
            move |e: &MouseDownEvent, phase, window, _| {
                if phase == DispatchPhase::Bubble
                    && e.button == MouseButton::Left
                    && hitbox.is_hovered(window)
                {
                    state.pressed.set(true);
                    window.refresh();
                }
            }
        });
        window.on_mouse_event({
            let state = state.clone();
            move |_: &MouseUpEvent, phase, window, _| {
                if phase == DispatchPhase::Capture && state.pressed.get() {
                    state.pressed.set(false);
                    window.refresh();
                }
            }
        });
        window.on_mouse_event({
            let (state, hitbox) = (state.clone(), hitbox.clone());
            move |e: &MouseMoveEvent, phase, window, _| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                // A button let go outside the window never sent its release here.
                if state.pressed.get() && e.pressed_button.is_none() {
                    state.pressed.set(false);
                }
                if state.pressed.get() || state.shown.get() || hitbox.is_hovered(window) {
                    window.refresh();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCENT_30: Stop = [8. / 255., 112. / 255., 228. / 255., 0.3];
    const ACCENT: Stop = [8. / 255., 112. / 255., 228. / 255., 1.];
    const DARK: Stop = [9. / 255., 9. / 255., 9. / 255., 1.];
    const CLEAR: Stop = [1., 1., 1., 0.];

    fn bytes(s: Stop) -> [u8; 4] {
        s.map(|v| (v * 255.).round() as u8)
    }

    #[test]
    fn the_target_is_pressed_over_hovered_over_hidden() {
        assert_eq!(target(false, false, false), HIDDEN);
        assert_eq!(target(true, false, false), HOVERED);
        assert_eq!(target(true, true, false), PRESSED);
        // A drag that left the gap keeps its line; another drag passing over shows none.
        assert_eq!(target(false, true, true), PRESSED);
        assert_eq!(target(true, false, true), HIDDEN);
    }

    #[test]
    fn a_fade_starts_at_one_level_and_ends_at_the_other() {
        assert_eq!(level(0., 1., 0.), 0.);
        assert_eq!(level(0., 1., FADE_MS), 1.);
        assert_eq!(level(0., 1., 10. * FADE_MS), 1.);
        assert_eq!(level(2., 1., FADE_MS), 1.);
        let mid = level(0., 1., FADE_MS / 2.);
        assert!(mid > 0.5 && mid < 1., "eases out: {mid}");
    }

    #[test]
    fn over_an_opaque_edge_the_centre_is_fleets_measured_pixel() {
        // Fleet's dark theme, hovered: (8, 40, 75) at the pointer on the (9, 9, 9) window.
        let (centre, edge) = stops(ACCENT_30, DARK);
        assert_eq!(bytes(centre), [9, 40, 75, 255]);
        assert_eq!(edge, DARK);
        // Half way to the end the colour is half way too, as measured ((9, 25, 43)).
        assert_eq!(bytes(mix(centre, edge, 0.5)), [9, 24, 42, 255]);
    }

    #[test]
    fn a_transparent_edge_takes_the_centres_colour() {
        let (centre, edge) = stops(ACCENT_30, CLEAR);
        assert_eq!(centre, ACCENT_30);
        assert_eq!(edge, [ACCENT_30[0], ACCENT_30[1], ACCENT_30[2], 0.]);
    }

    #[test]
    fn the_level_fades_the_hovered_pair_in_and_then_turns_it_pressed() {
        let hovered = stops(ACCENT_30, DARK);
        let pressed = stops(ACCENT, DARK);
        let (c, e) = stops_at(HIDDEN, hovered, pressed);
        assert_eq!((c[3], e[3]), (0., 0.));
        let both = |(c, e): (Stop, Stop)| (bytes(c), bytes(e));
        assert_eq!(both(stops_at(HOVERED, hovered, pressed)), both(hovered));
        assert_eq!(both(stops_at(PRESSED, hovered, pressed)), both(pressed));
        let (c, _) = stops_at(1.5, hovered, pressed);
        assert!(c[2] > hovered.0[2] && c[2] < pressed.0[2]);
    }
}
