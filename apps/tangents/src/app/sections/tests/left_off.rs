//! A project opens as it was left: what played the chords with the song, and the playhead (see
//! `Tangents::resume`).

use super::*;
use crate::app::Projects;
use crate::model::chords::Abs;
use crate::model::progressions::{Block, Progression};
use crate::model::project::Store;
use crate::model::structures::{Item, PartRef, Structure};

/// A project in a store: part A (I, V: a bar each), part B (IV), a row (F major), a structure
/// (B, then A).
fn kept(store: &Store) -> Rig {
    let (studio, projects, _) = Projects::boot(Some(store.clone()));
    let mut r = rig_on(Tangents::with(studio, projects), 8);
    r.a.sections.noted = true;
    let step = |at: f64, d: usize| Step { at, sound: sound(Some(d), 0) };
    r.a.projects.set_sections(vec![
        Section { id: 1, name: "A".into(), beats: 8.0, steps: vec![step(0.0, 0), step(4.0, 4)] },
        Section { id: 2, name: "B".into(), beats: 4.0, steps: vec![step(0.0, 3)] },
    ]);
    let f = Abs { root: 5, kind: Kind::Triad, stack: vec![0, 4, 7], implied: None };
    r.a.projects.set_progressions(vec![Progression { id: 1, name: "row 1".into(), blocks: vec![Block { chord: f, beats: 4.0, own: None }] }]);
    let items = [2, 1].map(|id| Item { part: PartRef::Part(id), times: 1 }).to_vec();
    r.a.projects.set_structures(vec![Structure { id: 1, name: "structure 1".into(), items }]);
    r
}

/// Another project opened while it plays, then this one again, stopped.
fn left_and_opened(r: &mut Rig) {
    let id = r.a.projects.meta.id.clone();
    let _ = r.a.update(Message::NewProject);
    assert_ne!(r.a.projects.meta.id, id);
    assert!(r.a.sections.play.is_none() && r.a.sections.sounding.is_none(), "nothing plays in a new project");
    r.a.sections.fake = None;
    r.a.roll_rec.test_position = None;
    let _ = r.a.update(Message::OpenProject(id.clone()));
    assert_eq!(r.a.projects.meta.id, id);
    let _ = r.a.update(Message::Tick(Instant::now()));
}

#[test]
fn a_part_left_playing_is_chosen_again_and_starts_as_after_a_stop() {
    let dir = crate::tempdir::TempDir::new("tangents-left-part");
    let mut r = kept(&Store::new(dir.to_path_buf()));
    r.run(1.0);
    let _ = r.a.update(Message::Section(SectionMsg::Play(1)));
    r.run(9.0);
    let _ = r.a.update(Message::Section(SectionMsg::Play(2)));
    assert_eq!(r.e4_at(9.0), 62, "A's V; B waits for the bar");
    left_and_opened(&mut r);
    assert_eq!(r.a.part_playing(), Some(2), "B, the last chosen");
    assert_eq!(r.a.studio.ticks_at(r.a.timeline_now()), 9 * soundcraft_time::TICKS_PER_QUARTER, "the playhead where it was");
    assert_eq!(r.e4_at(9.0), 65, "its IV, already before play");
    // A, left on its V: it begins with its I on the bar line there, as after a stop.
    r.at(9.0);
    let _ = r.a.update(Message::Section(SectionMsg::Play(1)));
    r.run(17.0);
    left_and_opened(&mut r);
    for (b, want) in [(17.0, 64), (20.0, 62), (24.0, 64)] {
        r.run(b);
        assert_eq!(r.e4_at(b), want, "at song beat {b}");
    }
}

#[test]
fn a_structure_and_a_row_left_playing_come_back() {
    let dir = crate::tempdir::TempDir::new("tangents-left-lines");
    let mut r = kept(&Store::new(dir.to_path_buf()));
    let _ = r.a.update(Message::Section(SectionMsg::PlayStructure(1)));
    r.run(6.0);
    left_and_opened(&mut r);
    assert_eq!(r.a.row_driving(), Some(Line::Structure(1)));
    assert_eq!(r.e4_at(6.0), 65, "its first part, B");
    r.at(6.0);
    r.run(8.0);
    assert_eq!(r.e4_at(8.0), 64, "then A");
    // A row stays chosen until the song starts; a stop then ends it, as ever.
    let row = Line::Row(1);
    let s = r.a.line_section(row).unwrap();
    r.a.row_play_with(row, &s, true);
    r.run(10.0);
    left_and_opened(&mut r);
    assert_eq!(r.a.row_driving(), Some(row));
    let _ = r.a.update(Message::Tick(Instant::now()));
    assert_eq!((r.a.row_driving(), r.e4_at(10.0)), (Some(row), 65), "still, while stopped");
    r.at(10.0);
    let _ = r.a.update(Message::Tick(Instant::now()));
    assert_eq!(r.a.row_driving(), Some(row), "playing");
    r.a.sections.fake = None;
    let _ = r.a.update(Message::Tick(Instant::now()));
    assert_eq!(r.a.row_driving(), None);
}

#[test]
fn quitting_keeps_what_plays_and_a_part_since_gone_is_none() {
    let dir = crate::tempdir::TempDir::new("tangents-left-quit");
    let store = Store::new(dir.to_path_buf());
    let mut r = kept(&store);
    let id = r.a.projects.meta.id.clone();
    let _ = r.a.update(Message::Section(SectionMsg::PlayStructure(1)));
    r.run(5.0);
    let _ = r.a.update(Message::CloseRequested);
    assert_eq!(store.read(&id).unwrap().playing, Some(Line::Structure(1)), "noted before the quit silences it");
    drop(r);
    let mut a = Tangents::boot(Some(store.clone()));
    assert_eq!(a.row_driving(), Some(Line::Structure(1)));
    // The ✕ stops it, and nothing plays when it opens the next time.
    let _ = a.update(Message::Section(SectionMsg::Cancel));
    let _ = a.update(Message::Tick(Instant::now()));
    assert_eq!(store.read(&id).unwrap().playing, None);
    drop(a);
    let mut m = store.read(&id).unwrap();
    m.playing = Some(Line::Part(9));
    store.write(&m).unwrap();
    let a = Tangents::boot(Some(store.clone()));
    assert!(a.sections.play.is_none(), "no such part");
}

#[test]
fn a_chord_chosen_by_hand_sounds_when_the_project_opens() {
    let dir = crate::tempdir::TempDir::new("tangents-left-chord");
    let mut r = kept(&Store::new(dir.to_path_buf()));
    r.pick(Some(3));
    r.run(5.0);
    left_and_opened(&mut r);
    assert!(r.a.sections.play.is_none());
    assert_eq!(r.a.sounding_pick().map(|p| p.degree), Some(3));
    assert_eq!(r.e4_at(5.0), 65);
}

/// The command line opens a project without playing it, and what was noted stays.
#[test]
fn the_command_line_leaves_what_was_noted() {
    let dir = crate::tempdir::TempDir::new("tangents-left-agent");
    let store = Store::new(dir.to_path_buf());
    let mut r = kept(&store);
    let id = r.a.projects.meta.id.clone();
    let _ = r.a.update(Message::Section(SectionMsg::Play(2)));
    r.run(5.0);
    let _ = r.a.update(Message::CloseRequested);
    drop(r);
    let mut a = crate::app::agent::open_project(&store, &id, true).unwrap();
    assert!(a.sections.play.is_none());
    let _ = a.update(Message::Tick(Instant::now()));
    a.projects.save(&mut a.studio).unwrap();
    let m = store.read(&id).unwrap();
    assert_eq!((m.playing, m.playhead), (Some(Line::Part(2)), 5 * soundcraft_time::TICKS_PER_QUARTER));
}
