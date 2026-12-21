//! tg-noise: a stereo noise instrument made to be played from a gamepad: two sticks, two
//! triggers. Smooth pink at the centre of every control, silent at level 0.
//!
//! **Colour.** White noise through a ladder of one-pole sections whose zeros move (see
//! `colour`): the slope runs from -12 dB/octave (a dark rumble) through brown (-6) and pink (-3,
//! the centre) to white (0), blue (+3) and violet (+6). A gain table keeps the K-weighted
//! loudness constant over the sweep (0.14 RMS at level 1; never more than 0.30 raw RMS, so a deep
//! rumble is not pushed up past it). The two channels are two independent noises.
//!
//! **Its controls** (all 0 … 1, the middle of a pair of opposites is 0.5), every one smoothed:
//! - `level`: output, on a square taper; 0 is silence, and the instrument sleeps.
//! - `color`: dark … bright (slope -12 … +6 dB/octave, pink at 0.5).
//! - `focus`: up, a band-pass whose width narrows from open to a whistle (Q 0.7 … 60; centre
//!   150 Hz … 8 kHz following `color`, level made up by the square root of Q); down, a wide hollow
//!   (a notch, Q 0.9, up to 97 % deep). 0.5: nothing.
//! - `grain`: up, the noise breaks into rain (see `rain`): a texture first, then drops, the bed
//!   gone by 0.85 and the drops fewer and fewer (from thousands to 3 a second); down, a slow soft
//!   swell of level and tilt (no gate) as of wind or sea, deeper the further down.
//! - `drop`: the drops' size (small, high and short … large, low, long); on the swell side its
//!   period and depth: 1.8 s and shallow … 8.8 s and deep.
//! - `pump`: how far the key's hits duck it (0 none, 1 silent at the hit). The envelope is
//!   tg-duck's (shared), triggered by the host's key feed (`source`, `note`, as tg-duck's: a
//!   track and a pitch); the hit's ramp starts 4 ms ahead and the release is 0.6 of a beat
//!   (80 … 450 ms), an S that stays down then swells back.
//! - `lift`: a high-pass that sweeps 20 Hz … 9 kHz with a little resonance, gliding 120 ms up and
//!   250 ms down, so a button makes a riser and its release a fall.
//! - `gate`: free (sounds at any level above 0) or notes (played notes open it, 5 ms in, 80 ms
//!   out, velocity scaling; the last note's pitch is the focus band's centre, and focus is at
//!   least a third open then).
//! - `width`: 0 mono … 1 independent channels.
//! - `seed`: the instance's noise (the host gives each track its own; the same seed gives the
//!   same samples, so a bounce repeats).

mod colour;
mod rain;
mod rand;
#[cfg(test)]
mod tests;

use crate::biquad::{Biquad, FilterType};
use crate::params::{Params, choice, lin, param_plumbing};
use crate::plugins::duck::{ONSET_ZERO, env::KeyEnv};
use crate::util::{Smoother, flush, frames_in, ms_to_samples, sane_channels, sane_sr, time_coef};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Transport, Unit};
use colour::Colour;
use rain::Rain;
use rand::Rand;
use std::f32::consts::PI;

pub const NOISE_ID: &str = "tg-noise";
/// The gate's choices.
pub static GATES: [&str; 2] = ["free", "notes"];
/// Samples between control updates.
const CTL: usize = 16;
/// Notes held at once (gate: notes).
const HELD: usize = 16;
/// Slides queued in a block at most.
const SLIDES: usize = 16;

static NOISE_PARAMS: [ParamInfo; 12] = [
    lin("level", "Level", 0.0, 1.0, 0.0, Unit::None),
    lin("color", "Colour", 0.0, 1.0, 0.5, Unit::None),
    lin("focus", "Focus", 0.0, 1.0, 0.5, Unit::None),
    lin("grain", "Grain", 0.0, 1.0, 0.5, Unit::None),
    lin("drop", "Drop", 0.0, 1.0, 0.5, Unit::None),
    lin("pump", "Pump", 0.0, 1.0, 0.0, Unit::None),
    lin("lift", "Lift", 0.0, 1.0, 0.0, Unit::None),
    choice("gate", "Gate", &GATES, 0),
    lin("width", "Width", 0.0, 1.0, 1.0, Unit::None),
    lin("source", "Source", 0.0, 16_777_215.0, 0.0, Unit::None),
    lin("note", "Note", -1.0, 127.0, -1.0, Unit::None),
    lin("seed", "Seed", 0.0, 65_535.0, 0.0, Unit::None),
];
const LEVEL: usize = 0;
const COLOR: usize = 1;
const FOCUS: usize = 2;
const GRAIN: usize = 3;
const DROP: usize = 4;
const PUMP: usize = 5;
const LIFT: usize = 6;
const GATE: usize = 7;
const WIDTH: usize = 8;
const NOTE: usize = 10;
const SEED: usize = 11;

pub static NOISE_INFO: PluginInfo = PluginInfo {
    id: NOISE_ID,
    name: "tg-noise",
    short_name: "tg-noise",
    category: Category::Instrument,
    params: &NOISE_PARAMS,
    is_instrument: true,
    audiosuite: false,
};

/// The colour slope (dB/octave) for `color` 0 … 1.
pub fn slope_of(color: f32) -> f32 {
    -3.0 + 9.0 * (color.clamp(0.0, 1.0) - 0.5) * 2.0
}

/// The focus band's centre (Hz) for `color` 0 … 1.
pub fn band_hz(color: f32) -> f32 {
    150.0 * (8000.0f32 / 150.0).powf(color.clamp(0.0, 1.0))
}

/// The drops a second at grain travel `g` (0 … 1 right of the middle) for size `size` (-1 … 1).
pub fn drops_per_second(g: f32, size: f32) -> f32 {
    rain::rate_at(g, size)
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A two-pole state-variable filter's coefficients (trapezoidal), and its state.
#[derive(Clone, Copy, Default)]
struct Svf {
    a: [f32; 3],
    k: f32,
}

impl Svf {
    fn new(hz: f32, q: f32, sr: f32) -> Svf {
        let g = (PI * hz.clamp(10.0, 0.45 * sr) / sr).tan();
        let k = 1.0 / q.max(0.1);
        let a1 = 1.0 / (1.0 + g * (g + k));
        Svf { a: [a1, g * a1, g * g * a1], k }
    }

    /// One sample: (band-pass with peak gain Q, low-pass).
    #[inline]
    fn run(&self, ic: &mut [f32; 2], x: f32) -> (f32, f32) {
        let v3 = x - ic[1];
        let v1 = self.a[0] * ic[0] + self.a[1] * v3;
        let v2 = ic[1] + self.a[1] * ic[0] + self.a[2] * v3;
        ic[0] = flush(2.0 * v1 - ic[0]);
        ic[1] = flush(2.0 * v2 - ic[1]);
        (v1, v2)
    }
}

/// A slow random wander between 0 and 1, eased, never a step.
#[derive(Clone, Copy)]
struct Wander {
    from: f32,
    to: f32,
    pos: f32,
    len: f32,
    rng: Rand,
}

impl Wander {
    fn new(seed: u64) -> Wander {
        let mut rng = Rand::new(seed);
        Wander { from: rng.unit(), to: rng.unit(), pos: 0.0, len: 1.0, rng }
    }

    fn step(&mut self, by: f32, period: f32) -> f32 {
        self.pos += by;
        if self.pos >= self.len {
            self.pos = 0.0;
            self.from = self.to;
            self.to = self.rng.unit();
            self.len = (period * (0.5 + self.rng.unit())).max(1.0);
        }
        let t = (self.pos / self.len).min(1.0);
        self.from + (self.to - self.from) * t * t * (3.0 - 2.0 * t)
    }
}

/// What the control update works out, used a sample at a time.
#[derive(Clone, Copy, Default)]
struct Ctl {
    colour_gain: f32,
    bed: f32,
    rain: f32,
    rate: f32,
    size: f32,
    swell_amp: [f32; 2],
    focus: Svf,
    focus_dry: f32,
    focus_band: f32,
    focus_notch: f32,
    lift: Svf,
    lift_mix: f32,
    lift_gain: f32,
    width: [f32; 2],
    release: u32,
}

pub struct Noise {
    p: Params,
    sr: f32,
    ch: usize,
    tempo: f64,
    clock: i64,
    phase: usize,
    rng: [Rand; 2],
    colour: Colour,
    hp: [Biquad; 2],
    rain: Rain,
    env: KeyEnv,
    wander: [Wander; 3],
    color: Smoother,
    focus: Smoother,
    grain: Smoother,
    size: Smoother,
    width: Smoother,
    pump: Smoother,
    level: Smoother,
    fc: Smoother,
    lift: f32,
    gate: f32,
    held: [u8; HELD],
    n_held: usize,
    last_note: Option<u8>,
    /// A canvas slide (tangents fork, semitones): the notes' band centre moves with it (the
    /// focus' own smoothing glides it).
    slide: f32,
    /// Slides given ahead of where they fall in the block (the clock's sample, semitones), taken
    /// at the control update they fall in (so the band moves alike however the host splits its
    /// blocks); a full queue takes its oldest at once.
    slides: [(i64, f32); SLIDES],
    n_slides: usize,
    velocity: f32,
    focus_ic: [[f32; 2]; 2],
    lift_ic: [[f32; 2]; 2],
    c: Ctl,
    seed: u64,
}

impl Default for Noise {
    fn default() -> Self {
        Self::new()
    }
}

impl Noise {
    pub fn new() -> Noise {
        Noise::with_seed(0)
    }

    /// A noise instrument whose random numbers are `seed`'s.
    pub fn with_seed(seed: u64) -> Noise {
        let mut n = Noise {
            p: Params::new(&NOISE_PARAMS),
            sr: 48_000.0,
            ch: 2,
            tempo: 120.0,
            clock: 0,
            phase: 0,
            rng: [Rand::new(seed * 4 + 1), Rand::new(seed * 4 + 2)],
            colour: Colour::new(),
            hp: [Biquad::default(), Biquad::default()],
            rain: Rain::new(seed),
            env: KeyEnv::new(),
            wander: [Wander::new(seed * 4 + 3), Wander::new(seed * 4 + 4), Wander::new(seed * 4 + 5)],
            color: Smoother::new(0.5),
            focus: Smoother::new(0.5),
            grain: Smoother::new(0.5),
            size: Smoother::new(0.5),
            width: Smoother::new(1.0),
            pump: Smoother::new(0.0),
            level: Smoother::new(0.0),
            fc: Smoother::new(1000f32.ln()),
            lift: 0.0,
            gate: 1.0,
            held: [0; HELD],
            n_held: 0,
            last_note: None,
            slide: 0.0,
            slides: [(0, 0.0); SLIDES],
            n_slides: 0,
            velocity: 1.0,
            focus_ic: [[0.0; 2]; 2],
            lift_ic: [[0.0; 2]; 2],
            c: Ctl::default(),
            seed,
        };
        n.p.set("seed", seed.min(65_535) as f32);
        n.prepare(48_000.0, 512, 2);
        n
    }

    fn update(&mut self) {
        let v = |i| self.p.v(i);
        self.color.set(v(COLOR));
        self.focus.set(v(FOCUS));
        self.grain.set(v(GRAIN));
        self.size.set(v(DROP));
        self.width.set(v(WIDTH));
        self.pump.set(v(PUMP));
        self.level.set(v(LEVEL) * v(LEVEL));
        let seed = v(SEED) as u64;
        if seed != self.seed {
            self.reseed(seed);
        }
    }

    fn reseed(&mut self, seed: u64) {
        self.seed = seed;
        self.rng = [Rand::new(seed * 4 + 1), Rand::new(seed * 4 + 2)];
        self.wander = [Wander::new(seed * 4 + 3), Wander::new(seed * 4 + 4), Wander::new(seed * 4 + 5)];
        self.rain.reseed(seed);
    }

    /// Drops struck so far (tests and displays).
    pub fn drops_struck(&self) -> u64 {
        self.rain.struck
    }

    /// The queued slides due by the clock's sample `now`.
    fn take_slides(&mut self, now: i64) {
        let due = self.slides[..self.n_slides].iter().take_while(|s| s.0 <= now).count();
        if due > 0 {
            self.slide = self.slides[due - 1].1;
            self.slides.copy_within(due..self.n_slides, 0);
            self.n_slides -= due;
        }
    }

    fn asleep(&self) -> bool {
        self.p.v(LEVEL) <= 0.0 && self.level.value() <= 0.0
    }

    fn snap(&mut self) {
        for s in [&mut self.color, &mut self.focus, &mut self.grain, &mut self.size, &mut self.width, &mut self.pump, &mut self.level] {
            s.snap();
        }
        self.lift = self.p.v(LIFT);
        self.gate = self.gate_target();
        self.phase = 0;
    }

    /// The release of the pump (samples): 0.6 of a beat, 80 … 450 ms.
    fn release_samples(&self) -> u32 {
        let beat = 60.0 / self.tempo.max(30.0) as f32;
        ms_to_samples((0.6 * beat * 1000.0).clamp(80.0, 450.0), self.sr).max(1.0) as u32
    }

    fn notes_mode(&self) -> bool {
        self.p.choice(GATE) == 1
    }

    /// The rate of the gate's glide: up (a note on) or down.
    fn gate_target(&self) -> f32 {
        if !self.notes_mode() {
            1.0
        } else if self.n_held > 0 {
            self.velocity
        } else {
            0.0
        }
    }

    /// One control update (every [`CTL`] samples).
    fn control(&mut self) {
        let by = CTL;
        let color = self.color.advance(by);
        let focus = self.focus.advance(by);
        let grain = self.grain.advance(by);
        let size = (self.size.advance(by) - 0.5) * 2.0;
        let width = self.width.advance(by);
        self.pump.advance(by);
        self.glide_lift();
        self.control_bed(color, grain, size);
        self.control_focus(color, focus);
        self.control_lift();
        let w = width.clamp(0.0, 1.0);
        let n = 1.0 / (1.0 + w * w).sqrt();
        self.c.width = [n, w * n];
        self.c.release = self.release_samples();
    }

    fn glide_lift(&mut self) {
        let target = self.p.v(LIFT);
        let ms = if target > self.lift { 120.0 } else { 250.0 };
        let k = time_coef(ms, self.sr).powi(CTL as i32);
        self.lift = target + (self.lift - target) * k;
        if (self.lift - target).abs() < 1e-5 {
            self.lift = target;
        }
    }

    /// The bed's colour and gain, the swell, the rain's rate and level.
    fn control_bed(&mut self, color: f32, grain: f32, size: f32) {
        let t = (grain - 0.5) * 2.0;
        let (swell, up) = ((-t).max(0.0), t.max(0.0));
        let period = 4.0 * 2.2f32.powf(size) * self.sr;
        let depth = swell * (0.35 + 0.55 * (size + 1.0) * 0.5);
        let by = CTL as f32;
        let amp = [self.wander[0].step(by, period), self.wander[1].step(by, period)];
        let tilt = self.wander[2].step(by, period) - 0.5;
        self.c.swell_amp = amp.map(|m| 1.0 - depth * (1.0 - m));
        let slope = slope_of(color) + tilt * 2.0 * swell * 3.0;
        let slope = slope.clamp(colour::SLOPE_MIN, colour::SLOPE_MAX);
        self.colour.set_slope(slope);
        self.c.colour_gain = self.colour.gain(slope);
        self.c.bed = 1.0 - smooth(0.15, 0.85, up);
        self.c.rain = smooth(0.0, 0.25, up);
        self.c.rate = rain::rate_at(up, size);
        self.c.size = size;
    }

    /// The focus filter: a band-pass above the middle, a hollow below.
    fn control_focus(&mut self, color: f32, focus: f32) {
        let mut t = (focus - 0.5) * 2.0;
        let mut hz = band_hz(color);
        if self.notes_mode() {
            t = t.max(0.35);
            if let Some(n) = self.last_note {
                hz = 440.0 * 2f32.powf((f32::from(n) - 69.0 + self.slide) / 12.0);
            }
        }
        self.fc.set(hz.ln());
        let hz = self.fc.advance(CTL).exp();
        if t >= 0.0 {
            let m = smooth(0.0, 0.35, t);
            let q = 0.7 * (60.0f32 / 0.7).powf(t.powf(0.8));
            self.c.focus = Svf::new(hz, q, self.sr);
            self.c.focus_dry = 1.0 - m;
            self.c.focus_band = m * (q / 0.7).sqrt();
            self.c.focus_notch = 0.0;
        } else {
            self.c.focus = Svf::new(hz, 0.9, self.sr);
            self.c.focus_dry = 1.0;
            self.c.focus_band = 0.0;
            self.c.focus_notch = -t * 0.97;
        }
    }

    fn control_lift(&mut self) {
        let l = self.lift;
        let hz = 20.0 * 450f32.powf(l);
        self.c.lift = Svf::new(hz, 0.7 + 2.8 * l, self.sr);
        self.c.lift_mix = (l * 50.0).min(1.0);
        self.c.lift_gain = 1.0 + 0.8 * l;
    }

    /// The focus filter on channel `c`.
    #[inline]
    fn focus_one(&mut self, c: usize, x: f32) -> f32 {
        let k = &self.c;
        if k.focus_dry >= 1.0 && k.focus_notch == 0.0 {
            return x;
        }
        let (band, _) = k.focus.run(&mut self.focus_ic[c], x);
        let kq = k.focus.k;
        x * k.focus_dry + band * kq * (k.focus_band - k.focus_notch)
    }

    /// The lift (a high-pass) on channel `c`.
    #[inline]
    fn lift_one(&mut self, c: usize, x: f32) -> f32 {
        let k = &self.c;
        if k.lift_mix <= 0.0 {
            return x;
        }
        let (band, low) = k.lift.run(&mut self.lift_ic[c], x);
        let hp = x - k.lift.k * band - low;
        (x + (hp * k.lift_gain - x) * k.lift_mix).clamp(-8.0, 8.0)
    }

    /// One sample, left and right, before the gains.
    #[inline]
    fn voice(&mut self) -> [f32; 2] {
        let mut s = [0.0f32; 2];
        for c in 0..2 {
            let w = self.rng[c].white();
            let x = self.colour.tick(c, w) * self.c.colour_gain;
            let x = self.hp[c].process_sample(x) * self.c.swell_amp[c];
            let x = self.focus_one(c, x) * self.c.bed;
            s[c] = x;
        }
        if self.c.rain > 0.0 {
            let (l, r) = self.rain.tick(self.c.rate, self.c.size);
            s[0] += l * self.c.rain;
            s[1] += r * self.c.rain;
        }
        let [l, r] = s;
        let (m, d) = ((l + r) * std::f32::consts::FRAC_1_SQRT_2, (l - r) * std::f32::consts::FRAC_1_SQRT_2);
        [self.lift_one(0, m * self.c.width[0] + d * self.c.width[1]), self.lift_one(1, m * self.c.width[0] - d * self.c.width[1])]
    }

    /// One sample's gains: the level, the pump's duck, the gate's glide.
    #[inline]
    fn gains(&mut self, now: i64) -> f32 {
        let release = self.c.release;
        let key = self.env.step(now, || 0, || release, 0.75);
        let target = self.gate_target();
        let coef = if target > self.gate { time_coef(5.0, self.sr) } else { time_coef(80.0, self.sr) };
        self.gate = flush(target + (self.gate - target) * coef);
        self.level.next() * (1.0 - self.pump.value() * key) * self.gate
    }
}

/// Transparent to 0.9, then bent to 1.
#[inline]
fn soft(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.9 { x } else { (0.9 + 0.1 * ((a - 0.9) * 10.0).tanh()).copysign(x) }
}

impl Plugin for Noise {
    param_plumbing!(NOISE_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.colour.prepare(self.sr);
        self.rain.prepare(self.sr);
        for f in &mut self.hp {
            f.set(FilterType::HighPass, 20.0, std::f32::consts::FRAC_1_SQRT_2, 0.0, self.sr);
        }
        for s in [&mut self.color, &mut self.focus, &mut self.grain, &mut self.size, &mut self.width, &mut self.pump, &mut self.fc] {
            s.set_time(20.0, self.sr);
        }
        self.level.set_time(20.0, self.sr);
        self.update();
        self.reset();
        self.snap();
        self.control();
    }

    fn reset(&mut self) {
        self.colour.reset();
        self.hp.iter_mut().for_each(Biquad::reset);
        self.rain.clear();
        self.env.reset();
        self.focus_ic = [[0.0; 2]; 2];
        self.lift_ic = [[0.0; 2]; 2];
        self.n_held = 0;
        self.slide = 0.0;
        self.n_slides = 0;
        self.gate = self.gate_target();
    }

    fn set_transport(&mut self, t: &Transport) {
        if t.tempo.is_finite() && t.tempo > 1.0 {
            self.tempo = t.tempo;
        }
    }

    fn note_on(&mut self, _offset: usize, note: u8, velocity: u8) {
        if velocity == 0 {
            return self.note_off(0, note);
        }
        self.note_off(0, note);
        if self.n_held < HELD {
            self.held[self.n_held] = note;
            self.n_held += 1;
        }
        self.last_note = Some(note);
        self.velocity = f32::from(velocity.min(127)) / 127.0;
    }

    fn note_off(&mut self, _offset: usize, note: u8) {
        if let Some(i) = self.held[..self.n_held].iter().position(|n| *n == note) {
            self.held.copy_within(i + 1..self.n_held, i);
            self.n_held -= 1;
        }
    }

    fn all_notes_off(&mut self) {
        self.n_held = 0;
    }

    fn slide(&mut self, offset: usize, semitones: f32) -> bool {
        let v = if semitones.is_finite() { semitones.clamp(-crate::SLIDE_SEMIS, crate::SLIDE_SEMIS) } else { 0.0 };
        if self.n_slides == SLIDES {
            self.slide = self.slides[0].1;
            self.slides.copy_within(1.., 0);
            self.n_slides -= 1;
        }
        self.slides[self.n_slides] = (self.clock.saturating_add(offset as i64), v);
        self.n_slides += 1;
        true
    }


    fn midi(&mut self, _offset: usize, msg: [u8; 3]) {
        // Reset controllers: the slide goes (the wheel moves nothing here).
        if msg[0] & 0xF0 == 0xB0 && msg[1] == 121 {
            self.slide = 0.0;
        self.n_slides = 0;
        }
    }

    fn key_on(&mut self, offset: usize, note: u8, velocity: u8) {
        let want = self.p.v(NOTE);
        if velocity == 0 || (want >= 0.0 && want.round() as i32 != i32::from(note)) {
            return;
        }
        self.env.trigger(self.clock, offset, velocity, self.sr, 0.867 * ONSET_ZERO, 0.25);
    }

    fn wants_key(&self) -> bool {
        true
    }

    fn key_reset(&mut self) {
        self.env.clear_pending();
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len());
        let n = if ch == 0 { frames } else { frames_in(io, frames, ch) };
        if self.asleep() {
            self.snap();
            self.rain.clear();
            self.env.reset();
            self.take_slides(self.clock.saturating_add(n as i64));
            for b in io.iter_mut().take(ch) {
                b.iter_mut().take(n).for_each(|x| *x = 0.0);
            }
            self.clock = self.clock.saturating_add(n as i64);
            return;
        }
        let mut i = 0;
        while i < n {
            if self.phase == 0 {
                self.take_slides(self.clock.saturating_add(i as i64));
                self.control();
            }
            let run = (CTL - self.phase).min(n - i);
            for j in 0..run {
                let g = self.gains(self.clock.saturating_add((i + j) as i64));
                let [l, r] = self.voice();
                let (l, r) = (soft(l * g), soft(r * g));
                match ch {
                    0 => {}
                    1 => io[0][i + j] = 0.5 * (l + r),
                    _ => {
                        io[0][i + j] = l;
                        io[1][i + j] = r;
                    }
                }
            }
            self.phase = (self.phase + run) % CTL;
            i += run;
        }
        self.clock = self.clock.saturating_add(n as i64);
    }

    fn tail_samples(&self) -> usize {
        (self.sr * 0.6) as usize
    }
}
