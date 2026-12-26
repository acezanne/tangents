//! A drum track's two effect chains, through the engine (see `drum_chains`): what each row passes
//! through, both chains in time, and nothing of it while every row is on a.

use super::drum_chains::{INSTRUMENT_B_SLOT, mark, rows_key, rows_on_b};
use super::*;
use soundcraft_model::Insert;

const SR: f32 = 48_000.0;
const BD: u8 = 36;
const SD: u8 = 38;
const HH: u8 = 42;
const OH: u8 = 46;
/// Rows bd 0, sd 1, hh 7, oh 8.
const ROW_SD: f64 = 2.0;
const LEN: usize = 96_000;

/// A bar and a half of `notes` (pitch, sixteenth) on a drum track playing `kit`.
fn drums(kit: &str, notes: &[(u8, i64)]) -> (Session, TrackId) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let mut seq = soundcraft_midi::Sequence::default();
    for &(pitch, at) in notes {
        seq.notes.push(soundcraft_midi::Note { pitch, velocity: 110, release_velocity: 64, channel: 0, start: at * 240, length: 120 });
    }
    let id = s.new_clip_id();
    let tr = s.track_mut(t).unwrap();
    tr.playlist_mut().unwrap().clips.push(Clip::midi(id, "drums", 0, LEN as i64, seq));
    tr.instrument = Some(Insert::new(kit));
    (s, t)
}

fn beat(kit: &str) -> (Session, TrackId) {
    drums(kit, &[(BD, 0), (HH, 2), (SD, 4), (OH, 6), (HH, 7), (BD, 8), (SD, 12)])
}

/// The rows of `t` on chain b become `rows` (bit n: row n).
fn put(s: &mut Session, t: TrackId, rows: f64) {
    s.edit.values.insert(rows_key(t), rows);
}

fn fx(s: &mut Session, t: TrackId, slot: usize, plugin: &str, params: &[(&str, f32)], b: bool) {
    let mut ins = Insert::new(plugin);
    ins.params.extend(params.iter().map(|(k, v)| ((*k).to_string(), *v)));
    mark(&mut ins, b);
    s.track_mut(t).unwrap().mixer.inserts[slot] = Some(ins);
}

fn live(s: &Session, block: usize) -> Vec<f32> {
    play(&mut MixEngine::new(SR, block), s, 0, block, LEN)
}

fn play(eng: &mut MixEngine, s: &Session, from: usize, block: usize, len: usize) -> Vec<f32> {
    let mut out = vec![vec![0.0; block]; 2];
    let mut got = Vec::new();
    while got.len() < len {
        let n = block.min(len - got.len());
        eng.render(s, (from + got.len()) as i64, n, &mut out);
        got.extend_from_slice(&out[0][..n]);
    }
    got
}

fn near(a: &[f32], b: &[f32], by: f32) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= by)
}

fn energy(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum()
}

/// Every row on a: the same samples whatever rests on b, one instance, one latency.
#[test]
fn with_every_row_on_a_nothing_changes_and_nothing_more_runs() {
    let (mut s, t) = beat("drum_sampler");
    fx(&mut s, t, 0, "saturator", &[], false);
    let (specs, today) = (slot_specs(&s).len(), live(&s, 512));
    assert!(energy(&today) > 1.0);
    put(&mut s, t, 0.0);
    // (A limiter's latency on b would show, too.)
    fx(&mut s, t, 1, "maximizer", &[], true);
    let mut eng = MixEngine::new(SR, 512);
    assert!(play(&mut eng, &s, 0, 512, LEN) == today, "bit for bit");
    assert!(eng.latency == 0 && eng.strips[&t].chain_b.is_none(), "no second instance");
    assert_eq!(slot_specs(&s).len(), specs + 1, "of the instruments one, as before");
}

/// The two halves of a kit through empty chains are the whole kit, whichever rows are on b.
#[test]
fn a_kit_split_over_empty_chains_sounds_as_one() {
    let (mut s, t) = beat("drum_sampler");
    let whole = live(&s, 512);
    for rows in [ROW_SD, 128.0, 256.0, 16_383.0] {
        put(&mut s, t, rows);
        assert!(near(&live(&s, 512), &whole, 1.0e-5), "rows {rows}: the hats still cut each other");
    }
}

/// A row on b passes b's effects and none of a's, and the others a's and none of b's.
#[test]
fn each_row_goes_through_its_own_chain_alone() {
    let only = |keep: &dyn Fn(u8) -> bool| {
        // (The first a moment in, when the gains have settled.)
        let notes = [(BD, 4), (SD, 6), (BD, 8), (SD, 12)];
        live(&drums("drum_sampler", &notes.into_iter().filter(|n| keep(n.0)).collect::<Vec<_>>()).0, 512)
    };
    let (kick, snare) = (only(&|n| n == BD), only(&|n| n == SD));
    let (mut s, t) = drums("drum_sampler", &[(BD, 4), (SD, 6), (BD, 8), (SD, 12)]);
    put(&mut s, t, ROW_SD);
    let mix = |a: f32, b: f32| -> Vec<f32> { kick.iter().zip(&snare).map(|(k, d)| k * a + d * b).collect() };
    fx(&mut s, t, 0, "gain", &[("gain", -12.0)], false);
    assert!(near(&live(&s, 512), &mix(db_to_gain(-12.0), 1.0), 1.0e-4), "a's is on the kick only");
    fx(&mut s, t, 1, "gain", &[("gain", 6.0)], true);
    assert!(near(&live(&s, 512), &mix(db_to_gain(-12.0), db_to_gain(6.0)), 1.0e-4), "b's is on the snare only");
    // The track's fader is one for both.
    s.track_mut(t).unwrap().mixer.volume_db = -6.0;
    let g = db_to_gain(-6.0);
    assert!(near(&live(&s, 512), &mix(db_to_gain(-12.0) * g, db_to_gain(6.0) * g), 1.0e-4));
}

/// A lane on an effect of b drives it, by the slot it is in.
#[test]
fn a_lane_moves_an_effect_on_b() {
    let (mut s, t) = drums("drum_sampler", &[(BD, 0), (SD, 4), (SD, 12)]);
    put(&mut s, t, ROW_SD);
    fx(&mut s, t, 3, "gain", &[("gain", 0.0)], true);
    let open = live(&s, 480);
    s.track_mut(t).unwrap().lane_mut(&AutoParam::Plugin { slot: 3, param: "gain".into() }).set_point(0, -48.0);
    let shut = live(&s, 480);
    let half = LEN / 2;
    assert!(energy(&shut[half..]) < energy(&open[half..]) * 1.0e-3, "the snare is turned down");
    assert!(near(&shut[..20_000], &open[..20_000], 1.0e-6), "the kick on a is not");
}

/// Chains of unlike latency are heard together, and the track tells the larger.
#[test]
fn the_shorter_chain_waits_for_the_longer() {
    let latency = soundcraft_dsp::create("maximizer").unwrap().latency();
    let (mut s, t) = drums("drum_sampler", &[(BD, 0), (SD, 0), (BD, 8), (SD, 8)]);
    // (Quiet, so the limiter only delays.)
    s.track_mut(t).unwrap().instrument.as_mut().unwrap().params.insert("level".into(), -30.0);
    let plain = render_range(&s, Range::new(0, LEN as i64), 512);
    put(&mut s, t, ROW_SD);
    for on_b in [true, false] {
        s.track_mut(t).unwrap().mixer.inserts[0] = None;
        fx(&mut s, t, 0, "maximizer", &[("threshold", 0.0), ("ceiling", 0.0)], on_b);
        for block in [64, 512] {
            let mut eng = MixEngine::new(SR, block);
            let got = play(&mut eng, &s, 0, block, LEN);
            assert_eq!(eng.latency, latency, "limiter on b: {on_b}");
            assert!(near(&got[latency..], &plain[0][..LEN - latency], 1.0e-4), "limiter on b: {on_b}, block {block}");
        }
        assert!(near(&render_range(&s, Range::new(0, LEN as i64), 512)[0], &plain[0], 1.0e-4), "offline: on the timeline");
    }
}

/// What is played live is what is written out, whatever the block, for both drum devices.
#[test]
fn live_equals_offline_with_rows_on_both_chains() {
    for kit in ["drum_sampler", "drum_synth"] {
        let (mut s, t) = beat(kit);
        put(&mut s, t, ROW_SD + 256.0);
        fx(&mut s, t, 0, "saturator", &[], false);
        fx(&mut s, t, 1, "mod_delay", &[], true);
        let off = render_range(&s, Range::new(0, LEN as i64), 1024);
        assert!(energy(&off[0]) > 1.0);
        assert!(live(&s, 1024) == off[0], "{kit}: live as offline");
        assert!(near(&live(&s, 100), &off[0], 1.0e-4), "{kit}: in any block size");
    }
}

/// A key played live (an audition of a row) goes through the row's chain, stopped too.
#[test]
fn an_auditioned_row_goes_through_its_chain() {
    let (mut s, t) = drums("drum_sampler", &[]);
    s.track_mut(t).unwrap().mixer.input_monitor = true;
    fx(&mut s, t, 0, "gain", &[("gain", -48.0)], true);
    let hit = |s: &Session, note: u8| {
        let mut eng = MixEngine::new(SR, 512);
        eng.monitor_only = true;
        // (The gain settles first.)
        assert_eq!(energy(&play(&mut eng, s, 0, 512, 48_000)), 0.0);
        eng.midi.push(LiveMidi { offset: 10, port: 0, status: 0x90, data1: note, data2: 110 });
        energy(&play(&mut eng, s, 0, 512, 512))
    };
    let (kick, snare) = (hit(&s, BD), hit(&s, SD));
    assert!(kick > 0.0 && snare > 0.0);
    put(&mut s, t, ROW_SD);
    assert_eq!(hit(&s, BD), kick);
    assert!(hit(&s, SD) < snare * 1.0e-3);
}

/// The last row moved back to a while an effect on b still sounds: its echoes go on as if the row
/// had stayed, new hits go through a, and b goes once it is silent.
#[test]
fn the_echoes_on_b_ring_out_when_its_last_row_leaves() {
    let (mut s, t) = drums("drum_sampler", &[(SD, 0)]);
    fx(&mut s, t, 0, "mod_delay", &[("time", 200.0), ("feedback", 60.0), ("mix", 50.0)], true);
    put(&mut s, t, ROW_SD);
    let stayed = play(&mut MixEngine::new(SR, 256), &s, 0, 256, 96_000);
    let mut eng = MixEngine::new(SR, 256);
    eng.set_external_instances(true);
    let mut got = play(&mut eng, &s, 0, 256, 12_800);
    put(&mut s, t, 0.0);
    got.extend(play(&mut eng, &s, 12_800, 256, 96_000 - 12_800));
    assert!(energy(&got[24_000..]) > 1.0e-3, "it echoes on");
    assert!(near(&got, &stayed, 1.0e-6));
    // Back on b while it rings: the same instance plays on.
    put(&mut s, t, ROW_SD);
    let _ = play(&mut eng, &s, 96_000, 256, 512);
    assert!(eng.take_retired().is_empty());
    put(&mut s, t, 0.0);
    let _ = play(&mut eng, &s, 96_512, 256, 20 * 48_000);
    assert!(eng.strips[&t].chain_b.is_none() && eng.take_retired().len() == 1, "silent, it goes");
}

/// A stop that ends the effects' tails leaves nothing to ring out.
#[test]
fn a_ringing_chain_goes_with_the_effects_tails() {
    let (mut s, t) = drums("drum_sampler", &[(SD, 0)]);
    fx(&mut s, t, 0, "mod_delay", &[], true);
    put(&mut s, t, ROW_SD);
    let mut eng = MixEngine::new(SR, 256);
    let _ = play(&mut eng, &s, 0, 256, 4096);
    put(&mut s, t, 0.0);
    let _ = play(&mut eng, &s, 4096, 256, 4096);
    eng.reset_dry();
    let _ = play(&mut eng, &s, 8192, 256, 256);
    assert!(eng.strips[&t].chain_b.is_some());
    eng.reset();
    let _ = play(&mut eng, &s, 8448, 256, 256);
    assert!(eng.strips[&t].chain_b.is_none());
}

/// Rows moved while it plays: b comes in, and what sounds on it plays to its end when its last row
/// leaves.
#[test]
fn a_chain_comes_and_goes_with_its_rows() {
    let (mut s, t) = drums("drum_sampler", &[(OH, 0), (BD, 8)]);
    let whole = live(&s, 256);
    let mut eng = MixEngine::new(SR, 256);
    eng.set_external_instances(true);
    put(&mut s, t, 256.0);
    let mut got = play(&mut eng, &s, 0, 256, 4096);
    assert!(near(&got, &whole[..4096], 1.0e-5));
    // Back on a: what sounds on b goes on.
    put(&mut s, t, 0.0);
    got.extend(play(&mut eng, &s, 4096, 256, whole.len() - 4096));
    assert!(near(&got, &whole, 1.0e-5));
    let _ = play(&mut eng, &s, whole.len(), 256, 20 * 48_000);
    assert!(eng.strips[&t].chain_b.is_none() && eng.take_retired().len() == 1, "its instance is the host's to drop");
}

/// A contraption is struck by the notes of its own chain.
#[test]
fn notes_strike_the_contraptions_of_their_chain() {
    let (mut s, t) = drums("drum_sampler", &[(SD, 4)]);
    s.track_mut(t).unwrap().instrument.as_mut().unwrap().params.insert("level".into(), -48.0);
    fx(&mut s, t, 0, "tg-plate", &[("source", 0.0), ("mix", 100.0), ("drive", -36.0)], false);
    let struck = energy(&live(&s, 512));
    assert!(struck > 0.0);
    put(&mut s, t, ROW_SD);
    assert!(energy(&live(&s, 512)) < struck * 0.01, "the snare on b leaves a's plate still");
    mark(s.track_mut(t).unwrap().mixer.inserts[0].as_mut().unwrap(), true);
    assert!(energy(&live(&s, 512)) > struck * 0.5, "and strikes b's");
}

/// A hosted device is never split: its rows stay on a and b's effects rest.
#[test]
fn a_hosted_kit_is_not_split() {
    let (mut s, t) = beat("clap:some.kit");
    put(&mut s, t, ROW_SD);
    assert_eq!(rows_on_b(&s, s.track(t).unwrap()), 0);
    assert!(!slot_specs(&s).iter().any(|x| x.slot == INSTRUMENT_B_SLOT));
    s.track_mut(t).unwrap().instrument = Some(Insert::new("drum_sampler"));
    assert!(slot_specs(&s).iter().any(|x| x.slot == INSTRUMENT_B_SLOT), "its rows are still set");
}
