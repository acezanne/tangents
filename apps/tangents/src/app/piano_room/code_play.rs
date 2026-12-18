//! A code pattern playing the room's piano: the instrument tracks' Strudel-style pattern text
//! (the same parser and evaluator, `crate::pattern`; the same editor, `app::pattern`), played
//! cycle by cycle at a tempo of its own (the room has no transport): a cycle is a 4/4 bar at
//! that tempo. Numbers are degrees of the room's key (its root and scale), named notes are
//! played as written; `x` (a track's drawn shape) has no shape here and is silent.
//!
//! A thread of its own ([`CodePlay`]) looks at the time every millisecond, as a file's does
//! (`midi_play`), and sends each note to the room's port as it falls due, through the room's
//! snap to scale as the code's own source (`sound::FROM_CODE`): so the keys, the felt, the
//! rolls and the pane follow by the same path as any key played, beside the devices, the hand
//! and a file. Times come from one start instant (cycle `k` starts `k` cycles after it), so
//! nothing drifts over a long run.
//!
//! The text, the tempo and the key are taken at a cycle's start ([`Runner`]): an edit is heard
//! from the next cycle; a text that does not read leaves the pattern playing as it was. Pausing
//! lets go of the notes it holds (and only those: the snap counts holders per source) and
//! remembers the cycle it reached; playing again goes on from the next one.

use super::midi_play::Out;
use crate::model::render::ScaleMap;
use crate::pattern::notes::{self, Kind};
use crate::pattern::{self, Compiled};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The tempo at first, and its bounds (bpm).
pub const BPM: f32 = 120.0;
pub const BPM_MIN: f32 = 20.0;
pub const BPM_MAX: f32 = 400.0;
/// A cycle's beats (a 4/4 bar).
const BEATS: f64 = 4.0;
/// How often the thread looks at the time.
const STEP: Duration = Duration::from_millis(1);

/// What the pattern plays: its text, tempo, and the room's key.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    pub text: String,
    pub bpm: f32,
    pub root: u8,
    pub scale: String,
}

/// A message falling due: seconds from the run's start, a note on (or off), pitch, velocity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ev {
    pub at: f64,
    pub on: bool,
    pub pitch: u8,
    pub vel: u8,
}

/// The pattern's clock and its cycles laid out as they begin (no thread: driven by the time it
/// is given, so it is the same in the thread and in a test).
pub struct Runner {
    compiled: Option<Compiled>,
    /// The text compiled (or last tried and found wrong).
    text: String,
    scale: ScaleMap,
    bpm: f32,
    /// The next cycle to lay out, where it starts (seconds), and the cycle and time the tempo
    /// was last set at (cycles are counted from there: no drift).
    cycle: i64,
    at: f64,
    anchor: (i64, f64),
    /// Laid out, not yet due (in time order, a note's end before a note's start).
    queue: Vec<Ev>,
}

impl Runner {
    /// From cycle `cycle`, starting at once.
    pub fn new(setup: &Setup, cycle: i64) -> Runner {
        let mut r = Runner {
            compiled: None,
            text: String::new(),
            scale: ScaleMap::new(0, "major"),
            bpm: BPM,
            cycle,
            at: 0.0,
            anchor: (cycle, 0.0),
            queue: Vec::new(),
        };
        r.take(setup);
        r
    }

    /// A cycle's length now (seconds).
    pub fn cycle_secs(&self) -> f64 {
        BEATS * 60.0 / f64::from(self.bpm)
    }

    /// The next cycle to lay out.
    pub fn cycle(&self) -> i64 {
        self.cycle
    }

    /// `s` from now on (at a cycle's start): a text that does not read keeps the old pattern.
    fn take(&mut self, s: &Setup) {
        if s.text != self.text {
            self.text.clone_from(&s.text);
            if let Ok(c) = pattern::compile(&s.text, false) {
                self.compiled = c;
            }
        }
        let bpm = s.bpm.clamp(BPM_MIN, BPM_MAX);
        if bpm != self.bpm {
            self.bpm = bpm;
            self.anchor = (self.cycle, self.at);
        }
        self.scale = ScaleMap::new(s.root % 12, &s.scale);
    }

    /// The messages due by `now` (seconds from the start), in order; each cycle is laid out as
    /// it begins, taking `next` (a setup waiting) first.
    pub fn due(&mut self, now: f64, next: &mut Option<Setup>) -> Vec<Ev> {
        while self.at <= now {
            if let Some(s) = next.take() {
                self.take(&s);
            }
            let len = self.cycle_secs();
            if let Some(c) = &self.compiled {
                let kind = Kind::Inst { scale: &self.scale, shapes: &[] };
                for n in notes::cycle_notes(c, self.cycle, &kind, crate::studio::VELOCITY) {
                    let on = self.at + n.on * len;
                    self.queue.push(Ev { at: on, on: true, pitch: n.pitch, vel: n.velocity });
                    self.queue.push(Ev { at: on + n.length * len, on: false, pitch: n.pitch, vel: 0 });
                }
            }
            self.cycle += 1;
            self.at = self.anchor.1 + (self.cycle - self.anchor.0) as f64 * len;
            self.queue.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.on.cmp(&b.on)));
        }
        let n = self.queue.partition_point(|e| e.at <= now);
        self.queue.drain(..n).collect()
    }
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    /// A setup to take at the next cycle.
    next: Mutex<Option<Setup>>,
    /// The next cycle the runner lays out.
    cycle: AtomicI64,
}

/// The pattern playing on its thread.
pub struct CodePlay {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl CodePlay {
    /// Plays `setup` from cycle `from` (its first notes at once) to `out`.
    pub fn start(setup: Setup, from: i64, out: Out) -> CodePlay {
        let shared = Arc::new(Shared::default());
        shared.cycle.store(from, Ordering::Relaxed);
        let s = Arc::clone(&shared);
        let thread = std::thread::Builder::new().name("tangents piano room code".into()).spawn(move || run(&setup, from, &out, &s)).ok();
        CodePlay { shared, thread }
    }

    /// `setup` from the next cycle on.
    pub fn set(&self, setup: Setup) {
        *self.shared.next.lock().unwrap_or_else(PoisonError::into_inner) = Some(setup);
    }

    /// Stops, letting go of its notes; the cycle to go on from.
    pub fn stop(mut self) -> i64 {
        self.halt();
        self.shared.cycle.load(Ordering::Relaxed)
    }

    fn halt(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for CodePlay {
    fn drop(&mut self) {
        self.halt();
    }
}

fn run(setup: &Setup, from: i64, out: &Out, shared: &Shared) {
    let mut r = Runner::new(setup, from);
    let start = Instant::now();
    let mut sounding: Vec<u8> = Vec::new();
    while !shared.stop.load(Ordering::Relaxed) {
        let now = start.elapsed().as_secs_f64();
        let due = {
            let mut next = shared.next.lock().unwrap_or_else(PoisonError::into_inner);
            r.due(now, &mut next)
        };
        shared.cycle.store(r.cycle(), Ordering::Relaxed);
        for e in due {
            if e.on {
                sounding.push(e.pitch);
                out.send(0x90, e.pitch, e.vel.max(1));
            } else if let Some(i) = sounding.iter().position(|p| *p == e.pitch) {
                sounding.swap_remove(i);
                out.send(0x80, e.pitch, 0);
            }
        }
        std::thread::sleep(STEP);
    }
    for p in sounding.drain(..) {
        out.send(0x80, p, 0);
    }
}

/// The room's code: the editor's text and what is wrong with it, the tempo (and its field's
/// words), the pattern playing (or not) and the cycle to go on from.
pub struct CodeState {
    pub content: iced::widget::text_editor::Content,
    pub text: String,
    pub error: Option<pattern::Error>,
    pub bpm: f32,
    pub bpm_text: String,
    pub play: Option<CodePlay>,
    pub cycle: i64,
}

impl CodeState {
    pub fn new(text: &str, bpm: f32) -> CodeState {
        let bpm = if bpm.is_finite() { bpm.clamp(BPM_MIN, BPM_MAX) } else { BPM };
        CodeState {
            content: iced::widget::text_editor::Content::with_text(text),
            text: text.to_string(),
            error: pattern::compile(text, false).err(),
            bpm,
            bpm_text: format_bpm(bpm),
            play: None,
            cycle: 0,
        }
    }
}

/// A tempo as its field shows it.
pub fn format_bpm(bpm: f32) -> String {
    if bpm.fract() == 0.0 { format!("{bpm:.0}") } else { format!("{bpm:.1}") }
}

#[cfg(test)]
mod tests {
    use super::{Ev, Runner, Setup};

    fn setup(text: &str, bpm: f32) -> Setup {
        Setup { text: text.into(), bpm, root: 0, scale: "major".into() }
    }

    /// Driven by hand every millisecond to `secs`: each message with the time it went out.
    fn drive(r: &mut Runner, from: f64, secs: f64, next: &mut Option<Setup>) -> Vec<(f64, Ev)> {
        let mut out = Vec::new();
        let mut t = from;
        while t <= secs {
            out.extend(r.due(t, next).into_iter().map(|e| (t, e)));
            t += 0.001;
        }
        out
    }

    #[test]
    fn a_pattern_plays_its_pitches_at_their_times_at_the_tempo() {
        // C major from degree 0 (c3): 0 2 4 7 → 48 52 55 60, a quarter of a 2 s cycle each.
        let mut r = Runner::new(&setup("0 2 4 7", 120.0), 0);
        let evs = drive(&mut r, 0.0, 4.5, &mut None);
        let ons: Vec<(f64, u8)> = evs.iter().filter(|e| e.1.on).map(|e| (e.0, e.1.pitch)).collect();
        let want = [(0.0, 48), (0.5, 52), (1.0, 55), (1.5, 60), (2.0, 48), (2.5, 52), (3.0, 55), (3.5, 60), (4.0, 48)];
        assert_eq!(ons.len(), want.len(), "{ons:?}");
        for ((t, p), (wt, wp)) in ons.iter().zip(want) {
            assert_eq!(*p, wp);
            assert!((t - wt).abs() <= 0.002, "{p} at {t}, wanted {wt}");
        }
        // Each lets go as the next comes (an end before a start at one moment).
        let first_off = evs.iter().find(|e| !e.1.on).unwrap();
        assert!((first_off.0 - 0.5).abs() <= 0.002 && first_off.1.pitch == 48);
        // At 60 bpm the cycle is 4 s.
        let mut r = Runner::new(&setup("c4 e4", 60.0), 0);
        let ons: Vec<(f64, u8)> = drive(&mut r, 0.0, 2.5, &mut None).into_iter().filter(|e| e.1.on).map(|e| (e.0, e.1.pitch)).collect();
        assert_eq!(ons.iter().map(|o| o.1).collect::<Vec<_>>(), vec![60, 64]);
        assert!((ons[1].0 - 2.0).abs() <= 0.002);
    }

    #[test]
    fn an_edit_is_heard_from_the_next_cycle_and_a_wrong_one_keeps_the_old() {
        let mut r = Runner::new(&setup("c4*2", 120.0), 0);
        let mut next = None;
        let a = drive(&mut r, 0.0, 0.7, &mut next);
        next = Some(setup("e4*2", 120.0));
        let b = drive(&mut r, 0.701, 2.9, &mut next);
        let pitches = |v: &[(f64, Ev)]| v.iter().filter(|e| e.1.on).map(|e| (e.1.pitch, (e.1.at * 1000.0).round() as i64)).collect::<Vec<_>>();
        assert_eq!(pitches(&a), vec![(60, 0)]);
        assert_eq!(pitches(&b), vec![(60, 1000), (64, 2000)], "the rest of the cycle as it was, the new text from the next");
        next = Some(setup("e4 [", 120.0));
        let c = drive(&mut r, 2.901, 4.9, &mut next);
        assert_eq!(pitches(&c), vec![(64, 3000), (64, 4000)], "a text that does not read: the pattern plays on");
        // A tempo change from the next cycle on, counted from there.
        next = Some(setup("e4", 60.0));
        let d = drive(&mut r, 4.901, 14.5, &mut next);
        assert_eq!(pitches(&d), vec![(64, 5000), (64, 6000), (64, 10000), (64, 14000)]);
    }

    #[test]
    fn a_long_run_does_not_drift() {
        // An hour at 137 bpm: cycle 1000's first note exactly 1000 cycles in.
        let mut r = Runner::new(&setup("c4", 137.0), 0);
        let len = 4.0 * 60.0 / 137.0;
        let mut last = None;
        let mut t = 0.0;
        while r.cycle() <= 1000 {
            for e in r.due(t, &mut None).into_iter().filter(|e| e.on) {
                last = Some(e.at);
            }
            t += 0.25;
        }
        assert!((last.unwrap() - 1000.0 * len).abs() < 1e-6, "{last:?}");
    }
}
