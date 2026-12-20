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

/// A stroke of the knife with `mods` held.
fn stroke(a: &mut Tangents, from: Point, to: Point, mods: Mods) {
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: from, mods, double: false }));
    for k in 1..=4 {
        let f = k as f32 / 4.0;
        let p = Point::new(from.x + (to.x - from.x) * f, from.y + (to.y - from.y) * f);
        let _ = a.update(Message::Canvas(CanvasInput::Drag { at: p, mods }));
    }
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: to }));
}

fn ctrl() -> Mods {
    Mods { ctrl: true, ..Mods::default() }
}

#[test]
fn a_stroke_takes_out_the_notes_it_crosses_between_their_handles_and_the_rest_stays_as_shapes() {
    let mut a = canvas_app();
    a.edit_shapes("setup", shapes());
    a.studio.reset_history();
    let before = rendered(&a);
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Knife));
    // The run's notes, where each begins on it; the held line is one note.
    let (_, run) = a.note_grips_of(0).unwrap();
    assert!(run.len() >= 4 && a.note_grips_of(1).unwrap().1.len() == 1, "{run:?}");
    let k = 2;
    let (from, next) = (run[k].from, run[k + 1].from);
    // While it is dragged the stroke shows (dashed, from the press to the pointer).
    let (p, q) = (at(&a, (from + next) / 2.0, -1.0), at(&a, (from + next) / 2.0, 7.0));
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods: Mods::default(), double: false }));
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: q, mods: Mods::default() }));
    assert!(matches!(a.canvas.drag, Some(crate::app::canvas::CanvasDrag::Knife { from, to, fine: false }) if from == p && to == q));
    assert_eq!(a.canvas.shapes, shapes(), "nothing is cut before it is let go");
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: q }));
    // The run in two pieces, the stretch between the two handles gone; the line (one note)
    // all gone.
    assert_eq!(a.canvas.shapes.len(), 2, "{:?}", a.canvas.shapes);
    let (l, r) = (&a.canvas.shapes[0], &a.canvas.shapes[1]);
    assert!((l.anchors.last().unwrap().at.t - from).abs() < 1e-3 && (r.anchors[0].at.t - next).abs() < 1e-3, "from {from} to {next}: {:?} {:?}", l.anchors, r.anchors);
    assert!((l.anchors[0].at.t, r.anchors.last().unwrap().at.t) == (0.0, 4.0), "the ends where they were");
    // The notes: that one of the run and the line's gone, every other as it was.
    let line = before.iter().copied().max_by_key(|n| n.length).unwrap();
    let want: Vec<NoteKey> = before.iter().copied().filter(|n| *n != run[k].key && *n != line).collect();
    assert_eq!(rendered(&a), want, "without {:?} and {line:?}", run[k].key);
    assert!(a.view.shape_sel.is_empty());
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes, shapes(), "the whole stroke one undo step");
    assert!(!a.studio.engine.can_undo());
    let _ = a.update(Message::Redo);
    assert_eq!(a.canvas.shapes.len(), 2);
    // Across the first note: its stretch begins with the shape; across the last: to its end.
    let _ = a.update(Message::Undo);
    let (p, q) = (at(&a, run[1].from / 2.0, -1.0), at(&a, run[1].from / 2.0, 5.0));
    stroke(&mut a, p, q, Mods::default());
    assert!((a.canvas.shapes[0].anchors[0].at.t - run[1].from).abs() < 1e-3, "{:?}", a.canvas.shapes[0].anchors);
    let n = run.len();
    let (p, q) = (at(&a, 3.99, 2.0), at(&a, 3.99, 5.0));
    stroke(&mut a, p, q, Mods::default());
    assert!((a.canvas.shapes[0].anchors.last().unwrap().at.t - run[n - 1].from).abs() < 1e-3, "{:?}", a.canvas.shapes[0].anchors);
}

#[test]
fn with_ctrl_a_stroke_takes_out_only_the_stretch_between_two_curve_points() {
    let mut a = canvas_app();
    let pts = [(0.0, 0.1), (1.0, 2.1), (2.0, 0.1), (3.0, 2.1), (4.0, 0.1)];
    let mut zig = Shape::new(0, pts.iter().map(|p| Anchor::corner(Pt::new(p.0, p.1))).collect());
    zig.anchors[3].note = Some(crate::model::shapes::NoteMark { nudge_ms: Some(6.0), ..Default::default() });
    a.edit_shapes("setup", vec![zig.clone()]);
    a.studio.reset_history();
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Knife));
    // Across the second segment, a little way along it.
    let (p, q) = (at(&a, 1.2, 0.0), at(&a, 1.2, 3.0));
    stroke(&mut a, p, q, ctrl());
    assert_eq!(a.canvas.shapes.len(), 2);
    assert_eq!(a.canvas.shapes[0].anchors, zig.anchors[..2].to_vec(), "up to the point before the crossing");
    assert_eq!(a.canvas.shapes[1].anchors, zig.anchors[2..].to_vec(), "from the point after it, its notes' marks with it");
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes, vec![zig.clone()], "one undo step");
    // Ctrl taken up while the stroke is held counts: it cuts by what is held when let go.
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods: Mods::default(), double: false }));
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: q, mods: Mods::default() }));
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: q, mods: ctrl() }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: q }));
    assert_eq!(a.canvas.shapes[1].anchors, zig.anchors[2..].to_vec());
    // Without ctrl the same stroke takes the whole note (to the next handle), more than that.
    let _ = a.update(Message::Undo);
    stroke(&mut a, p, q, Mods::default());
    let left: usize = a.canvas.shapes.iter().map(|s| s.anchors.len()).sum();
    let ends: Vec<f64> = a.canvas.shapes.iter().flat_map(|s| [s.anchors[0].at.t, s.anchors.last().unwrap().at.t]).collect();
    assert!(!ends.contains(&1.0) || !ends.contains(&2.0), "not the curve points' stretch: {ends:?} ({left} points left)");
}

#[test]
fn the_knife_shows_its_landmarks_and_steps_curves_and_shapes_going_round_are_cut_as_they_show() {
    let mut a = canvas_app();
    a.studio.action("bars", |s, k| s.set_bars(k, 1)).unwrap();
    a.sync();
    // Steps (two levels), a modulation curve, and a rise that goes round the end of the bar.
    let steps = Shape::new(0, [(0.0, 1.0), (1.0, 1.0), (1.0, 3.0), (2.0, 3.0)].iter().map(|p| Anchor::corner(Pt::new(p.0, p.1))).collect());
    let curve = Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 8.0)), Anchor::corner(Pt::new(1.0, 9.0)), Anchor::corner(Pt::new(2.0, 8.0))]).on_layer(0, true);
    let round = Shape { wrap: true, ..Shape::new(0, vec![Anchor::corner(Pt::new(3.0, -4.9)), Anchor::corner(Pt::new(5.0, -2.9))]) };
    a.edit_shapes("setup", vec![steps.clone(), curve.clone(), round.clone()]);
    a.set_steps(&[0], true);
    assert!(a.canvas.shapes[0].stairs.is_some());
    a.studio.reset_history();
    assert_eq!(a.knife_view(), None, "only while the knife is the tool");
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Knife));
    let marks = a.knife_view().expect("the knife's landmarks");
    let notes: usize = [0, 2].iter().map(|i| a.note_grips_of(*i).unwrap().1.len()).sum();
    assert_eq!((marks.shapes.clone(), marks.points.clone(), marks.notes.len()), (vec![0, 1, 2], vec![1], notes), "a handle a note; the curve by its points");
    assert!(a.note_handles(false).is_none(), "marks only: no handle to drag with the knife");
    // A locked instrument's shapes are out of it.
    let t = a.studio.instruments()[0].track;
    a.projects.toggle_view_flag(t, false);
    assert_eq!(a.knife_view().unwrap().shapes, vec![1]);
    a.projects.toggle_view_flag(t, false);
    // The curve: across its second segment, that segment goes (no ctrl needed).
    let (p, q) = (at(&a, 1.5, 7.0), at(&a, 1.5, 10.0));
    stroke(&mut a, p, q, Mods::default());
    assert_eq!(a.canvas.shapes.len(), 3);
    assert!(a.canvas.shapes[1].mod_curve && a.canvas.shapes[1].anchors == curve.anchors[..2].to_vec());
    // The steps: across the second level, it goes with its upright; the first stays, drawn
    // as it is, no longer "steps".
    let (p, q) = (at(&a, 1.5, 2.0), at(&a, 1.5, 4.0));
    stroke(&mut a, p, q, Mods::default());
    assert_eq!(a.canvas.shapes.len(), 3);
    let first = &a.canvas.shapes[0];
    assert!(first.stairs.is_none() && first.bounds().map(|b| (b.0, b.1, b.2, b.3)) == Some((0.0, 1.0, 1.0, 1.0)), "{first:?}");
    // The shape that goes round, crossed where it shows at the start (its part past the end):
    // the note that begins there (at the start, as it sounds) goes. What is left before the
    // end lies inside; what is left past it now lies at the start; neither goes round any more.
    let before = a.note_grips_of(2).unwrap().1.len();
    let (p, q) = (at(&a, 0.2, -5.0), at(&a, 0.2, -2.0));
    stroke(&mut a, p, q, Mods::default());
    let left: Vec<(f64, f64, bool)> = a.canvas.shapes[2..].iter().map(|s| s.bounds().map(|b| (b.0, b.1, s.wrap)).unwrap()).collect();
    assert_eq!(left, vec![(3.0, 4.0, false), (0.5, 1.0, false)], "up to the end, and from the next note on, at the start");
    let now: usize = (2..a.canvas.shapes.len()).filter_map(|i| a.note_grips_of(i)).map(|g| g.1.len()).sum();
    assert_eq!(now, before - 1, "one note gone");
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
    // A click on the stroke where it passes x 420: cut in two there, nothing taken away.
    let v = a.canvas_view();
    let shown = a.shown_shape(0).unwrap();
    let c = cut::crossings(&shown, (420.0, 100.0), (420.0, 320.0), move |q| v.to_screen(q))[0];
    let (x, y) = v.to_screen(cut::point_on(&shown, c).unwrap());
    gesture(&mut a, Point::new(x, y), Point::new(x, y));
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
