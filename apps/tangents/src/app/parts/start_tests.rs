//! The start of a part or loop (see the module notes of `app::parts`): the owner's project, its
//! repair on opening, the control for piano roll parts and audio loops, and what keeps it.

use super::tests::give_part;
use super::*;
use crate::app::Projects;
use crate::app::mixer::MixMsg;
use crate::app::roll::tests_support::app;
use crate::model::bars::BarStep;
use crate::model::mix::Channel;
use crate::model::notes::NoteKey;
use crate::model::project::Store;
use crate::model::settings::Part;
use crate::tempdir::TempDir;
use crate::ui::canvas::CanvasInput;
use soundcraft_engine::model::ClipId;
use std::path::Path;

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

fn clip_of(a: &Tangents, t: TrackId) -> ClipId {
    a.studio.roll_tracks().into_iter().find(|i| i.track == t).unwrap().clip
}

/// Track `t`'s part as the settings hold it, `f` applied (an undo step).
fn set_part(a: &mut Tangents, t: TrackId, f: impl FnOnce(&mut Part)) {
    let key = a.studio.gesture("part");
    let mark = a.new_mark();
    let mut all = a.projects.meta.tracks.clone();
    let mut s = settings::of(&all, t.0);
    f(s.part.as_mut().unwrap());
    settings::put(&mut all, t.0, s);
    a.projects.set_tracks(all);
    a.mark_settings(&key, mark).unwrap();
    a.studio.end_gesture();
    a.sync();
    a.apply_free_run();
}

/// Only the notes of `clip` with pitch `keep` are left (an undo step).
fn keep_only(a: &mut Tangents, clip: ClipId, keep: u8) {
    let gone: Vec<NoteKey> = a.studio.hand_notes_of(clip).into_iter().map(|n| n.0).filter(|n| n.pitch != keep).collect();
    a.studio.action("notes", |s, k| s.delete_hand_notes(k, clip, &gone)).unwrap();
    a.sync();
}

fn bounce(a: &mut Tangents, path: &Path) -> Vec<f32> {
    let mut job = a.studio.export_job(path, 2, 0.0, &[]).unwrap();
    while job.step(|| true).unwrap().is_none() {}
    crate::probe::read_wav_left(path).unwrap()
}

/// The bars (two passes of the arrangement, bounced) where `clip`'s notes are heard: what
/// differs from the same bounce with them gone.
fn heard(a: &mut Tangents, dir: &Path, clip: ClipId, bars: usize) -> Vec<bool> {
    let with = bounce(a, &dir.join("with.wav"));
    let notes: Vec<NoteKey> = a.studio.hand_notes_of(clip).into_iter().map(|n| n.0).collect();
    a.studio.action("notes", |s, k| s.delete_hand_notes(k, clip, &notes)).unwrap();
    let without = bounce(a, &dir.join("without.wav"));
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.hand_notes_of(clip).len(), notes.len());
    let n = usize::try_from(a.studio.samples_at(a.studio.ticks_per_bar())).unwrap();
    assert!(with.len() >= bars * n && without.len() >= bars * n);
    (0..bars)
        .map(|k| with[k * n..(k + 1) * n].iter().zip(&without[k * n..(k + 1) * n]).map(|(p, q)| (p - q).abs()).fold(0.0, f32::max) > 1e-3)
        .collect()
}

/// The app on the last project of `store`.
fn open(store: &Store) -> Tangents {
    let (studio, projects, _) = Projects::boot(Some(store.clone()));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a
}

/// The tangents file of `a`'s project on disk, as an older (or this) tangents wrote it.
fn write_version(a: &Tangents, version: u32) {
    let path = a.projects.store.as_ref().unwrap().root().join("projects").join(&a.projects.meta.id).join(crate::model::project::META_FILE);
    let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    v["version"] = version.into();
    std::fs::write(&path, v.to_string()).unwrap();
}

fn history(a: &Tangents) -> (usize, String) {
    let h = a.projects.history.as_ref().unwrap();
    h.flush();
    h.read(|t| (t.len(), t.head().and_then(|id| t.step(id)).map(|s| s.label.clone()).unwrap_or_default()))
}

/// The owner's project: a 16-bar piano roll part (4/4, 960 ticks a quarter) over a two-bar
/// arrangement at 120 bpm, anchored on song tick 5760 where its take began. From the top it
/// played its tail (bar 14.5 of 16) first; opened again it is repaired once (a step "opened"),
/// and then plays its beginning first, live and in a mixdown alike.
#[test]
fn the_owners_long_part_played_its_tail_first_and_opens_repaired() {
    let dir = TempDir::new("tangents-start-owner");
    let store = Store::new(dir.join("data"));
    let mut a = open(&store);
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    a.sync();
    let t = give_part(&mut a, 16);
    let (bar, clip) = (a.studio.ticks_per_bar(), clip_of(&a, t));
    assert_eq!((bar, a.studio.total_ticks()), (3840, 7680));
    keep_only(&mut a, clip, 60);
    set_part(&mut a, t, |p| p.anchor = 5760);
    assert_eq!(a.settings_of(t).part, Some(Part { len: 61_440, from: 0, window: 61_440, anchor: 5760 }), "the owner's");
    let w = a.free_run.part(t).unwrap();
    assert_eq!((w.anchor, w.free), (5760, true));
    assert_eq!((0 - w.anchor).rem_euclid(w.len), 55_680, "the top plays bar 14.5 of 16");
    assert_eq!(a.start_of(t), Some((55_680, 61_440)), "its start, read from the anchor");
    // Its first bar's note is heard 1.5 bars in, not at the top.
    assert_eq!(heard(&mut a, &dir, clip, 4), [false, true, false, false]);
    a.history_sync();
    a.projects.save(&mut a.studio).unwrap();
    let (steps, _) = history(&a);
    write_version(&a, 3);
    let id = a.projects.meta.id.clone();
    drop(a);

    let mut b = open(&store);
    assert_eq!(b.projects.meta.id, id);
    let part = b.settings_of(t).part.unwrap();
    assert_eq!((part.len, part.window, part.anchor, part.start()), (61_440, 61_440, 0, 0), "repaired: from its beginning");
    let live = b.free_run.part(t).unwrap();
    assert_eq!(live.anchor, 0);
    assert_eq!(b.studio.part_windows().into_iter().find(|w| w.0 == t).map(|w| w.1), Some(live), "a mixdown plays what the player does");
    assert_eq!(history(&b), (steps + 1, "opened".into()), "the repair is a step of the history");
    assert_eq!(heard(&mut b, &dir, clip, 4), [true, false, false, false], "its first bar first");
    assert_eq!(b.projects.meta.version, crate::model::project::VERSION);
    b.history_sync();
    let (now, head) = history(&b);
    assert_eq!(head, "opened");
    drop(b);
    // Opened again (the file not saved since): the same state, no step more.
    let c = open(&store);
    assert_eq!(c.settings_of(t).part.unwrap().anchor, 0);
    assert_eq!(history(&c), (now, "opened".into()), "repaired once");
}

/// Starts the repair leaves alone: a part as long as the arrangement or shorter (it repeats on
/// its bars where it was played), and any start in a file of this version (set by hand).
#[test]
fn intended_starts_are_kept_on_opening() {
    let dir = TempDir::new("tangents-start-kept");
    let store = Store::new(dir.join("data"));
    let mut a = open(&store);
    a.studio.action("bars", |s, k| s.set_bars(k, 4)).unwrap();
    a.sync();
    let bar = a.studio.ticks_per_bar();
    let short = give_part(&mut a, 2);
    let long = give_part(&mut a, 8);
    set_part(&mut a, short, |p| p.anchor = bar);
    set_part(&mut a, long, |p| p.anchor = bar);
    a.history_sync();
    a.projects.save(&mut a.studio).unwrap();
    write_version(&a, crate::model::project::VERSION);
    drop(a);
    let b = open(&store);
    assert_eq!((b.settings_of(short).part.unwrap().anchor, b.settings_of(long).part.unwrap().anchor), (bar, bar), "this version's: as set");
    assert_ne!(history(&b).1, "opened");
    write_version(&b, 3);
    drop(b);
    let c = open(&store);
    assert_eq!(c.settings_of(short).part.unwrap().anchor, bar, "shorter than the arrangement: where it was played");
    assert_eq!(c.settings_of(long).part.unwrap().anchor, 0, "longer, from an older tangents: repaired");
}

/// The start of a piano roll part: stepped by the snap or dragged by its flag, one undo step
/// each, heard at once (live and in a mixdown), kept when the window moves, saved.
#[test]
fn a_parts_start_steps_drags_undoes_and_is_heard() {
    let dir = TempDir::new("tangents-start-roll");
    let store = Store::new(dir.join("data"));
    let mut a = open(&store);
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    a.sync();
    let t = give_part(&mut a, 4);
    let (bar, clip) = (a.studio.ticks_per_bar(), clip_of(&a, t));
    let undo = a.studio.engine.undo_history().len();
    assert_eq!(a.start_of(t), Some((0, 4 * bar)));
    let _ = a.update(Message::Part(PartMsg::Start(t.0, -1)));
    assert_eq!(a.studio.engine.undo_history().len(), undo, "not before the beginning: nothing");
    let _ = a.update(Message::Part(PartMsg::Start(t.0, 1)));
    assert_eq!(a.start_of(t), Some((Q, 4 * bar)), "a quarter on (the part's snap)");
    assert_eq!(a.settings_of(t).part.unwrap().anchor, 4 * bar - Q);
    assert_eq!(a.free_run.part(t).unwrap().anchor, 4 * bar - Q, "heard at once");
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1);
    let _ = a.update(Message::Undo);
    assert_eq!(a.start_of(t), Some((0, 4 * bar)));
    assert_eq!(a.free_run.part(t).unwrap().anchor, 0);
    // The flag dragged a quarter of the part on: bar 2 (snapped); alt: where it is let go.
    for (to, free) in [(0.26, false), (0.26 + 1.0 / 64.0, true)] {
        for i in [PartInput::Press { grip: Grip::Flag, at: 0.0 }, PartInput::Drag { at: to, free }, PartInput::Release] {
            let _ = a.update(Message::Part(PartMsg::Input(t.0, i)));
        }
    }
    assert_eq!(a.start_of(t).unwrap().0, bar + (f64::from(0.26f32 + 1.0 / 64.0) * (4 * bar) as f64).round() as i64);
    let _ = a.update(Message::Undo);
    assert_eq!(a.start_of(t).unwrap().0, bar, "a drag, one step");
    assert_eq!(start_words(bar, bar, Q), "2.1");
    assert_eq!(start_words(bar + 2 * Q + Q / 2, bar, Q), "2.3.3");
    // Only bar 2's note: the arrangement's first bar now plays it (and its second, bar 3).
    keep_only(&mut a, clip, 61);
    assert_eq!(heard(&mut a, &dir, clip, 4), [true, false, false, false]);
    // The window moved: the start stays where it is in it; shorter than that, at its beginning.
    let key = a.studio.gesture("w");
    let mark = a.new_mark();
    a.set_window(&key, mark, t, (bar, 2 * bar)).unwrap();
    a.studio.end_gesture();
    assert_eq!(a.start_of(t), Some((bar, 2 * bar)));
    let key = a.studio.gesture("w");
    let mark = a.new_mark();
    a.set_window(&key, mark, t, (bar, bar)).unwrap();
    a.studio.end_gesture();
    assert_eq!(a.start_of(t), Some((0, bar)));
    let _ = a.update(Message::Undo);
    assert_eq!(a.start_of(t), Some((bar, 2 * bar)));
    // Saved and opened again: as it was.
    a.history_sync();
    a.projects.save(&mut a.studio).unwrap();
    drop(a);
    let b = open(&store);
    assert_eq!(b.start_of(t), Some((bar, 2 * bar)));
    assert_eq!(b.free_run.part(t).unwrap().anchor, bar);
}

/// An audio loop's start is its phase: the same control, heard at once (bar-locked, longer than
/// the arrangement; laid out in tiles, as long or shorter), undone in one step, repaired as a
/// piano roll part's is.
#[test]
fn an_audio_loops_start_is_its_phase() {
    let mut a = app();
    a.look_audio_part().unwrap();
    a.sync();
    let t = a.studio.audio_tracks()[0].track;
    let bar = a.studio.ticks_per_bar();
    assert_eq!(a.start_of(t), Some((0, 4 * bar)), "a four-bar loop over two bars");
    let locked = |a: &Tangents| a.studio.locked_loops().into_iter().find(|l| l.0 == t).map(|l| l.1);
    assert_eq!(locked(&a), Some(0));
    let _ = a.update(Message::Part(PartMsg::Start(t.0, 1)));
    assert_eq!(a.start_of(t), Some((Q, 4 * bar)));
    assert_eq!(a.settings_of(t).phase, Some(3.75), "its window begins three bars and three beats in");
    assert_eq!(locked(&a), Some(a.studio.samples_at(4 * bar - Q)));
    assert_eq!(a.free_run.locked(t), locked(&a), "heard at once");
    assert_eq!(a.loop_flags(t), Vec::<i64>::new(), "it begins anew past the first pass");
    let _ = a.update(Message::Undo);
    assert_eq!((a.start_of(t), a.settings_of(t).phase), (Some((0, 4 * bar)), None));
    // Its window the arrangement's length (bars 2 and 3): tiled, its start kept in the window.
    let key = a.studio.gesture("w");
    let mark = a.new_mark();
    a.set_start(&key, mark, t, 3 * bar).unwrap();
    a.set_window(&key, mark, t, (bar, 2 * bar)).unwrap();
    a.studio.end_gesture();
    a.sync();
    assert_eq!(a.start_of(t), Some((0, 2 * bar)), "past the new window's end: its beginning");
    let key = a.studio.gesture("s");
    let mark = a.new_mark();
    a.set_start(&key, mark, t, 2 * Q).unwrap();
    a.studio.end_gesture();
    a.sync();
    assert_eq!(a.start_of(t), Some((2 * Q, 2 * bar)));
    assert_eq!(a.loop_flags(t), vec![2 * bar - 2 * Q], "flagged where it begins anew");
    let tiles = a.audio_of(t).unwrap().clips.clone();
    assert_eq!(tiles.first(), Some(&(0, 2 * bar - 2 * Q)), "the arrangement starts in its window");
    // Repair: a long loop's phase from an older file goes; a tiled one's stays.
    let mut tracks = a.projects.meta.tracks.clone();
    assert!(!repair_long_starts(&a.studio, &mut tracks), "as long as the arrangement: kept");
    let s = settings::of(&tracks, t.0);
    settings::put(&mut tracks, t.0, settings::TrackSettings { window: None, phase: Some(1.0), ..s });
    assert!(repair_long_starts(&a.studio, &mut tracks));
    assert_eq!(settings::of(&tracks, t.0).phase, Some(0.0));
}

/// The bar steps, a copy of the track and the part's own window keep the start; a part longer
/// than the arrangement shows its passes from it.
#[test]
fn the_bar_steps_and_a_copy_keep_the_start() {
    let mut a = app();
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    a.sync();
    let t = give_part(&mut a, 4);
    let bar = a.studio.ticks_per_bar();
    let key = a.studio.gesture("s");
    let mark = a.new_mark();
    a.set_start(&key, mark, t, bar).unwrap();
    a.studio.end_gesture();
    a.edit_roll(t);
    assert_eq!(a.part_label(t), Some(("part bars 2–3 · pass 1 of 2".into(), true)));
    assert_eq!(a.notes.iter().map(|n| (n.start, n.pitch)).collect::<Vec<_>>(), vec![(0, 61), (bar, 62)], "the arrangement's top plays bar 2");
    let part = a.settings_of(t).part;
    for (step, bars) in [(BarStep::Double, 4), (BarStep::Halve, 2), (BarStep::Add, 3), (BarStep::Remove, 2)] {
        let _ = a.update(Message::Canvas(CanvasInput::Bars(step)));
        assert_eq!(a.studio.bars(), bars);
        assert_eq!(a.settings_of(t).part, part, "{step:?}: the part as it was");
        assert_eq!(a.start_of(t), Some((bar, 4 * bar)));
        assert_eq!(a.free_run.part(t).map(|w| (w.anchor, w.free)), Some((3 * bar, bars < 4)));
    }
    // Four bars over four: tiled from its start, the loop's beginning flagged on bar 4.
    let _ = a.update(Message::Canvas(CanvasInput::Bars(BarStep::Double)));
    assert_eq!(a.loop_flags(t), vec![3 * bar]);
    assert_eq!(a.part_label(t), Some(("part bars 1–4".into(), false)));
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Mix(MixMsg::DuplicateTrack(Channel::Roll(t.0))));
    let copy = a.studio.roll_tracks().into_iter().map(|i| i.track).find(|c| *c != t).unwrap();
    assert_eq!(a.start_of(copy), Some((bar, 4 * bar)), "the copy starts where its source does");
    assert_eq!(a.free_run.part(copy), a.free_run.part(t));
}
