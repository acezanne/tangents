//! What a recording's sound looks like over time, worked out once from its samples (pure; read
//! through a closure, so it runs off the UI thread on a file of any length): the session page's
//! second strip draws from it. At most [`MAX_COLS`] columns, each with
//! - the spectrum on a log frequency scale ([`SPEC_ROWS`] rows from [`F_LO`] to [`F_HI`]),
//! - the strength of each semitone ([`NOTE_ROWS`] from [`NOTE_LO`]),
//! - each channel's peak and rms level,
//! - the energy in [`BANDS`] bands.
//!
//! Levels are kept as bytes: 0 the floor, 255 the recording's loudest cell.

use crate::model::strips::Across;
use serde::{Deserialize, Serialize};
use soundcraft_dsp::spectrum::{bin_hz, magnitude_db};

pub const MAX_COLS: usize = 2400;
pub const SPEC_ROWS: usize = 96;
pub const F_LO: f32 = 32.0;
pub const F_HI: f32 = 16_000.0;
/// The lowest semitone shown (c1), and how many (seven octaves).
pub const NOTE_LO: u8 = 24;
pub const NOTE_ROWS: usize = 84;
/// The bands' upper edges, Hz (the last: everything above).
const EDGES: [f32; BANDS - 1] = [120.0, 400.0, 2_000.0, 6_000.0];
pub const BANDS: usize = 5;
/// How far under the loudest cell the floor is, dB.
const SPEC_RANGE: f32 = 66.0;
const NOTE_RANGE: f32 = 42.0;
/// A semitone quieter than a neighbour is that one's skirt more than a note: this much less, dB.
const SKIRT: f32 = 14.0;

/// How the strip draws the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    // (The bands were one of these once: they have a strip of their own.)
    #[default]
    #[serde(alias = "bands")]
    Spectrum,
    Notes,
    Loudness,
}

impl Style {
    pub const ALL: [Style; 3] = [Style::Spectrum, Style::Notes, Style::Loudness];

    pub fn label(self) -> &'static str {
        match self {
            Style::Spectrum => "spectrum",
            Style::Notes => "notes",
            Style::Loudness => "loudness",
        }
    }

    /// Its heights are levels round a middle line: zoomed, it grows about that line (never
    /// panned), as the bands do.
    pub fn centred(self) -> bool {
        self == Style::Loudness
    }
}

/// A column's levels (0 … 1 and over): left, right.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Loud {
    pub peak: [f32; 2],
    pub rms: [f32; 2],
}

/// The sound analysed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundView {
    pub cols: usize,
    /// Column by column, low to high.
    spec: Vec<u8>,
    notes: Vec<u8>,
    pub loud: Vec<Loud>,
    /// Each band's level, 0 … 1 (all a column's together at most 1).
    pub bands: Vec<[f32; BANDS]>,
}

/// Spectrum row `r`'s middle, Hz (`r` may be between rows).
pub fn row_hz(r: f32) -> f32 {
    F_LO * (F_HI / F_LO).powf((r + 0.5) / SPEC_ROWS as f32)
}

fn note_hz(n: f32) -> f32 {
    440.0 * ((n - 69.0) / 12.0).exp2()
}

/// The highest level of `db` (a spectrum of `n` points at `rate`) between `lo` and `hi` Hz;
/// narrower than a bin, the level read between the bins around its middle.
fn level(db: &[f32], n: usize, rate: f32, lo: f32, hi: f32) -> f32 {
    let step = bin_hz(1, n, rate).max(1e-6);
    let (a, b) = ((lo / step).ceil() as usize, (hi / step).floor() as usize);
    if a <= b {
        return db.get(a..=b.min(db.len().saturating_sub(1))).map_or(-144.0, |s| s.iter().copied().fold(-144.0, f32::max));
    }
    let x = (lo + hi) / 2.0 / step;
    let i = x.floor() as usize;
    match (db.get(i), db.get(i + 1)) {
        (Some(p), Some(q)) => p + (q - p) * (x - i as f32),
        _ => -144.0,
    }
}

/// `db` as bytes, `range` under their loudest the floor. Silence stays at the floor.
fn bytes(db: &[f32], range: f32) -> Vec<u8> {
    let top = db.iter().copied().fold(-144.0, f32::max);
    if top < -110.0 {
        return vec![0; db.len()];
    }
    db.iter().map(|v| (((v - top) / range + 1.0).clamp(0.0, 1.0) * 255.0).round() as u8).collect()
}

/// A column's semitones: each its own level, less when a neighbour is louder.
fn semitones(db: &[f32], n: usize, rate: f32) -> [f32; NOTE_ROWS] {
    let raw: [f32; NOTE_ROWS] = std::array::from_fn(|i| {
        let m = f32::from(NOTE_LO) + i as f32;
        level(db, n, rate, note_hz(m - 0.4), note_hz(m + 0.4))
    });
    std::array::from_fn(|i| {
        let near = [i.checked_sub(1), Some(i + 1)].into_iter().flatten().filter_map(|j| raw.get(j)).copied().fold(-144.0, f32::max);
        raw[i] - if near > raw[i] { SKIRT } else { 0.0 }
    })
}

fn bands_of(db: &[f32], n: usize, rate: f32) -> [f32; BANDS] {
    let mut out = [0.0f32; BANDS];
    for (k, v) in db.iter().enumerate().skip(1) {
        let b = EDGES.partition_point(|e| *e < bin_hz(k, n, rate));
        out[b] += 10f32.powf(v / 10.0);
    }
    out.map(f32::sqrt)
}

/// Reads up to `n` stereo frames (interleaved) from a frame on.
pub type Read<'a> = &'a mut dyn FnMut(u64, usize) -> Vec<f32>;

/// `n` frames centred on `mid`, both channels together (before the start: silence).
fn window(mid: u64, n: usize, read: Read<'_>) -> Vec<f32> {
    let half = n as u64 / 2;
    let lead = usize::try_from(half.saturating_sub(mid)).unwrap_or(0).min(n);
    let mut out = vec![0.0; lead];
    out.extend(read(mid.saturating_sub(half), n - lead).chunks(2).map(|f| f.iter().sum::<f32>() / f.len() as f32));
    out
}

/// The levels of frames `a..b`.
fn loud_of(a: u64, b: u64, read: Read<'_>) -> Loud {
    let mut l = Loud::default();
    let mut sum = [0.0f64; 2];
    let mut at = a;
    while at < b {
        let n = usize::try_from(b - at).unwrap_or(usize::MAX).min(1 << 16);
        let x = read(at, n);
        if x.is_empty() {
            break;
        }
        for f in x.chunks(2) {
            for (ch, s) in f.iter().enumerate().filter(|(_, s)| s.is_finite()) {
                l.peak[ch] = l.peak[ch].max(s.abs());
                sum[ch] += f64::from(*s) * f64::from(*s);
            }
        }
        at += n as u64;
    }
    l.rms = sum.map(|s| (s / (b - a).max(1) as f64).sqrt() as f32);
    l
}

/// Analyses `frames` frames at `rate`, read with `read`; `stop` ends it early (then none).
pub fn analyse(frames: u64, rate: u32, read: Read<'_>, stop: &dyn Fn() -> bool) -> Option<SoundView> {
    let cols = usize::try_from(frames / 256).unwrap_or(MAX_COLS).clamp(1, MAX_COLS);
    let sr = rate.max(1) as f32;
    let size = |secs: f32| ((sr * secs) as usize).next_power_of_two().clamp(256, 1 << 16);
    let (short, long) = (size(0.08), size(0.32));
    let mut v = SoundView { cols, ..SoundView::default() };
    let (mut spec, mut notes) = (Vec::with_capacity(cols * SPEC_ROWS), Vec::with_capacity(cols * NOTE_ROWS));
    for c in 0..cols as u64 {
        if stop() {
            return None;
        }
        let (a, b) = (frames * c / cols as u64, frames * (c + 1) / cols as u64);
        v.loud.push(loud_of(a, b, read));
        let mid = u64::midpoint(a, b);
        let db = magnitude_db(&window(mid, short, read), short);
        spec.extend((0..SPEC_ROWS).map(|r| level(&db, short, sr, row_hz(r as f32 - 0.5), row_hz(r as f32 + 0.5))));
        v.bands.push(bands_of(&db, short, sr));
        notes.extend(semitones(&magnitude_db(&window(mid, long, read), long), long, sr));
    }
    v.spec = bytes(&spec, SPEC_RANGE);
    v.notes = bytes(&notes, NOTE_RANGE);
    let most = v.bands.iter().map(|b| b.iter().sum::<f32>()).fold(0.0, f32::max);
    if most > 1e-6 {
        v.bands.iter_mut().flatten().for_each(|b| *b /= most);
    }
    Some(v)
}

impl SoundView {
    fn cell(&self, cells: &[u8], rows: usize, col: usize, row: usize) -> f32 {
        cells.get(col.min(self.cols.saturating_sub(1)) * rows + row.min(rows - 1)).map_or(0.0, |b| f32::from(*b) / 255.0)
    }

    /// The spectrum's level (0 … 1) at row `row` in the loudest of columns `cols`.
    pub fn spec_at(&self, cols: (usize, usize), row: usize) -> f32 {
        (cols.0..cols.1.max(cols.0 + 1)).map(|c| self.cell(&self.spec, SPEC_ROWS, c, row)).fold(0.0, f32::max)
    }

    /// The level (0 … 1) of semitone [`NOTE_LO`]` + row` in the loudest of columns `cols`.
    pub fn note_at(&self, cols: (usize, usize), row: usize) -> f32 {
        (cols.0..cols.1.max(cols.0 + 1)).map(|c| self.cell(&self.notes, NOTE_ROWS, c, row)).fold(0.0, f32::max)
    }

    /// A level over time where step `i` of `n` across `view` is: the loudest of the columns it
    /// covers, or between two of them when it covers less than one.
    pub fn over(&self, view: Across, i: usize, n: usize, level: impl Fn(usize) -> f32) -> f32 {
        let last = self.cols.saturating_sub(1);
        let step = self.cols as f64 / view.z / n.max(1) as f64;
        let from = view.left * self.cols as f64 + i as f64 * step;
        if step < 1.0 {
            let mid = (from + step / 2.0 - 0.5).clamp(0.0, last as f64);
            let (a, t) = (mid.floor(), mid.fract() as f32);
            let (p, q) = (level(a as usize), level((a as usize + 1).min(last)));
            return p + (q - p) * t;
        }
        let a = (from as usize).min(last);
        let b = ((from + step).ceil() as usize).clamp(a + 1, self.cols.max(a + 1));
        (a..b).map(level).fold(0.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three seconds: a4 on the left only, silence, c4 on both sides.
    fn sound(rate: u32) -> Vec<f32> {
        let n = rate as usize;
        let tone = |i: usize, hz: f32| (std::f32::consts::TAU * hz * (i % n) as f32 / rate as f32).sin() * 0.5;
        (0..3 * n)
            .flat_map(|i| match i / n {
                0 => [tone(i, 440.0), 0.0],
                1 => [0.0; 2],
                _ => [tone(i, 261.6256); 2],
            })
            .collect()
    }

    fn view(rate: u32) -> SoundView {
        let x = sound(rate);
        let mut read = |from: u64, n: usize| x.iter().skip(from as usize * 2).take(n * 2).copied().collect();
        analyse(x.len() as u64 / 2, rate, &mut read, &|| false).unwrap()
    }

    #[test]
    fn a_tone_shows_at_its_pitch_its_frequency_and_its_side_and_silence_as_nothing() {
        for rate in [48_000, 44_100, 8_000] {
            let v = view(rate);
            assert!(v.cols > 80 && v.cols <= MAX_COLS && v.loud.len() == v.cols && v.bands.len() == v.cols);
            let at = |third: usize| (v.cols * (2 * third + 1) / 6, v.cols * (2 * third + 1) / 6 + 1);
            let note = |c| (0..NOTE_ROWS).max_by(|a, b| v.note_at(c, *a).total_cmp(&v.note_at(c, *b))).unwrap() + usize::from(NOTE_LO);
            assert_eq!((note(at(0)), note(at(2))), (69, 60), "{rate}: a4, c4");
            let row = (0..SPEC_ROWS).max_by(|a, b| v.spec_at(at(0), *a).total_cmp(&v.spec_at(at(0), *b))).unwrap();
            assert!((row_hz(row as f32) / 440.0 - 1.0).abs() < 0.08, "{rate}: {}", row_hz(row as f32));
            assert!((0..NOTE_ROWS).all(|r| v.note_at(at(1), r) == 0.0) && (0..SPEC_ROWS).all(|r| v.spec_at(at(1), r) == 0.0));
            let (l, c) = (v.loud[at(0).0], v.loud[at(2).0]);
            assert!((l.peak[0] - 0.5).abs() < 0.02 && (l.rms[0] - 0.3535).abs() < 0.03 && l.peak[1] == 0.0);
            assert_eq!(c.peak[0], c.peak[1]);
            assert_eq!(v.loud[at(1).0], Loud::default());
            // a4 is in the third band (400 to 2000 Hz), c4 in the second.
            let most = |b: [f32; BANDS]| (0..BANDS).max_by(|x, y| b[*x].total_cmp(&b[*y])).unwrap();
            assert_eq!((most(v.bands[at(0).0]), most(v.bands[at(2).0])), (2, 1));
            assert!(v.bands.iter().all(|b| b.iter().sum::<f32>() <= 1.0 + 1e-4));
        }
    }

    #[test]
    fn every_step_has_its_columns_and_none_is_missed() {
        let v = view(8_000);
        let whole = Across::default();
        let w = v.cols / 3;
        for loud in [0, 7, v.cols / 2, v.cols - 1] {
            let at = |c: usize| if c == loud { 1.0 } else { 0.0 };
            assert!((0..w).any(|i| v.over(whole, i, w, at) == 1.0), "{loud}");
        }
        // Zoomed in past the columns, the levels go evenly from one to the next.
        let near = whole.zoomed(16.0, 40.0, 80.0);
        let up: Vec<f32> = (0..800).map(|i| v.over(near, i, 800, |c| c as f32)).collect();
        assert!(up.windows(2).all(|p| p[1] >= p[0] && p[1] - p[0] < 0.1));
        assert!((up[400] / v.cols as f32 - near.at(400.0, 800.0)).abs() < 0.01);
        assert_eq!(serde_json::from_str::<Style>("\"bands\"").unwrap(), Style::Spectrum, "kept from before");
    }

    #[test]
    fn stopped_or_empty_it_ends() {
        let mut none = |_: u64, _: usize| Vec::new();
        assert!(analyse(48_000, 48_000, &mut none, &|| true).is_none());
        let v = analyse(0, 48_000, &mut none, &|| false).unwrap();
        assert_eq!((v.cols, v.loud[0]), (1, Loud::default()));
        assert_eq!(v.over(Across::default(), 5, 10, |c| c as f32), 0.0);
    }
}
