//! tg-piano: a sampled upright piano (a [`bank::PianoBank`] the host decodes and publishes),
//! then one tone filter and the dynamics on its summed output.
//!
//! **A note.** Its velocity goes through the dynamic range first: `range_lo + v/127 ×
//! (range_hi − range_lo)` (the heads may cross: the lower one is the floor). That velocity
//! sets the level, `(v/127)^1.8` ([`TOUCH_CURVE`]), and the layer: the soft samples below the
//! bank's split, the hard ones above, crossfaded (equal power) over [`XFADE`] velocities either
//! side of it. Each layer plays the zone that covers the key, repitched from the zone's root
//! (4-point Hermite interpolation; the sample's own rate is taken into account). A note rings
//! for its sample's length (the recordings decay; the last [`TAIL_FADE_S`] fade out, so a cut
//! sample never clicks) or until its note-off, then is let go over [`RELEASE_TAU_S`]
//! (exponential, to -60 dB). The sustain pedal (CC 64) holds let-go notes; pitch bend ±2 st.
//!
//! **Voices.** [`POLY`] notes at once. The next one takes the place of the note let go
//! longest ago, else the oldest, which fades over a few ms ([`STEAL_TAU_S`]); a key struck
//! again while it still rings damps its old string ([`DAMP_TAU_S`]). The faders-out have
//! [`SLOTS`] − [`POLY`] slots of their own, so nothing is cut while it fades.
//!
//! **Tone.** `cutoff` (log, 20 Hz … 20 kHz, open at the top, where the filter sits near
//! Nyquist) and `resonance`: the subtractive synth's state-variable low-pass, so the two sound
//! and automate alike.
//!
//! **Dynamics**, after the filter: `gate` (0 off; then the threshold from -72 up to -16 dBFS)
//! with a short hold, and `compress` (0 off … 100 %: the threshold from -8 down to -36 dBFS,
//! the ratio from 1:1 up to 10:1, a 6 dB knee) with automatic makeup: what the curve takes from
//! a strike at [`MAKEUP_REF_DB`] is given back, so turning it up changes the playing's
//! shape, not its level.
//!
//! **Autotouch** (`autotouch`, 0 … 200 %) is not played here: the host's note scheduling reads
//! it and changes the written notes' velocities and timing before they arrive (see
//! `soundcraft_mix::touch`). The plugin only keeps the value, so it automates like the rest.
//!
//! **HD** (`hd`, a toggle): a note struck while it is on plays the high-resolution bank (the
//! host publishes it as [`bank::HD`] when it is installed and loaded), else the standard one.
//! Each note keeps the bank it was struck on, so switching (or automating it) never clicks:
//! what rings rings on. Its samples are full length, the lowest ones with a loop that plays on
//! while the note sounds ([`bank::Zone::sustain_loop`]). Without the HD bank published, `hd`
//! plays the standard one.
//!
//! Without a bank (the samples missing) every note is silent; nothing fails.

pub mod bank;

use crate::params::{Params, lin, log, param_plumbing, toggle};
use crate::plugins::synth::{Event, EventKind, EventQueue, MAX_EVENTS, Svf};
use crate::util::{Smoother, flush, frames_in, sane_channels, sane_sr, time_coef};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit};
use bank::PianoBank;
use std::sync::Arc;

/// The plugin's id.
pub const PIANO_ID: &str = "tg-piano";
/// The parameter the host's scheduling reads (percent, 0 … 200).
pub const AUTOTOUCH: &str = "autotouch";
/// The high-resolution samples' switch.
pub const HD_PARAM: &str = "hd";
/// Notes sounding at once (faders-out not counted).
pub const POLY: usize = 48;
/// Voice slots, faders-out included.
pub const SLOTS: usize = 64;
/// A velocity's level: (v/127)^this.
pub const TOUCH_CURVE: f32 = 1.8;
/// Velocities either side of the split over which the layers crossfade.
pub const XFADE: f32 = 12.0;
/// A let-go note's time constant, s.
pub const RELEASE_TAU_S: f32 = 0.093;
/// A re-struck key's old string, s.
pub const DAMP_TAU_S: f32 = 0.017;
/// A stolen voice, s.
pub const STEAL_TAU_S: f32 = 0.002;
/// A sample's last stretch, faded out, s.
pub const TAIL_FADE_S: f32 = 0.03;
/// The gate's threshold span, dBFS (just past 0 … 100 %).
pub const GATE_DB: (f32, f32) = (-72.0, -16.0);
/// The compressor's threshold span (dBFS), top ratio and knee (dB).
pub const COMP_DB: (f32, f32) = (-8.0, -36.0);
pub const COMP_RATIO: f32 = 10.0;
pub const COMP_KNEE: f32 = 6.0;
/// The level whose reduction the makeup gives back, dBFS.
pub const MAKEUP_REF_DB: f32 = -12.0;
/// The most the makeup gives, dB.
pub const MAKEUP_MAX_DB: f32 = 24.0;
/// The filter's top: this share of the sample rate (the cutoff's top end, "open").
const OPEN: f32 = 0.49;
/// The output's level before the track's fader.
const LEVEL: f32 = 0.5;
/// A voice's attack ramp (samples): the first sample of a zone never clicks.
const ATTACK: f32 = 24.0;
/// A level a fading voice ends at.
const END: f32 = 1.0e-3;

static PIANO_PARAMS: [ParamInfo; 8] = [
    lin("range_lo", "Range Low", 0.0, 127.0, 0.0, Unit::None),
    lin("range_hi", "Range High", 0.0, 127.0, 127.0, Unit::None),
    lin(AUTOTOUCH, "Autotouch", 0.0, 200.0, 100.0, Unit::Percent),
    log("cutoff", "Cutoff", 20.0, 20_000.0, 20_000.0, Unit::Hz),
    lin("resonance", "Resonance", 0.0, 100.0, 0.0, Unit::Percent),
    lin("compress", "Compress", 0.0, 100.0, 0.0, Unit::Percent),
    lin("gate", "Gate", 0.0, 100.0, 0.0, Unit::Percent),
    toggle(HD_PARAM, "HD", false),
];

const LO: usize = 0;
const HI: usize = 1;
const CUTOFF: usize = 3;
const RES: usize = 4;
const COMP: usize = 5;
const GATE: usize = 6;
const HD: usize = 7;

pub static PIANO_INFO: PluginInfo = PluginInfo {
    id: PIANO_ID,
    name: "tg-piano",
    short_name: "piano",
    category: Category::Instrument,
    params: &PIANO_PARAMS,
    is_instrument: true,
    audiosuite: false,
};

/// A velocity (0 … 127, after the dynamic range) as a level: `(v/127)^`[`TOUCH_CURVE`].
pub fn touch_gain(v: f32) -> f32 {
    (v.clamp(0.0, 127.0) / 127.0).powf(TOUCH_CURVE)
}

/// Velocity `v` (1 … 127) through the dynamic range `lo … hi` (either order).
pub fn ranged(v: f32, lo: f32, hi: f32) -> f32 {
    let (a, b) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    a + v.clamp(0.0, 127.0) / 127.0 * (b - a)
}

/// The soft and the hard layer's shares (equal power) at velocity `v` around `split`.
pub fn layers(v: f32, split: f32) -> (f32, f32) {
    let w = ((v - (split - XFADE)) / (2.0 * XFADE)).clamp(0.0, 1.0);
    let a = w * std::f32::consts::FRAC_PI_2;
    (a.cos(), a.sin())
}

/// The gate's threshold (dBFS) at travel `x` (0 … 1; 0 is off, `None`).
pub fn gate_threshold(x: f32) -> Option<f32> {
    (x > 0.0).then(|| GATE_DB.0 + (GATE_DB.1 - GATE_DB.0) * x.min(1.0))
}

/// The compressor's threshold (dBFS) and ratio at travel `y` (0 … 1).
pub fn comp_curve(y: f32) -> (f32, f32) {
    let y = y.clamp(0.0, 1.0);
    (COMP_DB.0 + (COMP_DB.1 - COMP_DB.0) * y, 1.0 + (COMP_RATIO - 1.0) * y)
}

/// The automatic makeup (dB) at compression travel `y`: what the curve takes from a signal at
/// [`MAKEUP_REF_DB`] (a piano's usual strike), given back, at most [`MAKEUP_MAX_DB`].
pub fn makeup_db(y: f32) -> f32 {
    if y <= 0.0 {
        return 0.0;
    }
    let (thr, ratio) = comp_curve(y);
    crate::plugins::basics::reduction(MAKEUP_REF_DB, thr, ratio, COMP_KNEE).min(MAKEUP_MAX_DB)
}

/// The filter's frequency for cutoff travel `t` (0 … 1) at `sr`: 20 Hz up to near Nyquist.
fn filter_hz(t: f32, sr: f32) -> f32 {
    let top = OPEN * sr;
    20.0 * (top / 20.0).max(1.0).powf(t.clamp(0.0, 1.0))
}

/// 4-point Hermite interpolation of `d` at `pos` (0 outside).
#[inline]
fn hermite(d: &[f32], pos: f64) -> f32 {
    let i = pos.floor();
    let f = (pos - i) as f32;
    let i = i as i64;
    let at = |k: i64| if k < 0 { 0.0 } else { usize::try_from(k).ok().and_then(|k| d.get(k)).copied().unwrap_or(0.0) };
    let (xm1, x0, x1, x2) = (at(i - 1), at(i), at(i + 1), at(i + 2));
    let c1 = 0.5 * (x1 - xm1);
    let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
    ((c3 * f + c2) * f + c1) * f + x0
}

/// One layer of a voice: its zone, where it is and how fast it goes, its share.
#[derive(Debug, Clone, Copy, Default)]
struct Strike {
    zone: usize,
    pos: f64,
    step: f64,
    gain: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Fade {
    /// Held or ringing on its own.
    None,
    /// Let go (or damped, or stolen): its level falls by this each sample.
    By(f32),
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    on: bool,
    note: u8,
    strikes: [Strike; 2],
    env: f32,
    fade: Fade,
    ramp: f32,
    held: bool,
    sustained: bool,
    /// The bank it plays ([`bank::STANDARD`] or [`bank::HD`]).
    set: usize,
    /// Taken by a newer note: no longer counted among the [`POLY`].
    stolen: bool,
    age: u64,
    /// When it was let go (0: not yet).
    let_go: u64,
}

impl Voice {
    const fn off() -> Voice {
        Voice {
            on: false,
            note: 0,
            strikes: [Strike { zone: 0, pos: 0.0, step: 0.0, gain: 0.0 }; 2],
            env: 0.0,
            fade: Fade::None,
            ramp: 0.0,
            held: false,
            sustained: false,
            set: bank::STANDARD,
            stolen: false,
            age: 0,
            let_go: 0,
        }
    }

    fn counted(&self) -> bool {
        self.on && !self.stolen
    }
}

/// The gate, the compressor and its makeup, on a mono signal.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Dynamics {
    sr: f32,
    gate_thr: Option<f32>,
    gate_env: f32,
    gate_gain: f32,
    gate_hold: f32,
    comp_on: bool,
    thr: f32,
    ratio: f32,
    comp_env: f32,
    gr: f32,
    /// The makeup the curve asks for, and the one given now (gliding to it).
    made: f32,
    makeup: f32,
    coefs: [f32; 6],
}

impl Dynamics {
    pub(crate) fn new(sr: f32) -> Dynamics {
        let mut d = Dynamics {
            sr,
            gate_thr: None,
            gate_env: 0.0,
            gate_gain: 1.0,
            gate_hold: 0.0,
            comp_on: false,
            thr: 0.0,
            ratio: 1.0,
            comp_env: 0.0,
            gr: 0.0,
            made: 1.0,
            makeup: 1.0,
            coefs: [0.0; 6],
        };
        d.prepare(sr);
        d
    }

    fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        // Gate: its level's fall, opening, closing; the compressor's attack and release; the
        // loudness followers; the makeup's glide.
        self.coefs = [time_coef(50.0, sr), time_coef(1.0, sr), time_coef(40.0, sr), time_coef(3.0, sr), time_coef(120.0, sr), time_coef(50.0, sr)];
    }

    /// Gate travel `gate`, compression travel `comp` (0 … 1 each).
    pub(crate) fn set(&mut self, gate: f32, comp: f32) {
        self.gate_thr = gate_threshold(gate).map(crate::db_to_gain);
        self.comp_on = comp > 0.0;
        let (thr, ratio) = comp_curve(comp);
        self.thr = thr;
        self.ratio = ratio;
        self.made = crate::db_to_gain(makeup_db(comp));
    }

    fn reset(&mut self) {
        let thr = self.gate_thr;
        let (on, t, r, m) = (self.comp_on, self.thr, self.ratio, self.made);
        *self = Dynamics::new(self.sr);
        self.gate_thr = thr;
        (self.comp_on, self.thr, self.ratio, self.made, self.makeup) = (on, t, r, m, m);
    }

    /// Whether a sample passes untouched (both off and settled).
    fn idle(&self) -> bool {
        self.gate_thr.is_none() && self.gate_gain == 1.0 && !self.comp_on && self.makeup == 1.0 && self.gr == 0.0
    }

    /// The gain reduction now, dB (positive).
    pub(crate) fn reduction(&self) -> f32 {
        self.gr
    }

    #[inline]
    pub(crate) fn next(&mut self, x: f32) -> f32 {
        if self.idle() {
            return x;
        }
        let [fall, open, close, att, rel, glide] = self.coefs;
        let a = x.abs();
        // The gate: open over its threshold, closed 3 dB under it after a 30 ms hold.
        let target = match self.gate_thr {
            None => 1.0,
            Some(thr) => {
                self.gate_env = if a > self.gate_env { a } else { flush(a + (self.gate_env - a) * fall) };
                if self.gate_env > thr {
                    self.gate_hold = 0.03 * self.sr;
                } else if self.gate_env < thr * 0.708 {
                    self.gate_hold = (self.gate_hold - 1.0).max(0.0);
                }
                if self.gate_hold > 0.0 { 1.0 } else { 0.0 }
            }
        };
        let k = if target > self.gate_gain { open } else { close };
        self.gate_gain = target + (self.gate_gain - target) * k;
        if (self.gate_gain - target).abs() < 1.0e-6 {
            self.gate_gain = target;
        }
        let g = x * self.gate_gain;
        // The compressor (peak, feed-forward), then the makeup that brings its loudness back.
        let ga = g.abs();
        self.comp_env = flush(ga + (self.comp_env - ga) * if ga > self.comp_env { att } else { rel });
        self.gr = if self.comp_on {
            let e = if self.comp_env > 1.0e-9 { 20.0 * self.comp_env.log10() } else { -180.0 };
            crate::plugins::basics::reduction(e, self.thr, self.ratio, COMP_KNEE)
        } else {
            0.0
        };
        let c = g * crate::db_to_gain(-self.gr);
        self.makeup = self.made + (self.makeup - self.made) * glide;
        if (self.makeup - self.made).abs() < 1.0e-6 {
            self.makeup = self.made;
        }
        c * self.makeup
    }
}

/// Where tg-piano's samples come from: the published bank, or one given (tests).
enum Source {
    Published,
    Given,
}

/// The sampled piano.
pub struct Piano {
    p: Params,
    sr: f32,
    ch: usize,
    source: Source,
    /// The standard bank and the high-resolution one.
    banks: [Option<Arc<PianoBank>>; 2],
    voices: [Voice; SLOTS],
    events: EventQueue,
    counter: u64,
    sustain: bool,
    bend: f32,
    /// A canvas slide (tangents fork, semitones): where it goes, where it is (smoothed, the
    /// sounding voices' playback rate following it), the smoothing's coefficient, and whether
    /// a slide came at the sample being played (a note struck there starts on it).
    slide_to: f32,
    slide_now: f32,
    slide_k: f32,
    slid: bool,
    svf: Svf,
    cutoff: Smoother,
    /// The cutoff's travel played live (see `crate::LIVE_FILTER_CC`).
    live_cut: Option<f32>,
    dynamics: Dynamics,
    coefs: [f32; 3],
}

impl Default for Piano {
    fn default() -> Self {
        Self::new()
    }
}

impl Piano {
    /// A piano playing the published bank.
    pub fn new() -> Piano {
        let mut p = Piano {
            p: Params::new(&PIANO_PARAMS),
            sr: 48_000.0,
            ch: 0,
            source: Source::Published,
            banks: [None, None],
            voices: [Voice::off(); SLOTS],
            events: EventQueue::new(),
            counter: 0,
            sustain: false,
            bend: 1.0,
            slide_to: 0.0,
            slide_now: 0.0,
            slide_k: 0.0,
            slid: false,
            svf: Svf::default(),
            cutoff: Smoother::new(1.0),
            live_cut: None,
            dynamics: Dynamics::new(48_000.0),
            coefs: [0.0; 3],
        };
        p.update();
        p
    }

    /// A piano playing `bank` whatever is published (none: silent).
    pub fn with_bank(bank: Option<Arc<PianoBank>>) -> Piano {
        Piano::with_banks(bank, None)
    }

    /// A piano playing `standard` and, with `hd` on, `hd`, whatever is published.
    pub fn with_banks(standard: Option<Arc<PianoBank>>, hd: Option<Arc<PianoBank>>) -> Piano {
        Piano { source: Source::Given, banks: [standard, hd], ..Piano::new() }
    }

    /// Notes sounding now (faders-out counted).
    pub fn voices_on(&self) -> usize {
        self.voices.iter().filter(|v| v.on).count()
    }

    /// The cutoff goes to what is played live, else to the parameter.
    fn aim_cutoff(&mut self) {
        let own = PIANO_PARAMS[CUTOFF].to_normalized(self.p.v(CUTOFF));
        self.cutoff.set(self.live_cut.unwrap_or(own));
    }

    fn update(&mut self) {
        self.aim_cutoff();
        self.dynamics.set(self.p.v(GATE) / 100.0, self.p.v(COMP) / 100.0);
        let per = |tau: f32| (-1.0 / (tau * self.sr)).exp();
        self.coefs = [per(RELEASE_TAU_S), per(DAMP_TAU_S), per(STEAL_TAU_S)];
    }

    fn let_go(&mut self, i: usize, coef: f32) {
        self.counter += 1;
        let counter = self.counter;
        if let Some(v) = self.voices.get_mut(i) {
            v.held = false;
            v.sustained = false;
            v.fade = Fade::By(match v.fade {
                Fade::By(c) => c.min(coef),
                Fade::None => coef,
            });
            if v.let_go == 0 {
                v.let_go = counter;
            }
        }
    }

    /// A slot for a new note: a free one, after making room among the [`POLY`] (stealing the
    /// note let go longest ago, else the oldest); with every slot busy, the quietest.
    fn slot(&mut self) -> usize {
        if self.voices.iter().filter(|v| v.counted()).count() >= POLY {
            let victim = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| v.counted())
                .min_by_key(|(_, v)| if v.let_go > 0 { (0, v.let_go) } else { (1, v.age) })
                .map(|(i, _)| i);
            if let Some(i) = victim {
                let steal = self.coefs[2];
                self.let_go(i, steal);
                if let Some(v) = self.voices.get_mut(i) {
                    v.stolen = true;
                }
            }
        }
        if let Some(i) = self.voices.iter().position(|v| !v.on) {
            return i;
        }
        self.voices.iter().enumerate().min_by(|a, b| a.1.env.partial_cmp(&b.1.env).unwrap_or(std::cmp::Ordering::Equal)).map_or(0, |(i, _)| i)
    }

    fn start_note(&mut self, note: u8, vel: u8) {
        // Struck with a slide: on it at once.
        if self.slid {
            self.slide_now = self.slide_to;
        }
        if vel == 0 {
            self.stop_note(note);
            return;
        }
        // The key's old string is damped.
        let damp = self.coefs[1];
        for i in 0..SLOTS {
            if self.voices.get(i).is_some_and(|v| v.on && v.note == note && !v.stolen) {
                self.let_go(i, damp);
                if let Some(v) = self.voices.get_mut(i) {
                    v.stolen = true;
                }
            }
        }
        let set = if self.p.v(HD) >= 0.5 && self.banks[bank::HD].is_some() { bank::HD } else { bank::STANDARD };
        let Some(bank) = self.banks[set].clone() else { return };
        let v = ranged(f32::from(vel), self.p.v(LO), self.p.v(HI));
        let level = touch_gain(v) * bank.gain * LEVEL;
        if level <= 1.0e-6 {
            return;
        }
        let (soft, hard) = layers(v, bank.split);
        let sr = f64::from(self.sr);
        let strike = |hard: bool, share: f32| -> Strike {
            match bank.zone_for(note, hard).filter(|_| share > 1.0e-4) {
                Some((i, z)) => Strike {
                    zone: i,
                    pos: 0.0,
                    step: 2f64.powf((f64::from(note) - f64::from(z.key)) / 12.0) * f64::from(z.rate) / sr,
                    gain: share * level,
                },
                None => Strike::default(),
            }
        };
        let strikes = [strike(false, soft), strike(true, hard)];
        let i = self.slot();
        self.counter += 1;
        let counter = self.counter;
        if let Some(v) = self.voices.get_mut(i) {
            *v = Voice { on: true, note, strikes, env: 1.0, fade: Fade::None, ramp: 0.0, held: true, set, age: counter, ..Voice::off() };
        }
    }

    fn stop_note(&mut self, note: u8) {
        let release = self.coefs[0];
        for i in 0..SLOTS {
            let Some(v) = self.voices.get_mut(i) else { continue };
            if !(v.on && v.held && v.note == note) {
                continue;
            }
            if self.sustain {
                v.held = false;
                v.sustained = true;
            } else {
                self.let_go(i, release);
            }
        }
    }

    fn set_sustain(&mut self, on: bool) {
        self.sustain = on;
        if !on {
            let release = self.coefs[0];
            for i in 0..SLOTS {
                if self.voices.get(i).is_some_and(|v| v.on && v.sustained) {
                    self.let_go(i, release);
                }
            }
        }
    }

    fn apply(&mut self, kind: EventKind) {
        match kind {
            EventKind::On(n, v) | EventKind::OnVar(n, v, _) => self.start_note(n, v),
            EventKind::Off(n) => self.stop_note(n),
            EventKind::AllOff => {
                let release = self.coefs[0];
                for i in 0..SLOTS {
                    if self.voices.get(i).is_some_and(|v| v.on) {
                        self.let_go(i, release);
                    }
                }
            }
            EventKind::Sustain(on) => self.set_sustain(on),
            EventKind::Bend(r) => self.bend = r,
            EventKind::Slide(semis) => {
                self.slide_to = semis;
                self.slid = true;
                if !self.voices.iter().any(|v| v.on) {
                    self.slide_now = semis;
                }
            }
            EventKind::Elsewhere(..) => {}
            EventKind::ResetControllers => {
                self.set_sustain(false);
                self.bend = 1.0;
                self.live_cut = None;
                self.aim_cutoff();
                self.slide_to = 0.0;
                self.slide_now = 0.0;
            }
        }
    }

    /// The new banks, when a published one changed (what sounds on it stops: its zones are
    /// gone; the other bank's notes ring on).
    fn follow_bank(&mut self) {
        if !matches!(self.source, Source::Published) {
            return;
        }
        for set in [bank::STANDARD, bank::HD] {
            let Some(now) = bank::lookup_set(set) else { continue };
            let same = match (&now, &self.banks[set]) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if !same {
                for v in self.voices.iter_mut().filter(|v| v.set == set) {
                    *v = Voice::off();
                }
                self.banks[set] = now;
            }
        }
    }

    #[inline]
    fn render_sample(&mut self, banks: &[Option<Arc<PianoBank>>; 2]) -> f32 {
        let bend = if self.slide_now == 0.0 && self.slide_to == 0.0 {
            f64::from(self.bend)
        } else {
            self.slide_now = self.slide_to + (self.slide_now - self.slide_to) * self.slide_k;
            if (self.slide_now - self.slide_to).abs() < 1e-4 {
                self.slide_now = self.slide_to;
            }
            f64::from(self.bend) * f64::from(2f32.powf(self.slide_now / 12.0))
        };
        let fade_len = (TAIL_FADE_S * self.sr).max(1.0);
        let mut out = 0.0;
        for v in &mut self.voices {
            if !v.on {
                continue;
            }
            let Some(bank) = banks.get(v.set).and_then(Option::as_deref) else {
                *v = Voice::off();
                continue;
            };
            let mut sum = 0.0;
            let mut ringing = false;
            for s in &mut v.strikes {
                if s.gain <= 0.0 {
                    continue;
                }
                let Some(z) = bank.zone(s.zone) else {
                    s.gain = 0.0;
                    continue;
                };
                let len = z.data.len() as f64;
                // A looped sample plays on from its loop's start (it never reaches its end).
                let tail = if let Some((a, b)) = z.sustain_loop {
                    if s.pos >= b as f64 {
                        s.pos -= (b - a) as f64;
                    }
                    1.0
                } else {
                    if s.pos >= len - 1.0 {
                        s.gain = 0.0;
                        continue;
                    }
                    // The sample's last stretch fades (in output samples, as it plays).
                    let left = ((len - 1.0 - s.pos) / s.step.max(1.0e-9)) as f32;
                    (left / fade_len).min(1.0)
                };
                sum += hermite(&z.data, s.pos) * s.gain * tail;
                s.pos += s.step * bend;
                ringing = true;
            }
            if v.ramp < 1.0 {
                v.ramp = (v.ramp + 1.0 / ATTACK).min(1.0);
            }
            if let Fade::By(k) = v.fade {
                v.env *= k;
                if v.env < END {
                    ringing = false;
                }
            }
            if !ringing {
                *v = Voice::off();
                continue;
            }
            out += sum * v.env * v.ramp;
        }
        out
    }
}

impl Plugin for Piano {
    param_plumbing!(PIANO_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.cutoff.set_time(20.0, self.sr);
        self.slide_k = crate::util::time_coef(crate::plugins::synth::SLIDE_MS, self.sr);
        self.dynamics.prepare(self.sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        self.voices = [Voice::off(); SLOTS];
        self.events.clear();
        self.sustain = false;
        self.live_cut = None;
        self.aim_cutoff();
        self.bend = 1.0;
        self.slide_to = 0.0;
        self.slide_now = 0.0;
        self.slid = false;
        self.svf = Svf::default();
        self.cutoff.snap();
        self.dynamics.reset();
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
        let banks = self.banks.clone();
        let any = banks.iter().any(Option::is_some);
        let k = 2.0 - 1.95 * (self.p.v(RES) / 100.0);
        let sr = self.sr;
        let mut next = 0;
        for n in 0..frames {
            self.slid = false;
            while let Some(e) = evs.get(next).filter(|_| next < count) {
                if e.offset > n && n + 1 < frames {
                    break;
                }
                let kind = e.kind;
                self.apply(kind);
                next += 1;
            }
            let dry = if any { self.render_sample(&banks) } else { 0.0 };
            let g = (std::f32::consts::PI * filter_hz(self.cutoff.next(), sr) / sr).tan();
            let y = self.dynamics.next(self.svf.lowpass(dry, g, k));
            for b in io.iter_mut().take(ch) {
                if let Some(x) = b.get_mut(n) {
                    *x = y;
                }
            }
        }
        for e in evs.iter().take(count).skip(next) {
            self.apply(e.kind);
        }
        self.slid = false;
    }

    fn tail_samples(&self) -> usize {
        (1.5 * self.sr) as usize
    }

    fn slide(&mut self, offset: usize, semitones: f32) -> bool {
        let s = if semitones.is_finite() { semitones.clamp(-crate::SLIDE_SEMIS, crate::SLIDE_SEMIS) } else { 0.0 };
        self.events.push(offset, EventKind::Slide(s));
        true
    }

    fn gain_reduction_db(&self) -> f32 {
        self.dynamics.reduction()
    }

    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        self.events.push(offset, EventKind::On(note, velocity));
    }

    fn note_off(&mut self, offset: usize, note: u8) {
        self.events.push(offset, EventKind::Off(note));
    }

    fn midi(&mut self, offset: usize, msg: [u8; 3]) {
        let [status, d1, d2] = msg;
        let kind = match (status & 0xF0, d1) {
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
                EventKind::Bend(2f32.powf(v as f32 / 8192.0 * 2.0 / 12.0))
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
