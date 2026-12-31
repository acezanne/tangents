//! The piano room in the app: going in and out, the keys clicked and typed and the devices
//! reaching the room's own piano (never the project's), a dropped MIDI file, the prefs.

use super::{CANDLES, ROLL_H, RoomColour, RoomMsg, RoomState};
use crate::app::slide::Toward;
use crate::app::{Message, Projects, Tangents, audio::AudioMsg};
use crate::model::project::{PianoRoomPrefs, Prefs};
use crate::ui::room3d::Input;
use iced::keyboard::{self, Key, Location, Modifiers, key::Code, key::Physical};
use std::time::{Duration, Instant};

/// The welcome screen's picture of the room is the room with nothing kept, in both themes,
/// whatever the owner's own is set to.
#[test]
fn the_rooms_default_scene_is_the_room_as_first_found() {
    use crate::ui::{room3d::camera::Eye, theme};
    let app = Tangents::boot_welcome(None);
    for p in [theme::Palette::DARK, theme::Palette::LIGHT] {
        theme::install(p);
        let bytes = |r: crate::ui::room3d::Room<Message>| r.frame(&Eye::default(), iced::Size::new(247.0, 123.0)).bytes(false, (494, 246), 2.0, [0.0; 2]);
        let own = app.room_scene();
        // (The roll mod is off, so its pane's settings show nowhere.)
        assert_eq!(own.roll.mode, crate::ui::room3d::RollMod::Off);
        let own = crate::ui::room3d::Room { roll: Default::default(), ..own };
        assert!(bytes(Tangents::room_default_scene()) == bytes(own), "the same picture");
    }
    theme::install(theme::Palette::DARK);
}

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
        lines: None,
        textures: None,
        hatch_piano: false,
        hatch_floor: false,
        roll_mod: None,
        holo: None,
        holo_tail: None,
        holo_toward: false,
        holo_extension: false,
        midi_speed: None,
        midi_fixed: false,
        holo_colour: None,
        note_colour: None,
        note_scale: None,
        wood: None,
        gloss: None,
        panel: None,
        code: None,
        code_bpm: None,
        roll_zoom: None,
        playhead: None,
        scrub_vel: None,
        bpm: None,
        meter: None,
        metronome: false,
        click_level: None,
        metronome_at: None,
        capture_off: false,
        found_bars_off: false,
        roll_colours: false,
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
    // The first entrance of the run: about 2.8 s (see `entrance`).
    let _ = a.update(Message::Tick(Instant::now() + Duration::from_secs(3)));
    assert!(a.slide.is_none(), "the slide over, keys reach the room");
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(60, 90))));
    let _ = a.update(named(keyboard::key::Named::Escape));
    assert!(!a.room.open);
    assert_eq!(a.slide.map(|s| s.toward), Some(Toward::RoomBack), "back out to the left");
    assert!(held(&a).is_empty(), "every note let go at once");
    assert!(a.room.sound.is_some(), "it rings on through the slide");
    let _ = a.update(Message::Tick(Instant::now() + Duration::from_secs(4)));
    assert!(a.slide.is_none());
    assert!(a.room.sound.is_none(), "freed once the slide is over");
    assert_eq!(a.studio.engine.revision, rev, "the project untouched");
    assert_eq!(a.studio.engine.session().tracks.len(), tracks);
    assert!(a.audition.held().pitches(|_, _| true).is_empty(), "nothing played on the project's port");
    // Without a data folder nothing is captured.
    assert!(a.room_captures_dir().is_none() && a.room.capture.path.is_none() && a.room.capture.notes == 0);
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
    // The scale from the root nearest c3 on a, an octave up on q; ↑ an octave on.
    a.room.root = 0;
    a.room.scale = "major".into();
    let _ = a.update(key(Code::KeyA, true));
    let _ = a.update(key(Code::KeyW, true));
    assert_eq!(held(&a), vec![48, 62]);
    let _ = a.update(key(Code::KeyA, false));
    assert_eq!(held(&a), vec![62]);
    let _ = a.update(key(Code::KeyW, false));
    let _ = a.update(key(Code::ArrowUp, true));
    let _ = a.update(key(Code::KeyA, true));
    assert_eq!(held(&a), vec![60]);
    // k is the same c as q; the scale changed, focus lost: every note ends.
    let _ = a.update(key(Code::KeyK, true));
    let _ = a.update(key(Code::KeyQ, true));
    let _ = a.update(key(Code::KeyK, false));
    assert_eq!(held(&a), vec![60, 72], "q holds it");
    a.room.root = 3;
    let _ = a.update(key(Code::KeyA, false));
    assert_eq!(held(&a), vec![72]);
    let _ = a.update(Message::Focus(false));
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
    let gold = RoomColors { background: Some("#101c3a".into()), lines: Some("#e8c060".into()), ..Default::default() };
    let paper = RoomColors { background: None, lines: Some("#3a2a70".into()), ..Default::default() };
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
    // On, c major: c# goes to c (a tie: down); typed and from a device too.
    let _ = a.update(Message::Room(RoomMsg::SnapLive(true)));
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(61, 100))));
    assert_eq!(held(&a), vec![60]);
    let _ = a.update(key(Code::KeyT, true));
    assert_eq!(held(&a), vec![60, 67], "typed (t) is the scale's g already");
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
fn the_pianos_lines_textures_wood_and_gloss_round_trip_through_the_prefs() {
    use crate::model::theme::Mode;
    let fresh = RoomState::new(None, Default::default());
    assert_eq!((fresh.lines, fresh.textures, fresh.gloss), (super::LINES, super::TEXTURES, super::GLOSS), "the wireframe at first");
    assert_eq!(fresh.colour(RoomColour::Wood, Mode::Dark), (super::WOOD, false));
    let defaults = serde_json::to_string(&fresh.prefs()).unwrap();
    for k in ["piano", "lines", "textures", "wood", "gloss"] {
        assert!(!defaults.contains(k), "defaults write nothing: {defaults}");
    }
    let mut r = RoomState::new(None, Default::default());
    (r.lines, r.textures, r.gloss) = (0.5, 0.75, 0.3);
    r.set_colour(RoomColour::Wood, Mode::Light, Some(iced::Color::from_rgb8(0x7a, 0x35, 0x18)));
    let prefs = Prefs { piano_room: Some(r.prefs()), ..Prefs::default() };
    let json = serde_json::to_string(&prefs).unwrap();
    let back: Prefs = serde_json::from_str(&json).unwrap();
    let b = RoomState::new(Some(&back), Default::default());
    assert_eq!((b.lines, b.textures, b.gloss), (0.5, 0.75, 0.3));
    // One wood for both theme modes.
    assert_eq!(b.colour(RoomColour::Wood, Mode::Dark), (iced::Color::from_rgb8(0x7a, 0x35, 0x18), true));
    // The piano kept before the sliders: "real" is all textures, "lines" and the old sketch all
    // lines; the sliders win where kept.
    let old = |piano: &str, textures: Option<f32>| {
        let p = PianoRoomPrefs { piano: Some(piano.into()), textures, ..plain() };
        let s = RoomState::new(Some(&Prefs { piano_room: Some(p), ..Prefs::default() }), Default::default());
        (s.lines, s.textures)
    };
    assert_eq!(old("real", None), (0.0, 1.0));
    assert_eq!(old("lines", None), (1.0, 0.0));
    assert_eq!(old("sketch", None), (1.0, 0.0));
    assert_eq!(old("real", Some(0.4)), (0.0, 0.4));
    assert!(!serde_json::to_string(&RoomState::new(Some(&Prefs { piano_room: Some(PianoRoomPrefs { piano: Some("real".into()), ..plain() }), ..Prefs::default() }), Default::default()).prefs()).unwrap().contains("\"piano\""), "the old field is never written");
    // Nonsense reads as the defaults.
    let wild = PianoRoomPrefs { piano: Some("grand".into()), lines: Some(f32::NAN), textures: Some(7.0), wood: Some("mahogany".into()), gloss: Some(f32::NAN), ..plain() };
    let w = RoomState::new(Some(&Prefs { piano_room: Some(wild), ..Prefs::default() }), Default::default());
    assert_eq!((w.lines, w.textures, w.wood.clone(), w.gloss), (super::LINES, 1.0, None, super::GLOSS));
}

#[test]
fn the_wood_and_gloss_answer_only_while_the_textures_show_and_the_sliders_keep_the_rest() {
    use crate::ui::range::RangeInput;
    let mut a = entered();
    let _ = a.update(Message::Room(RoomMsg::Gloss(RangeInput::Drag(0, -0.5))));
    let _ = a.update(Message::Room(RoomMsg::ColourOpen(RoomColour::Wood)));
    assert_eq!((a.room.gloss, a.room.colour_open), (super::GLOSS, None), "inert without textures");
    let candles = a.room.candle_at;
    let _ = a.update(Message::Room(RoomMsg::Textures(RangeInput::Drag(0, 0.6))));
    let _ = a.update(Message::Room(RoomMsg::Lines(RangeInput::Drag(0, -0.25))));
    assert!((a.room.textures - 0.6).abs() < 1e-6 && (a.room.lines - 0.75).abs() < 1e-6);
    let _ = a.update(Message::Room(RoomMsg::Gloss(RangeInput::Drag(0, -0.5))));
    assert!((a.room.gloss - (super::GLOSS - 0.5)).abs() < 1e-6);
    let _ = a.update(Message::Room(RoomMsg::ColourOpen(RoomColour::Wood)));
    assert_eq!(a.room.colour_open, Some(RoomColour::Wood));
    let _ = a.update(Message::Room(RoomMsg::Textures(RangeInput::Reset(0))));
    assert_eq!((a.room.textures, a.room.colour_open), (super::TEXTURES, None), "the wood's picker closes with the textures gone");
    assert_eq!(a.room.candle_at, candles);
    let s = a.room_scene();
    assert_eq!((s.lines, s.textures), (0.75, 0.0));
    let _ = a.view();
}

#[test]
fn the_hatching_switches_toggle_and_round_trip_through_the_prefs() {
    let mut a = entered();
    assert!(!a.room.hatch_piano && !a.room.hatch_floor, "off at first");
    let _ = a.update(Message::Room(RoomMsg::HatchPiano(true)));
    let _ = a.update(Message::Room(RoomMsg::HatchPiano(false)));
    let _ = a.update(Message::Room(RoomMsg::HatchFloor(true)));
    assert!(a.room.hatch_piano && a.room.hatch_floor, "a press toggles, the release does nothing");
    let s = a.room_scene();
    assert!(s.hatch_piano && s.hatch_floor);
    let json = serde_json::to_string(&Prefs { piano_room: Some(a.room.prefs()), ..Prefs::default() }).unwrap();
    let back: Prefs = serde_json::from_str(&json).unwrap();
    let b = RoomState::new(Some(&back), Default::default());
    assert!(b.hatch_piano && b.hatch_floor);
    let off = serde_json::to_string(&RoomState::new(None, Default::default()).prefs()).unwrap();
    assert!(!off.contains("hatch"), "off writes nothing: {off}");
    let _ = a.view();
}

#[test]
fn the_roll_mod_and_the_panes_settings_round_trip_and_answer_only_while_holographic() {
    use super::Slider;
    use crate::model::note_colour::System;
    use crate::ui::range::RangeInput;
    use crate::ui::room3d::RollMod;
    let mut a = entered();
    assert_eq!(a.room.roll_mod, RollMod::Off, "off at first");
    // Not holographic: its sliders, colours and colour switch are inert.
    let before = a.room.holo;
    let _ = a.update(Message::Room(RoomMsg::Holo(Slider::Holo(6), RangeInput::Drag(0, 0.2))));
    let _ = a.update(Message::Room(RoomMsg::NoteScale(Some(System::Newton))));
    let _ = a.update(Message::Room(RoomMsg::ColourOpen(RoomColour::Pane)));
    let _ = a.update(Message::Room(RoomMsg::HoloToward(true)));
    let _ = a.update(Message::Room(RoomMsg::HoloExtension(true)));
    assert_eq!((a.room.holo, a.room.note_scale, a.room.colour_open), (before, None, None));
    assert!(!a.room.holo_toward && !a.room.holo_extension, "inert while not holographic");
    assert!(!Slider::Holo(0).enabled(&a.room) && !a.room.colour_enabled(RoomColour::Note, a.look.prefs.mode));
    let _ = a.view();
    let _ = a.update(Message::Room(RoomMsg::RollMod(RollMod::Holographic)));
    assert_eq!(a.room.travel_half(), crate::ui::room3d::holo::Half::Back, "the notes move away through the piano at first");
    let _ = a.update(Message::Room(RoomMsg::HoloToward(true)));
    let _ = a.update(Message::Room(RoomMsg::HoloExtension(true)));
    assert_eq!(a.room.travel_half(), crate::ui::room3d::holo::Half::Front);
    for i in 0..8 {
        let _ = a.update(Message::Room(RoomMsg::Holo(Slider::Holo(i), RangeInput::Drag(0, 0.05))));
        let _ = a.update(Message::Room(RoomMsg::Holo(Slider::Holo(i), RangeInput::End(0))));
    }
    let mode = a.look.prefs.mode;
    a.room.set_colour(RoomColour::Pane, mode, Some(iced::Color::from_rgb8(0x20, 0xc0, 0xff)));
    a.room.set_colour(RoomColour::Note, mode, Some(iced::Color::from_rgb8(0xff, 0x80, 0x10)));
    let _ = a.update(Message::Room(RoomMsg::NoteScale(Some(System::Scriabin))));
    assert!(!a.room.colour_enabled(RoomColour::Note, a.look.prefs.mode), "the fixed colour rests while a system colours the notes");
    let _ = a.view();
    let json = serde_json::to_string(&Prefs { piano_room: Some(a.room.prefs()), ..Prefs::default() }).unwrap();
    let back: Prefs = serde_json::from_str(&json).unwrap();
    let b = RoomState::new(Some(&back), Default::default());
    assert_eq!(b.roll_mod, RollMod::Holographic);
    assert_eq!(b.holo, a.room.holo);
    assert!(b.holo_toward && b.holo_extension && b.holo[7] != super::HOLO[7].1, "the switches and the tail kept");
    assert_eq!((b.holo_colour.as_deref(), b.note_colour.as_deref(), b.note_scale), (Some("#20c0ff"), Some("#ff8010"), Some(System::Scriabin)));
    let defaults = serde_json::to_string(&RoomState::new(None, Default::default()).prefs()).unwrap();
    assert!(!defaults.contains("roll_mod") && !defaults.contains("holo") && !defaults.contains("note_"), "the defaults write nothing: {defaults}");
    // Prefs from before the switches and the tail read as their defaults.
    let old: Prefs = serde_json::from_str(r#"{"piano_room":{"candles":[0.5,0.5],"roll_h":120.0,"roll_mod":"holographic","holo":[0.3,0.5,0.8,0.5,0.3,0.5,0.6]}}"#).unwrap();
    let o = RoomState::new(Some(&old), Default::default());
    assert!(!o.holo_toward && !o.holo_extension && (o.holo[6] - 0.6).abs() < 1e-6 && (o.holo[7] - super::HOLO[7].1).abs() < 1e-6);
    // Mechanical round-trips too; a stored name it does not know reads as off.
    let _ = a.update(Message::Room(RoomMsg::RollMod(RollMod::Mechanical)));
    let back: Prefs = serde_json::from_str(&serde_json::to_string(&Prefs { piano_room: Some(a.room.prefs()), ..Prefs::default() }).unwrap()).unwrap();
    assert_eq!(RoomState::new(Some(&back), Default::default()).roll_mod, RollMod::Mechanical);
    let mut odd = a.room.prefs();
    odd.roll_mod = Some("sideways".into());
    assert_eq!(RoomState::new(Some(&Prefs { piano_room: Some(odd), ..Prefs::default() }), Default::default()).roll_mod, RollMod::Off);
}

#[test]
fn the_holographic_notes_sit_in_their_keys_lanes_coloured_by_the_fixed_colour_or_the_scale() {
    use crate::ui::room3d::{RollMod, holo};
    let mut a = entered();
    a.room.roll_mod = RollMod::Holographic;
    a.room.pane.on(61, 90, a.room.time - 1.0);
    a.room.pane.on(60, 90, a.room.time - 0.5);
    let m = a.room_marks();
    assert_eq!((m.mode, m.holo.notes, m.holo.lines), (RollMod::Holographic, 2, 0), "no file: no bar or beat lines");
    let notes: Vec<[f32; 4]> = m.marks[holo::LINE_VECS..].chunks(3).map(|c| c[0]).collect();
    let c4 = notes.iter().find(|k| (k[0] - holo::lane_x(60)).abs() < 1e-6).expect("C4 in its lane");
    let cs = notes.iter().find(|k| (k[0] - holo::lane_x(61)).abs() < 1e-6).expect("C#4 in its lane");
    assert!(c4[3] > 0.0 && cs[3] < 0.0, "white and black keys told apart");
    // Colours packed exactly; by scale, the root's pitch class takes the system's first colour.
    let c = a.room.note_rgb(60, a.look.prefs.mode);
    let q = |v: f32| (v * 255.0).round();
    assert_eq!(c4[3], q(c.r) * 65536.0 + q(c.g) * 256.0 + q(c.b) + 1.0);
    a.room.note_scale = Some(crate::model::note_colour::System::Fifths);
    a.room.root = 2;
    let d = a.room.note_rgb(62, a.look.prefs.mode);
    let [r, g, b] = crate::model::note_colour::System::Fifths.rgb(0);
    assert!((d.r - r).abs() < 1e-6 && (d.g - g).abs() < 1e-6 && (d.b - b).abs() < 1e-6, "D as the tonic in D");
}

#[test]
fn a_files_bars_and_beats_cross_the_pane_and_its_notes_come_on_the_extension() {
    use crate::ui::room3d::{RollMod, holo};
    let mut a = entered();
    a.room.roll_mod = RollMod::Holographic;
    assert!(a.look_room("piano-room:file"));
    let m = a.room_marks();
    assert!(m.holo.lines > 0, "a file: its bars and beats");
    let incoming = |m: &crate::ui::room3d::Marks| m.marks[holo::LINE_VECS..].chunks(3).filter(|c| c[1][0] > 0.0).count();
    assert_eq!(incoming(&m), 0, "without the extension nothing comes on the front half");
    assert!(m.marks[holo::LINE_VECS..].chunks(3).any(|c| c[2][1] > 0.5), "the felt lit over the keys sounding");
    a.room.holo_extension = true;
    let e = a.room_marks();
    assert!(incoming(&e) > 0, "with it, the file's notes come toward the keys on the front half");
    a.room_stop_file();
    assert_eq!(a.room_marks().holo.lines, 0, "the file gone: no lines");
}

#[test]
fn the_background_gradient_round_trips_per_theme_mode_and_its_second_colour_answers_only_with_it() {
    use crate::ui::room3d::Gradient;
    let mut a = entered();
    let mode = a.look.prefs.mode;
    assert_eq!(a.room.gradient(mode), Gradient::Plain, "plain at first");
    assert!(!a.room.colour_enabled(RoomColour::Background2, mode));
    let _ = a.update(Message::Room(RoomMsg::ColourOpen(RoomColour::Background2)));
    assert_eq!(a.room.colour_open, None, "inert while plain");
    // Its default: a shade of the background (lighter in the dark).
    let (bg, bg2) = (a.room.colour(RoomColour::Background, mode).0, a.room.colour(RoomColour::Background2, mode).0);
    assert!(crate::ui::theme::luminance(bg2) != crate::ui::theme::luminance(bg));
    let _ = a.update(Message::Room(RoomMsg::Gradient(Gradient::Circular)));
    a.room.set_colour(RoomColour::Background2, mode, Some(iced::Color::from_rgb8(0x10, 0x20, 0x40)));
    let s = a.room_scene();
    assert_eq!(s.gradient, Gradient::Circular);
    let _ = a.view();
    let json = serde_json::to_string(&Prefs { piano_room: Some(a.room.prefs()), ..Prefs::default() }).unwrap();
    let back: Prefs = serde_json::from_str(&json).unwrap();
    let b = RoomState::new(Some(&back), Default::default());
    assert_eq!(b.gradient(mode), Gradient::Circular);
    let other = match mode {
        crate::model::theme::Mode::Dark => crate::model::theme::Mode::Light,
        crate::model::theme::Mode::Light => crate::model::theme::Mode::Dark,
    };
    assert_eq!(b.gradient(other), Gradient::Plain, "kept per theme mode");
    assert_eq!(crate::ui::palette::hex(b.colour(RoomColour::Background2, mode).0), "#102040");
    let _ = a.update(Message::Room(RoomMsg::Gradient(Gradient::Plain)));
    assert!(!serde_json::to_string(&a.room.prefs()).unwrap().contains("gradient"));
}

#[test]
fn the_gradient_runs_from_the_first_colour_to_the_second() {
    use crate::ui::room3d::Gradient;
    let size = [800.0, 600.0];
    assert_eq!(Gradient::Plain.at([400.0, 600.0], size), 0.0);
    let h = Gradient::Horizontal;
    assert_eq!((h.at([10.0, 0.0], size), h.at([700.0, 300.0], size), h.at([0.0, 600.0], size)), (0.0, 0.5, 1.0));
    let c = Gradient::Circular;
    assert_eq!(c.at([400.0, 300.0], size), 0.0, "the window's middle: the first colour");
    assert!((c.at([0.0, 0.0], size) - 1.0).abs() < 1e-6 && (c.at([800.0, 600.0], size) - 1.0).abs() < 1e-6, "the corners: the second");
    assert!((c.at([400.0 + 200.0, 300.0 + 150.0], size) - 0.5).abs() < 1e-6, "halfway out: half");
}

fn dropped(a: &mut Tangents) -> crate::tempdir::TempDir {
    let dir = crate::tempdir::TempDir::new("tangents-room-scrub");
    let path = dir.join("tune.mid");
    std::fs::write(&path, super::midi_play::test_file()).unwrap();
    let _ = a.update(Message::Audio(AudioMsg::Dropped(path)));
    dir
}

fn roll(a: &mut Tangents, i: super::roll::RollInput, now: Instant) {
    a.room_roll(i, now);
}

/// The velocities struck on the room's port in the last `secs` (pitch, velocity).
fn struck(a: &Tangents, secs: u64) -> Vec<(u8, u8)> {
    a.room.sound.as_ref().map(|s| s.audition.held().struck(Instant::now(), Duration::from_secs(secs), |_, _| true).into_iter().map(|x| (x.0, x.1)).collect()).unwrap_or_default()
}

#[test]
fn dragging_the_roll_scrubs_a_file_its_crossed_notes_sound_damped_and_it_plays_on_after() {
    use super::roll::RollInput::{Grab, Let, Move};
    let mut a = entered();
    let _dir = dropped(&mut a);
    let t0 = Instant::now();
    roll(&mut a, Grab(500.0), t0);
    let f = a.room.file.as_ref().unwrap();
    assert!(f.paused(), "a grab pauses the file");
    let from = f.position();
    assert!(a.room.shows_file());
    // The file's first note (64) is at 0.25 s: dragged left a second's worth, time moves on
    // over it, and it sounds at half its velocity (90 → 45).
    let zoom = f64::from(a.room.zoom);
    roll(&mut a, Move(500.0 - zoom as f32), t0 + Duration::from_millis(100));
    let at = a.room.file.as_ref().unwrap().position();
    assert!((at - (from + 1.0)).abs() < 1e-6, "{from} → {at}");
    assert!(held(&a).contains(&64), "the note crossed sounds: {:?}", held(&a));
    assert!(struck(&a, 2).contains(&(64, 45)), "damped to half: {:?}", struck(&a, 2));
    // Back over it: struck again at its start crossing, going backwards.
    roll(&mut a, Move(500.0), t0 + Duration::from_millis(200));
    assert!((a.room.file.as_ref().unwrap().position() - from).abs() < 1e-6);
    // Never before the start nor past the end.
    roll(&mut a, Move(500.0 + 1000.0 * zoom as f32), t0 + Duration::from_millis(300));
    assert_eq!(a.room.file.as_ref().unwrap().position(), 0.0);
    roll(&mut a, Let(500.0), t0 + Duration::from_millis(900));
    assert!(!a.room.glide.moving(), "held still before letting go: no glide");
    // It was playing when grabbed: it plays on (see `sync`); paused again here.
    assert!(!a.room.file.as_ref().unwrap().paused(), "let go: it plays on");
    a.room.file.as_ref().unwrap().set_paused(true);
    // Scrubbed notes let go once their time is up (at most 4 s), and the file stays paused.
    let mut t = t0 + Duration::from_secs(1);
    for _ in 0..300 {
        t += Duration::from_millis(20);
        a.room_tick(t);
    }
    assert!(a.room.file.as_ref().unwrap().paused(), "it stays paused");
    assert!(held(&a).is_empty(), "every scrubbed note let go: {:?}", held(&a));
    // The damper at 100 %: the velocity as written.
    a.room.scrub_vel = 1.0;
    let t1 = t + Duration::from_secs(1);
    roll(&mut a, Grab(500.0), t1);
    roll(&mut a, Move(500.0 - zoom as f32), t1 + Duration::from_millis(50));
    assert!(struck(&a, 1).contains(&(64, 90)), "{:?}", struck(&a, 1));
}

#[test]
fn a_flick_glides_far_over_what_was_played_stops_and_the_room_goes_idle() {
    use super::roll::RollInput::{Grab, Let, Move};
    let mut a = entered();
    let t0 = Instant::now();
    a.room_tick(t0);
    // A minute of notes played, one a second.
    a.room.time = 60.0;
    for k in 0..60 {
        a.room.roll.strike(48 + (k % 24) as u8, 100, f64::from(k));
        a.room.roll.off(48 + (k % 24) as u8, f64::from(k) + 0.4);
    }
    a.room.since = t0.checked_sub(Duration::from_secs(60));
    assert_eq!(a.room.head(), 60.0, "following now");
    // Flicked right: 40 points in 32 ms, back in time; let go at once.
    roll(&mut a, Grab(600.0), t0);
    for i in 1..=4u32 {
        roll(&mut a, Move(600.0 + 10.0 * i as f32), t0 + Duration::from_millis(8 * u64::from(i)));
    }
    let let_at = t0 + Duration::from_millis(32);
    roll(&mut a, Let(640.0), let_at);
    assert!(a.room.glide.v < 0.0, "gliding back: {}", a.room.glide.v);
    let after_drag = a.room.head();
    let mut t = let_at;
    let mut n = 0;
    let mut sounded = false;
    while a.room.glide.moving() && n < 2000 {
        t += Duration::from_millis(16);
        a.room_tick(t);
        sounded |= !held(&a).is_empty();
        n += 1;
    }
    let went = after_drag - a.room.head();
    assert!(went * f64::from(a.room.zoom) > 900.0, "a small flick goes far: {:.0} pt", went * f64::from(a.room.zoom));
    assert!(sounded, "the notes crossed on the way sounded");
    // Caught by a press, at once.
    a.room.glide = super::timeline::Glide { v: -5.0 };
    roll(&mut a, Grab(300.0), t);
    assert!(!a.room.glide.moving());
    roll(&mut a, Let(300.0), t + Duration::from_millis(300));
    // At rest, the scrubbed notes let go: no frames wanted.
    for _ in 0..300 {
        t += Duration::from_millis(20);
        a.room_tick(t);
    }
    assert!(a.room.view.is_some(), "left where it was let go");
    assert!(!a.room.roll_moving(a.room_roll_w()), "idle at rest");
    // Flicked to the right end, it follows now again.
    roll(&mut a, Grab(300.0), t);
    roll(&mut a, Move(-100_000.0), t + Duration::from_millis(20));
    roll(&mut a, Let(-100_000.0), t + Duration::from_millis(400));
    assert_eq!(a.room.view, None, "brought up to now: following");
}

#[test]
fn the_playhead_drags_anywhere_across_and_is_kept() {
    use super::roll::RollInput::{Head, HeadDone};
    let mut a = entered();
    assert_eq!(a.room.playhead, super::timeline::PLAYHEAD, "the middle at first");
    roll(&mut a, Head(0.3), Instant::now());
    roll(&mut a, HeadDone, Instant::now());
    assert_eq!(a.room.playhead, 0.3);
    let back: Prefs = serde_json::from_str(&serde_json::to_string(&Prefs { piano_room: Some(a.room.prefs()), ..Prefs::default() }).unwrap()).unwrap();
    assert_eq!(RoomState::new(Some(&back), Default::default()).playhead, 0.3);
    // The playhead's grab zone wins over the pane's.
    use iced::widget::canvas::Program as _;
    let view = super::roll::RollView {
        lane: None,
        notes: Vec::new(),
        head: 0.0,
        zoom: 60.0,
        playhead: 0.5,
        lo: 50.0,
        hi: 70.0,
        accent: iced::Color::WHITE,
        ink: iced::Color::WHITE,
        grid: Vec::new(),
        band: None,
        strip: false,
        gaps: Vec::new(),
        colours: None,
    };
    let bounds = iced::Rectangle::new(iced::Point::new(0.0, 500.0), iced::Size::new(800.0, 120.0));
    let press = iced::widget::canvas::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    let mut st = super::roll::RollState::default();
    let on_head = view.update(&mut st, &press, bounds, iced::mouse::Cursor::Available(iced::Point::new(403.0, 560.0)));
    assert!(format!("{on_head:?}").contains("Head("), "{on_head:?}");
    let mut st = super::roll::RollState::default();
    let on_pane = view.update(&mut st, &press, bounds, iced::mouse::Cursor::Available(iced::Point::new(420.0, 560.0)));
    assert!(format!("{on_pane:?}").contains("Grab("), "{on_pane:?}");
    assert_eq!(view.mouse_interaction(&st, bounds, iced::mouse::Cursor::Available(iced::Point::new(100.0, 560.0))), iced::mouse::Interaction::ResizingHorizontally);
}

#[test]
fn the_roll_zooms_by_wheel_slider_and_fit_and_the_plain_wheel_scrubs() {
    use super::roll::RollInput::Wheel;
    let mut a = entered();
    a.view.window_w = 960.0;
    let _dir = dropped(&mut a);
    a.room.file.as_ref().unwrap().set_paused(true);
    a.room.file.as_ref().unwrap().seek(1.0);
    let z = a.room.zoom;
    roll(&mut a, Wheel { dx: 0.0, dy: 40.0, zoom: true }, Instant::now());
    assert!(a.room.zoom > z, "⌘ + wheel up: closer");
    assert!((a.room.head() - 1.0).abs() < 1e-9, "zoomed round the playhead: it stays");
    let _ = a.update(Message::Room(RoomMsg::RollZoom(0.0)));
    assert_eq!(a.room.zoom, super::timeline::ZOOM_MIN);
    let _ = a.update(Message::Room(RoomMsg::RollZoom(1.0)));
    let _ = a.update(Message::Room(RoomMsg::RollZoomDone));
    let _ = a.update(Message::Room(RoomMsg::RollFit));
    let w = a.room_roll_w();
    let (from, to) = super::timeline::window(a.room.head(), a.room.zoom, a.room.playhead, w);
    let len = a.room.timed.as_ref().unwrap().length();
    assert!(from <= 0.0 && to >= len, "fit: the whole file shows ({from} … {to}, {len})");
    let back: Prefs = serde_json::from_str(&serde_json::to_string(&Prefs { piano_room: Some(a.room.prefs()), ..Prefs::default() }).unwrap()).unwrap();
    assert_eq!(RoomState::new(Some(&back), Default::default()).zoom, a.room.zoom, "kept");
    // The plain wheel moves time.
    let at = a.room.head();
    roll(&mut a, Wheel { dx: -f32::from(u8::try_from(30).unwrap()), dy: 0.0, zoom: false }, Instant::now());
    assert!(a.room.head() > at, "swiped: on in time");
}

#[test]
fn dense_crossings_sound_at_most_32_scrubbed_notes() {
    use super::roll::RollInput::{Grab, Move};
    let mut a = entered();
    let t0 = Instant::now();
    a.room_tick(t0);
    a.room.time = 10.0;
    a.room.since = t0.checked_sub(Duration::from_secs(10));
    for p in 30..90u8 {
        a.room.roll.strike(p, 80, 5.0);
        a.room.roll.off(p, 6.0);
    }
    roll(&mut a, Grab(400.0), t0);
    let z = a.room.zoom;
    roll(&mut a, Move(400.0 + 6.0 * z), t0 + Duration::from_millis(50));
    assert!(a.room.head() < 5.0, "{}", a.room.head());
    assert_eq!(held(&a).len(), super::timeline::SCRUB_VOICES, "capped");
}

#[test]
fn the_midi_speed_plays_a_file_faster_or_slower_without_hanging_notes_and_is_kept() {
    let mut a = entered();
    // 800 %: the whole file (2.75 s written) in well under a second, every note let go.
    let _ = a.update(Message::Room(RoomMsg::MidiSpeed(crate::ui::range::RangeInput::Drag(0, 1.0))));
    assert!((a.room.speed() - 8.0).abs() < 1e-9);
    let _dir = dropped(&mut a);
    let start = Instant::now();
    while !a.room.file.as_ref().is_none_or(super::FilePlay::done) && start.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(start.elapsed() < Duration::from_millis(1200), "fast: {:?}", start.elapsed());
    std::thread::sleep(Duration::from_millis(20));
    assert!(held(&a).is_empty(), "nothing hangs");
    // 10 %: slow, and stopping lets go.
    let _ = a.update(Message::Room(RoomMsg::MidiSpeed(crate::ui::range::RangeInput::Drag(0, -1.0))));
    assert!((a.room.speed() - 0.1).abs() < 1e-9);
    let _dir = dropped(&mut a);
    std::thread::sleep(Duration::from_millis(150));
    let p = a.room.file.as_ref().unwrap().position();
    assert!(p > 0.0 && p < 0.05, "a tenth of the time: {p}");
    // Speed changed while playing: on from where it is.
    let _ = a.update(Message::Room(RoomMsg::MidiSpeed(crate::ui::range::RangeInput::Reset(0))));
    assert!(a.room.file.as_ref().unwrap().position() >= p);
    // The tempo switched while playing: the same place in the music.
    let _ = a.update(Message::Room(RoomMsg::MidiFixed(true)));
    assert!(a.room.midi_fixed && a.room.file.is_some());
    let _ = a.update(named(keyboard::key::Named::Escape));
    assert!(held(&a).is_empty());
    let back: Prefs = serde_json::from_str(&serde_json::to_string(&Prefs { piano_room: Some(a.room.prefs()), ..Prefs::default() }).unwrap()).unwrap();
    let b = RoomState::new(Some(&back), Default::default());
    assert!(b.midi_fixed && (b.speed() - 1.0).abs() < 1e-9);
    let defaults = serde_json::to_string(&RoomState::new(None, Default::default()).prefs()).unwrap();
    assert!(!defaults.contains("midi_"), "{defaults}");
}

// ---- the panel: the card, the drawers, the sections; input › file and › code ----------------

#[test]
fn the_panel_is_a_card_at_first_expands_and_what_it_is_is_kept() {
    use super::place::{PanelMsg, Source};
    use crate::ui::section_tabs::Rest;
    let card = |a: &mut Tangents, m: PanelMsg| {
        let _ = a.update(Message::Room(RoomMsg::Card(m)));
    };
    let mut a = entered();
    a.view.window_w = 1440.0;
    a.view.window_h = 900.0;
    assert!(!a.room.panel.expanded && a.room.panel.drawer.is_none(), "a card at first");
    let _ = a.room_panel();
    // Each source's drawer, one at a time; again: closed.
    for s in Source::ALL {
        card(&mut a, PanelMsg::Drawer(s));
        assert_eq!(a.room.panel.drawer, Some(s));
        let _ = a.room_panel();
    }
    card(&mut a, PanelMsg::Drawer(Source::Captures));
    assert_eq!(a.room.panel.drawer, None);
    // Expanded on each rest of the switch, the holographic roll's rows too.
    card(&mut a, PanelMsg::Expand);
    assert!(a.room.panel.expanded);
    for rest in [Rest::Right, Rest::Middle, Rest::Left] {
        card(&mut a, PanelMsg::Section(rest));
        assert_eq!(a.room.panel.rest, rest);
        let _ = a.room_panel();
    }
    let _ = a.update(Message::Room(RoomMsg::RollMod(crate::ui::room3d::RollMod::Holographic)));
    card(&mut a, PanelMsg::Section(Rest::Middle));
    let _ = a.room_panel();
    // The name: open on sound.
    card(&mut a, PanelMsg::Section(Rest::Right));
    card(&mut a, PanelMsg::Expand);
    card(&mut a, PanelMsg::Name);
    assert!(a.room.panel.expanded && a.room.panel.rest == Rest::Left);
    card(&mut a, PanelMsg::Section(Rest::Middle));
    card(&mut a, PanelMsg::Drawer(Source::File));
    let back: Prefs = serde_json::from_str(&serde_json::to_string(&Prefs { piano_room: Some(a.room.prefs()), ..Prefs::default() }).unwrap()).unwrap();
    let b = RoomState::new(Some(&back), Default::default());
    assert_eq!((b.panel.expanded, b.panel.rest, b.panel.drawer), (true, Rest::Middle, Some(Source::File)), "kept");
    let defaults = serde_json::to_string(&RoomState::new(None, Default::default()).prefs()).unwrap();
    assert!(!defaults.contains("panel") && !defaults.contains("folds") && !defaults.contains("code"), "{defaults}");
    // The folds kept before are read and let be.
    let old: PianoRoomPrefs = serde_json::from_str(r#"{"candles":[0.0,0.0],"roll_h":120.0,"folds":["input","sound.time"]}"#).unwrap();
    assert_eq!(old.panel, None);
}

/// The panel's source, function by function: (name, body).
fn panel_fns() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in include_str!("panel.rs").lines() {
        let t = line.trim_start();
        let t = t.strip_prefix("pub(super) ").or_else(|| t.strip_prefix("pub ")).unwrap_or(t);
        if let Some(rest) = t.strip_prefix("fn ") {
            let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            out.push((name, String::new()));
        } else if let Some(last) = out.last_mut() {
            last.1.push_str(line);
            last.1.push('\n');
        }
    }
    out
}

/// Whether `text` sends `RoomMsg::<msg>` (the name whole).
fn sends(text: &str, msg: &str) -> bool {
    let pat = format!("RoomMsg::{msg}");
    text.match_indices(&pat).any(|(i, _)| !text[i + pat.len()..].starts_with(|c: char| c.is_alphanumeric()))
}

/// Whether `text` sends `msg` itself or through the panel's functions it calls.
fn reaches(fns: &[(String, String)], text: &str, msg: &str, depth: u8) -> bool {
    sends(text, msg) || (depth > 0 && fns.iter().any(|(name, body)| text.contains(&format!("self.{name}(")) && reaches(fns, body, msg, depth - 1)))
}

/// No control is lost (the proposal's table): each of the old panel's controls is in its new
/// place: the card (H), a source's drawer (its arm of `room_drawer`), sound (S) or look & feel
/// (L), sending its message itself or through the helpers it calls; the panel shows them all.
#[test]
fn every_control_is_reachable_in_its_new_place() {
    let fns = panel_fns();
    let body = |name: &str| fns.iter().find(|f| f.0 == name).unwrap_or_else(|| panic!("no {name}")).1.clone();
    let drawer = body("room_drawer");
    let arm = |s: &str| {
        let line = drawer.lines().find(|l| l.trim_start().starts_with(&format!("Source::{s} =>"))).unwrap_or_else(|| panic!("no arm for {s}"));
        line.to_string()
    };
    let want: Vec<(String, &[&str])> = vec![
        (body("room_card"), &["Root", "Scale", "SnapLive", "Bpm", "Meter", "Metronome", "Card"]),
        (arm("MidiIn"), &["Input"]),
        (arm("File"), &["FileChoose", "FilePlay", "FileStop", "MidiSpeed", "MidiFixed", "SnapFile", "ScrubVel", "Find"]),
        (arm("Code"), &["CodeEdit", "CodePlay", "CodeBpm"]),
        (arm("Captures"), &["Capture", "CaptureLoad", "CaptureReveal"]),
        (body("room_sound"), &["ClickLevel", "Found"]),
        (
            body("room_look"),
            &[
                "Floor", "HatchFloor", "Candles", "CandlesShown", "Gradient", "Lines", "Textures", "Gloss", "HatchPiano", "RollMod", "RollColours", "Holo", "NoteScale",
                "HoloToward", "HoloExtension", "ColourOpen", "ColourPick", "ColourReset",
            ],
        ),
    ];
    let mut n = 0;
    for (text, msgs) in &want {
        for m in *msgs {
            assert!(reaches(&fns, text, m, 4), "{m} is not in its place");
            n += 1;
        }
    }
    assert_eq!(n, 42);
    // The level: the channel's fader, a bound control, in the card.
    assert!(body("room_card").contains("self.room_level(") && body("room_level").contains("bound_range(") && body("room_level").contains("MixMsg::Volume"));
    // The sound's: the inspector's own controls, their messages handled on the room's document.
    for builder in ["room_instrument", "room_tone", "room_effects"] {
        assert!(body("room_sound").contains(&format!("self.{builder}(")), "sound builds {builder}");
        let b = body(builder);
        assert!(b.contains("inner(") && b.contains("room_scope()"), "{builder} is scoped and wrapped");
    }
    assert!(sends(&body("inner"), "Inner"));
    // The panel shows the card, the drawer, the switch and both sections; no fold rows left.
    let panel = body("room_panel");
    for part in ["room_card", "room_drawer", "room_tabs", "room_sound", "room_look"] {
        assert!(panel.contains(&format!("self.{part}(")), "{part}");
    }
    assert!(!include_str!("panel.rs").contains("disclosure"), "no fold rows");
}

fn file_at(a: &mut Tangents) -> crate::tempdir::TempDir {
    let dir = crate::tempdir::TempDir::new("tangents-room-file-controls");
    let path = dir.join("Tune.mid");
    std::fs::write(&path, super::midi_play::test_file()).unwrap();
    let _ = a.update(Message::Room(RoomMsg::FileChosen(Some(path))));
    dir
}

#[test]
fn input_file_plays_pauses_and_stops_from_its_buttons() {
    let mut a = entered();
    let _ = a.update(Message::Room(RoomMsg::FilePlay));
    assert!(a.room.file.is_none(), "no file: nothing to play");
    let _dir = file_at(&mut a);
    assert_eq!(a.room.file_name.as_deref(), Some("tune.mid"));
    assert!(a.room.file.as_ref().is_some_and(|f| !f.paused()), "chosen: it plays");
    let _ = a.update(Message::Room(RoomMsg::FilePlay));
    assert!(a.room.file.as_ref().is_some_and(super::FilePlay::paused), "pause");
    let _ = a.update(Message::Room(RoomMsg::FilePlay));
    assert!(a.room.file.as_ref().is_some_and(|f| !f.paused()), "plays on");
    // Speed and tempo still answer.
    let _ = a.update(Message::Room(RoomMsg::MidiSpeed(crate::ui::range::RangeInput::Drag(0, 0.25))));
    assert!(a.room.speed() > 1.5);
    let _ = a.update(Message::Room(RoomMsg::MidiFixed(true)));
    assert!(a.room.midi_fixed && a.room.file.is_some());
    let _ = a.update(Message::Room(RoomMsg::FileStop));
    assert!(a.room.file.is_none() && held(&a).is_empty(), "stopped, silent");
    assert!(a.room.open);
    // Play again: from the start.
    let _ = a.update(Message::Room(RoomMsg::FilePlay));
    assert!(a.room.file.as_ref().is_some_and(|f| f.position() < 0.2));
    let _ = a.update(Message::Room(RoomMsg::FileStop));
}

/// Types `text` over the code editor's.
fn code(a: &mut Tangents, text: &str) {
    use iced::widget::text_editor::{Action, Edit};
    let _ = a.update(Message::Room(RoomMsg::CodeEdit(Action::SelectAll)));
    let _ = a.update(Message::Room(RoomMsg::CodeEdit(Action::Edit(Edit::Paste(std::sync::Arc::new(text.to_string()))))));
}

/// The pitches heard, in the order they come, for up to `secs` (until `n` are heard).
fn heard_in_order(a: &Tangents, n: usize, secs: f32) -> Vec<(u8, f32)> {
    let start = Instant::now();
    let mut order: Vec<(u8, f32)> = Vec::new();
    let mut last: Vec<u8> = Vec::new();
    while start.elapsed().as_secs_f32() < secs && order.len() < n {
        let now = held(a);
        for p in now.iter().filter(|p| !last.contains(p)) {
            order.push((*p, start.elapsed().as_secs_f32()));
        }
        last = now;
        std::thread::sleep(Duration::from_millis(1));
    }
    order
}

#[test]
fn the_code_plays_its_pattern_on_the_piano_and_pausing_lets_go() {
    let mut a = entered();
    // 240 bpm: a cycle a second; c4 e4 g4 a third of a second each.
    let _ = a.update(Message::Room(RoomMsg::CodeBpm("240".into())));
    code(&mut a, "c4 e4 g4");
    assert!(a.room.code.error.is_none());
    let _ = a.update(Message::Room(RoomMsg::CodePlay));
    assert!(a.room.code.play.is_some() && a.room.playing_back());
    let order = heard_in_order(&a, 3, 2.0);
    assert_eq!(order.iter().map(|o| o.0).collect::<Vec<_>>(), vec![60, 64, 67], "{order:?}");
    let gap = order[2].1 - order[1].1;
    assert!((0.25..0.45).contains(&gap), "a third of a second apart: {order:?}");
    // A wrong text shows, and the pattern plays on.
    code(&mut a, "c4 [");
    assert!(a.room.code.error.is_some());
    let _ = a.room_code();
    assert!(a.room.code.play.is_some());
    let again = heard_in_order(&a, 1, 1.5);
    assert!(!again.is_empty(), "it plays on");
    // Pause: its notes let go; escape (nothing else playing) pauses it before leaving.
    let _ = a.update(Message::Room(RoomMsg::CodePlay));
    assert!(a.room.code.play.is_none());
    assert!(held(&a).is_empty(), "nothing hangs: {:?}", held(&a));
    let _ = a.update(Message::Room(RoomMsg::CodePlay));
    let _ = a.update(named(keyboard::key::Named::Escape));
    assert!(a.room.code.play.is_none() && a.room.open, "the first escape pauses the code");
    assert!(held(&a).is_empty());
    let _ = a.update(named(keyboard::key::Named::Escape));
    assert!(!a.room.open);
}

#[test]
fn the_codes_text_and_tempo_are_kept_and_it_starts_paused() {
    let mut a = entered();
    code(&mut a, "n(\"0 2 4\")");
    let _ = a.update(Message::Room(RoomMsg::CodeBpm("96".into())));
    let _ = a.update(Message::Room(RoomMsg::CodeBpm("9999".into())));
    assert_eq!(a.room.code.bpm, 96.0, "out of bounds: not taken");
    let _ = a.update(Message::Room(RoomMsg::CodePlay));
    let back: Prefs = serde_json::from_str(&serde_json::to_string(&Prefs { piano_room: Some(a.room.prefs()), ..Prefs::default() }).unwrap()).unwrap();
    let _ = a.update(Message::Room(RoomMsg::CodePlay));
    let b = RoomState::new(Some(&back), Default::default());
    assert_eq!((b.code.text.as_str(), b.code.bpm, b.code.bpm_text.as_str()), ("n(\"0 2 4\")", 96.0, "96"));
    assert!(b.code.play.is_none() && b.code.error.is_none());
    assert_eq!(b.code.content.text().trim_end(), "n(\"0 2 4\")");
}

#[test]
fn every_input_at_once_one_note_a_pitch_until_the_last_lets_go() {
    use super::midi_play::{Event, FilePlay, Schedule};
    let mut a = entered();
    // A device holds c4.
    a.room.link.hear(2, &[0x90, 60, 90]);
    // A file holds it too (a long note).
    let s = Schedule {
        events: vec![Event { at: 0.0, kind: 0x90, d1: 60, d2: 90 }, Event { at: 60.0, kind: 0x80, d1: 60, d2: 0 }],
        beats: Vec::new(),
        source: None,
    };
    a.room.file = Some(FilePlay::start(s, a.room_out(super::sound::FROM_FILE).unwrap()));
    // And the code, its whole cycle (20 bpm: 12 s).
    let _ = a.update(Message::Room(RoomMsg::CodeBpm("20".into())));
    code(&mut a, "c4");
    let _ = a.update(Message::Room(RoomMsg::CodePlay));
    // And the hand, on the key.
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(60, 100))));
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(held(&a), vec![60], "one sounding note");
    // The file stops: the others still hold it.
    let _ = a.update(Message::Room(RoomMsg::FileStop));
    std::thread::sleep(Duration::from_millis(5));
    assert_eq!(held(&a), vec![60], "the code, the device and the hand hold it");
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Up(60))));
    a.room.link.hear(2, &[0x80, 60, 0]);
    assert_eq!(held(&a), vec![60], "the code holds it");
    // A device's other note beside the code's.
    a.room.link.hear(2, &[0x90, 64, 90]);
    assert_eq!(held(&a), vec![60, 64]);
    let _ = a.update(Message::Room(RoomMsg::CodePlay));
    assert_eq!(held(&a), vec![64], "pausing the code lets go of its own notes only");
    a.room.link.hear(2, &[0x80, 64, 0]);
    assert!(held(&a).is_empty());
}

#[test]
fn the_snap_counts_holders_per_source() {
    use super::sound::{FROM_CODE, FROM_FILE, FROM_HAND, Snap, from_device};
    let s = Snap::default();
    let srcs = [FROM_HAND, FROM_FILE, FROM_CODE, from_device(0), from_device(252)];
    assert_eq!(from_device(255), 251, "no device is the file, the code or the room's own playback");
    assert_eq!(s.on(srcs[0], 60), Some(60), "the first strikes");
    for f in &srcs[1..] {
        assert_eq!(s.on(*f, 60), None, "the others hold it");
    }
    for f in &srcs[..4] {
        assert_eq!(s.off(*f, 60), None, "still held");
    }
    assert_eq!(s.off(srcs[4], 60), Some(60), "the last lets go");
    // The code follows the files' map.
    let mut map = [0u8; 128];
    for (i, m) in map.iter_mut().enumerate() {
        *m = i as u8;
    }
    map[61] = 60;
    s.set(None, Some(map));
    assert_eq!((s.pitch(FROM_CODE, 61), s.pitch(FROM_FILE, 61), s.pitch(FROM_HAND, 61)), (60, 60, 61));
}

// ---- time & key, the metronome, bars looped ---------------------------------------------------

/// The room's player rendered for `secs`: the loudest sample in each 512-frame block.
fn room_blocks(a: &mut Tangents, secs: f64) -> Vec<f32> {
    let d = a.room.sound.as_mut().and_then(|s| s.driver.as_mut()).expect("tests drive the room's player");
    let blocks = (secs * 48_000.0 / 512.0).ceil() as usize;
    (0..blocks).map(|_| d.render(512).iter().fold(0.0f32, |m, x| m.max(x.abs()))).collect()
}

#[test]
fn time_and_key_set_the_rooms_tempo_signature_and_metronome_kept_and_heard_by_its_document() {
    use crate::app::scoped::Scoped;
    let mut a = entered();
    let _ = a.update(Message::Room(RoomMsg::Bpm("90".into())));
    let _ = a.update(Message::Room(RoomMsg::Bpm("900".into())));
    assert_eq!(a.room.code.bpm, 90.0, "the room's tempo (out of bounds: not taken)");
    assert_eq!(a.room.code_setup().bpm, 90.0, "the code plays at it");
    let _ = a.update(Message::Room(RoomMsg::Meter(Some(3), None)));
    let _ = a.update(Message::Room(RoomMsg::Meter(None, Some(8))));
    let _ = a.update(Message::Room(RoomMsg::Meter(None, Some(5))));
    assert_eq!(a.room.meter, (3, 8));
    let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
    let _ = a.update(Message::Room(RoomMsg::Metronome(false)));
    assert!(a.room.metronome && a.room_frames(), "on: its pendulum swings every frame");
    let _ = a.update(Message::Room(RoomMsg::ClickLevel(crate::ui::range::RangeInput::Drag(0, -0.2))));
    let _ = a.update(Message::Room(RoomMsg::ClickLevel(crate::ui::range::RangeInput::End(0))));
    assert!((a.room.click_level - 0.5).abs() < 1e-6);
    let s = Scoped::alt(&a.studio).expect("the room's document");
    assert_eq!((s.bpm(), s.meter()), (90.0, (3, 8)), "its document takes them");
    let json = serde_json::to_string(&a.room.prefs()).unwrap();
    assert!(!json.contains("code_bpm") && json.contains("\"bpm\""), "{json}");
    let back: Prefs = serde_json::from_str(&serde_json::to_string(&Prefs { piano_room: Some(a.room.prefs()), ..Prefs::default() }).unwrap()).unwrap();
    let b = RoomState::new(Some(&back), Default::default());
    assert_eq!((b.code.bpm, b.meter, b.metronome, b.click_level), (90.0, (3, 8), true, a.room.click_level));
    // The code's tempo kept before becomes the room's.
    let old = PianoRoomPrefs { code_bpm: Some(132.0), ..plain() };
    assert_eq!(RoomState::new(Some(&Prefs { piano_room: Some(old), ..Prefs::default() }), Default::default()).code.bpm, 132.0);
    let defaults = serde_json::to_string(&RoomState::new(None, Default::default()).prefs()).unwrap();
    assert!(!defaults.contains("bpm") && !defaults.contains("meter") && !defaults.contains("metronome") && !defaults.contains("click"), "{defaults}");
    // A file at a fixed tempo plays at the room's.
    let _ = a.update(Message::Room(RoomMsg::MidiFixed(true)));
    let _dir = dropped(&mut a);
    let beats = &a.room.timed.as_ref().unwrap().beats;
    assert!(beats.windows(2).all(|w| (w[1].0 - w[0].0 - 60.0 / 90.0).abs() < 1e-9), "every beat at 90 bpm");
    let _ = a.update(Message::Room(RoomMsg::Bpm("120".into())));
    let beats = &a.room.timed.as_ref().unwrap().beats;
    assert!(beats.windows(2).all(|w| (w[1].0 - w[0].0 - 0.5).abs() < 1e-9), "timed again at 120");
}

#[test]
fn the_metronome_clicks_on_the_rooms_player_its_bars_first_beat_accented() {
    let mut a = entered();
    assert!(room_blocks(&mut a, 0.3).iter().all(|p| *p < 1e-6), "silent at first");
    // The output's clock at the room's time 0, and each buffer heard on it from there.
    const BASE: u64 = 1_000_000_000_000;
    (a.room.out_base, a.room.out_now) = (Some(BASE), Some(BASE));
    let mut frame = 0u64;
    let mut blocks = |a: &mut Tangents, secs: f64| -> Vec<f32> {
        let d = a.room.sound.as_mut().and_then(|s| s.driver.as_mut()).expect("tests drive the room's player");
        (0..(secs * 48_000.0 / 512.0).ceil() as usize)
            .map(|_| {
                let out = d.render_at(512, BASE + frame * 1_000_000_000 / 48_000);
                frame += 512;
                out.iter().fold(0.0f32, |m, x| m.max(x.abs()))
            })
            .collect()
    };
    let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
    let b = blocks(&mut a, 2.2);
    // 120 bpm in 4/4: a click every 0.5 s (every 46.9 blocks), the first of four louder.
    let at = |beat: f64| {
        let k = (beat * 0.5 * 48_000.0 / 512.0) as usize;
        b[k.saturating_sub(1)..(k + 3).min(b.len())].iter().fold(0.0f32, |m, x| m.max(*x))
    };
    // (Each click rings on a little through the room's channel.)
    let between = b[38..44].iter().fold(0.0f32, |m, x| m.max(*x));
    let (one, two, three) = (at(0.0), at(1.0), at(2.0));
    assert!(two > 0.01 && three > 0.01, "every beat clicks: {one} {two} {three}");
    assert!(between < 0.005, "quiet between the beats: {between}");
    assert!(one > two * 1.15, "the bar's first beat accented: {one} against {two}");
    let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
    let _ = blocks(&mut a, 0.1);
    assert!(blocks(&mut a, 1.0).iter().all(|p| *p < 1e-4), "off: no click");
}

#[test]
fn bars_chosen_on_the_strip_loop_the_file_and_a_click_outside_clears_them() {
    use super::roll::Phase;
    use super::roll::RollInput::Strip;
    let mut a = entered();
    let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
    // 800 %: the file (2.75 s) would be over in a third of a second.
    let _ = a.update(Message::Room(RoomMsg::MidiSpeed(crate::ui::range::RangeInput::Drag(0, 1.0))));
    let _dir = dropped(&mut a);
    a.room.file.as_ref().unwrap().set_paused(true);
    let now = Instant::now();
    let bar = a.room.bar_of(0.3);
    roll(&mut a, Strip(Phase::Press, 0.3), now);
    roll(&mut a, Strip(Phase::Drag, 0.4), now);
    roll(&mut a, Strip(Phase::Let, 0.4), now);
    assert_eq!(a.room.loop_span(), Some(bar), "the first bar, snapped");
    assert!(!a.room_grid(960.0).is_empty(), "the bar and beat lines show");
    a.room.file.as_ref().unwrap().seek(bar.0);
    a.room.file.as_ref().unwrap().set_paused(false);
    std::thread::sleep(Duration::from_millis(900));
    let f = a.room.file.as_ref().unwrap();
    assert!(!f.done(), "looping: never over");
    assert!(f.position() >= bar.0 && f.position() <= bar.1, "{} in {bar:?}", f.position());
    // A click on the strip outside it clears it, and the file plays on to its end.
    let past = bar.1 + 0.2;
    roll(&mut a, Strip(Phase::Press, past), now);
    roll(&mut a, Strip(Phase::Let, past), now);
    assert_eq!(a.room.loop_span(), None);
    std::thread::sleep(Duration::from_millis(900));
    assert!(a.room.file.as_ref().is_none_or(super::FilePlay::done), "over");
    // The metronome off: a file keeps its own bars (the switch only sounds the click).
    let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
    assert!(!a.room.metronome && a.room_strip_on() && !a.room_grid(960.0).is_empty());
}

#[test]
fn a_capture_played_again_loops_the_bars_chosen() {
    use super::roll::Phase;
    use super::roll::RollInput::Strip;
    let mut a = entered();
    let t0 = Instant::now();
    a.room_tick(t0);
    let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
    a.room.clock_t0 = 0.0;
    a.room.regions = super::grid::Regions::whole(Some(a.room.music()));
    // Notes on every beat of four bars (120 bpm), on the room's clock from bar 1.
    a.room.time = 8.0;
    a.room.since = t0.checked_sub(Duration::from_secs(8));
    for k in 0..16 {
        a.room.roll.strike(60 + (k % 5) as u8, 90, f64::from(k) * 0.5);
        a.room.roll.off(60 + (k % 5) as u8, f64::from(k) * 0.5 + 0.2);
    }
    roll(&mut a, Strip(Phase::Press, 2.1), t0);
    roll(&mut a, Strip(Phase::Drag, 2.2), t0);
    roll(&mut a, Strip(Phase::Let, 2.2), t0);
    assert_eq!(a.room.loop_span(), Some((2.0, 4.0)), "the second bar");
    a.room.view = Some(2.0);
    a.room_transport();
    assert!(a.room.replay.is_some());
    std::thread::sleep(Duration::from_millis(2500));
    let p = a.room.replay.as_ref().unwrap().position();
    assert!((2.0..=4.0).contains(&p), "round the bar: {p}");
    a.room_transport();
    assert!(a.room.replay.as_ref().unwrap().paused());
}

#[test]
fn the_metronome_on_the_floor_switches_with_a_click_and_its_place_is_kept() {
    let mut a = entered();
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::MetronomeToggle)));
    assert!(a.room.metronome && a.room_swing().abs() > 0.0, "on, its pendulum out at the beat");
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Metronome([0.9, 0.9]))));
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::MetronomeDone)));
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::MetronomeToggle)));
    assert!(!a.room.metronome && a.room_swing() == 0.0, "off: still");
    let back: Prefs = serde_json::from_str(&serde_json::to_string(&Prefs { piano_room: Some(a.room.prefs()), ..Prefs::default() }).unwrap()).unwrap();
    assert_eq!(RoomState::new(Some(&back), Default::default()).metronome_at, [0.9, 0.9]);
    assert_eq!(a.room_scene().metronome_at, [0.9, 0.9]);
}

// ---- capture -------------------------------------------------------------------------------


fn capture_lines(path: &std::path::Path) -> Vec<super::capture::Line> {
    super::capture::lines(&std::fs::read_to_string(path).unwrap())
}

#[test]
fn hand_notes_and_the_pedal_are_kept_on_quiet_and_a_restart_lists_and_loads_them() {
    use super::capture::Line;
    let root = crate::tempdir::TempDir::new("tangents-room-capture");
    let mut a = booted(&root);
    let rev = a.studio.engine.revision;
    let t0 = Instant::now();
    a.room_tick(t0);
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(60, 100))));
    a.room.link.tap(1, 0xB0, 64, 127);
    a.room_tick(t0 + Duration::from_millis(100));
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Up(60))));
    a.room_tick(t0 + Duration::from_millis(200));
    let path = a.room.capture.path.clone().expect("a capture begun at the first note");
    assert!(path.starts_with(a.room_captures_dir().unwrap()) && path.starts_with(&*root));
    assert!(!path.exists(), "written after a quiet second, not at once");
    a.room_tick(Instant::now() + Duration::from_secs(2));
    let lines = capture_lines(&path);
    assert!(matches!(lines[0], Line::Start { .. }));
    assert!(lines.iter().any(|l| matches!(l, Line::On { p: 60, v: 100, src, .. } if src == "hand")));
    assert!(lines.iter().any(|l| matches!(l, Line::Off { p: 60, .. })));
    assert!(lines.iter().any(|l| matches!(l, Line::Pedal { v: 127, src, .. } if src == "device 1")));
    // The metronome on: bar and beat kept with each note. (The last tick above was two seconds
    // ahead of the real clock the notes are stamped on: the room's clock put back under it.)
    a.room.since = a.room.since.and_then(|s| s.checked_sub(Duration::from_secs(3)));
    let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(64, 80))));
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Up(64))));
    let _ = a.update(Message::Room(RoomMsg::Leave));
    let lines = capture_lines(&path);
    assert!(lines.iter().any(|l| matches!(l, Line::On { p: 64, bar: Some(_), .. })));
    assert!(lines.iter().any(|l| matches!(l, Line::Metronome { on: true, .. })));
    assert!(matches!(lines.last(), Some(Line::End { .. })));
    let size = std::fs::metadata(&path).unwrap().len();
    assert_eq!(a.studio.engine.revision, rev, "the project untouched");
    drop(a);
    // A line cut short (a crash) is skipped; a restart lists it, adds its own, loads it.
    std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(&path).unwrap(), b"{\"k\":\"on\",\"t\":9").unwrap();
    let mut b = booted(&root);
    assert_eq!(b.room.capture.list.len(), 1);
    assert!(b.room.capture.list[0].name.contains("2 notes"), "{}", b.room.capture.list[0].name);
    let _ = b.update(Message::Room(RoomMsg::Pointer(Input::Down(67, 90))));
    let _ = b.update(Message::Room(RoomMsg::Pointer(Input::Up(67))));
    let _ = b.update(Message::Room(RoomMsg::CaptureLoad(path.clone())));
    let pitches: Vec<u8> = b.room.roll.bars.iter().map(|x| x.pitch).collect();
    assert_eq!(pitches, vec![60, 64], "the capture in the roll");
    assert!(b.room.roll.bars[0].end.unwrap() - b.room.roll.bars[0].start >= super::roll::FloatRoll::MIN_LEN - 1e-12);
    let _ = b.update(Message::Room(RoomMsg::CaptureLoad(path.clone())));
    assert_eq!(b.room.roll.bars.iter().map(|x| x.pitch).collect::<Vec<_>>(), vec![67], "again: this visit back");
    let _ = b.update(Message::Room(RoomMsg::Leave));
    assert!(std::fs::metadata(&path).unwrap().len() >= size, "the first kept as it was");
    assert_eq!(super::capture::list(&b.room_captures_dir().unwrap()).len(), 2);
    // Off: nothing more.
    let mut c = booted(&root);
    let _ = c.update(Message::Room(RoomMsg::Capture(true)));
    let _ = c.update(Message::Room(RoomMsg::Pointer(Input::Down(60, 90))));
    let _ = c.update(Message::Room(RoomMsg::Leave));
    assert_eq!(super::capture::list(&c.room_captures_dir().unwrap()).len(), 2);
    assert!(c.room.prefs().capture_off);
    let _ = c.update(Message::Room(RoomMsg::CaptureReveal));
    assert!(matches!(&c.export.opener, crate::app::reveal::Opener::Mock(v) if v.len() == 1));
}

#[test]
fn a_file_played_is_kept_as_a_reference_and_spans_reloaded_to_its_notes_and_outlined_once_gone() {
    use super::capture::Line;
    let root = crate::tempdir::TempDir::new("tangents-room-capture-file");
    let mut a = booted(&root);
    let _ = a.update(Message::Room(RoomMsg::MidiSpeed(crate::ui::range::RangeInput::Drag(0, 0.5))));
    let dir = dropped(&mut a);
    let t0 = Instant::now();
    while a.room.file.is_some() && t0.elapsed() < Duration::from_secs(5) {
        a.room_tick(Instant::now());
        std::thread::sleep(Duration::from_millis(15));
    }
    let heard: Vec<(u8, f64)> = a.room.roll.bars.iter().map(|b| (b.pitch, b.start)).collect();
    assert!(!heard.is_empty());
    let path = a.room.capture.path.clone().unwrap();
    let _ = a.update(Message::Room(RoomMsg::Leave));
    let lines = capture_lines(&path);
    assert!(!lines.iter().any(|l| matches!(l, Line::On { .. })), "a file's notes are not kept as notes");
    assert_eq!(lines.iter().filter(|l| matches!(l, Line::File { .. })).count(), 1);
    assert!(lines.iter().any(|l| matches!(l, Line::Span { .. })));
    let read = super::capture::read(&lines);
    let got: Vec<(u8, f64)> = read.bars.iter().map(|b| (b.pitch, b.start)).collect();
    assert_eq!(got.len(), heard.len(), "every note of it, {got:?} against {heard:?}");
    for (g, h) in got.iter().zip(&heard) {
        assert!(g.0 == h.0 && (g.1 - h.1).abs() < 0.08, "{g:?} heard at {h:?}");
    }
    // The file gone: its spans outlined.
    std::fs::remove_file(dir.join("tune.mid")).unwrap();
    let read = super::capture::read(&capture_lines(&path));
    assert!(read.bars.is_empty() && !read.gaps.is_empty() && read.gaps[0].words.contains("gone"));
}

#[test]
fn a_note_let_go_the_moment_it_is_played_keeps_a_length_live_and_read_back() {
    use super::capture::Line;
    use super::roll::FloatRoll;
    let mut r = FloatRoll::default();
    r.strike(60, 90, 1.0);
    r.off(60, 1.0);
    r.strike(62, 90, 2.0);
    r.all_off(2.0);
    assert!(r.bars.iter().all(|b| b.end.unwrap() - b.start >= FloatRoll::MIN_LEN - 1e-12), "{:?}", r.bars);
    let src = || "hand".to_string();
    let lines = [
        Line::On { t: 1.0, p: 60, v: 90, src: src(), bar: None },
        Line::Off { t: 1.0, p: 60, src: src() },
        Line::On { t: 1.0, p: 64, v: 90, src: src(), bar: None },
    ];
    let read = super::capture::read(&lines);
    assert_eq!(read.bars.len(), 2);
    assert!(read.bars.iter().all(|b| b.end.unwrap() - b.start >= FloatRoll::MIN_LEN - 1e-12), "{:?}", read.bars);
}
