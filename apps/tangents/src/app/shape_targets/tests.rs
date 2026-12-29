//! Shapes' offsets and scales as matrix targets: names, refusals, copies, deletes, and what
//! plays (live, on the canvas, and in a mixdown) when the matrix moves them.

use super::super::xf_tests::{canvas_app, line, rendered};
use super::SELF_TARGET;
use crate::app::Message;
use crate::model::matrix::{Source, Target, What};
use crate::model::notes::NoteKey;
use crate::model::shape_xf::{Field, Xf};
use crate::model::shapes::{Anchor, Pt, Shape};

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

fn target(shape: u64, field: Field) -> Target {
    Target { track: 0, what: What::ShapeXf { shape, field } }
}

/// A flat stroke in curve space from `t0` to `t1` at height `d`.
fn flat(t0: f64, t1: f64, d: f64) -> Shape {
    Shape::new(0, vec![Anchor::corner(Pt::new(t0, d)), Anchor::corner(Pt::new(t1, d))])
}

/// A row from a new curve to `targets`: `first` over the arrangement's first half, `second`
/// over its second (travels, 0…1).
fn step_row(a: &mut crate::app::Tangents, targets: Vec<Target>, first: f64, second: f64) {
    a.edit_matrix("curve", |m| {
        let id = m.add_curve();
        m.curve_mut(id).unwrap().strokes = vec![flat(0.0, 0.5, first), flat(0.5, 1.0, second)];
        m.add_row(Source::Curve { id }, targets).unwrap();
    });
}

fn render(a: &crate::app::Tangents, shapes: &[Shape]) -> Vec<NoteKey> {
    let mut v: Vec<NoteKey> = crate::app::canvas::render_for(&a.studio, shapes, a.view.grid, &a.projects.meta.tracks).into_iter().map(|r| r.key).collect();
    v.sort();
    v
}

#[test]
fn each_shape_offers_its_four_fields_by_id_named_by_where_it_is() {
    let mut a = canvas_app(vec![line(&[(0.0, 0.0), (2.0, 3.0)]), line(&[(4.0, 0.0), (6.0, 1.0)])]);
    let id = a.canvas.shapes[1].id;
    let offers: Vec<_> = a.shape_offers().into_iter().filter(|o| o.target == target(id, Field::Sy)).collect();
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].track, "shapes");
    assert!(offers[0].thing.ends_with(" · shape 2") && offers[0].param == "y scale", "{}", offers[0].thing);
    assert!(a.shape_target_label(id, Field::Dx).ends_with(" · shape 2 · x offset"), "{}", a.shape_target_label(id, Field::Dx));
    // Reordered: the same shape, now the first.
    let swapped = vec![a.canvas.shapes[1].clone(), a.canvas.shapes[0].clone()];
    a.edit_shapes("order", swapped);
    assert!(a.shape_target_label(id, Field::Dx).ends_with(" · shape 1 · x offset"));
    assert_eq!(a.target_status(&target(id, Field::Dx)), None);
    assert_eq!(a.target_status(&target(999, Field::Dx)), Some("shape gone"));
    // The engine never sees it.
    assert!(a.resolve_target(&target(id, Field::Dx)).is_err());
}

#[test]
fn a_shape_cannot_move_itself_and_a_controller_moves_shapes_live() {
    let mut a = canvas_app(vec![line(&[(0.0, 0.0), (8.0, 7.0)])]);
    let id = a.canvas.shapes[0].id;
    a.edit_matrix("self", |m| {
        m.add_row(Source::Shape { index: 0 }, vec![target(id, Field::Dy)]).unwrap();
    });
    let r = a.projects.meta.matrix.rows[0].clone();
    assert_eq!(a.link_status(&r, &target(id, Field::Dy)), Some(SELF_TARGET));
    assert!(a.canvas.auto.is_empty(), "nothing moves it");
    let live = crate::model::matrix::Row { source: Source::Control { control: crate::controls::Control::Panel { id: 1, axis: 0 } }, ..r };
    // A controller's link drives (live, see `shape_live`): no refusal.
    assert_eq!(a.link_status(&live, &target(id, Field::Dy)), None);
}

#[test]
fn a_copy_gets_rows_of_its_own_and_a_delete_takes_them_undo_brings_them_back() {
    let mut a = canvas_app(vec![line(&[(0.0, 0.0), (2.0, 3.0)])]);
    let id = a.canvas.shapes[0].id;
    step_row(&mut a, vec![target(id, Field::Dx)], 0.5, 0.6);
    // Duplicated: two rows, one on each.
    let both = vec![a.canvas.shapes[0].clone(), a.canvas.shapes[0].shifted(4.0, 0.0)];
    a.edit_shapes("copy", both);
    let copy = a.canvas.shapes[1].id;
    assert_ne!(copy, id);
    let on = |a: &crate::app::Tangents, s: u64| a.projects.meta.matrix.rows.iter().filter(|r| r.targets.iter().any(|l| l.target == target(s, Field::Dx))).count();
    assert_eq!((on(&a, id), on(&a, copy)), (1, 1));
    assert_eq!(a.canvas.auto.len(), 2, "both move");
    // The first deleted: its row goes, the copy's stays.
    let rest = vec![a.canvas.shapes[1].clone()];
    a.edit_shapes("delete", rest);
    assert_eq!((on(&a, id), on(&a, copy)), (0, 1));
    assert_eq!(a.projects.meta.matrix.rows.len(), 1);
    let _ = a.update(Message::Undo);
    assert_eq!((on(&a, id), on(&a, copy)), (1, 1), "undo brings the row back");
    assert_eq!(a.canvas.auto.len(), 2);
}

#[test]
fn a_moved_shape_plays_live_on_the_canvas_as_the_mixdown_has_it() {
    // A rising line over the whole arrangement; x offset and y scale stepped at its middle.
    let mut a = canvas_app(vec![]);
    let beats = a.arrangement_beats();
    a.edit_shapes("line", vec![line(&[(0.0, 0.0), (beats, 10.0)])]);
    let id = a.canvas.shapes[0].id;
    let half = beats / 2.0;
    step_row(&mut a, vec![target(id, Field::Dx)], Field::Dx.norm(0.0), Field::Dx.norm(1.0));
    step_row(&mut a, vec![target(id, Field::Sy)], Field::Sy.norm(100.0), Field::Sy.norm(200.0));
    assert_eq!(a.canvas.auto.len(), 1, "it moves");
    // The mixdown's notes: what the engine holds (the player and a bounce both play them).
    let mix = rendered(&a);
    assert!(mix.len() > 6, "{mix:?}");
    // Independently: the first half as drawn, the second as set to +1 beat and 200 %, each
    // note by its start as drawn (a fifth of a beat's margin about the step, where either may hold).
    let base = a.canvas.shapes[0].clone();
    let moved = Shape { xf: Xf { dx: 1.0, sy: 200.0, ..Xf::default() }, ..base.clone() };
    let drawn_start = |n: &NoteKey, second: bool| n.start as f64 / Q as f64 - if second { 1.0 } else { 0.0 };
    let clear = |b: f64| (b - half).abs() > 0.2;
    let mut want: Vec<NoteKey> = render(&a, std::slice::from_ref(&base)).into_iter().filter(|n| clear(drawn_start(n, false)) && drawn_start(n, false) < half).collect();
    want.extend(render(&a, std::slice::from_ref(&moved)).into_iter().filter(|n| clear(drawn_start(n, true)) && drawn_start(n, true) >= half));
    want.sort();
    let second = |n: &NoteKey| n.start as f64 / Q as f64 >= half + 1.0;
    let got: Vec<NoteKey> = mix.iter().copied().filter(|n| clear(drawn_start(n, second(n)))).collect();
    assert_eq!(got, want, "the mixdown takes each note's transform at its start as drawn");
    assert!(want.iter().any(second) && want.iter().any(|n| !second(n)), "both halves play: {want:?}");
    // Live: the canvas at each note's start (as drawn) shows a shape that plays that note.
    for n in &got {
        let b = drawn_start(n, second(n));
        a.shot_play = Some((b * Q as f64).round() as i64 + 1);
        let shown = a.shown_shapes().into_owned();
        assert!(render(&a, &shown).contains(n), "at {b} the canvas shows {n:?}");
    }
    a.shot_play = None;
    // The matrix's row turned off: the shape plays as drawn again.
    let ids: Vec<u64> = a.projects.meta.matrix.rows.iter().map(|r| r.id).collect();
    a.edit_matrix("off", |m| {
        for r in m.rows.iter_mut().filter(|r| ids.contains(&r.id)) {
            r.enabled = false;
        }
    });
    assert!(a.canvas.auto.is_empty());
    assert_eq!(rendered(&a), render(&a, std::slice::from_ref(&base)));
    // And an undo moves it again.
    let _ = a.update(Message::Undo);
    assert_eq!(rendered(&a), mix);
}

/// `shape` alone on the canvas with `field` driven to `v` all along: what plays, and what the
/// same shape set to that value by hand plays.
fn driven_and_set(shape: &Shape, field: Field, v: f64) -> (Vec<NoteKey>, Vec<NoteKey>) {
    let mut a = canvas_app(vec![shape.clone()]);
    let base = a.canvas.shapes[0].clone();
    step_row(&mut a, vec![target(base.id, field)], field.norm(v), field.norm(v));
    assert_eq!(a.canvas.auto.len(), 1, "it moves");
    let set = Shape { xf: base.xf.with(field, v), ..base };
    let want = render(&a, &[set]);
    (rendered(&a), want)
}

/// The same notes, their times to a few ticks (a row's values are not exact).
fn same(a: &[NoteKey], b: &[NoteKey]) -> bool {
    let near = |x: i64, y: i64| (x - y).abs() <= 3;
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.pitch == y.pitch && near(x.start, y.start) && near(x.length, y.length))
}

const MOVES: [(Field, f64); 4] = [(Field::Dx, 0.3), (Field::Dy, 5.0), (Field::Sx, 60.0), (Field::Sy, 150.0)];

/// `shape` unlocked as the app has it, its second note then slid off the grid.
fn freed(shape: Shape) -> Shape {
    let a = canvas_app(vec![shape]);
    let s = &a.canvas.shapes[0];
    let free = crate::model::pulse::unlocked(s, &a.inst_scale(0), a.inst_steps(0), a.studio.total_ticks());
    let from = a.notes_of(&free)[1].from;
    crate::model::note_grips::moved_free(&free, from, from + 0.07)
}

#[test]
fn an_unlocked_shape_keeps_its_notes_while_its_offset_or_scale_is_automated() {
    use crate::model::wave::{Wave, WaveKind};
    let curve = Shape::new(0, crate::model::shapes::smooth(&[Pt::new(0.0, 0.1), Pt::new(1.0, 3.2), Pt::new(2.5, 1.1)]));
    let wave = Shape::of_wave(0, Wave::in_box(WaveKind::Sine, Pt::new(0.0, 0.1), Pt::new(2.5, 4.3), 1.0, 0));
    for (what, s) in [("line", line(&[(0.0, 0.1), (2.5, 4.2)])), ("curve", curve), ("wave", wave)] {
        let s = freed(s);
        for (field, v) in MOVES {
            let (got, want) = driven_and_set(&s, field, v);
            assert!(want.len() > 2, "{what}: {want:?}");
            assert!(same(&got, &want), "{what}, {field:?}: {got:?}, set by hand {want:?}");
        }
    }
}

#[test]
fn an_unlocked_shapes_notes_each_take_the_automation_at_their_own_start() {
    let s = freed(line(&[(0.0, 0.1), (3.0, 4.2)]));
    let mut a = canvas_app(vec![s]);
    let still = rendered(&a);
    let id = a.canvas.shapes[0].id;
    let half = a.arrangement_beats() / 2.0;
    step_row(&mut a, vec![target(id, Field::Dy)], Field::Dy.norm(0.0), Field::Dy.norm(12.0));
    let moved = rendered(&a);
    assert_eq!(moved.len(), still.len());
    let clear = |n: &NoteKey| (n.start as f64 / Q as f64 - half).abs() > 0.2;
    for (n, was) in moved.iter().zip(&still).filter(|(_, w)| clear(w)) {
        let up = if (was.start as f64) < half * Q as f64 { 0 } else { 12 };
        assert_eq!((n.start, n.pitch), (was.start, was.pitch + up), "{moved:?} from {still:?}");
    }
    assert!(still.iter().any(|n| clear(n) && n.start as f64 > half * Q as f64) && still[0].start < Q);
}

#[test]
fn a_note_removed_by_hand_stays_removed_while_its_shape_is_automated() {
    let whole = line(&[(0.0, 0.1), (3.0, 4.2)]);
    let gone = {
        let mut a = canvas_app(vec![whole.clone()]);
        a.view.shape_sel = vec![0];
        assert!(a.remove_note(0, 1));
        a.canvas.shapes[0].clone()
    };
    for (field, v) in [(Field::Dy, 5.0), (Field::Dx, 1.0)] {
        let (got, want) = driven_and_set(&gone, field, v);
        let (all, _) = driven_and_set(&whole, field, v);
        assert!(same(&got, &want) && got.len() < all.len(), "{field:?}: {got:?}, set by hand {want:?}, whole {all:?}");
    }
    // Unlocked and deleted: gone whatever moves it. (Locked, a scale gives the shape other notes,
    // and the mark counts only where one of them begins, by hand as by a row.)
    let a = canvas_app(vec![freed(whole.clone())]);
    let s = &a.canvas.shapes[0];
    let fewer = crate::model::note_grips::deleted_free(s, &a.notes_of(s), 2);
    for (field, v) in MOVES {
        let (got, want) = driven_and_set(&fewer, field, v);
        assert!(same(&got, &want) && got.len() + 1 == a.notes_of(s).len(), "{field:?}: {got:?}, set by hand {want:?}");
    }
}

#[test]
fn a_block_chord_keeps_its_notes_while_it_is_automated() {
    let block = Shape::of_block(0, crate::model::block::Block::new(Pt::new(0.0, 0.0), Pt::new(2.0, 4.0)));
    for (field, v) in MOVES {
        let (got, want) = driven_and_set(&block, field, v);
        assert!(!want.is_empty() && same(&got, &want), "{field:?}: {got:?}, set by hand {want:?}");
    }
}
