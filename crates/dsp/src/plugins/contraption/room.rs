//! The room a pair of microphones ([`super::mics`]) is in: what each of them hears straight from the body, what the
//! walls, the floor and the ceiling send back once and twice, each at its time and from its side, and after that
//! the reverb, as long and as loud as a room of that size with such walls has it.
//!
//! The walls' echoes are the body's mirror images in a box. The reverb is sixteen delays that feed each other, as
//! long on average as sound runs from wall to wall. How loud it is follows from the walls' surface and what they
//! swallow, so that near by the body is heard and far off the room.
//!
//! **Loudness.** Farther off both would be softer. That is made up for: what distance changes is how much of it is
//! room, and where it comes from, not how loud it is. Nor does the sound come later: only what comes after the first
//! of the two microphones has heard it keeps its time.
//!
//! Whatever moves glides, so a microphone on the move is heard as one: its pitch bends a little.

use super::bank::CHUNK;
use super::mics::{EARS, MICS, Mics, SOUND, dot};
use std::f32::consts::{PI, TAU};

const LINES: usize = 16;
/// The walls' images: behind one, and behind two.
const ONCE: usize = 6;
const IMAGES: usize = 24;
/// Seconds: the longest an echo takes, a microphone after the other, and a line of the reverb; how soon a delay and a
/// loudness are where they should be.
const ECHO: f32 = 0.6;
const BETWEEN: f32 = 0.02;
const LINE: f32 = 0.16;
const GLIDE: f32 = 0.06;
/// The longest a room rings, seconds.
const LONGEST: f32 = 14.0;
/// Hertz from where on soft walls swallow more.
const SOFT: f32 = 2200.0;
/// How long the reverb's lines are against each other.
const LONG: [f32; LINES] = [0.47, 0.53, 0.59, 0.67, 0.73, 0.79, 0.86, 0.93, 1.01, 1.08, 1.16, 1.23, 1.33, 1.43, 1.54, 1.65];
/// What thickens what goes into them, seconds.
const THICK: [f32; 3] = [0.0031, 0.0053, 0.0079];
/// Softer than this is silence.
const STILL: f32 = 1.0e-9;

/// A delay line.
struct Line {
    of: Vec<f32>,
    at: usize,
}

impl Line {
    fn new() -> Line {
        Line { of: vec![0.0; 2], at: 0 }
    }

    fn room_for(&mut self, samples: f32) {
        self.of = vec![0.0; (samples as usize + 2 * CHUNK).next_power_of_two()];
        self.at = 0;
    }

    #[inline(always)]
    fn put(&mut self, x: f32) {
        self.at = (self.at + 1) & (self.of.len() - 1);
        self.of[self.at] = x;
    }

    /// What was put in `late` samples ago (0: just now).
    #[inline(always)]
    fn get(&self, late: f32) -> f32 {
        let all = self.of.len() - 1;
        let whole = late as usize;
        let part = late - whole as f32;
        let a = self.of[(self.at + self.of.len() - whole.min(all)) & all];
        let b = self.of[(self.at + self.of.len() - (whole + 1).min(all)) & all];
        a + part * (b - a)
    }

    fn longest(&self) -> f32 {
        (self.of.len() - 2) as f32
    }
}

/// A place a line is read at: how late and how loud, now and soon.
#[derive(Clone, Copy, Default)]
struct Tap {
    late: f32,
    loud: f32,
    to: [f32; 2],
}

/// A wall: what it sends back of high tones against the rest (`hard`), `SOFT` between them.
#[derive(Clone, Copy, Default)]
struct Wall {
    low: f32,
}

impl Wall {
    #[inline(always)]
    fn back(&mut self, x: f32, cut: f32, hard: f32) -> f32 {
        self.low += cut * (x - self.low);
        self.low + hard * (x - self.low)
    }
}

pub struct Room {
    sr: f32,
    mics: Mics,
    half: [f32; 2],
    close: f32,
    /// What goes all round, and what each microphone hears straight.
    all: Line,
    near: [Line; MICS],
    straight: [Tap; MICS],
    echoes: [[Tap; IMAGES]; MICS],
    once: [Wall; MICS],
    twice: [[Wall; 2]; MICS],
    lines: [Line; LINES],
    long: [Tap; LINES],
    walls: [Wall; LINES],
    thick: [Line; 3],
    /// The reverb's start, its loudness both ways alike and each way its own, and what of that the low tones keep.
    late: Tap,
    apart: [Tap; 2],
    split: [f32; 2],
    cut: f32,
    low_cut: f32,
    hard: [f32; 3],
    /// How long it rings, samples, and since when nothing has come in.
    rings: usize,
    quiet: usize,
    started: bool,
}

impl Room {
    pub fn new() -> Room {
        Room {
            sr: 48_000.0,
            mics: Mics::USUAL,
            half: [0.25; 2],
            close: 0.0,
            all: Line::new(),
            near: std::array::from_fn(|_| Line::new()),
            straight: [Tap::default(); MICS],
            echoes: [[Tap::default(); IMAGES]; MICS],
            once: [Wall::default(); MICS],
            twice: [[Wall::default(); 2]; MICS],
            lines: std::array::from_fn(|_| Line::new()),
            long: [Tap::default(); LINES],
            walls: [Wall::default(); LINES],
            thick: std::array::from_fn(|_| Line::new()),
            late: Tap::default(),
            apart: [Tap::default(); 2],
            split: [0.0; 2],
            cut: 0.0,
            low_cut: 0.0,
            hard: [1.0; 3],
            rings: 0,
            quiet: usize::MAX,
            started: false,
        }
    }

    pub fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        self.all.room_for(ECHO * sr);
        self.near.iter_mut().for_each(|l| l.room_for(BETWEEN * sr));
        self.lines.iter_mut().for_each(|l| l.room_for(LINE * sr));
        self.thick.iter_mut().zip(THICK).for_each(|(l, t)| l.room_for(t * sr));
        self.cut = 1.0 - (-TAU * SOFT / sr).exp();
        self.quiet = usize::MAX;
        self.stand();
        self.arrive();
    }

    /// Nothing sounds in it any more.
    pub fn clear(&mut self) {
        let near = self.near.iter_mut().chain(&mut self.lines).chain(&mut self.thick);
        near.chain(std::iter::once(&mut self.all)).for_each(|l| l.of.fill(0.0));
        self.once = Default::default();
        self.twice = Default::default();
        self.walls = Default::default();
        self.quiet = usize::MAX;
    }

    /// Where the microphones are, about a body `half` its sizes, and how loud that is there against a metre off all
    /// round (power).
    pub fn set(&mut self, mics: Mics, half: [f32; 2], close: f32) {
        if (mics, half, close) != (self.mics, self.half, self.close) {
            (self.mics, self.half, self.close) = (mics, half, close);
            self.stand();
        }
    }

    /// How long it rings on, samples.
    pub fn tail_samples(&self) -> usize {
        self.rings
    }

    /// Everything is where it is to be.
    fn arrive(&mut self) {
        let taps = self.straight.iter_mut().chain(self.echoes.iter_mut().flatten()).chain(&mut self.long);
        for t in taps.chain([&mut self.late]).chain(&mut self.apart) {
            [t.late, t.loud] = t.to;
        }
    }

    /// Reckons everything from where the microphones are.
    fn stand(&mut self) {
        let (m, sr) = (self.mics, self.sr);
        let [lo, hi] = m.walls(self.half);
        let size: [f32; 3] = std::array::from_fn(|k| hi[k] - lo[k]);
        let space = size[0] * size[1] * size[2];
        let wall = 2.0 * (size[0] * size[1] + size[1] * size[2] + size[2] * size[0]);
        // What a wall sends back (of the sound's power), and how long the room rings by that.
        let back = if m.reflections <= 0.0 { 0.0 } else { 0.97 * m.reflections.min(1.0).powf(0.4) };
        let run = 4.0 * space / (wall * SOUND);
        let least = 13.8 * run / LONGEST;
        let takes = (-(back.max(1e-6)).ln()).max(least);
        let once = back.sqrt();
        // (High tones die away up to seven times sooner.)
        let soft = 1.0 / (0.14 + 0.8 * m.tone.clamp(0.0, 1.0)) - 1.0;
        let hard = (-0.5 * takes * soft).exp();
        self.hard = [hard, hard, hard];

        let places: [_; MICS] = std::array::from_fn(|i| m.mic(i));
        let far = places.map(|(at, _)| dot(at, at).sqrt().max(0.01));
        let first = far[0].min(far[1]);
        // The reverb against what comes straight from a metre off, as a microphone with such a pattern has it.
        let wide = (1.0 - m.pattern).powi(2) + m.pattern * m.pattern / 3.0;
        let rest = 16.0 * PI * wide / (wall * takes);
        // (Made up for: the body near by, however near, and all the room. Not that they look away.)
        let about = self.half[0] * self.half[1];
        let near = far.map(|d| 1.0 / (d * d + about)).iter().sum::<f32>() / MICS as f32;
        let near = near.max(self.close);
        let up = 1.0 / (near + rest * back).sqrt();
        let samples = |way: f32| ((way - first).max(0.0) / SOUND * sr).round();
        for (i, (at, looks)) in places.into_iter().enumerate() {
            self.straight[i].to = [samples(far[i]).min(self.near[i].longest()), up];
            // The image behind a wall is as far behind it as the body is before it.
            let mut k = 0;
            let mut echo = |image: [f32; 3], walls: i32| {
                let way: [f32; 3] = std::array::from_fn(|k| image[k] - at[k]);
                let d = dot(way, way).sqrt().max(0.1);
                let loud = up * once.powi(walls) * m.hears(dot(way, looks) / d) / d;
                self.echoes[i][k].to = [samples(d).min(self.all.longest()), loud];
                k += 1;
            };
            let sides = |k: usize| [2.0 * lo[k], 2.0 * hi[k]];
            let on = |k: usize, v: f32| std::array::from_fn(|a| if a == k { v } else { 0.0 });
            for a in 0..3 {
                sides(a).into_iter().for_each(|v| echo(on(a, v), 1));
            }
            for (a, size) in size.iter().enumerate() {
                // Off two walls that face each other, and off two that meet.
                echo(on(a, 2.0 * size), 2);
                echo(on(a, -2.0 * size), 2);
                let b = (a + 1) % 3;
                for (v, w) in sides(a).into_iter().flat_map(|v| sides(b).map(|w| (v, w))) {
                    echo(
                        std::array::from_fn(|k| {
                            if k == a {
                                v
                            } else if k == b {
                                w
                            } else {
                                0.0
                            }
                        }),
                        2,
                    );
                }
            }
        }
        for (tap, long) in self.long.iter_mut().zip(LONG) {
            let late = (long * run * sr).round().clamp(8.0, LINE * sr);
            tap.to = [late, (-0.5 * takes * late / (run * sr)).exp()];
        }
        let loud = up * (rest * back.powi(3) * LINES as f32 * (1.0 - (-takes).exp())).sqrt();
        // How alike the two hear it: by their angle all of it, by what is between them the high tones less.
        let (a, b) = (places[0].1, places[1].1);
        let alike = ((1.0 - m.pattern).powi(2) + m.pattern * m.pattern / 3.0 * dot(a, b)) / wide;
        let other = (0.5 * (1.0 - alike.clamp(-1.0, 1.0))).sqrt();
        self.late.to = [(run * sr).round(), loud];
        self.apart[0].to = [0.0, other];
        self.apart[1].to = [0.0, other.max(0.5f32.sqrt())];
        self.low_cut = 1.0 - (-TAU * (SOUND / (4.0 * m.apart.max(0.01))).min(0.4 * sr) / sr).exp();
        self.rings = if back > 0.0 { ((13.8 * run / takes + 0.1) * sr) as usize } else { (BETWEEN * sr) as usize };
        if !self.started {
            self.started = true;
            self.arrive();
        }
    }

    /// The next `n` samples of what the microphones hear in it, from what of the body they and the room do.
    pub fn run(&mut self, n: usize, ears: &[[f32; CHUNK]; EARS], out: &mut [[f32; CHUNK]; MICS]) {
        *out = [[0.0; CHUNK]; MICS];
        let loud = ears.iter().flat_map(|e| &e[..n]).any(|x| x.abs() > STILL);
        self.quiet = if loud { 0 } else { self.quiet.saturating_add(n) };
        if self.quiet > self.rings + (ECHO * self.sr) as usize {
            self.arrive();
            return;
        }
        let some = 1.0 - (-(n as f32) / (GLIDE * self.sr)).exp();
        let step = |t: &mut Tap| -> [f32; 2] {
            std::array::from_fn(|k| {
                let left = t.to[k] - [t.late, t.loud][k];
                // (The last bit at once.)
                if left.abs() < [0.01, 1e-6][k] { left / n as f32 } else { some * left / n as f32 }
            })
        };
        let straight = self.straight.each_mut().map(step);
        let echoes = self.echoes.each_mut().map(|e| e.each_mut().map(step));
        let long = self.long.each_mut().map(step);
        let late = step(&mut self.late);
        let apart = self.apart.each_mut().map(step);
        #[inline(always)]
        fn go(t: &mut Tap, by: [f32; 2]) {
            t.late += by[0];
            t.loud += by[1];
        }
        for i in 0..n {
            self.all.put(ears[MICS][i]);
            go(&mut self.late, late);
            // The reverb.
            let mut x = self.late.loud * self.all.get(self.late.late.max(0.0));
            for (line, t) in self.thick.iter_mut().zip(THICK) {
                let was = line.get(t * self.sr - 1.0);
                let into = x + 0.6 * was;
                line.put(into);
                x = was - 0.6 * into;
            }
            let mut of = [0.0f32; LINES];
            for (k, of) in of.iter_mut().enumerate() {
                go(&mut self.long[k], long[k]);
                let t = &self.long[k];
                *of = t.loud * self.walls[k].back(self.lines[k].get(t.late - 1.0), self.cut, self.hard[0]);
            }
            let (mut same, mut other) = (0.0, 0.0);
            for (k, v) in of.iter().enumerate() {
                same += if k & 1 == 0 { *v } else { -v };
                other += if k & 2 == 0 { *v } else { -v };
            }
            mixed(&mut of);
            for (k, v) in of.iter().enumerate() {
                let v = v + 0.25 * x;
                self.lines[k].put(if v.abs() > 1e-15 { v } else { 0.0 });
            }
            let (same, other) = (0.25 * same, 0.25 * other);
            self.split[0] += self.low_cut * (same - self.split[0]);
            self.split[1] += self.low_cut * (other - self.split[1]);
            self.apart.iter_mut().zip(apart).for_each(|(t, by)| go(t, by));
            let [low, high] = self.apart.map(|t| t.loud);
            let both = |by: f32| (1.0 - by * by).max(0.0).sqrt();
            let middle = both(low) * self.split[0] + both(high) * (same - self.split[0]);
            let sides = low * self.split[1] + high * (other - self.split[1]);
            for m in 0..MICS {
                self.near[m].put(ears[m][i]);
                go(&mut self.straight[m], straight[m]);
                let t = self.straight[m];
                let mut y = t.loud * self.near[m].get(t.late.max(0.0));
                let (mut once, mut twice) = (0.0, 0.0);
                for (k, t) in self.echoes[m].iter_mut().enumerate() {
                    go(t, echoes[m][k]);
                    let v = t.loud * self.all.get(t.late.max(0.0));
                    if k < ONCE { once += v } else { twice += v }
                }
                y += self.once[m].back(once, self.cut, self.hard[1]);
                let [a, b] = &mut self.twice[m];
                y += b.back(a.back(twice, self.cut, self.hard[2]), self.cut, self.hard[2]);
                out[m][i] = y + if m == 0 { middle - sides } else { middle + sides };
            }
        }
    }
}

/// Each line's share of every other (Hadamard's way).
#[inline(always)]
fn mixed(of: &mut [f32; LINES]) {
    let mut by = 1;
    while by < LINES {
        for k in 0..LINES {
            if k & by == 0 {
                (of[k], of[k + by]) = (of[k] + of[k + by], of[k] - of[k + by]);
            }
        }
        by *= 2;
    }
    of.iter_mut().for_each(|v| *v *= 0.25);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click in the room as it is heard, the walls' first echoes and all.
    fn click(mics: Mics, secs: f32) -> [Vec<f32>; 2] {
        let mut room = Room::new();
        room.set(mics, [0.25; 2], 0.0);
        room.prepare(48_000.0);
        let mut out = [Vec::new(), Vec::new()];
        for k in 0..(secs * 48_000.0) as usize / CHUNK {
            let mut ears = [[0.0; CHUNK]; EARS];
            ears[MICS][0] = f32::from(k == 0);
            let mut air = [[0.0; CHUNK]; MICS];
            room.run(CHUNK, &ears, &mut air);
            out.iter_mut().zip(air).for_each(|(o, a)| o.extend(a));
        }
        out
    }

    fn power(x: &[f32]) -> f32 {
        x.iter().map(|v| v * v).sum()
    }

    /// As much comes back as a room of that size and such walls sends back, and it is gone when it says so.
    #[test]
    fn it_rings_as_long_and_as_loud_as_its_walls_have_it() {
        for (size, reflections) in [(5.0, 0.5), (12.0, 0.8), (30.0, 0.9)] {
            let mics = Mics { on: true, room: size, reflections, tone: 1.0, pattern: 0.0, far: 2.0, ..Mics::USUAL };
            let mut room = Room::new();
            room.set(mics, [0.25; 2], 0.0);
            let secs = room.tail_samples() as f32 / 48_000.0;
            let [l, _] = click(mics, secs + 0.5);
            let (half, end) = (l.len() / 2, (secs * 48_000.0) as usize);
            assert!(power(&l[end..]) < 1e-4 * power(&l), "{size}: {}", power(&l[end..]) / power(&l));
            assert!(power(&l[..half]) > 100.0 * power(&l[half..]));
            // Against what comes straight: by Sabine's book.
            let [lo, hi] = mics.walls([0.25; 2]);
            let d: [f32; 3] = std::array::from_fn(|k| hi[k] - lo[k]);
            let wall = 2.0 * (d[0] * d[1] + d[1] * d[2] + d[2] * d[0]);
            let back = 0.97 * reflections.powf(0.4);
            let book = 16.0 * PI * back / (wall * -back.ln());
            let straight = room.straight[0].to[1].powi(2);
            let by = power(&l) / straight / book;
            assert!((0.35..3.0).contains(&by), "{size}: {by}");
        }
    }

    #[test]
    fn two_that_look_away_from_each_other_hear_different_rooms() {
        let alike = |apart: f32, angle: f32| {
            let mics = Mics { on: true, apart, angles: [-angle, angle], reflections: 0.8, ..Mics::USUAL };
            let [l, r] = click(mics, 0.6);
            let late = 4_800..;
            let both: f32 = l[late.clone()].iter().zip(&r[late.clone()]).map(|(a, b)| a * b).sum();
            both / (power(&l[late.clone()]) * power(&r[late])).sqrt()
        };
        let (one, angled, spaced) = (alike(0.02, 0.0), alike(0.02, 90.0), alike(2.0, 0.0));
        // (A click is mostly high tones, which even two fingers' width tells apart.)
        assert!(one > 0.7 && angled < one - 0.2 && spaced < one - 0.4, "{one} {angled} {spaced}");
    }
}
