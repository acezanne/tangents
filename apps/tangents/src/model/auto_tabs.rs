//! The automation tabs of a track (see `app::auto_strip`): not kept anywhere, but read off the
//! modulation matrix, whose drawn curves are what a control's recorded movement, "draw a shape"
//! and auto-automate make too. A tab is one target on the track of a row whose source is a drawn
//! curve; the rows' order is the tabs'. What a tab does alone (disabled, removed, drawn on)
//! takes its target out of a row it shares first.

use crate::model::matrix::{Curve, Link, MAX_ROWS, Matrix, Source, Target, What};
use crate::model::shapes::{Anchor, Pt, Shape};

/// A tab: the parameter, and the row that moves it (none: an old timeline lane does).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TabId {
    pub target: Target,
    pub row: Option<u64>,
}

/// The tabs of track `track` the matrix makes, in order.
pub fn tabs_of(m: &Matrix, track: u64) -> Vec<TabId> {
    let curves = m.rows.iter().filter(|r| matches!(r.source, Source::Curve { id } if m.curve(id).is_some()));
    curves.flat_map(|r| r.targets.iter().filter(|l| l.target.track == track).map(|l| TabId { target: l.target.clone(), row: Some(r.id) })).collect()
}

/// The curve row `row` reads.
pub fn curve_of(m: &Matrix, row: u64) -> Option<u64> {
    match m.rows.iter().find(|r| r.id == row)?.source {
        Source::Curve { id } => Some(id),
        _ => None,
    }
}

/// A new curve holding `strokes` on `target`, on or off, named `name`. None: the matrix is full.
pub fn add(m: &mut Matrix, target: Target, name: &str, strokes: Vec<Shape>, on: bool) -> Option<TabId> {
    if m.rows.len() >= MAX_ROWS {
        return None;
    }
    let id = m.next_id();
    m.curves.push(Curve { id, name: name.to_string(), strokes });
    let row = m.add_row(Source::Curve { id }, vec![target.clone()])?;
    m.row_mut(row)?.enabled = on;
    Some(TabId { target, row: Some(row) })
}

/// A flat stroke at `d` all the way.
pub fn flat(d: f32) -> Vec<Shape> {
    let d = f64::from(d);
    vec![Shape::new(0, vec![Anchor::corner(Pt::new(0.0, d)), Anchor::corner(Pt::new(1.0, d))])]
}

/// Splits the row of `tab` so that the links `mine` picks are alone on theirs, the order of the
/// targets kept; the row they are on now (None: no such row, or no room for the rows it takes).
fn split(m: &mut Matrix, row: u64, mine: impl Fn(&Link) -> bool) -> Option<u64> {
    let i = m.rows.iter().position(|r| r.id == row)?;
    let whole = m.rows[i].clone();
    let mut parts: Vec<(bool, Vec<Link>)> = Vec::new();
    for l in &whole.targets {
        let me = mine(l);
        match parts.last_mut().filter(|p| p.0 == me) {
            Some(p) => p.1.push(l.clone()),
            None => parts.push((me, vec![l.clone()])),
        }
    }
    if parts.len() < 2 {
        return parts.first().filter(|p| p.0).map(|_| row);
    }
    if m.rows.len() + parts.len() - 1 > MAX_ROWS {
        return None;
    }
    // The first run of the others keeps the row; every run picked is on one new row, the last's.
    let mut kept = false;
    let mut out = None;
    let mut rows = Vec::new();
    for (me, targets) in parts {
        let id = if !me && !std::mem::replace(&mut kept, true) { row } else { m.next_id() };
        if me {
            out = Some(id);
        }
        rows.push(crate::model::matrix::Row { id, targets, ..whole.clone() });
    }
    m.rows.splice(i..=i, rows);
    out
}

/// `tab` on a row and a curve nothing else reads (what it shares copied), and that curve.
/// None: no room for the row that takes.
pub fn alone(m: &mut Matrix, tab: &TabId) -> Option<(TabId, u64)> {
    let row = split(m, tab.row?, |l| l.target == tab.target)?;
    let mut curve = curve_of(m, row)?;
    if m.rows.iter().any(|r| r.id != row && r.source == (Source::Curve { id: curve })) {
        let c = m.curve(curve)?.clone();
        curve = m.next_id();
        m.curves.push(Curve { id: curve, name: format!("{} copy", c.name), ..c });
        m.row_mut(row)?.source = Source::Curve { id: curve };
    }
    Some((TabId { row: Some(row), ..tab.clone() }, curve))
}

/// Turns `tab` on or off, alone. False: no room for the row that takes.
#[cfg(test)]
pub fn enable(m: &mut Matrix, tab: &TabId, on: bool) -> bool {
    let Some(row) = tab.row.and_then(|r| split(m, r, |l| l.target == tab.target)) else { return false };
    if let Some(r) = m.row_mut(row) {
        r.enabled = on;
    }
    true
}

/// Takes `tab` away: its target, the row if it was the last, the curve if no row reads it now.
pub fn remove(m: &mut Matrix, tab: &TabId) {
    let Some(row) = tab.row else { return };
    let Some(curve) = curve_of(m, row) else { return };
    if let Some(r) = m.row_mut(row) {
        r.targets.retain(|l| l.target != tab.target);
    }
    m.rows.retain(|r| r.id != row || !r.targets.is_empty());
    if !m.rows.iter().any(|r| r.source == (Source::Curve { id: curve })) {
        m.curves.retain(|c| c.id != curve);
    }
}

/// The curves only track `track`'s tabs read, each once: one shared with another track is split
/// first (a row and a copy of the curve of its own). Rows that loop on a cycle of their own, or
/// run at another speed, are left out: their time is not the arrangement's.
pub fn own_curves(m: &mut Matrix, track: u64) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    let mut rows: Vec<u64> = tabs_of(m, track).into_iter().filter_map(|t| t.row).collect();
    rows.dedup();
    for row in rows {
        if m.rows.iter().any(|r| r.id == row && own_time(r)) {
            continue;
        }
        // Alone on its row as far as other tracks go.
        while m.rows.iter().any(|r| r.id == row && r.targets.iter().any(|l| l.target.track != track)) {
            let before = m.rows.len();
            if split(m, row, |l| l.target.track != track).is_none() || m.rows.len() == before {
                break;
            }
        }
        let mixed = |r: &crate::model::matrix::Row| own_time(r) || r.targets.iter().any(|l| l.target.track != track);
        let Some(curve) = curve_of(m, row) else { continue };
        let reads = |r: &crate::model::matrix::Row| r.source == (Source::Curve { id: curve });
        if m.rows.iter().any(|r| r.id == row && mixed(r)) {
            continue;
        }
        let shared = m.rows.iter().any(|r| reads(r) && mixed(r));
        let own = if shared {
            let Some(c) = m.curve(curve).cloned() else { continue };
            let id = m.next_id();
            m.curves.push(Curve { id, name: format!("{} copy", c.name), ..c });
            for r in m
                .rows
                .iter_mut()
                .filter(|r| r.source == (Source::Curve { id: curve }) && !own_time(r) && r.targets.iter().all(|l| l.target.track == track))
            {
                r.source = Source::Curve { id };
            }
            id
        } else {
            curve
        };
        if !out.contains(&own) {
            out.push(own);
        }
    }
    out
}

fn own_time(r: &crate::model::matrix::Row) -> bool {
    r.cycle.is_some() || r.standard().speed != 0
}

/// Track `from`'s tabs again on track `to` (its duplicate): a row and a curve of its own each,
/// off where they are off. How many had no room.
pub fn copy_track(m: &mut Matrix, from: u64, to: u64) -> usize {
    let mut left = 0;
    let mut made: Vec<(u64, u64)> = Vec::new();
    for r in m.rows.clone() {
        let Source::Curve { id } = r.source else { continue };
        let targets: Vec<Link> = r
            .targets
            .iter()
            .filter(|l| l.target.track == from)
            .map(|l| Link { target: Target { track: to, ..l.target.clone() }, ..l.clone() })
            .collect();
        let Some(c) = m.curve(id).cloned().filter(|_| !targets.is_empty()) else { continue };
        if m.rows.len() >= MAX_ROWS {
            left += 1;
            continue;
        }
        let curve = match made.iter().find(|x| x.0 == id) {
            Some(x) => x.1,
            None => {
                let new = m.next_id();
                m.curves.push(Curve { id: new, name: format!("{} copy", c.name), ..c });
                made.push((id, new));
                new
            }
        };
        let row = m.next_id();
        m.rows.push(crate::model::matrix::Row { id: row, source: Source::Curve { id: curve }, targets, ..r });
    }
    left
}

/// The numbers after the names that come more than once ("cutoff", "cutoff 2").
pub fn numbered(names: Vec<String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    names
        .into_iter()
        .map(|n| {
            seen.push(n.clone());
            match seen.iter().filter(|s| **s == n).count() {
                1 => n,
                k => format!("{n} {k}"),
            }
        })
        .collect()
}

/// Whether `what` is a parameter a strip offers (all a track has; its notes are no parameter).
pub fn offered(what: &What) -> bool {
    !matches!(what, What::Perf { .. } | What::Physics { .. } | What::Chord | What::Part | What::ChordSet { .. } | What::ShapeXf { .. } | What::Notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(track: u64, what: What) -> Target {
        Target { track, what }
    }

    #[test]
    fn tabs_are_the_rows_and_a_shared_row_is_split_in_order() {
        let mut m = Matrix::default();
        let c = m.add_curve();
        let row = m.add_row(Source::Curve { id: c }, vec![t(1, What::Volume), t(1, What::Pan), t(1, What::BendRange), t(2, What::Pan)]).unwrap();
        let names = |m: &Matrix| tabs_of(m, 1).into_iter().map(|x| x.target.what).collect::<Vec<_>>();
        let all = vec![What::Volume, What::Pan, What::BendRange];
        assert_eq!(names(&m), all);
        let second = tabs_of(&m, 1).remove(1);
        assert!(enable(&mut m, &second, false));
        assert_eq!(names(&m), all, "the order kept");
        let on: Vec<bool> = tabs_of(&m, 1).iter().map(|x| m.rows.iter().find(|r| Some(r.id) == x.row).unwrap().enabled).collect();
        assert_eq!(on, [true, false, true], "that one alone");
        assert_eq!(tabs_of(&m, 1)[0].row, Some(row));
        for x in tabs_of(&m, 1) {
            remove(&mut m, &x);
        }
        assert!(names(&m).is_empty() && m.curve(c).is_some(), "track 2 still reads the curve");
        let last = tabs_of(&m, 2).remove(0);
        remove(&mut m, &last);
        assert!(m.rows.is_empty() && m.curves.is_empty());
    }

    #[test]
    fn a_track_gets_curves_of_its_own_and_its_copy_too() {
        let mut m = Matrix::default();
        let c = m.add_curve();
        m.add_row(Source::Curve { id: c }, vec![t(1, What::Volume), t(2, What::Volume)]).unwrap();
        let own = own_curves(&mut m, 1);
        assert_eq!(own.len(), 1);
        let of = |m: &Matrix, k: u64| curve_of(m, tabs_of(m, k)[0].row.unwrap()).unwrap();
        assert_eq!(of(&m, 1), own[0]);
        assert_ne!(of(&m, 1), of(&m, 2));
        let first = tabs_of(&m, 1).remove(0);
        enable(&mut m, &first, false);
        assert_eq!(copy_track(&mut m, 1, 7), 0);
        let copy = tabs_of(&m, 7);
        assert_eq!(copy.len(), 1);
        assert!(!m.rows.iter().find(|r| Some(r.id) == copy[0].row).unwrap().enabled, "off as its source");
        assert_ne!(of(&m, 7), of(&m, 1));
    }

    #[test]
    fn names_that_repeat_are_numbered() {
        let n = numbered(["cutoff", "pan", "cutoff"].map(String::from).to_vec());
        assert_eq!(n, ["cutoff", "pan", "cutoff 2"]);
    }
}
