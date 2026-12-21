use super::block_shape;
use crate::app::chord_panel::{PanelMsg, Source};
use crate::app::chords::ChordMsg;
use crate::app::{Message, Projects, Tangents};
use crate::model::bars::BarStep;
use crate::model::block::Block;
use crate::model::chords::Kind;
use crate::model::notes::NoteKey;
use crate::model::project::Store;
use crate::model::shapes::{Anchor, Pt, Shape};
use crate::model::transform::Mods;
use crate::state::{CanvasTool, Editor};
use crate::ui::canvas::CanvasInput;
use iced::Point;

const Q: i64 = 960;

pub(crate) fn canvas_app() -> Tangents {
    let mut a = crate::app::roll::tests_support::app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    // C major, so degrees are white keys from c3.
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    while a.studio.bars() < 4 {
        let _ = a.update(Message::Canvas(CanvasInput::Bars(BarStep::Add)));
    }
    a
}

pub(crate) fn at(a: &Tangents, t: f64, d: f64) -> Point {
    let (x, y) = a.canvas_view().to_screen(Pt::new(t, d));
    Point::new(x, y)
}

pub(crate) fn drag(a: &mut Tangents, pts: &[Point], mods: Mods) {
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: pts[0], mods, double: false }));
    for p in &pts[1..] {
        let _ = a.update(Message::Canvas(CanvasInput::Drag { at: *p, mods }));
    }
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: *pts.last().unwrap() }));
}

fn rendered(a: &Tangents) -> Vec<NoteKey> {
    let mut v: Vec<NoteKey> = a.studio.rendered().into_iter().map(|r| r.key).collect();
    v.sort();
    v
}

pub(crate) fn line(inst: usize, d: f64) -> Shape {
    Shape::new(inst, vec![Anchor::corner(Pt::new(0.0, d)), Anchor::corner(Pt::new(2.0, d))])
}

fn handle(a: &Tangents, h: crate::model::transform::BoxHandle) -> Point {
    let r = a.canvas_view().sel_rect(&a.canvas.shapes, &a.view.shape_sel).unwrap();
    let (_, p) = crate::model::transform::box_handles(&r, f64::from(crate::model::canvas::KNOB_TOP)).into_iter().find(|x| x.0 == h).unwrap();
    Point::new(p.0 as f32, p.1 as f32)
}

fn turn(a: &mut Tangents, deg: f32) {
    let knob = handle(a, crate::model::transform::BoxHandle::Rotate);
    let r = a.canvas_view().sel_rect(&a.canvas.shapes, &a.view.shape_sel).unwrap();
    let centre = Point::new(((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32);
    let arm = centre.y - knob.y;
    let rad = deg.to_radians();
    let to = Point::new(centre.x + arm * rad.sin(), centre.y - arm * rad.cos());
    drag(a, &[knob, Point::new(knob.x + 1.0, knob.y), to], Mods::default());
}

#[test]
fn the_block_tool_draws_a_box_of_notes_one_undo_step() {
    let mut a = canvas_app();
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Block));
    let (p, q) = (at(&a, 1.0, 0.0), at(&a, 3.0, 7.0));
    drag(&mut a, &[p, Point::new((p.x + q.x) / 2.0, (p.y + q.y) / 2.0), q], Mods::default());
    assert_eq!(a.canvas.shapes.len(), 1);
    let b = a.canvas.shapes[0].block.as_deref().expect("a block").clone();
    assert_eq!((b.t0, b.t1, b.d0, b.d1, b.steps), (1.0, 3.0, 0.0, 7.0, 2));
    // c3 e3 a3 c4, each from beat 1 to beat 3: the shape renders as a chord, not a line.
    let notes = rendered(&a);
    assert_eq!(notes.iter().map(|n| n.pitch).collect::<Vec<_>>(), vec![48, 52, 57, 60]);
    assert!(notes.iter().all(|n| n.start == Q && n.length == 2 * Q));
    let _ = a.update(Message::Undo);
    assert!(a.canvas.shapes.is_empty() && rendered(&a).is_empty());
    assert!(crate::state::CANVAS_TOOLS.iter().any(|t| t.0 == CanvasTool::Block && t.2 == 'r'));
}

#[test]
fn the_box_handles_stretch_it_and_the_knob_leans_it_into_an_arpeggio() {
    let mut a = canvas_app();
    a.edit_shapes("setup", vec![block_shape(0, Pt::new(0.0, 0.0), Pt::new(2.0, 7.0))]);
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.view.shape_sel = vec![0];
    // The right edge's handle out to beat 4: twice as long, the same notes.
    let from = handle(&a, crate::model::transform::BoxHandle::Scale { x: 1, y: 0 });
    let to = at(&a, 4.0, 3.5);
    let pad = from.x - at(&a, 2.0, 0.0).x;
    drag(&mut a, &[from, Point::new(from.x + 10.0, from.y), Point::new(to.x + pad, from.y)], Mods::default());
    let b = a.canvas.shapes[0].block.as_deref().unwrap().clone();
    assert!((b.t1 - 4.0).abs() < 1e-6 && b.t0 == 0.0, "{b:?}");
    assert!(rendered(&a).iter().all(|n| n.length == 4 * Q));
    let _ = a.update(Message::Undo);
    // The knob turned clockwise: the low notes first, every note as long as before.
    turn(&mut a, 30.0);
    let b = a.canvas.shapes[0].block.as_deref().unwrap().clone();
    assert!(b.skew > 0.0, "{b:?}");
    let notes = rendered(&a);
    assert_eq!(notes.iter().map(|n| n.pitch).collect::<std::collections::BTreeSet<_>>().len(), 4, "the pitches stay");
    let first = |p: u8| notes.iter().find(|n| n.pitch == p).unwrap().start;
    assert!(first(48) < first(52) && first(52) < first(57) && first(57) < first(60), "{notes:?}");
    assert!(notes.iter().all(|n| n.length == 2 * Q));
    // Nearly upright snaps upright.
    let _ = a.update(Message::Undo);
    turn(&mut a, 2.0);
    assert_eq!(a.canvas.shapes[0].block.as_deref().unwrap().skew, 0.0);
}

#[test]
fn the_popup_sets_steps_and_roll_one_undo_step_a_drag() {
    // Bound sliders (see `bind`): a drag through values is one gesture.
    use crate::app::bind::{drag_through, selected_axes};
    use crate::model::shape_xf::Field;
    let mut a = canvas_app();
    a.edit_shapes("setup", vec![block_shape(0, Pt::new(0.0, 0.0), Pt::new(2.0, 7.0))]);
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.view.shape_sel = vec![0];
    let steps = selected_axes(&a, Field::Steps);
    drag_through(&mut a, &steps, &[3.0, 4.0, 5.0]);
    assert_eq!(a.canvas.shapes[0].block.as_deref().unwrap().steps, 5);
    assert_eq!(rendered(&a).len(), 7);
    let roll = selected_axes(&a, Field::Roll);
    drag_through(&mut a, &roll, &[0.25, 0.5]);
    let mut starts: Vec<i64> = rendered(&a).iter().map(|n| n.start).collect();
    starts.sort_unstable();
    assert_eq!(starts, (0..7).map(|k| k * 120).collect::<Vec<_>>(), "half a sixteenth a note");
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0].block.as_deref().unwrap().roll, 0.0, "the roll drag is one step");
    assert_eq!(a.canvas.shapes[0].block.as_deref().unwrap().steps, 5);
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0].block.as_deref().unwrap().steps, 2, "so is the steps drag");
}

#[test]
fn its_chord_is_named_and_drags_to_the_scratchpad() {
    let mut a = canvas_app();
    // c e g: c major.
    a.edit_shapes("setup", vec![Shape::of_block(0, Block { steps: 1, ..Block::new(Pt::new(0.0, 0.0), Pt::new(2.0, 4.0)) })]);
    assert_eq!(a.block_chord(&a.canvas.shapes[0]).map(|c| c.symbol()), Some("C".into()));
    // A cluster (c d e) has no name.
    let cluster = Shape::of_block(0, Block { steps: 1, ..Block::new(Pt::new(0.0, 0.0), Pt::new(2.0, 2.0)) });
    assert!(a.block_chord(&cluster).is_none());
    // Dragged from the popup onto the scratchpad (the chord panel open).
    a.chords.open = true;
    let before = a.projects.meta.scratchpad.len();
    let pm = |m| Message::Chords(ChordMsg::Panel(m));
    let _ = a.update(pm(PanelMsg::Press(Source::Block(0))));
    let _ = a.update(pm(PanelMsg::Move(Point::new(10.0, 10.0))));
    let _ = a.update(pm(PanelMsg::Move(Point::new(40.0, 10.0))));
    let _ = a.update(pm(PanelMsg::Over(Some(before))));
    let _ = a.update(pm(PanelMsg::Release));
    assert_eq!(a.projects.meta.scratchpad.len(), before + 1);
    assert_eq!(a.projects.meta.scratchpad.last().map(|c| c.symbol()), Some("C".into()));
    assert_eq!(a.canvas.shapes.len(), 1, "nothing made on the canvas");
}

#[test]
fn a_chord_dropped_on_the_canvas_is_its_ghost_snapped_by_octaves_and_escape_cancels() {
    let mut a = canvas_app();
    a.chords.open = true;
    let pm = |m| Message::Chords(ChordMsg::Panel(m));
    let src = Source::Cell(1, Kind::Seventh);
    let chord = a.dragged_chord(&src).expect("d minor seventh");
    let field = a.projects.meta.chords.clone();
    let voiced = crate::app::chord_panel::preview_pitches(&chord, field.voicing, field.inversion);
    // Over the canvas near d4 at beat 2.1: the voicing moved by octaves, from beat 2.
    let _ = a.update(pm(PanelMsg::Press(src.clone())));
    let over = at(&a, 2.1, 8.2);
    let _ = a.update(Message::Canvas(CanvasInput::ChordOver(Some(Point::new(over.x - 10.0, over.y)))));
    let _ = a.update(Message::Canvas(CanvasInput::ChordOver(Some(over))));
    let ghost = a.chord_ghost().expect("a ghost");
    let scale = a.inst_scale(0);
    let ghost_pitches = ghost.block.as_deref().unwrap().pitches(&scale);
    assert_eq!(ghost_pitches.len(), voiced.len());
    assert!(ghost_pitches.iter().zip(&voiced).all(|(g, v)| (i32::from(*g) - i32::from(*v)) % 12 == 0), "{ghost_pitches:?} {voiced:?}");
    assert!((i32::from(ghost_pitches[0]) - 62).abs() <= 6, "the octave nearest the pointer");
    let _ = a.update(pm(PanelMsg::Release));
    assert_eq!(a.canvas.shapes.len(), 1);
    let b = a.canvas.shapes[0].block.as_deref().unwrap().clone();
    assert_eq!((b.t0, b.t1), (2.0, 2.0 + a.bar_beats()), "a bar from the grid line");
    let notes: Vec<u8> = rendered(&a).iter().map(|n| n.pitch).collect();
    assert_eq!(notes, ghost_pitches, "the notes are the ghost's");
    assert!(b.chord.is_some(), "it holds the chord's tones");
    let _ = a.update(Message::Undo);
    assert!(a.canvas.shapes.is_empty());
    // Escape while dragging: nothing.
    let _ = a.update(pm(PanelMsg::Press(src)));
    let _ = a.update(Message::Canvas(CanvasInput::ChordOver(Some(Point::new(over.x - 10.0, over.y)))));
    let _ = a.update(Message::Canvas(CanvasInput::ChordOver(Some(over))));
    let _ = a.update(Message::Escape);
    assert!(a.chord_ghost().is_none());
    let _ = a.update(pm(PanelMsg::Release));
    assert!(a.canvas.shapes.is_empty());
}

#[test]
fn octaves_near_stay_in_midi() {
    assert_eq!(Tangents::octave_near(&[48, 52, 55], 62), vec![60, 64, 67]);
    assert_eq!(Tangents::octave_near(&[48, 52, 55], 40), vec![36, 40, 43]);
    assert_eq!(Tangents::octave_near(&[48, 52, 55], 127), vec![120, 124, 127]);
}

#[test]
fn a_blocks_offset_is_its_notes_and_goes_with_copies_and_duplicates() {
    let mut a = canvas_app();
    let mut s = Shape::of_block(0, Block { steps: 1, ..Block::new(Pt::new(0.0, 0.0), Pt::new(2.0, 4.0)) });
    s.nudge_ms = Some(12.0);
    a.edit_shapes("setup", vec![s]);
    let clip = a.studio.instruments()[0].clip;
    let nudges = a.studio.nudges_of(clip);
    assert_eq!(nudges.len(), 3, "each of its notes: {nudges:?}");
    assert!(nudges.values().all(|ms| (*ms - 12.0).abs() < 1e-6));
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Duplicate);
    assert_eq!(a.canvas.shapes.len(), 2);
    assert_eq!(a.canvas.shapes[1].nudge_ms, Some(12.0));
    assert_eq!(a.studio.nudges_of(clip).len(), 6);
    a.view.shape_sel = vec![0];
    a.view.focus = crate::state::Focus::Notes;
    let board = a.selection_clip().unwrap();
    assert!(board.pieces.iter().all(|p| p.nudge_us == Some(12_000)), "{board:?}");
}

#[test]
fn a_duplicated_or_pasted_notes_offset_goes_with_it() {
    let mut a = crate::app::roll::tests_support::app();
    let k = NoteKey { pitch: 60, start: 0, length: Q };
    a.studio.action("setup", |s, key| s.add_notes_with(key, &[(k, 100)])).unwrap();
    let clip = a.studio.synth_clip;
    a.studio.action("nudge", |s, key| s.set_note_nudges(key, clip, &[k], Some(-8.0))).unwrap();
    a.notes = a.studio.notes();
    assert_eq!(a.studio.note_nudge(clip, &k), Some(-8.0));
    a.view.selection = vec![k];
    a.view.focus = crate::state::Focus::Roll;
    a.duplicate_notes();
    let copy = *a.studio.notes().iter().find(|n| **n != k).expect("a copy");
    assert_eq!(a.studio.note_nudge(clip, &copy), Some(-8.0));
    // Pasted where neither is (in the one bar there is).
    let bar = 2 * Q;
    a.view.selection = vec![k];
    let c = a.selection_clip().unwrap();
    assert_eq!(c.pieces[0].nudge_us, Some(-8000));
    a.put_clip(&c, crate::app::note_clip::PasteInto::Notes, bar, "paste");
    assert_eq!(a.studio.note_nudge(clip, &NoteKey { start: bar, ..k }), Some(-8.0));
}

#[test]
fn blocks_and_curves_survive_save_load_bars_and_old_files() {
    let root = crate::tempdir::TempDir::new("blocks-save");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let b = Block { skew: 0.25, roll: -0.5, steps: 3, ..Block::new(Pt::new(0.0, 0.0), Pt::new(2.0, 7.0)) };
    let mut curve = line(0, 3.0);
    curve.mod_curve = true;
    a.edit_shapes("setup", vec![Shape::of_block(0, b.clone()), curve]);
    let notes = rendered(&a);
    assert!(!notes.is_empty());
    a.projects.save(&mut a.studio).unwrap();
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut c = Tangents::with(studio, projects);
    assert_eq!(c.canvas.shapes[0].block.as_deref(), Some(&b));
    assert!(c.canvas.shapes[1].mod_curve);
    assert_eq!(rendered(&c), notes, "the same notes after loading");
    // ×2: a copy a whole arrangement on; /2 back.
    let before = c.canvas.shapes.len();
    let _ = c.update(Message::Canvas(CanvasInput::Bars(BarStep::Double)));
    assert_eq!(c.canvas.shapes.len(), 2 * before);
    assert_eq!(rendered(&c).len(), 2 * notes.len());
    let _ = c.update(Message::Canvas(CanvasInput::Bars(BarStep::Halve)));
    assert_eq!(rendered(&c), notes);
}

#[test]
fn a_modulation_curve_plays_nothing_drives_its_row_and_plays_notes_again() {
    let mut a = canvas_app();
    let _ = a.update(Message::AddInstrument);
    let rise = Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(4.0, 7.0))]);
    a.edit_shapes("setup", vec![line(0, 0.0), rise]);
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.view.shape_sel = vec![1];
    let with_both = rendered(&a).len();
    a.move_layer(None);
    assert!(a.canvas.shapes[1].mod_curve);
    assert!(rendered(&a).len() < with_both, "a curve renders no notes");
    assert!(a.studio.rendered().iter().all(|r| r.key.pitch == 48));
    let track = a.studio.synth.0;
    a.edit_matrix("row", |m| {
        m.add_row(
            crate::model::matrix::Source::Shape { index: 1 },
            vec![crate::model::matrix::Target { track, what: crate::model::matrix::What::Pan }],
        );
    });
    let sig = crate::model::matrix::shape_signal(&a.canvas.shapes[1], 4.0, 8);
    assert!(sig[0] < 0.05 && sig[7] > 0.8, "{sig:?}");
    assert_eq!(a.source_label(&crate::model::matrix::Source::Shape { index: 1 }), "canvas curve 1");
    assert_eq!(a.curve_count(), 1);
    let curves = crate::app::canvas_list::CURVES;
    let _ = a.update(Message::CanvasFlag(curves, crate::app::canvas_list::Flag::Hide));
    assert!(!a.shape_editable(&a.canvas.shapes[1]) && a.shape_editable(&a.canvas.shapes[0]));
    let _ = a.update(Message::CanvasFlag(curves, crate::app::canvas_list::Flag::Hide));
    let _ = a.update(Message::CanvasInst(curves));
    assert_eq!(a.view.shape_sel, vec![1], "a click on its row selects the curves");
    // Notes again, on the second instrument: the row keeps following it.
    a.move_layer(Some(1));
    assert!(!a.canvas.shapes[1].mod_curve && a.canvas.shapes[1].inst == 1);
    assert!(a.studio.rendered().iter().any(|r| r.inst == 1));
    assert_eq!(a.projects.meta.matrix.rows.last().map(|r| r.source.clone()), Some(crate::model::matrix::Source::Shape { index: 1 }));
    let _ = a.update(Message::Undo);
    assert!(a.canvas.shapes[1].mod_curve, "one undo step");
}

#[test]
fn move_to_takes_the_selection_to_another_instrument() {
    let mut a = canvas_app();
    let _ = a.update(Message::AddInstrument);
    a.edit_shapes("setup", vec![line(0, 0.0), block_shape(0, Pt::new(0.0, 2.0), Pt::new(2.0, 6.0))]);
    a.view.shape_sel = vec![0, 1];
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::Layer(Some(1))));
    assert!(a.canvas.shapes.iter().all(|s| s.inst == 1));
    assert!(a.studio.rendered().iter().all(|r| r.inst == 1));
    let _ = a.update(Message::Undo);
    assert!(a.canvas.shapes.iter().all(|s| s.inst == 0));
    a.view.shape_sel = vec![1];
    a.move_layer(None);
    assert!(!a.canvas.shapes[1].mod_curve, "a block chord is never a curve");
}

#[test]
fn the_curve_colour_is_a_pref_readable_on_both_themes() {
    use crate::model::theme::CurveColour;
    use crate::ui::theme::{Palette, contrast, curve_ink, install};
    for p in [Palette::DARK, Palette::LIGHT] {
        install(p);
        for c in CurveColour::ALL {
            assert!(contrast(curve_ink(c), crate::ui::theme::background()) >= 2.5, "{c:?}");
        }
    }
    install(Palette::LIGHT);
    assert_eq!(curve_ink(CurveColour::White), crate::ui::theme::text(), "white is the ink on paper");
    install(Palette::DARK);
    let mut a = canvas_app();
    let _ = a.update(Message::Look(crate::app::look_feel::LookMsg::CurveColour(CurveColour::Mint)));
    assert_eq!(a.look.prefs.curve_colour, CurveColour::Mint);
}

/// The canvas selection's colour: the text's ink unless set; set, its box and marquee are
/// drawn in it, dotted, on either theme.
#[test]
fn the_selection_colour_is_a_pref_its_box_drawn_dotted_in_it() {
    use crate::model::theme::CurveColour;
    use crate::ui::theme::{Palette, curve_ink, install};
    let mut a = canvas_app();
    for p in [Palette::DARK, Palette::LIGHT] {
        install(p);
        let _ = a.update(Message::Look(crate::app::look_feel::LookMsg::SelectionColour(CurveColour::White)));
        assert_eq!(a.selection_ink(), crate::ui::theme::text(), "by default the ink, as before");
        let _ = a.update(Message::Look(crate::app::look_feel::LookMsg::SelectionColour(CurveColour::Amber)));
        assert_eq!(a.look.prefs.selection_colour, CurveColour::Amber);
        assert_eq!(a.selection_ink(), curve_ink(CurveColour::Amber));
        let line = crate::ui::canvas::box_line(a.selection_ink());
        assert_eq!(line.line_dash.segments, crate::ui::canvas::BOX_DOTS.as_slice(), "dotted");
        let iced::widget::canvas::Style::Solid(c) = line.style else { panic!("a plain colour") };
        assert_eq!((c.r, c.g, c.b), (curve_ink(CurveColour::Amber).r, curve_ink(CurveColour::Amber).g, curve_ink(CurveColour::Amber).b));
    }
    install(Palette::DARK);
}
