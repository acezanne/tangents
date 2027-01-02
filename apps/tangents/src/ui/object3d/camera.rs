//! The view of the object: a turntable (yaw about the upright axis, pitch about the screen's
//! horizontal, limited short of the poles), a distance zoomed on a log scale, and a pan in the
//! screen's plane. Spins carry on after the hand lets go and slow to a stop in finite time; the
//! zoom glides as the editors' does (two stages, see `model::zoom_glide`); a reset glides home.
//! Nothing moves unless one of those is under way: [`Camera::moving`] is false at rest.
//!
//! Matrices are column-major `[f32; 16]`, as WGSL reads them; depth runs 0..1 (wgpu).

use crate::model::project::Stand;
use crate::model::zoom_glide::{TAUS, rest};
use std::cell::Cell;
use std::time::{Duration, Instant};

pub const HOME_YAW: f32 = -0.5;
pub const HOME_PITCH: f32 = 0.38;
pub const HOME_DIST: f32 = 7.4;
pub const MIN_DIST: f32 = 3.2;
pub const MAX_DIST: f32 = 13.0;
/// Pitch stays this far inside ±90° (no flipping over the top).
pub const PITCH_LIMIT: f32 = 1.45;
/// The vertical field of view, radians.
pub const FOV_Y: f32 = 0.55;
/// Radians turned per point dragged.
pub const SPIN_PER_POINT: f32 = 0.0085;
/// A spin's slow-down: time constant (s) and finishing pace (rad/s), so it stops for sure.
const SPIN_TAU: f64 = 0.42;
const SPIN_FINISH: f32 = 0.18;
/// The fastest spin a flick gives, rad/s.
pub const MAX_SPIN: f32 = 12.0;
/// A release longer than this after the last move is a hold: no spin carries on.
const FLICK: Duration = Duration::from_millis(80);
/// The reset's glide home: time constant, s.
const HOME_TAU: f64 = 0.09;

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub pan: [f32; 2],
    /// The distance shown, the glide's aim and its target (natural logs).
    dist_ln: f64,
    aim_ln: f64,
    target_ln: f64,
    /// Spin speed (yaw, pitch), rad/s.
    pub vel: [f32; 2],
    dragging: bool,
    last_move: Option<Instant>,
    last_step: Option<Instant>,
    homing: bool,
    /// Where a reset goes: yaw, pitch.
    home: [f32; 2],
    /// The farthest a pan goes, across and up.
    pub reach: [f32; 2],
    /// The nearest and the farthest the eye comes.
    pub range: [f32; 2],
    /// How far off anything is still drawn.
    pub far: f32,
}

impl Default for Camera {
    fn default() -> Self {
        let d = f64::from(HOME_DIST).ln();
        Camera {
            yaw: HOME_YAW,
            pitch: HOME_PITCH,
            pan: [0.0, 0.0],
            dist_ln: d,
            aim_ln: d,
            target_ln: d,
            vel: [0.0, 0.0],
            dragging: false,
            last_move: None,
            last_step: None,
            homing: false,
            home: [HOME_YAW, HOME_PITCH],
            reach: [3.0, 3.0],
            range: [MIN_DIST, MAX_DIST],
            far: 60.0,
        }
    }
}

impl Camera {
    /// A view whose home is turned so.
    pub fn homed(yaw: f32, pitch: f32) -> Camera {
        Camera { yaw, pitch, home: [yaw, pitch], ..Camera::default() }
    }

    pub fn distance(&self) -> f32 {
        self.dist_ln.exp() as f32
    }

    /// The same view from `d` away, no glide under way.
    pub fn at_distance(self, d: f32) -> Camera {
        let ln = f64::from(d).ln();
        Camera { dist_ln: ln, aim_ln: ln, target_ln: ln, ..self }
    }

    /// How it stands (a zoom under way: where it goes).
    pub fn stand(&self) -> Stand {
        Stand { turn: [self.yaw, self.pitch], pan: self.pan, distance: self.target_ln.exp() as f32 }
    }

    /// The same view standing so, as far as it goes, nothing under way.
    pub fn standing(self, s: Stand) -> Camera {
        let [yaw, pitch] = s.turn;
        let pan = [0, 1].map(|k| s.pan[k].clamp(-self.reach[k], self.reach[k]));
        Camera { yaw, pitch: pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT), pan, ..self }.at_distance(s.distance.clamp(self.range[0], self.range[1]))
    }

    #[cfg(test)]
    pub fn target_distance(&self) -> f32 {
        self.target_ln.exp() as f32
    }

    /// The hand takes hold: any spin stops.
    pub fn press(&mut self) {
        self.vel = [0.0, 0.0];
        self.dragging = true;
        self.homing = false;
        self.last_move = None;
    }

    /// The hand moved `dx`, `dy` points while holding: the object turns with it.
    pub fn drag(&mut self, dx: f32, dy: f32, now: Instant) {
        let (a, b) = (dx * SPIN_PER_POINT, dy * SPIN_PER_POINT);
        self.yaw += a;
        self.pitch = (self.pitch + b).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        if let Some(t) = self.last_move {
            let dt = now.saturating_duration_since(t).as_secs_f32().clamp(0.004, 0.1);
            let v = [a / dt, b / dt];
            self.vel = [self.vel[0] * 0.35 + v[0] * 0.65, self.vel[1] * 0.35 + v[1] * 0.65];
            let speed = (self.vel[0] * self.vel[0] + self.vel[1] * self.vel[1]).sqrt();
            if speed > MAX_SPIN {
                self.vel = self.vel.map(|x| x * MAX_SPIN / speed);
            }
        }
        self.last_move = Some(now);
    }

    /// The hand lets go: a flick spins on, a hold stops.
    pub fn release(&mut self, now: Instant) {
        if self.last_move.is_none_or(|t| now.saturating_duration_since(t) > FLICK) {
            self.vel = [0.0, 0.0];
        }
        self.dragging = false;
        self.last_move = None;
        self.last_step = None;
    }

    /// Pans by `dx`, `dy` points, in a view `h` points tall: the object follows the hand.
    pub fn pan_by(&mut self, dx: f32, dy: f32, h: f32) {
        let per = 2.0 * self.distance() * (FOV_Y * 0.5).tan() / h.max(1.0);
        self.pan[0] = (self.pan[0] + dx * per).clamp(-self.reach[0], self.reach[0]);
        self.pan[1] = (self.pan[1] - dy * per).clamp(-self.reach[1], self.reach[1]);
        self.homing = false;
    }

    /// Zooms by `ln` (log units; positive: in, closer), gliding there.
    pub fn zoom(&mut self, ln: f64) {
        let [near, far] = self.range.map(|d| f64::from(d).ln());
        self.target_ln = (self.target_ln - ln).clamp(near, far);
    }

    /// Back to the first view, gliding.
    pub fn reset(&mut self) {
        self.vel = [0.0, 0.0];
        self.homing = true;
        self.target_ln = f64::from(HOME_DIST).ln();
        // The nearest turn of home: never more than half a turn back.
        let turns = ((self.yaw - self.home[0]) / std::f32::consts::TAU).round();
        self.yaw -= turns * std::f32::consts::TAU;
        self.last_step = None;
    }

    pub fn moving(&self) -> bool {
        !self.dragging && (self.vel != [0.0, 0.0] || self.homing) || self.target_ln != self.dist_ln
    }

    /// Advances what is under way to `now`.
    pub fn step(&mut self, now: Instant) {
        let dt = self.last_step.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f64().min(0.1));
        self.last_step = Some(now);
        if !self.dragging {
            self.coast(dt);
        }
        // The zoom: the aim eases to the target, the distance shown to the aim.
        self.aim_ln = self.target_ln - rest(self.target_ln - self.aim_ln, dt, TAUS[0]);
        self.dist_ln = self.aim_ln - rest(self.aim_ln - self.dist_ln, dt, TAUS[1]);
        if self.homing {
            let home = |x: f32, h: f32| h + rest(f64::from(x - h), dt, HOME_TAU) as f32;
            let [yaw, pitch] = self.home;
            self.yaw = home(self.yaw, yaw);
            self.pitch = home(self.pitch, pitch);
            self.pan = [home(self.pan[0], 0.0), home(self.pan[1], 0.0)];
            self.homing = self.yaw != yaw || self.pitch != pitch || self.pan != [0.0, 0.0];
        }
    }

    /// A spin carrying on, slowing.
    fn coast(&mut self, dt: f64) {
        let speed = (self.vel[0] * self.vel[0] + self.vel[1] * self.vel[1]).sqrt();
        if speed <= 0.0 {
            return;
        }
        let dt32 = dt as f32;
        self.yaw += self.vel[0] * dt32;
        let pitch = self.pitch + self.vel[1] * dt32;
        self.pitch = pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT);
        if self.pitch != pitch {
            self.vel[1] = 0.0;
        }
        let left = ((speed + SPIN_FINISH) * (-dt / SPIN_TAU).exp() as f32 - SPIN_FINISH).max(0.0);
        self.vel = if left > 0.0 { self.vel.map(|v| v * left / speed) } else { [0.0, 0.0] };
    }

    /// The object's placement: panned, pitched, turned.
    pub fn model(&self) -> [f32; 16] {
        mul(&translate(self.pan[0], self.pan[1], 0.0), &mul(&rot_x(self.pitch), &rot_y(self.yaw)))
    }

    /// Projection times view, for a view `aspect` wide per unit tall.
    pub fn view_proj(&self, aspect: f32) -> [f32; 16] {
        mul(&perspective(FOV_Y, aspect, 0.1, self.far), &translate(0.0, 0.0, -self.distance()))
    }

    /// Where the eye is (the view looks down −z at the origin).
    pub fn eye(&self) -> [f32; 3] {
        [0.0, 0.0, self.distance()]
    }
}

/// How a floating view stands, between the app (which keeps it with the project) and the view (whose
/// camera is its own).
#[derive(Debug, Default)]
pub struct Eye {
    /// Asked for: it is to stand so (none: at home) from the next frame.
    asked: Cell<Option<Option<Stand>>>,
    now: Cell<Option<Stand>>,
}

impl Eye {
    pub fn ask(&self, s: Option<Stand>) {
        self.asked.set(Some(s));
        self.now.set(s);
    }

    /// How the view stood at its last frame.
    pub fn now(&self) -> Option<Stand> {
        self.now.get()
    }

    /// A frame of the view whose camera is `cam` and which starts as `first`: what was asked for
    /// is done, and how it stands noted.
    pub fn frame(&self, cam: &mut Camera, first: Camera) {
        if let Some(s) = self.asked.take() {
            *cam = s.map_or(first, |s| first.standing(s));
        }
        self.now.set(Some(cam.stand()));
    }
}

pub fn identity() -> [f32; 16] {
    let mut m = [0.0; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m
}

pub fn mul(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    let mut m = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            m[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
        }
    }
    m
}

/// `m` applied to the point `p` (w = 1), divided through.
pub fn apply(m: &[f32; 16], p: [f32; 3]) -> [f32; 3] {
    let v = |r: usize| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r];
    let w = v(3);
    [v(0) / w, v(1) / w, v(2) / w]
}

pub fn translate(x: f32, y: f32, z: f32) -> [f32; 16] {
    let mut m = identity();
    m[12] = x;
    m[13] = y;
    m[14] = z;
    m
}

pub fn rot_x(a: f32) -> [f32; 16] {
    let (s, c) = a.sin_cos();
    let mut m = identity();
    m[5] = c;
    m[6] = s;
    m[9] = -s;
    m[10] = c;
    m
}

pub fn rot_y(a: f32) -> [f32; 16] {
    let (s, c) = a.sin_cos();
    let mut m = identity();
    m[0] = c;
    m[2] = -s;
    m[8] = s;
    m[10] = c;
    m
}

/// A right-handed perspective with depth 0 (near) to 1 (far).
pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> [f32; 16] {
    let f = 1.0 / (fov_y * 0.5).tan();
    let mut m = [0.0; 16];
    m[0] = f / aspect.max(1e-3);
    m[5] = f;
    m[10] = far / (near - far);
    m[11] = -1.0;
    m[14] = near * far / (near - far);
    m
}
