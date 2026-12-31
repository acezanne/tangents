//! A brush stroke's thickness, and what it plays: the brush's "expression".
//!
//! While a stroke is drawn, the pointer's speed along it is kept as a profile ([`Ink::speed`]):
//! quicker is thinner, slower thicker, the same on any zoom (screen points a second). A flat
//! nib ([`Ink::nib`], a calligraphy pen's angled tip) adds the stroke's direction: thickest
//! across the nib's edge, a hairline along it. Both make one thickness along the path, from
//! −1 (thinnest) through 0 (as every line was before) to 1 (thickest), scaled by the shape's
//! own amount ([`Ink::amount`], 0 to 1). At 0 nothing shows or sounds different.
//!
//! The thickness is drawn as the stroke's width ([`width`]) and plays as the length of the notes
//! the stroke renders ([`Target::Length`], see [`express`]): thin notes shorter, breaking up the
//! legato, thick ones longer, overlapping the next.
//!
//! The profile is kept against the share of the stroke's length (start 0, end 1), measured in
//! the stroke's own space ([`Ink::aspect`]: a degree as wide as it was on screen when drawn),
//! so smoothing, moving, stretching and turning the shape keep it where it was.

use crate::model::notes::NoteKey;
use crate::model::shapes::{Pt, Shape};
use crate::model::transform::Affine;
use serde::{Deserialize, Serialize};

/// The pointer speed (screen points a second) that is neither thin nor thick.
pub const NEUTRAL_SPEED: f32 = 400.0;
/// Octaves of speed from neutral to about three quarters of the way to thinnest or thickest.
const SPEED_SPAN: f32 = 1.5;
/// The speed at a point is taken over this much of the path each side (screen points), so the
/// event timing's jitter does not make a ragged line.
const WINDOW: f32 = 24.0;
/// The profile keeps a value about every this many screen points, within these counts.
const SAMPLE_PX: f32 = 10.0;
const MIN_SAMPLES: usize = 2;
const MAX_SAMPLES: usize = 64;
/// The shortest time between two pointer events taken as real (a 240 Hz pointer).
const MIN_DT: f32 = 1.0 / 240.0;
/// The stroke's core width at thickness 0 (as every stroke is drawn), thinnest and thickest.
pub const CORE: f32 = 1.4;
const THINNEST: f32 = 0.5;
const THICKEST: f32 = 4.4;
/// Note lengths at the thinnest and the thickest, as a share of the length without expression.
pub const SHORTEST: f64 = 0.35;
pub const LONGEST: f64 = 1.75;
/// How much a flat nib's direction and the speed each weigh in its thickness.
const NIB_WEIGHT: f32 = 0.8;
const NIB_SPEED_WEIGHT: f32 = 0.45;
/// The nib angles the brush offers (degrees; the edge's slope, counterclockwise from the time
/// axis as the stroke is seen); none is the round tip.
pub const NIBS: [Option<f32>; 5] = [None, Some(0.0), Some(45.0), Some(90.0), Some(135.0)];

/// What the thickness changes in the notes. Only the length so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    #[default]
    Length,
}

impl Target {
    fn is_default(&self) -> bool {
        *self == Target::default()
    }
}

fn default_aspect() -> f32 {
    12.0 / 128.0
}

/// A brush stroke's thickness (see the module notes).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ink {
    /// The thickness the speed gave, −1 to 1, at evenly spaced shares of the stroke's length.
    pub speed: Vec<f32>,
    /// How much of it shows and plays, 0 to 1.
    #[serde(default)]
    pub amount: f32,
    /// A flat nib's angle in degrees (the stroke's own space); none: round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nib: Option<f32>,
    /// Beats a degree was as wide as on screen when drawn: the space lengths and directions are
    /// measured in.
    #[serde(default = "default_aspect")]
    pub aspect: f32,
    #[serde(default, skip_serializing_if = "Target::is_default")]
    pub target: Target,
}

impl Ink {
    /// The profile of a stroke through `pts` (screen points) at `times` (seconds), with the
    /// brush's amount and nib; `aspect`: beats a degree is as wide as on screen now.
    pub fn drawn(pts: &[(f32, f32)], times: &[f32], amount: f32, nib: Option<f32>, aspect: f32) -> Ink {
        Ink { speed: speed_profile(pts, times), amount: amount.clamp(0.0, 1.0), nib, aspect, target: Target::Length }
    }

    /// Whether it shows and plays at all.
    pub fn shows(&self) -> bool {
        self.amount > 0.0 && !self.speed.is_empty()
    }

    /// The speed's thickness at share `u` of the length.
    pub fn speed_at(&self, u: f32) -> f32 {
        let n = self.speed.len();
        if n < 2 {
            return self.speed.first().copied().unwrap_or(0.0);
        }
        let x = u.clamp(0.0, 1.0) * (n - 1) as f32;
        let i = (x.floor() as usize).min(n - 2);
        let f = x - i as f32;
        self.speed[i] + (self.speed[i + 1] - self.speed[i]) * f
    }

    /// The same, for the path drawn the other way round.
    pub fn reversed(&self) -> Ink {
        Ink { speed: self.speed.iter().rev().copied().collect(), ..self.clone() }
    }

    /// The part of it from share `from` to share `to` of the length (a piece of a cut stroke),
    /// sampled about as densely as the whole.
    pub fn part(&self, from: f32, to: f32) -> Ink {
        let (a, b) = (from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
        let whole = self.speed.len().max(MIN_SAMPLES) - 1;
        let n = (((b - a).abs() * whole as f32).round() as usize + 1).clamp(MIN_SAMPLES, MAX_SAMPLES);
        let speed = (0..n).map(|k| self.speed_at(a + (b - a) * k as f32 / (n - 1) as f32)).collect();
        Ink { speed, ..self.clone() }
    }

    /// The same, for the shape mapped by `m` (canvas space): the nib turns with it.
    pub fn mapped(&self, m: &Affine) -> Ink {
        let Some(deg) = self.nib else { return self.clone() };
        let a = f64::from(self.aspect.max(1e-6));
        let (s, c) = f64::from(deg).to_radians().sin_cos();
        let (t, d) = m.apply_vec(c, s / a);
        if t.hypot(d) < 1e-12 {
            return self.clone();
        }
        let turned = (d * a).atan2(t).to_degrees().rem_euclid(180.0) as f32;
        Ink { nib: Some((turned * 100.0).round() / 100.0), ..self.clone() }
    }
}

/// The thickness a speed (screen points a second) gives: −1 (quick) to 1 (slow).
pub fn speed_thickness(v: f32) -> f32 {
    -((v.max(1e-3) / NEUTRAL_SPEED).log2() / SPEED_SPAN).tanh()
}

/// The thickness the speed gave along a stroke through `pts` (screen points) drawn at `times`
/// (seconds from its start), at evenly spaced shares of its length; all neutral without times.
pub fn speed_profile(pts: &[(f32, f32)], times: &[f32]) -> Vec<f32> {
    let n = pts.len().min(times.len());
    // Arc length and time at each point (time never going back, a hair between events).
    let mut s = vec![0.0_f32; n];
    let mut t = vec![0.0_f32; n];
    for i in 1..n {
        let d = (pts[i].0 - pts[i - 1].0).hypot(pts[i].1 - pts[i - 1].1);
        s[i] = s[i - 1] + d;
        t[i] = t[i - 1] + (times[i] - times[i - 1]).max(MIN_DT);
    }
    let len = s.last().copied().unwrap_or(0.0);
    let samples = ((len / SAMPLE_PX).round() as usize + 1).clamp(MIN_SAMPLES, MAX_SAMPLES);
    let timed = n >= 2 && times[n - 1] > times[0];
    if !timed || len <= 0.0 {
        return vec![0.0; samples];
    }
    // The time at arc length `x` (piecewise linear).
    let time_at = |x: f32| {
        let j = s.partition_point(|v| *v < x).clamp(1, n - 1);
        let (s0, s1) = (s[j - 1], s[j]);
        let f = if s1 > s0 { (x - s0) / (s1 - s0) } else { 1.0 };
        t[j - 1] + (t[j] - t[j - 1]) * f.clamp(0.0, 1.0)
    };
    let raw: Vec<f32> = (0..samples)
        .map(|k| {
            let x = len * k as f32 / (samples - 1) as f32;
            let (a, b) = ((x - WINDOW).max(0.0), (x + WINDOW).min(len));
            let dt = (time_at(b) - time_at(a)).max(MIN_DT);
            speed_thickness((b - a) / dt)
        })
        .collect();
    // Once more evened out, and kept to two places (the project file stays small).
    (0..samples)
        .map(|k| {
            let (a, b) = (k.saturating_sub(1), (k + 1).min(samples - 1));
            let v = (raw[a] + 2.0 * raw[k] + raw[b]) / 4.0;
            (v * 100.0).round() / 100.0
        })
        .collect()
}

/// The length of the polyline `pts` in an ink's space (`aspect`: beats a degree is as wide).
pub fn path_len(pts: &[Pt], aspect: f64) -> f64 {
    pts.windows(2).map(|w| (w[1].t - w[0].t).hypot((w[1].d - w[0].d) * aspect)).sum()
}

/// The path's points (as [`Shape::flatten`] gives them) in the ink's space, and each one's
/// share of the length.
fn measured(pts: &[Pt], aspect: f64) -> Vec<f32> {
    let mut s = vec![0.0_f64; pts.len()];
    for i in 1..pts.len() {
        s[i] = s[i - 1] + (pts[i].t - pts[i - 1].t).hypot((pts[i].d - pts[i - 1].d) * aspect);
    }
    let len = s.last().copied().unwrap_or(0.0);
    s.iter().map(|x| if len > 0.0 { (x / len) as f32 } else { 0.0 }).collect()
}

/// How thick a flat nib at `deg` draws moving along `(dt, dd)` (the ink's space): −1 along its
/// edge, 1 across it.
pub fn nib_thickness(deg: f32, dir: (f64, f64)) -> f32 {
    if dir.0.hypot(dir.1) < 1e-12 {
        return 0.0;
    }
    let phi = dir.1.atan2(dir.0) as f32;
    2.0 * (phi - deg.to_radians()).sin().abs() - 1.0
}

/// The thickness at each point of `shape`'s path (as [`Shape::flatten`] gives them), scaled by
/// its amount; none when it has no ink, or none that shows.
pub fn along(shape: &Shape) -> Option<Vec<f32>> {
    let ink = shape.ink.as_deref().filter(|i| i.shows())?;
    let pts = shape.flatten();
    if pts.len() < 2 {
        return None;
    }
    let a = f64::from(ink.aspect.max(1e-6));
    let share = measured(&pts, a);
    let last = pts.len() - 1;
    let out = (0..pts.len())
        .map(|i| {
            let s = ink.speed_at(share[i]);
            let s = match ink.nib {
                None => s,
                Some(deg) => {
                    let (p, q) = (pts[i.saturating_sub(1)], pts[(i + 1).min(last)]);
                    let n = nib_thickness(deg, (q.t - p.t, (q.d - p.d) * a));
                    (NIB_WEIGHT * n + NIB_SPEED_WEIGHT * s).clamp(-1.0, 1.0)
                }
            };
            ink.amount * s
        })
        .collect();
    Some(out)
}

/// The core width (screen points) a thickness draws.
pub fn width(e: f32) -> f32 {
    let e = e.clamp(-1.0, 1.0);
    if e >= 0.0 { CORE + (THICKEST - CORE) * e } else { CORE + (CORE - THINNEST) * e }
}

/// The share of its length a note keeps at thickness `e`.
pub fn length_factor(e: f32) -> f64 {
    let e = f64::from(e.clamp(-1.0, 1.0));
    if e >= 0.0 { 1.0 + (LONGEST - 1.0) * e } else { 1.0 + (1.0 - SHORTEST) * e }
}

/// The mean thickness of the path from `t0` to `t1` beats, where it is at each moment latest
/// along it (as the renderer reads pitches); `thick` is [`along`]'s. None where the path is not.
fn over(pts: &[Pt], thick: &[f32], t0: f64, t1: f64) -> Option<f32> {
    const STEPS: usize = 8;
    let (mut sum, mut n) = (0.0_f32, 0usize);
    for k in 0..STEPS {
        let t = t0 + (t1 - t0) * (k as f64 + 0.5) / STEPS as f64;
        let hit = pts.windows(2).enumerate().rev().find(|(_, w)| w[0].t.min(w[1].t) <= t && t <= w[0].t.max(w[1].t));
        if let Some((i, w)) = hit {
            let dt = w[1].t - w[0].t;
            let f = if dt.abs() < 1e-12 { 1.0 } else { ((t - w[0].t) / dt) as f32 };
            sum += thick[i] + (thick[i + 1] - thick[i]) * f;
            n += 1;
        }
    }
    (n > 0).then(|| sum / n as f32)
}

/// The notes `shape` rendered (`notes`, its own only), changed by its ink: as they are when it
/// has none that shows. Lengths follow the thickness under each note; a note never runs past
/// the next one on its pitch nor past `total` ticks, and keeps at least a tick.
///
/// A shape that goes round the arrangement's end (`Shape::wrap`) has its ink under what plays
/// from the start on too, and a note it holds across the end (two notes, one each side) takes
/// one length for both, as the one note it is: the second is what is left of it, if any.
pub fn express(shape: &Shape, notes: &[NoteKey], total: i64) -> Vec<NoteKey> {
    let (Some(ink), Some(thick)) = (shape.ink.as_deref(), along(shape)) else { return notes.to_vec() };
    let pts = shape.flatten();
    let q = soundcraft_time::TICKS_PER_QUARTER as f64;
    let round = total as f64 / q;
    let turns = crate::model::render::turns_of(&pts, shape.wrap, round);
    let under = |start: i64, length: i64, turn: f64| over(&pts, &thick, start as f64 / q + turn, (start + length) as f64 / q + turn);
    // How far on along the shape a note is read (see `render::turns_of`).
    let turn_of = |n: &NoteKey| turns.iter().copied().find(|t| under(n.start, n.length, *t).is_some()).unwrap_or(0.0);
    // The rest, from the start on, of a note held up to the end (its index).
    let begun = |t: f64| shape.anchors.iter().any(|a| a.note.is_some_and(|m| m.start) && (a.at.t - t).abs() < 1e-6);
    let holds = shape.wrap && !shape.per_step && shape.euclid.is_none() && !shape.free;
    let rest_of = |n: &NoteKey, turn: f64| {
        let on = holds && n.end() == total && !begun(turn + round);
        on.then(|| notes.iter().position(|m| m.start == 0 && n.start > 0 && m.pitch == n.pitch && (turn_of(m) - turn - round).abs() < 1e-6)).flatten()
    };
    match ink.target {
        Target::Length => {
            let mut rests: Vec<(usize, i64)> = Vec::new();
            let mut out: Vec<Option<NoteKey>> = notes
                .iter()
                .map(|n| {
                    let turn = turn_of(n);
                    let rest = rest_of(n, turn);
                    let held = n.length + rest.map_or(0, |i| notes[i].length);
                    let e = under(n.start, held, turn).unwrap_or(0.0);
                    let len = ((held as f64 * length_factor(e)).round() as i64).max(1);
                    if let Some(i) = rest {
                        rests.push((i, n.start + len - total));
                    }
                    let next = notes.iter().filter(|m| m.pitch == n.pitch && m.start > n.start).map(|m| m.start).min().unwrap_or(i64::MAX);
                    let end = (n.start + len).min(next).min(total.max(n.start + 1));
                    Some(NoteKey { length: (end - n.start).max(1), ..*n })
                })
                .collect();
            for (i, left) in rests {
                let n = notes[i];
                let next = notes.iter().filter(|m| m.pitch == n.pitch && m.start > n.start).map(|m| m.start).min().unwrap_or(total);
                out[i] = (left > 0).then(|| NoteKey { length: left.min(next - n.start).max(1), ..n });
            }
            let mut out: Vec<NoteKey> = out.into_iter().flatten().collect();
            out.sort();
            out
        }
    }
}

#[cfg(test)]
mod tests;
