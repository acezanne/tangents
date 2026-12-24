//! Drum tracks played and recorded live (see `drum_record`): the home row's gating, the
//! devices' pads, a scripted take over the looping arrangement (its passes layered, heard as it
//! goes, kept on the grid with offsets), add and replace, the same-step rules, keep and discard,
//! several drum tracks, the settings in old files.

use super::*;
use crate::app::projects::Projects;
use crate::app::rec_lane::{RecLaneMsg, Stage};
use crate::model::project::Store;
use crate::model::settings::MidiRec;
use crate::tempdir::TempDir;
use iced::keyboard::{Key, Location, Modifiers};

struct Rig {
    a: Tangents,
    t: TrackId,
    /// A bar's samples and ticks.
    bar: i64,
    bar_ticks: i64,
    port: u8,
    ch: u8,
    _root: TempDir,
}

/// An app on a project of its own, the default drum track empty, two bars, the free clock made
/// up (nothing plays).
fn rig() -> Rig {
    let root = TempDir::new("tangents-drum-rec");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    let t = a.studio.drums;
    let all = a.studio.drum_hits_of(t);
    a.studio.action("clear", |s, k| s.delete_drum_hits(k, t, &all)).unwrap();
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    a.rec.fake_clock = Some((0, 0));
    let bar_ticks = a.studio.ticks_per_bar();
    let bar = a.studio.samples_at(bar_ticks);
    let port = a.audition.port();
    let ch = a.studio.audition_channel(t) - 1;
    Rig { a, t, bar, bar_ticks, port, ch, _root: root }
}

fn key(code: Code, latin: &str, down: bool, modifiers: Modifiers) -> keyboard::Event {
    let k = Key::Character(latin.into());
    if down {
        keyboard::Event::KeyPressed {
            key: k.clone(),
            modified_key: k,
            physical_key: Physical::Code(code),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    } else {
        keyboard::Event::KeyReleased { key: k.clone(), modified_key: k, physical_key: Physical::Code(code), location: Location::Standard, modifiers }
    }
}

impl Rig {
    /// A note struck at timeline sample `at` (with its release a moment later).
    fn hit(&self, at: i64, note: u8, velocity: u8) -> [RecordedMidi; 2] {
        let on = RecordedMidi { at, port: self.port, status: 0x90 | self.ch, data1: note, data2: velocity };
        [on, RecordedMidi { at: at + 100, status: 0x80 | self.ch, data2: 0, ..on }]
    }

    fn wrap(&self) -> RecordedMidi {
        RecordedMidi { at: self.a.studio.loop_range().1, port: u8::MAX, status: RecordedMidi::WRAP, data1: 0, data2: 0 }
    }

    fn ms(&self, ms: f64) -> i64 {
        (ms / 1000.0 * f64::from(self.a.studio.engine.session().sample_rate.hz())).round() as i64
    }

    fn start(&mut self, at: i64) {
        self.a.roll_rec.test_position = Some(at);
        let _ = self.a.update(Message::OnDrums(self.t.0, Box::new(toggle(self.t.0))));
        assert!(self.a.rec.lane.as_ref().is_some_and(|l| l.capturing() && l.track == self.t && l.drums), "{:?}", self.a.roll_rec.note);
    }

    fn to(&mut self, at: i64) {
        self.a.roll_rec.test_position = Some(at);
        let _ = self.a.update(Message::Tick(std::time::Instant::now()));
    }

    fn stop(&mut self, events: Vec<RecordedMidi>) {
        self.a.roll_rec.test_events = Some(events);
        assert!(self.a.rec_space());
        self.a.roll_rec_tick();
        assert_eq!(self.a.rec.lane.as_ref().map(|l| l.stage), Some(Stage::Picking));
    }

    /// Three passes round the two bars: a kick 10 ms late on 1, then a snare 5 ms early on
    /// beat 2 of bar 2, then a soft hat on the first off-beat.
    fn layered(&self) -> Vec<RecordedMidi> {
        let (bar, q) = (self.bar, self.bar / 4);
        let mut v = Vec::new();
        v.extend(self.hit(self.ms(10.0), 36, 100));
        v.push(self.wrap());
        v.extend(self.hit(bar + q - self.ms(5.0), 38, 90));
        v.push(self.wrap());
        v.extend(self.hit(q / 2, 42, 70));
        v
    }

    /// The take begun at the top, round the loop twice, stopped early in the third pass.
    fn passes(&mut self) {
        let bar = self.bar;
        for at in [bar / 2, bar + bar / 2, bar / 4, bar + bar / 2, bar / 8] {
            self.to(at);
        }
    }

    fn take(&mut self) {
        self.start(0);
        self.passes();
        let e = self.layered();
        self.stop(e);
    }

    fn hits(&self) -> Vec<(usize, i64, u8)> {
        let mut v: Vec<_> = self.a.studio.drum_hits_full(self.t).into_iter().map(|h| (h.0, h.1, h.3)).collect();
        v.sort_unstable();
        v
    }
}

fn row(name: &str) -> usize {
    crate::model::drums::ROWS.iter().position(|r| *r == name).unwrap()
}

/// The notes of drum track `t`'s clip in session `s`.
fn notes_in(a: &Tangents, s: &soundcraft_engine::model::Session, t: TrackId) -> Vec<(u8, i64)> {
    let clip = a.studio.drum_clip_of(t).unwrap();
    s.track(t)
        .unwrap()
        .clips()
        .iter()
        .filter(|c| c.id == clip)
        .flat_map(|c| match &c.content {
            soundcraft_engine::model::ClipContent::Midi { sequence } => sequence.notes.iter().map(|n| (n.pitch, n.start)).collect(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn the_home_row_plays_the_pads_only_while_armed_and_the_shortcuts_come_back() {
    let mut r = rig();
    let a = &mut r.a;
    let t = r.t;
    // Not armed: a opens the add menu as ever.
    let _ = a.update(Message::Key(key(Code::KeyA, "a", true, Modifiers::empty())));
    assert_eq!(a.view.popup, Some(crate::state::Popup::Add));
    assert_eq!(a.drum_keys_held(), 0);
    let _ = a.update(Message::Escape);
    // Armed (the rec button): f strikes the kick on the app's port, the realtime path.
    a.roll_rec.test_position = Some(0);
    let _ = a.update(Message::OnDrums(t.0, Box::new(toggle(t.0))));
    assert_eq!(a.drum_armed(), Some(t));
    let tool = a.view.tool;
    let _ = a.update(Message::Key(key(Code::KeyF, "f", true, Modifiers::empty())));
    let _ = a.update(Message::Key(key(Code::KeyD, "d", true, Modifiers::SHIFT)));
    assert_eq!(a.drum_keys_held(), 2);
    assert_eq!(a.view.tool, tool, "d does not pick a tool");
    let _ = a.update(Message::Key(key(Code::KeyA, "a", true, Modifiers::empty())));
    assert_eq!(a.view.popup, None, "a strikes the rim, the add menu waits");
    let (port, ch) = (a.audition.port(), a.studio.audition_channel(t) - 1);
    let struck = a.audition.held().struck(std::time::Instant::now(), std::time::Duration::from_secs(60), |p, c| p == port && c == ch);
    let map = a.studio.drum_map_of(t);
    assert!(struck.iter().any(|s| (s.0, s.1) == (map.note(row("bd")), 100)), "{struck:?}");
    assert!(struck.iter().any(|s| (s.0, s.1) == (map.note(row("sd")), 127)), "shift accents");
    let _ = a.update(Message::Key(key(Code::KeyF, "f", false, Modifiers::empty())));
    assert_eq!(a.drum_keys_held(), 2);
    // The digits stay shortcuts; a muted pad strikes nothing.
    let _ = a.update(Message::Key(key(Code::Digit2, "2", true, Modifiers::empty())));
    assert!(a.studio.row_mutes_of(t)[1], "2 mutes the snare row");
    let _ = a.update(Message::Key(key(Code::KeyD, "d", false, Modifiers::empty())));
    let _ = a.update(Message::Key(key(Code::KeyD, "d", true, Modifiers::empty())));
    assert_eq!(a.drum_keys_held(), 1);
    // Esc throws the take away and closes the helper: the keys let go, the shortcuts are back.
    let _ = a.update(Message::Escape);
    assert_eq!(a.drum_armed(), None);
    assert_eq!(a.drum_keys_held(), 0);
    let _ = a.update(Message::Key(key(Code::KeyA, "a", true, Modifiers::empty())));
    assert_eq!(a.view.popup, Some(crate::state::Popup::Add));
}

#[test]
fn armed_the_devices_play_the_pads_by_general_midi() {
    let mut r = rig();
    let t = r.t;
    let targets = r.a.studio.live_targets();
    assert_ne!(targets.devices(), Some(Some(t)));
    assert_eq!(targets.pad(35), None);
    let _ = r.a.update(Message::ToggleRowMute(row("rim")));
    r.start(0);
    assert_eq!(targets.devices(), Some(Some(t)), "the drum track takes the devices");
    let map = r.a.studio.drum_map_of(t);
    assert_eq!(targets.pad(35), Some(Some((map.note(row("bd")), 0))));
    assert_eq!(targets.pad(40), Some(Some((map.note(row("sd")), 0))));
    assert_eq!(targets.pad(37), Some(None), "a muted pad strikes nothing");
    assert_eq!(targets.pad(60), Some(None), "no row");
    // The helper's input: none.
    let _ = r.a.update(Message::OnRoll(t.0, crate::app::roll_tracks::RollMsg::Input(Some(String::new()))));
    assert_eq!(targets.devices(), Some(None));
    let _ = r.a.update(Message::OnRoll(t.0, crate::app::roll_tracks::RollMsg::Input(None)));
    let _ = r.a.update(Message::Escape);
    assert_eq!(targets.pad(35), None, "disarmed: keys as they are");
    assert_ne!(targets.devices(), Some(Some(t)));
}

#[test]
fn a_layered_take_lands_on_the_grid_with_its_offsets_one_undo_step() {
    let mut r = rig();
    let undo = r.a.studio.engine.undo_history().len();
    r.take();
    // Picked: the whole take folded onto the two bars, placed as ✓ would keep it.
    let (bt, q) = (r.bar_ticks, r.bar_ticks / 4);
    let mut want = vec![(row("bd"), 0, 100), (row("sd"), bt + q, 90), (row("hh"), q / 2, 70)];
    want.sort_unstable();
    assert_eq!(r.hits(), want);
    let ms = |h: (usize, i64)| r.a.studio.hit_nudge(r.t, h);
    assert!((ms((row("bd"), 0)).unwrap() - 10.0).abs() < 0.6, "{:?}", ms((row("bd"), 0)));
    assert!((ms((row("sd"), bt + q)).unwrap() + 5.0).abs() < 0.6);
    assert_eq!(ms((row("hh"), q / 2)), None, "on the step");
    let _ = r.a.update(Message::RecLane(RecLaneMsg::Keep));
    assert!(r.a.rec.lane.is_none() && r.a.drum_armed().is_none());
    assert_eq!(r.a.studio.engine.undo_history().len(), undo + 1, "one undo step");
    assert!(r.a.ar.suggest.is_none(), "autorepeat suggests nothing for recorded hits");
    let _ = r.a.update(Message::Undo);
    assert!(r.hits().is_empty());
}

#[test]
fn grid_timing_drops_the_offsets() {
    let mut r = rig();
    let t = r.t;
    let _ = r.a.update(Message::RollRec(RollRecMsg::Grid(t.0, true)));
    assert!(r.a.midi_rec_of(t).drum_grid);
    r.take();
    assert_eq!(r.hits().len(), 3);
    assert!(r.a.studio.drum_hits_of(t).iter().all(|h| r.a.studio.hit_nudge(t, *h).is_none()));
    // Played again while picking: the offsets come back.
    let _ = r.a.update(Message::RollRec(RollRecMsg::Grid(t.0, false)));
    assert!(r.a.studio.hit_nudge(t, (row("bd"), 0)).is_some());
}

#[test]
fn earlier_passes_are_heard_on_later_ones_the_document_untouched() {
    let mut r = rig();
    let (bar, t) = (r.bar, r.t);
    let undo = r.a.studio.engine.undo_history().len();
    r.start(0);
    assert!(r.a.roll_rec.drum.preview.is_none(), "adding, nothing played: the track as it is");
    // The kick played in pass 1, the timeline just past it: into what the player hears.
    r.a.roll_rec.test_events = Some(r.hit(r.ms(10.0), 36, 100).to_vec());
    r.to(bar / 2);
    let s = r.a.roll_rec.drum.preview.clone().expect("a preview");
    let note = r.a.studio.drum_map_of(t).note(row("bd"));
    assert_eq!(notes_in(&r.a, &s, t), vec![(note, 0)], "heard from the next pass on");
    assert!(r.a.studio.drum_hits_of(t).is_empty(), "the document untouched");
    assert_eq!(r.a.studio.engine.undo_history().len(), undo);
    // Thrown away: the preview goes, nothing left.
    let _ = r.a.update(Message::Escape);
    assert!(r.a.roll_rec.drum.preview.is_none());
    assert!(r.a.studio.drum_hits_of(t).is_empty());
    assert_eq!(r.a.studio.engine.undo_history().len(), undo, "discard leaves no trace");
}

#[test]
fn a_hit_played_early_on_the_grid_joins_once_the_playhead_passes_its_step() {
    let mut r = rig();
    let t = r.t;
    let _ = r.a.update(Message::RollRec(RollRecMsg::Grid(t.0, true)));
    r.start(0);
    let q = r.bar / 4;
    // Hard on the grid, struck 20 ms before beat 2: it sounds on beat 2, not yet passed.
    r.a.roll_rec.test_events = Some(r.hit(q - r.ms(20.0), 36, 100).to_vec());
    r.to(q - r.ms(10.0));
    assert!(r.a.roll_rec.drum.preview.is_none(), "not before its step has played");
    r.to(q + r.ms(10.0));
    assert!(r.a.roll_rec.drum.preview.is_some());
    let _ = r.a.update(Message::Escape);
}

#[test]
fn adding_merges_and_takes_a_steps_place_replacing_replaces() {
    let mut r = rig();
    let t = r.t;
    let (bt, q) = (r.bar_ticks, r.bar_ticks / 4);
    let old = [(row("bd"), 0, q / 4, 50, 0), (row("cp"), bt + 3 * q, q / 4, 80, 0)];
    r.a.studio.action("old", |s, k| s.add_drum_hits(k, t, &old)).unwrap();
    r.a.sync();
    r.take();
    // The kick on 1 takes the old one's place (its velocity, its offset); the clap stays.
    let h = r.hits();
    assert_eq!(h.iter().filter(|x| x.0 == row("bd")).collect::<Vec<_>>(), vec![&(row("bd"), 0, 100)]);
    assert!(h.contains(&(row("cp"), bt + 3 * q, 80)));
    assert_eq!(h.len(), 4);
    let _ = r.a.update(Message::Escape);
    assert_eq!(r.hits(), vec![(row("bd"), 0, 50), (row("cp"), bt + 3 * q, 80)], "thrown away: as before");
    // Replace: silent from the start (the preview has none of the old hits), kept alone.
    let _ = r.a.update(Message::RollRec(RollRecMsg::Add(t.0, false)));
    assert!(r.a.midi_rec_of(t).drum_replace);
    r.start(0);
    let s = r.a.roll_rec.drum.preview.clone().expect("replacing: a preview at once");
    assert!(notes_in(&r.a, &s, t).is_empty(), "the track's own hits silent");
    assert!(!r.a.studio.stopped(t), "not stopped: the take's passes are heard");
    r.passes();
    let e = r.layered();
    r.stop(e);
    let _ = r.a.update(Message::RecLane(RecLaneMsg::Keep));
    assert_eq!(r.hits().len(), 3);
    assert!(!r.hits().iter().any(|x| x.0 == row("cp")), "replaced");
    let _ = r.a.update(Message::Undo);
    assert_eq!(r.hits().len(), 2);
}

#[test]
fn a_short_piece_repeats_across_the_arrangement_or_once() {
    let mut r = rig();
    let q = r.bar / 4;
    r.start(0);
    r.to(r.bar / 2);
    r.to(r.bar + r.bar / 4);
    // One clap on beat 2 of bar 2: that bar picked.
    let e = r.hit(r.bar + q, 39, 90).to_vec();
    r.stop(e);
    let (bt, qt) = (r.bar_ticks, r.bar_ticks / 4);
    let pick = r.a.rec.lane.as_ref().and_then(|l| l.region).unwrap();
    assert!((pick.beats() - 4.0).abs() < 1e-9, "{pick:?}");
    assert!(r.a.rec_repeat(), "a bar in two: it repeats");
    assert_eq!(r.hits(), vec![(row("cp"), qt, 90), (row("cp"), bt + qt, 90)]);
    let _ = r.a.update(Message::RecLane(RecLaneMsg::Repeat));
    assert_eq!(r.hits(), vec![(row("cp"), bt + qt, 90)], "once, where it was played");
    let _ = r.a.update(Message::RecLane(RecLaneMsg::Repeat));
}

#[test]
fn several_drum_tracks_record_on_their_own() {
    let mut r = rig();
    let base = r.t;
    let _ = r.a.update(Message::AddDrumTrack);
    let other = r.a.studio.drums;
    assert_ne!(other, base);
    r.t = other;
    r.ch = r.a.studio.audition_channel(other) - 1;
    r.take();
    let _ = r.a.update(Message::RecLane(RecLaneMsg::Keep));
    assert_eq!(r.a.studio.drum_hits_of(other).len(), 3);
    assert!(r.a.studio.drum_hits_of(base).is_empty());
    // The base track takes only its own channel of the app's port.
    r.t = base;
    r.start(0);
    r.to(r.bar / 2);
    let wrong = RecordedMidi { at: 10, port: r.port, status: 0x90 | r.ch, data1: 36, data2: 100 };
    r.stop(vec![wrong]);
    assert!(r.a.rec.lane.as_ref().unwrap().notes.is_empty());
    let _ = r.a.update(Message::Escape);
}

#[test]
fn the_recording_settings_are_kept_and_old_files_read_as_before() {
    let old: MidiRec = serde_json::from_str("{\"add\":true}").unwrap();
    assert_eq!(old, MidiRec { add: true, drum_replace: false, drum_grid: false });
    let v = serde_json::to_value(MidiRec { add: true, ..MidiRec::default() }).unwrap();
    assert_eq!(v, serde_json::json!({"add": true}), "nothing new written for a piano roll");
    let mut r = rig();
    let t = r.t;
    assert!(!r.a.midi_rec_of(t).drum_replace, "drums add by default");
    let _ = r.a.update(Message::RollRec(RollRecMsg::Add(t.0, false)));
    assert_eq!(r.a.midi_rec_of(t), MidiRec { add: false, drum_replace: true, drum_grid: false });
}

#[test]
fn hits_on_a_warped_track_keep_their_step_and_play_back_where_they_were_played() {
    let mut r = rig();
    r.a.warp_look(r.t.0, None, 75.0).unwrap();
    let (s, late) = (r.bar / 16, r.ms(8.0));
    // The second 16th as the shuffle sounds it (half a step late), and 8 ms after that; one on
    // the third.
    let struck = [(1, s + s / 2 + late), (2, 2 * s)];
    for grid in [false, true] {
        let _ = r.a.update(Message::RollRec(RollRecMsg::Grid(r.t.0, grid)));
        r.start(0);
        r.passes();
        let mut e: Vec<_> = struck.iter().flat_map(|(_, at)| r.hit(*at, 36, 100)).collect();
        e.extend([r.wrap(), r.wrap()]);
        r.stop(e);
        let bd = row("bd");
        // (The one bar played in goes round.)
        let first: Vec<_> = r.hits().into_iter().filter(|h| h.1 < r.bar_ticks).collect();
        assert_eq!(first, vec![(bd, 240, 100), (bd, 480, 100)], "the steps they were meant for");
        let nudge = r.a.studio.hit_nudge(r.t, (bd, 240));
        if grid {
            assert_eq!(nudge, None);
        } else {
            assert!((nudge.unwrap() - 8.0).abs() < 0.6, "from where the step sounds: {nudge:?}");
            let ms = r.a.studio.hit_nudge(r.t, (bd, 480)).unwrap_or(0.0);
            assert!(ms.abs() < 0.6, "{ms}");
        }
        let _ = r.a.update(Message::RecLane(RecLaneMsg::Discard));
    }
}
