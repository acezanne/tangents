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
//! controls, its hd switch, the MIDI input, and the candles' pad (across: how warm and still,
//! up: how bright), kept in the prefs with the roll's height.

pub mod midi_play;
mod panel;
pub mod roll;
pub mod sound;
#[cfg(test)]
mod tests;

use super::{Message, Tangents};
use crate::model::project::{PianoRoomPrefs, Prefs};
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
/// The floating roll's height at first, and its bounds.
pub const ROLL_H: f32 = 120.0;
pub const ROLL_MIN: f32 = 48.0;
pub const ROLL_MAX: f32 = 420.0;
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
    /// The roll's top edge.
    Roll(RollInput),
}

pub struct RoomState {
    pub open: bool,
    /// The control panel unfolded (kept for the run).
    pub panel_open: bool,
    pub candles: (f32, f32),
    pub roll_h: f32,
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
        let saved = prefs.and_then(|p| p.piano_room);
        RoomState {
            open: false,
            panel_open: true,
            candles: saved.map_or(CANDLES, |s| (s.candles.0.clamp(0.0, 1.0), s.candles.1.clamp(0.0, 1.0))),
            roll_h: saved.map_or(ROLL_H, |s| s.roll_h.clamp(ROLL_MIN, ROLL_MAX)),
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
        PianoRoomPrefs { candles: self.candles, roll_h: self.roll_h }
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
            RoomMsg::Roll(RollInput::Resize(dy)) => self.room.roll_h = (self.room.roll_h - dy).clamp(ROLL_MIN, ROLL_MAX),
            RoomMsg::Roll(RollInput::Done) => self.room_save_prefs(),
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
        self.room.dips = [0.0; 92];
        self.room.roll = FloatRoll::default();
        self.room.sounding.clear();
        self.room.schedule = None;
        self.room_save_prefs();
    }

    fn room_save_prefs(&mut self) {
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            if prefs.piano_room != Some(self.room.prefs()) {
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
        let Some(s) = &mut self.room.sound else { return };
        match i {
            room3d::Input::Down(k, v) => s.down(k, v),
            room3d::Input::Up(k) => s.up(k),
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
                    if let Some(s) = &mut self.room.sound {
                        s.up(pitch);
                    }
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
                if let Some(s) = &mut r.sound {
                    s.down(pitch, v);
                }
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
        let room = room3d::view(room3d::Room {
            dips: r.dips,
            time: r.time,
            candles: r.candles,
            preset: r.preset,
            dark: theme::is_dark(),
            ink: theme::text(),
            bg: theme::background(),
            on: |i| Message::Room(RoomMsg::Pointer(i)),
        });
        let roll: Element<'_, RollInput> = canvas(RollView { roll: &r.roll, now: r.time, accent: theme::accent(), ink: theme::text() })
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

    /// The look's steps: `piano-room` (in it, arriving), `piano-room:keys` (close on the keys),
    /// `piano-room:corner` (the security camera), `piano-room:chord` (a few keys held and notes
    /// floating), `piano-room:folded` (the panel folded).
    pub(super) fn look_room(&mut self, what: &str) -> bool {
        if !self.room.open {
            self.room_enter();
            self.slide = None;
        }
        let p = match what {
            "piano-room" => Preset::Home,
            "piano-room:keys" => Preset::Keys,
            "piano-room:corner" => Preset::Corner,
            "piano-room:chord" => return self.look_room_chord(),
            "piano-room:folded" => {
                self.room.panel_open = false;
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
