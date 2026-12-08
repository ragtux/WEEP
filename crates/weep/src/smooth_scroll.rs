//! Smooth scrolling's motion (Fleet's `smoothScrolling`: "animated
//! transition of scroll on mouse wheel events"): a scroll position gliding
//! to its target on a critically damped spring. Plain numbers, no gpui,
//! tested here; `wheel.rs` and `editor/wheel.rs` feed it the wheel.
//!
//! The spring is solved in closed form, so a step of 100 ms lands where ten
//! of 10 ms do: the glide is the same at any frame rate. A notch that
//! arrives mid-flight moves the target and keeps the speed, so notches
//! turned quickly run into one motion that is never further behind than one
//! glide's time. The curve, its time and the rest thresholds are WEEP's own
//! (estimates; `docs/fleet-probe.md`, "Smooth scrolling").

/// `weep.smoothScrolling.duration`'s default: the milliseconds in which a
/// glide covers 99 % of its way (estimate).
pub const DURATION_MS: f32 = 150.;
/// The shortest and longest time the setting may ask for.
pub const DURATION_RANGE_MS: (f32, f32) = (20., 1000.);
/// A wheel event of at least this many lines is a stepped wheel's notch and
/// glides; a smaller one comes from a touchpad or a free-spinning wheel,
/// smooth already, and is applied as it is (estimate; gpui reports three
/// lines a notch on Linux, the system's count on Windows).
pub const STEP_LINES: f32 = 1.;
/// `omega * duration` for which `(1 + x) * exp(-x)` is 0.01: a glide has
/// covered 99 % of its way after its duration.
const SETTLE: f32 = 6.638;
/// Closer than this to the target, and slower than it in a sixtieth of a
/// second, a glide ends on the target: for a place in pixels, and for one
/// in lines (a twentieth of that).
pub const REST_PX: f32 = 0.25;
pub const REST_LINES: f32 = REST_PX / 20.;

/// Whether a wheel event of `lines` (either axis) is a stepped wheel's.
/// Where the platform gives a touchpad's scroll in pixels (`wheel_only`:
/// Wayland, macOS), every scroll in lines is a wheel's, a high-resolution
/// wheel's part notches too; elsewhere only a whole line or more is.
pub fn stepped(x_lines: f32, y_lines: f32, wheel_only: bool) -> bool {
    let most = x_lines.abs().max(y_lines.abs());
    if wheel_only {
        most > 0.
    } else {
        most >= STEP_LINES
    }
}

/// A duration setting in milliseconds as seconds, kept in range.
pub fn duration_secs(ms: f32) -> f32 {
    let ms = if ms.is_finite() { ms } else { DURATION_MS };
    ms.clamp(DURATION_RANGE_MS.0, DURATION_RANGE_MS.1) / 1000.
}

/// One axis of a scroll: where it is, how fast it moves and where it goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    pos: f32,
    vel: f32,
    target: f32,
}

impl Glide {
    /// At rest at `pos`.
    pub fn at(pos: f32) -> Glide {
        Glide {
            pos,
            vel: 0.,
            target: pos,
        }
    }

    pub fn pos(&self) -> f32 {
        self.pos
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    /// Still on its way.
    pub fn moving(&self) -> bool {
        self.pos != self.target
    }

    /// A notch: the target moves by `delta`, kept within `min..=max` (the
    /// content's ends); the speed stays, so the motion goes on unbroken.
    pub fn push(&mut self, delta: f32, min: f32, max: f32) {
        self.target = clamp(self.target + delta, min, max);
    }

    /// A delta that is smooth already (a touchpad's) while a glide is under
    /// way: the place and the target move by it together.
    pub fn shift(&mut self, delta: f32, min: f32, max: f32) {
        self.target = clamp(self.target + delta, min, max);
        self.pos = clamp(self.pos + delta, min, max);
    }

    /// `dt` seconds later, for a glide of `duration` seconds: the new place.
    /// Never past the target (so never past the content's ends), and
    /// exactly on it once within `rest` of it.
    pub fn step(&mut self, dt: f32, duration: f32, rest: f32) -> f32 {
        if self.pos == self.target || dt.is_nan() || dt <= 0. {
            return self.pos;
        }
        let omega = SETTLE / duration.max(0.001);
        let d = self.pos - self.target;
        // A target moved to the other side (the wheel turned back): the
        // motion away from it stops at once. One moved closer (the content's
        // end): no faster than arrives without overshoot.
        if self.vel * d > 0. {
            self.vel = 0.;
        } else if self.vel.abs() > omega * d.abs() {
            self.vel = -omega * d;
        }
        let c2 = self.vel + omega * d;
        let e = (-omega * dt).exp();
        let next = (d + c2 * dt) * e;
        self.vel = (self.vel - omega * c2 * dt) * e;
        if next * d <= 0. || (next.abs() < rest && self.vel.abs() < rest * 60.) {
            self.pos = self.target;
            self.vel = 0.;
        } else {
            self.pos = self.target + next;
        }
        self.pos
    }

    /// The place as the start of a new count (the target and the speed with
    /// it): for a glide that hands out the way it went, step by step.
    pub fn rebase(&mut self) {
        self.target -= self.pos;
        self.pos = 0.;
    }
}

fn clamp(v: f32, min: f32, max: f32) -> f32 {
    v.max(min).min(max.max(min))
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: f32 = 0.15;
    const FREE: (f32, f32) = (f32::NEG_INFINITY, f32::INFINITY);

    fn run(g: &mut Glide, dt: f32, steps: usize) -> f32 {
        for _ in 0..steps {
            g.step(dt, D, REST_PX);
        }
        g.pos()
    }

    #[test]
    fn a_glide_ends_exactly_on_its_target() {
        let mut g = Glide::at(100.);
        g.push(66., FREE.0, FREE.1);
        assert!(g.moving());
        // Most of the way after its duration, and there soon after.
        let at = run(&mut g, D / 10., 10);
        assert!((at - 166.).abs() < 66. * 0.011, "{at}");
        run(&mut g, 1. / 60., 20);
        assert_eq!(g.pos(), 166.);
        assert!(!g.moving());
        assert_eq!(g.step(1. / 60., D, REST_PX), 166.);
    }

    #[test]
    fn it_never_goes_back_nor_past_the_target() {
        let mut g = Glide::at(0.);
        g.push(-90., FREE.0, FREE.1);
        let mut last = 0.;
        for _ in 0..200 {
            let p = g.step(0.004, D, REST_PX);
            assert!(p <= last && p >= -90., "{p} after {last}");
            last = p;
        }
        assert_eq!(last, -90.);
    }

    #[test]
    fn the_frame_rate_does_not_change_the_motion() {
        for (coarse, fine) in [(0.1, 10), (0.05, 25), (1. / 30., 4)] {
            let mut a = Glide::at(0.);
            let mut b = Glide::at(0.);
            a.push(300., FREE.0, FREE.1);
            b.push(300., FREE.0, FREE.1);
            a.step(coarse, D, REST_PX);
            run(&mut b, coarse / fine as f32, fine);
            assert!((a.pos() - b.pos()).abs() < 0.01, "{} {}", a.pos(), b.pos());
        }
    }

    #[test]
    fn notches_in_flight_add_up_without_falling_behind() {
        // A notch every 30 ms, ten of them, each 66: the target is the sum,
        // and the glide is there one glide's time after the last, as after
        // a single notch.
        let mut g = Glide::at(0.);
        for notch in 0..10 {
            g.push(66., FREE.0, FREE.1);
            for _ in 0..3 {
                let before = g.pos();
                g.step(0.01, D, REST_PX);
                // It keeps moving while the wheel keeps turning: once up to
                // speed, never under half a notch's way in a notch's time.
                let speed = g.pos() - before;
                assert!(speed > 0. && (notch < 3 || speed > 11.), "{speed}");
            }
        }
        assert_eq!(g.target(), 660.);
        run(&mut g, 0.01, 15);
        assert!((g.pos() - 660.).abs() < 660. * 0.011, "{}", g.pos());
        run(&mut g, 0.01, 30);
        assert_eq!(g.pos(), 660.);
    }

    #[test]
    fn the_target_stays_within_the_contents_ends() {
        let mut g = Glide::at(950.);
        g.push(66., 0., 1000.);
        g.push(66., 0., 1000.);
        assert_eq!(g.target(), 1000.);
        let mut top = 0f32;
        for _ in 0..100 {
            top = top.max(g.step(0.008, D, REST_PX));
        }
        assert_eq!(top, 1000.);
        g.push(-5000., 0., 1000.);
        assert_eq!(g.target(), 0.);
        // No room at all: the ends win over the push.
        let mut none = Glide::at(0.);
        none.push(66., 0., -20.);
        assert_eq!(none.target(), 0.);
    }

    #[test]
    fn an_end_brought_closer_is_not_overshot() {
        // At full speed towards 600, then the content ends at 300.
        let mut g = Glide::at(0.);
        g.push(600., FREE.0, FREE.1);
        run(&mut g, 0.01, 2);
        assert!(g.pos() > 100. && g.pos() < 300., "{}", g.pos());
        g.push(0., 0., 300.);
        for _ in 0..100 {
            assert!(g.step(0.005, D, REST_PX) <= 300.);
        }
        assert_eq!(g.pos(), 300.);
    }

    #[test]
    fn a_turn_back_stops_and_returns() {
        let mut g = Glide::at(0.);
        g.push(300., FREE.0, FREE.1);
        run(&mut g, 0.01, 5);
        let turned = g.pos();
        g.push(-400., FREE.0, FREE.1);
        // Not one step further the old way.
        for _ in 0..100 {
            assert!(g.step(0.005, D, REST_PX) <= turned);
        }
        assert_eq!(g.pos(), -100.);
    }

    #[test]
    fn a_smooth_delta_moves_place_and_target_together() {
        let mut g = Glide::at(0.);
        g.push(100., 0., 500.);
        g.step(0.02, D, REST_PX);
        let (p, t) = (g.pos(), g.target());
        g.shift(7., 0., 500.);
        assert_eq!((g.pos(), g.target()), (p + 7., t + 7.));
        g.shift(1000., 0., 500.);
        assert_eq!((g.pos(), g.target()), (500., 500.));
        assert!(!g.moving());
    }

    #[test]
    fn the_way_gone_can_be_counted_from_zero() {
        // What `wheel.rs` hands on: the steps' sum is the notch.
        let mut g = Glide::at(0.);
        g.push(3., FREE.0, FREE.1);
        let mut sum = 0.;
        let mut steps = 0;
        while g.moving() {
            g.rebase();
            sum += g.step(1. / 60., D, REST_LINES);
            steps += 1;
            assert!(steps < 100);
        }
        assert!((sum - 3.0f32).abs() < 1e-4, "{sum}");
        // 150 ms at 60 frames a second, and the tail to rest.
        assert!((9..=14).contains(&steps), "{steps}");
    }

    #[test]
    fn a_step_is_a_wheels_from_one_line_on() {
        assert!(stepped(0., 3., false));
        assert!(stepped(-1., 0., false));
        assert!(!stepped(0.2, -0.9, false));
        assert!(!stepped(0., 0., false));
        // A high-resolution wheel's eighth of a notch, where lines are
        // only ever a wheel's.
        assert!(stepped(0., 0.375, true));
        assert!(!stepped(0., 0., true));
    }

    #[test]
    fn the_duration_is_kept_in_range() {
        assert_eq!(duration_secs(150.), 0.15);
        assert_eq!(duration_secs(0.), 0.02);
        assert_eq!(duration_secs(1e9), 1.);
        assert_eq!(duration_secs(f32::NAN), 0.15);
    }
}
