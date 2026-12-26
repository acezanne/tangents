//! A device's parameters as a host sees them.
//!
//! **Ids.** A host stores automation by a parameter's number. Here that is a hash of the
//! device's own id for it ([`host_id`]), so a parameter keeps its number when the device's table
//! is reordered or grows.
//!
//! **Values.** A choice or a toggle is its whole number. A parameter on a logarithmic control
//! goes by that control's travel, 0 to 1, so the host's slider and its automation curves move it
//! as the app's control does. Everything else is the device's own value. [`to_host`] and
//! [`from_host`] go between the two.
//!
//! **Text.** [`text`] is the app's wording of a value in lowercase, [`parse`] reads it back, or
//! a bare number in the device's unit.

use soundcraft_dsp::{ParamInfo, Taper, Unit};

/// The number a host knows the device's parameter `id` by (FNV-1a over its bytes).
pub fn host_id(id: &str) -> u32 {
    id.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// Whether the host sees the control's travel and not the value.
pub fn by_travel(p: &ParamInfo) -> bool {
    p.taper == Taper::Log && p.min > 0.0 && p.max > p.min
}

/// Whether its values are whole numbers.
pub fn stepped(p: &ParamInfo) -> bool {
    matches!(p.unit, Unit::Choice | Unit::Toggle)
}

/// The host's lowest, highest and default value.
pub fn range(p: &ParamInfo) -> (f64, f64, f64) {
    if by_travel(p) { (0.0, 1.0, to_host(p, p.default)) } else { (f64::from(p.min), f64::from(p.max), f64::from(p.default)) }
}

/// The device's value `value` as the host's.
pub fn to_host(p: &ParamInfo, value: f32) -> f64 {
    f64::from(if by_travel(p) { p.to_normalized(value) } else { p.clamp(value) })
}

/// The host's value `value` as the device's (any number: out of range is brought in).
pub fn from_host(p: &ParamInfo, value: f64) -> f32 {
    let v = value as f32;
    if by_travel(p) { p.from_normalized(v) } else { p.clamp(v) }
}

/// The host's value `value` in words.
pub fn text(p: &ParamInfo, value: f64) -> String {
    p.format(from_host(p, value)).to_lowercase()
}

/// The host's value that `text` says: a choice's name, on or off, or a number in the parameter's
/// unit (with or without the unit; "khz" counts in thousands).
pub fn parse(p: &ParamInfo, text: &str) -> Option<f64> {
    let said = text.trim().to_lowercase();
    let value = match p.unit {
        Unit::Choice if said.parse::<f32>().is_err() => p.choices.iter().position(|c| c.to_lowercase() == said)? as f32,
        Unit::Toggle if said == "on" => 1.0,
        Unit::Toggle if said == "off" => 0.0,
        _ => {
            let digits = said.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))).unwrap_or(said.len());
            let number: f32 = said[..digits].parse().ok()?;
            if said[digits..].trim_start().starts_with("khz") { number * 1000.0 } else { number }
        }
    };
    value.is_finite().then(|| to_host(p, value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::KINDS;
    use std::collections::HashSet;

    fn all() -> impl Iterator<Item = &'static ParamInfo> {
        KINDS.iter().filter_map(|k| soundcraft_dsp::plugin_info(k.device)).flat_map(|i| i.params.iter())
    }

    #[test]
    fn no_two_parameters_of_a_device_share_a_number() {
        for k in &KINDS {
            let params = soundcraft_dsp::plugin_info(k.device).unwrap().params;
            let numbers: HashSet<u32> = params.iter().map(|p| host_id(p.id)).collect();
            assert_eq!(numbers.len(), params.len(), "{}", k.device);
        }
    }

    #[test]
    fn a_value_survives_the_way_to_the_host_and_back() {
        for p in all() {
            let (lo, hi, default) = range(p);
            assert!(lo <= default && default <= hi && lo < hi, "{}", p.id);
            for value in [p.min, p.default, p.max] {
                let back = from_host(p, to_host(p, value));
                assert!((back - value).abs() <= 1e-4 * value.abs().max(1.0), "{}: {value} came back as {back}", p.id);
            }
        }
    }

    #[test]
    fn the_host_cannot_push_a_value_out_of_range() {
        for p in all() {
            for wild in [f64::NAN, f64::INFINITY, -1e30, 1e30] {
                let v = from_host(p, wild);
                assert!((p.min..=p.max).contains(&v), "{}: {wild} became {v}", p.id);
            }
        }
    }

    #[test]
    fn what_is_shown_can_be_typed_back() {
        for p in all() {
            let (lo, hi, default) = range(p);
            for value in [lo, default, hi] {
                let shown = text(p, value);
                let typed = parse(p, &shown).unwrap_or_else(|| panic!("{}: cannot read {shown:?}", p.id));
                // (As near as the shown digits say it.)
                assert!((typed - value).abs() <= 0.02 * (hi - lo), "{}: {shown:?} read as {typed}, was {value}", p.id);
            }
        }
    }

    #[test]
    fn a_cutoff_goes_by_its_controls_travel_and_reads_khz() {
        let plate = soundcraft_dsp::plugin_info("tg-plate").unwrap();
        let high = plate.param("high_cut").unwrap();
        assert_eq!(range(high).0..=range(high).1, 0.0..=1.0);
        let typed = parse(high, "2 kHz").unwrap();
        assert!((from_host(high, typed) - 2000.0).abs() < 1.0);
        let material = plate.param("material").unwrap();
        assert_eq!(parse(material, "Glass"), Some(3.0));
        assert_eq!(parse(material, "no such stuff"), None);
    }
}
