//! The star: one small, very bright light, fixed in the room above the window's left, out of
//! sight. Each dome of the bug mirrors it somewhere; where that is, and how squarely one of the
//! dome's flatter faces meets it, is worked out here for the glow drawn over the bug
//! (`bug.wgsl`). Mostly it is a hot streak; now and then, as the bug turns, a face catches it
//! whole and burns out.

use super::model::{SHELL, SHELL_AT, SKULL, SKULL_AT};
use crate::ui::object3d::camera::{apply, mul};

type V3 = [f32; 3];
type Mat = [f32; 16];

/// Toward the star.
pub const TOWARD: V3 = [-0.52, 0.80, -0.30];
/// The faces that catch it, for the shell and the head (which way they look, in the dome's own
/// space: up the back's two sides; the brow).
const SHELL_FACES: [V3; 2] = [[-0.50, 0.84, 0.20], [0.50, 0.84, 0.20]];
const HEAD_FACES: [V3; 2] = [[-0.35, 0.85, 0.40], [0.35, 0.85, 0.40]];
/// A face burns out within the first of these angles (radians) of the star, not at all past the second.
const FULL: f32 = 0.07;
const NONE: f32 = 0.36;

/// The star on one dome: where it is mirrored (the room's space), and how squarely it is caught, 0 … 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hot {
    pub at: V3,
    pub caught: f32,
    /// Whether it is mirrored toward the eye at all, 0 … 1.
    pub seen: f32,
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-9);
    a.map(|x| x / l)
}
fn smooth(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// `v` in the space `m` places (its turn undone, any scale left out).
fn turned_back(m: &Mat, v: V3) -> V3 {
    unit(std::array::from_fn(|c| m[c * 4] * v[0] + m[c * 4 + 1] * v[1] + m[c * 4 + 2] * v[2]))
}

/// The star on a dome of half axes `half` about `mid`, placed by `m`, seen from `eye`.
fn on_dome(m: &Mat, half: V3, mid: V3, faces: [V3; 2], eye: V3) -> Hot {
    let star = unit(TOWARD);
    let mut at = apply(m, [mid[0], mid[1] + half[1], mid[2]]);
    let mut n = [0.0, 1.0, 0.0];
    // The spot whose normal halves the way to the eye and to the star: found from a guess, twice.
    for _ in 0..3 {
        let v = unit(std::array::from_fn(|k| eye[k] - at[k]));
        n = turned_back(m, unit(std::array::from_fn(|k| v[k] + star[k])));
        let long: V3 = std::array::from_fn(|k| half[k] * n[k]);
        let l = dot(long, long).sqrt().max(1e-9);
        at = apply(m, std::array::from_fn(|k| mid[k] + half[k] * long[k] / l));
    }
    // The dome ends at its rim: the star sinks there.
    let seen = smooth(n[1] / 0.15);
    let off = faces.iter().map(|f| dot(unit(*f), n).clamp(-1.0, 1.0).acos()).fold(f32::MAX, f32::min);
    Hot { at, caught: seen * smooth((NONE - off) / (NONE - FULL)), seen }
}

/// The star on the shell and on the head (their parts' matrices `bones`, all placed by `model`).
pub fn hot(model: &Mat, bones: &[Mat], eye: V3) -> [Hot; 2] {
    [
        on_dome(&mul(model, &bones[0]), SHELL, SHELL_AT, SHELL_FACES, eye),
        on_dome(&mul(model, &bones[super::model::HEAD]), SKULL, SKULL_AT, HEAD_FACES, eye),
    ]
}
