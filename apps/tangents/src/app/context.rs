//! The arrangement's context menu and the modulation pick mode.
//!
//! A right click on the arrangement (the editors and the space around them; not the rail, the
//! panel, the toolbar or a dialog) opens a menu at the pointer: the drawing tools (and the wave
//! tool's kinds), then, on empty space, the three new-track entries of the rail's "+" (see [`Under`]), "unlink" on
//! a linked part, then, on a canvas shape,
//! its modulation (the matrix rows it drives: a line opens the matrix window on that row, its
//! LED bypasses it, × removes it; "add modulation target") and what can be done to a made shape
//! (a new variation of a random or perlin wave, "reset shape" for a distorted one, "make plain
//! shape", steps on or off: see `stairs`). A drum hit with variations keeps its own variation menu instead; escape, a click
//! away or choosing closes it.
//!
//! "Add modulation target" starts *pick mode*: the next press on a fader, slider, knob or xy pad
//! (mixer, inspector, synth pane, effect panels including tg-brick's and tg-tune's pads, the
//! variance pad, the sends pad, a chord block or a part block: the chord or the part as a
//! selector, see `chord_drive`) connects the shape to it instead of moving it: a new matrix row
//! (the standard transformer at its defaults, the full range), one undo step; the matrix window
//! opens on it. An xy pad shows two boxes over itself meanwhile, "x · name" and "y · name" (see
//! `bind::pad_target_boxes`): a click on one connects that axis; a press on a pad without them asks which axis (x, y or both) in the hint. Escape or a right click cancels; no
//! other key acts meanwhile. Which control is which target is [`Tangents::control_targets`]:
//! the matrix's own targets (`matrix_offers`), so a control the matrix cannot reach is not
//! taken. The headers of the tracks that play notes and the canvas' layers are outlined too and say
//! "send notes": a click plays the shape's notes there as well (see `sends`).

use crate::ui::theme::Typeset as _;
use super::matrix::Offer;
use super::matrix_window::MatrixMsg;
use super::{Message, Tangents};
use crate::model::matrix::{Source, Target, What};
use crate::model::mix::Channel;
use crate::model::shapes::Shape;
use crate::model::wave::WaveKind;
use crate::state::CANVAS_TOOLS;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu;
use crate::ui::theme::{self, TEXT_SM};
use iced::widget::{Column, button, column, container, row, space, text};
use iced::{Alignment, Element, Length, Point, Task};

/// The menu's width.
pub(super) const MENU_W: f32 = 250.0;
/// The longest target name shown in the modulation list (characters).
pub(super) const NAME_MAX: usize = 30;

#[derive(Default)]
pub struct CtxState {
    pub menu: Option<CtxMenu>,
    /// Pick mode: the canvas shape (by index) a target is being picked for.
    pub picking: Option<usize>,
    /// The press pick mode took: the control's drag and release that follow do nothing.
    swallow: bool,
    /// An xy pad pressed in pick mode: its axes (label, target), to choose from in the hint.
    pub axes: Vec<(String, Target)>,
    /// A press on the note length menu's slider under way (see `note_len`).
    pub len: Option<super::note_len::LenGesture>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CtxMenu {
    /// Where it opened, in the window.
    pub at: Point,
    pub kind: MenuKind,
}

/// What the arrangement's menu was opened on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Under {
    #[default]
    Empty,
    /// A shape, a note, a hit, a clip, a track's header, a chord.
    Object,
    /// A linked part of a drum or piano roll track: the track, the group's id, the copy's place.
    Part(u64, u64, usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuKind {
    /// The arrangement's menu; on a canvas shape (by index), its sections too.
    Arrange { shape: Option<usize>, under: Under },
    /// The canvas playhead handle's menu (see `the_one`), the playhead's place when it opened
    /// (ticks).
    Head { ticks: i64 },
    /// A right click nothing else took: only "create to-do" (see `todo_pick`).
    Todo,
    /// An effect's header: move it up or down its chain (see `fx_order`).
    Fx { ch: Channel, slot: usize },
    /// "make this the 1" at `off` with physics playing: turn anyway? (see `the_one`).
    OneAsk { off: i64 },
    /// A note handle's length (see `note_len`): the shape, and its note's reading time.
    NoteLen { shape: usize, from: f64 },
    /// A drum sound in the inspector's switch: into a kit; `name`, a new kit's being typed (see
    /// `kit_add`).
    DrumSound { sound: super::kit_add::SoundAt, name: Option<String> },
    /// The mute hotkey of `of`; `no`: why the key just pressed cannot be it (see `mute_keys`).
    MuteKey { of: crate::model::mute_keys::MuteAt, no: Option<String> },
}

#[derive(Clone, Debug)]
pub enum CtxMsg {
    /// A right click that nothing else took, at this place in the window.
    Open(Point),
    /// The same on something ([`object`]).
    OpenOn(Point, Under),
    /// The same on track `.0`'s lane or grid (none: the piano roll editor): in the window, in it.
    OpenIn(Option<u64>, Point, Point),
    Close,
    /// A menu entry: the menu closes, then this happens.
    Do(Box<Message>),
    /// A line of the modulation list: the matrix window, on that row.
    ShowRow(u64),
    /// "Add modulation target" for canvas shape `i`.
    AddTarget(usize),
    /// Pick mode over, nothing connected.
    PickEnd,
    /// Pick mode: the shape's notes sent to this track (its header or layer clicked; see `sends`).
    SendNotes(u64),
    /// Connects canvas shape `i` to these targets (one row).
    Connect(usize, Vec<Target>),
    /// A random or perlin wave's next variation; a made shape plain; a distorted one undistorted.
    Variation(usize),
    Plain(usize),
    Reset(usize),
    /// Canvas shape `i` into steps (true) or back (see `stairs`).
    Steps(usize, bool),
    /// A block chord's inner voices evenly spaced again (see `block_voices`).
    ResetVoices(usize),
    /// The selected shapes onto instrument `inst` as notes (a modulation curve among them
    /// plays notes again), or (`None`) made modulation curves (see `Shape::mod_curve`).
    Layer(Option<usize>),
    /// The selected shapes out of their group (see `groups`).
    Ungroup,
    /// "make this the 1" at this place (ticks; see `the_one`).
    TheOne(i64),
    /// "make this the 1" at `off` with physics playing, asked and answered (see `the_one`).
    TheOneAnyway(i64),
    /// The selection split off to a new track: the canvas' shapes (true), or the piano roll's
    /// notes (see `duplicate`).
    SplitOff(bool),
    /// A right click on the header of `ch`'s effect in `slot`, at this place in the window.
    FxMenu(Channel, usize, Point),
    /// The note length menu's slider at this stop, and its press over (see `note_len`).
    NoteLen(usize),
    NoteLenEnd,
}

/// The selection menus' entry that splits it off to a new track.
pub const SPLIT_OFF: &str = "split off to a new track";

pub(super) fn wrap(m: Message) -> Message {
    Message::Ctx(CtxMsg::Do(Box::new(m)))
}

/// A name cut to `max` characters (an ellipsis in the middle keeps both ends readable).
pub(super) fn short(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max / 2).collect();
    let tail: String = s.chars().skip(n - (max - max / 2 - 1)).collect();
    format!("{head}…{tail}")
}

impl Tangents {
    pub(super) fn ctx_msg(&mut self, m: CtxMsg) -> Task<Message> {
        match m {
            CtxMsg::Open(at) => self.open_context(at, None, Under::Empty),
            CtxMsg::OpenOn(at, under) => self.open_context(at, None, under),
            CtxMsg::OpenIn(t, at, local) => self.open_context(at, None, self.under(t, local)),
            CtxMsg::Close => {
                self.ctx.menu = None;
                self.ctx.len = None;
            }
            CtxMsg::NoteLen(stop) => self.note_len_set(stop),
            CtxMsg::NoteLenEnd => self.note_len_end(),
            CtxMsg::Do(m) => {
                self.ctx.menu = None;
                return self.update(*m);
            }
            CtxMsg::ShowRow(id) => {
                self.ctx.menu = None;
                return self.show_row(id);
            }
            CtxMsg::AddTarget(i) => {
                self.ctx.menu = None;
                self.phys.picking = None;
                if i < self.canvas.shapes.len() {
                    self.ctx.picking = Some(i);
                    self.view.popup = None;
                }
            }
            CtxMsg::PickEnd => {
                self.ctx_escape();
            }
            CtxMsg::SendNotes(t) => self.pick_send(t),
            CtxMsg::Connect(i, targets) => {
                self.ctx.menu = None;
                return self.connect_shape(i, targets);
            }
            CtxMsg::Variation(i) => {
                self.ctx.menu = None;
                self.edit_one("wave-variation", i, |s| s.wave.map(|w| s.with_wave(crate::model::wave::Wave { seed: new_seed(w.seed), ..w })));
            }
            CtxMsg::Plain(i) => {
                self.ctx.menu = None;
                self.edit_one("shape-plain", i, |s| s.is_made().then(|| s.plain()));
            }
            CtxMsg::Steps(i, on) => {
                self.ctx.menu = None;
                self.set_steps(&[i], on);
            }
            CtxMsg::Reset(i) => {
                self.ctx.menu = None;
                self.edit_one("shape-reset", i, |s| s.env.is_some().then(|| s.reset()));
            }
            CtxMsg::ResetVoices(i) => {
                self.ctx.menu = None;
                self.voice_reset(i, None);
            }
            CtxMsg::Layer(to) => {
                self.ctx.menu = None;
                self.move_layer(to);
            }
            CtxMsg::Ungroup => {
                self.ctx.menu = None;
                self.remove_from_group();
            }
            CtxMsg::TheOne(off) => {
                let at = self.ctx.menu.take().map_or(Point::ORIGIN, |m| m.at);
                self.turn_the_one(off, false, at);
            }
            CtxMsg::SplitOff(shapes) => {
                self.ctx.menu = None;
                self.split_off(shapes);
            }
            CtxMsg::TheOneAnyway(off) => {
                self.ctx.menu = None;
                self.turn_the_one(off, true, Point::ORIGIN);
            }
            CtxMsg::FxMenu(ch, slot, at) => {
                if self.ctx.picking.is_none() {
                    self.view.popup = None;
                    self.ctx.menu = Some(CtxMenu { at, kind: MenuKind::Fx { ch, slot } });
                }
            }
        }
        Task::none()
    }

    /// Canvas shape `i` becomes what `f` makes of it (if anything): one undo step.
    fn edit_one(&mut self, what: &str, i: usize, f: impl FnOnce(&Shape) -> Option<Shape>) {
        let Some(new) = self.canvas.shapes.get(i).and_then(f) else { return };
        let mut all = self.canvas.shapes.clone();
        all[i] = new;
        self.edit_shapes(what, all);
    }

    /// The selected shapes (those that may be edited) onto instrument `to`'s notes, or made
    /// modulation curves (`None`; block chords stay notes): one undo step. They keep their
    /// places, so the matrix rows they drive keep them.
    pub(super) fn move_layer(&mut self, to: Option<usize>) {
        let usable = self.editable_mask();
        let mut all = self.canvas.shapes.clone();
        // With note shapes among them (a group), the curves stay curves.
        let notes = self.view.shape_sel.iter().any(|i| all.get(*i).is_some_and(|s| !s.mod_curve));
        for i in &self.view.shape_sel {
            let Some(s) = all.get_mut(*i).filter(|s| usable(s) || !s.group.is_empty()) else { continue };
            match to {
                Some(_) if notes && s.mod_curve => {}
                Some(inst) => *s = s.on_layer(inst, false),
                None if s.block.is_none() => *s = s.on_layer(s.inst, true),
                None => {}
            }
        }
        if all == self.canvas.shapes {
            return;
        }
        let what = match to {
            None => "make-curve",
            Some(_) if self.view.shape_sel.iter().any(|i| self.canvas.shapes.get(*i).is_some_and(|s| s.mod_curve)) => "make-notes",
            Some(_) => "move-to-instrument",
        };
        self.edit_shapes(what, all);
        if let Some(inst) = to {
            self.set_tab(crate::model::mix::Channel::Inst(inst));
        }
    }

    /// A right click at `at` (window) on the arrangement, over canvas shape `shape` if any:
    /// the menu, or in pick mode the end of it.
    pub(super) fn open_context(&mut self, at: Point, shape: Option<usize>, under: Under) {
        if self.ctx.picking.take().is_some() {
            self.ctx.menu = None;
            self.ctx.axes.clear();
            self.phys.picking = None;
            return;
        }
        self.view.popup = None;
        self.ctx.menu = Some(CtxMenu { at, kind: MenuKind::Arrange { shape, under } });
    }

    /// What is at `at` in track `t`'s lane or grid as it shows (none: in the piano roll editor).
    pub(super) fn under(&self, t: Option<u64>, at: Point) -> Under {
        let hit = |notes: &[crate::model::notes::NoteKey], v: &crate::model::notes::RollView| crate::model::notes::hit_test(notes, at, v).is_some();
        let Some(id) = t else { return if hit(&self.notes, &self.view.roll()) { Under::Object } else { Under::Empty } };
        let t = soundcraft_engine::model::TrackId(id);
        if let Some((g, c)) = self.note_links_on(t).copy_at(at) {
            return Under::Part(id, g, c);
        }
        let on = if self.studio.is_drum_track(t) {
            let (rows, row_h, steps) = (self.drum_rows(t), self.drum_row_h_of(t), self.grid_of(t).steps_in(self.studio.ticks_per_bar()));
            let l = crate::model::drum_select::Layout { rows: &rows, row_h, vp: self.view.vp, steps };
            self.all_hits.get(&t).is_some_and(|h| l.hit_at(h, at.x, at.y).is_some())
        } else if let Some(a) = self.audio.iter().find(|a| a.track == t) {
            let tick = self.view.vp.ticks_at(at.x) as i64;
            at.x >= crate::model::viewport::GUTTER && a.clips.iter().any(|c| (c.0..c.0 + c.1).contains(&tick))
        } else {
            let (scroll_y, row_h) = self.roll_view_of(t);
            let v = crate::model::notes::RollView { vp: self.view.vp, scroll_y, row_h, top: 0.0 };
            self.studio.roll_tracks().iter().find(|r| r.track == t).is_some_and(|r| hit(&self.studio.notes_of(r.clip), &v))
        };
        if on { Under::Object } else { Under::Empty }
    }

    /// Track `t`'s lane or grid `e`, a right click told by what is under it (folded: the track).
    pub(super) fn track_area<'a>(&self, t: u64, folded: bool, e: Element<'a, Message>) -> Element<'a, Message> {
        crate::ui::context_area::context_area_at(e, move |p, local| {
            Message::Ctx(if folded { CtxMsg::OpenOn(p, Under::Object) } else { CtxMsg::OpenIn(Some(t), p, local) })
        })
        .into()
    }

    /// "unlink" for what the menu was opened on: a linked shape or a linked part.
    fn unlink_of(&self, shape: Option<usize>, under: Under) -> Option<Message> {
        if let Under::Part(t, g, c) = under {
            return Some(Message::NoteLinks(t, crate::ui::note_links::LinkInput::Press(crate::ui::note_links::Spot::Cut(g, c))));
        }
        let i = shape.filter(|i| self.canvas.shapes.get(*i).is_some_and(|s| s.link != 0))?;
        Some(Message::Canvas(crate::ui::canvas::CanvasInput::Unlink(i)))
    }

    /// A right click on the canvas at `at` (canvas) and `window`: the shape under it is
    /// selected (alone, unless it is already selected) and the menu has its sections.
    pub(super) fn canvas_context(&mut self, at: Point, window: Point) {
        // A note handle has a menu of its own: its note's length (see `note_len`).
        if self.ctx.picking.is_none() && self.open_note_len(at, window) {
            return;
        }
        let v = self.canvas_view();
        let usable = self.editable_mask();
        let hit = crate::model::canvas::hit(v, &self.shown_shapes(), (at.x, at.y), |s| usable(s));
        // A block chord's inner note is the block's too.
        let hit = hit.or_else(|| (self.view.canvas_tool == crate::state::CanvasTool::Select).then(|| self.voice_under(at)).flatten().map(|(i, _)| i));
        if self.ctx.picking.is_none()
            && let Some(i) = hit
            && !self.view.shape_sel.contains(&i)
        {
            self.view.shape_sel = self.with_groups(&[i]);
            self.view.anchor_sel = None;
        }
        self.open_context(window, hit, if hit.is_some() { Under::Object } else { Under::Empty });
    }

    /// Escape: closes the menu or ends pick mode. False if neither was open.
    pub(super) fn ctx_escape(&mut self) -> bool {
        self.ctx.axes.clear();
        self.phys.picking = None;
        self.contraption.aim = None;
        self.ctx.len = None;
        self.ctx.menu.take().is_some() | self.ctx.picking.take().is_some()
    }

    /// Opens the matrix window, row `id` lit.
    pub(super) fn show_row(&mut self, id: u64) -> Task<Message> {
        self.mx.flash = Some(id);
        self.matrix_msg(MatrixMsg::Open)
    }

    /// Connects canvas shape `i` to `targets`: a new row, one undo step; the matrix window opens
    /// on it. Pick mode ends.
    fn connect_shape(&mut self, i: usize, targets: Vec<Target>) -> Task<Message> {
        self.ctx.picking = None;
        self.ctx.axes.clear();
        // Picking for a contraption's sensor: a row each (see `sensors`); no window opens.
        if i == super::sensors::NO_SHAPE {
            if !targets.is_empty() {
                self.connect_sensor(targets);
            }
            self.contraption.aim = None;
            return Task::none();
        }
        if i >= self.canvas.shapes.len() || targets.is_empty() {
            self.phys.picking = None;
            return Task::none();
        }
        // Picking for a physics tangent: its row (see `physics`); the popup stays.
        if self.connect_tangent(targets.clone()) {
            return Task::none();
        }
        let mut id = None;
        self.edit_matrix("modulation-add", |m| id = m.add_row(Source::Shape { index: i }, targets));
        match id {
            Some(id) => self.show_row(id),
            None => {
                self.report(Err(format!("{} matrix rows at most", crate::model::matrix::MAX_ROWS)));
                Task::none()
            }
        }
    }

    /// The matrix targets a control's message is about, if it is a control's first press
    /// (a fader, slider or knob: one; an xy pad: across, then up). Only the matrix's own
    /// targets: a control the matrix cannot reach gives none. (Shaped for automation recording
    /// to use the same way.)
    pub(super) fn control_targets(&self, m: &Message) -> Option<Vec<Target>> {
        // A bound control says (see `bind`), in the hotspots panel too.
        if let Some(e) = super::bind::bound_in(m) {
            return Some(e.targets());
        }
        // A control in the hotspots panel: its own message says its channel.
        if let Message::Hot(super::hotspots::HotMsg::Via(_, inner)) = m {
            return self.targets_in(inner);
        }
        self.targets_in(m)
    }

    /// [`Self::control_targets`] of the controls not yet bound (see `bind`): each message names
    /// its channel or its track.
    fn targets_in(&self, m: &Message) -> Option<Vec<Target>> {
        let targets = match m {
            // A chord block or a part block (see `chord_drive`): the selector.
            Message::Chords(super::chords::ChordMsg::Pick(_)) => vec![Target { track: 0, what: What::Chord }],
            Message::Section(super::sections::SectionMsg::Play(_)) => vec![Target { track: 0, what: What::Part }],
            _ => return None,
        };
        Some(targets)
    }

    /// Whether `m` is a control's input (`Some(true)` its release).
    fn control_input(m: &Message) -> Option<bool> {
        match m {
            Message::Bound(e) => e.release(),
            Message::Hot(super::hotspots::HotMsg::Via(_, inner)) => Self::control_input(inner),
            // A click, its press and release in one (see [`Self::is_click`]).
            Message::Chords(super::chords::ChordMsg::Pick(_)) | Message::Section(super::sections::SectionMsg::Play(_)) => Some(false),
            _ => None,
        }
    }

    /// Whether a press taken in pick mode still waits for its release.
    #[cfg(test)]
    pub(super) fn swallow_pending(&self) -> bool {
        self.ctx.swallow
    }

    /// Whether `m` is a control that is clicked rather than held (a chord or a part block).
    fn is_click(m: &Message) -> bool {
        super::bind::bound_in(m).is_some_and(super::bind::BoundEvent::click)
            || matches!(m, Message::Chords(super::chords::ChordMsg::Pick(_)) | Message::Section(super::sections::SectionMsg::Play(_)))
    }

    /// In pick mode: takes `m` if it is a control's, and connects on its first press (an xy
    /// pad's axes go to the hint to choose from). None when `m` was not taken.
    pub(super) fn pick_takes(&mut self, m: &Message) -> Option<Task<Message>> {
        if self.ctx.swallow {
            let end = Self::control_input(m)?;
            self.ctx.swallow = !end;
            return Some(Task::none());
        }
        let shape = self.ctx.picking?;
        let end = Self::control_input(m)?;
        if end {
            return Some(Task::none());
        }
        let Some(targets) = self.control_targets(m) else { return Some(Task::none()) };
        // A click (a chord or a part block) has no release to wait for.
        self.ctx.swallow = !Self::is_click(m);
        // A bound slider on several things (see `bind`): one row, a link on each.
        if let Message::Bound(e) = m
            && let [axis] = e.axes.as_slice()
            && axis.len() > 1
        {
            return Some(self.connect_shape(shape, axis.clone()));
        }
        let offers = self.matrix_offers();
        let mut named: Vec<(String, Target)> =
            targets.into_iter().filter_map(|t| offers.iter().find(|o| o.target == t).map(|o| (o.label(), t))).collect();
        match named.len() {
            0 => self.report(Err("the matrix cannot reach that control".into())),
            1 => return Some(self.connect_shape(shape, vec![named.remove(0).1])),
            _ => self.ctx.axes = named,
        }
        Some(Task::none())
    }

    /// Control `e`, in pick mode outlined (a control the matrix can reach: a click connects it).
    /// The outline sits on the control's own bounds, so nothing moves.
    pub(super) fn pickable<'a>(&self, e: Element<'a, Message>) -> Element<'a, Message> {
        if self.ctx.picking.is_none() || !self.ctx.axes.is_empty() {
            return e;
        }
        container(e)
            .style(|_| container::Style {
                border: iced::Border { color: theme::fade(theme::accent(), 0.45), width: 1.0, radius: 4.0.into() },
                ..container::Style::default()
            })
            .into()
    }

    /// The menu as a layer over the window, at its place.
    pub(super) fn context_layer(&self) -> Option<Element<'_, Message>> {
        let menu = self.ctx.menu.as_ref()?;
        let panel = match &menu.kind {
            MenuKind::Arrange { shape, under } => self.arrange_menu(*shape, *under),
            MenuKind::Head { ticks } => self.head_menu(*ticks),
            MenuKind::Todo => self.todo_menu(),
            MenuKind::Fx { ch, slot } => self.fx_menu(*ch, *slot),
            MenuKind::OneAsk { off } => self.one_ask(*off),
            MenuKind::DrumSound { sound, name } => self.sound_menu(*sound, name.as_deref(), menu.at),
            MenuKind::MuteKey { of, no } => self.mute_key_menu(*of, no.as_deref()),
            MenuKind::NoteLen { shape, from } => self.note_len_menu(*shape, *from),
        };
        // Never taller than the window: an over-tall menu scrolls (the thin scrollbar).
        let room = (self.view.window_h - 2.0 * theme::OUTER).max(120.0);
        let panel = container(theme::scroll(panel).height(Length::Shrink)).max_height(room);
        let anchor =
            crate::ui::popover::anchored(space().width(1).height(1), Some(panel.into()), crate::ui::popover::Align::Start, Message::Ctx(CtxMsg::Close));
        let layer =
            iced::widget::Stack::new().width(Length::Fill).height(Length::Fill).push(iced::widget::pin(anchor).x(menu.at.x).y(menu.at.y - 6.0));
        Some(layer.into())
    }

    /// Pick mode's hint, over the top of the window (with an xy pad's axes to choose from).
    pub(super) fn pick_hint(&self) -> Option<Element<'_, Message>> {
        let shape = self.ctx.picking?;
        let body: Element<'_, Message> = if self.ctx.axes.is_empty() {
            let mut words = match self.sensor_hint().or_else(|| self.phys.picking.and_then(|id| self.tangent_label(id))) {
                Some(t) if shape == super::sensors::NO_SHAPE => t,
                Some(t) => format!("click a fader, pad, chord or part to target with {}, or a track to send notes · esc cancels", t.rsplit(" · ").next().unwrap_or("the tangent")),
                None => String::from("click a fader, pad, chord or part to connect, or a track to send notes · esc cancels"),
            };
            if self.player.any_editor_open() {
                words.push_str(" · plugin windows cannot be picked");
            }
            text(words).type_size(TEXT_SM).color(theme::text()).into()
        } else {
            let axes = &self.ctx.axes;
            let mut r = row![text("connect to").type_size(TEXT_SM).color(theme::text_dim())].spacing(6).align_y(Alignment::Center);
            for (i, (label, t)) in axes.iter().enumerate() {
                r = r.push(chip(&short(&super::bind::axis_word(i, axes.len(), ": ", label), NAME_MAX + 3), Message::Ctx(CtxMsg::Connect(shape, vec![t.clone()]))));
            }
            r = r.push(chip(if axes.len() > 2 { "all" } else { "both" }, Message::Ctx(CtxMsg::Connect(shape, axes.iter().map(|a| a.1.clone()).collect()))));
            r.push(text("· esc cancels").type_size(TEXT_SM).color(theme::text_faint())).into()
        };
        let hint = container(body).padding([8, 16]).style(theme::popover);
        Some(
            container(hint)
                .center_x(Length::Fill)
                .padding(iced::Padding { top: theme::TOOLBAR_TOP + theme::TOOLBAR_H + 14.0, ..iced::Padding::ZERO })
                .into(),
        )
    }

    /// A right click on the canvas playhead's handle at `window`, the playhead at `ticks`.
    pub(super) fn open_head_menu(&mut self, window: Point, ticks: i64) {
        if self.ctx.picking.is_some() {
            self.open_context(window, None, Under::Object);
            return;
        }
        self.view.popup = None;
        self.ctx.menu = Some(CtxMenu { at: window, kind: MenuKind::Head { ticks } });
    }

    /// The playhead handle's menu: "make this the 1" (the playhead on the grid), "set the 1 to
    /// the nearest bar" (where that is somewhere else), and "go to the start".
    fn head_menu(&self, ticks: i64) -> Element<'_, Message> {
        let grid = self.one_at(ticks, false);
        let bar = self.one_at(ticks, true);
        let mut col = Column::new().spacing(2).width(Length::Fill);
        col = col.push(help_entry(
            Icon::Redo,
            "make this the 1",
            "the arrangement starts here; everything before wraps to the end",
            grid.map(|o| Message::Ctx(CtxMsg::TheOne(o))),
        ));
        if bar != grid {
            col = col.push(help_entry(
                Icon::Magnet,
                "set the 1 to the nearest bar",
                "the bar line nearest the playhead becomes the start",
                bar.map(|o| Message::Ctx(CtxMsg::TheOne(o))),
            ));
        }
        col = col.push(hairline());
        let start = (ticks > 0 && self.can_jump()).then(|| wrap(Message::ToStart));
        col = col.push(help_entry(Icon::ToStart, "go to the start", "the playhead back to the 1", start));
        self.with_todo(container(col).width(MENU_W + 80.0))
    }

    /// "make this the 1" with physics playing: the question (enter turns, esc cancels).
    fn one_ask(&self, off: i64) -> Element<'_, Message> {
        let col = column![
            container(text("physics tangents will play out differently").type_size(TEXT_SM).color(theme::text_dim())).padding([4, 8]),
            key_entry("turn anyway", "⏎", Some(Message::Ctx(CtxMsg::TheOneAnyway(off)))),
            key_entry("cancel", "esc", Some(Message::Ctx(CtxMsg::Close))),
        ]
        .spacing(1)
        .width(Length::Fill);
        self.with_todo(container(col).width(MENU_W + 80.0))
    }

    /// An effect header's menu: "move up", "move down" (each where it can go), on main "move to
    /// mastering preview" / "move to inserts" (not for an effect that is always mastering),
    /// "create to-do".
    fn fx_menu(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        let chain = self.studio.chain(ch, self.studio.on_chain_b(ch, slot));
        let at = chain.iter().position(|f| f.slot == slot);
        let main = ch == Channel::Main;
        let (inserts, stays) = (self.studio.main_inserts(), at.and_then(|a| chain.get(a)).is_some_and(|f| soundcraft_mix::mastering::always(&f.plugin)));
        // On main a place up or down may be over the line between its sections.
        let up = at.is_some_and(|a| if main && a == inserts { !stays } else { a > 0 }).then(|| wrap(Message::Mix(super::mixer::MixMsg::NudgeFx(ch, slot, true))));
        let down = at.is_some_and(|a| a + 1 < chain.len() || (main && a + 1 == inserts)).then(|| wrap(Message::Mix(super::mixer::MixMsg::NudgeFx(ch, slot, false))));
        let mut col = column![key_entry("move up", "⌥↑", up), key_entry("move down", "⌥↓", down)].spacing(1).width(Length::Fill);
        if main && !stays {
            let to = !self.studio.in_mastering(ch, slot);
            let words = if to { "move to mastering preview" } else { "move to inserts" };
            col = col.push(entry(words, wrap(Message::Mix(super::mixer::MixMsg::SectionFx(slot, to)))));
        }
        self.with_todo(container(col).width(MENU_W))
    }

    fn arrange_menu(&self, shape: Option<usize>, under: Under) -> Element<'_, Message> {
        let canvas = self.view.editor == crate::state::Editor::Canvas;
        let tools = iced::widget::Row::from_iter(CANVAS_TOOLS.iter().map(|(t, label, _)| {
            let on = canvas && self.view.canvas_tool == *t;
            let b =
                button(container(icon(t.icon(self.view.wave_kind), 16.0, if on { theme::text() } else { theme::text_dim() })).center(Length::Fill))
                    .width(30)
                    .height(30)
                    .padding(0)
                    .style(theme::tool_button(on))
                    .on_press(wrap(Message::SetCanvasTool(*t)));
            let tip = container(text(*label).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
            iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Bottom).gap(theme::GAP).into()
        }))
        .spacing(4);
        let mut col = column![menu::caption("tools"), tools, self.wave_kinds(true)].spacing(6);
        if under == Under::Empty {
            col = col.push(hairline());
            col = col.push(menu::caption("new track"));
            col = col.push(self.add_rows(wrap));
        }
        if let Some(m) = self.unlink_of(shape, under) {
            col = col.push(hairline());
            col = col.push(menu::caption("linked copy"));
            col = col.push(entry("unlink", wrap(m)));
        }
        if let Some(i) = shape
            && let Some(s) = self.canvas.shapes.get(i)
        {
            col = col.push(hairline());
            col = col.push(menu::caption("modulation"));
            col = col.push(self.modulation_list(i));
            col = col.push(entry(if s.mod_curve { "map to…" } else { "add modulation target" }, Message::Ctx(CtxMsg::AddTarget(i))));
            // Grouping (see `groups`).
            let (can, has) = self.group_state();
            let mut grouping = Vec::new();
            if can {
                grouping.push(entry("group", wrap(Message::Group(true))));
            }
            if has && self.selection_is_group() {
                grouping.push(entry("ungroup", wrap(Message::Group(false))));
            }
            if self.group_member_picked() {
                grouping.push(entry("remove from group", Message::Ctx(CtxMsg::Ungroup)));
            }
            if !grouping.is_empty() {
                col = col.push(hairline());
                col = col.push(menu::caption("group"));
                col = col.push(Column::from_vec(grouping).spacing(1).width(Length::Fill));
            }
            if let Some(layers) = self.layer_entries(s) {
                col = col.push(hairline());
                col = col.push(layers);
            }
            let mut made = Vec::new();
            if s.wave.is_some_and(|w| matches!(w.kind, WaveKind::Random | WaveKind::Perlin)) {
                made.push(entry("new variation", Message::Ctx(CtxMsg::Variation(i))));
            }
            if s.env.is_some() {
                made.push(entry("reset shape", Message::Ctx(CtxMsg::Reset(i))));
            }
            if s.is_made() && s.block.is_none() {
                made.push(entry("make plain shape", Message::Ctx(CtxMsg::Plain(i))));
            }
            if super::stairs::steppable(s) {
                let on = s.stairs.is_some();
                made.push(entry(if on { "steps off: back to the curve" } else { "steps: as the notes play now" }, Message::Ctx(CtxMsg::Steps(i, !on))));
            }
            if s.block.as_ref().is_some_and(|b| b.voices_moved()) {
                made.push(entry("reset voices", Message::Ctx(CtxMsg::ResetVoices(i))));
            }
            // A physics tangent drawn by hand: back to its solved path (see `bend`).
            for (k, t) in s.tangents.iter().enumerate().filter(|(_, t)| t.curve.is_some()) {
                made.push(entry(&format!("tangent {}: reset to physics", k + 1), wrap(Message::Phys(super::physics::PhysMsg::Reset(t.id)))));
            }
            if !self.view.shape_sel.is_empty() {
                made.push(entry(SPLIT_OFF, Message::Ctx(CtxMsg::SplitOff(true))));
            }
            if !made.is_empty() {
                col = col.push(hairline());
                col = col.push(menu::caption("shape"));
                col = col.push(Column::from_vec(made).spacing(1).width(Length::Fill));
            }
        } else if (!canvas || self.view.focus == crate::state::Focus::Roll) && !self.view.selection.is_empty() {
            // The piano roll's selected notes.
            col = col.push(hairline());
            col = col.push(menu::caption("notes"));
            col = col.push(entry(SPLIT_OFF, Message::Ctx(CtxMsg::SplitOff(false))));
        }
        self.with_todo(container(col).width(MENU_W))
    }

    /// The menu's layer entries for shape `s` (and the selection with it): a note shape moves
    /// to another instrument ("move to", with their colour dots; none with one instrument) or
    /// becomes a modulation curve (not a block chord); a curve plays notes again, on the
    /// instrument picked.
    fn layer_entries(&self, s: &Shape) -> Option<Element<'_, Message>> {
        let insts = self.studio.instruments();
        let colors = self.inst_inks();
        let dot_entry = |k: usize| -> Element<'_, Message> {
            let c = colors.get(k).copied().unwrap_or_else(theme::text_dim);
            let dot = container(space().width(7).height(7)).style(move |_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(c)),
                border: iced::Border { radius: 3.5.into(), ..iced::Border::default() },
                ..container::Style::default()
            });
            let name = text(short(&self.channel_name(Channel::Inst(k)), NAME_MAX)).type_size(TEXT_SM).color(theme::text());
            button(row![dot, name].spacing(8).align_y(Alignment::Center))
                .padding([5, 10])
                .width(Length::Fill)
                .style(theme::menu_item(false))
                .on_press(Message::Ctx(CtxMsg::Layer(Some(k))))
                .into()
        };
        let mut col = Column::new().spacing(1);
        if s.mod_curve {
            col = col.push(menu::caption("make notes again on"));
            for k in 0..insts.len() {
                col = col.push(dot_entry(k));
            }
            return Some(col.into());
        }
        let others: Vec<usize> = (0..insts.len()).filter(|k| *k != s.inst).collect();
        if !others.is_empty() {
            col = col.push(menu::caption("move to"));
            for k in others.iter().copied() {
                col = col.push(dot_entry(k));
            }
        }
        if s.block.is_none() {
            col = col.push(entry("make modulation curve", Message::Ctx(CtxMsg::Layer(None))));
        } else if others.is_empty() {
            return None;
        }
        Some(col.into())
    }

    /// The rows canvas shape `i` drives: target names, an LED, a ×.
    fn modulation_list(&self, i: usize) -> Element<'_, Message> {
        let offers = self.matrix_offers();
        let name = |t: &Target| offers.iter().find(|o: &&Offer| o.target == *t).map_or_else(|| "missing target".to_string(), Offer::label);
        let rows: Vec<_> = self.projects.meta.matrix.rows.iter().filter(|r| r.source == Source::Shape { index: i }).collect();
        if rows.is_empty() {
            return text("none yet").type_size(theme::CAPTION).color(theme::text_faint()).into();
        }
        let mut col = Column::new().spacing(1);
        for r in rows {
            let names: Vec<String> = r.targets.iter().map(|l| name(&l.target)).collect();
            let label = if names.is_empty() { "no target".to_string() } else { names.join(", ") };
            let led = button(crate::ui::controls::led(r.enabled, theme::accent(), true))
                .padding(4)
                .style(crate::ui::controls::toggle_style(r.enabled))
                .on_press(wrap(Message::Matrix(MatrixMsg::Enable(r.id))));
            let line = button(text(short(&label, NAME_MAX)).type_size(TEXT_SM).color(if r.enabled { theme::text() } else { theme::text_dim() }))
                .padding([4, 6])
                .width(Length::Fill)
                .style(theme::menu_item(false))
                .on_press(Message::Ctx(CtxMsg::ShowRow(r.id)));
            let remove = button(text("×").type_size(TEXT_SM).color(theme::text_dim()))
                .padding([2, 6])
                .style(theme::menu_item(false))
                .on_press(wrap(Message::Matrix(MatrixMsg::Remove(r.id))));
            col = col.push(row![led, line, remove].spacing(2).align_y(Alignment::Center));
        }
        col.into()
    }
}

/// `e`, something of the arrangement: a right click on it that it does not take is on an object.
pub(super) fn object<'a>(e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    crate::ui::context_area::context_area(e, |p| Message::Ctx(CtxMsg::OpenOn(p, Under::Object))).into()
}

pub(super) fn chip<'a>(label: &str, on: Message) -> Element<'a, Message> {
    button(text(label.to_string()).type_size(TEXT_SM).color(theme::text())).padding([3, 8]).style(theme::menu_item(false)).on_press(on).into()
}

pub(super) fn entry<'a>(label: &str, on: Message) -> Element<'a, Message> {
    button(text(label.to_string()).type_size(TEXT_SM).color(theme::text()))
        .padding([5, 10])
        .width(Length::Fill)
        .style(theme::menu_item(false))
        .on_press(on)
        .into()
}

/// A menu row with its shortcut on the right (as "create to-do" shows its own); faint while it
/// cannot be chosen (`press` none).
fn key_entry<'a>(label: &str, keys: &str, press: Option<Message>) -> Element<'a, Message> {
    let ink = if press.is_some() { theme::text() } else { theme::text_faint() };
    let words = row![
        text(label.to_string()).type_size(TEXT_SM).color(ink),
        space().width(Length::Fill),
        text(keys.to_string()).type_size(theme::CAPTION).color(theme::text_faint())
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    button(words).padding([5, 10]).width(Length::Fill).style(theme::menu_item(false)).on_press_maybe(press).into()
}

/// A menu row in the add menu's manner: an icon, the name, a line under it on what it does
/// (all faint while it cannot be chosen: `press` none).
fn help_entry<'a>(which: Icon, name: &str, help: &str, press: Option<Message>) -> Element<'a, Message> {
    let off = press.is_none();
    let (ink, words) = if off { (theme::text_faint(), theme::text_faint()) } else { (theme::text_dim(), theme::text()) };
    let lines = column![
        text(name.to_string()).type_size(TEXT_SM).color(words),
        text(help.to_string()).type_size(theme::CAPTION).color(if off { theme::text_faint() } else { theme::text_dim() }),
    ]
    .spacing(1);
    let glyph = container(icon(which, 18.0, ink)).center(26);
    let line = row![glyph, lines].spacing(10).align_y(Alignment::Center);
    button(line).padding([5, 8]).width(Length::Fill).style(theme::menu_item(false)).on_press_maybe(press).into()
}

pub(super) fn hairline<'a>() -> Element<'a, Message> {
    container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line())).into()
}

/// A seed other than `old`, from the clock.
pub(super) fn new_seed(old: u64) -> u64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    let s = t.rotate_left(17) ^ 0x7761_7665;
    if s == old { s.wrapping_add(1) } else { s }
}

#[cfg(test)]
mod tests;
