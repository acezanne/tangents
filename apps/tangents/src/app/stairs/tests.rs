use super::*;
use crate::app::roll::tests_support::app;
use crate::app::tips::TipMsg;
use crate::model::notes::NoteKey;
use crate::model::shapes::{Pt, smooth};
use crate::state::Editor;

fn rendered(a: &Tangents) -> Vec<NoteKey> {
    let mut k: Vec<NoteKey> = a.studio.rendered().into_iter().map(|r| r.key).collect();
    k.sort();
    k
}

fn as_steps(a: &mut Tangents, steps: bool) {
    let _ = a.update(Message::Look(super::super::look_feel::LookMsg::ShapesAsCurves(!steps)));
}

#[test]
fn the_steps_toggle_plays_the_same_notes_and_undo_and_off_give_back_the_curve_exactly() {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let drawn = Shape::new(0, smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 4.0), Pt::new(2.5, 1.0), Pt::new(4.0, 6.0)]));
    a.edit_shapes("draw", vec![drawn.clone()]);
    a.view.canvas_tool = crate::state::CanvasTool::Select;
    a.view.shape_sel = vec![0];
    let before = rendered(&a);
    assert!(!before.is_empty());
    let _ = a.view();
    let _ = a.update(Message::Tip(TipMsg::Steps(true)));
    let s = &a.canvas.shapes[0];
    assert!(s.stairs.is_some() && s.anchors.iter().all(|x| !x.has_handles()), "in steps");
    assert_eq!(rendered(&a), before, "the same notes");
    let _ = a.view();
    // Undo: the curve exactly.
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0].anchors, drawn.anchors);
    assert!(a.canvas.shapes[0].stairs.is_none());
    // On again from the menu, then off: the curve exactly, one undo step each.
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::Steps(0, true)));
    assert!(a.canvas.shapes[0].stairs.is_some());
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::Steps(0, false)));
    assert_eq!(a.canvas.shapes[0], drawn);
    assert_eq!(rendered(&a), before);
    let _ = a.update(Message::Undo);
    assert!(a.canvas.shapes[0].stairs.is_some(), "undo of off: steps again");
}

#[test]
fn midi_extract_to_shapes_makes_curves_or_steps_as_set() {
    let run = |steps: bool| {
        let mut a = app();
        as_steps(&mut a, steps);
        let _ = a.update(Message::AddRollTrack);
        let t = a.studio.roll_tracks().last().unwrap().track;
        let clip = a.studio.roll_tracks().last().unwrap().clip;
        // A run of sixteenths.
        let n: Vec<(NoteKey, u8)> = [60u8, 62, 63, 65, 67, 68, 70, 72]
            .iter()
            .enumerate()
            .map(|(i, p)| (NoteKey { pitch: *p, start: i as i64 * 240, length: 240 }, 100))
            .collect();
        a.studio.action("notes", |s, k| s.add_hand_notes(k, clip, &n)).unwrap();
        a.sync();
        let shapes = a.canvas.shapes.len();
        a.extract_roll(t).unwrap();
        let new: Vec<Shape> = a.canvas.shapes[shapes..].to_vec();
        let inst = new[0].inst;
        let clip = a.studio.instruments()[inst].clip;
        let mut played: Vec<(i64, u8)> = a.studio.rendered_notes_of(clip).into_iter().map(|(k, _)| (k.start, k.pitch)).collect();
        played.sort_unstable();
        (new, played)
    };
    let (curve, heard) = run(false);
    let (stairs, heard_too) = run(true);
    assert_eq!(heard, heard_too, "the same notes");
    assert_eq!(heard.len(), 8);
    let count = |v: &[Shape]| v.iter().map(|s| s.anchors.len()).sum::<usize>();
    assert!(
        curve.iter().any(|s| s.anchors.iter().any(|x| x.has_handles())) && count(&curve) < count(&stairs),
        "{} → {}",
        count(&stairs),
        count(&curve)
    );
    assert!(stairs.iter().all(|s| s.anchors.iter().all(|x| !x.has_handles()) && s.stairs.is_some()), "steps, marked");
}
