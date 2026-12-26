//! Room feedback: the loop a loud amp closes through the air. The speaker's sound crosses the
//! room to the instrument, sets its strings ringing, and the pickup sends them back to the amp.
//!
//! **The loop**, per amp (each sample, the injection computed from the previous ones, so there
//! is no zero-delay path):
//!
//! 1. **The tap**: the amp's output after the speaker and mic, before master (master is a clean
//!    level after the amp: the loop hears the room, not the recording).
//! 2. **The room path**: a delay for the speaker-to-instrument distance, plus that setting's
//!    response (see [`ROOMS`]): the 4×12 close is a short, tight path lifting the upper mids;
//!    the 2×15 ribbon a longer, low, booming one; the 4×12 room the longest, with two
//!    reflections, diffuse; with the speaker off, a neutral path (a plain band, a middling
//!    distance). The delay drifts a little, slowly (air, the player swaying): the instance's
//!    seed sets the drift, so a bounce plays as the live transport does; the condition widens it.
//! 3. **The strings**: three resonators standing for the string and its partials, tuned to the
//!    note the input plays (the pitch tracker, the tuner's, run while the loop is on) and to its
//!    octave and the fifth above that (the second and third harmonics). They glide to each new
//!    note. Each is narrow (a string rings about a second on its own): where the room's delay
//!    puts a partial's loop phase near zero that partial wins; a small change in the input
//!    (level, so the amp's compression, or pitch, so the phase) changes which one, and how fast.
//! 4. **The coupling**: the strings' sum times the intensity, through a soft limiter (it can
//!    sustain and howl, never run away), back into the input before the input gain (it is the
//!    pickup's signal). The amp's own compression is what holds a howl at its level.
//!
//! The coupling also follows the amp's wake: two seconds after the input falls silent the loop
//! fades with the noise (half a second), as a player's hand damps the strings, so a silent
//! track ends in exact silence and the amp can sleep. Silence in with nothing ringing stays
//! silence: nothing excites the strings. At trash the hiss and hum can tickle the strings while
//! the amp is awake (at most two and a half seconds past the input); at mint there is no noise.

use crate::biquad::{Biquad, FilterType};
use crate::util::flush;

/// The longest delay the line holds (s): the room's last reflection and the drift.
const MAX_DELAY_S: f32 = 0.03;
/// The strings' partials (of the tracked note) and their weights.
const PARTIALS: [f32; 3] = [1.0, 2.0, 3.0];
const WEIGHTS: [f32; 3] = [1.0, 0.8, 0.6];
/// The strings' bandwidth: at least this (Hz), or this fraction of the frequency.
const BW_HZ: f32 = 1.5;
const BW_REL: f32 = 0.004;
/// The limiter's ceiling (input full scale).
const LIMIT: f32 = 0.5;
/// The coupling at intensity 1 and its rise to 11 (dB).
const COUPLE_AT_1: f32 = 0.015;
const COUPLE_SPAN_DB: f32 = 34.0;

/// A speaker setting's path: delay (ms), two reflections (ms, gain), two filters
/// (kind, Hz, Q, dB) and the path's level.
pub struct Room {
    pub delay_ms: f32,
    pub reflections: [(f32, f32); 2],
    pub filters: [(FilterType, f32, f32, f32); 2],
    pub level: f32,
}

/// The paths, in the speaker switch's order (see `cab::CABS`).
pub const ROOMS: [Room; 4] = [
    // 4×12 close: about 0.8 m, tight, the upper mids up.
    Room {
        delay_ms: 2.4,
        reflections: [(0.0, 0.0); 2],
        filters: [(FilterType::HighPass, 180.0, 0.7, 0.0), (FilterType::Peak, 2000.0, 0.9, 6.0)],
        level: 1.0,
    },
    // 2×15 ribbon: about 1.4 m, low and booming.
    Room {
        delay_ms: 4.2,
        reflections: [(0.0, 0.0); 2],
        filters: [(FilterType::LowPass, 450.0, 0.7, 0.0), (FilterType::Peak, 110.0, 1.0, 3.0)],
        level: 0.4,
    },
    // 4×12 room: about 2.3 m, the floor's and a wall's reflections.
    Room {
        delay_ms: 6.8,
        reflections: [(10.9, 0.55), (16.7, 0.35)],
        filters: [(FilterType::HighPass, 120.0, 0.6, 0.0), (FilterType::LowPass, 3500.0, 0.6, 0.0)],
        level: 1.1,
    },
    // Off: a neutral path, a middling distance.
    Room {
        delay_ms: 3.0,
        reflections: [(0.0, 0.0); 2],
        filters: [(FilterType::HighPass, 100.0, 0.7, 0.0), (FilterType::LowPass, 5000.0, 0.7, 0.0)],
        level: 1.0,
    },
];

/// The coupling for an intensity (1 … 11).
pub fn coupling(intensity: f32) -> f32 {
    let i = if intensity.is_finite() { intensity.clamp(1.0, 11.0) } else { 5.0 };
    COUPLE_AT_1 * 10f32.powf(COUPLE_SPAN_DB / 20.0 * (i - 1.0) / 10.0)
}

/// A string: a narrow resonator, kept as a turning phasor (`s ← r·e^{jω}·s + 2(1 - r)·x`: unit
/// gain at its centre for a real input), in double precision (its pole sits very near the
/// circle). What it gives the pickup is the phasor's real part turned by `turn`: the room
/// path's own phase at this partial taken back out (a string's sound reaches the pickup in step
/// with what drove it), so the loop's phase there is left to the amp and the air's drift.
#[derive(Debug, Clone, Copy, Default)]
struct Res {
    re: f64,
    im: f64,
    pr: f64,
    pi: f64,
    gain: f64,
    turn: (f64, f64),
}

impl Res {
    fn tune(&mut self, hz: f32, sr: f32, turn: f64) {
        let hz = f64::from(hz.clamp(20.0, 0.45 * sr));
        let sr = f64::from(sr);
        let bw = f64::from(BW_HZ).max(f64::from(BW_REL) * hz);
        let r = (-std::f64::consts::PI * bw / sr).exp();
        let w = std::f64::consts::TAU * hz / sr;
        (self.pr, self.pi) = (r * w.cos(), r * w.sin());
        self.gain = 2.0 * (1.0 - r);
        self.turn = (turn.cos(), turn.sin());
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let x = self.gain * f64::from(x);
        let re = self.pr * self.re - self.pi * self.im + x;
        let im = self.pr * self.im + self.pi * self.re;
        let tiny = |v: f64| if v.abs() < 1e-30 { 0.0 } else { v };
        (self.re, self.im) = (tiny(re), tiny(im));
        (self.re * self.turn.0 - self.im * self.turn.1) as f32
    }

    fn reset(&mut self) {
        (self.re, self.im) = (0.0, 0.0);
    }
}

/// The room path's phase at `hz` (radians): its delays (direct and reflections, at their
/// nominal lengths) and its filters.
fn path_phase(room: &Room, filters: &[Biquad; 2], hz: f32, sr: f32) -> f64 {
    let w = std::f64::consts::TAU * f64::from(hz) / f64::from(sr);
    let ms = |m: f32| f64::from(m) * 1e-3 * f64::from(sr);
    let (mut re, mut im) = ((w * ms(room.delay_ms)).cos(), -(w * ms(room.delay_ms)).sin());
    for (m, g) in room.reflections {
        if m > 0.0 {
            re += f64::from(g) * (w * ms(m)).cos();
            im -= f64::from(g) * (w * ms(m)).sin();
        }
    }
    let mut phase = im.atan2(re);
    for f in filters {
        let c = f.coeffs;
        let z = |k: f64| ((w * k).cos(), -(w * k).sin());
        let ((c1, s1), (c2, s2)) = (z(1.0), z(2.0));
        let num = (f64::from(c.b0) + f64::from(c.b1) * c1 + f64::from(c.b2) * c2, f64::from(c.b1) * s1 + f64::from(c.b2) * s2);
        let den = (1.0 + f64::from(c.a1) * c1 + f64::from(c.a2) * c2, f64::from(c.a1) * s1 + f64::from(c.a2) * s2);
        phase += num.1.atan2(num.0) - den.1.atan2(den.0);
    }
    phase
}

/// One amp's loop.
#[derive(Debug, Clone, Default)]
pub struct Loop {
    line: Vec<f32>,
    mask: usize,
    at: usize,
    filters: [Biquad; 2],
    strings: [Res; 3],
    room: usize,
    /// The injection for the next sample (input full scale).
    pub out: f32,
}

impl Loop {
    /// Sizes the line (allocates: `prepare` only) and sets the path.
    pub fn prepare(&mut self, sr: f32, cab: usize) {
        let n = ((MAX_DELAY_S * sr) as usize + 4).next_power_of_two();
        self.line = vec![0.0; n];
        self.mask = n - 1;
        self.choose(cab, sr);
        self.reset();
    }

    /// The speaker setting's path (keeps the state).
    pub fn choose(&mut self, cab: usize, sr: f32) {
        self.room = cab.min(ROOMS.len() - 1);
        let room = &ROOMS[self.room];
        for (f, (kind, hz, q, db)) in self.filters.iter_mut().zip(room.filters) {
            f.set(kind, hz, q, db, sr);
        }
    }

    /// The strings on note `hz`.
    pub fn tune(&mut self, hz: f32, sr: f32) {
        for (s, k) in self.strings.iter_mut().zip(PARTIALS) {
            let turn = -path_phase(&ROOMS[self.room], &self.filters, hz * k, sr);
            s.tune(hz * k, sr, turn);
        }
    }

    pub fn reset(&mut self) {
        self.line.iter_mut().for_each(|v| *v = 0.0);
        self.at = 0;
        self.filters.iter_mut().for_each(Biquad::reset);
        self.strings.iter_mut().for_each(Res::reset);
        self.out = 0.0;
    }

    /// A delayed read, `d` samples back (fractional).
    #[inline]
    fn read(&self, d: f32) -> f32 {
        let d = d.clamp(1.0, self.mask as f32 - 1.0);
        let i = d.floor();
        let f = d - i;
        let i = i as usize;
        let a = self.line[(self.at + self.mask + 1 - i) & self.mask];
        let b = self.line[(self.at + self.mask - i) & self.mask];
        a + (b - a) * f
    }

    /// The amp's output `y` (before master) in; the next injection out. `delays` are the
    /// direct path's and the reflections' (samples), `couple` the coupling (wake included),
    /// `tuned` whether the strings have a note.
    #[inline]
    pub fn run(&mut self, y: f32, room: &Room, delays: [f32; 3], couple: f32, tuned: bool) -> f32 {
        if self.line.is_empty() {
            return 0.0;
        }
        let y = if y.is_finite() { y } else { 0.0 };
        self.at = (self.at + 1) & self.mask;
        self.line[self.at] = y;
        let mut air = self.read(delays[0]);
        for (k, (ms, g)) in room.reflections.iter().enumerate() {
            if *ms > 0.0 {
                air += g * self.read(delays[k + 1]);
            }
        }
        let [low, high] = &mut self.filters;
        let air = high.process_sample(low.process_sample(air)) * room.level;
        let mut s = 0.0;
        if tuned {
            for (r, w) in self.strings.iter_mut().zip(WEIGHTS) {
                s += w * r.run(air);
            }
        }
        let x = couple * s;
        self.out = flush(LIMIT * x / (1.0 + (x / LIMIT) * (x / LIMIT)).sqrt());
        self.out
    }
}
