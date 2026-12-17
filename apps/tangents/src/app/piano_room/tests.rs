//! The piano room in the app: going in and out, the keys clicked and typed and the devices
//! reaching the room's own piano (never the project's), a dropped MIDI file, the prefs.

use super::{CANDLES, ROLL_H, RoomMsg, RoomState};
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
    let prefs = Prefs { piano_room: Some(PianoRoomPrefs { candles: (0.3, 0.8), roll_h: 200.0 }), ..Prefs::default() };
    let json = serde_json::to_string(&prefs).unwrap();
    let back: Prefs = serde_json::from_str(&json).unwrap();
    let r = RoomState::new(Some(&back), Default::default());
    assert_eq!((r.candles, r.roll_h), ((0.3, 0.8), 200.0));
    let wild = Prefs { piano_room: Some(PianoRoomPrefs { candles: (4.0, -1.0), roll_h: 9000.0 }), ..Prefs::default() };
    let r = RoomState::new(Some(&wild), Default::default());
    assert_eq!((r.candles, r.roll_h), ((1.0, 0.0), super::ROLL_MAX), "kept in bounds");
    // The roll's edge dragged up grows it, within its bounds.
    let mut a = entered();
    let _ = a.update(Message::Room(RoomMsg::Roll(super::RollInput::Resize(-50.0))));
    assert_eq!(a.room.roll_h, ROLL_H + 50.0);
    let _ = a.update(Message::Room(RoomMsg::Roll(super::RollInput::Resize(10_000.0))));
    assert_eq!(a.room.roll_h, super::ROLL_MIN);
}
