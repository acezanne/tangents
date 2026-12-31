use super::*;
use crate::app::chords::ChordMsg;
use crate::app::roll::tests_support::app;
use crate::model::chords::Kind;

const F0: i64 = 1_000_000;

/// An app in C major, 8 bars, auto-automate off (no chord take: the events lane alone), the
/// song shown playing from its start on a made-up clock.
pub(super) fn rig() -> Tangents {
    let mut a = app();
    a.look.prefs.auto_automate_off = true;
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    let r = a.studio.action("bars", |s, k| s.set_bars(k, 8));
    a.report(r);
    let mut field = a.projects.meta.chords.clone();
    field.lead = crate::model::chords::LeadIn::Off;
    field.timing = crate::model::chords::Timing::Now;
    a.projects.set_chords(field);
    a.events.fake_secs = Some(0.0);
    // Idle time shown: the lane's time is the capture's (hidden: see `span::tests`).
    a.events.prefs.idle = true;
    // The key set up above is kept too: let it go.
    a.events.mem.chords.ring.clear();
    at(&mut a, 0.0);
    a
}

/// The made-up clock at song beat `b` (counted straight on), a tick.
pub(super) fn at(a: &mut Tangents, b: f64) {
    let free = F0 + (b * a.samples_per_beat()).round() as i64;
    let len = a.loop_beats();
    let pos = a.studio.samples_at((b.rem_euclid(len) * soundcraft_time::TICKS_PER_QUARTER as f64).round() as i64);
    a.sections.fake = Some(free);
    a.roll_rec.test_position = Some(pos);
    a.sections_tick();
    a.events_tick();
}

pub(super) fn pick(a: &mut Tangents, degree: Option<usize>) {
    let _ = a.update(Message::Chords(ChordMsg::Pick(degree.map(|d| (d, Kind::Triad)))));
}

pub(super) fn lane(a: &mut Tangents, i: LaneInput) {
    let _ = a.update(Message::Events(EventsMsg::Lane(i)));
}

/// The playhead the lane draws (none: it draws none).
fn beam(a: &Tangents) -> Option<f64> {
    a.events_lane(Body::Trace, None, theme::accent()).head
}

#[test]
fn the_lane_shows_by_default_folded_at_the_auto_automate_lanes_height() {
    let a = app();
    assert!(!a.events.prefs.hidden && !a.events.prefs.open);
    assert!((a.events_h() - (LANE_H + PAD)).abs() < 1e-6);
    assert!((LANE_H - 0.6 * crate::ui::scope_lane::HEIGHT).abs() < 1e-6, "60 % of the old height");
    assert!(Cat::ALL.iter().all(|c| a.events.mem.is_on(*c) == (*c != Cat::Audio)), "every category but audio in on by default");
}

#[test]
fn chords_played_are_kept_shown_and_a_loop_of_them_makes_a_part_in_one_undo_step() {
    let mut a = rig();
    assert!(a.sections.take.is_none());
    at(&mut a, 1.0);
    pick(&mut a, Some(4));
    at(&mut a, 5.0);
    pick(&mut a, Some(3));
    at(&mut a, 9.0);
    pick(&mut a, Some(0));
    at(&mut a, 12.0);
    assert!(a.sections.take.is_none(), "auto-automate off: no chord take");
    let kept: Vec<Option<usize>> = a.events.mem.chords.ring.iter().map(|s| s.v.pick.as_ref().map(|p| p.degree)).collect();
    assert_eq!(kept, vec![Some(4), Some(3), Some(0)], "off, chosen over at once, never sounded");
    // The lane draws them, named.
    let names: Vec<&str> = a.events.body.chords.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["V", "IV", "I"], "{names:?}");
    assert!(beam(&a).is_none(), "playing: no playhead on the lane, the shapes just appear");
    // A loop of bars from the second bar to the third's end (capture beats from the window).
    let o = a.events.cap.origin;
    let (s, e) = (a.events.mem.chords.ring.iter().next().unwrap().at, a.events.mem.chords.ring.iter().nth(2).unwrap().at);
    lane(&mut a, LaneInput::Pick { a: s - o + 0.1, b: e - o - 0.1, bars: false });
    lane(&mut a, LaneInput::Release);
    let r = a.events.region.expect("a loop");
    assert!((r.from - s).abs() < 1e-6 && (r.to - e).abs() < 1e-6, "{r:?} {s} {e}");
    // The window holds while it is picked, the song playing on.
    let w = a.events.cap.origin;
    at(&mut a, 40.0);
    assert_eq!(a.events.cap.origin, w);
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::Events(EventsMsg::Apply));
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "one undo step");
    let part = a.projects.meta.sections.last().expect("a part");
    assert_eq!(part.name, "A");
    assert!((part.beats - (e - s)).abs() < 1e-6);
    let steps: Vec<(f64, Option<usize>)> =
        part.steps.iter().map(|s| ((s.at * 100.0).round() / 100.0, s.sound.pick.as_ref().map(|p| p.degree))).collect();
    assert_eq!(steps, vec![(0.0, Some(4)), (4.0, Some(3))]);
    assert!(a.events.region.is_none(), "applied: the loop let go");
    let _ = a.update(Message::Undo);
    assert!(a.projects.meta.sections.is_empty(), "undone");
    let _ = a.update(Message::Redo);
    assert_eq!(a.projects.meta.sections.len(), 1);
}

#[test]
fn stopped_chords_and_key_changes_lie_on_the_tempo_grid() {
    let mut a = rig();
    a.sections.fake = None;
    a.roll_rec.test_position = None;
    a.events.fake_secs = Some(100.0);
    pick(&mut a, Some(1));
    // 120 bpm: two beats a second.
    a.events.fake_secs = Some(102.0);
    let _ = a.update(Message::SetRoot(2));
    let ring: Vec<(f64, Option<usize>, u8)> =
        a.events.mem.chords.ring.iter().map(|s| (s.at, s.v.pick.as_ref().map(|p| p.degree), s.v.root)).collect();
    assert_eq!(ring.iter().map(|r| (r.1, r.2)).collect::<Vec<_>>(), vec![(Some(1), 0), (Some(1), 2)], "{ring:?}");
    assert!((ring[1].0 - ring[0].0 - 4.0).abs() < 1e-6, "{ring:?}");
    assert!(beam(&a).is_none(), "stopped: no beam");
    // Stopped, nothing new: what the lane shows is not made again.
    let shown = a.events.shown;
    a.events.fake_secs = Some(130.0);
    a.events_tick();
    assert_eq!(a.events.shown, shown);
}

#[test]
fn a_category_switched_off_keeps_nothing_and_the_choice_is_kept_in_the_prefs() {
    let mut a = rig();
    let _ = a.update(Message::Events(EventsMsg::Toggle(Cat::Chords.index())));
    assert!(!a.events.mem.is_on(Cat::Chords));
    pick(&mut a, Some(4));
    assert!(a.events.mem.chords.ring.is_empty());
    assert!(!a.events.prefs.is_on(Cat::Chords), "kept for the prefs");
    if let Some(store) = &a.projects.store {
        assert!(!store.prefs().events.unwrap_or_default().is_on(Cat::Chords), "and written");
    }
    let _ = a.update(Message::Events(EventsMsg::Open));
    assert!(a.events.prefs.open);
    assert!(a.events_h() > 4.0 * SUB_H);
    a.events_show(false);
    assert_eq!(a.events_h(), 0.0);
    a.events_show(true);
}

#[test]
fn with_auto_automate_on_a_chord_take_records_in_the_lanes_place() {
    let mut a = rig();
    a.auto.available = true;
    a.look.prefs.auto_automate_off = false;
    at(&mut a, 1.0);
    pick(&mut a, Some(4));
    assert!(a.sections.take.is_some(), "the chord take, as before");
    assert!(a.events_slot_h() >= a.events_h());
    assert!(!a.events.mem.chords.ring.is_empty(), "and the events lane keeps it too");
}

/// The cost of capture while nothing happens, measured (run with `--nocapture` for the
/// numbers): stopped, with every category on and with every one off, the upkeep ticks make
/// nothing new to show and ask for no frames.
#[test]
fn idle_capture_makes_nothing_new_to_show_and_asks_for_no_frames() {
    const TICKS: u32 = 1200;
    let mut reasons = Vec::new();
    for on in [true, false] {
        let mut a = app();
        for c in Cat::ALL {
            a.events.mem.set_on(c, on);
        }
        a.events_refresh();
        let mut refreshed = 0;
        let t0 = Instant::now();
        for i in 0..TICKS {
            // A minute of the slow idle tick's worth, on a made-up wall clock.
            a.events.fake_secs = Some(f64::from(i) * 0.05);
            let before = a.events.shown;
            a.events_tick();
            refreshed += u32::from(a.events.shown != before);
        }
        let per = t0.elapsed() / TICKS;
        eprintln!(
            "events capture {}: {refreshed} refreshes in {TICKS} idle ticks, {per:?} a tick; a chord entry {} bytes, cap {} ({} kB)",
            if on { "on" } else { "off" },
            std::mem::size_of::<crate::model::events::Stamped<Sounding>>(),
            ev::CHORDS_CAP,
            std::mem::size_of::<crate::model::events::Stamped<Sounding>>() * ev::CHORDS_CAP / 1024
        );
        assert_eq!(refreshed, 0, "nothing new: nothing made again");
        assert!(beam(&a).is_none());
        reasons.push((a.frame_reasons(), a.busy_reasons()));
    }
    assert_eq!(reasons[0], reasons[1], "capture on asks for nothing capture off does not");
    assert!(reasons[0].0.is_empty(), "{:?}", reasons[0]);
}

// ---- notes in (stage 2) ---------------------------------------------------------------------

/// A device's port (not the app's own).
const DEV: u8 = 5;

/// The device plays `bytes`, kept at song beat `b` (the tick drains it).
pub(super) fn midi(a: &mut Tangents, b: f64, bytes: &[u8]) {
    a.events.log.hear(DEV, bytes);
    at(a, b);
}

/// Notes on a playing song: 60 at beat 4 for a beat, 64 at 6 for a beat and a half, 67 at 8.
fn play_three(a: &mut Tangents) {
    midi(a, 4.0, &[0x90, 60, 100]);
    midi(a, 5.0, &[0x80, 60, 0]);
    midi(a, 6.0, &[0x91, 64, 90]);
    midi(a, 7.5, &[0x91, 64, 0]);
    midi(a, 8.0, &[0x90, 67, 80]);
    midi(a, 9.0, &[0x80, 67, 0]);
    at(a, 10.0);
}

/// A loop of beats `s` … `e` (capture beats) picked on the lane.
pub(super) fn pick_loop(a: &mut Tangents, s: f64, e: f64) {
    let o = a.events.cap.origin;
    lane(a, LaneInput::Pick { a: s - o + 0.1, b: e - o - 0.1, bars: false });
    lane(a, LaneInput::Release);
    let r = a.events.region.expect("a loop");
    assert!((r.from - s).abs() < 1e-6 && (r.to - e).abs() < 1e-6, "{r:?}");
}

fn hand(a: &Tangents, t: soundcraft_engine::model::TrackId) -> Vec<(i64, i64, u8, u8)> {
    let clip = a.studio.roll_tracks().into_iter().find(|i| i.track == t).expect("the track").clip;
    let mut n: Vec<(i64, i64, u8, u8)> = a.studio.hand_notes_of(clip).into_iter().map(|(k, v)| (k.start, k.length, k.pitch, v)).collect();
    n.sort_unstable();
    n
}

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

#[test]
fn notes_played_in_are_kept_shown_and_a_loop_of_them_makes_a_new_track_in_one_undo_step() {
    let mut a = rig();
    play_three(&mut a);
    let kept: Vec<(f64, Option<f64>, u8, u8)> = a.events.mem.notes.ring.iter().map(|s| (s.at, s.v.len, s.v.pitch, s.v.vel)).collect();
    assert_eq!(kept.len(), 3, "{kept:?}");
    assert!((kept[0].0 - 4.0).abs() < 1e-3 && (kept[0].1.unwrap() - 1.0).abs() < 1e-3, "{kept:?}");
    assert!((kept[1].1.unwrap() - 1.5).abs() < 1e-3 && kept[1].3 == 90, "{kept:?}");
    assert_eq!(a.events.body.notes.len(), 3, "shown");
    assert!(a.studio.roll_tracks().is_empty());
    pick_loop(&mut a, 4.0, 8.0);
    let words: Vec<String> = a.events_menu_items().into_iter().map(|i| i.label).collect();
    assert_eq!(words, vec!["notes → new track".to_string()], "no chords, no piano roll instrument yet");
    assert!(a.events_hint().ends_with("✓ notes → new track"), "{}", a.events_hint());
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::Events(EventsMsg::Apply));
    assert!(!a.events.menu, "one way to apply it: no menu");
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "applied at once, one undo step");
    assert!(a.events.region.is_none() && !a.events.menu, "applied: the loop let go");
    let t = a.studio.roll_tracks().first().expect("a new piano roll instrument").track;
    let want = vec![(0, Q, 60, 100), (2 * Q, 3 * Q / 2, 64, 90)];
    assert_eq!(hand(&a, t), want, "exactly the loop's notes");
    let part = a.settings_of(t).part.expect("a part the loop's length");
    assert_eq!((part.len, part.anchor), (4 * Q, 0));
    let _ = a.update(Message::Undo);
    assert!(a.studio.roll_tracks().is_empty(), "undone");
    let _ = a.update(Message::Redo);
    let t = a.studio.roll_tracks().first().expect("back").track;
    assert_eq!(hand(&a, t), want);
}

#[test]
fn a_loop_of_notes_replaces_a_piano_roll_instruments_notes_and_chords_still_make_a_part() {
    let mut a = rig();
    let _ = a.update(Message::AddRollTrack);
    let t = a.studio.roll_tracks()[0].track;
    let clip = a.studio.roll_tracks()[0].clip;
    let old = crate::model::notes::NoteKey { pitch: 40, start: Q, length: Q };
    let r = a.studio.action("hand", |s, k| s.add_hand_notes(k, clip, &[(old, 70)]));
    a.report(r);
    assert_eq!(hand(&a, t).len(), 1);
    at(&mut a, 3.0);
    pick(&mut a, Some(4));
    play_three(&mut a);
    pick_loop(&mut a, 4.0, 8.0);
    let _ = a.update(Message::Events(EventsMsg::Apply));
    let words: Vec<String> = a.events_menu_items().into_iter().map(|i| i.label).collect();
    assert_eq!(words, vec!["chords → part A".to_string(), "notes → new track".into(), "notes → replace in keys".into()], "{words:?}");
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::Events(EventsMsg::NotesReplace(t.0)));
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "one undo step");
    assert_eq!(hand(&a, t), vec![(0, Q, 60, 100), (2 * Q, 3 * Q / 2, 64, 90)], "the old note gone");
    assert_eq!(a.settings_of(t).part.map(|p| p.len), Some(4 * Q));
    let _ = a.update(Message::Undo);
    assert_eq!(hand(&a, t), vec![(Q, Q, 40, 70)], "undone");
    // The same loop again: its chords make a part.
    pick_loop(&mut a, 4.0, 8.0);
    let _ = a.update(Message::Events(EventsMsg::Apply));
    let _ = a.update(Message::Events(EventsMsg::ApplyChords));
    assert_eq!(a.projects.meta.sections.len(), 1, "{:?}", a.status);
}

/// Knocks on a floating contraption are kept as notes, looped in the lane, and applied on their own:
/// the notes of a new, silent piano roll instrument strike the very contraption that was knocked,
/// where the mouse struck it.
#[test]
fn knocks_are_kept_and_a_loop_of_them_strikes_the_contraption_knocked() {
    use crate::app::contraption::ConMsg;
    use crate::app::mixer::MixMsg;
    use crate::ui::contraption3d::Hand;
    use soundcraft_dsp::plugins::contraption::{EXCITER_NOTE, note_at};
    use soundcraft_dsp::plugins::plate::PLATE_ID;
    let mut a = rig();
    let _ = a.update(Message::Mix(MixMsg::AddFx(PLATE_ID.into())));
    let (ch, slot) = a.con_seat().map(|s| (s.ch, s.slot.unwrap())).expect("shown");
    let r = a.studio.action("t", |s, k| s.set_fx_param(k, ch, slot, "thickness", 2.5));
    a.report(r);
    let hands = [Hand::Knock { body: 0, at: [0.1, 0.8], strength: 1.0 }, Hand::Trigger { exciter: 0, strength: 0.5 }];
    let knock = |a: &mut Tangents| {
        for (b, h) in [4.0, 6.0].into_iter().zip(hands) {
            at(a, b);
            let _ = a.update(Message::Contraption(ConMsg::Hand(h)));
        }
        at(a, 10.0);
    };
    knock(&mut a);
    assert_eq!(a.events.body.notes.len(), 2, "shown");
    pick_loop(&mut a, 4.0, 8.0);
    let words = |a: &Tangents| a.events_menu_items().into_iter().map(|i| i.label).collect::<Vec<_>>();
    assert_eq!(words(&a), ["knocks → new track"], "and no notes among them");
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::Events(EventsMsg::Apply));
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "one undo step");
    let t = a.studio.roll_tracks().first().expect("a new piano roll instrument").track;
    let struck = |a: &Tangents| hand(a, t).into_iter().map(|n| (n.0, n.2, n.3)).collect::<Vec<_>>();
    let want = vec![(0, note_at([0.1, 0.8]), 127), (2 * Q, EXCITER_NOTE, 64)];
    assert_eq!(struck(&a), want);
    let (bottom, top) = crate::app::roll_tracks::shown(a.roll_view_of(t), a.lane_height(t));
    assert!(want.iter().all(|n| (bottom..=top).contains(&i32::from(n.1))), "its lane opens on them: {bottom}..={top}");
    let device = (a.studio.channel_track(ch).unwrap(), Some(slot));
    assert_eq!((a.studio.knock_tracks(device), a.studio.knocked_by(t)), (vec![t], vec![device]), "the one knocked, no copy of it");
    assert_eq!(a.inst_pos(t), crate::app::inst_switch::Pos::Off, "silent itself");
    assert_eq!(a.chord_role_of(t), crate::model::chords::Role::Ignore, "the chords do not move its places");
    // Again: they may take its notes' place.
    let _ = a.update(Message::Events(EventsMsg::Clear));
    pick_loop(&mut a, 4.0, 8.0);
    assert!(words(&a).iter().any(|w| w.starts_with("knocks → replace in ")), "{:?}", words(&a));
    let _ = a.update(Message::Events(EventsMsg::KnocksReplace(t.0)));
    assert_eq!(struck(&a), want);
    // Or be another loop on the same plate; a copy of a track of knocks is one too, a fifth is refused.
    for n in 2..=5 {
        let _ = a.update(Message::Events(EventsMsg::Clear));
        pick_loop(&mut a, 4.0, 8.0);
        let _ = a.update(Message::Events(EventsMsg::KnocksNew));
        assert_eq!(a.studio.knock_tracks(device).len(), n.min(4), "{:?}", a.status);
        if n == 2 {
            let _ = a.update(Message::Mix(MixMsg::DuplicateTrack(crate::model::mix::Channel::Roll(t.0))));
            assert_eq!(a.studio.knock_tracks(device).len(), 3);
            let _ = a.update(Message::Undo);
        }
    }
    assert_eq!(a.studio.roll_tracks().len(), 4, "nothing is left of the refused one");
    let first = |a: &Tangents| a.studio.roll_tracks().iter().position(|i| i.track == t).expect("the first loop's track");
    // They are told from played notes, and so are their copies: struck "manually" they still sound.
    let marks = |a: &Tangents| {
        let clip = a.studio.roll_tracks()[first(a)].clip;
        let Some((_, c)) = a.studio.engine.session().find_clip(clip) else { panic!("its clip") };
        let soundcraft_engine::model::ClipContent::Midi { sequence } = &c.content else { panic!("notes") };
        sequence.notes.iter().map(|n| soundcraft_mix::variation_of(n.release_velocity)).collect::<Vec<_>>()
    };
    let knock_var = soundcraft_dsp::plugins::contraption::KNOCK;
    assert_eq!(marks(&a), [knock_var; 2]);
    let copy = |start, pitch, vel| (crate::model::notes::NoteKey { pitch, start, length: 120 }, vel);
    let clip = a.studio.roll_tracks()[first(&a)].clip;
    a.studio.synth_clip = clip;
    let r = a.studio.action("t", |s, k| s.add_notes_with(k, &[copy(Q, EXCITER_NOTE, 64), copy(3 * Q, 60, 64)]));
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(marks(&a), [knock_var, knock_var, knock_var, 0], "a copied knock, and a note");
    // The category off: nothing is kept.
    let _ = a.update(Message::Events(EventsMsg::Toggle(Cat::Notes.index())));
    knock(&mut a);
    let _ = a.update(Message::Events(EventsMsg::Toggle(Cat::Notes.index())));
    assert!(a.events.mem.notes.ring.is_empty());
}

#[test]
fn notes_played_while_stopped_lie_on_the_tempo_grid_and_the_pedal_holds_them() {
    let mut a = rig();
    a.sections.fake = None;
    a.roll_rec.test_position = None;
    let play = |a: &mut Tangents, secs: f64, bytes: &[u8]| {
        a.events.fake_secs = Some(secs);
        a.events.log.hear(DEV, bytes);
        a.events_tick();
    };
    // 120 bpm: two beats a second.
    play(&mut a, 100.0, &[0x90, 60, 100]);
    play(&mut a, 100.5, &[0xB0, 64, 127]);
    play(&mut a, 101.0, &[0x80, 60, 0]);
    play(&mut a, 102.0, &[0x90, 62, 100]);
    play(&mut a, 102.5, &[0x80, 62, 0]);
    play(&mut a, 103.0, &[0xB0, 64, 0]);
    let kept: Vec<(f64, f64)> = a.events.mem.notes.ring.iter().map(|s| (s.at, s.v.len.unwrap_or(-1.0))).collect();
    assert_eq!(kept.len(), 2);
    assert!((kept[1].0 - kept[0].0 - 4.0).abs() < 1e-2, "{kept:?}");
    assert!((kept[0].1 - 6.0).abs() < 1e-2 && (kept[1].1 - 2.0).abs() < 1e-2, "held by the pedal: {kept:?}");
    assert!(beam(&a).is_none(), "stopped: no beam");
    // Stopped, nothing new: nothing made again.
    let shown = a.events.shown;
    a.events.fake_secs = Some(130.0);
    a.events_tick();
    assert_eq!(a.events.shown, shown);
}

#[test]
fn notes_switched_off_are_not_tapped_and_what_was_kept_is_forgotten() {
    let mut a = rig();
    play_three(&mut a);
    assert!(!a.events.mem.notes.ring.is_empty());
    let _ = a.update(Message::Events(EventsMsg::Toggle(Cat::Notes.index())));
    assert!(a.events.mem.notes.ring.is_empty(), "forgotten");
    assert!(a.events.body.notes.is_empty());
    a.events.log.hear(DEV, &[0x90, 60, 100]);
    let mut waiting = Vec::new();
    a.events.log.drain(&mut waiting);
    assert!(waiting.is_empty(), "not even tapped");
    let _ = a.update(Message::Events(EventsMsg::Toggle(Cat::Notes.index())));
    midi(&mut a, 12.0, &[0x90, 60, 100]);
    assert_eq!(a.events.mem.notes.ring.len(), 1, "on again: kept");
}

#[test]
fn a_track_made_from_notes_in_survives_a_save_and_a_reopen() {
    use crate::app::Projects;
    let dir = crate::tempdir::TempDir::new("tangents-events-notes");
    let store = crate::model::project::Store::new(dir.to_path_buf());
    let (studio, projects, _) = Projects::boot(Some(store.clone()));
    let mut a = Tangents::with(studio, projects);
    a.look.prefs.auto_automate_off = true;
    let r = a.studio.action("bars", |s, k| s.set_bars(k, 8));
    a.report(r);
    a.events.fake_secs = Some(0.0);
    at(&mut a, 0.0);
    play_three(&mut a);
    pick_loop(&mut a, 4.0, 8.0);
    let _ = a.update(Message::Events(EventsMsg::Apply));
    let t = a.studio.roll_tracks().first().expect("made").track;
    let notes = hand(&a, t);
    assert_eq!(notes.len(), 2);
    let r = a.projects.save(&mut a.studio);
    assert!(r.is_ok(), "{r:?}");
    let (studio, projects, _) = Projects::boot(Some(store));
    let b = Tangents::with(studio, projects);
    assert_eq!(b.studio.roll_tracks().iter().map(|i| i.track).collect::<Vec<_>>(), vec![t]);
    assert_eq!(hand(&b, t), notes);
    assert_eq!(b.settings_of(t).part.map(|p| p.len), Some(4 * Q));
}

// ---- curves (stage 3) -------------------------------------------------------------------------

use crate::model::matrix::{Slot, Source, Target, What};
use crate::ui::knob::KnobInput;

fn level_target(a: &Tangents) -> Target {
    Target { track: a.studio.synth.0, what: What::Param { slot: Slot::Instrument, param: "level".into() } }
}

fn knob(a: &mut Tangents, input: KnobInput) {
    let m = crate::app::bind::inst_knob(a, "level", input);
    let _ = a.update(m);
}

/// The rows with a cycle (auto-automate's and the events lane's takes): (beats, targets).
pub(super) fn takes(a: &Tangents) -> Vec<(f64, Vec<Target>)> {
    a.projects.meta.matrix.rows.iter().filter_map(|r| r.cycle.map(|c| (c.beats, r.targets.iter().map(|l| l.target.clone()).collect()))).collect()
}

#[test]
fn a_bound_slider_moved_while_playing_is_kept_and_a_loop_of_it_becomes_its_automation() {
    let mut a = rig();
    let t = level_target(&a);
    at(&mut a, 4.0);
    knob(&mut a, KnobInput::Begin);
    knob(&mut a, KnobInput::Drag { dy: 2000.0, fine: false });
    at(&mut a, 5.0);
    knob(&mut a, KnobInput::Drag { dy: -4000.0, fine: false });
    knob(&mut a, KnobInput::End);
    at(&mut a, 10.0);
    let c = a.events.mem.controls.curves.first().expect("kept");
    assert_eq!(c.key, vec![t.clone()]);
    assert!(c.value_at(4.5).unwrap() < 0.01 && c.value_at(5.5).unwrap() > 0.99, "{:?}", c.ring.iter().map(|s| (s.at, s.v.v)).collect::<Vec<_>>());
    assert!(a.events.body.curves.iter().any(|l| l.0 == Cat::Controls.index() && !l.1), "shown");
    pick_loop(&mut a, 4.0, 8.0);
    let words: Vec<String> = a.events_menu_items().into_iter().map(|i| i.label).collect();
    assert_eq!(words, vec!["controls → automation · 1".to_string()]);
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::Events(EventsMsg::Apply));
    assert!(!a.events.menu, "one way to apply it: no menu");
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "applied at once, one undo step");
    assert_eq!(takes(&a), vec![(4.0, vec![t])]);
    let _ = a.update(Message::Undo);
    assert!(takes(&a).is_empty(), "undone");
}

/// A bound chord control's input, as the chord panel sends it.
fn chord_control(a: &mut Tangents, p: crate::model::chord_params::ChordParam, input: crate::app::bind::BoundInput, apply: ChordMsg) {
    let axes = vec![vec![crate::app::chord_auto::target(p)]];
    let _ = a.update(Message::Bound(Box::new(crate::app::bind::BoundEvent { axes, input, host: None, apply: Some(Box::new(Message::Chords(apply))) })));
}

/// The depth swept down and the rule stepped, over song beats 4 to 8.
pub(super) fn move_chord_settings(a: &mut Tangents) {
    use crate::app::bind::BoundInput;
    use crate::model::chord_params::ChordParam;
    use crate::model::chords::Rule;
    let depth = |a: &mut Tangents, i: KnobInput| chord_control(a, ChordParam::Depth, BoundInput::Knob(i), ChordMsg::Depth(i));
    at(a, 4.0);
    depth(a, KnobInput::Begin);
    depth(a, KnobInput::Drag { dy: 40.0, fine: false });
    at(a, 5.0);
    depth(a, KnobInput::Drag { dy: 40.0, fine: false });
    depth(a, KnobInput::End);
    at(a, 6.0);
    chord_control(a, ChordParam::Rule, BoundInput::Pick(1), ChordMsg::Rule(Rule::Shift));
    at(a, 8.0);
    at(a, 10.0);
}

#[test]
fn chord_settings_moved_are_kept_beside_the_chords_and_a_loop_of_them_steps_and_curves() {
    use crate::model::chord_params::ChordParam;
    let mut a = rig();
    move_chord_settings(&mut a);
    let on = crate::app::chord_auto::target;
    let keys: Vec<Target> = a.events.mem.controls.curves.iter().map(|c| c.key[0].clone()).collect();
    assert_eq!(keys, [on(ChordParam::Depth), on(ChordParam::Rule)]);
    assert!(a.events.body.curves.iter().filter(|l| l.0 == Cat::Controls.index()).count() >= 2, "both drawn");
    pick_loop(&mut a, 4.0, 8.0);
    assert!(!a.matrix.preview.is_empty(), "heard");
    let _ = a.update(Message::Events(EventsMsg::Apply));
    assert_eq!(takes(&a), vec![(4.0, vec![on(ChordParam::Depth)]), (4.0, vec![on(ChordParam::Rule)])]);
    // Played back: the rule steps halfway, the depth has gone down by then.
    let rule = |a: &mut Tangents, b: f64| {
        at(a, b);
        a.over_at(a.set_now(), true).get(ChordParam::Rule)
    };
    assert_eq!((rule(&mut a, 13.0), rule(&mut a, 15.0)), (Some(0.0), Some(1.0)));
}

#[test]
fn while_a_part_plays_a_loops_curves_go_to_it_to_a_new_one_or_everywhere() {
    use crate::app::sections::SectionMsg;
    use crate::model::sections::{Section, Step};
    let start = || {
        let mut a = rig();
        let sound = a.hand_sounding();
        let one = |id: u64, name: &str| Section { id, name: name.into(), beats: 8.0, steps: vec![Step { at: 0.0, sound: sound.clone() }] };
        a.projects.set_sections(vec![one(1, "A"), one(2, "B")]);
        a.edit_matrix("mark", |m| m.last_id += 1);
        let _ = a.update(Message::Section(SectionMsg::Play(2)));
        move_chord_settings(&mut a);
        pick_loop(&mut a, 4.0, 8.0);
        a
    };
    let a = start();
    let words: Vec<String> = a.events_menu_items().into_iter().map(|i| i.label).collect();
    assert_eq!(words, ["to part B · 2 curves", "new part C · chords and 2 curves", "global · 2 curves"]);
    for (to, parts, sections) in [(ApplyTo::Part, vec![2], 2), (ApplyTo::New, vec![3], 3), (ApplyTo::Global, vec![], 2)] {
        let mut a = start();
        let undo = a.studio.engine.undo_history().len();
        let _ = a.update(Message::Events(EventsMsg::Scoped(to)));
        assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "{to:?}: one undo step");
        let rows = &a.projects.meta.matrix.rows;
        assert!(rows.len() == 2 && rows.iter().all(|r| r.parts == parts && r.cycle.is_some_and(|c| c.beats == 4.0)), "{to:?}: {rows:?}");
        if to == ApplyTo::New {
            assert!(rows.iter().all(|r| r.cycle.is_some_and(|c| c.at == 0.0)), "from the new part's start");
        }
        assert_eq!(a.projects.meta.sections.len(), sections);
        let _ = a.update(Message::Undo);
        assert_eq!((a.projects.meta.matrix.rows.len(), a.projects.meta.sections.len()), (0, 2), "{to:?}: undone");
    }
}

#[test]
fn in_a_structure_a_loops_curves_go_to_the_part_whose_turn_it_was() {
    use crate::app::sections::SectionMsg;
    use crate::model::sections::{Section, Step};
    use crate::model::structures::{Item, PartRef, Structure};
    let mut a = rig();
    let sound = a.hand_sounding();
    let one = |id: u64, name: &str| Section { id, name: name.into(), beats: 8.0, steps: vec![Step { at: 0.0, sound: sound.clone() }] };
    a.projects.set_sections(vec![one(1, "A"), one(2, "B")]);
    let items = [1, 2].map(|id| Item { part: PartRef::Part(id), times: 1 }).to_vec();
    a.projects.set_structures(vec![Structure { id: 1, name: "structure 1".into(), items }]);
    let _ = a.update(Message::Section(SectionMsg::PlayStructure(1)));
    move_chord_settings(&mut a);
    pick_loop(&mut a, 4.0, 8.0);
    assert_eq!(a.set_now().part.map(|p| p.0), Some(2), "B by now");
    assert!(a.events_menu_items().iter().any(|i| i.label == "to part A · 2 curves"));
    let _ = a.update(Message::Events(EventsMsg::Scoped(ApplyTo::Part)));
    let rows = &a.projects.meta.matrix.rows;
    assert!(rows.len() == 2 && rows.iter().all(|r| r.parts == [1]), "{rows:?}");
}

#[test]
fn a_bound_slider_moved_while_stopped_lies_on_the_tempo_grid() {
    let mut a = rig();
    a.sections.fake = None;
    a.roll_rec.test_position = None;
    a.events.fake_secs = Some(100.0);
    knob(&mut a, KnobInput::Begin);
    knob(&mut a, KnobInput::Drag { dy: 2000.0, fine: false });
    // 120 bpm: two beats a second.
    a.events.fake_secs = Some(101.0);
    knob(&mut a, KnobInput::Drag { dy: -4000.0, fine: false });
    knob(&mut a, KnobInput::End);
    let c = a.events.mem.controls.curves.first().expect("kept");
    let pts: Vec<(f64, f32)> = c.ring.iter().map(|s| (s.at, s.v.v)).collect();
    let low = pts.iter().find(|p| p.1 < 0.01).expect("the bottom").0;
    let high = pts.iter().find(|p| p.1 > 0.99).expect("the top").0;
    assert!((high - low - 2.0).abs() < 1e-6, "{pts:?}");
    let shown = a.events.shown;
    a.events.fake_secs = Some(130.0);
    a.events_tick();
    assert_eq!(a.events.shown, shown, "stopped, nothing new: nothing made again");
}

#[test]
fn controller_data_a_row_reads_is_applied_to_its_targets_and_unmapped_data_is_only_shown() {
    let mut a = rig();
    let t = level_target(&a);
    let port = a.audition.feed().ports().assign("knobs");
    let control = crate::controls::Control::Midi { port: Some("knobs".into()), channel: None, what: crate::controls::MidiWhat::Cc { n: 74 } };
    a.edit_matrix("map", |m| {
        m.add_row(Source::Control { control }, vec![t.clone()]);
    });
    let cc = |a: &mut Tangents, b: f64, n: u8, v: u8| {
        a.events.log.hear(port, &[0xB0, n, v]);
        at(a, b);
    };
    for (i, v) in [0u8, 40, 90, 127, 60].into_iter().enumerate() {
        cc(&mut a, 4.0 + i as f64 * 0.5, 74, v);
        cc(&mut a, 4.1 + i as f64 * 0.5, 75, 127 - v);
    }
    at(&mut a, 9.0);
    assert_eq!(a.events.mem.controllers.curves.len(), 2);
    let quiet: Vec<bool> = a.events.body.curves.iter().filter(|l| l.0 == Cat::Controllers.index()).map(|l| l.1).collect();
    assert_eq!(quiet, vec![false, true], "both shown, the unmapped one quietly");
    pick_loop(&mut a, 4.0, 8.0);
    let words: Vec<String> = a.events_menu_items().into_iter().map(|i| i.label).collect();
    assert_eq!(words, vec!["controllers → automation · 1 (1 not mapped, left out)".to_string()]);
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::Events(EventsMsg::Apply));
    assert!(!a.events.menu, "one way to apply it: no menu");
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1);
    assert_eq!(takes(&a), vec![(4.0, vec![t])], "only the mapped one");
    let _ = a.update(Message::Undo);
    assert!(takes(&a).is_empty());
}

// ---- scrolling back (stage 5a) ------------------------------------------------------------------

#[test]
fn the_wheel_scrolls_back_through_the_memory_holds_still_and_now_follows_again() {
    let mut a = rig();
    play_three(&mut a);
    for b in 3..50 {
        at(&mut a, f64::from(b) * 4.0);
    }
    midi(&mut a, 200.0, &[0x90, 72, 100]);
    midi(&mut a, 201.0, &[0x80, 72, 0]);
    at(&mut a, 202.0);
    let live = a.events.cap.origin;
    assert!(live > 100.0, "following: the window ends at now ({live})");
    // Back 100 beats: the window there, the hint "now ›".
    lane(&mut a, LaneInput::Scroll(-100.0));
    assert!(a.events.back.is_some());
    let o = a.events.cap.origin;
    assert!((o - (live - 100.0)).abs() <= 4.0 + 1e-6, "{o} vs {live}");
    assert_eq!(a.events_hint(), crate::ui::scope_lane::NOW);
    // New things come in: the window holds still.
    midi(&mut a, 210.0, &[0x90, 74, 100]);
    assert_eq!(a.events.cap.origin, o, "scrolled back: it does not follow");
    // Far back: no further than the oldest thing kept (at the left edge).
    lane(&mut a, LaneInput::Scroll(-10_000.0));
    assert!((a.events.cap.origin - 4.0).abs() < 1e-6, "{}", a.events.cap.origin);
    // A loop picked in the scrolled window: the notes there.
    pick_loop(&mut a, 4.0, 8.0);
    assert_eq!(a.events_loop_notes(a.events.region.unwrap(), false).len(), 2);
    lane(&mut a, LaneInput::Scroll(5.0));
    assert!((a.events.cap.origin - 4.0).abs() < 1e-6, "a loop picked holds the window");
    let _ = a.update(Message::Events(EventsMsg::Clear));
    // "now ›": following again; forward past now does the same.
    lane(&mut a, LaneInput::Now);
    assert!(a.events.back.is_none() && a.events.cap.origin > live);
    lane(&mut a, LaneInput::Scroll(-40.0));
    lane(&mut a, LaneInput::Scroll(1_000.0));
    assert!(a.events.back.is_none(), "forward to now: following");
}

/// The wheel over the drawn lane (the look-only instance) scrolls it back.
#[test]
fn the_wheel_over_the_drawn_lane_scrolls_it_back() {
    let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else {
        eprintln!("no look-only instance here");
        return;
    };
    l.step("size=1440x900").unwrap();
    l.step("msg=events").unwrap();
    // (With idle time left out all of it fits.)
    let _ = l.app.update(Message::Events(EventsMsg::Idle));
    let mut hit = Vec::new();
    for y in (100..=200).step_by(10) {
        l.step(&format!("wheel=900,{y},3")).unwrap();
        if l.app.events.back.is_some() {
            hit.push(y);
            let _ = l.app.update(Message::Events(EventsMsg::Lane(LaneInput::Now)));
        }
    }
    eprintln!("wheel hits at y {hit:?}");
    assert!(!hit.is_empty(), "the wheel never reached the lane");
}

// ---- drawn, heard (the owner's notes) ------------------------------------------------------------

/// The level knob moved while playing: down at beat 4, up at 5.
fn swing_level(a: &mut Tangents) {
    at(a, 4.0);
    knob(a, KnobInput::Begin);
    knob(a, KnobInput::Drag { dy: 2000.0, fine: false });
    at(a, 5.0);
    knob(a, KnobInput::Drag { dy: -4000.0, fine: false });
    knob(a, KnobInput::End);
}

#[test]
fn a_control_draws_only_where_it_moved_and_nothing_once_its_movement_is_out_of_the_window() {
    let mut a = rig();
    swing_level(&mut a);
    at(&mut a, 10.0);
    let o = a.events.cap.origin;
    let lines: Vec<&Vec<(f64, f32)>> = a.events.body.curves.iter().filter(|l| l.0 == Cat::Controls.index()).map(|l| &l.2).collect();
    assert!(!lines.is_empty(), "shown where it moved");
    let last = lines.iter().flat_map(|l| l.iter()).map(|p| p.0 + o).fold(f64::MIN, f64::max);
    assert!(last <= 5.0 + 1e-6, "no flat line on to now (to {last})");
    // Played on until the movement is out of the window: at rest, nothing.
    for b in 3..40 {
        at(&mut a, f64::from(b) * 4.0);
    }
    assert!(a.events.cap.origin > 5.0);
    assert!(a.events.body.curves.is_empty(), "a control at rest draws nothing: {:?}", a.events.body.curves);
}

#[test]
fn a_picked_loop_of_curves_is_heard_at_once_with_no_undo_step_and_let_go_with_x() {
    let mut a = rig();
    let t = level_target(&a);
    swing_level(&mut a);
    at(&mut a, 10.0);
    let undo = a.studio.engine.undo_history().len();
    let rows = a.projects.meta.matrix.rows.len();
    pick_loop(&mut a, 4.0, 8.0);
    let cell = a.matrix.preview.iter().find(|(x, _)| *x == t).map(|(_, c)| Arc::clone(c)).expect("the loop heard on the level");
    // A four-beat loop from song beat 4: song beat 12.5 is its beat 4.5 (down), 13.5 its 5.5 (up).
    at(&mut a, 12.5);
    assert!(soundcraft_mix::live_value(&cell) < 0.01, "{}", soundcraft_mix::live_value(&cell));
    at(&mut a, 13.5);
    assert!(soundcraft_mix::live_value(&cell) > 0.99, "{}", soundcraft_mix::live_value(&cell));
    assert_eq!(a.studio.engine.undo_history().len(), undo, "no undo step");
    assert_eq!(a.projects.meta.matrix.rows.len(), rows, "the document as it was");
    assert!(takes(&a).is_empty());
    let _ = a.update(Message::Events(EventsMsg::Clear));
    assert!(a.matrix.preview.is_empty(), "let go: no longer heard");
    assert_eq!(a.studio.engine.undo_history().len(), undo);
}

#[test]
fn a_picked_loop_of_chords_is_heard_at_once_and_let_go_with_x() {
    let mut a = rig();
    at(&mut a, 1.0);
    pick(&mut a, Some(4));
    at(&mut a, 5.0);
    pick(&mut a, Some(3));
    at(&mut a, 9.0);
    pick(&mut a, Some(0));
    at(&mut a, 12.0);
    let (s, e) = (a.events.mem.chords.ring.iter().next().unwrap().at, a.events.mem.chords.ring.iter().nth(2).unwrap().at);
    let undo = a.studio.engine.undo_history().len();
    pick_loop(&mut a, s, e);
    assert!(a.sections.play.as_ref().is_some_and(|p| p.preview), "heard as a part would play it");
    // Where the loop's second chord is: IV.
    at(&mut a, s + 4.5 + (e - s));
    let degree = a.sections.sounding.as_ref().and_then(|x| x.pick.as_ref()).map(|p| p.degree);
    assert_eq!(degree, Some(3), "the loop's chord there");
    assert_eq!(a.studio.engine.undo_history().len(), undo, "no undo step");
    assert!(a.projects.meta.sections.is_empty(), "no part made");
    let _ = a.update(Message::Events(EventsMsg::Clear));
    assert!(a.sections.play.is_none() && a.sections.sounding.is_none(), "let go: the hand's chord again");
}

#[test]
fn the_lane_draws_no_playhead_while_the_song_plays() {
    let mut a = rig();
    at(&mut a, 6.0);
    assert!(a.sec_playing());
    assert_eq!(beam(&a), None);
}

#[test]
fn a_loops_length_reads_in_bars_and_beats() {
    let four = (4.0, 1.0);
    for (beats, says) in [(4.0, "1 bar"), (8.0, "2 bars"), (9.0, "2 bars 1 beat"), (7.0, "1 bar 3 beats"), (1.0, "1 beat"), (2.5, "2.5 beats"), (0.0, "0 beats")] {
        assert_eq!(bars_beats(beats, four), says);
    }
    assert_eq!(bars_beats(4.5, (3.0, 0.5)), "1 bar 3 beats", "six eighths a bar");
}

#[test]
fn a_short_loops_strip_is_as_wide_as_its_words_and_stays_over_the_lane() {
    let mut a = rig();
    a.sections.fake = None;
    note_at(&mut a, 4.0, 0.0, 60);
    note_at(&mut a, 60.0, 30.0, 62);
    a.events_refresh();
    let (end, o) = (a.events.cap.end(), a.events.cap.origin);
    for room in [400.0, 1100.0] {
        for (from, to) in [(0.0, 1.0), (end - 1.0, end), (end / 2.0, end / 2.0 + 1.0), (0.0, end)] {
            a.events.region = Some(Region { from: o + from, to: o + to, unit: 1.0 });
            let (x, w) = a.events_over_at(room).unwrap();
            assert!(x >= 0.0 && x + w <= room + 0.01 && w >= 100.0, "{from}..{to} in {room}: {x} {w}");
        }
    }
    a.events.region = None;
    assert!(a.events_over_at(400.0).is_none());
}

// ---- an action's message over the lane (see `status_pill`) ---------------------------------

/// The texts of the window with where they are.
#[derive(Default)]
struct Texts(Vec<(String, iced::Rectangle)>);

impl iced::advanced::widget::Operation for Texts {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }
    fn text(&mut self, _id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle, text: &str) {
        self.0.push((text.to_string(), bounds));
    }
}

#[test]
fn a_message_fades_in_and_out_over_its_time() {
    let mut a = app();
    let t0 = Instant::now();
    a.status = Some(("kept as part b".into(), t0));
    a.last_tick = Some(t0);
    assert_eq!(a.status_alpha(), 0.0, "comes in from nothing");
    let _ = a.update(Message::Tick(t0 + std::time::Duration::from_millis(90)));
    assert!(a.status_alpha() > 0.3 && a.status_alpha() < 0.7, "fading in: {}", a.status_alpha());
    let _ = a.update(Message::Tick(t0 + std::time::Duration::from_secs(2)));
    assert_eq!(a.status_alpha(), 1.0);
    assert!(a.busy_reasons().contains(&"status"), "the busy tick runs while it shows (no subscription of its own)");
    let _ = a.update(Message::Tick(t0 + crate::app::STATUS_FOR - std::time::Duration::from_millis(250)));
    assert!(a.status_alpha() < 0.6, "fading out: {}", a.status_alpha());
    let _ = a.update(Message::Tick(t0 + crate::app::STATUS_FOR + std::time::Duration::from_millis(10)));
    assert!(a.status.is_none() && a.status_alpha() == 0.0, "gone after as long as before");
    assert!(!a.busy_reasons().contains(&"status"));
}

#[test]
fn the_message_shows_in_the_lane_not_at_the_foot_and_takes_no_pointer() {
    let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    for size in ["960x640", "1440x900"] {
        look.step(&format!("size={size}")).unwrap();
        let words = "several files dropped: only the first is imported, not a rather long file name.mid";
        look.app.status = Some((words.into(), Instant::now()));
        look.settle(&[]);
        assert!(look.app.status_in_lane());
        let mut t = Texts::default();
        look.operate(&mut t);
        let (shown, r) = t.0.iter().find(|(s, _)| s.starts_with("several files")).cloned().unwrap_or_else(|| panic!("{size}: the message"));
        // Over the chord row, within the lane's height.
        use crate::ui::theme;
        let lane = theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP + look.app.key_panel_h();
        assert!(r.y > lane && r.y + r.height < lane + look.app.events_h(), "{size}: over the lane: {r:?} from {lane}");
        assert_eq!(t.0.iter().filter(|(s, _)| s.starts_with("several files")).count(), 1, "{size}: shown once");
        if size == "960x640" {
            assert!(shown.ends_with('…') && shown.len() < words.len(), "{size}: cut short: {shown}");
        }
        // A press on it is the lane's (it picks a loop there), not the message's.
        let at = iced::Point::new(r.center_x(), r.center_y());
        let presses = look.press_messages(at);
        assert!(presses.iter().any(|m| matches!(m, Message::Events(EventsMsg::Lane(_)))), "{size}: the lane takes the press: {presses:?}");
    }
    // Lane hidden (settings): at the foot as before.
    let _ = look.app.update(Message::Events(EventsMsg::Shown(false)));
    look.app.status = Some(("kept as part c".into(), Instant::now()));
    look.settle(&[]);
    let mut t = Texts::default();
    look.operate(&mut t);
    let r = t.0.iter().find(|(s, _)| s == "kept as part c").map(|(_, r)| *r).expect("the message");
    assert!(r.y > look.app.view.window_h - 80.0, "at the foot: {r:?}");
}

// ---- the quiet lane: moving, frozen, the navigator, apply and cancel over the loop ----------

#[test]
fn playing_the_window_moves_with_the_song_and_stopped_it_holds_still() {
    let mut a = rig();
    at(&mut a, 40.0);
    let o = a.events.cap.origin;
    at(&mut a, 40.5);
    assert!((a.events.cap.origin - o - 0.5).abs() < 1e-6, "the bar lines move with the song: {o} → {}", a.events.cap.origin);
    // Stopped, nothing new: still.
    a.sections.fake = None;
    a.roll_rec.test_position = None;
    a.events.fake_secs = Some(10.0);
    a.events_tick();
    let o = a.events.cap.origin;
    for i in 1..20 {
        a.events.fake_secs = Some(10.0 + f64::from(i) * 0.5);
        a.events_tick();
    }
    assert_eq!(a.events.cap.origin, o, "at rest the lane holds still");
}

#[test]
fn hovering_freezes_the_lane_leaving_lets_it_go_and_a_loop_keeps_it() {
    let mut a = rig();
    at(&mut a, 40.0);
    lane(&mut a, LaneInput::Hover(true));
    let o = a.events.cap.origin;
    at(&mut a, 44.0);
    assert_eq!(a.events.cap.origin, o, "frozen while hovered");
    lane(&mut a, LaneInput::Hover(false));
    assert!(a.events.cap.origin > o + 3.9, "following again once the pointer leaves");
    // A loop picked keeps it frozen after the pointer leaves, until it is let go.
    lane(&mut a, LaneInput::Hover(true));
    let o = a.events.cap.origin;
    lane(&mut a, LaneInput::Pick { a: 30.0, b: 34.0, bars: false });
    lane(&mut a, LaneInput::Release);
    lane(&mut a, LaneInput::Hover(false));
    at(&mut a, 50.0);
    assert_eq!(a.events.cap.origin, o, "the loop keeps it");
    let _ = a.update(Message::Events(EventsMsg::Clear));
    assert!(a.events.cap.origin > o + 5.9, "let go: following");
}

#[test]
fn passages_are_kept_stretches_apart_by_a_bar_or_more() {
    let p = ev::passages(vec![(11.0, 12.0), (0.0, 1.0), (2.0, 2.0), (4.5, 6.0), (6.5, 6.5)], 4.0);
    assert_eq!(p, vec![(0.0, 6.5), (11.0, 12.0)]);
    assert!(ev::passages(Vec::new(), 4.0).is_empty());
}

/// A note at capture beat `b` for a beat, kept at wall second `secs`.
fn note_at(a: &mut Tangents, b: f64, secs: f64, pitch: u8) {
    let n = crate::model::events::Note { pitch, vel: 90, ch: 0, port: DEV, len: Some(1.0), song: None, knock: None };
    a.events.mem.notes.on(b, secs, n);
    a.events.mem.serial += 1;
}

#[test]
fn the_navigator_steps_through_the_passages_and_a_loop_from_an_earlier_one_applies_as_a_current_one() {
    let mut a = rig();
    play_three(&mut a);
    midi(&mut a, 120.0, &[0x90, 72, 100]);
    midi(&mut a, 121.0, &[0x80, 72, 0]);
    at(&mut a, 124.0);
    lane(&mut a, LaneInput::Hover(true));
    assert_eq!(a.events.passages.len(), 2, "{:?}", a.events.passages);
    let _ = a.update(Message::Events(EventsMsg::Step(-1)));
    assert_eq!(a.events.nav, Some(1));
    let _ = a.update(Message::Events(EventsMsg::Step(-1)));
    assert_eq!(a.events.nav, Some(0));
    let w = a.events_window();
    assert!(w.0 <= 4.0 && w.1 >= 9.0, "the first passage shown: {w:?}");
    assert!(a.sec_playing(), "the song plays on");
    let c0 = a.events.mem.clock.last();
    at(&mut a, 126.0);
    assert!(a.events.mem.clock.last() > c0, "capture goes on");
    pick_loop(&mut a, 4.0, 8.0);
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::Events(EventsMsg::Apply));
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1);
    let t = a.studio.roll_tracks().first().expect("a new piano roll instrument").track;
    assert_eq!(hand(&a, t), vec![(0, Q, 60, 100), (2 * Q, 3 * Q / 2, 64, 90)], "as a current loop applies");
    // Newer, past the newest: now.
    for _ in 0..3 {
        let _ = a.update(Message::Events(EventsMsg::Step(1)));
    }
    assert_eq!((a.events.nav, a.events.back), (None, None));
}

#[test]
fn the_navigator_forgets_what_is_older_than_the_memorys_reach() {
    let mut a = rig();
    a.sections.fake = None;
    a.roll_rec.test_position = None;
    note_at(&mut a, 4.0, 0.0, 60);
    note_at(&mut a, 200.0, 500.0, 62);
    lane(&mut a, LaneInput::Hover(true));
    assert_eq!(a.events.passages.len(), 2);
    a.events.fake_secs = Some(ev::MEMORY_SECS + 50.0);
    a.events_tick();
    a.events_refresh();
    assert_eq!(a.events.passages, vec![(200.0, 201.0)], "only the last ten minutes");
}

/// The containers with ids, and the texts, in the window.
#[derive(Default)]
struct Seen {
    slot: Option<iced::Rectangle>,
    strip: Option<iced::Rectangle>,
    texts: Vec<(String, iced::Rectangle)>,
}

impl iced::advanced::widget::Operation for Seen {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle) {
        if id == Some(&iced::advanced::widget::Id::new(SLOT_ID)) {
            self.slot = Some(bounds);
        } else if id == Some(&iced::advanced::widget::Id::new(LOOP_STRIP_ID)) {
            self.strip = Some(bounds);
        }
    }
    fn text(&mut self, _id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle, text: &str) {
        self.texts.push((text.to_string(), bounds));
    }
}

fn seen(look: &mut crate::look::Look) -> Seen {
    let mut s = Seen::default();
    look.operate(&mut s);
    s
}

fn is_loop_button(m: &Message) -> bool {
    matches!(m, Message::Events(EventsMsg::Apply | EventsMsg::Clear))
}

#[test]
fn in_the_window_the_lane_picks_at_its_new_height_and_apply_and_cancel_stand_over_the_loop() {
    use iced::Point;
    let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    for size in ["960x640", "1440x900"] {
        look.step(&format!("size={size}")).unwrap();
        look.step("msg=events").unwrap();
        let _ = look.app.update(Message::Events(EventsMsg::Clear));
        look.settle(&[]);
        let slot = seen(&mut look).slot.expect("the slot");
        let (top, left, right) = (slot.y + PAD, slot.x, slot.x + slot.width - crate::model::viewport::TAIL);
        assert!((slot.height - PAD - LANE_H).abs() < 0.5, "{size}: the lane {LANE_H} high: {slot:?}");
        let mid = (left + right) / 2.0;
        // Beats in the upper half, bars in the lower.
        let pick = |look: &mut crate::look::Look, y: f32| {
            look.press_messages(Point::new(mid, y)).into_iter().find_map(|m| match m {
                Message::Events(EventsMsg::Lane(LaneInput::Pick { bars, .. })) => Some(bars),
                _ => None,
            })
        };
        assert_eq!(pick(&mut look, top + LANE_H * 0.25), Some(false), "{size}: upper half: beats");
        look.settle(&[iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))]);
        assert_eq!(pick(&mut look, top + LANE_H * 0.75), Some(true), "{size}: lower half: bars");
        look.settle(&[iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))]);
        let _ = look.app.update(Message::Events(EventsMsg::Clear));
        look.settle(&[]);
        // No loop: nothing in the margin or over the lane applies or cancels.
        let margin = |look: &mut crate::look::Look| {
            let mut found = Vec::new();
            for x in [right + 8.0, right + 20.0, right + 32.0, right + 44.0, right + 56.0] {
                for y in [top + 4.0, top + LANE_H / 2.0, top + LANE_H - 4.0] {
                    found.extend(look.click_messages(Point::new(x, y)).into_iter().filter(is_loop_button));
                }
            }
            found
        };
        assert!(margin(&mut look).is_empty(), "{size}: no apply or cancel in the margin");
        assert!(look.click_messages(Point::new(mid, top - 10.0)).iter().all(|m| !is_loop_button(m)), "{size}: none over the lane without a loop");
        // A loop picked: "apply" and "cancel" just above it, within the lane, unclipped.
        let o = look.app.events.cap.origin;
        let (end, bar) = (look.app.events.cap.end(), look.app.events.cap.bar);
        let (a, b) = (end - 6.0 * bar, end - 4.0 * bar);
        let _ = look.app.update(Message::Events(EventsMsg::Lane(LaneInput::Pick { a, b, bars: true })));
        let _ = look.app.update(Message::Events(EventsMsg::Lane(LaneInput::Release)));
        look.settle(&[]);
        let r = look.app.events.region.expect("a loop");
        let span = (0.0, end);
        let lx = |at: f64| left + crate::ui::scope_lane::x_in(right - left, span, at - o);
        let look_over = look.app.events_over_at(right - left);
        let s = seen(&mut look);
        let find = |w: &str| s.texts.iter().find(|(t, _)| t == w).map(|(_, r)| *r).unwrap_or_else(|| panic!("{size}: {w} in {:?}, over {:?}", s.texts.iter().map(|t| &t.0).collect::<Vec<_>>(), look_over));
        let (ap, ca) = (find("apply"), find("cancel"));
        for (w, b) in [("apply", ap), ("cancel", ca)] {
            assert!(b.y + b.height <= top && b.y >= top - 40.0, "{size}: {w} above the lane at {top}: {b:?}");
            assert!(b.x >= left - 1.0 && b.x + b.width <= right + 1.0, "{size}: {w} within the lane: {b:?}");
        }
        // The strip lies on the loop, from its start to its end, on the lane's upper edge, with
        // its length at its end.
        let strip = s.strip.expect("the strip");
        assert!((strip.x - lx(r.from)).abs() < 1.0 && (strip.x + strip.width - lx(r.to)).abs() < 1.0 || strip.width > lx(r.to) - lx(r.from), "{size}: {strip:?}");
        assert!((strip.y + strip.height - top).abs() < 0.6 && strip.x >= left - 0.5 && strip.x + strip.width <= right + 0.5);
        let long = find("2 bars");
        assert!(ap.x < ca.x && ca.x + ca.width < long.x && long.x + long.width <= strip.x + strip.width - 7.0, "{size}: in one line, clear of its end");
        // One end dragged: it follows.
        let _ = look.app.update(Message::Events(EventsMsg::Lane(LaneInput::Pick { a, b: b - bar, bars: true })));
        look.settle(&[]);
        assert!(seen(&mut look).texts.iter().any(|(t, _)| t == "1 bar"), "{size}: while dragged");
        let _ = look.app.update(Message::Events(EventsMsg::Lane(LaneInput::Pick { a, b, bars: true })));
        let _ = look.app.update(Message::Events(EventsMsg::Lane(LaneInput::Release)));
        look.settle(&[]);
        assert!(margin(&mut look).is_empty(), "{size}: still none in the margin");
        let press = |look: &mut crate::look::Look, b: iced::Rectangle| look.click_messages(Point::new(b.center_x(), b.center_y()));
        assert!(press(&mut look, ap).iter().any(|m| matches!(m, Message::Events(EventsMsg::Apply))), "{size}: apply");
        assert!(press(&mut look, ca).iter().any(|m| matches!(m, Message::Events(EventsMsg::Clear))), "{size}: cancel");
        let _ = look.app.update(Message::Events(EventsMsg::Clear));
        look.settle(&[]);
    }
}

#[test]
fn in_the_window_the_margins_word_opens_into_the_switches_and_the_navigator() {
    use iced::Point;
    let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    for size in ["960x640", "1440x900"] {
        look.step(&format!("size={size}")).unwrap();
        look.step("msg=events").unwrap();
        look.step("move=1,1").unwrap();
        let shown = |look: &mut crate::look::Look, w: &str| seen(look).texts.into_iter().find(|(t, r)| t == w && r.width > 0.0).map(|(_, r)| r);
        let slot = seen(&mut look).slot.expect("the slot");
        let (y, left) = (slot.y + PAD + LANE_H / 2.0, slot.x);
        let gutter = crate::model::viewport::GUTTER;
        // At rest: the word, whole, in the margin; right of the lane the chevron alone.
        let word = shown(&mut look, "capturing").expect("the word");
        assert!(word.x >= left - gutter && word.x + word.width + 5.0 * TINY + 4.0 * 1.5 <= left, "{size}: {word:?}, the lane at {left}");
        assert!(!look.app.events.nav_hovered);
        let mut found = Vec::new();
        let right = slot.x + slot.width - crate::model::viewport::TAIL;
        let mut x = right + 1.0;
        while x < right + crate::model::viewport::TAIL {
            found.extend(look.click_messages(Point::new(x, y)));
            x += 3.0;
        }
        let events: Vec<_> = found.iter().filter(|m| matches!(m, Message::Events(m) if !matches!(m, EventsMsg::Lane(_)))).collect();
        assert!(!events.is_empty() && events.iter().all(|m| matches!(m, Message::Events(EventsMsg::Open))), "{size}: {events:?}");
        // Over the lane it stays the word.
        look.step(&format!("move={},{y}", left + 200.0)).unwrap();
        assert!(look.app.events.hovered && !look.app.events.nav_hovered);
        // Onto it: the switches in the categories' order, the navigator right of them.
        look.step(&format!("move={},{y}", left - gutter / 2.0)).unwrap();
        assert!(look.app.events.nav_hovered, "{size}: open");
        for (i, c) in Cat::ALL.iter().enumerate() {
            let at = left - gutter + DOT / 2.0 + i as f32 * (DOT + DOT_GAP);
            let m = look.click_messages(Point::new(at, y));
            assert!(m.iter().any(|m| matches!(m, Message::Events(EventsMsg::Toggle(k)) if *k == c.index())), "{size}: {c:?}: {m:?}");
        }
        let read = shown(&mut look, "now").expect("its readout");
        assert!(read.x > left - gutter + 5.0 * (DOT + DOT_GAP), "{size}: right of the switches");
        let m = look.click_messages(Point::new(left - gutter + 5.0 * (DOT + DOT_GAP) + 7.0, y));
        assert!(m.iter().any(|m| matches!(m, Message::Events(EventsMsg::Step(-1)))), "{size}: older: {m:?}");
        assert!(!m.iter().any(|m| matches!(m, Message::Events(EventsMsg::Lane(LaneInput::Pick { .. })))), "{size}: the lane under it is not pressed");
        assert_eq!(seen(&mut look).slot, Some(slot), "{size}: nothing moved");
        look.step("move=1,1").unwrap();
        assert!(!look.app.events.nav_hovered && !look.app.events.hovered && shown(&mut look, "capturing").is_some(), "off it: the word again");
    }
}

#[test]
fn a_tiny_dot_is_bright_where_something_came_and_faint_where_off() {
    let mut a = rig();
    at(&mut a, 1.0);
    assert_eq!(a.events_dot_ink(Cat::Notes), theme::fade(cat_ink(Cat::Notes), 0.45), "on, nothing there");
    midi(&mut a, 2.0, &[0x90, 72, 100]);
    midi(&mut a, 3.0, &[0x80, 72, 0]);
    at(&mut a, 4.0);
    assert_eq!(a.events_dot_ink(Cat::Notes), cat_ink(Cat::Notes));
    let _ = a.update(Message::Events(EventsMsg::Toggle(Cat::Notes.index())));
    assert_eq!(a.events_dot_ink(Cat::Notes), theme::fade(theme::text_faint(), 0.5));
}

/// Two parts without a chord, a modulation apart, and a structure of them: made from the lane as
/// chords are, they move the notes from the key they are written in, which stays the project's.
#[test]
fn key_changes_alone_make_parts_and_structures_as_chords_do() {
    use crate::app::key_panel::KeyMsg;
    use crate::app::sections::SectionMsg;
    use crate::model::structures::{Item, PartRef, Structure};
    let mut a = rig();
    let mut field = a.projects.meta.chords.clone();
    field.timing = crate::model::chords::Timing::Bar;
    a.projects.set_chords(field);
    let lead = a.studio.synth;
    let c4 = |a: &Tangents, b: f64| a.chords.maps.map(lead, 60, true, Some(F0 + (b * a.samples_per_beat()).round() as i64));
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::KeyPanel(KeyMsg::Toggle));
    let _ = a.update(Message::KeyPanel(KeyMsg::Modulate(true)));
    at(&mut a, 6.5);
    let _ = a.update(Message::KeyPanel(KeyMsg::Root(9)));
    assert_eq!(a.studio.key(), (0, "major".into()), "the notes are still written in c");
    assert_eq!(a.studio.engine.undo_history().len(), undo, "no undo step, as a chord");
    assert_eq!((c4(&a, 7.9), c4(&a, 8.0)), (60, 57), "it comes in on the bar");
    at(&mut a, 16.0);
    // (The bar before the change was in c: nothing had been kept there.)
    for (from, to) in [(4.0, 8.0), (8.0, 12.0)] {
        a.events.region = Some(Region { from, to, unit: 4.0 });
        let _ = a.update(Message::Events(EventsMsg::Apply));
    }
    let keys: Vec<Vec<(f64, u8)>> = a.projects.meta.sections.iter().map(|s| s.steps.iter().map(|s| (s.at, s.sound.root)).collect()).collect();
    assert_eq!(keys, [vec![(0.0, 0)], vec![(0.0, 9)]]);
    assert!(a.events.body.chords.iter().any(|c| c.name == "a major" && c.ink.is_some()), "the lane shows the key");
    // Each played, and both in a structure; then stopped: in the project's key again.
    let heard = |a: &mut Tangents, m: SectionMsg, b: f64| {
        let _ = a.update(Message::Section(m));
        [b + 4.0, b + 8.0].map(|b| {
            at(a, b - 0.05);
            at(a, b);
            c4(a, b)
        })
    };
    assert_eq!(heard(&mut a, SectionMsg::Play(1), 16.0), [60, 60]);
    assert_eq!(heard(&mut a, SectionMsg::Play(2), 24.0), [57, 57]);
    let items = [1, 2].map(|id| Item { part: PartRef::Part(id), times: 1 }).to_vec();
    a.projects.set_structures(vec![Structure { id: 1, name: "structure 1".into(), items }]);
    assert_eq!(heard(&mut a, SectionMsg::PlayStructure(1), 32.0), [60, 57]);
    let _ = a.update(Message::Section(SectionMsg::Cancel));
    assert_eq!(c4(&a, 48.0), 60);
}

#[test]
fn a_key_chosen_by_hand_stops_a_part_and_a_chord_is_chosen_in_it() {
    use crate::app::sections::SectionMsg;
    let mut a = rig();
    let _ = a.update(Message::Section(SectionMsg::New));
    let _ = a.update(Message::Section(SectionMsg::Play(1)));
    assert_eq!(a.part_playing(), Some(1));
    let to = |a: &mut Tangents, k: Option<(u8, &str)>| {
        let _ = a.update(Message::Chords(ChordMsg::Modulate(k.map(|k| (k.0, k.1.to_string())))));
    };
    to(&mut a, Some((7, "major")));
    assert_eq!(a.part_playing(), None);
    pick(&mut a, Some(0));
    assert_eq!(a.chosen_abs().map(|c| c.root), Some(7), "I of g");
    // A part gets a stretch in it; an undo takes it out.
    let _ = a.update(Message::Section(SectionMsg::AddKey(1)));
    let steps = |a: &Tangents| a.projects.meta.sections[0].steps.iter().map(|s| (s.at, s.sound.root, s.sound.pick.is_some())).collect::<Vec<_>>();
    assert_eq!(steps(&a), [(0.0, 0, false), (32.0, 7, false)]);
    let _ = a.update(Message::Undo);
    assert_eq!(steps(&a).len(), 1);
    // The project's own key is no modulation, chosen here or as the project's.
    to(&mut a, Some((0, "major")));
    assert_eq!(a.projects.meta.chords.key, None);
    to(&mut a, Some((7, "major")));
    let _ = a.update(Message::SetRoot(7));
    assert_eq!(a.projects.meta.chords.key, None);
}

/// A change of the project's key keeps what sounded before it.
#[test]
fn the_first_change_of_the_projects_key_leaves_the_bars_before_it_in_the_old_one() {
    let mut a = rig();
    at(&mut a, 8.0);
    let _ = a.update(Message::SetRoot(7));
    at(&mut a, 12.0);
    let root = |a: &Tangents, from: f64| a.events_loop_steps(Region { from, to: from + 4.0, unit: 4.0 }).iter().map(|s| s.sound.root).collect::<Vec<_>>();
    assert_eq!((root(&a, 4.0), root(&a, 8.0)), (vec![0], vec![7]));
}
