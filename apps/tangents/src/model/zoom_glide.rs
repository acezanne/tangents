//! The horizontal zoom's glide: a wheel notch sets a *target* zoom, and the zoom shown eases to
//! it over a few frames, keeping the time under the pointer where it is.
//!
//! The ease works on the zoom's logarithm (so equal wheel steps are equal ratios), in two
//! stages: an *aim* eases to the target, and the zoom shown eases to the aim. Each gap closes
//! exponentially, with its own time constant, plus a small finishing pace ([`FINISH`], in the
//! same units, scaled with the time constant) so it arrives in finite time rather than creeping
//! up on it for ever: a gap `g` after `dt` seconds is `(g + f) · e^(−dt/τ) − f`, stopped at 0.
//! Neither stage overshoots, so the zoom shown never passes the target; every step closes part
//! of the gap, and the result does not depend on the frame rate. A new notch mid-glide only
//! moves the target: the zoom carries on from where it is, at the speed it had. One stage alone
//! moves fastest just after each notch and nearly stops before the next, so notches a few
//! frames apart read as steps; the second stage smooths that pulse into one steady sweep.
//!
//! Mouse notches ease with [`TAUS`]; precise scrolling ([`TAUS_PX`], shorter: it should follow
//! the hand closely) glides only in steps bigger than [`DIRECT_PX`] points, as a smooth-scrolling
//! wheel sends (a Logitech MX wheel in smooth mode: a few dozen points an event, events tens of
//! milliseconds apart); a trackpad's stream of small deltas is applied at once.
//!
//! The anchor: the pointer's x (in the editor block's coordinates, see `viewport`) and the
//! beat under it when the glide began; every frame scrolls so that beat is at that x again,
//! within the scroll's range (at the start or end of the arrangement the scroll stops and the
//! beat slides, as the plain zoom does).

use super::viewport::{GUTTER, MAX_PX_PER_BEAT, Viewport, floor_of};
use std::time::Instant;

/// The time constant [`FINISH`] is given for, seconds.
pub const TAU: f64 = 0.065;
/// A notch's two time constants, seconds: the aim's, the zoom shown's.
pub const TAUS: [f64; 2] = [0.045, 0.045];
/// Precise scrolling's in steps bigger than [`DIRECT_PX`], seconds.
pub const TAUS_PX: [f64; 2] = [0.035, 0.03];
/// Precise scrolling at most this many points an event zooms at once (no lag); more glides.
pub const DIRECT_PX: f32 = 6.0;
/// The finishing pace (log units, as `FINISH / TAU` per second): a single notch settles in
/// about 150 ms.
pub const FINISH: f64 = 0.0045;
/// One wheel notch (a classic mouse's line): this zoom ratio.
pub const NOTCH: f64 = 1.03;
/// A pixel of precise scrolling (trackpads, smooth-scrolling mice): this much log zoom.
pub const PER_PIXEL: f64 = 0.0022;
/// Lines arrive from the editors as this many points each (see `ui::canvas`'s wheel).
pub const LINE_PX: f32 = 16.0;

/// The log zoom change of a zoom wheel's vertical delta `dy` (the editors' convention: down is
/// positive, a line is [`LINE_PX`]): up zooms in. Lines step by [`NOTCH`]; pixels are mapped
/// continuously.
pub fn wheel_ln(dy: f32, lines: bool) -> f64 {
    if lines { -f64::from(dy / LINE_PX) * NOTCH.ln() } else { -f64::from(dy) * PER_PIXEL }
}

/// What is left of a log gap `gap` after `dt` seconds of an ease with time constant `tau`
/// (0 once there).
pub fn rest(gap: f64, dt: f64, tau: f64) -> f64 {
    let tau = tau.max(1e-3);
    let finish = FINISH * tau / TAU;
    let left = ((gap.abs() + finish) * (-dt.max(0.0) / tau).exp() - finish).max(0.0);
    left.copysign(gap)
}

/// `ppb` within the zoom's limits, `floor` the widest zoom out (see `viewport::floor`).
pub fn limit(ppb: f64, floor: f32) -> f32 {
    (ppb as f32).clamp(floor, MAX_PX_PER_BEAT)
}

/// A glide in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    /// The zoom it goes to (points per beat).
    pub target: f32,
    /// The anchor's x, in the block's coordinates.
    pub x: f32,
    /// The beat kept under it.
    pub beat: f64,
    /// When it last moved.
    pub last: Instant,
    /// The first stage, easing to the target: the zoom shown eases to it (points per beat).
    pub aim: f32,
    /// Its time constants: [`TAUS`] or [`TAUS_PX`].
    pub taus: [f64; 2],
}

impl Glide {
    /// A glide from `vp` to `target` about `x` (the beat now under `x` stays there).
    pub fn new(vp: Viewport, target: f32, x: f32, now: Instant) -> Glide {
        let x = x.max(GUTTER);
        Glide { target, x, beat: beat_at(vp, x), last: now, aim: vp.px_per_beat, taus: TAUS }
    }

    /// A glide from `from` to `to` (zoom and scroll), about the one point both views put in
    /// the same place, so it reads as one smooth zoom; `None` if the zooms are within a percent
    /// of each other (nothing to glide: set `to` at once).
    pub fn towards(from: Viewport, to: Viewport, now: Instant) -> Option<Glide> {
        let (p0, p1) = (f64::from(from.px_per_beat), f64::from(to.px_per_beat));
        if (p0 / p1).ln().abs() < 0.01 {
            return None;
        }
        let beat = (f64::from(from.scroll_x) - f64::from(to.scroll_x)) / (p0 - p1);
        let x = (beat * p1 - f64::from(to.scroll_x)) as f32 + GUTTER;
        Some(Glide { target: to.px_per_beat, x, beat, last: now, aim: from.px_per_beat, taus: TAUS })
    }

    /// The view at zoom `ppb` with the anchor's beat at the anchor's x (within the scroll range).
    pub fn at(&self, ppb: f32, total_ticks: i64, avail: f32) -> Viewport {
        let scroll = self.beat * f64::from(ppb) - f64::from(self.x - GUTTER);
        Viewport { px_per_beat: ppb, scroll_x: scroll as f32 }.clamped(total_ticks, avail)
    }

    /// One frame `dt` seconds on from `vp`: the new view, the new aim, and whether it has
    /// arrived.
    pub fn advance(&self, vp: Viewport, dt: f64, total_ticks: i64, avail: f32) -> (Viewport, f32, bool) {
        // The widest zoom out may have changed under way (bars removed): it ends there.
        let floor = floor_of(total_ticks, avail);
        let (target, aim) = (self.target.max(floor), self.aim.max(floor));
        let ease = |from: f32, to: f32, tau: f64| {
            let left = rest(f64::from(to).ln() - f64::from(from).ln(), dt, tau);
            if left == 0.0 { to } else { limit(f64::from(to) * (-left).exp(), floor) }
        };
        let aim = ease(aim, target, self.taus[0]);
        let ppb = ease(vp.px_per_beat, aim, self.taus[1]);
        let done = aim == target && ppb == target;
        (self.at(ppb, total_ticks, avail), aim, done)
    }
}

/// The beat (unclamped, fractional) at `x` in the block in `vp`.
pub fn beat_at(vp: Viewport, x: f32) -> f64 {
    (f64::from(x - GUTTER) + f64::from(vp.scroll_x)) / f64::from(vp.px_per_beat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::viewport::MIN_PX_PER_BEAT;

    const TOTAL: i64 = 64 * 960; // sixteen 4/4 bars
    const AVAIL: f32 = 1200.0;

    fn vp() -> Viewport {
        Viewport { px_per_beat: 128.0, scroll_x: 900.0 }.clamped(TOTAL, AVAIL)
    }

    /// Frames of `dt` until it arrives: every view on the way, and the frames taken.
    fn run(g: &Glide, mut v: Viewport, dt: f64) -> (Vec<Viewport>, usize) {
        let mut g = *g;
        let mut out = vec![v];
        for n in 1..400 {
            let (next, aim, done) = g.advance(v, dt, TOTAL, AVAIL);
            (v, g.aim) = (next, aim);
            out.push(v);
            if done {
                return (out, n);
            }
        }
        panic!("never arrived");
    }

    #[test]
    fn lines_step_by_equal_ratios_and_pixels_map_continuously() {
        let one = wheel_ln(-LINE_PX, true);
        assert!((one.exp() - NOTCH).abs() < 1e-9, "a notch up: the notch's ratio in");
        assert!((wheel_ln(-3.0 * LINE_PX, true) - 3.0 * one).abs() < 1e-12, "three notches: its cube");
        assert!((wheel_ln(LINE_PX, true) + one).abs() < 1e-12, "down: as far out");
        // Pixels: proportional, so many small deltas make the same zoom as one big one.
        assert!((wheel_ln(-40.0, false) - 10.0 * wheel_ln(-4.0, false)).abs() < 1e-12);
        assert!(wheel_ln(-1.0, false) > 0.0 && wheel_ln(-1.0, false) < one, "a pixel: finer than a notch");
    }

    #[test]
    fn the_glide_approaches_monotonically_and_settles_exactly() {
        for dt in [1.0 / 120.0, 1.0 / 60.0, 1.0 / 30.0] {
            for k in [1.0, -1.0, 6.0, -6.0] {
                let from = vp();
                let target = limit(f64::from(from.px_per_beat) * NOTCH.powf(k), MIN_PX_PER_BEAT);
                let g = Glide::new(from, target, 700.0, Instant::now());
                let (views, n) = run(&g, from, dt);
                let gaps: Vec<f64> = views.iter().map(|v| (f64::from(target) - f64::from(v.px_per_beat)).abs()).collect();
                assert!(gaps.windows(2).all(|w| w[1] < w[0] || w[1] == 0.0), "closes on every frame, never overshoots");
                assert_eq!(views.last().unwrap().px_per_beat, target, "lands exactly on the target");
                let t = n as f64 * dt;
                if k.abs() == 1.0 {
                    assert!((0.12..=0.3).contains(&t), "a notch settles in about 200 ms (took {t:.3} s at {dt:.4})");
                }
            }
        }
    }

    #[test]
    fn the_time_under_the_pointer_stays_under_it_every_frame() {
        let from = vp();
        for x in [GUTTER + 10.0, 500.0, 1000.0] {
            let beat = beat_at(from, x);
            let g = Glide::new(from, limit(f64::from(from.px_per_beat) * NOTCH.powi(8), MIN_PX_PER_BEAT), x, Instant::now());
            let (views, _) = run(&g, from, 1.0 / 60.0);
            for v in &views[1..] {
                let px = (beat * f64::from(v.px_per_beat) - f64::from(v.scroll_x)) as f32 + GUTTER;
                assert!((px - x).abs() < 0.05, "the beat stays under the pointer: {px} vs {x}");
            }
        }
    }

    #[test]
    fn retargeting_mid_glide_carries_on_from_where_it_is() {
        let from = vp();
        let g = Glide::new(from, limit(f64::from(from.px_per_beat) * NOTCH.powi(3), MIN_PX_PER_BEAT), 600.0, Instant::now());
        let (mid, aim, _) = g.advance(from, 0.03, TOTAL, AVAIL);
        // Another notch: the target moves, the zoom shown does not jump.
        let g2 = Glide { target: limit(f64::from(g.target) * NOTCH, MIN_PX_PER_BEAT), aim, ..g };
        let (next, _, _) = g2.advance(mid, 1.0 / 120.0, TOTAL, AVAIL);
        let step = (next.px_per_beat / mid.px_per_beat).ln();
        assert!(step > 0.0 && step < 0.02, "a small further step, no restart: {step}");
    }

    #[test]
    fn a_glide_between_two_views_starts_and_ends_on_them() {
        let from = vp();
        let to = Viewport { px_per_beat: 52.0, scroll_x: 0.0 };
        let g = Glide::towards(from, to, Instant::now()).unwrap();
        assert!((g.at(from.px_per_beat, TOTAL, AVAIL).scroll_x - from.scroll_x).abs() < 0.01, "starts where it was");
        let (views, _) = run(&g, from, 1.0 / 60.0);
        assert_eq!(*views.last().unwrap(), to.clamped(TOTAL, AVAIL));
        assert!(Glide::towards(from, Viewport { scroll_x: 0.0, ..from }, Instant::now()).is_none(), "a scroll alone: no glide");
    }

    #[test]
    fn the_limits_clamp_without_bounce_and_the_scroll_stays_in_range() {
        let from = Viewport { px_per_beat: MAX_PX_PER_BEAT / 1.01, scroll_x: 0.0 };
        let g = Glide::new(from, limit(f64::from(from.px_per_beat) * NOTCH.powi(20), MIN_PX_PER_BEAT), 300.0, Instant::now());
        assert_eq!(g.target, MAX_PX_PER_BEAT);
        let (views, _) = run(&g, from, 1.0 / 60.0);
        assert!(views.iter().all(|v| v.px_per_beat <= MAX_PX_PER_BEAT && v.scroll_x >= 0.0));
        assert!(views.windows(2).all(|w| w[1].px_per_beat >= w[0].px_per_beat), "no bounce");
        // Out past the start: the scroll stops at bar 1.
        let from = Viewport { px_per_beat: 200.0, scroll_x: 30.0 };
        let g = Glide::new(from, MIN_PX_PER_BEAT, 900.0, Instant::now());
        let (views, _) = run(&g, from, 1.0 / 60.0);
        for v in &views {
            assert!(v.scroll_x >= 0.0 && v.scroll_x <= v.max_scroll(TOTAL, AVAIL) + 1e-3);
        }
        assert_eq!(views.last().unwrap().px_per_beat, MIN_PX_PER_BEAT);
    }

    /// Wheel events `ln` (log zoom each) every `every` seconds for `events` of them, frames of
    /// `dt` (as the app: each event moves the target, each frame advances): the zoom shown each
    /// frame (log) until it arrives, and the zoom all the events make at once.
    fn stream(ln: f64, every: f64, events: usize, dt: f64, taus: [f64; 2]) -> (Vec<f64>, f64) {
        let mut v = vp();
        let start = f64::from(v.px_per_beat);
        let mut g = Glide { taus, ..Glide::new(v, v.px_per_beat, 600.0, Instant::now()) };
        let (mut t, mut sent, mut shown) = (0.0, 0, vec![start.ln()]);
        for _ in 0..2000 {
            while sent < events && sent as f64 * every <= t + 1e-9 {
                g.target = limit(f64::from(g.target) * ln.exp(), MIN_PX_PER_BEAT);
                sent += 1;
            }
            let (next, aim, done) = g.advance(v, dt, TOTAL, AVAIL);
            (v, g.aim) = (next, aim);
            shown.push(f64::from(v.px_per_beat).ln());
            t += dt;
            if done && sent == events {
                return (shown, (start * (ln * events as f64).exp()).ln());
            }
        }
        panic!("never arrived");
    }

    /// Per-frame steps from 100 ms on while events still come: (smallest, largest).
    fn steps(shown: &[f64], dt: f64, until: f64) -> (f64, f64) {
        let d: Vec<f64> = shown.windows(2).map(|w| w[1] - w[0]).enumerate().filter(|(k, _)| (0.1..until).contains(&(*k as f64 * dt))).map(|(_, x)| x).collect();
        d.iter().fold((f64::MAX, 0.0_f64), |(lo, hi), x| (lo.min(*x), hi.max(*x)))
    }

    #[test]
    fn notches_a_few_frames_apart_make_one_steady_sweep() {
        let dt = 1.0 / 60.0;
        for every in [0.03, 0.04, 0.05, 0.06] {
            let (shown, want) = stream(NOTCH.ln(), every, 12, dt, TAUS);
            assert!(shown.windows(2).all(|w| w[1] >= w[0]), "monotonic ({every})");
            assert!(shown.iter().all(|z| *z <= want + 1e-6), "never past the end ({every})");
            assert!((shown.last().unwrap() - want).abs() < 1e-5, "ends where the notches at once would");
            let (lo, hi) = steps(&shown, dt, 12.0 * every);
            assert!(lo > 0.0 && hi / lo < 2.2, "near constant speed, no plateaus: notches {every} s apart, {lo:.5}…{hi:.5}");
        }
    }

    #[test]
    fn a_smooth_wheels_bursts_glide_and_end_where_they_would_at_once() {
        // 40 points every 50 ms, as a smooth-scrolling wheel turned steadily.
        let (dt, ln) = (1.0 / 60.0, wheel_ln(-40.0, false));
        let (shown, want) = stream(ln, 0.05, 10, dt, TAUS_PX);
        assert!(shown.windows(2).all(|w| w[1] >= w[0]), "monotonic");
        assert!(shown.iter().all(|z| *z <= want + 1e-6), "no overshoot");
        assert!((shown.last().unwrap() - want).abs() < 1e-5, "ends where the bursts applied at once end");
        let (lo, hi) = steps(&shown, dt, 0.5);
        assert!(hi < 0.6 * ln, "no frame takes a burst at once: {hi:.4} of {ln:.4}");
        assert!(lo > 0.0 && hi / lo < 3.0, "no frame stands still between bursts: {lo:.5}…{hi:.5}");
        // Arrived soon after the last burst.
        let after = (shown.len() - 1) as f64 * dt - 0.45;
        assert!(after < 0.25, "settles {after:.3} s after the last burst");
    }
}
