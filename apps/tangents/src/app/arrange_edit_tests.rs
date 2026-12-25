//! The arrangement view's edits against a session unrolled for the purpose (twelve passes of
//! the new project's loop: see `look_session_unrolled`): what the view shows, what the
//! arrangement plays, what is kept, and that the project is never touched.

use super::*;
use crate::app::mixer::MixMsg;
use crate::model::mix::Channel;
use soundcraft_engine::model::TrackId;

fn send(a: &mut Tangents, m: ArrMsg) {
    let _ = a.update(Message::Sess(SessMsg::Arr(m)));
}

/// An app with a session unrolled and its arrangement view open.
fn opened() -> (Tangents, crate::tempdir::TempDir) {
    let (mut a, d) = super::super::sessions::tests::stored_app();
    assert!(a.look_session_unrolled(), "a session, unrolled");
    send(&mut a, ArrMsg::Open);
    assert!(a.arr_live(), "the view, its arrangement live");
    (a, d)
}

fn view(a: &Tangents) -> &ArrView {
    a.sess.arr.as_ref().unwrap()
}

/// The row named `name`: its track.
fn row(a: &Tangents, name: &str) -> u64 {
    view(a).rows.iter().find(|r| r.name == name).map(|r| r.id).unwrap()
}

/// A row's blocks: clip, start, length.
fn blocks(a: &Tangents, track: u64) -> Vec<(u64, i64, i64)> {
    view(a).rows.iter().find(|r| r.id == track).unwrap().blocks.iter().map(|b| (b.id, b.start, b.len)).collect()
}

fn arranged(a: &Tangents) -> Arc<Session> {
    Scoped::alt(&a.studio).unwrap().engine.session_arc()
}

/// How loud the arrangement plays `frames` frames from `from` (the sum of its samples' squares).
fn loud(a: &mut Tangents, from: i64, frames: i64) -> f64 {
    let driver = Arc::clone(&view(a).live.as_ref().unwrap().driver);
    let player = Scoped::alt(&a.player).unwrap();
    player.play(from, None, None);
    let mut sum = 0.0;
    for _ in 0..frames / 256 {
        sum += driver.lock().unwrap().render(256).iter().map(|x| f64::from(*x).powi(2)).sum::<f64>();
    }
    player.stop();
    let _ = driver.lock().unwrap().render(256);
    sum
}

#[test]
fn blocks_are_dragged_lengthened_shortened_split_and_removed_and_a_drag_is_one_undo_step() {
    let (mut a, _d) = opened();
    let project = Scoped::main(&a.studio).engine.session_arc();
    let (synth, drums) = (row(&a, "synth"), row(&a, "drums"));
    let was = blocks(&a, drums);
    let frames = i64::try_from(view(&a).session.frames).unwrap();
    let rate = f64::from(view(&a).session.rate);
    assert_eq!(was.len(), 12, "a block a pass");
    let (pass, len) = (was[2].1, was[2].2);
    let before = loud(&mut a, pass, len);
    assert!(before > 0.0, "the pass sounds");

    // Removed: the block picked, with delete. Both tracks' third pass gone: it is silent there.
    for t in [synth, drums] {
        let clip = blocks(&a, t)[2].0;
        send(&mut a, ArrMsg::Select(Some(clip)));
        assert_eq!((view(&a).selected, view(&a).row), (Some(clip), Some(t)), "picked, its track with it");
        let _ = a.update(Message::DeleteSelection);
        assert!(blocks(&a, t).iter().all(|b| b.0 != clip) && blocks(&a, t).len() == 11 && view(&a).selected.is_none());
    }
    let after = loud(&mut a, pass + len / 4, len / 2);
    assert!(after < before * 0.25, "next to nothing plays where the blocks were: {after} of {before}");

    // Dragged: into the gap, in two moves of the pointer; one undo step brings it back.
    let (clip, start, _) = was[3];
    send(&mut a, ArrMsg::Edit(Edit::Move { clip, to: start - len / 4 }, false));
    send(&mut a, ArrMsg::Edit(Edit::Move { clip, to: start - len / 2 }, false));
    send(&mut a, ArrMsg::EditEnd);
    let at = |a: &Tangents| blocks(a, drums).iter().find(|b| b.0 == clip).map(|b| (b.1, b.2));
    assert_eq!(at(&a), Some((start - len / 2, len)), "moved, as long as it was");
    assert!(loud(&mut a, pass + len / 2, len / 2) > after * 2.0, "and heard there");
    let _ = a.update(Message::Undo);
    assert_eq!(at(&a), Some((start, len)), "the drag undone in one step");
    let _ = a.update(Message::Redo);
    assert_eq!(at(&a), Some((start - len / 2, len)));

    // Shortened and lengthened by its edges; never past the recording's end.
    let (clip, start, _) = was[0];
    send(&mut a, ArrMsg::Edit(Edit::Trim { clip, start: None, end: Some(start + len / 2) }, true));
    assert_eq!(blocks(&a, drums)[0], (clip, start, len / 2), "shortened from its end");
    send(&mut a, ArrMsg::Edit(Edit::Trim { clip, start: Some(start + len / 4), end: None }, true));
    assert_eq!(blocks(&a, drums)[0], (clip, start + len / 4, len / 4), "and from its start: its end stays");
    send(&mut a, ArrMsg::Edit(Edit::Trim { clip, start: None, end: Some(start + len) }, true));
    assert_eq!(blocks(&a, drums)[0].2, len * 3 / 4, "lengthened again");
    let last = *was.last().unwrap();
    send(&mut a, ArrMsg::Edit(Edit::Move { clip: last.0, to: frames * 2 }, true));
    send(&mut a, ArrMsg::Edit(Edit::Trim { clip: last.0, start: None, end: Some(frames * 2) }, true));
    let b = *blocks(&a, drums).last().unwrap();
    assert!(b.0 == last.0 && b.1 + b.2 <= frames, "kept inside the recording");

    // Split: at the playhead, the block picked; two blocks where one was.
    let (clip, start, _) = was[6];
    send(&mut a, ArrMsg::Select(Some(clip)));
    let n = blocks(&a, drums).len();
    send(&mut a, ArrMsg::Seek((start + len / 2) as f64 / rate));
    send(&mut a, ArrMsg::SeekEnd);
    send(&mut a, ArrMsg::Split);
    let now = blocks(&a, drums);
    let halves: Vec<_> = now.iter().filter(|b| b.1 >= start && b.1 < start + len).collect();
    assert_eq!((now.len(), halves.len()), (n + 1, 2));
    assert!(halves[0].1 == start && halves[0].1 + halves[0].2 == halves[1].1 && halves[1].1 + halves[1].2 == start + len, "two halves of the one");
    assert!((halves[1].1 - (start + len / 2)).abs() <= 2, "cut at the playhead");
    // Where there is no block to cut, nothing happens.
    send(&mut a, ArrMsg::Seek(pass as f64 / rate + 0.01));
    send(&mut a, ArrMsg::SeekEnd);
    send(&mut a, ArrMsg::Row(synth));
    send(&mut a, ArrMsg::Split);
    assert_eq!(blocks(&a, synth).len(), 11);

    // The keys: a block picked moves by a step of the grid; none picked, the playhead does.
    let (clip, start, _) = blocks(&a, drums)[1];
    send(&mut a, ArrMsg::Select(Some(clip)));
    send(&mut a, ArrMsg::Edit(Edit::Trim { clip, start: None, end: Some(start + len / 2) }, true));
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 1, beats: 0, semitones: 0 }));
    let moved = blocks(&a, drums).iter().find(|b| b.0 == clip).unwrap().1;
    assert!(moved > start && moved < start + len, "a grid step later: {moved}");
    let _ = a.update(Message::Escape);
    assert!(view(&a).selected.is_none() && a.sess.arr.is_some(), "escape lets go of the block first");
    let head = view(&a).head();
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: -1, beats: 0, semitones: 0 }));
    assert!(view(&a).head() < head, "the playhead a step back");
    send(&mut a, ArrMsg::Row(synth));
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 0, semitones: -1 }));
    assert_eq!(view(&a).row, Some(drums), "down: the next track");

    // None of it reached the project.
    assert!(Arc::ptr_eq(&project, &Scoped::main(&a.studio).engine.session_arc()), "the project is as it was");
}

#[test]
fn a_lanes_points_are_set_dragged_removed_and_drawn_over_and_the_lane_plays() {
    let (mut a, _d) = opened();
    let (synth, drums) = (row(&a, "synth"), row(&a, "drums"));
    let pts = |a: &Tangents, t: u64, p: &AutoParam| -> Vec<(i64, f32)> {
        view(a).rows.iter().find(|r| r.id == t).unwrap().lanes.iter().find(|l| l.param == *p).map(|l| l.pts.clone()).unwrap_or_default()
    };
    let pan = AutoParam::Pan(0);
    assert!(pts(&a, drums, &pan).is_empty(), "volume, pan and mute are there to write, written or not");
    assert_eq!(view(&a).rows.iter().find(|r| r.id == drums).unwrap().lanes.iter().filter(|l| l.param == pan).count(), 1);

    // A point set, dragged (time and value) as one step, another removed.
    let p = |at: i64, value: f32, was: Option<i64>| Edit::Point { track: drums, param: AutoParam::Pan(0), at, value, was };
    send(&mut a, ArrMsg::Edit(p(48_000, -0.5, None), false));
    send(&mut a, ArrMsg::Edit(p(60_000, 0.25, Some(48_000)), false));
    send(&mut a, ArrMsg::Edit(p(72_000, 0.5, Some(60_000)), false));
    send(&mut a, ArrMsg::EditEnd);
    assert_eq!(pts(&a, drums, &pan), [(72_000, 0.5)], "the one point, where it was let go");
    assert!(arranged(&a).track(TrackId(drums)).unwrap().mixer.automation_mode.reads(), "a written track reads its lanes");
    let _ = a.update(Message::Undo);
    assert!(pts(&a, drums, &pan).is_empty(), "set and dragged: one step");
    let _ = a.update(Message::Redo);
    for (at, v) in [(24_000, -1.0), (96_000, 1.0), (120_000, 0.0), (144_000, -0.25)] {
        send(&mut a, ArrMsg::Edit(p(at, v, None), true));
    }
    send(&mut a, ArrMsg::Edit(Edit::PointGone { track: drums, param: pan.clone(), at: 96_000 }, true));
    assert_eq!(pts(&a, drums, &pan).iter().map(|x| x.0).collect::<Vec<_>>(), [24_000, 72_000, 120_000, 144_000]);

    // The pencil: what it passes over is replaced by what it draws, either way.
    let d = |from: Option<i64>, at: i64, value: f32| Edit::Draw { track: drums, param: AutoParam::Pan(0), from, at, value };
    send(&mut a, ArrMsg::Edit(d(None, 50_000, 0.1), false));
    send(&mut a, ArrMsg::Edit(d(Some(50_000), 90_000, 0.2), false));
    send(&mut a, ArrMsg::Edit(d(Some(90_000), 130_000, 0.3), false));
    send(&mut a, ArrMsg::EditEnd);
    assert_eq!(pts(&a, drums, &pan), [(24_000, -1.0), (50_000, 0.1), (90_000, 0.2), (130_000, 0.3), (144_000, -0.25)]);
    send(&mut a, ArrMsg::Edit(d(None, 140_000, 0.0), false));
    send(&mut a, ArrMsg::Edit(d(Some(140_000), 40_000, 0.0), false));
    send(&mut a, ArrMsg::EditEnd);
    assert_eq!(pts(&a, drums, &pan), [(24_000, -1.0), (40_000, 0.0), (140_000, 0.0), (144_000, -0.25)], "drawn leftwards too");

    // A lane written is heard: both tracks muted over a pass.
    let (pass, len) = (blocks(&a, drums)[1].1, blocks(&a, drums)[1].2);
    let before = loud(&mut a, pass + len / 4, len / 2);
    for t in [synth, drums] {
        for (at, value) in [(pass, 1.0), (pass + len, 0.0)] {
            send(&mut a, ArrMsg::Edit(Edit::Point { track: t, param: AutoParam::Mute, at, value, was: None }, true));
        }
    }
    let after = loud(&mut a, pass + len / 4, len / 2);
    assert!(before > 0.0 && after < before * 0.25, "muted by its lane: {after} of {before}");
}

#[test]
fn the_panel_mixes_the_arrangement_alone_and_what_was_edited_is_kept() {
    let (mut a, _d) = opened();
    let project = Scoped::main(&a.studio).engine.session_arc();
    let drums = row(&a, "drums");
    let inner = |a: &mut Tangents, m: Message| send(a, ArrMsg::Inner(Box::new(m)));
    let muted = |s: &Session| s.track(TrackId(drums)).unwrap().mixer.mute;

    // A track picked is the one inspected; the mixer's own messages reach the arrangement.
    send(&mut a, ArrMsg::Row(drums));
    assert_eq!(view(&a).live.as_ref().unwrap().tab, Channel::Drums);
    inner(&mut a, Message::Mix(MixMsg::Mute(Channel::Drums)));
    assert!(muted(&arranged(&a)) && !muted(&project), "the arrangement's drums, not the project's");
    inner(&mut a, Message::Mix(MixMsg::AddFx("eq_1band".into())));
    let effects = |s: &Session| s.track(TrackId(drums)).unwrap().mixer.inserts.iter().flatten().count();
    assert_eq!(effects(&arranged(&a)), effects(&project) + 1, "an effect on the track inspected");
    // What belongs to the loop goes nowhere.
    let tracks = arranged(&a).tracks.len();
    for m in [Message::AddDrumTrack, Message::AddRollTrack, Message::Mix(MixMsg::RemoveTrack(Channel::Drums)), Message::ToggleOverrides] {
        inner(&mut a, m);
    }
    assert_eq!(arranged(&a).tracks.len(), tracks);
    assert!(Arc::ptr_eq(&project, &Scoped::main(&a.studio).engine.session_arc()), "the project is as it was");

    // An edit too, then back to the page: kept in the session's folder, said to be edited.
    let clip = blocks(&a, drums)[4].0;
    send(&mut a, ArrMsg::Select(Some(clip)));
    send(&mut a, ArrMsg::Delete);
    let dir = view(&a).dir.clone();
    assert!(view(&a).meta.edited.is_none());
    let _ = a.update(Message::Escape);
    assert!(a.sess.arr.is_none() && a.sess.page.is_some() && !a.arr_live(), "back on the page");
    let (kept, meta) = crate::app::arrangement::load(&dir).unwrap();
    assert!(muted(&kept) && kept.track(TrackId(drums)).unwrap().clips().len() == 11 && effects(&kept) == effects(&project) + 1);
    assert!(meta.edited.is_some() && meta.tracks.iter().any(|t| t.id == drums && t.clips == 11));
    assert!(a.sess.page.as_ref().unwrap().arrangement.as_ref().is_some_and(|m| m.edited.is_some()), "the page knows");
    assert!(meta.comparison_text().is_some_and(|t| t.starts_with("edited")), "no longer compared with the recording");

    // Open again: as it was left, with nothing to undo (its steps lived with the view).
    send(&mut a, ArrMsg::Open);
    assert!(a.arr_live() && blocks(&a, drums).len() == 11 && muted(&arranged(&a)) && !a.arr_can_undo(true));
    // Its export is of the arrangement as edited: the mixdown's drums are silent.
    let out = dir.join("mix.wav");
    crate::app::arrangement::export(&dir, &out, &mut |_, _| true).unwrap();
    let (_, with) = un::read_wav(&out).unwrap();
    inner(&mut a, Message::Mix(MixMsg::Mute(Channel::Drums)));
    a.arr_save_now();
    let out = dir.join("mix2.wav");
    crate::app::arrangement::export(&dir, &out, &mut |_, _| true).unwrap();
    let (_, without) = un::read_wav(&out).unwrap();
    let sum = |x: &[f32]| x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
    assert!(sum(&without) > sum(&with) * 1.05, "unmuted in the panel, written, louder in the export");
}
