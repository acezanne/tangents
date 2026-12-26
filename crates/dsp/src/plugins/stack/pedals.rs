//! tg-stack's floor: what stands between the guitar and the amp's first grid. A gain stage,
//! then two pedals that can each be stepped on and that can trade places. All of it is our own
//! circuit-inspired modelling (the kinds of circuit, their parts' orders of magnitude and what
//! their knobs do), not a copy of any unit's schematic, measurements or any other program. It
//! runs inside the amp's oversampling, so what it clips does not fold back.
//!
//! Levels are in full scales (1.0 is the host's full scale, which the amp takes as two volts at
//! its grid), so a nine-volt pedal's rails stand near ±2.
//!
//! **The gain stage** (`gain`, -11 … 11, 0 out of circuit): an op-amp booster on a single nine
//! volt supply. Each step is [`DB_PER_STEP`] dB, so 11 is +44 dB and -11 is -44 dB. What keeps
//! it an analog stage however far it is turned:
//! - its output cannot pass the rails ([`RAIL_UP`], [`RAIL_DOWN`]: a little uneven, as a stage
//!   biased off centre is), so past a point more gain is a squarer wave, never a higher one;
//! - its bandwidth shrinks as its gain grows (a fixed gain-bandwidth product, [`GBW_HZ`]), so
//!   the squarest settings lose their top;
//! - coupling caps before and after (the uneven clipping's offset does not reach the pedals);
//! - its own hiss rises with the gain, and only while the amp is awake (see the amp's wake).
//!
//! **The auto-wah** (`wah…`): an envelope-controlled state-variable filter. The pedal's input is
//! rectified and smoothed (`wah_sens` is the detector's gain, `wah_decay` how slowly it lets
//! go), a lamp and a light-dependent resistor follow it with their own lag (quick on, slow
//! off), and the resistor sets the filter's frequency: up from its resting point, or down from
//! the top (`wah_sweep`), in a low or a high range (`wah_range`), the whole window moved by
//! `wah_start`. `wah_peak` is the resonance; `wah_mode` takes the low-pass, band-pass or
//! high-pass output, or the band-pass with the dry signal. `wah_boost` lets the detector's gain
//! into the filter too, as a preamp before it. The filter's op-amps clip at their rails, so a
//! high peak rings against them softly and stays bounded.
//!
//! **The fuzz** (`fuzz…`): two transistor stages whose working points are on the panel. The
//! first amplifies and clips unevenly; a coupling cap leads to the second, whose gain is
//! `fuzz_drive` and whose bias is `fuzz_gate`: turned up, it rests in cutoff and only what is
//! loud enough opens it, so notes end abruptly and sputter. Hard drive charges the coupling cap
//! through the base (`fuzz_comp`: how far and for how long), so the attack is pinched and blooms
//! back. `fuzz_stab` is the supply: turned down it is starved (less swing) and the pair turns
//! unstable: the output leaks back through a resonant path and above a loop gain of one it
//! squeals, at a pitch `fuzz_comp` and `fuzz_stab` move, the playing fighting it. The squeal is
//! bounded by the same rails as the notes, and it lives only while the amp is awake: two seconds
//! after the input falls silent it dies with the amp's noise, so a silent track stays silent.
//!
//! Each pedal's switch is a short crossfade; trading places with both on is a short dip.

use super::{First, firm, gentle};
use crate::util::{flush, time_coef};

/// The gain dial's range and what a step is worth (dB).
pub const GAIN_MAX: f32 = 11.0;
pub const DB_PER_STEP: f32 = 4.0;
/// The gain stage's rails (full scales): the most its output can be, either way.
pub const RAIL_UP: f32 = 1.9;
pub const RAIL_DOWN: f32 = 1.7;
/// Its gain-bandwidth product (Hz) and its coupling caps' corners.
const GBW_HZ: f32 = 3.0e6;
const BOOST_IN_HZ: f32 = 15.0;
const BOOST_OUT_HZ: f32 = 8.0;
/// Its noise at the input, per unit of gain above one (full scales).
pub(super) const BOOST_HISS: f32 = 3.0e-6;

/// The auto-wah's modes, ranges and sweeps, as the panel names them.
pub const WAH_MODES: [&str; 4] = ["low", "band", "high", "mix"];
pub const WAH_RANGES: [&str; 2] = ["lo", "hi"];
pub const WAH_SWEEPS: [&str; 2] = ["up", "down"];
/// The orders of the two pedals.
pub const ORDERS: [&str; 2] = ["wah first", "fuzz first"];

/// The filter's rails, the resting frequency of each range at `wah_start` one half and how
/// far the sweep reaches above it (a ratio).
const WAH_RAIL: f32 = 2.0;
const WAH_REST_HZ: [f32; 2] = [110.0, 280.0];
const WAH_SPAN: f32 = 14.0;
/// The detector's attack (ms), its shortest and longest release, the lamp's lag on and off.
const WAH_ATTACK_MS: f32 = 3.0;
const WAH_RELEASE_MS: (f32, f32) = (30.0, 530.0);
const WAH_LAMP_MS: (f32, f32) = (6.0, 40.0);

/// The fuzz: the supply's rail when stable, the first stage's gain and how much sooner it
/// clips downwards, the second's least gain and its span.
const FUZZ_RAIL: f32 = 2.0;
const FUZZ_G1: f32 = 6.0;
const FUZZ_UNEVEN: f64 = 0.6;
const FUZZ_G2: (f32, f32) = (0.5, 60.0);
/// Its squeal: the lowest pitch, the span above it (a ratio), the resonance, the most loop
/// gain, and the seed it starts from (full scales of noise at the input).
const SQUEAL_HZ: f32 = 110.0;
const SQUEAL_SPAN: f32 = 36.0;
const SQUEAL_Q: f32 = 3.0;
const SQUEAL_LOOP: f32 = 3.0;
pub(super) const FUZZ_SEED: f32 = 2.0e-5;

/// The gain stage's gain for dial `d` (0 is exactly 1).
pub fn boost_gain(d: f32) -> f32 {
    let d = if d.is_finite() { d.clamp(-GAIN_MAX, GAIN_MAX) } else { 0.0 };
    10f32.powf(DB_PER_STEP * d / 20.0)
}

/// The auto-wah's resonance for `wah_peak` travel.
pub fn wah_q(peak: f32) -> f32 {
    0.8 * 16f32.powf(peak.clamp(0.0, 1.0))
}

/// Where the auto-wah's filter rests and where a full sweep takes it (Hz), for a range and
/// `wah_start` travel: the panel draws these.
pub fn wah_window(range: usize, start: f32) -> (f32, f32) {
    let rest = WAH_REST_HZ[range.min(1)] * 4f32.powf(start.clamp(0.0, 1.0) - 0.5);
    (rest, rest * WAH_SPAN)
}

/// The auto-wah's response (dB) at `hz` with the filter at `fc`: the panel's curve.
pub fn wah_response_db(mode: usize, q: f32, fc: f32, hz: f32) -> f32 {
    let w = hz / fc.max(1.0);
    let k = 1.0 / q.max(0.1);
    // H(s) with s = jw: the denominator 1 - w² + jwk.
    let (dr, di) = (1.0 - w * w, w * k);
    let d2 = dr * dr + di * di;
    let (nr, ni) = match mode {
        0 => (1.0, 0.0),
        1 => (0.0, w * k),
        2 => (-w * w, 0.0),
        _ => (1.0 - w * w, 2.0 * w * k),
    };
    let level = if mode == 1 || mode >= 3 { 1.0 } else { 1.0 / q.max(1.0).sqrt() };
    10.0 * ((nr * nr + ni * ni) / d2.max(1e-12) * level * level).max(1e-12).log10()
}

/// The fuzz's second stage, as a shape: its output (-1 … 1 about its resting point) for input
/// `u` (-1 … 1), at these knobs. The panel draws it.
pub fn fuzz_curve(u: f32, drive: f32, gate: f32) -> f32 {
    let bias = fuzz_bias(gate);
    let g = FUZZ_G2.0 * FUZZ_G2.1.powf(drive.clamp(0.0, 1.0));
    cut(bias + u * g.max(1.0)) - cut(bias)
}

/// How far the fuzz is past stable (0: stable; the squeal starts near a third) and the pitch it
/// squeals at (Hz), for these knobs.
pub fn fuzz_squeal(drive: f32, comp: f32, stab: f32) -> (f32, f32) {
    let (drive, comp, stab) = (drive.clamp(0.0, 1.0), comp.clamp(0.0, 1.0), stab.clamp(0.0, 1.0));
    let u = ((1.0 - stab) * 1.4 + (comp - 0.6).max(0.0) * 0.8 + (drive - 0.75).max(0.0) * 0.6 - 0.25).clamp(0.0, 1.0);
    (u, SQUEAL_HZ * SQUEAL_SPAN.powf(0.55 * comp + 0.45 * (1.0 - stab)))
}

/// The second stage's resting point for `fuzz_gate` travel: above zero it conducts, below it
/// rests in cutoff.
fn fuzz_bias(gate: f32) -> f32 {
    0.35 - 1.1 * gate.clamp(0.0, 1.0)
}

/// Where a rail's knee begins, as a share of the rail: straight below it, a parabola up to the
/// rail, flat past it.
const KNEE: f64 = 0.8;

/// A clip against rails at ±1 with a short rounded knee.
#[inline]
fn knee(x: f64) -> f64 {
    let a = x.abs();
    if a <= KNEE {
        x
    } else if a < 2.0 - KNEE {
        (1.0 - (2.0 - KNEE - a).powi(2) / (4.0 * (1.0 - KNEE))).copysign(x)
    } else {
        1f64.copysign(x)
    }
}

/// [`knee`]'s integral from 0.
#[inline]
fn knee_area(x: f64) -> f64 {
    const C: f64 = KNEE * KNEE / 2.0 - KNEE - 2.0 / 3.0 * (1.0 - KNEE) * (1.0 - KNEE);
    let a = x.abs();
    if a <= KNEE {
        0.5 * a * a
    } else if a < 2.0 - KNEE {
        a + (2.0 - KNEE - a).powi(3) / (12.0 * (1.0 - KNEE)) + C
    } else {
        a + C
    }
}

/// A stage against its rails (`up` above, `down` below): [`knee`] scaled to each.
#[inline]
fn rails(x: f64, up: f64, down: f64) -> f64 {
    if x >= 0.0 { up * knee(x / up) } else { down * knee(x / down) }
}

#[inline]
fn rails_area(x: f64, up: f64, down: f64) -> f64 {
    if x >= 0.0 { up * up * knee_area(x / up) } else { down * down * knee_area(x / down) }
}

/// A transistor's swing for drive `z` (0 … 1): nothing below cutoff, all of it past one, both
/// corners rounded.
#[inline]
fn cut(z: f32) -> f32 {
    (0.5 + 0.5 * knee(2.0 * f64::from(z) - 1.0)) as f32
}

/// [`cut`]'s integral.
#[inline]
fn cut_area(z: f64) -> f64 {
    0.5 * z + 0.25 * knee_area(2.0 * z - 1.0)
}

/// A clipping stage whose corners do not fold back: instead of the curve at each sample, its
/// mean over the stretch from the last sample to this one (the curve's integral, differenced).
/// A stage driven square has edges no sharper than the samples can carry; it costs an eighth of
/// a host sample of delay.
#[derive(Debug, Clone, Copy, Default)]
struct Mean {
    x: f64,
    area: f64,
}

impl Mean {
    #[inline]
    fn run(&mut self, x: f32, curve: impl Fn(f64) -> f64, area: impl Fn(f64) -> f64) -> f32 {
        let x = f64::from(x);
        let a = area(x);
        let dx = x - self.x;
        let y = if dx.abs() > 1e-6 * (1.0 + x.abs()) { (a - self.area) / dx } else { curve(0.5 * (x + self.x)) };
        (self.x, self.area) = (x, a);
        y as f32
    }

    /// Resting at `x`.
    fn rest(&mut self, x: f64, area: impl Fn(f64) -> f64) {
        (self.x, self.area) = (x, area(x));
    }
}

/// `tan` for the small angles a filter's frequency makes at the oversampled rate.
#[inline]
fn tan_small(x: f32) -> f32 {
    let x2 = x * x;
    x * (1.0 + x2 * (1.0 / 3.0 + x2 * (2.0 / 15.0)))
}

/// A first-order filter's coefficients moved, its state kept.
fn retune(f: &mut First, to: First) {
    (f.b0, f.b1, f.a1) = (to.b0, to.b1, to.a1);
}

/// A straight glide to a target that arrives exactly (a dial, a switch's crossfade).
#[derive(Debug, Clone, Copy)]
pub(super) struct Ramp {
    v: f32,
    to: f32,
    step: f32,
}

impl Ramp {
    pub(super) fn new(v: f32) -> Ramp {
        Ramp { v, to: v, step: 1.0 }
    }

    /// `span` is crossed in `ms`.
    pub(super) fn set_time(&mut self, span: f32, ms: f32, sr: f32) {
        self.step = span / (0.001 * ms * sr).max(1.0);
    }

    pub(super) fn set(&mut self, to: f32) {
        self.to = if to.is_finite() { to } else { self.to };
    }

    pub(super) fn snap(&mut self) {
        self.v = self.to;
    }

    pub(super) fn value(&self) -> f32 {
        self.v
    }

    pub(super) fn settled(&self) -> bool {
        self.v == self.to
    }

    #[inline]
    pub(super) fn next(&mut self) -> f32 {
        if self.v < self.to {
            self.v = (self.v + self.step).min(self.to);
        } else if self.v > self.to {
            self.v = (self.v - self.step).max(self.to);
        }
        self.v
    }
}

/// The pedals' knobs as the panel has them (travels, switches).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Knobs {
    pub sens: f32,
    pub peak: f32,
    pub start: f32,
    pub decay: f32,
    pub mode: usize,
    pub range: usize,
    pub down: bool,
    pub boost: bool,
    pub drive: f32,
    pub gate: f32,
    pub comp: f32,
    pub stab: f32,
    pub level: f32,
}

/// What the knobs come to at the oversampled rate (shared by the lanes).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Tuned {
    // The auto-wah.
    det: f32,
    pre: f32,
    attack: f32,
    release: f32,
    lamp_on: f32,
    lamp_off: f32,
    rest: f32,
    span_ln: f32,
    top: f32,
    k: f32,
    trim: f32,
    mode: usize,
    down: bool,
    // The fuzz.
    supply: f32,
    g2: f32,
    bias: f32,
    rest_cut: f32,
    pump_max: f32,
    pump_keep: f32,
    charge: f32,
    loop_gain: f32,
    squeal_g: f32,
    level: f32,
}

impl Tuned {
    /// The knobs at oversampled rate `fs`.
    pub(super) fn set(&mut self, k: &Knobs, fs: f32) {
        let unit = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 };
        let (sens, decay) = (unit(k.sens), unit(k.decay));
        self.det = 1.5 * 30f32.powf(sens);
        self.pre = if k.boost { 1.0 + 9.0 * sens * sens } else { 1.0 };
        self.attack = 1.0 - time_coef(WAH_ATTACK_MS, fs);
        self.release = 1.0 - time_coef(WAH_RELEASE_MS.0 + (WAH_RELEASE_MS.1 - WAH_RELEASE_MS.0) * decay * decay, fs);
        self.lamp_on = 1.0 - time_coef(WAH_LAMP_MS.0, fs);
        self.lamp_off = 1.0 - time_coef(WAH_LAMP_MS.1, fs);
        let (rest, _) = wah_window(k.range, unit(k.start));
        self.top = 0.2 * fs;
        self.rest = std::f32::consts::PI * rest / fs;
        self.span_ln = WAH_SPAN.ln();
        let q = wah_q(unit(k.peak));
        self.k = 1.0 / q;
        self.trim = 1.0 / q.max(1.0).sqrt();
        self.mode = k.mode.min(WAH_MODES.len() - 1);
        self.down = k.down;

        let (drive, comp, stab) = (unit(k.drive), unit(k.comp), unit(k.stab));
        self.supply = FUZZ_RAIL * (0.25 + 0.75 * stab * stab.sqrt());
        self.g2 = FUZZ_G2.0 * FUZZ_G2.1.powf(drive);
        self.bias = fuzz_bias(unit(k.gate));
        self.rest_cut = cut(self.bias);
        self.pump_max = 0.15 + 0.75 * comp;
        self.pump_keep = time_coef(40.0 + 260.0 * comp, fs);
        // The charge per sample, the same at every rate.
        self.charge = 0.004 * 192_000.0 / fs;
        let (u, hz) = fuzz_squeal(drive, comp, stab);
        self.loop_gain = SQUEAL_LOOP * u;
        self.squeal_g = tan_small(std::f32::consts::PI * hz.min(0.2 * fs) / fs);
        let level = unit(k.level);
        self.level = 1.6 * level * level;
    }
}

/// What a sample of the floor runs with (the same for both lanes).
#[derive(Debug, Clone, Copy)]
pub(super) struct Step {
    /// The gain stage: in circuit, its gain, its hiss this sample.
    pub boosted: bool,
    pub gain: f32,
    pub hiss: f32,
    /// The pedals' crossfades (0: bypassed).
    pub wah: f32,
    pub fuzz: f32,
    pub fuzz_first: bool,
    /// The dip while they trade places (1: none).
    pub dip: f32,
    /// The fuzz's seed noise this sample and the amp's wake (the squeal lives by it).
    pub seed: f32,
    pub wake: f32,
}

/// The gain stage.
#[derive(Debug, Clone, Default)]
struct Boost {
    hp_in: First,
    band: First,
    hp_out: First,
    clip: Mean,
    band_for: f32,
}

impl Boost {
    fn prepare(&mut self, fs: f32) {
        self.hp_in = First::highpass(BOOST_IN_HZ, fs);
        self.hp_out = First::highpass(BOOST_OUT_HZ, fs);
        self.band = First::lowpass(0.45 * fs, fs);
        self.band_for = 0.0;
    }

    fn reset(&mut self) {
        self.hp_in.reset();
        self.band.reset();
        self.hp_out.reset();
        self.clip = Mean::default();
    }

    /// The bandwidth for `gain` (once per sub-block).
    fn tune(&mut self, gain: f32, fs: f32) {
        if gain != self.band_for {
            self.band_for = gain;
            retune(&mut self.band, First::lowpass(GBW_HZ / gain.max(1.0), fs));
        }
    }

    #[inline]
    fn run(&mut self, x: f32, gain: f32, hiss: f32) -> f32 {
        let v = self.band.run(self.hp_in.run(x) * gain + hiss);
        let (up, down) = (f64::from(RAIL_UP), f64::from(RAIL_DOWN));
        let y = self.clip.run(v, |x| rails(x, up, down), |x| rails_area(x, up, down));
        self.hp_out.run(y)
    }
}

/// The auto-wah.
#[derive(Debug, Clone, Default)]
struct Wah {
    env: f32,
    lamp: f32,
    s1: f32,
    s2: f32,
    clip: Mean,
    rested: bool,
}

impl Wah {
    fn reset(&mut self) {
        *self = Wah { rested: true, ..Wah::default() };
    }

    #[inline]
    fn run(&mut self, x: f32, t: &Tuned) -> f32 {
        self.rested = false;
        // The detector, then the lamp and its resistor.
        let d = gentle(t.det * x.abs());
        self.env = flush(self.env + (d - self.env) * if d > self.env { t.attack } else { t.release });
        self.lamp = flush(self.lamp + (self.env - self.lamp) * if self.env > self.lamp { t.lamp_on } else { t.lamp_off });
        let r = if t.down { 1.0 - self.lamp } else { self.lamp };
        let g = tan_small((t.rest * (r * t.span_ln).exp()).min(std::f32::consts::PI * 0.2));
        // The filter (trapezoidal integrators), its input and its integrators against the rails.
        let rail = f64::from(WAH_RAIL);
        let a = self.clip.run(x * t.pre, |x| rails(x, rail, rail), |x| rails_area(x, rail, rail));
        let hp = (a - (t.k + g) * self.s1 - self.s2) / (1.0 + g * (g + t.k));
        let v1 = g * hp;
        let bp = v1 + self.s1;
        let v2 = g * bp;
        let lp = v2 + self.s2;
        self.s1 = flush(2.0 * WAH_RAIL * firm((bp + v1) / (2.0 * WAH_RAIL)));
        self.s2 = flush(2.0 * WAH_RAIL * firm((lp + v2) / (2.0 * WAH_RAIL)));
        match t.mode {
            0 => lp * t.trim,
            1 => bp * t.k,
            2 => hp * t.trim,
            _ => a + bp * t.k,
        }
    }
}

/// The fuzz.
#[derive(Debug, Clone, Default)]
struct Fuzz {
    hp_in: First,
    couple: First,
    hp_out: First,
    top: First,
    first: Mean,
    second: Mean,
    pump: f32,
    r1: f32,
    r2: f32,
    last: f32,
    rested: bool,
}

impl Fuzz {
    fn prepare(&mut self, fs: f32) {
        self.hp_in = First::highpass(30.0, fs);
        self.couple = First::highpass(40.0, fs);
        self.hp_out = First::highpass(20.0, fs);
        self.top = First::lowpass(5500.0, fs);
    }

    fn reset(&mut self) {
        for f in [&mut self.hp_in, &mut self.couple, &mut self.hp_out, &mut self.top] {
            f.reset();
        }
        (self.pump, self.r1, self.r2, self.last) = (0.0, 0.0, 0.0, 0.0);
        self.first = Mean::default();
        self.rested = true;
    }

    #[inline]
    fn run(&mut self, x: f32, t: &Tuned, seed: f32, wake: f32) -> f32 {
        if self.rested {
            // The second stage rests at its bias.
            self.rested = false;
            self.second.rest(f64::from(t.bias), cut_area);
        }
        let s = t.supply;
        // The first stage: uneven, into the coupling cap.
        let u = FUZZ_G1 * self.hp_in.run(x + seed) / s;
        let q1 = s * self.first.run(u, |x| rails(x, 1.0, FUZZ_UNEVEN), |x| rails_area(x, 1.0, FUZZ_UNEVEN));
        let c = self.couple.run(q1);
        // The leak back from the output: a resonant path (a band-pass at unity).
        let k = 1.0 / SQUEAL_Q;
        let g = t.squeal_g;
        let hp = (self.last - (k + g) * self.r1 - self.r2) / (1.0 + g * (g + k));
        let v1 = g * hp;
        let bp = v1 + self.r1;
        let v2 = g * bp;
        self.r1 = flush(bp + v1);
        self.r2 = flush(v2 + self.r2 + v2);
        // The second stage about its bias, the cap's charge pushing it colder.
        let z = t.bias - self.pump + (c * t.g2 + t.loop_gain * wake * bp * k) / s;
        self.pump = flush((self.pump * t.pump_keep + t.charge * (z - 1.0).max(0.0)).min(t.pump_max));
        let y = s * (self.second.run(z, |z| f64::from(cut(z as f32)), cut_area) - t.rest_cut);
        self.last = y;
        self.top.run(self.hp_out.run(y)) * t.level
    }
}

/// One lane's floor.
#[derive(Debug, Clone, Default)]
pub(super) struct Floor {
    boost: Boost,
    wah: Wah,
    fuzz: Fuzz,
}

impl Floor {
    pub(super) fn prepare(&mut self, fs: f32) {
        self.boost.prepare(fs);
        self.fuzz.prepare(fs);
        self.reset();
    }

    pub(super) fn reset(&mut self) {
        self.boost.reset();
        self.wah.reset();
        self.fuzz.reset();
    }

    /// Once per sub-block: the gain stage's bandwidth.
    pub(super) fn tune(&mut self, gain: f32, fs: f32) {
        self.boost.tune(gain, fs);
    }

    #[inline]
    fn wah(&mut self, x: f32, s: &Step, t: &Tuned) -> f32 {
        if s.wah <= 0.0 {
            if !self.wah.rested {
                self.wah.reset();
            }
            return x;
        }
        x + s.wah * (self.wah.run(x, t) - x)
    }

    #[inline]
    fn fuzz(&mut self, x: f32, s: &Step, t: &Tuned) -> f32 {
        if s.fuzz <= 0.0 {
            if !self.fuzz.rested {
                self.fuzz.reset();
            }
            return x;
        }
        x + s.fuzz * (self.fuzz.run(x, t, s.seed, s.wake) - x)
    }

    /// One oversampled sample: the guitar in, what the amp's input hears out.
    #[inline]
    pub(super) fn run(&mut self, x: f32, s: &Step, t: &Tuned) -> f32 {
        let v = if s.boosted { self.boost.run(x, s.gain, s.hiss) } else { x };
        let v = if s.fuzz_first {
            let f = self.fuzz(v, s, t);
            self.wah(f, s, t)
        } else {
            let w = self.wah(v, s, t);
            self.fuzz(w, s, t)
        };
        v * s.dip
    }
}
