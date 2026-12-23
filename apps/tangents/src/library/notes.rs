//! A library file's notes, as the room's reader reads them (`soundcraft_midi::read_smf_lenient`,
//! the MIDI file drop's): every note but channel 10's (the drums), each with its part (a track
//! and channel pair, as urtext's reader groups them), in ticks of the reader's resolution; and
//! from them the piece's [`Info`] (its length in seconds by its tempo map, its picture).

use super::{Info, SHAPE_BYTES, SHAPE_H, SHAPE_W};
use soundcraft_midi::PPQ;

/// The General MIDI drum channel (0-based).
const DRUMS: u8 = 9;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    pub pitch: u8,
    pub tick: i64,
    pub len: i64,
    /// Its part: (track, channel) pairs numbered in order of their first note.
    pub part: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Read {
    /// In time order (higher pitch first at one tick).
    pub notes: Vec<Note>,
    pub parts: u16,
    pub tempos: Vec<(i64, f64)>,
}

/// The reader's ticks per quarter note.
pub fn ppq() -> i64 {
    i64::from(PPQ)
}

/// A file's notes; an error when it does not read or holds no note for the piano.
pub fn read(bytes: &[u8]) -> Result<Read, String> {
    let read = soundcraft_midi::read_smf_lenient(bytes).map_err(|e| e.to_string())?;
    let smf = &read.smf;
    let mut keys: Vec<(usize, u8)> = Vec::new();
    let mut notes = Vec::new();
    for (ti, tr) in smf.tracks.iter().enumerate() {
        for n in tr.sequence.notes.iter().filter(|n| n.channel & 0x0f != DRUMS) {
            let key = (ti, n.channel & 0x0f);
            let part = keys.iter().position(|k| *k == key).unwrap_or_else(|| {
                keys.push(key);
                keys.len() - 1
            });
            notes.push(Note { pitch: n.pitch.min(127), tick: n.start.max(0), len: n.length.max(1), part: u16::try_from(part).unwrap_or(u16::MAX) });
        }
    }
    if notes.is_empty() {
        return Err("no notes for the piano".into());
    }
    notes.sort_by(|a, b| a.tick.cmp(&b.tick).then(b.pitch.cmp(&a.pitch)).then(a.part.cmp(&b.part)));
    let mut tempos: Vec<(i64, f64)> = smf.tempos.iter().copied().filter(|(_, b)| b.is_finite() && *b > 0.0).collect();
    tempos.sort_by_key(|t| t.0);
    Ok(Read { notes, parts: u16::try_from(keys.len()).unwrap_or(u16::MAX), tempos })
}

/// Seconds at `tick` under the tempo map (120 bpm before the first tempo), as the room's player
/// times a file.
pub fn seconds_at(tempos: &[(i64, f64)], tick: i64) -> f64 {
    let (mut secs, mut from, mut bpm) = (0.0, 0i64, 120.0);
    for &(t, b) in tempos {
        if t >= tick {
            break;
        }
        secs += (t - from) as f64 / ppq() as f64 * 60.0 / bpm;
        (from, bpm) = (t, b);
    }
    secs + (tick - from) as f64 / ppq() as f64 * 60.0 / bpm
}

/// The most notes a piece's [`Read::preview`] keeps.
pub const MOST: usize = 640;

impl Read {
    /// The piece as a project's preview is (see `model::preview`), for its tile: its notes over
    /// the piece's span and range, evenly thinned to [`MOST`], each with its pitch class. No bar
    /// lines (one bar) and no track's colour.
    pub fn preview(&self) -> crate::model::preview::Preview {
        use crate::model::preview::{Notes, Preview, VERSION};
        let i = self.info();
        let span = (i.last - i.first).max(1) as f64;
        // (An octave at least, so a piece on a few pitches is not stretched over the height.)
        let range = f32::from(i.hi - i.lo).max(12.0);
        let base = f32::from(i.lo) - (range - f32::from(i.hi - i.lo)) / 2.0;
        let mut n = Notes::default();
        for x in self.notes.iter().step_by(self.notes.len().div_ceil(MOST).max(1)) {
            n.notes.push([((x.tick - i.first) as f64 / span) as f32, (x.len as f64 / span) as f32, (f32::from(x.pitch) - base) / range]);
            n.pcs.push(x.pitch % 12);
        }
        Preview { version: VERSION, bars: 1, beats_per_bar: 4, notes: vec![n], ..Preview::default() }
    }

    /// The piece's [`Info`]: length, notes, range, picture.
    pub fn info(&self) -> Info {
        let first = self.notes.iter().map(|n| n.tick).min().unwrap_or(0);
        let last = self.notes.iter().map(|n| n.tick + n.len).max().unwrap_or(first + 1).max(first + 1);
        let lo = self.notes.iter().map(|n| n.pitch).min().unwrap_or(60);
        let hi = self.notes.iter().map(|n| n.pitch).max().unwrap_or(60);
        let seconds = (seconds_at(&self.tempos, last) - seconds_at(&self.tempos, first)) as f32;
        Info { seconds, notes: self.notes.len() as u32, lo, hi, first, last, shape: shape(&self.notes, first, last, lo, hi) }
    }
}

/// The picture: how much of each cell notes cover, as density (see [`super::SHAPE_W`]).
fn shape(notes: &[Note], first: i64, last: i64, lo: u8, hi: u8) -> Box<[u8; SHAPE_BYTES]> {
    let mut cover = vec![0f32; SHAPE_W * SHAPE_H];
    let span = (last - first).max(1) as f64;
    let rows = f64::from(hi - lo) + 1.0;
    for n in notes {
        // Rows top down: the highest pitch in row 0.
        let y = (((f64::from(hi - n.pitch) + 0.5) / rows * SHAPE_H as f64) as usize).min(SHAPE_H - 1);
        let x0 = (n.tick - first) as f64 / span * SHAPE_W as f64;
        let x1 = ((n.tick + n.len - first) as f64 / span * SHAPE_W as f64).max(x0 + 0.35);
        let mut x = x0.floor().max(0.0) as usize;
        while x < SHAPE_W && (x as f64) < x1 {
            let a = (x1.min(x as f64 + 1.0) - x0.max(x as f64)).max(0.0);
            cover[y * SHAPE_W + x] += a as f32;
            x += 1;
        }
    }
    // Density against the piece's own busiest cells (the 95th percentile), in four steps.
    let mut lit: Vec<f32> = cover.iter().copied().filter(|c| *c > 0.0).collect();
    lit.sort_by(f32::total_cmp);
    let top = lit.get(lit.len().saturating_sub(1) * 95 / 100).copied().unwrap_or(1.0).max(1e-3);
    let mut out = Box::new([0u8; SHAPE_BYTES]);
    for (i, c) in cover.iter().enumerate() {
        let v: u8 = if *c <= 0.0 {
            0
        } else if *c < top * 0.34 {
            1
        } else if *c < top * 0.75 {
            2
        } else {
            3
        };
        out[i / 4] |= v << ((i % 4) * 2);
    }
    out
}
