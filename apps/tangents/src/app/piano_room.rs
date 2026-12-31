//! The piano room: a screen of its own beside the welcome screen (its door is the first tile of
//! the welcome screen's first column, see `gallery::entry`). It slides in from the left, the welcome screen moving off to the
//! right; escape or the dot at its top right (the wordmark's left handle, see `lead`) slides back. No project needs to be open, and
//! an open one is left as it is.
//!
//! The room is a wireframe room in the manner of warped golf's clubhouse lobby with an upright
//! piano in its middle (see `ui::room3d`): two candles on it flicker while the room shows (a
//! [`FLAME_TICK`] of its own, only then); every frame comes only while the eye moves, the keys
//! move or notes float in the roll.
//!
//! **Playing.** The piano is a tg-piano of the room's own ([`sound`]): its keys clicked (press,
//! release, dragged across for a glissando), the computer keyboard (note input's keys
//! and arrows in the room's key and scale, see `computer_keys`; here always on, caps lock or not) and the MIDI input chosen in the panel
//! (all, one, none) play it; the sustain pedal (controller 64) holds and its pedal goes down.
//! What is played floats along the bottom ([`roll`]). A MIDI file dropped on the room plays on
//! it ([`midi_play`]): space pauses and plays on, escape stops (and, nothing playing, leaves).
//!
//! **The panel** (top right, a card that expands over the room; see `panel`, `place`; its form,
//! place and size kept in the prefs): tg-piano's controls, its hd switch, the MIDI input, the candles' pad (across: how warm and still, up:
//! how bright) and their switch (hidden, their light stays on the keys), and the room's two
//! colours, its background and its lines (with the settings' colour picker, free here: any
//! colour; per theme mode, each with a reset to the theme's own). All kept in the prefs with
//! the roll's height. The panel stands on its own opaque themed ground and the roll picks its
//! ink by contrast, so both read on any background.
//!
//! **The candles** stand on the floor in front of the piano; each is dragged over the floor
//! (kept off the piano and on the lit floor), a double click sends it back to its place; their
//! places are kept in the prefs. **The floor pad** sets how far the planks reach before they
//! fade (across) and how long the fade is (up); the default puck is the floor as it was.
//!
//! **The piano** is the mahogany upright, drawn by two sliders (kept in the prefs): its glowing
//! lines and its textures (lit, polished wood and brass; its wood colour and gloss set in the
//! panel, there while the textures show), freely mixed ([`LINES`], [`TEXTURES`] at first).
//!
//! **Snap to scale** (the panel's card: the room's own root and scale, C major at first, and two
//! switches, both off at first): notes played live (clicked, typed, the devices') and a file's
//! notes go to the nearest pitch of the scale, each with its own switch (see `sound::Snap`).

mod beats;
mod capture;
mod card;
mod found;
mod grid;
mod trace;
pub mod made;
mod handover;
pub mod library_view;
pub mod code_play;
pub mod doc;
mod metronome;
pub mod moves;
pub mod midi_play;
mod panel;
pub mod place;
pub mod presets;
mod presets_view;
pub mod roll;
mod rest;
mod scrub;
pub mod sound;
mod sync;
pub mod timeline;
#[cfg(test)]
mod sound_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod library_tests;
#[cfg(test)]
mod panel_tests;
#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod click_tests;
#[cfg(test)]
mod grid_tests;
#[cfg(test)]
mod made_tests;
#[cfg(test)]
mod handover_tests;
#[cfg(test)]
mod presets_tests;

use super::{Message, Tangents};
use crate::model::project::{PianoRoomPrefs, Prefs, RoomColors};
use crate::model::theme::Mode;
use crate::ui::room3d::{self, camera::Preset, scene};
use crate::ui::theme;
use iced::keyboard::{self, key::Code, key::Physical};
use iced::widget::{canvas, column, container, opaque, space, stack};
use iced::{Element, Length, Padding, Task};
use midi_play::{FilePlay, Schedule};
use roll::{Ahead, FloatRoll, Pane, Paper, RollInput, RollView};
use room3d::RollMod;
use sound::{RoomLink, RoomSound};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The metronome's place on the floor at first.
#[cfg(test)]
pub const METRONOME_AT: [f32; 2] = metronome::AT;
/// The flames' tick while the room shows (about 30 frames a second).
pub const FLAME_TICK: Duration = Duration::from_millis(33);
/// The candles pad's place at first: the low corner (dim).
pub const CANDLES: (f32, f32) = (0.0, 0.0);
/// The room's scale at first (on C).
pub const SCALE: &str = "major";
/// The floating roll's height at first, and its bounds.
pub const ROLL_H: f32 = 120.0;
pub const ROLL_MIN: f32 = 48.0;
pub const ROLL_MAX: f32 = 420.0;
/// The piano's wood at first (a deep wine-red mahogany) and its gloss.
pub const WOOD: iced::Color = iced::Color { r: 0x4c as f32 / 255.0, g: 0x10 as f32 / 255.0, b: 0x0d as f32 / 255.0, a: 1.0 };
pub const GLOSS: f32 = 0.85;
/// The piano's lines and textures at first: the glowing wireframe.
pub const LINES: f32 = 1.0;
pub const TEXTURES: f32 = 0.0;
/// The keys' travel: down quickly, up a little slower (time constants, s).
const DIP_DOWN: f32 = 0.012;
const DIP_UP: f32 = 0.05;
/// The right pedal (sustain) among the dips.
const SUSTAIN_PEDAL: usize = scene::KEYS + 2;

#[derive(Debug, Clone)]
pub enum RoomMsg {
    /// The door on the welcome screen (its piano room tile).
    Enter,
    /// Escape or the way-back dot.
    Leave,
    /// The flames' tick.
    Flame(Instant),
    /// A key pressed or let go with the pointer.
    Pointer(room3d::Input),
    /// The panel's own chrome: its form, the section switch, a source's drawer, its place and
    /// size (see `place`).
    Card(place::PanelMsg),
    /// A message of the sound section's controls (the inspector's own, on the room's document:
    /// see `doc`).
    Inner(Box<Message>),
    /// The MIDI input: None every device, Some("") none, else the one named.
    Input(Option<String>),
    /// The candles' pad.
    Candles(crate::ui::xy::XyInput),
    /// The candles' switch (true: pressed; its release does nothing).
    CandlesShown(bool),
    /// One of the room's colours: its picker opened (or closed), picked in, reset.
    ColourOpen(RoomColour),
    ColourPick(RoomColour, crate::ui::color_picker::PickerInput),
    ColourReset(RoomColour),
    /// The roll's top edge.
    Roll(RollInput),
    /// The floor's pad.
    Floor(crate::ui::xy::XyInput),
    /// The room's key: its root (0 = C), its scale.
    Root(u8),
    Scale(String),
    /// The snap switches (true: pressed; the release does nothing): notes played live, a file's.
    SnapLive(bool),
    /// "Follow chord sheet" switched (see `moves`).
    FollowSheet(bool),
    SnapFile(bool),
    /// The hatching switches (true: pressed; the release does nothing): the piano's, the floor's.
    HatchPiano(bool),
    HatchFloor(bool),
    /// The roll mod (off, mechanical, holographic).
    RollMod(RollMod),
    /// The piano's lines and textures sliders.
    Lines(crate::ui::range::RangeInput),
    Textures(crate::ui::range::RangeInput),
    /// The piano's gloss slider.
    Gloss(crate::ui::range::RangeInput),
    /// One of the holographic pane's sliders.
    Holo(Slider, crate::ui::range::RangeInput),
    /// The background: plain or a gradient (in the theme mode shown).
    Gradient(room3d::Gradient),
    /// The holographic notes' colour: fixed (`None`) or by a colour system.
    NoteScale(Option<crate::model::note_colour::System>),
    /// The holographic notes move toward the player (true) or away through the piano.
    HoloToward(bool),
    /// The holographic pane's other half shown (the extension) or not.
    HoloExtension(bool),
    /// A midi file's speed slider; its tempo as written (false) or fixed.
    MidiSpeed(crate::ui::range::RangeInput),
    MidiFixed(bool),
    /// The library's search (see `library_view`).
    Find(library_view::FindMsg),
    /// Input › file: "choose file…" (a dialog), the file chosen; play or pause, stop.
    FileChoose,
    FileChosen(Option<std::path::PathBuf>),
    /// Input › captures: the switch (true: pressed), one chosen, the folder shown.
    Capture(bool),
    CaptureLoad(std::path::PathBuf),
    CaptureReveal,
    FilePlay,
    FileStop,
    /// Input › code: the editor, play or pause, the tempo's field.
    CodeEdit(iced::widget::text_editor::Action),
    CodePlay,
    CodeBpm(String),
    /// Time & key: the tempo's field, the signature's numerator or denominator chosen, the
    /// metronome's switch (true: pressed; the release does nothing), the click's level.
    Bpm(String),
    Meter(Option<u8>, Option<u8>),
    Metronome(bool),
    ClickLevel(crate::ui::range::RangeInput),
    /// The bottom roll's corner: its zoom slider (0 … 1 along it) moved and let go, "fit", play
    /// or pause.
    RollZoom(f32),
    RollZoomDone,
    RollFit,
    RollPlay,
    /// The scrub velocity damper's slider.
    ScrubVel(crate::ui::range::RangeInput),
    /// Time & key › found bars: a correction, the switch.
    Found(found::FoundMsg),
    /// Look & feel › roll: the bottom roll's notes in the note colours (true: pressed).
    RollColours(bool),
    /// "make project" by the roll: a project from the bars chosen (see `made`).
    Make,
    /// The presets' choosers (see `presets`).
    Preset(presets::PresetMsg),
}

/// The room's own sliders (the panel's): the piano's lines, textures and gloss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slider {
    Lines,
    Textures,
    Gloss,
    /// The holographic pane's (see [`HOLO`]): its lines' thickness, glow, alpha; its notes'
    /// glow, depth, gloss; how much the piano dims what lies behind it.
    Holo(usize),
    /// A midi file's speed (see `midi_play::speed_at`).
    MidiSpeed,
    /// The scrub velocity damper (see `timeline::damped`).
    ScrubVel,
}

/// The holographic pane's sliders: (label, default, tip). The first seven are kept in the prefs'
/// `holo`, the tail's apart (`holo_tail`).
pub const HOLO: [(&str, f32, &str); 8] = [
    ("line", 0.35, "the pane's lines: hairline … bold"),
    ("glow", 0.5, "the glow round the pane's lines"),
    ("alpha", 0.8, "how strongly the pane and its notes show"),
    ("note glow", 0.5, "the soft glow round the notes"),
    ("note depth", 0.3, "flat at 0; up, each note rises into the shape of its sound: struck, dying away, a waveform on top (to 6 cm)"),
    ("note gloss", 0.5, "the notes' shine: matt … glassy"),
    ("behind piano", 0.4, "the pane and notes seen through the piano: 0 as bright … 100 hidden"),
    ("tail opacity", 0.35, "how much the far end of a long note shows: 0 fades it out … 100 as solid as its head"),
];

impl Slider {
    /// Whether it answers now (the gloss only while the textures show, the pane's while it is
    /// the roll mod).
    pub fn enabled(self, r: &RoomState) -> bool {
        match self {
            Slider::Gloss => r.textures > 0.0,
            Slider::Holo(_) => r.roll_mod == RollMod::Holographic,
            Slider::Lines | Slider::Textures | Slider::MidiSpeed | Slider::ScrubVel => true,
        }
    }

    /// Its value in `r` and its default.
    fn value(self, r: &mut RoomState) -> (&mut f32, f32) {
        match self {
            Slider::Lines => (&mut r.lines, LINES),
            Slider::Textures => (&mut r.textures, TEXTURES),
            Slider::Gloss => (&mut r.gloss, GLOSS),
            Slider::MidiSpeed => (&mut r.midi_speed, 0.5),
            Slider::ScrubVel => (&mut r.scrub_vel, timeline::DAMPER),
            Slider::Holo(i) => {
                let i = i.min(HOLO.len() - 1);
                (&mut r.holo[i], HOLO[i].1)
            }
        }
    }
}

/// The room's two colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomColour {
    Background,
    Lines,
    /// The piano's wood (one for both theme modes).
    Wood,
    /// The holographic pane's colour and its notes' fixed colour (one for both theme modes).
    Pane,
    Note,
    /// The background gradient's second colour.
    Background2,
}

impl RoomColour {
    pub fn label(self) -> &'static str {
        match self {
            RoomColour::Background => "background",
            RoomColour::Lines => "lines",
            RoomColour::Wood => "wood",
            RoomColour::Pane => "colour",
            RoomColour::Note => "note colour",
            RoomColour::Background2 => "background 2",
        }
    }

    /// Its default: the theme's main background, the theme's ink (white in dark, the warm black
    /// in light).
    pub fn default_colour(self) -> iced::Color {
        match self {
            RoomColour::Background | RoomColour::Background2 => theme::background(),
            RoomColour::Lines | RoomColour::Pane => theme::text(),
            RoomColour::Wood => WOOD,
            RoomColour::Note => theme::accent(),
        }
    }

    /// Its slot among a theme mode's colours (the wood has none: it is the room's own).
    fn slot(self, c: &mut RoomColors) -> Option<&mut Option<String>> {
        match self {
            RoomColour::Background => Some(&mut c.background),
            RoomColour::Lines => Some(&mut c.lines),
            RoomColour::Background2 => Some(&mut c.background2),
            RoomColour::Wood | RoomColour::Pane | RoomColour::Note => None,
        }
    }

    fn kept(self, c: &RoomColors) -> Option<&str> {
        match self {
            RoomColour::Background => c.background.as_deref(),
            RoomColour::Lines => c.lines.as_deref(),
            RoomColour::Background2 => c.background2.as_deref(),
            RoomColour::Wood | RoomColour::Pane | RoomColour::Note => None,
        }
    }
}

pub struct RoomState {
    pub open: bool,
    /// Its first entrance has been seen in this run (see `entrance`).
    pub entered: bool,
    /// The control panel: its form, section, drawer, place and size (kept in the prefs).
    pub panel: place::Panel,
    pub candles: (f32, f32),
    /// The candles drawn (hidden: their light stays).
    pub candles_shown: bool,
    /// The room's colours, per theme mode.
    pub dark: RoomColors,
    pub light: RoomColors,
    /// The colour whose picker is open, and the picker's hue.
    pub colour_open: Option<RoomColour>,
    pub hue: f32,
    pub roll_h: f32,
    /// The candles' places on the floor (x, z), left then right.
    pub candle_at: [[f32; 2]; 2],
    /// The floor pad's puck (across: extent, up: the fade's length).
    pub floor: (f32, f32),
    /// The room's key for snap to scale, and its switches (live notes, a file's).
    pub root: u8,
    pub scale: String,
    pub snap_live: bool,
    pub snap_file: bool,
    /// The piano's lines and textures (0 … 1), its wood ("#rrggbb", `None` the mahogany) and
    /// gloss.
    pub lines: f32,
    pub textures: f32,
    /// Tone drawn as hatching: on the piano, on the floor's shadows.
    pub hatch_piano: bool,
    pub hatch_floor: bool,
    pub wood: Option<String>,
    pub gloss: f32,
    /// The holographic pane's sliders (see [`HOLO`]), its colour and its notes' fixed colour
    /// ("#rrggbb"; `None` the room's lines' colour, the accent), its notes' colour system
    /// (`None`: the fixed colour).
    pub holo: [f32; 8],
    /// The notes move toward the player (born at the keys' front edge) rather than away through
    /// the piano (born at the felt); the other half of the pane shown too (the extension).
    pub holo_toward: bool,
    pub holo_extension: bool,
    pub holo_colour: Option<String>,
    pub note_colour: Option<String>,
    pub note_scale: Option<crate::model::note_colour::System>,
    /// A view for the room to go to (the look's steps), once per number.
    pub preset: (u32, Preset),
    /// The room's clock: when the room opened, the seconds since (`real`: the keys, the candles,
    /// the roll mods run on it), and the live timeline's time (`time`: what was played is on it;
    /// it stands still in a rest, see `rest`): `real` less the rests' time skipped (`skip`),
    /// where it stands in a rest, since when nothing has been played (`quiet`; `stirred`:
    /// anything has been, this visit).
    since: Option<Instant>,
    pub time: f32,
    pub real: f32,
    skip: f64,
    rest: Option<f64>,
    quiet: Option<f64>,
    stirred: bool,
    /// When the keys and the roll last moved on.
    stepped: Option<Instant>,
    /// 88 keys, then the three pedals: how far down each is shown (0 … 1).
    pub dips: [f32; 92],
    /// The room's way in to its instrument, while the room is there (its document beside the
    /// project's: see `doc`).
    pub sound: Option<RoomSound>,
    /// The room's document's revision its player has, and when it last changed unsaved.
    pub doc_rev: u64,
    pub doc_changed: Option<Instant>,
    /// The app's devices to the piano (the app's MIDI tap holds it too).
    pub link: Arc<RoomLink>,
    /// The MIDI input chosen (see [`RoomMsg::Input`]).
    pub input: Option<String>,
    pub roll: FloatRoll,
    /// The roll mod shown, the mechanism's paper, the holographic pane, a playing file's notes
    /// (for them to be seen coming), the sustain pedal as last seen (down or not).
    pub roll_mod: RollMod,
    pub paper: Paper,
    pub pane: Pane,
    ahead: Vec<Ahead>,
    pedal_was: bool,
    /// The pitches sounding at the last step (for the roll).
    sounding: Vec<u8>,
    /// The computer keyboard: octave and velocity, keys down (key, pitch).
    pub feel: crate::app::computer_keys::Feel,
    typed: Vec<(Code, u8)>,
    /// A dropped file playing (or paused), what it plays (to play again; as read), and that
    /// timed as it plays (as written or at a fixed tempo), and its timeline's regions (see
    /// `grid`: all on its own grid).
    pub file: Option<FilePlay>,
    schedule: Option<Schedule>,
    timed: Option<Schedule>,
    file_grid: grid::Regions,
    /// A midi file's speed (the slider's place, 0 … 1: see `midi_play::speed_at`) and its tempo
    /// fixed (true) or as written.
    pub midi_speed: f32,
    pub midi_fixed: bool,
    /// The bottom roll (see `scrub`, `timeline`): its zoom (points a second) and playhead (a
    /// share of its width; both kept), where the view of what was played stands (None: it
    /// follows now), the pane held, its glide (and when it last moved), the notes a scrub
    /// sounds, the scrub velocity damper (kept), a capture played again, the wheel's last move,
    /// the capture loaded into the roll (None: this visit's), the real clock's start.
    pub zoom: f32,
    pub playhead: f32,
    pub view: Option<f64>,
    hold: Option<timeline::Hold>,
    pub glide: timeline::Glide,
    glide_at: Option<Instant>,
    voices: timeline::Voices,
    pub scrub_vel: f32,
    pub replay: Option<FilePlay>,
    wheel_at: Option<Instant>,
    pub loaded: Option<String>,
    /// What the chord sheet makes of the bars looped (see `moves`).
    pub moves: moves::Moves,
    epoch: Instant,
    /// Time & key (see `metronome`): the signature, the metronome on, its click's level, its
    /// place on the floor (all kept), where its clock's bar 1 is (the room's clock), the bars
    /// chosen to loop (on a file's clock or the room's: `band_file`), the strip's gesture.
    pub meter: (u8, u8),
    pub metronome: bool,
    pub click_level: f32,
    pub metronome_at: [f32; 2],
    pub clock_t0: f64,
    pub band: Option<(f64, f64)>,
    pub band_file: bool,
    strip: Option<metronome::StripDrag>,
    /// Capture (see `capture`): this visit's, the list; this visit's roll while a capture is
    /// loaded, the loaded one's missing spans; the file playing's path.
    pub capture: capture::Capture,
    pub live: Option<FloatRoll>,
    pub gaps: Vec<roll::Gap>,
    pub file_path: Option<std::path::PathBuf>,
    /// The file's name (as dropped or chosen; a library piece's title), while one is loaded.
    pub file_name: Option<String>,
    /// The library's search over the room (see `library_view`).
    pub find: library_view::Find,
    /// Tests: the library to search (the app's is `library::shared`; a test build sees none
    /// unless one is set here).
    pub library_override: Option<Arc<crate::library::Library>>,
    /// Input › code: its text, tempo, and the pattern playing.
    pub code: code_play::CodeState,
    /// The bars found in free playing (see `found`).
    pub found: found::Found,
    /// The click's beats as the room's player has them (see `sync`), the scrubbed clicks struck,
    /// when the click ends for a hand-over (see `handover`), what was playing when the pane was
    /// grabbed.
    pub click: Option<soundcraft_playback::beats::Beats>,
    pub click_shots: usize,
    pub click_until: Option<u64>,
    pub resume: Option<sync::Resume>,
    /// The output clock at the room's time 0, and (tests) the output clock now.
    pub out_base: Option<u64>,
    pub out_now: Option<u64>,
    /// The timeline's regions on and off the metronome's grid (see `grid`): this visit's (a
    /// capture's while one is loaded, this visit's kept beside); the metronome's count to
    /// begin at bar 1 when the room follows now again.
    pub regions: grid::Regions,
    pub live_regions: Option<grid::Regions>,
    pub count_due: bool,
    /// Notes played while a capture played again, set aside (source, pitch): see `capture`.
    aside: Vec<(u8, u8)>,
    /// What the trace last saw the room's player and the project's do (see `trace`).
    seen: (trace::Seen, trace::Seen),
    /// The bottom roll's notes in the note colours (the holographic pane's; kept).
    pub roll_colours: bool,
    /// The room leaves for the editor (a project made from its bars), not the welcome screen.
    pub to_main: bool,
    /// A project being made from the bars chosen (see `made`).
    pub making: Option<handover::Making>,
    /// The project's player is left playing while the editor opens the project (see `handover`).
    pub handing: Option<f64>,
    /// The sound and look & feel presets (see `presets`).
    pub presets: presets::Presets,
}

impl RoomState {
    pub fn new(prefs: Option<&Prefs>, link: Arc<RoomLink>) -> RoomState {
        let saved = prefs.and_then(|p| p.piano_room.as_ref());
        // A colour that does not read as one is the default.
        let colours = |c: &RoomColors| RoomColors {
            background: c.background.clone().filter(|h| crate::model::theme::parse_hex(h).is_some()),
            lines: c.lines.clone().filter(|h| crate::model::theme::parse_hex(h).is_some()),
            gradient: c.gradient.clone().filter(|g| room3d::Gradient::from_label(g).is_some()),
            background2: c.background2.clone().filter(|h| crate::model::theme::parse_hex(h).is_some()),
        };
        RoomState {
            entered: false,
            open: false,
            panel: place::Panel::from_prefs(saved.and_then(|s| s.panel.as_ref())),
            candles: saved.map_or(CANDLES, |s| (s.candles.0.clamp(0.0, 1.0), s.candles.1.clamp(0.0, 1.0))),
            candles_shown: saved.is_none_or(|s| !s.candles_hidden),
            dark: saved.map(|s| colours(&s.dark)).unwrap_or_default(),
            light: saved.map(|s| colours(&s.light)).unwrap_or_default(),
            colour_open: None,
            hue: 0.0,
            roll_h: saved.map_or(ROLL_H, |s| s.roll_h.clamp(ROLL_MIN, ROLL_MAX)),
            candle_at: saved.and_then(|s| s.candle_at).filter(|c| c.iter().flatten().all(|v| v.is_finite())).unwrap_or(scene::CANDLES_AT),
            floor: saved.and_then(|s| s.floor).map_or(scene::FLOOR_PAD, |(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))),
            root: saved.and_then(|s| s.key.as_ref()).map_or(0, |k| k.0 % 12),
            scale: saved.and_then(|s| s.key.as_ref()).map(|k| k.1.clone()).filter(|m| crate::model::scales::is_mode(m)).unwrap_or_else(|| SCALE.to_string()),
            snap_live: saved.is_some_and(|s| s.snap_live),
            snap_file: saved.is_some_and(|s| s.snap_file),
            lines: saved.map_or(LINES, |s| piano_mix(s).0),
            textures: saved.map_or(TEXTURES, |s| piano_mix(s).1),
            hatch_piano: saved.is_some_and(|s| s.hatch_piano),
            hatch_floor: saved.is_some_and(|s| s.hatch_floor),
            wood: saved.and_then(|s| s.wood.clone()).filter(|h| crate::model::theme::parse_hex(h).is_some()),
            gloss: saved.and_then(|s| s.gloss).filter(|g| g.is_finite()).map_or(GLOSS, |g| g.clamp(0.0, 1.0)),
            holo: {
                let mut h = HOLO.map(|h| h.1);
                if let Some(kept) = saved.and_then(|s| s.holo).filter(|h| h.iter().all(|v| v.is_finite())) {
                    h[..7].copy_from_slice(&kept.map(|v| v.clamp(0.0, 1.0)));
                }
                if let Some(t) = saved.and_then(|s| s.holo_tail).filter(|t| t.is_finite()) {
                    h[7] = t.clamp(0.0, 1.0);
                }
                h
            },
            holo_toward: saved.is_some_and(|s| s.holo_toward),
            holo_extension: saved.is_some_and(|s| s.holo_extension),
            holo_colour: saved.and_then(|s| s.holo_colour.clone()).filter(|h| crate::model::theme::parse_hex(h).is_some()),
            note_colour: saved.and_then(|s| s.note_colour.clone()).filter(|h| crate::model::theme::parse_hex(h).is_some()),
            note_scale: saved.and_then(|s| s.note_scale.as_deref()).and_then(crate::model::note_colour::System::parse),
            preset: (0, Preset::Home),
            since: None,
            time: 0.0,
            real: 0.0,
            skip: 0.0,
            rest: None,
            quiet: None,
            stirred: false,
            stepped: None,
            dips: [0.0; 92],
            sound: None,
            doc_rev: 0,
            doc_changed: None,
            link,
            input: None,
            roll: FloatRoll::default(),
            roll_mod: saved.and_then(|s| s.roll_mod.as_deref()).and_then(RollMod::from_label).unwrap_or_default(),
            paper: Paper::default(),
            pane: Pane::default(),
            ahead: Vec::new(),
            pedal_was: false,
            sounding: Vec::new(),
            feel: crate::app::computer_keys::Feel::default(),
            typed: Vec::new(),
            file: None,
            schedule: None,
            timed: None,
            file_grid: grid::Regions::default(),
            midi_speed: saved.and_then(|s| s.midi_speed).filter(|v| v.is_finite()).map_or(0.5, |v| v.clamp(0.0, 1.0)),
            midi_fixed: saved.is_some_and(|s| s.midi_fixed),
            zoom: saved.and_then(|s| s.roll_zoom).filter(|z| z.is_finite()).map_or(timeline::ZOOM, |z| z.clamp(timeline::ZOOM_MIN, timeline::ZOOM_MAX)),
            playhead: saved.and_then(|s| s.playhead).filter(|p| p.is_finite()).map_or(timeline::PLAYHEAD, |p| p.clamp(0.0, 1.0)),
            view: None,
            hold: None,
            glide: timeline::Glide::default(),
            glide_at: None,
            voices: timeline::Voices::default(),
            scrub_vel: saved.and_then(|s| s.scrub_vel).filter(|v| v.is_finite()).map_or(timeline::DAMPER, |v| v.clamp(0.0, 1.0)),
            replay: None,
            wheel_at: None,
            loaded: None,
            moves: moves::Moves::default(),
            epoch: Instant::now(),
            meter: saved.and_then(|s| s.meter).filter(|m| (1..=12).contains(&m.0) && metronome::DENOMINATORS.contains(&m.1)).unwrap_or(metronome::METER),
            metronome: saved.is_some_and(|s| s.metronome),
            click_level: saved.and_then(|s| s.click_level).filter(|v| v.is_finite()).map_or(metronome::LEVEL, |v| v.clamp(0.0, 1.0)),
            metronome_at: saved.and_then(|s| s.metronome_at).filter(|p| p.iter().all(|v| v.is_finite())).unwrap_or(metronome::AT),
            clock_t0: 0.0,
            band: None,
            band_file: false,
            strip: None,
            capture: capture::Capture::new(saved.is_some_and(|s| s.capture_off)),
            live: None,
            gaps: Vec::new(),
            file_path: None,
            file_name: None,
            find: library_view::Find::default(),
            library_override: None,
            // The room's tempo (the code's kept before it, if any).
            code: code_play::CodeState::new(saved.and_then(|s| s.code.as_deref()).unwrap_or_default(), saved.and_then(|s| s.bpm.or(s.code_bpm)).unwrap_or(code_play::BPM)),
            click: None,
            click_shots: 0,
            click_until: None,
            resume: None,
            out_base: None,
            out_now: None,
            regions: grid::Regions::default(),
            live_regions: None,
            count_due: false,
            aside: Vec::new(),
            seen: Default::default(),
            found: found::Found::new(saved.is_some_and(|s| s.found_bars_off)),
            roll_colours: saved.is_some_and(|s| s.roll_colours),
            to_main: false,
            making: None,
            handing: None,
            presets: presets::Presets::default(),
        }
    }

    /// What the prefs keep.
    pub fn prefs(&self) -> PianoRoomPrefs {
        PianoRoomPrefs {
            candles: self.candles,
            roll_h: self.roll_h,
            candles_hidden: !self.candles_shown,
            dark: self.dark.clone(),
            light: self.light.clone(),
            candle_at: (self.candle_at != scene::CANDLES_AT).then_some(self.candle_at),
            floor: (self.floor != scene::FLOOR_PAD).then_some(self.floor),
            key: (self.root != 0 || self.scale != SCALE).then(|| (self.root, self.scale.clone())),
            snap_live: self.snap_live,
            snap_file: self.snap_file,
            piano: None,
            lines: (self.lines != LINES).then_some(self.lines),
            textures: (self.textures != TEXTURES).then_some(self.textures),
            hatch_piano: self.hatch_piano,
            hatch_floor: self.hatch_floor,
            roll_mod: (self.roll_mod != RollMod::Off).then(|| self.roll_mod.label().to_string()),
            wood: self.wood.clone(),
            gloss: (self.gloss != GLOSS).then_some(self.gloss),
            holo: (self.holo[..7] != HOLO.map(|h| h.1)[..7]).then(|| {
                let mut h = [0.0; 7];
                h.copy_from_slice(&self.holo[..7]);
                h
            }),
            holo_tail: (self.holo[7] != HOLO[7].1).then_some(self.holo[7]),
            holo_toward: self.holo_toward,
            holo_extension: self.holo_extension,
            midi_speed: (self.midi_speed != 0.5).then_some(self.midi_speed),
            midi_fixed: self.midi_fixed,
            holo_colour: self.holo_colour.clone(),
            note_colour: self.note_colour.clone(),
            note_scale: self.note_scale.map(|s| s.label().to_string()),
            panel: self.panel.prefs(),
            code: (!self.code.text.trim().is_empty()).then(|| self.code.text.clone()),
            code_bpm: None,
            roll_zoom: (self.zoom != timeline::ZOOM).then_some(self.zoom),
            playhead: (self.playhead != timeline::PLAYHEAD).then_some(self.playhead),
            scrub_vel: (self.scrub_vel != timeline::DAMPER).then_some(self.scrub_vel),
            bpm: (self.code.bpm != code_play::BPM).then_some(self.code.bpm),
            meter: (self.meter != metronome::METER).then_some(self.meter),
            metronome: self.metronome,
            click_level: (self.click_level != metronome::LEVEL).then_some(self.click_level),
            metronome_at: (self.metronome_at != metronome::AT).then_some(self.metronome_at),
            capture_off: self.capture.off,
            found_bars_off: self.found.off,
            roll_colours: self.roll_colours,
        }
    }

    /// What the code plays now (its text, tempo, the room's key).
    pub fn code_setup(&self) -> code_play::Setup {
        let (root, scale) = self.key_now();
        code_play::Setup { text: self.code.text.clone(), bpm: self.code.bpm, root, scale }
    }

    /// Something plays back: a file not paused, or the code.
    pub fn playing_back(&self) -> bool {
        self.file.as_ref().is_some_and(|f| !f.paused()) || self.code.play.is_some()
    }

    /// The floor's shape from its pad.
    pub fn floor_shape(&self) -> scene::FloorShape {
        scene::FloorShape::from_pad(self.floor)
    }

    /// The snap maps now (live, file): the room's scale's where its switch is on.
    pub fn snap_maps(&self) -> (Option<[u8; 128]>, Option<[u8; 128]>) {
        let (root, scale) = self.key_now();
        let map = crate::model::harmony::snap_map(root, &scale);
        (self.snap_live.then_some(map), self.snap_file.then_some(map))
    }

    fn apply_snap(&self) {
        let (live, file) = self.snap_maps();
        self.link.snap.set(live, file);
    }

    fn colours(&self, mode: Mode) -> &RoomColors {
        match mode {
            Mode::Dark => &self.dark,
            Mode::Light => &self.light,
        }
    }

    fn colours_mut(&mut self, mode: Mode) -> &mut RoomColors {
        match mode {
            Mode::Dark => &mut self.dark,
            Mode::Light => &mut self.light,
        }
    }

    /// `which` colour in `mode` (the theme's own while none is kept), and whether one is kept.
    pub fn colour(&self, which: RoomColour, mode: Mode) -> (iced::Color, bool) {
        let kept = match which {
            RoomColour::Wood => self.wood.as_deref(),
            RoomColour::Pane => self.holo_colour.as_deref(),
            RoomColour::Note => self.note_colour.as_deref(),
            _ => which.kept(self.colours(mode)),
        };
        match kept.and_then(crate::model::theme::parse_hex) {
            Some([r, g, b]) => (iced::Color::from_rgb8(r, g, b), true),
            // The pane is drawn in the room's lines' colour till it has its own.
            None if which == RoomColour::Pane => (self.colour(RoomColour::Lines, mode).0, false),
            // The gradient's second colour: a shade of the first (lighter in a dark room,
            // darker in a light one).
            None if which == RoomColour::Background2 => (theme::shade_of(self.colour(RoomColour::Background, mode).0), false),
            None => (which.default_colour(), false),
        }
    }

    /// Keeps `c` as `which` colour in `mode` (equal to the default, or `None`: the default).
    pub fn set_colour(&mut self, which: RoomColour, mode: Mode, c: Option<iced::Color>) {
        let hex = crate::ui::palette::hex;
        let d = hex(which.default_colour());
        let h = c.map(hex).filter(|h| *h != d);
        match which {
            RoomColour::Wood => self.wood = h,
            RoomColour::Pane => self.holo_colour = c.map(hex),
            RoomColour::Note => self.note_colour = h,
            _ => {
                // The second background's default follows the first: kept as picked.
                let h = if which == RoomColour::Background2 { c.map(hex) } else { h };
                if let Some(slot) = which.slot(self.colours_mut(mode)) {
                    *slot = h;
                }
            }
        }
    }

    /// Whether `which` colour can be changed now: the wood while the textures show, the pane's
    /// while it is the roll mod, the notes' fixed one while no colour system colours them.
    pub fn colour_enabled(&self, which: RoomColour, mode: Mode) -> bool {
        let holo = self.roll_mod == RollMod::Holographic;
        match which {
            RoomColour::Background2 => self.gradient(mode) != room3d::Gradient::Plain,
            RoomColour::Wood => self.textures > 0.0,
            RoomColour::Pane => holo,
            RoomColour::Note => (holo || self.roll_colours) && self.note_scale.is_none(),
            RoomColour::Background | RoomColour::Lines => true,
        }
    }

    /// The background's gradient in `mode`.
    pub fn gradient(&self, mode: Mode) -> room3d::Gradient {
        self.colours(mode).gradient.as_deref().and_then(room3d::Gradient::from_label).unwrap_or_default()
    }

    /// A midi file's speed now (a share: 1 as written).
    pub fn speed(&self) -> f64 {
        midi_play::speed_at(self.midi_speed)
    }

    /// The half of the holographic pane the notes travel on: away from the player through the
    /// piano (from the felt), or toward the player (from the keys' front edge).
    pub fn travel_half(&self) -> room3d::holo::Half {
        if self.holo_toward { room3d::holo::Half::Front } else { room3d::holo::Half::Back }
    }

    /// A holographic note's colour: the fixed one, or its pitch's in the colour system (the
    /// room's root as the tonic).
    pub fn note_rgb(&self, pitch: u8, mode: Mode) -> iced::Color {
        match self.note_scale {
            Some(s) => {
                let [r, g, b] = s.rgb((pitch + 12 - self.home_key().0 % 12) % 12);
                iced::Color::from_rgb(r, g, b)
            }
            None => self.colour(RoomColour::Note, mode).0,
        }
    }

    /// The bottom roll's notes' colours by pitch while "note colours in roll" is on (the
    /// holographic notes' own: [`Self::note_rgb`]), else none (the accent).
    pub fn roll_note_colours(&self, mode: Mode) -> Option<Box<[iced::Color; 128]>> {
        if !self.roll_colours {
            return None;
        }
        let mut c = Box::new([iced::Color::BLACK; 128]);
        for (p, slot) in (0u8..128).zip(c.iter_mut()) {
            *slot = self.note_rgb(p, mode);
        }
        Some(c)
    }

    /// The pane held by the pointer.
    pub fn hold_on(&self) -> bool {
        self.hold.is_some()
    }

    /// The room's clock at `now` (seconds since it opened), the live timeline's time with it.
    fn clock(&mut self, now: Instant) -> f32 {
        let since = *self.since.get_or_insert(now);
        let raw = now.saturating_duration_since(since).as_secs_f64();
        // Never back (a tick from before the last one leaves it).
        self.real = self.real.max(raw as f32);
        self.settle(raw);
        self.time = match self.rest {
            Some(p) => p as f32,
            None => self.time.max((raw - self.skip) as f32),
        };
        self.real
    }

    /// Where each key and pedal is going: down while it sounds (the right pedal while the
    /// sustain pedal is down).
    fn targets(&self) -> [f32; 92] {
        let mut t = [0.0; 92];
        if let Some(s) = &self.sound {
            for p in s.held() {
                if let Some(d) = usize::from(p).checked_sub(usize::from(scene::LOWEST)).filter(|i| *i < scene::KEYS).and_then(|i| t.get_mut(i)) {
                    *d = 1.0;
                }
            }
        }
        if self.link.pedal() >= 64 {
            t[SUSTAIN_PEDAL] = 1.0;
        }
        t
    }
}

/// The piano's lines and textures as kept: the sliders where they are, else from the piano kept
/// before them ("real": textures only; "lines" or the old sketch: lines only).
pub fn piano_mix(p: &PianoRoomPrefs) -> (f32, f32) {
    let (lines, textures) = if p.piano.as_deref() == Some("real") { (0.0, 1.0) } else { (LINES, TEXTURES) };
    let kept = |v: Option<f32>, d: f32| v.filter(|v| v.is_finite()).map_or(d, |v| v.clamp(0.0, 1.0));
    (kept(p.lines, lines), kept(p.textures, textures))
}

/// The floating roll's ink and bars on the room's background `bg`: the theme's own where they
/// read (ink 4.5:1, bars 3:1), else whichever of white and the warm black reads better.
pub fn roll_inks(bg: iced::Color) -> (iced::Color, iced::Color) {
    let other = theme::ink_on(bg);
    let ink = if theme::contrast(theme::text(), bg) >= 4.5 { theme::text() } else { other };
    let accent = if theme::contrast(theme::accent(), bg) >= 3.0 { theme::accent() } else { other };
    (ink, accent)
}

/// The player of the room's piano: the output device the app uses, at the rate the app's output
/// runs at (`main_rate`; `None`: none open), so the two never ask the device for different rates
/// (tests run it by hand, the modes without devices have none).
fn open_player(
    cfg: &soundcraft_playback::AudioConfig,
    main_rate: Option<u32>,
) -> impl FnOnce(Arc<soundcraft_engine::model::Session>) -> (soundcraft_playback::Player, Option<soundcraft_playback::Driver>) + '_ {
    move |session| {
        if cfg!(test) {
            let (p, d) = soundcraft_playback::Player::driven(session);
            return (p, Some(d));
        }
        if crate::isolation::offline() {
            (soundcraft_playback::Player::detached(session), None)
        } else {
            let cfg = soundcraft_playback::AudioConfig { sample_rate: main_rate, ..cfg.clone() };
            (soundcraft_playback::Player::with_rule(session, &cfg, soundcraft_playback::devices::RateRule::AsIs), None)
        }
    }
}

impl Tangents {
    pub(super) fn room_msg(&mut self, m: RoomMsg) -> Task<Message> {
        match m {
            RoomMsg::Enter => self.room_enter(),
            RoomMsg::Leave => self.room_leave(),
            RoomMsg::Flame(now) => {
                self.room.clock(now);
                self.room_tick(now);
            }
            RoomMsg::Pointer(i) => self.room_pointer(i),
            RoomMsg::Card(m) => self.room_card_msg(m),
            RoomMsg::Inner(m) => return self.room_inner(*m),
            RoomMsg::Input(v) => self.room_input(v),
            RoomMsg::Candles(i) => self.room_candles(i),
            RoomMsg::CandlesShown(true) => {
                self.room.candles_shown = !self.room.candles_shown;
                self.room_save_prefs();
            }
            RoomMsg::CandlesShown(false) => {}
            // The wood is there while the textures show.
            RoomMsg::ColourOpen(RoomColour::Wood) | RoomMsg::ColourReset(RoomColour::Wood) | RoomMsg::ColourPick(RoomColour::Wood, _)
                if self.room.textures <= 0.0 => {}
            // The pane's colours are there while it is the roll mod (the notes' fixed one while
            // they are not coloured by a system).
            RoomMsg::ColourOpen(w) | RoomMsg::ColourReset(w) | RoomMsg::ColourPick(w, _) if !self.room.colour_enabled(w, self.look.prefs.mode) => {}
            RoomMsg::ColourOpen(w) => self.room_colour_open(w),
            RoomMsg::ColourPick(w, i) => self.room_colour_pick(w, i),
            RoomMsg::ColourReset(w) => {
                self.room.set_colour(w, self.look.prefs.mode, None);
                self.room_save_prefs();
            }
            RoomMsg::Roll(i) => self.room_roll(i, Instant::now()),
            RoomMsg::RollZoom(p) => self.room_zoom(p),
            RoomMsg::RollZoomDone => self.room_save_prefs(),
            RoomMsg::RollFit => self.room_fit(),
            RoomMsg::RollPlay => self.room_transport(),
            RoomMsg::ScrubVel(i) => self.room_slider(Slider::ScrubVel, i),
            RoomMsg::Found(m) => self.room_found(m),
            RoomMsg::RollColours(true) => {
                self.room.roll_colours = !self.room.roll_colours;
                if self.room.colour_open.is_some_and(|w| !self.room.colour_enabled(w, self.look.prefs.mode)) {
                    self.room.colour_open = None;
                }
                self.room_save_prefs();
            }
            RoomMsg::RollColours(false) => {}
            RoomMsg::Make => self.room_make(),
            RoomMsg::Preset(m) => return self.preset_msg(m),
            RoomMsg::Floor(i) => self.room_floor(i),
            RoomMsg::Root(r) => {
                self.view.popup = None;
                self.room_key_by_hand(Some(r), None);
            }
            RoomMsg::Scale(m) => {
                self.view.popup = None;
                self.room_key_by_hand(None, Some(m));
            }
            RoomMsg::FollowSheet(true) => self.room_follow_sheet(),
            RoomMsg::FollowSheet(false) => {}
            RoomMsg::SnapLive(true) => {
                self.room.snap_live = !self.room.snap_live;
                self.room_key_changed();
            }
            RoomMsg::SnapFile(true) => {
                self.room.snap_file = !self.room.snap_file;
                self.room_key_changed();
            }
            RoomMsg::SnapLive(false) | RoomMsg::SnapFile(false) => {}
            RoomMsg::HatchPiano(true) => {
                self.room.hatch_piano = !self.room.hatch_piano;
                self.room_save_prefs();
            }
            RoomMsg::HatchFloor(true) => {
                self.room.hatch_floor = !self.room.hatch_floor;
                self.room_save_prefs();
            }
            RoomMsg::HatchPiano(false) | RoomMsg::HatchFloor(false) => {}
            RoomMsg::RollMod(m) => {
                self.room.roll_mod = m;
                if self.room.colour_open.is_some_and(|w| !self.room.colour_enabled(w, self.look.prefs.mode)) {
                    self.room.colour_open = None;
                }
                self.room_save_prefs();
            }
            RoomMsg::Lines(i) => self.room_slider(Slider::Lines, i),
            RoomMsg::Textures(i) => {
                self.room_slider(Slider::Textures, i);
                if self.room.textures <= 0.0 && self.room.colour_open == Some(RoomColour::Wood) {
                    self.room.colour_open = None;
                }
            }
            RoomMsg::Gloss(i) => self.room_slider(Slider::Gloss, i),
            RoomMsg::Holo(which, i) => self.room_slider(which, i),
            RoomMsg::Gradient(g) => {
                let mode = self.look.prefs.mode;
                self.room.colours_mut(mode).gradient = (g != room3d::Gradient::Plain).then(|| g.label().to_string());
                if g == room3d::Gradient::Plain && self.room.colour_open == Some(RoomColour::Background2) {
                    self.room.colour_open = None;
                }
                self.room_save_prefs();
            }
            RoomMsg::HoloToward(on) | RoomMsg::HoloExtension(on) => {
                if self.room.roll_mod == RollMod::Holographic {
                    if matches!(m, RoomMsg::HoloToward(_)) {
                        self.room.holo_toward = on;
                    } else {
                        self.room.holo_extension = on;
                    }
                    self.room_save_prefs();
                }
            }
            RoomMsg::MidiSpeed(i) => {
                self.room_slider(Slider::MidiSpeed, i);
                if let Some(f) = &self.room.file {
                    f.set_speed(self.room.speed());
                }
            }
            RoomMsg::MidiFixed(fixed) => self.room_midi_fixed(fixed),
            RoomMsg::Find(m) => return self.find_msg(m),
            RoomMsg::FileChoose => {
                if !self.dialogs {
                    return Task::none();
                }
                let dialog = rfd::AsyncFileDialog::new().set_title("choose a midi file for the piano").add_filter("midi", &["mid", "midi", "smf", "kar"]);
                return Task::perform(async move { dialog.pick_file().await.map(|h| h.path().to_path_buf()) }, |p| {
                    Message::Room(RoomMsg::FileChosen(p))
                });
            }
            RoomMsg::FileChosen(Some(path)) => self.room_drop(&path),
            RoomMsg::FileChosen(None) => {}
            RoomMsg::Capture(true) => self.room_capture_switch(self.room.capture.off),
            RoomMsg::Capture(false) => {}
            RoomMsg::CaptureLoad(p) => self.room_capture_load(&p),
            RoomMsg::CaptureReveal => self.room_capture_reveal(),
            RoomMsg::FilePlay => self.room_space(),
            RoomMsg::FileStop => self.room_stop_file(),
            RoomMsg::CodeEdit(a) => self.room_code_edit(a),
            RoomMsg::CodePlay => self.room_code_toggle(),
            RoomMsg::CodeBpm(t) | RoomMsg::Bpm(t) => {
                self.room_bpm(t);
                self.room_put_change();
            }
            RoomMsg::Meter(n, d) => {
                self.room_meter(n, d);
                self.room_put_change();
            }
            RoomMsg::Metronome(true) => {
                self.room_metronome(!self.room.metronome);
                self.room_put_change();
            }
            RoomMsg::Metronome(false) => {}
            RoomMsg::ClickLevel(i) => self.room_click_level(i),
            RoomMsg::NoteScale(s) => {
                self.view.popup = None;
                if self.room.roll_mod == RollMod::Holographic || self.room.roll_colours {
                    self.room.note_scale = s;
                    if s.is_some() && self.room.colour_open == Some(RoomColour::Note) {
                        self.room.colour_open = None;
                    }
                    self.room_save_prefs();
                }
            }
        }
        Task::none()
    }

    fn room_enter(&mut self) {
        self.close_session_page();
        self.view.popup = None;
        self.room.open = true;
        self.room.since = Some(Instant::now());
        // (Tests keep an output clock of their own.)
        if self.room.out_now.is_none() {
            self.room.out_base = Some(soundcraft_playback::clock::now_ns());
        }
        self.room.time = 0.0;
        // A new visit's timeline: no regions yet, no rests.
        let r = &mut self.room;
        (r.real, r.skip, r.rest, r.quiet, r.stirred) = (0.0, 0.0, None, None, false);
        (r.regions, r.live_regions, r.count_due, r.click, r.click_until) = (grid::Regions::default(), None, false, None, None);
        r.aside.clear();
        self.room_capture_list();
        self.room_presets_read();
        self.room.stepped = None;
        self.room.view = None;
        self.room.link.set_tapping(true);
        self.room.preset = (self.room.preset.0 + 1, Preset::Home);
        if self.room.sound.is_none() {
            crate::piano_samples::ensure(false);
            crate::gm_bank::ensure(false);
            let cfg = self.devices.cfg.clone();
            let rate = (!self.player.silent).then_some(self.player.device_rate);
            self.room.sound = self.room_doc_make(open_player(&cfg, rate));
        }
        self.room_connect();
        self.room.apply_snap();
        trace::say(format_args!(
            "the room entered: metronome {}, {} bpm, {}/{}; the project's player on {}",
            if self.room.metronome { "on" } else { "off" },
            self.room.code.bpm,
            self.room.meter.0,
            self.room.meter.1,
            trace::who(crate::app::scoped::Scoped::main(&self.player))
        ));
        // The metronome kept on counts from bar 1 now.
        if self.room.metronome {
            self.room.clock_t0 = 0.0;
            self.room_click();
        }
        // The project's own computer keyboard lets go (the room's takes the keys).
        self.release_computer_keys();
    }

    /// Escape or the way-back dot: every note lets go at once, the room slides away (its piano is
    /// freed when the slide ends, see [`Self::room_free`]).
    fn room_leave(&mut self) {
        // The super matrix' chords let go while they are still heard (its window closes after).
        self.super_silence();
        // A chooser of the room's panel closes (the project's would show it for another track).
        self.view.popup = None;
        self.find_close();
        self.room_stop_file();
        self.room_stop_code();
        self.room_stop_replay();
        self.room_scrub_quiet();
        self.room_click_stop();
        self.room_heard();
        self.room_capture_close();
        trace::say(format_args!("the room left"));
        let t = f64::from(self.room.time);
        self.room.roll.all_off(t);
        self.room.link.set_tapping(false);
        self.room.open = false;
        self.room.link.connect(None, None);
        self.room.typed.clear();
        if let Some(s) = &mut self.room.sound {
            s.quiet();
        }
        self.room.link.snap.clear();
    }

    /// The devices play the room's piano (the input chosen).
    fn room_connect(&self) {
        let only = match self.room.input.as_deref() {
            None => None,
            Some("") => {
                self.room.link.connect(None, None);
                return;
            }
            Some(name) => Some(self.port_named(name).unwrap_or(u8::MAX)),
        };
        self.room.link.connect(self.room.sound.as_ref(), only);
    }

    /// The app's feed's port of the device named.
    fn port_named(&self, name: &str) -> Option<u8> {
        let ports = self.audition.feed().ports();
        (0..u8::MAX).find(|i| ports.name(*i) == Some(name))
    }

    /// The room's piano is let go (after its slide away): silent, its player closed.
    pub(super) fn room_free(&mut self) {
        self.room_stop_file();
        self.room_stop_code();
        self.room_stop_replay();
        self.room_scrub_quiet();
        self.room.link.connect(None, None);
        if let Some(mut s) = self.room.sound.take() {
            s.quiet();
        }
        self.room_doc_drop();
        self.room_unload();
        self.room.link.snap.clear();
        self.room.dips = [0.0; 92];
        self.room.roll = FloatRoll::default();
        (self.room.paper, self.room.pane, self.room.pedal_was) = (Paper::default(), Pane::default(), false);
        self.room.sounding.clear();
        self.room.schedule = None;
        (self.room.timed, self.room.file_grid) = (None, grid::Regions::default());
        (self.room.view, self.room.loaded) = (None, None);
        self.room.moves = moves::Moves::default();
        self.room.link.set_moves(None);
        (self.room.regions, self.room.live_regions, self.room.click) = (grid::Regions::default(), None, None);
        self.room_save_prefs();
    }

    /// The panel's chrome (see `place`): kept once a change is done (a drag or a resize when
    /// let go).
    fn room_card_msg(&mut self, m: place::PanelMsg) {
        use crate::ui::section_tabs::Rest;
        use place::PanelMsg as P;
        let win = self.room_win();
        let at = self.room_panel_rect();
        let p = &mut self.room.panel;
        let keep = match m {
            P::Expand => {
                p.expanded = !p.expanded;
                true
            }
            P::Name => {
                p.expanded = true;
                if p.rest == Rest::Right {
                    p.switch(Rest::Left, win);
                }
                true
            }
            P::Drawer(s) => {
                p.toggle_drawer(s);
                self.view.popup = None;
                true
            }
            P::Section(to) => {
                p.switch(to, win);
                true
            }
            P::Move(i) => p.gesture(None, i, at, win),
            P::Resize(e, i) => p.gesture(Some(e), i, at, win),
        };
        if keep {
            self.room_save_prefs();
        }
    }

    fn room_save_prefs(&mut self) {
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            if prefs.piano_room.as_ref() != Some(&self.room.prefs()) {
                prefs.piano_room = Some(self.room.prefs());
                let r = store.write_prefs(&prefs);
                self.report(r);
            }
        }
    }

    /// Upkeep on every tick: the keys move toward what sounds, what was played floats on, a file
    /// played to its end goes.
    pub(super) fn room_tick(&mut self, now: Instant) {
        if self.room.sound.is_none() {
            return;
        }
        self.room_doc_tick(now);
        self.room_heard();
        self.find_pictures_take();
        self.room_rest_tick(now);
        self.room_capture_tick(now);
        self.room_found_tick();
        self.room_glide(now);
        self.room_moves(false);
        self.room_click_sync();
        self.room_making_tick();
        let r = &mut self.room;
        let t = r.clock(now);
        let dt = r.stepped.map_or(0.0, |s| now.saturating_duration_since(s).as_secs_f32()).min(0.25);
        r.stepped = Some(now);
        let held = r.sound.as_ref().map(RoomSound::held).unwrap_or_default();
        let struck = r.sound.as_ref().map(|s| s.audition.held().struck(now, Duration::from_secs(2), |_, _| true)).unwrap_or_default();
        for p in held.iter().filter(|p| !r.sounding.contains(p)) {
            let vel = struck.iter().rev().find(|s| s.0 == *p).map_or(80, |s| s.1);
            r.pane.on(*p, vel, t);
            r.paper.on(f32::from(*p));
        }
        for p in r.sounding.iter().filter(|p| !held.contains(p)) {
            r.pane.off(*p, t);
            r.paper.off(f32::from(*p));
        }
        let pedal = r.link.pedal() >= 64;
        if pedal != r.pedal_was {
            r.pane.pedal(pedal, t);
            if pedal {
                r.paper.on(room3d::mechanism::PEDAL);
            } else {
                r.paper.off(room3d::mechanism::PEDAL);
            }
            r.pedal_was = pedal;
        }
        // The roll mod's paper runs while anything sounds or a file plays; the pane's lines
        // while notes are out on it.
        let playing = r.playing_back();
        r.paper.step(t, dt, !held.is_empty() || playing);
        r.pane.step(t);
        if r.pane.scroll > 0.0 {
            // Let go, the pane's history eases back to now.
            r.pane.scroll *= (-dt / 0.25).exp();
            if r.pane.scroll < 1e-3 {
                r.pane.scroll = 0.0;
            }
        }
        r.sounding = held;
        let targets = r.targets();
        for (d, want) in r.dips.iter_mut().zip(targets) {
            let tau = if want > *d { DIP_DOWN } else { DIP_UP };
            *d = want + (*d - want) * (-dt / tau).exp();
            if (*d - want).abs() < 0.002 {
                *d = want;
            }
        }
        let w = self.room_roll_w();
        let shown = self.room.shown(w);
        let r = &mut self.room;
        roll::ease_rows(&mut r.roll.lo, &mut r.roll.hi, &shown, dt);
        if r.file.as_ref().is_some_and(FilePlay::done) {
            r.file = None;
        }
        if r.replay.as_ref().is_some_and(FilePlay::done) {
            self.room_stop_replay();
        }
    }

    /// Whether the room wants every frame: its keys moving, notes floating, a file playing.
    pub(crate) fn room_frames(&self) -> bool {
        let r = &self.room;
        if !r.open || r.sound.is_none() {
            return false;
        }
        let playing = r.playing_back();
        let roll_mod = match r.roll_mod {
            RollMod::Off => false,
            RollMod::Mechanical => r.paper.moving(r.real),
            RollMod::Holographic => r.pane.moving(playing),
        };
        r.dips != r.targets() || r.roll_moving(self.room_roll_w()) || playing || roll_mod || r.metronome
    }

    /// What the roll mod shows now (see `room3d::Marks`).
    pub(super) fn room_marks(&self) -> room3d::Marks {
        let r = &self.room;
        // A file's notes and beats on real time (its speed applied: the paper and the pane run
        // at a constant speed).
        let rate = r.speed();
        let file_t = r.file.as_ref().map(|f| f.position() / rate);
        let ahead: Vec<Ahead> = if r.file.is_some() && r.roll_mod != RollMod::Off {
            let heard = |a: &Ahead| if a.pitch < 0.0 { a.pitch } else { f32::from(r.heard(a.pitch as u8, a.on, a.off)) };
            r.ahead.iter().map(|a| Ahead { pitch: heard(a), on: a.on / rate, off: a.off / rate, sound: a.sound / rate, ..*a }).collect()
        } else {
            Vec::new()
        };
        let mode = self.look.prefs.mode;
        let marks = match r.roll_mod {
            RollMod::Off => Vec::new(),
            RollMod::Mechanical => r.paper.marks(&ahead, file_t, room3d::MAX_MARKS),
            RollMod::Holographic => Vec::new(),
        };
        let h = |i: usize| r.holo[i];
        let mut holo = room3d::Holo {
            colour: r.colour(RoomColour::Pane, mode).0,
            line: h(0),
            glow: h(1),
            alpha: h(2),
            note_glow: h(3),
            note_depth: h(4),
            note_gloss: h(5),
            behind: h(6),
            tail: h(7),
            travel: r.travel_half(),
            extension: r.holo_extension,
            notes: 0,
            lines: 0,
        };
        let marks = if r.roll_mod == RollMod::Holographic {
            let mut notes = r.pane.marks(r.real, holo.travel, holo.extension, &ahead, file_t, room3d::holo::MAX_NOTES);
            for n in &mut notes {
                let c = r.note_rgb(n.pitch, mode);
                n.colour = [c.r, c.g, c.b];
            }
            let beats: Vec<(f64, bool)> = r.timed.as_ref().filter(|_| r.file.is_some()).map_or(Vec::new(), |s| s.beats.iter().map(|b| (b.0 / rate, b.1)).collect());
            // Without a file, the metronome's beats on the room's clock (those in reach).
            let (beats, at) = if beats.is_empty() && r.metronome {
                let now = r.beat_now();
                let reach = f64::from(room3d::holo::LINE_REACH / room3d::holo::SPEED);
                let g = r.music().grid(now - reach, now + reach, 0.0, 512);
                (g.iter().map(|l| (l.t, l.bar)).collect(), Some(now))
            } else {
                (beats, file_t)
            };
            let lines = Pane::lines(at, &beats, holo.travel, holo.extension, room3d::holo::MAX_LINES);
            (holo.notes, holo.lines) = (notes.len(), lines.len());
            room3d::holo::pack(&notes, &lines)
        } else {
            marks
        };
        room3d::Marks { mode: r.roll_mod, travel: r.paper.travel, marks, holo }
    }

    fn room_pointer(&mut self, i: room3d::Input) {
        match i {
            room3d::Input::Down(k, v) => self.room_down(sound::FROM_HAND, k, v),
            room3d::Input::Up(k) => self.room_up(sound::FROM_HAND, k),
            room3d::Input::Candle(i, at) => {
                if self.room.candles_shown && let Some(c) = self.room.candle_at.get_mut(i) {
                    *c = scene::candle_kept(&room3d::camera::ROOM, scene::FloorShape::from_pad(self.room.floor), at);
                }
            }
            room3d::Input::CandleDone => self.room_save_prefs(),
            room3d::Input::Metronome(at) => self.room.metronome_at = at,
            room3d::Input::MetronomeDone => self.room_save_prefs(),
            room3d::Input::MetronomeToggle => {
                self.room_metronome(!self.room.metronome);
                self.room_put_change();
            }
            room3d::Input::CandleReset(i) => {
                if let (Some(c), Some(d)) = (self.room.candle_at.get_mut(i), scene::CANDLES_AT.get(i)) {
                    *c = *d;
                    self.room_save_prefs();
                }
            }
        }
    }

    /// A note played live (clicked or typed) on the room's piano: through the snap to scale.
    fn room_down(&mut self, from: u8, pitch: u8, velocity: u8) {
        let Some(s) = &mut self.room.sound else { return };
        if let Some(p) = self.room.link.snap.on(from, pitch) {
            s.down(p, velocity);
            self.room.link.tap(from, 0x90, p, velocity);
        }
    }

    fn room_up(&mut self, from: u8, pitch: u8) {
        let Some(s) = &mut self.room.sound else { return };
        if let Some(p) = self.room.link.snap.off(from, pitch) {
            s.up(p);
            self.room.link.tap(from, 0x80, p, 0);
        }
    }

    /// The key or a snap switch changed: the snap follows (notes held keep what they struck),
    /// kept in the prefs.
    fn room_key_changed(&mut self) {
        self.room.apply_snap();
        self.room_code_follow();
        self.room_save_prefs();
    }

    fn room_floor(&mut self, i: crate::ui::xy::XyInput) {
        use crate::ui::xy::{XyInput, dragged};
        let f = &mut self.room.floor;
        match i {
            XyInput::Begin(Some(at)) => *f = at,
            XyInput::Drag { dx, dy, fine } => *f = dragged(*f, dx, dy, fine),
            XyInput::Reset => {
                *f = scene::FLOOR_PAD;
                self.room_save_prefs();
            }
            XyInput::End => self.room_save_prefs(),
            XyInput::Begin(None) | XyInput::Context(_) => {}
        }
    }

    /// A key while the room shows: every key stops here.
    pub(super) fn room_key(&mut self, e: &keyboard::Event) -> Task<Message> {
        match e {
            keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), .. } => {
                // The corner's settings panel, open over the room, closes first.
                if self.view.popup.is_some() {
                    self.view.popup = None;
                } else if self.con_leave(super::contraption::Whose::Room) {
                    // (The contraption floating in the room is put away.)
                } else if self.room.making.is_some() {
                    self.room_making_cancel();
                } else if self.room.file.is_some() {
                    self.room_stop_file();
                } else if self.room.code.play.is_some() {
                    self.room_stop_code();
                } else {
                    self.room_leave();
                }
            }
            // The library's search (its own keys while open: see `library_view`).
            keyboard::Event::KeyPressed { key: keyboard::Key::Character(c), modifiers, repeat: false, .. }
                if modifiers.command() && c.as_str() == "u" =>
            {
                return self.find_msg(library_view::FindMsg::Open);
            }
            // (While a project is made, the loop plays on.)
            keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Space), repeat: false, .. } if self.room.making.is_none() => {
                self.room_transport();
            }
            keyboard::Event::KeyPressed { physical_key: Physical::Code(code), modifiers, repeat, .. }
                if !(modifiers.command() || modifiers.control() || modifiers.alt()) =>
            {
                self.room_typed(*code, *repeat);
            }
            keyboard::Event::KeyReleased { physical_key: Physical::Code(code), .. } => {
                self.room_let_go(*code);
            }
            _ => {}
        }
        Task::none()
    }

    fn room_typed(&mut self, code: Code, repeat: bool) {
        use crate::app::computer_keys::{KeyAct, act, pitch};
        let (root, scale) = self.room.key_now();
        let r = &mut self.room;
        match act(code) {
            None => {}
            Some(KeyAct::Note { .. } | KeyAct::Octave(_)) if repeat => {}
            Some(KeyAct::Note { octave, step }) => {
                let Some(pitch) = pitch(root, &scale, r.feel.octave + octave, step) else { return };
                if r.typed.iter().any(|t| t.0 == code) {
                    return;
                }
                r.typed.push((code, pitch));
                let v = r.feel.velocity;
                self.room_down(sound::FROM_HAND, pitch, v);
            }
            Some(a) => {
                r.feel.step(a);
                self.status = Some((r.feel.words(root), Instant::now()));
            }
        }
    }

    /// A typed key let go: its note ends (not while another key holds the same one).
    fn room_let_go(&mut self, code: Code) {
        let typed = &mut self.room.typed;
        let Some(i) = typed.iter().position(|t| t.0 == code) else { return };
        let (_, pitch) = typed.swap_remove(i);
        if !typed.iter().any(|t| t.1 == pitch) {
            self.room_up(sound::FROM_HAND, pitch);
        }
    }

    /// The window lost focus: the typed notes end.
    pub(super) fn room_release_typed(&mut self) {
        for (_, pitch) in std::mem::take(&mut self.room.typed) {
            self.room_up(sound::FROM_HAND, pitch);
        }
    }

    /// Space: a file playing pauses, a paused one plays on, one played to its end plays again.
    fn room_space(&mut self) {
        match &self.room.file {
            Some(f) => f.set_paused(!f.paused()),
            None => {
                if let Some(s) = self.room.schedule.clone() {
                    self.room_play(s);
                }
            }
        }
    }

    fn room_stop_file(&mut self) {
        if let Some(f) = self.room.file.take() {
            f.stop();
        }
    }

    /// Where a file's or the code's notes go: the room's port, through the snap as `from`.
    pub(super) fn room_out(&self, from: u8) -> Option<midi_play::Out> {
        let s = self.room.sound.as_ref()?;
        Some(midi_play::Out {
            feed: Arc::clone(s.audition.feed()),
            port: s.audition.port(),
            channel: s.channel,
            held: Arc::clone(s.audition.held()),
            link: Arc::clone(&self.room.link),
            from,
        })
    }

    fn room_play(&mut self, schedule: Schedule) {
        self.room_stop_file();
        self.room_stop_replay();
        self.room_scrub_quiet();
        let Some(out) = self.room_out(sound::FROM_FILE) else { return };
        let timed = schedule.timed(self.room_fixed_bpm());
        self.room.ahead = timed.ahead(self.room.snap_maps().1.as_ref());
        self.room.file_grid = grid::Regions::file(&timed);
        self.room.timed = Some(timed.clone());
        let f = FilePlay::start(timed, out);
        f.set_speed(self.room.speed());
        self.room.file = Some(f);
        self.room_apply_loop();
        self.room_moves_again();
    }

    /// The pane shows the file's notes up to where it is, as if heard (those sounding there
    /// still held while `open`, else let go now).
    fn room_seed(&mut self, open: bool) {
        let r = &mut self.room;
        let Some(f) = &r.file else { return };
        let rate = r.speed();
        let ahead: Vec<Ahead> = r.ahead.iter().filter(|a| a.pitch >= 0.0).map(|a| Ahead { on: a.on / rate, off: a.off / rate, sound: a.sound / rate, ..*a }).collect();
        r.pane.seed(&ahead, f.position() / rate, r.real, open);
    }

    /// The tempo as written or fixed: a file playing goes on from the same place in the music.
    fn room_midi_fixed(&mut self, fixed: bool) {
        if fixed == self.room.midi_fixed {
            return;
        }
        self.room.midi_fixed = fixed;
        self.room_save_prefs();
        self.room_retime();
    }

    /// A file's tempo as the room says now (as written, or fixed at the room's tempo).
    fn room_fixed_bpm(&self) -> Option<f64> {
        self.room.midi_fixed.then_some(f64::from(self.room.code.bpm))
    }

    /// A file loaded timed again (the tempo switched, the room's tempo changed while fixed):
    /// it goes on from the same place in the music, playing or paused as it was.
    pub(super) fn room_retime(&mut self) {
        let (Some(f), Some(old), Some(s)) = (&self.room.file, self.room.timed.clone(), self.room.schedule.clone()) else { return };
        let (at, paused) = (f.position(), f.paused());
        let to = old.map_time(at, &s.timed(self.room_fixed_bpm()));
        let band = self.room.band.filter(|_| self.room.band_file).map(|(a, b)| (old.map_time(a, &s.timed(self.room_fixed_bpm())), old.map_time(b, &s.timed(self.room_fixed_bpm()))));
        self.room_play(s);
        self.room.band = band.or(self.room.band);
        if let Some(f) = &self.room.file {
            f.set_paused(paused);
            f.seek(to);
        }
        self.room_apply_loop();
    }

    /// A file dropped on the room: a MIDI file plays on its piano (another replaces it).
    pub(super) fn room_drop(&mut self, path: &std::path::Path) {
        let read = std::fs::read(path).map_err(|e| e.to_string()).and_then(|b| Schedule::read(&b));
        match read {
            Ok(s) => {
                // Bars chosen on another file's clock go.
                if self.room.band_file {
                    self.room.band = None;
                }
                self.room.schedule = Some(s.clone());
                self.room.file_name = path.file_name().map(|n| n.to_string_lossy().to_lowercase());
                self.room.file_path = Some(path.to_path_buf());
                self.room.find.piece = None;
                self.room_play(s);
            }
            Err(e) => self.status = Some((e, Instant::now())),
        }
    }

    /// The code paused (its notes let go; it goes on from the next cycle when played again).
    fn room_stop_code(&mut self) {
        if let Some(p) = self.room.code.play.take() {
            self.room.code.cycle = p.stop();
        }
    }

    /// The code's play/pause.
    fn room_code_toggle(&mut self) {
        if self.room.code.play.is_some() {
            self.room_stop_code();
            return;
        }
        let Some(out) = self.room_out(sound::FROM_CODE) else { return };
        self.room.code.play = Some(code_play::CodePlay::start(self.room.code_setup(), self.room.code.cycle, out));
    }

    /// The pattern playing takes what the panel says from its next cycle.
    fn room_code_follow(&self) {
        if let Some(p) = &self.room.code.play {
            p.set(self.room.code_setup());
        }
    }

    /// An edit in the code's editor: checked as typed, kept in the prefs, heard from the next
    /// cycle (a text that does not read leaves the pattern as it plays).
    fn room_code_edit(&mut self, a: iced::widget::text_editor::Action) {
        let c = &mut self.room.code;
        let edit = a.is_edit();
        c.content.perform(a);
        if !edit {
            return;
        }
        c.text = c.content.text().trim_end_matches('\n').to_string();
        c.error = crate::pattern::compile(&c.text, false).err();
        self.room_code_follow();
        self.room_save_prefs();
    }

    fn room_input(&mut self, v: Option<String>) {
        self.view.popup = None;
        self.room.input = v;
        self.room_connect();
    }

    /// One of the room's own sliders: dragged, reset; kept when let go (the gloss only while
    /// the textures show).
    fn room_slider(&mut self, which: Slider, i: crate::ui::range::RangeInput) {
        use crate::ui::range::RangeInput;
        if !which.enabled(&self.room) {
            return;
        }
        let (v, d) = which.value(&mut self.room);
        match i {
            RangeInput::Drag(_, dn) => *v = (*v + dn).clamp(0.0, 1.0),
            RangeInput::Reset(_) => {
                *v = d;
                self.room_save_prefs();
            }
            RangeInput::End(_) => self.room_save_prefs(),
            RangeInput::Begin(_) | RangeInput::Context(..) => {}
        }
    }

    fn room_candles(&mut self, i: crate::ui::xy::XyInput) {
        use crate::ui::xy::{XyInput, dragged};
        let c = &mut self.room.candles;
        match i {
            XyInput::Begin(Some(at)) => *c = at,
            XyInput::Drag { dx, dy, fine } => *c = dragged(*c, dx, dy, fine),
            XyInput::Reset => *c = CANDLES,
            XyInput::End => self.room_save_prefs(),
            XyInput::Begin(None) | XyInput::Context(_) => {}
        }
    }

    fn room_colour_open(&mut self, w: RoomColour) {
        let r = &mut self.room;
        r.colour_open = if r.colour_open == Some(w) { None } else { Some(w) };
        let (now, _) = r.colour(w, self.look.prefs.mode);
        r.hue = crate::ui::color_picker::hue_of(now, r.hue);
    }

    /// The picker: live while dragged, kept when let go.
    fn room_colour_pick(&mut self, w: RoomColour, i: crate::ui::color_picker::PickerInput) {
        use crate::ui::color_picker::{PickerInput, pick_free, pick_free_hue};
        let mode = self.look.prefs.mode;
        let r = &mut self.room;
        let c = match i {
            PickerInput::Hue(h) => {
                r.hue = h;
                pick_free_hue(r.colour(w, mode).0, h)
            }
            PickerInput::Field(x, y) => pick_free(r.hue, x, y),
            PickerInput::Release => return self.room_save_prefs(),
        };
        r.set_colour(w, mode, Some(c));
    }

    /// A tg-piano of the project with its hd samples on: they load (once, off this thread).
    pub(super) fn want_piano_hd(&self) {
        if cfg!(test) || crate::piano_hd::status() != crate::piano_hd::Status::NotYet || !crate::piano_hd::available() {
            return;
        }
        let id = soundcraft_dsp::plugins::piano::HD_PARAM;
        let s = self.studio.engine.session();
        let on = s.tracks.iter().filter_map(|t| t.instrument.as_ref()).any(|i| i.plugin == soundcraft_dsp::plugins::piano::PIANO_ID && i.params.get(id).is_some_and(|v| *v >= 0.5));
        if on {
            crate::piano_hd::ensure(false);
        }
    }

    /// The project's tg-piano's hd switch (its panel): switched, one undo step; heard from the
    /// next note (each note keeps the samples it was struck with).
    pub(super) fn piano_hd_msg(&mut self, i: crate::ui::switch::SwitchInput) {
        if i != crate::ui::switch::SwitchInput::Press || !crate::piano_hd::available() {
            return;
        }
        let id = soundcraft_dsp::plugins::piano::HD_PARAM;
        let t = self.studio.synth;
        let on = self.studio.param_of(t, id).unwrap_or(0.0) >= 0.5;
        let r = self.studio.action("hd samples", |s, k| s.set_param_of(k, t, id, if on { 0.0 } else { 1.0 }));
        self.report(r);
        if !on && !cfg!(test) {
            crate::piano_hd::ensure(false);
        }
    }

    /// The room's screen: the room, the floating roll along its bottom, the panel (top right at
    /// first, see `place`), the way back at the top right (after the corner's buttons).
    pub(super) fn room_view(&self) -> Element<'_, Message> {
        let r = &self.room;
        let scene = self.room_scene();
        let (ink, accent) = roll_inks(scene.bg);
        // The first entrance: the panel, the roll and its buttons come in last (see `entrance`).
        let ui = scene.reveal[3];
        let (ink, accent) = (theme::fade(ink, ink.a * ui), theme::fade(accent, accent.a * ui));
        let room = room3d::view(scene);
        let w = self.room_roll_w();
        let view = RollView {
            notes: r.shown(w),
            head: r.head(),
            zoom: r.zoom,
            playhead: r.playhead,
            lo: r.roll.lo,
            hi: r.roll.hi,
            accent,
            ink,
            grid: self.room_grid(w),
            band: self.room_band(),
            strip: self.room_strip_on(),
            gaps: self.room_gaps(),
            colours: self.room_note_colours(),
            lane: self.room_lane(),
        };
        let roll: Element<'_, roll::RollInput> = canvas(view).width(Length::Fill).height(r.roll_h).into();
        let corner = container(crate::ui::shift::shift(self.room_roll_corner(), if ui < 0.5 { -1.0e5 } else { 0.0 }, ui < 0.5)).padding(Padding { left: 16.0, bottom: 6.0, ..Padding::ZERO }).align_bottom(r.roll_h);
        let roll = column![space().height(Length::Fill), stack![roll.map(|i| Message::Room(RoomMsg::Roll(i))), corner]].width(Length::Fill).height(Length::Fill);
        let veil = iced::Color { a: 1.0 - ui, ..self.room_ground() };
        let veil = container(space()).width(Length::Fill).height(Length::Fill).style(move |_: &iced::Theme| container::Style { background: Some(iced::Background::Color(veil)), ..container::Style::default() });
        // Not there at all until it starts to come in (its veil would hide the floor under it).
        // Its height measured: the library's field lines up with its header (see `library_view`).
        let panel_h = |s: iced::Size| Message::Room(RoomMsg::Find(library_view::FindMsg::PanelH(s.height)));
        let measured = iced::widget::sensor(opaque(self.room_panel())).on_show(panel_h).on_resize(panel_h);
        let panel = crate::ui::shift::shift(stack![measured, veil], if ui <= 0.0 { -1.0e5 } else { 0.0 }, ui < 1.0);
        // Where it stands (see `place`): opaque over the roll, which runs on under it.
        let at = self.room_panel_rect();
        let panel = iced::widget::pin(panel).x(at.x).y(at.y).width(Length::Fill).height(Length::Fill);
        // The way back: the wordmark's left handle as a dot at the top right, the corner's
        // buttons left of it (see `lead`).
        // Over it all, the library's search while open (see `library_view`): its keys first, a
        // press on the room beside it closes it.
        // In a window (not fullscreen), the band along the top drags the window, as the other
        // screens' does, over the room's orbit; the corner's buttons and the panel lie over it.
        let drag: Element<'_, Message> = if self.fullscreen {
            space().width(0).height(0).into()
        } else {
            super::view::window_drag(Length::Fill, theme::TOOLBAR_TOP + theme::TOOLBAR_H)
        };
        let all = stack![room, drag, roll, self.room_float(), panel, self.window_corner_with(false, true), self.find_view()].width(Length::Fill).height(Length::Fill);
        let outside = self.room.find.open.then(|| (Message::Room(RoomMsg::Find(library_view::FindMsg::Close)), self.find_zones()));
        crate::ui::catch::catch(all, self.find_keys(), outside).into()
    }

    /// The bottom roll's notes' colours (see [`RoomState::roll_note_colours`]).
    fn room_note_colours(&self) -> Option<Box<[iced::Color; 128]>> {
        self.room.roll_note_colours(self.look.prefs.mode)
    }

    /// The room as it is first found, everything at its default whatever the owner has set since
    /// (the welcome screen's picture of it, see `gallery::entry`): nobody plays, the flames
    /// stand at the clock's 0.
    pub(super) fn room_default_scene() -> room3d::Room<Message> {
        let bg = RoomColour::Background.default_colour();
        room3d::Room {
            dips: [0.0; 92],
            time: 0.0,
            candles: CANDLES,
            candles_shown: true,
            candle_at: scene::CANDLES_AT,
            floor: scene::FloorShape::from_pad(scene::FLOOR_PAD),
            preset: (0, Preset::Home),
            ink: RoomColour::Lines.default_colour(),
            bg,
            lines: LINES,
            textures: TEXTURES,
            hatch_piano: false,
            hatch_floor: false,
            gradient: room3d::Gradient::default(),
            bg2: theme::shade_of(bg),
            roll: room3d::Marks::default(),
            wood: WOOD,
            gloss: GLOSS,
            metronome_at: metronome::AT,
            swing: 0.0,
            reveal: [1.0; 4],
            on: |i| Message::Room(RoomMsg::Pointer(i)),
        }
    }

    /// What the room draws now.
    pub(super) fn room_scene(&self) -> room3d::Room<Message> {
        let r = &self.room;
        let mode = self.look.prefs.mode;
        room3d::Room {
            dips: r.dips,
            time: r.real,
            candles: r.candles,
            candles_shown: r.candles_shown,
            candle_at: r.candle_at,
            floor: r.floor_shape(),
            preset: r.preset,
            ink: r.colour(RoomColour::Lines, mode).0,
            bg: r.colour(RoomColour::Background, mode).0,
            lines: r.lines,
            textures: r.textures,
            hatch_piano: r.hatch_piano,
            hatch_floor: r.hatch_floor,
            gradient: r.gradient(mode),
            bg2: r.colour(RoomColour::Background2, mode).0,
            roll: self.room_marks(),
            wood: r.colour(RoomColour::Wood, mode).0,
            gloss: r.gloss,
            metronome_at: r.metronome_at,
            swing: self.room_swing(),
            reveal: self.room_layers(),
            on: |i| Message::Room(RoomMsg::Pointer(i)),
        }
    }

    /// The look's steps: `piano-room` (in it, arriving), `piano-room:keys` (close on the keys),
    /// `piano-room:near` (the closest zoom from the arrival's angle), `piano-room:candle-moved`
    /// (the left candle out front left), `piano-room:floor-small`, `piano-room:floor-large` (the
    /// floor pad's corners: a small patch, a hard edge; far out, a long fade), `piano-room:snap`
    /// (snap played notes on, a minor pentatonic),
    /// `piano-room:corner` (the security camera), `piano-room:chord` (a few keys held and notes
    /// floating), `piano-room:folded` (the panel condensed), `piano-room:candles-off` (the candles
    /// hidden), `piano-room:colours` (a deep blue background, gold lines), `piano-room:picker`
    /// (the background's picker open), `piano-room:mix-<lines>-<textures>` (the piano's two
    /// sliders in percent, e.g. `piano-room:mix-0-100`), `piano-room:gloss0` (the gloss at 0),
    /// `piano-room:wood` (another wood colour), `piano-room:hatch` (both hatchings on),
    /// `piano-room:hatch-floor` (the floor's only), `piano-room:mechanical`,
    /// `piano-room:holographic` (the roll mod), `piano-room:roll` (close on the upper panel),
    /// `piano-room:raised` (the arrival's angle from higher up), `piano-room:behind-<percent>` (the
    /// holographic pane's "behind piano"), `piano-room:note-scale` (its notes coloured by the
    /// circle of fifths), `piano-room:toward` (its notes toward the player), `piano-room:extension`
    /// (its other half), `piano-room:depth-<percent>`, `piano-room:tail-<percent>` (note depth,
    /// tail opacity), `piano-room:file` (a file paused 5 s in), `piano-room:horizontal`, `piano-room:circular` (the background's
    /// gradient), `piano-room:inst:<piano|synth|mid|noise>` (the room's instrument),
    /// `piano-room:fx:<plugin id>` (an effect added to the room's channel),
    /// `piano-room:metronome` (on, its pendulum out, bars 2–3 chosen to loop),
    /// `piano-room:captures` (two made-up captures listed, the captures' drawer open),
    /// `piano-room:open:<sound|look|both>` (the panel expanded on a section),
    /// `piano-room:open:<midi|file|code|captures>` (a source's drawer open),
    /// `piano-room:found`, `piano-room:found-loop` (free playing, its bars found; two chosen),
    /// `piano-room:make` (a tune on the metronome's bars, two chosen: "make project"),
    /// `piano-room:chords` (the same with a chord of the chord sheet over each of them),
    /// `piano-room:making` (the project on its way), `piano-room:made` (it took over: the editor).
    /// The presets' choosers: see `presets::look_room_presets`.
    pub(super) fn look_room(&mut self, what: &str) -> bool {
        if !self.room.open {
            self.room_enter();
            self.slide = None;
        }
        let p = match what {
            "piano-room" => Preset::Home,
            "piano-room:keys" => Preset::Keys,
            "piano-room:near" => Preset::Near,
            "piano-room:candle-moved" => {
                self.room.candle_at[0] = [-1.6, 1.0];
                return true;
            }
            "piano-room:floor-small" => {
                self.room.floor = (0.0, 0.04);
                return true;
            }
            "piano-room:floor-large" => {
                self.room.floor = (1.0, 1.0);
                return true;
            }
            "piano-room:snap" => {
                self.room.root = 9;
                self.room.scale = "minor pentatonic".into();
                self.room.snap_live = true;
                self.room.apply_snap();
                return true;
            }
            "piano-room:corner" => Preset::Corner,
            "piano-room:chord" => return self.look_room_chord(),
            "piano-room:folded" => {
                self.room.panel.expanded = false;
                return true;
            }
            "piano-room:candles-off" => {
                self.room.candles_shown = false;
                return true;
            }
            "piano-room:colours" => {
                let mode = self.look.prefs.mode;
                self.room.set_colour(RoomColour::Background, mode, Some(iced::Color::from_rgb8(0x0c, 0x16, 0x30)));
                self.room.set_colour(RoomColour::Lines, mode, Some(iced::Color::from_rgb8(0xe8, 0xc0, 0x60)));
                return true;
            }
            _ if what.starts_with("piano-room:mix-") => {
                let mut v = what["piano-room:mix-".len()..].split('-').filter_map(|p| p.parse::<f32>().ok());
                let (Some(l), Some(t)) = (v.next(), v.next()) else { return false };
                (self.room.lines, self.room.textures) = ((l / 100.0).clamp(0.0, 1.0), (t / 100.0).clamp(0.0, 1.0));
                return true;
            }
            _ if what.starts_with("piano-room:behind-") => {
                let Ok(v) = what["piano-room:behind-".len()..].parse::<f32>() else { return false };
                self.room.holo[6] = (v / 100.0).clamp(0.0, 1.0);
                return true;
            }
            "piano-room:horizontal" | "piano-room:circular" => {
                let mode = self.look.prefs.mode;
                self.room.colours_mut(mode).gradient = Some(what["piano-room:".len()..].to_string());
                return true;
            }
            _ if what.starts_with("piano-room:depth-") || what.starts_with("piano-room:tail-") => {
                let (i, rest) = match what.strip_prefix("piano-room:depth-") {
                    Some(r) => (4, r),
                    None => (7, what.strip_prefix("piano-room:tail-").unwrap_or_default()),
                };
                let Ok(v) = rest.parse::<f32>() else { return false };
                self.room.holo[i] = (v / 100.0).clamp(0.0, 1.0);
                return true;
            }
            "piano-room:toward" => {
                self.room.holo_toward = true;
                return true;
            }
            "piano-room:extension" => {
                self.room.holo_extension = true;
                return true;
            }
            "piano-room:file" => return self.look_room_file(),
            // The library's search (see `library_view`): notes of a known theme played into it;
            // the first tile opened.
            "piano-room:library-notes" => return self.look_library_notes(),
            "piano-room:library-open" => {
                let _ = self.find_msg(library_view::FindMsg::Pick(0));
                return true;
            }
            "piano-room:found" => return self.look_room_found(false),
            "piano-room:found-loop" => return self.look_room_found(true),
            "piano-room:metronome" => {
                self.room.metronome = true;
                self.room.time = 0.25 + 0.5 * 1.5;
                self.room.regions = grid::Regions::whole(Some(self.room.music()));
                let (a, _) = self.room.bar_of(2.5);
                let (_, b) = self.room.bar_of(4.5);
                (self.room.band, self.room.band_file) = (Some((a, b)), self.room.shows_file());
                return true;
            }
            "piano-room:chords" => return self.look_room_make("piano-room:make") && self.look_room_chords(),
            "piano-room:make" | "piano-room:making" | "piano-room:made" => return self.look_room_make(what),
            "piano-room:captures" => {
                let made = |name: &str, secs: f64, notes: usize| capture::Entry { path: std::path::PathBuf::from(format!("/look/{name}.jsonl")), name: format!("{name} · {} · {notes} notes", panel::clock(secs)), secs, notes };
                self.room.capture.list = vec![made("2026-12-18 21-04-12", 412.0, 1873), made("2026-12-17 09-30-55", 95.0, 214)];
                self.room.panel.drawer = Some(place::Source::Captures);
                return true;
            }
            // The sound: another instrument (`piano`, `synth`, `mid`, `noise`), an effect added
            // (`piano-room:fx:<plugin id>`), through the panel's own messages.
            _ if what.starts_with("piano-room:inst:") => {
                use crate::app::inst_switch::{InstMsg, Pos};
                let pos = match &what["piano-room:inst:".len()..] {
                    "piano" => Pos::Piano,
                    "synth" => Pos::Synth,
                    "mid" => {
                        crate::gm_bank::ensure(true);
                        Pos::Mid
                    }
                    "noise" => Pos::Noise,
                    _ => return false,
                };
                let Some(t) = self.room_track() else { return false };
                let _ = self.room_inner(Message::Inst(InstMsg::Pick(t.0, pos)));
                return true;
            }
            _ if what.starts_with("piano-room:fx:") => {
                let id = what["piano-room:fx:".len()..].to_string();
                let _ = self.room_inner(Message::Mix(crate::app::mixer::MixMsg::AddFx(id)));
                return true;
            }
            // The panel (see `place`): expanded on a section (`sound`, `look`, `both`; the old
            // folds' ids, `sound.tone` or `look.roll`, open their section), a source's drawer open
            // (`midi`, `file`, `code`, `captures`; or as `input.file`).
            _ if what.starts_with("piano-room:open:") => return self.look_room_open(&what["piano-room:open:".len()..]),
            // Input › code: a pattern playing at 132 bpm.
            "piano-room:code" => {
                let text = "n(\"0 2 4 <5 7>\").fast(2)";
                self.room.code = code_play::CodeState::new(text, 132.0);
                self.room_code_toggle();
                return true;
            }
            "piano-room:note-scale" => {
                self.room.note_scale = Some(crate::model::note_colour::System::Fifths);
                return true;
            }
            "piano-room:mechanical" | "piano-room:holographic" => {
                self.room.roll_mod = what.strip_prefix("piano-room:").and_then(RollMod::from_label).unwrap_or_default();
                return true;
            }
            "piano-room:roll" => Preset::Roll,
            "piano-room:raised" => Preset::Raised,
            "piano-room:hatch" => {
                (self.room.hatch_piano, self.room.hatch_floor) = (true, true);
                return true;
            }
            "piano-room:hatch-floor" => {
                self.room.hatch_floor = true;
                return true;
            }
            "piano-room:gloss0" => {
                self.room.gloss = 0.0;
                return true;
            }
            "piano-room:wood" => {
                // A lighter, browner mahogany.
                self.room.wood = Some("#7a3518".into());
                return true;
            }
            "piano-room:picker" => {
                self.room_colour_open(RoomColour::Background);
                return true;
            }
            _ if what.starts_with("piano-room:preset") => return self.look_room_presets(what),
            _ => return false,
        };
        self.room.preset = (self.room.preset.0 + 1, p);
        (self.room.time, self.room.real) = (1.37, 1.37);
        true
    }

    /// The panel opened for the look (see `look_room`).
    fn look_room_open(&mut self, what: &str) -> bool {
        use crate::ui::section_tabs::Rest;
        let p = &mut self.room.panel;
        let id = what.strip_prefix("input.").unwrap_or(what);
        if let Some(s) = place::Source::from_id(id) {
            p.drawer = Some(s);
            return true;
        }
        let rest = match what.split('.').next().unwrap_or_default() {
            "sound" => Rest::Left,
            "both" => Rest::Middle,
            "look" => Rest::Right,
            _ => return false,
        };
        p.expanded = true;
        p.rest = rest;
        true
    }

    /// A file playing, paused 5 s in: a phrase over chords at 120 bpm, its notes so far heard
    /// (on the pane as played), the rest coming.
    fn look_room_file(&mut self) -> bool {
        use midi_play::Event;
        let ft = 5.0;
        let mut notes: Vec<(u8, f64, f64, u8)> = Vec::new();
        let chords = [[48u8, 55, 64], [45, 52, 60], [41, 53, 57], [43, 50, 59]];
        for bar in 0..6 {
            let at = 0.25 + f64::from(bar) * 2.0;
            for p in chords[bar as usize % 4] {
                notes.push((p, at, at + 1.9, 70));
            }
        }
        let tune = [72u8, 74, 76, 79, 77, 76, 74, 72, 71, 72, 74, 76, 79, 81, 79, 77, 76, 74, 72, 67, 69, 71, 72, 74];
        for (k, p) in tune.iter().enumerate() {
            let at = 0.25 + k as f64 * 0.5;
            notes.push((*p, at, at + if k % 4 == 3 { 0.9 } else { 0.4 }, 96));
        }
        let mut events: Vec<Event> = notes.iter().flat_map(|&(p, on, off, v)| [Event { at: on, kind: 0x90, d1: p, d2: v }, Event { at: off, kind: 0x80, d1: p, d2: 0 }]).collect();
        events.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.kind.cmp(&b.kind)));
        let beats = (0..26).map(|b| (0.25 + f64::from(b) * 0.5, b % 4 == 0)).collect();
        let schedule = Schedule { events, beats, source: None };
        self.room_play(schedule.clone());
        self.room.schedule = Some(schedule);
        self.room.file_name = Some("a phrase over chords.mid".into());
        if let Some(f) = &self.room.file {
            f.set_paused(true);
            f.seek(ft);
        }
        let t = 20.0;
        for &(p, on, off, v) in notes.iter().filter(|n| n.1 < ft) {
            self.room.pane.on(p, v, t - (ft - on) as f32);
            if off < ft {
                self.room.pane.off(p, t - (ft - off) as f32);
            } else if let Some(d) = usize::from(p).checked_sub(usize::from(scene::LOWEST)).and_then(|i| self.room.dips.get_mut(i)) {
                *d = 1.0;
            }
        }
        (self.room.time, self.room.real) = (t, t);
        self.room.since = Instant::now().checked_sub(Duration::from_secs_f32(t));
        self.room.stepped = None;
        true
    }

    /// A phrase played a few seconds ago, and a chord held now, its keys down.
    fn look_room_chord(&mut self) -> bool {
        let t = 9.0;
        let phrase = [(55u8, 0.4, 0.9), (59, 0.9, 1.3), (62, 1.3, 1.8), (67, 1.8, 3.0), (64, 3.2, 3.6), (62, 3.6, 4.1), (60, 4.1, 5.2), (48, 0.4, 5.2)];
        let mut events: Vec<(f32, u8, bool)> = Vec::new();
        for (p, a, b) in phrase {
            self.room.roll.on(p, f64::from(t - 7.0 + a));
            self.room.roll.off(p, f64::from(t - 7.0 + b));
            self.room.pane.on(p, 70 + (p % 5) * 10, t - 7.0 + a);
            self.room.pane.off(p, t - 7.0 + b);
            events.extend([(t - 7.0 + a, p, true), (t - 7.0 + b, p, false)]);
        }
        let chord = [48u8, 55, 60, 64, 67];
        events.extend(chord.map(|p| (t - 0.8, p, true)));
        // The mechanism's paper cut as it would have been, played in time (the phrase closer,
        // so that it is still on the paper under the bar).
        for e in events.iter_mut().filter(|e| e.0 < t - 1.0) {
            e.0 = t - 1.0 - (t - 1.0 - e.0) * 0.25;
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
        let mut was = t - 7.0;
        for (at, p, on) in events {
            self.room.paper.step(at, at - was, true);
            was = at;
            if on { self.room.paper.on(f32::from(p)) } else { self.room.paper.off(f32::from(p)) }
        }
        self.room.paper.step(t, t - was, true);
        for p in chord {
            self.room.roll.on(p, f64::from(t - 0.8));
            self.room.pane.on(p, 96, t - 0.8);
            if let Some(d) = usize::from(p).checked_sub(usize::from(scene::LOWEST)).and_then(|i| self.room.dips.get_mut(i)) {
                *d = 1.0;
            }
            // Held on the room's piano too, so the keys stay down (silent: no device here).
            if let Some(s) = &mut self.room.sound {
                s.down(p, 80);
            }
        }
        self.room.sounding = chord.to_vec();
        self.room.link.set_pedal(127);
        self.room.dips[SUSTAIN_PEDAL] = 1.0;
        self.room.pedal_was = true;
        let shown: Vec<roll::Shown> = self.room.roll.bars.iter().map(|b| roll::Shown { pitch: b.pitch, start: b.start, end: b.end.unwrap_or(f64::from(t)), held: b.end.is_none() }).collect();
        roll::ease_rows(&mut self.room.roll.lo, &mut self.room.roll.hi, &shown, 10.0);
        // The room's clock runs on from there.
        (self.room.time, self.room.real) = (t, t);
        self.room.since = Instant::now().checked_sub(Duration::from_secs_f32(t));
        self.room.stepped = None;
        self.room.preset = (self.room.preset.0 + 1, Preset::Home);
        true
    }
}
