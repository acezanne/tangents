use super::*;
use crate::app::projects::Projects;
use crate::app::rec_lane::{RecLaneMsg, Stage};
use crate::app::roll_tracks::RollMsg;
use crate::model::project::Store;
use crate::tempdir::TempDir;
use crate::ui::scope_lane::LaneInput;

struct Rig {
    a: Tangents,
    t: TrackId,
    /// A bar's samples and ticks, a beat's ticks.
    bar: i64,
    bar_ticks: i64,
    q: i64,
    /// The app's port, and the track's channel on it (0-based).
    port: u8,
    ch: u8,
    _root: TempDir,
}

/// An app on a project in a folder of its own with a piano roll instrument (adding, or
/// replacing), an arrangement of two bars, the free clock made up (so nothing plays).
fn rig(add: bool) -> Rig {
    let root = TempDir::new("tangents-roll-rec");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::AddRollTrack);
    let t = a.studio.roll_tracks().last().unwrap().track;
    a.set_midi_rec(t, |m| m.add = add);
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    a.rec.fake_clock = Some((0, 0));
    let bar_ticks = a.studio.ticks_per_bar();
    let bar = a.studio.samples_at(bar_ticks);
    let port = a.audition.port();
    let ch = a.studio.audition_channel(t) - 1;
    Rig { a, t, bar, bar_ticks, q: bar_ticks / 4, port, ch, _root: root }
}

impl Rig {
    fn ev(&self, at: i64, on: bool, pitch: u8) -> RecordedMidi {
        RecordedMidi { at, port: self.port, status: if on { 0x90 } else { 0x80 } | self.ch, data1: pitch, data2: if on { 90 } else { 0 } }
    }

    fn wrap(&self) -> RecordedMidi {
        RecordedMidi { at: self.a.studio.loop_range().1, port: u8::MAX, status: RecordedMidi::WRAP, data1: 0, data2: 0 }
    }

    /// Bar 2 of the loop: a note on its first beat; round the loop: a note on its beat 2.
    fn played(&self) -> Vec<RecordedMidi> {
        let bar = self.bar;
        vec![self.ev(bar, true, 60), self.ev(bar + bar / 4, false, 60), self.wrap(), self.ev(bar / 4, true, 64), self.ev(bar / 2, false, 64)]
    }

    fn lane(&self) -> &crate::app::rec_lane::RecLane {
        self.a.rec.lane.as_ref().expect("a lane")
    }

    /// The rec button, the timeline at `at`.
    fn start(&mut self, at: i64) {
        self.a.roll_rec.test_position = Some(at);
        let _ = self.a.update(Message::RollRec(RollRecMsg::Toggle(self.t.0)));
        assert!(self.a.rec.lane.as_ref().is_some_and(|l| l.capturing() && l.track == self.t), "{:?}", self.a.roll_rec.note);
    }

    /// The timeline at `at`, a tick.
    fn to(&mut self, at: i64) {
        self.a.roll_rec.test_position = Some(at);
        self.a.roll_rec_tick();
    }

    /// Space, with `events` the whole pass: the take is in, its pick heard.
    fn stop(&mut self, events: Vec<RecordedMidi>) {
        self.a.roll_rec.test_events = Some(events);
        assert!(self.a.rec_space(), "space stops it");
        self.a.roll_rec_tick();
        assert!(self.a.roll_rec.take.is_none());
        assert_eq!(self.lane().stage, Stage::Picking);
    }

    /// A take begun half a bar in, played as [`Rig::played`], stopped in the next round's bar 1.
    fn take(&mut self) {
        let bar = self.bar;
        self.start(bar / 2);
        self.to(bar + bar / 8);
        self.to(2 * bar - bar / 8);
        self.to(bar * 3 / 4);
        let p = self.played();
        self.stop(p);
    }

    fn notes(&self) -> Vec<(i64, u8, i64)> {
        let clip = self.a.studio.roll_tracks().into_iter().find(|i| i.track == self.t).unwrap().clip;
        let mut v: Vec<_> = self.a.studio.hand_notes_of(clip).into_iter().map(|(k, _)| (k.start, k.pitch, k.length)).collect();
        v.sort_unstable();
        v
    }

    fn put_notes(&mut self, notes: &[(i64, u8)]) {
        let clip = self.a.studio.roll_tracks().into_iter().find(|i| i.track == self.t).unwrap().clip;
        let n: Vec<(NoteKey, u8)> = notes.iter().map(|&(start, pitch)| (NoteKey { pitch, start, length: self.q }, 100)).collect();
        self.a.studio.action("notes", |s, k| s.add_hand_notes(k, clip, &n)).unwrap();
        self.a.sync();
    }

    /// The track's part one bar long, as the part editor would hold it.
    fn one_bar_part(&mut self) {
        let (t, part) = (self.t, settings::Part::whole(self.bar_ticks));
        let key = self.a.studio.gesture("part");
        self.a.studio.hold_part(&key, t, Some(part)).unwrap();
        let mut all = self.a.projects.meta.tracks.clone();
        let mut st = settings::of(&all, t.0);
        st.part = Some(part);
        settings::put(&mut all, t.0, st);
        self.a.projects.set_tracks(all);
        let mark = self.a.new_mark();
        self.a.mark_settings(&key, mark).unwrap();
        self.a.studio.end_gesture();
        self.a.sync();
    }

    fn undo_len(&self) -> usize {
        self.a.studio.engine.undo_history().len()
    }

    fn status(&self) -> String {
        self.a.status.as_ref().map(|s| s.0.clone()).unwrap_or_default()
    }
}

#[test]
fn replacing_mutes_the_notes_while_it_records_and_the_piece_becomes_the_part_in_one_step() {
    let mut r = rig(false);
    let (bar, bt, q) = (r.bar, r.bar_ticks, r.q);
    r.put_notes(&[(0, 50), (bt + q, 52)]);
    let undo = r.undo_len();
    r.start(bar / 2);
    assert!(r.a.studio.stopped(r.t), "the notes muted while it records");
    // What is played shows in the lane (and faintly in the roll) as it comes in.
    r.a.roll_rec.take.as_mut().unwrap().events = vec![r.ev(bar, true, 60)];
    r.to(bar + bar / 8);
    let first = r.lane().cap.span();
    assert_eq!(r.lane().notes.len(), 1);
    assert_eq!(r.a.provisional_notes(r.t).iter().map(|n| (n.start, n.pitch)).collect::<Vec<_>>(), [(bt, 60)]);
    // Round the loop: the take runs straight on, the lane holds all of it.
    r.to(2 * bar - bar / 8);
    r.to(bar * 3 / 4);
    let span = r.lane().cap.span();
    assert_eq!(first.0, -2.0, "from the bar line before the take");
    let c = &r.lane().cap;
    assert_eq!([-2.0, 2.0, 6.0, 10.0].map(|b| c.bar_number(b)), [1, 2, 1, 2], "the loop's bars under the take");
    assert!((span.1 - 9.0).abs() < 1e-6 && span.1 > first.1, "{span:?}");
    let p = r.played();
    r.stop(p);
    // The whole bars played are picked and heard: the notes back, the take's in their place.
    assert!(!r.a.studio.stopped(r.t));
    let reg = r.lane().region.unwrap();
    assert_eq!((reg.from, reg.to), (2.0, 10.0));
    assert_eq!(r.notes(), [(0, 60, q), (5 * q, 64, q)]);
    let part = settings::Part { len: 2 * bt, from: 0, window: 2 * bt, anchor: bt };
    assert_eq!(r.a.settings_of(r.t).part, Some(part), "its start sounds where it was played");
    assert_eq!(r.undo_len(), undo + 1, "one undo step");
    // Kept, as it is.
    let _ = r.a.update(Message::RecLane(RecLaneMsg::Keep));
    assert!(r.a.rec.lane.is_none() && r.a.roll_rec.open.is_none());
    assert!(r.status().starts_with("kept 2 notes"), "{}", r.status());
    assert_eq!(r.undo_len(), undo + 1);
    let _ = r.a.update(Message::Undo);
    assert_eq!(r.notes(), [(0, 50, q), (bt + q, 52, q)]);
    assert_eq!(r.a.settings_of(r.t).part, None);
}

/// The take snaps to what "quantize" says as it is placed: another choice places it again, and
/// off is as it was played.
#[test]
fn a_take_is_quantized_as_chosen_and_again() {
    let mut r = rig(false);
    let (bar, q) = (r.bar, r.q);
    // Notes a little late and a little early, in the loop's bar 2.
    let hair = bar / 100;
    r.start(0);
    for at in [bar / 2, bar, bar * 3 / 2, 2 * bar - 1] {
        r.to(at);
    }
    let on = bar + bar / 4;
    let p = vec![r.ev(on + hair, true, 60), r.ev(on + bar / 4 - hair, false, 60), r.ev(on + bar / 4 - hair, true, 64), r.ev(on + bar / 2, false, 64)];
    r.stop(p);
    let played = r.notes();
    let off = |n: &[(i64, u8, i64)]| n.iter().filter(|n| n.0 % (q / 4) != 0).count();
    assert_eq!((played.len(), off(&played)), (2, 2), "{played:?}");
    let t = r.t.0;
    let _ = r.a.update(Message::RollRec(RollRecMsg::Quantize(t, true)));
    let on_grid = r.notes();
    assert_eq!(on_grid.iter().map(|n| (n.1, n.2)).collect::<Vec<_>>(), [(60, q), (64, q)]);
    assert_eq!(off(&on_grid), 0, "{on_grid:?}");
    let _ = r.a.update(Message::RollRec(RollRecMsg::Quantize(t, false)));
    assert_eq!(r.notes(), played);
}

#[test]
fn adding_keeps_the_notes_playing_and_a_longer_piece_repeats_the_part_into_it() {
    let mut r = rig(true);
    let (bt, q) = (r.bar_ticks, r.q);
    r.put_notes(&[(0, 50), (2 * q, 52)]);
    r.one_bar_part();
    let undo = r.undo_len();
    r.take();
    assert!(!r.lane().muted, "an overdub is heard over what is there");
    // Two bars picked over a part of one: the part is played twice into the new length, the
    // take merged in where it was played.
    assert_eq!(r.notes(), [(0, 50, q), (0, 60, q), (2 * q, 52, q), (bt, 50, q), (5 * q, 64, q), (bt + 2 * q, 52, q)]);
    let part = r.a.settings_of(r.t).part.unwrap();
    assert_eq!((part.len, part.window, part.anchor), (2 * bt, 2 * bt, bt));
    assert_eq!(r.undo_len(), undo + 1);
    // ✕: the track as it was, playing.
    let _ = r.a.update(Message::RecLane(RecLaneMsg::Discard));
    assert!(r.a.rec.lane.is_none() && !r.a.studio.stopped(r.t));
    assert_eq!(r.notes(), [(0, 50, q), (2 * q, 52, q)]);
    assert_eq!(r.a.settings_of(r.t).part, Some(settings::Part::whole(bt)));
    assert_eq!((r.undo_len(), r.status().as_str()), (undo, "take thrown away"));
}

#[test]
fn a_shorter_overdub_repeats_across_the_part_or_plays_once_as_chosen() {
    let mut r = rig(true);
    let (bt, q) = (r.bar_ticks, r.q);
    r.put_notes(&[(0, 50)]);
    let undo = r.undo_len();
    r.take();
    // The whole two bars: as long as the arrangement, merged where it was played.
    assert!(!r.a.repeat_shows(r.lane()));
    assert_eq!(r.notes(), [(0, 50, q), (q, 64, q), (bt, 60, q)]);
    // Bar 2 alone (the lower half picks bars): it divides the part, so it repeats across it.
    r.a.rec_lane_msg(RecLaneMsg::Lane(LaneInput::Pick { a: 2.5, b: 2.5, bars: true }));
    r.a.rec_lane_msg(RecLaneMsg::Lane(LaneInput::Release));
    assert!(r.a.repeat_shows(r.lane()) && r.a.rec_repeat());
    assert_eq!(r.notes(), [(0, 50, q), (0, 60, q), (bt, 60, q)]);
    // Repeat off: once, where it was played; remembered app-wide.
    let _ = r.a.update(Message::RecLane(RecLaneMsg::Repeat));
    assert!(!r.a.rec_repeat());
    assert_eq!(r.notes(), [(0, 50, q), (bt, 60, q)]);
    assert!(r.a.look.prefs.overdub_once);
    assert!(r.a.projects.store.as_ref().unwrap().prefs().theme.overdub_once, "saved in prefs.json");
    assert_eq!(r.undo_len(), undo + 1, "still one undo step");
    assert!(r.a.rec_lane_enter(), "enter keeps it");
    assert!(r.status().starts_with("kept 1 note"), "{}", r.status());
    // The next take's one bar plays once, as last chosen; repeat on again goes back to it.
    r.take();
    r.a.rec_lane_msg(RecLaneMsg::Lane(LaneInput::Pick { a: 2.5, b: 2.5, bars: true }));
    r.a.rec_lane_msg(RecLaneMsg::Lane(LaneInput::Release));
    assert!(!r.a.rec_repeat());
    let _ = r.a.update(Message::RecLane(RecLaneMsg::Repeat));
    assert!(r.a.rec_repeat() && !r.a.look.prefs.overdub_once);
    assert_eq!(r.notes(), [(0, 50, q), (0, 60, q), (bt, 60, q)], "the first take's note merged with the repeat's");
}

#[test]
fn switching_to_add_while_it_records_lets_the_notes_play_again() {
    let mut r = rig(false);
    r.put_notes(&[(0, 50)]);
    r.start(r.bar / 2);
    assert!(r.a.studio.stopped(r.t));
    let _ = r.a.update(Message::RollRec(RollRecMsg::Add(r.t.0, true)));
    assert!(!r.a.studio.stopped(r.t) && r.lane().add);
    assert!(r.a.midi_rec_of(r.t).add, "kept with the track");
    let _ = r.a.update(Message::RollRec(RollRecMsg::Add(r.t.0, false)));
    assert!(r.a.studio.stopped(r.t));
    assert!(r.a.rec_escape());
    assert!(!r.a.studio.stopped(r.t) && r.a.rec.lane.is_none());
}

#[test]
fn nothing_played_picks_nothing_and_escape_throws_the_take_away() {
    let mut r = rig(false);
    r.put_notes(&[(0, 50)]);
    let undo = r.undo_len();
    r.start(r.bar);
    r.to(r.bar + r.bar / 2);
    r.stop(vec![]);
    assert!(r.lane().region.is_none());
    assert_eq!((r.undo_len(), r.notes().len()), (undo, 1), "nothing placed");
    assert!(r.a.rec_escape());
    assert!(r.a.rec.lane.is_none() && r.a.roll_rec.take.is_none());
    assert_eq!(r.notes().len(), 1);
}

#[test]
fn the_pedal_the_tracks_input_and_the_timing_played_shape_what_is_kept() {
    let mut r = rig(false);
    let (bar, bt) = (r.bar, r.bar_ticks);
    // A device the track does not listen to.
    r.a.audition.stand_in_devices(&["keys", "pads"]);
    let pads = r.a.audition.feed().ports().assign("pads");
    let _ = r.a.update(Message::OnRoll(r.t.0, RollMsg::Input(Some("keys".into()))));
    let pedal = |at, v| RecordedMidi { at, port: r.port, status: 0xB0 | r.ch, data1: 64, data2: v };
    let events = vec![
        r.ev(bar + 30, true, 60), // a little late: kept so
        pedal(bar + 100, 127),
        r.ev(bar + bar / 8, false, 60), // held by the pedal...
        pedal(bar + bar / 2, 0),        // ...to here
        RecordedMidi { at: bar + 10, port: pads, status: 0x90, data1: 70, data2: 99 },
        RecordedMidi { at: bar + 20, port: pads, status: 0x80, data1: 70, data2: 0 },
    ];
    r.start(bar);
    r.to(bar + bar * 3 / 4);
    r.stop(events);
    let late = r.a.studio.ticks_at(bar + 30) - bt;
    let held = r.a.studio.ticks_at(bar + bar / 2) - r.a.studio.ticks_at(bar + 30);
    assert!(late > 0);
    assert_eq!(r.notes(), [(late, 60, held)], "not quantised; the pedal's length; pads left out");
    assert_eq!(r.a.settings_of(r.t).part.map(|p| (p.len, p.anchor)), Some((bt, 0)), "a one-bar part");
}

#[test]
fn extract_to_shapes_makes_a_canvas_instrument_and_leaves_the_source() {
    let mut r = rig(false);
    let q = r.q;
    r.put_notes(&[(0, 60), (q, 62), (2 * q, 64), (3 * q, 65)]);
    let (insts, shapes, undo) = (r.a.studio.instruments().len(), r.a.canvas.shapes.len(), r.undo_len());
    let _ = r.a.update(Message::OnRoll(r.t.0, RollMsg::Extract));
    assert_eq!(r.a.studio.instruments().len(), insts + 1, "{:?}", r.a.status);
    assert!(r.a.canvas.shapes.len() > shapes);
    assert_eq!(r.undo_len(), undo + 1);
    assert_eq!(r.notes().len(), 4, "the source stays");
    let new = r.a.studio.instruments()[insts];
    let mut sounding: Vec<(i64, u8)> = r.a.studio.rendered_notes_of(new.clip).into_iter().map(|(k, _)| (k.start, k.pitch)).collect();
    sounding.sort_unstable();
    assert_eq!(sounding, [(0, 60), (q, 62), (2 * q, 64), (3 * q, 65)], "the shapes play the notes");
    let _ = r.a.update(Message::Undo);
    assert_eq!((r.a.studio.instruments().len(), r.a.canvas.shapes.len()), (insts, shapes));
}

#[test]
fn snapping_to_the_scale_records_the_pitches_heard_and_shows_them_as_played() {
    let mut r = rig(false);
    let _ = r.a.update(Message::SetRoot(0));
    let _ = r.a.update(Message::SetMode("major".into()));
    let _ = r.a.update(Message::OnRoll(r.t.0, RollMsg::Snap));
    let (bar, bt, q) = (r.bar, r.bar_ticks, r.q);
    // While it records: what is played so far, a key still down lasting until now.
    r.start(bar);
    r.a.roll_rec.take.as_mut().unwrap().events = vec![r.ev(bar, true, 61), r.ev(bar + bar / 4, false, 61), r.ev(bar + bar / 2, true, 66)];
    r.to(bar + bar * 3 / 4);
    let shown: Vec<(i64, u8, i64)> = r.a.provisional_notes(r.t).iter().map(|n| (n.start, n.pitch, n.length)).collect();
    assert_eq!(shown, [(bt, 60, q), (bt + 2 * q, 65, q)], "as they sound");
    // Kept: the corrected pitches.
    r.stop(vec![r.ev(bar, true, 61), r.ev(bar + bar / 4, false, 61)]);
    assert!(r.a.provisional_notes(r.t).is_empty());
    assert!(r.a.rec_lane_enter());
    assert_eq!(r.notes(), [(0, 60, q)]);
}

#[test]
fn a_take_under_a_chord_keeps_the_pitches_heard_and_leaves_the_role_alone() {
    use crate::app::chords::ChordMsg;
    use crate::model::chords::{Kind, Role};
    // Snap off: as struck. To the chord (g b d): e goes to d. The role is playback's alone.
    for (chord, kept) in [(false, 64), (true, 62)] {
        let mut r = rig(false);
        let _ = r.a.update(Message::SetRoot(0));
        let _ = r.a.update(Message::SetMode("major".into()));
        let (t, bar, q) = (r.t, r.bar, r.q);
        if chord {
            let _ = r.a.update(Message::OnRoll(t.0, RollMsg::SnapTo(true)));
        }
        let _ = r.a.update(Message::Chords(ChordMsg::Pick(Some((4, Kind::Triad)))));
        assert_eq!(r.a.chords.maps.live_map(t).map_or(64, |m| m[64]), kept);
        for role in [Role::Ignore, Role::Follow] {
            let _ = r.a.update(Message::Chords(ChordMsg::Role(t.0, role)));
            assert_eq!(r.a.chords.maps.live_map(t).map_or(64, |m| m[64]), kept, "{role:?}: the same for live keys");
        }
        r.start(bar);
        r.to(bar + bar / 2);
        r.stop(vec![r.ev(bar, true, 64), r.ev(bar + bar / 4, false, 64)]);
        assert!(r.a.rec_lane_enter());
        assert_eq!(r.notes(), [(0, kept, q)]);
        assert_eq!((r.a.chord_role_of(t), r.a.chords.maps.map(t, 64, true, None)), (Role::Follow, 62));
    }
}

#[test]
fn a_take_over_a_chord_change_keeps_each_key_at_the_pitch_it_was_heard_at() {
    use crate::app::chords::ChordMsg;
    use crate::model::chords::Kind;
    let mut r = rig(false);
    let _ = r.a.update(Message::SetRoot(0));
    let _ = r.a.update(Message::SetMode("major".into()));
    let (t, bar, q) = (r.t, r.bar, r.q);
    let _ = r.a.update(Message::OnRoll(t.0, RollMsg::SnapTo(true)));
    r.start(bar);
    r.to(bar + bar / 4);
    // From the second beat on, g b d.
    let _ = r.a.update(Message::Chords(ChordMsg::Pick(Some((4, Kind::Triad)))));
    r.to(bar + bar / 4);
    r.to(bar + bar * 3 / 4);
    r.stop(vec![r.ev(bar, true, 64), r.ev(bar + bar / 4, false, 64), r.ev(bar + bar / 2, true, 64), r.ev(bar + bar * 3 / 4, false, 64)]);
    assert!(r.a.rec_lane_enter());
    assert_eq!(r.notes(), [(0, 64, q), (2 * q, 62, q)]);
}

/// A take on the rig's track, begun half a bar in: what is played shows in the lane as it
/// comes in (its notes, the take growing).
fn second_take_draws_live(r: &mut Rig, what: &str) {
    let bar = r.bar;
    // The last pass confirmed, as the audio thread does (none runs here).
    r.a.audition.feed().forgive_passes();
    r.start(bar / 2);
    r.a.roll_rec.take.as_mut().unwrap().events = vec![r.ev(bar, true, 67)];
    r.to(bar + bar / 8);
    let (n, end) = (r.lane().notes.len(), r.lane().cap.end());
    r.to(bar + bar / 2);
    assert!(n == 1 && r.lane().notes.len() == 1, "{what}: the note played shows as it comes in");
    assert!(r.lane().cap.end() > end && end > 0.0, "{what}: the take grows ({end} → {})", r.lane().cap.end());
}

#[test]
fn a_second_take_replacing_or_adding_draws_as_it_comes_in() {
    for add in [false, true] {
        let mut r = rig(add);
        r.take();
        let _ = r.a.update(Message::RecLane(RecLaneMsg::Keep));
        assert!(r.a.rec.lane.is_none() && !r.notes().is_empty());
        second_take_draws_live(&mut r, if add { "add, after a kept take" } else { "replace, after a kept take" });
        // Thrown away while it records, then again.
        let _ = r.a.update(Message::RecLane(RecLaneMsg::Discard));
        second_take_draws_live(&mut r, "after a cancelled take");
        let p = r.played();
        r.stop(p);
        let _ = r.a.update(Message::RecLane(RecLaneMsg::Keep));
        // Kept, undone, then again.
        let _ = r.a.update(Message::Undo);
        second_take_draws_live(&mut r, "after an undone take");
    }
}

/// A take longer than the arrangement, begun in its second bar: the part begins at the top
/// (its start at its beginning), so played from the top it begins with what was played first.
/// (It was anchored where the take began: the top played its last bar first.)
#[test]
fn a_take_longer_than_the_arrangement_begins_at_the_top() {
    let mut r = rig(false);
    let (bar, bt, q) = (r.bar, r.bar_ticks, r.q);
    r.start(bar / 2);
    r.to(bar + bar / 8);
    r.to(2 * bar - bar / 8);
    r.to(bar / 4);
    r.to(2 * bar - bar / 8);
    r.to(bar * 3 / 4);
    let events = vec![
        r.ev(bar, true, 60),
        r.ev(bar + bar / 4, false, 60),
        r.wrap(),
        r.ev(bar / 4, true, 64),
        r.ev(bar / 2, false, 64),
        r.wrap(),
        r.ev(bar / 2, true, 67),
        r.ev(bar * 3 / 4, false, 67),
    ];
    r.stop(events);
    let reg = r.lane().region.unwrap();
    assert_eq!((reg.from, reg.to), (6.0, 14.0), "the last complete round of the arrangement is picked");
    // All of it picked by hand: bar 2 to the end of the third round's first bar.
    let _ = r.a.update(Message::RecLane(RecLaneMsg::Lane(LaneInput::Pick { a: 2.5, b: 17.5, bars: true })));
    let _ = r.a.update(Message::RecLane(RecLaneMsg::Lane(LaneInput::Release)));
    let reg = r.lane().region.unwrap();
    assert_eq!((reg.from, reg.to), (2.0, 18.0));
    assert_eq!(r.notes(), [(0, 60, q), (bt + q, 64, q), (3 * bt + 2 * q, 67, q)]);
    let part = r.a.settings_of(r.t).part.unwrap();
    assert_eq!((part.len, part.window, part.anchor, part.start()), (4 * bt, 4 * bt, 0, 0));
    assert_eq!(r.a.free_run.part(r.t).map(|w| (w.anchor, w.free)), Some((0, true)));
}

/// Recorded round a loop region (bar 2 of two): what a later round plays shows, and is kept,
/// where it was heard.
#[test]
fn a_take_round_a_loop_region_keeps_a_later_round_where_it_was_heard() {
    let mut r = rig(false);
    let (bar, bt, q) = (r.bar, r.bar_ticks, r.q);
    r.a.studio.region = Some((bt, 2 * bt));
    r.start(bar);
    let wrap = r.wrap();
    let played = vec![r.ev(bar, true, 60), r.ev(bar + bar / 4, false, 60), wrap, r.ev(bar + bar / 4, true, 64), r.ev(bar + bar / 2, false, 64)];
    r.to(2 * bar - bar / 8);
    r.a.roll_rec.take.as_mut().unwrap().events.clone_from(&played);
    r.to(bar + bar * 3 / 4);
    assert_eq!(r.a.provisional_notes(r.t).iter().map(|n| (n.start, n.pitch)).collect::<Vec<_>>(), [(bt, 60), (bt + q, 64)]);
    // The switch and the header hold still meanwhile.
    let _ = r.a.update(Message::ToggleLoop);
    assert!(r.a.studio.looping);
    r.to(2 * bar - 1);
    r.to(bar);
    r.stop(played);
    r.a.place_roll_selection(Region { from: 4.0, to: 8.0, unit: 4.0 }).unwrap();
    assert_eq!(r.notes(), [(q, 64, q)]);
    let part = r.a.settings_of(r.t).part.unwrap();
    assert_eq!((part.len, part.anchor), (bt, 0), "on bar 2's second beat, as heard");
}

#[test]
fn a_take_on_a_warped_track_plays_back_where_it_was_played() {
    for add in [false, true] {
        let mut r = rig(add);
        // Off the grid: the first beat's second 16th late by the whole half step.
        r.a.warp_look(r.t.0, None, 75.0).unwrap();
        let (sixteenth, at) = (r.bar / 16, |k: i64| 2 * k + 1);
        let (on, off) = (r.bar + at(1) * sixteenth, r.bar + 6 * sixteenth);
        r.start(0);
        for x in [r.bar / 2, r.bar + r.bar / 2, r.bar / 8] {
            r.to(x);
        }
        let events = vec![r.ev(on, true, 60), r.ev(off, false, 60), r.wrap()];
        r.stop(events);
        // The bar it was played in goes round: as a part of its own, or repeated.
        let g = r.a.studio.groove(r.t);
        let notes = r.notes();
        assert!(notes.iter().all(|n| n.0 % r.bar_ticks == notes[0].0 % r.bar_ticks) && !notes.is_empty(), "{notes:?}");
        let (start, pitch, len) = (notes[0].0 % r.bar_ticks, notes[0].1, notes[0].2);
        let (want, end) = (at(1) * 240, 6 * 240);
        assert_ne!(start, want, "written elsewhere than it was played");
        assert!((g.onset(Some(pitch), start as f64) - want as f64).abs() < 1.5, "add {add}: sounds at {}", g.onset(Some(pitch), start as f64));
        assert!((g.onset(None, (start + len) as f64) - end as f64).abs() < 1.5, "and ends where it was let go");
    }
}
