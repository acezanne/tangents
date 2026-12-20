//! Shapes copied, cut and pasted on the canvas stay shapes: on the track picked, visible,
//! selected, their notes rendered from them.

use super::super::roll::tests_support::app;
use super::*;
use crate::app::Message;
use crate::model::shapes::{Pt, smooth};
use crate::state::CanvasTool;
use crate::ui::canvas::CanvasInput;

/// A canvas of four bars with two instruments, `shapes` on it, the first selected.
fn canvas_app(shapes: Vec<Shape>) -> Tangents {
    let mut a = app();
    a.studio.action("bars", |s, k| s.set_bars(k, 4)).unwrap();
    a.sync();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    let _ = a.update(Message::AddInstrument);
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.edit_shapes("setup", shapes);
    a.studio.reset_history();
    a.view.focus = Focus::Notes;
    a.view.shape_sel = vec![0];
    a
}

fn rise(inst: usize, from: f64) -> Shape {
    Shape::new(inst, smooth(&[Pt::new(from, 0.1), Pt::new(from + 1.0, 2.1), Pt::new(from + 2.0, 4.1)]))
}

/// The playhead in bar `bar` (from 0), then cmd v.
fn paste_in_bar(a: &mut Tangents, bar: i64) {
    a.player.locate(a.studio.samples_at(bar * a.studio.ticks_per_bar() + 240));
    let _ = a.update(Message::Paste);
}

/// Instrument `i`'s notes: (rendered from shapes, placed by hand).
fn notes_of(a: &Tangents, i: usize) -> (usize, usize) {
    let clip = a.studio.instruments()[i].clip;
    (a.studio.rendered_notes_of(clip).len(), a.studio.hand_notes_of(clip).len())
}

#[test]
fn a_shape_copied_on_one_track_and_pasted_on_another_is_a_shape_there_with_its_notes() {
    let mut a = canvas_app(vec![rise(0, 0.5)]);
    let (n, _) = notes_of(&a, 0);
    assert!(n > 0, "the shape plays");
    let _ = a.update(Message::Copy);
    // The other canvas track, picked in the list (its own shapes selected: none).
    let _ = a.update(Message::CanvasInst(1));
    assert_eq!(a.studio.active, 1);
    paste_in_bar(&mut a, 0);
    assert_eq!(a.canvas.shapes.len(), 2, "a shape, not notes");
    let made = &a.canvas.shapes[1];
    assert_eq!((made.inst, made.anchors.clone()), (1, a.canvas.shapes[0].anchors.clone()), "on the track picked, where it was in its bar");
    assert!(made.id != 0 && made.id != a.canvas.shapes[0].id, "a shape of its own");
    assert_eq!(a.view.shape_sel, vec![1], "selected");
    assert!(a.shape_editable(made), "there to be seen and taken");
    assert_eq!(notes_of(&a, 1), (n, 0), "its notes rendered from it: none without a shape");
    assert_eq!(notes_of(&a, 0), (n, 0), "the first as it was");
    // One undo step, and back.
    let _ = a.update(Message::Undo);
    assert_eq!((a.canvas.shapes.len(), notes_of(&a, 1)), (1, (0, 0)));
    let _ = a.update(Message::Redo);
    assert_eq!((a.canvas.shapes.len(), notes_of(&a, 1)), (2, (n, 0)));
}

#[test]
fn a_cut_takes_the_shape_and_a_paste_on_another_track_brings_it_there() {
    let mut a = canvas_app(vec![rise(0, 4.5)]);
    let (n, _) = notes_of(&a, 0);
    // (An anchor of it selected: the shape was copied whole, it goes whole.)
    a.view.anchor_sel = Some(1);
    let _ = a.update(Message::Cut);
    assert!(a.canvas.shapes.is_empty() && notes_of(&a, 0) == (0, 0), "gone, with its notes");
    let _ = a.update(Message::CanvasInst(1));
    // Into bar 3: its place in the bar kept.
    paste_in_bar(&mut a, 2);
    assert_eq!(a.canvas.shapes.len(), 1);
    assert_eq!(a.canvas.shapes[0].inst, 1);
    assert_eq!(a.canvas.shapes[0].bounds().map(|b| b.0), Some(8.5));
    assert_eq!((notes_of(&a, 0), notes_of(&a, 1)), ((0, 0), (n, 0)));
    assert_eq!(a.view.shape_sel, vec![0]);
}

#[test]
fn a_paste_on_the_same_track_is_a_copy_in_the_playheads_bar_and_never_doubles() {
    let mut a = canvas_app(vec![rise(0, 0.5), rise(0, 2.0)]);
    // Their own track picked: both selected.
    let _ = a.update(Message::CanvasInst(0));
    assert_eq!(a.view.shape_sel, vec![0, 1]);
    let (n, _) = notes_of(&a, 0);
    let _ = a.update(Message::Copy);
    // Where they are: already there, nothing doubles.
    paste_in_bar(&mut a, 0);
    assert_eq!(a.canvas.shapes.len(), 2);
    // A bar on: both, each where it was in its bar, selected.
    paste_in_bar(&mut a, 1);
    assert_eq!(a.canvas.shapes.len(), 4);
    assert_eq!(a.view.shape_sel, vec![2, 3]);
    assert_eq!(a.canvas.shapes[2].bounds().map(|b| b.0), Some(4.5));
    assert_eq!(a.canvas.shapes[3].bounds().map(|b| b.0), Some(6.0));
    assert_eq!(notes_of(&a, 0), (2 * n, 0));
    let ids: std::collections::HashSet<u64> = a.canvas.shapes.iter().map(|s| s.id).collect();
    assert_eq!(ids.len(), 4, "every shape its own id");
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes.len(), 2, "both pasted in one step");
}

#[test]
fn what_a_shape_carries_comes_along_marks_steps_groups_and_going_round() {
    // A note's own length and timing on its anchor, a velocity, a group of two.
    let mut marked = crate::model::note_grips::with_len(&rise(0, 0.5), 0.5, Some(0.3));
    marked = crate::model::note_grips::with_nudge(&marked, 0.5, Some(7.0));
    marked.velocity = Some(64);
    marked.group = vec![1];
    let mut other = rise(0, 2.0);
    other.group = vec![1];
    // One that goes round the end of the four bars.
    let round = Shape { wrap: true, ..rise(0, 15.0) };
    let mut a = canvas_app(vec![marked.clone(), other, round.clone()]);
    a.view.shape_sel = vec![0, 1, 2];
    let before = notes_of(&a, 0).0;
    let _ = a.update(Message::Copy);
    let _ = a.update(Message::CanvasInst(1));
    paste_in_bar(&mut a, 0);
    assert_eq!(a.canvas.shapes.len(), 6);
    let made = &a.canvas.shapes[3..];
    assert!(made.iter().all(|s| s.inst == 1));
    assert_eq!(made[0].anchors, marked.anchors, "the marks are on its anchors");
    assert_eq!(crate::model::note_grips::len_at(&made[0], 0.5), Some(0.3));
    assert_eq!(crate::model::note_grips::nudge_at(&made[0], 0.5), Some(7.0));
    assert_eq!(made[0].velocity, Some(64));
    assert!(made[0].group == made[1].group && made[0].group.len() == 1 && made[0].group != vec![1], "the copies are a group of their own");
    assert!(made[2].wrap && made[2].anchors == round.anchors, "still going round");
    assert_eq!(notes_of(&a, 1), (before, 0), "the same notes on the other track");
    // Pasted in the last bar, a shape drawn by hand that now crosses the end goes round it.
    a.view.shape_sel = vec![1];
    let _ = a.update(Message::Copy);
    paste_in_bar(&mut a, 3);
    let last = a.canvas.shapes.last().unwrap();
    assert_eq!(last.bounds().map(|b| (b.0, b.1)), Some((14.0, 16.0)), "inside: it lies as pasted");
    assert!(!last.wrap);
}

#[test]
fn a_hidden_or_locked_track_takes_no_paste_and_curves_stay_curves() {
    let mut a = canvas_app(vec![rise(0, 0.5), rise(0, 2.0).on_layer(0, true)]);
    let _ = a.update(Message::Copy);
    let t = a.studio.instruments()[1].track;
    a.projects.toggle_view_flag(t, true);
    a.view.tab = Channel::Inst(1);
    paste_in_bar(&mut a, 1);
    assert_eq!(a.canvas.shapes.len(), 2, "nothing made out of sight");
    assert!(a.status.as_ref().is_some_and(|s| s.0.contains("hidden")), "{:?}", a.status.as_ref().map(|s| &s.0));
    assert_eq!(notes_of(&a, 1), (0, 0));
    a.projects.toggle_view_flag(t, true);
    // A curve copied alone renders no notes, and is pasted as the curve it is.
    a.view.shape_sel = vec![1];
    let _ = a.update(Message::Copy);
    paste_in_bar(&mut a, 1);
    assert_eq!(a.canvas.shapes.len(), 3);
    assert!(a.canvas.shapes[2].mod_curve);
    assert_eq!(notes_of(&a, 1), (0, 0));
    // A copy somewhere else since: the canvas' paste is that one, no shapes.
    a.note_clip = Some(crate::app::note_clip::clip_of(&[(240, 100, crate::app::note_clip::Kind::Note { pitch: 60, length: 240 })], 3840, None));
    paste_in_bar(&mut a, 2);
    assert_eq!(a.canvas.shapes.len(), 3, "the notes copied last, as notes");
}
