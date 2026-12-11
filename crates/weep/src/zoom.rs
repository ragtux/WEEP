//! Zoom by the wheel (WEEP's own, `weep.mouseWheelZoom`; Fleet 1.48 has only
//! `zoomLevel` and its `zoom-*` actions, no wheel for them): Ctrl with the
//! wheel (Cmd on macOS) zooms the text of what is under the pointer, a
//! split's editors or a terminal; with Alt too (Option) it is Fleet's own
//! `zoomLevel`, the whole window. Each change shows the indicator in the
//! window's centre: what changed and its percentage, minus and plus, and
//! "Reset all", which puts the window's zoom and every split's and
//! terminal's back to 100 %.
//!
//! What can be zoomed says so while it paints (`wheel::zoom_target`); the
//! window's wheel listener hears the gesture before any view does
//! (`wheel.rs`). The tui skin has no gesture: its text is the grid's cell.

use crate::skin::Skin;
use crate::theme::{Metrics, Theme};
use gpui::{
    deferred, div, prelude::*, px, AnyElement, App, BoxShadow, Global, Modifiers, ScrollDelta,
    SharedString, Window, WindowId,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// A split's or a terminal's own zoom: 50 % to 800 % in steps of 10 %.
pub const LOCAL_MIN: i32 = 50;
pub const LOCAL_MAX: i32 = 800;
pub const STEP: i32 = 10;

/// The pixels of a touchpad's scroll that make one step (estimate).
const PIXELS_PER_STEP: f32 = 40.;

/// The lines of a touchpad's scroll that make one step: gpui's lines a
/// notch on Linux (`SCROLL_LINES`, a notch's 3 lines in one event).
const LINES_PER_STEP: f32 = 3.;

/// How long the indicator stays after the last change, unless the pointer
/// is on it (estimate: the shortcut hint's 1.5 s).
const SHOW: Duration = Duration::from_millis(1500);

/// Which zoom a wheel event changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    /// The text under the pointer.
    Here,
    /// The window's (`zoomLevel`).
    Window,
}

/// The gesture these modifiers make: Ctrl (Cmd on macOS) alone, or with
/// Alt (Option); Shift or the other platform key makes none.
pub fn gesture(m: &Modifiers, mac: bool) -> Option<Gesture> {
    let (primary, other) = if mac {
        (m.platform, m.control)
    } else {
        (m.control, m.platform)
    };
    if !primary || other || m.shift || m.function {
        return None;
    }
    Some(if m.alt {
        Gesture::Window
    } else {
        Gesture::Here
    })
}

/// Whole steps out of a wheel's notches, the rest kept for the next event:
/// a touchpad's fractions add up. Up (a positive delta) zooms in; turning
/// back drops what was kept.
pub fn steps(kept: f32, notches: f32) -> (i32, f32) {
    let kept = if kept * notches < 0. { 0. } else { kept };
    let total = kept + notches;
    let whole = total.trunc();
    (whole as i32, total - whole)
}

/// A wheel event as notches for `steps`: an event of a line or more is a
/// wheel's notch, one step whatever lines it scrolls (3 on Linux, the
/// system's count on Windows); less is a touchpad's, by `LINES_PER_STEP`;
/// pixels by `PIXELS_PER_STEP`.
pub fn notches(delta: &ScrollDelta) -> f32 {
    match delta {
        ScrollDelta::Lines(l) if l.y.abs() >= 1. => l.y.signum(),
        ScrollDelta::Lines(l) => l.y / LINES_PER_STEP,
        ScrollDelta::Pixels(p) => f32::from(p.y) / PIXELS_PER_STEP,
    }
}

/// `zoom` moved by `steps` of `STEP` percent, within `min` and `max`
/// percent, on whole percents (so steps never drift).
pub fn stepped(zoom: f32, steps: i32, min: i32, max: i32) -> f32 {
    let percent = (zoom * 100.).round() as i32 + steps * STEP;
    percent.clamp(min, max) as f32 / 100.
}

/// `zoom` as the indicator writes it.
pub fn percent(zoom: f32) -> String {
    format!("{}%", (zoom * 100.).round() as i32)
}

/// What a zoom is of, as the indicator names it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Editor,
    Terminal,
    Window,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Editor => "Editor",
            Kind::Terminal => "Terminal",
            Kind::Window => "Window",
        }
    }
}

/// How a target's zoom is read, and set.
pub type Get = Rc<dyn Fn(&App) -> f32>;
pub type Set = Rc<dyn Fn(f32, &mut App)>;

/// Something with a zoom: how to read it and set it.
#[derive(Clone)]
pub struct Target {
    pub kind: Kind,
    pub get: Get,
    pub set: Set,
}

impl Target {
    /// The window's zoom, Fleet's `zoomLevel` (70 % to 300 %, `ZOOM_MAX`).
    pub fn window() -> Target {
        Target {
            kind: Kind::Window,
            get: Rc::new(|cx| cx.global::<crate::settings::AppSettings>().zoom()),
            set: Rc::new(crate::settings::set_zoom),
        }
    }

    fn bounds(&self) -> (i32, i32) {
        match self.kind {
            Kind::Window => (
                (weep_settings::ZOOM_MIN * 100.).round() as i32,
                (weep_settings::ZOOM_MAX * 100.).round() as i32,
            ),
            Kind::Editor | Kind::Terminal => (LOCAL_MIN, LOCAL_MAX),
        }
    }
}

/// Whether the wheel zooms: `weep.mouseWheelZoom`, and not the tui skin.
pub fn enabled(cx: &App) -> bool {
    Skin::current(cx) != Skin::Tui
        && cx
            .global::<crate::settings::AppSettings>()
            .settings
            .weep_mouse_wheel_zoom()
}

/// `target` moved by `steps`, and the indicator shown for it.
pub fn apply(target: &Target, steps: i32, window: &mut Window, cx: &mut App) {
    let (min, max) = target.bounds();
    let now = (target.get)(cx);
    let next = stepped(now, steps, min, max);
    if next != now {
        (target.set)(next, cx);
    }
    show(target.clone(), next, window, cx);
}

// ---- the indicator -----------------------------------------------------------

struct Shown {
    target: Target,
    /// The zoom it shows: kept, as the card is drawn while the workspace
    /// renders, when a split's zoom cannot be read.
    value: f32,
    /// Bumped at each change: a hide timer of an older one does nothing.
    generation: u64,
    /// The pointer is on the card: it stays.
    hovered: bool,
}

#[derive(Default)]
struct Indicators(HashMap<WindowId, Shown>);

impl Global for Indicators {}

fn show(target: Target, value: f32, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let all = cx.default_global::<Indicators>();
    let generation = all.0.get(&id).map_or(0, |s| s.generation.wrapping_add(1));
    let hovered = all.0.get(&id).is_some_and(|s| s.hovered);
    all.0.insert(
        id,
        Shown {
            target,
            value,
            generation,
            hovered,
        },
    );
    hide_later(id, generation, window, cx);
    window.refresh();
}

fn hide_later(id: WindowId, generation: u64, window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(SHOW).await;
            let _ = cx.update(|window, cx| {
                let all = cx.default_global::<Indicators>();
                if all
                    .0
                    .get(&id)
                    .is_some_and(|s| s.generation == generation && !s.hovered)
                {
                    all.0.remove(&id);
                    window.refresh();
                }
            });
        })
        .detach();
}

fn hover(hovered: bool, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let all = cx.default_global::<Indicators>();
    let Some(shown) = all.0.get_mut(&id) else {
        return;
    };
    shown.hovered = hovered;
    if !hovered {
        shown.generation = shown.generation.wrapping_add(1);
        let generation = shown.generation;
        hide_later(id, generation, window, cx);
    }
}

/// "Reset all": the window's zoom and every split's and terminal's, in
/// every window, back to 100 %. Later, as the click's own window is in the
/// middle of an update.
fn reset_all(window: &mut Window, cx: &mut App) {
    if let Some(shown) = cx
        .default_global::<Indicators>()
        .0
        .get(&window.window_handle().window_id())
    {
        // The card stays and says 100 %.
        let target = shown.target.clone();
        show(target, 1., window, cx);
    }
    cx.defer(|cx| {
        crate::settings::set_zoom(1., cx);
        crate::workspace::reset_text_zoom(cx);
    });
}

/// The indicator, centred in the window over everything, while it shows.
pub fn render(window: &Window, cx: &App) -> Option<AnyElement> {
    let id = window.window_handle().window_id();
    let shown = cx.try_global::<Indicators>()?.0.get(&id)?;
    let target = shown.target.clone();
    let theme = cx.global::<Theme>();
    let m = cx.global::<Metrics>();
    let value = shown.value;
    let (min, max) = target.bounds();
    let step_button = |id: &'static str, icon: &'static str, steps: i32, enabled: bool| {
        let target = target.clone();
        crate::toolbar::icon_button(id, icon, theme, m)
            .when(!enabled, |b| b.opacity(0.4))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                apply(&target, steps, window, cx)
            })
    };
    let card = div()
        .id("zoom-indicator")
        .occlude()
        .relative()
        .flex()
        .items_center()
        .gap(px(m.toolbar_gap))
        .p(px(m.zoom_indicator_pad))
        .pl(px(m.zoom_indicator_label_pad))
        .rounded(px(m.popup_radius))
        .bg(theme.popup_bg)
        .border_1()
        .border_color(theme.popup_border)
        .shadow(vec![BoxShadow {
            color: theme.shadow_medium,
            offset: gpui::point(px(0.), px(m.popup_shadow_offset_y)),
            blur_radius: px(m.popup_shadow_blur),
            spread_radius: px(0.),
            inset: false,
        }])
        .font_family(theme.ui_font.clone())
        .text_size(px(m.ui_font_size))
        .whitespace_nowrap()
        .on_hover(|hovered, window, cx| hover(*hovered, window, cx))
        // The wheel over the card goes on zooming what it shows.
        .child({
            let target = target.clone();
            gpui::canvas(
                |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
                move |_, hitbox, window, cx| crate::wheel::zoom_target(&hitbox, target, window, cx),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        })
        .child(
            div()
                .pr(px(m.zoom_indicator_label_pad))
                .text_color(theme.text_secondary)
                .child(target.kind.label()),
        )
        .child(step_button(
            "zoom-out",
            "weep/minus",
            -1,
            value > min as f32 / 100.,
        ))
        .child(
            div()
                .w(px(m.zoom_indicator_percent_width))
                .flex()
                .justify_center()
                .text_color(theme.text_primary)
                .child(SharedString::from(percent(value))),
        )
        .child(step_button(
            "zoom-in",
            "expui/general/add",
            1,
            value < max as f32 / 100.,
        ))
        .child(
            div()
                .w(px(1.))
                .h(px(m.toolbar_separator_height))
                .mx(px(m.toolbar_separator_margin))
                .bg(theme.separator),
        )
        .child(
            div()
                .id("zoom-reset")
                .h(px(m.toolbar_button))
                .px(px(m.zoom_indicator_label_pad))
                .flex()
                .items_center()
                .rounded(px(4. * m.zoom))
                .cursor_pointer()
                .text_color(theme.text_primary)
                .hover(|s| s.bg(theme.ghost_hovered))
                .active(|s| s.bg(theme.ghost_pressed))
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    reset_all(window, cx)
                })
                .child("Reset all"),
        );
    Some(
        deferred(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(card),
        )
        .with_priority(100)
        .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(control: bool, alt: bool, shift: bool, platform: bool) -> Modifiers {
        Modifiers {
            control,
            alt,
            shift,
            platform,
            function: false,
        }
    }

    #[test]
    fn ctrl_zooms_here_and_ctrl_alt_the_window() {
        assert_eq!(
            gesture(&mods(true, false, false, false), false),
            Some(Gesture::Here)
        );
        assert_eq!(
            gesture(&mods(true, true, false, false), false),
            Some(Gesture::Window)
        );
        assert_eq!(gesture(&mods(false, false, false, false), false), None);
        assert_eq!(gesture(&mods(false, true, false, false), false), None);
        assert_eq!(gesture(&mods(true, false, true, false), false), None);
        assert_eq!(gesture(&mods(true, false, false, true), false), None);
        // macOS: Cmd, and Cmd with Option; Ctrl is the system's.
        assert_eq!(
            gesture(&mods(false, false, false, true), true),
            Some(Gesture::Here)
        );
        assert_eq!(
            gesture(&mods(false, true, false, true), true),
            Some(Gesture::Window)
        );
        assert_eq!(gesture(&mods(true, false, false, false), true), None);
    }

    #[test]
    fn a_notch_is_a_step_and_fractions_add_up() {
        assert_eq!(steps(0., 1.), (1, 0.));
        assert_eq!(steps(0., -3.), (-3, 0.));
        let (n, kept) = steps(0., 0.4);
        assert_eq!(n, 0);
        let (n, kept) = steps(kept, 0.4);
        assert_eq!(n, 0);
        let (n, kept) = steps(kept, 0.4);
        assert_eq!(n, 1);
        assert!((kept - 0.2).abs() < 1e-5);
        // Turning back drops what was kept.
        assert_eq!(steps(0.8, -0.5), (0, -0.5));
        // A notch is one step, however many lines it scrolls.
        let lines = |y: f32| notches(&ScrollDelta::Lines(gpui::point(0., y)));
        assert_eq!(lines(3.), 1.);
        assert_eq!(lines(-3.), -1.);
        assert_eq!(lines(1.), 1.);
        assert_eq!(lines(1.5), 1.);
        assert_eq!(lines(0.75), 0.25);
        let px = notches(&ScrollDelta::Pixels(gpui::point(px(0.), px(80.))));
        assert_eq!(steps(0., px), (2, 0.));
    }

    #[test]
    fn steps_stay_on_whole_percents_within_bounds() {
        assert_eq!(stepped(1., 1, LOCAL_MIN, LOCAL_MAX), 1.1);
        assert_eq!(stepped(1.1, 2, LOCAL_MIN, LOCAL_MAX), 1.3);
        assert_eq!(stepped(0.6, -3, LOCAL_MIN, LOCAL_MAX), 0.5);
        assert_eq!(stepped(2.9, 5, LOCAL_MIN, LOCAL_MAX), 3.4);
        assert_eq!(stepped(7.9, 5, LOCAL_MIN, LOCAL_MAX), 8.);
        // Ten steps in and ten out land where they began.
        let mut z = 1.;
        for _ in 0..10 {
            z = stepped(z, 1, LOCAL_MIN, LOCAL_MAX);
        }
        for _ in 0..10 {
            z = stepped(z, -1, LOCAL_MIN, LOCAL_MAX);
        }
        assert_eq!(z, 1.);
        assert_eq!(stepped(3., 1, 70, 300), 3.);
    }

    #[test]
    fn the_percentage_is_whole() {
        assert_eq!(percent(1.), "100%");
        assert_eq!(percent(1.1), "110%");
        assert_eq!(percent(0.7000001), "70%");
    }
}
