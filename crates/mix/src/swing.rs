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
//! One amount applies to every track, unless a track has its own (up to [`SWING_TRACKS`] tracks
//! can): [`Swing::amount_for`] is the track's own amount, else the global one.
//!
//! The host keeps an `Arc` and changes it from any thread; the audio thread only loads atomics.

use soundcraft_model::TrackId;
use soundcraft_time::TICKS_PER_QUARTER;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// How many tracks can have their own swing at once.
pub const SWING_TRACKS: usize = 16;

const FREE: u64 = u64::MAX;

#[derive(Debug)]
struct Slot {
    track: AtomicU64,
    amount: AtomicU32,
}

/// The swing amount, 0 to 1 (stored as `f32` bits), and tracks' own amounts.
#[derive(Debug)]
pub struct Swing {
    global: AtomicU32,
    tracks: [Slot; SWING_TRACKS],
}

impl Default for Swing {
    fn default() -> Self {
        Swing { global: AtomicU32::new(0), tracks: std::array::from_fn(|_| Slot { track: AtomicU64::new(FREE), amount: AtomicU32::new(0) }) }
    }
}

fn clamped(amount: f32) -> f32 {
    if amount.is_finite() { amount.clamp(0.0, 1.0) } else { 0.0 }
}

impl Swing {
    pub fn new(amount: f32) -> Self {
        let s = Swing::default();
        s.set(amount);
        s
    }

    /// Sets the global amount (clamped to 0..=1; not a number is straight).
    pub fn set(&self, amount: f32) {
        self.global.store(clamped(amount).to_bits(), Ordering::Release);
    }

    /// The global amount.
    pub fn get(&self) -> f32 {
        f32::from_bits(self.global.load(Ordering::Acquire))
    }

    /// Gives `track` its own amount, or (`None`) lets it follow the global one again. False when
    /// every slot is taken by other tracks (nothing changes then). Safe on any thread.
    pub fn set_track(&self, track: TrackId, amount: Option<f32>) -> bool {
        let slot = self.tracks.iter().find(|s| s.track.load(Ordering::Acquire) == track.0);
        match (slot, amount) {
            (Some(s), None) => {
                s.track.store(FREE, Ordering::Release);
                true
            }
            (None, None) => true,
            (Some(s), Some(a)) => {
                s.amount.store(clamped(a).to_bits(), Ordering::Release);
                true
            }
            (None, Some(a)) => {
                // The amount goes in before the slot is claimed, so a reader never sees a stale one.
                let Some(s) = self.tracks.iter().find(|s| s.track.load(Ordering::Acquire) == FREE) else { return false };
                s.amount.store(clamped(a).to_bits(), Ordering::Release);
                s.track.compare_exchange(FREE, track.0, Ordering::AcqRel, Ordering::Acquire).is_ok()
            }
        }
    }

    /// Every track follows the global amount again.
    pub fn clear_tracks(&self) {
        for s in &self.tracks {
            s.track.store(FREE, Ordering::Release);
        }
    }

    /// `track`'s own amount, if it has one.
    pub fn track(&self, track: TrackId) -> Option<f32> {
        self.tracks.iter().find(|s| s.track.load(Ordering::Acquire) == track.0).map(|s| f32::from_bits(s.amount.load(Ordering::Acquire)))
    }

    /// The amount `track` plays with: its own, else the global one.
    pub fn amount_for(&self, track: TrackId) -> f32 {
        self.track(track).unwrap_or_else(|| self.get())
    }

    /// A copy (for a bounce: the same amounts, unaffected by later changes).
    pub fn snapshot(&self) -> Swing {
        let s = Swing::new(self.get());
        for slot in &self.tracks {
            let t = slot.track.load(Ordering::Acquire);
            if t != FREE {
                s.set_track(TrackId(t), Some(f32::from_bits(slot.amount.load(Ordering::Acquire))));
            }
        }
        s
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
    use super::{SWING_TRACKS, Swing, swung_tick};
    use soundcraft_model::TrackId;

    #[test]
    fn a_track_can_have_its_own_amount_and_fall_back_to_the_global_one() {
        let s = Swing::new(0.25);
        assert_eq!(s.amount_for(TrackId(3)), 0.25);
        assert!(s.set_track(TrackId(3), Some(0.8)));
        assert_eq!((s.amount_for(TrackId(3)), s.amount_for(TrackId(4))), (0.8, 0.25));
        assert!(s.set_track(TrackId(3), Some(0.0)), "its own straight, not the global");
        assert_eq!(s.amount_for(TrackId(3)), 0.0);
        let copy = s.snapshot();
        assert!(s.set_track(TrackId(3), None));
        assert_eq!(s.amount_for(TrackId(3)), 0.25, "follows the global again");
        assert_eq!(copy.amount_for(TrackId(3)), 0.0, "a copy keeps what it had");
        for t in 0..SWING_TRACKS as u64 {
            assert!(s.set_track(TrackId(100 + t), Some(0.5)));
        }
        assert!(!s.set_track(TrackId(999), Some(0.5)), "full");
        assert_eq!(s.amount_for(TrackId(999)), 0.25);
        s.clear_tracks();
        assert_eq!((s.track(TrackId(100)), s.amount_for(TrackId(100))), (None, 0.25));
    }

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
