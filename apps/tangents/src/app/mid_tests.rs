//! tg-mid in the app: chosen like any instrument, its sound row and picker, its pads as
//! gestures, every parameter a lane's and the matrix's, saved with the project, bounced, heard
//! by the key panel's preview (see `panel::mid`, `gm_bank`).

use crate::app::panel::mid::MidMsg;
use crate::app::{Message, Part, Projects, Tangents};
use crate::model::notes::NoteKey;
use crate::state::Popup;
use crate::ui::synth_pads::Which;
use crate::ui::xy::XyInput;
use soundcraft_dsp::plugins::mid::MID_ID;
use soundcraft_dsp::plugins::mid::names::{PROGRAMS, SOUND_COUNT};

fn app() -> Tangents {
    crate::gm_bank::ensure(true);
    let (studio, projects, _) = Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::SetInstrument(Part::Synth, MID_ID.into()));
    a
}

fn bank_here() -> bool {
    crate::gm_bank::status() == crate::gm_bank::Status::Ready
}

fn bounce(a: &mut Tangents) -> Vec<f32> {
    let path = crate::tempdir::TempFile::new("tangents-mid", "b.wav");
    a.studio.bounce(&path).unwrap();
    crate::recording::read_wav(&path).unwrap().0.into_iter().next().unwrap()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

#[test]
fn chosen_it_is_listed_and_its_pads_are_gestures() {
    let mut a = app();
    assert_eq!(a.studio.instrument(a.studio.synth).as_deref(), Some(MID_ID));
    assert!(a.builtin.iter().any(|p| p.id == MID_ID), "listed with the built-in instruments");
    assert_eq!(a.instrument_name(Some(MID_ID)), "tg-mid");
    assert_eq!(a.synth_info().map(|i| i.id), Some(MID_ID));
    assert_eq!(
        a.sound_rows(crate::model::mix::Channel::Inst(0)),
        vec![crate::app::hotspots::RowKind::MidSound, crate::app::hotspots::RowKind::MidPads, crate::app::hotspots::RowKind::MidShape]
    );
    // The space pad to the top right: chorus and reverb at full, one undo step.
    let _ = a.update(Message::SynthPad(Which::MidSpace, XyInput::Begin(Some((1.0, 1.0)))));
    let _ = a.update(Message::SynthPad(Which::MidSpace, XyInput::End));
    assert_eq!((a.studio.param("chorus"), a.studio.param("reverb")), (Some(100.0), Some(100.0)));
    let _ = a.update(Message::Undo);
    assert_eq!((a.studio.param("chorus"), a.studio.param("reverb")), (Some(0.0), Some(0.0)));
    // The filter pad closed, then put back by a double click: fully open again.
    let _ = a.update(Message::SynthPad(Which::MidFilter, XyInput::Begin(Some((0.2, 0.5)))));
    let _ = a.update(Message::SynthPad(Which::MidFilter, XyInput::End));
    assert!(a.studio.param("cutoff").unwrap() < 1_000.0);
    let _ = a.update(Message::SynthPad(Which::MidFilter, XyInput::Reset));
    assert_eq!((a.studio.param("cutoff"), a.studio.param("resonance")), (Some(20_000.0), Some(0.0)));
}

#[test]
fn every_parameter_is_a_lanes_and_the_matrixs_the_sound_in_steps() {
    let info = soundcraft_dsp::plugin_info(MID_ID).unwrap();
    let lane = crate::app::lane::LaneParams::for_instrument(Some(MID_ID));
    let ids: Vec<&str> = lane.all().iter().map(|p| p.id).collect();
    assert_eq!(ids, info.params.iter().map(|p| p.id).collect::<Vec<_>>(), "every parameter on a lane");
    for p in info.params {
        assert!(crate::app::matrix::find_param(MID_ID, p.id).is_some(), "{} a matrix target", p.id);
    }
    let sound = info.param("sound").unwrap();
    assert_eq!(crate::app::matrix::range_of(sound), soundcraft_mix::ModRange::Steps { min: 0.0, max: (SOUND_COUNT - 1) as f32 });
}

#[test]
fn the_sound_row_steps_picks_and_finds_one_undo_step_each() {
    let mut a = app();
    let mid = |a: &mut Tangents, m: MidMsg| {
        let _ = a.update(Message::Mid(m));
    };
    mid(&mut a, MidMsg::Step(1));
    assert_eq!(a.studio.param("sound"), Some(1.0));
    mid(&mut a, MidMsg::Step(-5));
    assert_eq!(a.studio.param("sound"), Some(0.0), "held at the first");
    // The picker: a family shown, a sound picked from it.
    let _ = a.update(Message::Toggle(Popup::MidSound));
    mid(&mut a, MidMsg::Family(4));
    assert_eq!(a.view.mid_family, Some(4));
    assert_eq!(a.studio.param("sound"), Some(0.0), "showing a family picks nothing");
    mid(&mut a, MidMsg::Pick(33));
    assert_eq!(a.studio.param("sound"), Some(33.0));
    // Typed: return picks the first match; the arrows go through the matches.
    mid(&mut a, MidMsg::Filter("kit".into()));
    mid(&mut a, MidMsg::PickFirst);
    assert_eq!(a.studio.param("sound"), Some(PROGRAMS as f32));
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 0, semitones: -1 }));
    assert_eq!(a.studio.param("sound"), Some(PROGRAMS as f32 + 1.0), "down: the next match");
    // Shift ↑: the same place in the family before.
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 0, semitones: 12 }));
    assert_eq!(a.studio.param("sound"), Some(121.0));
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.param("sound"), Some(PROGRAMS as f32 + 1.0));
    let _ = a.update(Message::Escape);
    assert_eq!(a.view.popup, None);
}

#[test]
fn a_sound_picked_is_heard_while_stopped() {
    let mut a = app();
    let port = a.audition.port();
    let _ = a.update(Message::Mid(MidMsg::Pick(24)));
    assert_eq!(a.audition.held().pitches(|pt, _| pt == port), vec![60], "middle c on the nylon guitar");
    let _ = a.update(Message::Mid(MidMsg::Pick(PROGRAMS)));
    assert!(a.audition.held().pitches(|pt, _| pt == port).contains(&38), "a kit: its snare");
}

#[test]
fn it_is_saved_with_the_project() {
    let mut a = app();
    let set = [("sound", 48.0), ("cutoff", 2_000.0), ("chorus", 30.0), ("attack", 40.0), ("octave", 3.0), ("level", -6.0)];
    a.studio
        .action("p", |s, k| {
            for (id, v) in set {
                s.set_param(k, id, v)?;
            }
            Ok(())
        })
        .unwrap();
    let dir = crate::tempdir::TempDir::new("tangents-mid-save");
    let path = dir.join("session.scraft");
    a.studio.save(&path).unwrap();
    let o = crate::studio::Studio::open(&path).unwrap();
    assert_eq!(o.instrument(o.synth).as_deref(), Some(MID_ID));
    for (id, v) in set {
        assert_eq!(o.param(id), Some(v), "{id}");
    }
}

#[test]
fn the_panel_builds_in_both_themes_with_the_picker_open() {
    let mut a = app();
    let _ = a.update(Message::Mix(crate::app::mixer::MixMsg::Tab(crate::model::mix::Channel::Inst(0))));
    for palette in [crate::ui::theme::Palette::DARK, crate::ui::theme::Palette::LIGHT] {
        crate::ui::theme::install(palette);
        let _ = a.view();
        let _ = a.update(Message::Toggle(Popup::MidSound));
        let _ = a.update(Message::Mid(MidMsg::Filter("pad".into())));
        let _ = a.view();
        let _ = a.update(Message::Toggle(Popup::MidSound));
    }
    crate::ui::theme::install(crate::ui::theme::Palette::DARK);
}

#[test]
fn two_instruments_share_one_bank_and_bounce_it() {
    if !bank_here() {
        eprintln!("skipped: the general midi bank is not in this checkout");
        return;
    }
    let mut a = app();
    let (x, y) = (soundcraft_dsp::plugins::mid::Mid::new(), soundcraft_dsp::plugins::mid::Mid::new());
    let mut io = vec![vec![0.0f32; 64]; 2];
    let (mut x, mut y) = (x, y);
    soundcraft_dsp::Plugin::process(&mut x, &mut io, 64);
    soundcraft_dsp::Plugin::process(&mut y, &mut io, 64);
    assert!(x.bank_address().is_some() && x.bank_address() == y.bank_address(), "one bank, shared");
    let q = a.studio.ticks_per_beat();
    a.studio
        .action("notes", |s, k| {
            for p in [48u8, 55, 60, 64] {
                s.add_note(k, &NoteKey { pitch: p, start: 0, length: 4 * q })?;
            }
            s.set_param(k, "sound", 0.0)
        })
        .unwrap();
    let plain = bounce(&mut a);
    assert!(rms(&plain) > 1e-3);
    assert_eq!(plain, bounce(&mut a), "the same every time");
    a.studio.action("p", |s, k| s.set_param(k, "cutoff", 150.0)).unwrap();
    assert!(rms(&bounce(&mut a)) < 0.9 * rms(&plain), "the filter pad closed: darker, quieter");
}

#[test]
fn the_key_panels_preview_plays_on_it() {
    let mut a = app();
    let _ = a.update(Message::Mix(crate::app::mixer::MixMsg::Tab(crate::model::mix::Channel::Inst(0))));
    let _ = a.update(Message::KeyPanel(crate::app::key_panel::KeyMsg::Toggle));
    let port = a.audition.port();
    a.preview_start(std::time::Instant::now());
    assert_eq!(a.preview_track(), Some(a.studio.synth));
    assert_eq!(a.audition.held().pitches(|pt, _| pt == port).len(), 1, "its root sounds on tg-mid");
    a.preview_stop();
}

#[test]
fn the_patch_slider_steps_through_the_sounds_with_the_list_one_undo_step_a_drag() {
    use crate::app::bind::{BoundEvent, BoundInput};
    use crate::ui::knob::KnobInput;
    use soundcraft_dsp::plugins::mid::names::SOUNDS;
    let mut a = app();
    let ch = crate::model::mix::Channel::Inst(0);
    let axes = a.inst_axes(ch, &["sound"]);
    let knob = |a: &mut Tangents, input: KnobInput| {
        let _ = a.update(Message::Bound(Box::new(BoundEvent { axes: axes.clone(), input: BoundInput::Knob(input), host: None, apply: None })));
    };
    let steps = a.studio.engine.undo_history().len();
    knob(&mut a, KnobInput::Begin);
    for _ in 0..4 {
        knob(&mut a, KnobInput::Drag { dy: -crate::ui::fader::DRAG_RANGE_PX / 8.0, fine: false });
    }
    knob(&mut a, KnobInput::End);
    let sound = a.studio.param("sound").expect("the sound");
    assert!(sound > 0.0 && sound.fract() == 0.0 && (sound as usize) < SOUND_COUNT, "a whole sound: {sound}");
    assert_eq!(a.studio.engine.undo_history().len(), steps + 1, "one undo step for the drag");
    // The list shows it; the slider's readout is its number and name.
    let n = sound as usize;
    assert!(crate::app::panel::mid::sound_label(n).ends_with(SOUNDS[n]));
    let b = a.binding(axes.clone(), "patch", None).expect("a binding");
    assert_eq!(b.axes[0].readout(), format!("{} · {}", n + 1, SOUNDS[n].to_lowercase()));
    // Picked in the list, the slider follows (the one parameter).
    let _ = a.update(Message::Mid(MidMsg::Pick(PROGRAMS)));
    let b = a.binding(axes.clone(), "patch", None).expect("a binding");
    assert_eq!(b.axes[0].readout(), format!("{} · {}", PROGRAMS + 1, SOUNDS[PROGRAMS].to_lowercase()));
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.param("sound"), Some(0.0), "undone: the first sound again");
    // The slider is in the panel (both themes build).
    let _ = a.update(Message::Mix(crate::app::mixer::MixMsg::Tab(ch)));
    let _ = a.view();
}

#[test]
fn a_lane_on_the_patch_is_heard_and_without_one_the_bounce_is_as_before() {
    if !bank_here() {
        eprintln!("skipped: the general midi bank is not in this checkout");
        return;
    }
    let mut a = app();
    let q = a.studio.ticks_per_beat();
    a.studio
        .action("notes", |s, k| {
            for p in [48u8, 60, 64] {
                s.add_note(k, &NoteKey { pitch: p, start: 0, length: 2 * q })?;
            }
            Ok(())
        })
        .unwrap();
    let plain = bounce(&mut a);
    // A lane holding the first sound: as the stored one, exactly.
    a.studio.add_point("lane", "sound", 0, 0.0).unwrap();
    assert_eq!(bounce(&mut a), plain, "a lane on the stored sound changes nothing");
    // The lane on another sound (a kit's place): heard.
    assert_eq!(a.studio.lane_points(a.studio.synth, "sound").len(), 1, "its point");
    let _ = a.update(Message::Undo);
    assert!(a.studio.lane_points(a.studio.synth, "sound").is_empty(), "undone");
    a.studio.add_point("lane", "sound", 0, 80.0).unwrap();
    assert!(a.studio.automated(a.studio.synth).iter().any(|p| p == "sound"), "the patch automated");
    assert_ne!(bounce(&mut a), plain, "the lane's patch is what plays");
}
