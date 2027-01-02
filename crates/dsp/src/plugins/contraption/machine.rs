//! Runs any [`Contraption`]: builds its modes from the config, strikes and pulls them, shakes them
//! with a signal and says what the pickups hear, a chunk at a time.
//!
//! A change of the config is taken at the next chunk, at most every [`SETTLE`] samples (a slider
//! dragged or a lane moving changes it every block). What sounds goes on in the new modes; what
//! the pickups hear is faded from the old places to the new. Only another kind of body, or
//! another way of holding them, starts from rest.
//!
//! While something sounds a body's sizes and springs glide to their new values in [`GLIDE`]
//! seconds. A hand on a control sends sixty steps a second at best, and sixty jumps of every pitch a
//! second are a growl of their own; gone over in even steps, each ending where the next
//! begins, they are one movement.
//!
//! **Loudness.** A strike puts in the same energy whatever it strikes (times its force), so a
//! contraption is about as loud in felt as in glass, large as small. The transducer is scaled so
//! that a sound with music's balance (as much in every octave) comes out about as loud as it went
//! in, whatever the body's size and damping.

use super::super::pop::{ENERGY, ceiling, model, pulse_share};
use super::bank::{Bank, CHUNK, FADE, Pushes, SHAKEN, SOURCES};
use super::bodies::{Form, GAP, Mode, Modes, Reach};
use super::chain::{Chain, Links, bright, deep};
use super::cymbal::{TABLE, on_it};
use super::mics::{self, EARS, Ears, MICS, Mics, SEATS};
use super::rebound::{Bounce, LASTS};
use super::sway::Sway;
use super::tied::{EACH, Frame, N, ROWS, Row, Tie, Voice, turning};
use super::{
    BODIES, Contraption, ContraptionReading, DAMPERS, EXCITER_NOTE, EXCITERS, Exciter, Hold, JOINTS, Kind, LIGHTEST, Notes, PICKUPS, RESTS, SEEN,
    SPLIT, Sense, Spot, TIPS, Way, place_of,
};
use crate::biquad::{Biquad, FilterType};
use std::f64::consts::TAU;
use std::sync::LazyLock;

/// Contraptions sounding at once where the notes tune a body.
pub const VOICES: usize = 6;
/// The most modes a contraption may have.
pub const DETAIL_MAX: usize = 1536;
/// The sources' numbers: the transducer ([`SHAKEN`]), the exciters from [`FIRST`], the hand.
const FIRST: usize = 1;
const HAND: usize = 3;
/// What can bounce: the exciters, then the hand's stick, which is pushed as the first exciter is.
const STICKS: usize = EXCITERS + 1;
/// Strikes under way at once.
const PULSES: usize = 24;
/// The samples between two changes of the config: as many as one is gone over to in.
const SETTLE: usize = FADE;
/// The seconds a body takes to a new size: two frames of a screen, so that a control moved frame by
/// frame moves it evenly.
const GLIDE: f64 = 0.032;
/// A full strike's energy against a full pull's (as tg-pop's knock against its pluck), and the
/// pickups' scale on a stick and on everything else.
const STRIKE: f64 = 0.4;
const STICK_HEARD: f64 = 1.5;
const HEARD: f64 = 1.25;
/// The microphones' scale, where the pickups hear as much: room for what is loud above the bell.
const HEARD_IN_AIR: f64 = 0.8;
/// That is for so long a blow (s). A shorter one's high tones go past the microphones more than they go to them.
const LONG_BLOW: f64 = 0.000_5;
/// What brings a sound shaken in out as loud as it came (the pickups' scale and the device's
/// output undone, and what the transducer's filters take).
const SHAKEN_HEARD: f32 = 1.8;
/// Under this (Hz) a mode is a slow sway, seen and not heard: it takes no part in the balance (it
/// comes into it little by little, from as much below to as much above: a plate on the move has a mode
/// pass here every few moments, and none may be heard to).
const SWAY: f64 = 25.0;
const SWAY_EDGE: f64 = 5.0;
/// The loss a full felt pad adds, a second; a hand on the body; a note let go at `release` 1.
const PAD: f64 = 300.0;
const HAND_ON: f64 = 260.0;
/// What a cymbal held between the fingers loses more a second: it is still in a fifth of one.
const GRABBED: f64 = 40.0;
const LET_GO: f64 = 420.0;
/// How a quiet sound is told from none.
const QUIET: f32 = 1.0e-9;
/// How soon the transducer's reading falls off, seconds.
const SHAKE_FALLS: f64 = 0.1;

/// The places kept read: the transducer, the exciters, the hand, the pickups, the dampers, a chain's rests.
const PLACES: usize = RESTED + RESTS;
const RESTED: usize = SOURCES + PICKUPS + DAMPERS;

#[derive(Default)]
struct Place {
    reach: Reach,
    /// What it was read for: the kind, the place, how many shapes, over a patch, and a cymbal's form.
    read: Option<(Kind, (f32, f32), usize, bool, u32)>,
    body: Option<usize>,
}

impl Place {
    fn at(&self, body: usize, m: &Mode) -> f64 {
        if self.body == Some(body) { f64::from(self.reach.at(m)) } else { 0.0 }
    }
}

/// How long (s) the head `TIPS[tip]` as heavy as `weight` stays on what it strikes, `hard` (0 … 1).
fn contact(tip: usize, weight: f32, hard: f64) -> f64 {
    let tip = TIPS.get(tip).unwrap_or(&TIPS[0]);
    tip.contact * 8f64.powf(f64::from(weight.clamp(LIGHTEST, 1.0)) - 0.5) * hard.max(0.02).powf(-tip.give)
}

#[derive(Clone, Copy, Default)]
struct Pulse {
    source: usize,
    voice: usize,
    /// Samples until it starts, done and in all.
    wait: u32,
    done: u32,
    len: u32,
    scale: f64,
}

/// A strike or a pull: what does it, where, and how hard (0 … 1).
#[derive(Clone, Copy)]
struct Hit {
    source: usize,
    exciter: Exciter,
    strength: f64,
    voice: usize,
    /// The samples until it lands.
    wait: u32,
}

pub struct Machine {
    sr: f32,
    dt: f64,
    top: f64,
    c: Contraption,
    want: Contraption,
    since: usize,
    /// The builds left until a body is the size that is wanted.
    glide: usize,
    modes: [Modes; BODIES],
    forms: [Option<Form>; BODIES],
    /// Where each mode rings (rad/s) and what it loses a second.
    rings: [Vec<(f64, f64)>; BODIES],
    /// Where each body's lanes start in the bank.
    from: [usize; BODIES],
    places: [Place; PLACES],
    bank: Bank,
    frame: Box<Frame>,
    voices: Box<[Voice; VOICES]>,
    pulses: [Pulse; PULSES],
    /// The exciters and the hand's stick on their way back down, how hard each is pushed, and how hard each has landed
    /// again since that was last asked.
    bounces: [Option<Bounce>; STICKS],
    rebound: [f32; EXCITERS],
    landed: [f32; EXCITERS],
    /// The stick in the hand as it last struck.
    stick: Exciter,
    count: u64,
    turn: usize,
    semitones: f64,
    /// The transducer: what a sample is worth (now, and where that goes with the fade), and its
    /// filters.
    shake: f32,
    shaking: f32,
    level: crate::util::Smoother,
    low: Biquad,
    high: Biquad,
    /// How far the last change is gone over to (1: all the way).
    fade: f32,
    /// A hand on what no note tunes.
    hushed: bool,
    seen: ContraptionReading,
    /// How it is seen to move, for its sensors.
    sway: Sway,
    /// What of it the microphones and the room hear, the samples since that was last gone on with, and the last
    /// chunk of it.
    ears: Ears,
    listened: usize,
    in_air: [[f32; CHUNK]; EARS],
    /// How long the blow lasts by which they are as loud as they are.
    struck: f64,
    /// The chain as it hangs and as it is to, its links, and what else moves the metal under it (see
    /// [`Machine::moved`]).
    hung: Chain,
    hang: Chain,
    links: Links,
    moved: [f32; CHUNK],
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}

/// The share of a sound with music's balance that falls on `omega` (rad/s), against white noise
/// of the same loudness: as much in every octave from 60 Hz up.
fn music(omega: f64, dt: f64) -> f64 {
    0.5 / dt / (6.2 * (omega / TAU).max(60.0))
}

impl Machine {
    pub fn new() -> Machine {
        // (A cymbal's shapes, worked out now: a body may become one while it sounds.)
        LazyLock::force(&TABLE);
        mics::ready();
        let mut m = Machine {
            sr: 48_000.0,
            dt: 1.0 / 48_000.0,
            top: 1.0,
            c: Contraption::EMPTY,
            want: Contraption::EMPTY,
            since: 0,
            glide: 0,
            modes: std::array::from_fn(|_| Modes::default()),
            forms: [None; BODIES],
            rings: std::array::from_fn(|_| Vec::with_capacity(DETAIL_MAX)),
            from: [0; BODIES],
            places: std::array::from_fn(|_| Place::default()),
            bank: Bank::new(DETAIL_MAX + N + BODIES * GAP),
            frame: Box::new(Frame::new()),
            voices: Box::new(std::array::from_fn(|_| Voice::default())),
            pulses: [Pulse::default(); PULSES],
            bounces: [None; STICKS],
            rebound: [0.0; EXCITERS],
            landed: [0.0; EXCITERS],
            stick: Exciter::NONE,
            count: 0,
            turn: 0,
            semitones: 0.0,
            shake: 0.0,
            shaking: 0.0,
            level: crate::util::Smoother::new(1.0),
            low: Biquad::design(FilterType::HighPass, 20.0, 0.707, 0.0, 48_000.0),
            high: Biquad::design(FilterType::LowPass, 20_000.0, 0.707, 0.0, 48_000.0),
            fade: 1.0,
            hushed: false,
            seen: ContraptionReading::default(),
            sway: Sway::new(),
            ears: Ears::new(SEATS),
            listened: 0,
            in_air: [[0.0; CHUNK]; EARS],
            struck: 0.0,
            hung: Chain::NONE,
            hang: Chain::NONE,
            links: Links::new(),
            moved: [0.0; CHUNK],
        };
        m.prepare(48_000.0);
        m
    }

    /// Readies it for a sample rate, at rest.
    pub fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        self.dt = 1.0 / f64::from(sr);
        self.top = ceiling(self.dt);
        self.level.set_time(20.0, sr);
        self.build(true);
        self.level.snap();
        self.reset();
    }

    pub fn reset(&mut self) {
        self.still();
        self.low.reset();
        self.high.reset();
        self.semitones = 0.0;
        self.turn = 0;
        self.arrive();
        self.hushed = false;
        self.seen.shake = 0.0;
    }

    /// What it was seen to do, and what its sensors read.
    pub fn reading(&self) -> ContraptionReading {
        ContraptionReading { sensors: self.sway.sensed(), ..self.seen }
    }

    /// How it is seen to move.
    pub fn sway(&self) -> &Sway {
        &self.sway
    }

    /// Nothing moves any more.
    pub(super) fn still(&mut self) {
        self.bank.clear();
        self.voices.iter_mut().for_each(|v| {
            v.clear();
            v.note = None;
        });
        self.pulses = [Pulse::default(); PULSES];
        self.bounces = [None; STICKS];
        self.landed = [0.0; EXCITERS];
        self.sway.clear();
    }

    /// Whatever is being gone over to is there now.
    fn arrive(&mut self) {
        self.fade = 1.0;
        self.shaking = self.shake;
        self.bank.arrive();
    }

    /// Has it be `c` from the next chunk on.
    pub fn set(&mut self, mut c: Contraption) {
        // (A push on a stick is none of its build: it may change all the time, and nothing is built anew.)
        for (now, e) in self.rebound.iter_mut().zip(&mut c.exciters) {
            *now = std::mem::take(&mut e.rebound);
        }
        // (Nor are its microphones, which may move as much: see [`Machine::listen`].)
        c.mics = Mics::USUAL;
        // (Nor a chain.)
        self.hang = std::mem::replace(&mut c.chain, Chain::NONE);
        if c != self.want {
            self.want = c;
            self.glide = (GLIDE / (SETTLE as f64 * self.dt)).round() as usize;
        }
    }

    /// Whether a chain lies on it.
    fn chained(&self) -> bool {
        self.hung.on && self.round() && self.c.tuned.is_none()
    }

    /// What its copy in tune sounded like in the last chunk, `n` samples: the chain lies on that too.
    pub fn moved(&mut self, n: usize, by: &[[f32; CHUNK]; PICKUPS]) {
        if self.chained() {
            self.moved = std::array::from_fn(|i| if i < n { (0.5 / HEARD) as f32 * (by[0][i] + by[1][i]) } else { 0.0 });
        }
    }

    /// Where its microphones are (or that there are none).
    pub fn listen(&mut self, mics: Mics) {
        self.ears.set(mics);
    }

    /// Whether it is known what the microphones hear.
    pub fn aired(&self) -> bool {
        self.ears.even > 0.0
    }

    /// How loud it is at the microphones against a metre off all round (power).
    pub fn close(&self) -> f32 {
        self.ears.close
    }

    /// What the microphones and the room have heard of the last chunk.
    pub fn in_air(&self) -> &[[f32; CHUNK]; EARS] {
        &self.in_air
    }

    /// The first body's half sizes, metres.
    pub fn half(&self) -> [f32; 2] {
        self.forms[0].map_or([0.25; 2], |f| [0.5 * f.spec.a as f32, 0.5 * if f.kind == Kind::Cymbal { f.spec.a } else { f.spec.b } as f32])
    }

    /// How long the shortest blow there is lasts (s): that of the brightest head.
    fn shortest(&self) -> f64 {
        let heads = self.c.exciters.iter().filter(|e| e.way != Way::None).map(|e| contact(e.tip, e.weight, 0.5));
        let long = heads.fold(f64::MAX, f64::min);
        if long == f64::MAX { contact(0, 0.5, 0.5) } else { long }
    }

    /// The microphones hear the modes as they are now: some more of them, or (`whole`) all.
    fn hear_more(&mut self, whole: bool) {
        let (list, rings) = (&self.modes[0].list, &self.rings[0]);
        let anew = self.ears.go_on(list, rings, &self.modes[0].formed, whole);
        let long = self.shortest();
        if (anew != [false; 2] || long != self.struck) && !self.ears.unknown() {
            self.struck = long;
            // As loud a metre off, all round, as the pickups are when the brightest head there is strikes: what it
            // puts into the high tones is what the air is full of, and hard hits are not to run into the ceiling.
            let (mut plain, mut round, mut near) = (0.0, 0.0, 0.0);
            for (m, &(w, _)) in list.iter().zip(rings) {
                // (The sways are not heard.)
                if w < TAU * SWAY {
                    continue;
                }
                let much = f64::from(m.stands_for) * pulse_share(w * long / TAU);
                let at = |mic: usize| self.ears.at(m, mic).iter().map(|v| f64::from(v * v)).sum::<f64>();
                plain += much;
                round += much * (w * f64::from(self.ears.round(m))).powi(2);
                near += much * w * w * (0..MICS).map(at).sum::<f64>() / MICS as f64;
            }
            if round > 0.0 {
                // (The first time it is known only when both are.)
                self.ears.close = (near / round) as f32;
                self.ears.even = (HEARD_IN_AIR * (LONG_BLOW / long).powf(0.4) * (plain / round).sqrt()) as f32;
            }
        }
        self.ears.come(whole);
        self.weigh_ears();
    }

    /// How much of each mode goes to each of the microphones and to the room.
    fn weigh_ears(&mut self) {
        let even = f64::from(self.ears.even_now);
        let tied = self.frame.n[0];
        for (i, (m, (w, _))) in self.modes[0].list.iter().zip(&self.rings[0]).enumerate() {
            let much = even * w;
            let mut by = [0.0; mics::WEIGHED];
            let (near, wide) = self.ears.now(m);
            for (mic, [now, late]) in near.into_iter().enumerate() {
                (by[2 * mic], by[2 * mic + 1]) = (-much * f64::from(now), much * f64::from(late));
            }
            // (Half of them the other way round: all at once they would be a click.)
            let way = if m.seat.count_ones() % 2 == 0 { 1.0 } else { -1.0 };
            by[2 * MICS] = way * much * f64::from(wide);
            for (of, by) in by.into_iter().enumerate() {
                if i < tied {
                    self.frame.ears_to[of][i] = by;
                } else if self.c.tuned != Some(0) {
                    self.bank.weigh(self.from[0] + usize::from(m.seat), of, by as f32);
                }
            }
        }
    }

    /// What is wanted, the bodies' sizes and springs one step nearer to it than they are.
    fn nearer(&mut self) -> Contraption {
        let mut c = self.want;
        let left = self.glide;
        self.glide = left.saturating_sub(1);
        if left > 1 && !self.at_rest() {
            for (to, now) in c.bodies.iter_mut().zip(&self.c.bodies).filter(|(to, now)| to.kind == now.kind) {
                let near = |to: &mut f32, now: f32| {
                    if *to > 0.0 && now > 0.0 {
                        *to = now * (*to / now).powf(1.0 / left as f32);
                    }
                };
                near(&mut to.size, now.size);
                near(&mut to.shape, now.shape);
                near(&mut to.thickness, now.thickness);
                near(&mut to.springs.stiffness, now.springs.stiffness);
                if to.kind == Kind::Cymbal {
                    to.formed = now.formed.towards(&to.formed, 1.0 / left as f32);
                    to.stuff = now.stuff.blend(&to.stuff, 1.0 / left as f32);
                }
            }
        }
        c
    }

    /// The contraption as it is wanted (its exciters' rebound left out).
    pub fn wanted(&self) -> &Contraption {
        &self.want
    }

    /// Whether a cymbal's form is still being worked out.
    fn forming(&self) -> bool {
        self.c.bodies.iter().zip(&self.modes).any(|(b, m)| b.kind == Kind::Cymbal && m.formed.busy())
    }

    /// Whether nothing moves and nothing is about to.
    pub fn at_rest(&self) -> bool {
        !self.bank.sounding() && self.voices.iter().all(|v| !v.active) && self.pulses.iter().all(|p| p.done >= p.len)
    }

    /// How long the slowest mode takes to fall to a thousandth (at most 20 seconds), in samples.
    pub fn tail_samples(&self) -> usize {
        let least = self.rings.iter().flatten().filter(|r| r.0 > TAU * SWAY).map(|r| r.1).fold(f64::MAX, f64::min);
        let bounces = if self.rebound.iter().any(|r| *r > 0.0) { LASTS } else { 0.0 };
        (((13.8 / least.max(1e-3)).max(f64::from(self.sway.lasts())).min(20.0) + bounces) / self.dt) as usize
    }

    /// Modes in use, tied and free.
    pub fn modes(&self) -> (usize, usize) {
        (self.frame.n.iter().sum(), self.bank.len())
    }

    pub fn voices_sounding(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    /// Builds what is wanted; `fresh`: all of it, whatever was there.
    fn build(&mut self, fresh: bool) {
        let (was, now) = (self.c, if fresh { self.want } else { self.nearer() });
        self.since = 0;
        let kinds = |c: &Contraption| {
            let bodies: [(Kind, bool); BODIES] = std::array::from_fn(|b| (c.bodies[b].kind, c.is_tied(b)));
            (bodies, c.tuned)
        };
        if kinds(&was) != kinds(&now) {
            self.bank.clear();
            self.voices.iter_mut().for_each(Voice::clear);
            self.pulses = [Pulse::default(); PULSES];
        }
        self.c = now;
        // (Only who strikes, shakes and hears, and where, may have changed: the modes stay.)
        let same = was.bodies == now.bodies
            && was.joints == now.joints
            && was.dampers == now.dampers
            && (was.tuned, was.detail, was.air) == (now.tuned, now.detail, now.air);
        // (A cymbal's form is worked out little by little.)
        let mut same = same;
        for (b, body) in now.bodies.iter().enumerate() {
            same &= !self.modes[b].form(body, self.few(b), fresh);
        }
        if fresh || !same {
            self.fill_modes();
        }
        self.read_places();
        if fresh || !same {
            self.build_modes();
            self.build_rows();
            for v in self.voices.iter_mut().filter(|v| v.active) {
                v.retune(&self.frame, self.semitones);
            }
        }
        self.weigh();
        if let Some(f) = &self.forms[0] {
            let turn = if f.kind == Kind::Cymbal { self.modes[0].formed.turn() } else { 0 };
            self.ears.look(f.kind, self.half(), turn);
        }
        if self.ears.on() {
            if fresh { self.hear_more(true) } else { self.weigh_ears() }
        }
        let t = &now.transducer;
        self.level.set(if now.there(&t.at) { 10f32.powf(t.level / 20.0) } else { 0.0 });
        self.low.set(FilterType::HighPass, t.low_cut, 0.707, 0.0, self.sr);
        self.high.set(FilterType::LowPass, t.high_cut, 0.707, 0.0, self.sr);
        self.sway.set(&now, self.sr);
    }

    /// The modes each body may have.
    fn share(&self) -> usize {
        let there = (0..BODIES).filter(|b| self.c.body(*b).is_some()).count().max(1);
        (self.c.detail.min(DETAIL_MAX) / there).max(EACH)
    }

    /// Whether body `b` has only its lowest modes.
    fn few(&self, b: usize) -> bool {
        self.c.tuned == Some(b) || self.share() <= EACH
    }

    fn fill_modes(&mut self) {
        let (c, share) = (self.c, self.share());
        // (Each body has as many lanes as it may ever need, so that one leaves the others theirs.)
        let mut from = 0;
        for b in (0..BODIES).filter(|b| c.body(*b).is_some()) {
            self.from[b] = from;
            from += share + GAP;
        }
        for (b, body) in c.bodies.iter().enumerate() {
            self.modes[b].fill(body, self.top, share, self.few(b));
            self.forms[b] = c.body(b).map(|body| {
                let f = Form::of(body);
                Form { low: self.modes[b].low(&f), ..f }
            });
        }
    }

    /// Each place's shapes for its body's modes.
    fn read_places(&mut self) {
        let c = self.c;
        let spots: [(Spot, bool); PLACES] = [
            (c.transducer.at, false),
            (c.exciters[0].at, false),
            (c.exciters[1].at, false),
            (self.places[HAND].read.map_or(Spot::NONE, |r| Spot { body: self.places[HAND].body, x: r.1.0, y: r.1.1 }), false),
            (c.pickups[0].at, c.pickups[0].sense == Sense::Air),
            (c.pickups[1].at, c.pickups[1].sense == Sense::Air),
            (c.dampers[0].at, false),
            (c.dampers[1].at, false),
            (Spot::NONE, false),
            (Spot::NONE, false),
            (Spot::NONE, false),
            (Spot::NONE, false),
        ];
        for (i, (at, patch)) in spots.into_iter().enumerate().take(RESTED) {
            self.read_place(i, &at, patch);
        }
    }

    fn read_place(&mut self, i: usize, at: &Spot, patch: bool) {
        let p = &mut self.places[i];
        p.body = at.body.filter(|b| self.c.body(*b).is_some());
        let Some(b) = p.body else { return };
        // (A few shapes more than now, so a size on the move reads no place again each time.)
        let n = self.modes[b].along().next_multiple_of(32);
        let formed = &self.modes[b].formed;
        let turn = if self.c.bodies[b].kind == Kind::Cymbal { formed.turn() } else { 0 };
        let what = (self.c.bodies[b].kind, (at.x, at.y), n, patch, turn);
        if p.read != Some(what) {
            p.reach.read(what.0, what.1, n, patch, formed);
            p.read = Some(what);
        }
    }

    /// The loss a second of body `b`'s mode `m` beside its stuff's own.
    fn drag(&self, b: usize, m: &Mode) -> f64 {
        let (c, body) = (&self.c, &self.c.bodies[b]);
        let mass = self.forms[b].map_or(1.0, |f| f.mass);
        let springs = f64::from(body.springs.loss) * (f64::from(body.springs.stiffness.max(0.0)) * mass).sqrt() * m.held;
        let mut felt = 0.0;
        for (d, at) in c.dampers.iter().zip(&self.places[SOURCES + PICKUPS..]) {
            if at.body == Some(b) {
                let w = f64::from(d.width.clamp(0.0, 1.0));
                let a = f64::from(d.amount.clamp(0.0, 1.0));
                felt += PAD * a * a * ((1.0 - w) * at.at(b, m).powi(2) + w);
            }
        }
        let taken = self.forms[b].map_or(0.0, |f| f.takes(m.omega, self.modes[b].formed.sent(usize::from(m.i)), m.held));
        2.0 * f64::from(c.air.max(0.0)) + springs + felt + taken
    }

    /// The modes shared out: the tied ones into the frame, the others into the bank.
    fn build_modes(&mut self) {
        let c = self.c;
        self.bank.begin();
        self.frame.dt = self.dt;
        self.frame.top = self.top;
        self.frame.tuned = c.tuned.and_then(|b| Some((b, self.forms.get(b).copied().flatten()?.low)));
        for b in 0..BODIES {
            let tied = if c.is_tied(b) { self.modes[b].list.len().min(EACH) } else { 0 };
            let (k, loss) = (f64::from(c.bodies[b].springs.stiffness.max(0.0)), f64::from(c.bodies[b].stuff.loss.max(0.0)));
            self.frame.n[b] = tied;
            self.frame.springs[b] = k;
            self.frame.loss[b] = loss;
            self.rings[b].clear();
            for i in 0..self.modes[b].list.len() {
                let m = self.modes[b].list[i];
                let drag = self.drag(b, &m);
                let w = m.rings(k, 1.0);
                self.rings[b].push((w, loss * w + drag));
                if i < tied {
                    self.frame.modes[b * EACH + i] = m;
                    self.frame.drag[b * EACH + i] = drag;
                } else if c.tuned != Some(b) {
                    self.bank.add(self.from[b] + usize::from(m.seat), w * self.dt, 0.5 * (loss * w + drag) * self.dt);
                }
            }
        }
    }

    /// The joints as rows over the tied modes.
    fn build_rows(&mut self) {
        let c = self.c;
        self.frame.rows.clear();
        for j in 0..JOINTS {
            let joint = &c.joints[j];
            let Some((from, a)) = joint.from.body.and_then(|b| Some((b, self.forms.get(b).copied().flatten()?))) else { continue };
            match c.holds(j) {
                Hold::None => {}
                Hold::Spring => {
                    let mut row = [0.0; N];
                    self.pulled_at(&mut row, from, &a, (joint.from.x, joint.from.y), 1.0);
                    if let Some((to, b)) = joint.to.body.and_then(|b| Some((b, self.forms.get(b).copied().flatten()?))) {
                        self.pulled_at(&mut row, to, &b, (joint.to.x, joint.to.y), -1.0);
                    }
                    let k = f64::from(joint.stiffness.max(0.0));
                    self.tie(row, Tie::Spring { k, c: f64::from(joint.loss.max(0.0)) * (k * a.mass).sqrt() });
                }
                Hold::Stand => {
                    let Some((to, b)) = joint.to.body.and_then(|b| Some((b, self.forms.get(b).copied().flatten()?))) else { continue };
                    self.stand((from, &a), (to, &b), (f64::from(joint.to.x), f64::from(joint.to.y)));
                }
            }
        }
    }

    fn tie(&mut self, b: [f64; N], hold: Tie) {
        if self.frame.rows.len() < ROWS {
            self.frame.rows.push(Row::new(b, hold));
        }
    }

    /// Adds how far each tied mode of body `b` moves the place `at`, `sign` times.
    fn pulled_at(&self, row: &mut [f64; N], b: usize, f: &Form, at: (f32, f32), sign: f64) {
        let formed = &self.modes[b].formed;
        let shapes = |m: &Mode| match f.kind {
            Kind::Cymbal => f64::from(formed.at(usize::from(m.i), on_it(at.0, at.1), m.j == 1)),
            _ => shape_at(f.kind, m, (f64::from(at.0), f64::from(at.1))).0,
        };
        for i in 0..self.frame.n[b] {
            row[b * EACH + i] += sign * shapes(&self.frame.modes[b * EACH + i]) / f.mass.sqrt();
        }
    }

    /// Body `s` (a stick) standing on body `on` at `at`.
    fn stand(&mut self, (s, stick): (usize, &Form), (on, under): (usize, &Form), at: (f64, f64)) {
        let length = stick.spec.a;
        for way in 0..2usize {
            if way == 1 && under.kind != Kind::Plate {
                continue;
            }
            let (mut b, mut g) = ([0.0; N], Box::new([0.0; N]));
            for i in 0..self.frame.n[on] {
                let (_, slope) = shape_at(under.kind, &self.frame.modes[on * EACH + i], at);
                let side = if way == 0 { under.spec.a } else { under.spec.b };
                b[on * EACH + i] = slope[way] / (side * under.mass.sqrt());
            }
            for i in 0..self.frame.n[s] {
                let m = &self.frame.modes[s * EACH + i];
                if usize::from(m.j) == way {
                    g[s * EACH + i] = turning(usize::from(m.i), stick.mass, length);
                }
            }
            self.tie(b, Tie::Stand { g, j: stick.mass * length * length / 3.0 });
        }
    }

    /// The chain is hung as it is to be: where it rests, and how the modes move it there.
    fn hang(&mut self) {
        let was = std::mem::replace(&mut self.hung, self.hang);
        self.links.set(&self.hung, self.dt);
        if !self.chained() {
            self.links.rest();
            if !was.on {
                return;
            }
            (0..self.modes[0].list.len()).for_each(|i| {
                let lane = self.from[0] + usize::from(self.modes[0].list[i].seat);
                (0..RESTS).for_each(|r| self.bank.hang(lane, r, 0.0, 0.0));
            });
            return;
        }
        for (m, (w, _)) in self.modes[0].list.iter().zip(&self.rings[0]) {
            self.bank.deep(self.from[0] + usize::from(m.seat), deep(*w) as f32);
        }
        let loud = f64::from(self.hung.loud());
        for (r, at) in self.hung.rests(0).iter().enumerate() {
            self.read_place(RESTED + r, at, false);
            let at = &self.places[RESTED + r];
            let mut gives = 0.0;
            for (m, (w, _)) in self.modes[0].list.iter().zip(&self.rings[0]) {
                // (What moves the chain is moved by it as much: or what that costs could not be reckoned up.)
                let (by, deep) = (at.at(0, m) * f64::from(m.stands_for).sqrt() * bright(*w, loud), deep(*w));
                gives += 0.5 * deep * by * by;
                self.bank.hang(self.from[0] + usize::from(m.seat), r, (deep * by) as f32, by as f32);
            }
            self.links.gives[r] = gives as f32;
        }
    }

    /// Who pushes and who hears each mode, and how much, and the balance (see the module text).
    fn weigh(&mut self) {
        let c = self.c;
        for source in 0..SOURCES {
            self.weigh_source(source);
        }
        self.hang();
        let senses: [Sense; PICKUPS] = std::array::from_fn(|p| c.pickups[p].sense);
        self.bank.go_over(senses);
        self.frame.was = if senses == self.frame.sense { self.frame.hear } else { [[0.0; N]; PICKUPS] };
        self.frame.sense = senses;
        self.fade = 0.0;
        for (p, pickup) in c.pickups.iter().enumerate() {
            let on = &self.places[SOURCES + p];
            self.frame.hear[p] = [0.0; N];
            let reference = on.body.map_or(1.0, |b| self.reference(b, pickup.sense));
            self.frame.reference[p] = reference;
            for b in 0..BODIES {
                let kind = c.bodies[b].kind;
                // (A stick's modes all leave a pull with the same acceleration: its "air" is
                // scaled down to sit with the others, as tg-pop's.)
                let much = match (kind, pickup.sense) {
                    (Kind::Stick, Sense::Air) => 0.15 * STICK_HEARD,
                    (Kind::Stick, _) => STICK_HEARD,
                    _ => HEARD,
                } * 10f64.powf(f64::from(pickup.level) / 20.0);
                let tied = self.frame.n[b];
                for (i, (m, (w, _))) in self.modes[b].list.iter().zip(&self.rings[b]).enumerate() {
                    let heard = much * on.at(b, m);
                    if i < tied {
                        self.frame.hear[p][b * EACH + i] = heard;
                    } else if c.tuned != Some(b) {
                        let scale = match pickup.sense {
                            Sense::Position => reference / w.max(1.0),
                            Sense::Velocity => 1.0,
                            Sense::Air => -*w / reference,
                        };
                        self.bank.hear(self.from[b] + usize::from(m.seat), p, (heard * scale) as f32);
                    }
                }
            }
        }
        self.frame.heard();
        let power = c.transducer.at.body.map_or(0.0, |b| self.balance(b, |_| 1.0));
        self.shake = if power > 0.0 { SHAKEN_HEARD * (1.0 / power).sqrt() as f32 } else { 0.0 };
    }

    fn weigh_source(&mut self, source: usize) {
        self.frame.push[source] = [0.0; N];
        let at = &self.places[source];
        for b in 0..BODIES {
            let tied = self.frame.n[b];
            for (i, m) in self.modes[b].list.iter().enumerate() {
                let by = at.at(b, m) * f64::from(m.stands_for).sqrt();
                if i < tied {
                    self.frame.push[source][b * EACH + i] = by;
                } else if self.c.tuned != Some(b) {
                    self.bank.push(self.from[b] + usize::from(m.seat), source, by as f32);
                }
            }
        }
    }

    /// The power body `b`'s modes ring with when music shakes it, each mode's weighed by `by` its
    /// frequency.
    fn balance(&self, b: usize, by: impl Fn(f64) -> f64) -> f64 {
        let mut sum = 0.0;
        for (m, &(w, c)) in self.modes[b].list.iter().zip(&self.rings[b]) {
            sum += by(w) * self.music_of(w, c, f64::from(m.stands_for));
        }
        sum
    }

    /// The same of one mode that rings at `w`, loses `c` and stands for as `many`.
    fn music_of(&self, w: f64, c: f64, many: f64) -> f64 {
        let share = ((w / TAU - SWAY) / (2.0 * SWAY_EDGE) + 0.5).clamp(0.0, 1.0);
        if share > 0.0 { share * many * music(w, self.dt) / (2.0 * c.max(1e-3) * self.dt) } else { 0.0 }
    }

    /// The frequency (rad/s) by which places and accelerations are brought to a speed's loudness.
    fn reference(&self, b: usize, sense: Sense) -> f64 {
        let r = match sense {
            Sense::Velocity => 1.0,
            Sense::Position => (self.balance(b, |_| 1.0) / self.balance(b, |w| 1.0 / (w * w)).max(1e-300)).sqrt(),
            Sense::Air => (self.balance(b, |w| w * w) / self.balance(b, |_| 1.0).max(1e-300)).sqrt(),
        };
        if r.is_finite() { r.max(1.0) } else { 1.0 }
    }

    // Playing.

    /// The voice a strike takes: the one `same` picks if any, else one at rest, else the one
    /// struck longest ago.
    fn take(&mut self, same: impl Fn(&Voice) -> bool) -> usize {
        let v = &self.voices;
        let i = (0..VOICES)
            .find(|i| v[*i].active && same(&v[*i]))
            .or_else(|| (0..VOICES).find(|i| !v[*i].active))
            .unwrap_or_else(|| (0..VOICES).min_by_key(|i| v[*i].age).unwrap_or(0));
        self.count += 1;
        self.voices[i].age = self.count;
        i
    }

    /// The voice for `note` (none: the hand's), its body tuned to it. Where no body is tuned
    /// there is one contraption for all.
    fn voice_for(&mut self, note: Option<u8>, pulled: [f64; 2]) -> usize {
        let tuned = self.frame.tuned.is_some();
        let i = if tuned { self.take(|v| v.note == note) } else { 0 };
        let grabbed = if self.hushed && self.round() { GRABBED } else { 0.0 };
        let v = &mut self.voices[i];
        let fresh = !v.active || v.note != note || v.damp != grabbed;
        v.note = note.filter(|_| tuned);
        v.held = v.note.is_some();
        // (A cymbal that is held stays held, whatever strikes it.)
        v.damp = grabbed;
        v.hz = v.note.map(|n| 440.0 * 2f64.powf((f64::from(n) - 69.0) / 12.0));
        if fresh || v.pulled != pulled {
            v.pulled = pulled;
            v.retune(&self.frame, self.semitones);
        }
        v.active = !self.frame.is_empty();
        i
    }

    /// A note: the exciters it is for, at `velocity` (1 … 127). Which those are.
    pub fn note_on(&mut self, note: u8, velocity: u8) -> [bool; EXCITERS] {
        self.build_now();
        let c = self.c;
        if c.notes == Notes::Place && self.placed(note, velocity) {
            return [false; EXCITERS];
        }
        let on = |e: usize| c.exciters[e].way != Way::None && c.there(&c.exciters[e].at);
        let one = |e: usize| if on(e) { [e == 0, e == 1] } else { [on(0), on(1)] };
        let strikes = match c.notes {
            Notes::Both => [on(0), on(1)],
            Notes::First => [on(0), false],
            Notes::Split => one(usize::from(note >= SPLIT)),
            Notes::Turns => {
                self.turn = 1 - self.turn.min(1);
                one(1 - self.turn)
            }
            Notes::Place => [0, 1].map(|e| on(usize::from(e)) && note == EXCITER_NOTE + e),
        };
        self.exciters(strikes, Some(note), velocity);
        strikes
    }

    /// Notes set off the exciters `strikes` says: told in the reading.
    pub fn see(&mut self, strikes: [bool; EXCITERS], velocity: u8) {
        for ((count, hard), _) in self.seen.exciters.iter_mut().zip(strikes).filter(|(_, on)| *on) {
            *count = count.wrapping_add(1);
            *hard = f32::from(velocity.min(127)) / 127.0;
        }
    }

    /// Struck at the place `note` has, as the hand knocks there; false for a note that has none.
    fn placed(&mut self, note: u8, velocity: u8) -> bool {
        let Some([x, y]) = place_of(note) else { return false };
        let c = &self.c;
        let (body, tip) = (c.exciters[0].at.body.or_else(|| c.bodies.iter().position(|b| b.kind != Kind::None)), c.exciters[0].tip);
        let (at, strength) = (Spot { body, x, y }, f32::from(velocity.min(127)) / 127.0);
        self.by_hand(Way::Strike, at, tip, strength);
        self.see_at(at, strength);
        true
    }

    /// Struck at `at` by something else than the pointer itself: told in the reading.
    pub fn see_at(&mut self, at: Spot, strength: f32) {
        self.seen.struck[self.seen.places as usize % SEEN] = (at, strength);
        self.seen.places = self.seen.places.wrapping_add(1);
    }

    /// A kept knock: struck at the place its note has or, by an exciter's own note, that exciter set
    /// off, whatever the notes do otherwise.
    pub fn knocked(&mut self, note: u8, velocity: u8) {
        self.build_now();
        if !self.placed(note, velocity) {
            let e = usize::from(note.saturating_sub(EXCITER_NOTE));
            self.trigger(e, velocity);
            self.see([e == 0, e == 1], velocity);
        }
    }

    /// Exciter `e` set off by hand, as a note of `velocity` (1 … 127) would.
    pub fn trigger(&mut self, e: usize, velocity: u8) {
        self.build_now();
        if self.c.exciters.get(e).is_some_and(|x| x.way != Way::None && self.c.there(&x.at)) {
            self.exciters([e == 0, e == 1], None, velocity);
            self.hushed &= self.round();
        }
    }

    /// The exciters `strikes` says, by `note` (none: the hand's).
    fn exciters(&mut self, strikes: [bool; EXCITERS], note: Option<u8>, velocity: u8) {
        let c = self.c;
        if strikes == [false; EXCITERS] {
            return;
        }
        // The way the tuned body is pulled (it decides which of a stick's two pitches is meant).
        let pull = c.exciters.iter().zip(strikes).find(|(e, on)| *on && e.way == Way::Pluck && e.at.body == c.tuned);
        let lean = pull.map_or(0.0, |(e, _)| (f64::from(e.at.y) - 0.5) * std::f64::consts::PI);
        let voice = self.voice_for(note, [lean.cos(), lean.sin()]);
        let velocity = f64::from(velocity.clamp(1, 127)) / 127.0;
        for (e, _) in strikes.iter().enumerate().filter(|(_, on)| **on) {
            let exciter = c.exciters[e];
            let curve = if exciter.way == Way::Pluck { 0.8 } else { 1.1 };
            let strength = velocity.powf(curve);
            self.hit(Hit { source: FIRST + e, exciter, strength, voice, wait: 0 });
            self.bounces[e] = (exciter.way == Way::Strike).then(|| Bounce::off(strength, exciter.tip, voice, self.voices[voice].note));
        }
    }

    /// A note let go: where the notes tune a body, a hand on it.
    pub fn note_off(&mut self, note: u8) {
        let let_go = LET_GO * f64::from(self.c.release) * f64::from(self.c.release);
        for v in self.voices.iter_mut().filter(|v| v.active && v.held && v.note == Some(note)) {
            v.held = false;
            if let_go > 0.0 {
                v.damp = let_go;
                v.retune(&self.frame, self.semitones);
            }
        }
    }

    pub fn all_off(&mut self) {
        self.bounces = [None; STICKS];
        for i in 0..VOICES {
            if let Some(note) = self.voices[i].note.filter(|_| self.voices[i].held) {
                self.note_off(note);
            }
        }
    }

    /// The notes' pitch, moved by the wheel or a slide.
    pub fn bend(&mut self, semitones: f32) {
        self.semitones = f64::from(semitones);
        for v in self.voices.iter_mut().filter(|v| v.active && v.hz.is_some()) {
            v.retune(&self.frame, self.semitones);
        }
    }

    /// The hand strikes (or pulls) `at`, `strength` 0 … 1, with `tip`.
    pub fn by_hand(&mut self, way: Way, at: Spot, tip: usize, strength: f32) {
        self.build_now();
        if !self.c.there(&at) {
            return;
        }
        self.read_place(HAND, &at, false);
        self.weigh_source(HAND);
        let lean = (f64::from(at.y) - 0.5) * std::f64::consts::PI;
        let voice = self.voice_for(None, [lean.cos(), lean.sin()]);
        // (A cymbal is played with the first exciter's own stick.)
        let weight = if self.round() { self.c.exciters[0].weight } else { 0.5 };
        let exciter = Exciter { way, at, tip, weight, force: 1.0, rebound: 0.0 };
        let strength = f64::from(strength.clamp(0.0, 1.0));
        self.hit(Hit { source: HAND, exciter, strength, voice, wait: 0 });
        self.stick = exciter;
        self.bounces[EXCITERS] = (way == Way::Strike).then(|| Bounce::off(strength, tip, voice, self.voices[voice].note));
        self.hushed &= self.round();
    }

    /// Whether it is a cymbal, which a hand holds by its rim: for as long as it does, softer than it stops a stick.
    fn round(&self) -> bool {
        self.c.bodies[0].kind == Kind::Cymbal
    }

    /// A hand laid on the contraption (or taken off).
    pub fn hush(&mut self, on: bool) {
        self.hushed = on;
        let round = self.round();
        // (A cymbal let go rings on with what is left of it, its notes too.)
        for v in self.voices.iter_mut().filter(|v| v.active && if round { on || v.damp == GRABBED } else { on && v.note.is_none() }) {
            v.damp = if !round {
                HAND_ON
            } else if on {
                GRABBED
            } else {
                0.0
            };
            v.retune(&self.frame, self.semitones);
        }
    }

    fn hit(&mut self, h: Hit) {
        let strength = h.strength * f64::from(h.exciter.force.clamp(0.0, 1.0));
        if strength <= 0.0 {
            return;
        }
        self.swayed(&h.exciter, h.strength as f32);
        match h.exciter.way {
            Way::None => {}
            Way::Pluck => self.pluck(&h, strength),
            Way::Strike => {
                let tip = TIPS.get(h.exciter.tip).unwrap_or(&TIPS[0]);
                let weight = f64::from(h.exciter.weight.clamp(LIGHTEST, 1.0)) - 0.5;
                let contact = contact(h.exciter.tip, h.exciter.weight, h.strength);
                let len = (contact / self.dt).round().clamp(2.0, 16_384.0) as u32;
                let scale = strength * STRIKE * 2.5f64.powf(weight) * self.even(&h, len);
                // It bounces off the sheet it has set moving and lands once or twice more.
                let dt = self.dt;
                let gap = |n: f64| (contact * 7.0 * n / dt) as u32 + len;
                self.pulse(Pulse { source: h.source, voice: h.voice, wait: h.wait, done: 0, len, scale });
                for (wait, share) in [(gap(1.0), tip.chatter), (gap(1.8), tip.chatter * tip.chatter)] {
                    if share > 0.01 {
                        self.pulse(Pulse { source: h.source, voice: h.voice, wait: h.wait + wait, done: 0, len, scale: scale * share });
                    }
                }
            }
        }
    }

    /// The exciters that bounce go on for the next `n` samples: each that lands strikes where it is now, at its sample.
    fn bounce(&mut self, n: usize) {
        let span = n as f64 * self.dt;
        for e in 0..STICKS {
            let exciter = self.c.exciters.get(e).copied().unwrap_or(self.stick);
            let Some(mut b) = self.bounces[e].take() else { continue };
            // (Another note has taken the voice it bounced on, or there is nothing left to land on.)
            let (note, active, pulled) = (self.voices[b.voice].note, self.voices[b.voice].active, self.voices[b.voice].pulled);
            if note != b.note || note.is_some() && !active || exciter.way != Way::Strike || !self.c.there(&exciter.at) {
                continue;
            }
            let down = f64::from(self.rebound.get(e).copied().unwrap_or(self.rebound[0]));
            let mut at = 0.0;
            let goes_on = loop {
                let Some(land) = b.fly(span - at, down, f64::from(exciter.weight), exciter.tip) else { break b.flies(down) };
                at += land.after;
                let voice = if active { b.voice } else { self.voice_for(None, pulled) };
                self.hit(Hit { source: FIRST + e, exciter, strength: land.strength, voice, wait: (at / self.dt) as u32 });
                if let Some(landed) = self.landed.get_mut(e) {
                    *landed = landed.max(land.strength as f32);
                } else {
                    self.see_at(exciter.at, land.strength as f32);
                }
            };
            self.bounces[e] = goes_on.then_some(b);
        }
    }

    /// Whether an exciter is on its way back down.
    pub fn bounces(&self) -> bool {
        self.bounces.iter().any(Option::is_some)
    }

    /// How hard each exciter has landed again since this was last asked (0: it has not).
    pub fn landed(&mut self) -> [f32; EXCITERS] {
        std::mem::take(&mut self.landed)
    }

    /// What `exciter` does at `strength` (0 … 1) is seen to move its body. (As the picture has
    /// it: a strike is seen whatever its force, a pull by its force.)
    fn swayed(&mut self, exciter: &Exciter, strength: f32) {
        let (Some(b), at, force) = (exciter.at.body, [exciter.at.x, exciter.at.y], exciter.force.clamp(0.0, 1.0)) else { return };
        match exciter.way {
            Way::None => {}
            Way::Pluck => self.sway.twang(b, at, strength * force),
            Way::Strike => self.sway.knock(b, at, strength * (0.4 + 0.6 * force)),
        }
    }

    /// Notes set off the exciters `strikes` says on this contraption's copy in tune: this one is
    /// seen to move as if they had struck it.
    pub fn sway_by(&mut self, strikes: [bool; EXCITERS], velocity: u8) {
        self.build_now();
        let c = self.c;
        for (exciter, _) in c.exciters.iter().zip(strikes).filter(|(x, on)| *on && c.there(&x.at)) {
            self.swayed(exciter, f32::from(velocity.clamp(1, 127)) / 127.0);
        }
    }

    fn pulse(&mut self, p: Pulse) {
        let left = |p: &Pulse| if p.done >= p.len { 0 } else { p.len - p.done + p.wait };
        if let Some(slot) = self.pulses.iter_mut().min_by_key(|p| left(p)) {
            *slot = p;
        }
    }

    /// The scale by which a push of `len` samples at `h`'s place gives the body one [`ENERGY`]: a cymbal half
    /// the way to that, as a stick finds it stiff in one place, its bell above all, and yielding in another.
    fn even(&self, h: &Hit, len: u32) -> f64 {
        let Some(b) = h.exciter.at.body else { return 0.0 };
        let at = &self.places[h.source];
        let usual = self.forms[b].map_or(1.0, |f| 1.0 / f.mass);
        let (mut given, mut about) = (0.0, 0.0);
        for (i, (m, (w, _))) in self.modes[b].list.iter().zip(&self.rings[b]).enumerate() {
            let u = at.at(b, m);
            // (Where a note tunes the body, as that note has it: every note is struck as hard.)
            let w = if self.c.tuned == Some(b) { self.voices[h.voice].stiffness(b * EACH + i.min(EACH - 1)).sqrt() } else { *w };
            let much = f64::from(m.stands_for) * pulse_share(w * self.dt * f64::from(len) / TAU);
            given += u * u * much;
            about += usual * much;
        }
        if self.c.bodies[b].kind == Kind::Cymbal {
            given = (given * about).sqrt();
        }
        if given > 0.0 { (2.0 * ENERGY / given).sqrt() } else { 0.0 }
    }

    /// The body pulled aside at `h`'s place and let go: its bent shape at rest under the pull.
    fn pluck(&mut self, h: &Hit, strength: f64) {
        let Some(b) = h.exciter.at.body else { return };
        let (at, tied) = (&self.places[h.source], self.frame.n[b]);
        let free = self.c.tuned != Some(b);
        // How far each mode gives (a sway takes no part: it would take all of the pull).
        let gives = |i: usize, m: &Mode| -> (f64, f64) {
            let own = self.rings[b][i].0;
            if own < TAU * SWAY {
                return (0.0, 0.0);
            }
            let stiff = if i < tied { self.voices[h.voice].stiffness(b * EACH + i) } else { own * own };
            if stiff > 0.0 { (at.at(b, m) * f64::from(m.stands_for).sqrt() / stiff, stiff) } else { (0.0, 0.0) }
        };
        let list = &self.modes[b].list;
        let used = if free { list.len() } else { tied };
        let stored: f64 = list.iter().enumerate().take(used).map(|(i, m)| gives(i, m)).map(|(x, stiff)| stiff * x * x).sum();
        if stored <= 0.0 {
            return;
        }
        let scale = strength * (2.0 * ENERGY / stored).sqrt();
        let mut x = [0.0; EACH];
        for i in 0..used {
            let (give, stiff) = gives(i, &list[i]);
            if i < tied {
                x[i] = scale * give;
            } else {
                self.bank.pull(self.from[b] + usize::from(list[i].seat), (scale * give * stiff.sqrt()) as f32);
            }
        }
        if tied > 0 {
            self.voices[h.voice].let_go(&self.frame, b, &x, free);
        }
    }

    // Sounding.

    fn build_now(&mut self) {
        if self.want != self.c {
            self.build(false);
        }
    }

    /// The next `n` samples (at most [`CHUNK`]): `input` shakes the transducer's body; what each
    /// pickup hears is written to `out`.
    pub fn run(&mut self, n: usize, input: Option<&[f32; CHUNK]>, out: &mut [[f32; CHUNK]; PICKUPS]) {
        let n = n.min(CHUNK);
        *out = [[0.0; CHUNK]; PICKUPS];
        self.in_air = [[0.0; CHUNK]; EARS];
        if (self.want != self.c || self.forming()) && self.since >= SETTLE {
            self.build(false);
        }
        if self.hang != self.hung && self.since >= SETTLE {
            self.since = 0;
            self.hang();
            self.bank.go_on();
        }
        self.since = self.since.saturating_add(n);
        self.listened = self.listened.saturating_add(n);
        // (Another head is another loudness.)
        if self.listened >= SETTLE && (self.ears.busy() || self.ears.on() && self.struck != self.shortest()) {
            self.listened = 0;
            self.hear_more(false);
            self.bank.go_on();
        }
        self.bounce(n);
        let mut signal = [[0.0f32; CHUNK]; SOURCES];
        let shaken = self.shaken(n, input, &mut signal[SHAKEN]);
        let t = self.c.transducer.at;
        self.sway.run(n, t.body.filter(|_| self.seen.shake > 0.0).map(|b| (b, [t.x, t.y], self.seen.shake)));
        let moved = std::mem::replace(&mut self.moved, [0.0; CHUNK]);
        if !shaken && self.at_rest() && moved.iter().all(|v| v.abs() < 1e-5) {
            self.arrive();
            self.links.rest();
            self.seen.chain = [0.0; RESTS];
            return;
        }
        // Each voice's strikes, and all of them together for the free modes.
        let mut struck = [[[0.0f32; CHUNK]; SOURCES]; VOICES];
        let mut on = [shaken, false, false, false];
        for p in self.pulses.iter_mut().filter(|p| p.done < p.len) {
            on[p.source.min(SOURCES - 1)] = true;
            Self::push(p, n, &mut struck[p.voice.min(VOICES - 1)][p.source.min(SOURCES - 1)]);
        }
        for voice in &struck {
            for (all, one) in signal.iter_mut().zip(voice).skip(FIRST) {
                all.iter_mut().zip(one).for_each(|(a, v)| *a += v);
            }
        }
        let by = 1.0 / FADE as f32;
        let (chained, listens) = (self.chained(), self.ears.on());
        let blows = if chained { self.links.blows(n) } else { [[0.0; CHUNK]; RESTS] };
        let pushes = Pushes { signal: &signal, on, blows: blows.iter().flatten().any(|b| *b != 0.0).then_some(&blows) };
        if chained {
            let mut metal = [[0.0; CHUNK]; RESTS];
            self.bank.run_hung(n, &pushes, out, &mut self.in_air, &mut metal);
            self.frame.nearer();
            let (c, seconds) = (self.hung, self.dt as f32 * n as f32);
            // (What moves it from elsewhere gives its share too.)
            let more = moved.iter().map(|v| v * v).sum::<f32>() / n.max(1) as f32 * self.forms[0].map_or(0.0, |f| f.mass as f32);
            let left = self.links.take(&c, self.bank.lows() + more, seconds);
            self.bank.hush(left);
            self.links.spent(n, &blows, &metal);
            metal.iter_mut().for_each(|at| at.iter_mut().zip(&moved).for_each(|(v, more)| *v += more));
            self.links.go(&c, n, &metal, self.dt as f32);
            self.seen.chain = self.links.seen();
        } else if listens {
            self.bank.run_heard(n, &pushes, out, &mut self.in_air);
            self.frame.nearer();
        } else {
            self.bank.run(n, &pushes, out);
        }
        if shaken && !self.frame.is_empty() && self.voices.iter().all(|v| !v.active) {
            // Nothing sounds yet: the contraption as it is takes the sound.
            self.voice_for(None, [1.0, 0.0]);
        }
        for (v, struck) in self.voices.iter_mut().zip(&struck).filter(|(v, _)| v.active) {
            for i in 0..n {
                let push: [f64; SOURCES] = std::array::from_fn(|s| f64::from(if s == SHAKEN { signal[s][i] } else { struck[s][i] }));
                let now = f64::from((self.fade + by * i as f32).min(1.0));
                let heard = v.tick(&self.frame, &push, now);
                out.iter_mut().zip(heard).for_each(|(o, h)| o[i] += h as f32);
                if listens {
                    self.in_air.iter_mut().zip(v.in_air(&self.frame)).for_each(|(o, h)| o[i] += h as f32);
                }
            }
        }
        self.fade = (self.fade + by * n as f32).min(1.0);
        if self.hushed {
            self.bank.hush((-if self.round() { GRABBED } else { HAND_ON } * self.dt * n as f64).exp() as f32);
        }
    }

    /// The transducer's push: the sound through its filters, at its level. Whether there is any.
    fn shaken(&mut self, n: usize, input: Option<&[f32; CHUNK]>, out: &mut [f32; CHUNK]) -> bool {
        let Some(input) = input else { return false };
        let mut loud = 0.0f32;
        // (What is left of the fade, evenly.)
        let mut left = ((1.0 - self.fade) * FADE as f32).round() as usize;
        for (o, x) in out.iter_mut().zip(input).take(n) {
            self.shaking = if left > 1 { self.shaking + (self.shake - self.shaking) / left as f32 } else { self.shake };
            left = left.saturating_sub(1);
            *o = self.high.process_sample(self.low.process_sample(*x)) * self.level.next() * self.shaking;
            loud = loud.max(o.abs());
        }
        let falls = (-self.dt * n as f64 / SHAKE_FALLS).exp() as f32;
        // (Its level, not what a sample of it is worth to this contraption.)
        let shake = (loud / self.shake.max(1e-12)).min(4.0).max(self.seen.shake * falls);
        self.seen.shake = if shake > 1.0e-4 { shake } else { 0.0 };
        loud > QUIET
    }

    /// A strike's push over the next `n` samples (a raised cosine whose samples add up to one).
    fn push(p: &mut Pulse, n: usize, out: &mut [f32; CHUNK]) {
        for o in out.iter_mut().take(n) {
            if p.wait > 0 {
                p.wait -= 1;
                continue;
            }
            if p.done >= p.len {
                break;
            }
            let phase = (f64::from(p.done) + 0.5) / f64::from(p.len);
            *o += (p.scale * (1.0 - (TAU * phase).cos()) / f64::from(p.len)) as f32;
            p.done += 1;
        }
    }

    #[cfg(test)]
    pub(super) fn energy(&self) -> f64 {
        self.bank.energy() + self.voices.iter().filter(|v| v.active).map(|v| v.energy(&self.frame)).sum::<f64>()
    }
}

/// How much mode `m` of a body of `kind` moves the place `(x, y)`, and its slopes there along the
/// body's two sides (per share of the side).
fn shape_at(kind: Kind, m: &Mode, (x, y): (f64, f64)) -> (f64, [f64; 2]) {
    let (i, j) = (usize::from(m.i), usize::from(m.j));
    match kind {
        Kind::Plate if i < model::SIDE && j < model::SIDE => {
            let ((a, da), (b, db)) = (model::side_shape(i, x), model::side_shape(j, y));
            (a * b, [da * b, a * db])
        }
        Kind::Plate => {
            let step = 1e-4;
            let slope = |k: usize, at: f64| (super::bodies::side(k, at + step) - super::bodies::side(k, at - step)) / (2.0 * step);
            let (a, b) = (super::bodies::side(i, x), super::bodies::side(j, y));
            (a * b, [slope(i, x) * b, a * slope(j, y)])
        }
        // (Asked only for what stands on it, and nothing does.)
        Kind::Cymbal => (0.0, [0.0; 2]),
        Kind::Bar => {
            if i < model::SIDE {
                let (a, da) = model::side_shape(i, x);
                (a, [da, 0.0])
            } else {
                let step = 1e-4;
                let slope = (super::bodies::side(i, x + step) - super::bodies::side(i, x - step)) / (2.0 * step);
                (super::bodies::side(i, x), [slope, 0.0])
            }
        }
        Kind::Stick => {
            let lean = (y.clamp(0.0, 1.0) - 0.5) * std::f64::consts::PI;
            let way = if j == 0 { lean.cos() } else { lean.sin() };
            (model::stick_shape(i, x) * way, [0.0; 2])
        }
        Kind::String => (2f64.sqrt() * ((i + 1) as f64 * std::f64::consts::PI * x.clamp(0.0, 1.0)).sin(), [0.0; 2]),
        Kind::None => (0.0, [0.0; 2]),
    }
}
