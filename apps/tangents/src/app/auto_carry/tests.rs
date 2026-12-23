use super::*;
use crate::app::Message;
use crate::app::auto_strip::tests::{add, app, drag, heard};
use crate::model::auto_tabs::TabId;
use crate::model::bars::BarStep;
use crate::model::notes::NoteKey;
use crate::model::shapes::{Anchor, Pt};
use crate::state::{CanvasTool, Focus};
use crate::ui::canvas::CanvasInput;

/// Track `t`'s volume up over the first bar, half way after it.
fn ramp(a: &mut Tangents, t: TrackId) -> TabId {
    let id = add(a, t.0, "volume");
    a.mx.tool = CanvasTool::Line;
    drag(a, t.0, (0.0, 0.0), (1.0, 1.0));
    drag(a, t.0, (1.0, 0.5), (4.0, 0.5));
    id
}

fn is(a: &Tangents, id: &TabId, bar: f64, v: f32) {
    let got = heard(a, id, bar);
    assert!((got - v).abs() < 0.03, "at bar {bar}: {got} for {v}");
}

fn bars(a: &mut Tangents, s: BarStep) {
    let _ = a.update(Message::Canvas(CanvasInput::Bars(s)));
}

/// A bar long note on the piano roll track, selected.
fn note(a: &mut Tangents) -> TrackId {
    let t = a.studio.roll_tracks()[0].track;
    a.edit_roll(t);
    let n = NoteKey { pitch: 57, start: 0, length: a.studio.ticks_per_bar() };
    a.studio.action("note", |s, k| s.add_notes_with(k, &[(n, 100)])).unwrap();
    let _ = a.update(Message::Scrolled);
    t
}

fn pick(a: &mut Tangents) {
    a.view.selection = a.studio.notes();
    a.view.focus = Focus::Roll;
}

#[test]
fn notes_duplicated_or_pasted_bring_their_curve_in_one_step() {
    let mut a = app();
    let t = note(&mut a);
    let id = ramp(&mut a, t);
    // Turned off, it is carried all the same.
    let _ = a.update(Message::Autos(t.0, crate::app::auto_strip::AutoMsg::Enable(id.clone(), false)));
    pick(&mut a);
    let _ = a.update(Message::Duplicate);
    assert_eq!(a.studio.notes().len(), 2);
    is(&a, &id, 0.25, 0.25);
    is(&a, &id, 1.25, 0.25);
    is(&a, &id, 1.75, 0.75);
    is(&a, &id, 2.5, 0.5);
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.notes().len(), 1);
    is(&a, &id, 1.25, 0.5);
    let _ = a.update(Message::Redo);
    is(&a, &id, 1.25, 0.25);
    let _ = a.update(Message::Undo);
    // Copied, the note gone and the curve changed since: the paste brings what was copied.
    pick(&mut a);
    let _ = a.update(Message::Cut);
    let row = a.projects.meta.matrix.rows[0].id;
    let curve = auto_tabs::curve_of(&a.projects.meta.matrix, row).unwrap();
    a.edit_matrix("flat", |m| m.curve_mut(curve).unwrap().strokes = auto_tabs::flat(0.5));
    let _ = a.update(Message::Paste);
    assert_eq!(a.studio.notes().len(), 1);
    is(&a, &id, 0.25, 0.25);
    let _ = a.update(Message::Undo);
    is(&a, &id, 0.25, 0.5);
    assert!(a.studio.notes().is_empty());
}

#[test]
fn hits_and_shapes_bring_theirs() {
    let mut a = app();
    let d = a.studio.base_drums;
    let id = ramp(&mut a, d);
    let bar = a.studio.ticks_per_bar();
    let old = a.studio.drum_hits_of(d);
    a.studio
        .action("hits", |s, k| {
            s.delete_drum_hits(k, d, &old).and_then(|()| s.add_drum_hits(k, d, &[(0, 0, 240, 100, 0), (1, bar - 240, 240, 100, 0)]))
        })
        .unwrap();
    let _ = a.update(Message::Scrolled);
    a.view.drum_sel = a.studio.drum_hits_of(d);
    a.view.focus = Focus::Drums;
    let _ = a.update(Message::Duplicate);
    is(&a, &id, 1.25, 0.25);
    let _ = a.update(Message::Undo);
    is(&a, &id, 1.25, 0.5);

    let synth = a.studio.instruments()[0].track;
    let id = ramp(&mut a, synth);
    let line = Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(4.0, 3.0))]);
    a.edit_shapes("draw", vec![line]);
    let _ = a.update(Message::Scrolled);
    a.view.focus = Focus::Notes;
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Duplicate);
    assert_eq!(a.canvas.shapes.len(), 2);
    is(&a, &id, 1.25, 0.25);
    is(&a, &id, 2.5, 0.5);
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes.len(), 1);
    is(&a, &id, 1.25, 0.5);
}

#[test]
fn bars_added_doubled_and_taken_away_take_the_curves_along() {
    let mut a = app();
    let d = a.studio.base_drums;
    let id = ramp(&mut a, d);
    a.mx.tool = CanvasTool::Line;
    drag(&mut a, d.0, (3.0, 1.0), (4.0, 0.0));
    bars(&mut a, BarStep::Add);
    assert_eq!(a.studio.bars(), 5);
    is(&a, &id, 0.25, 0.25);
    is(&a, &id, 2.5, 0.5);
    is(&a, &id, 3.25, 0.75);
    is(&a, &id, 4.25, 0.75);
    let _ = a.update(Message::Undo);
    is(&a, &id, 3.25, 0.75);
    bars(&mut a, BarStep::Double);
    is(&a, &id, 4.25, 0.25);
    is(&a, &id, 7.25, 0.75);
    let _ = a.update(Message::Undo);
    bars(&mut a, BarStep::Remove);
    assert_eq!(a.studio.bars(), 3);
    is(&a, &id, 0.25, 0.25);
    is(&a, &id, 2.5, 0.5);
    let _ = a.update(Message::Undo);
    is(&a, &id, 3.25, 0.75);
}

#[test]
fn a_duplicated_track_has_curves_of_its_own() {
    let mut a = app();
    for t in [a.studio.base_drums, a.studio.roll_tracks()[0].track, a.studio.instruments()[0].track] {
        ramp(&mut a, t);
        let pan = add(&mut a, t.0, "pan");
        let _ = a.update(Message::Autos(t.0, crate::app::auto_strip::AutoMsg::Enable(pan, false)));
        let copy = a.duplicate_track(t).unwrap();
        let _ = a.update(Message::Scrolled);
        let tabs = a.auto_tabs(copy.0);
        assert_eq!(tabs.iter().map(|x| x.on).collect::<Vec<_>>(), [true, false]);
        is(&a, &tabs[0].id, 0.25, 0.25);
        // Drawn on, the first keeps its own.
        let _ = a.update(Message::Autos(copy.0, crate::app::auto_strip::AutoMsg::Tab(Some(tabs[0].id.clone()))));
        a.mx.tool = CanvasTool::Line;
        drag(&mut a, copy.0, (0.0, 1.0), (4.0, 1.0));
        is(&a, &a.auto_tabs(t.0)[0].id, 0.25, 0.25);
        let _ = a.update(Message::Undo);
        let _ = a.update(Message::Undo);
        assert!(a.auto_tabs(copy.0).is_empty() && a.auto_tabs(t.0).len() == 2);
    }
}

#[test]
fn a_fill_bar_for_bar_brings_the_bar() {
    let mut a = app();
    let d = a.studio.base_drums;
    let id = ramp(&mut a, d);
    let bar = a.studio.ticks_per_bar();
    a.studio.action("x", |s, k| s.add_drum_hits(k, d, &[(5, 0, 240, 100, 0)])).unwrap();
    a.autos_filled(d, 240, &[bar, 2 * bar]);
    is(&a, &id, 1.25, 0.25);
    is(&a, &id, 2.75, 0.75);
    is(&a, &id, 3.5, 0.5);
    let _ = a.update(Message::Undo);
    is(&a, &id, 1.25, 0.5);
    a.studio.action("x", |s, k| s.add_drum_hits(k, d, &[(5, 0, 240, 100, 0)])).unwrap();
    a.autos_filled(d, 240, &[960, 1920]);
    is(&a, &id, 0.3, 0.3);
}

#[test]
fn an_old_lane_is_carried_too() {
    let mut a = app();
    let t = note(&mut a);
    let bar = a.studio.samples_at(a.studio.ticks_per_bar());
    a.studio
        .action("lane", |s, k| {
            s.write_point_of(k, t, "cutoff", 0, 200.0, None)?;
            s.write_point_of(k, t, "cutoff", bar - 1, 8000.0, None)?;
            s.write_point_of(k, t, "cutoff", bar, 1000.0, None).map(drop)
        })
        .unwrap();
    let _ = a.update(Message::Scrolled);
    let at = |a: &Tangents, x: i64| {
        let tr = a.studio.engine.session().track(t).unwrap();
        tr.automation.iter().find(|l| !l.points.is_empty()).unwrap().value_at(x, 0.0)
    };
    pick(&mut a);
    let _ = a.update(Message::Duplicate);
    assert!((at(&a, bar + bar / 2) - at(&a, bar / 2)).abs() < 5.0);
    assert!((at(&a, 2 * bar + 100) - 1000.0).abs() < 1.0, "after it, as before");
    let _ = a.update(Message::Undo);
    assert!((at(&a, bar + bar / 2) - 1000.0).abs() < 1.0);
}
