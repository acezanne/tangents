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

/// The pitches of a row's keys in a key, as many as asked.
fn row(row: usize, n: usize, root: u8, mode: &str) -> Vec<u8> {
    ROWS[row]
        .iter()
        .take(n)
        .map(|c| match act(*c) {
            Some(KeyAct::Note { octave, step }) => pitch(root, mode, octave, step).unwrap(),
            other => panic!("{c:?}: {other:?}"),
        })
        .collect()
}

#[test]
fn the_rows_run_up_the_scale_by_the_keys_places() {
    assert_eq!(row(1, 11, 0, "major"), [48, 50, 52, 53, 55, 57, 59, 60, 62, 64, 65]);
    assert_eq!(row(2, 12, 0, "major"), [60, 62, 64, 65, 67, 69, 71, 72, 74, 76, 77, 79]);
    assert_eq!(row(0, 10, 0, "major"), [36, 38, 40, 41, 43, 45, 47, 48, 50, 52]);
    assert_eq!(row(1, 8, 9, "minor"), [45, 47, 48, 50, 52, 53, 55, 57], "a minor from a2");
    assert_eq!(row(1, 7, 0, "major pentatonic"), [48, 50, 52, 55, 57, 60, 62], "five notes run on up the row");
    assert_eq!(row(1, 3, 0, "no such scale"), [48, 49, 50]);
    // The root nearest c3, f# the one above.
    assert_eq!((0..12).map(home).collect::<Vec<_>>(), [48, 49, 50, 51, 52, 53, 54, 43, 44, 45, 46, 47]);
    assert_eq!((pitch(0, "major", -5, 0), pitch(0, "major", 7, 0)), (None, None), "past the midi notes: silent");
    assert_eq!((act(Code::Digit1), act(Code::Space), act(Code::Escape)), (None, None, None), "these keep their shortcuts");
}

#[test]
fn the_arrows_step_the_octave_and_the_velocity_within_bounds() {
    let mut f = Feel::default();
    assert_eq!(f.words(0), "a plays c3 · velocity 100");
    f.step(act(Code::ArrowUp).unwrap());
    f.step(act(Code::ArrowLeft).unwrap());
    assert_eq!((f.octave, f.velocity, f.words(9).as_str()), (1, 92, "a plays a3 · velocity 92"));
    for _ in 0..40 {
        f.step(KeyAct::Octave(1));
        f.step(KeyAct::Velocity(true));
    }
    assert_eq!((f.octave, f.velocity), (5, 127));
    for _ in 0..40 {
        f.step(KeyAct::Octave(-1));
        f.step(KeyAct::Velocity(false));
    }
    assert_eq!((f.octave, f.velocity), (-2, 1));
}

/// An event of the lock's own key.
fn caps(a: &mut Tangents) {
    let k = Key::Named(Named::CapsLock);
    let _ = a.update(Message::Key(keyboard::Event::KeyPressed {
        key: k.clone(),
        modified_key: k,
        physical_key: Physical::Code(Code::CapsLock),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    }));
}

#[test]
fn note_input_is_what_the_system_says_of_the_lock_not_a_count_of_presses() {
    let mut a = app();
    let lock = std::rc::Rc::new(std::cell::Cell::new(true));
    let read = std::rc::Rc::clone(&lock);
    a.rolls_ui.keys.lock = Some(Box::new(move || Some(read.get())));
    // On already at launch.
    a.lock_follow(None);
    assert!(a.rolls_ui.keys.on);
    // Two events of one press change nothing by themselves.
    caps(&mut a);
    caps(&mut a);
    assert!(a.rolls_ui.keys.on);
    press(&mut a, Code::KeyA, "a");
    assert_eq!(a.rolls_ui.keys.held().len(), 1);
    // Off, a key held: its note ends, its late release does nothing.
    lock.set(false);
    caps(&mut a);
    assert!(!a.rolls_ui.keys.on && a.rolls_ui.keys.held().is_empty());
    release(&mut a, Code::KeyA, "a");
    // Pressed while another app was in front: read again on focus.
    let _ = a.update(Message::Focus(false));
    lock.set(true);
    let _ = a.update(Message::Focus(true));
    assert!(a.rolls_ui.keys.on);
    // The icon cannot switch the lock: it says what does.
    a.press_note_input();
    assert!(a.rolls_ui.keys.on && a.status.as_ref().is_some_and(|s| s.0.contains("caps lock")));
    // Where the system does not say, each press turns it over.
    a.rolls_ui.keys.lock = None;
    caps(&mut a);
    assert!(!a.rolls_ui.keys.on);
    caps(&mut a);
    assert!(a.rolls_ui.keys.on);
}

#[test]
fn a_held_note_ends_with_its_own_key_whatever_the_scale_or_octave_is_then() {
    let (mut a, _) = playing();
    a.studio.action("key", |s, k| s.set_key(k, 0, "major")).unwrap();
    press(&mut a, Code::KeyS, "s");
    a.studio.action("key", |s, k| s.set_key(k, 1, "minor")).unwrap();
    press(&mut a, Code::ArrowUp, "");
    press(&mut a, Code::KeyD, "d");
    assert_eq!(a.rolls_ui.keys.held(), [50, 64]);
    release(&mut a, Code::KeyS, "s");
    release(&mut a, Code::KeyD, "d");
    assert!(a.rolls_ui.keys.held().is_empty());
    assert!(a.audition.held().pitches(|_, _| true).is_empty(), "nothing sounds on");
    // Two keys on one note: it sounds until both are let go.
    press(&mut a, Code::KeyK, "k");
    press(&mut a, Code::KeyQ, "q");
    release(&mut a, Code::KeyK, "k");
    assert_eq!(a.audition.held().pitches(|_, _| true).len(), 1);
    release(&mut a, Code::KeyQ, "q");
    assert!(a.audition.held().pitches(|_, _| true).is_empty());
}

#[test]
fn a_text_field_keeps_its_typing_and_names_stay_lowercase() {
    let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    l.settle(&[]);
    caps(&mut l.app);
    assert!(l.app.rolls_ui.keys.on);
    let mut focus = iced::advanced::widget::operation::focusable::focus::<()>(iced::advanced::widget::Id::new(crate::ui::toolbar::TEMPO_ID));
    l.operate(&mut focus);
    for _ in 0..3 {
        l.step("key=backspace").unwrap();
    }
    l.step("type=97").unwrap();
    l.step("type=a").unwrap();
    assert!(l.app.rolls_ui.keys.held().is_empty(), "typing plays nothing");
    let _ = l.app.update(Message::NameInput("NIGHT Bus".into()));
    assert_eq!(l.app.name_text, "night bus");
    caps(&mut l.app);
    let _ = l.app.update(Message::NameInput("NIGHT Bus".into()));
    assert_eq!(l.app.name_text, "NIGHT Bus", "off: as typed");
}

#[test]
fn keys_play_without_their_shortcuts_and_every_way_out_ends_the_notes() {
    let (mut a, t) = playing();
    assert_eq!(a.keys_hint(), "a plays c3 · velocity 100");
    let tool = a.view.tool;
    press(&mut a, Code::KeyA, "a");
    press(&mut a, Code::KeyD, "d");
    assert_eq!(a.rolls_ui.keys.held().len(), 2);
    assert_eq!(a.view.popup, None, "a does not open the add menu");
    assert_eq!(a.view.tool, tool, "d does not pick the draw tool");
    release(&mut a, Code::KeyA, "a");
    assert_eq!(a.rolls_ui.keys.held().len(), 1);
    // The arrows are the keyboard's: nothing is nudged, no undo step.
    let undo = a.studio.engine.undo_history().len();
    press(&mut a, Code::ArrowRight, "");
    assert_eq!((a.rolls_ui.keys.feel.velocity, a.studio.engine.undo_history().len()), (108, undo));
    // The digits keep muting drum rows; cmd keys stay shortcuts.
    let _ = a.update(Message::Key(key(Code::Digit1, "1", true, Modifiers::empty())));
    assert!(a.studio.row_mutes_of(a.studio.base_drums)[0], "key 1 mutes the kick");
    let _ = a.update(Message::Key(key(Code::KeyA, "a", true, Modifiers::COMMAND)));
    assert_eq!(a.rolls_ui.keys.held().len(), 1, "cmd a is select all, not a note");
    // Focus lost: the note ends.
    let _ = a.update(Message::KeysRelease);
    assert_eq!(a.rolls_ui.keys.held().len(), 0);
    // Another instrument edited: the note ends.
    press(&mut a, Code::KeyA, "a");
    a.studio.set_active(0);
    let _ = a.update(Message::Tick(Instant::now()));
    assert_eq!(a.rolls_ui.keys.held().len(), 0);
    // The toggle off: the notes end, and the keys are shortcuts again.
    press(&mut a, Code::KeyA, "a");
    assert_eq!(a.rolls_ui.keys.held().len(), 1, "the canvas instrument plays");
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Keys));
    assert!(!a.rolls_ui.keys.on);
    assert_eq!(a.rolls_ui.keys.held().len(), 0);
    press(&mut a, Code::KeyA, "a");
    assert_eq!(a.view.popup, Some(crate::state::Popup::Add), "a opens the add menu again");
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
