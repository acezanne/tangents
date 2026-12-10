//! tg-duck: ducking fired by notes. The level dips each time the source plays a note (a drum
//! row's hit, or any note of an instrument) and comes back: the "sidechain" pump of a bass under
//! the kick, without listening to any audio.
//!
//! **Triggers.** The host hands the source's note-ons to the instance as `note_on`s at their
//! sample offsets from the start of the next block; those of scheduled notes arrive up to
//! [`LOOKAHEAD_MS`] early (offsets past the block), so the duck may start before its hit with
//! no latency. `source` names the track (its id; 0: none) and `note` the pitch listened to
//! (-1: every note), for the host; the instance itself only filters by `note`.
//!
//! **The envelope**, as a fraction `r` of the depth (0 none … 1 all of it): from the hit (or
//! `onset`'s anticipation before it) a ramp up to the hit's peak, at least [`MIN_RAMP_MS`] long
//! (click-free), as long as the anticipation or the attack; then `hold`; then the release back
//! to 0 over `release` (20 ms … 1 s, log; in `sync` a note value), shaped by `curve`: 0 snappy
//! (most of the way back at once, then slowly), 0.5 linear, 1 an S (stays down, then swells
//! back: the pump). A hit while one is under way starts from where the level is, never lower.
//!
//! **Depth**: 0 … 48 dB of reduction, the top of the travel is silence. **Velocity**: how much
//! a soft hit ducks less (0: all alike; 1: in proportion to velocity). **Low**: from 30 Hz up,
//! mostly what is below that frequency is ducked (a gentle complementary split: the highs pass
//! untouched, and with no reduction the two add back to the input exactly; a tone a decade
//! below the frequency is ducked to within 17 dB of the depth, so set it well above the notes). **Mix**: how much
//! of the reduction is applied.
//!
//! One gain for all channels (linked). Zero latency. Deterministic: the envelope is a function
//! of the triggers' sample times, so a bounce ducks as the live transport does whatever the
//! block size. The process allocates nothing; denormals are flushed.

use crate::biquad::{Biquad, FilterType};
use crate::params::{Params, lin, param_plumbing, toggle};
use crate::util::{flush, frames_in, ms_to_samples, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Transport, Unit};

/// How early the host hands over scheduled notes (and so the most anticipation), ms.
pub const LOOKAHEAD_MS: f32 = 32.0;
/// tg-duck inserts a channel feeds: the first this many (active, not bypassed) in insert order
/// duck; any further one stays still (its panel says so).
pub const FED_PER_CHANNEL: usize = 2;
/// The anticipation at the left of the onset travel, and the slowest attack at its right, ms.
pub const ANTICIPATE_MS: f32 = 30.0;
pub const ATTACK_MS: f32 = 60.0;
/// The shortest ramp down (a click otherwise), ms.
pub const MIN_RAMP_MS: f32 = 1.0;
/// The release's range (free), ms.
pub const RELEASE_MIN_MS: f32 = 20.0;
pub const RELEASE_MAX_MS: f32 = 1000.0;
/// The deepest reduction short of silence, dB.
pub const MAX_DEPTH_DB: f32 = 48.0;
/// Triggers kept waiting at once.
const PENDING: usize = 64;
/// The display: blocks remembered.
pub const RING: usize = 32;

/// The note values `sync` picks from (quarter notes), and their names.
pub const DIVISIONS: [(f32, &str); 7] = [(0.25, "1/16"), (0.5, "1/8"), (0.75, "1/8."), (1.0, "1/4"), (1.5, "1/4."), (2.0, "1/2"), (4.0, "1 bar")];

static DUCK_PARAMS: [ParamInfo; 11] = [
    lin("source", "Source", 0.0, 16_777_215.0, 0.0, Unit::None),
    lin("note", "Note", -1.0, 127.0, -1.0, Unit::None),
    lin("release", "Release", 0.0, 1.0, 0.45, Unit::None),
    lin("depth", "Depth", 0.0, 1.0, 0.5, Unit::None),
    toggle("sync", "Sync", false),
    lin("onset", "Onset", 0.0, 1.0, ONSET_ZERO, Unit::None),
    lin("curve", "Curve", 0.0, 1.0, 0.35, Unit::None),
    lin("hold", "Hold", 0.0, 250.0, 0.0, Unit::Ms),
    lin("velocity", "Velocity", 0.0, 100.0, 25.0, Unit::Percent),
    lin("low", "Low", 0.0, 600.0, 0.0, Unit::Hz),
    lin("mix", "Mix", 0.0, 100.0, 100.0, Unit::Percent),
];

/// Where the onset travel is neither early nor late.
pub const ONSET_ZERO: f32 = ANTICIPATE_MS / (ANTICIPATE_MS + ATTACK_MS);

pub static DUCK_INFO: PluginInfo = PluginInfo {
    id: "tg-duck",
    name: "tg-duck",
    short_name: "tg-duck",
    category: Category::Dynamics,
    params: &DUCK_PARAMS,
    is_instrument: false,
    audiosuite: false,
};

/// The release (ms) for travel `x` (free).
pub fn release_ms(x: f32) -> f32 {
    RELEASE_MIN_MS * (RELEASE_MAX_MS / RELEASE_MIN_MS).powf(x.clamp(0.0, 1.0))
}

/// The note value travel `x` picks in sync.
pub fn division(x: f32) -> usize {
    (x.clamp(0.0, 1.0) * (DIVISIONS.len() - 1) as f32).round() as usize
}

/// The release (ms) in sync at `tempo`.
pub fn synced_ms(x: f32, tempo: f64) -> f32 {
    let tempo = if tempo.is_finite() && tempo > 1.0 { tempo as f32 } else { 120.0 };
    DIVISIONS[division(x)].0 * 60_000.0 / tempo
}

/// The onset (ms) for travel `x`: negative, ahead of the hit; positive, an attack after it.
pub fn onset_ms(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x < ONSET_ZERO { -ANTICIPATE_MS * (1.0 - x / ONSET_ZERO) } else { ATTACK_MS * (x - ONSET_ZERO) / (1.0 - ONSET_ZERO) }
}

/// The reduction (dB, positive) for depth travel `y`; none at the top (silence). Square law, so
/// the musical depths (6 to 18 dB) take the middle of the travel: 12 dB half way.
pub fn depth_db(y: f32) -> Option<f32> {
    let y = y.clamp(0.0, 1.0);
    (y < 0.999).then_some(MAX_DEPTH_DB * y * y)
}

/// The travel for a reduction of `db` (the inverse of [`depth_db`], for drawing).
pub fn depth_y(db: f32) -> f32 {
    (db / MAX_DEPTH_DB).clamp(0.0, 1.0).sqrt()
}

/// The release's shape: how much of the reduction is left when `u` (1 … 0) of the release is.
pub fn curve(u: f32, c: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    let c = c.clamp(0.0, 1.0);
    if c <= 0.5 {
        let snappy = u * u * u;
        snappy + (u - snappy) * (c * 2.0)
    } else {
        let s = u * u * (3.0 - 2.0 * u);
        u + (s - u) * ((c - 0.5) * 2.0)
    }
}

/// The gain for a reduction `r` (0 … 1 of the depth).
pub fn gain(r: f32, depth: Option<f32>) -> f32 {
    let r = r.clamp(0.0, 1.0);
    match depth {
        Some(db) => 10f32.powf(-db * r / 20.0),
        None => 1.0 - r,
    }
}

/// What the instance shows: each of the last [`RING`] blocks' deepest reduction (dB, positive;
/// [`MAX_DEPTH_DB`] + 12 for silence), the newest at `blocks % RING`, and the hits fired so far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DuckReading {
    pub ring: [f32; RING],
    pub frames: [u32; RING],
    pub blocks: u64,
    pub hits: u64,
    /// The reduction now (dB, positive).
    pub now_db: f32,
}

impl Default for DuckReading {
    fn default() -> Self {
        DuckReading { ring: [0.0; RING], frames: [0; RING], blocks: 0, hits: 0, now_db: 0.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Ramp { from: f32, to: f32, at: u32, len: u32 },
    Hold { level: f32, left: u32 },
    Release { from: f32, at: u32, len: u32 },
}

pub struct Duck {
    p: Params,
    sr: f32,
    ch: usize,
    tempo: f64,
    /// The sample clock (start of the next block).
    clock: i64,
    /// Waiting triggers: when they fire, how long the ramp, their peak; sorted by time.
    pending: [(i64, u32, f32); PENDING],
    n_pending: usize,
    phase: Phase,
    r: f32,
    lows: [Biquad; 2],
    low_on: bool,
    reading: DuckReading,
}

impl Default for Duck {
    fn default() -> Self {
        Self::new()
    }
}

impl Duck {
    pub fn new() -> Duck {
        Duck {
            p: Params::new(&DUCK_PARAMS),
            sr: 48_000.0,
            ch: 2,
            tempo: 120.0,
            clock: 0,
            pending: [(0, 0, 0.0); PENDING],
            n_pending: 0,
            phase: Phase::Idle,
            r: 0.0,
            lows: [Biquad::default(), Biquad::default()],
            low_on: false,
            reading: DuckReading::default(),
        }
    }

    fn update(&mut self) {
        let hz = self.p.v(9);
        self.low_on = hz >= 30.0;
        if self.low_on {
            for f in &mut self.lows {
                f.set(FilterType::LowPass, hz.min(0.45 * self.sr), std::f32::consts::FRAC_1_SQRT_2, 0.0, self.sr);
            }
        }
    }

    /// The release now, in samples.
    pub fn release_samples(&self) -> u32 {
        let ms = if self.p.on(4) { synced_ms(self.p.v(2), self.tempo) } else { release_ms(self.p.v(2)) };
        ms_to_samples(ms, self.sr).max(1.0) as u32
    }

    fn hold_samples(&self) -> u32 {
        ms_to_samples(self.p.v(7), self.sr) as u32
    }

    fn fire(&mut self, len: u32, peak: f32) {
        let to = peak.max(self.r);
        self.phase = Phase::Ramp { from: self.r, to, at: 0, len: len.max(1) };
        self.reading.hits += 1;
    }

    /// One sample of the envelope.
    fn step(&mut self) -> f32 {
        self.phase = match self.phase {
            Phase::Idle => Phase::Idle,
            Phase::Ramp { from, to, at, len } => {
                let u = (at + 1) as f32 / len as f32;
                self.r = from + (to - from) * u.min(1.0);
                if at + 1 >= len {
                    let hold = self.hold_samples();
                    if hold > 0 { Phase::Hold { level: to, left: hold } } else { Phase::Release { from: to, at: 0, len: self.release_samples() } }
                } else {
                    Phase::Ramp { from, to, at: at + 1, len }
                }
            }
            Phase::Hold { level, left } => {
                self.r = level;
                if left <= 1 { Phase::Release { from: level, at: 0, len: self.release_samples() } } else { Phase::Hold { level, left: left - 1 } }
            }
            Phase::Release { from, at, len } => {
                let u = 1.0 - (at + 1) as f32 / len as f32;
                self.r = flush(from * curve(u, self.p.v(6)));
                if at + 1 >= len {
                    self.r = 0.0;
                    Phase::Idle
                } else {
                    Phase::Release { from, at: at + 1, len }
                }
            }
        };
        self.r
    }

    /// The reading for the display.
    pub fn reading(&self) -> DuckReading {
        self.reading
    }
}

impl Plugin for Duck {
    param_plumbing!(DUCK_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        self.n_pending = 0;
        self.phase = Phase::Idle;
        self.r = 0.0;
        self.lows.iter_mut().for_each(Biquad::reset);
        self.reading.now_db = 0.0;
    }

    fn set_transport(&mut self, t: &Transport) {
        if t.tempo.is_finite() && t.tempo > 1.0 {
            self.tempo = t.tempo;
        }
    }

    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        let want = self.p.v(1);
        if velocity == 0 || (want >= 0.0 && want.round() as i32 != i32::from(note)) {
            return;
        }
        let onset = onset_ms(self.p.v(5));
        let early = ms_to_samples((-onset).max(0.0), self.sr) as i64;
        let shortest = (ms_to_samples(MIN_RAMP_MS, self.sr) as u32).max(1);
        let hit = self.clock.saturating_add(offset as i64);
        // Anticipated: the ramp starts that much before the hit (never before now) and ends on
        // it; else it starts on the hit and lasts the attack.
        let at = (hit - early).max(self.clock);
        let ramp = if early > 0 {
            u32::try_from(hit - at).unwrap_or(0).max(shortest)
        } else {
            (ms_to_samples(onset.max(0.0), self.sr) as u32).max(shortest)
        };
        let k = self.p.v(8) / 100.0;
        let peak = 1.0 - k * (1.0 - f32::from(velocity.min(127)) / 127.0);
        if self.n_pending >= PENDING {
            return;
        }
        // Kept in time order (a handful at most).
        let mut i = self.n_pending;
        while i > 0 && self.pending[i - 1].0 > at {
            self.pending[i] = self.pending[i - 1];
            i -= 1;
        }
        self.pending[i] = (at, ramp, peak);
        self.n_pending += 1;
    }

    fn all_notes_off(&mut self) {
        self.n_pending = 0;
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len());
        let frames = if ch == 0 { frames } else { frames_in(io, frames, ch) };
        let depth = depth_db(self.p.v(3));
        let mix = self.p.v(10) / 100.0;
        let mut deepest = 0.0f32;
        for n in 0..frames {
            let now = self.clock.saturating_add(n as i64);
            while self.n_pending > 0 && self.pending[0].0 <= now {
                let (_, len, peak) = self.pending[0];
                self.pending.copy_within(1..self.n_pending, 0);
                self.n_pending -= 1;
                self.fire(len, peak);
            }
            let r = self.step();
            let g = 1.0 - mix * (1.0 - gain(r, depth));
            deepest = deepest.max(r);
            if g >= 1.0 {
                if self.low_on {
                    // Keep the split's state running, so a duck starts from the present.
                    for (c, b) in io.iter_mut().take(ch).enumerate() {
                        if let Some(x) = b.get(n).copied() {
                            self.lows[c % 2].process_sample(if x.is_finite() { x } else { 0.0 });
                        }
                    }
                }
                continue;
            }
            for (c, b) in io.iter_mut().take(ch).enumerate() {
                let Some(x) = b.get_mut(n) else { continue };
                let v = if x.is_finite() { *x } else { 0.0 };
                *x = if self.low_on {
                    let low = self.lows[c % 2].process_sample(v);
                    flush(v - low * (1.0 - g))
                } else {
                    v * g
                };
            }
        }
        self.clock = self.clock.saturating_add(frames as i64);
        let db = |r: f32| {
            let g = 1.0 - mix * (1.0 - gain(r, depth));
            if g <= 1e-4 { MAX_DEPTH_DB + 12.0 } else { -20.0 * g.log10() }
        };
        self.reading.blocks += 1;
        let at = (self.reading.blocks % RING as u64) as usize;
        self.reading.ring[at] = db(deepest);
        self.reading.frames[at] = frames as u32;
        self.reading.now_db = db(self.r);
    }

    fn gain_reduction_db(&self) -> f32 {
        self.reading.now_db
    }

    fn duck_reading(&self) -> Option<DuckReading> {
        Some(self.reading)
    }
}

#[cfg(test)]
mod tests;
