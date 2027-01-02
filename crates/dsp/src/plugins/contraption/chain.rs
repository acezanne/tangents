//! A chain that hangs from a cymbal's middle and lies on it out to its rim: its links are thrown up by the metal
//! as it moves and land on it again, and each that lands is a small, short blow. That is the sizzle.
//!
//! The chain rests on the cymbal in [`RESTS`] places, [`LINKS`] links at each. A link in the air only falls; one
//! that meets the metal is turned round by it and gives it a blow in return ([`Links::go`]). Quieter than what
//! throws a link up against its weight, the cymbal rings on alone.
//!
//! **It always dies away.** The links hear the metal a chunk late, so their blows do not take from it just what
//! they should, and could rouse it for ever. So only its low tones ([`deep`]) throw them, and there is a purse,
//! filled by what the chain damps those tones by, a share of them a second. It pays for what the blows give back to
//! them, at most [`BACK`] of what was taken ([`Links::spent`]): so they only ever fall, and the sizzle with them.
//! The high tones, which throw nothing, get louder blows than life has them ([`Chain::loud`]).

use super::bank::CHUNK;
use super::{RESTS, Spot};

const LINKS: usize = 6;
/// The longest a link's blow may be, samples.
const LONGEST: usize = 24;

/// How a chain is hung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chain {
    pub on: bool,
    /// The way it lies from the middle, degrees round as the microphones'.
    pub turn: f32,
    /// How far out it reaches, of the way to the rim (more: the rest hangs over it).
    pub length: f32,
    /// Small links (0) … large ones (1): how long each stays where it lands.
    pub links: f32,
    /// A light chain (0) … a heavy one (1).
    pub weight: f32,
    /// How easily it is thrown up: held down (0) … dancing (1).
    pub loose: f32,
}

/// The shortest and the longest chain.
pub const LENGTHS: [f32; 2] = [0.3, 1.3];

impl Chain {
    pub const NONE: Chain = Chain { on: false, turn: 50.0, length: 1.1, links: 0.35, weight: 0.5, loose: 0.6 };

    /// How far out it lies on the cymbal: to its rim at most.
    pub fn lies(&self) -> f32 {
        self.length.clamp(LENGTHS[0], LENGTHS[1]).min(0.985)
    }

    /// Where it lies on the cymbal `share` (0 … 1) of the way along that, about the middle (−1 … 1 each way).
    /// Never quite a straight line.
    pub fn along(&self, share: f32) -> [f32; 2] {
        let far = INNER + (self.lies() - INNER) * share.clamp(0.0, 1.0);
        let bend = 0.10 * (share * 7.3).sin() * share * (1.3 - share);
        let (s, c) = (self.turn.to_radians() + bend).sin_cos();
        [far * c, -far * s]
    }

    /// The places it rests at on body `b`.
    pub(super) fn rests(&self, b: usize) -> [Spot; RESTS] {
        std::array::from_fn(|k| {
            let [x, y] = self.along((k as f32 + 0.8) / RESTS as f32);
            Spot::on(b, 0.5 + 0.5 * x, 0.5 + 0.5 * y)
        })
    }

    /// The share of what sounds that it takes, a second.
    fn takes(&self) -> f32 {
        0.4 * 9f32.powf(self.weight.clamp(0.0, 1.0))
    }

    /// How much louder its blows are to the high tones.
    pub(super) fn loud(&self) -> f32 {
        3.0 * 2f32.powf(self.weight.clamp(0.0, 1.0))
    }

    /// What one link weighs, kg.
    fn link(&self) -> f32 {
        0.001 * 8f32.powf(self.weight.clamp(0.0, 1.0))
    }
}

/// Where it begins, of the way to the rim: beside what holds the cymbal.
pub const INNER: f32 = 0.05;
/// What pulls a link down, m/s², at `loose` a half.
const FALLS: f32 = 9.81;
/// A link that meets the metal slower than this (m/s) lies on it.
const LIES: f32 = 0.004;
/// The highest one is thrown, metres: the others hold it.
const HIGHEST: f32 = 0.02;
/// The most of what there is to spend that one blow may take.
const AT_ONCE: f32 = 0.3;
/// How long what is not spent is kept, seconds.
const SPENT: f32 = 0.2;
/// How much of what the chain takes from the low tones its blows may give back.
const BACK: f32 = 0.8;
/// Where the low tones end, Hz.
const DEEP: f64 = 1500.0;

/// Where the high ones begin to be louder, Hz.
const BRIGHT: f64 = 4000.0;

/// What a tone at `w` (rad/s) gets of a blow that is `loud` to the highest.
pub(super) fn bright(w: f64, loud: f64) -> f64 {
    let up = (w / (std::f64::consts::TAU * BRIGHT)).powi(2);
    1.0 + (loud - 1.0) * up / (1.0 + up)
}

/// How much of a tone at `w` (rad/s) is a low one.
pub(super) fn deep(w: f64) -> f64 {
    1.0 / (1.0 + (w / (std::f64::consts::TAU * DEEP)).powi(4))
}

#[derive(Clone, Copy, Default)]
struct Link {
    /// Over the metal where it lies, and how fast it goes up (m, m/s).
    height: f32,
    speed: f32,
}

/// The links as they dance.
pub(super) struct Links {
    links: [[Link; LINKS]; RESTS],
    /// Their blows from the next sample on.
    blows: [[f32; CHUNK + LONGEST]; RESTS],
    /// How a blow goes, adding up to one.
    shape: [f32; LONGEST],
    long: usize,
    /// What a blow of 1 puts into the low tones at each place.
    pub gives: [f32; RESTS],
    /// What they have to spend on those, J.
    purse: f32,
    /// How high they are seen to be thrown.
    seen: [f32; RESTS],
}

impl Links {
    pub fn new() -> Links {
        Links {
            links: [[Link::default(); LINKS]; RESTS],
            blows: [[0.0; CHUNK + LONGEST]; RESTS],
            shape: [0.0; LONGEST],
            long: 0,
            gives: [0.0; RESTS],
            purse: 0.0,
            seen: [0.0; RESTS],
        }
    }

    /// They lie still.
    pub fn rest(&mut self) {
        *self = Links { shape: self.shape, long: self.long, gives: self.gives, ..Links::new() };
    }

    pub fn set(&mut self, c: &Chain, dt: f64) {
        let seconds = 0.000_04 * 8f64.powf(f64::from(c.links.clamp(0.0, 1.0)));
        self.long = ((seconds / dt).round() as usize).clamp(2, LONGEST);
        self.shape = [0.0; LONGEST];
        for (i, s) in self.shape.iter_mut().enumerate().take(self.long) {
            *s = (1.0 - (std::f32::consts::TAU * (i as f32 + 0.5) / self.long as f32).cos()) / self.long as f32;
        }
    }

    /// How high each place's links are thrown, metres, falling off as they are seen.
    pub fn seen(&self) -> [f32; RESTS] {
        self.seen
    }

    /// The blows of the next `n` samples.
    pub fn blows(&mut self, n: usize) -> [[f32; CHUNK]; RESTS] {
        std::array::from_fn(|r| {
            let b = &mut self.blows[r];
            let out = std::array::from_fn(|i| if i < n { b[i] } else { 0.0 });
            b.copy_within(n.., 0);
            b[CHUNK + LONGEST - n..].fill(0.0);
            out
        })
    }

    /// The share the chain leaves of everything that sounds after `seconds`, where `energy` is in the low tones: what
    /// it takes of that is the links' to spend.
    pub fn take(&mut self, c: &Chain, energy: f32, seconds: f32) -> f32 {
        let left = (-0.5 * c.takes() * seconds).exp();
        // (What is not spent soon is lost.)
        let (keeps, taken) = ((-seconds / SPENT).exp(), energy.max(0.0) * (1.0 - left * left));
        self.purse = self.purse * keeps + BACK * taken;
        left
    }

    /// What the `blows` of the last `n` samples gave the low tones is paid for: their work on the metal, which moved
    /// as `metal` says with them.
    pub fn spent(&mut self, n: usize, blows: &[[f32; CHUNK]; RESTS], metal: &[[f32; CHUNK]; RESTS]) {
        for ((blows, metal), gives) in blows.iter().zip(metal).zip(&self.gives) {
            // (Half its own doing: it moved less before the blow.)
            self.purse -= blows.iter().zip(metal).take(n).map(|(b, v)| b * (v - gives * b)).sum::<f32>();
        }
    }

    /// `n` samples on, the metal at each place moving as `metal` says (m/s): what lands, lands on it in the next
    /// chunk.
    pub fn go(&mut self, c: &Chain, n: usize, metal: &[[f32; CHUNK]; RESTS], dt: f32) {
        let loose = c.loose.clamp(0.0, 1.0);
        let falls = FALLS * 16f32.powf(0.5 - loose) * dt;
        let much = c.link();
        for (r, links) in self.links.iter_mut().enumerate() {
            let mut high = 0.0f32;
            for (k, link) in links.iter_mut().enumerate() {
                // (No two are alike, or they would all land at once.)
                let odd = (k * RESTS + r) as f32 * 0.618_034 % 1.0;
                let back = (0.15 + 0.45 * loose) * (0.7 + 0.6 * odd);
                let (falls, much) = (falls * (0.75 + 0.5 * odd), much * (1.4 - 0.8 * odd));
                for (i, v) in metal[r].iter().enumerate().take(n) {
                    link.speed -= falls;
                    link.height = (link.height + (link.speed - v) * dt).min(HIGHEST);
                    if link.height > 0.0 {
                        continue;
                    }
                    link.height = 0.0;
                    let meets = v - link.speed;
                    if meets < LIES {
                        link.speed = *v;
                        continue;
                    }
                    link.speed = v + back * meets;
                    let mut blow = much * (1.0 + back) * meets;
                    let (costs, most) = (self.gives[r] * blow * blow, AT_ONCE * self.purse.max(0.0));
                    if costs > most {
                        blow *= (most / costs).sqrt();
                    }
                    for (b, s) in self.blows[r][i..].iter_mut().zip(&self.shape[..self.long]) {
                        *b -= blow * s;
                    }
                }
                high = high.max(link.height);
            }
            self.seen[r] = high.max(self.seen[r] * (-(n as f32) * dt / 0.08).exp());
            if self.seen[r] < 1e-7 {
                self.seen[r] = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::hand;

    /// The left of tg-plate struck once by hand as `with` has it, a block of 480 at a time, `each` setting more
    /// before each.
    fn struck(with: &[(&str, f32)], seconds: f32, each: impl Fn(usize) -> Vec<(&'static str, f32)>) -> Vec<f32> {
        let mut p = crate::create("tg-plate").unwrap();
        let first = [("mix", 100.0), ("damping", 0.0), ("body", 1.0), ("exciter1_material", 1.0), ("exciter1_x", 0.8)];
        assert!(first.iter().chain(with).all(|(id, v)| p.set_param(id, *v)));
        p.prepare(48_000.0, 480, 2);
        let mut all = Vec::new();
        for b in 0..(seconds * 100.0) as usize {
            assert!(each(b).iter().all(|(id, v)| p.set_param(id, *v)));
            if b == 2 {
                for (cc, v) in [(hand::WITH, 1), (hand::HARD, 110), (hand::KNOCK, 1)] {
                    p.midi(0, [0xB0, cc, v]);
                }
            }
            let mut io = vec![vec![0.0f32; 480]; 2];
            p.process(&mut io, 480);
            all.extend_from_slice(&io[0]);
        }
        all
    }

    fn still(_: usize) -> Vec<(&'static str, f32)> {
        Vec::new()
    }

    fn loud(x: &[f32], from: f32) -> f32 {
        let x = &x[(from * 48_000.0) as usize..][..9_600];
        (x.iter().map(|v| v * v).sum::<f32>() / 9_600.0).sqrt()
    }

    /// What is high in it: how it bends.
    fn high(x: &[f32]) -> Vec<f32> {
        x.windows(3).map(|w| w[2] - 2.0 * w[1] + w[0]).collect()
    }

    /// The high tones go on for as long as the low ones move it, where they are long gone without it; the sheet
    /// has no chain.
    #[test]
    fn it_sizzles_on_a_cymbal_only() {
        let (without, with) = (struck(&[], 1.5, still), struck(&[("chain", 1.0)], 1.5, still));
        assert!(loud(&high(&with), 1.0) > 10.0 * loud(&high(&without), 1.0));
        assert!(loud(&with, 0.1) < 2.0 * loud(&without, 0.1));
        let sheet = |on| struck(&[("body", 0.0), ("chain", on)], 0.3, still);
        assert!(sheet(0.0) == sheet(1.0));
    }

    /// However it is hung, it never keeps the cymbal going, and it is silent in the end.
    #[test]
    fn it_always_dies_away() {
        for (weight, loose, links) in [(0.0, 1.0, 0.0), (1.0, 0.0, 0.0), (1.0, 1.0, 1.0), (0.5, 0.0, 0.3)] {
            let hung = [("chain", 1.0), ("chain_weight", weight), ("chain_loose", loose), ("chain_links", links), ("size", 120.0)];
            let x = struck(&hung, 5.0, still);
            let over = [0.2, 1.5, 3.0, 4.5].map(|at| loud(&x, at));
            assert!(over.windows(2).all(|w| w[1] < 0.5 * w[0]), "{weight} {loose} {links}: {over:?}");
        }
        let x = struck(&[("chain", 1.0), ("size", 15.0), ("damping", 0.5)], 6.0, still);
        assert!(x[x.len() - 4800..].iter().all(|v| *v == 0.0));
    }

    /// Hung, moved and taken off while it sounds, it makes no jump.
    #[test]
    fn it_is_moved_without_a_click() {
        let most = |x: &[f32]| high(&x[14_400..]).iter().fold(0.0f32, |a, v| a.max(v.abs()));
        let hung = [("chain", 1.0), ("chain_weight", 1.0)];
        let moved = struck(&hung, 1.2, |b| vec![("chain_turn", 3.0 * b as f32 - 180.0), ("chain_length", 0.3 + 0.008 * b as f32)]);
        assert!(most(&moved) < 3.0 * most(&struck(&hung, 1.2, still)));
        let switched = struck(&hung, 1.2, |b| vec![("chain", ((b / 10) % 2) as f32)]);
        assert!(most(&switched) < 3.0 * most(&struck(&hung, 1.2, still)));
    }

    /// It lies on what notes tune as well.
    #[test]
    fn it_sizzles_to_tuned_notes() {
        let played = |on| {
            let mut p = crate::create("tg-plate").unwrap();
            assert!([("mix", 100.0), ("body", 1.0), ("pitch", 1.0), ("chain", on)].iter().all(|(id, v)| p.set_param(id, *v)));
            p.prepare(48_000.0, 512, 2);
            p.note_on(0, 60, 110);
            let mut io = vec![vec![0.0f32; 48_000]; 2];
            p.process(&mut io, 48_000);
            loud(&high(&io[0]), 0.5)
        };
        assert!(played(1.0) > 3.0 * played(0.0));
    }
}
