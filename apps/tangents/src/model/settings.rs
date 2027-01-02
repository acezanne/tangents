//! A track's own settings: key, scale, grid and shuffle that override the project's (the global
//! ones in the toolbar), each on its own. Unset, a setting follows the global one.
//!
//! Instruments can override all four; drum tracks grid and shuffle only (a drum row is not a
//! pitch of a scale, so a key would mean nothing there). An audio track's one-shot can also keep
//! playing across the arrangement's wraps ([`Keep`]). They are kept in the tangents file by
//! track id ([`Tracks`]).

use crate::model::grid::Grid;
use crate::model::notes::NoteKey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Every track's own settings, by track id (as text, for the JSON file). Tracks without any are
/// left out.
pub type Tracks = BTreeMap<String, TrackSettings>;

/// Track `id`'s own settings (none if it has none).
pub fn of(tracks: &Tracks, id: u64) -> TrackSettings {
    tracks.get(&id.to_string()).cloned().unwrap_or_default()
}

/// Gives track `id` the settings `s` (or takes them away, when it holds nothing).
pub fn put(tracks: &mut Tracks, id: u64, s: TrackSettings) {
    if s.keeps() {
        tracks.insert(id.to_string(), s);
    } else {
        tracks.remove(&id.to_string());
    }
}

/// `snapshot`'s settings (as an undo or redo brings them back) with the shuffle amounts of
/// `current`: the shuffle is a playing control like the global one, not an undo step, so undo
/// leaves it as it is.
pub fn restored(snapshot: &Tracks, current: &Tracks) -> Tracks {
    let mut out = Tracks::new();
    let ids: std::collections::BTreeSet<&String> = snapshot.keys().chain(current.keys()).collect();
    for id in ids {
        let mut s = snapshot.get(id).cloned().unwrap_or_default();
        s.swing = current.get(id).and_then(|c| c.swing);
        // How a track records is a setting of the moment too, not an undo step.
        s.rec = current.get(id).and_then(|c| c.rec);
        // So is the text in a pattern editor (applying it is the undo step).
        s.code = current.get(id).and_then(|c| c.code.clone());
        // A piano roll's view and input are of the moment too.
        s.roll_view = current.get(id).and_then(|c| c.roll_view);
        s.midi_in = current.get(id).and_then(|c| c.midi_in.clone());
        s.midi_rec = current.get(id).and_then(|c| c.midi_rec);
        if s.keeps() {
            out.insert(id.clone(), s);
        }
    }
    out
}

/// A drum sound's variations: the one it plays (none: the one most of its hits play, as before
/// there was a choice), and each variation's tune, decay, pan and level as last left (by
/// variation number; one never chosen plays the defaults). The variation playing has its values
/// in the session (the sampler's pad parameters): these are the others'.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PadVariations {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<u8>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<u8, [f32; 4]>,
}

/// What one track overrides (none: everything follows the project).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// A grid label ("1/16", "1/7").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<String>,
    /// Shuffle, 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swing: Option<f64>,
    /// An audio track's one-shot keeps playing across the arrangement's wraps (none: it starts
    /// again with every wrap, cut at the end).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep: Option<Keep>,
    /// An audio one-shot's time stretch the 90s sampler way: its length over the file's
    /// (0.25 to 8; none: its pitch is vari-speed and sets its length). See `soundcraft_mix::Grains`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stretch: Option<f64>,
    /// Its grain ("cycle") length in milliseconds (none: [`GRAIN_MS`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grain: Option<f64>,
    /// An audio loop's window into its file (none: the whole file loops).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<Window>,
    /// An audio loop's bar phase: its window begins on the bars `phase` + every loop length
    /// after (counted from the arrangement's start; a recorded loop keeps the bar it was
    /// recorded from). None: from its start, as laid out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<f64>,
    /// An audio loop keeps its pitch at any tempo, playing a stretched copy (see `stretching`);
    /// off: its vari-speed follows the tempo, pitch and all. Loops made in tangents start with
    /// it on; projects from before it have it off, and sound as they did.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_pitch: bool,
    /// An audio loop's seams play as cut: its crossfade (on unless this says, see
    /// `soundcraft_mix`'s `seams`) off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut_seams: bool,
    /// A keep-pitch loop's transposition: following the key, the chords, and its own pitch
    /// (see `app::transpose`; none: as recorded).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transpose: Option<Transpose>,
    /// An audio track's recording settings (none: the defaults).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rec: Option<Rec>,
    /// An instrument or drum track's MIDI out and its own sound (none: the defaults).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi: Option<MidiSetting>,
    /// An instrument's part in the chord field (none: it follows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chord_role: Option<crate::model::chords::Role>,
    /// An instrument or drum track's applied code pattern (see `pattern`; none: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// The text in its pattern editor, applied or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// A drum track's variance (see `app::variance`; none: never turned on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variance: Option<VarianceSetting>,
    /// A drum track's custom kit (see `kits`; none: a stock kit). Kept while the kit is
    /// missing, so the project still names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kit: Option<crate::kits::KitRef>,
    /// An audio track's file as it was dropped or chosen (its path then), kept as a note when
    /// the track plays a copy in the project (see `audio_files`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// A drum track's sounds with variations (a custom kit's): by sound ("bd"), the variation
    /// its panel plays and each variation's own values (see `app::drum_variations`). An undo
    /// step with the hits it moves.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variations: BTreeMap<String, PadVariations>,
    /// An instrument's notes its shapes render that sound otherwise: an imported MIDI file's
    /// exact timing and velocities (see `crate::midi_shapes`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Details>,
    /// A piano roll instrument (its notes drawn in its own lane; see `app::roll_tracks`), not a
    /// canvas shape instrument. The engine track is an instrument track either way.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub roll: bool,
    /// A piano roll instrument made since piano roll instruments take part in the chord field:
    /// unless its role says otherwise it follows the chords, as a canvas instrument does. Without
    /// it (one from an older project) it ignores them, so an old project sounds as it did.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub roll_chords: bool,
    /// Main's: the aux returns alone (see `app::aux_solo`), where neither the matrix nor a lane
    /// decides it. Absent (an older project): off. An undo step.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aux_solo: bool,
    /// A piano roll instrument's snap to scale: its notes sound at the nearest pitch of its key
    /// and scale (its own, or the project's), and live input plays and records that way. The
    /// notes stay as written (see `app::roll_tracks`). An undo step.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub snap: bool,
    /// The snap's mode: on, live input goes to the nearest tone of the chord that sounds instead
    /// of the scale's (the notes written are the chord role's to move). An undo step.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub snap_chord: bool,
    /// A piano roll instrument's take that ran longer than the arrangement, kept whole: it
    /// plays through, or a window of it loops (see `app::roll_take`). An undo step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<Arc<KeptTake>>,
    /// A piano roll instrument's recorded part longer than the arrangement, kept whole in its
    /// clip, and the window of it that plays (see `app::parts`). An undo step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<Part>,
    /// The part editor's snap, for a piano roll part or an audio loop's window (none: a quarter
    /// note). A setting of the moment, not an undo step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_snap: Option<PartSnap>,
    /// A piano roll instrument's lane view: its vertical scroll, from the top of pitch 119's row
    /// (negative above it), and row height (none: the key's default octave). A view setting, not an undo step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roll_view: Option<(f32, f32)>,
    /// A piano roll instrument's MIDI input: none (every input), a port's name, or "" (no input).
    /// A setting of the moment, not an undo step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_in: Option<String>,
    /// A piano roll instrument's recording settings (none: the defaults). A setting of the
    /// moment, not an undo step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_rec: Option<MidiRec>,
    /// Who the track is across versions of its project (see [`lineage`]): set when a version is
    /// made or a track is brought over; none, it is this project's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage: Option<String>,
    /// A multitrack group (see `crate::multitrack`): the track is the group's folder, its
    /// channels hidden audio tracks inside it, each with its input and its mute and solo within
    /// the group. An undo step with what it belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Group>,
    /// An instrument track's instruments that are not playing now, each kept whole as it was
    /// left (its parameters; a plug-in's state), by plugin id: the instrument switch puts one
    /// back as it was (see `app::inst_switch`). The session holds the playing one only. An undo
    /// step with the switch.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dormant: BTreeMap<String, soundcraft_engine::model::Insert>,
    /// The plug-in the instrument switch's "plug-in" position plays (its plugin id), once one
    /// was chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plug_in: Option<String>,
    /// The dormant instruments' hotspots and folds (their rows' keys, see `app::hotspots`), by
    /// plugin id: kept while the instrument switch plays another, put back when it plays that
    /// one again (see `app::inst_switch`). Tangents-only, an undo step with the switch.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dormant_rows: BTreeMap<String, DormantRows>,
}

/// A dormant instrument's rows as the hotspots kept them (see `TrackSettings::dormant_rows`):
/// the rows gathered, folded in its inspector, folded in the hotspots panel.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DormantRows {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hot: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folded: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hot_folded: Vec<String>,
}

/// A multitrack group's channels, in their order (the first on top).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub chans: Vec<Chan>,
}

/// One channel of a multitrack group: its hidden audio track, the input it records from, and
/// its own mute and its solo within the group (the engine track's mute is what is heard: its
/// own, or another channel's solo).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chan {
    pub track: u64,
    /// The input channel it records from, from 0.
    pub input: usize,
    pub mute: bool,
    pub solo: bool,
}

/// The lineage id of track `id` of project `project`: the same track in every version of the
/// project (a version records its tracks' when it is made, and a track brought over keeps its
/// own), and a new one for a track added or duplicated since ("<project id>:<track id>", unique:
/// track ids are never reused in a project).
pub fn lineage(tracks: &Tracks, project: &str, id: u64) -> String {
    tracks.get(&id.to_string()).and_then(|s| s.lineage.clone()).unwrap_or_else(|| format!("{project}:{id}"))
}

/// A piano roll instrument's recorded part (see `app::parts`), in ticks from its clip's start:
/// the whole of it is in the clip; the window `from .. from + window` plays, cycling at its own
/// length, its beginning sounding at timeline tick `anchor` (longer than the arrangement it
/// plays through the loop wraps, as a long audio loop does).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub len: i64,
    pub from: i64,
    pub window: i64,
    pub anchor: i64,
}

impl Part {
    /// The whole part, `len` ticks, from the arrangement's start.
    pub fn whole(len: i64) -> Part {
        Part { len, from: 0, window: len, anchor: 0 }
    }

    /// Its start: where in its window (ticks from the window's beginning, `0 ≤ start <
    /// window`) playback begins when the arrangement plays from the top. The window's beginning
    /// sounds on timeline tick `anchor` and every window length from it, so the top is
    /// `-anchor` into it: the anchor is the start, kept the other way round.
    pub fn start(&self) -> i64 {
        (-self.anchor).rem_euclid(self.window.max(1))
    }

    /// The part with start `start` (clamped into its window; see [`Part::start`]).
    pub fn with_start(self, start: i64) -> Part {
        let w = self.window.max(1);
        Part { anchor: (-start.clamp(0, w - 1)).rem_euclid(w), ..self }
    }
}

/// The part editor's snap: off, or a note value (see [`PartSnap::beats`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartSnap {
    Off,
    Sixteenth,
    Eighth,
    #[default]
    Quarter,
    Half,
    Bar,
}

impl PartSnap {
    pub const ALL: [PartSnap; 6] = [PartSnap::Off, PartSnap::Sixteenth, PartSnap::Eighth, PartSnap::Quarter, PartSnap::Half, PartSnap::Bar];

    pub fn label(self) -> &'static str {
        match self {
            PartSnap::Off => "off",
            PartSnap::Sixteenth => "1/16",
            PartSnap::Eighth => "1/8",
            PartSnap::Quarter => "1/4",
            PartSnap::Half => "1/2",
            PartSnap::Bar => "bar",
        }
    }

    /// Its step in ticks for bars `bar` ticks long (off: none).
    pub fn ticks(self, bar: i64) -> Option<i64> {
        let q = soundcraft_time::TICKS_PER_QUARTER;
        match self {
            PartSnap::Off => None,
            PartSnap::Sixteenth => Some(q / 4),
            PartSnap::Eighth => Some(q / 2),
            PartSnap::Quarter => Some(q),
            PartSnap::Half => Some(2 * q),
            PartSnap::Bar => Some(bar.max(1)),
        }
    }
}

/// A piano roll take longer than the arrangement, kept whole (see `app::roll_take`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptTake {
    /// Its notes as played through: (start, length, pitch, velocity), in ticks on the timeline.
    pub notes: Vec<(i64, i64, u8, u8)>,
    /// The bars it spans: from the bar it began on up to its end.
    pub first_bar: i64,
    pub end_bar: i64,
    /// The arrangement's bars without it (what a loop keeps) and with it (playing through).
    pub bars: i64,
    pub grown: i64,
    /// A bar's ticks when it was made.
    pub bar_ticks: i64,
    /// Looping: the window's first bar (the window is `bars` long). None: it plays through.
    pub window: Option<i64>,
    /// The notes it put in the clip, (pitch, start, length). While they are all there the take
    /// is what the track plays; once one of them is edited by hand, the notes are the track's
    /// own and the take no longer chooses.
    pub placed: Vec<(u8, i64, i64)>,
}

/// A note a shape renders on the grid that sounds otherwise: `at` (as rendered) plays as `key`,
/// at `velocity`. Saved as seven numbers: at's pitch, start, length, key's, the velocity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail(pub u8, pub i64, pub i64, pub u8, pub i64, pub i64, pub u8);

impl Detail {
    pub fn new(at: NoteKey, key: NoteKey, velocity: u8) -> Detail {
        Detail(at.pitch, at.start, at.length, key.pitch, key.start, key.length, velocity)
    }

    pub fn at(&self) -> NoteKey {
        NoteKey { pitch: self.0, start: self.1, length: self.2 }
    }

    pub fn key(&self) -> NoteKey {
        NoteKey { pitch: self.3, start: self.4, length: self.5 }
    }

    pub fn velocity(&self) -> u8 {
        self.6
    }
}

/// A track's [`Detail`]s, shared: settings are copied often, and a long file has thousands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details(pub Arc<Vec<Detail>>);

impl Serialize for Details {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.as_slice().serialize(s)
    }
}

impl<'de> Deserialize<'de> for Details {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Vec::<Detail>::deserialize(d).map(|v| Details(Arc::new(v)))
    }
}

/// A drum track's variance: on or off, where its pad's puck is, and its seed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VarianceSetting {
    pub on: bool,
    /// 0 (the source) to 1 (busy): the pad's up.
    pub intensity: f32,
    /// 0 (ruled) to 1 (random): the pad's across.
    pub predict: f32,
    pub seed: u64,
}

impl Default for VarianceSetting {
    fn default() -> Self {
        VarianceSetting { on: false, intensity: VARIANCE_DEFAULT.1, predict: VARIANCE_DEFAULT.0, seed: 1 }
    }
}

/// Where a variance pad's puck starts and a double-click puts it: (predictability, intensity).
pub const VARIANCE_DEFAULT: (f32, f32) = (0.25, 0.4);

impl VarianceSetting {
    /// Where the puck rests: the controls where no lane says otherwise.
    pub fn controls(&self) -> soundcraft_mix::variance_engine::Controls {
        soundcraft_mix::variance_engine::Controls { intensity: self.intensity.clamp(0.0, 1.0), predict: self.predict.clamp(0.0, 1.0) }
    }
}

/// Where an instrument or drum track sounds: its own instrument ("internal"), a MIDI device
/// ("midi out", on an output port and channel), or both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MidiSetting {
    pub internal: bool,
    pub out: bool,
    /// The output port, by name (it may be missing or disabled now: kept all the same).
    pub port: Option<String>,
    /// 1–16.
    pub channel: u8,
    /// The device it plays, by maker and name (it may be missing now: kept all the same; see
    /// `device_data`). None: none chosen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<crate::device_data::DeviceRef>,
    /// The device's parameters as set here, by parameter key, in the device's own numbers. A
    /// parameter not here is unset: nothing is sent for it until it is moved.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, u16>,
    /// Parameters pinned to the front, in the order pinned.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<String>,
    /// Parameters with a controller and an NRPN sent on the one named here (else the finer).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub via: BTreeMap<String, crate::device_data::Via>,
    /// Send every set value when the project opens.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub send_on_open: bool,
    /// Select the null parameter after each NRPN value (for devices that want it).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub nrpn_null: bool,
    /// A drum track's rows go out on the device's own drum notes (its triggers file).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub device_notes: bool,
    /// The named device of the port this sends to (see `model::rig`), when one was chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
}

impl Default for MidiSetting {
    fn default() -> Self {
        MidiSetting {
            internal: true,
            out: false,
            port: None,
            channel: 1,
            device: None,
            values: BTreeMap::new(),
            pinned: Vec::new(),
            via: BTreeMap::new(),
            send_on_open: false,
            nrpn_null: false,
            device_notes: false,
            rig: None,
        }
    }
}

/// A loop's window into its file, in bars at the loop's speed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub from: f64,
    pub bars: f64,
}

/// How an audio track records: its input (a take starts at once, see `app::record`). Fields of
/// older files (bars to wait, bars to record, the click) are read past.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rec {
    /// The first input channel, from 0 (stereo: it and the next).
    pub channel: usize,
    pub stereo: bool,
    /// Input gain, dB.
    pub gain_db: f64,
    /// Hear the input through the track while recording (off: feedback from a built-in
    /// microphone and speakers).
    pub monitor: bool,
    /// Multitrack: every picked input channel records into a file of its own (see
    /// `crate::multitrack`); off, `channel` and `stereo` say what is recorded.
    pub multi: bool,
    /// The picked input channels, a bit each (bit 0: input 1).
    pub picks: u16,
}

/// How a piano roll instrument records (see `app::roll_record`). Fields of older files (the
/// count-in, the take's bars, play through, replace, snap, the click) are read past.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MidiRec {
    /// Add (overdub): the track's notes keep playing while it records, and the take is merged
    /// into them. Off: they are muted, and the take replaces them.
    pub add: bool,
    /// A drum track's take replaces its hits (off: adds, the default for drums; see
    /// `app::drum_record`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub drum_replace: bool,
    /// A drum track's hits recorded hard on the grid (off: their played timing kept as offsets).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub drum_grid: bool,
    /// The take is of notes heard in the audio input, not of what the MIDI devices play (see
    /// `app::sing`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub audio: bool,
    /// What a piano roll's take snaps to, from MIDI or the audio input (off: as played).
    #[serde(skip_serializing_if = "Quant::is_off")]
    pub quantize: Quant,
    /// How the audio input is heard as notes, there and on the canvas.
    #[serde(skip_serializing_if = "Sing::is_default")]
    pub sing: Sing,
}

/// How a voice or an instrument on the audio input is heard as notes (see `app::sing`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sing {
    /// The input channel (0: the first).
    pub channel: usize,
    /// A bass line (else a lead), as the extraction's two kinds.
    pub bass: bool,
    /// Octaves up or down (none: auto, a bass line into c2-b2, a lead as it is).
    pub octave: Option<i8>,
    /// The level a note is struck at (dBFS).
    pub gate_db: i32,
    /// What the notes drawn on the canvas snap to (a piano roll's take: `MidiRec::quantize`).
    pub quantize: Quant,
    /// The notes sound while they come in (off: they are only written down).
    pub hear: bool,
}

impl Default for Sing {
    fn default() -> Self {
        Sing { channel: 0, bass: false, octave: None, gate_db: -36, quantize: Quant::Grid, hear: true }
    }
}

/// What played notes snap to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quant {
    /// Nothing: as played.
    #[default]
    Off,
    /// The track's grid.
    Grid,
    Quarter,
    Eighth,
    EighthTriplet,
    Sixteenth,
    SixteenthTriplet,
    ThirtySecond,
}

impl Quant {
    const ALL: [Quant; 8] = [
        Quant::Off,
        Quant::Grid,
        Quant::Quarter,
        Quant::Eighth,
        Quant::EighthTriplet,
        Quant::Sixteenth,
        Quant::SixteenthTriplet,
        Quant::ThirtySecond,
    ];

    fn is_off(&self) -> bool {
        *self == Quant::Off
    }

    /// The grid it is, on a track whose own is `own` (none: off).
    pub fn grid(self, own: crate::model::grid::Grid) -> Option<crate::model::grid::Grid> {
        let (den, triplet) = match self {
            Quant::Off => return None,
            Quant::Grid => return Some(own),
            Quant::Quarter => (4, false),
            Quant::Eighth => (8, false),
            Quant::EighthTriplet => (8, true),
            Quant::Sixteenth => (16, false),
            Quant::SixteenthTriplet => (16, true),
            Quant::ThirtySecond => (32, false),
        };
        Some(crate::model::grid::Grid { den, triplet })
    }

    pub fn label(self) -> String {
        match self {
            Quant::Off => "off".into(),
            Quant::Grid => "grid".into(),
            q => q.grid(crate::model::grid::Grid::default()).map(crate::model::grid::Grid::label).unwrap_or_default(),
        }
    }

    /// The next one (`up`) or the one before, if there is one.
    pub fn stepped(self, up: bool) -> Option<Quant> {
        let i = Quant::ALL.iter().position(|q| *q == self)?;
        Quant::ALL.get(if up { i + 1 } else { i.checked_sub(1)? }).copied()
    }
}

impl Sing {
    fn is_default(&self) -> bool {
        *self == Sing::default()
    }
}

/// The grain length a one-shot stretches with unless it has its own, in milliseconds.
pub const GRAIN_MS: f64 = 28.0;

/// How a one-shot that keeps playing goes on at its own end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Keep {
    /// From its beginning again, cycling at its own length.
    Repeat,
    /// Silent, until playback starts again.
    Once,
}

impl Keep {
    /// Whether it begins again at its end.
    pub fn repeats(self) -> bool {
        self == Keep::Repeat
    }
}

/// A loop's transposition settings (see `app::transpose`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transpose {
    /// Moves with the project key's root (from `key`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow_key: bool,
    /// Moves with the chord field's root (the bass of the chord in force).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow_chords: bool,
    /// Its own transposition, semitones (−12…+12).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pitch: i8,
    /// The key root it was recorded in (made or imported; for older loops, the key when
    /// following was first switched on): no transposition in this key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<u8>,
}

fn is_zero(v: &i8) -> bool {
    *v == 0
}

impl Transpose {
    /// Moves the loop at all.
    pub fn moves(&self) -> bool {
        self.follow_key || self.follow_chords || self.pitch != 0
    }
}

/// The project's own settings, which tracks follow unless they override them.
#[derive(Clone, Debug, PartialEq)]
pub struct Global {
    pub root: u8,
    pub mode: String,
    pub grid: Grid,
    pub swing: f32,
}

/// The settings a track plays and draws with.
#[derive(Clone, Debug, PartialEq)]
pub struct Effective {
    pub root: u8,
    pub mode: String,
    pub grid: Grid,
    pub swing: f32,
}

impl TrackSettings {
    /// Whether any of key, scale, grid or shuffle is overridden.
    pub fn overrides(&self) -> bool {
        self.root.is_some()
            || self.mode.is_some()
            || self.grid.is_some()
            || self.swing.is_some()
            || self.keep.is_some()
            || self.stretch.is_some()
            || self.grain.is_some()
            || self.window.is_some()
            || self.phase.is_some()
            || self.rec.is_some()
            || self.midi.is_some()
            || self.chord_role.is_some()
    }

    /// Whether there is anything to keep: an override, or a code pattern or its text.
    pub fn keeps(&self) -> bool {
        self.lineage.is_some()
            || self.overrides()
            || self.keep_pitch
            || self.cut_seams
            || self.transpose.is_some()
            || self.pattern.is_some()
            || self.code.is_some()
            || self.variance.is_some()
            || self.kit.is_some()
            || self.origin.is_some()
            || self.detail.is_some()
            || self.roll
            || self.aux_solo
            || self.snap
            || self.take.is_some()
            || self.part.is_some()
            || self.part_snap.is_some()
            || self.roll_view.is_some()
            || self.midi_in.is_some()
            || self.midi_rec.is_some()
            || !self.dormant.is_empty()
            || !self.dormant_rows.is_empty()
            || self.plug_in.is_some()
    }

    /// The time stretch this track asks for, if any (within the engine's ranges).
    pub fn grain_set(&self) -> Option<soundcraft_mix::GrainSet> {
        let stretch = self.stretch?;
        Some(soundcraft_mix::GrainSet { stretch, grain: self.grain.unwrap_or(GRAIN_MS) / 1000.0 }.clamped())
    }

    /// The overridden grid, if it reads as one.
    pub fn grid(&self) -> Option<Grid> {
        self.grid.as_deref().and_then(Grid::parse)
    }

    /// This track's settings: its own where it has them, else `global`'s.
    pub fn effective(&self, global: &Global) -> Effective {
        Effective {
            root: self.root.map_or(global.root, |r| r % 12),
            mode: self.mode.clone().unwrap_or_else(|| global.mode.clone()),
            grid: self.grid().unwrap_or(global.grid),
            swing: self.swing.map_or(global.swing, |s| s.clamp(0.0, 1.0) as f32),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Global, TrackSettings, Tracks, of, put, restored};
    use crate::model::grid::Grid;

    fn global() -> Global {
        Global { root: 0, mode: "minor".into(), grid: Grid::default(), swing: 0.3 }
    }

    #[test]
    fn each_setting_follows_the_global_one_unless_overridden() {
        let none = TrackSettings::default();
        let e = none.effective(&global());
        assert_eq!((e.root, e.mode.as_str(), e.grid, e.swing), (0, "minor", Grid::default(), 0.3));
        assert!(!none.overrides());
        let some = TrackSettings { root: Some(7), grid: Some("1/7".into()), swing: Some(0.0), ..TrackSettings::default() };
        let e = some.effective(&global());
        assert_eq!((e.root, e.mode.as_str(), e.grid.steps().n, e.swing), (7, "minor", 7, 0.0), "the scale still follows");
        assert!(some.overrides());
        let junk = TrackSettings { grid: Some("1/99".into()), ..TrackSettings::default() };
        assert_eq!(junk.effective(&global()).grid, Grid::default(), "an unreadable grid follows");
    }

    #[test]
    fn a_file_without_them_reads_as_none() {
        let s: TrackSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, TrackSettings::default());
        assert_eq!(serde_json::to_string(&TrackSettings::default()).unwrap(), "{}");
        let mut t = Tracks::new();
        put(&mut t, 5, TrackSettings { swing: Some(0.5), ..TrackSettings::default() });
        assert_eq!(serde_json::to_string(&t).unwrap(), r#"{"5":{"swing":0.5}}"#);
        assert_eq!(of(&t, 5).swing, Some(0.5));
        put(&mut t, 5, TrackSettings::default());
        assert!(t.is_empty(), "a track that overrides nothing is left out");
    }

    #[test]
    fn older_recording_settings_still_load() {
        let old = r#"{"rec":{"channel":2,"stereo":true,"gain_db":3.0,"monitor":true,"wait":4,"bars":null,"click":true,"multi":false,"picks":0},
            "midi_rec":{"wait":1,"bars":4,"through":true,"replace":true,"snap":true,"click":false}}"#;
        let s: TrackSettings = serde_json::from_str(old).unwrap();
        let rec = s.rec.unwrap();
        assert_eq!((rec.channel, rec.stereo, rec.monitor), (2, true, true));
        assert_eq!(s.midi_rec, Some(super::MidiRec::default()), "replace was the old default's opposite: add starts off");
        let add: TrackSettings = serde_json::from_str(r#"{"midi_rec":{"add":true}}"#).unwrap();
        assert!(add.midi_rec.unwrap().add);
    }

    #[test]
    fn undo_brings_back_key_scale_and_grid_but_leaves_the_shuffle() {
        let mut before = Tracks::new();
        put(&mut before, 1, TrackSettings { grid: Some("1/7".into()), ..TrackSettings::default() });
        let mut now = Tracks::new();
        put(&mut now, 1, TrackSettings { root: Some(2), swing: Some(0.4), ..TrackSettings::default() });
        put(&mut now, 2, TrackSettings { swing: Some(0.1), ..TrackSettings::default() });
        let r = restored(&before, &now);
        assert_eq!(of(&r, 1), TrackSettings { grid: Some("1/7".into()), swing: Some(0.4), ..TrackSettings::default() });
        assert_eq!(of(&r, 2).swing, Some(0.1));
        assert_eq!(r.len(), 2);
    }
}
