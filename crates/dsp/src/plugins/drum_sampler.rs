//! Drum Sampler: four bundled sampled drum-machine kits on a General-MIDI drum note map.
//!
//! Fourteen pads per kit, one-shot. Notes: bd 35/36, rim 37, sd 38/40, cp 39, lt 41/43/45,
//! hh 42/44, oh 46, mt 47/48, cr 49/57, ht 50, rd 51/59, tb 54, cb 56, sh 70/82. A closed hat
//! chokes the open hat; a new hit on a pad fades out that pad's previous hit in a few
//! milliseconds (no click, no pile-up). Velocity scales level.
//!
//! The `kit` choice picks the kit for new hits; hits already sounding finish in the kit they
//! started in, so switching is click-free. All kits are decoded once and shared (see `kits.rs`).
//! Per pad: level, tune (resampled with the Sampler's cubic interpolation, which also converts the
//! kits' 48 kHz to the host rate), decay (an exponential fade that shortens the tail; 100% plays
//! the full hit) and pan (stereo outputs; mono and surround outputs get the unpanned sum).

mod kits;

use super::sampler::hermite;
use super::synth::{Event, EventKind, EventQueue, MAX_EVENTS};
use crate::pan::{PanLaw, gains};
use crate::params::{Params, choice, lin, param_plumbing};
use crate::util::{Smoother, frames_in, ms_to_samples, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit, db_to_gain};
use kits::{Hit, KIT_COUNT, Kits, PAD_COUNT, kits};

/// Pad ids, in parameter and kit-file order.
pub const PADS: [&str; PAD_COUNT] = ["bd", "sd", "rim", "cp", "lt", "mt", "ht", "hh", "oh", "rd", "cr", "tb", "sh", "cb"];
/// The `kit` parameter's choices.
pub const KITS: [&str; KIT_COUNT] = ["tg-808", "tg-909", "tg-707", "tg-606"];

const HH: usize = 7;
const OH: usize = 8;

/// The pad a General-MIDI drum note plays.
pub fn pad_for_note(note: u8) -> Option<usize> {
    Some(match note {
        35 | 36 => 0,
        38 | 40 => 1,
        37 => 2,
        39 => 3,
        41 | 43 | 45 => 4,
        47 | 48 => 5,
        50 => 6,
        42 | 44 => HH,
        46 => OH,
        51 | 59 => 9,
        49 | 57 => 10,
        54 => 11,
        70 | 82 => 12,
        56 => 13,
        _ => return None,
    })
}

const LEVEL: usize = 0;
const KIT: usize = 1;
/// Index of pad `pad`'s first parameter; its level, tune, decay and pan follow in that order.
const fn pad_param(pad: usize) -> usize {
    2 + pad * PER_PAD
}
const PER_PAD: usize = 4;
const P_LEVEL: usize = 0;
const P_TUNE: usize = 1;
const P_DECAY: usize = 2;
const P_PAN: usize = 3;

macro_rules! drum_params {
    ($($id:literal $name:literal),*) => {
        [
            lin("level", "Level", -48.0, 12.0, -6.0, Unit::Db),
            choice("kit", "Kit", &KITS, 0),
            $(
                lin(concat!($id, "_level"), concat!($name, " Level"), -48.0, 12.0, 0.0, Unit::Db),
                lin(concat!($id, "_tune"), concat!($name, " Tune"), -24.0, 24.0, 0.0, Unit::Semitones),
                lin(concat!($id, "_decay"), concat!($name, " Decay"), 1.0, 100.0, 100.0, Unit::Percent),
                lin(concat!($id, "_pan"), concat!($name, " Pan"), -100.0, 100.0, 0.0, Unit::Percent),
            )*
        ]
    };
}

static DRUM_SAMPLER_PARAMS: [ParamInfo; 2 + PAD_COUNT * PER_PAD] = drum_params!(
    "bd" "Bass Drum", "sd" "Snare", "rim" "Rim Shot", "cp" "Clap", "lt" "Low Tom", "mt" "Mid Tom",
    "ht" "High Tom", "hh" "Closed Hat", "oh" "Open Hat", "rd" "Ride", "cr" "Crash",
    "tb" "Tambourine", "sh" "Shaker", "cb" "Cowbell"
);

pub static DRUM_SAMPLER_INFO: PluginInfo = PluginInfo {
    id: "drum_sampler",
    name: "Drum Sampler",
    short_name: "DrumSmp",
    category: Category::Instrument,
    params: &DRUM_SAMPLER_PARAMS,
    is_instrument: true,
    audiosuite: false,
};

const VOICES: usize = 32;
/// Fade of a pad's previous hit when it is hit again.
const RETRIGGER_MS: f32 = 5.0;
/// Fade of the open hat when the closed hat chokes it.
const CHOKE_MS: f32 = 10.0;
/// Fade of everything on all-notes-off.
const ALL_OFF_MS: f32 = 20.0;
/// The decay envelope ends a hit below this (-80 dB).
const ENV_OFF: f32 = 1.0e-4;

#[derive(Debug, Clone, Copy)]
struct Voice {
    /// The hit's frames (the kit it started in; empty = idle).
    data: &'static [f32],
    pad: usize,
    vel: f32,
    /// Read position in sample frames.
    pos: f64,
    step: f64,
    /// Decay envelope and its per-frame coefficient (1 = no decay).
    env: f32,
    env_coef: f32,
    /// Retrigger/choke fade: 1 until fading, then down by `fade_step` a frame.
    fade: f32,
    fade_step: f32,
    age: u64,
}

impl Voice {
    const IDLE: Self = Self { data: &[], pad: 0, vel: 0.0, pos: 0.0, step: 1.0, env: 1.0, env_coef: 1.0, fade: 1.0, fade_step: 0.0, age: 0 };

    fn active(&self) -> bool {
        !self.data.is_empty()
    }

    fn fade_out(&mut self, step: f32) {
        // A faster fade wins; a slower one never lengthens a fade already under way.
        self.fade_step = self.fade_step.max(step);
    }
}

/// Plays the bundled kits.
pub struct DrumSampler {
    p: Params,
    kits: &'static Kits,
    sr: f32,
    ch: usize,
    voices: [Voice; VOICES],
    events: EventQueue,
    counter: u64,
    level: Smoother,
    /// Per-pad left and right gains (level and pan; equal when the output is not stereo).
    left: [Smoother; PAD_COUNT],
    right: [Smoother; PAD_COUNT],
    tail: usize,
}

impl Default for DrumSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl DrumSampler {
    pub fn new() -> Self {
        let mut d = Self {
            p: Params::new(&DRUM_SAMPLER_PARAMS),
            kits: kits(),
            sr: 48_000.0,
            ch: 2,
            voices: [Voice::IDLE; VOICES],
            events: EventQueue::new(),
            counter: 0,
            level: Smoother::new(1.0),
            left: [Smoother::new(1.0); PAD_COUNT],
            right: [Smoother::new(1.0); PAD_COUNT],
            tail: 0,
        };
        d.update();
        d.snap();
        d
    }

    fn pv(&self, pad: usize, which: usize) -> f32 {
        self.p.v(pad_param(pad) + which)
    }

    /// Playback step through `hit` for `pad` at the host rate.
    fn step(&self, hit: &Hit, pad: usize) -> f64 {
        let semis = f64::from(self.pv(pad, P_TUNE));
        let step = f64::from(hit.rate) / f64::from(self.sr) * 2f64.powf(semis / 12.0);
        if step.is_finite() && step > 0.0 { step } else { 1.0 }
    }

    fn update(&mut self) {
        self.level.set(db_to_gain(self.p.v(LEVEL)));
        let stereo = self.ch == 2;
        let mut tail = 0.0f64;
        for pad in 0..PAD_COUNT {
            let g = db_to_gain(self.pv(pad, P_LEVEL));
            let (l, r) = if stereo { gains(self.pv(pad, P_PAN) / 100.0, PanLaw::Zero) } else { (1.0, 1.0) };
            if let (Some(sl), Some(sr)) = (self.left.get_mut(pad), self.right.get_mut(pad)) {
                sl.set(g * l);
                sr.set(g * r);
            }
            for kit in self.kits.iter() {
                if let Some(hit) = kit.get(pad) {
                    tail = tail.max(hit.data.len() as f64 / self.step(hit, pad));
                }
            }
        }
        self.tail = tail.min(1.0e9) as usize;
    }

    fn snap(&mut self) {
        self.level.snap();
        self.left.iter_mut().chain(self.right.iter_mut()).for_each(Smoother::snap);
    }

    fn fade_step(&self, ms: f32) -> f32 {
        1.0 / ms_to_samples(ms, self.sr).max(1.0)
    }

    fn trigger(&mut self, note: u8, vel: u8) {
        let Some(pad) = pad_for_note(note) else { return };
        if vel == 0 {
            return;
        }
        let kit = self.p.choice(KIT).min(KIT_COUNT - 1);
        let Some(hit) = self.kits.get(kit).and_then(|k| k.get(pad)) else { return };
        if hit.data.is_empty() {
            return;
        }
        let (retrig, choke) = (self.fade_step(RETRIGGER_MS), self.fade_step(CHOKE_MS));
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            if v.pad == pad {
                v.fade_out(retrig);
            } else if pad == HH && v.pad == OH {
                v.fade_out(choke);
            }
        }
        let step = self.step(hit, pad);
        // Decay d (0.01..=1): the hit falls 60 dB over d / (1 - d) of its length; 1 = no envelope.
        let d = f64::from(self.pv(pad, P_DECAY) / 100.0).clamp(0.01, 1.0);
        let env_coef = if d >= 1.0 {
            1.0
        } else {
            let t60 = (d / (1.0 - d)) * hit.data.len() as f64 / step;
            (0.001f64.ln() / t60.max(1.0)).exp() as f32
        };
        self.counter += 1;
        let idx = self
            .voices
            .iter()
            .position(|v| !v.active())
            .or_else(|| self.voices.iter().enumerate().min_by_key(|(_, v)| v.age).map(|(i, _)| i))
            .unwrap_or(0);
        if let Some(v) = self.voices.get_mut(idx) {
            *v = Voice {
                data: hit.data.as_slice(),
                pad,
                vel: f32::from(vel.min(127)) / 127.0,
                pos: 0.0,
                step,
                env: 1.0,
                env_coef,
                fade: 1.0,
                fade_step: 0.0,
                age: self.counter,
            };
        }
    }

    fn apply(&mut self, kind: EventKind) {
        match kind {
            EventKind::On(n, v) => self.trigger(n, v),
            EventKind::AllOff => {
                let step = self.fade_step(ALL_OFF_MS);
                self.voices.iter_mut().for_each(|v| v.fade_out(step));
            }
            EventKind::Off(_) | EventKind::Sustain(_) | EventKind::Bend(_) | EventKind::ResetControllers => {}
        }
    }

    /// One output frame (left, right), advancing every voice.
    #[inline]
    fn render(&mut self) -> (f32, f32) {
        let mut pads = [(0.0f32, 0.0f32); PAD_COUNT];
        for ((g, l), r) in pads.iter_mut().zip(self.left.iter_mut()).zip(self.right.iter_mut()) {
            *g = (l.next(), r.next());
        }
        let (mut out_l, mut out_r) = (0.0, 0.0);
        for v in &mut self.voices {
            if !v.active() {
                continue;
            }
            let x = hermite(v.data, v.pos) * v.vel * v.env * v.fade;
            let (gl, gr) = pads.get(v.pad).copied().unwrap_or_default();
            out_l += x * gl;
            out_r += x * gr;
            v.pos += v.step;
            v.env *= v.env_coef;
            v.fade -= v.fade_step;
            if v.pos >= v.data.len() as f64 || v.fade <= 0.0 || v.env < ENV_OFF {
                *v = Voice::IDLE;
            }
        }
        (out_l, out_r)
    }
}

impl Plugin for DrumSampler {
    param_plumbing!(DRUM_SAMPLER_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.level.set_time(20.0, self.sr);
        for s in self.left.iter_mut().chain(self.right.iter_mut()) {
            s.set_time(10.0, self.sr);
        }
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        self.voices = [Voice::IDLE; VOICES];
        self.events.clear();
        self.snap();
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
        let stereo = ch == 2;
        let mut next = 0;
        for n in 0..frames {
            while let Some(e) = evs.get(next).filter(|_| next < count) {
                if e.offset > n && n + 1 < frames {
                    break;
                }
                let kind = e.kind;
                self.apply(kind);
                next += 1;
            }
            let level = self.level.next();
            let (l, r) = self.render();
            for (c, b) in io.iter_mut().take(ch).enumerate() {
                if let Some(x) = b.get_mut(n) {
                    *x = if stereo && c == 1 { r } else { l } * level;
                }
            }
        }
        // Events for an empty block take effect immediately.
        for e in evs.iter().take(count).skip(next) {
            self.apply(e.kind);
        }
    }

    fn tail_samples(&self) -> usize {
        self.tail
    }

    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        self.events.push(offset, EventKind::On(note, velocity));
    }

    fn note_off(&mut self, _offset: usize, _note: u8) {}

    fn all_notes_off(&mut self) {
        self.events.push(0, EventKind::AllOff);
    }
}

#[cfg(test)]
mod tests;
