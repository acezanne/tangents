//! tg-sunnnnnnn's speaker and microphone: three cabinets drawn with filters (no impulse
//! responses), and "off".
//!
//! Each is a chain of second-order sections at the host rate: the cabinet's resonance (a bump
//! where the cone and the air in the box ring together), the box's low-mid colour, the cone's
//! break-up (peaks and a dip where it stops moving as one piece), the steep fall above the
//! speaker's top (a 4th-order low-pass and more), and the microphone (proximity lift, presence
//! or a ribbon's darker top).
//!
//! 1. **4×12 close**: closed back (resonance near 105 Hz, a firm low cut under it), a dynamic
//!    mic at the cone's edge: mids forward (peaks at 1.8 and 3.4 kHz), gone above about 5 kHz.
//! 2. **2×15 ribbon**: two 15-inch cones (resonance near 75 Hz, deeper), a ribbon a foot back:
//!    some proximity lift, a lower break-up (1.4 kHz), a dark smooth top (falling from 2.2 kHz,
//!    gone above about 3.8 kHz).
//! 3. **4×12 room**: the same cabinet heard by a condenser two metres back: less low end, a
//!    flatter, more open top (to about 6.5 kHz), and the room's first reflections (the floor
//!    first, then walls and ceiling: delayed, quieter, darker copies).
//! 4. **off**: the amp alone, flat.
//!
//! Their levels are matched to "off" over the guitar's band (equal power per octave, 80 Hz to
//! 5 kHz), computed from the filters when the rate is set. A change of cabinet crossfades over
//! 25 ms (both chains run meanwhile).

use crate::biquad::{Biquad, Coeffs, FilterType};
use crate::util::{DelayLine, Smoother, flush, ms_to_samples};

/// The settings, in the switch's order.
pub const CABS: [&str; 4] = ["4×12 close", "2×15 ribbon", "4×12 room", "off"];
/// "off": the amp alone.
pub const OFF: usize = 3;
/// Sections per cabinet (unused ones pass the signal).
const SECTIONS: usize = 9;
/// The room's reflections: delay (ms) and gain.
const REFLECTIONS: [(f32, f32); 5] = [(2.9, 0.55), (7.3, 0.34), (11.1, 0.27), (17.6, 0.21), (23.4, 0.16)];
/// The reflections' darkening (one-pole low-pass, Hz).
const REFLECTION_LP_HZ: f32 = 3800.0;
/// The crossfade between cabinets (ms).
const FADE_MS: f32 = 25.0;

type Section = (FilterType, f32, f32, f32);

/// The sections of cabinet `which`: (kind, Hz, Q, dB).
fn sections(which: usize) -> &'static [Section] {
    use FilterType::{HighPass, HighShelf, LowPass, LowShelf, Peak};
    match which {
        0 => &[
            (HighPass, 70.0, 0.9, 0.0),
            (Peak, 105.0, 1.6, 3.5),
            (Peak, 400.0, 1.0, -2.5),
            (Peak, 1800.0, 1.1, 3.5),
            (Peak, 3400.0, 3.0, 4.0),
            (Peak, 5000.0, 2.5, -5.0),
            (LowPass, 5200.0, 0.54, 0.0),
            (LowPass, 5200.0, 1.31, 0.0),
            (LowPass, 7500.0, 0.7, 0.0),
        ],
        1 => &[
            (HighPass, 45.0, 0.8, 0.0),
            (Peak, 75.0, 1.3, 4.0),
            (LowShelf, 180.0, 0.7, 2.0),
            (Peak, 700.0, 0.8, -2.0),
            (Peak, 1400.0, 1.4, 2.5),
            (Peak, 2600.0, 2.0, -3.0),
            (HighShelf, 2200.0, 0.7, -5.0),
            (LowPass, 3800.0, 0.54, 0.0),
            (LowPass, 3800.0, 1.31, 0.0),
        ],
        _ => &[
            (HighPass, 85.0, 0.7, 0.0),
            (Peak, 115.0, 1.2, 2.0),
            (Peak, 450.0, 0.9, -1.5),
            (Peak, 2400.0, 1.0, 2.5),
            (Peak, 3800.0, 2.5, 2.0),
            (LowPass, 6500.0, 0.54, 0.0),
            (LowPass, 6500.0, 1.31, 0.0),
            (LowPass, 9000.0, 0.6, 0.0),
        ],
    }
}

/// One cabinet's chain.
#[derive(Debug, Clone, Default)]
struct Voice {
    f: [Biquad; SECTIONS],
    gain: f32,
}

impl Voice {
    fn prepare(&mut self, which: usize, sr: f32) {
        self.f = [Biquad::default(); SECTIONS];
        for (f, (kind, hz, q, db)) in self.f.iter_mut().zip(sections(which)) {
            f.set(*kind, hz.min(0.45 * sr), *q, *db, sr);
        }
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let mut v = x;
        for f in &mut self.f {
            v = f.process_sample(v);
        }
        v * self.gain
    }

    fn reset(&mut self) {
        self.f.iter_mut().for_each(Biquad::reset);
    }
}

/// The magnitude (linear) of cabinet `which`'s sections at `hz` (no level match, no room).
fn chain_mag(which: usize, hz: f32, sr: f32) -> f32 {
    sections(which)
        .iter()
        .map(|(kind, f, q, db)| Coeffs::design(*kind, f.min(0.45 * sr), *q, *db, sr).magnitude_db(hz, sr))
        .map(|db| 10f32.powf(db / 20.0))
        .product()
}

/// The response (dB) of cabinet `which` at `hz`, level matched, the room's reflections left
/// out (they comb); 0 for "off".
pub fn response_db(which: usize, hz: f32, sr: f32) -> f32 {
    if which >= OFF {
        return 0.0;
    }
    20.0 * (chain_mag(which, hz, sr) * match_gain(which, sr)).max(1e-9).log10()
}

/// The gain that matches cabinet `which` to "off" over the guitar's band.
fn match_gain(which: usize, sr: f32) -> f32 {
    let n = 48;
    let (lo, hi) = (80.0f32, 5000.0f32.min(0.45 * sr));
    let mut power = 0.0;
    for k in 0..n {
        let hz = lo * (hi / lo).powf((k as f32 + 0.5) / n as f32);
        power += chain_mag(which, hz, sr).powi(2);
    }
    power /= n as f32;
    if which == 2 {
        // The reflections add their (incoherent) power.
        power *= 1.0 + REFLECTIONS.iter().map(|(_, g)| g * g).sum::<f32>() * 0.6;
    }
    if power > 1e-12 { power.sqrt().recip() } else { 1.0 }
}

/// The speaker and mic of one channel.
#[derive(Debug, Clone)]
pub struct Cabs {
    voices: [Voice; 3],
    mix: [Smoother; 4],
    room: DelayLine,
    taps: [(f32, f32); REFLECTIONS.len()],
    lp: f32,
    lp_coef: f32,
}

impl Default for Cabs {
    fn default() -> Self {
        Cabs {
            voices: Default::default(),
            mix: [Smoother::new(0.0); 4],
            room: DelayLine::default(),
            taps: [(1.0, 0.0); REFLECTIONS.len()],
            lp: 0.0,
            lp_coef: 0.0,
        }
    }
}

impl Cabs {
    pub fn prepare(&mut self, sr: f32, which: usize) {
        for (i, v) in self.voices.iter_mut().enumerate() {
            v.prepare(i, sr);
            v.gain = match_gain(i, sr);
        }
        for (t, (ms, g)) in self.taps.iter_mut().zip(REFLECTIONS) {
            *t = (ms_to_samples(ms, sr).max(1.0), g);
        }
        self.room.allocate(ms_to_samples(30.0, sr) as usize + 8);
        self.lp_coef = 1.0 - (-std::f32::consts::TAU * REFLECTION_LP_HZ.min(0.45 * sr) / sr).exp();
        self.mix = [Smoother::new(0.0); 4];
        for m in &mut self.mix {
            m.set_time(FADE_MS / 3.0, sr);
        }
        self.choose(which);
        self.mix.iter_mut().for_each(Smoother::snap);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.voices.iter_mut().for_each(Voice::reset);
        self.room.clear();
        self.lp = 0.0;
    }

    /// The setting to fade to.
    pub fn choose(&mut self, which: usize) {
        let which = which.min(OFF);
        // One coming back from silence starts clean.
        if which < OFF && self.mix[which].value() <= 0.0 {
            self.voices[which].reset();
            if which == 2 {
                self.room.clear();
                self.lp = 0.0;
            }
        }
        for (i, m) in self.mix.iter_mut().enumerate() {
            m.set(if i == which { 1.0 } else { 0.0 });
        }
    }

    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let mut y = 0.0;
        for i in 0..3 {
            let g = self.mix[i].next();
            if g <= 0.0 {
                continue;
            }
            let mut v = self.voices[i].run(x);
            if i == 2 {
                v += self.reflect(v);
            }
            y += g * v;
        }
        let off = self.mix[OFF].next();
        y + off * x
    }

    /// The room's reflections of `v` (pushed): their darkened sum.
    #[inline]
    fn reflect(&mut self, v: f32) -> f32 {
        self.room.push(v);
        let mut sum = 0.0;
        for (d, g) in &self.taps {
            sum += g * self.room.read(*d);
        }
        self.lp = flush(self.lp + self.lp_coef * (sum - self.lp));
        self.lp
    }
}
