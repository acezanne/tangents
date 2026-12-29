//! Note handles on curves: moving a note, or its end, reshapes the curve smoothly.
//!
//! The curve is taken as the dense path the renderer reads; every point of it is moved by a
//! smooth field (up or down by a bell round the note, along by a time map that never folds
//! back), and anchors are fitted to the result again where it changed (see `model::refit`).
//! So a move leaves no kink, however the anchors lay before, and the anchors' count follows the
//! curve, not how often it was pulled: outside the stretch a move reaches, the anchors are not
//! touched at all; inside it they are made anew each time. Corners drawn as corners stay
//! corners. What the notes were given of their own (`shapes::NoteMark`) goes with them.

use super::{EPS, PULL_BEATS, marked, stripped};
use crate::model::refit::{self, Knots};
use crate::model::render::{ShapeNote, degree_on, line_of};
use crate::model::shapes::{Anchor, CURVE_STEPS, NoteMark, Pt, Shape};

/// How near the fitted anchors keep to the moved curve (beats; see `refit::dist`).
const FIT: f64 = 0.005;
/// A turn sharper than this (the cosine of its angle) at an anchor is a corner.
const CORNER: f64 = 0.94;

/// Rises smoothly from 0 at `x` = 0 to 1 at `x` = 1.
fn rise(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    0.5 - 0.5 * (std::f64::consts::PI * x).cos()
}

/// A map of time that never folds back: through its knots, smooth between them (a monotone
/// cubic), and beyond them moving on as the nearest knot does.
pub(super) struct Warp {
    x: Vec<f64>,
    y: Vec<f64>,
    m: Vec<f64>,
}

impl Warp {
    /// Through `knots` (from, to, and the slope there if it is set: 1 keeps what is beside it
    /// as it is), in order; knots at the same time as the one before are passed over.
    pub(super) fn new(knots: &[(f64, f64, Option<f64>)]) -> Warp {
        let mut k: Vec<(f64, f64, Option<f64>)> = Vec::new();
        for &n in knots {
            if k.last().is_none_or(|l| n.0 > l.0 + EPS) {
                k.push(n);
            }
        }
        let n = k.len();
        let secant: Vec<f64> = k.windows(2).map(|w| ((w[1].1 - w[0].1) / (w[1].0 - w[0].0)).max(0.0)).collect();
        let m = (0..n)
            .map(|i| {
                let (a, b) = (i.checked_sub(1).map(|j| secant[j]), secant.get(i).copied());
                // Never steeper than keeps both sides rising (Fritsch and Carlson's bound).
                let most = 3.0 * a.unwrap_or(f64::INFINITY).min(b.unwrap_or(f64::INFINITY));
                let own = match (a, b) {
                    (Some(a), Some(b)) if a > 0.0 && b > 0.0 => 2.0 * a * b / (a + b),
                    (Some(_), Some(_)) => 0.0,
                    (Some(s), None) | (None, Some(s)) => s,
                    (None, None) => 1.0,
                };
                k[i].2.unwrap_or(own).min(most)
            })
            .collect();
        Warp { x: k.iter().map(|n| n.0).collect(), y: k.iter().map(|n| n.1).collect(), m }
    }

    pub(super) fn at(&self, t: f64) -> f64 {
        let n = self.x.len();
        if n == 0 {
            return t;
        }
        if t <= self.x[0] {
            return self.y[0] + (t - self.x[0]);
        }
        if t >= self.x[n - 1] {
            return self.y[n - 1] + (t - self.x[n - 1]);
        }
        let i = self.x.partition_point(|x| *x <= t).clamp(1, n - 1) - 1;
        let h = self.x[i + 1] - self.x[i];
        let u = (t - self.x[i]) / h;
        let (u2, u3) = (u * u, u * u * u);
        (2.0 * u3 - 3.0 * u2 + 1.0) * self.y[i] + (u3 - 2.0 * u2 + u) * h * self.m[i] + (-2.0 * u3 + 3.0 * u2) * self.y[i + 1] + (u3 - u2) * h * self.m[i + 1]
    }

    /// The time that goes to `y`.
    pub(super) fn back(&self, y: f64) -> f64 {
        let n = self.x.len();
        if n == 0 {
            return y;
        }
        if y <= self.y[0] {
            return self.x[0] + (y - self.y[0]);
        }
        if y >= self.y[n - 1] {
            return self.x[n - 1] + (y - self.y[n - 1]);
        }
        let (mut lo, mut hi) = (self.x[0], self.x[n - 1]);
        for _ in 0..60 {
            let mid = (lo + hi) / 2.0;
            if self.at(mid) < y {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (lo + hi) / 2.0
    }
}

/// Whether anchor `k` of `s` is a corner: the path turns sharply there.
fn is_corner(s: &Shape, k: usize) -> bool {
    let a = s.anchors[k];
    let dir = |p: Pt| {
        let v = Pt::new(p.t, p.d / refit::ASPECT);
        let l = v.len();
        (l > 1e-12).then(|| v.scale(1.0 / l))
    };
    let before = a.h_in.map(Pt::neg).and_then(dir).or_else(|| k.checked_sub(1).and_then(|j| dir(a.at.sub(s.anchors[j].at))));
    let after = a.h_out.and_then(dir).or_else(|| s.anchors.get(k + 1).and_then(|n| dir(n.at.sub(a.at))));
    match (before, after) {
        (Some(b), Some(n)) => b.t * n.t + b.d * n.d < CORNER,
        _ => true,
    }
}

/// How finely a straight piece is cut up to be bent (beats along it).
const CUT: f64 = 0.05;

/// The path of `s` as the renderer reads it, and where in it each anchor is. A straight piece
/// is cut up finely (it has no points between its ends, and a pull bends it).
fn path(s: &Shape) -> (Vec<Pt>, Vec<usize>) {
    let (mut pts, mut at) = (Vec::new(), vec![0]);
    for seg in 0..s.anchors.len().saturating_sub(1) {
        let (a, b) = (s.anchors[seg].at, s.anchors[seg + 1].at);
        if s.is_straight(seg) {
            let n = ((refit::dist(a, b) / CUT).ceil() as usize).clamp(1, 400);
            pts.extend((0..n).map(|k| a.add(b.sub(a).scale(k as f64 / n as f64))));
        } else {
            pts.extend((0..CURVE_STEPS).filter_map(|k| s.point_at(seg, k as f64 / CURVE_STEPS as f64)));
        }
        at.push(pts.len());
    }
    pts.extend(s.anchors.last().map(|a| a.at));
    (pts, at)
}

/// What a move does to a curve: where each point of it goes, the times (before the move) where
/// the curve must be met exactly after it, and where a note's own mark at a time goes (none: it
/// is dropped).
pub(super) struct Move<'a> {
    pub to: &'a dyn Fn(Pt) -> Pt,
    pub exact: Vec<f64>,
    pub mark: &'a dyn Fn(f64) -> Option<f64>,
}

/// `s` with its curve moved (see [`Move`]), anchors fitted again from the last anchor before
/// what moved to the first after it.
pub(super) fn reshaped(s: &Shape, mv: &Move<'_>) -> Shape {
    let marks: Vec<(f64, NoteMark)> = s.anchors.iter().filter_map(|a| a.note.map(|m| (a.at.t, m))).collect();
    let bare = stripped(s);
    let (pts, at) = path(&bare);
    let last = bare.anchors.len().saturating_sub(1);
    if pts.len() < 2 {
        // A dot: it moves whole.
        let anchors = s.anchors.iter().map(|a| Anchor { at: (mv.to)(a.at), ..*a }).collect();
        return Shape { anchors, ..s.clone() };
    }
    let changed: Vec<bool> = pts.iter().map(|p| refit::dist((mv.to)(*p), *p) > 1e-12).collect();
    let (Some(first), Some(end)) = (changed.iter().position(|c| *c), changed.iter().rposition(|c| *c)) else { return s.clone() };
    let (lo, hi) = (at.iter().rposition(|i| *i < first).unwrap_or(0), at.iter().position(|i| *i > end).unwrap_or(last));
    // The stretch between them: its points, the exact ones put in (on the path as it is read).
    let mut stretch: Vec<Pt> = pts[at[lo]..=at[hi]].to_vec();
    let mut corners: Vec<Pt> = (lo + 1..hi).filter(|k| is_corner(&bare, *k)).map(|k| bare.anchors[k].at).collect();
    let mut keep: Vec<Pt> = Vec::new();
    for &t in &mv.exact {
        let Some(j) = (0..stretch.len() - 1).rev().find(|j| stretch[*j].t.min(stretch[j + 1].t) <= t && t <= stretch[*j].t.max(stretch[j + 1].t)) else { continue };
        let (a, b) = (stretch[j], stretch[j + 1]);
        let p = if (b.t - a.t).abs() < 1e-12 { b } else { Pt::new(t, a.d + (b.d - a.d) * (t - a.t) / (b.t - a.t)) };
        if refit::dist(p, a) > 1e-9 && refit::dist(p, b) > 1e-9 {
            stretch.insert(j + 1, p);
        }
        keep.push(if refit::dist(p, a) <= 1e-9 { a } else if refit::dist(p, b) <= 1e-9 { b } else { p });
    }
    let find = |p: &Pt| stretch.iter().rposition(|q| q == p);
    let knots = Knots { keep: keep.iter().filter_map(find).collect(), corners: corners.drain(..).filter_map(|p| find(&p)).collect(), level: Vec::new() };
    let moved: Vec<Pt> = stretch.iter().map(|p| (mv.to)(*p)).collect();
    let mut fitted = refit::fit(&moved, &knots, FIT);
    // Its ends take the handles the anchors there had on their far sides.
    if let Some(a) = fitted.first_mut() {
        a.h_in = bare.anchors[lo].h_in.filter(|_| lo > 0);
    }
    if let Some(a) = fitted.last_mut() {
        a.h_out = bare.anchors[hi].h_out.filter(|_| hi < last);
    }
    let mut anchors = bare.anchors[..lo].to_vec();
    anchors.extend(fitted);
    anchors.extend_from_slice(&bare.anchors[hi + 1..]);
    let mut out = Shape { anchors, ..bare };
    for (t, m) in marks {
        if let Some(to) = (mv.mark)(t) {
            out = marked(&out, to, |x| *x = m);
        }
    }
    out
}

/// The line the path of `s` is read on at `t`.
fn line_at(s: &Shape, t: f64) -> Option<i64> {
    degree_on(s, t).map(line_of)
}

/// The grid times note `n` is read at.
fn cells(n: &ShapeNote, step: f64) -> Vec<f64> {
    let count = ((n.last - n.from) / step + EPS).floor() as i64;
    let mut out = vec![n.from];
    // Its first cell may begin where the path does, off the grid: the next ones are on it.
    let first = (n.from / step - EPS).floor() * step;
    out.extend((1..=count.max(0) + 1).map(|k| first + k as f64 * step).filter(|t| *t > n.from + EPS && *t <= n.last + EPS));
    out
}

/// Curve `s` with note `i` of `notes` moved by `lines` pitch lines and `moves` grid steps of
/// `step` beats, the curve round it pulled along (`alone`: only this note).
pub(super) fn pulled(s: &Shape, notes: &[ShapeNote], i: usize, lines: i64, moves: i64, alone: bool, step: f64) -> Shape {
    let Some(g) = notes.get(i).copied() else { return s.clone() };
    let prev = i.checked_sub(1).and_then(|j| notes.get(j)).copied();
    let next = notes.get(i + 1).copied();
    let reach = PULL_BEATS.max(2.0 * step);
    let inside = |t: f64| t >= g.from - EPS && t <= g.last + EPS;
    // Pitch: 1 on the note, falling off round it; nothing at the curve's ends (they stay,
    // unless they are the note's).
    let (mut left, mut right) = if alone { (prev.map_or(g.from - step, |n| n.last), next.map_or(g.last + step, |n| n.from)) } else { (g.from - reach, g.last + reach) };
    for e in [s.anchors.first(), s.anchors.last()].into_iter().flatten().map(|a| a.at.t) {
        if e < g.from - EPS {
            left = left.max(e);
        } else if e > g.last + EPS {
            right = right.min(e);
        }
    }
    let weight = move |t: f64| {
        if inside(t) {
            1.0
        } else if t < g.from {
            rise((t - left) / (g.from - left).max(EPS))
        } else {
            rise((right - t) / (right - g.last).max(EPS))
        }
    };
    // Time: the note moved as it is, what lies either side of it stretched or squeezed up to
    // where the pull ends.
    let (t0, t1) = s.flatten().iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.t), b.max(p.t)));
    let pad = (moves.unsigned_abs() as f64 * step * 2.0).max(reach);
    let (lk, rk) = if alone { (prev.map_or(t0, |n| n.from), next.map_or(t1, |n| n.last)) } else { (g.from - pad, g.last + pad) };
    let (lk, rk) = (lk.max(t0.min(g.from)), rk.min(t1.max(g.last)));
    let lo = if t0 < g.from - EPS { ((lk - g.from) / step).floor() as i64 + 1 } else { i64::MIN };
    let hi = if t1 > g.last + EPS { ((rk - g.last) / step).ceil() as i64 - 1 } else { i64::MAX };
    let dt = moves.clamp(lo.min(0), hi.max(0)) as f64 * step;
    let n = lines as f64;
    let warp = (dt != 0.0).then(|| {
        let sl = if g.from - lk > EPS { Some(((g.from + dt - lk) / (g.from - lk) * 3.0).min(1.0)) } else { Some(1.0) };
        let sr = if rk - g.last > EPS { Some(((rk - g.last - dt) / (rk - g.last) * 3.0).min(1.0)) } else { Some(1.0) };
        let mut k = Vec::new();
        if g.from - lk > EPS {
            k.push((lk, lk, sl));
        }
        k.extend([(g.from, g.from + dt, sl), (g.last, g.last + dt, sr)]);
        if rk - g.last > EPS {
            k.push((rk, rk, sr));
        }
        // The note itself goes as it is: where both flanks leave it room, a slope of 1 across.
        Warp::new(&k)
    });
    let to = |p: Pt| Pt::new(warp.as_ref().map_or(p.t, |w| w.at(p.t)), p.d + n * weight(p.t));
    let mark = |t: f64| {
        let Some(w) = &warp else { return Some(t) };
        if (t - g.from).abs() < EPS {
            return Some(g.from + dt);
        }
        let on = (t / step - (t / step).round()).abs() < EPS;
        let to = w.at(t);
        Some(if on { (to / step).round() * step } else { to })
    };
    let out = reshaped(s, &Move { to: &to, exact: vec![g.from, g.last], mark: &mark });
    // The proof: the note is read on its line in every cell of it, and alone, every other note
    // where it was. Where the fit missed one by a hair, those places are met exactly too.
    let mine: Vec<f64> = cells(&g, step);
    let others: Vec<(f64, i64)> = if alone && dt == 0.0 { notes.iter().enumerate().filter(|(j, _)| *j != i).flat_map(|(_, o)| cells(o, step).into_iter().map(|t| (t, o.line))).collect() } else { Vec::new() };
    let holds = |out: &Shape| mine.iter().all(|t| line_at(out, t + dt) == Some(g.line + lines)) && others.iter().all(|(t, l)| line_at(out, *t) == Some(*l));
    if holds(&out) {
        return out;
    }
    let exact: Vec<f64> = mine.iter().copied().chain(others.iter().map(|o| o.0)).chain([g.last]).collect();
    reshaped(s, &Move { to: &to, exact, mark: &mark })
}

/// Curve `s`, its pulse unlocked, with the note begun at `from` taken to time `to` and `lines`
/// pitch lines up, its place on the curve with it (`others`: where the other notes begin, in
/// order; `to` lies between the two beside it). What lies between it and those two is stretched
/// or squeezed in time, and nothing past them; in pitch the curve round it follows within
/// [`PULL_BEATS`] (`alone`: only up to them).
pub(super) fn carried(s: &Shape, others: &[f64], from: f64, to: f64, lines: f64, alone: bool) -> Shape {
    let (t0, t1) = s.flatten().iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.t), b.max(p.t)));
    // The neighbours, or the curve's ends (they stay, unless the note is there).
    let prev = others.iter().rev().copied().find(|t| *t < from).or((t0 < from - EPS).then_some(t0));
    let next = others.iter().copied().find(|t| *t > from).or((t1 > from + EPS).then_some(t1));
    let mut knots = Vec::new();
    knots.extend(prev.map(|t| (t, t, Some(1.0))));
    knots.push((from, to, None));
    knots.extend(next.map(|t| (t, t, Some(1.0))));
    let warp = Warp::new(&knots);
    // (At one of its ends the curve is as long as before past the other neighbour.)
    let (near, far) = (prev.unwrap_or(from), next.unwrap_or(from));
    let (left, right) = if alone { (near, far) } else { ((from - PULL_BEATS).max(t0), (from + PULL_BEATS).min(t1)) };
    let weight = |t: f64| match t - from {
        x if x.abs() <= EPS => 1.0,
        x if x < 0.0 => rise((t - left) / (from - left).max(EPS)),
        _ => rise((right - t) / (right - from).max(EPS)),
    };
    let time = |t: f64| if (near - EPS..=far + EPS).contains(&t) { warp.at(t) } else { t };
    let map = |p: Pt| Pt::new(time(p.t), p.d + lines * weight(p.t));
    let mark = |t: f64| {
        Some(if (t - from).abs() < EPS {
            to
        } else if others.iter().any(|o| (t - o).abs() < EPS) {
            t
        } else {
            time(t)
        })
    };
    // Every note there is met exactly, so each is read on the line it was moved to, or left on.
    let exact = std::iter::once(from).chain(others.iter().copied()).collect();
    reshaped(s, &Move { to: &map, exact, mark: &mark })
}

/// Where the curve of `s` leaves note `g`'s line after its last cell, up to `end` (`end` where
/// it does not).
fn leaves(s: &Shape, g: &ShapeNote, end: f64) -> f64 {
    const N: usize = 64;
    let on = |t: f64| line_at(s, t) == Some(g.line);
    let Some(k) = (1..=N).find(|k| !on(g.last + (end - g.last) * *k as f64 / N as f64)) else { return end };
    let (mut lo, mut hi) = (g.last + (end - g.last) * (k - 1) as f64 / N as f64, g.last + (end - g.last) * k as f64 / N as f64);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if on(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// Curve `s` with the note after `g` beginning at `to` instead of at `from` (beats; both on the
/// grid): the note's body is stretched or squeezed, its turn into the next note kept as it is,
/// and what follows squeezed or pulled along in proportion up to the curve's end, which stays.
pub(super) fn boundary_moved(s: &Shape, g: &ShapeNote, from: f64, to: f64, step: f64) -> Shape {
    let t1 = s.flatten().iter().map(|p| p.t).fold(f64::NEG_INFINITY, f64::max);
    // Room for what follows: a step at least.
    let to = to.min(((t1 - EPS) / step).floor() * step);
    let d = to - from;
    if d.abs() < EPS || t1 - from < EPS || to <= g.from + EPS {
        return s.clone();
    }
    let rest = (t1 - to) / (t1 - from);
    let turn = leaves(s, g, from);
    let mut k = vec![(g.from, g.from, Some(1.0))];
    if turn > g.from + EPS && turn < from - EPS {
        k.push((turn, turn + d, None));
    }
    k.extend([(from, to, Some(rest.min(1.0))), (t1, t1, Some(rest))]);
    let warp = Warp::new(&k);
    let map = |p: Pt| Pt::new(if p.t <= g.from { p.t } else { warp.at(p.t) }, p.d);
    let mark = |t: f64| {
        if t <= g.from + EPS {
            return Some(t);
        }
        let on = (t / step - (t / step).round()).abs() < EPS;
        let w = warp.at(t);
        Some(if on { (w / step).round() * step } else { w })
    };
    let out = reshaped(s, &Move { to: &map, exact: vec![g.from, from], mark: &mark });
    // The proof: the note on its line in every cell up to its new end, the next one's line
    // read there.
    let next = line_at(s, from);
    let mut grid: Vec<f64> = vec![g.from];
    let first = (g.from / step - EPS).floor() * step;
    grid.extend((1..).map(|j| first + j as f64 * step).take_while(|t| *t < to - EPS).filter(|t| *t > g.from + EPS));
    let holds = |out: &Shape| grid.iter().all(|t| line_at(out, *t) == Some(g.line)) && line_at(out, to) == next;
    if holds(&out) {
        return out;
    }
    let exact: Vec<f64> = grid.iter().map(|t| warp.back(*t)).chain([from]).collect();
    reshaped(s, &Move { to: &map, exact, mark: &mark })
}
