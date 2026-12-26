//! Autotouch as the scheduling plays it (tangents fork, see `touch`): live in blocks of any size
//! and offline alike, with swing, round a loop.

use super::*;
use soundcraft_midi::{Note, Sequence};
use soundcraft_model::Insert;
use std::sync::{Arc, Mutex};

const Q: i64 = TICKS_PER_QUARTER;
/// Two bars at 120 bpm, 48 kHz.
const LEN: i64 = 192_000;

type Heard = Arc<Mutex<Vec<(i64, u8, u8, bool)>>>;

/// tg-piano (its id and parameters) telling what reaches it: timeline sample, pitch, velocity,
/// on or off.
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

fn notes() -> Vec<Note> {
    let n = |start: i64, length: i64, pitch: u8, velocity: u8| Note { pitch, velocity, release_velocity: 64, channel: 0, start, length };
    let mut v = vec![n(0, 2 * Q, 48, 80), n(0, 2 * Q, 55, 80), n(0, 2 * Q, 60, 80), n(0, 2 * Q, 64, 80)];
    for i in 0..12 {
        v.push(n(i * Q / 2, Q / 2, [72, 74, 76, 74][i as usize % 4], 90));
    }
    v.extend([n(6 * Q, Q, 67, 100), n(6 * Q, Q, 60, 70), n(8 * Q - Q / 8, Q / 8, 79, 100)]);
    v
}

fn session(autotouch: f32) -> Session {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let seq = Sequence { notes: notes(), ..Default::default() };
    let cid = s.new_clip_id();
    let tr = s.track_mut(t).unwrap();
    tr.playlist_mut().unwrap().clips.push(Clip::midi(cid, "m", 0, LEN, seq));
    let mut ins = Insert::new("clap:test.ears");
    ins.params.insert("autotouch".into(), autotouch);
    tr.instrument = Some(ins);
    s
}

fn ears(s: &Session) -> (PreparedInstance, Heard) {
    let heard = Heard::default();
    let plugin = Ears { inner: soundcraft_dsp::create("tg-piano").unwrap(), at: 0, heard: Arc::clone(&heard) };
    (PreparedInstance { track: s.tracks[0].id, slot: INSTRUMENT_SLOT, id: "clap:test.ears".into(), ch: 2, plugin: Box::new(plugin) }, heard)
}

/// Played live, in blocks of `block`.
fn live(s: &Session, block: usize, swing: Option<f32>) -> Vec<(i64, u8, u8, bool)> {
    let mut eng = MixEngine::new(48_000.0, 1024);
    eng.set_external_instances(true);
    eng.swing = swing.map(|a| Arc::new(Swing::new(a)));
    let (inst, heard) = ears(s);
    eng.adopt(vec![inst]);
    let mut pos = 0;
    while pos < LEN + 4_800 {
        let mut out = vec![vec![0.0f32; block]; 2];
        eng.render(s, pos, block, &mut out);
        pos += block as i64;
    }
    heard.lock().unwrap().clone()
}

/// Bounced (`passes` times round the loop; 0 a plain bounce).
fn bounced(s: &Session, passes: u32) -> Vec<(i64, u8, u8, bool)> {
    let mut r = RangeRender::new(s, None, Range::new(0, LEN), 1024);
    if passes > 0 {
        r.set_passes(passes, 0);
    }
    r.engine().set_external_instances(true);
    let (inst, heard) = ears(s);
    r.engine().adopt(vec![inst]);
    while r.next_block(s).is_some() {}
    heard.lock().unwrap().clone()
}

fn ons(h: &[(i64, u8, u8, bool)]) -> Vec<(i64, u8, u8)> {
    let mut v: Vec<_> = h.iter().filter(|e| e.3).map(|e| (e.0, e.1, e.2)).collect();
    v.sort();
    v
}

fn written(s: &Session) -> Vec<(i64, u8, u8)> {
    let mut v: Vec<_> = notes().iter().map(|n| (s.tempo.tick_to_samples(n.start, s.sample_rate), n.pitch, n.velocity)).collect();
    v.sort();
    v
}

#[test]
fn at_zero_the_notes_play_exactly_as_written() {
    let s = session(0.0);
    assert_eq!(ons(&live(&s, 512, None)), written(&s));
    assert_eq!(ons(&bounced(&s, 0)), written(&s));
}

#[test]
fn at_full_the_notes_move_the_same_live_in_any_blocks_and_bounced() {
    let s = session(100.0);
    let a = live(&s, 512, None);
    assert_eq!(ons(&a), ons(&live(&s, 97, None)), "block size changes nothing");
    assert_eq!(ons(&a), ons(&bounced(&s, 0)), "live = bounce");
    let w = written(&s);
    let got = ons(&a);
    assert_eq!(got.len(), w.len(), "every note, once");
    assert_ne!(got, w);
    // Each note on or after its written place, by at most the reading's most at 100 % (s).
    let most = (touch::Lag::MAX.max(touch::Lag::BREATH + touch::Lag::MICRO) * 48_000.0).ceil() as i64;
    for (pitch, start) in notes().iter().map(|n| (n.pitch, s.tempo.tick_to_samples(n.start, s.sample_rate))) {
        assert!(got.iter().any(|g| g.1 == pitch && g.0 >= start && g.0 <= start + most), "{pitch} at {start}");
    }
    // 200 % moves them further.
    let far = ons(&live(&session(200.0), 512, None));
    let dist = |v: &[(i64, u8, u8)]| v.iter().zip(&w).map(|(a, b)| (a.0 - b.0).abs() + i64::from(a.2.abs_diff(b.2))).sum::<i64>();
    assert!(dist(&far) > dist(&got));
}

#[test]
fn every_note_ends_and_no_key_is_struck_while_it_still_sounds() {
    for amount in [100.0, 200.0] {
        let h = live(&session(amount), 256, None);
        let mut down = [false; 128];
        let mut events = h.clone();
        // Offs first at the same sample (a key let go and struck again there).
        events.sort_by_key(|e| (e.0, e.3));
        for (at, p, _, on) in events {
            let k = usize::from(p);
            assert!(down[k] != on, "{p} {} twice at {at}", if on { "struck" } else { "let go" });
            down[k] = on;
        }
        assert!(down.iter().all(|d| !d), "a note left on");
    }
}

#[test]
fn swing_first_then_the_touch() {
    let s = session(100.0);
    let plain = ons(&live(&s, 512, Some(0.6)));
    let off = ons(&live(&session(0.0), 512, Some(0.6)));
    // Swung but untouched: the eighths off the beat are late.
    assert_ne!(off, written(&s));
    // Touched on top of the swing: each note at or a little after its swung place.
    let most = (touch::Lag::MAX.max(touch::Lag::BREATH + touch::Lag::MICRO) * 48_000.0).ceil() as i64;
    for o in &off {
        assert!(plain.iter().any(|p| p.1 == o.1 && p.0 >= o.0 && p.0 <= o.0 + most), "{o:?}");
    }
}

#[test]
fn round_the_loop_each_pass_plays_every_note_once_inside_it() {
    let s = session(200.0);
    let once = ons(&bounced(&s, 0));
    let twice = ons(&bounced(&s, 2));
    assert_eq!(twice.len(), 2 * once.len(), "neither doubled nor dropped at the seam");
    // The positions are the timeline's (the second pass at the same places).
    let mut pairs = twice.clone();
    pairs.dedup();
    assert_eq!(pairs.len(), once.len());
    assert!(twice.iter().all(|t| t.0 >= 0 && t.0 < LEN), "inside the loop");
    // The last note, just before the loop's end, still sounds there, and the first on its start.
    let last = s.tempo.tick_to_samples(8 * Q - Q / 8, s.sample_rate);
    assert!(once.iter().any(|o| o.1 == 79 && o.0 >= last && o.0 < LEN));
    assert!(once.iter().any(|o| o.0 >= 0 && o.0 < 300), "the first chord is not moved before the start");
}

/// A pitch plan (tangents fork, see `RangeRender::set_pitch_plan`): each change plays from its
/// own render sample on, across the passes, two in one block both heard, notes as written
/// before the first.
#[test]
fn a_pitch_plan_changes_the_notes_on_their_exact_samples_across_the_passes() {
    let s = session(0.0);
    let t = s.tracks[0].id;
    let up = |n: u8| {
        let m: [u8; 128] = std::array::from_fn(|i| (i as u8).saturating_add(n).min(127));
        PitchMap { weak: m, strong: m }
    };
    let plan: Vec<(i64, u8)> = vec![(0, 2), (6 * 24_000, 5), (LEN + 12_007, 7), (LEN + 6 * 24_000, 1), (LEN + 6 * 24_000 + 5, 3)];
    let changes: Vec<PitchChange> = plan.iter().map(|(at, n)| PitchChange { at: *at, track: t, maps: up(*n), notes: None, lead: None }).collect();
    let render = |planned: bool| {
        let mut r = RangeRender::new(&s, None, Range::new(0, LEN), 1024);
        r.set_passes(2, 0);
        if planned {
            r.set_pitch_maps(None);
            r.set_pitch_plan(Some(changes.clone().into()));
        }
        r.engine().set_external_instances(true);
        let (inst, heard) = ears(&s);
        r.engine().adopt(vec![inst]);
        while r.next_block(&s).is_some() {}
        let h = heard.lock().unwrap().clone();
        h.into_iter().filter(|e| e.3).map(|e| (e.0, e.1)).collect::<Vec<_>>()
    };
    let (written, heard) = (render(false), render(true));
    assert_eq!(written.len(), heard.len());
    // The render's clock: the timeline position, plus a pass at each wrap.
    let mut pass = 0;
    let mut last = 0;
    for ((at, w), (at2, p)) in written.iter().zip(&heard) {
        assert_eq!(at, at2);
        if *at < last {
            pass += 1;
        }
        last = *at;
        let clock = pass * LEN + at;
        let shift = plan.iter().rev().find(|c| c.0 <= clock).map_or(0, |c| c.1);
        assert_eq!(*p, w + shift, "a note at render sample {clock}");
    }
    assert!(heard.iter().any(|(at, _)| *at == 6 * 24_000), "a note on a change's sample");
}

/// A pitch plan's change with a lead-in (tangents fork, see `pitch_maps`): notes starting in it
/// walk to the change; with `held`, the chord sounding from before is struck again at the
/// lead-in's start on its passing tones (its old pitches let go), and every note still ends.
#[test]
fn a_lead_in_walks_new_notes_and_with_held_the_sounding_chord_too() {
    let s = session(0.0);
    let t = s.tracks[0].id;
    let up = |n: u8| {
        let m: [u8; 128] = std::array::from_fn(|i| (i as u8).saturating_add(n).min(127));
        PitchMap { weak: m, strong: m }
    };
    let render = |held: bool| {
        // Up two semitones on beat 2, approached from beat 1 in two steps, every semitone a tone.
        let lead = PitchLead { from: 24_000, steps: 2, scale: 0, held };
        let changes = vec![PitchChange { at: 48_000, track: t, maps: up(2), notes: None, lead: Some(lead) }];
        let mut r = RangeRender::new(&s, None, Range::new(0, LEN), 1024);
        r.set_passes(1, 0);
        r.set_pitch_maps(None);
        r.set_pitch_plan(Some(changes.into()));
        r.engine().set_external_instances(true);
        let (inst, heard) = ears(&s);
        r.engine().adopt(vec![inst]);
        while r.next_block(&s).is_some() {}
        heard.lock().unwrap().clone()
    };
    let ons = |h: &[(i64, u8, u8, bool)], at: i64| -> Vec<u8> {
        let mut v: Vec<u8> = h.iter().filter(|e| e.3 && e.0 == at).map(|e| e.1).collect();
        v.sort_unstable();
        v
    };
    for held in [false, true] {
        let h = render(held);
        // Before: as written; in the lead-in: the passing tone (76 to 78 by way of 77, 74 to 76
        // by way of 75); from the change: up two.
        assert_eq!(ons(&h, 12_000), [74], "held {held}");
        assert_eq!(ons(&h, 24_000), if held { vec![49, 56, 61, 65, 77] } else { vec![77] }, "held {held}");
        assert_eq!(ons(&h, 36_000), [75]);
        assert_eq!(ons(&h, 48_000), [74]);
        if held {
            // The chord's old pitches let go where it moved, at the velocity it was struck with.
            let offs: Vec<u8> = h.iter().filter(|e| !e.3 && e.0 == 24_000).map(|e| e.1).collect();
            assert!([48, 55, 60, 64].iter().all(|p| offs.contains(p)), "{offs:?}");
            assert!(h.iter().filter(|e| e.3 && e.0 == 24_000 && e.1 != 77).all(|e| e.2 == 80));
        }
        // Nothing hangs: every pitch the lead-in touches is let go as often as struck.
        for p in 40..80u8 {
            let on = h.iter().filter(|e| e.3 && e.1 == p).count();
            let off = h.iter().filter(|e| !e.3 && e.1 == p).count();
            assert_eq!(on, off, "pitch {p}, held {held}");
        }
    }
}

#[test]
fn a_render_cut_short_strikes_nothing_past_its_end() {
    let s = session(0.0);
    let all = written(&s);
    // Between two notes, in the second pass.
    let mid = all.iter().map(|n| n.0).find(|x| *x > LEN / 4).unwrap();
    let cut = LEN + mid;
    let mut r = RangeRender::new(&s, None, Range::new(0, LEN), 1024);
    r.set_passes(3, 48_000);
    r.set_body(usize::try_from(cut).ok());
    r.engine().set_external_instances(true);
    let (inst, heard) = ears(&s);
    r.engine().adopt(vec![inst]);
    while r.next_block(&s).is_some() {}
    let h = heard.lock().unwrap().clone();
    let struck = h.iter().filter(|e| e.3).count();
    assert_eq!(struck, all.len() + all.iter().filter(|n| n.0 < mid).count());
    assert_eq!(h.iter().filter(|e| !e.3).count(), struck, "all let go");
}
