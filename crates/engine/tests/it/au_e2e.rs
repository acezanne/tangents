//! Apple's own Audio Units (they ship with macOS) through the whole stack, like `clap_e2e` does
//! with the CLAP fixture: an effect insert renders in a mixdown, follows its automation lane and
//! plays from its saved state; an instrument plays a MIDI clip. Skips (passes) when a unit is
//! missing.

use craft_audio::AudioBuffer;
use serde_json::json;
use soundcraft_engine::Engine;
use soundcraft_model::{ChannelFormat, Clip, SourceAudio, SourceId, TrackId, TrackKind};
use soundcraft_time::Range;
use std::sync::Arc;

const LOWPASS: &str = "au:aufx:lpas:appl";
const DLS: &str = "au:aumu:dls :appl";
const LEN: usize = 96_000;

fn available(id: &str) -> bool {
    let ok = soundcraft_au_host::scan().iter().any(|d| d.id == id);
    if !ok {
        eprintln!("{id} not installed; skipping");
    }
    ok
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// A mono audio track playing an 8 kHz tone for two seconds.
fn tone_track(e: &mut Engine) -> TrackId {
    let s = e.session_mut();
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let tone = (0..LEN).map(|i| (std::f32::consts::TAU * 8_000.0 * i as f32 / 48_000.0).sin() * 0.5).collect();
    s.pool.insert(SourceId(91), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![tone] })));
    let id = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(id, "tone", SourceId(91), 0, 0, LEN as i64));
    t
}

fn render(e: &Engine) -> Vec<f32> {
    soundcraft_mix::render_range(e.session(), Range::new(0, LEN as i64), 512).swap_remove(0)
}

#[test]
fn lowpass_insert_renders_follows_automation_and_plays_its_saved_state() {
    if !available(LOWPASS) {
        return;
    }
    let cutoff = soundcraft_au_host::plugin_info(LOWPASS).unwrap().params.iter().find(|p| p.unit == soundcraft_dsp::Unit::Hz).unwrap().id;
    let mut e = Engine::default();
    let t = tone_track(&mut e);
    let dry = rms(&render(&e)[24_000..72_000]);
    assert!(dry > 0.1, "{dry}");

    // A closed cutoff takes the tone out.
    e.execute("mix.insert", &json!({"track": t.0, "plugin": LOWPASS, "params": {cutoff: 200.0}})).unwrap();
    let closed = rms(&render(&e)[24_000..72_000]);
    assert!(closed < 0.1 * dry, "dry {dry}, cutoff 200 Hz {closed}");

    // A lane: open for the first second, closed from then on.
    for (at, value) in [(0, 20_000.0), (44_000, 20_000.0), (48_000, 200.0)] {
        e.execute("automation.set_point", &json!({"track": t.0, "param": format!("plugin:0:{cutoff}"), "at": at, "value": value})).unwrap();
    }
    let out = render(&e);
    let (open, shut) = (rms(&out[12_000..40_000]), rms(&out[60_000..90_000]));
    assert!(open > 0.5 * dry && shut < 0.1 * open, "lane open {open}, then closed {shut}");

    // The plugin's own state (cutoff 200 Hz, set behind the session's back as its window
    // would) is stored on the insert and restored for a mixdown with no params or lanes.
    let mut e = Engine::default();
    let t = tone_track(&mut e);
    e.execute("mix.insert", &json!({"track": t.0, "plugin": LOWPASS})).unwrap();
    e.session_mut().track_mut(t).unwrap().mixer.inserts[0].as_mut().unwrap().params.clear();
    let default = rms(&render(&e)[24_000..72_000]);
    let mut p = soundcraft_mix::create_instance(LOWPASS, None, 48_000.0, 512, 1).unwrap().plugin;
    assert!(p.set_param(cutoff, 200.0));
    let blob = p.save_state().unwrap();
    e.execute("mix.insert_state", &json!({"track": t.0, "slot": 0, "state": soundcraft_model::b64::encode(&blob)})).unwrap();
    let restored = rms(&render(&e)[24_000..72_000]);
    assert!(restored < 0.1 * default, "default {default}, from the saved state {restored}");
}

#[test]
fn dls_instrument_plays_a_midi_clip_in_a_mixdown() {
    if !available(DLS) {
        return;
    }
    let mut e = Engine::default();
    let r = e.execute("track.new", &json!({"kind": "instrument", "instrument": DLS})).unwrap();
    let track = r["tracks"][0].as_u64().unwrap();
    let r = e.execute("midi.new_clip", &json!({"track": track, "start": 0, "length": LEN})).unwrap();
    let clip = r["clip"].as_u64().unwrap();
    // 960 ticks are 24000 samples at 120 bpm: the note is held from 24000 to 48000.
    e.execute("midi.note_add", &json!({"clip": clip, "pitch": 60, "start_ticks": 960, "length_ticks": 960, "velocity": 110})).unwrap();
    let out = render(&e);
    let (before, held) = (rms(&out[..20_000]), rms(&out[26_000..46_000]));
    assert!(before < 1e-4 && held > 1e-3, "before the note {before}, while held {held}");
}
