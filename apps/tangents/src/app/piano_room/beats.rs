//! Bars found in free playing: with the metronome off, the notes of the roll's timeline are
//! read for a tempo map, beats and bar lines placed where the player put them, the tempo free
//! to drift. Pure: the notes and the corrections in, a [`TempoMap`] out.
//!
//! **Beats.** Onsets a few milliseconds apart are one event (a chord), weighed by its loudness,
//! how many notes, how low its lowest note and how long it holds. The beat's period is induced
//! from the events' inter-onset intervals (a histogram of every pair within a few seconds, read
//! as a comb over each candidate period's multiples, 40 … 220 bpm, with a gentle preference for a
//! walking pace), then followed through the piece in windows (each window's period near the last
//! window's, so the level holds while the tempo drifts). The beats themselves come from dynamic
//! programming over a 10 ms onset-strength curve: every beat placed on strength, each step from
//! the last beat penalised by how far its interval is from the local period (on a log scale).
//! Lines the player pinned (dragged) are hard: a beat sits on each, none crosses it.
//!
//! **Bars.** 3 or 4 beats to a bar and the downbeat's phase, from accents at the beats: a low
//! bass note, a chord change (the pitch-class content changing from one beat to the next), long
//! notes, loudness, and the music repeating at the bar's length. Pinned lines are downbeats; the
//! count starts again at each.
//!
//! **Confidence** (0 … 1): how much of the playing sits on the beats (or halfway between), how
//! steady the beats are, how clear the accents. Below [`SHOWN`] nothing is drawn.

/// Notes closer than this are one event (seconds).
const CHORD: f64 = 0.05;
/// The periods looked at (seconds): 220 … 40 bpm.
const T_MIN: f64 = 60.0 / 220.0;
const T_MAX: f64 = 60.0 / 40.0;
/// The period most likely a priori (seconds), and how loose that preference is (octaves).
const T_PRIOR: f64 = 0.55;
const PRIOR_OCT: f64 = 0.9;
/// The onset curve's step and each event's spread on it (seconds).
const STEP: f64 = 0.01;
const SPREAD: f64 = 0.02;
/// How strongly the tracker keeps to the local period.
const TIGHT: f64 = 9.0;
/// The tempo-following windows: their width and step (seconds).
const WIN: f64 = 8.0;
const WIN_STEP: f64 = 2.0;
/// The fewest events read, and the confidence under which nothing is shown.
pub const MIN_EVENTS: usize = 8;
pub const SHOWN: f32 = 0.3;

/// A note of the timeline: pitch, start, end (seconds), velocity.
pub type Note = (u8, f64, f64, u8);

/// The player's corrections: the beat level (tempo × 2^`level`), the downbeat moved `shift`
/// beats later, the beats to a bar chosen (`None`: found), the bar lines pinned (seconds).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Corrections {
    #[serde(default)]
    pub level: i8,
    #[serde(default)]
    pub shift: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metre: Option<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pins: Vec<f64>,
}

/// The tempo map found: every beat (seconds), the beats that begin bars (indices into `beats`),
/// beats to a bar, how sure (0 … 1).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TempoMap {
    pub beats: Vec<f64>,
    pub bar_starts: Vec<usize>,
    pub beats_per_bar: u8,
    pub confidence: f32,
}

impl TempoMap {
    /// The beat interval around beat `i` (the next one's, the last's for the last).
    fn interval(&self, i: usize) -> f64 {
        let n = self.beats.len();
        if n < 2 {
            return 0.5;
        }
        let i = i.min(n - 2);
        (self.beats[i + 1] - self.beats[i]).max(1e-3)
    }

    /// The beats (fractional, from beat 0) at `t`: inside, between its beats; outside, at the
    /// first or last interval.
    pub fn beat_at(&self, t: f64) -> f64 {
        let n = self.beats.len();
        if n == 0 {
            return 0.0;
        }
        if t < self.beats[0] {
            return (t - self.beats[0]) / self.interval(0);
        }
        let i = self.beats.partition_point(|b| *b <= t).saturating_sub(1).min(n - 1);
        i as f64 + (t - self.beats[i]) / self.interval(i)
    }

    /// The time at fractional beat `b` (the inverse of [`Self::beat_at`]).
    pub fn time_of_beat(&self, b: f64) -> f64 {
        let n = self.beats.len();
        if n == 0 {
            return 0.0;
        }
        if b < 0.0 {
            return self.beats[0] + b * self.interval(0);
        }
        let i = (b.floor() as usize).min(n - 1);
        self.beats[i] + (b - i as f64) * self.interval(i)
    }

    /// The bar `t` falls in (0 the first found; before it, negative at the first bar's length)
    /// and where in it, in beats (0 its downbeat).
    pub fn position(&self, t: f64) -> Option<(i64, f64)> {
        let first = *self.bar_starts.first()?;
        let b = self.beat_at(t);
        let k = self.bar_starts.partition_point(|s| (*s as f64) <= b + 1e-9);
        if k == 0 {
            let len = self.bar_len_beats(0) as f64;
            let before = first as f64 - b;
            let bars = (before / len).ceil();
            return Some((-(bars as i64), b - (first as f64 - bars * len)));
        }
        let start = self.bar_starts[k - 1];
        let len = self.bar_len_beats(k - 1) as f64;
        let into = b - start as f64;
        // Past the last bar line: whole bars of the last length on.
        let more = if k == self.bar_starts.len() { (into / len).floor() } else { 0.0 };
        Some(((k - 1) as i64 + more as i64, into - more * len))
    }

    /// Bar `k`'s length in beats (the last ones and those before the first: `beats_per_bar`).
    fn bar_len_beats(&self, k: usize) -> usize {
        match (self.bar_starts.get(k), self.bar_starts.get(k + 1)) {
            (Some(a), Some(b)) => b - a,
            _ => usize::from(self.beats_per_bar.max(1)),
        }
    }

    /// The time at bar `k`, `beat` beats in (the inverse of [`Self::position`]).
    pub fn time_at(&self, k: i64, beat: f64) -> f64 {
        let Some(&first) = self.bar_starts.first() else { return 0.0 };
        let b = if k < 0 {
            first as f64 + k as f64 * self.bar_len_beats(0) as f64 + beat
        } else if let Some(s) = self.bar_starts.get(k as usize) {
            *s as f64 + beat
        } else {
            let last = self.bar_starts.len() - 1;
            let len = self.bar_len_beats(last) as f64;
            self.bar_starts[last] as f64 + (k as usize - last) as f64 * len + beat
        };
        self.time_of_beat(b)
    }

    /// The bar `t` falls in: its start and end (seconds).
    pub fn bar_span(&self, t: f64) -> Option<(f64, f64)> {
        let (k, _) = self.position(t)?;
        Some((self.time_at(k, 0.0), self.time_at(k + 1, 0.0)))
    }

    /// The bar lines found (seconds), in order.
    pub fn bar_times(&self) -> Vec<f64> {
        self.bar_starts.iter().filter_map(|i| self.beats.get(*i).copied()).collect()
    }

    /// The average tempo from `a` to `b` (bpm; the whole map's without a span).
    pub fn bpm(&self, span: Option<(f64, f64)>) -> f64 {
        let (a, b) = span.unwrap_or((self.beats.first().copied().unwrap_or(0.0), self.beats.last().copied().unwrap_or(0.0)));
        let beats = self.beat_at(b) - self.beat_at(a);
        if b - a <= 1e-6 || beats <= 1e-6 {
            return 60.0 / self.interval(0);
        }
        60.0 * beats / (b - a)
    }
}

/// An event: one or more notes struck together.
#[derive(Debug, Clone)]
struct Event {
    t: f64,
    /// Salience (for the beats).
    w: f64,
    low: u8,
    loud: f64,
    long: f64,
}

/// The notes grouped into events, in time order.
fn events(notes: &[Note]) -> Vec<Event> {
    let mut on: Vec<&Note> = notes.iter().filter(|n| n.1.is_finite()).collect();
    on.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut out = Vec::new();
    let mut i = 0;
    while i < on.len() {
        let t0 = on[i].1;
        let j = i + on[i..].iter().take_while(|n| n.1 - t0 < CHORD).count();
        let group = &on[i..j];
        let n = group.len() as f64;
        let t = group.iter().map(|g| g.1).sum::<f64>() / n;
        let low = group.iter().map(|g| g.0).min().unwrap_or(60);
        let loud = group.iter().map(|g| f64::from(g.3) / 127.0).sum::<f64>();
        let long = group.iter().map(|g| (g.2 - g.1).max(0.0)).fold(0.0, f64::max);
        let bass = ((64.0 - f64::from(low)) / 24.0).clamp(0.0, 1.0);
        let w = (0.5 + loud / n) * (1.0 + 0.4 * n.ln()) + 0.6 * bass + 0.3 * (1.0 + long / 0.25).ln().min(2.0);
        out.push(Event { t, w, low, loud, long });
        i = j;
    }
    out
}

/// The inter-onset histogram of the events from `a` to `b` (5 ms bins up to 6 s), smoothed.
fn histogram(ev: &[Event], a: f64, b: f64) -> Vec<f64> {
    const BIN: f64 = 0.005;
    const LEN: usize = 1200;
    let mut h = vec![0.0; LEN];
    let lo = ev.partition_point(|e| e.t < a);
    let hi = ev.partition_point(|e| e.t < b);
    for i in lo..hi {
        for e in &ev[i + 1..hi] {
            let dt = e.t - ev[i].t;
            if dt >= LEN as f64 * BIN {
                break;
            }
            let k = (dt / BIN) as usize;
            h[k] += ev[i].w * e.w;
        }
    }
    // A gaussian of 15 ms.
    let kern: Vec<f64> = (-6i32..=6).map(|d| (-(f64::from(d) * BIN).powi(2) / (2.0 * 0.015f64.powi(2))).exp()).collect();
    (0..LEN).map(|i| kern.iter().enumerate().map(|(k, g)| (i + k).checked_sub(6).and_then(|j| h.get(j)).map_or(0.0, |v| v * g)).sum()).collect()
}

/// The histogram's value at `dt` (interpolated).
fn hist_at(h: &[f64], dt: f64) -> f64 {
    let x = dt / 0.005;
    let i = x.floor() as usize;
    match (h.get(i), h.get(i + 1)) {
        (Some(a), Some(b)) => a + (b - a) * (x - i as f64),
        _ => 0.0,
    }
}

/// How well period `t` explains the histogram: its multiples (a comb).
fn comb(h: &[f64], t: f64) -> f64 {
    [(1.0, 1.0), (2.0, 0.6), (3.0, 0.35), (4.0, 0.5)].iter().map(|(k, c)| c * hist_at(h, k * t)).sum()
}

fn prior(t: f64) -> f64 {
    (-(t / T_PRIOR).log2().powi(2) / (2.0 * PRIOR_OCT * PRIOR_OCT)).exp()
}

/// The candidate periods (1 % apart).
fn periods(lo: f64, hi: f64) -> Vec<f64> {
    let mut out = Vec::new();
    let mut t = lo;
    while t <= hi {
        out.push(t);
        t *= 1.01;
    }
    out
}

/// The whole piece's period (seconds).
fn global_period(ev: &[Event]) -> Option<f64> {
    let (first, last) = (ev.first()?.t, ev.last()?.t);
    let best = |h: &[f64]| {
        periods(T_MIN, T_MAX).into_iter().map(|t| (t, comb(h, t) * prior(t))).filter(|p| p.1 > 0.0).max_by(|a, b| a.1.total_cmp(&b.1)).map(|p| p.0)
    };
    // Each window's own choice (a drifting tempo smears the whole piece's peaks); their median.
    let mut picks: Vec<f64> = Vec::new();
    let mut c = first + WIN / 2.0;
    loop {
        picks.extend(best(&histogram(ev, c - WIN / 2.0, c + WIN / 2.0)));
        if c + WIN / 2.0 >= last {
            break;
        }
        c += WIN_STEP;
    }
    if picks.is_empty() {
        return best(&histogram(ev, f64::MIN, f64::MAX));
    }
    picks.sort_by(f64::total_cmp);
    Some(picks[picks.len() / 2])
}

/// How periodic the playing is: in each window the comb's best over its mean across the
/// periods (about 2 for notes at random), the median of the windows'.
fn periodicity(ev: &[Event]) -> f64 {
    let (Some(first), Some(last)) = (ev.first().map(|e| e.t), ev.last().map(|e| e.t)) else { return 0.0 };
    let mut ratios = Vec::new();
    let mut c = first + WIN / 2.0;
    loop {
        let h = histogram(ev, c - WIN / 2.0, c + WIN / 2.0);
        let s: Vec<f64> = periods(T_MIN, T_MAX).into_iter().map(|t| comb(&h, t)).collect();
        let mean = s.iter().sum::<f64>() / s.len().max(1) as f64;
        if mean > 1e-12 {
            ratios.push(s.iter().copied().fold(0.0, f64::max) / mean);
        }
        if c + WIN / 2.0 >= last {
            break;
        }
        c += WIN_STEP;
    }
    ratios.sort_by(f64::total_cmp);
    ratios.get(ratios.len() / 2).copied().unwrap_or(0.0)
}

/// The local period through the piece: (window centre, period), each window's near the last.
fn local_periods(ev: &[Event], t0: f64) -> Vec<(f64, f64)> {
    let (Some(first), Some(last)) = (ev.first(), ev.last()) else { return Vec::new() };
    let mut out = Vec::new();
    let mut prev: Option<f64> = None;
    let mut c = first.t + WIN / 2.0;
    loop {
        let h = histogram(ev, c - WIN / 2.0, c + WIN / 2.0);
        let near = |t: f64| prev.map_or(1.0, |p: f64| (-((t / p).ln() / 0.08).powi(2) / 2.0).exp());
        let best =
            periods(t0 * 0.75, t0 * 1.34).into_iter().map(|t| (t, comb(&h, t) * near(t))).filter(|p| p.1 > 1e-9).max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((t, _)) = best {
            prev = Some(t);
        }
        out.push((c, prev.unwrap_or(t0)));
        if c + WIN / 2.0 >= last.t {
            break;
        }
        c += WIN_STEP;
    }
    out
}

/// The period at `t` from the local ones (interpolated between window centres).
fn period_at(local: &[(f64, f64)], t: f64, t0: f64) -> f64 {
    let i = local.partition_point(|l| l.0 <= t);
    match (i.checked_sub(1).and_then(|j| local.get(j)), local.get(i)) {
        (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0).max(1e-9),
        (Some(a), None) => a.1,
        (None, Some(b)) => b.1,
        (None, None) => t0,
    }
}

/// The onset strength on frames of [`STEP`] from `start` (`n` of them), its events' mean peak
/// about 1.
fn strength(ev: &[Event], start: f64, n: usize) -> Vec<f64> {
    let mut o = vec![0.0; n];
    let mean_w = ev.iter().map(|e| e.w).sum::<f64>() / ev.len().max(1) as f64;
    for e in ev {
        let c = ((e.t - start) / STEP).round().max(0.0) as usize;
        let lo = c.saturating_sub(6);
        for (f, v) in o.iter_mut().enumerate().take((c + 7).min(n)).skip(lo) {
            *v += e.w / mean_w * (-(start + f as f64 * STEP - e.t).powi(2) / (2.0 * SPREAD * SPREAD)).exp();
        }
    }
    o
}

/// The best way into frame `f` from the frames `lo ..= hi` before it (score, from), each step
/// penalised by its interval against `p` frames; `open`: it may begin here.
fn best_step(score: &[f64], f: usize, lo: usize, hi: usize, p: f64, open: bool) -> (f64, usize) {
    let mut best = (if open { 0.0 } else { f64::NEG_INFINITY }, usize::MAX);
    if f == 0 || lo > hi.min(f - 1) {
        return best;
    }
    for (tau, s) in score.iter().enumerate().take(hi.min(f - 1) + 1).skip(lo) {
        if *s == f64::NEG_INFINITY {
            continue;
        }
        let v = s - TIGHT * ((f - tau) as f64 / p).ln().powi(2);
        if v > best.0 {
            best = (v, tau);
        }
    }
    best
}

/// The beats by dynamic programming (see the module's words) from just before the first event
/// to the last, through every pin.
fn track(ev: &[Event], local: &[(f64, f64)], t0: f64, pins: &[f64]) -> Vec<f64> {
    let (Some(first), Some(last)) = (ev.first(), ev.last()) else { return Vec::new() };
    let start = first.t - 0.05;
    let end = last.t + 0.05;
    let n = ((end - start) / STEP).ceil() as usize + 1;
    let at = |f: usize| start + f as f64 * STEP;
    let frame = |t: f64| ((t - start) / STEP).round().clamp(0.0, (n - 1) as f64) as usize;
    let mut o = strength(ev, start, n);
    let pin_frames: Vec<usize> = pins.iter().filter(|p| **p >= start && **p <= end).map(|p| frame(*p)).collect();
    let period = |f: usize| period_at(local, at(f), t0) / STEP;
    // Frames that cannot be beats: near a pin but not on it.
    let mut banned = vec![false; n];
    for &p in &pin_frames {
        let r = (period(p) * 0.45) as usize;
        for b in banned.iter_mut().take((p + r + 1).min(n)).skip(p.saturating_sub(r)) {
            *b = true;
        }
        banned[p] = false;
        o[p] += 50.0;
    }
    let mut score = vec![f64::NEG_INFINITY; n];
    let mut back = vec![usize::MAX; n];
    for f in (0..n).filter(|f| !banned[*f]) {
        let p = period(f);
        // No step crosses a pin.
        let floor = pin_frames.iter().copied().filter(|q| *q < f).max();
        let lo = f.saturating_sub((p * 2.0) as usize).max(floor.unwrap_or(0));
        let hi = f.saturating_sub((p * 0.5).max(1.0) as usize);
        let (best, from) = best_step(&score, f, lo, hi, p, floor.is_none() && (f as f64) < p * 1.2);
        if best > f64::NEG_INFINITY {
            score[f] = o[f] + best;
            back[f] = from;
        }
    }
    // The last beat: the best in the last period (not before the last pin).
    let tail = n.saturating_sub(period(n - 1) as usize).max(pin_frames.iter().copied().max().unwrap_or(0));
    let Some(mut f) = (tail..n).filter(|f| score[*f] > f64::NEG_INFINITY).max_by(|a, b| score[*a].total_cmp(&score[*b])) else { return Vec::new() };
    let mut out = vec![at(f)];
    while back[f] != usize::MAX {
        f = back[f];
        out.push(at(f));
    }
    out.reverse();
    refine(&mut out, ev, pins);
    out
}

/// Each beat moved onto the events within 40 ms of it (their salience-weighted mean), a pinned
/// one left where it is.
fn refine(beats: &mut [f64], ev: &[Event], pins: &[f64]) {
    for b in beats.iter_mut() {
        if pins.iter().any(|p| (p - *b).abs() < STEP) {
            continue;
        }
        let lo = ev.partition_point(|e| e.t < *b - 0.04);
        let near = ev[lo..].iter().take_while(|e| e.t <= *b + 0.04);
        let (sw, st) = near.fold((0.0, 0.0), |(sw, st), e| (sw + e.w, st + e.w * e.t));
        if sw > 0.0 {
            *b = st / sw;
        }
    }
}

/// Per beat: (accent, chroma of what sounds from it to the next beat).
fn accents(beats: &[f64], ev: &[Event], notes: &[Note]) -> (Vec<f64>, Vec<[f64; 12]>) {
    let n = beats.len();
    let iv = |i: usize| {
        if i + 1 < n {
            beats[i + 1] - beats[i]
        } else if i > 0 {
            beats[i] - beats[i - 1]
        } else {
            0.5
        }
    };
    let mut chroma = vec![[0.0f64; 12]; n];
    for &(p, a, b, v) in notes {
        let i0 = beats.partition_point(|x| *x <= a).saturating_sub(1);
        for (i, c) in chroma.iter_mut().enumerate().skip(i0) {
            let (s, e) = (beats[i], beats[i] + iv(i));
            if s >= b {
                break;
            }
            let overlap = (b.min(e) - a.max(s)).max(0.0);
            c[usize::from(p % 12)] += overlap / iv(i) * (0.3 + f64::from(v) / 127.0);
        }
    }
    let median_low = {
        let mut l: Vec<u8> = ev.iter().map(|e| e.low).collect();
        l.sort_unstable();
        f64::from(l.get(l.len() / 2).copied().unwrap_or(60))
    };
    // (bass, loud, long, change) per beat.
    let mut raw: Vec<[f64; 4]> = Vec::with_capacity(n);
    for (i, &b) in beats.iter().enumerate() {
        let tol = 0.15 * iv(i);
        let lo = ev.partition_point(|e| e.t < b - tol);
        let near: Vec<&Event> = ev[lo..].iter().take_while(|e| e.t <= b + tol).collect();
        let low = near.iter().map(|e| e.low).min();
        let bass = low.map_or(-0.5, |l| ((median_low - f64::from(l)) / 12.0).clamp(-1.0, 1.5));
        let loud = near.iter().map(|e| e.loud).sum::<f64>();
        let long = near.iter().map(|e| e.long / iv(i)).fold(0.0, f64::max).min(4.0);
        let change = if i == 0 { 0.0 } else { 1.0 - cosine(&chroma[i], &chroma[i - 1]) };
        raw.push([bass, loud, long, change]);
    }
    let weights = [1.5, 0.3, 0.7, 1.0];
    let mut acc = vec![0.0; n];
    for (k, w) in weights.iter().enumerate() {
        let col: Vec<f64> = raw.iter().map(|r| r[k]).collect();
        let mean = col.iter().sum::<f64>() / n.max(1) as f64;
        let sd = (col.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n.max(1) as f64).sqrt();
        if sd > 1e-9 {
            for (a, v) in acc.iter_mut().zip(&col) {
                *a += w * (v - mean) / sd;
            }
        }
    }
    (acc, chroma)
}

fn cosine(a: &[f64; 12], b: &[f64; 12]) -> f64 {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f64>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f64>().sqrt();
    if na < 1e-9 || nb < 1e-9 { 1.0 } else { dot / (na * nb) }
}

/// How alike the music is `lag` beats apart (mean cosine of the beats' chroma).
fn repetition(chroma: &[[f64; 12]], lag: usize) -> f64 {
    let pairs: Vec<f64> = (lag..chroma.len()).map(|i| cosine(&chroma[i], &chroma[i - lag])).collect();
    if pairs.is_empty() { 0.0 } else { pairs.iter().sum::<f64>() / pairs.len() as f64 }
}

/// How much the beats `phase` mod `m` stand out from the rest.
fn contrast(acc: &[f64], m: usize, phase: usize) -> f64 {
    let (mut on, mut off, mut non, mut noff) = (0.0, 0.0, 0usize, 0usize);
    for (i, a) in acc.iter().enumerate() {
        if i % m == phase {
            on += a;
            non += 1;
        } else {
            off += a;
            noff += 1;
        }
    }
    if non == 0 || noff == 0 {
        return 0.0;
    }
    on / non as f64 - off / noff as f64
}

/// Beats to a bar and the first downbeat's index, and how clear that was (0 … 1).
fn metre(acc: &[f64], chroma: &[[f64; 12]], forced: Option<u8>) -> (u8, usize, f64) {
    let mut best = (4u8, 0usize, f64::NEG_INFINITY, 0.0);
    for m in [3u8, 4] {
        if forced.is_some_and(|f| f != m) {
            continue;
        }
        let mu = usize::from(m);
        let other = if m == 3 { 4 } else { 3 };
        let rep = repetition(chroma, mu) - repetition(chroma, other);
        for phase in 0..mu {
            let c = contrast(acc, mu, phase);
            let s = c + 1.5 * rep + if m == 4 { 0.1 } else { 0.0 };
            if s > best.2 {
                best = (m, phase, s, c);
            }
        }
    }
    (best.0, best.1, (best.3 / 2.0).clamp(0.0, 1.0))
}

/// The bar starts: from `phase` every `m` beats, the count starting again on each pinned beat.
fn bar_starts(beats: &[f64], m: u8, phase: usize, pins: &[f64]) -> Vec<usize> {
    let m = usize::from(m.max(1));
    let mut anchors: Vec<usize> = pins.iter().filter_map(|p| beats.iter().position(|b| (b - p).abs() < STEP * 1.5)).collect();
    anchors.sort_unstable();
    anchors.dedup();
    let Some(&first) = anchors.first() else { return (phase % m..beats.len()).step_by(m).collect() };
    let mut out: Vec<usize> = (first % m..first).step_by(m).collect();
    for (k, a) in anchors.iter().enumerate() {
        let next = anchors.get(k + 1).copied().unwrap_or(beats.len());
        out.extend((*a..next).step_by(m));
    }
    out
}

/// How sure the map is (see the module's words).
fn confidence(beats: &[f64], ev: &[Event], clear: f64) -> f32 {
    if beats.len() < 4 {
        return 0.0;
    }
    let map = TempoMap { beats: beats.to_vec(), bar_starts: Vec::new(), beats_per_bar: 4, confidence: 0.0 };
    let (mut on, mut all) = (0.0, 0.0);
    for e in ev {
        let b = map.beat_at(e.t);
        // On a beat (a tenth either way) counts whole, halfway between counts half.
        let off = (b - b.round()).abs();
        all += e.w;
        if off <= 0.1 {
            on += e.w;
        } else if (off - 0.5).abs() <= 0.1 {
            on += 0.5 * e.w;
        }
    }
    let fit = ((on / all.max(1e-9) - 0.4) / 0.45).clamp(0.0, 1.0);
    let ratios: Vec<f64> = beats.windows(3).map(|w| ((w[2] - w[1]) / (w[1] - w[0]).max(1e-6)).ln().abs()).collect();
    let jitter = ratios.iter().sum::<f64>() / ratios.len().max(1) as f64;
    let steady = (1.0 - jitter / 0.25).clamp(0.0, 1.0);
    (fit * (0.5 + 0.5 * steady) * (0.7 + 0.3 * clear)) as f32
}

/// The tempo map of `notes` with `fix` applied (None: too few events, or none found).
pub fn analyse(notes: &[Note], fix: &Corrections) -> Option<TempoMap> {
    let ev = events(notes);
    if ev.len() < MIN_EVENTS {
        return None;
    }
    let t0 = global_period(&ev)? / 2f64.powi(i32::from(fix.level));
    let local: Vec<(f64, f64)> = if fix.level == 0 {
        local_periods(&ev, t0)
    } else {
        local_periods(&ev, t0 * 2f64.powi(i32::from(fix.level))).into_iter().map(|(c, t)| (c, t / 2f64.powi(i32::from(fix.level)))).collect()
    };
    let beats = track(&ev, &local, t0, &fix.pins);
    if beats.len() < 4 {
        return None;
    }
    let (acc, chroma) = accents(&beats, &ev, notes);
    let (m, phase, clear) = metre(&acc, &chroma, fix.metre);
    let phase = (phase + usize::from(fix.shift)) % usize::from(m);
    let bar_starts = bar_starts(&beats, m, phase, &fix.pins);
    let periodic = ((periodicity(&ev) - 2.5) / 2.5).clamp(0.0, 1.0) as f32;
    let confidence = confidence(&beats, &ev, clear) * (0.4 + 0.6 * periodic);
    Some(TempoMap { beats, bar_starts, beats_per_bar: m, confidence })
}

#[cfg(test)]
#[path = "beats_tests.rs"]
pub(super) mod tests;
