//! The chord panel's "parts & structures" (the other side of its tabs, see `chord_panel`): the
//! song parts, the progression rows and the structures, to play, edit and put together.
//!
//! The rows and the structures are the chord sheet's own (`super_view`, `super_structures`: the
//! same widgets on the same state, so an edit in one place shows in the other). A song part is
//! drawn and edited as a row is, a gap in it (the chords off) an empty block; under the hood it
//! stays what it is, changes at their beats, each chord in the key it was captured in
//! ([`Tangents::part_as_row`], [`Tangents::part_edit`]). A chord is dragged in from the matrix or
//! the scratchpad, or from one row or part to another, its length and transition kept. A part
//! keeps one chord at the least.
//!
//! **A click on a chord** here sounds it and picks it ([`Picked`]): the transition block then
//! shows and sets how that one comes in (`model::chord_params::Own`), until another click or the
//! block's ✕ lets go. With "apply globally" on the block is the project's whatever is picked.
//! What a chord has the same as the project follows the project. Where automation moves a
//! setting, it does so for every chord.
//!
//! **Automation.** A part matrix rows are tied to (`model::matrix::Row::parts`) has a small curve
//! with their number; a click lists them under it, each with its switch and the parts it plays in.

use super::chord_panel::PanelMsg;
use super::chords::ChordMsg;
use super::matrix_window::MatrixMsg;
use super::sections::SectionMsg;
use super::super_matrix::{Assembled, From, NAME_ID, Over, SuperMsg};
use super::super_structures::StructureMsg;
use super::super_view::{RowRoom, here, per_beat, tip};
use super::{Message, Tangents, keys};
use crate::model::chord_params::{Own, Set};
use crate::model::chords::{Abs, Field, Pick};
use crate::model::matrix::Row as MatrixRow;
use crate::model::progressions::{self, Block, Progression};
use crate::model::sections::{Section, Sounding};
use crate::model::structures::{Line, PartRef};
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::{self, caption};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::tooltip::Position;
use iced::widget::{Column, button, column, container, row, space, text};
use iced::{Alignment, Element, Length, Padding, Point, Size, Task};

/// A caption's line, the gaps between rows and between the groups, a line of the automation's
/// list.
const HEAD_H: f32 = 24.0;
const GAP: f32 = 4.0;
const GROUP_GAP: f32 = 8.0;
const AUTO_H: f32 = 20.0;
/// How far the automation's list is set in.
const AUTO_IN: f32 = 14.0;

/// A chord picked: the row or part it is in, its place, and the chord (another one there: it is
/// picked no more).
#[derive(Clone, Debug, PartialEq)]
pub struct Picked {
    pub part: PartRef,
    pub i: usize,
    chord: Abs,
}

fn msg(m: PanelMsg) -> Message {
    Message::Chords(ChordMsg::Panel(m))
}

/// A row's message, from the panel.
fn in_panel(m: Message) -> Message {
    match here(m) {
        Message::Super(m) => Message::Super(SuperMsg::InPanel(Box::new(m))),
        m => m,
    }
}

/// Chord `a` put before place `to` of a part's blocks: in the key of the one before it.
fn sound_in(blocks: &[(Sounding, f64)], to: usize, a: Abs, own: Option<Own>) -> Sounding {
    let (root, mode) = blocks.get(to.saturating_sub(1)).or(blocks.last()).map_or((0, "major".into()), |b| (b.0.root, b.0.mode.clone()));
    Sounding { pick: Some(Pick::of_abs(a)), root, mode, own }
}

/// Part `id` of `parts` with its blocks changed by `f`.
fn edit_blocks(parts: &mut [Section], id: u64, f: impl FnOnce(&mut Vec<(Sounding, f64)>)) {
    if let Some(s) = parts.iter_mut().find(|s| s.id == id) {
        let mut blocks = s.blocks();
        f(&mut blocks);
        s.set_blocks(&blocks);
    }
}

/// `at`'s chord comes in as `own` says.
fn set_own_in(parts: &mut [Section], rows: &mut [Progression], at: &Picked, own: Option<Own>) {
    match at.part {
        PartRef::Part(id) => edit_blocks(parts, id, |b| {
            if let Some(b) = b.get_mut(at.i) {
                b.0.own = own;
            }
        }),
        PartRef::Row(id) => {
            if let Some(b) = rows.iter_mut().find(|r| r.id == id).and_then(|r| r.blocks.get_mut(at.i)) {
                b.own = own;
            }
        }
    }
}

impl Tangents {
    // ---- a song part as a row ----------------------------------------------------------------

    /// Song part `id` as a row: its chords as voiced in their keys, a rest where they are off.
    pub(super) fn part_as_row(&self, id: u64) -> Option<Progression> {
        let meta = self.super_meta();
        let s = meta.sections.iter().find(|s| s.id == id)?;
        let chord = |s: &Sounding| s.pick.as_ref().and_then(|p| p.absolute(s.root, &s.mode, meta.chords.voicing)).unwrap_or_else(Abs::rest);
        let blocks = s.segments().into_iter().map(|(a, b, s)| Block { chord: chord(s), beats: b - a, own: s.own }).collect();
        Some(Progression { id, name: s.name.clone(), blocks })
    }

    /// The stretches of `part` without a chord as their keys, by place: in words and their root's
    /// colour (nothing: a gap, a chord, or a row's).
    pub(super) fn part_keys(&self, part: PartRef) -> Vec<Option<(String, iced::Color)>> {
        let PartRef::Part(id) = part else { return Vec::new() };
        let Some(s) = self.super_meta().sections.iter().find(|s| s.id == id).filter(|s| self.part_keyed(s)) else { return Vec::new() };
        let key = |s: &Sounding| self.stretch_ink(s, true).filter(|_| s.pick.is_none()).map(|c| (super::sections::key_words(s.key()), c));
        s.segments().into_iter().map(|(_, _, s)| key(s)).collect()
    }

    fn row_of(&self, part: PartRef) -> Option<Progression> {
        match part {
            PartRef::Row(id) => self.super_row(id).cloned(),
            PartRef::Part(id) => self.part_as_row(id),
        }
    }

    /// Song part `id`'s blocks changed by `f`: one undo step `label`.
    pub(super) fn part_edit(&mut self, label: &str, id: u64, f: impl FnOnce(&mut Vec<(Sounding, f64)>)) {
        self.super_change(label, |s| edit_blocks(&mut s.parts, id, f));
    }

    /// Chord `a`, `beats` long, before place `to` of song part `id`.
    pub(super) fn part_put(&mut self, id: u64, to: usize, a: Abs, beats: f64) {
        self.part_edit("part chord", id, |b| b.insert(to.min(b.len()), (sound_in(b, to, a, None), beats)));
    }

    /// `src` dropped at `over`, one of them a song part's: a chord of a row or a part moves over
    /// with its length and its transition (the last one of a part stays there too), others are a
    /// bar long.
    pub(super) fn part_drop(&mut self, src: &From, over: Over) {
        if let (From::Step(id, i), Over::Part(to_id, to)) = (src, over)
            && *id == to_id
        {
            let i = *i;
            self.part_edit("part order", to_id, |b| {
                if i < b.len() {
                    let one = b.remove(i);
                    b.insert(if to > i { to - 1 } else { to }.min(b.len()), one);
                }
            });
            return;
        }
        let chord = self.super_chord(src);
        let (_, _, bar) = self.super_time();
        let meta = self.super_meta();
        let (sound, beats, own) = match src {
            From::Step(id, i) => match meta.sections.iter().find(|s| s.id == *id).and_then(|s| s.blocks().get(*i).cloned()) {
                Some((s, beats)) => (Some(s.clone()), beats, s.own),
                None => return,
            },
            From::Block(id, i) => match self.super_row(*id).and_then(|r| r.blocks.get(*i)) {
                Some(b) => (None, b.beats, b.own),
                None => return,
            },
            _ => (None, bar, None),
        };
        let took = |s: &mut Assembled| match src {
            From::Step(id, i) => edit_blocks(&mut s.parts, *id, |b| {
                b.remove(*i);
            }),
            From::Block(id, i) => {
                if let Some(r) = s.rows.iter_mut().find(|r| r.id == *id) {
                    r.blocks.remove(*i);
                }
            }
            _ => {}
        };
        match (over, chord) {
            (Over::Pad(to), Some(a)) => self.super_add(a, Some(to)),
            (Over::Part(id, to), chord) => self.super_change("part chord", |s| {
                edit_blocks(&mut s.parts, id, |b| {
                    let Some(sound) = sound.or_else(|| chord.map(|a| sound_in(b, to, a, own))) else { return };
                    b.insert(to.min(b.len()), (sound, beats));
                });
                took(s);
            }),
            (Over::Row(id, to), Some(chord)) => self.super_change("progression chord", |s| {
                if s.rows.is_empty() {
                    s.rows.push(progressions::new_row(&[]));
                }
                if let Some(r) = s.rows.iter_mut().find(|r| r.id == id) {
                    r.blocks.insert(to.min(r.blocks.len()), Block { chord, beats, own });
                    took(s);
                }
            }),
            // (A gap has no place among the scratchpad's chords or in a row.)
            _ => {}
        }
    }

    // ---- the chord picked ------------------------------------------------------------------

    /// The chord picked, while it is there, and its own transition.
    fn picked_chord(&self) -> Option<(&Picked, Option<Own>)> {
        let p = self.chords.panel.picked.as_ref().filter(|_| !self.super_in_room() && !self.room_scoped())?;
        let b = self.row_of(p.part)?.blocks.get(p.i).filter(|b| b.chord == p.chord)?.own;
        Some((p, b))
    }

    /// The same while the transition block is its (the project's settings do not hold
    /// everywhere).
    pub(super) fn picked_open(&self) -> Option<(&Picked, Option<Own>)> {
        self.picked_chord().filter(|_| !self.projects.meta.chords.everywhere)
    }

    pub(super) fn is_picked(&self, part: PartRef, i: usize) -> bool {
        self.chords.panel.picked.as_ref().is_some_and(|p| p.part == part && p.i == i) && self.picked_chord().is_some()
    }

    /// The settings the transition block shows and sets: those of the chord picked, else the
    /// project's.
    pub(super) fn shown_field(&self) -> Field {
        let field = &self.projects.meta.chords;
        self.picked_open().and_then(|p| p.1).map_or_else(|| field.clone(), |own| own.onto(field))
    }

    /// The same as moved now.
    pub(super) fn shown_set(&self) -> Set {
        let own = Set::of(&self.shown_field());
        if self.room_scoped() { own } else { self.chords.over.on(own) }
    }

    /// A chord of a row or a part clicked: picked, or let go.
    pub(super) fn pick_chord(&mut self, s: &From) {
        let (part, i) = match s {
            From::Block(id, i) => (PartRef::Row(*id), *i),
            From::Step(id, i) => (PartRef::Part(*id), *i),
            _ => return,
        };
        let was = self.is_picked(part, i);
        let chord = self.row_of(part).and_then(|r| r.blocks.into_iter().nth(i)).filter(|_| !was && !self.super_in_room());
        self.chords.panel.picked = chord.map(|b| Picked { part, i, chord: b.chord });
    }

    /// The chord picked comes in as `own` says (the same as the project's: as that does), one
    /// undo step.
    pub(super) fn put_own(&mut self, own: Own) {
        let Some(at) = self.picked_open().map(|p| p.0.clone()) else { return };
        let own = (own != Own::of(&self.projects.meta.chords)).then_some(own);
        self.super_change("chord transition", |s| set_own_in(&mut s.parts, &mut s.rows, &at, own));
    }

    /// The same within a gesture (the caller marks it).
    pub(super) fn set_own(&mut self, own: Own) {
        let Some(at) = self.picked_open().map(|p| p.0.clone()) else { return };
        let own = (own != Own::of(&self.projects.meta.chords)).then_some(own);
        let (mut parts, mut rows) = (self.projects.meta.sections.clone(), self.projects.meta.progressions.clone());
        set_own_in(&mut parts, &mut rows, &at, own);
        self.projects.set_sections(parts);
        self.projects.set_progressions(rows);
    }

    /// What the transition block is of, beside its caption: the chord picked and a ✕ to let go.
    pub(super) fn picked_words(&self) -> Element<'_, Message> {
        let quiet = |s: String, c| text(s).type_size(theme::CAPTION).color(c).wrapping(text::Wrapping::None);
        let Some((p, own)) = self.picked_open() else { return quiet(String::new(), theme::text_faint()).into() };
        let name = self.row_of(p.part).map(|r| r.name).unwrap_or_default();
        let (root, mode) = self.super_key();
        let key = self.part_keys(p.part).into_iter().nth(p.i).flatten();
        let chord = if p.chord.is_rest() { key.map_or_else(|| "off".into(), |k| k.0) } else { p.chord.name_in(root, &mode) };
        let words = quiet(format!("{name} · {} {chord}", p.i + 1), if own.is_some() { theme::text() } else { theme::text_dim() });
        let off = button(container(icon(Icon::Reset, 8.0, theme::text_dim())).center(Length::Fill))
            .width(14)
            .height(14)
            .padding(0)
            .style(theme::icon_button(false))
            .on_press(msg(PanelMsg::Unpick));
        let why = "how this chord comes in; set as the project is, it follows the project";
        row![tip(words, why, Position::Top), tip(off, "back to the project's settings", Position::Top)].spacing(4).align_y(Alignment::Center).into()
    }

    // ---- messages --------------------------------------------------------------------------

    /// A row's message from the panel.
    pub(super) fn super_in_panel(&mut self, m: SuperMsg) -> Task<Message> {
        match m {
            SuperMsg::Click(s @ (From::Block(..) | From::Step(..))) => {
                let u = &mut self.super_ui;
                if u.dragging || u.press.as_ref() != Some(&s) {
                    return Task::none();
                }
                (u.press, u.in_panel) = (None, false);
                if let Some(a) = self.super_chord(&s) {
                    self.super_ui.last = Some(a.clone());
                    self.chord_preview(&a);
                }
                self.pick_chord(&s);
                Task::none()
            }
            SuperMsg::Press(_) | SuperMsg::Edge(..) | SuperMsg::StepEdge(..) => {
                let task = self.super_msg(m);
                self.super_ui.in_panel = true;
                task
            }
            SuperMsg::Rename(_) | SuperMsg::Structure(StructureMsg::Rename(_)) => {
                let _ = self.super_msg(m);
                keys::select_all_in(keys::MAIN_ROOT, NAME_ID)
            }
            m => self.super_msg(m),
        }
    }

    /// The pointer over the panel, with a chord or an edge held.
    pub(super) fn super_panel_move(&mut self, at: Point) {
        if self.super_ui.in_panel {
            self.super_ui.mods = self.rolls_ui.keys.mods;
            self.super_move(at);
        }
    }

    /// The button up: what is held drops in a row, a part or the scratchpad.
    pub(super) fn super_panel_release(&mut self) {
        let pad = self.chords.panel.drop_at.take();
        let u = &mut self.super_ui;
        u.in_panel = false;
        if u.dragging && u.over.is_none() {
            u.over = pad.map(Over::Pad);
        }
        self.super_release();
    }

    /// The chord or the item dragged here, under the pointer (else nothing).
    pub(super) fn panel_ghost(&self) -> Element<'_, Message> {
        let u = &self.super_ui;
        match (u.press.as_ref().filter(|_| u.in_panel && u.dragging), u.at) {
            (Some(From::Item(..)), Some(at)) => self.item_ghost(at),
            (Some(s), Some(at)) => {
                let a = self.super_chord(s);
                let b = a.map_or_else(|| space().into(), |a| self.super_block(&a, (62.0, 26.0), true, true));
                iced::widget::pin(b).x(at.x - 31.0).y(at.y - 13.0).into()
            }
            _ => iced::widget::pin(space()).into(),
        }
    }

    /// Whether a chord held here is dragged (the scratchpad takes it too).
    pub(super) fn panel_chord_dragged(&self) -> bool {
        let u = &self.super_ui;
        u.in_panel && u.dragging && !matches!(u.press, Some(From::Item(..)))
    }

    /// Escape: a drag, a name being typed or the list of parts is let go. Whether there was one.
    pub(super) fn panel_parts_escape(&mut self) -> bool {
        let u = &mut self.super_ui;
        if u.in_panel {
            (u.press, u.edge, u.over) = (None, None, None);
            (u.dragging, u.in_panel) = (false, false);
            return true;
        }
        self.chords.panel.parts_tab && (u.renaming.take().is_some() | u.adding.take().is_some())
    }

    /// The tab for screenshots: two song parts (rows of the matrix tied to the first), two
    /// progression rows and two structures.
    pub(super) fn look_parts(&mut self) {
        use crate::model::matrix::{Source, Target, What};
        use crate::model::movement;
        use crate::model::sections::Step;
        self.chords.panel.parts_tab = true;
        let cell = |a: &Tangents, d: usize| a.cell_abs(d, crate::model::chords::Kind::Triad);
        let sound = |a: &Tangents, d: Option<usize>| Sounding {
            pick: d.and_then(|d| cell(a, d)).map(Pick::of_abs),
            root: 0,
            mode: "major".into(),
            own: None,
        };
        let part = |a: &Tangents, id: u64, name: &str, beats: f64, steps: &[(f64, Option<usize>)]| Section {
            id,
            name: name.into(),
            beats,
            steps: steps.iter().map(|(at, d)| Step { at: *at, sound: sound(a, *d) }).collect(),
        };
        let parts = vec![
            part(self, 1, "A", 16.0, &[(0.0, Some(0)), (4.0, Some(4)), (8.0, Some(5)), (12.0, Some(3))]),
            part(self, 2, "B", 8.0, &[(0.0, Some(1)), (4.0, None), (6.0, Some(4))]),
        ];
        let mut rows = Vec::new();
        for degrees in [[0, 5, 3, 4], [5, 3, 0, 4]] {
            let mut row = progressions::new_row(&rows);
            degrees.iter().filter_map(|d| cell(self, *d)).for_each(|a| row.insert(usize::MAX, a, 4.0));
            rows.push(row);
        }
        self.super_change("look", |s| (s.parts, s.rows) = (parts, rows));
        for items in [&[(PartRef::Part(1), 2), (PartRef::Part(2), 1)][..], &[(PartRef::Row(1), 1), (PartRef::Part(1), 1), (PartRef::Row(2), 2)]] {
            self.super_change("look", |s| {
                let mut new = crate::model::structures::new_structure(&s.structures);
                new.items = items.iter().map(|&(part, times)| crate::model::structures::Item { part, times }).collect();
                s.structures.push(new);
            });
        }
        let track = self.studio.synth.0;
        self.edit_matrix("look", |m| {
            for (what, parts) in [(What::Volume, vec![1]), (What::Pan, vec![1, 2])] {
                let c = m.add_curve();
                if let (Some(c), Some(s)) = (m.curve_mut(c), movement::stroke(&[(0.0, 0.2), (1.0, 0.8)])) {
                    c.strokes = vec![s];
                }
                if let Some(r) = m.add_row(Source::Curve { id: c }, vec![Target { track, what }]).and_then(|id| m.row_mut(id)) {
                    r.parts = parts;
                }
            }
        });
    }

    /// For screenshots: a part in the project's key, one of two others, a structure of both, and a
    /// modulation chosen.
    pub(super) fn look_keyed(&mut self) {
        let ids: Vec<u64> = [&[(0, "major")][..], &[(9, "major"), (3, "harmonic minor")]]
            .into_iter()
            .map(|keys| {
                let step = |(i, (root, mode)): (usize, &(u8, &str))| crate::model::sections::Step {
                    at: i as f64 * 8.0,
                    sound: Sounding { pick: None, root: *root, mode: (*mode).into(), own: None },
                };
                self.new_part(keys.len() as f64 * 8.0, keys.iter().enumerate().map(step).collect()).0
            })
            .collect();
        self.super_change("look", |s| {
            let mut new = crate::model::structures::new_structure(&s.structures);
            new.items = ids.iter().map(|id| crate::model::structures::Item { part: PartRef::Part(*id), times: 1 }).collect();
            s.structures.push(new);
        });
        let _ = self.update(Message::Chords(ChordMsg::Pick(None)));
        let _ = self.update(Message::Chords(ChordMsg::Modulate(Some((9, "major".into())))));
    }

    // ---- the view --------------------------------------------------------------------------

    /// The matrix rows tied to part `id`.
    fn tied_to(&self, id: u64) -> impl Iterator<Item = &MatrixRow> {
        self.projects.meta.matrix.rows.iter().filter(move |r| r.parts.contains(&id))
    }

    /// The chips of the parts there are on lines `w` wide: "all", then each by its id.
    fn part_chips(&self, w: f32) -> Vec<Vec<(String, Option<u64>)>> {
        let chips = self.projects.meta.sections.iter().map(|s| (s.name.clone(), Some(s.id)));
        let mut lines: Vec<Vec<_>> = vec![Vec::new()];
        let mut used = 0.0;
        for c in std::iter::once(("all".to_string(), None)).chain(chips) {
            let one = theme::text_w(&c.0, theme::CAPTION) + 14.0;
            if used > 0.0 && used + one > w {
                lines.push(Vec::new());
                used = 0.0;
            }
            used += one;
            if let Some(l) = lines.last_mut() {
                l.push(c);
            }
        }
        lines
    }

    /// The part whose automation is listed, while it has any.
    fn auto_listed(&self, id: u64) -> bool {
        self.chords.panel.auto_open == Some(id) && self.tied_to(id).next().is_some()
    }

    /// How high it all is `w` wide.
    pub(super) fn parts_h(&self, w: f32) -> f32 {
        let room = RowRoom::panel(w);
        let meta = &self.projects.meta;
        let line = room.h() + GAP;
        let rows = meta.sections.len() + meta.progressions.len().max(1) + meta.structures.len();
        let chips = self.part_chips(w - AUTO_IN).len() as f32;
        let auto = |id: u64| self.tied_to(id).count() as f32 * (AUTO_H * (1.0 + chips) + GAP) + GAP;
        let auto: f32 = meta.sections.iter().filter(|s| self.auto_listed(s.id)).map(|s| auto(s.id)).sum();
        2.0 * HEAD_H + rows as f32 * line + auto + GROUP_GAP
    }

    /// The parts, the rows and the structures in `size` (it scrolls where they are higher).
    pub(super) fn panel_parts(&self, size: Size) -> Element<'_, Message> {
        let scrolls = self.parts_h(size.width) > size.height + 0.5;
        let w = size.width - if scrolls { theme::SCROLL_GUTTER } else { 0.0 };
        let room = RowRoom::panel(w);
        let parts: Vec<Progression> = self.projects.meta.sections.iter().filter_map(|s| self.part_as_row(s.id)).collect();
        let rows = self.super_rows();
        let (_, _, bar) = self.super_time();
        // One scale for all of them, kept while an edge is held.
        let all: Vec<Progression> = parts.iter().chain(&rows).cloned().collect();
        let scale = self.super_ui.edge.as_ref().map_or_else(|| per_beat(&all, room.lane, bar), |e| e.per_beat);
        let add = tip(
            controls::action("+ row", Some(Message::Super(SuperMsg::AddRow))),
            "a progression row: chords tried out, → makes a song part of them",
            Position::Top,
        );
        let key = self.hand_key();
        let new = tip(
            controls::action("+ part", Some(Message::Section(SectionMsg::New))),
            format!("a song part as long as the arrangement, in {}{}", super::sections::key_words((key.0, &key.1)), if self.projects.meta.chords.pick.is_some() { " with the chord chosen" } else { "" }),
            Position::Top,
        );
        let head = row![caption("parts"), space().width(Length::Fill), new, space().width(4), add].align_y(Alignment::Center).height(HEAD_H);
        let mut col = column![head].spacing(GAP);
        for p in parts {
            let id = p.id;
            col = col.push(self.panel_part(p, room, scale));
            if self.auto_listed(id) {
                col = col.push(self.part_automation(id, w));
            }
        }
        for r in rows {
            col = col.push(self.super_progression(r, room, scale));
        }
        let body = Element::from(column![col, self.structures_in(room)].spacing(GROUP_GAP)).map(in_panel);
        let body = container(body).padding(Padding { right: size.width - w, ..Padding::ZERO });
        theme::scroll(body).width(size.width).height(size.height).into()
    }

    /// A song part: played as from the lane, edited as a row.
    fn panel_part(&self, p: Progression, room: RowRoom, scale: f32) -> Element<'_, Message> {
        let id = p.id;
        let on = self.part_playing() == Some(id);
        let at = self.sections.play.as_ref().filter(|p| !p.preview && p.now.id == Some(id)).map(|p| p.now.run.phase(p.beat));
        let play = if on { SectionMsg::Cancel } else { SectionMsg::Play(id) };
        let play = menu::icon_button(if on { Icon::Pause } else { Icon::Play }, 12.0, Some(Message::Section(play)), on);
        let play = tip(play, "play this song part round and round, as in the chord lane", Position::Top);
        let name = self.super_name(Line::Part(id), &p.name, on, SuperMsg::RenamePart(id), room.name);
        let n = self.tied_to(id).count();
        let curve: Element<'_, Message> = if n == 0 {
            space().width(0).into()
        } else {
            let open = self.auto_listed(id);
            let ink = if open { theme::text() } else { theme::text_dim() };
            let face = row![icon(Icon::Curve, 13.0, ink), text(n.to_string()).type_size(theme::CAPTION).color(ink)].spacing(2);
            let b = button(face.align_y(Alignment::Center)).padding([4, 4]).style(theme::icon_button(open)).on_press(msg(PanelMsg::Automation(id)));
            tip(b, "the automation tied to this part", Position::Top)
        };
        let trash = menu::icon_button(Icon::Trash, 12.0, Some(Message::Section(SectionMsg::Delete(id))), false);
        let trash = tip(trash, "delete the part", Position::Top);
        let key = self.hand_key();
        let plus = menu::icon_button(Icon::Plus, 12.0, Some(Message::Section(SectionMsg::AddKey(id))), false);
        let plus = tip(plus, format!("add a bar in {}, without a chord (the key panel's modulate chooses the key)", super::sections::key_words((key.0, &key.1))), Position::Top);
        let tools = row![space().width(Length::Fill), curve, plus, trash].align_y(Alignment::Center).width(room.tools);
        room.line(play, name, self.super_lane(PartRef::Part(id), p, room.lane, scale, at), tools.into())
    }

    /// The matrix rows tied to part `id`, `w` wide: what moves what, its switch, the parts it
    /// plays in.
    fn part_automation(&self, id: u64, w: f32) -> Element<'_, Message> {
        let chips = self.part_chips(w - AUTO_IN);
        let on = |m: MatrixMsg| Message::Matrix(m);
        let mut col = Column::new().spacing(GAP);
        for r in self.tied_to(id) {
            let ink = if r.enabled { theme::text() } else { theme::text_faint() };
            let small = |s: String, c| text(s).type_size(theme::CAPTION).color(c).wrapping(text::Wrapping::None);
            let to: Vec<String> = r.targets.iter().map(|l| self.target_label(&l.target)).collect();
            let to = if to.is_empty() { "nothing yet".into() } else { to.join(", ") };
            let what = format!("{} → {to}", self.source_label(&r.source));
            let words = tip(small(what.clone(), ink), what, Position::Top);
            let mute = button(small("mute".into(), if r.enabled { theme::text_faint() } else { theme::text() })).padding([1, 6]);
            let mute = mute.style(controls::toggle_style(!r.enabled)).on_press(on(MatrixMsg::Enable(r.id)));
            let head = row![container(words).width(Length::Fill).clip(true), mute].spacing(4).align_y(Alignment::Center).height(AUTO_H);
            let mut one = column![head];
            for line in &chips {
                let chip = |(name, part): &(String, Option<u64>)| -> Element<'_, Message> {
                    let on_it = part.map_or(r.parts.is_empty(), |p| r.parts.contains(&p));
                    let words = small(name.clone(), if on_it { theme::text() } else { theme::text_faint() });
                    button(words).padding([1, 6]).style(controls::toggle_style(on_it)).on_press(on(MatrixMsg::Parts(r.id, *part))).into()
                };
                one = one.push(iced::widget::Row::with_children(line.iter().map(chip)).spacing(2).align_y(Alignment::Center).height(AUTO_H));
            }
            col = col.push(one);
        }
        let edge = container(space()).width(1).height(Length::Fill).style(theme::hairline(theme::line_strong()));
        container(row![edge, col].spacing(6).height(Length::Shrink)).padding(Padding { left: AUTO_IN - 7.0, ..Padding::ZERO }).into()
    }
}

#[cfg(test)]
mod tests;
