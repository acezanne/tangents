//! The events lane's audio in, the arithmetic (pure, unit tested; the worker and the app side
//! are `app::events::audio`).
//!
//! **The gate** ([`Gate`]): the input is looked at in blocks; a block whose peak is above the
//! threshold opens it (a segment begins, with up to [`PRE_ROLL_SECS`] of what came just before
//! it, kept in a small ring, [`PreRoll`]); once open, it shuts after the level has stayed below
//! the threshold for the hold time (that quiet tail is kept).
//!
//! **Segments** ([`Segment`], [`AudioMem`]): each a temporary WAV file of its own, its capture
//! beat, its peaks (one per [`PEAK_FRAMES`] frames, for drawing), bounded in all: no older than
//! the memory's reach, and at most [`MAX_SECS`] of audio kept (the oldest go first). The memory
//! hands back the files it lets go, for the caller to remove.

use crate::model::autoauto::Region;
use crate::model::events::MEMORY_SECS;
use std::collections::VecDeque;
use std::path::PathBuf;

/// What is kept from before the level went over the threshold (seconds).
pub const PRE_ROLL_SECS: f64 = 0.1;
/// The defaults: threshold (dB) and hold (milliseconds).
pub const THRESHOLD_DB: i32 = -40;
pub const HOLD_MS: u32 = 1500;
/// The settings' ranges.
pub const THRESHOLD_RANGE: (i32, i32) = (-70, -6);
pub const HOLD_RANGE: (u32, u32) = (250, 5000);
/// Frames a peak sums up (the lane's envelope; ~5 ms at 48 kHz).
pub const PEAK_FRAMES: usize = 256;
/// Audio kept in all, seconds (of every channel: ten minutes of two at most).
pub const MAX_SECS: f64 = 600.0;

/// The input channels kept: the first, the second, both as a stereo pair, or both, each its own
/// track when applied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Chans {
    #[default]
    One,
    Two,
    Stereo,
    Separate,
}

impl Chans {
    pub const ALL: [Chans; 4] = [Chans::One, Chans::Two, Chans::Stereo, Chans::Separate];

    pub fn word(self) -> &'static str {
        match self {
            Chans::One => "1",
            Chans::Two => "2",
            Chans::Stereo => "stereo",
            Chans::Separate => "1+2 separate",
        }
    }

    /// The tap's channels (of `have`, 1 or 2) a file keeps.
    pub fn picks(self, have: usize) -> &'static [usize] {
        match (self, have >= 2) {
            (Chans::One, _) | (_, false) => &[0],
            (Chans::Two, true) => &[1],
            (Chans::Stereo | Chans::Separate, true) => &[0, 1],
        }
    }
}

pub fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn lin_to_db(v: f32) -> f32 {
    if v > 1e-9 { 20.0 * v.log10() } else { -180.0 }
}

/// The gate's settings, in frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GateSet {
    /// Linear peak.
    pub threshold: f32,
    pub hold: usize,
}

impl GateSet {
    pub fn new(threshold_db: i32, hold_ms: u32, rate: u32) -> GateSet {
        GateSet { threshold: db_to_lin(threshold_db as f32), hold: (u64::from(hold_ms) * u64::from(rate) / 1000) as usize }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Open,
    Close,
}

/// The gate (see the module notes).
#[derive(Clone, Debug)]
pub struct Gate {
    pub set: GateSet,
    open: bool,
    quiet: usize,
}

impl Gate {
    pub fn new(set: GateSet) -> Gate {
        Gate { set, open: false, quiet: 0 }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// A block of `frames` frames peaking at `peak`: whether the gate opened or shut on it.
    pub fn block(&mut self, peak: f32, frames: usize) -> Option<Edge> {
        let loud = peak > self.set.threshold;
        if !self.open {
            if loud {
                (self.open, self.quiet) = (true, 0);
                return Some(Edge::Open);
            }
            return None;
        }
        if loud {
            self.quiet = 0;
            return None;
        }
        self.quiet += frames;
        if self.quiet >= self.set.hold {
            self.open = false;
            return Some(Edge::Close);
        }
        None
    }

    /// Shut at once (the input let go).
    pub fn reset(&mut self) {
        (self.open, self.quiet) = (false, 0);
    }
}

/// The last `cap` samples (interleaved), to begin a segment with what came just before it.
/// Allocated once.
#[derive(Clone, Debug)]
pub struct PreRoll {
    buf: VecDeque<f32>,
    cap: usize,
}

impl PreRoll {
    /// `frames` frames of `channels`.
    pub fn new(frames: usize, channels: usize) -> PreRoll {
        let cap = (frames * channels.max(1)).max(1);
        PreRoll { buf: VecDeque::with_capacity(cap), cap }
    }

    pub fn push(&mut self, samples: &[f32]) {
        let skip = samples.len().saturating_sub(self.cap);
        for &x in &samples[skip..] {
            if self.buf.len() == self.cap {
                self.buf.pop_front();
            }
            self.buf.push_back(x);
        }
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// What it holds, oldest first; then it is empty.
    pub fn drain(&mut self) -> impl Iterator<Item = f32> + '_ {
        self.buf.drain(..)
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }
}

/// The peak of each [`PEAK_FRAMES`] frames of interleaved `samples` (`channels` wide), carried
/// on from `acc` (the peak so far, frames so far) into `out`.
pub fn peaks(samples: &[f32], channels: usize, acc: &mut (f32, usize), out: &mut Vec<f32>) {
    for f in samples.chunks(channels.max(1)) {
        acc.0 = f.iter().fold(acc.0, |m, x| m.max(x.abs()));
        acc.1 += 1;
        if acc.1 == PEAK_FRAMES {
            out.push(acc.0);
            *acc = (0.0, 0);
        }
    }
}

/// A segment of audio kept: its file (interleaved channels at `rate`), its length so far, its
/// peaks, whether it is finished, where the song was when it began (song beats; none stopped).
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub id: u64,
    pub file: PathBuf,
    pub rate: u32,
    pub channels: usize,
    pub frames: usize,
    pub peaks: Vec<f32>,
    pub done: bool,
    pub song: Option<f64>,
}

impl Segment {
    /// Its length in capture beats at `bpm`.
    pub fn beats(&self, bpm: f64) -> f64 {
        self.secs() * bpm / 60.0
    }

    fn secs(&self) -> f64 {
        self.frames as f64 / f64::from(self.rate.max(1))
    }
}

/// A segment kept: from capture beat `at`, `beats` long, the wall second it began.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub at: f64,
    pub beats: f64,
    pub secs: f64,
    pub seg: Segment,
}

/// The audio category: the segments, oldest first.
#[derive(Clone, Debug, Default)]
pub struct AudioMem {
    pub segs: VecDeque<Kept>,
}

impl AudioMem {
    /// Segment `seg` (new, or more of one kept, by id) from capture beat `at`, wall second
    /// `secs` (only a new one's are used), at `bpm`. Returns the files let go for the cap.
    pub fn put(&mut self, at: f64, secs: f64, bpm: f64, seg: Segment) -> Vec<PathBuf> {
        let beats = seg.beats(bpm);
        match self.segs.iter_mut().find(|k| k.seg.id == seg.id) {
            Some(k) => (k.seg, k.beats) = (seg, beats),
            None => {
                let i = self.segs.partition_point(|k| k.at <= at);
                self.segs.insert(i, Kept { at, beats, secs, seg });
            }
        }
        let mut gone = Vec::new();
        while self.total_secs() > MAX_SECS && self.segs.len() > 1 && self.segs.front().is_some_and(|k| k.seg.done) {
            if let Some(k) = self.segs.pop_front() {
                gone.push(k.seg.file);
            }
        }
        gone
    }

    /// Seconds of audio kept in all.
    pub fn total_secs(&self) -> f64 {
        self.segs.iter().map(|k| k.seg.secs()).sum()
    }

    /// Bytes of the files kept (32-bit samples).
    pub fn bytes(&self) -> usize {
        self.segs.iter().map(|k| k.seg.frames * k.seg.channels * 4 + 44).sum()
    }

    /// The finished segments that ended before wall second `now - MEMORY_SECS` fall off; their
    /// files are handed back.
    pub fn expire(&mut self, now: f64) -> Vec<PathBuf> {
        let mut gone = Vec::new();
        self.segs.retain(|k| {
            let keep = !k.seg.done || k.secs + k.seg.secs() >= now - MEMORY_SECS;
            if !keep {
                gone.push(k.seg.file.clone());
            }
            keep
        });
        gone
    }

    /// Everything let go; the files handed back.
    pub fn clear(&mut self) -> Vec<PathBuf> {
        self.segs.drain(..).map(|k| k.seg.file).collect()
    }

    pub fn newest(&self) -> Option<f64> {
        self.segs.iter().map(|k| k.at + k.beats).reduce(f64::max)
    }

    pub fn oldest(&self) -> Option<f64> {
        self.segs.front().map(|k| k.at)
    }

    /// The segments reaching into capture beats `a` … `b`.
    pub fn in_range(&self, a: f64, b: f64) -> impl Iterator<Item = &Kept> {
        self.segs.iter().filter(move |k| k.at < b && k.at + k.beats > a)
    }

    /// Where the song was at the loop's start, by the first segment in it begun while it played.
    pub fn song_at(&self, r: Region) -> Option<f64> {
        self.in_range(r.from, r.to).find_map(|k| k.seg.song.map(|g| g - (k.at - r.from)))
    }
}

/// A loop's audio: `frames` frames long, the segments' samples (`(at, channels)`: capture beat,
/// planar channels at `rate`) laid in where they fall from capture beat `from` at `bpm`.
pub fn lay(from: f64, frames: usize, bpm: f64, rate: u32, parts: &[(f64, Vec<Vec<f32>>)], channels: usize) -> Vec<Vec<f32>> {
    let mut out = vec![vec![0.0f32; frames]; channels.max(1)];
    let per_beat = 60.0 / bpm.max(1e-9) * f64::from(rate);
    for (at, chs) in parts {
        let offset = ((at - from) * per_beat).round() as i64;
        for (o, c) in out.iter_mut().zip(chs) {
            for (i, x) in c.iter().enumerate() {
                if let Some(slot) = usize::try_from(offset + i as i64).ok().and_then(|j| o.get_mut(j)) {
                    *slot += *x;
                }
            }
        }
    }
    out
}

/// A loop's length in frames at `rate`.
pub fn loop_frames(r: Region, bpm: f64, rate: u32) -> usize {
    (r.beats() * 60.0 / bpm.max(1e-9) * f64::from(rate)).round().max(0.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> GateSet {
        GateSet::new(-40, 1500, 1000)
    }

    #[test]
    fn the_gate_opens_above_the_threshold_and_shuts_after_the_hold() {
        let mut g = Gate::new(set());
        assert_eq!(g.set.hold, 1500);
        assert_eq!(g.block(db_to_lin(-45.0), 100), None, "below: shut");
        assert_eq!(g.block(db_to_lin(-30.0), 100), Some(Edge::Open));
        assert_eq!(g.block(db_to_lin(-30.0), 100), None);
        for _ in 0..14 {
            assert_eq!(g.block(0.0, 100), None, "held");
        }
        assert_eq!(g.block(db_to_lin(-20.0), 100), None, "loud again: the hold begins again");
        for _ in 0..14 {
            assert_eq!(g.block(0.0, 100), None);
        }
        assert_eq!(g.block(0.0, 100), Some(Edge::Close), "1.5 s below");
        assert!(!g.is_open());
        assert_eq!(g.block(db_to_lin(-40.0), 100), None, "at the threshold: not above it");
    }

    #[test]
    fn the_pre_roll_keeps_the_last_frames_only() {
        let mut p = PreRoll::new(3, 2);
        p.push(&[1.0, 1.0, 2.0, 2.0]);
        p.push(&[3.0, 3.0, 4.0, 4.0]);
        assert_eq!(p.len(), 6);
        assert_eq!(p.drain().collect::<Vec<_>>(), vec![2.0, 2.0, 3.0, 3.0, 4.0, 4.0]);
        assert_eq!(p.len(), 0);
        p.push(&[9.0; 40]);
        assert_eq!(p.len(), 6, "never more than its room");
    }

    #[test]
    fn peaks_are_taken_per_block_across_calls() {
        let (mut acc, mut out) = ((0.0, 0), Vec::new());
        let a: Vec<f32> = (0..PEAK_FRAMES).map(|i| if i == 10 { -0.5 } else { 0.1 }).collect();
        peaks(&a[..100], 1, &mut acc, &mut out);
        assert!(out.is_empty());
        peaks(&a[100..], 1, &mut acc, &mut out);
        assert_eq!(out, vec![0.5]);
    }

    fn seg(id: u64, frames: usize, done: bool) -> Segment {
        Segment { id, file: PathBuf::from(format!("{id}.wav")), rate: 1000, channels: 1, frames, peaks: Vec::new(), done, song: None }
    }

    #[test]
    fn the_memory_keeps_its_reach_and_its_cap_and_hands_back_the_files() {
        let mut m = AudioMem::default();
        assert!(m.put(0.0, 0.0, 120.0, seg(1, 2000, false)).is_empty());
        assert!(m.put(0.0, 0.0, 120.0, seg(1, 3000, true)).is_empty(), "the same segment grown");
        assert_eq!(m.segs.len(), 1);
        m.put(10.0, 5.0, 120.0, seg(2, 1000, true));
        assert_eq!(m.expire(600.0), Vec::<PathBuf>::new(), "within reach");
        assert_eq!(m.expire(604.0), vec![PathBuf::from("1.wav")], "ended at 3 s: gone at 603 s");
        // The cap: the oldest finished go first.
        let big = (MAX_SECS * 1000.0) as usize;
        let gone = m.put(20.0, 10.0, 120.0, seg(3, big, true));
        assert_eq!(gone, vec![PathBuf::from("2.wav")]);
        assert_eq!(m.clear(), vec![PathBuf::from("3.wav")]);
    }

    #[test]
    fn a_loops_audio_lies_where_it_was_played() {
        // 120 bpm, 1 kHz: a beat is 500 frames.
        let parts = vec![(5.0, vec![vec![1.0; 10]]), (3.5, vec![vec![0.5; 4]])];
        let out = lay(4.0, 1000, 120.0, 1000, &parts, 1);
        assert_eq!(out[0][499..511].to_vec(), [vec![0.0], vec![1.0; 10], vec![0.0]].concat());
        assert!(out[0][..499].iter().all(|x| *x == 0.0), "before the loop: left out");
        assert_eq!(loop_frames(Region { from: 4.0, to: 6.0, unit: 1.0 }, 120.0, 1000), 1000);
    }
}
