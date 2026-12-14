//! tg-sunnnnnnn: a 150-watt all-tube guitar head of the late sixties, modelled stage by stage
//! from its topology (our own circuit-inspired model, not a copy of any measured amp or any other
//! program), with a speaker and microphone after it and a condition from mint to trash.
//!
//! **The signal path**, every nonlinear stage at four times the host rate (see `os`):
//!
//! 1. **Input**: two channels, normal and brite, jumpered (both hear the guitar). Each channel's
//!    first triode is the same (one stage computed for both): gain 35, its plate swinging softly
//!    towards cutoff and harder into grid conduction (asymmetric: even harmonics when pushed),
//!    a Miller roll-off at 20 kHz, a coupling cap (12 Hz).
//! 2. **The volumes**: an audio-taper pot each (1 MΩ). The brite pot has a treble-bypass cap
//!    (assumed 120 pF) across its upper leg: turned down, the highs pass round it, so the brite
//!    channel is much brighter low and evens out towards full. Its response is the pot divider's
//!    own (a shelf whose zero and pole follow the knob). The two meet through mixing resistors
//!    (each about a third of its level), as jumpered channels do.
//! 3. **The second triode**: gain 30, the same curve, a Miller roll-off (10 kHz: the volume
//!    pots' impedance into its input capacitance), a coupling cap.
//! 4. **The tone stack**: the passive bass / mid / treble network, solved from its parts (see
//!    `stack`: the parts are assumed values), recomputed as the knobs glide.
//! 5. **The phase inverter**: a long-tailed pair: gain into the output tubes' grids, soft
//!    symmetric clipping (a little asymmetric), coupling caps (8 Hz) into the grids. The global
//!    negative feedback from the speaker winding comes back to it.
//! 6. **The output stage**: four 6550-type tubes in ultralinear push-pull, as one pair. Each
//!    side's plate current is a smooth 3/2-power law of its grid voltage above cutoff (the
//!    onset rounded, so class AB's crossover is gentle when biased warm), idling at a quarter of
//!    the bias; the pair's difference drives the transformer. Grid current past 0 V clamps the
//!    grids and charges their coupling caps: the bias shifts colder for a moment after hard
//!    drive (more crossover, a sputter on the decay). The plates saturate softly against the
//!    supply.
//! 7. **The supply**: solid-state rectification, so little sag of its own; the transformer and
//!    caps droop under load (by `condition`: 6 … 32 % at full load) and recover (60 … 440 ms):
//!    the headroom follows, so hard playing compresses and blooms back.
//! 8. **The output transformer**: very large, so its core saturates only on loud low notes (a
//!    leaky integral of the voltage stands for the flux; past its knee the low end gives way);
//!    a 22 Hz low cut and a 24 kHz top.
//! 9. **Feedback and presence**: the transformer's output comes back to the phase inverter
//!    (loop gain under one at every frequency: stable whatever the settings). `presence` shunts
//!    the feedback's highs (a 2.2 kHz high-pass taken out of it), so the highs get less
//!    feedback and more gain: up to about +4 dB above a few kilohertz.
//! 10. **The speaker and mic** (see `cab`), then **master**: the original has no master volume;
//!     here `master` is a level after the power stage, so the power amp can be driven hard at
//!     any loudness. At 0 it is silent.
//!
//! **Condition** (see `wear`): sag, tube mismatch and drift, tone drift, hum and hiss, and from
//! 0.6 up dirty pots and microphonics. All of it follows the timeline position and the
//! instance's `serial` (its seed), so a bounce sounds as the live transport does. The noise is
//! only there while the amp is played: two seconds after the input falls silent it fades out
//! (half a second), so a silent track stays silent and a bounce's tail ends.
//!
//! **Stereo**: a guitar amp is mono. When both channels carry the same signal the amp runs once
//! and both get its output; when they differ, each runs its own amp, the supply (and so the
//! sag) shared.
//!
//! Zero latency (IIR oversampling). The process allocates nothing; denormals are flushed in
//! every state; inputs that are not finite count as silence.

mod cab;
mod os;
pub mod stack;
mod wear;

pub use cab::{CABS, OFF, response_db as cab_response_db};
pub use wear::ROUGH_FROM;

use crate::params::{Params, choice, lin, param_plumbing};
use crate::util::{Smoother, flush, frames_in, sane_channels, sane_sr, time_coef};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Transport, Unit};
use os::{FACTOR, Oversampler};
use stack::{Knobs, Stack};
use wear::{Ring, Wear};

/// The parameters, in their table's order.
const MASTER: usize = 0;
const NORMAL: usize = 1;
const BRITE: usize = 2;
const BASS: usize = 3;
const MID: usize = 4;
const TREBLE: usize = 5;
const PRESENCE: usize = 6;
const CONDITION: usize = 7;
const CAB: usize = 8;
const SERIAL: usize = 9;

static PARAMS: [ParamInfo; 10] = [
    lin("master", "Master", 0.0, 1.0, 0.6, Unit::None),
    lin("normal", "Normal", 0.0, 1.0, 0.5, Unit::None),
    lin("brite", "Brite", 0.0, 1.0, 0.25, Unit::None),
    lin("bass", "Bass", 0.0, 1.0, 0.5, Unit::None),
    lin("mid", "Mid", 0.0, 1.0, 0.5, Unit::None),
    lin("treble", "Treble", 0.0, 1.0, 0.5, Unit::None),
    lin("presence", "Presence", 0.0, 1.0, 0.4, Unit::None),
    lin("condition", "Condition", 0.0, 1.0, 0.2, Unit::None),
    choice("cab", "Speaker", &CABS, 0),
    lin("serial", "Serial", 0.0, 9999.0, 0.0, Unit::None),
];

pub static SUNNNNNNN_INFO: PluginInfo = PluginInfo {
    id: "tg-sunnnnnnn",
    name: "tg-sunnnnnnn",
    short_name: "tg-amp",
    category: Category::Harmonic,
    params: &PARAMS,
    is_instrument: false,
    audiosuite: true,
};

/// Input level: full scale is this many volts at the first grid.
const IN_VOLTS: f32 = 2.0;
/// The triodes: gain, plate swing towards cutoff and into conduction (volts).
const V1_GAIN: f32 = 35.0;
const V2_GAIN: f32 = 30.0;
const TRIODE_UP: f32 = 85.0;
const TRIODE_DOWN: f32 = 55.0;
/// Each channel's share at the mixing node.
const MIX: f32 = 0.35;
/// The brite pot's treble-bypass cap and the volume pots (farads, ohms).
const BRITE_CAP: f32 = 120e-12;
const VOLUME_POT: f32 = 1e6;
/// The phase inverter: volts in to grid drive out (in units of the output tubes' bias), its
/// clipping and its asymmetry.
const PI_GAIN: f32 = 0.09;
const PI_MAX: f32 = 2.6;
const PI_TILT: f32 = 0.04;
/// The output tubes (grid drive in units of the bias voltage): the idle point above cutoff,
/// the onset's rounding, where the grids conduct, the plates' saturation.
const IDLE: f32 = 0.25;
const ONSET: f32 = 0.08;
const GRID: f32 = 1.25;
const PLATE: f32 = 0.7;
/// Grid current's charge of the bias (per unit past the grid, per oversampled sample), its
/// most, how much it cools the idle point, and its recovery (ms).
const CHARGE: f32 = 0.002;
const SHIFT_MAX: f32 = 0.6;
const SHIFT_COOL: f32 = 0.5;
const SHIFT_MS: f32 = 120.0;
/// Global feedback (loop gain stays under one: the output stage's slope is under 1.8).
const BETA: f32 = 0.45;
const PRESENCE_HZ: f32 = 2200.0;
const PRESENCE_MAX: f32 = 0.9;
/// The output transformer: the flux's integration corner, its scale and knee, the low cut and
/// the top.
const FLUX_HZ: f32 = 12.0;
const FLUX_SCALE: f32 = 2.5;
const OT_LOW_HZ: f32 = 22.0;
const OT_TOP_HZ: f32 = 24_000.0;
/// The power stage's output to full scale.
const OUT_SCALE: f32 = 1.0 / PLATE;
/// The sag's droop time (ms).
const SAG_ATTACK_MS: f32 = 8.0;
/// Master: travel 1 is this many dB, travel 0 silence (the last 2 % fades).
const MASTER_TOP_DB: f32 = 6.0;
const MASTER_SPAN_DB: f32 = 42.0;
/// The amp wakes when the input passes this, and its noise lasts this long after (s), fading
/// out over the next half second.
const WAKE_LEVEL: f32 = 3e-5;
const AWAKE_S: f32 = 2.0;
const SLEEP_MS: f32 = 500.0;
/// Coefficients are refreshed every this many host samples (and the wear's slow state).
const SUB: usize = 16;
const SLOW_EVERY: usize = 64;
/// Dirty-pot chunks (samples).
const CHUNK: usize = 64;

/// The output level for `master` travel.
pub fn master_gain(t: f32) -> f32 {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.5 };
    let db = MASTER_TOP_DB - MASTER_SPAN_DB * (1.0 - t);
    10f32.powf(db / 20.0) * (t / 0.02).min(1.0)
}

/// The master's level in dB ("-inf" at 0).
pub fn master_db(t: f32) -> Option<f32> {
    (t > 0.0).then(|| MASTER_TOP_DB - MASTER_SPAN_DB * (1.0 - t.clamp(0.0, 1.0)))
}

/// A smooth positive part: `max(0, u)` with its corner rounded over about `ONSET`.
#[inline]
fn onset(u: f32) -> f32 {
    0.5 * (u + (u * u + ONSET * ONSET).sqrt())
}

/// An output tube's plate current for grid drive `u` (above cutoff, in bias units).
#[inline]
fn plate(u: f32) -> f32 {
    let r = onset(u);
    r * r.sqrt()
}

/// A soft clip with a firm knee: `x / (1 + x⁴)^¼`.
#[inline]
fn firm(x: f32) -> f32 {
    let x2 = x * x;
    x / (1.0 + x2 * x2).sqrt().sqrt()
}

/// A hard-kneed clip: `x / (1 + x⁸)^⅛`.
#[inline]
fn hard(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    x / (1.0 + x4 * x4).sqrt().sqrt().sqrt()
}

/// A gentle soft clip: `x / √(1 + x²)`.
#[inline]
fn gentle(x: f32) -> f32 {
    x / (1.0 + x * x).sqrt()
}

/// A triode stage's plate swing for grid drive `v` (volts times its gain): soft towards
/// cutoff, firmer into grid conduction.
#[inline]
fn triode(v: f32) -> f32 {
    if v >= 0.0 { TRIODE_UP * firm(v / TRIODE_UP) } else { TRIODE_DOWN * firm(v / TRIODE_DOWN) }
}

/// The output pair's transfer for grid drive `p` (no feedback, no bias shift): what the panel
/// draws. `headroom` 1 as designed.
pub fn power_curve(p: f32, headroom: f32) -> f32 {
    let idle = plate(IDLE);
    let d = (plate(IDLE + p) - idle) - (plate(IDLE - p) - idle);
    let h = PLATE * headroom.max(0.1);
    h * hard(d / h) * OUT_SCALE
}

/// How hard the volumes drive the output stage: the grid drive (bias units) a guitar's
/// typical peak (-12 dBFS) at 1 kHz reaches, before clipping (the panel's curve).
pub fn drive_at(normal: f32, brite: f32) -> f32 {
    let x = 0.25 * IN_VOLTS * V1_GAIN;
    let n = stack::audio_taper(f64::from(normal)) as f32;
    let b = stack::audio_taper(f64::from(brite)) as f32;
    // The brite channel at 1 kHz: its pot divider with the cap's lift.
    let (tau1, tau2) = brite_taus(b);
    let w = std::f32::consts::TAU * 1000.0;
    let lift = ((1.0 + (w * tau1).powi(2)) / (1.0 + (w * tau2).powi(2))).sqrt();
    let m = MIX * x * (n + b * lift);
    // The stack's loss at noon near 1 kHz is about -17 dB.
    m * V2_GAIN * 0.14 * PI_GAIN / (1.0 + BETA * 1.5)
}

/// The brite pot's shelf time constants for pot fraction `v` (its lower leg's share).
fn brite_taus(v: f32) -> (f32, f32) {
    let upper = (1.0 - v).max(0.0) * VOLUME_POT;
    (upper * BRITE_CAP, upper * BRITE_CAP * v.max(1e-4))
}

/// A first-order filter (bilinear).
#[derive(Debug, Clone, Copy, Default)]
struct First {
    b0: f32,
    b1: f32,
    a1: f32,
    x1: f32,
    y1: f32,
}

impl First {
    fn lowpass(hz: f32, fs: f32) -> First {
        let k = (std::f32::consts::PI * hz.min(0.45 * fs) / fs).tan();
        First { b0: k / (1.0 + k), b1: k / (1.0 + k), a1: (k - 1.0) / (1.0 + k), ..First::default() }
    }

    fn highpass(hz: f32, fs: f32) -> First {
        let k = (std::f32::consts::PI * hz.min(0.45 * fs) / fs).tan();
        First { b0: 1.0 / (1.0 + k), b1: -1.0 / (1.0 + k), a1: (k - 1.0) / (1.0 + k), ..First::default() }
    }

    /// `g·(1 + sτ1)/(1 + sτ2)`, keeping the state.
    fn set_shelf(&mut self, g: f32, tau1: f32, tau2: f32, fs: f32) {
        let k = 2.0 * fs;
        let d = 1.0 + k * tau2;
        self.b0 = g * (1.0 + k * tau1) / d;
        self.b1 = g * (1.0 - k * tau1) / d;
        self.a1 = (1.0 - k * tau2) / d;
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let y = flush(self.b0 * x + self.b1 * self.x1 - self.a1 * self.y1);
        self.x1 = x;
        self.y1 = y;
        y
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.y1 = 0.0;
    }
}

/// The per-sample settings the amp runs with (smoothed).
#[derive(Debug, Clone, Copy)]
struct Now {
    normal: f32,
    presence: f32,
    idle: f32,
    mismatch: f32,
    headroom: f32,
    supply: f32,
}

/// One amp (a channel's).
#[derive(Debug, Clone)]
struct Amp {
    os: Oversampler,
    v1_miller: First,
    v1_couple: First,
    brite: First,
    v2_miller: First,
    v2_couple: First,
    stack: Stack,
    pi_couple: First,
    feedback_hp: First,
    feedback: f32,
    flux: First,
    ot_low: First,
    ot_top: First,
    shift: f32,
    shift_keep: f32,
    cab: cab::Cabs,
}

impl Default for Amp {
    fn default() -> Self {
        Amp {
            os: Oversampler::default(),
            v1_miller: First::default(),
            v1_couple: First::default(),
            brite: First::default(),
            v2_miller: First::default(),
            v2_couple: First::default(),
            stack: Stack::default(),
            pi_couple: First::default(),
            feedback_hp: First::default(),
            feedback: 0.0,
            flux: First::default(),
            ot_low: First::default(),
            ot_top: First::default(),
            shift: 0.0,
            shift_keep: 0.0,
            cab: cab::Cabs::default(),
        }
    }
}

impl Amp {
    fn prepare(&mut self, sr: f32, cab: usize) {
        let fs = sr * FACTOR as f32;
        self.os.prepare(sr);
        self.v1_miller = First::lowpass(20_000.0, fs);
        self.v1_couple = First::highpass(12.0, fs);
        self.v2_miller = First::lowpass(10_000.0, fs);
        self.v2_couple = First::highpass(12.0, fs);
        self.pi_couple = First::highpass(8.0, fs);
        self.feedback_hp = First::highpass(PRESENCE_HZ, fs);
        self.flux = First::lowpass(FLUX_HZ, fs);
        self.ot_low = First::highpass(OT_LOW_HZ, fs);
        self.ot_top = First::lowpass(OT_TOP_HZ, fs);
        self.shift_keep = time_coef(SHIFT_MS, fs);
        self.cab.prepare(sr, cab);
    }

    fn reset(&mut self) {
        self.os.reset();
        for f in [
            &mut self.v1_miller,
            &mut self.v1_couple,
            &mut self.brite,
            &mut self.v2_miller,
            &mut self.v2_couple,
            &mut self.pi_couple,
            &mut self.feedback_hp,
            &mut self.flux,
            &mut self.ot_low,
            &mut self.ot_top,
        ] {
            f.reset();
        }
        self.stack.reset();
        self.feedback = 0.0;
        self.shift = 0.0;
        self.cab.reset();
    }

    /// The preamp: grid volts in, tone stack out.
    #[inline]
    fn preamp(&mut self, x: f32, now: &Now) -> f32 {
        let v = triode(self.v1_miller.run(x * V1_GAIN));
        let v = self.v1_couple.run(v);
        let mixed = MIX * (v * now.normal + self.brite.run(v));
        let v = triode(self.v2_miller.run(mixed * V2_GAIN));
        let v = self.v2_couple.run(v);
        self.stack.run(v)
    }

    /// The phase inverter, the output stage and the transformer, inside the feedback loop:
    /// (the speaker winding's voltage, the tubes' current draw).
    #[inline]
    fn power(&mut self, v: f32, now: &Now) -> (f32, f32) {
        let fb = self.feedback - now.presence * self.feedback_hp.run(self.feedback);
        let e = v * PI_GAIN - BETA * fb;
        let p = PI_MAX * firm(e / PI_MAX + PI_TILT * gentle(e / PI_MAX).powi(2));
        let p = self.pi_couple.run(p);
        // The bias, cooled for a while after the grids conducted.
        let idle = (now.idle - SHIFT_COOL * self.shift).max(-0.3);
        let (ua, ub) = (idle + p, idle - p);
        let over = (ua - GRID).max(0.0) + (ub - GRID).max(0.0);
        self.shift = flush((self.shift * self.shift_keep + CHARGE * over).min(SHIFT_MAX));
        let clamp = |u: f32| if u > GRID { GRID + (u - GRID) / (1.0 + 4.0 * (u - GRID)) } else { u };
        let (ia, ib) = (plate(clamp(ua)), plate(clamp(ub)));
        let i0 = plate(idle);
        let d = (1.0 + now.mismatch) * (ia - i0) - (1.0 - now.mismatch) * (ib - i0);
        let h = PLATE * now.headroom * now.supply;
        let y = h * hard(d / h);
        // The transformer: the core gives way on loud lows; its low cut and top.
        let phi = self.flux.run(y) * FLUX_SCALE;
        let y = y - (phi - gentle(phi)) / FLUX_SCALE;
        let y = self.ot_top.run(self.ot_low.run(y));
        self.feedback = y;
        (y * OUT_SCALE, ia + ib)
    }
}

/// Shared state across the channels: the supply, the wear's moving parts.
#[derive(Debug, Clone, Copy)]
struct Supply {
    level: f32,
    fall: f32,
    rise: f32,
}

pub struct Sunnnnnnn {
    p: Params,
    sr: f32,
    ch: usize,
    amps: [Amp; 2],
    master: Smoother,
    normal: Smoother,
    brite: Smoother,
    bass: Smoother,
    mid: Smoother,
    treble: Smoother,
    presence: Smoother,
    condition: Smoother,
    supply: Supply,
    wear: Wear,
    slow: wear::Slow,
    ring: Ring,
    env_fast: f32,
    env_slow: f32,
    env_fast_k: f32,
    env_slow_k: f32,
    /// The timeline position (samples): the wear follows it.
    pos: i64,
    /// Samples of noise left before it fades, and the fade.
    awake: usize,
    wake: f32,
    wake_rise: f32,
    wake_fall: f32,
    /// A dirty pot's dropout: samples left and its depth.
    crackle: (usize, f32),
    /// Asleep: nothing in, nothing out, the amps cleared.
    asleep: bool,
    quiet: usize,
    slow_stale: bool,
    stack_dirty: bool,
    /// Amps running in the last block.
    lanes: usize,
}

impl Default for Sunnnnnnn {
    fn default() -> Self {
        Self::new()
    }
}

impl Sunnnnnnn {
    pub fn new() -> Sunnnnnnn {
        let wear = Wear::new(0);
        let mut s = Sunnnnnnn {
            p: Params::new(&PARAMS),
            sr: 48_000.0,
            ch: 2,
            amps: [Amp::default(), Amp::default()],
            master: Smoother::new(0.0),
            normal: Smoother::new(0.0),
            brite: Smoother::new(0.0),
            bass: Smoother::new(0.5),
            mid: Smoother::new(0.5),
            treble: Smoother::new(0.5),
            presence: Smoother::new(0.0),
            condition: Smoother::new(0.0),
            supply: Supply { level: 1.0, fall: 0.0, rise: 0.0 },
            wear,
            slow: wear.slow(0.0, 0.0),
            ring: Ring::default(),
            env_fast: 0.0,
            env_slow: 0.0,
            env_fast_k: 0.0,
            env_slow_k: 0.0,
            pos: 0,
            awake: 0,
            wake: 0.0,
            wake_rise: 0.0,
            wake_fall: 0.0,
            crackle: (0, 0.0),
            asleep: false,
            quiet: 0,
            slow_stale: true,
            stack_dirty: true,
            lanes: 1,
        };
        s.update();
        s.snap();
        s
    }

    fn serial(&self) -> u32 {
        let v = self.p.v(SERIAL);
        if v.is_finite() { v.round().clamp(0.0, 9999.0) as u32 } else { 0 }
    }

    fn update(&mut self) {
        self.master.set(master_gain(self.p.v(MASTER)));
        self.normal.set(stack::audio_taper(f64::from(self.p.v(NORMAL))) as f32);
        self.brite.set(self.p.v(BRITE));
        self.bass.set(self.p.v(BASS));
        self.mid.set(self.p.v(MID));
        self.treble.set(self.p.v(TREBLE));
        self.presence.set(PRESENCE_MAX * self.p.v(PRESENCE).powf(1.5));
        self.condition.set(self.p.v(CONDITION));
        let cab = self.p.choice(CAB).min(OFF);
        for a in &mut self.amps {
            a.cab.choose(cab);
        }
        let serial = self.serial();
        if Wear::new(serial).seed != self.wear.seed {
            self.wear = Wear::new(serial);
            self.ring.prepare(self.wear.ring_hz, self.sr);
        }
        self.stack_dirty = true;
    }

    fn snap(&mut self) {
        for s in [
            &mut self.master,
            &mut self.normal,
            &mut self.brite,
            &mut self.bass,
            &mut self.mid,
            &mut self.treble,
            &mut self.presence,
            &mut self.condition,
        ] {
            s.snap();
        }
    }

    /// The knobs (and the slow wear) into the filters that follow them.
    fn refresh(&mut self, steps: usize) {
        let moving = [&self.brite, &self.bass, &self.mid, &self.treble].iter().any(|s| s.settling());
        let (b, bass, mid, treble) = (self.brite.advance(steps), self.bass.advance(steps), self.mid.advance(steps), self.treble.advance(steps));
        if !(moving || self.stack_dirty) {
            return;
        }
        self.stack_dirty = false;
        let fs = self.sr * FACTOR as f32;
        let v = stack::audio_taper(f64::from(b)) as f32;
        let (tau1, tau2) = brite_taus(v);
        let k = Knobs { bass: f64::from(bass), mid: f64::from(mid), treble: f64::from(treble), drift: self.slow.stack };
        for a in &mut self.amps {
            a.brite.set_shelf(v, tau1, tau2, fs);
            a.stack.set(&k, f64::from(fs));
        }
    }

    /// The wear's slow state now.
    fn slow_now(&mut self) {
        let c = self.condition.value();
        let slow = self.wear.slow(self.pos as f64 / f64::from(self.sr), c);
        if slow.stack != self.slow.stack {
            self.stack_dirty = true;
        }
        self.slow = slow;
        self.supply.rise = time_coef(slow.recover_ms, self.sr * FACTOR as f32);
    }

    /// Whether a knob is moving (dirty pots crackle then).
    fn knobs_moving(&self) -> bool {
        [&self.normal, &self.brite, &self.bass, &self.mid, &self.treble, &self.presence].iter().any(|s| s.settling())
    }

    /// The input's level, for the wake and the microphonics.
    fn listen(&mut self, x: f32) -> f32 {
        let a = x.abs();
        let before = self.env_fast;
        self.env_fast = flush(a.max(self.env_fast * self.env_fast_k));
        self.env_slow = flush(self.env_slow + (a - self.env_slow) * (1.0 - self.env_slow_k));
        if a > WAKE_LEVEL {
            self.awake = (AWAKE_S * self.sr) as usize;
        } else {
            self.awake = self.awake.saturating_sub(1);
        }
        // Waking: at once (5 ms); falling asleep: a straight half-second fade.
        if self.awake > 0 {
            self.wake = 1.0 + (self.wake - 1.0) * self.wake_rise;
        } else {
            self.wake = (self.wake - self.wake_fall).max(0.0);
        }
        // A transient: the fast envelope jumping, well over the slow.
        if self.env_fast > 2.5 * self.env_slow { (self.env_fast - before - 0.002).max(0.0) } else { 0.0 }
    }

    /// What the wear adds at the first grid this sample: hiss, heater hum, the microphonic
    /// ring; and at the output stage: the ripple (the load added later).
    fn noise(&mut self, c: f32, kick: f32) -> (f32, f32) {
        if c <= 0.0 || self.wake <= 0.0 {
            if !self.ring.quiet() {
                self.ring.reset();
            }
            return (0.0, 0.0);
        }
        let (heater, ripple) = self.wear.hum(self.pos, self.sr);
        let hiss = wear::white(self.pos, self.wear.seed);
        let rough = Wear::rough(c);
        let ring = if rough > 0.0 { 0.01 * self.ring.run(kick * rough) } else { 0.0 };
        let grid = self.wake * (wear::HISS * c * (0.3 + 0.7 * c) * hiss + wear::HEATER * c * c * heater) + ring;
        (grid, self.wake * wear::RIPPLE * c * c * ripple)
    }

    /// A dirty pot's gain this sample (1: clean contact).
    fn contact(&mut self, c: f32) -> f32 {
        if self.pos.rem_euclid(CHUNK as i64) == 0 && self.crackle.0 == 0 && self.wake > 0.0 {
            let moving = self.knobs_moving();
            if let Some(ev) = self.wear.crackle(self.pos.div_euclid(CHUNK as i64), CHUNK, self.sr, Wear::rough(c), moving) {
                self.crackle = ev;
            }
        }
        if self.crackle.0 == 0 {
            return 1.0;
        }
        self.crackle.0 -= 1;
        let scratch = 0.5 + 0.5 * wear::white(self.pos, self.wear.seed ^ 0x5C);
        1.0 - self.crackle.1 * scratch
    }

    /// One host sample of lane `i` (grid volts in); the supply's draw added to `draw`.
    #[inline]
    fn lane(&mut self, i: usize, x: f32, now: &Now, ripple: f32, draw: &mut f32) -> f32 {
        let a = &mut self.amps[i];
        let mut up = [0.0f32; FACTOR];
        a.os.up(x, &mut up);
        for u in &mut up {
            let v = a.preamp(*u, now);
            let (y, d) = a.power(v, now);
            *draw += d;
            *u = y;
        }
        let y = a.os.down(&up);
        a.cab.run(y + ripple)
    }

    /// The supply after this host sample's draw (summed over `lanes` lanes and the
    /// oversampled steps).
    fn sag(&mut self, draw: f32, lanes: usize) {
        let idle = 2.0 * plate(self.slow.bias * IDLE);
        let per = draw / (lanes.max(1) * FACTOR) as f32;
        let load = ((per - idle) / 2.0).max(0.0);
        let to = 1.0 - self.slow.sag * load / (1.0 + load);
        let s = &mut self.supply;
        let k = if to < s.level { s.fall } else { s.rise };
        // FACTOR steps of the oversampled supply at once.
        let k = k.powi(FACTOR as i32);
        s.level = (to + (s.level - to) * k).clamp(0.3, 1.0);
    }

    /// Whether the whole block is silent in and the amp has gone quiet: it sleeps.
    fn sleeps(&mut self, io: &[Vec<f32>], ch: usize, frames: usize) -> bool {
        let silent = io.iter().take(ch).all(|b| b.iter().take(frames).all(|v| *v == 0.0 || !v.is_finite()));
        if !silent || self.awake > 0 || self.wake > 0.0 || self.quiet < (0.1 * self.sr) as usize {
            self.asleep = false;
            return false;
        }
        if !self.asleep {
            self.asleep = true;
            self.amps.iter_mut().for_each(Amp::reset);
            self.ring.reset();
            self.supply.level = 1.0;
            for a in &mut self.amps {
                a.shift = 0.0;
            }
        }
        true
    }

    fn block(&mut self, io: &mut [Vec<f32>], ch: usize, from: usize, to: usize, lanes: usize) {
        for n in from..to {
            let read = |c: usize| io.get(c).and_then(|b| b.get(n)).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
            let ins = [read(0), if lanes > 1 { read(1) } else { 0.0 }];
            let kick = self.listen(ins[0].abs().max(ins[1].abs()));
            let c = self.condition.next();
            let (grid, ripple) = self.noise(c, kick);
            let contact = if Wear::rough(c) > 0.0 { self.contact(c) } else { 1.0 };
            let now = Now {
                normal: self.normal.next(),
                presence: self.presence.next(),
                idle: IDLE * self.slow.bias,
                mismatch: self.slow.mismatch,
                headroom: self.slow.headroom,
                supply: self.supply.level,
            };
            let load = 0.7 + 0.6 * (1.0 - self.supply.level) / self.slow.sag.max(0.01);
            let master = self.master.next();
            let mut draw = 0.0;
            let mut out = [0.0f32; 2];
            for (i, o) in out.iter_mut().enumerate().take(lanes) {
                *o = self.lane(i, (ins[i] * contact) * IN_VOLTS + grid, &now, ripple * load, &mut draw) * master;
            }
            self.sag(draw, lanes);
            let mut peak = 0.0f32;
            for (c, b) in io.iter_mut().take(ch).enumerate() {
                if let Some(x) = b.get_mut(n) {
                    *x = out[c % lanes];
                    peak = peak.max(x.abs());
                }
            }
            self.quiet = if peak > 1e-7 { 0 } else { self.quiet.saturating_add(1) };
            self.pos = self.pos.wrapping_add(1);
        }
    }
}

impl Plugin for Sunnnnnnn {
    param_plumbing!(SUNNNNNNN_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        let sr = self.sr;
        let cab = self.p.choice(CAB).min(OFF);
        for a in &mut self.amps {
            a.prepare(sr, cab);
        }
        for s in [&mut self.master, &mut self.normal, &mut self.presence, &mut self.condition] {
            s.set_time(25.0, sr);
        }
        for s in [&mut self.brite, &mut self.bass, &mut self.mid, &mut self.treble] {
            s.set_time(40.0, sr);
        }
        self.supply.fall = time_coef(SAG_ATTACK_MS, sr * FACTOR as f32);
        self.env_fast_k = time_coef(15.0, sr);
        self.env_slow_k = time_coef(60.0, sr);
        self.wake_rise = time_coef(5.0, sr);
        self.wake_fall = 1.0 / (SLEEP_MS * 0.001 * sr);
        self.ring.prepare(self.wear.ring_hz, sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        self.amps.iter_mut().for_each(Amp::reset);
        self.ring.reset();
        self.supply.level = 1.0;
        (self.env_fast, self.env_slow) = (0.0, 0.0);
        (self.awake, self.wake) = (0, 0.0);
        self.crackle = (0, 0.0);
        self.asleep = false;
        self.quiet = 0;
        self.slow_stale = true;
        self.update();
        self.snap();
        self.slow_now();
        self.stack_dirty = true;
        self.refresh(0);
    }

    fn set_transport(&mut self, t: &Transport) {
        if t.playing && t.samples != self.pos {
            self.pos = t.samples;
            self.slow_stale = true;
        }
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len());
        if ch == 0 {
            return;
        }
        let frames = frames_in(io, frames, ch);
        if self.sleeps(io, ch, frames) {
            self.pos = self.pos.wrapping_add(frames as i64);
            return;
        }
        // The same signal on both: one amp for both.
        let same = ch < 2 || io.first().zip(io.get(1)).is_some_and(|(l, r)| l.iter().take(frames).zip(r).all(|(a, b)| a.to_bits() == b.to_bits()));
        let lanes = if same { 1 } else { 2 };
        // A second amp coming in starts clean (it may have rested).
        if lanes > self.lanes {
            self.amps[1].reset();
        }
        self.lanes = lanes;
        // Sub-blocks on the timeline's grid: a bounce refreshes where the live transport does.
        let mut at = 0;
        while at < frames {
            let into = self.pos.rem_euclid(SUB as i64) as usize;
            let len = (SUB - into).min(frames - at);
            if self.pos.rem_euclid(SLOW_EVERY as i64) == 0 || self.slow_stale {
                self.slow_stale = false;
                self.slow_now();
            }
            self.refresh(len);
            self.block(io, ch, at, at + len, lanes);
            at += len;
        }
    }

    fn tail_samples(&self) -> usize {
        (0.3 * self.sr) as usize
    }
}

#[cfg(test)]
mod tests;
