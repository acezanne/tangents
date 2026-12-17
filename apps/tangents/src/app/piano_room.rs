//! The piano room: a screen of its own beside the welcome screen (its door is the upright piano
//! left of the wordmark). It slides in from the left, the welcome screen moving off to the
//! right; escape or the squiggle at its top left slides back. No project needs to be open, and
//! an open one is left as it is.
//!
//! The room is a wireframe room in the manner of warped golf's clubhouse lobby with an upright
//! piano in its middle (see `ui::room3d`): two candles on it flicker while the room shows (a
//! [`FLAME_TICK`] of its own, only then); every frame comes only while the eye moves or the keys
//! move.

use super::{Message, Tangents};
use crate::model::project::{PianoRoomPrefs, Prefs};
use crate::ui::room3d::{self, camera::Preset};
use crate::ui::theme;
use iced::widget::{container, stack};
use iced::{Element, Length, Padding, Task, keyboard};
use std::time::{Duration, Instant};

/// The flames' tick while the room shows (about 30 frames a second).
pub const FLAME_TICK: Duration = Duration::from_millis(33);
/// The candles pad's place at first: the low corner (dim).
pub const CANDLES: (f32, f32) = (0.0, 0.0);
/// The floating roll's height at first, and its bounds.
pub const ROLL_H: f32 = 120.0;
pub const ROLL_MIN: f32 = 48.0;
pub const ROLL_MAX: f32 = 420.0;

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
}

pub struct RoomState {
    pub open: bool,
    /// The control panel unfolded (kept for the run).
    #[allow(dead_code, reason = "the control panel comes in the next stage")]
    pub panel_open: bool,
    pub candles: (f32, f32),
    pub roll_h: f32,
    /// A view for the room to go to (the look's steps), once per number.
    pub preset: (u32, Preset),
    /// The flames' clock: when the room opened, and the time shown.
    since: Option<Instant>,
    pub time: f32,
    /// 88 keys, then the three pedals: how far down each is shown (0 … 1).
    pub dips: [f32; 92],
}

impl RoomState {
    pub fn new(prefs: Option<&Prefs>) -> RoomState {
        let saved = prefs.and_then(|p| p.piano_room);
        RoomState {
            open: false,
            panel_open: true,
            candles: saved.map_or(CANDLES, |s| (s.candles.0.clamp(0.0, 1.0), s.candles.1.clamp(0.0, 1.0))),
            roll_h: saved.map_or(ROLL_H, |s| s.roll_h.clamp(ROLL_MIN, ROLL_MAX)),
            preset: (0, Preset::Home),
            since: None,
            time: 0.0,
            dips: [0.0; 92],
        }
    }

    /// What the prefs keep.
    pub fn prefs(&self) -> PianoRoomPrefs {
        PianoRoomPrefs { candles: self.candles, roll_h: self.roll_h }
    }
}

impl Tangents {
    pub(super) fn room_msg(&mut self, m: RoomMsg) -> Task<Message> {
        match m {
            RoomMsg::Enter => self.room_enter(),
            RoomMsg::Leave => self.room.open = false,
            RoomMsg::Flame(now) => {
                let since = *self.room.since.get_or_insert(now);
                self.room.time = now.saturating_duration_since(since).as_secs_f32();
            }
            RoomMsg::Pointer(i) => {
                let (k, down) = match i {
                    room3d::Input::Down(k, _) => (k, 1.0),
                    room3d::Input::Up(k) => (k, 0.0),
                };
                if let Some(d) = self.room.dips.get_mut(usize::from(k.saturating_sub(room3d::scene::LOWEST))) {
                    *d = down;
                }
            }
        }
        Task::none()
    }

    fn room_enter(&mut self) {
        self.view.popup = None;
        self.room.open = true;
        self.room.since = None;
        self.room.preset = (self.room.preset.0 + 1, Preset::Home);
    }

    /// The room's piano is let go (after its slide away).
    pub(super) fn room_free(&mut self) {
        self.room.dips = [0.0; 92];
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            if prefs.piano_room != Some(self.room.prefs()) {
                prefs.piano_room = Some(self.room.prefs());
                let r = store.write_prefs(&prefs);
                self.report(r);
            }
        }
    }

    /// Upkeep on every tick.
    pub(super) fn room_tick(&mut self, _now: Instant) {}

    /// Whether the room wants every frame (its keys moving).
    pub(crate) fn room_frames(&self) -> bool {
        false
    }

    /// A key while the room shows: every key stops here.
    pub(super) fn room_key(&mut self, e: &keyboard::Event) -> Task<Message> {
        if let keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), .. } = e {
            self.room.open = false;
        }
        Task::none()
    }

    /// A file dropped on the room.
    pub(super) fn room_drop(&mut self, _path: &std::path::Path) {}

    /// The room's screen.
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
        let home = crate::ui::squiggle::home(30.0, Message::Room(RoomMsg::Leave));
        let back = container(home).padding(Padding { top: theme::TOOLBAR_TOP + 8.0, left: 16.0, ..Padding::ZERO });
        stack![room, back].width(Length::Fill).height(Length::Fill).into()
    }

    /// The look's steps: `piano-room` (in it, arriving), `piano-room:keys` (close on the keys),
    /// `piano-room:corner` (the security camera).
    pub(super) fn look_room(&mut self, what: &str) -> bool {
        if !self.room.open {
            self.room_enter();
            self.slide = None;
        }
        let p = match what {
            "piano-room" => Preset::Home,
            "piano-room:keys" => Preset::Keys,
            "piano-room:corner" => Preset::Corner,
            _ => return false,
        };
        self.room.preset = (self.room.preset.0 + 1, p);
        self.room.time = 1.37;
        true
    }
}
