//! The pair of microphones about a contraption (see the device's own `mics`): two small metal ones, each in its
//! cradle, on a slotted bar; the bar held by a truss that reaches as far as it has to. Only the microphones are
//! solid, all that holds them is wire, as is the room round it.
//!
//! Everything is drawn where it stands: a metre is as long as it is on the first body. Two things are not to scale.
//! A wire is as wide from near as from far, and where the microphones are so far off that they would be specks, they
//! and their bar are drawn larger, so that there is something to take hold of.
//!
//! By hand: the knot in the bar's middle moves it (in the plane that faces the eye; the wheel over it: nearer and
//! farther), the bar turns it, a microphone's clamp slides them apart, its front turns it.

use super::mesh::{Mesh, Vertex};
use super::scene::Layout;
use crate::ui::object3d::mesh::{cross, dot, len};
use crate::ui::pop3d::scene::{Sight, V3, add, scale, sub, unit};
use iced::Point;
use soundcraft_dsp::plugins::contraption::mics::{APART, FARTHEST, MICS, Mics, NEAREST};
use soundcraft_dsp::plugins::contraption::{Contraption, Kind};
use std::f32::consts::TAU;

/// The surfaces: a wire, one that is taken hold of, a faint one, and the cloth over a microphone's front.
pub const WIRE: f32 = 21.0;
pub const LIT: f32 = 22.0;
pub const FAINT: f32 = 23.0;
pub const GRILLE: f32 = 24.0;
use super::mesh::{BRUSHED, CASE, POLISHED};

/// A microphone's length and radius, how far its clamp is behind its front, how far the bar lies under it, and
/// half the bar's width, metres.
const LONG: f32 = 0.118;
const THICK: f32 = 0.0105;
const HELD: f32 = 0.066;
const UNDER: f32 = 0.040;
const BAR: f32 = 0.011;
/// As small as a microphone is drawn, points; how wide a wire is; the knot's radius.
const LEAST: f32 = 38.0;
const WIDE: f32 = 1.25;
const KNOT: f32 = 7.0;
/// How near (points) a part of it is taken.
const NEAR: f32 = 13.0;
const NEAR_BAR: f32 = 8.0;
/// Degrees a point of a drag turns the bar.
const TURNS: f32 = 0.4;

/// What the hand has hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// The bar's middle: where it is.
    Knot,
    /// The bar: how it is turned.
    Bar,
    /// Microphone `i`'s clamp: how far apart they are.
    Clamp(usize),
    /// Microphone `i`'s front: its angle.
    Front(usize),
}

impl Grip {
    /// The parameters it moves.
    pub fn ids(self) -> &'static [&'static str] {
        match self {
            Grip::Knot => &["mic_turn", "mic_up", "mic_far"],
            Grip::Bar => &["mic_yaw", "mic_pitch", "mic_roll"],
            Grip::Clamp(_) => &["mic_apart"],
            Grip::Front(0) => &["mic1_angle"],
            Grip::Front(_) => &["mic2_angle"],
        }
    }

    /// What those are in `m`.
    pub fn values(self, m: &Mics) -> [f32; 3] {
        match self {
            Grip::Knot => [m.turn, m.up, m.far],
            Grip::Bar => [m.yaw, m.pitch, m.roll],
            Grip::Clamp(_) => [m.apart, 0.0, 0.0],
            Grip::Front(i) => [m.angles[i.min(MICS - 1)], 0.0, 0.0],
        }
    }
}

/// How the eye sees it: from where (the contraption's own space), and how much a point of the screen is a unit off.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    pub eye: V3,
    pub point: f32,
}

impl Seen {
    fn points(&self, n: f32, at: V3) -> f32 {
        n * self.point * len(sub(at, self.eye)).max(0.05)
    }
}

/// The holder as it stands, in the contraption's drawn space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Holder {
    pub mics: Mics,
    /// Where the body's middle is, and how long a metre.
    at: V3,
    metre: f32,
    half: [f32; 2],
    floor: f32,
}

impl Holder {
    /// `c`'s, if it has any.
    pub fn of(c: &Contraption, l: &Layout) -> Option<Holder> {
        let (b, s) = (c.body(0)?, l.shapes[0]?);
        let real = 0.005 * b.size.max(0.1);
        let wide = if b.kind == Kind::Cymbal { real } else { real / b.shape.max(0.05) };
        c.mics.on.then(|| Holder {
            mics: c.mics,
            at: scale(s.at, l.scale),
            metre: s.half[0] * l.scale / real,
            half: [real, wide],
            floor: l.min[1] - 0.62,
        })
    }

    /// A place given in metres from the body's middle.
    fn put(&self, p: V3) -> V3 {
        add(self.at, scale(p, self.metre))
    }

    /// Where the knot is.
    pub fn knot(&self) -> V3 {
        self.put(self.mics.hub())
    }

    /// How far from the middle the farthest of it is.
    pub fn reach(&self) -> f32 {
        len(self.knot()) + 0.5 * self.mics.apart * self.metre
    }

    /// How long a metre of the microphones and their bar is drawn.
    fn size(&self, seen: &Seen) -> f32 {
        self.metre.max(seen.points(LEAST, self.knot()) / LONG)
    }

    /// Microphone `i`: its clamp on the bar, its front, its tail, and [`Self::size`].
    fn mic(&self, i: usize, seen: &Seen) -> (V3, V3, V3, f32) {
        let (at, looks) = self.mics.mic(i);
        let size = self.size(seen);
        let at = add(self.knot(), scale(sub(at, self.mics.hub()), size));
        (at, add(at, scale(looks, HELD * size)), sub(at, scale(looks, (LONG - HELD) * size)), size)
    }

    /// The part of it at `p`, as `to` puts a place on the screen (none: behind the eye).
    pub fn grip_at(&self, seen: &Seen, p: Point, to: impl Fn(V3) -> Option<Point>) -> Option<Grip> {
        let near = |at: V3, by: f32| to(at).map(|q| q.distance(p) / by).filter(|d| *d <= 1.0);
        let mut best: Option<(f32, Grip)> = None;
        let mut take = |d: Option<f32>, grip: Grip| {
            if let Some(d) = d.filter(|d| best.is_none_or(|b| *d < b.0)) {
                best = Some((d, grip));
            }
        };
        for i in 0..MICS {
            let (clamp, front, ..) = self.mic(i, seen);
            take(near(front, NEAR), Grip::Front(i));
            take(near(add(scale(clamp, 0.4), scale(front, 0.6)), NEAR), Grip::Front(i));
            take(near(clamp, NEAR), Grip::Clamp(i));
        }
        take(near(self.knot(), NEAR), Grip::Knot);
        if best.is_none() {
            // (Anywhere along it.)
            let [a, b] = self.ends(seen);
            let (a, b) = (to(a)?, to(b)?);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy).max(1e-3)).clamp(0.0, 1.0);
            if Point::new(a.x + t * dx, a.y + t * dy).distance(p) <= NEAR_BAR {
                return Some(Grip::Bar);
            }
        }
        best.map(|b| b.1)
    }

    /// The bar's ends, past the microphones: long enough to take it between them.
    fn ends(&self, seen: &Seen) -> [V3; 2] {
        let knot = self.knot();
        let right = self.mics.axes()[0];
        let past = (0.5 * self.mics.apart + 0.03) * self.size(seen);
        [sub(knot, scale(right, past)), add(knot, scale(right, past))]
    }

    /// The values of `grip` once the pointer, which took it at `from` and is at `to` (and so far off on the screen,
    /// points), has been dragged there, as `seen`; `over`: the bar is turned about the way it looks. `self` is as it was
    /// taken.
    pub fn dragged(&self, grip: Grip, seen: &Seen, [from, to]: [&Sight; 2], by: [f32; 2], over: bool) -> Option<[f32; 3]> {
        let m = &self.mics;
        let now = grip.values(m);
        let [right, up, ahead] = m.axes();
        match grip {
            Grip::Knot => {
                let knot = self.knot();
                let facing = unit(sub(from.from, knot));
                let (a, b) = (on_plane(from, knot, facing)?, on_plane(to, knot, facing)?);
                Some(polar(scale(sub(add(knot, sub(b, a)), self.at), 1.0 / self.metre)))
            }
            Grip::Bar if over => Some([now[0], now[1], round(now[2] + TURNS * by[0])]),
            // (As the model is turned: what is in front goes with the pointer.)
            Grip::Bar => Some([round(now[0] + side(ahead, from) * TURNS * by[0]), round(now[1] - side(ahead, from) * TURNS * by[1]), now[2]]),
            Grip::Clamp(i) => {
                let way = if i == 0 { -1.0 } else { 1.0 };
                let (a, b) = (along(from, self.knot(), right)?, along(to, self.knot(), right)?);
                Some([(m.apart + 2.0 * way * (b - a) / self.size(seen)).clamp(APART[0], APART[1]), 0.0, 0.0])
            }
            Grip::Front(i) => {
                let at = self.mic(i, seen).0;
                let angle = |s: &Sight| {
                    let p = sub(on_plane(s, at, up)?, at);
                    (len(p) > 1e-4).then(|| dot(p, right).atan2(dot(p, ahead)).to_degrees())
                };
                // (Seen along the plane it turns in there is nothing to point at: by how far it is dragged.)
                let flat = dot(from.dir, up).abs() < 0.2;
                let turned =
                    if flat { Some(TURNS * 2.0 * by[0] * -dot(ahead, from.dir).signum()) } else { angle(to).zip(angle(from)).map(|(b, a)| b - a) };
                Some([round(now[0] + turned?), 0.0, 0.0])
            }
        }
    }

    /// Draws it: `held`, what is taken hold of or under the pointer, is lit.
    pub fn draw(&self, m: &mut Mesh, seen: &Seen, held: Option<Grip>) {
        let lit = |on: bool| if on { LIT } else { WIRE };
        let [right, up, ahead] = self.mics.axes();
        let knot = self.knot();
        for i in 0..MICS {
            let (clamp, front, tail, size) = self.mic(i, seen);
            let looks = unit(sub(front, tail));
            pencil(m, tail, looks, size);
            let part = lit(held == Some(Grip::Front(i)));
            self.cradle(m, seen, clamp, [looks, up], size, if part == LIT { LIT } else { lit(held == Some(Grip::Clamp(i))) });
            if part == LIT {
                // Where it looks.
                let far = add(front, scale(looks, 1.6 * LONG * size));
                wire(m, seen, &[front, far], LIT);
            }
        }
        // The bar lies under them, a slot all along it.
        let size = self.size(seen);
        let down = scale(up, -UNDER * size);
        let [a, b] = self.ends(seen).map(|e| add(e, down));
        let part = lit(held == Some(Grip::Bar));
        for (w, part) in [(BAR, part), (0.4 * BAR, FAINT)] {
            let w = w * size;
            let bow = |at: V3, way: f32| (0..=6).map(move |k| (std::f32::consts::PI * k as f32 / 6.0).sin_cos()).map(move |(s, c)| (at, way, s, c));
            let line: Vec<V3> =
                bow(b, 1.0).chain(bow(a, -1.0)).map(|(at, way, s, c)| add(at, add(scale(right, way * w * s), scale(ahead, way * w * c)))).collect();
            wire(m, seen, &closed(line), part);
        }
        // The knot, and the rod from it to the bar.
        let r = seen.points(KNOT, knot).max(0.012 * self.metre);
        let part = lit(held == Some(Grip::Knot));
        let ring = |u: V3, w: V3| -> Vec<V3> {
            (0..=20).map(|k| (TAU * k as f32 / 20.0).sin_cos()).map(|(s, c)| add(knot, add(scale(u, r * c), scale(w, r * s)))).collect()
        };
        for line in [ring(right, up), ring(up, ahead), ring(ahead, right)] {
            wire(m, seen, &line, part);
        }
        wire(m, seen, &[sub(knot, scale(up, r)), add(knot, down)], part);
        self.truss(m, seen, r, part);
        self.room(m, seen);
    }

    /// What a microphone hangs in: two rings about it, rods between them, and the cord from ring to ring by way of
    /// the microphone; under it the clamp on the bar.
    fn cradle(&self, m: &mut Mesh, seen: &Seen, at: V3, [looks, up]: [V3; 2], size: f32, part: f32) {
        let aside = unit(cross(up, looks));
        let on = |turn: f32, r: f32, along: f32| {
            let (s, c) = (TAU * turn).sin_cos();
            add(at, add(scale(looks, along * size), scale(add(scale(aside, c), scale(up, s)), r * size)))
        };
        let (out, half) = (2.35 * THICK, 0.017);
        for along in [-half, half] {
            wire(m, seen, &(0..=24).map(|k| on(k as f32 / 24.0, out, along)).collect::<Vec<_>>(), part);
        }
        for k in 0..4 {
            let turn = 0.125 + 0.25 * k as f32;
            wire(m, seen, &[on(turn, out, -half), on(turn, out, half)], part);
        }
        let cord: Vec<V3> = (0..=16)
            .map(|k| on(k as f32 / 16.0, if k % 2 == 0 { out } else { 1.05 * THICK }, if k % 4 < 2 { -0.6 * half } else { 0.6 * half }))
            .collect();
        wire(m, seen, &cord, part);
        // The clamp: a small box round the bar, held by a rod.
        let low = add(at, scale(up, -UNDER * size));
        wire(m, seen, &[on(0.75, out, 0.0), low], part);
        let (right, ahead) = (self.mics.axes()[0], self.mics.axes()[2]);
        for h in [-0.006, 0.006] {
            let corner = |x: f32, z: f32| add(low, add(scale(up, h * size), add(scale(right, x * 0.010 * size), scale(ahead, z * 1.3 * BAR * size))));
            wire(m, seen, &[corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0), corner(-1.0, -1.0)], part);
        }
    }

    /// The arm: three rails and the wires between them, from a foot beside the body to the knot, longer the farther
    /// that is.
    fn truss(&self, m: &mut Mesh, seen: &Seen, end: f32, part: f32) {
        let knot = self.knot();
        let (s, c) = self.mics.turn.to_radians().sin_cos();
        // (The foot is out of the body's way, on the side the knot is on.)
        let out = self.half[0].hypot(self.half[1]) * self.metre * 1.05 + 0.25;
        let foot = [self.at[0] + out * s, self.floor, self.at[2] + out * c];
        let all = sub(knot, foot);
        let long = len(all) - end;
        if long < 0.05 {
            return;
        }
        let way = unit(all);
        let aside = unit(cross(way, if way[1].abs() < 0.95 { [0.0, 1.0, 0.0] } else { [c, 0.0, -s] }));
        let over = cross(aside, way);
        let wide = (0.022 * self.metre).max(0.03);
        let bays = (long / (3.2 * wide)).ceil().clamp(2.0, 110.0) as usize;
        let at = |k: usize, rail: usize| {
            let t = k as f32 / bays as f32;
            // (It runs to a point at either end.)
            let r = wide * (8.0 * t.min(1.0 - t)).min(1.0);
            let (s, c) = (TAU * rail as f32 / 3.0).sin_cos();
            add(add(foot, scale(way, t * long)), add(scale(aside, r * c), scale(over, r * s)))
        };
        for rail in 0..3 {
            for k in 0..bays {
                wire(m, seen, &[at(k, rail), at(k + 1, rail)], part);
                wire(m, seen, &[at(k, rail), at(k + 1, (rail + 1) % 3)], FAINT);
            }
        }
        // The foot: a ring on the floor and three legs.
        let r = 5.0 * wide;
        let on = |turn: f32| {
            let (s, c) = (TAU * turn).sin_cos();
            add(foot, [r * c, 0.0, r * s])
        };
        wire(m, seen, &(0..=32).map(|k| on(k as f32 / 32.0)).collect::<Vec<_>>(), WIRE);
        (0..3).for_each(|k| wire(m, seen, &[foot, on(k as f32 / 3.0)], WIRE));
    }

    /// The room's edges, if it has walls that send anything back.
    fn room(&self, m: &mut Mesh, seen: &Seen) {
        if self.mics.reflections <= 0.0 {
            return;
        }
        let walls = self.mics.walls(self.half);
        let corner = |k: usize| self.put([walls[k & 1][0], walls[k >> 1 & 1][1], walls[k >> 2 & 1][2]]);
        for k in 0..8usize {
            for bit in [1, 2, 4] {
                if k & bit == 0 {
                    wire(m, seen, &[corner(k), corner(k | bit)], FAINT);
                }
            }
        }
    }
}

/// A place (metres from the body's middle) as the three parameters say it: round, up and far.
fn polar(p: V3) -> [f32; 3] {
    let flat = p[0].hypot(p[2]);
    let far = len(p).clamp(NEAREST, FARTHEST);
    let turn = if flat > 1e-4 { p[0].atan2(p[2]).to_degrees() } else { 0.0 };
    [turn, p[1].atan2(flat).to_degrees(), far]
}

/// Degrees, −180 … 180.
fn round(degrees: f32) -> f32 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

/// Whether the bar looks towards the eye (1) or away from it (−1).
fn side(ahead: V3, eye: &Sight) -> f32 {
    if dot(ahead, eye.dir) < 0.0 { 1.0 } else { -1.0 }
}

/// Where a sight meets the plane through `at` that faces `normal`.
fn on_plane(s: &Sight, at: V3, normal: V3) -> Option<V3> {
    let by = dot(s.dir, normal);
    let t = dot(sub(at, s.from), normal) / by;
    (by.abs() > 1e-4 && t > 0.0).then(|| add(s.from, scale(s.dir, t)))
}

/// How far along the line through `at` the way of `way` (unit) a sight passes it nearest.
fn along(s: &Sight, at: V3, way: V3) -> Option<f32> {
    let c = dot(s.dir, way);
    let w = sub(s.from, at);
    let den = 1.0 - c * c;
    (den > 1e-3).then(|| (dot(way, w) - c * dot(s.dir, w)) / den)
}

fn closed(mut line: Vec<V3>) -> Vec<V3> {
    line.extend(line.first().copied());
    line
}

/// A line as wide everywhere as the eye sees it: flat, and turned to it.
fn wire(m: &mut Mesh, seen: &Seen, line: &[V3], part: f32) {
    for w in line.windows(2) {
        let (a, b) = (w[0], w[1]);
        let to = sub(seen.eye, scale(add(a, b), 0.5));
        let run = sub(b, a);
        let aside = cross(run, to);
        if len(aside) < 1e-9 {
            continue;
        }
        let (aside, normal) = (unit(aside), unit(to));
        let first = m.vertices.len() as u32;
        for (p, k) in [(a, -1.0), (a, 1.0), (b, -1.0), (b, 1.0)] {
            let pos = add(p, scale(aside, k * 0.5 * seen.points(WIDE, p)));
            m.vertices.push(Vertex { pos, normal, along: unit(run), uv: [0.0, k], part });
        }
        m.strip(first, first + 2, 2);
    }
}

/// A microphone from `tail` on the way it `looks`, a metre of it `size` long.
fn pencil(m: &mut Mesh, tail: V3, looks: V3, size: f32) {
    let t = THICK;
    let mut turned = |profile: &[[f32; 2]], part: f32| {
        let profile: Vec<[f32; 2]> = profile.iter().map(|p| p.map(|v| v * size)).collect();
        m.turned(tail, looks, &profile, 32, part, false);
    };
    // The plug's shell, the body with its edges broken, and the capsule screwed on before it: a groove, its rings.
    turned(&[[0.0, 0.0], [0.62 * t, 0.0], [0.70 * t, 0.002], [0.70 * t, 0.007]], CASE);
    turned(&[[0.70 * t, 0.007], [0.94 * t, 0.007], [t, 0.009], [t, 0.083], [0.95 * t, 0.084]], BRUSHED);
    turned(&[[0.90 * t, 0.084], [0.90 * t, 0.0862]], CASE);
    turned(&[[0.95 * t, 0.0862], [t, 0.087], [t, 0.0915], [0.95 * t, 0.0922]], POLISHED);
    for k in 0..4 {
        let h = 0.0922 + 0.0036 * k as f32;
        turned(&[[0.86 * t, h], [0.86 * t, h + 0.0017]], CASE);
        turned(&[[0.96 * t, h + 0.0017], [t, h + 0.0021], [t, h + 0.0033], [0.96 * t, h + 0.0036]], BRUSHED);
    }
    // The cloth over its front.
    turned(&[[0.97 * t, 0.1066], [0.97 * t, 0.1135]], GRILLE);
    turned(&[[t, 0.1135], [t, 0.1152], [0.93 * t, 0.1165]], POLISHED);
    turned(&[[0.93 * t, 0.1165], [0.70 * t, 0.1176], [0.35 * t, 0.118], [0.0, 0.118]], GRILLE);
}
