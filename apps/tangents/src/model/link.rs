//! Linked copies: what is duplicated in the arrangement stays one thing in several places. The
//! original and its copies carry the same link id (`Shape::link`; 0: linked to nothing) and are
//! equal: an edit of one is an edit of all of them. Each is a whole shape of its own, so playing,
//! rendering and mixing know nothing of links.
//!
//! **Made** by the paths that duplicate ([`join`]): duplicate, the bars' "+" and "×2", duplicate
//! track, paste, autorepeat's fill. A duplicate or a paste that starts in its source's bar
//! ([`same_bar`]) is linked to nothing. A group left with one member is none
//! ([`dissolve_singles`]).
//!
//! **Kept in step** in one place: [`follow`], run on every edit's result (see
//! `Tangents::commit`) whatever tool made it. The member edited leads; every other member becomes
//! the lead as it is now, as far from it as it was before the edit. So a move moves each by the
//! same time and pitch, and a stretch, a bend, a removed note or a panel's setting is the same
//! about each member's own place. Nothing is held at the arrangement's edges, as nothing is when a
//! shape is edited by hand: what of a member lies outside is silent.
//!
//! **A member's own** (never carried over): its id, its instrument and layer (notes or a
//! modulation curve), its groups, whether it goes round the arrangement's end, the matrix's rows
//! on it, and whether it is there at all.
//!
//! Several members edited at once keep their own results where these are the same edit (the
//! selection moved or stretched together); where they differ, the first one's counts. A cut
//! (the knife) cuts every member; the pieces are linked each with its likes.
//!
//! An id is all a link is, so other kinds of material can carry one the same way.

use crate::model::matrix::Matrix;
use crate::model::shapes::{Anchor, Pt, Shape};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The next link id for `shapes` (one past the largest).
pub fn next_id(shapes: &[Shape]) -> u64 {
    shapes.iter().map(|s| s.link).max().unwrap_or(0) + 1
}

/// Shape `copy` becomes a linked copy of shape `of` (places in `shapes`).
pub fn join(shapes: &mut [Shape], of: usize, copy: usize) {
    let id = match shapes.get(of) {
        Some(s) if s.link != 0 => s.link,
        Some(_) => next_id(shapes),
        None => return,
    };
    for i in [of, copy] {
        if let Some(s) = shapes.get_mut(i) {
            s.link = id;
        }
    }
}

/// Whether two shapes start in the same bar (`bar` beats long).
pub fn same_bar(a: &Shape, b: &Shape, bar: f64) -> bool {
    let of = |s: &Shape| s.bounds().map(|x| ((x.0 + 1e-9) / bar).floor());
    of(a) == of(b)
}

/// Links with one member left are none.
pub fn dissolve_singles(shapes: &mut [Shape]) {
    let mut n: BTreeMap<u64, usize> = BTreeMap::new();
    for s in shapes.iter() {
        *n.entry(s.link).or_default() += 1;
    }
    for s in shapes.iter_mut().filter(|s| n.get(&s.link) == Some(&1)) {
        s.link = 0;
    }
}

/// Shapes brought from another project (`shapes`, each with what it was copied from there, where
/// one was laid down several times) linked among themselves, under ids none of `mine` has.
pub fn brought(shapes: &mut [Shape], from: &[usize], mine: &[Shape]) {
    let mut next = next_id(mine);
    let mut ids: HashMap<(u64, usize), u64> = HashMap::new();
    for (s, from) in shapes.iter_mut().zip(from) {
        let key = if s.link == 0 { (0, *from) } else { (s.link, 0) };
        s.link = *ids.entry(key).or_insert_with(|| {
            next += 1;
            next - 1
        });
    }
}

/// Where a shape is: its first anchor.
fn place(s: &Shape) -> Pt {
    s.anchors.first().map_or_else(Pt::default, |a| a.at)
}

/// Whether two shapes are the same in all that links carry over. (Every field is named, so a new
/// one has to be thought of here.)
fn same(a: &Shape, b: &Shape) -> bool {
    #[rustfmt::skip]
    let Shape {
        anchors, wave, env, velocity, tidy, ink, nudge_ms, tangents, block, xf, stairs, per_step, grid, euclid, free, silent,
        // Each member's own.
        inst: _, mod_curve: _, group: _, id: _, link: _, wrap: _,
    } = a;
    anchors == &b.anchors
        && wave == &b.wave
        && env == &b.env
        && velocity == &b.velocity
        && tidy == &b.tidy
        && ink == &b.ink
        && nudge_ms == &b.nudge_ms
        && tangents == &b.tangents
        && block == &b.block
        && xf == &b.xf
        && stairs == &b.stairs
        && per_step == &b.per_step
        && grid == &b.grid
        && euclid == &b.euclid
        && free == &b.free
        && silent == &b.silent
}

/// Whether two shapes show and play the same but for rounding.
pub fn near(a: &Shape, b: &Shape) -> bool {
    let pt = |p: Pt, q: Pt| (p.t - q.t).abs() < 1e-6 && (p.d - q.d).abs() < 1e-6;
    let handle = |p: Option<Pt>, q: Option<Pt>| match (p, q) {
        (Some(p), Some(q)) => pt(p, q),
        (p, q) => p.is_none() && q.is_none(),
    };
    let anchor = |x: &Anchor, y: &Anchor| pt(x.at, y.at) && handle(x.h_in, y.h_in) && handle(x.h_out, y.h_out) && x.note == y.note;
    a.anchors.len() == b.anchors.len()
        && a.anchors.iter().zip(&b.anchors).all(|(x, y)| anchor(x, y))
        && (a.velocity, &a.ink, a.nudge_ms, a.xf, a.per_step, &a.grid, a.euclid, a.free, a.silent) == (b.velocity, &b.ink, b.nudge_ms, b.xf, b.per_step, &b.grid, b.euclid, b.free, b.silent)
        && (a.wave.is_some(), a.env.is_some(), a.tidy.is_some(), a.stairs.is_some())
            == (b.wave.is_some(), b.env.is_some(), b.tidy.is_some(), b.stairs.is_some())
        && a.block.as_ref().map(|b| (b.steps, b.roll)) == b.block.as_ref().map(|b| (b.steps, b.roll))
        && a.tangents.len() == b.tangents.len()
        && a.tangents.iter().zip(&b.tangents).all(|(x, y)| (&x.settings, x.order, x.notes, &x.curve) == (&y.settings, y.order, y.notes, &y.curve))
}

/// What `lead` is, `off` from it, as shape `own`: with what is its own (see the module notes; the
/// tangents still have the lead's ids).
pub fn carried(lead: &Shape, own: &Shape, off: Pt) -> Shape {
    Shape {
        inst: own.inst,
        mod_curve: own.mod_curve,
        group: own.group.clone(),
        id: own.id,
        link: own.link,
        wrap: own.wrap,
        ..lead.shifted(off.t, off.d)
    }
}

/// Copy `own` brought to what `lead` is now, where `own` is. (As it is when it is that already.)
pub fn refreshed(lead: &Shape, own: Shape) -> Shape {
    let now = carried(lead, &own, place(&own).sub(place(lead)));
    if near(&now, &own) { own } else { now }
}

/// An edit's result `new` with the edit carried to the edited shapes' linked copies (see the
/// module notes). `old`: the shapes before it. Shapes are told by their ids; pieces of a cut
/// have the id of the shape they were. Physics tangents a copy gets are the lead's own (one
/// tangent, see `model::physics`), but on another instrument, where they get ids and rows of
/// their own in `m`.
pub fn follow(old: &[Shape], new: &mut Vec<Shape>, m: &mut Matrix) {
    if old.iter().all(|s| s.link == 0) {
        return;
    }
    let mut done: HashSet<u64> = HashSet::from([0]);
    for was in old {
        let Some(i) = new.iter().position(|s| s.id == was.id && s.link == was.link) else { continue };
        if same(was, &new[i]) || !done.insert(was.link) {
            continue;
        }
        Led { was, now: new[i].clone(), pieces: cut_loose(new, i) }.lead(old, new, m);
    }
}

/// The further pieces shape `i` was cut into (after it, with its id), each given a link of its
/// own.
fn cut_loose(new: &mut [Shape], i: usize) -> Vec<Shape> {
    let (id, mut link) = (new[i].id, next_id(new));
    let mut out = Vec::new();
    for s in new.iter_mut().skip(i + 1).filter(|s| s.id == id) {
        s.link = link;
        link += 1;
        out.push(s.clone());
    }
    out
}

/// An edited member: before, now, and the further pieces it was cut into.
struct Led<'a> {
    was: &'a Shape,
    now: Shape,
    pieces: Vec<Shape>,
}

impl Led<'_> {
    /// Brings its linked copies in `new` along.
    fn lead(&self, old: &[Shape], new: &mut Vec<Shape>, m: &mut Matrix) {
        for o in old.iter().filter(|o| o.link == self.was.link && o.id != self.was.id) {
            let Some(k) = new.iter().position(|s| s.id == o.id && s.link == o.link) else { continue };
            // Edited the same way with it: it stays as that made it.
            if !same(o, &new[k]) {
                let its: Vec<usize> = (k + 1..new.len()).filter(|j| new[*j].id == o.id).collect();
                let here = carried(&self.now, &new[k], place(&new[k]).sub(place(&self.now)));
                if near(&here, &new[k]) && its.len() == self.pieces.len() {
                    for (j, p) in its.iter().zip(&self.pieces) {
                        new[*j].link = p.link;
                    }
                    continue;
                }
                for j in its.into_iter().rev() {
                    new.remove(j);
                }
            }
            let off = place(o).sub(place(self.was));
            let mut s = carried(&self.now, &new[k], off);
            // On the lead's instrument it shares the lead's (see `model::physics`).
            if !crate::model::physics::shares(self.was, o) || !self.was.tangents.iter().zip(&o.tangents).all(|(a, b)| a.id == b.id) {
                self.own_tangents(o, &mut s, m);
            }
            let pieces: Vec<Shape> = self.pieces.iter().map(|p| Shape { link: p.link, ..carried(p, &s, off) }).collect();
            new[k] = s;
            new.extend(pieces);
        }
    }

    /// The tangents of `s`, carried from the lead, under the ids `own` had for them; one it had
    /// not gets an id and rows of its own.
    fn own_tangents(&self, own: &Shape, s: &mut Shape, m: &mut Matrix) {
        for t in &mut s.tangents {
            let at = self.was.tangents.iter().position(|x| x.id == t.id);
            t.id = match at.and_then(|k| own.tangents.get(k)) {
                Some(x) => x.id,
                None => crate::model::physics::copied(m, t.id),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: u64, link: u64, t: f64) -> Shape {
        Shape { id, link, ..Shape::new(0, vec![Anchor::corner(Pt::new(t, 0.0)), Anchor::corner(Pt::new(t + 1.0, 2.0))]) }
    }

    fn starts(v: &[Shape]) -> Vec<(f64, f64)> {
        v.iter().map(|s| (place(s).t, place(s).d)).collect()
    }

    #[test]
    fn a_copy_joins_its_originals_group_and_a_group_of_one_is_none() {
        let mut v = vec![line(1, 0, 0.0), line(2, 0, 4.0), line(3, 0, 8.0), line(4, 0, 9.0)];
        join(&mut v, 0, 1);
        join(&mut v, 1, 2);
        assert_eq!(v.iter().map(|s| s.link).collect::<Vec<_>>(), [1, 1, 1, 0]);
        v.drain(..2);
        dissolve_singles(&mut v);
        assert_eq!(v.iter().map(|s| s.link).collect::<Vec<_>>(), [0, 0]);
    }

    #[test]
    fn an_edit_is_carried_by_the_offset_there_was_and_to_nobody_else() {
        let old = vec![line(1, 1, 0.0), line(2, 1, 4.0), line(3, 0, 6.0), line(4, 2, 7.0), line(5, 2, 8.0)];
        let mut new = old.clone();
        // The first anchor alone pulled: the copy's place is told from before the edit.
        new[1].anchors[0].at = Pt::new(3.5, 1.0);
        new[1].velocity = Some(40);
        follow(&old, &mut new, &mut Matrix::default());
        assert_eq!(starts(&new), [(-0.5, 1.0), (3.5, 1.0), (6.0, 0.0), (7.0, 0.0), (8.0, 0.0)]);
        assert_eq!(new[0].anchors[1].at, Pt::new(1.0, 2.0), "the other end stays, there too");
        assert_eq!(new.iter().map(|s| s.velocity).collect::<Vec<_>>(), [Some(40), Some(40), None, None, None]);
    }

    #[test]
    fn members_moved_together_move_once_and_the_rest_follow() {
        let old = vec![line(1, 1, 0.0), line(2, 1, 4.0), line(3, 1, 8.0)];
        let mut new = vec![old[0].shifted(1.0, 2.0), old[1].shifted(1.0, 2.0), old[2].clone()];
        follow(&old, &mut new, &mut Matrix::default());
        assert_eq!(starts(&new), [(1.0, 2.0), (5.0, 2.0), (9.0, 2.0)]);
    }

    #[test]
    fn a_cut_cuts_every_member_and_links_the_pieces_with_their_likes() {
        let old = vec![line(1, 1, 0.0), Shape { inst: 3, ..line(2, 1, 4.0) }];
        let at = crate::model::cut::cut(&old[0], &[(0, 0.5)]);
        let mut new = vec![at[0].clone(), at[1].clone(), old[1].clone()];
        follow(&old, &mut new, &mut Matrix::default());
        assert_eq!(starts(&new), [(0.0, 0.0), (0.5, 1.0), (4.0, 0.0), (4.5, 1.0)]);
        assert_eq!(new.iter().map(|s| s.inst).collect::<Vec<_>>(), [0, 0, 3, 3]);
        assert!(new[0].link == new[2].link && new[1].link == new[3].link && new[0].link != new[1].link);
    }

    #[test]
    fn brought_shapes_never_join_the_projects_own() {
        let mine = [line(1, 1, 0.0), line(2, 1, 4.0)];
        let mut theirs = [line(1, 1, 0.0), line(2, 1, 1.0), line(3, 0, 2.0), line(3, 0, 10.0), line(4, 0, 3.0)];
        brought(&mut theirs, &[0, 1, 2, 2, 3], &mine);
        let l: Vec<u64> = theirs.iter().map(|s| s.link).collect();
        assert!(l.iter().all(|x| *x > 1), "{l:?}");
        assert!(l[0] == l[1] && l[2] == l[3] && l[0] != l[2] && l[4] != l[3], "{l:?}");
    }
}
