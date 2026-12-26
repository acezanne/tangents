//! Muted pitches per track (tangents fork; upstream has no such thing).
//!
//! A runtime filter, not part of the session or its undo history: notes of a track's MIDI clips
//! whose pitch is muted here are not struck (their note-offs still go out, so a note muted while
//! it sounds ends as usual). Live MIDI input is not filtered, so a muted pitch can still be
//! played by hand. tangents uses it to mute drum rows while playing. A pitch whose mute the
//! modulation matrix drives (`ModParam::RowMute`) follows the matrix instead.
//!
//! The host keeps an `Arc` and changes it from any thread; the audio thread only loads atomics,
//! so a change is heard from the next block on without a new session or a restart.

use soundcraft_model::TrackId;
use std::sync::atomic::{AtomicU64, Ordering};

/// How many tracks can have muted pitches at once.
pub const NOTE_MUTE_TRACKS: usize = 16;

const FREE: u64 = u64::MAX;

struct Slot {
    track: AtomicU64,
    lo: AtomicU64,
    hi: AtomicU64,
}

/// Muted pitches (a 128-bit set, bit `n` for pitch `n`) for up to [`NOTE_MUTE_TRACKS`] tracks.
pub struct NoteMutes {
    slots: [Slot; NOTE_MUTE_TRACKS],
}

impl Default for NoteMutes {
    fn default() -> Self {
        NoteMutes { slots: std::array::from_fn(|_| Slot { track: AtomicU64::new(FREE), lo: AtomicU64::new(0), hi: AtomicU64::new(0) }) }
    }
}

impl NoteMutes {
    pub fn new() -> Self {
        Self::default()
    }

    /// Mutes exactly `pitches` (bit `n`: pitch `n`) on `track`. False when every slot is taken by
    /// other tracks (nothing changes then). Not for the audio thread's own use, but safe there.
    pub fn set(&self, track: TrackId, pitches: u128) -> bool {
        let slot = self.slots.iter().find(|s| s.track.load(Ordering::Acquire) == track.0);
        let slot = match slot {
            Some(s) => s,
            None if pitches == 0 => return true,
            None => match self.slots.iter().find(|s| s.track.compare_exchange(FREE, track.0, Ordering::AcqRel, Ordering::Acquire).is_ok()) {
                Some(s) => s,
                None => return false,
            },
        };
        slot.lo.store(pitches as u64, Ordering::Release);
        slot.hi.store((pitches >> 64) as u64, Ordering::Release);
        true
    }

    /// Frees the slots of the tracks `keep` says no to (tracks that went), so they never fill
    /// up with tracks that are not there any more. Their pitches are cleared first: a track
    /// that takes the slot next never sees them.
    pub fn retain(&self, keep: impl Fn(TrackId) -> bool) {
        for s in &self.slots {
            let t = s.track.load(Ordering::Acquire);
            if t != FREE && !keep(TrackId(t)) {
                s.lo.store(0, Ordering::Release);
                s.hi.store(0, Ordering::Release);
                s.track.store(FREE, Ordering::Release);
            }
        }
    }

    /// The pitches muted on `track` (0: none).
    pub fn get(&self, track: TrackId) -> u128 {
        self.slots
            .iter()
            .find(|s| s.track.load(Ordering::Acquire) == track.0)
            .map_or(0, |s| u128::from(s.lo.load(Ordering::Acquire)) | (u128::from(s.hi.load(Ordering::Acquire)) << 64))
    }

    /// Whether `pitch` is muted in the set `mask`.
    pub fn muted(mask: u128, pitch: u8) -> bool {
        pitch < 128 && mask & (1u128 << pitch) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_of_tracks_that_went_are_free_again() {
        let m = NoteMutes::new();
        for t in 0..NOTE_MUTE_TRACKS as u64 {
            assert!(m.set(TrackId(t), 1));
        }
        assert!(!m.set(TrackId(99), 1), "full");
        m.retain(|t| t.0 != 3);
        assert_eq!(m.get(TrackId(3)), 0);
        assert!(m.set(TrackId(99), 4) && m.get(TrackId(99)) == 4 && m.get(TrackId(2)) == 1);
    }
}
