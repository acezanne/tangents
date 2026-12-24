//! tg-synth's voice switch: poly (as it always was) and mono (one voice, last note priority,
//! legato, the glide time on a legato move).

use crate::Plugin;

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;

fn synth() -> Box<dyn Plugin> {
    let mut s = crate::create("subtractive_synth").expect("the synth");
    s.prepare(SR, BLOCK, 1);
    s
}

/// A note event: (sample, note, velocity; 0 is an off).
type Ev = (usize, u8, u8);

/// `len` samples of `s` playing `evs` (sorted by sample), one block at a time.
fn render(s: &mut dyn Plugin, evs: &[Ev], len: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(len);
    let mut io = vec![vec![0.0f32; BLOCK]];
    let mut at = 0;
    while at < len {
        let n = BLOCK.min(len - at);
        for &(t, note, vel) in evs.iter().filter(|e| e.0 >= at && e.0 < at + n) {
            if vel == 0 {
                s.note_off(t - at, note);
            } else {
                s.note_on(t - at, note, vel);
            }
        }
        io[0].fill(0.0);
        s.process(&mut io, n);
        out.extend_from_slice(&io[0][..n]);
        at += n;
    }
    out
}

fn hash(x: &[f32]) -> u64 {
    x.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, v| (h ^ u64::from(v.to_bits())).wrapping_mul(0x0100_0000_01b3))
}

/// A chord, a line over it, a glide setting, sustain and release: what existing projects play.
fn golden_take(s: &mut dyn Plugin) -> Vec<f32> {
    let evs = [
        (0, 48, 100),
        (100, 55, 90),
        (230, 60, 110),
        (9000, 64, 70),
        (12000, 64, 0),
        (14000, 67, 80),
        (20000, 48, 0),
        (20000, 55, 0),
        (21000, 67, 0),
        (22000, 60, 0),
        (26000, 72, 127),
        (30000, 72, 0),
    ];
    render(s, &evs, 40_000)
}

const GOLDEN_PLAIN: u64 = 0x799c_0e46_b894_4b79;
const GOLDEN_GLIDE: u64 = 0x069d_ef28_b0ba_70a2;

#[test]
fn poly_by_default_sounds_bit_identical_to_before_the_switch() {
    let mut s = synth();
    let plain = hash(&golden_take(s.as_mut()));
    let mut s = synth();
    s.set_param("glide", 120.0);
    s.set_param("osc2_wave", 1.0);
    let glide = hash(&golden_take(s.as_mut()));
    assert_eq!((plain, glide), (GOLDEN_PLAIN, GOLDEN_GLIDE), "plain {plain:#x} glide {glide:#x}");
}

// ---- mono -----------------------------------------------------------------------------

use super::{Stage, SubtractiveSynth};

/// A plain sine through an open filter (one pitch reads cleanly), `voice` and `glide` set.
fn plain(mono: bool, glide: f32) -> SubtractiveSynth {
    let mut s = SubtractiveSynth::new();
    s.prepare(SR, BLOCK, 1);
    for (id, v) in [
        ("osc1_wave", 2.0),
        ("osc_mix", 0.0),
        ("cutoff", 20_000.0),
        ("resonance", 0.0),
        ("filter_env_amount", 0.0),
        ("velocity", 0.0),
        ("amp_attack", 2.0),
        ("amp_sustain", 100.0),
        ("glide", glide),
        ("voice", if mono { 1.0 } else { 0.0 }),
    ] {
        assert!(s.set_param(id, v), "{id}");
    }
    s
}

/// One plain voice's peak: the synth's 0.3 headroom at its -6 dB level.
const PEAK: f32 = 0.3 * 0.501_187_2;

/// Voices sounding and not letting go.
fn gated(s: &SubtractiveSynth) -> usize {
    s.voices.iter().filter(|v| v.active() && v.amp.stage != Stage::Release).count()
}

fn sounding(s: &SubtractiveSynth) -> usize {
    s.voices.iter().filter(|v| v.active()).count()
}

fn mono_voice(s: &SubtractiveSynth) -> &super::Voice {
    &s.voices[s.mono_voice]
}

/// The pitch of `x` from its rising zero crossings (Hz).
fn pitch(x: &[f32]) -> f32 {
    let ups: Vec<usize> = x.windows(2).enumerate().filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0).map(|(i, _)| i).collect();
    match (ups.first(), ups.last()) {
        (Some(a), Some(b)) if ups.len() > 2 => (ups.len() - 1) as f32 * SR / (b - a) as f32,
        _ => 0.0,
    }
}

fn hz(note: u8) -> f32 {
    crate::util::note_hz(f32::from(note))
}

fn near(a: f32, b: f32) -> bool {
    (a / b - 1.0).abs() < 0.01
}

/// Largest step between neighbouring samples in `x`.
fn max_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

#[test]
fn the_voice_switch_is_the_last_parameter_stepped_poly_by_default() {
    let info = &super::SYNTH_INFO;
    let p = info.params.last().expect("a parameter");
    assert_eq!((p.id, p.default, p.choices.len()), ("voice", 0.0, 2));
    assert_eq!(info.params.iter().position(|q| q.id == "voice"), Some(super::VOICE));
    assert_eq!(info.params[16].id, "glide", "the others keep their places");
}

#[test]
fn mono_plays_one_voice_overlapping_notes_never_sum() {
    let mut s = plain(true, 0.0);
    let evs = [(0, 48, 100), (4800, 55, 100), (9600, 60, 100), (14_400, 64, 100), (19_200, 55, 0), (24_000, 64, 0)];
    let mut at = 0;
    for chunk in [4800, 4800, 4800, 4800, 4800, 4800] {
        let mine: Vec<Ev> = evs.iter().filter(|e| e.0 >= at && e.0 < at + chunk).map(|e| (e.0 - at, e.1, e.2)).collect();
        let x = render(&mut s, &mine, chunk);
        assert!(sounding(&s) <= 1 && gated(&s) <= 1, "one voice at {at}");
        assert!(x.iter().all(|v| v.abs() <= PEAK * 1.02), "never two voices summed at {at}");
        at += chunk;
    }
    // Poly sums them: the same lines, the peaks add up.
    let mut p = plain(false, 0.0);
    let x = render(&mut p, &evs, 19_000);
    assert!(gated(&p) == 4 && x.iter().any(|v| v.abs() > PEAK * 2.0));
}

#[test]
fn the_newest_note_sounds_and_letting_it_go_returns_to_the_held_one() {
    let mut s = plain(true, 0.0);
    let x = render(&mut s, &[(0, 48, 100)], 9600);
    assert!(near(pitch(&x[2400..]), hz(48)));
    let x = render(&mut s, &[(0, 60, 100)], 9600);
    assert!(near(pitch(&x[480..]), hz(60)), "last note priority: {}", pitch(&x[480..]));
    let x = render(&mut s, &[(0, 55, 100)], 9600);
    assert!(near(pitch(&x[480..]), hz(55)));
    // 60 let go (not sounding): nothing changes; 55 let go: back to 48, still held.
    let x = render(&mut s, &[(0, 60, 0)], 9600);
    assert!(near(pitch(&x[480..]), hz(55)));
    let x = render(&mut s, &[(0, 55, 0)], 9600);
    assert!(near(pitch(&x[480..]), hz(48)), "back to the held note: {}", pitch(&x[480..]));
    assert_eq!(mono_voice(&s).amp.stage, Stage::Sustain, "returned legato, not retriggered");
    let _ = render(&mut s, &[(0, 48, 0)], 48_000);
    assert_eq!(sounding(&s), 0, "all let go: silence");
}

#[test]
fn legato_keeps_the_envelope_a_detached_note_retriggers() {
    let mut s = plain(true, 0.0);
    s.set_param("amp_attack", 200.0);
    s.set_param("amp_decay", 20.0);
    s.set_param("amp_sustain", 50.0);
    let _ = render(&mut s, &[(0, 48, 100)], 24_000);
    assert_eq!(mono_voice(&s).amp.stage, Stage::Sustain);
    // Legato: the envelope stays where it is, sample after sample.
    let mut io = vec![vec![0.0f32; 1]];
    s.note_on(0, 60, 100);
    for _ in 0..4800 {
        s.process(&mut io, 1);
        let v = mono_voice(&s);
        assert_eq!(v.amp.stage, Stage::Sustain, "no retrigger");
        assert!((v.amp.level - 0.5).abs() < 1e-3, "no dip: {}", v.amp.level);
    }
    // Detached: both let go, a gap, a new note starts its attack again.
    let _ = render(&mut s, &[(0, 60, 0), (0, 48, 0)], 2400);
    let _ = render(&mut s, &[(0, 52, 100)], 64);
    assert_eq!(mono_voice(&s).amp.stage, Stage::Attack, "a note with nothing held retriggers");
}

#[test]
fn a_legato_move_takes_the_glide_time() {
    let mut s = plain(true, 200.0);
    let _ = render(&mut s, &[(0, 48, 100)], 24_000);
    assert!(near(mono_voice(&s).freq, hz(48)));
    let _ = render(&mut s, &[(0, 60, 100)], 960); // 20 ms
    let f = mono_voice(&s).freq;
    assert!(f > hz(48) * 1.05 && f < hz(60) * 0.95, "on the way: {f}");
    let _ = render(&mut s, &[], 9600 - 960); // 200 ms
    let f = mono_voice(&s).freq;
    assert!(f > hz(48) + 0.9 * (hz(60) - hz(48)) && f < hz(60), "most of the way at the glide time: {f}");
    let _ = render(&mut s, &[], 24_000);
    assert!(near(mono_voice(&s).freq, hz(60)));
    // Glide 0: there at once.
    let mut s = plain(true, 0.0);
    let _ = render(&mut s, &[(0, 48, 100)], 4800);
    let _ = render(&mut s, &[(0, 60, 100)], 2);
    assert!(near(mono_voice(&s).freq, hz(60)));
}

#[test]
fn a_legato_pitch_move_is_continuous() {
    for glide in [0.0, 80.0] {
        let mut s = plain(true, glide);
        let _ = render(&mut s, &[(0, 48, 100)], 9600);
        let x = render(&mut s, &[(37, 72, 100)], 4800);
        // The steepest a steady sine at the new pitch gets (its own step), and a little.
        let steady = PEAK * 2.0 * std::f32::consts::PI * hz(72) / SR;
        let step = max_step(&x);
        assert!(step < steady * 1.15, "glide {glide}: a jump of {step} (a sine's own {steady})");
        // And back down to the held note.
        let x = render(&mut s, &[(11, 72, 0)], 4800);
        assert!(max_step(&x) < steady * 1.15, "glide {glide}: back down");
    }
}

#[test]
fn switching_poly_to_mono_mid_chord_keeps_the_newest_and_releases_the_rest() {
    let mut s = plain(false, 0.0);
    let _ = render(&mut s, &[(0, 48, 100), (10, 52, 100), (20, 55, 100)], 9600);
    assert_eq!(gated(&s), 3);
    let before = render(&mut s, &[], 480);
    s.set_param("voice", 1.0);
    let x = render(&mut s, &[], 9600);
    assert_eq!(gated(&s), 1, "one voice held on");
    assert!(near(mono_voice(&s).freq, hz(55)), "the newest");
    assert!(x.iter().all(|v| v.is_finite() && v.abs() < 1.0));
    // The others fade on their release (no cut): no step steeper than the chord's own.
    let edge = max_step(&before).max(max_step(&x[..480]));
    assert!(max_step(&x[..480]) <= edge && edge < 0.1, "{edge}");
    // The chord's notes are the held stack: 55 let go returns to 52, then 48.
    let x = render(&mut s, &[(0, 55, 0)], 4800);
    assert!(near(pitch(&x[480..]), hz(52)), "{}", pitch(&x[480..]));
    let _ = render(&mut s, &[(0, 52, 0), (0, 48, 0)], 48_000);
    assert_eq!(sounding(&s), 0, "no hung notes");
    let x = render(&mut s, &[], 4800);
    assert!(x.iter().all(|v| v.abs() < 1e-6), "silence after the release");
}

#[test]
fn switching_mono_to_poly_lets_the_held_note_ring_and_nothing_hangs() {
    let mut s = plain(true, 0.0);
    let _ = render(&mut s, &[(0, 48, 100), (100, 60, 100)], 9600);
    s.set_param("voice", 0.0);
    let _ = render(&mut s, &[(0, 64, 100)], 4800);
    assert_eq!(gated(&s), 2, "poly again: the held note and the new one");
    let _ = render(&mut s, &[(0, 60, 0), (0, 48, 0), (0, 64, 0)], 48_000);
    assert_eq!(sounding(&s), 0, "no hung notes");
}

#[test]
fn mono_survives_a_sweep_of_lines_glides_and_switches() {
    let mut seed = 0x2545_f491_u32;
    let mut rnd = move |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n
    };
    for glide in [0.0, 5.0, 60.0, 400.0, 1000.0] {
        let mut s = synth();
        s.set_param("glide", glide);
        s.set_param("voice", 1.0);
        let mut held: Vec<u8> = Vec::new();
        for round in 0..400 {
            let mut evs = Vec::new();
            for _ in 0..rnd(4) {
                let t = rnd(BLOCK as u32) as usize;
                if !held.is_empty() && rnd(2) == 0 {
                    let n = held.remove(rnd(held.len() as u32) as usize);
                    evs.push((t, n, 0));
                } else {
                    let n = 24 + rnd(80) as u8;
                    held.push(n);
                    evs.push((t, n, 1 + rnd(127) as u8));
                }
            }
            evs.sort_by_key(|e| e.0);
            if round % 37 == 0 {
                s.set_param("voice", rnd(2) as f32);
            }
            let x = render(s.as_mut(), &evs, BLOCK);
            assert!(x.iter().all(|v| v.is_finite() && v.abs() < 4.0), "glide {glide} round {round}");
        }
        let offs: Vec<Ev> = held.iter().map(|n| (0, *n, 0)).collect();
        let _ = render(s.as_mut(), &offs, 48_000 * 3);
        let x = render(s.as_mut(), &[], 4800);
        assert!(x.iter().all(|v| v.abs() < 1e-5), "glide {glide}: silent after all let go");
    }
}

/// Writes 32-bit float mono WAV.
fn write_wav(path: &std::path::Path, x: &[f32]) {
    let data = (4 * x.len()) as u32;
    let mut b = Vec::with_capacity(44 + 4 * x.len());
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    for v in [16u32.to_le_bytes(), [3, 0, 1, 0], (SR as u32).to_le_bytes(), (SR as u32 * 4).to_le_bytes(), [4, 0, 32, 0]] {
        b.extend_from_slice(&v);
    }
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for v in x {
        b.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

#[test]
#[ignore = "renders the demos into $TG_DEMO_DIR"]
fn demos() {
    let Ok(dir) = std::env::var("TG_DEMO_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    // A legato bass line at 124 bpm: each note held into the next (an eighth overlapping).
    let eighth = (SR * 60.0 / 124.0 / 2.0) as usize;
    let line = [36u8, 36, 48, 43, 46, 36, 41, 43, 36, 39, 48, 46, 43, 41, 39, 36];
    let mut evs: Vec<Ev> = Vec::new();
    for (i, n) in line.iter().enumerate() {
        evs.push((i * eighth, *n, 100));
        evs.push(((i + 1) * eighth + eighth / 4, *n, 0));
    }
    evs.sort_by_key(|e| (e.0, e.2 != 0));
    for (name, mono, glide) in [("voice-poly", false, 0.0), ("voice-mono", true, 0.0), ("voice-mono-glide", true, 90.0)] {
        let mut s = synth();
        for (id, v) in [("cutoff", 700.0), ("resonance", 45.0), ("filter_env_amount", 50.0), ("amp_release", 120.0), ("glide", glide)] {
            s.set_param(id, v);
        }
        s.set_param("voice", if mono { 1.0 } else { 0.0 });
        let x = render(s.as_mut(), &evs, line.len() * eighth + SR as usize);
        write_wav(&dir.join(format!("{name}.wav")), &x);
    }
}

/// `len` samples of `s` with a canvas slide of `semis` given at sample `at` (before any note
/// there, as the host gives it), then `evs`.
fn render_slid(s: &mut SubtractiveSynth, slide: Option<(usize, f32)>, evs: &[Ev], len: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(len);
    let mut io = vec![vec![0.0f32; BLOCK]];
    let mut at = 0;
    while at < len {
        let n = BLOCK.min(len - at);
        if let Some((t, v)) = slide.filter(|(t, _)| *t >= at && *t < at + n) {
            assert!(s.slide(t - at, v));
        }
        for &(t, note, vel) in evs.iter().filter(|e| e.0 >= at && e.0 < at + n) {
            if vel == 0 {
                s.note_off(t - at, note);
            } else {
                s.note_on(t - at, note, vel);
            }
        }
        io[0].fill(0.0);
        s.process(&mut io, n);
        out.extend_from_slice(&io[0][..n]);
        at += n;
    }
    out
}

#[test]
fn a_slide_bends_by_its_semitones_apart_from_the_wheel_which_keeps_two() {
    let mut s = plain(false, 0.0);
    let _ = render_slid(&mut s, None, &[(0, 60, 100)], 4800);
    // A slide up an octave: 2:1, smoothed over a few ms.
    let x = render_slid(&mut s, Some((0, 12.0)), &[], 9600);
    assert!(near(pitch(&x[4800..]), hz(72)), "{}", pitch(&x[4800..]));
    // The wheel at its top on top: two more semitones (its range as ever).
    s.midi(0, [0xE0, 0x7F, 0x7F]);
    let x = render_slid(&mut s, None, &[], 9600);
    assert!((pitch(&x[4800..]) / hz(74) - 1.0).abs() < 0.01, "{}", pitch(&x[4800..]));
    // Wheel alone after the slide is back at 0: two semitones.
    let x = render_slid(&mut s, Some((0, 0.0)), &[], 9600);
    assert!((pitch(&x[4800..]) / hz(62) - 1.0).abs() < 0.01, "{}", pitch(&x[4800..]));
    // The slide is clamped at ±12 (the built-ins' reach).
    let mut s = plain(false, 0.0);
    let _ = render_slid(&mut s, Some((0, 40.0)), &[(0, 60, 100)], 4800);
    let x = render_slid(&mut s, None, &[], 9600);
    assert!(near(pitch(&x[4800..]), hz(72)));
}

#[test]
fn a_note_struck_with_a_slide_does_not_glide() {
    // Mono, a long glide: a legato move normally glides from the held note.
    let mut s = plain(true, 400.0);
    let _ = render_slid(&mut s, None, &[(0, 48, 100)], 24_000);
    let _ = render_slid(&mut s, None, &[(0, 60, 100)], 960);
    assert!(mono_voice(&s).freq < hz(60) * 0.95, "gliding without a slide");
    // The same move struck with a slide (even of 0 semitones: where a slide out begins): there
    // at once.
    let mut s = plain(true, 400.0);
    let _ = render_slid(&mut s, None, &[(0, 48, 100)], 24_000);
    let x = render_slid(&mut s, Some((0, 0.0)), &[(0, 60, 100)], 4800);
    assert!(near(mono_voice(&s).freq, hz(60)));
    assert!(near(pitch(&x[480..]), hz(60)), "{}", pitch(&x[480..]));
    // Poly with glide: likewise.
    let mut s = plain(false, 400.0);
    let _ = render_slid(&mut s, None, &[(0, 48, 100), (4800, 48, 0)], 9600);
    let x = render_slid(&mut s, Some((0, -5.0)), &[(0, 60, 100)], 9600);
    assert!((pitch(&x[2400..]) / hz(55) - 1.0).abs() < 0.01, "on the curve's pitch at once: {}", pitch(&x[2400..]));
}

#[test]
fn the_filter_played_live_darkens_and_gives_the_pad_back() {
    let level = |cc: &[u8]| {
        let mut s = synth();
        s.set_param("cutoff", 18_000.0);
        cc.iter().for_each(|v| s.midi(0, [0xB0, crate::LIVE_FILTER_CC, *v]));
        let x = render(s.as_mut(), &[(0, 72, 110)], 9_600);
        x[4_800..].iter().map(|v| v * v).sum::<f32>()
    };
    assert!(level(&[10]) < 0.5 * level(&[]), "{} {}", level(&[10]), level(&[]));
    assert!(level(&[10, 0]) > 0.9 * level(&[]));
}
