//! Round the loop (tangents fork): the wrap is seamless. A key held live sounds on through it,
//! a clip note that lasts past the loop's end sounds on into the next pass for what it has left,
//! release tails ring over it, and nothing is struck again or silenced there: for the built-in
//! synth and through a hosted plugin's MIDI (a fake that logs what it is told), recording or not,
//! and in a looped render as in playback.

use super::*;
use soundcraft_model::Insert;
use std::sync::{Arc, Mutex};

const SR: usize = 48_000;
/// A quarter note at the default 120 bpm, in samples and ticks.
const BEAT: i64 = 24_000;
const Q: i64 = 960;

/// An instrument track playing `notes` (pitch, start tick, length in ticks) from one clip `len`
/// samples long, on `plugin`, armed (it plays live input too).
fn session(plugin: &str, notes: &[(u8, i64, i64)], len: i64) -> (Session, TrackId) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let mut seq = soundcraft_midi::Sequence::default();
    for &(pitch, start, length) in notes {
        seq.notes.push(soundcraft_midi::Note { pitch, velocity: 100, release_velocity: 64, channel: 0, start, length });
    }
    let cid = s.new_clip_id();
    let mut ins = Insert::new(plugin);
    ins.params.insert("amp_release".into(), 400.0);
    let tr = s.track_mut(t).unwrap();
    tr.instrument = Some(ins);
    tr.mixer.record_arm = true;
    tr.playlist_mut().unwrap().clips.push(Clip::midi(cid, "m", 0, len, seq));
    (s, t)
}

/// What a fake hosted instrument was told: note-ons and note-offs (frame of play, pitch) and
/// how often everything was silenced.
#[derive(Default)]
struct Heard {
    on: Vec<(usize, u8)>,
    off: Vec<(usize, u8)>,
    panics: usize,
}

struct Fake {
    inner: Box<dyn soundcraft_dsp::Plugin>,
    heard: Arc<Mutex<Heard>>,
    at: Arc<Mutex<usize>>,
}

impl soundcraft_dsp::Plugin for Fake {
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
    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        self.inner.process(io, frames);
    }
    fn note_on(&mut self, offset: usize, note: u8, _velocity: u8) {
        let at = *self.at.lock().unwrap() + offset;
        self.heard.lock().unwrap().on.push((at, note));
    }
    fn note_off(&mut self, offset: usize, note: u8) {
        let at = *self.at.lock().unwrap() + offset;
        self.heard.lock().unwrap().off.push((at, note));
    }
    fn all_notes_off(&mut self) {
        self.heard.lock().unwrap().panics += 1;
    }
}

/// Plays `s` from 0 in blocks of `block` for `total` samples, round `0..loop_end` if given (the
/// engine told of each wrap, as playback tells it), `live` played at the given frames of play,
/// recording or not. The left output; `at` follows the frame of play of each block.
fn play(
    s: &Session,
    eng: &mut MixEngine,
    block: usize,
    loop_end: Option<i64>,
    total: usize,
    live: &[(usize, u8, u8, u8)],
    at: Option<&Arc<Mutex<usize>>>,
) -> Vec<f32> {
    let mut out = vec![vec![0.0; block]; 2];
    let (mut pos, mut clock, mut got) = (0i64, 0i64, Vec::new());
    eng.looped = loop_end.map(|e| Range::new(0, e));
    while got.len() < total {
        if let Some(e) = loop_end
            && pos >= e
        {
            eng.loop_wrap(pos, 0);
            pos = 0;
        }
        let n = loop_end.map_or(block, |e| block.min((e - pos) as usize)).min(total - got.len());
        eng.midi.clear();
        for &(f, status, d1, d2) in live {
            if f >= got.len() && f < got.len() + n {
                eng.midi.push(LiveMidi { offset: (f - got.len()) as u32, port: 0, status, data1: d1, data2: d2 });
            }
        }
        if let Some(a) = at {
            *a.lock().unwrap() = got.len();
        }
        eng.free_clock = Some(clock);
        eng.render(s, pos, n, &mut out);
        got.extend_from_slice(&out[0][..n]);
        pos += n as i64;
        clock += n as i64;
    }
    got
}

fn synth(recording: bool) -> MixEngine {
    let mut eng = MixEngine::new(SR as f32, 512);
    eng.recording = recording;
    eng
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

#[test]
fn a_key_held_live_sounds_on_through_the_wrap_recording_or_not() {
    // No clip notes: whatever the timeline does, the synth hears only the key, so round a loop
    // it must sound exactly as played straight on.
    let (s, _) = session("subtractive_synth", &[], 4 * BEAT);
    let key = [(10_000usize, 0x90, 60, 100), (70_000, 0x80, 60, 0)];
    for recording in [false, true] {
        let straight = play(&s, &mut synth(recording), 512, None, 90_000, &key, None);
        let looped = play(&s, &mut synth(recording), 512, Some(BEAT + 1000), 90_000, &key, None);
        assert!(rms(&looped[24_000..26_000]) > 0.01, "it sounds at the wrap");
        assert!(max_diff(&straight, &looped) < 1e-6, "no dip, no retrigger (recording {recording}): {}", max_diff(&straight, &looped));
    }
}

#[test]
fn a_clip_note_past_the_loop_end_sounds_on_for_what_it_has_left_and_tails_ring_over() {
    // The loop is the first two beats of a four-beat clip; a note from beat 1 to beat 3 crosses
    // its end, and one that ends on beat 1.5 rings out with its release over the wrap. In the
    // second pass nothing new plays before beat 0.5, so up to there it sounds as played
    // straight on.
    let notes = [(48, Q, 2 * Q), (67, Q / 2, Q)];
    let (s, _) = session("subtractive_synth", &notes, 4 * BEAT);
    let straight = play(&s, &mut synth(false), 512, None, 3 * BEAT as usize, &[], None);
    let looped = play(&s, &mut synth(false), 512, Some(2 * BEAT), 3 * BEAT as usize, &[], None);
    let wrap = 2 * BEAT as usize;
    assert!(rms(&looped[wrap..wrap + 2400]) > 0.01);
    let upto = wrap + BEAT as usize / 2;
    assert!(max_diff(&straight[..upto], &looped[..upto]) < 1e-6, "{}", max_diff(&straight[..upto], &looped[..upto]));
}

#[test]
fn through_a_hosted_plugin_nothing_is_silenced_or_struck_again_at_the_wrap() {
    let notes = [(48, Q, 2 * Q), (50, 0, 2 * Q), (52, Q, Q)];
    let (s, t) = session("clap:test.fake", &notes, 4 * BEAT);
    let heard = Arc::new(Mutex::new(Heard::default()));
    let at = Arc::new(Mutex::new(0usize));
    let mut eng = MixEngine::new(SR as f32, 480);
    eng.set_external_instances(true);
    let inner = soundcraft_dsp::create("gain").unwrap();
    let fake = Fake { inner, heard: Arc::clone(&heard), at: Arc::clone(&at) };
    eng.adopt(vec![PreparedInstance { track: t, slot: INSTRUMENT_SLOT, id: "clap:test.fake".into(), ch: 2, plugin: Box::new(fake) }]);
    // A key goes down before the wrap and up after it.
    let key = [(40_000usize, 0x90, 72, 100), (60_000, 0x80, 72, 0)];
    let _ = play(&s, &mut eng, 480, Some(2 * BEAT), 4 * BEAT as usize, &key, Some(&at));
    let h = heard.lock().unwrap();
    let wrap = 2 * BEAT as usize;
    assert_eq!(h.panics, 0, "nothing silenced");
    // 48 (beat 1 to 3) ends one beat after the wrap; 50 (0 to 2) and 52 (1 to 2) end on it;
    // 50 is struck again at the start of the next pass, after its note-off.
    assert!(h.off.contains(&(wrap + BEAT as usize, 48)), "{:?}", h.off);
    assert!(h.off.contains(&(wrap, 52)) && h.off.contains(&(wrap, 50)), "{:?}", h.off);
    let on50: Vec<usize> = h.on.iter().filter(|(_, p)| *p == 50).map(|(f, _)| *f).collect();
    assert_eq!(on50, [0, wrap]);
    let i_off = h.off.iter().position(|e| *e == (wrap, 50)).unwrap();
    assert!(!h.off[i_off + 1..].iter().any(|(f, p)| *p == 50 && *f < 2 * wrap), "the new 50 is not cut");
    assert!(!h.on.iter().any(|(f, p)| *p == 48 && *f >= wrap && *f < wrap + BEAT as usize), "48 is not struck again");
    // The key: struck once, let go when it came up.
    assert_eq!(h.on.iter().filter(|(_, p)| *p == 72).count(), 1);
    assert_eq!(h.off.iter().filter(|(_, p)| *p == 72).map(|(f, _)| *f).collect::<Vec<_>>(), [60_000]);
}

#[test]
fn a_looped_render_goes_round_seamlessly_too() {
    // Two passes of a two-beat loop: the note from beat 1 to 3 crosses the wrap and sounds on
    // to its end, so up to there the render is the one played straight on.
    let notes = [(48, Q, 2 * Q)];
    let (s, _) = session("subtractive_synth", &notes, 4 * BEAT);
    let straight = render_range(&s, Range::new(0, 3 * BEAT), 1024);
    let mut r = RangeRender::new(&s, None, Range::new(0, 2 * BEAT), 1024);
    r.set_passes(2, 0);
    let mut got = Vec::new();
    while let Some((b, n)) = r.next_block(&s) {
        got.extend_from_slice(&b[0][..n]);
    }
    let upto = 3 * BEAT as usize;
    assert!(got.len() >= upto && rms(&got[2 * BEAT as usize..upto]) > 0.01);
    let first = straight[0].iter().zip(&got[..upto]).position(|(a, b)| (a - b).abs() > 1e-6);
    assert!(first.is_none(), "from {first:?}");
}
