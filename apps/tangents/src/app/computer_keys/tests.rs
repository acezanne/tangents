use super::*;
use crate::app::Message;
use crate::app::roll::tests_support::app;
use crate::app::roll_tracks::{LANE_H, RollMsg};
use crate::ui::piano_roll::RollInput;
use iced::Size;
use iced::keyboard::{Key, Location, Modifiers};
use std::time::{Duration, Instant};

fn key(code: Code, latin: &str, down: bool, modifiers: Modifiers) -> keyboard::Event {
    let k = Key::Character(latin.into());
    if down {
        keyboard::Event::KeyPressed {
            key: k.clone(),
            modified_key: k,
            physical_key: Physical::Code(code),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    } else {
        keyboard::Event::KeyReleased { key: k.clone(), modified_key: k, physical_key: Physical::Code(code), location: Location::Standard, modifiers }
    }
}

fn press(a: &mut Tangents, code: Code, latin: &str) {
    let _ = a.update(Message::Key(key(code, latin, true, Modifiers::empty())));
}

fn release(a: &mut Tangents, code: Code, latin: &str) {
    let _ = a.update(Message::Key(key(code, latin, false, Modifiers::empty())));
}

/// An app with a piano roll instrument edited, its lane laid out, the computer keyboard on.
fn playing() -> (Tangents, TrackId) {
    let mut a = app();
    let _ = a.update(Message::AddRollTrack);
    let t = a.studio.roll_tracks()[0].track;
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Lane(RollInput::Resized(Size::new(800.0, LANE_H)))));
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Keys));
    assert!(a.rolls_ui.keys.on);
    (a, t)
}

#[test]
fn the_layout_is_abletons_by_the_keys_places() {
    let whites = [Code::KeyA, Code::KeyS, Code::KeyD, Code::KeyF, Code::KeyG, Code::KeyH, Code::KeyJ, Code::KeyK, Code::KeyL];
    assert_eq!(whites.map(|c| semitone(c).unwrap()), [0, 2, 4, 5, 7, 9, 11, 12, 14]);
    let blacks = [Code::KeyW, Code::KeyE, Code::KeyT, Code::KeyY, Code::KeyU, Code::KeyO, Code::KeyP];
    assert_eq!(blacks.map(|c| semitone(c).unwrap()), [1, 3, 6, 8, 10, 13, 15]);
    assert_eq!(act(Code::KeyZ), Some(KeyAct::Octave(-1)));
    assert_eq!(act(Code::KeyV), Some(KeyAct::Velocity(true)));
    assert_eq!(act(Code::Digit1), None, "the digits keep their shortcuts");
    assert_eq!((octave_above(33), octave_above(36), octave_above(37)), (2, 2, 3));
}

#[test]
fn keys_play_without_their_shortcuts_and_every_way_out_ends_the_notes() {
    let (mut a, t) = playing();
    assert_eq!(a.keys_hint(), "octave 2 · velocity 100", "the lane's lowest c (the key of c)");
    let tool = a.view.tool;
    press(&mut a, Code::KeyA, "a");
    press(&mut a, Code::KeyD, "d");
    assert_eq!(a.rolls_ui.keys.held(), 2);
    assert_eq!(a.view.popup, None, "a does not open the add menu");
    assert_eq!(a.view.tool, tool, "d does not pick the draw tool");
    release(&mut a, Code::KeyA, "a");
    assert_eq!(a.rolls_ui.keys.held(), 1);
    // The digits keep muting drum rows; cmd keys stay shortcuts.
    let _ = a.update(Message::Key(key(Code::Digit1, "1", true, Modifiers::empty())));
    assert!(a.studio.row_mutes_of(a.studio.base_drums)[0], "key 1 mutes the kick");
    let _ = a.update(Message::Key(key(Code::KeyA, "a", true, Modifiers::COMMAND)));
    assert_eq!(a.rolls_ui.keys.held(), 1, "cmd a is select all, not a note");
    // Focus lost: the note ends.
    let _ = a.update(Message::KeysRelease);
    assert_eq!(a.rolls_ui.keys.held(), 0);
    // Another instrument edited: the note ends.
    press(&mut a, Code::KeyA, "a");
    a.studio.set_active(0);
    let _ = a.update(Message::Tick(Instant::now()));
    assert_eq!(a.rolls_ui.keys.held(), 0);
    // The toggle off: the notes end, and the keys are shortcuts again.
    press(&mut a, Code::KeyA, "a");
    assert_eq!(a.rolls_ui.keys.held(), 1, "the canvas instrument plays");
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Keys));
    assert!(!a.rolls_ui.keys.on);
    assert_eq!(a.rolls_ui.keys.held(), 0);
    press(&mut a, Code::KeyA, "a");
    assert_eq!(a.view.popup, Some(crate::state::Popup::Add), "a opens the add menu again");
}

#[test]
fn z_and_x_move_the_lane_by_an_octave_c_and_v_the_velocity() {
    let (mut a, t) = playing();
    let undo = a.studio.engine.undo_history().len();
    press(&mut a, Code::KeyX, "x");
    assert_eq!(a.keys_hint(), "octave 3 · velocity 100");
    press(&mut a, Code::KeyZ, "z");
    press(&mut a, Code::KeyZ, "z");
    assert_eq!(a.keys_octave(), 1);
    let (_, row_h) = a.roll_view_of(t);
    assert!((row_h - LANE_H / f32::from(crate::app::roll_tracks::DEFAULT_ROWS)).abs() < 0.01, "the zoom stays");
    for _ in 0..3 {
        press(&mut a, Code::KeyV, "v");
    }
    assert_eq!(a.rolls_ui.keys.velocity, 127);
    for _ in 0..8 {
        press(&mut a, Code::KeyC, "c");
    }
    assert_eq!(a.rolls_ui.keys.velocity, 1);
    assert_eq!(a.studio.engine.undo_history().len(), undo, "no undo steps");
}

#[test]
fn live_input_reaches_the_instrument_being_edited_through_its_chosen_input() {
    let (mut a, t) = playing();
    let targets = a.studio.live_targets();
    assert_eq!(targets.devices(), Some(Some(t)), "the piano roll instrument edited");
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Input(Some(String::new()))));
    assert_eq!(targets.devices(), Some(None), "none");
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Input(Some("keys".into()))));
    assert_eq!(targets.devices(), Some(Some(t)));
    let canvas = a.studio.instruments()[0].track;
    a.studio.set_active(0);
    let _ = a.update(Message::Tick(Instant::now()));
    assert_eq!(targets.devices(), Some(Some(canvas)), "the canvas instrument in front");
    // A device plugged in is listed; one switched off is not.
    a.audition.stand_in_devices(&["keys", "pads"]);
    assert_eq!(a.audition.devices(), ["keys", "pads"]);
    a.audition.set_enabled("pads", false);
    assert_eq!(a.audition.devices(), ["keys"]);
    assert!(!a.audition.rescan(Instant::now(), Duration::from_secs(3600)), "not before its time");
}
