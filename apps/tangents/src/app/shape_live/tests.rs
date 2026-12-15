//! Live values on shapes (see `shape_live`): a controller moves a shape on the canvas at once
//! and its notes by render-ahead, writing nothing; a stepped field holds its zone; the hand wins
//! and lets go; the same controller moves always give the same notes.

use super::{LOOKAHEAD, Segs, Vals, due_playing, rewrite};
use crate::app::bind::{BoundEvent, BoundInput, selected_axes};
use crate::app::xf_tests::{canvas_app, line, rendered};
use crate::app::{Message, Tangents};
use crate::controls::Control;
use crate::model::binding::Drive;
use crate::model::matrix::{PerfKind, Source, Target, What};
use crate::model::notes::NoteKey;
use crate::model::shape_xf::{Field, shape_value};
use crate::model::shapes::{Pt, Shape};
use crate::ui::knob::KnobInput;
use std::time::Instant;

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

fn target(shape: u64, field: Field) -> Target {
    Target { track: 0, what: What::ShapeXf { shape, field } }
}

/// A rising line over the first eight bars, and a performance slider's row on its `field`.
/// The slider's id.
fn app_with_slider(field: Field) -> (Tangents, u64) {
    let mut a = canvas_app(Vec::new());
    while a.studio.bars() < 8 {
        let _ = a.update(Message::Canvas(crate::ui::canvas::CanvasInput::Bars(crate::model::bars::BarStep::Add)));
    }
    a.edit_shapes("line", vec![line(&[(0.0, 0.0), (32.0, 14.0)])]);
    let id = a.canvas.shapes[0].id;
    let mut slider = 0;
    a.edit_matrix("slider", |m| {
        slider = m.add_perf(PerfKind::Slider);
        m.add_row(Source::Control { control: Control::Panel { id: slider, axis: 0 } }, vec![target(id, field)]).unwrap();
    });
    a.studio.reset_history();
    (a, slider)
}

/// The slider to `v` (0 … 1), then a tick (a render due at once: no wait for the rate).
fn slide(a: &mut Tangents, slider: u64, v: f32) {
    // As the panel sets it: kept in the project, the hub told.
    let mut perf = a.projects.meta.perf.clone();
    perf.values.insert(slider, [v, 0.0]);
    a.projects.set_perf(perf);
    a.set_panel_value(slider, [v, 0.0]);
    tick(a);
}

fn tick(a: &mut Tangents) {
    a.canvas.live.rendered_at = None;
    let _ = a.update(Message::Tick(Instant::now()));
}

/// The notes that play now (the player's: a dry run's while live values are laid over).
fn shown(a: &Tangents) -> Vec<NoteKey> {
    let mut v: Vec<NoteKey> = a.canvas.rendered.iter().map(|r| r.key).collect();
    v.sort();
    v
}

fn beats(n: &NoteKey) -> f64 {
    n.start as f64 / Q as f64
}

#[test]
fn a_controller_on_a_shape_is_a_live_link_now() {
    let (a, _) = app_with_slider(Field::Dy);
    let r = a.projects.meta.matrix.rows[0].clone();
    let id = a.canvas.shapes[0].id;
    assert_eq!(a.link_status(&r, &target(id, Field::Dy)), None, "no refusal: a controller moves shapes");
    assert!(a.canvas.auto.is_empty(), "the document has nothing from it: it is live");
}

#[test]
fn stopped_a_controller_moves_the_shape_at_once_and_writes_nothing() {
    let (mut a, slider) = app_with_slider(Field::Dy);
    let id = a.canvas.shapes[0].id;
    // A redo step to keep.
    let shapes = a.canvas.shapes.clone();
    let mut more = shapes.clone();
    more.push(line(&[(40.0, 0.0), (44.0, 2.0)]));
    a.edit_shapes("more", more);
    let _ = a.update(Message::Undo);
    assert!(a.studio.engine.can_redo());
    let (doc, history, meta) = (rendered(&a), a.studio.engine.undo_history(), a.projects.meta.clone());
    let before = shown(&a);
    let was = a.shown_shapes()[0].bounds().unwrap();
    slide(&mut a, slider, Field::Dy.norm(7.0) as f32);
    // The canvas: the shape up by 7 semitones at once.
    let now = a.shown_shapes()[0].bounds().unwrap();
    assert!((now.2 - was.2) > 1.0, "the shape moved up: {was:?} → {now:?}");
    let b = a.shape_binding(&[id], Field::Dy).unwrap();
    assert_eq!(b.axes[0].drive, Drive::Controller);
    assert!(b.axes[0].driven.is_some_and(|v| (v - 7.0).abs() < 0.3), "{:?}", b.axes[0].driven);
    // What plays: every note moved (stopped, nothing sounds).
    let after = shown(&a);
    assert_eq!(after.len(), before.len());
    let top = |v: &[NoteKey]| v.iter().map(|n| n.pitch).max().unwrap_or(0);
    let low = |v: &[NoteKey]| v.iter().map(|n| n.pitch).min().unwrap_or(0);
    assert!(top(&after) >= top(&before) + 5 && low(&after) >= low(&before) + 5, "all up: {before:?} → {after:?}");
    // Nothing written: the document's notes, the history, the redo step, the project.
    assert_eq!(rendered(&a), doc);
    assert_eq!(a.studio.engine.undo_history(), history);
    assert!(a.studio.engine.can_redo(), "the redo step kept");
    assert!(a.projects.meta.shapes == meta.shapes && a.projects.meta.matrix == meta.matrix, "the project unchanged");
    assert_eq!(a.canvas.shapes, shapes);
    // At rest it stays there: no render due, no quick tick.
    tick(&mut a);
    tick(&mut a);
    assert!(!a.canvas.live.pending(), "at rest");
    assert_eq!(shown(&a), after);
    // The mixdown holds it where it is, all along.
    let mix = a.live_mixdown_auto().expect("a controller on a shape");
    assert!(mix.get(&id).and_then(|m| m.value(Field::Dy, 30.0)).is_some_and(|v| (v - 7.0).abs() < 0.3));
}

#[test]
fn playing_only_the_notes_after_the_window_take_the_new_value() {
    let (mut a, slider) = app_with_slider(Field::Dy);
    let id = a.canvas.shapes[0].id;
    slide(&mut a, slider, Field::Dy.norm(0.0) as f32);
    let before = shown(&a);
    // Playing, the playhead at beat 10.
    a.shot_play = Some(10 * Q);
    tick(&mut a);
    assert_eq!(shown(&a), before, "nothing moved, nothing rendered");
    let win = a.live_windows(id)[0];
    assert!(win.0 <= 10.0 && win.1 >= 10.0 + LOOKAHEAD && win.1 <= 12.0, "{win:?}");
    slide(&mut a, slider, Field::Dy.norm(5.0) as f32);
    let after = shown(&a);
    let (inside, outside): (Vec<NoteKey>, Vec<NoteKey>) = before.iter().partition(|n| beats(n) >= win.0 && beats(n) < win.1);
    assert!(!inside.is_empty() && !outside.is_empty(), "{win:?} {before:?}");
    for n in &inside {
        assert!(after.contains(n), "a note in the window kept: {n:?}");
    }
    let ahead: Vec<&NoteKey> = after.iter().filter(|n| beats(n) >= win.1).collect();
    assert!(!ahead.is_empty() && ahead.iter().all(|n| !before.contains(n)), "the notes after it moved");
    // The canvas shows the new value at once, though the playhead's note keeps the old.
    let b = a.shape_binding(&[id], Field::Dy).unwrap();
    assert!(b.axes[0].driven.is_some_and(|v| (v - 5.0).abs() < 0.3));
    // Nothing written.
    assert!(a.canvas.auto.is_empty() && !a.studio.engine.can_undo());
    // The playhead on: once the window has passed, the rest takes the value too; stopped, all.
    a.shot_play = Some(14 * Q);
    tick(&mut a);
    let later = shown(&a);
    assert!(later.iter().filter(|n| beats(n) >= 15.0).all(|n| after.contains(n)));
    a.shot_play = None;
    tick(&mut a);
    let rest = shown(&a);
    assert_eq!(a.canvas.live.segs.get(&id).map(Vec::len), Some(1), "one value all along");
    assert!(inside.iter().all(|n| !rest.contains(n)), "stopped, the window's notes take it too");
}

#[test]
fn the_same_controller_moves_give_the_same_notes() {
    let script: [(i64, f32); 6] = [(0, 0.5), (4, 0.6), (5, 0.7), (9, 0.3), (9, 0.35), (20, 0.9)];
    let run = || {
        let (mut a, slider) = app_with_slider(Field::Dy);
        let mut out = Vec::new();
        for (beat, v) in script {
            a.shot_play = Some(beat * Q);
            slide(&mut a, slider, v);
            let mut segs: Vec<(u64, Segs)> = a.canvas.live.segs.clone().into_iter().collect();
            segs.sort_by_key(|s| s.0);
            out.push((shown(&a), segs.into_iter().map(|s| s.1).collect::<Vec<_>>()));
        }
        out
    };
    assert_eq!(run(), run());
}

#[test]
fn steps_under_a_controller_hold_their_zone_at_an_edge() {
    let mut a = canvas_app(vec![Shape::of_block(0, crate::model::block::Block::new(Pt::new(0.0, 0.0), Pt::new(4.0, 7.0)))]);
    let id = a.canvas.shapes[0].id;
    let mut slider = 0;
    a.edit_matrix("slider", |m| {
        slider = m.add_perf(PerfKind::Slider);
        m.add_row(Source::Control { control: Control::Panel { id: slider, axis: 0 } }, vec![target(id, Field::Steps)]).unwrap();
    });
    let n = super::options(Field::Steps) as f32;
    let edge = 3.0 / n;
    let steps = |a: &Tangents| a.canvas.live.shown.as_ref().and_then(|m| m.get(&id)?.value(Field::Steps, 1.0));
    slide(&mut a, slider, edge + 0.004);
    let at = steps(&a);
    assert_eq!(at, Some(3.0));
    let notes = shown(&a);
    // Jitter about the edge: the count stays, nothing renders.
    for v in [edge - 0.004, edge + 0.003, edge - 0.002, edge + 0.001, edge - 0.004] {
        slide(&mut a, slider, v);
        assert_eq!(steps(&a), at, "at {v}");
        assert_eq!(shown(&a), notes);
    }
    // Well past it: the next count down.
    slide(&mut a, slider, edge - 0.5 / n);
    assert_eq!(steps(&a), Some(2.0));
    assert_ne!(shown(&a), notes);
}

#[test]
fn the_hand_wins_on_a_controlled_shape_field_and_lets_go() {
    let (mut a, slider) = app_with_slider(Field::Dy);
    let id = a.canvas.shapes[0].id;
    a.view.shape_sel = vec![0];
    slide(&mut a, slider, Field::Dy.norm(5.0) as f32);
    let driven = shown(&a);
    let axes = selected_axes(&a, Field::Dy);
    let ev = |input: KnobInput| Message::Bound(Box::new(BoundEvent { axes: axes.clone(), input: BoundInput::Knob(input), host: None, apply: None }));
    let spec = crate::model::binding::Spec::of_field(Field::Dy);
    let _ = a.update(ev(KnobInput::Begin));
    assert!(a.matrix.hand.iter().any(|(t, _)| *t == target(id, Field::Dy)), "the hand on it");
    let _ = a.update(ev(KnobInput::Drag { dy: (spec.norm(0.0) - spec.norm(-10.0)) * crate::ui::fader::DRAG_RANGE_PX, fine: false }));
    tick(&mut a);
    let b = a.shape_binding(&[id], Field::Dy).unwrap();
    assert_eq!(b.axes[0].drive, Drive::Hand);
    assert!(b.axes[0].driven.is_some_and(|v| (v + 10.0).abs() < 0.3), "the hand's value: {:?}", b.axes[0].driven);
    let held = shown(&a);
    assert!(held.iter().zip(&driven).all(|(x, y)| x.pitch < y.pitch), "the notes follow the hand");
    let _ = a.update(ev(KnobInput::End));
    tick(&mut a);
    assert!(a.matrix.hand.is_empty());
    let b = a.shape_binding(&[id], Field::Dy).unwrap();
    assert_eq!(b.axes[0].drive, Drive::Controller, "back to the controller");
    assert!(b.axes[0].driven.is_some_and(|v| (v - 5.0).abs() < 0.3), "{:?} {:?} {:?}", b.axes[0].driven, a.canvas.live.shown_of, a.canvas.live.cur);
    assert_eq!(shown(&a), driven, "the notes as the controller has them");
    // The slider's own value stays where the hand left it: one undo step, as on any control.
    assert!(shape_value(&a.canvas.shapes[0], Field::Dy).is_some_and(|v| (v + 10.0).abs() < 0.3));
    assert_eq!(a.studio.engine.undo_history().len(), 1);
}

#[test]
fn rewriting_keeps_the_window_and_takes_the_rest() {
    let v = |x: f32| Vals { rows: vec![(1, x)], hand: Vec::new() };
    let stored: Segs = vec![(0.0, v(0.1)), (8.0, v(0.2))];
    let out = rewrite(&stored, &v(0.9), &[(7.0, 9.0)]);
    assert_eq!(out, vec![(0.0, v(0.9)), (7.0, v(0.1)), (8.0, v(0.2)), (9.0, v(0.9))]);
    // Due while a step not the value now reaches past the window, or lies wholly outside it.
    assert!(!due_playing(&out, &v(0.9), &[(7.5, 9.0)]));
    assert!(due_playing(&out, &v(0.9), &[(9.5, 10.0)]), "the window has left the old steps behind");
    assert!(due_playing(&out, &v(0.5), &[(7.0, 9.0)]));
}

/// The cost of a live render: 40 shapes over 16 bars, one controller on every shape's y offset,
/// swept. Run by hand:
/// `cargo test --release --offline -p tangents live_render_cost -- --ignored --nocapture`
#[test]
#[ignore = "a measure, run by hand"]
fn live_render_cost() {
    let mut a = canvas_app(Vec::new());
    while a.studio.bars() < 16 {
        let _ = a.update(Message::Canvas(crate::ui::canvas::CanvasInput::Bars(crate::model::bars::BarStep::Add)));
    }
    let shapes: Vec<Shape> =
        (0..40).map(|i| line(&[(f64::from(i) * 1.5, f64::from(i % 7)), (f64::from(i) * 1.5 + 4.0, f64::from(i % 7) + 3.0)])).collect();
    a.edit_shapes("many", shapes);
    let ids: Vec<u64> = a.canvas.shapes.iter().map(|s| s.id).collect();
    let mut slider = 0;
    a.edit_matrix("slider", |m| {
        slider = m.add_perf(PerfKind::Slider);
        // A row holds eight targets: five rows on the one slider.
        for chunk in ids.chunks(8) {
            m.add_row(Source::Control { control: Control::Panel { id: slider, axis: 0 } }, chunk.iter().map(|id| target(*id, Field::Dy)).collect())
                .unwrap();
        }
    });
    a.shot_play = Some(8 * Q);
    let n = 20;
    let t0 = Instant::now();
    for i in 0..n {
        slide(&mut a, slider, 0.3 + 0.02 * i as f32);
    }
    let per = t0.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
    let t1 = Instant::now();
    for _ in 0..n {
        a.preview_render();
    }
    let render = t1.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
    let t2 = Instant::now();
    for _ in 0..n {
        a.live_show();
    }
    let show = t2.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
    assert_eq!(a.canvas.live.segs.len(), 40, "every shape live");
    assert!(a.canvas.preview.is_some());
    println!("notes {} bars {}", a.canvas.rendered.len(), a.studio.bars());
    println!(
        "40 shapes, 16 bars: a controller step (tick + render) {per:.1} ms; the dry-run render alone {render:.1} ms; the canvas' values {show:.2} ms"
    );
}

#[test]
fn a_mixdown_with_a_controller_on_a_shape_leaves_the_document_untouched() {
    let (mut a, slider) = app_with_slider(Field::Dy);
    slide(&mut a, slider, Field::Dy.norm(7.0) as f32);
    let (doc, history) = (rendered(&a), a.studio.engine.undo_history());
    let dir = crate::tempdir::TempDir::new("tangents-live-mixdown");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("mix.wav");
    a.start_export(&path).unwrap();
    assert_eq!(rendered(&a), doc, "rendered as a dry run");
    assert_eq!(a.studio.engine.undo_history(), history);
    assert!(!a.studio.engine.is_dirty());
    let until = Instant::now() + std::time::Duration::from_secs(60);
    while a.export.job.is_some() && Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
        let _ = a.export_tick();
    }
    assert!(a.export.job.is_none() && path.exists(), "the mixdown made");
}
