//! The roll mod "mechanical": a player-piano roll mechanism let into the upright's upper panel.
//!
//! A framed opening ([`OPEN_W`] × [`OPEN_H`]) in the panel, a dark spool box behind it; inside,
//! the supply spool at the top with the paper wound on it (flanges at both ends), the paper
//! running down over the brass tracker bar (a row of small holes, two thirds of the way down)
//! onto the take-up spool; at the right a small drive (two wheels and a chain). Built in the
//! panel's own frame ([`Frame`]: across, up the leaning panel, out of it), once.
//!
//! The paper is a lit solid in every mix of the piano's sliders; its perforations are drawn by
//! the shader from the frame's marks (see `room.wgsl`, `fs_solid`, material `Paper`): each a slot
//! across the paper by its pitch ([`paper_x`]) and along its path ([`bar_s`] the tracker bar)
//! by its time. The paper's vertices carry how far along its path they are (in their key: see
//! [`path_key`]); the spools' spokes and the drive's wheels turn with the paper (their lines are
//! tagged, see `scene::Kind::Spoke`).

use super::scene::{Kind, Mat, Seg, Solids, Vertex};
use super::upright;

type V = [f32; 3];

/// The opening (width, height), metres, and its middle's height on the panel.
pub const OPEN_W: f32 = 0.46;
pub const OPEN_H: f32 = 0.26;
pub const OPEN_Y: f32 = 1.06;
/// The spool box's depth behind the panel's front.
const DEPTH: f32 = 0.15;
/// The frame's moulding: its width and how proud of the panel it stands.
const MOULD: (f32, f32) = (0.018, 0.008);

/// The paper's width and the width its 88 notes take (the rest its margins and the pedal's
/// track at its left edge).
pub const PAPER_W: f32 = 0.33;
pub const USABLE: f32 = 0.30;
/// The paper's speed while it moves, metres a second.
pub const SPEED: f32 = 0.04;
/// How long the paper runs on after the last sound, seconds.
pub const RUN_ON: f32 = 2.0;

/// The spools: (up, out) of the axis in the frame, the core's radius, the paper's on it.
pub const SUPPLY: (f32, f32, f32, f32) = (0.075, -0.075, 0.016, 0.032);
pub const TAKE_UP: (f32, f32, f32, f32) = (-0.088, -0.075, 0.02, 0.026);
/// The flanges' radius and where they stand across.
const FLANGE: (f32, f32) = (0.042, 0.172);
/// The tracker bar: its middle (up), half height, front (out), depth.
pub const BAR: (f32, f32, f32, f32) = (-0.034, 0.009, -0.030, 0.012);

/// The paper's path in the frame (up, out): off the supply spool's front, over the tracker
/// bar's top front edge, back down onto the take-up spool's front.
pub const PATH: [[f32; 2]; 3] = [[SUPPLY.0, SUPPLY.1 + SUPPLY.3], [BAR.0 + BAR.1 + 0.0005, BAR.2 + 0.0008], [TAKE_UP.0, TAKE_UP.1 + TAKE_UP.3]];

fn dist2(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// How far along the paper's path the tracker bar is (from the supply spool), and the path's
/// whole length.
pub fn bar_s() -> f32 {
    dist2(PATH[0], PATH[1])
}

pub fn path_len() -> f32 {
    dist2(PATH[0], PATH[1]) + dist2(PATH[1], PATH[2])
}

/// The lowest pitch and how many: the 88 keys from A0.
#[cfg(test)]
const LOWEST: f32 = 21.0;
/// The pedal's code among the marks, and its track's place across the paper.
pub const PEDAL: f32 = -1.0;
pub const PEDAL_X: f32 = -0.5 * PAPER_W + 0.007;

/// Where `pitch`'s perforations are across the paper (metres from its middle; the pedal at its
/// track): the 88 notes spread evenly over the usable width, low on the left. The shader's
/// `paper_x` is this (kept here to be tested).
#[cfg(test)]
pub fn paper_x(pitch: f32) -> f32 {
    if pitch < 0.0 {
        return PEDAL_X;
    }
    -0.5 * USABLE + (pitch - LOWEST + 0.5) * USABLE / 88.0
}

/// The upright's upper panel: its front's z at height `y` (it leans back a little).
pub fn panel_z(y: f32) -> f32 {
    let ([y0, z0], [y1, z1]) = (upright::PANEL_FOOT, upright::PANEL_TOP);
    z0 + (y - y0) * (z1 - z0) / (y1 - y0)
}

/// The panel's frame: its origin (the opening's middle on the panel's front), up along the
/// panel, out of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub o: V,
    pub up: V,
    pub out: V,
}

pub fn frame() -> Frame {
    let ([y0, z0], [y1, z1]) = (upright::PANEL_FOOT, upright::PANEL_TOP);
    let (dy, dz) = (y1 - y0, z1 - z0);
    let n = (dy * dy + dz * dz).sqrt();
    let up = [0.0, dy / n, dz / n];
    Frame { o: [0.0, OPEN_Y, panel_z(OPEN_Y)], up, out: [0.0, -up[2], up[1]] }
}

impl Frame {
    /// The point (across, up, out) in the room.
    pub fn at(&self, u: f32, v: f32, w: f32) -> V {
        [0, 1, 2].map(|i| self.o[i] + [1.0, 0.0, 0.0][i] * u + self.up[i] * v + self.out[i] * w)
    }

    fn dir(&self, u: f32, v: f32, w: f32) -> V {
        [0, 1, 2].map(|i| [1.0, 0.0, 0.0][i] * u + self.up[i] * v + self.out[i] * w)
    }
}

/// A paper vertex's key: how far along its path it is (−100 − millimetres; see `vs_solid`).
pub fn path_key(s: f32) -> f32 {
    -100.0 - s * 1000.0
}

struct Build<'a> {
    f: Frame,
    s: &'a mut Solids,
    l: &'a mut Vec<Seg>,
}

impl Build<'_> {
    fn line(&mut self, a: V, b: V, kind: Kind) {
        self.l.push(Seg { a, b, kind });
    }

    /// A box in the frame (across, up, out ranges), its edges as lines of `kind`.
    fn block(&mut self, u: [f32; 2], v: [f32; 2], w: [f32; 2], mat: Mat, kind: Option<Kind>) {
        let c: [V; 8] = std::array::from_fn(|i| self.f.at(u[i & 1], v[(i >> 1) & 1], w[(i >> 2) & 1]));
        upright::hexa_solid(self.s, c, mat, -1.0);
        if let Some(k) = kind {
            for (a, b) in upright::HEXA_EDGES {
                self.line(c[a], c[b], k);
            }
        }
    }

    /// A round solid along the across axis at (`v`, `w`), `u0 … u1`, radius `r`, its ends
    /// capped; its end circles as lines of `kind` and, `spokes` > 0, that many spokes on each
    /// end (lines tagged to turn with spool `which`).
    #[allow(clippy::too_many_arguments)]
    fn drum(&mut self, u: [f32; 2], v: f32, w: f32, r: f32, mat: Mat, kind: Option<Kind>, spokes: (usize, usize)) {
        let n = 28;
        let m = f32::from(mat as u8);
        let ring = |k: usize| {
            let a = k as f32 / n as f32 * std::f32::consts::TAU;
            (a.cos(), a.sin())
        };
        let base = self.s.vertices.len() as u32;
        for k in 0..=n {
            let (c, s) = ring(k % n);
            let nrm = self.f.dir(0.0, c, s);
            for uu in u {
                self.s.vertices.push(Vertex { pos: self.f.at(uu, v + r * c, w + r * s), normal: nrm, mat: m, key: -1.0 });
            }
        }
        for k in 0..n as u32 {
            let (a, b, c, d) = (base + 2 * k, base + 2 * k + 1, base + 2 * k + 2, base + 2 * k + 3);
            self.s.indices.extend([a, b, d, a, d, c]);
        }
        for (end, uu) in u.into_iter().enumerate() {
            let sign = if end == 0 { -1.0 } else { 1.0 };
            let centre = self.s.vertices.len() as u32;
            let nrm = [sign, 0.0, 0.0];
            self.s.vertices.push(Vertex { pos: self.f.at(uu, v, w), normal: nrm, mat: m, key: -1.0 });
            for k in 0..n {
                let (c, s) = ring(k);
                self.s.vertices.push(Vertex { pos: self.f.at(uu, v + r * c, w + r * s), normal: nrm, mat: m, key: -1.0 });
            }
            for k in 0..n as u32 {
                let (a, b) = (centre + 1 + k, centre + 1 + (k + 1) % n as u32);
                self.s.indices.extend([centre, a, b]);
            }
            if let Some(kind) = kind {
                for k in 0..n {
                    let ((c0, s0), (c1, s1)) = (ring(k), ring(k + 1));
                    self.line(self.f.at(uu, v + r * c0, w + r * s0), self.f.at(uu, v + r * c1, w + r * s1), kind);
                }
                let (count, which) = spokes;
                for k in 0..count {
                    let (c, s) = ring(k * n / count.max(1));
                    let p = self.f.at(uu + sign * 0.0006, v + 0.85 * r * c, w + 0.85 * r * s);
                    self.line(self.f.at(uu + sign * 0.0006, v, w), p, Kind::Spoke(which as u8));
                }
            }
        }
    }

    /// The paper: a strip along the path, across the paper's width, each vertex keyed with how
    /// far along the path it is.
    fn paper(&mut self) {
        let m = f32::from(Mat::Paper as u8);
        let half = 0.5 * PAPER_W;
        let mut s0 = 0.0;
        for seg in PATH.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let len = dist2(a, b);
            // The paper's face looks out of the panel, square to its run.
            let (dv, dw) = ((b[0] - a[0]) / len, (b[1] - a[1]) / len);
            let nrm = self.f.dir(0.0, -dw, dv);
            let nrm = if nrm[2] < 0.0 { nrm.map(|x| -x) } else { nrm };
            let steps = 8;
            let base = self.s.vertices.len() as u32;
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let (v, w) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
                for u in [-half, half] {
                    self.s.vertices.push(Vertex { pos: self.f.at(u, v, w), normal: nrm, mat: m, key: path_key(s0 + len * t) });
                }
            }
            for i in 0..steps as u32 {
                let (p, q) = (base + 2 * i, base + 2 * i + 2);
                self.s.indices.extend([p, p + 1, q + 1, p, q + 1, q]);
            }
            s0 += len;
        }
    }
}

/// The mechanism (with the panel cut open round it): solids into `s`, lines into `l`.
pub fn build(s: &mut Solids, l: &mut Vec<Seg>) {
    upright::upper_panel_open(s, l, 0.5 * OPEN_W, OPEN_Y - 0.5 * OPEN_H, OPEN_Y + 0.5 * OPEN_H);
    let mut b = Build { f: frame(), s, l };
    let (hw, hh) = (0.5 * OPEN_W, 0.5 * OPEN_H);
    let k = Some(Kind::Piano);
    // The moulded frame round the opening, proud of the panel.
    let (mw, mp) = MOULD;
    b.block([-hw - mw, hw + mw], [hh, hh + mw], [0.0, mp], Mat::WoodX, k);
    b.block([-hw - mw, hw + mw], [-hh - mw, -hh], [0.0, mp], Mat::WoodX, k);
    b.block([-hw - mw, -hw], [-hh, hh], [0.0, mp], Mat::WoodY, k);
    b.block([hw, hw + mw], [-hh, hh], [0.0, mp], Mat::WoodY, k);
    // The spool box behind (its walls from the panel's back to its depth).
    let t = 0.01;
    let back = -0.02;
    b.block([-hw, hw], [hh, hh + t], [-DEPTH, back], Mat::Recess, None);
    b.block([-hw, hw], [-hh - t, -hh], [-DEPTH, back], Mat::Recess, None);
    b.block([-hw - t, -hw], [-hh, hh], [-DEPTH, back], Mat::Recess, None);
    b.block([hw, hw + t], [-hh, hh], [-DEPTH, back], Mat::Recess, None);
    b.block([-hw, hw], [-hh, hh], [-DEPTH - t, -DEPTH], Mat::Recess, None);
    for (u, v) in [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)] {
        let (p, q) = (b.f.at(u, v, back), b.f.at(u, v, -DEPTH));
        b.line(p, q, Kind::Piano);
    }
    let corners = [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)];
    for i in 0..4 {
        let ((u0, v0), (u1, v1)) = (corners[i], corners[(i + 1) % 4]);
        let (p, q) = (b.f.at(u0, v0, -DEPTH), b.f.at(u1, v1, -DEPTH));
        b.line(p, q, Kind::Piano);
    }
    // The spools: a brass spindle, the paper wound on the core, a flange at each end.
    let (fr, fu) = FLANGE;
    for (i, (v, w, core, wound)) in [SUPPLY, TAKE_UP].into_iter().enumerate() {
        b.drum([-hw + 0.01, hw - 0.01], v, w, 0.004, Mat::Hardware, None, (0, i));
        b.drum([-fu + 0.003, fu - 0.003], v, w, core, Mat::Spool, None, (0, i));
        b.drum([-0.5 * PAPER_W, 0.5 * PAPER_W], v, w, wound, Mat::PaperRoll, None, (0, i));
        for u in [-fu, fu] {
            b.drum([u - 0.002, u + 0.002], v, w, fr, Mat::Spool, k, (3, i));
        }
    }
    b.paper();
    // The tracker bar: brass, a little wider than the paper (its holes are the shader's).
    let (bv, bh, bf, bd) = BAR;
    b.block([-0.185, 0.185], [bv - bh, bv + bh], [bf - bd, bf], Mat::Tracker, k);
    // The drive at the right: a wheel on each spool's axis and a chain between them.
    let du = [0.198, 0.206];
    b.drum(du, SUPPLY.0, SUPPLY.1, 0.022, Mat::Spool, k, (4, 0));
    b.drum(du, TAKE_UP.0, TAKE_UP.1, 0.018, Mat::Spool, k, (4, 1));
    for (r0, r1, side) in [(0.022, 0.018, 1.0f32), (0.022, 0.018, -1.0)] {
        let (w0, w1) = (SUPPLY.1 + side * r0, TAKE_UP.1 + side * r1);
        let c = [
            b.f.at(du[0] + 0.001, SUPPLY.0, w0),
            b.f.at(du[1] - 0.001, SUPPLY.0, w0),
            b.f.at(du[0] + 0.001, TAKE_UP.0, w1),
            b.f.at(du[1] - 0.001, TAKE_UP.0, w1),
        ];
        let thick = b.f.dir(0.0, 0.0, side * 0.002);
        let o = |p: V| [p[0] + thick[0], p[1] + thick[1], p[2] + thick[2]];
        let corners = [c[0], c[1], c[2], c[3], o(c[0]), o(c[1]), o(c[2]), o(c[3])];
        upright::hexa_solid(b.s, corners, Mat::Ebony, -1.0);
        b.line(c[0], c[2], Kind::Fine);
        b.line(o(c[1]), o(c[3]), Kind::Fine);
    }
}
