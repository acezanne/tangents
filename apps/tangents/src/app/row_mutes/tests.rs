//! The mutes as bound controls (the lane's side of them is in `events::switch_tests`).

use super::*;
use crate::app::roll::tests_support::app;
use crate::ui::drums::DrumInput;

#[test]
fn a_names_right_click_opens_the_mutes_menu_and_switches_nothing() {
    let mut a = app();
    let t = a.studio.base_drums;
    let _ = a.update(Message::OnDrums(t.0, Box::new(Message::Drums(DrumInput::NameMenu { row: 1, window: iced::Point::new(40.0, 500.0) }))));
    assert_eq!(a.movement.menu.as_ref().expect("the move menu").targets, vec![Tangents::row_mute_target(t, 1)]);
    assert!(!a.studio.row_mutes_of(t)[1]);
    assert!(a.matrix_offers().iter().any(|o| o.target == Tangents::row_mute_target(t, 1) && o.param == "mute"), "and the matrix offers it");
}

#[test]
fn a_mute_is_no_undo_step_and_goes_back_after_a_take() {
    let mut a = app();
    let t = a.studio.base_drums;
    let steps = a.studio.engine.undo_history().len();
    let m = a.row_mute_press(t, 4);
    let _ = a.update(m);
    assert!(a.studio.row_mutes_of(t)[4] && a.studio.engine.undo_history().len() == steps);
    a.row_mutes_back(&[Tangents::row_mute_target(t, 4), Tangents::row_mute_target(t, 5)], &[0.0, 1.0]);
    assert_eq!((a.studio.row_mutes_of(t)[4], a.studio.row_mutes_of(t)[5]), (false, true));
}

/// What a row by its mute shows and plays follows the matrix while it drives it.
#[test]
fn a_driven_mute_is_the_one_shown() {
    let mut a = app();
    let t = a.studio.base_drums;
    let target = Tangents::row_mute_target(t, 0);
    a.matrix.preview = vec![(target, soundcraft_mix::live_cell(1.0))];
    a.apply_matrix();
    // (Shown playing, at the start.)
    a.shot_play = Some(0);
    a.move_tick();
    assert!(a.row_mutes_heard(t)[0] && !a.row_mutes_heard(t)[1], "muted as it is driven");
    assert!(!a.studio.row_mutes_of(t)[0], "its own setting as it was");
    a.set_row_mute(t, 0, true);
    a.set_row_mute(t, 1, true);
    assert_eq!(a.row_mutes_fixed(t)[..2], [false, true], "driven: not muted throughout");
}

/// Switched from the pads' row while auto-automate listens: a stepped lane; kept or let go, the
/// mute is back where it was (no undo step of its own puts it there).
#[test]
fn auto_automate_steps_a_mute_and_puts_it_back() {
    use crate::app::autoauto::{GRACE, RowAt};
    use crate::app::bind::step_tests::{kept_values, later, pick_and, send};
    use crate::app::hotspots::{RowKind, row_key};
    for keep in [true, false] {
        let mut a = app();
        a.auto.available = true;
        let ch = crate::model::mix::Channel::Drums;
        let t = a.studio.base_drums;
        let row = RowAt { key: row_key(&a.chan_key(ch), &RowKind::DrumLevels), hot: false, ch };
        for _ in 0..3 {
            let press = a.row_mute_press(t, 1);
            send(&mut a, Message::InRow(row.clone(), Box::new(press)));
            later(&mut a, 0.3);
        }
        assert!(a.studio.row_mutes_of(t)[1]);
        later(&mut a, GRACE.as_secs_f64() + 0.05);
        assert_eq!(a.auto.lane.as_ref().expect("the lane open").cap.steps[0], 1, "off and on: one step");
        pick_and(&mut a, keep);
        assert!(!a.studio.row_mutes_of(t)[1], "its own setting as before (kept {keep})");
        let rows = &a.projects.meta.matrix.rows;
        assert_eq!(
            rows.iter().map(|r| r.targets[0].target.clone()).collect::<Vec<_>>(),
            if keep { vec![Tangents::row_mute_target(t, 1)] } else { vec![] }
        );
        if keep {
            assert!(kept_values(&a).iter().all(|v| (v - v.round()).abs() < 1e-3), "whole steps: {:?}", kept_values(&a));
        }
    }
}
