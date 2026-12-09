//! Tracks stopped, and started again on the bar (tangents fork; upstream has no such thing).
//!
//! A performance switch per track, apart from mute and solo: a **stopped** track strikes no new
//! notes and plays no audio. What its instrument was playing gets its note-offs at once and rings
//! out with its own release; its audio fades out over a few milliseconds ([`FADE_OUT_SECS`]).
//!
//! Started again while the transport runs, a track is **armed**: it stays silent up to the next
//! bar line of the timeline, and comes in exactly there (the sample of the bar). From that moment,
//! its origin, the track plays everything that runs on the free clock from the beginning:
//! keep-playing one-shots and bar-locked loops start from their first sample, a code pattern's
//! passes count again from its first. Clips on the timeline come in where the timeline is, with a
//! short fade in ([`FADE_IN_SECS`]). Started while the transport is stopped, it simply plays
//! with the rest at the next start.
//!
//! Every start, stop and locate of the transport ([`crate::MixEngine::reset`]) settles the table:
//! an armed track plays, and origins are forgotten (it starts with everything else). Offline
//! renders have no free clock: an armed track plays from the timeline as any other.
//!
//! Not part of the session: the host keeps an `Arc` and changes it from any thread; the audio
//! thread only loads atomics and moves a slot from armed to landed (or to playing) with a
//! compare-and-swap, so a host's write is never lost.

use soundcraft_model::{Session, TrackId};
use soundcraft_time::Samples;
use std::sync::atomic::{AtomicI64, AtomicU8, AtomicU64, Ordering};

/// Tracks the table holds at once.
pub const STOP_TRACKS: usize = 64;
/// How long a stopped track's audio takes to fade out, and a started one's to come in.
pub const FADE_OUT_SECS: f64 = 0.005;
pub const FADE_IN_SECS: f64 = 0.002;

const FREE: u64 = u64::MAX;
const PLAYING: u8 = 0;
const STOPPED: u8 = 1;
const ARMED: u8 = 2;
const LANDED: u8 = 3;

/// Where a track stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Playing,
    Stopped,
    /// Waiting for the next bar line.
    Armed,
    /// Came in at an origin: the free clock then, and how far the free clock was ahead of the
    /// timeline there (whole passes of a loop).
    Landed {
        origin: Samples,
        ahead: Samples,
    },
}

struct Slot {
    track: AtomicU64,
    state: AtomicU8,
    origin: AtomicI64,
    ahead: AtomicI64,
}

/// The stopped and armed tracks.
pub struct Stops {
    slots: [Slot; STOP_TRACKS],
}

impl Default for Stops {
    fn default() -> Self {
        Stops {
            slots: std::array::from_fn(|_| Slot {
                track: AtomicU64::new(FREE),
                state: AtomicU8::new(PLAYING),
                origin: AtomicI64::new(0),
                ahead: AtomicI64::new(0),
            }),
        }
    }
}

impl std::fmt::Debug for Stops {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stops").finish_non_exhaustive()
    }
}

impl Stops {
    pub fn new() -> Self {
        Self::default()
    }

    fn slot(&self, track: TrackId) -> Option<&Slot> {
        if track.0 == FREE {
            return None;
        }
        self.slots.iter().find(|s| s.track.load(Ordering::Acquire) == track.0)
    }

    /// The slot of `track`, claimed with `state` if it had none. None when every slot is taken.
    fn claim(&self, track: TrackId, state: u8) -> Option<&Slot> {
        if let Some(s) = self.slot(track) {
            s.state.store(state, Ordering::Release);
            return Some(s);
        }
        if track.0 == FREE {
            return None;
        }
        self.slots.iter().find(|s| {
            // The state first: the slot is read only once it names the track.
            s.track.load(Ordering::Acquire) == FREE && {
                s.state.store(state, Ordering::Release);
                s.track.compare_exchange(FREE, track.0, Ordering::AcqRel, Ordering::Acquire).is_ok()
            }
        })
    }

    /// Stops `track` (silent from the next block). False when every slot is taken by others.
    pub fn stop(&self, track: TrackId) -> bool {
        self.claim(track, STOPPED).is_some()
    }

    /// Starts `track`: while the transport `running`, armed for the next bar line (a track that
    /// plays or waits already is left as it is); stopped, it simply plays.
    pub fn start(&self, track: TrackId, running: bool) {
        let Some(s) = self.slot(track) else { return };
        if !running {
            s.state.store(PLAYING, Ordering::Release);
        } else {
            let _ = s.state.compare_exchange(STOPPED, ARMED, Ordering::AcqRel, Ordering::Acquire);
        }
    }

    /// Plays `track` now, whatever it was doing (a take landed on it: it is to be heard).
    pub fn play_now(&self, track: TrackId) {
        if let Some(s) = self.slot(track) {
            s.state.store(PLAYING, Ordering::Release);
        }
    }

    pub fn phase(&self, track: TrackId) -> Phase {
        let Some(s) = self.slot(track) else { return Phase::Playing };
        match s.state.load(Ordering::Acquire) {
            STOPPED => Phase::Stopped,
            ARMED => Phase::Armed,
            LANDED => Phase::Landed { origin: s.origin.load(Ordering::Acquire), ahead: s.ahead.load(Ordering::Acquire) },
            _ => Phase::Playing,
        }
    }

    /// Audio thread: an armed `track` came in at free clock `origin`, `ahead` of the timeline.
    pub(crate) fn land(&self, track: TrackId, origin: Samples, ahead: Samples) {
        // Only the audio thread writes the origin, and only of an armed slot.
        if let Some(s) = self.slot(track).filter(|s| s.state.load(Ordering::Acquire) == ARMED) {
            s.origin.store(origin, Ordering::Release);
            s.ahead.store(ahead, Ordering::Release);
            let _ = s.state.compare_exchange(ARMED, LANDED, Ordering::AcqRel, Ordering::Acquire);
        }
    }

    /// Audio thread: the tempo changed while playing and the free clock moved by `map` (to the
    /// same musical place). Origins move with it, and so does where the timeline was then, so a
    /// landed track stays on its bar and pass. Tracks `own_clock` says run on a clock of their
    /// own (keep-playing one-shots, see `MixEngine::free_shift`) keep theirs.
    pub fn retime(&self, map: impl Fn(Samples) -> Samples, own_clock: impl Fn(TrackId) -> bool) {
        for s in &self.slots {
            let t = s.track.load(Ordering::Acquire);
            if t == FREE || s.state.load(Ordering::Acquire) != LANDED || own_clock(TrackId(t)) {
                continue;
            }
            let (origin, ahead) = (s.origin.load(Ordering::Acquire), s.ahead.load(Ordering::Acquire));
            let moved = map(origin);
            s.origin.store(moved, Ordering::Release);
            s.ahead.store(moved.saturating_sub(map(origin.saturating_sub(ahead))), Ordering::Release);
        }
    }

    /// The transport started, stopped or moved: armed tracks play, origins are forgotten.
    pub fn settle(&self) {
        for s in &self.slots {
            for from in [ARMED, LANDED] {
                let _ = s.state.compare_exchange(from, PLAYING, Ordering::AcqRel, Ordering::Acquire);
            }
        }
    }

    /// Frees the slots of tracks `keep` says no to (tracks that went).
    pub fn retain(&self, keep: impl Fn(TrackId) -> bool) {
        for s in &self.slots {
            let t = s.track.load(Ordering::Acquire);
            if t != FREE && !keep(TrackId(t)) {
                s.state.store(PLAYING, Ordering::Release);
                s.track.store(FREE, Ordering::Release);
            }
        }
    }
}

/// The first bar line of `s`'s timeline at or after `pos`, if it falls before `end`.
pub fn bar_line_in(s: &Session, pos: Samples, end: Samples) -> Option<Samples> {
    let sr = s.sample_rate;
    let bb = s.tempo.bar_beat_at(pos, sr);
    // Ticks round: the bar found may start a sample after `pos`, or the one before it may.
    for bar in [bb.bar, bb.bar.saturating_add(1)] {
        let at = s.tempo.tick_to_samples(s.tempo.bar_start_tick(bar), sr);
        if at >= pos {
            return (at < end).then_some(at);
        }
    }
    None
}

/// How the track plays this block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    Silent,
    /// From frame `from` of the block on; with the origin of a track that came in on the bar
    /// (see [`Phase::Landed`]).
    Play {
        from: usize,
        origin: Option<(Samples, Samples)>,
    },
}

/// Track `t`'s gate for the block `[pos, pos + frames)` with the free clock at `clock` (none:
/// stopped or offline). An armed track lands here when a bar line falls in the block.
pub(crate) fn gate(stops: Option<&Stops>, s: &Session, t: TrackId, pos: Samples, frames: usize, clock: Option<Samples>) -> Gate {
    let all = Gate::Play { from: 0, origin: None };
    let Some(stops) = stops else { return all };
    match (stops.phase(t), clock) {
        (Phase::Playing, _) => all,
        (Phase::Stopped, _) => Gate::Silent,
        (Phase::Armed | Phase::Landed { .. }, None) => all,
        (Phase::Landed { origin, ahead }, Some(_)) => Gate::Play { from: 0, origin: Some((origin, ahead)) },
        (Phase::Armed, Some(clock)) => match bar_line_in(s, pos, pos.saturating_add(frames as i64)) {
            Some(at) => {
                let from = at - pos;
                let (origin, ahead) = (clock.saturating_add(from), clock.saturating_sub(pos));
                stops.land(t, origin, ahead);
                Gate::Play { from: usize::try_from(from).unwrap_or(0), origin: Some((origin, ahead)) }
            }
            None => Gate::Silent,
        },
    }
}

/// A strip's stop fade: its gain now (none: not known yet, it starts where it should be).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Fade {
    gain: Option<f32>,
}

impl Fade {
    /// Forget the gain (a start or locate): the next block starts where its gate says.
    pub(crate) fn reset(&mut self) {
        self.gain = None;
    }

    /// Nothing to render: silent, and already faded out.
    pub(crate) fn silent(&self, gate: Gate) -> bool {
        gate == Gate::Silent && self.gain.is_none_or(|g| g <= 0.0)
    }

    /// Applies the gate to `frames` of `buf`: silent before it opens, ramps where it changes.
    pub(crate) fn apply(&mut self, gate: Gate, buf: &mut [Vec<f32>], frames: usize, sample_rate: f32) {
        let (open, from) = match gate {
            Gate::Silent => (false, frames),
            Gate::Play { from, .. } => (true, from.min(frames)),
        };
        let mut g = self.gain.unwrap_or(if open && from == 0 { 1.0 } else { 0.0 });
        if g >= 1.0 && open && from == 0 {
            self.gain = Some(1.0);
            return;
        }
        let up = 1.0 / (FADE_IN_SECS * f64::from(sample_rate)).max(1.0) as f32;
        let down = 1.0 / (FADE_OUT_SECS * f64::from(sample_rate)).max(1.0) as f32;
        for i in 0..frames {
            let target = open && i >= from;
            g = if target { (g + up).min(1.0) } else { (g - down).max(0.0) };
            for c in buf.iter_mut() {
                if let Some(x) = c.get_mut(i) {
                    *x *= g;
                }
            }
        }
        self.gain = Some(g);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_stop_arm_land_and_settle() {
        let s = Stops::new();
        let t = TrackId(7);
        assert_eq!(s.phase(t), Phase::Playing);
        s.start(t, true);
        assert_eq!(s.phase(t), Phase::Playing, "a playing track is not armed");
        assert!(s.stop(t));
        assert_eq!(s.phase(t), Phase::Stopped);
        s.start(t, true);
        assert_eq!(s.phase(t), Phase::Armed);
        s.land(t, 1000, 0);
        assert_eq!(s.phase(t), Phase::Landed { origin: 1000, ahead: 0 });
        s.land(t, 5000, 0);
        assert_eq!(s.phase(t), Phase::Landed { origin: 1000, ahead: 0 }, "lands once");
        s.settle();
        assert_eq!(s.phase(t), Phase::Playing);
        assert!(s.stop(t));
        s.start(t, false);
        assert_eq!(s.phase(t), Phase::Playing, "stopped transport: plays at the next start");
        assert!(s.stop(t));
        s.play_now(t);
        assert_eq!(s.phase(t), Phase::Playing);
        for i in 0..STOP_TRACKS as u64 {
            assert!(s.stop(TrackId(100 + i)) || i + 1 == STOP_TRACKS as u64);
        }
        s.retain(|t| t.0 != 100);
        assert_eq!(s.phase(TrackId(100)), Phase::Playing);
        assert!(s.stop(TrackId(999)), "a freed slot is taken again");
    }

    #[test]
    fn a_fade_ramps_down_and_up_and_passes_a_playing_block_untouched() {
        let mut f = Fade::default();
        let mut buf = vec![vec![1.0f32; 480]];
        f.apply(Gate::Play { from: 0, origin: None }, &mut buf, 480, 48_000.0);
        assert!(buf[0].iter().all(|x| *x == 1.0));
        f.apply(Gate::Silent, &mut buf, 480, 48_000.0);
        assert!(buf[0][0] < 1.0 && buf[0][200] > 0.0 && buf[0][240] == 0.0 && buf[0][479] == 0.0, "5 ms down");
        assert!(f.silent(Gate::Silent));
        let mut buf = vec![vec![1.0f32; 480]];
        f.apply(Gate::Play { from: 100, origin: None }, &mut buf, 480, 48_000.0);
        assert_eq!(buf[0][99], 0.0);
        assert!(buf[0][100] > 0.0 && buf[0][150] < 1.0 && buf[0][196] == 1.0, "comes in at frame 100 over 2 ms");
        let mut fresh = Fade::default();
        let mut buf = vec![vec![1.0f32; 64]];
        fresh.apply(Gate::Silent, &mut buf, 64, 48_000.0);
        assert!(buf[0].iter().all(|x| *x == 0.0), "a stopped track starts silent");
    }

    #[test]
    fn bar_lines_are_found_in_a_block() {
        let s = Session::default();
        let bar = s.tempo.tick_to_samples(s.tempo.bar_start_tick(2), s.sample_rate);
        assert_eq!(bar_line_in(&s, 0, 10), Some(0));
        assert_eq!(bar_line_in(&s, 1, bar), None);
        assert_eq!(bar_line_in(&s, 1, bar + 1), Some(bar));
        assert_eq!(bar_line_in(&s, bar - 5, bar + 5), Some(bar));
    }
}
