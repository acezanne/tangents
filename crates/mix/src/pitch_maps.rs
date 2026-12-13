//! tangents fork: instrument tracks re-pitched live (the app's chord field).
//!
//! Per track, two maps from written to sounding pitch: one for "weak" notes and one for
//! "strong" ones (starting on a beat or lasting a beat or more), consulted in `schedule_notes`
//! when a note starts. The clips are not touched. A note ends at the pitch it started with
//! ([`crate::midi::Sounding`]), whatever the maps say by then, so a change never leaves one
//! hanging.
//!
//! A change can wait for a moment on the free clock (the next beat or bar, as the app works it
//! out): each slot has two sets of maps, the one playing and the next, and a free-clock sample
//! from which the next one plays. Stopped (no free clock), the next plays at once. Offline
//! renders get a [`PitchMaps::snapshot`]: the latest maps, landed; or, for a progression that
//! changes as it plays (the app's parts), a plan of [`PitchChange`]s that the render tells the
//! table just before each one's block, as the app tells the live table ahead of each change
//! (see `RangeRender::set_pitch_plan`).
//!
//! Lock-free: the app writes the set that is not playing and then says when it plays; the audio
//! thread reads, and turns the next into the current once its moment has passed.

use soundcraft_model::TrackId;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU64, Ordering};

/// Tracks the table holds.
pub const PITCH_MAP_TRACKS: usize = 16;
/// One set: the weak map (pitches 0..128), then the strong one.
const SET: usize = 256;
const FREE: u64 = u64::MAX;
const NONE: i64 = i64::MAX;

struct Slot {
    track: AtomicU64,
    /// Live input plays through the maps too (the weak one), not only the clips.
    live: AtomicBool,
    /// Which of the two sets plays.
    cur: AtomicU8,
    /// From when (free clock) the other one plays; `NONE`: no change waits.
    next_at: AtomicI64,
    sets: [Vec<AtomicU8>; 2],
}

impl Default for Slot {
    fn default() -> Slot {
        let identity = || (0..SET).map(|i| AtomicU8::new((i % 128) as u8)).collect();
        Slot {
            track: AtomicU64::new(FREE),
            live: AtomicBool::new(false),
            cur: AtomicU8::new(0),
            next_at: AtomicI64::new(NONE),
            sets: [identity(), identity()],
        }
    }
}

impl Slot {
    fn set_of(&self, i: u8) -> &[AtomicU8] {
        &self.sets[usize::from(i & 1)]
    }
}

/// Two maps, written pitch to sounding pitch: for weak notes and for strong ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Maps {
    pub weak: [u8; 128],
    pub strong: [u8; 128],
}

impl Maps {
    /// Every pitch as written.
    pub fn identity() -> Maps {
        let id: [u8; 128] = std::array::from_fn(|i| i as u8);
        Maps { weak: id, strong: id }
    }
}

pub struct PitchMaps {
    slots: Vec<Slot>,
}

/// A change of a track's maps at render sample `at` (samples into an offline render: 0 is the
/// range's start on its first pass, counted straight on across the passes, as the free clock
/// runs): a note starting there or later plays `maps`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PitchChange {
    pub at: i64,
    pub track: TrackId,
    pub maps: Maps,
}

impl Default for PitchMaps {
    fn default() -> PitchMaps {
        PitchMaps { slots: (0..PITCH_MAP_TRACKS).map(|_| Slot::default()).collect() }
    }
}

impl std::fmt::Debug for PitchMaps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PitchMaps").finish_non_exhaustive()
    }
}

impl PitchMaps {
    pub fn new() -> PitchMaps {
        PitchMaps::default()
    }

    fn slot(&self, track: TrackId) -> Option<&Slot> {
        self.slots.iter().find(|s| s.track.load(Ordering::Acquire) == track.0)
    }

    /// `track` plays `maps` from free-clock sample `at` on (None: at once). False when every
    /// slot is taken by other tracks.
    pub fn set(&self, track: TrackId, maps: &Maps, at: Option<i64>) -> bool {
        let slot = match self.slot(track) {
            Some(s) => s,
            None => {
                // A new slot starts as written in both sets.
                let Some(s) = self.slots.iter().find(|s| s.track.load(Ordering::Acquire) == FREE) else { return false };
                let id = Maps::identity();
                for set in &s.sets {
                    write(set, &id);
                }
                s.next_at.store(NONE, Ordering::Release);
                s.live.store(false, Ordering::Release);
                if s.track.compare_exchange(FREE, track.0, Ordering::AcqRel, Ordering::Acquire).is_err() {
                    return false;
                }
                s
            }
        };
        // No change waits while the other set is written.
        slot.next_at.store(NONE, Ordering::Release);
        let other = slot.cur.load(Ordering::Acquire) ^ 1;
        write(slot.set_of(other), maps);
        slot.next_at.store(at.unwrap_or(i64::MIN), Ordering::Release);
        true
    }

    /// Live input on `track` plays through its maps (the weak one, the latest) too, or not
    /// (the default). False when the track has no maps.
    pub fn set_live(&self, track: TrackId, on: bool) -> bool {
        let Some(s) = self.slot(track) else { return false };
        s.live.store(on, Ordering::Release);
        true
    }

    /// The map live input on `track` plays through, when it does ([`Self::set_live`]). Each
    /// key keeps the pitch it was struck at (see `live_midi`).
    pub fn live_map(&self, track: TrackId) -> Option<[u8; 128]> {
        let s = self.slot(track)?;
        if !s.live.load(Ordering::Acquire) {
            return None;
        }
        Some(std::array::from_fn(|p| self.map(track, p as u8, false, None)))
    }

    /// Frees the slots of the tracks `keep` says no to.
    pub fn retain(&self, keep: impl Fn(TrackId) -> bool) {
        for s in &self.slots {
            let t = s.track.load(Ordering::Acquire);
            if t != FREE && !keep(TrackId(t)) {
                s.track.store(FREE, Ordering::Release);
            }
        }
    }

    /// Whether a change for `track` still waits.
    pub fn pending(&self, track: TrackId) -> bool {
        self.slot(track).is_some_and(|s| s.next_at.load(Ordering::Acquire) != NONE)
    }

    /// The pitch `pitch` sounds at on `track`, for a note starting at free-clock `at` (None:
    /// stopped or offline: the latest maps).
    pub fn map(&self, track: TrackId, pitch: u8, strong: bool, at: Option<i64>) -> u8 {
        let Some(s) = self.slot(track) else { return pitch };
        let next = s.next_at.load(Ordering::Acquire);
        let mut set = s.cur.load(Ordering::Acquire);
        if next != NONE && at.is_none_or(|a| a >= next) {
            set ^= 1;
        }
        let i = usize::from(pitch & 0x7F) + if strong { 128 } else { 0 };
        s.set_of(set).get(i).map_or(pitch, |v| v.load(Ordering::Relaxed) & 0x7F)
    }

    /// The block that ends at free-clock `end` (None: stopped) was played: a change whose
    /// moment has come plays from now on.
    pub fn land(&self, track: TrackId, end: Option<i64>) {
        let Some(s) = self.slot(track) else { return };
        let next = s.next_at.load(Ordering::Acquire);
        if next != NONE && end.is_none_or(|e| e > next) && s.next_at.compare_exchange(next, NONE, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            s.cur.fetch_xor(1, Ordering::AcqRel);
        }
    }

    /// A copy with every track's latest maps playing (for a bounce: the chord chosen now).
    pub fn snapshot(&self) -> PitchMaps {
        let out = PitchMaps::new();
        for s in &self.slots {
            let t = s.track.load(Ordering::Acquire);
            if t == FREE {
                continue;
            }
            let mut set = s.cur.load(Ordering::Acquire);
            if s.next_at.load(Ordering::Acquire) != NONE {
                set ^= 1;
            }
            let read = |i: usize| s.set_of(set).get(i).map_or(i as u8 & 0x7F, |v| v.load(Ordering::Relaxed));
            let maps = Maps { weak: std::array::from_fn(read), strong: std::array::from_fn(|i| read(i + 128)) };
            out.set(TrackId(t), &maps, None);
            out.land(TrackId(t), None);
        }
        out
    }
}

fn write(set: &[AtomicU8], maps: &Maps) {
    for (i, v) in set.iter().enumerate() {
        let p = if i < 128 { maps.weak[i] } else { maps.strong[i - 128] };
        v.store(p & 0x7F, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(n: u8) -> Maps {
        let m: [u8; 128] = std::array::from_fn(|i| (i as u8).saturating_add(n).min(127));
        Maps { weak: m, strong: m }
    }

    #[test]
    fn a_change_waits_for_its_moment_then_plays() {
        let p = PitchMaps::new();
        let t = TrackId(4);
        assert_eq!(p.map(t, 60, false, Some(0)), 60, "not in the table: as written");
        assert!(p.set(t, &up(2), None));
        assert_eq!(p.map(t, 60, false, Some(0)), 62, "at once");
        p.land(t, Some(100));
        assert!(!p.pending(t));
        // The next waits for sample 1000.
        assert!(p.set(t, &up(5), Some(1000)));
        assert_eq!((p.map(t, 60, false, Some(999)), p.map(t, 60, false, Some(1000))), (62, 65));
        p.land(t, Some(1000));
        assert!(p.pending(t), "the block ending at 1000 did not reach it");
        p.land(t, Some(1001));
        assert!(!p.pending(t));
        assert_eq!(p.map(t, 60, false, Some(0)), 65);
        // Stopped: the latest at once.
        assert!(p.set(t, &up(7), Some(i64::MAX - 1)));
        assert_eq!(p.map(t, 60, false, None), 67);
        assert_eq!(p.snapshot().map(t, 60, false, Some(0)), 67, "a bounce plays the latest");
        // Weak and strong.
        let mut m = Maps::identity();
        m.strong[60] = 48;
        assert!(p.set(t, &m, None));
        assert_eq!((p.map(t, 60, false, Some(0)), p.map(t, 60, true, Some(0))), (60, 48));
        p.retain(|_| false);
        assert_eq!(p.map(t, 60, true, None), 60);
    }
}
