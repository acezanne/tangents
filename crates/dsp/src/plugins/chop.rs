//! tg-chop: jungle sample chopping, made for a gamepad (two sticks, two triggers, two
//! bumpers), played as well with the mouse.
//!
//! The channel's audio is recorded all the time into a ring [`BUFFER_SECONDS`] long. At rest
//! (every control centred or open, no sample held) the audio passes untouched, bit for bit.
//!
//! **Pad 2 (right stick) X: the repeat.** Off centre it repeats a slice of what just played:
//! left of centre in straight steps that halve as it goes ([`STRAIGHT`]: 1/4, 1/8, 1/16, 1/32,
//! 1/64), right of centre in triplets ([`TRIPLETS`]: 1/4t, 1/8t, 1/16t, 1/32t). The slice is
//! the grid step the moment falls in (on the transport's quarter-note clock), so the repeats
//! stay in time: its first pass is the audio as it is recorded, then it loops. Centred again,
//! the audio passes.
//!
//! **Pad 2 (right stick) Y: decay ↓ / stretch ↑** (the `shape` parameter, −1 … 1).
//! - *Down: decay*, a gate on each fragment: every time the loop comes round the fragment
//!   starts at full level (after its [`EDGE_MS`] rise) and fades to silence, `(1 − u)²`, the
//!   whole gate a fraction of
//!   the fragment ([`decay_fraction`]: the whole fragment just past the dead zone, 5 % at the
//!   end; exponential between, 22 % half way). Relative to the fragment, it is the same gesture
//!   at every repeat length: short stabs with silence between. Never shorter than
//!   [`MIN_GATE_MS`] (no click). With no repeat engaged, the decay gates the live audio the same
//!   way on the grid of the last repeat length used (1/8 until one is).
//! - *Up: stretch*, the fragment played slower without changing its pitch, in steps
//!   ([`STRETCH`]: 1.5×, 2×, 3×, 4×), and the loop made as much longer: the whole stretched
//!   fragment is heard before it repeats (a 1/16 at 2× loops every 1/8, at 1.5× every dotted
//!   1/16). With no repeat engaged, stretch does nothing.
//!
//! **Pad 1 (left stick): the slice's pitch and place.** Y is pitch in semitones, an octave each
//! way ([`semitones`]). X moves the looped slice over the recording in quarter notes
//! (`shift`): left, back into the past (up to [`MAX_SHIFT`] quarters); right, forward, towards
//! now, as far as the audio recorded since the capture reaches (a slice cannot play audio not
//! yet heard: further right holds at the newest whole quarter there is). Pitch and stretch play
//! the slice through two overlapping grains ([`GRAIN_MS`], Hann windows), the grainy jungle
//! stretch; at no pitch and no stretch the slice plays sample for sample. With no repeat, pitch
//! shifts the live audio through the same grains (heard [`GRAIN_MS`] late, an effect, not
//! reported as latency).
//!
//! **The filters**: a lowpass (`lowpass` 0 open … 1 at 150 Hz) and a highpass (`highpass` 0
//! open … 1 at 4 kHz), each 24 dB/oct with a little resonance, swept smoothly (20 ms, no
//! zipper). They come last, so they sweep the samples too.
//!
//! **The samples**: two slots, `left` and `right`, each a sample published under a number (see
//! [`samples`]), held to play (`left`/`right` 1: from the start, again on each press; 0: a
//! [`SAMPLE_FADE_MS`] fade), each with its trim. A mono sample plays on both sides; any rate is
//! resampled (linear).
//!
//! Entering and leaving the repeat, pitch or gate crossfade over [`FADE_MS`], and so does a
//! change of the repeat's length or stretch. Latency 0. The process allocates nothing (the ring
//! and grains are made in `prepare`); denormals are flushed.

pub mod samples;

use crate::biquad::{Biquad, FilterType};
use crate::params::{Params, lin, param_plumbing, toggle};
use crate::util::{flush, frames_in, ms_to_samples, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Transport, Unit};
use samples::ChopSample;
use std::sync::Arc;

/// How much audio is kept (four bars at 60 bpm).
pub const BUFFER_SECONDS: f32 = 16.0;
/// The centre of a pad axis that does nothing (a stick's rest is never exactly 0).
pub const DEAD: f32 = 0.12;
/// The grains' length.
pub const GRAIN_MS: f32 = 30.0;
/// The crossfade in and out of the effect.
pub const FADE_MS: f32 = 5.0;
/// Each repeat's edges (no click where it loops).
pub const EDGE_MS: f32 = 1.0;
/// A released sample's fade.
pub const SAMPLE_FADE_MS: f32 = 10.0;
/// The stretch steps (how much slower, and how much longer the loop).
pub const STRETCH: [f64; 4] = [1.5, 2.0, 3.0, 4.0];
/// The decay's shortest gate, as a fraction of the fragment (at the end of the travel).
pub const DECAY_MIN: f32 = 0.05;
/// The decay's shortest gate in time, whatever the fragment.
pub const MIN_GATE_MS: f32 = 2.0;
/// The repeat length the decay gates the live audio on before any repeat was used.
pub const GATE_DEFAULT_Q: f64 = 0.5;
/// How far back (quarter notes) the slice moves.
pub const MAX_SHIFT: i32 = 16;
/// The repeat lengths in quarter notes, left of centre and right of it.
pub const STRAIGHT: [(f64, &str); 5] = [(1.0, "1/4"), (0.5, "1/8"), (0.25, "1/16"), (0.125, "1/32"), (0.0625, "1/64")];
pub const TRIPLETS: [(f64, &str); 4] = [(2.0 / 3.0, "1/4t"), (1.0 / 3.0, "1/8t"), (1.0 / 6.0, "1/16t"), (1.0 / 12.0, "1/32t")];
/// The filters' ends.
pub const LOWPASS_HZ: (f32, f32) = (20_000.0, 150.0);
pub const HIGHPASS_HZ: (f32, f32) = (20.0, 4_000.0);
/// The default slots' sample numbers (the host publishes its bundled samples under them).
pub const LEFT_DEFAULT: u32 = 1;
pub const RIGHT_DEFAULT: u32 = 2;

static CHOP_PARAMS: [ParamInfo; 12] = [
    lin("lowpass", "Lowpass", 0.0, 1.0, 0.0, Unit::None),
    lin("highpass", "Highpass", 0.0, 1.0, 0.0, Unit::None),
    lin("pitch", "Pitch", -12.0, 12.0, 0.0, Unit::Semitones),
    lin("shape", "Decay / stretch", -1.0, 1.0, 0.0, Unit::None),
    lin("repeat", "Repeat", -1.0, 1.0, 0.0, Unit::None),
    lin("shift", "Slice move", -1.0, 1.0, 0.0, Unit::None),
    toggle("left", "Left sample", false),
    toggle("right", "Right sample", false),
    lin("left_trim", "Left trim", -24.0, 6.0, 0.0, Unit::Db),
    lin("right_trim", "Right trim", -24.0, 6.0, 0.0, Unit::Db),
    lin("left_sample", "Left sample number", 0.0, 16_777_215.0, LEFT_DEFAULT as f32, Unit::None),
    lin("right_sample", "Right sample number", 0.0, 16_777_215.0, RIGHT_DEFAULT as f32, Unit::None),
];

pub static CHOP_INFO: PluginInfo = PluginInfo {
    id: "tg-chop",
    name: "tg-chop",
    short_name: "tg-chop",
    category: Category::Other,
    params: &CHOP_PARAMS,
    is_instrument: false,
    audiosuite: false,
};

/// How far past the dead centre an axis is, 0 … 1 (0 inside it).
fn travel(x: f32) -> f32 {
    ((x.abs() - DEAD) / (1.0 - DEAD)).clamp(0.0, 1.0)
}

/// The repeat for pad 2's X: its length in quarter notes, whether a triplet, and its name; none
/// at the centre.
pub fn repeat_step(x: f32) -> Option<(f64, bool, &'static str)> {
    if x.abs() <= DEAD || !x.is_finite() {
        return None;
    }
    let steps: &[(f64, &str)] = if x < 0.0 { &STRAIGHT } else { &TRIPLETS };
    let i = ((travel(x) * steps.len() as f32).ceil() as usize).clamp(1, steps.len()) - 1;
    steps.get(i).map(|(q, name)| (*q, x > 0.0, *name))
}

/// The stepped axes' hysteresis (of an axis's −1 … 1): a step changes only once the axis is
/// this far past its edge, so a stick resting on an edge does not flicker between two.
pub const HYSTERESIS: f32 = 0.03;

/// The step of a stepped axis at `x` (−1 … 1): 0 in the dead centre, −k (1 … `left`) left of
/// it, k (1 … `right`) right of it, keeping `held` while `x` is within [`HYSTERESIS`] of it.
pub fn stepped(x: f32, left: usize, right: usize, held: i32) -> i32 {
    let raw = |x: f32| -> i32 {
        if !x.is_finite() || x.abs() <= DEAD {
            return 0;
        }
        let n = if x < 0.0 { left } else { right };
        let k = ((travel(x) * n as f32).ceil() as i32).clamp(1, n.max(1) as i32);
        if x < 0.0 { -k } else { k }
    };
    let (lo, hi) = (raw(x - HYSTERESIS), raw(x + HYSTERESIS));
    if (lo..=hi).contains(&held) { held } else { raw(x) }
}

/// The repeat of step `k` (see [`stepped`]: straight left, triplets right).
fn step_of(k: i32) -> Option<(f64, bool, &'static str)> {
    let list: &[(f64, &str)] = if k < 0 { &STRAIGHT } else { &TRIPLETS };
    let i = usize::try_from(k.unsigned_abs()).ok()?.checked_sub(1)?;
    list.get(i).map(|(q, name)| (*q, k > 0, *name))
}

/// The slice's move for pad 1's X in quarter notes: negative back (left), positive forward
/// (right).
pub fn shift_quarters(x: f32) -> i32 {
    stepped(x, MAX_SHIFT as usize, MAX_SHIFT as usize, 0)
}

/// The pitch in whole semitones.
pub fn semitones(p: f32) -> i32 {
    if p.is_finite() { p.round().clamp(-12.0, 12.0) as i32 } else { 0 }
}

/// The stretch of step `k` (see [`stepped`]; 1 at the centre or below it).
fn stretch_of(k: i32) -> f64 {
    usize::try_from(k).ok().and_then(|k| k.checked_sub(1)).and_then(|i| STRETCH.get(i)).copied().unwrap_or(1.0)
}

/// How much slower the slice plays (and how much longer its loop) for pad 2's Y: 1 at the
/// centre or below it, then the [`STRETCH`] steps up to 4 at the top.
pub fn stretch(y: f32) -> f64 {
    stretch_of(stepped(y, 1, STRETCH.len(), 0))
}

/// Each fragment's gate for pad 2's Y, as a fraction of the fragment (1 just past the centre,
/// [`DECAY_MIN`] at the bottom); none at the centre or above it.
pub fn decay_fraction(y: f32) -> Option<f32> {
    (y.is_finite() && y < -DEAD).then(|| DECAY_MIN.powf(travel(y)))
}

/// The gate's level `t` samples into a fragment of `len`, gated to `fraction` of it (no
/// shorter than `min` samples): full for the first `hold` samples (the loop point's rise), then
/// `(1 − u)²` down to silence at the gate's end.
pub fn gate_level(t: u64, len: u64, fraction: f32, min: f32, hold: f32) -> f32 {
    let g = (len as f32 * fraction).max(min).max(hold + 1.0);
    let t = t as f32;
    if t < hold {
        return 1.0;
    }
    let u = (t - hold) / (g - hold);
    if u >= 1.0 { 0.0 } else { (1.0 - u) * (1.0 - u) }
}

/// The lowpass's corner for its travel (0 open).
pub fn lowpass_hz(t: f32) -> f32 {
    LOWPASS_HZ.0 * (LOWPASS_HZ.1 / LOWPASS_HZ.0).powf(t.clamp(0.0, 1.0))
}

/// The highpass's corner for its travel (0 open).
pub fn highpass_hz(t: f32) -> f32 {
    HIGHPASS_HZ.0 * (HIGHPASS_HZ.1 / HIGHPASS_HZ.0).powf(t.clamp(0.0, 1.0))
}

/// What the panel shows: the repeat playing (its name), where in it, the slice's move, and the
/// samples sounding.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChopReading {
    pub repeat: Option<&'static str>,
    /// How far through the repeat (0 … 1).
    pub phase: f32,
    /// The slice's move in quarter notes, as it plays (forward held to what there is).
    pub shift: i32,
    pub sounding: [bool; 2],
}

/// The repeat being played: its step, its slice's length (samples), its stretch (the loop is
/// `period × k` long), where in it (samples since the capture), and where its slice began (the
/// recording's sample count).
#[derive(Debug, Clone, Copy)]
struct Rep {
    q: f64,
    period: u64,
    k: f64,
    t: u64,
    anchor: u64,
}

impl Rep {
    /// The loop's length: the slice stretched.
    fn len(&self) -> u64 {
        ((self.period as f64 * self.k).round() as u64).max(1)
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Grain {
    age: u32,
    base: f64,
}

#[derive(Default)]
struct Voice {
    sample: Option<Arc<ChopSample>>,
    pos: f64,
    on: bool,
    gain: f32,
    released: bool,
}

pub struct Chop {
    p: Params,
    sr: f32,
    ch: usize,
    tempo: f64,
    /// The quarter-note clock at the next block's start.
    quarters: f64,
    ring: [Vec<f32>; 2],
    /// Samples recorded so far (the next one's index is this modulo the ring's length).
    written: u64,
    fade: f32,
    rep: Option<Rep>,
    /// The stepped axes' steps (see [`stepped`]): the repeat's, the slice move's (forward
    /// positive), the stretch's (up positive).
    rep_k: i32,
    shift_k: i32,
    stretch_k: i32,
    /// The last repeat's length (quarters): the grid the decay gates live audio on.
    last_q: f64,
    /// The repeat before a length change and its grains, fading out (samples left).
    old: Option<(Rep, [Grain; 2], u32)>,
    grains: [Grain; 2],
    grain_len: u32,
    lp: [[Biquad; 2]; 2],
    hp: [[Biquad; 2]; 2],
    lp_s: f32,
    hp_s: f32,
    smooth_k: f32,
    tick: u32,
    voices: [Voice; 2],
    gates: [bool; 2],
    reading: ChopReading,
}

impl Default for Chop {
    fn default() -> Self {
        Self::new()
    }
}

impl Chop {
    pub fn new() -> Chop {
        Chop {
            p: Params::new(&CHOP_PARAMS),
            sr: 48_000.0,
            ch: 2,
            tempo: 120.0,
            quarters: 0.0,
            ring: [Vec::new(), Vec::new()],
            written: 0,
            fade: 0.0,
            rep: None,
            rep_k: 0,
            shift_k: 0,
            stretch_k: 0,
            last_q: GATE_DEFAULT_Q,
            old: None,
            grains: [Grain::default(); 2],
            grain_len: 1440,
            lp: Default::default(),
            hp: Default::default(),
            lp_s: 0.0,
            hp_s: 0.0,
            smooth_k: 0.001,
            tick: 0,
            voices: [Voice::default(), Voice::default()],
            gates: [false; 2],
            reading: ChopReading::default(),
        }
    }

    fn update(&mut self) {}

    pub fn reading(&self) -> ChopReading {
        self.reading
    }

    fn cap(&self) -> u64 {
        self.ring[0].len().max(1) as u64
    }

    /// The recording at absolute sample `i` (fractional: linear), channel `c`; silence for
    /// what was never recorded or has been overwritten.
    #[inline]
    fn read(&self, c: usize, i: f64) -> f32 {
        let cap = self.cap();
        if i < 0.0 {
            return 0.0;
        }
        let a = i.floor();
        let frac = (i - a) as f32;
        let a = a as u64;
        let get = |k: u64| -> f32 {
            if k >= self.written || k + cap <= self.written {
                return 0.0;
            }
            self.ring[c].get((k % cap) as usize).copied().unwrap_or(0.0)
        };
        let x0 = get(a);
        if frac == 0.0 { x0 } else { x0 + (get(a + 1) - x0) * frac }
    }

    /// Samples per quarter note now.
    fn spq(&self) -> f64 {
        f64::from(self.sr) * 60.0 / self.tempo
    }

    fn set_filters(&mut self) {
        let sr = self.sr;
        let (lq, hq) = ([0.54, 1.6], [0.54, 1.3]);
        let lf = lowpass_hz(self.lp_s).min(0.45 * sr);
        let hf = highpass_hz(self.hp_s).min(0.45 * sr);
        for c in 0..2 {
            for s in 0..2 {
                self.lp[c][s].set(FilterType::LowPass, lf, lq[s], 0.0, sr);
                self.hp[c][s].set(FilterType::HighPass, hf, hq[s], 0.0, sr);
            }
        }
    }

    /// The slice's start for repeat `r` at its move `shift` (quarters): back as asked, forward
    /// only as far as recorded since the capture, inside the ring.
    fn slice_start(&self, r: &Rep, shift: i32) -> (u64, i32) {
        let spq = self.spq();
        // Whole passes recorded since the capture: as far forward as there is audio.
        let done = r.t - r.t % r.period.max(1);
        let ahead = (done as f64 / spq).floor() as i32;
        let shift = shift.min(ahead.max(0));
        let s = r.anchor as i64 + (f64::from(shift) * spq).round() as i64;
        // Not so far back that the ring overwrites it while it plays.
        let oldest = if self.written > self.cap() { (self.written - self.cap()) as i64 + r.len() as i64 + i64::from(self.grain_len) * 2 } else { 0 };
        (s.max(oldest.min(r.anchor as i64)).max(0) as u64, shift)
    }

    /// One sample of the effect for channels `x` (recorded already), into `x`.
    fn chop(&mut self, x: &mut [f32; 2], n: usize) {
        let step = step_of(self.rep_k);
        let semis = semitones(self.p.v(2));
        let decay = decay_fraction(self.p.v(3));
        let k = stretch_of(self.stretch_k);
        let want = step.is_some() || semis != 0 || decay.is_some();
        let xfade = ms_to_samples(FADE_MS, self.sr).max(1.0);
        let fade_step = 1.0 / xfade;
        self.fade = if want { (self.fade + fade_step).min(1.0) } else { (self.fade - fade_step).max(0.0) };
        let now = self.written - 1;
        let spq = self.spq();
        // (Re)captured on a new step; kept while it fades out.
        match (step, self.rep) {
            (Some((q, ..)), r) if r.is_none_or(|r| r.q != q) => {
                // A length change while heard: the old repeat fades out under the new one.
                self.old = r.filter(|_| self.fade > 0.0).map(|r| (r, self.grains, xfade as u32));
                let qn = self.quarters + n as f64 / spq;
                let period = (q * spq).round().max(1.0) as u64;
                let into = ((qn.rem_euclid(q)) * spq).round() as u64 % period;
                self.rep = Some(Rep { q, period, k, t: into, anchor: now.saturating_sub(into) });
                self.last_q = q;
                self.grains = [Grain { age: 0, base: into as f64 / k }, Grain { age: self.grain_len / 2, base: into as f64 / k }];
            }
            // A stretch change: the same slice, its loop longer or shorter, the old faded out.
            (Some(_), Some(r)) if (r.k - k).abs() > 1e-9 => {
                self.old = (self.fade > 0.0).then_some((r, self.grains, xfade as u32));
                self.rep = Some(Rep { k, ..r });
            }
            // Let go: the repeat fades out under what is wanted now (or the dry).
            (None, Some(r)) => {
                self.old = (self.fade > 0.0).then_some((r, self.grains, xfade as u32));
                self.rep = None;
                self.grains = [Grain { age: 0, base: 0.0 }, Grain { age: self.grain_len / 2, base: now as f64 }];
            }
            _ => {}
        }
        if self.fade <= 0.0 {
            self.old = None;
            self.reading.repeat = None;
            return;
        }
        let ratio = 2f64.powf(f64::from(semis) / 12.0);
        let mut wet = if let Some(r) = self.rep {
            let mut g = self.grains;
            let (out, shift) = self.repeat_out(r, &mut g, ratio, semis, decay, now);
            self.grains = g;
            self.reading.shift = shift;
            self.rep = Some(Rep { t: r.t + 1, ..r });
            self.reading.repeat = step.map(|s| s.2);
            self.reading.phase = (r.t % r.len()) as f32 / r.len() as f32;
            out
        } else {
            self.reading.repeat = None;
            self.live_out(*x, ratio, semis, decay, now, n)
        };
        // The repeat before a change, faded out under what plays now (no click).
        if let Some((o, mut g, left)) = self.old {
            let (prev, _) = self.repeat_out(o, &mut g, ratio, semis, decay, now);
            let k = left as f32 / xfade;
            for c in 0..2 {
                wet[c] = wet[c] * (1.0 - k) + prev[c] * k;
            }
            self.old = (left > 1).then_some((Rep { t: o.t + 1, ..o }, g, left - 1));
        }
        for c in 0..2 {
            x[c] = flush(x[c] + (wet[c] - x[c]) * self.fade);
        }
    }

    /// One sample of the live audio `x` with no repeat: pitched through the grains (reading
    /// behind now, far enough not to pass it), gated by the decay on the last repeat's grid.
    fn live_out(&mut self, x: [f32; 2], ratio: f64, semis: i32, decay: Option<f32>, now: u64, n: usize) -> [f32; 2] {
        let mut out = x;
        if semis != 0 {
            let d = f64::from(self.grain_len) * (ratio.max(1.0) - 1.0) + 2.0;
            out = [0.0; 2];
            for g in 0..2 {
                let gr = self.grains[g];
                let base = if gr.age == 0 { now as f64 - d } else { gr.base };
                let i = (base + f64::from(gr.age) * ratio).min(now as f64);
                let w = hann(gr.age, self.grain_len);
                for (c, o) in out.iter_mut().enumerate() {
                    *o += w * self.read(c, i);
                }
                self.grains[g] = Grain { age: (gr.age + 1) % self.grain_len, base };
            }
        }
        if let Some(f) = decay {
            let spq = self.spq();
            let len = (self.last_q * spq).round().max(1.0) as u64;
            let qn = self.quarters + n as f64 / spq;
            let t = ((qn.rem_euclid(self.last_q)) * spq).round() as u64 % len;
            let edge = ms_to_samples(EDGE_MS, self.sr).max(1.0);
            let env = gate_level(t, len, f, ms_to_samples(MIN_GATE_MS, self.sr), edge) * (t as f32 / edge).min(1.0);
            out = out.map(|o| o * env);
        }
        out
    }

    /// One sample of repeat `r` with its grains `g` (moved on), and the slice's move as heard.
    fn repeat_out(&self, r: Rep, g: &mut [Grain; 2], ratio: f64, semis: i32, decay: Option<f32>, now: u64) -> ([f32; 2], i32) {
        let (s, shift) = self.slice_start(&r, self.shift_k);
        let len = r.len();
        let t = r.t % len;
        let edge = ms_to_samples(EDGE_MS, self.sr).max(1.0);
        // Each loop point is eased (the first pass begins mid-slice, live: not there).
        let rise = if r.t < len { 1.0 } else { (t as f32 / edge).min(1.0) };
        let mut env = rise.min((len - t) as f32 / edge).min(1.0);
        if let Some(f) = decay {
            env *= gate_level(t, len, f, ms_to_samples(MIN_GATE_MS, self.sr), edge);
        }
        let newest = now as f64;
        let mut out = [0.0f32; 2];
        if semis == 0 && (r.k - 1.0).abs() < 1e-9 {
            let i = (s + t) as f64;
            for (c, o) in out.iter_mut().enumerate() {
                *o = self.read(c, i.min(newest));
            }
        } else {
            let src = t as f64 / r.k;
            let p = r.period as f64;
            for gr in g.iter_mut() {
                let base = if gr.age == 0 { src } else { gr.base };
                let pos = (base + f64::from(gr.age) * ratio).rem_euclid(p);
                let w = hann(gr.age, self.grain_len);
                let i = (s as f64 + pos).min(newest);
                for (c, o) in out.iter_mut().enumerate() {
                    *o += w * self.read(c, i);
                }
                *gr = Grain { age: (gr.age + 1) % self.grain_len, base };
            }
        }
        (out.map(|o| o * env), shift)
    }

    /// The stepped axes, with their hysteresis (at block rate).
    fn steps(&mut self) {
        self.rep_k = stepped(self.p.v(4), STRAIGHT.len(), TRIPLETS.len(), self.rep_k);
        self.shift_k = stepped(self.p.v(5), MAX_SHIFT as usize, MAX_SHIFT as usize, self.shift_k);
        self.stretch_k = stepped(self.p.v(3), 1, STRETCH.len(), self.stretch_k).max(0);
    }

    /// The samples' gates: a press starts the slot's sample from its start, a release fades it.
    fn gate(&mut self) {
        for k in 0..2 {
            let on = self.p.on(6 + k);
            if on && !self.gates[k] {
                let number = self.p.v(10 + k).round().max(0.0) as u32;
                if let Some(found) = samples::lookup(number) {
                    let v = &mut self.voices[k];
                    v.sample = found;
                    v.pos = 0.0;
                    v.on = v.sample.is_some();
                    v.gain = 1.0;
                    v.released = false;
                }
            } else if !on && self.gates[k] {
                self.voices[k].released = true;
            }
            self.gates[k] = on;
        }
    }

    /// One sample of the slots, added to `x`.
    fn play(&mut self, x: &mut [f32; 2]) {
        let fade = 1.0 / ms_to_samples(SAMPLE_FADE_MS, self.sr).max(1.0);
        for k in 0..2 {
            let trim = 10f32.powf(self.p.v(8 + k) / 20.0);
            let sr = self.sr;
            let v = &mut self.voices[k];
            if !v.on {
                continue;
            }
            let Some(s) = v.sample.as_ref() else {
                v.on = false;
                continue;
            };
            let len = s.len();
            let i = v.pos.floor() as usize;
            if i + 1 >= len {
                v.on = false;
                continue;
            }
            let frac = (v.pos - v.pos.floor()) as f32;
            for (c, o) in x.iter_mut().enumerate() {
                let (a, b) = (s.at(c, i), s.at(c, i + 1));
                *o += (a + (b - a) * frac) * v.gain * trim;
            }
            v.pos += f64::from(s.rate / sr);
            if v.released {
                v.gain -= fade;
                if v.gain <= 0.0 {
                    v.on = false;
                }
            }
        }
    }
}

/// A Hann window's value at `age` of `len`.
#[inline]
fn hann(age: u32, len: u32) -> f32 {
    let u = age as f32 / len.max(1) as f32;
    0.5 - 0.5 * (std::f32::consts::TAU * u).cos()
}

impl Plugin for Chop {
    param_plumbing!(CHOP_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        let cap = (BUFFER_SECONDS * self.sr).ceil() as usize;
        self.ring = [vec![0.0; cap], vec![0.0; cap]];
        self.grain_len = ms_to_samples(GRAIN_MS, self.sr).max(16.0) as u32;
        self.smooth_k = 1.0 - (-1.0 / ms_to_samples(20.0, self.sr).max(1.0)).exp();
        self.reset();
    }

    fn reset(&mut self) {
        self.ring.iter_mut().for_each(|r| r.fill(0.0));
        self.written = 0;
        self.fade = 0.0;
        self.rep = None;
        self.rep_k = 0;
        self.shift_k = 0;
        self.stretch_k = 0;
        self.last_q = GATE_DEFAULT_Q;
        self.old = None;
        self.grains = [Grain::default(); 2];
        self.lp_s = self.p.v(0);
        self.hp_s = self.p.v(1);
        self.set_filters();
        self.lp.iter_mut().flatten().for_each(Biquad::reset);
        self.hp.iter_mut().flatten().for_each(Biquad::reset);
        for v in &mut self.voices {
            v.on = false;
        }
        self.gates = [false; 2];
        self.reading = ChopReading::default();
    }

    fn set_transport(&mut self, t: &Transport) {
        if t.tempo.is_finite() && t.tempo > 1.0 {
            self.tempo = t.tempo;
        }
        if t.playing && t.quarters.is_finite() {
            self.quarters = t.quarters;
        }
    }

    fn chop_reading(&self) -> Option<ChopReading> {
        Some(self.reading)
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.released = true;
        }
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len()).min(2);
        if ch == 0 || self.ring[0].is_empty() {
            return;
        }
        let frames = frames_in(io, frames, ch);
        self.steps();
        self.gate();
        let cap = self.cap();
        let (lp_t, hp_t) = (self.p.v(0), self.p.v(1));
        for n in 0..frames {
            let mut x = [0.0f32; 2];
            for (c, v) in x.iter_mut().enumerate() {
                let s = io[c.min(ch - 1)].get(n).copied().unwrap_or(0.0);
                *v = if s.is_finite() { s } else { 0.0 };
            }
            let dry = x;
            let at = (self.written % cap) as usize;
            for c in 0..2 {
                self.ring[c][at] = x[c];
            }
            self.written += 1;
            self.chop(&mut x, n);
            self.play(&mut x);
            // The filters, swept smoothly; run open all the time, heard only when closed.
            self.lp_s += (lp_t - self.lp_s) * self.smooth_k;
            self.hp_s += (hp_t - self.hp_s) * self.smooth_k;
            if lp_t == 0.0 && self.lp_s < 1e-4 {
                self.lp_s = 0.0;
            }
            if hp_t == 0.0 && self.hp_s < 1e-4 {
                self.hp_s = 0.0;
            }
            self.tick = self.tick.wrapping_add(1);
            if self.tick.is_multiple_of(32) && (self.lp_s > 0.0 || self.hp_s > 0.0 || lp_t > 0.0 || hp_t > 0.0) {
                self.set_filters();
            }
            for (c, v) in x.iter_mut().enumerate().take(ch) {
                let [h0, h1] = &mut self.hp[c];
                let h = h1.process_sample(h0.process_sample(*v));
                let [l0, l1] = &mut self.lp[c];
                let l = l1.process_sample(l0.process_sample(if self.hp_s > 0.0 { h } else { *v }));
                if self.lp_s > 0.0 {
                    *v = flush(l);
                } else if self.hp_s > 0.0 {
                    *v = flush(h);
                }
            }
            if x != dry || self.fade > 0.0 {
                for (c, b) in io.iter_mut().enumerate().take(ch) {
                    if let Some(s) = b.get_mut(n) {
                        *s = x[c];
                    }
                }
            }
        }
        self.quarters += frames as f64 / self.spq();
        self.reading.sounding = [self.voices[0].on, self.voices[1].on];
    }
}

#[cfg(test)]
mod tests;
