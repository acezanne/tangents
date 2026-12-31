//! Notes sent from canvas shapes to other tracks: the matrix's "notes" target (`What::Notes`),
//! which every track that plays notes has (canvas instruments, piano roll instruments, drum
//! tracks, whatever plays them: a built-in instrument, a kit, a plug-in, MIDI out).
//!
//! **What plays.** A shape with a row on a track's notes plays its notes there **as well as** on
//! its own instrument. They are the notes it renders: at its own instrument's scale and grid, with
//! their lengths, velocities, timing offsets and slides. The track plays them as its own: its
//! shuffle, time warp, variance, chord role, mute, solo and stop apply, not the shape's
//! instrument's (muting that one leaves them). A muted group's shapes send nothing, as they play
//! nothing. On a drum track a note finds its row as a played one does: the kit's own map, then
//! General MIDI's (`model::drum_take::row_for_note`); one with no row is not played.
//!
//! - A shape does not send to its own instrument (its notes play there already): such a row does
//!   nothing and says so.
//! - A modulation curve, which plays nothing itself, plays its notes where it is sent; so does a
//!   shape whose own notes are off (`Shape::silent`, set or moved by the matrix).
//! - A physics tangent as the source sends its ball's path.
//! - Only canvas shapes have notes: a row from a matrix curve or a controller does nothing.
//! - The row's switch and its removal count; its transformer, range and parts do not.
//!
//! **Where they are.** In the track's clip, in the layer a code pattern's notes are in (`studio`'s
//! generated one, see `pattern`): so they save, undo, play, bounce, go to MIDI out and are drawn as
//! a pattern's, read only. They are made again whenever the canvas renders, so they follow a shape
//! while it is dragged. A note where the track's pattern (or another shape) has one of the same
//! start and pitch is not doubled. On a piano roll part they play on the arrangement's time, not in
//! the part's window (`soundcraft_mix`'s `free_run`).
//!
//! **Wiring by pointing.** In pick mode (see `context`) the headers of these tracks and the canvas'
//! rows of its instruments are outlined and say "send notes"; a click makes the row.

use super::matrix::Missing;
use super::{Message, Tangents};
use crate::model::grid::Grid;
use crate::model::matrix::{Matrix, Source, Target, What};
use crate::model::notes::NoteKey;
use crate::model::project::ProjectFile;
use crate::model::settings::{self, Tracks};
use crate::model::shape_xf::{self, Automation};
use crate::model::shapes::Shape;
use crate::pattern::notes::Gen;
use crate::studio::{NudgeId, PATTERN_CHANNEL, Res, Studio, VELOCITY};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{button, container, space, stack, text};
use iced::{Element, Length};
use soundcraft_engine::model::TrackId;
use std::collections::{HashMap, HashSet};

/// What a header or a layer says in pick mode.
pub const SEND_NOTES: &str = "send notes";

/// The outline of a header or a layer row in pick mode (for the tests that click it in the window).
pub const SEND_ID: &str = "send.notes";

/// Why the engine does not set a "notes" target: the app writes the notes.
pub(super) const NOTES_TARGET: Missing = "notes";
/// Why a row on a track's notes plays nothing.
const NO_NOTES: Missing = "this track plays no notes";
const NOT_A_SHAPE: Missing = "only a canvas shape has notes";
const OWN: Missing = "its own instrument plays them already";

/// A shape sent to a track: the shape as it renders there.
#[derive(Clone, Debug)]
pub struct Send {
    pub shape: Shape,
    pub to: TrackId,
}

/// The shapes sent to tracks, with their transforms moving as the matrix has them.
#[derive(Clone, Debug, Default)]
pub struct Sends {
    list: Vec<Send>,
    auto: Automation,
}

/// A note a shape sends, as it is written on the track.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sent {
    key: NoteKey,
    velocity: u8,
    nudge: Option<f64>,
}

/// Whether track `t` plays notes: a canvas or piano roll instrument, or a drum track.
pub fn plays_notes(studio: &Studio, t: TrackId) -> bool {
    studio.is_drum_track(t) || studio.is_roll_track(t) || studio.instruments().iter().any(|i| i.track == t)
}

/// The shapes `source` sends the notes of, as it renders them (none: not a shape's, or gone;
/// several: linked copies, which share a tangent).
fn senders(source: &Source, shapes: &[Shape]) -> Vec<Shape> {
    let mut all: Vec<Shape> = match source {
        Source::Shape { index } => shapes.get(*index).cloned().into_iter().collect(),
        Source::Tangent { id } => crate::model::physics::carriers(shapes, *id).cloned().collect(),
        Source::Curve { .. } | Source::Control { .. } => Vec::new(),
    };
    for s in &mut all {
        // The tangent's ball plays: as if the shape's notes followed it.
        if let Source::Tangent { id } = source {
            s.tangents.iter_mut().for_each(|t| t.notes = t.id == *id);
        }
        s.mod_curve = false;
        s.silent = false;
    }
    all
}

/// Whether `source` is a shape whose own instrument is track `t`, which plays its notes already.
fn own(studio: &Studio, source: &Source, shapes: &[Shape], t: TrackId) -> bool {
    let shape = match source {
        Source::Shape { index } => shapes.get(*index),
        Source::Tangent { id } => crate::model::physics::find(shapes, *id).and_then(|(i, _)| shapes.get(i)),
        Source::Curve { .. } | Source::Control { .. } => None,
    };
    shape.filter(|s| !s.mod_curve).and_then(|s| studio.instruments().get(s.inst).copied()).is_some_and(|i| i.track == t)
}

impl Sends {
    /// What `m`'s rows send of `shapes`, the groups `muted` and `soloed`, their transforms as
    /// `auto` moves them.
    pub fn new(studio: &Studio, m: &Matrix, shapes: &[Shape], (muted, soloed): (&[u64], &[u64]), auto: &Automation) -> Sends {
        let mut list: Vec<Send> = Vec::new();
        for r in m.rows.iter().filter(|r| r.enabled) {
            for l in r.targets.iter().filter(|l| l.target.what == What::Notes) {
                let to = TrackId(l.target.track);
                if !plays_notes(studio, to) || own(studio, &r.source, shapes, to) {
                    continue;
                }
                let heard = senders(&r.source, shapes).into_iter().filter(|s| crate::model::group::audible(s, muted, soloed));
                list.extend(heard.map(|shape| Send { shape, to }));
            }
        }
        let mut auto = if list.is_empty() { Automation::new() } else { auto.clone() };
        // Its own instrument's notes on or off is not the sends'.
        let own = shape_xf::Field::Notes.index();
        for m in auto.values_mut() {
            std::iter::once(&mut m.fields).chain(m.later.iter_mut().map(|(_, f)| f)).for_each(|f| f[own] = None);
        }
        Sends { list, auto }
    }

    /// The sends of a project as its file has them.
    pub fn of_file(studio: &Studio, meta: &ProjectFile) -> Sends {
        Sends::new(studio, &meta.matrix, &meta.shapes, (&meta.group_muted, &meta.group_soloed), &Automation::new())
    }

    /// The shapes sent to track `t`.
    pub fn to(&self, t: TrackId) -> impl Iterator<Item = &Shape> {
        self.list.iter().filter(move |s| s.to == t).map(|s| &s.shape)
    }

    /// Whether a shape is sent to track `t`.
    pub fn reach(&self, t: TrackId) -> bool {
        self.to(t).next().is_some()
    }

    /// The notes sent to track `t`, each start and pitch once.
    fn notes(&self, studio: &Studio, g: Grid, tracks: &Tracks, t: TrackId) -> Vec<Sent> {
        let map = studio.is_drum_track(t).then(|| studio.drum_map_of(t));
        let mut seen: HashSet<(i64, u8)> = HashSet::new();
        let mut out = Vec::new();
        for s in self.to(t) {
            let own = s.nudge_ms.map(f64::from).and_then(soundcraft_mix::timing::kept_ms);
            let apart = super::canvas::note_nudges(studio, s, g, tracks, &self.auto);
            for (key, velocity) in self.rendered(studio, s, g, tracks) {
                let pitch = match map {
                    Some(m) => crate::model::drum_take::row_for_note(m, key.pitch).map(|row| m.note(row)),
                    None => Some(key.pitch),
                };
                let Some(pitch) = pitch.filter(|p| seen.insert((key.start, *p))) else { continue };
                out.push(Sent { key: NoteKey { pitch, ..key }, velocity, nudge: apart.get(&key.start).copied().or(own) });
            }
        }
        out
    }

    /// The notes shape `s` renders, with their velocities: the shape's own, else those its
    /// instrument's detail sets note by note (see `canvas::set_detail_velocities`).
    fn rendered(&self, studio: &Studio, s: &Shape, g: Grid, tracks: &Tracks) -> Vec<(NoteKey, u8)> {
        let notes = super::canvas::shape_notes(studio, s, g, tracks, &self.auto);
        if s.velocity.is_some_and(|v| v != VELOCITY) || self.auto.get(&s.id).is_some_and(|m| m.drives(shape_xf::Field::Velocity)) {
            return notes;
        }
        let detail = studio.instruments().get(s.inst).and_then(|i| settings::of(tracks, i.track.0).detail);
        let set: HashMap<NoteKey, u8> = detail.iter().flat_map(|d| d.0.iter().map(|x| (x.key(), x.velocity()))).collect();
        notes.into_iter().map(|(k, v)| (k, set.get(&k).copied().unwrap_or(v))).collect()
    }

    /// The notes sent to track `t` put to its pattern's, `gens`, in each of its `passes`.
    pub fn add(&self, studio: &Studio, (g, tracks): (Grid, &Tracks), t: TrackId, gens: &mut Vec<Gen>, passes: u32) {
        if !self.reach(t) {
            return;
        }
        let total = studio.total_ticks();
        let have: HashSet<(i64, u8)> = gens.iter().map(|x| (x.start, x.pitch)).collect();
        for n in self.notes(studio, g, tracks, t) {
            let at = (0..i64::from(passes.max(1))).map(|k| n.key.start + k * total);
            let new = at.filter(|start| !have.contains(&(*start, n.key.pitch)));
            gens.extend(new.map(|start| Gen { start, length: n.key.length, pitch: n.key.pitch, velocity: n.velocity, verbatim: false, var: 0 }));
        }
    }

    /// The timing offsets of the notes sent to track `t`, in each of its `passes`.
    fn nudges(&self, studio: &Studio, (g, tracks): (Grid, &Tracks), t: TrackId, passes: u32) -> HashMap<NudgeId, f64> {
        let total = studio.total_ticks();
        let notes = if self.reach(t) { self.notes(studio, g, tracks, t) } else { Vec::new() };
        let each = notes.iter().filter_map(|n| Some((n.key, n.nudge?)));
        each.flat_map(|(k, ms)| (0..i64::from(passes.max(1))).map(move |p| ((PATTERN_CHANNEL, k.start + p * total, k.pitch), ms))).collect()
    }

    /// Within gesture `key`: the offsets of the notes sent (see [`super::canvas::put_nudges`]) on
    /// every track of `made`, just written.
    pub fn put_nudges(&self, studio: &mut Studio, key: &str, at: (Grid, &Tracks), made: &[super::pattern::Made]) -> Res<()> {
        for (t, clip, gens, passes) in made {
            let mut want = self.nudges(studio, at, *t, *passes);
            want.retain(|(_, start, pitch), _| gens.iter().any(|x| (x.start, x.pitch) == (*start, *pitch)));
            super::canvas::put_nudges(studio, key, *clip, PATTERN_CHANNEL, &want)?;
        }
        Ok(())
    }
}

impl Tangents {
    /// What the matrix sends now, the shapes' transforms moving as `auto` has them.
    pub(super) fn sends(&self, auto: &Automation) -> Sends {
        let m = &self.projects.meta;
        Sends::new(&self.studio, &m.matrix, &self.canvas.shapes, (&m.group_muted, &m.group_soloed), auto)
    }

    /// The rows on tracks' notes that are on (what a change of the matrix is compared by).
    pub(super) fn send_rows(&self) -> Vec<(Source, u64)> {
        let rows = self.projects.meta.matrix.rows.iter().filter(|r| r.enabled);
        rows.flat_map(|r| r.targets.iter().filter(|l| l.target.what == What::Notes).map(|l| (r.source.clone(), l.target.track))).collect()
    }

    /// Why a "notes" target on track `t` plays nothing (None: it can).
    pub(super) fn notes_status(&self, t: u64) -> Option<Missing> {
        let t = TrackId(t);
        if self.studio.engine.session().track(t).is_none() {
            return Some("track gone");
        }
        (!plays_notes(&self.studio, t)).then_some(NO_NOTES)
    }

    /// Why a row from `source` to track `t`'s notes plays nothing (None: it does).
    pub(super) fn send_status(&self, source: &Source, t: u64) -> Option<Missing> {
        if matches!(source, Source::Curve { .. } | Source::Control { .. }) {
            return Some(NOT_A_SHAPE);
        }
        self.notes_status(t).or_else(|| own(&self.studio, source, &self.canvas.shapes, TrackId(t)).then_some(OWN))
    }

    /// What pick mode would send the notes of: the shape picked for, or the physics tangent; a
    /// tangent the shape's notes follow, with no targets of its own yet, is the shape itself.
    fn pick_sender(&self) -> Option<Source> {
        // (A sensor aimed has no notes to send: see `sensors`.)
        let index = self.ctx.picking.filter(|i| *i != super::sensors::NO_SHAPE)?;
        let apart = self.phys.picking.filter(|id| crate::model::physics::find(&self.canvas.shapes, *id).is_some_and(|(_, t)| !t.notes || self.derivative_targets(t.id).next().is_some()));
        Some(apart.map_or(Source::Shape { index }, |id| Source::Tangent { id }))
    }

    /// Whether pick mode offers track `t`'s notes (its header is outlined).
    pub(super) fn pick_sends_to(&self, t: TrackId) -> bool {
        self.ctx.axes.is_empty() && self.pick_sender().is_some_and(|s| self.send_status(&s, t.0).is_none())
    }

    /// A track's header or layer clicked in pick mode: the shape's notes sent there, a matrix row,
    /// one undo step; pick mode ends. (A row there already is switched on.)
    pub(super) fn pick_send(&mut self, t: u64) {
        let Some(source) = self.pick_sender().filter(|_| self.pick_sends_to(TrackId(t))) else { return };
        self.ctx.picking = None;
        let target = Target { track: t, what: What::Notes };
        if let Source::Tangent { .. } = source {
            self.connect_tangent(vec![target]);
        } else {
            self.phys.picking = None;
            let mut full = false;
            self.edit_matrix("send-notes", |m| {
                match m.rows.iter_mut().find(|r| r.source == source && r.targets.iter().any(|l| l.target == target)) {
                    Some(r) => r.enabled = true,
                    None => full = m.add_row(source.clone(), vec![target]).is_none(),
                }
            });
            if full {
                self.report(Err(format!("{} matrix rows at most", crate::model::matrix::MAX_ROWS)));
                return;
            }
        }
        self.show_sent(TrackId(t));
        let name = self.studio.engine.session().track(TrackId(t)).map_or_else(String::new, |x| x.name.to_lowercase());
        // A drum track has only so many pitches: say so when the shape is on none of them.
        let sends = self.sends(&self.canvas.auto);
        let silent =
            self.studio.is_drum_track(TrackId(t)) && sends.notes(&self.studio, self.view.grid, &self.projects.meta.tracks, TrackId(t)).is_empty();
        let words = if silent {
            format!("sent to {name}, but none of its notes is on a drum: move it lower or higher")
        } else {
            format!("notes sent to {name}")
        };
        self.say_lit(words, vec![super::lit::Mark::Track(t)], Vec::new());
    }

    /// An empty piano roll lane shows the pitches just sent to it.
    fn show_sent(&mut self, t: TrackId) {
        let Some(clip) = self.studio.roll_tracks().into_iter().find(|r| r.track == t).map(|r| r.clip) else { return };
        if self.studio.notes_of(clip).is_empty() {
            // (What was just made is read after the message otherwise.)
            self.read_patterns();
            self.lane_control(t, crate::ui::piano_roll::LaneControl::Fit);
        }
    }

    /// `e`, track `t`'s header or layer row (none: neither), with pick mode's outline over it where
    /// the shape's notes can be sent there: a click sends them. `words`: it says so itself (a layer
    /// row has the words in its line). Always the same widgets.
    pub(super) fn sendable<'a>(&self, t: Option<TrackId>, e: Element<'a, Message>, words: bool) -> Element<'a, Message> {
        let size = e.as_widget().size();
        let over: Element<'a, Message> = match t.filter(|t| self.pick_sends_to(*t)) {
            Some(t) => {
                let chip = words.then(|| {
                    let words = text(SEND_NOTES).type_size(theme::CAPTION).color(theme::text()).wrapping(text::Wrapping::None);
                    container(words).padding([2, 8]).style(|_: &iced::Theme| container::Style {
                        background: Some(theme::background().into()),
                        border: iced::Border { color: theme::fade(theme::accent(), 0.7), width: 1.0, radius: 4.0.into() },
                        ..container::Style::default()
                    })
                });
                let b = button(container(iced::widget::Row::new().push(chip)).center(Length::Fill))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(0)
                    .style(send_box)
                    .on_press(Message::Ctx(super::context::CtxMsg::SendNotes(t.0)));
                // (A right click on it ends pick mode, as anywhere.)
                super::context::object(container(b).id(iced::advanced::widget::Id::new(SEND_ID)))
            }
            None => space().into(),
        };
        stack![e, over].width(size.width).height(size.height).into()
    }
}

/// The outline over a header or a layer row in pick mode: what is under it stays readable.
fn send_box(_: &iced::Theme, status: button::Status) -> button::Style {
    let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(theme::fade(theme::accent(), if hot { 0.22 } else { 0.08 }).into()),
        text_color: theme::text(),
        border: iced::Border { color: theme::fade(theme::accent(), if hot { 1.0 } else { 0.7 }), width: 1.0, radius: 4.0.into() },
        ..button::Style::default()
    }
}

/// Screenshots (see `look`): `send-pick` (pick mode for the canvas' first shape),
/// `send-to:<drums|roll|n>` (its header, or canvas instrument n's layer, clicked in it).
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    let pick = |app: &mut Tangents| {
        let _ = app.update(Message::Ctx(super::context::CtxMsg::AddTarget(0)));
        app.ctx.picking.is_some()
    };
    if name == "send-pick" {
        return Some(pick(app));
    }
    let to = name.strip_prefix("send-to:")?;
    let t = match to {
        "drums" => Some(app.studio.base_drums),
        "roll" => app.studio.roll_tracks().first().map(|r| r.track),
        n => n.parse::<usize>().ok().and_then(|n| app.studio.instruments().get(n).map(|i| i.track)),
    };
    let Some(t) = t.filter(|_| pick(app)) else { return Some(false) };
    let _ = app.update(Message::Ctx(super::context::CtxMsg::SendNotes(t.0)));
    Some(!app.send_rows().is_empty())
}

#[cfg(test)]
mod tests;
