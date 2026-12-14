//! The amp's pitch tracker: what note the input plays, for the tuner and for the room feedback's
//! strings. Monophonic, from about 30 Hz (a five-string bass's low B) to about 1.4 kHz.
//!
//! **The method** (the normalised square difference function, worked out here from its
//! definition): for a frame `x` of `N` samples and a lag `τ`,
//!
//! ```text
//! r(τ) = Σ x[j]·x[j+τ]          m(τ) = Σ (x[j]² + x[j+τ]²)          (j = 0 … N-τ-1)
//! n(τ) = 2·r(τ) / m(τ)          (−1 … 1; 1 where the frame repeats itself after τ)
//! ```
//!
//! The period is the first lag whose positive lobe peaks near the highest peak (at least
//! `KEY` of it): later lobes are its multiples (an octave too low), and a lobe at half the
//! period (a strong second harmonic, a weak fundamental) never comes near a whole period's. The
//! peak's height is the reading's clarity (noise stays low). A parabola through the peak and its
//! neighbours places it between samples, and then the same is done at the furthest multiple of
//! the period the frame holds, divided back: high notes, whose periods are few samples, are
//! timed over many periods.
//!
//! **Its cost**: the input is low-passed and decimated to about 12 kHz, kept in a ring; twenty
//! times a second the latest frame is copied out and its lags are worked through a few per
//! decimated sample, so no block carries the whole analysis. Fixed buffers: nothing allocates.
//! A quiet frame (under -80 dBFS) is not analysed at all.

/// The decimated rate aimed at (Hz).
const RATE: f32 = 12_000.0;
/// The ring and the frame analysed (decimated samples).
const RING: usize = 2048;
const FRAME: usize = 1536;
/// The longest lag the buffers hold (30 Hz at up to 16.8 kHz).
const MAX_LAG: usize = 560;
/// The range (Hz).
pub const LOW_HZ: f32 = 30.0;
pub const HIGH_HZ: f32 = 1400.0;
/// The peak picking's threshold (of the highest peak) and the least clarity read as a note.
const KEY: f32 = 0.9;
const CLARITY: f32 = 0.8;
/// Frames quieter than this (rms) are not analysed.
const QUIET: f32 = 1e-4;
/// Analyses per second.
const PER_SECOND: f32 = 20.0;

/// A reading: the frequency (Hz) and how clearly periodic the frame was (0 … 1).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pitch {
    pub hz: f32,
    pub clarity: f32,
}

#[derive(Debug, Clone)]
pub struct Tracker {
    factor: usize,
    rate: f32,
    lp: [f32; 2],
    lp_k: f32,
    acc: f32,
    count: usize,
    ring: [f32; RING],
    head: usize,
    filled: usize,
    frame: [f32; FRAME],
    nsdf: [f32; MAX_LAG + 2],
    /// The lag range for this rate.
    min_lag: usize,
    max_lag: usize,
    /// The analysis under way: the next lag (0: none), the running `m(τ)`.
    lag: usize,
    m: f32,
    per_step: usize,
    since: usize,
    every: usize,
    /// The latest reading (None: no clear note), and how many analyses have finished.
    pub found: Option<Pitch>,
    pub analyses: u32,
}

impl Default for Tracker {
    fn default() -> Self {
        let mut t = Tracker {
            factor: 4,
            rate: RATE,
            lp: [0.0; 2],
            lp_k: 0.0,
            acc: 0.0,
            count: 0,
            ring: [0.0; RING],
            head: 0,
            filled: 0,
            frame: [0.0; FRAME],
            nsdf: [0.0; MAX_LAG + 2],
            min_lag: 2,
            max_lag: MAX_LAG,
            lag: 0,
            m: 0.0,
            per_step: 1,
            since: 0,
            every: 600,
            found: None,
            analyses: 0,
        };
        t.prepare(48_000.0);
        t
    }
}

impl Tracker {
    pub fn prepare(&mut self, sr: f32) {
        let sr = if sr.is_finite() && sr > 1000.0 { sr } else { 48_000.0 };
        self.factor = ((sr / RATE).round() as usize).max(1);
        self.rate = sr / self.factor as f32;
        // Two one-poles at a tenth of the decimated rate (1.2 kHz): against folding, and so a
        // bright pluck's peaks in the function are round enough for the parabola.
        self.lp_k = (-std::f32::consts::TAU * 0.1 * self.rate / sr).exp();
        self.min_lag = ((self.rate / HIGH_HZ).floor() as usize).max(2);
        self.max_lag = ((self.rate / LOW_HZ).ceil() as usize).min(MAX_LAG);
        self.every = (self.rate / PER_SECOND) as usize;
        // The lags, finished well within one interval.
        self.per_step = self.max_lag.div_ceil((self.every * 3 / 4).max(1)).max(1);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.lp = [0.0; 2];
        (self.acc, self.count) = (0.0, 0);
        self.ring = [0.0; RING];
        (self.head, self.filled) = (0, 0);
        (self.lag, self.since) = (0, 0);
        self.found = None;
    }

    /// The decimated rate (Hz).
    pub fn rate(&self) -> f32 {
        self.rate
    }

    /// One host sample in.
    #[inline]
    pub fn push(&mut self, x: f32) {
        let x = if x.is_finite() { x } else { 0.0 };
        let k = self.lp_k;
        self.lp[0] = crate::util::flush(x + (self.lp[0] - x) * k);
        self.lp[1] = crate::util::flush(self.lp[0] + (self.lp[1] - self.lp[0]) * k);
        self.acc += self.lp[1];
        self.count += 1;
        if self.count < self.factor {
            return;
        }
        let v = self.acc / self.factor as f32;
        (self.acc, self.count) = (0.0, 0);
        self.ring[self.head] = v;
        self.head = (self.head + 1) % RING;
        self.filled = (self.filled + 1).min(RING);
        self.step();
    }

    /// One decimated sample's share of the analysis.
    fn step(&mut self) {
        if self.lag > 0 {
            for _ in 0..self.per_step {
                self.lag_once();
                if self.lag == 0 {
                    break;
                }
            }
            return;
        }
        self.since += 1;
        if self.since >= self.every && self.filled >= FRAME {
            self.since = 0;
            self.begin();
        }
    }

    /// Copies the latest frame out and starts its analysis (or reads it as silence).
    fn begin(&mut self) {
        let start = (self.head + RING - FRAME) % RING;
        let mut mean = 0.0f32;
        for (i, f) in self.frame.iter_mut().enumerate() {
            *f = self.ring[(start + i) % RING];
            mean += *f;
        }
        // Without its offset (a lobe needs the function to cross zero).
        mean /= FRAME as f32;
        let mut energy = 0.0f32;
        for f in &mut self.frame {
            *f -= mean;
            energy += *f * *f;
        }
        if (energy / FRAME as f32).sqrt() < QUIET {
            self.found = None;
            self.analyses = self.analyses.wrapping_add(1);
            return;
        }
        // m(0), then each lag takes off the two squares that leave the window.
        self.m = 2.0 * energy;
        self.nsdf[0] = 1.0;
        self.lag = 1;
    }

    fn lag_once(&mut self) {
        let tau = self.lag;
        let n = FRAME;
        let a = self.frame[tau - 1];
        let b = self.frame[n - tau];
        self.m -= a * a + b * b;
        let r: f32 = self.frame[..n - tau].iter().zip(&self.frame[tau..]).map(|(x, y)| x * y).sum();
        self.nsdf[tau] = if self.m > 1e-12 { (2.0 * r / self.m).clamp(-1.0, 1.0) } else { 0.0 };
        if tau > self.max_lag {
            self.lag = 0;
            self.found = self.pick();
            self.analyses = self.analyses.wrapping_add(1);
        } else {
            self.lag += 1;
        }
    }

    /// The period from the finished function (see the module's notes).
    fn pick(&self) -> Option<Pitch> {
        let top = self.max_lag;
        let n = &self.nsdf[..=top + 1];
        // Past the zero lag's lobe: the positive lobes' peaks.
        let mut tau = 1;
        while tau < top && n[tau] > 0.0 {
            tau += 1;
        }
        let mut peaks = [(0usize, 0.0f32); 64];
        let mut count = 0;
        let mut best = 0.0f32;
        while tau < top && count < peaks.len() {
            while tau < top && n[tau] <= 0.0 {
                tau += 1;
            }
            let (mut at, mut v) = (tau, f32::MIN);
            while tau < top && n[tau] > 0.0 {
                if n[tau] > v {
                    (at, v) = (tau, n[tau]);
                }
                tau += 1;
            }
            // A lobe cut off by the end of the range counts only if it already turned down.
            if v > 0.0 && (tau < top || at + 1 < tau) {
                peaks[count] = (at, v);
                count += 1;
                best = best.max(v);
            }
        }
        let &(at, clarity) = peaks[..count].iter().find(|(_, v)| *v >= KEY * best)?;
        if clarity < CLARITY || at < self.min_lag || at > self.max_lag {
            return None;
        }
        let t0 = parabola(n, at);
        // Timed over as many periods as the range holds.
        let k = ((0.9 * top as f32) / t0).floor().max(1.0);
        let mut period = t0;
        if k >= 2.0 {
            let guess = (k * t0).round() as usize;
            let (lo, hi) = (guess.saturating_sub(2).max(1), (guess + 2).min(top));
            if let Some(m) = (lo..=hi).max_by(|x, y| n[*x].total_cmp(&n[*y]))
                && n[m] > 0.5 * clarity
                && m > lo
                && m < hi
            {
                period = parabola(n, m) / k;
            }
        }
        let hz = self.rate / period;
        (hz.is_finite() && (LOW_HZ * 0.97..=HIGH_HZ * 1.03).contains(&hz)).then_some(Pitch { hz, clarity })
    }
}

/// A parabola's vertex through `n[i - 1]`, `n[i]`, `n[i + 1]`: where the peak lies (in lags).
fn parabola(n: &[f32], i: usize) -> f32 {
    let (a, b, c) = (n[i - 1], n[i], n.get(i + 1).copied().unwrap_or(n[i]));
    let d = a - 2.0 * b + c;
    let shift = if d.abs() > 1e-12 { 0.5 * (a - c) / d } else { 0.0 };
    i as f32 + shift.clamp(-0.5, 0.5)
}

/// A frequency as a MIDI note number with its fraction (A4 = 440 Hz = 69).
pub fn note_of(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// The tuner's readout, steadied: the median of the last few readings, and a note that only
/// changes when the pitch is clearly nearer another one (so it does not flicker between two
/// neighbours on a note played between them).
#[derive(Debug, Clone, Copy, Default)]
pub struct Steady {
    last: [f32; 5],
    len: usize,
    misses: u32,
    note: Option<i32>,
}

impl Steady {
    /// A new reading in (None: no clear note): the note shown and its offset in cents, if any.
    pub fn feed(&mut self, r: Option<Pitch>) -> Option<(i32, f32)> {
        let Some(p) = r else {
            self.misses += 1;
            // A few missed readings (a pluck's attack, a breath between notes) keep the last.
            if self.misses > 4 {
                *self = Steady::default();
            }
            return self.shown();
        };
        self.misses = 0;
        let v = note_of(p.hz);
        // A jump of more than a semitone from the readings kept: a new note, start over.
        if self.len > 0 && (v - self.median()).abs() > 1.0 {
            self.len = 0;
        }
        if self.len == self.last.len() {
            self.last.rotate_left(1);
            self.len -= 1;
        }
        self.last[self.len] = v;
        self.len += 1;
        let m = self.median();
        self.note = match self.note {
            Some(n) if (m - n as f32).abs() < 0.65 => Some(n),
            _ => Some(m.round() as i32),
        };
        self.shown()
    }

    fn median(&self) -> f32 {
        let mut s = self.last;
        let s = &mut s[..self.len.max(1)];
        s.sort_by(f32::total_cmp);
        s[s.len() / 2]
    }

    fn shown(&self) -> Option<(i32, f32)> {
        let n = self.note?;
        (self.len > 0).then(|| (n, 100.0 * (self.median() - n as f32)))
    }
}
