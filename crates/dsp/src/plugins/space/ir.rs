//! tg-space's impulse responses: what a file holds (mono, stereo, true stereo, first-order
//! B-format in either channel order), made ready (decoded to paths, started at its onset,
//! capped, normalised), reshaped (size, decay, length) and resampled; and the generated spaces.
//!
//! **Paths.** A mono response plays on both sides; a stereo one left to left and right to right
//! (a stereo pair of microphones heard from a source between the speakers keeps its image); a
//! true-stereo one (four channels: left to left, left to right, right to left, right to right)
//! as it says.
//!
//! **B-format** (first order, four channels: an omni `W` and three figure-eights `X` front, `Y`
//! left, `Z` up) is heard through a pair of virtual cardioids 110° apart (as ORTF), pointing
//! 55° left and right: `0.5·(w + cos θ·x + sin θ·y)`, `w` the omni at the figure-eights' scale.
//! FuMa files keep `W X Y Z` with `W` 3 dB down (`w = √2·W`); AmbiX files keep `W Y Z X` with
//! SN3D (`w = W`). A file says which in its hint; without one, the convention is told from `W`'s
//! level: for any sound field, a plane wave or diffuse, `W`'s energy is the three
//! figure-eights' together in SN3D and half of it in FuMa (threshold: 1/√2). Files that mix the
//! two (FuMa order at SN3D, say) need the hint.

use super::conv::Kernel;
use crate::util::Rng;

/// The longest response kept (seconds); longer ones are cut, with a fade.
pub const MAX_SECONDS: f32 = 12.0;
/// The level below which a file's leading samples are taken as silence before its onset (dB
/// under its peak), and how much is kept before the onset (seconds).
const ONSET_DB: f32 = -40.0;
const ONSET_KEEP: f32 = 0.001;

/// What a file's channels are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    Mono,
    Stereo,
    TrueStereo,
    BformatFuma,
    BformatAmbix,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Mono => "mono",
            Format::Stereo => "stereo",
            Format::TrueStereo => "true stereo",
            Format::BformatFuma => "b-format (fuma)",
            Format::BformatAmbix => "b-format (ambix)",
        }
    }
}

/// A response ready to use: its rate, and its channels as paths (one: mono; two: left, right;
/// four: true stereo).
#[derive(Clone, Debug, PartialEq)]
pub struct SpaceIr {
    pub rate: f32,
    pub channels: Vec<Vec<f32>>,
}

impl SpaceIr {
    pub fn len(&self) -> usize {
        self.channels.iter().map(Vec::len).max().unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn seconds(&self) -> f32 {
        self.len() as f32 / self.rate.max(1.0)
    }

    /// Bytes its samples take.
    pub fn bytes(&self) -> usize {
        self.channels.iter().map(|c| c.len() * 4).sum()
    }

    /// `(input, output, taps)` for the convolver.
    pub fn paths(&self) -> Vec<(usize, usize, &[f32])> {
        let c = &self.channels;
        match c.len() {
            1 => vec![(0, 0, &c[0][..]), (1, 1, &c[0][..])],
            4 => vec![(0, 0, &c[0][..]), (0, 1, &c[1][..]), (1, 0, &c[2][..]), (1, 1, &c[3][..])],
            _ => c.iter().take(2).enumerate().map(|(i, h)| (i, i, &h[..])).collect(),
        }
    }

    pub fn kernel(&self) -> Kernel {
        Kernel::new(&self.paths())
    }

    /// Its energy envelope for drawing: `bins` levels (dB, the loudest 0) across its length.
    pub fn envelope(&self, bins: usize) -> Vec<f32> {
        let len = self.len().max(1);
        let bins = bins.max(1);
        let mut e = vec![0.0f32; bins];
        for ch in &self.channels {
            for (i, x) in ch.iter().enumerate() {
                e[i * bins / len] += x * x;
            }
        }
        let per = (len as f32 / bins as f32).max(1.0);
        let top = e.iter().copied().fold(0.0, f32::max).max(1e-20);
        e.iter().map(|v| (10.0 * ((v / per).max(1e-20) / (top / per)).log10()).max(-90.0)).collect()
    }
}

/// What [`prepare`] did to a file (for the credits' "modified from the original").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prepared {
    /// The format it was read as, and whether that was told from the file (no hint).
    pub format: Format,
    pub guessed: bool,
    /// Seconds of leading silence taken off, and whether it was cut at [`MAX_SECONDS`].
    pub onset: f32,
    pub cut: bool,
}

impl Prepared {
    /// "modified from the original: …", the changes in words.
    pub fn changes(&self) -> Vec<String> {
        let mut out = Vec::new();
        if matches!(self.format, Format::BformatFuma | Format::BformatAmbix) {
            out.push(format!("decoded from first-order {} to stereo (two cardioids at ±55°)", self.format.label()));
        }
        if self.onset >= 0.0005 {
            out.push(format!("started at its onset ({:.0} ms of silence removed)", self.onset * 1000.0));
        }
        if self.cut {
            out.push(format!("cut to {MAX_SECONDS:.0} s with a fade-out"));
        }
        out.push("level normalised".into());
        out
    }
}

/// A file's channels made ready: decoded to paths by `format` (told from the channels when
/// `None`), kept at `rate`, started at its onset, cut at [`MAX_SECONDS`] and normalised.
pub fn prepare(rate: f32, mut channels: Vec<Vec<f32>>, format: Option<Format>) -> Result<(SpaceIr, Prepared), String> {
    let guessed = format.is_none();
    if !(rate.is_finite() && rate >= 1000.0) {
        return Err("not a sample rate".into());
    }
    for c in &mut channels {
        for x in c.iter_mut() {
            *x = if x.is_finite() { x.clamp(-8.0, 8.0) } else { 0.0 };
        }
    }
    let format = match (format, channels.len()) {
        (Some(f), _) => f,
        (None, 1) => Format::Mono,
        (None, 2) => Format::Stereo,
        (None, 4) => detect_bformat(&channels),
        (None, n) => return Err(format!("{n} channels: a response has 1, 2 or 4")),
    };
    let need = match format {
        Format::Mono => 1,
        Format::Stereo => 2,
        _ => 4,
    };
    if channels.len() < need {
        return Err(format!("{} channels, {} needs {need}", channels.len(), format.label()));
    }
    channels.truncate(need);
    let channels = match format {
        Format::BformatFuma => bformat_to_stereo(&channels, [0, 1, 2], std::f32::consts::SQRT_2),
        Format::BformatAmbix => bformat_to_stereo(&channels, [0, 3, 1], 1.0),
        _ => channels,
    };
    let mut ir = SpaceIr { rate, channels };
    if ir.channels.iter().all(|c| c.iter().all(|x| *x == 0.0)) {
        return Err("silent".into());
    }
    let before = ir.len();
    start_at_onset(&mut ir);
    let onset = (before - ir.len()) as f32 / rate;
    let cut = ir.len() as f32 > MAX_SECONDS * rate;
    cap(&mut ir, MAX_SECONDS);
    normalise(&mut ir);
    Ok((ir, Prepared { format, guessed, onset, cut }))
}

/// FuMa or AmbiX, from the level of `W` against the figure-eights (see the module notes);
/// AmbiX when it cannot tell.
pub fn detect_bformat(ch: &[Vec<f32>]) -> Format {
    let e = |c: Option<&Vec<f32>>| c.map_or(0.0, |c| c.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>());
    let w = e(ch.first());
    let xyz: f64 = (1..4).map(|i| e(ch.get(i))).sum();
    if xyz > 0.0 && w / xyz < std::f64::consts::FRAC_1_SQRT_2 { Format::BformatFuma } else { Format::BformatAmbix }
}

/// Two virtual cardioids 55° left and right from `W`, `X`, `Y` at `idx`, `W` scaled by
/// `w_gain` to the figure-eights' scale.
fn bformat_to_stereo(ch: &[Vec<f32>], idx: [usize; 3], w_gain: f32) -> Vec<Vec<f32>> {
    let (w, x, y) = (&ch[idx[0]], &ch[idx[1]], &ch[idx[2]]);
    let (s, c) = 55f32.to_radians().sin_cos();
    let n = w.len().min(x.len()).min(y.len());
    let side = |sign: f32| (0..n).map(|i| 0.5 * (w_gain * w[i] + c * x[i] + sign * s * y[i])).collect();
    vec![side(1.0), side(-1.0)]
}

/// Leading silence (more than [`ONSET_DB`] under the peak) taken off, a millisecond kept.
fn start_at_onset(ir: &mut SpaceIr) {
    let peak = ir.channels.iter().flatten().fold(0.0f32, |m, x| m.max(x.abs()));
    let floor = peak * 10f32.powf(ONSET_DB / 20.0);
    let first = ir.channels.iter().filter_map(|c| c.iter().position(|x| x.abs() >= floor)).min().unwrap_or(0);
    let from = first.saturating_sub((ONSET_KEEP * ir.rate) as usize);
    if from > 0 {
        for c in &mut ir.channels {
            c.drain(..from.min(c.len()));
        }
    }
}

/// Cut at `seconds`, the last tenth (at least 50 ms) faded out.
fn cap(ir: &mut SpaceIr, seconds: f32) {
    let max = (seconds * ir.rate) as usize;
    for c in &mut ir.channels {
        if c.len() > max {
            c.truncate(max);
            fade_out(c, ir.rate);
        }
    }
}

fn fade_out(c: &mut [f32], rate: f32) {
    let n = c.len();
    let f = ((n / 10).max((0.05 * rate) as usize)).min(n);
    for i in 0..f {
        let g = 0.5 + 0.5 * (std::f32::consts::PI * (i + 1) as f32 / f as f32).cos();
        c[n - f + i] *= g;
    }
}

/// Scaled so white noise comes out as loud as it goes in (each output's power gain 1).
fn normalise(ir: &mut SpaceIr) {
    let e: f32 = ir.channels.iter().flatten().map(|x| x * x).sum();
    // Outputs: two for every layout (a mono response feeds both).
    let per_output = match ir.channels.len() {
        1 => e,
        _ => e / 2.0,
    };
    if per_output > 0.0 {
        let g = 1.0 / per_output.sqrt();
        ir.channels.iter_mut().flatten().for_each(|x| *x *= g);
    }
}

/// How a response is reshaped: `size` (0…1: half to twice as long, by stretching time), `decay`
/// (0…1: shorter … longer, by an exponential slope; the middle leaves it), `length` (seconds:
/// cut there, faded).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub size: f32,
    pub decay: f32,
    pub length: f32,
}

impl Default for Shape {
    fn default() -> Self {
        Shape { size: 0.5, decay: 0.5, length: MAX_SECONDS }
    }
}

impl Shape {
    /// The time stretch: 0.5 … 2.
    pub fn stretch(&self) -> f32 {
        2f32.powf(2.0 * self.size.clamp(0.0, 1.0) - 1.0)
    }

    /// The decay slope (1/s): positive shortens.
    pub fn slope(&self) -> f32 {
        (0.5 - self.decay.clamp(0.0, 1.0)) * 12.0
    }
}

/// Longest boost the decay gives a late tail (+12 dB).
const DECAY_MAX_GAIN: f32 = 4.0;

/// `base` (at its rate) at `rate`, reshaped by `shape`.
pub fn reshaped(base: &SpaceIr, rate: f32, shape: Shape) -> SpaceIr {
    let stretch = shape.stretch();
    // Time stretch and rate change in one pass: output sample `n` reads input time
    // `n / rate / stretch`.
    let step = f64::from(base.rate) / f64::from(rate) / f64::from(stretch);
    let len_out = (((base.len() as f64) / step) as usize).min((shape.length.clamp(0.05, MAX_SECONDS) * rate) as usize).max(1);
    let k = shape.slope();
    let full = ((base.len() as f64) / step) as usize;
    let mut undecayed = Vec::with_capacity(base.channels.len());
    let channels = base
        .channels
        .iter()
        .map(|c| {
            // Squeezing (or going down in rate) raises frequencies: a low-pass first.
            let src = if step > 1.0 { lowpassed(c, (0.45 / step) as f32) } else { c.clone() };
            let mut e = 0.0f64;
            let mut out = Vec::with_capacity(len_out);
            for n in 0..full.max(len_out) {
                let v = cubic(&src, n as f64 * step);
                e += f64::from(v) * f64::from(v);
                if n < len_out {
                    let g = (-k * n as f32 / rate).exp().min(DECAY_MAX_GAIN);
                    out.push(v * g);
                }
            }
            undecayed.push(e);
            out
        })
        .collect::<Vec<_>>();
    let mut out = SpaceIr { rate, channels };
    // Back to unit power gain (as `prepare` left it) before the decay: the rate change and the
    // stretch's low-pass take some of it.
    let e0 = undecayed.iter().sum::<f64>();
    let want: f64 = base.channels.iter().flatten().map(|x| f64::from(*x) * f64::from(*x)).sum();
    if e0 > 0.0 && want > 0.0 {
        let g = (want / e0).sqrt() as f32;
        out.channels.iter_mut().flatten().for_each(|x| *x *= g);
    }
    if len_out < (base.len() as f64 / step) as usize {
        for c in &mut out.channels {
            fade_out(c, rate);
        }
    }
    out
}

/// Four-point (Catmull-Rom) interpolation of `x` at `t`.
fn cubic(x: &[f32], t: f64) -> f32 {
    let i = t.floor() as isize;
    let f = (t - t.floor()) as f32;
    let at = |j: isize| if j >= 0 { x.get(j as usize).copied().unwrap_or(0.0) } else { 0.0 };
    let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
    b + 0.5 * f * (c - a + f * (2.0 * a - 5.0 * b + 4.0 * c - d + f * (3.0 * (b - c) + d - a)))
}

/// A steep low-pass at `cut` (of the rate), forward and back (no phase shift): two RBJ
/// sections each way.
fn lowpassed(x: &[f32], cut: f32) -> Vec<f32> {
    use crate::biquad::{Biquad, FilterType};
    let mut y = x.to_vec();
    for _ in 0..2 {
        for q in [0.541, 1.307] {
            // In units of a nominal rate (the design wants one).
            let mut f = Biquad::design(FilterType::LowPass, cut.clamp(0.001, 0.49) * 48_000.0, q, 0.0, 48_000.0);
            y.iter_mut().for_each(|v| *v = f.process_sample(*v));
        }
        y.reverse();
    }
    y
}

// ---- generated spaces ------------------------------------------------------------------------

/// A generated space: its number (the `space` parameter), id, name, and its recipe.
pub struct Generated {
    pub number: u32,
    pub id: &'static str,
    pub name: &'static str,
    /// Reverberation time (s, mid band), the highs' share of it, the gap before the first
    /// reflection and the early reflections' span (ms), how many, the onset's rise (ms).
    rt: f32,
    damp: f32,
    gap_ms: f32,
    early_ms: f32,
    early: usize,
    rise_ms: f32,
}

/// The generated spaces (numbers 1…; the default is the hall).
pub static GENERATED: [Generated; 6] = [
    Generated { number: 1, id: "gen:small-room", name: "small room", rt: 0.45, damp: 0.55, gap_ms: 2.0, early_ms: 25.0, early: 14, rise_ms: 2.0 },
    Generated { number: 2, id: "gen:studio", name: "studio", rt: 0.8, damp: 0.6, gap_ms: 4.0, early_ms: 40.0, early: 12, rise_ms: 4.0 },
    Generated { number: 3, id: "gen:chamber", name: "chamber", rt: 1.4, damp: 0.65, gap_ms: 6.0, early_ms: 50.0, early: 12, rise_ms: 6.0 },
    Generated { number: 4, id: "gen:hall", name: "hall", rt: 2.4, damp: 0.5, gap_ms: 14.0, early_ms: 80.0, early: 10, rise_ms: 12.0 },
    Generated { number: 5, id: "gen:plate", name: "plate", rt: 2.0, damp: 0.8, gap_ms: 0.5, early_ms: 0.0, early: 0, rise_ms: 1.0 },
    Generated { number: 6, id: "gen:cathedral", name: "cathedral", rt: 6.0, damp: 0.4, gap_ms: 25.0, early_ms: 120.0, early: 8, rise_ms: 30.0 },
];

/// The default space (the hall).
pub const DEFAULT_SPACE: u32 = 4;

pub fn generated(number: u32) -> Option<&'static Generated> {
    GENERATED.iter().find(|g| g.number == number)
}

impl Generated {
    /// Its response at `rate`: two channels of decaying noise, each band at its own speed (the
    /// lows a little slower, the highs `damp` as long), after a few early reflections and a
    /// soft onset; the two sides from different seeds, so they are uncorrelated.
    pub fn make(&self, rate: f32) -> SpaceIr {
        let len = ((self.rt * 1.4).min(MAX_SECONDS) * rate) as usize;
        let ms = |v: f32| (v * 0.001 * rate) as usize;
        let lp = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / rate).exp();
        let (a_lo, a_hi) = (lp(400.0), lp(4000.0));
        let decay = |rt: f32| (-6.9078 / (rt * rate)).exp();
        let (d_lo, d_mid, d_hi) = (decay(self.rt * 1.2), decay(self.rt), decay(self.rt * self.damp));
        let channels = (0..2u32)
            .map(|side| {
                let mut rng = Rng::new(0x5EED_0000 ^ (self.number << 8) ^ side);
                let mut out = vec![0.0f32; len];
                let (mut s_lo, mut s_hi) = (0.0f32, 0.0f32);
                let (mut g_lo, mut g_mid, mut g_hi) = (1.0f32, 1.0f32, 1.0f32);
                let gap = ms(self.gap_ms);
                let rise = ms(self.rise_ms).max(1);
                for (n, o) in out.iter_mut().enumerate() {
                    let x = 0.5 * (rng.bipolar() + rng.bipolar());
                    s_lo += a_lo * (x - s_lo);
                    s_hi += a_hi * (x - s_hi);
                    let (lo, mid, hi) = (s_lo, s_hi - s_lo, x - s_hi);
                    let v = lo * g_lo + mid * g_mid + hi * g_hi;
                    (g_lo, g_mid, g_hi) = (g_lo * d_lo, g_mid * d_mid, g_hi * d_hi);
                    let onset = if n < gap {
                        0.0
                    } else if n < gap + rise {
                        0.5 - 0.5 * (std::f32::consts::PI * (n - gap) as f32 / rise as f32).cos()
                    } else {
                        1.0
                    };
                    *o = v * onset * 2.0;
                }
                // Early reflections: sparse taps, softer as they come later.
                for i in 0..self.early {
                    let at = gap + ms(self.early_ms * (i as f32 + rng.bipolar().abs()) / self.early.max(1) as f32);
                    if let Some(o) = out.get_mut(at) {
                        let sign = if rng.bipolar() < 0.0 { -1.0 } else { 1.0 };
                        *o += sign * 0.9 * (1.0 - i as f32 / self.early as f32 * 0.7);
                    }
                }
                out
            })
            .collect();
        let mut ir = SpaceIr { rate, channels };
        normalise(&mut ir);
        ir
    }
}

/// The number a space id is played under: the generated ones' own, every other id hashed into
/// `1024 ..` (exact as a parameter value: under 2²⁴).
pub fn number_for(id: &str) -> u32 {
    if let Some(g) = GENERATED.iter().find(|g| g.id == id) {
        return g.number;
    }
    let mut h: u32 = 0x811c_9dc5;
    for b in id.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    1024 + h % ((1 << 24) - 1024)
}

#[cfg(test)]
mod tests;
