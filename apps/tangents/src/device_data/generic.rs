//! The generic device: the controllers MIDI 1.0 gives a meaning to, for a device with no file
//! (or when the dataset is not there). Written for tangents from the MIDI 1.0 controller table.

use super::{Device, Orientation, Param, Span};
use soundcraft_mix::device_out::DeviceAddr;

/// (controller, section, name, rests in the middle).
const CONTROLLERS: &[(u8, &str, &str, bool)] = &[
    (1, "performance", "modulation wheel", false),
    (2, "performance", "breath", false),
    (4, "performance", "foot", false),
    (11, "performance", "expression", false),
    (64, "performance", "sustain pedal", false),
    (65, "performance", "portamento on/off", false),
    (66, "performance", "sostenuto", false),
    (67, "performance", "soft pedal", false),
    (68, "performance", "legato", false),
    (5, "performance", "portamento time", false),
    (7, "mix", "volume", false),
    (8, "mix", "balance", true),
    (10, "mix", "pan", true),
    (91, "mix", "reverb", false),
    (92, "mix", "tremolo", false),
    (93, "mix", "chorus", false),
    (94, "mix", "detune", false),
    (95, "mix", "phaser", false),
    (70, "sound", "variation", false),
    (71, "sound", "resonance", false),
    (72, "sound", "release", false),
    (73, "sound", "attack", false),
    (74, "sound", "cutoff", false),
    (75, "sound", "decay", false),
    (76, "sound", "vibrato rate", false),
    (77, "sound", "vibrato depth", false),
    (78, "sound", "vibrato delay", false),
    (12, "effects", "effect control 1", false),
    (13, "effects", "effect control 2", false),
    (16, "general purpose", "general purpose 1", false),
    (17, "general purpose", "general purpose 2", false),
    (18, "general purpose", "general purpose 3", false),
    (19, "general purpose", "general purpose 4", false),
];

/// Pedals and switches: off below 64, on from it.
const SWITCHES: &[u8] = &[64, 65, 66, 67, 68];

/// The generic device.
pub fn device() -> Device {
    let params = CONTROLLERS
        .iter()
        .map(|&(cc, section, name, centred)| Param {
            section: section.into(),
            name: name.into(),
            description: format!("controller {cc}"),
            notes: String::new(),
            cc: Some((DeviceAddr::Cc7(cc), Span { min: 0, max: 127, default: centred.then_some(64) })),
            nrpn: None,
            orientation: if centred { Orientation::Centered } else { Orientation::ZeroBased },
            usage: if SWITCHES.contains(&cc) { super::usage::parse("0-63: off; 64-127: on") } else { Vec::new() },
        })
        .collect();
    Device { manufacturer: "generic".into(), name: "midi 1.0".into(), params, skipped: 0, triggers: Vec::new() }
}
