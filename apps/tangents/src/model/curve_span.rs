//! A span of a drawn curve: copied, cleared, pasted (see `app::auto_strip` and
//! `app::auto_carry`). A curve holds its last value between its strokes and its first one before
//! them (see `model::matrix::value_at`), so what is heard outside the span a paste or a clear
//! works on is kept by flat strokes where the held value would have changed.
//!
//! Strokes that lie whole in the span are copied as they are (a wave stays a wave); those that
//! cross its edges are cut there, to plain points.

use crate::model::matrix::{Strokes, value_at};
use crate::model::shapes::{Anchor, Pt, Shape};

/// Less than any step a curve is sampled at.
const EPS: f64 = 1e-9;

/// The stretch of time a stroke covers.
pub fn extent(s: &Shape) -> Option<(f64, f64)> {
    let mut it = s.flatten().into_iter().map(|p| p.t);
    let first = it.next()?;
    Some(it.fold((first, first), |(a, b), t| (a.min(t), b.max(t))))
}

fn plain(pts: &[Pt]) -> Shape {
    Shape::new(0, pts.iter().map(|p| Anchor::corner(*p)).collect())
}

fn flat(a: f64, b: f64, d: f64) -> Shape {
    plain(&[Pt::new(a, d), Pt::new(b, d)])
}

/// The runs of a polyline between `a` and `b`, cut at them.
fn runs(pts: &[Pt], a: f64, b: f64) -> Vec<Vec<Pt>> {
    let mut out: Vec<Vec<Pt>> = Vec::new();
    let mut open = false;
    for w in pts.windows(2) {
        let (p, q) = (w[0], w[1]);
        let at = |t: f64| if (q.t - p.t).abs() < 1e-15 { q } else { Pt::new(t, p.d + (q.d - p.d) * (t - p.t) / (q.t - p.t)) };
        let (lo, hi) = (p.t.min(q.t), p.t.max(q.t));
        if hi < a || lo > b {
            open = false;
            continue;
        }
        let inside = |t: f64| (a..=b).contains(&t);
        let from = if inside(p.t) { p } else { at(p.t.clamp(a, b)) };
        let to = if inside(q.t) { q } else { at(q.t.clamp(a, b)) };
        match out.last_mut().filter(|_| open) {
            Some(run) => run.push(to),
            None => out.push(vec![from, to]),
        }
        open = inside(q.t);
    }
    out.retain(|r| r.iter().map(|p| p.t).fold(f64::NEG_INFINITY, f64::max) - r.iter().map(|p| p.t).fold(f64::INFINITY, f64::min) > EPS);
    out
}

/// What is heard from `a` to `b`, as strokes with `a` at 0.
pub fn copy(strokes: &[Shape], a: f64, b: f64) -> Vec<Shape> {
    let mut out = Vec::new();
    for s in strokes {
        let Some((lo, hi)) = extent(s) else { continue };
        if lo >= a - EPS && hi <= b + EPS {
            out.push(Shape { id: 0, link: 0, ..s.shifted(-a, 0.0) });
        } else if hi > a && lo < b {
            out.extend(runs(&s.flatten(), a, b).iter().map(|r| plain(r).shifted(-a, 0.0)));
        }
    }
    let first = out.iter().filter_map(extent).map(|e| e.0).fold(b - a, f64::min);
    if first > EPS
        && let Some(v) = value_at(&Strokes::new(strokes), a)
    {
        out.insert(0, flat(0.0, first, v));
    }
    out
}

/// The strokes without what lies from `a` to `b`.
pub fn clear(strokes: &[Shape], a: f64, b: f64) -> Vec<Shape> {
    let mut out = Vec::new();
    for s in strokes {
        let Some((lo, hi)) = extent(s) else { continue };
        if hi <= a || lo >= b {
            out.push(s.clone());
        } else if lo < a - EPS || hi > b + EPS {
            let pts = s.flatten();
            out.extend(runs(&pts, f64::NEG_INFINITY, a - EPS).iter().chain(&runs(&pts, b, f64::INFINITY)).map(|r| plain(r)));
        }
    }
    out
}

/// `clip` (as [`copy`] made it, `len` long) from `at` on, in place of what is there; past the
/// curve's end (1) it is cut. Outside it the curve is heard as before.
pub fn paste(strokes: &[Shape], clip: &[Shape], at: f64, len: f64) -> Vec<Shape> {
    let end = (at + len).min(1.0);
    if end <= at + EPS {
        return strokes.to_vec();
    }
    let was = Strokes::new(strokes);
    let rest = clear(strokes, at, end);
    let mut out: Vec<Shape> = if at + len > 1.0 + EPS { copy(clip, 0.0, end - at) } else { clip.to_vec() };
    out.iter_mut().for_each(|s| *s = s.shifted(at, 0.0));
    let starts: Vec<(f64, f64)> = rest.iter().filter_map(extent).collect();
    // Before the first stroke the curve holds that one's start.
    if at > EPS
        && !starts.iter().any(|e| e.0 < at)
        && let Some(v) = value_at(&was, 0.0)
    {
        out.push(flat(0.0, at - EPS, v));
    }
    // After the span, until the next stroke, it held what is replaced now.
    if end < 1.0 - EPS
        && !starts.iter().any(|e| e.0 <= end + EPS && e.1 > end + EPS)
        && let Some(v) = value_at(&was, end)
        && value_at(&Strokes::new(&out), end).is_none_or(|now| (now - v).abs() > EPS)
    {
        let next = starts.iter().map(|e| e.0).filter(|t| *t >= end).fold(1.0, f64::min);
        out.push(flat(end, next, v));
    }
    out.extend(rest);
    out
}

/// The part of `a..b` whose copy `by` later (or earlier) lies outside `a..b` itself: what is
/// copied when a copy would reach into its source, which stays as it is.
pub fn outside(a: f64, b: f64, by: f64) -> (f64, f64) {
    if by >= 0.0 { (a.max(b - by), b) } else { (a, b.min(a - by)) }
}

/// [`paste`]; None: nothing would sound different.
pub fn laid(strokes: &[Shape], clip: &[Shape], at: f64, len: f64) -> Option<Vec<Shape>> {
    let new = paste(strokes, clip, at, len);
    let (x, y) = (Strokes::new(strokes), Strokes::new(&new));
    let n = 256;
    let same = (0..n).all(|k| {
        let t = at + len * (f64::from(k) + 0.5) / f64::from(n);
        t >= 1.0 || matches!((value_at(&x, t), value_at(&y, t)), (Some(p), Some(q)) if (p - q).abs() < 1e-6)
    });
    (!same).then_some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pts: &[(f64, f64)]) -> Shape {
        plain(&pts.iter().map(|p| Pt::new(p.0, p.1)).collect::<Vec<_>>())
    }

    fn at(s: &[Shape], t: f64) -> f64 {
        value_at(&Strokes::new(s), t).unwrap()
    }

    #[test]
    fn a_pasted_span_plays_the_copied_one_and_the_rest_is_heard_as_before() {
        for c in [
            vec![line(&[(0.0, 0.0), (1.0, 1.0)])],
            vec![line(&[(0.3, 0.2), (0.4, 0.8)])],
            vec![line(&[(0.1, 0.9), (0.2, 0.1)]), line(&[(0.6, 0.4), (0.9, 0.7)])],
        ] {
            let clip = copy(&c, 0.25, 0.5);
            for to in [0.0, 0.05, 0.5, 0.6, 0.75] {
                let p = paste(&c, &clip, to, 0.25);
                for k in 0..200 {
                    let t = (f64::from(k) + 0.5) / 200.0;
                    let want = if t > to && t < to + 0.25 { at(&c, t - to + 0.25) } else { at(&c, t) };
                    assert!((at(&p, t) - want).abs() < 1e-6, "to {to}, at {t}: {} for {want}", at(&p, t));
                }
            }
        }
    }

    #[test]
    fn past_the_end_it_is_cut_and_a_cleared_span_holds_what_came_before() {
        let c = vec![line(&[(0.0, 0.0), (1.0, 1.0)])];
        let p = paste(&c, &copy(&c, 0.0, 0.5), 0.75, 0.5);
        assert!((at(&p, 0.9) - 0.15).abs() < 1e-6);
        assert!(p.iter().filter_map(extent).all(|e| e.1 <= 1.0 + 1e-9));
        let x = clear(&c, 0.25, 0.5);
        assert!((at(&x, 0.4) - 0.25).abs() < 1e-6 && (at(&x, 0.6) - 0.6).abs() < 1e-6);
    }

    #[test]
    fn a_copy_reaching_into_its_source_leaves_it_and_a_flat_curve_changes_nothing() {
        let c = vec![line(&[(0.0, 0.0), (0.5, 1.0)])];
        assert_eq!(outside(0.0, 0.5, 0.25), (0.25, 0.5));
        assert_eq!(outside(0.25, 0.5, -0.25), (0.25, 0.5));
        assert_eq!(outside(0.0, 0.25, 0.5), (0.0, 0.25));
        let p = laid(&c, &copy(&c, 0.25, 0.5), 0.5, 0.25).unwrap();
        assert!((at(&p, 0.4) - 0.8).abs() < 1e-6 && (at(&p, 0.6) - 0.7).abs() < 1e-6);
        let flat = [line(&[(0.0, 0.5), (1.0, 0.5)])];
        assert_eq!(laid(&flat, &copy(&flat, 0.0, 0.25), 0.25, 0.25), None);
        assert_eq!(laid(&c, &copy(&c, 0.0, 0.25), 1.0, 0.25), None, "nothing past the end");
    }
}
