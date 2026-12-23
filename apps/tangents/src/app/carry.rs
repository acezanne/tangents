//! Dragging notes or hits from one editor to another: a selection being moved with the select
//! tool in a piano roll (an instrument's lane, or the piano roll view) or on a drum grid can be
//! let go over another track's editor. While the pointer is over another editor the selection
//! stays where it was and a ghost follows the pointer ("4 notes → drums 2"); let go there, it
//! moves (alt or shift held: is copied) to that track, converted as a paste is (see
//! `note_clip`): the grabbed time follows the pointer, snapped to the target's grid, the rest
//! keeping their timing. One undo step covers both tracks. Let go anywhere else, it goes back.
//!
//! Every editor hears every pointer event (see `ui::margin`): while a move is held, the others
//! report the pointer over them (`CarryOver`) and a release on them (`CarryDrop`). The source's
//! release and the target's drop come in either order within one event; [`Tangents::carry_settle`]
//! after each message (and on the next tick, for a release with no drop) finishes it.
//!
//! The canvas takes no drops and starts none: copy and paste go to and from it.

use super::Tangents;
use super::note_clip::{Kind, NoteClip, PasteInto, bar_line, clip_of};
use crate::model::notes::NoteKey;
use crate::state::Focus;
use iced::Point;
use soundcraft_engine::model::TrackId;
use std::time::Instant;

/// An editor a drag can be let go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    /// The piano roll view (the active instrument's notes).
    Roll,
    /// A piano roll instrument's lane.
    Lane(u64),
    /// A drum track's grid.
    Drums(u64),
}

/// What is carried: a piano roll's notes or a drum grid's hits, as they were and are now.
#[derive(Clone, Debug)]
pub enum Carried {
    Notes { track: TrackId, origs: Vec<NoteKey>, now: Vec<NoteKey> },
    Hits { track: TrackId, from: Vec<(usize, i64)>, now: Vec<(usize, i64)> },
}

/// A released drag waiting for its drop (or the next tick).
#[derive(Clone, Debug)]
pub struct Held {
    pub what: Carried,
    pub key: String,
    /// Where the press was, across (the editors share the horizontal view).
    pub press_x: f32,
}

#[derive(Default)]
pub struct CarryState {
    /// The editor the pointer is over, there and in the window (for the ghost).
    pub over: Option<(Dest, Point, Point)>,
    pub dropped: Option<(Dest, Point, bool)>,
    pub held: Option<Held>,
}

impl Tangents {
    /// A selection is being moved in a piano roll or on a drum grid.
    pub(super) fn carrying(&self) -> bool {
        matches!(self.drag, Some(super::roll::Drag::Notes { resize: false, started: true, .. }))
            || matches!(self.drum_drag, Some(super::drums::DrumDrag::Move { .. }))
            || self.carry.held.is_some()
    }

    /// The source's own editor, as a destination (a drop there is a plain move).
    fn source_dest(&self) -> Dest {
        if matches!(self.drum_drag, Some(super::drums::DrumDrag::Move { .. })) {
            return Dest::Drums(self.studio.drums.0);
        }
        if self.studio.is_roll_track(self.studio.synth) { Dest::Lane(self.studio.synth.0) } else { Dest::Roll }
    }

    /// The pointer over `d` (none: it left).
    pub(super) fn carry_over(&mut self, d: Dest, at: Option<Point>, window: Point) {
        if !self.carrying() || d == self.source_dest() {
            return;
        }
        match at {
            Some(p) => self.carry.over = Some((d, p, window)),
            None if self.carry.over.is_some_and(|o| o.0 == d) => self.carry.over = None,
            None => {}
        }
    }

    pub(super) fn carry_drop(&mut self, d: Dest, at: Point, copy: bool) {
        if self.carrying() && d != self.source_dest() {
            self.carry.dropped = Some((d, at, copy));
        }
    }

    /// Whether the pointer is over another editor (the source holds its selection still).
    pub(super) fn carried_away(&self) -> bool {
        self.carry.over.is_some()
    }

    /// The source let go over another editor: held for the drop.
    pub(super) fn hold_carry(&mut self, what: Carried, key: String, press_x: f32) {
        self.carry.held = Some(Held { what, key, press_x });
    }

    /// After each message (`tick`: the clock's): a held drag and its drop make the move; a held
    /// drag with no drop by the next tick goes back.
    pub(super) fn carry_settle(&mut self, tick: bool) {
        if self.carry.held.is_none() {
            if !self.carrying() {
                self.carry.over = None;
                self.carry.dropped = None;
            }
            return;
        }
        match self.carry.dropped.take() {
            Some((d, at, copy)) => {
                if let Some(h) = self.carry.held.take() {
                    self.carry_apply(h, d, at, copy);
                }
                self.carry.over = None;
            }
            None if tick => {
                if let Some(h) = self.carry.held.take() {
                    let r = self.carry_back(&h);
                    self.report(r);
                    self.studio.end_gesture();
                }
                self.carry.over = None;
            }
            None => {}
        }
    }

    /// The source as it was before the drag (within the drag's gesture).
    fn carry_back(&mut self, h: &Held) -> Result<(), String> {
        match &h.what {
            Carried::Notes { origs, now, .. } => self.studio.change_notes(&h.key, now, origs),
            Carried::Hits { track, from, now } => self.studio.move_drum_hits(&h.key, *track, now, from),
        }
    }

    /// The carried selection as a clipboard (as it was before the drag), and its earliest start.
    fn carried_clip(&self, what: &Carried) -> (NoteClip, i64) {
        let bar = self.studio.ticks_per_bar();
        let items: Vec<(i64, u8, Kind)> = match what {
            Carried::Notes { track, origs, now } => {
                let clip = self.studio.instruments().iter().find(|i| i.track == *track).map(|i| i.clip);
                let vel = clip.map(|c| self.studio.shown_hand_notes_of(c)).unwrap_or_default();
                origs
                    .iter()
                    .zip(now)
                    .map(|(o, n)| {
                        let v = vel.iter().find(|x| x.0 == *n).map_or(crate::studio::VELOCITY, |x| x.1);
                        (o.start, v, Kind::Note { pitch: o.pitch, length: o.length })
                    })
                    .collect()
            }
            Carried::Hits { track, from, now } => {
                let full = self.studio.drum_hits_full(*track);
                from.iter()
                    .zip(now)
                    .filter_map(|(f, n)| full.iter().find(|x| (x.0, x.1) == *n).map(|x| (f.1, x.3, Kind::Hit { row: f.0, length: x.2, var: x.4 })))
                    .collect()
            }
        };
        let first = items.iter().map(|i| i.0).min().unwrap_or(0);
        let from = if let Carried::Hits { track, .. } = what { Some(*track) } else { None };
        (clip_of(&items, bar, from), first)
    }

    /// The drop: the source moved back (a copy) or emptied (a move), the clip put into `d`'s
    /// track from the pointer's time, all in the drag's gesture (one undo step).
    fn carry_apply(&mut self, h: Held, d: Dest, at: Point, copy: bool) {
        let (clip, first) = self.carried_clip(&h.what);
        let r = if copy {
            self.carry_back(&h)
        } else {
            match &h.what {
                Carried::Notes { now, .. } => self.studio.delete_notes(&h.key, now),
                Carried::Hits { track, now, .. } => self.studio.delete_drum_hits(&h.key, *track, now),
            }
        };
        if let Err(e) = r {
            self.report(Err(e));
            self.studio.end_gesture();
            return;
        }
        self.view.selection.clear();
        self.view.drum_sel.clear();
        let into = match d {
            Dest::Drums(t) => {
                self.focus_drums(TrackId(t));
                self.view.focus = Focus::Drums;
                PasteInto::Drums(TrackId(t))
            }
            Dest::Lane(t) => {
                self.edit_roll(TrackId(t));
                self.view.focus = Focus::Roll;
                PasteInto::Notes
            }
            Dest::Roll => {
                let i = self.studio.active;
                self.set_active(i);
                self.view.focus = Focus::Notes;
                PasteInto::Notes
            }
        };
        let total = self.studio.total_ticks();
        let steps = match into {
            PasteInto::Drums(t) => self.grid_of(t).steps_in(self.studio.ticks_per_bar()),
            PasteInto::Notes => self.steps(),
        };
        let shift = self.view.vp.ticks_at(at.x) - self.view.vp.ticks_at(h.press_x);
        let landed = steps.snap((first as f64 + shift).round() as i64).clamp(0, (total - 1).max(0));
        let base = bar_line(first, self.studio.ticks_per_bar()) + landed - first;
        let label = if copy { "copy" } else { "drop" };
        let n = self.put_clip_in(&clip, into, base, label, Some(&h.key));
        self.studio.end_gesture();
        let to = match into {
            PasteInto::Drums(t) => t,
            PasteInto::Notes => self.studio.synth,
        };
        if copy && n > 0 {
            let (from, places): (TrackId, Vec<(u8, i64)>) = match &h.what {
                Carried::Notes { track, origs, .. } => (*track, origs.iter().map(|o| (o.pitch, o.start)).collect()),
                Carried::Hits { track, from, .. } => (*track, from.iter().map(|x| (x.0 as u8, x.1)).collect()),
            };
            if from == to {
                use super::note_clip::Kind;
                let end = |p: &super::note_clip::Piece| match p.kind {
                    Kind::Note { length, .. } | Kind::Hit { length, .. } => p.at + length,
                };
                let last = clip.pieces.iter().map(end).max().unwrap_or(0);
                let start = clip.pieces.iter().map(|p| p.at).min().unwrap_or(0);
                self.autos_carry(from, first, first + last - start, landed - first);
            }
            self.link_copied(from, &places, to, landed - first);
        }
        let name = self.studio.engine.session().track(to).map(|t| t.name.clone()).unwrap_or_default();
        let what = if matches!(into, PasteInto::Drums(_)) { "hit" } else { "note" };
        let done = if copy { "copied" } else { "moved" };
        self.status = Some((format!("{done} {n} {what}{} to {name}", if n == 1 { "" } else { "s" }), Instant::now()));
    }

    /// The ghost that follows the pointer over another editor: how many, and where to.
    pub(super) fn carry_ghost(&self) -> Option<(Point, String)> {
        let (d, _, window) = self.carry.over?;
        let n = match (&self.drag, &self.drum_drag) {
            (Some(super::roll::Drag::Notes { origs, .. }), _) => (origs.len(), "note"),
            (_, Some(super::drums::DrumDrag::Move { from, .. })) => (from.len(), "hit"),
            _ => return None,
        };
        let to = match d {
            Dest::Drums(t) | Dest::Lane(t) => self.studio.engine.session().track(TrackId(t)).map(|x| x.name.clone()).unwrap_or_default(),
            Dest::Roll => "the piano roll".into(),
        };
        Some((window, format!("{} {}{} → {to}", n.0, n.1, if n.0 == 1 { "" } else { "s" })))
    }
}

impl Tangents {
    /// Screenshots: the first bar's hits selected and copied, four bars, the playhead in bar 3.
    pub(super) fn look_paste_setup(&mut self) -> bool {
        let bar = self.studio.ticks_per_bar();
        if self.studio.bars() < 4 && self.studio.action("bars", |s, k| s.set_bars(k, 4)).is_err() {
            return false;
        }
        self.view.drum_sel = self.studio.drum_hits_of(self.studio.drums).into_iter().filter(|h| h.1 < bar).collect();
        self.view.focus = Focus::Drums;
        if !self.copy_notes() {
            return false;
        }
        self.player.locate(self.studio.samples_at(2 * bar + bar / 3));
        let _ = self.update(super::Message::ZoomFit);
        true
    }

    /// Screenshots: a second drum track, a hit of the first dragged over it (its ghost).
    pub(super) fn look_carry_ghost(&mut self) -> bool {
        use crate::ui::drums::DrumInput;
        let _ = self.update(super::Message::AddDrumTrack);
        let first = self.studio.base_drums;
        let Some(other) = self.studio.drum_tracks().into_iter().map(|d| d.track).find(|t| *t != first) else { return false };
        self.focus_drums(first);
        let _ = self.update(super::Message::SetTool(crate::state::Tool::Select));
        let Some(h) = self.studio.drum_hits_of(first).first().copied() else { return false };
        let (rows, row_h, _, _) = self.drum_layout();
        let p = Point::new(self.view.vp.x_of(h.1) + 2.0, crate::model::drums::row_top_in(&rows, h.0, row_h).unwrap_or(0.0) + 4.0);
        let on = |t: TrackId, i: DrumInput| super::Message::OnDrums(t.0, Box::new(super::Message::Drums(i)));
        let _ = self.update(on(first, DrumInput::Press { at: p, shift: false }));
        let _ = self.update(on(first, DrumInput::Drag { at: Point::new(p.x + 40.0, p.y) }));
        let window = Point::new(420.0, 470.0);
        let _ = self.update(on(other, DrumInput::CarryOver { at: Some(p), window }));
        self.carrying()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Message;
    use crate::model::drums::row_top;
    use crate::state::Tool;
    use crate::ui::drums::DrumInput;
    use crate::ui::piano_roll::RollInput;

    fn on_drums(t: TrackId, i: DrumInput) -> Message {
        Message::OnDrums(t.0, Box::new(Message::Drums(i)))
    }

    #[test]
    fn notes_dragged_onto_a_drum_grid_move_there_as_hits_in_one_undo_step() {
        let mut a = crate::app::roll::tests_support::app();
        let t = a.studio.drums;
        let _ = a.update(Message::SetTool(Tool::Select));
        let n = NoteKey { pitch: 38, start: 480, length: 720 };
        a.studio.action("n", |s, k| s.add_notes_with(k, &[(n, 66)])).unwrap();
        let _ = a.update(Message::Tick(Instant::now()));
        let hits = a.studio.drum_hits_of(t);
        let r = a.view.roll().note_rect(&n);
        let from = Point::new(r.x + 4.0, r.y + r.height / 2.0);
        let _ = a.update(Message::Roll(RollInput::Press { at: from, shift: false }));
        let _ = a.update(Message::Roll(RollInput::Drag { at: Point::new(from.x + 30.0, from.y), shift: false }));
        assert!(a.carrying());
        // Over the drums: the ghost; the note waits.
        let over = Point::new(a.view.vp.x_of(4 * 240) + 3.0, row_top(3) + 4.0);
        let _ = a.update(on_drums(t, DrumInput::CarryOver { at: Some(over), window: Point::new(500.0, 700.0) }));
        let _ = a.update(Message::Roll(RollInput::Drag { at: Point::new(from.x + 60.0, from.y + 300.0), shift: false }));
        assert!(a.carry_ghost().is_some_and(|g| g.1.starts_with("1 note")), "{:?}", a.carry_ghost());
        // Let go there (the source's release first, then the grid's drop).
        let _ = a.update(Message::Roll(RollInput::Release { at: Point::new(from.x + 60.0, from.y + 300.0) }));
        let _ = a.update(on_drums(t, DrumInput::CarryDrop { at: over, copy: false }));
        assert!(!a.studio.notes().contains(&n) && a.studio.notes().iter().all(|x| x.pitch != 38), "moved away: {:?}", a.studio.notes());
        let full = a.studio.drum_hits_full(t);
        let landed = full.iter().find(|h| h.0 == 1 && !hits.contains(&(h.0, h.1))).copied();
        // The grabbed time follows the pointer: 30 px right of the note's start, snapped.
        let want =
            a.grid_of(t).steps_in(a.studio.ticks_per_bar()).snap(480 + (a.view.vp.ticks_at(over.x) - a.view.vp.ticks_at(from.x)).round() as i64);
        assert_eq!(landed.map(|h| (h.1, h.3)), Some((want, 66)), "a snare at the pointer's time, velocity kept");
        assert_eq!(a.view.drum_sel, vec![(1, want)]);
        // One undo step: the note back, the hit gone.
        let _ = a.update(Message::Undo);
        assert!(a.studio.notes().contains(&n));
        assert_eq!(a.studio.drum_hits_of(t), hits);
    }

    #[test]
    fn hits_copied_onto_the_roll_with_alt_stay_and_land_as_notes() {
        let mut a = crate::app::roll::tests_support::app();
        let t = a.studio.drums;
        let _ = a.update(Message::SetTool(Tool::Select));
        a.studio.action("h", |s, k| s.add_drum_hits(k, t, &[(7, 960, 240, 70, 0)])).unwrap();
        let _ = a.update(Message::Tick(Instant::now()));
        let p = Point::new(a.view.vp.x_of(960) + 2.0, row_top(7) + 4.0);
        let _ = a.update(on_drums(t, DrumInput::Press { at: p, shift: false }));
        let _ = a.update(on_drums(t, DrumInput::Drag { at: Point::new(p.x + 40.0, p.y) }));
        let over = Point::new(a.view.vp.x_of(1920) + 2.0, 200.0);
        let _ = a.update(Message::Roll(RollInput::CarryOver { at: Some(over), window: over }));
        // The drop first, then the grid's release; nothing settles before both.
        let _ = a.update(Message::Roll(RollInput::CarryDrop { at: over, copy: true }));
        let _ = a.update(on_drums(t, DrumInput::Release));
        assert!(a.studio.drum_hits_of(t).contains(&(7, 960)), "a copy: the hit stays where it was");
        let hh: Vec<NoteKey> = a.studio.notes().into_iter().filter(|n| n.pitch == 42).collect();
        assert_eq!(hh.len(), 1, "a closed hat as f#1: {:?}", a.studio.notes());
        assert_eq!(hh[0].length, a.steps().len(a.steps().index(hh[0].start)), "one grid step");
        // A drag let go nowhere goes back.
        let _ = a.update(on_drums(t, DrumInput::Press { at: p, shift: false }));
        let _ = a.update(on_drums(t, DrumInput::Drag { at: Point::new(p.x + 40.0, p.y) }));
        let _ = a.update(Message::Roll(RollInput::CarryOver { at: Some(over), window: over }));
        let _ = a.update(on_drums(t, DrumInput::Release));
        let _ = a.update(Message::Tick(Instant::now()));
        assert!(a.studio.drum_hits_of(t).contains(&(7, 960)) && !a.carrying());
    }

    #[test]
    fn hits_move_to_another_drum_track_and_notes_to_a_piano_roll_lane() {
        let mut a = crate::app::roll::tests_support::app();
        let _ = a.update(Message::SetTool(Tool::Select));
        let t = a.studio.drums;
        let _ = a.update(Message::AddDrumTrack);
        let other = a.studio.drum_tracks().into_iter().map(|d| d.track).find(|x| *x != t).unwrap();
        a.focus_drums(t);
        a.studio.action("h", |s, k| s.add_drum_hits(k, t, &[(1, 240, 240, 90, 0)])).unwrap();
        let _ = a.update(Message::Tick(Instant::now()));
        let p = Point::new(a.view.vp.x_of(240) + 2.0, row_top(1) + 4.0);
        let _ = a.update(on_drums(t, DrumInput::Press { at: p, shift: false }));
        let _ = a.update(on_drums(t, DrumInput::Drag { at: Point::new(p.x + 30.0, p.y) }));
        let _ = a.update(on_drums(other, DrumInput::CarryOver { at: Some(p), window: p }));
        let _ = a.update(on_drums(t, DrumInput::Release));
        let _ = a.update(on_drums(other, DrumInput::CarryDrop { at: p, copy: false }));
        assert!(!a.studio.drum_hits_of(t).contains(&(1, 240)));
        assert!(a.studio.drum_hits_full(other).contains(&(1, 240, 240, 90, 0)), "same row, time, length, velocity");
        assert_eq!(a.studio.drums, other, "the grid it went to is edited");
        // Notes from the piano roll view to a piano roll instrument's lane keep their pitches.
        let _ = a.update(Message::AddRollTrack);
        let lane = a.studio.roll_tracks()[0].track;
        a.set_active(0);
        let n = NoteKey { pitch: 67, start: 960, length: 480 };
        a.studio.action("n", |s, k| s.add_notes_with(k, &[(n, 80)])).unwrap();
        let _ = a.update(Message::Tick(Instant::now()));
        let r = a.view.roll().note_rect(&n);
        let from = Point::new(r.x + 4.0, r.y + r.height / 2.0);
        let _ = a.update(Message::Roll(RollInput::Press { at: from, shift: false }));
        let _ = a.update(Message::Roll(RollInput::Drag { at: Point::new(from.x + 20.0, from.y), shift: false }));
        let lane_msg = |i: RollInput| Message::OnRoll(lane.0, crate::app::roll_tracks::RollMsg::Lane(i));
        let _ = a.update(lane_msg(RollInput::CarryOver { at: Some(from), window: from }));
        let _ = a.update(Message::Roll(RollInput::Release { at: from }));
        let _ = a.update(lane_msg(RollInput::CarryDrop { at: from, copy: false }));
        assert_eq!(a.studio.synth, lane);
        assert!(a.studio.notes().iter().any(|x| x.pitch == 67 && x.start == 960 && x.length == 480), "{:?}", a.studio.notes());
    }

    #[test]
    fn the_look_ghost_step_holds_a_drag_over_another_grid() {
        let (studio, projects, _) = crate::app::Projects::boot(None);
        let mut a = Tangents::with(studio, projects);
        a.dialogs = false;
        let _ = a.update(Message::Roll(RollInput::Resized(iced::Size::new(1000.0, 600.0))));
        let ok = a.look_carry_ghost();
        assert!(ok, "a hit held: {:?}", a.drum_drag);
        assert!(a.carry_ghost().is_some());
        for _ in 0..3 {
            let _ = a.update(Message::Tick(Instant::now()));
            let _ = a.update(Message::Backstop(Instant::now()));
        }
        assert!(a.carry_ghost().is_some(), "still held: {:?} {:?}", a.drum_drag, a.carry.over);
    }
}
