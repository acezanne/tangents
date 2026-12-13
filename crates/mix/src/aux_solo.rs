//! Main's aux solo (tangents fork; not upstream): the aux returns alone in main, the tracks'
//! dry signal taken out after their sends, so the returns keep being fed.
//!
//! **What decides it**, at every sample: a matrix connection on main's `ModParam::AuxSolo` (read
//! on the matrix's grid, as every modulated parameter is), else a lane on main's track with
//! points (on from a half), else the host's setting, carried by the modulation table
//! (`Modulation::aux_solo`). The lane is an `AutoParam::Plugin` lane on the reserved slot
//! [`AUX_SOLO_LANE_SLOT`] (see `instrument_automation` for why): the session format is unchanged.
//!
//! **Switching** fades the dry signal out or in over [`AUX_SOLO_RAMP_S`], a gain a sample, so
//! it does not click and renders the same at any block size. After a reset (a start, a new
//! render) it starts where it is set, without a fade.

use super::{AutoParam, Track};
use soundcraft_model::AutomationLane;

pub use super::modulation::AUX_SOLO_RAMP_S;

/// The `AutoParam::Plugin` slot of main's aux solo lane (insert slots are 0..10, variance 253,
/// the instrument 254, the trim lane 255).
pub const AUX_SOLO_LANE_SLOT: u8 = 252;
/// The aux solo lane's parameter.
pub const AUX_SOLO: &str = "aux_solo";

/// The lane parameter of the aux solo.
pub fn aux_solo_param() -> AutoParam {
    AutoParam::Plugin { slot: AUX_SOLO_LANE_SLOT, param: AUX_SOLO.to_string() }
}

/// Main's aux solo lane that plays, if any (it has points and the track's automation reads).
pub fn aux_solo_lane(t: &Track) -> Option<&AutomationLane> {
    if !t.mixer.automation_mode.reads() {
        return None;
    }
    t.automation
        .iter()
        .find(|l| matches!(&l.param, AutoParam::Plugin { slot: AUX_SOLO_LANE_SLOT, param } if param == AUX_SOLO))
        .filter(|l| !l.points.is_empty())
}

/// Where the aux solo is set to go over a piece: the matrix's value for the whole piece, else
/// the lane's at each sample, else the host's setting.
#[derive(Clone, Copy)]
pub(crate) enum Want<'a> {
    Fixed(bool),
    Lane(&'a AutomationLane, i64),
}

impl Want<'_> {
    fn at(&self, i: usize) -> bool {
        match *self {
            Want::Fixed(on) => on,
            Want::Lane(l, pos) => l.value_at(pos.saturating_add(i64::try_from(i).unwrap_or(i64::MAX)), 0.0) >= 0.5,
        }
    }

    /// Whether it is off from the piece's start to its end.
    pub(crate) fn off(&self, frames: usize) -> bool {
        match *self {
            Want::Fixed(on) => !on,
            Want::Lane(..) => (0..frames).all(|i| !self.at(i)),
        }
    }
}

/// The dry gain a sample at a time into `ramp`, from `dry` towards what `want` asks (0 on, 1
/// off) by `step` a sample; returns where it ends.
pub(crate) fn ramp(want: Want<'_>, mut dry: f32, step: f32, ramp: &mut [f32]) -> f32 {
    for (i, g) in ramp.iter_mut().enumerate() {
        let target = if want.at(i) { 0.0 } else { 1.0 };
        dry = if dry < target { (dry + step).min(target) } else { (dry - step).max(target) };
        *g = dry;
    }
    dry
}

/// Where the dry gain starts after a reset: at what `want` asks at the first sample.
pub(crate) fn start(want: Want<'_>) -> f32 {
    if want.at(0) { 0.0 } else { 1.0 }
}
