//! The bar finder against known scores: each rendered to notes with its beats and bar lines
//! known, the beats scored by F-measure (±70 ms), the metre and the bars' phase checked. The
//! clear cases have floors; the hard ones are printed (run with `--nocapture` to see the table).

use super::*;

/// A tiny seeded generator (an LCG), uniform in -1 … 1.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
    }
}

/// A score: its notes, its beats, the beats that begin bars, beats to a bar.
pub(crate) struct Score {
    pub notes: Vec<Note>,
    pub beats: Vec<f64>,
    pub bars: Vec<f64>,
    pub bpb: u8,
}

/// A note in a bar: where (beats into it), pitch, how long (beats), velocity.
type Hit = (f64, u8, f64, u8);

/// `bars` bars of `bpb` beats, the tempo at beat k `bpm(k)`, each bar's notes from `bar(i)`;
/// onsets moved by up to `jitter` seconds (seeded).
pub(crate) fn render(bars: usize, bpb: u8, bpm: impl Fn(usize) -> f64, bar: impl Fn(usize) -> Vec<Hit>, jitter: f64, seed: u64) -> Score {
    let n = bars * usize::from(bpb) + 1;
    let mut beats = vec![1.0];
    for k in 0..n {
        let last = beats[k];
        beats.push(last + 60.0 / bpm(k));
    }
    let time = |b: f64| {
        let i = (b.floor() as usize).min(beats.len() - 2);
        beats[i] + (b - i as f64) * (beats[i + 1] - beats[i])
    };
    let mut rng = Lcg(seed);
    let mut notes = Vec::new();
    for i in 0..bars {
        let b0 = (i * usize::from(bpb)) as f64;
        for (at, p, len, v) in bar(i) {
            let a = time(b0 + at) + jitter * rng.next();
            let e = time(b0 + at + len) + jitter * rng.next();
            let v = (f64::from(v) + if jitter > 0.0 { 12.0 * rng.next() } else { 0.0 }).clamp(1.0, 127.0) as u8;
            notes.push((p, a, e.max(a + 0.03), v));
        }
    }
    let last = notes.iter().map(|n| n.1).fold(0.0, f64::max);
    let beats: Vec<f64> = beats.into_iter().filter(|b| *b <= last + 0.07).collect();
    let bars = beats.iter().step_by(usize::from(bpb)).copied().collect();
    Score { notes, beats, bars, bpb }
}

/// Four chords (c, am, f, g): their bass and their upper notes.
const CHORDS: [(u8, [u8; 3]); 4] = [(36, [60, 64, 67]), (33, [60, 64, 69]), (29, [60, 65, 69]), (31, [59, 62, 67])];

/// Left-hand bass on 1 (and its fifth, softer, on 3), the right hand's chord on 2 and 4 and a
/// melody in eighths.
pub(crate) fn four_four(i: usize) -> Vec<Hit> {
    let (bass, up) = CHORDS[i % 4];
    let mut h = vec![(0.0, bass, 1.9, 96), (2.0, bass + 7, 1.9, 70)];
    for at in [1.0, 3.0] {
        h.extend(up.map(|p| (at, p, 0.9, 64)));
    }
    for k in 0..8 {
        h.push((f64::from(k) * 0.5, up[k as usize % 3] + 12, 0.45, if k % 2 == 0 { 72 } else { 56 }));
    }
    h
}

/// A waltz: a low bass on 1, the chord on 2 and 3.
fn waltz(i: usize) -> Vec<Hit> {
    let (bass, up) = CHORDS[i % 4];
    let mut h = vec![(0.0, bass, 0.95, 90)];
    for at in [1.0, 2.0] {
        h.extend(up.map(|p| (at, p - 12, 0.8, 70)));
    }
    h.push((0.0, up[2] + 12, 2.0, 80));
    h
}

/// Syncopated: bass on 1 and on the "and" of 2, chords on the "and"s of 1 and 3, beat 4.
fn syncopated(i: usize) -> Vec<Hit> {
    let (bass, up) = CHORDS[i % 4];
    let mut h = vec![(0.0, bass, 1.4, 100), (1.5, bass, 0.9, 85)];
    for at in [0.5, 2.5, 3.0] {
        h.extend(up.map(|p| (at, p, 0.4, 76)));
    }
    h
}

/// A melody alone: a long note on 1, then shorter ones.
fn melody(i: usize) -> Vec<Hit> {
    let tunes: [[u8; 5]; 4] = [[72, 74, 76, 74, 72], [69, 71, 72, 71, 69], [65, 67, 69, 72, 69], [67, 69, 71, 74, 71]];
    let t = tunes[i % 4];
    vec![(0.0, t[0], 1.5, 90), (1.5, t[1], 0.5, 70), (2.0, t[2], 1.0, 80), (3.0, t[3], 0.5, 66), (3.5, t[4], 0.5, 62)]
}

/// (beat F-measure ±70 ms, metre right, bar phase right (≥ 80 % of the bar lines on true ones)).
pub(crate) fn grade(s: &Score, m: &TempoMap) -> (f64, bool, bool) {
    let matched = |est: &[f64], refs: &[f64]| {
        let mut used = vec![false; refs.len()];
        let mut hits = 0;
        for e in est {
            if let Some(i) = (0..refs.len()).find(|i| !used[*i] && (refs[*i] - e).abs() <= 0.07) {
                used[i] = true;
                hits += 1;
            }
        }
        hits
    };
    let hits = matched(&m.beats, &s.beats) as f64;
    let (p, r) = (hits / m.beats.len().max(1) as f64, hits / s.beats.len().max(1) as f64);
    let f = if p + r > 0.0 { 2.0 * p * r / (p + r) } else { 0.0 };
    let bars = m.bar_times();
    let on = matched(&bars, &s.bars) as f64 / bars.len().max(1) as f64;
    (f, m.beats_per_bar == s.bpb, on >= 0.8)
}

/// The test pieces: name, score, whether it is a clear case (floors asserted).
fn pieces() -> Vec<(&'static str, Score, bool)> {
    vec![
        ("steady 4/4, bass on 1", render(16, 4, |_| 100.0, four_four, 0.0, 1), true),
        ("3/4 waltz", render(16, 3, |_| 132.0, waltz, 0.0, 2), true),
        ("ramp 80 → 110 bpm", render(16, 4, |k| 80.0 + 30.0 * k as f64 / 64.0, four_four, 0.0, 3), true),
        ("humanised ±20 ms", render(16, 4, |_| 92.0, four_four, 0.02, 4), true),
        ("syncopated", render(16, 4, |_| 96.0, syncopated, 0.0, 5), false),
        ("sparse melody only", render(16, 4, |_| 84.0, melody, 0.0, 6), false),
        ("humanised waltz ±20 ms", render(16, 3, |_| 120.0, waltz, 0.02, 7), false),
    ]
}

#[test]
fn the_hit_rates_on_known_scores() {
    println!("{:<26} {:>6} {:>8} {:>6} {:>6} {:>6} {:>6}", "piece", "beat F", "bpm", "metre", "phase", "conf", "found");
    for (name, s, clear) in pieces() {
        let m = analyse(&s.notes, &Corrections::default()).expect(name);
        let (f, metre_ok, phase_ok) = grade(&s, &m);
        let true_bpm = 60.0 * (s.beats.len() - 1) as f64 / (s.beats[s.beats.len() - 1] - s.beats[0]);
        println!(
            "{name:<26} {f:>6.2} {:>8} {:>6} {:>6} {:>6.2} {:>4}/{}",
            format!("{:.0}/{:.0}", m.bpm(None), true_bpm),
            if metre_ok { "ok" } else { "wrong" },
            if phase_ok { "ok" } else { "wrong" },
            m.confidence,
            m.beats_per_bar,
            s.bpb
        );
        if clear {
            assert!(f >= 0.9, "{name}: beat F {f:.2}");
            assert!(metre_ok, "{name}: metre {} (true {})", m.beats_per_bar, s.bpb);
            assert!(phase_ok, "{name}: bar phase");
            assert!(m.confidence >= SHOWN, "{name}: confidence {}", m.confidence);
        }
    }
}

#[test]
fn random_notes_are_not_shown() {
    let mut rng = Lcg(99);
    let mut t = 1.0;
    let mut notes = Vec::new();
    for _ in 0..60 {
        t += 0.15 + 0.6 * (rng.next() + 1.0) / 2.0;
        notes.push((60 + (rng.next() * 12.0) as u8, t, t + 0.2, 80));
    }
    let m = analyse(&notes, &Corrections::default());
    let c = m.map(|m| m.confidence);
    assert!(c.is_none_or(|c| c < SHOWN), "{c:?}");
}

#[test]
fn too_few_notes_find_nothing_and_nothing_is_drawn_past_the_last_note() {
    let s = render(16, 4, |_| 100.0, four_four, 0.0, 1);
    let few: Vec<Note> = s.notes.iter().take(MIN_EVENTS - 1).copied().collect();
    assert!(analyse(&few, &Corrections::default()).is_none());
    let m = analyse(&s.notes, &Corrections::default()).unwrap();
    let last = s.notes.iter().map(|n| n.1).fold(0.0, f64::max);
    assert!(m.beats.last().is_some_and(|b| *b <= last + 0.06), "no beat ahead of the last note");
}

#[test]
fn halving_doubling_shifting_and_the_metre_correct_the_map() {
    let s = render(16, 4, |_| 100.0, four_four, 0.0, 1);
    let base = analyse(&s.notes, &Corrections::default()).unwrap();
    let half = analyse(&s.notes, &Corrections { level: -1, ..Default::default() }).unwrap();
    let double = analyse(&s.notes, &Corrections { level: 1, ..Default::default() }).unwrap();
    assert!((half.bpm(None) / base.bpm(None) - 0.5).abs() < 0.05, "{} {}", half.bpm(None), base.bpm(None));
    assert!((double.bpm(None) / base.bpm(None) - 2.0).abs() < 0.1, "{} {}", double.bpm(None), base.bpm(None));
    let shifted = analyse(&s.notes, &Corrections { shift: 1, ..Default::default() }).unwrap();
    assert_eq!(shifted.bar_starts[0], (base.bar_starts[0] + 1) % 4);
    let three = analyse(&s.notes, &Corrections { metre: Some(3), ..Default::default() }).unwrap();
    assert_eq!(three.beats_per_bar, 3);
    assert!(three.bar_starts.windows(2).all(|w| w[1] - w[0] == 3));
}

#[test]
fn a_pinned_line_is_a_downbeat_and_the_rest_fit_around_it() {
    let s = render(16, 4, |_| 100.0, four_four, 0.0, 1);
    // Pinned one beat late (the player says bars begin on beat 2).
    let pin = s.beats[9];
    let m = analyse(&s.notes, &Corrections { pins: vec![pin], ..Default::default() }).unwrap();
    let bars = m.bar_times();
    assert!(bars.iter().any(|b| (b - pin).abs() < 0.015), "a bar line on the pin");
    assert!(
        bars.iter().filter(|b| **b > pin + 0.1).all(|b| s.beats.iter().position(|x| (x - b).abs() < 0.07).is_some_and(|i| i % 4 == 1)),
        "bars after it every 4 beats from it"
    );
    // A pin off any onset: still a beat there.
    let odd = s.beats[20] + 0.11;
    let m = analyse(&s.notes, &Corrections { pins: vec![odd], ..Default::default() }).unwrap();
    assert!(m.beats.iter().any(|b| (b - odd).abs() < 0.015));
    assert!(m.bar_times().iter().any(|b| (b - odd).abs() < 0.015));
}

#[test]
fn time_maps_to_bar_and_beat_and_back() {
    let s = render(16, 4, |k| 80.0 + 30.0 * k as f64 / 64.0, four_four, 0.0, 3);
    let m = analyse(&s.notes, &Corrections::default()).unwrap();
    for t in [0.2, 1.0, 3.33, 10.0, 20.5, 40.0] {
        let (k, b) = m.position(t).unwrap();
        assert!((0.0..f64::from(m.beats_per_bar) + 1e-9).contains(&b), "{t}: beat {b}");
        assert!((m.time_at(k, b) - t).abs() < 1e-6, "{t} → ({k}, {b}) → {}", m.time_at(k, b));
    }
    let (a, b) = m.bar_span(10.0).unwrap();
    assert!(a <= 10.0 && 10.0 < b);
}
