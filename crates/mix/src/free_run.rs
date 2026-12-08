//! Free-running audio tracks (tangents fork; upstream has no such thing).
//!
//! A free-running track's audio clips do not restart when the transport loops: they play on a
//! clock of their own that counts from where playback started and runs straight on through every
//! loop wrap. Each clip comes in at its start on that clock, plays to its end, then begins again
//! from its beginning, cycling at its own length (unrelated to the bars) — or, with repeat off,
//! stays silent after its one pass until playback starts again. A field recording under a
//! two-bar loop so keeps going instead of repeating its first seconds.
//!
//! The clock is the player's ([`crate::MixEngine::free_clock`]): set while playing, none
//! otherwise. Offline renders (a bounce) have no clock, so a free-running track renders exactly
//! as any other: one pass of the timeline.
//!
//! A track can also be **bar-locked** ([`FreeRun::set_locked`]): its clip cycles at its own length
//! from an anchor on the free clock, always (never silent before it), so a loop longer than the
//! arrangement plays its whole length in step with the bars, the arrangement wrapping under it.
//! Offline (no clock) a bar-locked track takes the timeline position as its clock: the bounce is
//! the first pass, as heard when playing from the start.
//!
//! Not part of the session: the host keeps an `Arc` and changes it from any thread; the audio
//! thread only loads atomics.

use soundcraft_model::TrackId;
use soundcraft_time::Samples;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};

/// How many tracks can run free at once.
pub const FREE_RUN_TRACKS: usize = 16;

const FREE: u64 = u64::MAX;

/// The free-running tracks, and whether each repeats at its end.
#[derive(Debug)]
pub struct FreeRun {
    tracks: [AtomicU64; FREE_RUN_TRACKS],
    once: [AtomicBool; FREE_RUN_TRACKS],
    /// Bar-locked, and its anchor on the free clock.
    locked: [AtomicBool; FREE_RUN_TRACKS],
    anchor: [AtomicI64; FREE_RUN_TRACKS],
}

impl Default for FreeRun {
    fn default() -> Self {
        FreeRun {
            tracks: std::array::from_fn(|_| AtomicU64::new(FREE)),
            once: std::array::from_fn(|_| AtomicBool::new(false)),
            locked: std::array::from_fn(|_| AtomicBool::new(false)),
            anchor: std::array::from_fn(|_| AtomicI64::new(0)),
        }
    }
}

impl FreeRun {
    /// Lets `track` run free (`Some(repeat)`: cycling at its end, or once), or not (`None`).
    /// False when every slot is taken by other tracks (nothing changes then). Safe on any
    /// thread.
    pub fn set(&self, track: TrackId, mode: Option<bool>) -> bool {
        self.put(track, mode.map(|repeat| (repeat, None)))
    }

    /// Bar-locks `track` with its anchor on the free clock (see the module text), or not
    /// (`None`). False when every slot is taken by other tracks.
    pub fn set_locked(&self, track: TrackId, anchor: Option<Samples>) -> bool {
        self.put(track, anchor.map(|a| (true, Some(a))))
    }

    fn put(&self, track: TrackId, mode: Option<(bool, Option<Samples>)>) -> bool {
        let at = self.tracks.iter().position(|s| s.load(Ordering::Acquire) == track.0);
        let store = |i: usize, (repeat, anchor): (bool, Option<Samples>)| {
            self.once[i].store(!repeat, Ordering::Release);
            self.anchor[i].store(anchor.unwrap_or(0), Ordering::Release);
            self.locked[i].store(anchor.is_some(), Ordering::Release);
        };
        match (at, mode) {
            (None, None) => true,
            (Some(i), None) => {
                self.tracks[i].store(FREE, Ordering::Release);
                true
            }
            (Some(i), Some(m)) => {
                store(i, m);
                true
            }
            (None, Some(m)) => {
                for (i, s) in self.tracks.iter().enumerate() {
                    // The mode first: the slot is read only once it names the track.
                    if s.load(Ordering::Acquire) == FREE {
                        store(i, m);
                        if s.compare_exchange(FREE, track.0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                            return true;
                        }
                    }
                }
                false
            }
        }
    }

    /// `track`'s anchor if it is bar-locked.
    pub fn locked(&self, track: TrackId) -> Option<Samples> {
        if track.0 == FREE {
            return None;
        }
        let i = self.tracks.iter().position(|s| s.load(Ordering::Acquire) == track.0)?;
        self.locked[i].load(Ordering::Acquire).then(|| self.anchor[i].load(Ordering::Acquire))
    }

    /// Whether `track` runs free (not bar-locked): `Some(repeat)`, or `None`.
    pub fn mode(&self, track: TrackId) -> Option<bool> {
        if track.0 == FREE {
            return None;
        }
        let i = self.tracks.iter().position(|s| s.load(Ordering::Acquire) == track.0)?;
        (!self.locked[i].load(Ordering::Acquire)).then(|| !self.once[i].load(Ordering::Acquire))
    }

    /// Every track off.
    pub fn clear(&self) {
        for s in &self.tracks {
            s.store(FREE, Ordering::Release);
        }
    }
}

/// Where a clip `[start, start + len)` running free is at clock time `at`, and for how many
/// samples (at most `room`) it goes on from there without a jump: `Some(timeline position)` to
/// render as if the transport were there, `None` for silence (before it first comes in, or after
/// its one pass when it does not `repeat`).
pub fn cycle_at(start: Samples, len: Samples, at: Samples, room: usize, repeat: bool) -> (Option<Samples>, usize) {
    let room_i = i64::try_from(room).unwrap_or(i64::MAX);
    let rel = at.saturating_sub(start);
    if !repeat && rel >= len {
        return (None, room.max(1));
    }
    if rel < 0 || len <= 0 {
        let run = if len <= 0 { room_i } else { (-rel).min(room_i) };
        return (None, usize::try_from(run).unwrap_or(room).max(1).min(room.max(1)));
    }
    let r = rel % len;
    let run = (len - r).min(room_i);
    (Some(start + r), usize::try_from(run).unwrap_or(room).max(1).min(room.max(1)))
}

/// Where a bar-locked clip `[start, start + len)` is at clock time `at` with its beginning at
/// `anchor` (and every `len` from it, either way), and for how many samples (at most `room`) it
/// goes on without a jump.
pub fn locked_at(start: Samples, len: Samples, anchor: Samples, at: Samples, room: usize) -> (Option<Samples>, usize) {
    if len <= 0 {
        return (None, room.max(1));
    }
    let r = at.saturating_sub(anchor).rem_euclid(len);
    let run = usize::try_from((len - r).min(i64::try_from(room).unwrap_or(i64::MAX))).unwrap_or(room).max(1).min(room.max(1));
    (Some(start + r), run)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_go_on_and_off_and_slots_run_out() {
        let f = FreeRun::default();
        assert_eq!(f.mode(TrackId(3)), None);
        assert!(f.set(TrackId(3), Some(true)) && f.mode(TrackId(3)) == Some(true));
        assert!(f.set(TrackId(3), Some(false)) && f.mode(TrackId(3)) == Some(false), "once");
        assert!(f.set(TrackId(3), None) && f.mode(TrackId(3)).is_none());
        for i in 0..FREE_RUN_TRACKS as u64 {
            assert!(f.set(TrackId(100 + i), Some(i % 2 == 0)));
        }
        assert_eq!((f.mode(TrackId(100)), f.mode(TrackId(101))), (Some(true), Some(false)));
        assert!(!f.set(TrackId(1), Some(true)), "full");
        f.clear();
        assert!(f.mode(TrackId(100)).is_none());
    }

    #[test]
    fn a_free_clip_comes_in_at_its_start_then_cycles_at_its_own_length() {
        // Before it: silence up to its start.
        for repeat in [true, false] {
            assert_eq!(cycle_at(100, 1000, 40, 512, repeat), (None, 60));
            assert_eq!(cycle_at(100, 1000, 0, 32, repeat), (None, 32));
            // In its first pass: as on the timeline, up to its end.
            assert_eq!(cycle_at(100, 1000, 150, 512, repeat), (Some(150), 512));
            assert_eq!(cycle_at(100, 1000, 900, 512, repeat), (Some(900), 200));
            assert_eq!(cycle_at(100, 0, 5350, 64, repeat), (None, 64), "an empty clip is silent");
        }
        // Past its end (the transport has wrapped many times): from its beginning again ...
        assert_eq!(cycle_at(100, 1000, 1100, 512, true), (Some(100), 512));
        assert_eq!(cycle_at(100, 1000, 5350, 64, true), (Some(350), 64));
        // ... or, once, silent.
        assert_eq!(cycle_at(100, 1000, 1100, 512, false), (None, 512));
        assert_eq!(cycle_at(100, 1000, 5350, 64, false), (None, 64));
    }
}
