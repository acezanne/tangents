//! The free modes: those no joint holds, which only ring. Each is one complex number turned and
//! shrunk a little every sample (exactly the damped oscillation, at any frequency): its real part
//! is the mode's speed, its imaginary part its place times its frequency.
//!
//! They are kept in groups of [`LANES`], a group's numbers side by side, and stepped a group at a
//! time over a whole chunk of samples, so the compiler can do a group's lanes at once: more
//! than a thousand modes cost a few percent of one core. `f32` is enough here: a turn does not
//! depend on the mode's own size, and nothing pushes one mode against another.

use super::{PICKUPS, Sense};

pub const LANES: usize = 16;
/// The most samples stepped at once.
pub const CHUNK: usize = 32;
/// What can push the modes: the transducer, the two exciters, the hand.
pub const SOURCES: usize = 4;
/// A group quieter than this is still.
const STILL: f32 = 1.0e-8;

#[derive(Clone, Copy)]
struct Group {
    re: [f32; LANES],
    im: [f32; LANES],
    cos: [f32; LANES],
    sin: [f32; LANES],
    push: [[f32; LANES]; SOURCES],
    hear: [[f32; LANES]; PICKUPS],
    was: [[f32; LANES]; PICKUPS],
    sounding: bool,
}

const EMPTY: Group = Group {
    re: [0.0; LANES],
    im: [0.0; LANES],
    cos: [0.0; LANES],
    sin: [0.0; LANES],
    push: [[0.0; LANES]; SOURCES],
    hear: [[0.0; LANES]; PICKUPS],
    was: [[0.0; LANES]; PICKUPS],
    sounding: false,
};

pub struct Bank {
    groups: Vec<Group>,
    n: usize,
    /// Which pickups read the modes' places (or accelerations), not their speeds.
    turned: [bool; PICKUPS],
}

/// A chunk of what the sources push with, and which of them push at all.
pub struct Pushes<'a> {
    pub signal: &'a [[f32; CHUNK]; SOURCES],
    pub on: [bool; SOURCES],
}

impl Bank {
    pub fn new(most: usize) -> Bank {
        Bank { groups: vec![EMPTY; most.div_ceil(LANES)], n: 0, turned: [false; PICKUPS] }
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn clear(&mut self) {
        for g in &mut self.groups {
            g.re = [0.0; LANES];
            g.im = [0.0; LANES];
            g.sounding = false;
        }
    }

    /// Starts a new list of modes (what sounds goes on in those that stay).
    pub fn begin(&mut self) {
        self.n = 0;
    }

    /// The next mode: its turn and shrink a sample (`omega · dt`, `loss · dt / 2`). Its place in
    /// the bank; none when it is full.
    pub fn add(&mut self, turn: f64, shrink: f64) -> Option<usize> {
        let at = self.n;
        let g = self.groups.get_mut(at / LANES)?;
        let (l, r) = (at % LANES, (-shrink).exp());
        g.cos[l] = (r * turn.cos()) as f32;
        g.sin[l] = (r * turn.sin()) as f32;
        self.n += 1;
        Some(at)
    }

    /// Ends the list: the places after it are empty and still.
    pub fn end(&mut self) {
        let n = self.n;
        for (k, g) in self.groups.iter_mut().enumerate() {
            for l in 0..LANES {
                if k * LANES + l >= n {
                    (g.re[l], g.im[l], g.cos[l], g.sin[l]) = (0.0, 0.0, 0.0, 0.0);
                    g.push.iter_mut().for_each(|p| p[l] = 0.0);
                    g.hear.iter_mut().for_each(|p| p[l] = 0.0);
                    g.was.iter_mut().for_each(|p| p[l] = 0.0);
                }
            }
        }
    }

    pub fn push(&mut self, mode: usize, source: usize, by: f32) {
        if let Some(p) = self.groups.get_mut(mode / LANES).and_then(|g| g.push.get_mut(source)) {
            p[mode % LANES] = by;
        }
    }

    pub fn hear(&mut self, mode: usize, pickup: usize, by: f32) {
        if let Some(h) = self.groups.get_mut(mode / LANES).and_then(|g| g.hear.get_mut(pickup)) {
            h[mode % LANES] = by;
        }
    }

    /// What the pickups heard until now is faded from (before new `hear`s).
    pub fn remember(&mut self, senses: [Sense; PICKUPS]) {
        let turned = senses.map(|s| s != Sense::Velocity);
        let same = turned == self.turned;
        for g in &mut self.groups {
            // (A pickup that reads something else now has nothing to fade from.)
            g.was = if same { g.hear } else { [[0.0; LANES]; PICKUPS] };
        }
        self.turned = turned;
    }

    /// Mode `mode` pulled aside: `place` is how far, times its frequency.
    pub fn pull(&mut self, mode: usize, place: f32) {
        if let Some(g) = self.groups.get_mut(mode / LANES) {
            g.im[mode % LANES] += place;
            g.sounding = true;
        }
    }

    /// Every mode of the range shrunk by `by` (a hand on the body).
    pub fn hush(&mut self, by: f32) {
        for g in &mut self.groups {
            g.re.iter_mut().chain(&mut g.im).for_each(|v| *v *= by);
        }
    }

    pub fn sounding(&self) -> bool {
        self.used().iter().any(|g| g.sounding)
    }

    fn used(&self) -> &[Group] {
        self.groups.get(..self.n.div_ceil(LANES)).unwrap_or(&[])
    }

    /// Half the sum of the modes' squares.
    #[cfg(test)]
    pub fn energy(&self) -> f64 {
        self.used().iter().flat_map(|g| g.re.iter().chain(&g.im)).map(|v| 0.5 * f64::from(*v) * f64::from(*v)).sum()
    }

    /// Steps `n` samples (at most [`CHUNK`]); what each pickup hears is added to `out`. `fade`:
    /// the share of the new places' hearing at the chunk's start and how much more each sample
    /// (the rest is what was heard before).
    pub fn run(&mut self, n: usize, pushes: &Pushes, out: &mut [[f32; CHUNK]; PICKUPS], fade: Option<(f32, f32)>) {
        let n = n.min(CHUNK);
        let pushed = pushes.on.iter().any(|p| *p);
        let used = self.n.div_ceil(LANES);
        let mut heard = [[[0.0f32; LANES]; CHUNK]; PICKUPS];
        let mut before = [[[0.0f32; LANES]; CHUNK]; PICKUPS];
        for g in self.groups.iter_mut().take(used) {
            if !pushed && !g.sounding {
                continue;
            }
            Self::step(g, n, pushes, self.turned, &mut heard, fade.is_some().then_some(&mut before));
        }
        for (p, out) in out.iter_mut().enumerate() {
            for (i, out) in out.iter_mut().enumerate().take(n) {
                let sum = |h: &[f32; LANES]| h.iter().sum::<f32>();
                let new = sum(&heard[p][i]);
                *out += match fade {
                    Some((from, by)) => {
                        let t = (from + by * i as f32).min(1.0);
                        t * new + (1.0 - t) * sum(&before[p][i])
                    }
                    None => new,
                };
            }
        }
    }

    #[inline]
    fn step(
        g: &mut Group,
        n: usize,
        pushes: &Pushes,
        turned: [bool; PICKUPS],
        heard: &mut [[[f32; LANES]; CHUNK]; PICKUPS],
        mut before: Option<&mut [[[f32; LANES]; CHUNK]; PICKUPS]>,
    ) {
        let (mut re, mut im) = (g.re, g.im);
        for i in 0..n {
            let mut push = [0.0f32; LANES];
            for (s, on) in pushes.on.iter().enumerate() {
                if *on {
                    let by = pushes.signal[s][i];
                    for l in 0..LANES {
                        push[l] += by * g.push[s][l];
                    }
                }
            }
            for l in 0..LANES {
                let (r, m) = (re[l], im[l]);
                re[l] = r * g.cos[l] - m * g.sin[l] + push[l];
                im[l] = r * g.sin[l] + m * g.cos[l];
            }
            for p in 0..PICKUPS {
                let read = if turned[p] { &im } else { &re };
                for l in 0..LANES {
                    heard[p][i][l] += g.hear[p][l] * read[l];
                }
                if let Some(before) = &mut before {
                    for l in 0..LANES {
                        before[p][i][l] += g.was[p][l] * read[l];
                    }
                }
            }
        }
        let loud = re.iter().chain(&im).fold(0.0f32, |a, v| a.max(v.abs()));
        g.sounding = loud > STILL;
        (g.re, g.im) = if g.sounding { (re, im) } else { ([0.0; LANES], [0.0; LANES]) };
    }
}
