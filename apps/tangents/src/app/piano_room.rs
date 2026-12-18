//! The piano room: a screen of its own beside the welcome screen (its door is the upright piano
//! left of the wordmark). It slides in from the left, the welcome screen moving off to the
//! right; escape or the squiggle at its top left slides back. No project needs to be open, and
//! an open one is left as it is.
//!
//! The room is a wireframe room in the manner of warped golf's clubhouse lobby with an upright
//! piano in its middle (see `ui::room3d`): two candles on it flicker while the room shows (a
//! [`FLAME_TICK`] of its own, only then); every frame comes only while the eye moves, the keys
//! move or notes float in the roll.
//!
//! **Playing.** The piano is a tg-piano of the room's own ([`sound`]): its keys clicked (press,
//! release, dragged across for a glissando), the computer keyboard (the app's layout, see
//! `computer_keys`: z/x the octave, c/v the velocity) and the MIDI input chosen in the panel
//! (all, one, none) play it; the sustain pedal (controller 64) holds and its pedal goes down.
//! What is played floats along the bottom ([`roll`]). A MIDI file dropped on the room plays on
//! it ([`midi_play`]): space pauses and plays on, escape stops (and, nothing playing, leaves).
//!
//! **The panel** (bottom right, folds away; folded or not is kept for the run): tg-piano's
//! controls, its hd switch, the MIDI input, the candles' pad (across: how warm and still, up:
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
//! **The piano** is one of three models (the panel's switch, kept in the prefs): the sketch,
//! or the mahogany upright as lines or real (lit, polished; its wood colour and gloss set in
//! the panel, for that model only). Switching keeps the eye and everything else.
//!
//! **Snap to scale** (the panel's top: the room's own root and scale, C major at first, and two
//! switches, both off at first): notes played live (clicked, typed, the devices') and a file's
//! notes go to the nearest pitch of the scale, each with its own switch (see `sound::Snap`).

pub mod midi_play;
mod panel;
pub mod roll;
pub mod sound;
#[cfg(test)]
mod tests;

use super::{Message, Tangents};
use crate::model::project::{PianoRoomPrefs, Prefs, RoomColors};
use crate::model::theme::Mode;
use crate::ui::room3d::{self, camera::Preset, scene};
use crate::ui::theme;
use iced::keyboard::{self, key::Code, key::Physical};
use iced::widget::{canvas, column, container, opaque, space, stack};
use iced::{Element, Length, Padding, Task};
use midi_play::{FilePlay, Schedule};
use roll::{FloatRoll, RollInput, RollView};
use sound::{RoomLink, RoomSound};
use std::sync::Arc;
use std::time::{Duration, Instant};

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
/// The real model's wood at first (a deep wine-red mahogany) and its gloss.
pub const WOOD: iced::Color = iced::Color { r: 0x4c as f32 / 255.0, g: 0x10 as f32 / 255.0, b: 0x0d as f32 / 255.0, a: 1.0 };
pub const GLOSS: f32 = 0.85;
/// The computer keyboard's octave at first (c4: middle c) and its velocity step.
const OCTAVE: i8 = 4;
const VELOCITY_STEP: u8 = 20;
/// The keys' travel: down quickly, up a little slower (time constants, s).
const DIP_DOWN: f32 = 0.012;
const DIP_UP: f32 = 0.05;
/// The right pedal (sustain) among the dips.
const SUSTAIN_PEDAL: usize = scene::KEYS + 2;

#[derive(Debug, Clone)]
pub enum RoomMsg {
    /// The door on the welcome screen.
    Enter,
    /// Escape or the squiggle.
    Leave,
    /// The flames' tick.
    Flame(Instant),
    /// A key pressed or let go with the pointer.
    Pointer(room3d::Input),
    /// The panel folded or unfolded.
    Panel,
    /// One of tg-piano's pads.
    Pad(crate::ui::synth_pads::Which, crate::ui::xy::XyInput),
    /// The dynamic range's heads (0, 1) or autotouch (2).
    Range(usize, crate::ui::range::RangeInput),
    /// The hd switch (true: pressed; its release does nothing).
    Hd(bool),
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
    SnapFile(bool),
    /// The piano model.
    Piano(scene::Model),
    /// The real model's gloss slider.
    Gloss(crate::ui::range::RangeInput),
}

/// The room's two colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomColour {
    Background,
    Lines,
    /// The real model's wood (one for both theme modes).
    Wood,
}

impl RoomColour {
    pub const ALL: [RoomColour; 2] = [RoomColour::Background, RoomColour::Lines];

    pub fn label(self) -> &'static str {
        match self {
            RoomColour::Background => "background",
            RoomColour::Lines => "lines",
            RoomColour::Wood => "wood",
        }
    }

    /// Its default: the theme's main background, the theme's ink (white in dark, the warm black
    /// in light).
    pub fn default_colour(self) -> iced::Color {
        match self {
            RoomColour::Background => theme::background(),
            RoomColour::Lines => theme::text(),
            RoomColour::Wood => WOOD,
        }
    }

    /// Its slot among a theme mode's colours (the wood has none: it is the room's own).
    fn slot(self, c: &mut RoomColors) -> Option<&mut Option<String>> {
        match self {
            RoomColour::Background => Some(&mut c.background),
            RoomColour::Lines => Some(&mut c.lines),
            RoomColour::Wood => None,
        }
    }

    fn kept(self, c: &RoomColors) -> Option<&str> {
        match self {
            RoomColour::Background => c.background.as_deref(),
            RoomColour::Lines => c.lines.as_deref(),
            RoomColour::Wood => None,
        }
    }
}

pub struct RoomState {
    pub open: bool,
    /// The control panel unfolded (kept for the run).
    pub panel_open: bool,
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
    /// The piano shown, and the real model's wood ("#rrggbb", `None` the mahogany) and gloss.
    pub piano: scene::Model,
    pub wood: Option<String>,
    pub gloss: f32,
    /// A view for the room to go to (the look's steps), once per number.
    pub preset: (u32, Preset),
    /// The room's clock: when the room opened, and the seconds since.
    since: Option<Instant>,
    pub time: f32,
    /// When the keys and the roll last moved on.
    stepped: Option<Instant>,
    /// 88 keys, then the three pedals: how far down each is shown (0 … 1).
    pub dips: [f32; 92],
    /// The room's piano, while the room is there.
    pub sound: Option<RoomSound>,
    /// The app's devices to the piano (the app's MIDI tap holds it too).
    pub link: Arc<RoomLink>,
    /// The MIDI input chosen (see [`RoomMsg::Input`]).
    pub input: Option<String>,
    pub roll: FloatRoll,
    /// The pitches sounding at the last step (for the roll).
    sounding: Vec<u8>,
    /// The computer keyboard: octave, velocity, keys down (key, pitch).
    pub octave: i8,
    pub velocity: u8,
    typed: Vec<(Code, u8)>,
    /// A dropped file playing (or paused), and what it plays (to play again).
    pub file: Option<FilePlay>,
    schedule: Option<Schedule>,
}

impl RoomState {
    pub fn new(prefs: Option<&Prefs>, link: Arc<RoomLink>) -> RoomState {
        let saved = prefs.and_then(|p| p.piano_room.as_ref());
        // A colour that does not read as one is the default.
        let colours = |c: &RoomColors| RoomColors {
            background: c.background.clone().filter(|h| crate::model::theme::parse_hex(h).is_some()),
            lines: c.lines.clone().filter(|h| crate::model::theme::parse_hex(h).is_some()),
        };
        RoomState {
            open: false,
            panel_open: true,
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
            piano: saved.and_then(|s| s.piano.as_deref()).and_then(scene::Model::from_label).unwrap_or_default(),
            wood: saved.and_then(|s| s.wood.clone()).filter(|h| crate::model::theme::parse_hex(h).is_some()),
            gloss: saved.and_then(|s| s.gloss).filter(|g| g.is_finite()).map_or(GLOSS, |g| g.clamp(0.0, 1.0)),
            preset: (0, Preset::Home),
            since: None,
            time: 0.0,
            stepped: None,
            dips: [0.0; 92],
            sound: None,
            link,
            input: None,
            roll: FloatRoll::default(),
            sounding: Vec::new(),
            octave: OCTAVE,
            velocity: crate::app::computer_keys::VELOCITY,
            typed: Vec::new(),
            file: None,
            schedule: None,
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
            piano: (self.piano != scene::Model::Sketch).then(|| self.piano.label().to_string()),
            wood: self.wood.clone(),
            gloss: (self.gloss != GLOSS).then_some(self.gloss),
        }
    }

    /// The floor's shape from its pad.
    pub fn floor_shape(&self) -> scene::FloorShape {
        scene::FloorShape::from_pad(self.floor)
    }

    /// The snap maps now (live, file): the room's scale's where its switch is on.
    pub fn snap_maps(&self) -> (Option<[u8; 128]>, Option<[u8; 128]>) {
        let map = crate::model::harmony::snap_map(self.root, &self.scale);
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
        let kept = if which == RoomColour::Wood { self.wood.as_deref() } else { which.kept(self.colours(mode)) };
        match kept.and_then(crate::model::theme::parse_hex) {
            Some([r, g, b]) => (iced::Color::from_rgb8(r, g, b), true),
            None => (which.default_colour(), false),
        }
    }

    /// Keeps `c` as `which` colour in `mode` (equal to the default, or `None`: the default).
    pub fn set_colour(&mut self, which: RoomColour, mode: Mode, c: Option<iced::Color>) {
        let hex = crate::ui::palette::hex;
        let d = hex(which.default_colour());
        let h = c.map(hex).filter(|h| *h != d);
        match which.slot(self.colours_mut(mode)) {
            Some(slot) => *slot = h,
            None => self.wood = h,
        }
    }

    /// The room's clock at `now` (seconds since it opened).
    fn clock(&mut self, now: Instant) -> f32 {
        let since = *self.since.get_or_insert(now);
        self.time = now.saturating_duration_since(since).as_secs_f32();
        self.time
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

    /// The pitch a typed key plays (None off the keyboard).
    fn typed_pitch(&self, semitone: u8) -> Option<u8> {
        let p = i32::from(self.octave + 1) * 12 + i32::from(semitone);
        u8::try_from(p).ok().filter(|p| *p <= 127)
    }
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
            RoomMsg::Panel => self.room.panel_open = !self.room.panel_open,
            RoomMsg::Pad(which, i) => self.room_pad(which, i),
            RoomMsg::Range(head, i) => self.room_range(head, i),
            RoomMsg::Hd(true) => self.room_hd(),
            RoomMsg::Hd(false) => {}
            RoomMsg::Input(v) => self.room_input(v),
            RoomMsg::Candles(i) => self.room_candles(i),
            RoomMsg::CandlesShown(true) => {
                self.room.candles_shown = !self.room.candles_shown;
                self.room_save_prefs();
            }
            RoomMsg::CandlesShown(false) => {}
            // The wood is the real model's only.
            RoomMsg::ColourOpen(RoomColour::Wood) | RoomMsg::ColourReset(RoomColour::Wood) | RoomMsg::ColourPick(RoomColour::Wood, _)
                if self.room.piano != scene::Model::Real => {}
            RoomMsg::ColourOpen(w) => self.room_colour_open(w),
            RoomMsg::ColourPick(w, i) => self.room_colour_pick(w, i),
            RoomMsg::ColourReset(w) => {
                self.room.set_colour(w, self.look.prefs.mode, None);
                self.room_save_prefs();
            }
            RoomMsg::Roll(RollInput::Resize(dy)) => self.room.roll_h = (self.room.roll_h - dy).clamp(ROLL_MIN, ROLL_MAX),
            RoomMsg::Roll(RollInput::Done) => self.room_save_prefs(),
            RoomMsg::Floor(i) => self.room_floor(i),
            RoomMsg::Root(r) => {
                self.view.popup = None;
                self.room.root = r % 12;
                self.room_key_changed();
            }
            RoomMsg::Scale(m) => {
                self.view.popup = None;
                if crate::model::scales::is_mode(&m) {
                    self.room.scale = m;
                }
                self.room_key_changed();
            }
            RoomMsg::SnapLive(true) => {
                self.room.snap_live = !self.room.snap_live;
                self.room_key_changed();
            }
            RoomMsg::SnapFile(true) => {
                self.room.snap_file = !self.room.snap_file;
                self.room_key_changed();
            }
            RoomMsg::SnapLive(false) | RoomMsg::SnapFile(false) => {}
            RoomMsg::Piano(m) => {
                self.room.piano = m;
                if m != scene::Model::Real && self.room.colour_open == Some(RoomColour::Wood) {
                    self.room.colour_open = None;
                }
                self.room_save_prefs();
            }
            RoomMsg::Gloss(i) => self.room_gloss(i),
        }
        Task::none()
    }

    fn room_enter(&mut self) {
        self.view.popup = None;
        self.room.open = true;
        self.room.since = None;
        self.room.stepped = None;
        self.room.preset = (self.room.preset.0 + 1, Preset::Home);
        if self.room.sound.is_none() {
            crate::piano_samples::ensure(false);
            let mut s = RoomSound::new(open_player(&self.devices.cfg, (!self.player.silent).then_some(self.player.device_rate)));
            if let Some(s) = s.as_mut().filter(|_| crate::piano_hd::available()) {
                // The room plays the high-resolution samples when they are there.
                s.set_param(soundcraft_dsp::plugins::piano::HD_PARAM, 1.0);
                if !cfg!(test) {
                    crate::piano_hd::ensure(false);
                }
            }
            self.room.sound = s;
        }
        self.room_connect();
        self.room.apply_snap();
        // The project's own computer keyboard lets go (the room's takes the keys).
        self.release_computer_keys();
    }

    /// Escape or the squiggle: every note lets go at once, the room slides away (its piano is
    /// freed when the slide ends, see [`Self::room_free`]).
    fn room_leave(&mut self) {
        self.room_stop_file();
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
        self.room.link.connect(None, None);
        if let Some(mut s) = self.room.sound.take() {
            s.quiet();
        }
        self.room.link.snap.clear();
        self.room.dips = [0.0; 92];
        self.room.roll = FloatRoll::default();
        self.room.sounding.clear();
        self.room.schedule = None;
        self.room_save_prefs();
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
        let r = &mut self.room;
        let t = r.clock(now);
        let dt = r.stepped.map_or(0.0, |s| now.saturating_duration_since(s).as_secs_f32()).min(0.25);
        r.stepped = Some(now);
        let held = r.sound.as_ref().map(RoomSound::held).unwrap_or_default();
        for p in held.iter().filter(|p| !r.sounding.contains(p)) {
            r.roll.on(*p, t);
        }
        for p in r.sounding.iter().filter(|p| !held.contains(p)) {
            r.roll.off(*p, t);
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
        let w = self.view.window_w.max(1.0);
        self.room.roll.step(t, dt, w);
        if self.room.file.as_ref().is_some_and(FilePlay::done) {
            self.room.file = None;
        }
    }

    /// Whether the room wants every frame: its keys moving, notes floating, a file playing.
    pub(crate) fn room_frames(&self) -> bool {
        let r = &self.room;
        if !r.open || r.sound.is_none() {
            return false;
        }
        r.dips != r.targets() || !r.roll.is_empty() || r.file.as_ref().is_some_and(|f| !f.paused())
    }

    fn room_pointer(&mut self, i: room3d::Input) {
        match i {
            room3d::Input::Down(k, v) => self.room_down(sound::FROM_HAND, k, v),
            room3d::Input::Up(k) => self.room_up(sound::FROM_HAND, k),
            room3d::Input::Candle(i, at) => {
                if self.room.candles_shown && let Some(c) = self.room.candle_at.get_mut(i) {
                    *c = scene::candle_kept(&room3d::camera::ROOM, scene::FloorShape::from_pad(self.room.floor), scene::footprint(self.room.piano), at);
                }
            }
            room3d::Input::CandleDone => self.room_save_prefs(),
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
        }
    }

    fn room_up(&mut self, from: u8, pitch: u8) {
        let Some(s) = &mut self.room.sound else { return };
        if let Some(p) = self.room.link.snap.off(from, pitch) {
            s.up(p);
        }
    }

    /// The key or a snap switch changed: the snap follows (notes held keep what they struck),
    /// kept in the prefs.
    fn room_key_changed(&mut self) {
        self.room.apply_snap();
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
                if self.room.file.is_some() {
                    self.room_stop_file();
                } else {
                    self.room_leave();
                }
            }
            keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Space), repeat: false, .. } => self.room_space(),
            keyboard::Event::KeyPressed { physical_key: Physical::Code(code), modifiers, repeat, .. }
                if !(modifiers.command() || modifiers.control() || modifiers.alt()) =>
            {
                if !*repeat {
                    self.room_typed(*code);
                }
            }
            keyboard::Event::KeyReleased { physical_key: Physical::Code(code), .. } => {
                if let Some(i) = self.room.typed.iter().position(|t| t.0 == *code) {
                    let (_, pitch) = self.room.typed.swap_remove(i);
                    self.room_up(sound::FROM_HAND, pitch);
                }
            }
            _ => {}
        }
        Task::none()
    }

    fn room_typed(&mut self, code: Code) {
        use crate::app::computer_keys::{KeyAct, act};
        let r = &mut self.room;
        match act(code) {
            Some(KeyAct::Note(semi)) => {
                let Some(pitch) = r.typed_pitch(semi) else { return };
                if r.typed.iter().any(|t| t.0 == code) {
                    return;
                }
                r.typed.push((code, pitch));
                let v = r.velocity;
                self.room_down(sound::FROM_HAND, pitch, v);
            }
            Some(KeyAct::Octave(d)) => r.octave = (r.octave + d).clamp(-1, 8),
            Some(KeyAct::Velocity(up)) => {
                r.velocity = if up { r.velocity.saturating_add(VELOCITY_STEP).min(127) } else { r.velocity.saturating_sub(VELOCITY_STEP).max(1) };
            }
            None => {}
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

    fn room_play(&mut self, schedule: Schedule) {
        self.room_stop_file();
        let Some(s) = &self.room.sound else { return };
        let out = midi_play::Out {
            feed: Arc::clone(s.audition.feed()),
            port: s.audition.port(),
            channel: s.channel,
            held: Arc::clone(s.audition.held()),
            link: Arc::clone(&self.room.link),
        };
        self.room.file = Some(FilePlay::start(schedule, out));
    }

    /// A file dropped on the room: a MIDI file plays on its piano (another replaces it).
    pub(super) fn room_drop(&mut self, path: &std::path::Path) {
        let read = std::fs::read(path).map_err(|e| e.to_string()).and_then(|b| Schedule::read(&b));
        match read {
            Ok(s) => {
                self.room.schedule = Some(s.clone());
                self.room_play(s);
            }
            Err(e) => self.status = Some((e, Instant::now())),
        }
    }

    fn room_input(&mut self, v: Option<String>) {
        self.view.popup = None;
        self.room.input = v;
        self.room_connect();
    }

    fn room_hd(&mut self) {
        if !crate::piano_hd::available() {
            return;
        }
        let id = soundcraft_dsp::plugins::piano::HD_PARAM;
        let Some(s) = &mut self.room.sound else { return };
        let on = s.param(id).unwrap_or(0.0) >= 0.5;
        s.set_param(id, if on { 0.0 } else { 1.0 });
        if !on && !cfg!(test) {
            crate::piano_hd::ensure(false);
        }
    }

    /// The gloss slider (the real model's only): dragged, reset; kept when let go.
    fn room_gloss(&mut self, i: crate::ui::range::RangeInput) {
        use crate::ui::range::RangeInput;
        if self.room.piano != scene::Model::Real {
            return;
        }
        match i {
            RangeInput::Drag(_, dn) => self.room.gloss = (self.room.gloss + dn).clamp(0.0, 1.0),
            RangeInput::Reset(_) => {
                self.room.gloss = GLOSS;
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

    /// The room's screen: the room, the floating roll along its bottom, the panel at the bottom
    /// right, the way back at the top left.
    pub(super) fn room_view(&self) -> Element<'_, Message> {
        let r = &self.room;
        let scene = self.room_scene();
        let (ink, accent) = roll_inks(scene.bg);
        let room = room3d::view(scene);
        let roll: Element<'_, RollInput> = canvas(RollView { roll: &r.roll, now: r.time, accent, ink })
            .width(Length::Fill)
            .height(r.roll_h)
            .into();
        let roll = column![space().height(Length::Fill), roll.map(|i| Message::Room(RoomMsg::Roll(i)))].width(Length::Fill).height(Length::Fill);
        let panel = container(opaque(self.room_panel()))
            .align_right(Length::Fill)
            .align_bottom(Length::Fill)
            .padding(Padding { right: 16.0, bottom: r.roll_h + 12.0, ..Padding::ZERO });
        let home = crate::ui::squiggle::home(30.0, Message::Room(RoomMsg::Leave));
        let back = container(home).padding(Padding { top: theme::TOOLBAR_TOP + 8.0, left: 16.0, ..Padding::ZERO });
        stack![room, roll, panel, back].width(Length::Fill).height(Length::Fill).into()
    }

    /// What the room draws now.
    pub(super) fn room_scene(&self) -> room3d::Room<Message> {
        let r = &self.room;
        let mode = self.look.prefs.mode;
        room3d::Room {
            dips: r.dips,
            time: r.time,
            candles: r.candles,
            candles_shown: r.candles_shown,
            candle_at: r.candle_at,
            floor: r.floor_shape(),
            preset: r.preset,
            ink: r.colour(RoomColour::Lines, mode).0,
            bg: r.colour(RoomColour::Background, mode).0,
            model: r.piano,
            wood: r.colour(RoomColour::Wood, mode).0,
            gloss: r.gloss,
            on: |i| Message::Room(RoomMsg::Pointer(i)),
        }
    }

    /// The look's steps: `piano-room` (in it, arriving), `piano-room:keys` (close on the keys),
    /// `piano-room:near` (the closest zoom from the arrival's angle), `piano-room:candle-moved`
    /// (the left candle out front left), `piano-room:floor-small`, `piano-room:floor-large` (the
    /// floor pad's corners: a small patch, a hard edge; far out, a long fade), `piano-room:snap`
    /// (snap played notes on, a minor pentatonic),
    /// `piano-room:corner` (the security camera), `piano-room:chord` (a few keys held and notes
    /// floating), `piano-room:folded` (the panel folded), `piano-room:candles-off` (the candles
    /// hidden), `piano-room:colours` (a deep blue background, gold lines), `piano-room:picker`
    /// (the background's picker open), `piano-room:sketch`, `piano-room:lines`,
    /// `piano-room:real` (the piano model), `piano-room:gloss0` (the real model's gloss at 0),
    /// `piano-room:wood` (another wood colour).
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
                self.room.panel_open = false;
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
            "piano-room:sketch" | "piano-room:lines" | "piano-room:real" => {
                self.room.piano = what.strip_prefix("piano-room:").and_then(scene::Model::from_label).unwrap_or_default();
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
            _ => return false,
        };
        self.room.preset = (self.room.preset.0 + 1, p);
        self.room.time = 1.37;
        true
    }

    /// A phrase played a few seconds ago, and a chord held now, its keys down.
    fn look_room_chord(&mut self) -> bool {
        let t = 9.0;
        let phrase = [(55u8, 0.4, 0.9), (59, 0.9, 1.3), (62, 1.3, 1.8), (67, 1.8, 3.0), (64, 3.2, 3.6), (62, 3.6, 4.1), (60, 4.1, 5.2), (48, 0.4, 5.2)];
        for (p, a, b) in phrase {
            self.room.roll.on(p, t - 7.0 + a);
            self.room.roll.off(p, t - 7.0 + b);
        }
        let chord = [48u8, 55, 60, 64, 67];
        for p in chord {
            self.room.roll.on(p, t - 0.8);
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
        let w = self.view.window_w.max(800.0);
        for _ in 0..60 {
            self.room.roll.step(t, 0.05, w);
        }
        // The room's clock runs on from there.
        self.room.time = t;
        self.room.since = Instant::now().checked_sub(Duration::from_secs_f32(t));
        self.room.stepped = None;
        self.room.preset = (self.room.preset.0 + 1, Preset::Home);
        true
    }
}
