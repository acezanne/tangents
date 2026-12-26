use super::*;
use crate::app::Message;
use crate::app::roll::tests_support::app as base;
use crate::model::bars::BarStep;
use crate::ui::canvas::CanvasInput;

const S: i64 = 240;

/// `bars` bars, the drums empty, an empty piano roll track being edited.
fn app(bars: i64) -> Tangents {
    let mut a = base();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::AddRollTrack);
    let d = a.studio.drums;
    let old = a.studio.drum_hits_of(d);
    a.studio.action("setup", |s, k| s.set_bars(k, bars).and_then(|()| s.delete_drum_hits(k, d, &old))).unwrap();
    a.sync();
    a.studio.reset_history();
    a
}

fn bar(a: &Tangents) -> i64 {
    a.studio.ticks_per_bar()
}

fn note(lane: u8, start: i64) -> Note {
    Note { lane, start, len: S, vel: 100, var: 0 }
}

/// Both kinds of track: the drums, the piano roll.
fn both(a: &Tangents) -> [TrackId; 2] {
    [a.studio.drums, a.studio.synth]
}

/// `notes` put on track `t`, as one edit.
fn put(a: &mut Tangents, t: TrackId, notes: &[Note]) {
    a.note_links_base();
    a.studio.action("put", |s, k| notes.iter().try_for_each(|n| s.put_link_note(k, t, n))).unwrap();
    let _ = a.update(Message::Scrolled);
}

/// Those of track `t` at these lanes and starts deleted, as one edit.
fn delete(a: &mut Tangents, t: TrackId, places: &[(u8, i64)]) {
    select(a, t, places);
    let _ = a.update(Message::DeleteSelection);
}

fn select(a: &mut Tangents, t: TrackId, places: &[(u8, i64)]) {
    if a.studio.is_drum_track(t) {
        a.view.drum_sel = places.iter().map(|p| (usize::from(p.0), p.1)).collect();
        a.view.focus = Focus::Drums;
    } else {
        a.view.selection = a.studio.notes().into_iter().filter(|n| places.contains(&(n.pitch, n.start))).collect();
        a.view.focus = Focus::Roll;
    }
}

/// Track `t`'s notes: lane, start, in order.
fn notes(a: &Tangents, t: TrackId) -> Vec<(u8, i64)> {
    let mut v: Vec<(u8, i64)> = a.studio.link_score().tracks[&t.0].notes.iter().map(|n| (n.lane, n.start)).collect();
    v.sort_unstable_by_key(|n| (n.1, n.0));
    v
}

fn links(a: &Tangents) -> &[Group] {
    &a.projects.meta.note_links
}

/// (whole bars, how many copies) of every group.
fn made(a: &Tangents) -> Vec<(bool, usize)> {
    links(a).iter().map(|g| (g.whole.is_some(), g.copies.len())).collect()
}

fn shown(a: &Tangents, t: TrackId) -> Vec<note_link::Shown> {
    note_link::shown(links(a), &a.studio.link_score(), t.0)
}

fn press(a: &mut Tangents, s: BarStep) {
    let _ = a.update(Message::Canvas(CanvasInput::Bars(s)));
}

fn pen(a: &mut Tangents, t: TrackId) {
    let id = links(a).iter().find(|g| g.copies.iter().any(|c| c.track == t.0)).unwrap().id;
    let _ = a.update(Message::NoteLinks(t.0, LinkInput::Press(Spot::Pen(id))));
}

/// A bar of two notes on `t`, laid down in bars 2 and 3 with "+".
fn three(which: usize) -> (Tangents, TrackId) {
    let mut a = app(1);
    let t = both(&a)[which];
    put(&mut a, t, &[note(50 * which as u8, 0), note(7 + 50 * which as u8, 4 * S)]);
    press(&mut a, BarStep::Add);
    press(&mut a, BarStep::Add);
    assert_eq!(made(&a), [(true, 3)]);
    a.studio.reset_history();
    (a, t)
}

#[test]
fn growing_the_arrangement_links_whole_bars_on_both_kinds_of_track() {
    for step in [BarStep::Add, BarStep::Double, BarStep::Add4] {
        let mut a = app(1);
        for (t, l) in both(&a).into_iter().zip([0, 60]) {
            put(&mut a, t, &[note(l, 0), note(l + 3, 2 * S)]);
        }
        press(&mut a, step);
        let n = if step == BarStep::Add4 { 5 } else { 2 };
        assert_eq!(made(&a), [(true, n), (true, n)], "{step:?}");
        assert!(both(&a).iter().all(|t| shown(&a, *t).iter().all(|s| s.added.is_empty() && s.differs.is_empty() && s.gone.is_empty())));
        let _ = a.update(Message::Undo);
        assert!(links(&a).is_empty() && a.studio.bars() == 1);
        let _ = a.update(Message::Redo);
        assert_eq!(made(&a), [(true, n), (true, n)]);
    }
}

#[test]
fn duplicate_links_the_notes_picked_and_a_copys_copy_joins() {
    for which in 0..2 {
        let mut a = app(4);
        let t = both(&a)[which];
        let b = bar(&a);
        put(&mut a, t, &[note(1, 0), note(3, 2 * S), note(5, 0)]);
        select(&mut a, t, &[(1, 0), (3, 2 * S)]);
        let _ = a.update(Message::Duplicate);
        let _ = a.update(Message::Duplicate);
        assert_eq!(made(&a), [(false, 3)], "track kind {which}");
        assert_eq!(links(&a)[0].copies.iter().map(|c| c.start).collect::<Vec<_>>(), [0, b, 2 * b]);
        let _ = a.update(Message::Undo);
        assert_eq!(made(&a), [(false, 2)]);
        let _ = a.update(Message::Undo);
        assert!(links(&a).is_empty());
    }
}

#[test]
fn copy_and_paste_links_and_a_cut_copy_pasted_is_linked_still() {
    for which in 0..2 {
        let mut a = app(4);
        let t = both(&a)[which];
        let b = bar(&a);
        put(&mut a, t, &[note(1, 0), note(3, 2 * S)]);
        let paste = |a: &mut Tangents, n: i64| {
            a.player.locate(a.studio.samples_at(n * b + S));
            let _ = a.update(Message::Paste);
        };
        select(&mut a, t, &[(1, 0), (3, 2 * S)]);
        let _ = a.update(Message::Copy);
        paste(&mut a, 1);
        assert_eq!(made(&a), [(false, 2)], "track kind {which}");
        paste(&mut a, 2);
        assert_eq!(made(&a), [(false, 3)]);
        // Cut out of three, then out of two: pasted elsewhere it is a copy again.
        select(&mut a, t, &[(1, 2 * b), (3, 2 * b + 2 * S)]);
        let _ = a.update(Message::Cut);
        assert_eq!(made(&a), [(false, 2)]);
        paste(&mut a, 3);
        assert_eq!(made(&a), [(false, 3)]);
        delete(&mut a, t, &[(1, 0), (3, 2 * S)]);
        select(&mut a, t, &[(1, b), (3, b + 2 * S)]);
        let _ = a.update(Message::Cut);
        assert!(links(&a).is_empty());
        paste(&mut a, 0);
        assert_eq!(made(&a), [(false, 2)]);
        assert_eq!(notes(&a, t), [(1, 0), (3, 2 * S), (1, 3 * b), (3, 3 * b + 2 * S)]);
    }
}

#[test]
fn a_duplicated_track_is_linked_to_its_source_whole() {
    let mut a = app(2);
    for (t, l) in both(&a).into_iter().zip([0, 60]) {
        put(&mut a, t, &[note(l, 0), note(l + 3, 2 * S)]);
        let c = a.duplicate_track(t).unwrap();
        let g = links(&a).last().unwrap();
        assert_eq!((g.whole, g.copies.iter().map(|c| c.track).collect::<Vec<_>>()), (Some(2 * bar(&a)), vec![t.0, c.0]));
        let _ = a.update(Message::Scrolled);
        pen(&mut a, t);
        put(&mut a, c, &[note(l + 1, S)]);
        assert_eq!(notes(&a, t), notes(&a, c), "an edit of the copy reaches the source");
        assert_eq!(notes(&a, t).len(), 3);
    }
    assert_eq!(made(&a), [(true, 2), (true, 2)]);
}

#[test]
fn autorepeat_filling_bars_links_them() {
    let mut a = app(4);
    let [d, r] = both(&a);
    let b = bar(&a);
    for (t, l) in [(d, 0), (r, 60)] {
        let all: Vec<Note> = (0..4).map(|k| note(l, k * b)).collect();
        put(&mut a, t, &all);
        a.link_filled(t, &(1..4).map(|k| ((l, k * b), (l, 0))).collect::<Vec<_>>());
    }
    assert_eq!(made(&a), [(true, 4), (true, 4)]);
}

#[test]
fn with_the_pen_edits_are_everywhere_in_one_step() {
    for which in 0..2 {
        let (mut a, t) = three(which);
        let b = bar(&a);
        let l = 50 * which as u8;
        pen(&mut a, t);
        assert!(links(&a)[0].pen && !a.studio.engine.can_undo(), "the pen is no step");
        let before = notes(&a, t);
        let step = |a: &mut Tangents, edit: &dyn Fn(&mut Tangents)| {
            let was = notes(a, t);
            a.studio.reset_history();
            edit(a);
            let after = notes(a, t);
            let _ = a.update(Message::Undo);
            assert_eq!(notes(a, t), was);
            assert!(!a.studio.engine.can_undo(), "one step");
            assert!(links(a)[0].pen, "undo leaves the pen");
            let _ = a.update(Message::Redo);
            assert_eq!(notes(a, t), after);
        };
        step(&mut a, &|a| put(a, t, &[note(l + 2, b + S)]));
        assert_eq!(notes(&a, t).iter().filter(|n| n.0 == l + 2).map(|n| n.1).collect::<Vec<_>>(), [S, b + S, 2 * b + S]);
        step(&mut a, &|a| {
            select(a, t, &[(l + 2, S)]);
            let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 1, semitones: 0 }));
        });
        assert_eq!(notes(&a, t).iter().filter(|n| n.0 == l + 2).map(|n| n.1).collect::<Vec<_>>(), [5 * S, b + 5 * S, 2 * b + 5 * S]);
        step(&mut a, &|a| delete(a, t, &[(l + 2, 2 * b + 5 * S)]));
        assert_eq!(notes(&a, t), before);
        // Velocity too.
        step(&mut a, &|a| {
            a.note_links_base();
            let s = a.studio.link_score();
            let from = at(&s, t.0, &[(l, 0)])[0];
            a.studio
                .action("vel", |st, k| {
                    if which == 0 { st.delete_drum_hits(k, t, &[(0, 0)]) } else { st.delete_hand_notes(k, st.synth_clip, &[key(&from)]) }
                        .and_then(|()| st.put_link_note(k, t, &Note { vel: 33, ..from }))
                })
                .unwrap();
            let _ = a.update(Message::Scrolled);
        });
        assert_eq!(a.studio.link_score().tracks[&t.0].notes.iter().filter(|n| n.vel == 33).count(), 3);
    }
}

fn key(n: &Note) -> crate::model::notes::NoteKey {
    crate::model::notes::NoteKey { pitch: n.lane, start: n.start, length: n.len }
}

#[test]
fn without_the_pen_changes_are_local_and_outlive_a_later_edit_with_it() {
    for which in 0..2 {
        let (mut a, t) = three(which);
        let b = bar(&a);
        let l = 50 * which as u8;
        put(&mut a, t, &[note(l + 2, b + S)]);
        select(&mut a, t, &[(l + 7, b + 4 * S)]);
        let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 1, semitones: 0 }));
        delete(&mut a, t, &[(l, 2 * b)]);
        let v = shown(&a, t);
        assert_eq!(v.iter().map(|s| (s.added.len(), s.differs.len(), s.gone.len())).collect::<Vec<_>>(), [(0, 0, 0), (1, 1, 0), (0, 0, 1)]);
        assert_eq!(notes(&a, t), [(l, 0), (l + 7, 4 * S), (l, b), (l + 2, b + S), (l + 7, b + 8 * S), (l + 7, 2 * b + 4 * S)]);
        // They show as such (the roll scrolled to them).
        if which == 1 {
            let v = crate::model::notes::RollView { vp: a.view.vp, scroll_y: 0.0, row_h: 8.0, top: 0.0 };
            let y = v.centred_on(l, l + 7, a.lane_height(t));
            a.set_roll_view(t, (y, 8.0));
        }
        let ui = a.note_links_on(t);
        assert_eq!((ui.regions[1].added.len(), ui.regions[1].differs.len(), ui.regions[2].gone.len()), (1, 1, 1));
        // The pattern's two notes deleted and one added, with the pen, in bar 1.
        pen(&mut a, t);
        put(&mut a, t, &[note(l + 4, 2 * S)]);
        let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 0, semitones: 0 }));
        select(&mut a, t, &[(l + 7, 4 * S)]);
        let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 2, semitones: 0 }));
        let want = [
            (l, 0),
            (l + 4, 2 * S),
            (l + 7, 12 * S),
            (l, b),
            (l + 2, b + S),
            (l + 4, b + 2 * S),
            (l + 7, b + 8 * S),
            (l + 4, 2 * b + 2 * S),
            (l + 7, 2 * b + 12 * S),
        ];
        assert_eq!(notes(&a, t), want, "track kind {which}");
        // The deleted one brought back by a click on its ghost.
        let ghost = shown(&a, t)[2].gone[0];
        let _ = a.update(Message::NoteLinks(t.0, LinkInput::Back(ghost)));
        assert!(notes(&a, t).contains(&(l, 2 * b)) && shown(&a, t)[2].gone.is_empty());
        assert!(a.status.is_none(), "{:?}", a.status);
    }
}

#[test]
fn a_drag_reaches_the_copies_once_it_is_let_go() {
    let (mut a, t) = three(1);
    pen(&mut a, t);
    let b = bar(&a);
    let key = a.studio.gesture("drag");
    let from = key_at(&a, 50, 0);
    let half = crate::model::notes::NoteKey { start: S, ..from };
    a.studio.change_notes(&key, &[from], &[half]).unwrap();
    let _ = a.update(Message::Scrolled);
    assert!(notes(&a, t).contains(&(50, b)), "not yet");
    a.studio.change_notes(&key, &[half], &[crate::model::notes::NoteKey { start: 2 * S, ..from }]).unwrap();
    a.studio.end_gesture();
    let _ = a.update(Message::Scrolled);
    assert_eq!(notes(&a, t).iter().filter(|n| n.0 == 50).map(|n| n.1).collect::<Vec<_>>(), [2 * S, b + 2 * S, 2 * b + 2 * S]);
}

fn key_at(a: &Tangents, pitch: u8, start: i64) -> crate::model::notes::NoteKey {
    a.studio.notes().into_iter().find(|n| (n.pitch, n.start) == (pitch, start)).unwrap()
}

#[test]
fn the_scissors_cut_one_copy_loose_in_one_step() {
    for which in 0..2 {
        let (mut a, t) = three(which);
        let was = notes(&a, t);
        // Nothing selected: no lines, and nothing to press where the scissors would be.
        a.view.drum_sel.clear();
        a.view.selection.clear();
        let none = a.note_links_on(t);
        assert!(none.groups.is_empty() && none.regions.len() == 3, "the copies' outlines and pens stay");
        select(&mut a, t, &[was[0]]);
        let ui = a.note_links_on(t);
        assert_eq!(ui.groups.len(), 1);
        let p = ui.groups[0].stems[1].scissors.unwrap();
        let spot = ui.spot_at(p).unwrap();
        assert_eq!(none.spot_at(p), None);
        assert_eq!(spot, Spot::Cut(links(&a)[0].id, 1));
        let h = a.track_h(t);
        assert!(p.y > ui.regions[1].rect.unwrap().height && p.y < h, "in the strip under the grid");
        let _ = a.update(Message::NoteLinks(t.0, LinkInput::Hover(Some(spot))));
        let (owner, item, _) = a.tips.hover.unwrap();
        assert_eq!(a.tip_words(owner, item).as_deref(), Some("unlink"));
        let _ = a.update(Message::NoteLinks(t.0, LinkInput::Press(spot)));
        assert_eq!((made(&a), notes(&a, t)), (vec![(true, 2)], was.clone()));
        pen(&mut a, t);
        put(&mut a, t, &[note(3, 0)]);
        assert_eq!(notes(&a, t).len(), was.len() + 2, "not in the one cut loose");
        let _ = a.update(Message::Undo);
        let _ = a.update(Message::Undo);
        assert_eq!((made(&a), notes(&a, t)), (vec![(true, 3)], was));
    }
}

#[test]
fn cutting_the_arrangement_and_turning_it_keep_what_is_left_linked() {
    let (mut a, t) = three(0);
    a.make_the_one(bar(&a));
    let _ = a.update(Message::Scrolled);
    assert_eq!(made(&a), [(true, 3)]);
    assert!(shown(&a, t).iter().all(|s| s.gone.is_empty() && s.differs.is_empty()));
    press(&mut a, BarStep::Remove);
    assert_eq!(made(&a), [(true, 2)]);
    press(&mut a, BarStep::Remove);
    assert!(links(&a).is_empty() && a.link_strip_h(t) == 0.0);
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(made(&a), [(true, 3)]);
}

#[test]
fn a_removed_tracks_copies_go_and_come_back_with_it() {
    let mut a = app(2);
    let t = a.studio.drums;
    put(&mut a, t, &[note(0, 0)]);
    let _ = a.duplicate_track(t).unwrap();
    let _ = a.update(Message::Scrolled);
    assert_eq!(made(&a), [(true, 2)]);
    let _ = a.update(Message::RemoveDrumTrack);
    assert!(links(&a).is_empty(), "{:?}", links(&a));
    let _ = a.update(Message::Undo);
    assert_eq!(made(&a), [(true, 2)]);
}

#[test]
fn a_kept_offset_goes_with_a_note_the_pen_moves_in_another_copy() {
    let (mut a, t) = three(0);
    pen(&mut a, t);
    let b = bar(&a);
    a.studio.action("nudge", |s, k| s.set_hit_nudges(k, t, &[(7, b + 4 * S)], Some(12.0))).unwrap();
    let _ = a.update(Message::Scrolled);
    select(&mut a, t, &[(7, 4 * S)]);
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 1, semitones: 0 }));
    assert_eq!(a.studio.hit_nudge(t, (7, b + 8 * S)), Some(12.0));
    assert_eq!(a.studio.hit_nudge(t, (7, b + 4 * S)), None);
}

#[test]
fn links_are_saved_and_an_old_project_has_none() {
    let (mut a, t) = three(0);
    let b = bar(&a);
    delete(&mut a, t, &[(0, b)]);
    pen(&mut a, t);
    let json = serde_json::to_string(&a.projects.meta).unwrap();
    let back: crate::model::project::ProjectFile = serde_json::from_str(&json).unwrap();
    assert_eq!(back.note_links, a.projects.meta.note_links);
    assert!(back.note_links[0].pen && back.note_links[0].copies[1].over.len() == 1);
    // A file from before them.
    a.projects.meta.note_links.clear();
    let old = serde_json::to_string(&a.projects.meta).unwrap();
    assert!(!old.contains("note_links"));
    assert!(serde_json::from_str::<crate::model::project::ProjectFile>(&old).unwrap().note_links.is_empty());
}

#[test]
fn links_change_nothing_that_plays() {
    let (mut a, _) = three(0);
    let bounce = |a: &mut Tangents| {
        let path = crate::tempdir::TempFile::new("tangents-note-links", "b.wav");
        a.studio.bounce(&path).unwrap();
        crate::recording::read_wav(&path).unwrap().0
    };
    let with = bounce(&mut a);
    a.keep_links(Vec::new());
    assert!(with.iter().flatten().any(|x| x.abs() > 1e-3), "heard");
    assert!(with == bounce(&mut a));
}

#[test]
fn a_click_and_a_paint_on_the_grid_with_the_pen_reach_every_bar() {
    use crate::ui::drums::DrumInput;
    let (mut a, t) = three(0);
    let id = links(&a)[0].id;
    let on = |m: Message| Message::OnDrums(t.0, Box::new(m));
    let _ = a.update(on(Message::NoteLinks(t.0, LinkInput::Press(Spot::Pen(id)))));
    let (row_h, rows) = (a.drum_row_h_of(t), a.drum_rows(t));
    let p = |a: &Tangents, row: usize, at: i64| {
        iced::Point::new(a.view.vp.x_of(at) + 2.0, crate::model::drums::row_top_in(&rows, row, row_h).unwrap() + 4.0)
    };
    let b = bar(&a);
    let count = |a: &Tangents, l: u8| notes(a, t).iter().filter(|n| n.0 == l).count();
    // Three hits painted in bar 2.
    let (from, to) = (p(&a, 9, b), p(&a, 9, b + 2 * S));
    let _ = a.update(on(Message::Drums(DrumInput::Press { shift: false, at: from })));
    let _ = a.update(on(Message::Drums(DrumInput::Drag { at: to })));
    let _ = a.update(on(Message::Drums(DrumInput::Release)));
    assert_eq!(count(&a, 9), 9);
    // One clicked away in bar 1.
    let at = p(&a, 9, S);
    let _ = a.update(on(Message::Drums(DrumInput::Press { shift: false, at })));
    let _ = a.update(on(Message::Drums(DrumInput::Release)));
    assert_eq!(count(&a, 9), 6);
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(count(&a, 9), 0);
}

#[test]
fn a_right_click_on_a_linked_part_unlinks_it() {
    let mut a = app(1);
    for t in both(&a) {
        put(&mut a, t, &[note(1, 0)]);
    }
    a.bar_step(BarStep::Add);
    a.bar_step(BarStep::Add);
    let t = a.studio.drums;
    let x = a.view.vp.x_of(bar(&a) + S) + 2.0;
    let crate::app::context::Under::Part(id, g, c) = a.under(Some(t.0), iced::Point::new(x, 6.0)) else { panic!("a linked part") };
    let n = a.projects.meta.note_links.iter().find(|l| l.id == g).unwrap().copies.len();
    let _ = a.update(Message::NoteLinks(id, LinkInput::Press(Spot::Cut(g, c))));
    assert_eq!(a.projects.meta.note_links.iter().find(|l| l.id == g).unwrap().copies.len(), n - 1);
    assert_eq!(a.under(Some(t.0), iced::Point::new(x, 6.0)), crate::app::context::Under::Empty, "its own again");
}

#[test]
fn a_duplicate_within_the_bar_is_plain_notes() {
    for which in 0..2 {
        // One bar: a bar later does not fit, so the copies land in the same bar.
        let mut a = app(1);
        let t = both(&a)[which];
        put(&mut a, t, &[note(1, 0), note(3, S)]);
        a.studio.reset_history();
        select(&mut a, t, &[(1, 0), (3, S)]);
        let _ = a.update(Message::Duplicate);
        assert_eq!(notes(&a, t).len(), 4, "track kind {which}");
        assert!(links(&a).is_empty(), "track kind {which}");
        let _ = a.update(Message::Undo);
        assert_eq!(notes(&a, t), [(1, 0), (3, S)]);
        assert!(!a.studio.engine.can_undo(), "one step");
    }
}

#[test]
fn across_a_bar_line_only_the_notes_copied_into_another_bar_are_linked() {
    let mut a = app(3);
    let (t, b) = (a.studio.synth, bar(&a));
    put(&mut a, t, &[note(60, 0), note(62, b - S)]);
    a.link_copied(t, &[(60, 0), (62, b - S)], t, S);
    assert!(links(&a).is_empty(), "nothing is there yet to link");
    put(&mut a, t, &[note(60, S), note(62, b)]);
    a.link_copied(t, &[(60, 0), (62, b - S)], t, S);
    assert_eq!(made(&a), [(false, 2)]);
    assert_eq!(links(&a)[0].bits.values().map(|x| x.lane).collect::<Vec<_>>(), [62]);
}

#[test]
fn a_paste_beside_the_moved_original_in_its_bar_is_plain_notes() {
    for (which, linked) in [(0, false), (0, true), (1, false), (1, true)] {
        let mut a = app(4);
        let t = both(&a)[which];
        let b = bar(&a);
        let l = [1, 60][which];
        put(&mut a, t, &[note(l, 0)]);
        select(&mut a, t, &[(l, 0)]);
        if linked {
            let _ = a.update(Message::Duplicate);
        }
        let at = if linked { b } else { 0 };
        select(&mut a, t, &[(l, at)]);
        let _ = a.update(Message::Copy);
        let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 1, semitones: 0 }));
        let before = made(&a);
        assert!(!notes(&a, t).contains(&(l, at)), "moved");
        a.player.locate(a.studio.samples_at(at + S));
        let _ = a.update(Message::Paste);
        assert!(notes(&a, t).contains(&(l, at)), "pasted");
        assert_eq!(made(&a), before, "track kind {which}, linked {linked}");
    }
}
