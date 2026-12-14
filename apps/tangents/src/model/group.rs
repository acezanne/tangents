//! Groups of canvas shapes: an editing unit only. A group may hold shapes of several
//! instruments, modulation curves and block chords; being in one changes nothing about what a
//! shape plays.
//!
//! Each shape keeps its own path of groups (`Shape::group`), outermost first, so groups nest: a
//! selection holding a group grouped again puts a new id in front of the inner one, at the
//! level being edited. The path lives on the shapes themselves, so deleting, undoing, saving and
//! loading need nothing else; an older file has no paths. A group left with one shape is gone
//! ([`dissolve_singles`]).
//!
//! "Level" is how deep the editing is: 0 normally, deeper while inside a group (isolation, see
//! `app::groups`): there the inside's path is `iso`, and its members' units are their groups one
//! level further in.

use crate::model::shapes::Shape;
use std::collections::{BTreeMap, HashMap};

/// The unit shape `s` is picked as while editing inside `iso` (none: it is outside it): its
/// group path one level past `iso`, or (alone) the empty path.
pub fn unit(s: &Shape, iso: &[u64]) -> Option<Vec<u64>> {
    if !s.group.starts_with(iso) {
        return None;
    }
    Some(s.group.get(iso.len()).map_or_else(Vec::new, |g| [iso, &[*g]].concat()))
}

/// `sel` grown to whole units (see [`unit`]): every shape of a group one is in. Shapes outside
/// `iso` stay as they are.
pub fn closure(shapes: &[Shape], sel: &[usize], iso: &[u64]) -> Vec<usize> {
    let units: Vec<Vec<u64>> = sel.iter().filter_map(|i| shapes.get(*i)).filter_map(|s| unit(s, iso)).filter(|u| !u.is_empty()).collect();
    let mut out: Vec<usize> = sel.to_vec();
    out.extend(shapes.iter().enumerate().filter(|(_, s)| units.iter().any(|u| s.group.starts_with(u))).map(|(i, _)| i));
    out.sort_unstable();
    out.dedup();
    out
}

/// The next group id for `shapes` (one past the largest).
pub fn next_id(shapes: &[Shape]) -> u64 {
    shapes.iter().flat_map(|s| s.group.iter()).max().map_or(1, |m| m + 1)
}

/// Whether `sel` is two units or more at level `iso` (so it can be grouped).
pub fn can_group(shapes: &[Shape], sel: &[usize], iso: &[u64]) -> bool {
    let mut units: Vec<(Vec<u64>, usize)> = sel.iter().filter_map(|i| shapes.get(*i).and_then(|s| unit(s, iso)).map(|u| (u, *i))).collect();
    // Shapes alone are each a unit; groups count once.
    units.sort();
    units.dedup_by(|a, b| !a.0.is_empty() && a.0 == b.0);
    units.len() >= 2
}

/// The shapes with `sel` grouped at level `iso` (a new group around their units: nested where
/// they hold groups).
pub fn grouped(shapes: &[Shape], sel: &[usize], iso: &[u64]) -> Vec<Shape> {
    let id = next_id(shapes);
    let mut out = shapes.to_vec();
    for i in sel {
        if let Some(s) = out.get_mut(*i).filter(|s| s.group.starts_with(iso)) {
            s.group.insert(iso.len(), id);
        }
    }
    out
}

/// Whether `sel` holds a group at level `iso`.
pub fn has_group(shapes: &[Shape], sel: &[usize], iso: &[u64]) -> bool {
    sel.iter().filter_map(|i| shapes.get(*i)).any(|s| s.group.starts_with(iso) && s.group.len() > iso.len())
}

/// The shapes with the groups of `sel` at level `iso` undone, one level (groups inside them
/// stay groups).
pub fn ungrouped(shapes: &[Shape], sel: &[usize], iso: &[u64]) -> Vec<Shape> {
    let mut out = shapes.to_vec();
    for i in sel {
        if let Some(s) = out.get_mut(*i).filter(|s| s.group.starts_with(iso) && s.group.len() > iso.len()) {
            s.group.remove(iso.len());
        }
    }
    out
}

/// The shapes with `sel` taken out of their groups below level `iso` (back to that level).
pub fn removed(shapes: &[Shape], sel: &[usize], iso: &[u64]) -> Vec<Shape> {
    let mut out = shapes.to_vec();
    for i in sel {
        if let Some(s) = out.get_mut(*i).filter(|s| s.group.starts_with(iso)) {
            s.group.truncate(iso.len());
        }
    }
    out
}

/// Every group with one shape left (or with no more shapes than one group inside it) gone
/// from its shapes' paths.
pub fn dissolve_singles(shapes: &mut [Shape]) {
    loop {
        // Per group: its members' next levels (a lone shape counts as its own).
        let mut inside: BTreeMap<u64, Vec<Option<u64>>> = BTreeMap::new();
        for (i, s) in shapes.iter().enumerate() {
            for (k, g) in s.group.iter().enumerate() {
                inside.entry(*g).or_default().push(s.group.get(k + 1).copied().or(Some(u64::MAX - i as u64)));
            }
        }
        let lone: Vec<u64> = inside
            .into_iter()
            .filter(|(_, v)| {
                let mut u = v.clone();
                u.sort_unstable();
                u.dedup();
                u.len() < 2
            })
            .map(|(g, _)| g)
            .collect();
        if lone.is_empty() {
            return;
        }
        for s in shapes.iter_mut() {
            s.group.retain(|g| !lone.contains(g));
        }
    }
}

/// Whether shape `s` plays (and drives its matrix rows): none of its groups muted, and, while
/// any group is soloed, one of its own soloed.
pub fn audible(s: &Shape, muted: &[u64], soloed: &[u64]) -> bool {
    !s.group.iter().any(|g| muted.contains(g)) && (soloed.is_empty() || s.group.iter().any(|g| soloed.contains(g)))
}

/// The shapes that play (see [`audible`]); the rest are left out.
pub fn audible_shapes(shapes: &[Shape], muted: &[u64], soloed: &[u64]) -> Vec<Shape> {
    shapes.iter().filter(|s| audible(s, muted, soloed)).cloned().collect()
}

/// Every group id in `shapes`, in the order they were made.
pub fn ids(shapes: &[Shape]) -> Vec<u64> {
    let mut v: Vec<u64> = shapes.iter().flat_map(|s| s.group.iter().copied()).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// `copies` with fresh group ids (one past those in `existing`), the same ids the same new id:
/// copies form groups of their own.
pub fn renumbered(copies: Vec<Shape>, existing: &[Shape]) -> Vec<Shape> {
    let mut next = next_id(existing).max(next_id(&copies));
    let mut map: HashMap<u64, u64> = HashMap::new();
    copies
        .into_iter()
        .map(|mut s| {
            for g in &mut s.group {
                *g = *map.entry(*g).or_insert_with(|| {
                    next += 1;
                    next - 1
                });
            }
            s
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::shapes::{Anchor, Pt};

    fn s(inst: usize, group: &[u64]) -> Shape {
        Shape { group: group.to_vec(), ..Shape::new(inst, vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(1.0, 1.0))]) }
    }

    #[test]
    fn grouping_nests_and_ungrouping_takes_off_one_level() {
        let shapes = vec![s(0, &[]), s(1, &[]), s(0, &[])];
        assert!(can_group(&shapes, &[0, 1], &[]));
        assert!(!can_group(&shapes, &[0], &[]));
        let g = grouped(&shapes, &[0, 1], &[]);
        assert_eq!((g[0].group.clone(), g[1].group.clone(), g[2].group.clone()), (vec![1], vec![1], vec![]));
        // A click on one member is the whole group.
        assert_eq!(closure(&g, &[1], &[]), vec![0, 1]);
        assert!(!can_group(&g, &[0, 1], &[]), "one unit");
        // The group and the third: nested.
        let n = grouped(&g, &[0, 1, 2], &[]);
        assert_eq!((n[0].group.clone(), n[2].group.clone()), (vec![2, 1], vec![2]));
        assert_eq!(closure(&n, &[0], &[]), vec![0, 1, 2]);
        // Inside the outer group the inner one is a unit.
        assert_eq!(closure(&n, &[0], &[2]), vec![0, 1]);
        let u = ungrouped(&n, &[0, 1, 2], &[]);
        assert_eq!(u, g, "one level");
    }

    #[test]
    fn a_group_left_with_one_shape_is_gone_and_copies_get_their_own() {
        let mut shapes = vec![s(0, &[3]), s(0, &[3]), s(0, &[5, 4]), s(0, &[5, 4])];
        shapes.remove(0);
        dissolve_singles(&mut shapes);
        assert!(shapes[0].group.is_empty());
        // Group 5 holds only group 4: one of them goes.
        assert_eq!(shapes[1].group, vec![4]);
        let copies = renumbered(shapes[1..].to_vec(), &shapes);
        assert_eq!(copies[0].group, copies[1].group);
        assert_ne!(copies[0].group, shapes[1].group);
        // Removed from a group of two: dissolved.
        let mut r = removed(&[s(0, &[7]), s(1, &[7])], &[0], &[]);
        dissolve_singles(&mut r);
        assert!(r.iter().all(|x| x.group.is_empty()));
    }
}
