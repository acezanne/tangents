//! A note handle's length menu: a right click on a note handle (its ring or the grip at the
//! end of its line) opens a small panel at the pointer with a stepped slider over the note
//! values, a whole note down to a thirty-second with the dotted and the triplet ones between
//! (see `ui::note_len`, `model::note_len`). Escape or a click away closes it.
//!
//! Choosing gives that note exactly that length, in place: nothing else of the shape changes
//! (as alt + a drag of the handle's end does; a menu that moved the other notes would squeeze
//! them off the grid for a triplet or a dotted value). The first stop, the dash, takes the
//! note's own length away again: it is as long as the path holds it. One press on the slider
//! (dragged across however many values) is one undo step; the note sounds at each value.
//!
//! The slider is the interface's own (it edits a note, as the handle does): no sound parameter,
//! nothing to automate.

use super::context::{CtxMenu, CtxMsg, MenuKind};
use super::{Message, Tangents};
use crate::model::note_grips::{self, Sizing};
use crate::model::note_len::{VALUES, index_of, name_of};
use crate::model::render::ShapeNote;
use crate::model::shapes::Shape;
use crate::ui::note_len::{self as panel, Input, NoteLen};
use iced::widget::container;
use iced::{Element, Point};

/// A press on the menu's slider under way: its undo step and the shape as it was.
#[derive(Clone, Debug, PartialEq)]
pub struct LenGesture {
    key: String,
    mark: u64,
    orig: Shape,
}

const Q: f64 = soundcraft_time::TICKS_PER_QUARTER as f64;

impl Tangents {
    /// A right click at `at` (canvas) on a note handle: its length menu opens at `window`.
    /// False: no handle there.
    pub(super) fn open_note_len(&mut self, at: Point, window: Point) -> bool {
        use super::canvas_edit::Grip;
        let Some(Grip::Note { shape, index } | Grip::NoteEnd { shape, index }) = self.note_pick(at, false) else { return false };
        let Some(from) = self.note_grips_of(shape).and_then(|(_, n)| n.get(index).map(|n| n.from)) else { return false };
        self.view.popup = None;
        self.ctx.len = None;
        self.ctx.menu = Some(CtxMenu { at: window, kind: MenuKind::NoteLen { shape, from } });
        true
    }

    /// Shape `shape` as it shows and its note read at `from`.
    fn len_note(&self, shape: usize, from: f64) -> Option<(Shape, Vec<ShapeNote>, usize)> {
        let (s, notes) = self.note_grips_of(shape)?;
        let i = notes.iter().position(|n| (n.from - from).abs() < 1e-6)?;
        Some((s, notes, i))
    }

    /// The length of its own (beats) the menu's note has.
    pub(super) fn note_len_of(&self, shape: usize, from: f64) -> Option<f64> {
        let (s, notes, i) = self.len_note(shape, from)?;
        note_grips::len_at(&s, notes[i].from)
    }

    /// The menu's slider at `stop` (see `ui::note_len`): the note that long, within the
    /// press' undo step; it sounds.
    pub(super) fn note_len_set(&mut self, stop: usize) {
        let Some(CtxMenu { kind: MenuKind::NoteLen { shape, from }, .. }) = self.ctx.menu.clone() else { return };
        if self.ctx.len.is_none() {
            let Some(orig) = self.canvas.shapes.get(shape).cloned() else { return };
            self.ctx.len = Some(LenGesture { key: self.studio.gesture("note-length"), mark: self.new_mark(), orig });
        }
        let Some(g) = self.ctx.len.clone() else { return };
        // On the shape as it shows, carried back onto its drawing (as a drag of the handle).
        let shown = crate::model::shape_xf::applied(&g.orig, self.per_semitone()).into_owned();
        let notes = self.notes_of(&shown);
        let Some(i) = notes.iter().position(|n| (n.from - from).abs() < 1e-6) else { return };
        let out = match stop.checked_sub(1).and_then(|k| VALUES.get(k)) {
            None => note_grips::with_len(&shown, notes[i].from, None),
            Some(v) => {
                let end = notes[i].key.start as f64 / Q + v.beats;
                note_grips::resized(&shown, &notes, i, end, Sizing { alone: true, free: true }, self.inst_steps(shown.inst).beats(), &|x| self.notes_of(x))
            }
        };
        let changed = self.backed(&[(shape, g.orig.clone())], vec![(shape, out)]);
        if self.replace(&g.key, g.mark, &changed) {
            self.hear_note(shown.inst, notes[i].key.pitch);
        }
    }

    /// The press on the menu's slider is over: the next is an undo step of its own.
    pub(super) fn note_len_end(&mut self) {
        self.ctx.len = None;
    }

    /// The menu's panel.
    pub(super) fn note_len_menu(&self, shape: usize, from: f64) -> Element<'_, Message> {
        let len = self.note_len_of(shape, from);
        let stop = match len {
            None => Some(0),
            Some(b) => index_of(b).map(|i| i + 1),
        };
        let slider = panel::view(NoteLen { stop, name: name_of(len) }, |i| {
            Message::Ctx(match i {
                Input::Set(stop) => CtxMsg::NoteLen(stop),
                Input::End => CtxMsg::NoteLenEnd,
            })
        });
        container(slider).padding([10, 12]).style(crate::ui::theme::popover).into()
    }
}

#[cfg(test)]
mod tests;
