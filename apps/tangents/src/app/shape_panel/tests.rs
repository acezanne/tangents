use super::*;
use crate::app::matrix_window::MatrixMsg;
use crate::app::physics::PhysMsg;
use crate::model::matrix::Target;
use crate::state::Popup;
use crate::app::roll::tests_support::app;
use crate::model::shapes::{Anchor, Pt};
use crate::state::{CanvasTool, Editor};
use iced::Rectangle;
use iced::advanced::widget::{Id, Operation};

fn curve(inst: usize) -> Shape {
    Shape::new(inst, crate::model::shapes::smooth(&[Pt::new(4.0, 0.0), Pt::new(5.0, 3.0), Pt::new(6.0, 0.0)]))
}

#[test]
fn the_heads_words_are_what_whose_and_where() {
    let words = |s: &str| {
        let (a, b, c) = head_words(s);
        [a, b, c].join("|")
    };
    assert_eq!(words("curve · synth 3 · 2.1 · 3.75 beats · vel 100"), "curve|synth 3|2.1 · 3.75 beats");
    assert_eq!(words("line · 2.1 · 1 beat"), "line||2.1 · 1 beat");
}

#[test]
fn the_panel_is_as_wide_as_its_sliders_whatever_is_open_and_every_slider_row_is_two_lines() {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let mut brush = curve(0);
    brush.ink = Some(Box::new(crate::model::ink::Ink::drawn(&[(0.0, 0.0), (10.0, 4.0), (30.0, 0.0)], &[0.0, 0.1, 0.2], 0.5, None, 0.1)));
    let block = Shape::of_block(0, crate::model::block::Block::new(Pt::new(0.0, 0.0), Pt::new(2.0, 4.0)));
    let line = Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 5.0)), Anchor::corner(Pt::new(2.0, 5.0))]);
    a.edit_shapes("setup", vec![curve(0), brush, block, line]);
    a.view.canvas_tool = CanvasTool::Select;
    assert!(a.shape_panel().is_none(), "nothing selected: none");
    let names = |a: &Tangents| -> Vec<String> { a.shape_panel().unwrap().2.into_iter().map(|m| m.0).collect() };
    let gaps = |a: &Tangents, of: &[&str]| {
        let (size, _, marks) = a.shape_panel().unwrap();
        assert_eq!(size.0, PANEL_W);
        assert_eq!(PANEL_W, SLIDER_W + 2.0 * PANEL_PAD + REACH, "the sliders set the room kept, the owner's line the rest");
        for w in marks.windows(2) {
            if of.contains(&w[0].0.as_str()) {
                assert_eq!(w[1].1 - w[0].1, STACK_H + ROW_GAP, "{}: its name's line, then its slider's", w[0].0);
            }
        }
        size.1
    };
    // A curve: its header, then the rows in their order.
    a.view.shape_sel = vec![0];
    let closed = ["header", "pulse", "velocity", "mirror", "smooth", "simplify", "notes", "derivatives"];
    assert_eq!(names(&a), closed);
    let plain = gaps(&a, &["smooth"]);
    // Its transform open: the section under its line, the panel no wider.
    let _ = a.update(Message::Tip(TipMsg::XfFold));
    let open = names(&a);
    let at = open.iter().position(|n| n == "mirror").unwrap();
    assert_eq!(open[at + 1..at + 7], ["as steps", "x offset", "y offset", "anchor", "x scale", "y scale"].map(String::from));
    assert!(gaps(&a, &["x offset", "x scale"]) > plain);
    // A derivative made: open, the transform folded.
    let _ = a.update(Message::Phys(PhysMsg::Add));
    let with = names(&a);
    assert_eq!(with[..closed.len()], closed.map(String::from));
    let own = ["open derivative", "math", "gravity", "inertia", "friction", "attraction", "targets", "to notes"];
    assert_eq!(with[closed.len()..], own.map(String::from));
    gaps(&a, &["gravity", "inertia", "friction"]);
    // The pulse open: the derivative is a line again until it folds.
    let _ = a.update(Message::Toggle(Popup::Pulse));
    let pulse = names(&a);
    assert_eq!(pulse[1..9], ["pulse", "on note change", "fixed", "grids", "euclidean", "patterns", "numbers", "bar"].map(String::from));
    assert_eq!(pulse.last().unwrap(), "derivative");
    let _ = a.update(Message::Dismiss);
    assert_eq!(names(&a), with, "escape folds it");
    // A brush stroke, a block chord, several at once.
    a.view.shape_sel = vec![1];
    let ink = names(&a);
    let at = ink.iter().position(|n| n == "expression").unwrap();
    assert_eq!(ink[at..at + 4], ["expression", "tip", "smooth", "simplify"].map(String::from));
    let marks = a.shape_panel().unwrap().2;
    assert_eq!(marks[at + 2].1 - marks[at + 1].1, crate::app::tips::ROW_H + ROW_GAP + GROUP_GAP, "a small margin under the tip");
    gaps(&a, &["expression"]);
    a.view.shape_sel = vec![2];
    assert_eq!(names(&a), ["header", "pulse", "velocity", "steps", "roll", "chord", "mirror", "notes"], "nothing to derive");
    gaps(&a, &["velocity", "steps", "roll"]);
    a.view.shape_sel = vec![0, 1, 2, 3];
    assert_eq!(names(&a)[0], "header");
}

/// The panel's box and its texts' (in the window).
#[derive(Default)]
struct Seen {
    panel: Option<Rectangle>,
    texts: Vec<(String, Rectangle)>,
    /// The words from the panel on (it is a layer over the window: the margin's words it lies
    /// over come before it).
    panel_from: usize,
}

impl Operation for Seen {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(PANEL_ID)) {
            self.panel = Some(bounds);
            self.panel_from = self.texts.len();
        }
    }
    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.texts.push((text.to_string(), bounds));
    }
}

/// In the window, small and large, the inspector open and shut: with a drawing tool on (its
/// options' strip beside the rail) there is no panel; with the select tool the panel ends on
/// its line by the canvas (see `tool_row`), not over the tools' row; each slider's name stands at the panel's
/// left with its readout at the right on one line, the next row a slider's height under it.
#[test]
fn in_the_window_the_narrow_panel_stands_clear_of_the_rails_options_and_the_canvas() {
    for size in ["960x640", "1440x900"] {
        for inspector in [true, false] {
            let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
                eprintln!("no GPU: skipped");
                return;
            };
            let what = format!("{size}, inspector {inspector}");
            look.step(&format!("size={size}")).unwrap();
            let _ = look.app.update(Message::SetEditor(Editor::Canvas));
            if look.app.view.synth_open != inspector {
                let _ = look.app.update(Message::ToggleSynthPane);
            }
            look.app.edit_shapes("setup", vec![curve(0)]);
            look.app.view.shape_sel = vec![0];
            for tool in [CanvasTool::Brush, CanvasTool::Wave, CanvasTool::Select] {
                let _ = look.app.update(Message::SetCanvasTool(tool));
                look.app.view.shape_sel = vec![0];
                let _ = look.app.update(Message::SetCanvasTool(tool));
                look.settle(&[]);
                let mut seen = Seen::default();
                look.operate(&mut seen);
                if tool != CanvasTool::Select {
                    assert!(seen.panel.is_none(), "{what}, {tool:?}: no panel with a drawing tool");
                    let strip = look.app.submenu_at().0 + theme::RAIL_W;
                    assert!(strip <= look.app.canvas_origin().0, "{what}, {tool:?}: the strip to {strip}");
                    continue;
                }
                let panel = seen.panel.unwrap_or_else(|| panic!("{what}: the panel"));
                // (Taller than the room down to the zoom corner, it scrolls: what shows of it.)
                let shown = Rectangle { height: panel.height.min(look.app.panel_room()), ..panel };
                let (ox, _) = look.app.canvas_origin();
                assert!((panel.width - PANEL_W).abs() < 0.5, "{what}: {panel:?}");
                let line = look.app.panel_line();
                assert!(line <= ox || look.app.panel_over_margin(), "{what}: clear of the margin where there is room");
                assert!((panel.x + panel.width - line).abs() < 0.5, "{what}, {tool:?}: the panel to {}, the line at {line}", panel.x + panel.width);
                // The row (where it is drawn, see `tool_row`): not under the panel.
                for t in look.app.tools_in_window() {
                    assert!(!t.intersects(&shown), "{what}, {tool:?}: the panel {shown:?} over the tools' {t:?}");
                }
                // The rows: name left, readout right, on one line; the next a row down.
                let inside: Vec<&(String, Rectangle)> =
                    seen.texts[seen.panel_from..].iter().filter(|t| t.1.x >= panel.x && t.1.x < panel.x + panel.width && t.1.y >= panel.y).collect();
                let of = |w: &str| inside.iter().find(|t| t.0 == w).unwrap_or_else(|| panic!("{what}: `{w}` in the panel")).1;
                let (vel, value, smooth) = (of("velocity"), of("100"), of("smooth"));
                assert!((vel.x - (panel.x + PANEL_PAD)).abs() < 0.5, "{what}: {vel:?}");
                assert!((value.x + value.width - (panel.x + PANEL_W - PANEL_PAD)).abs() < 0.5, "{what}: the readout ends with the slider: {value:?}");
                assert!(
                    (value.center_y() - vel.center_y()).abs() < 1.0 && smooth.y - vel.y > STACK_H + ROW_GAP + ROUND,
                    "{what}: {vel:?} {value:?} {smooth:?}"
                );
                assert!(inside.iter().all(|t| t.1.x + t.1.width <= panel.x + PANEL_W - PANEL_PAD + 0.5), "{what}: every word inside: {inside:?}");
            }
        }
    }
}

/// Mirror and invert are in the panel, under the velocity: a click there flips the selection (one
/// undo step); with nothing selected there is no panel and nothing there to press.
#[test]
fn mirror_and_invert_in_the_panel_act_on_the_selection() {
    let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    look.step("size=1440x900").unwrap();
    let _ = look.app.update(Message::SetEditor(Editor::Canvas));
    // (Lopsided, so either mirror changes it.)
    let lop = Shape::new(0, crate::model::shapes::smooth(&[Pt::new(4.0, 0.0), Pt::new(4.5, 3.0), Pt::new(6.0, 1.0)]));
    look.app.edit_shapes("setup", vec![lop, curve(0)]);
    look.app.view.shape_sel = vec![0];
    let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Select));
    look.settle(&[]);
    let mut seen = Seen::default();
    look.operate(&mut seen);
    let panel = seen.panel.expect("the panel");
    let (_, _, marks) = look.app.shape_panel().unwrap();
    let names: Vec<&str> = marks.iter().map(|m| m.0.as_str()).collect();
    let after_head = names.iter().position(|n| *n == "mirror").expect("a mirror row");
    assert_eq!(names[..after_head], ["header", "pulse", "velocity"]);
    let y = panel.y + marks[after_head].1 + ROUND / 2.0;
    let (time, pitch) = (iced::Point::new(panel.x + PANEL_PAD + ROUND / 2.0, y), iced::Point::new(panel.x + PANEL_PAD + ROUND * 1.5, y));
    let before = look.app.canvas.shapes.clone();
    for (at, axis) in [(time, "time"), (pitch, "pitch")] {
        look.step(&format!("click={},{}", at.x, at.y)).unwrap();
        assert_ne!(look.app.canvas.shapes[0], before[0], "the selected shape mirrored in {axis}");
        assert_eq!(look.app.canvas.shapes[1], before[1], "the other one as it was");
        assert_eq!(look.app.view.shape_sel, vec![0], "still selected");
        let _ = look.app.update(Message::Undo);
        assert_eq!(look.app.canvas.shapes, before, "one undo step");
        look.settle(&[]);
    }
    // Nothing selected: no panel, nothing to press there.
    look.app.view.shape_sel.clear();
    let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Select));
    look.settle(&[]);
    look.step(&format!("click={},{}", time.x, time.y)).unwrap();
    assert_eq!(look.app.canvas.shapes, before, "no mirror without a selection");
}

/// Duplicate and delete are in the panel's header: a click there is the canvas's own action, one
/// undo step, whatever has the keys.
#[test]
fn duplicate_and_delete_in_the_header_are_one_undo_step_each() {
    let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    look.step("size=1440x900").unwrap();
    let _ = look.app.update(Message::SetEditor(Editor::Canvas));
    look.app.edit_shapes("setup", vec![curve(0)]);
    let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Select));
    let before = look.app.canvas.shapes.clone();
    for (from_right, left) in [(1.5, 2), (0.5, 0)] {
        look.app.view.shape_sel = vec![0];
        look.app.view.focus = crate::state::Focus::Drums;
        look.settle(&[]);
        let mut seen = Seen::default();
        look.operate(&mut seen);
        let panel = seen.panel.expect("the panel");
        let (x, y) = (panel.x + PANEL_W - PANEL_PAD - ROUND * from_right, panel.y + EDGE + 5.0 + ROUND / 2.0);
        look.step(&format!("click={x},{y}")).unwrap();
        assert_eq!(look.app.canvas.shapes.len(), left);
        let _ = look.app.update(Message::Undo);
        assert_eq!(look.app.canvas.shapes, before, "one undo step");
    }
}

fn held(t: f64, len: f64, d: f64) -> Shape {
    Shape::new(0, vec![Anchor::corner(Pt::new(t, d)), Anchor::corner(Pt::new(t + len, d))])
}

/// The pulse changes the selected shapes that take one, one undo step each, shows mixed where
/// they differ, and is unavailable for shapes without note handles.
#[test]
fn the_pulse_changes_the_selected_shapes_only_mixed_and_unavailable() {
    use crate::app::draw_aids::Common;
    use crate::model::grid::Grid;
    use crate::model::pulse::Pulse;
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let block = Shape::of_block(0, crate::model::block::Block::new(Pt::new(2.0, 0.0), Pt::new(3.0, 4.0)));
    let modc = Shape { mod_curve: true, ..held(0.0, 1.0, 6.0) };
    a.edit_shapes("setup", vec![held(0.0, 1.0, 0.0), held(0.0, 1.0, 3.0), block, modc]);
    a.studio.reset_history();
    a.view.canvas_tool = CanvasTool::Select;
    let count = |a: &Tangents, i: usize| a.notes_of(&a.canvas.shapes[i]).len();
    let set = |a: &mut Tangents, p: Pulse| drop(a.update(Message::Tip(TipMsg::Pulse(p))));
    assert_eq!((count(&a, 0), count(&a, 1)), (1, 1));
    let (drawn, others) = (a.studio.rendered(), a.canvas.shapes[1..].to_vec());
    a.view.shape_sel = vec![0];
    assert!(a.shape_pulse() == Some(Common::All(Pulse::Change)), "the default");
    set(&mut a, Pulse::Fixed(None));
    let per = count(&a, 0);
    assert!(per > 1 && a.studio.rendered().len() == drawn.len() + per - 1, "a note a step");
    assert_eq!(a.canvas.shapes[1..], others[..], "the others as they were");
    set(&mut a, Pulse::Fixed(Some(Grid { den: 8, triplet: false })));
    assert_eq!(count(&a, 0), 2, "two eighths in the beat");
    let _ = a.update(Message::Undo);
    assert!(a.shape_pulse() == Some(Common::All(Pulse::Fixed(None))), "one undo step each");
    set(&mut a, Pulse::Change);
    assert_eq!(a.studio.rendered(), drawn, "on note change is as it always was");
    set(&mut a, Pulse::Fixed(None));
    // Two that differ: mixed; a change goes to both (the block chord and the modulation curve
    // selected with them are left alone).
    a.view.shape_sel = vec![0, 1, 2, 3];
    assert!(a.shape_pulse() == Some(Common::Mixed));
    set(&mut a, Pulse::Change);
    assert!(a.shape_pulse() == Some(Common::All(Pulse::Change)));
    assert_eq!(a.canvas.shapes[2..], others[1..], "block chord and modulation curve untouched");
    // Only those: unavailable, and a message changes nothing.
    for sel in [vec![2], vec![3], vec![2, 3]] {
        a.view.shape_sel = sel;
        assert!(a.shape_pulse().is_none());
        let _ = a.update(Message::Toggle(Popup::Pulse));
        assert!(!a.pulse_open() && a.shape_panel().unwrap().2.iter().any(|m| m.0 == "pulse"), "shown, unavailable");
        a.view.popup = None;
        let before = a.canvas.shapes.clone();
        set(&mut a, Pulse::Fixed(None));
        assert_eq!(a.canvas.shapes, before);
    }
}

/// A euclidean pulse: its notes at the pattern's steps of each bar, counted from the bar line
/// wherever the shape begins, a step long each; the same in the song (what plays and what a
/// mixdown renders); the panel stays open while patterns are tried.
#[test]
fn a_euclidean_pulse_plays_its_steps_from_the_bar_line_and_the_panel_stays_open() {
    use crate::model::pulse::{Euclid, Pulse};
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(crate::ui::canvas::CanvasInput::Bars(crate::model::bars::BarStep::Add)));
    // From the second beat of the first bar on, a bar and a half.
    a.edit_shapes("setup", vec![held(1.0, 6.0, 0.0)]);
    a.view.canvas_tool = CanvasTool::Select;
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Toggle(Popup::Pulse));
    let starts = |a: &Tangents| -> Vec<f64> { a.notes_of(&a.canvas.shapes[0]).iter().map(|n| (n.from * 1000.0).round() / 1000.0).collect() };
    let try_on = |a: &mut Tangents, k: u8, n: u8| {
        let _ = a.update(Message::Tip(TipMsg::Pulse(Pulse::Euclid(Euclid { k, n }))));
        assert!(a.pulse_open(), "still open");
    };
    // (3,8): eighths 0, 3, 6 of each bar.
    try_on(&mut a, 3, 8);
    assert_eq!(starts(&a), [1.5, 3.0, 4.0, 5.5]);
    let tpb = a.studio.ticks_per_beat() as f64;
    let mut song: Vec<(f64, f64)> = a.studio.rendered().iter().map(|n| (n.key.start as f64 / tpb, n.key.length as f64 / tpb)).collect();
    song.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(song.iter().map(|n| n.0).collect::<Vec<_>>(), starts(&a), "what plays is what shows");
    assert!(song.iter().all(|n| n.1 <= 0.5 + 1e-9), "a step long: {song:?}");
    // Any other, by its numbers: two of five steps, a bar the cycle all the same.
    try_on(&mut a, 2, 5);
    assert_eq!(starts(&a), [1.6, 4.0, 5.6]);
}

/// "notes" off: silent on its own instrument (one undo step), still a matrix source, and moved
/// by the matrix as any bound control.
#[test]
fn the_notes_toggle_silences_the_shape() {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    a.edit_shapes("setup", vec![held(0.0, 4.0, 0.0), held(0.0, 4.0, 5.0)]);
    a.view.canvas_tool = CanvasTool::Select;
    a.view.shape_sel = vec![0];
    let all = a.studio.rendered();
    let _ = a.update(Message::Tip(TipMsg::Notes(false)));
    assert_eq!(a.studio.rendered().len(), all.len() - 1);
    assert!(a.row_signal_at(&crate::model::matrix::Row::new(900, Source::Shape { index: 0 }, vec![]), 0).is_some());
    let text = serde_json::to_string(&a.canvas.shapes[0]).unwrap();
    assert!(serde_json::from_str::<Shape>(&text).unwrap().silent);
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.rendered(), all, "one undo step");
    let target = Target { track: 0, what: What::ShapeXf { shape: a.canvas.shapes[0].id, field: Field::Notes } };
    assert!(a.target_status(&target).is_none(), "a target the matrix reaches");
}

/// A derivative's targets: a matrix row each, switched, aimed elsewhere and removed one by one;
/// math instead of physics moves them by the curve's derivative.
#[test]
fn a_derivative_has_several_targets_each_its_own_switch() {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    a.edit_shapes("setup", vec![curve(0)]);
    a.view.canvas_tool = CanvasTool::Select;
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Phys(PhysMsg::Add));
    let id = a.canvas.shapes[0].tangents[0].id;
    let track = a.studio.synth.0;
    let to = |what: What| Target { track, what };
    let aim = |a: &mut Tangents, at: Option<(u64, usize)>, what: What| {
        let _ = a.update(Message::Phys(PhysMsg::Pick(id, at)));
        assert!(a.connect_tangent(vec![to(what)]));
        a.ctx.picking = None;
    };
    aim(&mut a, None, What::Volume);
    aim(&mut a, None, What::Pan);
    let targets = |a: &Tangents| -> Vec<(u64, bool, What)> { a.derivative_targets(id).map(|(r, _, l)| (r.id, r.enabled, l.target.what.clone())).collect() };
    let two = targets(&a);
    assert_eq!(two.iter().map(|t| t.2.clone()).collect::<Vec<_>>(), [What::Volume, What::Pan]);
    // One off, the other as it was; its range is kept when it is aimed elsewhere.
    let _ = a.update(Message::Matrix(MatrixMsg::Enable(two[0].0)));
    assert_eq!(targets(&a).iter().map(|t| t.1).collect::<Vec<_>>(), [false, true]);
    a.edit_matrix("range", |m| m.row_mut(two[1].0).unwrap().targets[0].max = 0.5);
    aim(&mut a, Some((two[1].0, 0)), What::Send { n: 0 });
    let l = a.derivative_targets(id).nth(1).unwrap().2.clone();
    assert_eq!((l.target.what, l.max), (What::Send { n: 0 }, 0.5));
    // The shape's notes beside them.
    let _ = a.update(Message::Phys(PhysMsg::Notes(id)));
    assert!(a.canvas.shapes[0].tangents[0].notes && targets(&a).len() == 2);
    let _ = a.update(Message::Phys(PhysMsg::Notes(id)));
    // Its curve: the shape's own, then its first derivative; one undo step.
    // (Two bars: the shape is in the second.)
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    a.sync();
    let signal = |a: &Tangents| a.tangent_source(id, 512, 0).unwrap();
    let same = signal(&a);
    let _ = a.update(Message::Phys(PhysMsg::Order(id, 1)));
    let first = signal(&a);
    assert_ne!(first, same);
    // The ball's settings are applied to the curve chosen: one model, not either or.
    let _ = a.update(Message::Phys(PhysMsg::Set(id, soundcraft_mix::physics::Param::Inertia, 0.5)));
    let _ = a.update(Message::Phys(PhysMsg::Done));
    let heavy = signal(&a);
    assert!(heavy != first && heavy != same, "the ball on the first derivative");
    let _ = a.update(Message::Phys(PhysMsg::Order(id, 0)));
    assert!(signal(&a) != heavy && signal(&a) != same, "and on the shape's own curve");
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(signal(&a), same);
    // Removed one by one: the derivative stays; removed itself, its rows go.
    let _ = a.update(Message::Phys(PhysMsg::Drop((two[0].0, 0))));
    assert_eq!((targets(&a).len(), a.canvas.shapes[0].tangents.len()), (1, 1));
    let _ = a.update(Message::Phys(PhysMsg::Remove(id)));
    assert!(targets(&a).is_empty() && a.canvas.shapes[0].tangents.is_empty());
}

/// The panel fits the room down to the zoom corner whatever is open, at both sizes, for a brush
/// stroke with a derivative (the most rows); its heights are printed.
#[test]
fn the_panel_fits_the_window_whatever_is_open() {
    for size in ["960x640", "1440x900"] {
        let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        for step in [&format!("size={size}"), "msg=physics-shape", "msg=tangent:cutoff:0,0.5,0.2,1"] {
            look.step(step).unwrap();
        }
        let id = look.app.canvas.shapes.last().unwrap().tangents[0].id;
        let row = look.app.derivative_targets(id).next().map(|(r, n, _)| (r.id, n)).unwrap();
        let steps = [
            ("physics", Message::Tick(std::time::Instant::now())),
            ("physics, a target's sliders", Message::Phys(PhysMsg::Target(row))),
            ("physics on the first derivative, a target's sliders", Message::Phys(PhysMsg::Order(id, 1))),
            ("physics on the first derivative", Message::Phys(PhysMsg::Target(row))),
            ("closed", Message::Phys(PhysMsg::Open(id))),
            ("transform", Message::Tip(TipMsg::XfFold)),
            ("pulse", Message::Toggle(Popup::Pulse)),
        ];
        for (what, m) in steps {
            let _ = look.app.update(m);
            look.settle(&[]);
            let (h, room) = (look.app.shape_panel().unwrap().0.1, look.app.panel_room());
            eprintln!("panel {size} {what}: {h} of {room}");
            // (The physics sliders and a target's in the small window: they scroll a little.)
            let scrolls = size == "960x640" && what.contains("physics");
            assert!(h <= room || scrolls, "{size} {what}: {h} of {room}");
        }
    }
}
