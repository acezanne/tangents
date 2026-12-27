//! What pointer input on the piano roll does (the canvas only reports it):
//!
//! - on a note: select it (shift: add/remove), then drag its body to move the selection or its
//!   right end to resize it; with the draw tool a click (no drag) on a note removes it;
//! - on empty space, draw tool: paint a note on every grid step crossed; select tool: marquee;
//! - on the ruler: put the playhead there (drag scrubs); on the keys: play the key;
//! - wheel: scroll (shift or a sideways swipe: horizontally), cmd/ctrl: zoom around the pointer.
//!
//! A drag is one undo step (one merged gesture), however many engine edits it makes.

use super::{Part, Tangents};
use crate::model::grid::steps_crossed;
use crate::model::notes::{self, DRAG_THRESHOLD, NoteKey, PITCH_MAX, PITCH_MIN, RULER_H, Zone};
use crate::model::viewport::GUTTER;
use crate::state::Tool;
use crate::studio::VELOCITY;
use crate::ui::piano_roll::RollInput;
use iced::{Point, Rectangle};

#[derive(Debug, Clone)]
pub enum Drag {
    /// Moving or resizing `origs` by the grabbed note; `now` is where they are.
    Notes {
        resize: bool,
        at: Point,
        started: bool,
        origs: Vec<NoteKey>,
        grabbed: NoteKey,
        now: Vec<NoteKey>,
        key: String,
        remove_on_click: bool,
    },
    /// Painting with the draw tool: the last step and the notes made so far.
    Paint {
        step: i64,
        made: Vec<NoteKey>,
        key: String,
    },
    Marquee {
        from: Point,
        to: Point,
        base: Vec<NoteKey>,
        shift: bool,
    },
    Ruler,
    Keys,
    /// A lane's alt-drag on a note: the selection's velocities (as they were) follow the
    /// pointer up and down.
    Velocity {
        at: Point,
        origs: Vec<(NoteKey, u8)>,
        key: String,
    },
}

impl Drag {
    /// The marquee's rectangle, for drawing.
    pub fn marquee(&self) -> Option<Rectangle> {
        match self {
            Drag::Marquee { from, to, .. } => Some(notes::rect_from(*from, *to)),
            _ => None,
        }
    }
}

fn clamp_pitch(p: i32) -> u8 {
    u8::try_from(p.clamp(i32::from(PITCH_MIN), i32::from(PITCH_MAX))).unwrap_or(60)
}

impl Tangents {
    /// The active instrument's grid (its own, or the global one).
    pub(super) fn steps(&self) -> crate::model::grid::Steps {
        self.grid_of_active().steps_in(self.studio.ticks_per_bar())
    }

    /// The tool the piano rolls act with: on the canvas's screen (its lanes), the canvas tool's
    /// (select selects, the others draw, as the drum grids: see `drum_selecting`); in the
    /// piano roll editor, its own.
    pub(super) fn roll_tool(&self) -> Tool {
        match self.view.editor {
            crate::state::Editor::Canvas if self.view.canvas_tool == crate::state::CanvasTool::Select => Tool::Select,
            crate::state::Editor::Canvas => Tool::Draw,
            crate::state::Editor::Roll => self.view.tool,
        }
    }

    pub(super) fn roll_input(&mut self, input: RollInput) {
        match input {
            RollInput::Press { at, shift } => self.press(at, shift),
            RollInput::CarryOver { at, window } => self.carry_over(super::carry::Dest::Roll, at, window),
            RollInput::CarryDrop { at, copy } => self.carry_drop(super::carry::Dest::Roll, at, copy),
            RollInput::Outside { at, dist, shift } => {
                self.margin_candidate(super::margin::Owner::Roll, dist, super::Message::Roll(RollInput::Marquee { at, shift }));
            }
            RollInput::Hover(k) => self.hover_item(super::margin::Owner::Roll, k.map(super::tips::Item::Note)),
            RollInput::Marquee { at, shift } => {
                // Begun in the margin (see `margin`): on empty space, whatever is at `at`.
                self.view.popup = None;
                self.view.focus = crate::state::Focus::Notes;
                let base = if shift { self.view.selection.clone() } else { Vec::new() };
                self.drag = Some(Drag::Marquee { from: at, to: at, base, shift });
            }
            RollInput::Drag { at, shift } => self.drag_to(at, shift),
            RollInput::Header { x, free } => self.header_drag(x, free),
            RollInput::Release { at } => self.release(at),
            RollInput::Wheel { at, dx, dy, zoom, lines } => self.wheel(at, dx, dy, zoom, lines),
            RollInput::Bars(step) => self.bar_step(step),
            RollInput::AutoRepeat => self.toggle_roll_autorepeat(),
            RollInput::VelocityPress { at } => self.press_velocity(at),
            RollInput::TimingWheel { note, dx, dy, pixels, grid } => {
                self.timing_wheel(super::timing::Item::Note(self.studio.synth_clip, note), dx, dy, pixels, grid);
            }
            RollInput::AltPress { note } => self.timing_alt_press(super::timing::Item::Note(self.studio.synth_clip, note)),
            // A lane's own (see `roll_tracks`).
            RollInput::Control(_) | RollInput::RowsWheel { .. } => {}
            RollInput::Resized(size) => {
                self.view.roll_size = size;
                self.view.canvas_row_h = self.canvas_row_h_now();
                self.fit_if_needed();
                if self.view.needs_centre && size.height > RULER_H {
                    let all: Vec<NoteKey> = self.notes.iter().chain(&self.ghosts).copied().collect();
                    let (lo, hi) = notes::initial_range(&all);
                    self.view.scroll_y = self.view.roll().centred_on(lo, hi, size.height);
                    self.view.needs_centre = false;
                }
                self.clamp_view();
            }
        }
    }

    /// The editors' and lanes' wheel: with `zoom` (cmd/ctrl held) the horizontal zoom about
    /// `at` (gliding; see `zoom::zoom_wheel`), else scrolling. `lines`: a mouse's notches.
    pub(super) fn wheel(&mut self, at: Point, dx: f32, dy: f32, zoom: bool, lines: bool) {
        let total = self.studio.total_ticks();
        let w = self.view.avail();
        if zoom {
            self.zoom_wheel(at.x, dy, lines);
            return;
        }
        let (h, v) = if dx.abs() > dy.abs() { (dx, 0.0) } else { (0.0, dy) };
        self.view.vp = self.view.vp.scrolled(h, total, w);
        self.scroll_glide();
        let max = self.view.roll().max_scroll_y(self.view.roll_size.height);
        self.view.scroll_y = (self.view.scroll_y + v).clamp(0.0, max);
    }

    fn press(&mut self, at: Point, shift: bool) {
        self.view.popup = None;
        self.view.focus = crate::state::Focus::Notes;
        if at.y < self.view.roll_top {
            if at.x >= GUTTER {
                self.drag = Some(Drag::Ruler);
                self.header_press(at);
            }
            return;
        }
        let v = self.view.roll();
        if at.x < GUTTER {
            let p = v.pitch_at(at.y);
            if (i32::from(PITCH_MIN)..=i32::from(PITCH_MAX)).contains(&p) {
                self.drag = Some(Drag::Keys);
                self.hold_key(Some(clamp_pitch(p)));
            }
            return;
        }
        if let Some((n, zone)) = notes::hit_test(&self.notes, at, &v) {
            if self.knife_on() {
                self.knife_note(n);
                return;
            }
            self.press_note(n, zone, at, shift);
            return;
        }
        // The knife cuts notes only: a press beside them draws nothing.
        if self.knife_on() {
            return;
        }
        match self.roll_tool() {
            Tool::Select => {
                let base = if shift { self.view.selection.clone() } else { Vec::new() };
                self.drag = Some(Drag::Marquee { from: at, to: at, base, shift });
            }
            Tool::Draw => {
                let total = self.studio.total_ticks();
                let t = v.vp.ticks_at(at.x);
                let pitch = v.pitch_at(at.y);
                if t < 0.0 || t >= total as f64 || !(i32::from(PITCH_MIN)..=i32::from(PITCH_MAX)).contains(&pitch) {
                    return;
                }
                let step = self.steps().index(t as i64);
                let key = self.studio.gesture("draw");
                self.drag = Some(Drag::Paint { step, made: Vec::new(), key });
                self.paint_at(step, clamp_pitch(pitch));
            }
        }
    }

    /// Alt on a note (a lane): its velocity, and the selection's if it is in it, to drag.
    fn press_velocity(&mut self, at: Point) {
        self.view.popup = None;
        let v = self.view.roll();
        let Some((n, _)) = notes::hit_test(&self.notes, at, &v) else { return };
        if !self.view.selection.contains(&n) {
            self.view.selection = vec![n];
        }
        let sel = notes::resolve(&self.view.selection, &self.notes);
        let all = self.studio.shown_hand_notes_of(self.studio.synth_clip);
        let origs: Vec<(NoteKey, u8)> = all.into_iter().filter(|x| sel.contains(&x.0)).collect();
        let key = self.studio.gesture("velocity");
        self.drag = Some(Drag::Velocity { at, origs, key });
    }

    fn press_note(&mut self, n: NoteKey, zone: Zone, at: Point, shift: bool) {
        let selected = self.view.selection.contains(&n);
        let mut remove_on_click = false;
        if self.roll_tool() == Tool::Draw {
            if !selected {
                self.view.selection = vec![n];
            }
            remove_on_click = true;
        } else if shift {
            if selected {
                if let Some(i) = self.view.selection.iter().position(|s| *s == n) {
                    self.view.selection.remove(i);
                }
                return;
            }
            self.view.selection.push(n);
        } else if !selected {
            self.view.selection = vec![n];
        }
        let origs = notes::resolve(&self.view.selection, &self.notes);
        let origs = if origs.is_empty() { vec![n] } else { origs };
        self.audition(Part::Synth, n.pitch);
        let key = self.studio.gesture(if zone == Zone::End { "resize" } else { "move" });
        self.drag = Some(Drag::Notes { resize: zone == Zone::End, at, started: false, now: origs.clone(), origs, grabbed: n, key, remove_on_click });
    }

    /// Adds a note at grid step `s` unless one starts there.
    fn paint_at(&mut self, s: i64, pitch: u8) {
        // A piano roll instrument snapping to its scale: drawn on the scale's rows.
        let pitch = self.roll_snap(self.studio.synth).map_or(pitch, |m| m[usize::from(pitch & 0x7F)]);
        let steps = self.steps();
        let total = self.studio.total_ticks();
        let start = steps.at(s);
        let step = steps.len(s);
        if start < 0 || start >= total || notes::has_note_at(&self.notes, pitch, start) {
            return;
        }
        let Some(Drag::Paint { key, .. }) = &self.drag else { return };
        let key = key.clone();
        let n = NoteKey { pitch, start, length: step.min(total - start) };
        let r = self.studio.add_note(&key, &n);
        if r.is_ok() {
            self.notes.push(n);
            if let Some(Drag::Paint { made, .. }) = &mut self.drag {
                made.push(n);
                self.view.selection = made.clone();
            }
            self.audition(Part::Synth, pitch);
        }
        self.report(r);
    }

    fn drag_to(&mut self, at: Point, _shift: bool) {
        let v = self.view.roll();
        match self.drag.take() {
            Some(Drag::Ruler) => {
                self.header_drag(at.x, false);
                self.drag = Some(Drag::Ruler);
            }
            Some(Drag::Keys) => {
                let p = clamp_pitch(v.pitch_at(at.y));
                if self.held_key != Some(p) {
                    self.hold_key(Some(p));
                }
                self.drag = Some(Drag::Keys);
            }
            Some(Drag::Marquee { from, base, shift, .. }) => {
                let hits = notes::notes_in(&self.notes, &notes::rect_from(from, at), &v);
                let mut sel = if shift { base.clone() } else { Vec::new() };
                for h in hits {
                    if !sel.contains(&h) {
                        sel.push(h);
                    }
                }
                self.view.selection = sel;
                self.drag = Some(Drag::Marquee { from, to: at, base, shift });
            }
            Some(Drag::Paint { step, made, key }) => {
                let total = self.studio.total_ticks();
                let t = v.vp.ticks_at(at.x).clamp(0.0, (total - 1) as f64);
                let s = self.steps().index(t as i64);
                let pitch = clamp_pitch(v.pitch_at(at.y));
                self.drag = Some(Drag::Paint { step: s, made, key });
                if s != step {
                    for c in steps_crossed(step, s) {
                        self.paint_at(c, pitch);
                    }
                }
            }
            Some(Drag::Velocity { at: from, origs, key }) => {
                // A point up is about one velocity step louder.
                let d = ((from.y - at.y) * 0.75).round() as i32;
                let want: Vec<(NoteKey, u8)> = origs.iter().map(|(n, v)| (*n, (i32::from(*v) + d).clamp(1, 127) as u8)).collect();
                let clip = self.studio.synth_clip;
                let r = self.studio.set_velocities(&key, clip, &want);
                self.report(r);
                self.drag = Some(Drag::Velocity { at: from, origs, key });
            }
            Some(Drag::Notes { resize, at: from, started, origs, grabbed, now, key, remove_on_click }) => {
                let started = started || at.distance(from) >= DRAG_THRESHOLD;
                // Over another editor (see `carry`) the notes wait where they are.
                let now = if started && !self.carried_away() { self.drag_notes(resize, from, at, &origs, &grabbed, &now, &key) } else { now };
                self.drag = Some(Drag::Notes { resize, at: from, started, origs, grabbed, now, key, remove_on_click });
            }
            None => {}
        }
    }

    /// One step of a move or resize drag; returns where the notes are now.
    #[allow(clippy::too_many_arguments)]
    fn drag_notes(&mut self, resize: bool, from: Point, at: Point, origs: &[NoteKey], grabbed: &NoteKey, now: &[NoteKey], key: &str) -> Vec<NoteKey> {
        let v = self.view.roll();
        let step = self.steps();
        let total = self.studio.total_ticks();
        let raw = v.vp.ticks_at(at.x) - v.vp.ticks_at(from.x);
        let target = if resize {
            notes::resized(origs, notes::resize_delta(origs, grabbed, raw, step, total))
        } else {
            let (dt, dp) = notes::move_delta(origs, grabbed, raw, v.pitch_at(at.y) - v.pitch_at(from.y), step, total);
            // Snapping to its scale, the grabbed note lands on a scale row; the others move with
            // it, as far (their intervals kept; each sounds snapped).
            let dp = match self.roll_snap(self.studio.synth) {
                Some(m) if dp != 0 => {
                    let to = (i32::from(grabbed.pitch) + dp).clamp(i32::from(PITCH_MIN), i32::from(PITCH_MAX));
                    let landed = i32::from(m[to as usize]) - i32::from(grabbed.pitch);
                    let (lo, hi) = (origs.iter().map(|n| n.pitch).min().unwrap_or(0), origs.iter().map(|n| n.pitch).max().unwrap_or(0));
                    if i32::from(lo) + landed >= i32::from(PITCH_MIN) && i32::from(hi) + landed <= i32::from(PITCH_MAX) { landed } else { dp }
                }
                _ => dp,
            };
            notes::shifted(origs, dt, dp)
        };
        if target == now {
            return now.to_vec();
        }
        let r = self.studio.change_notes(key, now, &target);
        if r.is_err() {
            self.report(r);
            return now.to_vec();
        }
        if !resize {
            let i = origs.iter().position(|o| o == grabbed).unwrap_or(0);
            if let (Some(a), Some(b)) = (now.get(i), target.get(i))
                && a.pitch != b.pitch
            {
                self.audition(Part::Synth, b.pitch);
            }
        }
        // Keep the selection on the moved notes.
        self.view.selection = target.clone();
        self.notes = self.studio.notes();
        target
    }

    fn release(&mut self, _at: Point) {
        match self.drag.take() {
            Some(Drag::Keys) => self.hold_key(None),
            Some(Drag::Ruler) => self.header_release(),
            Some(Drag::Marquee { from, to, shift, .. }) if !shift && from.distance(to) < DRAG_THRESHOLD => {
                self.view.selection.clear();
                // A click on the empty grid while stopped: the playhead there (where a paste
                // goes, see `note_clip`).
                if !self.player.is_playing() {
                    self.seek(to.x);
                }
            }
            Some(Drag::Paint { made, .. }) => {
                self.studio.end_gesture();
                self.sync();
                self.suggest_roll(&made);
            }
            Some(Drag::Velocity { .. }) => self.studio.end_gesture(),
            Some(Drag::Notes { resize: false, started: true, at, origs, now, key, .. }) if self.carried_away() => {
                // Let go over another editor: held for its drop (see `carry`).
                let what = super::carry::Carried::Notes { track: self.studio.synth, origs, now };
                self.hold_carry(what, key, at.x);
            }
            Some(Drag::Notes { started, grabbed, remove_on_click, .. }) => {
                self.studio.end_gesture();
                if !started && remove_on_click {
                    let r = self.studio.action("delete", |s, k| s.delete_notes(k, &[grabbed]));
                    self.report(r);
                }
            }
            _ => {}
        }
    }

    /// Puts the playhead under `x` (snapped to the grid).
    pub(super) fn seek(&mut self, x: f32) {
        let total = self.studio.total_ticks();
        let t = (self.view.vp.ticks_at(x).max(0.0) as i64).min(total - 1);
        let t = self.steps().snap(t).clamp(0, total - 1);
        self.player.locate(self.studio.samples_at(t));
    }

    /// Holds a key of the gutter (or lets go).
    pub(super) fn hold_key(&mut self, pitch: Option<u8>) {
        let ch = self.studio.channel();
        if let Some(p) = self.held_key.take() {
            self.audition.release(ch, p);
        }
        if let Some(p) = pitch {
            self.audition.hold(ch, p, VELOCITY);
            self.held_key = Some(p);
        }
    }

    /// Briefly sounds a pitch on a track.
    pub(super) fn audition(&mut self, part: Part, pitch: u8) {
        let ch = match part {
            Part::Synth => self.studio.channel(),
            Part::Drums => self.studio.audition_channel(self.studio.drums),
        };
        self.audition.play(ch, pitch, VELOCITY, super::audition::LENGTH);
    }

    /// Arrow keys: move the selection by grid steps or beats, or by semitones.
    pub(super) fn nudge(&mut self, n: super::keys::Nudge) {
        if self.view.selection.is_empty() {
            return;
        }
        let sel = notes::resolve(&self.view.selection, &self.notes);
        let from = sel.iter().map(|n| n.start).min().unwrap_or(0);
        let dt = self.steps().shift(from, n.steps) - from + n.beats * self.studio.ticks_per_beat();
        let Some(moved) = notes::nudge(&sel, dt, n.semitones, self.studio.total_ticks()) else { return };
        let r = self.studio.action("nudge", |s, k| s.change_notes(k, &sel, &moved));
        if r.is_ok() {
            self.view.selection = moved.clone();
            if n.semitones != 0
                && let Some(top) = moved.iter().map(|m| m.pitch).max()
            {
                self.audition(Part::Synth, top);
            }
        }
        self.report(r);
    }
}

#[cfg(test)]
pub mod tests_support {
    use crate::app::{Message, Projects, Tangents};
    use crate::ui::piano_roll::RollInput;
    use iced::Size;

    /// An app on a new project (no store), its editors 1000×600.
    pub fn app() -> Tangents {
        let (studio, projects, _) = Projects::boot(None);
        let mut app = Tangents::with(studio, projects);
        // No system dialogs in tests.
        app.dialogs = false;
        // The piano roll view (not offered, see `state::ROLL_VIEW`), as its tests use it.
        app.set_editor(crate::state::Editor::Roll);
        let _ = app.update(Message::Roll(RollInput::Resized(Size::new(1000.0, 600.0))));
        app
    }

    /// So, with auto-automate in it, whatever `autoauto::AUTO_AUTOMATE_AVAILABLE` says.
    pub fn auto_app() -> Tangents {
        let mut app = app();
        app.auto.available = true;
        app
    }
}

#[cfg(test)]
mod tests {
    use super::tests_support::app;
    use crate::app::{Message, Tangents};
    use crate::model::notes::{NoteKey, RULER_H};
    use crate::model::viewport::GUTTER;
    use crate::state::Tool;
    use crate::ui::piano_roll::RollInput;
    use iced::Point;

    /// The point of `pitch` at tick `t` (row middle).
    fn at(app: &Tangents, pitch: u8, t: i64) -> Point {
        let v = app.view.roll();
        Point::new(v.vp.x_of(t) + 1.0, v.y_of(pitch) + v.row_h / 2.0)
    }

    fn click(app: &mut Tangents, p: Point, shift: bool) {
        let _ = app.update(Message::Roll(RollInput::Press { at: p, shift }));
        let _ = app.update(Message::Roll(RollInput::Release { at: p }));
    }

    fn drag(app: &mut Tangents, a: Point, b: Point) {
        let _ = app.update(Message::Roll(RollInput::Press { at: a, shift: false }));
        let mid = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        let _ = app.update(Message::Roll(RollInput::Drag { at: mid, shift: false }));
        let _ = app.update(Message::Roll(RollInput::Drag { at: b, shift: false }));
        let _ = app.update(Message::Roll(RollInput::Release { at: b }));
    }

    const S: i64 = 240;

    #[test]
    fn draw_move_resize_delete_and_undo() {
        let mut a = app();
        assert!(a.studio.notes().is_empty());
        // Draw: a click makes one grid-step note, selected.
        let p0 = at(&a, 60, 2 * S + 10);
        click(&mut a, p0, false);
        let n = NoteKey { pitch: 60, start: 2 * S, length: S };
        assert_eq!(a.studio.notes(), vec![n]);
        assert_eq!(a.view.selection, vec![n]);
        // Move it right two steps and up a semitone.
        let (p0, p1) = (at(&a, 60, 2 * S + 20), at(&a, 61, 4 * S + 20));
        drag(&mut a, p0, p1);
        let moved = NoteKey { pitch: 61, start: 4 * S, length: S };
        assert_eq!(a.studio.notes(), vec![moved]);
        // Resize by its end.
        let v = a.view.roll();
        let end = Point::new(v.vp.x_of(moved.end()) - 1.0, v.y_of(61) + v.row_h / 2.0);
        drag(&mut a, end, Point::new(end.x + v.vp.width_of(2 * S), end.y));
        assert_eq!(a.studio.notes(), vec![NoteKey { length: 3 * S, ..moved }]);
        // Each gesture is one undo step.
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.notes(), vec![moved]);
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.notes(), vec![n]);
        assert_eq!(a.view.selection, vec![n], "the selection follows the note through undo");
        // A click on a note with the draw tool removes it.
        let p0 = at(&a, 60, 2 * S + 30);
        click(&mut a, p0, false);
        assert!(a.studio.notes().is_empty());
        assert!(a.status.is_none(), "{:?}", a.status);
    }

    #[test]
    fn painting_a_drag_is_one_step_and_select_tool_marquees() {
        let mut a = app();
        let (p0, p1) = (at(&a, 64, 10), at(&a, 64, 3 * S + 10));
        drag(&mut a, p0, p1);
        assert_eq!(a.studio.notes().len(), 4, "one note per step crossed");
        let _ = a.update(Message::SetTool(Tool::Select));
        // Click on empty space clears; marquee picks.
        let p0 = at(&a, 40, 10);
        click(&mut a, p0, false);
        assert!(a.view.selection.is_empty());
        let v = a.view.roll();
        drag(&mut a, Point::new(GUTTER + 2.0, v.y_of(66)), Point::new(v.vp.x_of(2 * S) - 4.0, v.y_of(63)));
        assert_eq!(a.view.selection.len(), 2);
        // Shift-click adds, delete removes the selection.
        let p0 = at(&a, 64, 3 * S + 10);
        click(&mut a, p0, true);
        assert_eq!(a.view.selection.len(), 3);
        let _ = a.update(Message::DeleteSelection);
        assert_eq!(a.studio.notes().len(), 1);
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.notes().len(), 4);
        let _ = a.update(Message::Undo);
        assert!(a.studio.notes().is_empty(), "the whole painted drag goes in one undo");
    }

    #[test]
    fn arrows_nudge_and_bars_grow_from_the_tail() {
        let mut a = app();
        let p0 = at(&a, 60, 0);
        click(&mut a, p0, false);
        let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 1, beats: 0, semitones: 0 }));
        let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 0, semitones: 12 }));
        assert_eq!(a.studio.notes(), vec![NoteKey { pitch: 72, start: S, length: S }]);
        // Out of range: refused, nothing changes.
        let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: -5, beats: 0, semitones: 0 }));
        assert_eq!(a.studio.notes()[0].start, S);
        let _ = a.update(Message::Roll(RollInput::Bars(crate::model::bars::BarStep::Add)));
        assert_eq!(a.studio.bars(), 2);
        let _ = a.update(Message::Roll(RollInput::Bars(crate::model::bars::BarStep::Remove)));
        assert_eq!(a.studio.bars(), 1);
        // The ruler moves the playhead.
        let x = a.view.vp.x_of(960);
        let _ = a.update(Message::Roll(RollInput::Press { at: Point::new(x, RULER_H / 2.0), shift: false }));
        let _ = a.update(Message::Roll(RollInput::Release { at: Point::new(x, RULER_H / 2.0) }));
        assert_eq!(a.studio.ticks_at(a.player.position()), 960);
    }
}
