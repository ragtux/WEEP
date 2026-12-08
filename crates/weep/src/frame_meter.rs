//! The frame rate counter: `weep.showFrameRate` (on by default while WEEP
//! is in alpha: the owner, 2026-12-08) and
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
//! - the graph: `fps` four times a second over the last half minute, the
//!   newest at the right, each bar as tall as its share of the best rate
//!   seen in the window (taken for the display's) and in the colour of its
//!   [`Level`]: keeping up, slow, lagging. The `fps` number has the colour
//!   of the newest. A time with no frame at all (a stall, a hidden window)
//!   is filled with the rate read after it.
//!
//! Time spent before a frame starts (an event handler busy on the main
//! thread) is in no frame's time: it shows as a low `fps` beside short
//! frames.
//!
//! Off, the cost is one settings lookup a frame. The counting itself
//! ([`Frames`], [`History`]) is plain and tested.

use crate::settings::AppSettings;
use crate::skin::{Cell, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    canvas, deferred, div, point, prelude::*, px, size, AnyElement, AnyWindowHandle, App, Bounds,
    Global, Window, WindowId,
};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// The span `fps` counts over and `max` looks back.
const SPAN: Duration = Duration::from_secs(1);

/// The graph: a sample of `fps` this often, this many kept (half a minute).
const SAMPLE_EVERY: Duration = Duration::from_millis(250);
const SAMPLES: usize = 120;

/// A rate from this share of the best one seen keeps up; from this share
/// it is slow, under it lagging. WEEP's own choice.
const KEEPS_UP: f32 = 0.9;
const SLOW: f32 = 0.5;

/// The graph's height in the Fleet skin, at zoom 1 (WEEP's own).
const GRAPH_HEIGHT: f32 = 28.;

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
    /// `"fps  60"` and `"  frame    4.2 ms  max    9.8 ms"`: each value
    /// after its name, every number in a field of its own width, so the
    /// text stands still in a fixed-width face. The rate apart, for its
    /// colour.
    pub fn text(&self) -> (String, String) {
        let ms = |d: Option<Duration>| match d {
            Some(d) => format!("{:>6.1}", d.as_secs_f64() * 1000.),
            None => format!("{:>6}", "-"),
        };
        (
            format!("fps {:>3}", self.fps),
            format!("  frame {} ms  max {} ms", ms(self.last), ms(self.worst)),
        )
    }
}

/// How a rate stands to the best one seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    KeepsUp,
    Slow,
    Lagging,
}

/// The level of `fps` when `peak` is the best rate seen.
pub fn level(fps: usize, peak: usize) -> Level {
    let share = fps as f32 / peak.max(1) as f32;
    if share >= KEEPS_UP {
        Level::KeepsUp
    } else if share >= SLOW {
        Level::Slow
    } else {
        Level::Lagging
    }
}

/// The graph's samples: `fps` every [`SAMPLE_EVERY`], the last [`SAMPLES`].
#[derive(Default)]
pub struct History {
    samples: VecDeque<usize>,
    /// When the next sample is due; none before the first frame.
    due: Option<Instant>,
    /// The best rate seen: the display's, once WEEP has kept up a second.
    peak: usize,
}

impl History {
    /// A frame begun at `now` reads `fps`. The first second gives no
    /// sample (its count is still filling); a time without frames is
    /// filled with this reading, a sample for each one missed.
    pub fn sample(&mut self, now: Instant, fps: usize) {
        let Some(due) = self.due else {
            self.due = Some(now + SPAN);
            return;
        };
        if now < due {
            return;
        }
        self.peak = self.peak.max(fps);
        let late = now.saturating_duration_since(due).as_millis() / SAMPLE_EVERY.as_millis();
        let n = (late as usize + 1).min(SAMPLES);
        for _ in 0..n {
            if self.samples.len() == SAMPLES {
                self.samples.pop_front();
            }
            self.samples.push_back(fps);
        }
        let next = due + SAMPLE_EVERY * n as u32;
        self.due = Some(if next > now { next } else { now + SAMPLE_EVERY });
    }

    /// The newest `n` samples at most, oldest first: each one's share of
    /// the best rate and its level.
    pub fn bars(&self, n: usize) -> Vec<(f32, Level)> {
        let skip = self.samples.len().saturating_sub(n);
        self.samples
            .iter()
            .skip(skip)
            .map(|fps| {
                let share = *fps as f32 / self.peak.max(1) as f32;
                (share.min(1.), level(*fps, self.peak))
            })
            .collect()
    }

    /// The newest sample's level; keeping up before there is one.
    pub fn level(&self) -> Level {
        self.bars(1).first().map_or(Level::KeepsUp, |(_, l)| *l)
    }
}

/// The graph on a row of `cols` cells: a block per sample, as tall as its
/// share in eighths (the lowest block for none), blank cells before the
/// first; runs of one level together, for their colour.
pub fn spark(bars: &[(f32, Level)], cols: usize) -> Vec<(Level, String)> {
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let bars = &bars[bars.len().saturating_sub(cols)..];
    let mut out: Vec<(Level, String)> = Vec::new();
    let blank = cols - bars.len();
    if blank > 0 {
        out.push((Level::KeepsUp, " ".repeat(blank)));
    }
    for (share, level) in bars {
        let block = BLOCKS[((share * 8.).ceil() as usize).clamp(1, 8) - 1];
        match out.last_mut() {
            Some((l, run)) if l == level && !run.starts_with(' ') => run.push(block),
            _ => out.push((*level, block.to_string())),
        }
    }
    out
}

/// One window's counter.
#[derive(Default)]
struct Meter {
    frames: Frames,
    history: History,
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
    let reading = meter.frames.reading(now);
    meter.history.sample(now, reading.fps);
    let (rate, times) = reading.text();
    let bars = meter.history.bars(SAMPLES);
    let now_level = meter.history.level();

    // Painted with the frame; what it defers runs once gpui has presented.
    let mark = canvas(
        |_, _, _| (),
        move |_, _, _, cx| cx.defer(move |cx| finish(handle, cx)),
    )
    .absolute()
    .size_0();
    let theme = cx.global::<Theme>();
    let (good, slow, bad) = (
        theme.git_added_text,
        theme.problem_warning_underline,
        theme.problem_error_underline,
    );
    let color = move |level: Level| match level {
        Level::KeepsUp => good,
        Level::Slow => slow,
        Level::Lagging => bad,
    };
    let face = div()
        .absolute()
        .flex()
        .flex_col()
        .bg(theme.tooltip_bg)
        .text_color(theme.tooltip_text)
        .font_family(theme.mono_font.clone())
        .whitespace_nowrap();
    let text = div()
        .flex()
        .child(div().text_color(color(now_level)).child(rate.clone()))
        .child(times.clone());
    let counter = if Skin::current(cx) == Skin::Tui {
        // Two rows of cells above the status row, ending at the grid's
        // right: the graph in blocks, a cell a sample, over the text.
        let cell = Cell::current(cx);
        let inner = Cell::text_cols(&rate) + Cell::text_cols(&times);
        let cols = inner + 2;
        let viewport = window.viewport_size();
        let right = Cell::fit(viewport.width, cell.w);
        let bottom = Cell::fit(viewport.height, cell.h);
        let graph = div().flex().h(cell.rows(1)).children(
            spark(&bars, inner)
                .into_iter()
                .map(|(level, run)| div().text_color(color(level)).child(run)),
        );
        face.left(cell.cols(right.saturating_sub(cols)))
            .top(cell.rows(bottom.saturating_sub(3)))
            .w(cell.cols(cols))
            .h(cell.rows(2))
            .px(cell.cols(1))
            .text_size(px(cell.font_size))
            .line_height(cell.rows(1))
            .child(graph)
            .child(text.h(cell.rows(1)))
    } else {
        // Fleet's tooltip box, its padding from the corner over the status
        // bar; the graph over the text, as wide: a bar a sample, the
        // newest at the right.
        let m = cx.global::<Metrics>();
        let graph = canvas(
            |_, _, _| (),
            move |bounds: Bounds<gpui::Pixels>, _, window, _| {
                // Each bar from one whole device pixel to another, so they
                // lie side by side without a seam.
                let scale = window.scale_factor();
                let width = f32::from(bounds.size.width) / SAMPLES as f32;
                let edge =
                    |k: usize| bounds.origin.x + px((width * k as f32 * scale).round() / scale);
                let first = SAMPLES - bars.len();
                for (i, (share, level)) in bars.iter().enumerate() {
                    let height = (bounds.size.height * *share).max(px(1.));
                    let (left, right) = (edge(first + i), edge(first + i + 1));
                    window.paint_quad(gpui::fill(
                        Bounds::new(
                            point(left, bounds.bottom() - height),
                            size(right - left, height),
                        ),
                        color(*level),
                    ));
                }
            },
        )
        .w_full()
        .h(px(GRAPH_HEIGHT * m.zoom))
        .mb(px(m.tooltip_pad_y));
        face.right(px(m.tooltip_pad_x))
            .bottom(px(m.status_bar_height + m.tooltip_pad_x))
            .px(px(m.tooltip_pad_x))
            .py(px(m.tooltip_pad_y))
            .rounded(px(m.tooltip_radius))
            .border_1()
            .border_color(theme.tooltip_border)
            .text_size(px(m.ui_font_size))
            .line_height(px(m.tooltip_line))
            .child(graph)
            .child(text)
    };
    Some(
        deferred(counter.child(mark))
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
    fn the_text_names_its_values_and_keeps_its_width() {
        let none = Reading {
            fps: 0,
            last: None,
            worst: None,
        };
        let (rate, times) = none.text();
        assert_eq!(rate, "fps   0");
        assert_eq!(times, "  frame      - ms  max      - ms");
        let busy = Reading {
            fps: 144,
            last: Some(Duration::from_micros(4_230)),
            worst: Some(Duration::from_micros(123_460)),
        };
        assert_eq!(busy.text().0, "fps 144");
        assert_eq!(busy.text().1, "  frame    4.2 ms  max  123.5 ms");
        assert_eq!(busy.text().1.len(), times.len());
    }

    #[test]
    fn a_rate_is_measured_against_the_best_one_seen() {
        assert_eq!(level(60, 60), Level::KeepsUp);
        assert_eq!(level(54, 60), Level::KeepsUp);
        assert_eq!(level(53, 60), Level::Slow);
        assert_eq!(level(30, 60), Level::Slow);
        assert_eq!(level(29, 60), Level::Lagging);
        // The same rate on a faster display is slow.
        assert_eq!(level(60, 144), Level::Lagging);
        assert_eq!(level(0, 0), Level::Lagging);
    }

    #[test]
    fn the_graph_takes_a_sample_four_times_a_second_after_the_first() {
        let t0 = Instant::now();
        let mut history = History::default();
        assert_eq!(history.level(), Level::KeepsUp);
        // The first second's count is still filling: no sample.
        history.sample(t0, 0);
        history.sample(t0 + ms(500), 30);
        assert!(history.bars(SAMPLES).is_empty());
        history.sample(t0 + ms(1000), 60);
        history.sample(t0 + ms(1100), 20);
        assert_eq!(history.bars(SAMPLES), vec![(1., Level::KeepsUp)]);
        history.sample(t0 + ms(1250), 40);
        history.sample(t0 + ms(1500), 15);
        assert_eq!(
            history.bars(2),
            vec![(40. / 60., Level::Slow), (0.25, Level::Lagging)]
        );
        assert_eq!(history.level(), Level::Lagging);
        // A faster second later, the old bars are measured against it.
        history.sample(t0 + ms(1750), 120);
        assert_eq!(history.bars(SAMPLES)[0], (0.5, Level::Slow));
    }

    #[test]
    fn a_time_without_frames_is_filled_and_the_graph_keeps_half_a_minute() {
        let t0 = Instant::now();
        let mut history = History::default();
        history.sample(t0, 0);
        history.sample(t0 + ms(1000), 60);
        // No frame for a second: four samples were missed.
        history.sample(t0 + ms(2000), 1);
        let bars = history.bars(SAMPLES);
        assert_eq!(bars.len(), 5);
        assert!(bars[1..]
            .iter()
            .all(|bar| *bar == (1. / 60., Level::Lagging)));
        // The next one is due a quarter second on, not at once.
        history.sample(t0 + ms(2100), 60);
        assert_eq!(history.bars(SAMPLES).len(), 5);
        // An hour hidden fills the graph and no more.
        history.sample(t0 + Duration::from_secs(3600), 0);
        assert_eq!(history.bars(SAMPLES).len(), SAMPLES);
        history.sample(t0 + Duration::from_secs(3600) + ms(250), 60);
        assert_eq!(history.bars(1), vec![(1., Level::KeepsUp)]);
    }

    #[test]
    fn the_tui_graph_is_a_block_a_sample() {
        let bars = [
            (1., Level::KeepsUp),
            (0.95, Level::KeepsUp),
            (0.5, Level::Slow),
            (0., Level::Lagging),
        ];
        assert_eq!(
            spark(&bars, 6),
            vec![
                (Level::KeepsUp, "  ".to_string()),
                (Level::KeepsUp, "██".to_string()),
                (Level::Slow, "▄".to_string()),
                (Level::Lagging, "▁".to_string()),
            ]
        );
        // A narrow row shows the newest.
        assert_eq!(
            spark(&bars, 2),
            vec![
                (Level::Slow, "▄".to_string()),
                (Level::Lagging, "▁".to_string())
            ]
        );
        assert!(spark(&[], 0).is_empty());
    }
}
