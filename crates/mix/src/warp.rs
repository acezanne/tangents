//! Time warp (tangents fork): a track's curve of how much later or earlier than written its
//! clip notes sound, and [`note_ticks`], the one function that says where a warped note sounds:
//! live playback, bounces, the arrangement's MIDI and the editors' marks all ask it.
//!
//! A runtime map of time like the swing (see `swing`), not part of the session: notes stay where
//! they are written. The curve is an **offset** (ticks, 0: on the grid), not a speed, so a track
//! never drifts. It is added after the swing: a note written at `t` sounds at
//! `swung(t) + offset(t)`. A track has a curve for all its notes and curves for single pitches
//! (a drum row's), which play **instead** of the track's.
//!
//! **Kept in order.** Whatever the curve does, notes of one pitch sound in the order they are
//! written, a little apart (a [`APART`]th of their written distance at least). Only the notes
//! there are count, not the curve between them, so a jump in the curve on a grid line leaves
//! the notes on the grid exactly where it says.
//!
//! **Kept inside.** Time does not cross the [`Warps`]' cuts (the arrangement's ends and a loop
//! region's) nor a part window's ends: near one, an offset towards it takes at most half of the
//! way there. So a loop stays seamless, each pass plays every note once, and none is squeezed
//! to nothing.
//!
//! **Ends** are mapped as starts are, so lengths warp too; a note keeps at least [`MIN_TICKS`]
//! (its own length, if shorter) and never reaches into the next one of its pitch it did not
//! already overlap.

use soundcraft_midi::Note;
use soundcraft_model::TrackId;
use std::sync::Arc;

/// Two notes of a pitch stay this part of their written distance apart.
pub const APART: f64 = 32.0;
/// The least a note's length is warped to (ticks: a 64th).
pub const MIN_TICKS: f64 = 60.0;

/// Offsets (ticks, late positive) at ticks of the timeline, straight between them, held past the
/// ends.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WarpCurve {
    knots: Vec<(i64, f32)>,
    most: f64,
}

impl WarpCurve {
    /// From knots in order of their ticks (values that are no numbers count as 0).
    pub fn new(knots: impl IntoIterator<Item = (i64, f32)>) -> WarpCurve {
        let knots: Vec<(i64, f32)> = knots.into_iter().map(|(t, v)| (t, if v.is_finite() { v } else { 0.0 })).collect();
        let most = knots.iter().map(|k| f64::from(k.1.abs())).fold(0.0, f64::max);
        WarpCurve { knots, most }
    }

    /// Nothing moves.
    pub fn is_flat(&self) -> bool {
        self.most == 0.0
    }

    /// The offset at tick `t`.
    pub fn at(&self, t: f64) -> f64 {
        let i = self.knots.partition_point(|k| k.0 as f64 <= t);
        let after = self.knots.get(i);
        match (i.checked_sub(1).and_then(|i| self.knots.get(i)), after) {
            (Some(a), Some(b)) => f64::from(a.1) + f64::from(b.1 - a.1) * (t - a.0 as f64) / (b.0 - a.0) as f64,
            (Some(k), None) | (None, Some(k)) => f64::from(k.1),
            (None, None) => 0.0,
        }
    }
}

/// The tracks' curves. A table that is never changed: a new one is handed over for each change.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Warps {
    /// The ticks time does not cross, in order.
    cuts: Vec<i64>,
    /// Whose, for which pitch (none: all without one of their own).
    curves: Vec<(TrackId, Option<u8>, Arc<WarpCurve>)>,
}

impl Warps {
    pub fn new(mut cuts: Vec<i64>, curves: Vec<(TrackId, Option<u8>, Arc<WarpCurve>)>) -> Warps {
        cuts.sort_unstable();
        cuts.dedup();
        Warps { cuts, curves }
    }

    /// Nothing moves on any track.
    pub fn is_flat(&self) -> bool {
        self.curves.iter().all(|c| c.2.is_flat())
    }

    /// `track`'s warp (none: nothing of it moves).
    pub fn of(&self, track: TrackId) -> Option<TrackWarp<'_>> {
        let most = self.curves.iter().filter(|c| c.0 == track).map(|c| c.2.most).fold(0.0, f64::max);
        (most > 0.0).then_some(TrackWarp { table: self, track, most })
    }
}

/// A track's warp.
#[derive(Clone, Copy, Debug)]
pub struct TrackWarp<'a> {
    table: &'a Warps,
    track: TrackId,
    most: f64,
}

impl<'a> TrackWarp<'a> {
    /// The curve notes of `pitch` play by (none given: the whole track's), if it moves any.
    fn curve(&self, pitch: Option<u8>) -> Option<&'a WarpCurve> {
        let of = |p: Option<u8>| self.table.curves.iter().find(|c| c.0 == self.track && c.1 == p);
        pitch.and_then(|p| of(Some(p))).or_else(|| of(None)).map(|c| &*c.2).filter(|c| !c.is_flat())
    }

    /// How far (ticks) a note's start or end can be from where it is written, either way (the
    /// order kept included, the swing not).
    pub fn reach(&self) -> i64 {
        (self.most * (1.0 + 8.0 / APART)).ceil() as i64 + 8
    }
}

/// How a track's clip notes play around the grid: its swing, then its warp.
#[derive(Clone, Copy, Debug, Default)]
pub struct Groove<'a> {
    pub swing: f64,
    pub warp: Option<TrackWarp<'a>>,
}

/// No bounds but the table's cuts.
pub const OPEN: (i64, i64) = (i64::MIN, i64::MAX);

impl Groove<'_> {
    /// Where a note of `pitch` written at `tick` sounds (ticks), by itself (see [`note_ticks`]
    /// for the order kept among notes).
    pub fn onset(&self, pitch: Option<u8>, tick: f64) -> f64 {
        self.sounds(pitch, tick, OPEN, false)
    }

    /// [`Groove::onset`] within `lo..hi`; `end`: a note's end, which belongs to what is before it.
    fn sounds(&self, pitch: Option<u8>, tick: f64, (lo, hi): (i64, i64), end: bool) -> f64 {
        let s = super::swung_tick(tick, self.swing);
        let Some((w, c)) = self.warp.and_then(|w| Some((w, w.curve(pitch)?))) else { return s };
        let off = c.at(tick);
        if off == 0.0 {
            return s;
        }
        let cuts = &w.table.cuts;
        let i = cuts.partition_point(|x| if end { (*x as f64) < tick } else { *x as f64 <= tick });
        let lo = i.checked_sub(1).and_then(|i| cuts.get(i)).map_or(lo, |x| lo.max(*x));
        let hi = cuts.get(i).map_or(hi, |x| hi.min(*x));
        let mut at = s + off;
        if off < 0.0 && lo != i64::MIN {
            at = at.max(s - (s - lo as f64).max(0.0) / 2.0);
        }
        if off > 0.0 && hi != i64::MAX {
            at = at.min(s + (hi as f64 - s).max(0.0) / 2.0);
        }
        at
    }

    /// The whole tick a note of `pitch` is written at to sound at tick `at`, or as near to it as
    /// it can (of several, the nearest to `at`): the inverse of [`Groove::onset`] for the warp.
    /// Without a warp `at` itself (the swing is not undone: what is played stays as played).
    pub fn written(&self, pitch: Option<u8>, at: i64) -> i64 {
        let Some(w) = self.warp.filter(|w| w.curve(pitch).is_some()) else { return at };
        let off = |t: i64| (self.onset(pitch, t as f64) - at as f64).abs();
        let reach = w.reach() + if self.swing > 0.0 { soundcraft_time::TICKS_PER_QUARTER / 8 } else { 0 };
        let mut best = (at, off(at));
        for d in 1..=reach {
            for t in [at - d, at + d] {
                let o = off(t);
                if t >= 0 && o + 1e-6 < best.1 {
                    best = (t, o);
                }
            }
        }
        best.0
    }
}

/// Where note `n` sounds and ends (timeline ticks, between whole ones): `notes` are its clip's as
/// written, sorted by start, `idx` its place among them; `n` as it plays (moved, its length
/// changed), from the clip's first tick `base`; within `bounds` (timeline ticks). Pure; nothing
/// is allocated.
pub fn note_ticks(g: &Groove<'_>, (notes, idx): (&[Note], usize), n: &Note, base: i64, bounds: (i64, i64)) -> (f64, f64) {
    let Some(n0) = notes.get(idx) else {
        let on = base.saturating_add(n.start) as f64;
        return (g.onset(Some(n.pitch), on), g.onset(Some(n.pitch), on + n.length as f64));
    };
    let shift = base.saturating_add(n.start - n0.start);
    let pitch = Some(n0.pitch);
    let on = kept(g, notes, idx, shift, bounds);
    let off_tick = base.saturating_add(n.start).saturating_add(n.length);
    let mut off = g.sounds(pitch, off_tick as f64, bounds, true).max(on + MIN_TICKS.min(n.length as f64));
    // Nor past the end it was before.
    let ends = g.warp.map_or(&[][..], |w| &w.table.cuts).iter().copied().chain([bounds.1]);
    off = ends.filter(|c| *c >= off_tick).fold(off, |off, c| off.min(c as f64));
    // Not into the next note of its pitch, if it was not already.
    let from = notes.partition_point(|x| shift.saturating_add(x.start) < off_tick).max(idx + 1);
    let near = |x: &&Note| ((shift.saturating_add(x.start) - off_tick) as f64) <= window(g);
    if let Some(k) = notes[from.min(notes.len())..].iter().take_while(near).position(|x| x.pitch == n0.pitch) {
        off = off.min(kept(g, notes, from + k, shift, bounds));
    }
    (on, off.max(on))
}

/// Where a hit of `pitch` at tick `t` sounds and its end `len` later, after the hits of its pitch
/// at `before` (ticks, any order): for a drum variation's, which are no notes of a clip.
pub(crate) fn hit_ticks(g: &Groove<'_>, pitch: u8, t: i64, len: i64, before: impl Iterator<Item = i64>) -> (f64, f64) {
    let on = |x: i64| g.onset(Some(pitch), x as f64);
    let at = before.filter(|x| *x < t).map(|x| on(x) + (t - x) as f64 / APART).fold(on(t), f64::max);
    (at, on(t.saturating_add(len)).max(at + MIN_TICKS.min(len as f64)))
}

/// How far apart (ticks) two notes can be written that the groove brings together.
fn window(g: &Groove<'_>) -> f64 {
    // (Swung, time runs at half its speed at the slowest.)
    let most = g.warp.map_or(0.0, |w| w.most);
    if g.swing > 0.0 { 4.5 * most } else { 2.25 * most }
}

/// Where note `idx` starts: where the curve puts it, but after the notes of its pitch before it.
fn kept(g: &Groove<'_>, notes: &[Note], idx: usize, shift: i64, bounds: (i64, i64)) -> f64 {
    let Some(n) = notes.get(idx) else { return 0.0 };
    let at = |x: &Note| shift.saturating_add(x.start);
    let t = at(n);
    // Nothing before the last cut comes past it.
    let cut = g.warp.map_or(i64::MIN, |w| w.table.cuts.iter().copied().filter(|c| *c <= t).max().unwrap_or(i64::MIN)).max(bounds.0);
    let near = window(g);
    let before = notes[..idx].iter().rev().take_while(|x| (t - at(x)) as f64 <= near && at(x) >= cut);
    let of = before.filter(|x| x.pitch == n.pitch && x.start < n.start);
    let apart = |x: &Note| g.sounds(Some(n.pitch), at(x) as f64, bounds, false) + (t - at(x)) as f64 / APART;
    of.map(apart).fold(g.sounds(Some(n.pitch), t as f64, bounds, false), f64::max)
}

#[cfg(test)]
mod tests;
