//! How far a chosen chord re-pitches what plays: the transposition depth (see `model::chords`
//! for the maps it scales).
//!
//! At 100 % every note goes where the chord's maps put it; at 0 % none does. Between, each note
//! the maps would move has a **threshold** in (0, 100] and has moved once the depth reaches it.
//! [`thresholds`] is a pure function of the notes, where they land and the bar: no randomness, no
//! memory of the depths before, so any depth (one a moment, some day) always gives the same notes.
//! The order: by the chord tone a note lands on ([`Landing`]: root, fifth, third, the others),
//! then the lowest voice at its start first, then the stronger place in the bar, then the longer
//! note. The thresholds are the ranks in that order, spread evenly over the range.
//!
//! The player holds the thresholds and decides as each note starts, by the depth then (it can be
//! automated); a note already sounding stays where it began.
//!
//! **Velocity dimming** (`soundcraft_mix::dimming`, optional): a note about to move plays quieter the nearer
//! the depth is to its threshold, and once moved comes back to its own velocity. Stored
//! velocities never change.
//!
//! What plays is a [`Voiced`]: maps for every pitch, and the thresholds under them
//! (`soundcraft_mix::NoteSounds`).

use crate::model::chords::Maps;
use serde::{Deserialize, Serialize};
use soundcraft_mix::{FULL_GAIN, NoteSound, NoteSounds, PitchDepth, PitchMap};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::Arc;

/// Every note moves.
pub const FULL: f32 = soundcraft_mix::FULL_DEPTH;

/// The depth and its dimming, as the chord field stores them (absent: 100 %, off).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Depth {
    /// Percent (none: 100).
    #[serde(rename = "depth", skip_serializing_if = "Option::is_none")]
    pub amount: Option<f32>,
    #[serde(rename = "depth_dim", skip_serializing_if = "std::ops::Not::not")]
    pub dim: bool,
}

impl Depth {
    /// Percent, 0 to 100.
    pub fn percent(&self) -> f32 {
        self.amount.filter(|a| a.is_finite()).map_or(FULL, |a| a.clamp(0.0, FULL))
    }

    /// As the player reads it.
    pub fn now(&self) -> PitchDepth {
        PitchDepth { percent: self.percent(), dim: self.dim }
    }

    /// The depth at `percent`, whole percents (100: none stored).
    pub fn at(self, percent: f32) -> Depth {
        let p = percent.clamp(0.0, FULL).round();
        Depth { amount: (p < FULL).then_some(p), ..self }
    }
}

/// The chord tone a note lands on, in the order they move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Landing {
    Root,
    Fifth,
    Third,
    /// The seventh, the other chord tones, and scale notes outside the chord (the shift rule).
    Other,
}

impl Landing {
    /// What `pitch` is in the chord whose notes are `full` (pitch classes, root first). A
    /// diminished or raised fifth is the fifth of a chord without a plain one; a minor third
    /// beside a major one is an added tone.
    pub fn of(pitch: u8, full: &[u8]) -> Landing {
        let Some(root) = full.first() else { return Landing::Other };
        let above = |p: u8| (p % 12 + 12 - root % 12) % 12;
        let has = |i: u8| full.iter().any(|p| above(*p) == i);
        match above(pitch) {
            0 => Landing::Root,
            7 => Landing::Fifth,
            i @ (6 | 8) if has(i) && !has(7) => Landing::Fifth,
            4 => Landing::Third,
            3 if !has(4) => Landing::Third,
            _ => Landing::Other,
        }
    }

    /// The threshold of a pitch with no note to rank (a key played live): its group's end, the
    /// four sharing the range evenly.
    pub fn threshold(self) -> u8 {
        match self {
            Landing::Root => 25,
            Landing::Fifth => 50,
            Landing::Third => 75,
            Landing::Other => 100,
        }
    }
}

/// A note for [`thresholds`]: when it sounds (ticks in the arrangement), the pitch it has without
/// the chord, and, when the chord moves it, what it lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Voice {
    pub at: i64,
    pub length: i64,
    pub pitch: u8,
    pub lands: Option<Landing>,
}

/// How strong a place in the bar is: 0 its start, 1 a beat, 2 half a beat, 3 anything else (a
/// played note a hair off counts as on it).
fn place(at: i64, beat: i64, bar: i64) -> u8 {
    let (beat, bar) = (beat.max(1), bar.max(1));
    let near = beat / 16;
    let on = |every: i64| (at + near).rem_euclid(every.max(1)) <= 2 * near;
    if on(bar) {
        0
    } else if on(beat) {
        1
    } else if on(beat / 2) {
        2
    } else {
        3
    }
}

/// Of `voices`, which are the lowest sounding when they start.
fn lowest(voices: &[Voice]) -> Vec<bool> {
    let mut order: Vec<usize> = (0..voices.len()).collect();
    order.sort_by_key(|i| voices[*i].at);
    let mut out = vec![false; voices.len()];
    // The notes sounding, the lowest on top: (pitch, end).
    let mut heap: BinaryHeap<Reverse<(u8, i64)>> = BinaryHeap::new();
    for same in order.chunk_by(|a, b| voices[*a].at == voices[*b].at) {
        let now = voices[same[0]].at;
        heap.extend(same.iter().map(|i| Reverse((voices[*i].pitch, now + voices[*i].length.max(1)))));
        while heap.peek().is_some_and(|n| n.0.1 <= now) {
            heap.pop();
        }
        let low = heap.peek().map_or(0, |n| n.0.0);
        for i in same {
            out[*i] = voices[*i].pitch <= low;
        }
    }
    out
}

/// Each voice's threshold (none: the chord does not move it), in bars of `bar` ticks and beats
/// of `beat`: see the module notes. Ties go by time, pitch, then the order given.
pub fn thresholds(voices: &[Voice], beat: i64, bar: i64) -> Vec<Option<f32>> {
    let low = lowest(voices);
    let mut moved: Vec<_> = voices
        .iter()
        .enumerate()
        .filter_map(|(i, v)| Some((v.lands?, !low[i], place(v.at, beat, bar), Reverse(v.length), v.at, v.pitch, i)))
        .collect();
    moved.sort_unstable();
    let mut out = vec![None; voices.len()];
    let n = moved.len() as f32;
    for (rank, m) in moved.iter().enumerate() {
        out[m.6] = Some(FULL * (rank + 1) as f32 / n);
    }
    out
}

/// What a track's notes sound at: by the maps, at a depth by the thresholds in the table.
#[derive(Clone, Debug, PartialEq)]
pub struct Voiced {
    /// All of the chord applied (with no table: what plays, whatever the depth).
    pub maps: Maps,
    /// Each note's threshold (see `soundcraft_mix::NoteSounds`).
    pub notes: Option<Arc<NoteSounds>>,
    /// The same notes where the roll shows them, for a part whose window shows elsewhere than
    /// it is written (see `model::part_view`).
    pub shown: Option<Arc<NoteSounds>>,
    /// The depth it is read at (the player reads its own as each note starts).
    pub depth: PitchDepth,
}

impl From<Maps> for Voiced {
    fn from(maps: Maps) -> Voiced {
        Voiced { maps, notes: None, shown: None, depth: PitchDepth::default() }
    }
}

impl Voiced {
    pub fn is_identity(&self) -> bool {
        self.notes.is_none() && self.maps.is_identity()
    }

    /// The same playing at depth `d` whatever the player's is.
    pub fn at_depth(self, d: PitchDepth) -> Voiced {
        let own = |n: Arc<NoteSounds>| Arc::new(Arc::unwrap_or_clone(n).at_depth(d));
        Voiced { notes: self.notes.map(own), shown: self.shown.map(own), ..self }
    }

    /// Whether the player is told the same by both (it has the depth apart).
    pub fn same_told(&self, other: &Voiced) -> bool {
        self.maps == other.maps && self.notes == other.notes
    }

    /// What it is drawn by, as a number (equal: drawn the same), for a cached drawing.
    pub fn drawn(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.maps.weak, self.maps.strong).hash(&mut h);
        if let Some(t) = self.shown.as_ref().or(self.notes.as_ref()) {
            (t.base().weak, t.base().strong, t.limits().weak, t.limits().strong, self.depth.percent.to_bits()).hash(&mut h);
            for n in t.notes() {
                (n.start, n.pitch, n.was, n.to, n.limit.to_bits()).hash(&mut h);
            }
        }
        h.finish()
    }

    /// The pitch the note shown at `pitch`, `start` and `length` sounds at (see `Maps::heard`).
    pub fn heard(&self, pitch: u8, start: i64, length: i64) -> u8 {
        let full = self.maps.heard(pitch, start, length);
        let Some(table) = self.shown.as_ref().or(self.notes.as_ref()) else { return full };
        table.sound((pitch, Some(start)), Maps::strong(start, length), full, self.depth).0
    }

    /// The pitch and gain (per mille) of the clip note written at `pitch` and `start`, as the
    /// player plays it at depth `d`.
    pub fn played(&self, pitch: u8, start: i64, strong: bool, d: PitchDepth) -> (u8, u16) {
        let i = usize::from(pitch & 0x7F);
        let full = if strong { self.maps.strong[i] } else { self.maps.weak[i] };
        self.notes.as_ref().map_or((full, FULL_GAIN), |n| n.sound((pitch, Some(start)), strong, full, d))
    }
}

/// A clip note a chord may move: where it is written, where the roll shows it, when it sounds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipNote {
    pub start: i64,
    pub pitch: u8,
    pub length: i64,
    pub at: i64,
    pub shown: Vec<i64>,
}

/// A track for [`voiced`]: its notes, its maps without the chord and with all of it, and the
/// chord's notes (pitch classes, root first).
#[derive(Clone, Debug)]
pub struct Track {
    pub notes: Vec<ClipNote>,
    pub base: Maps,
    pub full: Maps,
    pub chord: Vec<u8>,
}

/// What each of `tracks` plays at `depth`, ranked together (see the module notes). At 100 % the
/// full maps, at 0 % the ones without the chord, and no thresholds; but with a depth that `moves`
/// (automated) the thresholds always.
pub fn voiced(tracks: &[Track], depth: &Depth, moves: bool, beat: i64, bar: i64) -> Vec<Voiced> {
    let d = depth.percent();
    if d >= FULL && !moves {
        return tracks.iter().map(|t| t.full.into()).collect();
    }
    if d <= 0.0 && !moves {
        return tracks.iter().map(|t| t.base.into()).collect();
    }
    let voices: Vec<Voice> = tracks
        .iter()
        .flat_map(|t| {
            t.notes.iter().map(|n| {
                let (was, will) = (t.base.heard(n.pitch, n.start, n.length), t.full.heard(n.pitch, n.start, n.length));
                Voice { at: n.at, length: n.length, pitch: was, lands: (was != will).then(|| Landing::of(will, &t.chord)) }
            })
        })
        .collect();
    let mut limits = thresholds(&voices, beat, bar).into_iter();
    tracks
        .iter()
        .map(|t| {
            let (mut notes, mut shown) = (Vec::new(), Vec::new());
            for (n, limit) in t.notes.iter().zip(limits.by_ref()) {
                let Some(limit) = limit else { continue };
                let by = |m: &Maps| m.heard(n.pitch, n.start, n.length);
                let s = NoteSound { start: n.start, pitch: n.pitch, was: by(&t.base), to: by(&t.full), limit };
                notes.push(s);
                shown.extend(n.shown.iter().map(|start| NoteSound { start: *start, ..s }));
            }
            let elsewhere = shown != notes;
            let table = |n: Vec<NoteSound>| Arc::new(NoteSounds::new(mixed(&t.base), unranked(t), n));
            let some = t.full != t.base;
            Voiced { maps: t.full, notes: some.then(|| table(notes)), shown: (some && elsewhere).then(|| table(shown)), depth: depth.now() }
        })
        .collect()
}

/// `t`'s thresholds for what has no rank (keys played live), by written pitch: each moves by what
/// it lands on alone.
fn unranked(t: &Track) -> PitchMap {
    let of = |full: &[u8; 128]| -> [u8; 128] { std::array::from_fn(|p| Landing::of(full[p], &t.chord).threshold()) };
    PitchMap { weak: of(&t.full.weak), strong: of(&t.full.strong) }
}

/// `m` as the player takes it.
pub fn mixed(m: &Maps) -> PitchMap {
    PitchMap { weak: m.weak, strong: m.strong }
}

#[cfg(test)]
mod tests;
