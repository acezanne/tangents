//! A [`Machine`] as a device plays it: notes and controllers at their place in the block, the
//! sound that shakes it in, its pickups out left and right, how much of it is heard.
//!
//! It is the same rig as an instrument (its notes strike the exciters; nothing comes in) and as an
//! insert (the track's sound goes to the transducer; notes the host hands it as
//! [`crate::Plugin::key_on`] strike the exciters). A note may be told of early, up to the host's
//! lookahead: it waits until it is due. So do the knocks kept on tracks of their own
//! ([`crate::Plugin::knock_on`]), which strike it whether it is an instrument or an insert; the
//! strikes each of these tells of are void apart from the others' ([`Rig::forget`]).
//!
//! **In tune** ([`Rig::set_tuned`]): notes strike a second contraption, one body of which they tune,
//! and its sound joins the first's, which goes on as it is: the transducer shakes it, the hand and
//! the kept knocks strike it.
//!
//! **By hand** (the 3D view, or any controller), as control changes: [`hand::X`] and [`hand::Y`]
//! say where (64 the middle), [`hand::BODY`] on which body, [`hand::HARD`] how hard a knock is or
//! how high a stick is taken; [`hand::KNOCK`] and [`hand::PLUCK`] do it when their value changes
//! to anything but 0 (so a host sending its controllers again does nothing), and [`hand::HOLD`]
//! above 0 is a hand laid on it; after [`hand::WITH`] a knock is an exciter set off. They are
//! tg-pop's numbers, and a few more.
//!
//! **Held** ([`hand::HELD`], the hand itself [`hand::KEEP`]): an exciter held goes on striking, as hard as the last knock was, on the beats
//! [`Rig::set_pulse`] says, each at its very sample: while the host plays on the song's own lines, and stopped
//! from the knock on in the song's tempo ([`Rig::transport`]).
//!
//! **Rolled** ([`hand::ROLL`], after [`hand::WITH`]): the fingers keep an exciter bouncing in their own time,
//! faster the more they press ([`roll`]), or on the song's lines, the finer the more they press
//! ([`Rig::set_in_time`]). It strikes at once; while it is held as well the beats have it.

use super::super::pop::{self, soft};
use super::bank::CHUNK;
use super::mics::{MICS, Mics};
use super::rebound::{pressed_pulse, roll};
use super::room::Room;
use super::{Contraption, ContraptionReading, EXCITERS, Kind, Machine, PICKUPS, PULSE, PULSE_QUARTERS, SENSORS, Sensor, Spot, Way};
use crate::Transport;
use crate::util::{Smoother, frames_in, sane_channels, sane_sr};
use std::f64::consts::TAU;

/// The hand's controllers (see the module text).
pub mod hand {
    use super::pop;
    pub const X: u8 = pop::AIM_X_CC;
    pub const Y: u8 = pop::AIM_Y_CC;
    pub const HARD: u8 = pop::HEIGHT_CC;
    pub const PLUCK: u8 = pop::PLUCK_CC;
    pub const KNOCK: u8 = pop::KNOCK_CC;
    pub const HOLD: u8 = pop::HOLD_CC;
    /// Which of a track's devices the hand is on: its insert slot or [`INSTRUMENT`] (an
    /// insert's host reads it and passes on only what is for that insert).
    pub const DEVICE: u8 = 26;
    pub const INSTRUMENT: u8 = 127;
    pub const BODY: u8 = 27;
    /// What the next knock is: 0 the hand itself, else that exciter (1, 2) where it stands.
    pub const WITH: u8 = 28;
    /// The exciters held down, a bit each (1: the first, 2: the second).
    pub const HELD: u8 = 29;
    /// The hand itself goes on striking where it is (over 0), as an exciter held does.
    pub const KEEP: u8 = 30;
    /// The exciter [`WITH`] says is rolled, pressed so much (1 … 127; 0: no more).
    pub const ROLL: u8 = 31;
}

/// Events waiting at most.
const EVENTS: usize = 128;
/// The wheel's range, semitones.
const BEND_RANGE: f32 = 2.0;
/// The output's scale at 0 dB, and the slow sways cut from it (Hz).
const GAIN: f32 = 0.5;
const RUMBLE: f64 = 25.0;
/// A beat this near after the last strike (of the time between two beats) is that strike, which came a little
/// early.
const SAME: f64 = 0.4;
/// The tempo where the host says none.
const TEMPO: f64 = 120.0;
/// Beats in a block at most.
const BEATS: usize = 32;

#[derive(Clone, Copy)]
enum Ev {
    On(u8, u8),
    /// Another track's note, and a kept knock (of which of the device's knocks tracks).
    Key(u8, u8),
    Knock(u8, u8, u8),
    Off(u8),
    Cc(u8, u8),
    /// A beat an exciter is struck on if it is held still, and a stroke of one that is rolled.
    Beat(usize),
    Stroke(usize),
    Bend(f32),
    AllOff,
}

/// An exciter rolled.
#[derive(Clone, Copy)]
struct Roll {
    press: f32,
    hard: u8,
    /// How far it is from one stroke to the next (0 … 1), and when it was (samples on `clock`).
    phase: f64,
    at: f64,
    /// When it struck last (the same clock).
    last: f64,
}

pub struct Rig {
    machine: Machine,
    /// What notes strike while they are `in_tune` (none: a device whose notes never are).
    tuned: Option<Box<Machine>>,
    in_tune: bool,
    ch: usize,
    events: [(usize, Ev); EVENTS],
    waiting: usize,
    wheel: f32,
    slide: f32,
    aim: [f32; 2],
    hard: f32,
    body: usize,
    with: usize,
    /// Whether the hand is on this device and not on another of the track's.
    mine: bool,
    last: [u8; 2],
    /// The exciters held, then the hand: how hard, and when each struck last (samples on `clock`).
    held: [Option<(u8, f64)>; EXCITERS + 1],
    rolls: [Option<Roll>; EXCITERS],
    /// Whether what is rolled keeps to the song's lines.
    in_time: bool,
    pulse: f64,
    song: Transport,
    /// The samples played, and how far into the block it is.
    clock: f64,
    now: usize,
    sr: f64,
    level: Smoother,
    mix: Smoother,
    width: Smoother,
    cut: f64,
    low: [f64; 2],
    /// The microphones and their room, how much of what is heard is theirs, and how loud.
    mics: Mics,
    room: Room,
    air: Smoother,
    loud: Smoother,
}

impl Default for Rig {
    fn default() -> Self {
        Self::new()
    }
}

impl Rig {
    pub fn new() -> Rig {
        Rig {
            machine: Machine::new(),
            tuned: None,
            in_tune: false,
            ch: 2,
            events: [(0, Ev::AllOff); EVENTS],
            waiting: 0,
            wheel: 0.0,
            slide: 0.0,
            aim: [0.0; 2],
            hard: 1.0,
            body: 0,
            with: 0,
            mine: true,
            last: [0; 2],
            held: [None; EXCITERS + 1],
            rolls: [None; EXCITERS],
            in_time: false,
            pulse: PULSE_QUARTERS[PULSE],
            song: Transport::default(),
            clock: 0.0,
            now: 0,
            sr: 48_000.0,
            level: Smoother::new(GAIN),
            mix: Smoother::new(1.0),
            width: Smoother::new(1.0),
            cut: 0.0,
            low: [0.0; 2],
            mics: Mics::USUAL,
            room: Room::new(),
            air: Smoother::new(0.0),
            loud: Smoother::new(1.0),
        }
    }

    /// One whose notes can be in tune.
    pub fn tunable() -> Rig {
        Rig { tuned: Some(Box::new(Machine::new())), ..Rig::new() }
    }

    /// Readies it, playing `c`.
    pub fn prepare(&mut self, sample_rate: f32, channels: usize, c: Contraption, level_db: f32, mix: f32) {
        let sr = sane_sr(sample_rate);
        self.sr = f64::from(sr);
        self.held = [None; EXCITERS + 1];
        self.rolls = [None; EXCITERS];
        self.ch = sane_channels(channels);
        self.cut = 1.0 - (-TAU * RUMBLE / f64::from(sr)).exp();
        for s in [&mut self.level, &mut self.mix, &mut self.width, &mut self.air, &mut self.loud] {
            s.set_time(20.0, sr);
        }
        self.set(c, level_db, mix);
        for s in [&mut self.level, &mut self.mix, &mut self.width, &mut self.air, &mut self.loud] {
            s.snap();
        }
        self.listen();
        self.machine.prepare(sr);
        if let Some(t) = &mut self.tuned {
            t.prepare(sr);
        }
        self.air_to();
        self.air.snap();
        self.room.set(self.mics, self.machine.half(), self.machine.close());
        self.room.prepare(sr);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.all(Machine::reset);
        self.waiting = 0;
        self.wheel = 0.0;
        self.slide = 0.0;
        self.last = [0; 2];
        self.low = [0.0; 2];
        self.room.clear();
    }

    /// Everything still, whose turn it is kept (tests).
    #[cfg(test)]
    pub(super) fn reset_sound(&mut self) {
        self.machine.still();
        self.low = [0.0; 2];
    }

    /// What it plays from now on, its level (dB) and how much of what comes out is it (0 … 1).
    pub fn set(&mut self, c: Contraption, level_db: f32, mix: f32) {
        self.level.set(GAIN * 10f32.powf(level_db / 20.0));
        self.mix.set(mix.clamp(0.0, 1.0));
        self.width.set(c.width.clamp(0.0, 1.0));
        self.loud.set(10f32.powf(c.mics.level / 20.0));
        self.mics = c.mics;
        self.air_to();
        self.machine.set(c);
    }

    /// How much of it the microphones are: nothing until it is known what they hear.
    fn air_to(&mut self) {
        let on = self.mics.on && self.machine.aired();
        self.air.set(if on { self.mics.mix.clamp(0.0, 1.0) } else { 0.0 });
    }

    /// Whether the microphones are heard, or are still fading.
    fn airs(&self) -> bool {
        self.mics.on || self.air.value() > 1e-5
    }

    /// The contraptions are told where the microphones are.
    fn listen(&mut self) {
        let mics = Mics { on: self.airs(), ..self.mics };
        self.all(|m| m.listen(mics));
    }

    /// From now on notes strike `c`, whose body they tune (none: what everything else does). What
    /// they struck before rings on.
    pub fn set_tuned(&mut self, c: Option<Contraption>) {
        self.in_tune = c.is_some() && self.tuned.is_some();
        if let (Some(t), Some(c)) = (&mut self.tuned, c) {
            // (The sensors sit on the contraption that is seen: the copy has none.)
            t.set(Contraption { sensors: [Sensor::NONE; SENSORS], ..c });
        }
    }

    /// What an exciter that is held strikes on: `PULSES[which]`.
    pub fn set_pulse(&mut self, which: usize) {
        self.pulse = PULSE_QUARTERS.get(which).copied().unwrap_or(PULSE_QUARTERS[PULSE]);
    }

    /// Whether an exciter that is rolled strikes on the song's lines (or in its own time).
    pub fn set_in_time(&mut self, on: bool) {
        self.in_time = on;
    }

    /// Where the song is as the next block begins.
    pub fn transport(&mut self, song: &Transport) {
        self.song = *song;
    }

    pub fn machine(&self) -> &Machine {
        &self.machine
    }

    /// What it was seen to do, and what its sensors read.
    pub fn reading(&self) -> ContraptionReading {
        self.machine.reading()
    }

    fn all(&mut self, mut f: impl FnMut(&mut Machine)) {
        f(&mut self.machine);
        if let Some(t) = &mut self.tuned {
            f(t);
        }
    }

    /// How long it rings on, at the longest that is waited for.
    pub fn tail_samples(&self) -> usize {
        let tuned = self.tuned.as_ref().filter(|t| self.in_tune || !t.at_rest()).map_or(0, |t| t.tail_samples());
        self.machine.tail_samples().max(tuned) + if self.mics.on { self.room.tail_samples() } else { 0 }
    }

    // What the host says.

    pub fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        self.wait(offset, if velocity == 0 { Ev::Off(note) } else { Ev::On(note, velocity) });
    }

    pub fn note_off(&mut self, offset: usize, note: u8) {
        self.wait(offset, Ev::Off(note));
    }

    pub fn midi(&mut self, offset: usize, [status, d1, d2]: [u8; 3]) {
        match status & 0xF0 {
            0xB0 => self.wait(offset, Ev::Cc(d1, d2)),
            0xE0 => {
                let v = (i32::from(d2 & 0x7F) << 7 | i32::from(d1 & 0x7F)) - 8192;
                self.wheel = v as f32 / 8192.0 * BEND_RANGE;
                self.wait(offset, Ev::Bend(self.wheel + self.slide));
            }
            _ => {}
        }
    }

    pub fn slide(&mut self, offset: usize, semitones: f32) {
        self.slide = if semitones.is_finite() { semitones.clamp(-crate::SLIDE_SEMIS, crate::SLIDE_SEMIS) } else { 0.0 };
        self.wait(offset, Ev::Bend(self.wheel + self.slide));
    }

    pub fn all_notes_off(&mut self) {
        self.wait(0, Ev::AllOff);
    }

    /// Another track's note, a little early maybe.
    pub fn key_on(&mut self, offset: usize, note: u8, velocity: u8) {
        self.wait(offset, Ev::Key(note, velocity));
    }

    /// A kept knock of the device's knocks track `from`, a little early maybe.
    pub fn knock_on(&mut self, offset: usize, from: usize, note: u8, velocity: u8) {
        self.wait(offset, Ev::Knock(from as u8, note, velocity));
    }

    /// The strikes told of and not yet due are void: another track's notes (`from` none), or the
    /// kept knocks of the device's knocks track `from`.
    pub fn forget(&mut self, from: Option<usize>) {
        let mut kept = 0;
        for i in 0..self.waiting {
            let void = match self.events[i].1 {
                Ev::Key(..) => from.is_none(),
                Ev::Knock(k, ..) => from == Some(usize::from(k)),
                _ => false,
            };
            if !void {
                self.events[kept] = self.events[i];
                kept += 1;
            }
        }
        self.waiting = kept;
    }

    fn wait(&mut self, offset: usize, ev: Ev) {
        if self.waiting == EVENTS {
            // Full: the first is done now, so nothing is lost (a release least of all).
            let (_, first) = self.events[0];
            self.events.copy_within(1.., 0);
            self.waiting -= 1;
            self.apply(first);
        }
        // In order of their offsets, those of one offset as they came.
        let mut at = self.waiting;
        while at > 0 && self.events[at - 1].0 > offset {
            self.events[at] = self.events[at - 1];
            at -= 1;
        }
        self.events[at] = (offset, ev);
        self.waiting += 1;
    }

    fn apply(&mut self, ev: Ev) {
        match ev {
            Ev::On(note, velocity) | Ev::Key(note, velocity) => {
                let strikes = match &mut self.tuned {
                    Some(t) if self.in_tune => {
                        let strikes = t.note_on(note, velocity);
                        self.machine.sway_by(strikes, velocity);
                        strikes
                    }
                    _ => self.machine.note_on(note, velocity),
                };
                self.machine.see(strikes, velocity);
            }
            Ev::Knock(_, note, velocity) => self.machine.knocked(note, velocity),
            Ev::Off(note) => self.all(|m| m.note_off(note)),
            Ev::Cc(cc, value) => self.control(cc, value),
            Ev::Beat(e) => {
                if let Some((hard, last)) = self.held.get_mut(e).and_then(Option::as_mut) {
                    *last = self.clock + self.now as f64;
                    let hard = *hard;
                    if e < EXCITERS {
                        self.again(e);
                        self.machine.trigger(e, hard);
                        self.machine.see([e == 0, e == 1], hard);
                    } else {
                        let strength = f32::from(hard) / 127.0;
                        self.machine.by_hand(Way::Strike, self.under(), self.tip(), strength);
                        self.machine.see_at(self.under(), strength);
                    }
                }
            }
            Ev::Stroke(e) => {
                // (Struck otherwise since this was told of, it goes on from there.)
                let now = self.clock + self.now as f64;
                if self.rolls.get(e).is_some_and(|r| r.is_some_and(|r| r.at > now)) {
                    self.stroke(e);
                }
            }
            Ev::Bend(semitones) => self.all(|m| m.bend(semitones)),
            Ev::AllOff => self.all(Machine::all_off),
        }
    }

    fn control(&mut self, cc: u8, value: u8) {
        let share = f32::from(value.min(127)) / 127.0;
        match cc {
            hand::DEVICE => self.mine = value == hand::INSTRUMENT,
            hand::X..=hand::HOLD | hand::BODY | hand::WITH | hand::HELD | hand::KEEP | hand::ROLL if !self.mine => {}
            hand::X => self.aim[0] = pop::aim_of(value),
            hand::Y => self.aim[1] = pop::aim_of(value),
            hand::HARD => self.hard = share,
            hand::BODY => self.body = usize::from(value),
            hand::WITH => self.with = usize::from(value),
            hand::KNOCK => {
                let struck = value != 0 && value != self.last[1];
                if let (true, Some(e)) = (struck, self.with.checked_sub(1)) {
                    self.machine.trigger(e, self.velocity());
                    self.again(e);
                } else if struck {
                    self.machine.by_hand(Way::Strike, self.under(), self.tip(), self.hard);
                }
                self.last[1] = value;
            }
            hand::PLUCK => {
                if value != 0 && value != self.last[0] {
                    self.pluck();
                }
                self.last[0] = value;
            }
            hand::HOLD => self.all(|m| m.hush(value > 0)),
            hand::KEEP => {
                let now = (self.velocity(), self.clock + self.now as f64);
                self.held[EXCITERS] = (value > 0).then(|| self.held[EXCITERS].unwrap_or(now));
            }
            hand::HELD => {
                let now = (self.velocity(), self.clock + self.now as f64);
                for (e, held) in self.held.iter_mut().enumerate().take(EXCITERS) {
                    *held = (value >> e & 1 == 1).then(|| held.unwrap_or(now));
                }
            }
            hand::ROLL => {
                let Some(e) = self.with.checked_sub(1).filter(|e| *e < EXCITERS) else { return };
                let (hard, at) = (self.velocity(), self.clock + self.now as f64);
                let was = std::mem::take(&mut self.rolls[e]);
                self.rolls[e] =
                    (value > 0).then(|| Roll { press: share, hard, ..was.unwrap_or(Roll { press: share, hard, phase: 0.0, at, last: at }) });
                if was.is_none() && value > 0 {
                    self.stroke(e);
                }
            }
            120 => {
                self.held = [None; EXCITERS + 1];
                self.rolls = [None; EXCITERS];
                self.all(Machine::reset);
            }
            121 => {
                self.wheel = 0.0;
                self.slide = 0.0;
                self.all(|m| m.bend(0.0));
            }
            123 => self.all(Machine::all_off),
            _ => {}
        }
    }

    /// Exciter `e` has just been struck otherwise: its roll goes on from there.
    fn again(&mut self, e: usize) {
        let at = self.clock + self.now as f64;
        if let Some(r) = self.rolls.get_mut(e).and_then(Option::as_mut) {
            (r.phase, r.at, r.last) = (0.0, at, at);
        }
    }

    /// A stroke of exciter `e`'s roll, unless the beats have it.
    fn stroke(&mut self, e: usize) {
        let now = self.clock + self.now as f64;
        let Some(r) = self.rolls[e].as_mut().filter(|_| self.held[e].is_none()) else { return };
        r.last = now;
        let hard = (f32::from(r.hard) * roll(r.press, 0, 0.5).1).round().clamp(1.0, 127.0) as u8;
        self.machine.trigger(e, hard);
        self.machine.see([e == 0, e == 1], hard);
    }

    /// The strokes of the next `frames` samples of the exciters rolled.
    fn strokes(&mut self, frames: usize) {
        for e in 0..EXCITERS {
            let Some(mut r) = self.rolls[e] else { continue };
            if self.in_time {
                self.lines(PULSE_QUARTERS[pressed_pulse(r.press)], r.last, frames, Ev::Stroke(e));
                (r.phase, r.at) = (0.0, self.clock + frames as f64);
                self.rolls[e] = Some(r);
                continue;
            }
            let x = self.machine.wanted().exciters[e];
            let step = roll(r.press, x.tip, x.weight).0 * self.sr;
            let first = r.phase.floor() + 1.0;
            r.phase += (self.clock - r.at) / step;
            let end = r.phase + frames as f64 / step;
            // (One missed by a hair at the last block's end is this one's.)
            for i in (0..BEATS).map(|i| first + i as f64).take_while(|i| *i <= end) {
                self.wait((((i - r.phase) * step).max(0.0) as usize).min(frames - 1), Ev::Stroke(e));
            }
            (r.phase, r.at) = (end.fract(), self.clock + frames as f64);
            self.rolls[e] = Some(r);
        }
    }

    /// Where the hand is.
    fn under(&self) -> Spot {
        Spot::on(self.body, 0.5 + 0.5 * self.aim[0], 0.5 + 0.5 * self.aim[1])
    }

    /// How hard the hand knocks, as a note would.
    fn velocity(&self) -> u8 {
        (self.hard * 127.0).round().clamp(1.0, 127.0) as u8
    }

    /// The beats of the next `frames` samples that fall to the exciters held.
    fn beats(&mut self, frames: usize) {
        for e in 0..self.held.len() {
            if let Some((_, last)) = self.held[e] {
                self.lines(self.pulse, last, frames, Ev::Beat(e));
            }
        }
    }

    /// `ev` on each of the song's lines in the next `frames` samples, `pulse` quarter notes apart, or stopped so
    /// far on from `last`, when it was last.
    fn lines(&mut self, pulse: f64, last: f64, frames: usize, ev: Ev) {
        let tempo = if self.song.tempo.is_finite() && self.song.tempo > 0.0 { self.song.tempo } else { TEMPO };
        // (A beat in samples, and the first of them from here on.)
        let step = pulse * 60.0 / tempo * self.sr;
        let since = last - self.clock;
        let first = if self.song.playing {
            // (A line the last block ended on, by a hair, is this one's.)
            let lines = self.song.quarters / pulse;
            ((lines - 1e-6).ceil() - lines) * step
        } else {
            since + step
        };
        for at in (0..BEATS).map(|i| first + i as f64 * step).take_while(|at| *at < frames as f64) {
            if at >= since + SAME * step {
                self.wait(at.max(0.0) as usize, ev);
            }
        }
    }

    /// The hand knocks with the first exciter's tip.
    fn tip(&self) -> usize {
        self.machine.wanted().exciters[0].tip
    }

    /// The hand pulls: a stick by the way and the amount it aims, at a height; anything else at
    /// the place it aims at.
    fn pluck(&mut self) {
        let [x, y] = self.aim;
        let stick = self.machine.wanted().body(self.body).is_some_and(|b| b.kind == Kind::Stick);
        let (at, amount) = if stick {
            // (Pulled back is pulled forward the other way round: the same sound.)
            let way = if x < 0.0 { (-y).atan2(-x) } else { y.atan2(x) } / std::f32::consts::PI;
            (Spot::on(self.body, self.hard.clamp(0.05, 1.0), 0.5 + way), (x * x + y * y).sqrt().min(1.0))
        } else {
            (Spot::on(self.body, 0.5 + 0.5 * x, 0.5 + 0.5 * y), self.hard)
        };
        self.machine.by_hand(Way::Pluck, at, 0, amount);
    }

    /// Does what is due now; the samples until something is due next.
    fn due(&mut self, at: usize) -> usize {
        self.now = at;
        let mut done = 0;
        while done < self.waiting && self.events[done].0 <= at {
            let (_, ev) = self.events[done];
            done += 1;
            // (`apply` never touches the queue.)
            self.apply(ev);
        }
        if done > 0 {
            self.events.copy_within(done..self.waiting, 0);
            self.waiting -= done;
        }
        if self.waiting > 0 { self.events[0].0 - at } else { usize::MAX }
    }

    // Sounding.

    pub fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len());
        let frames = if ch == 0 { frames } else { frames_in(io, frames, ch) };
        if frames > 0 {
            self.beats(frames);
            self.strokes(frames);
        }
        self.listen();
        self.air_to();
        let airs = self.airs();
        if airs {
            self.room.set(self.mics, self.machine.half(), self.machine.close());
        }
        let mut out = [[0.0f32; CHUNK]; PICKUPS];
        let mut at = 0;
        while at < frames {
            let n = self.due(at).min(CHUNK).min(frames - at);
            let mut input = [0.0f32; CHUNK];
            if ch > 0 {
                let share = 1.0 / ch.min(2) as f32;
                for c in io.iter().take(ch.min(2)) {
                    input.iter_mut().zip(&c[at..at + n]).for_each(|(i, x)| *i += if x.is_finite() { x * share } else { 0.0 });
                }
            }
            self.machine.run(n, Some(&input), &mut out);
            self.bounced(false);
            let mut ears = *self.machine.in_air();
            if let Some(t) = self.tuned.as_mut().filter(|t| !t.at_rest() || t.bounces()) {
                let mut more = [[0.0f32; CHUNK]; PICKUPS];
                t.run(n, None, &mut more);
                out.iter_mut().flatten().zip(more.iter().flatten()).for_each(|(o, m)| *o += m);
                ears.iter_mut().flatten().zip(t.in_air().iter().flatten()).for_each(|(o, m)| *o += m);
                self.machine.moved(n, &more);
            }
            self.bounced(true);
            let mut air = [[0.0f32; CHUNK]; MICS];
            if airs {
                self.room.run(n, &ears, &mut air);
            }
            self.place(&mut out, airs.then_some(&air), n);
            self.blend(io, ch, at, n, &out);
            at += n;
        }
        (self.clock, self.now) = (self.clock + frames as f64, 0);
        // What is told of and not yet due comes that much nearer.
        self.events.iter_mut().take(self.waiting).for_each(|e| e.0 = e.0.saturating_sub(frames));
    }

    /// The exciters that landed again on the contraption (`copy`: on the one in tune) are seen to.
    fn bounced(&mut self, copy: bool) {
        let landed = if copy { self.tuned.as_mut().map(|t| t.landed()) } else { Some(self.machine.landed()) };
        for (e, hard) in landed.into_iter().flatten().enumerate().filter(|(_, hard)| *hard > 0.0) {
            let (strikes, velocity) = ([e == 0, e == 1], (hard * 127.0).round().clamp(1.0, 127.0) as u8);
            if copy {
                self.machine.sway_by(strikes, velocity);
            }
            self.machine.see(strikes, velocity);
        }
    }

    /// The pickups' sounds as a left and a right, and the microphones' (`air`) in their stead as far as they are
    /// heard, their sways cut, at the level.
    fn place(&mut self, out: &mut [[f32; CHUNK]; PICKUPS], air: Option<&[[f32; CHUNK]; MICS]>, n: usize) {
        let c = self.machine.wanted();
        let there = c.pickups.map(|p| c.there(&p.at));
        let [left, right] = out;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate().take(n) {
            let (a, b) = match there {
                [true, false] => (*l, *l),
                [false, true] => (*r, *r),
                _ => (*l, *r),
            };
            let (mid, side) = (0.5 * (a + b), 0.5 * (a - b) * self.width.next());
            let level = self.level.next();
            let mut both = [mid + side, mid - side];
            if let Some(air) = air {
                let (much, loud) = (self.air.next(), self.loud.next());
                both = std::array::from_fn(|k| (1.0 - much) * both[k] + much * loud * air[k][i]);
            }
            for (o, (x, low)) in [&mut *l, &mut *r].into_iter().zip(both.into_iter().zip(&mut self.low)) {
                let x = f64::from(x);
                *low += self.cut * (x - *low);
                let y = soft((x - *low) as f32 * level);
                *o = if y.is_finite() { y } else { 0.0 };
            }
        }
        if self.machine.at_rest() && self.tuned.as_ref().is_none_or(|t| t.at_rest()) {
            // (What is left in the cut is far below hearing: gone, so that rest is silence.)
            self.low.iter_mut().for_each(|l| *l = if l.abs() < 1e-7 { 0.0 } else { *l });
        }
    }

    fn blend(&mut self, io: &mut [Vec<f32>], ch: usize, at: usize, n: usize, out: &[[f32; CHUNK]; PICKUPS]) {
        for i in 0..n {
            let mix = self.mix.next();
            let mono = [0.5 * (out[0][i] + out[1][i])];
            let wet: &[f32] = if ch == 1 { &mono } else { &[out[0][i], out[1][i]] };
            for (c, x) in io.iter_mut().enumerate().take(ch) {
                let dry = if x[at + i].is_finite() { x[at + i] } else { 0.0 };
                x[at + i] = dry * (2.0 - 2.0 * mix).min(1.0) + wet.get(c).copied().unwrap_or(0.0) * (2.0 * mix).min(1.0);
            }
        }
    }
}
