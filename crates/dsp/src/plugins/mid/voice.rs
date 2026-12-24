//! One tg-mid voice: one region of the bank played for one note. Its sample read with 4-point
//! Hermite interpolation (looping as the region says), through the region's own low-pass (its
//! cutoff moved by the modulation envelope and LFO, as the bank asks), then tg-mid's filter
//! pad, under its volume envelope, panned.
//!
//! The envelope runs per sample; the LFOs, the modulation envelope, the pitch and the region's
//! filter every [`CTRL`] samples of the voice's own life (never of the host's blocks), so a
//! render is the same in any buffer size.

use super::bank::{GmBank, Looping, Region};

/// Samples between two control updates of a voice.
pub(super) const CTRL: u32 = 32;
/// A level a voice ends under.
pub(super) const END: f32 = 1.0e-3;
/// The volume envelope's exponential stages: the log of the level they reach over their time
/// (-80 dB).
const DECAY_LN: f32 = -9.226;
/// The shortest release (s): nothing ends in a click.
const MIN_RELEASE: f32 = 0.006;
/// A voice is let go no sooner than this (s) after it starts.
const MIN_LIFE: f32 = 0.002;

/// The most a sample is moved by, in semitones either way (eight octaves): a bank's tuning,
/// scale and modulation depths together stay inside this.
const MOST_SEMIS: f32 = 96.0;

/// What every voice of an instrument reads while it renders: the rate, the pitch moves (pitch
/// bend, the mod wheel's vibrato, the tune: semitones) and the filter pad's coefficients per
/// sample (`open`: the pad passes the sound untouched).
pub(super) struct Ctx<'a> {
    pub sr: f32,
    pub bend: f32,
    pub wheel: f32,
    pub tune: f32,
    pub pad: &'a [[f32; 3]],
    pub open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Delay,
    Attack,
    Hold,
    Decay,
    Sustain,
    Release,
}

/// A biquad low-pass (the region's own filter), transposed direct form II.
#[derive(Debug, Clone, Copy, Default)]
struct Lp {
    b0: f32,
    b1: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Lp {
    fn set(&mut self, hz: f32, q: f32, sr: f32) {
        let w = std::f32::consts::TAU * hz / sr;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        self.b0 = (1.0 - cos) / 2.0 / a0;
        self.b1 = (1.0 - cos) / a0;
        self.a1 = -2.0 * cos / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        // b2 = b0 for a low-pass.
        let y = self.b0 * x + self.z1;
        self.z1 = crate::util::flush(self.b1 * x - self.a1 * y + self.z2);
        self.z2 = crate::util::flush(self.b0 * x - self.a2 * y);
        if y.is_finite() {
            y
        } else {
            *self = Lp { z1: 0.0, z2: 0.0, ..*self };
            0.0
        }
    }
}

/// tg-mid's envelope controls over a region's own times: `amount` -1 … 1 each; 0 leaves the
/// bank's, up to 1 adds `most` seconds (on a square law), down to -1 shortens to nothing.
pub fn shaped_time(bank: f32, amount: f32, most: f32) -> f32 {
    let a = amount.clamp(-1.0, 1.0);
    if a >= 0.0 { bank + a * a * most } else { bank * (1.0 + a) }
}

/// The sustain level under tg-mid's control: up to 1 raises it to full, down to -1 to nothing.
pub fn shaped_sustain(bank: f32, amount: f32) -> f32 {
    let a = amount.clamp(-1.0, 1.0);
    if a >= 0.0 { bank + a * (1.0 - bank) } else { bank * (1.0 + a) }
}

/// The most the envelope controls add: attack, decay, release (s).
pub const MOST: [f32; 3] = [4.0, 8.0, 8.0];

/// The envelope controls' amounts, -1 … 1: attack, decay, sustain, release.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Shape(pub [f32; 4]);

/// A triangle LFO at time `t` (s) after its delay: -1 … 1, 0 before.
fn tri(t: f32, (delay, hz): (f32, f32)) -> f32 {
    if hz <= 1.0e-3 || t < delay {
        return 0.0;
    }
    let ph = ((t - delay) * hz).fract();
    if ph < 0.25 {
        4.0 * ph
    } else if ph < 0.75 {
        4.0 * (0.5 - ph)
    } else {
        4.0 * (ph - 1.0)
    }
}

/// A note as it starts a voice: its key and velocity, its level (the velocity's), its age.
#[derive(Debug, Clone, Copy)]
pub(super) struct Strike {
    pub note: u8,
    pub vel: u8,
    pub gain: f32,
    pub age: u64,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Voice {
    pub on: bool,
    pub note: u8,
    /// Its sound and its region's place among the sound's.
    pub sound: u16,
    pub k: u16,
    pub exclusive: u16,
    pub held: bool,
    pub sustained: bool,
    /// Taken by a newer note: no longer counted among the polyphony.
    pub stolen: bool,
    pub age: u64,
    /// When it was let go (0: not yet).
    pub let_go: u64,
    /// The release asked for before the voice was [`MIN_LIFE`] old.
    pending: Option<f32>,
    pos: f64,
    step: f64,
    looping: bool,
    gl: f32,
    gr: f32,
    stage: Stage,
    pub env: f32,
    left: u32,
    attack_inc: f32,
    hold: u32,
    decay_coef: f32,
    sustain: f32,
    release_coef: f32,
    /// Its life so far (samples) and the next control update.
    t: u32,
    ctrl_left: u32,
    /// The modulation envelope: its times, and its release (when, from what level).
    me: [f32; 5],
    me_sustain: f32,
    me_release: Option<(f32, f32)>,
    me_value: f32,
    vol_mod: f32,
    lp: Lp,
    lp_on: bool,
    cutoff: f32,
    svf: (f32, f32),
    /// A steal's fade (each sample's factor; 1: none) and where it is.
    fade_coef: f32,
    fade: f32,
}

impl Voice {
    pub(super) const fn off() -> Voice {
        Voice {
            on: false,
            note: 0,
            sound: 0,
            k: 0,
            exclusive: 0,
            held: false,
            sustained: false,
            stolen: false,
            age: 0,
            let_go: 0,
            pending: None,
            pos: 0.0,
            step: 0.0,
            looping: false,
            gl: 0.0,
            gr: 0.0,
            stage: Stage::Delay,
            env: 0.0,
            left: 0,
            attack_inc: 1.0,
            hold: 0,
            decay_coef: 1.0,
            sustain: 0.0,
            release_coef: 0.0,
            t: 0,
            ctrl_left: 0,
            me: [0.0; 5],
            me_sustain: 0.0,
            me_release: None,
            me_value: 0.0,
            vol_mod: 1.0,
            lp: Lp { b0: 0.0, b1: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 },
            lp_on: false,
            cutoff: 0.0,
            svf: (0.0, 0.0),
            fade_coef: 1.0,
            fade: 1.0,
        }
    }

    pub(super) fn counted(&self) -> bool {
        self.on && !self.stolen
    }

    /// How loud it is now (for choosing the quietest to give up).
    pub(super) fn level(&self) -> f32 {
        self.env * self.fade
    }

    /// Starts region `r` (sound `sound`'s `k`th: `at`) for strike `s`, its envelope as `shape`
    /// makes it.
    pub(super) fn start(&mut self, r: &Region, at: (u16, u16), s: Strike, shape: Shape, ctx: &Ctx<'_>) {
        let Strike { note, vel, gain, age } = s;
        let sr = ctx.sr;
        let [a, d, sus, _] = shape.0;
        let (hold, decay) = r.vol.at_key(note);
        let attack = shaped_time(r.vol.attack, a, MOST[0]);
        let decay = shaped_time(decay, d, MOST[1]);
        let angle = std::f32::consts::PI / 200.0 * (r.pan + 50.0);
        let g = r.gain * gain;
        let samples = |s: f32| (s.max(0.0) * sr).round().min(u32::MAX as f32) as u32;
        let (me_hold, me_decay) = r.modenv.at_key(note);
        *self = Voice {
            on: true,
            note,
            sound: at.0,
            k: at.1,
            exclusive: r.exclusive,
            held: true,
            age,
            pos: f64::from(r.start),
            looping: r.looping != Looping::No,
            gl: g * angle.cos(),
            gr: g * angle.sin(),
            stage: Stage::Delay,
            left: samples(r.vol.delay),
            attack_inc: 1.0 / (attack * sr).max(1.0),
            hold: samples(hold),
            decay_coef: (DECAY_LN / (decay * sr).max(1.0)).exp(),
            sustain: shaped_sustain(r.vol.sustain, sus).clamp(0.0, 1.0),
            me: [r.modenv.delay, r.modenv.attack * (145.0 - f32::from(vel)) / 144.0, me_hold, me_decay, r.modenv.release],
            me_sustain: r.modenv.sustain,
            cutoff: r.cutoff,
            ..Voice::off()
        };
        self.control(r, ctx);
    }

    /// Lets it go: its release begins (`release` amount, -1 … 1, over the region's release
    /// time), at once or once it is [`MIN_LIFE`] old.
    pub(super) fn release(&mut self, r: Option<&Region>, release: f32, sr: f32) {
        self.held = false;
        self.sustained = false;
        if (self.t as f32) < MIN_LIFE * sr {
            self.pending = Some(release);
            return;
        }
        self.pending = None;
        let rel = shaped_time(r.map_or(0.1, |r| r.vol.release), release, MOST[2]).max(MIN_RELEASE);
        self.release_coef = (DECAY_LN / (rel * sr)).exp();
        self.stage = Stage::Release;
        if r.is_some_and(|r| r.looping == Looping::UntilRelease) {
            self.looping = false;
        }
        self.me_release = Some((self.t as f32 / sr, self.me_value));
    }

    /// A fade over `tau` seconds instead of its release (a steal, a cut by its exclusive class).
    pub(super) fn cut(&mut self, tau: f32, sr: f32) {
        let coef = (-1.0 / (tau * sr).max(1.0)).exp();
        self.fade_coef = self.fade_coef.min(coef);
        self.held = false;
        self.sustained = false;
    }

    /// The modulation envelope at `t` seconds of life.
    fn modenv(&self, t: f32) -> f32 {
        let [delay, attack, hold, decay, release] = self.me;
        if let Some((at, level)) = self.me_release {
            return if release <= 0.0 { 0.0 } else { (level * (1.0 - (t - at) / release)).max(0.0) };
        }
        let t = t - delay;
        if t < 0.0 {
            0.0
        } else if t < attack {
            t / attack
        } else if t < attack + hold {
            1.0
        } else if decay <= 0.0 {
            self.me_sustain
        } else {
            (1.0 - (t - attack - hold) / decay).max(self.me_sustain)
        }
    }

    /// The control update: the LFOs, the modulation envelope, the pitch, the region's filter.
    fn control(&mut self, r: &Region, ctx: &Ctx<'_>) {
        let sr = ctx.sr;
        let t = self.t as f32 / sr;
        self.me_value = self.modenv(t);
        let vib = tri(t, r.viblfo);
        let modl = tri(t, r.modlfo);
        let pitch = f32::from(self.note) + vib * (r.viblfo_pitch + ctx.wheel) + modl * r.modlfo_pitch + self.me_value * r.modenv_pitch + ctx.bend;
        // A bank can say any tuning and scale: kept within what a sample can be moved by, so the
        // step through the sample stays a number the loop below can wrap.
        let semis = r.scale * (pitch - r.root) + r.tune + ctx.tune;
        let semis = if semis.is_finite() { semis.clamp(-MOST_SEMIS, MOST_SEMIS) } else { 0.0 };
        let step = f64::from(2f32.powf(semis / 12.0) * r.rate / sr);
        self.step = if step.is_finite() { step.max(0.0) } else { 0.0 };
        self.vol_mod = if r.modlfo_volume.abs() > 0.05 { 10f32.powf(r.modlfo_volume * modl / 20.0) } else { 1.0 };
        let cents = modl * r.modlfo_cutoff + self.me_value * r.modenv_cutoff;
        let want = (r.cutoff * 2f32.powf(cents / 1200.0)).clamp(10.0, 100_000.0);
        // The cutoff moves at most an octave a control step (no zipper on a fast sweep).
        let hz = if self.t == 0 { want } else { want.clamp(0.5 * self.cutoff, 2.0 * self.cutoff) };
        self.cutoff = hz;
        let on = hz < 0.499 * sr;
        if on {
            self.lp.set(hz, r.q, sr);
        }
        self.lp_on = on;
        self.ctrl_left = CTRL;
    }

    /// Renders into `l` and `r` (added), with the pad's coefficients `ctx.pad` (one per sample,
    /// as long as `l`). Ends the voice when it is done.
    pub(super) fn render(&mut self, bank: &GmBank, ctx: &Ctx<'_>, l: &mut [f32], r: &mut [f32]) {
        let Some(reg) = bank.regions_of(usize::from(self.sound)).get(usize::from(self.k)).copied() else {
            *self = Voice::off();
            return;
        };
        let data = bank.data();
        let (start, end) = (reg.start as usize, reg.end as usize);
        let (ls, le) = (reg.loop_start as usize, reg.loop_end as usize);
        // A loop that ends before it starts (a broken bank) is no loop.
        let span = le.saturating_sub(ls);
        let looped = span > 0;
        let min_life = (MIN_LIFE * ctx.sr) as u32;
        for ((ol, or), c) in l.iter_mut().zip(r.iter_mut()).zip(ctx.pad.iter()) {
            if let Some(rel) = self.pending.filter(|_| self.t >= min_life) {
                self.release(Some(&reg), rel, ctx.sr);
            }
            if self.ctrl_left == 0 {
                self.control(&reg, ctx);
            }
            // The sample.
            if self.looping && looped {
                if self.pos >= le as f64 {
                    self.pos = ls as f64 + (self.pos - ls as f64) % span as f64;
                }
            } else if self.pos >= end.saturating_sub(1) as f64 {
                *self = Voice::off();
                return;
            }
            let i = self.pos.floor();
            let f = (self.pos - i) as f32;
            let i = i as usize;
            let at = |k: usize| -> f32 {
                let k = if self.looping && looped && k >= le { k - span } else { k };
                if k < start || k >= end { 0.0 } else { f32::from(data.get(k).copied().unwrap_or(0)) * (1.0 / 32_768.0) }
            };
            let (xm1, x0, x1, x2) = (if i > start { at(i - 1) } else { at(i) }, at(i), at(i + 1), at(i + 2));
            let c1 = 0.5 * (x1 - xm1);
            let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
            let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
            let mut x = ((c3 * f + c2) * f + c1) * f + x0;
            self.pos += self.step;
            // The region's filter, then the pad's (its state kept even while it passes).
            if self.lp_on {
                x = self.lp.run(x);
            }
            let [a1, a2, a3] = *c;
            let (ic1, ic2) = self.svf;
            let v3 = x - ic2;
            let v1 = a1 * ic1 + a2 * v3;
            let v2 = ic2 + a2 * ic1 + a3 * v3;
            self.svf = (crate::util::flush(2.0 * v1 - ic1), crate::util::flush(2.0 * v2 - ic2));
            if !(self.svf.0.is_finite() && self.svf.1.is_finite()) {
                self.svf = (0.0, 0.0);
            }
            if !ctx.open {
                x = if v2.is_finite() { v2 } else { 0.0 };
            }
            // The envelope.
            match self.stage {
                Stage::Delay => {
                    if self.left == 0 {
                        self.stage = Stage::Attack;
                    } else {
                        self.left -= 1;
                    }
                }
                Stage::Attack => {
                    self.env += self.attack_inc;
                    if self.env >= 1.0 {
                        self.env = 1.0;
                        self.stage = Stage::Hold;
                    }
                }
                Stage::Hold => {
                    if self.hold == 0 {
                        self.stage = Stage::Decay;
                    } else {
                        self.hold -= 1;
                    }
                }
                Stage::Decay => {
                    self.env *= self.decay_coef;
                    if self.env <= self.sustain {
                        self.env = self.sustain;
                        self.stage = Stage::Sustain;
                    }
                    if self.env < END && self.sustain < END {
                        *self = Voice::off();
                        return;
                    }
                }
                Stage::Sustain => {}
                Stage::Release => {
                    self.env *= self.release_coef;
                    if self.env < END {
                        *self = Voice::off();
                        return;
                    }
                }
            }
            if self.fade_coef < 1.0 {
                self.fade *= self.fade_coef;
                if self.fade < END {
                    *self = Voice::off();
                    return;
                }
            }
            let amp = self.env * self.vol_mod * self.fade;
            *ol += x * amp * self.gl;
            *or += x * amp * self.gr;
            self.t = self.t.saturating_add(1);
            self.ctrl_left -= 1;
        }
    }
}
