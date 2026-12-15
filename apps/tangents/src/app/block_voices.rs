//! A block chord's inner voices dragged up and down (the block itself is `model::block`, its
//! voices `model::block::voices`).
//!
//! With the select tool, the pointer on an inner note of a block (not its bottom or top, which
//! are the box's edges) shows the up-down cursor and lights the note; a press there drags that
//! voice alone, selected or not (a block is taken whole by its outline, as every shape is, so
//! the inner notes are free for this). The voice lands on the nearest line of the scale (shift:
//! the nearest semitone, as shift frees the canvas's other handles), never onto or past its
//! neighbours. Each new pitch sounds; the readout by the pointer names it and the chord. The drag
//! is one undo step, begun once the pointer really moves. A double-click puts the voice back
//! evenly spaced (a held chord's: its tone); the block's menu puts them all back.

use super::Tangents;
use super::canvas::CanvasDrag;
use crate::model::notes::DRAG_THRESHOLD;
use crate::model::shapes::Shape;
use crate::model::transform::Mods;
use crate::studio::VELOCITY;
use iced::Point;

/// A voice being dragged: block `i`'s inner voice `k`, the shape as it was, where the press was
/// and the pointer is, the gesture once it moved, and the pitch heard last.
#[derive(Clone, Debug)]
pub struct VoiceDrag {
    pub i: usize,
    pub k: usize,
    pub orig: Box<Shape>,
    pub from: Point,
    pub at: Point,
    pub gesture: Option<(String, u64)>,
    pub heard: Option<u8>,
}

impl Tangents {
    /// The block chord's inner voice under `at` (shape, voice), picked as the shapes show.
    pub(super) fn voice_under(&self, at: Point) -> Option<(usize, usize)> {
        let scales: Vec<_> = (0..self.studio.instruments().len()).map(|i| self.inst_scale(i)).collect();
        let usable = self.editable_mask();
        let fallback = self.scale_map();
        crate::model::canvas::voice_under(self.canvas_view(), &self.shown_shapes(), &scales, &fallback, self.steps().beats(), (at.x, at.y), |s| {
            usable(s)
        })
    }

    /// A press on block `i`'s inner voice `k`: the block selected (as a click on it would), the
    /// voice held; a double-click puts it back evenly spaced (an undo step).
    pub(super) fn voice_press(&mut self, i: usize, k: usize, at: Point, double: bool) {
        if !self.view.shape_sel.contains(&i) {
            self.view.shape_sel = self.with_groups(&[i]);
            self.view.point_sel.clear();
        }
        self.view.anchor_sel = None;
        if double {
            self.voice_reset(i, Some(k));
            return;
        }
        let Some(orig) = self.canvas.shapes.get(i).cloned().map(Box::new) else { return };
        self.canvas.drag = Some(CanvasDrag::Voice(VoiceDrag { i, k, orig, from: at, at, gesture: None, heard: None }));
    }

    /// Block `i`'s voice `k` (none: all of them) evenly spaced again: an undo step, if any had
    /// been moved.
    pub(super) fn voice_reset(&mut self, i: usize, k: Option<usize>) {
        let Some(s) = self.canvas.shapes.get(i) else { return };
        let Some(b) = s.block.as_deref() else { return };
        let b2 = match k {
            Some(k) => b.with_voice(k, None),
            None => b.voices_reset(),
        };
        if b2 == *b {
            return;
        }
        let new = s.with_block(b2);
        let mut all = self.canvas.shapes.clone();
        all[i] = new.clone();
        self.edit_shapes("voice-reset", all);
        self.audition_shape(&new);
    }

    /// One step of a voice drag, the pointer at `at`: the voice on the line nearest it (shift:
    /// the nearest semitone), rendered; a new pitch sounds.
    pub(super) fn voice_drag(&mut self, mut d: VoiceDrag, at: Point, mods: Mods) -> VoiceDrag {
        d.at = at;
        if d.gesture.is_none() {
            if d.from.distance(at) < DRAG_THRESHOLD {
                return d;
            }
            d.gesture = Some((self.studio.gesture("move-voice"), self.new_mark()));
        }
        let Some((key, mark)) = d.gesture.clone() else { return d };
        let Some(base) = d.orig.block.as_deref() else { return d };
        // Dragged on the block as it shows (its offset and scale, the matrix's steps at the
        // playhead), the voice's place carried back: a place in the box is the same in both.
        let Some(shown) = self.shown_shapes().get(d.i).cloned() else { return d };
        let Some(sb) = shown.block.as_deref() else { return d };
        let scale = self.inst_scale(d.orig.inst);
        let pt = self.canvas_view().to_pt(at.x, at.y);
        let Some(moved) = sb.voice_dragged(&scale, d.k, pt.d, mods.shift) else { return d };
        let voices = if sb.inner() == base.inner() { moved.voices.clone() } else { crate::model::block::regrouped(&moved.voices, base.inner()) };
        let new = d.orig.with_block(crate::model::block::Block { voices, ..base.clone() });
        let pitch = moved.voice_pitches(&scale).get(d.k).copied().flatten();
        if self.replace(&key, mark, &[(d.i, new)]) && pitch != d.heard {
            d.heard = pitch;
            if let (Some(p), Some(inst)) = (pitch, self.studio.instruments().get(d.orig.inst)) {
                let ch = self.studio.audition_channel(inst.track);
                self.audition.play(ch, p, VELOCITY, super::audition::LENGTH);
            }
        }
        d
    }

    /// The readout by the pointer while a voice is dragged: its note, and the chord the block
    /// plays now.
    pub(super) fn voice_label(&self, d: &VoiceDrag) -> Option<(Point, String)> {
        d.gesture.as_ref()?;
        let s = self.shown_shapes().get(d.i)?.clone();
        let b = s.block.as_deref()?;
        let p = b.voice_pitches(&self.inst_scale(s.inst)).get(d.k).copied().flatten()?;
        let note = crate::model::scales::pitch_name(p).to_lowercase();
        let chord = self.block_chord(&s).map(|a| a.symbol());
        Some((d.at, chord.map_or(note.clone(), |c| format!("{note} · {c}"))))
    }
}

#[cfg(test)]
mod tests;
