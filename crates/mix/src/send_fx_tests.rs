//! tg-basics on the send path (see `send_fx`).

use super::*;
use craft_audio::AudioBuffer;
use soundcraft_model::{AutomationLane, Insert, SendSlot, SourceAudio, SourceId};

const N: usize = 48_000;

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            0.5 * ((s as f32 / u32::MAX as f32) * 2.0 - 1.0)
        })
        .collect()
}

/// A stereo noise track to main with a tg-basics (`params` set on it) as its first insert and
/// send a to an aux's bus (the aux returns nowhere, so main is the track alone).
fn session(params: &[(&str, f32)]) -> (Session, TrackId, BusId) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Stereo, None);
    let buf = AudioBuffer { sample_rate: 48_000, channels: vec![noise(N, 1), noise(N, 2)] };
    s.pool.insert(SourceId(900), Arc::new(SourceAudio::new(buf)));
    let id = s.new_clip_id();
    let bus = s.add_bus("Verb", ChannelFormat::Stereo);
    let aux = s.add_track(TrackKind::Aux, ChannelFormat::Stereo, Some("Verb"));
    let a = s.track_mut(aux).unwrap();
    a.mixer.input = Route::Bus(bus);
    a.mixer.output = Route::None;
    let tr = s.track_mut(t).unwrap();
    tr.playlist_mut().unwrap().clips.push(Clip::audio(id, "noise", SourceId(900), 0, 0, N as i64));
    let mut ins = Insert::new("tg-basics");
    for (k, v) in params {
        ins.params.insert((*k).into(), *v);
    }
    tr.mixer.inserts[0] = Some(ins);
    let mut snd = SendSlot::new(Route::Bus(bus));
    snd.level_db = 0.0;
    tr.mixer.sends[0] = Some(snd);
    (s, t, bus)
}

fn main_of(s: &Session) -> Vec<Vec<f32>> {
    render_range(s, Range::new(0, N as i64), 512)
}

fn bus_of(s: &Session, bus: BusId) -> Vec<Vec<f32>> {
    render_bus(s, bus, Range::new(0, N as i64), 512)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// The share of the highs: the rms of the first difference over the rms.
fn brightness(x: &[f32]) -> f32 {
    let d: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
    rms(&d) / rms(x).max(1e-9)
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

#[test]
fn at_its_defaults_the_send_path_is_bit_identical_to_none() {
    let (bare, _, bus) = session(&[]);
    let mut none = bare.clone();
    none.tracks.iter_mut().for_each(|t| t.mixer.inserts.iter_mut().for_each(|i| *i = None));
    // Every parameter stored at its default, the send instance's and the path's too.
    let all: Vec<(&str, f32)> = soundcraft_dsp::plugins::basics::BASICS_INFO.params.iter().map(|p| (p.id, p.default)).collect();
    let (stored, _, _) = session(&all);
    for s in [&bare, &stored] {
        assert!(main_of(s) == main_of(&none), "main bit for bit");
        assert!(bus_of(s, bus) == bus_of(&none, bus), "the aux's input bit for bit");
    }
}

#[test]
fn the_send_instance_changes_the_aux_input_and_never_the_main_output() {
    let (plain, _, bus) = session(&[]);
    let main = main_of(&plain);
    let dry = bus_of(&plain, bus);
    let settings: &[&[(&str, f32)]] = &[
        &[("send.lowpass", 0.8)],
        &[("send.highpass", 0.6), ("send.b3_gain", 12.0)],
        &[("send.comp_amount", 1.0), ("send.comp_character", 1.0)],
        &[("send.saturation", 1.0), ("send.mod_depth", 1.0)],
        &[("send.lowpass", 0.8), ("send.pre", 1.0), ("send.level", -6.0)],
    ];
    for set in settings {
        let (s, _, _) = session(set);
        assert!(main_of(&s) == main, "{set:?}: main untouched, bit for bit");
        let wet = bus_of(&s, bus);
        assert!(wet != dry, "{set:?}: the aux hears it");
    }
    // The lowpass on the send: the aux input darker, the main as bright as ever.
    let (s, _, _) = session(&[("send.lowpass", 0.8)]);
    let (a, b) = (brightness(&dry[0][4800..]), brightness(&bus_of(&s, bus)[0][4800..]));
    assert!(b < 0.5 * a, "darker: {a} -> {b}");
    // The channel bypassed: its send side still plays.
    let (mut s2, t, _) = session(&[("send.lowpass", 0.8), ("lowpass", 0.8)]);
    s2.track_mut(t).unwrap().mixer.inserts[0].as_mut().unwrap().bypass = true;
    assert!(main_of(&s2) == main, "the channel instance bypassed");
    assert!(bus_of(&s2, bus) == bus_of(&s, bus), "the send instance plays on");
}

#[test]
fn with_the_sends_at_zero_main_is_the_same_and_the_aux_silent() {
    let (plain, _, bus) = session(&[]);
    let (mut s, t, _) = session(&[("send.lowpass", 0.8), ("send.saturation", 1.0)]);
    s.track_mut(t).unwrap().mixer.sends[0].as_mut().unwrap().level_db = soundcraft_dsp::MIN_DB;
    assert!(main_of(&s) == main_of(&plain));
    assert!(bus_of(&s, bus).iter().all(|c| c.iter().all(|x| *x == 0.0)));
}

#[test]
fn post_follows_the_fader_and_pre_does_not_but_its_level() {
    let level = |set: &[(&str, f32)], fader: f32| {
        let (mut s, t, bus) = session(set);
        s.track_mut(t).unwrap().mixer.volume_db = fader;
        db(rms(&bus_of(&s, bus)[0][4800..]))
    };
    for set in [&[][..], &[("send.b2_gain", 6.0)][..]] {
        let post = (level(set, 0.0), level(set, -12.0));
        assert!((post.0 - post.1 - 12.0).abs() < 0.05, "post: down with the fader {post:?}");
    }
    let pre: Vec<(&str, f32)> = vec![("send.pre", 1.0)];
    let at = (level(&pre, 0.0), level(&pre, -12.0), level(&pre, -40.0));
    assert!((at.0 - at.1).abs() < 1e-3 && (at.0 - at.2).abs() < 1e-3, "pre: the fader does not reach it {at:?}");
    let low = level(&[("send.pre", 1.0), ("send.level", -9.0)], -12.0);
    assert!((at.0 - low - 9.0).abs() < 0.05, "pre: its own level {low} vs {}", at.0);
    let off = level(&[("send.pre", 1.0), ("send.level", soundcraft_dsp::plugins::basics::SEND_LEVEL_OFF)], 0.0);
    assert!(off < -150.0, "at the bottom: off ({off})");
    // A fader move while playing: post moves with it, pre does not.
    let (mut s, t, bus) = session(&[("send.pre", 1.0)]);
    let tr = s.track_mut(t).unwrap();
    let lane = tr.lane_mut(&AutoParam::Volume);
    lane.set_point(0, 0.0);
    lane.set_point(24_000, -24.0);
    let b = bus_of(&s, bus);
    let main = main_of(&s);
    assert!((db(rms(&b[0][2000..4000])) - db(rms(&b[0][44_000..46_000]))).abs() < 1.0, "pre: steady");
    assert!(db(rms(&main[0][2000..4000])) - db(rms(&main[0][44_000..46_000])) > 20.0, "main follows the fader");
}

#[test]
fn a_lane_on_a_send_parameter_plays_and_main_stays_put() {
    let (plain, _, bus) = session(&[]);
    let (mut s, t, _) = session(&[("send.lowpass", 0.0)]);
    let tr = s.track_mut(t).unwrap();
    let mut lane = AutomationLane::new(AutoParam::Plugin { slot: 0, param: "send.lowpass".into() });
    lane.set_point(0, 0.0);
    lane.set_point(23_999, 0.0);
    lane.set_point(24_000, 0.9);
    tr.automation.push(lane);
    let b = bus_of(&s, bus);
    let first = brightness(&b[0][4800..20_000]);
    let second = brightness(&b[0][30_000..46_000]);
    assert!(second < 0.5 * first, "the lane darkens the second half: {first} -> {second}");
    assert!(b[0][..23_000] == bus_of(&plain, bus)[0][..23_000], "before it moves: bit for bit");
    assert!(main_of(&s) == main_of(&plain));
}

#[test]
fn the_offline_render_is_the_realtime_one() {
    let (s, _, bus) = session(&[("send.lowpass", 0.7), ("send.comp_amount", 0.8), ("send.mod_depth", 0.5), ("send.pre", 1.0), ("send.level", -3.0)]);
    let offline = bus_of(&s, bus);
    // Realtime: external instances, the block size the device asks for.
    let mut eng = MixEngine::new(48_000.0, 256);
    eng.set_external_instances(true);
    eng.ensure_synced(&s);
    let mut out = vec![vec![0.0; 256]; 2];
    let mut live = vec![Vec::new(), Vec::new()];
    let mut pos = 0i64;
    while (pos as usize) < N {
        let n = 256.min(N - pos as usize);
        eng.render_bus_out(&s, pos, n, bus, &mut out);
        for (l, o) in live.iter_mut().zip(&out) {
            l.extend_from_slice(&o[..n]);
        }
        pos += n as i64;
    }
    assert!(live == offline, "the same samples");
}

/// What it costs (printed; run alone for numbers): one track, a second of audio, no tg-basics,
/// tg-basics at its defaults, the send instance busy.
#[test]
fn what_it_costs() {
    let (bare, _, bus) = session(&[]);
    let mut none = bare.clone();
    none.tracks.iter_mut().for_each(|t| t.mixer.inserts.iter_mut().for_each(|i| *i = None));
    let (busy, _, _) =
        session(&[("send.lowpass", 0.7), ("send.b2_gain", 6.0), ("send.comp_amount", 0.8), ("send.saturation", 0.5), ("send.mod_depth", 0.5)]);
    let time = |s: &Session| {
        let t = std::time::Instant::now();
        for _ in 0..5 {
            let _ = bus_of(s, bus);
        }
        t.elapsed().as_secs_f64() / 5.0
    };
    let (a, b, c) = (time(&none), time(&bare), time(&busy));
    eprintln!("a second of one track: no tg-basics {:.2} ms, at its defaults {:.2} ms, send instance busy {:.2} ms", a * 1e3, b * 1e3, c * 1e3);
}
