//! tg-dub: a tape echo with a spring reverb, for dub's long, darkening, self-feeding repeats.
//!
//! **The tape.** A loop of tape passes a record head and three playback heads, evenly spaced:
//! head `i` plays what was recorded `i` times the first head's delay ago. The repeat rate is the
//! tape's speed (`rate`, from slow, 420 ms to the first head, to fast, 55 ms); turning it glides
//! the speed as a motor would (an exponential approach, about 180 ms, with a slew limit so the
//! furthest head never plays below half pitch or backwards), so the repeats already on the tape
//! bend in pitch. With `sync`, the speed follows the tempo instead: across, the pad picks the
//! first head's note value (1/16 … 1/2; the others are two and three of it).
//!
//! **The heads** `mode` picks, as on the hardware's selector: one head, two, all three, each
//! with or without the spring, or the spring alone. Their gains move smoothly (no click).
//!
//! **Feedback.** The playing heads (averaged, so the threshold is the same in every mode) go
//! back to the record head through the tone filter (a low-pass, 1.5 … 10 kHz by `tone`, and a
//! 70 Hz high-pass), so every pass is darker and thinner than the last; then through the tape's
//! saturation, with the input, at the record head; then a DC blocker. `intensity` is the
//! feedback (up to 1.2): past about 0.83 the loop runs away and sings on its own, held in bounds
//! by the saturation (|tape| ≤ 1), which is what makes it musical rather than dangerous.
//!
//! **Saturation** is hysteresis-like: the tape's magnetisation follows `tanh` of the field with
//! a lag that shrinks as the field moves faster, so the transfer curve opens into a loop that
//! depends on direction and slope (the loop's shape, not a physical Jiles–Atherton model).
//!
//! **Wow and flutter**: the speed wobbles slowly (0.55 Hz), quickly (6.5 Hz) and by a random
//! drift, by `wow`. **Noise**: tape hiss at the record head, by `noise` (echoed like the rest).
//! Both are functions of the timeline position (the transport's, while it plays), not of a
//! running generator, so a bounce wobbles and hisses exactly as the live transport does.
//!
//! **Width.** Two tapes run side by side (one transport). At width 0 both record the input and
//! their own repeats (a mono echo); turned up, each records more of the other's repeats and the
//! right less of the input, until at 1 the repeats alternate left, right, left (ping-pong).
//!
//! **Hold** stops recording the input and sets the feedback to exactly one: the loop on the tape
//! goes round and round (slowly darkening through the tone filter).
//!
//! **The spring** is the parametric spring reverberation of Välimäki, Parker and Abel (JAES
//! 2010; our own code): a feedback loop of a delay, a spectral delay filter (a cascade of
//! stretched first-order allpass filters, `(a + z^-K)/(1 + a·z^-K)`, which delays the highs
//! more than the lows below `fs/2K` and so turns every pass into a chirp: the spring's "drip")
//! and a low-pass at about that frequency. Two springs of different lengths make the stereo.
//! It hears the input and the echoes.
//!
//! Zero latency. The process allocates nothing; denormals are flushed in every loop.

use crate::biquad::{Biquad, FilterType};
use crate::params::{Params, choice, lin, param_plumbing, toggle};
use crate::util::{DelayLine, Smoother, flush, frames_in, ms_to_samples, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Transport, Unit};
use std::f32::consts::TAU;

/// The first head's delay at the slowest and fastest speed, ms.
pub const SLOW_MS: f32 = 420.0;
pub const FAST_MS: f32 = 55.0;
/// The longest first-head delay (in sync), ms.
pub const MAX_HEAD_MS: f32 = 1000.0;
/// The feedback at full intensity.
pub const MAX_FEEDBACK: f32 = 1.2;
/// The speed's glide (time constant, ms) and the furthest head's largest change of delay per
/// sample (below 1: never backwards; 0.5: never below half pitch).
const GLIDE_MS: f32 = 180.0;
const MAX_SLEW: f32 = 0.5;
/// Spring: stages, allpass coefficient, the dispersion's upper edge (Hz), loop gain, delays (ms).
const SPRING_STAGES: usize = 60;
const SPRING_A: f32 = 0.6;
const SPRING_EDGE_HZ: f32 = 4300.0;
const SPRING_GAIN: f32 = 0.78;
const SPRING_MS: [f32; 2] = [31.0, 37.0];
/// The display: tape cells kept, and cells between heads.
pub const TAPE_CELLS: usize = 64;
pub const CELLS_PER_HEAD: usize = 16;

/// The modes: which heads play, and whether the spring does.
pub const MODES: [&str; 12] = ["1", "2", "3", "1+2", "2+3", "1+3", "1+2+3", "1 + spring", "2+3 + spring", "1+3 + spring", "1+2+3 + spring", "spring"];
const MODE_HEADS: [[bool; 3]; 12] = [
    [true, false, false],
    [false, true, false],
    [false, false, true],
    [true, true, false],
    [false, true, true],
    [true, false, true],
    [true, true, true],
    [true, false, false],
    [false, true, true],
    [true, false, true],
    [true, true, true],
    [false, false, false],
];
const SPRING_FROM: usize = 7;

/// The note values `sync` picks from (quarter notes), and their names.
pub const DIVISIONS: [(f32, &str); 8] =
    [(0.25, "1/16"), (1.0 / 3.0, "1/8t"), (0.5, "1/8"), (0.75, "1/8."), (2.0 / 3.0, "1/4t"), (1.0, "1/4"), (1.5, "1/4."), (2.0, "1/2")];

static DUB_PARAMS: [ParamInfo; 12] = [
    lin("rate", "Rate", 0.0, 1.0, 0.5, Unit::None),
    lin("intensity", "Intensity", 0.0, 1.0, 0.45, Unit::None),
    choice("mode", "Mode", &MODES, 0),
    lin("spring", "Spring", 0.0, 1.0, 0.35, Unit::None),
    lin("drive", "Drive", 0.0, 1.0, 0.35, Unit::None),
    lin("tone", "Tone", 0.0, 1.0, 0.5, Unit::None),
    lin("wow", "Wow", 0.0, 1.0, 0.3, Unit::None),
    lin("noise", "Noise", 0.0, 1.0, 0.0, Unit::None),
    lin("width", "Width", 0.0, 1.0, 0.5, Unit::None),
    toggle("sync", "Sync", false),
    toggle("hold", "Hold", false),
    lin("mix", "Mix", 0.0, 100.0, 35.0, Unit::Percent),
];

pub static DUB_INFO: PluginInfo = PluginInfo {
    id: "tg-dub",
    name: "tg-dub",
    short_name: "tg-dub",
    category: Category::Delay,
    params: &DUB_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

/// What the tape holds, for the host's display: the level along the tape (cell 0 at the
/// record head, each cell 1/16 of the distance between heads), the heads playing, the spring's
/// level, and the first head's delay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DubReading {
    pub tape: [f32; TAPE_CELLS],
    pub heads: [bool; 3],
    pub spring: Option<f32>,
    pub head_ms: f32,
}

impl Default for DubReading {
    fn default() -> Self {
        DubReading { tape: [0.0; TAPE_CELLS], heads: [true, false, false], spring: None, head_ms: 0.0 }
    }
}

/// The heads mode `mode` plays, and whether it has the spring.
pub fn heads_of(mode: usize) -> [bool; 3] {
    MODE_HEADS.get(mode).copied().unwrap_or([true, false, false])
}

pub fn has_spring(mode: usize) -> bool {
    (SPRING_FROM..MODES.len()).contains(&mode)
}

/// The first head's delay (ms) for `rate` (0 slow … 1 fast), free running.
pub fn head_ms(rate: f32) -> f32 {
    SLOW_MS * (FAST_MS / SLOW_MS).powf(rate.clamp(0.0, 1.0))
}

/// The note value `rate` picks in sync.
pub fn division(rate: f32) -> usize {
    (rate.clamp(0.0, 1.0) * (DIVISIONS.len() - 1) as f32).round() as usize
}

/// The first head's delay (ms) in sync at `tempo`: the note value `rate` picks, halved while
/// it is longer than [`MAX_HEAD_MS`].
pub fn synced_ms(rate: f32, tempo: f64) -> f32 {
    let tempo = if tempo.is_finite() && tempo > 1.0 { tempo as f32 } else { 120.0 };
    let mut ms = DIVISIONS[division(rate)].0 * 60_000.0 / tempo;
    while ms > MAX_HEAD_MS {
        ms *= 0.5;
    }
    ms.max(1.0)
}

/// White noise at timeline sample `n` (stream `salt`): -1 … 1.
fn white(n: i64, salt: u64) -> f32 {
    let mut z = (n as u64).wrapping_add(salt.wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_add(0x6A09_E667_F3BC_C909);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 * (2.0 / 16_777_216.0) - 1.0
}

/// Smooth random drift at time `t` (in its own periods): value noise, eased between knots.
fn drift(t: f64) -> f32 {
    let k = t.floor();
    let f = (t - k) as f32;
    let e = f * f * (3.0 - 2.0 * f);
    let (a, b) = (white(k as i64, 7), white(k as i64 + 1, 7));
    a + (b - a) * e
}

/// The tape's hysteresis-like saturation (see the module notes).
#[derive(Debug, Clone, Copy, Default)]
struct Tape {
    m: f32,
    prev: f32,
}

impl Tape {
    fn process(&mut self, h: f32, c0: f32) -> f32 {
        let dh = (h - self.prev).abs();
        self.prev = h;
        let c = (c0 + 2.0 * dh).min(1.0);
        self.m = flush(self.m + c * (h.tanh() - self.m));
        self.m
    }
}

/// One-pole high-pass (DC blocker and the loop's low cut).
#[derive(Debug, Clone, Copy, Default)]
struct HighPass {
    x1: f32,
    y1: f32,
}

impl HighPass {
    fn process(&mut self, x: f32, r: f32) -> f32 {
        let y = flush(x - self.x1 + r * self.y1);
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// One spring: the loop's delay, its stretched allpass cascade and low-pass.
#[derive(Debug, Clone, Default)]
struct Spring {
    delay: DelayLine,
    len: f32,
    k: usize,
    /// Each stage's last `k` inputs and outputs, stage after stage.
    xs: Vec<f32>,
    ys: Vec<f32>,
    at: usize,
    lp: [Biquad; 2],
    out: f32,
}

impl Spring {
    fn prepare(&mut self, sr: f32, ms: f32) {
        self.k = ((sr / (2.0 * SPRING_EDGE_HZ)).round() as usize).max(1);
        self.xs = vec![0.0; SPRING_STAGES * self.k];
        self.ys = vec![0.0; SPRING_STAGES * self.k];
        self.len = ms_to_samples(ms, sr);
        self.delay.allocate(self.len as usize + 4);
        for (f, q) in self.lp.iter_mut().zip([0.54, 1.31]) {
            f.set(FilterType::LowPass, SPRING_EDGE_HZ.min(0.45 * sr), q, 0.0, sr);
        }
        self.clear();
    }

    fn clear(&mut self) {
        self.delay.clear();
        self.xs.fill(0.0);
        self.ys.fill(0.0);
        self.lp.iter_mut().for_each(Biquad::reset);
        self.at = 0;
        self.out = 0.0;
    }

    fn process(&mut self, x: f32) -> f32 {
        if self.k == 0 {
            return 0.0;
        }
        self.delay.push(flush(x + SPRING_GAIN * self.out));
        let mut v = self.delay.read(self.len);
        let k = self.k;
        for s in 0..SPRING_STAGES {
            let i = s * k + self.at;
            let (x_k, y_k) = (self.xs[i], self.ys[i]);
            let y = flush(SPRING_A * v + x_k - SPRING_A * y_k);
            self.xs[i] = v;
            self.ys[i] = y;
            v = y;
        }
        self.at = (self.at + 1) % k;
        for f in &mut self.lp {
            v = f.process_sample(v);
        }
        self.out = flush(v);
        self.out
    }
}

pub struct Dub {
    p: Params,
    sr: f32,
    ch: usize,
    tempo: f64,
    tapes: [DelayLine; 2],
    sat: [Tape; 2],
    dc: [HighPass; 2],
    lows: [HighPass; 2],
    tone: [Biquad; 2],
    springs: [Spring; 2],
    /// The first head's delay (samples): now, and where it is going (f64: a glide's last steps
    /// are far under an f32's resolution at these lengths).
    d1: f64,
    d1_to: f64,
    glide: f64,
    /// Per-head gains for the output and the feedback, the spring's, the record gain.
    heads: [Smoother; 3],
    feeds: [Smoother; 3],
    spring_s: Smoother,
    rec: Smoother,
    fb: Smoother,
    drive: Smoother,
    width: Smoother,
    mix: Smoother,
    tone_s: Smoother,
    /// The timeline position (samples): wow, flutter, drift and hiss are functions of it, so
    /// a bounce and the live transport wobble and hiss alike.
    pos: i64,
    hiss: [HighPass; 2],
    c0: f32,
    r_dc: f32,
    r_low: f32,
    /// The display: the level along the tape, the cell being filled and how far along it is.
    cells: [f32; TAPE_CELLS],
    cell_at: usize,
    cell_pos: f32,
    cell_peak: f32,
    spring_env: f32,
}

impl Default for Dub {
    fn default() -> Self {
        Self::new()
    }
}

impl Dub {
    pub fn new() -> Dub {
        let mut d = Dub {
            p: Params::new(&DUB_PARAMS),
            sr: 48_000.0,
            ch: 2,
            tempo: 120.0,
            tapes: [DelayLine::default(), DelayLine::default()],
            sat: [Tape::default(); 2],
            dc: [HighPass::default(); 2],
            lows: [HighPass::default(); 2],
            tone: [Biquad::default(), Biquad::default()],
            springs: [Spring::default(), Spring::default()],
            d1: 1.0,
            d1_to: 1.0,
            glide: 0.0,
            heads: [Smoother::new(0.0); 3],
            feeds: [Smoother::new(0.0); 3],
            spring_s: Smoother::new(0.0),
            rec: Smoother::new(1.0),
            fb: Smoother::new(0.0),
            drive: Smoother::new(1.0),
            width: Smoother::new(0.0),
            mix: Smoother::new(0.35),
            tone_s: Smoother::new(0.5),
            pos: 0,
            hiss: [HighPass::default(); 2],
            c0: 0.9,
            r_dc: 0.999,
            r_low: 0.99,
            cells: [0.0; TAPE_CELLS],
            cell_at: 0,
            cell_pos: 0.0,
            cell_peak: 0.0,
            spring_env: 0.0,
        };
        d.update();
        d
    }

    fn mode(&self) -> usize {
        self.p.choice(2).min(MODES.len() - 1)
    }

    /// The first head's delay now wanted, ms.
    pub fn wanted_ms(&self) -> f32 {
        if self.p.on(9) { synced_ms(self.p.v(0), self.tempo) } else { head_ms(self.p.v(0)) }
    }

    fn update(&mut self) {
        self.d1_to = f64::from(ms_to_samples(self.wanted_ms(), self.sr).max(4.0));
        let mode = self.mode();
        let on = MODE_HEADS[mode];
        let n = on.iter().filter(|h| **h).count().max(1) as f32;
        for i in 0..3 {
            self.heads[i].set(if on[i] { 1.0 / n.sqrt() } else { 0.0 });
            self.feeds[i].set(if on[i] { 1.0 / n } else { 0.0 });
        }
        self.spring_s.set(if mode >= SPRING_FROM { self.p.v(3) } else { 0.0 });
        let hold = self.p.on(10);
        self.rec.set(if hold { 0.0 } else { 1.0 });
        self.fb.set(if hold { 1.0 } else { self.p.v(1) * MAX_FEEDBACK });
        // Drive: -6 … +18 dB into the tape.
        self.drive.set(10f32.powf((-6.0 + 24.0 * self.p.v(4)) / 20.0));
        self.width.set(self.p.v(8));
        self.mix.set(self.p.v(11) / 100.0);
        self.tone_s.set(self.p.v(5));
    }

    fn snap(&mut self) {
        self.d1 = self.d1_to;
        for s in self.heads.iter_mut().chain(self.feeds.iter_mut()) {
            s.snap();
        }
        for s in [&mut self.spring_s, &mut self.rec, &mut self.fb, &mut self.drive, &mut self.width, &mut self.mix, &mut self.tone_s] {
            s.snap();
        }
    }

    fn set_tone(&mut self, tone: f32) {
        let hz = (1500.0 * (10_000.0f32 / 1500.0).powf(tone.clamp(0.0, 1.0))).min(0.45 * self.sr);
        for f in &mut self.tone {
            f.set(FilterType::LowPass, hz, 0.6, 0.0, self.sr);
        }
    }

    /// The display's reading now.
    pub fn reading(&self) -> DubReading {
        let mut tape = [0.0; TAPE_CELLS];
        for (k, t) in tape.iter_mut().enumerate() {
            *t = self.cells[(self.cell_at + TAPE_CELLS - k) % TAPE_CELLS];
        }
        let mode = self.mode();
        DubReading {
            tape,
            heads: MODE_HEADS[mode],
            spring: (mode >= SPRING_FROM).then_some(self.spring_env),
            head_ms: (self.d1 / f64::from(self.sr) * 1000.0) as f32,
        }
    }
}

impl Plugin for Dub {
    param_plumbing!(DUB_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        let sr = self.sr;
        let max = ms_to_samples(3.0 * MAX_HEAD_MS * 1.02, sr) as usize + 16;
        self.tapes.iter_mut().for_each(|t| t.allocate(max));
        for (s, ms) in self.springs.iter_mut().zip(SPRING_MS) {
            s.prepare(sr, ms);
        }
        self.glide = (-1.0 / (f64::from(GLIDE_MS) * 0.001 * f64::from(sr))).exp();
        for s in self.heads.iter_mut().chain(self.feeds.iter_mut()) {
            s.set_time(30.0, sr);
        }
        for s in [&mut self.spring_s, &mut self.rec, &mut self.fb, &mut self.drive, &mut self.width, &mut self.mix] {
            s.set_time(30.0, sr);
        }
        self.tone_s.set_time(50.0, sr);
        self.c0 = 1.0 - (-TAU * 16_000.0f32.min(0.45 * sr) / sr).exp();
        self.r_dc = (-TAU * 10.0 / sr).exp();
        self.r_low = (-TAU * 70.0 / sr).exp();
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        self.tapes.iter_mut().for_each(DelayLine::clear);
        self.springs.iter_mut().for_each(Spring::clear);
        self.sat = [Tape::default(); 2];
        self.dc = [HighPass::default(); 2];
        self.lows = [HighPass::default(); 2];
        self.hiss = [HighPass::default(); 2];
        self.tone.iter_mut().for_each(Biquad::reset);
        self.cells = [0.0; TAPE_CELLS];
        (self.cell_pos, self.cell_peak, self.spring_env) = (0.0, 0.0, 0.0);
        self.update();
        self.snap();
        self.set_tone(self.tone_s.value());
    }

    fn set_transport(&mut self, t: &Transport) {
        if t.playing {
            self.pos = t.samples;
        }
        if t.tempo.is_finite() && t.tempo > 1.0 && (t.tempo - self.tempo).abs() > 1e-9 {
            self.tempo = t.tempo;
            self.update();
        }
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len());
        if ch == 0 || self.c0 <= 0.0 {
            return;
        }
        let frames = frames_in(io, frames, ch);
        let sr = self.sr;
        if self.tone_s.settling() {
            let t = self.tone_s.advance(frames);
            self.set_tone(t);
        }
        let wow = self.p.v(6);
        let noise = self.p.v(7) * 0.003;
        let srd = f64::from(sr);
        let max_d = self.tapes[0].max_delay() - 4.0;
        let cell_len = 1.0 / CELLS_PER_HEAD as f32;
        for n in 0..frames {
            let l = io.first().and_then(|b| b.get(n)).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
            let r = if ch > 1 { io.get(1).and_then(|b| b.get(n)).copied().filter(|v| v.is_finite()).unwrap_or(0.0) } else { l };
            let mid = 0.5 * (l + r);
            // The transport: glide toward the wanted speed, never faster than the slew allows.
            let step = (self.d1_to - self.d1) * (1.0 - self.glide);
            self.d1 += step.clamp(-f64::from(MAX_SLEW) / 3.0, f64::from(MAX_SLEW) / 3.0);
            let m = if wow > 0.0 {
                let t = self.pos as f64 / srd;
                let (w, fl) = (((t * 0.55).fract()) as f32, ((t * 6.5 + 0.3).fract()) as f32);
                wow * (0.0035 * (TAU * w).sin() + 0.0012 * (TAU * fl).sin() + 0.004 * drift(t * 0.8))
            } else {
                0.0
            };
            let d1 = self.d1 as f32 * (1.0 + m);
            // The heads of both tapes.
            let mut out = [0.0f32; 2];
            let mut back = [0.0f32; 2];
            for (i, (h, f)) in self.heads.iter_mut().zip(self.feeds.iter_mut()).enumerate() {
                let (gh, gf) = (h.next(), f.next());
                if gh == 0.0 && gf == 0.0 {
                    continue;
                }
                let d = (d1 * (i + 1) as f32).clamp(2.0, max_d);
                for t in 0..2 {
                    let v = self.tapes[t].read_cubic(d);
                    out[t] += gh * v;
                    back[t] += gf * v;
                }
            }
            // Feedback: crossed by the width, through the tone, saturated with the input.
            let (fb, rec, drive, w) = (self.fb.next(), self.rec.next(), self.drive.next(), self.width.next());
            let crossed = [(1.0 - w) * back[0] + w * back[1], (1.0 - w) * back[1] + w * back[0]];
            let ins = [mid * rec, mid * rec * (1.0 - w)];
            let mut level = 0.0f32;
            for t in 0..2 {
                let shaped = self.lows[t].process(self.tone[t].process_sample(crossed[t] * fb), self.r_low);
                let hiss = if noise > 0.0 { self.hiss[t].process(white(self.pos, t as u64), 0.5) * noise } else { 0.0 };
                let x = self.sat[t].process(drive * ins[t] + shaped + hiss, self.c0);
                let x = self.dc[t].process(x, self.r_dc);
                self.tapes[t].push(x);
                level = level.max(x.abs());
            }
            // The spring hears the input and the echoes.
            let sp = self.spring_s.next();
            let mut wet = [out[0] / drive.sqrt(), out[1] / drive.sqrt()];
            if sp > 0.0 {
                for (t, s) in self.springs.iter_mut().enumerate() {
                    let y = s.process(0.5 * ([l, r][t] + wet[t]));
                    wet[t] += sp * y;
                    self.spring_env = (self.spring_env * 0.9995).max(y.abs());
                }
            } else {
                self.spring_env *= 0.9995;
            }
            // A soft ceiling for the echoes (the tape already keeps them under 1 each).
            let wet = wet.map(|v| v / (1.0 + 0.25 * v.abs()));
            let mix = self.mix.next();
            for (c, b) in io.iter_mut().take(ch).enumerate() {
                let y = if ch == 1 { 0.5 * (wet[0] + wet[1]) } else { wet[c % 2] };
                if let Some(x) = b.get_mut(n) {
                    let dry = if x.is_finite() { *x } else { 0.0 };
                    *x = dry * (1.0 - mix) + y * mix;
                }
            }
            // The display: the tape moves one cell per 1/16 of the head spacing.
            self.cell_peak = self.cell_peak.max(level);
            self.cell_pos += 1.0 / d1.max(1.0);
            if self.cell_pos >= cell_len {
                self.cell_pos -= cell_len;
                self.cell_at = (self.cell_at + 1) % TAPE_CELLS;
                self.cells[self.cell_at] = self.cell_peak;
                self.cell_peak = 0.0;
            }
            self.pos = self.pos.wrapping_add(1);
        }
    }

    fn tail_samples(&self) -> usize {
        let fb = self.p.v(1) * MAX_FEEDBACK;
        let d3 = 3.0 * self.d1_to as f32;
        let passes = if self.p.on(10) || fb >= 0.97 { 40.0 } else { (-60.0 / (20.0 * fb.max(1e-3).log10())).clamp(1.0, 40.0) };
        let spring = ms_to_samples(3000.0, self.sr);
        ((passes * d3 + spring) as usize).min((30.0 * self.sr) as usize)
    }

    fn dub_reading(&self) -> Option<DubReading> {
        Some(self.reading())
    }
}

#[cfg(test)]
mod tests;
