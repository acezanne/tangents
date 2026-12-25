//! The built-in plugins and their registry.

pub mod auto_pan;
pub mod basics;
pub mod brick;
pub mod chop;
pub mod contraption;
pub mod drum_sampler;
pub mod drums;
pub mod dub;
pub mod duck;
pub mod dynamics;
pub mod eq;
pub mod freq_shifter;
pub mod harmonic;
pub mod matching;
pub mod mid;
pub mod modulation;
pub mod noise;
pub mod piano;
pub mod pitch;
pub mod plate;
pub mod pop;
pub mod reverb;
pub mod sampler;
pub mod space;
pub mod strip;
pub mod sunnnnnnn;
pub mod synth;
pub mod tune;
pub mod utility;
pub mod workshop;

use crate::{Plugin, PluginInfo};

/// Every built-in plugin, in menu order.
pub(crate) static REGISTRY: &[&PluginInfo] = &[
    &basics::BASICS_INFO,
    &brick::BRICK_INFO,
    &matching::MATCH_INFO,
    &tune::TUNE_INFO,
    &space::SPACE_INFO,
    &dub::DUB_INFO,
    &duck::DUCK_INFO,
    &chop::CHOP_INFO,
    &sunnnnnnn::SUNNNNNNN_INFO,
    &eq::EQ1_INFO,
    &eq::EQ7_INFO,
    &dynamics::COMP_INFO,
    &dynamics::GATE_INFO,
    &dynamics::DEESS_INFO,
    &dynamics::MAX_INFO,
    &strip::STRIP_INFO,
    &reverb::ROOM_INFO,
    &reverb::PLATE_INFO,
    &modulation::DELAY_INFO,
    &auto_pan::AUTOPAN_INFO,
    &modulation::CHORUS_INFO,
    &modulation::FLANGER_INFO,
    &modulation::PHASER_INFO,
    &modulation::RING_INFO,
    &freq_shifter::FREQ_SHIFTER_INFO,
    &harmonic::SAT_INFO,
    &harmonic::LOFI_INFO,
    &harmonic::RECT_INFO,
    &harmonic::SUB_INFO,
    &pitch::PITCH_INFO,
    &utility::SHIFT_INFO,
    &utility::GAIN_INFO,
    &utility::TRIM_INFO,
    &utility::INVERT_INFO,
    &utility::DC_INFO,
    &utility::GEN_INFO,
    &utility::DITHER_INFO,
    &synth::SYNTH_INFO,
    &piano::PIANO_INFO,
    &mid::MID_INFO,
    &noise::NOISE_INFO,
    &pop::POP_INFO,
    &plate::PLATE_INFO,
    &workshop::WORKSHOP_INFO,
    &drums::DRUM_INFO,
    &sampler::SAMPLER_INFO,
    &drum_sampler::DRUM_SAMPLER_INFO,
];

/// Constructs an (unprepared) plugin by id.
pub(crate) fn instantiate(id: &str) -> Option<Box<dyn Plugin>> {
    Some(match id {
        "tg-basics" => Box::new(basics::Basics::new()),
        "tg-brick" => Box::new(brick::Brick::new()),
        "tg-match" => Box::new(matching::Match::new()),
        "tg-tune" => Box::new(tune::Tune::new()),
        "tg-space" => Box::new(space::Space::new()),
        "tg-dub" => Box::new(dub::Dub::new()),
        "tg-duck" => Box::new(duck::Duck::new()),
        "tg-chop" => Box::new(chop::Chop::new()),
        "tg-sunnnnnnn" => Box::new(sunnnnnnn::Sunnnnnnn::new()),
        "eq_1band" => Box::new(eq::Eq1::new()),
        "eq_7band" => Box::new(eq::Eq7::new()),
        "compressor" => Box::new(dynamics::Compressor::new()),
        "expander_gate" => Box::new(dynamics::ExpanderGate::new()),
        "de_esser" => Box::new(dynamics::DeEsser::new()),
        "maximizer" => Box::new(dynamics::Maximizer::new()),
        "channel_strip" => Box::new(strip::ChannelStrip::new()),
        "room_reverb" => Box::new(reverb::Reverb::room()),
        "plate_reverb" => Box::new(reverb::Reverb::plate()),
        "mod_delay" => Box::new(modulation::ModDelay::new()),
        "auto_pan" => Box::new(auto_pan::AutoPan::new()),
        "chorus" => Box::new(modulation::ModFx::chorus()),
        "flanger" => Box::new(modulation::ModFx::flanger()),
        "phaser" => Box::new(modulation::Phaser::new()),
        "ring_mod" => Box::new(modulation::RingMod::new()),
        "freq_shifter" => Box::new(freq_shifter::FreqShifter::new()),
        "saturator" => Box::new(harmonic::Saturator::new()),
        "lofi" => Box::new(harmonic::LoFi::new()),
        "rectifier" => Box::new(harmonic::Rectifier::new()),
        "subharmonic" => Box::new(harmonic::SubHarmonic::new()),
        "pitch_shifter" => Box::new(pitch::PitchShifter::new()),
        "time_shift" => Box::new(utility::TimeShift::new()),
        "gain" => Box::new(utility::Gain::new()),
        "trim" => Box::new(utility::Trim::new()),
        "invert" => Box::new(utility::Invert::default()),
        "dc_offset_removal" => Box::new(utility::DcRemoval::new()),
        "signal_generator" => Box::new(utility::SignalGenerator::new()),
        "dither" => Box::new(utility::Dither::new()),
        "subtractive_synth" => Box::new(synth::SubtractiveSynth::new()),
        "tg-piano" => Box::new(piano::Piano::new()),
        "tg-mid" => Box::new(mid::Mid::new()),
        "tg-noise" => Box::new(noise::Noise::new()),
        "tg-plate" => Box::new(plate::Plate::new()),
        "tg-workshop" => Box::new(workshop::Workshop::new()),
        "tg-pop" => Box::new(pop::Pop::new()),
        "drum_synth" => Box::new(drums::DrumSynth::new()),
        "sampler" => Box::new(sampler::Sampler::new()),
        "drum_sampler" => Box::new(drum_sampler::DrumSampler::new()),
        _ => return None,
    })
}
