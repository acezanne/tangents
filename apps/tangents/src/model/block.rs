//! Block chords: a box drawn on the canvas that plays a chord. Its bottom edge is the lowest
//! note, its top edge the highest, and `steps` notes lie evenly between them, each on the
//! nearest line of the scale (two that land on one line are one note). Its left and right edges
//! are where the notes start and end.
//!
//! A block made from a chord (dropped from the chord panel) holds that chord's pitches instead
//! ([`Held`]): moved up or down it plays them moved by as many semitones as its bottom line
//! moved, so the chord keeps its quality; stretched in pitch or given another number of steps it
//! becomes an ordinary block again.
//!
//! **Turning** a block leans it: its left and right edges tilt (a parallelogram), and each note
//! starts where its row meets the leading edge and ends where it meets the trailing one, so every
//! note keeps the block's length and its pitch. Leaning right (`skew` > 0, beats per degree)
//! plays the low notes first, an up-arpeggio; leaning left the high notes first. The first note
//! always starts at `t0`. A turn is made on the screen (see [`Block::turned`]) and snaps softly
//! to upright.
//!
//! **Roll** is a strum on top of that: each note after the first starts `roll` grid steps later
//! than the one before (the lowest first; negative: from the highest down), its end where it was.
//!
//! **Voices**: an inner note (not the bottom or the top) dragged up or down keeps its own place
//! (see [`Voice`] and the `voices` module): where it is between the bottom and the top, so it
//! keeps its place in the box when the box is moved or stretched, on the nearest line again.
//!
//! The block's notes are worked out here, pure: its left and right edges are put on the grid as
//! every shape's notes are; the lean and the roll are not (an arpeggio between the lines).

use crate::model::grid::Steps;
use crate::model::notes::NoteKey;
use crate::model::render::ScaleMap;
use crate::model::shapes::{Anchor, Pt};
use crate::model::transform::Affine;
use serde::{Deserialize, Serialize};
use soundcraft_time::TICKS_PER_QUARTER;

/// Notes between the top and the bottom of a new block, and the most a block can have.
pub const STEPS_DEFAULT: u8 = 2;
pub const STEPS_MAX: u8 = 8;
/// The roll's range (grid steps from one note to the next, either way).
pub const ROLL_MAX: f32 = 1.0;
/// The most a block turns either way (degrees, on the screen), and how near upright it snaps
/// there.
pub const TURN_MAX: f64 = 70.0;
pub const TURN_SNAP: f64 = 4.0;

/// The pitches of a block made from a chord, as they sound while its bottom edge is at degree
/// `at`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Held {
    pub pitches: Vec<u8>,
    pub at: f64,
}

/// A block chord (see the module notes): its box in canvas space (beats, degrees), its steps,
/// lean and roll, and the chord it holds, if made from one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub t0: f64,
    pub t1: f64,
    pub d0: f64,
    pub d1: f64,
    #[serde(default = "steps_default")]
    pub steps: u8,
    /// The lean: beats per degree (0: upright).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub skew: f64,
    /// The strum: grid steps from one note to the next (-1 … 1).
    #[serde(default, skip_serializing_if = "is_zero32")]
    pub roll: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chord: Option<Held>,
    /// The inner voices' own places, the lowest inner voice first (none: evenly spaced, or the
    /// held chord's tone). See [`Voice`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub voices: Vec<Option<Voice>>,
}

/// An inner voice moved by hand: where it is between the block's bottom (0) and top (1), and
/// whether it is off the scale's lines (`free`: on the nearest semitone instead).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    pub at: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub free: bool,
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn steps_default() -> u8 {
    STEPS_DEFAULT
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn is_zero32(v: &f32) -> bool {
    *v == 0.0
}

/// A note of a block as drawn: its pitch, the degree its row is on (between lines for a pitch
/// off the scale), where it starts and ends (beats).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub pitch: u8,
    pub degree: f64,
    pub from: f64,
    pub to: f64,
}

/// The degree pitch `p` sits at in `scale`: its line, or between the lines around it.
pub fn degree_at(scale: &ScaleMap, p: u8) -> f64 {
    if let Some(d) = scale.degree_of(p) {
        return d as f64;
    }
    // The scale's note under it, and the next one up.
    let below = (1..12u8).find_map(|k| p.checked_sub(k).and_then(|q| scale.degree_of(q).map(|d| (q, d))));
    let Some((q, d)) = below else { return 0.0 };
    let next = scale.pitch(d + 1).unwrap_or(q.saturating_add(1));
    let span = f64::from(next.saturating_sub(q).max(1));
    d as f64 + f64::from(p - q) / span
}

impl Block {
    /// A block from corner `a` to corner `b` (any two opposite ones).
    pub fn new(a: Pt, b: Pt) -> Block {
        Block { t0: a.t.min(b.t), t1: a.t.max(b.t), d0: a.d.min(b.d), d1: a.d.max(b.d), steps: STEPS_DEFAULT, skew: 0.0, roll: 0.0, chord: None, voices: Vec::new() }
    }

    /// A block holding `pitches` (any order) from `t0` to `t1`, its box from the lowest to the
    /// highest in `scale`.
    pub fn of_chord(t0: f64, t1: f64, pitches: &[u8], scale: &ScaleMap) -> Block {
        let mut p = pitches.to_vec();
        p.sort_unstable();
        p.dedup();
        let lo = p.first().map_or(0.0, |x| degree_at(scale, *x));
        let hi = p.last().map_or(lo, |x| degree_at(scale, *x));
        let steps = u8::try_from(p.len().saturating_sub(2)).unwrap_or(STEPS_MAX).min(STEPS_MAX);
        Block { t0, t1, d0: lo, d1: hi, steps, skew: 0.0, roll: 0.0, chord: Some(Held { pitches: p, at: lo }), voices: Vec::new() }
    }

    /// How far after the leading edge's earliest point row `y` starts (beats, never negative).
    pub fn off(&self, y: f64) -> f64 {
        self.skew.max(0.0) * (y - self.d0) + (-self.skew).max(0.0) * (self.d1 - y)
    }

    /// Its corners: bottom left, bottom right, top right, top left.
    pub fn corners(&self) -> [Pt; 4] {
        let (b, t) = (self.off(self.d0), self.off(self.d1));
        [Pt::new(self.t0 + b, self.d0), Pt::new(self.t1 + b, self.d0), Pt::new(self.t1 + t, self.d1), Pt::new(self.t0 + t, self.d1)]
    }

    /// Its outline as a closed path of corners (the shape's points: picked, boxed and drawn).
    pub fn outline(&self) -> Vec<Anchor> {
        let c = self.corners();
        [c[0], c[1], c[2], c[3], c[0]].into_iter().map(Anchor::corner).collect()
    }

    /// Its pitches, low to high, in `scale` (see the module notes): its voices' (see
    /// [`Block::voice_pitches`]), each once.
    pub fn pitches(&self, scale: &ScaleMap) -> Vec<u8> {
        let mut out: Vec<u8> = self.voice_pitches(scale).into_iter().flatten().collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The degree each pitch's row is on: its line (a step's), or where it sits (a held one).
    fn row_degree(&self, scale: &ScaleMap, p: u8) -> f64 {
        degree_at(scale, p)
    }

    /// The roll's delay of note `i` of `n` (low to high), in grid steps.
    fn rolled(&self, i: usize, n: usize) -> f64 {
        let r = f64::from(self.roll.clamp(-ROLL_MAX, ROLL_MAX));
        if r >= 0.0 { r * i as f64 } else { -r * (n.saturating_sub(1) - i) as f64 }
    }

    /// Its notes as drawn (the box as it is, the grid step `step` beats for the roll).
    pub fn rows(&self, scale: &ScaleMap, step: f64) -> Vec<Row> {
        self.rows_from(scale, step, self.t0, self.t1)
    }

    fn rows_from(&self, scale: &ScaleMap, step: f64, t0: f64, t1: f64) -> Vec<Row> {
        let pitches = self.pitches(scale);
        let n = pitches.len();
        let least = ((t1 - t0) / 4.0).max(1e-3);
        pitches
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let degree = self.row_degree(scale, *p);
                let off = self.off(degree.clamp(self.d0.min(self.d1), self.d1.max(self.d0)));
                let to = t1 + off;
                let from = (t0 + off + self.rolled(i, n) * step).min(to - least);
                Row { pitch: *p, degree, from, to }
            })
            .collect()
    }

    /// Its notes in `scale` on grid `steps`, in an arrangement `total` ticks long: its left and
    /// right edges on the grid, the lean and the roll as they are; cut at the arrangement's ends.
    pub fn notes(&self, scale: &ScaleMap, steps: Steps, total: i64) -> Vec<NoteKey> {
        let q = TICKS_PER_QUARTER as f64;
        let a = steps.snap((self.t0 * q).round() as i64);
        let mut b = steps.snap((self.t1 * q).round() as i64);
        if b <= a {
            b = a + steps.len(steps.index(a));
        }
        let rows = self.rows_from(scale, steps.beats(), a as f64 / q, b as f64 / q);
        let mut out: Vec<NoteKey> = rows
            .into_iter()
            .filter_map(|r| {
                let start = ((r.from * q).round() as i64).max(0);
                let end = ((r.to * q).round() as i64).min(total);
                (end > start && start < total).then_some(NoteKey { pitch: r.pitch, start, length: end - start })
            })
            .collect();
        out.sort();
        out
    }

    /// Moved by `dt` beats and `dd` degrees.
    pub fn shifted(&self, dt: f64, dd: f64) -> Block {
        Block { t0: self.t0 + dt, t1: self.t1 + dt, d0: self.d0 + dd, d1: self.d1 + dd, ..self.clone() }
    }

    /// With `n` steps (an ordinary block again, if it held a chord). Moved voices go to the
    /// nearest of the new steps (see [`voices::regrouped`]).
    pub fn with_steps(&self, n: u8) -> Block {
        let n = n.min(STEPS_MAX);
        let voices = if usize::from(n) == self.inner() { self.voices.clone() } else { voices::regrouped(&self.voices, usize::from(n)) };
        Block { steps: n, chord: None, voices, ..self.clone() }
    }

    /// Through the canvas map `m`: stretched, mirrored and slid (a horizontal skew leans it); a
    /// map that turns or skews it up or down only moves it (its middle goes where the map takes
    /// it). Stretched or mirrored in pitch, a held chord becomes ordinary steps.
    pub fn mapped(&self, m: &Affine) -> Block {
        if m.b.abs() > 1e-12 || m.a.abs() < 1e-12 || m.d.abs() < 1e-12 {
            let mid = Pt::new((self.t0 + self.t1) / 2.0 + self.off((self.d0 + self.d1) / 2.0), (self.d0 + self.d1) / 2.0);
            let (t, d) = m.apply(mid.t, mid.d);
            return self.shifted(t - mid.t, d - mid.d);
        }
        let (y0, y1) = (m.d * self.d0 + m.f, m.d * self.d1 + m.f);
        let (nd0, nd1) = (y0.min(y1), y0.max(y1));
        let back = |y: f64| (y - m.f) / m.d;
        // The new leading edge where the old rows went: the old trailing one when time runs back.
        let lead = |y: f64| {
            let t = if m.a > 0.0 { self.t0 + self.off(y) } else { self.t1 + self.off(y) };
            m.a * t + m.c * y + m.e
        };
        let (lb, lt) = (lead(back(nd0)), lead(back(nd1)));
        let skew = if nd1 - nd0 > 1e-9 { (lt - lb) / (nd1 - nd0) } else { 0.0 };
        let t0 = lb.min(lt);
        let width = (self.t1 - self.t0) * m.a.abs();
        let pitch_kept = (m.d - 1.0).abs() < 1e-9;
        let (steps, chord) = match (&self.chord, pitch_kept) {
            (Some(h), true) => (self.steps, Some(Held { at: h.at + m.f, ..h.clone() })),
            (Some(h), false) => (u8::try_from(h.pitches.len().saturating_sub(2)).unwrap_or(STEPS_MAX).min(STEPS_MAX), None),
            (None, _) => (self.steps, None),
        };
        // Mirrored in pitch: the voices' order turns over with the box.
        let voices = if m.d < 0.0 { self.voices_mirrored() } else { self.voices.clone() };
        Block { t0, t1: t0 + width, d0: nd0, d1: nd1, skew, steps, chord, voices, ..self.clone() }
    }

    /// Its turn on a screen of `aspect` (points per degree over points per beat), in degrees:
    /// clockwise (an up-arpeggio) positive.
    pub fn angle(&self, aspect: f64) -> f64 {
        if aspect <= 0.0 {
            return 0.0;
        }
        (self.skew / aspect).atan().to_degrees()
    }

    /// Turned to `angle` degrees on a screen of `aspect` (see [`Block::angle`]): within
    /// [`TURN_MAX`], upright within [`TURN_SNAP`]. Its first note stays where it starts.
    pub fn turned(&self, angle: f64, aspect: f64) -> Block {
        let a = if angle.abs() < TURN_SNAP { 0.0 } else { angle.clamp(-TURN_MAX, TURN_MAX) };
        Block { skew: a.to_radians().tan() * aspect.max(0.0), ..self.clone() }
    }
}

mod voices;
pub use voices::regrouped;

#[cfg(test)]
mod tests;
