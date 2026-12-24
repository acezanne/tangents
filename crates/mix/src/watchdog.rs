//! tangents fork: the overload watchdog.
//!
//! Live, the beat has to go on. When the callback starts to use up its buffer period the
//! watchdog first only says so ([`Pressure::Heavy`], for a warning in the app), then thins the
//! notes of the tracks that cost the most ([`Pressure::Shedding`]), then silences their new notes
//! and thins every other unprotected track ([`Pressure::Emergency`]). Protected tracks (the app
//! protects the drums) and, while there is a choice, the cheap ones keep every note.
//!
//! What is shed is note-ons of clip notes, as the block's events reach the instrument
//! (`midi_out::Tap`): a note not struck costs no voice. Note-offs, controllers and keys played
//! live always pass, so nothing hangs and the player's own hands are never dropped. A track's
//! effects keep running: shedding relieves what grows with the notes (voices, hosted synths),
//! not a heavy effect chain; for that the warning offers a longer buffer.
//!
//! The host times each device callback and tells [`Watchdog::observe`]; the engine times each
//! strip and tells [`Watchdog::cost`]. Everything is atomics: the audio thread never waits, and
//! the app reads [`Watchdog::status`] from its own thread.

use soundcraft_model::TrackId;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};

/// How many tracks the watchdog can tell apart. Further tracks are never shed.
pub const WATCHDOG_TRACKS: usize = 32;

/// How many of a track's devices are timed apart: its instrument, then its first inserts.
pub const WATCHDOG_DEVICES: usize = 11;

/// Note-ons a thinned track still strikes in each piece of a block.
pub const THINNED: u32 = 2;

/// The callback's share of its buffer period (‰) from which each level holds.
const HEAVY: u32 = 550;
const SHEDDING: u32 = 750;
const EMERGENCY: u32 = 920;
/// A level is left only once the load has stayed this far (‰) under it, for [`RELEASE_S`].
const SLACK: u32 = 100;
const RELEASE_S: u32 = 2;
/// Shedding again soon after letting up (the notes that came back were too many) doubles the
/// calm while asked for next time, up to this: the watchdog settles instead of going to and fro.
const RELEASE_MAX_S: u32 = 32;
/// How fast the remembered peak falls back (all of it in this time) and the shown load follows.
const PEAK_S: f64 = 1.0;
const SMOOTH_S: f64 = 0.3;

const FREE: u64 = u64::MAX;

/// How hard the audio callback is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Pressure {
    #[default]
    Calm,
    /// Getting heavy: nothing is dropped yet.
    Heavy,
    /// The costliest unprotected tracks are thinned.
    Shedding,
    /// The costliest unprotected tracks strike nothing new, the other unprotected are thinned.
    Emergency,
}

impl Pressure {
    fn of(level: u8) -> Pressure {
        match level {
            0 => Pressure::Calm,
            1 => Pressure::Heavy,
            2 => Pressure::Shedding,
            _ => Pressure::Emergency,
        }
    }

    /// The level a load (‰) calls for.
    fn at(load: u32) -> Pressure {
        match load {
            l if l >= EMERGENCY => Pressure::Emergency,
            l if l >= SHEDDING => Pressure::Shedding,
            l if l >= HEAVY => Pressure::Heavy,
            _ => Pressure::Calm,
        }
    }

    /// The load (‰) under which this level may be left.
    fn floor(self) -> u32 {
        match self {
            Pressure::Calm => 0,
            Pressure::Heavy => HEAVY - SLACK,
            Pressure::Shedding => SHEDDING - SLACK,
            Pressure::Emergency => EMERGENCY - SLACK,
        }
    }
}

struct Slot {
    track: AtomicU64,
    protected: AtomicBool,
    /// The strip's smoothed share of real time (‰), and of that its devices' (the instrument,
    /// then the inserts in slot order).
    cost: AtomicU32,
    devices: [AtomicU32; WATCHDOG_DEVICES],
    /// Note-ons shed on the track so far.
    shed: AtomicU64,
}

/// What the watchdog has seen, for the app.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WatchdogStatus {
    pub pressure: Pressure,
    /// The callback's smoothed share of its buffer period, and the recent worst (1.0: all of it).
    pub load: f64,
    pub peak: f64,
    /// Callbacks that took longer than their buffer period, so far.
    pub overruns: u64,
    /// Note-ons shed so far.
    pub shed: u64,
    /// Every track the watchdog knows.
    pub tracks: Vec<TrackLoad>,
}

/// One track as the watchdog sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackLoad {
    pub track: TrackId,
    pub protected: bool,
    /// The strip's smoothed share of real time (1.0: one core, all the time): everything it does
    /// in the callback, its devices included.
    pub cost: f32,
    /// Of that, its devices': the instrument first, then the inserts in slot order.
    pub devices: [f32; WATCHDOG_DEVICES],
    /// Note-ons shed on it so far.
    pub shed: u64,
}

/// See the module.
pub struct Watchdog {
    load: AtomicU32,
    peak: AtomicU32,
    level: AtomicU8,
    /// Frames the load has stayed under the level's floor.
    below: AtomicU64,
    /// The calm while (s) a level is left after, and whether one was left since all was calm.
    hold: AtomicU32,
    eased: AtomicBool,
    /// The cost (‰) from which an unprotected track counts among the costliest.
    line: AtomicU32,
    overruns: AtomicU64,
    shed: AtomicU64,
    slots: [Slot; WATCHDOG_TRACKS],
}

impl Default for Watchdog {
    fn default() -> Self {
        Watchdog {
            load: AtomicU32::new(0),
            peak: AtomicU32::new(0),
            level: AtomicU8::new(0),
            below: AtomicU64::new(0),
            hold: AtomicU32::new(RELEASE_S),
            eased: AtomicBool::new(false),
            line: AtomicU32::new(0),
            overruns: AtomicU64::new(0),
            shed: AtomicU64::new(0),
            slots: std::array::from_fn(|_| Slot {
                track: AtomicU64::new(FREE),
                protected: AtomicBool::new(false),
                cost: AtomicU32::new(0),
                devices: std::array::from_fn(|_| AtomicU32::new(0)),
                shed: AtomicU64::new(0),
            }),
        }
    }
}

impl Watchdog {
    pub fn new() -> Self {
        Self::default()
    }

    fn slot(&self, track: TrackId) -> Option<&Slot> {
        self.slots.iter().find(|s| s.track.load(Relaxed) == track.0)
    }

    /// The track's slot, taking a free one when it has none (none left: no slot).
    fn claim(&self, track: TrackId) -> Option<&Slot> {
        self.slot(track).or_else(|| self.slots.iter().find(|s| s.track.compare_exchange(FREE, track.0, Relaxed, Relaxed).is_ok()))
    }

    /// A protected track keeps every note whatever the pressure (the app protects the drums).
    pub fn protect(&self, track: TrackId, on: bool) {
        if let Some(s) = if on { self.claim(track) } else { self.slot(track) } {
            s.protected.store(on, Relaxed);
        }
    }

    pub fn protected(&self, track: TrackId) -> bool {
        self.slot(track).is_some_and(|s| s.protected.load(Relaxed))
    }

    /// Forgets the tracks `keep` says no to (tracks that went).
    pub fn retain(&self, keep: impl Fn(TrackId) -> bool) {
        for s in &self.slots {
            let t = s.track.load(Relaxed);
            if t != FREE && !keep(TrackId(t)) {
                s.protected.store(false, Relaxed);
                s.cost.store(0, Relaxed);
                s.devices.iter().for_each(|d| d.store(0, Relaxed));
                s.shed.store(0, Relaxed);
                s.track.store(FREE, Relaxed);
            }
        }
    }

    /// A device callback rendered `frames` at `rate` in `took` seconds. For the audio thread,
    /// once per callback: lock-free, nothing allocated.
    pub fn observe(&self, took: f64, frames: usize, rate: f64) {
        if frames == 0 || rate <= 0.0 || !took.is_finite() {
            return;
        }
        let period = frames as f64 / rate;
        let now = (took / period * 1000.0).clamp(0.0, 100_000.0) as u32;
        if now > 1000 {
            self.overruns.fetch_add(1, Relaxed);
        }
        let follow = |old: u32, secs: f64| {
            let k = (period / secs).min(1.0);
            (f64::from(old) + (f64::from(now) - f64::from(old)) * k).round() as u32
        };
        self.load.store(follow(self.load.load(Relaxed), SMOOTH_S), Relaxed);
        let fallen = self.peak.load(Relaxed).saturating_sub((1000.0 * period / PEAK_S).ceil() as u32);
        let peak = now.max(fallen);
        self.peak.store(peak, Relaxed);
        // Up at once, down a level at a time after a calm while.
        let level = Pressure::of(self.level.load(Relaxed));
        let wanted = Pressure::at(peak);
        let hold = self.hold.load(Relaxed);
        let calm = |frames_below: u64, secs: u32| frames_below as f64 >= f64::from(secs) * rate;
        if wanted > level {
            // Shedding again after easing off: the next calm while is twice as long.
            if wanted >= Pressure::Shedding && self.eased.swap(false, Relaxed) {
                self.hold.store((hold * 2).min(RELEASE_MAX_S), Relaxed);
            }
            self.level.store(wanted as u8, Relaxed);
            self.below.store(0, Relaxed);
        } else if peak < level.floor() || level == Pressure::Calm {
            let below = self.below.load(Relaxed).saturating_add(frames as u64);
            self.below.store(below, Relaxed);
            if level > Pressure::Calm && calm(below, hold) {
                self.level.store(level as u8 - 1, Relaxed);
                self.below.store(0, Relaxed);
                self.eased.store(level >= Pressure::Shedding, Relaxed);
            } else if level == Pressure::Calm && calm(below, hold.saturating_mul(2)) {
                // All calm for long: what went before is forgotten.
                self.hold.store(RELEASE_S, Relaxed);
                self.eased.store(false, Relaxed);
                self.below.store(0, Relaxed);
            }
        } else {
            self.below.store(0, Relaxed);
        }
        // The costliest: the unprotected tracks at or above their average cost (so always one).
        let (mut sum, mut n) = (0u64, 0u64);
        for s in self.slots.iter().filter(|s| s.track.load(Relaxed) != FREE && !s.protected.load(Relaxed)) {
            sum += u64::from(s.cost.load(Relaxed));
            n += 1;
        }
        self.line.store(u32::try_from(sum.checked_div(n).unwrap_or(0)).unwrap_or(u32::MAX), Relaxed);
    }

    /// A strip took `took` seconds over `frames` at `rate`. For the audio thread.
    pub fn cost(&self, track: TrackId, took: f64, frames: usize, rate: f64) {
        if let Some(s) = self.claim(track) {
            follow(&s.cost, took, frames, rate);
        }
    }

    /// Of that, device `device` of the strip (0: the instrument, `n + 1`: insert `n`) took
    /// `took` seconds. For the audio thread.
    pub fn device_cost(&self, track: TrackId, device: usize, took: f64, frames: usize, rate: f64) {
        if let Some(d) = self.claim(track).and_then(|s| s.devices.get(device)) {
            follow(d, took, frames, rate);
        }
    }

    pub fn pressure(&self) -> Pressure {
        Pressure::of(self.level.load(Relaxed))
    }

    /// How many clip notes `track` may strike in the piece of a block about to be rendered
    /// (`u32::MAX`: all of them). For the audio thread.
    pub fn budget(&self, track: TrackId) -> u32 {
        let level = self.pressure();
        if level < Pressure::Shedding {
            return u32::MAX;
        }
        let Some(s) = self.slot(track) else { return u32::MAX };
        if s.protected.load(Relaxed) {
            return u32::MAX;
        }
        let costly = s.cost.load(Relaxed) >= self.line.load(Relaxed);
        match (level, costly) {
            (Pressure::Emergency, true) => 0,
            (Pressure::Emergency, false) | (_, true) => THINNED,
            _ => u32::MAX,
        }
    }

    /// `n` of the track's note-ons were shed. For the audio thread.
    pub fn shed(&self, track: TrackId, n: u32) {
        if n > 0 {
            self.shed.fetch_add(u64::from(n), Relaxed);
            if let Some(s) = self.slot(track) {
                s.shed.fetch_add(u64::from(n), Relaxed);
            }
        }
    }

    /// What was seen so far (allocates the track list: not for the audio thread).
    pub fn status(&self) -> WatchdogStatus {
        let share = |a: &AtomicU32| a.load(Relaxed) as f32 / 1000.0;
        let tracks = self
            .slots
            .iter()
            .filter(|s| s.track.load(Relaxed) != FREE)
            .map(|s| TrackLoad {
                track: TrackId(s.track.load(Relaxed)),
                protected: s.protected.load(Relaxed),
                cost: share(&s.cost),
                devices: std::array::from_fn(|i| s.devices.get(i).map_or(0.0, share)),
                shed: s.shed.load(Relaxed),
            })
            .collect();
        WatchdogStatus {
            pressure: self.pressure(),
            load: f64::from(self.load.load(Relaxed)) / 1000.0,
            peak: f64::from(self.peak.load(Relaxed)) / 1000.0,
            overruns: self.overruns.load(Relaxed),
            shed: self.shed.load(Relaxed),
            tracks,
        }
    }
}

/// `cost` follows a reading of `took` seconds over `frames` at `rate` (‰ of real time, smoothed).
fn follow(cost: &AtomicU32, took: f64, frames: usize, rate: f64) {
    if frames == 0 || rate <= 0.0 || !took.is_finite() {
        return;
    }
    let now = (took * rate / frames as f64 * 1000.0).clamp(0.0, 100_000.0);
    let old = f64::from(cost.load(Relaxed));
    cost.store((old + (now - old) * 0.1).round() as u32, Relaxed);
}

/// A stopwatch for the audio thread: running only with a watchdog to tell, and where there is a
/// clock to read (none on the web).
pub(crate) struct Timed<'a> {
    #[cfg(not(target_arch = "wasm32"))]
    on: Option<(&'a Watchdog, std::time::Instant)>,
    #[cfg(target_arch = "wasm32")]
    on: std::marker::PhantomData<&'a Watchdog>,
}

impl<'a> Timed<'a> {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start(w: Option<&'a Watchdog>) -> Timed<'a> {
        Timed { on: w.map(|w| (w, std::time::Instant::now())) }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn start(_: Option<&'a Watchdog>) -> Timed<'a> {
        Timed { on: std::marker::PhantomData }
    }

    /// The time since the start was a strip's whole work (`device` none) or one device's.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn stop(self, track: TrackId, device: Option<usize>, frames: usize, rate: f32) {
        let Some((w, started)) = self.on else { return };
        let took = started.elapsed().as_secs_f64();
        match device {
            Some(d) => w.device_cost(track, d, took, frames, f64::from(rate)),
            None => w.cost(track, took, frames, f64::from(rate)),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn stop(self, _: TrackId, _: Option<usize>, _: usize, _: f32) {}
}
