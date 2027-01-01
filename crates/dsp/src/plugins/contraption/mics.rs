//! A pair of microphones in the air about a body, and what each of its modes sounds like there.
//!
//! **Where they are.** Both sit on a bar, `apart` from each other, its middle `far` from the body's: round it by
//! `turn`, up by `up` (degrees; straight over it at 90). At rest the bar looks at the body's middle from wherever
//! it is; `yaw`, `pitch` and `roll` turn it from there, and each microphone has its own angle on it. Metres; x is
//! along the body, y up, z towards who sits before it (a body's own y runs away from them).
//!
//! **What they hear.** A body is a few thousand little patches, each of which pushes the air as far as its mode
//! moves it: the sum of them all at a microphone, each as late and as soft as its way is long, is how that mode
//! sounds there ([`Ears`]). So close up it is the near part of the body that is heard, with all its waves; far off
//! most of what neighbouring crests push they take back from each other. The air is pushed up on one side as it is
//! drawn down on the other, so there is little to hear from the edge on. The sum has a size and a
//! phase, and no more is needed: a mode only rings. It is worked out a few modes at a time while sound is made
//! ([`Ears::go_on`]).

use super::bodies::{ALONG, Mode, side};
use super::cymbal::{SHAPES, TABLE};
use super::formed::Solver;
use super::{DETAIL_MAX, Kind};
use std::f32::consts::{PI, TAU};
use std::sync::LazyLock;

/// How many there are.
pub const MICS: usize = 2;
/// Metres a second.
pub const SOUND: f32 = 343.0;
/// What a [`super::Machine`] hears besides its pickups: each microphone, and what the room gets.
pub const EARS: usize = MICS + 1;
/// The same as the modes are weighed for it: a microphone by where they are and by how fast they are.
pub const WEIGHED: usize = 2 * MICS + 1;

/// How near to the body's middle the bar's may come, and how far from it, metres.
pub const NEAREST: f32 = 0.05;
pub const FARTHEST: f32 = 20.0;
/// The same of the two from each other.
pub const APART: [f32; 2] = [0.02, 3.0];
/// The room's longest side, metres.
pub const ROOMS: [f32; 2] = [2.0, 40.0];

type V3 = [f32; 3];

/// Two microphones on a bar, and the room they are in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mics {
    pub on: bool,
    /// 0 the pickups … 1 the microphones.
    pub mix: f32,
    /// Where the bar's middle is (degrees, degrees, metres).
    pub turn: f32,
    pub up: f32,
    pub far: f32,
    /// How it is turned from looking at the body (degrees): sideways, up, and about its way of looking.
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub apart: f32,
    /// Each one's angle on the bar (degrees, 0 straight ahead, over 0 to the right).
    pub angles: [f32; MICS],
    /// 0 hears all round, a half is a cardioid, 1 a figure of eight.
    pub pattern: f32,
    /// dB.
    pub level: f32,
    pub room: f32,
    /// 0: no room at all … 1 bare walls.
    pub reflections: f32,
    /// 0 soft and dark … 1 hard and bright.
    pub tone: f32,
}

impl Mics {
    /// How they stand before anyone moves them: off.
    pub const USUAL: Mics = Mics {
        on: false,
        mix: 1.0,
        turn: 0.0,
        up: 50.0,
        far: 0.8,
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        apart: 0.17,
        angles: [-55.0, 55.0],
        pattern: 0.5,
        level: 0.0,
        room: 6.0,
        reflections: 0.35,
        tone: 0.6,
    };

    /// The bar's middle.
    pub fn hub(&self) -> V3 {
        let (s, c) = self.turn.to_radians().sin_cos();
        let (up, flat) = self.up.to_radians().sin_cos();
        [self.far * flat * s, self.far * up, self.far * flat * c]
    }

    /// Which ways are right, up and ahead for the bar.
    pub fn axes(&self) -> [V3; 3] {
        let (s, c) = self.turn.to_radians().sin_cos();
        let (up, flat) = self.up.to_radians().sin_cos();
        let axes = [[c, 0.0, -s], [-up * s, flat, -up * c], [-flat * s, -up, -flat * c]];
        let [r, u, f] = axes;
        // (Sideways about its own up, then up about its own right, then over.)
        let (r, f) = turned(r, f, self.yaw);
        let (u, f) = turned(u, f, self.pitch);
        let (r, u) = turned(r, u, -self.roll);
        [r, u, f]
    }

    /// Where microphone `i` is, and which way it looks.
    pub fn mic(&self, i: usize) -> (V3, V3) {
        let ([r, _, f], hub) = (self.axes(), self.hub());
        let at = if i == 0 { -0.5 } else { 0.5 } * self.apart;
        let (sin, cos) = self.angles[i.min(MICS - 1)].to_radians().sin_cos();
        (std::array::from_fn(|k| hub[k] + at * r[k]), std::array::from_fn(|k| cos * f[k] + sin * r[k]))
    }

    /// What a microphone makes of a sound from `cos` off the way it looks.
    pub fn hears(&self, cos: f32) -> f32 {
        1.0 - self.pattern + self.pattern * cos
    }

    /// The room's two far corners, the body (`half` its sizes) at 0: as large as it is said to be, larger where the
    /// microphones would stand outside.
    pub fn walls(&self, half: [f32; 2]) -> [V3; 2] {
        let size = self.room.clamp(ROOMS[0], ROOMS[1]);
        let high = 0.55 * size;
        // (Nothing in its middle: what two walls send back would come at once.)
        let mut lo = [-0.46 * size, -(0.45 * high).min(1.1), -0.43 * 0.78 * size];
        let mut hi = [0.54 * size, high + lo[1], 0.57 * 0.78 * size];
        let mut hold = |at: V3, by: f32| {
            for k in 0..3 {
                lo[k] = lo[k].min(at[k] - by);
                hi[k] = hi[k].max(at[k] + by);
            }
        };
        hold([half[0], 0.0, half[1]], 0.1);
        hold([-half[0], 0.0, -half[1]], 0.1);
        (0..MICS).for_each(|i| hold(self.mic(i).0, 0.2));
        [lo, hi]
    }
}

/// `a` and `b` turned by `degrees`, `b` towards `a`.
fn turned(a: V3, b: V3, degrees: f32) -> (V3, V3) {
    let (s, c) = degrees.to_radians().sin_cos();
    (std::array::from_fn(|k| c * a[k] - s * b[k]), std::array::from_fn(|k| c * b[k] + s * a[k]))
}

pub(super) fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The patches: rows of them, a sheet's as many each way, a cymbal's rings of one area each.
const SIDE: usize = 48;
const RINGS: usize = 24;
const ROUND: usize = 96;
const PATCHES: usize = SIDE * SIDE;
/// How fine a shape the patches can tell: what is finer counts for less and less.
const FINE: f32 = 42.0;
/// The modes that share one wave's length, and how many sums are done at a go.
const TOGETHER: usize = 8;
const AT_A_GO: usize = 64;
/// How much nearer to what is known they sound a step later, and the steps until they are there.
const COMING: f32 = 0.12;
const COMES: u8 = 50;
/// How much of what comes edge on is heard.
const EDGE: f32 = 0.1;
/// Where the room listens from, to know how much of each mode leaves the body: (round, sine of up).
const ABOUT: [[f32; 2]; 4] = [[0.39, 0.25], [0.39, 0.75], [1.18, 0.25], [1.18, 0.75]];

/// The shapes at the patches, worked out once.
struct Cut {
    /// A sheet's along a side.
    sides: Vec<[f32; SIDE]>,
    /// The table's across the rings, and every number of lines round them, first and second.
    across: Vec<[f32; RINGS]>,
    round: Vec<[[f32; ROUND]; 2]>,
}

static CUT: LazyLock<Cut> = LazyLock::new(|| {
    let t = &*TABLE;
    let lines = t.shapes.iter().map(|s| s.lines).max().unwrap_or(0) + 1;
    Cut {
        sides: (0..ALONG).map(|i| std::array::from_fn(|k| side(i, (k as f64 + 0.5) / SIDE as f64) as f32)).collect(),
        across: t.shapes.iter().take(SHAPES).map(|s| std::array::from_fn(|k| t.across(s, ring(k)))).collect(),
        round: (0..lines)
            .map(|n| {
                let at = |a: usize| ((n * (2 * a + 1)) % (2 * ROUND)) as f32 * PI / ROUND as f32;
                [std::array::from_fn(|a| at(a).cos()), std::array::from_fn(|a| at(a).sin())]
            })
            .collect(),
    }
});

/// How far out ring `k` is (0 … 1).
fn ring(k: usize) -> f32 {
    ((k as f32 + 0.5) / RINGS as f32).sqrt()
}

/// Worked out before any sound is made.
pub(super) fn ready() {
    LazyLock::force(&CUT);
}

/// Every patch as one listener has it: how much later than the body's middle, metres, and how loud.
#[derive(Clone)]
struct Seen {
    late: [f32; PATCHES],
    loud: [f32; PATCHES],
}

/// The body as the patches have it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Look {
    kind: Kind,
    half: [f32; 2],
    formed: u32,
}

/// What the microphones and the room hear of each mode (by its seat).
pub struct Ears {
    mics: Mics,
    look: Look,
    seen: Box<[Seen; MICS]>,
    about: Box<[Seen; ABOUT.len()]>,
    wave: Box<[[f32; PATCHES]; 2]>,
    /// At each microphone, in step and a quarter behind.
    heard: Vec<[[f32; 2]; MICS]>,
    /// The size of it all round.
    away: Vec<f32>,
    /// The same and [`Ears::even`] as they sound by now: they come to what is known a little at a time.
    near_now: Vec<[[f32; 2]; MICS]>,
    wide_now: Vec<f32>,
    pub even_now: f32,
    /// Steps until they are there.
    coming: u8,
    /// The modes' numbers, low to high as they ring.
    order: Vec<u16>,
    /// The modes still to do, and which is next.
    near: (usize, usize),
    wide: (usize, usize),
    /// What brings them to the pickups' loudness (0: not known yet).
    pub even: f32,
    /// How loud it is at the microphones against a metre off, all round (power).
    pub close: f32,
}

impl Ears {
    pub fn new(seats: usize) -> Ears {
        let seen = Seen { late: [0.0; PATCHES], loud: [0.0; PATCHES] };
        Ears {
            mics: Mics::USUAL,
            look: Look::default(),
            seen: Box::new(std::array::from_fn(|_| seen.clone())),
            about: Box::new(std::array::from_fn(|_| seen.clone())),
            wave: Box::new([[0.0; PATCHES]; 2]),
            heard: vec![[[0.0; 2]; MICS]; seats],
            away: vec![0.0; seats],
            near_now: vec![[[0.0; 2]; MICS]; seats],
            wide_now: vec![0.0; seats],
            even_now: 0.0,
            coming: 0,
            order: Vec::with_capacity(seats),
            near: (0, 0),
            wide: (0, 0),
            even: 0.0,
            close: 0.0,
        }
    }

    pub fn on(&self) -> bool {
        self.mics.on
    }

    /// Where they are from now on.
    pub fn set(&mut self, mics: Mics) {
        let was = std::mem::replace(&mut self.mics, mics);
        // (How loud they are and what the room is like is no matter of theirs.)
        let held = |m: &Mics| ((m.on, m.turn, m.up, m.far), (m.yaw, m.pitch, m.roll), (m.apart, m.angles, m.pattern));
        if held(&was) != held(&mics) {
            self.stand();
        }
        if !was.on {
            (self.even, self.even_now, self.wide.0) = (0.0, 0.0, usize::MAX);
        }
    }

    /// What body they hear, `half` its sizes (metres), at `turn` of its form.
    pub fn look(&mut self, kind: Kind, half: [f32; 2], formed: u32) {
        let look = Look { kind, half, formed };
        if look != self.look {
            self.look = look;
            self.stand();
            self.wide.0 = usize::MAX;
            for (seen, [round, up]) in self.about.iter_mut().zip(ABOUT) {
                // (A cymbal is the same all round.)
                let (s, c) = if kind == Kind::Cymbal { (0.0, 1.0) } else { round.sin_cos() };
                let flat = (1.0 - up * up).sqrt();
                patches(kind, half, |i, x, z| {
                    seen.late[i] = -flat * (c * x + s * z);
                    seen.loud[i] = over(up);
                });
            }
        }
    }

    /// The microphones are somewhere else, or the body is another.
    fn stand(&mut self) {
        let Look { kind, half, .. } = self.look;
        // (No nearer to a patch than it is wide.)
        let patch = half[0] * half[1] * 4.0 / PATCHES as f32;
        for (m, seen) in self.seen.iter_mut().enumerate() {
            let (at, looks) = self.mics.mic(m);
            let middle = dot(at, at).sqrt();
            patches(kind, half, |i, x, z| {
                let way = [x - at[0], -at[1], z - at[2]];
                let far = (dot(way, way) + patch).sqrt();
                seen.late[i] = far - middle;
                seen.loud[i] = self.mics.hears(dot(way, looks) / far) * over(at[1] / far) / far;
            });
        }
        self.near.0 = usize::MAX;
    }

    /// Whether there is anything left to work out.
    pub fn busy(&self) -> bool {
        self.mics.on && (self.near.0 + self.wide.0 > 0 || self.coming > 0)
    }

    /// What is known by now is heard a little more, or (`whole`) at once. A mode's turn comes only every so often:
    /// while the microphones move fast it is far from where it was.
    pub fn come(&mut self, whole: bool) {
        let whole = whole || self.even_now == 0.0;
        self.coming = if whole {
            0
        } else if self.near.0 + self.wide.0 > 0 {
            COMES
        } else {
            self.coming.saturating_sub(1)
        };
        // (The last bit at once.)
        let some = if whole || self.coming == 0 { 1.0 } else { COMING };
        let near = self.near_now.iter_mut().flatten().flatten().zip(self.heard.iter().flatten().flatten());
        let wide = self.wide_now.iter_mut().zip(&self.away);
        near.chain(wide).chain([(&mut self.even_now, &self.even)]).for_each(|(now, to)| *now += some * (to - *now));
    }

    /// Whether what goes all round was never worked out yet.
    pub fn unknown(&self) -> bool {
        self.even == 0.0 && self.wide.0 > 0
    }

    /// How mode `m` sounds at microphone `mic`: in step, and a quarter behind.
    pub fn at(&self, m: &Mode, mic: usize) -> [f32; 2] {
        self.heard.get(usize::from(m.seat)).map_or([0.0; 2], |h| h[mic])
    }

    /// The same as it sounds by now, and how much of it goes to the room.
    pub fn now(&self, m: &Mode) -> ([[f32; 2]; MICS], f32) {
        let i = usize::from(m.seat);
        (self.near_now.get(i).copied().unwrap_or_default(), self.wide_now.get(i).copied().unwrap_or(0.0))
    }

    /// How much of mode `m` there is all round.
    pub fn round(&self, m: &Mode) -> f32 {
        self.away.get(usize::from(m.seat)).copied().unwrap_or(0.0)
    }

    /// Works out some more of the modes `list`, which ring at `rings` (rad/s), or (`whole`) all there is to do.
    /// Says whether what the microphones hear, and what goes all round, is known anew.
    pub fn go_on(&mut self, list: &[Mode], rings: &[(f64, f64)], formed: &Solver, whole: bool) -> [bool; 2] {
        let n = list.len().min(rings.len());
        if n == 0 {
            return [false; 2];
        }
        (self.near.0, self.wide.0) = (self.near.0.min(n), self.wide.0.min(n));
        let listeners = if self.look.kind == Kind::Cymbal { 2 } else { ABOUT.len() };
        let (mut left, mut anew) = (AT_A_GO, [false; 2]);
        // (Together go those that ring nearly alike, as one wave does for them: in the list they are as they would
        // be flat, which is another order.)
        self.order.clear();
        self.order.extend((0..n as u16).take(self.order.capacity()));
        self.order.sort_unstable_by(|a, b| rings[usize::from(*a)].0.total_cmp(&rings[usize::from(*b)].0));
        let n = self.order.len();
        while (left > 0 || whole) && self.near.0 + self.wide.0 > 0 {
            // (Where they stand is heard at once, the rest may take its time: but turn by turn.)
            let wide = self.near.0 == 0 || self.wide.0 > self.near.0;
            let (todo, next) = if wide { &mut self.wide } else { &mut self.near };
            let from = if *next >= n { 0 } else { *next };
            let some = TOGETHER.min(n - from).min(*todo);
            (*todo, *next) = (*todo - some, from + some);
            let done = *todo == 0;
            let of = &self.order[from..from + some];
            let wave = |i: u16| rings[usize::from(i)].0 as f32 / SOUND;
            let k = wave(of[some / 2]);
            let (kind, half) = (self.look.kind, self.look.half);
            let small = |i: u16| small(wave(i) * (half[0] * half[1]).sqrt());
            if wide {
                let mut all = [0.0f32; TOGETHER];
                for seen in self.about.iter().take(listeners) {
                    waves(seen, k, &mut self.wave);
                    for (all, m) in all.iter_mut().zip(of.iter().map(|i| &list[usize::from(*i)])) {
                        // (A pair of a cymbal's: the two of them share what goes all round.)
                        let share = if kind == Kind::Cymbal && TABLE.shapes.get(usize::from(m.i)).is_some_and(|s| s.lines > 0) { 0.5 } else { 1.0 };
                        let [a, b] = sum(kind, &Mode { j: if kind == Kind::Cymbal { 0 } else { m.j }, ..*m }, formed, &self.wave);
                        *all += share * (a * a + b * b);
                    }
                }
                for (all, i) in all.iter().zip(of) {
                    if let Some(away) = self.away.get_mut(usize::from(list[usize::from(*i)].seat)) {
                        *away = small(*i) * (all / listeners as f32).sqrt();
                    }
                }
                anew[1] |= done;
            } else {
                for (mic, seen) in self.seen.iter().enumerate() {
                    waves(seen, k, &mut self.wave);
                    for i in of {
                        let (m, small) = (&list[usize::from(*i)], small(*i));
                        let it = sum(kind, m, formed, &self.wave).map(|v| small * v);
                        if let Some(heard) = self.heard.get_mut(usize::from(m.seat)) {
                            heard[mic] = it;
                        }
                    }
                }
                anew[0] |= done;
            }
            left = left.saturating_sub(some * if wide { listeners } else { MICS });
        }
        anew
    }
}

/// The body's two sides push against each other: what is left of it from `up` (the sine) over its plane.
pub(super) fn over(up: f32) -> f32 {
    up * ((1.0 + EDGE) / (up * up + EDGE)).sqrt()
}

/// A body smaller than the sound's waves has the air run round its edge instead: what is left of it, `far` half as
/// wide as it is, in those waves (radians).
pub(super) fn small(far: f32) -> f32 {
    far / (1.0 + far * far).sqrt()
}

/// Every patch's number and where it is.
fn patches(kind: Kind, half: [f32; 2], mut each: impl FnMut(usize, f32, f32)) {
    if kind == Kind::Cymbal {
        for r in 0..RINGS {
            for a in 0..ROUND {
                let (s, c) = ((a as f32 + 0.5) * TAU / ROUND as f32).sin_cos();
                each(r * ROUND + a, half[0] * ring(r) * c, -half[0] * ring(r) * s);
            }
        }
        return;
    }
    let at = |i: usize| (2 * i + 1) as f32 / SIDE as f32 - 1.0;
    for j in 0..SIDE {
        for i in 0..SIDE {
            each(j * SIDE + i, half[0] * at(i), -half[1] * at(j));
        }
    }
}

/// The air's wave of `k` (radians a metre) from every patch.
#[inline(never)]
fn waves(seen: &Seen, k: f32, out: &mut [[f32; PATCHES]; 2]) {
    /// `sin(2π t)`, near enough.
    #[inline(always)]
    fn sine(t: f32) -> f32 {
        // (A whole number is nothing: this far up only those are left.)
        const WHOLE: f32 = 12_582_912.0;
        let t = t - ((t + WHOLE) - WHOLE);
        let y = t * (8.0 - 16.0 * t.abs());
        y * (0.775 + 0.225 * y.abs())
    }
    let by = k / TAU;
    let [cos, sin] = out;
    for (((c, s), late), loud) in cos.iter_mut().zip(sin).zip(&seen.late).zip(&seen.loud) {
        let t = by * late;
        *c = loud * sine(t + 0.25);
        *s = loud * sine(t);
    }
}

/// Mode `m` summed over the patches.
fn sum(kind: Kind, m: &Mode, formed: &Solver, wave: &[[f32; PATCHES]; 2]) -> [f32; 2] {
    let cut = &*CUT;
    let less = |n: f32| 1.0 / (1.0 + (n / FINE).powi(8));
    let (i, j) = (usize::from(m.i), usize::from(m.j));
    let (mut out, less) = if kind == Kind::Cymbal {
        let mut across = [0.0; RINGS];
        formed.over(i, &cut.across, &mut across);
        let lines = TABLE.shapes.get(i).map_or(0, |s| s.lines);
        let Some(round) = cut.round.get(lines) else { return [0.0; 2] };
        (rows(&round[j.min(1)], &across, wave), less(lines as f32))
    } else {
        let (Some(x), Some(y)) = (cut.sides.get(i), cut.sides.get(j)) else { return [0.0; 2] };
        (rows(x, y, wave), less(i as f32) * less(j as f32))
    };
    let patches = if kind == Kind::Cymbal { RINGS * ROUND } else { PATCHES } as f32;
    out.iter_mut().for_each(|v| *v *= less / patches);
    out
}

/// The sum over rows of patches, `along` each row and from row to row by `of`.
#[inline(always)]
fn rows<const N: usize, const R: usize>(along: &[f32; N], of: &[f32; R], wave: &[[f32; PATCHES]; 2]) -> [f32; 2] {
    const WIDE: usize = 8;
    let mut out = [0.0; 2];
    for (wave, out) in wave.iter().zip(&mut out) {
        for (row, by) in wave.as_chunks::<N>().0.iter().zip(of) {
            let mut sum = [0.0f32; WIDE];
            for (w, a) in row.as_chunks::<WIDE>().0.iter().zip(along.as_chunks::<WIDE>().0) {
                for l in 0..WIDE {
                    sum[l] += w[l] * a[l];
                }
            }
            *out += by * sum.iter().sum::<f32>();
        }
    }
    out
}

/// The seats a machine's first body may have.
pub(super) const SEATS: usize = DETAIL_MAX + super::bodies::GAP;

#[cfg(test)]
mod tests {
    use super::super::hand;
    use super::*;
    use crate::Plugin;

    /// tg-plate struck once at a tenth of a second, its parameters as `set` and, before block `b`, as `then(b)`.
    fn struck(set: &[(&str, f32)], secs: f32, then: impl Fn(usize) -> Vec<(&'static str, f32)>) -> [Vec<f32>; 2] {
        let mut p = super::super::super::plate::Plate::new();
        for (id, v) in [("mix", 100.0), ("damping", 0.0), ("exciter1_x", 0.3), ("exciter1_y", 0.3), ("exciter1_weight", 0.0)].iter().chain(set) {
            assert!(p.set_param(id, *v), "{id}");
        }
        p.prepare(48_000.0, 480, 2);
        let mut out = [Vec::new(), Vec::new()];
        for b in 0..(secs * 100.0) as usize {
            then(b).into_iter().for_each(|(id, v)| assert!(p.set_param(id, v), "{id}"));
            if b == 10 {
                [(hand::WITH, 1), (hand::HARD, 100), (hand::KNOCK, 1)].into_iter().for_each(|(c, v)| p.midi(0, [0xB0, c, v]));
            }
            let mut io = vec![vec![0.0; 480]; 2];
            p.process(&mut io, 480);
            out.iter_mut().zip(&io).for_each(|(o, x)| o.extend(x));
        }
        out
    }

    fn still(_: usize) -> Vec<(&'static str, f32)> {
        Vec::new()
    }

    fn power(x: &[f32], from: f32, to: f32) -> f32 {
        let x = &x[(from * 48_000.0) as usize..(to * 48_000.0) as usize];
        x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32
    }

    /// A hit on a cymbal's bell or at the bell's foot is no boom: what rings on below 1.6 kHz is no more than after
    /// one on the bow, by the pickups and by the microphones.
    #[test]
    fn a_bell_does_not_boom() {
        for mics in [0.0, 1.0] {
            let low = |out: f32| {
                let at = [("body", 1.0), ("mics", mics), ("exciter1_material", 1.0), ("exciter1_x", 0.5), ("exciter1_y", 0.5 - 0.5 * out)];
                let mut of = struck(&at, 0.8, still);
                // (Twice, the second time over what the first has left.)
                for x in &mut of {
                    for _ in 0..2 {
                        let mut f = crate::biquad::Biquad::default();
                        f.set(crate::biquad::FilterType::LowPass, 1600.0, 0.707, 0.0, 48_000.0);
                        f.process_block(x);
                    }
                }
                of.iter().map(|x| power(x, 0.25, 0.8)).sum::<f32>()
            };
            let bow = low(0.45);
            for out in [0.08, 0.18, 0.26] {
                assert!(low(out) < bow, "{mics}: {out} out {} over {bow}", low(out));
            }
        }
    }

    /// Hit hard with a head that is all high tones, they do not run into the ceiling: a level far lower down is no other
    /// sound, over the bell too. (What is over it comes back as low tones that were never there.)
    #[test]
    fn hard_hits_are_not_bent_by_the_ceiling() {
        for (tip, out) in [(1.0, 0.2), (2.0, 0.26), (2.0, 0.6)] {
            let at = |level: f32| {
                [("body", 1.0), ("mics", 1.0), ("exciter1_material", tip), ("exciter1_x", 0.5), ("exciter1_y", 0.5 - 0.5 * out), ("level", level)]
            };
            let [loud, quiet] = [0.0, -24.0].map(|level| struck(&at(level), 0.3, still));
            let up = 10f32.powf(24.0 / 20.0);
            let off: Vec<f32> = loud[0].iter().zip(&quiet[0]).map(|(a, b)| a - up * b).collect();
            let share = power(&off, 0.1, 0.13) / power(&loud[0], 0.1, 0.13);
            assert!(share < 0.01, "{tip} {out}: {share}");
        }
    }

    #[test]
    fn they_look_at_the_body_from_wherever_they_are() {
        for (turn, up) in [(0.0, 0.0), (130.0, 40.0), (-75.0, 90.0), (20.0, -60.0)] {
            let m = Mics { turn, up, angles: [0.0; 2], ..Mics::USUAL };
            let hub = m.hub();
            let [r, u, f] = m.axes();
            assert!((dot(hub, hub).sqrt() - m.far).abs() < 1e-4 && (dot(hub, f) + m.far).abs() < 1e-4, "{turn} {up}");
            assert!(dot(r, u).abs() + dot(r, f).abs() + dot(u, f).abs() < 1e-5);
            // (Right is right for whoever looks the way the bar does, and turning is towards it.)
            let right = [f[1] * u[2] - f[2] * u[1], f[2] * u[0] - f[0] * u[2], f[0] * u[1] - f[1] * u[0]];
            assert!(dot(right, r) > 0.99);
            assert!(dot(Mics { yaw: 30.0, ..m }.axes()[2], r) > 0.4 && dot(Mics { pitch: 30.0, ..m }.axes()[2], u) > 0.4);
            assert!(dot(Mics { angles: [0.0, 30.0], ..m }.mic(1).1, r) > 0.4);
        }
    }

    #[test]
    fn the_room_holds_them_however_far_they_are() {
        for (turn, up, far) in [(0.0, 50.0, 0.8), (90.0, -80.0, 20.0), (-140.0, 10.0, 20.0)] {
            let m = Mics { turn, up, far, apart: 3.0, room: 2.0, ..Mics::USUAL };
            let [lo, hi] = m.walls([1.5, 1.5]);
            for i in 0..MICS {
                let at = m.mic(i).0;
                assert!((0..3).all(|k| lo[k] < at[k] && at[k] < hi[k]), "{at:?} in {lo:?} {hi:?}");
            }
        }
    }

    /// Off, they change nothing, wherever they are left.
    #[test]
    fn off_they_are_not_there() {
        let moved = [("mic_far", 3.0), ("room_reflections", 1.0), ("mic_level", 12.0)];
        for body in [0.0, 1.0] {
            let set: Vec<_> = [("body", body)].into_iter().chain(moved).collect();
            assert_eq!(struck(&set, 0.4, still), struck(&[("body", body)], 0.4, still));
        }
    }

    /// As loud as the pickups, more or less, on both kinds of body, near and far, and notes that are tuned too.
    #[test]
    fn they_are_heard_wherever_they_are() {
        for body in [0.0, 1.0] {
            let plain = struck(&[("body", body), ("pickup_type", 2.0)], 0.5, still);
            for far in [0.1, 1.0, 20.0] {
                let air = struck(&[("body", body), ("mics", 1.0), ("mic_far", far)], 0.5, still);
                for c in 0..2 {
                    let by = power(&air[c], 0.1, 0.4) / power(&plain[c], 0.1, 0.4);
                    assert!((0.03..60.0).contains(&by), "body {body} at {far}: {by}");
                }
            }
        }
    }

    /// Wide apart over the rim, each hears its own side; turned over they change places.
    #[test]
    fn left_is_left() {
        let set = |roll: f32| {
            [("body", 1.0), ("mics", 1.0), ("room_reflections", 0.0), ("mic_up", 90.0), ("mic_far", 0.1), ("mic_apart", 0.4), ("mic_roll", roll)]
        };
        let ([l, r], [tl, tr]) = (struck(&set(0.0), 0.4, still), struck(&set(180.0), 0.4, still));
        let more = |a: &[f32], b: &[f32]| power(a, 0.1, 0.13) / power(b, 0.1, 0.13);
        assert!((more(&l, &r) > 1.0) != (more(&tl, &tr) > 1.0), "{} {}", more(&l, &r), more(&tl, &tr));
        assert!((more(&l, &r) * more(&tl, &tr) - 1.0).abs() < 0.2);
    }

    /// Farther off there is more room in it, a larger one rings longer, and without reflections there is none.
    #[test]
    fn the_room_is_heard_by_its_size_and_by_how_far_off_they_are() {
        let tail = |set: &[(&str, f32)]| {
            let set: Vec<_> = [("size", 15.0), ("damping", 1.0), ("mics", 1.0)].iter().chain(set).copied().collect();
            let [l, _] = struck(&set, 1.2, still);
            power(&l, 0.8, 1.1) / power(&l, 0.1, 0.2)
        };
        let usual = [("room_reflections", 0.9), ("room_size", 8.0), ("mic_far", 0.5)];
        let with = |id: &'static str, v: f32| usual.map(|(i, was)| (i, if i == id { v } else { was }));
        let near = tail(&usual);
        assert!(tail(&with("mic_far", 4.0)) > 2.0 * near);
        assert!(tail(&with("room_size", 25.0)) > 2.0 * near);
        assert!(tail(&with("room_reflections", 0.0)) < 0.1 * near);
    }

    /// Moved about while it sounds, nothing in it jumps; and it comes to rest.
    #[test]
    fn they_move_without_a_click() {
        let base = [("body", 1.0), ("mics", 1.0), ("exciter1_weight", 1.0)];
        let jerk = |x: &[f32]| x[24_000..].windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max);
        // (Standing still as near as they come on their way.)
        let near: Vec<_> = base.into_iter().chain([("mic_far", 0.2)]).collect();
        let [calm, _] = struck(&near, 1.5, still);
        let [moved, _] = struck(&base, 1.5, |b| {
            let t = b as f32 * 0.01;
            vec![("mic_turn", 200.0 * t - 170.0), ("mic_far", 0.8 + 0.6 * (9.0 * t).sin()), ("mic1_angle", 90.0 * t), ("room_size", 4.0 + 9.0 * t)]
        });
        assert!(jerk(&moved) < 4.0 * jerk(&calm), "{} {}", jerk(&moved), jerk(&calm));
    }

    /// Switched on while it sounds they come in, and every end of every control is a sound.
    #[test]
    fn nothing_about_them_breaks_it() {
        let [l, _] = struck(&[("body", 1.0)], 1.0, |b| vec![("mics", f32::from(b >= 30))]);
        assert!(power(&l, 0.6, 0.9) > 0.0);
        let info = &super::super::super::plate::PLATE_INFO;
        for p in info.params.iter().filter(|p| p.id.starts_with("mic") || p.id.starts_with("room")) {
            for v in [p.min, p.max] {
                let [l, r] = struck(&[("mics", 1.0), ("room_reflections", 1.0), ("mic_up", 90.0), (p.id, v)], 0.3, still);
                assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 1.0), "{} {v}", p.id);
            }
        }
    }
}
