//! Micro-timing: the bounds of a manual offset, the override, and the scheduling playing it the
//! same live in any blocks, bounced and round a loop.

use super::*;
use crate::{INSTRUMENT_SLOT, MixEngine, PreparedInstance, RangeRender, Swing};
use soundcraft_dsp::Plugin;
use soundcraft_midi::Sequence;
use soundcraft_model::{ChannelFormat, ClipContent, Insert, TrackKind};
use soundcraft_time::{Range, TICKS_PER_QUARTER};
use std::sync::{Arc, Mutex};

const Q: i64 = TICKS_PER_QUARTER;
const SR: f64 = 48_000.0;
/// Two bars at 120 bpm, 48 kHz.
const LEN: i64 = 192_000;
/// A quarter at 120 bpm, 48 kHz (samples).
const BEAT: i64 = 24_000;

fn room(prev: Option<Samples>, next: Option<Samples>) -> Room {
    Room { written: 48_000, prev, next, floor: 0, horizon: LEN }
}

#[test]
fn an_offset_is_kept_to_a_tenth_of_a_ms_within_the_cap_and_none_at_zero() {
    assert_eq!(kept_ms(7.04), Some(7.0));
    assert_eq!(kept_ms(-250.0), Some(-MAX_MS));
    assert_eq!(kept_ms(0.0), None);
    assert_eq!(kept_ms(0.04), None);
    assert_eq!(kept_ms(f64::NAN), None);
}

#[test]
fn the_cap_and_half_the_way_to_a_neighbour_of_the_pitch() {
    // Free: the offset as asked, at most 100 ms (4800 samples) either way.
    assert_eq!(clamp(10.0, &room(None, None), SR), 480);
    assert_eq!(clamp(-10.0, &room(None, None), SR), -480);
    assert_eq!(clamp(500.0, &room(None, None), SR), 4800);
    assert_eq!(clamp(-500.0, &room(None, None), SR), -4800);
    // A neighbour 2000 samples away: just under half of it.
    assert_eq!(clamp(100.0, &room(None, Some(50_000)), SR), 980);
    assert_eq!(clamp(-100.0, &room(Some(46_000), None), SR), -980);
    // Two neighbours nudged towards each other as far as they go never meet.
    let a = Room { written: 48_000, prev: None, next: Some(48_100), floor: 0, horizon: LEN };
    let b = Room { written: 48_100, prev: Some(48_000), next: None, floor: 0, horizon: LEN };
    assert!(48_000 + clamp(100.0, &a, SR) < 48_100 + clamp(-100.0, &b, SR));
}

#[test]
fn never_before_the_start_nor_at_or_past_the_end() {
    let start = Room { written: 0, prev: None, next: None, floor: 0, horizon: LEN };
    assert_eq!(clamp(-20.0, &start, SR), 0, "the arrangement's first note cannot come earlier");
    let near = Room { written: 1000, ..start };
    assert_eq!(clamp(-40.0, &near, SR), -1000);
    let last = Room { written: LEN - 100, ..start };
    assert_eq!(clamp(20.0, &last, SR), 99, "stays inside the loop");
    // Outside its room already (a note at the very end): it stays where it is.
    let out = Room { written: LEN, ..start };
    assert_eq!(clamp(20.0, &out, SR), 0);
}

#[test]
fn the_breakdown_says_what_moved_it() {
    let auto = Timing { swing: 100, touch: 50, warp: 0, manual: None };
    assert_eq!((auto.automatic(), auto.offset(), auto.sources()), (150, 150, SWING | TOUCH));
    let manual = Timing { manual: Some(-30), ..Timing::default() };
    assert_eq!((manual.offset(), manual.sources()), (-30, MANUAL));
    assert_eq!(Timing::default().sources(), 0);
}

// ---- as scheduled ----------------------------------------------------------------------------

type Heard = Arc<Mutex<Vec<(i64, u8, u8, bool)>>>;

/// tg-piano (its id and parameters) telling what reaches it.
struct Ears {
    inner: Box<dyn Plugin>,
    at: i64,
    heard: Heard,
}

impl Plugin for Ears {
    fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
        self.inner.info()
    }
    fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
        self.inner.prepare(sr, mb, ch);
    }
    fn reset(&mut self) {}
    fn set_param(&mut self, id: &str, v: f32) -> bool {
        self.inner.set_param(id, v)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.inner.param(id)
    }
    fn process(&mut self, _io: &mut [Vec<f32>], _frames: usize) {}
    fn set_transport(&mut self, t: &soundcraft_dsp::Transport) {
        self.at = t.samples;
    }
    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        self.heard.lock().unwrap().push((self.at + offset as i64, note, velocity, true));
    }
    fn note_off(&mut self, offset: usize, note: u8) {
        self.heard.lock().unwrap().push((self.at + offset as i64, note, 0, false));
    }
}

fn note(start: i64, length: i64, pitch: u8) -> Note {
    Note { pitch, velocity: 90, release_velocity: 64, channel: 0, start, length }
}

/// Sixteenths of a hat (42) over two bars, a kick (36) on each beat.
fn notes() -> Vec<Note> {
    let mut v: Vec<Note> = (0..32).map(|i| note(i * Q / 4, Q / 8, 42)).collect();
    v.extend((0..8).map(|i| note(i * Q, Q / 4, 36)));
    v.sort_by_key(|n| (n.start, n.pitch));
    v
}

/// Those notes on tg-piano at `autotouch`, with manual offsets `(start, pitch, ms)`.
fn session(autotouch: f32, nudges: &[(i64, u8, f64)]) -> Session {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let cid = s.new_clip_id();
    let tr = s.track_mut(t).unwrap();
    tr.playlist_mut().unwrap().clips.push(Clip::midi(cid, "m", 0, LEN, Sequence { notes: notes(), ..Default::default() }));
    let mut ins = Insert::new("clap:test.ears");
    ins.params.insert("autotouch".into(), autotouch);
    tr.instrument = Some(ins);
    for (start, pitch, ms) in nudges {
        s.edit.values.insert(note_key(cid, 0, *start, *pitch), *ms);
    }
    s
}

fn ears(s: &Session) -> (PreparedInstance, Heard) {
    let heard = Heard::default();
    let plugin = Ears { inner: soundcraft_dsp::create("tg-piano").unwrap(), at: 0, heard: Arc::clone(&heard) };
    (PreparedInstance { track: s.tracks[0].id, slot: INSTRUMENT_SLOT, id: "clap:test.ears".into(), ch: 2, plugin: Box::new(plugin) }, heard)
}

fn live(s: &Session, block: usize, swing: Option<f32>) -> Vec<(i64, u8, u8, bool)> {
    let mut eng = MixEngine::new(48_000.0, 1024);
    eng.set_external_instances(true);
    eng.swing = swing.map(|a| Arc::new(Swing::new(a)));
    let (inst, h) = ears(s);
    eng.adopt(vec![inst]);
    let mut pos = 0;
    while pos < LEN + 4_800 {
        let mut out = vec![vec![0.0f32; block]; 2];
        eng.render(s, pos, block, &mut out);
        pos += block as i64;
    }
    h.lock().unwrap().clone()
}

fn bounced(s: &Session, passes: u32) -> Vec<(i64, u8, u8, bool)> {
    let mut r = RangeRender::new(s, None, Range::new(0, LEN), 1024);
    if passes > 0 {
        r.set_passes(passes, 0);
    }
    r.engine().set_external_instances(true);
    let (inst, h) = ears(s);
    r.engine().adopt(vec![inst]);
    while r.next_block(s).is_some() {}
    h.lock().unwrap().clone()
}

fn ons(h: &[(i64, u8, u8, bool)]) -> Vec<(i64, u8)> {
    let mut v: Vec<_> = h.iter().filter(|e| e.3).map(|e| (e.0, e.1)).collect();
    v.sort_unstable();
    v
}

/// Where the hat nearest `near` sounds.
fn hat_at(v: &[(i64, u8)], near: i64) -> i64 {
    v.iter().filter(|e| e.1 == 42).map(|e| e.0).min_by_key(|t| (t - near).abs()).unwrap()
}

#[test]
fn a_manual_offset_moves_its_note_alone_the_same_live_in_any_blocks_and_bounced() {
    let s = session(0.0, &[(Q / 4, 42, 7.0), (Q, 42, -4.0)]);
    let a = ons(&live(&s, 512, None));
    assert_eq!(a, ons(&live(&s, 97, None)), "block size changes nothing");
    assert_eq!(a, ons(&bounced(&s, 0)), "live = bounce");
    assert_eq!(hat_at(&a, BEAT / 4), BEAT / 4 + 336, "7 ms late");
    assert_eq!(hat_at(&a, BEAT), BEAT - 192, "4 ms early");
    assert!(a.contains(&(BEAT, 36)), "the kick on the same beat stays");
    assert_eq!(a.len(), 40, "every note once");
}

#[test]
fn a_manual_offset_overrides_the_swing_and_the_touchs_lag() {
    let swung = ons(&live(&session(0.0, &[]), 512, Some(1.0)));
    // The off-beat sixteenth is half a sixteenth late (62.5 ms at 120 bpm, 3000 samples).
    assert_eq!(hat_at(&swung, BEAT / 4 + 3000), BEAT / 4 + 3000);
    let manual = ons(&live(&session(0.0, &[(Q / 4, 42, 7.0)]), 512, Some(1.0)));
    assert_eq!(hat_at(&manual, BEAT / 4), BEAT / 4 + 336, "written + manual, unswung");
    assert_eq!(hat_at(&manual, 3 * BEAT / 4 + 3000), 3 * BEAT / 4 + 3000, "the others swing on");
    // The touch: its lag goes, its velocity stays.
    let touched = live(&session(100.0, &[(Q, 42, -4.0)]), 512, None);
    let on = touched.iter().find(|e| e.3 && e.1 == 42 && (e.0 - BEAT).abs() < 2000).copied().unwrap();
    assert_eq!(on.0, BEAT - 192);
    assert_ne!(on.2, 90, "the touch's velocity still applies");
}

#[test]
fn neither_reordered_nor_doubled_nor_out_of_the_loop() {
    // Every hat pushed as far as it goes towards its neighbour, the first early, the last late.
    let mut nudges: Vec<(i64, u8, f64)> = (0..32).map(|i| (i * Q / 4, 42u8, if i % 2 == 0 { 100.0 } else { -100.0 })).collect();
    nudges[0].2 = -100.0;
    nudges[31].2 = 100.0;
    let s = session(0.0, &nudges);
    let a = ons(&live(&s, 256, None));
    let hats: Vec<i64> = a.iter().filter(|e| e.1 == 42).map(|e| e.0).collect();
    assert_eq!(hats.len(), 32);
    assert!(hats.windows(2).all(|w| w[0] < w[1]), "in order, none on another");
    assert_eq!(hats[0], 0, "not before the start");
    assert!(hats[31] < LEN, "not past the end");
    // Round the loop: each pass plays each note once, inside it.
    let once = ons(&bounced(&s, 0));
    let twice = ons(&bounced(&s, 2));
    assert_eq!(twice.len(), 2 * once.len());
    assert!(twice.iter().all(|t| t.0 >= 0 && t.0 < LEN));
    // Every note ends, no key struck while it sounds.
    let mut down = [false; 128];
    let mut ev = live(&s, 256, None);
    ev.sort_by_key(|e| (e.0, e.3));
    for (at, p, _, on) in ev {
        assert!(down[usize::from(p)] != on, "{p} twice at {at}");
        down[usize::from(p)] = on;
    }
    assert!(down.iter().all(|d| !d));
}

#[test]
fn place_gives_the_display_what_the_scheduling_plays() {
    let s = session(100.0, &[(Q, 42, -4.0)]);
    let swing = 0.5;
    let played = ons(&live(&s, 512, Some(swing as f32)));
    let clip = &s.tracks[0].clips()[0];
    let ClipContent::Midi { sequence } = &clip.content else { panic!("midi") };
    let ctx = Ctx {
        s: &s,
        clip,
        notes: &sequence.notes,
        warp: None,
        swing,
        touch: Some((1.0, s.tracks[0].id.0)),
        floor: Samples::MIN,
        until: Samples::MAX,
        nudged: has_nudges(&s, clip.id),
    };
    let mut placed: Vec<(i64, u8)> = sequence.notes.iter().enumerate().map(|(i, n)| (place(&ctx, i, n, |_, _| true).on, n.pitch)).collect();
    placed.sort_unstable();
    assert_eq!(placed, played);
    let i = sequence.notes.iter().position(|n| n.start == Q && n.pitch == 42).unwrap();
    let p = place(&ctx, i, &sequence.notes[i], |_, _| true);
    assert_eq!((p.written, p.timing.manual, p.timing.sources()), (BEAT, Some(-192), MANUAL));
    let j = sequence.notes.iter().position(|n| n.start == Q / 4 && n.pitch == 42).unwrap();
    let t = place(&ctx, j, &sequence.notes[j], |_, _| true).timing;
    assert!(t.swing > 0 && t.manual.is_none() && t.sources() & SWING != 0);
}

#[test]
fn an_old_session_plays_as_before() {
    let s = session(0.0, &[]);
    assert!(!has_nudges(&s, s.tracks[0].clips()[0].id));
    let mut w: Vec<(i64, u8)> = notes().iter().map(|n| (s.tempo.tick_to_samples(n.start, s.sample_rate), n.pitch)).collect();
    w.sort_unstable();
    assert_eq!(ons(&live(&s, 512, None)), w);
}

#[test]
fn a_drum_variation_plays_a_kept_hits_manual_offset_within_its_bar() {
    use crate::variance_engine::{Controls, Kit};
    // Kicks on each beat and the hats, the third hat (an off-beat) 7 ms late; the first beat of
    // the second bar early, as far as its bar's start.
    let s = session(0.0, &[(Q / 2, 42, 7.0), (4 * Q, 36, -20.0)]);
    let kit = Kit {
        bar_ticks: 4 * Q,
        bars: 2,
        steps: 16,
        beats: 4,
        notes: [36, 38, 37, 39, 41, 45, 48, 42, 46, 51, 49, 54, 70, 56],
        usable: (1 << 14) - 1,
        seed: 7,
    };
    let var = Arc::new(crate::Variance::default());
    let t = s.tracks[0].id;
    assert!(var.set(t, Some(&kit)));
    var.set_on(t, true);
    var.set_controls(t, Controls { intensity: 0.0, predict: 0.0 });
    let mut eng = MixEngine::new(48_000.0, 1024);
    eng.set_external_instances(true);
    eng.variance = Some(var);
    let (inst, h) = ears(&s);
    eng.adopt(vec![inst]);
    let mut pos = 0;
    while pos < LEN {
        let mut out = vec![vec![0.0f32; 300]; 2];
        eng.render(&s, pos, 300, &mut out);
        pos += 300;
    }
    let a = ons(&h.lock().unwrap());
    assert_eq!(hat_at(&a, BEAT / 2), BEAT / 2 + 336);
    assert!(a.contains(&(4 * BEAT, 36)), "kept in its bar: {a:?}");
    assert!(a.contains(&(BEAT, 36)));
}

/// A mono clip, quiet for 100 ms then loud (where the step is heard, less 100 ms) at `start`, its manual offset
/// `ms`: where the click is heard, rendered in blocks of `block`.
fn click_at(start: i64, ms: Option<f64>, block: usize) -> Option<usize> {
    use craft_audio::AudioBuffer;
    use soundcraft_model::{SourceAudio, SourceId};
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let mut data = vec![0.0f32; 24_000];
    data[4_800..].fill(1.0);
    s.pool.insert(SourceId(900), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![data] })));
    let id = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(id, "click", SourceId(900), 0, start, 24_000));
    if let Some(ms) = ms {
        s.edit.values.insert(track_key(t), ms);
    }
    let heard = crate::render_range(&s, Range::new(0, 48_000), block);
    heard[0].iter().position(|x| x.abs() > 0.1).map(|i| i - 4_800)
}

#[test]
fn an_audio_clip_sounds_its_offset_early_or_late_and_never_before_the_start() {
    assert_eq!(click_at(12_000, None, 512), Some(12_000));
    assert_eq!(click_at(12_000, Some(10.0), 512), Some(12_480), "10 ms late");
    assert_eq!(click_at(12_000, Some(-10.0), 512), Some(11_520), "10 ms early");
    assert_eq!(click_at(12_000, Some(-10.0), 97), Some(11_520), "any blocks");
    assert_eq!(click_at(0, Some(-10.0), 512), Some(0), "not before the start");
    assert_eq!(click_at(240, Some(-10.0), 512), Some(0), "as far as the start");
}
