use super::*;
use crate::app::piano_room::RoomMsg;
use crate::app::Projects;
use crate::app::piano_room::sound::SUSTAIN;
use crate::app::roll::tests_support::app;
use crate::model::chords::{Kind, Pick};
use crate::model::project::Store;
use iced::keyboard::Modifiers;

pub(crate) fn triad(root: u8, minor: bool) -> Abs {
    Abs { root, kind: Kind::Triad, stack: vec![0, if minor { 3 } else { 4 }, 7], implied: None }
}

pub(crate) fn send(a: &mut Tangents, m: SuperMsg) {
    let _ = a.update(Message::Super(m));
}

/// The display options as they once were by default: dark cells by fifths, the side panel closed.
/// The tests begin there, to switch each thing on themselves.
pub(crate) fn plain() -> SheetLook {
    SheetLook {
        panel: false,
        chromatic: false,
        global_dim: 0.0,
        font: 1.0,
        root_weight: None,
        name_weight: None,
        root_shade: 0.2,
        mix_shade: 0.0,
        midi_in: false,
        dark_tint: 0.4,
        flip: 0.62,
        line_h: 3.0,
        line_v: 3.0,
        ..SheetLook::default()
    }
}

fn plainly(a: &mut Tangents) {
    (a.super_ui.look, a.super_ui.bright, a.super_ui.dim_off) = (plain(), false, false);
}

/// The window open (its id only: none is made in tests) on a project in C major.
pub(crate) fn open() -> Tangents {
    let mut a = app();
    plainly(&mut a);
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    send(&mut a, SuperMsg::Open);
    a
}

/// The window open in the piano room, its key C major.
pub(crate) fn open_in_room(store: Option<Store>) -> Tangents {
    crate::piano_samples::ensure(true);
    let (studio, projects, _) = Projects::boot(store);
    let mut a = Tangents::with(studio, projects);
    plainly(&mut a);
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

pub(crate) fn drag(a: &mut Tangents, s: From, to: Over) {
    send(a, SuperMsg::Press(s));
    send(a, SuperMsg::Move(Point::new(10.0, 10.0)));
    send(a, SuperMsg::Move(Point::new(60.0, 60.0)));
    send(a, SuperMsg::Over(Some(to)));
    send(a, SuperMsg::Release);
}

fn roots(a: &Tangents, row: usize) -> Vec<u8> {
    a.super_meta().progressions[row].blocks.iter().map(|b| b.chord.root).collect()
}

pub(crate) fn undos(a: &Tangents) -> usize {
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
    assert!(a.super_live() && a.super_line_on(Line::Row(1)) && a.row_driving().is_none());
    assert!(a.frame_reasons().contains(&"super matrix"));
    a.sections.fake = Some(0);
    let _ = a.update(Message::Tick(Instant::now()));
    assert!(!a.super_live() && a.row_driving() == Some(Line::Row(1)));
    a.sections.fake = None;
    let _ = a.update(Message::Tick(Instant::now()));
    assert!(!a.super_line_on(Line::Row(1)));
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
    let total = |h: f32| row_heights(h, n, 3.0).sum::<f32>() + 3.0 * (n - 1) as f32;
    for h in [560.0, 701.0, 1200.0] {
        assert_eq!(total(h), h);
        let (least, most) = row_heights(h, n, 3.0).fold((f32::MAX, 0.0_f32), |(a, b), r| (a.min(r), b.max(r)));
        assert!(least >= 20.0 && most - least <= 1.0, "{h}: {least} to {most}");
    }
    assert!(row_heights(200.0, n, 3.0).all(|r| r == 20.0) && row_heights(0.0, n, 3.0).all(|r| r == 20.0));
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
    assert!(a.super_ui.dim_off, "not dimmed at first");
    send(&mut a, SuperMsg::Open);
    assert!(a.super_ui.bright, "bright at first");
    send(&mut a, SuperMsg::Dim);
    send(&mut a, SuperMsg::Bright);
    send(&mut a, SuperMsg::Schemes);
    send(&mut a, SuperMsg::Scheme(System::Castel));
    assert!(!a.super_ui.schemes_open);
    assert_eq!(a.look.prefs.note_colours.system, System::Castel);
    let id = a.super_window().unwrap();
    let _ = a.update(Message::In(id, Box::new(Message::CloseRequested)));
    assert!(!a.super_ui.dim_off && !a.super_ui.bright, "closed: kept");
    drop(a);
    let b = boot();
    assert!(!b.super_ui.dim_off && !b.super_ui.bright && b.look.prefs.note_colours.system == System::Castel, "after a restart");
}

// ---- the title's options, the side panel --------------------------------------------------------

/// Where `words` stand in the window looked at.
fn place_of(l: &mut crate::look::Look, words: &str) -> Vec<Point> {
    struct Find<'a>(&'a str, Vec<Point>);
    impl iced::advanced::widget::Operation for Find<'_> {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
            operate(self);
        }
        fn text(&mut self, _id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle, text: &str) {
            if text == self.0 {
                self.1.push(bounds.center());
            }
        }
    }
    let mut f = Find(words, Vec::new());
    l.operate(&mut f);
    f.1
}

fn press(l: &mut crate::look::Look, button: &str, words: &str) {
    let at = *place_of(l, words).first().unwrap_or_else(|| panic!("no `{words}`"));
    l.step(&format!("{button}={},{}", at.x, at.y)).unwrap();
}

/// The sheet of a new project in C major, offscreen (none without a GPU).
fn sheet(steps: &[&str]) -> Option<crate::look::Look> {
    let mut a = Tangents::boot(None);
    plainly(&mut a);
    let mut l = crate::look::Look::new(a).ok()?;
    let _ = l.app.update(Message::SetRoot(0));
    let _ = l.app.update(Message::SetMode("major".into()));
    for s in ["size=1440x1000", "window=super"].iter().chain(steps) {
        l.step(s).unwrap_or_else(|e| panic!("{s}: {e}"));
    }
    Some(l)
}

#[test]
fn the_side_panels_transition_and_the_titles_options_are_the_projects() {
    use crate::model::chords::{Timing, Voicing};
    let Some(mut l) = sheet(&[]) else { return };
    assert!(place_of(&mut l, "transition").is_empty(), "collapsed at first");
    // The key in the title opens the panel, and closes it.
    press(&mut l, "click", "key");
    assert!(l.app.super_ui.look.panel && !place_of(&mut l, "transition").is_empty());
    let field = |l: &crate::look::Look| l.app.projects.meta.chords.clone();
    assert!(field(&l).timing != Timing::Beat && !field(&l).depth.dim);
    let n = undos(&l.app);
    press(&mut l, "click", "next beat");
    press(&mut l, "click", "velocity dimming");
    press(&mut l, "click", "full");
    let f = field(&l);
    assert!(f.timing == Timing::Beat && f.depth.dim && f.voicing == Voicing::Full);
    assert_eq!(undos(&l.app) - n, 3, "a step each");
    // Set in the main window, shown here.
    let depth = field(&l).depth.at(35.0);
    l.app.projects.set_depth(depth);
    assert!(l.texts().iter().any(|t| t == "35%"));
    // A right click: the move menu, over this window; escape closes it.
    press(&mut l, "rclick", "next bar");
    assert!(l.app.movement.menu.is_some() && l.app.movement.sheet);
    l.step("key=escape").unwrap();
    assert!(l.app.movement.menu.is_none());
    press(&mut l, "click", "key");
    assert!(!l.app.super_ui.look.panel);
}

/// Bright, dim off-scale and the columns' order are in the title, at the least width too, and
/// nowhere else.
#[test]
fn what_the_grid_shows_is_switched_in_the_title() {
    let Some(mut l) = sheet(&["size=1150x600"]) else { return };
    press(&mut l, "click", "key");
    assert!(l.app.super_ui.look.panel);
    let first = |l: &crate::look::Look| (l.app.super_ui.bright, l.app.super_ui.dim_off, l.app.super_ui.look.chromatic);
    let (bright, dim_off, chromatic) = first(&l);
    assert!(!chromatic);
    let key = place_of(&mut l, "key")[0].x;
    for words in ["bright", "dim off-scale", "chromatic", "fifths"] {
        let at = place_of(&mut l, words);
        assert_eq!(at.iter().filter(|p| p.y < 44.0 && p.x < key).count(), 1, "{words}: once in the title: {at:?}");
        // ("chromatic" is a scale's name too, in the key section's list.)
        assert!(at.len() == 1 || words == "chromatic", "{words}: nowhere else: {at:?}");
    }
    for words in ["bright", "dim off-scale", "chromatic"] {
        press(&mut l, "click", words);
    }
    assert_eq!(first(&l), (!bright, !dim_off, true));
    press(&mut l, "click", "fifths");
    assert!(!l.app.super_ui.look.chromatic);
}

#[test]
fn the_side_panels_key_is_the_projects_and_its_notes_show_one_way_at_a_time() {
    let Some(mut l) = sheet(&["msg=super:panel"]) else { return };
    press(&mut l, "click", "dorian");
    press(&mut l, "click", "a#");
    assert_eq!(l.app.studio.key(), (10, "dorian".into()));
    let _ = l.app.update(Message::SetMode("minor".into()));
    assert_eq!(l.app.super_key().1, "minor", "set in the main window");
    press(&mut l, "click", "keyboard");
    assert_eq!(l.app.super_ui.look.key_view, Part::Keyboard);
    press(&mut l, "click", "tabs");
    assert_eq!(l.app.super_ui.look.key_view, Part::Tab);
    // The preview runs with the panel, though the main window's key panel is closed.
    if l.app.preview_track().is_some() {
        send(&mut l.app, SuperMsg::Key(KeyMsg::Preview));
        assert!(l.app.scale_preview.is_some());
        send(&mut l.app, SuperMsg::Key(KeyMsg::Toggle));
        assert!(l.app.scale_preview.is_none(), "collapsed: it stops");
    }
}

#[test]
fn the_dark_cells_take_none_of_the_bright_ones_options() {
    let most = SheetLook {
        dim_by: 1.0,
        global_dim: 1.0,
        font: 2.0,
        ink_mode: InkMode::Fixed,
        ink: "#00ff00".into(),
        root_weight: Some(NameWeight::Bold),
        name_weight: Some(NameWeight::Light),
        root_shade: 1.0,
        mix_shade: 1.0,
        ..plain()
    };
    let Some(mut l) = sheet(&["msg=colour-by:note"]) else { return };
    let both = |l: &mut crate::look::Look| {
        l.app.super_ui.look = plain();
        let plain = l.pixels();
        l.app.super_ui.look = most.clone();
        (plain, l.pixels())
    };
    let (a, b) = both(&mut l);
    assert!(a == b, "the dark look changed");
    l.app.super_ui.bright = true;
    let (a, b) = both(&mut l);
    assert!(a != b, "the bright one takes them");
    // Nor can they be moved while the cells are dark; the columns' order can.
    let mut a = open();
    send(&mut a, SuperMsg::Knob(Knob::Font, 2.0));
    send(&mut a, SuperMsg::InkMode(InkMode::Fixed));
    assert_eq!(a.super_ui.look, plain());
    send(&mut a, SuperMsg::Chromatic(true));
    assert!(a.super_ui.look.chromatic);
}

#[test]
fn the_plain_options_are_the_plain_bright_look() {
    use crate::app::bright_block::BrightLook;
    use crate::app::super_view::{bright_look, nearness, nearness_by};
    assert_eq!(bright_look(&plain(), iced::Color::WHITE), BrightLook::default());
    for share in [0.0, 1.0 / 3.0, 0.75, 1.0] {
        assert_eq!(nearness_by(share, 0.5), nearness(share));
        assert_eq!(nearness_by(share, 0.0), 1.0, "no dimming");
    }
    assert!(nearness_by(0.75, 1.0) < 0.25 && nearness_by(1.0, 1.0) == 1.0, "the scale's own never");
}

#[test]
fn the_columns_go_by_fifths_or_semitones() {
    let mut a = open();
    let _ = a.update(Message::SetRoot(9));
    let roots = |a: &Tangents| a.super_ui.cells[0].iter().map(|c| c.chord.root).collect::<Vec<_>>();
    assert_eq!(roots(&a)[..4], [9, 4, 11, 6]);
    send(&mut a, SuperMsg::Chromatic(true));
    assert_eq!(roots(&a), [9, 10, 11, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
    // From c, whatever the key.
    send(&mut a, SuperMsg::Absolute(true));
    assert_eq!(roots(&a), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    send(&mut a, SuperMsg::Chromatic(false));
    assert_eq!(roots(&a)[..4], [0, 7, 2, 9]);
    let _ = a.update(Message::SetRoot(4));
    assert_eq!(roots(&a)[..4], [0, 7, 2, 9]);
    send(&mut a, SuperMsg::Absolute(false));
    assert_eq!(roots(&a)[..4], [4, 11, 6, 1]);
}

#[test]
fn the_columns_degrees_follow_the_key() {
    let Some(mut l) = sheet(&[]) else { return };
    assert!(["vii°", "V", "bII", "#iv"].iter().all(|w| place_of(&mut l, w).len() == 1));
    let _ = l.app.update(Message::SetMode("minor".into()));
    assert!(["ii°", "v", "#vii"].iter().all(|w| place_of(&mut l, w).len() == 1) && place_of(&mut l, "V").is_empty());
    let _ = l.app.update(Message::SetMode("chromatic".into()));
    assert!(["i", "I", "bII"].iter().all(|w| place_of(&mut l, w).is_empty()));
}

#[test]
fn the_display_options_survive_closing_and_a_restart() {
    let dir = crate::tempdir::TempDir::new("tangents-sheet-look");
    let store = Store::new(dir.to_path_buf());
    let boot = || {
        let (studio, projects, _) = Projects::boot(Some(store.clone()));
        let mut a = Tangents::with(studio, projects);
        a.dialogs = false;
        a
    };
    const KNOBS: [f32; 9] = [0.8, 0.6, 1.4, 0.9, 0.3, 0.7, 0.45, 0.0, 7.0];
    let mut a = boot();
    plainly(&mut a);
    send(&mut a, SuperMsg::Open);
    send(&mut a, SuperMsg::Key(KeyMsg::Toggle));
    send(&mut a, SuperMsg::Key(KeyMsg::Part(Part::Tab)));
    send(&mut a, SuperMsg::Bright);
    send(&mut a, SuperMsg::Dim);
    let shows = (a.super_ui.bright, a.super_ui.dim_off);
    send(&mut a, SuperMsg::Chromatic(true));
    send(&mut a, SuperMsg::Absolute(true));
    for (k, v) in Knob::ALL.into_iter().zip(KNOBS) {
        send(&mut a, SuperMsg::Knob(k, v));
    }
    send(&mut a, SuperMsg::KnobDone);
    send(&mut a, SuperMsg::Weight(false, Some(NameWeight::Bold)));
    send(&mut a, SuperMsg::Weight(true, Some(NameWeight::Light)));
    send(&mut a, SuperMsg::MidiIn);
    send(&mut a, SuperMsg::InkMode(InkMode::Fixed));
    send(&mut a, SuperMsg::Ink(PickerInput::Field(0.5, 0.7)));
    send(&mut a, SuperMsg::Ink(PickerInput::Release));
    let want = a.super_ui.look.clone();
    assert!(want.midi_in && want.panel && want.key_view == Part::Tab && want.chromatic && want.absolute && (want.root_weight, want.name_weight) == (Some(NameWeight::Bold), Some(NameWeight::Light)) && want.ink_mode == InkMode::Fixed && want.ink != "#ffffff");
    assert_eq!(Knob::ALL.map(|k| want.get(k)), KNOBS);
    let id = a.super_window().unwrap();
    let _ = a.update(Message::In(id, Box::new(Message::CloseRequested)));
    assert_eq!(a.super_ui.look, want, "closed: kept");
    drop(a);
    let a = boot();
    assert_eq!(a.super_ui.look, want, "after a restart");
    assert_eq!((a.super_ui.bright, a.super_ui.dim_off), shows);
}

#[test]
fn play_on_hover_sounds_a_chord_rested_on_here_too_and_the_info_keeps_it() {
    use crate::app::chord_panel::{DWELL, PanelMsg};
    let mut a = open();
    let e7 = From::Cell(cell(&a, 4, "7").chord);
    let rest = |a: &mut Tangents| {
        send(a, SuperMsg::Hover(e7.clone()));
        let _ = a.super_follow(Instant::now() + DWELL);
    };
    rest(&mut a);
    assert!(a.chords.panel.sound.is_none(), "switched off");
    let _ = a.update(Message::Chords(ChordMsg::Panel(PanelMsg::HoverPlay)));
    send(&mut a, SuperMsg::Hover(e7.clone()));
    assert!(a.chords.panel.sound.is_none() && a.super_waiting(), "not yet");
    let _ = a.super_follow(Instant::now() + DWELL);
    assert!(a.chords.panel.sound.is_some() && !a.super_waiting());
    send(&mut a, SuperMsg::HoverOut(e7.clone()));
    assert_eq!(a.super_info().chord, a.super_chord(&e7), "the last one");
    // One chosen in the main window shows here.
    let _ = a.update(Message::Chords(ChordMsg::Abs(triad(5, false))));
    assert_eq!(a.super_info().chord, Some(triad(5, false)));
}

#[test]
fn in_the_piano_room_the_options_are_its_documents_and_there_is_no_transition() {
    use crate::model::chords::Voicing;
    let mut a = open_in_room(None);
    send(&mut a, SuperMsg::RoomChords(ChordMsg::Voicing(Voicing::Full)));
    send(&mut a, SuperMsg::RoomChords(ChordMsg::Inversion(1)));
    let f = &a.super_meta().chords;
    assert_eq!((f.voicing, f.inversion), (Voicing::Full, 1));
    let main = &Scoped::main(&a.projects).meta.chords;
    assert_eq!((main.voicing, main.inversion), (Voicing::default(), 0), "not the project's");
    // The scale played up on the room's piano, a note at a time, and stopped.
    send(&mut a, SuperMsg::Key(KeyMsg::Preview));
    assert!(a.super_key_play().on && a.super_lit().is_none());
    send(&mut a, SuperMsg::Key(KeyMsg::Preview));
    assert!(!a.super_key_play().on && !a.super_live());
    let Ok(mut l) = crate::look::Look::new(a) else { return };
    for s in ["size=1440x1000", "window=super", "msg=super:panel"] {
        l.step(s).unwrap();
    }
    let texts = l.texts();
    assert!(texts.iter().any(|t| t == "display") && !texts.iter().any(|t| t == "transition"));
    press(&mut l, "click", "shell");
    assert_eq!(l.app.super_meta().chords.voicing, Voicing::Shell);
}

#[test]
fn from_c_the_keys_own_column_has_its_name_on_a_chip_of_its_colour() {
    let Some(mut l) = sheet(&["msg=colour-by:note"]) else { return };
    let _ = l.app.update(Message::SetRoot(9));
    // The colour just before the key's numeral, on its line.
    let ground = |l: &mut crate::look::Look| {
        let at = place_of(l, "I")[0];
        let (w, _, rgba) = l.pixels();
        let scale = w as f32 / 1440.0;
        let i = ((at.y * scale) as usize * w as usize + ((at.x - 5.0) * scale) as usize) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    let plain = ground(&mut l);
    send(&mut l.app, SuperMsg::Absolute(true));
    let want = crate::app::chords::root_ink(9).into_rgba8();
    let got = ground(&mut l);
    assert!(got != plain && got.iter().zip(&want).all(|(a, b)| a.abs_diff(*b) < 6), "{got:?}, {want:?}");
}

#[test]
fn every_weight_offered_is_a_face_of_its_own_and_only_the_bright_names_take_it() {
    use crate::app::super_view::font_weight;
    // Dark cells: not taken.
    let mut a = open();
    send(&mut a, SuperMsg::Weight(true, Some(NameWeight::Bold)));
    assert_eq!(a.super_ui.look, plain());
    let Some(mut l) = sheet(&["msg=colour-by:note"]) else { return };
    send(&mut l.app, SuperMsg::Bright);
    let plain = l.pixels();
    for name in [false, true] {
        let mut seen: Vec<_> = Vec::new();
        let has = crate::ui::theme::weights();
        for w in NameWeight::ALL.into_iter().filter(|w| has.iter().any(|f| f.weight == font_weight(*w))) {
            send(&mut l.app, SuperMsg::Weight(name, Some(w)));
            let p = l.pixels();
            assert!(!seen.contains(&p), "{w:?} is drawn as another");
            seen.push(p);
        }
        assert!(seen.contains(&plain), "regular is the default");
        send(&mut l.app, SuperMsg::Weight(name, None));
    }
}

// ---- the played row -----------------------------------------------------------------------------

fn played(a: &Tangents) -> Vec<Abs> {
    a.super_played().chords.iter().cloned().collect()
}

fn click_on(a: &mut Tangents, s: From) {
    send(a, SuperMsg::Press(s.clone()));
    send(a, SuperMsg::Click(s));
}

#[test]
fn chords_played_by_click_and_by_hover_collect_and_undo_leaves_them() {
    use crate::app::chord_panel::{DWELL, PanelMsg};
    let mut a = open();
    let (c, e7, f) = (cell(&a, 0, "major").chord, cell(&a, 4, "7").chord, cell(&a, 11, "major").chord);
    let rest = |a: &mut Tangents, s: From| {
        send(a, SuperMsg::Hover(s));
        let _ = a.super_follow(Instant::now() + DWELL);
    };
    click_on(&mut a, From::Cell(c.clone()));
    rest(&mut a, From::Cell(e7.clone()));
    assert_eq!(played(&a), std::slice::from_ref(&c), "hovered, not played");
    let _ = a.update(Message::Chords(ChordMsg::Panel(PanelMsg::HoverPlay)));
    rest(&mut a, From::Cell(e7.clone()));
    rest(&mut a, From::Cell(e7.clone()));
    click_on(&mut a, From::Cell(e7.clone()));
    assert_eq!(played(&a), [c.clone(), e7.clone()], "the same again: once");
    // From the scratchpad; not from the row itself.
    send(&mut a, SuperMsg::Add(f.clone()));
    assert_eq!(played(&a).len(), 2, "added, not played");
    click_on(&mut a, From::Pad(0));
    assert_eq!(played(&a), [c.clone(), e7, f]);
    click_on(&mut a, From::Played(0));
    rest(&mut a, From::Played(1));
    assert_eq!(played(&a).len(), 3);
    assert!(a.chosen_abs().is_some_and(|x| x.same(&c)), "but it plays");
    let _ = a.update(Message::Undo);
    assert_eq!(played(&a).len(), 3);
    // Closed and opened again it is still there.
    let id = a.super_window().unwrap();
    let _ = a.update(Message::In(id, Box::new(Message::CloseRequested)));
    send(&mut a, SuperMsg::Open);
    assert_eq!(played(&a).len(), 3);
}

#[test]
fn the_piano_rooms_played_row_is_its_own() {
    let mut a = open_in_room(None);
    let c = cell(&a, 0, "major").chord;
    click_on(&mut a, From::Cell(c.clone()));
    assert_eq!(played(&a), [c]);
    assert!(a.super_ui.played[0].chords.is_empty(), "not the project's");
}

#[test]
fn a_full_played_row_scrolls_and_a_new_chord_brings_the_newest_back() {
    let Some(mut l) = sheet(&["msg=super:played=120"]) else { return };
    let at = place_of(&mut l, "played")[0];
    let back = |l: &crate::look::Look| l.app.super_played().back;
    l.step(&format!("wheel=600,{},3", at.y + 24.0)).unwrap();
    let wheeled = back(&l);
    assert!(wheeled > 0, "the wheel over it");
    send(&mut l.app, SuperMsg::Back(1e6));
    let far = back(&l);
    assert!(far > wheeled && far < 120, "its first chips fill the row");
    send(&mut l.app, SuperMsg::Back(-2.0));
    assert_eq!(back(&l), far - 2);
    let c = cell(&l.app, 0, "13").chord;
    click_on(&mut l.app, From::Cell(c));
    assert_eq!(back(&l), 0);
}

#[test]
fn midi_in_reads_the_notes_held_and_not_what_the_sheet_plays() {
    let mut a = open();
    a.audition.stand_in_devices(&["keys"]);
    let port = a.audition.feed().ports().assign("keys");
    a.audition.held().hear(port, &[0x90, 64, 90]);
    assert!(a.midi_held().is_empty(), "off: nothing");
    send(&mut a, SuperMsg::MidiIn);
    assert_eq!(a.midi_held(), [64]);
    // The computer keyboard's and the clicked keys', on the instrument's channel.
    let channel = a.studio.audition_channel(a.preview_track().unwrap());
    a.audition.key_down(channel, 67, 90);
    assert_eq!(a.midi_held(), [64, 67]);
    a.audition.key_up(channel, 67);
    // A chord played from the sheet is not held; what a device holds under it is.
    let c = cell(&a, 0, "major").chord;
    click(&mut a, From::Cell(c));
    assert!(a.chords.panel.sound.is_some());
    assert_eq!(a.midi_held(), [64]);
    a.chord_preview_stop();
    a.audition.held().hear(port, &[0x80, 64, 0]);
    assert!(a.midi_held().is_empty());
}

#[test]
fn midi_in_follows_the_piano_rooms_keys_there() {
    let mut a = open_in_room(None);
    send(&mut a, SuperMsg::MidiIn);
    let Some(s) = a.room.sound.as_mut() else { return };
    s.down(60, 90);
    assert_eq!(a.midi_held(), [60]);
    if let Some(s) = a.room.sound.as_mut() {
        s.up(60);
    }
    assert!(a.midi_held().is_empty());
}

#[test]
fn midi_in_changes_the_picture_only_while_on_and_notes_are_held() {
    let Some(mut l) = sheet(&["msg=colour-by:note"]) else { return };
    for bright in [false, true] {
        l.app.super_ui.bright = bright;
        l.app.super_ui.look.midi_in = false;
        let plain = l.pixels();
        l.app.audition.held().hear(200, &[0x90, 60, 90]);
        assert!(l.pixels() == plain, "off: as it was");
        l.app.super_ui.look.midi_in = true;
        assert!(l.pixels() != plain);
        l.app.audition.held().hear(200, &[0x80, 60, 0]);
        l.app.super_ui.look.midi_in = false;
        assert!(l.pixels() == plain);
    }
}

// ---- the defaults, "advanced", the lines ----------------------------------------------------------

#[test]
fn a_fresh_sheet_is_bright_chromatic_undimmed_its_panel_open_and_older_settings_keep() {
    use crate::model::project::Prefs;
    let u = SuperUi::new(&Prefs::default());
    assert!(u.bright && u.dim_off && u.look.panel && u.look.chromatic && u.look.midi_in && !u.advanced);
    // A file without the keys: the same; one that has them keeps its own.
    let read = |s: &str| SuperUi::new(&serde_json::from_str::<Prefs>(s).unwrap());
    let none = read("{}");
    assert_eq!((none.bright, none.dim_off, &none.look), (true, true, &SheetLook::default()));
    let old = read(r#"{"super_dim_off":false,"super_bright":false,"super_look":{"panel":false,"chromatic":false,"global_dim":0.0,"font":1.3,"root_shade":0.2}}"#);
    assert!(!old.bright && !old.dim_off && !old.look.panel && !old.look.chromatic);
    assert_eq!((old.look.global_dim, old.look.font, old.look.root_shade), (0.0, 1.3, 0.2));
    assert_eq!((old.look.line_h, old.look.line_v), (1.0, 1.0), "from before the lines: the default");
    let set = read(r#"{"super_look":{"line_h":3.0,"line_v":0.5}}"#).look;
    assert_eq!((set.line_h, set.line_v), (3.0, 0.5), "set: kept");
    // Switched off they stay off (written), on by default they are left out.
    let kept = |p: &Prefs| serde_json::to_string(p).unwrap();
    assert!(!kept(&Prefs::default()).contains("super_"));
    let off = Prefs { super_bright: false, super_dim_off: false, super_look: plain(), ..Prefs::default() };
    let back = read(&kept(&off));
    assert_eq!((back.bright, back.dim_off, back.look), (false, false, plain()), "the labels' own weights too");
}

#[test]
fn the_lines_go_to_nothing_and_by_default_are_a_point() {
    use crate::app::super_view::{cell_w, row_heights};
    let d = SheetLook::default();
    assert_eq!((d.line_h, d.line_v, d.round()), (1.0, 1.0, 1.0));
    // Further apart the corners are the app's blocks', no rounder.
    assert_eq!(SheetLook { line_h: 9.0, line_v: 6.0, ..d }.round(), crate::ui::theme::BLOCK_RADIUS);
    assert_eq!(cell_w(970.0, 3.0), 73.0);
    // At nothing the rows fill the room by themselves, the columns all but a point each.
    assert_eq!(row_heights(700.0, 21, 0.0).sum::<f32>(), 700.0);
    assert_eq!(cell_w(970.0, 0.0), 76.0);
    // Moved with the cells dark too, kept within their range.
    let mut a = open();
    for (k, v, is) in [(Knob::LineH, 0.0, 0.0), (Knob::LineV, 99.0, super_chords::LINE_MOST)] {
        send(&mut a, SuperMsg::Knob(k, v));
        assert_eq!(a.super_ui.look.get(k), is);
    }
    assert_eq!(a.super_ui.look.round(), 0.0);
    send(&mut a, SuperMsg::KnobReset(Knob::LineH));
    assert_eq!(a.super_ui.look.line_h, 1.0);
}

/// Touching, nothing of the ground shows between two cells of either look; apart, it does.
#[test]
fn at_nothing_the_cells_touch_in_both_looks() {
    let Some(mut l) = sheet(&["msg=colour-by:note"]) else { return };
    for bright in [false, true] {
        l.app.super_ui.bright = bright;
        // Down the middle of a cell's left end: how many rows of pixels are the ground's.
        let ground = |l: &mut crate::look::Look, line: f32| {
            (l.app.super_ui.look.line_h, l.app.super_ui.look.line_v) = (line, line);
            // (The rows' labels: the title's line above may say "major" too.)
            let mut row = |w: &str| place_of(l, w).into_iter().filter(|p| p.x < 74.0).max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
            let (from, to) = (row("major"), row("minor"));
            let (w, _, rgba) = l.pixels();
            let scale = w as f32 / 1440.0;
            let px = |x: f32, y: f32| {
                let i = ((y * scale) as usize * w as usize + (x * scale) as usize) * 4;
                [rgba[i], rgba[i + 1], rgba[i + 2]]
            };
            let bare = px(20.0, from.y);
            (0..((to.y - from.y) * scale) as usize).filter(|k| px(90.0, from.y + *k as f32 / scale) == bare).count()
        };
        assert_eq!(ground(&mut l, 0.0), 0, "bright {bright}: touching");
        assert!(ground(&mut l, 6.0) > 4, "bright {bright}: apart");
    }
}

#[test]
fn advanced_is_folded_at_first_and_scrolls_into_view_as_it_opens() {
    let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else { return };
    for s in ["size=1440x900", "window=super"] {
        l.step(s).unwrap();
    }
    let inside = ["horizontal lines", "vertical lines", "dim strength", "global dim", "root shade", "mix shade", "font size", "root weight", "name weight", "font colour", "dark tint", "flip threshold"];
    for w in inside {
        assert!(place_of(&mut l, w).is_empty(), "{w}: folded");
    }
    for w in ["start", "colours", "advanced"] {
        assert_eq!(place_of(&mut l, w).len(), 1, "{w}: always there");
    }
    struct Down(f32);
    impl iced::advanced::widget::Operation for Down {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
            operate(self);
        }
        fn scrollable(&mut self, _: Option<&iced::advanced::widget::Id>, _: iced::Rectangle, _: iced::Rectangle, by: iced::Vector, _: &mut dyn iced::advanced::widget::operation::Scrollable) {
            self.0 = self.0.max(by.y);
        }
    }
    send(&mut l.app, SuperMsg::Advanced);
    l.settle(&[]);
    let mut d = Down(0.0);
    l.operate(&mut d);
    assert!(d.0 > 0.0, "scrolled to show it");
    let last = place_of(&mut l, "flip threshold")[0].y;
    assert!(last - d.0 < 900.0, "its last row in the window: {last} less {}", d.0);
    assert!(inside.iter().all(|w| place_of(&mut l, w).len() == 1));
}
