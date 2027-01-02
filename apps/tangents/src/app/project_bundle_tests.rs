use super::*;
use crate::app::Projects;
use crate::history::Keep;
use crate::kits::{self, Kit, Source};
use crate::model::project::Store;
use crate::model::settings::Window;
use crate::tempdir::{TempDir, TempFile};
use soundcraft_dsp::plugins::drum_sampler::CUSTOM_KIT;
use soundcraft_engine::model::TrackId;
use std::path::Path;

fn place(what: &str) -> (Store, TempDir) {
    let dir = TempDir::new(what);
    (Store::new(dir.to_path_buf()), dir)
}

fn boot(store: &Store) -> Tangents {
    let (studio, projects, _) = Projects::boot(Some(store.clone()));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a.kits.sync = true;
    a
}

/// The project `id` of `store`, open.
fn open(store: &Store, id: &str) -> Tangents {
    let mut a = boot(store);
    a.open_project(id);
    assert_eq!(a.projects.meta.id, id, "{:?}", a.status);
    a
}

fn named(a: &mut Tangents, name: &str) {
    a.projects.rename(name);
    a.name_text = name.into();
}

fn settle(a: &mut Tangents) {
    a.sync();
    a.history_sync();
    a.projects.history.as_ref().unwrap().flush();
}

/// A project with a file of four bars that loops, on no silent sample.
fn with_loop(store: &Store) -> (Tangents, TrackId, TempFile) {
    let mut a = boot(store);
    named(&mut a, "night drive");
    let rate = 44_100;
    let secs = 4.0 * a.studio.bar_seconds();
    let file = TempFile::new("where-it-came-from", "field.wav");
    let sound: Vec<f32> = (0..(secs * f64::from(rate)) as usize).map(|i| 0.5 + 0.3 * (i as f32 * 0.03).sin()).collect();
    crate::audio_tracks::fixtures::write_wav(&file, &sound, rate).unwrap();
    a.place_path(&file, None);
    settle(&mut a);
    let t = a.audio.first().map(|x| x.track).unwrap();
    assert!((a.audio_of(t).unwrap().layout.bars - 4.0).abs() < 1e-6);
    (a, t, file)
}

fn window(a: &mut Tangents, t: TrackId, from: f64, bars: f64) {
    a.audio_settings_step(t, "window", |s| s.window = Some(Window { from, bars }));
    settle(a);
}

fn heard(a: &mut Tangents) -> Vec<Vec<f32>> {
    let path = TempFile::new("tangents-bundle", "b.wav");
    a.studio.bounce(&path).unwrap();
    crate::recording::read_wav(&path).unwrap().0
}

/// Exports the open project as the dialog does, and waits.
fn exported(a: &mut Tangents, to: &Path, with: Options) {
    a.bundle.with = with;
    let id = a.projects.meta.id.clone();
    let _ = a.update(msg(BundleMsg::Ask(id)));
    a.bundle_export(to.to_path_buf());
    wait(a);
    assert!(matches!(a.bundle.stage, Some(Stage::Exported(_))), "{:?}", a.status);
    let _ = a.update(msg(BundleMsg::Close));
    assert!(!a.bundle.open());
}

fn wait(a: &mut Tangents) {
    while a.bundle.busy() {
        std::thread::sleep(std::time::Duration::from_millis(2));
        a.bundle_tick();
    }
}

const ALL: Options = Options { history: true, trim: true, kits: true };

/// The one audio file of project `id`, by sample.
fn audio(store: &Store, id: &str) -> Vec<f32> {
    let files: Vec<_> = std::fs::read_dir(store.dir(id).join("Audio Files")).unwrap().map(|f| f.unwrap().path()).collect();
    assert_eq!(files.len(), 1, "{files:?}");
    let (_, b) = craft_audio::decode(&std::fs::read(&files[0]).unwrap(), Some("wav")).unwrap();
    b.channels[0].clone()
}

/// How much of the middle of bar `bar` of four is sound.
fn sounds(x: &[f32], bar: usize) -> bool {
    let n = x.len() / 4;
    let part = &x[bar * n + n / 3..bar * n + 2 * n / 3];
    let on = part.iter().filter(|v| v.abs() > 0.01).count();
    assert!(on == 0 || on == part.len(), "all or nothing");
    on > 0
}

/// A project comes back sounding the same, with its name and words, under an id of its own; only
/// the loop area's audio went along, and neither where the file came from nor the rest.
#[test]
fn a_trimmed_project_plays_the_same_elsewhere() {
    let ((here, _d), (there, _e)) = (place("tangents-bundle-a"), place("tangents-bundle-b"));
    let (mut a, t, _file) = with_loop(&here);
    window(&mut a, t, 1.0, 1.0);
    a.projects.meta.notes = "for later".into();
    let to = TempFile::new("tangents-bundle", "x.tgp");
    exported(&mut a, &to, Options { history: false, ..ALL });
    let it = bundle::import(&there, &to, &mut |_| true).unwrap();
    assert!(it.notes.is_empty(), "{:?}", it.notes);
    assert_ne!(it.id, a.projects.meta.id);
    let x = audio(&there, &it.id);
    assert_eq!([0, 1, 2, 3].map(|b| sounds(&x, b)), [false, true, false, false]);
    let frames = a.studio.engine.session().sources.iter().map(|s| s.frames).max().unwrap();
    assert_eq!(x.len() as u64, frames, "as long as it was");
    let mut b = open(&there, &it.id);
    assert_eq!((b.projects.meta.name.as_str(), b.projects.meta.notes.as_str()), ("night drive", "for later"));
    assert_eq!(heard(&mut a), heard(&mut b));
    for f in [crate::model::project::META_FILE, crate::model::project::SESSION_FILE] {
        let text = std::fs::read_to_string(there.dir(&it.id).join(f)).unwrap();
        assert!(!text.contains("where-it-came-from"), "{f} tells where the file came from");
    }
}

/// With the history, what any step of it plays is kept, and nothing else: undone in the imported
/// project, it plays what the original plays undone.
#[test]
fn an_undo_in_an_imported_trimmed_project_finds_its_audio() {
    let ((here, _d), (there, _e)) = (place("tangents-bundle-a"), place("tangents-bundle-b"));
    let (mut a, t, _file) = with_loop(&here);
    window(&mut a, t, 0.0, 1.0);
    // (The step of the whole file is trimmed away: only the two windows are left.)
    a.projects.history.as_ref().unwrap().trim(Keep::Nothing, crate::history::InUse::default(), None).unwrap();
    window(&mut a, t, 2.0, 1.0);
    let to = TempFile::new("tangents-bundle", "x.tgp");
    exported(&mut a, &to, ALL);
    let it = bundle::import(&there, &to, &mut |_| true).unwrap();
    let x = audio(&there, &it.id);
    assert_eq!([0, 1, 2, 3].map(|b| sounds(&x, b)), [true, false, true, false]);
    let mut b = open(&there, &it.id);
    settle(&mut b);
    let words = |a: &Tangents| a.projects.history.as_ref().unwrap().read(|t| t.steps().map(|s| s.label.clone()).collect::<Vec<_>>());
    assert_eq!(words(&a), words(&b), "the same steps, and it opens on the last one");
    assert_eq!(heard(&mut a), heard(&mut b));
    let now = heard(&mut b);
    a.history(false);
    settle(&mut a);
    assert_eq!(a.settings_of(t).window, Some(Window { from: 0.0, bars: 1.0 }));
    b.history(false);
    settle(&mut b);
    assert_eq!(b.settings_of(t).window, Some(Window { from: 0.0, bars: 1.0 }), "{:?}", b.status);
    let before = heard(&mut b);
    assert_ne!(now, before);
    assert_eq!(heard(&mut a), before);
    b.history(true);
    settle(&mut b);
    assert_eq!(heard(&mut b), now);
}

/// Steps that played the whole file keep all of it; untrimmed, all of it goes along anyway.
#[test]
fn audio_the_history_plays_whole_stays_whole() {
    let ((here, _d), (there, _e)) = (place("tangents-bundle-a"), place("tangents-bundle-b"));
    let (mut a, t, _file) = with_loop(&here);
    window(&mut a, t, 1.0, 1.0);
    for with in [ALL, Options { history: false, trim: false, kits: true }] {
        let to = TempFile::new("tangents-bundle", "x.tgp");
        exported(&mut a, &to, with);
        let it = bundle::import(&there, &to, &mut |_| true).unwrap();
        let x = audio(&there, &it.id);
        assert!((0..4).all(|b| sounds(&x, b)));
    }
    let names: Vec<String> = there.list().into_iter().map(|p| p.name).collect();
    assert!(names.contains(&"night drive".into()) && names.contains(&"night drive 2".into()), "{names:?}");
}

fn kit(store: &Store, id: &str, number: u32, hz: f32) -> Kit {
    let mut k = Kit::new(id.into(), number, "dusty boxes");
    k.instruments[0].samples = vec!["kick.wav".into()];
    let mut sounds = vec![Vec::new(); k.instruments.len()];
    sounds[0] = vec![Source::Bytes(Arc::new(kits::tests::tone_wav(hz, 4_000)))];
    kits::Store::new(store.data()).save(&k, &sounds).unwrap();
    k
}

/// A project's own kit comes along; one here under the same id and number, with other sounds,
/// stays as it is, and the project (its earlier steps too) plays the one it came with.
#[test]
fn a_kit_comes_along_and_never_replaces_one() {
    let ((here, _d), (there, _e)) = (place("tangents-bundle-a"), place("tangents-bundle-b"));
    let k = kit(&here, "kitone", 77, 60.0);
    let other = kit(&there, "kitone", 77, 200.0);
    let mut a = boot(&here);
    let drums = a.studio.drums;
    a.studio.action("hit", |s, key| s.set_drum_hit(key, 0, 0, 240, true)).unwrap();
    a.set_track_kit(drums, Some(&k), CUSTOM_KIT);
    settle(&mut a);
    a.studio.action("bars", |s, key| s.set_bars(key, 2)).unwrap();
    settle(&mut a);
    let to = TempFile::new("tangents-bundle", "x.tgp");
    exported(&mut a, &to, ALL);
    let it = bundle::import(&there, &to, &mut |_| true).unwrap();
    assert_eq!(it.kits.len(), 1);
    let theirs = kits::Store::new(there.data());
    assert_eq!(theirs.load("kitone").unwrap(), other, "the kit here is as it was");
    assert_eq!(theirs.list().len(), 2);
    let mut b = open(&there, &it.id);
    let plays = |b: &Tangents| {
        let id = b.kit_ref(drums).unwrap().id;
        let k = theirs.load(&id).unwrap();
        assert_eq!(b.studio.param_of(drums, "custom").unwrap().round() as u32, k.number);
        std::fs::read(theirs.sample_path(&id, "kick.wav").unwrap()).unwrap()
    };
    let own = kits::tests::tone_wav(60.0, 4_000);
    assert!(plays(&b) == own);
    b.history(false);
    settle(&mut b);
    assert!(plays(&b) == own, "one step back too");
    // The same again: the kit is here now.
    let again = bundle::import(&there, &to, &mut |_| true).unwrap();
    assert!(again.kits.is_empty());
    assert_eq!(theirs.list().len(), 2);
    // Left out, the project says which kit it misses.
    let (third, _f) = place("tangents-bundle-c");
    exported(&mut a, &to, Options { kits: false, ..ALL });
    let it = bundle::import(&third, &to, &mut |_| true).unwrap();
    assert!(kits::Store::new(third.data()).list().is_empty());
    assert!(it.notes.iter().any(|n| n.contains("dusty boxes")), "{:?}", it.notes);
}

/// Dropped on the welcome screen it is imported, highlighted, and the screen stays; the dialog
/// takes the keys while it shows.
#[test]
fn a_bundle_dropped_on_the_welcome_screen_is_imported() {
    let ((here, _d), (there, _e)) = (place("tangents-bundle-a"), place("tangents-bundle-b"));
    let mut a = boot(&here);
    named(&mut a, "night drive");
    let to = TempFile::new("tangents-bundle", "x.TGP");
    exported(&mut a, &to, ALL);
    let mut b = boot(&there);
    b.show_welcome(false);
    let _ = b.update(Message::Audio(crate::app::audio::AudioMsg::Dropped(to.to_path_buf())));
    wait(&mut b);
    assert!(b.gallery.welcome.is_some() && !b.bundle.open(), "nothing to tell: {:?}", b.status);
    let cells = b.gallery_cells();
    let Some(Slot::Project(id)) = cells.get(b.gallery.focus) else { panic!("no project highlighted") };
    let names: Vec<_> = there.list().into_iter().map(|p| (p.id, p.name)).collect();
    assert_eq!(there.read(id).unwrap().name, "night drive", "{:?} {names:?} {cells:?}", b.gallery.focus);
    // One that is not a bundle: said, and nothing made.
    let n = there.list().len();
    std::fs::write(&*to, b"not a zip").unwrap();
    let _ = b.update(msg(BundleMsg::Files(vec![to.to_path_buf()])));
    wait(&mut b);
    assert!(matches!(&b.bundle.stage, Some(Stage::Failed { why, .. }) if why.contains("not a tangents project")));
    assert_eq!(there.list().len(), n);
}
