//! Duplicating a track: an instrument, a drum track or an audio track, from its header (drum
//! tracks) or the inspector's (every track; not main, not the aux returns). The engine copies the
//! track as the session has it (see `crate::duplicate`); here comes the rest tangents keeps of a
//! track: its own settings (key, scale, grid, shuffle, chord role, MIDI out, code pattern and the
//! text in its editor, an audio track's loop window, phase, stretch, grain, keep pitch, keep
//! playing), its colour if it was given one, its row mutes, "hide unused", fold and play/stop,
//! and an instrument's canvas shapes (linked copies, see `model::link`). One undo step (the settings and shapes ride on a canvas
//! mark, as every shape edit does).
//!
//! The copy is the inspected track, and what it plays is selected, ready to be cleared: a drum
//! track's hits on its grid, an instrument's shapes on the canvas and hand-placed notes in the
//! piano roll. No plugin window opens.
//!
//! **Split off to a new track** (the canvas' and the piano roll's right-click menu, with a
//! selection): the same duplicate, holding only the selection, which leaves the original track
//! ([`Split`]). The copy is everything the duplicate is (instrument and its settings, effects,
//! strip, sends, colour, automation lanes, name) but what it plays: the selected canvas shapes
//! (moved, not copied: they keep their ids, so their transforms' automation and their group
//! paths go with them, and a group split between the tracks stays one group across them), or
//! the selected hand-drawn notes (with velocity and timing). Its own code pattern and kept take
//! stay with the original. A selection on several instruments is refused (one at a time), as is
//! a split while a take records or a song part plays. One undo step; the copy is active with
//! what moved selected.

use super::Tangents;
use crate::model::mix::Channel;
use crate::model::settings;
use crate::model::shapes::Shape;
use crate::state::Focus;
use soundcraft_engine::model::TrackId;

/// What a split off copy holds (see the module notes).
#[derive(Clone, Debug, PartialEq)]
pub enum Split {
    /// These canvas shapes (places in the list), all instrument `i`'s.
    Shapes(Vec<usize>),
    /// These notes of the track (as the roll shows them).
    Notes(Vec<crate::model::notes::NoteKey>),
}

/// The canvas shapes with a new instrument right after `i` (the later instruments move up one)
/// holding the shapes at `sel` (instrument `i`'s), and where they are.
pub fn with_split_shapes(shapes: &[Shape], i: usize, sel: &[usize]) -> (Vec<Shape>, Vec<usize>) {
    let out = shapes
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let mut s = s.clone();
            if s.inst > i || (s.inst == i && sel.contains(&k)) {
                s.inst += 1;
            }
            s
        })
        .collect();
    let mut at: Vec<usize> = sel.iter().copied().filter(|k| shapes.get(*k).is_some_and(|s| s.inst == i)).collect();
    at.sort_unstable();
    at.dedup();
    (out, at)
}

/// The canvas shapes with instrument `i`'s copied to a new instrument right after it (the later
/// instruments move up one), and where the copies are.
pub fn with_copied_shapes(shapes: &[Shape], i: usize) -> (Vec<Shape>, Vec<usize>) {
    let mut out: Vec<Shape> = shapes
        .iter()
        .cloned()
        .map(|mut s| {
            if s.inst > i {
                s.inst += 1;
            }
            s
        })
        .collect();
    let first = out.len();
    out.extend(shapes.iter().filter(|s| s.inst == i).cloned().map(|mut s| {
        s.inst = i + 1;
        s
    }));
    // Linked to what they copy (see `model::link`).
    let of: Vec<usize> = (0..shapes.len()).filter(|k| shapes[*k].inst == i).collect();
    of.iter().enumerate().for_each(|(k, o)| crate::model::link::join(&mut out, *o, first + k));
    let at = (first..out.len()).collect();
    (out, at)
}

impl Tangents {
    /// Duplicates `ch`'s track (nothing for main or an aux return).
    pub(super) fn duplicate_channel(&mut self, ch: Channel) {
        if matches!(ch, Channel::Main | Channel::Aux(_)) {
            return;
        }
        if let Some(t) = self.studio.channel_track(ch) {
            self.duplicate_track(t);
        }
    }

    /// Duplicates track `t` (see the module notes) and returns the copy; at the tracks' limit
    /// it says so and adds nothing.
    pub(super) fn duplicate_track(&mut self, t: TrackId) -> Option<TrackId> {
        self.duplicate_split(t, None)
    }

    /// The selection split off to a new track (see the module notes): the canvas' selected
    /// shapes (`shapes`), else the piano roll's selected notes. A refusal says why.
    pub(super) fn split_off(&mut self, shapes: bool) {
        let why = |s: &mut Self, w: &str| s.status = Some((format!("can't: {w}"), std::time::Instant::now()));
        if self.roll_rec.take.is_some() || self.rec.take.is_some() || self.rec.lane.is_some() || self.sections.take.is_some() {
            return why(self, "a take is recording: keep it or throw it away first");
        }
        if self.sections.play.is_some() && self.sec_playing() {
            return why(self, "a song part is playing: stop it first");
        }
        if shapes {
            let sel = self.view.shape_sel.clone();
            let insts: Vec<usize> = sel.iter().filter_map(|k| self.canvas.shapes.get(*k)).map(|s| s.inst).collect();
            let Some(&i) = insts.first() else { return };
            if insts.iter().any(|x| *x != i) {
                return why(self, "the shapes are on more than one instrument: split one at a time");
            }
            let Some(t) = self.studio.instruments().get(i).map(|x| x.track) else { return };
            self.duplicate_split(t, Some(Split::Shapes(sel)));
        } else {
            let sel = crate::model::notes::resolve(&self.view.selection, &self.notes);
            if sel.is_empty() {
                return;
            }
            self.duplicate_split(self.studio.synth, Some(Split::Notes(sel)));
        }
    }

    /// [`Tangents::duplicate_track`], the copy holding only `split` if given (see the module
    /// notes).
    fn duplicate_split(&mut self, t: TrackId, split: Option<Split>) -> Option<TrackId> {
        self.view.popup = None;
        if let Err(e) = self.studio.room_for_a_track() {
            self.report(Err(format!("no room for a copy: {e}")));
            return None;
        }
        let inst = self.studio.instruments().iter().position(|x| x.track == t);
        let (drums, audio, roll) = (self.studio.is_drum_track(t), self.studio.is_audio_track(t), self.studio.is_roll_track(t));
        if inst.is_none() && !drums && !audio && !roll {
            return None;
        }
        // The tracks' colours now: a default that follows the order must not change with it.
        let colours: Vec<(TrackId, iced::Color)> = self.all_tracks().into_iter().map(|x| (x, self.track_color(x))).collect();
        let inserts = self.studio.engine.session().track(t).map_or(0, |x| x.mixer.inserts.len());
        let mut slots = vec![(t, soundcraft_mix::INSTRUMENT_SLOT)];
        slots.extend((0..inserts).map(|s| (t, s)));
        let states = self.player.capture_states_of(&slots);
        let whole = split.is_none();
        let shapes = self.canvas.shapes.clone();
        let key = self.studio.gesture("duplicate");
        let mut picked = Vec::new();
        let mut left = 0;
        let r = self.studio.duplicate_track(&key, t, states).and_then(|copy| {
            // A group's channels come along, in its copy (see `crate::multitrack`).
            let chans = self.studio.duplicate_channels(&key, t, copy)?;
            self.copy_settings(t, copy, split.is_some());
            if let Some(mut g) = self.multi_of(t) {
                for (c, n) in g.chans.iter_mut().zip(&chans) {
                    c.track = n.0;
                }
                let mut all = self.projects.meta.tracks.clone();
                let own = settings::TrackSettings { group: Some(g), ..settings::of(&all, copy.0) };
                settings::put(&mut all, copy.0, own);
                self.projects.set_tracks(all);
            }
            // Its curves come along, a row and a curve each of the copy's own (its lanes did with
            // the track).
            let mut m = self.projects.meta.matrix.clone();
            left = crate::model::auto_tabs::copy_track(&mut m, t.0, copy.0);
            self.projects.set_matrix(m);
            let mark = self.new_mark();
            let clip = |s: &crate::studio::Studio, t: TrackId| s.engine.session().track(t).and_then(|x| x.clips().first().map(|c| c.id)).ok_or("no clip");
            match (&split, inst) {
                (None, Some(i)) => {
                    let (all, at) = with_copied_shapes(&shapes, i);
                    picked = at;
                    self.commit(&key, mark, all)?;
                }
                (None, None) => {
                    // (Notes shapes send to the track are not the copy's: see `sends`.)
                    self.regenerate(&key)?;
                    self.mark_settings(&key, mark)?;
                }
                (Some(Split::Shapes(sel)), Some(i)) => {
                    // The copy plays the moved shapes only (rendered again by the commit).
                    let c = clip(&self.studio, copy)?;
                    self.studio.keep_only(&key, c, &[])?;
                    let (all, at) = with_split_shapes(&shapes, i, sel);
                    picked = at;
                    self.commit(&key, mark, all)?;
                }
                (Some(Split::Shapes(_)), None) => return Err("not a canvas instrument".into()),
                (Some(Split::Notes(shown)), _) => {
                    let (from, to) = (clip(&self.studio, t)?, clip(&self.studio, copy)?);
                    let stored = self.studio.stored_keys(from, shown)?;
                    self.studio.delete_hand_notes(&key, from, &stored)?;
                    self.studio.keep_only(&key, to, &stored)?;
                    match inst {
                        // The canvas instrument's shapes stay; the later instruments' move up.
                        Some(i) => self.commit(&key, mark, with_split_shapes(&shapes, i, &[]).0)?,
                        None => self.mark_settings(&key, mark)?,
                    }
                }
            }
            Ok(copy)
        });
        self.studio.end_gesture();
        let copy = match r {
            Ok(c) => c,
            Err(e) => {
                self.report(Err(e));
                return None;
            }
        };
        if left > 0 {
            self.status = Some((format!("the matrix is full: {left} of its curves were not copied"), std::time::Instant::now()));
        }
        self.copy_state(t, copy, &colours);
        self.studio.monitor_all();
        self.player.update_session(self.studio.engine.session_arc());
        // The copy is inspected, what it plays selected.
        if drums {
            self.focus_drums(copy);
            self.set_tab(self.studio.drum_channel(copy));
            self.view.drum_sel = self.studio.drum_hits_of(copy);
            self.view.focus = Focus::Drums;
        } else if let Some(i) = inst {
            self.set_active(i + 1);
            self.view.shape_sel = picked;
            self.view.anchor_sel = None;
            self.view.selection = self.studio.notes();
            self.view.focus = Focus::Notes;
        } else if roll {
            self.sync_rolls();
            self.edit_roll(copy);
            self.view.selection = self.studio.notes();
        } else {
            self.set_tab(Channel::Audio(copy.0));
        }
        if whole {
            self.link_track(t, copy);
        }
        Some(copy)
    }

    /// Every instrument, drum and audio track.
    pub(super) fn all_tracks(&self) -> Vec<TrackId> {
        let mut all: Vec<TrackId> = self.studio.instruments().iter().map(|i| i.track).collect();
        all.extend(self.studio.drum_tracks().iter().map(|d| d.track));
        all.extend(self.studio.audio_tracks().iter().map(|a| a.track));
        all.extend(self.studio.roll_tracks().iter().map(|r| r.track));
        all
    }

    /// Within the duplicate's gesture: the copy gets `src`'s own settings and its colour, if it
    /// was given one (else the copy has a default of its own). A `split` copy plays only what
    /// moved: the code pattern and a kept take stay with the original.
    fn copy_settings(&mut self, src: TrackId, copy: TrackId, split: bool) {
        let mut all = self.projects.meta.tracks.clone();
        // A copy is a new track: not the source across versions.
        let mut own = settings::TrackSettings { lineage: None, ..settings::of(&all, src.0) };
        if split {
            (own.pattern, own.take) = (None, None);
        }
        settings::put(&mut all, copy.0, own);
        self.projects.set_tracks(all);
        if let Some(hex) = self.projects.meta.colors.get(&src.0.to_string()).cloned() {
            self.projects.set_color(copy.0, Some(hex));
        }
    }

    /// After the duplicate: what is not an undo step — row mutes, hide unused, fold, play/stop,
    /// the shuffle the player plays — and the colours that follow the order kept as they were.
    fn copy_state(&mut self, src: TrackId, copy: TrackId, colours: &[(TrackId, iced::Color)]) {
        if self.studio.is_drum_track(copy) {
            let mutes = self.studio.row_mutes_of(src);
            self.studio.set_row_mutes_of(copy, mutes);
            self.projects.note_row_mutes(&self.studio);
            if self.projects.hides_unused(src) && !self.projects.hides_unused(copy) {
                self.projects.toggle_hide_unused(copy);
            }
        }
        for folded in [&mut self.view.folded_drums, &mut self.view.folded_audio] {
            if folded.contains(&src.0) && !folded.contains(&copy.0) {
                folded.push(copy.0);
            }
        }
        if self.projects.meta.autos.get(&src.0).is_some_and(|v| v.no_gain) {
            self.projects.set_auto_view(copy.0, |v| v.no_gain = true);
        }
        if self.studio.stopped(src) {
            let running = self.player.is_playing();
            self.studio.set_stopped(copy, true, running);
            if self.studio.armed(src) {
                self.studio.set_stopped(copy, false, running);
            }
            self.projects.note_stopped(&self.studio);
        }
        super::settings::apply_swings(&mut self.studio, &self.projects.meta.tracks);
        self.keep_colours(colours, &[copy]);
    }

    /// The tracks' colours as they were (`colours`, taken before tracks came or went): one whose
    /// default follows the order and changed with it is given it (not the new tracks `new`).
    pub(super) fn keep_colours(&mut self, colours: &[(TrackId, iced::Color)], new: &[TrackId]) {
        for &(t, c) in colours {
            if self.studio.engine.session().track(t).is_none() {
                continue;
            }
            let own = self.projects.meta.colors.contains_key(&t.0.to_string());
            if !new.contains(&t) && !own && !crate::ui::palette::same(self.track_color(t), c) {
                self.projects.set_color(t.0, Some(crate::ui::palette::hex(c)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::with_copied_shapes;
    use crate::app::mixer::MixMsg;
    use crate::app::roll::tests_support::app;
    use crate::app::{Message, Tangents};
    use crate::model::mix::Channel;
    use crate::model::settings;
    use crate::model::shapes::{Anchor, Pt, Shape};
    use crate::state::Focus;
    use soundcraft_engine::model::TrackId;

    mod split;

    fn shape(inst: usize, d: f64) -> Shape {
        Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst,
            anchors: vec![Anchor::corner(Pt { t: 0.0, d }), Anchor::corner(Pt { t: 1.0, d })],
            ..Default::default()
        }
    }

    #[test]
    fn an_instruments_shapes_are_copied_to_the_next_and_the_later_move_up() {
        let shapes = vec![shape(0, 1.0), shape(1, 2.0), shape(2, 3.0), shape(1, 4.0)];
        let (all, at) = with_copied_shapes(&shapes, 1);
        assert_eq!(all.iter().map(|s| s.inst).collect::<Vec<_>>(), vec![0, 1, 3, 1, 2, 2]);
        assert_eq!(at, vec![4, 5]);
        assert_eq!((all[4].anchors[0].at.d, all[5].anchors[0].at.d), (2.0, 4.0), "the copies, in order");
    }

    /// The session's view of a track that a copy must match: instrument (and its state),
    /// mixer (inserts, sends, fader, pan, mute, solo, routes), automation, clips' contents.
    fn session_side(a: &Tangents, t: TrackId) -> String {
        let s = a.studio.engine.session();
        let tr = s.track(t).unwrap();
        let clips: Vec<String> = tr.clips().iter().map(|c| format!("{:?} {:?} {:?}", c.start, c.length, c.content)).collect();
        format!("{:?}\n{:?}\n{:?}\n{:?}\n{:?}", tr.instrument, tr.mixer, tr.automation, clips, tr.kind)
    }

    /// The arrangement bounced with only `t` soloed.
    fn bounce_soloed(a: &mut Tangents, t: TrackId) -> Vec<Vec<f32>> {
        a.studio.action("solo", |s, k| s.set_solo(k, t, true)).unwrap();
        let path = crate::tempdir::TempFile::new("tangents-dup", "b.wav");
        a.studio.bounce(&path).unwrap();
        let (ch, _) = crate::recording::read_wav(&path).unwrap();
        a.studio.undo().unwrap();
        ch
    }

    fn own(a: &mut Tangents, t: TrackId, f: impl FnOnce(&mut settings::TrackSettings)) {
        let mut all = a.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        f(&mut s);
        settings::put(&mut all, t.0, s);
        a.projects.set_tracks(all);
        settings_applied(a);
    }

    fn settings_applied(a: &mut Tangents) {
        crate::app::settings::apply_swings(&mut a.studio, &a.projects.meta.tracks);
    }

    /// A mixer strip, its fx chain and sends worked on.
    fn mixed(a: &mut Tangents, ch: Channel, t: TrackId) {
        let s = &mut a.studio;
        let slot = s.action("fx", |s, k| s.add_effect(k, ch, "saturator")).unwrap();
        s.action("drive", |s, k| s.set_fx_param(k, ch, slot, "drive", 12.0)).unwrap();
        let off = s.action("fx", |s, k| s.add_effect(k, ch, "saturator")).unwrap();
        s.action("bypass", |s, k| s.set_bypass(k, ch, off, true)).unwrap();
        s.action("send", |s, k| s.set_send(k, ch, 0, -9.0)).unwrap();
        s.action("vol", |s, k| s.set_volume(k, ch, -4.0)).unwrap();
        s.action("pan", |s, k| s.set_pan(k, ch, -0.3)).unwrap();
        let p = soundcraft_dsp::plugin_info(&s.instrument(t).unwrap()).unwrap().params[0];
        s.action("auto", |s, k| s.write_point_of(k, t, p.id, 0, p.max, None).map(drop)).unwrap();
    }

    #[test]
    fn a_drum_track_copy_is_whole_above_its_source_and_sounds_the_same() {
        let mut a = app();
        let base = a.studio.base_drums;
        let _ = a.update(Message::AddDrumTrack);
        let src = a.studio.drums;
        let ch = a.studio.drum_channel(src);
        a.studio
            .action("hits", |s, k| s.add_drum_hits(k, src, &[(0, 0, 240, 110, 0), (1, 960, 240, 64, 2), (7, 480, 120, 30, 0), (3, 1440, 240, 90, 5)]))
            .unwrap();
        let pad = soundcraft_dsp::plugin_info(&a.studio.instrument(src).unwrap()).unwrap().params[1];
        a.studio.action("pad", |s, k| s.set_drum_param(k, pad.id, pad.min)).unwrap();
        mixed(&mut a, ch, src);
        a.studio.toggle_row_mute_of(src, 3);
        a.projects.note_row_mutes(&a.studio);
        own(&mut a, src, |s| {
            s.grid = Some("1/8".into());
            s.swing = Some(0.4);
            s.code = Some("bd sd".into());
        });
        a.projects.set_color(src.0, Some("#336699".into()));
        a.projects.toggle_hide_unused(src);
        a.view.folded_drums.push(src.0);
        let _ = a.update(Message::OnDrums(src.0, Box::new(Message::DuplicateDrumTrack)));
        let copy = a.studio.drums;
        assert_ne!(copy, src);
        // Above its source, here and in the mixer; a drum track by name.
        let order: Vec<TrackId> = a.studio.drum_tracks().iter().map(|d| d.track).collect();
        assert_eq!(order, vec![copy, src, base]);
        assert_eq!(a.studio.drum_channels(), vec![Channel::DrumTrack(copy.0), Channel::DrumTrack(src.0), Channel::Drums]);
        assert_eq!(a.studio.engine.session().track(copy).unwrap().name, "drums 3");
        // Everything.
        assert_eq!(session_side(&a, copy), session_side(&a, src));
        assert_eq!(a.studio.drum_hits_full(copy), a.studio.drum_hits_full(src));
        assert_eq!(a.studio.row_mutes_of(copy), a.studio.row_mutes_of(src));
        assert_eq!(settings::of(&a.projects.meta.tracks, copy.0), settings::of(&a.projects.meta.tracks, src.0));
        assert_eq!(a.studio.track_swing(copy), Some(0.4));
        assert_eq!(a.projects.meta.colors.get(&copy.0.to_string()).map(String::as_str), Some("#336699"));
        assert!(a.projects.hides_unused(copy) && a.view.folded_drums.contains(&copy.0));
        // Inspected, its hits selected for the keyboard.
        assert_eq!(a.tab(), Channel::DrumTrack(copy.0));
        let mut sel = a.view.drum_sel.clone();
        sel.sort_unstable();
        let mut hits = a.studio.drum_hits_of(copy);
        hits.sort_unstable();
        assert_eq!((sel, a.view.focus), (hits, Focus::Drums));
        // Each soloed sounds the same.
        let (one, two) = (bounce_soloed(&mut a, src), bounce_soloed(&mut a, copy));
        assert!(one[0].iter().any(|v| v.abs() > 1e-3), "the source is heard");
        assert!(one == two, "the copy sounds as its source");
        // Backspace: an empty copy, its chain and all kept.
        let mixer = format!("{:?}", a.studio.engine.session().track(copy).unwrap().mixer);
        let _ = a.update(Message::DeleteSelection);
        assert!(a.studio.drum_hits_of(copy).is_empty() && a.studio.drum_hits_of(src).len() == 4);
        assert_eq!(format!("{:?}", a.studio.engine.session().track(copy).unwrap().mixer), mixer);
        // One undo step each.
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.drum_hits_of(copy).len(), 4);
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.drum_tracks().iter().map(|d| d.track).collect::<Vec<_>>(), vec![src, base], "the duplicate is one step");
        let _ = a.update(Message::Redo);
        assert_eq!(a.studio.drum_tracks().len(), 3);
        assert_eq!(a.studio.drum_hits_full(copy), a.studio.drum_hits_full(src));
        assert_eq!(settings::of(&a.projects.meta.tracks, copy.0).grid.as_deref(), Some("1/8"));
    }

    #[test]
    fn the_default_drums_copy_sits_right_above_it_and_stopped_stays_stopped() {
        let mut a = app();
        let base = a.studio.base_drums;
        let _ = a.update(Message::AddDrumTrack);
        let other = a.studio.drums;
        a.studio.set_stopped(base, true, false);
        let _ = a.update(Message::Mix(MixMsg::DuplicateTrack(Channel::Drums)));
        let copy = a.studio.drums;
        assert_eq!(a.studio.drum_tracks().iter().map(|d| d.track).collect::<Vec<_>>(), vec![other, copy, base]);
        assert!(a.studio.stopped(copy), "play/stop too");
        assert!(a.projects.meta.stopped.contains(&copy.0));
    }

    #[test]
    fn an_instrument_copy_comes_next_with_its_shapes_notes_and_settings_selected() {
        use crate::state::Editor;
        let mut a = app();
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        let _ = a.update(Message::AddInstrument);
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Inst(0))));
        let src = a.studio.synth;
        let second = a.studio.instruments()[1].track;
        own(&mut a, src, |s| {
            s.root = Some(2);
            s.chord_role = Some(crate::model::chords::Role::Ignore);
        });
        a.edit_shapes("draw", vec![shape(0, 2.0), shape(1, 5.0), shape(0, 4.0)]);
        a.studio.action("note", |s, k| s.add_note(k, &crate::model::notes::NoteKey { pitch: 72, start: 480, length: 240 })).unwrap();
        a.studio.action("param", |s, k| s.set_param(k, "cutoff", 0.3).or(Ok(()))).unwrap();
        mixed(&mut a, Channel::Inst(0), src);
        let rendered = a.studio.rendered().iter().filter(|r| r.inst == 0).map(|r| r.key).collect::<Vec<_>>();
        assert!(!rendered.is_empty());
        let _ = a.update(Message::Mix(MixMsg::DuplicateTrack(Channel::Inst(0))));
        let insts: Vec<TrackId> = a.studio.instruments().iter().map(|i| i.track).collect();
        assert_eq!(insts.len(), 3);
        let copy = insts[1];
        assert_eq!((insts[0], insts[2]), (src, second), "next to its source");
        assert_eq!(a.studio.engine.session().track(copy).unwrap().name, "synth copy");
        assert_eq!(session_side(&a, copy), session_side(&a, src));
        assert_eq!(settings::of(&a.projects.meta.tracks, copy.0), settings::of(&a.projects.meta.tracks, src.0));
        // The shapes: its own copies, the second instrument's moved up one; their notes as before.
        assert_eq!(a.canvas.shapes.iter().map(|s| s.inst).collect::<Vec<_>>(), vec![0, 2, 0, 1, 1]);
        assert_eq!(a.studio.rendered().iter().filter(|r| r.inst == 1).map(|r| r.key).collect::<Vec<_>>(), rendered);
        // Inspected and selected.
        assert_eq!((a.tab(), a.studio.synth), (Channel::Inst(1), copy));
        assert_eq!(a.view.shape_sel, vec![3, 4]);
        assert_eq!(a.view.selection, a.studio.notes());
        assert_eq!(a.view.selection.len(), 1);
        let (one, two) = (bounce_soloed(&mut a, src), bounce_soloed(&mut a, copy));
        assert!(one == two, "the copy sounds as its source");
        // Backspace clears the copy's shapes and their notes; the source keeps its own.
        let _ = a.update(Message::DeleteSelection);
        assert!(a.studio.rendered().iter().all(|r| r.inst != 1));
        assert_eq!(a.studio.rendered().iter().filter(|r| r.inst == 0).map(|r| r.key).collect::<Vec<_>>(), rendered);
        // The duplicate is one undo step: shapes and all.
        let _ = a.update(Message::Undo);
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.instruments().len(), 2);
        assert_eq!(a.canvas.shapes.iter().map(|s| s.inst).collect::<Vec<_>>(), vec![0, 1, 0]);
    }

    #[test]
    fn an_audio_track_copy_plays_the_same_file_above_it() {
        let mut a = app();
        let rate = a.studio.engine.session().sample_rate.hz();
        let path = crate::audio_tracks::tests::wav("beat.wav", 2.0, rate);
        let src = a.studio.action("audio", |s, k| s.import_audio(k, path.to_str().unwrap())).unwrap();
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Audio(src.0))));
        mixed_audio(&mut a, src);
        own(&mut a, src, |s| s.keep_pitch = true);
        let _ = a.update(Message::Mix(MixMsg::DuplicateTrack(Channel::Audio(src.0))));
        let copy = a.studio.audio_tracks()[0].track;
        assert_ne!(copy, src);
        assert_eq!(a.studio.audio_tracks().iter().map(|x| x.track).collect::<Vec<_>>(), vec![copy, src], "above its source");
        assert_eq!(a.tab(), Channel::Audio(copy.0));
        assert_eq!(session_side(&a, copy), session_side(&a, src), "the same file, not a copy of it");
        assert_eq!(settings::of(&a.projects.meta.tracks, copy.0), settings::of(&a.projects.meta.tracks, src.0));
        let (one, two) = (bounce_soloed(&mut a, src), bounce_soloed(&mut a, copy));
        assert!(one[0].iter().any(|v| v.abs() > 1e-3) && one == two, "the copy sounds as its source");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn mixed_audio(a: &mut Tangents, t: TrackId) {
        let ch = Channel::Audio(t.0);
        let s = &mut a.studio;
        let slot = s.action("fx", |s, k| s.add_effect(k, ch, "saturator")).unwrap();
        s.action("drive", |s, k| s.set_fx_param(k, ch, slot, "drive", 12.0)).unwrap();
        s.action("vol", |s, k| s.set_volume(k, ch, -4.0)).unwrap();
    }

    #[test]
    fn at_the_tracks_limit_a_copy_is_refused_with_a_word() {
        let mut a = app();
        while a.studio.track_count() < crate::studio::MAX_TRACKS {
            let _ = a.update(Message::AddDrumTrack);
        }
        let before = a.studio.engine.session().tracks.len();
        let _ = a.update(Message::OnDrums(a.studio.base_drums.0, Box::new(Message::DuplicateDrumTrack)));
        assert_eq!(a.studio.engine.session().tracks.len(), before, "nothing added");
        assert!(a.status.as_ref().is_some_and(|s| s.0.contains("16 tracks at most")), "{:?}", a.status);
    }
}
