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
//! **Pattern passes.** An instrument or drum track whose notes come from a code pattern
//! longer than the arrangement (tangents fork, see the app's `pattern`) keeps every pass of it
//! in its clip: the notes of pass `k` (on [`PATTERN_CHANNELS`]) are written `k` arrangement
//! lengths after their place in the pass, past the clip's end. [`FreeRun::set_passes`] says how
//! many passes there are and how long one is (ticks); `schedule_notes` then plays, on each
//! pass of the arrangement as counted on the free clock, that pass's notes (round and round).
//! Without a clock (stopped, a plain bounce) it is the first pass; without an entry only the
//! notes inside the clip play, which is the first pass too. These slots are their own: a
//! track's audio mode and its passes never share one.
//!
//! **Part windows.** A piano roll instrument whose recorded part is longer than the arrangement
//! (tangents fork, see the app's `parts`) keeps the whole part in its clip, and plays a window
//! of it ([`PartWindow`], [`FreeRun::set_part`]): clip ticks `from .. from + len`, cycling at the
//! window's length with its beginning at `anchor` on the timeline. `free`, the window runs on
//! the free clock (it is longer than the arrangement: it plays through the loop wraps, as a
//! bar-locked audio loop does; offline, the timeline position is the clock); else on the
//! timeline (tiled from `anchor` within each pass). At the window's end every note still sounding
//! gets its note-off. These slots are their own too. Notes on [`PATTERN_CHANNELS`] in such a clip
//! (a canvas shape sends them to the track) are not the part's: they play on the timeline, where
//! they are written, whatever the window.
//!
//! Not part of the session: the host keeps an `Arc` and changes it from any thread; the audio
//! thread only loads atomics.

use soundcraft_model::TrackId;
use soundcraft_time::Samples;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};

/// How many tracks can run free at once (and, apart from them, have pattern passes; tangents:
/// its sixteen tracks and the hidden channel tracks of its multitrack groups).
pub const FREE_RUN_TRACKS: usize = 64;

/// tangents fork: the MIDI channels (0-based, as clip notes store them) of notes generated from
/// a code pattern; only they are spread over passes (see the module text).
pub const PATTERN_CHANNELS: std::ops::RangeInclusive<u8> = 13..=14;
/// tangents fork: the channel of generated notes that play exactly as written: the chord field
/// (`pitch_maps`) leaves them alone.
pub const VERBATIM_CHANNEL: u8 = 13;

const FREE: u64 = u64::MAX;

/// The free-running tracks, and whether each repeats at its end.
#[derive(Debug)]
pub struct FreeRun {
    tracks: [AtomicU64; FREE_RUN_TRACKS],
    once: [AtomicBool; FREE_RUN_TRACKS],
    /// Bar-locked, and its anchor on the free clock.
    locked: [AtomicBool; FREE_RUN_TRACKS],
    anchor: [AtomicI64; FREE_RUN_TRACKS],
    /// Tracks with pattern passes (slots of their own), how many and how long one is in ticks.
    pass_tracks: [AtomicU64; FREE_RUN_TRACKS],
    passes: [AtomicU32; FREE_RUN_TRACKS],
    pass_ticks: [AtomicI64; FREE_RUN_TRACKS],
    /// Tracks with a part window (slots of their own): the window, written under a sequence
    /// count (odd while it changes) so a block never reads half of one.
    part_tracks: [AtomicU64; FREE_RUN_TRACKS],
    part_seq: [AtomicU64; FREE_RUN_TRACKS],
    part_from: [AtomicI64; FREE_RUN_TRACKS],
    part_len: [AtomicI64; FREE_RUN_TRACKS],
    part_anchor: [AtomicI64; FREE_RUN_TRACKS],
    part_free: [AtomicBool; FREE_RUN_TRACKS],
}

/// A part's loop window (see the module text), in ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartWindow {
    /// Where the window begins in the clip, and how long it is.
    pub from: i64,
    pub len: i64,
    /// The timeline tick where the window's beginning sounds (and every `len` from it).
    pub anchor: i64,
    /// On the free clock (playing through the loop wraps), else on the timeline.
    pub free: bool,
}

impl Default for FreeRun {
    fn default() -> Self {
        FreeRun {
            tracks: std::array::from_fn(|_| AtomicU64::new(FREE)),
            once: std::array::from_fn(|_| AtomicBool::new(false)),
            locked: std::array::from_fn(|_| AtomicBool::new(false)),
            anchor: std::array::from_fn(|_| AtomicI64::new(0)),
            pass_tracks: std::array::from_fn(|_| AtomicU64::new(FREE)),
            passes: std::array::from_fn(|_| AtomicU32::new(1)),
            pass_ticks: std::array::from_fn(|_| AtomicI64::new(0)),
            part_tracks: std::array::from_fn(|_| AtomicU64::new(FREE)),
            part_seq: std::array::from_fn(|_| AtomicU64::new(0)),
            part_from: std::array::from_fn(|_| AtomicI64::new(0)),
            part_len: std::array::from_fn(|_| AtomicI64::new(0)),
            part_anchor: std::array::from_fn(|_| AtomicI64::new(0)),
            part_free: std::array::from_fn(|_| AtomicBool::new(false)),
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

    /// Every track off (pattern passes and part windows too).
    pub fn clear(&self) {
        for s in self.tracks.iter().chain(&self.pass_tracks).chain(&self.part_tracks) {
            s.store(FREE, Ordering::Release);
        }
    }

    /// `track`'s generated notes span `passes` passes of `ticks` each (see the module text), or
    /// only the first (`None`, or fewer than two). False when every slot is taken by other
    /// tracks.
    pub fn set_passes(&self, track: TrackId, passes: Option<(u32, i64)>) -> bool {
        let at = self.pass_tracks.iter().position(|s| s.load(Ordering::Acquire) == track.0);
        let passes = passes.filter(|(n, ticks)| *n > 1 && *ticks > 0);
        match (at, passes) {
            (None, None) => true,
            (Some(i), None) => {
                self.pass_tracks[i].store(FREE, Ordering::Release);
                true
            }
            (Some(i), Some((n, ticks))) => {
                // Out of the slot while it changes, so no block reads half of it.
                self.pass_tracks[i].store(FREE, Ordering::Release);
                self.passes[i].store(n, Ordering::Release);
                self.pass_ticks[i].store(ticks, Ordering::Release);
                self.pass_tracks[i].store(track.0, Ordering::Release);
                true
            }
            (None, Some((n, ticks))) => {
                for (i, s) in self.pass_tracks.iter().enumerate() {
                    if s.load(Ordering::Acquire) == FREE {
                        self.passes[i].store(n, Ordering::Release);
                        self.pass_ticks[i].store(ticks, Ordering::Release);
                        if s.compare_exchange(FREE, track.0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                            return true;
                        }
                    }
                }
                false
            }
        }
    }

    /// `track` plays window `w` of its clip (see the module text), or its clip as written
    /// (`None`). False when every slot is taken by other tracks.
    pub fn set_part(&self, track: TrackId, w: Option<PartWindow>) -> bool {
        let at = self.part_tracks.iter().position(|s| s.load(Ordering::Acquire) == track.0);
        let w = w.filter(|w| w.len > 0);
        let write = |i: usize, w: PartWindow| {
            self.part_seq[i].fetch_add(1, Ordering::AcqRel);
            self.part_from[i].store(w.from, Ordering::Release);
            self.part_len[i].store(w.len, Ordering::Release);
            self.part_anchor[i].store(w.anchor, Ordering::Release);
            self.part_free[i].store(w.free, Ordering::Release);
            self.part_seq[i].fetch_add(1, Ordering::AcqRel);
        };
        match (at, w) {
            (None, None) => true,
            (Some(i), None) => {
                self.part_tracks[i].store(FREE, Ordering::Release);
                true
            }
            (Some(i), Some(w)) => {
                write(i, w);
                true
            }
            (None, Some(w)) => {
                for (i, s) in self.part_tracks.iter().enumerate() {
                    if s.load(Ordering::Acquire) == FREE {
                        write(i, w);
                        if s.compare_exchange(FREE, track.0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                            return true;
                        }
                    }
                }
                false
            }
        }
    }

    /// `track`'s part window, if it has one.
    pub fn part(&self, track: TrackId) -> Option<PartWindow> {
        if track.0 == FREE {
            return None;
        }
        let i = self.part_tracks.iter().position(|s| s.load(Ordering::Acquire) == track.0)?;
        let read = || PartWindow {
            from: self.part_from[i].load(Ordering::Acquire),
            len: self.part_len[i].load(Ordering::Acquire),
            anchor: self.part_anchor[i].load(Ordering::Acquire),
            free: self.part_free[i].load(Ordering::Acquire),
        };
        // A window being written is read again (a writer is done in a few stores).
        let mut w = read();
        for _ in 0..64 {
            let a = self.part_seq[i].load(Ordering::Acquire);
            if a % 2 == 1 {
                std::hint::spin_loop();
                continue;
            }
            w = read();
            if self.part_seq[i].load(Ordering::Acquire) == a {
                break;
            }
        }
        (w.len > 0).then_some(w)
    }

    /// `track`'s pattern passes: (how many, ticks each), if it has more than one.
    pub fn passes(&self, track: TrackId) -> Option<(u32, i64)> {
        if track.0 == FREE {
            return None;
        }
        let i = self.pass_tracks.iter().position(|s| s.load(Ordering::Acquire) == track.0)?;
        Some((self.passes[i].load(Ordering::Acquire), self.pass_ticks[i].load(Ordering::Acquire))).filter(|(n, t)| *n > 1 && *t > 0)
    }
}

/// Which pass of an arrangement `len` samples long (looping from 0) plays at timeline `pos`
/// when the free clock reads `clock`: the player starts its clock at the position it plays
/// from, so `clock - pos` is a whole number of passes.
pub fn pass_at(clock: Samples, pos: Samples, len: Samples) -> i64 {
    if len <= 0 {
        return 0;
    }
    ((clock.saturating_sub(pos)) as f64 / len as f64).round().max(0.0) as i64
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
    fn pattern_passes_have_slots_of_their_own() {
        let f = FreeRun::default();
        assert_eq!(f.passes(TrackId(3)), None);
        assert!(f.set(TrackId(3), Some(true)));
        assert!(f.set_passes(TrackId(3), Some((4, 3840))));
        assert_eq!((f.passes(TrackId(3)), f.mode(TrackId(3))), (Some((4, 3840)), Some(true)), "apart from its audio mode");
        assert!(f.set_passes(TrackId(3), Some((1, 3840))) && f.passes(TrackId(3)).is_none(), "one pass: none");
        assert!(f.set(TrackId(3), None) && f.mode(TrackId(3)).is_none());
        for i in 0..FREE_RUN_TRACKS as u64 {
            assert!(f.set_passes(TrackId(100 + i), Some((2, 960))));
        }
        assert!(!f.set_passes(TrackId(1), Some((2, 960))), "full");
        assert!(f.set(TrackId(1), Some(true)), "the audio slots are still free");
        f.clear();
        assert!(f.passes(TrackId(100)).is_none());
        assert_eq!((pass_at(1000, 1000, 500), pass_at(1700, 200, 500), pass_at(5, 0, 0)), (0, 3, 0));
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
