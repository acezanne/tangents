use super::*;
use crate::app::Projects;
use crate::app::piano_room::sound::SUSTAIN;
use crate::app::roll::tests_support::app;
use crate::model::chords::{Kind, Pick};
use crate::model::project::Store;
use iced::keyboard::Modifiers;

fn triad(root: u8, minor: bool) -> Abs {
    Abs { root, kind: Kind::Triad, stack: vec![0, if minor { 3 } else { 4 }, 7], implied: None }
}

fn send(a: &mut Tangents, m: SuperMsg) {
    let _ = a.update(Message::Super(m));
}

/// The window open (its id only: none is made in tests) on a project in C major.
fn open() -> Tangents {
    let mut a = app();
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    send(&mut a, SuperMsg::Open);
    a
}

/// The window open in the piano room, its key C major.
fn open_in_room(store: Option<Store>) -> Tangents {
    crate::piano_samples::ensure(true);
    let (studio, projects, _) = Projects::boot(store);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    let _ = a.update(Message::Room(RoomMsg::Root(0)));
    let _ = a.update(Message::Room(RoomMsg::Scale("major".into())));
    send(&mut a, SuperMsg::Open);
    assert!(a.super_in_room());
    a
}

/// The grid's cell of quality `label` on `root`.
fn cell(a: &Tangents, root: u8, label: &str) -> Cell {
    let k = super_chords::QUALITIES.iter().position(|k| k.label == label).unwrap();
    a.super_ui.cells[k].iter().find(|c| c.chord.root == root).unwrap().clone()
}

fn click(a: &mut Tangents, s: From) {
    send(a, SuperMsg::Press(s.clone()));
    send(a, SuperMsg::Click(s));
    send(a, SuperMsg::Release);
}

fn drag(a: &mut Tangents, s: From, to: Over) {
    send(a, SuperMsg::Press(s));
    send(a, SuperMsg::Move(Point::new(10.0, 10.0)));
    send(a, SuperMsg::Move(Point::new(60.0, 60.0)));
    send(a, SuperMsg::Over(Some(to)));
    send(a, SuperMsg::Release);
}

fn roots(a: &Tangents, row: usize) -> Vec<u8> {
    a.super_meta().progressions[row].blocks.iter().map(|b| b.chord.root).collect()
}

fn undos(a: &Tangents) -> usize {
    a.studio.engine.undo_history().len()
}

#[test]
fn the_grid_follows_the_key_set_in_the_window() {
    let mut a = open();
    let head = |a: &Tangents| a.super_ui.cells[0].iter().map(|c| c.name.clone().unwrap()).collect::<Vec<_>>();
    assert_eq!(head(&a)[..4], ["C", "G", "D", "A"]);
    assert_eq!((cell(&a, 2, "minor").share, cell(&a, 2, "major").share), (1.0, 2.0 / 3.0));
    let mode = scales::mode_names().iter().position(|m| *m == "minor").unwrap();
    send(&mut a, SuperMsg::Key(KeyMsg::Toggle));
    send(&mut a, SuperMsg::Key(KeyMsg::Root(9)));
    send(&mut a, SuperMsg::Key(KeyMsg::Mode(mode)));
    assert_eq!(a.studio.key(), (9, "minor".into()), "the project's key");
    assert_eq!(head(&a)[..3], ["A", "E", "B"]);
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!((a.studio.key().0, head(&a)[0].as_str()), (0, "C"), "undone: the grid too");
    // The arrows, while the key's popover is open (major is the list's first, minor its second).
    let id = a.super_window().unwrap();
    let down = |a: &mut Tangents, m: Modifiers| {
        use iced::keyboard::{Event, Key, Location, key};
        let k = Key::Named(key::Named::ArrowDown);
        let e = Event::KeyPressed {
            key: k.clone(),
            modified_key: k,
            physical_key: key::Physical::Code(key::Code::ArrowDown),
            location: Location::Standard,
            modifiers: m,
            text: None,
            repeat: false,
        };
        let _ = a.update(Message::In(id, Box::new(Message::Key(e))));
    };
    down(&mut a, Modifiers::empty());
    down(&mut a, Modifiers::SHIFT);
    assert_eq!(a.studio.key(), (1, "minor".into()));
}

#[test]
fn a_click_chooses_a_chord_as_the_chord_panel_does_and_the_scratchpad_is_one() {
    let mut a = open();
    let e7 = cell(&a, 4, "7").chord;
    click(&mut a, From::Cell(e7.clone()));
    assert_eq!(a.projects.meta.chords.pick, Some(Pick::of_abs(e7.clone())));
    assert!(a.chords.panel.sound.is_some(), "heard");
    assert_eq!(a.super_lit(), Some(e7.clone()));
    // Dragged in, alt-clicked in, once each.
    drag(&mut a, From::Cell(e7.clone()), Over::Pad(0));
    let f = cell(&a, 5, "major").chord;
    let id = a.super_window().unwrap();
    let alt = |m| Message::In(id, Box::new(Message::Key(iced::keyboard::Event::ModifiersChanged(m))));
    let _ = a.update(alt(Modifiers::ALT));
    click(&mut a, From::Cell(f.clone()));
    click(&mut a, From::Cell(f.clone()));
    let _ = a.update(alt(Modifiers::empty()));
    assert_eq!(a.projects.meta.scratchpad, vec![e7.clone(), f.clone()]);
    drag(&mut a, From::Pad(1), Over::Pad(0));
    assert_eq!(a.projects.meta.scratchpad, vec![f, e7.clone()]);
    // The chord panel's own edits show here: one list.
    a.scratch_add(triad(2, true), None);
    assert_eq!(a.super_meta().scratchpad.len(), 3);
    send(&mut a, SuperMsg::Remove(From::Pad(0)));
    assert_eq!(a.projects.meta.scratchpad[0], e7);
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.scratchpad.len(), 3);
}

#[test]
fn a_progression_is_built_reordered_resized_and_undone() {
    let mut a = open();
    let n = undos(&a);
    // Dropped in the row shown before there is one: it is made.
    let id = a.super_rows()[0].id;
    for (i, r) in [0u8, 5, 7].into_iter().enumerate() {
        let c = cell(&a, r, "major").chord;
        drag(&mut a, From::Cell(c), Over::Row(id, i));
    }
    assert_eq!((roots(&a, 0), undos(&a) - n), (vec![0, 5, 7], 3), "a step each");
    assert!(a.super_meta().progressions[0].blocks.iter().all(|b| b.beats == 4.0), "a bar each");
    drag(&mut a, From::Block(id, 2), Over::Row(id, 0));
    assert_eq!(roots(&a, 0), [7, 0, 5]);
    // The first's edge, 10 points a beat: to a beat; with shift to a bar line; with alt anywhere.
    let resize = |a: &mut Tangents, dx: f32, m: Modifiers| {
        let w = a.super_window().unwrap();
        let _ = a.update(Message::In(w, Box::new(Message::Key(iced::keyboard::Event::ModifiersChanged(m)))));
        send(a, SuperMsg::Edge(id, 0, 10.0));
        send(a, SuperMsg::Move(Point::new(100.0, 5.0)));
        send(a, SuperMsg::Move(Point::new(100.0 + dx, 5.0)));
        send(a, SuperMsg::Release);
        a.super_meta().progressions[0].blocks[0].beats
    };
    assert_eq!(resize(&mut a, -13.0, Modifiers::empty()), 3.0);
    assert_eq!(resize(&mut a, 38.0, Modifiers::SHIFT), 8.0);
    assert!((resize(&mut a, -13.0, Modifiers::ALT) - 6.7).abs() < 1e-6);
    let _ = a.update(Message::Undo);
    assert_eq!(a.super_meta().progressions[0].blocks[0].beats, 8.0, "a step a drag");
    // Another row, renamed; a block moved over; the row deleted and back.
    send(&mut a, SuperMsg::AddRow);
    let other = a.super_meta().progressions[1].id;
    send(&mut a, SuperMsg::Rename(other));
    send(&mut a, SuperMsg::Name("bridge".into()));
    send(&mut a, SuperMsg::NameDone);
    drag(&mut a, From::Block(id, 1), Over::Row(other, 0));
    assert_eq!((roots(&a, 0), roots(&a, 1), a.super_meta().progressions[1].name.as_str()), (vec![7, 5], vec![0], "bridge"));
    send(&mut a, SuperMsg::DeleteRow(other));
    assert_eq!(a.super_meta().progressions.len(), 1);
    let _ = a.update(Message::Undo);
    assert_eq!(a.super_meta().progressions.len(), 2);
}

#[test]
fn a_row_becomes_a_part_in_one_step() {
    let mut a = open();
    for (i, r) in [0u8, 9].into_iter().enumerate() {
        drag(&mut a, From::Cell(triad(r, r == 9)), Over::Row(1, i));
    }
    let n = undos(&a);
    send(&mut a, SuperMsg::ToPart(1));
    let s = a.projects.meta.sections[0].clone();
    assert_eq!((s.beats, s.steps.iter().map(|s| s.at).collect::<Vec<_>>(), undos(&a) - n), (8.0, vec![0.0, 4.0], 1));
    assert_eq!(s.steps[1].sound.pick, Some(Pick::of_abs(triad(9, true))));
    let _ = a.update(Message::Undo);
    assert!(a.projects.meta.sections.is_empty() && a.projects.meta.progressions.len() == 1);
}

#[test]
fn a_row_on_its_own_holds_each_chord_for_its_length_and_goes_round() {
    let chords = vec![(vec![60, 64], 4.0), (vec![62], 2.0)];
    let on = |s: &Schedule| s.events.iter().filter(|e| e.kind == 0x90).map(|e| (e.d1, e.at)).collect::<Vec<_>>();
    let (s, span) = schedule(&chords, 0.0, 120.0);
    assert_eq!(on(&s), [(60, 0.0), (64, 0.0), (62, 2.0), (60, 3.0), (64, 3.0), (62, 5.0)]);
    assert_eq!(span, (3.0, 6.0));
    let order = |s: &Schedule| s.events.windows(2).all(|w| w[0].at <= w[1].at);
    assert!(order(&s), "in time, each chord let go before the next");
    // From inside the first chord: it sounds at once, for what is left of it.
    let (s, span) = schedule(&chords, 3.0, 60.0);
    assert_eq!(on(&s)[..3], [(60, 0.0), (64, 0.0), (62, 1.0)]);
    assert_eq!((span, order(&s)), ((3.0, 9.0), true));
    // From inside the second: the first is past.
    assert_eq!(on(&schedule(&chords, 5.0, 60.0).0)[..2], [(62, 0.0), (60, 1.0)]);

    // Stopped, a row sounds on its own; the song started takes it over; stopped, it stops.
    let mut a = open();
    drag(&mut a, From::Cell(triad(0, false)), Over::Row(1, 0));
    send(&mut a, SuperMsg::Play(1));
    assert!(a.super_live() && a.super_row_on(1) && a.row_driving().is_none());
    assert!(a.frame_reasons().contains(&"super matrix"));
    a.sections.fake = Some(0);
    let _ = a.update(Message::Tick(Instant::now()));
    assert!(!a.super_live() && a.row_driving() == Some(1));
    a.sections.fake = None;
    let _ = a.update(Message::Tick(Instant::now()));
    assert!(!a.super_row_on(1));
    // One at a time; emptied, it stops.
    send(&mut a, SuperMsg::Play(1));
    send(&mut a, SuperMsg::Remove(From::Block(1, 0)));
    assert!(!a.super_live());
}

#[test]
fn the_window_closes_with_what_it_is_attached_to_and_lets_go() {
    let mut a = open();
    drag(&mut a, From::Cell(triad(0, false)), Over::Row(1, 0));
    send(&mut a, SuperMsg::Play(1));
    let _ = a.update(Message::NewProject);
    assert!(a.super_window().is_none() && !a.super_live());
    send(&mut a, SuperMsg::Open);
    let id = a.super_window().unwrap();
    assert_eq!(a.title(id), "tangents · chord sheet");
    let _ = a.update(Message::In(id, Box::new(Message::CloseRequested)));
    assert!(a.super_window().is_none());
    // Leaving the room closes the room's.
    let mut a = open_in_room(None);
    let _ = a.update(Message::Room(RoomMsg::Leave));
    assert!(a.super_window().is_none());
}

#[test]
fn the_rooms_scratchpad_rows_and_key_are_its_own_and_kept() {
    let dir = crate::tempdir::TempDir::new("tangents-super-room");
    let store = Store::new(dir.to_path_buf());
    let mut a = open_in_room(Some(store.clone()));
    let key = Scoped::main(&a.studio).key();
    send(&mut a, SuperMsg::Key(KeyMsg::Root(2)));
    assert_eq!((a.room.root, Scoped::main(&a.studio).key()), (2, key), "the room's key, not the project's");
    let d = cell(&a, 2, "major").chord;
    drag(&mut a, From::Cell(d.clone()), Over::Pad(0));
    drag(&mut a, From::Pad(0), Over::Row(1, 0));
    send(&mut a, SuperMsg::ToPart(1));
    let main = &Scoped::main(&a.projects).meta;
    assert!(main.scratchpad.is_empty() && main.progressions.is_empty() && main.sections.is_empty(), "nothing in the project");
    // Left and entered again, then another start.
    let _ = a.update(Message::Room(RoomMsg::Leave));
    a.finish_slide();
    let has = |a: &Tangents| {
        let m = a.super_meta();
        (m.scratchpad.clone(), m.progressions.len(), a.super_key().0)
    };
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    send(&mut a, SuperMsg::Open);
    assert_eq!(has(&a), (vec![d.clone()], 1, 2));
    let _ = a.update(Message::CloseRequested);
    drop(a);
    let (studio, projects, _) = Projects::boot(Some(store));
    let mut b = Tangents::with(studio, projects);
    b.dialogs = false;
    let _ = b.update(Message::Room(RoomMsg::Enter));
    b.finish_slide();
    send(&mut b, SuperMsg::Open);
    assert_eq!(has(&b), (vec![d], 1, 2), "after a restart");
}

#[test]
fn the_rooms_chords_are_in_its_capture_lane_as_played() {
    let mut a = open_in_room(None);
    // Snap on: a chord from outside the key is struck as it is.
    let _ = a.update(Message::Room(RoomMsg::SnapLive(true)));
    a.room.link.set_pedal(127);
    let wait = |a: &mut Tangents, done: &dyn Fn(&Tangents) -> bool| {
        for _ in 0..400 {
            let _ = a.update(Message::Tick(Instant::now()));
            if done(a) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("it did not come");
    };
    let heard = |a: &Tangents| {
        let mut p: Vec<u8> = a.room.roll.bars.iter().map(|b| b.pitch).collect();
        p.sort_unstable();
        p
    };
    click(&mut a, From::Cell(triad(6, false)));
    wait(&mut a, &|a| a.room.roll.bars.len() == 3 && a.room.roll.bars.iter().all(|b| b.end.is_some()));
    assert_eq!(heard(&a), [54, 58, 61], "f sharp major");
    assert!(!a.super_live(), "let go of");
    // A row: its chords come one after the other.
    drag(&mut a, From::Cell(triad(0, false)), Over::Row(1, 0));
    send(&mut a, SuperMsg::Play(1));
    wait(&mut a, &|a| a.room.roll.bars.len() == 6);
    assert_eq!(heard(&a), [48, 52, 54, 55, 58, 61]);
    send(&mut a, SuperMsg::Play(1));
    wait(&mut a, &|a| a.room.roll.bars.iter().all(|b| b.end.is_some()));
    assert!(a.room.roll.pedal.iter().all(|p| p.1 != 0), "the player's pedal ({SUSTAIN}) is left alone");
}

/// A chord in the scale is the same cell here and in the chord panel: its name, its notes'
/// colours, nothing held back; out of the scale, the panel's off-scale look, fainter further out.
#[test]
fn a_chord_is_the_same_cell_as_in_the_chord_panel() {
    use crate::app::chord_panel::OFF_NEAR;
    use crate::app::super_view::nearness;
    let a = open();
    let voicing = a.super_meta().chords.voicing;
    let scale = crate::model::chords::Scale::of(0, "major").unwrap();
    let mut seen = 0;
    for c in scale.matrix(voicing).iter().flat_map(|r| r.cells.iter().flatten()) {
        let small = Abs::of(c);
        let Some(big) = a.super_ui.cells.iter().flatten().find(|b| b.chord.same(&small)) else { continue };
        assert_eq!((big.name.as_ref(), big.chord.tones(voicing)), (c.name.as_ref(), c.tones.clone()));
        assert_eq!(nearness(big.share), 1.0, "{:?}", big.name);
        seen += 1;
    }
    assert!(seen > 30, "{seen} chords in both");
    assert_eq!((nearness(2.0 / 3.0), nearness(0.75)), (OFF_NEAR, OFF_NEAR), "a note out: the panel's");
    assert!(nearness(0.0) < nearness(1.0 / 3.0) && nearness(0.0) > 0.25);
}

#[test]
fn the_rows_fill_the_room_and_scroll_below_the_least() {
    use crate::app::super_view::row_heights;
    let n = super_chords::QUALITIES.len();
    let total = |h: f32| row_heights(h, n).sum::<f32>() + 3.0 * (n - 1) as f32;
    for h in [560.0, 701.0, 1200.0] {
        assert_eq!(total(h), h);
        let (least, most) = row_heights(h, n).fold((f32::MAX, 0.0_f32), |(a, b), r| (a.min(r), b.max(r)));
        assert!(least >= 20.0 && most - least <= 1.0, "{h}: {least} to {most}");
    }
    assert!(row_heights(200.0, n).all(|r| r == 20.0) && row_heights(0.0, n).all(|r| r == 20.0));
}

#[test]
fn the_dimming_is_kept_and_the_scheme_is_the_looks() {
    let dir = crate::tempdir::TempDir::new("tangents-chord-sheet");
    let store = Store::new(dir.to_path_buf());
    let boot = || {
        let (studio, projects, _) = Projects::boot(Some(store.clone()));
        let mut a = Tangents::with(studio, projects);
        a.dialogs = false;
        a
    };
    let mut a = boot();
    assert!(!a.super_ui.dim_off, "dimmed at first");
    send(&mut a, SuperMsg::Open);
    assert!(!a.super_ui.bright, "dark at first");
    send(&mut a, SuperMsg::Dim);
    send(&mut a, SuperMsg::Bright);
    send(&mut a, SuperMsg::Schemes);
    send(&mut a, SuperMsg::Scheme(System::Castel));
    assert!(!a.super_ui.schemes_open);
    assert_eq!(a.look.prefs.note_colours.system, System::Castel);
    let id = a.super_window().unwrap();
    let _ = a.update(Message::In(id, Box::new(Message::CloseRequested)));
    assert!(a.super_ui.dim_off && a.super_ui.bright, "closed: kept");
    drop(a);
    let b = boot();
    assert!(b.super_ui.dim_off && b.super_ui.bright && b.look.prefs.note_colours.system == System::Castel, "after a restart");
}
