//! Block chords in the app (the block itself is `model::block`): the chord a block plays,
//! named as the chord lane names chords; a chord dragged from the chord panel (a matrix cell or
//! a scratchpad chord) onto the canvas, which becomes a block of that chord; and a selected
//! block's steps and roll (its popup's sliders, see `tips`).
//!
//! A dropped chord's block holds the chord's own tones as the chord panel voices them (its
//! voicing and inversion), a bar long from the grid line nearest the pointer. Up and down it
//! goes by octaves only: the chord as the panel voices it, moved by whole octaves to the octave
//! nearest the pointer, so the ghost notes shown while dragging are exactly the notes dropped.

use super::Tangents;
use super::chord_panel::Source;
use crate::model::block::Block;
use crate::model::chords::Abs;
use crate::model::render::line_of;
use crate::model::shapes::{Pt, Shape};
use iced::Point;

/// How far the pointer moves over the canvas before a press on a chord is a drag.
const DRAG_FROM: f32 = 4.0;

impl Tangents {
    /// The chord block `s` plays (named as the lane names chords), if it is one the chord field
    /// knows.
    pub(super) fn block_chord(&self, s: &Shape) -> Option<Abs> {
        let b = s.block.as_ref()?;
        let scale = self.inst_scale(s.inst);
        let pitches = b.pitches(&scale);
        let (root, mode) = self.key_of_active();
        let words = crate::model::harmony::held_words(&pitches, crate::model::harmony::flat_key(root, &mode))?;
        crate::model::harmony::abs_of(&words)
    }

    /// The chord a drag from the chord panel carries.
    pub(super) fn dragged_chord(&self, src: &Source) -> Option<Abs> {
        match src {
            Source::Cell(d, k) => self.cell_abs(*d, *k),
            Source::Chord(a) => Some(a.clone()),
            Source::Scratch(i) => self.projects.meta.scratchpad.get(*i).cloned(),
            Source::Block(i) => self.canvas.shapes.get(*i).and_then(|s| self.block_chord(s)),
        }
    }

    /// Pitches `pitches` (low to high) moved by whole octaves so their lowest is the octave of
    /// `want` nearest it (within MIDI).
    pub(super) fn octave_near(pitches: &[u8], want: i32) -> Vec<u8> {
        let (Some(lo), Some(hi)) = (pitches.first().map(|p| i32::from(*p)), pitches.last().map(|p| i32::from(*p))) else { return Vec::new() };
        let k = ((want - lo) as f64 / 12.0).round() as i32;
        let k = k.clamp(-lo.div_euclid(12), (127 - hi).div_euclid(12));
        pitches.iter().map(|p| (i32::from(*p) + 12 * k) as u8).collect()
    }

    /// The block chord `a` makes dropped at the canvas point `at` (screen): see the module notes.
    pub(super) fn chord_block_at(&self, a: &Abs, at: Point) -> Option<Shape> {
        let v = self.canvas_view();
        let pt = v.to_pt(at.x, at.y);
        let inst = self.studio.active;
        let scale = self.inst_scale(inst);
        let field = &self.projects.meta.chords;
        let voiced = super::chord_panel::preview_pitches(a, field.voicing, field.inversion);
        let want = i32::from(scale.pitch(line_of(pt.d))?);
        let pitches = Self::octave_near(&voiced, want);
        let step = self.steps().beats();
        let t = if self.view.snap { (pt.t / step).round() * step } else { pt.t };
        let t = t.max(0.0);
        let b = Block::of_chord(t, t + self.bar_beats(), &pitches, &scale);
        Some(Shape::of_block(inst, b))
    }

    /// The pointer over the canvas (or off it) while a chord may be dragged from the panel: it
    /// is a drag once it is on the canvas.
    pub(super) fn chord_over(&mut self, at: Option<Point>) {
        let p = &mut self.chords.panel;
        if p.press.is_none() {
            p.canvas_at = None;
            p.canvas_from = None;
            return;
        }
        if let Some(q) = at {
            let from = *p.canvas_from.get_or_insert(q);
            if from.distance(q) >= DRAG_FROM {
                p.dragging = true;
            }
        }
        p.canvas_at = at;
    }

    /// The block a chord dragged over the canvas would make (its ghost notes are drawn).
    pub(super) fn chord_ghost(&self) -> Option<Shape> {
        let p = &self.chords.panel;
        let (src, at) = (p.press.as_ref()?, p.canvas_at?);
        if !p.dragging || matches!(src, Source::Block(_)) {
            return None;
        }
        self.chord_block_at(&self.dragged_chord(src)?, at)
    }

    /// A chord let go over the canvas: its block (an undo step). True if it was over it.
    pub(super) fn chord_drop(&mut self, src: &Source, at: Option<Point>) -> bool {
        let Some(at) = at else { return false };
        if matches!(src, Source::Block(_)) {
            return true;
        }
        let Some(shape) = self.dragged_chord(src).and_then(|a| self.chord_block_at(&a, at)) else { return true };
        let mut all = self.canvas.shapes.clone();
        all.push(shape.clone());
        self.edit_shapes("drop-chord", all);
        self.view.shape_sel = vec![self.canvas.shapes.len() - 1];
        self.view.anchor_sel = None;
        self.audition_shape(&shape);
        true
    }

    /// Escape while a chord is dragged: the drag is dropped, nothing made. True if there was one.
    pub(super) fn chord_drag_escape(&mut self) -> bool {
        let p = &mut self.chords.panel;
        if p.press.is_none() || !p.dragging {
            return false;
        }
        p.press = None;
        p.dragging = false;
        p.canvas_at = None;
        p.canvas_from = None;
        p.drop_at = None;
        true
    }
}

/// Screenshot steps (see `look`): `blocks` (four block chords in view: upright, turned, rolled,
/// and one made from a chord), `select-block:<i>` (block `i` selected alone: its box, handles
/// and popup), `chord-ghost:<degree>` (the matrix's triad on that degree dragged over the
/// middle of the canvas), `shape-menu:<i>` (shape `i`'s right-click menu), `make-curve:<i>`
/// (shape `i` made a modulation curve, mapped to the synth's pan), and
/// `curve-colour:<name>`, `block-voice:…` and `voice-at:…` (below). None: not one of these.
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    use crate::state::{CanvasTool, Editor};
    if name == "blocks" {
        let _ = app.update(super::Message::SetEditor(Editor::Canvas));
        // Room for them: four bars at least, all in view.
        while app.studio.bars() < 4 {
            let _ = app.update(super::Message::Canvas(crate::ui::canvas::CanvasInput::Bars(crate::model::bars::BarStep::Add)));
        }
        let (v, h) = (app.canvas_view(), app.view.roll_size.height);
        let (lo, hi) = (v.to_pt(0.0, h * 0.7).d.round(), v.to_pt(0.0, h * 0.3).d.round());
        let inst = app.studio.active;
        let scale = app.inst_scale(inst);
        let bar = app.bar_beats();
        let plain = Block::new(Pt::new(bar * 0.25, lo), Pt::new(bar * 0.75, hi));
        let aspect = f64::from(v.row_h) / f64::from(v.vp.px_per_beat).max(1e-6);
        let turned = Block::new(Pt::new(bar * 1.0, lo), Pt::new(bar * 1.5, hi)).turned(30.0, aspect);
        let rolled = Block { roll: 0.5, steps: 3, ..Block::new(Pt::new(bar * 2.25, lo), Pt::new(bar * 2.75, hi)) };
        let chord = Block::of_chord(bar * 3.0, bar * 3.75, &[57, 60, 64, 67], &scale);
        let mut all = app.canvas.shapes.clone();
        all.extend([plain, turned, rolled, chord].into_iter().map(|b| Shape::of_block(inst, b)));
        app.edit_shapes("look", all);
        return Some(true);
    }
    if let Some(i) = name.strip_prefix("select-block:") {
        let Ok(i) = i.parse::<usize>() else { return Some(false) };
        let Some(k) = app.canvas.shapes.iter().enumerate().filter(|(_, s)| s.block.is_some()).nth(i).map(|(k, _)| k) else { return Some(false) };
        let _ = app.update(super::Message::SetCanvasTool(CanvasTool::Select));
        app.view.shape_sel = vec![k];
        app.view.anchor_sel = None;
        return Some(true);
    }
    // `block-voice:<n>,<k>,<degree>[,free]`: block `n`'s inner voice `k` dragged to that degree
    // (see `block_voices`); `voice-at:<n>,<k>`: where its row is on the canvas (printed).
    if let Some(args) = name.strip_prefix("block-voice:").or_else(|| name.strip_prefix("voice-at:")) {
        let parts: Vec<&str> = args.split(',').collect();
        let (Some(n), Some(k)) = (parts.first().and_then(|x| x.parse::<usize>().ok()), parts.get(1).and_then(|x| x.parse::<usize>().ok())) else { return Some(false) };
        let Some(i) = app.canvas.shapes.iter().enumerate().filter(|(_, s)| s.block.is_some()).nth(n).map(|(i, _)| i) else { return Some(false) };
        let s = app.canvas.shapes[i].clone();
        let b = s.block.as_deref()?.clone();
        let scale = app.inst_scale(s.inst);
        if name.starts_with("voice-at:") {
            let (_, r) = b.voice_rows(&scale, app.steps().beats()).into_iter().find(|(v, _)| *v == k)?;
            let (x, y) = app.canvas_view().to_screen(Pt::new((r.from + r.to) / 2.0, r.degree));
            println!("voice-at {n},{k}: canvas {x:.1},{y:.1}, degree {:.2}, pitch {}", r.degree, r.pitch);
            return Some(true);
        }
        let Some(d) = parts.get(2).and_then(|x| x.parse::<f64>().ok()) else { return Some(false) };
        let Some(moved) = b.voice_dragged(&scale, k, d, parts.get(3) == Some(&"free")) else { return Some(false) };
        let mut all = app.canvas.shapes.clone();
        all[i] = s.with_block(moved);
        app.edit_shapes("look", all);
        return Some(true);
    }
    if let Some(d) = name.strip_prefix("chord-ghost:") {
        let Ok(d) = d.parse::<usize>() else { return Some(false) };
        let (w, h) = (app.view.roll_size.width, app.view.roll_size.height);
        let p = &mut app.chords.panel;
        p.press = Some(Source::Cell(d, crate::model::chords::Kind::Seventh));
        p.dragging = true;
        p.canvas_at = Some(Point::new(w * 0.45, h * 0.45));
        return Some(true);
    }
    if let Some(i) = name.strip_prefix("shape-menu:") {
        let Ok(i) = i.parse::<usize>() else { return Some(false) };
        let (t0, _, _, d1) = app.canvas.shapes.get(i)?.bounds()?;
        let (x, y) = app.canvas_view().to_screen(Pt::new(t0, d1));
        app.view.shape_sel = app.with_groups(&[i]);
        app.open_context(Point::new(x + 120.0, y + 60.0), Some(i), super::context::Under::Object);
        return Some(true);
    }
    if let Some(i) = name.strip_prefix("make-curve:") {
        let Ok(i) = i.parse::<usize>() else { return Some(false) };
        if i >= app.canvas.shapes.len() {
            return Some(false);
        }
        app.view.shape_sel = vec![i];
        app.move_layer(None);
        let track = app.studio.synth.0;
        app.edit_matrix("look-rows", |m| {
            let target = crate::model::matrix::Target { track, what: crate::model::matrix::What::Pan };
            m.add_row(crate::model::matrix::Source::Shape { index: i }, vec![target]);
        });
        app.view.shape_sel.clear();
        return Some(true);
    }
    if let Some(i) = name.strip_prefix("pick-target:") {
        let Ok(i) = i.parse::<usize>() else { return Some(false) };
        let _ = app.update(super::Message::Ctx(super::context::CtxMsg::AddTarget(i)));
        return Some(app.ctx.picking.is_some());
    }
    if name == "add-inst" {
        let _ = app.update(super::Message::AddInstrument);
        return Some(true);
    }
    if let Some(c) = name.strip_prefix("curve-colour:") {
        let c = crate::model::theme::CurveColour::ALL.into_iter().find(|x| x.name(true) == c || x.name(false) == c)?;
        app.look_msg(super::look_feel::LookMsg::CurveColour(c));
        return Some(true);
    }
    if let Some(c) = name.strip_prefix("selection-colour:") {
        let c = crate::model::theme::CurveColour::ALL.into_iter().find(|x| x.name(true) == c || x.name(false) == c)?;
        app.look_msg(super::look_feel::LookMsg::SelectionColour(c));
        return Some(true);
    }
    None
}

/// A block's place on the canvas for a test: from `a` to `b`.
#[cfg(test)]
pub(super) fn block_shape(inst: usize, a: Pt, b: Pt) -> Shape {
    Shape::of_block(inst, Block::new(a, b))
}

#[cfg(test)]
pub(crate) mod tests;
