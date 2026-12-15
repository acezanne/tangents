//! The envelope the note-triggered ducks share (tg-duck, and tg-noise's `pump`): triggers
//! handed over by the host at sample offsets (some up to the lookahead early), a ramp to each
//! hit's peak, a hold, and a release back, a pure function of the triggers' sample times (so a
//! bounce ducks as the live transport does). One value `r` (0 … 1 of the depth) a sample.

use super::{MIN_RAMP_MS, curve, onset_ms};
use crate::util::{flush, ms_to_samples};

/// Triggers kept waiting at once.
const PENDING: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Ramp { from: f32, to: f32, at: u32, len: u32 },
    Hold { level: f32, left: u32 },
    Release { from: f32, at: u32, len: u32 },
}

/// The envelope's state.
pub(crate) struct KeyEnv {
    /// Waiting triggers: when they fire, how long the ramp, their peak; sorted by time.
    pending: [(i64, u32, f32); PENDING],
    n_pending: usize,
    phase: Phase,
    /// The envelope now.
    pub(crate) r: f32,
    /// Triggers fired so far (never reset).
    pub(crate) hits: u64,
}

impl KeyEnv {
    pub(crate) fn new() -> KeyEnv {
        KeyEnv { pending: [(0, 0, 0.0); PENDING], n_pending: 0, phase: Phase::Idle, r: 0.0, hits: 0 }
    }

    /// Forgets the triggers waiting and the envelope.
    pub(crate) fn reset(&mut self) {
        self.n_pending = 0;
        self.phase = Phase::Idle;
        self.r = 0.0;
    }

    /// Forgets the triggers waiting (the envelope under way goes on).
    pub(crate) fn clear_pending(&mut self) {
        self.n_pending = 0;
    }

    /// A trigger `offset` frames after the clock `clock`: `onset_x` is the onset travel, `vel_k`
    /// how much a soft hit ducks less (0 … 1).
    pub(crate) fn trigger(&mut self, clock: i64, offset: usize, velocity: u8, sr: f32, onset_x: f32, vel_k: f32) {
        let onset = onset_ms(onset_x);
        let early = ms_to_samples((-onset).max(0.0), sr) as i64;
        let shortest = (ms_to_samples(MIN_RAMP_MS, sr) as u32).max(1);
        let hit = clock.saturating_add(offset as i64);
        // Anticipated: the ramp starts that much before the hit (never before now) and ends on
        // it; else it starts on the hit and lasts the attack.
        let at = (hit - early).max(clock);
        let ramp =
            if early > 0 { u32::try_from(hit - at).unwrap_or(0).max(shortest) } else { (ms_to_samples(onset.max(0.0), sr) as u32).max(shortest) };
        let peak = 1.0 - vel_k * (1.0 - f32::from(velocity.min(127)) / 127.0);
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

    /// Fires the triggers due at `now`, then steps one sample: the envelope. `hold` and `release`
    /// in samples (asked when a phase begins), `curve_x` the release's curve travel.
    pub(crate) fn step(&mut self, now: i64, hold: impl Fn() -> u32, release: impl Fn() -> u32, curve_x: f32) -> f32 {
        while self.n_pending > 0 && self.pending[0].0 <= now {
            let (_, len, peak) = self.pending[0];
            self.pending.copy_within(1..self.n_pending, 0);
            self.n_pending -= 1;
            let to = peak.max(self.r);
            self.phase = Phase::Ramp { from: self.r, to, at: 0, len: len.max(1) };
            self.hits += 1;
        }
        self.phase = match self.phase {
            Phase::Idle => Phase::Idle,
            Phase::Ramp { from, to, at, len } => {
                let u = (at + 1) as f32 / len as f32;
                self.r = from + (to - from) * u.min(1.0);
                if at + 1 >= len {
                    let h = hold();
                    if h > 0 { Phase::Hold { level: to, left: h } } else { Phase::Release { from: to, at: 0, len: release() } }
                } else {
                    Phase::Ramp { from, to, at: at + 1, len }
                }
            }
            Phase::Hold { level, left } => {
                self.r = level;
                if left <= 1 { Phase::Release { from: level, at: 0, len: release() } } else { Phase::Hold { level, left: left - 1 } }
            }
            Phase::Release { from, at, len } => {
                let u = 1.0 - (at + 1) as f32 / len as f32;
                self.r = flush(from * curve(u, curve_x));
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
}
