//! tangents fork: a track's gain, a level of its own under the fader (not upstream).
//!
//! What an audio track plays (a group: its channels' sum) is scaled by it before the track's
//! effects, its sends and its fader: 0 silence, 1 as it is, [`GAIN_MAX`] twice as loud, linear.
//!
//! **What decides it**, at every sample: a matrix connection on the track's `ModParam::Gain`
//! (from its value at the grid cell's first sample to that at its last), else a lane with points
//! on the reserved slot [`GAIN_LANE_SLOT`] (what an unrolled arrangement has, see `aux_solo` for
//! why such a slot), else the session's `track.gain.<track>` (none: 1).
//!
//! The gain heard goes towards that by at most 1 in [`GAIN_RAMP_S`], a step a sample, so a moved
//! slider and a curve's jump do not click, and it is the same at any block size. After a reset
//! (a start, a new render) it starts where it is set.

use super::strip::{Block, Strip};
use super::{AutoParam, MOD_STEP, Mods, Samples, Session, Track};
use soundcraft_model::{AutomationLane, TrackId, TrackKind};

/// The most it is: twice as loud.
pub const GAIN_MAX: f32 = 2.0;
/// How long the gain takes to move by 1, at least (seconds).
pub const GAIN_RAMP_S: f32 = 0.005;
/// The `AutoParam::Plugin` slot of a gain lane (252 is main's aux solo).
pub const GAIN_LANE_SLOT: u8 = 251;
const GAIN: &str = "gain";
const PREFIX: &str = "track.gain.";

/// The edit value holding track `id`'s gain.
pub fn gain_key(id: TrackId) -> String {
    format!("{PREFIX}{}", id.0)
}

/// The lane parameter of a track's gain.
pub fn gain_param() -> AutoParam {
    AutoParam::Plugin { slot: GAIN_LANE_SLOT, param: GAIN.to_string() }
}

/// Track `t`'s gain as set (1 unless it is). Read without formatting a key (the audio thread asks).
pub fn gain_set(s: &Session, t: TrackId) -> f32 {
    super::slides::edit_value(s, PREFIX, t).map_or(1.0, |v| v.clamp(0.0, GAIN_MAX))
}

fn lane(t: &Track) -> Option<&AutomationLane> {
    let reads = t.mixer.automation_mode.reads();
    t.automation
        .iter()
        .find(|l| matches!(&l.param, AutoParam::Plugin { slot: GAIN_LANE_SLOT, param } if param == GAIN))
        .filter(|l| reads && !l.points.is_empty())
}

enum Want<'a> {
    Fixed(f32),
    /// From `.1` at sample `.0` to `.2` at the grid cell's last.
    Ramp(Samples, f32, f32),
    Lane(&'a AutomationLane),
}

impl Want<'_> {
    fn at(&self, pos: Samples) -> f32 {
        let v = match *self {
            Want::Fixed(v) => v,
            Want::Ramp(cell, a, b) => a + (b - a) * (pos.saturating_sub(cell) as f32 / (MOD_STEP - 1) as f32).clamp(0.0, 1.0),
            Want::Lane(l) => l.value_at(pos, 1.0),
        };
        if v.is_finite() { v.clamp(0.0, GAIN_MAX) } else { 1.0 }
    }
}

/// Scales what `t` plays in `strip.buf` by its gain (`mods`: the track's own).
pub(crate) fn apply(s: &Session, t: &Track, strip: &mut Strip, blk: Block, mods: Mods<'_>, sample_rate: f32) {
    if !matches!(t.kind, TrackKind::Audio | TrackKind::Folder) {
        return;
    }
    let want = match (mods.gain(), lane(t)) {
        (Some((cell, a, b)), _) => Want::Ramp(cell, a, b),
        (None, Some(l)) => Want::Lane(l),
        (None, None) => Want::Fixed(gain_set(s, t.id)),
    };
    let from = if strip.gain.is_nan() { want.at(blk.pos) } else { strip.gain };
    if let Want::Fixed(v) = want
        && v == from
    {
        strip.gain = v;
        if v != 1.0 {
            strip.buf.iter_mut().for_each(|c| c.iter_mut().take(blk.frames).for_each(|x| *x *= v));
        }
        return;
    }
    let step = 1.0 / (GAIN_RAMP_S * sample_rate).max(1.0);
    let mut g = from;
    for i in 0..blk.frames {
        g += (want.at(blk.pos.saturating_add(i as i64)) - g).clamp(-step, step);
        for c in &mut strip.buf {
            if let Some(x) = c.get_mut(i) {
                *x *= g;
            }
        }
    }
    strip.gain = g;
}

#[cfg(test)]
mod tests;
