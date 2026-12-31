//! Custom drum kits in the app (the kits themselves: `crate::kits`).
//!
//! **Choosing.** The drum header's kit group ends with "custom". With it chosen, a chooser
//! beside it lists the user's kits, "create/edit…" first: it opens the kit editor on the
//! track's kit (or a new one). Choosing a kit is one undo step (the sampler's `kit` and
//! `custom` parameters, and the kit's reference in the track's settings, together); choosing
//! "custom" on a track that names no kit takes the first kit there is.
//!
//! **The editor** is a large panel over the window: the kit's name, its instruments (name,
//! pattern name, role, variations as chips: a click plays one through the track, ‹ moves it
//! earlier, × takes it away; dragged, it moves along its instrument or to another one: see
//! `ui::kit_drag`), a tray of files not placed yet (each with "assign to…"), and
//! "choose folder…", "zip…", per instrument "…" for files. Files dropped on the window go to the
//! instrument armed as the drop target (iced reports where nothing was dropped, only what), else
//! through the importer (`kits::import`): its proposal fills the editor for review (sets to
//! switch between) and nothing is written until "save". Saving writes the kit (not an undo
//! step), hands it to the sampler, and puts the track on it. Editing a kit changes it in every
//! project that uses it; the editor says so.
//!
//! **Variations** of a hit: a right click on a hit of a custom kit's row lists the row's
//! variations; choosing one sets it for that hit, or for every selected hit of that row when the
//! hit is selected (one undo step).
//!
//! **A sound into a kit** from the inspector's switch of a drum's sounds: see `kit_add`.
//!
//! **Missing kits.** A track whose kit is not in the kits folder keeps its reference, plays
//! silence, and its header says the kit is missing.

use super::{Message, Tangents};
use crate::kits::import::{self, Gathered, Why};
use crate::kits::{self, Kit, KitRef, MAX_INSTRUMENTS, MAX_VARIATIONS, ROLES, Source, Store};
use crate::model::drums::{GM_MAP, ROWS};
use crate::model::settings;
use iced::{Point, Task};
use soundcraft_dsp::plugins::drum_sampler::{CUSTOM_KIT, PREVIEW_VALUE, VARIATION_CC};
use soundcraft_engine::model::TrackId;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Files dropped within this of each other are taken together.
const DROP_GATHER: Duration = Duration::from_millis(150);

#[derive(Default)]
pub struct KitsState {
    pub store: Option<Store>,
    /// The user's kits, by name.
    pub list: Vec<Kit>,
    pub editor: Option<KitEditor>,
    /// Kit numbers handed to the sampler in this process.
    published: Vec<u32>,
    /// Files dropped, waiting for the rest of the drop.
    pending: Vec<PathBuf>,
    pending_at: Option<Instant>,
    /// The drum grid's variation menu, open.
    pub menu: Option<HitMenu>,
    /// Held by the thread decoding a kit.
    turn: std::sync::Arc<std::sync::Mutex<()>>,
    /// Kits are decoded on the calling thread (tests), not on one of their own.
    pub sync: bool,
}

impl KitsState {
    pub fn new(data: Option<&std::path::Path>) -> KitsState {
        let store = data.map(Store::new);
        let list = store.as_ref().map(Store::list).unwrap_or_default();
        for k in &list {
            kits::remember(k);
        }
        KitsState { store, list, ..KitsState::default() }
    }

    /// Waiting for dropped files.
    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn find(&self, id: &str) -> Option<&Kit> {
        self.list.iter().find(|k| k.id == id)
    }
}

/// The variation menu of a hit: its track and row, the hits it sets, where it opened (in the
/// grid), and the variation those hits play now.
#[derive(Clone, Debug, PartialEq)]
pub struct HitMenu {
    pub track: TrackId,
    pub row: usize,
    pub hits: Vec<(usize, i64)>,
    pub at: Point,
    pub current: u8,
}

/// A sample in the editor: its name, the file name it came with, its bytes' source, and (in
/// the tray) why it was not placed.
#[derive(Clone, Debug)]
pub struct EdSample {
    pub label: String,
    pub file: String,
    pub source: Source,
    pub why: Option<String>,
}

#[derive(Clone, Debug)]
pub struct EdInst {
    pub name: String,
    pub alias: String,
    pub row: usize,
    pub samples: Vec<EdSample>,
}

/// An import being reviewed: what was gathered, the editor before it, the set shown.
#[derive(Clone, Debug)]
pub struct Review {
    gathered: Gathered,
    base: (Vec<EdInst>, Vec<EdSample>, String),
    pub from: String,
    pub sets: Vec<String>,
    pub set: Option<usize>,
}

/// A chooser open in the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdPopup {
    /// Instrument `i`'s role.
    Role(usize),
    /// Where tray item `k` goes.
    Assign(usize),
}

pub struct KitEditor {
    /// The drum track it was opened for (it plays the auditions, and goes on the kit saved).
    pub track: TrackId,
    pub id: String,
    pub number: u32,
    /// Saved before (editing it changes every project that uses it).
    pub existing: bool,
    pub name: String,
    pub instruments: Vec<EdInst>,
    pub tray: Vec<EdSample>,
    /// The instrument files dropped go to.
    pub armed: Option<usize>,
    pub popup: Option<EdPopup>,
    pub review: Option<Review>,
    pub notes: Vec<String>,
    /// "delete" pressed once.
    pub delete_armed: bool,
}

#[derive(Debug, Clone)]
pub enum KitMsg {
    /// The chooser's "create/edit…" (the edited drum track's kit), and "new kit…".
    Edit,
    New,
    /// Put the edited drum track on a kit.
    Use(String),
    Name(String),
    InstName(usize, String),
    InstAlias(usize, String),
    Role(usize, usize),
    Arm(usize),
    Audition(usize, usize),
    RemoveVar(usize, usize),
    Earlier(usize, usize),
    /// A sound dragged from (instrument, place) to (instrument, gap): before the sound now there.
    MoveVar((usize, usize), (usize, usize)),
    /// The list scrolls by this many points under a drag held at its edge.
    DragScroll(f32),
    AddInstrument,
    RemoveInstrument(usize),
    PickFiles(usize),
    ChooseFolder,
    ChooseZip,
    /// Files chosen in a dialog: for instrument `Some(i)`, else for the importer.
    Picked(Option<usize>, Vec<PathBuf>),
    Set(Option<usize>),
    ReviewDone,
    Popup(Option<EdPopup>),
    ClosePopup,
    Assign(usize, usize),
    TrayAudition(usize),
    TrayRemove(usize),
    Save,
    Cancel,
    Delete,
    /// The grid's menu: a variation chosen; closed.
    SetVariation(u8),
    CloseMenu,
    /// A right click on a sound in the inspector's switch, and its menu's choices (see `kit_add`).
    Sound(super::kit_add::SoundMsg),
}

fn ed_sample(label: String, file: String, source: Source) -> EdSample {
    EdSample { label, file, source, why: None }
}

impl KitEditor {
    fn from_kit(track: TrackId, kit: &Kit, store: &Store, existing: bool) -> KitEditor {
        let instruments = kit
            .instruments
            .iter()
            .map(|i| EdInst {
                name: i.name.clone(),
                alias: i.alias.clone(),
                row: i.row,
                samples: i
                    .samples
                    .iter()
                    .filter_map(|s| store.sample_path(&kit.id, s).map(|p| ed_sample(kits::stem(s), s.clone(), Source::File(p))))
                    .collect(),
            })
            .collect();
        KitEditor {
            track,
            id: kit.id.clone(),
            number: kit.number,
            existing,
            name: kit.name.clone(),
            instruments,
            tray: Vec::new(),
            armed: None,
            popup: None,
            review: None,
            notes: Vec::new(),
            delete_armed: false,
        }
    }

    fn free_row(&self) -> Option<usize> {
        (0..ROWS.len()).find(|r| !self.instruments.iter().any(|i| i.row == *r))
    }

    /// Adds `samples` to instrument `i`, up to the cap (the rest to the tray).
    fn add_to(&mut self, i: usize, samples: Vec<EdSample>) {
        let Some(inst) = self.instruments.get_mut(i) else { return };
        for mut s in samples {
            if inst.samples.len() < MAX_VARIATIONS {
                s.why = None;
                inst.samples.push(s);
            } else {
                s.why = Some(Why::Full.text());
                self.tray.push(s);
            }
        }
    }

    /// Moves the sound at `from` (instrument, place) to `to` (instrument, gap: before the sound
    /// now there, or after the last). The order is the variations' numbers. A full instrument
    /// takes no more: the sound stays, and the notes say why.
    fn move_sound(&mut self, from: (usize, usize), to: (usize, usize)) {
        if self.instruments.get(from.0).is_none_or(|x| from.1 >= x.samples.len()) {
            return;
        }
        let Some(target) = self.instruments.get(to.0) else { return };
        if from.0 != to.0 && target.samples.len() >= MAX_VARIATIONS {
            self.notes = vec![format!("{}: {}", target.name, Why::Full.text())];
            return;
        }
        let s = self.instruments[from.0].samples.remove(from.1);
        // The gap, once the sound is out of its own place.
        let at = if from.0 == to.0 && to.1 > from.1 { to.1 - 1 } else { to.1 };
        let list = &mut self.instruments[to.0].samples;
        list.insert(at.min(list.len()), s);
    }

    /// Shows import proposal for set `set` over the editor as it was before the import.
    fn apply_review(&mut self, set: Option<usize>) {
        let Some(review) = self.review.as_mut() else { return };
        review.set = set;
        let (insts, tray, name) = review.base.clone();
        let g = review.gathered.clone();
        let from = review.from.clone();
        self.instruments = insts;
        self.tray = tray;
        self.name = name;
        let p = import::propose(&g, set, &mut |item| {
            let bytes = item.source.read().ok()?;
            kits::decode(item.name(), &bytes).ok().map(|d| import::listen(&d))
        });
        if let Some(r) = self.review.as_mut() {
            r.sets.clone_from(&p.sets);
            r.set = p.set;
        }
        let sample = |k: usize| g.items.get(k).map(|it| ed_sample(it.stem(), it.name().to_string(), it.source.clone()));
        for x in &p.instruments {
            let samples: Vec<EdSample> = x.items.iter().filter_map(|k| sample(*k)).collect();
            match self.instruments.iter().position(|i| i.row == x.row) {
                Some(i) => {
                    // A kit's untouched default instrument takes the proposed name.
                    if self.instruments[i].samples.is_empty() && self.instruments[i].name == ROLES[x.row] {
                        self.instruments[i].name.clone_from(&x.name);
                        self.instruments[i].alias.clone_from(&x.alias);
                    }
                    self.add_to(i, samples);
                }
                None if self.instruments.len() < MAX_INSTRUMENTS => {
                    self.instruments.push(EdInst { name: x.name.clone(), alias: x.alias.clone(), row: x.row, samples });
                    self.instruments.sort_by_key(|i| i.row);
                }
                None => self.tray.extend(samples.into_iter().map(|mut s| {
                    s.why = Some(Why::NoRow.text());
                    s
                })),
            }
        }
        for (k, why) in &p.tray {
            if let Some(mut s) = sample(*k) {
                s.why = Some(why.text());
                self.tray.push(s);
            }
        }
        if !self.existing && self.name == "new kit" {
            self.name = from;
        }
    }

    /// The kit as it would be saved (file names inside the kit given), and each sample's source.
    fn to_kit(&self, store: &Store) -> (Kit, Vec<Vec<Source>>) {
        let mut taken: Vec<String> = Vec::new();
        let mut kit = Kit::new(self.id.clone(), self.number, &self.name);
        kit.instruments.clear();
        let mut sources = Vec::new();
        let mine = store.dir(&self.id);
        for i in &self.instruments {
            let mut names = Vec::new();
            let mut srcs = Vec::new();
            for s in &i.samples {
                // A file of this kit keeps its name; anything else gets one from where it came.
                let stored = matches!(&s.source, Source::File(p) if p.starts_with(&mine))
                    && kits::is_file_name(&s.file)
                    && !taken.iter().any(|t| t.eq_ignore_ascii_case(&s.file));
                let name = if stored { s.file.clone() } else { kits::sample_file_name(&s.file, &taken) };
                taken.push(name.clone());
                names.push(name);
                srcs.push(s.source.clone());
            }
            kit.instruments.push(kits::Instrument {
                name: i.name.trim().to_string(),
                alias: kits::pattern_name(&i.alias),
                row: i.row,
                samples: names,
            });
            sources.push(srcs);
        }
        kit.name = self.name.trim().to_string();
        kit.tidy();
        (kit, sources)
    }
}

impl Tangents {
    /// The custom kit drum track `t` names, if any.
    pub(super) fn kit_ref(&self, t: TrackId) -> Option<KitRef> {
        settings::of(&self.projects.meta.tracks, t.0).kit
    }

    /// Whether drum track `t` plays the custom kit choice.
    pub(super) fn on_custom(&self, t: TrackId) -> bool {
        self.studio.instrument(t).as_deref() == Some(crate::model::drums::DRUM_SAMPLER)
            && self.studio.param_of(t, "kit").is_some_and(|k| k.round() as usize == CUSTOM_KIT)
    }

    /// The kit drum track `t` plays, when it plays a custom one that is there.
    pub(super) fn custom_kit_of(&self, t: TrackId) -> Option<&Kit> {
        if !self.on_custom(t) {
            return None;
        }
        self.kit_ref(t).and_then(|r| self.kits.find(&r.id))
    }

    /// The name of drum track `t`'s missing kit (it names one that is not in the kits folder).
    pub(super) fn missing_kit(&self, t: TrackId) -> Option<String> {
        let r = self.kit_ref(t).filter(|_| self.on_custom(t))?;
        self.kits.find(&r.id).is_none().then_some(r.name)
    }

    /// Hands kit `kit` to the sampler (decoding off the audio thread, on a thread of its own,
    /// unless `now`).
    fn publish_kit(&mut self, kit: &Kit, now: bool) {
        let Some(store) = self.kits.store.clone() else { return };
        if !self.kits.published.contains(&kit.number) {
            self.kits.published.push(kit.number);
        }
        let kit = kit.clone();
        if now || self.kits.sync {
            let bad = kits::publish(&store, &kit);
            if let Some(e) = bad.first() {
                self.report(Err(format!("kit {}: {e}", kit.name)));
            }
        } else {
            // One at a time, each the kit as it is stored by then: of two changes in a row, the
            // later is the one heard.
            let turn = std::sync::Arc::clone(&self.kits.turn);
            std::thread::spawn(move || {
                let _turn = turn.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                kits::publish(&store, &store.load(&kit.id).unwrap_or(kit));
            });
        }
    }

    /// After a project opens: the kits its drum tracks name are handed to the sampler, and a
    /// track whose sampler holds another number than its kit's (a kit made again elsewhere) is
    /// set right, before any undo history.
    pub(super) fn use_kits(&mut self, now: bool) {
        let mut fix = Vec::new();
        for d in self.studio.drum_tracks() {
            let Some(r) = self.kit_ref(d.track) else { continue };
            let Some(kit) = self.kits.find(&r.id).cloned() else { continue };
            if !self.kits.published.contains(&kit.number) {
                self.publish_kit(&kit, now);
            }
            if self.on_custom(d.track) && self.studio.param_of(d.track, "custom").map(|c| c.round() as u32) != Some(kit.number) {
                fix.push((d.track, kit.number));
            }
        }
        if !fix.is_empty() {
            let r = self.studio.action("kit numbers", |s, k| fix.iter().try_for_each(|(t, n)| s.set_drum_param_of(k, *t, "custom", *n as f32)));
            self.report(r);
            self.studio.reset_history();
        }
    }

    /// Puts drum track `t` on `kit` (none: on stock kit `stock`): one undo step.
    pub(super) fn set_track_kit(&mut self, t: TrackId, kit: Option<&Kit>, stock: usize) {
        let mut all = self.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        s.kit = kit.map(|k| KitRef { id: k.id.clone(), name: k.name.clone() }).or(if stock == CUSTOM_KIT { s.kit } else { None });
        settings::put(&mut all, t.0, s);
        if let Some(k) = kit
            && !self.kits.published.contains(&k.number)
        {
            self.publish_kit(&k.clone(), false);
        }
        let key = self.studio.gesture("kit");
        let mark = self.new_mark();
        self.projects.set_tracks(all);
        let r = (|| {
            self.studio.set_drum_param_of(&key, t, "kit", stock as f32)?;
            if let Some(k) = kit {
                self.studio.set_drum_param_of(&key, t, "custom", k.number as f32)?;
            }
            // The track's pattern reads its kit's names.
            self.regenerate(&key)?;
            self.mark_settings(&key, mark)
        })();
        self.studio.end_gesture();
        self.report(r);
    }

    /// The kit group's choice `v` for the edited drum track (see the module text).
    pub(super) fn choose_kit(&mut self, v: f32) {
        let t = self.studio.drums;
        let stock = v.round().max(0.0) as usize;
        if stock != CUSTOM_KIT {
            self.set_track_kit(t, None, stock);
            return;
        }
        let named = self.kit_ref(t).and_then(|r| self.kits.find(&r.id).cloned());
        let kit = named.or_else(|| if self.kit_ref(t).is_none() { self.kits.list.first().cloned() } else { None });
        self.set_track_kit(t, kit.as_ref(), CUSTOM_KIT);
        if kit.is_none() && self.kits.list.is_empty() {
            self.status = Some(("no custom kits yet: create one from the chooser".into(), Instant::now()));
        }
    }

    /// Opens the kit editor on the edited drum track's kit (`fresh`: on a new one).
    fn open_kit_editor(&mut self, fresh: bool) {
        self.view.popup = None;
        let Some(store) = self.kits.store.clone() else {
            self.report(Err("kits need the tangents data folder".into()));
            return;
        };
        let t = self.studio.drums;
        let current = if fresh { None } else { self.kit_ref(t).and_then(|r| self.kits.find(&r.id).cloned()) };
        self.kits.editor = Some(match current {
            Some(k) => KitEditor::from_kit(t, &k, &store, true),
            None => KitEditor::from_kit(t, &Kit::new(Store::new_id(), store.free_number(), "new kit"), &store, false),
        });
    }

    /// Plays `s` through drum track `t` (see the sampler's preview kit).
    fn audition_sample(&mut self, t: TrackId, row: usize, s: &EdSample) {
        let r = s.source.read().and_then(|b| kits::decode(&s.label, &b));
        match r {
            Ok(d) => {
                kits::publish_preview(&d);
                let ch = self.studio.audition_channel(t);
                self.audition.control(ch, VARIATION_CC, PREVIEW_VALUE);
                self.audition.play(ch, GM_MAP.note(row), 110, Duration::from_millis(400));
            }
            Err(e) => self.report(Err(e)),
        }
    }

    /// Files for the editor: to the armed instrument, else through the importer.
    fn take_files(&mut self, to: Option<usize>, paths: Vec<PathBuf>) {
        let Some(ed) = self.kits.editor.as_mut() else { return };
        let g = import::gather(&paths);
        ed.notes.clone_from(&g.notes);
        if g.skipped > 0 {
            ed.notes.push(format!("{} files that are not audio were passed over", g.skipped));
        }
        if g.items.is_empty() {
            ed.notes.push("no audio found there".into());
            return;
        }
        match to.filter(|i| *i < ed.instruments.len()) {
            Some(i) => {
                let samples = g.items.iter().map(|it| ed_sample(it.stem(), it.name().to_string(), it.source.clone())).collect();
                ed.add_to(i, samples);
            }
            None => {
                // A second import while one is shown: the first stays as it is shown.
                let base = (ed.instruments.clone(), ed.tray.clone(), ed.name.clone());
                let from = g.name.clone();
                ed.review = Some(Review { gathered: g, base, from, sets: Vec::new(), set: None });
                ed.apply_review(Some(0));
            }
        }
    }

    /// Files dropped while the editor is open (several arrive one by one: taken together).
    pub(super) fn kit_drop(&mut self, p: PathBuf) {
        self.kits.pending.push(p);
        self.kits.pending_at = Some(Instant::now());
    }

    /// The upkeep tick: a drop complete is taken.
    pub(super) fn kits_tick(&mut self, now: Instant) {
        if self.kits.pending_at.is_some_and(|at| now.duration_since(at) >= DROP_GATHER) {
            self.kits.pending_at = None;
            let paths = std::mem::take(&mut self.kits.pending);
            let to = self.kits.editor.as_ref().and_then(|e| e.armed);
            self.take_files(to, paths);
        }
    }

    fn save_kit(&mut self) {
        let Some(store) = self.kits.store.clone() else { return };
        let Some(ed) = self.kits.editor.as_mut() else { return };
        // Every new sound is read first: what cannot be goes back to the tray, saying why.
        let mut bad = Vec::new();
        for inst in &mut ed.instruments {
            let mut keep = Vec::new();
            for s in std::mem::take(&mut inst.samples) {
                match s.source.read().and_then(|b| kits::decode(&s.file, &b)) {
                    Ok(_) => keep.push(s),
                    Err(e) => bad.push(EdSample { why: Some(e), ..s }),
                }
            }
            inst.samples = keep;
        }
        if !bad.is_empty() {
            let n = bad.len();
            ed.notes = bad.iter().filter_map(|s| s.why.clone()).take(3).collect();
            ed.tray.extend(bad);
            self.report(Err(format!("{n} sound(s) could not be read: moved to the tray; save again to keep the rest")));
            return;
        }
        let (kit, sources) = ed.to_kit(&store);
        let t = ed.track;
        if let Err(e) = store.save(&kit, &sources) {
            self.report(Err(format!("the kit was not saved: {e}")));
            return;
        }
        kits::withdraw(soundcraft_dsp::plugins::drum_sampler::PREVIEW_KIT);
        self.kits.editor = None;
        self.kit_stored(&store, &kit);
        let on_it = self.kit_ref(t).is_some_and(|r| r.id == kit.id) && self.on_custom(t);
        if self.studio.is_drum_track(t) && (!on_it || self.kit_ref(t).is_some_and(|r| r.name != kit.name)) {
            self.set_track_kit(t, Some(&kit), CUSTOM_KIT);
        } else {
            // Its names and variations may have changed: the patterns follow.
            let key = self.studio.gesture("kit patterns");
            let r = self.regenerate(&key);
            self.studio.end_gesture();
            self.report(r);
        }
        self.status = Some((format!("kit \"{}\" saved", kit.name), Instant::now()));
    }

    /// After `kit` was written: listed, and heard from now on in every project using it.
    pub(super) fn kit_stored(&mut self, store: &Store, kit: &Kit) {
        self.kits.list = store.list();
        kits::remember(kit);
        self.publish_kit(kit, false);
    }

    fn delete_kit(&mut self) {
        let Some(ed) = self.kits.editor.as_mut() else { return };
        if !ed.existing {
            self.kits.editor = None;
            return;
        }
        if !ed.delete_armed {
            ed.delete_armed = true;
            return;
        }
        let (id, number, name) = (ed.id.clone(), ed.number, ed.name.clone());
        let r = self.kits.store.as_ref().map_or(Ok(()), |s| s.delete(&id));
        if r.is_ok() {
            kits::forget(&id);
            kits::withdraw(number);
            self.kits.published.retain(|n| *n != number);
            self.kits.list.retain(|k| k.id != id);
            self.kits.editor = None;
            self.status = Some((format!("kit \"{name}\" deleted"), Instant::now()));
        }
        self.report(r);
    }

    /// The system's file or folder dialog for the editor.
    fn kit_dialog(&mut self, to: Option<usize>, folder: bool, zip: bool) -> Task<Message> {
        if !self.dialogs {
            return Task::none();
        }
        let title = if folder {
            "choose a folder of drum sounds"
        } else if zip {
            "choose a zip of drum sounds"
        } else {
            "choose drum sounds"
        };
        let dialog = rfd::AsyncFileDialog::new().set_title(title);
        if folder {
            Task::perform(async move { dialog.pick_folder().await.map(|h| vec![h.path().to_path_buf()]) }, move |p| {
                Message::Kits(KitMsg::Picked(to, p.unwrap_or_default()))
            })
        } else if zip {
            let dialog = dialog.add_filter("zip", &["zip", "ZIP"]);
            Task::perform(async move { dialog.pick_file().await.map(|h| vec![h.path().to_path_buf()]) }, move |p| {
                Message::Kits(KitMsg::Picked(to, p.unwrap_or_default()))
            })
        } else {
            let dialog = dialog.add_filter("audio", &import::AUDIO);
            Task::perform(async move { dialog.pick_files().await.map(|hs| hs.iter().map(|h| h.path().to_path_buf()).collect()) }, move |p| {
                Message::Kits(KitMsg::Picked(to, p.unwrap_or_default()))
            })
        }
    }

    /// A right click on drum grid `t` at `at`: the variation menu of the hit there, if its row
    /// has variations to choose from.
    /// A hit's variation menu, for a right click at `at`; false if there is none there.
    pub(super) fn hit_menu(&mut self, at: Point) -> bool {
        let t = self.studio.drums;
        self.kits.menu = None;
        let Some(kit) = self.custom_kit_of(t) else { return false };
        let (rows, row_h, vp, steps) = (self.drum_rows(t), self.drum_row_h_of(t), self.view.vp, self.grid_of(t).steps_in(self.studio.ticks_per_bar()));
        let l = crate::model::drum_select::Layout { rows: &rows, row_h, vp, steps };
        let Some(hit) = l.hit_at(&self.hits, at.x, at.y) else { return false };
        if kit.variations(hit.0) < 2 {
            return false;
        }
        let hits = if self.view.drum_sel.contains(&hit) { self.view.drum_sel.iter().copied().filter(|h| h.0 == hit.0).collect() } else { vec![hit] };
        let current = self.studio.drum_hits_full(t).iter().find(|h| (h.0, h.1) == hit).map_or(0, |h| h.4);
        self.kits.menu = Some(HitMenu { track: t, row: hit.0, hits, at, current });
        true
    }

    pub(super) fn kits_msg(&mut self, m: KitMsg) -> Task<Message> {
        match m {
            KitMsg::Edit => self.open_kit_editor(false),
            KitMsg::New => self.open_kit_editor(true),
            KitMsg::Use(id) => {
                self.view.popup = None;
                if let Some(k) = self.kits.find(&id).cloned() {
                    self.set_track_kit(self.studio.drums, Some(&k), CUSTOM_KIT);
                }
            }
            KitMsg::SetVariation(v) => {
                if let Some(menu) = self.kits.menu.take() {
                    let r = self.studio.action("variation", |s, k| s.set_drum_variation(k, menu.track, &menu.hits, v));
                    self.report(r);
                }
            }
            KitMsg::CloseMenu => self.kits.menu = None,
            KitMsg::Sound(m) => return self.sound_msg(m),
            KitMsg::Save => self.save_kit(),
            KitMsg::Cancel => {
                self.kits.editor = None;
                kits::withdraw(soundcraft_dsp::plugins::drum_sampler::PREVIEW_KIT);
            }
            KitMsg::Delete => self.delete_kit(),
            KitMsg::DragScroll(y) => {
                return iced::widget::operation::scroll_by(super::kits_view::LIST, iced::widget::operation::AbsoluteOffset { x: 0.0, y });
            }
            KitMsg::PickFiles(i) => return self.kit_dialog(Some(i), false, false),
            KitMsg::ChooseFolder => return self.kit_dialog(None, true, false),
            KitMsg::ChooseZip => return self.kit_dialog(None, false, true),
            KitMsg::Picked(to, paths) => {
                if !paths.is_empty() {
                    self.take_files(to, paths);
                }
            }
            KitMsg::Audition(i, j) => {
                let Some(ed) = self.kits.editor.as_ref() else { return Task::none() };
                if let Some((row, s)) = ed.instruments.get(i).and_then(|x| x.samples.get(j).map(|s| (x.row, s.clone()))) {
                    self.audition_sample(ed.track, row, &s);
                }
            }
            KitMsg::TrayAudition(k) => {
                let Some(ed) = self.kits.editor.as_ref() else { return Task::none() };
                if let Some(s) = ed.tray.get(k).cloned() {
                    self.audition_sample(ed.track, 0, &s);
                }
            }
            other => {
                if let Some(ed) = self.kits.editor.as_mut() {
                    edit_editor(ed, other);
                }
            }
        }
        Task::none()
    }
}

/// The editor's own changes (no app state).
fn edit_editor(ed: &mut KitEditor, m: KitMsg) {
    if !matches!(m, KitMsg::Delete) {
        ed.delete_armed = false;
    }
    match m {
        KitMsg::Name(s) => ed.name = s.chars().take(60).collect(),
        KitMsg::InstName(i, s) => {
            if let Some(x) = ed.instruments.get_mut(i) {
                x.name = s.chars().take(40).collect();
            }
        }
        KitMsg::InstAlias(i, s) => {
            if let Some(x) = ed.instruments.get_mut(i) {
                x.alias = kits::pattern_name(&s).chars().take(16).collect();
            }
        }
        KitMsg::Role(i, row) => {
            ed.popup = None;
            if row >= ROWS.len() || i >= ed.instruments.len() {
                return;
            }
            // The instrument on that row takes this one's (they swap).
            let old = ed.instruments[i].row;
            if let Some(o) = ed.instruments.iter_mut().find(|x| x.row == row) {
                o.row = old;
            }
            ed.instruments[i].row = row;
            let armed = ed.armed.map(|a| ed.instruments.get(a).map(|x| x.row));
            ed.instruments.sort_by_key(|x| x.row);
            ed.armed = armed.flatten().and_then(|r| ed.instruments.iter().position(|x| x.row == r));
        }
        KitMsg::Arm(i) => ed.armed = if ed.armed == Some(i) { None } else { Some(i) },
        KitMsg::RemoveVar(i, j) => {
            if let Some(x) = ed.instruments.get_mut(i)
                && j < x.samples.len()
            {
                x.samples.remove(j);
            }
        }
        KitMsg::Earlier(i, j) => {
            if let Some(x) = ed.instruments.get_mut(i)
                && j > 0
                && j < x.samples.len()
            {
                x.samples.swap(j - 1, j);
            }
        }
        KitMsg::MoveVar(from, to) => ed.move_sound(from, to),
        KitMsg::AddInstrument => match ed.free_row() {
            Some(row) => {
                ed.instruments.push(EdInst { name: ROLES[row].into(), alias: ROWS[row].into(), row, samples: Vec::new() });
                ed.instruments.sort_by_key(|x| x.row);
            }
            None => ed.notes = vec![format!("{MAX_INSTRUMENTS} instruments at most: one per drum row")],
        },
        KitMsg::RemoveInstrument(i) => {
            if i < ed.instruments.len() {
                let x = ed.instruments.remove(i);
                // Its sounds wait in the tray (cancel brings everything back).
                ed.tray.extend(x.samples.into_iter().map(|mut s| {
                    s.why = Some(format!("was {}", x.name));
                    s
                }));
                ed.armed = None;
            }
        }
        KitMsg::Set(s) => ed.apply_review(s),
        KitMsg::ReviewDone => ed.review = None,
        KitMsg::Popup(p) => ed.popup = if ed.popup == p { None } else { p },
        KitMsg::ClosePopup => ed.popup = None,
        KitMsg::Assign(k, i) => {
            ed.popup = None;
            if k < ed.tray.len() && i < ed.instruments.len() {
                let s = ed.tray.remove(k);
                ed.add_to(i, vec![s]);
            }
        }
        KitMsg::TrayRemove(k) if k < ed.tray.len() => {
            ed.tray.remove(k);
        }
        _ => {}
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::app::Message;
    use crate::kits::tests::{sample_kit, tone_wav};
    use crate::tempdir::TempDir;

    /// An app with a kits folder in a temp dir holding the sample kit.
    pub(crate) fn app_with_kit() -> (crate::app::Tangents, TempDir, Kit) {
        let dir = TempDir::new("tangents-app-kits");
        let store = Store::new(&dir);
        let kit = sample_kit(&store);
        let mut a = crate::app::roll::tests_support::app();
        a.kits = KitsState::new(Some(&dir));
        a.kits.sync = true;
        (a, dir, kit)
    }

    /// The left channel of the arrangement's first half second, bounced.
    pub(crate) fn render_drums(a: &mut crate::app::Tangents) -> Vec<f32> {
        let (s, _) = a.studio.loop_range();
        let range = soundcraft_time::Range::new(s, s + 24_000);
        let mut r = soundcraft_mix::RangeRender::new(a.studio.engine.session(), None, range, 1024);
        let mut out = Vec::new();
        while let Some((c, n)) = r.next_block(a.studio.engine.session()) {
            out.extend_from_slice(&c[0][..n]);
        }
        out
    }

    #[test]
    fn choosing_a_kit_is_one_undo_step_and_reads_back() {
        let (mut a, _dir, kit) = app_with_kit();
        let t = a.studio.drums;
        let _ = a.update(Message::DrumKit(CUSTOM_KIT as f32));
        assert!(a.on_custom(t));
        assert_eq!(a.kit_ref(t).map(|r| r.id), Some(kit.id.clone()), "the first kit there is");
        assert_eq!(a.studio.param_of(t, "custom"), Some(kit.number as f32));
        let _ = a.update(Message::DrumKit(1.0));
        assert!(!a.on_custom(t) && a.kit_ref(t).is_none(), "a stock kit lets the custom one go");
        let _ = a.update(Message::Undo);
        assert!(a.on_custom(t) && a.kit_ref(t).is_some(), "undo brings it back");
        let _ = a.update(Message::Undo);
        assert!(!a.on_custom(t) && a.kit_ref(t).is_none());
        let _ = a.update(Message::Redo);
        assert_eq!(a.kit_ref(t).map(|r| r.name), Some("test".into()));
    }

    #[test]
    fn a_missing_kit_keeps_its_reference_and_says_so() {
        let (mut a, dir, kit) = app_with_kit();
        let t = a.studio.drums;
        let _ = a.update(Message::Kits(KitMsg::Use(kit.id.clone())));
        Store::new(&dir).delete(&kit.id).unwrap();
        a.kits = KitsState::new(Some(&dir));
        assert_eq!(a.missing_kit(t), Some("test".into()));
        assert_eq!(a.kit_ref(t).map(|r| r.id), Some(kit.id.clone()), "never lost");
        assert!(a.custom_kit_of(t).is_none());
        // It plays silence, and nothing breaks.
        a.use_kits(true);
        let _ = a.update(Message::Tick(Instant::now()));
    }

    #[test]
    fn the_editor_imports_reviews_and_saves() {
        let (mut a, dir, _) = app_with_kit();
        let src = TempDir::new("tangents-kit-src");
        std::fs::create_dir_all(src.join("My Kit")).unwrap();
        for (n, hz) in [("Kick1", 60.0), ("Kick2", 70.0), ("Snare", 300.0), ("Chh", 5000.0), ("weird", 900.0)] {
            std::fs::write(src.join(format!("My Kit/{n}.wav")), tone_wav(hz, 2400)).unwrap();
        }
        std::fs::write(src.join("My Kit/readme.txt"), "x").unwrap();
        let _ = a.update(Message::Kits(KitMsg::New));
        let _ = a.update(Message::Kits(KitMsg::Picked(None, vec![src.join("My Kit")])));
        let ed = a.kits.editor.as_ref().unwrap();
        assert_eq!(ed.name, "My Kit", "named after the folder");
        assert_eq!(ed.instruments.iter().find(|i| i.row == 0).unwrap().samples.len(), 2);
        assert_eq!(ed.tray.len(), 1, "the unknown name waits");
        assert!(ed.notes.iter().any(|n| n.contains("not audio")));
        // Assigned by click: to the clap.
        let clap = ed.instruments.iter().position(|i| i.row == 3).unwrap();
        let _ = a.update(Message::Kits(KitMsg::Assign(0, clap)));
        let _ = a.update(Message::Kits(KitMsg::InstName(clap, "weird clap".into())));
        let _ = a.update(Message::Kits(KitMsg::Save));
        assert!(a.kits.editor.is_none(), "{:?}", a.status);
        let saved = a.kits.list.iter().find(|k| k.name == "My Kit").unwrap().clone();
        assert_eq!(saved.variation_names(0), ["Kick1", "Kick2"]);
        assert_eq!(saved.on_row(3).unwrap().name, "weird clap");
        assert!(Store::new(&dir).sample_path(&saved.id, "weird.wav").unwrap().is_file(), "a copy in the kit's folder");
        // The track it was opened for is on it, as one undo step.
        let t = a.studio.drums;
        assert_eq!(a.kit_ref(t).map(|r| r.id), Some(saved.id.clone()));
        let _ = a.update(Message::Undo);
        assert_ne!(a.kit_ref(t).map(|r| r.id), Some(saved.id.clone()));
        assert!(Store::new(&dir).load(&saved.id).is_ok(), "saving a kit is not undone");
    }

    #[test]
    fn a_bad_sound_goes_back_to_the_tray_on_save() {
        let (mut a, _dir, _) = app_with_kit();
        let src = TempDir::new("tangents-kit-bad");
        std::fs::write(src.join("kick.wav"), b"RIFF nonsense").unwrap();
        std::fs::write(src.join("snare.wav"), tone_wav(300.0, 1000)).unwrap();
        let _ = a.update(Message::Kits(KitMsg::New));
        let _ = a.update(Message::Kits(KitMsg::Picked(None, vec![src.join("kick.wav"), src.join("snare.wav")])));
        let _ = a.update(Message::Kits(KitMsg::Save));
        let ed = a.kits.editor.as_ref().expect("not saved");
        assert_eq!(ed.tray.len(), 1);
        assert!(ed.tray[0].why.as_deref().is_some_and(|w| w.contains("not audio")));
        let _ = a.update(Message::Kits(KitMsg::Save));
        assert!(a.kits.editor.is_none(), "saved with the rest");
    }

    #[test]
    fn editing_a_kit_changes_it_everywhere() {
        let (mut a, _dir, kit) = app_with_kit();
        let t = a.studio.drums;
        let _ = a.update(Message::Kits(KitMsg::Use(kit.id.clone())));
        let _ = a.update(Message::Kits(KitMsg::Edit));
        assert!(a.kits.editor.as_ref().is_some_and(|e| e.existing && e.id == kit.id));
        let _ = a.update(Message::Kits(KitMsg::RemoveVar(0, 0)));
        let _ = a.update(Message::Kits(KitMsg::Name("renamed".into())));
        let _ = a.update(Message::Kits(KitMsg::Save));
        let k = a.kits.find(&kit.id).unwrap();
        assert_eq!((k.name.as_str(), k.variations(0)), ("renamed", 2));
        assert_eq!(crate::kits::known(&kit.id).map(|k| k.variations(0)), Some(2), "patterns read the new count");
        assert_eq!(a.kit_ref(t).map(|r| r.name), Some("renamed".into()));
    }

    #[test]
    fn drops_go_to_the_armed_instrument() {
        let (mut a, _dir, kit) = app_with_kit();
        let _ = a.update(Message::Kits(KitMsg::Use(kit.id.clone())));
        let _ = a.update(Message::Kits(KitMsg::Edit));
        let src = TempDir::new("tangents-kit-drop");
        std::fs::write(src.join("01.wav"), tone_wav(80.0, 1000)).unwrap();
        std::fs::write(src.join("02.wav"), tone_wav(90.0, 1000)).unwrap();
        let _ = a.update(Message::Kits(KitMsg::Arm(0)));
        let _ = a.update(Message::Audio(super::super::audio::AudioMsg::Dropped(src.join("01.wav"))));
        let _ = a.update(Message::Audio(super::super::audio::AudioMsg::Dropped(src.join("02.wav"))));
        assert_eq!(a.kits.editor.as_ref().unwrap().instruments[0].samples.len(), 3, "not yet: the drop is gathered");
        a.kits_tick(Instant::now() + Duration::from_secs(1));
        assert_eq!(a.kits.editor.as_ref().unwrap().instruments[0].samples.len(), 5, "both, on the kick");
        assert!(a.studio.audio_tracks().is_empty(), "not audio tracks while the editor is open");
    }

    /// The sounds of the editor's instrument `i`.
    fn sounds(a: &crate::app::Tangents, i: usize) -> Vec<String> {
        a.kits.editor.as_ref().map(|e| e.instruments[i].samples.iter().map(|s| s.label.clone()).collect()).unwrap_or_default()
    }

    /// The app on the sample kit (kick k1 k2 k3, snare), its editor open.
    fn editing() -> (crate::app::Tangents, TempDir, Kit) {
        let (mut a, dir, kit) = app_with_kit();
        let _ = a.update(Message::Kits(KitMsg::Use(kit.id.clone())));
        let _ = a.update(Message::Kits(KitMsg::Edit));
        (a, dir, kit)
    }

    #[test]
    fn a_sound_moves_along_its_instrument_and_to_another() {
        let (mut a, _dir, _) = editing();
        let mv = |a: &mut crate::app::Tangents, from, to| drop(a.update(Message::Kits(KitMsg::MoveVar(from, to))));
        mv(&mut a, (0, 0), (0, 3));
        assert_eq!(sounds(&a, 0), ["k2", "k3", "k1"], "to the end");
        mv(&mut a, (0, 2), (0, 1));
        assert_eq!(sounds(&a, 0), ["k2", "k1", "k3"], "back between");
        mv(&mut a, (0, 1), (0, 2));
        assert_eq!(sounds(&a, 0), ["k2", "k1", "k3"], "beside itself: as it was");
        mv(&mut a, (0, 0), (1, 1));
        assert_eq!((sounds(&a, 0), sounds(&a, 1)), (vec!["k1".into(), "k3".into()], vec!["snare".into(), "k2".into()]), "after the last");
        mv(&mut a, (0, 1), (1, 1));
        assert_eq!(sounds(&a, 1), ["snare", "k3", "k2"], "in between");
        mv(&mut a, (0, 0), (2, 0));
        assert!(sounds(&a, 0).is_empty(), "the kick is silent, and still there");
        assert_eq!(sounds(&a, 2), ["k1"]);
        // Places that are not there change nothing.
        mv(&mut a, (0, 0), (1, 0));
        mv(&mut a, (1, 0), (99, 0));
        assert_eq!(sounds(&a, 1), ["snare", "k3", "k2"]);
        // A full instrument takes no more, and says so.
        let ed = a.kits.editor.as_mut().unwrap();
        ed.instruments[2].samples = vec![ed.instruments[2].samples[0].clone(); MAX_VARIATIONS];
        mv(&mut a, (1, 0), (2, 0));
        assert_eq!((sounds(&a, 1).len(), sounds(&a, 2).len()), (3, MAX_VARIATIONS));
        assert!(a.kits.editor.as_ref().unwrap().notes[0].contains("at most"));
    }

    #[test]
    fn the_order_is_saved_and_heard_and_a_kit_left_alone_stays_the_same() {
        let (mut a, dir, kit) = editing();
        let store = Store::new(&dir);
        let _ = a.update(Message::Kits(KitMsg::Save));
        assert_eq!(store.load(&kit.id).unwrap(), kit, "opened and saved: the same kit");
        let bytes = |f: &str| std::fs::read(store.sample_path(&kit.id, f).unwrap()).unwrap();
        let k3 = bytes("k3.wav");
        // One hit of the kick's first sound, then the same hit after k3 is put first.
        let t = a.studio.drums;
        a.use_kits(true);
        let old: Vec<(usize, i64)> = a.studio.drum_hits_full(t).iter().map(|h| (h.0, h.1)).collect();
        a.studio.action("clear", |s, k| s.delete_drum_hits(k, t, &old)).unwrap();
        a.studio.action("h", |s, k| s.add_drum_hits(k, t, &[(0, 0, 960, 100, 2)])).unwrap();
        let third = render_drums(&mut a);
        a.studio.action("v", |s, k| s.set_drum_variation(k, t, &[(0, 0)], 0)).unwrap();
        let first = render_drums(&mut a);
        let differ = |x: &[f32], y: &[f32]| x.iter().zip(y).fold(0.0f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(differ(&first, &third) > 1.0e-2);
        let _ = a.update(Message::Kits(KitMsg::Edit));
        let _ = a.update(Message::Kits(KitMsg::MoveVar((0, 2), (0, 0))));
        let _ = a.update(Message::Kits(KitMsg::MoveVar((0, 1), (1, 0))));
        let _ = a.update(Message::Kits(KitMsg::Save));
        let saved = store.load(&kit.id).unwrap();
        assert_eq!((saved.variation_names(0), saved.variation_names(1)), (vec!["k3".into(), "k2".into()], vec!["k1".into(), "snare".into()]));
        assert_eq!(bytes("k3.wav"), k3, "each file its own sound");
        assert!(differ(&render_drums(&mut a), &third) < 1.0e-4, "the kick's first sound is now what its third was");
    }

    /// The middle of the button that says `label` (a chip's name).
    pub(crate) fn chip_at(l: &mut crate::look::Look, label: &str) -> Point {
        struct Texts(Vec<(String, iced::Rectangle)>);
        impl iced::advanced::widget::Operation for Texts {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
                operate(self);
            }
            fn text(&mut self, _id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle, text: &str) {
                self.0.push((text.to_string(), bounds));
            }
        }
        let mut t = Texts(Vec::new());
        l.operate(&mut t);
        t.0.iter().find(|(s, _)| s == label).map(|(_, r)| r.center()).expect(label)
    }

    #[test]
    fn a_chip_dragged_moves_a_click_plays_and_escape_or_outside_cancels() {
        let Ok(mut l) = crate::look::Look::new(crate::app::Tangents::boot(None)) else { return };
        let dir = TempDir::new("tangents-kit-drag");
        l.app.kits = KitsState::new(Some(&dir));
        l.step("msg=kit-edit").unwrap();
        let drag = |l: &mut crate::look::Look, how: &str, from: Point, to: Point| l.step(&format!("{how}={},{},{},{}", from.x, from.y, to.x, to.y)).unwrap();
        let (tight, loose, hall) = (chip_at(&mut l, "tight"), chip_at(&mut l, "loose"), chip_at(&mut l, "hall"));
        // A click plays it, also when the pointer slips a little.
        let clicked = l.click_messages(tight);
        assert!(clicked.iter().any(|m| matches!(m, Message::Kits(KitMsg::Audition(1, 0)))), "{clicked:?}");
        drag(&mut l, "drag", tight, Point::new(tight.x + 2.0, tight.y + 1.0));
        assert_eq!(sounds(&l.app, 1), ["tight", "rimmy", "loose"]);
        // Escape, then outside the list.
        drag(&mut l, "hold", tight, hall);
        l.step("key=escape").unwrap();
        l.step("release").unwrap();
        drag(&mut l, "drag", tight, Point::new(4.0, tight.y));
        assert_eq!((sounds(&l.app, 1).len(), sounds(&l.app, 3).len()), (3, 2), "cancelled");
        assert!(l.app.kits.editor.is_some());
        // Along its instrument, then into another's.
        drag(&mut l, "drag", tight, Point::new(loose.x + 60.0, loose.y));
        assert_eq!(sounds(&l.app, 1), ["rimmy", "loose", "tight"]);
        let rimmy = chip_at(&mut l, "rimmy");
        drag(&mut l, "drag", rimmy, Point::new(hall.x - 30.0, hall.y));
        assert_eq!((sounds(&l.app, 1), sounds(&l.app, 3)), (vec!["loose".into(), "tight".into()], vec!["rimmy".into(), "hall".into(), "dry".into()]));
        // On the clap's head line: after its last.
        let (loose, rimmy) = (chip_at(&mut l, "loose"), chip_at(&mut l, "rimmy"));
        drag(&mut l, "drag", loose, Point::new(rimmy.x, rimmy.y - 28.0));
        assert_eq!(sounds(&l.app, 3), ["rimmy", "hall", "dry", "loose"]);
        // Held at the list's foot, it scrolls there.
        l.step("size=960x640").unwrap();
        let tight = chip_at(&mut l, "tight");
        let before = chip_at(&mut l, "shaker");
        drag(&mut l, "hold", tight, Point::new(tight.x, 640.0 - 48.0 - 66.0));
        for _ in 0..60 {
            l.step("wait=30").unwrap();
        }
        l.step("release").unwrap();
        assert!(sounds(&l.app, 1).is_empty(), "taken to a row that was out of sight ({before:?})");
        let to = l.app.kits.editor.as_ref().unwrap().instruments.iter().position(|x| x.samples.iter().any(|s| s.label == "tight")).unwrap();
        assert!(to >= 11, "{to}");
    }

    /// The selection panel on hits of one sound: its variations to pick, and the velocity.
    #[test]
    fn the_panel_picks_the_selected_hits_variation_and_velocity() {
        let (mut a, _dir, kit) = app_with_kit();
        let t = a.studio.drums;
        let _ = a.update(Message::Kits(KitMsg::Use(kit.id.clone())));
        let old: Vec<(usize, i64)> = a.studio.drum_hits_full(t).iter().map(|h| (h.0, h.1)).collect();
        a.studio.action("clear", |s, k| s.delete_drum_hits(k, t, &old)).unwrap();
        a.studio.action("h", |s, k| s.add_drum_hits(k, t, &[(0, 0, 240, 100, 0), (0, 960, 240, 80, 0)])).unwrap();
        a.read_drum_tracks();
        a.view.drum_sel = vec![(0, 0), (0, 960)];
        a.view.focus = crate::state::Focus::Drums;
        let _ = a.update(Message::Tip(crate::app::tips::TipMsg::Variation(2)));
        assert!(a.studio.drum_hits_full(t).iter().all(|h| h.4 == 2));
        let _ = a.update(Message::Tip(crate::app::tips::TipMsg::Velocity(80.0)));
        let _ = a.update(Message::Tip(crate::app::tips::TipMsg::Done));
        let v: Vec<u8> = a.studio.drum_hits_full(t).iter().map(|h| h.3).collect();
        assert_eq!(v, [90, 70], "from their mean, 10 down each");
    }

    #[test]
    fn the_grid_menu_and_a_pattern_pick_the_same_variation() {
        let (mut a, _dir, kit) = app_with_kit();
        let t = a.studio.drums;
        let _ = a.update(Message::Kits(KitMsg::Use(kit.id.clone())));
        a.use_kits(true);
        // The new project's beat out of the way.
        let old: Vec<(usize, i64)> = a.studio.drum_hits_full(t).iter().map(|h| (h.0, h.1)).collect();
        a.studio.action("clear", |s, k| s.delete_drum_hits(k, t, &old)).unwrap();
        // As long as a pattern's quarter note (a sampler hears note-offs).
        a.studio.action("h", |s, k| s.add_drum_hits(k, t, &[(0, 0, 960, 100, 0)])).unwrap();
        a.read_drum_tracks();
        a.kits.menu = Some(HitMenu { track: t, row: 0, hits: vec![(0, 0)], at: Point::ORIGIN, current: 0 });
        let _ = a.update(Message::Kits(KitMsg::SetVariation(2)));
        assert_eq!(a.studio.drum_hits_full(t)[0].4, 2);
        let by_menu = render_drums(&mut a);
        // The same hit from a pattern: bd:2.
        a.studio.action("clear", |s, k| s.delete_drum_hits(k, t, &[(0, 0)])).unwrap();
        let mut all = a.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        s.code = Some("bd:2 ~ ~ ~".into());
        settings::put(&mut all, t.0, s);
        a.projects.set_tracks(all);
        // The editor reads the new code.
        a.pattern.editors.clear();
        a.apply_pattern(t);
        let gens = a.studio.generated_of(a.studio.drum_clip);
        assert_eq!(gens.iter().map(|g| (g.pitch, g.var)).collect::<Vec<_>>(), [(36, 2)]);
        let by_pattern = render_drums(&mut a);
        let peak = by_menu.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.01, "it sounds");
        let diff = by_menu.iter().zip(&by_pattern).fold(0.0f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(diff < 1.0e-4, "the same sound ({diff})");
        // And another variation sounds otherwise.
        let mut all = a.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        s.code = Some("bd:1 ~ ~ ~".into());
        settings::put(&mut all, t.0, s);
        a.projects.set_tracks(all);
        // The editor reads the new code.
        a.pattern.editors.clear();
        a.apply_pattern(t);
        let other = render_drums(&mut a);
        assert!(other.iter().zip(&by_pattern).any(|(x, y)| (x - y).abs() > 1.0e-3));
        // Custom names: the snare's alias, and an unknown name lists the kit's.
        let c = super::super::pattern::compile_for(&a.projects.meta.tracks, t, "fat:0 bd", true).unwrap().unwrap();
        let gens = crate::pattern::notes::generate(
            &c,
            &crate::pattern::notes::Target { bar: 3840, bars: 1, kind: crate::pattern::notes::Kind::Drums { map: &GM_MAP }, velocity: 100 },
        )
        .0;
        assert_eq!(gens.iter().map(|g| g.pitch).collect::<Vec<_>>(), [38, 36]);
        let e = super::super::pattern::compile_for(&a.projects.meta.tracks, t, "conga", true).unwrap_err();
        assert!(e.msg.contains("fat") && e.msg.contains("kick"), "{}", e.msg);
        // bd:5 wraps round the kick's three.
        let c = super::super::pattern::compile_for(&a.projects.meta.tracks, t, "bd:5", true).unwrap().unwrap();
        let g = crate::pattern::notes::generate(
            &c,
            &crate::pattern::notes::Target { bar: 3840, bars: 1, kind: crate::pattern::notes::Kind::Drums { map: &GM_MAP }, velocity: 100 },
        )
        .0;
        assert_eq!(g[0].var, 2);
    }

    /// The project bounced: its left channel's peak.
    fn bounced_peak(a: &mut crate::app::Tangents) -> f32 {
        let f = crate::tempdir::TempFile::new("tangents-kit-bounce", "b.wav");
        let _ = a.update(Message::Tick(Instant::now()));
        a.studio.bounce(&f).unwrap();
        let (ch, _) = crate::recording::read_wav(&f).unwrap();
        ch[0].iter().fold(0.0f32, |m, x| m.max(x.abs()))
    }

    #[test]
    fn a_custom_kit_keeps_row_mutes_and_variance() {
        let (mut a, _dir, kit) = app_with_kit();
        let t = a.studio.drums;
        let _ = a.update(Message::Kits(KitMsg::Use(kit.id.clone())));
        let old: Vec<(usize, i64)> = a.studio.drum_hits_full(t).iter().map(|h| (h.0, h.1)).collect();
        a.studio.action("clear", |s, k| s.delete_drum_hits(k, t, &old)).unwrap();
        let bar = a.studio.ticks_per_bar();
        let hits: Vec<_> = (0..a.studio.bars()).flat_map(|b| (0..4).map(move |q| (0, b * bar + q * 960, 240, 100, 2))).collect();
        a.studio.action("h", |s, k| s.add_drum_hits(k, t, &hits)).unwrap();
        assert!(bounced_peak(&mut a) > 0.05, "the custom kick sounds");
        let _ = a.update(Message::Mix(super::super::mixer::MixMsg::RowMute(t.0, 0, true)));
        assert!(bounced_peak(&mut a) < 1.0e-3, "and its row mutes");
        let _ = a.update(Message::Mix(super::super::mixer::MixMsg::RowMute(t.0, 0, false)));
        let _ = a.update(Message::Variance(super::super::variance::VarianceMsg::On(t.0)));
        assert!(bounced_peak(&mut a) > 0.05, "variance plays the custom kit too");
    }

    #[test]
    fn a_hits_variation_survives_moves_copies_undo_and_duplication() {
        let (mut a, _dir, kit) = app_with_kit();
        let t = a.studio.drums;
        let _ = a.update(Message::Kits(KitMsg::Use(kit.id.clone())));
        a.studio.action("h", |s, k| s.add_drum_hits(k, t, &[(0, 0, 240, 100, 0), (1, 960, 240, 90, 0)])).unwrap();
        a.studio.action("v", |s, k| s.set_drum_variation(k, t, &[(0, 0)], 2)).unwrap();
        a.studio.action("m", |s, k| s.move_drum_hits(k, t, &[(0, 0)], &[(0, 480)])).unwrap();
        assert!(a.studio.drum_hits_full(t).contains(&(0, 480, 240, 100, 2)), "moved, variation and all");
        a.studio.undo().unwrap();
        assert!(a.studio.drum_hits_full(t).contains(&(0, 0, 240, 100, 2)));
        a.studio.undo().unwrap();
        assert!(a.studio.drum_hits_full(t).contains(&(0, 0, 240, 100, 0)), "the variation undone");
        a.studio.redo().unwrap();
        a.read_drum_tracks();
        let copy = a.duplicate_track(t).unwrap();
        assert_eq!(a.studio.drum_hits_full(copy), a.studio.drum_hits_full(t));
        assert_eq!(a.kit_ref(copy), a.kit_ref(t), "the copy plays the same kit");
        assert_eq!(a.studio.param_of(copy, "custom"), Some(kit.number as f32));
    }
}
