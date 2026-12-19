//! The room's metronome and its output, as a device and the app's frames run them.
//!
//! The rig steps three clocks against each other, as on a machine: the output's callbacks (a
//! buffer each, heard a buffer and the output's latency later, the time the device reports for
//! each a little off), the app's frame ticks and the room's own 33 ms tick (each handled some
//! milliseconds after its moment, the frames at any rate). The messages are the app's own
//! (`Message::Tick`, `RoomMsg::Flame`), so the room's clock, its capture and its click run as
//! they do in the app; only the output clock is the rig's.

use super::roll::RollInput;
use super::RoomMsg;
use crate::app::devices::AudioMsg;
use crate::app::scoped::Scoped;
use crate::app::{Message, Projects, Tangents};
use crate::ui::room3d::Input;
use std::sync::Arc;
use std::time::{Duration, Instant};

const RATE: f64 = 48_000.0;
/// The made-up output clock at the room's time 0 (ns).
const BASE: u64 = 1_000_000_000_000;
/// The output's latency (seconds).
const LATE: f64 = 0.005;

fn entered() -> Tangents {
    crate::piano_samples::ensure(true);
    let (studio, projects, _) = Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    a
}

fn ns(t: f64) -> u64 {
    BASE + (t * 1e9).round() as u64
}

/// How the machine runs: the output's buffer (frames), the app's frames a second, the most a
/// tick waits to be handled (ms), how far off the time reported for a buffer may be (µs).
#[derive(Debug, Clone, Copy)]
struct Machine {
    buffer: usize,
    fps: f64,
    wait_ms: u32,
    jitter_us: u32,
}

const MACHINES: [Machine; 6] = [
    Machine { buffer: 64, fps: 120.0, wait_ms: 2, jitter_us: 200 },
    Machine { buffer: 256, fps: 60.0, wait_ms: 8, jitter_us: 500 },
    Machine { buffer: 512, fps: 30.0, wait_ms: 20, jitter_us: 1000 },
    Machine { buffer: 480, fps: 25.0, wait_ms: 35, jitter_us: 1500 },
    Machine { buffer: 2048, fps: 20.0, wait_ms: 60, jitter_us: 2000 },
    Machine { buffer: 1024, fps: 7.0, wait_ms: 150, jitter_us: 500 },
];

struct Rig {
    a: Tangents,
    m: Machine,
    /// The room's time 0.
    zero: Instant,
    /// The room's time now, and when the next callback, frame and 33 ms tick come.
    t: f64,
    next: [f64; 3],
    seed: u32,
    /// What the output played (left), from the room's time `from` (less a buffer and the latency:
    /// frame 0 was heard at `from + buffer + LATE`).
    heard: Vec<f32>,
}

impl Rig {
    fn new(m: Machine) -> Rig {
        let mut a = entered();
        let zero = Instant::now();
        a.room.since = Some(zero);
        (a.room.out_base, a.room.out_now) = (Some(BASE), Some(BASE));
        Rig { a, m, zero, t: 0.0, next: [0.0, 0.003, 0.011], seed: 0x2545_f491, heard: Vec::new() }
    }

    fn rand(&mut self, most: u32) -> f64 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from((self.seed >> 8) % (most + 1))
    }

    /// The frame of `heard` the room's time `t` is heard at.
    fn frame_of(&self, t: f64) -> f64 {
        (t - self.m.buffer as f64 / RATE - LATE) * RATE
    }

    /// The machine run for `secs`.
    fn run(&mut self, secs: f64) {
        let end = self.t + secs;
        loop {
            let i = (0..3).min_by(|x, y| self.next[*x].total_cmp(&self.next[*y])).unwrap_or(0);
            let t = self.next[i];
            if t >= end {
                break;
            }
            self.t = t;
            match i {
                0 => {
                    let buffer = self.m.buffer as f64 / RATE;
                    let off = (self.rand(2 * self.m.jitter_us) - f64::from(self.m.jitter_us)) * 1e-6;
                    let d = self.a.room.sound.as_mut().and_then(|s| s.driver.as_mut()).expect("tests drive the room's player");
                    let out = d.render_at(self.m.buffer, ns((t + buffer + LATE + off).max(0.0)));
                    self.heard.extend(out.chunks(2).map(|f| f[0]));
                    self.next[0] += buffer;
                }
                _ => {
                    // Handled a while after its moment.
                    let wait = self.rand(self.m.wait_ms * 1000) * 1e-6;
                    self.a.room.out_now = Some(ns(t + wait));
                    let now = self.zero + Duration::from_secs_f64(t);
                    let _ = self.a.update(if i == 1 { Message::Tick(now) } else { Message::Room(RoomMsg::Flame(now)) });
                    self.next[i] += if i == 1 { 1.0 / self.m.fps } else { 0.033 };
                }
            }
        }
        self.t = end;
    }

    /// A message of the room handled now (the room's clock where its last tick left it).
    fn room(&mut self, m: RoomMsg) {
        self.a.room.out_now = Some(ns(self.t));
        let _ = self.a.update(Message::Room(m));
    }

    fn player(&self) -> &soundcraft_playback::Player {
        Scoped::alt(&self.a.player).expect("the room's player")
    }
}

/// Where a click starts: over `level` after 10 ms under it.
fn onsets(x: &[f32], level: f32) -> Vec<usize> {
    let mut out = Vec::new();
    let mut quiet = usize::MAX;
    for (i, v) in x.iter().enumerate() {
        if v.abs() > level {
            if quiet >= 480 {
                out.push(i);
            }
            quiet = 0;
        } else {
            quiet = quiet.saturating_add(1);
        }
    }
    out
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

#[test]
fn the_click_sounds_once_a_beat_on_its_beat_on_any_machine() {
    for m in MACHINES {
        let mut r = Rig::new(m);
        r.run(1.0);
        r.room(RoomMsg::Metronome(true));
        let t0 = r.a.room.clock_t0;
        assert!((r.t - t0) <= 0.2 && t0 <= r.t, "{m:?}: bar 1 at the room's clock when it was switched on ({t0} at {})", r.t);
        let from = r.heard.len();
        r.run(6.2);
        let heard = &r.heard[from..];
        let clicks = onsets(heard, 0.1);
        // The first (already due when it was switched on) at once; then one on every beat line,
        // where the roll draws it: heard at that moment on the output clock.
        let beats: Vec<f64> = (1..).map(|k| t0 + f64::from(k) * 0.5).take_while(|b| r.frame_of(*b) + 2400.0 < r.heard.len() as f64).collect();
        assert_eq!(clicks.len(), beats.len() + 1, "{m:?}: one click a beat, at {clicks:?}");
        for (at, beat) in clicks.iter().skip(1).zip(&beats) {
            let want = r.frame_of(*beat) - from as f64;
            assert!((*at as f64 - want).abs() < 72.0, "{m:?}: the beat at {beat} s heard at frame {at}, due at {want:.0}");
        }
        let p = r.player();
        assert_eq!((p.clicks(), p.resets(), p.is_playing()), (clicks.len() as u64, 0, false), "{m:?}: nothing but the click's beats");
        assert!(r.a.room_grid(960.0).iter().any(|l| l.bar), "{m:?}: its bars in the roll");
    }
}

/// The piano's level each 50 ms of `x`.
fn levels(x: &[f32]) -> Vec<f32> {
    x.chunks(2400).map(peak).collect()
}

#[test]
fn switching_the_metronome_many_times_leaves_what_switching_it_once_does() {
    for m in [MACHINES[1], MACHINES[2], MACHINES[4]] {
        let run = |toggles: usize| {
            let mut r = Rig::new(m);
            r.run(0.5);
            // A note held all the while.
            r.room(RoomMsg::Pointer(Input::Down(48, 110)));
            for _ in 0..toggles {
                r.room(RoomMsg::Metronome(true));
                r.run(0.13);
                r.room(RoomMsg::Metronome(true));
                r.run(0.07);
            }
            r.run(4.0 - r.t);
            r.room(RoomMsg::Metronome(true));
            let (t0, from, before) = (r.a.room.clock_t0, r.heard.len(), r.player().clicks());
            r.run(4.2);
            (r, t0, from, before)
        };
        let (once, t0, from, before) = run(0);
        let (many, t0_many, from_many, before_many) = run(15);
        assert!((t0 - t0_many).abs() < 0.2, "{m:?}");
        // The same state: one click's beats, one region, no transport, nothing silenced.
        let (a, b) = (once.a.room.click.expect("on"), many.a.room.click.expect("on"));
        assert_eq!((a.period_ns, a.bar, a.phase, a.gain, a.until_ns), (b.period_ns, b.bar, b.phase, b.gain, b.until_ns), "{m:?}");
        assert_eq!(many.a.room.regions.all().len(), 2, "{m:?}: free until the note, then on the grid: {:?}", many.a.room.regions);
        assert_eq!(once.a.room.regions.all().len(), 2, "{m:?}");
        for (r, from, before, what) in [(&once, from, before, "once"), (&many, from_many, before_many, "many times")] {
            let p = r.player();
            assert_eq!((p.resets(), p.is_playing()), (0, false), "{m:?} {what}: the piano never silenced, no transport");
            // Bar 1 when it was switched on (within a tick before 4 s), a beat every half second
            // to 8.2 s: nine clicks begun, nine heard (over the piano's level).
            assert_eq!(p.clicks() - before, 9, "{m:?} {what}: clicks begun");
            let heard = &r.heard[from..];
            assert_eq!(onsets(heard, 0.3).len(), 9, "{m:?} {what}: {:?}", onsets(heard, 0.3));
        }
        // The note held rings as long either way: live voices are the same.
        let held = |r: &Rig| r.a.room.sound.as_ref().map(|s| s.held()).unwrap_or_default();
        assert_eq!((held(&once), held(&many)), (vec![48], vec![48]), "{m:?}");
    }
}

#[test]
fn a_note_held_is_cut_by_nothing_the_metronome_the_playhead_a_loop_or_a_scrub_does() {
    for m in [MACHINES[1], MACHINES[2], MACHINES[3], MACHINES[4], MACHINES[5]] {
        // The piano alone, its click silent (to hear the note's own level), with and without
        // everything that moves the timeline.
        let ring = |busy: bool| {
            let mut r = Rig::new(m);
            r.a.room.click_level = 0.0;
            r.a.room.scrub_vel = 0.0;
            r.run(0.5);
            if busy {
                r.room(RoomMsg::Metronome(true));
            }
            // Bars to play again and loop later: a few short notes, let go.
            for k in 0..4 {
                r.room(RoomMsg::Pointer(Input::Down(84, 1)));
                r.run(0.1);
                r.room(RoomMsg::Pointer(Input::Up(84)));
                r.run(if k == 3 { 0.4 } else { 0.15 });
            }
            let from = r.heard.len();
            r.room(RoomMsg::Pointer(Input::Down(36, 120)));
            r.run(0.3);
            if busy {
                let now = r.zero + Duration::from_secs_f64(r.t);
                // The metronome off and on; another tempo and signature.
                r.room(RoomMsg::Metronome(true));
                r.run(0.2);
                r.room(RoomMsg::Metronome(true));
                r.run(0.3);
                r.room(RoomMsg::Bpm("90".into()));
                r.room(RoomMsg::Meter(Some(3), None));
                r.run(0.3);
                // Pause, play (what was played plays again), a loop of a bar chosen, round it.
                r.room(RoomMsg::RollPlay);
                r.run(0.2);
                r.a.room.band = Some(r.a.room.bar_of(0.8));
                r.room(RoomMsg::RollPlay);
                r.run(0.6);
                // The playhead moved by the wheel, the pane grabbed, dragged and flicked.
                r.a.room_roll(RollInput::Wheel { dx: 60.0, dy: 0.0, zoom: false }, now);
                r.run(0.2);
                r.a.room_roll(RollInput::Grab(500.0), now);
                r.a.room_roll(RollInput::Move(420.0), now + Duration::from_millis(30));
                r.a.room_roll(RollInput::Move(300.0), now + Duration::from_millis(60));
                r.a.room_roll(RollInput::Let(300.0), now + Duration::from_millis(70));
                r.run(0.5);
                r.room(RoomMsg::RollPlay);
                r.run(0.3);
                r.room(RoomMsg::Metronome(true));
            }
            r.run(6.5 - r.t);
            let p = r.player();
            assert_eq!((p.resets(), p.is_playing()), (0, false), "{m:?} (busy: {busy}): the piano never silenced, its transport never run");
            assert!(r.a.room.sound.as_ref().is_some_and(|s| s.held().contains(&36)), "{m:?}: still held");
            levels(&r.heard[from..])
        };
        let (alone, with) = (ring(false), ring(true));
        assert!(alone[4] > 0.02 && alone[40] > 0.002, "{m:?}: the piano rings on: {alone:?}");
        for k in 4..alone.len().min(with.len()) {
            assert!(with[k] > alone[k] * 0.5, "{m:?}: left ringing ({} s): {with:?} against {alone:?}", k as f32 * 0.05);
        }
    }
}

#[test]
fn the_metronome_plays_nothing_of_the_rooms_document() {
    let mut r = Rig::new(MACHINES[2]);
    let s = Scoped::alt(&r.a.studio).unwrap();
    assert!(s.drum_tracks().iter().all(|d| s.drum_hits_of(d.track).is_empty()), "the room's document has no drum pattern");
    // The click silent: what is left would be the document's own (a new project's kicks).
    r.a.room.click_level = 0.0;
    r.run(1.0);
    r.room(RoomMsg::Metronome(true));
    r.run(2.5);
    assert!(peak(&r.heard) < 1e-4, "only the click: {}", peak(&r.heard));
    assert!(r.player().clicks() >= 5 && !r.player().is_playing());
}

#[test]
fn an_output_chosen_in_the_settings_reaches_the_rooms_player_in_and_out_of_the_room() {
    let mut r = Rig::new(MACHINES[2]);
    r.run(1.0);
    r.room(RoomMsg::Metronome(true));
    r.run(0.3);
    let scope = |a: &Tangents| Scoped::alt(&a.player).unwrap().scope();
    let (main, room) = (Scoped::main(&r.a.player).scope(), scope(&r.a));
    let _ = r.a.update(Message::Devices(AudioMsg::Output(Some("an interface".into()))));
    assert!(!Arc::ptr_eq(&Scoped::main(&r.a.player).scope(), &main), "the project's player opened again");
    assert!(!Arc::ptr_eq(&scope(&r.a), &room), "the room's player opened again on the new output");
    // The new one has the click's beats (they are on the output clock) and plays the piano.
    assert!(r.a.room.click.is_some() && r.player().handed_over().beats == Some(r.a.room.click), "the click runs on");
    r.room(RoomMsg::Pointer(Input::Down(60, 110)));
    let from = r.heard.len();
    r.run(1.2);
    let heard = &r.heard[from..];
    assert!(peak(heard) > 0.01, "the piano on the new player ({})", peak(heard));
    assert!(r.player().clicks() >= 2 && r.player().resets() == 0, "its clicks on the new player, on with the beat");
    assert_eq!(Scoped::main(&r.a.player).clicks(), 0, "none on the project's");
    // Leaving (the room slides away, its piano rings on): it follows too.
    let mut a = r.a;
    let _ = a.update(Message::Room(RoomMsg::Leave));
    let _ = a.update(Message::Tick(Instant::now()));
    assert!(a.room.sound.is_some(), "sliding away, its piano still there");
    assert_eq!(Scoped::alt(&a.player).unwrap().handed_over().beats, Some(None), "the click ended with the room, and stays ended");
    let room = scope(&a);
    let _ = a.update(Message::Devices(AudioMsg::Output(Some("another".into()))));
    assert!(!Arc::ptr_eq(&scope(&a), &room), "the room's player follows while it slides away");
    let _ = a.update(Message::Tick(Instant::now() + Duration::from_secs(2)));
    assert!(Scoped::alt(&a.player).is_none() && a.room.sound.is_none());
    let _ = a.update(Message::Devices(AudioMsg::Output(None)));
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    assert!(Scoped::alt(&a.player).is_some(), "back in the room: a player of its own again");
}
