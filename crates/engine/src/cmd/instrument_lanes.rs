//! Automation lanes on a track's instrument parameters (tangents fork addition; not upstream).
//!
//! The automation commands (`automation.set_point`, `automation.write_range`,
//! `automation.clear`, ...) take `instrument:<param>` as the lane's `param`, an
//! `AutoParam::Plugin` lane on the reserved slot `soundcraft_mix::INSTRUMENT_LANE_SLOT` (its
//! long form `plugin:254:<param>` works too). A point on a built-in instrument's lane is clamped
//! into the parameter's range, unknown parameters are errors, and the parameter's value is stored
//! in the instrument's map (its default when it had none), so the knob's value comes back when
//! the lane is cleared. A hosted instrument's parameter ids are not checked.
//!
//! A drum track's variance lanes (`variance:intensity`, `variance:predict`; see
//! `soundcraft_mix::Variance`) go through here too: an `AutoParam::Plugin` lane on the reserved
//! slot `soundcraft_mix::VARIANCE_LANE_SLOT`, values 0 to 1.

use super::bad;
use crate::Result;
use soundcraft_model::{AutoParam, Track};

/// `instrument:<param>` as an instrument lane; anything else as `AutoParam::parse` reads it.
pub(crate) fn parse(s: &str) -> Option<AutoParam> {
    if let Some(which) = s.trim().strip_prefix("variance:") {
        return [soundcraft_mix::VARIANCE_INTENSITY, soundcraft_mix::VARIANCE_PREDICT]
            .contains(&which.trim())
            .then(|| soundcraft_mix::variance_param(which.trim()));
    }
    match s.trim().strip_prefix("instrument:") {
        Some(id) if !id.trim().is_empty() => Some(soundcraft_mix::instrument_param(id.trim())),
        _ => AutoParam::parse(s),
    }
}

/// The stored value of an instrument parameter: the instrument's map, else a built-in's default.
pub(crate) fn stored(tr: &Track, id: &str) -> f32 {
    let Some(ins) = tr.instrument.as_ref() else { return 0.0 };
    ins.params.get(id).copied().or_else(|| soundcraft_dsp::plugin_info(&ins.plugin).and_then(|i| i.param(id)).map(|p| p.default)).unwrap_or(0.0)
}

/// Checks a value for `param` on `tr` before it is written: `Ok(None)` when `param` is not an
/// instrument lane, else the value as it will be written (clamped for a built-in instrument).
pub(crate) fn check(tr: &Track, param: &AutoParam, v: f32, cmd: &str) -> Result<Option<f32>> {
    if soundcraft_mix::variance_lane_param(param).is_some() {
        return Ok(Some(if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }));
    }
    let Some(id) = soundcraft_mix::instrument_lane_param(param) else { return Ok(None) };
    let ins = tr.instrument.as_ref().ok_or_else(|| bad(cmd, format!("track `{}` has no instrument to automate", tr.name)))?;
    match soundcraft_dsp::plugin_info(&ins.plugin) {
        Some(info) => {
            let pi = info.param(id).ok_or_else(|| bad(cmd, format!("`{}` has no parameter `{id}`", info.id)))?;
            Ok(Some(pi.clamp(v)))
        }
        None => Ok(Some(v)),
    }
}

/// Stores a built-in instrument parameter that is about to get a lane in the instrument's map
/// (at its default), so clearing the lane brings the knob's value back.
pub(crate) fn keep_stored(tr: &mut Track, param: &AutoParam) {
    let Some(id) = soundcraft_mix::instrument_lane_param(param) else { return };
    let Some(ins) = tr.instrument.as_mut() else { return };
    if let Some(pi) = soundcraft_dsp::plugin_info(&ins.plugin).and_then(|i| i.param(id)) {
        ins.params.entry(id.to_string()).or_insert(pi.default);
    }
}

#[cfg(test)]
mod tests {
    use crate::Engine;
    use serde_json::json;
    use soundcraft_midi::{Note, Sequence};
    use soundcraft_model::{AutoParam, Clip, TrackId};
    use soundcraft_time::{Range, TICKS_PER_QUARTER};

    fn synth(e: &mut Engine) -> TrackId {
        e.execute("track.new", &json!({"kind": "instrument"})).unwrap();
        let t = e.session().tracks.last().unwrap().id;
        let mut seq = Sequence::default();
        seq.notes.push(Note { pitch: 48, velocity: 100, release_velocity: 64, channel: 0, start: 0, length: 4 * TICKS_PER_QUARTER });
        let s = e.session_mut();
        let cid = s.new_clip_id();
        crate::edit::place_clip(s, t, Clip::midi(cid, "held", 0, 48_000 * 2, seq));
        t
    }

    fn points(e: &Engine, t: TrackId, id: &str) -> Vec<(i64, f32)> {
        let lane = e.session().track(t).and_then(|tr| tr.lane(&soundcraft_mix::instrument_param(id)).cloned());
        lane.map(|l| l.points.iter().map(|p| (p.at, p.value)).collect()).unwrap_or_default()
    }

    fn render(e: &Engine) -> Vec<Vec<f32>> {
        soundcraft_mix::render_range(e.session(), Range::new(0, 48_000 * 2), 1024)
    }

    #[test]
    fn instrument_lanes_are_written_checked_undone_and_cleared_like_insert_lanes() {
        let mut e = Engine::default();
        let t = synth(&mut e);
        let before = render(&e);
        e.execute("automation.set_point", &json!({"track": t.0, "param": "instrument:cutoff", "at": 0, "value": 100})).unwrap();
        let r = e.execute("automation.set_point", &json!({"track": t.0, "param": "instrument:cutoff", "at": 96_000, "value": 1.0e9})).unwrap();
        assert_eq!(r["value"], 20_000.0, "clamped into the parameter's range");
        // The long form names the same lane.
        e.execute("automation.set_point", &json!({"track": t.0, "param": "plugin:254:cutoff", "at": 48_000, "value": 1000})).unwrap();
        assert_eq!(points(&e, t, "cutoff"), vec![(0, 100.0), (48_000, 1000.0), (96_000, 20_000.0)]);
        let ins = e.session().track(t).and_then(|tr| tr.instrument.clone()).unwrap();
        assert_eq!(ins.params.get("cutoff"), Some(&2000.0), "the knob's value is kept beside the lane");
        assert_ne!(render(&e), before, "the lane changes the sound");
        // Refused: an unknown parameter, a track without an instrument; nothing recorded.
        let rev = e.revision;
        assert!(e.execute("automation.set_point", &json!({"track": t.0, "param": "instrument:nope", "at": 0, "value": 1})).is_err());
        e.execute("track.new", &json!({"kind": "audio"})).unwrap();
        let audio = e.session().tracks.last().unwrap().id;
        let rev2 = e.revision;
        assert!(e.execute("automation.set_point", &json!({"track": audio.0, "param": "instrument:cutoff", "at": 0, "value": 1})).is_err());
        assert_eq!(e.revision, rev2);
        assert!(rev2 > rev);
        e.execute("edit.undo", &json!({})).unwrap();
        // Undo and redo, one point at a time.
        e.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(points(&e, t, "cutoff").len(), 2);
        e.execute("edit.redo", &json!({})).unwrap();
        assert_eq!(points(&e, t, "cutoff").len(), 3);
        // Delete one point (a one-sample clear, as the editors do), then the whole lane.
        e.execute("automation.clear", &json!({"track": t.0, "param": "instrument:cutoff", "start": 48_000, "end": 48_001})).unwrap();
        assert_eq!(points(&e, t, "cutoff"), vec![(0, 100.0), (96_000, 20_000.0)]);
        e.execute("automation.clear", &json!({"track": t.0, "param": "instrument:cutoff"})).unwrap();
        assert!(points(&e, t, "cutoff").is_empty());
        assert_eq!(render(&e), before, "an emptied lane hands the parameter back to the knob");
        // Write to current fills the range with the knob's value.
        e.execute("mix.instrument_param", &json!({"track": t.0, "param": "cutoff", "value": 700})).unwrap();
        e.execute("automation.write_range", &json!({"track": t.0, "param": "instrument:resonance", "start": 1000, "end": 2000, "value": 80}))
            .unwrap();
        let reso = points(&e, t, "resonance");
        assert!(reso.contains(&(999, 20.0)) && reso.contains(&(1000, 80.0)), "the curve before the range is the stored value: {reso:?}");
    }

    #[test]
    fn instrument_lanes_survive_save_and_open_in_the_upstream_schema() {
        let mut e = Engine::default();
        let t = synth(&mut e);
        for (at, v) in [(0, 150.0), (96_000, 9000.0)] {
            e.execute("automation.set_point", &json!({"track": t.0, "param": "instrument:cutoff", "at": at, "value": v})).unwrap();
        }
        e.execute("automation.set_point", &json!({"track": t.0, "param": "volume", "at": 0, "value": -3})).unwrap();
        let dir = std::env::temp_dir().join(format!("sc-instrument-lanes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lanes.scraft");
        e.execute("session.save_copy", &json!({"path": path.to_str().unwrap(), "replace": true})).unwrap();
        let mut o = Engine::default();
        o.execute("session.open", &json!({"path": path.to_str().unwrap()})).unwrap();
        let tr = o.session().tracks.iter().find(|x| x.instrument.is_some()).unwrap();
        assert_eq!(tr.automation, e.session().track(t).unwrap().automation, "lanes reopen equal");
        assert!(tr.lane(&AutoParam::Plugin { slot: 254, param: "cutoff".into() }).is_some(), "an ordinary plugin lane on the reserved slot");
        assert_eq!(render(&o), render(&e), "and sound the same");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn variance_lanes_are_written_clamped_and_leave_the_sound_alone() {
        let mut e = Engine::default();
        let t = synth(&mut e);
        let before = render(&e);
        let r = e.execute("automation.set_point", &json!({"track": t.0, "param": "variance:intensity", "at": 0, "value": 1.5})).unwrap();
        assert_eq!(r["value"], 1.0, "clamped to 0..1");
        e.execute("automation.set_point", &json!({"track": t.0, "param": "variance:predict", "at": 48_000, "value": 0.25})).unwrap();
        let tr = e.session().track(t).unwrap();
        assert_eq!(soundcraft_mix::variance_lane(tr, "intensity").map(|l| l.points.len()), Some(1));
        assert_eq!(soundcraft_mix::variance_lane(tr, "predict").map(|l| l.points[0].value), Some(0.25));
        assert!(e.execute("automation.set_point", &json!({"track": t.0, "param": "variance:nope", "at": 0, "value": 1})).is_err());
        assert_eq!(render(&e), before, "no variance on: the lanes alone change nothing");
        e.execute("automation.clear", &json!({"track": t.0, "param": "variance:intensity", "start": 0, "end": 1_000_000})).unwrap();
        assert!(soundcraft_mix::variance_lane(e.session().track(t).unwrap(), "intensity").is_none());
    }
}
