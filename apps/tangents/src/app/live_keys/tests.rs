use super::*;
use crate::app::Tangents;
use crate::app::roll::tests_support::app;
use crate::app::roll_tracks::RollMsg;
use iced::keyboard::{Key, Location, Modifiers};
use std::time::Instant;

/// An app with a piano roll instrument edited, in its window, note input on.
fn playing() -> (Tangents, window::Id) {
    let mut a = app();
    let id = window::Id::unique();
    a.mx.main = Some(id);
    let _ = a.update(Message::AddRollTrack);
    let t = a.studio.roll_tracks()[0].track;
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Keys));
    assert!(a.rolls_ui.keys.on);
    (a, id)
}

fn key(code: Code, down: bool, modifiers: Modifiers, repeat: bool) -> iced::Event {
    let key = Key::Character("x".into());
    let (modified_key, physical_key, location) = (key.clone(), Physical::Code(code), Location::Standard);
    iced::Event::Keyboard(if down {
        keyboard::Event::KeyPressed { key, modified_key, physical_key, location, modifiers, text: None, repeat }
    } else {
        keyboard::Event::KeyReleased { key, modified_key, physical_key, location, modifiers }
    })
}

/// The event on its way to the app: the message the app has not had yet.
fn sent(a: &Tangents, id: window::Id, code: Code, down: bool) -> Message {
    a.live.event(key(code, down, Modifiers::empty(), false), Status::Ignored, id).expect("a message")
}

fn sounding(a: &Tangents) -> Vec<u8> {
    let port = a.live.port();
    a.audition.held().pitches(|p, _| p == port)
}

#[test]
fn a_note_key_sounds_before_the_app_has_its_message_and_is_struck_once() {
    let (mut a, id) = playing();
    let strikes = |a: &Tangents| a.audition.held().struck(Instant::now(), std::time::Duration::from_secs(60), |_, _| true).len();
    let press = sent(&a, id, Code::KeyA, true);
    assert_eq!((sounding(&a), a.rolls_ui.keys.held().len()), (vec![48], 0), "sounding, no update yet");
    let _ = a.update(press);
    assert_eq!((sounding(&a), a.rolls_ui.keys.held(), strikes(&a)), (vec![48], vec![48], 1));
    // Two on their way at once; let go and struck again before the app hears of either.
    let up = sent(&a, id, Code::KeyA, false);
    assert!(sounding(&a).is_empty());
    let again = sent(&a, id, Code::KeyA, true);
    for m in [up, again] {
        let _ = a.update(m);
        assert_eq!(sounding(&a), [48], "the late release does not end the new note");
    }
    assert_eq!((a.rolls_ui.keys.held(), strikes(&a)), (vec![48], 2));
    let up = sent(&a, id, Code::KeyA, false);
    let _ = a.update(up);
    assert!(sounding(&a).is_empty() && a.rolls_ui.keys.held().is_empty());
}

#[test]
fn a_key_after_an_arrow_waits_for_what_the_arrow_changed() {
    let (mut a, id) = playing();
    let arrow = sent(&a, id, Code::ArrowUp, true);
    let press = sent(&a, id, Code::KeyA, true);
    assert!(sounding(&a).is_empty(), "the octave is not known yet");
    let _ = a.update(arrow);
    let _ = a.update(press);
    assert_eq!(sounding(&a), [60]);
    let up = sent(&a, id, Code::KeyA, false);
    assert!(sounding(&a).is_empty(), "the short way is open again");
    let _ = a.update(up);
}

#[test]
fn two_keys_on_one_note_and_the_systems_repeats() {
    let (mut a, id) = playing();
    for c in [Code::KeyK, Code::KeyQ] {
        let m = sent(&a, id, c, true);
        let _ = a.update(m);
    }
    assert!(a.live.event(key(Code::KeyK, true, Modifiers::empty(), true), Status::Ignored, id).is_none(), "a held key's repeat asks for nothing");
    let up = sent(&a, id, Code::KeyK, false);
    assert_eq!(sounding(&a), [60], "the other key holds it");
    let _ = a.update(up);
    let up = sent(&a, id, Code::KeyQ, false);
    assert!(sounding(&a).is_empty());
    let _ = a.update(up);
}

#[test]
fn only_a_plain_key_of_the_main_window_no_field_took_plays_with_note_input_on() {
    let (mut a, id) = playing();
    // Typed in a field, in another window, with a modifier.
    assert!(a.live.event(key(Code::KeyA, true, Modifiers::empty(), false), Status::Captured, id).is_none());
    assert!(sounding(&a).is_empty());
    let quiet = |a: &mut Tangents, m: Modifiers, w: window::Id| {
        let got = a.live.event(key(Code::KeyA, true, m, false), Status::Ignored, w);
        assert!(matches!(got, Some(Message::LiveKey(_, _, Done::Passed))), "{got:?}");
        a.live.handled();
        assert!(sounding(a).is_empty());
    };
    quiet(&mut a, Modifiers::empty(), window::Id::unique());
    quiet(&mut a, Modifiers::LOGO, id);
    // The credits have the keys; note input off.
    a.credits.open = true;
    let _ = a.update(Message::Tick(Instant::now()));
    quiet(&mut a, Modifiers::empty(), id);
    a.credits.open = false;
    let _ = a.update(Message::Tick(Instant::now()));
    let m = sent(&a, id, Code::KeyA, true);
    assert_eq!(sounding(&a), [48]);
    // Struck, but by the time the app has it something else took the keys: it ends.
    a.credits.open = true;
    let _ = a.update(m);
    assert!(sounding(&a).is_empty() && a.rolls_ui.keys.held().is_empty());
    a.credits.open = false;
    a.press_note_input();
    let _ = a.update(Message::Tick(Instant::now()));
    quiet(&mut a, Modifiers::empty(), id);
}

#[test]
fn every_way_out_ends_a_note_struck_the_short_way() {
    let (mut a, id) = playing();
    for way in 0..2 {
        let m = sent(&a, id, Code::KeyA, true);
        let _ = a.update(m);
        assert_eq!(sounding(&a), [48]);
        match way {
            0 => drop(a.update(Message::Focus(false))),
            _ => a.press_note_input(),
        }
        assert!(sounding(&a).is_empty(), "way {way}");
        let up = sent(&a, id, Code::KeyA, false);
        let _ = a.update(up);
        assert!(sounding(&a).is_empty());
    }
}

/// A computer key's note and a device's are kept alike in the events lane; an audition is not.
#[test]
fn the_events_lane_keeps_the_computer_keyboards_notes_as_a_devices() {
    let (mut a, id) = playing();
    let kept = |a: &mut Tangents| {
        let _ = a.update(Message::Tick(Instant::now()));
        a.events.mem.notes.ring.range(f64::MIN, f64::MAX).map(|s| (s.v.pitch, s.v.vel, s.v.port, s.v.len.is_some())).collect::<Vec<_>>()
    };
    let port = a.live.port();
    a.audition.key_down(1, 72, 100);
    a.audition.key_up(1, 72);
    assert_eq!(kept(&mut a), []);
    // The short way.
    let m = sent(&a, id, Code::KeyA, true);
    assert_eq!(kept(&mut a), [(48, 100, port, false)]);
    let _ = a.update(m);
    let m = sent(&a, id, Code::KeyA, false);
    let _ = a.update(m);
    assert_eq!(kept(&mut a), [(48, 100, port, true)], "once, ended");
    // The app's own way, at another velocity; and a key held to repeat is not a note itself (its
    // strikes are: see `note_repeat`).
    let plain = |c: Code, down: bool, m: Modifiers| match key(c, down, m, false) {
        iced::Event::Keyboard(k) => Message::Key(k),
        e => panic!("{e:?}"),
    };
    for (c, down, m) in [
        (Code::ArrowLeft, true, Modifiers::empty()),
        (Code::KeyS, true, Modifiers::empty()),
        (Code::KeyS, false, Modifiers::empty()),
        (Code::KeyD, true, Modifiers::ALT),
        (Code::KeyD, false, Modifiers::ALT),
    ] {
        let _ = a.update(plain(c, down, m));
    }
    let got = kept(&mut a);
    assert_eq!(got.iter().map(|n| (n.1, n.3)).collect::<Vec<_>>(), [(100, true), (92, true)]);
    // A device's, by the same ear.
    a.live.ear().hear(5, &[0x90, 64, 80]);
    a.live.ear().hear(5, &[0x80, 64, 0]);
    assert_eq!(kept(&mut a).last(), Some(&(64, 80, 5, true)));
}
