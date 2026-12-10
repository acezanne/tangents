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
fn the_dropdown_filters_as_you_type_and_enter_opens_the_highlight() {
    let (mut a, _dir) = app_with_projects();
    let _ = a.update(Message::Toggle(crate::state::Popup::Projects));
    assert_eq!(a.gallery_cells().len(), 4, "new + three");
    let _ = a.update(Message::Gallery(GalleryMsg::Filter("tw".into())));
    let cells = a.gallery_cells();
    assert_eq!(cells.len(), 2);
    assert_eq!(a.gallery.focus, 1, "the best match highlighted");
    let _ = a.update(Message::Gallery(GalleryMsg::Enter));
    assert_eq!(a.projects.meta.name, "two");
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
    // Filtering in the dropdown finds every version.
    a.gallery.welcome = None;
    let _ = a.update(Message::Gallery(GalleryMsg::Filter("one".into())));
    assert_eq!(a.gallery_cells().len(), 5);
}

#[test]
fn the_dropdown_unfolds_a_family_with_right_and_folds_it_with_left() {
    let (mut a, _dir) = app_with_projects();
    let (_, [_, v3, _]) = with_versions(&mut a);
    let _ = a.update(Message::Toggle(crate::state::Popup::Projects));
    a.gallery.focus = a.gallery_cells().iter().position(|c| *c == Slot::Project(v3.clone())).unwrap();
    let n = a.gallery_cells().len();
    assert!(a.dropdown_key(&press(Key::Named(Named::ArrowRight))).is_some());
    assert_eq!(a.gallery_cells().len(), n + 3);
    // Right again does nothing more; left folds.
    let _ = a.dropdown_key(&press(Key::Named(Named::ArrowRight)));
    assert_eq!(a.gallery_cells().len(), n + 3);
    let _ = a.dropdown_key(&press(Key::Named(Named::ArrowLeft)));
    assert_eq!(a.gallery_cells().len(), n);
    // On a project with no versions the arrows are not taken.
    a.gallery.focus = 0;
    assert!(a.dropdown_key(&press(Key::Named(Named::ArrowRight))).is_none());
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
