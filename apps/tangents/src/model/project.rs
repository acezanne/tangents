//! Projects on disk. Each project is a folder under the tangents data folder
//! (`~/Library/Application Support/tangents/projects/<id>/` on macOS) holding the engine's
//! session (`session.scraft`: tracks, notes, drum hits, tempo, meter, key, instruments and their
//! settings) and a small tangents file (`tangents.json`) with what the engine does not store:
//! the name, the grid, the muted drum rows, the canvas (its shapes and whether the editor shows
//! it), timestamps, and a summary for the project list.
//!
//! Versions: 1 had no canvas; 2 adds `shapes`, `editor` and `active` (and later `swing`). Every
//! addition has a default, so a version 1 file opens with no shapes in the piano roll. 3 gives
//! the first instrument the signature red by default: an older file opens with the old violet
//! kept for it (pinned among its `colors`).
//!
//! Versions of a project (a "new version" of another) carry their `lineage`: the parent's id and
//! name then, when, the parent's history step then, and the family (the root's id), so families
//! group without walking chains and nothing is written to the parent. See `Store::new_version`.
//!
//! Beside the projects, `prefs.json` keeps the app's own settings (`Prefs`): whether the
//! spectrum shows, the colour picker's custom colours, and so on.

use crate::model::grid::Grid;
use crate::model::shapes::Shape;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const META_FILE: &str = "tangents.json";
pub const SESSION_FILE: &str = "session.scraft";
const LAST_FILE: &str = "last";
const PREFS_FILE: &str = "prefs.json";
/// Where a settings file that cannot be read is kept (see [`Store::prefs`]).
pub const PREFS_BAD: &str = "prefs.unreadable.json";
/// Where a tangents file that cannot be read is kept when the project is recovered from its
/// history (see `history::recover_meta`).
pub const META_BAD: &str = "tangents.unreadable.json";

/// The inspector's layout as kept: the fx tab shown (else sound), two columns, the hotspots'
/// column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InspectorPrefs {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fx: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub two_columns: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hotspots_column: bool,
}

/// The app's settings, the same whichever project is open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    /// The spectrum behind the window (older files; see `visual`).
    #[serde(default = "yes")]
    pub spectrum: bool,
    /// What is drawn behind the window (None: from `spectrum`, as older files kept it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual: Option<Visual>,
    /// MIDI output ports the tracks may send to (by name); the others are left alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub midi_outputs: Vec<String>,
    /// The devices' control panels, by device (see `app::control_panel`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub control_panels: std::collections::BTreeMap<String, crate::model::control_panel::Panel>,
    /// The chord field shows its whole matrix (folded: the basic row only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chords_open: bool,
    /// The chord panel's "play on hover": a chord sounds when the pointer rests on it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chords_hover_play: bool,
    /// The folder the last export or session record went to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub export_dir: Option<String>,
    /// A session record leaves out the silence at its start and end.
    #[serde(default = "yes")]
    pub session_trim: bool,
    /// The audio devices (per machine; each `None` is the system default).
    #[serde(default, skip_serializing_if = "is_default_audio")]
    pub audio: soundcraft_playback::AudioConfig,
    /// The audio device's rate is left as it is (off: the default, the device is asked for the
    /// open project's rate where it can run at it; see `app::devices`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub device_rate_as_is: bool,
    /// The colour picker's custom colours ("#rrggbb"), by slot; `None` is an empty slot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_colors: Vec<Option<String>>,
    /// tg-brick shows its loudness readout (every instance).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub brick_lufs: bool,
    /// How far the app round a floating contraption is dimmed, 0 … 1 (None: the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contraption_aura: Option<f32>,
    /// Notes do not move the exciters of a floating contraption.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub contraption_notes_still: bool,
    /// A floating contraption's motion is drawn tamer (reduce motion).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub contraption_calm: bool,
    /// The piano room's candles pad and floating roll (None: their defaults).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub piano_room: Option<PianoRoomPrefs>,
    /// Where the matrix window was last (its place and size, in logical points).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matrix_window: Option<WindowPlace>,
    /// Where the super matrix window was last (see `app::super_matrix`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub super_window: Option<WindowPlace>,
    /// Its chords from outside the scale are drawn like the others, not dimmed.
    /// (The default, as the bright cells below.)
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub super_dim_off: bool,
    /// Its cells are filled with their notes' colours (see `app::bright_block`).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub super_bright: bool,
    /// Its display options and its side panel.
    #[serde(default, skip_serializing_if = "crate::model::super_chords::SheetLook::is_default")]
    pub super_look: crate::model::super_chords::SheetLook,
    /// Where the audio loop dialog was last, in the main window (see `app::loop_dialog`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_dialog: Option<WindowPlace>,
    /// Dropped audio is used where it is, not copied into the project (see `audio_files`;
    /// a portable data folder copies all the same).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub copy_audio_off: bool,
    /// MIDI input ports the controllers leave alone (by name; the others are listened to).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub midi_inputs_off: Vec<String>,
    /// How the phone's mobile canvas is played and calibrated, where it is not the default (see
    /// `remote::scheme`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub phone: std::collections::BTreeMap<String, f64>,
    /// The phone link's secure address is on, and the one shown.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub phone_secure: bool,
    /// The gamepads' sticks' dead zone (None: the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dead_zone: Option<f32>,
    /// macOS: gamepads through gilrs only, not Apple's GameController.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub game_controller_off: bool,
    /// Gamepads whose general controls (d-pad and face buttons) are off, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gamepad_keys_off: Vec<String>,
    /// The wave tool's mode (see `model::wave`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wave_kind: Option<crate::model::wave::WaveKind>,
    /// The smoothing new brush strokes get, 0 to 1 (None: the default; see `app::brush`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brush_smooth: Option<f32>,
    /// The expression new brush strokes get, 0 to 1 (None: 0), and their tip (a flat nib's
    /// angle in degrees; None: round; see `app::brush`, `model::ink`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brush_expression: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brush_tip: Option<f32>,
    /// The drawing tools' aids: note per grid step, a grid of their own, the wave's period
    /// (see `model::draw_aids`).
    #[serde(default, skip_serializing_if = "crate::model::draw_aids::DrawAids::is_default")]
    pub draw_aids: crate::model::draw_aids::DrawAids,
    /// Where the tool switcher sits (None: down the left; see `state::ToolsLayout`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools_layout: Option<crate::state::ToolsLayout>,
    /// The key panel's tablature instrument (None: guitar; see `app::key_panel`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_instrument: Option<crate::model::spelling::TabInstrument>,
    /// The devices chosen lately for "midi out" tracks, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_devices: Vec<crate::device_data::DeviceRef>,
    /// The devices behind this machine's MIDI interfaces, by port (see `model::rig`).
    #[serde(default, skip_serializing_if = "crate::model::rig::Rig::is_empty")]
    pub rig: crate::model::rig::Rig,
    /// "connected devices" folded to its lights: `None` (never touched) is folded; a fold or
    /// unfold by hand is kept. (Before this was an `Option`, only `true` was ever written, so old
    /// prefs that say `true` stay folded and those that say nothing get the new default.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_folded: Option<bool>,
    /// The inspector's layout (see `app::inspector_tabs`): None, the default (the sound tab,
    /// one column).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspector: Option<InspectorPrefs>,
    /// The look: light or dark, the backdrop, each mode's colours (see `model::theme`).
    #[serde(default = "crate::model::theme::ThemePrefs::unsaved")]
    pub theme: crate::model::theme::ThemePrefs,
    /// Autorepeat turned off in the piano rolls (on by default, see `app::autorepeat`). Before, it
    /// was off by default and kept as `autorepeat_roll`, which is no longer read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub autorepeat_roll_off: bool,
    /// Autorepeat turned off on the drum grids and the canvas (on by default).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub autorepeat_off: bool,
    /// Drawing past the arrangement's end wraps round to its start turned off (on by default,
    /// see `app::wrap_draw`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wrap_draw_off: bool,
    /// The view following the playhead turned off (on by default, see `app::follow`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow_off: bool,
    /// How much the bug dances, 0 (idling only) to 1 (None: 1, in full; see `app::bug`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bug_dance: Option<f32>,
    /// The events lane: hidden, open, its categories (None: its defaults; see `app::events`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<crate::model::events::EventPrefs>,
    /// A session's page: how it shows the sound, the export's format (see `app::session_page`).
    #[serde(default, skip_serializing_if = "is_default_page")]
    pub session_page: SessionPagePrefs,
}

/// What a session's page keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionPagePrefs {
    pub style: crate::model::sound_view::Style,
    pub format: crate::encode::Format,
}

fn is_default_page(p: &SessionPagePrefs) -> bool {
    *p == SessionPagePrefs::default()
}

/// The picture of the main output behind the window: the bottom-left button steps through
/// them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visual {
    /// The spectrum: one thin trace low on the window.
    #[default]
    Spectrum,
    /// The waveform: an oscilloscope's line.
    Scope,
    /// The spectrum's peaks as faint points drifting up into the stars.
    Drift,
    Off,
}

impl Visual {
    pub const ALL: [Visual; 4] = [Visual::Spectrum, Visual::Scope, Visual::Drift, Visual::Off];

    /// The button's next one.
    pub fn next(self) -> Visual {
        match self {
            Visual::Spectrum => Visual::Scope,
            Visual::Scope => Visual::Drift,
            Visual::Drift => Visual::Off,
            Visual::Off => Visual::Spectrum,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Visual::Spectrum => "spectrum",
            Visual::Scope => "waveform",
            Visual::Drift => "drift",
            Visual::Off => "off",
        }
    }

    pub fn parse(s: &str) -> Option<Visual> {
        Visual::ALL.into_iter().find(|v| v.name() == s || format!("{v:?}").eq_ignore_ascii_case(s))
    }
}

impl Prefs {
    /// What is drawn behind the window.
    pub fn visual(&self) -> Visual {
        self.visual.unwrap_or(if self.spectrum { Visual::Spectrum } else { Visual::Off })
    }

    /// Keeps `v` (and `spectrum` for older builds reading the file).
    pub fn set_visual(&mut self, v: Visual) {
        self.visual = Some(v);
        self.spectrum = v != Visual::Off;
    }
}

/// A window's place on screen (once it has moved) and size, in logical points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowPlace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<(f32, f32)>,
    pub w: f32,
    pub h: f32,
}

fn is_default_audio(a: &soundcraft_playback::AudioConfig) -> bool {
    *a == soundcraft_playback::AudioConfig::default()
}

/// The piano room's remembered settings (see `app::piano_room`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PianoRoomPrefs {
    /// The candles pad's puck, 0 … 1 across and up (the low corner, 0 0, is dim).
    pub candles: (f32, f32),
    /// The floating roll's height, points.
    pub roll_h: f32,
    /// The candles (and their flames) not drawn; their light stays.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub candles_hidden: bool,
    /// Per theme mode, the room's own background and line colours (as the theme's colours are
    /// kept: "#rrggbb", `None` the default).
    #[serde(default, skip_serializing_if = "RoomColors::is_default")]
    pub dark: RoomColors,
    #[serde(default, skip_serializing_if = "RoomColors::is_default")]
    pub light: RoomColors,
    /// Where the candles stand on the floor, (x, z) metres each, left then right (`None`: their
    /// places at first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candle_at: Option<[[f32; 2]; 2]>,
    /// The floor pad's puck, 0 … 1 across (extent) and up (fade length) (`None`: the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<(f32, f32)>,
    /// The room's key for snap to scale: root (0 = C) and scale (`None`: C major), and the
    /// two switches (notes played live, a file's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<(u8, String)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub snap_live: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub snap_file: bool,
    /// The piano as it was once kept ("sketch", "lines" or "real"), read only to set the two
    /// sliders below when they are not kept (never written).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub piano: Option<String>,
    /// The piano's lines and textures sliders (0 … 1, `None` the default); its wood colour
    /// ("#rrggbb", `None` the mahogany) and gloss (0 … 1, `None` the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub textures: Option<f32>,
    /// Tone drawn as pen hatching on the piano, on the floor's shadows (both off at first).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hatch_piano: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hatch_floor: bool,
    /// The roll mod: "mechanical" or "holographic" (`None`: off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roll_mod: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wood: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gloss: Option<f32>,
    /// The holographic pane: its sliders (line, glow, alpha, note glow, note depth, note gloss,
    /// behind piano; 0 … 1, `None` the defaults), its colour and its notes' fixed colour
    /// ("#rrggbb", `None` the room's lines' and the theme's accent), its notes coloured by a
    /// colour system (its name) or `None` (the fixed colour).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holo: Option<[f32; 7]>,
    /// The holographic notes' tail opacity (0 … 1, `None` the default); the notes move toward
    /// the player (born at the keys' front edge; `false`: away through the piano); the pane's
    /// other half shown too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holo_tail: Option<f32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holo_toward: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holo_extension: bool,
    /// A midi file's speed (the slider's place 0 … 1, the middle as written; `None` the middle)
    /// and its tempo fixed (`false`: as written).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_speed: Option<f32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub midi_fixed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holo_colour: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_colour: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_scale: Option<String>,
    /// The control panel: condensed or expanded, its section, its drawer, its place and size
    /// (`None`: condensed at its default place; see `app::piano_room::place`). The folds kept
    /// before it (`folds`) are read and ignored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<RoomPanelPrefs>,
    /// Input › code: the pattern's text (`None`: empty) and its tempo (`None`: 120 bpm). Its
    /// playing is not kept (it starts paused).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_bpm: Option<f32>,
    /// The bottom roll: its zoom (points a second; `None`: 60), its playhead's place (a share of
    /// its width; `None`: the middle), the scrub velocity damper (`None`: 50 %).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roll_zoom: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playhead: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrub_vel: Option<f32>,
    /// Time & key: the room's tempo (`None`: the code's tempo kept before, else 120 bpm), its time
    /// signature (`None`: 4/4), the metronome on, its level (`None`: 70 %), its place on the floor
    /// (`None`: front right of the piano).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meter: Option<(u8, u8)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub metronome: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub click_level: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metronome_at: Option<[f32; 2]>,
    /// Capturing what is played switched off (on at first).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub capture_off: bool,
    /// The bars found in free playing hidden (shown at first).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub found_bars_off: bool,
    /// The bottom roll's notes in the note colours (the holographic pane's).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub roll_colours: bool,
}

/// The piano room panel's remembered state (see `app::piano_room::place`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RoomPanelPrefs {
    /// Expanded (the sections under the header), not condensed to the header.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub expanded: bool,
    /// The section switch's rest: "sound", "both" or "look" (`None`: sound).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// The source whose drawer is open: "midi", "file", "code" or "captures".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawer: Option<String>,
    /// Its place: from the window's right edge (`right`) or left edge, `dx` points to the
    /// panel's same edge, its top `y` points down (`None`: the default, top right).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<RoomPanelAt>,
    /// A column's width, points (`None`: the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<f32>,
    /// The expanded height, points (`None`: down to the window's bottom).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<f32>,
}

/// Where the piano room panel stands (see [`RoomPanelPrefs::at`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RoomPanelAt {
    pub right: bool,
    pub dx: f32,
    pub y: f32,
}

/// One theme mode's piano room colours ("#rrggbb"; `None`: the theme's main background, the
/// theme's ink).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomColors {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<String>,
    /// The background's gradient ("horizontal" or "circular"; `None` plain) and its second
    /// colour ("#rrggbb"; `None` a shade of the first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background2: Option<String>,
}

impl RoomColors {
    pub fn is_default(&self) -> bool {
        *self == RoomColors::default()
    }
}

fn yes() -> bool {
    true
}

/// A setting on by default is left out of the file while it is on.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_yes(on: &bool) -> bool {
    *on
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            spectrum: true,
            visual: None,
            midi_outputs: Vec::new(),
            control_panels: std::collections::BTreeMap::new(),
            chords_open: false,
            chords_hover_play: false,
            export_dir: None,
            session_trim: true,
            audio: soundcraft_playback::AudioConfig::default(),
            device_rate_as_is: false,
            custom_colors: Vec::new(),
            brick_lufs: false,
            contraption_aura: None,
            contraption_notes_still: false,
            contraption_calm: false,
            piano_room: None,
            matrix_window: None,
            super_window: None,
            super_dim_off: true,
            super_bright: true,
            super_look: Default::default(),
            loop_dialog: None,
            copy_audio_off: false,
            midi_inputs_off: Vec::new(),
            phone: Default::default(),
            phone_secure: false,
            dead_zone: None,
            game_controller_off: false,
            gamepad_keys_off: Vec::new(),
            wave_kind: None,
            brush_smooth: None,
            brush_expression: None,
            brush_tip: None,
            draw_aids: crate::model::draw_aids::DrawAids::default(),
            tools_layout: None,
            tab_instrument: None,
            recent_devices: Vec::new(),
            rig: crate::model::rig::Rig::default(),
            connected_folded: None,
            inspector: None,
            theme: crate::model::theme::ThemePrefs::default(),
            autorepeat_roll_off: false,
            autorepeat_off: false,
            wrap_draw_off: false,
            follow_off: false,
            bug_dance: None,
            events: None,
            session_page: SessionPagePrefs::default(),
        }
    }
}
/// The tangents file's version: 3 brought the signature red (older files keep their violet,
/// see `app::projects::pin_old_default`); 4 the start of a recorded part or audio loop longer
/// than the arrangement at its beginning (older files are repaired on opening, see
/// `app::parts::repair_long_starts`).
///
/// A file with a higher number than this build's is not opened (see [`Store::read`]): this build
/// would drop what it does not know and save the rest. So the number goes up with every change
/// an older build must not write over, a new field whose loss matters included.
pub const VERSION: u32 = 4;
/// What [`Store::read`] says of a file from a newer tangents (also how such a project is told
/// from a damaged one).
pub const NEWER: &str = "made by a newer tangents";
/// The first version with the signature red.
pub const SIGNATURE_RED: u32 = 3;

/// An automation strip as it was left (see `app::auto_strip`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AutoView {
    /// Opened (or folded) by hand; none: open while there is automation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<bool>,
    /// Its curves' height by hand (points).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<f32>,
    /// An audio track's ready "gain" tab taken away.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_gain: bool,
}

/// How a 3D view stands: turned (about the upright axis, tilted), panned, and from how far.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stand {
    pub turn: [f32; 2],
    pub pan: [f32; 2],
    pub distance: f32,
}

/// The 3D view that floats over the window: whose it is (a track, and the slot of its insert; no
/// slot: its instrument's), and how it stands (none: at home).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Floating {
    pub track: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stand: Option<Stand>,
}

/// The tangents file of a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectFile {
    pub version: u32,
    pub id: String,
    pub name: String,
    /// Unix seconds.
    pub created: i64,
    pub updated: i64,
    /// Grid label, e.g. "1/16".
    pub grid: String,
    /// Summary for the list (the session is the authority).
    pub bars: i64,
    pub bpm: f64,
    /// The instruments' plugin ids, for the list and as a record; the session holds the real ones.
    #[serde(default)]
    pub synth_instrument: String,
    #[serde(default)]
    pub drum_instrument: String,
    /// Muted drum rows, by name ("bd", "hh"): a performance toggle kept out of the session and
    /// its undo history (see `model::drums`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub muted_rows: Vec<String>,
    /// The canvas shapes (their notes are in the session, rendered).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<Shape>,
    /// The editor shown above the drums: "roll" or "canvas".
    #[serde(default = "roll")]
    pub editor: String,
    /// The active instrument (its place in the list).
    #[serde(default)]
    pub active: usize,
    /// The shuffle (swing), 0 (straight) to 1: a playing warp, kept out of the session.
    #[serde(default)]
    pub swing: f64,
    /// The tempo the project is committed to (see `app::tempo_lock`; none: the lock is off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tempo_lock: Option<f64>,
    /// The panel's tab: "inst" (the active instrument), "drums" or "main".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tab: String,
    /// The added drum tracks' muted rows, by track id (the default's are `muted_rows`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub drum_mutes: std::collections::BTreeMap<String, Vec<String>>,
    /// The drum tracks that show only their used rows (track ids).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide_unused: Vec<u64>,
    /// Tracks stopped by their play/stop in the mixer (track ids): a performance switch kept
    /// out of the session and its undo history (see `track_stops`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stopped: Vec<u64>,
    /// The loop switched off, and the loop region in ticks (see `app::loop_region`): transport
    /// state, not undo steps.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub loop_off: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_region: Option<(i64, i64)>,
    /// Canvas instruments whose shapes are locked (not selected, moved, cut or erased) and
    /// hidden (not drawn, still heard), by track id: view settings, not undo steps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<u64>,
    /// Canvas groups muted and soloed, by group id (see `model::group`): their shapes play no
    /// notes and their curves drive nothing. Undo steps, as a mixer's mute is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group_muted: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group_soloed: Vec<u64>,
    /// The mute hotkeys that differ from the presets (see `model::mute_keys`): not undo steps.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub mute_keys: crate::model::mute_keys::MuteKeys,
    /// Tracks' heights set by hand (their header's handle dragged; see `app::heights`): the
    /// lane or grid under the header, in points, by track id. A view setting, not an undo step.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub heights: std::collections::BTreeMap<u64, f32>,
    /// The automation strips' folds and heights, by track id (the canvas' lane by
    /// `app::auto_strip::CANVAS`). A view setting, not an undo step.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub autos: std::collections::BTreeMap<u64, AutoView>,
    /// Tracks' own key, scale, grid and shuffle, by track id (see `model::settings`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub tracks: crate::model::settings::Tracks,
    /// Tracks' colours changed from their default, by track id: "#rrggbb".
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub colors: std::collections::BTreeMap<String, String>,
    /// The chord field: the chosen chord and its options (see `model::chords`). Not part of the
    /// undo history.
    #[serde(default = "crate::model::chords::Field::unsaid", skip_serializing_if = "is_unsaid_field")]
    pub chords: crate::model::chords::Field,
    /// The song parts recorded from the chord field (A, B, C …; see `model::sections`). Undoable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<crate::model::sections::Section>,
    /// The chord scratchpad: chords gathered from the chord panel's matrix and the piano roll's
    /// recognised chords, absolute (they keep their identity whatever the key; see
    /// `app::chord_panel`). Undoable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scratchpad: Vec<crate::model::chords::Abs>,
    /// The progression rows assembled in the super matrix window (see `model::progressions`).
    /// Undoable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub progressions: Vec<crate::model::progressions::Progression>,
    /// The structures put together under them (see `model::structures`). Undoable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub structures: Vec<crate::model::structures::Structure>,
    /// What played the chords with the song when it was left: a part, a progression row or a
    /// structure (none: the chord chosen by hand, in `chords`), and where the playhead was, in
    /// ticks. It opens so again (see `Tangents::resume`). Not undo steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playing: Option<crate::model::structures::Line>,
    #[serde(default, skip_serializing_if = "is_start")]
    pub playhead: i64,
    /// The 3D view that floated when it was left (tg-plate's, tg-workshop's or tg-pop's); it
    /// floats again so (see `Tangents::float_again`). Not an undo step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floating: Option<Floating>,
    /// The linked copies of notes and drum hits (see `model::note_link`). Undoable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note_links: Vec<crate::model::note_link::Group>,
    /// The chord lane shows the scratchpad's chords instead of the key's. A view of the project,
    /// saved with it; not an undo step.
    #[serde(default, skip_serializing_if = "is_false")]
    pub lane_scratch: bool,
    /// Notes extracted from audio snap to the grid, and (a melody's) to the scale.
    #[serde(default = "yes")]
    pub extract_grid: bool,
    #[serde(default = "yes")]
    pub extract_scale: bool,
    /// The octaves extracted notes move (none: auto, a bass line into c2-b2; see
    /// `extract::octave_shift`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract_octave: Option<i8>,
    /// The arrangement's zoom as last left (none: fit the arrangement when it opens). A view
    /// setting, not an undo step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<Zoom>,
    /// The user folded main's tg-brick (it shows open until they do). A view setting, not an
    /// undo step.
    #[serde(default, skip_serializing_if = "is_false")]
    pub brick_folded: bool,
    /// The effects that show open until folded (main's tg-brick, tg-basics) the user folded:
    /// "track:slot". A view setting, not an undo step.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub folded: std::collections::BTreeSet<String>,
    /// The inspector rows gathered in the hotspots panel (see `app::hotspots`), by row key
    /// ("t12:synth.pads", "main:fx.0.tg-brick"). A view setting, not an undo step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hotspots: Vec<String>,
    /// The inspector rows folded by their chevron (by row key; the effects keep `folded` and
    /// their own opening), and the rows and channel groups folded in the hotspots panel (a
    /// group by its channel's key, "t12"). View settings, not undo steps.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub rows_folded: std::collections::BTreeSet<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub hot_folded: std::collections::BTreeSet<String>,
    /// The global modulation matrix (see `model::matrix`): an undo step each, through the
    /// canvas marks.
    #[serde(default, skip_serializing_if = "crate::model::matrix::Matrix::is_empty")]
    pub matrix: crate::model::matrix::Matrix,
    /// The performance panel: where its controls are set, and where it is (not undo steps).
    #[serde(default, skip_serializing_if = "Perf::is_default")]
    pub perf: Perf,
    /// The spaces its tg-spaces play, by number (the session holds the number; see `spaces`):
    /// each one's id and name, so it is found by id and named while missing.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub spaces: std::collections::BTreeMap<String, crate::spaces::SpaceRef>,
    /// tg-chop's samples the project brought in (number → its file in the project's folder and
    /// name; see `chop_samples`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub chop: std::collections::BTreeMap<String, crate::chop_samples::ChopRef>,
    /// Device panels' gamepad state: armed (at most one) and the gyro switch (see
    /// `app::pad_map`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pad_devices: Vec<crate::app::pad_map::PadDevice>,
    /// The size of the project's editing history on disk (bytes), as of the last save, for the
    /// project list (see `history`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub history_bytes: u64,
    /// Where it came from, when it is a version of another project (see [`Lineage`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage: Option<Lineage>,
    /// Made by an agent through the command line (see `cli`): the agent edits it without being
    /// told to (`--in-place`), where it makes a new version of any other project first.
    #[serde(default, skip_serializing_if = "is_false")]
    pub agent: bool,
    /// The files made from it (mixdowns; see `model::artifacts`): not undo steps, not part of
    /// the history's states, not carried into a new version.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<crate::model::artifacts::Artifact>,
    /// The project's own words about itself (see `model::jottings`): tags, notes, to-dos. Not
    /// in the session, not undo steps; a new version takes them along (the open to-dos only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub todos: Vec<crate::model::jottings::Todo>,
}

/// A version's origin, recorded in the version alone when it is made (the parent is only read).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lineage {
    /// The family: the id of its first project, the same in every version of every version.
    pub family: String,
    /// The project it was made from, and that one's name then (shown when it is gone).
    pub parent: String,
    pub parent_name: String,
    /// When it was made (unix seconds).
    pub forked: i64,
    /// The parent's current history step then (none: the parent had no history yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_step: Option<String>,
    /// The common ancestor, kept in this project's own history: its first step, "version of
    /// <parent>", and that state's root objects (so a later merge can always load it, however
    /// the parent's history is trimmed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Base>,
}

/// A step in a project's own history and its state's root objects (see `history`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Base {
    pub step: String,
    pub session: String,
    pub tangents: String,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_start(tick: &i64) -> bool {
    *tick == 0
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// The performance panel's state in a project: each control's values (across, up; a slider's
/// is the first) and the panel's place in the main window (logical points).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Perf {
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub values: std::collections::BTreeMap<u64, [f32; 2]>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<(f32, f32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<(f32, f32)>,
}

impl Perf {
    pub fn is_default(&self) -> bool {
        *self == Perf::default()
    }

    /// Control `id`'s values (the middle if never set).
    pub fn value(&self, id: u64) -> [f32; 2] {
        self.values.get(&id).copied().unwrap_or([0.5, 0.5])
    }
}

/// The arrangement's zoom: points per beat across, and the vertical factor (1: the default
/// heights of the canvas' lines, the piano roll's rows and the drum rows).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Zoom {
    pub h: f32,
    pub v: f32,
    /// The drum rows' factor (the vertical factor as the slider last set it; "fit" leaves it).
    /// None in older files: `v`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drums: Option<f32>,
    /// The canvas' own vertical factor on top of `v` (its = handle, see `app::edge_handles`).
    /// None in older files and at its default: 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<f32>,
}

fn is_unsaid_field(f: &crate::model::chords::Field) -> bool {
    *f == crate::model::chords::Field::unsaid()
}

fn roll() -> String {
    "roll".into()
}

impl ProjectFile {
    pub fn new(id: String, now: i64) -> ProjectFile {
        ProjectFile {
            version: VERSION,
            id,
            name: "untitled".into(),
            created: now,
            updated: now,
            grid: Grid::default().label(),
            bars: 1,
            bpm: 120.0,
            synth_instrument: String::new(),
            drum_instrument: String::new(),
            muted_rows: Vec::new(),
            shapes: Vec::new(),
            editor: roll(),
            active: 0,
            swing: 0.0,
            tempo_lock: None,
            tab: String::new(),
            drum_mutes: std::collections::BTreeMap::new(),
            hide_unused: Vec::new(),
            stopped: Vec::new(),
            loop_off: false,
            loop_region: None,
            locked: Vec::new(),
            hidden: Vec::new(),
            group_muted: Vec::new(),
            group_soloed: Vec::new(),
            mute_keys: std::collections::BTreeMap::new(),
            heights: std::collections::BTreeMap::new(),
            autos: std::collections::BTreeMap::new(),
            tracks: std::collections::BTreeMap::new(),
            colors: std::collections::BTreeMap::new(),
            chords: crate::model::chords::Field::default(),
            sections: Vec::new(),
            scratchpad: Vec::new(),
            progressions: Vec::new(),
            structures: Vec::new(),
            playing: None,
            playhead: 0,
            floating: None,
            note_links: Vec::new(),
            lane_scratch: false,
            extract_grid: true,
            extract_scale: true,
            extract_octave: None,
            zoom: None,
            brick_folded: false,
            folded: std::collections::BTreeSet::new(),
            hotspots: Vec::new(),
            rows_folded: std::collections::BTreeSet::new(),
            hot_folded: std::collections::BTreeSet::new(),
            matrix: crate::model::matrix::Matrix::default(),
            perf: Perf::default(),
            spaces: std::collections::BTreeMap::new(),
            chop: std::collections::BTreeMap::new(),
            pad_devices: Vec::new(),
            history_bytes: 0,
            lineage: None,
            agent: false,
            artifacts: Vec::new(),
            tags: Vec::new(),
            notes: String::new(),
            todos: Vec::new(),
        }
    }

    pub fn grid(&self) -> Grid {
        Grid::parse(&self.grid).unwrap_or_default()
    }

    /// Its family: the first project's id (its own when it is no one's version).
    pub fn family(&self) -> &str {
        self.lineage.as_ref().map_or(&self.id, |l| &l.family)
    }
}

/// Unix seconds now.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

/// A fresh project id: the time in nanoseconds and the process, in base 36.
pub fn new_id() -> String {
    // The clock may tick in microseconds: a counter keeps ids made in the same tick apart.
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let mut n = (nanos + u128::from(count % 1000)) ^ (u128::from(std::process::id()) << 64);
    let mut s = String::new();
    while n > 0 {
        let d = (n % 36) as u32;
        s.push(char::from_digit(d, 36).unwrap_or('0'));
        n /= 36;
    }
    s.chars().rev().collect()
}

/// The tangents data folder: the look-only instance's own (see `isolation`), else the owner's
/// ([`owner_root`]).
pub fn default_root() -> Option<PathBuf> {
    crate::isolation::resolve(crate::isolation::root(), crate::isolation::on(), owner_root)
}

/// The owner's data folder: the portable one beside the app when there is one (see
/// `portable`), else the one the setup's pointer file names, else the system's (see `setup`).
pub fn owner_root() -> Option<PathBuf> {
    crate::setup::owner_root()
}

/// The tangents data folder for this system (the owner's).
pub fn system_root() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support/tangents"))
    } else if cfg!(windows) {
        env("APPDATA").map(|a| a.join("tangents"))
    } else {
        env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local/share"))).map(|d| d.join("tangents"))
    }
}

/// A project folder as listed: readable, or damaged (with why).
#[derive(Debug, Clone)]
pub enum Listed {
    Project(Box<ProjectFile>),
    Damaged { id: String, reason: String, updated: i64 },
}

impl Listed {
    pub fn id(&self) -> &str {
        match self {
            Listed::Project(m) => &m.id,
            Listed::Damaged { id, .. } => id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Listed::Project(m) => &m.name,
            Listed::Damaged { id, .. } => id,
        }
    }

    pub fn updated(&self) -> i64 {
        match self {
            Listed::Project(m) => m.updated,
            Listed::Damaged { updated, .. } => *updated,
        }
    }
}

/// The projects folder.
#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
    /// On a portable folder: this computer's key, its devices kept apart (see `portable`).
    machine: Option<String>,
}

fn io_err(path: &Path, e: impl std::fmt::Display) -> String {
    format!("{}: {e}", path.display())
}

/// `file` with `bytes` in it, the old contents or the new and never a mix: written beside it
/// ("<name>.tmp"), put on the disk, then moved into its place (the engine's own way with a
/// session file).
fn replace(file: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(".tmp");
    soundcraft_engine::io::replace_file(Path::new(&tmp), file, bytes).map_err(|e| e.to_string())
}

impl Store {
    pub fn new(root: PathBuf) -> Store {
        Store { root, machine: None }
    }

    /// Keeps computer `key`'s device choices apart from the shared preferences (a portable
    /// folder; see `portable::MachinePrefs`).
    pub fn on_machine(mut self, key: Option<String>) -> Store {
        self.machine = key;
        self
    }

    #[cfg(test)]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// A portable data folder (its computers' devices kept apart, see `portable`).
    pub fn portable(&self) -> bool {
        self.machine.is_some()
    }

    pub fn dir(&self, id: &str) -> PathBuf {
        self.root.join("projects").join(id)
    }

    /// The tangents data folder (projects and kits live in it).
    pub fn data(&self) -> &Path {
        &self.root
    }

    pub fn session_path(&self, id: &str) -> PathBuf {
        self.dir(id).join(SESSION_FILE)
    }

    /// Writes the tangents file: through a temporary file that is on the disk before it takes
    /// the file's place, so a crash or a power loss leaves the old file or the new one, never
    /// half of one or an empty one.
    pub fn write(&self, meta: &ProjectFile) -> Result<(), String> {
        let dir = self.dir(&meta.id);
        std::fs::create_dir_all(&dir).map_err(|e| io_err(&dir, e))?;
        let text = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
        replace(&dir.join(META_FILE), text.as_bytes())?;
        self.set_last(&meta.id)
    }

    /// The version of project `id`'s tangents file when it is from a newer tangents than this
    /// one (none: it is not, or cannot be read at all).
    pub fn newer(&self, id: &str) -> Option<u32> {
        #[derive(Deserialize)]
        struct Peek {
            version: u32,
        }
        let text = std::fs::read_to_string(self.dir(id).join(META_FILE)).ok()?;
        serde_json::from_str::<Peek>(&text).ok().map(|p| p.version).filter(|v| *v > VERSION)
    }

    /// Reads the tangents file. One from a newer tangents is refused ([`NEWER`]), before any of
    /// it is read as this build understands it.
    pub fn read(&self, id: &str) -> Result<ProjectFile, String> {
        let path = self.dir(id).join(META_FILE);
        let text = std::fs::read_to_string(&path).map_err(|e| io_err(&path, e))?;
        if let Some(v) = self.newer(id) {
            return Err(format!("{NEWER} (its file is version {v}, this tangents reads up to {VERSION}): update tangents to open it"));
        }
        let mut meta: ProjectFile = serde_json::from_str(&text).map_err(|e| io_err(&path, e))?;
        if meta.id != id {
            return Err(io_err(&path, "names another project"));
        }
        // A file from before shapes had ids: they get theirs, in order (saved with the next save).
        crate::model::shapes::assign_ids(&mut meta.shapes);
        crate::model::link::dissolve_singles(&mut meta.shapes);
        crate::model::physics::joined(&mut meta.matrix, &mut meta.shapes);
        Ok(meta)
    }

    /// Every project with a readable tangents file and a session, most recently changed first.
    pub fn list(&self) -> Vec<ProjectFile> {
        let Ok(entries) = std::fs::read_dir(self.root.join("projects")) else { return Vec::new() };
        let mut out: Vec<ProjectFile> = entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter(|id| self.session_path(id).is_file())
            .filter_map(|id| self.read(&id).ok())
            .collect();
        out.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.name.cmp(&b.name)));
        out
    }

    /// Every project folder, readable or not, most recently changed first: a folder whose files
    /// cannot be read is listed as damaged, with why (and its folder's time).
    pub fn entries(&self) -> Vec<Listed> {
        let Ok(entries) = std::fs::read_dir(self.root.join("projects")) else { return Vec::new() };
        let mut out: Vec<Listed> = entries
            .filter_map(Result::ok)
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter(|id| !id.starts_with('.'))
            // A folder with neither file is not a project yet (a new one's history, say).
            .filter(|id| self.dir(id).join(META_FILE).is_file() || self.session_path(id).is_file())
            .map(|id| {
                let read = self.read(&id).and_then(|m| if self.session_path(&id).is_file() { Ok(m) } else { Err("its session is missing".into()) });
                match read {
                    Ok(m) => Listed::Project(Box::new(m)),
                    Err(_) => {
                        let updated = std::fs::metadata(self.dir(&id))
                            .and_then(|m| m.modified())
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
                        let reason = if !self.dir(&id).join(META_FILE).is_file() {
                            "its tangents file is missing".to_string()
                        } else if self.newer(&id).is_some() {
                            format!("it was {NEWER}: update tangents to open it")
                        } else if !self.session_path(&id).is_file() {
                            "its session is missing".to_string()
                        } else {
                            "its tangents file is damaged".to_string()
                        };
                        Listed::Damaged { id, reason, updated }
                    }
                }
            })
            .collect();
        // The damaged ones last: nothing to open there.
        out.sort_by(|a, b| {
            let damaged = |l: &Listed| matches!(l, Listed::Damaged { .. });
            damaged(a).cmp(&damaged(b)).then_with(|| b.updated().cmp(&a.updated())).then_with(|| a.name().cmp(b.name()))
        });
        out
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        let dir = self.dir(id);
        if id.is_empty() || id.contains(['/', '\\', '.']) {
            return Err(format!("not a project id: {id}"));
        }
        std::fs::remove_dir_all(&dir).map_err(|e| io_err(&dir, e))
    }

    /// The project opened last, if it is still there.
    pub fn last(&self) -> Option<String> {
        let id = std::fs::read_to_string(self.root.join(LAST_FILE)).ok()?.trim().to_string();
        self.session_path(&id).is_file().then_some(id)
    }

    /// The app's settings (the defaults when there are none or they cannot be read). A settings
    /// file that cannot be read is moved aside ([`PREFS_BAD`]) the first time it is met, so the
    /// next save does not write the defaults over what may still be put right by hand.
    pub fn prefs(&self) -> Prefs {
        let read = |p: &Path| std::fs::read_to_string(p).ok();
        let path = self.root.join(PREFS_FILE);
        let mut prefs: Prefs = match read(&path).map(|t| serde_json::from_str(&t)) {
            Some(Ok(p)) => p,
            Some(Err(e)) => {
                let aside = self.root.join(PREFS_BAD);
                let moved = std::fs::rename(&path, &aside).is_ok();
                let kept = if moved { format!("kept as {}", aside.display()) } else { "left where they are".into() };
                crate::applog::line(&format!("settings: {} cannot be read ({e}); the defaults are used, the old settings {kept}", path.display()));
                Prefs::default()
            }
            None => Prefs::default(),
        };
        // This computer's devices, once it has its own (until then, those the shared file has).
        let mine = self.machine.as_ref().and_then(|k| read(&crate::portable::machine_file(&self.root, k)));
        if let Some(m) = mine.and_then(|t| serde_json::from_str::<crate::portable::MachinePrefs>(&t).ok()) {
            m.put(&mut prefs);
        }
        prefs
    }

    pub fn write_prefs(&self, prefs: &Prefs) -> Result<(), String> {
        std::fs::create_dir_all(&self.root).map_err(|e| io_err(&self.root, e))?;
        let mut prefs = prefs.clone();
        if let Some(key) = &self.machine {
            let path = crate::portable::machine_file(&self.root, key);
            let mine = crate::portable::MachinePrefs::take(&mut prefs);
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d).map_err(|e| io_err(d, e))?;
            }
            let text = serde_json::to_string_pretty(&mine).map_err(|e| e.to_string())?;
            replace(&path, text.as_bytes())?;
        }
        let path = self.root.join(PREFS_FILE);
        let text = serde_json::to_string_pretty(&prefs).map_err(|e| e.to_string())?;
        replace(&path, text.as_bytes())
    }

    /// A plain copy ([`Store::copy_with`], nothing added).
    #[cfg(test)]
    pub fn copy_project(&self, from: &str, id: &str, name: &str) -> Result<ProjectFile, String> {
        self.copy_with(from, id, name, |_, _| Ok(()))
    }

    /// A new version `id` named `name` of project `from`: a copy ([`Store::copy_with`]) that
    /// records where it came from ([`Lineage`]) and starts its history with the state copied,
    /// "version of <parent>" (the common ancestor). The parent is only read: its current step
    /// is read from its history on disk (flush an open project's history first).
    pub fn new_version(&self, from: &str, id: &str, name: &str) -> Result<ProjectFile, String> {
        let head = crate::history::head_of(&self.dir(from));
        self.versioned(from, id, name, head, None)
    }

    /// A new version `id` named `name` of project `from` as it was at step `at` of its history
    /// (`state`, read back from it; `aliases`: where the audio of its sources is in the project,
    /// for sources a step names by an older path): as [`Store::new_version`], the version's
    /// session and tangents file that step's, its first step "version of <parent> at <label>".
    /// The parent is only read.
    pub fn version_at(
        &self,
        from: &str,
        id: &str,
        name: &str,
        at: (&str, &str, u64),
        state: crate::history::State,
        aliases: &[(u64, String)],
    ) -> Result<ProjectFile, String> {
        let (step, label, mark) = at;
        self.versioned(from, id, name, Some((step.to_string(), mark)), Some((state, label.to_string(), aliases.to_vec())))
    }

    /// [`Store::new_version`] and [`Store::version_at`]: `head` the parent's step it is made at
    /// and that step's canvas mark; `step` that step's state, label and audio aliases when it is
    /// not the saved project.
    #[allow(clippy::type_complexity)]
    fn versioned(
        &self,
        from: &str,
        id: &str,
        name: &str,
        head: Option<(String, u64)>,
        step: Option<(crate::history::State, String, Vec<(u64, String)>)>,
    ) -> Result<ProjectFile, String> {
        let parent = self.read(from)?;
        let label = match &step {
            Some((_, at, _)) if !at.is_empty() => format!("version of {} at {at}", parent.name),
            _ => format!("version of {}", parent.name),
        };
        self.copy_with(from, id, name, |staging, meta| {
            let mut lineage = Lineage {
                family: parent.family().to_string(),
                parent: parent.id.clone(),
                parent_name: parent.name.clone(),
                forked: meta.created,
                parent_step: head.as_ref().map(|h| h.0.clone()),
                base: None,
            };
            let session_file = staging.join(SESSION_FILE);
            let session = match step {
                Some((state, _, aliases)) => {
                    let mut session = state.session;
                    // Its audio where the copy has it.
                    for src in &mut session.sources {
                        let found = Path::new(&src.path).is_absolute() && Path::new(&src.path).is_file() || staging.join(&src.path).is_file();
                        if !found && let Some((_, p)) = aliases.iter().find(|(sid, p)| *sid == src.id.0 && staging.join(p).is_file()) {
                            src.path.clone_from(p);
                        }
                    }
                    session.name = name.to_string();
                    let text = session.to_json().map_err(|e| format!("the step's session cannot be written: {e}"))?;
                    std::fs::write(&session_file, text).map_err(|e| io_err(&session_file, e))?;
                    *meta = ProjectFile {
                        id: meta.id.clone(),
                        name: meta.name.clone(),
                        created: meta.created,
                        updated: meta.updated,
                        bars: meta.bars,
                        bpm: meta.bpm,
                        synth_instrument: meta.synth_instrument.clone(),
                        drum_instrument: meta.drum_instrument.clone(),
                        history_bytes: 0,
                        lineage: None,
                        agent: false,
                        // The project's words are not in its history: the parent's now.
                        tags: meta.tags.clone(),
                        notes: meta.notes.clone(),
                        todos: meta.todos.clone(),
                        ..state.meta
                    };
                    session
                }
                None => {
                    let text = std::fs::read_to_string(&session_file).map_err(|e| io_err(&session_file, e))?;
                    soundcraft_engine::model::Session::from_json(&text).map_err(|e| format!("the session cannot be read: {e}"))?
                }
            };
            // Its tracks are the parent's across versions: their lineage written down now.
            for t in session.tracks.iter().filter(|t| t.kind != soundcraft_engine::model::TrackKind::Master) {
                let id = crate::model::settings::lineage(&meta.tracks, &parent.id, t.id.0);
                let own = crate::model::settings::of(&meta.tracks, t.id.0);
                crate::model::settings::put(&mut meta.tracks, t.id.0, crate::model::settings::TrackSettings { lineage: Some(id), ..own });
            }
            let mark = head.as_ref().map_or(0, |h| h.1);
            let (step, s, t) = crate::history::write_first(staging, &label, session, meta, mark)?;
            lineage.base = Some(Base { step, session: s, tangents: t });
            meta.lineage = Some(lineage);
            Ok(())
        })
    }

    /// The name for a new version of `name` in a family whose names are `family`: "<name> v2",
    /// then the next number the family has not used ("x" itself counts as v1; a version's
    /// version counts on from the base name), and one no project in `taken` has.
    pub fn version_name(name: &str, family: &[String], taken: &[String]) -> String {
        let base = version_base(name.trim());
        let base = if base.is_empty() { "untitled" } else { base };
        let used = family.iter().filter_map(|n| version_number(n.trim(), base)).max().unwrap_or(1);
        (used + 1..).map(|n| format!("{base} v{n}")).find(|c| !taken.iter().any(|t| t == c)).unwrap_or_else(|| format!("{base} v{}", used + 1))
    }

    /// A new project `id` named `name`, a full copy of project `from`: its session, tangents
    /// file and its own audio (takes, recordings, imported loops: the session's `Audio Files`),
    /// so the two never share a file. Exports (the `Sessions` folder) stay behind, and so do
    /// kits (in the data folder, shared by design) and the editing history (`History`: the copy
    /// starts its own). `finish` is given the staging folder and the new tangents file before
    /// it is written. Made in a staging folder that becomes the project only when complete: on
    /// any failure it is taken away and nothing is left. The source is only read.
    fn copy_with(
        &self,
        from: &str,
        id: &str,
        name: &str,
        finish: impl FnOnce(&Path, &mut ProjectFile) -> Result<(), String>,
    ) -> Result<ProjectFile, String> {
        if !is_project_id(from) || !is_project_id(id) {
            return Err(format!("not a project id: {from} {id}"));
        }
        let mut meta = self.read(from)?;
        let src = self.dir(from);
        if !self.session_path(from).is_file() {
            return Err(io_err(&self.session_path(from), "no session"));
        }
        let dest = self.dir(id);
        if dest.exists() {
            return Err(io_err(&dest, "is there already"));
        }
        let staging = self.root.join("projects").join(format!(".{id}.copying"));
        let _ = std::fs::remove_dir_all(&staging);
        let made = (|| {
            copy_tree(&src, &staging, true)?;
            let now = now();
            meta.id = id.to_string();
            meta.name = name.to_string();
            meta.created = now;
            meta.updated = now;
            meta.history_bytes = 0;
            meta.lineage = None;
            // The mixdowns are the original's; of its to-dos, the open ones come along.
            meta.artifacts.clear();
            meta.todos = crate::model::jottings::carried(&meta.todos);
            // Their captures came along with the folder: the done ones' stay behind.
            prune_shots(&staging, &meta.todos);
            finish(&staging, &mut meta)?;
            let text = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
            let path = staging.join(META_FILE);
            std::fs::write(&path, text).map_err(|e| io_err(&path, e))?;
            std::fs::rename(&staging, &dest).map_err(|e| io_err(&dest, e))
        })();
        if let Err(e) = made {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e);
        }
        Ok(meta)
    }

    fn set_last(&self, id: &str) -> Result<(), String> {
        let path = self.root.join(LAST_FILE);
        std::fs::write(&path, id).map_err(|e| io_err(&path, e))
    }

    /// The "project opened last" note as it is (the command line puts it back after its saves,
    /// so the app still opens what it had open).
    pub fn last_note(&self) -> Option<Vec<u8>> {
        std::fs::read(self.root.join(LAST_FILE)).ok()
    }

    pub fn put_last_note(&self, note: Option<&[u8]>) {
        let path = self.root.join(LAST_FILE);
        let _ = match note {
            Some(b) => std::fs::write(&path, b),
            None => std::fs::remove_file(&path),
        };
    }
}

/// `name` without a version number at its end ("night drive v3" → "night drive").
fn version_base(name: &str) -> &str {
    match name.rsplit_once(" v") {
        Some((b, n)) if !b.trim().is_empty() && !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => b.trim_end(),
        _ => name,
    }
}

/// The version number of `name` in the versions of `base` ("x v3" → 3, "x" → 1).
fn version_number(name: &str, base: &str) -> Option<u32> {
    if name == base {
        return Some(1);
    }
    let n = name.strip_prefix(base)?.strip_prefix(" v")?;
    n.chars().all(|c| c.is_ascii_digit()).then(|| n.parse().ok()).flatten()
}

/// Whether `id` can name a project folder (no separators, no dots).
fn is_project_id(id: &str) -> bool {
    !id.is_empty() && !id.contains(['/', '\\', '.'])
}

/// Copies folder `from` into a new folder `to`, files and folders (links are not followed, and
/// left out). At the top (`top`), the exports folder and temporary files stay behind.
fn copy_tree(from: &Path, to: &Path, top: bool) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| io_err(to, e))?;
    for entry in std::fs::read_dir(from).map_err(|e| io_err(from, e))? {
        let entry = entry.map_err(|e| io_err(from, e))?;
        let name = entry.file_name();
        let (src, dst) = (entry.path(), to.join(&name));
        let kind = entry.file_type().map_err(|e| io_err(&src, e))?;
        let skip =
            top && (name == EXPORTS_DIR || name == crate::history::DIR || name == crate::lock::LOCK_FILE || name.to_string_lossy().ends_with(".tmp"));
        if skip || kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            copy_tree(&src, &dst, false)?;
        } else {
            std::fs::copy(&src, &dst).map_err(|e| io_err(&src, e))?;
        }
    }
    Ok(())
}

/// The to-dos' capture folder in project folder `dir` keeps only the files `todos` name (see
/// `jottings`); emptied, it goes.
fn prune_shots(dir: &Path, todos: &[crate::model::jottings::Todo]) {
    let shots = dir.join(crate::model::jottings::SHOTS_DIR);
    let Ok(entries) = std::fs::read_dir(&shots) else { return };
    let keep: Vec<String> = todos.iter().filter_map(|t| t.shot.clone()).collect();
    for e in entries.filter_map(Result::ok) {
        let rel = format!("{}/{}", crate::model::jottings::SHOTS_DIR, e.file_name().to_string_lossy());
        if !keep.contains(&rel) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let _ = std::fs::remove_dir(&shots);
}

/// The folder in a project where its session exports go (not copied with it).
pub const EXPORTS_DIR: &str = "Sessions";

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/// Short lowercase relative time: "just now", "5 min ago", "yesterday", "3 mar".
pub fn relative_time(ts: i64, now: i64) -> String {
    use chrono::Datelike;
    let s = (now - ts).max(0);
    match s {
        0..45 => "just now".into(),
        45..3600 => format!("{} min ago", (s / 60).max(1)),
        3600..86_400 => format!("{} h ago", s / 3600),
        86_400..172_800 => "yesterday".into(),
        172_800..604_800 => format!("{} days ago", s / 86_400),
        _ => {
            let (Some(d), Some(n)) = (chrono::DateTime::from_timestamp(ts, 0), chrono::DateTime::from_timestamp(now, 0)) else {
                return String::new();
            };
            let month = MONTHS.get(d.month0() as usize).copied().unwrap_or("");
            if d.year() == n.year() { format!("{} {month}", d.day()) } else { format!("{} {month} {}", d.day(), d.year()) }
        }
    }
}

/// How long ago the year `year` was at `now`, in [`relative_time`]'s words: "this year",
/// "1 year ago", "243 years ago". None for a year still to come (a mistake in what gave it).
pub fn relative_years(year: i32, now: i64) -> Option<String> {
    use chrono::Datelike;
    match chrono::DateTime::from_timestamp(now, 0)?.year().checked_sub(year)? {
        ..0 => None,
        0 => Some("this year".into()),
        1 => Some("1 year ago".into()),
        n => Some(format!("{n} years ago")),
    }
}

#[cfg(test)]
mod tests {
    use super::{PREFS_BAD, PREFS_FILE, Prefs, ProjectFile, Store, relative_time, relative_years};

    #[test]
    fn years_ago_are_worded_as_the_shorter_times_are_and_a_year_to_come_is_not() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-23T12:00:00Z").unwrap().timestamp();
        let of = |y| relative_years(y, now);
        assert_eq!(of(2025).as_deref(), Some("1 year ago"));
        assert_eq!(of(2024).as_deref(), Some("2 years ago"));
        assert_eq!(of(1783).as_deref(), Some("243 years ago"));
        assert_eq!(of(2026).as_deref(), Some("this year"));
        assert_eq!(of(2027), None, "a year to come");
        assert_eq!(of(i32::MIN), None);
    }

    /// A store in a temp folder (gone when the folder returned is dropped).
    fn temp_store() -> (Store, crate::tempdir::TempDir) {
        let dir = crate::tempdir::TempDir::new("tangents-test");
        (Store::new(dir.to_path_buf()), dir)
    }

    /// Settings that cannot be read are not written over by the defaults: they are kept aside.
    #[test]
    fn unreadable_settings_are_kept_aside_not_written_over() {
        let (store, dir) = temp_store();
        std::fs::write(dir.join(PREFS_FILE), "{\"theme\": ").unwrap();
        assert_eq!(store.prefs(), Prefs::default());
        assert_eq!(std::fs::read_to_string(dir.join(PREFS_BAD)).unwrap(), "{\"theme\": ");
        store.write_prefs(&store.prefs()).unwrap();
        assert!(serde_json::from_str::<Prefs>(&std::fs::read_to_string(dir.join(PREFS_FILE)).unwrap()).is_ok());
        assert_eq!(std::fs::read_to_string(dir.join(PREFS_BAD)).unwrap(), "{\"theme\": ", "still there after a save");
    }

    #[test]
    fn prefs_default_to_the_spectrum_on_and_round_trip() {
        let (store, _dir) = temp_store();
        assert!(store.prefs().spectrum);
        store.write_prefs(&super::Prefs { spectrum: false, ..super::Prefs::default() }).unwrap();
        assert!(!store.prefs().spectrum);
        assert_eq!(store.prefs().visual(), super::Visual::Off, "an older file's switch off: off");
        let mut p = store.prefs();
        p.set_visual(super::Visual::Drift);
        store.write_prefs(&p).unwrap();
        assert_eq!(store.prefs().visual(), super::Visual::Drift);
        assert!(store.prefs().spectrum, "older builds see it on");
        // The button steps through the three and off.
        let mut v = super::Visual::Spectrum;
        let seen: Vec<_> = (0..4)
            .map(|_| {
                v = v.next();
                v
            })
            .collect();
        assert_eq!(seen, [super::Visual::Scope, super::Visual::Drift, super::Visual::Off, super::Visual::Spectrum]);
        let _ = std::fs::remove_dir_all(store.root());
    }

    #[test]
    fn the_tangents_file_round_trips_and_lists_newest_first() {
        let (store, _dir) = temp_store();
        let mut a = ProjectFile::new("a1".into(), 100);
        a.name = "first".into();
        a.grid = "1/8t".into();
        a.muted_rows = vec!["bd".into(), "hh".into()];
        let mut b = ProjectFile::new("b2".into(), 200);
        b.name = "second".into();
        for m in [&a, &b] {
            store.write(m).unwrap();
            std::fs::write(store.session_path(&m.id), "{}").unwrap();
        }
        assert_eq!(store.read("a1").unwrap(), a);
        assert_eq!(store.read("a1").unwrap().grid().label(), "1/8t");
        assert!(store.read("b2").unwrap().muted_rows.is_empty());
        let names: Vec<String> = store.list().into_iter().map(|m| m.name).collect();
        assert_eq!(names, ["second", "first"]);
        assert_eq!(store.last().as_deref(), Some("b2"), "the last written is the last opened");
        store.delete("b2").unwrap();
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.last(), None, "a deleted project is not reopened");
        assert!(store.delete("../x").is_err());
        let _ = std::fs::remove_dir_all(store.root());
    }

    #[test]
    fn shapes_round_trip_and_version_1_files_open_without_them() {
        use crate::model::shapes::{Anchor, Pt, Shape};
        let (store, _dir) = temp_store();
        let mut a = ProjectFile::new("c3".into(), 100);
        a.shapes = vec![Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 1,
            anchors: vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(1.0, 2.5))],
            ..Default::default()
        }];
        a.editor = "canvas".into();
        a.active = 1;
        store.write(&a).unwrap();
        assert_eq!(store.read("c3").unwrap(), a);
        // A file written before the canvas existed.
        let old = r#"{"version":1,"id":"old","name":"before","created":1,"updated":2,"grid":"1/8","bars":2,"bpm":120.0,
            "synth_instrument":"subtractive_synth","drum_instrument":"drum_sampler"}"#;
        std::fs::create_dir_all(store.dir("old")).unwrap();
        std::fs::write(store.dir("old").join(super::META_FILE), old).unwrap();
        let m = store.read("old").unwrap();
        assert!(m.shapes.is_empty() && m.editor == "roll" && m.active == 0 && m.grid == "1/8");
        let _ = std::fs::remove_dir_all(store.root());
    }

    #[test]
    fn a_project_without_its_session_is_not_listed() {
        let (store, _dir) = temp_store();
        store.write(&ProjectFile::new("lonely".into(), 1)).unwrap();
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(store.root());
    }

    #[test]
    fn times_read_as_people_say_them() {
        let now = 1_700_000_000;
        assert_eq!(relative_time(now - 10, now), "just now");
        assert_eq!(relative_time(now - 300, now), "5 min ago");
        assert_eq!(relative_time(now - 90_000, now), "yesterday");
        assert!(relative_time(now - 40 * 86_400, now).split(' ').count() >= 2);
    }

    #[test]
    fn a_copy_is_whole_and_independent_and_leaves_its_source_alone() {
        let (store, _dir) = temp_store();
        let mut a = ProjectFile::new("src1".into(), 100);
        a.name = "night drive".into();
        store.write(&a).unwrap();
        let dir = store.dir("src1");
        std::fs::write(store.session_path("src1"), "{\"session\":1}").unwrap();
        std::fs::create_dir_all(dir.join("Audio Files")).unwrap();
        std::fs::write(dir.join("Audio Files").join("take 1.wav"), b"RIFF take").unwrap();
        std::fs::create_dir_all(dir.join(super::EXPORTS_DIR)).unwrap();
        std::fs::write(dir.join(super::EXPORTS_DIR).join("set.wav"), b"RIFF export").unwrap();
        std::fs::write(dir.join("tangents.json.tmp"), b"half").unwrap();
        let before = std::fs::read(dir.join(super::META_FILE)).unwrap();
        let m = store.copy_project("src1", "dst1", "night drive copy").unwrap();
        assert_eq!((m.id.as_str(), m.name.as_str()), ("dst1", "night drive copy"));
        assert!(m.created > 100, "a new project, made now");
        assert_eq!(store.read("dst1").unwrap(), m);
        let new = store.dir("dst1");
        assert_eq!(std::fs::read(store.session_path("dst1")).unwrap(), b"{\"session\":1}");
        assert_eq!(std::fs::read(new.join("Audio Files").join("take 1.wav")).unwrap(), b"RIFF take");
        assert!(!new.join(super::EXPORTS_DIR).exists() && !new.join("tangents.json.tmp").exists(), "exports and temporary files stay");
        // Independent: changing the copy's audio leaves the source's.
        std::fs::write(new.join("Audio Files").join("take 1.wav"), b"RIFF changed").unwrap();
        assert_eq!(std::fs::read(dir.join("Audio Files").join("take 1.wav")).unwrap(), b"RIFF take");
        assert_eq!(std::fs::read(dir.join(super::META_FILE)).unwrap(), before, "the source untouched");
        assert_eq!(store.list().len(), 2);
        assert!(store.copy_project("src1", "dst1", "again").is_err(), "never over a project");
        assert!(store.copy_project("../src1", "dst2", "x").is_err());
        // A project whose audio is gone still copies (its tracks say the file is missing).
        std::fs::remove_dir_all(dir.join("Audio Files")).unwrap();
        assert!(store.copy_project("src1", "dst3", "x").is_ok());
        assert!(!store.dir("dst3").join("Audio Files").exists());
        let _ = std::fs::remove_dir_all(store.root());
    }

    #[test]
    fn versions_are_numbered_within_their_family() {
        let v = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(Store::version_name("night drive", &v(&["night drive"]), &v(&["night drive"])), "night drive v2", "the first counts as v1");
        assert_eq!(Store::version_name("night drive", &v(&["night drive", "night drive v2", "night drive v3"]), &[]), "night drive v4");
        assert_eq!(
            Store::version_name("night drive v2", &v(&["night drive", "night drive v2"]), &[]),
            "night drive v3",
            "a version's version counts on"
        );
        // A renamed version does not hold its number; a name taken elsewhere is skipped.
        assert_eq!(Store::version_name("night drive", &v(&["night drive", "late"]), &v(&["night drive v2"])), "night drive v3");
        assert_eq!(Store::version_name("take v", &[], &[]), "take v v2");
        assert_eq!(Store::version_name("", &[], &[]), "untitled v2");
    }

    #[test]
    fn a_version_records_its_lineage_and_starts_its_history_at_the_common_ancestor() {
        let (store, _dir) = temp_store();
        let mut a = ProjectFile::new("root1".into(), 100);
        a.name = "night drive".into();
        store.write(&a).unwrap();
        std::fs::write(store.session_path("root1"), crate::studio::Studio::new().unwrap().engine.session().to_json().unwrap()).unwrap();
        let before = std::fs::read(store.dir("root1").join(super::META_FILE)).unwrap();
        let v2 = store.new_version("root1", "v2id", "night drive v2").unwrap();
        let l = v2.lineage.clone().unwrap();
        assert_eq!((l.family.as_str(), l.parent.as_str(), l.parent_name.as_str()), ("root1", "root1", "night drive"));
        assert_eq!(l.parent_step, None, "the parent had no history yet");
        assert_eq!(store.read("v2id").unwrap(), v2, "read back");
        assert_eq!(std::fs::read(store.dir("root1").join(super::META_FILE)).unwrap(), before, "the parent untouched");
        assert!(!store.dir("root1").join(crate::history::DIR).exists(), "nothing written beside it either");
        // The ancestor is the first step of the version's own history.
        let base = l.base.unwrap();
        let h = crate::history::History::open(&store.dir("v2id"));
        let state = h.load(&base.step).unwrap();
        assert_eq!(
            h.read(|t| t.step(&base.step).map(|s| (s.label.clone(), s.session.clone()))),
            Some(("version of night drive".into(), base.session))
        );
        assert_eq!(state.meta.name, "night drive v2");
        drop(h);
        // A version of the version: the same family, its parent's step recorded.
        let v3 = store.new_version("v2id", "v3id", "night drive v3").unwrap();
        let l3 = v3.lineage.unwrap();
        assert_eq!((l3.family.as_str(), l3.parent.as_str()), ("root1", "v2id"));
        assert_eq!(l3.parent_step.as_deref(), Some(base.step.as_str()));
        assert_eq!(store.read("v3id").unwrap().family(), "root1");
        assert_eq!(store.read("root1").unwrap().family(), "root1");
        let _ = std::fs::remove_dir_all(store.root());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_copy_leaves_nothing_behind() {
        use std::os::unix::fs::PermissionsExt;
        let (store, _dir) = temp_store();
        store.write(&ProjectFile::new("src2".into(), 100)).unwrap();
        std::fs::write(store.session_path("src2"), "{}").unwrap();
        let audio = store.dir("src2").join("Audio Files");
        std::fs::create_dir_all(&audio).unwrap();
        std::fs::write(audio.join("a.wav"), b"RIFF a").unwrap();
        let locked = audio.join("b.wav");
        std::fs::write(&locked, b"RIFF b").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let r = store.copy_project("src2", "dst4", "x");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(r.is_err(), "an unreadable file fails the copy");
        let left: Vec<_> = std::fs::read_dir(store.root().join("projects")).unwrap().filter_map(Result::ok).map(|e| e.file_name()).collect();
        assert_eq!(left, ["src2"], "no half-made project");
        assert_eq!(store.list().len(), 1);
        let _ = std::fs::remove_dir_all(store.root());
    }
}
