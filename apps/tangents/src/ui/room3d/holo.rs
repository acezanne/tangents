//! The roll mod "holographic": a pane of glowing lines that starts at the keys' front edge and
//! runs away from the player, straight back through the piano and on, rising gently
//! ([`RISE_DEG`]), fading out with distance ([`fade`]: exponential, no hard end). Its lanes are the
//! keys' (each key's lane centred on it: [`lane_x`]), its strongest lines the octaves' (at
//! each C), its cross lines run with time.
//!
//! Notes stand on it as thin boxes: one played is born at the key line as it is struck and runs
//! away at [`SPEED`] (growing while held); a playing file's notes come from the distance and
//! reach the key line as they sound. Drawn over everything (see `room.wgsl`, `vs_pane`,
//! `vs_note`), what lies behind the piano dimmed as the panel's slider says ([`behind`]).

use super::scene;

/// How steeply the pane rises from the keys, degrees.
pub const RISE_DEG: f32 = 12.0;
/// How fast notes run along it, metres a second.
pub const SPEED: f32 = 0.3;
/// The fade's length: the pane's lines and its notes are 1/e as bright this far out, metres.
pub const FADE: f32 = 3.0;
/// How far out a note is kept (past it, it is too faint to see).
pub const REACH: f32 = 6.0 * FADE;
/// The pane's near edge: the keys' front, a hair over their tops.
pub const EDGE: [f32; 2] = [scene::KEY_TOP + 0.003, scene::KEY_FRONT];

/// How bright the pane and its notes are `d` metres out (1 at the keys, falling steadily to
/// nothing). The shader's fade (`holo_line`, `holo_face`) is this, kept here to be tested.
#[cfg(test)]
pub fn fade(d: f32) -> f32 {
    (-d.max(0.0) / FADE).exp()
}

/// The middle of `pitch`'s lane across the pane: its key's middle.
pub fn lane_x(pitch: u8) -> f32 {
    let (lo, hi) = scene::key_box(pitch);
    0.5 * (lo[0] + hi[0])
}

/// The point of the pane `x` across and `d` metres out from the keys (and `h` over it): the
/// shader's `pane_at`, kept here to be tested.
#[cfg(test)]
pub fn at(x: f32, d: f32, h: f32) -> [f32; 3] {
    let (s, c) = RISE_DEG.to_radians().sin_cos();
    [x, EDGE[0] + d * s + h * c, EDGE[1] - d * c + h * s]
}

/// How much of what lies behind the piano shows at `dim` (the panel's "behind piano", 0 … 1):
/// all of it at 0, none at 1.
pub fn behind(dim: f32) -> f32 {
    1.0 - dim.clamp(0.0, 1.0)
}
