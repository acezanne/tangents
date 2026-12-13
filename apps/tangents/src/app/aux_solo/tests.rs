use super::HOLD_KEYS;
use crate::app::mixer::MixMsg;
use crate::app::roll::tests_support::app;
use crate::app::{Message, Tangents};
use crate::model::matrix::{Source, What};
use crate::ui::switch::SwitchInput;
use iced::keyboard::{self, Key, Location, Modifiers, key};

fn event(code: key::Code, down: bool, modifiers: Modifiers, repeat: bool) -> keyboard::Event {
    let k = Key::Character("`".into());
    let physical_key = key::Physical::Code(code);
    if down {
        keyboard::Event::KeyPressed { key: k.clone(), modified_key: k, physical_key, location: Location::Standard, modifiers, text: None, repeat }
    } else {
        keyboard::Event::KeyReleased { key: k.clone(), modified_key: k, physical_key, location: Location::Standard, modifiers }
    }
}

fn key(a: &mut Tangents, code: key::Code, down: bool) {
    let _ = a.update(Message::Key(event(code, down, Modifiers::empty(), false)));
}

/// The aux solo the engine has (the table's setting, where nothing else decides it).
fn engine_has(a: &Tangents) -> bool {
    a.matrix.table.as_ref().is_some_and(|t| t.aux_solo)
}

#[test]
fn the_hold_key_holds_it_on_only_while_held_and_by_its_place_on_any_layout() {
    let mut a = app();
    for code in HOLD_KEYS {
        key(&mut a, code, true);
        assert!(a.aux_solo_rest() && engine_has(&a), "{code:?} held: on");
        assert!(a.studio.engine.modulation.as_ref().is_some_and(|t| t.aux_solo), "a bounce would have it too");
        // The key's repeat changes nothing; another key let go neither.
        let _ = a.update(Message::Key(event(code, true, Modifiers::empty(), true)));
        key(&mut a, key::Code::KeyQ, false);
        assert!(a.aux_solo_rest());
        key(&mut a, code, false);
        assert!(!a.aux_solo_rest() && !engine_has(&a), "{code:?} let go: off");
    }
    assert!(!a.aux_solo_set(), "holding is no setting");
}

#[test]
fn the_hold_key_does_nothing_with_a_modifier_and_lets_go_when_the_window_loses_focus() {
    let mut a = app();
    for m in [Modifiers::SHIFT, Modifiers::COMMAND, Modifiers::CTRL, Modifiers::ALT] {
        let _ = a.update(Message::Key(event(key::Code::Backquote, true, m, false)));
        assert!(!a.aux_solo_rest(), "{m:?}");
    }
    key(&mut a, key::Code::Backquote, true);
    assert!(a.aux_solo_rest());
    let _ = a.update(Message::KeysRelease);
    assert!(!a.aux_solo_rest() && !engine_has(&a), "focus gone: let go");
    // Its release comes later and changes nothing.
    key(&mut a, key::Code::Backquote, false);
    assert!(!a.aux_solo_rest());
}

#[test]
fn the_switch_sets_it_as_an_undo_step_and_the_hold_key_leaves_it_as_set() {
    let mut a = app();
    let _ = a.update(Message::Mix(MixMsg::AuxSolo(SwitchInput::Press)));
    let _ = a.update(Message::Mix(MixMsg::AuxSolo(SwitchInput::Release)));
    assert!(a.aux_solo_set() && engine_has(&a) && a.aux_solo_sounds());
    key(&mut a, key::Code::Backquote, true);
    key(&mut a, key::Code::Backquote, false);
    assert!(a.aux_solo_set() && engine_has(&a), "as it was before the key");
    let _ = a.update(Message::Undo);
    assert!(!a.aux_solo_set() && !engine_has(&a), "undone");
    let _ = a.update(Message::Redo);
    assert!(a.aux_solo_set() && engine_has(&a), "redone");
}

#[test]
fn a_matrix_row_drives_it_and_the_hold_key_is_the_hand_on_it() {
    let mut a = app();
    // Switched on and off: main has its track now, and the matrix offers its aux solo.
    let _ = a.update(Message::Mix(MixMsg::AuxSolo(SwitchInput::Press)));
    let _ = a.update(Message::Mix(MixMsg::AuxSolo(SwitchInput::Press)));
    let target = a.aux_solo_target().expect("main's track");
    assert_eq!(target.what, What::AuxSolo);
    assert!(a.matrix_offers().iter().any(|o| o.target == target), "the matrix offers it");
    let mut id = 0;
    a.edit_matrix("curve", |m| id = m.add_curve());
    a.edit_matrix("connect", |m| {
        m.add_row(Source::Curve { id }, vec![target.clone()]);
    });
    let table = a.matrix.table.clone().unwrap();
    let main = soundcraft_engine::model::TrackId(target.track);
    assert!(table.targets().iter().any(|t| t.track == main && t.param == soundcraft_mix::ModParam::AuxSolo), "the row reaches the mixer");
    assert!(a.aux_solo_driven());
    // Held: the hand takes it from the row (on) until let go.
    key(&mut a, key::Code::Backquote, true);
    let hand = |a: &Tangents| a.matrix.hand.iter().find(|(t, _)| *t == target).map(|(_, c)| soundcraft_mix::live_value(c));
    assert_eq!(hand(&a), Some(1.0));
    key(&mut a, key::Code::Backquote, false);
    assert_eq!(hand(&a), None, "let go: the row again");
    assert_eq!(a.target_text(&target, 1.0), "on");
}

#[test]
fn it_is_saved_with_the_project_and_an_older_project_has_it_off() {
    use crate::app::projects::Projects;
    use crate::model::project::Store;
    let dir = crate::tempdir::TempDir::new("tangents-aux-solo");
    let store = Store::new(dir.to_path_buf());
    let (studio, projects, _) = Projects::boot(Some(store.clone()));
    let mut a = Tangents::with(studio, projects);
    assert!(!a.aux_solo_set(), "a new project: off");
    let _ = a.update(Message::Mix(MixMsg::AuxSolo(SwitchInput::Press)));
    assert!(a.projects.save(&mut a.studio).is_ok());
    let (studio, projects, _) = Projects::boot(Some(store));
    let mut b = Tangents::with(studio, projects);
    b.apply_matrix();
    assert!(b.aux_solo_set() && engine_has(&b));
    let old: crate::model::settings::TrackSettings = serde_json::from_str("{}").unwrap();
    assert!(!old.aux_solo, "absent: off");
    let text = serde_json::to_string(&crate::model::settings::TrackSettings { aux_solo: true, ..Default::default() }).unwrap();
    assert_eq!(text, r#"{"aux_solo":true}"#);
}
