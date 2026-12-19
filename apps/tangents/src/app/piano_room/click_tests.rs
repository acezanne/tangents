//! The room's metronome and its output, as a device runs them: the click once a beat, the
//! piano not cut by it, nothing of the default project's drums, and the room's player on the
//! output chosen in the settings.

use super::RoomMsg;
use crate::app::devices::AudioMsg;
use crate::app::scoped::Scoped;
use crate::app::{Message, Projects, Tangents};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RATE: f64 = 48_000.0;
/// The made-up output clock at the room's time 0 (ns).
const BASE: u64 = 1_000_000_000_000;

fn entered() -> Tangents {
    crate::piano_samples::ensure(true);
    let (studio, projects, _) = Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    a
}

fn ns(t: f64) -> u64 {
    BASE + (t * 1e9).round() as u64
}

/// The room run as on a device from the room's time `from` for `secs`: the output's callbacks
/// of `frames` frames (each heard a buffer and 5 ms after it is asked for) between the app's
/// frames (60 a second), the click kept on the playhead at each frame. What was heard, and
/// the transport's place after each callback.
fn on_device(a: &mut Tangents, frames: usize, from: f64, secs: f64) -> (Vec<f32>, Vec<i64>) {
    let buffer = frames as f64 / RATE;
    let (mut t_out, mut t_ui) = (from, from);
    let (mut heard, mut places) = (Vec::new(), Vec::new());
    while t_out < from + secs {
        if t_out <= t_ui {
            let d = a.room.sound.as_mut().and_then(|s| s.driver.as_mut()).expect("tests drive the room's player");
            let out = d.render_at(frames, ns(t_out + buffer + 0.005));
            heard.extend(out.chunks(2).map(|f| f[0]));
            places.push(Scoped::alt(&a.player).unwrap().position());
            t_out += buffer;
        } else {
            a.room.time = t_ui as f32;
            a.room_click_sync_at(ns(t_ui));
            t_ui += 1.0 / 60.0;
        }
    }
    (heard, places)
}

/// Where a click starts: over `level` after 10 ms under it.
fn onsets(x: &[f32], level: f32) -> Vec<usize> {
    let mut out = Vec::new();
    let mut quiet = usize::MAX;
    for (i, v) in x.iter().enumerate() {
        if v.abs() > level {
            if quiet >= 480 {
                out.push(i);
            }
            quiet = 0;
        } else {
            quiet = quiet.saturating_add(1);
        }
    }
    out
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

#[test]
fn the_click_sounds_once_a_beat_on_a_large_device_buffer() {
    for frames in [256, 2048] {
        let mut a = entered();
        a.room.time = 1.0;
        let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
        let (heard, places) = on_device(&mut a, frames, 1.0, 4.0);
        assert!(places.windows(2).all(|w| w[1] > w[0]), "{frames} frames: the click's transport runs on, never put back");
        let level = peak(&heard) * 0.25;
        let clicks = onsets(&heard, level);
        let beats = heard.len().div_ceil(24_000);
        assert_eq!(clicks.len(), beats, "{frames} frames: one click a beat, at {clicks:?}");
        for (k, at) in clicks.iter().enumerate() {
            assert!(at.abs_diff(k * 24_000) < 64, "{frames} frames: beat {k} at {at}");
        }
    }
}

#[test]
fn a_note_held_while_the_metronome_runs_is_not_cut() {
    let ring = |metronome: bool| {
        let mut a = entered();
        a.room.click_level = 0.0;
        a.room.time = 1.0;
        if metronome {
            let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
        }
        let _ = a.update(Message::Room(RoomMsg::Pointer(crate::ui::room3d::Input::Down(60, 110))));
        let (heard, _) = on_device(&mut a, 2048, 1.0, 2.0);
        // The level each 50 ms.
        heard.chunks(2400).map(peak).collect::<Vec<f32>>()
    };
    let (alone, with) = (ring(false), ring(true));
    assert!(alone[4] > 0.05 && alone[30] > 0.005, "the piano rings on: {alone:?}");
    for k in 4..alone.len() {
        assert!(with[k] > alone[k] * 0.5, "the metronome leaves it ringing ({} s): {with:?} against {alone:?}", k as f32 * 0.05);
    }
}

#[test]
fn the_metronome_plays_nothing_of_the_default_projects_drums() {
    let mut a = entered();
    let s = Scoped::alt(&a.studio).unwrap();
    assert!(s.drum_tracks().iter().all(|d| s.drum_hits_of(d.track).is_empty()), "the room's document has no drum pattern");
    // The click as quiet as it goes: what is left would be the kicks.
    a.room.click_level = 0.0;
    a.room.time = 1.0;
    let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
    let (heard, _) = on_device(&mut a, 512, 1.0, 2.5);
    assert!(peak(&heard) < 0.01, "only the click: {}", peak(&heard));
}

#[test]
fn an_output_chosen_in_the_settings_reaches_the_rooms_player_in_and_out_of_the_room() {
    let mut a = entered();
    a.room.time = 1.0;
    let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
    let scope = |a: &Tangents| Scoped::alt(&a.player).unwrap().scope();
    let (main, room) = (Scoped::main(&a.player).scope(), scope(&a));
    let _ = a.update(Message::Devices(AudioMsg::Output(Some("an interface".into()))));
    assert!(!Arc::ptr_eq(&Scoped::main(&a.player).scope(), &main), "the project's player opened again");
    assert!(!Arc::ptr_eq(&scope(&a), &room), "the room's player opened again on the new output");
    // The new one plays the piano and the click.
    assert!(a.room.click_running && Scoped::alt(&a.player).unwrap().is_playing(), "the click runs on");
    let _ = a.update(Message::Room(RoomMsg::Pointer(crate::ui::room3d::Input::Down(60, 110))));
    let (heard, _) = on_device(&mut a, 512, 1.0, 0.5);
    assert!(peak(&heard) > 0.01, "the piano on the new player ({})", peak(&heard));
    // Leaving (the room slides away, its piano rings on): it follows too.
    let _ = a.update(Message::Room(RoomMsg::Leave));
    let room = scope(&a);
    let _ = a.update(Message::Devices(AudioMsg::Output(Some("another".into()))));
    assert!(!Arc::ptr_eq(&scope(&a), &room), "the room's player follows while it slides away");
    let _ = a.update(Message::Tick(Instant::now() + Duration::from_secs(2)));
    assert!(Scoped::alt(&a.player).is_none() && a.room.sound.is_none());
    let _ = a.update(Message::Devices(AudioMsg::Output(None)));
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    assert!(Scoped::alt(&a.player).is_some(), "back in the room: a player of its own again");
}
