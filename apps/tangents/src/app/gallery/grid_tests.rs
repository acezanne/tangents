//! The welcome grid: every project in it, its header, its filter, keys and scrolling, and how much
//! of a long list is built.

use super::super::fixtures;
use super::*;
use crate::app::projects::Projects;
use crate::look::Look;
use crate::model::project::Store;
use iced::Rectangle;
use iced::advanced::widget::{Id, Operation};

/// The welcome screen over `n` projects, blue harbour 1 the newest … (see `fixtures::many`).
fn welcome(n: usize) -> Option<(Look, crate::tempdir::TempDir)> {
    let dir = crate::tempdir::TempDir::new("tangents-grid");
    let (studio, projects, _) = Projects::boot(Some(Store::new(dir.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    let _ = a.update(Message::NewProject);
    a.projects.rename("the first");
    a.projects.save(&mut a.studio).unwrap();
    let have = a.projects.store.as_ref().unwrap().list().len();
    fixtures::many(&mut a, n - have).unwrap();
    let mut l = Look::new(a).ok()?;
    l.app.welcome_as_at_start();
    l.step("size=960x640").unwrap();
    Some((l, dir))
}

#[derive(Default)]
struct Seen {
    tiles: Vec<Rectangle>,
    head: Option<Rectangle>,
    buttons: Option<Rectangle>,
    texts: Vec<(String, Rectangle)>,
    room: Option<Rectangle>,
}

impl Operation for Seen {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(tile::GRID_ID)) {
            self.tiles.push(bounds);
        } else if id == Some(&Id::new(HEAD_ID)) {
            self.head = Some(bounds);
        } else if id == Some(&Id::new(super::super::BUTTONS_ID)) {
            self.buttons = Some(bounds);
        } else if id == Some(&Id::new(entry::WORDS_ID)) {
            self.room = Some(bounds);
        }
    }
    fn text(&mut self, _: Option<&Id>, bounds: Rectangle, s: &str) {
        self.texts.push((s.to_string(), bounds));
    }
}

fn seen(l: &mut Look) -> Seen {
    let mut s = Seen::default();
    l.operate(&mut s);
    s
}

fn names(a: &Tangents) -> Vec<String> {
    let name = |id: &str| a.gallery.listed.iter().find(|l| l.id() == id).map(|l| l.name().to_string());
    a.gallery_cells().iter().filter_map(|c| if let Slot::Project(id) = c { name(id) } else { None }).collect()
}

/// The highlighted project's name.
fn lit(a: &Tangents) -> Option<String> {
    match a.gallery_cells().get(a.gallery.focus)? {
        Slot::Project(id) => a.gallery.listed.iter().find(|l| l.id() == id).map(|l| l.name().to_string()),
        Slot::New => None,
    }
}

#[test]
fn a_row_is_scrolled_into_sight_by_the_least_that_does() {
    assert_eq!(into_sight(0, 0.0, 600.0), None);
    assert_eq!(into_sight(1, 0.0, 600.0), None, "two rows fit");
    assert_eq!(into_sight(2, 0.0, 600.0), Some(3.0 * ROW_H - 600.0), "its end at the foot");
    assert_eq!(into_sight(1, 2.0 * ROW_H, 600.0), Some(ROW_H), "its top at the top");
    assert_eq!(into_sight(3, 0.0, 100.0), Some(3.0 * ROW_H), "taller than the room: its top");
}

#[test]
fn every_project_is_listed_and_only_the_rows_in_sight_are_built() {
    let Some((mut l, _dir)) = welcome(150) else { return };
    assert_eq!(names(&l.app).len(), 150, "all of them");
    let s = seen(&mut l);
    // 960 × 640: two columns; the entries, and at most four rows of two.
    assert!(s.tiles.len() <= 3 + 8, "{} tiles built", s.tiles.len());
    // Down through every row by the keyboard: the highlight always whole in sight.
    let rows = 151usize.div_ceil(2);
    for _ in 0..rows {
        l.step("key=down").unwrap();
        let (row, g) = (l.app.gallery.focus / 2, &l.app.gallery);
        let y = row as f32 * ROW_H - g.scroll;
        assert!(y >= -0.6 && y + ROW_H <= g.shown_h.get() + 0.6, "row {row} at {y} of {}", g.shown_h.get());
    }
    assert_eq!(l.app.gallery.focus, 150, "the last one");
    let s = seen(&mut l);
    assert!(s.tiles.len() <= 3 + 8 && s.texts.iter().any(|t| Some(&t.0) == lit(&l.app).as_ref()), "the last is drawn");
    // And back up at once.
    for _ in 0..rows {
        l.step("key=up").unwrap();
    }
    assert_eq!((l.app.gallery.focus, l.app.gallery.scroll), (0, 0.0));
}

#[test]
fn the_wheel_scrolls_and_the_rows_under_it_are_built() {
    let Some((mut l, _dir)) = welcome(60) else { return };
    for _ in 0..40 {
        l.step("wheel=600,500,-10").unwrap();
    }
    assert!(l.app.gallery.scroll > ROW_H * 10.0, "{}", l.app.gallery.scroll);
    let last = names(&l.app).pop().unwrap();
    assert!(seen(&mut l).texts.iter().any(|t| t.0 == last), "the last project at the end");
}

#[test]
fn a_key_that_scrolls_keeps_the_highlight_from_a_resting_pointer() {
    let Some((mut l, _dir)) = welcome(40) else { return };
    l.step("move=600,500").unwrap();
    for n in 1..=5 {
        let at = l.app.gallery.focus;
        l.step("key=down").unwrap();
        assert_eq!(l.app.gallery.focus, at + 2, "down {n}");
    }
    // The pointer moves again: the highlight is its tile's.
    let at = l.app.gallery.focus;
    l.step("move=600,470").unwrap();
    l.step("move=605,420").unwrap();
    let s = seen(&mut l);
    let under = s.buttons.expect("the highlighted tile's buttons");
    assert!(l.app.gallery.keyed.is_none() && l.app.gallery.focus != at);
    assert!((under.x + under.width - 600.0).abs() < tile::TILE_W, "{under:?}");
}

#[test]
fn the_header_spans_the_projects_and_stands_off_the_entries() {
    let Some((mut l, _dir)) = welcome(12) else { return };
    for (size, w) in [("960x640", 960.0), ("1440x900", 1440.0)] {
        l.step(&format!("size={size}")).unwrap();
        let s = seen(&mut l);
        let head = s.head.expect("the header");
        let left = s.tiles.iter().map(|r| r.x).fold(f32::MAX, f32::min);
        let projects = s.tiles.iter().filter(|r| r.x > left + 1.0);
        let first = projects.clone().map(|r| r.x).fold(f32::MAX, f32::min);
        assert!((head.x - first).abs() < 0.6 && (head.x + head.width - super::super::grid_right(w)).abs() < 0.6, "{size}: {head:?} from {first}");
        // Twice the gap between two projects.
        assert!((first - (left + tile::TILE_W) - 2.0 * GAP).abs() < 0.6, "{size}: {left} {first}");
        assert!(s.tiles.iter().all(|r| r.y >= head.y + head.height - 0.6));
        assert!(s.texts.iter().any(|t| t.0 == "your projects") && s.texts.iter().any(|t| t.0 == "12"));
        assert!(!s.texts.iter().any(|t| t.0.contains("all projects") || t.0.contains("recent")));
    }
    // With no project at all: the first run's welcome, no search.
    let Ok(mut l) = Look::new(Tangents::boot_welcome(None)) else { return };
    l.step("key=/").unwrap();
    assert!(!l.app.gallery.finding && !seen(&mut l).texts.iter().any(|t| t.0 == "your projects"));
}

#[test]
fn the_piano_rooms_words_are_in_the_middle_of_its_lower_half_and_read_on_the_rooms_colour() {
    let Some((mut l, _dir)) = welcome(4) else { return };
    let s = seen(&mut l);
    let w = s.room.expect("its words");
    let t = s.tiles.iter().find(|t| t.contains(w.center())).expect("its tile");
    assert!((w.center_x() - t.center_x()).abs() < 0.6 && (w.center_y() - (t.y + 1.5 * tile::HALF_H)).abs() < 0.6, "{w:?} in {t:?}");
    // The piano stands midway between the tile's top and them.
    let (top, foot) = crate::ui::room3d::still_piano(iced::Size::new(tile::TILE_W - 2.0 * tile::EDGE, tile::GRID_H - 2.0 * tile::EDGE));
    let (over, under) = (top + tile::EDGE, w.y - t.y - foot - tile::EDGE);
    assert!(over > 0.0 && (over - under).abs() < 2.0, "{over} over the piano, {under} under it");
    for p in [theme::Palette::DARK, theme::Palette::LIGHT] {
        theme::install(p);
        let bg = Tangents::room_default_scene().bg;
        for ink in [theme::text(), theme::text_dim()] {
            assert!(theme::contrast(theme::over(ink, bg), bg) >= 4.5);
        }
    }
    theme::install(theme::Palette::DARK);
}

#[test]
fn the_highlighted_tiles_buttons_are_in_its_bottom_right_corner() {
    let Some((mut l, _dir)) = welcome(4) else { return };
    let s = seen(&mut l);
    let b = s.buttons.expect("the buttons");
    let t = s.tiles.iter().find(|t| t.contains(b.center())).expect("their tile");
    assert_eq!((b.width <= tile::BUTTONS_W, b.height), (true, tile::BUTTONS_H));
    assert!(
        (t.x + t.width - tile::WORDS_PAD - (b.x + b.width)).abs() < 0.6 && (t.y + t.height - tile::WORDS_PAD + 1.0 - (b.y + b.height)).abs() < 0.6,
        "{b:?} in {t:?}"
    );
    // They act: the dots open the menu.
    l.step(&format!("click={},{}", b.x + b.width - 8.0, b.center_y())).unwrap();
    assert!(l.app.gallery.menu.is_some() && l.app.gallery.welcome.is_some());
}

#[test]
fn typing_narrows_the_projects_the_arrows_go_over_them_and_escape_brings_all_back() {
    let Some((mut l, _dir)) = welcome(60) else { return };
    let all = names(&l.app);
    l.step("key=/").unwrap();
    assert!(l.app.gallery.finding && l.app.gallery.filter.is_empty(), "open, the slash not typed");
    // Letters that are shortcuts are only typed (n: new, r: rename, e: versions).
    l.step("type=garden").unwrap();
    assert_eq!(l.app.gallery.filter, "garden");
    let found = names(&l.app);
    assert!(found.len() > 4 && found.len() < 20 && found.iter().all(|n| n.contains("garden")), "{found:?}");
    assert!(!l.app.gallery_cells().contains(&Slot::New));
    assert_eq!(lit(&l.app), found.first().cloned(), "the first found is lit");
    // Left and right are the field's until an arrow has gone into the tiles.
    l.step("key=right").unwrap();
    assert_eq!(l.app.gallery.focus, 0);
    l.step("key=down").unwrap();
    l.step("key=right").unwrap();
    assert_eq!(lit(&l.app), found.get(3).cloned());
    l.step("key=up").unwrap();
    let at = lit(&l.app);
    assert_eq!(at, found.get(1).cloned());
    l.step("key=escape").unwrap();
    assert!(!l.app.gallery.finding && l.app.gallery.welcome.is_some());
    assert_eq!((names(&l.app), lit(&l.app)), (all.clone(), at), "all of them, the same one lit");
    // By key; cmd f opens it too; enter opens what is lit.
    l.step("key=cmd+f").unwrap();
    l.step("type=a min").unwrap();
    assert_eq!(names(&l.app).len(), 60, "all in a minor");
    l.step("key=escape").unwrap();
    l.step("key=/").unwrap();
    l.step("type=blue harbour").unwrap();
    let want = lit(&l.app).unwrap();
    l.step("key=enter").unwrap();
    assert!(l.app.gallery.welcome.is_none() && l.app.projects.meta.name == want, "{want}");
}

#[test]
fn a_filter_emptied_or_finding_nothing_does_no_harm() {
    let Some((mut l, _dir)) = welcome(8) else { return };
    let all = names(&l.app);
    l.step("key=/").unwrap();
    l.step("type=zzz").unwrap();
    assert!(l.app.gallery_cells().is_empty() && seen(&mut l).texts.iter().any(|t| t.0 == "no matches"));
    for k in ["down", "right", "tab", "enter"] {
        l.step(&format!("key={k}")).unwrap();
    }
    assert!(l.app.gallery.welcome.is_some(), "nothing to open");
    // Backspace past the start empties it and deletes no project; the list is whole again.
    for _ in 0..8 {
        l.step("key=backspace").unwrap();
    }
    assert!(l.app.gallery.finding && l.app.gallery.filter.is_empty() && l.app.delete_armed.is_none());
    assert_eq!(names(&l.app), all);
    // Nor with the focus out of the field.
    let _ = l.app.welcome_key(&iced::keyboard::Event::KeyPressed {
        key: Key::Named(Named::Backspace),
        modified_key: Key::Named(Named::Backspace),
        physical_key: iced::keyboard::key::Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
        location: iced::keyboard::Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    });
    assert!(l.app.delete_armed.is_none());
}

/// How long a long list takes (`--ignored --nocapture`): listing it again, and a frame.
#[test]
#[ignore = "a measurement"]
fn how_long_a_long_list_takes() {
    for n in [12, 150, 500] {
        let Some((mut l, _dir)) = welcome(n) else { return };
        l.app.gallery.previews.clear();
        let t = std::time::Instant::now();
        l.app.gallery_refresh();
        let refresh = t.elapsed();
        let t = std::time::Instant::now();
        for _ in 0..50 {
            l.move_once(iced::Point::new(5.0, 5.0));
        }
        eprintln!("{n} projects: listed again with no picture kept in {refresh:?}; a frame {:?}", t.elapsed() / 50);
    }
}
