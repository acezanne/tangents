//! A clean, pitch-keeping time stretch of audio loops (tangents fork; upstream has no such thing).
//!
//! Unlike the 90s sampler's grains (`grains`), this is meant to be heard as the recording itself
//! at another tempo: instruments, voices, beats. It is WSOLA (waveform-similarity overlap-add):
//! the output is built from overlapping windows (Hann, ~46 ms, half overlapping) of the input,
//! each taken near where the time map says it belongs, shifted (within ±¼ window) to where its
//! waveform best continues what is already there, so periodic sound joins in phase and keeps
//! its pitch. Done on one mono mix of the channels, so every channel takes the same windows:
//! stereo stays phase-coherent.
//!
//! **Transients.** Onsets are found first (a sharp rise of the high-passed energy). Every window
//! that would play an onset is pinned to it, all with the same input-to-output offset, so the
//! attack is put back together sample for sample (not smeared or doubled), exactly at its place
//! on the time map (`onset × ratio`: on the grid). Windows in between may not reach over an
//! onset, so no attack is heard early or twice.
//!
//! **A circle.** A loop is stretched as a circle: windows read across the end into the start and
//! are added across the output's end into its start, so the stretched loop joins itself as
//! smoothly as anywhere else, and its length is exactly the length asked for.
//!
//! Rendered off the audio thread into a buffer ([`stretch_loop`]); the audio thread only reads
//! the buffers in a [`Stretches`] table (see `clips::render_clip_at`).

use soundcraft_model::{SourceId, TrackId};
use std::sync::Arc;

/// The window, seconds.
const FRAME_SECS: f64 = 0.046;
/// The onset detector's block, seconds, and how far back it compares (blocks).
const BLOCK_SECS: f64 = 0.005;
const HISTORY: usize = 10;
/// A rise of the high-passed energy over its recent mean this many times is an onset.
const RISE: f64 = 8.0;
/// Onsets closer than this are one.
const MIN_GAP_SECS: f64 = 0.05;
/// Windows between onsets keep this far clear of an attack's first steep sample (the run-up).
const PRE_SECS: f64 = 0.001;

/// One audio loop's stretched audio: its window into a file, stretched by `ratio` keeping its
/// pitch, as a circle.
#[derive(Debug, Clone, PartialEq)]
pub struct Stretched {
    pub source: SourceId,
    /// The window, in the file's frames: where it begins and how long it is.
    pub from: i64,
    pub frames: i64,
    /// Output over input length: the clip vari-speed (`Clip::stretch`) it was made for.
    pub ratio: f64,
    /// The channels, each `frames × ratio` long (rounded).
    pub audio: Vec<Vec<f32>>,
    /// Its transposition, semitones (0: as recorded; see [`shift_loop`]).
    pub semis: i8,
}

impl Stretched {
    pub fn len(&self) -> usize {
        self.audio.first().map_or(0, Vec::len)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How clip audio from `source` at file frame `offset`, vari-speed `stretch`, reads this.
    pub(crate) fn reader(&self, source: SourceId, offset: i64, stretch: f64) -> Option<Reader> {
        if source != self.source || self.is_empty() || !(stretch.is_finite() && stretch > 0.0) {
            return None;
        }
        let into = (offset - self.from) as f64;
        if self.ratio.is_finite() && (self.ratio - stretch).abs() <= 1e-9 * stretch {
            Some(Reader::Exact((into * self.ratio).round() as i64))
        } else {
            // Made for another tempo (a new one is on its way): read it faster or slower, so
            // only the tempo change moves its pitch, for now.
            Some(Reader::Scaled { into, step: self.ratio / stretch, ratio: self.ratio })
        }
    }

    /// Channel `ch`'s sample (channels repeat) at `reader`, `rel` samples into the clip.
    pub(crate) fn sample(&self, ch: usize, reader: Reader, rel: i64) -> f32 {
        let n = self.len();
        let Some(c) = self.audio.get(ch % self.audio.len().max(1)) else { return 0.0 };
        match reader {
            Reader::Exact(base) => c.get(usize::try_from((base + rel).rem_euclid(n as i64)).unwrap_or(0)).copied().unwrap_or(0.0),
            Reader::Scaled { into, step, ratio } => {
                let f = (into * ratio + rel as f64 * step).rem_euclid(n as f64);
                let i = f.floor();
                let fr = (f - i) as f32;
                let i = i as usize % n;
                let a = c.get(i).copied().unwrap_or(0.0);
                let b = c.get((i + 1) % n).copied().unwrap_or(0.0);
                a + (b - a) * fr
            }
        }
    }
}

/// Where a clip reads its stretched audio.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Reader {
    /// Made for this clip: sample `base + rel` (round the circle).
    Exact(i64),
    /// Made for another vari-speed: interpolated, `step` samples a sample.
    Scaled { into: f64, step: f64, ratio: f64 },
}

/// The loops that keep their pitch, by track. Not part of the session: the host makes a new
/// table for each change and hands it over whole; the audio thread only reads it.
///
/// **Transposed loops** (tangents: "follow key", "follow chords", a loop's pitch). A track may
/// have several copies, one per transposition, and a schedule: which transposition is in force
/// from which free-clock sample on (the last few changes, oldest first; the first may be from
/// `i64::MIN`: always). A change waiting for the bar is in the schedule before it comes, so it
/// lands on its very sample whenever the table arrived; the audio there crossfades from the
/// copy before to the copy after over [`Stretches::FADE_SECS`] (equal power), each read at the
/// same place in the loop. A transposition without a copy (not rendered yet, or over the memory
/// cap) plays the nearest one there is. Without a free clock (stopped, a bounce) the latest
/// transposition plays throughout. A track without a schedule plays its copy as always.
#[derive(Debug, Default, Clone)]
pub struct Stretches {
    entries: Vec<(TrackId, Arc<Stretched>)>,
    schedules: Vec<(TrackId, Vec<(i64, i8)>)>,
}

/// How a track's stretched copies play one block (see [`Stretches::plan`]): up to three steps
/// of its schedule, each its copy and from when it plays, and the block's first free-clock
/// sample (none: only the last step plays).
#[derive(Clone, Copy, Debug)]
pub struct KeptPlan<'a> {
    pub(crate) steps: [(i64, &'a Stretched); 3],
    pub(crate) n: usize,
    pub(crate) clock0: Option<i64>,
    pub(crate) fade: i64,
}

impl<'a> KeptPlan<'a> {
    /// The step in force at block sample `i` (as `(index, from)`): the last whose time has come.
    pub(crate) fn step_at(&self, i: usize) -> (usize, i64) {
        let Some(c0) = self.clock0 else { return (self.n - 1, i64::MIN) };
        let c = c0.saturating_add(i as i64);
        let k = self.steps[..self.n].iter().rposition(|s| s.0 <= c).unwrap_or(0);
        (k, self.steps[k].0)
    }

    /// Of step `k` (from `from`) at block sample `i`: how far its crossfade has come (1: done).
    pub(crate) fn faded(&self, k: usize, from: i64, i: usize) -> f32 {
        let (Some(c0), true) = (self.clock0, k > 0) else { return 1.0 };
        let since = c0.saturating_add(i as i64).saturating_sub(from);
        if since >= self.fade { 1.0 } else { (since.max(0) as f32 + 0.5) / self.fade.max(1) as f32 }
    }
}

impl Stretches {
    /// The crossfade between two transpositions, seconds.
    pub const FADE_SECS: f64 = 0.008;

    pub fn new(entries: Vec<(TrackId, Arc<Stretched>)>) -> Stretches {
        Stretches { entries, schedules: Vec::new() }
    }

    /// The same, with each transposed track's schedule (see the type's text).
    pub fn with_schedules(mut self, schedules: Vec<(TrackId, Vec<(i64, i8)>)>) -> Stretches {
        self.schedules = schedules.into_iter().filter(|(_, s)| !s.is_empty()).collect();
        self
    }

    /// Every transposed track's schedule.
    pub fn schedules(&self) -> Vec<(TrackId, Vec<(i64, i8)>)> {
        self.schedules.clone()
    }

    fn schedule(&self, track: TrackId) -> &[(i64, i8)] {
        self.schedules.iter().find(|(t, _)| *t == track).map_or(&[], |(_, s)| s.as_slice())
    }

    /// Track `track`'s copy of transposition `semis`, or the nearest it has (ties: the one
    /// nearer to as recorded).
    pub fn copy(&self, track: TrackId, semis: i8) -> Option<&Stretched> {
        self.entries
            .iter()
            .filter(|(t, _)| *t == track)
            .min_by_key(|(_, s)| ((i16::from(s.semis) - i16::from(semis)).abs(), i16::from(s.semis).abs()))
            .map(|(_, s)| s.as_ref())
    }

    /// The copy track `track` plays when no clock says otherwise (its latest transposition).
    pub fn get(&self, track: TrackId) -> Option<&Stretched> {
        let latest = self.schedule(track).last().map_or(0, |s| s.1);
        self.copy(track, latest)
    }

    /// How track `track` plays a block from free-clock sample `clock` (none: stopped or
    /// offline) of `frames` samples, its crossfades `fade` samples long.
    pub fn plan(&self, track: TrackId, clock: Option<i64>, frames: usize, fade: i64) -> Option<KeptPlan<'_>> {
        let sched = self.schedule(track);
        let latest = self.get(track)?;
        let single = KeptPlan { steps: [(i64::MIN, latest); 3], n: 1, clock0: None, fade };
        let (Some(c0), true) = (clock, sched.len() > 1) else { return Some(single) };
        // The step in force at the block's start; the one before while its fade runs; those
        // that come within the block.
        let first = sched.iter().rposition(|s| s.0 <= c0).unwrap_or(0);
        let from = if first > 0 && c0.saturating_sub(sched[first].0) < fade { first - 1 } else { first };
        let end = c0.saturating_add(frames as i64);
        let mut steps = [(i64::MIN, latest); 3];
        let mut n = 0;
        for (k, &(at, semis)) in sched.iter().enumerate().skip(from) {
            if n == 3 || (k > first && at >= end) {
                break;
            }
            steps[n] = (if n == 0 { i64::MIN } else { at }, self.copy(track, semis)?);
            n += 1;
        }
        if n == 1 {
            return Some(KeptPlan { steps, n, clock0: None, fade });
        }
        Some(KeptPlan { steps, n, clock0: Some(c0), fade })
    }

    pub fn entries(&self) -> &[(TrackId, Arc<Stretched>)] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The window length in samples at `sample_rate` (even).
fn frame_len(sample_rate: f64) -> usize {
    let n = (FRAME_SECS * sample_rate.clamp(8_000.0, 384_000.0)).round() as usize;
    (n / 2 * 2).max(64)
}

/// `channels` (a loop: a circle) stretched to `out_len` samples, keeping its pitch (see the
/// module text). Loops too short for the window are resampled instead.
pub fn stretch_loop(channels: &[&[f32]], out_len: usize, sample_rate: f64) -> Vec<Vec<f32>> {
    let l_in = channels.iter().map(|c| c.len()).min().unwrap_or(0);
    if l_in == 0 || out_len == 0 {
        return channels.iter().map(|_| vec![0.0; out_len]).collect();
    }
    if out_len == l_in {
        return channels.iter().map(|c| c[..l_in].to_vec()).collect();
    }
    let n = frame_len(sample_rate);
    if l_in < 2 * n || out_len < 2 * n {
        return resampled(channels, l_in, out_len);
    }
    let mono: Vec<f32> = (0..l_in).map(|i| channels.iter().map(|c| c[i]).sum::<f32>() / channels.len() as f32).collect();
    let found = onsets(&mono, sample_rate);
    let guard = (PRE_SECS * sample_rate).round() as i64;
    let plan = Plan::new(&mono, &found, out_len, n, guard).frames();
    overlap_add(channels, l_in, out_len, n, &plan)
}

/// Linear resampling round the circle (the pitch moves): for loops shorter than two windows.
/// Zero crossings of the resampler's kernel on each side (at the cutoff).
const SINC_ZEROS: f64 = 16.0;

/// [`stretch_loop`] transposed by `semis` semitones: the loop is first resampled as a circle by
/// the pitch ratio (band-limited: a windowed sinc whose cutoff drops below the new Nyquist when
/// it goes up, so nothing folds back), which moves its pitch and its length, and then stretched
/// back to `out_len` keeping that new pitch. Formants move with the pitch (no formant
/// correction). `semis == 0` is exactly [`stretch_loop`].
pub fn shift_loop(channels: &[&[f32]], out_len: usize, sample_rate: f64, semis: i8) -> Vec<Vec<f32>> {
    if semis == 0 {
        return stretch_loop(channels, out_len, sample_rate);
    }
    let l_in = channels.iter().map(|c| c.len()).min().unwrap_or(0);
    if l_in == 0 {
        return stretch_loop(channels, out_len, sample_rate);
    }
    let ratio = 2f64.powf(f64::from(semis) / 12.0);
    let m = ((l_in as f64 / ratio).round() as usize).max(1);
    let moved: Vec<Vec<f32>> = channels.iter().map(|c| resample_circle(&c[..l_in], m)).collect();
    let refs: Vec<&[f32]> = moved.iter().map(Vec::as_slice).collect();
    stretch_loop(&refs, out_len, sample_rate)
}

/// `x` (a circle) resampled to `m` samples: windowed sinc (Blackman), cut off at the lower of
/// the two Nyquists; the kernel is tabled finely (linear in between).
fn resample_circle(x: &[f32], m: usize) -> Vec<f32> {
    const OVER: f64 = 256.0;
    let l = x.len();
    let step = l as f64 / m as f64;
    // Going up in pitch reads faster than a sample a sample: cut below the new Nyquist.
    let fc = (1.0 / step).min(1.0);
    let half = (SINC_ZEROS / fc).ceil() as i64;
    let kernel = |d: f64| {
        let w = d / half as f64;
        if w.abs() >= 1.0 {
            return 0.0;
        }
        let blackman = 0.42 + 0.5 * (std::f64::consts::PI * w).cos() + 0.08 * (std::f64::consts::TAU * w).cos();
        let a = std::f64::consts::PI * fc * d;
        let sinc = if a.abs() < 1e-12 { 1.0 } else { a.sin() / a };
        (fc * sinc * blackman) as f32
    };
    let n_tab = (2.0 * half as f64 * OVER) as usize + 2;
    let table: Vec<f32> = (0..n_tab).map(|j| kernel(j as f64 / OVER - half as f64)).collect();
    let li = l as i64;
    (0..m)
        .map(|j| {
            let pos = j as f64 * step;
            let base = pos.floor() as i64;
            let mut acc = 0.0f32;
            let mut norm = 0.0f32;
            for i in base - half + 1..=base + half {
                let t = ((pos - i as f64) + half as f64) * OVER;
                let ti = t.floor() as usize;
                let (Some(&k0), Some(&k1)) = (table.get(ti), table.get(ti + 1)) else { continue };
                let k = k0 + (k1 - k0) * (t - ti as f64) as f32;
                acc += k * x[i.rem_euclid(li) as usize];
                norm += k;
            }
            // Normalised to unit gain at DC (the kernel's sum is a hair off one).
            if norm.abs() > 1e-9 { acc / norm } else { 0.0 }
        })
        .collect()
}

fn resampled(channels: &[&[f32]], l_in: usize, out_len: usize) -> Vec<Vec<f32>> {
    let step = l_in as f64 / out_len as f64;
    channels
        .iter()
        .map(|c| {
            (0..out_len)
                .map(|j| {
                    let f = j as f64 * step;
                    let i = f.floor() as usize % l_in;
                    let fr = (f - f.floor()) as f32;
                    c[i] + (c[(i + 1) % l_in] - c[i]) * fr
                })
                .collect()
        })
        .collect()
}

/// The onsets of `mono` (a circle), in samples, sorted: where its high-passed energy jumps (the
/// attack's first steep sample).
pub fn onsets(mono: &[f32], sample_rate: f64) -> Vec<usize> {
    let len = mono.len();
    let b = ((sample_rate * BLOCK_SECS).round() as usize).max(32);
    let blocks = len / b;
    if blocks < HISTORY * 2 {
        return Vec::new();
    }
    let diff = |i: usize| mono[i] - mono[(i + len - 1) % len];
    let e: Vec<f64> = (0..blocks).map(|k| (k * b..(k + 1) * b).map(|i| f64::from(diff(i)).powi(2)).sum::<f64>() / b as f64).collect();
    let peak = e.iter().copied().fold(0.0, f64::max);
    if peak <= 0.0 {
        return Vec::new();
    }
    let floor = peak * 1e-4;
    let rising = |k: usize| {
        let before = (1..=HISTORY).map(|d| e[(k + blocks - d) % blocks]).sum::<f64>() / HISTORY as f64;
        e[k] > floor && e[k] > RISE * (before + floor * 0.01)
    };
    let gap = (MIN_GAP_SECS * sample_rate) as usize;
    let mut out: Vec<usize> = Vec::new();
    for k in 0..blocks {
        if !rising(k) || rising((k + blocks - 1) % blocks) {
            continue;
        }
        // The attack's first steep sample, in this block or the one before.
        let top = (k * b..(k + 1) * b).map(|i| diff(i).abs()).fold(0.0f32, f32::max);
        let from = (k * b + len - b) % len;
        let first = (0..2 * b).map(|d| (from + d) % len).find(|&i| diff(i).abs() > 0.3 * top).unwrap_or(k * b);
        let at = first;
        if out.last().is_none_or(|&p| at.abs_diff(p) >= gap) {
            out.push(at);
        }
    }
    out.sort_unstable();
    // Round the circle: the last and the first are one when close.
    if out.len() > 1
        && let (Some(&first), Some(&last)) = (out.first(), out.last())
        && first + len - last < gap
    {
        out.pop();
    }
    out
}

/// Where each window goes: its output start and the input it reads from.
struct Plan<'a> {
    mono: &'a [f32],
    /// `mono` twice, so a window starting anywhere reads straight on.
    twice: Vec<f32>,
    onsets: &'a [usize],
    /// How far before an onset windows between onsets stay clear.
    guard: i64,
    out_len: i64,
    n: i64,
    ratio: f64,
    starts: Vec<i64>,
}

impl<'a> Plan<'a> {
    fn new(mono: &'a [f32], onsets: &'a [usize], out_len: usize, n: usize, guard: i64) -> Plan<'a> {
        let hop = n / 2;
        let count = out_len.div_ceil(hop).max(2);
        let starts = (0..count).map(|k| (k as f64 * out_len as f64 / count as f64).round() as i64).collect();
        let twice = mono.iter().chain(mono).copied().collect();
        Plan { mono, twice, onsets, guard, out_len: out_len as i64, n: n as i64, ratio: out_len as f64 / mono.len() as f64, starts }
    }

    fn l_in(&self) -> i64 {
        self.mono.len() as i64
    }

    /// The samples of the input from `at` (round the circle), `len` ≤ the input's length.
    fn read(&self, at: i64, len: i64) -> &[f32] {
        let a = at.rem_euclid(self.l_in()) as usize;
        self.twice.get(a..a + len as usize).unwrap_or(&[])
    }

    /// The window starting at output `o` is pinned when it plays an onset: the input it reads.
    fn pinned(&self, o: i64) -> Option<i64> {
        self.onsets
            .iter()
            .filter_map(|&q| {
                let t = ((q as f64 * self.ratio).round() as i64).rem_euclid(self.out_len);
                let d = (t - o).rem_euclid(self.out_len);
                (d < self.n).then_some((d, q as i64))
            })
            .min_by_key(|(d, _)| (d - self.n / 2).abs())
            .map(|(d, q)| q - d)
    }

    /// Whether a window reading from `a` reaches over no onset.
    fn clear(&self, a: i64) -> bool {
        let l = self.l_in();
        self.onsets.iter().all(|&q| {
            let q = q as i64;
            // The onset's place nearest the window, round the circle.
            let q = q + l * ((a - q) as f64 / l as f64).round() as i64;
            [q - l, q, q + l].iter().all(|&q| !(a <= q && q - self.guard < a + self.n))
        })
    }

    /// Where window `k` would read on the time map.
    fn nominal(&self, k: usize) -> i64 {
        let centre = self.starts[k] + self.n / 2;
        (centre as f64 / self.ratio).round() as i64 - self.n / 2
    }

    fn frames(&self) -> Vec<(i64, i64)> {
        let count = self.starts.len();
        let mut a: Vec<Option<i64>> = self.starts.iter().map(|&o| self.pinned(o)).collect();
        if a[0].is_none() {
            a[0] = Some(self.choose(0, None, None));
        }
        for k in 1..count {
            if a[k].is_some() {
                continue;
            }
            let hop = self.starts[k] - self.starts[k - 1];
            let prev = a[k - 1].map(|p| (p + hop, self.n - hop));
            // The next window when already placed (pinned, or the first, round the circle): this
            // one should lead into it too.
            let next = if k + 1 < count {
                a[k + 1].map(|p| (p, self.starts[k + 1] - self.starts[k]))
            } else {
                a[0].map(|p| (p + self.l_in(), self.starts[0] + self.out_len - self.starts[k]))
            };
            let next = next.map(|(p, hop)| (p, hop, self.n - hop));
            a[k] = Some(self.choose(k, prev, next));
        }
        self.starts.iter().zip(a).map(|(&o, a)| (o, a.unwrap_or(0))).collect()
    }

    /// Window `k`'s input: near its nominal place, clear of onsets, where its start best
    /// continues `prev` (the input that would follow the previous window, over the overlap) and
    /// its end best leads into `next` (the next window's input, `hop` after this one's start).
    fn choose(&self, k: usize, prev: Option<(i64, i64)>, next: Option<(i64, i64, i64)>) -> i64 {
        let nominal = self.nominal(k);
        let tol = self.n / 4;
        let allowed: Vec<i64> = (nominal - tol..=nominal + tol).filter(|&c| self.clear(c)).collect();
        if allowed.is_empty() {
            return nominal;
        }
        if prev.is_none() && next.is_none() {
            return allowed.iter().copied().min_by_key(|c| (c - nominal).abs()).unwrap_or(nominal);
        }
        let score = |c: i64, stride: usize| {
            let mut s = 0.0;
            if let Some((p, ov)) = prev {
                s += similarity(self.read(p, ov), self.read(c, ov), stride);
            }
            if let Some((p, hop, ov)) = next {
                s += similarity(self.read(p, ov), self.read(c + hop, ov), stride);
            }
            s
        };
        // Coarse (every other place, every fourth sample), then exact round the best.
        let coarse = allowed.iter().step_by(2).copied().map(|c| (c, score(c, 4))).fold((nominal, f64::MIN), |b, x| if x.1 > b.1 { x } else { b }).0;
        allowed
            .iter()
            .copied()
            .filter(|c| (c - coarse).abs() <= 3)
            .map(|c| (c, score(c, 1)))
            .fold((coarse, f64::MIN), |b, x| if x.1 > b.1 { x } else { b })
            .0
    }
}

/// How alike `b` is to `a` (normalised by `b`'s energy), from every `stride`-th sample.
fn similarity(a: &[f32], b: &[f32], stride: usize) -> f64 {
    let (mut ab, mut bb) = (0.0f64, 0.0f64);
    for (x, y) in a.iter().zip(b).step_by(stride) {
        ab += f64::from(*x) * f64::from(*y);
        bb += f64::from(*y) * f64::from(*y);
    }
    ab / (bb.sqrt() + 1e-9)
}

/// The windows `plan` (output start, input start) added up (Hann, round both circles), and
/// normalised by the windows' sum.
fn overlap_add(channels: &[&[f32]], l_in: usize, out_len: usize, n: usize, plan: &[(i64, i64)]) -> Vec<Vec<f32>> {
    let hann: Vec<f32> = (0..n).map(|j| (0.5 - 0.5 * (std::f64::consts::TAU * j as f64 / n as f64).cos()) as f32).collect();
    let mut sum = vec![0.0f32; out_len];
    let mut out: Vec<Vec<f32>> = channels.iter().map(|_| vec![0.0f32; out_len]).collect();
    for &(o, a) in plan {
        let o = o.rem_euclid(out_len as i64) as usize;
        let a = a.rem_euclid(l_in as i64) as usize;
        for (j, &w) in hann.iter().enumerate() {
            let (y, x) = ((o + j) % out_len, (a + j) % l_in);
            sum[y] += w;
            for (dst, src) in out.iter_mut().zip(channels) {
                dst[y] += w * src[x];
            }
        }
    }
    for ch in &mut out {
        for (v, s) in ch.iter_mut().zip(&sum) {
            *v = if *s > 1e-3 { *v / s } else { 0.0 };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    fn sine(hz: f64, len: usize) -> Vec<f32> {
        (0..len).map(|i| (0.5 * (std::f64::consts::TAU * hz * i as f64 / SR).sin()) as f32).collect()
    }

    /// The mean frequency from rising zero crossings (interpolated) between `from` and `to`.
    fn freq(x: &[f32]) -> f64 {
        let ups: Vec<f64> =
            x.windows(2).enumerate().filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0).map(|(i, w)| i as f64 + f64::from(w[0] / (w[0] - w[1]))).collect();
        let (Some(a), Some(b)) = (ups.first(), ups.last()) else { return 0.0 };
        (ups.len() - 1) as f64 / ((b - a) / SR)
    }

    fn cents(a: f64, b: f64) -> f64 {
        1200.0 * (a / b).log2()
    }

    #[test]
    fn a_sine_keeps_its_pitch_and_the_length_is_exact() {
        // 2 s of 220 Hz (a whole number of periods: a clean circle) to tempos 0.5× … 2×.
        let x = sine(220.0, 96_000);
        for ratio in [0.5, 0.8, 0.9, 1.1, 1.25, 1.5, 2.0] {
            let len = (96_000.0 * ratio) as usize + 7;
            let y = stretch_loop(&[&x], len, SR);
            assert_eq!(y[0].len(), len);
            let f = freq(&y[0]);
            eprintln!("sine {ratio}x: {f:.3} Hz ({:+.2} c)", cents(f, 220.0));
            assert!(cents(f, 220.0).abs() < 3.0, "{ratio}×: {f:.3} Hz ({:+.2} cents)", cents(f, 220.0));
            let rms = (y[0].iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / len as f64).sqrt();
            assert!((rms - 0.5 / 2f64.sqrt()).abs() < 0.02, "{ratio}×: level {rms}");
        }
    }

    #[test]
    fn clicks_stay_sharp_and_on_the_grid() {
        // A click (a 1 ms burst) every 0.5 s over a quiet hum, 2 s: the clicks land at their
        // place × ratio, as sharp as they were, once.
        let mut x: Vec<f32> = sine(110.0, 96_000).iter().map(|v| v * 0.05).collect();
        let click: Vec<f32> = (0..48).map(|i| if i % 2 == 0 { 0.9 } else { -0.9 } * (1.0 - i as f32 / 48.0)).collect();
        for k in 0..4 {
            for (i, c) in click.iter().enumerate() {
                x[k * 24_000 + 1_000 + i] += c;
            }
        }
        for ratio in [0.8, 1.25, 1.6] {
            let len = (96_000.0 * ratio) as usize;
            let y = &stretch_loop(&[&x], len, SR)[0];
            for k in 0..4 {
                let want = ((k * 24_000 + 1_000) as f64 * ratio).round() as i64;
                // Its loudest sample within 30 ms, and how far the burst spreads.
                let near = |d: i64| y[(want + d).rem_euclid(len as i64) as usize].abs();
                let (at, top) = (-1_440..1_440).map(|d| (d, near(d))).fold((0, 0.0f32), |b, x| if x.1 > b.1 { x } else { b });
                assert!(at.abs() <= 2, "{ratio}×: click {k} is {at} samples off");
                assert!(top > 0.8, "{ratio}×: click {k} only {top}");
                let spread = (-1_440..1_440).filter(|&d| near(d) > 0.2).map(|d| d - at).collect::<Vec<_>>();
                let width = spread.iter().max().unwrap_or(&0) - spread.iter().min().unwrap_or(&0);
                eprintln!("click {ratio}x #{k}: off {at}, peak {top:.3}, width {width}");
                assert!(width <= 60, "{ratio}×: click {k} smeared over {width} samples (was 47)");
            }
        }
    }

    #[test]
    fn stereo_stays_coherent() {
        // The right channel is the left a little later and quieter: so it stays, window for window.
        let l: Vec<f32> = (0..96_000).map(|i| ((i as f64 * 0.031).sin() * 0.4 + (i as f64 * 0.0071).sin() * 0.3) as f32).collect();
        let r: Vec<f32> = (0..96_000).map(|i| 0.5 * l[(i + 96_000 - 9) % 96_000]).collect();
        let y = stretch_loop(&[&l, &r], 110_000, SR);
        let mut worst = 0.0f32;
        for i in 2_000..108_000 {
            worst = worst.max((y[1][i] - 0.5 * y[0][i - 9]).abs());
        }
        // Equal except where a join falls in the 9 samples between (a tiny difference there).
        let err: f64 = (2_000..108_000).map(|i| f64::from(y[1][i] - 0.5 * y[0][i - 9]).powi(2)).sum::<f64>() / 106_000.0;
        eprintln!("stereo: rms {:.5} worst {worst:.4}", err.sqrt());
        assert!(err.sqrt() < 0.01, "rms {} (worst {worst})", err.sqrt());
    }

    #[test]
    fn the_seam_is_as_smooth_as_the_rest() {
        let x = sine(220.0, 96_000);
        for ratio in [0.83, 1.17, 1.5] {
            let len = (96_000.0 * ratio) as usize + 3;
            let y = &stretch_loop(&[&x], len, SR)[0];
            let step = |i: usize| (y[(i + 1) % len] - y[i]).abs();
            let inside = (0..len - 1).map(step).fold(0.0f32, f32::max);
            eprintln!("seam {ratio}x: {:.5} vs inside max {inside:.5}", step(len - 1));
            assert!(step(len - 1) <= inside * 1.01, "{ratio}×: the seam jumps {} (inside at most {inside})", step(len - 1));
        }
    }

    #[test]
    fn onsets_are_found_where_the_attacks_are() {
        let mut x = vec![0.0f32; 96_000];
        for k in 0..4 {
            for i in 0..200 {
                x[k * 24_000 + 5_000 + i] = ((i as f32) * 0.9).sin() * (1.0 - i as f32 / 200.0);
            }
        }
        let o = onsets(&x, SR);
        assert_eq!(o.len(), 4, "{o:?}");
        for (k, at) in o.iter().enumerate() {
            let want = k * 24_000 + 5_000;
            assert!(at.abs_diff(want) <= 4, "{at} for {want}");
        }
        assert!(onsets(&sine(220.0, 96_000), SR).is_empty(), "a steady tone has none");
    }

    #[test]
    fn a_short_loop_is_resampled_and_a_ratio_of_one_is_a_copy() {
        let x = sine(440.0, 3_000);
        assert_eq!(stretch_loop(&[&x], 3_000, SR)[0], x);
        assert_eq!(stretch_loop(&[&x], 4_000, SR)[0].len(), 4_000);
    }

    /// Not a check: how long a render of 8 bars at 120 bpm (16 s, stereo, 48 kHz) takes.
    #[test]
    fn shift_render_time() {
        // Eight bars at 120 bpm, stereo: 16 s.
        let l: Vec<f32> = (0..768_000).map(|i| ((i as f64 * 0.031).sin() * 0.4) as f32 + if i % 24_000 < 40 { 0.5 } else { 0.0 }).collect();
        for semis in [7i8, -5] {
            let t = std::time::Instant::now();
            let y = shift_loop(&[&l, &l], 768_000, SR, semis);
            eprintln!("shift {semis:+}: 16 s stereo in {:?} ({} MB)", t.elapsed(), y.iter().map(Vec::len).sum::<usize>() * 4 / (1 << 20));
        }
    }

    #[test]
    fn render_time() {
        let l: Vec<f32> = (0..768_000).map(|i| ((i as f64 * 0.031).sin() * 0.4) as f32 + if i % 24_000 < 40 { 0.5 } else { 0.0 }).collect();
        let t = std::time::Instant::now();
        let y = stretch_loop(&[&l, &l], 800_000, SR);
        eprintln!("stretch: 16 s stereo to {} samples in {:?}", y[0].len(), t.elapsed());
    }
}
