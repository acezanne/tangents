//! Autorepeat in the editors (see `autorepeat`): the drum grid's hi-hat and kick, the fills and
//! their selection, undo, what dismisses a suggestion and what does not, the piano roll's toggle,
//! canvas shapes and block chords, the preferences.

use super::Place;
use crate::app::xf_tests::{canvas_app, line};
use crate::app::{Message, Tangents};
use crate::model::drums::row_top_in;
use crate::model::shapes::{Pt, Shape};
use crate::model::transform::Mods;
use crate::state::{CanvasTool, Tool};
use crate::ui::canvas::CanvasInput;
use crate::ui::drums::DrumInput;
use iced::Point;

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;
const HAT: usize = 7;

/// The piano roll app with no drum hits, `bars` bars long.
fn drums(bars: i64) -> Tangents {
    let mut a = crate::app::roll::tests_support::app();
    while a.studio.bars() < bars {
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Bars(crate::model::bars::BarStep::Add)));
    }
    let t = a.studio.drums;
    let all = a.studio.drum_hits_of(t);
    let _ = a.studio.action("clear", |s, k| s.delete_drum_hits(k, t, &all));
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    a.studio.reset_history();
    a
}

/// A click on `row` at tick `t` (draws a hit there).
fn hit(a: &mut Tangents, row: usize, t: i64) {
    let (rows, h) = (a.drum_rows(a.studio.drums), a.drum_row_h_of(a.studio.drums));
    let at = Point::new(a.view.vp.x_of(t) + 2.0, row_top_in(&rows, row, h).unwrap() + h / 2.0);
    let _ = a.update(Message::Drums(DrumInput::Press { shift: false, at }));
    let _ = a.update(Message::Drums(DrumInput::Release));
}

fn ghosts(a: &Tangents) -> Vec<(usize, i64)> {
    a.drum_ghosts(a.studio.drums)
}

fn row_hits(a: &Tangents, row: usize) -> Vec<i64> {
    let mut v: Vec<i64> = a.studio.drum_hits_of(a.studio.drums).into_iter().filter(|h| h.0 == row).map(|h| h.1).collect();
    v.sort_unstable();
    v
}

#[test]
fn a_hihat_on_the_first_off_beat_fills_the_bar_then_the_arrangement_and_undoes_in_two() {
    let mut a = drums(4);
    let bar = a.studio.ticks_per_bar();
    let bars = a.studio.bars();
    hit(&mut a, HAT, Q / 2);
    assert_eq!(ghosts(&a), vec![(HAT, 3 * Q / 2), (HAT, 5 * Q / 2), (HAT, 7 * Q / 2)], "the other three off-beats");
    assert_eq!(row_hits(&a, HAT), vec![Q / 2], "ghosts are not hits");
    let _ = a.update(Message::AutoTab);
    assert_eq!(row_hits(&a, HAT), vec![Q / 2, 3 * Q / 2, 5 * Q / 2, 7 * Q / 2]);
    assert_eq!(a.view.drum_sel.len(), 4, "the four selected");
    // Stage 2: the bar's pattern in every bar after it.
    assert_eq!(ghosts(&a).len() as i64, 4 * (bars - 1));
    assert!(ghosts(&a).contains(&(HAT, bar + Q / 2)));
    let _ = a.update(Message::AutoTab);
    assert_eq!(row_hits(&a, HAT).len() as i64, 4 * bars);
    assert_eq!(a.view.drum_sel.len() as i64, 4 * bars, "all selected");
    assert!(a.ar.suggest.is_none());
    // Two undos: the fills go, then the bar's.
    let _ = a.update(Message::Undo);
    assert_eq!(row_hits(&a, HAT).len(), 4);
    let _ = a.update(Message::Undo);
    assert_eq!(row_hits(&a, HAT), vec![Q / 2]);
}

#[test]
fn a_kick_on_beat_one_suggests_beats_two_three_and_four() {
    let mut a = drums(1);
    hit(&mut a, 0, 0);
    assert_eq!(ghosts(&a), vec![(0, Q), (0, 2 * Q), (0, 3 * Q)]);
    // One bar: nothing after the fill.
    let _ = a.update(Message::AutoTab);
    assert_eq!(row_hits(&a, 0), vec![0, Q, 2 * Q, 3 * Q]);
    assert!(a.ar.suggest.is_none(), "no bar after this one");
}

#[test]
fn hits_already_in_the_row_and_a_second_hit_set_the_interval() {
    let mut a = drums(1);
    // Eighths: a hat on 0, then one on the next eighth.
    hit(&mut a, HAT, 0);
    hit(&mut a, HAT, Q / 2);
    let g: Vec<i64> = ghosts(&a).iter().map(|g| g.1).collect();
    assert_eq!(g, vec![Q, 3 * Q / 2, 2 * Q, 5 * Q / 2, 3 * Q, 7 * Q / 2], "the pair's distance, on from the later");
    // A hit already in the row sets the spacing; places taken get no ghost.
    let mut b = drums(1);
    hit(&mut b, 2, 2 * Q);
    let _ = b.update(Message::Escape);
    hit(&mut b, 2, 0);
    assert!(ghosts(&b).is_empty(), "every two beats from beat 3: the bar ends; stage 2 has no bar after");
}

#[test]
fn a_hit_in_the_second_half_of_its_bar_is_suggested_in_every_other_bar_one_tab_one_step() {
    let mut a = drums(4);
    let bar = a.studio.ticks_per_bar();
    // A clap on beat 4 of bar 2: beat 4 of bars 1, 3 and 4 at once, before it as well.
    hit(&mut a, 3, bar + 3 * Q);
    assert_eq!(ghosts(&a), vec![(3, 3 * Q), (3, 2 * bar + 3 * Q), (3, 3 * bar + 3 * Q)]);
    let _ = a.update(Message::AutoTab);
    assert_eq!(row_hits(&a, 3), vec![3 * Q, bar + 3 * Q, 2 * bar + 3 * Q, 3 * bar + 3 * Q]);
    assert_eq!(a.view.drum_sel.len(), 4, "the source and the fills selected");
    assert!(a.ar.suggest.is_none(), "nothing after: every bar has it");
    let _ = a.update(Message::Undo);
    assert_eq!(row_hits(&a, 3), vec![bar + 3 * Q], "one undo step");
    // Exactly half way (beat 3) counts; one bar: nothing to suggest.
    let mut b = drums(1);
    hit(&mut b, 3, 2 * Q);
    assert!(b.ar.suggest.is_none());
}

#[test]
fn escape_an_edit_or_a_tool_dismisses_and_zoom_or_ticks_do_not() {
    let mut a = drums(2);
    hit(&mut a, HAT, 0);
    assert!(a.ar.suggest.is_some());
    let _ = a.update(Message::Zoom(1.25));
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    assert!(a.ar.suggest.is_some(), "zoom and time keep it");
    let _ = a.update(Message::Escape);
    assert!(a.ar.suggest.is_none(), "escape");
    hit(&mut a, HAT, Q);
    let _ = a.update(Message::SetTool(Tool::Select));
    assert!(a.ar.suggest.is_none(), "a tool change");
    let _ = a.update(Message::SetTool(Tool::Draw));
    hit(&mut a, 3, 0);
    assert!(a.ar.suggest.is_some());
    let _ = a.update(Message::Undo);
    assert!(a.ar.suggest.is_none(), "an edit (the source undone)");
    // No suggestion: tab does what it did (piano roll / canvas, where that view is offered:
    // nothing now).
    let (was, hits) = (a.view.editor, a.studio.drum_hits_of(a.studio.drums));
    let _ = a.update(Message::AutoTab);
    assert_eq!(a.view.editor == was, !crate::state::ROLL_VIEW);
    assert_eq!(a.studio.drum_hits_of(a.studio.drums), hits, "nothing filled");
}

#[test]
fn the_piano_roll_repeats_unless_its_setting_is_off() {
    let mut a = drums(2);
    assert!(a.ar.roll_on, "on by default");
    let _ = a.update(Message::ToggleRollAutorepeat);
    let draw = |a: &mut Tangents, pitch: u8, t: i64| {
        let v = a.view.roll();
        let at = Point::new(v.vp.x_of(t) + 2.0, v.y_of(pitch) + 2.0);
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Press { at, shift: false }));
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Release { at }));
    };
    let _ = a.update(Message::SetTool(Tool::Draw));
    draw(&mut a, 60, 0);
    assert!(a.roll_ghosts().is_empty(), "the setting is off");
    let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::AutoRepeat));
    assert!(a.ar.roll_on);
    draw(&mut a, 64, Q / 2);
    let g = a.roll_ghosts();
    assert_eq!(g.iter().map(|n| (n.pitch, n.start)).collect::<Vec<_>>(), vec![(64, 3 * Q / 2), (64, 5 * Q / 2), (64, 7 * Q / 2)]);
    let _ = a.update(Message::AutoTab);
    assert_eq!(a.notes.iter().filter(|n| n.pitch == 64).count(), 4);
    assert_eq!(a.view.selection.len(), 4, "the source and the fills selected");
    assert!(matches!(a.ar.suggest.as_ref().map(|s| &s.place), Some(Place::Roll(_))), "stage 2 next");
    let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::AutoRepeat));
    assert!(!a.ar.roll_on && a.ar.suggest.is_none(), "off again: its ghosts go");
}

/// The canvas app, `bars` bars long, with the line tool.
fn canvas(bars: i64) -> Tangents {
    let mut a = canvas_app(Vec::new());
    while a.studio.bars() < bars {
        let _ = a.update(Message::Canvas(CanvasInput::Bars(crate::model::bars::BarStep::Add)));
    }
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
    a.studio.reset_history();
    a
}

/// A line drawn from `p` to `q` (beats, degrees), as the pointer draws it.
fn draw_line(a: &mut Tangents, p: (f64, f64), q: (f64, f64)) {
    let at = |a: &Tangents, (t, d): (f64, f64)| {
        let (x, y) = a.canvas_view().to_screen(Pt::new(t, d));
        Point::new(x, y)
    };
    let (p, q) = (at(a, p), at(a, q));
    let mods = Mods::default();
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods, double: false }));
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: q, mods }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: q }));
}

#[test]
fn a_shape_in_a_bar_repeats_in_every_bar_with_fresh_ids_all_selected() {
    let mut a = canvas(4);
    draw_line(&mut a, (0.5, 0.0), (3.0, 3.0));
    assert_eq!(a.canvas.shapes.len(), 1);
    let src = a.canvas.shapes[0].clone();
    let g = a.canvas_ghosts();
    assert_eq!(g.len(), 3, "the next three bars");
    let b0 = src.bounds().unwrap();
    assert!(g.iter().zip([4.0, 8.0, 12.0]).all(|(s, d)| (s.bounds().unwrap().0 - b0.0 - d).abs() < 1e-6));
    let _ = a.update(Message::AutoTab);
    assert_eq!(a.canvas.shapes.len(), 4);
    let mut ids: Vec<u64> = a.canvas.shapes.iter().map(|s| s.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 4, "fresh ids");
    assert_eq!(a.view.shape_sel.len(), 4, "all selected");
    assert!(a.ar.suggest.is_none(), "the canvas' end reached");
    // One undo takes the fill.
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes.len(), 1);
}

#[test]
fn a_long_shape_repeats_every_bars_it_takes_and_a_stab_by_beats_first() {
    let mut a = canvas(8);
    // Six beats: every two bars.
    draw_line(&mut a, (0.0, 0.0), (6.0, 2.0));
    let starts: Vec<f64> = a.canvas_ghosts().iter().map(|s| s.bounds().unwrap().0).collect();
    assert_eq!(starts, vec![8.0, 16.0, 24.0]);
    // A block chord a beat long: the bar's other beats, then the bars.
    let mut b = canvas(2);
    let _ = b.update(Message::SetCanvasTool(CanvasTool::Select));
    b.edit_shapes("block", vec![Shape::of_block(0, crate::model::block::Block::new(Pt::new(1.0, 0.0), Pt::new(2.0, 4.0)))]);
    let _ = b.update(Message::Tick(std::time::Instant::now()));
    assert!(b.ar.suggest.is_none(), "made outside a drawing gesture: no suggestion");
    let id = b.canvas.shapes[0].id;
    b.suggest_shape(id);
    let starts: Vec<f64> = b.canvas_ghosts().iter().map(|s| s.block.as_ref().unwrap().t0).collect();
    assert_eq!(starts, vec![2.0, 3.0], "beats 3 and 4 of its bar");
    let _ = b.update(Message::AutoTab);
    assert_eq!(b.canvas.shapes.len(), 3);
    let next: Vec<f64> = b.canvas_ghosts().iter().map(|s| s.block.as_ref().unwrap().t0).collect();
    assert_eq!(next, vec![5.0, 6.0, 7.0], "the bar's three in the next bar");
    let _ = b.update(Message::AutoTab);
    assert_eq!(b.canvas.shapes.len(), 6);
    assert_eq!(b.view.shape_sel.len(), 6);
    // A shape already there gets no ghost.
    let mut c = canvas(4);
    c.edit_shapes("there", vec![line(&[(4.5, 0.0), (7.0, 3.0)])]);
    let _ = c.update(Message::Tick(std::time::Instant::now()));
    draw_line(&mut c, (0.5, 0.0), (3.0, 3.0));
    let starts: Vec<f64> = c.canvas_ghosts().iter().map(|s| s.bounds().unwrap().0).collect();
    assert_eq!(starts, vec![8.5, 12.5]);
}

#[test]
fn the_settings_travel_in_the_preferences() {
    let p = crate::model::project::Prefs { autorepeat_roll_off: true, autorepeat_off: true, ..Default::default() };
    let text = serde_json::to_string(&p).unwrap();
    let back: crate::model::project::Prefs = serde_json::from_str(&text).unwrap();
    let r = super::AutoRepeat::new(Some(&back));
    assert!(!r.roll_on && r.off);
    let d = super::AutoRepeat::new(Some(&crate::model::project::Prefs::default()));
    assert!(d.roll_on && !d.off, "on everywhere");
    let old: crate::model::project::Prefs = serde_json::from_str(r#"{"autorepeat_roll":false}"#).unwrap();
    assert!(super::AutoRepeat::new(Some(&old)).roll_on, "an old file's off was the old default");
    // Off for drums: no suggestion.
    let mut a = drums(1);
    let _ = a.update(Message::ToggleAutorepeatOff);
    hit(&mut a, HAT, 0);
    assert!(a.ar.suggest.is_none());
}
