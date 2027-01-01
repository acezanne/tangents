//! Which devices the library offers, and as what.

use std::ffi::CStr;

/// A plugin a host can make: a device, as an effect or as an instrument.
#[derive(Debug)]
pub struct Kind {
    /// Its id to hosts, which their projects store: never changed once given out.
    pub clap_id: &'static CStr,
    pub name: &'static CStr,
    pub description: &'static CStr,
    /// The device's id in `soundcraft_dsp`.
    pub device: &'static str,
    /// Played by notes only, with no sound coming in.
    pub instrument: bool,
    /// The device's parameters a host is not shown (they keep their defaults): see the crate's
    /// description for why.
    pub left_out: &'static [&'static str],
}

/// tg-plate's parameters that name tracks of a tangents project, and its sensors': what they
/// read moves targets of tangents' matrix, which a host does not have.
const PLATE_TRACKS: [&str; 15] = [
    "source",
    "note",
    "knocks1",
    "knocks2",
    "knocks3",
    "knocks4",
    "sensors",
    "sensor1_x",
    "sensor1_y",
    "sensor1_smooth",
    "sensor1_scale",
    "sensor2_x",
    "sensor2_y",
    "sensor2_smooth",
    "sensor2_scale",
];
/// Those, and what only a sound coming in is for.
const PLATE_PLAYED: [&str; 21] = [
    "source",
    "note",
    "knocks1",
    "knocks2",
    "knocks3",
    "knocks4",
    "sensors",
    "sensor1_x",
    "sensor1_y",
    "sensor1_smooth",
    "sensor1_scale",
    "sensor2_x",
    "sensor2_y",
    "sensor2_smooth",
    "sensor2_scale",
    "mix",
    "drive",
    "low_cut",
    "high_cut",
    "shake_x",
    "shake_y",
];

/// Every plugin of the library, in the order hosts are told them.
pub static KINDS: [Kind; 2] = [
    Kind {
        clap_id: c"audio.tangents.tg-plate.fx",
        name: c"tg-plate",
        description: c"a sheet of metal, glass or wood on springs, or a cymbal: a plate reverb that notes can knock on",
        device: "tg-plate",
        instrument: false,
        left_out: &PLATE_TRACKS,
    },
    Kind {
        clap_id: c"audio.tangents.tg-plate.instrument",
        name: c"tg-plate (instrument)",
        description: c"a sheet of metal, glass or wood on springs, or a cymbal, struck by notes",
        device: "tg-plate",
        instrument: true,
        left_out: &PLATE_PLAYED,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_kind_is_a_device_and_leaves_out_only_what_it_has() {
        for k in &KINDS {
            let info = soundcraft_dsp::plugin_info(k.device).unwrap_or_else(|| panic!("no device {}", k.device));
            for id in k.left_out {
                assert!(info.param(id).is_some(), "{:?} leaves out {id}, which {} does not have", k.name, k.device);
            }
        }
    }

    #[test]
    fn hosts_can_tell_the_kinds_apart() {
        let ids: HashSet<_> = KINDS.iter().map(|k| k.clap_id).collect();
        let names: HashSet<_> = KINDS.iter().map(|k| k.name).collect();
        assert_eq!((ids.len(), names.len()), (KINDS.len(), KINDS.len()));
    }
}
