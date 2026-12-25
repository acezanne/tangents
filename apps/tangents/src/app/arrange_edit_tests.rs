//! The arrangement view against a session unrolled for the purpose (twelve passes of the new
//! project's loop: see `look_session_unrolled`): its edits, its transport, loop area, zoom, colours
//! and tempo; what the view shows, what the arrangement plays, what is kept, and that the
//! project is never touched.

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

/// The view's canvas, this wide, at (20, 30).
const W: f32 = 1000.0;

/// A mouse or wheel event on the view's canvas with the pointer at `at` in it, and what it sends.
fn on_lanes(a: &Tangents, state: &mut Press, e: iced::Event, at: Point) -> Option<ArrMsg> {
    use canvas::Program as _;
    let v = view(a);
    let lanes = Lanes { v, head: v.head(), by_note: false };
    let b = Rectangle::new(Point::new(20.0, 30.0), Size::new(W, 400.0));
    match lanes.update(state, &e, b, mouse::Cursor::Available(Point::new(b.x + at.x, b.y + at.y)))?.into_inner().0? {
        Message::Sess(SessMsg::Arr(m)) => Some(m),
        _ => None,
    }
}

/// The toolbar over the view: what it leaves out, whether it shows playing and looping, and
/// whether "to the start" is on.
fn bar(a: &Tangents) -> (Option<crate::ui::toolbar::Lean>, bool, bool, bool) {
    let t = a.toolbar_at(1440.0);
    (t.lean, t.playing, t.looping, t.can_jump)
}

/// The output takes what plays, as a device would, until `done` says so (false: ten seconds
/// passed first).
fn hear(a: &Tangents, mut done: impl FnMut(&Tangents) -> bool) -> bool {
    let listen = Arc::clone(&a.sess.listen);
    let until = Instant::now() + std::time::Duration::from_secs(10);
    let mut out = [0.0f32; 1024];
    while Instant::now() < until {
        listen.mix_into(&mut out, 2);
        if done(a) {
            return true;
        }
        std::thread::yield_now();
    }
    false
}

#[test]
fn a_drag_in_the_ruler_sets_the_loop_area_and_the_toolbars_buttons_play_round_it() {
    let (mut a, _d) = opened();
    let (frames, rate) = (view(&a).session.frames, f64::from(view(&a).session.rate));
    // (All of it is in view: the frame under an x.)
    let at = |x: f32| f64::from(x - HEAD_W) / f64::from(W - HEAD_W) * frames as f64;
    let press = || iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let up = || iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    let moved = |x: f32| iced::Event::Mouse(mouse::Event::CursorMoved { position: Point::new(x, 0.0) });
    let y = RULER_H / 2.0;
    let mut st = Press::default();
    assert_eq!(bar(&a), (Some(crate::ui::toolbar::Lean::Arrangement), false, false, true));

    // A click in the ruler puts the playhead there when it is let go.
    assert!(on_lanes(&a, &mut st, press(), Point::new(600.0, y)).is_none());
    let m = on_lanes(&a, &mut st, up(), Point::new(600.0, y)).unwrap();
    assert!(matches!(m, ArrMsg::Place(_)), "{m:?}");
    send(&mut a, m);
    assert!((view(&a).head() as f64 - at(600.0)).abs() < rate / 50.0 && view(&a).lap.area.is_none());

    // A drag makes the area, on the grid, and switches the loop on.
    assert!(on_lanes(&a, &mut st, press(), Point::new(400.0, y)).is_none());
    let m = on_lanes(&a, &mut st, moved(700.0), Point::new(700.0, y)).unwrap();
    let ArrMsg::Loop(Some((from, to))) = m else { panic!("{m:?}") };
    let unit = view(&a).grid(f64::from(W - HEAD_W) / view(&a).span).unsigned_abs();
    assert!(from < to && from % unit == 0 && to % unit == 0, "{from} to {to} on {unit}");
    assert!((from as f64 - at(400.0)).abs() <= unit as f64 && (to as f64 - at(700.0)).abs() <= unit as f64);
    send(&mut a, m);
    let m = on_lanes(&a, &mut st, up(), Point::new(700.0, y)).unwrap();
    assert!(matches!(m, ArrMsg::LoopEnd), "{m:?}");
    send(&mut a, m);
    assert_eq!((view(&a).lap.on, view(&a).lap.area), (true, Some((from, to))));

    // The toolbar's play is the view's: from just before the area's end, it goes round it.
    let secs = |f: u64| f as f64 / rate;
    send(&mut a, ArrMsg::Place(secs(to) - 0.2));
    let _ = a.update(Message::TogglePlay);
    assert!(view(&a).listening.is_some() && bar(&a).1 && bar(&a).2 && !Scoped::main(&a.player).is_playing());
    let (mut last, mut most) = (view(&a).head(), 0);
    let round = hear(&a, |a| {
        let now = view(a).head();
        most = most.max(now);
        let back = now < last;
        last = now;
        back
    });
    assert!(round && most <= to && (from..to).contains(&last), "round it: {last} after {most} in {from}..{to}");
    let playing = Scoped::alt(&a.player).unwrap().position();
    assert!((i64::try_from(from).unwrap()..=i64::try_from(to).unwrap()).contains(&playing), "what plays is in it too: {playing}");

    // The loop switched off: on to the area's end, and there it stops, the playhead at its start.
    send(&mut a, ArrMsg::Place(secs(to) - 0.2));
    let _ = a.update(Message::ToggleLoop);
    assert!(!view(&a).lap.on && view(&a).listening.is_some() && !bar(&a).2, "it plays on");
    let mut most = 0;
    assert!(hear(&a, |a| {
        most = most.max(view(a).head());
        view(a).listening.as_ref().is_some_and(Listening::finished)
    }));
    let _ = a.update(Message::Tick(Instant::now()));
    assert!(view(&a).listening.is_none() && most <= to && view(&a).head() == from, "ended at {most} of {from}..{to}");
    assert!(!bar(&a).1);

    // "To the start" is the area's start.
    send(&mut a, ArrMsg::Place(secs(to) + 1.0));
    assert!(view(&a).head() > to);
    let _ = a.update(Message::ToStart);
    assert_eq!(view(&a).head(), from);

    // A double-click on the area clears it, and the switch with it.
    let mid = (HEAD_W + (W - HEAD_W) * ((from + to) / 2) as f32 / frames as f32).round();
    assert!(on_lanes(&a, &mut st, press(), Point::new(mid, y)).is_none());
    let m = on_lanes(&a, &mut st, up(), Point::new(mid, y)).unwrap();
    send(&mut a, m);
    let m = on_lanes(&a, &mut st, press(), Point::new(mid, y)).unwrap();
    assert!(matches!(m, ArrMsg::Loop(None)), "{m:?}");
    send(&mut a, m);
    assert_eq!(view(&a).lap, Loop::default());
}

#[test]
fn cmd_or_ctrl_and_the_wheel_zoom_about_the_pointer_and_the_wheel_alone_scrolls() {
    let (mut a, _d) = opened();
    let wheel = |y| iced::Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Lines { x: 0.0, y } });
    let at = Point::new(700.0, 120.0);
    let under = |a: &Tangents| Lanes { v: view(a), head: 0, by_note: false }.secs_at(at.x, W);
    assert!(matches!(on_lanes(&a, &mut Press::default(), wheel(1.0), at), Some(ArrMsg::Scroll(_))), "the wheel alone scrolls");
    for mods in [keyboard::Modifiers::COMMAND, keyboard::Modifiers::CTRL] {
        let mut st = Press { mods, ..Press::default() };
        let (was, span) = (under(&a), view(&a).span);
        // Up: in. The time under the pointer stays under it.
        let m = on_lanes(&a, &mut st, wheel(1.0), at).unwrap();
        assert!(matches!(m, ArrMsg::ZoomAt(..)), "{m:?}");
        send(&mut a, m);
        let closer = view(&a).span;
        assert!(closer < span && (under(&a) - was).abs() < span / 1000.0, "{span} to {closer}, {was} to {}", under(&a));
        // Down: out again.
        let m = on_lanes(&a, &mut st, wheel(-1.0), at).unwrap();
        send(&mut a, m);
        assert!(view(&a).span > closer && (under(&a) - was).abs() < span / 1000.0);
        send(&mut a, ArrMsg::Fit);
    }
}

#[test]
fn rows_are_in_the_colours_of_their_channels_in_the_project() {
    let (mut a, _d) = opened();
    let (synth, drums) = (row(&a, "synth"), row(&a, "drums"));
    let colour = |a: &Tangents, t: u64| view(a).rows.iter().find(|r| r.id == t).unwrap().color;
    let (was, beside) = (colour(&a, synth), colour(&a, drums));
    assert_ne!(was, beside, "each its own");
    // The panel on the arrangement says the same colour.
    assert_eq!(was, theme::track_ink(a.track_color(TrackId(synth))));
    // One picked in the project is the row's when the arrangement is opened next.
    let _ = a.update(Message::Escape);
    assert!(!a.arr_live());
    a.projects.set_color(synth, Some("#12c48b".into()));
    let picked = theme::track_ink(a.track_color(TrackId(synth)));
    assert_ne!(picked, was);
    send(&mut a, ArrMsg::Open);
    assert_eq!((colour(&a, synth), colour(&a, drums)), (picked, beside));
}

#[test]
fn the_toolbars_tempo_is_the_arrangements_and_its_blocks_and_lanes_follow() {
    let (mut a, _d) = opened();
    let project = Scoped::main(&a.studio).engine.session_arc();
    let (synth, drums) = (row(&a, "synth"), row(&a, "drums"));
    let lane = |a: &Tangents| view(a).rows.iter().find(|r| r.id == synth).unwrap().lanes[0].pts.clone();
    let param = view(&a).rows.iter().find(|r| r.id == synth).unwrap().lanes[0].param.clone();
    let (frames, was, bpm) = (view(&a).session.frames, blocks(&a, drums), a.arr_bpm());
    let point = was[3].1 + was[3].2 / 2;
    send(&mut a, ArrMsg::Edit(Edit::Point { track: synth, param, at: point, value: 0.25, was: None }, true));
    let points = lane(&a);
    assert!(points.iter().any(|p| p.0 == point));
    let notes = |a: &Tangents| -> Vec<usize> {
        let s = arranged(a);
        s.track(TrackId(drums))
            .unwrap()
            .clips()
            .iter()
            .map(|c| if let ClipContent::Midi { sequence } = &c.content { sequence.notes.len() } else { 0 })
            .collect()
    };
    let played = notes(&a);
    let before = loud(&mut a, was[2].1, was[2].2);

    // Typed in the toolbar: half the tempo. Everything is twice as far along and twice as long.
    let slow = super::super::fmt_bpm(bpm / 2.0);
    let _ = a.update(Message::TempoInput(slow.clone()));
    let _ = a.update(Message::TempoDone);
    assert!((a.arr_bpm() - bpm / 2.0).abs() < 1e-6 && (view(&a).session.bpm - bpm / 2.0).abs() < 1e-6 && a.tempo_text == slow);
    assert_eq!(view(&a).session.frames, frames * 2, "as many bars, twice as long");
    let now = blocks(&a, drums);
    assert_eq!(now.iter().map(|b| (b.0, b.1, b.2)).collect::<Vec<_>>(), was.iter().map(|b| (b.0, b.1 * 2, b.2 * 2)).collect::<Vec<_>>());
    assert_eq!(notes(&a), played, "every note still in its block");
    assert_eq!(lane(&a), points.iter().map(|p| (p.0 * 2, p.1)).collect::<Vec<_>>(), "the lane's points with their bars");
    let after = loud(&mut a, now[2].1, now[2].2);
    assert!(after > before * 0.5, "the pass sounds where it is now: {after} of {before}");
    // The project keeps its own.
    assert!(Arc::ptr_eq(&project, &Scoped::main(&a.studio).engine.session_arc()) && (Scoped::main(&a.studio).bpm() - bpm).abs() < 1e-6);

    // One step back: as it was.
    let _ = a.update(Message::Undo);
    assert!((a.arr_bpm() - bpm).abs() < 1e-6 && view(&a).session.frames == frames && a.tempo_text == super::super::fmt_bpm(bpm));
    assert_eq!((blocks(&a, drums), lane(&a)), (was.clone(), points.clone()));

    // Faster, by the chevron: shorter, nothing over its neighbour, and kept with its length.
    for _ in 0..30 {
        let _ = a.update(Message::TempoStep(1.0));
    }
    let now = blocks(&a, drums);
    assert!(a.arr_bpm() > bpm && view(&a).session.frames < frames && now.len() == was.len());
    assert!(now.windows(2).all(|w| w[0].1 + w[0].2 <= w[1].1) && now.iter().zip(&was).all(|(n, w)| n.0 == w.0 && n.2 < w.2 && n.1 <= w.1));
    let last = now.last().unwrap();
    assert!(u64::try_from(last.1 + last.2).unwrap() <= view(&a).session.frames + 1, "all of it inside the arrangement");
    assert_eq!(notes(&a), played);
    let (dir, length, tempo) = (view(&a).dir.clone(), view(&a).session.frames, a.arr_bpm());
    let _ = a.update(Message::Escape);
    let (_, meta) = crate::app::arrangement::load(&dir).unwrap();
    assert!(meta.frames == length && (meta.bpm - tempo).abs() < 1e-6, "kept: {} frames at {}", meta.frames, meta.bpm);
    send(&mut a, ArrMsg::Open);
    assert!(view(&a).session.frames == length && (a.arr_bpm() - tempo).abs() < 1e-6 && blocks(&a, drums) == now, "opened as it was left");
    assert!((Scoped::main(&a.studio).bpm() - bpm).abs() < 1e-6);
}

/// Which of the containers with `ids` the window shows now, and where.
fn shown(l: &mut crate::look::Look, ids: &[&'static str]) -> Vec<(&'static str, Rectangle)> {
    use iced::advanced::widget::{Id, Operation};
    struct Found(Vec<&'static str>, Vec<(&'static str, Rectangle)>);
    impl Operation for Found {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
        fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
            if let Some(n) = self.0.iter().find(|n| id == Some(&Id::new(n))) {
                self.1.push((*n, bounds));
            }
        }
    }
    let mut f = Found(ids.to_vec(), Vec::new());
    l.operate(&mut f);
    f.1
}

#[test]
fn in_the_window_a_mixdowns_views_keep_the_toolbars_transport_and_not_what_makes_the_project() {
    use crate::ui::toolbar as tb;
    let (a, _d) = super::super::sessions::tests::stored_app();
    let Ok(mut l) = crate::look::Look::new(a) else {
        eprintln!("no GPU: skipped");
        return;
    };
    let transport = [tb::PLAY_ID, tb::LOOP_ID];
    let making = [tb::GRID_ID, tb::SNAP_ID, tb::SHUFFLE_ID, tb::TEMPO_LOCK_ID];
    let tempo = [tb::TEMPO_UP_ID, tb::TEMPO_DOWN_ID];
    let count = |l: &mut crate::look::Look, ids: &[&'static str]| shown(l, ids).len();
    // The project's toolbar has all of them.
    assert_eq!((count(&mut l, &transport), count(&mut l, &making), count(&mut l, &tempo)), (2, 4, 2));
    // The mixdown's page: the transport alone (a recording has the tempo it was played at).
    l.step("msg=session-unrolled").unwrap();
    assert!(l.app.sess.page.is_some());
    assert_eq!((count(&mut l, &transport), count(&mut l, &making), count(&mut l, &tempo)), (2, 0, 0));
    // Its arrangement: the transport and a tempo, the arrangement's own.
    l.step("msg=arrangement").unwrap();
    assert!(l.app.arr_live());
    assert_eq!((count(&mut l, &transport), count(&mut l, &making), count(&mut l, &tempo)), (2, 0, 2));
    let (bpm, project) = (l.app.arr_bpm(), Scoped::main(&l.app.studio).bpm());
    let at = |l: &mut crate::look::Look, id: &'static str| shown(l, &[id])[0].1.center();
    let up = at(&mut l, tb::TEMPO_UP_ID);
    l.step(&format!("click={},{}", up.x, up.y)).unwrap();
    assert!(l.app.arr_bpm() > bpm && (Scoped::main(&l.app.studio).bpm() - project).abs() < 1e-9, "the chevron steps the arrangement's tempo");
    // The toolbar's play button plays the arrangement, and stops it.
    let play = at(&mut l, tb::PLAY_ID);
    l.step(&format!("click={},{}", play.x, play.y)).unwrap();
    assert!(view(&l.app).listening.is_some() && !Scoped::main(&l.app.player).is_playing());
    l.step(&format!("click={},{}", play.x, play.y)).unwrap();
    assert!(view(&l.app).listening.is_none());
}
