//! Fake projects of different character, for the look-only instance (`look`, step
//! `msg=fixtures`) to draw the tiles and the welcome screen with: made through the app as a
//! person would make them, saved in the isolated data folder, their times set back.

use super::super::{Message, Tangents};
use crate::model::notes::NoteKey;
use crate::model::project;

/// A sixteenth, in ticks of `app`'s session.
fn sixteenth(app: &Tangents) -> i64 {
    app.studio.ticks_per_beat() / 4
}

fn drums(app: &mut Tangents, bars: i64, pattern: &[(usize, &[i64])]) -> Result<(), String> {
    let s = sixteenth(app);
    app.studio.action("fixture-drums", |st, k| {
        for bar in 0..bars {
            for (row, steps) in pattern {
                for step in *steps {
                    st.set_drum_hit(k, *row, (bar * 16 + step) * s, s, true)?;
                }
            }
        }
        Ok(())
    })?;
    app.sync();
    Ok(())
}

fn notes(app: &mut Tangents, list: &[(u8, i64, i64)]) -> Result<(), String> {
    let s = sixteenth(app);
    app.studio.action("fixture-notes", |st, k| {
        for &(pitch, at, len) in list {
            st.add_note(k, &NoteKey { pitch, start: at * s, length: len * s })?;
        }
        Ok(())
    })?;
    app.sync();
    Ok(())
}

fn setup(app: &mut Tangents, name: &str, bpm: f64, bars: i64, root: u8, mode: &str) -> Result<(), String> {
    let _ = app.update(Message::NewProject);
    app.name_text = name.to_string();
    app.projects.rename(name);
    app.studio.action("fixture", |s, k| {
        s.set_tempo(k, bpm)?;
        s.set_bars(k, bars)?;
        s.set_key(k, root, mode)
    })?;
    app.sync();
    Ok(())
}

fn save(app: &mut Tangents) -> Result<String, String> {
    app.projects.save(&mut app.studio)?;
    Ok(app.projects.meta.id.clone())
}

const FOUR: [(usize, &[i64]); 3] = [(0, &[0, 4, 8, 12]), (7, &[2, 6, 10, 14]), (3, &[4, 12])];
const BREAK: [(usize, &[i64]); 4] = [(0, &[0, 6, 10]), (1, &[4, 12]), (7, &[0, 2, 4, 6, 8, 10, 12, 14]), (8, &[15])];

/// Makes the fake projects in `app`'s store. Leaves the last one open.
pub fn make(app: &mut Tangents) -> Result<(), String> {
    let store = app.projects.store.clone().ok_or("no store")?;
    let audio_dir = store.data().join("fixture-audio");
    std::fs::create_dir_all(&audio_dir).map_err(|e| e.to_string())?;
    let mut made: Vec<(String, i64)> = Vec::new();
    // What was open (the look's own scene) is not one of them: never saved.
    app.projects.placeholder = true;
    let now = project::now();

    // A canvas piece: the demo's shapes over drums, in A minor.
    setup(app, "night drive", 118.0, 2, 9, "minor")?;
    let r = crate::demo::fill(&mut app.studio);
    app.report(r);
    app.sync();
    for _ in 0..2 {
        let _ = app.update(Message::AddInstrument);
    }
    app.edit_shapes("demo", crate::demo::shapes());
    app.set_active(0);
    app.sync();
    made.push((save(app)?, 25 * 60));

    // A piano roll arpeggio, eight bars, light drums.
    setup(app, "glass arpeggios", 132.0, 8, 4, "major")?;
    let _ = app.update(Message::AddRollTrack);
    if let Some(t) = app.studio.roll_tracks().first().map(|i| i.track) {
        app.studio.focus_roll(t);
        // Its own colour picked (the tile draws by it where notes are coloured by track).
        app.projects.meta.colors.insert(t.0.to_string(), "#e0609a".into());
    }
    let chords: [[u8; 4]; 4] = [[52, 56, 59, 64], [49, 52, 56, 61], [45, 49, 52, 57], [47, 51, 54, 59]];
    let mut arp = Vec::new();
    for bar in 0..8i64 {
        let ch = chords[(bar % 4) as usize];
        for step in 0..16i64 {
            let up = [0, 1, 2, 3, 2, 1, 2, 3][(step % 8) as usize];
            arp.push((ch[up] + if step >= 8 { 12 } else { 0 }, bar * 16 + step, 1));
        }
        arp.push((ch[0] - 12, bar * 16, 14));
    }
    notes(app, &arp)?;
    drums(app, 8, &[(0, &[0, 8]), (7, &[4, 12])])?;
    // Two mixdowns made from it (the tile's counter), one of part a.
    for (file, part) in [("glass arpeggios.wav", None), ("glass arpeggios a.wav", Some("A"))] {
        let path = audio_dir.join(file);
        crate::audio_tracks::fixtures::write_wav(&path, &[0.0; 4800], 48_000)?;
        app.record_mixdown(&path, part.map(String::from), None);
    }
    made.push((save(app)?, 3 * 3600 + 600));

    // Drums only: a kick study, four bars, fast.
    setup(app, "kick study", 140.0, 4, 0, "minor")?;
    drums(app, 4, &BREAK)?;
    let _ = app.update(Message::AddDrumTrack);
    drums(app, 4, &FOUR)?;
    made.push((save(app)?, 26 * 3600));

    // Audio: a loop and a long field recording over a groove.
    setup(app, "harbour at dusk", 96.0, 4, 2, "dorian")?;
    {
        use crate::audio_tracks::fixtures;
        let rate = app.studio.engine.session().sample_rate.hz();
        let (beat, field) = (audio_dir.join("break.wav"), audio_dir.join("harbour.wav"));
        let bar = app.studio.bar_seconds();
        let bpm = app.studio.bpm();
        fixtures::write_wav(&beat, &fixtures::beat(bar, rate, bpm), rate)?;
        fixtures::write_wav(&field, &fixtures::field(9.0, rate), rate)?;
        let o = app.studio.action("drop", |s, k| {
            s.import_audio(k, &beat.to_string_lossy())?;
            s.import_audio(k, &field.to_string_lossy())
        })?;
        app.studio.action("move", |s, k| s.change_audio(k, o, |l| l.start = 1.0))?;
        app.sync();
    }
    drums(app, 4, &FOUR)?;
    made.push((save(app)?, 3 * 86_400));

    // An empty one.
    setup(app, "untitled", 120.0, 2, 0, "minor")?;
    made.push((save(app)?, 9 * 86_400));

    // A long name, a busy demo, and (to draw it the slow way) no saved picture.
    setup(app, "a very long name for a project that goes on well past the tile's edge", 124.0, 2, 0, "minor")?;
    let r = crate::demo::fill(&mut app.studio);
    app.report(r);
    app.sync();
    let lazy = save(app)?;
    let _ = std::fs::remove_file(store.dir(&lazy).join(crate::model::preview::PREVIEW_FILE));
    made.push((lazy, 40 * 86_400));

    // Audio that has gone missing.
    setup(app, "lost samples", 100.0, 4, 7, "minor")?;
    {
        use crate::audio_tracks::fixtures;
        let rate = app.studio.engine.session().sample_rate.hz();
        let gone = audio_dir.join("gone.wav");
        let bar = app.studio.bar_seconds();
        let bpm = app.studio.bpm();
        fixtures::write_wav(&gone, &fixtures::beat(bar, rate, bpm), rate)?;
        app.studio.action("drop", |s, k| s.import_audio(k, &gone.to_string_lossy()))?;
        app.sync();
        drums(app, 4, &BREAK)?;
        let id = save(app)?;
        // Left first (leaving saves it) for a stand-in, then its file gone, wherever the
        // session keeps it.
        app.welcome_as_at_start();
        app.gallery.welcome = None;
        let _ = std::fs::remove_file(&gone);
        for p in crate::history::saved_audio(&store.session_path(&id)).into_iter().map(|(_, p)| p) {
            let _ = std::fs::remove_file(store.dir(&id).join(p));
        }
        let p = crate::model::preview::compute(&store, &id)?;
        crate::model::preview::write(&store, &id, &p)?;
        made.push((id, 400 * 86_400));
    }

    // A damaged one: its tangents file is not JSON.
    let bad = project::new_id();
    std::fs::create_dir_all(store.dir(&bad)).map_err(|e| e.to_string())?;
    std::fs::write(store.dir(&bad).join(project::META_FILE), "{ this is not a project").map_err(|e| e.to_string())?;
    std::fs::write(store.session_path(&bad), "{}").map_err(|e| e.to_string())?;

    // Versions: a family of four in a small tree (night drive, two versions of it, a version
    // of the second), a chain of three (kick study), and one whose first is deleted.
    let id_of = |made: &[(String, i64)], i: usize| made[i].0.clone();
    let version = |from: &str, name: &str, ago: i64, made: &mut Vec<(String, i64)>| -> Result<String, String> {
        let id = project::new_id();
        let mut m = store.new_version(from, &id, name)?;
        if let Some(l) = &mut m.lineage {
            l.forked = now - ago - 600;
        }
        store.write(&m)?;
        made.push((id.clone(), ago));
        Ok(id)
    };
    let night = id_of(&made, 0);
    let v2 = version(&night, "night drive v2", 10 * 60, &mut made)?;
    version(&night, "night drive v3", 2 * 3600, &mut made)?;
    version(&v2, "night drive v4", 30 * 3600, &mut made)?;
    let kick = id_of(&made, 2);
    let k2 = version(&kick, "kick study v2", 20 * 3600, &mut made)?;
    version(&k2, "kick study v3", 22 * 3600, &mut made)?;
    setup(app, "sketch", 120.0, 2, 0, "minor")?;
    drums(app, 2, &FOUR)?;
    let sketch = save(app)?;
    version(&sketch, "sketch v2", 5 * 86_400, &mut made)?;
    app.welcome_as_at_start();
    app.gallery.welcome = None;
    store.delete(&sketch)?;

    // Their times set back, the newest first; the last one made is left out (it is the open
    // one, untitled and empty, made by the last "new project").
    for (id, ago) in made {
        let mut m = store.read(&id)?;
        m.updated = now - ago;
        store.write(&m)?;
    }
    Ok(())
}

/// `n` more fake projects beside those there: copies of the ones that can be read, each a
/// project of its own with a name, an hour's more age and no versions.
pub fn many(app: &mut Tangents, n: usize) -> Result<(), String> {
    const FIRST: [&str; 8] = ["blue", "slow", "paper", "north", "glass", "velvet", "hollow", "late"];
    const THEN: [&str; 7] = ["harbour", "engine", "garden", "signal", "winter", "stairs", "meridian"];
    let store = app.projects.store.clone().ok_or("no store")?;
    let from: Vec<String> = store.list().into_iter().map(|m| m.id).collect();
    let oldest = store.list().iter().map(|m| m.updated).min().unwrap_or_else(project::now);
    for i in 0..n {
        let src = from.get(i % from.len().max(1)).ok_or("no project to copy")?;
        let mut m = store.new_version(src, &project::new_id(), &format!("{} {} {}", FIRST[i % 8], THEN[i % 7], i + 1))?;
        m.lineage = None;
        m.updated = oldest - 3600 * (i as i64 + 1);
        store.write(&m)?;
    }
    app.gallery_refresh();
    Ok(())
}
