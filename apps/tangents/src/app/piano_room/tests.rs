//! The piano room in the app: going in and out, the keys clicked and typed and the devices
//! reaching the room's own piano (never the project's), a dropped MIDI file, the prefs.

use super::{CANDLES, ROLL_H, RoomColour, RoomMsg, RoomState};
use crate::app::slide::Toward;
use crate::app::{Message, Projects, Tangents, audio::AudioMsg};
use crate::model::project::{PianoRoomPrefs, Prefs};
use crate::ui::room3d::Input;
use iced::keyboard::{self, Key, Location, Modifiers, key::Code, key::Physical};
use std::time::{Duration, Instant};

fn app() -> Tangents {
    crate::piano_samples::ensure(true);
    let (studio, projects, _) = Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a
}

fn entered() -> Tangents {
    let mut a = app();
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    a
}

fn key(code: Code, down: bool) -> Message {
    let physical_key = Physical::Code(code);
    let key = Key::Unidentified;
    Message::Key(if down {
        keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key,
            location: Location::Standard,
            modifiers: Modifiers::default(),
            text: None,
            repeat: false,
        }
    } else {
        keyboard::Event::KeyReleased {
            key: key.clone(),
            modified_key: key,
            physical_key,
            location: Location::Standard,
            modifiers: Modifiers::default(),
        }
    })
}

fn named(k: keyboard::key::Named) -> Message {
    let key = Key::Named(k);
    Message::Key(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: Physical::Code(Code::Escape),
        location: Location::Standard,
        modifiers: Modifiers::default(),
        text: None,
        repeat: false,
    })
}

fn held(a: &Tangents) -> Vec<u8> {
    a.room.sound.as_ref().map(super::RoomSound::held).unwrap_or_default()
}

/// The room's piano, rendered for `frames`: its loudest sample.
fn room_peak(a: &mut Tangents, frames: usize) -> f32 {
    let d = a.room.sound.as_mut().and_then(|s| s.driver.as_mut()).expect("tests drive the room's player");
    let mut peak = 0.0f32;
    for _ in 0..frames.div_ceil(512) {
        peak = d.render(512).iter().fold(peak, |m, x| m.max(x.abs()));
    }
    peak
}

#[test]
fn the_room_slides_in_and_out_and_its_piano_goes_with_it_leaving_the_project_alone() {
    let mut a = app();
    let rev = a.studio.engine.revision;
    let tracks = a.studio.engine.session().tracks.len();
    let _ = a.update(Message::Room(RoomMsg::Enter));
    assert!(a.room.open);
    assert_eq!(a.slide.map(|s| s.toward), Some(Toward::Room), "in from the left");
    assert!(a.room.sound.is_some(), "its own piano");
    let _ = a.update(Message::Tick(Instant::now() + Duration::from_secs(1)));
    assert!(a.slide.is_none(), "the slide over, keys reach the room");
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(60, 90))));
    let _ = a.update(named(keyboard::key::Named::Escape));
    assert!(!a.room.open);
    assert_eq!(a.slide.map(|s| s.toward), Some(Toward::RoomBack), "back out to the left");
    assert!(held(&a).is_empty(), "every note let go at once");
    assert!(a.room.sound.is_some(), "it rings on through the slide");
    let _ = a.update(Message::Tick(Instant::now() + Duration::from_secs(2)));
    assert!(a.slide.is_none());
    assert!(a.room.sound.is_none(), "freed once the slide is over");
    assert_eq!(a.studio.engine.revision, rev, "the project untouched");
    assert_eq!(a.studio.engine.session().tracks.len(), tracks);
    assert!(a.audition.held().pitches(|_, _| true).is_empty(), "nothing played on the project's port");
}

#[test]
fn a_clicked_key_and_a_typed_key_play_the_rooms_piano() {
    let mut a = entered();
    assert!(room_peak(&mut a, 4800) < 1e-6, "silent at first");
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(60, 100))));
    assert_eq!(held(&a), vec![60]);
    assert!(room_peak(&mut a, 9600) > 0.01, "a clicked key sounds");
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Up(60))));
    assert!(held(&a).is_empty());
    // a is c in the octave of middle c, w its c sharp; x an octave up.
    let _ = a.update(key(Code::KeyA, true));
    let _ = a.update(key(Code::KeyW, true));
    assert_eq!(held(&a), vec![60, 61]);
    let _ = a.update(key(Code::KeyA, false));
    assert_eq!(held(&a), vec![61]);
    let _ = a.update(key(Code::KeyW, false));
    let _ = a.update(key(Code::KeyX, true));
    let _ = a.update(key(Code::KeyA, true));
    assert_eq!(held(&a), vec![72]);
    let _ = a.update(key(Code::KeyA, false));
    assert!(held(&a).is_empty());
    assert!(a.audition.held().pitches(|_, _| true).is_empty(), "the project's instrument heard nothing");
    // The keys go down and the roll shows the notes.
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(64, 100))));
    let now = Instant::now();
    a.room_tick(now);
    a.room_tick(now + Duration::from_millis(100));
    assert!(a.room.dips[64 - 21] > 0.99, "its key is down");
    assert!(a.room.roll.bars.iter().any(|b| b.pitch == 64 && b.end.is_none()), "a bar grows in the roll");
    assert!(a.room_frames(), "every frame while it moves");
}

#[test]
fn the_devices_play_the_room_and_the_pedal_goes_down() {
    let mut a = entered();
    a.room.link.hear(3, &[0x92, 67, 90]);
    a.room.link.hear(3, &[0xB2, 64, 127]);
    assert_eq!(held(&a), vec![67], "on the room's channel, whatever the device's");
    let now = Instant::now();
    a.room_tick(now);
    a.room_tick(now + Duration::from_millis(200));
    assert!(a.room.dips[super::SUSTAIN_PEDAL] > 0.99, "the sustain pedal is down");
    // One input chosen: the others are not heard.
    let _ = a.update(Message::Room(RoomMsg::Input(Some("not a device".into()))));
    a.room.link.hear(3, &[0x92, 69, 90]);
    assert!(!held(&a).contains(&69));
    let _ = a.update(Message::Room(RoomMsg::Input(None)));
    a.room.link.hear(3, &[0x82, 67, 0]);
    assert!(held(&a).is_empty());
}

#[test]
fn a_dropped_midi_file_plays_in_tempo_order_and_escape_stops_it() {
    let mut a = entered();
    let dir = crate::tempdir::TempDir::new("tangents-room-midi");
    let path = dir.join("tune.mid");
    std::fs::write(&path, super::midi_play::test_file()).unwrap();
    let _ = a.update(Message::Audio(AudioMsg::Dropped(path)));
    assert!(a.room.file.is_some(), "it plays");
    // 64 at 0.25 s, 67 at 0.75 s, 60 at 1.75 s (the tempo halves before it).
    let start = Instant::now();
    let mut order: Vec<(u8, f32)> = Vec::new();
    while start.elapsed() < Duration::from_secs(3) && order.len() < 3 {
        for p in held(&a) {
            if !order.iter().any(|o| o.0 == p) {
                order.push((p, start.elapsed().as_secs_f32()));
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let pitches: Vec<u8> = order.iter().map(|o| o.0).collect();
    assert_eq!(pitches, vec![64, 67, 60], "in order: {order:?}");
    let gap = order[2].1 - order[1].1;
    assert!((0.85..1.4).contains(&gap), "a second between the last two at the slower tempo: {gap}");
    let _ = a.update(named(keyboard::key::Named::Escape));
    assert!(a.room.file.is_none(), "stopped");
    assert!(held(&a).is_empty(), "silent");
    assert!(a.room.open, "the first escape stops the file, not the room");
}

#[test]
fn the_candles_and_the_rolls_height_are_kept_in_the_prefs() {
    let fresh = RoomState::new(None, Default::default());
    assert_eq!(fresh.candles, CANDLES);
    assert_eq!(CANDLES, (0.0, 0.0), "the low corner: dim");
    assert_eq!(fresh.roll_h, ROLL_H);
    let kept = |candles, roll_h| PianoRoomPrefs { candles, roll_h, candles_hidden: false, dark: Default::default(), light: Default::default() };
    let prefs = Prefs { piano_room: Some(kept((0.3, 0.8), 200.0)), ..Prefs::default() };
    let json = serde_json::to_string(&prefs).unwrap();
    let back: Prefs = serde_json::from_str(&json).unwrap();
    let r = RoomState::new(Some(&back), Default::default());
    assert_eq!((r.candles, r.roll_h), ((0.3, 0.8), 200.0));
    let wild = Prefs { piano_room: Some(kept((4.0, -1.0), 9000.0)), ..Prefs::default() };
    let r = RoomState::new(Some(&wild), Default::default());
    assert_eq!((r.candles, r.roll_h), ((1.0, 0.0), super::ROLL_MAX), "kept in bounds");
    // The roll's edge dragged up grows it, within its bounds.
    let mut a = entered();
    let _ = a.update(Message::Room(RoomMsg::Roll(super::RollInput::Resize(-50.0))));
    assert_eq!(a.room.roll_h, ROLL_H + 50.0);
    let _ = a.update(Message::Room(RoomMsg::Roll(super::RollInput::Resize(10_000.0))));
    assert_eq!(a.room.roll_h, super::ROLL_MIN);
}

#[test]
fn the_candles_switch_and_the_rooms_colours_round_trip_through_the_prefs_per_mode() {
    use crate::model::project::RoomColors;
    use crate::model::theme::Mode;
    let fresh = RoomState::new(None, Default::default());
    assert!(fresh.candles_shown, "the candles show at first");
    assert_eq!(fresh.colour(RoomColour::Background, Mode::Dark), (crate::ui::theme::background(), false));
    let gold = RoomColors { background: Some("#101c3a".into()), lines: Some("#e8c060".into()) };
    let paper = RoomColors { background: None, lines: Some("#3a2a70".into()) };
    let prefs = Prefs {
        piano_room: Some(PianoRoomPrefs { candles: (0.2, 0.6), roll_h: 150.0, candles_hidden: true, dark: gold.clone(), light: paper.clone() }),
        ..Prefs::default()
    };
    let json = serde_json::to_string(&prefs).unwrap();
    assert!(json.contains("candles_hidden") && json.contains("#e8c060") && json.contains("#3a2a70"));
    let back: Prefs = serde_json::from_str(&json).unwrap();
    let mut r = RoomState::new(Some(&back), Default::default());
    assert!(!r.candles_shown);
    assert_eq!((r.dark.clone(), r.light.clone()), (gold, paper));
    assert_eq!(r.colour(RoomColour::Lines, Mode::Dark), (iced::Color::from_rgb8(0xe8, 0xc0, 0x60), true));
    assert_eq!(r.colour(RoomColour::Lines, Mode::Light), (iced::Color::from_rgb8(0x3a, 0x2a, 0x70), true));
    assert!(!r.colour(RoomColour::Background, Mode::Light).1, "the light mode's background is the theme's");
    assert_eq!(r.prefs(), back.piano_room.clone().unwrap(), "kept as read");
    // Reset: the default again, and nothing kept for it.
    r.set_colour(RoomColour::Lines, Mode::Dark, None);
    assert!(!r.colour(RoomColour::Lines, Mode::Dark).1);
    assert!(r.dark.lines.is_none() && r.dark.background.is_some());
    // A colour set to its default keeps nothing either.
    r.set_colour(RoomColour::Background, Mode::Dark, Some(RoomColour::Background.default_colour()));
    assert!(r.dark.is_default());
    // Older prefs (without the new keys) read as the defaults; defaults write nothing new.
    let old: PianoRoomPrefs = serde_json::from_str(r#"{"candles":[0.1,0.2],"roll_h":130.0}"#).unwrap();
    assert!(!old.candles_hidden && old.dark.is_default() && old.light.is_default());
    let plain = serde_json::to_string(&old).unwrap();
    assert!(!plain.contains("candles_hidden") && !plain.contains("dark") && !plain.contains("light"), "{plain}");
    // A kept colour that is no colour is the default.
    let bad: Prefs = serde_json::from_str(r#"{"piano_room":{"candles":[0,0],"roll_h":120,"dark":{"background":"nope"}}}"#).unwrap();
    assert!(!RoomState::new(Some(&bad), Default::default()).colour(RoomColour::Background, Mode::Dark).1);
}

#[test]
fn the_candles_switch_and_a_colour_redraw_and_are_kept_through_leaving_and_coming_back() {
    use crate::model::project::Store;
    use crate::ui::color_picker::PickerInput;
    let root = crate::tempdir::TempDir::new("tangents-room-prefs");
    let boot = || {
        crate::piano_samples::ensure(true);
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        a.dialogs = false;
        a
    };
    let mut a = boot();
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    let before = a.room_scene();
    assert!(before.candles_shown);
    // The switch: pressed hides them (its release does nothing), kept at once.
    let _ = a.update(Message::Room(RoomMsg::CandlesShown(true)));
    let _ = a.update(Message::Room(RoomMsg::CandlesShown(false)));
    assert!(!a.room_scene().candles_shown, "drawn without them");
    assert_eq!(a.room_scene().candles, before.candles, "their light as it was");
    assert!(Store::new(root.to_path_buf()).prefs().piano_room.is_some_and(|p| p.candles_hidden));
    // The lines' colour: the picker opened, dragged (live), let go (kept).
    let _ = a.update(Message::Room(RoomMsg::ColourOpen(RoomColour::Lines)));
    assert_eq!(a.room.colour_open, Some(RoomColour::Lines));
    let _ = a.update(Message::Room(RoomMsg::ColourPick(RoomColour::Lines, PickerInput::Hue(80.0))));
    let _ = a.update(Message::Room(RoomMsg::ColourPick(RoomColour::Lines, PickerInput::Field(0.6, 0.8))));
    let ink = a.room_scene().ink;
    assert_ne!(ink, before.ink, "drawn in the new colour while dragged");
    assert!(Store::new(root.to_path_buf()).prefs().piano_room.is_some_and(|p| p.dark.lines.is_none()), "not kept before the release");
    let _ = a.update(Message::Room(RoomMsg::ColourPick(RoomColour::Lines, PickerInput::Release)));
    let hex = crate::ui::palette::hex(ink);
    assert_eq!(Store::new(root.to_path_buf()).prefs().piano_room.and_then(|p| p.dark.lines), Some(hex.clone()));
    // The background picked too; the other mode keeps the theme's own.
    let _ = a.update(Message::Room(RoomMsg::ColourOpen(RoomColour::Background)));
    let _ = a.update(Message::Room(RoomMsg::ColourPick(RoomColour::Background, PickerInput::Field(0.3, 0.2))));
    let _ = a.update(Message::Room(RoomMsg::ColourPick(RoomColour::Background, PickerInput::Release)));
    let bg = a.room_scene().bg;
    assert_ne!(bg, before.bg);
    // Out and in again: the same.
    let _ = a.update(named(keyboard::key::Named::Escape));
    a.finish_slide();
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    let again = a.room_scene();
    assert!(!again.candles_shown);
    assert_eq!((again.ink, again.bg), (ink, bg));
    // Another start: the same.
    let mut b = boot();
    let _ = b.update(Message::Room(RoomMsg::Enter));
    b.finish_slide();
    let next = b.room_scene();
    assert!(!next.candles_shown);
    assert_eq!((crate::ui::palette::hex(next.ink), next.bg), (hex, bg));
    // Resets: the theme's own again, nothing kept.
    let _ = b.update(Message::Room(RoomMsg::ColourReset(RoomColour::Lines)));
    let _ = b.update(Message::Room(RoomMsg::ColourReset(RoomColour::Background)));
    let _ = b.update(Message::Room(RoomMsg::CandlesShown(true)));
    assert_eq!((b.room_scene().ink, b.room_scene().bg), (crate::ui::theme::text(), crate::ui::theme::background()));
    let kept = Store::new(root.to_path_buf()).prefs().piano_room.expect("kept");
    assert!(!kept.candles_hidden && kept.dark.is_default() && kept.light.is_default());
}

#[test]
fn the_roll_reads_on_any_background() {
    use crate::ui::theme;
    for bg in [theme::background(), iced::Color::WHITE, iced::Color::from_rgb8(0xe0, 0xd0, 0x40), iced::Color::from_rgb8(0x10, 0x1c, 0x3a), iced::Color::BLACK] {
        let (ink, accent) = super::roll_inks(bg);
        assert!(theme::contrast(ink, bg) >= 4.5, "{bg:?}");
        assert!(theme::contrast(accent, bg) >= 3.0, "{bg:?}");
    }
    assert_eq!(super::roll_inks(theme::background()), (theme::text(), theme::accent()), "the theme's own on its own background");
}
