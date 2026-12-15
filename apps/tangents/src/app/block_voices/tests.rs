//! Block voices in the app: see the module notes.

use crate::app::block_chords::tests::{at, canvas_app, drag};
use crate::app::context::CtxMsg;
use crate::app::{Message, Tangents};
use crate::model::block::Block;
use crate::model::notes::NoteKey;
use crate::model::shapes::{Pt, Shape};
use crate::model::transform::Mods;
use crate::state::CanvasTool;
use crate::ui::canvas::CanvasInput;
use iced::Point;

fn pitches(a: &Tangents) -> Vec<u8> {
    let mut v: Vec<u8> = a.studio.rendered().into_iter().map(|r| r.key.pitch).collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn notes(a: &Tangents) -> Vec<NoteKey> {
    let mut v: Vec<NoteKey> = a.studio.rendered().into_iter().map(|r| r.key).collect();
    v.sort();
    v
}

/// A c3 … c4 block from beat 0 to 4 (c e a c), the select tool on, nothing selected.
fn with_block() -> Tangents {
    let mut a = canvas_app();
    a.edit_shapes("setup", vec![Shape::of_block(0, Block::new(Pt::new(0.0, 0.0), Pt::new(4.0, 7.0)))]);
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.view.shape_sel.clear();
    a
}

fn block(a: &Tangents) -> Block {
    a.canvas.shapes[0].block.as_deref().unwrap().clone()
}

#[test]
fn only_the_inner_notes_are_voices_and_the_outline_still_moves_the_block() {
    let a = with_block();
    // e (degree 2) and a (degree 5) are voices 1 and 2; the bottom and top are the box's edges.
    assert_eq!(a.voice_under(at(&a, 2.0, 2.0)), Some((0, 1)));
    assert_eq!(a.voice_under(at(&a, 2.0, 5.0)), Some((0, 2)));
    assert_eq!(a.voice_under(at(&a, 2.0, 0.0)), None);
    assert_eq!(a.voice_under(at(&a, 2.0, 7.0)), None);
    assert_eq!(a.voice_under(at(&a, 2.0, 3.5)), None, "between the rows: nothing");
    // Short of the left and right edges (those move the block).
    assert_eq!(a.voice_under(at(&a, 0.0, 2.0)), None);
    assert_eq!(a.voice_under(at(&a, 4.0, 2.0)), None);
    // The bottom edge, pressed and dragged, moves the whole block (unselected, as before).
    let mut a = a;
    let p = at(&a, 2.0, 0.0);
    let q = at(&a, 2.0, 1.0);
    drag(&mut a, &[p, Point::new(p.x, p.y - 10.0), q], Mods::default());
    assert_eq!((block(&a).d0, block(&a).d1), (1.0, 8.0));
}

#[test]
fn a_voice_drags_alone_snapped_free_with_shift_and_held_between_its_neighbours_one_undo_step() {
    let mut a = with_block();
    let before = notes(&a);
    // Unselected: an inner note dragged from e up to f.
    let p = at(&a, 2.0, 2.0);
    let q = at(&a, 2.0, 3.2);
    drag(&mut a, &[p, Point::new(p.x, p.y - 8.0), q], Mods::default());
    assert_eq!(pitches(&a), vec![48, 53, 57, 60]);
    assert_eq!(a.view.shape_sel, vec![0], "the block is selected, as a click on it would");
    let b = block(&a);
    assert_eq!((b.t0, b.t1, b.d0, b.d1), (0.0, 4.0, 0.0, 7.0), "the box stays");
    assert!(notes(&a).iter().all(|n| n.start == 0 && n.length == 4 * 960), "timing unchanged");
    // Shift: free, the nearest semitone (g# between g and a).
    let p = at(&a, 2.0, 3.0);
    let q = at(&a, 2.0, 4.5);
    drag(&mut a, &[p, Point::new(p.x, p.y - 8.0), q], Mods { shift: true, ..Mods::default() });
    assert_eq!(pitches(&a), vec![48, 56, 57, 60]);
    // Past its upper neighbour: held a semitone (free) below it.
    let p = at(&a, 2.0, 4.5);
    let q = at(&a, 2.0, 12.0);
    drag(&mut a, &[p, Point::new(p.x, p.y - 8.0), q], Mods { shift: true, ..Mods::default() });
    assert_eq!(pitches(&a), vec![48, 56, 57, 60]);
    // Each drag is one undo step (one that changed nothing makes none).
    let _ = a.update(Message::Undo);
    assert_eq!(pitches(&a), vec![48, 53, 57, 60]);
    let _ = a.update(Message::Undo);
    assert_eq!(notes(&a), before);
    assert!(block(&a).voices.is_empty());
    // On the lines, dragged far down: a line above the bottom.
    let p = at(&a, 2.0, 5.0);
    let q = at(&a, 2.0, -5.0);
    drag(&mut a, &[p, Point::new(p.x, p.y + 8.0), q], Mods::default());
    assert_eq!(pitches(&a), vec![48, 52, 53, 60], "a down to f, held above e");
}

#[test]
fn a_double_click_and_the_menu_put_voices_back_and_the_chord_is_named_as_it_changes() {
    let mut a = canvas_app();
    // c e g (c major), one step.
    a.edit_shapes("setup", vec![Shape::of_block(0, Block { steps: 1, ..Block::new(Pt::new(0.0, 0.0), Pt::new(2.0, 4.0)) })]);
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    assert_eq!(a.block_chord(&a.canvas.shapes[0]).map(|c| c.symbol()), Some("C".into()));
    // e down to d#: c minor, named while dragging (the readout too).
    let p = at(&a, 1.0, 2.0);
    let mods = Mods { shift: true, ..Mods::default() };
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods, double: false }));
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: Point::new(p.x, p.y + 8.0), mods }));
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: at(&a, 1.0, 1.5), mods }));
    assert_eq!(a.block_chord(&a.canvas.shapes[0]).map(|c| c.symbol()), Some("Cm".into()));
    let label = a.canvas_label().map(|l| l.1).unwrap_or_default();
    assert!(label.contains("Cm"), "{label}");
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: at(&a, 1.0, 1.5) }));
    assert_eq!(pitches(&a), vec![48, 51, 55]);
    // Its chord goes to the scratchpad as it is now.
    assert_eq!(a.dragged_chord(&crate::app::chord_panel::Source::Block(0)).map(|c| c.symbol()), Some("Cm".into()));
    // A double-click on it: even again (an undo step).
    let p = at(&a, 1.0, 1.5);
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods: Mods::default(), double: true }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: p }));
    assert_eq!(pitches(&a), vec![48, 52, 55]);
    assert!(block(&a).voices.is_empty());
    let _ = a.update(Message::Undo);
    assert_eq!(pitches(&a), vec![48, 51, 55]);
    // The menu's "reset voices".
    let _ = a.update(Message::Ctx(CtxMsg::ResetVoices(0)));
    assert_eq!(pitches(&a), vec![48, 52, 55]);
    let _ = a.update(Message::Undo);
    assert!(block(&a).voices_moved());
}

#[test]
fn moved_voices_go_with_moves_steps_and_copies() {
    let mut a = with_block();
    let p = at(&a, 2.0, 2.0);
    let q = at(&a, 2.0, 3.0);
    drag(&mut a, &[p, Point::new(p.x, p.y - 8.0), q], Mods::default());
    assert_eq!(pitches(&a), vec![48, 53, 57, 60]);
    // Up an octave: an octave up.
    let mut all = a.canvas.shapes.clone();
    all[0] = all[0].shifted(0.0, 7.0);
    a.edit_shapes("move", all);
    assert_eq!(pitches(&a), vec![60, 65, 69, 72]);
    let _ = a.update(Message::Undo);
    // The steps slider (bound): three steps, the moved voice the middle one.
    use crate::app::bind::{drag_through, selected_axes};
    a.view.shape_sel = vec![0];
    let steps = selected_axes(&a, crate::model::shape_xf::Field::Steps);
    drag_through(&mut a, &steps, &[3.0]);
    assert_eq!(pitches(&a), vec![48, 52, 53, 57, 60]);
    let _ = a.update(Message::Undo);
    // Duplicated: the copy has the moved voice.
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Duplicate);
    assert_eq!(a.canvas.shapes.len(), 2);
    assert_eq!(a.canvas.shapes[1].block.as_deref().unwrap().voices, block(&a).voices);
    assert!(block(&a).voices_moved());
}

#[test]
fn a_chord_dropped_from_the_panel_has_its_tones_as_voices() {
    let mut a = canvas_app();
    let scale = a.inst_scale(0);
    // d minor seventh as the panel would drop it: d f a c.
    a.edit_shapes("setup", vec![Shape::of_block(0, Block::of_chord(0.0, 4.0, &[50, 53, 57, 60], &scale))]);
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    assert_eq!(a.voice_under(at(&a, 2.0, 3.0)), Some((0, 1)), "f is voice 1");
    let p = at(&a, 2.0, 3.0);
    let q = at(&a, 2.0, 2.0);
    drag(&mut a, &[p, Point::new(p.x, p.y + 8.0), q], Mods::default());
    assert_eq!(pitches(&a), vec![50, 52, 57, 60]);
    assert!(block(&a).chord.is_some(), "still the chord it holds");
}

#[test]
fn automated_steps_keep_a_moved_voice_and_an_untouched_block_renders_as_before() {
    // The matrix's steps take the same rule as the slider's (`Block::with_steps`).
    let s = Shape::of_block(0, Block::new(Pt::new(0.0, 0.0), Pt::new(4.0, 7.0)));
    let scale = crate::model::render::ScaleMap::new(0, "major");
    let moved = s.with_block(s.block.as_deref().unwrap().voice_dragged(&scale, 1, 3.0, false).unwrap());
    let three = crate::model::shape_xf::shape_with(&moved, crate::model::shape_xf::Field::Steps, 3.0);
    assert_eq!(three.block.as_deref().unwrap().pitches(&scale), vec![48, 52, 53, 57, 60]);
    let back = crate::model::shape_xf::shape_with(&three, crate::model::shape_xf::Field::Steps, 2.0);
    assert_eq!(back.block.as_deref().unwrap().pitches(&scale), vec![48, 53, 57, 60], "and back");
    // Untouched, a block's notes are as they always were.
    let a = with_block();
    assert_eq!(pitches(&a), vec![48, 52, 57, 60]);
}
