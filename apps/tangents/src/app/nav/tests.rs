//! The keys between the screens: the keys read, back and forward, the ways by the welcome
//! screen, the guards (a focused text field, a drag, a dialog), and a key at the window.

use super::{NavMsg, Screen, nav_key};
use crate::app::{Message, Tangents};
use crate::look::{Look, keys};

const CMD: &str = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };

fn key(spec: &str) -> iced::keyboard::Event {
    let (down, _) = keys::events(spec).unwrap_or_else(|e| panic!("{spec}: {e}"));
    match down {
        iced::Event::Keyboard(k) => k,
        e => panic!("{e:?}"),
    }
}

/// The slide under way ended, then a tick (the next step of a way by the welcome screen).
fn land(a: &mut Tangents) {
    a.finish_slide();
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    a.finish_slide();
}

fn nav(a: &mut Tangents, n: NavMsg) {
    let _ = a.update(Message::Nav(n));
    land(a);
}

fn app() -> Tangents {
    crate::piano_samples::ensure(true);
    let mut a = Tangents::boot(None);
    a.dialogs = false;
    a
}

#[test]
fn the_keys_are_cmd_backspace_its_shift_and_cmd_1_2_3() {
    assert_eq!(nav_key(&key(&format!("{CMD}+backspace"))), Some(NavMsg::Back));
    assert_eq!(nav_key(&key(&format!("shift+{CMD}+backspace"))), Some(NavMsg::Forward));
    assert_eq!(nav_key(&key(&format!("{CMD}+1"))), Some(NavMsg::To(Screen::Welcome)));
    assert_eq!(nav_key(&key(&format!("{CMD}+2"))), Some(NavMsg::To(Screen::Room)));
    assert_eq!(nav_key(&key(&format!("{CMD}+3"))), Some(NavMsg::To(Screen::Main)));
    // Not without cmd (backspace deletes, digits mute drum rows, shift digits pick chords), not
    // with alt, not cmd 4.
    for spec in ["backspace".to_string(), "1".into(), "shift+1".into(), format!("alt+{CMD}+backspace"), format!("{CMD}+4"), format!("shift+{CMD}+1")]
    {
        assert_eq!(nav_key(&key(&spec)), None, "{spec}");
    }
    assert!(matches!(crate::app::keys::shortcut(&key("backspace")), Some(Message::DeleteSelection)), "plain backspace still deletes");
    assert!(nav_key(&key(&format!("{CMD}+z"))).is_none() && nav_key(&key(&format!("{CMD}+,"))).is_none());
}

#[test]
fn back_goes_toward_welcome_and_forward_returns_to_the_screen_just_left() {
    let mut a = app();
    assert_eq!(a.screen(), Screen::Main);
    nav(&mut a, NavMsg::Back);
    assert_eq!(a.screen(), Screen::Welcome, "back from the main screen");
    nav(&mut a, NavMsg::Back);
    assert_eq!(a.screen(), Screen::Welcome, "back on the welcome screen: nothing");
    nav(&mut a, NavMsg::Forward);
    assert_eq!(a.screen(), Screen::Main, "forward: the screen just left");
    nav(&mut a, NavMsg::To(Screen::Room));
    assert_eq!(a.screen(), Screen::Room, "main to the room, by the welcome screen");
    assert_eq!(a.nav.left, Some(Screen::Main), "the way counts from where it began");
    nav(&mut a, NavMsg::Back);
    assert_eq!(a.screen(), Screen::Welcome);
    nav(&mut a, NavMsg::Forward);
    assert_eq!(a.screen(), Screen::Room, "forward: back into the room");
    nav(&mut a, NavMsg::To(Screen::Main));
    assert_eq!(a.screen(), Screen::Main, "the room to the main screen, by the welcome screen");
    nav(&mut a, NavMsg::To(Screen::Welcome));
    assert_eq!(a.screen(), Screen::Welcome);
    nav(&mut a, NavMsg::To(Screen::Main));
    assert_eq!(a.screen(), Screen::Main);
}

#[test]
fn a_step_is_the_buttons_own_way_with_its_slide() {
    let mut a = app();
    let _ = a.update(Message::Nav(NavMsg::Back));
    assert_eq!(a.slide.map(|s| s.toward), Some(crate::app::slide::Toward::Welcome), "the home dot's slide");
    assert!(a.gallery.welcome.is_some_and(|w| w.back), "the project kept open behind it, as the dot keeps it");
    land(&mut a);
    let _ = a.update(Message::Nav(NavMsg::To(Screen::Room)));
    assert_eq!(a.slide.map(|s| s.toward), Some(crate::app::slide::Toward::Room), "the room's tile's slide");
    let _ = a.update(Message::Nav(NavMsg::Back));
    assert!(a.room.open, "no step during a slide");
}

#[test]
fn without_a_project_behind_there_is_no_main_screen_to_go_to() {
    let mut a = Tangents::boot_welcome(None);
    a.finish_slide();
    nav(&mut a, NavMsg::To(Screen::Main));
    assert_eq!(a.screen(), Screen::Welcome, "nothing open: it stays");
    nav(&mut a, NavMsg::Forward);
    assert_eq!(a.screen(), Screen::Welcome, "nothing left yet");
}

#[test]
fn no_step_during_a_drag_or_under_a_dialog() {
    let mut a = app();
    let _ = a.update(Message::Insp(crate::app::inspector_tabs::InspMsg::Button(true)));
    nav(&mut a, NavMsg::Back);
    assert_eq!(a.screen(), Screen::Main, "the left button held: no step");
    let _ = a.update(Message::Chords(crate::app::chords::ChordMsg::Panel(crate::app::chord_panel::PanelMsg::Release)));
    a.credits.open = true;
    assert!(iced_runtime::task::into_stream(a.nav_pressed(NavMsg::Back)).is_none(), "under a dialog: nothing asked");
    a.credits.open = false;
    nav(&mut a, NavMsg::Back);
    assert_eq!(a.screen(), Screen::Welcome, "let go: the step");
}

/// Through the window: the key goes, unless a text field has focus (cmd ⌫ edits there).
#[test]
fn a_focused_text_field_keeps_the_keys() {
    let Ok(mut look) = Look::new(app()) else {
        eprintln!("no GPU: skipped");
        return;
    };
    look.step("size=1440x900").unwrap();
    look.step(&format!("key={CMD}+backspace")).unwrap();
    assert_eq!(look.app.screen(), Screen::Welcome, "the key at the window: back");
    look.step(&format!("key=shift+{CMD}+backspace")).unwrap();
    assert_eq!(look.app.screen(), Screen::Main, "forward again");
    // The tempo field focused: neither key steps.
    let mut focus = iced::advanced::widget::operation::focusable::focus::<()>(iced::advanced::widget::Id::new(crate::ui::toolbar::TEMPO_ID));
    look.operate(&mut focus);
    for spec in [format!("{CMD}+backspace"), format!("{CMD}+1")] {
        look.step(&format!("key={spec}")).unwrap();
        assert_eq!(look.app.screen(), Screen::Main, "{spec} while typing: no step");
    }
}
