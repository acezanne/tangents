//! The mobile canvas' engine: fingers on a phone's lines become notes on the instrument chosen
//! there, from the connection's own thread straight to the live MIDI path (the app's tick is not
//! waited for), repeated while held, and written down while the song plays.
//!
//! **Fingers.** A device says which fingers hold which pitch, all of them each time
//! ([`Jam::fingers`]): what changed is worked out here, so a lost message cannot leave a note
//! hanging. A finger on another line glides: the new note on, then the old one off (as the play
//! strip, see `app::margin_play`). Two fingers (or devices) on one pitch are one note until the
//! last lets go. A device that leaves lets go of everything.
//!
//! **Repeats.** With a repeat set, a held note is struck again on each of the repeat's grid lines:
//! the song's while it plays, counted from the press while it is stopped. A line less than half a
//! step after the press is left out (the press was meant for it). A thread of its own strikes
//! them, on the clock the app hands over at each of its ticks ([`Clock`]), run on in between.
//!
//! **The log.** While the song plays and the log is open each note is written down
//! ([`Jotted`]): a press where it was heard, a repeat exactly on its line. The app reads it into
//! the phone's lane (see `app::phone::jam`).

use crate::model::grid::{Grid, Steps};
use crate::model::jam::Jotted;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Where the engine's MIDI messages go (the app's own port on the live feed).
pub type Out = Arc<dyn Fn(&[u8]) + Send + Sync>;
/// Tells the app something arrived.
pub type Ping = Arc<dyn Fn() + Send + Sync>;

/// How hard a note is played (as the play strip's).
const VELOCITY: u8 = crate::model::margin_play::VELOCITY;
/// Fingers a device may hold.
pub(super) const MAX_FINGERS: usize = 10;
/// Notes written down at most; more are played, not kept.
const MAX_LOG: usize = 2048;
/// The longest the repeats' thread sleeps while a note is held (the clock may move meanwhile).
const STEP_WAIT: Duration = Duration::from_millis(4);
const IDLE_WAIT: Duration = Duration::from_millis(500);

/// The song's clock as the app last read it, run on from there.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    pub playing: bool,
    pub at: Instant,
    /// The tick heard at `at`, as the song goes round, and counted straight on.
    pub song: f64,
    pub straight: f64,
    /// What the song goes round (ticks), if it does.
    pub lap: Option<(f64, f64)>,
    pub bar: i64,
    /// Ticks a second.
    pub rate: f64,
    /// How far (ticks) what is sent now sounds after what is heard now.
    pub lead: f64,
    /// Moves on when the song starts, stops or jumps.
    pub epoch: u64,
}

impl Default for Clock {
    fn default() -> Self {
        Clock {
            playing: false,
            at: Instant::now(),
            song: 0.0,
            straight: 0.0,
            lap: None,
            bar: crate::model::grid::CYCLE,
            rate: 1920.0,
            lead: 0.0,
            epoch: 0,
        }
    }
}

impl Clock {
    /// The straight count at `now`.
    pub fn straight_at(&self, now: Instant) -> f64 {
        self.straight + now.saturating_duration_since(self.at).as_secs_f64() * self.rate
    }

    /// The song's tick at a straight count.
    pub fn song_at(&self, straight: f64) -> f64 {
        let p = self.song + straight - self.straight;
        match self.lap {
            Some((a, b)) if b > a && p >= b - 1e-6 => {
                let r = (p - a).rem_euclid(b - a);
                // (A hair under the end is the start again.)
                a + if b - a - r < 1e-6 { 0.0 } else { r }
            }
            _ => p,
        }
    }

    /// The straight count of `steps`' first line after `straight`.
    fn next_line(&self, steps: Steps, straight: f64) -> f64 {
        let song = self.song_at(straight);
        let mut line = steps.at(steps.index((song + 0.5).floor() as i64) + 1) as f64;
        if let Some((_, b)) = self.lap.filter(|l| song < l.1) {
            line = line.min(b);
        }
        straight + (line - song).max(1.0)
    }

    /// When a note struck at `straight` is due again.
    fn due(&self, grid: Grid, straight: f64, pressed: bool) -> f64 {
        let steps = grid.steps_in(self.bar);
        if !self.playing {
            return straight + steps.nominal() as f64;
        }
        let next = self.next_line(steps, straight);
        if pressed && next - straight < steps.nominal() as f64 / 2.0 { self.next_line(steps, next) } else { next }
    }
}

/// What was written down (see [`Jam::log`]).
pub struct Log {
    pub notes: Vec<Jotted>,
    /// The clock as the first note was: the song's tick at any straight count from there.
    pub began: Clock,
    /// Being written now (the song plays on from where it was played, the log is open).
    pub live: bool,
    /// The straight count now (as the notes held go on).
    pub now: f64,
}

/// What is played on, and how.
#[derive(Clone, Debug, PartialEq)]
pub struct Tuning {
    /// The instrument (its track), and its live channel (1-based). None: nothing plays.
    pub inst: Option<(u64, u8)>,
    /// The pitches of its lines: nothing else is played.
    pub pitches: Vec<u8>,
    pub repeat: Option<Grid>,
}

struct Voice {
    device: u64,
    finger: u64,
    pitch: u8,
    /// Struck again then (straight count).
    due: Option<f64>,
    /// Its note in the log.
    jot: Option<u64>,
}

struct Core {
    tuning: Tuning,
    clock: Clock,
    voices: Vec<Voice>,
    log: Vec<(u64, Jotted)>,
    next_jot: u64,
    /// The log is written (not while a loop from it is tried).
    open: bool,
    /// The next note begins the log anew.
    fresh: bool,
    /// The clock at its first note.
    began: Clock,
}

/// The engine (see the module notes); shared by the connections, the repeats' thread, the app.
pub struct Jam {
    core: Mutex<Core>,
    due: Condvar,
    stop: AtomicBool,
    out: Out,
    ping: Ping,
}

impl Jam {
    pub fn new(out: Out, ping: Ping) -> Arc<Jam> {
        let tuning = Tuning { inst: None, pitches: Vec::new(), repeat: None };
        let core = Core {
            tuning,
            clock: Clock::default(),
            voices: Vec::new(),
            log: Vec::new(),
            next_jot: 0,
            open: true,
            fresh: false,
            began: Clock::default(),
        };
        Arc::new(Jam { core: Mutex::new(core), due: Condvar::new(), stop: AtomicBool::new(false), out, ping })
    }

    /// One that plays nothing (the smoke run, the server's own tests).
    pub fn silent() -> Arc<Jam> {
        Jam::new(Arc::new(|_| {}), Arc::new(|| {}))
    }

    fn core(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn ping(&self) {
        (self.ping)();
    }

    /// Strikes the repeats until [`Jam::stop`].
    pub(super) fn run(&self) {
        while !self.stop.load(Ordering::Relaxed) {
            let mut c = self.core();
            let wait = c.strike_due(Instant::now(), &self.out);
            drop(self.due.wait_timeout(c, wait));
        }
    }

    /// The repeats' thread ends and every note with it.
    pub(super) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.release_all();
        self.due.notify_all();
    }

    /// Device `device` holds `held` now: (finger, pitch), every one.
    pub fn fingers(&self, device: u64, held: &[(u64, u8)]) {
        if self.stop.load(Ordering::Relaxed) {
            return;
        }
        self.fingers_at(device, held, Instant::now());
        self.due.notify_all();
        self.ping();
    }

    pub(crate) fn fingers_at(&self, device: u64, held: &[(u64, u8)], now: Instant) {
        self.core().fingers(device, held, now, &self.out);
    }

    pub fn release_all(&self) {
        self.core().release_all(Instant::now(), &self.out);
    }

    /// What is played on from now: another instrument ends every note and empties the log.
    pub fn tune(&self, t: Tuning) {
        let mut c = self.core();
        if c.tuning == t {
            return;
        }
        if c.tuning.inst != t.inst {
            c.release_all(Instant::now(), &self.out);
            c.clear();
        }
        let again = c.tuning.repeat != t.repeat;
        c.tuning = t;
        if again {
            c.schedule(Instant::now());
        }
    }

    pub fn clock(&self) -> Clock {
        self.core().clock
    }

    pub fn set_clock(&self, k: Clock) {
        self.core().set_clock(k);
    }

    pub fn log(&self) -> Log {
        let c = self.core();
        Log {
            notes: c.log.iter().map(|l| l.1).collect(),
            began: c.began,
            live: c.open && c.clock.playing && !c.fresh && !c.log.is_empty(),
            now: c.clock.straight_at(Instant::now()),
        }
    }

    /// Closes the log (what is held ends in it), or opens it empty.
    pub fn open_log(&self, open: bool) {
        let mut c = self.core();
        if c.open == open {
            return;
        }
        if open {
            c.clear();
        } else {
            let at = c.clock.straight_at(Instant::now());
            c.end_jots(at);
        }
        c.open = open;
    }

    pub fn clear_log(&self) {
        self.core().clear();
    }

    /// Lets go of notes over before straight count `before`.
    pub fn trim(&self, before: f64) {
        let mut c = self.core();
        c.log.retain(|l| l.1.to.is_none_or(|t| t > before));
    }
}

impl Core {
    fn status(&self, kind: u8) -> Option<u8> {
        self.tuning.inst.map(|(_, ch)| kind | (ch.clamp(1, 16) - 1))
    }

    fn on(&self, pitch: u8, out: &Out) {
        if let Some(s) = self.status(0x90) {
            out(&[s, pitch & 0x7f, VELOCITY]);
        }
    }

    fn off(&self, pitch: u8, out: &Out) {
        if let Some(s) = self.status(0x80) {
            out(&[s, pitch & 0x7f, 0]);
        }
    }

    fn fingers(&mut self, device: u64, held: &[(u64, u8)], now: Instant, out: &Out) {
        let at = self.clock.straight_at(now);
        let mut ended = Vec::new();
        for &(finger, pitch) in held.iter().take(MAX_FINGERS) {
            if !self.tuning.pitches.contains(&pitch) {
                continue;
            }
            let had = self.voices.iter().position(|v| (v.device, v.finger) == (device, finger));
            if had.is_some_and(|i| self.voices[i].pitch == pitch) {
                continue;
            }
            if let Some(i) = had {
                let v = self.voices.remove(i);
                self.end_jot(v.jot, at);
                ended.push(v.pitch);
            }
            // Sounding already (another finger's): struck again.
            if self.voices.iter().any(|v| v.pitch == pitch) {
                self.off(pitch, out);
            }
            self.on(pitch, out);
            let jot = self.jot(pitch, at, None);
            let due = self.tuning.repeat.map(|g| self.clock.due(g, at, true));
            self.voices.push(Voice { device, finger, pitch, due, jot });
        }
        // Legato: what was let go ends after what is new began.
        let mut i = 0;
        while i < self.voices.len() {
            let v = &self.voices[i];
            if v.device != device || held.iter().any(|h| h.0 == v.finger) {
                i += 1;
                continue;
            }
            let v = self.voices.remove(i);
            self.end_jot(v.jot, at);
            ended.push(v.pitch);
        }
        for p in ended {
            if !self.voices.iter().any(|v| v.pitch == p) {
                self.off(p, out);
            }
        }
    }

    fn release_all(&mut self, now: Instant, out: &Out) {
        let mut devices: Vec<u64> = self.voices.iter().map(|v| v.device).collect();
        devices.dedup();
        for d in devices {
            self.fingers(d, &[], now, out);
        }
    }

    /// Strikes what is due; how long until something may be again.
    fn strike_due(&mut self, now: Instant, out: &Out) -> Duration {
        let Some(grid) = self.tuning.repeat.filter(|_| !self.voices.is_empty()) else { return IDLE_WAIT };
        // What is sent now sounds `lead` after what is heard now.
        let at = self.clock.straight_at(now) + if self.clock.playing { self.clock.lead } else { 0.0 };
        let mut struck: Vec<u8> = Vec::new();
        for i in 0..self.voices.len() {
            let Some(due) = self.voices[i].due.filter(|d| *d <= at) else { continue };
            let (pitch, jot) = (self.voices[i].pitch, self.voices[i].jot);
            self.end_jot(jot, due);
            if !struck.contains(&pitch) {
                self.off(pitch, out);
                self.on(pitch, out);
                struck.push(pitch);
            }
            let jot = self.jot(pitch, due, Some(grid));
            // Late by more than a step (the thread was held up): the lines missed are left out.
            let from = due.max(at - grid.steps_in(self.clock.bar).nominal() as f64);
            let due = Some(self.clock.due(grid, from, false));
            let v = &mut self.voices[i];
            (v.jot, v.due) = (jot, due);
        }
        STEP_WAIT
    }

    /// The held notes' next repeats, from now.
    fn schedule(&mut self, now: Instant) {
        let at = self.clock.straight_at(now);
        let (repeat, clock) = (self.tuning.repeat, self.clock);
        for v in &mut self.voices {
            v.due = repeat.map(|g| clock.due(g, at, false));
        }
    }

    fn set_clock(&mut self, k: Clock) {
        let moved = k.epoch != self.clock.epoch;
        if moved {
            let at = self.clock.straight_at(k.at);
            self.end_jots(at);
            // Started or jumped: what was written goes once something new is played.
            self.fresh |= k.playing;
        }
        self.clock = k;
        if moved {
            self.schedule(k.at);
        }
    }

    fn jot(&mut self, pitch: u8, at: f64, repeat: Option<Grid>) -> Option<u64> {
        if !self.open || !self.clock.playing {
            return None;
        }
        if std::mem::take(&mut self.fresh) {
            self.clear();
        }
        if self.log.len() >= MAX_LOG {
            return None;
        }
        if self.log.is_empty() {
            self.began = self.clock;
        }
        self.next_jot += 1;
        self.log.push((self.next_jot, Jotted { pitch, from: at, to: None, song: self.clock.song_at(at), repeat }));
        Some(self.next_jot)
    }

    fn end_jot(&mut self, jot: Option<u64>, at: f64) {
        if let Some((_, j)) = jot.and_then(|id| self.log.iter_mut().rev().find(|l| l.0 == id)) {
            j.to = Some(at.max(j.from));
        }
    }

    /// Every held note ends in the log (it sounds on).
    fn end_jots(&mut self, at: f64) {
        let held: Vec<u64> = self.voices.iter_mut().filter_map(|v| v.jot.take()).collect();
        held.into_iter().for_each(|j| self.end_jot(Some(j), at));
    }

    fn clear(&mut self) {
        self.log.clear();
        self.voices.iter_mut().for_each(|v| v.jot = None);
        self.fresh = false;
    }
}

/// The repeats and quantisations a device may choose.
pub const CHOICES: [Grid; 4] =
    [Grid { den: 4, triplet: false }, Grid { den: 8, triplet: false }, Grid { den: 8, triplet: true }, Grid { den: 16, triplet: false }];

/// What a device may ask of the mobile canvas; the app applies it at its tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JamAsk {
    /// The instrument (its track).
    Inst(u64),
    /// The repeat (none: off).
    Repeat(Option<Grid>),
    /// The quantisation (none: the project's grid).
    Quantise(Option<Grid>),
    /// Whole bars of the lane, from … to (straight count): heard looping.
    Pick(i64, i64),
    Keep,
    Discard,
}

/// A device's message `{"t":"jam","a":…,"v":…}` other than its fingers; none if it is not one.
pub(super) fn parse(m: &Value) -> Option<JamAsk> {
    let v = &m["v"];
    let grid = || match v {
        Value::Null => Some(None),
        v => Grid::parse(v.as_str()?).filter(|g| CHOICES.contains(g)).map(Some),
    };
    Some(match m["a"].as_str()? {
        "inst" => JamAsk::Inst(v.as_u64()?),
        "repeat" => JamAsk::Repeat(grid()?),
        "quant" => JamAsk::Quantise(grid()?),
        "pick" => JamAsk::Pick(v[0].as_i64()?, v[1].as_i64()?),
        "keep" => JamAsk::Keep,
        "discard" => JamAsk::Discard,
        _ => return None,
    })
}

/// `{"t":"jam","a":"play","v":[[finger,pitch],…]}`: every finger down.
pub(super) fn held(m: &Value) -> Option<Vec<(u64, u8)>> {
    if m["a"] != "play" {
        return None;
    }
    let list = m["v"].as_array()?;
    Some(list.iter().take(MAX_FINGERS).filter_map(|f| Some((f[0].as_u64()?, u8::try_from(f[1].as_u64()?).ok().filter(|p| *p < 128)?))).collect())
}

#[cfg(test)]
#[path = "jam_tests.rs"]
mod tests;
