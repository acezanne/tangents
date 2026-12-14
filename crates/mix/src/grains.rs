//! The 90s sampler's time stretch of audio tracks (tangents fork; upstream has no such thing).
//!
//! The classic cyclic method of hardware samplers, kept deliberately crude for its sound: the
//! output is cut into fixed grains ("cycle length"), each played at the source's own speed (or
//! resampled by the clip's pitch) from a read position that walks through the source at the
//! stretch rate, so grains repeat (stretching) or skip (shrinking). Between grains there is only
//! a very short linear crossfade: no transient or pitch detection, no overlap-add smoothing. At
//! long stretches it buzzes and stutters at the grain rate, which is the point.
//!
//! Stateless: the sample at any point of a clip follows from where it is in the clip, so live
//! playback, a loop wrap, a free-running clip and an offline bounce all play the same.
//!
//! A track stretches while it has an entry here (none: the clip's vari-speed as always). Not part
//! of the session: the host keeps an `Arc` and changes it from any thread; the audio thread only
//! loads atomics.

use soundcraft_model::TrackId;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// How many tracks can stretch at once (tangents: its sixteen tracks and the hidden channel
/// tracks of its multitrack groups).
pub const GRAIN_TRACKS: usize = 64;
/// The stretch range (output length / source length) and grain range (seconds).
pub const STRETCH_RANGE: (f64, f64) = (0.25, 8.0);
pub const GRAIN_RANGE: (f64, f64) = (0.005, 0.120);
/// The crossfade between grains: this long, at most a quarter of a grain.
const XFADE_SECS: f64 = 0.0015;

const FREE: u64 = u64::MAX;

/// One track's stretch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrainSet {
    /// Output length / source length (1: as long as the source).
    pub stretch: f64,
    /// The grain (cycle) length, seconds.
    pub grain: f64,
}

impl GrainSet {
    /// Within range (anything not a number: as long as the source, 30 ms grains).
    pub fn clamped(self) -> GrainSet {
        let c = |v: f64, (lo, hi): (f64, f64), d: f64| if v.is_finite() { v.clamp(lo, hi) } else { d };
        GrainSet { stretch: c(self.stretch, STRETCH_RANGE, 1.0), grain: c(self.grain, GRAIN_RANGE, 0.03) }
    }
}

#[derive(Debug)]
struct Slot {
    track: AtomicU64,
    stretch: AtomicU32,
    grain: AtomicU32,
}

/// The stretching tracks; and (tangents fork, see `seams`) the audio tracks whose loop seams
/// play as cut, not crossfaded.
#[derive(Debug)]
pub struct Grains {
    slots: [Slot; GRAIN_TRACKS],
    plain: [AtomicU64; GRAIN_TRACKS],
}

impl Default for Grains {
    fn default() -> Self {
        Grains {
            slots: std::array::from_fn(|_| Slot { track: AtomicU64::new(FREE), stretch: AtomicU32::new(1f32.to_bits()), grain: AtomicU32::new(0.03f32.to_bits()) }),
            plain: std::array::from_fn(|_| AtomicU64::new(FREE)),
        }
    }
}

impl Grains {
    /// Stretches `track` by `set`, or (`None`) not. False when every slot is taken by other
    /// tracks (nothing changes then). Safe on any thread.
    pub fn set(&self, track: TrackId, set: Option<GrainSet>) -> bool {
        let at = self.slots.iter().find(|s| s.track.load(Ordering::Acquire) == track.0);
        let store = |s: &Slot, g: GrainSet| {
            let g = g.clamped();
            s.stretch.store((g.stretch as f32).to_bits(), Ordering::Release);
            s.grain.store((g.grain as f32).to_bits(), Ordering::Release);
        };
        match (at, set) {
            (None, None) => true,
            (Some(s), None) => {
                s.track.store(FREE, Ordering::Release);
                true
            }
            (Some(s), Some(g)) => {
                store(s, g);
                true
            }
            (None, Some(g)) => {
                for s in &self.slots {
                    // The amounts first: a slot is read only once it names the track.
                    if s.track.load(Ordering::Acquire) == FREE {
                        store(s, g);
                        if s.track.compare_exchange(FREE, track.0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                            return true;
                        }
                    }
                }
                false
            }
        }
    }

    /// `track`'s stretch, if it has one.
    pub fn get(&self, track: TrackId) -> Option<GrainSet> {
        if track.0 == FREE {
            return None;
        }
        let s = self.slots.iter().find(|s| s.track.load(Ordering::Acquire) == track.0)?;
        Some(GrainSet { stretch: f64::from(f32::from_bits(s.stretch.load(Ordering::Acquire))), grain: f64::from(f32::from_bits(s.grain.load(Ordering::Acquire))) })
    }

    /// Every track off (and every loop's seams crossfaded).
    pub fn clear(&self) {
        for s in &self.slots {
            s.track.store(FREE, Ordering::Release);
        }
        for p in &self.plain {
            p.store(FREE, Ordering::Release);
        }
    }

    /// `track`'s loop seams play as cut (`true`), or crossfaded (the default; see `seams`).
    /// False when every slot is taken by other tracks (nothing changes then). Safe on any thread.
    pub fn set_plain_seams(&self, track: TrackId, plain: bool) -> bool {
        if track.0 == FREE {
            return !plain;
        }
        let at = self.plain.iter().find(|p| p.load(Ordering::Acquire) == track.0);
        match (at, plain) {
            (Some(_), true) => true,
            (Some(p), false) => {
                p.store(FREE, Ordering::Release);
                true
            }
            (None, false) => true,
            (None, true) => self.plain.iter().any(|p| p.compare_exchange(FREE, track.0, Ordering::AcqRel, Ordering::Acquire).is_ok()),
        }
    }

    /// Whether `track`'s loop seams play as cut.
    pub fn plain_seams(&self, track: TrackId) -> bool {
        track.0 != FREE && self.plain.iter().any(|p| p.load(Ordering::Acquire) == track.0)
    }
}

/// The grain arithmetic at one rate, ready for the audio thread.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cycle {
    /// Grain length and crossfade, in output samples.
    len: i64,
    xfade: i64,
    /// Source samples per output sample at the grain starts (1 / stretch).
    walk: f64,
    /// Source samples per output sample within a grain (the pitch: 1 / the clip's vari-speed).
    rate: f64,
}

impl Cycle {
    pub(crate) fn new(set: GrainSet, sample_rate: f64, varispeed: f64) -> Cycle {
        let g = set.clamped();
        let len = ((g.grain * sample_rate).round() as i64).max(16);
        let xfade = ((XFADE_SECS * sample_rate).round() as i64).clamp(1, len / 4);
        let rate = if varispeed.is_finite() && varispeed > 0.0 { 1.0 / varispeed } else { 1.0 };
        Cycle { len, xfade, walk: 1.0 / g.stretch, rate }
    }

    /// The source positions (relative to the clip's offset) heard `rel` output samples into the
    /// clip: the current grain's, and while crossfading, the previous grain's with its weight.
    pub(crate) fn read(&self, rel: i64) -> (f64, Option<(f64, f32)>) {
        let rel = rel.max(0);
        let (k, t) = (rel / self.len, rel % self.len);
        let at = |k: i64, t: i64| (k * self.len) as f64 * self.walk + t as f64 * self.rate;
        let now = at(k, t);
        if k > 0 && t < self.xfade {
            let w = 1.0 - (t as f32 + 0.5) / self.xfade as f32;
            (now, Some((at(k - 1, t + self.len), w)))
        } else {
            (now, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_take_slots_and_values_are_clamped() {
        let g = Grains::default();
        assert_eq!(g.get(TrackId(4)), None);
        assert!(g.set(TrackId(4), Some(GrainSet { stretch: 2.0, grain: 0.03 })));
        let got = g.get(TrackId(4)).unwrap();
        assert!((got.stretch - 2.0).abs() < 1e-6 && (got.grain - 0.03).abs() < 1e-6);
        assert!(g.set(TrackId(4), Some(GrainSet { stretch: 99.0, grain: 0.0 })));
        let got = g.get(TrackId(4)).unwrap();
        assert!((got.stretch - 8.0).abs() < 1e-6 && (got.grain - 0.005).abs() < 1e-6, "{got:?}");
        assert!(g.set(TrackId(4), None) && g.get(TrackId(4)).is_none());
        for i in 0..GRAIN_TRACKS as u64 {
            assert!(g.set(TrackId(10 + i), Some(GrainSet { stretch: 1.5, grain: 0.02 })));
        }
        assert!(!g.set(TrackId(1), Some(GrainSet { stretch: 1.5, grain: 0.02 })), "full");
    }

    #[test]
    fn grains_repeat_when_stretching_and_skip_when_shrinking() {
        // 100-sample grains at 10 kHz (10 ms), twice as long: each grain starts 50 source
        // samples after the last, then reads 100 at the source's speed (50 heard twice).
        let c = Cycle::new(GrainSet { stretch: 2.0, grain: 0.01 }, 10_000.0, 1.0);
        assert_eq!(c.read(0), (0.0, None));
        assert_eq!(c.read(99).0, 99.0);
        let (now, prev) = c.read(100);
        assert_eq!(now, 50.0, "the second grain starts half a grain on");
        let (p, w) = prev.unwrap();
        assert_eq!(p, 100.0, "the first grain runs on under the crossfade");
        assert!(w > 0.9);
        assert_eq!(c.read(120), (70.0, None), "the crossfade is short (1.5 ms)");
        // Half as long: grains skip.
        let c = Cycle::new(GrainSet { stretch: 0.5, grain: 0.01 }, 10_000.0, 1.0);
        assert_eq!(c.read(150).0, 250.0);
        // An octave up (vari-speed 0.5): twice as fast within a grain, grain starts as before.
        let c = Cycle::new(GrainSet { stretch: 2.0, grain: 0.01 }, 10_000.0, 0.5);
        assert_eq!((c.read(10).0, c.read(110).0), (20.0, 70.0));
    }
}
