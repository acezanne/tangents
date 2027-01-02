//! The free modes: those no joint holds, which only ring. Each is one complex number turned and
//! shrunk a little every sample (exactly the damped oscillation, at any frequency): its real part
//! is the mode's speed, its imaginary part its place times its frequency.
//!
//! They are kept in groups of [`LANES`], a group's numbers side by side, and stepped a group at a
//! time over a whole chunk of samples, so the compiler can do a group's lanes at once: more
//! than a thousand modes cost a few percent of one core. `f32` is enough here: a turn does not
//! depend on the mode's own size, and nothing pushes one mode against another.
//!
//! **On the move.** A mode keeps its lane while the body changes ([`super::bodies::Mode::seat`]),
//! and everything about a lane (its turn, how much shakes it, how much of it is heard) goes over to
//! its new value within [`FADE`] samples. A step in any of them is a click: a mode far above what
//! shakes it leans along with the push, and rings at its own pitch when that lean jumps. Only the
//! strikes' weights are new at once: a strike is where it is now, and shorter than the fade.

use super::mics::{EARS, MICS, WEIGHED};
use super::{PICKUPS, RESTS, Sense};
use std::ops::Range;

pub const LANES: usize = 16;
/// The most samples stepped at once.
pub const CHUNK: usize = 32;
/// What can push the modes: the transducer, the two exciters, the hand.
pub const SOURCES: usize = 4;
/// The transducer's number: the source that never stops, so its weights fade.
pub const SHAKEN: usize = 0;
/// The samples over which a change of the modes is gone over to.
pub const FADE: usize = 96;
/// A group quieter than this is still.
const STILL: f32 = 1.0e-8;

/// Who may hear the modes: the pickups, then the microphones and the room ([`super::mics`]), which cost nothing
/// until they are asked ([`Bank::run_heard`]).
const HEARS: usize = PICKUPS + WEIGHED;
/// And the places a chain rests at ([`Bank::run_hung`]).
const ALL: usize = HEARS + RESTS;

type Lanes = [f32; LANES];
const NOUGHT: Lanes = [0.0; LANES];

/// What a group's lanes are: a sample's turn and shrink, who pushes them and who hears them.
#[derive(Clone, Copy)]
struct Weights {
    cos: Lanes,
    sin: Lanes,
    push: [Lanes; SOURCES],
    hear: [Lanes; ALL],
    /// What the blows of a chain's links give them, at each place it rests at.
    blow: [Lanes; RESTS],
}

const NONE: Weights = Weights { cos: NOUGHT, sin: NOUGHT, push: [NOUGHT; SOURCES], hear: [NOUGHT; ALL], blow: [NOUGHT; RESTS] };

#[derive(Clone, Copy)]
struct Group {
    re: Lanes,
    im: Lanes,
    now: Weights,
    to: Weights,
    /// The lanes with a mode, and those whose mode is gone but still fading.
    taken: [bool; LANES],
    going: [bool; LANES],
    sounding: bool,
    /// How much of a low tone each is, to a chain.
    deep: Lanes,
}

const EMPTY: Group =
    Group { re: NOUGHT, im: NOUGHT, now: NONE, to: NONE, taken: [false; LANES], going: [false; LANES], sounding: false, deep: NOUGHT };

impl Group {
    fn used(&self) -> bool {
        self.taken.iter().chain(&self.going).any(|t| *t)
    }

    /// All the way over: what has faded out is gone.
    fn arrive(&mut self) {
        for l in 0..LANES {
            if std::mem::take(&mut self.going[l]) {
                (self.re[l], self.im[l], self.to.cos[l], self.to.sin[l]) = (0.0, 0.0, 0.0, 0.0);
            }
        }
        self.now = self.to;
    }
}

pub struct Bank {
    groups: Vec<Group>,
    n: usize,
    /// Samples until everything is over at its new value.
    left: usize,
    /// Which pickups read the modes' places (or accelerations), not their speeds.
    turned: [bool; PICKUPS],
}

/// A chunk of what the sources push with, and which of them push at all.
pub struct Pushes<'a> {
    pub signal: &'a [[f32; CHUNK]; SOURCES],
    pub on: [bool; SOURCES],
    /// The blows of a chain's links, if any land.
    pub blows: Option<&'a [[f32; CHUNK]; RESTS]>,
}

impl Bank {
    /// Room for `most` lanes.
    pub fn new(most: usize) -> Bank {
        Bank { groups: vec![EMPTY; most.div_ceil(LANES)], n: 0, left: 0, turned: [false; PICKUPS] }
    }

    /// The modes there are.
    pub fn len(&self) -> usize {
        self.n
    }

    pub fn clear(&mut self) {
        for g in &mut self.groups {
            (g.re, g.im, g.sounding) = (NOUGHT, NOUGHT, false);
        }
    }

    /// Whatever is being gone over to is there now.
    pub fn arrive(&mut self) {
        if std::mem::take(&mut self.left) > 0 {
            self.groups.iter_mut().for_each(Group::arrive);
        }
    }

    /// Starts a new list of modes: a lane that is not taken again fades out, one that is goes on.
    pub fn begin(&mut self) {
        self.n = 0;
        for g in &mut self.groups {
            for l in 0..LANES {
                g.going[l] |= std::mem::take(&mut g.taken[l]);
            }
            (g.to.push, g.to.hear) = ([NOUGHT; SOURCES], [NOUGHT; ALL]);
            (g.to.blow, g.now.blow) = ([NOUGHT; RESTS], [NOUGHT; RESTS]);
        }
    }

    /// The mode in `lane`: its turn and shrink a sample (`omega · dt`, `loss · dt / 2`).
    pub fn add(&mut self, lane: usize, turn: f64, shrink: f64) {
        let Some(g) = self.groups.get_mut(lane / LANES) else { return };
        let (l, r) = (lane % LANES, (-shrink).exp());
        (g.to.cos[l], g.to.sin[l]) = ((r * turn.cos()) as f32, (r * turn.sin()) as f32);
        if !std::mem::take(&mut g.going[l]) {
            // (New: at rest, and heard little by little.)
            (g.re[l], g.im[l], g.now.cos[l], g.now.sin[l]) = (0.0, 0.0, g.to.cos[l], g.to.sin[l]);
            g.now.push.iter_mut().chain(&mut g.now.hear).for_each(|w| w[l] = 0.0);
        }
        g.taken[l] = true;
        self.n += 1;
    }

    pub fn push(&mut self, lane: usize, source: usize, by: f32) {
        if let Some(g) = self.groups.get_mut(lane / LANES)
            && source < SOURCES
        {
            g.to.push[source][lane % LANES] = by;
            if source != SHAKEN {
                g.now.push[source][lane % LANES] = by;
            }
        }
    }

    pub fn hear(&mut self, lane: usize, pickup: usize, by: f32) {
        if let Some(h) = self.groups.get_mut(lane / LANES).and_then(|g| g.to.hear.get_mut(pickup)) {
            h[lane % LANES] = by;
        }
    }

    /// The mode in `lane` heard by ear `of` of [`WEIGHED`]: a microphone's first by its place, its second by its
    /// speed; the room by its place.
    pub fn weigh(&mut self, lane: usize, of: usize, by: f32) {
        self.hear(lane, PICKUPS + of, by);
    }

    /// The mode in `lane` where a chain rests for the `rest`th time: how it moves the chain there, and what it gets
    /// of a blow.
    pub fn hang(&mut self, lane: usize, rest: usize, moves: f32, gets: f32) {
        self.hear(lane, HEARS + rest, moves);
        if let Some(g) = self.groups.get_mut(lane / LANES) {
            (g.to.blow[rest][lane % LANES], g.now.blow[rest][lane % LANES]) = (gets, gets);
        }
    }

    /// Over to what has been said since, as [`Bank::go_over`], the pickups as they are.
    pub fn go_on(&mut self) {
        self.left = FADE;
    }

    /// From now on over to what is said next; what the pickups read from then on.
    pub fn go_over(&mut self, senses: [Sense; PICKUPS]) {
        let turned = senses.map(|s| s != Sense::Velocity);
        if turned != self.turned {
            // (A pickup that reads something else now has nothing to fade from.)
            self.groups.iter_mut().for_each(|g| g.now.hear[..PICKUPS].fill(NOUGHT));
        }
        self.turned = turned;
        self.left = FADE;
    }

    /// The mode in `lane` pulled aside: `place` is how far, times its frequency.
    pub fn pull(&mut self, lane: usize, place: f32) {
        if let Some(g) = self.groups.get_mut(lane / LANES) {
            g.im[lane % LANES] += place;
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
        self.groups.iter().any(|g| g.sounding)
    }

    /// The mode in `lane` is so much of a low tone to a chain.
    pub fn deep(&mut self, lane: usize, much: f32) {
        if let Some(g) = self.groups.get_mut(lane / LANES) {
            g.deep[lane % LANES] = much;
        }
    }

    /// Half the sum of the low tones' squares.
    pub fn lows(&self) -> f32 {
        let low = |g: &Group| (0..LANES).map(|l| g.deep[l] * (g.re[l] * g.re[l] + g.im[l] * g.im[l])).sum::<f32>();
        0.5 * self.groups.iter().filter(|g| g.sounding).map(low).sum::<f32>()
    }

    /// Half the sum of the modes' squares.
    #[cfg(test)]
    pub fn energy(&self) -> f64 {
        self.groups.iter().flat_map(|g| g.re.iter().chain(&g.im)).map(|v| 0.5 * f64::from(*v) * f64::from(*v)).sum()
    }

    /// Steps `n` samples (at most [`CHUNK`]); what each pickup hears is added to `out`.
    pub fn run(&mut self, n: usize, pushes: &Pushes, out: &mut [[f32; CHUNK]; PICKUPS]) {
        add_up(&self.all::<PICKUPS>(n, pushes), out, n);
    }

    /// As [`Bank::run`]; what each microphone and the room hear is added to `ears`.
    pub fn run_heard(&mut self, n: usize, pushes: &Pushes, out: &mut [[f32; CHUNK]; PICKUPS], ears: &mut [[f32; CHUNK]; EARS]) {
        let heard = self.all::<HEARS>(n, pushes);
        add_up(&heard, out, n);
        Self::in_air(&heard[PICKUPS..], ears, n);
    }

    fn in_air(heard: &[[Lanes; CHUNK]], ears: &mut [[f32; CHUNK]; EARS], n: usize) {
        for (ear, by) in ears.iter_mut().zip(heard.chunks(2)) {
            by.iter().for_each(|by| add_up(std::slice::from_ref(by), std::slice::from_mut(ear), n));
        }
    }

    /// As [`Bank::run_heard`], with a chain on it: how the places it rests at move is added to `rests`.
    pub fn run_hung(
        &mut self,
        n: usize,
        pushes: &Pushes,
        out: &mut [[f32; CHUNK]; PICKUPS],
        ears: &mut [[f32; CHUNK]; EARS],
        rests: &mut [[f32; CHUNK]; RESTS],
    ) {
        let heard = self.all::<ALL>(n, pushes);
        add_up(&heard, out, n);
        Self::in_air(&heard[PICKUPS..HEARS], ears, n);
        add_up(&heard[HEARS..], rests, n);
    }

    fn all<const H: usize>(&mut self, n: usize, pushes: &Pushes) -> [[Lanes; CHUNK]; H] {
        let n = n.min(CHUNK);
        let pushed = pushes.on.iter().any(|p| *p) || pushes.blows.is_some();
        // (A chain feels how fast they go.)
        let mut turned: [bool; H] = std::array::from_fn(|h| h < HEARS);
        turned[..PICKUPS].copy_from_slice(&self.turned);
        for m in 0..MICS {
            turned.iter_mut().skip(PICKUPS + 2 * m + 1).take(1).for_each(|t| *t = false);
        }
        let mut heard = [[NOUGHT; CHUNK]; H];
        let (left, over) = (self.left, self.left.min(n));
        self.left -= over;
        for g in &mut self.groups {
            if !pushed && !g.sounding {
                // (Nothing in it to click.)
                if left > 0 {
                    g.arrive();
                }
                continue;
            }
            if !g.used() {
                continue;
            }
            if over > 0 {
                Self::step_over(g, 0..over, 1.0 / left as f32, pushes, turned, &mut heard);
                if over == left {
                    g.arrive();
                }
            }
            if over < n {
                Self::step(g, over..n, pushes, turned, &mut heard);
            }
            let loud = g.re.iter().chain(&g.im).fold(0.0f32, |a, v| a.max(v.abs()));
            g.sounding = loud > STILL;
            if !g.sounding {
                (g.re, g.im) = (NOUGHT, NOUGHT);
            }
        }
        heard
    }

    /// Steps the samples `of` a chunk. (Never inlined: within [`Bank::run`] the compiler does its lanes one
    /// by one, at three times the cost.)
    #[inline(never)]
    fn step<const H: usize>(g: &mut Group, of: Range<usize>, pushes: &Pushes, turned: [bool; H], heard: &mut [[Lanes; CHUNK]; H]) {
        let (mut re, mut im, now) = (g.re, g.im, &g.now);
        for i in of {
            now.sample(&mut re, &mut im, i, pushes, turned, heard);
        }
        (g.re, g.im) = (re, im);
    }

    /// As [`Bank::step`], `by` of the way over each sample.
    #[inline(never)]
    fn step_over<const H: usize>(g: &mut Group, of: Range<usize>, by: f32, pushes: &Pushes, turned: [bool; H], heard: &mut [[Lanes; CHUNK]; H]) {
        let (mut re, mut im) = (g.re, g.im);
        let more = |to: &Lanes, now: &Lanes| -> Lanes { std::array::from_fn(|l| (to[l] - now[l]) * by) };
        let (cos, sin) = (more(&g.to.cos, &g.now.cos), more(&g.to.sin, &g.now.sin));
        let shaken = more(&g.to.push[SHAKEN], &g.now.push[SHAKEN]);
        let hear: [Lanes; H] = std::array::from_fn(|p| more(&g.to.hear[p], &g.now.hear[p]));
        let now = &mut g.now;
        for i in of {
            add(&mut now.cos, &cos);
            add(&mut now.sin, &sin);
            add(&mut now.push[SHAKEN], &shaken);
            now.hear.iter_mut().zip(&hear).for_each(|(now, more)| add(now, more));
            now.sample(&mut re, &mut im, i, pushes, turned, heard);
        }
        (g.re, g.im) = (re, im);
    }
}

/// What each of `heard` has in its lanes, added to `out`.
fn add_up(heard: &[[Lanes; CHUNK]], out: &mut [[f32; CHUNK]], n: usize) {
    for (out, heard) in out.iter_mut().zip(heard) {
        for (out, heard) in out.iter_mut().zip(heard).take(n) {
            *out += heard.iter().sum::<f32>();
        }
    }
}

#[inline(always)]
fn add(now: &mut Lanes, more: &Lanes) {
    for l in 0..LANES {
        now[l] += more[l];
    }
}

impl Weights {
    /// Sample `i` of a chunk.
    #[inline(always)]
    fn sample<const H: usize>(&self, re: &mut Lanes, im: &mut Lanes, i: usize, pushes: &Pushes, turned: [bool; H], heard: &mut [[Lanes; CHUNK]; H]) {
        let mut push = NOUGHT;
        for (s, on) in pushes.on.iter().enumerate() {
            if *on {
                let by = pushes.signal[s][i];
                for l in 0..LANES {
                    push[l] += by * self.push[s][l];
                }
            }
        }
        if let Some(blows) = pushes.blows {
            for (signal, by) in blows.iter().zip(&self.blow).filter(|(signal, _)| signal[i] != 0.0) {
                for l in 0..LANES {
                    push[l] += signal[i] * by[l];
                }
            }
        }
        // (One loop for each, from copies: a group's lanes are then done at once.)
        let (r, m) = (*re, *im);
        for l in 0..LANES {
            re[l] = r[l] * self.cos[l] - m[l] * self.sin[l] + push[l];
        }
        for l in 0..LANES {
            im[l] = r[l] * self.sin[l] + m[l] * self.cos[l];
        }
        for (p, heard) in heard.iter_mut().enumerate() {
            let (heard, by) = (&mut heard[i], &self.hear[p]);
            let read = if turned[p] { &*im } else { &*re };
            for l in 0..LANES {
                heard[l] += by[l] * read[l];
            }
        }
    }
}
