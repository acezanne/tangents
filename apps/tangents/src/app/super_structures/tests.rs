use super::*;
use crate::app::piano_room::RoomMsg;
use crate::app::scoped::Scoped;
use crate::app::super_matrix::tests::{drag, open, open_in_room, send, triad, undos};
use crate::model::project::{ProjectFile, Store};
use std::time::Instant;

fn tell(a: &mut Tangents, m: StructureMsg) {
    send(a, SuperMsg::Structure(m));
}

const ROW1: PartRef = PartRef::Row(1);
const ROW2: PartRef = PartRef::Row(2);

/// Row 1: C and F, a bar each; row 2: A minor, a bar.
fn rows(a: &mut Tangents) {
    drag(a, From::Cell(triad(0, false)), Over::Row(1, 0));
    drag(a, From::Cell(triad(5, false)), Over::Row(1, 1));
    send(a, SuperMsg::AddRow);
    drag(a, From::Cell(triad(9, true)), Over::Row(2, 0));
}

/// Structure 1 of those parts.
fn structure(a: &mut Tangents, parts: &[PartRef]) {
    tell(a, StructureMsg::Add);
    for p in parts {
        tell(a, StructureMsg::Put(1, *p));
    }
}

fn items(a: &Tangents, i: usize) -> Vec<(PartRef, u32)> {
    a.super_meta().structures[i].items.iter().map(|i| (i.part, i.times)).collect()
}

fn chords(a: &Tangents) -> Vec<(Option<u8>, f64)> {
    a.line_chords(Line::Structure(1)).iter().map(|(c, b)| (c.as_ref().map(|c| c.root), *b)).collect()
}

#[test]
fn a_structure_is_put_together_repeated_reordered_and_undone() {
    let mut a = open();
    rows(&mut a);
    let n = undos(&a);
    structure(&mut a, &[ROW1, ROW2]);
    tell(&mut a, StructureMsg::Times(1, 0, 1));
    assert_eq!((items(&a, 0), undos(&a) - n), (vec![(ROW1, 2), (ROW2, 1)], 4), "a step each");
    let (c, f, am) = ((Some(0), 4.0), (Some(5), 4.0), (Some(9), 4.0));
    assert_eq!(chords(&a), [c, f, c, f, am]);
    // Never under once, nor over the most; what changes nothing is no step.
    let n = undos(&a);
    tell(&mut a, StructureMsg::Times(1, 1, -1));
    assert_eq!((items(&a, 0)[1].1, undos(&a)), (1, n));
    tell(&mut a, StructureMsg::Times(1, 1, 500));
    assert_eq!(items(&a, 0)[1].1, MOST_TIMES);
    let _ = a.update(Message::Undo);
    // Dragged before the first; into another structure, its times kept; a chord has no place in one.
    drag(&mut a, From::Item(1, 1), Over::Item(1, 0));
    assert_eq!(items(&a, 0), [(ROW2, 1), (ROW1, 2)]);
    tell(&mut a, StructureMsg::Add);
    drag(&mut a, From::Item(1, 1), Over::Item(2, 0));
    assert_eq!((items(&a, 0), items(&a, 1)), (vec![(ROW2, 1)], vec![(ROW1, 2)]));
    let n = undos(&a);
    drag(&mut a, From::Cell(triad(0, false)), Over::Item(1, 0));
    drag(&mut a, From::Item(1, 0), Over::Row(1, 0));
    assert_eq!(undos(&a), n);
    // Renamed, taken out, deleted, and back.
    tell(&mut a, StructureMsg::Rename(2));
    send(&mut a, SuperMsg::Name("drop".into()));
    send(&mut a, SuperMsg::NameDone);
    assert_eq!(a.super_meta().structures[1].name, "drop");
    send(&mut a, SuperMsg::Remove(From::Item(2, 0)));
    assert!(items(&a, 1).is_empty());
    tell(&mut a, StructureMsg::Delete(2));
    assert_eq!(a.super_meta().structures.len(), 1);
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(items(&a, 1), [(ROW1, 2)]);
}

#[test]
fn a_structure_takes_no_more_than_the_most() {
    let mut a = open();
    rows(&mut a);
    structure(&mut a, &[ROW1; MOST_ITEMS + 1]);
    assert_eq!(items(&a, 0).len(), MOST_ITEMS);
    tell(&mut a, StructureMsg::Add);
    tell(&mut a, StructureMsg::Put(2, ROW2));
    drag(&mut a, From::Item(2, 0), Over::Item(1, 0));
    assert_eq!((items(&a, 0).len(), items(&a, 1).len()), (MOST_ITEMS, 1), "it stays where it was");
}

#[test]
fn a_row_deleted_takes_its_items_with_it_and_an_edited_one_is_as_it_is_now() {
    let mut a = open();
    rows(&mut a);
    structure(&mut a, &[ROW1, ROW2, ROW1]);
    drag(&mut a, From::Cell(triad(7, false)), Over::Row(2, 1));
    assert_eq!(chords(&a).len(), 6, "by reference");
    send(&mut a, SuperMsg::DeleteRow(1));
    assert_eq!(items(&a, 0), [(ROW2, 1)]);
    let _ = a.update(Message::Undo);
    assert_eq!((items(&a, 0).len(), a.super_meta().progressions.len()), (3, 2), "one undo step");
    // One a file names that is not there is skipped.
    let mut all = a.projects.meta.structures.clone();
    all[0].items.insert(0, Item { part: PartRef::Part(77), times: 3 });
    a.projects.set_structures(all);
    assert_eq!(chords(&a).len(), 6);
    let _ = a.super_view();
}

#[test]
fn one_line_plays_at_a_time_and_the_song_takes_a_structure_over() {
    let mut a = open();
    rows(&mut a);
    structure(&mut a, &[ROW1, ROW2]);
    let (row, all) = (Line::Row(1), Line::Structure(1));
    let on = |a: &Tangents| (a.super_line_on(row), a.super_line_on(all));
    send(&mut a, SuperMsg::Play(1));
    assert_eq!(on(&a), (true, false));
    tell(&mut a, StructureMsg::Play(1));
    assert_eq!((on(&a), a.super_live()), ((false, true), true));
    send(&mut a, SuperMsg::Play(1));
    assert_eq!(on(&a), (true, false));
    tell(&mut a, StructureMsg::Play(1));
    a.sections.fake = Some(0);
    let _ = a.update(Message::Tick(Instant::now()));
    assert!(!a.super_live() && a.row_driving() == Some(all));
    assert_eq!(a.super_playing().map(|p| p.0), Some(all));
    // With the song running too.
    send(&mut a, SuperMsg::Play(1));
    assert_eq!(a.row_driving(), Some(row));
    tell(&mut a, StructureMsg::Play(1));
    assert_eq!(a.row_driving(), Some(all));
    // Emptied, it stops; with nothing to play it does not start.
    tell(&mut a, StructureMsg::Delete(1));
    let _ = a.update(Message::Tick(Instant::now()));
    assert_eq!(a.row_driving(), None);
    a.sections.fake = None;
    structure(&mut a, &[]);
    tell(&mut a, StructureMsg::Play(1));
    assert!(!a.super_live());
}

#[test]
fn a_song_part_in_a_structure_keeps_its_rests() {
    use crate::model::sections::{Section, Sounding};
    let mut a = open();
    rows(&mut a);
    let sound = |pick| Sounding { pick, root: 0, mode: "major".into(), own: None };
    let am = crate::model::chords::Pick::of_abs(triad(9, true));
    let steps = vec![Step { at: 0.0, sound: sound(None) }, Step { at: 3.0, sound: sound(Some(am)) }];
    a.projects.set_sections(vec![Section { id: 1, name: "A".into(), beats: 4.0, steps }]);
    structure(&mut a, &[PartRef::Part(1), ROW2]);
    assert_eq!(chords(&a), [(None, 3.0), (Some(9), 1.0), (Some(9), 4.0)]);
    assert_eq!(a.part_name(PartRef::Part(1)).as_deref(), Some("part A"));
}

#[test]
fn the_rooms_structures_are_its_own_and_kept() {
    let dir = crate::tempdir::TempDir::new("tangents-structures-room");
    let store = Store::new(dir.to_path_buf());
    let mut a = open_in_room(Some(store.clone()));
    rows(&mut a);
    structure(&mut a, &[ROW2, ROW1]);
    tell(&mut a, StructureMsg::Times(1, 1, 2));
    let want = vec![(ROW2, 1), (ROW1, 3)];
    assert_eq!(items(&a, 0), want);
    assert!(Scoped::main(&a.projects).meta.structures.is_empty(), "never the project's");
    tell(&mut a, StructureMsg::Play(1));
    assert!(a.super_live() && a.super_line_on(Line::Structure(1)) && a.row_driving().is_none());
    let _ = a.update(Message::Room(RoomMsg::Leave));
    a.finish_slide();
    assert!(!a.super_live());
    let _ = a.update(Message::CloseRequested);
    drop(a);
    let a = open_in_room(Some(store));
    assert_eq!(items(&a, 0), want);
}

#[test]
fn structures_are_saved_with_the_project_and_older_files_have_none() {
    let mut a = open();
    rows(&mut a);
    let old = serde_json::to_value(&a.projects.meta).unwrap();
    assert!(old.get("structures").is_none(), "none, none written");
    assert!(serde_json::from_value::<ProjectFile>(old).unwrap().structures.is_empty());
    structure(&mut a, &[ROW1]);
    let text = serde_json::to_string(&a.projects.meta).unwrap();
    assert_eq!(serde_json::from_str::<ProjectFile>(&text).unwrap().structures, a.projects.meta.structures);
}

#[test]
fn words_and_places() {
    assert_eq!([bars(4.0, 4.0), bars(48.0, 4.0), bars(26.0, 4.0)], ["1 bar", "12 bars", "6.5 bars"]);
    assert_eq!([times_words(1, Some(0)), times_words(4, None), times_words(4, Some(1))], ["", "×4", "2/4"]);
    let at = |x| landing(&[50.0, 100.0], x);
    assert_eq!([at(0.0), at(27.0), at(29.0), at(100.0), at(110.0), at(900.0)], [0, 0, 1, 1, 2, 2]);
}
