//! The instrument switch (see `inst_switch`): its positions, each keeping its own instrument;
//! old projects as they were; off silent with its MIDI still out; the plug-in chooser and its
//! cancel; undo, redo, save and open; lanes and matrix rows kept; the layout for more positions.
//!
//! No plug-in is hosted in tests (nobody's installed plug-ins are scanned or loaded): the
//! built-in sampler, which the "plug-in" position also plays, stands in for one, and a plug-in's
//! state is checked as the insert keeps it (its bytes), not as a plug-in reads it.

use super::{InstMsg, POSITIONS, Pos, rows_for};
use crate::app::midi::MidiMsg;
use crate::app::{Message, Projects, Tangents};
use crate::model::matrix::{PerfKind, Slot, Source, Target, What};
use crate::model::notes::NoteKey;
use crate::model::settings::{MidiSetting, TrackSettings};
use crate::state::Popup;
use crate::studio::SYNTH;
use soundcraft_dsp::plugins::mid::MID_ID;
use soundcraft_dsp::plugins::piano::PIANO_ID;
use soundcraft_engine::model::TrackId;
use soundcraft_mix::OutFlags;
use soundcraft_playback::Player;
use soundcraft_playback::midi_out::Sink;
use soundcraft_time::Range;
use std::sync::{Arc, Mutex};

const SAMPLER: &str = "sampler";

fn app() -> Tangents {
    let (studio, projects, _) = Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a
}

fn pick(a: &mut Tangents, t: TrackId, p: Pos) {
    let _ = a.update(Message::Inst(InstMsg::Pick(t.0, p)));
}

fn plug(a: &mut Tangents, t: TrackId, id: &str) {
    let _ = a.update(Message::Inst(InstMsg::Plugin(t.0, id.into())));
}

fn instrument(a: &Tangents, t: TrackId) -> Option<String> {
    a.studio.instrument(t)
}

fn param(a: &Tangents, t: TrackId, id: &str) -> Option<f32> {
    a.studio.param_of(t, id)
}

fn set(a: &mut Tangents, id: &str, v: f32) {
    a.studio.action("param", |s, k| s.set_param(k, id, v)).unwrap();
}

/// The drums muted (only the synth is heard).
fn quiet_drums(a: &mut Tangents) {
    let d = a.studio.drums;
    a.studio.action("mute", |s, k| s.set_mute(k, d, true)).unwrap();
}

/// A chord on the first beats of the synth, and a note later on; the drums muted.
fn notes(a: &mut Tangents) {
    quiet_drums(a);
    let q = a.studio.ticks_per_beat();
    a.studio
        .action("notes", |s, k| {
            for p in [48u8, 55, 60] {
                s.add_note(k, &NoteKey { pitch: p, start: 0, length: 2 * q })?;
            }
            s.add_note(k, &NoteKey { pitch: 67, start: 2 * q, length: q })
        })
        .unwrap();
}

fn bounce(a: &mut Tangents) -> Vec<f32> {
    let path = crate::tempdir::TempFile::new("tangents-inst", "b.wav");
    a.studio.bounce(&path).unwrap();
    crate::recording::read_wav(&path).unwrap().0.into_iter().next().unwrap()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<(String, Vec<u8>)>>>);

impl Sink for Log {
    fn send(&mut self, port: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.lock().unwrap().push((port.to_string(), bytes.to_vec()));
        Ok(())
    }
}

/// An app whose MIDI goes to a log, a port "synth box" enabled.
fn app_with_midi(log: &Log) -> Tangents {
    let mut a = app();
    let l = log.clone();
    a.midi.test_sink = Some(Box::new(move || Box::new(l.clone())));
    a.midi_msg(MidiMsg::Enable("synth box".into()));
    a
}

#[test]
fn the_synth_is_shown_as_tg_synth_and_kept_under_its_old_id() {
    let mut a = app();
    let t = a.studio.synth;
    assert_eq!(instrument(&a, t).as_deref(), Some(SYNTH), "the stored id stays");
    assert_eq!(SYNTH, "subtractive_synth");
    assert_eq!(a.instrument_name(Some(SYNTH)), "tg-synth");
    assert!(a.builtin.iter().any(|p| p.id == SYNTH && p.name == "tg-synth"), "the lists show it so");
    assert_eq!(POSITIONS[0].1, "tg-synth");
    // The matrix's targets name it so too.
    let offers = a.matrix_offers();
    assert!(offers.iter().any(|o| o.target.track == t.0 && o.thing == "tg-synth"), "matrix targets");
    assert!(!offers.iter().any(|o| o.thing.contains("subsynth")));
    // Saved and opened: the session still says subtractive_synth.
    let dir = crate::tempdir::TempDir::new("tangents-inst-name");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("s.scraft");
    a.studio.save(&path).unwrap();
    let o = crate::studio::Studio::open(&path).unwrap();
    assert_eq!(o.instrument(o.synth).as_deref(), Some(SYNTH));
    let _ = a.update(Message::Tick(std::time::Instant::now()));
}

#[test]
fn every_position_plays_its_instrument_and_off_turns_its_own_sound_off() {
    let mut a = app();
    let t = a.studio.synth;
    assert_eq!(a.inst_pos(t), Pos::Synth, "a new project's synth");
    for (p, id) in [(Pos::Mid, MID_ID), (Pos::Piano, PIANO_ID), (Pos::Synth, SYNTH)] {
        pick(&mut a, t, p);
        assert_eq!(instrument(&a, t).as_deref(), Some(id), "{p:?}");
        assert_eq!(a.inst_pos(t), p);
        assert!(a.midi_of(t).internal);
    }
    pick(&mut a, t, Pos::Off);
    assert_eq!(a.inst_pos(t), Pos::Off);
    assert!(!a.midi_of(t).internal, "off: its own sound off");
    assert_eq!(instrument(&a, t).as_deref(), Some(SYNTH), "the instrument kept, dormant");
    assert!(a.studio.silent.contains(&t));
    // Back on: the same one, as it was.
    pick(&mut a, t, Pos::Synth);
    assert!(a.midi_of(t).internal && !a.studio.silent.contains(&t));
    // Off, then another: that one plays, its own sound on.
    pick(&mut a, t, Pos::Off);
    pick(&mut a, t, Pos::Piano);
    assert_eq!((instrument(&a, t).as_deref(), a.midi_of(t).internal), (Some(PIANO_ID), true));
}

#[test]
fn new_tracks_start_on_tg_synth_with_midi_out_off() {
    let mut a = app();
    let _ = a.update(Message::AddInstrument);
    let canvas = a.studio.instruments().last().unwrap().track;
    let _ = a.update(Message::AddRollTrack);
    let roll = *a.studio.rolls.iter().last().unwrap();
    assert_ne!(canvas, roll);
    for t in [canvas, roll] {
        assert_eq!(a.inst_pos(t), Pos::Synth);
        assert!(!a.midi_of(t).out);
    }
}

#[test]
fn each_instrument_is_put_back_as_it_was_left_in_one_undo_step() {
    let mut a = app();
    let t = a.studio.synth;
    set(&mut a, "cutoff", 1234.0);
    set(&mut a, "osc_mix", 0.8);
    pick(&mut a, t, Pos::Mid);
    assert_eq!(param(&a, t, "cutoff"), Some(20_000.0), "tg-mid from its defaults");
    set(&mut a, "sound", 48.0);
    pick(&mut a, t, Pos::Piano);
    set(&mut a, "gate", 40.0);
    pick(&mut a, t, Pos::Synth);
    assert_eq!((param(&a, t, "cutoff"), param(&a, t, "osc_mix")), (Some(1234.0), Some(0.8)), "tg-synth as left");
    pick(&mut a, t, Pos::Mid);
    assert_eq!(param(&a, t, "sound"), Some(48.0), "tg-mid as left");
    pick(&mut a, t, Pos::Piano);
    assert_eq!(param(&a, t, "gate"), Some(40.0), "tg-piano as left");
    // Off and on keep it too.
    pick(&mut a, t, Pos::Off);
    pick(&mut a, t, Pos::Piano);
    assert_eq!(param(&a, t, "gate"), Some(40.0));
    // The dormant ones are with the track's settings, the playing one in the session only.
    let s = a.settings_of(t);
    assert!(s.dormant.contains_key(SYNTH) && s.dormant.contains_key(MID_ID) && !s.dormant.contains_key(PIANO_ID));
    // One switch, one step: undo goes back to tg-mid as it was, redo forward again.
    let _ = a.update(Message::Undo);
    assert_eq!(a.inst_pos(t), Pos::Off, "undo: off again");
    let _ = a.update(Message::Undo);
    assert_eq!(a.inst_pos(t), Pos::Piano, "undo: on again");
    let _ = a.update(Message::Undo);
    assert_eq!((instrument(&a, t).as_deref(), param(&a, t, "sound")), (Some(MID_ID), Some(48.0)));
    assert!(a.settings_of(t).dormant.contains_key(PIANO_ID), "the piano kept again");
    let _ = a.update(Message::Redo);
    assert_eq!((instrument(&a, t).as_deref(), param(&a, t, "gate")), (Some(PIANO_ID), Some(40.0)));
    let _ = a.update(Message::Undo);
    pick(&mut a, t, Pos::Synth);
    assert_eq!(param(&a, t, "cutoff"), Some(1234.0), "after an undo the others are still kept");
}

#[test]
fn a_plug_in_is_chosen_put_back_and_a_closed_chooser_changes_nothing() {
    let mut a = app();
    let t = a.studio.synth;
    // No plug-in yet: the chooser opens; the switch shows where it is going, nothing changes.
    pick(&mut a, t, Pos::Plugin);
    assert_eq!(a.view.popup, Some(Popup::PlugIn(t.0)));
    assert_eq!((instrument(&a, t).as_deref(), a.inst_pos(t)), (Some(SYNTH), Pos::Synth));
    assert!(!a.studio.engine.can_undo(), "no step");
    // Closed without a choice: back where it was.
    let _ = a.update(Message::Dismiss);
    assert_eq!((a.view.popup, a.inst_pos(t)), (None, Pos::Synth));
    // Chosen: it plays, and is the plug-in the position remembers.
    pick(&mut a, t, Pos::Plugin);
    plug(&mut a, t, SAMPLER);
    assert_eq!((instrument(&a, t).as_deref(), a.inst_pos(t), a.view.popup), (Some(SAMPLER), Pos::Plugin, None));
    assert_eq!(a.settings_of(t).plug_in.as_deref(), Some(SAMPLER));
    // Its own settings and state (a hosted plug-in's, as its instance gives them) kept away
    // and put back without the chooser.
    let key = a.studio.gesture("state");
    a.studio.merged(&key, "mix.insert_state", &serde_json::json!({"track": t.0, "slot": "instrument", "state": "AQID"})).unwrap();
    a.studio.end_gesture();
    pick(&mut a, t, Pos::Synth);
    assert_eq!(a.settings_of(t).dormant.get(SAMPLER).and_then(|i| i.state.clone()).as_deref(), Some("AQID"));
    pick(&mut a, t, Pos::Plugin);
    assert_eq!(a.view.popup, None, "the plug-in it had, without the chooser");
    let ins = a.studio.engine.session().track(t).and_then(|tr| tr.instrument.clone()).unwrap();
    assert_eq!((ins.plugin.as_str(), ins.state.as_deref()), (SAMPLER, Some("AQID")), "as it was left");
    // Another chosen from its line, then tg-synth: still as it was.
    let _ = a.update(Message::Toggle(Popup::PlugIn(t.0)));
    plug(&mut a, t, SAMPLER);
    pick(&mut a, t, Pos::Synth);
    assert_eq!(a.inst_pos(t), Pos::Synth);
    // An old project's hosted instrument (no remembered plug-in): the position plays it.
    let mut s = a.settings_of(t);
    s.plug_in = None;
    let mut all = a.projects.meta.tracks.clone();
    crate::model::settings::put(&mut all, t.0, s);
    a.projects.set_tracks(all);
    pick(&mut a, t, Pos::Plugin);
    assert_eq!(instrument(&a, t).as_deref(), Some(SAMPLER), "the one kept");
}

#[test]
fn the_plug_in_chooser_lists_no_switch_position_and_builds() {
    let mut a = app();
    let t = a.studio.synth;
    pick(&mut a, t, Pos::Plugin);
    assert!(super::is_plug_in(SAMPLER) && !super::is_plug_in(SYNTH) && !super::is_plug_in(MID_ID) && !super::is_plug_in(PIANO_ID));
    let _ = a.update(Message::Mix(crate::app::mixer::MixMsg::Tab(crate::model::mix::Channel::Inst(0))));
    for palette in [crate::ui::theme::Palette::DARK, crate::ui::theme::Palette::LIGHT] {
        crate::ui::theme::install(palette);
        drop(a.view());
        // Each position's line under the switch, the chooser closed.
        for p in [Pos::Off, Pos::Synth] {
            pick(&mut a, t, p);
            drop(a.view());
        }
        pick(&mut a, t, Pos::Plugin);
    }
    crate::ui::theme::install(crate::ui::theme::Palette::DARK);
}

#[test]
fn an_old_project_opens_on_the_same_sound_and_midi() {
    // A track's settings as the app wrote them before the switch: midi out only.
    let old = r#"{"midi":{"internal":false,"out":true,"port":"synth box","channel":3}}"#;
    let s: TrackSettings = serde_json::from_str(old).unwrap();
    assert!(s.dormant.is_empty() && s.plug_in.is_none());
    let m = s.midi.clone().unwrap();
    assert_eq!(Pos::of(Some(PIANO_ID), m.internal), Pos::Off, "midi out only: off");
    assert_eq!(
        serde_json::to_string(&s).unwrap(),
        r#"{"midi":{"internal":false,"out":true,"port":"synth box","channel":3}}"#,
        "written back the same"
    );
    // Internal and midi out: the instrument, and midi out on.
    let both: TrackSettings = serde_json::from_str(r#"{"midi":{"internal":true,"out":true,"port":"synth box","channel":1}}"#).unwrap();
    assert_eq!(Pos::of(Some(SYNTH), both.midi.unwrap().internal), Pos::Synth);
    // In the app: such a track is off, its instrument kept; it sends as before and is silent
    // as before; turned back on it sounds exactly as it did with its sound on.
    let log = Log::default();
    let mut a = app_with_midi(&log);
    let t = a.studio.synth;
    notes(&mut a);
    set(&mut a, "cutoff", 2000.0);
    let heard = bounce(&mut a);
    assert!(peak(&heard) > 0.01, "it plays");
    a.midi_msg(MidiMsg::Out(t.0));
    a.midi_msg(MidiMsg::Internal(t.0));
    assert_eq!(a.inst_pos(t), Pos::Off);
    assert_eq!(a.midi.out.flags(t), OutFlags { send: true, internal: false });
    assert!(peak(&bounce(&mut a)) < 1e-6, "silent in a bounce, as before");
    pick(&mut a, t, Pos::Synth);
    assert_eq!(a.midi.out.flags(t), OutFlags { send: true, internal: true });
    assert_eq!(bounce(&mut a), heard, "the same sound");
    assert_eq!(param(&a, t, "cutoff"), Some(2000.0));
}

#[test]
fn off_is_silent_its_notes_still_go_out() {
    let log = Log::default();
    let mut a = app_with_midi(&log);
    let t = a.studio.synth;
    notes(&mut a);
    a.midi_msg(MidiMsg::Out(t.0));
    pick(&mut a, t, Pos::Off);
    assert_eq!(a.midi.out.flags(t), OutFlags { send: true, internal: false });
    assert!(peak(&bounce(&mut a)) < 1e-6, "no sound of its own");
    // Played as the device plays it (a time for each block, see `soundcraft_mix::midi_out`):
    // its notes go out on its channel, nothing is heard.
    let session = a.studio.engine.session_arc();
    let rate = session.sample_rate.as_f64();
    let mut eng = soundcraft_mix::MixEngine::new(rate as f32, 480);
    eng.midi_out = Some(Arc::clone(&a.midi.out));
    let mut heard = Vec::new();
    let mut pos = 0;
    while pos < 30_000 {
        eng.out_ns = Some(pos as f64 * 1e9 / rate);
        let mut o = vec![vec![0.0f32; 480]; 2];
        eng.render(&session, pos, 480, &mut o);
        heard.extend_from_slice(&o[0]);
        pos += 480;
    }
    assert!(peak(&heard) < 1e-6, "silent live");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !log.0.lock().unwrap().iter().any(|(_, b)| b.first() == Some(&0x90)) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(log.0.lock().unwrap().iter().any(|(p, b)| p == "synth box" && b.first() == Some(&0x90)), "a note went out");
    // Its notes are still the editors' (and the chord field's) notes.
    assert_eq!(a.studio.notes().len(), 4);
}

#[test]
fn with_midi_out_on_it_plays_live_as_the_mixdown() {
    let log = Log::default();
    let mut a = app_with_midi(&log);
    let t = a.studio.synth;
    notes(&mut a);
    a.midi_msg(MidiMsg::Out(t.0));
    pick(&mut a, t, Pos::Piano);
    pick(&mut a, t, Pos::Synth);
    assert_eq!(a.midi.out.flags(t), OutFlags { send: true, internal: true });
    let frames = 30_000;
    let (s, _) = a.studio.loop_range();
    let mut r = soundcraft_mix::RangeRender::new(a.studio.engine.session(), None, Range::new(s, s + frames as i64), 1024);
    r.set_midi_out(Some(Arc::clone(&a.midi.out)));
    let mut mixdown = Vec::new();
    while let Some((c, n)) = r.next_block(a.studio.engine.session()) {
        mixdown.extend_from_slice(&c[0][..n]);
    }
    let (player, mut driver) = Player::driven(a.studio.engine.session_arc());
    player.set_midi_out(Arc::clone(&a.midi.out));
    player.set_swing(a.studio.swing_arc());
    let (s, e) = a.studio.loop_range();
    player.play(s, None, Some(Range::new(s, e)));
    let mut live = Vec::new();
    while live.len() < frames {
        live.extend(driver.render(512).chunks(2).map(|f| f[0]));
    }
    live.truncate(frames);
    mixdown.truncate(frames);
    assert!(peak(&mixdown) > 0.01, "it plays");
    let d = live.iter().zip(&mixdown).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    assert!(d < 1e-4, "live = mixdown (off by {d})");
}

#[test]
fn switched_while_playing_the_old_instruments_notes_end() {
    let mut a = app();
    let t = a.studio.synth;
    let q = a.studio.ticks_per_beat();
    // One long note over the whole bar.
    quiet_drums(&mut a);
    a.studio.action("note", |s, k| s.add_note(k, &NoteKey { pitch: 48, start: 0, length: 4 * q })).unwrap();
    let (player, mut driver) = Player::driven(a.studio.engine.session_arc());
    crate::app::scoped::Scoped::set_main(&mut a.player, player);
    let (s, e) = a.studio.loop_range();
    a.player.play(s, None, Some(Range::new(s, e)));
    let mut before = Vec::new();
    for _ in 0..20 {
        before.extend(driver.render(512).chunks(2).map(|f| f[0]));
    }
    assert!(peak(&before[5_000..]) > 0.01, "the note sounds");
    // To the sampler (no sample: silent), the note still held on the timeline.
    pick(&mut a, t, Pos::Plugin);
    plug(&mut a, t, SAMPLER);
    let mut after = Vec::new();
    for _ in 0..20 {
        after.extend(driver.render(512).chunks(2).map(|f| f[0]));
    }
    assert!(peak(&after[2_048..]) < 1e-6, "nothing of the old instrument goes on sounding");
    // Back to tg-synth: it plays the next note it is told, nothing hangs.
    pick(&mut a, t, Pos::Synth);
    let mut back = Vec::new();
    for _ in 0..20 {
        back.extend(driver.render(512).chunks(2).map(|f| f[0]));
    }
    assert!(back.iter().all(|x| x.is_finite()));
    a.player.stop();
}

#[test]
fn lanes_and_matrix_rows_on_a_dormant_instrument_are_kept() {
    let mut a = app();
    let t = a.studio.synth;
    let key = a.studio.gesture("lane");
    a.studio.write_point_of(&key, t, "osc_mix", 0, 0.25, None).unwrap();
    a.studio.end_gesture();
    let points = a.studio.lane_points(t, "osc_mix");
    assert!(!points.is_empty());
    let target = Target { track: t.0, what: What::Param { slot: Slot::Instrument, param: "osc_mix".into() } };
    a.edit_matrix("row", |m| {
        let slider = m.add_perf(PerfKind::Slider);
        m.add_row(Source::Control { control: crate::controls::Control::Panel { id: slider, axis: 0 } }, vec![target.clone()]).unwrap();
    });
    assert!(a.resolve_target(&target).is_ok());
    pick(&mut a, t, Pos::Piano);
    // Dormant: the row stays, its parameter shown as gone; the lane stays.
    assert_eq!(a.projects.meta.matrix.rows.len(), 1);
    assert!(a.resolve_target(&target).is_err(), "shown as gone while dormant");
    assert_eq!(a.studio.lane_points(t, "osc_mix"), points);
    pick(&mut a, t, Pos::Off);
    pick(&mut a, t, Pos::Synth);
    assert!(a.resolve_target(&target).is_ok(), "back: it acts again");
    assert_eq!(a.studio.lane_points(t, "osc_mix"), points);
    assert_eq!(a.projects.meta.matrix.rows[0].targets[0].target, target);
}

#[test]
fn the_dormant_instruments_are_saved_and_opened_with_the_project() {
    let dir = crate::tempdir::TempDir::new("tangents-inst-save");
    let store = crate::model::project::Store::new(dir.to_path_buf());
    let (studio, projects, _) = Projects::boot(Some(store));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a.projects.placeholder = false;
    let t = a.studio.synth;
    set(&mut a, "cutoff", 777.0);
    pick(&mut a, t, Pos::Mid);
    set(&mut a, "sound", 12.0);
    pick(&mut a, t, Pos::Plugin);
    plug(&mut a, t, SAMPLER);
    pick(&mut a, t, Pos::Off);
    let id = a.projects.meta.id.clone();
    a.projects.save(&mut a.studio).unwrap();
    let _ = a.update(Message::NewProject);
    assert_ne!(a.projects.meta.id, id);
    let _ = a.update(Message::Gallery(crate::app::gallery::GalleryMsg::Open(id.clone())));
    assert_eq!(a.projects.meta.id, id);
    let t = a.studio.synth;
    assert_eq!((a.inst_pos(t), instrument(&a, t).as_deref()), (Pos::Off, Some(SAMPLER)));
    pick(&mut a, t, Pos::Synth);
    assert_eq!(param(&a, t, "cutoff"), Some(777.0));
    pick(&mut a, t, Pos::Mid);
    assert_eq!(param(&a, t, "sound"), Some(12.0));
    pick(&mut a, t, Pos::Plugin);
    assert_eq!(instrument(&a, t).as_deref(), Some(SAMPLER));
    let _ = MidiSetting::default();
}

#[test]
fn the_seven_positions_share_two_lines_four_and_three() {
    // What a build without the unfinished instruments shows (see `unfinished`); one with them
    // has a line more.
    let shown = |p: &&(Pos, &str, &str)| p.0.builtin().is_none_or(|id| crate::unfinished::offered_in(false, id));
    let seven: Vec<&str> = POSITIONS.iter().filter(shown).map(|p| p.1).collect();
    assert_eq!(seven.len(), 7);
    let all: Vec<&str> = POSITIONS.iter().map(|p| p.1).collect();
    assert_eq!(rows_for(&all), vec![3, 3, 3]);
    assert_eq!(rows_for(&seven[..3]), vec![3], "three in one capsule");
    assert_eq!(rows_for(&seven), vec![4, 3], "seven: four and three, the tg instruments but the newest on the first line");
    assert_eq!(&seven[..5], ["tg-synth", "tg-mid", "tg-piano", "tg-noise", "tg-plate"]);
    let mut eight = seven.clone();
    eight.push("tg-strings");
    assert_eq!(rows_for(&eight).iter().sum::<usize>(), 8);
    assert!(rows_for(&eight).len() >= 2);
    // Whatever the count, every option is laid out, none more than once.
    for n in 1..=12 {
        let labels: Vec<&str> = std::iter::repeat_n("tg-instrument", n).collect();
        assert_eq!(rows_for(&labels).iter().sum::<usize>(), n, "{n}");
    }
}

#[test]
fn the_switch_with_a_sixth_position_builds() {
    let mut a = app();
    assert_eq!(super::look_step(&mut a, "inst-six"), Some(true));
    drop(a.view());
    assert_eq!(super::look_step(&mut a, "inst-six:off"), Some(true));
}

/// Stage 2's loose end: a dormant instrument's hotspot rows (and folds) are kept with it while
/// the switch plays another, and come back when it plays that one again; saved with the
/// project's tangents settings.
#[test]
fn a_dormant_instruments_hotspot_rows_survive_the_round_trip() {
    use crate::app::hotspots::{HotMsg, RowKind, row_key};
    let mut a = app();
    let t = a.studio.synth;
    let ch = a.channel_of_track(t).unwrap();
    let chan = a.chan_key(ch);
    let pads = row_key(&chan, &RowKind::SynthPads);
    let osc = row_key(&chan, &RowKind::Osc);
    let _ = a.update(Message::Hot(HotMsg::Flame(pads.clone())));
    let _ = a.update(Message::Hot(HotMsg::Fold(osc.clone())));
    assert!(a.is_hot(&pads) && a.projects.meta.rows_folded.contains(&osc));
    // To tg-mid: the synth's rows are gone from the hotspots, kept with it.
    pick(&mut a, t, Pos::Mid);
    assert_eq!(instrument(&a, t).as_deref(), Some(MID_ID));
    assert!(!a.is_hot(&pads) && !a.projects.meta.rows_folded.contains(&osc), "gone while it sleeps");
    let kept = a.settings_of(t).dormant_rows.get(SYNTH).cloned().expect("kept with the synth");
    assert_eq!((kept.hot, kept.folded), (vec![pads.clone()], vec![osc.clone()]));
    // tg-mid's own hotspot, then back to the synth: its rows come back, tg-mid's go to sleep.
    let mid = row_key(&chan, &RowKind::MidPads);
    let _ = a.update(Message::Hot(HotMsg::Flame(mid.clone())));
    pick(&mut a, t, Pos::Synth);
    assert!(a.is_hot(&pads) && a.projects.meta.rows_folded.contains(&osc), "back with it");
    assert!(!a.is_hot(&mid));
    assert!(a.settings_of(t).dormant_rows.get(MID_ID).is_some_and(|r| r.hot == vec![mid.clone()]));
    assert!(!a.settings_of(t).dormant_rows.contains_key(SYNTH));
    // And tg-mid's on the way back there.
    pick(&mut a, t, Pos::Mid);
    assert!(a.is_hot(&mid) && !a.is_hot(&pads));
    // Old settings with none read as before.
    let old: TrackSettings = serde_json::from_str("{}").unwrap();
    assert!(old.dormant_rows.is_empty());
}
