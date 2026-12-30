//! The built-in synth's parameters as the panel shows them (`app::panel`): grouped like the
//! synth itself (oscillators, filter, the two envelopes, voice) with short labels, the wave shapes
//! as segmented choices, and short lowercase readouts.

use soundcraft_dsp::{ParamInfo, Unit};

/// The groups of the subtractive synth, with the short label of each knob.
pub const GROUPS: [(&str, &[(&str, &str)]); 5] = [
    ("oscillators", &[("osc2_semitones", "pitch"), ("osc2_detune", "detune"), ("osc_mix", "mix"), ("sub", "sub"), ("drift", "drift")]),
    ("filter", &[("cutoff", "cutoff"), ("resonance", "reso"), ("filter_env_amount", "env"), ("drive", "drive")]),
    ("filter envelope", &[("filter_attack", "attack"), ("filter_decay", "decay"), ("filter_sustain", "sustain"), ("filter_release", "release")]),
    ("amp envelope", &[("amp_attack", "attack"), ("amp_decay", "decay"), ("amp_sustain", "sustain"), ("amp_release", "release")]),
    ("voice", &[("glide", "glide"), ("velocity", "velocity"), ("level", "level")]),
];

/// The wave choices shown above the oscillator knobs.
pub const WAVES: [(&str, &str); 2] = [("osc1_wave", "osc 1"), ("osc2_wave", "osc 2")];

/// The voice switch (poly or mono), shown with the voice's faders.
pub const VOICE: (&str, &str) = ("voice", "voice");

/// The filter's switches (clean or ladder, 12 or 24 dB an octave), shown under its pad.
pub const FILTER: [(&str, &str); 2] = [("filter_type", "type"), ("filter_slope", "slope")];

/// The group and short knob label of a subtractive-synth parameter.
pub fn param_label(id: &str) -> Option<(&'static str, &'static str)> {
    GROUPS
        .iter()
        .find_map(|(g, ks)| ks.iter().find(|k| k.0 == id).map(|k| (*g, k.1)))
        .or_else(|| WAVES.iter().find(|w| w.0 == id).map(|w| ("oscillators", w.1)))
        .or_else(|| FILTER.iter().find(|f| f.0 == id).map(|f| ("filter", f.1)))
        .or_else(|| (id == VOICE.0).then_some(("voice", VOICE.1)))
}

/// A value as the knob shows it, lowercase and short.
pub fn readout(info: &ParamInfo, v: f32) -> String {
    use soundcraft_dsp::plugins::basics::{highpass_hz, lowpass_hz};
    let hz = |hz: f32| if hz >= 1000.0 { format!("{:.1} khz", hz / 1000.0) } else { format!("{hz:.0} hz") };
    match info.unit {
        // The drum sampler's pads' attack, highpass and lowpass (travels, 0 off).
        Unit::None if info.id.ends_with("_attack") => {
            let ms = soundcraft_dsp::plugins::drum_sampler::attack_ms(v);
            if ms <= 0.0 { "0 ms".into() } else if ms < 10.0 { format!("{ms:.1} ms") } else { format!("{ms:.0} ms") }
        }
        Unit::None if info.id.ends_with("_hp") || info.id.ends_with("_lp") => match v {
            v if v <= 0.0 => "open".into(),
            v if info.id.ends_with("_hp") => hz(highpass_hz(v)),
            v => hz(lowpass_hz(v)),
        },
        Unit::Ms if v >= 1000.0 => format!("{:.2} s", v / 1000.0),
        Unit::Ms if v >= 100.0 => format!("{v:.0} ms"),
        Unit::Hz if v < 1000.0 => format!("{v:.0} hz"),
        Unit::Percent if info.min < 0.0 => format!("{v:+.0}%"),
        Unit::Semitones => format!("{v:+.0} st"),
        Unit::Cents => format!("{v:+.0} ct"),
        _ => info.format(v).to_lowercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::{FILTER, GROUPS, VOICE, WAVES, readout};

    #[test]
    fn every_synth_parameter_has_a_control_and_short_readouts() {
        let info = soundcraft_dsp::plugin_info(crate::studio::SYNTH).unwrap();
        let shown: Vec<&str> = GROUPS.iter().flat_map(|g| g.1.iter().map(|k| k.0)).chain(WAVES.iter().map(|w| w.0)).chain(FILTER.iter().map(|f| f.0)).chain([VOICE.0]).collect();
        for p in info.params {
            assert!(shown.contains(&p.id), "{} has no control", p.id);
        }
        assert_eq!(shown.len(), info.params.len());
        let cutoff = info.param("cutoff").unwrap();
        assert_eq!(readout(cutoff, 440.0), "440 hz");
        assert_eq!(readout(cutoff, 2000.0), "2.00 khz");
        let rel = info.param("amp_release").unwrap();
        assert_eq!(readout(rel, 1500.0), "1.50 s");
        assert_eq!(readout(info.param("filter_env_amount").unwrap(), 30.0), "+30%");
    }
}
