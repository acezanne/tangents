//! Subtractive Synth: 16-voice polyphonic, two PolyBLEP oscillators, resonant state-variable
//! low-pass (TPT form) with its own ADSR, amp ADSR, optional glide. A voice switch: poly (the
//! default) or mono (one voice, last note priority over a stack of held notes, legato: a note
//! played while another is held moves the pitch, at the glide time, without retriggering).
//!
//! The tangents fork adds, all off by default (the sound is then what it was, sample for sample):
//! a ladder filter beside the clean one (see [`ladder`]) with its drive, 12 or 24 dB per octave
//! for either, a square wave an octave under oscillator 1 (`sub`), and `drift`, which lets each
//! voice's oscillators and cutoff wander a little, no two notes the same.

use crate::osc::{Osc, Waveform};
use crate::params::{Params, choice, lin, log, param_plumbing};
use crate::util::{Rng, Smoother, frames_in, ms_to_samples, note_hz, sane_channels, sane_sr, sort_events};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit, db_to_gain};

mod ladder;
use ladder::{Down, Ladder, OVER};

pub(crate) const MAX_EVENTS: usize = 512;

#[derive(Debug, Clone, Copy)]
pub(crate) enum EventKind {
    On(u8, u8),
    /// A note-on naming a variation (the Drum Sampler's custom kits; others play it as `On`).
    OnVar(u8, u8, u8),
    /// A drum hit another half of a split kit plays (tangents fork, see `Plugin::struck_elsewhere`):
    /// its note, and its variation when it names one. The other instruments ignore it.
    Elsewhere(u8, Option<u8>),
    Off(u8),
    AllOff,
    Sustain(bool),
    /// Pitch bend as a frequency ratio.
    Bend(f32),
    /// A canvas slide (tangents fork): semitones on top of the bend (see `Plugin::slide`).
    Slide(f32),
    ResetControllers,
}

/// Pitch bend range, semitones each way.
const BEND_RANGE: f32 = 2.0;
/// How fast a slide's steps are smoothed into a glide (ms, one pole): its events come a few
/// milliseconds apart.
pub(crate) const SLIDE_MS: f32 = 4.0;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Event {
    pub(crate) offset: usize,
    pub(crate) kind: EventKind,
}

/// Fixed-capacity event queue (never reallocates on the audio thread).
#[derive(Debug)]
pub(crate) struct EventQueue {
    ev: Vec<Event>,
}

impl EventQueue {
    pub(crate) fn new() -> Self {
        Self { ev: Vec::with_capacity(MAX_EVENTS) }
    }

    /// Queue an event for the next block. A full queue drops it, unless it ends notes (a note
    /// off, all notes off, the sustain pedal going up): a release takes the place of the last
    /// queued event that is not one, because a dropped release leaves a voice on for good while
    /// a dropped note-on or controller is only missed. Should the queue hold nothing but
    /// releases, the last one becomes All Notes Off, which covers the new one too.
    pub(crate) fn push(&mut self, offset: usize, kind: EventKind) {
        if self.ev.len() < MAX_EVENTS {
            self.ev.push(Event { offset, kind });
            return;
        }
        let releases = |k: &EventKind| matches!(k, EventKind::Off(_) | EventKind::AllOff | EventKind::Sustain(false));
        if !releases(&kind) {
            log::warn!("instrument event queue full; dropping event");
            return;
        }
        match self.ev.iter_mut().rev().find(|e| !releases(&e.kind)) {
            Some(e) => *e = Event { offset, kind },
            None => {
                if let Some(last) = self.ev.last_mut() {
                    last.kind = EventKind::AllOff;
                }
            }
        }
    }

    pub(crate) fn sorted(&mut self) -> &[Event] {
        sort_events(&mut self.ev, |e| e.offset);
        &self.ev
    }

    pub(crate) fn clear(&mut self) {
        self.ev.clear();
    }
}

const WAVES: &[&str] = &["Saw", "Square", "Sine", "Triangle"];

fn wave(i: usize) -> Waveform {
    match i {
        1 => Waveform::Square,
        2 => Waveform::Sine,
        3 => Waveform::Triangle,
        _ => Waveform::Saw,
    }
}

/// The voice switch's choices (appended last: the other parameters keep their places).
const VOICE_MODES: &[&str] = &["Poly", "Mono"];

/// The filter's types and slopes (appended after the voice switch).
const FILTER_TYPES: &[&str] = &["Clean", "Ladder"];
const FILTER_SLOPES: &[&str] = &["12 dB", "24 dB"];

static SYNTH_PARAMS: [ParamInfo; 25] = [
    choice("osc1_wave", "Osc 1", WAVES, 0),
    choice("osc2_wave", "Osc 2", WAVES, 0),
    lin("osc2_semitones", "Osc 2 Pitch", -24.0, 24.0, 0.0, Unit::Semitones),
    lin("osc2_detune", "Osc 2 Detune", -100.0, 100.0, 7.0, Unit::Cents),
    lin("osc_mix", "Osc Mix", 0.0, 100.0, 50.0, Unit::Percent),
    log("cutoff", "Cutoff", 20.0, 20000.0, 2000.0, Unit::Hz),
    lin("resonance", "Resonance", 0.0, 100.0, 20.0, Unit::Percent),
    lin("filter_env_amount", "Filter Env", -100.0, 100.0, 30.0, Unit::Percent),
    log("amp_attack", "Amp Attack", 0.5, 5000.0, 5.0, Unit::Ms),
    log("amp_decay", "Amp Decay", 1.0, 5000.0, 200.0, Unit::Ms),
    lin("amp_sustain", "Amp Sustain", 0.0, 100.0, 70.0, Unit::Percent),
    log("amp_release", "Amp Release", 1.0, 10000.0, 300.0, Unit::Ms),
    log("filter_attack", "Filter Attack", 0.5, 5000.0, 5.0, Unit::Ms),
    log("filter_decay", "Filter Decay", 1.0, 5000.0, 300.0, Unit::Ms),
    lin("filter_sustain", "Filter Sustain", 0.0, 100.0, 30.0, Unit::Percent),
    log("filter_release", "Filter Release", 1.0, 10000.0, 300.0, Unit::Ms),
    lin("glide", "Glide", 0.0, 1000.0, 0.0, Unit::Ms),
    lin("velocity", "Velocity Sens", 0.0, 100.0, 70.0, Unit::Percent),
    lin("level", "Level", -48.0, 6.0, -6.0, Unit::Db),
    choice("voice", "Voice", VOICE_MODES, 0),
    choice("filter_type", "Filter Type", FILTER_TYPES, 0),
    choice("filter_slope", "Filter Slope", FILTER_SLOPES, 0),
    lin("drive", "Drive", 0.0, 100.0, 0.0, Unit::Percent),
    lin("sub", "Sub", 0.0, 100.0, 0.0, Unit::Percent),
    lin("drift", "Drift", 0.0, 100.0, 0.0, Unit::Percent),
];

/// Index of the voice switch in [`SYNTH_PARAMS`].
const VOICE: usize = 19;
/// And of the filter's type, its slope, the ladder's drive, the sub oscillator and the drift.
const TYPE: usize = 20;
const SLOPE: usize = 21;
const DRIVE: usize = 22;
const SUB: usize = 23;
const DRIFT: usize = 24;

/// The clean filter's second pair of poles, for 24 dB: flat to the cutoff, no peak of its own.
const FLAT_K: f32 = std::f32::consts::SQRT_2;
/// How long switching the filter's type or slope takes to fade over (ms).
const SWITCH_MS: f32 = 10.0;
/// Full drift: how far an oscillator wanders (cents) and the cutoff (a share of itself), how
/// often a voice sets out for another place and how slowly it gets there (ms).
const DRIFT_CENTS: f32 = 12.0;
const DRIFT_CUTOFF: f32 = 0.06;
const DRIFT_EVERY_MS: f32 = 300.0;
const DRIFT_SLOW_MS: f32 = 400.0;
/// A cent as a share of the frequency.
const CENT: f32 = 0.000_577_8;

pub static SYNTH_INFO: PluginInfo = PluginInfo {
    id: "subtractive_synth",
    name: "Subtractive Synth",
    short_name: "SubSynth",
    category: Category::Instrument,
    params: &SYNTH_PARAMS,
    is_instrument: true,
    audiosuite: false,
};

const VOICES: usize = 16;
/// How many held notes mono remembers (the oldest is forgotten past this).
const STACK: usize = 16;
const SILENT: f32 = 1.0e-5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

/// Linear-attack, exponential decay/release ADSR. Times are "to -60 dB" for decay/release.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Adsr {
    pub(crate) stage: Stage,
    pub(crate) level: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct AdsrRates {
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
}

impl AdsrRates {
    pub(crate) fn new(a_ms: f32, d_ms: f32, s: f32, r_ms: f32, sr: f32) -> Self {
        let exp60 = |ms: f32| (0.001f32.ln() / ms_to_samples(ms, sr).max(1.0)).exp();
        Self { attack: 1.0 / ms_to_samples(a_ms, sr).max(1.0), decay: exp60(d_ms), sustain: s.clamp(0.0, 1.0), release: exp60(r_ms) }
    }
}

impl Adsr {
    pub(crate) const fn new() -> Self {
        Self { stage: Stage::Idle, level: 0.0 }
    }

    pub(crate) fn gate_on(&mut self) {
        self.stage = Stage::Attack;
    }

    pub(crate) fn gate_off(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }

    #[inline]
    pub(crate) fn next(&mut self, r: &AdsrRates) -> f32 {
        match self.stage {
            Stage::Idle => self.level = 0.0,
            Stage::Attack => {
                self.level += r.attack;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.level = r.sustain + (self.level - r.sustain) * r.decay;
                if (self.level - r.sustain).abs() < 1e-4 {
                    self.stage = Stage::Sustain;
                }
            }
            Stage::Sustain => self.level = r.sustain,
            Stage::Release => {
                self.level *= r.release;
                if self.level < SILENT {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.level
    }
}

/// Topology-preserving-transform state-variable low-pass (also tg-piano's tone filter).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    #[inline]
    pub(crate) fn lowpass(&mut self, x: f32, g: f32, k: f32) -> f32 {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = crate::util::flush(2.0 * v1 - self.ic1);
        self.ic2 = crate::util::flush(2.0 * v2 - self.ic2);
        if v2.is_finite() {
            v2
        } else {
            *self = Svf::default();
            0.0
        }
    }
}

/// The ladder filter's level (dB) at `f` over its cutoff, for the panel's curve (`resonance`
/// 0..1; `steep`: 24 dB, else 12).
pub fn ladder_response_db(f: f32, resonance: f32, steep: bool) -> f32 {
    ladder::response_db(f, resonance, steep)
}

/// A switch from 0 to 1 and back as a short straight fade, exactly 0 or 1 when done.
#[derive(Debug, Clone, Copy, Default)]
struct Fade {
    cur: f32,
    to: f32,
    step: f32,
}

impl Fade {
    #[inline]
    fn next(&mut self) -> f32 {
        if self.cur < self.to {
            self.cur = (self.cur + self.step).min(self.to);
        } else if self.cur > self.to {
            self.cur = (self.cur - self.step).max(self.to);
        }
        self.cur
    }
}

/// A voice's slow wander: oscillator 1's pitch, oscillator 2's and the cutoff, each -1..1.
#[derive(Debug, Clone, Copy)]
struct Wander {
    rng: Rng,
    at: [f32; 3],
    to: [f32; 3],
    left: u32,
}

impl Wander {
    fn new(seed: u32) -> Self {
        Self { rng: Rng::new(seed), at: [0.0; 3], to: [0.0; 3], left: 0 }
    }

    /// A new note: somewhere else at once.
    fn jump(&mut self) {
        self.at = std::array::from_fn(|_| self.rng.bipolar());
        self.left = 0;
    }

    #[inline]
    fn next(&mut self, every: u32, slow: f32) -> [f32; 3] {
        if self.left == 0 {
            self.to = std::array::from_fn(|_| self.rng.bipolar());
            self.left = every;
        }
        self.left -= 1;
        for (a, t) in self.at.iter_mut().zip(self.to) {
            *a = t + (*a - t) * slow;
        }
        self.at
    }
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    note: u8,
    vel: f32,
    freq: f32,
    target: f32,
    osc1: Osc,
    osc2: Osc,
    amp: Adsr,
    filt: Adsr,
    svf: Svf,
    /// The clean filter's second pair of poles, the ladder, the sub oscillator, the drift.
    svf2: Svf,
    ladder: Ladder,
    sub: Osc,
    wander: Wander,
    age: u64,
    held: bool,
    /// Released while the sustain pedal was down.
    sustained: bool,
}

impl Voice {
    fn new(seed: u32) -> Self {
        Self {
            note: 0,
            vel: 0.0,
            freq: 440.0,
            target: 440.0,
            osc1: Osc::new(seed),
            osc2: Osc::new(seed.wrapping_mul(7919)),
            amp: Adsr::new(),
            filt: Adsr::new(),
            svf: Svf::default(),
            svf2: Svf::default(),
            ladder: Ladder::default(),
            sub: Osc::new(1),
            wander: Wander::new(seed.wrapping_mul(0x9E37_79B1)),
            age: 0,
            held: false,
            sustained: false,
        }
    }

    fn active(&self) -> bool {
        self.amp.stage != Stage::Idle
    }
}

/// Polyphonic subtractive synthesizer.
pub struct SubtractiveSynth {
    p: Params,
    sr: f32,
    ch: usize,
    voices: [Voice; VOICES],
    events: EventQueue,
    amp_rates: AdsrRates,
    filt_rates: AdsrRates,
    glide_coef: f32,
    last_freq: Option<f32>,
    counter: u64,
    level: Smoother,
    cutoff: Smoother,
    /// The filter's type (0 clean, 1 ladder) and slope (0 12 dB, 1 24 dB), the ladder's drive,
    /// the sub's level, the way down from the ladder's rate, the drift's pace.
    kind: Fade,
    slope: Fade,
    drive: Smoother,
    sub: Smoother,
    down: Down,
    drift_every: u32,
    drift_slow: f32,
    sustain: bool,
    bend: f32,
    /// The cutoff's travel played live (see `crate::LIVE_FILTER_CC`).
    live_cut: Option<f32>,
    /// A canvas slide (semitones): where it goes, where it is (smoothed), the smoothing's
    /// coefficient, and whether a slide came at the sample being played (a note-on there takes
    /// no glide).
    slide_to: f32,
    slide_now: f32,
    slide_k: f32,
    slid: bool,
    /// Mono (the voice switch): one voice, `mono_voice`, sounds the top of `stack`.
    mono: bool,
    mono_voice: usize,
    /// The notes held in mono, oldest first (no allocation: a fixed array).
    stack: [u8; STACK],
    stack_len: usize,
}

impl Default for SubtractiveSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl SubtractiveSynth {
    pub fn new() -> Self {
        let mut voices = [Voice::new(1); VOICES];
        for (i, v) in voices.iter_mut().enumerate() {
            *v = Voice::new(0x1000 + i as u32 * 31);
        }
        let mut s = Self {
            p: Params::new(&SYNTH_PARAMS),
            sr: 48_000.0,
            ch: 0,
            voices,
            events: EventQueue::new(),
            amp_rates: AdsrRates::default(),
            filt_rates: AdsrRates::default(),
            glide_coef: 0.0,
            last_freq: None,
            counter: 0,
            level: Smoother::new(0.5),
            cutoff: Smoother::new(2000.0),
            kind: Fade::default(),
            slope: Fade::default(),
            drive: Smoother::new(0.0),
            sub: Smoother::new(0.0),
            down: Down::default(),
            drift_every: 1,
            drift_slow: 0.0,
            sustain: false,
            bend: 1.0,
            live_cut: None,
            slide_to: 0.0,
            slide_now: 0.0,
            slide_k: 0.0,
            slid: false,
            mono: false,
            mono_voice: 0,
            stack: [0; STACK],
            stack_len: 0,
        };
        s.update();
        s
    }

    fn update(&mut self) {
        let sr = self.sr;
        let v = |i| self.p.v(i);
        self.amp_rates = AdsrRates::new(v(8), v(9), v(10) / 100.0, v(11), sr);
        self.filt_rates = AdsrRates::new(v(12), v(13), v(14) / 100.0, v(15), sr);
        let glide = v(16);
        self.glide_coef = if glide < 0.5 { 0.0 } else { crate::util::time_coef(glide / 3.0, sr) };
        self.level.set(db_to_gain(v(18)));
        self.drive.set(v(DRIVE) / 100.0);
        self.sub.set(v(SUB) / 100.0);
        self.aim_cutoff();
        self.aim_filter();
        let mono = self.p.choice(VOICE) == 1;
        if mono != self.mono {
            self.mono = mono;
            if mono {
                self.enter_mono();
            } else {
                self.stack_len = 0;
            }
        }
    }

    /// The filter's type and slope fade to what is chosen (with nothing sounding: at once). A
    /// filter that comes in starts from rest: what it held is from before it was left.
    fn aim_filter(&mut self) {
        let (kind, slope) = (self.p.choice(TYPE) as f32, self.p.choice(SLOPE) as f32);
        if kind > 0.0 && self.kind.cur == 0.0 && self.kind.to == 0.0 {
            self.voices.iter_mut().for_each(|v| v.ladder = Ladder::default());
            self.down.reset();
        } else if kind == 0.0 && self.kind.cur == 1.0 && self.kind.to == 1.0 {
            self.voices.iter_mut().for_each(|v| (v.svf, v.svf2) = Default::default());
        }
        if slope > 0.0 && self.slope.cur == 0.0 && self.slope.to == 0.0 {
            self.voices.iter_mut().for_each(|v| v.svf2 = Svf::default());
        }
        (self.kind.to, self.slope.to) = (kind, slope);
        if !self.voices.iter().any(Voice::active) {
            (self.kind.cur, self.slope.cur) = (kind, slope);
        }
    }

    /// The cutoff goes to what is played live, else to the parameter.
    fn aim_cutoff(&mut self) {
        let own = self.p.v(5);
        self.cutoff.set(self.live_cut.and_then(|t| SYNTH_PARAMS.get(5).map(|p| p.from_normalized(t))).unwrap_or(own));
    }

    /// Switched to mono: the newest held voice (else the newest sounding) is kept; the held
    /// notes become the stack (oldest first); every other voice releases.
    fn enter_mono(&mut self) {
        let newest = |held: bool| {
            self.voices.iter().enumerate().filter(|(_, v)| v.active() && (v.held || !held)).max_by_key(|(_, v)| v.age).map(|(i, _)| i)
        };
        self.mono_voice = newest(true).or_else(|| newest(false)).unwrap_or(0);
        let mut held: [(u64, u8); VOICES] = [(u64::MAX, 0); VOICES];
        for (d, v) in held.iter_mut().zip(&self.voices) {
            if v.held && v.active() {
                *d = (v.age, v.note);
            }
        }
        held.sort_unstable_by_key(|h| h.0);
        self.stack_len = 0;
        for &(age, note) in &held {
            if age != u64::MAX {
                self.push_held(note);
            }
        }
        let keep = self.mono_voice;
        for (i, v) in self.voices.iter_mut().enumerate() {
            if i != keep {
                v.held = false;
                v.sustained = false;
                v.amp.gate_off();
                v.filt.gate_off();
            }
        }
    }

    /// `note` on top of the held stack (moved there if it was held already).
    fn push_held(&mut self, note: u8) {
        self.remove_held(note);
        if self.stack_len == STACK {
            self.stack.copy_within(1.., 0);
            self.stack_len -= 1;
        }
        if let Some(slot) = self.stack.get_mut(self.stack_len) {
            *slot = note;
            self.stack_len += 1;
        }
    }

    fn remove_held(&mut self, note: u8) {
        let len = self.stack_len;
        if let Some(i) = self.stack.iter().take(len).position(|n| *n == note) {
            self.stack.copy_within(i + 1..len, i);
            self.stack_len -= 1;
        }
    }

    fn top_held(&self) -> Option<u8> {
        self.stack_len.checked_sub(1).and_then(|i| self.stack.get(i).copied())
    }

    /// Mono's note on: legato (another note held) moves the one voice's pitch; else it
    /// retriggers as a poly voice would.
    fn mono_start(&mut self, note: u8, vel: u8) {
        let legato = self.stack_len > 0;
        self.push_held(note);
        let Some(v) = self.voices.get_mut(self.mono_voice) else { return };
        if legato && v.active() && v.held {
            self.counter += 1;
            v.note = note;
            v.target = note_hz(f32::from(note.min(127)));
            // A slide here wins over the glide.
            if self.slid {
                v.freq = v.target;
                self.slide_now = self.slide_to;
            }
            v.age = self.counter;
            self.last_freq = Some(v.target);
        } else {
            self.start_on(self.mono_voice, note, vel);
        }
    }

    /// Mono's note off: the note sounding let go returns to the newest note still held, else
    /// the voice releases.
    fn mono_stop(&mut self, note: u8) {
        self.remove_held(note);
        let top = self.top_held();
        let sustain = self.sustain;
        let Some(v) = self.voices.get_mut(self.mono_voice) else { return };
        if !(v.held && v.note == note) {
            return;
        }
        match top {
            Some(back) => {
                v.note = back;
                v.target = note_hz(f32::from(back.min(127)));
                self.last_freq = Some(v.target);
            }
            None => {
                v.held = false;
                if sustain {
                    v.sustained = true;
                } else {
                    v.amp.gate_off();
                    v.filt.gate_off();
                }
            }
        }
    }

    fn start_note(&mut self, note: u8, vel: u8) {
        if vel == 0 {
            self.stop_note(note);
            return;
        }
        if self.mono {
            self.mono_start(note, vel);
            return;
        }
        // Reuse a voice already playing this note, else a free one, else steal.
        let idx = self
            .voices
            .iter()
            .position(|v| v.active() && v.note == note)
            .or_else(|| self.voices.iter().position(|v| !v.active()))
            .or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| {
                        let ka = (a.held, a.amp.level);
                        let kb = (b.held, b.amp.level);
                        ka.partial_cmp(&kb).unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(i, _)| i)
            })
            .unwrap_or(0);
        self.start_on(idx, note, vel);
    }

    /// Voice `idx` starts `note` (its envelopes retriggered).
    fn start_on(&mut self, idx: usize, note: u8, vel: u8) {
        self.counter += 1;
        let freq = note_hz(f32::from(note.min(127)));
        let sens = self.p.v(17) / 100.0;
        // A slide here wins over the glide (and starts where it is meant to).
        let glide = self.glide_coef > 0.0 && !self.slid;
        if self.slid {
            self.slide_now = self.slide_to;
        }
        let drift = self.p.v(DRIFT) > 0.0;
        let start = if glide { self.last_freq.unwrap_or(freq) } else { freq };
        let counter = self.counter;
        if let Some(v) = self.voices.get_mut(idx) {
            let was_active = v.active();
            v.note = note;
            v.vel = (1.0 - sens) + sens * f32::from(vel.min(127)) / 127.0;
            v.target = freq;
            v.freq = if was_active && glide { v.freq } else { start };
            if !was_active {
                // Drifting oscillators run free: a note takes them as they stand.
                if drift {
                    v.wander.jump();
                } else {
                    v.osc1.reset();
                    v.osc2.phase = 0.37;
                    v.sub.reset();
                }
                (v.svf, v.svf2, v.ladder) = Default::default();
            }
            v.amp.gate_on();
            v.filt.gate_on();
            v.age = counter;
            v.held = true;
            v.sustained = false;
        }
        self.last_freq = Some(freq);
    }

    fn stop_note(&mut self, note: u8) {
        if self.mono {
            self.mono_stop(note);
            return;
        }
        let sustain = self.sustain;
        for v in self.voices.iter_mut().filter(|v| v.held && v.note == note) {
            v.held = false;
            if sustain {
                v.sustained = true;
            } else {
                v.amp.gate_off();
                v.filt.gate_off();
            }
        }
    }

    fn set_sustain(&mut self, on: bool) {
        self.sustain = on;
        if !on {
            for v in self.voices.iter_mut().filter(|v| v.sustained) {
                v.sustained = false;
                v.amp.gate_off();
                v.filt.gate_off();
            }
        }
    }

    fn apply(&mut self, kind: EventKind) {
        match kind {
            EventKind::On(n, v) | EventKind::OnVar(n, v, _) => self.start_note(n, v),
            EventKind::Off(n) => self.stop_note(n),
            EventKind::AllOff => {
                self.stack_len = 0;
                for v in &mut self.voices {
                    v.held = false;
                    v.sustained = false;
                    v.amp.gate_off();
                    v.filt.gate_off();
                }
            }
            EventKind::Sustain(on) => self.set_sustain(on),
            EventKind::Bend(ratio) => self.bend = ratio,
            EventKind::Slide(semis) => {
                self.slide_to = semis;
                self.slid = true;
                if !self.voices.iter().any(Voice::active) {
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

    #[inline]
    fn render_sample(&mut self) -> f32 {
        let sr = self.sr;
        let w1 = wave(self.p.choice(0));
        let w2 = wave(self.p.choice(1));
        let ratio2 = 2f32.powf((self.p.v(2) + self.p.v(3) / 100.0) / 12.0);
        let mix = self.p.v(4) / 100.0;
        let k = 2.0 - 1.95 * (self.p.v(6) / 100.0);
        let env_oct = self.p.v(7) / 100.0 * 6.0;
        let cutoff = self.cutoff.next();
        let nyq = sr * 0.45;
        let bend = if self.slide_now == 0.0 && self.slide_to == 0.0 {
            self.bend
        } else {
            self.slide_now = self.slide_to + (self.slide_now - self.slide_to) * self.slide_k;
            if (self.slide_now - self.slide_to).abs() < 1e-4 {
                self.slide_now = self.slide_to;
            }
            self.bend * 2f32.powf(self.slide_now / 12.0)
        };
        let (kind, slope) = (self.kind.next(), self.slope.next());
        let (drive, sub) = (self.drive.next(), self.sub.next());
        let drift = self.p.v(DRIFT) / 100.0;
        // With the ladder in, the oscillators run at its rate.
        let set = if kind > 0.0 { ladder::Setting::new(self.p.v(6) / 100.0, drive) } else { ladder::Setting::default() };
        let runs = if kind > 0.0 { OVER } else { 1 };
        let rate = sr * runs as f32;
        let mut hot = [0.0f32; OVER];
        let mut out = 0.0;
        for v in &mut self.voices {
            if !v.active() {
                continue;
            }
            if self.glide_coef > 0.0 {
                v.freq = v.target + (v.freq - v.target) * self.glide_coef;
            } else {
                v.freq = v.target;
            }
            let a = v.amp.next(&self.amp_rates);
            let fe = v.filt.next(&self.filt_rates);
            let (mut f1, mut f2, mut cut) = (v.freq * bend, v.freq * bend * ratio2, cutoff);
            if drift > 0.0 {
                let [a, b, c] = v.wander.next(self.drift_every, self.drift_slow);
                f1 *= 1.0 + a * drift * DRIFT_CENTS * CENT;
                f2 *= 1.0 + b * drift * DRIFT_CENTS * CENT;
                cut *= 1.0 + c * drift * DRIFT_CUTOFF;
            }
            let fc = (cut * 2f32.powf(env_oct * fe)).clamp(20.0, nyq);
            let mut raw = 0.0;
            let g = (std::f32::consts::PI * fc / rate).tan();
            for h in hot.iter_mut().take(runs) {
                raw = v.osc1.next(w1, f1 / rate) * (1.0 - mix) + v.osc2.next(w2, f2 / rate) * mix;
                if sub > 0.0 {
                    raw += v.sub.next(Waveform::Square, f1 * 0.5 / rate) * sub;
                }
                if kind > 0.0 {
                    let [two, four] = v.ladder.next(raw, g, &set);
                    *h += (two + (four - two) * slope) * a * v.vel;
                }
            }
            if kind < 1.0 {
                let g = if runs == 1 { g } else { (std::f32::consts::PI * fc / sr).tan() };
                let mut y = v.svf.lowpass(raw, g, k);
                if slope > 0.0 {
                    y += (v.svf2.lowpass(y, g, FLAT_K) - y) * slope;
                }
                out += y * a * v.vel;
            }
        }
        if kind > 0.0 {
            out += (self.down.next(hot) - out) * kind;
        }
        out * 0.3
    }
}

impl Plugin for SubtractiveSynth {
    param_plumbing!(SYNTH_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.level.set_time(20.0, self.sr);
        self.cutoff.set_time(20.0, self.sr);
        self.slide_k = crate::util::time_coef(SLIDE_MS, self.sr);
        self.drive.set_time(20.0, self.sr);
        self.sub.set_time(20.0, self.sr);
        let step = 1.0 / ms_to_samples(SWITCH_MS, self.sr).max(1.0);
        (self.kind.step, self.slope.step) = (step, step);
        self.down.prepare(self.sr);
        self.drift_every = ms_to_samples(DRIFT_EVERY_MS, self.sr).max(1.0) as u32;
        self.drift_slow = crate::util::time_coef(DRIFT_SLOW_MS, self.sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        for (i, v) in self.voices.iter_mut().enumerate() {
            *v = Voice::new(0x1000 + i as u32 * 31);
        }
        self.events.clear();
        self.stack_len = 0;
        self.last_freq = None;
        self.level.snap();
        self.live_cut = None;
        self.aim_cutoff();
        self.cutoff.snap();
        self.drive.snap();
        self.sub.snap();
        self.aim_filter();
        self.down.reset();
        self.sustain = false;
        self.bend = 1.0;
        self.slide_to = 0.0;
        self.slide_now = 0.0;
        self.slid = false;
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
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
            let y = self.render_sample() * self.level.next();
            for b in io.iter_mut().take(ch) {
                if let Some(x) = b.get_mut(n) {
                    *x = y;
                }
            }
        }
        // Events for an empty block take effect immediately.
        for e in evs.iter().take(count).skip(next) {
            self.apply(e.kind);
        }
        self.slid = false;
    }

    fn tail_samples(&self) -> usize {
        ms_to_samples(self.p.v(11), self.sr) as usize
    }

    fn slide(&mut self, offset: usize, semitones: f32) -> bool {
        let s = if semitones.is_finite() { semitones.clamp(-crate::SLIDE_SEMIS, crate::SLIDE_SEMIS) } else { 0.0 };
        self.events.push(offset, EventKind::Slide(s));
        true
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
                EventKind::Bend(2f32.powf(v as f32 / 8192.0 * BEND_RANGE / 12.0))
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
mod queue_tests {
    use super::*;

    #[test]
    fn a_full_event_queue_still_takes_releases() {
        let mut q = EventQueue::new();
        for _ in 0..MAX_EVENTS {
            q.push(7, EventKind::Bend(1.0));
        }
        // Not a release: dropped. Releases: each takes the place of a queued bend.
        q.push(9, EventKind::On(60, 100));
        q.push(11, EventKind::Off(60));
        q.push(12, EventKind::Sustain(false));
        q.push(13, EventKind::AllOff);
        assert_eq!(q.ev.len(), MAX_EVENTS, "never grows on the audio thread");
        assert!(!q.ev.iter().any(|e| matches!(e.kind, EventKind::On(..))));
        let kept: Vec<usize> = q.ev.iter().filter(|e| !matches!(e.kind, EventKind::Bend(_))).map(|e| e.offset).collect();
        assert_eq!(kept.len(), 3);
        assert!([11, 12, 13].iter().all(|o| kept.contains(o)), "{kept:?}");
        // Nothing but releases queued: the new one is covered by an All Notes Off.
        let mut q = EventQueue::new();
        for n in 0..MAX_EVENTS {
            q.push(0, EventKind::Off((n % 100) as u8));
        }
        q.push(0, EventKind::Off(120));
        assert!(matches!(q.ev.last().map(|e| e.kind), Some(EventKind::AllOff)));
    }

    #[test]
    fn a_note_off_behind_a_flood_of_controllers_still_ends_the_note() {
        let mut synth = crate::create("subtractive_synth").unwrap();
        synth.prepare(48_000.0, 512, 2);
        let mut io = vec![vec![0.0f32; 512]; 2];
        synth.note_on(0, 60, 100);
        synth.process(&mut io, 512);
        assert!(io[0].iter().any(|x| x.abs() > 0.01));
        for _ in 0..MAX_EVENTS + 100 {
            synth.midi(0, [0xE0, 0, 64]);
        }
        synth.note_off(0, 60);
        for _ in 0..200 {
            io.iter_mut().for_each(|c| c.fill(0.0));
            synth.process(&mut io, 512);
        }
        assert!(io[0].iter().all(|x| x.abs() < 1e-4), "the voice was left on");
    }
}

#[cfg(test)]
mod voice_tests;

#[cfg(test)]
mod filter_tests;
