//! What pointer input on the drum grid does: a press on a cell toggles its hit, and dragging
//! along the row does the same to every cell crossed (all on, or all off, as the first). A press
//! on a row's name mutes or unmutes it (not an undo step); one on the speaker at the gutter's
//! right edge plays it, muted or not. The grid is the piano roll's grid step. One drag, one undo
//! step. Each drum track has its grid; its input arrives through `Message::OnDrums`, which makes
//! it the edited drum track first. Adding and removing drum tracks is here too.

use super::{Part, Tangents};
use crate::model::drums::{GutterZone, gutter_zone, row_at_in};
use crate::model::grid::steps_crossed;
use crate::ui::drums::DrumInput;
use iced::Point;

#[derive(Debug, Clone)]
pub struct Paint {
    row: usize,
    step: i64,
    on: bool,
    key: String,
}

impl Tangents {
    pub(super) fn drum_input(&mut self, input: DrumInput) {
        match input {
            DrumInput::Press { at } => self.drum_press(at),
            DrumInput::Drag { at } => self.drum_drag(at),
            DrumInput::Release => {
                if self.paint.take().is_some() {
                    self.studio.end_gesture();
                }
                self.held_row = None;
            }
            DrumInput::Wheel { at, dx, dy, zoom } => {
                // Vertical wheel scrolls time here: the drum rows do not scroll.
                let (dx, dy) = if zoom { (0.0, dy) } else { (if dx.abs() > dy.abs() { dx } else { dy }, 0.0) };
                self.wheel(at, dx, dy, zoom);
            }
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

    fn drum_press(&mut self, at: Point) {
        self.view.popup = None;
        let rows = self.drum_rows(self.studio.drums);
        let Some(row) = row_at_in(&rows, at.y, self.drum_row_h()) else { return };
        let note = self.studio.drum_map().note(row);
        match gutter_zone(at.x) {
            Some(GutterZone::Audition) => {
                // Live MIDI: the row mutes filter only the clip's notes, so this always sounds.
                self.held_row = Some(row);
                self.audition(Part::Drums, note);
                return;
            }
            Some(GutterZone::Name) => {
                self.studio.toggle_row_mute(row);
                self.projects.note_row_mutes(&self.studio);
                return;
            }
            None => {}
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
        self.paint = Some(Paint { row, step, on, key });
        self.drum_cell(step);
        if on {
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

    /// Applies the paint to the cell at step `s` of its row.
    fn drum_cell(&mut self, s: i64) {
        let Some(Paint { row, on, key, .. }) = self.paint.clone() else { return };
        let steps = self.drum_steps();
        if s < 0 || steps.at(s) >= self.studio.total_ticks() {
            return;
        }
        let r = self.studio.set_drum_hit(&key, row, steps.at(s), steps.len(s), on).map(drop);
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
        let _ = a.update(Message::Drums(DrumInput::Press { at: snare }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert!(a.studio.drum_hits().contains(&(1, 0)));
        // A drag along the hi-hat row paints four sixteenths.
        let y = row_top(7) + 4.0;
        let _ = a.update(Message::Drums(DrumInput::Press { at: Point::new(x(&a, 0), y) }));
        let _ = a.update(Message::Drums(DrumInput::Drag { at: Point::new(x(&a, 3 * 240), y) }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert_eq!(a.studio.drum_hits().iter().filter(|h| h.0 == 7).count(), 4);
        // A click on a kick takes it away.
        let _ = a.update(Message::Drums(DrumInput::Press { at: Point::new(x(&a, q), row_top(0) + 4.0) }));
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
        let _ = a.update(Message::Drums(DrumInput::Press { at: Point::new(14.0, y) }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert!(a.studio.row_mutes()[0], "the name mutes");
        assert!(a.studio.muted_pitches() & (1u128 << kick) != 0, "the kick's pitch is filtered");
        assert_eq!(a.studio.engine.can_undo(), undoable, "not an undo step");
        let _ = a.update(Message::Drums(DrumInput::Press { at: Point::new(GUTTER - 6.0, y) }));
        assert_eq!(a.held_row, Some(0), "the speaker plays the row");
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert!(a.studio.row_mutes()[0], "and leaves its mute alone");
        let _ = a.update(Message::Drums(DrumInput::Press { at: Point::new(14.0, y) }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert!(!a.studio.row_mutes()[0]);
        assert_eq!(a.studio.muted_pitches(), 0);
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
        let _ = a.update(Message::OnDrums(t.0, Box::new(Message::Drums(DrumInput::Press { at: Point::new(x, y) }))));
        let _ = a.update(Message::OnDrums(t.0, Box::new(Message::Drums(DrumInput::Release))));
        assert_eq!((a.studio.drum_hits_of(t), a.studio.drum_hits_of(base)), (vec![(1, 0)], base_hits));
        // Its own row mutes; the keys keep to the default's pads.
        let _ = a.update(Message::OnDrums(t.0, Box::new(Message::Drums(DrumInput::Press { at: Point::new(14.0, y) }))));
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
        let dir = std::env::temp_dir().join(format!("tangents-drums2-{}", crate::model::project::new_id()));
        let store = crate::model::project::Store::new(dir.clone());
        let meta = crate::model::project::ProjectFile::new(crate::model::project::new_id(), crate::model::project::now());
        let id = meta.id.clone();
        a.projects = crate::app::Projects::new(Some(store.clone()), meta, a.studio.engine.revision);
        a.projects.note_row_mutes(&a.studio);
        a.projects.toggle_hide_unused(t);
        a.projects.save(&mut a.studio).unwrap();
        let (o, m) = crate::app::Projects::load(&store, &id).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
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
        let reopened = Tangents::with(a.studio, a.projects);
        let tracks = reopened.studio.drum_tracks();
        assert_eq!(tracks.len(), 3);
        for d in &tracks {
            assert!(reopened.drum_caches.contains_key(&d.track), "layers of their own before any edit");
            assert_eq!(reopened.all_hits.get(&d.track), Some(&reopened.studio.drum_hits_of(d.track)));
        }
        assert_eq!(reopened.drum_caches.len(), 3);
    }
}
