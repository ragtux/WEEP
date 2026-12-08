//! The editor's own wheel (Fleet's `smoothScrolling`): a stepped wheel's
//! notch glides the scroll position to a target kept within the text's
//! ends, landing exactly on it; a touchpad's delta moves it at once, and
//! moves a glide under way along with it. Anything else that moves the view
//! meanwhile (the caret's reveal, a jump, the scroll bar, a page key) ends
//! the glide where that put it: those stay as immediate as they were.
//! `smooth_scroll.rs` has the motion; the element asks for the next frame
//! only while a glide runs.

use super::EditorView;
use crate::smooth_scroll::{self, Glide, REST_PX};
use crate::wheel::WheelSettings;
use gpui::{px, App, Pixels, Point, ScrollDelta, ScrollWheelEvent};
use std::time::Instant;

pub(super) struct WheelGlide {
    x: Glide,
    y: Glide,
    last: Instant,
    /// Where the glide last put the view: elsewhere, something else moved it.
    shown: (Pixels, Pixels),
}

impl EditorView {
    /// A wheel event's `delta` (pixels, as the wheel gives it: positive
    /// scrolls back) onto the view, `max` being the furthest scroll down.
    pub(super) fn wheel_scroll(
        &mut self,
        event: &ScrollWheelEvent,
        delta: Point<Pixels>,
        max: Pixels,
        cx: &App,
    ) {
        let settings = WheelSettings::read(cx);
        let (min_y, max_y) = (f32::from(self.min_scroll_y()), f32::from(max));
        let here = (self.scroll_x, self.scroll_y);
        if self.wheel.as_ref().is_some_and(|w| w.shown != here) {
            self.wheel = None;
        }
        let stepped = matches!(
            event.delta,
            ScrollDelta::Lines(l)
                if smooth_scroll::stepped(l.x, l.y, crate::wheel::lines_are_wheels())
        );
        let (dx, dy) = (-f32::from(delta.x), -f32::from(delta.y));
        let wrapped = self.options.soft_wrap;
        if settings.smooth && stepped {
            let w = self.wheel.get_or_insert_with(|| WheelGlide {
                x: Glide::at(f32::from(here.0)),
                y: Glide::at(f32::from(here.1)),
                last: Instant::now(),
                shown: here,
            });
            w.y.push(dy, min_y, max_y);
            if !wrapped {
                w.x.push(dx, 0., f32::INFINITY);
            }
        } else if let Some(w) = &mut self.wheel {
            w.y.shift(dy, min_y, max_y);
            if !wrapped {
                w.x.shift(dx, 0., f32::INFINITY);
            }
            self.scroll_x = px(w.x.pos());
            self.scroll_y = px(w.y.pos());
            w.shown = (self.scroll_x, self.scroll_y);
        } else {
            self.scroll_y = (self.scroll_y - delta.y).clamp(self.min_scroll_y(), max);
            if wrapped {
                self.scroll_x = px(0.);
            } else {
                self.scroll_x = (self.scroll_x - delta.x).max(px(0.));
            }
        }
    }

    /// A frame of the glide, if one runs: the view where it is now. True
    /// while it is still on its way (the next frame is wanted).
    pub(super) fn wheel_advance(&mut self, max: Pixels, cx: &App) -> bool {
        let Some(mut w) = self.wheel.take() else {
            return false;
        };
        if w.shown != (self.scroll_x, self.scroll_y) || self.tm.cell.is_some() {
            return false;
        }
        let settings = WheelSettings::read(cx);
        let (min_y, max_y) = (f32::from(self.min_scroll_y()), f32::from(max));
        // The text may have got shorter under the glide.
        w.y.push(0., min_y, max_y);
        let now = Instant::now();
        let dt = now.saturating_duration_since(w.last).as_secs_f32();
        w.last = now;
        if settings.smooth {
            w.x.step(dt, settings.duration, REST_PX);
            w.y.step(dt, settings.duration, REST_PX);
        } else {
            // Turned off mid-flight: there at once.
            w.x = Glide::at(w.x.target());
            w.y = Glide::at(w.y.target());
        }
        self.scroll_x = px(w.x.pos());
        self.scroll_y = px(w.y.pos());
        w.shown = (self.scroll_x, self.scroll_y);
        let moving = w.x.moving() || w.y.moving();
        if moving {
            self.wheel = Some(w);
        }
        moving
    }
}
