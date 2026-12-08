//! Fleet's scrollbar: a 6 px thumb flush with the surface's edge; under the
//! pointer, or held, an 8 px thumb on a track of the same width, both fading
//! in. A press on the thumb drags it, a press on the track brings the thumb's
//! middle under the pointer and drags from there. A list's thumb shows only
//! for a while after a scroll; the editor's is always there. Measured in
//! `docs/fleet-probe.md`, "The scrollbar under the pointer".
//!
//! One bar for everything that scrolls: `scrollbar` on a gpui scroll handle,
//! `bar` on plain values (the data grid's horizontal one), and the editor,
//! whose scrolling is its own, through `BarState`, `paint_track` and
//! `paint_thumb`. The geometry and the fades are plain functions, tested.

use crate::theme::{metrics, Metrics, Theme};
use gpui::{
    canvas, div, fill, point, prelude::*, px, size, Along, App, Axis, Bounds, Context, Corners,
    DispatchPhase, Div, DragMoveEvent, ElementId, Entity, Hitbox, HitboxBehavior, Hsla,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, Rgba,
    ScrollHandle, Stateful, Window,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The value carried while the thumb is dragged: the handle to move and where
/// in the thumb the pointer grabbed it (set when the drag starts).
struct ThumbDrag {
    /// Which scrollbar: the element id it was given.
    id: ElementId,
    handle: ScrollHandle,
    grab: Cell<Pixels>,
}

pub struct EmptyView;

impl Render for EmptyView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// The scrollbar for `handle`, to be placed as an absolutely positioned child
/// of the scrolling element's parent (which must be `relative`). `width` is the
/// thumb's width. In the tui skin it is a column one cell wide at the right
/// edge, the thumb in whole rows (`skin::paint_scrollbar`).
pub fn scrollbar(
    id: impl Into<ElementId>,
    handle: &ScrollHandle,
    width: f32,
    theme: &Theme,
    m: &Metrics,
) -> impl IntoElement {
    let id: ElementId = id.into();
    let handle = handle.clone();
    let theme = theme.clone();
    let m = *m;
    crate::skin::with_window(move |window, cx| {
        if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
            let cell = crate::skin::Cell::current(cx);
            tui_scrollbar(id, &handle, cell, &theme, &m).into_any_element()
        } else {
            let source = Source::Handle(handle);
            bar(
                id,
                source,
                Axis::Vertical,
                width,
                false,
                &theme,
                &m,
                window,
                cx,
            )
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(px(zone(width, &m)))
            .into_any_element()
        }
    })
}

/// A popup's scrollbar: [`scrollbar`] with the popup's narrower thumb
/// (`POPUP_SCROLLBAR_THUMB`). Every popup whose list can outgrow it places
/// this beside the list, so none scrolls without a thumb.
pub fn popup_scrollbar(
    id: impl Into<ElementId>,
    handle: &ScrollHandle,
    theme: &Theme,
    m: &Metrics,
) -> impl IntoElement {
    scrollbar(id, handle, m.popup_scrollbar_thumb, theme, m)
}

/// A popup's rows as a list that scrolls, with its bar: as tall as its rows
/// while the popup has room, shrinking under the popup's `max_h` and
/// scrolling from there. `list` carries the id, the rows (none of them
/// shrinking) and the pads; a list that fills its popup gets `flex_1` on
/// itself and on what comes back.
pub fn popup_list(
    list: Stateful<Div>,
    id: impl Into<ElementId>,
    handle: &ScrollHandle,
    theme: &Theme,
    m: &Metrics,
) -> Div {
    div()
        .relative()
        .min_h_0()
        .flex()
        .flex_col()
        .child(list.min_h_0().overflow_y_scroll().track_scroll(handle))
        .child(popup_scrollbar(id, handle, theme, m))
}

/// A popup's height at most: Goto's cap, less in a window too low for it
/// (the popup's top at `GOTO_TOP`, an island's margin kept under it).
pub fn popup_max_height(viewport: gpui::Size<Pixels>, m: &Metrics) -> Pixels {
    px(m.goto_max_height)
        .min(viewport.height - px(m.goto_top + m.island_margin))
        .max(px(0.))
}

/// The tui skin's scrollbar: a one-cell column, the thumb in whole rows,
/// dragged as Fleet's is.
fn tui_scrollbar(
    id: ElementId,
    handle: &ScrollHandle,
    cell: crate::skin::Cell,
    theme: &Theme,
    m: &Metrics,
) -> impl IntoElement {
    let bounds = handle.bounds();
    let max = handle.max_offset();
    let track = bounds.size.height;
    let visible = max.y > px(0.) && track > px(0.);
    let rows = crate::skin::Cell::fit(track, cell.h);
    let (total, seen, offset) = (
        f32::from(track + max.y),
        f32::from(track),
        f32::from(-handle.offset().y),
    );
    // As `paint_scrollbar` places it: whole rows, at least one.
    let len = if visible && rows > 0 {
        ((rows as f32 * seen / total).round() as usize).clamp(1, rows)
    } else {
        0
    };
    let room = rows.saturating_sub(len);
    let start = if visible {
        ((offset / f32::from(max.y)).clamp(0., 1.) * room as f32).round() as usize
    } else {
        0
    };
    let scrollable = cell.rows(room);
    let thumb = if visible {
        theme.scrollbar_thumb
    } else {
        gpui::transparent_black()
    };
    let m = *m;
    let this_id = id.clone();
    let drag_id = id.clone();
    div()
        .id(id)
        .absolute()
        .top_0()
        .bottom_0()
        .right_0()
        .w(px(cell.w))
        .when(!visible, |d| d.invisible())
        .on_drag_move(move |e: &DragMoveEvent<ThumbDrag>, _, cx| {
            let drag = e.drag(cx);
            if drag.id != this_id || scrollable <= px(0.) {
                return;
            }
            let top = e.event.position.y - e.bounds.origin.y - drag.grab.get();
            let fraction = (top / scrollable).clamp(0., 1.);
            drag.handle
                .set_offset(Point::new(px(0.), -max.y * fraction));
        })
        .child(
            gpui::canvas(
                |_, _, _| (),
                move |b, _, window, _| {
                    crate::skin::paint_scrollbar(
                        window, b, cell, offset, seen, total, None, thumb, &m,
                    );
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .child(
            div()
                .id("thumb")
                .absolute()
                .top(cell.rows(start))
                .left_0()
                .w(px(cell.w))
                .h(cell.rows(len))
                .on_drag(
                    ThumbDrag {
                        id: drag_id,
                        handle: handle.clone(),
                        grab: Cell::new(px(0.)),
                    },
                    |drag: &ThumbDrag, grab: Point<Pixels>, _window, cx| {
                        drag.grab.set(grab.y);
                        cx.new(|_| EmptyView)
                    },
                ),
        )
}

// ---- the geometry: plain functions ---------------------------------------------------

/// A thumb along its track: where it starts, how long it is, the track's
/// length and how far the content scrolls. All along the bar's axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thumb {
    pub start: f32,
    pub len: f32,
    pub track: f32,
    pub max_scroll: f32,
}

/// The thumb of a view `extent` long on `content`, scrolled by `scroll`, in
/// a track `track` long: the view's share of the track, at least `min`.
/// None when everything shows.
pub fn thumb(scroll: f32, content: f32, extent: f32, track: f32, min: f32) -> Option<Thumb> {
    if content <= extent || extent <= 0. || track <= 0. {
        return None;
    }
    let len = (track * extent / content).max(min).min(track);
    let max_scroll = content - extent;
    let start = (track - len) * (scroll / max_scroll).clamp(0., 1.);
    Some(Thumb {
        start,
        len,
        track,
        max_scroll,
    })
}

impl Thumb {
    /// The scroll a thumb starting at `start` stands for.
    pub fn scroll_at(&self, start: f32) -> f32 {
        let room = self.track - self.len;
        if room <= 0. {
            return 0.;
        }
        (start / room).clamp(0., 1.) * self.max_scroll
    }

    /// A press at `at` along the track: where in the thumb the pointer holds
    /// it and, for a press beside the thumb, the scroll that brings the
    /// thumb's middle under the pointer (Fleet: a click at 600 in the editor's
    /// track left the thumb at 588-612, one at 85 at the top's 76-100).
    pub fn press(&self, at: f32) -> (f32, Option<f32>) {
        if at >= self.start && at < self.start + self.len {
            return (at - self.start, None);
        }
        let grab = self.len / 2.;
        let start = (at - grab).clamp(0., (self.track - self.len).max(0.));
        (at - start, Some(self.scroll_at(start)))
    }

    /// The scroll while the pointer, holding the thumb `grab` from its start,
    /// is at `at`.
    pub fn drag(&self, at: f32, grab: f32) -> f32 {
        self.scroll_at(at - grab)
    }
}

/// Whether `across`, measured from the bar's outer edge inwards, is on the
/// bar: the `zone` next to the edge.
pub fn in_zone(across: f32, zone: f32) -> bool {
    across >= 0. && across < zone
}

/// The hovered bar's width for an idle thumb `thin` wide: Fleet's 6 becomes
/// 8; a narrower bar (the popup's) grows by the same 2 (estimate).
pub fn wide(thin: f32, m: &Metrics) -> f32 {
    thin + (m.scrollbar_thumb_hovered - m.scrollbar_thumb)
}

/// How much next to the edge takes the pointer.
pub fn zone(thin: f32, m: &Metrics) -> f32 {
    m.scrollbar_hit.max(wide(thin, m))
}

/// A fade's level `elapsed` ms after it turned from `from` towards `to`:
/// there after `SCROLLBAR_FADE_MS`, the steps getting smaller.
pub fn fade(from: f32, to: f32, elapsed: f32) -> f32 {
    let t = (elapsed / metrics::SCROLLBAR_FADE_MS).clamp(0., 1.);
    from + (to - from) * (1. - (1. - t) * (1. - t))
}

/// Whether a list's idle thumb is still there `elapsed` ms after its last
/// scroll (it fades in with the scroll and out after this).
pub fn lingers(elapsed: f32) -> bool {
    elapsed < metrics::SCROLLBAR_LINGER_MS
}

/// What a bar looks like at a moment: how far the hovered look (the track,
/// the hovered thumb) and the pressed colour have come in, and how much of
/// the idle thumb shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub hover: f32,
    pub press: f32,
    pub idle: f32,
}

impl Look {
    /// The thumb is wide from the fade's first frame to its last: Fleet's
    /// width does not animate (the eighth pixel is thumb-coloured one frame
    /// after the track shows, and the thumb is 6 again when the track is gone).
    pub fn is_wide(&self) -> bool {
        self.hover > 0. || self.press > 0.
    }
}

type Stop = [f32; 4];

fn stop(c: Hsla) -> Stop {
    let c = Rgba::from(c);
    [c.r, c.g, c.b, c.a]
}

/// `a` towards `b` by `t`, alpha-weighted, so a colour fading in from
/// nothing keeps its own hue.
pub fn mix(a: Stop, b: Stop, t: f32) -> Stop {
    let alpha = a[3] + (b[3] - a[3]) * t;
    if alpha <= 0. {
        return [b[0], b[1], b[2], 0.];
    }
    let c = |i: usize| (a[i] * a[3] * (1. - t) + b[i] * b[3] * t) / alpha;
    [c(0), c(1), c(2), alpha]
}

/// The thumb's colour for a look: the idle colour as far as it shows, then
/// the hovered one, then the pressed one.
pub fn thumb_stop(look: &Look, idle: Stop, hovered: Stop, pressed: Stop) -> Stop {
    let idle = [idle[0], idle[1], idle[2], idle[3] * look.idle];
    mix(mix(idle, hovered, look.hover), pressed, look.press)
}

// ---- the state between frames ---------------------------------------------------------

#[derive(Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    since: Option<Instant>,
}

impl Fade {
    const OFF: Fade = Fade {
        from: 0.,
        to: 0.,
        since: None,
    };

    fn elapsed(&self, now: Instant) -> f32 {
        self.since.map_or(f32::MAX, |since| {
            now.saturating_duration_since(since).as_secs_f32() * 1000.
        })
    }

    fn level(&self, now: Instant) -> f32 {
        fade(self.from, self.to, self.elapsed(now))
    }

    fn turn(&mut self, to: f32, now: Instant) {
        if to != self.to {
            self.from = self.level(now);
            self.to = to;
            self.since = Some(now);
        }
    }

    fn running(&self, now: Instant) -> bool {
        self.elapsed(now) < metrics::SCROLLBAR_FADE_MS
    }
}

/// What a bar keeps between frames: the drag, the fades and the last scroll.
pub struct BarState {
    /// While the thumb is held: where in the thumb, along the track.
    pub drag: Option<f32>,
    hover: Fade,
    press: Fade,
    /// A list's thumb at rest, shown by a scroll.
    idle: Fade,
    /// The scroll last painted and when it last changed (None: not since
    /// the bar came up).
    seen: Option<(f32, Option<Instant>)>,
    /// The moment a timer was last set for: when the lingering thumb starts to go.
    wake: Option<Instant>,
}

impl Default for BarState {
    fn default() -> Self {
        BarState {
            drag: None,
            hover: Fade::OFF,
            press: Fade::OFF,
            idle: Fade::OFF,
            seen: None,
            wake: None,
        }
    }
}

impl BarState {
    /// Takes in a frame's facts (the pointer on the bar, the scroll) and
    /// gives the look to paint. `idle_shown`: the thumb is there at rest
    /// (the editor's); otherwise only for a while after a scroll.
    pub fn frame(&mut self, hovered: bool, scroll: f32, idle_shown: bool, now: Instant) -> Look {
        let held = self.drag.is_some();
        self.hover.turn(if hovered || held { 1. } else { 0. }, now);
        self.press.turn(if held { 1. } else { 0. }, now);
        match &mut self.seen {
            Some((last, at)) if *last != scroll => {
                *last = scroll;
                *at = Some(now);
            }
            Some(_) => {}
            None => self.seen = Some((scroll, None)),
        }
        let lingering = self.since_scroll(now).is_some_and(lingers);
        self.idle.turn(if lingering { 1. } else { 0. }, now);
        let idle = if idle_shown { 1. } else { self.idle.level(now) };
        Look {
            hover: self.hover.level(now),
            press: self.press.level(now),
            idle,
        }
    }

    fn since_scroll(&self, now: Instant) -> Option<f32> {
        let at = self.seen?.1?;
        Some(now.saturating_duration_since(at).as_secs_f32() * 1000.)
    }

    /// Whether the next frame differs with nothing else happening.
    pub fn animating(&self, idle_shown: bool, now: Instant) -> bool {
        self.hover.running(now)
            || self.press.running(now)
            || (!idle_shown && self.idle.running(now))
    }

    /// When the lingering thumb starts to go, if that is still ahead and no
    /// timer was set for it yet (the caller sets one).
    pub fn wake_at(&mut self, idle_shown: bool, now: Instant) -> Option<Duration> {
        if idle_shown {
            return None;
        }
        let at = self.seen?.1?;
        let due = at + Duration::from_secs_f32(metrics::SCROLLBAR_LINGER_MS / 1000.);
        if due <= now || self.wake == Some(due) {
            return None;
        }
        self.wake = Some(due);
        Some(due - now)
    }
}

// ---- painting ---------------------------------------------------------------------------

fn hsla(s: Stop) -> Hsla {
    Rgba {
        r: s[0],
        g: s[1],
        b: s[2],
        a: s[3],
    }
    .into()
}

/// A strip `across` thick along `bounds`' far edge (the right one of a
/// vertical bar, the bottom one of a horizontal), from `start` for `len`.
fn strip(bounds: Bounds<Pixels>, axis: Axis, across: f32, start: f32, len: f32) -> Bounds<Pixels> {
    match axis {
        Axis::Vertical => Bounds::new(
            point(
                bounds.origin.x + bounds.size.width - px(across),
                bounds.origin.y + px(start),
            ),
            size(px(across), px(len)),
        ),
        Axis::Horizontal => Bounds::new(
            point(
                bounds.origin.x + px(start),
                bounds.origin.y + bounds.size.height - px(across),
            ),
            size(px(len), px(across)),
        ),
    }
}

/// The track: `wide` across along the far edge of `bounds`, over its length
/// less `short` at the end, with round ends; there only as far as the
/// hovered look is.
pub fn paint_track(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    axis: Axis,
    look: &Look,
    (wide, short): (f32, f32),
    theme: &Theme,
) {
    if look.hover <= 0. {
        return;
    }
    let length = (f32::from(bounds.size.along(axis)) - short).max(0.);
    window.paint_quad(
        fill(
            strip(bounds, axis, wide, 0., length),
            theme.scrollbar_track_hovered.opacity(look.hover),
        )
        .corner_radii(Corners::all(px(wide / 2.))),
    );
}

/// The thumb: `thin` across at rest, `wide` under the pointer or held.
pub fn paint_thumb(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    axis: Axis,
    thumb: &Thumb,
    look: &Look,
    (thin, wide): (f32, f32),
    theme: &Theme,
) {
    let across = if look.is_wide() { wide } else { thin };
    let color = thumb_stop(
        look,
        stop(theme.scrollbar_thumb),
        stop(theme.scrollbar_thumb_hovered),
        stop(theme.scrollbar_thumb_pressed),
    );
    if color[3] <= 0. {
        return;
    }
    window.paint_quad(
        fill(
            strip(bounds, axis, across, thumb.start, thumb.len),
            hsla(color),
        )
        .corner_radii(Corners::all(px(across / 2.))),
    );
}

// ---- the element ------------------------------------------------------------------------

/// What a bar scrolls.
#[derive(Clone)]
pub enum Source {
    /// A gpui scroll handle, along the bar's axis.
    Handle(ScrollHandle),
    /// Plain values: the view's length, the content's, the scroll, and how
    /// to scroll (the caller sees to its own repaint).
    Values {
        extent: f32,
        content: f32,
        scroll: f32,
        set: Rc<dyn Fn(f32, &mut Window, &mut App)>,
    },
}

impl Source {
    /// The view's length, the content's and the scroll.
    fn values(&self, axis: Axis) -> (f32, f32, f32) {
        match self {
            Source::Handle(handle) => {
                let extent = f32::from(handle.bounds().size.along(axis));
                let max = f32::from(handle.max_offset().along(axis));
                let scroll = -f32::from(handle.offset().along(axis));
                (extent, extent + max, scroll)
            }
            Source::Values {
                extent,
                content,
                scroll,
                ..
            } => (*extent, *content, *scroll),
        }
    }

    fn set(&self, axis: Axis, scroll: f32, window: &mut Window, cx: &mut App) {
        match self {
            Source::Handle(handle) => {
                let offset = handle.offset().apply_along(axis, |_| px(-scroll));
                handle.set_offset(offset);
            }
            Source::Values { set, .. } => set(scroll, window, cx),
        }
    }
}

/// What a bar's prepaint hands its paint: nothing when everything shows.
pub struct Laid {
    thumb: Thumb,
    scroll: f32,
    hitbox: Hitbox,
}

/// Fleet's bar for `source`, as an element for the caller to place: its far
/// edge (the right of a vertical bar, the bottom of a horizontal) is the
/// bar's, its length the track, and `zone` across it takes the pointer.
/// `thin` is the thumb's width at rest.
#[allow(clippy::too_many_arguments)]
pub fn bar(
    id: impl Into<ElementId>,
    source: Source,
    axis: Axis,
    thin: f32,
    idle_shown: bool,
    theme: &Theme,
    m: &Metrics,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Canvas<Option<Laid>> {
    let key = ElementId::NamedChild(Arc::new(id.into()), "bar".into());
    let state: Entity<BarState> = window.use_keyed_state(key, cx, |_, _| BarState::default());
    let theme = theme.clone();
    let (wide, min, short) = (wide(thin, m), m.scrollbar_thumb_min, m.scrollbar_track_end);
    let prepaint_source = source.clone();
    canvas(
        move |bounds, window, _| {
            let (extent, content, scroll) = prepaint_source.values(axis);
            let track = f32::from(bounds.size.along(axis));
            let thumb = thumb(scroll, content, extent, track, min)?;
            // The rows under the bar take no press meant for it; the wheel still scrolls them.
            let hitbox = window.insert_hitbox(bounds, HitboxBehavior::BlockMouseExceptScroll);
            Some(Laid {
                thumb,
                scroll,
                hitbox,
            })
        },
        move |bounds, laid, window, cx| {
            let Some(Laid {
                thumb,
                scroll,
                hitbox,
            }) = laid
            else {
                // Everything shows: a drag held meanwhile is over.
                state.update(cx, |s, _| s.drag = None);
                return;
            };
            let now = Instant::now();
            let hovered = hitbox.is_hovered(window);
            let (look, animating, wake) = state.update(cx, |s, _| {
                (
                    s.frame(hovered, scroll, idle_shown, now),
                    s.animating(idle_shown, now),
                    s.wake_at(idle_shown, now),
                )
            });
            paint_track(window, bounds, axis, &look, (wide, short), &theme);
            paint_thumb(window, bounds, axis, &thumb, &look, (thin, wide), &theme);
            if animating {
                window.request_animation_frame();
            }
            if let Some(wait) = wake {
                let state = state.downgrade();
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = state.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
            let along = move |position: Point<Pixels>| {
                f32::from(position.along(axis) - bounds.origin.along(axis))
            };
            let (down, hb, src) = (state.clone(), hitbox.clone(), source.clone());
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || ev.button != MouseButton::Left
                    || !hb.is_hovered(window)
                {
                    return;
                }
                let (grab, jump) = thumb.press(along(ev.position));
                if let Some(scroll) = jump {
                    src.set(axis, scroll, window, cx);
                }
                down.update(cx, |s, cx| {
                    s.drag = Some(grab);
                    cx.notify();
                });
                cx.stop_propagation();
            });
            let (moved, hb, src) = (state.clone(), hitbox.clone(), source.clone());
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                match moved.read(cx).drag {
                    // The release was lost (outside the window): the drag is over.
                    Some(_) if ev.pressed_button != Some(MouseButton::Left) => {
                        moved.update(cx, |s, cx| {
                            s.drag = None;
                            cx.notify();
                        });
                    }
                    Some(grab) => {
                        src.set(axis, thumb.drag(along(ev.position), grab), window, cx);
                        moved.update(cx, |_, cx| cx.notify());
                    }
                    None if hb.is_hovered(window) != hovered => {
                        moved.update(cx, |_, cx| cx.notify());
                    }
                    None => {}
                }
            });
            let up = state.clone();
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture
                    && ev.button == MouseButton::Left
                    && up.read(cx).drag.is_some()
                {
                    up.update(cx, |s, cx| {
                        s.drag = None;
                        cx.notify();
                    });
                }
            });
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn the_thumb_is_the_views_share_of_the_track() {
        // Nothing to scroll: no thumb.
        assert_eq!(thumb(0., 100., 100., 100., 24.), None);
        assert_eq!(thumb(0., 50., 100., 100., 24.), None);
        assert_eq!(thumb(0., 500., 0., 100., 24.), None);
        // A 700 px view on 1400 of content: half the track, from the top to the bottom.
        let t = thumb(0., 1400., 700., 700., 24.).unwrap();
        assert_eq!((t.start, t.len, t.max_scroll), (0., 350., 700.));
        assert_eq!(thumb(350., 1400., 700., 700., 24.).unwrap().start, 175.);
        assert_eq!(thumb(700., 1400., 700., 700., 24.).unwrap().start, 350.);
        // Past either end it stays in the track.
        assert_eq!(thumb(-50., 1400., 700., 700., 24.).unwrap().start, 0.);
        assert_eq!(thumb(9000., 1400., 700., 700., 24.).unwrap().start, 350.);
        // Fleet's 1000-line file: the thumb is never under 24.
        let t = thumb(0., 22_000., 700., 700., 24.).unwrap();
        assert_eq!(t.len, 24.);
        // A track shorter than the view (a bar beside a header): the same share.
        assert_eq!(thumb(0., 1400., 700., 600., 24.).unwrap().len, 300.);
    }

    #[test]
    fn a_thumbs_place_gives_its_scroll_back() {
        let t = thumb(210., 1400., 700., 700., 24.).unwrap();
        assert!(near(t.scroll_at(t.start), 210.));
        assert_eq!(t.scroll_at(-10.), 0.);
        assert_eq!(t.scroll_at(5000.), 700.);
        // A thumb that fills its track scrolls nothing.
        let full = Thumb {
            start: 0.,
            len: 100.,
            track: 100.,
            max_scroll: 0.,
        };
        assert_eq!(full.scroll_at(10.), 0.);
    }

    #[test]
    fn a_press_on_the_thumb_holds_it_where_it_is() {
        let t = thumb(350., 1400., 700., 700., 24.).unwrap();
        // The thumb is 175..525.
        assert_eq!(t.press(175.), (0., None));
        assert_eq!(t.press(300.), (125., None));
        // The drag keeps the pointer at the same place in the thumb.
        assert!(near(t.drag(300., 125.), 350.));
        assert!(near(t.drag(310., 125.), 370.));
        assert_eq!(t.drag(-400., 125.), 0.);
        assert_eq!(t.drag(4000., 125.), 700.);
    }

    #[test]
    fn a_press_on_the_track_brings_the_thumbs_middle_there() {
        // Fleet, the 1000-line file in a 724 px editor: a 24 px thumb at the top.
        let t = thumb(0., 22_000., 724., 724., 24.).unwrap();
        let (grab, scroll) = t.press(524.);
        assert_eq!(grab, 12.);
        let scroll = scroll.unwrap();
        // The thumb now starts at 512: 512 of the 700 it can travel.
        let moved = thumb(scroll, 22_000., 724., 724., 24.).unwrap();
        assert!(near(moved.start, 512.));
        // The drag goes on from there without a jump.
        assert!(near(moved.drag(524., grab), scroll));
        // Next to an end the thumb stops at the end and the pointer holds it off its middle.
        let (grab, scroll) = t.press(720.);
        assert_eq!((grab, scroll), (20., Some(t.max_scroll)));
        let down = thumb(t.max_scroll, 22_000., 724., 724., 24.).unwrap();
        assert_eq!(down.press(4.), (4., Some(0.)));
    }

    #[test]
    fn the_zone_is_next_to_the_edge() {
        assert!(in_zone(0., 12.));
        assert!(in_zone(11.9, 12.));
        assert!(!in_zone(12., 12.));
        assert!(!in_zone(-0.5, 12.));
        let m = Metrics::at(1.);
        // Fleet's 6 becomes 8, in a zone of 12; the popup's 4.67 grows by the same 2.
        assert_eq!(wide(m.scrollbar_thumb, &m), 8.);
        assert_eq!(zone(m.scrollbar_thumb, &m), 12.);
        assert!(near(wide(m.popup_scrollbar_thumb, &m), 6.67));
        // A zoomed bar scales, zone and all.
        let m = Metrics::at(2.);
        assert_eq!(wide(m.scrollbar_thumb, &m), 16.);
        assert_eq!(zone(m.scrollbar_thumb, &m), 24.);
    }

    #[test]
    fn a_fade_arrives_in_its_time_with_smaller_steps() {
        assert_eq!(fade(0., 1., 0.), 0.);
        assert_eq!(fade(0., 1., metrics::SCROLLBAR_FADE_MS), 1.);
        assert_eq!(fade(0., 1., 9000.), 1.);
        assert_eq!(fade(1., 0., metrics::SCROLLBAR_FADE_MS), 0.);
        let half = fade(0., 1., metrics::SCROLLBAR_FADE_MS / 2.);
        assert!(half > 0.5 && half < 1.);
        // Turned back half way, it starts from where it was.
        assert_eq!(fade(half, 0., 0.), half);
    }

    #[test]
    fn a_lists_thumb_lingers_for_its_time() {
        assert!(lingers(0.));
        assert!(lingers(metrics::SCROLLBAR_LINGER_MS - 1.));
        assert!(!lingers(metrics::SCROLLBAR_LINGER_MS));
    }

    #[test]
    fn the_state_follows_hover_scroll_and_drag() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        // A list: nothing at rest.
        let mut s = BarState::default();
        let look = s.frame(false, 0., false, ms(0));
        assert_eq!((look.hover, look.press, look.idle), (0., 0., 0.));
        assert!(!look.is_wide() && !s.animating(false, ms(0)));
        assert_eq!(s.wake_at(false, ms(0)), None);
        // A scroll fades the thumb in, thin, and asks for one timer.
        assert_eq!(s.frame(false, 40., false, ms(100)).idle, 0.);
        assert!(s.animating(false, ms(101)));
        assert_eq!(s.wake_at(false, ms(100)), Some(Duration::from_millis(1500)));
        assert_eq!(s.wake_at(false, ms(200)), None);
        let look = s.frame(false, 40., false, ms(300));
        assert_eq!((look.idle, look.is_wide()), (1., false));
        assert!(!s.animating(false, ms(300)));
        // It starts to go 1.5 s after the scroll and is gone after the fade.
        assert_eq!(s.frame(false, 40., false, ms(1600)).idle, 1.);
        assert!(s.animating(false, ms(1650)));
        assert!(s.frame(false, 40., false, ms(1675)).idle < 1.);
        assert_eq!(s.frame(false, 40., false, ms(1800)).idle, 0.);
        assert!(!s.animating(false, ms(1800)));
        // The pointer on the bar: wide at once, the colours fading in.
        let look = s.frame(true, 40., false, ms(2000));
        assert_eq!(look.hover, 0.);
        assert!(s.animating(false, ms(2001)));
        let look = s.frame(true, 40., false, ms(2075));
        assert!(look.hover > 0.5 && look.is_wide());
        assert_eq!(s.frame(true, 40., false, ms(2200)).hover, 1.);
        // Held, it keeps the hovered look wherever the pointer is.
        s.drag = Some(3.);
        let look = s.frame(false, 60., false, ms(3000));
        assert_eq!((look.hover, look.press), (1., 0.));
        let look = s.frame(false, 80., false, ms(3200));
        assert_eq!((look.hover, look.press), (1., 1.));
        // Let go away from the bar: both fade, the thumb stays for its while.
        s.drag = None;
        s.frame(false, 80., false, ms(3300));
        let look = s.frame(false, 80., false, ms(3500));
        assert_eq!((look.hover, look.press, look.idle), (0., 0., 1.));
        // The editor's thumb is always there and needs no timer.
        let mut e = BarState::default();
        assert_eq!(e.frame(false, 0., true, ms(0)).idle, 1.);
        e.frame(false, 10., true, ms(10));
        assert_eq!(e.wake_at(true, ms(10)), None);
        assert!(!e.animating(true, ms(1600)));
    }

    #[test]
    fn the_thumbs_colour_fades_between_its_three() {
        let (idle, hovered, pressed) = ([1., 1., 1., 0.2], [1., 1., 1., 0.4], [1., 1., 1., 0.6]);
        let look = |hover, press, idle| Look { hover, press, idle };
        let same = |a: Stop, b: Stop| (0..4).all(|i| near(a[i], b[i]));
        assert!(same(
            thumb_stop(&look(0., 0., 1.), idle, hovered, pressed),
            idle
        ));
        assert!(same(
            thumb_stop(&look(1., 0., 1.), idle, hovered, pressed),
            hovered
        ));
        assert!(same(
            thumb_stop(&look(1., 1., 1.), idle, hovered, pressed),
            pressed
        ));
        assert!(near(
            thumb_stop(&look(0.5, 0., 1.), idle, hovered, pressed)[3],
            0.3
        ));
        // A hidden thumb is nothing, and comes in with the hovered colour's own hue.
        assert_eq!(thumb_stop(&look(0., 0., 0.), idle, hovered, pressed)[3], 0.);
        let red = [1., 0., 0., 0.4];
        let c = thumb_stop(&look(0.5, 0., 0.), idle, red, pressed);
        assert!(near(c[0], 1.) && near(c[1], 0.) && near(c[3], 0.2));
    }
}
