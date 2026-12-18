//! The roll mod "holographic": a level pane of glowing lines in two halves that meet at the
//! keyboard and never cover the keys. The front half starts at the keyboard's lower front edge
//! ([`FRONT`]: over the key slip, under the white keys' fronts) and runs out toward the player;
//! the back half starts at the red felt strip behind the keys ([`BACK`]) and runs back through
//! the piano. Both fade out with distance ([`fade`]); their lanes are the keys' ([`lane_x`]).
//!
//! Notes travel on one half (the panel's "notes move: out · in"): out, they are born at the
//! front edge and run toward the player; in, born at the felt and run back through the piano.
//! A playing file's notes are born at their onsets like any played. The other half (the
//! "extension") shows, while a file plays, its notes coming, each reaching the birth line at
//! its onset. Bar and beat lines cross the pane only while a file is there.
//!
//! A note is a flat, solid rectangle on the pane; with "note depth" up it rises into the shape
//! of its sound's envelope ([`env`]): struck, decaying (low notes ring longer), falling fast
//! once the damper lands (held on by the sustain pedal), a fine waveform ripple on top. Its far
//! end fades to "tail opacity" ([`tail_alpha`]). The felt over a sounding key takes the note's
//! colour. All drawn over everything (`room.wgsl`), what lies behind the piano dimmed
//! ([`behind`]). The shader's functions mirror the ones here, which are tested.

use super::scene;

/// How fast notes run along the pane, metres a second.
pub const SPEED: f32 = 0.3;
/// The fade's length: the pane's lines and its notes are 1/e as bright this far out, metres.
pub const FADE: f32 = 3.0;
/// How far out a note is kept (past it, it is too faint to see).
pub const REACH: f32 = 6.0 * FADE;
/// How far out bar and beat lines are drawn.
pub const LINE_REACH: f32 = 3.0 * FADE;
/// The felt strip behind the keys: its bottom, top, back and front.
pub const FELT: [f32; 4] = [scene::KEY_TOP - 0.004, scene::KEY_TOP + 0.014, scene::KEY_BACK - 0.006, scene::KEY_BACK];
/// The front half's birth line (height, z): the keyboard's lower front edge, over the key slip.
pub const FRONT: [f32; 2] = [scene::KEY_TOP - 0.022, super::upright::SLIP_FRONT];
/// The back half's birth line (height, z): the felt's top front edge.
pub const BACK: [f32; 2] = [FELT[1], FELT[3]];
/// The most notes and bar/beat lines a frame carries (see [`pack`]).
pub const MAX_NOTES: usize = 320;
pub const MAX_LINES: usize = 128;
/// The marks' vectors the lines take (four to a vector), before the notes (three each).
pub const LINE_VECS: usize = MAX_LINES / 4;
/// The most a note rises off the pane (the note depth slider at full), metres.
pub const NOTE_DEPTH: f32 = 0.06;
/// Segments along a note when it has depth (one when flat).
pub const SEGMENTS: u32 = 48;
/// The damper's fall after release (seconds, 1/e), and the lowest key without a damper.
pub const DAMPER: f32 = 0.1;
pub const UNDAMPED: u8 = 89;
/// Notes shorter than this keep full opacity; at [`TAIL_LONG`] and longer the tail fades fully.
#[cfg(test)]
pub const TAIL_SHORT: f32 = 0.5;
#[cfg(test)]
pub const TAIL_LONG: f32 = 1.0;

/// A half of the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    Front,
    Back,
}

impl Half {
    pub fn other(self) -> Half {
        match self {
            Half::Front => Half::Back,
            Half::Back => Half::Front,
        }
    }

    fn sign(self) -> f32 {
        match self {
            Half::Front => 1.0,
            Half::Back => -1.0,
        }
    }
}

/// How bright the pane and its notes are `d` metres out (1 at the birth line, falling steadily
/// to nothing). The shader's fade is this.
#[cfg(test)]
pub fn fade(d: f32) -> f32 {
    (-d.max(0.0) / FADE).exp()
}

/// The middle of `pitch`'s lane across the pane: its key's middle.
pub fn lane_x(pitch: u8) -> f32 {
    let (lo, hi) = scene::key_box(pitch);
    0.5 * (lo[0] + hi[0])
}

/// Half a key's width (its felt segment's).
pub fn key_half_w(pitch: u8) -> f32 {
    let (lo, hi) = scene::key_box(pitch);
    0.5 * (hi[0] - lo[0])
}

/// The point of `half` `x` across, `d` metres out from its birth line, `h` over it: the
/// shader's `half_at`.
#[cfg(test)]
pub fn at(half: Half, x: f32, d: f32, h: f32) -> [f32; 3] {
    match half {
        Half::Front => [x, FRONT[0] + h, FRONT[1] + d],
        Half::Back => [x, BACK[0] + h, BACK[1] - d],
    }
}

/// How much of what lies behind the piano shows at `dim` (the panel's "behind piano", 0 … 1):
/// all of it at 0, none at 1.
pub fn behind(dim: f32) -> f32 {
    1.0 - dim.clamp(0.0, 1.0)
}

/// A struck note's peak (0 … 1) from its velocity.
pub fn peak(velocity: u8) -> f32 {
    (f32::from(velocity.clamp(1, 127)) / 127.0).powf(0.8)
}

/// How long `pitch` rings (seconds to 1/e of its slow decay): low notes far longer.
pub fn ring(pitch: u8) -> f32 {
    6.0 * (-(f32::from(pitch) - 21.0) / 18.0).exp2()
}

/// How long a note is still heard after its release begins (seconds): the damper's fall, or
/// its own decay where there is no damper.
pub fn release(pitch: u8) -> f32 {
    if pitch >= UNDAMPED { (2.0 * ring(pitch)).min(1.5) } else { 4.0 * DAMPER }
}

/// The note's loudness `t` seconds after it was struck (0 … 1): a quick attack, a prompt then a
/// slow decay (a struck string), and from `sound` on (the key let go and no pedal holding it)
/// the damper's fall. The shader's `env` is this.
#[cfg(test)]
pub fn env(t: f32, pitch: u8, velocity: u8, sound: f32) -> f32 {
    let t = t.max(0.0);
    let slow = ring(pitch);
    let attack = 1.0 - (-t / 0.006).exp();
    let decay = 0.6 * (-t / (0.22 * slow)).exp() + 0.4 * (-t / slow).exp();
    let rel = if pitch >= UNDAMPED { 1.0 } else { (-(t - sound).max(0.0) / DAMPER).exp() };
    peak(velocity) * attack * decay * rel
}

/// The opacity at `u` along a note (0 at its end nearest the birth line, 1 at its far end), the
/// note `len` seconds long, at "tail opacity" `tail`: full at the near end, `tail` at the far
/// end of a long note; short notes stay full. The shader's `tail_alpha` is this.
#[cfg(test)]
pub fn tail_alpha(u: f32, len: f32, tail: f32) -> f32 {
    let k = ((len - TAIL_SHORT) / (TAIL_LONG - TAIL_SHORT)).clamp(0.0, 1.0);
    1.0 - (1.0 - tail.clamp(0.0, 1.0)) * k * u.clamp(0.0, 1.0)
}

/// A note on the pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub pitch: u8,
    /// sRGB 0 … 1.
    pub colour: [f32; 3],
    pub half: Half,
    /// Its onset's distance from the birth line (metres; below 0: past it).
    pub onset: f32,
    /// It runs away from the birth line (its newer part nearer it) or comes toward it.
    pub away: bool,
    /// Seconds the key was held (so far), and until its release begins (the pedal let go).
    pub held: f32,
    pub sound: f32,
    pub velocity: u8,
    /// Sounding now (the felt over its key lit).
    pub sounding: bool,
}

impl Note {
    /// Its distance from the birth line `t` seconds into it.
    pub fn d_at(&self, t: f32) -> f32 {
        self.onset + if self.away { -SPEED * t } else { SPEED * t }
    }

    /// How long it is drawn (seconds): the key's length, and with depth its release too.
    pub fn len(&self, depth: bool) -> f32 {
        if depth { self.held.max(self.sound + release(self.pitch)) } else { self.held }
    }

    /// The part of it on the pane (seconds into it, from … to): never nearer than the birth line.
    #[cfg(test)]
    pub fn shown(&self, depth: bool) -> Option<(f32, f32)> {
        let len = self.len(depth);
        let (a, b) = if self.away { (0.0, len.min(self.onset / SPEED)) } else { ((-self.onset / SPEED).max(0.0), len) };
        (b > a).then_some((a, b))
    }
}

/// A bar or beat line across the pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cross {
    pub half: Half,
    pub d: f32,
    pub bar: bool,
}

fn packed(c: [f32; 3]) -> f32 {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round();
    q(c[0]) * 65536.0 + q(c[1]) * 256.0 + q(c[2]) + 1.0
}

/// The marks the shader reads: [`LINE_VECS`] vectors of lines (each a signed distance: the
/// half's sign, 1000 more for a bar, 0 none), then three vectors a note (see `vs_holo_note`).
/// At most [`MAX_LINES`] and [`MAX_NOTES`].
pub fn pack(notes: &[Note], lines: &[Cross]) -> Vec<[f32; 4]> {
    let mut out = vec![[0.0; 4]; LINE_VECS];
    for (i, l) in lines.iter().take(MAX_LINES).enumerate() {
        out[i / 4][i % 4] = l.half.sign() * (l.d.max(0.0) + 0.001 + if l.bar { 1000.0 } else { 0.0 });
    }
    for n in notes.iter().take(MAX_NOTES) {
        let black = scene::is_black(n.pitch);
        let c = packed(n.colour);
        out.push([lane_x(n.pitch), n.onset, n.held, if black { -c } else { c }]);
        out.push([n.half.sign(), if n.away { -1.0 } else { 1.0 }, peak(n.velocity), ring(n.pitch)]);
        out.push([n.sound, if n.sounding { 1.0 } else { 0.0 }, key_half_w(n.pitch), f32::from(n.pitch)]);
    }
    out
}

/// How far out along the pane it can be grabbed, metres.
pub const GRAB_REACH: f32 = 4.0;

/// Where the ray from `o` along `d` meets `half`'s level (its z, and how far along the ray).
pub fn plane_hit(o: [f32; 3], d: [f32; 3], half: Half) -> Option<(f32, f32)> {
    let y = match half {
        Half::Front => FRONT[0],
        Half::Back => BACK[0],
    };
    if d[1].abs() < 1e-6 {
        return None;
    }
    let t = (y - o[1]) / d[1];
    (t > 0.0).then_some((o[2] + d[2] * t, t))
}

/// The half of the pane (of those shown) under the ray, within its lanes and [`GRAB_REACH`] of
/// its birth line, the nearer if both: the half and the z there.
pub fn pick(o: [f32; 3], d: [f32; 3], shows: impl Fn(Half) -> bool) -> Option<(Half, f32)> {
    [Half::Front, Half::Back]
        .into_iter()
        .filter(|h| shows(*h))
        .filter_map(|h| {
            let (z, t) = plane_hit(o, d, h)?;
            let x = o[0] + d[0] * t;
            let out = match h {
                Half::Front => z - FRONT[1],
                Half::Back => BACK[1] - z,
            };
            (x.abs() <= 0.5 * scene::BOARD_W + 0.02 && (0.0..=GRAB_REACH).contains(&out)).then_some((h, z, t))
        })
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(h, z, _)| (h, z))
}

/// The pane's time a drag of `dz` metres (along z) stands for, the notes travelling on
/// `travel`: dragged the way the notes run, time goes on; against it, back.
pub fn drag_time(travel: Half, dz: f32) -> f32 {
    travel.sign() * dz / SPEED
}
