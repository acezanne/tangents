//! What pointer input on the drum grid does: a press on a cell toggles its hit, and dragging
//! along the row does the same to every cell crossed (all on, or all off, as the first). A press
//! on a row's name mutes or unmutes it (not an undo step; its right click: automate it, see
//! `row_mutes`); one on the speaker at the gutter's
//! right edge plays it, muted or not. The grid is the piano roll's grid step. One drag, one undo
//! step. Each drum track has its grid; its input arrives through `Message::OnDrums`, which makes
//! it the edited drum track first. Adding and removing drum tracks is here too.
//!
//! With the select tool (the piano roll's, or the canvas' select · move) the grid selects as the
//! canvas does: a press on a hit selects it (shift adds it or takes it away), a drag from a
//! selected hit moves the selection by whole grid steps and across the shown rows, a drag on
//! empty space draws a marquee (shift adds to the selection). Keys act on the selection while
//! the grid has the keyboard (the last press was on it): delete, select all, escape, the arrows
//! (steps, or beats with shift; up and down: rows) and cmd d (a copy a bar later). Each is one
//! undo step. Hits a code pattern made are not selectable.

use super::timing::Item;
use super::{Part, Tangents};
use crate::model::drum_select::{Layout, moved};
use crate::model::drums::{GutterZone, gutter_zone, row_at_in};
use crate::model::grid::steps_crossed;
use crate::state::{CanvasTool, Editor, Focus, Tool};
use crate::ui::drums::DrumInput;
use iced::Point;

/// The select tool's drag on the drum grid.
#[derive(Debug, Clone)]
pub enum DrumDrag {
    /// Moving the selection: where the press was, the hits as they were and where they are now,
    /// and its undo key once it has moved.
    Move { at: Point, from: Vec<(usize, i64)>, now: Vec<(usize, i64)>, key: Option<String> },
    /// A marquee from `from` to `to`, adding to the hits in `base`.
    Marquee { from: Point, to: Point, base: Vec<(usize, i64)> },
}

#[derive(Debug, Clone)]
pub struct Paint {
    row: usize,
    step: i64,
    on: bool,
    key: String,
    /// The hits it made (autorepeat suggests their repeats, see `autorepeat`).
    made: Vec<(usize, i64)>,
}

impl Tangents {
    pub(super) fn drum_input(&mut self, input: DrumInput) {
        match input {
            DrumInput::Press { at, shift } => {
                self.kits.menu = None;
                self.drum_press(at, shift);
            }
            // Only through `Message::OnDrums`, which takes them (see `margin`, `tips`).
            DrumInput::Outside { .. } | DrumInput::Hover(_) => {}
            DrumInput::Marquee { at, shift } => {
                // Begun in the margin (see `margin`): on empty space, whatever is at `at`.
                self.kits.menu = None;
                // The grid has the keyboard now, as for a press on it.
                self.view.focus = Focus::Drums;
                let base = if shift { self.view.drum_sel.clone() } else { Vec::new() };
                self.view.drum_sel = base.clone();
                self.drum_drag = Some(DrumDrag::Marquee { from: at, to: at, base });
            }
            DrumInput::Context { at, window } => {
                // In pick mode a right click cancels; a hit with variations has its own menu;
                // anywhere else the arrangement's.
                if self.ctx.picking.is_some() || !self.hit_menu(at) {
                    self.open_context(window, None, self.under(Some(self.studio.drums.0), at));
                }
            }
            DrumInput::NameMenu { row, window } => drop(self.update(self.row_mute_menu(self.studio.drums, row, window))),
            DrumInput::Drag { .. } if self.carried_away() => {}
            DrumInput::Drag { at } if self.drum_drag.is_some() => self.drum_select_drag(at),
            DrumInput::CarryOver { .. } | DrumInput::CarryDrop { .. } => {}
            DrumInput::Drag { at } => self.drum_drag(at),
            DrumInput::Release => {
                if let Some(p) = self.paint.take() {
                    self.studio.end_gesture();
                    if p.on {
                        self.sync();
                        self.suggest_hits(self.studio.drums, &p.made);
                    }
                }
                self.drum_select_release();
                self.held_row = None;
            }
            DrumInput::Wheel { at, dx, dy, zoom, lines } => {
                // Vertical wheel scrolls time here: the drum rows do not scroll.
                let (dx, dy) = if zoom { (0.0, dy) } else { (if dx.abs() > dy.abs() { dx } else { dy }, 0.0) };
                self.wheel(at, dx, dy, zoom, lines);
            }
            DrumInput::TimingWheel { hit, dx, dy, pixels, grid } => self.timing_wheel(Item::Hit(self.studio.drums, hit), dx, dy, pixels, grid),
            DrumInput::AltPress { hit } => self.timing_alt_press(Item::Hit(self.studio.drums, hit)),
            DrumInput::Resized(_) => {}
        }
    }

    /// The edited drum track's grid steps (its own grid, or the global one).
    fn drum_steps(&self) -> crate::model::grid::Steps {
        self.grid_of(self.studio.drums).steps_in(self.studio.ticks_per_bar())
    }

    /// The rows drum track `t` shows (its used ones, if it hides the others).
    pub(super) fn drum_rows(&self, t: soundcraft_engine::model::TrackId) -> Vec<usize> {
        self.studio.shown_rows(t, self.projects.hides_unused(t))
    }

    pub(super) fn add_drum_track(&mut self) {
        let kit = crate::model::drums::default_instrument(self.builtin.iter().map(|p| p.id.as_str()));
        match self.studio.action("drums-add", |s, k| s.add_drum_track(k, kit)) {
            Ok(t) => {
                self.studio.monitor_all();
                self.player.update_session(self.studio.engine.session_arc());
                self.focus_drums(t);
            }
            Err(e) => self.report(Err(e)),
        }
    }

    /// Removes the edited drum track (an undo step: an undo brings it back with its hits).
    pub(super) fn remove_drum_track(&mut self) {
        let t = self.studio.drums;
        let name = self.studio.engine.session().track(t).map(|t| t.name.clone()).unwrap_or_default();
        let r = self.studio.action("drums-remove", |s, k| s.remove_drum_track(k, t));
        match r {
            Ok(()) => {
                self.focus_drums(self.studio.drums);
                self.status = Some((format!("{name} removed  ·  ⌘z brings it back"), std::time::Instant::now()));
            }
            Err(e) => self.report(Err(e)),
        }
    }

    fn drum_press(&mut self, at: Point, shift: bool) {
        self.view.popup = None;
        let rows = self.drum_rows(self.studio.drums);
        let Some(row) = row_at_in(&rows, at.y, self.drum_row_h_of(self.studio.drums)) else { return };
        let note = self.studio.drum_map().note(row);
        let chain = self.chain_marks(self.studio.drums).is_some() && self.studio.drum_map().sounds(row);
        match gutter_zone(at.x, chain) {
            Some(GutterZone::Audition) => {
                // Live MIDI: the row mutes filter only the clip's notes, so this always sounds.
                self.held_row = Some(row);
                self.audition(Part::Drums, note);
                return;
            }
            Some(GutterZone::Chain) => {
                self.toggle_row_chain(self.studio.drums, row);
                return;
            }
            Some(GutterZone::Name) => {
                drop(self.update(self.row_mute_press(self.studio.drums, row)));
                return;
            }
            None => {}
        }
        // The grid has the keyboard now (its selection, not the editor's above).
        self.view.focus = Focus::Drums;
        if self.knife_on() {
            let tick = self.view.vp.ticks_at(at.x);
            self.knife_hit(self.studio.drums, row, tick);
            return;
        }
        if self.drum_selecting() {
            self.drum_select_press(at, shift);
            return;
        }
        let total = self.studio.total_ticks();
        let t = self.view.vp.ticks_at(at.x);
        if t < 0.0 || t >= total as f64 {
            return;
        }
        let steps = self.drum_steps();
        let step = steps.index(t as i64);
        let on = self.studio.drum_hit_in(row, steps.at(step), steps.len(step)).is_none();
        let key = self.studio.gesture("drums");
        self.paint = Some(Paint { row, step, on, key, made: Vec::new() });
        self.drum_cell(step);
        if on {
            // The variation its sound plays (see `drum_variations`).
            let var = self.active_variation(self.studio.drums, row);
            if var > 0 {
                let ch = self.studio.audition_channel(self.studio.drums);
                self.audition.control(ch, soundcraft_dsp::plugins::drum_sampler::VARIATION_CC, var);
            }
            self.audition(Part::Drums, note);
        }
    }

    fn drum_drag(&mut self, at: Point) {
        let Some(p) = &self.paint else { return };
        let total = self.studio.total_ticks();
        let t = self.view.vp.ticks_at(at.x).clamp(0.0, (total - 1).max(0) as f64);
        let s = self.drum_steps().index(t as i64);
        let from = p.step;
        if s == from {
            return;
        }
        if let Some(p) = &mut self.paint {
            p.step = s;
        }
        for c in steps_crossed(from, s) {
            self.drum_cell(c);
        }
    }

    /// Whether the drum grids select (the select tool is on) rather than draw.
    pub(super) fn drum_selecting(&self) -> bool {
        match self.view.editor {
            Editor::Canvas => self.view.canvas_tool == CanvasTool::Select,
            Editor::Roll => self.view.tool == Tool::Select,
        }
    }

    /// The edited drum track's grid geometry: its shown rows (and their height), the view, its
    /// steps.
    pub(super) fn drum_layout(&self) -> (Vec<usize>, f32, crate::model::viewport::Viewport, crate::model::grid::Steps) {
        (self.drum_rows(self.studio.drums), self.drum_row_h_of(self.studio.drums), self.view.vp, self.drum_steps())
    }

    fn drum_select_press(&mut self, at: Point, shift: bool) {
        let (rows, row_h, vp, steps) = self.drum_layout();
        let l = Layout { rows: &rows, row_h, vp, steps };
        match l.hit_at(&self.hits, at.x, at.y) {
            Some(h) if shift => match self.view.drum_sel.iter().position(|s| *s == h) {
                Some(i) => {
                    self.view.drum_sel.remove(i);
                }
                None => self.view.drum_sel.push(h),
            },
            Some(h) => {
                if !self.view.drum_sel.contains(&h) {
                    self.view.drum_sel = vec![h];
                }
                let note = self.studio.drum_map().note(h.0);
                self.audition(Part::Drums, note);
                let sel = self.view.drum_sel.clone();
                self.drum_drag = Some(DrumDrag::Move { at, from: sel.clone(), now: sel, key: None });
            }
            None => {
                let base = if shift { self.view.drum_sel.clone() } else { Vec::new() };
                self.view.drum_sel = base.clone();
                self.drum_drag = Some(DrumDrag::Marquee { from: at, to: at, base });
            }
        }
    }

    fn drum_select_drag(&mut self, at: Point) {
        let (rows, row_h, vp, steps) = self.drum_layout();
        let total = self.studio.total_ticks();
        let t = self.studio.drums;
        match self.drum_drag.take() {
            Some(DrumDrag::Marquee { from, base, .. }) => {
                let l = Layout { rows: &rows, row_h, vp, steps };
                let mut sel = base.clone();
                sel.extend(l.in_box(&self.hits, (from.x, from.y), (at.x, at.y)).into_iter().filter(|h| !base.contains(h)));
                self.view.drum_sel = sel;
                self.drum_drag = Some(DrumDrag::Marquee { from, to: at, base });
            }
            Some(DrumDrag::Move { at: from_at, from, now, key }) => {
                let tick = |x: f32| steps.index(vp.ticks_at(x).floor() as i64);
                let dk = tick(at.x) - tick(from_at.x);
                // Rows are listed bottom to top; the pointer's y grows downwards.
                let line = |y: f32| (y / row_h.max(1.0)).floor() as i64;
                let drow = line(from_at.y) - line(at.y);
                let want = moved(&from, dk, drow, &rows, steps, total);
                let mut key = key;
                if want != now {
                    let k = key.get_or_insert_with(|| self.studio.gesture("drums-move")).clone();
                    let r = self.studio.move_drum_hits(&k, t, &now, &want);
                    self.report(r);
                    self.view.drum_sel = want.clone();
                    self.drum_drag = Some(DrumDrag::Move { at: from_at, from, now: want, key });
                } else {
                    self.drum_drag = Some(DrumDrag::Move { at: from_at, from, now, key });
                }
            }
            None => {}
        }
    }

    fn drum_select_release(&mut self) {
        if self.carried_away()
            && let Some(DrumDrag::Move { at, from, now, key }) = self.drum_drag.take()
        {
            // Let go over another editor: held for its drop (see `carry`).
            let key = key.unwrap_or_else(|| self.studio.gesture("drums-move"));
            let what = super::carry::Carried::Hits { track: self.studio.drums, from, now };
            self.hold_carry(what, key, at.x);
            return;
        }
        if let Some(DrumDrag::Move { now, key: Some(key), .. }) = self.drum_drag.take() {
            // Landed on other hits: one stays in each place.
            let drums = self.studio.drums;
            let r = self.studio.dedupe_drum_hits(&key, drums, &now);
            self.report(r);
            self.studio.end_gesture();
        }
    }

    /// The marquee being dragged on the edited drum track's grid.
    pub(super) fn drum_marquee(&self) -> Option<(Point, Point)> {
        match &self.drum_drag {
            Some(DrumDrag::Marquee { from, to, .. }) => Some((*from, *to)),
            _ => None,
        }
    }

    /// Delete: the selected hits go (one undo step).
    pub(super) fn delete_drum_selection(&mut self) {
        let sel = std::mem::take(&mut self.view.drum_sel);
        if !sel.is_empty() {
            let t = self.studio.drums;
            let r = self.studio.action("drums-delete", |s, k| s.delete_drum_hits(k, t, &sel));
            self.report(r);
        }
    }

    /// The arrows: the selection moves by steps (beats with shift) or shown rows.
    pub(super) fn nudge_drum_selection(&mut self, n: super::keys::Nudge) {
        let sel = self.view.drum_sel.clone();
        if sel.is_empty() {
            return;
        }
        let (rows, _, _, steps) = self.drum_layout();
        let per_beat = (self.studio.ticks_per_beat() / steps.nominal()).max(1);
        let dk = n.steps + n.beats * per_beat;
        let want = moved(&sel, dk, i64::from(n.semitones.signum()), &rows, steps, self.studio.total_ticks());
        if want == sel {
            return;
        }
        let t = self.studio.drums;
        let r = self.studio.action("drums-nudge", |s, k| s.move_drum_hits(k, t, &sel, &want).and_then(|()| s.dedupe_drum_hits(k, t, &want)));
        self.report(r);
        self.view.drum_sel = want;
    }

    /// Cmd d: a copy of the selection a bar later (a step, where a bar would not fit), selected.
    pub(super) fn duplicate_drum_selection(&mut self) {
        let sel = self.view.drum_sel.clone();
        if sel.is_empty() {
            return;
        }
        let (rows, _, _, steps) = self.drum_layout();
        let total = self.studio.total_ticks();
        let bar = steps.index(self.studio.ticks_per_bar());
        let fits = |k: i64| sel.iter().all(|h| steps.shift(h.1, k) < total);
        let dk = if fits(bar) { bar } else { 1 };
        let copies = moved(&sel, dk, 0, &rows, steps, total);
        if copies == sel {
            return;
        }
        let t = self.studio.drums;
        let full = self.studio.drum_hits_full(t);
        let add: Vec<crate::studio::FullHit> =
            sel.iter().zip(&copies).filter_map(|(h, c)| full.iter().find(|f| (f.0, f.1) == *h).map(|f| (c.0, c.1, f.2, f.3, f.4))).collect();
        // Manual timing offsets go with the copies (see `timing`).
        let nudges: Vec<((usize, i64), f64)> = sel.iter().zip(&copies).filter_map(|(h, c)| self.studio.hit_nudge(t, *h).map(|ms| (*c, ms))).collect();
        let r = self.studio.action("drums-duplicate", |s, k| {
            s.add_drum_hits(k, t, &add).and_then(|()| s.dedupe_drum_hits(k, t, &copies))?;
            nudges.iter().try_for_each(|(c, ms)| s.set_hit_nudges(k, t, &[*c], Some(*ms)))
        });
        if r.is_ok() {
            let (a, b) = (sel.iter().map(|h| h.1).min().unwrap_or(0), add.iter().zip(&sel).map(|(c, h)| h.1 + c.2).max().unwrap_or(0));
            self.autos_carry(t, a, b, copies[0].1 - sel[0].1);
            // Linked where all went as far (a swung or uneven grid may stretch them).
            let by = copies[0].1 - sel[0].1;
            if sel.iter().zip(&copies).all(|(a, b)| b.1 - a.1 == by) {
                let from: Vec<(u8, i64)> = sel.iter().map(|h| (h.0 as u8, h.1)).collect();
                self.link_copied(t, &from, t, by);
            }
        }
        self.report(r);
        self.view.drum_sel = copies;
    }

    /// Applies the paint to the cell at step `s` of its row.
    fn drum_cell(&mut self, s: i64) {
        let Some(Paint { row, on, key, .. }) = self.paint.clone() else { return };
        let steps = self.drum_steps();
        if s < 0 || steps.at(s) >= self.studio.total_ticks() {
            return;
        }
        let var = self.active_variation(self.studio.drums, row);
        let r = self.studio.set_drum_hit_in(&key, row, steps.at(s), steps.len(s), on, var).map(drop);
        if r.is_ok()
            && on
            && let Some(p) = &mut self.paint
        {
            p.made.push((row, steps.at(s)));
        }
        self.report(r);
    }
}

#[cfg(test)]
mod tests {
    use crate::app::Message;
    use crate::model::drums::row_top;
    use crate::ui::drums::DrumInput;
    use iced::Point;

    #[test]
    fn clicks_toggle_hits_and_a_drag_paints_the_row() {
        let mut a = crate::app::roll::tests_support::app();
        let q = 960;
        let x = |a: &super::Tangents, t: i64| a.view.vp.x_of(t) + 2.0;
        let snare = Point::new(x(&a, 0), row_top(1) + 4.0);
        let _ = a.update(Message::Drums(DrumInput::Press { shift: false, at: snare }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert!(a.studio.drum_hits().contains(&(1, 0)));
        // A drag along the hi-hat row paints four sixteenths.
        let y = row_top(7) + 4.0;
        let _ = a.update(Message::Drums(DrumInput::Press { shift: false, at: Point::new(x(&a, 0), y) }));
        let _ = a.update(Message::Drums(DrumInput::Drag { at: Point::new(x(&a, 3 * 240), y) }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert_eq!(a.studio.drum_hits().iter().filter(|h| h.0 == 7).count(), 4);
        // A click on a kick takes it away.
        let _ = a.update(Message::Drums(DrumInput::Press { shift: false, at: Point::new(x(&a, q), row_top(0) + 4.0) }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert!(!a.studio.drum_hits().contains(&(0, q)));
        let _ = a.update(Message::Undo);
        assert!(a.studio.drum_hits().contains(&(0, q)));
        let _ = a.update(Message::Undo);
        assert!(a.studio.drum_hits().iter().all(|h| h.0 != 7), "the painted row is one undo step");
        assert!(a.status.is_none());
    }

    #[test]
    fn the_name_mutes_the_row_and_the_speaker_only_plays_it() {
        use crate::model::viewport::GUTTER;
        let mut a = crate::app::roll::tests_support::app();
        let kick = a.studio.drum_map().note(0);
        let y = row_top(0) + 4.0;
        let undoable = a.studio.engine.can_undo();
        let _ = a.update(Message::Drums(DrumInput::Press { shift: false, at: Point::new(14.0, y) }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert!(a.studio.row_mutes()[0], "the name mutes");
        assert!(a.studio.muted_pitches() & (1u128 << kick) != 0, "the kick's pitch is filtered");
        assert_eq!(a.studio.engine.can_undo(), undoable, "not an undo step");
        let _ = a.update(Message::Drums(DrumInput::Press { shift: false, at: Point::new(GUTTER - 6.0, y) }));
        assert_eq!(a.held_row, Some(0), "the speaker plays the row");
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert!(a.studio.row_mutes()[0], "and leaves its mute alone");
        let _ = a.update(Message::Drums(DrumInput::Press { shift: false, at: Point::new(14.0, y) }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert!(!a.studio.row_mutes()[0]);
        assert_eq!(a.studio.muted_pitches(), 0);
    }

    #[test]
    fn a_press_on_a_drum_grid_not_being_edited_finds_its_own_hits() {
        use crate::model::drums::{ROW_H, row_top_in};
        let mut a = crate::app::roll::tests_support::app();
        let base = a.studio.base_drums;
        let _ = a.update(Message::AddDrumTrack);
        let t = a.studio.drums;
        assert_ne!(t, base);
        // A snare on the new track where the default has none, then a hit on the default (the
        // last edit: the default is the edited track, its hits the ones read back).
        let step = (0..16).map(|s| s * 240).find(|k| !a.studio.drum_hits_of(base).contains(&(1, *k))).unwrap();
        let at = |a: &super::Tangents, tr, k: i64, row| Point::new(a.view.vp.x_of(k) + 2.0, row_top_in(&a.drum_rows(tr), row, ROW_H).unwrap() + 4.0);
        let on = |tr: soundcraft_engine::model::TrackId, i| Message::OnDrums(tr.0, Box::new(Message::Drums(i)));
        let p = at(&a, t, step, 1);
        let _ = a.update(on(t, DrumInput::Press { shift: false, at: p }));
        let _ = a.update(on(t, DrumInput::Release));
        assert!(a.studio.drum_hits_of(t).contains(&(1, step)));
        let free = (0..16).map(|s| s * 240).find(|k| !a.studio.drum_hits_of(base).contains(&(2, *k))).unwrap();
        let q = at(&a, base, free, 2);
        let _ = a.update(on(base, DrumInput::Press { shift: false, at: q }));
        let _ = a.update(on(base, DrumInput::Release));
        assert_eq!(a.studio.drums, base);
        // The select tool: a press on the new track's snare, without focusing it first, picks it.
        let _ = a.update(Message::SetTool(crate::state::Tool::Select));
        let _ = a.update(on(t, DrumInput::Press { shift: false, at: p }));
        assert_eq!(a.studio.drums, t);
        assert_eq!(a.view.drum_sel, vec![(1, step)], "the hit under the pointer, on the grid pressed");
        assert!(matches!(a.drum_drag, Some(super::DrumDrag::Move { .. })), "a move, not a marquee");
        let _ = a.update(on(t, DrumInput::Release));
    }

    #[test]
    fn several_drum_tracks_each_take_their_own_hits_mutes_and_rows_and_reopen() {
        use crate::app::mixer::MixMsg;
        use crate::model::mix::Channel;
        let mut a = crate::app::roll::tests_support::app();
        let base = a.studio.base_drums;
        let _ = a.update(Message::AddDrumTrack);
        let tracks = a.studio.drum_tracks();
        assert_eq!(tracks.len(), 2);
        let t = tracks[0].track;
        assert_eq!((tracks[1].track, a.studio.drums), (base, t), "on top of the default, and edited");
        // Its grid: a press there puts a hit on it, not on the default.
        let x = a.view.vp.x_of(0) + 2.0;
        let rows = a.drum_rows(t);
        let y = crate::model::drums::row_top_in(&rows, 1, crate::model::drums::ROW_H).unwrap() + 4.0;
        let base_hits = a.studio.drum_hits_of(base);
        let _ = a.update(Message::OnDrums(base.0, Box::new(Message::Drums(DrumInput::Release))));
        assert_eq!(a.studio.drums, base, "a message through a grid edits its track");
        let _ = a.update(Message::OnDrums(t.0, Box::new(Message::Drums(DrumInput::Press { shift: false, at: Point::new(x, y) }))));
        let _ = a.update(Message::OnDrums(t.0, Box::new(Message::Drums(DrumInput::Release))));
        assert_eq!((a.studio.drum_hits_of(t), a.studio.drum_hits_of(base)), (vec![(1, 0)], base_hits));
        // Its own row mutes; the keys keep to the default's pads.
        let _ = a.update(Message::OnDrums(t.0, Box::new(Message::Drums(DrumInput::Press { shift: false, at: Point::new(14.0, y) }))));
        let _ = a.update(Message::OnDrums(t.0, Box::new(Message::Drums(DrumInput::Release))));
        assert!(a.studio.row_mutes_of(t)[1] && !a.studio.row_mutes_of(base)[1]);
        let _ = a.update(Message::ToggleRowMute(0));
        assert!(a.studio.row_mutes_of(base)[0] && !a.studio.row_mutes_of(t)[0], "key 1: the default's kick");
        // Hide unused: the hit's row and the muted one.
        let _ = a.update(Message::OnDrums(t.0, Box::new(Message::ToggleHideUnused)));
        assert_eq!(a.drum_rows(t), vec![1], "the snare: hit and muted");
        assert_eq!(a.drum_rows(base).len(), 14, "per track");
        // The mixer: instruments, the drum tracks top to bottom (the default last), main.
        assert_eq!(a.studio.drum_channels(), vec![Channel::DrumTrack(t.0), Channel::Drums]);
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::DrumTrack(t.0))));
        assert_eq!((a.studio.drums, a.tab()), (t, Channel::DrumTrack(t.0)));
        let _ = a.update(Message::OnDrums(base.0, Box::new(Message::ToggleDrums)));
        assert_eq!(a.tab(), Channel::Drums, "the drum tab follows the drum track touched");
        // Saved and opened again.
        let dir = crate::tempdir::TempDir::new("tangents-drums2");
        let store = crate::model::project::Store::new(dir.to_path_buf());
        let meta = crate::model::project::ProjectFile::new(crate::model::project::new_id(), crate::model::project::now());
        let id = meta.id.clone();
        crate::app::scoped::Scoped::set_main(&mut a.projects, crate::app::Projects::new(Some(store.clone()), meta, a.studio.engine.revision));
        a.projects.note_row_mutes(&a.studio);
        a.projects.toggle_hide_unused(t);
        a.projects.save(&mut a.studio).unwrap();
        let (o, m) = crate::app::Projects::load(&store, &id).unwrap();
        assert_eq!(o.drum_tracks().iter().map(|d| d.track).collect::<Vec<_>>(), vec![t, base]);
        assert_eq!((o.drum_hits_of(t), o.drum_hits_of(base)), (a.studio.drum_hits_of(t), a.studio.drum_hits_of(base)));
        assert_eq!((o.row_mutes_of(t), o.row_mutes_of(base)), (a.studio.row_mutes_of(t), a.studio.row_mutes_of(base)));
        assert_eq!(m.hide_unused, vec![t.0]);
        // Removing it is one undo step.
        let _ = a.update(Message::OnDrums(t.0, Box::new(Message::RemoveDrumTrack)));
        assert_eq!((a.studio.drum_tracks().len(), a.studio.drums), (1, base));
        let _ = a.update(Message::OnDrums(base.0, Box::new(Message::RemoveDrumTrack)));
        assert_eq!(a.studio.drum_tracks().len(), 1, "the default stays");
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.drum_hits_of(t), vec![(1, 0)], "back, with its hit");
        // The app first: its history writes until it goes, then the folder.
        drop(a);
        drop(dir);
    }

    #[test]
    fn a_tangents_file_from_before_has_one_drum_track_and_no_hidden_rows() {
        let m = crate::model::project::ProjectFile::new("x".into(), 0);
        let mut v = serde_json::to_value(&m).unwrap();
        let o = v.as_object_mut().unwrap();
        o.remove("drum_mutes");
        o.remove("hide_unused");
        let back: crate::model::project::ProjectFile = serde_json::from_value(v).unwrap();
        assert!(back.drum_mutes.is_empty() && back.hide_unused.is_empty());
        let a = crate::app::roll::tests_support::app();
        assert_eq!(a.studio.drum_tracks().len(), 1);
    }

    #[test]
    fn row_mutes_follow_an_instrument_switch() {
        use crate::model::drums::{DRUM_SYNTH, DRUM_SYNTH_MAP};
        let mut a = crate::app::roll::tests_support::app();
        let _ = a.update(Message::ToggleRowMute(2));
        let before = a.studio.muted_pitches();
        let to = if a.studio.drum_map() == &DRUM_SYNTH_MAP { "drum_sampler" } else { DRUM_SYNTH };
        let _ = a.update(Message::SetInstrument(crate::app::Part::Drums, to.into()));
        let after = a.studio.muted_pitches();
        assert_ne!(before, after, "the rim is another note in the other map");
        assert_eq!(after, 1u128 << a.studio.drum_map().note(2));
        assert_eq!(a.studio.note_mutes().get(a.studio.drums), after, "the player's filter follows");
    }

    #[test]
    fn every_drum_track_has_its_own_layers_and_hits_from_the_first_frame() {
        // Grids sharing one cached layer crashed wgpu at the first frame of a reopened project.
        use crate::app::Tangents;
        let mut a = crate::app::roll::tests_support::app();
        let _ = a.update(Message::AddDrumTrack);
        let _ = a.update(Message::AddDrumTrack);
        let reopened = Tangents::with(crate::app::scoped::Scoped::into_main(a.studio), crate::app::scoped::Scoped::into_main(a.projects));
        let tracks = reopened.studio.drum_tracks();
        assert_eq!(tracks.len(), 3);
        for d in &tracks {
            assert!(reopened.drum_caches.contains_key(&d.track), "layers of their own before any edit");
            assert_eq!(reopened.all_hits.get(&d.track), Some(&reopened.studio.drum_hits_of(d.track)));
        }
        assert_eq!(reopened.drum_caches.len(), 3);
    }

    #[test]
    fn the_select_tool_selects_moves_marquees_and_deletes_hits_as_the_canvas_does() {
        use crate::state::{Focus, Tool};
        let mut a = crate::app::roll::tests_support::app();
        let t = a.studio.drums;
        a.studio.action("h", |s, k| s.add_drum_hits(k, t, &[(9, 960, 240, 70, 0), (10, 1920, 240, 50, 0)])).unwrap();
        let _ = a.update(Message::SetTool(Tool::Select));
        let at = |a: &super::Tangents, row: usize, tick: i64| Point::new(a.view.vp.x_of(tick) + 2.0, row_top(row) + 4.0);
        let click = |a: &mut super::Tangents, p: Point, shift: bool| {
            let _ = a.update(Message::Drums(DrumInput::Press { at: p, shift }));
            let _ = a.update(Message::Drums(DrumInput::Release));
        };
        let hits = a.studio.drum_hits_of(t);
        // A click selects; nothing is added or taken away.
        let p = at(&a, 9, 960);
        click(&mut a, p, false);
        assert_eq!((a.view.drum_sel.clone(), a.view.focus), (vec![(9, 960)], Focus::Drums));
        assert_eq!(a.studio.drum_hits_of(t), hits, "the select tool does not paint");
        // Shift adds, and takes away.
        let q = at(&a, 10, 1920);
        click(&mut a, q, true);
        assert_eq!(a.view.drum_sel, vec![(9, 960), (10, 1920)]);
        click(&mut a, q, true);
        assert_eq!(a.view.drum_sel, vec![(9, 960)]);
        // A drag moves it two steps later and a row up, velocity and all: one undo step.
        let undo = a.studio.engine.can_undo();
        let _ = a.update(Message::Drums(DrumInput::Press { at: p, shift: false }));
        let _ = a.update(Message::Drums(DrumInput::Drag { at: Point::new(p.x + a.view.vp.width_of(300), p.y - 16.0) }));
        let _ = a.update(Message::Drums(DrumInput::Drag { at: Point::new(p.x + a.view.vp.width_of(480), p.y - 16.0) }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert_eq!(a.view.drum_sel, vec![(10, 1440)]);
        assert!(a.studio.drum_hits_full(t).contains(&(10, 1440, 240, 70, 0)), "{:?}", a.studio.drum_hits_full(t));
        assert!(!a.studio.drum_hits_of(t).contains(&(9, 960)));
        let _ = a.update(Message::Undo);
        assert!(a.studio.drum_hits_of(t).contains(&(9, 960)) && !a.studio.drum_hits_of(t).contains(&(10, 1440)), "one step");
        assert!(undo);
        let _ = a.update(Message::Redo);
        // A marquee on empty space takes what it touches.
        let from = Point::new(a.view.vp.x_of(1400), row_top(10) + 1.0);
        let _ = a.update(Message::Drums(DrumInput::Press { at: from, shift: false }));
        let _ = a.update(Message::Drums(DrumInput::Drag { at: Point::new(a.view.vp.x_of(2000), row_top(10) + 10.0) }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        let mut sel = a.view.drum_sel.clone();
        sel.sort_unstable();
        assert_eq!(sel, vec![(10, 1440), (10, 1920)]);
        // Esc, select all, delete (one step).
        let _ = a.update(Message::Escape);
        assert!(a.view.drum_sel.is_empty());
        let _ = a.update(Message::SelectAll);
        assert_eq!(a.view.drum_sel.len(), a.studio.drum_hits_of(t).len());
        let _ = a.update(Message::DeleteSelection);
        assert!(a.studio.drum_hits_of(t).is_empty());
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.drum_hits_of(t).len(), hits.len());
        // The editor above takes the keyboard back with a press there.
        let _ = a.update(Message::SelectAll);
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Press { at: Point::new(500.0, 300.0), shift: false }));
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Release { at: Point::new(500.0, 300.0) }));
        assert_eq!(a.view.focus, Focus::Notes);
        let _ = a.update(Message::DeleteSelection);
        assert_eq!(a.studio.drum_hits_of(t).len(), hits.len(), "delete acts on what was clicked last");
    }

    #[test]
    fn a_patterns_hits_are_not_selectable_and_the_draw_tool_still_paints() {
        use crate::state::Tool;
        let mut a = crate::app::roll::tests_support::app();
        let d = a.studio.base_drums;
        crate::app::pattern::tests::apply(&mut a, d.0, "shaker*4");
        let _ = a.update(Message::SetTool(Tool::Select));
        let p = Point::new(a.view.vp.x_of(960) + 2.0, row_top(12) + 4.0);
        let _ = a.update(Message::Drums(DrumInput::Press { at: p, shift: false }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert!(a.view.drum_sel.is_empty(), "a generated hit is read only");
        let _ = a.update(Message::SetTool(Tool::Draw));
        let _ = a.update(Message::Drums(DrumInput::Press { at: p, shift: false }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert!(a.studio.drum_hits_of(d).contains(&(12, 960)), "drawing: a click puts a hit");
    }
}
