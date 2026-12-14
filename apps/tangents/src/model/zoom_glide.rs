//! The horizontal zoom's glide: a wheel notch sets a *target* zoom, and the zoom shown eases to
//! it over a few frames, keeping the time under the pointer where it is.
//!
//! The ease works on the zoom's logarithm (so equal wheel steps are equal ratios). The gap to
//! the target closes exponentially, with time constant [`TAU`], plus a small finishing pace
//! ([`FINISH`], in the same units) so it reaches the target in finite time rather than
//! creeping up on it for ever: the gap `g` after `dt` seconds is
//! `(g + FINISH) · e^(−dt/TAU) − FINISH`, stopped at 0. It never overshoots, every step closes
//! part of the gap, and the result does not depend on the frame rate. A new notch mid-glide
//! only moves the target: the zoom shown carries on from where it is.
//!
//! The anchor: the pointer's x (in the editor block's coordinates, see `viewport`) and the
//! beat under it when the glide began; every frame scrolls so that beat is at that x again,
//! within the scroll's range (at the start or end of the arrangement the scroll stops and the
//! beat slides, as the plain zoom does).

use super::viewport::{GUTTER, MAX_PX_PER_BEAT, MIN_PX_PER_BEAT, Viewport};
use std::time::Instant;

/// The ease's time constant, seconds.
pub const TAU: f64 = 0.065;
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

/// What is left of a log gap `gap` after `dt` seconds of glide (0 once there).
pub fn rest(gap: f64, dt: f64) -> f64 {
    let left = ((gap.abs() + FINISH) * (-dt.max(0.0) / TAU).exp() - FINISH).max(0.0);
    left.copysign(gap)
}

/// `ppb` within the zoom's limits.
pub fn limit(ppb: f64) -> f32 {
    (ppb as f32).clamp(MIN_PX_PER_BEAT, MAX_PX_PER_BEAT)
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
}

impl Glide {
    /// A glide from `vp` to `target` about `x` (the beat now under `x` stays there).
    pub fn new(vp: Viewport, target: f32, x: f32, now: Instant) -> Glide {
        let x = x.max(GUTTER);
        Glide { target, x, beat: beat_at(vp, x), last: now }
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
        Some(Glide { target: to.px_per_beat, x, beat, last: now })
    }

    /// The view at zoom `ppb` with the anchor's beat at the anchor's x (within the scroll range).
    pub fn at(&self, ppb: f32, total_ticks: i64, avail: f32) -> Viewport {
        let scroll = self.beat * f64::from(ppb) - f64::from(self.x - GUTTER);
        Viewport { px_per_beat: ppb, scroll_x: scroll as f32 }.clamped(total_ticks, avail)
    }

    /// One frame `dt` seconds on from `vp`: the new view, and whether it has arrived.
    pub fn advance(&self, vp: Viewport, dt: f64, total_ticks: i64, avail: f32) -> (Viewport, bool) {
        let gap = f64::from(self.target).ln() - f64::from(vp.px_per_beat).ln();
        let left = rest(gap, dt);
        let ppb = if left == 0.0 { self.target } else { limit(f64::from(self.target) * (-left).exp()) };
        (self.at(ppb, total_ticks, avail), left == 0.0)
    }
}

/// The beat (unclamped, fractional) at `x` in the block in `vp`.
pub fn beat_at(vp: Viewport, x: f32) -> f64 {
    (f64::from(x - GUTTER) + f64::from(vp.scroll_x)) / f64::from(vp.px_per_beat)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOTAL: i64 = 64 * 960; // sixteen 4/4 bars
    const AVAIL: f32 = 1200.0;

    fn vp() -> Viewport {
        Viewport { px_per_beat: 128.0, scroll_x: 900.0 }.clamped(TOTAL, AVAIL)
    }

    /// Frames of `dt` until it arrives: every view on the way, and the frames taken.
    fn run(g: &Glide, mut v: Viewport, dt: f64) -> (Vec<Viewport>, usize) {
        let mut out = vec![v];
        for n in 1..400 {
            let (next, done) = g.advance(v, dt, TOTAL, AVAIL);
            v = next;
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
                let target = limit(f64::from(from.px_per_beat) * NOTCH.powf(k));
                let g = Glide::new(from, target, 700.0, Instant::now());
                let (views, n) = run(&g, from, dt);
                let gaps: Vec<f64> = views.iter().map(|v| (f64::from(target) - f64::from(v.px_per_beat)).abs()).collect();
                assert!(gaps.windows(2).all(|w| w[1] < w[0] || w[1] == 0.0), "closes on every frame, never overshoots");
                assert_eq!(views.last().unwrap().px_per_beat, target, "lands exactly on the target");
                let t = n as f64 * dt;
                if k.abs() == 1.0 {
                    assert!((0.1..=0.22).contains(&t), "a notch settles in about 150 ms (took {t:.3} s at {dt:.4})");
                }
            }
        }
    }

    #[test]
    fn the_time_under_the_pointer_stays_under_it_every_frame() {
        let from = vp();
        for x in [GUTTER + 10.0, 500.0, 1000.0] {
            let beat = beat_at(from, x);
            let g = Glide::new(from, limit(f64::from(from.px_per_beat) * NOTCH.powi(8)), x, Instant::now());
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
        let g = Glide::new(from, limit(f64::from(from.px_per_beat) * NOTCH.powi(3)), 600.0, Instant::now());
        let (mid, _) = g.advance(from, 0.03, TOTAL, AVAIL);
        // Another notch: the target moves, the zoom shown does not jump.
        let g2 = Glide { target: limit(f64::from(g.target) * NOTCH), ..g };
        let (next, _) = g2.advance(mid, 1.0 / 120.0, TOTAL, AVAIL);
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
        let g = Glide::new(from, limit(f64::from(from.px_per_beat) * NOTCH.powi(20)), 300.0, Instant::now());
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
}
