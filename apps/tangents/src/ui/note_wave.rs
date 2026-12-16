//! The canvas' notes as fake waveforms: each note a symmetric envelope silhouette on its pitch
//! line (a quick attack to full height, a slight decay to a sustain, a gentle release to
//! nothing) with a fine sine-like zigzag inside; a thin bent line joins a note held into the
//! next; and while playing the playhead glows as a line through the sounding notes.
//! The shapes are pure (`outline`, `height_at`, `legato`); the drawing is a few paths a note.

use crate::ui::canvas::Sounding;
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{Fill, Frame, Path, Stroke};
use iced::{Color, Point};

/// The sustain's height against the peak.
pub const SUSTAIN: f32 = 0.7;
/// The attack's length: this much of the note, at most [`ATTACK_MAX`] beats.
const ATTACK_FRAC: f32 = 0.15;
const ATTACK_MAX: f32 = 0.06;
/// The decay to the sustain takes this much of the note after the attack, the release this much
/// at the end.
const DECAY_FRAC: f32 = 0.12;
const RELEASE_FRAC: f32 = 0.22;
/// Notes narrower than this (points) get no texture.
const TEXTURE_MIN_W: f32 = 6.0;
/// The zigzag's step (points) and its most points a note.
const TEXTURE_STEP: f32 = 3.5;
const TEXTURE_MAX: usize = 240;

/// The envelope's breakpoints for a note `beats` long, as (position 0..1, height 0..1): zero at
/// both ends, the peak after the attack, the sustain, the release back to zero.
pub fn breakpoints(beats: f32) -> [(f32, f32); 5] {
    let len = beats.max(1e-3);
    let a = (ATTACK_FRAC).min(ATTACK_MAX / len);
    let d = a + DECAY_FRAC;
    let r = 1.0 - RELEASE_FRAC;
    [(0.0, 0.0), (a, 1.0), (d.min(r), SUSTAIN), (r, SUSTAIN), (1.0, 0.0)]
}

/// The envelope's height (0..1) at position `u` (0..1) of a note `beats` long.
pub fn height_at(beats: f32, u: f32) -> f32 {
    let b = breakpoints(beats);
    let u = u.clamp(0.0, 1.0);
    for w in b.windows(2) {
        let ((x0, h0), (x1, h1)) = (w[0], w[1]);
        if u <= x1 {
            return if x1 > x0 { h0 + (h1 - h0) * (u - x0) / (x1 - x0) } else { h1 };
        }
    }
    0.0
}

/// The silhouette's upper edge for a note `width` points wide and `beats` long, with the peak
/// `half` points above the line: (x, height above the line) from the start to the end. The
/// lower edge is its mirror.
pub fn outline(width: f32, beats: f32, half: f32) -> [(f32, f32); 5] {
    breakpoints(beats).map(|(u, h)| (u * width, h * half))
}

/// Pairs of notes (indices into `notes`) to join: the same instrument, one ending where the
/// next begins (within a tick), at another pitch. A note joins to one next note, the nearest in
/// pitch, and a note is joined from once. Not across a rest, not across instruments.
pub fn legato(notes: &[Sounding]) -> Vec<(usize, usize)> {
    let q = soundcraft_time::TICKS_PER_QUARTER as f64;
    let tick = |b: f64| (b * q).round() as i64;
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by_key(|&i| (notes[i].inst, tick(notes[i].from)));
    let mut taken = vec![false; notes.len()];
    let mut out = Vec::new();
    for &a in &order {
        let (inst, end) = (notes[a].inst, tick(notes[a].to));
        let first = order.partition_point(|&i| (notes[i].inst, tick(notes[i].from)) < (inst, end - 1));
        let next = order[first..]
            .iter()
            .take_while(|&&i| notes[i].inst == inst && tick(notes[i].from) <= end + 1)
            .filter(|&&i| i != a && !taken[i] && notes[i].pitch != notes[a].pitch)
            .min_by(|&&x, &&y| (notes[x].degree - notes[a].degree).abs().total_cmp(&(notes[y].degree - notes[a].degree).abs()));
        if let Some(&b) = next {
            taken[b] = true;
            out.push((a, b));
        }
    }
    out
}

/// A note's drawn geometry: where it sits and how tall it stands.
#[derive(Clone, Copy)]
pub struct Wave {
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub half: f32,
    pub beats: f32,
}

fn silhouette(w: &Wave) -> Path {
    let o = outline((w.x1 - w.x0).max(2.0), w.beats, w.half);
    Path::new(|b| {
        b.move_to(Point::new(w.x0 + o[0].0, w.y));
        for (x, h) in &o[1..] {
            b.line_to(Point::new(w.x0 + x, w.y - h));
        }
        for (x, h) in o[..4].iter().rev() {
            b.line_to(Point::new(w.x0 + x, w.y + h));
        }
        b.close();
    })
}

/// The zigzag texture inside the envelope, over the part of it between `lo` and `hi` (x).
fn texture(w: &Wave, lo: f32, hi: f32) -> Option<Path> {
    let width = w.x1 - w.x0;
    if width < TEXTURE_MIN_W {
        return None;
    }
    let (from, to) = (lo.max(w.x0 + 1.0), hi.min(w.x1 - 1.0));
    if to - from < TEXTURE_STEP {
        return None;
    }
    let n = (((to - from) / TEXTURE_STEP) as usize).min(TEXTURE_MAX);
    let step = (to - from) / n as f32;
    Some(Path::new(|b| {
        for k in 0..=n {
            let x = from + k as f32 * step;
            let amp = height_at(w.beats, (x - w.x0) / width) * w.half * 0.85;
            let p = Point::new(x, w.y + if k % 2 == 0 { -amp } else { amp });
            if k == 0 {
                b.move_to(p);
            } else {
                b.line_to(p);
            }
        }
    }))
}

/// A note at rest: the faint envelope in `fill`, its edge and texture in `edge`.
pub fn rest(f: &mut Frame, w: &Wave, fill: Color, edge: Color, clip: (f32, f32)) {
    f.fill(&silhouette(w), Fill { style: fill.into(), ..Fill::default() });
    f.stroke(&silhouette(w), Stroke::default().with_width(1.0).with_color(edge));
    if let Some(t) = texture(w, clip.0, clip.1) {
        f.stroke(&t, Stroke::default().with_width(0.8).with_color(fade(edge, 0.7)));
    }
}

/// The envelope's half-height (points) at `x` on a note drawn as `w`; zero outside it.
pub fn half_at(w: &Wave, x: f32) -> f32 {
    let width = (w.x1 - w.x0).max(2.0);
    if x < w.x0 || x > w.x0 + width {
        return 0.0;
    }
    height_at(w.beats, (x - w.x0) / width) * w.half
}

/// A sounding note, lit (`level` 0..1): a fuller body and edge in the note's own `color` (no
/// white mixed in), and the playhead as a glowing vertical line at `head_x` clipped to the
/// envelope (no halo round the note): layered strokes in the colour round a bright core, as the glow where the playhead
/// crosses a shape's path.
pub fn lit(f: &mut Frame, w: &Wave, color: Color, level: f32, head_x: f32) {
    let l = level.min(1.0);
    let body = silhouette(w);
    f.fill(&body, fade(color, 0.6 * l));
    f.stroke(&body, Stroke::default().with_width(1.3).with_color(fade(color, l)));
    if let Some(t) = texture(w, w.x0, w.x1) {
        f.stroke(&t, Stroke::default().with_width(0.8).with_color(fade(theme::glow_core(color), 0.55 * l)));
    }
    let h = half_at(w, head_x);
    if h > 0.5 {
        let line = Path::line(Point::new(head_x, w.y - h), Point::new(head_x, w.y + h));
        for (width, a) in [(9.0, 0.08), (5.0, 0.22), (2.4, 0.95)] {
            let ink = if width < 3.0 { theme::glow_core(color) } else { color };
            let stroke = Stroke { line_cap: iced::widget::canvas::LineCap::Butt, ..Stroke::default().with_width(width).with_color(fade(ink, a * l)) };
            f.stroke(&line, stroke);
        }
    }
}

/// A held-into-next join: a thin line from the end of a note's centre line to the start of the
/// next's, bowed a little sideways (a tenth of the distance and more).
pub fn join(f: &mut Frame, from: Point, to: Point, color: Color) {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let dist = (dx * dx + dy * dy).sqrt();
    if dist < 1.0 {
        return;
    }
    let bow = 0.13 * dist;
    // The normal, to the right of the way the line goes (down the screen bows right).
    let (nx, ny) = (-dy / dist, dx / dist);
    let ctrl = Point::new((from.x + to.x) / 2.0 + nx * bow, (from.y + to.y) / 2.0 + ny * bow);
    let path = Path::new(|b| {
        b.move_to(from);
        b.quadratic_curve_to(ctrl, to);
    });
    f.stroke(&path, Stroke::default().with_width(1.2).with_color(color));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(inst: usize, from: f64, to: f64, pitch: u8) -> Sounding {
        Sounding { inst, from, to, degree: f64::from(pitch), pitch, level: 0.0 }
    }

    #[test]
    fn the_envelope_starts_and_ends_at_nothing_peaks_in_bounds_and_attacks_monotonically() {
        for beats in [0.1_f32, 0.25, 1.0, 4.0] {
            let o = outline(80.0, beats, 10.0);
            assert_eq!(o[0], (0.0, 0.0), "starts at zero");
            assert_eq!(o[4], (80.0, 0.0), "ends at zero");
            assert!(o.iter().all(|&(x, h)| (0.0..=80.0).contains(&x) && (0.0..=10.0).contains(&h)));
            assert!((o[1].1 - 10.0).abs() < 1e-5, "full height after the attack");
            assert!(o.windows(2).all(|w| w[0].0 <= w[1].0), "left to right");
            let rise: Vec<f32> = (0..=20).map(|k| height_at(beats, k as f32 / 20.0 * (o[1].0 / 80.0))).collect();
            assert!(rise.windows(2).all(|w| w[0] <= w[1] + 1e-6), "monotone attack: {rise:?}");
            assert!((height_at(beats, 0.5) - SUSTAIN).abs() < 1e-5, "sustains at {SUSTAIN}");
            assert_eq!(height_at(beats, 1.0), 0.0);
        }
        assert!(breakpoints(8.0)[1].0 * 8.0 <= ATTACK_MAX + 1e-5, "a long note's attack stays quick");
    }

    #[test]
    fn the_playhead_line_is_as_tall_as_the_envelope_at_its_x_and_nothing_outside() {
        let w = Wave { x0: 100.0, x1: 180.0, y: 50.0, half: 10.0, beats: 1.0 };
        assert!((half_at(&w, 140.0) - SUSTAIN * 10.0).abs() < 1e-4, "sustain at the middle");
        assert!((half_at(&w, 100.0 + breakpoints(1.0)[1].0 * 80.0) - 10.0).abs() < 1e-3, "peak after the attack");
        assert_eq!(half_at(&w, 99.0), 0.0);
        assert_eq!(half_at(&w, 181.0), 0.0);
        assert!(half_at(&w, 179.5) < 1.0, "the release tapers");
    }

    #[test]
    fn a_note_held_into_the_next_at_another_pitch_is_joined() {
        let notes = [note(0, 0.0, 1.0, 60), note(0, 1.0, 2.0, 64), note(0, 2.0, 3.0, 64), note(0, 3.5, 4.0, 67)];
        // 60 -> 64 joins; 64 -> 64 is the same pitch (no join); 64 -> 67 is across a rest.
        assert_eq!(legato(&notes), vec![(0, 1)]);
    }

    #[test]
    fn nothing_joins_across_instruments_or_a_gap_and_a_chord_joins_the_nearest() {
        let across = [note(0, 0.0, 1.0, 60), note(1, 1.0, 2.0, 64)];
        assert!(legato(&across).is_empty(), "other shape: none");
        let gap = [note(0, 0.0, 1.0, 60), note(0, 1.5, 2.0, 64)];
        assert!(legato(&gap).is_empty(), "a rest: none");
        let chord = [note(0, 0.0, 1.0, 60), note(0, 1.0, 2.0, 72), note(0, 1.0, 2.0, 62)];
        assert_eq!(legato(&chord), vec![(0, 2)], "the nearest of the chord, once");
    }
}
