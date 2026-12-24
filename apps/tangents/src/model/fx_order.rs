//! An effect chain put in another order, pure and unit tested (see `app::fx_order` for the
//! app and `ui::fx_chain` for the drag).
//!
//! A track's chain is its occupied insert slots, top to bottom (`slots`, ascending). A move
//! takes the effect at chain place `from` to place `to`; the effects keep the slots the chain
//! has (a gap stays a gap), they only change which effect is in which. The engine takes the
//! change as an `order` (slot k gets the insert of slot `order[k]`, see the engine's
//! `mix.insert_order`); everything that names an effect by its slot follows it through
//! [`moved_to`] (`to[old slot]`: its new slot).
//!
//! The drag: each row of the chain has its top and height on screen (folded rows are a header,
//! open ones taller). The pointer at `y` puts the dragged row before the first row whose middle
//! is below it ([`insertion`]); [`place_after`] turns that into the place it takes in the chain
//! without it.

/// The engine's `order` (length `len`) for moving the effect at chain place `from` to place
/// `to`, the chain in `slots`. None when nothing would move.
pub fn order_for_move(slots: &[usize], from: usize, to: usize, len: usize) -> Option<Vec<usize>> {
    if from >= slots.len() || to >= slots.len() || from == to || slots.iter().any(|s| *s >= len) {
        return None;
    }
    let mut list = slots.to_vec();
    let x = list.remove(from);
    list.insert(to, x);
    let mut order: Vec<usize> = (0..len).collect();
    for (at, from) in slots.iter().zip(&list) {
        if let Some(o) = order.get_mut(*at) {
            *o = *from;
        }
    }
    Some(order)
}

/// Where each old slot went (`to[old]`: new) under `order` (slot k gets old slot `order[k]`).
pub fn moved_to(order: &[usize]) -> Vec<usize> {
    let mut to: Vec<usize> = (0..order.len()).collect();
    for (k, from) in order.iter().enumerate() {
        if let Some(x) = to.get_mut(*from) {
            *x = k;
        }
    }
    to
}

/// When `new` is `old` in another order (the same things, each once; `same` says which are),
/// where each old place went; one thing may have come or gone with it. None when it is not
/// (something changed, or more came or went) or nothing moved. A thing equal to
/// the one before in its place stays.
pub fn permutation<T>(old: &[Option<T>], new: &[Option<T>], same: impl Fn(&T, &T) -> bool) -> Option<Vec<usize>> {
    if old.len() != new.len() {
        return None;
    }
    let is = |i: usize, j: usize| matches!((old.get(i), new.get(j)), (Some(Some(a)), Some(Some(b))) if same(a, b));
    let n = old.len();
    let mut to: Vec<Option<usize>> = vec![None; n];
    let mut used = vec![false; n];
    let take = |i: usize, j: usize, to: &mut Vec<Option<usize>>, used: &mut Vec<bool>| {
        if let (Some(t), Some(u)) = (to.get_mut(i), used.get_mut(j)) {
            (*t, *u) = (Some(j), true);
        }
    };
    // Their own places first, so what did not move stays.
    for i in (0..n).filter(|i| is(*i, *i)) {
        take(i, i, &mut to, &mut used);
    }
    for i in 0..n {
        if to.get(i) == Some(&None)
            && let Some(j) = (0..n).find(|j| used.get(*j) == Some(&false) && is(i, *j))
        {
            take(i, j, &mut to, &mut used);
        }
    }
    let gone = old.iter().zip(&to).filter(|(x, t)| x.is_some() && t.is_none()).count();
    let came = new.iter().zip(&used).filter(|(x, u)| x.is_some() && !**u).count();
    if gone + came > 1 {
        return None;
    }
    // The empty places take what is left, their own first.
    for i in 0..n {
        if to.get(i) == Some(&None)
            && let Some(j) = std::iter::once(i).chain(0..n).find(|j| used.get(*j) == Some(&false))
        {
            take(i, j, &mut to, &mut used);
        }
    }
    let to: Vec<usize> = to.into_iter().flatten().collect();
    (to.iter().enumerate().any(|(i, j)| i != *j)).then_some(to)
}

/// The place among `rows` (each its top and height, top to bottom) the pointer at `y` puts a
/// dragged row: before the first row whose middle is below `y` (0 ..= rows.len()).
pub fn insertion(rows: &[(f32, f32)], y: f32) -> usize {
    rows.iter().take_while(|(top, h)| top + h / 2.0 < y).count()
}

/// The chain place the row at `from` takes when let go at insertion point `ins` (see
/// [`insertion`]): the chain without it, counted again.
pub fn place_after(from: usize, ins: usize) -> usize {
    if ins > from { ins - 1 } else { ins }
}

/// Where the insertion line is drawn for insertion point `ins` among `rows`: the top of the
/// first, the bottom of the last, else half way through the gap between two.
pub fn line_y(rows: &[(f32, f32)], ins: usize) -> Option<f32> {
    let below = rows.get(ins).map(|(top, _)| *top);
    let above = ins.checked_sub(1).and_then(|i| rows.get(i)).map(|(top, h)| top + h);
    match (above, below) {
        (Some(a), Some(b)) => Some((a + b) / 2.0),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_keeps_the_chains_slots_and_its_gaps() {
        // Effects in slots 0, 2 and 5 (a, b, c); c to the top: c a b in 0, 2, 5.
        let order = order_for_move(&[0, 2, 5], 2, 0, 10).unwrap();
        assert_eq!(&order[..6], &[5, 1, 0, 3, 4, 2]);
        assert_eq!(&moved_to(&order)[..6], &[2, 1, 5, 3, 4, 0]);
        // a down one: b a c.
        let order = order_for_move(&[0, 2, 5], 0, 1, 10).unwrap();
        assert_eq!(&order[..3], &[2, 1, 0]);
        assert!(order_for_move(&[0, 2], 1, 1, 10).is_none(), "no move");
        assert!(order_for_move(&[0, 2], 2, 0, 10).is_none(), "no such place");
    }

    #[test]
    fn a_permutation_is_found_and_anything_else_is_not() {
        let p = |a: &[&'static str], b: &[&'static str]| {
            let of = |v: &[&'static str]| v.iter().map(|x| Some(*x).filter(|x| !x.is_empty())).collect::<Vec<_>>();
            permutation(&of(a), &of(b), |x, y| x == y)
        };
        assert_eq!(p(&["a", "b", ""], &["b", "a", ""]), Some(vec![1, 0, 2]));
        assert_eq!(p(&["a", "", "b"], &["b", "", "a"]), Some(vec![2, 1, 0]));
        assert_eq!(p(&["a", "b"], &["a", "b"]), None, "nothing moved");
        assert_eq!(p(&["a", "b"], &["a", "c"]), None, "one changed");
        // Two the same keep their order.
        assert_eq!(p(&["x", "x", "y"], &["y", "x", "x"]), Some(vec![2, 1, 0]));
        // One came before others, or went: the others are followed.
        assert_eq!(p(&["a", "b", ""], &["n", "a", "b"]), Some(vec![1, 2, 0]));
        assert_eq!(p(&["n", "a", "b"], &["a", "b", ""]), Some(vec![2, 0, 1]));
        assert_eq!(p(&["a", "", ""], &["a", "n", ""]), None);
        assert_eq!(p(&["x", "x", ""], &["", "x", ""]), None);
    }

    #[test]
    fn the_pointer_drops_before_the_first_row_whose_middle_is_below_it() {
        // A folded row (24 high), an open one (200), a folded one; 6 apart.
        let rows = [(0.0, 24.0), (30.0, 200.0), (236.0, 24.0)];
        assert_eq!(insertion(&rows, -5.0), 0);
        assert_eq!(insertion(&rows, 11.0), 0);
        assert_eq!(insertion(&rows, 13.0), 1);
        assert_eq!(insertion(&rows, 129.0), 1, "the open row's upper half");
        assert_eq!(insertion(&rows, 131.0), 2, "its lower half");
        assert_eq!(insertion(&rows, 249.0), 3);
        // Dragging the first: its own place and the next are no move, past the open one is.
        assert_eq!(place_after(0, insertion(&rows, 20.0)), 0);
        assert_eq!(place_after(0, insertion(&rows, 100.0)), 0);
        assert_eq!(place_after(0, insertion(&rows, 140.0)), 1);
        assert_eq!(place_after(0, insertion(&rows, 300.0)), 2);
        // Dragging the last up to the top.
        assert_eq!(place_after(2, insertion(&rows, 5.0)), 0);
        assert_eq!(line_y(&rows, 0), Some(0.0));
        assert_eq!(line_y(&rows, 1), Some(27.0));
        assert_eq!(line_y(&rows, 3), Some(260.0));
        assert_eq!(line_y(&[], 0), None);
    }
}
