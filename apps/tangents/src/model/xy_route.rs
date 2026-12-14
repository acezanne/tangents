//! The route an automated xy pad's point travels: each axis' travel (0 … 1) over song time,
//! sampled once, and the two put together over their common period, so the pad can draw the
//! figure its point follows (see `ui::xy_path`) and where on it the point is now.
//!
//! **Time** is counted in arrangement passes, as the matrix counts it (see
//! `soundcraft_mix::Modulation::passes_at`): a lane repeats every pass, a matrix row every
//! `1 / ratio` passes (its speed, and its own loop if auto-automate made it, see
//! `matrix::Cycle`). An axis with several rows repeats at their common period.
//!
//! **Two axes** of different periods (a 3 beat loop across, a 4 beat one up) draw over their
//! common period (12 beats), as a Lissajous figure closes. The common period is found on a grid
//! of the arrangement's ticks and is at most [`CAP`] times the longest of the periods; past
//! that the route is drawn over the cap and left open.
//!
//! An axis nothing drives on the timeline stays where it is ([`Drive::Still`]): a route with one
//! moving axis is a straight stroke along it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The common period of the axes is at most this many times the longest one's.
pub const CAP: f64 = 8.0;
/// Samples over the shortest period of a route (or of an axis), and the bounds of a route's
/// (and an axis') samples.
const PER_CYCLE: f64 = 512.0;
pub const MIN_POINTS: usize = 512;
pub const MAX_POINTS: usize = 8192;

/// One axis' travel over its period: `samples[k]` at `k / n` of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    /// The period, in arrangement passes.
    pub period: f64,
    pub samples: Vec<f32>,
}

impl Axis {
    /// `f` (passes → travel) over `period` passes, `n` samples (at least 2).
    pub fn sample(period: f64, n: usize, f: impl Fn(f64) -> f32) -> Axis {
        let n = n.max(2);
        let period = if period.is_finite() && period > 0.0 { period } else { 1.0 };
        let samples = (0..n).map(|k| f(period * k as f64 / n as f64).clamp(0.0, 1.0)).collect();
        Axis { period, samples }
    }

    /// The samples an axis of `periods` (its parts', in passes) needs: [`PER_CYCLE`] over the
    /// shortest part, over the whole of `period`, within [`MIN_POINTS`] … [`MAX_POINTS`].
    pub fn points_for(period: f64, periods: &[f64]) -> usize {
        points(period, periods)
    }

    /// The travel after `passes` (wrapping, linear between samples).
    pub fn at(&self, passes: f64) -> f32 {
        let n = self.samples.len();
        if n == 0 {
            return 0.5;
        }
        let x = (passes / self.period).rem_euclid(1.0) * n as f64;
        let i = (x.floor() as usize).min(n - 1);
        let u = (x - i as f64) as f32;
        let (a, b) = (self.samples[i], self.samples[(i + 1) % n]);
        a + (b - a) * u
    }
}

fn points(period: f64, periods: &[f64]) -> usize {
    let short = periods.iter().copied().filter(|p| p.is_finite() && *p > 0.0).fold(f64::INFINITY, f64::min);
    if !short.is_finite() || !period.is_finite() {
        return MIN_POINTS;
    }
    let n = (period / short * PER_CYCLE).ceil();
    if n.is_finite() { (n as usize).clamp(MIN_POINTS, MAX_POINTS) } else { MAX_POINTS }
}

/// What drives an axis of a pad.
#[derive(Clone, Debug, PartialEq)]
pub enum Drive {
    /// Nothing on the timeline: it stays at this travel.
    Still(f32),
    /// The timeline moves it.
    Moves(Arc<Axis>),
}

impl Drive {
    pub fn at(&self, passes: f64) -> f32 {
        match self {
            Drive::Still(v) => *v,
            Drive::Moves(a) => a.at(passes),
        }
    }

    fn period(&self) -> Option<f64> {
        match self {
            Drive::Still(_) => None,
            Drive::Moves(a) => Some(a.period),
        }
    }
}

/// The common period of `periods` (passes): their least common multiple on a grid of `unit`
/// passes (an arrangement tick), at most [`CAP`] × the longest; and whether it is a true common
/// period (the route closes) rather than the cap.
pub fn common_period(periods: &[f64], unit: f64) -> (f64, bool) {
    let ps: Vec<f64> = periods.iter().copied().filter(|p| p.is_finite() && *p > 0.0).collect();
    let Some(long) = ps.iter().copied().reduce(f64::max) else { return (1.0, true) };
    let unit = if unit.is_finite() && unit > 0.0 { unit.min(long) } else { long };
    let cap = long * CAP;
    let mut l: u128 = 1;
    for p in &ps {
        let k = ((p / unit).round() as u128).max(1);
        l = l / gcd(l, k) * k;
        if l as f64 * unit > cap * (1.0 + 1e-9) {
            return (cap, false);
        }
    }
    (l as f64 * unit, true)
}

fn gcd(a: u128, b: u128) -> u128 {
    if b == 0 { a } else { gcd(b, a % b) }
}

static NEXT_KEY: AtomicU64 = AtomicU64::new(1);

/// A pad's route: its points (travel, up positive) over its period, and its two axes for where
/// the point is at any time.
#[derive(Debug)]
pub struct Route {
    /// New for every route made: a drawing of it is kept while the key is the same.
    pub key: u64,
    /// In passes.
    pub period: f64,
    /// The common period was found (the figure closes), not capped.
    pub closed: bool,
    pub pts: Vec<(f32, f32)>,
    pub x: Drive,
    pub y: Drive,
}

impl Route {
    /// The route of a pad driven by `x` and `y` (`unit`: an arrangement tick, in passes); none
    /// when neither moves.
    pub fn new(x: Drive, y: Drive, unit: f64) -> Option<Route> {
        let periods: Vec<f64> = [x.period(), y.period()].into_iter().flatten().collect();
        if periods.is_empty() {
            return None;
        }
        let (period, closed) = common_period(&periods, unit);
        let n = points(period, &periods);
        let pts = (0..n).map(|k| period * k as f64 / n as f64).map(|u| (x.at(u), y.at(u))).collect();
        Some(Route { key: NEXT_KEY.fetch_add(1, Ordering::Relaxed), period, closed, pts, x, y })
    }

    /// Where the point is after `passes` (travel each way): on the route as drawn (a capped
    /// route starts again at its end).
    pub fn at(&self, passes: f64) -> (f32, f32) {
        let u = passes.rem_euclid(self.period);
        (self.x.at(u), self.y.at(u))
    }

    /// How far through the route `passes` is (0 … 1).
    #[cfg(test)]
    pub fn phase(&self, passes: f64) -> f64 {
        (passes / self.period).rem_euclid(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(period: f64, f: impl Fn(f64) -> f32) -> Drive {
        let n = Axis::points_for(period, &[period]);
        Drive::Moves(Arc::new(Axis::sample(period, n, f)))
    }

    const TICK: f64 = 1.0 / (960.0 * 16.0);

    #[test]
    fn equal_periods_draw_one_pass_and_close() {
        let tau = std::f64::consts::TAU;
        let x = wave(1.0, |u| (0.5 + 0.4 * (tau * u).cos()) as f32);
        let y = wave(1.0, |u| (0.5 + 0.4 * (tau * u).sin()) as f32);
        let r = Route::new(x, y, TICK).expect("a route");
        assert!(r.closed);
        assert!((r.period - 1.0).abs() < 1e-9);
        let (a, b) = r.pts[0];
        assert!((a - 0.9).abs() < 1e-3 && (b - 0.5).abs() < 1e-3, "starts at the curves' start");
        // A circle: every point 0.4 from the middle.
        assert!(r.pts.iter().all(|(x, y)| ((x - 0.5).hypot(y - 0.5) - 0.4).abs() < 2e-3));
    }

    #[test]
    fn unequal_periods_draw_their_common_period() {
        // Across a loop of 3 beats, up one of 4, in a 64 beat arrangement: 12 beats.
        let beat = 1.0 / 64.0;
        let (p, closed) = common_period(&[3.0 * beat, 4.0 * beat], TICK);
        assert!(closed);
        assert!((p - 12.0 * beat).abs() < 1e-9, "{}", p / beat);
        // An arrangement lane against a loop that does not divide it: their multiple, a few passes.
        let (p, closed) = common_period(&[1.0, 3.0 * beat], TICK);
        assert!(closed && (p - 3.0).abs() < 1e-9, "{p}");
        // Past the cap: capped, open.
        let (p, closed) = common_period(&[1.0, 1.0 + 7.0 * TICK], TICK);
        assert!(!closed);
        assert!((p - CAP * (1.0 + 7.0 * TICK)).abs() < 1e-9);
        let r = Route::new(wave(3.0 * beat, |u| (u / (3.0 * beat)) as f32), wave(4.0 * beat, |u| (u / (4.0 * beat)) as f32), TICK).expect("route");
        assert!((r.period - 12.0 * beat).abs() < 1e-9);
        assert!(r.pts.len() >= MIN_POINTS && r.pts.len() <= MAX_POINTS);
    }

    #[test]
    fn looping_curves_wrap_and_the_point_keeps_its_phase() {
        // A ramp over a quarter pass, looping: after 1.1 passes it is 0.4 of the way up.
        let x = wave(0.25, |u| (u / 0.25) as f32);
        assert!((x.at(1.1) - 0.4).abs() < 1e-3, "{}", x.at(1.1));
        assert!((x.at(0.1) - x.at(1.1)).abs() < 1e-4, "the same every quarter");
        let r = Route::new(x, Drive::Still(0.3), TICK).expect("route");
        assert!((r.period - 0.25).abs() < 1e-9);
        let (a, b) = r.at(1.1);
        assert!((a - 0.4).abs() < 1e-3 && (b - 0.3).abs() < 1e-6);
        assert!((r.phase(1.1) - 0.4).abs() < 1e-9);
        // The point on the drawn route: the sample at its phase.
        let k = (r.phase(1.1) * r.pts.len() as f64).round() as usize;
        assert!((r.pts[k].0 - a).abs() < 2e-3);
    }

    #[test]
    fn one_axis_is_a_straight_stroke_at_the_others_value() {
        let r = Route::new(Drive::Still(0.7), wave(1.0, |u| u as f32), TICK).expect("route");
        assert!(r.pts.iter().all(|(x, _)| *x == 0.7), "a vertical line at 0.7 across");
        let ys: Vec<f32> = r.pts.iter().map(|p| p.1).collect();
        assert!(ys.first().is_some_and(|y| *y < 0.01) && ys.last().is_some_and(|y| *y > 0.99));
        assert_eq!(r.at(0.5).0, 0.7);
        assert!((r.at(0.5).1 - 0.5).abs() < 1e-3);
    }

    #[test]
    fn nothing_moving_is_no_route_and_every_route_is_new() {
        assert!(Route::new(Drive::Still(0.1), Drive::Still(0.2), TICK).is_none());
        let a = Route::new(wave(1.0, |_| 0.5), Drive::Still(0.2), TICK).expect("route");
        let b = Route::new(wave(1.0, |_| 0.5), Drive::Still(0.2), TICK).expect("route");
        assert_ne!(a.key, b.key);
    }
}
