//! How the mobile canvas is played: which moves of a finger or of the phone go to what, and their
//! calibration. The page works with these numbers (it turns moves into velocity, bend, filter and
//! the rest, see `page.html`), the app only keeps them, since the page's address changes with
//! every start and a browser keeps nothing across that. One set for all phones.
//!
//! Every setting is a number with a range here: a device cannot store anything else.

use serde_json::Value;
use std::collections::BTreeMap;

/// A setting: its name, its range, where it starts, and whether it is a whole number (a switch,
/// a choice).
struct Setting(&'static str, f64, f64, f64, bool);

/// What a tilt may drive, 0 to 6: nothing, velocity, filter, bend, vibrato, repeat, octaves.
const TILTS: f64 = 6.0;

const SETTINGS: &[Setting] = &[
    // The canvas: mirrored (the strip on the right, across counted from the right), octaves shown.
    Setting("flip", 0.0, 1.0, 0.0, true),
    Setting("octaves", 1.0, 5.0, 2.0, true),
    // Across a line: velocity, filter, repeat.
    Setting("xvel", 0.0, 1.0, 0.0, true),
    Setting("xfil", 0.0, 1.0, 0.0, true),
    Setting("xrep", 0.0, 1.0, 0.0, true),
    // The strip beside the lines: bend, filter, octaves.
    Setting("sbend", 0.0, 1.0, 0.0, true),
    Setting("sfil", 0.0, 1.0, 0.0, true),
    Setting("soct", 0.0, 1.0, 0.0, true),
    // Pressure: velocity, filter, vibrato.
    Setting("pvel", 0.0, 1.0, 0.0, true),
    Setting("pfil", 0.0, 1.0, 0.0, true),
    Setting("pvib", 0.0, 1.0, 0.0, true),
    // The phone tilted sideways, tilted forward and back, shaken (vibrato), knocked (velocity).
    Setting("tlr", 0.0, TILTS, 0.0, true),
    Setting("tfb", 0.0, TILTS, 0.0, true),
    Setting("shake", 0.0, 1.0, 0.0, true),
    Setting("knock", 0.0, 1.0, 0.0, true),
    // The softest and the loudest note.
    Setting("vlo", 1.0, 127.0, 30.0, true),
    Setting("vhi", 1.0, 127.0, 127.0, true),
    // A touch's size (px) soft and hard: as it lands, and held.
    Setting("on0", 0.0, 200.0, 8.0, false),
    Setting("on1", 0.0, 200.0, 24.0, false),
    Setting("hold0", 0.0, 200.0, 12.0, false),
    Setting("hold1", 0.0, 200.0, 36.0, false),
    // The pressure's curve (under 1: quick to rise) and smoothing (ms).
    Setting("curve", 0.3, 3.0, 1.0, false),
    Setting("smooth", 0.0, 200.0, 25.0, false),
    // The tilt's reach (degrees), and which way is up as the phone is held at rest.
    Setting("reach", 5.0, 80.0, 30.0, false),
    Setting("nx", -1.0, 1.0, 0.0, false),
    Setting("ny", -1.0, 1.0, 0.7, false),
    Setting("nz", -1.0, 1.0, 0.7, false),
    Setting("shakes", 0.1, 5.0, 1.0, false),
    Setting("knocks", 0.1, 5.0, 1.0, false),
    // The vibrato at its deepest (semitones), its speed (a second), the bend's reach (semitones).
    Setting("vdep", 0.05, 1.0, 0.4, false),
    Setting("vrate", 2.0, 10.0, 5.5, false),
    Setting("bend", 0.5, super::jam::BEND as f64, 2.0, false),
    // What fingers and phone do is written to a file (never on at a start).
    Setting(LOG, 0.0, 1.0, 0.0, true),
];

/// The event log's switch.
pub const LOG: &str = "log";

/// A device's `[[setting, value],…]`; none if any is not a setting with a number.
pub(super) fn parse(v: &Value) -> Option<Vec<(&'static str, f64)>> {
    v.as_array()?.iter().take(SETTINGS.len()).map(|p| checked(p[0].as_str()?, p[1].as_f64()?)).collect()
}

fn checked(name: &str, v: f64) -> Option<(&'static str, f64)> {
    let s = SETTINGS.iter().find(|s| s.0 == name).filter(|_| v.is_finite())?;
    let v = v.clamp(s.1, s.2);
    Some((s.0, if s.4 { v.round() } else { v }))
}

/// Every setting: as `kept` has it, else where it starts.
pub fn whole(kept: &BTreeMap<String, f64>) -> BTreeMap<&'static str, f64> {
    SETTINGS.iter().map(|s| kept.get(s.0).and_then(|v| checked(s.0, *v)).unwrap_or((s.0, s.3))).collect()
}

/// `changes` made to `kept`; one back where it starts is not kept.
pub fn keep(kept: &mut BTreeMap<String, f64>, changes: &[(&'static str, f64)]) {
    for (name, v) in changes {
        let start = SETTINGS.iter().find(|s| s.0 == *name).map(|s| s.3);
        if *name == LOG || start.is_some_and(|d| d.to_bits() == v.to_bits()) {
            kept.remove(*name);
        } else {
            kept.insert((*name).to_string(), *v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_settings_in_their_range_are_kept_and_a_file_is_not_trusted() {
        assert_eq!(parse(&json!([["flip", 3], ["reach", 45.5]])), Some(vec![("flip", 1.0), ("reach", 45.5)]));
        for bad in [json!([["path", 1]]), json!([["flip", "on"]]), json!([["flip"]]), json!(1)] {
            assert_eq!(parse(&bad), None, "{bad}");
        }
        let mut kept = BTreeMap::from([("octaves".to_string(), 900.0), ("gone".to_string(), 1.0)]);
        let start = whole(&BTreeMap::new());
        assert!(whole(&kept)["octaves"] > start["octaves"] && whole(&kept)["octaves"] < 10.0);
        assert_eq!(whole(&kept).len(), start.len());
        keep(&mut kept, &[("flip", 1.0), ("octaves", start["octaves"]), (LOG, 1.0)]);
        assert_eq!(whole(&kept)["flip"], 1.0);
        assert!(!kept.contains_key("octaves") && !kept.contains_key(LOG));
    }
}
