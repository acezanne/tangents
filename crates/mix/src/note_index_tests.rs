//! A dense clip plays the same notes with its index as without (tangents fork, see `note_index`).

use super::*;
use soundcraft_midi::{Note, Sequence};
use soundcraft_model::Insert;
use std::sync::Mutex;

type Heard = Arc<Mutex<Vec<(i64, usize, bool, u8)>>>;

/// An instrument that writes down every note-on and note-off it is sent: (block, offset, on, pitch).
struct Scribe {
    inner: Box<dyn Plugin>,
    heard: Heard,
    block: i64,
}

impl Plugin for Scribe {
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
        self.block += 1;
    }
    fn note_on(&mut self, offset: usize, note: u8, _velocity: u8) {
        self.heard.lock().unwrap().push((self.block, offset, true, note));
    }
    fn note_off(&mut self, offset: usize, note: u8) {
        self.heard.lock().unwrap().push((self.block, offset, false, note));
    }
}

fn note(pitch: u8, start: i64, length: i64) -> Note {
    Note { pitch, velocity: 100, release_velocity: 64, channel: 0, start, length }
}

/// A clip of clusters (several pitches on every 16th) under a note held from its start to its
/// end, another across its middle, and one written before its start: the notes an index that
/// only knew where notes start would lose the ends of.
fn dense() -> (Session, TrackId, i64) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    s.track_mut(t).unwrap().instrument = Some(Insert::new("clap:test.scribe"));
    let step = TICKS_PER_QUARTER / 4;
    let steps = 64;
    let mut seq = Sequence::default();
    seq.notes.push(note(20, -step, 3 * step));
    seq.notes.push(note(21, 0, steps * step));
    seq.notes.push(note(22, 10 * step, 40 * step));
    for k in 0..steps {
        for p in 0..8u8 {
            seq.notes.push(note(40 + p + (k % 5) as u8, k * step, step / 2 + i64::from(p) * 7));
        }
    }
    seq.sort();
    assert!(seq.notes.len() >= DENSE_NOTES);
    let end = s.tempo.tick_to_samples(steps * step, s.sample_rate);
    let cid = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(cid, "m", 0, end, seq));
    (s, t, end)
}

fn notes_of(s: &Session, t: TrackId) -> &[Note] {
    match s.track(t).and_then(|t| t.clips().first()).map(|c| &c.content) {
        Some(ClipContent::Midi { sequence }) => &sequence.notes,
        _ => &[],
    }
}

/// What the instrument is sent playing `s` from its start to `end` and a little on, then again
/// from the middle (a seek: the notes sounding there are struck).
fn played(s: &Arc<Session>, t: TrackId, end: i64, index: bool) -> Vec<(i64, usize, bool, u8)> {
    let heard: Heard = Arc::default();
    let scribe = Scribe { inner: soundcraft_dsp::create("gain").unwrap(), heard: Arc::clone(&heard), block: 0 };
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    eng.adopt(vec![PreparedInstance { track: t, slot: INSTRUMENT_SLOT, id: "clap:test.scribe".into(), ch: 2, plugin: Box::new(scribe) }]);
    eng.note_index = index.then(|| NoteIndex::of(s).map(Arc::new)).flatten();
    assert_eq!(eng.note_index.is_some(), index);
    let mut out = vec![vec![0.0f32; 512]; 2];
    let mut pos = 0;
    while pos < end + 2048 {
        eng.render(s, pos, 512, &mut out);
        pos += 512;
    }
    eng.reset();
    let mut pos = end / 2 + 100;
    while pos < end + 2048 {
        eng.render(s, pos, 512, &mut out);
        pos += 512;
    }
    let all = heard.lock().unwrap();
    all.clone()
}

#[test]
fn a_dense_clip_plays_the_same_with_its_index() {
    let (s, t, end) = dense();
    let s = Arc::new(s);
    let plain = played(&s, t, end, false);
    let indexed = played(&s, t, end, true);
    // Every note is struck and let go (the long ones as well), and in the same places.
    assert!(plain.iter().filter(|e| e.2).count() >= notes_of(&s, t).len());
    assert!(plain.iter().any(|e| !e.2 && e.3 == 21), "the note held all along is let go");
    assert_eq!(indexed, plain);
}

#[test]
fn moved_and_stretched_notes_play_the_same_with_the_index() {
    let (mut s, t, end) = dense();
    s.edit.values.insert(format!("rtp.{}.delay", t.0), 200.0);
    s.edit.values.insert(format!("rtp.{}.duration", t.0), 250.0);
    let s = Arc::new(s);
    assert_eq!(played(&s, t, end, true), played(&s, t, end, false));
    // Another session's index (its notes are elsewhere) changes nothing either.
    let (other, ..) = dense();
    let other = NoteIndex::of(&Arc::new(other)).map(Arc::new);
    let notes = notes_of(&s, t);
    assert_eq!(other.unwrap().around(notes, &(0..=10), (0, false, false)), 0..notes.len());
}
