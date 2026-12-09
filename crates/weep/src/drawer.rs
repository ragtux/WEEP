//! The panels' drawer: a panel opened or closed slides to its size instead
//! of taking it in one frame (Fleet's `animationEnabled`, on by default).
//! Plain functions and a small state, tested here; the workspace asks each
//! panel's drawer once a frame how much of the panel shows.
//!
//! The time and the curve are estimates (`docs/fleet-probe.md`, "The
//! panels' drawer"): Fleet's own were not measured.

use std::time::Instant;

/// A whole slide, shut to open or back, in milliseconds (estimate).
pub const DURATION_MS: f32 = 180.;

/// Ease-out cubic: fast at first, settling into the end. `t` is the share
/// of the time gone, taken into 0..=1.
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    1. - (1. - t).powi(3)
}

/// The time a slide from `from` to `to` (shares of the panel's size) takes:
/// its share of a whole slide's, so one turned round half-way is back in
/// half the time.
pub fn duration_ms(from: f32, to: f32) -> f32 {
    DURATION_MS * (to - from).abs().min(1.)
}

/// The share showing `elapsed_ms` into a slide from `from` to `to`.
#[cfg(test)]
pub fn share_at(from: f32, to: f32, elapsed_ms: f32) -> f32 {
    share_in(from, to, elapsed_ms, DURATION_MS)
}

/// The same for a drawer whose whole slide takes `whole_ms`.
pub fn share_in(from: f32, to: f32, elapsed_ms: f32, whole_ms: f32) -> f32 {
    let whole = duration_ms(from, to) * whole_ms / DURATION_MS;
    if whole <= 0. || elapsed_ms >= whole {
        return to;
    }
    from + (to - from) * ease_out(elapsed_ms.max(0.) / whole)
}

#[derive(Clone, Copy, Debug)]
struct Slide {
    from: f32,
    to: f32,
    started: Instant,
}

/// One panel's drawer: the share of the panel showing, 0 shut to 1 open.
#[derive(Clone, Copy, Debug)]
pub struct Drawer {
    open: bool,
    slide: Option<Slide>,
    /// A whole slide's time in milliseconds.
    whole_ms: f32,
}

impl Drawer {
    /// A drawer at rest, as a window starts with its panels.
    pub fn settled(open: bool) -> Drawer {
        Drawer::settled_in(open, DURATION_MS)
    }

    /// A drawer at rest whose whole slide takes `whole_ms`.
    pub fn settled_in(open: bool, whole_ms: f32) -> Drawer {
        Drawer {
            open,
            slide: None,
            whole_ms,
        }
    }

    /// Follows the panel's `open` and says what share of it shows at `now`.
    /// A change starts a slide from the share showing then, so a slide
    /// turned round goes on from where it was; with `animate` off the
    /// drawer is at rest at once.
    pub fn follow(&mut self, open: bool, animate: bool, now: Instant) -> f32 {
        let shown = self.share(now);
        if !animate {
            *self = Drawer::settled_in(open, self.whole_ms);
            return self.share(now);
        }
        if open != self.open {
            let to = if open { 1. } else { 0. };
            self.open = open;
            self.slide = (shown != to).then_some(Slide {
                from: shown,
                to,
                started: now,
            });
        } else if self.slide.is_some_and(|s| shown == s.to) {
            self.slide = None;
        }
        self.share(now)
    }

    /// A slide is under way: the window is to be drawn again.
    pub fn sliding(&self) -> bool {
        self.slide.is_some()
    }

    fn share(&self, now: Instant) -> f32 {
        match self.slide {
            Some(s) => {
                let elapsed = now.saturating_duration_since(s.started);
                share_in(s.from, s.to, elapsed.as_secs_f32() * 1000., self.whole_ms)
            }
            None if self.open => 1.,
            None => 0.,
        }
    }
}

#[cfg(test)]
mod span_tests {
    use super::*;

    #[test]
    fn a_shorter_drawer_is_there_sooner() {
        assert_eq!(share_in(0., 1., 100., 100.), 1.);
        assert_eq!(
            share_in(0., 1., 50., 100.),
            share_at(0., 1., DURATION_MS / 2.)
        );
        let mut d = Drawer::settled_in(false, 100.);
        let t0 = Instant::now();
        assert_eq!(d.follow(true, true, t0), 0.);
        let later = t0 + std::time::Duration::from_millis(101);
        assert_eq!(d.follow(true, true, later), 1.);
        assert!(!d.sliding());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// `ms` after `start`.
    fn after(start: Instant, ms: f32) -> Instant {
        start + Duration::from_secs_f32(ms.max(0.) / 1000.)
    }

    #[test]
    fn the_curve_starts_fast_and_ends_at_rest() {
        assert_eq!(ease_out(0.), 0.);
        assert_eq!(ease_out(1.), 1.);
        assert_eq!(ease_out(-1.), 0.);
        assert_eq!(ease_out(2.), 1.);
        // More than half the way in half the time, and never back.
        assert!(ease_out(0.5) > 0.8);
        let mut last = 0.;
        for i in 0..=100 {
            let v = ease_out(i as f32 / 100.);
            assert!(v >= last);
            last = v;
        }
        // The last tenth of the time moves less than the first.
        assert!(1. - ease_out(0.9) < ease_out(0.1));
    }

    #[test]
    fn a_slide_takes_its_share_of_the_whole_time() {
        assert_eq!(duration_ms(0., 1.), DURATION_MS);
        assert_eq!(duration_ms(1., 0.), DURATION_MS);
        assert_eq!(duration_ms(0.5, 0.), DURATION_MS / 2.);
        assert_eq!(duration_ms(1., 1.), 0.);
    }

    #[test]
    fn the_share_goes_from_one_end_to_the_other() {
        assert_eq!(share_at(0., 1., 0.), 0.);
        assert_eq!(share_at(0., 1., DURATION_MS), 1.);
        assert_eq!(share_at(0., 1., DURATION_MS * 3.), 1.);
        assert_eq!(share_at(1., 0., DURATION_MS), 0.);
        assert_eq!(share_at(1., 1., 0.), 1.);
        let mid = share_at(0., 1., DURATION_MS / 2.);
        assert!(mid > 0.8 && mid < 1.);
        // Closing mirrors opening.
        let back = share_at(1., 0., DURATION_MS / 2.);
        assert!((back - (1. - mid)).abs() < 1e-6);
    }

    #[test]
    fn a_drawer_slides_open_and_comes_to_rest() {
        let t0 = Instant::now();
        let mut d = Drawer::settled(false);
        assert_eq!(d.follow(false, true, t0), 0.);
        assert!(!d.sliding());
        assert_eq!(d.follow(true, true, t0), 0.);
        assert!(d.sliding());
        let mid = d.follow(true, true, after(t0, DURATION_MS / 2.));
        assert!(mid > 0. && mid < 1.);
        assert!(d.sliding());
        assert_eq!(d.follow(true, true, after(t0, DURATION_MS + 1.)), 1.);
        assert!(!d.sliding());
    }

    #[test]
    fn a_slide_turned_round_goes_on_from_where_it_was() {
        let t0 = Instant::now();
        let mut d = Drawer::settled(false);
        d.follow(true, true, t0);
        let t1 = after(t0, 40.);
        let before = d.follow(true, true, t1);
        // Closed again at the same moment: no jump.
        let turned = d.follow(false, true, t1);
        assert_eq!(turned, before);
        assert!(d.sliding());
        let later = d.follow(false, true, after(t1, 20.));
        assert!(later < before && later > 0.);
        // Back shut within its share of the whole time.
        let t2 = after(t1, duration_ms(before, 0.) + 1.);
        assert_eq!(d.follow(false, true, t2), 0.);
        assert!(!d.sliding());
    }

    #[test]
    fn without_animation_a_drawer_is_at_rest_at_once() {
        let t0 = Instant::now();
        let mut d = Drawer::settled(false);
        assert_eq!(d.follow(true, false, t0), 1.);
        assert!(!d.sliding());
        // Turned off in the middle of a slide: the slide ends there.
        d.follow(false, true, t0);
        assert!(d.sliding());
        assert_eq!(d.follow(false, false, after(t0, 10.)), 0.);
        assert!(!d.sliding());
    }
}
