//! The drum switch (see `drum_switch`): its kits drive the drum sampler's kit as the drum
//! header's kit group does; plug-in reaches every other drum instrument the header's dropdown
//! offered (the drum synth, hosted ones); off is the track's own sound off; one layout.

use super::{DrumPos, DrumSwitchMsg, kits_shown};
use crate::app::mixer::MixMsg;
use crate::app::{Message, Projects, Tangents};
use crate::model::drums::{DRUM_SAMPLER, DRUM_SYNTH};
use crate::model::mix::Channel;
use crate::state::Popup;
use soundcraft_dsp::plugins::drum_sampler::{CUSTOM_KIT, LIVE_KIT};

fn app() -> Tangents {
    let (studio, projects, _) = Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Drums)));
    a
}

fn send(a: &mut Tangents, m: DrumSwitchMsg) {
    let t = a.studio.drums;
    let _ = a.update(Message::OnDrums(t.0, Box::new(Message::DrumSwitch(m))));
}

fn kit(a: &Tangents) -> usize {
    a.studio.param_of(a.studio.drums, "kit").unwrap_or(0.0).round() as usize
}

#[test]
fn its_kits_are_the_drum_headers_kits_then_plug_in_and_off() {
    let shown = kits_shown();
    let labels: Vec<&str> = shown.iter().map(|k| k.1.as_str()).collect();
    assert_eq!(labels, ["tg-808", "tg-909", "tg-707", "tg-606", "tg-live", "custom"], "custom last");
    // Projects save the numbers: custom keeps the one it had before tg-live.
    let numbers: Vec<usize> = shown.iter().map(|k| k.0).collect();
    assert_eq!(numbers, [0, 1, 2, 3, 5, 4]);
    assert_eq!((CUSTOM_KIT, LIVE_KIT), (4, 5));
}

#[test]
fn tg_live_on_the_switch_plays_and_its_pads_have_takes_to_choose() {
    let mut a = app();
    let t = a.studio.drums;
    send(&mut a, DrumSwitchMsg::Pick(DrumPos::Kit(LIVE_KIT)));
    assert_eq!((kit(&a), a.drum_pos(t)), (LIVE_KIT, DrumPos::Kit(LIVE_KIT)));
    assert!(!a.on_custom(t) && a.kit_ref(t).is_none(), "a bundled kit, not the custom one");
    let s = a.scope(Channel::Drums, false);
    for pad in soundcraft_dsp::plugins::drum_sampler::PADS {
        assert!(a.kit_variations(&s, pad).is_some(), "{pad} has takes to choose");
    }
}

#[test]
fn a_project_comes_back_on_the_kit_it_was_saved_with() {
    let dir = crate::tempdir::TempDir::new("tangents-live-kit");
    let (studio, projects, _) = Projects::boot(Some(crate::model::project::Store::new(dir.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let mut saved = Vec::new();
    for n in [3, CUSTOM_KIT, LIVE_KIT] {
        let _ = a.update(Message::NewProject);
        let _ = a.update(Message::DrumKit(n as f32));
        saved.push((a.projects.meta.id.clone(), n));
    }
    let _ = a.update(Message::NewProject);
    for (id, n) in saved {
        let _ = a.update(Message::OpenProject(id));
        assert_eq!(kit(&a), n);
        assert_eq!(a.on_custom(a.studio.drums), n == 4, "4 is custom, as before tg-live");
    }
}

#[test]
fn a_shape_moving_the_kit_picks_the_kits_it_picked_before_tg_live() {
    let a = app();
    let r = a.resolve_target(&a.inst_target(Channel::Drums, "kit")).unwrap().range;
    let picked: Vec<f32> = [0.0, 0.25, 0.5, 0.75, 1.0].iter().map(|n| r.value(*n)).collect();
    assert_eq!(picked, [0.0, 1.0, 2.0, 3.0, 4.0]);
}

#[test]
fn a_kit_chosen_on_the_switch_is_the_kit_the_header_shows_and_the_header_moves_the_switch() {
    let mut a = app();
    let t = a.studio.drums;
    assert_eq!(a.drum_pos(t), DrumPos::Kit(0));
    send(&mut a, DrumSwitchMsg::Pick(DrumPos::Kit(2)));
    assert_eq!(kit(&a), 2, "the switch sets the sampler's kit");
    assert_eq!(a.drum_pos(t), DrumPos::Kit(2));
    // The drum header's own kit group (the same message) moves the switch.
    let _ = a.update(Message::OnDrums(t.0, Box::new(Message::DrumKit(1.0))));
    assert_eq!(a.drum_pos(t), DrumPos::Kit(1));
    let _ = a.update(Message::Undo);
    assert_eq!(a.drum_pos(t), DrumPos::Kit(2), "an undo step each");
}

#[test]
fn off_silences_the_track_and_a_kit_brings_it_back() {
    let mut a = app();
    let t = a.studio.drums;
    send(&mut a, DrumSwitchMsg::Pick(DrumPos::Off));
    assert!(!a.midi_of(t).internal, "off: its own sound off");
    assert_eq!(a.drum_pos(t), DrumPos::Off);
    send(&mut a, DrumSwitchMsg::Pick(DrumPos::Kit(3)));
    assert!(a.midi_of(t).internal);
    assert_eq!((a.drum_pos(t), kit(&a)), (DrumPos::Kit(3), 3));
}

#[test]
fn plug_in_opens_the_chooser_and_reaches_the_drum_synth_and_a_kit_puts_the_sampler_back() {
    let mut a = app();
    let t = a.studio.drums;
    send(&mut a, DrumSwitchMsg::Pick(DrumPos::Plugin));
    assert_eq!(a.view.popup, Some(Popup::PanelDrumInstrument), "from the sampler: the chooser");
    // Every built-in drum instrument the header's dropdown offered, other than the sampler, is
    // in the chooser (the hosted ones follow them).
    let others: Vec<String> =
        a.builtin.iter().filter(|p| crate::model::drums::is_drum_kit(&p.id) && p.id != DRUM_SAMPLER).map(|p| p.id.clone()).collect();
    assert!(others.iter().any(|p| p == DRUM_SYNTH), "{others:?}");
    send(&mut a, DrumSwitchMsg::Plugin(DRUM_SYNTH.into()));
    assert_eq!(a.view.popup, None);
    assert_eq!(a.studio.instrument(t).as_deref(), Some(DRUM_SYNTH));
    assert_eq!(a.drum_pos(t), DrumPos::Plugin);
    // Off and plug-in again: the drum synth back on, no chooser.
    send(&mut a, DrumSwitchMsg::Pick(DrumPos::Off));
    send(&mut a, DrumSwitchMsg::Pick(DrumPos::Plugin));
    assert_eq!((a.drum_pos(t), a.view.popup), (DrumPos::Plugin, None));
    send(&mut a, DrumSwitchMsg::Pick(DrumPos::Kit(1)));
    assert_eq!(a.studio.instrument(t).as_deref(), Some(DRUM_SAMPLER), "a kit: the sampler back");
    assert_eq!(a.drum_pos(t), DrumPos::Kit(1));
}

#[test]
fn custom_on_the_switch_is_custom_on_the_header() {
    let mut a = app();
    let t = a.studio.drums;
    send(&mut a, DrumSwitchMsg::Pick(DrumPos::Kit(CUSTOM_KIT)));
    assert_eq!(kit(&a), CUSTOM_KIT);
    assert!(a.on_custom(t));
    assert_eq!(a.drum_pos(t), DrumPos::Kit(CUSTOM_KIT));
}
