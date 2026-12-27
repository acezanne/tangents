use super::*;
use crate::model::project::Store;
use iced::keyboard::{Key, key::Named};

#[test]
fn the_highlight_moves_across_rows_and_stops_at_the_ends() {
    let k = |n: Named| Key::Named(n);
    // Seven cells, three across: rows 0 1 2 / 3 4 5 / 6.
    assert_eq!(moved(2, 7, 3, &k(Named::ArrowRight), false), Some(3), "right at a row's end: the next row");
    assert_eq!(moved(6, 7, 3, &k(Named::ArrowRight), false), Some(6), "the last stays");
    assert_eq!(moved(0, 7, 3, &k(Named::ArrowLeft), false), Some(0));
    assert_eq!(moved(1, 7, 3, &k(Named::ArrowDown), false), Some(4));
    assert_eq!(moved(4, 7, 3, &k(Named::ArrowDown), false), Some(6), "down to a short last row: its last cell");
    assert_eq!(moved(6, 7, 3, &k(Named::ArrowDown), false), Some(6));
    assert_eq!(moved(4, 7, 3, &k(Named::ArrowUp), false), Some(1));
    assert_eq!(moved(1, 7, 3, &k(Named::ArrowUp), false), Some(1));
    assert_eq!((moved(4, 7, 3, &k(Named::Home), false), moved(1, 7, 3, &k(Named::End), false)), (Some(0), Some(6)));
    assert_eq!(moved(6, 7, 3, &k(Named::Tab), false), Some(0), "tab goes round");
    assert_eq!(moved(0, 7, 3, &k(Named::Tab), true), Some(6));
    assert_eq!(moved(0, 7, 3, &Key::Character("a".into()), false), None);
}

#[test]
fn the_filter_matches_every_word_in_any_case() {
    assert!(matches("Night Drive", "night"));
    assert!(matches("night drive", "DRI nig"));
    assert!(!matches("night drive", "day"));
    assert!(matches("anything", ""));
}

/// An app with a store of projects in a temp folder.
fn app_with_projects() -> (Tangents, crate::tempdir::TempDir) {
    let dir = crate::tempdir::TempDir::new("tangents-gallery");
    let store = Store::new(dir.to_path_buf());
    let (studio, projects, _) = super::super::projects::Projects::boot(Some(store));
    let mut a = Tangents::with(studio, projects);
    a.projects.placeholder = true;
    for name in ["one", "two", "three"] {
        let _ = a.update(Message::NewProject);
        a.name_text = name.into();
        a.projects.rename(name);
        a.projects.save(&mut a.studio).unwrap();
    }
    (a, dir)
}

#[test]
fn the_welcome_screen_highlights_the_newest_and_enter_opens_it() {
    let (mut a, _dir) = app_with_projects();
    let open = a.projects.meta.id.clone();
    let store = a.projects.store.clone().unwrap();
    // Make "two" the newest.
    let two = store.entries().iter().find(|l| l.name() == "two").unwrap().id().to_string();
    let mut m = store.read(&two).unwrap();
    m.updated += 1000;
    store.write(&m).unwrap();
    a.welcome_as_at_start();
    assert!(a.projects.placeholder && a.gallery.welcome.is_some());
    assert_eq!(a.gallery_cells()[a.gallery.focus], Slot::Project(two.clone()), "the newest is highlighted");
    // Nothing behind acts on keys: space opens the highlight rather than playing.
    let press = |k: Key| iced::keyboard::Event::KeyPressed {
        key: k.clone(),
        modified_key: k,
        physical_key: iced::keyboard::key::Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::empty(),
        text: None,
        repeat: false,
    };
    let _ = a.update(Message::Key(press(Key::Named(Named::ArrowRight))));
    assert_ne!(a.gallery_cells()[a.gallery.focus], Slot::Project(two.clone()));
    let _ = a.update(Message::Key(press(Key::Named(Named::ArrowLeft))));
    let _ = a.update(Message::Key(press(Key::Named(Named::Enter))));
    assert_eq!(a.projects.meta.id, two);
    assert!(a.gallery.welcome.is_none() && !a.projects.placeholder);
    // The stand-in was never saved: still three projects (and the one opened before).
    assert_eq!(store.entries().len(), 3, "{open}");
}

#[test]
fn the_stand_in_is_never_saved_and_new_makes_a_real_project() {
    let (mut a, _dir) = app_with_projects();
    let store = a.projects.store.clone().unwrap();
    a.welcome_as_at_start();
    let stand_in = a.projects.meta.id.clone();
    assert!(a.projects.save(&mut a.studio).is_ok());
    assert!(!store.dir(&stand_in).exists(), "not written");
    a.gallery_new();
    assert!(!a.projects.placeholder && a.gallery.welcome.is_none());
    a.projects.save(&mut a.studio).unwrap();
    assert_eq!(store.entries().len(), 4);
}

#[test]
fn a_damaged_project_is_listed_and_not_opened() {
    let (mut a, _dir) = app_with_projects();
    let store = a.projects.store.clone().unwrap();
    let bad = project::new_id();
    std::fs::create_dir_all(store.dir(&bad)).unwrap();
    std::fs::write(store.dir(&bad).join(project::META_FILE), "{ nope").unwrap();
    a.gallery_refresh();
    assert!(a.gallery.listed.iter().any(|l| matches!(l, Listed::Damaged { id, .. } if *id == bad)));
    let open = a.projects.meta.id.clone();
    let _ = a.update(Message::Gallery(GalleryMsg::Open(bad)));
    assert_eq!(a.projects.meta.id, open, "still the one open");
}

#[test]
fn renaming_another_project_writes_its_name() {
    let (mut a, _dir) = app_with_projects();
    let store = a.projects.store.clone().unwrap();
    let one = store.entries().iter().find(|l| l.name() == "one").unwrap().id().to_string();
    let _ = a.update(Message::Gallery(GalleryMsg::Rename(one.clone())));
    let _ = a.update(Message::Gallery(GalleryMsg::RenameInput("first".into())));
    let _ = a.update(Message::Gallery(GalleryMsg::RenameDone));
    assert_eq!(store.read(&one).unwrap().name, "first");
}

fn press(k: Key) -> iced::keyboard::Event {
    iced::keyboard::Event::KeyPressed {
        key: k.clone(),
        modified_key: k,
        physical_key: iced::keyboard::key::Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::empty(),
        text: None,
        repeat: false,
    }
}

/// "one" with versions: one ── v2 ── v4, one ── v3; `updated` set so v3 is the newest.
fn with_versions(a: &mut Tangents) -> (String, [String; 3]) {
    let store = a.projects.store.clone().unwrap();
    let one = store.entries().iter().find(|l| l.name() == "one").unwrap().id().to_string();
    let v2 = store.new_version(&one, &project::new_id(), "one v2").unwrap().id;
    let v3 = store.new_version(&one, &project::new_id(), "one v3").unwrap().id;
    let v4 = store.new_version(&v2, &project::new_id(), "one v4").unwrap().id;
    let newest = store.entries().iter().map(Listed::updated).max().unwrap();
    for (id, later) in [(&one, 1), (&v2, 2), (&v4, 3), (&v3, 10)] {
        let mut m = store.read(id).unwrap();
        m.updated = newest + later;
        store.write(&m).unwrap();
    }
    (one, [v2, v3, v4])
}

#[test]
fn a_family_shows_once_by_its_newest_version_and_unfolds_in_tree_order() {
    let (mut a, _dir) = app_with_projects();
    let (one, [v2, v3, v4]) = with_versions(&mut a);
    a.welcome_as_at_start();
    let cells = a.gallery_cells();
    let ids: Vec<String> = cells.iter().filter_map(|c| if let Slot::Project(id) = c { Some(id.clone()) } else { None }).collect();
    assert_eq!(ids.len(), 3, "the family once, and two and three");
    assert_eq!(ids[0], v3, "led by its newest version, sorted by it");
    assert_eq!(a.gallery_cells()[a.gallery.focus], Slot::Project(v3.clone()));
    // "e" shows the others after it, in tree order (a parent before its versions).
    let _ = a.update(Message::Key(press(Key::Character("e".into()))));
    let ids: Vec<String> = a.gallery_cells().iter().filter_map(|c| if let Slot::Project(id) = c { Some(id.clone()) } else { None }).collect();
    assert_eq!(ids[..4], [v3.clone(), one.clone(), v2.clone(), v4.clone()]);
    // The highlight moves onto a version; "e" folds the family, the highlight back on it.
    let _ = a.update(Message::Key(press(Key::Named(Named::ArrowRight))));
    assert_eq!(a.gallery_cells()[a.gallery.focus], Slot::Project(one.clone()));
    let _ = a.update(Message::Key(press(Key::Character("e".into()))));
    assert_eq!(a.gallery_cells()[a.gallery.focus], Slot::Project(v3.clone()));
    assert_eq!(a.gallery_cells().len(), 4);
}

#[test]
fn a_version_names_its_parent_by_id_renamed_or_deleted() {
    let (mut a, _dir) = app_with_projects();
    let store = a.projects.store.clone().unwrap();
    let (one, [v2, _, v4]) = with_versions(&mut a);
    a.gallery_refresh();
    let lineage = |a: &Tangents, id: &str| {
        let m = store.read(id).unwrap();
        a.parent_name(m.lineage.as_ref().unwrap())
    };
    assert_eq!(lineage(&a, &v2), "one");
    let mut m = store.read(&one).unwrap();
    m.name = "first".into();
    store.write(&m).unwrap();
    a.gallery_refresh();
    assert_eq!(lineage(&a, &v2), "first", "renamed: the new name");
    store.delete(&v2).unwrap();
    a.gallery_refresh();
    assert_eq!(lineage(&a, &v4), "one v2 (deleted)");
    // Still in the family: the tree goes on without it.
    let f = a.family_of(&v4).unwrap();
    assert_eq!(f.len(), 3);
    assert_eq!(f.nodes[f.index(&v4).unwrap()].depth, 0, "its parent gone: a root of the family");
}

#[test]
fn new_version_names_it_after_the_family_and_records_it() {
    let (mut a, _dir) = app_with_projects();
    let store = a.projects.store.clone().unwrap();
    let (one, _) = with_versions(&mut a);
    // The message's work, as the task does it.
    let _ = a.update(Message::CopyProject(one.clone()));
    assert!(a.projects.copying);
    let all = store.list();
    let family: Vec<String> = all.iter().filter(|p| p.family() == one).map(|p| p.name.clone()).collect();
    let names: Vec<String> = all.iter().map(|p| p.name.clone()).collect();
    assert_eq!(project::Store::version_name("one", &family, &names), "one v5");
}

#[test]
fn the_first_column_holds_the_piano_room_the_manual_then_an_inert_tutorial() {
    use super::entry::{ENTRIES, Entry, MANUAL_URL};
    use crate::app::credits::CreditsMsg;
    assert_eq!(ENTRIES, [Entry::Room, Entry::Manual, Entry::Tutorial]);
    assert!(matches!(Entry::Room.action(), Some(Message::Room(crate::app::piano_room::RoomMsg::Enter))));
    assert!(matches!(Entry::Manual.action(), Some(Message::Credits(CreditsMsg::Link(url))) if url == MANUAL_URL));
    assert_eq!(MANUAL_URL, "https://tangents-beta.netlify.app/manual/");
    assert!(!Entry::Manual.caption().contains("soon") && !Entry::Manual.tip().contains("soon"));
    assert!(Entry::Tutorial.action().is_none(), "no action");
    assert_eq!((Entry::Tutorial.caption(), Entry::Tutorial.tip()), ("soon", "coming soon"));
    assert!(ENTRIES.iter().all(|e| e.label() == e.label().to_lowercase()));
}

#[test]
fn the_keyboard_reaches_the_piano_room_tile_and_enter_opens_the_room() {
    let (mut a, _dir) = app_with_projects();
    a.welcome_as_at_start();
    let n = a.gallery_cells().len();
    let _ = a.update(Message::Gallery(GalleryMsg::Focus(0)));
    let _ = a.update(Message::Key(press(Key::Named(Named::ArrowLeft))));
    assert!(a.gallery.entry, "left from the first cell: the piano room's tile");
    let _ = a.update(Message::Key(press(Key::Named(Named::ArrowRight))));
    assert!(!a.gallery.entry && a.gallery.focus == 0, "right: back to the first cell");
    // Tab goes round through it.
    let _ = a.update(Message::Gallery(GalleryMsg::Focus(n - 1)));
    let _ = a.update(Message::Key(press(Key::Named(Named::Tab))));
    assert!(a.gallery.entry, "tab from the last cell");
    let _ = a.update(Message::Key(press(Key::Named(Named::Tab))));
    assert!(!a.gallery.entry && a.gallery.focus == 0);
    // The other keys still move among the cells.
    let _ = a.update(Message::Key(press(Key::Named(Named::ArrowRight))));
    assert_eq!(a.gallery.focus, 1);
    let _ = a.update(Message::Key(press(Key::Named(Named::ArrowLeft))));
    let _ = a.update(Message::Key(press(Key::Named(Named::ArrowLeft))));
    assert!(a.gallery.entry);
    let _ = a.update(Message::Key(press(Key::Named(Named::Enter))));
    assert!(a.room.open, "enter on it: the piano room");
}

#[test]
fn the_entry_column_is_left_of_the_projects_and_the_piano_and_manual_tiles_act() {
    let Ok(mut l) = crate::look::Look::new(Tangents::boot_welcome(None)) else { return };
    for (size, w) in [("size=1440x900", 1440.0), ("size=960x640", 960.0)] {
        l.step(size).unwrap();
        // The projects' columns: one fewer than the tiles across.
        let total = (((w - 80.0 - super::ENTRY_GAP) / (tile::TILE_W + GAP)).floor() as usize).clamp(2, 5);
        assert_eq!(l.app.gallery.cols.get(), total - 1, "{size}");
    }
    // The entries: the leftmost tiles, top to bottom (a window tall enough for all three).
    l.step("size=960x1200").unwrap();
    l.settle(&[]);
    let mut tiles = Tiles::default();
    l.operate(&mut tiles);
    let left = tiles.0.iter().map(|r| r.x).fold(f32::INFINITY, f32::min);
    let mut at: Vec<iced::Point> = tiles.0.iter().filter(|r| r.x == left).map(iced::Rectangle::center).collect();
    at.sort_by(|a, b| a.y.total_cmp(&b.y));
    let [room, manual, tutorial] = at[..] else { panic!("three entries: {at:?}") };
    let go = |verb: &str, p: iced::Point| format!("{verb}={},{}", p.x, p.y);
    l.step(&go("move", room)).unwrap();
    assert!(l.app.gallery.entry, "the pointer lights the piano room's tile");
    // The tutorial does nothing; the manual opens in the browser (here only remembered) and
    // leaves the screen as it is.
    l.step(&go("click", tutorial)).unwrap();
    assert!(l.app.credits.opener.shown().is_empty(), "the tutorial's tile is inert");
    l.step(&go("click", manual)).unwrap();
    assert_eq!(l.app.credits.opener.shown(), [std::path::PathBuf::from(super::entry::MANUAL_URL)]);
    assert!(!l.app.room.open && l.app.gallery.welcome.is_some());
    l.step(&go("click", room)).unwrap();
    assert!(l.app.room.open, "the piano tile opens the room");
}

/// Every welcome tile's frame (in the window).
#[derive(Default)]
struct Tiles(Vec<iced::Rectangle>);

impl iced::advanced::widget::Operation for Tiles {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle) {
        if id == Some(&iced::advanced::widget::Id::new(tile::GRID_ID)) {
            self.0.push(bounds);
        }
    }
}

/// At both sizes the welcome screen's tiles (the entries, the new project, the projects) share
/// one height.
#[test]
fn in_the_window_every_welcome_tile_is_as_tall_as_the_others() {
    let (a, _dir) = app_with_projects();
    let Ok(mut l) = crate::look::Look::new(a) else { return };
    l.app.welcome_as_at_start();
    for size in ["960x640", "1440x900"] {
        l.step(&format!("size={size}")).unwrap();
        l.settle(&[]);
        let mut tiles = Tiles::default();
        l.operate(&mut tiles);
        eprintln!("{size}: {:?}", tiles.0.iter().map(|r| r.height).collect::<Vec<_>>());
        // The three entries, the new project and the three projects.
        assert_eq!(tiles.0.len(), 7, "{size}: {:?}", tiles.0);
        assert!(tiles.0.iter().all(|r| (r.height - tile::GRID_H).abs() < 0.01), "{size}: one height: {:?}", tiles.0);
    }
}

/// The glow pad's right edge is the tiles' at every width, with folded families in the row too.
#[test]
fn in_the_window_the_glow_pad_ends_where_the_tiles_do() {
    let (a, _dir) = app_with_projects();
    let Ok(mut l) = crate::look::Look::new(a) else { return };
    l.app.welcome_as_at_start();
    for (size, w) in [("960x640", 960.0), ("1150x700", 1150.0), ("1440x900", 1440.0), ("1920x1080", 1920.0)] {
        l.step(&format!("size={size}")).unwrap();
        l.settle(&[]);
        let mut tiles = Tiles::default();
        l.operate(&mut tiles);
        let right = tiles.0.iter().map(|r| r.x + r.width).fold(0.0, f32::max);
        let edge = super::grid_right(w);
        // (As many tiles as there are columns, or the row is short of the edge.)
        if tiles.0.len() - 3 >= l.app.gallery.cols.get() {
            assert!((right - edge).abs() < 0.6, "{size}: the tiles end at {right}, the pad at {edge}");
        }
        // The pad is under the pointer just inside that edge, and not just past it.
        let grab = |l: &mut crate::look::Look, x: f32| {
            (60..320).step_by(8).any(|y| {
                l.move_once(iced::Point::new(x, y as f32));
                l.interaction() == Some(iced::mouse::Interaction::Grab)
            })
        };
        assert!(grab(&mut l, edge - 2.0) && !grab(&mut l, edge + 2.0), "{size}: the pad's right edge at {edge}");
        assert!(grab(&mut l, edge - crate::ui::glow_pad::SIDE + 2.0), "{size}: its whole width shows");
    }
}

/// The new project's tile: its plus in the middle of the top half, its name centred where it was
/// when the two stood together in the middle of the whole tile.
#[test]
fn in_the_window_the_new_projects_plus_is_in_the_middle_of_the_top_half() {
    #[derive(Default)]
    struct New {
        tiles: Tiles,
        plus: Option<iced::Rectangle>,
        name: Option<iced::Rectangle>,
    }
    impl iced::advanced::widget::Operation for New {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
            operate(self);
        }
        fn container(&mut self, id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle) {
            self.tiles.container(id, bounds);
            if id == Some(&iced::advanced::widget::Id::new(super::PLUS_ID)) {
                self.plus = Some(bounds);
            }
        }
        fn text(&mut self, _: Option<&iced::advanced::widget::Id>, r: iced::Rectangle, s: &str) {
            if s == "new project" {
                self.name = Some(r);
            }
        }
    }
    let Ok(mut l) = crate::look::Look::new(Tangents::boot_welcome(None)) else { return };
    l.step("size=1440x900").unwrap();
    let mut n = New::default();
    l.operate(&mut n);
    let (plus, name) = (n.plus.expect("the plus"), n.name.expect("its name"));
    let t = *n.tiles.0.iter().find(|t| t.contains(plus.center())).expect("its tile");
    let near = |a: iced::Point, x: f32, y: f32| (a.x - x).abs() < 0.51 && (a.y - y).abs() < 0.51;
    assert!(near(plus.center(), t.center_x(), t.y + tile::HALF_H / 2.0), "{plus:?} in {t:?}");
    assert!(near(name.center(), t.center_x(), t.y + tile::HALF_H + 25.0), "{name:?} in {t:?}");
}

/// The welcome page's words are set by one factor over the app's; nothing after the page is.
#[test]
fn in_the_window_the_welcome_pages_words_are_larger_by_its_factor() {
    use crate::ui::theme;
    #[derive(Default)]
    struct Words(Vec<(String, f32)>);
    impl iced::advanced::widget::Operation for Words {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
            operate(self);
        }
        fn text(&mut self, _: Option<&iced::advanced::widget::Id>, r: iced::Rectangle, s: &str) {
            self.0.push((s.to_string(), r.height));
        }
    }
    let Ok(mut l) = crate::look::Look::new(Tangents::boot_welcome(None)) else { return };
    l.step("size=1440x900").unwrap();
    let mut w = Words::default();
    l.operate(&mut w);
    let high = |px: f32| theme::sz(px) * 1.3;
    let sizes = [9.5, theme::CAPTION, theme::TEXT_SM, theme::TEXT_MD, 15.0];
    for s in ["piano room", "zone out or lock in", "new project", "tutorial"] {
        let h = w.0.iter().find(|t| t.0 == s).unwrap_or_else(|| panic!("no `{s}`")).1;
        let by = |k: f32| sizes.iter().any(|px| (h - high(*px) * k).abs() < 0.05);
        assert!(by(super::WELCOME_TEXT), "{s}: {h}");
    }
    assert!((theme::sz(10.0) - 10.0 * crate::model::typography::BASE).abs() < 1e-3, "the factor ends with the page");
}
