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
    assert_eq!((v(&a, "repeat"), v(&a, "shape")), (-1.0, 1.0), "1/64, the gate full");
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

/// What the table sets send `n` of the bass to (dB), NaN when nothing drives it.
fn send_heard(a: &Tangents, n: u8) -> f32 {
    let t = Target { track: a.studio.channel_track(BASS).unwrap().0, what: What::Send { n } };
    let Some(table) = a.matrix.table.as_ref() else { return f32::NAN };
    let m = a.resolve_target(&t).unwrap();
    let Some(i) = table.targets().iter().position(|x| x.track == m.track && x.param == m.param) else { return f32::NAN };
    let mut v = Vec::new();
    table.look(0.0, &mut v);
    v[i]
}

/// Pad travel up for `t` of the shape axis's travel down past its dead zone.
fn down(t: f32) -> f32 {
    use soundcraft_dsp::plugins::chop::DEAD;
    0.5 - 0.5 * (DEAD + (1.0 - DEAD) * t)
}

#[test]
fn the_right_pads_last_fifth_cranks_the_sends_live_and_gives_them_back() {
    let dir = crate::tempdir::TempDir::new("tangents-chop-crank");
    let store = Store::new(dir.to_path_buf());
    let mut a = stored(&store);
    let slot = add_chop(&mut a);
    // Its sends made with it (at off), in the same step; then set.
    let track = a.studio.channel_track(BASS).unwrap().0;
    assert!(a.has_send(track, 0) && a.has_send(track, 1));
    a.studio
        .action("sends", |s, k| {
            s.set_send(k, BASS, 0, -24.0)?;
            s.set_send(k, BASS, 1, -12.0)
        })
        .unwrap();
    let steps = a.studio.engine.undo_history().len();
    let pad = |a: &mut Tangents, input| {
        let _ = a.update(Message::Mix(MixMsg::Chop(BASS, slot, Which::Repeat, input)));
    };
    // Down to just above the last fifth: the phaser only, the sends their own.
    pad(&mut a, XyInput::Begin(Some((0.5, down(0.78)))));
    assert!(send_heard(&a, 0).is_nan() && send_heard(&a, 1).is_nan(), "nothing drives the sends");
    // Half way through the last fifth: half way from where they were to full.
    pad(&mut a, XyInput::Drag { dx: 0.0, dy: down(0.78) - down(0.9), fine: false });
    assert!((send_heard(&a, 0) + 12.0).abs() < 0.2, "-24 db half way to 0: {}", send_heard(&a, 0));
    assert!((send_heard(&a, 1) + 6.0).abs() < 0.2, "{}", send_heard(&a, 1));
    // At the bottom: full.
    pad(&mut a, XyInput::Drag { dx: 0.0, dy: 1.0, fine: false });
    assert!(send_heard(&a, 0).abs() < 0.01 && send_heard(&a, 1).abs() < 0.01, "{} {}", send_heard(&a, 0), send_heard(&a, 1));
    // Saved while cranked: the set levels are what is kept.
    a.projects.save(&mut a.studio).unwrap();
    let (again, _) = Projects::load(&store, "c").unwrap();
    assert_eq!((again.send(BASS, 0), again.send(BASS, 1)), (-24.0, -12.0));
    // Let go: the pad springs back, the sends are theirs again; nothing to undo.
    pad(&mut a, XyInput::End);
    assert!(send_heard(&a, 0).is_nan() && send_heard(&a, 1).is_nan());
    assert_eq!((a.studio.send(BASS, 0), a.studio.send(BASS, 1)), (-24.0, -12.0));
    assert_eq!(a.studio.engine.undo_history().len(), steps, "played, not an edit");
    assert!(a.crank_rows().is_empty() && a.ctl.cells.keys().all(|id| *id < CRANK_BASE));
}

#[test]
fn the_sends_follow_the_right_pad_wherever_it_is_left() {
    let mut a = crate::app::roll::tests_support::app();
    let slot = add_chop(&mut a);
    // As the right pad on the screen would leave it (the spring off): the shape at the bottom,
    // as a lane, a curve or the pad itself might; each tick follows where the puck is.
    let _ = a.update(Message::PadMap(crate::app::pad_map::PadMapMsg::Spring(BASS, slot)));
    let _ = a.update(Message::Mix(MixMsg::Chop(BASS, slot, Which::Repeat, XyInput::Begin(Some((0.5, 0.0))))));
    let _ = a.update(Message::Mix(MixMsg::Chop(BASS, slot, Which::Repeat, XyInput::End)));
    a.crank_tick();
    assert!(send_heard(&a, 0).abs() < 0.01, "left at the bottom: cranked, {}", send_heard(&a, 0));
    // Undone (the drag's step): back at rest, at the next tick the sends are their own.
    a.studio.undo().unwrap();
    a.crank_tick();
    assert!(send_heard(&a, 0).is_nan());
}

#[test]
fn new_slots_are_trimmed_to_minus_14_db_and_old_projects_keep_theirs() {
    let dir = crate::tempdir::TempDir::new("tangents-chop-trim");
    let store = Store::new(dir.to_path_buf());
    let mut a = stored(&store);
    let slot = add_chop(&mut a);
    assert_eq!((a.studio.fx_param(BASS, slot, "left_trim"), a.studio.fx_param(BASS, slot, "right_trim")), (Some(-14.0), Some(-14.0)));
    // An old project: its trims stored at the old default (0 dB, set or not: the same in the
    // file), its shape at an old decay; it loads as it was.
    a.studio
        .action("old", |s, k| {
            s.set_fx_param(k, BASS, slot, "left_trim", 0.0)?;
            s.set_fx_param(k, BASS, slot, "right_trim", 0.0)?;
            s.set_fx_param(k, BASS, slot, "shape", -0.5)
        })
        .unwrap();
    a.projects.save(&mut a.studio).unwrap();
    let (again, _) = Projects::load(&store, "c").unwrap();
    assert_eq!((again.fx_param(BASS, slot, "left_trim"), again.fx_param(BASS, slot, "right_trim")), (Some(0.0), Some(0.0)));
    assert_eq!(again.fx_param(BASS, slot, "shape"), Some(-0.5), "the axis's id kept: now the phaser");
}

/// Its pads as the inspector sends them: bound controls on the effect's two parameters each
/// (see `bind`), their edit the pad's own message.
fn bound_pad(a: &Tangents, slot: usize, which: Which, input: XyInput) -> Message {
    use crate::app::bind::{BoundEvent, BoundInput};
    let axes = a.fx_axes(BASS, slot, &which.ids());
    let apply = Some(Box::new(Message::Mix(MixMsg::Chop(BASS, slot, which, input))));
    Message::Bound(Box::new(BoundEvent { axes, input: BoundInput::Xy(input), host: None, apply }))
}

#[test]
fn its_pads_have_the_move_menu_the_matrix_and_auto_automate_as_every_pad() {
    use crate::app::autoauto::{GRACE, RowAt};
    use crate::app::hotspots::{RowKind, row_key};
    use crate::model::matrix::{Slot, Target, What};
    let mut a = crate::app::roll::tests_support::auto_app();
    let slot = add_chop(&mut a);
    let track = a.studio.channel_track(BASS).unwrap().0;
    let param = |id: &str| Target { track, what: What::Param { slot: Slot::Insert { slot: slot as u8, plugin: CHOP_INFO.id.into() }, param: id.into() } };
    // Its parameters, the matrix's own targets: pick mode and the rows reach them.
    let press = bound_pad(&a, slot, Which::Repeat, XyInput::Begin(None));
    assert_eq!(a.control_targets(&press), Some(vec![param("repeat"), param("shape")]));
    let offers = a.matrix_offers();
    assert!([param("repeat"), param("shape")].iter().all(|t| offers.iter().any(|o| o.target == *t)), "the matrix offers them");
    // A right click opens its move menu (record a movement, draw a shape) on both.
    let spot = crate::ui::knob::Spot { at: iced::Point::new(10.0, 10.0), bounds: iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(80.0, 80.0)) };
    let _ = a.update(bound_pad(&a, slot, Which::Pitch, XyInput::Context(spot)));
    let menu = a.movement.menu.as_ref().expect("the move menu");
    assert_eq!(menu.targets, vec![param("shift"), param("pitch")]);
    let _ = a.update(Message::Move(crate::app::movement::MoveMsg::CloseMenu));
    // Moved in its row: auto-automate's lane opens under it, both axes.
    let row = RowAt { key: row_key(&a.chan_key(BASS), &RowKind::Fx(slot, CHOP_INFO.id.into())), hot: false, ch: BASS };
    let in_row = |a: &Tangents, input| Message::InRow(row.clone(), Box::new(bound_pad(a, slot, Which::Repeat, input)));
    let _ = a.update(in_row(&a, XyInput::Begin(None)));
    let _ = a.update(in_row(&a, XyInput::Drag { dx: 0.3, dy: -0.2, fine: false }));
    let _ = a.update(in_row(&a, XyInput::End));
    let lane = a.auto.lane.as_ref().expect("its lane opened");
    assert_eq!((lane.cap.axes, lane.row.clone()), (2, row.clone()));
    assert_eq!(lane.targets, vec![param("repeat"), param("shape")]);
    a.auto.skew += GRACE + std::time::Duration::from_millis(50);
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    assert!(!a.auto.lane.as_ref().unwrap().capturing());
}
