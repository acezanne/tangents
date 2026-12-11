use super::*;
use crate::app::mixer::MixMsg;
use crate::app::{Projects, Tangents};
use crate::model::project::{ProjectFile, Store};
use crate::studio::Studio;
use crate::ui::chop::Which;
use crate::ui::xy::XyInput;

const BASS: Channel = Channel::Inst(0);

fn add_chop(a: &mut Tangents) -> usize {
    let _ = a.update(Message::Mix(MixMsg::Tab(BASS)));
    let _ = a.update(Message::Mix(MixMsg::AddFx(CHOP_INFO.id.into())));
    a.studio.effects(BASS).iter().find(|f| f.plugin == CHOP_INFO.id).unwrap().slot
}

/// An app on a project in `store` (its folder made), loading on the calling thread.
fn stored(store: &Store) -> Tangents {
    let s = Studio::new().unwrap();
    let rev = s.engine.revision;
    let mut a = Tangents::with(s, Projects::new(Some(store.clone()), ProjectFile::new("c".into(), 1), rev));
    a.dialogs = false;
    a.chop.sync = true;
    std::fs::create_dir_all(store.dir("c")).unwrap();
    a
}

#[test]
fn it_is_offered_and_starts_at_rest_with_the_bundled_samples() {
    let mut a = crate::app::roll::tests_support::app();
    assert!(crate::mixer::builtin_effects().iter().any(|p| p.id == CHOP_INFO.id), "in the fx picker");
    let slot = add_chop(&mut a);
    let v = |a: &Tangents, id: &str| a.studio.fx_param(BASS, slot, id).unwrap();
    assert_eq!((v(&a, "repeat"), v(&a, "pitch"), v(&a, "lowpass"), v(&a, "highpass")), (0.0, 0.0, 0.0, 0.0));
    assert_eq!((a.chop_name(BASS, slot, 0), a.chop_name(BASS, slot, 1)), ("siren".to_string(), "airhorn".to_string()));
    // The sample numbers are no lanes' business.
    let lanes = crate::app::lane::LaneParams::Builtin(&CHOP_INFO).all();
    assert!(lanes.iter().all(|p| !p.id.ends_with("_sample")) && lanes.iter().any(|p| p.id == "repeat"));
}

#[test]
fn the_pads_reach_the_effects_ranges_in_one_step_and_a_double_click_rests_them() {
    let mut a = crate::app::roll::tests_support::app();
    let slot = add_chop(&mut a);
    // Sticky: the spring switch off (kept with the project, no undo step).
    let steps = a.studio.engine.undo_history().len();
    let _ = a.update(Message::PadMap(crate::app::pad_map::PadMapMsg::Spring(BASS, slot)));
    assert!(!a.springs(BASS, slot) && a.pad_device(BASS, slot).is_some_and(|d| d.sticky));
    assert_eq!(a.studio.engine.undo_history().len(), steps);
    let v = |a: &Tangents, id: &str| a.studio.fx_param(BASS, slot, id).unwrap();
    let pad = |a: &mut Tangents, which, input| {
        let _ = a.update(Message::Mix(MixMsg::Chop(BASS, slot, which, input)));
    };
    pad(&mut a, Which::Repeat, XyInput::Begin(Some((0.0, 1.0))));
    pad(&mut a, Which::Repeat, XyInput::End);
    assert_eq!((v(&a, "repeat"), v(&a, "shape")), (-1.0, 1.0), "1/64, stretched 4×");
    pad(&mut a, Which::Pitch, XyInput::Begin(Some((0.0, 1.0))));
    pad(&mut a, Which::Pitch, XyInput::End);
    assert_eq!((v(&a, "shift"), v(&a, "pitch")), (-1.0, 12.0), "left: sixteen quarters back");
    pad(&mut a, Which::Pitch, XyInput::Begin(Some((0.75, 1.0))));
    pad(&mut a, Which::Pitch, XyInput::End);
    // The puck shows where the values are.
    assert_eq!(a.pad_at(BASS, slot, Which::Pitch.ids(), Which::Pitch.reset()), (0.75, 1.0));
    a.studio.undo().unwrap();
    assert_eq!((v(&a, "shift"), v(&a, "pitch")), (-1.0, 12.0), "one step for both");
    pad(&mut a, Which::Repeat, XyInput::Reset);
    assert_eq!((v(&a, "repeat"), v(&a, "shape")), (0.0, 0.0), "the centre: at rest");
}

#[test]
fn by_default_a_pad_springs_back_when_let_go_and_leaves_no_step() {
    let mut a = crate::app::roll::tests_support::app();
    let slot = add_chop(&mut a);
    assert!(a.springs(BASS, slot), "on by default");
    let v = |a: &Tangents, id: &str| a.studio.fx_param(BASS, slot, id).unwrap();
    let steps = a.studio.engine.undo_history().len();
    let pad = |a: &mut Tangents, input| {
        let _ = a.update(Message::Mix(MixMsg::Chop(BASS, slot, Which::Repeat, input)));
    };
    pad(&mut a, XyInput::Begin(Some((0.0, 0.0))));
    pad(&mut a, XyInput::Drag { dx: 0.1, dy: 0.0, fine: false });
    assert!(v(&a, "repeat") < -0.5 && v(&a, "shape") < -0.5, "held: it plays");
    pad(&mut a, XyInput::End);
    assert_eq!((v(&a, "repeat"), v(&a, "shape")), (0.0, 0.0), "let go: at rest");
    assert_eq!(a.pad_at(BASS, slot, Which::Repeat.ids(), Which::Repeat.reset()), (0.5, 0.5));
    assert_eq!(a.studio.engine.undo_history().len(), steps, "played, not an edit");
    assert!(!a.studio.engine.can_redo());
    // Left off the centre while sticky, then the spring on: the next let-go rests it, one step.
    let _ = a.update(Message::PadMap(crate::app::pad_map::PadMapMsg::Spring(BASS, slot)));
    pad(&mut a, XyInput::Begin(Some((1.0, 1.0))));
    pad(&mut a, XyInput::End);
    let _ = a.update(Message::PadMap(crate::app::pad_map::PadMapMsg::Spring(BASS, slot)));
    assert!(a.springs(BASS, slot) && a.pad_device(BASS, slot).is_none(), "nothing left to keep");
    let steps = a.studio.engine.undo_history().len();
    pad(&mut a, XyInput::Begin(Some((0.2, 0.2))));
    pad(&mut a, XyInput::End);
    assert_eq!((v(&a, "repeat"), v(&a, "shape")), (0.0, 0.0));
    assert_eq!(a.studio.engine.undo_history().len(), steps + 1);
}

#[test]
fn a_held_button_plays_its_slot_live_and_leaves_no_step() {
    let mut a = crate::app::roll::tests_support::app();
    let slot = add_chop(&mut a);
    let steps = a.studio.engine.undo_history().len();
    let _ = a.update(Message::Chop(ChopMsg::Hold(BASS, slot, 1, true)));
    assert!(a.chop_held(BASS, slot, 1) && !a.chop_held(BASS, slot, 0));
    let table = a.matrix.table.clone().expect("a live connection");
    assert!(!table.is_empty());
    let _ = a.update(Message::Chop(ChopMsg::Hold(BASS, slot, 1, false)));
    assert!(!a.chop_held(BASS, slot, 1));
    assert!(a.matrix.held.is_empty());
    assert_eq!(a.studio.engine.undo_history().len(), steps, "auditioning is no edit");
    assert_eq!(a.studio.fx_param(BASS, slot, "right"), Some(0.0));
}

#[test]
fn a_chosen_or_dropped_file_is_copied_into_the_project_and_kept_with_it() {
    let dir = crate::tempdir::TempDir::new("tangents-chop-app");
    let store = Store::new(dir.to_path_buf());
    let mut a = stored(&store);
    let slot = add_chop(&mut a);
    let src = crate::chop_samples::app_dir().unwrap().join("airhorn.wav");
    let _ = a.update(Message::Chop(ChopMsg::Picked(BASS, slot, 0, Some(src.clone()))));
    let n = a.chop_number(BASS, slot, 0);
    assert_eq!(n, crate::chop_samples::FIRST_USER);
    assert_eq!(a.chop_name(BASS, slot, 0), "airhorn");
    assert!(store.dir("c").join(crate::chop_samples::DIR).join("airhorn.wav").is_file(), "a copy in the project");
    assert!(soundcraft_dsp::plugins::chop::samples::is_published(n));
    // Dropped on the right slot (last pointed at).
    let _ = a.update(Message::Chop(ChopMsg::Point(Some((BASS, slot, 1)))));
    let _ = a.update(Message::Audio(crate::app::audio::AudioMsg::Dropped(src)));
    assert_eq!((a.chop_number(BASS, slot, 1), a.chop_name(BASS, slot, 1)), (n + 1, "airhorn 2".to_string()));
    // A trim, then saved and opened again: the numbers, names, files and trim come back.
    a.studio.action("trim", |s, k| s.set_fx_param(k, BASS, slot, "left_trim", -6.0)).unwrap();
    a.projects.save(&mut a.studio).unwrap();
    let (again, meta) = Projects::load(&store, "c").unwrap();
    assert_eq!(meta.chop.len(), 2);
    assert_eq!((again.fx_param(BASS, slot, "left_sample"), again.fx_param(BASS, slot, "left_trim")), (Some(n as f32), Some(-6.0)));
    // Back to the bundled sample.
    let _ = a.update(Message::Chop(ChopMsg::Default(BASS, slot, 0)));
    assert_eq!(a.chop_name(BASS, slot, 0), "siren");
}
