//! The piano room's eye: an orbit about a fixed point, the **anchor**, on the floor under the
//! pedals ([`PIVOT`]; metres, y up, the floor at 0, the piano's keys facing +z). The eye is
//! given by its azimuth (0 straight in front, growing to the piano's left, −x), its elevation
//! (above the floor, positive) and its distance from the anchor; it always looks at the anchor,
//! which a lens shift ([`SHIFT`]) holds a little below and left of the view's middle, so the
//! piano stands above the middle with the floor in front of it, and orbiting and zooming never
//! move the anchor on the screen.
//!
//! - **Left drag orbits**, grabbing the world: azimuth += dx·[`LOOK_K`], elevation +=
//!   dy·`LOOK_K` (within [`EL_RANGE`]).
//! - **Right drag pans** the anchor over the floor (ctrl-click counts as right), within
//!   [`PAN_R`] of the piano; a **double click** on the open floor glides home (the anchor back
//!   under the pedals, the arrival's angle and distance).
//! - **The wheel zooms** toward and away from the anchor, between [`NEAR`] (half the
//!   arrival's distance; the anchor rising toward the view's middle as the eye comes close) and [`FAR`]; the eye never enters the piano (it backs off along its
//!   line, see [`kept_dist`]). Out past [`FAR`] the **security camera** takes over: a glide up
//!   to where the room's top corner most nearly behind the eye used to be (the walls are gone;
//!   it looks out over the open floor), the lens widening (a fisheye barrel and a vignette on
//!   the way up) and the shift easing to the middle. The wheel glides it either way; at the
//!   bottom the eye is exactly where it left from. A right drag up there brings it down.
//!
//! The input sets a wanted orbit; each step the shown one eases to it (time constant
//! [`LOOK_TAU`], the azimuth the short way round). Nothing moves unless something is under way:
//! [`Eye::moving`] is false at rest.

use std::f32::consts::{FRAC_PI_2, TAU as TURN};

/// Radians per point dragged (orbit).
pub const LOOK_K: f32 = 0.0062;
/// Metres per point dragged (pan), at the arrival's distance (it scales with the distance).
pub const PAN_K: f32 = 0.004;
/// The ease, s.
pub const LOOK_TAU: f32 = 0.11;
/// The zoom per wheel pixel (the distance is multiplied by e^(px·this)).
pub const ZOOM_K: f32 = 0.0018;
/// The glide's push per wheel pixel, m/s.
pub const WHEEL_K: f32 = 0.085;
/// The glide's slow-down, s.
pub const TAU: f32 = 0.42;
/// The glide's fastest, m/s.
pub const VMAX: f32 = 24.0;
/// The pitch limit (short of straight up or down).
pub const POLE: f32 = FRAC_PI_2 - 0.0015;
/// The lens's field of view on the floor (vertical, degrees).
pub const FOV: f32 = 56.0;
/// The anchor: the floor under the pedals.
pub const PIVOT: [f32; 3] = [0.0, 0.0, 0.09];
/// The arrival: azimuth and elevation (radians) and distance (m). From the player's side the
/// eye stands off the keyboard's right (treble) end, the piano's right foot the nearer; it looks
/// down a little (the view's middle about 16° below level, the lid barely seen from above).
pub const HOME_AZ: f32 = -0.56;
pub const HOME_EL: f32 = 0.43;
/// The closest zoom's elevation as the look's `near` view has it (high enough to see the keys'
/// tops from above).
pub const NEAR_EL: f32 = 0.56;
pub const HOME_DIST: f32 = 3.2;
/// The closest and farthest zoom (farther: the security camera).
pub const NEAR: f32 = 0.5 * HOME_DIST;
pub const FAR: f32 = 8.0;
/// The elevation's range.
pub const EL_RANGE: (f32, f32) = (0.08, 1.35);
/// Where the anchor shows (the view's −1 … 1 each way, y up) from the arrival's distance out;
/// coming closer it rises toward the middle, to this share of it at [`NEAR`] (close up the
/// pedals, just over the anchor, sit near the middle).
pub const SHIFT: [f32; 2] = [-0.12, -0.27];
pub const SHIFT_NEAR: f32 = 0.67;
/// How far the anchor may be panned from the piano.
pub const PAN_R: f32 = 4.0;
/// The corner camera's: horizontal, and its bounds as vertical.
const CORNER_HFOV: f32 = 104.0;
const CORNER_FOV: (f32, f32) = (86.0, 118.0);
/// The corner camera: in from the walls and down from the ceiling, aiming at this height.
const INSET: f32 = 0.26;
const AIM_Y: f32 = 0.3;
/// The lens's chase, s.
const LENS_TAU: f32 = 0.3;
/// The glide: braking distance, the least speed near an end, the settling distance.
const BRAKE: f32 = 0.45;
const VMIN: f32 = 0.35;
const SETTLE: f32 = 0.7;
/// The corner's look limits (yaw, pitch range) about its aim.
const CORNER_YAW: f32 = 0.85;
const CORNER_PITCH: (f32, f32) = (-0.8, 0.42);
/// The barrel at the corner (the middle swells by 1 + this).
pub const BARREL: f32 = 0.46;

/// The room as it was: its half width (x), its depth (z from `z0` to `z1`) and height. The walls
/// are gone, but their place still counts: the floor fades out from it (see
/// `scene::floor_fade`) and the security camera hangs where its top corners were.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub half_w: f32,
    pub z0: f32,
    pub z1: f32,
    pub h: f32,
}

/// The piano room.
pub const ROOM: Room = Room { half_w: 3.6, z0: -4.0, z1: 4.6, h: 3.2 };
/// What the eye keeps out of (the piano's box, with a margin): x, z half extents about (0, zc),
/// and its top. Each piano model has its own (see [`keep_out`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeepOut {
    pub hx: f32,
    pub hz: f32,
    pub zc: f32,
    pub top: f32,
}

/// The sketch's; the mahogany upright's (a little deeper, to its toe blocks).
pub const KEEP_SKETCH: KeepOut = KeepOut { hx: 0.9, hz: 0.5, zc: 0.0, top: 1.45 };
pub const KEEP_UPRIGHT: KeepOut = KeepOut { hx: 0.92, hz: 0.56, zc: -0.01, top: 1.47 };

/// The volume the eye keeps out of with `model` shown.
pub fn keep_out(model: super::scene::Model) -> KeepOut {
    if model.is_upright() { KEEP_UPRIGHT } else { KEEP_SKETCH }
}

/// Where the eye is and where it looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub pos: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
}

impl Pose {
    /// Looking from `pos` at `at`.
    pub fn looking(pos: [f32; 3], at: [f32; 3]) -> Pose {
        let d = [at[0] - pos[0], at[1] - pos[1], at[2] - pos[2]];
        let flat = (d[0] * d[0] + d[2] * d[2]).sqrt();
        Pose { pos, yaw: (-d[0]).atan2(-d[2]), pitch: d[1].atan2(flat) }
    }

    pub fn forward(&self) -> [f32; 3] {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        [-sy * cp, sp, -cy * cp]
    }

    /// The level right and forward.
    fn flat(&self) -> ([f32; 3], [f32; 3]) {
        let (sy, cy) = self.yaw.sin_cos();
        ([cy, 0.0, -sy], [-sy, 0.0, -cy])
    }
}

/// The orbit: the anchor, the azimuth and elevation (radians) and the distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub pivot: [f32; 3],
    pub az: f32,
    pub el: f32,
    pub dist: f32,
}

impl Orbit {
    /// The eye's place.
    pub fn eye(&self) -> [f32; 3] {
        let (sa, ca) = self.az.sin_cos();
        let (se, ce) = self.el.sin_cos();
        let p = self.pivot;
        [p[0] - self.dist * sa * ce, p[1] + self.dist * se, p[2] + self.dist * ca * ce]
    }

    pub fn pose(&self) -> Pose {
        Pose::looking(self.eye(), self.pivot)
    }
}

/// Whether `p` is in the piano (with a margin).
fn in_piano(p: [f32; 3], k: KeepOut) -> bool {
    p[1] < k.top && p[0].abs() < k.hx && (p[2] - k.zc).abs() < k.hz
}

/// The least distance at or over `d` that keeps the eye of `o` out of the piano.
pub fn kept_dist(o: &Orbit, d: f32, k: KeepOut) -> f32 {
    let mut q = Orbit { dist: d, ..*o };
    for _ in 0..200 {
        if !in_piano(q.eye(), k) {
            break;
        }
        q.dist += 0.02;
    }
    q.dist
}

/// The views the look tool (and a double click: home) can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// Arriving: in front of the piano, from its right (treble) end, a little above.
    Home,
    /// Close on the keys.
    Keys,
    /// The closest zoom from the arrival's azimuth (a little higher: [`NEAR_EL`]).
    Near,
    /// The security camera, up in its corner.
    Corner,
}

/// The arrival.
pub fn home() -> Orbit {
    Orbit { pivot: PIVOT, az: HOME_AZ, el: HOME_EL, dist: HOME_DIST }
}

fn keys_orbit() -> Orbit {
    Orbit { pivot: PIVOT, az: -0.3, el: 0.95, dist: NEAR }
}

/// Angle `a` brought within half a turn of `near`.
fn near_turn(a: f32, near: f32) -> f32 {
    a - ((a - near) / TURN).round() * TURN
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The lens's share at glide share `u` (it widens over the last part of the way up).
pub fn lens_at(u: f32) -> f32 {
    smooth((u - 0.42) / 0.58)
}

/// The corner camera's vertical field of view (degrees) at `aspect`.
pub fn corner_fov(aspect: f32) -> f32 {
    let h = (CORNER_HFOV.to_radians() * 0.5).tan();
    (2.0 * (h / aspect.max(0.1)).atan()).to_degrees().clamp(CORNER_FOV.0, CORNER_FOV.1)
}

/// The four top corners' camera places.
fn corners(r: &Room) -> [[f32; 3]; 4] {
    let (x, y) = (r.half_w - INSET, r.h - INSET);
    [[-x, y, r.z0 + INSET], [x, y, r.z0 + INSET], [-x, y, r.z1 - INSET], [x, y, r.z1 - INSET]]
}

/// The corner most nearly behind `p` (looking along its yaw).
pub fn pick_corner(r: &Room, p: &Pose) -> [f32; 3] {
    let (_, fwd) = p.flat();
    let score = |c: &[f32; 3]| {
        let d = [c[0] - p.pos[0], c[2] - p.pos[2]];
        let n = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-3);
        -(d[0] * fwd[0] + d[1] * fwd[2]) / n - 0.01 * n
    };
    corners(r).into_iter().max_by(|a, b| score(a).total_cmp(&score(b))).unwrap_or([0.0, r.h, 0.0])
}

/// The security camera's pose at `c`: aiming at the room's middle, low.
pub fn corner_pose(r: &Room, c: [f32; 3]) -> Pose {
    Pose::looking(c, [0.0, AIM_Y, 0.5 * (r.z0 + r.z1)])
}

/// The glide up to the corner (and back): from where the eye left, along `s` of `len` metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    pub from: Pose,
    pub to: Pose,
    pub len: f32,
    pub s: f32,
    pub v: f32,
    /// The look's offsets about the path (yaw, pitch), dragged in the corner.
    pub off: [f32; 2],
}

impl Glide {
    pub fn share(&self) -> f32 {
        if self.len <= 0.0 { 1.0 } else { (self.s / self.len).clamp(0.0, 1.0) }
    }

    /// The pose at the glide's place (eased; the look's offsets on top, rubbed at the limits).
    pub fn pose(&self) -> Pose {
        let u = self.share();
        let k = smooth(u);
        let pos = [0, 1, 2].map(|i| lerp(self.from.pos[i], self.to.pos[i], k));
        let yaw = lerp(self.from.yaw, near_turn(self.to.yaw, self.from.yaw), k) + self.off[0] * smooth(u);
        let pitch = (lerp(self.from.pitch, self.to.pitch, k) + self.off[1] * smooth(u)).clamp(-POLE, POLE);
        Pose { pos, yaw, pitch }
    }

    /// Moves on by `dt`: the speed brakes near either end, finishes on its own near the end it
    /// heads for, and slows.
    fn step(&mut self, dt: f32) {
        if self.v == 0.0 {
            return;
        }
        let left = if self.v > 0.0 { self.len - self.s } else { self.s };
        let mut speed = self.v.abs().min((left / BRAKE).max(VMIN));
        if left < SETTLE {
            speed = speed.max(VMIN);
        }
        self.v = speed * self.v.signum();
        self.s = (self.s + self.v * dt).clamp(0.0, self.len);
        self.v *= (-dt / TAU).exp();
        if self.v.abs() < 0.01 || (self.v > 0.0 && self.s >= self.len) || (self.v < 0.0 && self.s <= 0.0) {
            // A glide that ran out short of an end with too little speed to get there finishes.
            if self.s > 0.0 && self.s < self.len && left < SETTLE {
                self.s = if self.v >= 0.0 { self.len } else { 0.0 };
            }
            self.v = 0.0;
        }
    }

    /// A drag in the corner: the look's offsets, rubbed short of their limits.
    fn look(&mut self, dyaw: f32, dpitch: f32) {
        let gain = 1.0 / smooth(self.share()).max(0.08);
        let rub = |o: f32, d: f32, lo: f32, hi: f32| {
            let lim = if o + d >= 0.0 { hi } else { -lo };
            let n = o + d * (1.0 - (o / lim).powi(2)).max(0.0);
            n.clamp(lo, hi)
        };
        self.off[0] = rub(self.off[0], dyaw * gain, -CORNER_YAW, CORNER_YAW);
        self.off[1] = rub(self.off[1], dpitch * gain, CORNER_PITCH.0, CORNER_PITCH.1);
    }
}

/// The eye: the orbit shown, the orbit wanted, the corner glide, the lens.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub room: Room,
    pub shown: Orbit,
    pub want: Orbit,
    pub glide: Option<Glide>,
    /// The lens's share now (0 on the floor, 1 in the corner).
    pub lens: f32,
    /// What the eye keeps out of (the piano model shown).
    pub keep: KeepOut,
}

impl Default for Eye {
    fn default() -> Self {
        Eye::at(home())
    }
}

impl Eye {
    pub fn at(o: Orbit) -> Eye {
        Eye { room: ROOM, shown: o, want: o, glide: None, lens: 0.0, keep: KEEP_SKETCH }
    }

    /// The piano model shown changed: the eye keeps out of its volume (backing off only if it
    /// is in it; otherwise it stays exactly where it is).
    pub fn keep_out_of(&mut self, k: KeepOut) {
        if self.keep == k {
            return;
        }
        self.keep = k;
        for o in [&mut self.want, &mut self.shown] {
            o.dist = kept_dist(o, o.dist, k);
        }
    }

    /// Straight to a preset (no glide), keeping out of the piano shown.
    pub fn preset(&mut self, p: Preset) {
        let keep = self.keep;
        self.preset_inner(p);
        self.keep = keep;
    }

    fn preset_inner(&mut self, p: Preset) {
        match p {
            Preset::Home => *self = Eye::at(home()),
            Preset::Keys => *self = Eye::at(keys_orbit()),
            Preset::Near => *self = Eye::at(Orbit { dist: NEAR, el: NEAR_EL, ..home() }),
            Preset::Corner => {
                *self = Eye::at(home());
                let mut g = self.start_glide();
                g.s = g.len;
                self.glide = Some(g);
                self.lens = 1.0;
            }
        }
    }

    /// Home, eased (a double click on the open floor).
    pub fn go_home(&mut self) {
        if self.glide.is_none() {
            self.want = home();
        }
    }

    /// Whether the security camera is up (or on its way).
    pub fn in_corner(&self) -> bool {
        self.glide.is_some()
    }

    /// The pose to draw.
    pub fn pose(&self) -> Pose {
        match &self.glide {
            Some(g) => g.pose(),
            None => self.shown.pose(),
        }
    }

    /// Where the anchor shows now (the lens shift: nearer the middle close up, eased to the
    /// middle on the way up to the corner). Orbiting does not move it.
    pub fn shift(&self) -> [f32; 2] {
        let near = ((self.shown.dist - NEAR) / (HOME_DIST - NEAR)).clamp(0.0, 1.0);
        let k = (1.0 - self.glide.map_or(0.0, |g| smooth(g.share()))) * lerp(SHIFT_NEAR, 1.0, smooth(near));
        [SHIFT[0] * k, SHIFT[1] * k]
    }

    /// The vertical field of view (degrees) at `aspect`.
    pub fn fov(&self, aspect: f32) -> f32 {
        FOV + (corner_fov(aspect) - FOV) * self.lens
    }

    pub fn barrel(&self) -> f32 {
        BARREL * self.lens
    }

    pub fn moving(&self) -> bool {
        let (s, w) = (&self.shown, &self.want);
        let eased = (s.az - w.az).abs() < 1e-4 && (s.el - w.el).abs() < 1e-4 && (s.dist - w.dist).abs() < 1e-4 && (0..3).all(|i| (s.pivot[i] - w.pivot[i]).abs() < 1e-4);
        let lens_to = self.glide.map_or(0.0, |g| lens_at(g.share()));
        !eased || self.glide.is_some_and(|g| g.v != 0.0) || (self.lens - lens_to).abs() > 1e-4
    }

    /// A drag of `dx`, `dy` points with the left button: orbit.
    pub fn look(&mut self, dx: f32, dy: f32) {
        if let Some(g) = &mut self.glide {
            g.look(dx * LOOK_K, dy * LOOK_K);
            return;
        }
        let w = &mut self.want;
        w.az += dx * LOOK_K;
        w.el = (w.el + dy * LOOK_K).clamp(EL_RANGE.0, EL_RANGE.1);
        w.dist = kept_dist(w, w.dist.max(NEAR), self.keep);
    }

    /// A drag with the right button: the anchor over the floor (in the corner: come down).
    pub fn pan(&mut self, dx: f32, dy: f32) {
        if let Some(g) = &mut self.glide {
            g.v = g.v.min(-6.0);
            return;
        }
        let w = &mut self.want;
        let (right, fwd) = w.pose().flat();
        let k = PAN_K * w.dist / HOME_DIST;
        let (f, s) = (dy * k, -dx * k);
        let mut p = w.pivot;
        for i in [0, 2] {
            p[i] += fwd[i] * f + right[i] * s;
        }
        let (x, z) = (p[0] - PIVOT[0], p[2] - PIVOT[2]);
        let r = (x * x + z * z).sqrt();
        if r > PAN_R {
            p[0] = PIVOT[0] + x * PAN_R / r;
            p[2] = PIVOT[2] + z * PAN_R / r;
        }
        w.pivot = p;
        w.dist = kept_dist(w, w.dist, self.keep);
    }

    /// The wheel: `px` pixels (positive: out, as a wheel scrolled down).
    pub fn wheel(&mut self, px: f32) {
        if let Some(g) = &mut self.glide {
            g.v = (g.v + px * WHEEL_K).clamp(-VMAX, VMAX);
            return;
        }
        if px > 0.0 && self.want.dist >= FAR - 1e-3 {
            // Out, nowhere further: up to the corner (from where the eye shows now).
            self.shown = self.want;
            let mut g = self.start_glide();
            g.v = (px * WHEEL_K).min(VMAX);
            self.glide = Some(g);
            return;
        }
        let w = &mut self.want;
        let d = (w.dist * (px * ZOOM_K).exp()).clamp(NEAR, FAR);
        w.dist = kept_dist(w, d, self.keep).min(FAR.max(d));
    }

    fn start_glide(&self) -> Glide {
        let from = self.shown.pose();
        let c = pick_corner(&self.room, &from);
        let to = corner_pose(&self.room, c);
        let d = [0, 1, 2].map(|i| to.pos[i] - from.pos[i]);
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(0.5);
        Glide { from, to, len, s: 0.0, v: 0.0, off: [0.0, 0.0] }
    }

    /// Advances what is under way by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        let k = 1.0 - (-dt / LOOK_TAU).exp();
        let (s, w) = (&mut self.shown, &mut self.want);
        w.az = near_turn(w.az, s.az);
        s.az += (w.az - s.az) * k;
        s.el += (w.el - s.el) * k;
        s.dist += (w.dist - s.dist) * k;
        for i in 0..3 {
            s.pivot[i] += (w.pivot[i] - s.pivot[i]) * k;
        }
        if (s.az - w.az).abs() < 1e-4 && (s.el - w.el).abs() < 1e-4 && (s.dist - w.dist).abs() < 1e-4 && (0..3).all(|i| (s.pivot[i] - w.pivot[i]).abs() < 1e-4) {
            *s = *w;
        }
        if let Some(g) = &mut self.glide {
            g.step(dt);
            let to = lens_at(g.share());
            self.lens = to + (self.lens - to) * (-dt / LENS_TAU).exp();
            if (self.lens - to).abs() < 1e-3 {
                self.lens = to;
            }
            // All the way down, at rest: the eye is where it left from.
            if g.s <= 0.0 && g.v == 0.0 {
                self.glide = None;
                self.lens = 0.0;
            }
        } else if self.lens > 0.0 {
            self.lens = 0.0;
        }
    }

    /// The view and projection (column-major), at `aspect`, the lens shift on it.
    pub fn view_proj(&self, aspect: f32) -> [f32; 16] {
        use crate::ui::object3d::camera::{mul, perspective, translate};
        let p = self.pose();
        let [sx, sy] = self.shift();
        let proj = mul(&translate(sx, sy, 0.0), &perspective(self.fov(aspect).to_radians(), aspect, 0.03, 60.0));
        mul(&proj, &view(&p))
    }

    /// The ray through the point (`nx`, `ny`) of the view (−1 … 1, y up) at `aspect`.
    pub fn ray(&self, nx: f32, ny: f32, aspect: f32) -> ([f32; 3], [f32; 3]) {
        let p = self.pose();
        let (r, u, f) = basis(&p);
        let [sx, sy] = self.shift();
        let (nx, ny) = (nx - sx, ny - sy);
        let t = (self.fov(aspect).to_radians() * 0.5).tan();
        let d = [0, 1, 2].map(|i| f[i] + r[i] * nx * t * aspect + u[i] * ny * t);
        let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-6);
        (p.pos, d.map(|x| x / n))
    }
}

/// The eye's right, up and forward.
pub fn basis(p: &Pose) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let f = p.forward();
    let (sy, cy) = p.yaw.sin_cos();
    let r = [cy, 0.0, -sy];
    let u = [r[1] * f[2] - r[2] * f[1], r[2] * f[0] - r[0] * f[2], r[0] * f[1] - r[1] * f[0]];
    (r, u, f)
}

/// The view matrix of `p` (column-major).
pub fn view(p: &Pose) -> [f32; 16] {
    let (r, u, f) = basis(p);
    let e = p.pos;
    let dot = |a: [f32; 3]| a[0] * e[0] + a[1] * e[1] + a[2] * e[2];
    [r[0], u[0], -f[0], 0.0, r[1], u[1], -f[1], 0.0, r[2], u[2], -f[2], 0.0, -dot(r), -dot(u), dot(f), 1.0]
}
