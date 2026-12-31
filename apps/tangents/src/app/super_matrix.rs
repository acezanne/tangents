//! The super matrix ("chord sheet" to the user): a window of its own (as the mod matrix's, see `matrix_window`) with every
//! chord there is, more or less (see `model::super_chords`), the scratchpad, and progression
//! rows (see `model::progressions`), and structures of them (see `super_structures`).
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
//! **A row plays** (a structure too: a [`Line`]) round and round, one at a time. While the song plays the chord field follows
//! it, through the same machinery as a part (`sections::Tangents::row_play_with`), so a
//! mixdown made meanwhile has it too. With the song stopped, and in the piano room, its chords
//! sound on their own, held for their length, sent by a thread that keeps time ([`Solo`]); the
//! song started under it takes it over. Stopping the song stops the row (a structure, like a
//! part, stays chosen and begins again with the song); so does a chord chosen by hand, and
//! closing the window.
//!
//! **The options and the side panel.** The title's inversion, voicing, held notes and play on
//! hover are the chord panel's own controls on the same settings; in the piano room they set its
//! document's (see [`Tangents::super_room_chords`]). The side panel (see `super_panel`) has the
//! key, the chord last shown, the transition and the display options
//! ([`super_chords::SheetLook`]), these kept in the prefs. A right click on one of the
//! automatable controls opens its move menu over this window (see `movement::MoveUi::sheet`).

use super::bind::BoundEvent;
use super::chords::ChordMsg;
use super::key_panel::{self, KeyMsg, KeyPlay};
use super::super_played::Played;
use super::super_structures::StructureMsg;
use super::look_feel::LookMsg;
use super::matrix_window;
use super::nav::Screen;
use super::piano_room::midi_play::{Event, FilePlay, Out, Schedule};
use super::piano_room::sound::{FROM_CHORDS, RoomLink};
use super::scoped::Scoped;
use super::{Message, Tangents, keys};
use crate::model::chords::{Abs, Scale};
use crate::model::note_colour::System;
use crate::model::progressions::{self, Progression, Snap};
use crate::model::project::{ProjectFile, WindowPlace};
use crate::model::sections::{Section, Sounding, Turns};
use crate::model::structures::{self, Line, PartRef, Structure};
use crate::model::super_chords::{InkMode, Knob, NameWeight, SheetLook};
use crate::model::{scales, spelling, super_chords};
use crate::ui::color_picker::{self, PickerInput};
use crate::ui::key_panel::Part;
use crate::ui::palette;
use iced::{Point, Size, Task, window};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Wide enough for the title's options, and for the grid beside the side panel.
pub const DEFAULT_SIZE: Size = Size::new(1280.0, 860.0);
pub const MIN_SIZE: Size = Size::new(1150.0, 600.0);
/// Id of a row's name field.
pub const NAME_ID: &str = "tangents-super-name";
/// How far the pointer moves with the button down before a press is a drag.
const DRAG_FROM: f32 = 4.0;
const VELOCITY: u8 = 92;
/// The scale preview's notes: each this long, the last (the octave) longer.
const SCALE_NOTE: Duration = Duration::from_millis(300);
const SCALE_LAST: f64 = 2.5;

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
    /// A song part's (see `panel_parts`).
    Step(u64, usize),
    /// The played row's in this place (see `super_played`).
    Played(usize),
    /// A structure's item (no chord).
    Item(u64, usize),
}

/// Where a chord dropped now lands: before this place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    Pad(usize),
    Row(u64, usize),
    /// A song part.
    Part(u64, usize),
    /// A structure's, for an item of one.
    Item(u64, usize),
}

/// A block's right edge held: its row (or song part) and place, where it begins and its length then, points a
/// beat, the pointer's x at first, and its length now.
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub part: PartRef,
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
    /// The side panel opened or closed (`Toggle`), and the key's control in it (the key panel's
    /// own).
    Key(KeyMsg),
    /// The chords outside the scale dimmed, or drawn like the others.
    Dim,
    /// The cells filled with their notes' colours, or dark.
    Bright,
    /// The note colours' list opened or closed; closed; a system chosen (the look's own setting).
    Schemes,
    SchemesClose,
    Scheme(System),
    /// The display options: a slider moved, let go, put back; the columns' order (chromatic)
    /// and first root (c, else the key's);
    /// the names' ink's kind, the fixed one's picker opened or closed, a colour picked.
    Knob(Knob, f32),
    KnobDone,
    /// "Advanced" unfolded or folded.
    Advanced,
    KnobReset(Knob),
    Chromatic(bool),
    Absolute(bool),
    InkMode(InkMode),
    /// "Midi in" switched.
    MidiIn,
    /// The weight of the chords' names (`true`), or of their roots'; none: as the labels.
    Weight(bool, Option<NameWeight>),
    InkOpen,
    Ink(PickerInput),
    /// A right click on an automatable control here: its move menu, over this window.
    Context(Box<BoundEvent>),
    /// A chord option set in the piano room: its document's.
    RoomChords(ChordMsg),
    /// Something with no place here.
    Nothing,
    Press(From),
    Click(From),
    Hover(From),
    HoverOut(From),
    /// The pointer anywhere in the window.
    Move(Point),
    Over(Option<Over>),
    Release,
    /// The played row moved by this many chips (back: over 0).
    Back(f32),
    /// A chord to the scratchpad's end.
    Add(Abs),
    /// A scratchpad chord or a block taken away.
    Remove(From),
    /// A block's right edge pressed, with the points a beat takes.
    Edge(u64, usize, f32),
    /// The same of a song part's block.
    StepEdge(u64, usize, f32),
    /// From the chord panel (see `panel_parts`): there a chord clicked is picked, not chosen.
    InPanel(Box<SuperMsg>),
    AddRow,
    DeleteRow(u64),
    Rename(u64),
    RenamePart(u64),
    Name(String),
    NameDone,
    Play(u64),
    /// A row made a new part.
    ToPart(u64),
    /// In the piano room: the loop's chords made a part; a part played, deleted.
    LoopPart,
    PlayPart(u64),
    DeletePart(u64),
    /// No chord (see [`Tangents::super_off`]).
    Off,
    Structure(StructureMsg),
}

/// A cell of the grid: its chord, its name in the key, how much of it is in the scale.
#[derive(Clone, Debug)]
pub struct Cell {
    pub chord: Abs,
    pub name: Option<String>,
    pub share: f32,
}

/// A chord, or a rest, and its length in beats.
pub type Held = (Option<Abs>, f64);

/// Chords sounding on their own (see the module notes).
pub struct Solo {
    /// The row or structure (none: one chord, struck once).
    pub row: Option<Line>,
    play: FilePlay,
    /// The chords (none: a rest) and their lengths, their pitches, the tempo (quarters a minute): remade when
    /// any changes.
    pub chords: Vec<Held>,
    voiced: Vec<(Vec<u8>, f64)>,
    bpm: f64,
    /// Beats into the row at which it began.
    from: f64,
    /// It is a scale played up, not chords.
    scale: bool,
}

impl Solo {
    /// Where it is, beats into the row.
    pub fn beat(&self) -> f64 {
        let total: f64 = self.voiced.iter().map(|v| v.1).sum();
        (self.from + self.play.position() * self.bpm / 60.0).rem_euclid(total.max(1e-9))
    }

    /// The note of a scale sounding (its place in it).
    fn note(&self) -> Option<usize> {
        self.scale.then(|| (self.beat() as usize).min(self.voiced.len().saturating_sub(1)))
    }

    /// The chord sounding.
    pub fn chord(&self) -> Option<&Abs> {
        let b = self.beat();
        let mut at = 0.0;
        self.chords.iter().find(|c| {
            at += c.1;
            b < at
        }).and_then(|c| c.0.as_ref())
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
    /// The display options under "advanced" are unfolded.
    pub advanced: bool,
    /// The display options (kept in the prefs), the names' ink's picker open, its hue.
    pub look: SheetLook,
    pub ink_open: bool,
    pub ink_hue: f32,
    pub owner: Option<Owner>,
    /// The key the grid is made for, and the grid: a row per quality, a cell per root.
    pub key: Option<(u8, String)>,
    pub cells: Vec<Vec<Cell>>,
    /// The chord last hovered, chosen or played (what the info shows), the one last lit.
    pub last: Option<Abs>,
    lit: Option<Abs>,
    /// Since when the pointer rests on a chord ("play on hover" waits, then sounds it).
    dwell: Option<Instant>,
    pub list_top: usize,
    list_frac: f32,
    pub press: Option<From>,
    pub dragging: bool,
    from: Option<Point>,
    pub at: Option<Point>,
    pub over: Option<Over>,
    /// What is held was pressed in the chord panel, not in the window.
    pub in_panel: bool,
    pub hover: Option<From>,
    pub edge: Option<Edge>,
    pub(super) mods: iced::keyboard::Modifiers,
    pub renaming: Option<(Line, String)>,
    /// The structure whose list of parts to add is open.
    pub adding: Option<u64>,
    pub solo: Option<Solo>,
    /// The chords played, the project's (this one) and the piano room's.
    pub played: [Played; 2],
    played_in: Option<Owner>,
}

impl SuperUi {
    /// As the app's settings keep it.
    pub fn new(p: &crate::model::project::Prefs) -> SuperUi {
        SuperUi { place: p.super_window, dim_off: p.super_dim_off, bright: p.super_bright, look: p.super_look.clone().checked(), ..SuperUi::default() }
    }

    /// The window's size (its last known; never under its least, which it opens at).
    pub fn size(&self) -> Size {
        self.place.map_or(DEFAULT_SIZE, |p| Size::new(p.w.max(MIN_SIZE.width), p.h.max(MIN_SIZE.height)))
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

/// [`schedule`]'s first time through alone.
fn once(chords: &[(Vec<u8>, f64)], from: f64, bpm: f64) -> Schedule {
    let (mut s, span) = schedule(chords, from, bpm);
    s.events.retain(|e| e.at < span.0 || (e.kind == 0x80 && e.at <= span.0));
    s
}

/// What is assembled in the window.
#[derive(Clone, PartialEq)]
pub(super) struct Assembled {
    pub pad: Vec<Abs>,
    /// The song parts (edited in the chord panel; the piano room has none).
    pub parts: Vec<Section>,
    pub rows: Vec<Progression>,
    pub structures: Vec<Structure>,
}

impl Assembled {
    fn set(self, p: &mut super::Projects) {
        p.set_scratchpad(self.pad);
        p.set_sections(self.parts);
        p.set_progressions(self.rows);
        p.set_structures(self.structures);
    }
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
        if self.super_in_room() { self.room.sheet_key() } else { self.studio.key() }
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

    /// The scratchpad and the rows changed by `f`: see [`Self::super_change`].
    fn super_edit(&mut self, label: &str, f: impl FnOnce(&mut Vec<Abs>, &mut Vec<Progression>)) {
        self.super_change(label, |s| f(&mut s.pad, &mut s.rows));
    }

    /// What is assembled here changed by `f`: one undo step `label` in a project; in the room,
    /// its document (kept with it).
    pub(super) fn super_change(&mut self, label: &str, f: impl FnOnce(&mut Assembled)) {
        let meta = self.super_meta();
        let was = Assembled { pad: meta.scratchpad.clone(), parts: meta.sections.clone(), rows: meta.progressions.clone(), structures: meta.structures.clone() };
        let mut to = was.clone();
        f(&mut to);
        if to == was {
            return;
        }
        if self.super_in_room() {
            if let Some(p) = Scoped::alt_mut(&mut self.projects) {
                to.set(p);
                self.room.doc_changed = Some(Instant::now());
            }
            return;
        }
        let key = self.studio.gesture(label);
        to.set(&mut self.projects);
        let mark = self.new_mark();
        let r = self.mark_settings(&key, mark);
        self.studio.end_gesture();
        self.report(r);
    }

    /// The scale an edge held keeps (it was pressed at).
    pub(super) fn super_edge_scale(&self) -> Option<f32> {
        self.super_ui.edge.as_ref().map(|e| e.per_beat)
    }

    /// The rows as shown: without any, an empty first one (made when a chord is dropped in it).
    pub(super) fn super_rows(&self) -> Vec<Progression> {
        let rows = &self.super_meta().progressions;
        if rows.is_empty() { vec![progressions::new_row(&[])] } else { rows.clone() }
    }

    pub(super) fn super_row(&self, id: u64) -> Option<&Progression> {
        self.super_meta().progressions.iter().find(|r| r.id == id)
    }

    /// The chord `s` holds.
    pub(super) fn super_chord(&self, s: &From) -> Option<Abs> {
        match s {
            From::Cell(a) => Some(a.clone()),
            From::Pad(i) => self.super_meta().scratchpad.get(*i).cloned(),
            From::Played(i) => self.super_played().chords.get(*i).cloned(),
            From::Block(id, i) => self.super_row(*id)?.blocks.get(*i).map(|b| b.chord.clone()),
            From::Step(id, i) => self.part_as_row(*id)?.blocks.get(*i).map(|b| b.chord.clone()).filter(|a| !a.is_rest()),
            From::Item(..) => None,
        }
    }

    /// The chord sounding, lit wherever it is.
    pub(super) fn super_lit(&self) -> Option<Abs> {
        match &self.super_ui.solo {
            Some(s) => s.chord().cloned(),
            None if self.room_looped() => {
                // (By hand what is chosen, whether it is in yet or not.)
                let s = self.room.line_on().and_then(|_| self.room.sounding());
                let voicing = self.super_meta().chords.voicing;
                match s {
                    Some(s) => s.pick.as_ref().and_then(|p| p.absolute(s.root, &s.mode, voicing)),
                    None => self.room.moves.hand.shown().pick.as_ref().and_then(|p| p.abs.clone()),
                }
            }
            None if self.super_in_room() => None,
            None => self.chosen_abs(),
        }
    }

    /// The notes held that light the grid (none: the switch is off): the devices' and, on what
    /// the window is attached to, the computer keyboard's and the clicked keys. (Every one of them
    /// ticks the app, which draws the window.) What the app itself strikes on that same port, a
    /// chord from here or the panel, is not held by anyone: the port is left out while it sounds.
    pub(super) fn midi_held(&self) -> Vec<u8> {
        if !self.super_ui.look.midi_in {
            return Vec::new();
        }
        let own = self.super_ui.solo.is_some() || self.chords.panel.sound.is_some();
        // (The room's devices come in on its own port.)
        if let Some(s) = self.room.sound.as_ref().filter(|_| self.super_in_room() && !own) {
            return s.held();
        }
        let app = self.audition.port();
        let channel = self.preview_track().filter(|_| !own && !self.super_in_room()).map(|t| self.studio.audition_channel(t).saturating_sub(1));
        self.audition.held().pitches(|port, ch| port != app || channel == Some(ch))
    }

    /// The row or structure playing, and where in it (beats).
    pub(super) fn super_playing(&self) -> Option<(Line, f64)> {
        if let Some(s) = &self.super_ui.solo {
            return s.row.map(|r| (r, s.beat()));
        }
        if self.super_in_room() {
            return self.room.line_beat();
        }
        let (line, beat) = self.sections.play.as_ref().filter(|p| !p.preview).and_then(|p| p.row_now())?;
        let beats = match line {
            Line::Row(id) => self.super_row(id)?.beats(),
            Line::Part(id) => self.part_beats(PartRef::Part(id)),
            Line::Structure(id) => self.super_structure(id)?.beats(|p| self.part_beats(p)),
        };
        Some((line, beat.rem_euclid(beats.max(1e-9))))
    }

    /// Whether `line` plays or is about to.
    pub(super) fn super_line_on(&self, line: Line) -> bool {
        let driving = if self.super_in_room() { self.room.line_on() } else { self.row_driving() };
        self.super_ui.solo.as_ref().is_some_and(|s| s.row == Some(line)) || driving == Some(line)
    }

    /// `line` as a section of the song's (see `sections::ROW_PART`; none: it is gone, or has
    /// nothing to play).
    pub(super) fn line_section(&self, line: Line) -> Option<Section> {
        let (name, (steps, beats)) = match line {
            Line::Part(id) => return self.super_meta().sections.iter().find(|s| s.id == id).cloned(),
            Line::Row(id) => (self.super_row(id)?.name.clone(), self.part_steps(PartRef::Row(id)).map(|p| (p.1, p.0))?),
            Line::Structure(id) => {
                let s = self.super_structure(id)?;
                (s.name.clone(), s.steps(|p| self.part_steps(p)))
            }
        };
        (beats > 0.0).then_some(Section { id: super::sections::ROW_PART, name, beats, steps })
    }

    /// The song parts `line` plays one after the other (a structure's; see `sections::Run::turns`).
    pub(super) fn line_turns(&self, line: Line) -> Turns {
        let Line::Structure(id) = line else { return Turns::new() };
        self.super_structure(id).map(|s| s.song_parts(|p| self.part_beats(p))).unwrap_or_default()
    }

    /// `line` as chords held one after the other.
    pub(super) fn line_chords(&self, line: Line) -> Vec<Held> {
        let voicing = self.super_meta().chords.voicing;
        let Some(s) = self.line_section(line) else { return Vec::new() };
        let chord = |s: &Sounding| s.pick.as_ref().and_then(|p| p.absolute(s.root, &s.mode, voicing));
        s.segments().into_iter().map(|(from, to, sound)| (chord(sound), to - from)).collect()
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
        // (Another project's row of chords played begins empty.)
        if owner != Owner::Room && self.super_ui.played_in.as_ref() != Some(&owner) {
            self.super_ui.played[0] = Played::default();
            self.super_ui.played_in = Some(owner.clone());
        }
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
        // (A move menu over it goes with it; a take's helper goes on over the main window.)
        if std::mem::take(&mut self.movement.sheet) {
            self.movement.menu = None;
        }
        let u = std::mem::take(&mut self.super_ui);
        self.super_ui = SuperUi { place: u.place, dim_off: u.dim_off, bright: u.bright, look: u.look, played: u.played, played_in: u.played_in, ..SuperUi::default() };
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

    /// The display options into the prefs.
    fn keep_super_look(&mut self) {
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.super_dim_off = self.super_ui.dim_off;
            prefs.super_bright = self.super_ui.bright;
            prefs.super_look = self.super_ui.look.clone();
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    /// The window's own events.
    pub(super) fn super_window_msg(&mut self, m: Message) -> Task<Message> {
        use super::chord_panel::PanelMsg;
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
    /// room), escape lets go of a drag, the name typed, or closes
    /// a move menu or a list.
    fn super_keys(&mut self, e: &iced::keyboard::Event) -> Task<Message> {
        if let iced::keyboard::Event::ModifiersChanged(m) = e {
            self.super_ui.mods = *m;
            self.super_resize();
        }
        if let Some(up) = keys::type_size_key(e) {
            self.type_msg(super::look_type::TypeMsg::Size(up));
            return Task::none();
        }
        match keys::shortcut(e) {
            Some(Message::Escape) if self.movement.sheet && self.move_escape() => Task::none(),
            Some(Message::Escape) => {
                let u = &mut self.super_ui;
                if u.press.take().is_some() | u.edge.take().is_some() {
                    (u.dragging, u.from, u.over) = (false, None, None);
                } else if u.renaming.take().is_none() && u.adding.take().is_none() {
                    (u.ink_open, u.schemes_open) = (false, false);
                }
                Task::none()
            }
            // The side panel open: up and down its scale, with shift its root (as the key panel's;
            // not while a name is typed).
            Some(Message::Nudge(n)) if self.super_ui.look.panel && self.super_ui.renaming.is_none() && n.steps == 0 && n.beats == 0 && n.semitones != 0 => {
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
            SuperMsg::MidiIn => {
                self.super_ui.look.midi_in = !self.super_ui.look.midi_in;
                self.keep_super_look();
            }
            SuperMsg::Advanced => self.super_ui.advanced = !self.super_ui.advanced,
            SuperMsg::Schemes => self.super_ui.schemes_open = !self.super_ui.schemes_open,
            SuperMsg::SchemesClose => self.super_ui.schemes_open = false,
            SuperMsg::Scheme(s) => {
                self.super_ui.schemes_open = false;
                return self.update(Message::Look(LookMsg::System(s)));
            }
            SuperMsg::Knob(..)
            | SuperMsg::KnobDone
            | SuperMsg::KnobReset(_)
            | SuperMsg::Chromatic(_)
            | SuperMsg::Absolute(_)
            | SuperMsg::InkMode(_)
            | SuperMsg::Weight(..)
            | SuperMsg::InkOpen
            | SuperMsg::Ink(_) => self.super_display(m),
            SuperMsg::Context(e) => {
                let task = self.dispatch(Message::Bound(e));
                self.movement.sheet = self.movement.menu.is_some();
                return task;
            }
            SuperMsg::RoomChords(c) => self.super_room_chords(c),
            SuperMsg::Nothing => {}
            SuperMsg::InPanel(m) => return self.super_in_panel(*m),
            SuperMsg::Press(s) => {
                let u = &mut self.super_ui;
                u.in_panel = false;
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
                        self.pick_chord(&s);
                        self.super_choose(a.clone());
                        self.super_collect(&s, a);
                    }
                }
            }
            SuperMsg::Hover(s) => {
                if let Some(a) = self.super_chord(&s) {
                    self.super_ui.last = Some(a);
                }
                self.super_ui.hover = Some(s);
                self.super_ui.dwell = Some(Instant::now());
            }
            SuperMsg::HoverOut(s) => {
                if self.super_ui.hover.as_ref() == Some(&s) {
                    self.super_ui.hover = None;
                    self.super_ui.dwell = None;
                }
            }
            SuperMsg::Move(at) => self.super_move(at),
            SuperMsg::Over(o) => self.super_ui.over = o,
            SuperMsg::Release => self.super_release(),
            SuperMsg::Back(chips) => self.super_back(chips),
            SuperMsg::Add(a) => self.super_add(a, None),
            SuperMsg::Remove(s) => {
                self.super_ui.press = None;
                self.super_ui.hover = None;
                match s {
                    From::Cell(_) | From::Played(_) => {}
                    From::Item(id, i) => self.item_remove(id, i),
                    From::Step(id, i) => self.part_edit("part chord", id, |b| {
                        if i < b.len() {
                            b.remove(i);
                        }
                    }),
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
            SuperMsg::Edge(row, i, per_beat) => self.super_edge(PartRef::Row(row), i, per_beat),
            SuperMsg::StepEdge(id, i, per_beat) => self.super_edge(PartRef::Part(id), i, per_beat),
            SuperMsg::AddRow => self.super_edit("progression row", |_, rows| {
                if rows.is_empty() {
                    rows.push(progressions::new_row(&[]));
                }
                rows.push(progressions::new_row(rows));
            }),
            SuperMsg::DeleteRow(id) => self.super_change("delete progression row", |s| {
                s.rows.retain(|r| r.id != id);
                structures::forget(&mut s.structures, PartRef::Row(id));
            }),
            SuperMsg::Rename(id) => {
                if let Some(r) = self.super_row(id) {
                    self.super_ui.renaming = Some((Line::Row(id), r.name.clone()));
                    return keys::select_all_in(keys::SUPER_ROOT, NAME_ID);
                }
            }
            SuperMsg::RenamePart(id) => {
                if let Some(s) = self.super_meta().sections.iter().find(|s| s.id == id) {
                    self.super_ui.renaming = Some((Line::Part(id), s.name.clone()));
                    return keys::select_all_in(if self.super_in_room() { keys::SUPER_ROOT } else { keys::MAIN_ROOT }, NAME_ID);
                }
            }
            SuperMsg::Name(n) => {
                if let Some(r) = &mut self.super_ui.renaming {
                    let most = if matches!(r.0, Line::Part(_)) { crate::model::sections::NAME_CHARS } else { progressions::NAME_CHARS };
                    r.1 = n.chars().take(most).collect();
                }
            }
            SuperMsg::NameDone => {
                if let Some((line, name)) = self.super_ui.renaming.take()
                    && !name.trim().is_empty()
                {
                    let name = name.trim().to_string();
                    match line {
                        Line::Row(id) => self.super_edit_row("rename progression row", id, |r| r.name = name),
                        Line::Part(id) => self.super_change(&format!("rename part {name}"), |s| {
                            if let Some(s) = s.parts.iter_mut().find(|s| s.id == id) {
                                s.name = name;
                            }
                        }),
                        Line::Structure(id) => self.structure_edit("rename structure", id, |s| s.name = name),
                    }
                }
            }
            SuperMsg::Play(id) => self.super_play(Line::Row(id)),
            SuperMsg::Structure(m) => return self.structure_msg(m),
            SuperMsg::LoopPart => self.room_new_part(),
            SuperMsg::PlayPart(id) => self.super_play(Line::Part(id)),
            SuperMsg::DeletePart(id) => self.super_delete_part(id),
            SuperMsg::Off => self.super_off(),
            SuperMsg::ToPart(id) => {
                if let Some(s) = self.line_section(Line::Row(id)) {
                    let name = self.super_new_part(&s);
                    self.status = Some((format!("{} is part {name}", s.name), Instant::now()));
                }
            }
        }
        Task::none()
    }

    /// A display option changed; all but the columns' order and the lines between the cells are
    /// the bright cells' (left alone while the cells are dark).
    fn super_display(&mut self, m: SuperMsg) {
        let ink = self.super_ink();
        let u = &mut self.super_ui;
        let both = match &m {
            SuperMsg::Chromatic(_) | SuperMsg::Absolute(_) | SuperMsg::KnobDone => true,
            SuperMsg::Knob(k, _) | SuperMsg::KnobReset(k) => k.is_line(),
            _ => false,
        };
        if !u.bright && !both {
            return;
        }
        match m {
            SuperMsg::Knob(k, v) => {
                u.look.set(k, v);
                return;
            }
            SuperMsg::KnobReset(k) => u.look.set(k, SheetLook::default().get(k)),
            SuperMsg::Chromatic(on) => {
                u.look.chromatic = on;
                u.key = None;
                self.super_grid();
            }
            SuperMsg::Absolute(on) => {
                u.look.absolute = on;
                u.key = None;
                self.super_grid();
            }
            SuperMsg::InkMode(m) => {
                (u.look.ink_mode, u.ink_open) = (m, m == InkMode::Fixed);
                u.ink_hue = color_picker::hue_of(ink, u.ink_hue);
            }
            SuperMsg::Weight(true, w) => u.look.name_weight = w,
            SuperMsg::Weight(false, w) => u.look.root_weight = w,
            SuperMsg::InkOpen => {
                u.ink_open = !u.ink_open;
                u.ink_hue = color_picker::hue_of(ink, u.ink_hue);
                return;
            }
            SuperMsg::Ink(i) => {
                let c = match i {
                    PickerInput::Hue(h) => {
                        u.ink_hue = h;
                        color_picker::pick_free_hue(ink, h)
                    }
                    PickerInput::Field(x, y) => color_picker::pick_free(u.ink_hue, x, y),
                    PickerInput::Release => return self.keep_super_look(),
                };
                self.super_ui.look.ink = palette::hex(c);
                return;
            }
            _ => {}
        }
        self.keep_super_look();
    }

    /// The names' own colour, while they are in one.
    pub(super) fn super_ink(&self) -> iced::Color {
        palette::parse_hex(&self.super_ui.look.ink).unwrap_or(iced::Color::WHITE)
    }

    /// The piano room's chords' inversion and voicing (its document's; it has no transition).
    fn super_room_chords(&mut self, m: ChordMsg) {
        let Some(p) = Scoped::alt_mut(&mut self.projects).filter(|_| self.super_ui.owner == Some(Owner::Room)) else { return };
        let mut field = p.meta.chords.clone();
        match m {
            ChordMsg::Inversion(i) => field.inversion = i,
            ChordMsg::Voicing(v) => field.voicing = v,
            ChordMsg::Rule(r) => field.rule = r,
            _ => return,
        }
        p.set_chords(field);
        self.room.doc_changed = Some(Instant::now());
    }

    /// Whether the key's control shows here for the project (its preview plays on then).
    pub(super) fn super_keys_shown(&self) -> bool {
        self.super_ui.window.is_some() && self.super_ui.look.panel && !self.super_in_room()
    }

    /// The scale's preview, as the key's control here shows it: the project's, or the room's on
    /// its own piano.
    pub(super) fn super_key_play(&self) -> KeyPlay {
        let (root, mode) = self.super_key();
        if !self.super_in_room() {
            return self.key_play((root, &mode));
        }
        let note = self.super_ui.solo.as_ref().and_then(Solo::note);
        KeyPlay { can: self.room.sound.is_some(), on: note.is_some(), lit: note }
    }

    /// The scale played up on the room's piano, or stopped.
    fn super_room_scale(&mut self) {
        if self.super_ui.solo.take().is_some_and(|s| s.scale) {
            return;
        }
        let Some(out) = self.room_out(FROM_CHORDS) else { return };
        let (root, mode) = self.super_key();
        let mut voiced: Vec<(Vec<u8>, f64)> = spelling::spell(root, &mode).unwrap_or_default().iter().map(|n| (vec![n.midi], 1.0)).collect();
        let Some(last) = voiced.last_mut() else { return };
        last.1 = SCALE_LAST;
        let bpm = 60.0 / SCALE_NOTE.as_secs_f64();
        let play = FilePlay::start(once(&voiced, 0.0, bpm), out);
        self.super_ui.solo = Some(Solo { row: None, play, chords: Vec::new(), voiced, bpm, from: 0.0, scale: true });
    }

    /// The mode list's rows in view.
    fn super_modes() -> usize {
        key_panel::narrow_geo(super::super_panel::KEY_W).shown
    }

    /// The side panel, and the key's control in it: set on what the window is attached to.
    fn super_key_msg(&mut self, k: KeyMsg) -> Task<Message> {
        let names = scales::mode_names();
        let (root, mode) = self.super_key();
        let room = self.super_in_room();
        match k {
            KeyMsg::Toggle => {
                let u = &mut self.super_ui;
                u.look.panel = !u.look.panel;
                (u.schemes_open, u.ink_open) = (false, false);
                self.keep_super_look();
            }
            KeyMsg::Preview if room => self.super_room_scale(),
            KeyMsg::Preview | KeyMsg::Tab(_) => return self.key_msg(k),
            KeyMsg::Part(p) => {
                self.super_ui.look.key_view = p;
                self.keep_super_look();
            }
            KeyMsg::Root(r) if r % 12 != root => {
                if room {
                    self.room_sheet_key((r % 12, mode));
                } else {
                    return self.update(Message::SetRoot(r % 12));
                }
            }
            KeyMsg::Mode(i) => {
                if let Some(m) = names.get(i).filter(|m| **m != mode) {
                    if room {
                        self.room_sheet_key((root, (*m).into()));
                    } else {
                        return self.update(Message::SetMode((*m).into()));
                    }
                }
            }
            KeyMsg::StepRoot(by) => return self.super_key_msg(KeyMsg::Root(key_panel::step_root(root, by))),
            KeyMsg::StepMode(by) => {
                let to = key_panel::step_mode(&names, &mode, by);
                let sel = names.iter().position(|m| *m == to).unwrap_or(0);
                return self.super_key_msg(KeyMsg::Mode(sel));
            }
            KeyMsg::Scroll(rows) => {
                let f = self.super_ui.list_frac + rows;
                self.super_ui.list_frac = f.fract();
                let most = names.len().saturating_sub(Self::super_modes()) as i64;
                self.super_ui.list_top = (self.super_ui.list_top as i64 + f.trunc() as i64).clamp(0, most) as usize;
            }
            _ => {}
        }
        Task::none()
    }

    /// Block `i`'s right edge of `part` pressed, at `per_beat` points a beat.
    fn super_edge(&mut self, part: PartRef, i: usize, per_beat: f32) {
        let row = match part {
            PartRef::Row(id) => self.super_row(id).cloned(),
            PartRef::Part(id) => self.part_as_row(id),
        };
        let held = row.and_then(|r| r.blocks.get(i).map(|b| (r.start(i), b.beats)));
        let u = &mut self.super_ui;
        (u.press, u.in_panel) = (None, false);
        u.edge = held.map(|(start, was)| Edge { part, i, start, was, per_beat, from: None, beats: was });
    }

    pub(super) fn super_move(&mut self, at: Point) {
        let u = &mut self.super_ui;
        u.at = Some(at);
        if u.press.is_some() && !u.dragging {
            let from = *u.from.get_or_insert(at);
            u.dragging = (at.x - from.x).hypot(at.y - from.y) >= DRAG_FROM;
        }
        self.super_resize();
    }

    /// The edge held follows the pointer: to the row's beats, shift its bar lines, alt anywhere.
    pub(super) fn super_resize(&mut self) {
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
    pub(super) fn super_release(&mut self) {
        if let Some(e) = self.super_ui.edge.take() {
            match e.part {
                PartRef::Row(id) => self.super_edit_row("chord length", id, |r| {
                    if let Some(b) = r.blocks.get_mut(e.i) {
                        b.beats = e.beats;
                    }
                }),
                PartRef::Part(id) => self.part_edit("chord length", id, |b| {
                    if let Some(b) = b.get_mut(e.i) {
                        b.1 = e.beats;
                    }
                }),
            }
            return;
        }
        let u = &mut self.super_ui;
        let src = u.press.take().filter(|_| u.dragging);
        (u.dragging, u.from) = (false, None);
        let (Some(src), Some(over)) = (src, u.over.take()) else { return };
        if let From::Item(id, i) = src {
            if let Over::Item(to_id, to) = over {
                self.item_move((id, i), (to_id, to));
            }
            return;
        }
        if matches!(src, From::Step(..)) || matches!(over, Over::Part(..)) {
            self.part_drop(&src, over);
            return;
        }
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
                    r.blocks.insert(to.min(r.blocks.len()), b);
                }
            }),
            (_, Over::Row(id, to)) => self.super_edit_row("progression chord", id, |r| r.insert(to, a, bar)),
            (_, Over::Item(..) | Over::Part(..)) => {}
        }
    }

    /// Chord `a`, from outside the rows and the song parts, dropped at `over`: a bar of it.
    pub(super) fn super_drop_new(&mut self, a: Abs, over: Over) {
        let (_, _, bar) = self.super_time();
        match over {
            Over::Row(id, to) => self.super_edit_row("progression chord", id, |r| r.insert(to, a, bar)),
            Over::Part(id, to) => self.part_put(id, to, a, bar),
            Over::Pad(_) | Over::Item(..) => {}
        }
    }

    /// Where what is dragged would land (only among its like: a chord, or a structure's item).
    pub(super) fn super_landing(&self) -> Option<Over> {
        let u = &self.super_ui;
        let item = matches!(u.press, Some(From::Item(..)));
        // (A chord may come from the chord panel's matrix or scratchpad too.)
        let held = u.dragging || self.chords.panel.dragging;
        u.over.filter(|o| held && matches!(o, Over::Item(..)) == item)
    }

    /// Row `id` changed by `f` (the first row, shown before there is one, is made by it).
    pub(super) fn super_edit_row(&mut self, label: &str, id: u64, f: impl FnOnce(&mut Progression)) {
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
    pub(super) fn super_add(&mut self, a: Abs, at: Option<usize>) {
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
    pub(super) fn super_choose(&mut self, a: Abs) {
        self.super_ui.last = Some(a.clone());
        self.super_ui.dwell = None;
        self.super_ui.solo = None;
        if self.super_in_room() {
            let looped = self.room_looped();
            if looped {
                self.room_chord(a.clone());
            }
            // (Over a loop that plays, the loop says it.)
            if !looped || !self.room.looping() {
                self.super_strike(a);
            }
        } else {
            self.chord_click(ChordMsg::Abs(a), true);
        }
    }

    /// "off": no chord; in the piano room the loop as it was played.
    fn super_off(&mut self) {
        self.super_ui.solo = None;
        if self.super_in_room() {
            self.room_off();
        } else {
            let _ = self.update(Message::Chords(ChordMsg::Pick(None)));
        }
    }

    /// Whether "off" is what is chosen, and can be (in the piano room there has to be a loop).
    pub(super) fn super_is_off(&self) -> (bool, bool) {
        if self.super_in_room() {
            return (self.room_is_off() && self.super_ui.solo.is_none(), self.room_looped());
        }
        (self.sounding_pick().is_none() && self.row_driving().is_none() && self.part_playing().is_none(), true)
    }

    /// `a` struck once, for about a beat as a preview is.
    fn super_strike(&mut self, a: Abs) {
        let (bpm, ..) = self.super_time();
        let secs = (60.0 / bpm.max(1.0)).clamp(0.25, 1.2);
        self.super_solo(None, vec![(Some(a), secs * bpm / 60.0)], 0.0);
    }

    /// "Play on hover": a chord the pointer has rested on sounds, as in the chord panel (in the
    /// room on its piano, unless a row plays there).
    fn super_dwell(&mut self, now: Instant) {
        if self.super_ui.dwell.is_none_or(|at| now.saturating_duration_since(at) < super::chord_panel::DWELL) {
            return;
        }
        self.super_ui.dwell = None;
        let u = &self.super_ui;
        if !self.chords.panel.hover_play || u.press.is_some() || u.edge.is_some() {
            return;
        }
        let row = u.solo.as_ref().is_some_and(|s| s.row.is_some());
        let Some(src) = u.hover.clone() else { return };
        let Some(a) = self.super_chord(&src) else { return };
        if self.super_in_room() {
            if row {
                return;
            }
            self.super_strike(a.clone());
        } else {
            self.chord_preview(&a);
        }
        self.super_collect(&src, a);
    }

    /// Whether "play on hover" waits (the quick tick runs then).
    pub(super) fn super_waiting(&self) -> bool {
        self.chords.panel.hover_play && self.super_ui.dwell.is_some()
    }

    /// `line` plays, or stops if it does.
    pub(super) fn super_play(&mut self, line: Line) {
        if self.room_looped() {
            self.super_ui.solo = None;
            self.room_line(line);
            return;
        }
        if self.super_line_on(line) {
            self.super_silence();
            return;
        }
        let chords = self.line_chords(line);
        if chords.is_empty() {
            return;
        }
        self.super_ui.solo = None;
        if !self.super_in_room() {
            self.chord_preview_stop();
            if self.sec_playing() {
                if let Some(s) = self.line_section(line) {
                    self.row_play_with(line, &s, false);
                }
                return;
            }
            // (Nothing driven is left waiting for the song.)
            self.row_play_stop();
        }
        self.super_solo(Some(line), chords, 0.0);
    }

    /// What plays from the window stops.
    pub(super) fn super_silence(&mut self) {
        self.super_ui.solo = None;
        self.row_play_stop();
    }

    /// The chords' pitches, as the chord panel's preview voices them (a rest has none).
    fn super_voiced(&self, chords: &[Held]) -> Vec<(Vec<u8>, f64)> {
        let f = &self.super_meta().chords;
        chords.iter().map(|(a, b)| (a.as_ref().map(|a| super::chord_panel::preview_pitches(a, f.voicing, f.inversion)).unwrap_or_default(), *b)).collect()
    }

    /// `chords` sound on their own from `from` beats into them: round and round as line `row`, or
    /// once.
    pub(super) fn super_solo(&mut self, row: Option<Line>, chords: Vec<Held>, from: f64) {
        self.super_ui.solo = None;
        let out = if self.super_in_room() { self.room_out(FROM_CHORDS) } else { self.super_out() };
        let Some(out) = out else { return };
        let (bpm, ..) = self.super_time();
        let voiced = self.super_voiced(&chords);
        let play = if row.is_some() {
            let (s, span) = schedule(&voiced, from, bpm);
            let play = FilePlay::start(s, out);
            play.set_loop(Some(span));
            play
        } else {
            FilePlay::start(once(&voiced, from, bpm), out)
        };
        self.super_ui.solo = Some(Solo { row, play, chords, voiced, bpm, from, scale: false });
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

    /// The chord the info shows: the one last hovered, chosen or played, else the key's tonic
    /// triad.
    pub(super) fn super_info(&self) -> super::chord_panel::Info {
        let key = self.super_key();
        let voicing = self.super_meta().chords.voicing;
        let scale = Scale::of(key.0, &key.1);
        let tonic = || scale.as_ref().and_then(|s| s.chord(0, crate::model::chords::Kind::Triad, voicing)).map(|c| Abs::of(&c));
        let what = if self.super_ui.last.is_none() { "tonic" } else { "" };
        super::chord_panel::Info { chord: self.super_ui.last.clone().or_else(tonic), scale, key, voicing, what }
    }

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
        let columns = super_chords::columns(key.0, self.super_ui.look.chromatic, self.super_ui.look.absolute);
        self.super_ui.cells = super_chords::QUALITIES.iter().map(|k| columns.iter().map(|r| cell(*r, k)).collect()).collect();
        // The mode list keeps the scale in view.
        let names = scales::mode_names();
        if let Some(sel) = names.iter().position(|m| *m == key.1) {
            self.super_ui.list_top = key_panel::keep_in_view(self.super_ui.list_top, sel, Self::super_modes(), names.len());
        }
        self.super_ui.key = Some(key);
    }

    /// The window follows what it is attached to (closed when that is gone); what plays follows
    /// the row, the key, the tempo and the transport.
    pub(super) fn super_follow(&mut self, now: Instant) -> Task<Message> {
        self.super_dwell(now);
        self.super_follow_driven();
        self.super_follow_solo();
        if self.super_ui.window.is_none() {
            // (Played from the chord panel: only on its screen.)
            if self.super_ui.solo.is_some() && self.screen() != Screen::Main {
                self.super_ui.solo = None;
            }
            return Task::none();
        }
        if self.super_owner() != self.super_ui.owner {
            return self.close_super();
        }
        self.super_grid();
        // A chord that begins to sound (a row's next one, one chosen elsewhere) is the last.
        let lit = self.super_lit();
        if lit != self.super_ui.lit {
            if lit.is_some() {
                self.super_ui.last.clone_from(&lit);
            }
            self.super_ui.lit = lit;
        }
        Task::none()
    }

    fn super_follow_driven(&mut self) {
        let Some(id) = self.row_driving() else { return };
        // (A structure stays chosen while the song is stopped, as a part does; and a row the
        // project was left playing, until the song starts: see `resume`.)
        let playing = self.sec_playing();
        self.sections.row_waits &= !playing;
        let stays = playing || self.sections.row_waits || matches!(id, Line::Structure(_));
        match self.line_section(id).filter(|_| stays) {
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
            if let Some(s) = self.line_section(id) {
                self.row_play_with(id, &s, true);
            }
            return;
        }
        let chords = self.line_chords(id);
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
    /// scratchpad chords and two progression rows), `structures[=<menu|hover|beat>]` (a structure of
    /// them, after `demo`: its list open, the pointer on an item, or played from there), `played=<n>` (that many chords played), `held=<pitch+pitch…>` ("midi in" on, those
    /// keys down), `panel` (the side panel opened or closed), `tab`,
    /// `keyboard` (its key's notes shown so), `chromatic`, `absolute`, `ink=<auto|contrast|hex>` (the names' colour), `dim-by=`, `global=`,
    /// `font=`, `root-shade=`, `mix-shade=`, `dark-tint=`, `flip=`, `line-h=`, `line-v=<value>` (the display sliders), `advanced` (these unfolded or folded),
    /// `root-weight=`, `name-weight=<light|…|bold>`,
    /// `rename` (the first row's name being typed), `dim` (the dimming switched), `schemes` (the note colours' list open),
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
                "keyboard" | "tab" => {
                    let _ = self.super_msg(SuperMsg::Key(KeyMsg::Part(if p == "tab" { Part::Tab } else { Part::Keyboard })));
                }
                "chromatic" => self.super_display(SuperMsg::Chromatic(true)),
                "absolute" => self.super_display(SuperMsg::Absolute(true)),
                "panel" => {
                    let _ = self.super_msg(SuperMsg::Key(KeyMsg::Toggle));
                }
                "structures" => self.look_structures(""),
                // (In the piano room: what is over the loop.)
                "loop-part" => self.room_new_part(),
                "rename" => {
                    let Some(id) = self.super_rows().first().map(|r| r.id) else { return false };
                    let _ = self.super_msg(SuperMsg::Rename(id));
                }
                "dim" => self.super_dim(),
                "bright" => self.super_bright(),
                "advanced" => self.super_ui.advanced = !self.super_ui.advanced,
                "schemes" => {
                    let _ = self.super_msg(SuperMsg::Schemes);
                }
                "drag" => {
                    let Some(a) = cell(10, 1) else { return false };
                    let u = &mut self.super_ui;
                    (u.press, u.dragging, u.at, u.over) = (Some(From::Cell(a)), true, Some(Point::new(430.0, 640.0)), Some(Over::Row(1, 2)));
                }
                _ => {
                    if let Some((k, v)) = p.split_once('=').filter(|(k, _)| *k != "hover") {
                        if !self.look_display(k, v) {
                            return false;
                        }
                        continue;
                    }
                    let Some(q) = p.strip_prefix("hover=").and_then(|l| super_chords::QUALITIES.iter().position(|k| k.label == l)) else { return false };
                    let a = cell(q, 2);
                    self.super_ui.last.clone_from(&a);
                    self.super_ui.hover = a.map(From::Cell);
                }
            }
        }
        true
    }

    /// A display option of [`Tangents::look_super`].
    fn look_display(&mut self, k: &str, v: &str) -> bool {
        if k == "ink" {
            let l = &mut self.super_ui.look;
            l.ink_mode = match v {
                "auto" => InkMode::Auto,
                "contrast" => InkMode::HighContrast,
                _ => {
                    l.ink = v.to_string();
                    InkMode::Fixed
                }
            };
            return true;
        }
        if k == "structures" {
            self.look_structures(v);
            return true;
        }
        if k == "held" {
            // (As the computer keyboard strikes them.)
            self.super_ui.look.midi_in = true;
            let room = self.super_in_room();
            let channel = self.preview_track().map(|t| self.studio.audition_channel(t));
            for p in v.split('+') {
                let Ok(p) = p.parse::<u8>() else { return false };
                match (self.room.sound.as_mut().filter(|_| room), channel) {
                    (Some(s), _) => s.down(p, 100),
                    (None, Some(c)) => self.audition.key_down(c, p, 100),
                    _ => return false,
                }
            }
            return true;
        }
        if k == "played" {
            let Ok(n) = v.parse::<usize>() else { return false };
            for i in 0..n {
                let c = &self.super_ui.cells[i * 5 % 21][i * 7 % 12];
                let a = c.chord.clone();
                self.super_collect(&From::Cell(a.clone()), a);
            }
            return true;
        }
        if k == "root-weight" || k == "name-weight" {
            let w = NameWeight::ALL.into_iter().find(|w| w.label() == v);
            self.super_display(SuperMsg::Weight(k == "name-weight", w));
            return w.is_some();
        }
        let knob = match k {
            "dim-by" => Knob::DimBy,
            "global" => Knob::GlobalDim,
            "font" => Knob::Font,
            "root-shade" => Knob::RootShade,
            "mix-shade" => Knob::MixShade,
            "dark-tint" => Knob::DarkTint,
            "flip" => Knob::Flip,
            "line-h" => Knob::LineH,
            "line-v" => Knob::LineV,
            _ => return false,
        };
        let Ok(v) = v.parse() else { return false };
        self.super_display(SuperMsg::Knob(knob, v));
        true
    }
}

#[cfg(test)]
pub(super) mod tests;
