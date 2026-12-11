//! The wheel, for everything that scrolls (Fleet's `smoothScrolling` and
//! `scrollSensitivity`): one listener a window, first in line for a wheel
//! event. A stepped wheel's notch (a line delta of a line or more) is taken
//! out and handed on again over the next frames as the small line deltas
//! `smooth_scroll::Glide` gives, so whatever is under the pointer (a gpui
//! list, a tool's rows, a popup, the preview) glides without knowing; a
//! delta that is smooth already (a touchpad's pixels, or lines short of one)
//! goes through as it came, only multiplied by the sensitivity. Frames are
//! asked for only while a glide runs.
//!
//! A view that reads the wheel itself says so while it paints (`raw`): the
//! editor, which glides its own scroll position to an exact, clamped target
//! (`editor/wheel.rs`), and a terminal whose program takes the wheel as
//! notches. In the `tui` skin nothing glides: its views move by whole cells.
//!
//! Ctrl with the wheel (Cmd on macOS) is a zoom, not a scroll, heard before
//! anything else (`zoom.rs`): it goes to the zoom target under the pointer
//! that a view named while it painted (`zoom_target`), with Alt too to the
//! window's zoom.

use crate::settings::AppSettings;
use crate::skin::Skin;
use crate::smooth_scroll::{self, Glide, REST_LINES};
use gpui::{
    canvas, point, prelude::*, px, App, DispatchPhase, Global, Hitbox, IntoElement, Modifiers,
    PlatformInput, ScrollDelta, ScrollEvent, TouchPhase, Window, WindowId,
};
use std::collections::HashMap;
use std::time::Instant;

/// What the settings say of the wheel, read at each event (so a change in
/// the settings file holds from the next notch).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelSettings {
    /// `smoothScrolling`, and not the `tui` skin.
    pub smooth: bool,
    /// `weep.smoothScrolling.duration`, in seconds.
    pub duration: f32,
    /// `scrollSensitivity`.
    pub sensitivity: f32,
}

impl WheelSettings {
    pub fn read(cx: &App) -> WheelSettings {
        let settings = &cx.global::<AppSettings>().settings;
        WheelSettings {
            smooth: settings.smooth_scrolling() && Skin::current(cx) != Skin::Tui,
            duration: smooth_scroll::duration_secs(settings.weep_smooth_scrolling_duration()),
            sensitivity: settings.scroll_sensitivity(),
        }
    }
}

/// A window's wheel: the lines still to hand on, and who reads it raw.
struct Wheel {
    x: Glide,
    y: Glide,
    modifiers: Modifiers,
    last: Instant,
    /// A frame's callback is waiting to hand on the next part.
    running: bool,
    /// The event being dispatched is the listener's own.
    emitting: bool,
    /// This frame's hitboxes of views that read the wheel themselves.
    raw: Vec<Hitbox>,
    /// This frame's zoom targets, in paint order (the last on top).
    zoom: Vec<(Hitbox, crate::zoom::Target)>,
    /// A zoom's lines short of a whole step (`zoom::steps`).
    zoom_kept: f32,
}

#[derive(Default)]
struct Wheels(HashMap<WindowId, Wheel>);

impl Global for Wheels {}

fn wheel<'a>(window: &Window, cx: &'a mut App) -> &'a mut Wheel {
    let id = window.window_handle().window_id();
    cx.default_global::<Wheels>()
        .0
        .entry(id)
        .or_insert_with(|| Wheel {
            x: Glide::at(0.),
            y: Glide::at(0.),
            modifiers: Modifiers::default(),
            last: Instant::now(),
            running: false,
            emitting: false,
            raw: Vec::new(),
            zoom: Vec::new(),
            zoom_kept: 0.,
        })
}

/// The window's wheel listener, as the first child of its root: painted
/// before everything else, it hears a wheel event first.
pub fn listener() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, window, cx| {
            let state = wheel(window, cx);
            state.raw.clear();
            state.zoom.clear();
            window.on_mouse_event(|event: &ScrollEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    hear(event, window, cx);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// Whether a scroll in lines can only be a wheel's: gpui gives a touchpad's
/// in pixels on Wayland and macOS, in lines on X11, and Windows sends both
/// kinds as lines.
pub fn lines_are_wheels() -> bool {
    if cfg!(target_os = "macos") {
        return true;
    }
    if cfg!(target_os = "linux") {
        static WAYLAND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        // gpui's own choice of Wayland over X11.
        return *WAYLAND
            .get_or_init(|| std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()));
    }
    false
}

/// Called while painting by a view that reads the wheel itself: an event
/// over `hitbox` reaches it as it came.
pub fn raw(hitbox: &Hitbox, window: &Window, cx: &mut App) {
    wheel(window, cx).raw.push(hitbox.clone());
}

/// Called while painting by a view whose text zooms (`zoom.rs`): Ctrl with
/// the wheel over `hitbox` changes `target`.
pub fn zoom_target(hitbox: &Hitbox, target: crate::zoom::Target, window: &Window, cx: &mut App) {
    wheel(window, cx).zoom.push((hitbox.clone(), target));
}

/// A zoom gesture: taken from everything under the pointer when it has a
/// target, else left to them.
fn hear_zoom(event: &ScrollEvent, window: &mut Window, cx: &mut App) -> bool {
    use crate::zoom::{self, Gesture};
    let Some(gesture) = zoom::gesture(&event.modifiers, cfg!(target_os = "macos")) else {
        return false;
    };
    if !zoom::enabled(cx) {
        return false;
    }
    let state = wheel(window, cx);
    let target = match gesture {
        Gesture::Window => Some(zoom::Target::window()),
        Gesture::Here => state
            .zoom
            .iter()
            .rev()
            .find(|(h, _)| h.should_handle_scroll(window))
            .map(|(_, t)| t.clone()),
    };
    let Some(target) = target else {
        return false;
    };
    cx.stop_propagation();
    let state = wheel(window, cx);
    let (steps, kept) = zoom::steps(state.zoom_kept, zoom::notches(&event.delta));
    state.zoom_kept = kept;
    if steps != 0 {
        zoom::apply(&target, steps, window, cx);
    }
    true
}

fn hear(event: &ScrollEvent, window: &mut Window, cx: &mut App) {
    let settings = WheelSettings::read(cx);
    if wheel(window, cx).emitting || hear_zoom(event, window, cx) {
        return;
    }
    let state = wheel(window, cx);
    if state.raw.iter().any(|h| h.should_handle_scroll(window)) {
        return;
    }
    let s = settings.sensitivity;
    match event.delta {
        ScrollDelta::Lines(lines)
            if settings.smooth && smooth_scroll::stepped(lines.x, lines.y, lines_are_wheels()) =>
        {
            cx.stop_propagation();
            let state = wheel(window, cx);
            // What is still on its way counts from here; the notch joins it.
            state.x.rebase();
            state.y.rebase();
            state.x.push(lines.x * s, f32::NEG_INFINITY, f32::INFINITY);
            state.y.push(lines.y * s, f32::NEG_INFINITY, f32::INFINITY);
            state.modifiers = event.modifiers;
            if !state.running {
                state.running = true;
                state.last = Instant::now();
                window.on_next_frame(tick);
            }
        }
        _ if s != 1. => {
            // Smooth already: only the sensitivity's multiple of it.
            cx.stop_propagation();
            let scaled = ScrollEvent {
                delta: match event.delta {
                    ScrollDelta::Lines(l) => ScrollDelta::Lines(point(l.x * s, l.y * s)),
                    ScrollDelta::Pixels(p) => ScrollDelta::Pixels(point(p.x * s, p.y * s)),
                },
                ..event.clone()
            };
            window.defer(cx, move |window, cx| emit(scaled, window, cx));
        }
        _ => {}
    }
}

/// A frame of a glide: the part of the way gone since the last one, as a
/// wheel event of its own at the pointer.
fn tick(window: &mut Window, cx: &mut App) {
    let settings = WheelSettings::read(cx);
    let state = wheel(window, cx);
    let now = Instant::now();
    let dt = now.saturating_duration_since(state.last).as_secs_f32();
    state.last = now;
    state.x.rebase();
    state.y.rebase();
    let (dx, dy) = if settings.smooth {
        (
            state.x.step(dt, settings.duration, REST_LINES),
            state.y.step(dt, settings.duration, REST_LINES),
        )
    } else {
        // Turned off mid-flight: the rest at once.
        let rest = (state.x.target(), state.y.target());
        state.x = Glide::at(0.);
        state.y = Glide::at(0.);
        rest
    };
    let moving = state.x.moving() || state.y.moving();
    state.running = moving;
    let modifiers = state.modifiers;
    if dx != 0. || dy != 0. {
        let event = ScrollEvent {
            position: window.mouse_position(),
            delta: ScrollDelta::Lines(point(dx, dy)),
            modifiers,
            touch_phase: TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        };
        emit(event, window, cx);
    }
    if moving {
        window.on_next_frame(tick);
    }
}

fn emit(event: ScrollEvent, window: &mut Window, cx: &mut App) {
    wheel(window, cx).emitting = true;
    window.dispatch_event(PlatformInput::Scroll(event), cx);
    wheel(window, cx).emitting = false;
}

/// A wheel event's delta in pixels for a view that reads the wheel itself,
/// by its own line height and the sensitivity.
pub fn pixels(
    event: &ScrollEvent,
    line_height: gpui::Pixels,
    cx: &App,
) -> gpui::Point<gpui::Pixels> {
    let s = WheelSettings::read(cx).sensitivity;
    let d = event.delta.pixel_delta(line_height);
    point(px(f32::from(d.x) * s), px(f32::from(d.y) * s))
}
