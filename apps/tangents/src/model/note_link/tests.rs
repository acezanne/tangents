use super::*;

const BAR: i64 = 3840;

fn n(lane: u8, start: i64) -> Note {
    Note { lane, start, len: 240, vel: 100, var: 0 }
}

fn score(notes: &[Note]) -> Score {
    Score { total: 4 * BAR, bar: BAR, tracks: BTreeMap::from([(1, Track { top: 127, notes: notes.to_vec() })]) }
}

fn sorted(s: &Score) -> Vec<Note> {
    let mut v = s.tracks[&1].notes.clone();
    v.sort_unstable_by_key(|n| (n.start, n.lane));
    v
}

/// Bar 1's two notes in bars 2 and 3 too, linked whole.
fn bars(pen: bool) -> (Vec<Group>, Score) {
    let s = score(&[n(0, 0), n(7, 960), n(0, BAR), n(7, BAR + 960), n(0, 2 * BAR), n(7, 2 * BAR + 960)]);
    let one = score(&[n(0, 0), n(7, 960)]);
    let mut l = Vec::new();
    lay(&mut l, &one, 1, 1, (0, BAR), BAR);
    lay(&mut l, &one, 1, 1, (0, BAR), 2 * BAR);
    rebind(&mut l, &s);
    assert_eq!((l.len(), l[0].copies.len(), l[0].whole), (1, 3, Some(BAR)));
    l[0].pen = pen;
    (l, s)
}

/// An edit: `gone` away, `new` there. What the tracks have after it.
fn edit(l: &mut Vec<Group>, s: &Score, gone: &[Note], new: &[Note]) -> Score {
    let mut now = s.clone();
    let t = &mut now.tracks.get_mut(&1).unwrap().notes;
    t.retain(|x| !gone.contains(x));
    t.extend(new);
    let out = follow(l, s, &now);
    let after = changed(&now, &out);
    let cl = claims(l, &after);
    assert!(cl.missing.is_empty(), "every bit is there: {:?}", cl.missing);
    after
}

#[test]
fn with_the_pen_every_edit_is_everywhere() {
    let (mut l, s) = bars(true);
    // Added, moved, resized and louder, deleted: in any copy.
    let s = edit(&mut l, &s, &[], &[n(3, BAR + 480)]);
    assert_eq!(sorted(&s).iter().filter(|x| x.lane == 3).map(|x| x.start).collect::<Vec<_>>(), [480, BAR + 480, 2 * BAR + 480]);
    let s = edit(&mut l, &s, &[n(3, 480)], &[n(4, 720)]);
    assert_eq!(sorted(&s).iter().filter(|x| x.lane == 4).map(|x| x.start).collect::<Vec<_>>(), [720, BAR + 720, 2 * BAR + 720]);
    let s = edit(&mut l, &s, &[n(4, 2 * BAR + 720)], &[Note { len: 960, vel: 30, ..n(4, 2 * BAR + 720) }]);
    assert_eq!(sorted(&s).iter().filter(|x| (x.lane, x.len, x.vel) == (4, 960, 30)).count(), 3);
    let s = edit(&mut l, &s, &[n(0, BAR)], &[]);
    assert_eq!(s.tracks[&1].notes.iter().filter(|x| x.lane == 0).count(), 0);
    assert!(l[0].copies.iter().all(|c| c.over.is_empty()));
}

#[test]
fn without_the_pen_a_copy_differs_and_stays_so_through_a_later_edit_with_it() {
    let (mut l, s) = bars(false);
    // Bar 2: a note added, one moved; bar 3: one deleted.
    let s = edit(&mut l, &s, &[], &[n(5, BAR + 480)]);
    let s = edit(&mut l, &s, &[n(7, BAR + 960)], &[n(7, BAR + 1200)]);
    let s = edit(&mut l, &s, &[n(0, 2 * BAR)], &[]);
    let of = |l: &[Group], s: &Score| shown(l, s, 1);
    let v = of(&l, &s);
    assert!(v[0].added.is_empty() && v[0].differs.is_empty() && v[0].gone.is_empty());
    assert_eq!((&v[1].added[..], &v[1].differs[..], v[1].gone.len()), (&[n(5, BAR + 480)][..], &[n(7, BAR + 1200)][..], 0));
    assert_eq!(v[2].gone, [n(0, 2 * BAR)]);
    // With the pen: both pattern notes changed in bar 1, and one more.
    l[0].pen = true;
    let s = edit(&mut l, &s, &[n(0, 0), n(7, 960)], &[n(0, 240), n(8, 960)]);
    let s = edit(&mut l, &s, &[], &[n(9, 0)]);
    let want = [n(9, 0), n(0, 240), n(8, 960), n(9, BAR), n(0, BAR + 240), n(5, BAR + 480), n(7, BAR + 1200), n(9, 2 * BAR), n(8, 2 * BAR + 960)];
    assert_eq!(sorted(&s), want);
    assert_eq!(of(&l, &s)[2].gone, [n(0, 2 * BAR + 240)], "where the pattern has it now");
    // The pattern's note deleted: the changed one stays, the track's own now.
    let s = edit(&mut l, &s, &[n(8, 960)], &[]);
    assert!(s.tracks[&1].notes.contains(&n(7, BAR + 1200)) && !s.tracks[&1].notes.iter().any(|x| x.lane == 8));
    assert_eq!(of(&l, &s)[1].added.len(), 2);
}

#[test]
fn a_deleted_note_drawn_again_or_put_back_is_the_patterns() {
    let (mut l, s) = bars(false);
    let s = edit(&mut l, &s, &[n(0, BAR)], &[]);
    let s = edit(&mut l, &s, &[], &[n(0, BAR)]);
    assert!(l[0].copies[1].over.is_empty());
    let s = edit(&mut l, &s, &[n(7, 960)], &[Note { vel: 20, ..n(7, 960) }]);
    assert_eq!(shown(&l, &s, 1)[0].differs.len(), 1);
    let _ = edit(&mut l, &s, &[Note { vel: 20, ..n(7, 960) }], &[n(7, 960)]);
    assert!(l[0].copies[0].over.is_empty());
}

#[test]
fn a_note_already_there_becomes_that_copys_own_change() {
    let (mut l, s) = bars(false);
    let quiet = Note { vel: 10, ..n(5, BAR) };
    let s = edit(&mut l, &s, &[], &[quiet]);
    l[0].pen = true;
    let s = edit(&mut l, &s, &[], &[n(5, 0)]);
    assert_eq!(sorted(&s).iter().filter(|x| x.lane == 5).copied().collect::<Vec<_>>(), [n(5, 0), quiet, n(5, 2 * BAR)]);
    assert_eq!(shown(&l, &s, 1)[1].differs, [quiet]);
}

#[test]
fn the_same_edit_in_two_copies_is_made_once() {
    let (mut l, s) = bars(true);
    let s = edit(&mut l, &s, &[n(0, 0), n(0, BAR)], &[n(0, 240), n(0, BAR + 240)]);
    assert_eq!(sorted(&s).iter().filter(|x| x.lane == 0).map(|x| x.start).collect::<Vec<_>>(), [240, BAR + 240, 2 * BAR + 240]);
    assert!(l[0].copies.iter().all(|c| c.over.is_empty()));
}

#[test]
fn a_note_moved_to_another_bar_is_gone_here_and_the_tracks_own_there() {
    let (mut l, s) = bars(false);
    let s = edit(&mut l, &s, &[n(7, 960)], &[n(7, BAR + 480)]);
    let v = shown(&l, &s, 1);
    assert_eq!((&v[0].gone[..], &v[1].added[..]), (&[n(7, 960)][..], &[n(7, BAR + 480)][..]));
}

fn picked() -> (Vec<Group>, Score) {
    let s = score(&[n(60, 0), n(64, 240), n(40, 0), n(60, BAR), n(64, BAR + 240)]);
    let mut l = Vec::new();
    assert!(copied(&mut l, &s, (1, &[n(60, 0), n(64, 240)]), 1, BAR, 0));
    rebind(&mut l, &s);
    assert_eq!((l.len(), l[0].bits.len(), l[0].whole), (1, 2, None));
    (l, s)
}

#[test]
fn a_selections_copy_copied_joins_moved_whole_moves_and_deleted_is_gone() {
    let (mut l, mut s) = picked();
    s.tracks.get_mut(&1).unwrap().notes.extend([n(60, 2 * BAR), n(64, 2 * BAR + 240)]);
    assert!(copied(&mut l, &s, (1, &[n(60, BAR), n(64, BAR + 240)]), 1, BAR, 0));
    rebind(&mut l, &s);
    assert_eq!((l.len(), l[0].copies.len()), (1, 3));
    // Picked out of a copy: linked once.
    assert!(!copied(&mut l, &s, (1, &[n(60, BAR)]), 1, 480, 0));
    // The whole copy moved: nothing of it differs.
    let s = edit(&mut l, &s, &[n(60, BAR), n(64, BAR + 240)], &[n(62, BAR + 480), n(66, BAR + 720)]);
    assert!(l[0].copies.iter().all(|c| c.over.is_empty()));
    assert_eq!((l[0].copies[1].start, l[0].copies[1].up), (BAR + 480, 2));
    // With the pen, a change reaches it where it is.
    l[0].pen = true;
    let s = edit(&mut l, &s, &[n(64, 240)], &[n(65, 240)]);
    assert!(s.tracks[&1].notes.contains(&n(67, BAR + 720)));
    // One copy deleted: the others stay, pen or not.
    let s = edit(&mut l, &s, &[n(60, 0), n(65, 240)], &[]);
    assert_eq!((l[0].copies.len(), s.tracks[&1].notes.len()), (2, 5));
    let _ = edit(&mut l, &s, &[n(60, 2 * BAR), n(65, 2 * BAR + 240)], &[]);
    assert!(l.is_empty(), "one left is none");
}

#[test]
fn bars_split_where_only_some_of_them_are_laid_again_or_cut() {
    let two = score(&[n(0, 0), n(1, BAR)]);
    let mut l = Vec::new();
    lay(&mut l, &two, 1, 1, (0, 2 * BAR), 2 * BAR);
    let mut s = score(&[n(0, 0), n(1, BAR), n(0, 2 * BAR), n(1, 3 * BAR)]);
    rebind(&mut l, &s);
    assert_eq!((l.len(), l[0].whole), (1, Some(2 * BAR)));
    // "+": the last bar.
    let was = s.clone();
    s.total = 5 * BAR;
    s.tracks.get_mut(&1).unwrap().notes.push(n(1, 4 * BAR));
    lay(&mut l, &was, 1, 1, (3 * BAR, 4 * BAR), BAR);
    rebind(&mut l, &s);
    assert_eq!(l.iter().map(|g| (g.whole, g.copies.len())).collect::<Vec<_>>(), [(Some(BAR), 2), (Some(BAR), 3)]);
    assert!(l.iter().flat_map(|g| &g.copies).all(|c| c.over.is_empty()));
    // Cut to three bars: only what is left.
    let was = s.clone();
    s.total = 3 * BAR;
    s.tracks.get_mut(&1).unwrap().notes.retain(|n| n.start < 3 * BAR);
    assert!(follow(&mut l, &was, &s).is_empty());
    assert_eq!(l.iter().map(|g| g.copies.iter().map(|c| c.start).collect::<Vec<_>>()).collect::<Vec<_>>(), [[0, 2 * BAR]]);
}

#[test]
fn a_turned_arrangement_keeps_its_links() {
    let (mut l, s) = bars(false);
    turn(&mut l, BAR + 480, s.total);
    let mut t = s.clone();
    for n in &mut t.tracks.get_mut(&1).unwrap().notes {
        n.start = (n.start - BAR - 480).rem_euclid(s.total);
    }
    rebind(&mut l, &t);
    assert_eq!(l.len(), 2, "the bar cut in two is so everywhere");
    assert!(l.iter().all(|g| g.copies.len() == 3 && g.copies.iter().all(|c| c.over.is_empty())));
}

#[test]
fn a_fill_bar_for_bar_links_the_bars_and_the_next_lanes_fill_joins_them() {
    let lane = |l: u8| (0..4).map(|b| n(l, b * BAR)).collect::<Vec<_>>();
    let s = score(&lane(0));
    let shifts = [BAR, 2 * BAR, 3 * BAR];
    let mut l = Vec::new();
    assert!(filled(&mut l, &s, (1, &[n(0, 0)]), &shifts));
    rebind(&mut l, &s);
    let s = score(&[lane(0), lane(7)].concat());
    assert!(filled(&mut l, &s, (1, &[n(7, 0)]), &shifts));
    rebind(&mut l, &s);
    assert_eq!((l.len(), l[0].bits.len(), l[0].copies.len()), (1, 2, 4));
    assert!(l[0].copies.iter().all(|c| c.over.is_empty()));
    assert!(!filled(&mut l, &s, (1, &[n(0, 0)]), &[240]), "within the bar: not linked");
}

#[test]
fn links_read_back_as_they_were() {
    let (mut l, s) = bars(true);
    l[0].pen = false;
    let _ = edit(&mut l, &s, &[n(0, BAR), n(7, 960)], &[n(1, 960)]);
    let json = serde_json::to_string(&l).unwrap();
    assert_eq!(serde_json::from_str::<Vec<Group>>(&json).unwrap(), l);
}

#[test]
fn only_the_selections_links_are_the_ones_to_find() {
    let of = |group: u64, copy: usize, from: i64, to: i64, lanes: Option<(u8, u8)>| Shown { group, copy, from, to, lanes, pen: false, differs: Vec::new(), gone: Vec::new(), added: Vec::new() };
    // Whole bars linked (1), a selection in them linked (2), a selection beside them (3).
    let s = [of(1, 0, 0, 960, None), of(1, 1, 960, 1920, None), of(2, 0, 0, 240, Some((3, 4))), of(2, 1, 480, 720, Some((3, 4))), of(3, 0, 1920, 2160, Some((3, 3))), of(3, 1, 2400, 2640, Some((3, 3)))];
    assert!(found(&s, &[]).is_empty(), "nothing selected: none");
    assert_eq!(found(&s, &[(3, 500)]), [1, 2], "those the selection is in");
    assert_eq!(found(&s, &[(7, 500)]), [1], "another lane is not in the second");
    assert!(found(&s, &[(3, 3000)]).is_empty(), "a selection in no copy");
}
