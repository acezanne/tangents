//! The SoundCraft mix engine.
//!
//! [`MixEngine::render`] produces one block of the main output for a session at a timeline
//! position: clips (with clip gain and fades) → trim/phase → inserts → pre-fader sends → fader and
//! mute (with automation) → pan → post-fader sends → busses → aux inputs → main → master faders.
//! The same code drives realtime playback and offline bounces, so what you hear is what you get.
//! Steady-state rendering does not allocate.
//!
//! ## Surround
//! The main mix has the format of the session's main output path ([`Session::main_format`]:
//! stereo by default, up to 16 channels such as 7.1.4 or 9.1.6) and every bus has its own format.
//! Channels are in SMPTE / WAV order (L R C LFE Ls Rs …, see
//! [`ChannelFormat::speakers`](soundcraft_model::ChannelFormat::speakers)). Routing a strip into a
//! destination builds a gain matrix per block:
//! - mono/stereo sources into a stereo destination use the stereo pan exactly as before;
//! - into a multichannel destination they use the track's [`SurroundPan`] (pairwise
//!   constant-power panner over the speaker layout, see `soundcraft_dsp::pan::surround_gains`),
//!   or go to L/R with the stereo pan when the track has no surround pan;
//! - sources whose format equals the destination's pass straight through, channel for channel;
//! - other multichannel sources fold to stereo with ITU-R BS.775 coefficients (C and surrounds at
//!   -3 dB, LFE dropped), or map speaker by speaker into other multichannel layouts.
//!
//! ## Plugin instances and threads
//! [`MixEngine::sync`] brings plugin instances in line with the session. Built-in plugins are
//! cheap (allocation only) and are always created there, on whichever thread renders. Hosted
//! third-party plugins (`clap:` / `vst3:` ids, see [`is_third_party`]) are expensive and have
//! main-thread rules, so a realtime host keeps them off the audio thread:
//! - with [`MixEngine::set_external_instances`]`(true)` (realtime playback), `sync` never creates a
//!   third-party plugin. The host's control (UI) thread creates them with [`create_instance`] from
//!   [`instance_specs`] (restoring each insert's stored [`Insert::state`] and calling `prepare`
//!   there), and hands them over with [`MixEngine::adopt`]; `sync` then moves the matching one
//!   into its slot. A slot whose instance has not arrived yet passes audio through.
//! - every instance `sync` replaces or removes (built-in or not) goes to a retired list instead of
//!   being dropped; the host takes it with [`MixEngine::take_retired`] and drops it on the control
//!   thread, so plugin destruction never runs on the audio thread either.
//! - without external instances (the default: offline [`render_range`], bounces, tests) `sync`
//!   creates third-party plugins itself, synchronously, restores their stored state before the
//!   first `process`, and drops retired instances at the end of `sync`.
//!
//! An instance starts from its stored state; the insert's parameter values are then applied on
//! top before the first block (the session's values are kept in step with the plugin, including
//! edits made in its own editor, so both agree; the state carries everything else). A host reads
//! states back for saving through each instance's [`Plugin::state_reader`], on its UI thread.
//!
//! A built-in instrument's parameter values are applied the same way. A sample-playing
//! instrument (the Sampler) is handed the decoded audio of its insert's
//! [`Insert::sample`] source straight from the session's pool, shared and never copied.
//!
//! [`Insert::state`]: soundcraft_model::Insert::state
//! [`Insert::sample`]: soundcraft_model::Insert::sample
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use soundcraft_dsp::pan::{PanLaw, SpeakerPos, SurroundParams, gains};
use soundcraft_dsp::{Plugin, SampleSource, Transport, db_to_gain};
use soundcraft_midi::CtrlKind;
use soundcraft_model::{
    AutoParam, BusId, ChannelFormat, Clip, ClipContent, Route, Session, SourceAudio, Speaker, SurroundPan, Track, TrackId, TrackKind,
};
use soundcraft_time::{Range, Samples, TICKS_PER_QUARTER};
use std::collections::HashMap;
use std::ops::Bound;
use std::sync::Arc;

mod automation;
mod aux_solo;
pub use aux_solo::{AUX_SOLO, AUX_SOLO_LANE_SLOT, AUX_SOLO_RAMP_S, aux_solo_lane, aux_solo_param};
mod clips;
mod instances;
// tangents fork: instrument parameter automation.
mod instrument_automation;
mod live_midi;
/// tangents fork: the main channel's inserts and its mastering preview.
pub mod mastering;
mod meter;
mod midi;
// tangents fork: muted pitches per track (drum row mutes).
mod live_targets;
mod midi_out;
mod note_index;
mod note_mutes;
// tangents fork: canvas slides (a note's pitch following its curve).
mod slides;
pub use slides::{BEND_RANGE_DEFAULT, BEND_RANGE_MAX, BEND_RANGE_MIN, SLIDE_BASE, SLIDE_CHANNEL, SLIDE_MAX_CENTS, bend_message, range_key, slide_cents, slide_event};
// tangents fork: a track's gain under its fader.
mod gain;
pub use gain::{GAIN_LANE_SLOT, GAIN_MAX, GAIN_RAMP_S, gain_key, gain_param, gain_set};
mod pitch_maps;
// tangents fork: global swing of clip notes.
mod swing;
// tangents fork: audio tracks whose clips run on through loop wraps.
mod free_run;
mod variance;
mod watchdog;
// tangents fork: the 90s sampler's cyclic time stretch of audio tracks.
mod grains;
// tangents fork: the clean, pitch-keeping time stretch of audio loops.
mod stretch;
// tangents fork: audio loops' seams crossfaded.
mod seams;
// tangents fork: an audio track's jumps to a new layout smoothed.
mod jumps;
// tangents fork: tracks' time warps.
mod warp;
// tangents fork: the global modulation matrix.
mod modulation;
/// tangents fork: tangential physics, a ball that follows a curve (pure; shared by the host's
/// shapes and matrix rows and the controls thread).
pub mod physics;
// tangents fork: tracks stopped, and started again on the bar.
/// tangents fork: a MIDI device's parameters moved by the timeline, sent with the notes.
pub mod device_out;
/// tangents fork: a drum track's two effect chains.
pub mod drum_chains;
mod duck;
mod offline;
mod pan;
mod routing;
mod send_automation;
// tangents fork: tg-basics on the send path.
mod send_fx;
mod stopping;
mod stops;
// tangents fork: what strikes the contraptions among the inserts.
mod strikes;
mod strip;
mod threads;
pub mod timing;
pub mod touch;

use automation::{copy_with_gain, pan_at, pan_pair, pan_segment, send_level, transport_at, volume_level};
pub use free_run::{FREE_RUN_TRACKS, FreeRun, PATTERN_CHANNELS, PartWindow, VERBATIM_CHANNEL, cycle_at, locked_at, pass_at};
pub use variance::{
    BAR_HITS, INTENSITY as VARIANCE_INTENSITY, OTHER as VARIANCE_OTHER, PREDICT as VARIANCE_PREDICT, VARIANCE_LANE_SLOT, VARIANCE_ROWS,
    VARIANCE_TRACKS, Variance, controls_at as variance_controls_at, variance_lane, variance_lane_param, variance_param,
};
/// The drum variation's engine (tangents fork): pure, shared by the audio thread and the host.
pub mod variance_engine {
    pub use super::variance::{Bar, Controls, Kit, Out, Role, SrcHit, bar, role, step};
}
pub use grains::{GRAIN_RANGE, GRAIN_TRACKS, GrainSet, Grains, STRETCH_RANGE};
pub use instances::{
    INSTRUMENT_SLOT, InstanceSpec, NewInstance, PluginFailures, PreparedInstance, create_instance, instance_specs, is_third_party, slot_specs,
};
pub use instrument_automation::{INSTRUMENT_LANE_SLOT, driving_lane, instrument_lane_param, instrument_param, instrument_value};
pub use live_midi::{LiveMidi, MAX_MIDI_PORTS, MAX_OWNERS, MidiPorts, midi_port_bit, midi_thru};
pub use live_targets::{LIVE_TARGETS, LiveTargets};
pub use meter::{Contraptions, Readings, Stages, StripMeter};
use midi::sync_sample;
pub use midi_out::{MIDI_OUT_EVENTS, MIDI_OUT_TRACKS, MidiOut, OutFlags};
use modulation::Mods;
pub use modulation::{
    MAX_CONNECTIONS as MOD_MAX_CONNECTIONS, MAX_TARGETS as MOD_MAX_TARGETS, MOD_STEP, ModConnection, ModDriver, ModLink, ModParam, ModRange,
    ModScope, ModSensor, ModTarget, ModTime, Modulation, PartCell, PartNow, PerfSlot, live_cell, live_value, sample_signal, shape as mod_shape,
};
pub use note_index::{DENSE_NOTES, NoteIndex};
pub use note_mutes::{NOTE_MUTE_TRACKS, NoteMutes};
pub use offline::{
    MAX_RENDER_SAMPLES, RangeRender, fold_down_stereo, render_bus, render_clips, render_range, render_track_pre_fader, source_channels,
};
pub use pan::itu_stereo_fold;
use pan::{PanSpec, apply_matrix, apply_matrix_span, build_matrix};
pub use pitch_maps::{
    DIM_FLOOR, DIM_REACH, FULL_DEPTH, FULL_GAIN, Lead as PitchLead, Maps as PitchMap, NoteSound, NoteSounds, PITCH_MAP_TRACKS, PitchChange,
    PitchDepth, PitchMaps, PitchesAt, dimming, gained, moved, passing as passing_tone,
};
pub use routing::solo_mutes;
use routing::{any_solo, processing_order, structure_fingerprint};
pub use stopping::{STOP_FADE_SECS, StopFade, fade_stop, stop_fade_frames, stop_gain};
pub use stops::{FADE_IN_SECS, FADE_OUT_SECS, Phase, STOP_TRACKS, Stops, bar_line_in};
pub use stretch::{KeptPlan, Stretched, Stretches, onsets, shift_loop, stretch_loop};
use strip::{
    Block, BusBuf, LiveInput, SlotCtx, Strip, apply_params, contain_failure, note_insert_latency, process_strip, strip_channels, strip_format,
};
#[cfg(test)]
use strip::{DelayLine, MAX_LATENCY};
pub use swing::{SWING_TRACKS, Swing, swung_tick};
pub use warp::{Groove, OPEN as WARP_OPEN, TrackWarp, WarpCurve, Warps, note_ticks};
use threads::run_strips;
pub use threads::{mark_audio_thread, on_audio_thread};
pub use watchdog::{Pressure, THINNED, TrackLoad, WATCHDOG_DEVICES, WATCHDOG_TRACKS, Watchdog, WatchdogStatus};

/// Top of the clip effects gain slider; a stored or wired gain is clamped to it (#884).
pub const CLIP_FX_MAX_GAIN_DB: f32 = 24.0;
/// Top of a send fader, the same +12 dB `AutoParam::SendLevel` ranges up to (#884).
pub const SEND_LEVEL_MAX_DB: f32 = 12.0;

/// Default (stereo) main mix width. The actual width is [`main_channels`].
pub const MAIN_CHANNELS: usize = 2;

/// Widest strip, bus or main mix (9.1.6 / 3rd-order Ambisonics). Wider formats are truncated.
pub const MAX_CHANNELS: usize = 16;

/// How many sound variations a drum hit can name (0 to 63; see [`variation_of`]).
pub const MAX_VARIATIONS: u8 = 64;
/// The release velocity of a hit that names no variation (MIDI's "no release velocity").
const PLAIN_RELEASE: u8 = 64;

/// The sound variation a note names, carried by its release velocity: 65 to 127 name
/// variations 1 to 63; anything else (64, what every note gets, or 0 to 63) names the first,
/// so notes made before variations, recorded ones and other apps' play as they always did. A
/// drum hit's release velocity means nothing to a sampled kit, so the session format is
/// unchanged, and the variation moves, copies and undoes with its note.
pub fn variation_of(release_velocity: u8) -> u8 {
    if release_velocity > PLAIN_RELEASE { (release_velocity - PLAIN_RELEASE).min(MAX_VARIATIONS - 1) } else { 0 }
}

/// The release velocity that names variation `var` (clamped to the last one).
pub fn release_for(var: u8) -> u8 {
    if var == 0 { PLAIN_RELEASE } else { PLAIN_RELEASE + var.min(MAX_VARIATIONS - 1) }
}

/// Number of channels of a session's main mix.
pub fn main_channels(s: &Session) -> usize {
    s.main_format().channels().clamp(MAIN_CHANNELS, MAX_CHANNELS)
}

/// Renders sessions. Keep one per playback stream; plugin state persists across blocks.
pub struct MixEngine {
    sample_rate: f32,
    max_block: usize,
    strips: HashMap<TrackId, Strip>,
    busses: HashMap<BusId, BusBuf>,
    main: Vec<Vec<f32>>,
    /// tangents fork: the aux solo (see `ModParam::AuxSolo`). While it is on or ramping, the aux
    /// returns sum into `main_wet` and the rest into `main`, which is then faded by `dry_ramp`
    /// (one gain a sample) before the two meet; `dry` is the gain reached, `dry_snap` makes the
    /// next piece start at its target (after a reset: a start, a bounce), not ramp to it.
    main_wet: Vec<Vec<f32>>,
    dry_ramp: Vec<f32>,
    dry: f32,
    dry_snap: bool,
    dry_on: bool,
    /// tangents fork: the click of the last block on its own (one channel; it is the same in
    /// every channel), and whether there was one: so a capture of the output can leave it out.
    click_buf: Vec<Vec<f32>>,
    clicked: bool,
    /// tangents fork: whether the host captures the main mix (see [`MixEngine::captured`]), the
    /// last block of it, and whether the piece being rendered wrote its part at the divider.
    pub capturing: bool,
    kept: Vec<Vec<f32>>,
    kept_piece: bool,
    /// tangents fork: sound that joins the main mix before main's inserts (stereo, a block): a
    /// capture heard through a mastering section of its own.
    pub feed: Option<Vec<Vec<f32>>>,
    main_fmt: ChannelFormat,
    pub meters: HashMap<TrackId, StripMeter>,
    pub main_meter: StripMeter,
    pub pan_law: PanLaw,
    /// Last rendered position end (to detect seeks).
    last_end: Samples,
    /// Snapshot key of the session the strips/order were synced to.
    synced: (usize, usize, usize),
    order: Vec<usize>,
    /// Current total compensation delay (samples) of the main mix: the slowest track and aux
    /// returns, and the master faders' inserts.
    pub latency: usize,
    /// Delay already applied to audio written onto busses: the slowest track insert.
    /// A bus render drops this so the bus lines up with the timeline. The extra delay
    /// that lines direct outputs up with aux returns stays in `latency` and is removed
    /// only from the main mix.
    track_latency: usize,
    /// Busses an aux returns onto, and the latency of the slowest aux return: audio written onto
    /// such a bus waits for it, so a bounce of the bus drops it as well.
    aux_fed: Vec<BusId>,
    aux_latency: usize,
    /// Live input for the next block (planar), set by the audio host for input monitoring.
    pub input: Vec<Vec<f32>>,
    /// Live MIDI input for the next block, set by the audio host: record-enabled and
    /// input-monitored MIDI and instrument tracks play it. Keep its capacity; `render` only reads.
    pub midi: Vec<LiveMidi>,
    /// Names of the ports the events in `midi` come from (for tracks that listen to one device).
    pub midi_ports: Option<Arc<MidiPorts>>,
    /// Ports ([`midi_port_bit`]) whose events were dropped before this block, set by the audio
    /// host for one block: what they hold is released at its start, before `midi` is played.
    pub midi_lost: u64,
    /// Transport stopped: only monitored inputs sound (no clips).
    pub monitor_only: bool,
    /// Recording: record-armed tracks hear their input (auto input).
    pub recording: bool,
    /// Mix the metronome (Options > Click) into the output. Playback turns this on; offline renders
    /// (bounces, stems, exports) leave it off so the click is never printed into a file.
    pub metronome: bool,
    /// tangents fork: the click on or off whatever the session's own setting says (None: as it
    /// says). Only counts where `metronome` is on, so never in an offline render.
    pub click: Option<bool>,
    /// Pitches whose clip notes are not struck, per track (tangents fork, see `note_mutes`).
    pub note_mutes: Option<Arc<NoteMutes>>,
    /// Swing of clip notes (tangents fork, see `swing`).
    pub swing: Option<Arc<Swing>>,
    /// The tracks' time warps (tangents fork, see `warp`).
    pub warps: Option<Arc<Warps>>,
    /// Where a block's notes are in the session's dense clips (tangents fork, see `note_index`).
    /// Without it, or with another session's, every note is asked.
    pub note_index: Option<Arc<NoteIndex>>,
    /// The overload watchdog (tangents fork, see `watchdog`): told what each strip costs, asked
    /// which tracks strike fewer notes under pressure. None: nothing is timed or shed.
    pub watchdog: Option<Arc<Watchdog>>,
    /// The track each channel of the app's own MIDI port reaches (tangents fork, see
    /// `live_targets`).
    pub live_targets: Option<Arc<LiveTargets>>,
    /// Tracks sent to MIDI devices and tracks kept silent (tangents fork, see `midi_out`).
    pub midi_out: Option<Arc<MidiOut>>,
    /// When the next block's first frame is heard, ns on `soundcraft_playback::clock`'s clock:
    /// set by the playback engine, never offline (tangents fork, see `midi_out`).
    pub out_ns: Option<f64>,
    /// Audio tracks running free of loop wraps (tangents fork, see `free_run`).
    pub free_run: Option<Arc<FreeRun>>,
    /// The free-running tracks' clock for the block: where playback started plus what has been
    /// played since, straight through loop wraps. None while stopped and offline (tangents fork).
    /// It counts in the timeline's samples: when the tempo changes while playing, the player
    /// moves it with the playhead to the same musical place (bars and pattern passes stay put).
    pub free_clock: Option<Samples>,
    /// How far the keep-playing one-shots' clock is ahead of `free_clock`: they play at their own
    /// speed whatever the tempo, so a tempo change that moves the free clock leaves theirs
    /// running on (tangents fork; 0 until the tempo changes while playing).
    pub free_shift: Samples,
    /// How far the wraps of a loop region (a part of the arrangement looping, see
    /// `soundcraft_playback::Bounds`) sent `free_clock` back with the timeline, so what counts
    /// passes on it goes round the same stretch again. What must run straight on whatever loops
    /// (keep-playing one-shots, chord and pitch changes waiting for their moment) reads the
    /// clock with this added (tangents fork; 0 without a region).
    pub region_back: Samples,
    /// The loop is a region of the arrangement, not all of it (tangents fork).
    pub region: bool,
    /// The loop the transport goes round, if it does: set by the playback engine (tangents
    /// fork, so tg-duck's lookahead goes round it too).
    pub looped: Option<Range>,
    /// The wrap the next block starts after, if it does (see [`MixEngine::loop_wrap`]).
    wrap: Option<(Samples, Samples)>,
    /// Audio tracks time-stretched the 90s sampler way (tangents fork, see `grains`).
    pub grains: Option<Arc<Grains>>,
    /// Instrument tracks re-pitched live (tangents fork, see `pitch_maps`).
    pub pitch_maps: Option<Arc<PitchMaps>>,
    /// Audio loops that keep their pitch at any tempo (tangents fork, see `stretch`).
    pub stretches: Option<Arc<Stretches>>,
    /// Tracks stopped, or armed to start on the bar (tangents fork, see `stops`).
    pub stops: Option<Arc<Stops>>,
    /// Drum tracks playing a variation, decided step by step (tangents fork, see `variance`).
    pub variance: Option<Arc<Variance>>,
    /// The global modulation matrix (tangents fork, see `modulation`).
    pub modulation: Option<Arc<Modulation>>,
    /// The matrix evaluated at the piece being rendered (start, end), and whether it applies.
    mod_at: Vec<f32>,
    mod_end: Vec<f32>,
    mod_live: bool,
    /// The timeline position of the grid cell they were read for.
    mod_cell: Samples,
    /// The live input and MIDI of the piece being rendered (see `render`).
    piece_in: Vec<Vec<f32>>,
    piece_midi: Vec<LiveMidi>,
    /// The bus an offline render of one bus copies out piece by piece (see `render_bus_out`).
    tap: Option<BusId>,
    /// tangents fork: from this timeline position on audio clips are silent (an export's tail:
    /// the transport has stopped; instruments and effects ring out).
    pub clips_until: Option<Samples>,
    /// The clips' notes end here, as at a stop (tangents fork, an export cut short within the loop).
    pub notes_until: Option<Samples>,
    /// The transport has stopped and what plays fades out (tangents fork, see `stopping`). Set by
    /// the host for each block.
    pub stopping: Option<StopFade>,
    /// Where in the block the piece being rendered starts.
    piece_at: usize,
    /// Third-party instances come from [`MixEngine::adopt`] instead of being created in `sync`.
    external: bool,
    /// An offline render: the plugins `sync` creates are told so ([`Plugin::set_offline`]).
    offline: bool,
    /// Instances handed over by the host, waiting for `sync` to place them.
    adopt: HashMap<(TrackId, usize), PreparedInstance>,
    /// Instances `sync` took out of service, for the host to drop (see [`MixEngine::take_retired`]).
    retired: Vec<Box<dyn Plugin>>,
    /// Ownership workspace reused for parallel strip processing.
    work: Vec<(usize, Strip)>,
}

impl MixEngine {
    pub fn new(sample_rate: f32, max_block: usize) -> Self {
        let max_block = max_block.clamp(16, 16_384);
        MixEngine {
            sample_rate: if sample_rate.is_finite() && sample_rate > 0.0 { sample_rate } else { 48_000.0 },
            max_block,
            strips: HashMap::new(),
            busses: HashMap::new(),
            main: vec![vec![0.0; max_block]; MAIN_CHANNELS],
            main_wet: vec![vec![0.0; max_block]; MAIN_CHANNELS],
            dry_ramp: vec![1.0; max_block],
            dry: 1.0,
            dry_snap: true,
            dry_on: false,
            click_buf: vec![vec![0.0; max_block]],
            clicked: false,
            capturing: false,
            kept: vec![vec![0.0; max_block]; MAIN_CHANNELS],
            kept_piece: false,
            feed: None,
            main_fmt: ChannelFormat::Stereo,
            meters: HashMap::new(),
            main_meter: StripMeter::default(),
            pan_law: PanLaw::Minus3,
            last_end: 0,
            synced: (0, 0, 0),
            order: Vec::new(),
            latency: 0,
            track_latency: 0,
            aux_fed: Vec::new(),
            aux_latency: 0,
            input: Vec::new(),
            midi: Vec::new(),
            midi_ports: None,
            midi_lost: 0,
            monitor_only: false,
            recording: false,
            metronome: false,
            click: None,
            note_mutes: None,
            swing: None,
            warps: None,
            note_index: None,
            watchdog: None,
            live_targets: None,
            midi_out: None,
            out_ns: None,
            free_run: None,
            free_clock: None,
            free_shift: 0,
            region_back: 0,
            region: false,
            looped: None,
            wrap: None,
            grains: None,
            stretches: None,
            stops: None,
            variance: None,
            modulation: None,
            mod_at: Vec::with_capacity(modulation::MAX_CONNECTIONS * modulation::MAX_TARGETS),
            mod_end: Vec::with_capacity(modulation::MAX_CONNECTIONS * modulation::MAX_TARGETS),
            mod_live: false,
            mod_cell: 0,
            piece_in: Vec::new(),
            piece_midi: Vec::with_capacity(1024),
            tap: None,
            pitch_maps: None,
            clips_until: None,
            notes_until: None,
            stopping: None,
            piece_at: 0,
            external: false,
            offline: false,
            adopt: HashMap::new(),
            retired: Vec::new(),
            work: Vec::new(),
        }
    }

    /// Realtime mode: third-party plugins are created by the host and handed over with
    /// [`MixEngine::adopt`] instead of being created in `sync` (see the crate docs).
    pub fn set_external_instances(&mut self, on: bool) {
        self.external = on;
    }

    /// Offline render (a bounce): plugins created from now on are told they render offline.
    pub fn set_offline(&mut self, on: bool) {
        self.offline = on;
    }

    /// Takes instances created off the audio thread; the next render's `sync` places them.
    /// An earlier instance waiting for the same slot is retired.
    pub fn adopt(&mut self, instances: Vec<PreparedInstance>) {
        for p in instances {
            if let Some(old) = self.adopt.insert((p.track, p.slot), p) {
                self.retired.push(old.plugin);
            }
        }
        // Force a re-sync so waiting slots pick their instance up.
        self.synced = (usize::MAX, usize::MAX, usize::MAX);
    }

    /// tangents fork: track `track`'s inserts were put in another order (`to[old slot]`: its new
    /// slot; see the engine's `mix.insert_order`). The instances move with them, so each effect
    /// keeps its state (a reverb's tail, a delay's echoes, a compressor's envelope) rather than
    /// being made anew at its new slot. Call before the session in that order is rendered. It does
    /// not allocate (unless hosted instances wait to be adopted for the track): fit for the audio
    /// thread.
    pub fn move_inserts(&mut self, track: TrackId, to: &[usize]) {
        let Some(strip) = self.strips.get_mut(&track) else { return };
        let n = to.len();
        // A permutation of the strip's slots, or nothing moves.
        let mut seen = 0u64;
        for &k in to {
            if k >= n || n > strip.plugins.len() || n > 64 || seen & (1 << k) != 0 {
                return;
            }
            seen |= 1 << k;
        }
        // Follow each cycle of the permutation, swapping into place.
        let mut done = 0u64;
        for start in 0..n {
            let mut cur = start;
            while done & (1 << cur) == 0 {
                done |= 1 << cur;
                let next = to.get(cur).copied().unwrap_or(start);
                if next == start {
                    break;
                }
                strip.plugins.swap(start, next);
                cur = next;
            }
        }
        duck::moved(&mut strip.ducks, to);
        let waiting: Vec<(TrackId, usize)> = self.adopt.keys().filter(|(t, s)| *t == track && *s < n).copied().collect();
        let mut held: Vec<(usize, PreparedInstance)> = waiting.into_iter().filter_map(|k| self.adopt.remove(&k).map(|p| (k.1, p))).collect();
        for (s, mut p) in held.drain(..) {
            let k = to.get(s).copied().unwrap_or(s);
            p.slot = k;
            self.adopt.insert((track, k), p);
        }
    }

    /// Instances taken out of service since the last call (drop them off the audio thread).
    /// Does not allocate.
    pub fn take_retired(&mut self) -> Vec<Box<dyn Plugin>> {
        std::mem::take(&mut self.retired)
    }

    /// Every instance this engine holds (strips, instruments, clip effects excluded) plus the
    /// retired and waiting ones, leaving the engine empty: hand them to another thread to drop
    /// before replacing the engine.
    pub fn drain_plugins(&mut self) -> Vec<Box<dyn Plugin>> {
        let mut out = std::mem::take(&mut self.retired);
        for st in self.strips.values_mut() {
            out.extend(st.plugins.iter_mut().filter_map(Option::take).map(|s| s.plugin));
            out.extend(st.instrument.take().map(|s| s.plugin));
            out.extend(st.chain_b.take().and_then(|b| b.instrument).map(|s| s.plugin));
        }
        out.extend(self.adopt.drain().map(|(_, p)| p.plugin));
        self.synced = (usize::MAX, usize::MAX, usize::MAX);
        out
    }

    pub fn max_block(&self) -> usize {
        self.max_block
    }

    /// Format of the main mix as of the last sync.
    pub fn main_format(&self) -> ChannelFormat {
        self.main_fmt
    }

    /// tangents fork: the click summed into every channel of the last block's output, if there
    /// was one (so a capture of what is heard can leave it out).
    pub fn click_part(&self) -> Option<&[f32]> {
        self.clicked.then(|| self.click_buf.first().map(Vec::as_slice)).flatten()
    }

    /// tangents fork: the last block rendered as a capture takes it (stereo; written while
    /// `capturing`): the main mix after main's inserts and before its mastering preview, at
    /// main's fader, without the click. With no mastering preview it is the main mix.
    pub fn captured(&self) -> &[Vec<f32>] {
        &self.kept
    }

    /// tangents fork: the delay of main's effects switched on in `s`, in frames.
    pub fn main_latency(&self, s: &Session) -> usize {
        let main = s.tracks.iter().filter(|t| t.kind == TrackKind::Master && !t.inactive);
        let of = |t: &Track| {
            let slots = self.strips.get(&t.id).map(|x| &x.plugins).into_iter().flatten();
            let on = |i: &&Option<soundcraft_model::Insert>| i.as_ref().is_some_and(|i| i.active && !i.bypass);
            t.mixer.inserts.iter().zip(slots).filter(|(i, _)| on(i)).filter_map(|(_, p)| p.as_ref()).map(|p| p.plugin.latency()).sum::<usize>()
        };
        main.map(of).sum()
    }

    /// Channels of the main mix as of the last sync.
    pub fn main_channels(&self) -> usize {
        self.main.len()
    }

    /// Reset all plugin state (on a seek, a panic): every sound stops, effect tails too.
    pub fn reset(&mut self) {
        self.reset_with(true, true);
    }

    /// tangents fork: a transport start. What the tracks play stops at once (a stop fades it
    /// first, see [`Self::stopping`]; their
    /// instruments' notes end and their state is cleared, as [`Self::reset`] does), but the
    /// insert effects keep their state: reverb and delay tails on the tracks, the aux returns
    /// and main ring out (as long as blocks are rendered) and run on into the next start rather
    /// than being cut. A failed insert is still reset and retried. Offline renders never use it.
    pub fn reset_dry(&mut self) {
        self.reset_with(false, true);
    }

    /// tangents fork: [`Self::reset_dry`] once a stop's fade is over (see `stopping`): only the
    /// effects still sound, and what of them waits in the delay compensation is not cut either.
    pub fn reset_faded(&mut self) {
        self.reset_with(false, false);
    }

    /// tangents fork: how far the mix is behind the tracks' own sound (delay compensation), in
    /// frames, as of the last block.
    pub fn delay(&self) -> usize {
        self.latency
    }

    fn reset_with(&mut self, effects: bool, delays: bool) {
        self.dry_snap = true;
        for s in self.strips.values_mut() {
            for p in s.plugins.iter_mut().flatten() {
                if effects || p.failed {
                    p.plugin.reset();
                }
                if p.failed && !p.retried {
                    p.failed = false;
                    p.retried = true;
                }
            }
            if let Some(b) = &mut s.chain_b {
                b.clear(effects);
            }
            for i in s.instrument.iter_mut().chain(s.chain_b.iter_mut().filter_map(|b| b.instrument.as_mut())) {
                i.plugin.all_notes_off();
                i.plugin.reset();
                if i.failed && !i.retried {
                    i.failed = false;
                    i.retried = true;
                }
            }
            s.held.clear();
            s.carry.clear();
            s.sounding.clear();
            s.chase = true;
            s.live.clear();
            if delays {
                s.align.clear();
                s.align_pre.clear();
                s.out_extra.clear();
            }
            for fx in s.clip_fx.values_mut() {
                fx.reset();
            }
            s.fade.reset();
            s.gain = f32::NAN;
            s.stopped = false;
            s.jumps.rest();
        }
        // A start, stop or locate: armed tracks play, origins are forgotten (see `stops`).
        if let Some(st) = &self.stops {
            st.settle();
        }
        // Zeroed in place: rebuilding the entries would allocate on the audio thread at every
        // play, stop and locate.
        self.meters.values_mut().for_each(StripMeter::reset_levels);
        self.main_meter.reset_levels();
    }

    /// [`MixEngine::reset`], then prepares the hosted plugins again: their own `reset` may keep
    /// audio (a VST3 processor's only flushes notes), and activating them again clears it.
    /// Offline only: plugins allocate when they activate.
    pub(crate) fn reset_and_reprepare(&mut self) {
        self.reset();
        let (sr, mb) = (self.sample_rate, self.max_block);
        for s in self.strips.values_mut() {
            for p in s.plugins.iter_mut().flatten().chain(s.instrument.as_mut()) {
                if is_third_party(&p.id) {
                    p.plugin.prepare(sr, mb, p.ch);
                }
            }
        }
    }

    /// Main-thread time for every plugin ([`Plugin::idle`]): offline renders give it between
    /// blocks, the audio thread never does. True when an insert's or an instrument's latency
    /// changed (both are delay-compensated).
    pub(crate) fn idle_plugins(&mut self) -> bool {
        let mut changed = false;
        for s in self.strips.values_mut() {
            for p in s.plugins.iter_mut().flatten().chain(s.instrument.as_mut()) {
                let before = p.plugin.latency();
                p.plugin.idle();
                changed |= p.plugin.latency() != before;
            }
        }
        changed
    }

    /// Bring plugin instances in line with the session (creates/destroys as needed). Allocates;
    /// call outside the realtime thread when the document changes, or let `render` do it.
    pub fn sync(&mut self, s: &Session) {
        let mb = self.max_block;
        let main_ch = main_channels(s);
        self.main_fmt = s.main_format();
        if self.main.len() != main_ch {
            self.main = vec![vec![0.0; mb]; main_ch];
            self.main_wet = vec![vec![0.0; mb]; main_ch];
        }
        let mut cx =
            SlotCtx { sr: self.sample_rate, mb, external: self.external, offline: self.offline, adopt: &mut self.adopt, retired: &mut self.retired };
        let gone: Vec<TrackId> = self.strips.keys().filter(|id| s.track(**id).is_none()).copied().collect();
        for id in gone {
            self.meters.remove(&id);
            if let Some(mut st) = self.strips.remove(&id) {
                for p in st.plugins.drain(..) {
                    cx.retire(p);
                }
                cx.retire(st.instrument.take());
                cx.retire(st.chain_b.and_then(|b| b.instrument));
            }
        }
        for t in &s.tracks {
            let ch = strip_channels(t, main_ch);
            let strip = self.strips.entry(t.id).or_insert_with(Strip::new);
            if strip.buf.len() != ch || strip.buf.first().map_or(0, Vec::len) != mb {
                strip.buf = vec![vec![0.0; mb]; ch];
            }
            while strip.plugins.len() > t.mixer.inserts.len() {
                let p = strip.plugins.pop().flatten();
                cx.retire(p);
            }
            strip.plugins.resize_with(t.mixer.inserts.len(), || None);
            for (idx, (slot, ins)) in strip.plugins.iter_mut().zip(t.mixer.inserts.iter()).enumerate() {
                match ins {
                    Some(i) if slot.as_ref().is_none_or(|p| p.id != i.plugin || p.ch != ch) || cx.waiting(t.id, idx, &i.plugin) => {
                        let old = slot.take();
                        cx.retire(old);
                        *slot = cx.make(t.id, idx, i, ch);
                    }
                    None => {
                        let old = slot.take();
                        cx.retire(old);
                    }
                    _ => {}
                }
            }
            let want = t.instrument.as_ref();
            let ich = ch.max(2);
            if strip.instrument.as_ref().map(|p| (p.id.as_str(), p.ch)) != want.map(|i| (i.plugin.as_str(), ich))
                || want.is_some_and(|i| cx.waiting(t.id, INSTRUMENT_SLOT, &i.plugin))
            {
                let old = strip.instrument.take();
                cx.retire(old);
                strip.instrument = want.and_then(|i| cx.make(t.id, INSTRUMENT_SLOT, i, ich));
                strip.sample = None;
            }
            sync_sample(strip, want, s);
            drum_chains::sync(&mut strip.chain_b, s, t, (ich, mb), &mut cx);
        }
        // Instances nobody claimed (the session changed again before they arrived).
        let leftovers: Vec<(TrackId, usize)> = cx.adopt.keys().copied().collect();
        for k in leftovers {
            if let Some(p) = cx.adopt.remove(&k) {
                cx.retired.push(p.plugin);
            }
        }
        if !self.external {
            self.retired.clear();
        }
        for b in &s.busses {
            let n = b.format.channels().clamp(1, MAX_CHANNELS);
            let bus = self.busses.entry(b.id).or_insert_with(|| BusBuf { fmt: b.format, buf: Vec::new(), age: send_automation::SignalAge::Empty });
            bus.fmt = b.format;
            if bus.buf.len() != n {
                bus.buf = vec![vec![0.0; mb]; n];
            }
        }
        self.busses.retain(|id, _| s.bus(*id).is_some());
    }

    /// Re-syncs plugin instances and the routing order when the session's structure changed
    /// since the last sync (or instances were adopted). `render` calls it; a realtime host may
    /// also call it right after swapping sessions so slots are filled before playback starts.
    pub fn ensure_synced(&mut self, s: &Session) {
        let key = (structure_fingerprint(s), s.tracks.len(), s.busses.len());
        if key != self.synced {
            self.sync(s);
            self.order = processing_order(s);
            self.synced = key;
        }
    }

    /// Render `frames` (≤ max_block) samples starting at `pos` into `out` (≥ 2 channels).
    pub fn render(&mut self, s: &Session, pos: Samples, frames: usize, out: &mut [Vec<f32>]) {
        let frames = frames.min(self.max_block);
        let table = self.modulation.as_ref().filter(|m| !m.is_empty()).map(Arc::clone);
        let Some(table) = table else {
            // (Sensors that move nothing in the engine are still read, once a block: the app
            // follows their cells.)
            if let Some(table) = self.modulation.as_ref().filter(|m| !m.sensors().is_empty()).map(Arc::clone) {
                self.sense(&table, frames);
            }
            self.mod_live = false;
            return self.render_piece(s, pos, frames, out, 0);
        };
        // tangents fork: with a modulation matrix the block renders in pieces on the free clock's
        // grid of `MOD_STEP` samples, the matrix read at each (see `modulation`). Each piece sees
        // its own part of the live input and MIDI, and its own clocks.
        let (clock0, out_ns, lost) = (self.free_clock, self.out_ns, self.midi_lost);
        let base = clock0.unwrap_or(pos);
        let input = std::mem::take(&mut self.input);
        let midi = std::mem::take(&mut self.midi);
        let mut piece_in = std::mem::take(&mut self.piece_in);
        let mut piece_midi = std::mem::take(&mut self.piece_midi);
        let mut done = 0usize;
        while done < frames {
            let c = base.saturating_add(done as i64);
            let n = usize::try_from(MOD_STEP - c.rem_euclid(MOD_STEP)).unwrap_or(1).clamp(1, frames - done);
            let last = done + n >= frames;
            let p = pos.saturating_add(done as i64);
            self.free_clock = clock0.map(|k| k.saturating_add(done as i64));
            self.out_ns = out_ns.map(|t| t + done as f64 * 1e9 / f64::from(self.sample_rate));
            self.midi_lost = if done == 0 { lost } else { 0 };
            piece_in.resize_with(input.len(), Vec::new);
            for (d, src) in piece_in.iter_mut().zip(&input) {
                d.clear();
                d.extend_from_slice(src.get(done.min(src.len())..(done + n).min(src.len())).unwrap_or(&[]));
            }
            piece_midi.clear();
            for e in &midi {
                let o = usize::try_from(e.offset).unwrap_or(usize::MAX);
                if o >= done && (o < done + n || last) {
                    piece_midi.push(LiveMidi { offset: u32::try_from(o - done).unwrap_or(0), ..*e });
                }
            }
            self.input = std::mem::take(&mut piece_in);
            self.midi = std::mem::take(&mut piece_midi);
            // Read at the grid cell's first and last sample, whichever piece of it this is, so
            // every block size sets the same values at the same samples.
            let back = c.rem_euclid(MOD_STEP);
            let (cell, cell_clock) = (p.saturating_sub(back), self.free_clock.map(|k| k.saturating_sub(back)));
            if back == 0 {
                // A new cell: the sensors say what their devices read by the end of the last.
                self.sense(&table, MOD_STEP as usize);
            }
            let region_back = self.region_back;
            let time = |pos: Samples, k: Option<Samples>| table.time_at(s, pos, k, k.map(|k| k.saturating_add(region_back)));
            table.evaluate(time(cell, cell_clock), &mut self.mod_at);
            let last_of = |x: Samples| x.saturating_add(MOD_STEP - 1);
            table.evaluate(time(last_of(cell), cell_clock.map(last_of)), &mut self.mod_end);
            self.mod_cell = cell;
            self.mod_live = true;
            self.render_piece(s, p, n, out, done);
            piece_in = std::mem::take(&mut self.input);
            piece_midi = std::mem::take(&mut self.midi);
            done += n;
        }
        self.mod_live = false;
        self.input = input;
        self.midi = midi;
        self.piece_in = piece_in;
        self.piece_midi = piece_midi;
        (self.free_clock, self.out_ns, self.midi_lost) = (clock0, out_ns, lost);
    }

    /// The table's sensors take what their devices read by the end of the last piece rendered,
    /// `frames` after they last did (what a row's physics moves on by).
    fn sense(&self, table: &Modulation, frames: usize) {
        let seconds = frames as f32 / self.sample_rate;
        for sensor in table.sensors() {
            // (A split drum track's second chain has its own readings; no slot is on both.)
            let held = self.meters.get(&sensor.track).map(|m| m.contraptions.iter().chain(&m.chain_b.contraptions));
            sensor.take(held.and_then(|mut c| c.find_map(|c| c.as_ref().filter(|(slot, _)| *slot == sensor.slot))).map(|(_, r)| r), seconds);
        }
    }

    /// [`MixEngine::render`] with `bus` (not the main mix) copied into `out`.
    pub(crate) fn render_bus_out(&mut self, s: &Session, pos: Samples, frames: usize, bus: BusId, out: &mut [Vec<f32>]) {
        self.tap = Some(bus);
        self.render(s, pos, frames, out);
        self.tap = None;
    }

    /// The modulation matrix as evaluated for the piece being rendered (empty when none applies).
    fn mods(&self) -> Mods<'_> {
        mods_of(&self.modulation, self.mod_live, &self.mod_at, &self.mod_end, self.mod_cell)
    }

    /// [`MixEngine::render`] of one piece, written into `out` from frame `at`.
    fn render_piece(&mut self, s: &Session, pos: Samples, frames: usize, out: &mut [Vec<f32>], at: usize) {
        self.piece_at = at;
        self.begin_block(s, pos, frames);
        self.aux_solo_piece(s, pos, frames);
        let blk = Block { pos, frames, any_solo: any_solo(s) };
        let order = std::mem::take(&mut self.order);
        // Phase 1: independent strips (audio, instrument, MIDI), in parallel except on the audio thread.
        let mut work = std::mem::take(&mut self.work);
        work.clear();
        for &i in &order {
            let Some(t) = s.tracks.get(i).filter(|t| is_live(t) && !is_aux(t)) else { continue };
            if let Some(st) = self.strips.remove(&t.id) {
                work.push((i, st));
            }
        }
        for (_, st) in work.iter_mut() {
            if st.scratch.len() < self.max_block {
                st.scratch.resize(self.max_block, 0.0);
            }
        }
        let busses = std::mem::take(&mut self.busses);
        let live_in = self.live_input();
        run_strips(&mut work, |(i, st)| {
            if let Some(t) = s.tracks.get(*i) {
                let timed = watchdog::Timed::start(live_in.watchdog);
                process_strip(s, t, st, &busses, &live_in, blk);
                timed.stop(t.id, None, blk.frames, live_in.sample_rate);
            }
        });
        self.busses = busses;
        // Delay compensation: align every strip to the slowest. Direct-to-main outputs also wait
        // for the slowest aux return. Aux latency has to be read before those outputs are routed,
        // or the first block (and a one-block bounce probe) still sees zero.
        self.compensate_delay(s, &mut work, blk);
        self.work = work;
        self.render_auxes(s, &order, blk);
        self.order = order;
        self.aux_solo_join(frames);
        self.render_masters(s, blk, at);
        match self.tap {
            Some(bus) => {
                self.write_output(s, blk, &mut [], at);
                self.copy_bus(bus, frames, out, at);
            }
            None => self.write_output(s, blk, out, at),
        }
    }

    /// The chord field's depth for the piece being rendered: the matrix's where it sets it (the
    /// targets sit on main's track), else `set`.
    fn pitch_depth(&self, set: PitchDepth) -> PitchDepth {
        let mods = self.mods();
        let percent = mods.value(&ModParam::ChordDepth).unwrap_or(set.percent);
        let dim = mods.value(&ModParam::ChordDim).map_or(set.dim, |v| v >= 0.5);
        PitchDepth { percent, dim }
    }

    /// The live audio and MIDI input of the block.
    fn live_input(&self) -> LiveInput<'_> {
        LiveInput {
            input: &self.input,
            midi: &self.midi,
            ports: self.midi_ports.as_deref(),
            midi_lost: self.midi_lost,
            monitor_only: self.monitor_only,
            recording: self.recording,
            note_mutes: self.note_mutes.as_deref(),
            swing: self.swing.as_deref(),
            warps: self.warps.as_deref(),
            note_index: self.note_index.as_deref(),
            watchdog: self.watchdog.as_deref(),
            targets: self.live_targets.as_deref(),
            midi_out: self.midi_out.as_deref(),
            out_ns: self.out_ns,
            sample_rate: self.sample_rate,
            free_run: self.free_run.as_deref(),
            free_clock: self.free_clock,
            free_shift: self.free_shift,
            region_back: self.region_back,
            region: self.region,
            grains: self.grains.as_deref(),
            stretches: self.stretches.as_deref(),
            stops: self.stops.as_deref(),
            pitch_maps: self.pitch_maps.as_deref().map(|m| m.at(self.pitch_depth(m.depth()))),
            clips_until: self.clips_until,
            notes_until: self.notes_until,
            stopping: self.stopping.map(|f| StopFade { done: f.done + self.piece_at, ..f }),
            variance: self.variance.as_deref(),
            mods: self.mods(),
            looped: self.looped.map(|r| (r.start, r.end)),
        }
    }

    /// tangents fork: the playhead moved from `from` to `to` without a seek: the same musical
    /// place at another tempo. Held notes and ringing plugins go on (see `begin_block`).
    pub fn moved(&mut self, from: Samples, to: Samples) {
        if self.last_end == from {
            self.last_end = to;
        }
    }

    /// tangents fork: the transport goes round its loop: the next block starts at `start` after
    /// the last one ended at `end`. Not a seek: nothing is silenced (see `begin_block`).
    pub fn loop_wrap(&mut self, end: Samples, start: Samples) {
        self.wrap = Some((end, start));
    }

    /// Silence what a seek leaves ringing, sync to the session and clear the block's accumulators.
    fn begin_block(&mut self, s: &Session, pos: Samples, frames: usize) {
        // While stopped (monitoring only) the position stands still: that is not a seek, and
        // notes played live keep sounding.
        let wrap = self.wrap.take();
        if !self.monitor_only {
            if pos != self.last_end && wrap == Some((self.last_end, pos)) {
                // Round the loop (tangents fork): seamless. Live keys go on sounding, voices
                // ring on, and a clip note still sounding at the loop's end sounds on into the
                // next pass for what it has left (see `Sounding::wrap`); notes already under way
                // at the loop's start are not struck again.
                let end = self.last_end;
                for st in self.strips.values_mut() {
                    let Strip { sounding, carry, .. } = st;
                    sounding.wrap(end, |left, p| {
                        if carry.len() < carry.capacity() {
                            carry.push((left, p));
                        }
                    });
                    st.wrapped = true;
                }
            } else if pos != self.last_end {
                // Seek: silence held notes and ringing plugins.
                for st in self.strips.values_mut() {
                    for i in st.instrument.iter_mut().chain(st.chain_b.iter_mut().filter_map(|b| b.instrument.as_mut())) {
                        i.plugin.all_notes_off();
                    }
                    st.held.clear();
                    st.carry.clear();
                    st.sounding.clear();
                    st.chase = true;
                    st.live.clear();
                }
            }
            self.last_end = pos.saturating_add(frames as i64);
        }
        self.ensure_synced(s);
        for (id, st) in self.strips.iter_mut().filter(|(_, st)| st.chain_b.is_some()) {
            drum_chains::begin(&mut st.chain_b, s.track(*id).map_or(0, |t| drum_chains::rows_on_b(s, t)), &mut self.retired);
        }
        for b in self.busses.values_mut() {
            b.age = send_automation::SignalAge::Empty;
            for c in b.buf.iter_mut() {
                c.iter_mut().take(frames).for_each(|x| *x = 0.0);
            }
        }
        for c in &mut self.main {
            c.iter_mut().take(frames).for_each(|x| *x = 0.0);
        }
    }

    /// Delay compensation for the independent strips (`work`), then route them back into the engine.
    fn compensate_delay(&mut self, s: &Session, work: &mut Vec<(usize, Strip)>, blk: Block) {
        let Block { pos, frames, .. } = blk;
        let pdc = s.edit.delay_compensation;
        if pdc {
            for t in s.tracks.iter().filter(|t| is_aux(t) && !t.inactive) {
                if let Some(st) = self.strips.get_mut(&t.id) {
                    note_insert_latency(t, st, pos, mods_of(&self.modulation, self.mod_live, &self.mod_at, &self.mod_end, self.mod_cell).track(t.id));
                }
            }
        }
        // The master faders' inserts delay the whole main mix, so their latency is part of the
        // mix's too (the faders run one after the other: it adds up).
        let mut lmax_m = 0usize;
        if pdc {
            for t in s.tracks.iter().filter(|t| t.kind == TrackKind::Master && !t.inactive) {
                if let Some(st) = self.strips.get_mut(&t.id) {
                    note_insert_latency(t, st, pos, mods_of(&self.modulation, self.mod_live, &self.mod_at, &self.mod_end, self.mod_cell).track(t.id));
                    lmax_m = lmax_m.saturating_add(st.latency);
                }
            }
        }
        let lmax_t = if pdc { work.iter().map(|(_, st)| st.latency).max().unwrap_or(0) } else { 0 };
        let lmax_a =
            if pdc { self.strips.iter().filter(|(id, _)| s.track(**id).is_some_and(is_aux)).map(|(_, st)| st.latency).max().unwrap_or(0) } else { 0 };
        self.track_latency = lmax_t;
        self.latency = lmax_t + lmax_a + lmax_m;
        // An aux that returns onto a bus delays it by the slowest aux return, so the tracks routed
        // to that bus wait as well (as the ones routed to the main mix do) and the bus lines up.
        self.aux_latency = lmax_a;
        self.aux_fed.clear();
        if pdc {
            for t in s.tracks.iter().filter(|t| is_aux(t) && is_live(t)) {
                if let Route::Bus(b) = &t.mixer.output
                    && !self.aux_fed.contains(b)
                {
                    self.aux_fed.push(*b);
                }
            }
        }
        for (i, st) in work.iter_mut() {
            let Some(t) = s.tracks.get(*i) else { continue };
            let ch = st.buf.len();
            st.align.set(lmax_t.saturating_sub(st.latency), ch);
            st.align.process(&mut st.buf, frames);
            st.send_post_age = st.send_post_age.delayed(st.align.len);
            if t.mixer.sends.iter().flatten().any(|x| x.pre_fader) || st.send_fed {
                st.align_pre.set(lmax_t.saturating_sub(st.latency), ch);
                st.align_pre.process(&mut st.pre, frames);
                st.send_pre_age = st.send_pre_age.delayed(st.align_pre.len);
            }
            let waits = match &t.mixer.output {
                Route::Main => true,
                Route::Bus(b) => self.aux_fed.contains(b),
                _ => false,
            };
            st.out_extra.set(if waits { lmax_a } else { 0 }, ch);
        }
        for (i, st) in work.iter_mut() {
            if let Some(t) = s.tracks.get(*i) {
                self.route_strip(t, st, pos, frames);
            }
        }
        for (i, st) in work.drain(..) {
            if let Some(t) = s.tracks.get(i) {
                self.strips.insert(t.id, st);
            }
        }
    }

    /// Phase 2: auxes in dependency order (they read busses).
    fn render_auxes(&mut self, s: &Session, order: &[usize], blk: Block) {
        let Block { pos, frames, .. } = blk;
        let pdc = s.edit.delay_compensation;
        let lmax_a = self.aux_latency;
        for t in order.iter().filter_map(|&i| s.tracks.get(i)).filter(|t| is_live(t)).filter(|t| is_aux(t)) {
            let Some(mut st) = self.strips.remove(&t.id) else { continue };
            if st.scratch.len() < self.max_block {
                st.scratch.resize(self.max_block, 0.0);
            }
            let live_in = self.live_input();
            let timed = watchdog::Timed::start(live_in.watchdog);
            process_strip(s, t, &mut st, &self.busses, &live_in, blk);
            timed.stop(t.id, None, blk.frames, live_in.sample_rate);
            let ch = st.buf.len();
            st.align.set(if pdc { lmax_a.saturating_sub(st.latency) } else { 0 }, ch);
            st.align.process(&mut st.buf, frames);
            st.send_post_age = st.send_post_age.delayed(st.align.len);
            st.out_extra.set(0, ch);
            self.route_strip(t, &mut st, pos, frames);
            self.strips.insert(t.id, st);
        }
    }

    /// tangents fork: the aux solo for the piece about to render (see `aux_solo`): the dry gain
    /// for each of its samples into `dry_ramp`; `dry_on` while any of it is not 1.
    fn aux_solo_piece(&mut self, s: &Session, pos: Samples, frames: usize) {
        let master = s.tracks.iter().find(|t| t.kind == TrackKind::Master && !t.inactive);
        let matrix = master.and_then(|m| self.mods().track(m.id).value(&ModParam::AuxSolo));
        let want = match (matrix, master.and_then(aux_solo::aux_solo_lane)) {
            (Some(v), _) => aux_solo::Want::Fixed(v >= 0.5),
            (None, Some(lane)) => aux_solo::Want::Lane(lane, pos),
            (None, None) => aux_solo::Want::Fixed(self.modulation.as_ref().is_some_and(|m| m.aux_solo)),
        };
        if std::mem::take(&mut self.dry_snap) {
            self.dry = aux_solo::start(want);
        }
        self.dry_on = self.dry != 1.0 || !want.off(frames);
        if !self.dry_on {
            return;
        }
        let step = 1.0 / (aux_solo::AUX_SOLO_RAMP_S * self.sample_rate).max(1.0);
        let n = frames.min(self.dry_ramp.len());
        self.dry = aux_solo::ramp(want, self.dry, step, &mut self.dry_ramp[..n]);
        for c in &mut self.main_wet {
            c.iter_mut().take(frames).for_each(|x| *x = 0.0);
        }
    }

    /// tangents fork: the dry signal faded by the aux solo, and the returns added back.
    fn aux_solo_join(&mut self, frames: usize) {
        if !self.dry_on {
            return;
        }
        for (d, w) in self.main.iter_mut().zip(&self.main_wet) {
            for ((x, y), g) in d.iter_mut().zip(w).zip(&self.dry_ramp).take(frames) {
                *x = *x * g + y;
            }
        }
    }

    /// Master faders process the main mix.
    fn render_masters(&mut self, s: &Session, blk: Block, at: usize) {
        let Block { pos, frames, .. } = blk;
        self.kept_piece = false;
        if let Some(feed) = &self.feed {
            for (m, f) in self.main.iter_mut().zip(feed) {
                for (d, x) in m.iter_mut().take(frames).zip(f.iter().skip(at)) {
                    *d += x;
                }
            }
        }
        // Master faders process the main mix.
        let transport = transport_at(s, pos, !self.monitor_only, self.recording);
        for t in s.tracks.iter().filter(|t| t.kind == TrackKind::Master && !t.inactive) {
            let mods = mods_of(&self.modulation, self.mod_live, &self.mod_at, &self.mod_end, self.mod_cell).track(t.id);
            // tg-duck inserts hear of their sources' notes first (see `duck`).
            let ducks = t.mixer.inserts.iter().flatten().any(|i| i.plugin == soundcraft_dsp::plugins::duck::DUCK_INFO.id);
            // So do the contraptions among them, of what strikes them (see `strikes`).
            let struck = self.strips.get(&t.id).is_some_and(|st| st.plugins.iter().flatten().any(|p| p.plugin.wants_key()));
            if (ducks || struck)
                && let Some(mut strip) = self.strips.remove(&t.id)
            {
                let live = self.live_input();
                duck::release(&mut strip.ducks, &strip.plugins);
                let (mut rank, mut struck_rank) = (0, 0);
                for (i, ins) in t.mixer.inserts.iter().enumerate() {
                    if let (Some(ins), Some(Some(slot))) = (ins, strip.plugins.get_mut(i))
                        && ins.active
                        && !ins.bypass
                        && !slot.failed
                    {
                        if slot.plugin.info().id == soundcraft_dsp::plugins::duck::DUCK_INFO.id {
                            apply_params(slot, ins, t, i, pos, mods.slot(i));
                            duck::feed_one(s, t, i, rank, slot, &mut strip.ducks, &live, blk);
                            rank += 1;
                        } else if slot.plugin.wants_key() {
                            apply_params(slot, ins, t, i, pos, mods.slot(i));
                            strip.strikes.feed(s, t, (i, struck_rank), (0, false), slot, &live, blk);
                            struck_rank += 1;
                        }
                    }
                }
                strip.strikes.follow(t, &live);
                self.strips.insert(t.id, strip);
            }
            if let Some(strip) = self.strips.get_mut(&t.id) {
                for (dst, src) in strip.buf.iter_mut().zip(self.main.iter()) {
                    if let (Some(d), Some(sr)) = (dst.get_mut(..frames), src.get(..frames)) {
                        d.copy_from_slice(sr);
                    }
                }
                let mut gr = 0.0f32;
                let mut brick = None;
                let mut tune = None;
                let mut dub = None;
                let mut duck = None;
                let mut chop = None;
                let mut basics = None;
                let mut amp = None;
                let mut contraptions = meter::Contraptions::default();
                // The levels along the chain (tangents fork): in, then out of each insert.
                let mut level = meter::loudest(&strip.buf, frames);
                let mut stages = meter::Stages { input: [level, 0.0], ..meter::Stages::default() };
                let divider = if self.capturing && !self.kept_piece { mastering::starts_at(&t.mixer.inserts) } else { usize::MAX };
                for (i, ins) in t.mixer.inserts.iter().enumerate() {
                    if i == divider {
                        // At main's fader, which comes after the mastering preview.
                        copy_with_gain(&[volume_level(t, mods)], pos, frames, f32::INFINITY, &strip.buf, &mut self.main);
                        keep(&self.main, frames, &mut self.kept, at);
                        self.kept_piece = true;
                    }
                    stages.set_out(i, level);
                    if let (Some(ins), Some(Some(slot))) = (ins, strip.plugins.get_mut(i))
                        && ins.active
                        && !ins.bypass
                        && !slot.failed
                    {
                        apply_params(slot, ins, t, i, pos, mods.slot(i));
                        slot.plugin.set_transport(&transport);
                        slot.plugin.process(&mut strip.buf, frames);
                        let failed = contain_failure(slot, &mut strip.buf, frames);
                        level = meter::loudest(&strip.buf, frames);
                        stages.set_out(i, level);
                        if failed {
                            strip.failures.record(i);
                            continue;
                        }
                        if gr == 0.0 {
                            gr = slot.plugin.gain_reduction_db();
                        }
                        if brick.is_none() {
                            brick = slot.plugin.brick_reading().map(|r| (i, r));
                        }
                        if tune.is_none() {
                            tune = slot.plugin.tune_reading().map(|r| (i, r));
                        }
                        if dub.is_none() {
                            dub = slot.plugin.dub_reading().map(|r| (i, r));
                        }
                        if duck.is_none() {
                            duck = slot.plugin.duck_reading().map(|r| (i, r));
                        }
                        if chop.is_none() {
                            chop = slot.plugin.chop_reading().map(|r| (i, r));
                        }
                        if basics.is_none() {
                            basics = slot.plugin.basics_reading().map(|r| (i, r));
                        }
                        if amp.is_none() {
                            amp = slot.plugin.amp_reading().map(|r| (i, r));
                        }
                        meter::take_contraption(&mut contraptions, i, slot.plugin.as_ref());
                    }
                }
                // Read at every sample, like track faders: a breakpoint acts on its own sample.
                copy_with_gain(&[volume_level(t, mods)], pos, frames, f32::INFINITY, &strip.buf, &mut self.main);
                let m = self.meters.entry(t.id).or_default();
                m.measure(&self.main, frames, gr);
                m.plugin_failures = strip.failures;
                m.brick = brick;
                m.tune = tune;
                m.dub = dub;
                m.duck = duck;
                m.chop = chop;
                m.basics = basics;
                m.amp = amp;
                m.contraptions = contraptions;
                m.stages = stages;
            }
        }
    }

    /// Add the metronome and copy the main mix to `out`.
    fn write_output(&mut self, s: &Session, blk: Block, out: &mut [Vec<f32>], at: usize) {
        let Block { pos, frames, .. } = blk;
        if self.capturing && !self.kept_piece {
            keep(&self.main, frames, &mut self.kept, at);
        }
        // Metronome: summed after the master fader, so it reaches the speakers without passing
        // through any track, send or insert. Only the playback engine sets `metronome`.
        // Not while monitoring only (transport stopped): the position does not advance there, so the
        // start of the same beat would repeat every block as a buzz.
        let click = self.click.unwrap_or_else(|| s.edit.click && (!s.edit.flag("click.only_during_record") || self.recording));
        self.clicked = self.metronome && !self.monitor_only && click;
        if self.clicked {
            // On its own first, then added to every channel (tangents fork: see `click_part`).
            for c in &mut self.click_buf {
                c.iter_mut().take(frames).for_each(|x| *x = 0.0);
            }
            click::render(s, pos, frames, &mut self.click_buf);
            if let Some(f) = self.stopping {
                stopping::fade_stop(&mut self.click_buf, frames, f.done + at, self.sample_rate);
            }
            if let Some(part) = self.click_buf.first() {
                for m in &mut self.main {
                    for (d, x) in m.iter_mut().zip(part).take(frames) {
                        *d += x;
                    }
                }
            }
        }
        // Output: min(out.len(), main channels) channels; any further output channels are silent.
        for (c, o) in out.iter_mut().enumerate() {
            let src = self.main.get(c);
            for i in 0..frames {
                let v = src.and_then(|m| m.get(i)).copied().unwrap_or(0.0);
                if let Some(d) = o.get_mut(at + i) {
                    *d = if v.is_finite() { v } else { 0.0 };
                }
            }
        }
        self.main_meter.measure(&self.main, frames, 0.0);
    }

    /// The delay-compensation latency written onto `bus`: the slowest track insert, plus the
    /// slowest aux return when an aux returns onto this bus.
    fn bus_latency(&self, bus: BusId) -> usize {
        self.track_latency + if self.aux_fed.contains(&bus) { self.aux_latency } else { 0 }
    }

    /// Copy one rendered block of `bus` into `out`. A missing bus stays silent.
    fn copy_bus(&self, bus: BusId, frames: usize, out: &mut [Vec<f32>], at: usize) {
        for o in out.iter_mut() {
            for x in o.iter_mut().skip(at).take(frames) {
                *x = 0.0;
            }
        }
        let Some(src) = self.busses.get(&bus) else { return };
        for (o, c) in out.iter_mut().zip(src.buf.iter()) {
            for i in 0..frames {
                let v = c.get(i).copied().unwrap_or(0.0);
                if let Some(d) = o.get_mut(at + i) {
                    *d = if v.is_finite() { v } else { 0.0 };
                }
            }
        }
    }

    /// Send, meter and pan a processed strip into the busses / main mix.
    fn route_strip(&mut self, t: &Track, strip: &mut Strip, pos: Samples, frames: usize) {
        let mods = mods_of(&self.modulation, self.mod_live, &self.mod_at, &self.mod_end, self.mod_cell).track(t.id);
        let m = self.meters.entry(t.id).or_default();
        m.measure(&strip.buf, frames, strip.gr);
        m.plugin_failures = strip.failures;
        m.brick = strip.read.brick;
        m.tune = strip.read.tune;
        m.dub = strip.read.dub;
        m.duck = strip.read.duck;
        m.chop = strip.read.chop;
        m.basics = strip.read.basics;
        m.basics_send = strip.send_reading;
        m.amp = strip.read.amp;
        m.contraptions = strip.read.contraptions;
        m.chain_b = strip.chain_b.as_ref().map(|b| b.read).unwrap_or_default();
        m.stages = strip.stages;
        let src_fmt = strip_format(t, strip.buf.len());
        let law = self.pan_law;
        for (i, snd) in t.mixer.sends.iter().enumerate() {
            let Some(snd) = snd else { continue };
            if strip.muted {
                continue;
            }
            // tg-basics' send path feeds every send from `pre`, whichever its tap (see `send_fx`).
            let pre = snd.pre_fader || strip.send_fed;
            let src = if pre { &strip.pre } else { &strip.buf };
            let age = if pre { strip.send_pre_age } else { strip.send_post_age };
            let clock = age.clock(pos);
            let Route::Bus(b) = &snd.target else { continue };
            let Some(dst) = self.busses.get_mut(b) else { continue };
            let ordinary = !src_fmt.is_ambisonic() && !dst.fmt.is_ambisonic();
            let mute = ordinary.then(|| send_automation::Reader::for_send(t, AutoParam::SendMute, i, clock.at(0))).flatten();
            if mute.is_none() && snd.mute {
                continue;
            }
            let lvl = match mods.value(&ModParam::Send(u8::try_from(i).unwrap_or(u8::MAX))) {
                Some(db) => db.clamp(soundcraft_dsp::MIN_DB, SEND_LEVEL_MAX_DB),
                None => send_level(t, i, snd.level_db, pos),
            };
            let gain = db_to_gain(lvl);
            if gain <= 0.0 {
                continue;
            }
            dst.age.include(age);
            let pan = (ordinary && src.len() == 1 && dst.fmt == ChannelFormat::Stereo)
                .then(|| send_automation::Reader::for_send(t, AutoParam::SendPan, i, clock.at(0)))
                .flatten();
            if let Some(pan) = pan {
                send_automation::apply_mono_stereo(src, frames, &mut dst.buf, gain, law, clock, pan, mute);
                continue;
            }
            // Mono sends use the send's own pan; stereo sends go straight to L/R.
            let stereo = if src.len() == 1 { [snd.pan, 0.0] } else { [-1.0, 1.0] };
            let surround = snd.surround.as_ref().or(if snd.follow_main_pan { t.mixer.surround.as_ref() } else { None });
            let m = build_matrix(src_fmt, src.len(), dst.fmt, dst.buf.len(), &PanSpec { stereo, surround }, law);
            if let Some(mute) = mute {
                send_automation::apply_gated(src, frames, &mut dst.buf, &m, gain, clock, mute);
            } else {
                apply_matrix(src, frames, &mut dst.buf, &m, gain);
            }
        }
        let src: &[Vec<f32>] = match &t.mixer.output {
            Route::Main | Route::Bus(_) if strip.out_extra.len > 0 => {
                if strip.outbuf.len() != strip.buf.len() {
                    strip.outbuf = vec![Vec::new(); strip.buf.len()];
                }
                for (d, src) in strip.outbuf.iter_mut().zip(strip.buf.iter()) {
                    d.clear();
                    d.extend_from_slice(src.get(..frames).unwrap_or(&[]));
                }
                strip.out_extra.process(&mut strip.outbuf, frames);
                &strip.outbuf
            }
            _ => &strip.buf,
        };
        let (dst, dst_fmt) = match &t.mixer.output {
            // The aux solo: the returns apart from the dry signal (see `aux_solo_piece`).
            Route::Main if self.dry_on && t.kind == TrackKind::Aux => (&mut self.main_wet, self.main_fmt),
            Route::Main => (&mut self.main, self.main_fmt),
            Route::Bus(b) => match self.busses.get_mut(b) {
                Some(d) => {
                    d.age.include(strip.send_post_age.delayed(strip.out_extra.len));
                    (&mut d.buf, d.fmt)
                }
                None => return,
            },
            _ => return,
        };
        let mut start = 0;
        while start < frames {
            let (at, end) = pan_segment(t, pos, start, frames);
            // A modulated pan is the track's one pan: a stereo track's two panners follow it as
            // the app's pan control moves them (centred: hard left and right).
            let stereo = match mods.value(&ModParam::Pan) {
                Some(p) if src.len() >= 2 => modulation::pans_for(p),
                Some(p) => [p.clamp(-1.0, 1.0), pan_at(t, 1, at)],
                None => pan_pair(t, src.len(), at),
            };
            let spec = PanSpec { stereo, surround: t.mixer.surround.as_ref() };
            let m = build_matrix(src_fmt, src.len(), dst_fmt, dst.len(), &spec, law);
            apply_matrix_span(src, start..end, dst, &m, 1.0);
            start = end;
        }
    }
}

std::thread_local! {
    static AUDIO_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The first `frames` of `main` (a mono one on both sides) into the capture from frame `at`.
fn keep(main: &[Vec<f32>], frames: usize, kept: &mut [Vec<f32>], at: usize) {
    for (c, d) in kept.iter_mut().enumerate() {
        if let (Some(d), Some(x)) = (d.get_mut(at..at + frames), main.get(c).or(main.first()).and_then(|x| x.get(..frames))) {
            d.copy_from_slice(x);
        }
    }
}

fn is_live(t: &Track) -> bool {
    !(t.kind == TrackKind::Master || t.inactive || t.kind == TrackKind::Vca)
}

fn is_aux(t: &Track) -> bool {
    matches!(t.kind, TrackKind::Aux | TrackKind::Folder)
}

/// Metronome: a short synthesized blip on every beat of the tempo map, accented on beat 1 of
/// each bar. Settings come from `setup.click_countoff` (`click.*` values).
mod click;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod send_age_tests;

#[cfg(test)]
mod grain_tests;

#[cfg(test)]
mod stretch_tests;

#[cfg(test)]
mod modulation_tests;

#[cfg(test)]
mod stops_tests;

#[cfg(test)]
mod duck_tests;

#[cfg(test)]
mod drum_chains_tests;

#[cfg(test)]
mod noise_key_tests;

#[cfg(test)]
mod strikes_tests;

#[cfg(test)]
mod wrap_tests;

#[cfg(test)]
mod touch_tests;

#[cfg(test)]
mod send_fx_tests;

#[cfg(test)]
mod note_index_tests;

#[cfg(test)]
mod watchdog_tests;

/// The matrix as evaluated for the piece being rendered, from the engine's fields (so it can be
/// read while other fields are borrowed).
fn mods_of<'a>(table: &'a Option<Arc<Modulation>>, live: bool, at: &'a [f32], end: &'a [f32], cell: Samples) -> Mods<'a> {
    match table {
        Some(m) if live => Mods::new(m, at, end, cell),
        _ => Mods::default(),
    }
}
