use super::super::tests::{at, lane, midi, move_chord_settings, pick, pick_loop, rig};
use super::*;
use crate::app::Message;
use crate::app::sections::SectionMsg;
use crate::model::chords::Kind;
use crate::model::sections::{Section, Step};
use crate::ui::scope_lane::LaneInput;

/// The rig with idle time hidden, as it is by default.
fn hidden() -> Tangents {
    let mut a = rig();
    a.events.prefs.idle = false;
    // (The rig let go of what it had set up.)
    a.events.span.anew();
    a
}

/// Parts A (ii, then V) and B, 8 beats each.
fn parts(a: &mut Tangents) {
    let sound = |d: usize| crate::model::sections::Sounding {
        pick: Some(crate::model::chords::Pick { degree: d, kind: Kind::Triad, mode: None, abs: None }),
        ..a.hand_sounding()
    };
    let steps = vec![Step { at: 0.0, sound: sound(1) }, Step { at: 4.0, sound: sound(4) }];
    let one = |id: u64, name: &str| Section { id, name: name.into(), beats: 8.0, steps: steps.clone() };
    a.projects.set_sections(vec![one(1, "A"), one(2, "B")]);
    a.edit_matrix("mark", |m| m.last_id += 1);
}

fn said(a: &Tangents) -> String {
    a.status.as_ref().map(|s| s.0.clone()).unwrap_or_default()
}

fn note(a: &mut Tangents, b: f64) {
    midi(a, b, &[0x90, 60, 100]);
    midi(a, b + 0.5, &[0x80, 60, 0]);
}

/// How far the capture's beats are ahead of the song's.
fn ahead(a: &Tangents, song: f64) -> f64 {
    a.events.mem.clock.last() - song
}

/// The song played on from beat `from` to `to`, a look every quarter beat.
fn play(a: &mut Tangents, from: f64, to: f64) {
    let mut b = from;
    while b <= to + 1e-9 {
        at(a, b);
        b += 0.25;
    }
}

#[test]
fn what_a_part_plays_is_not_captured_and_curves_moved_over_it_apply_with_no_menu() {
    let mut a = rig();
    parts(&mut a);
    // A chord by hand, then a part comes in over it.
    at(&mut a, 0.0);
    pick(&mut a, Some(3));
    at(&mut a, 1.0);
    let kept = a.events.mem.chords.ring.len();
    let _ = a.update(Message::Section(SectionMsg::Play(1)));
    at(&mut a, 1.25);
    move_chord_settings(&mut a);
    assert_eq!(a.events.mem.chords.ring.len(), kept, "the part's chords are its own");
    let last = a.events.body.chords.last().expect("the hand's chord");
    assert!(last.to + a.events.cap.origin - ahead(&a, 10.0) < 4.0 + 1e-3, "nor does the hand's sound on through it: {last:?}");
    let o = ahead(&a, 10.0);
    pick_loop(&mut a, o + 4.0, o + 8.0);
    let _ = a.update(Message::Events(EventsMsg::Apply));
    assert!(!a.events.menu, "no menu");
    let rows = &a.projects.meta.matrix.rows;
    assert!(rows.len() == 2 && rows.iter().all(|r| r.parts.is_empty()), "everywhere, at once: {rows:?}");
    assert_eq!(a.projects.meta.sections.len(), 2, "no part made of it");
}

#[test]
fn a_chord_chosen_by_hand_over_a_part_is_captured_the_same_one_as_before_it_too() {
    let mut a = rig();
    parts(&mut a);
    at(&mut a, 0.0);
    pick(&mut a, Some(3));
    at(&mut a, 1.0);
    let _ = a.update(Message::Section(SectionMsg::Play(1)));
    at(&mut a, 1.25);
    at(&mut a, 6.0);
    pick(&mut a, Some(3));
    at(&mut a, 7.0);
    let o = ahead(&a, 7.0);
    let at_six = a.events.mem.chords.ring.last().expect("kept").clone();
    assert!((at_six.at - o - 6.0).abs() < 1e-3 && at_six.v.pick.as_ref().map(|p| p.degree) == Some(3), "{at_six:?}");
    // A part made of a loop across it: off where the other part played.
    let steps = a.events.mem.chords.part(Region { from: o + 4.0, to: o + 8.0, unit: 4.0 });
    let steps: Vec<(f64, Option<usize>)> = steps.iter().map(|s| (s.at.round(), s.sound.pick.as_ref().map(|p| p.degree))).collect();
    assert_eq!(steps, [(0.0, None), (2.0, Some(3))]);
}

#[test]
fn the_last_complete_cycle_is_offered_and_enter_applies_it_everywhere() {
    let mut a = rig();
    let r = a.studio.action("bars", |s, k| s.set_bars(k, 2));
    a.report(r);
    play(&mut a, 0.0, 2.0);
    note(&mut a, 2.0);
    play(&mut a, 3.0, 3.75);
    assert!(a.events_sel().is_none(), "not complete yet");
    assert!(!a.events_enter(), "enter is not taken");
    move_chord_settings(&mut a);
    let r = a.events.span.offered.expect("offered");
    let ahead = ahead(&a, 10.0);
    assert!((r.from - ahead).abs() < 1e-3 && (r.to - ahead - 8.0).abs() < 1e-3, "{r:?}");
    // Not heard, and the lane goes on.
    assert!(a.events_heard().is_none() && a.events.region.is_none());
    let o = a.events.cap.origin;
    at(&mut a, 10.5);
    assert!(a.events.cap.origin > o);
    // Another round with nothing in it: still the one that holds something.
    play(&mut a, 10.5, 17.0);
    assert_eq!(a.events.span.offered, Some(r));
    assert_eq!(a.events.loops.iter().map(|l| (l + a.events.cap.origin - ahead).round()).collect::<Vec<_>>(), [8.0, 16.0], "the lines");
    // A popup open keeps the key.
    a.view.popup = Some(crate::app::Popup::Grid);
    assert!(!a.events_enter());
    a.view.popup = None;
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::Enter);
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "one undo step: {}", said(&a));
    let rows = &a.projects.meta.matrix.rows;
    assert!(!rows.is_empty() && rows.iter().all(|r| r.parts.is_empty() && r.cycle.is_some_and(|c| (c.beats - 8.0).abs() < 1e-6)), "{rows:?}");
    // It is not offered again.
    play(&mut a, 17.0, 25.0);
    assert!(a.events_sel().is_none());
    note(&mut a, 26.0);
    play(&mut a, 27.0, 33.0);
    assert!(a.events.span.offered.is_some_and(|r| (r.from - ahead - 24.0).abs() < 1e-3), "{:?}", a.events.span.offered);
    let _ = a.update(Message::Escape);
    assert!(a.events_sel().is_none(), "esc lets it go");
}

#[test]
fn ctrl_enter_ties_the_selections_curves_to_the_part_playing() {
    let mut a = rig();
    parts(&mut a);
    move_chord_settings(&mut a);
    pick_loop(&mut a, 4.0, 8.0);
    let _ = a.update(Message::Events(EventsMsg::PartKey));
    assert!(a.projects.meta.matrix.rows.is_empty() && said(&a) == "no part is playing", "{}", said(&a));
    let _ = a.update(Message::Events(EventsMsg::Clear));
    let _ = a.update(Message::Section(SectionMsg::Play(2)));
    move_chord_settings(&mut a);
    pick_loop(&mut a, 4.0, 8.0);
    assert_eq!(a.events_part_name(), Some("B"));
    let _ = a.update(Message::Events(EventsMsg::ToPart));
    let rows = &a.projects.meta.matrix.rows;
    assert!(!rows.is_empty() && rows.iter().all(|r| r.parts == [2]), "{rows:?}");
}

#[test]
fn a_handle_of_the_cycle_offered_makes_it_the_hands() {
    let mut a = rig();
    note(&mut a, 4.0);
    play(&mut a, 5.0, 33.0);
    let r = a.events.span.offered.expect("offered");
    let to = a.events_to_lane(r).to;
    lane(&mut a, LaneInput::Grip { grip: crate::model::autoauto::Grip::End, to: to - 4.0, free: false });
    let now = a.events.region.expect("picked");
    assert!((now.from - r.from).abs() < 1e-6 && (now.to - r.to + 4.0).abs() < 1e-3, "{now:?}");
}

#[test]
fn idle_time_hidden_the_lane_stands_still_and_goes_on_with_the_next_thing() {
    let mut a = hidden();
    play(&mut a, 0.0, 9.0);
    let at_rest = a.events.cap.origin;
    play(&mut a, 9.0, 12.0);
    assert_eq!(a.events.cap.origin, at_rest, "nothing captured yet: it waits");
    note(&mut a, 13.0);
    play(&mut a, 14.0, 21.0);
    let o = a.events.cap.origin;
    let shown = a.events.shown;
    play(&mut a, 21.0, 60.0);
    assert_eq!((a.events.cap.origin, a.events.shown), (o, shown), "a bar after its bar it stands still, nothing made again");
    assert_eq!(a.events_idle_marks().len(), 1);
    // The next thing, in the bar from 60: a whole bar (16 to 20) between them, the rest left out.
    note(&mut a, 62.0);
    let marks = a.events_idle_marks();
    assert_eq!((marks[0].bars, marks[0].open), (Some(10), false), "{marks:?}");
    let n: Vec<f64> = a.events.body.notes.iter().map(|n| n.0).collect();
    assert!(n.len() == 2 && (n[1] - n[0] - 9.0).abs() < 1e-3, "9 beats apart as shown: {n:?}");
    let kept: Vec<f64> = a.events.mem.notes.ring.iter().map(|s| s.at).collect();
    assert!((kept[1] - kept[0] - 49.0).abs() < 1e-3, "49 as played: {kept:?}");
    // A loop picked over the later note is where it was played.
    let o = a.events.cap.origin;
    lane(&mut a, LaneInput::Pick { a: n[1] + 0.1, b: n[1] + 0.1, bars: true });
    let r = a.events.region.expect("a loop");
    // (Its key let go half a beat after.)
    let ahead = ahead(&a, 62.5);
    assert!((r.from - ahead - 60.0).abs() < 1e-6 && (r.to - ahead - 64.0).abs() < 1e-6, "{r:?} from {o}");
    let _ = a.update(Message::Events(EventsMsg::Clear));
    // The mark pressed (the pointer on the lane): that stretch shown, its left edge kept; again: hidden.
    lane(&mut a, LaneInput::Hover(true));
    let o = a.events.cap.origin;
    lane(&mut a, LaneInput::Idle(0));
    assert!(a.events_idle_marks()[0].open && (a.events.cap.origin - o).abs() < 1e-6);
    assert!((a.events.span.folds.shown(ahead + 62.0) - ahead - 62.0).abs() < 1e-6);
    lane(&mut a, LaneInput::Idle(0));
    assert!(!a.events_idle_marks()[0].open && (a.events.span.folds.shown(ahead + 62.0) - ahead - 22.0).abs() < 1e-6);
    lane(&mut a, LaneInput::Hover(false));
    // The switch shows all of it.
    let _ = a.update(Message::Events(EventsMsg::Idle));
    assert!(a.events_idle_marks().is_empty() && a.events.prefs.idle);
}

#[test]
fn no_cycle_is_offered_while_the_lane_stands_still() {
    let mut a = hidden();
    let r = a.studio.action("bars", |s, k| s.set_bars(k, 4));
    a.report(r);
    play(&mut a, 0.0, 13.0);
    note(&mut a, 14.0);
    play(&mut a, 15.0, 16.75);
    let first = a.events.span.offered.expect("the round played through");
    // Into the next round, then nothing: it goes round again with the lane standing still.
    note(&mut a, 17.0);
    play(&mut a, 18.0, 49.0);
    assert_eq!(a.events.span.offered, Some(first), "the same as when it stopped");
    // Going on, what ended meanwhile is not offered either; the next round is.
    note(&mut a, 62.0);
    assert_eq!(a.events.span.offered, Some(first));
    play(&mut a, 63.0, 65.0);
    assert!(a.events.span.offered.is_some_and(|r| (r.from - first.from - 48.0).abs() < 1e-3), "{:?}", a.events.span.offered);
    // Let go, then a round begun and left: nothing comes up.
    let _ = a.update(Message::Escape);
    note(&mut a, 66.0);
    play(&mut a, 67.0, 100.0);
    assert!(a.events_sel().is_none(), "{:?}", a.events_sel());
}

#[test]
fn what_is_applied_is_the_same_with_idle_time_shown_or_hidden() {
    let rows = |idle: bool| {
        let mut a = rig();
        a.events.prefs.idle = idle;
        play(&mut a, 0.0, 1.0);
        move_chord_settings(&mut a);
        play(&mut a, 10.0, 28.0);
        note(&mut a, 29.0);
        play(&mut a, 30.0, 33.0);
        let r = a.events.span.offered.expect("offered");
        assert!((r.beats() - 32.0).abs() < 1e-6);
        assert_eq!(a.events_to_lane(r).beats() < 31.0, !idle, "shown shorter only");
        let _ = a.update(Message::Enter);
        a.projects.meta.matrix.rows.clone()
    };
    let shown = rows(true);
    assert!(!shown.is_empty());
    assert_eq!(format!("{shown:?}"), format!("{:?}", rows(false)));
}
