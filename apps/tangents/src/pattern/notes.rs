//! From a pattern's events to a track's notes. One cycle is one bar of the project's metre.
//!
//! A pattern that takes longer to repeat than the arrangement is played on: each pass of the
//! arrangement plays the next cycles (as many passes as it takes to come round, at most
//! [`MAX_PASSES`]; one with random choices or drops never comes round and gets
//! [`RANDOM_PASSES`]). All passes are made at once: pass `k`'s notes are placed `k`
//! arrangement lengths on (see `soundcraft_mix::FreeRun::set_passes`), so playback picks the
//! pass it is on without the app's help.
//!
//! Values: a degree goes through the track's scale ([`ScaleMap::pitch`], halves round up as on
//! the canvas); a named note is its pitch exactly ([`Gen::verbatim`]: the chord field leaves it
//! alone too); `x` is the degree of each of the track's drawn shapes at the event's onset (a
//! note per shape there, none where no shape is), plus its offset, through the scale; a drum
//! row is the row's note in the track's drum map.

use super::Compiled;
use super::engine::{Hap, Tone};
use super::time::Rat;
use crate::model::drums::DrumMap;
use crate::model::render::{ScaleMap, line_of};
use crate::model::shapes::Shape;
use soundcraft_time::TICKS_PER_QUARTER;

/// The most passes a pattern is spread over (a longer one starts again after them).
pub const MAX_PASSES: u32 = 64;
/// The passes of a pattern that never repeats (random choices, drops).
pub const RANDOM_PASSES: u32 = 16;
/// The most cycles made in all (a long arrangement gets fewer passes).
pub const MAX_CYCLES: i64 = 1024;
/// The most notes a track's pattern makes.
pub const MAX_NOTES: usize = 8192;

/// A generated note: start and length in ticks (pass `k`'s notes `k` passes on), pitch,
/// velocity, whether it plays as written (a named note), and (a drum hit's) sound variation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Gen {
    pub start: i64,
    pub length: i64,
    pub pitch: u8,
    pub velocity: u8,
    pub verbatim: bool,
    pub var: u8,
}

/// What a pattern plays on.
pub enum Kind<'a> {
    /// An instrument: its scale and its drawn shapes (for `x`).
    Inst {
        scale: &'a ScaleMap,
        shapes: &'a [Shape],
    },
    Drums {
        map: &'a DrumMap,
    },
}

/// The track and the arrangement: ticks a bar (a cycle), bars a pass, the track's kind, and
/// the velocity a note of gain 1 gets.
pub struct Target<'a> {
    pub bar: i64,
    pub bars: i64,
    pub kind: Kind<'a>,
    pub velocity: u8,
}

/// How many passes of `bars` bars a pattern repeating every `period` cycles is spread over.
pub fn passes(period: Option<Rat>, bars: i64) -> u32 {
    let bars = bars.max(1);
    let cap = (MAX_CYCLES / bars).clamp(1, i64::from(MAX_PASSES)) as u32;
    let Some(p) = period else { return RANDOM_PASSES.min(cap) };
    // The fewest whole cycles it repeats in: p is n/d in lowest terms, so n.
    let cycles = i64::try_from(p.numer()).unwrap_or(i64::MAX).max(1);
    let g = gcd(cycles, bars);
    let n = (cycles / g).min(i64::from(cap));
    u32::try_from(n).unwrap_or(cap).clamp(1, cap)
}

fn gcd(a: i64, b: i64) -> i64 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

/// The degree of `shape` at `beats` (the point reached latest along its path there), if it is
/// there: from its first point up to, not including, its last.
pub fn shape_degree_at(shape: &Shape, beats: f64) -> Option<f64> {
    const EPS: f64 = 1e-9;
    let pts = shape.flatten();
    if let [p] = pts.as_slice() {
        return ((p.t - beats).abs() < EPS).then_some(p.d);
    }
    pts.windows(2).rev().find_map(|w| {
        let (a, b) = (w[0], w[1]);
        let (lo, hi) = (a.t.min(b.t), a.t.max(b.t));
        if hi - lo < EPS {
            return ((a.t - beats).abs() < EPS).then_some(b.d);
        }
        (lo <= beats + EPS && beats < hi - EPS).then(|| a.d + (b.d - a.d) * (beats - a.t) / (b.t - a.t))
    })
}

/// The notes `c` plays on `t`, and the passes they span.
pub fn generate(c: &Compiled, t: &Target) -> (Vec<Gen>, u32) {
    let n = passes(c.pattern.period(), t.bars);
    let bar = t.bar.max(1);
    let pass = t.bars.max(1) * bar;
    let cycles = i64::from(n) * t.bars.max(1);
    let mut out = Vec::new();
    for h in c.pattern.onsets(Rat::ZERO, Rat::int(cycles)) {
        if out.len() >= MAX_NOTES {
            break;
        }
        let start = (h.whole.0.to_f64() * bar as f64).round() as i64;
        if start < 0 || start >= cycles * bar || h.val.gain <= 0.0 {
            continue;
        }
        let end_of_pass = (start / pass + 1) * pass;
        let length = (((h.whole.1 - h.whole.0).to_f64() * h.val.legato * bar as f64).round() as i64).clamp(1, end_of_pass - start);
        let velocity = (f64::from(t.velocity) * h.val.gain).round().clamp(1.0, 127.0) as u8;
        let beats = (start % pass) as f64 / TICKS_PER_QUARTER as f64;
        hap_pitches(&t.kind, &h, beats, |pitch, verbatim, var| out.push(Gen { start, length, pitch, velocity, verbatim, var }));
    }
    out.sort();
    out.dedup_by(|a, b| a.start == b.start && a.pitch == b.pitch);
    (out, n)
}

/// The pitches event `h` plays on `kind` (`beats`: where it starts in the pass, for `x`):
/// each with whether it plays as written and its drum variation.
fn hap_pitches(kind: &Kind, h: &Hap, beats: f64, mut push: impl FnMut(u8, bool, u8)) {
    match (kind, h.val.tone) {
        (Kind::Inst { scale, .. }, Tone::Degree(d)) => {
            if let Some(p) = scale.pitch(line_of(d)) {
                push(p, false, 0);
            }
        }
        (Kind::Inst { .. }, Tone::Pitch(m)) => {
            let m = m.round();
            if (0.0..=127.0).contains(&m) {
                push(m as u8, true, 0);
            }
        }
        (Kind::Inst { scale, shapes }, Tone::Curve(off)) => {
            for s in shapes.iter() {
                if let Some(p) = shape_degree_at(s, beats).and_then(|d| scale.pitch(line_of(d + off))) {
                    push(p, false, 0);
                }
            }
        }
        (Kind::Drums { map }, Tone::Row(r)) if (0.0..crate::model::drums::ROWS.len() as f64).contains(&r) && r.fract() == 0.0 => {
            push(map.note(r as usize), false, h.val.var);
        }
        _ => {}
    }
}

/// A note of one cycle (see [`cycle_notes`]): its onset in the cycle and its length, both in
/// cycles; its pitch and velocity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CycleNote {
    pub on: f64,
    pub length: f64,
    pub pitch: u8,
    pub velocity: u8,
}

/// The notes `c` plays in cycle `k` on `kind` (a note of gain 1 at `velocity`), in time order:
/// for a pattern played live, cycle by cycle (the piano room's code). The same events and
/// pitches as [`generate`]; `x` follows the shapes at the onset's place in the cycle.
pub fn cycle_notes(c: &Compiled, k: i64, kind: &Kind, velocity: u8) -> Vec<CycleNote> {
    let mut out = Vec::new();
    let from = Rat::int(k);
    for h in c.pattern.onsets(from, Rat::int(k + 1)) {
        if out.len() >= MAX_NOTES || h.val.gain <= 0.0 {
            continue;
        }
        let on = (h.whole.0 - from).to_f64();
        let length = ((h.whole.1 - h.whole.0).to_f64() * h.val.legato).max(1e-6);
        let vel = (f64::from(velocity) * h.val.gain).round().clamp(1.0, 127.0) as u8;
        hap_pitches(kind, &h, on * 4.0, |pitch, _, _| out.push(CycleNote { on, length, pitch, velocity: vel }));
    }
    out.sort_by(|a, b| a.on.total_cmp(&b.on).then(a.pitch.cmp(&b.pitch)));
    out.dedup_by(|a, b| a.on == b.on && a.pitch == b.pitch);
    out
}

#[cfg(test)]
mod tests {
    use super::{Gen, Kind, Target, generate, passes, shape_degree_at};
    use crate::model::drums::DRUM_SYNTH_MAP;
    use crate::model::render::ScaleMap;
    use crate::model::shapes::{Anchor, Pt, Shape};
    use crate::pattern::compile;
    use crate::pattern::time::Rat;

    const BAR: i64 = 3840;

    fn inst<'a>(scale: &'a ScaleMap, shapes: &'a [Shape], bars: i64) -> Target<'a> {
        Target { bar: BAR, bars, kind: Kind::Inst { scale, shapes }, velocity: 100 }
    }

    fn gen_of(text: &str, t: &Target) -> (Vec<Gen>, u32) {
        let drums = matches!(t.kind, Kind::Drums { .. });
        generate(&compile(text, drums).unwrap().unwrap(), t)
    }

    fn pitches(g: &[Gen]) -> Vec<u8> {
        g.iter().map(|n| n.pitch).collect()
    }

    fn line(a: (f64, f64), b: (f64, f64)) -> Shape {
        Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: vec![Anchor::corner(Pt::new(a.0, a.1)), Anchor::corner(Pt::new(b.0, b.1))],
            ..Default::default()
        }
    }

    #[test]
    fn degrees_resolve_through_the_scale_and_wrap_octaves() {
        let c_major = ScaleMap::new(0, "major");
        let (g, n) = gen_of("0 1 2 7 -1", &inst(&c_major, &[], 1));
        assert_eq!((pitches(&g), n), (vec![48, 50, 52, 60, 47], 1));
        let a_minor = ScaleMap::new(9, "minor");
        assert_eq!(pitches(&gen_of("0 2 4", &inst(&a_minor, &[], 1)).0), vec![57, 60, 64]);
        let pent = ScaleMap::new(2, "major pentatonic");
        assert_eq!(pitches(&gen_of("0 5", &inst(&pent, &[], 1)).0), vec![50, 62], "five degrees an octave");
        // Times and lengths: four quarter-bar notes.
        let g = gen_of("0 1 2 3", &inst(&c_major, &[], 1)).0;
        assert_eq!(
            g.iter().map(|n| (n.start, n.length, n.velocity, n.verbatim)).collect::<Vec<_>>(),
            vec![(0, 960, 100, false), (960, 960, 100, false), (1920, 960, 100, false), (2880, 960, 100, false)]
        );
        let g = gen_of("n(\"0 1\").gain(0.5).legato(0.5)", &inst(&c_major, &[], 1)).0;
        assert_eq!((g[0].length, g[0].velocity), (960, 50));
    }

    #[test]
    fn named_notes_play_as_written() {
        let scale = ScaleMap::new(0, "major");
        let g = gen_of("c3 eb4 f#2", &inst(&scale, &[], 1)).0;
        assert_eq!(
            g.iter().map(|n| (n.pitch, n.verbatim)).collect::<Vec<_>>(),
            vec![(48, true), (63, true), (42, true)],
            "eb is no C major note: kept"
        );
        assert_eq!(pitches(&gen_of("\"c4\".add(7)", &inst(&scale, &[], 1)).0), vec![67], "semitones on a named note");
    }

    #[test]
    fn x_samples_the_drawn_shapes_and_rests_where_there_is_none() {
        let scale = ScaleMap::new(0, "major");
        // A ramp from degree 0 to 8 over the first 2 beats (half the bar), then nothing.
        let ramp = [line((0.0, 0.0), (2.0, 8.0))];
        let g = gen_of("x!8", &inst(&scale, &ramp, 1)).0;
        // Eighths: at beats 0, .5, 1, 1.5 the ramp is at 0, 2, 4, 6; after it, rests.
        assert_eq!(pitches(&g), vec![48, 52, 55, 59]);
        assert_eq!(g.iter().map(|n| n.start).collect::<Vec<_>>(), vec![0, 480, 960, 1440]);
        // x.add(7): an octave of C major up, in degrees.
        assert_eq!(pitches(&gen_of("x.add(7)", &inst(&scale, &ramp, 1)).0), vec![60]);
        let long = [line((0.0, 0.0), (8.0, 0.0))];
        assert_eq!(pitches(&gen_of("\"x\".add(\"<0 2>\")", &inst(&scale, &long, 2)).0), vec![48, 52], "degrees added to x");
        assert_eq!(pitches(&gen_of("x", &inst(&scale, &ramp, 2)).0), vec![48], "the second bar has no shape: a rest");
        // Two shapes: a note for each where both are.
        let two = [line((0.0, 0.0), (4.0, 0.0)), line((0.0, 4.0), (4.0, 4.0))];
        assert_eq!(pitches(&gen_of("x", &inst(&scale, &two, 1)).0), vec![48, 55]);
        // x(3,8) on a held line.
        let held = [line((0.0, 2.0), (4.0, 2.0))];
        let g = gen_of("x(3,8)", &inst(&scale, &held, 1)).0;
        assert_eq!(g.iter().map(|n| (n.start, n.pitch)).collect::<Vec<_>>(), vec![(0, 52), (1440, 52), (2880, 52)]);
        assert!(gen_of("x!4", &inst(&scale, &[], 1)).0.is_empty(), "no shape: silence");
        assert_eq!(shape_degree_at(&ramp[0], 1.0), Some(4.0));
        assert_eq!(shape_degree_at(&ramp[0], 2.0), None, "its end is not in it");
    }

    #[test]
    fn drums_play_their_rows_notes() {
        let t = Target { bar: BAR, bars: 1, kind: Kind::Drums { map: &DRUM_SYNTH_MAP }, velocity: 100 };
        let g = gen_of("bd*2 [~ sn]", &t).0;
        let (bd, sd) = (DRUM_SYNTH_MAP.note(0), DRUM_SYNTH_MAP.note(1));
        assert_eq!(g.iter().map(|n| (n.start, n.pitch)).collect::<Vec<_>>(), vec![(0, bd), (960, bd), (2880, sd)]);
    }

    #[test]
    fn long_patterns_spread_over_passes() {
        assert_eq!(passes(Some(Rat::ONE), 2), 1);
        assert_eq!(passes(Some(Rat::int(4)), 2), 2);
        assert_eq!(passes(Some(Rat::int(3)), 2), 3, "lcm 6 bars: three passes");
        assert_eq!(passes(Some(Rat::new(3, 2)), 1), 3);
        assert_eq!(passes(None, 4), 16);
        assert_eq!(passes(None, 200), 5, "capped by the cycles in all");
        assert_eq!(passes(Some(Rat::int(4096)), 1), 64);
        // <0 1 2 3> over a 2-bar arrangement: pass 0 plays 0 1, pass 1 plays 2 3.
        let scale = ScaleMap::new(0, "major");
        let (g, n) = gen_of("<0 1 2 3>", &inst(&scale, &[], 2));
        assert_eq!(n, 2);
        assert_eq!(g.iter().map(|x| (x.start, x.pitch)).collect::<Vec<_>>(), vec![(0, 48), (BAR, 50), (2 * BAR, 52), (3 * BAR, 53)]);
        // A note crossing a pass's end is cut there.
        let g = gen_of("0/2", &inst(&scale, &[], 1)).0;
        assert_eq!(g.iter().map(|x| (x.start, x.length)).collect::<Vec<_>>(), vec![(0, BAR)]);
    }
}
