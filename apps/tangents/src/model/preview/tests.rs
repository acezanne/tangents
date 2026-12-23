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

/// Two projects with different track colours, and the app's note colours by note or by track:
/// their previews' notes are drawn in different colours; a preview saved before the pitch
/// classes were kept still reads, its notes in the track's colour.
#[test]
fn the_tiles_notes_take_the_projects_track_colours_and_the_note_colour_setting() {
    use crate::ui::tile::note_ink;
    let dir = crate::tempdir::TempDir::new("tangents-preview-colours");
    let store = Store::new(dir.to_path_buf());
    let (studio, projects, _) = crate::app::Projects::boot(Some(store.clone()));
    let mut a = crate::app::Tangents::with(studio, projects);
    a.projects.placeholder = false;
    assert!(crate::demo::fill(&mut a.studio).is_ok());
    a.projects.save(&mut a.studio).unwrap();
    let plain = read(&store, &a.projects.meta.id).unwrap();
    // The same notes, the instrument's colour picked.
    let synth = a.studio.synth.0.to_string();
    a.projects.meta.colors.insert(synth, "#ff3020".into());
    a.projects.save(&mut a.studio).unwrap();
    let picked = read(&store, &a.projects.meta.id).unwrap();
    let (n0, n1) = (&plain.notes[0], &picked.notes[0]);
    assert_eq!(n0.pcs.len(), n0.notes.len(), "a pitch class a note");
    assert_ne!(note_ink(n0, 0, false, 1.0), note_ink(n1, 0, false, 1.0), "by track: each project's own track colour");
    let pcs: std::collections::HashSet<u8> = n0.pcs.iter().copied().collect();
    let by_note: std::collections::HashSet<String> = (0..n0.notes.len()).map(|i| format!("{:?}", note_ink(n0, i, true, 1.0))).collect();
    assert!(pcs.len() < 2 || by_note.len() > 1, "by note: the notes' own colours ({pcs:?})");
    assert_ne!(note_ink(n0, 0, true, 1.0), note_ink(n0, 0, false, 1.0), "by note is not by track");
    // Saved before: no pitch classes; it reads, and draws by track either way.
    let old = serde_json::to_string(&plain).unwrap().replace(",\"pcs\":", ",\"was_pcs\":");
    let old: Preview = serde_json::from_str(&old).unwrap();
    assert!(old.notes[0].pcs.is_empty());
    assert_eq!(note_ink(&old.notes[0], 0, true, 1.0), note_ink(n0, 0, false, 1.0), "the track's colour, as before");
}

/// A canvas shape on the tile takes the note colours along its length, in its instrument's
/// scale and the system chosen; by track, and for a modulation curve, one colour.
#[test]
fn the_tiles_shapes_take_the_note_colour_scheme() {
    use crate::model::note_colour::{NoteLook, System};
    use crate::ui::note_colour as nc;
    use crate::ui::tile::line_runs;
    let line = Line { color: [10, 200, 90], points: vec![[0.0, 0.0], [1.0, 1.0]], scale: Some((9, vec![0, 2, 3, 5, 7, 8, 10])) };
    let degrees = Some([0.0, 7.0]);
    let was = nc::look();
    let mut seen = Vec::new();
    for system in [System::ALL[0], System::ALL[1]] {
        nc::install(NoteLook { system, ..was });
        let runs = line_runs(&line, degrees);
        assert!(runs.len() >= 14, "{}", runs.len());
        let scale = crate::model::render::ScaleMap::new(9, "minor");
        // Held on a line of the scale: that note's own colour.
        let held = line_runs(&Line { points: vec![[0.0, 2.0 / 7.0], [1.0, 2.0 / 7.0]], ..line.clone() }, degrees);
        assert_eq!((held.len(), held[0].1), (1, nc::at_degree(&scale, 2.0)));
        assert!(runs.windows(2).all(|w| w[0].0.last() == w[1].0.first()), "joined");
        seen.push(runs[0].1);
    }
    nc::install(was);
    assert_ne!(seen[0], seen[1], "another scheme, another colour");
    assert_eq!(line_runs(&line, None).len(), 1, "by track");
    assert_eq!(line_runs(&Line { scale: None, ..line }, degrees).len(), 1, "a modulation curve plays no notes");
}
