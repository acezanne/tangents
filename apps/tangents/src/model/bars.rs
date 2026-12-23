//! The arrangement's length controls, right of the canvas and the piano roll: "+4", "+1", "×2",
//! "/2", "−1" and "−4" under a small "bars" label, and the pure side of what they do to the shapes, the
//! matrix's curves and the rendered notes' details (the app does the rest, `app::bars`).
//!
//! - **+1** adds a bar that copies the last one; **+4** four of them (one undo step).
//! - **×2** doubles the length and copies everything in the first half into the second, so the
//!   doubled arrangement plays as the old one twice. Disabled when it would pass [`MAX_BARS`].
//! - **/2** halves the length and keeps the first half; what starts in the second half is
//!   removed, as "−1" removes what starts in the bar it takes away. Disabled at one bar and at
//!   odd counts (half of an odd count is not a whole number of bars).
//! - **−1** takes the last bar away. Disabled at one bar. **−4** the last four: disabled at four
//!   bars or fewer.

use crate::model::matrix::{Curve, Matrix, Row, Source, Strokes, value_at};
use crate::model::settings::Detail;
use crate::model::shapes::{Anchor, Pt, Shape};

/// The longest arrangement, in bars.
pub const MAX_BARS: i64 = 999;

/// One of the six length buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BarStep {
    Add4,
    Add,
    Double,
    Halve,
    Remove,
    Remove4,
}

impl BarStep {
    /// Top to bottom.
    pub const ALL: [BarStep; 6] = [BarStep::Add4, BarStep::Add, BarStep::Double, BarStep::Halve, BarStep::Remove, BarStep::Remove4];

    /// The button's text.
    pub fn glyph(self) -> &'static str {
        match self {
            BarStep::Add4 => "+4",
            BarStep::Add => "+1",
            BarStep::Double => "×2",
            BarStep::Halve => "/2",
            BarStep::Remove => "−1",
            BarStep::Remove4 => "−4",
        }
    }

    /// What it does, in plain words (its tooltip).
    pub fn hint(self) -> &'static str {
        match self {
            BarStep::Add4 => "add four bars, copies of the last",
            BarStep::Add => "add a bar, a copy of the last",
            BarStep::Double => "double the length, everything copied",
            BarStep::Halve => "halve the length, keep the first half",
            BarStep::Remove => "remove the last bar",
            BarStep::Remove4 => "remove the last four bars",
        }
    }

    /// Why it cannot be done at `bars` bars, or none when it can.
    pub fn refusal(self, bars: i64) -> Option<&'static str> {
        match self {
            BarStep::Add if bars >= MAX_BARS => Some("999 bars is the most"),
            BarStep::Add4 if bars + 4 > MAX_BARS => Some("four more would pass 999 bars"),
            BarStep::Double if bars * 2 > MAX_BARS => Some("doubled it would pass 999 bars"),
            BarStep::Halve if bars <= 1 => Some("one bar is the least"),
            BarStep::Halve if bars % 2 != 0 => Some("an odd number of bars does not halve"),
            BarStep::Remove if bars <= 1 => Some("one bar is the least"),
            BarStep::Remove4 if bars <= 4 => Some("one bar is the least: four would leave none"),
            _ => None,
        }
    }

    /// The bar count after it (unchecked).
    pub fn bars_after(self, bars: i64) -> i64 {
        match self {
            BarStep::Add4 => bars + 4,
            BarStep::Add => bars + 1,
            BarStep::Double => bars * 2,
            BarStep::Halve => bars / 2,
            BarStep::Remove => bars - 1,
            BarStep::Remove4 => bars - 4,
        }
    }
}

/// Where a shape starts (beats), none for an empty one.
fn start_of(s: &Shape) -> Option<f64> {
    s.bounds().map(|b| b.0)
}

/// The canvas shapes after "×2" on an arrangement `end` beats long (see [`tiled_shapes`]).
#[cfg(test)]
pub fn doubled_shapes(shapes: &[Shape], end: f64) -> Vec<Shape> {
    tiled_shapes(shapes, end, 2.0 * end)
}

/// The canvas shapes after an arrangement `end` beats long grows to `new_end`, played over and
/// over: every shape that starts in it is copied every `end` on, whole, with everything it
/// carries (its instrument, wave, envelope), while the copy starts before the new end (the last
/// one renders cut there); the copies come after the shapes, so the old ones keep their places.
/// A shape that starts at or past the end (none is shown there) moves as far as the end did, so
/// it stays past it.
pub fn tiled_shapes(shapes: &[Shape], end: f64, new_end: f64) -> Vec<Shape> {
    let inside = |s: &Shape| start_of(s).is_some_and(|t| t < end - 1e-9);
    let grow = new_end - end;
    let mut out: Vec<Shape> = shapes.iter().map(|s| if inside(s) || start_of(s).is_none() { s.clone() } else { s.shifted(grow, 0.0) }).collect();
    let mut by = end;
    while by < new_end - 1e-9 {
        let of: Vec<usize> = (0..shapes.len()).filter(|i| inside(&shapes[*i]) && start_of(&shapes[*i]).is_some_and(|t| t + by < new_end - 1e-9)).collect();
        let copies: Vec<Shape> = of.iter().map(|i| shapes[*i].shifted(by, 0.0)).collect();
        // Each pass's copies of a group are a group of their own.
        let copies = crate::model::group::renumbered(copies, &out);
        let first = out.len();
        out.extend(copies);
        // And linked to what they copy (see `model::link`).
        of.iter().enumerate().for_each(|(k, i)| crate::model::link::join(&mut out, *i, first + k));
        by += end;
    }
    out
}

/// The canvas shapes after the arrangement is cut to `end` beats ("−1", "/2"): the shapes that
/// start at or past it go (an undo brings them back); a shape that starts before it stays whole.
pub fn cut_shapes(shapes: &[Shape], end: f64) -> Vec<Shape> {
    shapes.iter().filter(|s| start_of(s).is_none_or(|t| t < end - 1e-9)).cloned().collect()
}

/// Stroke `s` in curve space with its time scaled by `k` and moved by `off` (a plain stroke:
/// its points as they are, any generator gone; handles scale with the time).
fn retimed(s: &Shape, k: f64, off: f64) -> Shape {
    let t = |p: Pt| Pt::new(p.t * k, p.d);
    let anchors = s.anchors.iter().map(|a| Anchor { at: Pt::new(a.at.t * k + off, a.at.d), h_in: a.h_in.map(t), h_out: a.h_out.map(t), note: a.note.map(|m| crate::model::shapes::NoteMark { len: m.len.map(|l| l * k), slide_in: m.slide_in.map(|l| l * k), slide_out: m.slide_out.map(|l| l * k), ..m }) }).collect();
    Shape::new(s.inst, anchors)
}

/// The matrix after the arrangement's length changes, each curve's strokes put through `f` (×2:
/// [`tiled_strokes`], /2: [`halved_strokes`]), except a curve that loops on its own cycle
/// (auto-automate's, see `matrix::Cycle`): such a row plays on its own clock, counted from the
/// arrangement's start straight on across its loop whatever the arrangement's length, so its
/// curve is left exactly as it is and sounds as it did (one longer than the arrangement plays
/// through, keeping its phase; a shorter one keeps looping, on or off the bar lines). A curve
/// read both on its own cycle and across the arrangement stays with the looping rows; the
/// others get a copy of it ("<name> copy", right after it) put through `f`.
pub fn retimed_curves(m: &Matrix, f: impl Fn(&[Shape]) -> Vec<Shape>) -> Matrix {
    let mut m = m.clone();
    let curve = |r: &Row| match r.source {
        Source::Curve { id } => Some(id),
        _ => None,
    };
    let own: Vec<u64> = m.rows.iter().filter(|r| r.cycle.is_some()).filter_map(curve).collect();
    let across = |id: u64| m.rows.iter().any(|r| r.cycle.is_none() && curve(r) == Some(id));
    let shared: Vec<u64> = m.curves.iter().map(|c| c.id).filter(|id| own.contains(id) && across(*id)).collect();
    for c in m.curves.iter_mut().filter(|c| !own.contains(&c.id)) {
        c.strokes = f(&c.strokes);
    }
    for id in shared {
        let Some(i) = m.curves.iter().position(|c| c.id == id) else { continue };
        let copy = m.next_id();
        let c = &m.curves[i];
        let c = Curve { id: copy, name: format!("{} copy", c.name), strokes: f(&c.strokes) };
        m.curves.insert(i + 1, c);
        for r in m.rows.iter_mut().filter(|r| r.cycle.is_none() && curve(r) == Some(id)) {
            r.source = Source::Curve { id: copy };
        }
    }
    m
}

/// A matrix curve's strokes after "×2" (see [`tiled_strokes`]).
#[cfg(test)]
pub fn doubled_strokes(strokes: &[Shape]) -> Vec<Shape> {
    tiled_strokes(strokes, 2.0)
}

/// A matrix curve's strokes after the arrangement grows `times` as long (more than 1), played
/// over and over. A curve spans one pass of the arrangement (`t` 0…1), so the new pass holds it
/// `times` over: squeezed into each old length, the last cut where the pass ends. Where the
/// curve starts later than the pass (it holds its first value until its first stroke), a flat
/// stroke at that value fills each seam, as the wrap did before. At any speed the row then
/// plays as it did. Strokes that start past the pass (never heard) go.
pub fn tiled_strokes(strokes: &[Shape], times: f64) -> Vec<Shape> {
    let kept: Vec<&Shape> = strokes.iter().filter(|s| start_of(s).is_some_and(|t| t < 1.0)).collect();
    if kept.is_empty() || times <= 1.0 {
        return kept.into_iter().cloned().collect();
    }
    let all: Vec<Shape> = kept.iter().map(|s| (*s).clone()).collect();
    let curve = Strokes::new(&all);
    let first = kept.iter().filter_map(|s| start_of(s)).fold(f64::INFINITY, f64::min);
    let (head, tail) = (value_at(&curve, 0.0), value_at(&curve, 1.0));
    let r = 1.0 / times;
    let hold = match (head, tail) {
        (Some(v), Some(end)) if first > 1e-9 && (v - end).abs() > 1e-9 => Some(v),
        _ => None,
    };
    let mut out: Vec<Shape> = kept.iter().map(|s| retimed(s, r, 0.0)).collect();
    let mut k = 1.0;
    while k * r < 1.0 - 1e-9 {
        let off = k * r;
        if let Some(v) = hold {
            let pts = [Anchor::corner(Pt::new(off, v)), Anchor::corner(Pt::new((off + first * r).min(1.0), v))];
            out.push(Shape::new(kept[0].inst, pts.to_vec()));
        }
        out.extend(kept.iter().filter(|s| start_of(s).is_some_and(|t| t * r + off < 1.0 - 1e-9)).map(|s| retimed(s, r, off)));
        k += 1.0;
    }
    out
}

/// Strokes whose time is `k` as long.
pub fn scaled_strokes(strokes: &[Shape], k: f64) -> Vec<Shape> {
    strokes.iter().map(|s| retimed(s, k, 0.0)).collect()
}

/// A matrix curve's strokes after the arrangement goes from `old` to `new` long, each point where
/// it was in time: longer, the curve holds its end there; shorter, what lies past the end goes.
pub fn kept_strokes(strokes: &[Shape], old: f64, new: f64) -> Vec<Shape> {
    if old <= 0.0 || new <= 0.0 || (old - new).abs() < 1e-9 {
        return strokes.to_vec();
    }
    let all: Vec<Shape> = scaled_strokes(strokes, old / new);
    if new > old { all } else { crate::model::curve_span::clear(&all, 1.0 + 1e-9, f64::INFINITY).into_iter().filter(|s| start_of(s).is_some_and(|t| t < 1.0)).collect() }
}

/// [`kept_strokes`], a `bar` longer (+1), with the last bar played again in the new one.
pub fn grown_strokes(strokes: &[Shape], old: f64, new: f64, bar: f64) -> Vec<Shape> {
    let out = kept_strokes(strokes, old, new);
    let last = crate::model::curve_span::copy(&out, (old - bar).max(0.0) / new, old / new);
    crate::model::curve_span::laid(&out, &last, old / new, bar.min(old) / new).unwrap_or(out)
}

/// A matrix curve's strokes after "/2": its first half spans the pass (stretched twice as
/// long); strokes that start in its second half go, as the arrangement's do.
pub fn halved_strokes(strokes: &[Shape]) -> Vec<Shape> {
    strokes.iter().filter(|s| start_of(s).is_some_and(|t| t < 0.5)).map(|s| retimed(s, 2.0, 0.0)).collect()
}

/// A track's rendered-note details after "×2" on an arrangement `end` ticks long.
#[cfg(test)]
pub fn doubled_details(details: &[Detail], end: i64) -> Vec<Detail> {
    tiled_details(details, end, 2 * end)
}

/// A track's rendered-note details after an arrangement `end` ticks long grows to `new_end`:
/// those on notes that start in it are copied every `end` on, onto the copied shapes' notes.
pub fn tiled_details(details: &[Detail], end: i64, new_end: i64) -> Vec<Detail> {
    let mut out = details.to_vec();
    let mut by = end;
    while by < new_end {
        for d in details.iter().filter(|d| d.at().start < end && d.at().start + by < new_end) {
            let (mut at, mut key) = (d.at(), d.key());
            at.start += by;
            key.start += by;
            out.push(Detail::new(at, key, d.velocity()));
        }
        by += end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::matrix::curve_signal;
    use crate::model::notes::NoteKey;

    fn line(inst: usize, pts: &[(f64, f64)]) -> Shape {
        Shape::new(inst, pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect())
    }

    #[test]
    fn steps_refuse_at_their_limits() {
        assert_eq!(BarStep::Remove.refusal(1), Some("one bar is the least"));
        assert_eq!(BarStep::Halve.refusal(1), Some("one bar is the least"));
        assert!(BarStep::Halve.refusal(7).is_some(), "odd counts do not halve");
        assert_eq!(BarStep::Halve.refusal(8), None);
        assert_eq!(BarStep::Double.refusal(499), None);
        assert!(BarStep::Double.refusal(500).is_some());
        assert!(BarStep::Add.refusal(MAX_BARS).is_some());
        assert_eq!(BarStep::Add4.refusal(MAX_BARS - 4), None);
        assert!(BarStep::Add4.refusal(MAX_BARS - 3).is_some(), "four more would pass the most");
        assert!(BarStep::Remove4.refusal(4).is_some() && BarStep::Remove4.refusal(1).is_some(), "four or fewer: none would be left");
        assert_eq!(BarStep::Remove4.refusal(5), None);
        assert_eq!(BarStep::ALL.map(|s| s.bars_after(8)), [12, 9, 16, 4, 7, 4]);
        assert_eq!(BarStep::ALL.map(BarStep::glyph), ["+4", "+1", "×2", "/2", "−1", "−4"]);
    }

    #[test]
    fn shapes_double_cut_and_come_back() {
        let a = line(0, &[(0.0, 1.0), (3.0, 2.0)]);
        let b = line(1, &[(4.0, 0.0), (7.5, 3.0)]);
        let late = line(0, &[(9.0, 0.0), (10.0, 1.0)]);
        let d = doubled_shapes(&[a.clone(), b.clone(), late.clone()], 8.0);
        assert_eq!(d, vec![a.clone(), b.clone(), late.shifted(8.0, 0.0), a.shifted(8.0, 0.0), b.shifted(8.0, 0.0)]);
        assert_eq!(cut_shapes(&doubled_shapes(&[a.clone(), b.clone()], 8.0), 8.0), vec![a, b]);
    }

    #[test]
    fn a_doubled_curve_plays_twice_and_halves_back() {
        // Starts late (holds 0.2 first) and ends high: the wrap jumps back to 0.2.
        let c = vec![line(0, &[(0.25, 0.2), (0.75, 0.9)])];
        let d = doubled_strokes(&c);
        let (one, two) = (curve_signal(&c, 512), curve_signal(&d, 1024));
        for k in 0..1024 {
            assert!((two[k] - one[k % 512]).abs() < 0.01, "point {k}: {} vs {}", two[k], one[k % 512]);
        }
        assert_eq!(halved_strokes(&d), c, "×2 then /2 is the curve again");
        assert!(doubled_strokes(&[line(0, &[(1.2, 0.5), (1.4, 0.5)])]).is_empty(), "past the pass: never heard, gone");
    }

    #[test]
    fn tiling_repeats_into_any_length_and_cuts_at_its_end() {
        let a = line(0, &[(0.0, 1.0), (3.0, 2.0)]);
        let b = line(1, &[(4.5, 0.0), (7.5, 3.0)]);
        // 8 beats to 20: two more whole copies of `a`, and of `b` only those starting before 20.
        let t = tiled_shapes(&[a.clone(), b.clone()], 8.0, 20.0);
        let starts: Vec<f64> = t.iter().map(|s| s.bounds().unwrap().0).collect();
        assert_eq!(starts, vec![0.0, 4.5, 8.0, 12.5, 16.0]);
        // A curve three times over plays as it did, each pass.
        let c = vec![line(0, &[(0.25, 0.2), (0.75, 0.9)])];
        let (one, three) = (curve_signal(&c, 300), curve_signal(&tiled_strokes(&c, 3.0), 900));
        assert!((0..900).all(|k| (three[k] - one[k % 300]).abs() < 0.01));
        // One and a half times: the second copy's first half only.
        let half = curve_signal(&tiled_strokes(&c, 1.5), 450);
        assert!((0..450).all(|k| (half[k] - one[k % 300]).abs() < 0.01));
    }

    /// A curve on its own cycle (auto-automate's) is left as it is by ×2 and /2; one read across
    /// the arrangement is tiled or halved; one read both ways stays with the looping row and the
    /// other row gets a copy.
    #[test]
    fn looping_curves_are_left_as_they_are() {
        use crate::model::matrix::{Cycle, Target, What};
        let t = Target { track: 1, what: What::Volume };
        let mut m = Matrix::default();
        let (looped, across, both) = (m.add_curve(), m.add_curve(), m.add_curve());
        for c in &mut m.curves {
            c.strokes = vec![line(0, &[(0.0, 0.1), (1.0, 0.9)])];
        }
        let loop_row = |m: &mut Matrix, id: u64| {
            let r = m.add_row(Source::Curve { id }, vec![t.clone()]).unwrap();
            m.row_mut(r).unwrap().cycle = Some(Cycle { beats: 16.0, at: 0.0 });
        };
        loop_row(&mut m, looped);
        loop_row(&mut m, both);
        m.add_row(Source::Curve { id: across }, vec![t.clone()]).unwrap();
        let plain = m.add_row(Source::Curve { id: both }, vec![t.clone()]).unwrap();
        let strokes = |m: &Matrix, id: u64| m.curve(id).unwrap().strokes.clone();
        let one = strokes(&m, looped);
        let ops =
            [(retimed_curves(&m, |s| tiled_strokes(s, 2.0)), tiled_strokes(&one, 2.0)), (retimed_curves(&m, halved_strokes), halved_strokes(&one))];
        for (d, f) in ops {
            assert_eq!(strokes(&d, looped), one, "a loop as it was");
            assert_eq!(strokes(&d, both), one, "a loop as it was, though shared");
            assert_eq!(strokes(&d, across), f, "across the arrangement: tiled or halved");
            let Source::Curve { id } = d.rows.iter().find(|r| r.id == plain).unwrap().source else { panic!() };
            assert!(id != both && strokes(&d, id) == f, "the other row reads a copy");
            assert_eq!(d.curve(id).unwrap().name, format!("{} copy", m.curve(both).unwrap().name));
            assert_eq!(d.curves.len(), 4);
        }
        // Nothing looping: as before, every curve tiled.
        let mut plain_only = m.clone();
        plain_only.rows.retain(|r| r.cycle.is_none());
        let d = retimed_curves(&plain_only, |s| tiled_strokes(s, 2.0));
        assert!(d.curves.iter().all(|c| c.strokes == tiled_strokes(&one, 2.0)) && d.curves.len() == 3);
    }

    #[test]
    fn details_follow_the_copies() {
        let at = NoteKey { pitch: 60, start: 0, length: 120 };
        let key = NoteKey { pitch: 60, start: 10, length: 100 };
        let d = doubled_details(&[Detail::new(at, key, 90)], 3840);
        assert_eq!(d.len(), 2);
        assert_eq!((d[1].at().start, d[1].key().start, d[1].velocity()), (3840, 3850, 90));
    }
}
