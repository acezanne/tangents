//! The room's sound: any of the instruments, the channel's effects and its level, the
//! inspector's own controls on the room's own document (see `doc`), kept, and never the open
//! project's.

use super::RoomMsg;
use super::place::PanelMsg;
use crate::app::hotspots::HotMsg;
use crate::app::inst_switch::{InstMsg, Pos};
use crate::app::mixer::MixMsg;
use crate::app::scoped::Scoped;
use crate::app::{Message, Projects, Tangents};
use crate::model::mix::Channel;
use crate::model::project::Store;
use crate::ui::knob::{KnobEvent, KnobInput};
use crate::ui::room3d::Input;
use soundcraft_dsp::plugins::{basics::BASICS_INFO, mid::MID_ID, noise::NOISE_ID, piano::PIANO_ID};
use std::time::{Duration, Instant};

fn app(store: Option<Store>) -> Tangents {
    crate::piano_samples::ensure(true);
    crate::gm_bank::ensure(true);
    let (studio, projects, _) = Projects::boot(store);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a
}

fn enter(a: &mut Tangents) {
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
}

/// Escape, and the slide over: the room's sound let go (and kept).
fn leave(a: &mut Tangents) {
    let _ = a.update(Message::Room(RoomMsg::Leave));
    let _ = a.update(Message::Tick(Instant::now() + Duration::from_secs(2)));
    assert!(a.room.sound.is_none());
}

/// A message of the sound section's controls, as the panel sends it.
fn inner(a: &mut Tangents, m: Message) {
    let _ = a.update(Message::Room(RoomMsg::Inner(Box::new(m))));
}

/// The room's instrument's fader `id`: its input as the room's panel sends it (its targets read
/// on the room's document).
fn knob(a: &mut Tangents, id: &'static str, input: KnobInput) {
    let m = a.in_room(|a| crate::app::bind::inst_knob(a, id, input)).expect("the room's document");
    inner(a, m);
}

fn pick(a: &mut Tangents, pos: Pos) {
    let t = a.room_track().expect("the room's track");
    inner(a, Message::Inst(InstMsg::Pick(t.0, pos)));
}

fn instrument(a: &Tangents) -> Option<String> {
    let s = Scoped::alt(&a.studio)?;
    s.instrument(s.synth)
}

/// A key struck with the pointer and held for `frames` of the room's output: what it rendered.
fn strike(a: &mut Tangents, frames: usize) -> Vec<f32> {
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(60, 100))));
    let out = render(a, frames);
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Up(60))));
    // Its tail out of the way.
    let _ = render(a, 48_000);
    out
}

fn render(a: &mut Tangents, frames: usize) -> Vec<f32> {
    let d = a.room.sound.as_mut().and_then(|s| s.driver.as_mut()).expect("tests drive the room's player");
    let mut out = Vec::new();
    for _ in 0..frames.div_ceil(512) {
        out.extend(d.render(512));
    }
    out
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// The project's side as it stands: its revision, undo, file (its save time aside), tab, lane
/// and its synth's sound.
fn project_state(a: &Tangents) -> (u64, bool, bool, String, Channel, String, Vec<String>, Option<String>, Option<f32>) {
    let s = Scoped::main(&a.studio);
    let mut meta = Scoped::main(&a.projects).meta.clone();
    meta.updated = 0;
    (
        s.engine.revision,
        s.engine.can_undo(),
        s.engine.can_redo(),
        serde_json::to_string(&meta).unwrap(),
        a.tab(),
        a.view.lane_param.clone(),
        a.automated.clone(),
        s.instrument(s.synth),
        s.param_of(s.synth, "cutoff"),
    )
}

#[test]
fn each_instrument_the_switch_chooses_sounds_and_differs_from_the_piano() {
    let mut a = app(None);
    enter(&mut a);
    assert_eq!(instrument(&a).as_deref(), Some(PIANO_ID), "tg-piano at first");
    let piano = strike(&mut a, 24_000);
    assert!(peak(&piano) > 0.01, "the piano sounds ({})", peak(&piano));
    let mut peaks = vec![("tg-piano", peak(&piano))];
    for (pos, id, name) in [(Pos::Synth, crate::studio::SYNTH, "tg-synth"), (Pos::Mid, MID_ID, "tg-mid"), (Pos::Noise, NOISE_ID, "tg-noise")] {
        pick(&mut a, pos);
        assert_eq!(instrument(&a).as_deref(), Some(id), "{name} chosen");
        if pos == Pos::Noise {
            // tg-noise starts silent (its level at 0): its level slider up.
            a.in_room(|a| a.studio.action("level", |s, k| s.set_param(k, "level", 0.8))).unwrap().unwrap();
            a.room_doc_heard();
        }
        let x = strike(&mut a, 24_000);
        assert!(peak(&x) > 0.01, "{name} sounds ({})", peak(&x));
        assert!(x != piano && (rms(&x) - rms(&piano)).abs() > 1e-4, "{name} is not the piano");
        peaks.push((name, peak(&x)));
    }
    // The panel builds on each (its tone and effects open).
    let _ = a.update(Message::Room(RoomMsg::Card(PanelMsg::Expand)));
    for pos in [Pos::Piano, Pos::Synth, Pos::Mid, Pos::Noise] {
        pick(&mut a, pos);
        let _ = a.room_panel();
    }
    // A plug-in: the chooser (none played before), then one chosen (the built-in sampler stands
    // in: tests host no plug-ins).
    pick(&mut a, Pos::Plugin);
    assert_eq!(a.view.popup, Some(crate::state::Popup::PlugIn(a.room_track().unwrap().0)), "the plug-in chooser opens");
    let _ = a.room_panel();
    let t = a.room_track().unwrap().0;
    inner(&mut a, Message::Inst(InstMsg::Plugin(t, "sampler".into())));
    assert_eq!(instrument(&a).as_deref(), Some("sampler"));
    let _ = a.room_panel();
    // Back to the piano as it was.
    pick(&mut a, Pos::Piano);
    assert_eq!(instrument(&a).as_deref(), Some(PIANO_ID));
    eprintln!("peaks: {peaks:?}");
}

#[test]
fn a_switch_lets_held_notes_go_and_every_input_plays_the_chosen_instrument() {
    let mut a = app(None);
    enter(&mut a);
    let _ = a.update(Message::Room(RoomMsg::Pointer(Input::Down(64, 90))));
    assert_eq!(a.room.sound.as_ref().map(super::RoomSound::held), Some(vec![64]));
    pick(&mut a, Pos::Synth);
    assert!(a.room.sound.as_ref().map(super::RoomSound::held).unwrap_or_default().is_empty(), "let go on the switch");
    let _ = render(&mut a, 48_000);
    // The pointer, the computer keyboard, a device: each heard on tg-synth.
    let pointer = strike(&mut a, 12_000);
    assert!(peak(&pointer) > 0.01, "the pointer plays it");
    let typed = |a: &mut Tangents, down: bool| {
        use iced::keyboard::{self, Key, Location, Modifiers, key::Code, key::Physical};
        let (key, physical_key) = (Key::Unidentified, Physical::Code(Code::KeyA));
        let e = if down {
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
            keyboard::Event::KeyReleased { key: key.clone(), modified_key: key, physical_key, location: Location::Standard, modifiers: Modifiers::default() }
        };
        let _ = a.update(Message::Key(e));
    };
    typed(&mut a, true);
    let x = render(&mut a, 12_000);
    typed(&mut a, false);
    assert!(peak(&x) > 0.01, "a typed key plays it");
    let _ = render(&mut a, 48_000);
    a.room.link.hear(0, &[0x90, 67, 100]);
    let x = render(&mut a, 12_000);
    a.room.link.hear(0, &[0x80, 67, 0]);
    assert!(peak(&x) > 0.01, "a device plays it");
    let _ = render(&mut a, 48_000);
    // A file and the code play through the same port (see `room_out`): on the chosen one too.
    let out = a.room_out(super::sound::FROM_CODE).expect("the room's way in");
    assert_eq!(out.channel, a.room.sound.as_ref().unwrap().channel);
    let ch = Scoped::alt(&a.studio).map(|s| s.audition_channel(s.synth));
    assert_eq!(Some(out.channel), ch, "the channel that reaches the instrument chosen");
    assert_eq!(instrument(&a).as_deref(), Some(crate::studio::SYNTH));
}

#[test]
fn an_effect_added_in_the_room_is_heard_and_its_level_too() {
    let mut a = app(None);
    enter(&mut a);
    pick(&mut a, Pos::Synth);
    let ch = a.room_channel();
    inner(&mut a, Message::Mix(MixMsg::AddFx(BASICS_INFO.id.to_string())));
    let chain = a.in_room(|a| a.studio.effects(ch)).unwrap();
    assert_eq!(chain.len(), 1, "on the room's channel");
    let slot = chain[0].slot;
    let _ = render(&mut a, 24_000);
    let open = rms(&strike(&mut a, 24_000));
    inner(&mut a, Message::Mix(MixMsg::BasicsSet(ch, slot, "lowpass", 0.95)));
    assert!(a.in_room(|a| a.studio.fx_param(ch, slot, "lowpass")).flatten().is_some_and(|v| v > 0.9));
    let dark = rms(&strike(&mut a, 24_000));
    assert!(dark < open * 0.7, "its lowpass is heard ({open:.4} -> {dark:.4})");
    // The level: its fader down.
    inner(&mut a, Message::Mix(MixMsg::BasicsSet(ch, slot, "lowpass", 0.0)));
    let before = rms(&strike(&mut a, 24_000));
    inner(&mut a, Message::Mix(MixMsg::Volume(ch, KnobInput::Begin)));
    inner(&mut a, Message::Mix(MixMsg::Volume(ch, KnobInput::Drag { dy: 60.0, fine: false })));
    inner(&mut a, Message::Mix(MixMsg::Volume(ch, KnobInput::End)));
    let db = a.in_room(|a| a.studio.volume(ch)).unwrap();
    assert!(db < -3.0, "the level went down ({db})");
    let after = rms(&strike(&mut a, 24_000));
    assert!(after < before * 0.8, "and is heard ({before:.4} -> {after:.4})");
    // Its effects' section builds, and the level row.
    let _ = a.update(Message::Room(RoomMsg::Card(PanelMsg::Expand)));
    let _ = a.room_panel();
}

#[test]
fn the_rooms_sound_is_kept_through_leaving_and_a_restart_apart_from_the_projects() {
    let dir = crate::tempdir::TempDir::new("tangents-room-doc");
    let store = Store::new(dir.to_path_buf());
    let mut a = app(Some(store.clone()));
    enter(&mut a);
    pick(&mut a, Pos::Synth);
    let ch = a.room_channel();
    a.in_room(|a| a.studio.action("cutoff", |s, k| s.set_param(k, "cutoff", 700.0))).unwrap().unwrap();
    inner(&mut a, Message::Mix(MixMsg::AddFx(BASICS_INFO.id.to_string())));
    let slot = a.in_room(|a| a.studio.effects(ch)[0].slot).unwrap();
    inner(&mut a, Message::Mix(MixMsg::BasicsSet(ch, slot, "saturation", 0.4)));
    let check = |a: &Tangents, when: &str| {
        assert_eq!(instrument(a).as_deref(), Some(crate::studio::SYNTH), "{when}: tg-synth");
        assert_eq!(a.room_param("cutoff"), Some(700.0), "{when}: its cutoff");
        let s = Scoped::alt(&a.studio).unwrap();
        assert_eq!(s.effects(ch).len(), 1, "{when}: its effect");
        assert!(s.fx_param(ch, slot, "saturation").is_some_and(|v| (v - 0.4).abs() < 1e-4), "{when}: its setting");
    };
    leave(&mut a);
    assert!(super::doc::dir(&store).join(crate::model::project::SESSION_FILE).is_file(), "kept in the data folder");
    enter(&mut a);
    check(&a, "back in");
    // tg-piano put back keeps its own settings too (the switch remembers each position's).
    pick(&mut a, Pos::Piano);
    pick(&mut a, Pos::Synth);
    check(&a, "switched away and back");
    drop(a);
    let mut b = app(Some(store.clone()));
    enter(&mut b);
    check(&b, "after a restart");
    assert!(store.list().iter().all(|p| p.id != "piano-room"), "never among the projects");
    assert!(!store.dir("piano-room").exists());
    leave(&mut b);
    // A first visit: tg-piano at its defaults.
    let mut c = app(None);
    enter(&mut c);
    assert_eq!(instrument(&c).as_deref(), Some(PIANO_ID));
}

#[test]
fn nothing_done_in_the_room_touches_the_open_project() {
    let dir = crate::tempdir::TempDir::new("tangents-room-apart");
    let mut a = app(Some(Store::new(dir.to_path_buf())));
    // Saved (a new project is saved once it settles): then nothing is to be saved.
    a.projects.save(&mut a.studio).unwrap();
    let before = project_state(&a);
    let pending = Scoped::main(&a.projects).pending();
    enter(&mut a);
    let _ = a.update(Message::Room(RoomMsg::Card(PanelMsg::Expand)));
    let _ = a.room_panel();
    pick(&mut a, Pos::Synth);
    for id in ["cutoff", "resonance"] {
        for input in [KnobInput::Begin, KnobInput::Drag { dy: -30.0, fine: false }, KnobInput::End, KnobInput::Reset] {
            knob(&mut a, id, input);
        }
    }
    inner(&mut a, Message::SynthPad(crate::ui::synth_pads::Which::Filter, crate::ui::xy::XyInput::Begin(Some((0.2, 0.7)))));
    inner(&mut a, Message::SynthPad(crate::ui::synth_pads::Which::Filter, crate::ui::xy::XyInput::End));
    let ch = a.room_channel();
    inner(&mut a, Message::Mix(MixMsg::AddFx(BASICS_INFO.id.to_string())));
    inner(&mut a, Message::Mix(MixMsg::Bypass(0)));
    inner(&mut a, Message::Mix(MixMsg::Volume(ch, KnobInput::Reset)));
    pick(&mut a, Pos::Mid);
    pick(&mut a, Pos::Noise);
    let _ = a.room_panel();
    // Undo in the room: its keys play the piano; nothing goes back in the project.
    let z = iced::keyboard::Event::KeyPressed {
        key: iced::keyboard::Key::Character("z".into()),
        modified_key: iced::keyboard::Key::Character("z".into()),
        physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyZ),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::COMMAND,
        text: None,
        repeat: false,
    };
    let _ = a.update(Message::Key(z));
    assert!(Scoped::alt(&a.studio).is_some_and(|s| s.engine.revision > 0));
    assert_eq!(project_state(&a), before, "the project as it was while in the room");
    leave(&mut a);
    assert_eq!(project_state(&a), before, "and after");
    assert!(!pending);
    assert_eq!(Scoped::main(&a.projects).pending(), pending, "its dirty state too");
    assert_eq!(a.pane_w(), a.view.pane_w, "the inspector laid out as before");
    let _ = a.view();
}

#[test]
fn no_automation_affordance_reacts_in_the_room() {
    let mut a = app(None);
    a.auto.available = true;
    enter(&mut a);
    pick(&mut a, Pos::Synth);
    let lane = a.view.lane_param.clone();
    let rev = Scoped::alt(&a.studio).unwrap().engine.revision;
    // A label's click (show its lane), a right click (the move menu), the flame (hotspots), a
    // gamepad's mapping: nothing.
    inner(&mut a, Message::Knob(KnobEvent { id: "cutoff", input: KnobInput::Lane }));
    knob(&mut a, "cutoff", KnobInput::Lane);
    let spot = crate::ui::knob::Spot { at: iced::Point::ORIGIN, bounds: iced::Rectangle::default() };
    knob(&mut a, "cutoff", KnobInput::Context(spot));
    inner(&mut a, Message::Hot(HotMsg::Flame("inst0.synthpads".into())));
    let ch = a.room_channel();
    inner(&mut a, Message::PadMap(crate::app::pad_map::PadMapMsg::Toggle(ch, 0)));
    assert_eq!(a.view.lane_param, lane);
    assert!(a.auto.lane.is_none(), "no auto-automate lane");
    assert!(Scoped::alt(&a.projects).unwrap().meta.hotspots.is_empty() && Scoped::main(&a.projects).meta.hotspots.is_empty());
    assert_eq!(Scoped::alt(&a.studio).unwrap().engine.revision, rev, "nothing edited");
    // A drag of a fader: the room's sound changes, and no lane opens under its row.
    for input in [KnobInput::Begin, KnobInput::Drag { dy: -40.0, fine: false }, KnobInput::End] {
        knob(&mut a, "cutoff", input);
    }
    assert!(Scoped::alt(&a.studio).unwrap().engine.revision > rev);
    assert!(a.auto.lane.is_none());
    // A double-click resets it.
    knob(&mut a, "cutoff", KnobInput::Reset);
    let d = soundcraft_dsp::plugin_info(crate::studio::SYNTH).and_then(|i| i.param("cutoff")).map(|p| p.default);
    assert_eq!(a.room_param("cutoff"), d);
}

#[test]
fn the_hd_switch_answers_on_the_rooms_piano() {
    let mut a = app(None);
    enter(&mut a);
    let id = soundcraft_dsp::plugins::piano::HD_PARAM;
    let was = a.room_param(id).unwrap_or(0.0) >= 0.5;
    assert_eq!(was, crate::piano_hd::available(), "on when installed");
    let project = Scoped::main(&a.studio).engine.revision;
    inner(&mut a, Message::PianoHd(crate::ui::switch::SwitchInput::Press));
    let now = a.room_param(id).unwrap_or(0.0) >= 0.5;
    if crate::piano_hd::available() {
        assert_ne!(now, was, "switched");
    } else {
        assert_eq!(now, was, "inert without the samples");
    }
    assert_eq!(Scoped::main(&a.studio).engine.revision, project, "the project's piano untouched");
    let _ = a.update(Message::Room(RoomMsg::Card(PanelMsg::Expand)));
    let _ = a.room_panel();
}

/// tg-plate's model pops out over the room, there and not in the project: a click on it is heard
/// through the room's own plate, one on a pickup's mark moves it, the keys shake it, the project
/// stays as it was; escape puts it away before it leaves the room, and leaving lets go of it.
#[test]
fn a_plates_model_floats_in_the_room_and_is_played_there() {
    use crate::app::contraption::{ConMsg, Whose};
    use soundcraft_dsp::plugins::plate::PLATE_ID;
    let mut a = app(None);
    enter(&mut a);
    let before = project_state(&a);
    inner(&mut a, Message::Mix(MixMsg::AddFx(PLATE_ID.into())));
    let seat = a.in_room(|a| a.con_seat()).flatten().expect("shown as it is added");
    assert!(a.con_seat().is_none() && a.con_layer().is_none(), "not over the project");
    inner(&mut a, Message::Contraption(ConMsg::PopOut(seat)));
    assert!(a.in_room(|a| a.con_seat()).flatten().is_none(), "the panel's row hides it");
    inner(&mut a, Message::Contraption(ConMsg::PopOut(seat)));
    assert_eq!(a.in_room(|a| a.con_seat()).flatten(), Some(seat), "and shows it");
    let _ = render(&mut a, 48_000);

    // Clicked where it is seen, in the window.
    let Ok(mut l) = crate::look::Look::new(a) else { return };
    for s in ["scale=1", "size=1280x800"] {
        l.step(s).unwrap();
    }
    l.settle(&[]);
    let on = |l: &mut crate::look::Look, at: [f32; 2]| {
        let (_, c) = l.app.in_room(|a| a.con_now(seat)).flatten().unwrap();
        crate::ui::contraption3d::seen_from_home(&c, iced::Rectangle::with_size(iced::Size::new(1280.0, 800.0)), 0, at)
    };
    let p = on(&mut l, [0.7, 0.75]);
    l.step(&format!("click={},{}", p.x, p.y)).unwrap();
    let heard = render(&mut l.app, 24_000);
    assert!(peak(&heard) > 0.001, "the click is heard: {}", peak(&heard));

    // A mark dragged: the room's plate's parameter.
    let place = |a: &mut Tangents| a.in_room(|a| a.studio.fx_param(seat.ch, seat.slot.unwrap(), "pickup1_x")).flatten().unwrap();
    let was = place(&mut l.app);
    for i in [crate::ui::xy::XyInput::Begin(None), crate::ui::xy::XyInput::Drag { dx: 0.2, dy: 0.0, fine: false }, crate::ui::xy::XyInput::End] {
        inner(&mut l.app, Message::Contraption(ConMsg::Mark(crate::app::contraption::place("pickup1_x").unwrap(), i)));
    }
    assert!(place(&mut l.app) > was, "the pickup went along");

    // The keys shake it: what it does is read from the room's player.
    let _ = l.app.update(Message::Room(RoomMsg::Pointer(Input::Down(60, 100))));
    let _ = render(&mut l.app, 12_000);
    l.app.room_tick(Instant::now());
    let _ = l.app.update(Message::Room(RoomMsg::Pointer(Input::Up(60))));
    let read = Scoped::alt(&l.app.meters).unwrap().fx.contraptions.values().flatten().flatten().any(|(_, r)| r.shake > 0.0);
    assert!(read, "the model is told of the sound");
    assert_eq!(project_state(&l.app), before, "the project as it was");

    l.step("key=escape").unwrap();
    assert!(l.app.room.open && l.app.contraption.open.is_none(), "escape puts it away first");
    inner(&mut l.app, Message::Contraption(ConMsg::PopOut(seat)));
    assert!(l.app.contraption.open.is_some());
    leave(&mut l.app);
    assert!(l.app.contraption.open.is_none() && l.app.contraption.whose == Whose::Project, "gone with the room");
}
