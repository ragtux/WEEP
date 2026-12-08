//! The frame rate counter: `weep.showFrameRate` (off by default) and
//! `weep/toggle-frame-rate`, WEEP's own (`docs/weep-ids.md`; Fleet's
//! inventory has no frame rate or performance overlay).
//!
//! What it measures: the frames this window painted. gpui paints only when
//! something changed, which left a still window reading its caret's 2 fps
//! and told nothing (the owner, 2026-12-08). So while it shows, the counter
//! asks for the window's next frame in every frame: the whole window is
//! drawn again at the display's rate, and a rate below the display's is
//! WEEP not keeping up. That costs a core's work while it is on.
//!
//! - `fps`: the frames finished in the second before the frame showing it:
//!   the display's rate when WEEP keeps up, still or busy.
//! - the last frame's time, from the start of the window's render (the root
//!   view's `render`) until gpui has laid out, painted and presented it.
//! - `max`: the longest such time among the frames of the second that ended
//!   with the last frame.
//!
//! Time spent before a frame starts (an event handler busy on the main
//! thread) is in no frame's time: it shows as a low `fps` beside short
//! frames.
//!
//! Off, the cost is one settings lookup a frame. The counting itself
//! ([`Frames`]) is plain and tested.

use crate::settings::AppSettings;
use crate::skin::{Cell, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    canvas, deferred, div, prelude::*, px, AnyElement, AnyWindowHandle, App, Global, Window,
    WindowId,
};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// The span `fps` counts over and `max` looks back.
const SPAN: Duration = Duration::from_secs(1);

/// Over every popup of the window (the notifications' backdrop has 100).
const PRIORITY: usize = 1000;

/// The frames of the second that ended with the last one: when each was
/// done and how long it took.
#[derive(Default)]
pub struct Frames {
    log: VecDeque<(Instant, Duration)>,
}

/// What the counter shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub fps: usize,
    pub last: Option<Duration>,
    pub worst: Option<Duration>,
}

impl Frames {
    /// A frame begun at `start` was presented at `end`.
    pub fn painted(&mut self, start: Instant, end: Instant) {
        while self
            .log
            .front()
            .is_some_and(|(done, _)| end.saturating_duration_since(*done) > SPAN)
        {
            self.log.pop_front();
        }
        self.log
            .push_back((end, end.saturating_duration_since(start)));
    }

    /// The reading a frame begun at `now` shows.
    pub fn reading(&self, now: Instant) -> Reading {
        Reading {
            fps: self
                .log
                .iter()
                .filter(|(done, _)| now.saturating_duration_since(*done) <= SPAN)
                .count(),
            last: self.log.back().map(|(_, took)| *took),
            worst: self.log.iter().map(|(_, took)| *took).max(),
        }
    }
}

impl Reading {
    /// `" 60 fps    4.2 ms  max    9.8 ms"`: every number in a field of its
    /// own width, so the text stands still in a fixed-width face.
    pub fn text(&self) -> String {
        let ms = |d: Option<Duration>| match d {
            Some(d) => format!("{:>6.1}", d.as_secs_f64() * 1000.),
            None => format!("{:>6}", "-"),
        };
        format!(
            "{:>3} fps {} ms  max {} ms",
            self.fps,
            ms(self.last),
            ms(self.worst)
        )
    }
}

/// One window's counter.
#[derive(Default)]
struct Meter {
    frames: Frames,
    /// When the frame being drawn began.
    started: Option<Instant>,
}

#[derive(Default)]
struct Meters(HashMap<WindowId, Meter>);

impl Global for Meters {}

/// `weep/toggle-frame-rate`: flips `weep.showFrameRate` in WEEP's settings.
pub fn toggle(cx: &mut App) {
    let on = cx.global::<AppSettings>().settings.weep_show_frame_rate();
    crate::settings::set_value("weep.showFrameRate", serde_json::Value::Bool(!on), cx);
}

/// Called first in the window's render (so the view asked to draw again is
/// the window's root): notes the frame's start, asks for the next frame and
/// gives the counter to lay over the window, or nothing while the setting
/// is off.
pub fn begin(window: &Window, cx: &mut App) -> Option<AnyElement> {
    if !cx.global::<AppSettings>().settings.weep_show_frame_rate() {
        if cx.has_global::<Meters>() {
            cx.remove_global::<Meters>();
        }
        return None;
    }
    window.request_animation_frame();
    let now = Instant::now();
    let handle = window.window_handle();
    let meter = cx
        .default_global::<Meters>()
        .0
        .entry(handle.window_id())
        .or_default();
    meter.started = Some(now);
    let text = meter.frames.reading(now).text();

    // Painted with the frame; what it defers runs once gpui has presented.
    let mark = canvas(
        |_, _, _| (),
        move |_, _, _, cx| cx.defer(move |cx| finish(handle, cx)),
    )
    .absolute()
    .size_0();
    let theme = cx.global::<Theme>();
    let face = div()
        .absolute()
        .bg(theme.tooltip_bg)
        .text_color(theme.tooltip_text)
        .font_family(theme.mono_font.clone())
        .whitespace_nowrap();
    let counter = if Skin::current(cx) == Skin::Tui {
        // One row of cells above the status row, ending at the grid's right.
        let cell = Cell::current(cx);
        let cols = Cell::text_cols(&text) + 2;
        let viewport = window.viewport_size();
        let right = Cell::fit(viewport.width, cell.w);
        let bottom = Cell::fit(viewport.height, cell.h);
        face.left(cell.cols(right.saturating_sub(cols)))
            .top(cell.rows(bottom.saturating_sub(2)))
            .w(cell.cols(cols))
            .h(cell.rows(1))
            .px(cell.cols(1))
            .text_size(px(cell.font_size))
            .line_height(cell.rows(1))
    } else {
        // Fleet's tooltip box, its padding from the corner over the status bar.
        let m = cx.global::<Metrics>();
        face.right(px(m.tooltip_pad_x))
            .bottom(px(m.status_bar_height + m.tooltip_pad_x))
            .px(px(m.tooltip_pad_x))
            .py(px(m.tooltip_pad_y))
            .rounded(px(m.tooltip_radius))
            .border_1()
            .border_color(theme.tooltip_border)
            .text_size(px(m.ui_font_size))
            .line_height(px(m.tooltip_line))
    };
    Some(
        deferred(counter.child(text).child(mark))
            .with_priority(PRIORITY)
            .into_any_element(),
    )
}

/// The frame is on the screen: counted.
fn finish(handle: AnyWindowHandle, cx: &mut App) {
    let end = Instant::now();
    if !cx.has_global::<Meters>() {
        return;
    }
    let meters = &mut cx.global_mut::<Meters>().0;
    if let Some(meter) = meters.get_mut(&handle.window_id()) {
        if let Some(start) = meter.started.take() {
            meter.frames.painted(start, end);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn fps_counts_the_frames_of_the_second_before_and_a_still_window_reads_none() {
        let t0 = Instant::now();
        let mut frames = Frames::default();
        assert_eq!(
            frames.reading(t0),
            Reading {
                fps: 0,
                last: None,
                worst: None
            }
        );
        // Sixty frames 16 ms apart, each 4 ms long, one of them 30.
        for i in 0..60u64 {
            let start = t0 + ms(i * 16);
            let took = if i == 20 { 30 } else { 4 };
            frames.painted(start, start + ms(took));
        }
        let end = t0 + ms(59 * 16 + 4);
        let reading = frames.reading(end);
        assert_eq!(reading.fps, 60);
        assert_eq!(reading.last, Some(ms(4)));
        assert_eq!(reading.worst, Some(ms(30)));
        // Half a second on, half of them are older than a second.
        assert_eq!(frames.reading(end + ms(500)).fps, 32);
        // A second after the last frame: none, the times kept.
        let still = frames.reading(end + ms(1050));
        assert_eq!(still.fps, 0);
        assert_eq!(still.last, Some(ms(4)));
        assert_eq!(still.worst, Some(ms(30)));
    }

    #[test]
    fn the_longest_frame_is_of_the_second_that_ended_with_the_last_one() {
        let t0 = Instant::now();
        let mut frames = Frames::default();
        frames.painted(t0, t0 + ms(80));
        frames.painted(t0 + ms(500), t0 + ms(510));
        assert_eq!(frames.reading(t0 + ms(520)).worst, Some(ms(80)));
        // The long one ended more than a second before this frame did.
        frames.painted(t0 + ms(1200), t0 + ms(1205));
        let reading = frames.reading(t0 + ms(1210));
        assert_eq!(reading.fps, 2);
        assert_eq!(reading.worst, Some(ms(10)));
        assert_eq!(reading.last, Some(ms(5)));
    }

    #[test]
    fn the_text_keeps_its_width() {
        let none = Reading {
            fps: 0,
            last: None,
            worst: None,
        };
        assert_eq!(none.text(), "  0 fps      - ms  max      - ms");
        let busy = Reading {
            fps: 144,
            last: Some(Duration::from_micros(4_230)),
            worst: Some(Duration::from_micros(123_460)),
        };
        assert_eq!(busy.text(), "144 fps    4.2 ms  max  123.5 ms");
        assert_eq!(none.text().len(), busy.text().len());
    }
}
