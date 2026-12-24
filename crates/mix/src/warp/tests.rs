//! The warp alone, and as a track plays it live, bounced, in a part's window and with a drum
//! variation.

use super::*;
use crate::{INSTRUMENT_SLOT, MixEngine, PreparedInstance, RangeRender, Swing};
use soundcraft_dsp::Plugin;
use soundcraft_midi::Sequence;
use soundcraft_model::{ChannelFormat, Insert, Session, TrackKind};
use soundcraft_time::{Range, TICKS_PER_QUARTER};
use std::sync::Mutex;

const Q: i64 = TICKS_PER_QUARTER;
const S16: i64 = Q / 4;
const BARS: i64 = 2;
const TOTAL: i64 = BARS * 4 * Q;
/// 120 bpm at 48 kHz: 25 samples a tick.
const PER: i64 = 24_000 / Q;
const T: TrackId = TrackId(1);

fn note(start: i64, length: i64, pitch: u8) -> Note {
    Note { pitch, velocity: 100, release_velocity: 64, channel: 0, start, length }
}

/// The classic shuffle at `p` (0.5 … 0.75).
fn shuffle(p: f64) -> WarpCurve {
    let d = ((p - 0.5) * (Q / 2) as f64) as f32;
    WarpCurve::new((0..=TOTAL / S16).map(|k| (k * S16, if k % 2 == 1 { d } else { 0.0 })))
}

/// `a` up to tick `at`, `b` from there.
fn jump(at: i64, a: f32, b: f32) -> WarpCurve {
    WarpCurve::new([(0, a), (at - 1, a), (at, b)])
}

fn warps(track: TrackId, curves: Vec<(Option<u8>, WarpCurve)>) -> Warps {
    Warps::new(vec![0, TOTAL], curves.into_iter().map(|(p, c)| (track, p, Arc::new(c))).collect())
}

fn placed(w: &Warps, swing: f64, notes: &[Note], bounds: (i64, i64)) -> Vec<(f64, f64)> {
    let g = Groove { swing, warp: w.of(T) };
    notes.iter().enumerate().map(|(i, n)| note_ticks(&g, (notes, i), n, 0, bounds)).collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn shuffle_puts_every_second_sixteenth_late_and_ends_with_it() {
    let notes: Vec<Note> = (0..32).map(|k| note(k * S16, S16, 60)).collect();
    let w = warps(T, vec![(None, shuffle(0.66))]);
    let late = 0.16 * 480.0;
    for (k, (on, off)) in placed(&w, 0.0, &notes, OPEN).into_iter().enumerate() {
        let k = k as i64;
        assert!(near(on, (k * S16) as f64 + if k % 2 == 1 { late } else { 0.0 }), "{k}: {on}");
        assert!(near(off, ((k + 1) * S16) as f64 + if k % 2 == 0 { late } else { 0.0 }), "{k}: its end with the next's start: {off}");
    }
    // Its fullest is the toolbar's shuffle at its fullest.
    let full = warps(T, vec![(None, shuffle(0.75))]);
    let bare = Warps::default();
    for (a, b) in placed(&full, 0.0, &notes, OPEN).iter().zip(placed(&bare, 1.0, &notes, OPEN)) {
        assert!(near(a.0, b.0) && near(a.1, b.1));
    }
    // On top of a shuffle: added.
    assert!(near(placed(&w, 0.5, &notes, OPEN)[1].0, 240.0 + 60.0 + late));
}

#[test]
fn a_flat_curve_moves_nothing() {
    let flat = warps(T, vec![(None, WarpCurve::new([(0, 0.0), (TOTAL, 0.0)]))]);
    assert!(flat.is_flat() && flat.of(T).is_none());
}

#[test]
fn notes_of_a_pitch_keep_their_order_and_a_jump_on_the_grid_leaves_the_grid_alone() {
    // Late up to a grid line, early from there.
    let w = warps(T, vec![(None, jump(2 * S16, 120.0, -120.0))]);
    let grid: Vec<Note> = (0..4).map(|k| note(k * S16, S16, 60)).collect();
    let p = placed(&w, 0.0, &grid, OPEN);
    assert!(near(p[0].0, 120.0) && p[1].0 < p[2].0 && near(p[3].0, 600.0), "{p:?}");
    // Off the grid, both sides of it.
    let close = [note(2 * S16 - 60, 30, 60), note(2 * S16 - 40, 30, 62), note(2 * S16 + 30, 30, 60), note(2 * S16 + 60, 30, 60)];
    let p = placed(&w, 0.0, &close, OPEN);
    assert!(p[0].0 < p[2].0 && p[2].0 < p[3].0, "one pitch in order: {p:?}");
    assert!(p[0].1 <= p[2].0, "ended before the next");
    assert!(p.iter().all(|(on, off)| off > on));
    // Any curve at all: never out of order.
    let wild = WarpCurve::new((0..TOTAL / 20).map(|k| (k * 20, ((k * 7919) % 241 - 120) as f32)));
    let w = warps(T, vec![(None, wild)]);
    let many: Vec<Note> = (0..TOTAL / 35).map(|k| note(k * 35, 35, 60)).collect();
    for swing in [0.0, 1.0] {
        let p = placed(&w, swing, &many, OPEN);
        assert!(p.windows(2).all(|x| x[0].0 < x[1].0 && x[0].1 <= x[1].0 + 1e-9), "in order, none cut short");
        assert!(p.iter().all(|x| x.0 >= 0.0 && x.0 < TOTAL as f64 && x.1 > x.0 && x.1 <= TOTAL as f64));
    }
}

#[test]
fn lengths_warp_with_the_curve_and_keep_a_least() {
    // Late from the note's middle on: longer; early: shorter, but never nothing.
    let n = [note(S16, S16, 60)];
    assert_eq!(placed(&warps(T, vec![(None, jump(S16 + 100, 0.0, 100.0))]), 0.0, &n, OPEN), [(240.0, 580.0)]);
    assert_eq!(placed(&warps(T, vec![(None, jump(S16 + 100, 0.0, -100.0))]), 0.0, &n, OPEN), [(240.0, 380.0)]);
    assert_eq!(placed(&warps(T, vec![(None, jump(S16 + 100, 120.0, -120.0))]), 0.0, &n, OPEN), [(360.0, 420.0)]);
}

#[test]
fn time_stays_within_the_loop_and_a_window() {
    let notes = [note(0, S16, 60), note(4 * Q, S16, 60), note(TOTAL - S16, S16, 60)];
    let early = warps(T, vec![(None, WarpCurve::new([(0, -120.0)]))]);
    let late = warps(T, vec![(None, WarpCurve::new([(0, 120.0)]))]);
    let last = (TOTAL - S16) as f64;
    let p = placed(&early, 0.0, &notes, OPEN);
    assert_eq!((p[0].0, p[1].0, p[2].0), (0.0, 3720.0, last - 120.0), "the first stays at the start");
    let p = placed(&late, 0.0, &notes, OPEN);
    assert_eq!((p[0].0, p[2]), (120.0, (last + 120.0, TOTAL as f64)), "the last keeps to the loop's end");
    // A window of the second bar, and a loop region of it.
    assert_eq!(placed(&early, 0.0, &notes, (4 * Q, TOTAL))[1].0, 3840.0);
    let region = Warps::new(vec![0, 4 * Q, TOTAL], early.curves.clone());
    assert_eq!(placed(&region, 0.0, &notes, OPEN)[1].0, 3840.0);
}

#[test]
fn a_rows_own_curve_plays_instead_of_the_tracks() {
    let w = warps(T, vec![(None, WarpCurve::new([(0, 60.0)])), (Some(36), WarpCurve::new([(0, -30.0)])), (Some(38), WarpCurve::new([(0, 0.0)]))]);
    let notes = [note(Q, S16, 36), note(Q, S16, 38), note(Q, S16, 42)];
    let p: Vec<f64> = placed(&w, 0.0, &notes, OPEN).iter().map(|x| x.0).collect();
    assert_eq!(p, [930.0, 960.0, 1020.0], "its own, its own flat one, the track's");
}

#[test]
fn what_is_played_is_written_where_it_sounds_again() {
    for w in [warps(T, vec![(None, shuffle(0.66))]), warps(T, vec![(None, WarpCurve::new([(0, -80.0), (TOTAL, 110.0)]))])] {
        let g = Groove { swing: 0.0, warp: w.of(T) };
        for at in (150..TOTAL - 400).step_by(37) {
            let back = g.onset(None, g.written(None, at) as f64);
            assert!((back - at as f64).abs() <= 1.0, "{at}: {back}");
        }
    }
    assert_eq!(Groove::default().written(None, 77), 77);
}

// ---- as a track plays ------------------------------------------------------------------------

type Heard = Arc<Mutex<Vec<(i64, u8, bool)>>>;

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
    fn process(&mut self, _io: &mut [Vec<f32>], frames: usize) {
        self.at += frames as i64;
    }
    fn note_on(&mut self, offset: usize, note: u8, _: u8) {
        self.heard.lock().unwrap().push((self.at + offset as i64, note, true));
    }
    fn note_off(&mut self, offset: usize, note: u8) {
        self.heard.lock().unwrap().push((self.at + offset as i64, note, false));
    }
}

fn pattern() -> Vec<Note> {
    let mut v: Vec<Note> = (0..32).map(|k| note(k * S16, S16, 42)).collect();
    v.extend((0..8).map(|k| note(k * Q, S16, 36)));
    v.push(note(Q + 70, 2 * Q, 50));
    v.sort_by_key(|n| (n.start, n.pitch));
    v
}

fn session() -> Session {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let clip = s.new_clip_id();
    let seq = Sequence { notes: pattern(), ..Sequence::default() };
    let track = s.track_mut(t).unwrap();
    let mut ins = Insert::new("clap:test.ears");
    ins.params.insert("autotouch".into(), 0.0);
    track.instrument = Some(ins);
    track.playlist_mut().unwrap().clips.push(soundcraft_model::Clip::midi(clip, "clip", 0, TOTAL * PER, seq));
    s
}

fn ears(s: &Session) -> (PreparedInstance, Heard) {
    let heard = Heard::default();
    let plugin = Ears { inner: soundcraft_dsp::create("tg-piano").unwrap(), at: 0, heard: Arc::clone(&heard) };
    (PreparedInstance { track: s.tracks[0].id, slot: INSTRUMENT_SLOT, id: "clap:test.ears".into(), ch: 2, plugin: Box::new(plugin) }, heard)
}

fn sorted(h: &Heard) -> Vec<(i64, u8, bool)> {
    let mut v = h.lock().unwrap().clone();
    v.sort_unstable();
    v
}

fn live(s: &Session, block: usize, set: impl FnOnce(&mut MixEngine)) -> Vec<(i64, u8, bool)> {
    let mut eng = MixEngine::new(48_000.0, 1024);
    eng.set_external_instances(true);
    set(&mut eng);
    let (inst, h) = ears(s);
    eng.adopt(vec![inst]);
    let mut pos = 0;
    while pos < TOTAL * PER + 2048 {
        let mut out = vec![vec![0.0f32; block]; 2];
        eng.render(s, pos, block, &mut out);
        pos += block as i64;
    }
    sorted(&h)
}

/// The events the mapping says, in samples.
fn expected(w: &Warps, t: TrackId) -> Vec<(i64, u8, bool)> {
    let notes = pattern();
    let g = Groove { swing: 0.0, warp: w.of(t) };
    let mut v = Vec::new();
    for (i, n) in notes.iter().enumerate() {
        let (on, off) = note_ticks(&g, (&notes, i), n, 0, OPEN);
        let at = |x: f64| x.floor() as i64 * PER + ((x - x.floor()) * PER as f64).round() as i64;
        v.push((at(on), n.pitch, true));
        v.push((at(off), n.pitch, false));
    }
    v.sort_unstable();
    v
}

#[test]
fn a_track_plays_its_warp_the_same_in_any_blocks_and_bounced() {
    let s = session();
    let t = s.tracks[0].id;
    assert_eq!(TOTAL * PER, s.tempo.tick_to_samples(TOTAL, s.sample_rate));
    let plain = live(&s, 512, |_| {});
    let flat = Arc::new(warps(t, vec![(None, WarpCurve::new([(0, 0.0), (TOTAL, 0.0)]))]));
    assert_eq!(live(&s, 512, |e| e.warps = Some(flat)), plain, "a flat curve: as without one");
    let w = Arc::new(warps(t, vec![(None, shuffle(0.66)), (Some(36), WarpCurve::new([(0, -120.0), (TOTAL, 120.0)]))]));
    let want = expected(&w, t);
    assert_ne!(want, plain);
    for block in [64, 300, 1024] {
        assert_eq!(live(&s, block, |e| e.warps = Some(Arc::clone(&w))), want, "in blocks of {block}");
    }
    let index = crate::NoteIndex::of(&Arc::new(s.clone())).map(Arc::new);
    assert_eq!(live(&s, 128, |e| (e.warps, e.note_index) = (Some(Arc::clone(&w)), index)), want);
    let mut r = RangeRender::new(&s, None, Range::new(0, TOTAL * PER), 1024);
    r.set_warps(Some(Arc::clone(&w)));
    r.engine().set_external_instances(true);
    let (inst, h) = ears(&s);
    r.engine().adopt(vec![inst]);
    while r.next_block(&s).is_some() {}
    let ons = |v: &[(i64, u8, bool)]| v.iter().filter(|e| e.2).copied().collect::<Vec<_>>();
    assert_eq!(ons(&sorted(&h)), ons(&want), "bounced alike");
}

#[test]
fn a_loop_plays_every_note_once_a_pass() {
    let s = session();
    let t = s.tracks[0].id;
    let w = Arc::new(warps(t, vec![(None, WarpCurve::new([(0, -120.0), (TOTAL, 120.0)]))]));
    let mut r = RangeRender::new(&s, None, Range::new(0, TOTAL * PER), 1024);
    r.set_passes(3, 0);
    r.set_warps(Some(Arc::clone(&w)));
    r.engine().set_external_instances(true);
    let (inst, h) = ears(&s);
    r.engine().adopt(vec![inst]);
    while r.next_block(&s).is_some() {}
    let ons: Vec<(i64, u8)> = sorted(&h).into_iter().filter(|e| e.2).map(|e| (e.0, e.1)).collect();
    let one: Vec<(i64, u8)> = expected(&w, t).into_iter().filter(|e| e.2).map(|e| (e.0, e.1)).collect();
    let three: Vec<(i64, u8)> = (0..3).flat_map(|k| one.iter().map(move |e| (e.0 + k * TOTAL * PER, e.1))).collect();
    assert_eq!(ons, three);
}

#[test]
fn a_nudge_is_from_the_warped_place_and_a_drum_variation_is_warped_over_its_bar_lines() {
    use crate::variance_engine::{Controls, Kit};
    let mut s = session();
    let t = s.tracks[0].id;
    let clip = s.tracks[0].clips()[0].id;
    s.edit.values.insert(crate::timing::note_key(clip, 0, 2 * Q, 36), 5.0);
    let w = Arc::new(warps(t, vec![(None, WarpCurve::new([(0, -60.0)]))]));
    let ons = |v: Vec<(i64, u8, bool)>| v.into_iter().filter(|e| e.2 && e.1 != 50).map(|e| (e.0, e.1)).collect::<Vec<_>>();
    let written = ons(live(&s, 256, |e| e.warps = Some(Arc::clone(&w))));
    assert!(written.contains(&((2 * Q - 60) * PER + 240, 36)), "5 ms from there");
    assert!(written.contains(&((4 * Q - 60) * PER, 36)), "early over the bar line");
    let kit = Kit {
        bar_ticks: 4 * Q,
        bars: BARS,
        steps: 16,
        beats: 4,
        notes: [36, 38, 37, 39, 41, 45, 48, 42, 46, 51, 49, 54, 70, 56],
        usable: (1 << 14) - 1,
        seed: 7,
    };
    let var = Arc::new(crate::Variance::default());
    assert!(var.set(t, Some(&kit)));
    var.set_on(t, true);
    var.set_controls(t, Controls { intensity: 0.0, predict: 0.0 });
    let varied = live(&s, 256, |e| {
        e.warps = Some(Arc::clone(&w));
        e.variance = Some(Arc::clone(&var));
    });
    assert_eq!(ons(varied), written, "at no intensity the written hits, warped as written");
    // (And with a swing under it.)
    let swing = |e: &mut MixEngine| (e.warps, e.swing) = (Some(Arc::clone(&w)), Some(Arc::new(Swing::new(1.0))));
    assert!(ons(live(&s, 256, swing)).contains(&((S16 + 120 - 60) * PER, 42)));
}
