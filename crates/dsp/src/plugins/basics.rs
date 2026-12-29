//! tg-basics: a channel strip. In order: highpass → equalizer → lowpass → compressor →
//! saturation → modulation. Zero latency; realtime-safe (the delay lines are made in `prepare`); at its
//! defaults every section is skipped, so the output is the input bit for bit, and an idle
//! instance costs next to nothing.
//!
//! **Filters** (`highpass`, `lowpass`, travel 0 … 1, 0 open): 12 dB/oct (Butterworth). The
//! highpass from 20 Hz to 2 kHz, the lowpass from 20 kHz down to 200 Hz, both logarithmic.
//!
//! **Equalizer**: up to [`BANDS`] bands, each `bN_on`, `bN_type` (low shelf, bell, high shelf),
//! `bN_freq` (travel 0 … 1 over 20 Hz … 20 kHz, log), `bN_gain` (±18 dB) and `bN_q`. Four on
//! by default: a low shelf, two bells, a high shelf, all at 0 dB (the host keeps three to five
//! on). A band at 0 dB is skipped.
//!
//! **Compressor** (linked, feed-forward, peak): `comp_character` (0 gentle: 2:1, 30 ms attack,
//! 400 ms release, a 12 dB knee … 1 hard: 8:1, 1 ms, 60 ms, 3 dB), `comp_amount` (0 off … 1:
//! the threshold from 0 down to -36 dBFS). `auto_makeup` (on by default) gives back the loudness
//! the compressor took: the makeup is the ratio of the signal's energy before and after it, over
//! a window of [`LOUDNESS_MS`] (the compressor's whole reduction at full scale, [`auto_makeup`],
//! at most). A transient the attack lets through does not hold it down: where makeup would put a
//! sample too high, the gain dips for that peak alone and returns over [`PEAK_RELEASE_MS`]. Too
//! high is more than [`PEAK_LIFT_DB`] above the input's peak (as held: [`HOLD_FALL_DB_S`]), or
//! above both that peak and 0 dBFS. Off, `makeup` (0 … 24 dB) is added as set.
//!
//! **Saturation** (`saturation`, 0 off … 1, appended last): warmth to grit to heavy
//! distortion, its loudness kept (see `sat`). 4× oversampled with no latency; at 0 skipped.
//!
//! **Modulation**: `mod_type` (phaser, flanger, chorus), `mod_rate` (travel 0 … 1: 0.05 … 8 Hz,
//! log), `mod_depth` (0 dry … 1: deepest, half wet). The right channel's sweep runs a quarter
//! cycle behind the left's (quadrature). A change of type crossfades the old into the new over
//! [`SWITCH_MS`].

use crate::biquad::{Biquad, Coeffs, FilterType};
use crate::params::{Params, choice, lin, log, toggle};
use crate::util::{DelayLine, Smoother, flush, frames_in, ms_to_samples, sane_channels, sane_sr, time_coef};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit};

mod sat;

/// Bands the equalizer has (the host keeps [`MIN_BANDS`] … this many on).
pub const BANDS: usize = 5;
pub const MIN_BANDS: usize = 3;
/// The band shapes, as `bN_type` names them.
pub const TYPES: &[&str] = &["low shelf", "bell", "high shelf"];
pub const LOW_SHELF: usize = 0;
pub const BELL: usize = 1;
pub const HIGH_SHELF: usize = 2;
/// The gain's range, dB.
pub const MAX_GAIN: f32 = 18.0;
/// The equalizer's frequency span, Hz.
pub const F_LO: f32 = 20.0;
pub const F_HI: f32 = 20_000.0;
/// The modulation types.
pub const MODS: &[&str] = &["phaser", "flanger", "chorus"];
/// A type change's crossfade, ms.
pub const SWITCH_MS: f32 = 30.0;
/// A section's fade when it comes in or goes (a click otherwise), ms.
pub(crate) const FADE_MS: f32 = 5.0;
/// The deepest threshold, dBFS.
pub const MAX_THRESHOLD: f32 = 36.0;
/// How fast auto makeup's held input peak falls, dB a second.
pub const HOLD_FALL_DB_S: f32 = 6.0;
/// The window auto makeup compares loudness over, ms.
pub const LOUDNESS_MS: f32 = 1000.0;
/// The most auto makeup lifts a peak above the input's own, dB (and never past 0 dBFS).
pub const PEAK_LIFT_DB: f32 = 6.0;
/// How slowly the gain returns after auto makeup held a peak down, ms.
pub const PEAK_RELEASE_MS: f32 = 80.0;

/// Each band's parameter ids: on, type, freq, gain, q.
pub const BAND_IDS: [[&str; 5]; BANDS] = [
    ["b1_on", "b1_type", "b1_freq", "b1_gain", "b1_q"],
    ["b2_on", "b2_type", "b2_freq", "b2_gain", "b2_q"],
    ["b3_on", "b3_type", "b3_freq", "b3_gain", "b3_q"],
    ["b4_on", "b4_type", "b4_freq", "b4_gain", "b4_q"],
    ["b5_on", "b5_type", "b5_freq", "b5_gain", "b5_q"],
];

/// Parameter indices.
const HP: usize = 0;
const LP: usize = 1;
const BAND0: usize = 2;
const CHARACTER: usize = BAND0 + 5 * BANDS;
const AMOUNT: usize = CHARACTER + 1;
const AUTO: usize = CHARACTER + 2;
const MAKEUP: usize = CHARACTER + 3;
const MOD_TYPE: usize = CHARACTER + 4;
const MOD_RATE: usize = CHARACTER + 5;
const MOD_DEPTH: usize = CHARACTER + 6;
/// Appended last: an old project (without it) keeps every other index, and is at 0 (off).
const SATURATION: usize = MOD_DEPTH + 1;
/// How many parameters one instance has (the channel's; the send instance has as many).
pub const CORE: usize = SATURATION + 1;
/// The send instance's parameters: the channel's, their ids under this prefix.
pub const SEND_PREFIX: &str = "send.";
/// The send path's level (`send.level`, dB): at the bottom it is off (silent).
pub const SEND_LEVEL_OFF: f32 = -60.0;
pub const SEND_LEVEL_MAX: f32 = 6.0;
const SEND0: usize = CORE;
const SEND_PRE: usize = 2 * CORE;
const SEND_LEVEL: usize = SEND_PRE + 1;
const SEND_BYPASS: usize = SEND_PRE + 2;

/// The send instance's id of the channel instance's parameter `id` (None: not one of its
/// parameters).
pub fn send_id(id: &str) -> Option<&'static str> {
    let k = BASICS_PARAMS.iter().take(CORE).position(|p| p.id == id)?;
    BASICS_PARAMS.get(SEND0 + k).map(|p| p.id)
}

/// The channel instance's id of the send instance's parameter `id` (None: not one of the send
/// instance's own parameters: `send.pre`, `send.level` and `send.bypass` are the path's).
pub fn channel_id(id: &str) -> Option<&'static str> {
    let k = BASICS_PARAMS.iter().skip(SEND0).take(CORE).position(|p| p.id == id)?;
    BASICS_PARAMS.get(k).map(|p| p.id)
}

/// The parameters: the channel instance's ([`CORE`] of them), then the send instance's (the same,
/// each id prefixed [`SEND_PREFIX`], its name "Send …"), then the send path's own: its
/// tap before the channel fader (`send.pre`), its level there (`send.level`) and its bypass
/// (`send.bypass`). See [`SendPath`].
macro_rules! basics_table {
    ($($ctor:ident($id:literal, $name:literal $(, $arg:expr)*)),* $(,)?) => {
        static BASICS_PARAMS: [ParamInfo; 2 * CORE + 3] = [
            $($ctor($id, $name $(, $arg)*),)*
            $($ctor(concat!("send.", $id), concat!("Send ", $name) $(, $arg)*),)*
            toggle("send.pre", "Send pre fader", false),
            lin("send.level", "Send level", SEND_LEVEL_OFF, SEND_LEVEL_MAX, 0.0, Unit::Db),
            toggle("send.bypass", "Send bypass", false),
        ];
    };
}

basics_table! {
    lin("highpass", "Highpass", 0.0, 1.0, 0.0, Unit::None),
    lin("lowpass", "Lowpass", 0.0, 1.0, 0.0, Unit::None),
    toggle("b1_on", "Band 1", true),
    choice("b1_type", "Band 1 type", TYPES, LOW_SHELF),
    lin("b1_freq", "Band 1 freq", 0.0, 1.0, 0.233, Unit::None),
    lin("b1_gain", "Band 1 gain", -MAX_GAIN, MAX_GAIN, 0.0, Unit::Db),
    log("b1_q", "Band 1 q", 0.3, 8.0, 0.71, Unit::None),
    toggle("b2_on", "Band 2", true),
    choice("b2_type", "Band 2 type", TYPES, BELL),
    lin("b2_freq", "Band 2 freq", 0.0, 1.0, 0.434, Unit::None),
    lin("b2_gain", "Band 2 gain", -MAX_GAIN, MAX_GAIN, 0.0, Unit::Db),
    log("b2_q", "Band 2 q", 0.3, 8.0, 1.0, Unit::None),
    toggle("b3_on", "Band 3", true),
    choice("b3_type", "Band 3 type", TYPES, BELL),
    lin("b3_freq", "Band 3 freq", 0.0, 1.0, 0.699, Unit::None),
    lin("b3_gain", "Band 3 gain", -MAX_GAIN, MAX_GAIN, 0.0, Unit::Db),
    log("b3_q", "Band 3 q", 0.3, 8.0, 1.0, Unit::None),
    toggle("b4_on", "Band 4", true),
    choice("b4_type", "Band 4 type", TYPES, HIGH_SHELF),
    lin("b4_freq", "Band 4 freq", 0.0, 1.0, 0.867, Unit::None),
    lin("b4_gain", "Band 4 gain", -MAX_GAIN, MAX_GAIN, 0.0, Unit::Db),
    log("b4_q", "Band 4 q", 0.3, 8.0, 0.71, Unit::None),
    toggle("b5_on", "Band 5", false),
    choice("b5_type", "Band 5 type", TYPES, BELL),
    lin("b5_freq", "Band 5 freq", 0.0, 1.0, 0.566, Unit::None),
    lin("b5_gain", "Band 5 gain", -MAX_GAIN, MAX_GAIN, 0.0, Unit::Db),
    log("b5_q", "Band 5 q", 0.3, 8.0, 1.0, Unit::None),
    lin("comp_character", "Character", 0.0, 1.0, 0.5, Unit::None),
    lin("comp_amount", "Amount", 0.0, 1.0, 0.0, Unit::None),
    toggle("auto_makeup", "Auto makeup", true),
    lin("makeup", "Makeup", 0.0, 24.0, 0.0, Unit::Db),
    choice("mod_type", "Modulation", MODS, 2),
    lin("mod_rate", "Rate", 0.0, 1.0, 0.45, Unit::None),
    lin("mod_depth", "Depth", 0.0, 1.0, 0.0, Unit::None),
    lin("saturation", "Saturation", 0.0, 1.0, 0.0, Unit::None),
}

pub static BASICS_INFO: PluginInfo = PluginInfo {
    id: "tg-basics",
    name: "tg-basics",
    short_name: "basics",
    category: Category::Eq,
    params: &BASICS_PARAMS,
    is_instrument: false,
    audiosuite: false,
};

/// The highpass's corner for its travel (0 open: none).
pub fn highpass_hz(t: f32) -> f32 {
    20.0 * 100f32.powf(t.clamp(0.0, 1.0))
}

/// The lowpass's corner for its travel (0 open: none).
pub fn lowpass_hz(t: f32) -> f32 {
    20_000.0 * 0.01f32.powf(t.clamp(0.0, 1.0))
}

/// A band's frequency for its travel.
pub fn band_hz(t: f32) -> f32 {
    F_LO * (F_HI / F_LO).powf(t.clamp(0.0, 1.0))
}

/// The travel for a band's frequency (the inverse of [`band_hz`]).
pub fn band_travel(hz: f32) -> f32 {
    ((hz.max(F_LO) / F_LO).ln() / (F_HI / F_LO).ln()).clamp(0.0, 1.0)
}

/// The modulation's rate (Hz) for its travel.
pub fn rate_hz(t: f32) -> f32 {
    0.05 * 160f32.powf(t.clamp(0.0, 1.0))
}

/// The compressor's character for travel `x`: ratio, attack (ms), release (ms), knee (dB).
pub fn character(x: f32) -> (f32, f32, f32, f32) {
    let x = x.clamp(0.0, 1.0);
    (2.0 * 4f32.powf(x), 30.0 * (1.0f32 / 30.0).powf(x), 400.0 * (60.0f32 / 400.0).powf(x), 12.0 - 9.0 * x)
}

/// The threshold (dBFS) for amount `y`.
pub fn threshold(y: f32) -> f32 {
    -MAX_THRESHOLD * y.clamp(0.0, 1.0)
}

/// The static reduction (dB, positive) of a level `l` (dBFS) above threshold `t`.
pub fn reduction(l: f32, t: f32, ratio: f32, knee: f32) -> f32 {
    let slope = 1.0 - 1.0 / ratio.max(1.0);
    let over = l - t;
    if knee > 0.0 && over.abs() <= knee / 2.0 {
        slope * (over + knee / 2.0).powi(2) / (2.0 * knee)
    } else if over > 0.0 {
        slope * over
    } else {
        0.0
    }
}

/// The most auto makeup gives (dB) for character `x` and amount `y`: what the compressor takes
/// from a full-scale input.
pub fn auto_makeup(x: f32, y: f32) -> f32 {
    if y <= 0.0 {
        return 0.0;
    }
    let (ratio, _, _, knee) = character(x);
    reduction(0.0, threshold(y), ratio, knee)
}

/// A band as its parameters set it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub on: bool,
    pub kind: usize,
    pub hz: f32,
    pub gain: f32,
    pub q: f32,
}

impl Band {
    pub fn of(get: &impl Fn(&str) -> f32, n: usize) -> Band {
        let ids = BAND_IDS[n];
        Band {
            on: get(ids[0]) >= 0.5,
            kind: (get(ids[1]).round().max(0.0) as usize).min(TYPES.len() - 1),
            hz: band_hz(get(ids[2])),
            gain: get(ids[3]).clamp(-MAX_GAIN, MAX_GAIN),
            q: get(ids[4]).clamp(0.3, 8.0),
        }
    }

    /// Whether it changes the sound.
    pub fn sounds(&self) -> bool {
        self.on && self.gain.abs() >= 0.01
    }

    pub fn coeffs(&self, sr: f32) -> Coeffs {
        let kind = match self.kind {
            LOW_SHELF => FilterType::LowShelf,
            HIGH_SHELF => FilterType::HighShelf,
            _ => FilterType::Peak,
        };
        Coeffs::design(kind, self.hz.min(0.45 * sr), self.q, self.gain, sr)
    }
}

/// The filters' and equalizer's response (dB) at `freqs`, from the parameters `get` reads.
pub fn response_db(get: impl Fn(&str) -> f32, freqs: &[f32], sr: f32) -> Vec<f32> {
    let mut parts: Vec<Coeffs> = Vec::new();
    let (hp, lp) = (get("highpass"), get("lowpass"));
    if hp > 0.0 {
        parts.push(Coeffs::design(FilterType::HighPass, highpass_hz(hp), std::f32::consts::FRAC_1_SQRT_2, 0.0, sr));
    }
    if lp > 0.0 {
        parts.push(Coeffs::design(FilterType::LowPass, lowpass_hz(lp).min(0.45 * sr), std::f32::consts::FRAC_1_SQRT_2, 0.0, sr));
    }
    for n in 0..BANDS {
        let b = Band::of(&get, n);
        if b.sounds() {
            parts.push(b.coeffs(sr));
        }
    }
    freqs.iter().map(|f| parts.iter().map(|c| c.magnitude_db(*f, sr)).sum()).collect()
}

/// What the instance shows: the compressor's reduction now (dB, positive) and the makeup it
/// adds (auto or set).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BasicsReading {
    pub gr_db: f32,
    pub makeup_db: f32,
}

/// A section's way in and out: the share of its own output (0 dry … 1 its own), ramped.
/// (Also the drum sampler's per-pad filters'.)
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Fade {
    pub(crate) mix: f32,
    pub(crate) on: bool,
}

impl Fade {
    /// Whether to run at all.
    pub(crate) fn running(&self) -> bool {
        self.on || self.mix > 0.0
    }

    #[inline]
    pub(crate) fn next(&mut self, step: f32) -> f32 {
        self.mix = if self.on { (self.mix + step).min(1.0) } else { (self.mix - step).max(0.0) };
        self.mix
    }
}

/// A modulation engine's state, per channel.
#[derive(Clone, Default)]
struct ModState {
    line: [DelayLine; 2],
    ap: [[f32; 4]; 2],
    fb: [f32; 2],
}

impl ModState {
    fn clear(&mut self) {
        self.line.iter_mut().for_each(DelayLine::clear);
        self.ap = [[0.0; 4]; 2];
        self.fb = [0.0; 2];
    }
}

/// tg-basics' second instance, on the send path (tangents fork): what the mixer reads before it
/// taps a channel's sends (see [`crate::Plugin::send_path`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SendPath {
    /// The sends are fed from before the channel fader (else after it).
    pub pre: bool,
    /// The feed's level before the sends (linear; used before the fader only).
    pub gain: f32,
    /// The send instance has something to do (not at its defaults, or settling; not bypassed,
    /// or fading out): [`crate::Plugin::process_send`] changes the feed. Otherwise it would leave
    /// it bit for bit as it is, and is not called.
    pub run: bool,
    /// The send instance's compressor.
    pub reading: BasicsReading,
}

pub struct Basics {
    p: Params,
    /// The send path's instance (tangents fork), set from the `send.` parameters; its own has
    /// none. Its bypass' crossfade, and the dry feed kept for it.
    send: Option<Box<Basics>>,
    send_on: Fade,
    dry: Vec<Vec<f32>>,
    sat: sat::Saturation,
    sr: f32,
    ch: usize,
    hp: [Biquad; 2],
    lp: [Biquad; 2],
    hp_fade: Fade,
    lp_fade: Fade,
    eq: [[Biquad; 2]; BANDS],
    eq_fade: [Fade; BANDS],
    fade_step: f32,
    // Compressor.
    comp_on: bool,
    gr: f32,
    env: f32,
    att: f32,
    rel: f32,
    ratio: f32,
    knee: f32,
    thresh: f32,
    makeup: f32,
    auto: bool,
    /// Auto makeup (all linear): the energies before and after the compressor, the makeup it
    /// gives now and the most it may, the input's held peak, how far above it a peak may go,
    /// and the gain that keeps peaks under that.
    e_in: f32,
    e_out: f32,
    made: f32,
    most: f32,
    hold: f32,
    lift: f32,
    dip: f32,
    window: f32,
    fall: f32,
    back: f32,
    // Modulation.
    depth: Smoother,
    kind: usize,
    old: Option<(usize, u32)>,
    switch_len: u32,
    engines: [ModState; 3],
    phase: f32,
    reading: BasicsReading,
}

impl Default for Basics {
    fn default() -> Self {
        Self::new()
    }
}

impl Basics {
    pub fn new() -> Basics {
        let mut b = Basics::bare();
        b.send = Some(Box::new(Basics::bare()));
        b
    }

    /// An instance without a send instance of its own (the send instance itself).
    fn bare() -> Basics {
        let mut b = Basics {
            p: Params::new(&BASICS_PARAMS),
            send: None,
            send_on: Fade { mix: 1.0, on: true },
            dry: Vec::new(),
            sat: sat::Saturation::default(),
            sr: 48_000.0,
            ch: 2,
            hp: [Biquad::default(); 2],
            lp: [Biquad::default(); 2],
            hp_fade: Fade::default(),
            lp_fade: Fade::default(),
            eq: [[Biquad::default(); 2]; BANDS],
            eq_fade: [Fade::default(); BANDS],
            fade_step: 1.0,
            comp_on: false,
            gr: 0.0,
            env: 0.0,
            att: 0.0,
            rel: 0.0,
            ratio: 2.0,
            knee: 6.0,
            thresh: 0.0,
            makeup: 0.0,
            auto: true,
            e_in: 0.0,
            e_out: 0.0,
            made: 1.0,
            most: 1.0,
            hold: 0.0,
            lift: 1.0,
            dip: 1.0,
            window: 0.0,
            fall: 0.0,
            back: 0.0,
            depth: Smoother::new(0.0),
            kind: 2,
            old: None,
            switch_len: 1,
            engines: [ModState::default(), ModState::default(), ModState::default()],
            phase: 0.0,
            reading: BasicsReading::default(),
        };
        b.update();
        b
    }

    pub fn reading(&self) -> BasicsReading {
        self.reading
    }

    /// At its defaults and settled: `process` would leave the signal as it is, bit for bit (every
    /// section skipped).
    pub fn neutral(&self) -> bool {
        !self.hp_fade.running()
            && !self.lp_fade.running()
            && self.eq_fade.iter().all(|f| !f.running())
            && !self.comp_on
            && self.sat.off()
            && self.depth.value() <= 0.0
            && !self.depth.settling()
    }

    /// The send path's own parameters changed: its bypass. While the send instance is idle there
    /// is nothing to fade.
    fn send_update(&mut self) {
        self.send_on.on = !self.p.on(SEND_BYPASS);
        if self.send.as_ref().is_none_or(|s| s.neutral()) {
            self.send_on.mix = if self.send_on.on { 1.0 } else { 0.0 };
        }
    }

    fn update(&mut self) {
        let sr = self.sr;
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let (hp, lp) = (self.p.v(HP), self.p.v(LP));
        let hp_on = hp > 0.0;
        if hp_on && !self.hp_fade.running() {
            self.hp.iter_mut().for_each(Biquad::reset);
        }
        self.hp_fade.on = hp_on;
        if hp_on {
            self.hp.iter_mut().for_each(|f| f.set(FilterType::HighPass, highpass_hz(hp), q, 0.0, sr));
        }
        let lp_on = lp > 0.0;
        if lp_on && !self.lp_fade.running() {
            self.lp.iter_mut().for_each(Biquad::reset);
        }
        self.lp_fade.on = lp_on;
        if lp_on {
            self.lp.iter_mut().for_each(|f| f.set(FilterType::LowPass, lowpass_hz(lp).min(0.45 * sr), q, 0.0, sr));
        }
        let p = &self.p;
        let get = |id: &str| p.get(id).unwrap_or(0.0);
        for n in 0..BANDS {
            let b = Band::of(&get, n);
            let fade = &mut self.eq_fade[n];
            if b.sounds() {
                if !fade.running() {
                    self.eq[n].iter_mut().for_each(Biquad::reset);
                }
                let c = b.coeffs(sr);
                self.eq[n].iter_mut().for_each(|f| f.coeffs = c);
            }
            fade.on = b.sounds();
        }
        // Compressor.
        let (ratio, att, rel, knee) = character(self.p.v(CHARACTER));
        let amount = self.p.v(AMOUNT);
        self.comp_on = amount > 0.0;
        if !self.comp_on {
            self.gr = 0.0;
            self.env = 0.0;
            self.release_makeup();
        }
        self.ratio = ratio;
        self.knee = knee;
        self.fall = 10f32.powf(-HOLD_FALL_DB_S / (20.0 * sr));
        self.window = 1.0 - time_coef(LOUDNESS_MS, sr);
        self.lift = 10f32.powf(PEAK_LIFT_DB / 20.0);
        self.back = time_coef(PEAK_RELEASE_MS, sr);
        self.att = time_coef(att, sr);
        self.rel = time_coef(rel, sr);
        self.thresh = threshold(amount);
        self.auto = self.p.on(AUTO);
        self.makeup = if self.auto { auto_makeup(self.p.v(CHARACTER), amount) } else { self.p.v(MAKEUP) };
        self.most = 10f32.powf(auto_makeup(self.p.v(CHARACTER), amount) / 20.0);
        // Modulation.
        let kind = self.p.choice(MOD_TYPE).min(MODS.len() - 1);
        if kind != self.kind {
            let running = self.depth.value() > 0.0 || self.depth.settling();
            if running {
                self.engines[kind].clear();
                self.old = Some((self.kind, 0));
            }
            self.kind = kind;
        }
        self.depth.set(self.p.v(MOD_DEPTH));
        self.sat.set(self.p.v(SATURATION));
    }

    /// The compressor's gain for a block's sample of linked peak `peak`.
    #[inline]
    fn comp(&mut self, peak: f32) -> f32 {
        // The level: up at the attack, down at the release; the reduction is its curve's.
        let k = if peak > self.env { self.att } else { self.rel };
        self.env = flush(peak + (self.env - peak) * k);
        let e = if self.env > 1e-9 { 20.0 * self.env.log10() } else { -180.0 };
        self.gr = reduction(e, self.thresh, self.ratio, self.knee);
        if !self.auto {
            return 10f32.powf((self.makeup - self.gr) / 20.0);
        }
        let g = 10f32.powf(-self.gr / 20.0);
        // The makeup: what the compressor took from the signal's energy. Held in silence.
        let x = peak.min(1e6);
        self.e_in = flush(self.e_in + (x * x - self.e_in) * self.window);
        self.e_out = flush(self.e_out + (x * g * x * g - self.e_out) * self.window);
        if self.e_in > 1e-12 && self.e_out > 0.0 {
            self.made = (self.e_in / self.e_out).sqrt();
        }
        self.made = self.made.clamp(1.0, self.most);
        // A peak the attack let through: down to the ceiling at once, back slowly.
        self.hold = flush(peak.max(self.hold * self.fall));
        let ceiling = (self.hold * self.lift).min(1.0).max(self.hold);
        let up = g * self.made;
        self.dip = 1.0 - (1.0 - self.dip) * self.back;
        if peak * up * self.dip > ceiling {
            self.dip = ceiling / (peak * up);
        }
        up * self.dip
    }

    fn release_makeup(&mut self) {
        self.e_in = 0.0;
        self.e_out = 0.0;
        self.made = 1.0;
        self.hold = 0.0;
        self.dip = 1.0;
    }

    /// Engine `kind`'s wet output for channel `c` at sweep `s` (-1 … 1), depth `d`.
    #[inline]
    fn engine(&mut self, kind: usize, c: usize, x: f32, s: f32, d: f32) -> f32 {
        let sr = self.sr;
        let e = &mut self.engines[kind];
        match kind {
            // Phaser: four first-order allpasses swept 200 Hz … 3.2 kHz, some feedback.
            0 => {
                let hz = 200.0 * 16f32.powf(0.5 + 0.5 * s);
                phaser(&mut e.ap[c], &mut e.fb[c], x, hz, 0.5 * d, sr)
            }
            // Flanger: 0.5 … 4 ms, feedback with depth.
            1 => {
                let ms = 0.5 + 3.5 * (0.5 + 0.5 * s);
                let y = e.line[c].read_cubic(ms_to_samples(ms, sr));
                e.line[c].push(flush(x + 0.6 * d * y));
                y
            }
            // Chorus: 8 … 20 ms.
            _ => {
                let ms = 14.0 + 6.0 * s;
                let y = e.line[c].read_cubic(ms_to_samples(ms, sr));
                e.line[c].push(x);
                y
            }
        }
    }
}

/// One sample through a phaser (tg-basics' and tg-chop's): four first-order allpasses `ap`
/// with their corner at `hz`, `feedback` of the last one's output `fb` fed back into the
/// first. The wet signal alone: mixed half and half with the dry, its notches are deepest.
#[inline]
pub(crate) fn phaser(ap: &mut [f32; 4], fb: &mut f32, x: f32, hz: f32, feedback: f32, sr: f32) -> f32 {
    let t = (std::f32::consts::PI * hz.min(0.45 * sr) / sr).tan();
    let a = (t - 1.0) / (t + 1.0);
    let mut y = x + feedback * *fb;
    for z in ap.iter_mut() {
        let out = a * y + *z;
        *z = flush(y - a * out);
        y = out;
    }
    *fb = flush(y);
    y
}

impl Plugin for Basics {
    fn info(&self) -> &'static PluginInfo {
        &BASICS_INFO
    }

    /// A channel instance's parameter updates it; a send instance's (`send.`) goes on to the send
    /// instance as its own; the send path's are kept here.
    fn set_param(&mut self, id: &str, value: f32) -> bool {
        let Some(i) = self.p.set(id, value) else { return false };
        if i < SEND0 {
            self.update();
        } else if i < SEND_PRE {
            let v = self.p.v(i);
            if let (Some(s), Some(own)) = (self.send.as_deref_mut(), BASICS_PARAMS.get(i - SEND0)) {
                s.set_param(own.id, v);
            }
            self.send_update();
        } else {
            self.send_update();
        }
        true
    }

    fn param(&self, id: &str) -> Option<f32> {
        self.p.get(id)
    }

    fn prepare(&mut self, sample_rate: f32, max_block: usize, channels: usize) {
        if let Some(s) = self.send.as_deref_mut() {
            s.prepare(sample_rate, max_block, channels);
            self.dry = vec![vec![0.0; max_block.max(1)]; 2];
        }
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        let max = ms_to_samples(30.0, self.sr) as usize + 8;
        for e in &mut self.engines {
            e.line.iter_mut().for_each(|l| l.allocate(max));
        }
        self.fade_step = 1.0 / ms_to_samples(FADE_MS, self.sr).max(1.0);
        self.switch_len = ms_to_samples(SWITCH_MS, self.sr).max(1.0) as u32;
        self.depth.set_time(20.0, self.sr);
        self.sat.prepare(self.sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        if let Some(s) = self.send.as_deref_mut() {
            s.reset();
        }
        self.send_on.mix = if self.send_on.on { 1.0 } else { 0.0 };
        self.hp.iter_mut().chain(self.lp.iter_mut()).for_each(Biquad::reset);
        self.eq.iter_mut().flatten().for_each(Biquad::reset);
        self.hp_fade.mix = if self.hp_fade.on { 1.0 } else { 0.0 };
        self.lp_fade.mix = if self.lp_fade.on { 1.0 } else { 0.0 };
        for f in &mut self.eq_fade {
            f.mix = if f.on { 1.0 } else { 0.0 };
        }
        self.gr = 0.0;
        self.env = 0.0;
        self.release_makeup();
        self.engines.iter_mut().for_each(ModState::clear);
        self.old = None;
        self.phase = 0.0;
        self.depth.snap();
        self.sat.reset();
        self.reading = BasicsReading { gr_db: 0.0, makeup_db: if self.auto { 0.0 } else { self.makeup } };
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len()).min(2);
        if ch == 0 {
            return;
        }
        let frames = frames_in(io, frames, ch);
        let step = self.fade_step;
        // Filters and equalizer, each section over the block.
        let mut sections: [(Option<usize>, bool); BANDS + 2] = [(None, false); BANDS + 2];
        sections[0] = (None, self.hp_fade.running());
        for (n, s) in sections.iter_mut().enumerate().skip(1).take(BANDS) {
            *s = (Some(n - 1), self.eq_fade[n - 1].running());
        }
        sections[BANDS + 1] = (None, self.lp_fade.running());
        for (k, (band, run)) in sections.into_iter().enumerate() {
            if !run {
                continue;
            }
            for n in 0..frames {
                let fade = match (k, band) {
                    (0, _) => &mut self.hp_fade,
                    (_, Some(b)) => &mut self.eq_fade[b],
                    _ => &mut self.lp_fade,
                };
                let m = fade.next(step);
                for (c, buf) in io.iter_mut().take(ch).enumerate() {
                    let x = buf[n];
                    let f = match (k, band) {
                        (0, _) => &mut self.hp[c],
                        (_, Some(b)) => &mut self.eq[b][c],
                        _ => &mut self.lp[c],
                    };
                    let y = f.process_sample(x);
                    buf[n] = if m >= 1.0 { y } else { x + (y - x) * m };
                }
            }
        }
        // Compressor.
        let mut deepest = 0.0f32;
        if self.comp_on {
            for n in 0..frames {
                let peak = io.iter().take(ch).map(|b| b[n].abs()).fold(0.0f32, f32::max);
                let g = self.comp(if peak.is_finite() { peak } else { 0.0 });
                deepest = deepest.max(self.gr);
                for buf in io.iter_mut().take(ch) {
                    buf[n] *= g;
                }
            }
        }
        self.reading = BasicsReading {
            gr_db: if self.comp_on { deepest } else { 0.0 },
            makeup_db: match (self.comp_on, self.auto) {
                (false, _) => 0.0,
                (true, true) => 20.0 * self.made.log10(),
                (true, false) => self.makeup,
            },
        };
        // Saturation (skipped at 0: the signal untouched).
        self.sat.process(io, frames, ch);
        // Modulation.
        if self.depth.value() <= 0.0 && !self.depth.settling() {
            self.old = None;
            return;
        }
        let inc = rate_hz(self.p.v(MOD_RATE)) / self.sr;
        for n in 0..frames {
            let d = self.depth.next();
            self.phase += inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            // The fade from the old type into the new: 0 … 1.
            let switch = self.old.map(|(k, at)| (k, (at as f32 / self.switch_len as f32).min(1.0)));
            for (c, buf) in io.iter_mut().take(ch).enumerate() {
                let x = buf[n];
                let s = ((self.phase + 0.25 * c as f32) * std::f32::consts::TAU).sin();
                let mut wet = self.engine(self.kind, c, x, s, d);
                if let Some((old, u)) = switch {
                    let was = self.engine(old, c, x, s, d);
                    wet = was + (wet - was) * u;
                }
                let mix = 0.5 * d;
                buf[n] = x + (wet - x) * mix;
            }
            if let Some((k, at)) = self.old {
                self.old = (at + 1 < self.switch_len).then_some((k, at + 1));
            }
        }
        if self.depth.value() <= 0.0 {
            self.engines.iter_mut().for_each(ModState::clear);
        }
    }

    fn gain_reduction_db(&self) -> f32 {
        self.reading.gr_db
    }

    fn basics_reading(&self) -> Option<BasicsReading> {
        Some(self.reading)
    }

    fn send_path(&self) -> Option<SendPath> {
        let s = self.send.as_deref()?;
        let level = self.p.v(SEND_LEVEL);
        let run = self.send_on.running() && !s.neutral();
        Some(SendPath {
            pre: self.p.on(SEND_PRE),
            gain: if level <= SEND_LEVEL_OFF { 0.0 } else { 10f32.powf(level / 20.0) },
            run,
            reading: if run { s.reading } else { BasicsReading::default() },
        })
    }

    fn process_send(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let Some(s) = self.send.as_deref_mut() else { return };
        if !self.send_on.running() || s.neutral() {
            return;
        }
        let ch = self.ch.min(io.len()).min(2);
        let frames = frames_in(io, frames, ch).min(self.dry.first().map_or(0, Vec::len));
        if self.send_on.on && self.send_on.mix >= 1.0 {
            s.process(io, frames);
            return;
        }
        // Its bypass switched: the dry feed and the send instance's crossfade.
        for (d, x) in self.dry.iter_mut().zip(io.iter()).take(ch) {
            d[..frames].copy_from_slice(&x[..frames]);
        }
        s.process(io, frames);
        for n in 0..frames {
            let m = self.send_on.next(self.fade_step);
            for (buf, d) in io.iter_mut().zip(self.dry.iter()).take(ch) {
                buf[n] = d[n] + (buf[n] - d[n]) * m;
            }
        }
    }
}

#[cfg(test)]
mod tests;
