//! Global swing (shuffle) of clip notes (tangents fork; upstream has no such thing).
//!
//! A runtime warp of time, not part of the session: notes stay where they are in the clips (and
//! in every editor); only when they are played does every second 16th of each 8th come later.
//! The amount runs from 0 (straight) to 1, where the off-beat 16th is half a 16th late (the
//! classic 75 % shuffle); about two thirds is a triplet feel.
//!
//! The warp is piecewise linear within each 8th, fixed at the 8th's ends: the first 16th is
//! stretched, the second squeezed. It never decreases, so notes keep their order (and a note's
//! off never comes before its on); notes off the 16th grid move in proportion. It works on the
//! timeline's ticks (bars start on 8ths), so a clip's notes swing the same wherever it sits.
//!
//! The host keeps an `Arc` and changes it from any thread; the audio thread only loads an atomic.

use soundcraft_time::TICKS_PER_QUARTER;
use std::sync::atomic::{AtomicU32, Ordering};

/// The swing amount, 0 to 1 (stored as `f32` bits).
#[derive(Debug, Default)]
pub struct Swing(AtomicU32);

impl Swing {
    pub fn new(amount: f32) -> Self {
        let s = Swing::default();
        s.set(amount);
        s
    }

    /// Sets the amount (clamped to 0..=1; not a number is straight).
    pub fn set(&self, amount: f32) {
        let a = if amount.is_finite() { amount.clamp(0.0, 1.0) } else { 0.0 };
        self.0.store(a.to_bits(), Ordering::Release);
    }

    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Acquire))
    }
}

/// Timeline tick `tick` with swing `amount` (0 to 1) applied.
pub fn swung_tick(tick: f64, amount: f64) -> f64 {
    if amount <= 0.0 || !tick.is_finite() {
        return tick;
    }
    let eighth = TICKS_PER_QUARTER as f64 / 2.0;
    let half = eighth / 2.0;
    // Half a 16th at most, so the second 16th keeps some length.
    let delay = amount.min(1.0) * half / 2.0;
    let start = (tick / eighth).floor() * eighth;
    let p = tick - start;
    let warped = if p <= half { p * (half + delay) / half } else { half + delay + (p - half) * (half - delay) / half };
    start + warped
}

#[cfg(test)]
mod tests {
    use super::{Swing, swung_tick};

    #[test]
    fn straight_at_zero_and_the_off_beat_sixteenth_late_by_half_a_sixteenth_at_full() {
        for t in [0.0, 240.0, 333.0, 480.0, 1000.0] {
            assert_eq!(swung_tick(t, 0.0), t);
        }
        assert_eq!(swung_tick(240.0, 1.0), 360.0, "half a 16th (120 ticks) late");
        assert_eq!(swung_tick(240.0, 0.5), 300.0);
        assert_eq!(swung_tick(480.0, 1.0), 480.0, "the 8ths stay");
        assert_eq!(swung_tick(960.0 + 240.0, 1.0), 960.0 + 360.0, "every 8th the same");
    }

    #[test]
    fn the_warp_keeps_order() {
        let mut last = f64::NEG_INFINITY;
        for t in 0..2000 {
            let w = swung_tick(f64::from(t) * 0.97, 0.8);
            assert!(w >= last, "{t}");
            last = w;
        }
    }

    #[test]
    fn the_amount_is_kept_in_range() {
        assert_eq!(Swing::new(2.0).get(), 1.0);
        assert_eq!(Swing::new(-1.0).get(), 0.0);
        assert_eq!(Swing::new(f32::NAN).get(), 0.0);
        let s = Swing::default();
        s.set(0.25);
        assert_eq!(s.get(), 0.25);
    }
}
