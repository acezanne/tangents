use super::{Rate, lines, rate};
use crate::app::roll::tests_support::app;
use crate::app::roll_tracks::RollMsg;
use crate::app::{Message, Tangents};
use crate::model::grid::Grid;
use iced::keyboard::{self, Key, Location, Modifiers, key::Code, key::Physical};
use soundcraft_playback::repeat::RepeatGrid;

const SIXTEENTH: Grid = Grid { den: 16, triplet: false };
const BAR: i64 = 3840;

fn event(code: Code, down: bool, modifiers: Modifiers) -> keyboard::Event {
    // Alt composes other characters: only the key's place counts.
    let k = Key::Character("å".into());
    let physical_key = Physical::Code(code);
    if down {
        let modified_key = k.clone();
        keyboard::Event::KeyPressed { key: k, modified_key, physical_key, location: Location::Standard, modifiers, text: None, repeat: false }
    } else {
        keyboard::Event::KeyReleased { key: k.clone(), modified_key: k, physical_key, location: Location::Standard, modifiers }
    }
}

fn key(a: &mut Tangents, code: Code, down: bool, m: Modifiers) {
    let _ = a.update(Message::Key(event(code, down, m)));
}

fn mods(a: &mut Tangents, m: Modifiers) {
    let _ = a.update(Message::Key(keyboard::Event::ModifiersChanged(m)));
}

/// A piano roll instrument edited, on the project's grid of sixteenths, the keyboard on.
fn playing() -> Tangents {
    let mut a = app();
    let _ = a.update(Message::AddRollTrack);
    let t = a.studio.roll_tracks()[0].track;
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Keys));
    assert!(a.rolls_ui.keys.on);
    assert_eq!(a.grid_of(t), SIXTEENTH);
    a
}

/// Strikes a bar now (None: nothing repeats), and the pitches repeating.
fn now(a: &Tangents) -> (Option<u32>, Vec<u8>) {
    let r = a.audition.repeat();
    (r.grid().map(|g| g.n / 4), r.held().iter().map(|k| k.1).collect())
}

fn sounding(a: &Tangents) -> usize {
    a.audition.held().pitches(|_, _| true).len()
}

#[test]
fn each_modifier_and_their_mixes_have_their_rate() {
    let n = |g: Grid, m: Modifiers| lines(g, BAR, rate(m).unwrap()).unwrap();
    let (alt, ctrl, shift) = (Modifiers::ALT, Modifiers::CTRL, Modifiers::SHIFT);
    let bar = |g, m| f64::from(n(g, m).n) / 4.0;
    let all = [alt, ctrl, shift, ctrl | shift, alt | shift, alt | ctrl, alt | ctrl | shift];
    let of = |g: Grid| all.map(|m| bar(g, m));
    assert_eq!(of(SIXTEENTH), [16.0, 8.0, 24.0, 12.0, 24.0, 8.0, 12.0], "sixteenths");
    assert_eq!(of(Grid { den: 8, triplet: false }), [8.0, 4.0, 12.0, 6.0, 12.0, 4.0, 6.0], "eighths");
    assert_eq!(of(Grid { den: 16, triplet: true }), [24.0, 12.0, 24.0, 12.0, 24.0, 12.0, 12.0], "triplets are triplets already");
    assert_eq!(of(Grid { den: 1, triplet: false })[..4], [1.0, 0.5, 1.5, 0.75], "whole notes: half is every other bar");
    assert_eq!(rate(Modifiers::empty()), None);
    assert_eq!(rate(Modifiers::LOGO | shift), None, "cmd's shortcuts repeat nothing");
    assert_eq!(rate(ctrl | shift), Some(Rate { half: true, triplet: true }));
}

#[test]
fn the_strikes_are_on_the_grids_own_lines() {
    for den in [1, 3, 7, 16, 67] {
        let g = Grid { den, triplet: false };
        let r: RepeatGrid = lines(g, BAR, rate(Modifiers::ALT).unwrap()).unwrap();
        let steps = g.steps_in(BAR);
        assert!((-5..200).all(|k| r.at(k) == steps.at(k)), "1/{den}");
    }
}

#[test]
fn a_modifier_repeats_what_is_held_and_ends_with_it_or_with_the_key() {
    let mut a = playing();
    // The note first: struck as ever; then alt.
    key(&mut a, Code::KeyA, true, Modifiers::empty());
    assert_eq!(now(&a), (None, vec![]));
    mods(&mut a, Modifiers::ALT);
    assert_eq!(now(&a), (Some(16), vec![48]));
    // Another key joins; the rate follows the modifiers.
    key(&mut a, Code::KeyD, true, Modifiers::ALT);
    assert_eq!(now(&a), (Some(16), vec![48, a.rolls_ui.keys.held()[1]]));
    mods(&mut a, Modifiers::CTRL);
    assert_eq!(now(&a).0, Some(8));
    mods(&mut a, Modifiers::CTRL | Modifiers::SHIFT);
    assert_eq!(now(&a).0, Some(12));
    mods(&mut a, Modifiers::SHIFT);
    assert_eq!(now(&a).0, Some(24));
    // The modifier let go: silent, the keys still down.
    mods(&mut a, Modifiers::empty());
    assert_eq!((now(&a), sounding(&a), a.rolls_ui.keys.held().len()), ((None, vec![]), 0, 2));
    // And on again.
    mods(&mut a, Modifiers::ALT);
    assert_eq!(now(&a).1.len(), 2);
    key(&mut a, Code::KeyA, false, Modifiers::ALT);
    assert_eq!(now(&a).1.len(), 1);
    key(&mut a, Code::KeyD, false, Modifiers::ALT);
    assert_eq!((now(&a), sounding(&a)), ((None, vec![]), 0));
}

#[test]
fn focus_lost_and_caps_lock_off_stop_it() {
    let mut a = playing();
    for way in 0..3 {
        key(&mut a, Code::KeyA, true, Modifiers::ALT);
        key(&mut a, Code::KeyQ, true, Modifiers::ALT);
        assert_eq!((now(&a).1.len(), sounding(&a)), (2, 2), "way {way}: alt first");
        match way {
            0 => drop(a.update(Message::Focus(false))),
            1 => a.press_note_input(),
            _ => a.release_computer_keys(),
        }
        assert_eq!((now(&a), sounding(&a)), ((None, vec![]), 0), "way {way}");
        if !a.rolls_ui.keys.on {
            a.press_note_input();
        }
    }
}

#[test]
fn two_keys_on_one_note_repeat_it_once_until_both_are_let_go() {
    let mut a = playing();
    key(&mut a, Code::KeyK, true, Modifiers::ALT);
    key(&mut a, Code::KeyQ, true, Modifiers::ALT);
    let n = a.rolls_ui.keys.held();
    assert_eq!(n[0], n[1], "seven notes on is the row above");
    assert_eq!(now(&a).1, [n[0]]);
    key(&mut a, Code::KeyK, false, Modifiers::ALT);
    assert_eq!(now(&a).1, [n[0]]);
    key(&mut a, Code::KeyQ, false, Modifiers::ALT);
    assert_eq!(now(&a), (None, vec![]));
}

#[test]
fn the_velocity_and_the_grid_set_meanwhile_are_followed() {
    let mut a = playing();
    key(&mut a, Code::KeyA, true, Modifiers::ALT);
    assert_eq!(a.audition.repeat().held()[0].2, 100);
    // The arrows stay the keyboard's, the modifier held.
    key(&mut a, Code::ArrowRight, true, Modifiers::ALT);
    assert_eq!((a.rolls_ui.keys.feel.velocity, a.audition.repeat().held()[0].2), (108, 108));
    key(&mut a, Code::ArrowUp, true, Modifiers::ALT);
    assert_eq!((a.rolls_ui.keys.feel.octave, now(&a).1), (1, vec![48]), "a held note keeps its pitch");
    let _ = a.update(Message::SetGrid(Grid { den: 8, triplet: false }));
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    assert_eq!(now(&a).0, Some(8));
}

#[test]
fn no_shortcut_acts_while_a_note_repeats_and_all_do_without_one() {
    let mut a = playing();
    let field = |a: &Tangents| format!("{:?} {:?} {:?}", a.studio.row_mutes_of(a.studio.base_drums), a.view.popup, a.view.tool);
    let shot = |a: &Tangents| (field(a), a.studio.engine.undo_history().len(), a.projects.meta.chords.pick.clone());
    key(&mut a, Code::KeyA, true, Modifiers::empty());
    let before = shot(&a);
    for m in [Modifiers::ALT, Modifiers::CTRL, Modifiers::SHIFT, Modifiers::CTRL | Modifiers::SHIFT] {
        for c in [Code::Digit1, Code::Digit2, Code::Backquote, Code::Tab, Code::Backspace] {
            let _ = a.update(Message::Key(event(c, true, m)));
            assert!(a.repeat_press(&event(c, true, m)).is_some(), "{m:?} {c:?} is taken");
        }
    }
    assert_eq!(shot(&a), before);
    // Space still starts and stops; cmd's shortcuts are cmd's.
    let space = keyboard::Event::KeyPressed {
        key: Key::Named(keyboard::key::Named::Space),
        modified_key: Key::Named(keyboard::key::Named::Space),
        physical_key: Physical::Code(Code::Space),
        location: Location::Standard,
        modifiers: Modifiers::ALT,
        text: None,
        repeat: false,
    };
    assert!(a.repeat_press(&space).is_none());
    assert!(a.repeat_press(&event(Code::KeyZ, true, Modifiers::LOGO | Modifiers::SHIFT)).is_none());
    // Without a note key down they are shortcuts as before.
    key(&mut a, Code::KeyA, false, Modifiers::empty());
    for (c, m) in [(Code::Digit1, Modifiers::ALT), (Code::Digit1, Modifiers::SHIFT), (Code::Tab, Modifiers::CTRL), (Code::ArrowLeft, Modifiers::ALT)]
    {
        assert!(a.repeat_press(&event(c, true, m)).is_none(), "{m:?} {c:?}");
        assert!(a.computer_key(&event(c, true, m)).is_none(), "{m:?} {c:?}");
    }
    key(&mut a, Code::Digit1, true, Modifiers::SHIFT);
    assert_ne!(shot(&a).2, before.2, "shift 1: the first chord");
}
