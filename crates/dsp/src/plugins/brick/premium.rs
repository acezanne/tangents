//! tg-brick's premium mode: a mastering chain ahead of the limiter, for a finished mix (one
//! instance on the main channel or on a mixdown, not one per track). It costs several times what
//! the plain limiter does and adds latency of its own.
//!
//! `premium` (off by default) switches it in. In order:
//!
//! 1. **Equalizer** (`eq`): tg-basics' filters and bands, under the same ids (`highpass`,
//!    `lowpass`, `b1_on` … `b5_q`).
//! 2. **Three band compressor** (`bands`): two crossovers (`split_lo`, `split_hi`) and a
//!    compressor a band (`low_character`, `low_amount`, and the same for `mid_` and `high_`),
//!    each band's level kept.
//! 3. **Tape** (`tape`): saturation with a recorder's emphasis and tone, oversampled.
//! 4. **Stereo** (`width`, `mono_below`).
//!
//! Then the limiter as ever (`amount`, `character`), which holds the ceiling whatever the chain
//! does. Each section at its default is skipped, so premium switched on with nothing set is the
//! plain limiter on a mix [`Premium::latency`] samples later.

pub mod bands;
mod eq;
pub mod tape;
pub mod width;

use crate::params::Params;
use crate::plugins::basics::{BANDS as EQ_BANDS, Band};
use crate::util::DelayLine;

pub use bands::BandsReading;

/// The parameters' places in tg-brick's table: the limiter's two, the switch, then the chain's.
pub(super) const AMOUNT: usize = 0;
pub(super) const CHARACTER: usize = 1;
pub(super) const PREMIUM: usize = 2;
const HIGHPASS: usize = 3;
const LOWPASS: usize = 4;
const EQ0: usize = 5;
const SPLIT_LO: usize = EQ0 + 5 * EQ_BANDS;
const SPLIT_HI: usize = SPLIT_LO + 1;
const COMP0: usize = SPLIT_HI + 1;
const TAPE: usize = COMP0 + 2 * bands::BANDS;
const WIDTH: usize = TAPE + 1;
const MONO_BELOW: usize = TAPE + 2;
/// How many parameters tg-brick has.
pub(super) const COUNT: usize = MONO_BELOW + 1;

/// The crossovers' ids, the lower first.
pub const SPLIT_IDS: [&str; 2] = ["split_lo", "split_hi"];
/// Each band's pad: its ids (across character, up amount), low to high.
pub const BAND_PADS: [[&str; 2]; bands::BANDS] =
    [["low_character", "low_amount"], ["mid_character", "mid_amount"], ["high_character", "high_amount"]];
/// The bands' names.
pub const BAND_NAMES: [&str; bands::BANDS] = ["low", "mid", "high"];

pub(super) struct Premium {
    eq: eq::Eq,
    bands: bands::Bands,
    tape: tape::Tape,
    width: width::Width,
    /// Channels past the second: delayed like the two the chain works on.
    rest: Vec<DelayLine>,
}

impl Premium {
    pub(super) fn new() -> Premium {
        Premium {
            eq: eq::Eq::default(),
            bands: bands::Bands::default(),
            tape: tape::Tape::default(),
            width: width::Width::default(),
            rest: Vec::new(),
        }
    }

    pub(super) fn prepare(&mut self, sr: f32, channels: usize) {
        self.eq.prepare(sr);
        self.bands.prepare(sr);
        self.tape.prepare(sr);
        self.width.prepare(sr);
        let latency = self.latency();
        self.rest = (2..channels)
            .map(|_| {
                let mut d = DelayLine::default();
                d.allocate(latency + 2);
                d
            })
            .collect();
    }

    /// The chain's own latency, samples: the compressors' lookahead and the tape's filters. The
    /// same whatever is switched in.
    pub(super) fn latency(&self) -> usize {
        self.bands.latency() + tape::DELAY
    }

    /// The parameters as they stand.
    pub(super) fn update(&mut self, p: &Params) {
        let get = |id: &str| p.get(id).unwrap_or(0.0);
        let eq: [Band; EQ_BANDS] = std::array::from_fn(|n| Band::of(&get, n));
        self.eq.set(p.v(HIGHPASS), p.v(LOWPASS), &eq);
        let comps = std::array::from_fn(|b| (p.v(COMP0 + 2 * b), p.v(COMP0 + 2 * b + 1)));
        self.bands.set(p.v(SPLIT_LO), p.v(SPLIT_HI), comps);
        self.tape.set(p.v(TAPE));
        self.width.set(p.v(WIDTH), p.v(MONO_BELOW));
    }

    pub(super) fn reset(&mut self) {
        self.eq.reset();
        self.bands.reset();
        self.tape.reset();
        self.width.reset();
        self.rest.iter_mut().for_each(DelayLine::clear);
    }

    pub(super) fn reading(&self) -> BandsReading {
        self.bands.reading()
    }

    /// `frames` of `io`'s first `ch` channels through the chain: the first two processed (as a
    /// stereo pair, or one alone), any more only delayed.
    pub(super) fn process(&mut self, io: &mut [Vec<f32>], frames: usize, ch: usize) {
        let pair = ch.min(2);
        // Nothing that is not a number gets into a filter (it would never leave).
        for buf in io.iter_mut().take(pair) {
            for x in buf.iter_mut().take(frames) {
                if !x.is_finite() {
                    *x = 0.0;
                }
            }
        }
        self.eq.process(io, frames, pair);
        self.bands.process(io, frames, pair);
        self.tape.process(io, frames, pair);
        self.width.process(io, frames, pair);
        let tap = self.latency() + 1;
        for (buf, d) in io.iter_mut().skip(2).take(ch.saturating_sub(2)).zip(self.rest.iter_mut()) {
            for x in buf.iter_mut().take(frames) {
                d.push(*x);
                *x = d.tap(tap);
            }
        }
    }
}

#[cfg(test)]
mod tests;
