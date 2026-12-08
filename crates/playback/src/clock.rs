//! When things are heard and captured, on one clock (tangents fork).
//!
//! The output and input streams run on their own threads with their own buffers; to put a
//! recording exactly where the performer heard the music, each side notes when its samples meet
//! the air on one process-wide clock ([`now_ns`]): the output when the block starting at a
//! free-running clock position is heard (the callback time plus the output latency the device
//! reports), the input when the first sample of a take was captured (the callback time minus the
//! input latency). The difference of the two is the take's place on the free clock, round-trip
//! latency included, as far as the device reports its latencies.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Instant;

static ORIGIN: OnceLock<Instant> = OnceLock::new();

/// Starts the clock (off the audio thread: the player and the recorder call it when they open).
pub fn start() {
    let _ = ORIGIN.get_or_init(Instant::now);
}

/// Nanoseconds since the clock started (it starts here if [`start`] was not called).
pub fn now_ns() -> u64 {
    u64::try_from(ORIGIN.get_or_init(Instant::now).elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// Where the free-running clock was at a moment it was heard: written by the output callback,
/// read anywhere (a sequence count guards the pair, so a reader never sees half of an update).
#[derive(Debug, Default)]
pub struct Heard {
    /// The output latency the device last reported, in ns + 1 (0: none yet).
    late: AtomicU64,
    seq: AtomicU64,
    at: AtomicI64,
    ns: AtomicU64,
}

impl Heard {
    /// The block starting at free-clock position `at` is heard at `ns`. One writer only.
    /// The output latency the device reports for its latest buffer (callback to playback).
    pub fn note_latency(&self, ns: u64) {
        self.late.store(ns.saturating_add(1), Ordering::Relaxed);
    }

    /// The output latency last noted, if any.
    pub fn latency(&self) -> Option<std::time::Duration> {
        let n = self.late.load(Ordering::Relaxed);
        (n > 0).then(|| std::time::Duration::from_nanos(n - 1))
    }

    pub fn note(&self, at: i64, ns: u64) {
        self.seq.fetch_add(1, Ordering::AcqRel);
        self.at.store(at, Ordering::Release);
        self.ns.store(ns, Ordering::Release);
        self.seq.fetch_add(1, Ordering::AcqRel);
    }

    /// The last pair noted: (free-clock position, when heard), if any.
    pub fn get(&self) -> Option<(i64, u64)> {
        for _ in 0..64 {
            let a = self.seq.load(Ordering::Acquire);
            if a % 2 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let (at, ns) = (self.at.load(Ordering::Acquire), self.ns.load(Ordering::Acquire));
            if self.seq.load(Ordering::Acquire) == a {
                return (a > 0).then_some((at, ns));
            }
        }
        None
    }
}

/// The free-clock position (at the session `rate`) that was being heard at `ns`, from a pair
/// `heard` = (position, when heard).
pub fn position_at(heard: (i64, u64), ns: u64, rate: u32) -> i64 {
    let dt = ns as f64 - heard.1 as f64;
    heard.0 + (dt * f64::from(rate) / 1e9).round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heard_pairs_and_positions() {
        let h = Heard::default();
        assert_eq!(h.get(), None);
        h.note(48_000, 2_000_000_000);
        assert_eq!(h.get(), Some((48_000, 2_000_000_000)));
        // Captured 10 ms before that block was heard: 480 samples earlier on the free clock.
        assert_eq!(position_at((48_000, 2_000_000_000), 1_990_000_000, 48_000), 47_520);
        assert!(now_ns() <= now_ns());
    }
}
