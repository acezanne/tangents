//! Bound controls (see `bind`), on the canvas panel's sliders: the move menu, pick mode,
//! auto-automate in the panel (the loop tried on the shapes, kept or discarded), the driven
//! readout, the slider's own inputs, and the shapes' new targets as rows.

use super::{BoundEvent, BoundInput, drag_field, selected_axes};
use crate::app::autoauto::{AutoMsg, FADE, GRACE};
use crate::app::xf_tests::{canvas_app, line, rendered};
use crate::app::{Message, Tangents};
use crate::model::binding::Drive;
use crate::model::matrix::{Source, Target, What};
use crate::model::shape_xf::{Field, Moving, shape_value};
use crate::model::shapes::{Anchor, Pt, Shape};
use crate::ui::knob::{KnobInput, Spot};
use crate::ui::scope_lane::LaneInput;
use std::time::{Duration, Instant};

fn target(shape: u64, field: Field) -> Target {
    Target { track: 0, what: What::ShapeXf { shape, field } }
}

/// The panel's slider on the selected shapes' field `f`: an input, from the panel (its host).
fn knob(a: &mut Tangents, f: Field, input: KnobInput) {
    let axes = selected_axes(a, f);
    let host = Some(a.shape_panel_host());
    let _ = a.update(Message::Bound(Box::new(BoundEvent { axes, input: BoundInput::Knob(input), host, apply: None })));
}

/// Time passes by `secs` (the lane's clock), then a tick.
fn later(a: &mut Tangents, secs: f64) {
    a.auto.skew += Duration::from_secs_f64(secs);
    let _ = a.update(Message::Tick(Instant::now()));
}

/// The y offset dragged by hand from the panel: down to -12 st, held two beats, up to +12, held
/// a beat, let go; the grace runs out.
fn gesture(a: &mut Tangents) {
    a.auto.available = true;
    let spec = crate::model::binding::Spec::of_field(Field::Dy);
    let at = |v: f64| spec.norm(v);
    knob(a, Field::Dy, KnobInput::Begin);
    knob(a, Field::Dy, KnobInput::Drag { dy: (at(0.0) - at(-12.0)) * crate::ui::fader::DRAG_RANGE_PX, fine: false });
    for _ in 0..4 {
        later(a, 0.245);
    }
    knob(a, Field::Dy, KnobInput::Drag { dy: (at(-12.0) - at(12.0)) * crate::ui::fader::DRAG_RANGE_PX, fine: false });
    later(a, 0.25);
    later(a, 0.25);
    knob(a, Field::Dy, KnobInput::End);
    later(a, GRACE.as_secs_f64() + 0.05);
}

/// Two rising lines a few beats long, both selected.
fn two_lines() -> Tangents {
    let mut a = canvas_app(vec![line(&[(0.0, 0.0), (4.0, 3.0)]), line(&[(4.0, 2.0), (8.0, 5.0)])]);
    a.view.shape_sel = vec![0, 1];
    a
}

fn ids(a: &Tangents) -> Vec<u64> {
    a.canvas.shapes.iter().map(|s| s.id).collect()
}

/// The arrangement at least `n` bars long.
fn bars(a: &mut Tangents, n: i64) {
    while a.studio.bars() < n {
        let _ = a.update(Message::Canvas(crate::ui::canvas::CanvasInput::Bars(crate::model::bars::BarStep::Add)));
    }
    a.studio.reset_history();
}

fn flat(t0: f64, t1: f64, d: f64) -> Shape {
    Shape::new(0, vec![Anchor::corner(Pt::new(t0, d)), Anchor::corner(Pt::new(t1, d))])
}

#[test]
fn a_right_click_on_a_shape_slider_opens_its_move_menu_on_every_selected_shape() {
    let mut a = two_lines();
    let id = ids(&a);
    let spot = Spot { at: iced::Point::new(100.0, 100.0), bounds: iced::Rectangle::new(iced::Point::new(90.0, 90.0), iced::Size::new(80.0, 18.0)) };
    knob(&mut a, Field::Sx, KnobInput::Context(spot));
    let m = a.movement.menu.as_ref().expect("the move menu");
    assert_eq!(m.targets, vec![target(id[0], Field::Sx)], "the first shape names it");
    assert_eq!(m.links, vec![vec![target(id[0], Field::Sx), target(id[1], Field::Sx)]], "every selected shape gets the row");
    assert!(a.canvas.shapes.iter().all(|s| s.xf.sx == 100.0), "a right click moves nothing");
    // Draw a shape: the row it makes is one row with a link on each.
    let _ = a.update(Message::Move(crate::app::movement::MoveMsg::Draw));
    assert!(a.movement.panel.as_ref().is_some_and(|p| p.links[0].len() == 2));
}

#[test]
fn pick_mode_connects_a_shape_to_a_slider_one_row_on_every_selected_shape() {
    let mut a = two_lines();
    let id = ids(&a);
    let mut all = a.canvas.shapes.clone();
    all.push(Shape { mod_curve: true, ..line(&[(0.0, 0.0), (8.0, 4.0)]) });
    a.edit_shapes("curve", all);
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::AddTarget(2)));
    assert!(a.ctx.picking.is_some());
    knob(&mut a, Field::Velocity, KnobInput::Begin);
    knob(&mut a, Field::Velocity, KnobInput::End);
    assert!(a.ctx.picking.is_none(), "picked");
    let rows = &a.projects.meta.matrix.rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].source, Source::Shape { index: 2 });
    let on: Vec<Target> = rows[0].targets.iter().map(|l| l.target.clone()).collect();
    assert_eq!(on, vec![target(id[0], Field::Velocity), target(id[1], Field::Velocity)]);
    assert!(a.canvas.shapes.iter().take(2).all(|s| s.velocity.is_none()), "the press did not move it");
}

#[test]
fn moved_in_the_panel_the_lane_opens_in_it_and_a_kept_loop_is_one_row_moving_both_shapes() {
    let mut a = two_lines();
    let id = ids(&a);
    a.studio.reset_history();
    let (before, history) = (rendered(&a), a.studio.engine.undo_history());
    gesture(&mut a);
    let host = a.shape_panel_host();
    let l = a.auto.lane.as_ref().expect("the lane open");
    assert_eq!(l.row, host, "in the panel");
    assert_eq!(l.links, vec![vec![target(id[0], Field::Dy), target(id[1], Field::Dy)]]);
    assert!(!l.capturing());
    assert!(a.auto_slot_h(&host) > 0.0, "the panel counts its height");
    // A pick: the loop is tried on the shapes, rendered again out of the history.
    let moved = rendered(&a);
    let _ = a.update(Message::Auto(AutoMsg::Lane(LaneInput::Pick { a: 0.0, b: 3.0, bars: false })));
    later(&mut a, 0.05);
    let p = a.canvas.preview.as_ref().expect("the loop tried");
    assert!(p.auto.contains_key(&id[0]) && p.auto.contains_key(&id[1]), "both shapes follow it");
    assert_eq!(rendered(&a), moved, "the document's notes untouched");
    let mut tried: Vec<_> = a.canvas.rendered.iter().map(|r| r.key).collect();
    tried.sort();
    assert_ne!(tried, moved, "the shown notes follow the loop");
    assert_eq!(a.studio.engine.undo_history().len(), history.len() + 1, "the hand's drag the only step");
    // The slider shows the loop.
    let b = a.shape_binding(&id, Field::Dy).unwrap();
    assert_eq!(b.axes[0].drive, Drive::Preview);
    // Kept: one row, a link on each shape, looping the pick.
    let _ = a.update(Message::Auto(AutoMsg::Keep));
    let rows = &a.projects.meta.matrix.rows;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].targets.len(), 2);
    assert!(rows[0].cycle.is_some());
    assert!(a.canvas.preview.is_none());
    assert!(a.canvas.shapes.iter().all(|s| s.xf.dy == 0.0), "the hand's movement taken back");
    assert_eq!(rendered(&a), tried, "what plays is what was tried");
    assert_ne!(rendered(&a), before);
    // One undo: the take gone, the shapes as before the drag.
    let _ = a.update(Message::Undo);
    assert!(a.projects.meta.matrix.rows.is_empty());
    assert_eq!(rendered(&a), before);
}

#[test]
fn discarded_the_notes_values_and_history_are_exactly_as_before_the_drag() {
    let mut a = two_lines();
    a.studio.reset_history();
    let (before, shapes, history) = (rendered(&a), a.canvas.shapes.clone(), a.studio.engine.undo_history());
    gesture(&mut a);
    let _ = a.update(Message::Auto(AutoMsg::Lane(LaneInput::Pick { a: 0.0, b: 2.0, bars: false })));
    later(&mut a, 0.2);
    assert!(a.canvas.preview.is_some());
    let _ = a.update(Message::Auto(AutoMsg::Discard));
    assert!(a.canvas.preview.is_none() && a.matrix.overlay.is_empty());
    assert_eq!(a.canvas.shapes, shapes);
    assert_eq!(rendered(&a), before);
    let mut shown: Vec<_> = a.canvas.rendered.iter().map(|r| r.key).collect();
    shown.sort();
    assert_eq!(shown, before, "the notes shown as they play");
    assert_eq!(a.studio.engine.undo_history(), history, "no step left");
    assert!(!a.studio.engine.can_redo(), "none to redo either");
    assert!(a.projects.meta.matrix.rows.is_empty());
}

#[test]
fn with_no_pick_the_lane_in_the_panel_fades_and_the_drag_stays_one_step() {
    let mut a = two_lines();
    a.studio.reset_history();
    gesture(&mut a);
    later(&mut a, FADE.as_secs_f64() + 0.1);
    later(&mut a, 1.0);
    assert!(a.auto.lane.is_none(), "faded");
    assert!(a.canvas.shapes.iter().all(|s| (s.xf.dy - 12.0).abs() < 1e-9), "the drag as it was");
    assert_eq!(a.studio.engine.undo_history().len(), 1);
}

#[test]
fn a_driven_slider_shows_the_rows_value_at_the_playhead_with_its_own_as_a_mark() {
    let mut a = two_lines();
    let id = ids(&a);
    let b = a.shape_binding(&id, Field::Dy).unwrap();
    assert_eq!((b.axes[0].driven, b.axes[0].set_mark()), (None, None));
    a.edit_matrix("curve", |m| {
        let c = m.add_curve();
        m.curve_mut(c).unwrap().strokes = vec![flat(0.0, 1.0, 0.75)];
        m.add_row(Source::Curve { id: c }, vec![target(id[0], Field::Dy)]).unwrap();
    });
    let b = a.shape_binding(&id, Field::Dy).unwrap();
    let x = &b.axes[0];
    assert_eq!(x.drive, Drive::Rows);
    assert!(x.driven.is_some_and(|v| (v - 12.0).abs() < 0.01), "{:?}", x.driven);
    assert_eq!(x.readout(), "+12 st");
    assert_eq!(x.set_mark(), Some(x.spec.norm(0.0)), "its own setting, quietly");
    // The shape plays it too.
    assert!(a.canvas.auto.get(&id[0]).is_some_and(|m: &Moving| m.value(Field::Dy, 0.0).is_some()));
}

#[test]
fn a_double_click_resets_shift_is_finer_the_wheel_steps_each_one_undo_step() {
    let mut a = two_lines();
    a.studio.reset_history();
    // A drag of 16 points: a tenth of the travel; with shift, a hundredth.
    knob(&mut a, Field::Smooth, KnobInput::Begin);
    knob(&mut a, Field::Smooth, KnobInput::Drag { dy: -16.0, fine: false });
    knob(&mut a, Field::Smooth, KnobInput::Drag { dy: -16.0, fine: true });
    knob(&mut a, Field::Smooth, KnobInput::End);
    let v = shape_value(&a.canvas.shapes[0], Field::Smooth).unwrap();
    assert!((v - 0.11).abs() < 1e-3, "{v}");
    assert!(a.canvas.shapes.iter().all(|s| (shape_value(s, Field::Smooth).unwrap() - v).abs() < 1e-6), "both");
    assert_eq!(a.studio.engine.undo_history().len(), 1, "the drag one step");
    knob(&mut a, Field::Smooth, KnobInput::Step { dir: 1, fine: false });
    let w = shape_value(&a.canvas.shapes[0], Field::Smooth).unwrap();
    assert!((w - 0.13).abs() < 1e-3, "{w}");
    assert_eq!(a.studio.engine.undo_history().len(), 2, "a wheel step one step");
    knob(&mut a, Field::Smooth, KnobInput::Reset);
    assert_eq!(shape_value(&a.canvas.shapes[0], Field::Smooth), Some(0.0));
    assert_eq!(a.studio.engine.undo_history().len(), 3, "a reset one step");
    // Steps go a whole step a wheel step.
    let mut b = canvas_app(vec![Shape::of_block(0, crate::model::block::Block::new(Pt::new(0.0, 0.0), Pt::new(2.0, 7.0)))]);
    b.view.shape_sel = vec![0];
    knob(&mut b, Field::Steps, KnobInput::Step { dir: 1, fine: false });
    assert_eq!(b.canvas.shapes[0].block.as_ref().unwrap().steps, crate::model::block::STEPS_DEFAULT + 1);
}

#[test]
fn the_new_targets_are_offered_by_name_and_work_as_rows() {
    let mut a = canvas_app(vec![line(&[(0.0, 0.0), (1.0, 2.0), (2.0, 0.0), (3.0, 2.0), (4.0, 0.0)])]);
    bars(&mut a, 2);
    let mut all = a.canvas.shapes.clone();
    all.push(Shape::of_block(0, crate::model::block::Block::new(Pt::new(5.0, 0.0), Pt::new(7.0, 7.0))));
    a.edit_shapes("block", all);
    // The line's id, then the block's.
    let of = |block: bool| a.canvas.shapes.iter().find(|s| s.block.is_some() == block).unwrap().id;
    let id = [of(false), of(true)];
    let offers = a.matrix_offers();
    let params = |s: u64| offers.iter().filter(|o| matches!(o.target.what, What::ShapeXf { shape, .. } if shape == s)).map(|o| o.param.clone()).collect::<Vec<_>>();
    assert_eq!(params(id[0]), ["x offset", "y offset", "x scale", "y scale", "velocity", "smooth", "simplify", "notes on"]);
    assert_eq!(params(id[1]), ["x offset", "y offset", "x scale", "y scale", "velocity", "steps", "roll", "notes on"]);
    assert!(a.target_label(&target(id[1], Field::Roll)).ends_with(" · roll") && a.target_label(&target(id[1], Field::Roll)).contains("shape "), "{}", a.target_label(&target(id[1], Field::Roll)));
    assert_eq!(a.target_status(&target(id[0], Field::Steps)), Some("not on this shape"));
    let before = rendered(&a);
    let clip = a.studio.instruments()[0].clip;
    // A curve on the line's velocity (low) and on the block's steps (the top).
    a.edit_matrix("rows", |m| {
        let c = m.add_curve();
        m.curve_mut(c).unwrap().strokes = vec![flat(0.0, 1.0, 0.2)];
        m.add_row(Source::Curve { id: c }, vec![target(id[0], Field::Velocity)]).unwrap();
        let d = m.add_curve();
        m.curve_mut(d).unwrap().strokes = vec![flat(0.0, 1.0, 1.0)];
        m.add_row(Source::Curve { id: d }, vec![target(id[1], Field::Steps)]).unwrap();
    });
    let low = Field::Velocity.value(0.2).round() as u8;
    let vels = a.studio.raw_velocities(clip);
    assert!(vels.contains(&low), "the line's notes at the row's velocity: {vels:?}");
    let q = soundcraft_time::TICKS_PER_QUARTER;
    let blocks = rendered(&a).iter().filter(|n| n.start >= 5 * q).count();
    let was = before.iter().filter(|n| n.start >= 5 * q).count();
    assert!(blocks > was, "eight steps play more notes than two: {was} → {blocks}");
    // The rows off: exactly as before.
    a.edit_matrix("off", |m| m.rows.iter_mut().for_each(|r| r.enabled = false));
    assert_eq!(rendered(&a), before);
}

#[test]
fn a_moving_smooth_takes_each_note_from_the_version_at_its_start() {
    let zig: Vec<(f64, f64)> = (0..=8).map(|i| (f64::from(i) * 0.5, if i % 2 == 0 { 0.0 } else { 4.0 })).collect();
    let mut a = canvas_app(vec![line(&zig)]);
    bars(&mut a, 4);
    let id = ids(&a)[0];
    let before = rendered(&a);
    // Smooth off over the arrangement's first half (where the line is), full over the second.
    a.edit_matrix("rows", |m| {
        let c = m.add_curve();
        m.curve_mut(c).unwrap().strokes = vec![flat(0.0, 0.5, 0.0), flat(0.5, 1.0, 1.0)];
        m.add_row(Source::Curve { id: c }, vec![target(id, Field::Smooth)]).unwrap();
    });
    assert!(a.arrangement_beats() / 2.0 > 4.5, "the line ends inside the first half: {}", a.arrangement_beats());
    assert!(a.canvas.auto.get(&id).is_some_and(Moving::reshapes));
    assert_eq!(rendered(&a), before, "each note by its own start: as drawn");
    // Full all along: smoothed.
    a.edit_matrix("full", |m| {
        let c = m.curves[0].id;
        m.curve_mut(c).unwrap().strokes = vec![flat(0.0, 1.0, 1.0)];
    });
    assert_ne!(rendered(&a), before);
}

#[test]
fn old_projects_load_their_shape_targets() {
    let t = target(7, Field::Dy);
    let text = serde_json::to_string(&t).unwrap();
    assert!(text.contains("\"dy\""), "{text}");
    let back: Target = serde_json::from_str(&text).unwrap();
    assert_eq!(back, t);
    let new = serde_json::to_string(&target(7, Field::Simplify)).unwrap();
    assert!(new.contains("\"simplify\""), "{new}");
}

#[test]
fn neutral_renders_bit_identical() {
    let a = two_lines();
    let plain = crate::app::canvas::render_for(&a.studio, &a.canvas.shapes, a.view.grid, &a.projects.meta.tracks);
    // A shape whose only moving value is its velocity renders the same notes.
    let mut auto = crate::model::shape_xf::Automation::new();
    let mut m = Moving { beats: a.arrangement_beats(), ..Moving::default() };
    m.fields[Field::Velocity.index()] = Some(vec![90.0; 8].into());
    auto.insert(a.canvas.shapes[0].id, m);
    let moving = crate::app::canvas::render_moving(&a.studio, &a.canvas.shapes, a.view.grid, &a.projects.meta.tracks, &auto);
    assert_eq!(plain, moving);
}

#[test]
fn drag_field_reaches_its_value() {
    let mut a = two_lines();
    drag_field(&mut a, Field::Dx, 1.25);
    assert!(a.canvas.shapes.iter().all(|s| s.xf.dx == 1.25));
}

/// A bound control on an engine parameter with no message of its own (`apply`: none) writes it
/// through `write_targets`: an instrument's, an effect's; an automated one gets its lane's point
/// at the playhead instead; one undo step a gesture.
#[test]
fn a_bound_control_on_an_engine_parameter_writes_it_itself() {
    use crate::app::mixer::MixMsg;
    use crate::model::mix::Channel;
    let mut a = crate::app::roll::tests_support::app();
    let synth = a.studio.synth;
    a.studio.reset_history();
    let level = a.inst_axes(a.tab(), &["level"]);
    let before = a.studio.param_of(synth, "level").unwrap();
    super::drag_through(&mut a, &level, &[0.2, 0.4]);
    let now = a.studio.param_of(synth, "level").unwrap();
    assert!((now - 0.4).abs() < 0.02 && (now - before).abs() > 0.01, "{before} → {now}");
    assert_eq!(a.studio.engine.undo_history().len(), 1, "one gesture, one step");
    // An effect's parameter.
    let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Inst(0))));
    let _ = a.update(Message::Mix(MixMsg::AddFx(soundcraft_dsp::plugins::space::SPACE_INFO.id.into())));
    let slot = a.studio.effects(Channel::Inst(0)).iter().find(|f| f.plugin == soundcraft_dsp::plugins::space::SPACE_INFO.id).unwrap().slot;
    let size = a.fx_axes(Channel::Inst(0), slot, &["size"]);
    assert_eq!(size.len(), 1);
    super::drag_to(&mut a, &size, 0.7);
    assert!((a.studio.fx_param(Channel::Inst(0), slot, "size").unwrap() - 0.7).abs() < 0.02);
    // An automated parameter: a point at the playhead, the setting itself as it was.
    let r = a.studio.action("setup", |s, k| s.write_point_of(k, synth, "cutoff", 0, 1000.0, None).map(drop));
    assert!(r.is_ok());
    assert!(a.studio.automated(synth).iter().any(|p| p == "cutoff"));
    let set = a.studio.param_of(synth, "cutoff").unwrap();
    let cutoff = a.inst_axes(a.tab(), &["cutoff"]);
    super::drag_to(&mut a, &cutoff, 4000.0);
    assert_eq!(a.studio.param_of(synth, "cutoff"), Some(set), "its own setting as it was");
    let sounds = a.studio.sounding(synth, "cutoff", a.write_at()).unwrap();
    assert!((sounds - 4000.0).abs() < 60.0, "the lane's point: {sounds}");
}
