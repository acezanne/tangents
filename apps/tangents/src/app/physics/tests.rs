use super::*;
use crate::app::roll::tests_support::app;
use crate::model::matrix::{Row, Source, What};
use crate::model::shapes::{Anchor, Pt};
use crate::state::Editor;
use crate::ui::canvas::CanvasInput;

/// A zig-zag over the first 8 beats, between degrees 0 and 10.
fn zigzag(inst: usize) -> Shape {
    let pts = [(0.0, 0.0), (1.0, 10.0), (2.0, 2.0), (3.0, 9.0), (4.0, 0.0), (5.0, 0.0), (6.0, 10.0), (7.5, 4.0)];
    Shape::new(inst, pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect())
}

/// An app on the canvas with the zig-zag drawn and selected.
fn drawn() -> Tangents {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    let inst = a.studio.active;
    a.edit_shapes("draw", vec![zigzag(inst)]);
    a.view.shape_sel = vec![0];
    a
}

fn notes(a: &Tangents) -> Vec<(u8, i64)> {
    let mut v: Vec<(u8, i64)> = a.studio.rendered().into_iter().map(|r| (r.key.pitch, r.key.start)).collect();
    v.sort_unstable();
    v
}

fn row(a: &Tangents, id: u64) -> Row {
    a.projects.meta.matrix.rows.iter().find(|r| r.id == id).cloned().expect("the row")
}

fn tangent_rows(a: &Tangents) -> usize {
    a.projects.meta.matrix.rows.iter().filter(|r| matches!(r.source, Source::Tangent { .. })).count()
}

#[test]
fn a_notes_tangent_at_defaults_changes_nothing_and_moved_settings_move_the_notes() {
    let mut a = drawn();
    let plain = notes(&a);
    assert!(!plain.is_empty());
    // Added with its defaults, following the notes: the ball rides the curve, the notes as drawn.
    assert!(look_step(&mut a, "tangent:notes:0,0,0.5,1"));
    assert_eq!(a.canvas.shapes[0].tangents.len(), 1);
    assert!(a.canvas.shapes[0].tangents[0].notes);
    assert_eq!(notes(&a), plain, "defaults: bit-exact bypass");
    // Heavy, little friction: the notes leave the curve at its bends.
    let id = a.canvas.shapes[0].tangents[0].id;
    let _ = a.update(Message::Phys(PhysMsg::Set(id, Param::Inertia, 0.6)));
    let _ = a.update(Message::Phys(PhysMsg::Set(id, Param::Friction, 0.1)));
    let _ = a.update(Message::Phys(PhysMsg::Done));
    let moved = notes(&a);
    assert_ne!(moved, plain, "inertia moves the notes");
    // Gravity down pulls them lower on average.
    let mean = |v: &[(u8, i64)]| v.iter().map(|n| f64::from(n.0)).sum::<f64>() / v.len().max(1) as f64;
    let _ = a.update(Message::Phys(PhysMsg::Set(id, Param::Gravity, -0.8)));
    let _ = a.update(Message::Phys(PhysMsg::Done));
    assert!(mean(&notes(&a)) < mean(&moved), "gravity sags");
    // A ghost path shows (the shape selected); undo goes back to as drawn, redo again.
    assert_eq!(a.ball_paths().len(), 1);
    for _ in 0..8 {
        let _ = a.update(Message::Undo);
        if a.canvas.shapes.first().is_some_and(|s| s.tangents.is_empty()) {
            break;
        }
    }
    assert!(a.canvas.shapes[0].tangents.is_empty(), "undone");
    assert_eq!(notes(&a), plain);
    let _ = a.update(Message::Redo);
    assert_eq!(a.canvas.shapes[0].tangents.len(), 1, "redone");
}

#[test]
fn a_tangent_picks_a_control_and_its_settings_are_destinations_and_delete_takes_its_rows() {
    let mut a = drawn();
    let synth = a.studio.synth;
    // Picked through pick mode (the target icon, then the cutoff knob).
    assert!(look_step(&mut a, "tangent:cutoff:0,0.5,0.2,1"));
    let t = a.canvas.shapes[0].tangents[0].clone();
    assert!(!t.notes);
    let rows: Vec<Row> = a.projects.meta.matrix.rows.iter().filter(|r| r.source == Source::Tangent { id: t.id }).cloned().collect();
    assert_eq!(rows.len(), 1, "one row from the tangent");
    assert!(rows[0].targets.iter().any(|x| x.target.track == synth.0 && matches!(&x.target.what, What::Param { param, .. } if param == "cutoff")));
    // Its signal stays in 0..1 and differs from the plain shape's (the ball lags).
    let ball = a.row_signal_at(&rows[0], 0).expect("a signal");
    assert!(ball.iter().all(|v| (0.0..=1.0).contains(v)));
    let mut plain_row = rows[0].clone();
    plain_row.source = Source::Shape { index: 0 };
    let plain = a.row_signal_at(&plain_row, 0).expect("the shape");
    assert_eq!(plain.len(), ball.len());
    assert!(plain.iter().zip(&ball).any(|(x, y)| (x - y).abs() > 0.02), "the ball leaves the curve");
    // A second tangent with another target; both play.
    assert!(look_step(&mut a, "tangent:pan:0.5,0.3,0.5,0.5"));
    assert_eq!(a.canvas.shapes[0].tangents.len(), 2);
    assert_eq!(tangent_rows(&a), 2);
    // Their settings are offered as matrix destinations (notes tangents' are not).
    assert!(a.physics_offers().len() >= 8, "4 settings × 2 tangents");
    // Deleting the shape takes its tangents' rows with it; undo brings them back.
    a.edit_shapes("delete", Vec::new());
    assert_eq!(tangent_rows(&a), 0);
    let _ = a.update(Message::Undo);
    assert_eq!(tangent_rows(&a), 2);
}

#[test]
fn a_duplicated_shape_gets_tangents_of_its_own_with_rows_of_its_own() {
    let mut a = drawn();
    assert!(look_step(&mut a, "tangent:cutoff:0,0.5,0.2,1"));
    let mut shapes = a.canvas.shapes.clone();
    shapes.push(shapes[0].clone());
    a.edit_shapes("duplicate", shapes);
    let (x, y) = (a.canvas.shapes[0].tangents[0].id, a.canvas.shapes[1].tangents[0].id);
    assert_ne!(x, y, "new ids");
    for id in [x, y] {
        assert_eq!(a.projects.meta.matrix.rows.iter().filter(|r| r.source == Source::Tangent { id }).count(), 1);
    }
}

#[test]
fn a_row_transformer_changes_the_row_signal_and_defaults_leave_it_alone() {
    let mut a = drawn();
    let synth = a.studio.synth;
    let target = crate::model::matrix::Target { track: synth.0, what: What::Pan };
    let mut id = 0;
    a.edit_matrix("connect", |m| id = m.add_row(Source::Shape { index: 0 }, vec![target]).unwrap());
    let before = a.row_signal_at(&row(&a, id), 0).unwrap();
    let _ = a.update(Message::Phys(PhysMsg::Row(id, true)));
    assert!(row(&a, id).physics().is_some());
    assert_eq!(a.row_signal_at(&row(&a, id), 0).unwrap(), before, "defaults: bypass");
    let _ = a.update(Message::Phys(PhysMsg::Set(id, Param::Inertia, 0.7)));
    let _ = a.update(Message::Phys(PhysMsg::Done));
    assert_ne!(a.row_signal_at(&row(&a, id), 0).unwrap(), before, "inertia changes it");
    let _ = a.update(Message::Phys(PhysMsg::Row(id, false)));
    assert!(row(&a, id).physics().is_none());
}

/// The demo renders (ignored; `TANGENTS_PHYSICS_WAV=<dir>` writes them): the zig-zag over two
/// bars as drawn, with a notes tangent (heavy, slippery, a little gravity), and with a second
/// tangent on the cutoff as well.
#[test]
#[ignore = "writes demo audio when TANGENTS_PHYSICS_WAV is set"]
fn physics_demo_renders() {
    let Ok(dir) = std::env::var("TANGENTS_PHYSICS_WAV") else { return };
    let dir = std::path::PathBuf::from(dir);
    let mut a = drawn();
    if a.studio.total_ticks() < 2 * a.studio.ticks_per_bar() {
        let _ = a.update(Message::Canvas(CanvasInput::Bars(crate::model::bars::BarStep::Add)));
    }
    a.studio.bounce(&dir.join("physics-0-drawn.wav")).expect("bounced");
    assert!(look_step(&mut a, "tangent:notes:-0.3,0.55,0.15,0.9"));
    a.studio.bounce(&dir.join("physics-1-notes.wav")).expect("bounced");
    assert!(look_step(&mut a, "tangent:cutoff:0,0.75,0.1,0.6"));
    a.studio.bounce(&dir.join("physics-2-notes-and-cutoff.wav")).expect("bounced");
}

/// A bar with a filter curve derived from its shape, and "+1": the copy is linked, so the matrix
/// has the one row and the filter moves in the new bar as it does in the first; unlinked, the
/// copy has a row of its own.
#[test]
fn a_bar_added_plays_the_same_filter_curve_from_the_same_row_until_it_is_unlinked() {
    use crate::model::bars::BarStep;
    let mut a = drawn();
    a.studio.action("bars", |s, k| s.set_bars(k, 1)).unwrap();
    let inst = a.studio.active;
    let pts = [(0.0, 0.0), (1.0, 7.0), (2.5, 2.0), (3.5, 9.0)];
    a.edit_shapes("draw", vec![Shape::new(inst, pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect())]);
    a.view.shape_sel = vec![0];
    assert!(look_step(&mut a, "tangent:cutoff:0,0.5,0.2,1"));
    let _ = a.update(Message::Phys(PhysMsg::Order(a.canvas.shapes[0].tangents[0].id, 1)));
    let rows = a.projects.meta.matrix.rows.clone();
    let one = a.row_signal(&rows[0]).unwrap();
    for (step, times) in [(BarStep::Add, 2), (BarStep::Add, 3), (BarStep::Double, 6)] {
        let _ = a.update(Message::Canvas(CanvasInput::Bars(step)));
        assert_eq!((a.canvas.shapes.len(), a.studio.bars()), (times, times as i64));
        assert_eq!(a.projects.meta.matrix.rows, rows, "{step:?}: the one row");
        let all = a.row_signal(&rows[0]).unwrap();
        for k in 0..one.len() * times {
            let at = |s: &[f32], n: usize| soundcraft_mix::sample_signal(s, k as f64 / (one.len() * n) as f64);
            let (x, y) = (at(&all, times), at(&one, 1));
            assert!((x - y).abs() < 0.03, "{step:?} at {k}: {x} for {y}");
        }
    }
    let _ = a.update(Message::Canvas(CanvasInput::Unlink(1)));
    assert_eq!(tangent_rows(&a), 2, "unlinked: a row of its own");
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.matrix.rows, rows);
}
