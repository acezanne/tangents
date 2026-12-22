//! The super matrix ("chord sheet" to the user): a window of its own (as the mod matrix's, see `matrix_window`) with every
//! chord there is, more or less (see `model::super_chords`), the scratchpad, and progression
//! rows (see `model::progressions`).
//!
//! **What it is attached to** ([`Owner`]): the project on the main screen, or the piano room
//! while it is open. The key, the scratchpad and the rows are that one's: the project's edits
//! are undo steps; the room's go into its own document (see `piano_room::doc`), never into a
//! project. When what it is attached to closes or changes, the window closes.
//!
//! **A click** on a chord chooses it as a click in the chord panel does. In the piano room it is
//! struck on the room's piano, from a source of its own (`sound::FROM_CHORDS`), so the keyboard
//! shows it and the capture lane has it as it has a played note.
//!
//! **A row plays** round and round, one at a time. While the song plays the chord field follows
//! it, through the same machinery as a part (`sections::Tangents::row_play_with`), so a
//! mixdown made meanwhile has it too. With the song stopped, and in the piano room, its chords
//! sound on their own, held for their length, sent by a thread that keeps time ([`Solo`]); the
//! song started under it takes it over. Stopping the song stops the row; so does a chord chosen
//! by hand, and closing the window.

use super::key_panel::{self, KeyMsg};
use super::look_feel::LookMsg;
use super::matrix_window;
use super::nav::Screen;
use super::piano_room::RoomMsg;
use super::piano_room::midi_play::{Event, FilePlay, Out, Schedule};
use super::piano_room::sound::{FROM_CHORDS, RoomLink};
use super::scoped::Scoped;
use super::{Message, Tangents, keys};
use crate::model::chords::Abs;
use crate::model::note_colour::System;
use crate::model::progressions::{self, Progression, Snap};
use crate::model::project::{ProjectFile, WindowPlace};
use crate::model::sections::Section;
use crate::model::{scales, super_chords};
use iced::{Point, Size, Task, window};
use std::sync::Arc;
use std::time::Instant;

pub const DEFAULT_SIZE: Size = Size::new(1080.0, 800.0);
pub const MIN_SIZE: Size = Size::new(720.0, 460.0);
/// Id of a row's name field.
pub const NAME_ID: &str = "tangents-super-name";
/// How far the pointer moves with the button down before a press is a drag.
const DRAG_FROM: f32 = 4.0;
const VELOCITY: u8 = 92;
/// Modes in view in the key's popover (as tall as the twelve roots).
pub const MODES_IN_VIEW: usize = 15;

/// What the window is attached to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owner {
    Room,
    /// A project, by its id.
    Project(String),
}

/// A chord pressed (it may be dragged).
#[derive(Clone, Debug, PartialEq)]
pub enum From {
    Cell(Abs),
    /// The scratchpad's chord in this place.
    Pad(usize),
    /// A row's block.
    Block(u64, usize),
}

/// Where a chord dropped now lands: before this place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    Pad(usize),
    Row(u64, usize),
}

/// A block's right edge held: its row and place, where it begins and its length then, points a
/// beat, the pointer's x at first, and its length now.
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub row: u64,
    pub i: usize,
    start: f64,
    was: f64,
    pub per_beat: f32,
    from: Option<f32>,
    pub beats: f64,
}

#[derive(Clone, Debug)]
pub enum SuperMsg {
    /// The button in the toolbar or the piano room: the window opened, or brought forward.
    Open,
    /// A press on the title strip: move the window.
    Drag,
    Placed(window::Id, bool),
    /// The key's popover, and what is in it (the toolbar's own columns).
    Key(KeyMsg),
    /// The chords outside the scale dimmed, or drawn like the others.
    Dim,
    /// The cells filled with their notes' colours, or dark.
    Bright,
    /// The note colours' list opened or closed; closed; a system chosen (the look's own setting).
    Schemes,
    SchemesClose,
    Scheme(System),
    Press(From),
    Click(From),
    Hover(From),
    HoverOut(From),
    /// The pointer anywhere in the window.
    Move(Point),
    Over(Option<Over>),
    Release,
    /// A chord to the scratchpad's end.
    Add(Abs),
    /// A scratchpad chord or a block taken away.
    Remove(From),
    /// A block's right edge pressed, with the points a beat takes.
    Edge(u64, usize, f32),
    AddRow,
    DeleteRow(u64),
    Rename(u64),
    Name(String),
    NameDone,
    Play(u64),
    /// A row made a new part.
    ToPart(u64),
}

/// A cell of the grid: its chord, its name in the key, how much of it is in the scale.
#[derive(Clone, Debug)]
pub struct Cell {
    pub chord: Abs,
    pub name: Option<String>,
    pub share: f32,
}

/// Chords sounding on their own (see the module notes).
pub struct Solo {
    /// The row (none: one chord, struck once).
    pub row: Option<u64>,
    play: FilePlay,
    /// The chords and their lengths, their pitches, the tempo (quarters a minute): remade when
    /// any changes.
    pub chords: Vec<(Abs, f64)>,
    voiced: Vec<(Vec<u8>, f64)>,
    bpm: f64,
    /// Beats into the row at which it began.
    from: f64,
}

impl Solo {
    /// Where it is, beats into the row.
    pub fn beat(&self) -> f64 {
        let total: f64 = self.voiced.iter().map(|v| v.1).sum();
        (self.from + self.play.position() * self.bpm / 60.0).rem_euclid(total.max(1e-9))
    }

    /// The chord sounding.
    pub fn chord(&self) -> Option<&Abs> {
        let b = self.beat();
        let mut at = 0.0;
        self.chords.iter().find(|c| {
            at += c.1;
            b < at
        }).map(|c| &c.0)
    }
}

#[derive(Default)]
pub struct SuperUi {
    pub window: Option<window::Id>,
    pub place: Option<WindowPlace>,
    place_changed: bool,
    /// The chords outside the scale are not dimmed (kept in the prefs).
    pub dim_off: bool,
    /// The cells filled with their notes' colours (kept in the prefs too).
    pub bright: bool,
    pub schemes_open: bool,
    pub owner: Option<Owner>,
    /// The key the grid is made for, and the grid: a row per quality, a cell per root.
    pub key: Option<(u8, String)>,
    pub cells: Vec<Vec<Cell>>,
    pub key_open: bool,
    pub list_top: usize,
    list_frac: f32,
    pub press: Option<From>,
    pub dragging: bool,
    from: Option<Point>,
    pub at: Option<Point>,
    pub over: Option<Over>,
    pub hover: Option<From>,
    pub edge: Option<Edge>,
    mods: iced::keyboard::Modifiers,
    pub renaming: Option<(u64, String)>,
    pub solo: Option<Solo>,
}

impl SuperUi {
    /// As the app's settings keep it.
    pub fn new(p: &crate::model::project::Prefs) -> SuperUi {
        SuperUi { place: p.super_window, dim_off: p.super_dim_off, bright: p.super_bright, ..SuperUi::default() }
    }

    /// The window's size (its last known).
    pub fn size(&self) -> Size {
        self.place.map_or(DEFAULT_SIZE, |p| Size::new(p.w, p.h))
    }
}

fn window_settings(place: Option<WindowPlace>) -> window::Settings {
    let size = place.map_or(DEFAULT_SIZE, |p| Size::new(p.w.max(MIN_SIZE.width), p.h.max(MIN_SIZE.height)));
    window::Settings { size, min_size: Some(MIN_SIZE), ..matrix_window::matrix_window(place) }
}

/// `chords` (pitches, beats) held one after the other at `bpm` from `from` beats into them, then
/// all of them once more from the start; and the span of that second time round (seconds), to
/// loop.
pub fn schedule(chords: &[(Vec<u8>, f64)], from: f64, bpm: f64) -> (Schedule, (f64, f64)) {
    let secs = 60.0 / bpm.max(1.0);
    let total: f64 = chords.iter().map(|c| c.1).sum();
    let mut events = Vec::new();
    // Each time round: where its beat 0 is.
    for zero in [-from, total - from] {
        let mut at = zero;
        for (pitches, beats) in chords {
            let (on, off) = (at.max(0.0), at + beats);
            at = off;
            if off <= 1e-9 {
                continue;
            }
            // (The notes off come first where the next chord begins.)
            events.extend(pitches.iter().map(|p| Event { at: on * secs, kind: 0x90, d1: *p, d2: VELOCITY }));
            events.extend(pitches.iter().map(|p| Event { at: off * secs, kind: 0x80, d1: *p, d2: 0 }));
        }
    }
    let span = ((total - from) * secs, (2.0 * total - from) * secs);
    (Schedule { events, beats: Vec::new(), source: None }, span)
}

impl Tangents {
    // ---- what it is attached to ------------------------------------------------------------

    /// What the window would be attached to now (none: the welcome screen).
    fn super_owner(&self) -> Option<Owner> {
        match self.screen() {
            Screen::Room => Scoped::alt(&self.projects).map(|_| Owner::Room),
            Screen::Main => Some(Owner::Project(Scoped::main(&self.projects).meta.id.clone())),
            _ => None,
        }
    }

    pub(super) fn super_in_room(&self) -> bool {
        self.super_ui.owner == Some(Owner::Room)
    }

    /// The document of what the window is attached to.
    pub(super) fn super_meta(&self) -> &ProjectFile {
        match Scoped::alt(&self.projects).filter(|_| self.super_in_room()) {
            Some(p) => &p.meta,
            None => &Scoped::main(&self.projects).meta,
        }
    }

    pub(super) fn super_key(&self) -> (u8, String) {
        if self.super_in_room() { (self.room.root, self.room.scale.clone()) } else { self.studio.key() }
    }

    /// Quarters a minute, and a beat's and a bar's length in quarters.
    pub(super) fn super_time(&self) -> (f64, f64, f64) {
        if self.super_in_room() {
            let (num, den) = self.room.meter;
            let beat = 4.0 / f64::from(den.max(1));
            return (f64::from(self.room.code.bpm) * beat, beat, beat * f64::from(num.max(1)));
        }
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        (self.studio.bpm(), self.studio.ticks_per_beat() as f64 / tpq, self.studio.ticks_per_bar() as f64 / tpq)
    }

    /// The scratchpad and the rows changed by `f`: one undo step `label` in a project; in the
    /// room, its document (kept with it).
    fn super_edit(&mut self, label: &str, f: impl FnOnce(&mut Vec<Abs>, &mut Vec<Progression>)) {
        let meta = self.super_meta();
        let (mut pad, mut rows) = (meta.scratchpad.clone(), meta.progressions.clone());
        f(&mut pad, &mut rows);
        if pad == meta.scratchpad && rows == meta.progressions {
            return;
        }
        if self.super_in_room() {
            if let Some(p) = Scoped::alt_mut(&mut self.projects) {
                p.set_scratchpad(pad);
                p.set_progressions(rows);
                self.room.doc_changed = Some(Instant::now());
            }
            return;
        }
        let key = self.studio.gesture(label);
        self.projects.set_scratchpad(pad);
        self.projects.set_progressions(rows);
        let mark = self.new_mark();
        let r = self.mark_settings(&key, mark);
        self.studio.end_gesture();
        self.report(r);
    }

    /// The rows as shown: without any, an empty first one (made when a chord is dropped in it).
    pub(super) fn super_rows(&self) -> Vec<Progression> {
        let rows = &self.super_meta().progressions;
        if rows.is_empty() { vec![progressions::new_row(&[])] } else { rows.clone() }
    }

    fn super_row(&self, id: u64) -> Option<&Progression> {
        self.super_meta().progressions.iter().find(|r| r.id == id)
    }

    /// The chord `s` holds.
    pub(super) fn super_chord(&self, s: &From) -> Option<Abs> {
        match s {
            From::Cell(a) => Some(a.clone()),
            From::Pad(i) => self.super_meta().scratchpad.get(*i).cloned(),
            From::Block(id, i) => self.super_row(*id)?.blocks.get(*i).map(|b| b.chord.clone()),
        }
    }

    /// The chord sounding, lit wherever it is.
    pub(super) fn super_lit(&self) -> Option<Abs> {
        match &self.super_ui.solo {
            Some(s) => s.chord().cloned(),
            None if self.super_in_room() => None,
            None => self.chosen_abs(),
        }
    }

    /// The row playing, and where in it (beats).
    pub(super) fn super_playing(&self) -> Option<(u64, f64)> {
        if let Some(s) = &self.super_ui.solo {
            return s.row.map(|r| (r, s.beat()));
        }
        let (id, beat) = self.sections.play.as_ref().filter(|p| !p.preview).and_then(|p| p.row_now())?;
        Some((id, beat.rem_euclid(self.super_row(id)?.beats().max(1e-9))))
    }

    /// Whether row `id` plays or is about to.
    pub(super) fn super_row_on(&self, id: u64) -> bool {
        self.super_ui.solo.as_ref().is_some_and(|s| s.row == Some(id)) || self.row_driving() == Some(id)
    }

    /// Project row `id` as a section of the song's (see `sections::ROW_PART`).
    pub(super) fn row_section(&self, id: u64) -> Option<Section> {
        let r = Scoped::main(&self.projects).meta.progressions.iter().find(|r| r.id == id && !r.blocks.is_empty())?;
        let (root, mode) = self.studio.key();
        Some(Section { id: super::sections::ROW_PART, name: r.name.clone(), beats: r.beats(), steps: r.steps(root, &mode) })
    }

    // ---- the window ------------------------------------------------------------------------

    /// The window's id, while it is open.
    pub(crate) fn super_window(&self) -> Option<window::Id> {
        self.super_ui.window
    }

    fn open_super(&mut self) -> Task<Message> {
        if let Some(id) = self.super_ui.window {
            return window::gain_focus(id);
        }
        let Some(owner) = self.super_owner() else { return Task::none() };
        let (id, open) = window::open(window_settings(self.super_ui.place));
        self.super_ui.window = Some(id);
        self.super_ui.owner = Some(owner);
        self.super_grid();
        // (On no screen now: see `matrix_window::Tangents::open_matrix`.)
        open.then(|id| window::monitor_size(id).map(move |m| Message::Super(SuperMsg::Placed(id, m.is_some()))))
    }

    fn super_placed(&mut self, id: window::Id, on_screen: bool) -> Task<Message> {
        let remembered = self.super_ui.place.is_some_and(|p| p.at.is_some());
        if on_screen || self.super_ui.window != Some(id) || !remembered {
            return Task::none();
        }
        if let Some(p) = self.super_ui.place.as_mut() {
            p.at = None;
        }
        self.super_ui.place_changed = true;
        self.super_ui.window = None;
        window::close::<Message>(id).chain(self.open_super())
    }

    /// The window closed: what plays from it stops, its place is kept.
    fn close_super(&mut self) -> Task<Message> {
        self.super_silence();
        self.keep_super_place();
        let u = std::mem::take(&mut self.super_ui);
        (self.super_ui.place, self.super_ui.dim_off, self.super_ui.bright) = (u.place, u.dim_off, u.bright);
        u.window.map_or_else(Task::none, window::close)
    }

    /// The window's place into the prefs, if it changed.
    pub(super) fn keep_super_place(&mut self) {
        if !std::mem::take(&mut self.super_ui.place_changed) {
            return;
        }
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.super_window = self.super_ui.place;
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    /// The chords outside the scale dimmed or not.
    fn super_dim(&mut self) {
        self.super_ui.dim_off = !self.super_ui.dim_off;
        self.keep_super_look();
    }

    fn super_bright(&mut self) {
        self.super_ui.bright = !self.super_ui.bright;
        self.keep_super_look();
    }

    /// The two switches into the prefs.
    fn keep_super_look(&mut self) {
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.super_dim_off = self.super_ui.dim_off;
            prefs.super_bright = self.super_ui.bright;
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    /// The window's own events.
    pub(super) fn super_window_msg(&mut self, m: Message) -> Task<Message> {
        use super::chord_panel::PanelMsg;
        use super::chords::ChordMsg;
        match m {
            Message::Key(e) => self.super_keys(&e),
            Message::CloseRequested => self.close_super(),
            Message::Moved(p) => {
                let place = self.super_ui.place.get_or_insert(WindowPlace { at: None, w: DEFAULT_SIZE.width, h: DEFAULT_SIZE.height });
                place.at = Some((p.x, p.y));
                self.super_ui.place_changed = true;
                Task::none()
            }
            Message::Resized(s) => {
                let place = self.super_ui.place.get_or_insert(WindowPlace { at: None, w: s.width, h: s.height });
                (place.w, place.h) = (s.width, s.height);
                self.super_ui.place_changed = true;
                Task::none()
            }
            // The left button up, wherever it is.
            Message::Chords(ChordMsg::Panel(PanelMsg::Release)) => self.super_msg(SuperMsg::Release),
            Message::Scrolled => self.update(Message::Scrolled),
            // Escape the name field took: the name as it was.
            Message::Project(super::project_panel::PanelMsg::Escape) => {
                self.super_ui.renaming = None;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Keys: the transport and undo as in the main window (the piano room's own keys in the
    /// room), escape lets go of a drag, the name typed or the key's popover.
    fn super_keys(&mut self, e: &iced::keyboard::Event) -> Task<Message> {
        if let iced::keyboard::Event::ModifiersChanged(m) = e {
            self.super_ui.mods = *m;
            self.super_resize();
        }
        match keys::shortcut(e) {
            Some(Message::Escape) => {
                let u = &mut self.super_ui;
                if u.press.take().is_some() | u.edge.take().is_some() {
                    (u.dragging, u.from, u.over) = (false, None, None);
                } else if u.renaming.take().is_none() {
                    (u.key_open, u.schemes_open) = (false, false);
                }
                Task::none()
            }
            // The key's popover open: up and down its scale, with shift its root (as the toolbar's).
            Some(Message::Nudge(n)) if self.super_ui.key_open && n.steps == 0 && n.beats == 0 && n.semitones != 0 => {
                let by = if n.semitones > 0 { -1 } else { 1 };
                self.super_msg(SuperMsg::Key(if n.semitones.abs() >= 12 { KeyMsg::StepRoot(by) } else { KeyMsg::StepMode(by) }))
            }
            _ if self.super_in_room() => self.room_key(e),
            Some(m @ (Message::TogglePlay | Message::ToStart | Message::ToggleLoop | Message::Undo | Message::Redo)) => self.update(m),
            _ => Task::none(),
        }
    }

    // ---- messages --------------------------------------------------------------------------

    pub(super) fn super_msg(&mut self, m: SuperMsg) -> Task<Message> {
        match m {
            SuperMsg::Open => return self.open_super(),
            SuperMsg::Drag => return self.super_ui.window.map_or_else(Task::none, window::drag),
            SuperMsg::Placed(id, on) => return self.super_placed(id, on),
            SuperMsg::Key(k) => return self.super_key_msg(k),
            SuperMsg::Dim => self.super_dim(),
            SuperMsg::Bright => self.super_bright(),
            SuperMsg::Schemes => {
                let u = &mut self.super_ui;
                (u.schemes_open, u.key_open) = (!u.schemes_open, false);
            }
            SuperMsg::SchemesClose => self.super_ui.schemes_open = false,
            SuperMsg::Scheme(s) => {
                self.super_ui.schemes_open = false;
                return self.update(Message::Look(LookMsg::System(s)));
            }
            SuperMsg::Press(s) => {
                let u = &mut self.super_ui;
                (u.press, u.dragging, u.from) = (Some(s), false, None);
            }
            SuperMsg::Click(s) => {
                if self.super_ui.dragging || self.super_ui.press.as_ref() != Some(&s) {
                    return Task::none();
                }
                self.super_ui.press = None;
                if let Some(a) = self.super_chord(&s) {
                    if self.super_ui.mods.alt() && matches!(s, From::Cell(_)) {
                        self.super_add(a, None);
                    } else {
                        self.super_choose(a);
                    }
                }
            }
            SuperMsg::Hover(s) => self.super_ui.hover = Some(s),
            SuperMsg::HoverOut(s) => {
                if self.super_ui.hover.as_ref() == Some(&s) {
                    self.super_ui.hover = None;
                }
            }
            SuperMsg::Move(at) => self.super_move(at),
            SuperMsg::Over(o) => self.super_ui.over = o,
            SuperMsg::Release => self.super_release(),
            SuperMsg::Add(a) => self.super_add(a, None),
            SuperMsg::Remove(s) => {
                self.super_ui.press = None;
                self.super_ui.hover = None;
                match s {
                    From::Cell(_) => {}
                    From::Pad(i) => self.super_edit("scratchpad remove", |pad, _| {
                        if i < pad.len() {
                            pad.remove(i);
                        }
                    }),
                    From::Block(id, i) => self.super_edit_row("progression remove", id, |r| {
                        if i < r.blocks.len() {
                            r.blocks.remove(i);
                        }
                    }),
                }
            }
            SuperMsg::Edge(row, i, per_beat) => {
                let held = self.super_row(row).and_then(|r| r.blocks.get(i).map(|b| (r.start(i), b.beats)));
                self.super_ui.press = None;
                self.super_ui.edge = held.map(|(start, was)| Edge { row, i, start, was, per_beat, from: None, beats: was });
            }
            SuperMsg::AddRow => self.super_edit("progression row", |_, rows| {
                if rows.is_empty() {
                    rows.push(progressions::new_row(&[]));
                }
                rows.push(progressions::new_row(rows));
            }),
            SuperMsg::DeleteRow(id) => self.super_edit("delete progression row", |_, rows| rows.retain(|r| r.id != id)),
            SuperMsg::Rename(id) => {
                if let Some(r) = self.super_row(id) {
                    self.super_ui.renaming = Some((id, r.name.clone()));
                    return keys::select_all_in(keys::SUPER_ROOT, NAME_ID);
                }
            }
            SuperMsg::Name(n) => {
                if let Some(r) = &mut self.super_ui.renaming {
                    r.1 = n.chars().take(progressions::NAME_CHARS).collect();
                }
            }
            SuperMsg::NameDone => {
                if let Some((id, name)) = self.super_ui.renaming.take()
                    && !name.trim().is_empty()
                {
                    self.super_edit_row("rename progression row", id, |r| r.name = name.trim().to_string());
                }
            }
            SuperMsg::Play(id) => self.super_play(id),
            SuperMsg::ToPart(id) => {
                if let Some(s) = self.row_section(id).filter(|_| !self.super_in_room()) {
                    let (_, name) = self.new_part(s.beats, s.steps);
                    self.status = Some((format!("{} is part {name}", s.name), Instant::now()));
                }
            }
        }
        Task::none()
    }

    /// The key's popover: the toolbar's columns, set on what the window is attached to.
    fn super_key_msg(&mut self, k: KeyMsg) -> Task<Message> {
        let names = scales::mode_names();
        let (root, mode) = self.super_key();
        let set = |room: bool, m: Message, r: RoomMsg| if room { Message::Room(r) } else { m };
        let room = self.super_in_room();
        match k {
            KeyMsg::Toggle => {
                self.super_ui.key_open = !self.super_ui.key_open;
                self.super_ui.schemes_open = false;
                let sel = names.iter().position(|m| *m == mode).unwrap_or(0);
                self.super_ui.list_top = key_panel::keep_in_view(sel.saturating_sub(MODES_IN_VIEW / 2), sel, MODES_IN_VIEW, names.len());
            }
            KeyMsg::Close => self.super_ui.key_open = false,
            KeyMsg::Root(r) if r % 12 != root => return self.update(set(room, Message::SetRoot(r % 12), RoomMsg::Root(r % 12))),
            KeyMsg::Mode(i) => {
                if let Some(m) = names.get(i).filter(|m| **m != mode) {
                    return self.update(set(room, Message::SetMode((*m).into()), RoomMsg::Scale((*m).into())));
                }
            }
            KeyMsg::StepRoot(by) => return self.super_key_msg(KeyMsg::Root(key_panel::step_root(root, by))),
            KeyMsg::StepMode(by) => {
                let to = key_panel::step_mode(&names, &mode, by);
                let sel = names.iter().position(|m| *m == to).unwrap_or(0);
                self.super_ui.list_top = key_panel::keep_in_view(self.super_ui.list_top, sel, MODES_IN_VIEW, names.len());
                return self.super_key_msg(KeyMsg::Mode(sel));
            }
            KeyMsg::Scroll(rows) => {
                let f = self.super_ui.list_frac + rows;
                self.super_ui.list_frac = f.fract();
                let most = names.len().saturating_sub(MODES_IN_VIEW) as i64;
                self.super_ui.list_top = (self.super_ui.list_top as i64 + f.trunc() as i64).clamp(0, most) as usize;
            }
            _ => {}
        }
        Task::none()
    }

    fn super_move(&mut self, at: Point) {
        let u = &mut self.super_ui;
        u.at = Some(at);
        if u.press.is_some() && !u.dragging {
            let from = *u.from.get_or_insert(at);
            u.dragging = (at.x - from.x).hypot(at.y - from.y) >= DRAG_FROM;
        }
        self.super_resize();
    }

    /// The edge held follows the pointer: to the row's beats, shift its bar lines, alt anywhere.
    fn super_resize(&mut self) {
        let (_, beat, bar) = self.super_time();
        let u = &mut self.super_ui;
        let (Some(e), Some(at)) = (&mut u.edge, u.at) else { return };
        let from = *e.from.get_or_insert(at.x);
        if (at.x - from).abs() < 1.0 {
            e.beats = e.was;
            return;
        }
        let snap = if u.mods.alt() { Snap::Free } else if u.mods.shift() { Snap::Bar } else { Snap::Beat };
        let to = e.start + e.was + f64::from((at.x - from) / e.per_beat.max(0.1));
        e.beats = progressions::resized(e.start, to, beat, bar, snap);
    }

    /// The button up: an edge held sets its block's length; a chord dragged drops where it is.
    fn super_release(&mut self) {
        if let Some(e) = self.super_ui.edge.take() {
            self.super_edit_row("chord length", e.row, |r| {
                if let Some(b) = r.blocks.get_mut(e.i) {
                    b.beats = e.beats;
                }
            });
            return;
        }
        let u = &mut self.super_ui;
        let src = u.press.take().filter(|_| u.dragging);
        (u.dragging, u.from) = (false, None);
        let (Some(src), Some(over)) = (src, u.over.take()) else { return };
        let Some(a) = self.super_chord(&src) else { return };
        let (_, _, bar) = self.super_time();
        match (src, over) {
            (From::Pad(i), Over::Pad(to)) => self.super_edit("scratchpad order", |pad, _| {
                let c = pad.remove(i);
                pad.insert(if to > i { to - 1 } else { to }.min(pad.len()), c);
            }),
            (_, Over::Pad(to)) => self.super_add(a, Some(to)),
            (From::Block(id, i), Over::Row(to_id, to)) if id == to_id => self.super_edit_row("progression order", id, |r| r.shift(i, to)),
            // From another row: it moves over, its length kept.
            (From::Block(id, i), Over::Row(to_id, to)) => self.super_edit("progression order", |_, rows| {
                let Some(b) = rows.iter_mut().find(|r| r.id == id).filter(|r| i < r.blocks.len()).map(|r| r.blocks.remove(i)) else { return };
                if let Some(r) = rows.iter_mut().find(|r| r.id == to_id) {
                    r.insert(to, b.chord, b.beats);
                }
            }),
            (_, Over::Row(id, to)) => self.super_edit_row("progression chord", id, |r| r.insert(to, a, bar)),
        }
    }

    /// Row `id` changed by `f` (the first row, shown before there is one, is made by it).
    fn super_edit_row(&mut self, label: &str, id: u64, f: impl FnOnce(&mut Progression)) {
        self.super_edit(label, |_, rows| {
            if rows.is_empty() {
                rows.push(progressions::new_row(&[]));
            }
            if let Some(r) = rows.iter_mut().find(|r| r.id == id) {
                f(r);
            }
        });
    }

    /// A chord into the scratchpad before place `at` (none: its end), once.
    fn super_add(&mut self, a: Abs, at: Option<usize>) {
        self.super_ui.press = None;
        if !self.super_in_room() {
            // (One there already pulses in the chord panel.)
            self.scratch_add(a, at);
            return;
        }
        self.super_edit("scratchpad add", |pad, _| {
            if !pad.iter().any(|c| c.same(&a)) {
                pad.insert(at.unwrap_or(pad.len()).min(pad.len()), a);
            }
        });
    }

    // ---- sound -----------------------------------------------------------------------------

    /// A chord clicked.
    fn super_choose(&mut self, a: Abs) {
        self.super_ui.solo = None;
        if self.super_in_room() {
            let (bpm, ..) = self.super_time();
            // About a beat, as a preview is.
            let secs = (60.0 / bpm.max(1.0)).clamp(0.25, 1.2);
            self.super_solo(None, vec![(a, secs * bpm / 60.0)], 0.0);
        } else {
            self.chord_click(super::chords::ChordMsg::Abs(a), true);
        }
    }

    /// Row `id` plays, or stops if it does.
    fn super_play(&mut self, id: u64) {
        if self.super_row_on(id) {
            self.super_silence();
            return;
        }
        let Some(r) = self.super_row(id).filter(|r| !r.blocks.is_empty()) else { return };
        let chords: Vec<(Abs, f64)> = r.blocks.iter().map(|b| (b.chord.clone(), b.beats)).collect();
        self.super_ui.solo = None;
        if !self.super_in_room() {
            self.chord_preview_stop();
            if self.sec_playing() {
                if let Some(s) = self.row_section(id) {
                    self.row_play_with(id, &s, false);
                }
                return;
            }
            // (Nothing driven is left waiting for the song.)
            self.row_play_stop();
        }
        self.super_solo(Some(id), chords, 0.0);
    }

    /// What plays from the window stops.
    pub(super) fn super_silence(&mut self) {
        self.super_ui.solo = None;
        self.row_play_stop();
    }

    /// The chords' pitches, as the chord panel's preview voices them.
    fn super_voiced(&self, chords: &[(Abs, f64)]) -> Vec<(Vec<u8>, f64)> {
        let f = &self.super_meta().chords;
        chords.iter().map(|(a, b)| (super::chord_panel::preview_pitches(a, f.voicing, f.inversion), *b)).collect()
    }

    /// `chords` sound on their own from `from` beats into them: round and round as row `row`, or
    /// once.
    fn super_solo(&mut self, row: Option<u64>, chords: Vec<(Abs, f64)>, from: f64) {
        self.super_ui.solo = None;
        let out = if self.super_in_room() { self.room_out(FROM_CHORDS) } else { self.super_out() };
        let Some(out) = out else { return };
        let (bpm, ..) = self.super_time();
        let voiced = self.super_voiced(&chords);
        let (mut s, span) = schedule(&voiced, from, bpm);
        if row.is_none() {
            s.events.retain(|e| e.at < span.0 || (e.kind == 0x80 && e.at <= span.0));
        }
        let play = FilePlay::start(s, out);
        play.set_loop(row.map(|_| span));
        self.super_ui.solo = Some(Solo { row, play, chords, voiced, bpm, from });
    }

    /// The way to the active instrument (none: no instrument, or a take would record it).
    fn super_out(&mut self) -> Option<Out> {
        if self.preview_recorded() {
            return None;
        }
        let track = self.preview_track()?;
        Some(Out {
            feed: Arc::clone(self.audition.feed()),
            port: self.audition.port(),
            channel: self.studio.audition_channel(track),
            held: Arc::clone(self.audition.held()),
            link: Arc::new(RoomLink::default()),
            from: FROM_CHORDS,
        })
    }

    /// Whether chords sound on their own (frames wanted: the place in the row moves).
    pub(super) fn super_live(&self) -> bool {
        self.super_ui.solo.is_some()
    }

    // ---- after every message ---------------------------------------------------------------

    /// The grid for the key as it is.
    fn super_grid(&mut self) {
        let key = self.super_key();
        if self.super_ui.key.as_ref() == Some(&key) {
            return;
        }
        let lit = scales::pitch_classes(key.0, &key.1);
        let cell = |root: u8, k: &super_chords::Quality| {
            let chord = super_chords::chord(root, k, &lit);
            Cell { name: chord.name().map(|_| chord.name_in(key.0, &key.1)), share: super_chords::share(&chord, &lit), chord }
        };
        let columns = super_chords::columns(key.0);
        self.super_ui.cells = super_chords::QUALITIES.iter().map(|k| columns.iter().map(|r| cell(*r, k)).collect()).collect();
        self.super_ui.key = Some(key);
    }

    /// The window follows what it is attached to (closed when that is gone); what plays follows
    /// the row, the key, the tempo and the transport.
    pub(super) fn super_follow(&mut self) -> Task<Message> {
        if self.super_ui.window.is_none() {
            return Task::none();
        }
        if self.super_owner() != self.super_ui.owner {
            return self.close_super();
        }
        self.super_grid();
        self.super_follow_driven();
        self.super_follow_solo();
        Task::none()
    }

    fn super_follow_driven(&mut self) {
        let Some(id) = self.row_driving() else { return };
        match self.row_section(id).filter(|_| self.sec_playing()) {
            Some(s) => self.row_play_changed(id, &s),
            None => self.row_play_stop(),
        }
    }

    fn super_follow_solo(&mut self) {
        let Some(solo) = &self.super_ui.solo else { return };
        if solo.play.done() {
            self.super_ui.solo = None;
            return;
        }
        let Some(id) = solo.row else { return };
        let room = self.super_in_room();
        if !room && self.sec_playing() {
            // The song started: it takes the row over, from the bar it starts in.
            self.super_ui.solo = None;
            if let Some(s) = self.row_section(id) {
                self.row_play_with(id, &s, true);
            }
            return;
        }
        let chords: Vec<(Abs, f64)> = self.super_row(id).map(|r| r.blocks.iter().map(|b| (b.chord.clone(), b.beats)).collect()).unwrap_or_default();
        if chords.is_empty() || (!room && self.preview_recorded()) {
            self.super_ui.solo = None;
            return;
        }
        let (bpm, ..) = self.super_time();
        if self.super_voiced(&chords) != solo.voiced || (bpm - solo.bpm).abs() > 1e-9 {
            // On from the same place in it.
            let total: f64 = chords.iter().map(|c| c.1).sum();
            let at = solo.beat() % total.max(1e-9);
            self.super_solo(Some(id), chords, at);
        }
    }
}

// ---- look steps --------------------------------------------------------------------------------

impl Tangents {
    /// `super:<part>…`: the window open (in the piano room, the room's), with `demo` (four
    /// scratchpad chords and two progression rows), `key` (the key's popover open),
    /// `dim` (the dimming switched), `schemes` (the note colours' list open),
    /// `hover=<quality>` (the pointer on that chord of the third column), `drag` (a chord over
    /// the first row's third place).
    pub(super) fn look_super(&mut self, spec: &str) -> bool {
        if self.super_ui.window.is_none() {
            let _ = self.super_msg(SuperMsg::Open);
        }
        for p in spec.split(':').filter(|p| !p.is_empty()) {
            let cell = |q: usize, c: usize| self.super_ui.cells.get(q).and_then(|r| r.get(c)).map(|c| c.chord.clone());
            match p {
                "demo" => {
                    let pick = |list: &[(usize, usize)]| list.iter().filter_map(|(q, c)| cell(*q, *c)).collect::<Vec<_>>();
                    // I, vi, V7 of V, iv; then I vi IV V and i VI7 iv.
                    let pad = pick(&[(0, 0), (1, 3), (9, 2), (1, 11)]);
                    let rows = [pick(&[(0, 0), (1, 3), (0, 11), (9, 1)]), pick(&[(11, 0), (0, 8), (1, 11)])];
                    self.super_edit("look", |p, r| {
                        *p = pad;
                        for (chords, beats) in rows.into_iter().zip([[4.0, 4.0, 2.0, 6.0], [8.0, 4.0, 4.0, 4.0]]) {
                            let mut row = progressions::new_row(r);
                            for (c, b) in chords.into_iter().zip(beats) {
                                row.insert(usize::MAX, c, b);
                            }
                            r.push(row);
                        }
                    });
                }
                "key" => {
                    let _ = self.super_msg(SuperMsg::Key(KeyMsg::Toggle));
                }
                "dim" => self.super_dim(),
                "bright" => self.super_bright(),
                "schemes" => {
                    let _ = self.super_msg(SuperMsg::Schemes);
                }
                "drag" => {
                    let Some(a) = cell(10, 1) else { return false };
                    let u = &mut self.super_ui;
                    (u.press, u.dragging, u.at, u.over) = (Some(From::Cell(a)), true, Some(Point::new(430.0, 640.0)), Some(Over::Row(1, 2)));
                }
                _ => {
                    let Some(q) = p.strip_prefix("hover=").and_then(|l| super_chords::QUALITIES.iter().position(|k| k.label == l)) else { return false };
                    self.super_ui.hover = cell(q, 2).map(From::Cell);
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
