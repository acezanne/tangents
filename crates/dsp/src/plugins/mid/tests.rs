use super::bank::GmBank;
use super::names::{KIT_FAMILY, PROGRAMS, SOUND_COUNT, SOUNDS, family_of, family_sounds};
use super::*;
use crate::Plugin;
use std::sync::OnceLock;

const SR: f32 = 48_000.0;

/// The tiny bank made in code (see `tiny`), read once.
fn tiny() -> Arc<GmBank> {
    static BANK: OnceLock<Arc<GmBank>> = OnceLock::new();
    BANK.get_or_init(|| Arc::new(GmBank::read(&super::tiny::bytes()).expect("the tiny soundfont reads"))).clone()
}

#[derive(Clone, Copy)]
enum Ev {
    On(u8, u8),
    Off(u8),
    Midi([u8; 3]),
    Param(&'static str, f32),
}

/// A tg-mid on the tiny bank at `sr`, `params` set.
fn mid_at(sr: f32, params: &[(&str, f32)]) -> Mid {
    let mut m = Mid::with_bank(Some(tiny()));
    for (id, v) in params {
        assert!(m.set_param(id, *v), "{id}");
    }
    m.prepare(sr, 512, 2);
    m
}

fn mid(params: &[(&str, f32)]) -> Mid {
    mid_at(SR, params)
}

/// Renders `frames` in blocks `blocks` (cycled), events at their frames; both channels.
fn render_in(m: &mut Mid, events: &[(usize, Ev)], frames: usize, blocks: &[usize]) -> [Vec<f32>; 2] {
    let mut out = [Vec::with_capacity(frames), Vec::with_capacity(frames)];
    let mut at = 0;
    let mut b = 0;
    while at < frames {
        let n = blocks[b % blocks.len()].min(frames - at).max(1);
        b += 1;
        for (f, e) in events.iter().filter(|(f, _)| *f >= at && *f < at + n) {
            let off = f - at;
            match *e {
                Ev::On(k, v) => m.note_on(off, k, v),
                Ev::Off(k) => m.note_off(off, k),
                Ev::Midi(msg) => m.midi(off, msg),
                Ev::Param(id, v) => {
                    m.set_param(id, v);
                }
            }
        }
        let mut io = vec![vec![0.0f32; n]; 2];
        m.process(&mut io, n);
        out[0].extend_from_slice(&io[0]);
        out[1].extend_from_slice(&io[1]);
        at += n;
    }
    out
}

fn render(m: &mut Mid, events: &[(usize, Ev)], frames: usize) -> [Vec<f32>; 2] {
    render_in(m, events, frames, &[512])
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, v| a.max(v.abs()))
}

fn secs(s: f32) -> usize {
    (s * SR) as usize
}

/// Energy (dB) of `x` above and below `split` Hz.
fn bands(x: &[f32], split: f32) -> (f32, f32) {
    let n = 8_192;
    let db = crate::spectrum::magnitude_db(&x[..n], n);
    let (mut lo, mut hi) = (0.0f32, 0.0f32);
    for (k, d) in db.iter().enumerate() {
        let e = 10f32.powf(d / 10.0);
        if crate::spectrum::bin_hz(k, n, SR) < split { lo += e } else { hi += e }
    }
    (10.0 * lo.max(1e-20).log10(), 10.0 * hi.max(1e-20).log10())
}

#[test]
fn the_sound_list_is_the_gm_programs_in_their_families_then_the_kits() {
    assert_eq!(SOUNDS.len(), SOUND_COUNT);
    assert!(SOUNDS.iter().all(|s| *s == s.to_lowercase() && !s.is_empty()));
    assert_eq!(SOUNDS[0], "acoustic grand piano");
    assert_eq!(SOUNDS[33], "electric bass (finger)");
    assert_eq!(SOUNDS[127], "gunshot");
    assert_eq!(family_of(0), 0);
    assert_eq!(family_of(127), 15);
    assert_eq!(family_of(PROGRAMS), KIT_FAMILY);
    assert!(family_sounds(KIT_FAMILY).all(|i| SOUNDS[i].contains("kit")));
    let p = MID_INFO.param("sound").unwrap();
    assert_eq!((p.max as usize + 1, p.unit), (SOUND_COUNT, Unit::Choice));
}

#[test]
fn a_note_sounds_while_held_and_its_release_ends_it() {
    let mut m = mid(&[]);
    let x = render(&mut m, &[(0, Ev::On(69, 100)), (secs(0.5), Ev::Off(69))], secs(1.5));
    assert!(rms(&x[0][secs(0.1)..secs(0.5)]) > 0.05, "it sounds");
    // The 0.3 s release: still ringing just after, silent a second later.
    assert!(rms(&x[0][secs(0.52)..secs(0.55)]) > 0.01);
    assert!(peak(&x[0][secs(1.3)..]) == 0.0, "the release ends it");
    assert_eq!(m.voices_on(), 0);
    // Exactly at its frame: nothing before the note's offset.
    let mut m = mid(&[]);
    let x = render(&mut m, &[(300, Ev::On(69, 100))], 1_024);
    assert!(x[0][..300].iter().all(|v| *v == 0.0) && x[0][300..400].iter().any(|v| *v != 0.0));
}

#[test]
fn the_sustain_pedal_holds_let_go_notes_until_it_rises() {
    let mut m = mid(&[]);
    let pedal = |v: u8| Ev::Midi([0xB0, 64, v]);
    let x = render(&mut m, &[(0, pedal(127)), (0, Ev::On(69, 100)), (secs(0.2), Ev::Off(69)), (secs(1.0), pedal(0))], secs(2.0));
    assert!(rms(&x[0][secs(0.8)..secs(1.0)]) > 0.05, "held by the pedal");
    assert!(peak(&x[0][secs(1.8)..]) == 0.0, "let go when it rises");
}

#[test]
fn the_polyphony_is_capped_and_the_stolen_fade_without_clicks() {
    let mut m = mid(&[]);
    let events: Vec<(usize, Ev)> = (0..100u8).map(|i| (usize::from(i) * 64, Ev::On(20 + i, 90))).collect();
    let x = render(&mut m, &events, secs(0.4));
    assert!(m.voices_counted() <= POLY, "{}", m.voices_counted());
    assert!(m.voices_on() <= SLOTS);
    assert!(x[0].iter().chain(&x[1]).all(|v| v.is_finite()));
    // No step bigger than the loudest sine's own: the stolen voices fade out.
    let worst = x[0].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(worst < 0.5 * peak(&x[0]), "{worst} vs {}", peak(&x[0]));
}

#[test]
fn changing_the_sound_mid_note_neither_clicks_nor_hangs() {
    let mut m = mid(&[]);
    let change = secs(0.25);
    let x = render(&mut m, &[(0, Ev::On(69, 100)), (change, Ev::Param("sound", 1.0)), (secs(0.5), Ev::Off(69))], secs(1.5));
    let steps = |a: usize, b: usize| x[0][a..b].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    let before = steps(secs(0.1), change - 512);
    let around = steps(change - 512, change + secs(0.1));
    assert!(around <= before * 1.05, "{around} vs {before}");
    assert!(peak(&x[0][secs(1.3)..]) == 0.0 && m.voices_on() == 0, "the old note still ends");
    // The next note plays the new sound (the saw: much brighter).
    let y = render(&mut m, &[(0, Ev::On(69, 100))], secs(0.3));
    let (lo, hi) = bands(&y[0][secs(0.1)..], 2_000.0);
    assert!(hi > lo - 20.0, "the saw's highs: {lo:.1} / {hi:.1} dB");
}

#[test]
fn a_fast_sweep_of_the_sound_while_notes_sound_stays_finite_and_hangs_nothing() {
    // Every sound in turn, one a block (as a lane or the patch slider sweeps it), notes held
    // and struck over it; then let go: everything ends.
    let mut m = mid(&[]);
    let mut events = vec![(0, Ev::On(48, 100)), (0, Ev::On(60, 100))];
    for n in 0..SOUND_COUNT {
        let at = n * 64;
        events.push((at, Ev::Param("sound", n as f32)));
        if n % 8 == 0 {
            events.push((at + 1, Ev::On(64 + (n / 8 % 12) as u8, 90)));
            events.push((at + 300, Ev::Off(64 + (n / 8 % 12) as u8)));
        }
    }
    let end = SOUND_COUNT * 64 + 400;
    events.push((end, Ev::Off(48)));
    events.push((end, Ev::Off(60)));
    let x = render_in(&mut m, &events, end + secs(6.0), &[64]);
    assert!(x[0].iter().chain(&x[1]).all(|v| v.is_finite() && v.abs() < 16.0));
    assert!(peak(&x[0][end + secs(5.5)..]) == 0.0 && m.voices_on() == 0, "every note ends");
}

#[test]
fn the_filter_pad_darkens_and_fully_open_passes_the_bank_sound_exactly() {
    let note = [(0, Ev::On(57, 110))];
    let open = render(&mut mid(&[("sound", 1.0)]), &note, secs(0.4));
    let mut bare = mid(&[("sound", 1.0)]);
    bare.bare = true;
    let bare = render(&mut bare, &note, secs(0.4));
    assert_eq!(open, bare, "open and no resonance: the bank's sound, untouched");
    let dark = render(&mut mid(&[("sound", 1.0), ("cutoff", 600.0)]), &note, secs(0.4));
    let (lo_o, hi_o) = bands(&open[0][secs(0.1)..], 2_000.0);
    let (lo_d, hi_d) = bands(&dark[0][secs(0.1)..], 2_000.0);
    assert!(hi_d < hi_o - 20.0, "highs {hi_o:.1} → {hi_d:.1} dB");
    assert!((lo_d - lo_o).abs() < 6.0, "lows {lo_o:.1} → {lo_d:.1} dB");
    // Resonance lifts the band at the cutoff.
    let ring = render(&mut mid(&[("sound", 1.0), ("cutoff", 600.0), ("resonance", 90.0)]), &note, secs(0.4));
    assert!(rms(&ring[0][secs(0.1)..]) > rms(&dark[0][secs(0.1)..]));
}

#[test]
fn the_envelope_at_rest_is_the_banks_and_attack_and_release_do_what_they_say() {
    let note = [(0, Ev::On(69, 100)), (secs(1.0), Ev::Off(69))];
    let rest = render(&mut mid(&[]), &note, secs(2.5));
    let mut bare = mid(&[]);
    bare.bare = true;
    assert_eq!(rest, render(&mut bare, &note, secs(2.5)), "at rest the envelope is the bank's");
    // Where the level first reaches half its peak.
    let rise = |x: &[f32]| {
        let p = peak(&x[..secs(1.0)]);
        x.iter().position(|v| v.abs() >= 0.5 * p).unwrap_or(usize::MAX)
    };
    let slow = render(&mut mid(&[("attack", 60.0)]), &note, secs(2.5));
    assert!(rise(&slow[0]) > rise(&rest[0]) + secs(0.3), "{} vs {}", rise(&slow[0]), rise(&rest[0]));
    // The last sample over -60 dB of the peak.
    let end = |x: &[f32]| {
        let p = peak(x);
        x.iter().rposition(|v| v.abs() > 1e-3 * p).unwrap_or(0)
    };
    let long = render(&mut mid(&[("release", 50.0)]), &note, secs(6.0));
    assert!(end(&long[0]) > end(&rest[0]) + secs(1.0), "{} vs {}", end(&long[0]), end(&rest[0]));
    let short = render(&mut mid(&[("release", -100.0)]), &note, secs(2.5));
    assert!(end(&short[0]) < end(&rest[0]));
    // Sustain down to nothing: the held note falls silent (the sine has no decay of its own,
    // so the bank's sustain is full; at -100 % it decays away).
    let none = render(&mut mid(&[("sustain", -100.0), ("decay", -50.0)]), &note, secs(1.0));
    assert!(rms(&none[0][secs(0.8)..secs(1.0)]) < 0.1 * rms(&rest[0][secs(0.8)..secs(1.0)]));
    assert_eq!(shaped_time(0.25, 0.0, 4.0), 0.25);
    assert_eq!(shaped_sustain(0.4, 0.0), 0.4);
}

#[test]
fn chorus_and_reverb_at_zero_are_dry_exactly_and_up_they_add_space() {
    let note = [(0, Ev::On(69, 100)), (secs(0.4), Ev::Off(69))];
    let dry = render(&mut mid(&[]), &note, secs(2.0));
    let mut bare = mid(&[]);
    bare.bare = true;
    assert_eq!(dry, render(&mut bare, &note, secs(2.0)), "no chorus, no reverb: dry, bit for bit");
    let chorus = render(&mut mid(&[("chorus", 80.0)]), &note, secs(2.0));
    assert_ne!(chorus[0], chorus[1], "the chorus spreads left from right");
    let wet = render(&mut mid(&[("reverb", 80.0)]), &note, secs(2.0));
    // After the note's release the reverb rings on.
    let tail = secs(0.9)..secs(1.4);
    assert!(peak(&dry[0][tail.clone()]) == 0.0 && rms(&wet[0][tail]) > 1e-3);
}

#[test]
fn any_buffer_size_renders_what_one_big_buffer_does_and_twice_the_same() {
    let events: Vec<(usize, Ev)> = vec![
        (0, Ev::On(69, 100)),
        (1_234, Ev::On(57, 80)),
        (5_000, Ev::Midi([0xE0, 0, 96])),
        (9_000, Ev::Off(69)),
        (12_345, Ev::On(36, 127)),
        (20_000, Ev::Off(57)),
    ];
    let params = [("chorus", 40.0), ("reverb", 30.0), ("cutoff", 3_000.0), ("resonance", 30.0), ("attack", 20.0)];
    let one = render_in(&mut mid(&params), &events, secs(0.8), &[secs(0.8)]);
    assert!(rms(&one[0]) > 0.01);
    for blocks in [&[1usize, 7, 64, 333][..], &[64], &[1_000, 17], &[4_096]] {
        let x = render_in(&mut mid(&params), &events, secs(0.8), blocks);
        assert_eq!(x, one, "blocks {blocks:?}");
    }
    assert_eq!(render_in(&mut mid(&params), &events, secs(0.8), &[512]), one, "deterministic");
}

#[test]
fn the_pitch_is_right_at_any_sample_rate_and_tune_and_bend_move_it() {
    for sr in [22_050.0, 44_100.0, 48_000.0, 96_000.0] {
        let mut m = mid_at(sr, &[]);
        let frames = (0.5 * sr) as usize;
        let mut io = vec![vec![0.0f32; frames]; 2];
        m.note_on(0, 69, 100);
        m.process(&mut io, frames);
        let at = (0.2 * sr) as usize;
        let hz = crate::pitch_detect::yin(&io[0][at..at + 4_096], sr, 50.0, 2_000.0, 0.15).unwrap_or(0.0);
        let cents = 1200.0 * (hz / 440.0).log2();
        assert!(cents.abs() < 3.0, "{sr}: {hz:.2} hz");
    }
    let measure = |params: &[(&str, f32)], events: &[(usize, Ev)]| {
        let x = render(&mut mid(params), events, secs(0.5));
        crate::pitch_detect::yin(&x[0][secs(0.25)..secs(0.25) + 4_096], SR, 50.0, 4_000.0, 0.15).unwrap_or(0.0)
    };
    let on = [(0, Ev::On(69, 100))];
    assert!((measure(&[("octave", 3.0)], &on) / 880.0 - 1.0).abs() < 0.005);
    assert!((measure(&[("fine", 50.0)], &on) / (440.0 * 2f32.powf(0.5 / 12.0)) - 1.0).abs() < 0.005);
    // Full bend up: two semitones.
    let bent = measure(&[], &[(0, Ev::On(69, 100)), (0, Ev::Midi([0xE0, 0x7F, 0x7F]))]);
    assert!((bent / (440.0 * 2f32.powf(2.0 / 12.0)) - 1.0).abs() < 0.005, "{bent}");
}

#[test]
fn a_kit_plays_its_drums_on_their_keys_and_a_closed_hat_cuts_the_open_one() {
    let kit = PROGRAMS as f32;
    let x = render(&mut mid(&[("sound", kit)]), &[(0, Ev::On(36, 120)), (secs(0.3), Ev::On(50, 120))], secs(0.6));
    assert!(rms(&x[0][..secs(0.1)]) > 0.01, "the kick");
    assert!(peak(&x[0][secs(0.3)..]) < 1e-4, "no drum on 50: silence");
    // Every kit falls back to the bank's first where the bank has no such kit.
    for k in PROGRAMS..SOUND_COUNT {
        assert!(tiny().has(k));
    }
    let mut m = mid(&[("sound", kit)]);
    let _ = render(&mut m, &[(0, Ev::On(46, 120))], 512);
    assert_eq!(m.voices_counted(), 1);
    let _ = render(&mut m, &[(0, Ev::On(42, 120))], secs(0.05));
    assert_eq!(m.voices_on(), 1, "the open hat is cut by the closed one");
}

#[test]
fn nothing_goes_wrong_across_wild_settings() {
    let mut m = mid(&[]);
    let mut events = Vec::new();
    let mut seed = 7u32;
    let mut rnd = |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % n
    };
    let ids = ["cutoff", "resonance", "chorus", "reverb", "attack", "decay", "sustain", "release", "octave", "fine", "velocity", "level", "sound"];
    for i in 0..400 {
        let at = i * 240;
        let key = 20 + rnd(90) as u8;
        events.push((at, Ev::On(key, 1 + rnd(127) as u8)));
        events.push((at + 200 + rnd(4_000) as usize, Ev::Off(key)));
        let id = ids[rnd(ids.len() as u32) as usize];
        let p = MID_INFO.param(id).unwrap();
        events.push((at, Ev::Param(id, p.min + (p.max - p.min) * rnd(1_000) as f32 / 999.0)));
        events.push((at + 50, Ev::Midi([0xE0, rnd(128) as u8, rnd(128) as u8])));
        events.push((at + 60, Ev::Midi([0xB0, 1, rnd(128) as u8])));
    }
    events.sort_by_key(|e| e.0);
    let x = render_in(&mut m, &events, 400 * 240 + secs(1.0), &[1, 100, 4_096]);
    assert!(x[0].iter().chain(&x[1]).all(|v| v.is_finite() && v.abs() < 16.0));
    // All notes off ends everything.
    let _ = render(&mut m, &[(0, Ev::Midi([0xB0, 123, 0]))], secs(12.0));
    assert_eq!(m.voices_on(), 0);
}

#[test]
fn without_a_bank_it_is_silent_and_a_bad_file_is_an_error_not_a_crash() {
    let mut m = Mid::with_bank(None);
    m.prepare(SR, 512, 2);
    let x = render(&mut m, &[(0, Ev::On(60, 100))], 2_048);
    assert!(x[0].iter().all(|v| *v == 0.0));
    assert!(GmBank::read(b"not a soundfont").is_err());
    let good = super::tiny::bytes();
    for cut in [12, 100, good.len() / 2, good.len() - 30] {
        assert!(GmBank::read(&good[..cut]).is_err(), "cut at {cut}");
    }
    // Scrambled bytes inside a valid frame: refused or read, never a panic.
    let mut bad = good.clone();
    for (i, b) in bad.iter_mut().enumerate().skip(200) {
        if i % 7 == 0 {
            *b = b.wrapping_mul(31).wrapping_add(i as u8);
        }
    }
    let _ = GmBank::read(&bad);
}

#[test]
fn two_instances_share_one_bank() {
    let (a, b) = (Mid::with_bank(Some(tiny())), Mid::with_bank(Some(tiny())));
    assert!(a.bank_address().is_some() && a.bank_address() == b.bank_address());
    let bank = tiny();
    assert!(bank.bytes() > 2 * 12_000, "{}", bank.bytes());
    assert_eq!(bank.sounds(), (2 + super::names::KITS, super::names::KITS));
}

#[test]
fn velocity_sets_the_level_as_much_as_its_sensitivity_lets_it() {
    let level = |params: &[(&str, f32)], vel: u8| rms(&render(&mut mid(params), &[(0, Ev::On(69, vel))], secs(0.3))[0][secs(0.1)..]);
    assert!(level(&[], 40) < 0.2 * level(&[], 127));
    let flat = level(&[("velocity", 0.0)], 40) / level(&[("velocity", 0.0)], 127);
    assert!((flat - 1.0).abs() < 1e-3, "{flat}");
    assert!((velocity_gain(127, 1.0) - 1.0).abs() < 1e-6);
}

/// The bank bundled with tangents, when this checkout has it.
fn bundled_bytes() -> Option<Vec<u8>> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/tangents/assets/samples/gm/GeneralUser-GS.sf2")).ok()
}

#[test]
fn on_the_real_bank_the_pitch_is_what_rustysynths_own_synthesizer_plays() {
    use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
    let Some(bytes) = bundled_bytes() else {
        eprintln!("skipped: the general midi bank is not in this checkout");
        return;
    };
    let font = Arc::new(SoundFont::new(&mut &bytes[..]).unwrap());
    let bank = Arc::new(GmBank::read(&bytes).unwrap());
    let n = 48_000;
    let pitch = |l: &[f32], r: &[f32]| {
        let hz: Vec<f32> = [12_000, 18_000, 24_000, 30_000, 36_000]
            .iter()
            .map(|at| {
                let mono: Vec<f32> = l[*at..at + 8_192].iter().zip(&r[*at..]).map(|(a, b)| a + b).collect();
                crate::pitch_detect::yin(&mono, SR, 100.0, 2_000.0, 0.15).unwrap_or(0.0)
            })
            .collect();
        hz.iter().sum::<f32>() / hz.len() as f32
    };
    // A grand, an organ, strings, a trumpet, a flute (sharp in the bank itself), a lead.
    for program in [0u8, 19, 48, 56, 73, 80] {
        let mut s = Synthesizer::new(&font, &SynthesizerSettings::new(48_000)).unwrap();
        s.process_midi_message(0, 0xC0, i32::from(program), 0);
        s.note_on(0, 69, 100);
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        let mut m = Mid::with_bank(Some(bank.clone()));
        m.set_param("sound", f32::from(program));
        m.prepare(SR, 512, 2);
        let x = render(&mut m, &[(0, Ev::On(69, 100))], n);
        let (theirs, ours) = (pitch(&l, &r), pitch(&x[0], &x[1]));
        let cents = 1200.0 * (ours / theirs).log2();
        assert!(cents.abs() < 2.0, "{}: {ours:.2} hz, rustysynth {theirs:.2} hz", SOUNDS[usize::from(program)]);
    }
}

#[test]
fn the_filter_played_live_darkens_and_gives_the_pad_back() {
    let cc = |v| Ev::Midi([0xB0, crate::LIVE_FILTER_CC, v]);
    let x = render(&mut mid(&[("sound", 1.0)]), &[(0, Ev::On(57, 110)), (secs(0.4), cc(40)), (secs(0.8), cc(0))], secs(1.2));
    let hi = |a, b| bands(&x[0][secs(a)..secs(b)], 2_000.0).1;
    assert!(hi(0.6, 0.8) < hi(0.2, 0.4) - 20.0 && hi(1.0, 1.2) > hi(0.6, 0.8) + 20.0, "{} {} {}", hi(0.2, 0.4), hi(0.6, 0.8), hi(1.0, 1.2));
}

/// A bank may say anything: a loop that ends before it starts or has no length, a tuning or a
/// scale far out of any range. The voice still renders each block (it returns), with numbers.
#[test]
fn a_broken_banks_loops_and_tunings_neither_hang_nor_panic() {
    use super::bank::{Looping, Region};
    let bends: [(&str, fn(&mut Region)); 5] = [
        ("a loop that ends before it starts", |r| {
            r.looping = Looping::Always;
            (r.loop_start, r.loop_end) = (r.end, r.start);
        }),
        ("a loop of no length", |r| {
            r.looping = Looping::Always;
            r.loop_end = r.loop_start;
        }),
        ("a tuning out of range", |r| {
            r.looping = Looping::Always;
            r.tune = 1.0e9;
        }),
        ("a scale out of range", |r| {
            r.looping = Looping::Always;
            r.scale = -1.0e9;
        }),
        ("a tuning that is no number", |r| r.tune = f32::NAN),
    ];
    for (what, bend) in bends {
        let bank = GmBank::read(&super::tiny::bytes()).expect("the tiny soundfont reads").bent(bend);
        let mut m = Mid::with_bank(Some(Arc::new(bank)));
        m.prepare(SR, 512, 2);
        let out = render_in(&mut m, &[(0, Ev::On(60, 100)), (0, Ev::On(96, 100)), (0, Ev::On(12, 100))], 4096, &[512]);
        assert!(out.iter().flatten().all(|x| x.is_finite()), "{what}");
    }
}
