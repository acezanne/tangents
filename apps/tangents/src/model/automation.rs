//! The automation lane's geometry and the pure parts of point editing: where a point is drawn,
//! hit testing, marquee, the curve between points, and moves that keep points in time order.
//!
//! A lane belongs to one instrument parameter. The engine keeps its points in samples, in the
//! parameter's own unit (Hz, ms, dB, %), and plays straight lines between them in that unit.
//! The lane's vertical axis is the knob's normalised travel (its descriptor's taper), so a lane
//! on a log parameter such as the cutoff shows those straight lines bent, as they sound.
//!
//! Points are identified by their position in samples (`at`, unique within a lane); times on
//! screen are ticks. A move snaps and clamps in ticks: selected points move together and never
//! pass a point that is not moving, so a lane keeps its order (no reordering).

use crate::model::viewport::Viewport;
use iced::{Point, Rectangle};
use soundcraft_dsp::ParamInfo;

/// The lane canvas' height, and the inner margin that keeps the top and bottom values grabbable.
pub const LANE_H: f32 = 116.0;
pub const PAD: f32 = 10.0;
/// The header row above the lane.
pub const HEADER_H: f32 = 30.0;
/// How near a point the pointer grabs it.
pub const HIT_R: f32 = 7.0;
/// Up/down arrow step in normalised travel (shift: ten times).
pub const VALUE_STEP: f32 = 0.01;

/// One breakpoint: its engine position (samples), its time in ticks, its value in the
/// parameter's unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LanePoint {
    pub at: i64,
    pub ticks: i64,
    pub value: f32,
}

/// Where the lane is looking: the shared time axis and the canvas height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaneView {
    pub vp: Viewport,
    pub height: f32,
}

impl LaneView {
    /// The y of normalised value `n` (0 at the bottom).
    pub fn y_of(&self, n: f32) -> f32 {
        PAD + (1.0 - n.clamp(0.0, 1.0)) * (self.height - 2.0 * PAD).max(1.0)
    }

    /// The normalised value under `y`, clamped to 0..1.
    pub fn norm_at(&self, y: f32) -> f32 {
        (1.0 - (y - PAD) / (self.height - 2.0 * PAD).max(1.0)).clamp(0.0, 1.0)
    }

    pub fn pos(&self, p: &LanePoint, info: &ParamInfo) -> Point {
        Point::new(self.vp.x_of(p.ticks), self.y_of(info.to_normalized(p.value)))
    }
}

/// The point nearest `at` within [`HIT_R`], if any.
pub fn hit(points: &[LanePoint], info: &ParamInfo, v: &LaneView, at: Point) -> Option<usize> {
    points
        .iter()
        .enumerate()
        .map(|(i, p)| (i, v.pos(p, info).distance(at)))
        .filter(|(_, d)| *d <= HIT_R)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// The points inside a marquee.
pub fn in_rect(points: &[LanePoint], info: &ParamInfo, v: &LaneView, r: &Rectangle) -> Vec<i64> {
    points.iter().filter(|p| r.contains(v.pos(p, info))).map(|p| p.at).collect()
}

/// The value at `ticks` as the engine plays it: straight between points, held before the first
/// and after the last; `None` without points.
pub fn value_at(points: &[LanePoint], ticks: f64) -> Option<f32> {
    let first = points.first()?;
    if ticks <= first.ticks as f64 {
        return Some(first.value);
    }
    let i = points.partition_point(|p| (p.ticks as f64) <= ticks);
    match (points.get(i.wrapping_sub(1)), points.get(i)) {
        (Some(a), Some(b)) if b.ticks > a.ticks => {
            let t = (ticks - a.ticks as f64) / (b.ticks - a.ticks) as f64;
            Some(a.value + (b.value - a.value) * t as f32)
        }
        (Some(a), _) => Some(a.value),
        _ => None,
    }
}

/// How far (ticks) the selected points can move together: each stays strictly between the
/// nearest points that are not moving, and inside `0..=total`.
pub fn shift_bounds(points: &[LanePoint], sel: &[i64], total: i64) -> (i64, i64) {
    let (mut lo, mut hi) = (i64::MIN, i64::MAX);
    for (i, p) in points.iter().enumerate().filter(|(_, p)| sel.contains(&p.at)) {
        let left = points[..i].iter().rev().find(|q| !sel.contains(&q.at)).map_or(0, |q| q.ticks + 1);
        let right = points[i + 1..].iter().find(|q| !sel.contains(&q.at)).map_or(total, |q| q.ticks - 1);
        lo = lo.max(left - p.ticks);
        hi = hi.min(right - p.ticks);
    }
    if lo > hi { (0, 0) } else { (lo, hi) }
}

/// A move of the selected points of `points`: `dt` ticks (held inside [`shift_bounds`]) and `dn`
/// of normalised travel (each value clamped to the range). Returns (old, new) for each moved
/// point, in time order.
pub fn moved(points: &[LanePoint], sel: &[i64], dt: i64, dn: f32, info: &ParamInfo, total: i64) -> Vec<(LanePoint, LanePoint)> {
    let (lo, hi) = shift_bounds(points, sel, total);
    let dt = dt.clamp(lo, hi);
    points
        .iter()
        .filter(|p| sel.contains(&p.at))
        .map(|p| {
            let value = if dn == 0.0 { p.value } else { info.from_normalized(info.to_normalized(p.value) + dn) };
            (*p, LanePoint { ticks: p.ticks + dt, value, ..*p })
        })
        .collect()
}

/// A keyboard nudge: like [`moved`], but refused (`None`) when the points cannot go all the way.
pub fn nudged(points: &[LanePoint], sel: &[i64], dt: i64, dn: f32, info: &ParamInfo, total: i64) -> Option<Vec<(LanePoint, LanePoint)>> {
    let (lo, hi) = shift_bounds(points, sel, total);
    if !(lo..=hi).contains(&dt) || !points.iter().any(|p| sel.contains(&p.at)) {
        return None;
    }
    Some(moved(points, sel, dt, dn, info, total))
}

/// The selection, keeping only points still in the lane.
pub fn resolve(sel: &[i64], points: &[LanePoint]) -> Vec<i64> {
    sel.iter().copied().filter(|a| points.iter().any(|p| p.at == *a)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::viewport::GUTTER;

    fn info() -> &'static ParamInfo {
        soundcraft_dsp::plugin_info("subtractive_synth").and_then(|p| p.param("cutoff")).unwrap()
    }

    fn pts(v: &[(i64, f32)]) -> Vec<LanePoint> {
        v.iter().map(|&(t, value)| LanePoint { at: t * 25, ticks: t, value }).collect()
    }

    #[test]
    fn the_axis_is_the_knobs_travel() {
        let v = LaneView { vp: Viewport::default(), height: 100.0 };
        assert_eq!(v.y_of(1.0), PAD);
        assert_eq!(v.y_of(0.0), 100.0 - PAD);
        assert!((v.norm_at(v.y_of(0.3)) - 0.3).abs() < 1e-5);
        // A log parameter: 632 Hz sits mid-lane (geometric middle of 20..20000), not 10 kHz.
        let mid = v.pos(&LanePoint { at: 0, ticks: 0, value: 632.5 }, info());
        assert!((mid.y - 50.0).abs() < 0.5, "{mid:?}");
        assert_eq!(mid.x, GUTTER);
    }

    #[test]
    fn hits_and_marquee_find_points() {
        let v = LaneView { vp: Viewport::default(), height: 100.0 };
        let p = pts(&[(0, 100.0), (960, 5000.0), (1920, 200.0)]);
        let at = v.pos(&p[1], info());
        assert_eq!(hit(&p, info(), &v, Point::new(at.x + 3.0, at.y - 2.0)), Some(1));
        assert_eq!(hit(&p, info(), &v, Point::new(at.x + 30.0, at.y)), None);
        let r = Rectangle { x: at.x - 5.0, y: 0.0, width: 400.0, height: 100.0 };
        assert_eq!(in_rect(&p, info(), &v, &r), vec![p[1].at, p[2].at]);
    }

    #[test]
    fn the_curve_is_straight_between_points_and_held_outside() {
        let p = pts(&[(100, 1000.0), (300, 3000.0)]);
        assert_eq!(value_at(&p, 0.0), Some(1000.0));
        assert_eq!(value_at(&p, 200.0), Some(2000.0));
        assert_eq!(value_at(&p, 900.0), Some(3000.0));
        assert_eq!(value_at(&[], 10.0), None);
    }

    #[test]
    fn moves_never_pass_a_point_that_stays() {
        let p = pts(&[(0, 100.0), (240, 200.0), (480, 300.0), (720, 400.0)]);
        let sel = vec![p[1].at, p[2].at];
        // Right: held one tick before the last point; left: one tick after the first.
        assert_eq!(shift_bounds(&p, &sel, 960), (-239, 239));
        let m = moved(&p, &sel, 10_000, 0.0, info(), 960);
        assert_eq!(m.iter().map(|(_, n)| n.ticks).collect::<Vec<_>>(), vec![479, 719]);
        // The ends stay inside the arrangement.
        assert_eq!(shift_bounds(&p, &[p[3].at], 960), (-239, 240));
        assert_eq!(shift_bounds(&p, &[p[0].at], 960), (0, 239));
        // A keyboard nudge that cannot go all the way is refused.
        assert!(nudged(&p, &[p[0].at], -240, 0.0, info(), 960).is_none());
        assert!(nudged(&p, &[p[0].at], 120, 0.0, info(), 960).is_some());
        // Values move in the knob's travel and stay in range.
        let up = moved(&p, &[p[3].at], 0, 2.0, info(), 960);
        assert_eq!(up[0].1.value, info().max);
        let a = info().to_normalized(400.0);
        let b = info().to_normalized(moved(&p, &[p[3].at], 0, 0.1, info(), 960)[0].1.value);
        assert!((b - a - 0.1).abs() < 1e-4);
    }

    #[test]
    fn the_selection_keeps_points_that_are_still_there() {
        let p = pts(&[(0, 1.0), (10, 2.0)]);
        assert_eq!(resolve(&[0, 250, 999], &p), vec![0, 250]);
    }
}
