use super::*;
use crate::app::Message;
use crate::app::roll::tests_support::app;
use crate::model::shapes::{Anchor, Pt};
use crate::model::transform::Mods;
use crate::ui::canvas::CanvasInput;
use crate::ui::drums::DrumInput;
use crate::ui::piano_roll::RollInput;

fn canvas_app() -> Tangents {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    a
}

fn at(a: &Tangents, t: f64, d: f64) -> Point {
    let (x, y) = a.canvas_view().to_screen(Pt::new(t, d));
    Point::new(x, y)
}

fn gesture(a: &mut Tangents, from: Point, to: Point) {
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: from, mods: Mods::default(), double: false }));
    for k in 1..=4 {
        let f = k as f32 / 4.0;
        let p = Point::new(from.x + (to.x - from.x) * f, from.y + (to.y - from.y) * f);
        let _ = a.update(Message::Canvas(CanvasInput::Drag { at: p, mods: Mods::default() }));
    }
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: to }));
}

/// `notes` with each pair on one pitch meeting at `cut` joined into one.
fn joined(notes: &[NoteKey], cut: i64) -> Vec<NoteKey> {
    let mut out: Vec<NoteKey> = Vec::new();
    for n in notes {
        match out.iter_mut().find(|m| m.pitch == n.pitch && m.end() == cut && n.start == cut) {
            Some(m) => m.length += n.length,
            None => out.push(*n),
        }
    }
    out.sort();
    out
}

fn rendered(a: &Tangents) -> Vec<NoteKey> {
    let mut v: Vec<NoteKey> = a.studio.rendered().into_iter().map(|r| r.key).collect();
    v.sort();
    v
}

/// A rising run (a diagonal over two bars) and a held line over it.
fn shapes() -> Vec<Shape> {
    vec![
        Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(4.0, 3.9))]),
        Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 6.0)), Anchor::corner(Pt::new(4.0, 6.0))]),
    ]
}

#[test]
fn a_click_cuts_a_shape_in_two_on_the_grid_and_the_notes_stay() {
    let mut a = canvas_app();
    a.edit_shapes("setup", shapes());
    let before = rendered(&a);
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Knife));
    // A little off a grid line: snap puts the cut on it.
    let p = at(&a, 1.53, 1.53 * 3.9 / 4.0);
    gesture(&mut a, p, p);
    assert_eq!(a.canvas.shapes.len(), 3, "the run in two, the line untouched");
    let (l, r) = (&a.canvas.shapes[0], &a.canvas.shapes[1]);
    assert!((l.anchors.last().unwrap().at.t - 1.5).abs() < 1e-3, "cut on the grid line: {:?}", l.anchors);
    assert!((r.anchors[0].at.t - 1.5).abs() < 1e-3);
    // A note across the cut is two, meeting there; joined, every note as it was.
    assert_eq!(joined(&rendered(&a), 1440), before, "every note as it was");
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes, shapes(), "one undo step");
}

#[test]
fn a_stroke_cuts_every_shape_it_crosses_and_a_held_note_becomes_two() {
    let mut a = canvas_app();
    a.edit_shapes("setup", shapes());
    let before = rendered(&a);
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Knife));
    let (p, q) = (at(&a, 2.0, -1.0), at(&a, 2.0, 7.0));
    gesture(&mut a, p, q);
    assert_eq!(a.canvas.shapes.len(), 4);
    let after = rendered(&a);
    // Held notes across the cut (beat 2) are two now, meeting there; joined again, the notes
    // are the same as before.
    let cut = 2 * soundcraft_time::TICKS_PER_QUARTER;
    let split = after.iter().filter(|n| n.end() == cut && after.iter().any(|m| m.pitch == n.pitch && m.start == cut)).count();
    assert!(split >= 1, "the held line's note: {after:?}");
    assert_eq!(joined(&after, cut), before);
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes.len(), 2, "the whole stroke one undo step");
    let _ = a.update(Message::Redo);
    assert_eq!(a.canvas.shapes.len(), 4);
}

#[test]
fn a_brush_strokes_ink_and_smoothing_survive_the_cut_and_a_reopen() {
    use crate::app::Projects;
    use crate::model::project::Store;
    let root = crate::tempdir::TempDir::new("knife-ink");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    let _ = a.update(Message::Roll(RollInput::Resized(iced::Size::new(1000.0, 600.0))));
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    a.view.brush_expression = 0.8;
    let pts: Vec<Point> = (0..60).map(|i| Point::new(120.0 + i as f32 * 10.0, 200.0 + (i as f32 * 0.3).sin() * 20.0)).collect();
    let times: Vec<f32> = (0..60).map(|i| i as f32 * if i < 30 { 0.004 } else { 0.03 }).collect();
    let s = a.brush_shape(&pts, &times, true);
    a.edit_shapes("draw", vec![s.clone()]);
    let before = rendered(&a).len();
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Knife));
    a.view.snap = false;
    gesture(&mut a, Point::new(420.0, 100.0), Point::new(420.0, 320.0));
    assert_eq!(a.canvas.shapes.len(), 2);
    for p in &a.canvas.shapes {
        let ink = p.ink.as_deref().expect("each piece keeps its ink");
        assert_eq!((ink.amount, ink.nib), (0.8, None));
        assert!((crate::model::tidy::Tidy::of(p).smooth - 0.1).abs() < 1e-6, "and its smoothing");
    }
    // Quick first, slow after: the first piece thinner than the second.
    let mean = |s: &Shape| s.ink.as_ref().map_or(0.0, |i| i.speed.iter().sum::<f32>() / i.speed.len() as f32);
    assert!(mean(&a.canvas.shapes[0]) < mean(&a.canvas.shapes[1]));
    let n = rendered(&a).len();
    assert!(n + 1 >= before, "no note lost: {before} then {n}");
    a.projects.save(&mut a.studio).unwrap();
    let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let b = Tangents::with(again, p2);
    assert_eq!(b.canvas.shapes, a.canvas.shapes, "the pieces as they were");
}

#[test]
fn locked_out_of_reach_a_click_on_empty_canvas_cuts_nothing() {
    let mut a = canvas_app();
    a.edit_shapes("setup", shapes());
    a.studio.reset_history();
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Knife));
    let p = at(&a, 3.0, -3.0);
    gesture(&mut a, p, p);
    assert_eq!(a.canvas.shapes, shapes());
    assert!(!a.studio.engine.can_undo(), "no step");
}

#[test]
fn the_knife_halves_a_drum_hit_and_again_down_to_a_64th() {
    let mut a = app();
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Knife));
    let t = a.studio.drums;
    a.studio.action("hit", |s, k| s.add_drum_hits(k, t, &[(1, 0, 240, 100, 0)])).unwrap();
    let y = crate::model::drums::row_top(1) + 4.0;
    let click = |a: &mut Tangents, tick: i64| {
        let x = a.view.vp.x_of(tick) + 1.0;
        let _ = a.update(Message::Drums(DrumInput::Press { shift: false, at: Point::new(x, y) }));
        let _ = a.update(Message::Drums(DrumInput::Release));
    };
    let row1 = |a: &Tangents| {
        let mut v: Vec<(i64, i64, u8)> = a.studio.drum_hits_full(t).into_iter().filter(|h| h.0 == 1).map(|h| (h.1, h.2, h.3)).collect();
        v.sort_unstable();
        v
    };
    click(&mut a, 0);
    assert_eq!(row1(&a), vec![(0, 120, 100), (120, 120, 100)], "two hits at half the spacing, as loud");
    click(&mut a, 130);
    assert_eq!(row1(&a), vec![(0, 120, 100), (120, 60, 100), (180, 60, 100)], "a 64th each");
    assert_eq!(SHORTEST, 60);
    click(&mut a, 125);
    assert_eq!(row1(&a).len(), 3, "no shorter");
    let _ = a.update(Message::Undo);
    assert_eq!(row1(&a), vec![(0, 120, 100), (120, 120, 100)], "each cut one undo step");
    // An empty cell: nothing drawn.
    click(&mut a, 960);
    assert_eq!(row1(&a).len(), 2);
}

#[test]
fn the_knife_halves_a_piano_roll_note_at_its_middle() {
    let mut a = app();
    let n = NoteKey { pitch: 60, start: 480, length: 960 };
    a.studio.action("note", |s, k| s.add_notes_with(k, &[(n, 77)])).unwrap();
    a.notes = a.studio.notes();
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Knife));
    a.view.editor = Editor::Canvas;
    // Through the piano roll's press (a lane's is the same), off the note's middle.
    a.view.editor = Editor::Roll;
    let v = a.view.roll();
    let p = Point::new(v.vp.x_of(600) + 1.0, v.y_of(60) + 2.0);
    a.view.editor = Editor::Canvas;
    let _ = a.update(Message::Roll(RollInput::Press { at: p, shift: false }));
    let _ = a.update(Message::Roll(RollInput::Release { at: p }));
    let mut got = a.studio.hand_notes_of(a.studio.synth_clip);
    got.sort();
    assert_eq!(got, vec![(NoteKey { length: 480, ..n }, 77), (NoteKey { start: 960, length: 480, ..n }, 77)]);
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.hand_notes_of(a.studio.synth_clip), vec![(n, 77)], "one undo step");
    assert_eq!(halves(NoteKey { length: SHORTEST, ..n }), None, "too short to halve");
}
