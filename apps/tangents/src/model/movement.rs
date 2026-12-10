//! Recorded movement (automation recording, stage 1: a control moved by hand while the
//! arrangement plays), pure and unit tested. The app records, this turns a take into a matrix
//! curve (see `app::movement` for the panels and `model::matrix` for curves and rows).
//!
//! **A take** is a set of lanes, one per target touched ([`Take::touch`]): stage 1 touches one
//! control (an xy pad: both its axes, always), stage 2 (controllers, many targets at once)
//! records into the same thing. A lane's points are (position, value): the position in
//! arrangement passes from the start of the pass the take began in (1.25: a quarter into the
//! next pass), the value the target's travel 0…1 (as the matrix maps it).
//!
//! **Into a curve** ([`fit`]): a curve spans one pass (x 0…1), so
//! - *arrangement* and *n bars*: the positions within the pass. Where the transport looped,
//!   the last whole pass wins; with no whole pass, later passes win where they overlap;
//! - *until stopped*, over more than one pass: the curve is the whole take squeezed into one
//!   pass and played slower, at the first speed step that fits it (÷1.5 … ÷16), and the rest
//!   of the slow cycle holds the last value (it says so). Past ÷16 the start is cut.
//!
//! Before its first point and after its last a curve holds its end values (as every curve
//! does), so a take of a few bars leaves the rest of the arrangement at where the hand began
//! and ended.
//!
//! **Thinning** ([`thin`]): Douglas–Peucker on the values (the time axis is not compared, only
//! how far a point is from the line through its neighbours at its time), after cutting the
//! take at jumps (a big change in very little time), so a jump stays a jump rather than
//! becoming a ramp.

use crate::model::matrix::Target;
use crate::model::shapes::{Anchor, Pt, Shape};

/// A change this big …
pub const JUMP: f32 = 0.12;
/// … within this much of a pass is a jump.
pub const JUMP_TIME: f64 = 0.004;

/// Thinning tolerances (travel): fine (as recorded), medium, coarse.
pub const DETAIL: [(f32, &str); 3] = [(0.004, "fine"), (0.015, "medium"), (0.04, "coarse")];

/// How long a take is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Length {
    /// One pass of the arrangement (the transport stops the take at its end; looping, the last
    /// whole pass wins).
    Arrangement,
    /// `n` bars from where it begins.
    Bars(u32),
    /// Until stop is pressed (more than a pass: played slower, see the module notes).
    UntilStopped,
}

/// When a take begins, once the transport runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// At the first movement of the control.
    FirstMove,
    /// After `n` bars of count-in.
    CountIn(u32),
    /// At the next bar line.
    NextBar,
}

/// One target's points.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub target: Target,
    pub points: Vec<(f64, f32)>,
}

/// A take: what each touched target did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Take {
    pub lanes: Vec<Lane>,
}

impl Take {
    /// Target `target` at `value` at position `at`. A point at the same position replaces the
    /// last; a point earlier than the last is ignored (positions only go forward).
    pub fn touch(&mut self, target: &Target, at: f64, value: f32) {
        let i = match self.lanes.iter().position(|l| l.target == *target) {
            Some(i) => i,
            None => {
                self.lanes.push(Lane { target: target.clone(), points: Vec::new() });
                self.lanes.len() - 1
            }
        };
        let v = value.clamp(0.0, 1.0);
        let pts = &mut self.lanes[i].points;
        match pts.last_mut() {
            Some(last) if (at - last.0).abs() < 1e-9 => last.1 = v,
            Some(last) if at < last.0 => {}
            _ => pts.push((at, v)),
        }
    }

    pub fn lane(&self, target: &Target) -> Option<&Lane> {
        self.lanes.iter().find(|l| l.target == *target)
    }

    pub fn is_empty(&self) -> bool {
        self.lanes.iter().all(|l| l.points.is_empty())
    }
}

/// A take's lane as a curve.
#[derive(Clone, Debug, PartialEq)]
pub struct Fitted {
    /// In curve space: x 0…1 across the curve's pass, y the travel.
    pub points: Vec<(f64, f32)>,
    /// The speed step to play it at (0: ×1; 1…7 slower, see `model::matrix::SPEEDS`).
    pub speed: i8,
    /// What was done to fit it, for the owner (None: nothing worth saying).
    pub note: Option<String>,
}

/// Lane `points` (see [`Take`]) of a take made with `length` as a curve (not thinned).
pub fn fit(points: &[(f64, f32)], length: Length) -> Fitted {
    let Some((first, last)) = points.first().zip(points.last()) else { return Fitted { points: Vec::new(), speed: 0, note: None } };
    let (p0, p1) = (first.0, last.0);
    if length == Length::UntilStopped && p1 - p0.floor() > 1.0 + 1e-9 {
        let span = p1 - p0.floor();
        // The first slower step whose cycle holds the take (÷1.5 … ÷16).
        let steps = (1..=crate::model::matrix::SPEED_STEPS).map(|s| (s, 1.0 / crate::model::matrix::speed_ratio(s)));
        let (speed, k) = steps.clone().find(|(_, k)| *k + 1e-9 >= span).unwrap_or((crate::model::matrix::SPEED_STEPS, 16.0));
        let origin = (p1 - k).max(p0.floor());
        let fitted: Vec<(f64, f32)> = points.iter().filter(|p| p.0 >= origin).map(|&(t, v)| (((t - origin) / k).clamp(0.0, 1.0), v)).collect();
        let label = crate::model::matrix::speed(speed).1;
        let mut note = format!("{span:.1} passes: plays at {label}");
        if k - span > 0.05 {
            note.push_str(&format!(", holding its last value for the last {:.1}", k - span));
        }
        if span > k {
            note.push_str(&format!("; its first {:.1} passes are cut", span - k));
        }
        return Fitted { points: fitted, speed, note: Some(note) };
    }
    let pass = |t: f64| t.floor();
    let phase = |t: f64| (t - t.floor()).clamp(0.0, 1.0);
    let (a, b) = (pass(p0) as i64, pass(p1) as i64);
    if a == b {
        return Fitted { points: points.iter().map(|&(t, v)| (phase(t), v)).collect(), speed: 0, note: None };
    }
    // Looped. The last whole pass: k with p0 ≤ k and k + 1 ≤ p1.
    let whole = (a..=b).rev().find(|&k| p0 <= k as f64 + 1e-9 && (k + 1) as f64 <= p1 + 1e-9);
    if let Some(k) = whole {
        let lo = k as f64;
        let mut pts: Vec<(f64, f32)> = points.iter().filter(|p| p.0 >= lo && p.0 <= lo + 1.0).map(|&(t, v)| ((t - lo).clamp(0.0, 1.0), v)).collect();
        pts.dedup_by(|x, y| (x.0 - y.0).abs() < 1e-12);
        let note = (b - a > 1).then(|| format!("{} passes: the last whole one kept", b - a + 1));
        return Fitted { points: pts, speed: 0, note };
    }
    // No whole pass (it began late in one and stopped early in the next): the later one wins
    // where they overlap.
    let later: Vec<(f64, f32)> = points.iter().filter(|p| pass(p.0) as i64 == b).map(|&(t, v)| (phase(t), v)).collect();
    let until = later.last().map_or(0.0, |p| p.0);
    let mut out: Vec<(f64, f32)> = later;
    out.extend(points.iter().filter(|p| (pass(p.0) as i64) < b && phase(p.0) > until).map(|&(t, v)| (phase(t), v)));
    out.sort_by(|x, y| x.0.total_cmp(&y.0));
    Fitted { points: out, speed: 0, note: None }
}

/// `points` thinned to within `tol` of the values, jumps kept (see the module notes).
pub fn thin(points: &[(f64, f32)], tol: f32) -> Vec<(f64, f32)> {
    let mut out = Vec::new();
    let mut from = 0;
    for i in 1..=points.len() {
        let cut = i == points.len() || ((points[i].1 - points[i - 1].1).abs() >= JUMP && points[i].0 - points[i - 1].0 <= JUMP_TIME);
        if cut {
            dp(&points[from..i], tol, &mut out);
            from = i;
        }
    }
    out
}

fn dp(pts: &[(f64, f32)], tol: f32, out: &mut Vec<(f64, f32)>) {
    let n = pts.len();
    if n == 0 {
        return;
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = vec![(0usize, n - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (ta, va) = pts[a];
        let (tb, vb) = pts[b];
        let at = |t: f64| if (tb - ta).abs() < 1e-12 { va } else { va + (vb - va) * ((t - ta) / (tb - ta)) as f32 };
        let (mut worst, mut far) = (a, 0.0f32);
        for (k, p) in pts.iter().enumerate().take(b).skip(a + 1) {
            let d = (p.1 - at(p.0)).abs();
            if d > far {
                (worst, far) = (k, d);
            }
        }
        if far > tol {
            keep[worst] = true;
            stack.push((a, worst));
            stack.push((worst, b));
        }
    }
    out.extend(pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p));
}

/// Curve points as one stroke of corner anchors (none for no points; one point is a short
/// flat stroke, so it holds).
pub fn stroke(points: &[(f64, f32)]) -> Option<Shape> {
    let mut anchors: Vec<Anchor> = points.iter().map(|&(t, v)| Anchor::corner(Pt::new(t.clamp(0.0, 1.0), f64::from(v)))).collect();
    if anchors.len() == 1 {
        let a = anchors[0].at;
        anchors.push(Anchor::corner(Pt::new((a.t + 1e-3).min(1.0), a.d)));
    }
    (!anchors.is_empty()).then(|| Shape::new(0, anchors))
}

#[cfg(test)]
mod tests;
