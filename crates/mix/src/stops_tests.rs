//! Tracks stopped and started on the bar (tangents fork), played through the engine: a stop
//! silences at once and lets the instrument's release ring, an armed track comes in on the bar
//! line's own sample, what runs on the free clock starts from its beginning there, and the
//! switch is apart from mute and solo.

use super::*;
use craft_audio::AudioBuffer;
use soundcraft_model::{Insert, SourceAudio, SourceId};
use std::sync::{Arc, Mutex};

const SR: usize = 48_000;
/// One bar at the default 120 bpm, 4/4.
const BAR: i64 = 96_000;
const SOURCE: SourceId = SourceId(906);

/// An audio track playing a ramp (sample `i` is `0.1 + 0.8 * i / frames`) from 0, `frames` long.
fn ramp_session(frames: usize) -> (Session, TrackId, Vec<f32>) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let ramp: Vec<f32> = (0..frames).map(|i| 0.1 + 0.8 * i as f32 / frames as f32).collect();
    s.pool.insert(SOURCE, Arc::new(SourceAudio::new(AudioBuffer { sample_rate: SR as u32, channels: vec![ramp.clone()] })));
    let id = s.new_clip_id();
    if let Some(pl) = s.track_mut(t).and_then(|t| t.playlist_mut()) {
        pl.clips.push(Clip::audio(id, "ramp", SOURCE, 0, 0, frames as i64));
    }
    (s, t, ramp)
}

/// Plays `s` from 0 in blocks of `block`, looping over `0..loop_end`, the free clock running
/// on; `at(eng, clock)` runs before each block. The left output.
fn play(s: &Session, eng: &mut MixEngine, block: usize, loop_end: Option<i64>, total: usize, mut at: impl FnMut(&mut MixEngine, i64)) -> Vec<f32> {
    let mut out = vec![vec![0.0; block]; 2];
    let (mut pos, mut clock, mut got) = (0i64, 0i64, Vec::new());
    while got.len() < total {
        if loop_end.is_some_and(|e| pos >= e) {
            pos = 0;
        }
        let n = loop_end.map_or(block, |e| block.min((e - pos) as usize));
        at(eng, clock);
        eng.free_clock = Some(clock);
        eng.render(s, pos, n, &mut out);
        got.extend_from_slice(&out[0][..n]);
        pos += n as i64;
        clock += n as i64;
    }
    got.truncate(total);
    got
}

fn engine(block: usize, stops: &Arc<Stops>) -> MixEngine {
    let mut eng = MixEngine::new(SR as f32, block);
    eng.stops = Some(Arc::clone(stops));
    eng
}

fn first_sound(x: &[f32]) -> Option<usize> {
    x.iter().position(|v| v.abs() > 1e-6)
}

#[test]
fn a_stop_fades_audio_out_within_a_block() {
    let (s, t, _) = ramp_session(3 * SR);
    let stops = Arc::new(Stops::new());
    let mut eng = engine(512, &stops);
    let at = 20 * 512;
    let out = play(&s, &mut eng, 512, None, at as usize + 2048, |_, clock| {
        if clock == at {
            stops.stop(t);
        }
    });
    let fade = (FADE_OUT_SECS * SR as f64) as usize;
    assert!(out[at as usize - 1] > 0.1, "playing up to the stop");
    assert!(out[at as usize] > 0.0 && out[at as usize] < out[at as usize - 1], "it fades, no click");
    assert!(out[at as usize + fade + 1..].iter().all(|x| *x == 0.0), "silent {fade} samples on");
    let steps = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(steps < 0.01, "no step larger than {steps}");
}

#[test]
fn an_armed_track_comes_in_on_the_bar_lines_own_sample() {
    // Blocks of 333 put the bar line in the middle of a block.
    let (s, t, _) = ramp_session(3 * SR);
    let heard = play(&s, &mut MixEngine::new(SR as f32, 333), 333, None, BAR as usize + 4000, |_, _| {});
    let stops = Arc::new(Stops::new());
    stops.stop(t);
    let mut eng = engine(333, &stops);
    let out = play(&s, &mut eng, 333, None, BAR as usize + 4000, |_, clock| {
        if clock == 333 * 100 {
            stops.start(t, true);
        }
    });
    assert_eq!(stops.phase(t), Phase::Landed { origin: BAR, ahead: 0 });
    assert_eq!(first_sound(&out), Some(BAR as usize), "exactly on bar 2");
    // The clip on the timeline comes in where the timeline is, faded in over 2 ms.
    let fade = (FADE_IN_SECS * SR as f64) as usize;
    let i = BAR as usize + fade + 10;
    assert!((out[i] - heard[i]).abs() < 1e-6);
    assert!(out[BAR as usize] < heard[BAR as usize] && out[BAR as usize] > 0.0);
}

#[test]
fn keep_playing_one_shots_and_bar_locked_loops_start_from_their_beginning_at_the_bar() {
    for locked in [false, true] {
        let (s, t, ramp) = ramp_session(SR);
        let free = Arc::new(FreeRun::default());
        if locked {
            free.set_locked(t, Some(0));
        } else {
            free.set(t, Some(true));
        }
        let stops = Arc::new(Stops::new());
        stops.stop(t);
        let mut eng = engine(256, &stops);
        eng.free_run = Some(Arc::clone(&free));
        // A 2-bar loop; armed in the middle of the third bar played (the loop's second pass).
        let out = play(&s, &mut eng, 256, Some(2 * BAR), (4 * BAR) as usize, |_, clock| {
            if clock == 256 * 867 {
                stops.start(t, true);
            }
        });
        let land = 3 * BAR as usize;
        assert_eq!(first_sound(&out), Some(land), "locked {locked}: on the next bar");
        for k in [200usize, 5_000, 40_000] {
            // A mono track in the middle of a stereo mix: -3 dB a side.
            let want = ramp[k] * db_to_gain(-3.0);
            assert!((out[land + k] - want).abs() < 1e-5, "locked {locked}: from its beginning ({k}: {} vs {want})", out[land + k]);
        }
    }
}

/// An instrument that logs the notes it is told: (on, offset, pitch).
struct Log {
    inner: Box<dyn soundcraft_dsp::Plugin>,
    heard: Arc<Mutex<Vec<(bool, usize, u8)>>>,
}

impl soundcraft_dsp::Plugin for Log {
    fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
        self.inner.info()
    }
    fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
        self.inner.prepare(sr, mb, ch);
    }
    fn reset(&mut self) {
        self.inner.reset();
    }
    fn set_param(&mut self, id: &str, v: f32) -> bool {
        self.inner.set_param(id, v)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.inner.param(id)
    }
    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        self.inner.process(io, frames);
    }
    fn note_on(&mut self, offset: usize, note: u8, _velocity: u8) {
        self.heard.lock().unwrap().push((true, offset, note));
    }
    fn note_off(&mut self, offset: usize, note: u8) {
        self.heard.lock().unwrap().push((false, offset, note));
    }
}

/// An instrument track with `notes` (pitch, channel, start tick, length) in one clip `len` long,
/// played by a logging instrument.
fn logged(notes: &[(u8, u8, i64, i64)], len: i64, block: usize) -> (Session, TrackId, MixEngine, Arc<Mutex<Vec<(bool, usize, u8)>>>) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    s.track_mut(t).unwrap().instrument = Some(Insert::new("clap:test.log"));
    let mut seq = soundcraft_midi::Sequence::default();
    for &(pitch, channel, start, length) in notes {
        seq.notes.push(soundcraft_midi::Note { pitch, velocity: 100, release_velocity: 64, channel, start, length });
    }
    let cid = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(cid, "m", 0, len, seq));
    let heard = Arc::new(Mutex::new(Vec::new()));
    let log = Log { inner: soundcraft_dsp::create("gain").unwrap(), heard: Arc::clone(&heard) };
    let mut eng = MixEngine::new(SR as f32, block);
    eng.set_external_instances(true);
    eng.adopt(vec![PreparedInstance { track: t, slot: INSTRUMENT_SLOT, id: "clap:test.log".into(), ch: 2, plugin: Box::new(log) }]);
    (s, t, eng, heard)
}

#[test]
fn a_stop_ends_held_notes_at_once_also_on_midi_out_and_nothing_new_is_struck() {
    // A whole-bar note, then one on beat 3 (tick 1920).
    let (s, t, mut eng, heard) = logged(&[(60, 0, 0, 3840), (64, 0, 1920, 480)], BAR, 512);
    let out = Arc::new(MidiOut::new());
    out.set(t, Some(OutFlags { send: true, internal: true }));
    eng.midi_out = Some(Arc::clone(&out));
    eng.out_ns = Some(1.0);
    let stops = Arc::new(Stops::new());
    eng.stops = Some(Arc::clone(&stops));
    let _ = play(&s, &mut eng, 512, None, 20 * 512, |_, clock| {
        if clock == 10 * 512 {
            stops.stop(t);
        }
    });
    assert_eq!(*heard.lock().unwrap(), vec![(true, 0, 60), (false, 0, 60)], "the note ended at the stop; beat 3's not struck");
    let mut sent = Vec::new();
    out.drain(|_, _, m| sent.push(m));
    assert!(sent.contains(&[0x80, 60, 0]), "MIDI out ends it too: {sent:?}");
    assert!(!sent.iter().any(|m| m[0] == 0x90 && m[1] == 64));
}

#[test]
fn a_stopped_synth_rings_out_with_its_own_release() {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let mut seq = soundcraft_midi::Sequence::default();
    seq.notes.push(soundcraft_midi::Note { pitch: 60, velocity: 100, release_velocity: 64, channel: 0, start: 0, length: 3840 });
    let cid = s.new_clip_id();
    let mut ins = Insert::new("subtractive_synth");
    ins.params.insert("amp_release".into(), 300.0);
    if let Some(tr) = s.track_mut(t) {
        tr.instrument = Some(ins);
        tr.playlist_mut().unwrap().clips.push(Clip::midi(cid, "n", 0, BAR, seq));
    }
    let stops = Arc::new(Stops::new());
    let mut eng = engine(480, &stops);
    let at = 50 * 480;
    let out = play(&s, &mut eng, 480, None, 90_000, |_, clock| {
        if clock == at {
            stops.stop(t);
        }
    });
    let peak = |r: std::ops::Range<usize>| out[r].iter().fold(0.0f32, |p, x| p.max(x.abs()));
    let before = peak(at as usize - 4800..at as usize);
    assert!(before > 0.01);
    assert!(peak(at as usize + 2400..at as usize + 4800) > before * 0.1, "it rings out, not cut");
    assert!(peak(80_000..90_000) < 1e-3, "then it is silent");
}

#[test]
fn an_evolving_pattern_begins_its_first_pass_where_it_comes_in() {
    // Three passes of a one-bar arrangement: pitch 60, then 61, then 62 on each bar's start.
    let pass = 3840;
    let notes = [(60, 13, 0, 480), (61, 13, pass, 480), (62, 13, 2 * pass, 480)];
    let (s, t, mut eng, heard) = logged(&notes, BAR, 500);
    let free = Arc::new(FreeRun::default());
    free.set_passes(t, Some((3, pass)));
    eng.free_run = Some(free);
    let stops = Arc::new(Stops::new());
    stops.stop(t);
    eng.stops = Some(Arc::clone(&stops));
    // Armed in the second pass: it comes in on the third, which plays its first.
    let _ = play(&s, &mut eng, 500, Some(BAR), 5 * BAR as usize, |_, clock| {
        if clock == BAR + 500 * 20 {
            stops.start(t, true);
        }
    });
    let on: Vec<u8> = heard.lock().unwrap().iter().filter(|e| e.0).map(|e| e.2).collect();
    assert_eq!(on, vec![60, 61, 62], "from its first pass on the bar it came in on");
}

#[test]
fn an_instruments_notes_come_in_on_the_bar_not_before() {
    // Notes on every beat; blocks of 700 put bar 2 inside a block.
    let notes: Vec<(u8, u8, i64, i64)> = (0..8).map(|b| (60 + b as u8, 0, b * 960, 240)).collect();
    let (s, t, mut eng, heard) = logged(&notes, 2 * BAR, 700);
    let stops = Arc::new(Stops::new());
    stops.stop(t);
    eng.stops = Some(Arc::clone(&stops));
    let _ = play(&s, &mut eng, 700, None, 2 * BAR as usize, |_, clock| {
        if clock == 700 * 3 {
            stops.start(t, true);
        }
    });
    let on: Vec<(usize, u8)> = heard.lock().unwrap().iter().filter(|e| e.0).map(|e| (e.1, e.2)).collect();
    assert_eq!(on.first(), Some(&((BAR % 700) as usize, 64)), "beat 1 of bar 2, at its own frame");
    assert_eq!(on.len(), 4);
}

#[test]
fn stop_is_apart_from_mute_and_solo_and_a_restart_settles_it() {
    let (mut s, a, _) = ramp_session(SR);
    let b = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let id = s.new_clip_id();
    s.track_mut(b).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(id, "b", SOURCE, 0, 0, SR as i64));
    let stops = Arc::new(Stops::new());
    let level = |s: &Session| {
        let mut eng = engine(512, &stops);
        let out = play(s, &mut eng, 512, None, 4096, |_, _| {});
        out[2000]
    };
    let both = level(&s);
    // A stopped track that is soloed is still silent, and its solo still silences the other.
    stops.stop(a);
    s.track_mut(a).unwrap().mixer.solo = true;
    assert_eq!(level(&s), 0.0);
    s.track_mut(a).unwrap().mixer.solo = false;
    assert!((level(&s) - both / 2.0).abs() < 1e-3, "only b");
    // Muting does not start or stop anything; starting a muted track leaves it muted.
    s.track_mut(a).unwrap().mixer.mute = true;
    stops.start(a, false);
    assert_eq!(stops.phase(a), Phase::Playing);
    assert!((level(&s) - both / 2.0).abs() < 1e-3, "a is muted");
    // Armed when the transport starts again: it plays with the rest.
    stops.stop(a);
    stops.start(a, true);
    let mut eng = engine(512, &stops);
    eng.reset();
    assert_eq!(stops.phase(a), Phase::Playing);
}

#[test]
fn a_tempo_change_moves_landed_origins_with_the_free_clock_but_not_a_clock_of_their_own() {
    let stops = Stops::default();
    let (a, b, c) = (TrackId(1), TrackId(2), TrackId(3));
    for t in [a, b, c] {
        assert!(stops.stop(t));
        stops.start(t, true);
        // Came in on the bar line at 2 * BAR, the free clock a pass (BAR) ahead of the timeline.
        stops.land(t, 3 * BAR, BAR);
    }
    stops.start(c, false);
    // Slower by half: every sample is twice as far on.
    stops.retime(|x| 2 * x, |t| t == b);
    assert_eq!(stops.phase(a), Phase::Landed { origin: 6 * BAR, ahead: 2 * BAR }, "same bar, same pass");
    assert_eq!(stops.phase(b), Phase::Landed { origin: 3 * BAR, ahead: BAR }, "a keep-playing one-shot's own clock");
    assert_eq!(stops.phase(c), Phase::Playing, "one that plays has no origin to move");
}

/// Note-ons and note-offs heard, in order: (on, pitch).
fn heard_seq(heard: &Arc<Mutex<Vec<(bool, usize, u8)>>>) -> Vec<(bool, u8)> {
    heard.lock().unwrap().iter().map(|e| (e.0, e.2)).collect()
}

#[test]
fn a_part_window_plays_through_the_loop_wraps_and_ends_its_notes_at_its_edge() {
    // A four-bar part: pitch 60 + bar on each bar's first beat, under a one-bar arrangement.
    let notes: Vec<(u8, u8, i64, i64)> = (0..4).map(|b| (60 + b as u8, 0, b * 3840, 960)).collect();
    let (s, t, mut eng, heard) = logged(&notes, 4 * BAR, 500);
    let free = Arc::new(FreeRun::default());
    assert!(free.set_part(t, Some(PartWindow { from: 0, len: 4 * 3840, anchor: 0, free: true })));
    eng.free_run = Some(Arc::clone(&free));
    let _ = play(&s, &mut eng, 500, Some(BAR), 8 * BAR as usize, |_, _| {});
    let on: Vec<u8> = heard_seq(&heard).into_iter().filter(|e| e.0).map(|e| e.1).collect();
    assert_eq!(on, vec![60, 61, 62, 63, 60, 61, 62, 63], "its whole length, round and round, the arrangement wrapping under it");
    // A window of bars 2 and 3, and a note across its end: cut there, every on has its off.
    let notes = [(61, 0, 3840, 960), (62, 0, 2 * 3840 + 2880, 3840)];
    let (s, t, mut eng, heard) = logged(&notes, 4 * BAR, 500);
    let free = Arc::new(FreeRun::default());
    free.set_part(t, Some(PartWindow { from: 3840, len: 2 * 3840, anchor: 0, free: true }));
    eng.free_run = Some(free);
    let _ = play(&s, &mut eng, 500, Some(BAR), 4 * BAR as usize, |_, _| {});
    let seq = heard_seq(&heard);
    assert_eq!(seq, vec![(true, 61), (false, 61), (true, 62), (false, 62), (true, 61), (false, 61), (true, 62), (false, 62)], "{seq:?}");
}

#[test]
fn a_part_window_shorter_than_the_arrangement_tiles_from_its_anchor_on_the_timeline() {
    let notes: Vec<(u8, u8, i64, i64)> = (0..4).map(|b| (60 + b as u8, 0, b * 3840, 960)).collect();
    let (s, t, mut eng, heard) = logged(&notes, 4 * BAR, 512);
    let free = Arc::new(FreeRun::default());
    // Bar 3 of the part, one bar long, from the timeline's start, in a two-bar arrangement.
    free.set_part(t, Some(PartWindow { from: 2 * 3840, len: 3840, anchor: 0, free: false }));
    eng.free_run = Some(Arc::clone(&free));
    let _ = play(&s, &mut eng, 512, Some(2 * BAR), 4 * BAR as usize, |_, _| {});
    let on: Vec<u8> = heard_seq(&heard).into_iter().filter(|e| e.0).map(|e| e.1).collect();
    assert_eq!(on, vec![62, 62, 62, 62]);
    // Moved while playing (the window slides a bar later): heard from the next note on.
    let heard2 = Arc::clone(&heard);
    heard2.lock().unwrap().clear();
    let _ = play(&s, &mut eng, 512, Some(2 * BAR), 2 * BAR as usize, |_, clock| {
        if clock == 512 * 10 {
            free.set_part(t, Some(PartWindow { from: 3 * 3840, len: 3840, anchor: 0, free: false }));
        }
    });
    let seq = heard_seq(&heard2);
    assert_eq!(seq.iter().filter(|e| e.0).map(|e| e.1).collect::<Vec<_>>(), vec![62, 63]);
    // Nothing left on (an extra note-off for a note the move skipped is harmless).
    let mut on = std::collections::BTreeSet::new();
    for (o, p) in &seq {
        if *o {
            on.insert(*p)
        } else {
            on.remove(p)
        };
    }
    assert!(on.is_empty(), "left on: {on:?} in {seq:?}");
    assert_eq!(seq[..2], [(true, 62), (false, 62)], "the old window's note ends at the move");
}

#[test]
fn notes_sent_to_a_part_play_on_the_timeline_whatever_its_window() {
    // A four-bar part under a one-bar arrangement, and a note a shape sends to beat 3 of the
    // arrangement (generated, see `PATTERN_CHANNELS`), as long as to near the wrap.
    let mut notes: Vec<(u8, u8, i64, i64)> = (0..4).map(|b| (60 + b as u8, 0, b * 3840, 960)).collect();
    notes.push((40, 14, 1920, 960));
    let (s, t, mut eng, heard) = logged(&notes, 4 * BAR, 500);
    let free = Arc::new(FreeRun::default());
    free.set_part(t, Some(PartWindow { from: 0, len: 4 * 3840, anchor: 0, free: true }));
    eng.free_run = Some(Arc::clone(&free));
    let _ = play(&s, &mut eng, 500, Some(BAR), 4 * BAR as usize, |_, _| {});
    let seq = heard_seq(&heard);
    let want: Vec<(bool, u8)> = (60..64u8).flat_map(|p| [(true, p), (false, p), (true, 40), (false, 40)]).collect();
    assert_eq!(seq, want, "the part's bars in turn, the sent note in every pass");
    // The window's end cuts its own note, not the sent one sounding over it.
    let notes = [(61, 0, 0, 3840), (40, 14, 1920, 2880)];
    let (s, t, mut eng, heard) = logged(&notes, 4 * BAR, 500);
    let free = Arc::new(FreeRun::default());
    free.set_part(t, Some(PartWindow { from: 0, len: 2880, anchor: 0, free: false }));
    eng.free_run = Some(free);
    let _ = play(&s, &mut eng, 500, None, 2 * BAR as usize, |_, _| {});
    let sent: Vec<(bool, usize)> = heard.lock().unwrap().iter().filter(|e| e.2 == 40).map(|e| (e.0, e.1)).collect();
    assert_eq!(sent.iter().map(|e| e.0).collect::<Vec<_>>(), [true, false], "struck once, let go once: {sent:?}");
    let own = heard_seq(&heard).into_iter().filter(|e| e.1 == 61).count();
    assert!(own >= 4, "the part's own goes round under it");
}
