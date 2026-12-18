//! The piano room in the app: going in and out, the keys clicked and typed and the devices
//! reaching the room's own piano (never the project's), a dropped MIDI file, the prefs.

use super::{CANDLES, ROLL_H, RoomColour, RoomMsg, RoomState};
use crate::app::slide::Toward;
use crate::app::{Message, Projects, Tangents, audio::AudioMsg};
use crate::model::project::{PianoRoomPrefs, Prefs};
use crate::ui::room3d::Input;
use iced::keyboard::{self, Key, Location, Modifiers, key::Code, key::Physical};
use std::time::{Duration, Instant};

fn plain() -> PianoRoomPrefs {
    PianoRoomPrefs {
        candles: CANDLES,
        roll_h: ROLL_H,
        candles_hidden: false,
        dark: Default::default(),
        light: Default::default(),
        candle_at: None,
        floor: None,
        key: None,
        snap_live: false,
        snap_file: false,
        piano: None,
        wood: None,
        gloss: None,
    }
}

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
    let kept = |candles, roll_h| PianoRoomPrefs { candles, roll_h, ..plain() };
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
        piano_room: Some(PianoRoomPrefs { candles: (0.2, 0.6), roll_h: 150.0, candles_hidden: true, dark: gold.clone(), light: paper.clone(), ..plain() }),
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
    for k in ["candles_hidden", "dark", "light", "candle_at", "floor", "key", "snap_live", "snap_file"] {
        assert!(!plain.contains(k), "{plain}");
    }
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

fn booted(root: &std::path::Path) -> Tangents {
    crate::piano_samples::ensure(true);
    let (studio, projects, _) = Projects::boot(Some(crate::model::project::Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    a
}

#[test]
fn a_dragged_candle_is_kept_in_the_prefs_and_a_double_click_sends_it_home() {
    use crate::model::project::Store;
    use crate::ui::room3d::scene::CANDLES_AT;
    let root = crate::tempdir::TempDir::new("tangents-room-candle");
    let mut a = booted(&root);
    let preset = a.room.preset;
    assert_eq!(a.room_scene().candle_at, CANDLES_AT);
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Candle(0, [-1.3, 1.6]))));
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Candle(0, [-1.4, 1.7]))));
    assert_eq!(a.room_scene().candle_at[0], [-1.4, 1.7], "drawn where it is dragged");
    assert!(Store::new(root.to_path_buf()).prefs().piano_room.is_none_or(|p| p.candle_at.is_none()), "kept when let go");
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::CandleDone)));
    assert_eq!(Store::new(root.to_path_buf()).prefs().piano_room.and_then(|p| p.candle_at), Some([[-1.4, 1.7], CANDLES_AT[1]]));
    assert_eq!(a.room.preset, preset, "the view was not sent anywhere");
    assert!(held(&a).is_empty(), "no key played");
    // Into the piano: kept out of it.
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Candle(1, [0.0, 0.0]))));
    let c = a.room.candle_at[1];
    assert!(c[1] > 0.33 || c[1] < -0.3 || c[0].abs() > 0.75, "{c:?}");
    // Another start: where it was left.
    let b = booted(&root);
    assert_eq!(b.room.candle_at[0], [-1.4, 1.7]);
    // A double click: home, kept.
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::CandleReset(0))));
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::CandleReset(1))));
    assert_eq!(a.room.candle_at, CANDLES_AT);
    assert!(Store::new(root.to_path_buf()).prefs().piano_room.is_some_and(|p| p.candle_at.is_none()));
    // Hidden candles are not dragged.
    let _ = a.update(Message::Room(RoomMsg::CandlesShown(true)));
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Candle(0, [-2.0, 2.0]))));
    assert_eq!(a.room.candle_at, CANDLES_AT);
}

#[test]
fn the_floor_pad_and_the_key_round_trip_through_the_prefs() {
    use crate::ui::room3d::scene;
    use crate::ui::xy::XyInput;
    let fresh = RoomState::new(None, Default::default());
    assert_eq!(fresh.floor_shape(), scene::FLOOR, "today's floor at first");
    assert_eq!((fresh.root, fresh.scale.as_str(), fresh.snap_live, fresh.snap_file), (0, "major", false, false), "c major, both off");
    let root = crate::tempdir::TempDir::new("tangents-room-floor");
    let mut a = booted(&root);
    let _ = a.update(Message::Room(RoomMsg::Floor(XyInput::Begin(Some((0.2, 0.9))))));
    let _ = a.update(Message::Room(RoomMsg::Floor(XyInput::End)));
    let _ = a.update(Message::Room(RoomMsg::Root(2)));
    let _ = a.update(Message::Room(RoomMsg::Scale("dorian".into())));
    let _ = a.update(Message::Room(RoomMsg::SnapLive(true)));
    let _ = a.update(Message::Room(RoomMsg::SnapFile(true)));
    let _ = a.update(Message::Room(RoomMsg::SnapFile(false)));
    let b = booted(&root);
    assert_eq!(b.room.floor, (0.2, 0.9));
    assert_eq!(b.room_scene().floor, scene::FloorShape::from_pad((0.2, 0.9)));
    assert_eq!((b.room.root, b.room.scale.as_str(), b.room.snap_live, b.room.snap_file), (2, "dorian", true, true));
    // The pad's double click: today's floor, kept.
    let _ = a.update(Message::Room(RoomMsg::Floor(XyInput::Reset)));
    assert_eq!(a.room.floor, scene::FLOOR_PAD);
    assert!(crate::model::project::Store::new(root.to_path_buf()).prefs().piano_room.is_some_and(|p| p.floor.is_none()));
    // A scale that is none is c major's.
    let bad: Prefs = serde_json::from_str(r#"{"piano_room":{"candles":[0,0],"roll_h":120,"key":[14,"nope"]}}"#).unwrap();
    let r = RoomState::new(Some(&bad), Default::default());
    assert_eq!((r.root, r.scale.as_str()), (2, "major"));
}

#[test]
fn snapping_moves_played_notes_onto_the_scale_and_lets_go_of_what_was_struck() {
    let mut a = entered();
    // Off: untouched.
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(61, 100))));
    assert_eq!(held(&a), vec![61]);
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Up(61))));
    // On, c major: c# goes to c (a tie: down), f# to f; typed and from a device too.
    let _ = a.update(Message::Room(RoomMsg::SnapLive(true)));
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(61, 100))));
    assert_eq!(held(&a), vec![60]);
    let _ = a.update(key(Code::KeyT, true));
    assert_eq!(held(&a), vec![60, 65], "typed f# (t) is f");
    a.room.link.hear(3, &[0x90, 70, 90]);
    assert!(held(&a).contains(&69), "a device's a# is a: {:?}", held(&a));
    // The scale changes while they are held: each lets go of what it struck.
    let _ = a.update(Message::Room(RoomMsg::Root(1)));
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Up(61))));
    let _ = a.update(key(Code::KeyT, false));
    a.room.link.hear(3, &[0x80, 70, 0]);
    assert!(held(&a).is_empty(), "nothing hangs: {:?}", held(&a));
    // Two keys on one pitch: struck once, let go with the last.
    let _ = a.update(Message::Room(RoomMsg::Root(0)));
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(60, 100))));
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(61, 100))));
    assert_eq!(held(&a), vec![60]);
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Up(60))));
    assert_eq!(held(&a), vec![60], "the other key still holds it");
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Up(61))));
    assert!(held(&a).is_empty());
    // A file's notes are not snapped by the live switch, and are by their own.
    let snap = &a.room.link.snap;
    assert_eq!(snap.pitch(super::sound::FROM_FILE, 61), 61);
    let _ = a.update(Message::Room(RoomMsg::SnapFile(true)));
    let _ = a.update(Message::Room(RoomMsg::SnapLive(true)));
    let snap = &a.room.link.snap;
    assert_eq!(snap.pitch(super::sound::FROM_FILE, 61), 60);
    assert_eq!(snap.pitch(super::sound::FROM_HAND, 61), 61, "live off again");
}

#[test]
fn a_dropped_file_plays_snapped_when_its_switch_is_on() {
    let mut a = entered();
    let _ = a.update(Message::Room(RoomMsg::Root(0)));
    let _ = a.update(Message::Room(RoomMsg::Scale("minor pentatonic".into())));
    let _ = a.update(Message::Room(RoomMsg::SnapFile(true)));
    let dir = crate::tempdir::TempDir::new("tangents-room-midi-snap");
    let path = dir.join("tune.mid");
    std::fs::write(&path, super::midi_play::test_file()).unwrap();
    let _ = a.update(Message::Audio(AudioMsg::Dropped(path)));
    // 64, 67, 60 in the file: e is between d# and g in c minor pentatonic (c d# f g a#): d#.
    let start = Instant::now();
    let mut seen: Vec<u8> = Vec::new();
    while start.elapsed() < Duration::from_secs(3) && seen.len() < 3 {
        for p in held(&a) {
            if !seen.contains(&p) {
                seen.push(p);
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(seen, vec![63, 67, 60], "snapped: {seen:?}");
    let _ = a.update(named(keyboard::key::Named::Escape));
    assert!(held(&a).is_empty(), "nothing hangs");
}

#[test]
fn the_piano_model_its_wood_and_gloss_round_trip_through_the_prefs() {
    use crate::model::theme::Mode;
    use crate::ui::room3d::scene::Model;
    let fresh = RoomState::new(None, Default::default());
    assert_eq!((fresh.piano, fresh.gloss), (Model::Sketch, super::GLOSS), "the sketch at first");
    assert_eq!(fresh.colour(RoomColour::Wood, Mode::Dark), (super::WOOD, false));
    let defaults = serde_json::to_string(&fresh.prefs()).unwrap();
    for k in ["piano", "wood", "gloss"] {
        assert!(!defaults.contains(k), "defaults write nothing: {defaults}");
    }
    let mut r = RoomState::new(None, Default::default());
    r.piano = Model::Real;
    r.gloss = 0.3;
    r.set_colour(RoomColour::Wood, Mode::Light, Some(iced::Color::from_rgb8(0x7a, 0x35, 0x18)));
    let prefs = Prefs { piano_room: Some(r.prefs()), ..Prefs::default() };
    let json = serde_json::to_string(&prefs).unwrap();
    let back: Prefs = serde_json::from_str(&json).unwrap();
    let b = RoomState::new(Some(&back), Default::default());
    assert_eq!((b.piano, b.gloss), (Model::Real, 0.3));
    // One wood for both theme modes.
    assert_eq!(b.colour(RoomColour::Wood, Mode::Dark), (iced::Color::from_rgb8(0x7a, 0x35, 0x18), true));
    // Nonsense reads as the defaults.
    let wild = PianoRoomPrefs { piano: Some("grand".into()), wood: Some("mahogany".into()), gloss: Some(f32::NAN), ..plain() };
    let w = RoomState::new(Some(&Prefs { piano_room: Some(wild), ..Prefs::default() }), Default::default());
    assert_eq!((w.piano, w.wood.clone(), w.gloss), (Model::Sketch, None, super::GLOSS));
}

#[test]
fn the_wood_and_gloss_answer_only_for_the_real_model_and_switching_keeps_the_rest() {
    use crate::ui::range::RangeInput;
    use crate::ui::room3d::scene::Model;
    let mut a = entered();
    let _ = a.update(Message::Room(RoomMsg::Gloss(RangeInput::Drag(0, -0.5))));
    let _ = a.update(Message::Room(RoomMsg::ColourOpen(RoomColour::Wood)));
    assert_eq!((a.room.gloss, a.room.colour_open), (super::GLOSS, None), "inert for the sketch");
    let candles = a.room.candle_at;
    let _ = a.update(Message::Room(RoomMsg::Piano(Model::Real)));
    let _ = a.update(Message::Room(RoomMsg::Gloss(RangeInput::Drag(0, -0.5))));
    assert!((a.room.gloss - (super::GLOSS - 0.5)).abs() < 1e-6);
    let _ = a.update(Message::Room(RoomMsg::ColourOpen(RoomColour::Wood)));
    assert_eq!(a.room.colour_open, Some(RoomColour::Wood));
    let _ = a.update(Message::Room(RoomMsg::Piano(Model::Lines)));
    assert_eq!(a.room.colour_open, None, "the wood's picker closes with the real model");
    assert_eq!(a.room.candle_at, candles);
    let s = a.room_scene();
    assert_eq!(s.model, Model::Lines);
    let _ = a.view();
}
