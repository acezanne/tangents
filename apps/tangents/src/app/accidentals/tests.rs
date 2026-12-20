//! Accidentals in the app: shift + scroll and shift + drag on a note handle, one undo step
//! each, the notes that play carrying them, kept with the project and through a copy.

use super::super::roll::tests_support::app;
use super::{NONE_OFF, readout};
use crate::app::{Message, Projects, Tangents};
use crate::model::note_grips::accidental::{accidental_at, is_off, stepped};
use crate::model::shapes::{Pt, Shape, smooth};
use crate::model::transform::Mods;
use crate::state::{CanvasTool, Editor};
use crate::ui::canvas::CanvasInput;
use iced::Point;

fn canvas_app(a: &mut Tangents, shapes: Vec<Shape>) {
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.edit_shapes("setup", shapes);
    a.studio.reset_history();
    a.view.shape_sel = vec![0];
}

/// A rise of a line a beat over four beats (a tenth over the lines).
fn rise() -> Shape {
    Shape::new(0, smooth(&[Pt::new(0.0, 0.1), Pt::new(2.0, 2.1), Pt::new(4.0, 4.1)]))
}

const SHIFT: Mods = Mods { shift: true, alt: false, cmd: false, ctrl: false };

fn at(a: &Tangents, p: Pt) -> Point {
    let (x, y) = a.canvas_view().to_screen(p);
    Point::new(x, y)
}

/// Shape `i`'s notes: (start, pitch, accidental).
fn notes(a: &Tangents, i: usize) -> Vec<(i64, u8, i8)> {
    a.note_grips_of(i).unwrap().1.iter().map(|n| (n.key.start, n.key.pitch, n.acc)).collect()
}

/// Shape `i`'s note `k`: where its handle is (on the canvas, on the screen) and the time it
/// is read at.
fn handle(a: &Tangents, i: usize, k: usize) -> (Pt, Point, f64) {
    let (s, n) = a.note_grips_of(i).unwrap();
    let p = crate::model::note_grips::spot(&s, &n[k]);
    (p, at(a, p), n[k].from)
}

fn wheel(a: &mut Tangents, at: Point, up: bool, mods: Mods) {
    let dy = if up { -16.0 } else { 16.0 };
    let _ = a.update(Message::Canvas(CanvasInput::Wheel { at, dx: 0.0, dy, zoom: false, lines: true, mods }));
}

/// What plays: instrument 0's rendered notes (start, pitch).
fn played(a: &Tangents) -> Vec<(i64, u8)> {
    let mut v: Vec<(i64, u8)> = a.studio.rendered().into_iter().filter(|r| r.inst == 0).map(|r| (r.key.start, r.key.pitch)).collect();
    v.sort_unstable();
    v
}

#[test]
fn shift_scroll_on_a_handle_steps_its_note_off_the_scale_one_undo_step_a_burst() {
    let mut a = app();
    canvas_app(&mut a, vec![rise()]);
    let scale = a.inst_scale(0);
    let before = notes(&a, 0);
    let anchors = a.canvas.shapes[0].anchors.len();
    let k = 2;
    let (_, h, from) = handle(&a, 0, k);
    let base = before[k].1;
    let (one, two) = (stepped(&scale, base, 0, 1).unwrap(), stepped(&scale, base, 0, 2).unwrap());
    assert!(one > 0 && two > one);
    wheel(&mut a, h, true, SHIFT);
    let now = notes(&a, 0);
    assert_eq!(now[k], (before[k].0, (i16::from(base) + i16::from(one)) as u8, one));
    assert!(is_off(&scale, now[k].1), "off the scale");
    assert!(now.iter().zip(&before).enumerate().all(|(i, (n, b))| i == k || n == b), "the others as they were");
    assert_eq!(a.status.as_ref().map(|s| s.0.clone()), Some(readout(now[k].1, one)));
    // The curve is where it was: the handle too (an anchor was put under it).
    assert_eq!(handle(&a, 0, k).1, h);
    assert!(a.canvas.shapes[0].anchors.len() <= anchors + 1);
    // What plays carries it, and the canvas' own notes (the quiet layer).
    assert_eq!(played(&a), now.iter().map(|n| (n.0, n.1)).collect::<Vec<_>>());
    assert!(a.rendered_marks().iter().any(|m| m.pitch == now[k].1 && m.degree.fract() != 0.0), "drawn between the lines");
    // The handle shows it: raised, off the scale.
    let shown = a.shown_note_grips(false).unwrap();
    assert_eq!((shown[k].acc, shown[k].off), (one, true));
    assert!(shown.iter().enumerate().all(|(i, g)| i == k || (g.acc == 0 && !g.off)));
    // On up in the same burst, then all of it is one undo step.
    wheel(&mut a, h, true, SHIFT);
    assert_eq!(notes(&a, 0)[k].2, two);
    let _ = a.update(Message::Undo);
    assert_eq!(notes(&a, 0), before, "one undo step");
    assert_eq!(played(&a), before.iter().map(|n| (n.0, n.1)).collect::<Vec<_>>());
    let _ = a.update(Message::Redo);
    assert_eq!(notes(&a, 0)[k].2, two);
    // After a rest a new burst: down two is back on its line, and the mark is gone.
    a.accidental.rest();
    wheel(&mut a, h, false, SHIFT);
    assert_eq!(notes(&a, 0)[k].2, one);
    wheel(&mut a, h, false, SHIFT);
    assert_eq!(notes(&a, 0), before, "back through its own pitch: no accidental");
    assert!(a.canvas.shapes[0].anchors.iter().all(|x| x.note.is_none()));
    assert_eq!(a.status.as_ref().map(|s| s.0.clone()), Some(readout(base, 0)));
    // On down: lowered.
    wheel(&mut a, h, false, SHIFT);
    let low = notes(&a, 0)[k];
    assert!(low.2 < 0 && is_off(&scale, low.1));
    assert_eq!(accidental_at(&a.canvas.shapes[0], from), low.2);
    let _ = a.update(Message::Undo);
    assert_eq!(notes(&a, 0)[k].2, two, "the second burst is its own step");
}

#[test]
fn shift_scroll_off_a_handle_scrolls_as_ever_and_alt_keeps_its_timing() {
    let mut a = app();
    canvas_app(&mut a, vec![rise()]);
    let before = notes(&a, 0);
    let (_, h, from) = handle(&a, 0, 1);
    // Off every handle and the curve: nothing of the shape changes.
    let away = Point::new(h.x + 60.0, h.y + 120.0);
    let scroll = a.view.canvas_scroll_y;
    wheel(&mut a, away, true, SHIFT);
    wheel(&mut a, away, false, SHIFT);
    assert_eq!(notes(&a, 0), before);
    assert_eq!(a.view.canvas_scroll_y, scroll);
    assert!(a.status.is_none());
    // Sideways there (as shift turns a wheel on some systems): the view goes along.
    let x = a.view.vp.x_of(0);
    let _ = a.update(Message::Canvas(CanvasInput::Wheel { at: away, dx: 48.0, dy: 0.0, zoom: false, lines: true, mods: SHIFT }));
    assert!(a.view.vp.x_of(0) != x || a.view.vp.scroll_x == 0.0);
    assert_eq!(notes(&a, 0), before);
    // On a handle a sideways wheel steps the note all the same.
    let _ = a.update(Message::Canvas(CanvasInput::Wheel { at: h, dx: -16.0, dy: 0.0, zoom: false, lines: true, mods: SHIFT }));
    assert!(notes(&a, 0)[1].2 > 0);
    // Alt + shift over a handle is still its move by the grid; alt alone its timing.
    a.accidental.rest();
    let _ = a.update(Message::Undo);
    wheel(&mut a, h, true, Mods { alt: true, ..Mods::default() });
    assert_eq!(a.curve_note_nudge(0, from), Some(1.0));
    assert_eq!(notes(&a, 0).iter().map(|n| n.2).collect::<Vec<_>>(), vec![0; before.len()]);
    // The handle shows the offset on its mark.
    assert_eq!(a.shown_note_grips(false).unwrap()[1].nudge, Some(1.0));
}

#[test]
fn shift_drag_of_a_handle_sets_the_accidental_by_the_pointer_and_leaves_the_curve() {
    let mut a = app();
    canvas_app(&mut a, vec![rise()]);
    let scale = a.inst_scale(0);
    let before = notes(&a, 0);
    let shape = a.canvas.shapes[0].clone();
    let k = 1;
    let (p, h, from) = handle(&a, 0, k);
    let base = before[k].1;
    let per = a.per_semitone();
    // So many semitones up or down on the screen (and well to the side: that part is nothing).
    let to = |a: &Tangents, semis: f64| at(a, Pt::new(p.t + 0.7, p.d + semis * per));
    let up = stepped(&scale, base, 0, 1).unwrap();
    let down = stepped(&scale, base, 0, -1).unwrap();
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: h, mods: SHIFT, double: false }));
    let p1 = to(&a, f64::from(up) + 0.2);
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: p1, mods: SHIFT }));
    assert_eq!(notes(&a, 0)[k], (before[k].0, (i16::from(base) + i16::from(up)) as u8, up));
    assert_eq!(a.status.as_ref().map(|s| s.0.clone()), Some(readout(notes(&a, 0)[k].1, up)));
    // Back at its own pitch within the drag: no accidental, the shape exactly as it was.
    let p0 = to(&a, 0.1);
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: p0, mods: SHIFT }));
    assert_eq!(notes(&a, 0), before);
    assert_eq!(a.canvas.shapes[0], shape);
    // Down: lowered. Let go there.
    let p2 = to(&a, f64::from(down) - 0.2);
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: p2, mods: SHIFT }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: p2 }));
    let now = notes(&a, 0);
    assert_eq!(now[k], (before[k].0, (i16::from(base) + i16::from(down)) as u8, down));
    assert!(is_off(&scale, now[k].1));
    assert!(now.iter().zip(&before).enumerate().all(|(i, (n, b))| i == k || n == b), "no other note moved: {now:?}");
    assert_eq!(handle(&a, 0, k).1, h, "the handle stays on the curve");
    assert_eq!(played(&a), now.iter().map(|n| (n.0, n.1)).collect::<Vec<_>>());
    // One undo step for the whole drag.
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0], shape);
    assert_eq!(notes(&a, 0), before);
    let _ = a.update(Message::Redo);
    assert_eq!(accidental_at(&a.canvas.shapes[0], from), down);
    // A drag without shift from there moves the note as ever, its accidental with it.
    let (q, h2, _) = handle(&a, 0, k);
    let up_a_line = at(&a, Pt::new(q.t, q.d + 1.0));
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: h2, mods: Mods::default(), double: false }));
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: up_a_line, mods: Mods::default() }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: up_a_line }));
    let (_, g) = a.note_grips_of(0).unwrap();
    let n = g.iter().find(|n| n.acc != 0).expect("still marked");
    assert_eq!((n.acc, i16::from(n.key.pitch)), (down, i16::from(scale.pitch(n.line).unwrap()) + i16::from(down)));
    // With a drawing tool the handles are taken too.
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
    a.view.shape_sel = vec![0];
    let (_, h3, from3) = handle(&a, 0, 0);
    wheel(&mut a, h3, true, SHIFT);
    assert!(accidental_at(&a.canvas.shapes[0], from3) > 0);
}

#[test]
fn a_chromatic_scale_has_nothing_off_it_and_the_toast_says_so() {
    let mut a = app();
    canvas_app(&mut a, vec![rise()]);
    let _ = a.update(Message::SetMode("chromatic".into()));
    a.studio.reset_history();
    assert_eq!(a.inst_scale(0).len(), 12);
    let shape = a.canvas.shapes[0].clone();
    let (p, h, _) = handle(&a, 0, 1);
    wheel(&mut a, h, true, SHIFT);
    assert_eq!(a.canvas.shapes[0], shape);
    assert_eq!(a.status.as_ref().map(|s| s.0.as_str()), Some(NONE_OFF));
    a.status = None;
    let to = at(&a, Pt::new(p.t, p.d + 3.0));
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: h, mods: SHIFT, double: false }));
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: to, mods: SHIFT }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: to }));
    assert_eq!(a.canvas.shapes[0], shape);
    assert_eq!(a.status.as_ref().map(|s| s.0.as_str()), Some(NONE_OFF));
    assert!(!a.studio.engine.can_undo(), "nothing to undo");
}

#[test]
fn every_selected_shape_takes_them_and_a_key_change_a_copy_and_the_project_keep_them() {
    use crate::model::project::Store;
    let root = crate::tempdir::TempDir::new("tangents-accidentals");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let low = Shape::new(0, smooth(&[Pt::new(0.0, -3.9), Pt::new(2.0, -1.9), Pt::new(4.0, 0.1)]));
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    a.sync();
    canvas_app(&mut a, vec![rise(), low]);
    a.view.shape_sel = vec![0, 1];
    // A note of each, both selected.
    let (_, h0, f0) = handle(&a, 0, 1);
    let (_, h1, f1) = handle(&a, 1, 2);
    wheel(&mut a, h0, true, SHIFT);
    a.accidental.rest();
    wheel(&mut a, h1, false, SHIFT);
    a.accidental.rest();
    let (a0, a1) = (accidental_at(&a.canvas.shapes[0], f0), accidental_at(&a.canvas.shapes[1], f1));
    assert!(a0 > 0 && a1 < 0);
    let all = |a: &Tangents| -> Vec<(i64, u8)> {
        let mut v: Vec<(i64, u8)> = notes(a, 0).into_iter().chain(notes(a, 1)).map(|n| (n.0, n.1)).collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    assert_eq!(played(&a), all(&a));
    // Another scale: the same offsets over its pitches, in what plays too.
    let lines: Vec<i64> = a.note_grips_of(0).unwrap().1.iter().map(|n| n.line).collect();
    let _ = a.update(Message::SetMode("major".into()));
    let scale = a.inst_scale(0);
    let now = notes(&a, 0);
    assert_eq!(now[1].2, a0);
    assert_eq!(i16::from(now[1].1), i16::from(scale.pitch(lines[1]).unwrap()) + i16::from(a0));
    assert_eq!(played(&a), all(&a));
    // A copy pasted: the mark is on its anchors.
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Copy);
    a.player.locate(a.studio.samples_at(a.studio.ticks_per_bar() + 240));
    let _ = a.update(Message::Paste);
    assert_eq!(a.canvas.shapes.len(), 3);
    assert_eq!(a.canvas.shapes[2].anchors.iter().filter_map(|x| x.note.and_then(|m| m.accidental)).collect::<Vec<_>>(), vec![a0]);
    // Kept with the project.
    a.projects.save(&mut a.studio).unwrap();
    let want = played(&a);
    let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let b = Tangents::with(again, p2);
    assert_eq!(accidental_at(&b.canvas.shapes[0], f0), a0);
    assert_eq!(accidental_at(&b.canvas.shapes[1], f1), a1);
    assert_eq!(played(&b), want);
    let _ = std::fs::remove_dir_all(root);
}
