//! Timeline automation of a track's instrument parameters (tangents fork addition; not upstream).
//!
//! Upstream automation lanes address insert slots only (`AutoParam::Plugin { slot, param }`); the
//! instrument had no lanes. Rather than add a variant to the session schema (which lives in the
//! shared `craft-scraft-format` crate), an instrument lane is an `AutoParam::Plugin` lane on a
//! reserved slot, [`INSTRUMENT_LANE_SLOT`], past the ten insert slots and next to the trim lane's
//! `u8::MAX`. Old sessions load unchanged, sessions with instrument lanes load in upstream builds
//! (which ignore the lane, as they do any lane of an empty slot), and the session format version
//! stays 1. Its text id is `plugin:254:<param>`, which `AutoParam::parse` already reads.
//!
//! Lanes are read like insert lanes (see `strip::apply_params`): once per processing block, at
//! the block's first sample, while the track's automation mode reads; the first lane of a
//! parameter with points overrides the instrument's stored value (the knob), which comes back
//! when the lane is emptied. A lane on a parameter missing from the instrument's stored map (a
//! hosted instrument keeps its values in its own state; `track.new` stores none) is sent to the
//! plugin all the same.

use super::strip::PluginSlot;
use super::{AutoParam, Samples, Track};
use soundcraft_model::{AutomationLane, Insert};

/// The `AutoParam::Plugin` slot that addresses a track's instrument (insert slots are 0..10;
/// `u8::MAX` is the trim lane).
pub const INSTRUMENT_LANE_SLOT: u8 = 254;

/// The lane parameter for instrument parameter `id`.
pub fn instrument_param(id: &str) -> AutoParam {
    AutoParam::Plugin { slot: INSTRUMENT_LANE_SLOT, param: id.to_string() }
}

/// The instrument parameter an automation lane controls, if it is an instrument lane.
pub fn instrument_lane_param(p: &AutoParam) -> Option<&str> {
    match p {
        AutoParam::Plugin { slot: INSTRUMENT_LANE_SLOT, param } => Some(param.as_str()),
        _ => None,
    }
}

/// The lane that drives instrument parameter `id` during playback, as the mixer picks it: the
/// track's first lane for the parameter, when it has points and the automation mode reads.
pub fn driving_lane<'a>(t: &'a Track, id: &str) -> Option<&'a AutomationLane> {
    if !t.mixer.automation_mode.reads() {
        return None;
    }
    t.automation.iter().find(|l| instrument_lane_param(&l.param) == Some(id)).filter(|l| !l.points.is_empty())
}

/// What instrument parameter `id` is at timeline position `at`: the driving lane's value, else
/// the stored value. `None` when neither exists (the plugin's own value applies).
pub fn instrument_value(t: &Track, id: &str, at: Samples) -> Option<f32> {
    let stored = t.instrument.as_ref().and_then(|i| i.params.get(id).copied());
    match driving_lane(t, id) {
        Some(l) => Some(l.value_at(at, stored.unwrap_or(0.0))),
        None => stored,
    }
}

/// Sends the lanes in `order` (indexes into `lanes`, one per parameter, as `apply_params` keeps
/// them) whose parameter is not in the slot's stored map (the instrument's or a hosted insert's), when
/// their value changed. Values sent are remembered by lane index in `slot.unmapped`, which keeps
/// its allocation.
pub(crate) fn apply_unmapped(slot: &mut PluginSlot, ins: &Insert, lanes: &[AutomationLane], order: &[usize], pos: Samples) {
    let mut k = 0usize;
    for &j in order {
        let Some(l) = lanes.get(j) else { continue };
        let AutoParam::Plugin { param, .. } = &l.param else { continue };
        if l.points.is_empty() || ins.params.contains_key(param) {
            continue;
        }
        let v = l.value_at(pos, 0.0);
        let same = slot.unmapped.get(k).is_some_and(|&(lane, bits)| lane == j && bits == v.to_bits());
        if !same {
            slot.plugin.set_param(param, v);
            match slot.unmapped.get_mut(k) {
                Some(e) => *e = (j, v.to_bits()),
                None => slot.unmapped.push((j, v.to_bits())),
            }
        }
        k += 1;
    }
    slot.unmapped.truncate(k);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::INSTRUMENT_SLOT;
    use crate::strip::apply_params;
    use soundcraft_dsp::Plugin;
    use soundcraft_model::{ChannelFormat, Session, TrackKind};
    use std::sync::{Arc, Mutex};

    /// A stand-in for a hosted instrument: takes any parameter id and logs what it is sent.
    struct Hosted(Arc<Mutex<Vec<(String, f32)>>>);

    impl Plugin for Hosted {
        fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
            soundcraft_dsp::plugin_info("subtractive_synth").unwrap()
        }
        fn prepare(&mut self, _sr: f32, _mb: usize, _ch: usize) {}
        fn reset(&mut self) {}
        fn set_param(&mut self, id: &str, v: f32) -> bool {
            self.0.lock().unwrap().push((id.to_string(), v));
            true
        }
        fn param(&self, _id: &str) -> Option<f32> {
            None
        }
        fn process(&mut self, _io: &mut [Vec<f32>], _frames: usize) {}
    }

    #[test]
    fn hosted_instrument_lanes_reach_the_plugin_once_per_change() {
        let mut s = Session::default();
        let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
        let tr = s.track_mut(t).unwrap();
        // A hosted instrument keeps its values in its state: nothing stored but one parameter.
        let mut ins = Insert::new("vst3:test");
        ins.params.insert("7".into(), 0.5);
        tr.instrument = Some(ins.clone());
        let mut lane = AutomationLane::new(instrument_param("42"));
        lane.set_point(0, 0.0);
        lane.set_point(1000, 1.0);
        tr.automation.push(lane);
        // An insert slot's lane on the same id is not the instrument's.
        let mut other = AutomationLane::new(AutoParam::Plugin { slot: 0, param: "42".into() });
        other.set_point(0, 9.0);
        tr.automation.push(other);
        let sent = Arc::new(Mutex::new(Vec::new()));
        let mut slot = PluginSlot::test_instance("vst3:test".into(), 2, Box::new(Hosted(Arc::clone(&sent))));
        for pos in [0, 0, 500, 500, 2000] {
            apply_params(&mut slot, &ins, tr, INSTRUMENT_SLOT, pos, crate::Mods::default());
        }
        let got = sent.lock().unwrap().clone();
        let want: Vec<(String, f32)> = [("7", 0.5), ("42", 0.0), ("42", 0.5), ("42", 1.0)].iter().map(|(k, v)| (k.to_string(), *v)).collect();
        assert_eq!(got, want, "the stored value once, the lane at each new value");
        assert_eq!(instrument_value(tr, "42", 500), Some(0.5));
        assert_eq!(instrument_value(tr, "7", 500), Some(0.5));
        assert_eq!(instrument_value(tr, "8", 500), None, "neither stored nor automated");
    }
}
