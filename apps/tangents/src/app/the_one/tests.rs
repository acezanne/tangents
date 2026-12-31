//! Tests of "make this the 1": every store turned, one undo step, the playhead at the start,
//! refusals, the menu on the playhead's handle, and the sound: a mixdown from the old place
//! equals one from the new start.

use crate::app::context::MenuKind;
use crate::app::roll::tests_support::app;
use crate::app::{Message, Tangents};
use crate::model::matrix::{Cycle, Source, Target, What};
use crate::model::notes::NoteKey;
use crate::model::shapes::{Anchor, Pt, Shape};
use crate::ui::canvas::CanvasInput;

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

fn line(inst: usize, pts: &[(f64, f64)]) -> Shape {
    Shape::new(inst, pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect())
}

/// Everything time-based, as compared.
#[derive(Debug, PartialEq)]
struct Content {
    shapes: Vec<Shape>,
    matrix: crate::model::matrix::Matrix,
    hand: Vec<(NoteKey, u8)>,
    rendered: Vec<NoteKey>,
    hits: Vec<crate::studio::FullHit>,
    lane: Vec<crate::model::automation::LanePoint>,
    audio: Vec<(i64, i64)>,
    tracks: crate::model::settings::Tracks,
}

fn content(a: &Tangents) -> Content {
    let s = &a.studio;
    let clip = s.instruments()[0].clip;
    let mut hand = s.hand_notes_of(clip);
    hand.sort_by_key(|(n, _)| (n.start, n.pitch));
    let mut rendered: Vec<NoteKey> = s.rendered().into_iter().map(|r| r.key).collect();
    rendered.sort_by_key(|n| (n.start, n.pitch, n.length));
    let mut hits = s.drum_hits_full(s.drums);
    hits.sort_by_key(|h| (h.1, h.0));
    Content {
        shapes: a.canvas.shapes.clone(),
        matrix: a.projects.meta.matrix.clone(),
        hand,
        rendered,
        hits,
        lane: s.lane_points(s.synth, "cutoff"),
        audio: s.audio_tracks().into_iter().flat_map(|t| t.clips).collect(),
        tracks: a.projects.meta.tracks.clone(),
    }
}

/// Two bars of everything: shapes (one across the cut at 1.2), hand notes, drum hits on two
/// variations, a cutoff lane ramping across the cut, a bar-long audio loop, a three-bar piano
/// roll part (a different length), a curve on the synth's volume and an auto-automate loop of
/// three beats on its pan.
fn filled() -> (Tangents, crate::tempdir::TempFile) {
    let mut a = app();
    let bar = a.studio.ticks_per_bar();
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    let rate = a.studio.engine.session().sample_rate.hz();
    let wav = crate::audio_tracks::tests::wav("loop.wav", 2.0, rate);
    a.studio
        .action("fill", |s, k| {
            s.add_note(k, &NoteKey { pitch: 60, start: 0, length: Q / 2 })?;
            s.add_note(k, &NoteKey { pitch: 67, start: bar + 2 * Q, length: Q / 2 })?;
            let d = s.drums;
            s.add_drum_hits(k, d, &[(0, 0, Q / 4, 110, 0), (1, Q, Q / 4, 90, 2), (0, bar + 2 * Q, Q / 4, 70, 1), (2, bar + 3 * Q, Q / 4, 80, 0)])?;
            s.add_point(k, "cutoff", Q, 400.0)?;
            s.add_point(k, "cutoff", bar + 3 * Q, 6000.0)?;
            s.import_audio(k, wav.to_str().unwrap()).map(drop)
        })
        .unwrap();
    let _ = crate::app::parts::tests::give_part(&mut a, 3);
    let mut m = a.projects.meta.matrix.clone();
    let synth = a.studio.synth.0;
    let id = m.add_curve();
    m.curve_mut(id).unwrap().strokes = vec![line(0, &[(0.1, 0.3), (0.8, 0.9)])];
    m.add_row(Source::Curve { id }, vec![Target { track: synth, what: What::Volume }]).unwrap();
    let id = m.add_curve();
    m.curve_mut(id).unwrap().strokes = vec![line(0, &[(0.0, 0.1), (0.5, 0.9), (1.0, 0.2)])];
    let row = m.add_row(Source::Curve { id }, vec![Target { track: synth, what: What::Pan }]).unwrap();
    m.row_mut(row).unwrap().cycle = Some(Cycle { beats: 3.0, at: 1.0 });
    a.projects.set_matrix(m);
    a.edit_shapes("shapes", vec![line(0, &[(0.5, 2.0), (2.0, 4.0)]), line(0, &[(4.0, 0.0), (6.0, 6.0)]), line(0, &[(6.5, 1.0), (7.5, 1.0)])]);
    assert!(a.status.is_none(), "{:?}", a.status);
    // The matrix handed to the engine, as after any message.
    a.sync();
    a.apply_matrix();
    (a, wav)
}

/// The cut: bar 2, beat 2.
fn off(a: &Tangents) -> i64 {
    a.studio.ticks_per_bar() + Q
}

fn one(a: &mut Tangents, off: i64) {
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::TheOne(off)));
}

#[test]
fn every_store_turns_and_one_undo_brings_it_back() {
    let (mut a, _wav) = filled();
    let before = content(&a);
    let (off, len) = (off(&a), a.studio.total_ticks());
    one(&mut a, off);
    assert!(a.status.is_none(), "{:?}", a.status);
    let after = content(&a);
    let q = Q as f64;
    // Shapes: moved whole, the one across the cut kept twice.
    let (ob, lb) = (off as f64 / q, len as f64 / q);
    assert_eq!(after.shapes.len(), 3, "the one across the cut stays one shape, going round the end");
    assert_eq!(after.shapes[0].anchors, before.shapes[0].shifted(lb - ob, 0.0).anchors);
    assert_eq!(after.shapes[1].anchors, before.shapes[1].shifted(lb - ob, 0.0).anchors);
    assert!(after.shapes[1].wrap && !after.shapes[0].wrap && !after.shapes[2].wrap);
    // Rendered notes: the old ones turned (none held across this cut).
    let mut want: Vec<NoteKey> = before.rendered.iter().map(|n| NoteKey { start: crate::model::rotate::turned(n.start, off, len), ..*n }).collect();
    want.sort_by_key(|n| (n.start, n.pitch, n.length));
    assert_eq!(after.rendered, want);
    // Hand notes and hits: turned, with velocity and variation.
    let turned = |t: i64| crate::model::rotate::turned(t, off, len);
    let mut hand: Vec<(NoteKey, u8)> = before.hand.iter().map(|(n, v)| (NoteKey { start: turned(n.start), ..*n }, *v)).collect();
    hand.sort_by_key(|(n, _)| (n.start, n.pitch));
    assert_eq!(after.hand, hand);
    let mut hits: Vec<crate::studio::FullHit> = before.hits.iter().map(|h| (h.0, turned(h.1), h.2, h.3, h.4)).collect();
    hits.sort_by_key(|h| (h.1, h.0));
    assert_eq!(after.hits, hits);
    // The lane: the same value at every sixteenth, turned.
    let value = |pts: &[crate::model::automation::LanePoint], t: i64| crate::model::automation::value_at(pts, t as f64).unwrap_or(0.0);
    for t in (0..len).step_by(Q as usize / 4) {
        let (x, y) = (value(&before.lane, (t + off) % len), value(&after.lane, t));
        assert!((x - y).abs() < 1.0, "cutoff at {t}: {x} {y}");
    }
    // The auto-automate loop's phase, the curve turned; the part's and the loop's starts.
    let (c0, c1) = (&before.matrix.rows[1].cycle.unwrap(), &after.matrix.rows[1].cycle.unwrap());
    assert!((c1.at - (c0.at - ob).rem_euclid(3.0)).abs() < 1e-9);
    assert_ne!(after.matrix.curves[0].strokes, before.matrix.curves[0].strokes);
    assert_eq!(after.matrix.curves[1].strokes, before.matrix.curves[1].strokes, "a loop's curve is its own");
    let part = a.studio.parts.values().next().copied().unwrap();
    assert_eq!(part.start(), off % part.window);
    assert_ne!(after.audio, before.audio, "the loop starts elsewhere");
    // The playhead at the new start; one undo step back, and redo.
    assert_eq!(a.player.position(), 0);
    let _ = a.update(Message::Undo);
    assert_eq!(content(&a), before, "one undo step");
    assert_eq!(a.studio.parts.values().next().unwrap().start(), 0);
    let _ = a.update(Message::Redo);
    assert_eq!(content(&a), after, "redo");
}

/// The bounce of `a`, `passes` times round, left channel.
fn bounce(a: &mut Tangents, passes: u32, name: &str) -> Vec<f32> {
    let dir = crate::tempdir::TempDir::new("tangents-the-one");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let mut job = a.studio.export_job(&path, passes, 0.0, &[]).unwrap();
    while job.step(|| true).unwrap().is_none() {}
    crate::probe::read_wav_left(&path).unwrap()
}

/// The sound: the old arrangement heard from the old place (its second pass on, so what rang
/// into it rings in both) is the turned one heard from its start (its second pass), one whole
/// cycle; every clock running straight on as playback runs it.
#[test]
fn the_turned_arrangement_sounds_as_the_old_one_from_the_playhead() {
    let (mut a, _wav) = filled();
    let off = off(&a);
    let (off_s, len_s) = (a.studio.samples_at(off) as usize, a.studio.loop_range().1 as usize);
    let old = bounce(&mut a, 3, "old.wav");
    let again = bounce(&mut a, 3, "again.wav");
    let same_twice = old == again;
    one(&mut a, off);
    assert!(a.status.is_none(), "{:?}", a.status);
    let new = bounce(&mut a, 2, "new.wav");
    assert!(old.len() >= 2 * len_s + off_s && new.len() >= 2 * len_s, "{} {}", old.len(), new.len());
    let x = &old[len_s + off_s..2 * len_s + off_s];
    let y = &new[len_s..2 * len_s];
    let rms = |it: &mut dyn Iterator<Item = f32>| -> f32 {
        let (s, k) = it.fold((0.0f64, 0usize), |(s, k), v| (s + f64::from(v * v), k + 1));
        (s / k.max(1) as f64).sqrt() as f32
    };
    let level = rms(&mut x.iter().copied());
    let diff = rms(&mut x.iter().zip(y).map(|(p, q)| p - q));
    let worst = x.iter().zip(y).map(|(p, q)| (p - q).abs()).fold(0.0f32, f32::max);
    let exact = x == y;
    // Where they differ, in samples from the old loop's seam (len - off into the window).
    let seam = (len_s - off_s) as i64;
    let at: Vec<i64> = x.iter().zip(y).enumerate().filter(|(_, (p, q))| (*p - *q).abs() > 1e-3).map(|(i, _)| i as i64 - seam).collect();
    let (first, last) = (at.first().copied(), at.last().copied());
    eprintln!(
        "the one: deterministic {same_twice}, bit-exact {exact}, level {level}, diff rms {diff}, worst {worst}, over 1e-3 from {first:?} to {last:?} samples of the old seam"
    );
    // Apart from the old loop's seam (the engine strikes a pass's first notes there itself), the same.
    assert!(at.iter().all(|d| d.abs() < 4800), "differences away from the seam: {first:?} {last:?}");
    assert!(level > 0.01, "it sounds: {level}");
    assert!(diff <= level * 0.01, "the same within 1%: {diff} against {level} (worst {worst})");
}

#[test]
fn at_the_start_there_is_nothing_to_do() {
    let (a, _wav) = filled();
    assert_eq!(a.one_at(0, false), None);
    assert_eq!(a.one_at(Q / 16, false), None, "snapped to the start");
    assert_eq!(a.one_at(a.studio.total_ticks() - Q / 16, false), None, "snapped to the end: the start");
    assert_eq!(a.one_at(Q, false), Some(Q));
    assert_eq!(a.one_at(Q, true), None, "the nearest bar is the first");
    assert_eq!(a.one_at(3 * Q, true), Some(a.studio.ticks_per_bar()));
}

#[test]
fn a_held_note_across_the_cut_is_two() {
    let mut a = app();
    let clip = a.studio.instruments()[0].clip;
    a.studio.action("note", |s, k| s.add_note(k, &NoteKey { pitch: 64, start: Q / 2, length: Q })).unwrap();
    let before = a.studio.hand_notes_of(clip).len();
    one(&mut a, Q);
    assert!(a.status.is_none(), "{:?}", a.status);
    let mut got: Vec<NoteKey> = a.studio.hand_notes_of(clip).into_iter().map(|n| n.0).filter(|n| n.pitch == 64).collect();
    got.sort_by_key(|n| n.start);
    let len = a.studio.total_ticks();
    assert_eq!(got, vec![NoteKey { pitch: 64, start: 0, length: Q / 2 }, NoteKey { pitch: 64, start: len - Q / 2, length: Q / 2 }]);
    assert_eq!(a.studio.hand_notes_of(clip).len(), before + 1);
}

#[test]
fn what_cannot_turn_is_refused_and_nothing_changes() {
    let (mut a, _wav) = filled();
    let before = content(&a);
    let rev = a.studio.engine.revision;
    // A code pattern.
    let mut t = a.projects.meta.tracks.clone();
    let mut s = crate::model::settings::of(&t, a.studio.synth.0);
    s.pattern = Some("note(\"0 2\")".into());
    crate::model::settings::put(&mut t, a.studio.synth.0, s);
    a.projects.set_tracks(t);
    let o = off(&a);
    one(&mut a, o);
    let why = a.status.take().map(|s| s.0).unwrap_or_default();
    assert!(why.starts_with("can't: ") && why.contains("pattern"), "{why}");
    assert_eq!(a.studio.engine.revision, rev, "nothing changed");
    assert_eq!(content(&a).hand, before.hand);
    // Shuffle with the 1 off an 8th.
    let mut a = app();
    a.projects.meta.swing = 0.5;
    one(&mut a, Q / 4);
    assert!(a.status.take().is_some_and(|s| s.0.contains("shuffle")));
    // A shape driving the matrix.
    let (mut a, _wav) = filled();
    let mut m = a.projects.meta.matrix.clone();
    m.add_row(Source::Shape { index: 0 }, vec![Target { track: a.studio.synth.0, what: What::Volume }]).unwrap();
    a.projects.set_matrix(m);
    let o = off(&a);
    one(&mut a, o);
    assert!(a.status.take().is_some_and(|s| s.0.contains("drives the matrix")));
}

/// The menu: a right click on the playhead's handle in the canvas' ruler opens it, one beside
/// the handle does not.
#[test]
fn the_handle_has_the_menu_and_the_rest_of_the_ruler_not() {
    let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else { return };
    for s in ["size=960x640", "msg=editor:canvas"] {
        l.step(s).unwrap();
    }
    let head = |l: &crate::look::Look| matches!(l.app.ctx.menu.as_ref().map(|m| &m.kind), Some(MenuKind::Head { .. }));
    // Where the handle is: found by right clicks over the top left of the canvas.
    let mut found = None;
    // (Lower by the events lane over the chord row, see `events`.)
    'find: for y in (90..220).step_by(4) {
        for x in (100 + l.app.view.reserve() as i32..200 + l.app.view.reserve() as i32).step_by(4) {
            l.step(&format!("rclick={x},{y}")).unwrap();
            if head(&l) {
                found = Some((x as f32, y));
                break 'find;
            }
            l.app.ctx.menu = None;
        }
    }
    let (x, y) = found.expect("a right click on the handle opens its menu");
    l.app.ctx.menu = None;
    l.step(&format!("rclick={},{y}", x + 60.0)).unwrap();
    assert!(!head(&l), "elsewhere on the ruler: not the handle's menu");
    // A left press there still moves the playhead.
    l.app.ctx.menu = None;
    l.step(&format!("click={},{y}", x + 60.0)).unwrap();
    assert!(l.app.player.position() > 0, "the ruler still seeks");
}

#[test]
fn the_handle_tells_of_its_menu() {
    let mut a = app();
    let _ = a.update(Message::Canvas(CanvasInput::HeadTip(true)));
    assert_eq!(a.tips.hover.map(|h| h.1), Some(crate::app::tips::Item::Head));
    let w = a.tip_words(crate::app::margin::Owner::Canvas, crate::app::tips::Item::Head).unwrap();
    assert!(w.contains("right-click"), "{w}");
    let _ = a.update(Message::Canvas(CanvasInput::HeadTip(false)));
    assert!(a.tips.hover.is_none());
}

/// [`filled`] with a tangent on the shape across the cut, read by a row: switched on with a
/// target (`live`), or switched off; and a row whose physics transformer has no targets.
fn with_physics(live: bool) -> (Tangents, crate::tempdir::TempFile, u64) {
    let (mut a, wav) = filled();
    // The rows first, then the shape's tangent as an edit (marked with the matrix: undoable).
    let mut m = a.projects.meta.matrix.clone();
    let id = m.next_id();
    let row = m.add_row(Source::Tangent { id }, vec![Target { track: a.studio.drums.0, what: What::Volume }]).unwrap();
    m.row_mut(row).unwrap().enabled = live;
    let idle = m.add_row(Source::Curve { id: m.curves[0].id }, Vec::new()).unwrap();
    let p = crate::model::physics::Settings { gravity: 0.8, ..Default::default() };
    m.row_mut(idle).unwrap().set_physics(Some(p));
    a.projects.set_matrix(m);
    let mut shapes = a.canvas.shapes.clone();
    let mut t = crate::model::physics::Tangent::new(id, false);
    t.settings.gravity = 0.6;
    shapes[1].tangents.push(t);
    a.edit_shapes("tangent", shapes);
    a.sync();
    a.apply_matrix();
    assert!(a.status.is_none(), "{:?}", a.status);
    (a, wav, id)
}

/// The time-based content but physics: shapes without their tangents, rows not on tangents.
fn but_physics(a: &Tangents) -> Content {
    let mut c = content(a);
    c.shapes.iter_mut().for_each(|s| {
        s.tangents.clear();
        s.id = 0;
    });
    // A shape across the cut goes round the end as one shape; one a physics tangent plays is
    // kept twice (see `model::wrap`): the shapes that lie inside are compared.
    let len = a.studio.total_ticks() as f64 / Q as f64;
    c.shapes.retain(|s| s.bounds().is_some_and(|b| b.0 >= 0.0 && b.1 <= len));
    c.matrix.rows.retain(|r| !matches!(r.source, Source::Tangent { .. }) && !r.targets.is_empty());
    c.matrix = crate::model::matrix::Matrix { rows: c.matrix.rows, curves: c.matrix.curves, ..Default::default() };
    c
}

#[test]
fn physics_that_does_not_play_turns_without_asking() {
    let (mut a, _wav, _) = with_physics(false);
    assert!(!a.live_physics());
    let o = off(&a);
    one(&mut a, o);
    assert!(a.ctx.menu.is_none() && a.status.is_none(), "{:?}", a.status);
    assert_eq!(a.player.position(), 0, "turned");
    assert_eq!(a.canvas.shapes.iter().filter(|s| !s.tangents.is_empty()).count(), 2, "the shape kept twice, its tangent too");
}

#[test]
fn physics_that_plays_is_asked_about_and_cancel_changes_nothing() {
    let (mut a, _wav, id) = with_physics(true);
    assert!(a.live_physics());
    let before = content(&a);
    let rev = a.studio.engine.revision;
    let o = off(&a);
    one(&mut a, o);
    assert!(matches!(a.ctx.menu.as_ref().map(|m| &m.kind), Some(MenuKind::OneAsk { off }) if *off == o), "asked");
    assert!(a.status.is_none());
    let _ = a.update(Message::Escape);
    assert!(a.ctx.menu.is_none());
    assert_eq!(a.studio.engine.revision, rev, "cancelled: no undo step");
    assert_eq!(content(&a), before, "cancelled: nothing changed");
    let n = crate::model::matrix::points_for(a.arrangement_beats());
    let path = a.tangent_source(id, n, 0).unwrap();
    // Asked again and turned: one undo step, the paths solved from the new start.
    one(&mut a, o);
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::TheOneAnyway(o)));
    assert!(a.ctx.menu.is_none());
    assert_eq!(a.status.as_ref().map(|s| s.0.as_str()), Some("physics re-solved"));
    assert_eq!(a.player.position(), 0);
    let copies: Vec<u64> = a.canvas.shapes.iter().flat_map(|s| s.tangents.iter().map(|t| t.id)).collect();
    assert_eq!(copies.len(), 2);
    assert_ne!(copies[0], copies[1], "the copy's tangent has an id of its own");
    assert!(copies.iter().all(|t| a.projects.meta.matrix.rows.iter().any(|r| r.source == Source::Tangent { id: *t })), "and a row");
    let _ = a.update(Message::Undo);
    assert_eq!(content(&a), before, "one undo step");
    assert_eq!(a.tangent_source(id, n, 0).unwrap(), path, "the ball's path as before");
}

#[test]
fn a_turn_with_physics_turns_the_rest_as_a_turn_without() {
    let (mut plain, _w1) = filled();
    let o = off(&plain);
    one(&mut plain, o);
    let (mut a, _w2, _) = with_physics(true);
    one(&mut a, o);
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::TheOneAnyway(o)));
    assert_eq!(but_physics(&a), but_physics(&plain));
}

#[test]
fn another_refusal_is_a_refusal_and_never_a_question() {
    let (mut a, _wav, _) = with_physics(true);
    let rev = a.studio.engine.revision;
    let mut t = a.projects.meta.tracks.clone();
    let mut s = crate::model::settings::of(&t, a.studio.synth.0);
    s.pattern = Some("note(\"0 2\")".into());
    crate::model::settings::put(&mut t, a.studio.synth.0, s);
    a.projects.set_tracks(t);
    let o = off(&a);
    one(&mut a, o);
    assert!(a.ctx.menu.is_none(), "not asked");
    assert!(a.status.take().is_some_and(|s| s.0.contains("pattern")));
    assert_eq!(a.studio.engine.revision, rev);
}

/// [`with_physics`] with the tangent's curve drawn by hand (see `bend`): `across` keeps its
/// shape across the cut, else the shape is moved to start after it.
fn with_curve(across: bool) -> (Tangents, crate::tempdir::TempFile) {
    let (mut a, wav, id) = with_physics(true);
    let mut shapes = a.canvas.shapes.clone();
    let i = shapes.iter().position(|s| s.tangents.iter().any(|t| t.id == id)).unwrap();
    let c = crate::model::physics::solved_curve(&shapes[i], &shapes[i].tangents[0]).unwrap();
    shapes[i].tangents[0].curve = Some(c);
    if !across {
        let (t0, ..) = shapes[i].bounds().unwrap();
        let at = off(&a) as f64 / Q as f64;
        shapes[i] = shapes[i].shifted(at - t0 + 0.5, 0.0);
    }
    a.edit_shapes("edit tangent", shapes);
    (a, wav)
}

#[test]
fn a_tangent_drawn_by_hand_turns_without_asking_unless_cut_in_two() {
    let (mut a, _wav) = with_curve(true);
    assert!(!a.live_physics(), "no ball to solve again");
    let before = content(&a);
    let o = off(&a);
    one(&mut a, o);
    assert!(a.ctx.menu.is_none(), "not asked");
    assert!(a.status.as_ref().is_some_and(|s| s.0.contains("cut in two")), "{:?}", a.status);
    assert_eq!(content(&a), before, "refused: nothing changed");
}

#[test]
fn a_tangent_drawn_by_hand_clear_of_the_cut_turns_with_its_shape() {
    let (mut a, _wav) = with_curve(false);
    assert!(!a.live_physics());
    let id = a.canvas.shapes.iter().flat_map(|s| &s.tangents).find(|t| t.curve.is_some()).unwrap().id;
    let n = crate::model::matrix::points_for(a.arrangement_beats());
    let before = a.tangent_source(id, n, 0).unwrap();
    let o = off(&a);
    one(&mut a, o);
    assert!(a.ctx.menu.is_none() && a.status.is_none(), "turned without asking: {:?}", a.status);
    let after = a.tangent_source(id, n, 0).unwrap();
    // The same signal, turned: what read at `off` reads at 0.
    let k = (o as f64 / Q as f64 / a.arrangement_beats() * n as f64).round() as usize;
    let err = (0..n).map(|j| (after[j] - before[(j + k) % n]).abs()).fold(0.0, f32::max);
    assert!(err < 0.02, "turned with its shape ({err})");
}

/// A key played for the beat but a hair ahead of it is one strike on the new 1, not a blip at
/// the end and a second strike.
#[test]
fn a_key_struck_a_hair_early_is_one_note_on_the_new_1() {
    let mut a = app();
    let clip = a.studio.instruments()[0].clip;
    a.studio.action("note", |s, k| s.add_note(k, &NoteKey { pitch: 64, start: 3 * Q - 2, length: Q / 4 })).unwrap();
    one(&mut a, 3 * Q);
    assert!(a.status.is_none(), "{:?}", a.status);
    let got: Vec<NoteKey> = a.studio.hand_notes_of(clip).into_iter().map(|n| n.0).filter(|n| n.pitch == 64).collect();
    assert_eq!(got, vec![NoteKey { pitch: 64, start: 0, length: Q / 4 - 2 }]);
}

/// Linked bars drawn with the brush: the ink makes notes longer and shorter, some ringing past
/// their bar's end.
fn inked(bars: usize) -> Tangents {
    use crate::model::ink::{Ink, Target};
    let mut a = app();
    a.studio.action("bars", |s, k| s.set_bars(k, bars as i64)).unwrap();
    let pts = [(0.0, -3.0), (0.7, 1.0), (1.3, 1.2), (2.2, 5.0), (3.1, 0.6), (4.0, 0.9)];
    let shapes = (0..bars).map(|b| {
        let pts: Vec<(f64, f64)> = pts.iter().map(|&(t, d)| (t + 4.0 * b as f64, d)).collect();
        let speed = vec![0.4, -0.7, 0.2, -0.9, -0.3, 0.6, -0.8, 0.9];
        Shape { ink: Some(Box::new(Ink { speed, amount: 1.0, nib: Some(135.0), aspect: 0.16, target: Target::Length })), ..line(0, &pts) }
    });
    a.edit_shapes("shapes", shapes.collect());
    a.status = None;
    a.sync();
    a
}

/// Brush strokes turn at any grid place, also through a note, and again when turned already.
/// Every note starts where it did; only one at an end of the arrangement may differ in length.
#[test]
fn brush_strokes_turn_at_every_grid_place_and_again() {
    let mut a = inked(2);
    let len = a.studio.total_ticks();
    let played = |a: &Tangents| -> Vec<NoteKey> {
        let mut v: Vec<NoteKey> = a.studio.rendered().into_iter().map(|r| r.key).collect();
        v.sort_by_key(|n| (n.start, n.pitch, n.length));
        v
    };
    assert!(played(&a).iter().any(|n| n.end() == len) && played(&a).iter().any(|n| n.length % (Q / 4) != 0), "the ink shows");
    for off in (1..len * 4 / Q).map(|k| k * Q / 4) {
        let before = played(&a);
        one(&mut a, off);
        let why = a.status.take().map(|s| s.0).unwrap_or_default();
        assert!(!why.starts_with("can't"), "{off}: {why}");
        let after = played(&a);
        for n in &before {
            let start = crate::model::rotate::turned(n.start, off, len);
            let Some(now) = after.iter().find(|m| (m.start, m.pitch) == (start, n.pitch)) else {
                // The rest of a note the old end cut: one with its beginning again.
                assert!(n.start == 0 && after.iter().any(|m| m.pitch == n.pitch && m.start < start && m.end() >= start), "{off}: {n:?} is gone");
                continue;
            };
            let at_an_end = n.end() == len || start + n.length > len;
            assert!(at_an_end || now.length == n.length, "{off}: {n:?} became {now:?}");
        }
        if off % (3 * Q / 4) != 0 {
            let _ = a.update(Message::Undo);
            assert_eq!(played(&a), before, "undo");
        }
    }
}
