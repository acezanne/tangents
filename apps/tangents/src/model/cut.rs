//! The knife: a canvas shape cut into independent pieces of the same instrument.
//!
//! A cut is a place on the path (a segment and its curve parameter). The path is split there
//! exactly (de Casteljau, see [`Shape::split`]), so the pieces together are the shape as it was:
//! the same curve, the same notes (a held note across a cut is two notes, one each side; see
//! `model::render`). Each piece keeps the shape's instrument and velocity; a brush stroke's ink
//! is shared out along the length (each piece the part of the profile it had), and a smoothed or
//! simplified stroke's drawing is cut at the same place, so each piece keeps its amounts and its
//! panel's sliders still give the drawing back. A wave's generator and an envelope cannot be cut:
//! their pieces are plain shapes of the points as they are.

use crate::model::ink;
use crate::model::shapes::{Anchor, CURVE_STEPS, Pt, Shape, nearest};
use crate::model::tidy::{Tidy, tidied};

/// Cuts closer than this (in segment parameter) to an end, or to each other, are one / none.
const EPS: f64 = 1e-6;

/// The point at place `c` (segment, parameter) of `shape`'s path, as [`Shape::split`] and
/// [`crate::model::shapes::nearest`] read a place: along a straight segment evenly, on a curve
/// at its curve parameter.
pub fn point_on(shape: &Shape, c: (usize, f64)) -> Option<Pt> {
    if shape.is_straight(c.0) {
        let (a, b) = (shape.anchors.get(c.0)?, shape.anchors.get(c.0 + 1)?);
        return Some(a.at.lerp(b.at, c.1));
    }
    shape.point_at(c.0, c.1)
}

/// Where the screen segment `a`–`b` crosses `shape`'s path: (segment, curve parameter) of each
/// crossing, along the path. `to_screen` maps canvas space to the screen.
pub fn crossings(shape: &Shape, a: (f32, f32), b: (f32, f32), to_screen: impl Fn(Pt) -> (f32, f32)) -> Vec<(usize, f64)> {
    let mut out = Vec::new();
    for seg in 0..shape.anchors.len().saturating_sub(1) {
        let steps = if shape.is_straight(seg) { 1 } else { CURVE_STEPS };
        let pts: Vec<(f32, f32)> = (0..=steps).filter_map(|k| shape.point_at(seg, k as f64 / steps as f64)).map(&to_screen).collect();
        for (k, w) in pts.windows(2).enumerate() {
            if let Some(f) = meet(w[0], w[1], a, b) {
                out.push((seg, (k as f64 + f) / steps as f64));
            }
        }
    }
    out
}

/// Where segment `p`–`q` meets segment `a`–`b`: the share of the way from `p` to `q`.
fn meet(p: (f32, f32), q: (f32, f32), a: (f32, f32), b: (f32, f32)) -> Option<f64> {
    let (r, s) = ((f64::from(q.0 - p.0), f64::from(q.1 - p.1)), (f64::from(b.0 - a.0), f64::from(b.1 - a.1)));
    let den = r.0 * s.1 - r.1 * s.0;
    if den.abs() < 1e-12 {
        return None;
    }
    let (dx, dy) = (f64::from(a.0 - p.0), f64::from(a.1 - p.1));
    let t = (dx * s.1 - dy * s.0) / den;
    let u = (dx * r.1 - dy * r.0) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some(t)
}

/// `anchors` split at the global places `at` (segment + parameter, ascending, inside the path):
/// the pieces, each sharing its end anchor with the next one's start.
fn pieces(anchors: &[Anchor], at: &[f64]) -> Vec<Vec<Anchor>> {
    let mut all = Shape::new(0, anchors.to_vec());
    let mut cut_at: Vec<usize> = Vec::new();
    // From the last: an anchor put in moves only those after it. A segment cut twice: the
    // earlier cut's parameter in what is left of the segment.
    let mut upper: std::collections::HashMap<usize, f64> = std::collections::HashMap::new();
    for g in at.iter().rev() {
        let seg = g.floor() as usize;
        let u = g - seg as f64;
        if u < EPS {
            cut_at.push(seg);
            continue;
        }
        let top = upper.get(&seg).copied().unwrap_or(1.0);
        if u > top - EPS {
            cut_at.push(seg + 1);
            continue;
        }
        all = all.split(seg, u / top);
        upper.insert(seg, u);
        for c in &mut cut_at {
            if *c > seg {
                *c += 1;
            }
        }
        cut_at.push(seg + 1);
    }
    cut_at.sort_unstable();
    cut_at.dedup();
    let last = all.anchors.len() - 1;
    let mut out = Vec::new();
    let mut from = 0;
    for c in cut_at.into_iter().filter(|c| *c > 0 && *c < last).chain([last]) {
        let mut p = all.anchors[from..=c].to_vec();
        if let Some(a) = p.first_mut() {
            a.h_in = None;
        }
        if let Some(a) = p.last_mut() {
            a.h_out = None;
        }
        out.push(p);
        from = c;
    }
    out
}

/// The places `at` (segment, parameter) on a path of `n` anchors as sorted global places
/// inside it (ends and doubles dropped).
fn places(at: &[(usize, f64)], n: usize) -> Vec<f64> {
    let end = n.saturating_sub(1) as f64;
    let mut g: Vec<f64> = at.iter().map(|&(s, u)| s as f64 + u.clamp(0.0, 1.0)).filter(|g| *g > EPS && *g < end - EPS).collect();
    g.sort_by(f64::total_cmp);
    g.dedup_by(|a, b| (*a - *b).abs() < EPS);
    g
}

/// `shape` cut at the places `at` (segment, parameter): its pieces in path order (the shape
/// alone when no place is inside it).
pub fn cut(shape: &Shape, at: &[(usize, f64)]) -> Vec<Shape> {
    let src = if shape.is_made() { shape.plain() } else { shape.clone() };
    let g = places(at, src.anchors.len());
    if g.is_empty() {
        return vec![shape.clone()];
    }
    let parts = pieces(&src.anchors, &g);
    let aspect = src.ink.as_ref().map_or(0.1, |i| f64::from(i.aspect.max(1e-6)));
    // The ink's share of the length at each piece's ends.
    let lens: Vec<f64> = parts.iter().map(|p| ink::path_len(&Shape::new(0, p.clone()).flatten(), aspect)).collect();
    let total: f64 = lens.iter().sum::<f64>().max(1e-12);
    let mut shares = vec![0.0_f32];
    let mut run = 0.0;
    for l in &lens {
        run += l;
        shares.push((run / total) as f32);
    }
    let drawings = tidy_parts(&src, &parts, aspect);
    parts
        .into_iter()
        .enumerate()
        .map(|(k, anchors)| {
            let mut s = Shape { anchors, wave: None, env: None, tidy: None, ..src.clone() };
            s.ink = src.ink.as_ref().map(|i| Box::new(i.part(shares[k], shares[k + 1])));
            if let Some((t, base)) = drawings.as_ref().and_then(|(t, d)| d.get(k).map(|b| (t, b))) {
                s.anchors = tidied(base, t.smooth, t.simplify);
                s.tidy = Some(Box::new(Tidy { base: base.clone(), ..t.clone() }));
            }
            s
        })
        .collect()
}

/// A smoothed or simplified shape's drawing cut where its pieces `parts` meet (the nearest
/// places on the drawing, which then end exactly where the pieces do, so they still meet);
/// none when it is not tidied (or the drawing will not cut into as many pieces).
fn tidy_parts(src: &Shape, parts: &[Vec<Anchor>], aspect: f64) -> Option<(Tidy, Vec<Vec<Anchor>>)> {
    let t = Tidy::of(src);
    if t.smooth <= 0.0 && t.simplify <= 0.0 {
        return None;
    }
    let base = Shape::new(0, t.base.clone());
    let to = move |p: Pt| (p.t as f32, (p.d * aspect) as f32);
    let ends: Vec<Pt> = parts.iter().take(parts.len() - 1).filter_map(|p| p.last().map(|a| a.at)).collect();
    let at: Vec<(usize, f64)> = ends.iter().filter_map(|p| nearest(&base, to(*p), to)).map(|o| (o.seg, o.u)).collect();
    let g = places(&at, base.anchors.len());
    if g.len() != ends.len() {
        return None;
    }
    let mut cut = pieces(&base.anchors, &g);
    if cut.len() != parts.len() {
        return None;
    }
    for (k, p) in ends.iter().enumerate() {
        if let Some(a) = cut[k].last_mut() {
            a.at = *p;
        }
        if let Some(a) = cut[k + 1].first_mut() {
            a.at = *p;
        }
    }
    Some((t, cut))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::shapes::smooth;

    fn line(a: (f64, f64), b: (f64, f64)) -> Shape {
        Shape::new(2, vec![Anchor::corner(Pt::new(a.0, a.1)), Anchor::corner(Pt::new(b.0, b.1))])
    }

    fn close(a: Pt, b: Pt) -> bool {
        (a.t - b.t).abs() < 1e-6 && (a.d - b.d).abs() < 1e-6
    }

    #[test]
    fn a_line_cut_in_its_middle_is_two_lines_that_meet() {
        let s = Shape { velocity: Some(90), ..line((0.0, 0.0), (4.0, 2.0)) };
        let p = cut(&s, &[(0, 0.5)]);
        assert_eq!(p.len(), 2);
        assert!(close(p[0].anchors[1].at, Pt::new(2.0, 1.0)) && close(p[1].anchors[0].at, Pt::new(2.0, 1.0)));
        assert!(p.iter().all(|q| q.inst == 2 && q.velocity == Some(90)), "the instrument and velocity kept");
        // At an end, or nowhere: the shape as it is.
        assert_eq!(cut(&s, &[(0, 0.0)]), vec![s.clone()]);
        assert_eq!(cut(&s, &[]), vec![s]);
    }

    #[test]
    fn a_curve_cut_twice_keeps_its_course() {
        let pts: Vec<Pt> = (0..9).map(|i| Pt::new(f64::from(i) * 0.5, (f64::from(i) * 0.9).sin() * 3.0)).collect();
        let s = Shape::new(0, smooth(&pts));
        let p = cut(&s, &[(5, 0.3), (2, 0.7), (2, 0.2)]);
        assert_eq!(p.len(), 4);
        for w in p.windows(2) {
            assert!(close(w[0].anchors.last().unwrap().at, w[1].anchors[0].at), "the pieces meet");
        }
        // Every piece's points lie on the original's course.
        let orig = s.flatten();
        for q in &p {
            for x in q.flatten() {
                let d = orig.windows(2).map(|w| crate::model::shapes::dist_to_segment(((x.t) as f32, x.d as f32), (w[0].t as f32, w[0].d as f32), (w[1].t as f32, w[1].d as f32))).fold(f32::MAX, f32::min);
                assert!(d < 0.02, "{d}");
            }
        }
        assert!(close(p[0].anchors[0].at, s.anchors[0].at) && close(p[3].anchors.last().unwrap().at, s.anchors.last().unwrap().at));
    }

    #[test]
    fn a_stroke_across_crosses_at_each_meeting() {
        let s = line((0.0, 0.0), (4.0, 0.0));
        let to = |p: Pt| ((p.t * 10.0) as f32, (-p.d * 10.0) as f32);
        assert_eq!(crossings(&s, (20.0, -5.0), (20.0, 5.0), to), vec![(0, 0.5)]);
        assert!(crossings(&s, (20.0, -5.0), (20.0, -1.0), to).is_empty(), "short of it");
    }

    #[test]
    fn the_ink_is_shared_out_along_the_length() {
        let mut s = line((0.0, 0.0), (4.0, 0.0));
        s.ink = Some(Box::new(ink::Ink { speed: vec![-1.0, 1.0], amount: 0.7, nib: Some(45.0), aspect: 0.1, target: ink::Target::Length }));
        let p = cut(&s, &[(0, 0.25)]);
        let (a, b) = (p[0].ink.as_deref().unwrap(), p[1].ink.as_deref().unwrap());
        assert!((a.speed[0] + 1.0).abs() < 1e-6 && (a.speed.last().unwrap() + 0.5).abs() < 1e-3, "{:?}", a.speed);
        assert!((b.speed[0] + 0.5).abs() < 1e-3 && (b.speed.last().unwrap() - 1.0).abs() < 1e-6, "{:?}", b.speed);
        assert_eq!((a.amount, a.nib, b.amount, b.nib), (0.7, Some(45.0), 0.7, Some(45.0)));
    }

    #[test]
    fn a_smoothed_stroke_keeps_its_amounts_in_each_piece() {
        let drawn: Vec<Anchor> = (0..20).map(|i| Anchor::corner(Pt::new(f64::from(i) * 0.25, if i % 2 == 0 { 0.0 } else { 0.6 }))).collect();
        let s = crate::model::tidy::tidy(&Shape::new(0, drawn), Some(0.4), None);
        let p = cut(&s, &[(9, 0.5)]);
        assert_eq!(p.len(), 2);
        for q in &p {
            let t = Tidy::of(q);
            assert!((t.smooth - 0.4).abs() < 1e-6, "its panel still reads 40 %");
            assert_eq!(crate::model::tidy::tidy(q, Some(0.0), None).anchors, t.base, "back at 0: its drawing");
        }
        assert!(close(p[0].anchors.last().unwrap().at, p[1].anchors[0].at), "they meet");
    }

    #[test]
    fn a_wave_is_cut_as_its_points() {
        let w = crate::model::wave::Wave { kind: crate::model::wave::WaveKind::Sine, t0: 0.0, t1: 4.0, mid: 0.0, amp: 2.0, cycles: 1.0, phase: 0.0, width: 0.5, seed: 0, octaves: 1 };
        let s = Shape::of_wave(1, w);
        let p = cut(&s, &[(3, 0.5)]);
        assert_eq!(p.len(), 2);
        assert!(p.iter().all(|q| q.wave.is_none() && q.inst == 1));
    }
}
