use super::*;
use crate::app::Projects;
use crate::app::roll::tests_support::app;
use crate::model::project::Store;

/// A take of 6 bars from bar 0 over an arrangement of 2: one note a bar, pitch 60 + its bar,
/// half a bar long; and one from bar 1½ lasting a bar.
fn take(bar: i64) -> KeptTake {
    let mut notes: Vec<(i64, i64, u8, u8)> = (0..6).map(|b| (b * bar, bar / 2, 60 + b as u8, 90)).collect();
    notes.push((bar * 3 / 2, bar, 70, 90));
    KeptTake { notes, first_bar: 0, end_bar: 6, bars: 2, grown: 6, bar_ticks: bar, window: None, placed: Vec::new() }
}

/// An app with a piano roll instrument holding take `take` as recorded through (one undo step).
fn with_take(mut a: Tangents) -> (Tangents, TrackId) {
    let _ = a.update(Message::AddRollTrack);
    let t = a.studio.roll_tracks()[0].track;
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    let k = take(a.studio.ticks_per_bar());
    let key = a.studio.gesture("record");
    a.place_take(&key, t, k, None).unwrap();
    a.studio.end_gesture();
    a.sync();
    (a, t)
}

fn notes(a: &Tangents) -> Vec<(i64, u8, i64)> {
    let clip = a.studio.roll_tracks()[0].clip;
    let mut v: Vec<_> = a.studio.notes_of(clip).iter().map(|n| (n.start, n.pitch, n.length)).collect();
    v.sort_unstable();
    v
}

fn sorted(v: Vec<(NoteKey, u8)>) -> Vec<(i64, u8, i64)> {
    let mut v: Vec<_> = v.iter().map(|(n, _)| (n.start, n.pitch, n.length)).collect();
    v.sort_unstable();
    v
}

#[test]
fn a_window_takes_its_bars_where_they_fall_in_the_loop_cut_at_its_edges() {
    let bar = 3840;
    let k = take(bar);
    // Bars 3 and 4 of the take: bar 3 at bar 1 of the loop, bar 4 at bar 0.
    assert_eq!(sorted(window_notes(&k, 3)), [(0, 64, bar / 2), (bar, 63, bar / 2)]);
    // The note crossing the window's start (bar 1½ to 2½) is cut there: from bar 2, at 0.
    assert!(sorted(window_notes(&k, 2)).contains(&(0, 70, bar / 2)));
    // And at the window's end (bars 0 and 1: cut at bar 2).
    assert!(sorted(window_notes(&k, 0)).contains(&(bar * 3 / 2, 70, bar / 2)));
    // Centred where the overview is pressed, whole bars, inside the take.
    assert_eq!((window_at(&k, 0.0), window_at(&k, 0.5), window_at(&k, 1.0)), (0, 2, 4));
}

#[test]
fn a_long_take_plays_through_or_loops_a_window_and_switches_back() {
    let (mut a, t) = with_take(app());
    let bar = a.studio.ticks_per_bar();
    assert_eq!(a.studio.bars(), 6, "plays through: the arrangement holds it");
    assert_eq!(a.kept_take(t).map(|(k, on)| (k.window, on)), Some((None, true)));
    assert_eq!(notes(&a).len(), 7);
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::RollTake(TakeMsg::Through(t.0, false)));
    assert_eq!(a.studio.bars(), 2, "a loop: the arrangement keeps its length");
    assert_eq!(notes(&a), [(0, 60, bar / 2), (bar, 61, bar / 2), (bar * 3 / 2, 70, bar / 2)]);
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1);
    // A bar later.
    let _ = a.update(Message::RollTake(TakeMsg::Step(t.0, true)));
    assert_eq!(a.kept_take(t).unwrap().0.window, Some(1));
    assert_eq!(notes(&a), [(0, 62, bar / 2), (bar, 61, bar / 2), (bar * 3 / 2, 70, bar / 2)]);
    // Back to playing through: all of it again.
    let _ = a.update(Message::RollTake(TakeMsg::Through(t.0, true)));
    assert_eq!((a.studio.bars(), notes(&a).len()), (6, 7));
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!((a.studio.bars(), a.kept_take(t).unwrap().0.window), (2, Some(0)), "each change one undo step");
}

#[test]
fn a_drag_of_the_window_is_one_undo_step() {
    let (mut a, t) = with_take(app());
    let _ = a.update(Message::RollTake(TakeMsg::Through(t.0, false)));
    let undo = a.studio.engine.undo_history().len();
    for f in [0.1, 0.4, 0.6, 0.95] {
        let _ = a.update(Message::RollTake(TakeMsg::Drag(t.0, f)));
    }
    let _ = a.update(Message::RollTake(TakeMsg::Release(t.0)));
    assert_eq!(a.kept_take(t).unwrap().0.window, Some(4));
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "the whole drag");
    let _ = a.update(Message::Undo);
    assert_eq!(a.kept_take(t).unwrap().0.window, Some(0));
    assert_eq!(a.studio.bars(), 2);
}

#[test]
fn editing_its_notes_by_hand_lets_the_take_go_until_undone() {
    let (mut a, t) = with_take(app());
    let _ = a.update(Message::RollTake(TakeMsg::Through(t.0, false)));
    let clip = a.studio.roll_tracks()[0].clip;
    let one = a.studio.notes_of(clip)[0];
    a.studio.action("delete", |s, k| s.delete_hand_notes(k, clip, &[one])).unwrap();
    a.sync();
    assert_eq!(a.kept_take(t).map(|(_, on)| on), Some(false), "take edited");
    // It no longer chooses: a step changes nothing.
    let before = notes(&a);
    let _ = a.update(Message::RollTake(TakeMsg::Step(t.0, true)));
    assert_eq!(notes(&a), before);
    let _ = a.update(Message::Undo);
    assert_eq!(a.kept_take(t).map(|(_, on)| on), Some(true), "undoing the edit brings it back");
    // A note added beside them leaves it be, and stays when the window moves.
    let extra = (NoteKey { pitch: 40, start: 0, length: 10 }, 90);
    a.studio.action("add", |s, k| s.add_hand_notes(k, clip, &[extra])).unwrap();
    a.sync();
    assert_eq!(a.kept_take(t).map(|(_, on)| on), Some(true));
    let _ = a.update(Message::RollTake(TakeMsg::Step(t.0, true)));
    assert!(notes(&a).contains(&(0, 40, 10)), "the hand's note stays");
}

#[test]
fn the_take_is_kept_with_the_project_and_its_history() {
    let dir = crate::tempdir::TempDir::new("tangents-take");
    let store = Store::new(dir.to_path_buf());
    let boot = || {
        let (studio, projects, _) = Projects::boot(Some(store.clone()));
        Tangents::with(studio, projects)
    };
    {
        let (mut a, t) = with_take(boot());
        a.history_sync();
        let _ = a.update(Message::RollTake(TakeMsg::Through(t.0, false)));
        a.history_sync();
        let _ = a.update(Message::RollTake(TakeMsg::Step(t.0, true)));
        a.history_sync();
        a.projects.save(&mut a.studio).unwrap();
        drop(a);
    }
    let mut a = boot();
    let t = a.studio.roll_tracks()[0].track;
    assert_eq!(a.kept_take(t).map(|(k, on)| (k.window, on)), Some((Some(1), true)), "reopened as it was");
    assert_eq!(a.studio.bars(), 2);
    // Back through the history, past the restart.
    let _ = a.update(Message::Undo);
    assert_eq!(a.kept_take(t).unwrap().0.window, Some(0));
    let _ = a.update(Message::Undo);
    assert_eq!((a.kept_take(t).unwrap().0.window, a.studio.bars()), (None, 6));
    drop(a);
    drop(dir);
}
