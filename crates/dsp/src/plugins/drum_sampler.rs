//! Drum Sampler: five bundled sampled kits (four drum machines and the acoustic tg-live) on a
//! General-MIDI drum note map.
//!
//! Fourteen pads per kit, one-shot. Notes: bd 35/36, rim 37, sd 38/40, cp 39, lt 41/43/45,
//! hh 42/44, oh 46, mt 47/48, cr 49/57, ht 50, rd 51/59, tb 54, cb 56, sh 70/82. A closed hat
//! chokes the open hat; a new hit on a pad fades out that pad's previous hit in a few
//! milliseconds (no click, no pile-up). Velocity scales level.
//!
//! The `kit` choice picks the kit for new hits; hits already sounding finish in the kit they
//! started in, so switching is click-free. All kits are decoded once and shared (see `kits.rs`).
//! Projects keep the choice by its number, so a kit's number never changes: tg-live, added after
//! "custom", is the last choice, and [`KIT_ORDER`] is the order choosers show them in.
//! The choice "custom" plays the user's kit published under the `custom` parameter's
//! number (see `custom.rs`): up to fourteen pads, each with any number of variations; a note
//! sent with [`Plugin::note_on_variant`] plays the variation it names (modulo the pad's count),
//! any other note the first. A missing kit or an empty pad is silent.
//!
//! Live notes (a keyboard, the app's auditions) carry no variation: controller
//! [`VARIATION_CC`] names the variation the next live note plays, and its value
//! [`PREVIEW_VALUE`] makes that note play the preview kit ([`PREVIEW_KIT`]), whatever the kit:
//! how an editor auditions a sample not yet saved in any kit.
//! Per pad: level, tune (resampled with the Sampler's cubic interpolation, which also converts the
//! kits' 48 kHz to the host rate), decay (an exponential fade that shortens the tail; 100% plays
//! the full hit) and pan (stereo outputs; mono and surround outputs get the unpanned sum); and,
//! appended after `custom` (so the parameters before keep their indices), attack, highpass and
//! lowpass (see `shape.rs`): a hit's samples, times its attack and decay, summed with the pad's
//! other hits, through its highpass then its lowpass, then its level and pan. All three at 0
//! (their defaults) leave the output bit for bit as before them.
//!
//! Appended last, a variation per pad (`<pad>_var`, a choice of [`MAX_VARIATIONS`]): which of
//! the bundled kit's takes of the pad its next hit plays (see [`variation_names`]); 0, the
//! default, is the pad's own sound, as before it, and one the pad lacks in the kit playing is 0
//! too. Hits already sounding keep theirs. The custom kit ignores it (its notes name their own).

mod custom;
mod kits;

/// Decodes the bundled kits now (tangents fork): for a thread of the host's at start, so the
/// first drum sampler made does not wait for them.
pub fn warm() {
    kits::kits();
}
mod shape;
mod table;

pub use custom::{CustomKit, is_published as custom_kit_published, publish as publish_custom_kit};
pub use kits::{file as variation_file, variation_names};
pub use shape::{ATTACK_MAX_MS, attack_ms};
pub use table::MAX_VARIATIONS;

use super::sampler::hermite;
use super::synth::{Event, EventKind, EventQueue, MAX_EVENTS};
use crate::pan::{PanLaw, gains};
use crate::params::{Params, choice, lin, param_plumbing};
use crate::util::{Smoother, frames_in, ms_to_samples, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit, db_to_gain};
use kits::{BUNDLED, Hit, KIT_COUNT, Kits, PAD_COUNT, kits};
use std::sync::Arc;

/// Pad ids, in parameter and kit-file order.
pub const PADS: [&str; PAD_COUNT] = ["bd", "sd", "rim", "cp", "lt", "mt", "ht", "hh", "oh", "rd", "cr", "tb", "sh", "cb"];
/// The `kit` parameter's choices, by number. Projects save the number: add new kits at the end
/// (and to [`KIT_ORDER`]), never between.
pub const KITS: [&str; KIT_COUNT + 1] = ["tg-808", "tg-909", "tg-707", "tg-606", "custom", "tg-live"];
/// The `kit` choice that plays the custom kit numbered by the `custom` parameter.
pub const CUSTOM_KIT: usize = 4;
/// The `kit` choice of the acoustic kit.
pub const LIVE_KIT: usize = 5;
/// The choices in the order choosers show them: the bundled kits, then "custom".
pub const KIT_ORDER: [usize; KITS.len()] = [0, 1, 2, 3, LIVE_KIT, CUSTOM_KIT];
/// The largest custom kit number.
pub const MAX_CUSTOM_KIT: u32 = 1 << 24;
/// The custom kit number an editor publishes a sample under to audition it (every pad plays it).
pub const PREVIEW_KIT: u32 = MAX_CUSTOM_KIT + 1;
/// The controller that names the next live note's variation (3: undefined in General MIDI).
pub const VARIATION_CC: u8 = 3;
/// [`VARIATION_CC`]'s value that makes the next live note play the preview kit.
pub const PREVIEW_VALUE: u8 = 127;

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
/// After the pads' parameters (so their indices are as before).
const CUSTOM: usize = 2 + PAD_COUNT * PER_PAD;
/// Index of pad `pad`'s first parameter; its level, tune, decay and pan follow in that order.
const fn pad_param(pad: usize) -> usize {
    2 + pad * PER_PAD
}
const PER_PAD: usize = 4;
const P_LEVEL: usize = 0;
const P_TUNE: usize = 1;
const P_DECAY: usize = 2;
const P_PAN: usize = 3;
/// Index of pad `pad`'s attack; its highpass and lowpass follow (all after `custom`).
const fn shape_param(pad: usize) -> usize {
    CUSTOM + 1 + pad * PER_SHAPE
}
const PER_SHAPE: usize = 3;
const S_ATTACK: usize = 0;
const S_HP: usize = 1;
const S_LP: usize = 2;
/// Index of pad `pad`'s variation (after every pad's shape).
const fn var_param(pad: usize) -> usize {
    CUSTOM + 1 + PAD_COUNT * PER_SHAPE + pad
}
/// The `<pad>_var` choices: variation numbers (each kit's names for them: [`variation_names`]).
const VARIATIONS: [&str; MAX_VARIATIONS] = ["1", "2", "3", "4", "5", "6"];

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
            lin("custom", "Custom Kit", 0.0, MAX_CUSTOM_KIT as f32, 0.0, Unit::None),
            $(
                lin(concat!($id, "_attack"), concat!($name, " Attack"), 0.0, 1.0, 0.0, Unit::None),
                lin(concat!($id, "_hp"), concat!($name, " Highpass"), 0.0, 1.0, 0.0, Unit::None),
                lin(concat!($id, "_lp"), concat!($name, " Lowpass"), 0.0, 1.0, 0.0, Unit::None),
            )*
            $(
                choice(concat!($id, "_var"), concat!($name, " Variation"), &VARIATIONS, 0),
            )*
        ]
    };
}

static DRUM_SAMPLER_PARAMS: [ParamInfo; 3 + PAD_COUNT * (PER_PAD + PER_SHAPE + 1)] = drum_params!(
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

/// What a voice plays: a bundled hit, or a custom kit's (held, so the kit outlives the hit).
#[derive(Debug, Clone)]
enum Src {
    Idle,
    Stock(&'static [f32]),
    Custom(Arc<CustomKit>, usize, usize),
}

impl Src {
    fn data(&self) -> &[f32] {
        match self {
            Src::Idle => &[],
            Src::Stock(d) => d,
            Src::Custom(k, pad, var) => k.hit(*pad, *var).map_or(&[], |h| h.data.as_slice()),
        }
    }
}

#[derive(Debug, Clone)]
struct Voice {
    /// The hit's frames (the kit it started in; idle = none).
    src: Src,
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
    /// The attack: where it is (0 … 1, 1 done) and its step a frame (0: none).
    rise: f32,
    rise_step: f32,
    age: u64,
}

impl Voice {
    const IDLE: Self =
        Self { src: Src::Idle, pad: 0, vel: 0.0, pos: 0.0, step: 1.0, env: 1.0, env_coef: 1.0, fade: 1.0, fade_step: 0.0, rise: 1.0, rise_step: 0.0, age: 0 };

    fn active(&self) -> bool {
        !matches!(self.src, Src::Idle)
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
    /// Per pad: its highpass and lowpass (see `shape.rs`), and whether any of them sounds.
    filters: [shape::PadFilter; PAD_COUNT],
    filtering: bool,
    tail: usize,
    /// The custom kit as last looked up, and for which number and registry generation.
    custom: Option<Arc<CustomKit>>,
    custom_key: (u32, u64),
    /// The preview kit, as last looked up.
    preview: Option<Arc<CustomKit>>,
    preview_key: u64,
    /// What the next plain note-on plays (from [`VARIATION_CC`]): a variation, or the preview.
    next_var: u8,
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
            filters: [shape::PadFilter::default(); PAD_COUNT],
            filtering: false,
            tail: 0,
            custom: None,
            custom_key: (u32::MAX, 0),
            preview: None,
            preview_key: 0,
            next_var: 0,
        };
        d.update();
        d.snap();
        d
    }

    /// The custom kit to play (looked up again when its number or the registry changed; kept
    /// as it was while the registry is busy).
    fn custom_kit(&mut self) -> Option<Arc<CustomKit>> {
        let number = self.p.v(CUSTOM).round().clamp(0.0, MAX_CUSTOM_KIT as f32) as u32;
        let key = (number, custom::generation());
        if key != self.custom_key
            && let Some(k) = custom::lookup(number)
        {
            self.custom = k;
            self.custom_key = key;
        }
        self.custom.clone()
    }

    /// The preview kit (see the module text).
    fn preview_kit(&mut self) -> Option<Arc<CustomKit>> {
        let g = custom::generation();
        if g != self.preview_key
            && let Some(k) = custom::lookup(PREVIEW_KIT)
        {
            self.preview = k;
            self.preview_key = g;
        }
        self.preview.clone()
    }

    fn pv(&self, pad: usize, which: usize) -> f32 {
        self.p.v(pad_param(pad) + which)
    }

    /// Pad `pad`'s attack, highpass or lowpass travel.
    fn sv(&self, pad: usize, which: usize) -> f32 {
        self.p.v(shape_param(pad) + which)
    }

    /// Playback step through `hit` for `pad` at the host rate.
    fn step(&self, hit: &Hit, pad: usize) -> f64 {
        self.step_at(hit.rate, pad)
    }

    fn step_at(&self, rate: f32, pad: usize) -> f64 {
        let semis = f64::from(self.pv(pad, P_TUNE));
        let step = f64::from(rate) / f64::from(self.sr) * 2f64.powf(semis / 12.0);
        if step.is_finite() && step > 0.0 { step } else { 1.0 }
    }

    fn update(&mut self) {
        self.level.set(db_to_gain(self.p.v(LEVEL)));
        let stereo = self.ch == 2;
        let live = self.p.choice(KIT) == LIVE_KIT;
        // What still sounds, whatever kit it started in.
        let mut tail = self.voices.iter().filter(|v| v.active()).fold(0.0f64, |t, v| t.max(v.src.data().len() as f64 / v.step));
        for pad in 0..PAD_COUNT {
            let g = db_to_gain(self.pv(pad, P_LEVEL));
            let (l, r) = if stereo { gains(self.pv(pad, P_PAN) / 100.0, PanLaw::Zero) } else { (1.0, 1.0) };
            if let (Some(sl), Some(sr)) = (self.left.get_mut(pad), self.right.get_mut(pad)) {
                sl.set(g * l);
                sr.set(g * r);
            }
            let (hp, lp) = (self.sv(pad, S_HP), self.sv(pad, S_LP));
            if let Some(f) = self.filters.get_mut(pad) {
                f.set(hp, lp);
            }
            let var = self.p.choice(var_param(pad));
            // tg-live's longer hits count only while it is chosen, so the other kits' tail is theirs.
            for kit in BUNDLED.into_iter().filter(|k| *k != LIVE_KIT || live) {
                if let Some(hit) = self.kits.hit(kit, pad, var) {
                    tail = tail.max(hit.data.len() as f64 / self.step(hit, pad));
                }
            }
        }
        if let Some(k) = self.custom_kit() {
            for (pad, hit) in k.hits() {
                tail = tail.max(hit.data.len() as f64 / self.step(hit, pad));
            }
        }
        self.tail = tail.min(1.0e9) as usize;
        self.filtering = self.filters.iter().any(shape::PadFilter::running);
    }

    fn snap(&mut self) {
        self.level.snap();
        self.left.iter_mut().chain(self.right.iter_mut()).for_each(Smoother::snap);
    }

    fn fade_step(&self, ms: f32) -> f32 {
        1.0 / ms_to_samples(ms, self.sr).max(1.0)
    }

    /// What a hit on `pad` naming variation `var` plays now: its frames, their rate and count.
    /// None: nothing (a missing kit, an empty pad).
    fn sound(&mut self, pad: usize, var: u8) -> Option<(Src, f32, usize)> {
        let kit = self.p.choice(KIT);
        let preview = var == PREVIEW_VALUE;
        let (src, rate, len) = if kit == CUSTOM_KIT || preview {
            let k = if preview { self.preview_kit() } else { self.custom_kit() }?;
            let var = if preview { 0 } else { usize::from(var) };
            let (rate, len) = k.hit(pad, var).map(|h| (h.rate, h.data.len()))?;
            (Src::Custom(k, pad, var), rate, len)
        } else {
            let hit = self.kits.hit(kit, pad, self.p.choice(var_param(pad)))?;
            (Src::Stock(hit.data.as_slice()), hit.rate, hit.data.len())
        };
        (len > 0).then_some((src, rate, len))
    }

    /// A hit on `pad` cuts short its previous one, and a closed hat's the open hat.
    fn cut(&mut self, pad: usize) {
        let (retrig, choke) = (self.fade_step(RETRIGGER_MS), self.fade_step(CHOKE_MS));
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            if v.pad == pad {
                v.fade_out(retrig);
            } else if pad == HH && v.pad == OH {
                v.fade_out(choke);
            }
        }
    }

    fn trigger(&mut self, note: u8, vel: u8, var: u8) {
        let Some(pad) = pad_for_note(note) else { return };
        if vel == 0 {
            return;
        }
        let Some((src, rate, len)) = self.sound(pad, var) else { return };
        self.cut(pad);
        let step = self.step_at(rate, pad);
        let rise_step = shape::attack_step(self.sv(pad, S_ATTACK), self.sr);
        // Decay d (0.01..=1): the hit falls 60 dB over d / (1 - d) of its length; 1 = no envelope.
        let d = f64::from(self.pv(pad, P_DECAY) / 100.0).clamp(0.01, 1.0);
        let env_coef = if d >= 1.0 {
            1.0
        } else {
            let t60 = (d / (1.0 - d)) * len as f64 / step;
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
                src,
                pad,
                vel: f32::from(vel.min(127)) / 127.0,
                pos: 0.0,
                step,
                env: 1.0,
                env_coef,
                fade: 1.0,
                fade_step: 0.0,
                rise: if rise_step > 0.0 { 0.0 } else { 1.0 },
                rise_step,
                age: self.counter,
            };
        }
    }

    fn apply(&mut self, kind: EventKind) {
        match kind {
            EventKind::On(n, v) => {
                let var = std::mem::take(&mut self.next_var);
                self.trigger(n, v, var);
            }
            EventKind::OnVar(n, v, var) => self.trigger(n, v, var),
            // The other half of a split kit plays it: only what it cuts short happens here (a
            // plain note uses up the variation named for it, as it does there).
            EventKind::Elsewhere(n, var) => {
                let var = var.unwrap_or_else(|| std::mem::take(&mut self.next_var));
                if let Some(pad) = pad_for_note(n).filter(|p| self.sound(*p, var).is_some()) {
                    self.cut(pad);
                }
            }
            EventKind::AllOff => {
                let step = self.fade_step(ALL_OFF_MS);
                self.voices.iter_mut().for_each(|v| v.fade_out(step));
            }
            EventKind::Off(_) | EventKind::Sustain(_) | EventKind::Bend(_) | EventKind::Slide(_) | EventKind::ResetControllers => {}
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
        // The pads whose filters sound: their hits summed, filtered after the voices.
        let mut sums = [0.0f32; PAD_COUNT];
        let filtering = self.filtering;
        for v in &mut self.voices {
            if !v.active() {
                continue;
            }
            let data = v.src.data();
            let (mut x, len) = (hermite(data, v.pos) * v.vel * v.env * v.fade, data.len());
            if v.rise < 1.0 {
                x *= shape::attack_gain(v.rise);
                v.rise = (v.rise + v.rise_step).min(1.0);
            }
            if filtering
                && self.filters.get(v.pad).is_some_and(shape::PadFilter::running)
                && let Some(s) = sums.get_mut(v.pad)
            {
                *s += x;
            } else {
                let (gl, gr) = pads.get(v.pad).copied().unwrap_or_default();
                out_l += x * gl;
                out_r += x * gr;
            }
            v.pos += v.step;
            v.env *= v.env_coef;
            v.fade -= v.fade_step;
            if v.pos >= len as f64 || v.fade <= 0.0 || v.env < ENV_OFF {
                *v = Voice::IDLE;
            }
        }
        if filtering {
            for ((f, x), (gl, gr)) in self.filters.iter_mut().zip(sums).zip(pads) {
                if f.running() {
                    let y = f.process(x);
                    out_l += y * gl;
                    out_r += y * gr;
                }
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
        let sr = self.sr;
        self.filters.iter_mut().for_each(|f| f.prepare(sr));
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        self.voices = [Voice::IDLE; VOICES];
        self.events.clear();
        self.snap();
        self.filters.iter_mut().for_each(shape::PadFilter::reset);
        self.filtering = self.filters.iter().any(shape::PadFilter::running);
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
        // A filter faded out since: skipped again.
        self.filtering = self.filtering && self.filters.iter().any(shape::PadFilter::running);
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

    fn note_on_variant(&mut self, offset: usize, note: u8, velocity: u8, variant: u8) {
        self.events.push(offset, EventKind::OnVar(note, velocity, variant));
    }

    fn struck_elsewhere(&mut self, offset: usize, note: u8, variant: Option<u8>) {
        self.events.push(offset, EventKind::Elsewhere(note, variant));
    }

    fn note_off(&mut self, _offset: usize, _note: u8) {}

    fn midi(&mut self, _offset: usize, msg: [u8; 3]) {
        if msg[0] & 0xF0 == 0xB0 && msg[1] == VARIATION_CC {
            self.next_var = msg[2] & 0x7F;
        }
    }

    fn all_notes_off(&mut self) {
        self.events.push(0, EventKind::AllOff);
    }
}

#[cfg(test)]
mod tests;
