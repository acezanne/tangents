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
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicU8, Ordering};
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
    /// A move of the free clock (a play or a locate) on its way to the audio thread: the pairs
    /// noted before it are stale (see [`Heard::hold`]). `LIVE`, `HELD`, `LANDED`.
    moving: AtomicU8,
}

const LIVE: u8 = 0;
const HELD: u8 = 1;
const LANDED: u8 = 2;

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
        // The first pair noted after a move landed is the moved clock's.
        let _ = self.moving.compare_exchange(LANDED, LIVE, Ordering::AcqRel, Ordering::Relaxed);
    }

    /// The free clock is about to move (a play or a locate was asked for, off the audio thread):
    /// [`Heard::current`] reports nothing until the audio thread has moved it
    /// ([`Heard::landed`]) and a pair of the moved clock is noted.
    pub fn hold(&self) {
        self.moving.store(HELD, Ordering::Release);
    }

    /// The audio thread moved the free clock (as asked for since the last [`Heard::hold`]).
    pub fn landed(&self) {
        let _ = self.moving.compare_exchange(HELD, LANDED, Ordering::AcqRel, Ordering::Relaxed);
    }

    /// As [`Heard::get`], but none while the free clock is moving (its pairs are stale).
    pub fn current(&self) -> Option<(i64, u64)> {
        if self.moving.load(Ordering::Acquire) != LIVE {
            return None;
        }
        self.get()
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

    #[test]
    fn pairs_noted_before_a_move_are_not_current() {
        let h = Heard::default();
        h.note(96_000, 1_000);
        assert_eq!(h.current(), Some((96_000, 1_000)));
        // A play asked for: the stale pair goes, also when noted again before the audio thread
        // moved the clock.
        h.hold();
        assert_eq!(h.current(), None);
        h.note(96_000, 2_000);
        assert_eq!(h.current(), None, "not moved yet");
        h.landed();
        assert_eq!(h.current(), None, "moved, its first pair not noted yet");
        h.note(0, 3_000);
        assert_eq!(h.current(), Some((0, 3_000)));
        assert_eq!(h.get(), Some((0, 3_000)));
    }
}
