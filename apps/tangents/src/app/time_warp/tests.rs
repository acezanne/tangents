//! Time warp tabs: who has them, the shuffle, one row's own, what is heard live, bounced and
//! exported, the marks, how the curves are carried and saved, and that nothing is made again
//! while nothing changes. (Recording: `drum_record`, `roll_record`; MIDI: `unroll`.)

use crate::app::auto_strip::AutoMsg;
use crate::app::auto_strip::tests::{add, app, heard};
use crate::app::matrix::tests::{bounce, content, live, max_diff};
use crate::app::mixer::MixMsg;
use crate::app::{Message, Tangents};
use crate::model::auto_tabs::{self, TabId};
use crate::model::bars::BarStep;
use crate::model::matrix::{Target, What};
use crate::model::mix::Channel;
use crate::model::notes::NoteKey;
use crate::state::Focus;
use crate::ui::canvas::CanvasInput;
use soundcraft_engine::model::TrackId;

fn send(a: &mut Tangents, t: TrackId, m: AutoMsg) {
    let _ = a.update(Message::Autos(t.0, m));
}

/// A time warp on `t` with a shuffle of `percent`.
fn shuffled(a: &mut Tangents, t: TrackId, percent: f32) -> TabId {
    let id = add(a, t.0, "time warp");
    send(a, t, AutoMsg::ShuffleAmount(percent));
    send(a, t, AutoMsg::Shuffle);
    id
}

/// Drum row `name`'s own time warp, flat at `v`.
fn row_curve(a: &mut Tangents, t: TrackId, name: &str, v: f32) -> TabId {
    let target = a.auto_offers(t.0).into_iter().find(|o| o.param == "time warp" && o.thing == name).unwrap().target;
    send(a, t, AutoMsg::Add(target.clone()));
    let id = a.auto_chosen(t.0).unwrap();
    assert_eq!(id.target, target);
    flat(a, &id, v);
    id
}

fn flat(a: &mut Tangents, id: &TabId, v: f32) {
    let row = a.projects.meta.matrix.rows.iter().find(|r| r.targets.iter().any(|l| l.target == id.target)).unwrap().id;
    let curve = auto_tabs::curve_of(&a.projects.meta.matrix, row).unwrap();
    a.edit_matrix("flat", |m| m.curve_mut(curve).unwrap().strokes = auto_tabs::flat(v));
    let _ = a.update(Message::Scrolled);
}

fn onset(a: &Tangents, t: TrackId, pitch: u8, tick: i64) -> f64 {
    a.studio.groove(t).onset(Some(pitch), tick as f64)
}

fn close(got: f64, want: f64) {
    assert!((got - want).abs() < 0.05, "{got} for {want}");
}

#[test]
fn drums_rolls_and_canvas_instruments_are_offered_it_audio_tracks_are_not() {
    let mut a = app();
    let (canvas, roll, drums) = (a.studio.instruments()[0].track, a.studio.roll_tracks()[0].track, a.studio.base_drums);
    let of = |a: &Tangents, t: TrackId| a.auto_offers(t.0).into_iter().filter(|o| o.param == "time warp").count();
    assert_eq!((of(&a, canvas), of(&a, roll), of(&a, drums)), (1, 1, 1 + crate::model::drums::ROWS.len()));
    assert!(a.auto_tabs(drums.0).iter().all(|t| !matches!(t.id.target.what, What::TimeWarp { .. })), "none until added");
    let mut none = Vec::new();
    a.warp_offers(TrackId(u64::MAX), &mut none);
    assert!(none.is_empty(), "a track that is none of these");
    // Added, it is not offered again; taken away, nothing is warped.
    let id = shuffled(&mut a, drums, 66.0);
    assert_eq!(of(&a, drums), crate::model::drums::ROWS.len());
    assert!(a.studio.engine.warps.is_some());
    send(&mut a, drums, AutoMsg::Remove(id));
    assert!(a.studio.engine.warps.is_none());
    close(onset(&a, drums, 36, 240), 240.0);
}

#[test]
fn a_flat_curve_plays_the_very_same_samples() {
    let mut a = app();
    content(&mut a);
    let before = bounce(&a);
    let (synth, drums) = (a.studio.synth, a.studio.base_drums);
    add(&mut a, drums.0, "time warp");
    add(&mut a, synth.0, "time warp");
    row_curve(&mut a, drums, "sd", 0.5);
    assert!(a.studio.engine.warps.is_some());
    assert_eq!(before, bounce(&a), "bit for bit");
}

#[test]
fn a_shuffle_is_heard_the_same_live_and_bounced_and_undoes_in_one_step() {
    let mut a = app();
    content(&mut a);
    let straight = bounce(&a);
    let drums = a.studio.base_drums;
    // Off-beat 16ths of the closed hat.
    let hits: Vec<_> = (0..a.studio.bars() * 16).filter(|k| k % 2 == 1).map(|k| (7usize, k * 240, 200i64, 90u8, 0u8)).collect();
    a.studio.action("hats", |s, k| s.add_drum_hits(k, drums, &hits)).unwrap();
    let id = shuffled(&mut a, drums, 66.0);
    close(onset(&a, drums, 42, 240), 240.0 + 76.8);
    close(onset(&a, drums, 42, 480), 480.0);
    let warped = bounce(&a);
    assert!(max_diff(&straight, &warped) > 0.01);
    let frames = warped.len().min(120_000);
    let played = live(&mut a, frames, 256, |_, _, _| ());
    assert!(max_diff(&played, &warped[..frames]) < 1e-3, "live is what is bounced: {}", max_diff(&played, &warped[..frames]));
    let _ = a.update(Message::Undo);
    close(onset(&a, drums, 42, 240), 240.0);
    assert!((heard(&a, &id, 0.0625) - 0.5).abs() < 1e-3);
    let _ = a.update(Message::Redo);
    close(onset(&a, drums, 42, 240), 316.8);
}

#[test]
fn a_rows_own_curve_plays_instead_of_the_tracks_and_the_marks_say_where() {
    let mut a = app();
    let drums = a.studio.base_drums;
    let old = a.studio.drum_hits_of(drums);
    a.studio
        .action("hits", |s, k| {
            s.delete_drum_hits(k, drums, &old)
                .and_then(|()| s.add_drum_hits(k, drums, &[(0, 960, 200, 100, 0), (1, 960, 200, 100, 0), (2, 960, 200, 100, 0)]))
        })
        .unwrap();
    let _ = a.update(Message::Scrolled);
    assert!(a.hit_marks(drums).is_empty(), "nothing off the grid");
    let whole = add(&mut a, drums.0, "time warp");
    flat(&mut a, &whole, 1.0);
    let names = crate::model::drums::ROWS;
    row_curve(&mut a, drums, names[1], 0.0);
    row_curve(&mut a, drums, names[2], 0.5);
    let map = a.studio.drum_map_of(drums);
    let at = |r: usize| onset(&a, drums, map.note(r), 960);
    close(at(0), 1080.0);
    close(at(1), 840.0);
    close(at(2), 960.0);
    let mut marks: Vec<(usize, bool)> = a.hit_marks(drums).iter().map(|m| (m.0, m.2 > 0.0)).collect();
    marks.sort_unstable();
    assert_eq!(marks, vec![(0, true), (1, false)], "none for the row left on the grid");
    assert_eq!(a.studio.drum_hits_of(drums).iter().map(|h| h.1).collect::<Vec<_>>(), vec![960; 3], "the hits stay where they are");
}

#[test]
fn it_adds_to_the_toolbars_shuffle() {
    let mut a = app();
    let drums = a.studio.base_drums;
    a.studio.set_swing(0.5);
    let id = add(&mut a, drums.0, "time warp");
    flat(&mut a, &id, 0.75);
    close(onset(&a, drums, 42, 240), 240.0 + 60.0 + 60.0);
    close(onset(&a, drums, 42, 480), 480.0 + 60.0);
}

#[test]
fn copies_double_time_and_a_duplicated_track_carry_it() {
    let mut a = app();
    let roll = a.studio.roll_tracks()[0].track;
    a.edit_roll(roll);
    let bar = a.studio.ticks_per_bar();
    a.studio.action("note", |s, k| s.add_notes_with(k, &[(NoteKey { pitch: 57, start: 0, length: bar }, 100)])).unwrap();
    let id = shuffled(&mut a, roll, 75.0);
    // The first bar shuffled alone.
    let row = a.projects.meta.matrix.rows[0].id;
    let curve = auto_tabs::curve_of(&a.projects.meta.matrix, row).unwrap();
    a.edit_matrix("one bar", |m| m.curve_mut(curve).unwrap().strokes.truncate(1));
    let _ = a.update(Message::Scrolled);
    let late = |a: &Tangents, t: TrackId, b: i64| onset(a, t, 57, b * bar + 240) - (b * bar + 240) as f64;
    close(late(&a, roll, 0), 120.0);
    close(late(&a, roll, 1), 0.0);
    a.view.selection = a.studio.notes();
    a.view.focus = Focus::Roll;
    let _ = a.update(Message::Duplicate);
    close(late(&a, roll, 1), 120.0);
    close(late(&a, roll, 2), 0.0);
    let _ = a.update(Message::Undo);
    close(late(&a, roll, 1), 0.0);
    let _ = a.update(Message::Canvas(CanvasInput::Bars(BarStep::Double)));
    let half = a.studio.bars() / 2;
    close(late(&a, roll, half), 120.0);
    close(late(&a, roll, half + 1), 0.0);
    let _ = a.update(Message::Mix(MixMsg::DuplicateTrack(Channel::Roll(roll.0))));
    let copy = a.studio.roll_tracks().iter().map(|i| i.track).find(|t| *t != roll).unwrap();
    close(late(&a, copy, 0), 120.0);
    assert!(a.auto_tabs(copy.0).iter().any(|t| t.id.target == Target { track: copy.0, what: id.target.what.clone() }));
}

#[test]
fn it_is_saved_and_a_project_without_one_reads_as_before() {
    let (mut a, _d) = crate::app::sessions::tests::stored_app();
    let drums = a.studio.base_drums;
    let plain = serde_json::to_string(&a.projects.meta.matrix).unwrap();
    assert!(!plain.contains("time"), "nothing written without one");
    a.studio.set_swing(0.0);
    a.projects.meta.swing = 0.0;
    shuffled(&mut a, drums, 66.0);
    row_curve(&mut a, drums, "sd", 1.0);
    a.projects.save(&mut a.studio).unwrap();
    let store = a.projects.store.clone().unwrap();
    let (b, _) = crate::app::unroll::open_snapshot(&store, &a.projects.meta.id, None).unwrap();
    assert_eq!(b.projects.meta.matrix, a.projects.meta.matrix);
    let snare = b.studio.drum_map_of(drums).note(1);
    let mut b = b;
    b.warp_follow();
    close(onset(&b, drums, 42, 240), 316.8);
    close(onset(&b, drums, snare, 960), 1080.0);
}

#[test]
fn nothing_is_made_again_while_nothing_changes_and_the_grid_sets_the_scale() {
    let mut a = app();
    let drums = a.studio.base_drums;
    let id = add(&mut a, drums.0, "time warp");
    flat(&mut a, &id, 1.0);
    let made = a.warp.generation;
    for _ in 0..5 {
        let _ = a.update(Message::Tick(std::time::Instant::now()));
        let _ = a.update(Message::Scrolled);
    }
    assert_eq!(a.warp.generation, made);
    let half = a.warp_half(drums);
    close(onset(&a, drums, 36, 960), 960.0 + half);
    assert_eq!(a.warp_text(drums, 0.5), "on the grid");
    assert!(a.warp_text(drums, 1.0).ends_with("late") && a.warp_text(drums, 0.0).ends_with("early"));
}
