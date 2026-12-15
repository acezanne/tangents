use super::*;
use crate::model::project::Store;

/// An app on a saved project in a temp folder, and two more projects there.
fn app() -> (Tangents, crate::tempdir::TempDir) {
    let dir = crate::tempdir::TempDir::new("tangents-panel");
    let store = Store::new(dir.to_path_buf());
    let (studio, projects, _) = super::super::projects::Projects::boot(Some(store));
    let mut a = Tangents::with(studio, projects);
    a.projects.placeholder = true;
    for name in ["night drive", "harbour", "kick study"] {
        let _ = a.update(Message::NewProject);
        a.name_text = name.into();
        a.projects.rename(name);
        a.projects.save(&mut a.studio).unwrap();
    }
    (a, dir)
}

fn p(a: &mut Tangents, m: PanelMsg) {
    let _ = a.update(Message::Project(m));
}

fn open_panel(a: &mut Tangents) {
    let _ = a.update(Message::Toggle(crate::state::Popup::Projects));
    assert_eq!(a.view.popup, Some(crate::state::Popup::Projects));
}

/// Waits for the index (built off the UI thread).
fn indexed(a: &mut Tangents) {
    for _ in 0..400 {
        let _ = a.update(Message::Tick(Instant::now()));
        if a.pp.index.is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the index was not built");
}

#[test]
fn tags_notes_and_todos_survive_a_save_and_a_reopen_and_are_no_undo_steps() {
    let (mut a, _d) = app();
    open_panel(&mut a);
    let undo_before = a.can_step(false);
    p(&mut a, PanelMsg::TagInput("Dub ".into()));
    p(&mut a, PanelMsg::TagAdd);
    p(&mut a, PanelMsg::TagInput("dub".into()));
    p(&mut a, PanelMsg::TagAdd);
    p(&mut a, PanelMsg::TagInput("night".into()));
    p(&mut a, PanelMsg::TagAdd);
    p(&mut a, PanelMsg::TagRemove("night".into()));
    assert_eq!(a.projects.meta.tags, vec!["dub"], "lowercase, once; removed");
    for c in "kick too loud".chars() {
        p(&mut a, PanelMsg::Notes(text_editor::Action::Edit(text_editor::Edit::Insert(c))));
    }
    assert_eq!(a.projects.meta.notes, "kick too loud");
    assert!(a.project_panel_busy(), "the notes wait to be written");
    p(&mut a, PanelMsg::TodoNewInput("bass at bar 9".into()));
    p(&mut a, PanelMsg::TodoAdd);
    p(&mut a, PanelMsg::TodoNewInput("chorus".into()));
    p(&mut a, PanelMsg::TodoAdd);
    let first = a.projects.meta.todos[0].id;
    p(&mut a, PanelMsg::TodoToggle(first));
    assert_eq!(a.projects.meta.todos.iter().map(|t| (t.text.as_str(), t.done)).collect::<Vec<_>>(), vec![("chorus", false), ("bass at bar 9", true)]);
    assert_eq!(a.can_step(false), undo_before, "no undo step");
    // The notes settle, everything is written.
    let _ = a.update(Message::Tick(Instant::now() + NOTES_SETTLE + Duration::from_millis(10)));
    assert!(!a.project_panel_busy());
    a.projects.save(&mut a.studio).unwrap();
    let store = a.projects.store.clone().unwrap();
    let back = store.read(&a.projects.meta.id).unwrap();
    assert_eq!((back.tags.clone(), back.notes.clone(), back.todos.len()), (vec!["dub".to_string()], "kick too loud".to_string(), 2));
    // An old project's file (none of it) reads.
    let mut old = serde_json::to_value(&back).unwrap();
    for k in ["tags", "notes", "todos"] {
        old.as_object_mut().unwrap().remove(k);
    }
    let old: crate::model::project::ProjectFile = serde_json::from_value(old).unwrap();
    assert!(old.tags.is_empty() && old.notes.is_empty() && old.todos.is_empty());
}

#[test]
fn a_todo_is_edited_in_place_esc_leaves_it_and_emptied_it_goes() {
    let (mut a, _d) = app();
    open_panel(&mut a);
    p(&mut a, PanelMsg::TodoNewInput("mix".into()));
    p(&mut a, PanelMsg::TodoAdd);
    let id = a.projects.meta.todos[0].id;
    p(&mut a, PanelMsg::TodoEdit(id));
    p(&mut a, PanelMsg::TodoEditInput("mix the bass".into()));
    p(&mut a, PanelMsg::Escape);
    assert_eq!(a.projects.meta.todos[0].text, "mix", "esc: as it was");
    p(&mut a, PanelMsg::TodoEdit(id));
    p(&mut a, PanelMsg::TodoEditInput("mix the bass".into()));
    p(&mut a, PanelMsg::TodoEditDone);
    assert_eq!(a.projects.meta.todos[0].text, "mix the bass");
    p(&mut a, PanelMsg::TodoEdit(id));
    p(&mut a, PanelMsg::TodoEditInput("  ".into()));
    p(&mut a, PanelMsg::TodoEditDone);
    assert!(a.projects.meta.todos.is_empty(), "emptied: gone");
    p(&mut a, PanelMsg::TodoNewInput("x".into()));
    p(&mut a, PanelMsg::TodoAdd);
    let id = a.projects.meta.todos[0].id;
    p(&mut a, PanelMsg::TodoDelete(id));
    assert!(a.projects.meta.todos.is_empty(), "×: gone");
}

#[test]
fn a_new_version_takes_tags_notes_and_open_todos_and_knows_where_it_came_from() {
    let (mut a, _d) = app();
    open_panel(&mut a);
    p(&mut a, PanelMsg::TagInput("dub".into()));
    p(&mut a, PanelMsg::TagAdd);
    a.projects.type_notes("a note".into());
    for t in ["open one", "done one"] {
        p(&mut a, PanelMsg::TodoNewInput(t.into()));
        p(&mut a, PanelMsg::TodoAdd);
    }
    let done = a.projects.meta.todos[1].id;
    p(&mut a, PanelMsg::TodoToggle(done));
    a.projects.notes_settled();
    a.projects.save(&mut a.studio).unwrap();
    let store = a.projects.store.clone().unwrap();
    let me = a.projects.meta.id.clone();
    let copy = store.new_version(&me, "copyid0000000001", "copy").unwrap();
    assert_eq!(copy.tags, vec!["dub"]);
    assert_eq!(copy.notes, "a note");
    assert_eq!(copy.todos.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), vec!["open one"], "the open to-dos only");
    assert_eq!(copy.lineage.as_ref().map(|l| l.parent.as_str()), Some(me.as_str()));
    // In the index both see each other: lineage first.
    indexed_after_open(&mut a);
    let index = a.pp.index.clone().unwrap();
    let items = column_items(Some(&index), &me, "");
    assert_eq!(items.first().map(|(id, why)| (id.as_str(), why.as_str())), Some(("copyid0000000001", "copy of this")));
    let theirs = column_items(Some(&index), "copyid0000000001", "");
    assert_eq!(theirs.first().map(|(id, why)| (id.as_str(), why.as_str())), Some((me.as_str(), "this is a copy of it")));
}

fn indexed_after_open(a: &mut Tangents) {
    let _ = a.update(Message::Dismiss);
    a.pp.index = None;
    open_panel(a);
    indexed(a);
}

#[test]
fn nothing_is_listed_before_typing_then_matches_by_name_and_content() {
    let (mut a, _d) = app();
    // A tag on "harbour" (saved), a file name in a session is covered by `project_index`.
    let store = a.projects.store.clone().unwrap();
    let harbour = store.list().into_iter().find(|m| m.name == "harbour").unwrap();
    let mut m = harbour.clone();
    m.tags = vec!["dub".into()];
    store.write(&m).unwrap();
    open_panel(&mut a);
    indexed(&mut a);
    let me = a.projects.meta.id.clone();
    let index = a.pp.index.clone().unwrap();
    // Not typed: no list of all projects (the related ones only, by their reasons).
    let related = column_items(Some(&index), &me, "");
    assert!(related.iter().all(|(_, why)| !why.is_empty()));
    assert!(related.len() < index.len(), "not every project");
    p(&mut a, PanelMsg::Search("harb".into()));
    let found = column_items(Some(&index), &me, &a.pp.search);
    assert_eq!(found, vec![(harbour.id.clone(), "name matches".to_string())]);
    let found = column_items(Some(&index), &me, "dub");
    assert_eq!(found, vec![(harbour.id.clone(), "tag dub".to_string())]);
    let found = column_items(Some(&index), &me, "120");
    assert_eq!(found.len(), index.len(), "every project at 120 bpm");
    p(&mut a, PanelMsg::Search(String::new()));
    assert_eq!(column_items(Some(&index), &me, &a.pp.search), related, "cleared: related again");
}

#[test]
fn every_action_of_the_old_dropdown_is_reachable() {
    let (mut a, _d) = app();
    open_panel(&mut a);
    // Rename in place: the name field.
    let _ = a.update(Message::NameInput("renamed".into()));
    let _ = a.update(Message::NameDone);
    assert_eq!(a.projects.meta.name, "renamed");
    // The facts read.
    let f = a.pp.facts.clone().unwrap();
    assert!(f.music().contains("bpm") && f.music().contains("4/4"), "{}", f.music());
    // New project, new version, all projects (the welcome screen, where every project's
    // own actions are), show in finder: in the actions row.
    let before = a.projects.meta.id.clone();
    let _ = a.update(Message::NewProject);
    assert_ne!(a.projects.meta.id, before, "a new project");
    let _ = a.update(Message::Gallery(super::super::gallery::GalleryMsg::Home));
    assert!(a.gallery.welcome.is_some(), "all projects: the welcome screen");
}

/// Where the notes box is in a 1280 × 800 window with the panel open.
const NOTES_AT: (f32, f32) = (200.0, 260.0);

#[test]
fn typing_notes_plays_nothing() {
    let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else { return };
    l.step("size=1280x800").unwrap();
    let _ = l.app.update(Message::Toggle(crate::state::Popup::Projects));
    l.step("move=10,10").unwrap();
    // The notes box: click it, then type with a space in it.
    l.step(&format!("click={},{}", NOTES_AT.0, NOTES_AT.1)).unwrap();
    l.step("type=a b").unwrap();
    assert!(!l.app.player.is_playing(), "space did not start playback");
    assert_eq!(l.app.pp.notes.text().trim_end(), "a b");
}
