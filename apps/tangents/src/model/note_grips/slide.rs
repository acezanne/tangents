//! Slides: a note of a curve whose pitch follows the curve over a stretch of it.
//!
//! A note's two slide handles (see `app::slides`) mark a stretch of the curve on either side of
//! where the note starts: before it, a slide *into* the note (it starts that much earlier, off
//! its pitch by as much as the curve is there, and arrives on its pitch where it was to start);
//! after it, a slide *out of* it (from its start its pitch follows the curve; at the end of the
//! stretch it holds where the curve took it, and is back on its own pitch when it ends). The
//! lengths are kept on the anchor where the note starts (`shapes::NoteMark::slide_in`,
//! `slide_out`, beats), so they go wherever the note goes, as an accidental does.
//!
//! **What is heard** is a pitch bend on the track (see `soundcraft_mix::slides`): the curve's
//! pitch less its pitch where the note is read, sampled every [`STEP_TICKS`] (at most
//! [`MAX_BEATS`] a side, so a slide is never a flood of events), equal values once. The note is
//! the reference: at its reading point the bend is 0, so the note arrives on (or leaves from)
//! its own pitch without a jump. A bend past the track's range is held at it ([`Bends::clamped`]
//! says where). Bend is per track: another note sounding on the track meanwhile bends too.

use super::{mark_at, marked};
use crate::model::render::{ScaleMap, ShapeNote, degree_on};
use crate::model::shapes::{Pt, Shape};

/// A note's two sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlideSide {
    /// Before its start: sliding into it.
    In,
    /// From its start on: sliding out of it.
    Out,
}

impl SlideSide {
    pub fn index(self) -> usize {
        match self {
            SlideSide::In => 0,
            SlideSide::Out => 1,
        }
    }
}

/// What the slide handle's tip says where its slide meets another note.
pub const OVERLAP_TIP: &str = "another note sounds here: pitch bend is per track, so both notes will bend";
/// What the tip says where the curve goes past the bend range.
pub const CLAMP_TIP: &str = "past the bend range: the pitch holds at its edge";

/// The longest slide (beats).
pub const MAX_BEATS: f64 = 8.0;
/// How often a slide's bend is sampled (ticks): a 64th note.
pub const STEP_TICKS: i64 = soundcraft_time::TICKS_PER_QUARTER / 64;
const Q: f64 = soundcraft_time::TICKS_PER_QUARTER as f64;

/// The slide lengths (beats: into, out of) the note read at time `t` has (0: none).
pub fn slides_at(s: &Shape, t: f64) -> [f64; 2] {
    mark_at(s, t).map_or([0.0; 2], |m| [m.slide_in.unwrap_or(0.0), m.slide_out.unwrap_or(0.0)])
}

/// The same shape with the note read at time `t` given a slide of `len` beats on `side` (0 or
/// less: none; at most [`MAX_BEATS`]).
pub fn with_slide(s: &Shape, t: f64, side: SlideSide, len: f64) -> Shape {
    let v = (len > 1e-6).then(|| len.min(MAX_BEATS));
    marked(s, t, |m| match side {
        SlideSide::In => m.slide_in = v,
        SlideSide::Out => m.slide_out = v,
    })
}

/// The curve's pitch at time `t` (a MIDI pitch, fractional between the scale's lines).
pub fn curve_pitch(s: &Shape, scale: &ScaleMap, t: f64) -> Option<f64> {
    let d = degree_on(s, t)?;
    let lo = d.floor();
    let a = f64::from(scale.pitch(lo as i64)?);
    let b = scale.pitch(lo as i64 + 1).map_or(a, f64::from);
    Some(a + (b - a) * (d - lo))
}

/// A note's stretch on `side` in the shape's time (from, to), if it slides that way.
pub fn stretch(n: &ShapeNote, side: SlideSide) -> Option<(f64, f64)> {
    let on = n.onset() as f64 / Q + n.turn;
    let len = n.slide[side.index()];
    let span = match side {
        SlideSide::In => (on - len, on),
        SlideSide::Out => (on, on + len),
    };
    (len > 0.0).then_some(span)
}

/// A note's slide bend: its events (sounding ticks, cents off its pitch) and where it is held at
/// the range (shape time, from and to).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bends {
    pub events: Vec<(i64, i32)>,
    pub clamped: Vec<(f64, f64)>,
}

/// Note `n`'s bend over its slides on shape `s` (as it plays) in `scale`, within ±`range`
/// semitones (see the module notes): into it, from its start to its onset, arriving at 0; out
/// of it, from its onset, held at the stretch's end, 0 again where it ends. Nothing for a note
/// that does not slide.
pub fn bends(s: &Shape, n: &ShapeNote, scale: &ScaleMap, range: f64) -> Bends {
    let mut out = Bends::default();
    if n.slide == [0.0; 2] {
        return out;
    }
    let Some(home) = curve_pitch(s, scale, n.from) else { return out };
    let limit = (range.max(0.0) * 100.0).round() as i64;
    let mut held_from: Option<f64> = None;
    let sample = |out: &mut Bends, held_from: &mut Option<f64>, tick: i64| {
        let t = tick as f64 / Q + n.turn;
        let Some(p) = curve_pitch(s, scale, t) else { return };
        let cents = ((p - home) * 100.0).round() as i64;
        match (cents.abs() > limit, *held_from) {
            (true, None) => *held_from = Some(t),
            (false, Some(a)) => {
                out.clamped.push((a, t));
                *held_from = None;
            }
            _ => {}
        }
        out.events.push((tick, cents.clamp(-limit, limit) as i32));
    };
    let on = n.onset();
    for side in [SlideSide::In, SlideSide::Out] {
        let Some((a, b)) = stretch(n, side) else { continue };
        let (t0, t1) = (((a - n.turn) * Q).round() as i64, ((b - n.turn) * Q).round() as i64);
        let mut k = t0;
        while k < t1 {
            sample(&mut out, &mut held_from, k);
            k += STEP_TICKS;
        }
        sample(&mut out, &mut held_from, t1);
        if let Some(a) = held_from.take() {
            out.clamped.push((a, b));
        }
        if side == SlideSide::In {
            out.events.push((on, 0));
        }
    }
    if n.slide[1] > 0.0 {
        out.events.push((n.key.end(), 0));
    }
    out
}

/// A track's slide events from its notes' (each note's [`Bends::events`], the notes in time
/// order): in time order, at one tick the last said wins (a note sliding in where the one before
/// it lets go), a value said again dropped, but for each note's first (where it is struck: the
/// instrument plays a note struck with a slide without its glide).
pub fn merged(per_note: impl IntoIterator<Item = Vec<(i64, i32)>>) -> Vec<(i64, i32)> {
    let mut all: Vec<(i64, i32, bool)> = per_note.into_iter().flat_map(|v| v.into_iter().enumerate().map(|(k, (t, c))| (t, c, k == 0))).collect();
    all.sort_by_key(|e| e.0);
    let mut out: Vec<(i64, i32, bool)> = Vec::with_capacity(all.len());
    for e in all {
        match out.last_mut() {
            Some(l) if l.0 == e.0 => *l = (e.0, e.1, l.2 || e.2),
            _ => out.push(e),
        }
    }
    let mut kept: Vec<(i64, i32)> = Vec::with_capacity(out.len());
    for (t, c, first) in out {
        if first || kept.last().is_none_or(|l| l.1 != c) {
            kept.push((t, c));
        }
    }
    kept
}

/// A slide's stretch as the canvas draws it: the note handle (its place among those shown) and
/// side (0 into, 1 out of), the curve over it, the parts held at the range, and whether
/// another note sounds meanwhile.
#[derive(Clone, Debug, PartialEq)]
pub struct SlideMark {
    pub handle: usize,
    pub side: usize,
    pub pts: Vec<Pt>,
    pub clamped: Vec<Vec<Pt>>,
    pub warn: bool,
}

/// The points of the curve over `(a, b)` (shape time) as it shows (`turn` back), for drawing.
pub fn stretch_points(s: &Shape, (a, b): (f64, f64), turn: f64) -> Vec<Pt> {
    let n = (((b - a) * 32.0).ceil() as usize).clamp(2, 256);
    (0..=n)
        .filter_map(|i| {
            let t = a + (b - a) * i as f64 / n as f64;
            degree_on(s, t).map(|d| Pt::new(t - turn, d))
        })
        .collect()
}

/// The slide length a drag of note `n`'s handle on `side` to time `t` (shape time, as it
/// shows) asks for: how far it is from the note's onset that way, on the grid of `step` beats
/// (`free`: off it), within [`MAX_BEATS`]; 0 at or past the note.
pub fn dragged_len(n: &ShapeNote, side: SlideSide, t: f64, step: f64, free: bool) -> f64 {
    let on = n.onset() as f64 / Q;
    let d = match side {
        SlideSide::In => on - t,
        SlideSide::Out => t - on,
    };
    let d = if free || step <= 0.0 { d } else { (d / step).round() * step };
    if d <= 1e-6 { 0.0 } else { d.min(MAX_BEATS) }
}

/// Whether note `n`'s slides overlap another note (sounding ticks, start and end) of its
/// track: its stretches as it sounds, against `others` (the track's notes but itself).
pub fn overlaps(n: &ShapeNote, others: &[(i64, i64)]) -> [bool; 2] {
    let on = n.onset();
    let spans = [(n.key.start, on), (on, on + (n.slide[1] * Q).round() as i64)];
    let hit = |(a, b): (i64, i64)| b > a && others.iter().any(|(s, e)| *s < b && *e > a);
    [n.slide[0] > 0.0 && hit(spans[0]), n.slide[1] > 0.0 && hit(spans[1])]
}

#[cfg(test)]
mod tests;
