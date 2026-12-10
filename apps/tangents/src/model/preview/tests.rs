use super::*;

#[test]
fn a_saved_project_has_a_small_preview_that_reads_back_and_matches_one_made_from_its_files() {
    let dir = crate::tempdir::TempDir::new("tangents-preview");
    let store = Store::new(dir.to_path_buf());
    let (studio, projects, _) = crate::app::Projects::boot(Some(store.clone()));
    let mut a = crate::app::Tangents::with(studio, projects);
    a.projects.placeholder = false;
    let r = crate::demo::fill(&mut a.studio);
    assert!(r.is_ok());

    a.projects.save(&mut a.studio).unwrap();
    let id = a.projects.meta.id.clone();
    let saved = read(&store, &id).expect("saved with the project");
    assert_eq!(saved.version, VERSION);
    assert_eq!((saved.bars, saved.beats_per_bar), (2, 4));
    assert_eq!(saved.counts, [1, 0, 1, 0], "an instrument and the drums");
    assert!(!saved.notes.is_empty() && !saved.drums[0].hits.is_empty());
    assert!(saved.notes.iter().flat_map(|n| &n.notes).all(|v| v.iter().all(|x| (0.0..=1.0).contains(x))));
    // Made from the files alone (as for a project from before previews): the same picture.
    let computed = compute(&store, &id).unwrap();
    assert_eq!(computed, saved);
    let bytes = std::fs::metadata(store.dir(&id).join(PREVIEW_FILE)).unwrap().len();
    assert!(bytes < 16 * 1024, "{bytes} bytes");
}
