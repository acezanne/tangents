//! The knife's stroke: what of a shape goes when the stroke crosses it (see `app::knife`).
//!
//! A shape has *landmarks* along its path: its note handles (where each of its notes begins,
//! see `model::note_grips`), or, finer, its curve points (its anchors). A stroke that crosses
//! the path takes out the stretch between the two landmarks either side of the crossing: with
//! note handles, exactly one note (from where it begins to where the next one does; the first
//! note's stretch begins at the path's start, the last one's ends at its end). What is left
//! either side stays, as shapes of their own ([`without`]): the same instrument, velocity,
//! ink and smoothing as a cut gives its pieces (see `model::cut`), their anchors' note marks
//! with them.
//!
//! Places on a path are *global*: the segment's number plus the curve parameter in it (2.25:
//! a quarter of the way along the third segment), as `model::cut` reads places.

use crate::model::cut;
use crate::model::shapes::{Pt, Shape};

/// Places closer than this are one.
const EPS: f64 = 1e-6;

/// The global place of `shape`'s path at time `p.t`: where the path crosses that time, the
/// crossing nearest `p` in pitch where it crosses more than once (a stroke that turns back).
/// None: the path is not there at that time.
pub fn place_at(shape: &Shape, p: Pt) -> Option<f64> {
    // (In the path's own space, the time line running through every pitch.)
    let to = |q: Pt| ((q.t - p.t) as f32, q.d as f32);
    cut::crossings(shape, (0.0, -1.0e6), (0.0, 1.0e6), to)
        .into_iter()
        .filter_map(|c| cut::point_on(shape, c).map(|q| (c.0 as f64 + c.1, (q.d - p.d).abs())))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|c| c.0)
}

/// Where the upright that leads into place `g` begins: on steps a note is read at the top (or
/// the foot) of the upright that joins it to the level before, and the upright goes with the
/// note. `g` itself where no upright ends there.
pub fn lead_in(shape: &Shape, g: f64) -> f64 {
    let mut i = g.round() as usize;
    if (g - i as f64).abs() > EPS || i >= shape.anchors.len() {
        return g;
    }
    let t = shape.anchors[i].at.t;
    while i > 0 && shape.is_straight(i - 1) && (shape.anchors[i - 1].at.t - t).abs() < 1e-9 {
        i -= 1;
    }
    i as f64
}

/// A landmark: where a stretch that begins at it begins (with the upright leading into it,
/// see [`lead_in`]), and where one that ends at it ends (the place itself).
pub type Mark = (f64, f64);

/// The landmarks of a path of `anchors` anchors from its notes' `starts` (one a note, in any
/// order): the path's start, where every note but the first begins, the path's end. Sorted.
pub fn note_marks(starts: &[Mark], anchors: usize) -> Vec<Mark> {
    let end = anchors.saturating_sub(1) as f64;
    let mut m: Vec<Mark> = starts.iter().copied().filter(|g| g.1 > EPS && g.1 < end - EPS).map(|g| (g.0.clamp(0.0, g.1), g.1)).collect();
    m.sort_by(|a, b| a.1.total_cmp(&b.1));
    m.dedup_by(|a, b| (a.1 - b.1).abs() < EPS);
    // The first note's stretch begins with the path (a note read at the very start is the first).
    if !starts.iter().any(|g| g.1 <= EPS) && !m.is_empty() {
        m.remove(0);
    }
    // (An upright that begins the path leads into the first note: with it.)
    m.retain(|g| g.0 > EPS);
    m.insert(0, (0.0, 0.0));
    m.push((end, end));
    m
}

/// The landmarks of a path of `anchors` anchors that are its curve points: every anchor.
pub fn point_marks(anchors: usize) -> Vec<Mark> {
    (0..anchors).map(|i| (i as f64, i as f64)).collect()
}

/// The stretch between the two of `marks` (sorted, the path's ends among them) either side of
/// place `c`. A crossing on a landmark takes the stretch after it (the last one: before it).
pub fn stretch(marks: &[Mark], c: f64) -> Option<(f64, f64)> {
    let (first, last) = (marks.first()?.0, marks.last()?.1);
    if last - first < EPS || marks.len() < 2 {
        return None;
    }
    let c = c.clamp(first, last);
    // The last landmark a stretch through `c` can begin at (never the path's end).
    let i = marks[..marks.len() - 1].iter().rposition(|m| m.0 <= c + EPS).unwrap_or(0);
    Some((marks[i].0, marks[i + 1].1))
}

/// `shape` without the stretches `gone` (global places, from and to): the pieces left, in path
/// order (none: all of it went). None when nothing of it would go, or it does not cut there.
/// A piece whose next stretch went ends on a landmark: its last anchor's note mark (the gone
/// note's) is dropped.
pub fn without(shape: &Shape, gone: &[(f64, f64)]) -> Option<Vec<Shape>> {
    let end = shape.anchors.len().saturating_sub(1) as f64;
    let gone: Vec<(f64, f64)> = gone.iter().map(|g| (g.0.max(0.0), g.1.min(end))).filter(|g| g.1 - g.0 > EPS).collect();
    if gone.is_empty() || end < 1.0 {
        return None;
    }
    let mut bounds: Vec<f64> = gone.iter().flat_map(|g| [g.0, g.1]).filter(|b| *b > EPS && *b < end - EPS).collect();
    bounds.sort_by(f64::total_cmp);
    bounds.dedup_by(|a, b| (*a - *b).abs() < EPS);
    let at: Vec<(usize, f64)> = bounds
        .iter()
        .map(|b| {
            let seg = (b.floor() as usize).min(shape.anchors.len().saturating_sub(2));
            (seg, b - seg as f64)
        })
        .collect();
    let pieces = if at.is_empty() { vec![shape.clone()] } else { cut::cut(shape, &at) };
    if pieces.len() != bounds.len() + 1 {
        return None;
    }
    let taken = |k: usize| {
        let lo = if k == 0 { 0.0 } else { bounds[k - 1] };
        let hi = bounds.get(k).copied().unwrap_or(end);
        let mid = (lo + hi) / 2.0;
        gone.iter().any(|g| g.0 < mid && mid < g.1)
    };
    let n = pieces.len();
    let mut out = Vec::new();
    for (k, mut p) in pieces.into_iter().enumerate() {
        if taken(k) {
            continue;
        }
        if k + 1 < n
            && taken(k + 1)
            && let Some(a) = p.anchors.last_mut()
        {
            a.note = None;
        }
        out.push(p);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::shapes::{Anchor, NoteMark, smooth};

    fn line(pts: &[(f64, f64)]) -> Shape {
        Shape::new(1, pts.iter().map(|p| Anchor::corner(Pt::new(p.0, p.1))).collect())
    }

    #[test]
    fn a_place_is_found_by_its_time_and_the_nearest_pitch_where_the_path_turns_back() {
        let s = line(&[(0.0, 0.0), (4.0, 4.0), (2.0, 8.0)]);
        assert!((place_at(&s, Pt::new(1.0, 1.0)).unwrap() - 0.25).abs() < 1e-6);
        // At time 3 the path passes twice: at pitch 3 going out, at 6 coming back.
        assert!((place_at(&s, Pt::new(3.0, 3.0)).unwrap() - 0.75).abs() < 1e-6);
        assert!((place_at(&s, Pt::new(3.0, 6.0)).unwrap() - 1.5).abs() < 1e-6);
        assert_eq!(place_at(&s, Pt::new(9.0, 0.0)), None);
        // A smooth curve: on the curve at that time.
        let c = Shape::new(0, smooth(&[Pt::new(0.0, 0.0), Pt::new(2.0, 3.0), Pt::new(4.0, 0.0)]));
        let g = place_at(&c, Pt::new(1.0, 2.0)).unwrap();
        let p = cut::point_on(&c, (g.floor() as usize, g.fract())).unwrap();
        assert!((p.t - 1.0).abs() < 1e-3, "{p:?}");
    }

    #[test]
    fn the_stretch_runs_between_the_landmarks_either_side_and_a_note_owns_up_to_the_next() {
        // Notes read a little into the path, at 0.5, 1.5 and 2.5 of four segments: the first
        // one's stretch begins with the path, the last one's ends with it.
        let pl = |v: &[f64]| v.iter().map(|g| (*g, *g)).collect::<Vec<Mark>>();
        let marks = note_marks(&pl(&[2.5, 0.5, 1.5]), 5);
        assert_eq!(marks, pl(&[0.0, 1.5, 2.5, 4.0]));
        assert_eq!(stretch(&marks, 0.2), Some((0.0, 1.5)));
        assert_eq!(stretch(&marks, 1.0), Some((0.0, 1.5)));
        assert_eq!(stretch(&marks, 2.0), Some((1.5, 2.5)));
        assert_eq!(stretch(&marks, 3.9), Some((2.5, 4.0)));
        // On a landmark: the stretch after it; on the last: the one before.
        assert_eq!(stretch(&marks, 1.5), Some((1.5, 2.5)));
        assert_eq!(stretch(&marks, 4.0), Some((2.5, 4.0)));
        // A note read at the very start is the first; one note alone owns the whole path.
        assert_eq!(note_marks(&pl(&[0.0, 2.0]), 5), pl(&[0.0, 2.0, 4.0]));
        assert_eq!(note_marks(&pl(&[1.0]), 3), pl(&[0.0, 2.0]));
        assert_eq!(note_marks(&[], 3), pl(&[0.0, 2.0]));
        // The curve points: every anchor, so a crossing takes its segment.
        assert_eq!(stretch(&point_marks(5), 2.3), Some((2.0, 3.0)));
        // Steps: a level, an upright, a level, an upright, a level. Each note is read where its
        // upright ends, and its stretch takes the upright that leads into it.
        let s = line(&[(0.0, 1.0), (1.0, 1.0), (1.0, 3.0), (2.0, 3.0), (2.0, 2.0), (3.0, 2.0)]);
        assert_eq!((lead_in(&s, 2.0), lead_in(&s, 4.0), lead_in(&s, 3.0), lead_in(&s, 2.5)), (1.0, 3.0, 3.0, 2.5));
        let marks = note_marks(&[(0.0, 0.0), (1.0, 2.0), (3.0, 4.0)], 6);
        assert_eq!(stretch(&marks, 0.5), Some((0.0, 2.0)), "the first level; the next begins on its own");
        assert_eq!(stretch(&marks, 2.5), Some((1.0, 4.0)), "the second level with its upright");
        assert_eq!(stretch(&marks, 1.5), Some((1.0, 4.0)), "across the upright: the note it leads into");
        assert_eq!(stretch(&marks, 4.5), Some((3.0, 5.0)));
    }

    #[test]
    fn a_shape_without_a_stretch_is_the_pieces_either_side_with_what_they_carry() {
        let mut s = line(&[(0.0, 0.0), (1.0, 1.0), (2.0, 2.0), (3.0, 3.0), (4.0, 4.0)]);
        s.velocity = Some(70);
        s.anchors[1].note = Some(NoteMark { len: Some(0.25), ..NoteMark::default() });
        s.anchors[3].note = Some(NoteMark { nudge_ms: Some(5.0), ..NoteMark::default() });
        // The middle, from the second point to half way along the third segment.
        let left = without(&s, &[(1.0, 2.5)]).unwrap();
        assert_eq!(left.len(), 2);
        assert_eq!(left[0].anchors.iter().map(|a| a.at).collect::<Vec<_>>(), vec![Pt::new(0.0, 0.0), Pt::new(1.0, 1.0)]);
        assert_eq!(left[1].anchors.iter().map(|a| a.at).collect::<Vec<_>>(), vec![Pt::new(2.5, 2.5), Pt::new(3.0, 3.0), Pt::new(4.0, 4.0)]);
        assert!(left.iter().all(|p| p.inst == 1 && p.velocity == Some(70)));
        assert_eq!(left[0].anchors[1].note, None, "the gone note's mark is not left on the piece's end");
        assert_eq!(left[1].anchors[1].note.and_then(|m| m.nudge_ms), Some(5.0), "the others stay on their anchors");
        // From the start, to the end, two stretches that touch, all of it.
        assert_eq!(without(&s, &[(0.0, 1.0)]).unwrap().len(), 1);
        assert_eq!(without(&s, &[(3.0, 4.0)]).unwrap()[0].anchors.len(), 4);
        let two = without(&s, &[(1.0, 2.0), (2.0, 3.0)]).unwrap();
        assert_eq!((two.len(), two[0].anchors.len(), two[1].anchors.len()), (2, 2, 2));
        assert_eq!(without(&s, &[(0.0, 4.0)]), Some(Vec::new()));
        assert_eq!(without(&s, &[]), None);
        assert_eq!(without(&s, &[(2.0, 2.0)]), None);
    }
}
