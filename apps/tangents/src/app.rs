//! The tangents application, Elm style: state, [`Message`], `update`, `view`, `subscription`.
//!
//! The engine is the only copy of the document: `view` reads the notes from the studio every time,
//! every edit is an engine command, and the player is handed the session whenever the engine's
//! revision moves. `update` (and so every tick of player upkeep) runs on the main thread: iced's
//! winit shell polls the application future from the event loop's callbacks, and subscriptions only
//! produce messages that are fed back there.

use crate::shot::{self, Plan, Shot};
use crate::studio::{self, STEP_TICKS, Studio};
use crate::ui::piano_roll::{self, GridInput, PianoRoll};
use crate::ui::toolbar::Toolbar;
use crate::ui::{self, backdrop::Backdrop, theme};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{canvas, column, space, stack};
use iced::{Element, Length, Size, Subscription, Task, Theme, time, window};
use soundcraft_engine::model::TrackId;
use soundcraft_mix::INSTRUMENT_SLOT;
use soundcraft_playback::{MeterSnapshot, Player};
use std::time::{Duration, Instant};

/// Space around everything.
const MARGIN: f32 = 28.0;
/// Upkeep tick while an editor window is open (and nothing plays).
const EDITOR_TICK: Duration = Duration::from_millis(30);
/// Upkeep tick while playing, next to the per-frame one (frames stop when the window is hidden).
const PLAY_TICK: Duration = Duration::from_millis(33);
/// Upkeep tick when idle: only stores late plugin states and notices trouble.
const IDLE_TICK: Duration = Duration::from_millis(500);

#[derive(Debug, Clone)]
pub enum Message {
    TogglePlay,
    Undo,
    Redo,
    /// Switch the track's instrument to this plugin id.
    SetInstrument(String),
    /// Open the instrument's own editor window.
    OpenEditor,
    Grid(GridInput),
    Key(keyboard::Event),
    /// Player upkeep (and the screenshot modes' clock).
    Tick(Instant),
    /// The window's close button: editors go first, then the app.
    CloseRequested,
    Screenshot(window::Screenshot),
}

/// One press-drag-release on the grid: adds notes, or (when it began on a note) removes them.
/// `key` names the engine's merged undo step, so a whole drag is one undo.
struct Gesture {
    erase: bool,
    key: String,
}

pub struct Tangents {
    studio: Studio,
    player: Player,
    surge: Option<String>,
    last_rev: u64,
    status: Option<String>,
    gesture: Option<Gesture>,
    gestures: u64,
    /// Plugins whose state changed in their editor and is still to be stored (see `poll_editor`).
    pending_states: Vec<(TrackId, usize)>,
    roll: piano_roll::Caches,
    theme: Theme,
    shot: Option<Shot>,
    /// Stays true while every `update` so far ran on the thread named "main".
    on_main_thread: bool,
}

/// Opens the window and runs until it closes.
pub fn run(studio: Studio, plan: Option<Plan>) -> iced::Result {
    let studio = std::cell::Cell::new(Some(studio));
    let boot = move || Tangents::new(studio.take().unwrap_or_else(Studio::empty), plan.clone().map(Shot::new));
    iced::application(boot, Tangents::update, Tangents::view)
        .title("tangents")
        .theme(|t: &Tangents| t.theme.clone())
        .style(|_: &Tangents, t| theme::base(t))
        .subscription(Tangents::subscription)
        .window(window::Settings {
            size: Size::new(1120.0, 720.0),
            min_size: Some(Size::new(760.0, 480.0)),
            // Editors are closed before the window goes (see `Message::CloseRequested`).
            exit_on_close_request: false,
            ..window::Settings::default()
        })
        .run()
}

/// The shortcut a key press stands for. Letters are matched by their Latin key, so cmd z works on
/// non-Latin layouts too.
pub fn shortcut(event: &keyboard::Event) -> Option<Message> {
    let keyboard::Event::KeyPressed { key, physical_key, modifiers, repeat: false, .. } = event else { return None };
    match key.as_ref() {
        Key::Named(Named::Space) if !modifiers.command() => Some(Message::TogglePlay),
        _ if modifiers.command() && key.to_latin(*physical_key).map(|c| c.to_ascii_lowercase()) == Some('z') => {
            Some(if modifiers.shift() { Message::Redo } else { Message::Undo })
        }
        _ => None,
    }
}

impl Tangents {
    pub fn new(mut studio: Studio, shot: Option<Shot>) -> Tangents {
        let player = Player::new(studio.engine.session_arc());
        let surge = studio.find_surge_vst3();
        let last_rev = studio.engine.revision;
        Tangents {
            studio,
            player,
            surge,
            last_rev,
            status: None,
            gesture: None,
            gestures: 0,
            pending_states: Vec::new(),
            roll: piano_roll::Caches::default(),
            theme: theme::theme(),
            shot,
            on_main_thread: true,
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        self.on_main_thread &= std::thread::current().name() == Some("main");
        match message {
            Message::TogglePlay => self.toggle_play(),
            Message::Undo => {
                let r = self.studio.undo();
                self.report(r);
            }
            Message::Redo => {
                let r = self.studio.redo();
                self.report(r);
            }
            Message::SetInstrument(id) => self.switch_instrument(&id),
            Message::OpenEditor => {
                let r = self.open_editor();
                self.report(r);
            }
            Message::Grid(input) => self.grid(input),
            Message::Key(event) => return shortcut(&event).map_or_else(Task::none, |m| self.update(m)),
            Message::Tick(now) => return self.tick(now),
            Message::CloseRequested => {
                self.player.close_editors();
                return iced::exit();
            }
            Message::Screenshot(s) => return self.screenshot_taken(&s),
        }
        self.sync();
        Task::none()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let upkeep = if self.player.is_playing() || self.shot.is_some() {
            // Every frame for a smooth playhead, plus a timer for when frames stop coming.
            Subscription::batch([window::frames().map(Message::Tick), time::every(PLAY_TICK).map(Message::Tick)])
        } else if self.player.any_editor_open() || !self.pending_states.is_empty() {
            time::every(EDITOR_TICK).map(Message::Tick)
        } else {
            time::every(IDLE_TICK).map(Message::Tick)
        };
        Subscription::batch([upkeep, keyboard::listen().map(Message::Key), window::close_requests().map(|_| Message::CloseRequested)])
    }

    pub fn view(&self) -> Element<'_, Message> {
        let toolbar =
            Toolbar { playing: self.player.is_playing(), bpm: self.studio.bpm(), instrument: self.studio.instrument(), surge: self.surge.as_deref() };
        let roll: Element<'_, GridInput> =
            canvas(PianoRoll { notes: self.studio.notes(), steps: self.steps(), playhead: self.playhead(), caches: &self.roll })
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
        let content = column![
            toolbar.view(),
            space().height(24),
            roll.map(Message::Grid),
            space().height(14),
            ui::status_line(self.status.as_deref(), self.instrument_name())
        ]
        .padding(MARGIN);
        stack![Backdrop, content].into()
    }

    fn steps(&self) -> i64 {
        (self.studio.ticks_per_bar() / STEP_TICKS).max(1)
    }

    /// The playhead across the clip, 0..=1.
    fn playhead(&self) -> f32 {
        let Some((start, end)) = self.studio.clip_range() else { return 0.0 };
        ((self.player.position() - start) as f32 / (end - start).max(1) as f32).clamp(0.0, 1.0)
    }

    fn instrument_name(&self) -> &'static str {
        match self.studio.instrument().as_deref() {
            Some(studio::SYNTH) => "subtractive synth",
            Some(i) if Some(i) == self.surge.as_deref() => "surge xt  ·  vst3",
            Some(_) => "plugin",
            None => "no instrument",
        }
    }

    fn report(&mut self, r: Result<(), String>) {
        if let Err(e) = r {
            self.status = Some(e);
        }
    }

    /// Hands the player the engine's session whenever it changed, and lets the notes be redrawn.
    fn sync(&mut self) {
        if self.studio.engine.revision != self.last_rev {
            self.last_rev = self.studio.engine.revision;
            self.player.update_session(self.studio.engine.session_arc());
            self.roll.notes.clear();
        }
    }

    fn toggle_play(&mut self) {
        if self.player.is_playing() {
            self.player.stop();
            return;
        }
        let Some((start, end)) = self.studio.clip_range() else {
            self.status = Some("the clip is gone".into());
            return;
        };
        let pos = self.player.position();
        let from = if (start..end).contains(&pos) { pos } else { start };
        self.player.update_session(self.studio.engine.session_arc());
        self.player.play(from, None, Some(soundcraft_time::Range::new(start, end)));
    }

    /// Click toggles a cell; a drag paints (or, begun on a note, erases) across cells. A gesture
    /// is one undo step.
    fn grid(&mut self, input: GridInput) {
        match input {
            GridInput::Press(cell) => {
                if self.gesture.take().is_some() {
                    self.studio.end_gesture();
                }
                let erase = studio::note_at(&self.studio.notes(), cell.0, cell.1).is_some();
                self.gestures += 1;
                self.gesture = Some(Gesture { erase, key: format!("tangents-grid-{}", self.gestures) });
                self.paint(cell);
            }
            GridInput::Drag(cell) => self.paint(cell),
            GridInput::Release => {
                if self.gesture.take().is_some() {
                    self.studio.end_gesture();
                }
            }
        }
    }

    /// Applies the current gesture to one cell: adds a note there, or removes the one there.
    fn paint(&mut self, (pitch, step): piano_roll::Cell) {
        let Some(g) = &self.gesture else { return };
        let (erase, key) = (g.erase, g.key.clone());
        let r = match (erase, studio::note_at(&self.studio.notes(), pitch, step)) {
            (true, Some(n)) => self.studio.delete_note(n.index, &key),
            (false, None) => self.studio.add_note(pitch, step, &key),
            _ => Ok(()),
        };
        self.report(r);
    }

    fn switch_instrument(&mut self, plugin: &str) {
        if self.studio.instrument().as_deref() == Some(plugin) {
            return;
        }
        self.player.close_editor(self.studio.track, INSTRUMENT_SLOT);
        let r = self.studio.set_instrument(plugin);
        self.report(r);
        // The player makes the plugin's instance (and its editor) when it gets the session.
        self.last_rev = self.studio.engine.revision;
        self.player.update_session(self.studio.engine.session_arc());
    }

    fn open_editor(&mut self) -> Result<(), String> {
        let t = self.studio.track;
        if !self.player.has_editor(t, INSTRUMENT_SLOT) {
            return Err("this instrument has no window of its own here".into());
        }
        self.player.open_editor(t, INSTRUMENT_SLOT).map_err(|e| format!("editor: {e}"))
    }

    /// Services plugin editor windows, as SoundCraft's own UI does every frame: `idle` keeps them
    /// responsive, and a plugin's state is stored in the session once a change in its window
    /// settles (the first tick it reports none) or the window closes.
    fn poll_editor(&mut self) {
        let edits = self.player.idle();
        let reported: Vec<(TrackId, usize)> =
            edits.iter().filter(|e| e.1 == INSTRUMENT_SLOT).map(|e| (e.0, e.1)).chain(self.player.changed_states()).collect();
        for k in &reported {
            if !self.pending_states.contains(k) {
                self.pending_states.push(*k);
            }
        }
        let player = &self.player;
        let (due, rest): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.pending_states).into_iter().partition(|&(t, s)| !reported.contains(&(t, s)) || !player.editor_open(t, s));
        self.pending_states = rest;
        if !due.is_empty() {
            let states = self.player.capture_states_of(&due);
            let r = self.studio.store_plugin_states(states);
            self.report(r);
        }
    }

    /// Player upkeep, then whatever a screenshot mode has to do at this moment.
    fn tick(&mut self, now: Instant) -> Task<Message> {
        self.poll_editor();
        self.sync();
        let Some(shot) = &self.shot else { return Task::none() };
        let (setup, running, due) = (shot.surge_due(now), shot.is_surge() && shot.surge_started, shot.due(now));
        if setup {
            self.start_surge();
        }
        if running {
            let mut snap = MeterSnapshot::default();
            if self.player.take_meters(&mut snap)
                && let (Some(t), Some(shot)) = (snap.tracks.get(&self.studio.track), &mut self.shot)
            {
                shot.peak = shot.peak.max(t.peak[0]).max(t.peak[1]);
            }
        }
        if !due {
            return Task::none();
        }
        if let Some(shot) = &mut self.shot {
            shot.requested = true;
        }
        window::latest().and_then(window::screenshot).map(Message::Screenshot)
    }

    /// `--screenshot-surge`: Surge XT as the instrument, playing, its editor open.
    fn start_surge(&mut self) {
        let result = match self.surge.clone() {
            Some(surge) => {
                self.switch_instrument(&surge);
                if !self.player.is_playing() {
                    self.toggle_play();
                }
                self.open_editor()
            }
            None => Err("no Surge XT VST3 found".into()),
        };
        if let Some(shot) = &mut self.shot {
            shot.surge_started = true;
            shot.editor = Some(result);
        }
    }

    fn screenshot_taken(&mut self, s: &window::Screenshot) -> Task<Message> {
        let Some(shot) = self.shot.take() else { return Task::none() };
        if shot.is_surge() {
            let editor = match &shot.editor {
                Some(Ok(())) => "Ok".to_string(),
                Some(Err(e)) => format!("Err({e})"),
                None => "not tried".to_string(),
            };
            let open = self.player.editor_open(self.studio.track, INSTRUMENT_SLOT);
            println!(
                "tangents --screenshot-surge: open_editor {editor}, editor_open {open}, track peak {:.4}, update on main thread {}, status {:?}",
                shot.peak, self.on_main_thread, self.status
            );
        }
        match shot::save(shot.path(), s) {
            Ok(()) => println!("screenshot: {} ({}x{} px, scale {})", shot.path().display(), s.size.width, s.size.height, s.scale_factor),
            Err(e) => eprintln!("screenshot: {e}"),
        }
        self.player.close_editors();
        self.player.stop();
        iced::exit()
    }
}

#[cfg(test)]
mod tests {
    use super::{Message, Tangents, shortcut};
    use crate::studio::{STEP_TICKS, Studio};
    use crate::ui::piano_roll::GridInput;
    use iced::keyboard::{self, Key, Location, Modifiers, key};

    fn app() -> Tangents {
        Tangents::new(Studio::new().unwrap(), None)
    }

    fn has(app: &Tangents, pitch: u8, step: i64) -> bool {
        app.studio.notes().iter().any(|n| n.pitch == pitch && n.start == step * STEP_TICKS)
    }

    fn press(key: Key, code: key::Code, modifiers: Modifiers) -> Message {
        Message::Key(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: key::Physical::Code(code),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    fn z(modifiers: Modifiers) -> Message {
        press(Key::Character("z".into()), key::Code::KeyZ, modifiers)
    }

    fn click(app: &mut Tangents, cell: (u8, i64)) {
        let _ = app.update(Message::Grid(GridInput::Press(cell)));
        let _ = app.update(Message::Grid(GridInput::Release));
    }

    #[test]
    fn clicks_drags_and_undo_go_through_the_engine() {
        let mut app = app();
        let seeded = app.studio.notes().len();
        assert!(!has(&app, 40, 3));
        click(&mut app, (40, 3));
        assert!(has(&app, 40, 3), "a click on an empty cell adds a note");
        assert_eq!(app.studio.notes().len(), seeded + 1);
        click(&mut app, (40, 3));
        assert!(!has(&app, 40, 3), "a click on a note removes it");

        let _ = app.update(Message::Grid(GridInput::Press((44, 1))));
        for s in 2..=4 {
            let _ = app.update(Message::Grid(GridInput::Drag((44, s))));
        }
        let _ = app.update(Message::Grid(GridInput::Release));
        assert!((1..=4).all(|s| has(&app, 44, s)), "a drag paints every cell it crosses");
        // A drag that starts on a note erases.
        let _ = app.update(Message::Grid(GridInput::Press((44, 3))));
        let _ = app.update(Message::Grid(GridInput::Drag((44, 4))));
        let _ = app.update(Message::Grid(GridInput::Drag((45, 4))));
        let _ = app.update(Message::Grid(GridInput::Release));
        assert!(has(&app, 44, 2) && !has(&app, 44, 3) && !has(&app, 44, 4) && !has(&app, 45, 4));

        let _ = app.update(z(Modifiers::COMMAND));
        assert!((1..=4).all(|s| has(&app, 44, s)), "one undo takes the whole erasing drag back");
        let _ = app.update(z(Modifiers::COMMAND));
        assert!((1..=4).all(|s| !has(&app, 44, s)), "and the next the whole painting drag");
        let _ = app.update(z(Modifiers::COMMAND | Modifiers::SHIFT));
        assert!((1..=4).all(|s| has(&app, 44, s)), "redo brings it back");
        // The player was handed the edited session.
        assert_eq!(app.last_rev, app.studio.engine.revision);
        assert_eq!(app.status, None);
    }

    #[test]
    fn keys_map_to_shortcuts() {
        let ev = |m: Message| {
            let Message::Key(e) = m else { panic!("not a key") };
            e
        };
        assert!(matches!(shortcut(&ev(z(Modifiers::COMMAND))), Some(Message::Undo)));
        assert!(matches!(shortcut(&ev(z(Modifiers::COMMAND | Modifiers::SHIFT))), Some(Message::Redo)));
        assert!(shortcut(&ev(z(Modifiers::empty()))).is_none(), "a bare z does nothing");
        // Cyrillic layout: the logical key is "я", the physical key is Z.
        let cyr = press(Key::Character("я".into()), key::Code::KeyZ, Modifiers::COMMAND);
        assert!(matches!(shortcut(&ev(cyr)), Some(Message::Undo)));
        let space = press(Key::Named(key::Named::Space), key::Code::Space, Modifiers::empty());
        assert!(matches!(shortcut(&ev(space)), Some(Message::TogglePlay)));
    }

    #[test]
    fn space_toggles_playback() {
        let mut app = app();
        let space = press(Key::Named(key::Named::Space), key::Code::Space, Modifiers::empty());
        let _ = app.update(space.clone());
        assert!(app.player.is_playing());
        let _ = app.update(space);
        assert!(!app.player.is_playing());
    }

    /// With Surge XT installed, switching hands the player a hosted VST3 instance that has its own
    /// editor; switching back restores the built-in synth. Passes trivially where Surge XT is absent.
    #[test]
    fn switching_to_surge_hosts_a_vst3_with_an_editor() {
        let mut app = app();
        let Some(surge) = app.surge.clone() else { return };
        let _ = app.update(Message::SetInstrument(surge.clone()));
        assert_eq!(app.studio.instrument().as_deref(), Some(surge.as_str()));
        assert!(app.player.has_editor(app.studio.track, soundcraft_mix::INSTRUMENT_SLOT));
        let _ = app.update(Message::SetInstrument(crate::studio::SYNTH.into()));
        assert_eq!(app.studio.instrument().as_deref(), Some(crate::studio::SYNTH));
        assert_eq!(app.status, None);
    }

    #[test]
    fn the_editor_button_reports_a_builtin_instrument_has_no_window() {
        let mut app = app();
        let _ = app.update(Message::OpenEditor);
        assert!(app.status.is_some());
    }
}
