//! The piano room's eye, as warped golf's clubhouse lobby moves it: not an orbit but a floating
//! first-person eye (metres, y up, the floor at 0; yaw 0 faces −z and grows to the left, pitch
//! up is positive).
//!
//! - **Left drag looks around**, grabbing the world: yaw += dx·[`LOOK_K`], pitch += dy·`LOOK_K`
//!   (dragging right turns the view left, dragging down looks up), short of the poles.
//! - **Right drag pans** on the level (ctrl-click counts as right): forward dy·[`PAN_K`],
//!   sideways −dx·`PAN_K`; height and look stay.
//! - **The wheel travels**: in along the ray under the pointer with momentum (an impulse of
//!   −Δy·[`WHEEL_K`] m/s, slowing with [`TAU`], at most [`VMAX`]); out goes back the way it came
//!   and, past where the travel started, hands over to the **security camera**: a glide up to
//!   where the room's top corner most nearly behind the eye used to be (the walls are gone; it
//!   looks out over the open floor), the lens widening (a fisheye barrel and a vignette on the
//!   way up). The wheel glides it either way; at the bottom the eye is
//!   exactly where it left from. A right drag up there brings it down.
//!
//! The input sets a wanted pose; each step the shown pose eases to it (time constant
//! [`LOOK_TAU`], yaw the short way round). Nothing moves unless something is under way:
//! [`Eye::moving`] is false at rest.

use std::f32::consts::{FRAC_PI_2, TAU as TURN};

/// Radians per point dragged (look).
pub const LOOK_K: f32 = 0.0042;
/// Metres per point dragged (pan).
pub const PAN_K: f32 = 0.012;
/// The look's ease, s.
pub const LOOK_TAU: f32 = 0.11;
/// m/s per wheel pixel.
pub const WHEEL_K: f32 = 0.085;
/// The travel's slow-down, s.
pub const TAU: f32 = 0.42;
/// The fastest travel, m/s.
pub const VMAX: f32 = 24.0;
/// The pitch limit (short of straight up or down).
pub const POLE: f32 = FRAC_PI_2 - 0.0015;
/// The lens's field of view on the floor (vertical, degrees).
pub const FOV: f32 = 56.0;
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
/// How far the eye may go from the piano (level), and how high.
pub const FREE_R: f32 = 8.0;
pub const FREE_TOP: f32 = 6.0;
/// What the eye keeps out of (the piano's box, with a margin): x, z half extents about (0, zc),
/// and its top.
const KEEP_OUT: (f32, f32, f32, f32) = (0.9, 0.5, -0.02, 1.5);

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

/// The views the look tool (and a double click: home) can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// Arriving: in front of the piano, a little to its right.
    Home,
    /// Close on the keys and the candles.
    Keys,
    /// The security camera, up in its corner.
    Corner,
}

/// The arrival pose.
pub fn home() -> Pose {
    Pose::looking([1.35, 1.5, 2.75], [0.0, 0.92, 0.0])
}

fn keys_pose() -> Pose {
    Pose::looking([0.55, 1.22, 0.95], [-0.05, 0.98, -0.05])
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

/// The eye: the pose shown, the pose wanted, a travel under way, the corner glide, the lens.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub room: Room,
    pub shown: Pose,
    pub want: Pose,
    /// The wheel's travel: direction, speed (m/s) and how far it has come (the way back).
    dir: [f32; 3],
    v: f32,
    travelled: f32,
    pub glide: Option<Glide>,
    /// The lens's share now (0 on the floor, 1 in the corner).
    pub lens: f32,
}

impl Default for Eye {
    fn default() -> Self {
        Eye::at(home())
    }
}

impl Eye {
    pub fn at(p: Pose) -> Eye {
        Eye { room: ROOM, shown: p, want: p, dir: [0.0, 0.0, -1.0], v: 0.0, travelled: 0.0, glide: None, lens: 0.0 }
    }

    /// Straight to a preset (no glide).
    pub fn preset(&mut self, p: Preset) {
        match p {
            Preset::Home => *self = Eye::at(home()),
            Preset::Keys => *self = Eye::at(keys_pose()),
            Preset::Corner => {
                *self = Eye::at(home());
                let mut g = self.start_glide();
                g.s = g.len;
                self.glide = Some(g);
                self.lens = 1.0;
            }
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
            None => self.shown,
        }
    }

    /// The vertical field of view (degrees) at `aspect`.
    pub fn fov(&self, aspect: f32) -> f32 {
        FOV + (corner_fov(aspect) - FOV) * self.lens
    }

    pub fn barrel(&self) -> f32 {
        BARREL * self.lens
    }

    pub fn moving(&self) -> bool {
        let p = &self.shown;
        let w = &self.want;
        let eased = (p.yaw - w.yaw).abs() < 1e-4 && (p.pitch - w.pitch).abs() < 1e-4 && (0..3).all(|i| (p.pos[i] - w.pos[i]).abs() < 1e-4);
        let lens_to = self.glide.map_or(0.0, |g| lens_at(g.share()));
        self.v != 0.0 || !eased || self.glide.is_some_and(|g| g.v != 0.0) || (self.lens - lens_to).abs() > 1e-4
    }

    /// A drag of `dx`, `dy` points with the left button: look.
    pub fn look(&mut self, dx: f32, dy: f32) {
        if let Some(g) = &mut self.glide {
            g.look(dx * LOOK_K, dy * LOOK_K);
            return;
        }
        self.v = 0.0;
        self.want.yaw += dx * LOOK_K;
        self.want.pitch = (self.want.pitch + dy * LOOK_K).clamp(-POLE, POLE);
    }

    /// A drag with the right button: pan on the level (in the corner: come down).
    pub fn pan(&mut self, dx: f32, dy: f32) {
        if let Some(g) = &mut self.glide {
            g.v = g.v.min(-6.0);
            return;
        }
        self.v = 0.0;
        let (right, fwd) = self.want.flat();
        let (f, s) = (dy * PAN_K, -dx * PAN_K);
        let mut p = self.want.pos;
        for i in [0, 2] {
            p[i] += fwd[i] * f + right[i] * s;
        }
        self.want.pos = self.kept(p);
        self.travelled = 0.0;
    }

    /// The wheel: `px` pixels (positive: out, as a wheel scrolled down) along the ray `ray`
    /// under the pointer.
    pub fn wheel(&mut self, px: f32, ray: [f32; 3]) {
        let impulse = -px * WHEEL_K;
        if let Some(g) = &mut self.glide {
            g.v = (g.v - impulse).clamp(-VMAX, VMAX);
            return;
        }
        if impulse > 0.0 {
            // In: a new travel along the ray (the way back starts here if it was at rest).
            if self.v <= 0.0 {
                self.dir = ray;
            }
            self.v = (self.v.max(0.0) + impulse).min(VMAX);
        } else if self.travelled > 0.01 || self.v > 0.0 {
            // Out: back the way it came.
            self.v = (self.v + impulse).max(-VMAX);
        } else {
            // Out, nowhere further back: up to the corner.
            let mut g = self.start_glide();
            g.v = (-impulse).min(VMAX);
            self.glide = Some(g);
        }
    }

    fn start_glide(&self) -> Glide {
        let from = self.shown;
        let c = pick_corner(&self.room, &from);
        let to = corner_pose(&self.room, c);
        let d = [0, 1, 2].map(|i| to.pos[i] - from.pos[i]);
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(0.5);
        Glide { from, to, len, s: 0.0, v: 0.0, off: [0.0, 0.0] }
    }

    /// `p` kept within [`FREE_R`] of the piano, between eye height and [`FREE_TOP`], and out
    /// of the piano.
    pub fn kept(&self, p: [f32; 3]) -> [f32; 3] {
        let flat = (p[0] * p[0] + p[2] * p[2]).sqrt();
        let k = if flat > FREE_R { FREE_R / flat } else { 1.0 };
        let mut q = [p[0] * k, p[1].clamp(0.7, FREE_TOP), p[2] * k];
        let (hx, hz, zc, top) = KEEP_OUT;
        if q[1] < top && q[0].abs() < hx && (q[2] - zc).abs() < hz {
            // Out by the nearest side (or over the top when nearer).
            let outs = [(hx - q[0].abs(), 0), (hz - (q[2] - zc).abs(), 2), (top - q[1], 1)];
            let (_, axis) = outs.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((0.0, 2));
            match axis {
                0 => q[0] = hx.copysign(q[0]),
                1 => q[1] = top,
                _ => q[2] = zc + hz.copysign(q[2] - zc),
            }
        }
        q
    }

    /// Advances what is under way by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        if self.v != 0.0 {
            let mut step = self.v * dt;
            if step < 0.0 {
                step = step.max(-self.travelled);
            }
            let p = self.want.pos;
            let q = self.kept([0, 1, 2].map(|i| p[i] + self.dir[i] * step));
            let moved = (0..3).map(|i| (q[i] - p[i]).powi(2)).sum::<f32>().sqrt();
            self.want.pos = q;
            self.travelled = (self.travelled + moved * step.signum()).max(0.0);
            self.v *= (-dt / TAU).exp();
            // Back where it started, still going: the rest of the push goes up to the corner.
            if self.v < 0.0 && self.travelled <= 0.0 {
                let push = -self.v;
                self.v = 0.0;
                self.shown = self.want;
                let mut g = self.start_glide();
                g.v = push;
                self.glide = Some(g);
            }
            if self.v.abs() < 0.01 || moved < 1e-6 && self.v > 0.0 {
                self.v = 0.0;
            }
        }
        let k = 1.0 - (-dt / LOOK_TAU).exp();
        let (s, w) = (&mut self.shown, &self.want);
        let yaw = near_turn(w.yaw, s.yaw);
        s.yaw += (yaw - s.yaw) * k;
        s.pitch += (w.pitch - s.pitch) * k;
        for i in 0..3 {
            s.pos[i] += (w.pos[i] - s.pos[i]) * k;
        }
        if (s.yaw - yaw).abs() < 1e-4 && (s.pitch - w.pitch).abs() < 1e-4 && (0..3).all(|i| (s.pos[i] - w.pos[i]).abs() < 1e-4) {
            *s = Pose { yaw, ..*w };
            self.want.yaw = yaw;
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
                let from = g.from;
                self.glide = None;
                self.lens = 0.0;
                self.shown = from;
                self.want = from;
                self.travelled = 0.0;
            }
        } else if self.lens > 0.0 {
            self.lens = 0.0;
        }
    }

    /// The view and projection (column-major), at `aspect`.
    pub fn view_proj(&self, aspect: f32) -> [f32; 16] {
        let p = self.pose();
        let proj = crate::ui::object3d::camera::perspective(self.fov(aspect).to_radians(), aspect, 0.03, 40.0);
        crate::ui::object3d::camera::mul(&proj, &view(&p))
    }

    /// The ray through the point (`nx`, `ny`) of the view (−1 … 1, y up) at `aspect`.
    pub fn ray(&self, nx: f32, ny: f32, aspect: f32) -> ([f32; 3], [f32; 3]) {
        let p = self.pose();
        let (r, u, f) = basis(&p);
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
