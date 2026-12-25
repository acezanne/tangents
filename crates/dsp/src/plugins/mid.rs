//! tg-mid: a General MIDI instrument. The sounds of a SoundFont 2 bank (the host reads it once
//! and publishes it, [`bank::publish`]; every tg-mid plays the one copy), played through voices
//! of its own, with its own controls over them.
//!
//! **Sound.** `sound` chooses one of the 128 General MIDI programs (their GM names, in their 16
//! families) or one of the bank's drum kits (each key its drum, as the kit maps them). Changing
//! it changes what the next notes play; the notes sounding play on as they started, so nothing
//! clicks or hangs.
//!
//! **A note** starts every region of the sound that covers its key and velocity (a stereo
//! sample is two). Each plays its sample from the region's root, tuned and key-tracked as the
//! bank says, through the region's own low-pass, its modulation envelope and LFOs, under its
//! volume envelope (see `voice`). Velocity sets the level (`(v/127)^2`, as SoundFont players
//! do), as much as `velocity` (0 %: every note at full level) lets it; it still picks the
//! velocity layers. Pitch bend ±2 semitones; the mod wheel (CC 1) adds up to half a semitone of
//! vibrato; the sustain pedal (CC 64) holds let-go notes.
//!
//! **Its controls**, every one a parameter (automated, mapped, saved):
//! - the filter pad: `cutoff` across, `resonance` up. A low-pass on every voice after the
//!   bank's own filter (the subtractive synth's filter, so it sounds and automates alike).
//!   Fully open (and no resonance) it passes the sound exactly as the bank makes it.
//! - the space pad: `chorus` across, `reverb` up: how much of a chorus, and of a plate
//!   reverb, is added to the dry sound. At 0 neither runs: the output is the dry sound, exactly.
//! - the envelope: `attack`, `decay`, `sustain`, `release` (-100 … 100 %), each over the
//!   bank's own volume envelope of the sound: 0 leaves it as the bank made it; up adds time (at
//!   most [`voice::MOST`], on a square law) or raises the sustain to full; down shortens to
//!   nothing or lowers the sustain to silence.
//! - `octave` (±2) and `fine` (±50 cents), `velocity` (its sensitivity) and `level`.
//!
//! **Voices.** [`POLY`] at once (regions, not notes: a stereo note takes two). The next one
//! takes the place of the voice let go longest ago, else the oldest, which fades over a few ms;
//! [`SLOTS`] − [`POLY`] slots let the faders-out finish. A key struck again lets its old note
//! go; regions of one exclusive class cut each other (a closed hi-hat stops an open one).
//!
//! Without a bank every note is silent; nothing fails.

pub mod bank;
pub mod names;
pub mod tiny;
mod voice;

use crate::params::{Params, choice, lin, log, param_plumbing};
use crate::plugins::modulation::ModFx;
use crate::plugins::reverb::Reverb;
use crate::plugins::synth::{Event, EventKind, EventQueue, MAX_EVENTS};
use crate::util::{Smoother, frames_in, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit};
use bank::GmBank;
use names::{SOUND_COUNT, SOUNDS};
use std::sync::Arc;
use voice::{Ctx, Shape, Strike, Voice};
pub use voice::{MOST, shaped_sustain, shaped_time};

/// The plugin's id.
pub const MID_ID: &str = "tg-mid";
/// Voices sounding at once (faders-out not counted).
pub const POLY: usize = 64;
/// Voice slots, faders-out included.
pub const SLOTS: usize = 80;
/// A stolen voice's fade, and one cut by its exclusive class (s).
pub const STEAL_TAU_S: f32 = 0.002;
pub const CUT_TAU_S: f32 = 0.004;
/// The most the mod wheel's vibrato reaches (semitones).
pub const WHEEL_SEMIS: f32 = 0.5;
/// Pitch bend's reach (semitones each way).
pub const BEND_SEMIS: f32 = 2.0;
/// The octave choices.
pub static OCTAVES: [&str; 5] = ["-2", "-1", "0", "+1", "+2"];
/// The output's level before `level` (as SoundFont players leave headroom for many voices).
const OUT: f32 = 0.8;
/// The filter's top: this share of the sample rate (the cutoff's top end, "open").
const OPEN: f32 = 0.49;
/// Frames rendered at a time.
const CHUNK: usize = 256;

static MID_PARAMS: [ParamInfo; 13] = [
    choice("sound", "Sound", &SOUNDS, 0),
    log("cutoff", "Cutoff", 20.0, 20_000.0, 20_000.0, Unit::Hz),
    lin("resonance", "Resonance", 0.0, 100.0, 0.0, Unit::Percent),
    lin("chorus", "Chorus", 0.0, 100.0, 0.0, Unit::Percent),
    lin("reverb", "Reverb", 0.0, 100.0, 0.0, Unit::Percent),
    lin("attack", "Attack", -100.0, 100.0, 0.0, Unit::Percent),
    lin("decay", "Decay", -100.0, 100.0, 0.0, Unit::Percent),
    lin("sustain", "Sustain", -100.0, 100.0, 0.0, Unit::Percent),
    lin("release", "Release", -100.0, 100.0, 0.0, Unit::Percent),
    choice("octave", "Octave", &OCTAVES, 2),
    lin("fine", "Fine", -50.0, 50.0, 0.0, Unit::Cents),
    lin("velocity", "Velocity Sens", 0.0, 100.0, 100.0, Unit::Percent),
    lin("level", "Level", -48.0, 6.0, 0.0, Unit::Db),
];

const SOUND: usize = 0;
const CUTOFF: usize = 1;
const RES: usize = 2;
const CHORUS: usize = 3;
const REVERB: usize = 4;
const ENV: usize = 5;
const OCTAVE: usize = 9;
const FINE: usize = 10;
const VELOCITY: usize = 11;
const LEVEL: usize = 12;

pub static MID_INFO: PluginInfo = PluginInfo {
    id: MID_ID,
    name: "tg-mid",
    short_name: "mid",
    category: Category::Instrument,
    params: &MID_PARAMS,
    is_instrument: true,
    audiosuite: false,
};

/// The filter's frequency for cutoff travel `t` (0 … 1) at `sr`: the `cutoff` parameter's, 20 Hz
/// to 20 kHz on its log taper, kept under Nyquist. (At the top, with no resonance, the filter is
/// out of the way altogether.)
pub fn filter_hz(t: f32, sr: f32) -> f32 {
    (20.0 * 1000f32.powf(t.clamp(0.0, 1.0))).min(OPEN * sr)
}

/// A velocity's level at sensitivity `sens` (0 … 1): `(v/127)^(2·sens)`.
pub fn velocity_gain(vel: u8, sens: f32) -> f32 {
    (f32::from(vel.min(127)) / 127.0).powf(2.0 * sens.clamp(0.0, 1.0))
}

/// Where tg-mid's bank comes from: the published one, or one given (tests).
enum Source {
    Published,
    Given,
}

/// The General MIDI instrument.
pub struct Mid {
    p: Params,
    sr: f32,
    ch: usize,
    source: Source,
    bank: Option<Arc<GmBank>>,
    voices: Box<[Voice; SLOTS]>,
    events: EventQueue,
    counter: u64,
    sustain: bool,
    bend: f32,
    /// A canvas slide (tangents fork, semitones), on top of the bend.
    slide: f32,
    wheel: f32,
    cutoff: Smoother,
    /// The cutoff's travel played live (see `crate::LIVE_FILTER_CC`).
    live_cut: Option<f32>,
    res: Smoother,
    chorus_amt: Smoother,
    reverb_amt: Smoother,
    level: Smoother,
    chorus: ModFx,
    reverb: Reverb,
    /// The effects' buffers (two channels, [`CHUNK`] long each), and whether each has run since
    /// its last reset.
    fx_io: Vec<Vec<f32>>,
    rv_io: Vec<Vec<f32>>,
    fx_live: [bool; 2],
    /// Tests: no pad filter, no envelope controls, no effects (the bank's sound, bare).
    #[cfg(test)]
    bare: bool,
}

impl Default for Mid {
    fn default() -> Self {
        Self::new()
    }
}

impl Mid {
    /// A tg-mid playing the published bank.
    pub fn new() -> Mid {
        let mut chorus = ModFx::chorus();
        for (id, v) in [("rate", 0.7), ("depth", 45.0), ("delay", 12.0), ("feedback", 0.0), ("mix", 100.0), ("spread", 100.0)] {
            chorus.set_param(id, v);
        }
        let mut reverb = Reverb::plate();
        for (id, v) in
            [("mix", 100.0), ("pre_delay", 12.0), ("decay", 2.2), ("size", 55.0), ("damping", 9_000.0), ("diffusion", 80.0), ("low_cut", 120.0)]
        {
            reverb.set_param(id, v);
        }
        let mut m = Mid {
            p: Params::new(&MID_PARAMS),
            sr: 48_000.0,
            ch: 2,
            source: Source::Published,
            bank: None,
            voices: Box::new([Voice::off(); SLOTS]),
            events: EventQueue::new(),
            counter: 0,
            sustain: false,
            bend: 0.0,
            slide: 0.0,
            wheel: 0.0,
            cutoff: Smoother::new(1.0),
            live_cut: None,
            res: Smoother::new(0.0),
            chorus_amt: Smoother::new(0.0),
            reverb_amt: Smoother::new(0.0),
            level: Smoother::new(1.0),
            chorus,
            reverb,
            fx_io: vec![vec![0.0; CHUNK]; 2],
            rv_io: vec![vec![0.0; CHUNK]; 2],
            fx_live: [false; 2],
            #[cfg(test)]
            bare: false,
        };
        m.prepare(48_000.0, CHUNK, 2);
        m
    }

    /// A tg-mid playing `bank` whatever is published (none: silent).
    pub fn with_bank(bank: Option<Arc<GmBank>>) -> Mid {
        let mut m = Mid::new();
        m.source = Source::Given;
        m.bank = bank;
        m
    }

    /// Voices sounding now (faders-out counted).
    pub fn voices_on(&self) -> usize {
        self.voices.iter().filter(|v| v.on).count()
    }

    /// Voices sounding now, faders-out not counted.
    pub fn voices_counted(&self) -> usize {
        self.voices.iter().filter(|v| v.counted()).count()
    }

    /// The bank it plays (its address: two tg-mids playing one bank say the same).
    pub fn bank_address(&self) -> Option<usize> {
        self.bank.as_ref().map(|b| Arc::as_ptr(b) as usize)
    }

    /// The cutoff goes to what is played live, else to the parameter.
    fn aim_cutoff(&mut self) {
        let own = MID_PARAMS[CUTOFF].to_normalized(self.p.v(CUTOFF));
        self.cutoff.set(self.live_cut.unwrap_or(own));
    }

    fn update(&mut self) {
        self.aim_cutoff();
        self.res.set(self.p.v(RES) / 100.0);
        self.chorus_amt.set(self.p.v(CHORUS) / 100.0);
        self.reverb_amt.set(self.p.v(REVERB) / 100.0);
        self.level.set(crate::db_to_gain(self.p.v(LEVEL)));
    }

    /// The envelope controls' amounts (-1 … 1).
    fn shape(&self) -> Shape {
        #[cfg(test)]
        if self.bare {
            return Shape::default();
        }
        Shape([0, 1, 2, 3].map(|i| self.p.v(ENV + i) / 100.0))
    }

    /// The tune (semitones): the octave and the fine.
    fn tune(&self) -> f32 {
        (self.p.choice(OCTAVE) as f32 - 2.0) * 12.0 + self.p.v(FINE) / 100.0
    }

    fn region_of(&self, v: &Voice) -> Option<bank::Region> {
        self.bank.as_deref().and_then(|b| b.regions_of(usize::from(v.sound)).get(usize::from(v.k)).copied())
    }

    /// Lets voice `i` go: its release (or its fade, for `cut`).
    fn let_go(&mut self, i: usize, cut: Option<f32>) {
        self.counter += 1;
        let counter = self.counter;
        let release = self.shape().0[3];
        let (sr, r) = (self.sr, self.voices.get(i).and_then(|v| self.region_of(v)));
        if let Some(v) = self.voices.get_mut(i) {
            match cut {
                Some(tau) => v.cut(tau, sr),
                None => v.release(r.as_ref(), release, sr),
            }
            if v.let_go == 0 {
                v.let_go = counter;
            }
        }
    }

    /// A slot for a new voice: a free one, after making room among the [`POLY`] (stealing the
    /// voice let go longest ago, else the oldest); with every slot busy, the quietest.
    fn slot(&mut self) -> usize {
        if self.voices_counted() >= POLY {
            let victim = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| v.counted())
                .min_by_key(|(_, v)| if v.let_go > 0 { (0, v.let_go) } else { (1, v.age) })
                .map(|(i, _)| i);
            if let Some(i) = victim {
                self.let_go(i, Some(STEAL_TAU_S));
                if let Some(v) = self.voices.get_mut(i) {
                    v.stolen = true;
                }
            }
        }
        if let Some(i) = self.voices.iter().position(|v| !v.on) {
            return i;
        }
        self.voices.iter().enumerate().min_by(|a, b| a.1.level().partial_cmp(&b.1.level()).unwrap_or(std::cmp::Ordering::Equal)).map_or(0, |(i, _)| i)
    }

    fn start_note(&mut self, note: u8, vel: u8) {
        if vel == 0 {
            self.stop_note(note);
            return;
        }
        // The key's old note lets go.
        for i in 0..SLOTS {
            if self.voices.get(i).is_some_and(|v| v.on && v.note == note && !v.stolen && (v.held || v.sustained)) {
                self.let_go(i, None);
            }
        }
        let Some(bank) = self.bank.clone() else { return };
        let sound = self.p.choice(SOUND).min(SOUND_COUNT - 1);
        let regions = bank.regions_of(sound);
        // An exclusive class cuts what sounds of it.
        for r in regions.iter().filter(|r| r.exclusive != 0 && r.covers(note, vel)) {
            for i in 0..SLOTS {
                let same = self.voices.get(i).is_some_and(|v| v.on && usize::from(v.sound) == sound && v.exclusive == r.exclusive);
                if same {
                    self.let_go(i, Some(CUT_TAU_S));
                }
            }
        }
        let gain = velocity_gain(vel, self.p.v(VELOCITY) / 100.0);
        let shape = self.shape();
        let ctx = Ctx { sr: self.sr, bend: self.bend + self.slide, wheel: self.wheel, tune: self.tune(), pad: &[], open: true };
        for (k, r) in regions.iter().enumerate().filter(|(_, r)| r.covers(note, vel)) {
            let i = self.slot();
            self.counter += 1;
            let strike = Strike { note, vel, gain, age: self.counter };
            let at = (u16::try_from(sound).unwrap_or(0), u16::try_from(k).unwrap_or(0));
            if let Some(v) = self.voices.get_mut(i) {
                v.start(r, at, strike, shape, &ctx);
            }
        }
    }

    fn stop_note(&mut self, note: u8) {
        for i in 0..SLOTS {
            let Some(v) = self.voices.get_mut(i) else { continue };
            if !(v.on && v.held && v.note == note) {
                continue;
            }
            if self.sustain {
                v.held = false;
                v.sustained = true;
            } else {
                self.let_go(i, None);
            }
        }
    }

    fn set_sustain(&mut self, on: bool) {
        self.sustain = on;
        if !on {
            for i in 0..SLOTS {
                if self.voices.get(i).is_some_and(|v| v.on && v.sustained) {
                    self.let_go(i, None);
                }
            }
        }
    }

    fn apply(&mut self, kind: EventKind) {
        match kind {
            EventKind::On(n, v) | EventKind::OnVar(n, v, _) => self.start_note(n, v),
            EventKind::Off(n) => self.stop_note(n),
            EventKind::AllOff => {
                for i in 0..SLOTS {
                    if self.voices.get(i).is_some_and(|v| v.on && !v.stolen) {
                        self.let_go(i, None);
                    }
                }
            }
            EventKind::Sustain(on) => self.set_sustain(on),
            EventKind::Bend(r) => self.bend = 12.0 * r.max(1.0e-6).log2(),
            EventKind::Slide(semis) => self.slide = semis,
            EventKind::Elsewhere(..) => {}
            EventKind::ResetControllers => {
                self.set_sustain(false);
                self.bend = 0.0;
                self.live_cut = None;
                self.aim_cutoff();
                self.slide = 0.0;
                self.wheel = 0.0;
            }
        }
    }

    /// The new bank, when the published one changed (what sounds stops: its regions are gone).
    fn follow_bank(&mut self) {
        if !matches!(self.source, Source::Published) {
            return;
        }
        let Some(now) = bank::lookup() else { return };
        let same = match (&now, &self.bank) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.voices.iter_mut().for_each(|v| *v = Voice::off());
            self.bank = now;
        }
    }

    /// The pad's coefficients for the next `n` samples (the smoothed cutoff and resonance).
    fn pad_coefs(&mut self, pad: &mut [[f32; 4]]) {
        let sr = self.sr;
        for c in pad.iter_mut() {
            let t = self.cutoff.next();
            let r = self.res.next();
            let g = (std::f32::consts::PI * filter_hz(t, sr) / sr).tan();
            let k = 2.0 - 1.95 * r;
            let a1 = 1.0 / (1.0 + g * (g + k));
            let a2 = g * a1;
            let open = t >= 1.0 && r <= 0.0;
            #[cfg(test)]
            let open = open || self.bare;
            *c = [a1, a2, g * a2, if open { 1.0 } else { 0.0 }];
        }
    }

    /// The voices from `from` to `to` of the chunk into `l`, `r` (added).
    fn render_voices(&mut self, bank: &GmBank, pad: &[[f32; 4]], l: &mut [f32], r: &mut [f32]) {
        // The pad passes where every sample of the stretch is open; a stretch that opens or
        // closes inside renders sample by sample on its own flag.
        let tune = self.tune();
        let (sr, bend, wheel) = (self.sr, self.bend + self.slide, self.wheel);
        let mut s = 0;
        while s < pad.len() {
            let open = pad.get(s).is_some_and(|c| c[3] > 0.5);
            let run = pad.iter().skip(s).take_while(|c| (c[3] > 0.5) == open).count().max(1);
            let e = (s + run).min(pad.len());
            let coefs: &[[f32; 4]] = pad.get(s..e).unwrap_or(&[]);
            let mut three = [[0.0f32; 3]; CHUNK];
            for (d, c) in three.iter_mut().zip(coefs) {
                *d = [c[0], c[1], c[2]];
            }
            let ctx = Ctx { sr, bend, wheel, tune, pad: three.get(..e - s).unwrap_or(&[]), open };
            let (Some(ls), Some(rs)) = (l.get_mut(s..e), r.get_mut(s..e)) else { break };
            for v in self.voices.iter_mut().filter(|v| v.on) {
                v.render(bank, &ctx, ls, rs);
            }
            s = e;
        }
    }

    /// The chorus and the reverb on `l`, `r` (`n` samples), as much as their amounts add.
    fn effects(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        #[cfg(test)]
        if self.bare {
            return;
        }
        let live = |s: &Smoother| s.value() > 0.0 || s.settling();
        // The chorus, on the dry sound.
        if live(&self.chorus_amt) {
            self.fx_live[0] = true;
            for (c, src) in self.fx_io.iter_mut().zip([&*l, &*r]) {
                for (d, x) in c.iter_mut().zip(src.iter().take(n)) {
                    *d = *x;
                }
            }
            self.chorus.process(&mut self.fx_io, n);
            let (cl, cr) = (self.fx_io.first().map_or(&[][..], |v| &v[..]), self.fx_io.get(1).map_or(&[][..], |v| &v[..]));
            for (((x, y), a), b) in l.iter_mut().zip(r.iter_mut()).take(n).zip(cl).zip(cr) {
                let amt = self.chorus_amt.next();
                *x += amt * a;
                *y += amt * b;
            }
        } else if std::mem::take(&mut self.fx_live[0]) {
            self.chorus.reset();
        }
        // The reverb, on what the chorus left.
        if live(&self.reverb_amt) {
            self.fx_live[1] = true;
            for (c, src) in self.rv_io.iter_mut().zip([&*l, &*r]) {
                for (d, x) in c.iter_mut().zip(src.iter().take(n)) {
                    *d = *x;
                }
            }
            self.reverb.process(&mut self.rv_io, n);
            let (vl, vr) = (self.rv_io.first().map_or(&[][..], |v| &v[..]), self.rv_io.get(1).map_or(&[][..], |v| &v[..]));
            for (((x, y), a), b) in l.iter_mut().zip(r.iter_mut()).take(n).zip(vl).zip(vr) {
                let amt = self.reverb_amt.next();
                *x += amt * a;
                *y += amt * b;
            }
        } else if std::mem::take(&mut self.fx_live[1]) {
            self.reverb.reset();
        }
    }
}

impl Plugin for Mid {
    param_plumbing!(MID_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        for s in [&mut self.cutoff, &mut self.res, &mut self.chorus_amt, &mut self.reverb_amt, &mut self.level] {
            s.set_time(20.0, self.sr);
        }
        self.chorus.prepare(self.sr, CHUNK, 2);
        self.reverb.prepare(self.sr, CHUNK, 2);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        self.voices.iter_mut().for_each(|v| *v = Voice::off());
        self.events.clear();
        self.sustain = false;
        self.live_cut = None;
        self.aim_cutoff();
        self.bend = 0.0;
        self.slide = 0.0;
        self.wheel = 0.0;
        for s in [&mut self.cutoff, &mut self.res, &mut self.chorus_amt, &mut self.reverb_amt, &mut self.level] {
            s.snap();
        }
        self.chorus.reset();
        self.reverb.reset();
        self.fx_live = [false; 2];
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        self.follow_bank();
        let ch = self.ch.min(io.len());
        let frames = frames_in(io, frames, ch);
        let mut evs = [Event { offset: 0, kind: EventKind::AllOff }; MAX_EVENTS];
        let count = {
            let sorted = self.events.sorted();
            for (d, s) in evs.iter_mut().zip(sorted) {
                *d = *s;
            }
            sorted.len().min(MAX_EVENTS)
        };
        self.events.clear();
        let bank = self.bank.clone();
        let last = frames.saturating_sub(1);
        let at = |e: &Event| e.offset.min(last);
        let mut next = 0;
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(CHUNK);
            let mut pad = [[0.0f32; 4]; CHUNK];
            self.pad_coefs(&mut pad[..n]);
            let (mut l, mut r) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
            // Stretches between the events, each event applied at its sample.
            let mut s = 0;
            while s < n {
                while let Some(e) = evs.get(next).filter(|e| next < count && at(e) <= done + s) {
                    let kind = e.kind;
                    self.apply(kind);
                    next += 1;
                }
                let e = evs.get(next).filter(|_| next < count).map_or(n, |e| (at(e) - done).min(n)).max(s + 1);
                if let Some(b) = bank.as_deref() {
                    let (pl, ll, rl) = (&pad[s..e], &mut l[s..e], &mut r[s..e]);
                    self.render_voices(b, pl, ll, rl);
                }
                s = e;
            }
            self.effects(&mut l[..n], &mut r[..n], n);
            for i in 0..n {
                let g = OUT * self.level.next();
                let (x, y) = (l[i] * g, r[i] * g);
                if ch >= 2 {
                    for (c, v) in io.iter_mut().zip([x, y]) {
                        if let Some(o) = c.get_mut(done + i) {
                            *o = v;
                        }
                    }
                    for c in io.iter_mut().take(ch).skip(2) {
                        if let Some(o) = c.get_mut(done + i) {
                            *o = 0.5 * (x + y);
                        }
                    }
                } else if let Some(o) = io.first_mut().and_then(|c| c.get_mut(done + i)) {
                    *o = 0.5 * (x + y);
                }
            }
            done += n;
        }
        for e in evs.iter().take(count).skip(next) {
            self.apply(e.kind);
        }
    }

    fn tail_samples(&self) -> usize {
        let rel = (self.p.v(ENV + 3) / 100.0).max(0.0);
        let reverb = if self.p.v(REVERB) > 0.0 { 3.0 } else { 0.0 };
        ((3.0 + rel * rel * MOST[2] + reverb) * self.sr) as usize
    }

    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        self.events.push(offset, EventKind::On(note, velocity));
    }

    fn note_off(&mut self, offset: usize, note: u8) {
        self.events.push(offset, EventKind::Off(note));
    }

    fn slide(&mut self, offset: usize, semitones: f32) -> bool {
        let s = if semitones.is_finite() { semitones.clamp(-crate::SLIDE_SEMIS, crate::SLIDE_SEMIS) } else { 0.0 };
        self.events.push(offset, EventKind::Slide(s));
        true
    }

    fn midi(&mut self, offset: usize, msg: [u8; 3]) {
        let [status, d1, d2] = msg;
        let kind = match (status & 0xF0, d1) {
            (0xB0, 1) => {
                // The mod wheel: taken at once (it only deepens the vibrato).
                self.wheel = WHEEL_SEMIS * f32::from(d2.min(127)) / 127.0;
                return;
            }
            (0xB0, crate::LIVE_FILTER_CC) => {
                self.live_cut = crate::live_filter(d2);
                self.aim_cutoff();
                return;
            }
            (0xB0, 64) => EventKind::Sustain(d2 >= 64),
            (0xB0, 120 | 123) => EventKind::AllOff,
            (0xB0, 121) => EventKind::ResetControllers,
            (0xE0, _) => {
                let v = (i32::from(d2 & 0x7F) << 7 | i32::from(d1 & 0x7F)) - 8192;
                EventKind::Bend(2f32.powf(v as f32 / 8192.0 * BEND_SEMIS / 12.0))
            }
            _ => return,
        };
        self.events.push(offset, kind);
    }

    fn all_notes_off(&mut self) {
        self.events.push(0, EventKind::AllOff);
    }
}

#[cfg(test)]
mod tests;
