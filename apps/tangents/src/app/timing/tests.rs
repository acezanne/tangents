//! Manual micro-timing in the editors: alt + scroll on the hovered item (the selection, if it
//! is in it), one undo step a burst, alt + double-click, alt + shift + scroll as a grid move,
//! the flipped direction, kept with the project.

use super::*;
use crate::app::{Message, Projects};
use crate::model::notes::NoteKey;
use crate::model::shapes::{Anchor, Pt, Shape};
use crate::model::transform::Mods;
use crate::ui::canvas::CanvasInput;
use crate::ui::drums::DrumInput;
use crate::ui::piano_roll::RollInput;

fn app() -> Tangents {
    let (studio, projects, _) = Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a
}

/// A wheel notch away from the user (up), as the views pass it on: later, by default.
const UP: f32 = -16.0;

/// Drum hits on row 0 at 16th steps `steps` (the new project's own gone); the history cleared.
fn with_hits(a: &mut Tangents, steps: &[i64]) -> Vec<(usize, i64)> {
    let t = a.studio.drums;
    let all = a.studio.drum_hits();
    a.studio.delete_drum_hits("setup", t, &all).unwrap();
    let step = 120;
    let hits: Vec<crate::studio::FullHit> = steps.iter().map(|k| (0, k * step, step, 100, 0)).collect();
    a.studio.add_drum_hits("setup", t, &hits).unwrap();
    a.studio.reset_history();
    steps.iter().map(|k| (0, k * step)).collect()
}

fn wheel(a: &mut Tangents, hit: (usize, i64), dy: f32, grid: bool) {
    let _ = a.update(Message::Drums(DrumInput::TimingWheel { hit, dx: 0.0, dy, pixels: false, grid }));
}

fn ms(a: &Tangents, hit: (usize, i64)) -> Option<f64> {
    a.studio.hit_nudge(a.studio.drums, hit)
}

#[test]
fn alt_scroll_on_a_hit_moves_it_a_ms_a_notch_and_a_burst_is_one_undo_step() {
    let mut a = app();
    let h = with_hits(&mut a, &[0, 4]);
    for _ in 0..3 {
        wheel(&mut a, h[0], UP, false);
    }
    assert_eq!(ms(&a, h[0]), Some(3.0), "three notches up: 3 ms late");
    assert_eq!(ms(&a, h[1]), None, "the other hit untouched");
    assert!(a.status.as_ref().is_some_and(|s| s.0.contains("3 ms late")), "a readout: {:?}", a.status);
    wheel(&mut a, h[0], -UP, false);
    assert_eq!(ms(&a, h[0]), Some(2.0), "and back down");
    a.timing.rest();
    let _ = a.update(Message::Undo);
    assert_eq!(ms(&a, h[0]), None, "the whole burst undoes at once");
}

#[test]
fn on_a_selection_with_the_hovered_hit_every_hit_gets_its_value() {
    let mut a = app();
    let h = with_hits(&mut a, &[0, 4, 8]);
    let t = a.studio.drums;
    let k = a.studio.gesture("setup");
    a.studio.set_hit_nudges(&k, t, &[h[0]], Some(-5.0)).unwrap();
    a.studio.set_hit_nudges(&k, t, &[h[1]], Some(9.0)).unwrap();
    a.studio.end_gesture();
    a.view.drum_sel = vec![h[0], h[1]];
    wheel(&mut a, h[0], UP, false);
    assert_eq!((ms(&a, h[0]), ms(&a, h[1])), (Some(-4.0), Some(-4.0)), "the hovered one's value, a notch on, on both");
    assert_eq!(ms(&a, h[2]), None, "not selected: untouched");
    // Over a hit outside the selection: that hit alone.
    a.timing.rest();
    wheel(&mut a, h[2], UP, false);
    assert_eq!((ms(&a, h[0]), ms(&a, h[2])), (Some(-4.0), Some(1.0)));
}

#[test]
fn alt_double_click_clears_back_to_automatic() {
    let mut a = app();
    let h = with_hits(&mut a, &[0]);
    wheel(&mut a, h[0], UP, false);
    a.timing.rest();
    let _ = a.update(Message::Drums(DrumInput::AltPress { hit: h[0] }));
    assert_eq!(ms(&a, h[0]), Some(1.0), "one press: nothing yet");
    let _ = a.update(Message::Drums(DrumInput::AltPress { hit: h[0] }));
    assert_eq!(ms(&a, h[0]), None, "a double-click: cleared");
    assert!(a.status.as_ref().is_some_and(|s| s.0.contains("auto")), "{:?}", a.status);
    let _ = a.update(Message::Undo);
    assert_eq!(ms(&a, h[0]), Some(1.0), "the clearing undoes");
}

#[test]
fn scrolling_to_zero_clears_and_the_cap_holds() {
    let mut a = app();
    let h = with_hits(&mut a, &[0]);
    wheel(&mut a, h[0], UP, false);
    wheel(&mut a, h[0], -UP, false);
    assert_eq!(ms(&a, h[0]), None, "0 ms: automatic again");
    for _ in 0..130 {
        wheel(&mut a, h[0], -UP, false);
    }
    assert_eq!(ms(&a, h[0]), Some(-100.0), "capped at 100 ms");
}

#[test]
fn alt_shift_scroll_moves_by_the_grid_and_the_offset_goes_along() {
    let mut a = app();
    let h = with_hits(&mut a, &[0]);
    wheel(&mut a, h[0], UP, false);
    wheel(&mut a, h[0], UP, false);
    a.timing.rest();
    wheel(&mut a, h[0], UP, true);
    let nudged: Vec<(usize, i64)> = a.studio.drum_hits().into_iter().filter(|x| ms(&a, *x).is_some()).collect();
    assert_eq!(nudged.len(), 1, "{nudged:?}");
    assert!(nudged[0].0 == h[0].0 && nudged[0].1 > h[0].1, "later by a grid step: {nudged:?}");
    assert_eq!(ms(&a, nudged[0]), Some(2.0), "the offset moved with it");
}

#[test]
fn the_direction_flips_with_the_look_and_a_swipe_right_is_later() {
    let mut a = app();
    let h = with_hits(&mut a, &[0]);
    let _ = a.update(Message::Look(crate::app::look_feel::LookMsg::TimingFlipped(true)));
    wheel(&mut a, h[0], UP, false);
    assert_eq!(ms(&a, h[0]), Some(-1.0), "flipped: up is earlier");
    let _ = a.update(Message::Look(crate::app::look_feel::LookMsg::TimingFlipped(false)));
    a.timing.rest();
    // A trackpad swipe right (dx negative as the views pass it on), 8 px a ms.
    for _ in 0..4 {
        let _ = a.update(Message::Drums(DrumInput::TimingWheel { hit: h[0], dx: -8.0, dy: 0.0, pixels: true, grid: false }));
    }
    assert_eq!(ms(&a, h[0]), Some(3.0), "right is later");
}

#[test]
fn a_plain_wheel_on_the_drums_changes_no_timing() {
    let mut a = app();
    let h = with_hits(&mut a, &[0]);
    let _ = a.update(Message::Drums(DrumInput::Wheel { at: iced::Point::new(300.0, 30.0), dx: 0.0, dy: UP, zoom: false, lines: true }));
    assert_eq!(ms(&a, h[0]), None);
    assert!(a.studio.engine.session().edit.values.keys().all(|k| !k.starts_with(soundcraft_mix::timing::PREFIX)));
}

#[test]
fn piano_roll_notes_take_alt_scroll_the_selection_alike() {
    let mut a = app();
    let n1 = NoteKey { pitch: 60, start: 0, length: 240 };
    let n2 = NoteKey { pitch: 64, start: 480, length: 240 };
    a.studio.add_note("setup", &n1).unwrap();
    a.studio.add_note("setup", &n2).unwrap();
    a.studio.reset_history();
    a.view.selection = vec![n1, n2];
    for _ in 0..2 {
        let _ = a.update(Message::Roll(RollInput::TimingWheel { note: n2, dx: 0.0, dy: -UP, pixels: false, grid: false }));
    }
    let c = a.studio.synth_clip;
    assert_eq!((a.studio.note_nudge(c, &n1), a.studio.note_nudge(c, &n2)), (Some(-2.0), Some(-2.0)));
    a.timing.rest();
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.note_nudge(c, &n1), None, "one undo step");
    let _ = a.update(Message::Redo);
    assert_eq!(a.studio.note_nudge(c, &n1), Some(-2.0));
    // A grid move keeps them.
    let _ = a.update(Message::Roll(RollInput::TimingWheel { note: n1, dx: 0.0, dy: UP, pixels: false, grid: true }));
    let moved: Vec<NoteKey> = a.studio.notes();
    assert!(!moved.contains(&n1), "moved: {moved:?}");
    assert!(moved.iter().all(|k| a.studio.note_nudge(c, k) == Some(-2.0)), "offsets kept: {moved:?}");
    // Alt + double-click clears the selection's.
    a.timing.rest();
    let k = a.view.selection[0];
    let _ = a.update(Message::Roll(RollInput::AltPress { note: k }));
    let _ = a.update(Message::Roll(RollInput::AltPress { note: k }));
    assert!(a.studio.notes().iter().all(|k| a.studio.note_nudge(c, k).is_none()), "cleared");
}

fn line(inst: usize, a: (f64, f64), b: (f64, f64)) -> Shape {
    Shape {
        nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
        tangents: Vec::new(),
        wave: None,
        env: None,
        velocity: None,
        tidy: None,
        ink: None,
        inst,
        anchors: vec![Anchor::corner(Pt::new(a.0, a.1)), Anchor::corner(Pt::new(b.0, b.1))],
        ..Default::default()
    }
}

#[test]
fn a_canvas_shape_takes_alt_scroll_its_notes_play_it_and_plain_scroll_does_not() {
    let mut a = app();
    a.edit_shapes("setup", vec![line(0, (0.0, 0.0), (2.0, 0.0))]);
    a.studio.reset_history();
    let (x, y) = a.canvas_view().to_screen(Pt::new(1.0, 0.0));
    let at = iced::Point::new(x, y);
    let alt = Mods { alt: true, ..Mods::default() };
    let plain = Mods::default();
    let _ = a.update(Message::Canvas(CanvasInput::Wheel { at, dx: 0.0, dy: UP, zoom: false, lines: true, mods: plain }));
    assert_eq!(a.canvas.shapes[0].nudge_ms, None, "a plain wheel scrolls");
    for _ in 0..5 {
        let _ = a.update(Message::Canvas(CanvasInput::Wheel { at, dx: 0.0, dy: UP, zoom: false, lines: true, mods: alt }));
    }
    assert_eq!(a.canvas.shapes[0].nudge_ms, Some(5.0));
    // Its rendered notes carry it (so they play it).
    let clip = a.studio.instruments()[0].clip;
    let rendered: Vec<f64> = a.studio.nudges_of(clip).into_iter().filter(|(id, _)| id.0 == crate::studio::RENDER_CHANNEL).map(|(_, v)| v).collect();
    assert!(!rendered.is_empty() && rendered.iter().all(|v| *v == 5.0), "{rendered:?}");
    a.timing.rest();
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0].nudge_ms, None, "one undo step");
    let _ = a.update(Message::Redo);
    assert_eq!(a.canvas.shapes[0].nudge_ms, Some(5.0));
    // Alt + double-click clears.
    let _ = a.update(Message::Canvas(CanvasInput::Press { at, mods: alt, double: true }));
    assert_eq!(a.canvas.shapes[0].nudge_ms, None);
}

#[test]
fn offsets_are_kept_with_the_project_and_an_old_one_has_none() {
    use crate::model::project::Store;
    let root = crate::tempdir::TempDir::new("tangents-timing");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let h = with_hits(&mut a, &[0, 4]);
    a.edit_shapes("setup", vec![line(0, (0.0, 0.0), (2.0, 0.0))]);
    let old = serde_json::to_string(&a.canvas.shapes[0]).unwrap();
    assert!(!old.contains("nudge"), "nothing about timing in a file without it");
    for _ in 0..7 {
        wheel(&mut a, h[1], -UP, false);
    }
    a.timing.rest();
    let k = a.studio.gesture("t");
    let mut mark: Option<u64> = None;
    a.set_timing(&k, &mut mark, &[Item::Shape(0)], Some(12.5)).unwrap();
    a.studio.end_gesture();
    a.projects.save(&mut a.studio).unwrap();
    let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let b = Tangents::with(again, p2);
    assert_eq!(b.studio.hit_nudge(b.studio.drums, h[1]), Some(-7.0));
    assert_eq!(b.studio.hit_nudge(b.studio.drums, h[0]), None);
    assert_eq!(b.canvas.shapes[0].nudge_ms, Some(12.5));
    let back: Shape = serde_json::from_str(&old).unwrap();
    assert_eq!(back.nudge_ms, None, "an old shape: none");
    let _ = std::fs::remove_dir_all(root);
}
