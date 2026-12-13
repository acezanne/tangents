use super::*;
use crate::app::roll::tests_support::app;
use crate::app::roll_tracks::RollMsg;

struct Rig {
    a: Tangents,
    t: TrackId,
    /// A bar's samples and ticks.
    bar: i64,
    bar_ticks: i64,
    /// The app's port, and the track's channel on it (0-based).
    port: u8,
    ch: u8,
}

/// An app with a piano roll instrument, its helper open, the free clock at 0.
fn rig(f: impl FnOnce(&mut MidiRec)) -> Rig {
    let mut a = app();
    let _ = a.update(Message::AddRollTrack);
    let t = a.studio.roll_tracks()[0].track;
    let _ = a.update(Message::RollRec(RollRecMsg::Toggle(t.0)));
    assert_eq!(a.roll_rec.open, Some(t));
    a.set_midi_rec(t, f);
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    a.rec.fake_clock = Some((0, 0));
    let bar_ticks = a.studio.ticks_per_bar();
    let bar = a.studio.samples_at(bar_ticks);
    let port = a.audition.port();
    let ch = a.studio.audition_channel(t) - 1;
    Rig { a, t, bar, bar_ticks, port, ch }
}

impl Rig {
    fn ev(&self, at: i64, on: bool, pitch: u8) -> RecordedMidi {
        RecordedMidi { at, port: self.port, status: if on { 0x90 } else { 0x80 } | self.ch, data1: pitch, data2: if on { 90 } else { 0 } }
    }

    /// Starts a take, lets it begin with the timeline at `at`, plays `events` and stops it.
    fn take(&mut self, at: i64, events: Vec<RecordedMidi>, stop_at: i64) {
        let t = self.t;
        let _ = self.a.update(Message::RollRec(RollRecMsg::Start(t.0)));
        let start = self.a.roll_rec.take.as_ref().expect("a take").start;
        assert_eq!(start, self.bar, "a bar's count-in from the bar line at 0");
        self.a.roll_rec_tick();
        assert!(self.a.roll_rec.take.as_ref().unwrap().began.is_none(), "counting in");
        assert!(self.a.roll_take_status().unwrap().0.starts_with("recording in"));
        self.a.rec.fake_clock = Some((start, 0));
        self.a.roll_rec.test_position = Some(at);
        self.a.roll_rec_tick();
        assert!(self.a.roll_rec.take.as_ref().unwrap().began.is_some(), "begun");
        self.a.roll_rec.test_events = Some(events);
        self.a.roll_rec.test_position = Some(stop_at);
        assert!(self.a.rec_space(), "space stops it");
        self.a.roll_rec_tick();
        assert!(self.a.roll_rec.take.is_none(), "{:?}", self.a.roll_rec.note);
        self.a.sync();
    }

    fn notes(&self) -> Vec<(i64, u8, i64)> {
        let clip = self.a.studio.roll_tracks()[0].clip;
        let mut v: Vec<_> = self.a.studio.hand_notes_of(clip).into_iter().map(|(k, _)| (k.start, k.pitch, k.length)).collect();
        v.sort_unstable();
        v
    }
}

#[test]
fn a_loop_take_goes_round_the_arrangement_each_round_adding_in_one_undo_step() {
    let mut r = rig(|_| {});
    let (bar, q) = (r.bar, r.bar_ticks / 4);
    let total = r.a.studio.loop_range().1;
    let undo = r.a.studio.engine.undo_history().len();
    // Begins on bar 2 (an arrangement of 2 bars loops): a note, the loop goes round, another.
    let wrap = RecordedMidi { at: total, port: u8::MAX, status: RecordedMidi::WRAP, data1: 0, data2: 0 };
    let events = vec![r.ev(bar, true, 60), r.ev(bar + bar / 4, false, 60), wrap, r.ev(0, true, 64), r.ev(bar / 4, false, 64)];
    r.take(bar + 5, events, bar / 2);
    assert_eq!(r.notes(), [(0, 64, q), (r.bar_ticks, 60, q)]);
    assert_eq!(r.a.studio.engine.undo_history().len(), undo + 1, "one undo step");
    assert!(r.a.roll_rec.note.as_deref().is_some_and(|n| n.starts_with("kept 2 notes")), "{:?}", r.a.roll_rec.note);
    let _ = r.a.update(Message::Undo);
    assert!(r.notes().is_empty());
    assert_eq!(r.a.studio.loop_hold, None);
}

#[test]
fn playing_through_past_the_end_keeps_the_part_whole_to_play_through() {
    let mut r = rig(|m| m.through = true);
    let (bar, q) = (r.bar, r.bar_ticks / 4);
    let bars = r.a.studio.bars();
    let end = r.a.studio.loop_range().1;
    // From the end of the arrangement on, straight: a note a bar past its end.
    let events = vec![r.ev(end + bar, true, 60), r.ev(end + bar + bar / 4, false, 60)];
    r.take(end, events, end + bar + bar / 2);
    // The arrangement stays; the part is the whole take, in whole bars, and plays through on
    // the free clock.
    assert_eq!(r.a.studio.bars(), bars);
    let part = settings::Part::whole(4 * r.bar_ticks);
    assert_eq!(r.a.settings_of(r.t).part, Some(part));
    assert_eq!(r.notes(), [(r.a.studio.ticks_at(end + bar), 60, q)], "intact past the end");
    assert_eq!(r.a.free_run.part(r.t), Some(soundcraft_mix::PartWindow { from: 0, len: 4 * r.bar_ticks, anchor: 0, free: true }));
    assert!(r.a.kept_take(r.t).is_none(), "no take kept the old way");
    assert!(r.a.roll_rec.note.as_deref().is_some_and(|n| n.contains("longer than the arrangement")));
    // Saved with the track's settings.
    let json = serde_json::to_string(&r.a.projects.meta.tracks).unwrap();
    let back: settings::Tracks = serde_json::from_str(&json).unwrap();
    assert_eq!(settings::of(&back, r.t.0).part, Some(part));
    let _ = r.a.update(Message::Undo);
    assert_eq!((r.a.studio.bars(), r.notes().len(), r.a.settings_of(r.t).part), (bars, 0, None), "one undo step takes both back");
    assert_eq!(r.a.free_run.part(r.t), None);
}

/// Over a part the roll shows through its window, a loop take lands where it was heard.
#[test]
fn a_take_over_a_short_part_window_lands_in_the_window_as_heard() {
    let mut r = rig(|m| m.through = true);
    let (bar, q) = (r.bar, r.bar_ticks / 4);
    let end = r.a.studio.loop_range().1;
    let events = vec![r.ev(end + bar, true, 60), r.ev(end + bar + bar / 4, false, 60)];
    r.take(end, events, end + bar + bar / 2);
    // The part's bar 3 alone, repeating over the two bars.
    let (t, bt) = (r.t, r.bar_ticks);
    let key = r.a.studio.gesture("part-window");
    let mark = r.a.new_mark();
    r.a.set_window(&key, mark, t, (2 * bt, bt)).unwrap();
    r.a.studio.end_gesture();
    r.a.sync();
    r.a.set_midi_rec(t, |m| m.through = false);
    r.a.rec.fake_clock = Some((0, 0));
    let before = r.notes();
    // A note on the arrangement's bar 2: the repeat of the part's bar 3.
    let events = vec![r.ev(bar, true, 67), r.ev(bar + bar / 4, false, 67)];
    r.take(bar + 5, events, bar + bar / 2);
    let new: Vec<_> = r.notes().into_iter().filter(|n| !before.contains(n)).collect();
    assert_eq!(new, [(2 * bt, 67, q)]);
    assert!(before.iter().all(|n| r.notes().contains(n)), "the rest of the part as it was");
}

#[test]
fn replace_snap_the_pedal_and_the_tracks_input_shape_what_is_kept() {
    let mut r = rig(|m| {
        m.replace = true;
        m.snap = true;
        m.bars = Some(1);
    });
    let (bar, q) = (r.bar, r.bar_ticks / 4);
    // A note already there in the window goes; one outside stays.
    let clip = r.a.studio.roll_tracks()[0].clip;
    let k = |start, pitch| (NoteKey { pitch, start, length: q }, 100);
    r.a.studio.action("notes", |s, key| s.add_hand_notes(key, clip, &[k(0, 50), k(r.bar_ticks + q, 52)])).unwrap();
    // A device the track does not listen to.
    r.a.audition.stand_in_devices(&["keys", "pads"]);
    let pads = r.a.audition.feed().ports().assign("pads");
    let _ = r.a.update(Message::OnRoll(r.t.0, RollMsg::Input(Some("keys".into()))));
    let pedal = |at, v| RecordedMidi { at, port: r.port, status: 0xB0 | r.ch, data1: 64, data2: v };
    let events = vec![
        r.ev(bar + 30, true, 60), // a little late: snapped to the bar
        pedal(bar + 100, 127),
        r.ev(bar + bar / 8, false, 60), // held by the pedal...
        pedal(bar + bar / 2, 0),        // ...to here
        RecordedMidi { at: bar + 10, port: pads, status: 0x90, data1: 70, data2: 99 },
        RecordedMidi { at: bar + 20, port: pads, status: 0x80, data1: 70, data2: 0 },
    ];
    r.take(bar + 5, events, bar + bar * 3 / 4);
    // Snapped, the start moves and the length stays as played: to where the pedal came up.
    let held = r.a.studio.ticks_at(bar + bar / 2) - r.a.studio.ticks_at(bar + 30);
    assert_eq!(r.notes(), [(0, 50, q), (r.bar_ticks, 60, held)], "the window's note replaced; the pedal's length; pads left out");
}

#[test]
fn nothing_played_keeps_nothing_and_escape_calls_a_take_off() {
    let mut r = rig(|_| {});
    let undo = r.a.studio.engine.undo_history().len();
    r.take(r.bar, vec![], r.bar * 3 / 2);
    assert_eq!(r.a.roll_rec.note.as_deref(), Some("nothing played: no take"));
    assert_eq!(r.a.studio.engine.undo_history().len(), undo);
    let _ = r.a.update(Message::RollRec(RollRecMsg::Start(r.t.0)));
    assert!(r.a.rec_escape());
    assert!(r.a.roll_rec.take.is_none());
}

#[test]
fn extract_to_shapes_makes_a_canvas_instrument_and_leaves_the_source() {
    let mut r = rig(|_| {});
    let clip = r.a.studio.roll_tracks()[0].clip;
    let q = r.bar_ticks / 4;
    let notes: Vec<(NoteKey, u8)> =
        [60u8, 62, 64, 65].iter().enumerate().map(|(i, &p)| (NoteKey { pitch: p, start: i as i64 * q, length: q }, 90)).collect();
    r.a.studio.action("notes", |s, k| s.add_hand_notes(k, clip, &notes)).unwrap();
    r.a.sync();
    let (insts, shapes, undo) = (r.a.studio.instruments().len(), r.a.canvas.shapes.len(), r.a.studio.engine.undo_history().len());
    let _ = r.a.update(Message::OnRoll(r.t.0, RollMsg::Extract));
    assert_eq!(r.a.studio.instruments().len(), insts + 1, "{:?}", r.a.status);
    assert!(r.a.canvas.shapes.len() > shapes);
    assert_eq!(r.a.studio.engine.undo_history().len(), undo + 1);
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
    let mut r = rig(|_| {});
    let _ = r.a.update(Message::SetRoot(0));
    let _ = r.a.update(Message::SetMode("major".into()));
    let _ = r.a.update(Message::OnRoll(r.t.0, RollMsg::Snap));
    let (bar, q) = (r.bar, r.bar_ticks / 4);
    // While it records: what is played so far, a key still down lasting until now.
    let t = r.t;
    let _ = r.a.update(Message::RollRec(RollRecMsg::Start(t.0)));
    let start = r.a.roll_rec.take.as_ref().unwrap().start;
    r.a.rec.fake_clock = Some((start, 0));
    r.a.roll_rec.test_position = Some(bar);
    r.a.roll_rec_tick();
    let played = vec![r.ev(bar, true, 61), r.ev(bar + bar / 4, false, 61), r.ev(bar + bar / 2, true, 66)];
    r.a.roll_rec.take.as_mut().unwrap().events = played;
    r.a.roll_rec.test_position = Some(bar + bar * 3 / 4);
    let shown: Vec<(i64, u8, i64)> = r.a.provisional_notes(t).iter().map(|n| (n.start, n.pitch, n.length)).collect();
    assert_eq!(shown, [(r.bar_ticks, 60, q), (r.bar_ticks + 2 * q, 65, q)], "as they sound");
    r.a.cancel_roll_take(None);
    assert!(r.a.provisional_notes(t).is_empty());
    r.a.audition.feed().forgive_passes();
    (r.a.rec.fake_clock, r.a.roll_rec.test_position) = (Some((0, 0)), None);
    // Kept: the corrected pitches.
    r.take(bar, vec![r.ev(bar, true, 61), r.ev(bar + bar / 4, false, 61)], bar + bar / 2);
    assert_eq!(r.notes(), [(r.bar_ticks, 60, q)]);
}

#[test]
fn a_take_with_a_chord_on_keeps_the_keys_struck_so_it_plays_back_as_heard() {
    let mut r = rig(|_| {});
    let _ = r.a.update(Message::SetRoot(0));
    let _ = r.a.update(Message::SetMode("major".into()));
    let _ = r.a.update(Message::Chords(crate::app::chords::ChordMsg::Pick(Some((4, crate::model::chords::Kind::Triad)))));
    let (bar, q) = (r.bar, r.bar_ticks / 4);
    // E4 struck: heard as D4 through the chord, live.
    let t = r.t;
    assert!(r.a.chords.maps.live_map(t).is_some_and(|m| m[64] == 62));
    r.take(bar, vec![r.ev(bar, true, 64), r.ev(bar + bar / 4, false, 64)], bar + bar / 2);
    // Kept as struck (not moved twice): the player moves it to D once, as it was heard.
    assert_eq!(r.notes(), [(r.bar_ticks, 64, q)]);
    assert_eq!(r.a.chords.maps.map(t, 64, true, None), 62);
}
