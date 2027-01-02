//! The open project on disk: which one it is, its tangents file, and autosave. The session is
//! written through the engine (`Studio::save`) next to the tangents file, a short while after the
//! last change (and when switching projects or quitting). Without a store (screenshots, tests)
//! nothing is ever written.

use crate::model::drums;
use crate::model::grid::Grid;
use crate::model::project::{self, ProjectFile, Store};
use crate::studio::{Res, Studio};
use std::time::{Duration, Instant};

/// A set of folded rows' keys.
type Folded = std::collections::BTreeSet<String>;

/// Quiet time after the last change before an autosave.
pub const AUTOSAVE_AFTER: Duration = Duration::from_millis(1500);

pub struct Projects {
    pub store: Option<Store>,
    /// Made by "new project" (not opened): its first view opens at the new-project defaults (see
    /// `state::View::with_home`).
    pub fresh: bool,
    pub meta: ProjectFile,
    /// The engine revision last written, and when a later one was first seen.
    saved_rev: u64,
    changed_at: Option<Instant>,
    /// The tangents file changed (name, grid) without an engine edit.
    meta_dirty: bool,
    /// A copy of a project is being made (see `Store::copy_project`).
    pub copying: bool,
    /// Its editing history on disk (see `history`; none without a store).
    pub history: Option<crate::history::History>,
    /// The project behind the welcome screen at start: nothing chosen yet, so it is never
    /// saved (and has no history) until "new project" makes it real.
    pub placeholder: bool,
}

impl Projects {
    pub fn new(store: Option<Store>, meta: ProjectFile, rev: u64) -> Projects {
        let history = store.as_ref().map(|s| crate::history::History::open(&s.dir(&meta.id)));
        Projects { store, fresh: false, meta, saved_rev: rev, changed_at: None, meta_dirty: false, copying: false, history, placeholder: false }
    }

    /// The welcome screen's stand-in: a new project that is not saved (see `placeholder`).
    pub fn placeholder(store: Option<Store>) -> (Studio, Projects, Option<String>) {
        let mut note = None;
        // Never heard, so without the new mix (its effects would start for nothing).
        let studio = Studio::new().unwrap_or_else(|e| {
            note = Some(e);
            Studio::empty()
        });
        let meta = ProjectFile::new(project::new_id(), project::now());
        let rev = studio.engine.revision;
        let mut p = Projects::new(store, meta, rev);
        p.history = None;
        p.placeholder = true;
        (studio, p, note)
    }

    /// Opens the last project of `store`, or makes a new one. Falls back to a new project when
    /// the last one cannot be read (and says why).
    pub fn boot(store: Option<Store>) -> (Studio, Projects, Option<String>) {
        let mut note = None;
        if let Some(s) = &store
            && let Some(id) = s.last()
        {
            match Self::load(s, &id) {
                Ok((studio, meta)) => {
                    let rev = studio.engine.revision;
                    return (studio, Projects::new(store, meta, rev), None);
                }
                Err(e) => note = Some(format!("could not open the last project: {e}")),
            }
        }
        // A new project (in the app: a store; without one, a test's plain studio).
        let made = if store.is_some() { Studio::new_project() } else { Studio::new() };
        let studio = made.unwrap_or_else(|e| {
            note = Some(e);
            Studio::empty()
        });
        let mut meta = ProjectFile::new(project::new_id(), project::now());
        // A new project's shuffle (see `Studio::new_project`), kept in the tangents file.
        meta.swing = f64::from(studio.swing());
        let rev = studio.engine.revision;
        let mut p = Projects::new(store, meta, rev);
        p.fresh = p.store.is_some();
        p.meta_dirty = p.store.is_some();
        (studio, p, note)
    }

    /// Opens a project. Should the rendered notes in the session not be what its shapes render
    /// to (a session saved without its tangents file, say), they are rendered again, and the
    /// history starts after that repair.
    pub fn load(store: &Store, id: &str) -> Res<(Studio, ProjectFile)> {
        let meta = store.read(id)?;
        // A history a newer tangents wrote is not written to by this one (see `history::newer`).
        if let Some(f) = crate::history::newer(&store.dir(id)) {
            return Err(format!(
                "{} (its history is format {f}, this tangents reads up to {}): update tangents to open it",
                project::NEWER,
                crate::history::FORMAT
            ));
        }
        let studio = Studio::open(&store.session_path(id))?;
        Projects::prepare(store, studio, meta)
    }

    /// A project's studio made ready from its session and tangents file (as saved, or a step of
    /// its history): kits, row mutes, the active instrument, stops, shuffles, grains, and the
    /// rendered and generated notes made again when they do not match. A file from an older
    /// tangents is brought up to date (see `pin_old_default`, `parts::repair_long_starts`); its
    /// history then records the change as a step "opened" (see `History::opened`).
    pub fn prepare(store: &Store, mut studio: Studio, mut meta: ProjectFile) -> Res<(Studio, ProjectFile)> {
        // The piano roll instruments' kind first (it is in the tangents file): without it they
        // count as canvas instruments, and the shapes would render into them.
        studio.rolls = super::roll_tracks::rolls_in(&meta.tracks);
        // Its custom kits' names and sounds, before its patterns are checked.
        for k in crate::kits::Store::new(store.data()).list() {
            crate::kits::remember(&k);
        }
        // A file from before version 4: its long parts' and loops' starts at their beginnings.
        if meta.version < project::VERSION {
            super::parts::repair_long_starts(&studio, &mut meta.tracks);
        }
        pin_old_default(&mut meta, studio.instruments().first().map(|i| i.track));
        let base = studio.base_drums;
        studio.set_row_mutes_of(base, drums::mutes_from_names(&meta.muted_rows));
        for d in studio.drum_tracks() {
            if let Some(names) = meta.drum_mutes.get(&d.track.0.to_string()) {
                studio.set_row_mutes_of(d.track, drums::mutes_from_names(names));
            }
        }
        studio.set_active(meta.active);
        studio.set_stopped_tracks(&meta.stopped);
        (studio.looping, studio.region) = (!meta.loop_off, meta.loop_region);
        studio.set_swing(meta.swing as f32);
        super::settings::apply_swings(&mut studio, &meta.tracks);
        super::settings::apply_grains(&mut studio, &meta.tracks);
        let audible = crate::model::group::audible_shapes(&meta.shapes, &meta.group_muted, &meta.group_soloed);
        let want = super::canvas::render_for(&studio, &audible, meta.grid(), &meta.tracks);
        // Code patterns' notes are made again the same way (a file saved by an older tangents,
        // or a session saved without its tangents file). Rendered notes in a piano roll
        // instrument (from an older tangents that opened projects before it knew their piano
        // roll instruments) go.
        let stale = want != studio.rendered() || studio.rolls_hold_rendered();
        let sends = super::sends::Sends::of_file(&studio, &meta);
        if stale || !super::pattern::generated_in_step(&studio, &meta.shapes, meta.grid(), &meta.tracks, &sends) {
            let generated = super::pattern::generate_for(&studio, &meta.shapes, meta.grid(), &meta.tracks, &sends);
            studio.action("repair", |s, k| {
                s.replace_rendered(k, &want)?;
                super::canvas::set_detail_velocities(s, &meta.tracks)?;
                super::canvas::set_shape_velocities(s, &audible, meta.grid(), &meta.tracks, &Default::default())?;
                for (_, clip, gens, _) in &generated {
                    s.replace_generated(k, *clip, gens)?;
                }
                sends.put_nudges(s, k, (meta.grid(), &meta.tracks), &generated)
            })?;
            studio.reset_history();
        }
        Ok((studio, meta))
    }

    /// The canvas shapes changed (they are saved in the tangents file).
    pub fn set_shapes(&mut self, shapes: &[crate::model::shapes::Shape]) {
        // (Links do not count when shapes are compared: see `Shape::link`.)
        if self.meta.shapes != shapes || self.meta.shapes.iter().zip(shapes).any(|(a, b)| a.link != b.link) {
            self.meta.shapes = shapes.to_vec();
            self.meta_dirty = true;
        }
    }

    /// The zoom changed (saved in the tangents file; not an undo step).
    pub fn set_zoom(&mut self, z: crate::model::project::Zoom) {
        if self.meta.zoom != Some(z) {
            self.meta.zoom = Some(z);
            self.meta_dirty = true;
        }
    }

    /// Main's tg-brick folded or opened by the user (saved in the tangents file; not an undo
    /// step).
    pub fn set_folded(&mut self, folded: std::collections::BTreeSet<String>) {
        if self.meta.folded != folded {
            self.meta.folded = folded;
            self.meta_dirty = true;
        }
    }

    /// The hotspots and the folded rows changed by `f` (saved in the tangents file; not an undo
    /// step; see `hotspots`).
    pub fn edit_rows(&mut self, f: impl FnOnce(&mut Vec<String>, &mut Folded, &mut Folded)) {
        let m = &mut self.meta;
        let before = (m.hotspots.clone(), m.rows_folded.clone(), m.hot_folded.clone());
        f(&mut m.hotspots, &mut m.rows_folded, &mut m.hot_folded);
        if (&m.hotspots, &m.rows_folded, &m.hot_folded) != (&before.0, &before.1, &before.2) {
            self.meta_dirty = true;
        }
    }

    pub fn set_brick_folded(&mut self, folded: bool) {
        if self.meta.brick_folded != folded {
            self.meta.brick_folded = folded;
            self.meta_dirty = true;
        }
    }

    pub fn set_editor(&mut self, e: crate::state::Editor) {
        if self.meta.editor != e.name() {
            self.meta.editor = e.name().to_string();
            self.meta_dirty = true;
        }
    }

    pub fn set_tab(&mut self, ch: crate::model::mix::Channel) {
        if self.meta.tab != ch.name() {
            self.meta.tab = ch.name().to_string();
            self.meta_dirty = true;
        }
    }

    /// The shuffle amount changed (saved in the tangents file; not an undo step).
    pub fn set_swing(&mut self, amount: f32) {
        let a = f64::from(amount);
        if (self.meta.swing - a).abs() > 1e-6 {
            self.meta.swing = a;
            self.meta_dirty = true;
        }
    }

    /// The tempo lock switched on (at a tempo) or off (saved in the tangents file; not an undo
    /// step).
    pub fn set_tempo_lock(&mut self, at: Option<f64>) {
        if self.meta.tempo_lock != at {
            self.meta.tempo_lock = at;
            self.meta_dirty = true;
        }
    }

    /// The extract popup's snapping changed.
    pub fn set_extract_snap(&mut self, grid: bool, scale: bool) {
        if (self.meta.extract_grid, self.meta.extract_scale) != (grid, scale) {
            (self.meta.extract_grid, self.meta.extract_scale) = (grid, scale);
            self.meta_dirty = true;
        }
    }

    /// The extract popup's octave changed (none: auto).
    pub fn set_extract_octave(&mut self, octave: Option<i8>) {
        if self.meta.extract_octave != octave {
            self.meta.extract_octave = octave;
            self.meta_dirty = true;
        }
    }

    /// The device panels' gamepad state changed (saved in the tangents file; not an undo step).
    pub fn set_pad_devices(&mut self, d: Vec<super::pad_map::PadDevice>) {
        if self.meta.pad_devices != d {
            self.meta.pad_devices = d;
            self.meta_dirty = true;
        }
    }

    /// tg-chop's samples' names changed (saved in the tangents file; not an undo step).
    pub fn set_chop(&mut self, chop: std::collections::BTreeMap<String, crate::chop_samples::ChopRef>) {
        if self.meta.chop != chop {
            self.meta.chop = chop;
            self.meta_dirty = true;
        }
    }

    /// The chord field changed (see `model::chords`).
    /// The project's names for its spaces (not an undo step: a superset is harmless).
    pub fn set_spaces(&mut self, spaces: std::collections::BTreeMap<String, crate::spaces::SpaceRef>) {
        if self.meta.spaces != spaces {
            self.meta.spaces = spaces;
            self.meta_dirty = true;
        }
    }

    pub fn set_matrix(&mut self, matrix: crate::model::matrix::Matrix) {
        if self.meta.matrix != matrix {
            self.meta.matrix = matrix;
            self.meta_dirty = true;
        }
    }

    /// The performance panel's values or place (not an undo step).
    pub fn set_perf(&mut self, perf: crate::model::project::Perf) {
        if self.meta.perf != perf {
            self.meta.perf = perf;
            self.meta_dirty = true;
        }
    }

    pub fn set_chords(&mut self, field: crate::model::chords::Field) {
        if self.meta.chords != field {
            self.meta.chords = field;
            self.meta_dirty = true;
        }
    }

    /// The chord field's transposition depth (an undo step, through the canvas' marks).
    pub fn set_depth(&mut self, depth: crate::model::depth::Depth) {
        self.set_chords(crate::model::chords::Field { depth, ..self.meta.chords.clone() });
    }

    /// A file made from the project (a mixdown; see `model::artifacts`): recorded, not an undo
    /// step.
    pub fn add_artifact(&mut self, a: crate::model::artifacts::Artifact) {
        self.meta.artifacts.push(a);
        self.meta_dirty = true;
    }

    /// The song parts changed (see `model::sections`; an undo step, through the canvas' marks).
    pub fn set_sections(&mut self, sections: Vec<crate::model::sections::Section>) {
        if self.meta.sections != sections {
            self.meta.sections = sections;
            self.meta_dirty = true;
        }
    }

    /// The chord scratchpad changed (an undo step, through the canvas' marks).
    /// The canvas groups muted and soloed (see `groups`).
    pub fn set_group_flags(&mut self, muted: Vec<u64>, soloed: Vec<u64>) {
        if self.meta.group_muted != muted || self.meta.group_soloed != soloed {
            self.meta.group_muted = muted;
            self.meta.group_soloed = soloed;
            self.meta_dirty = true;
        }
    }

    /// The mute hotkey of `at` (`base`: the default drum track; see `model::mute_keys`): saved in
    /// the tangents file, not an undo step.
    pub fn set_mute_key(&mut self, base: soundcraft_engine::model::TrackId, at: crate::model::mute_keys::MuteAt, key: Option<crate::model::mute_keys::Hotkey>) {
        crate::model::mute_keys::give(&mut self.meta.mute_keys, base.0, at, key);
        self.meta_dirty = true;
    }

    /// Only the flags of groups `ids` kept: mute and solo, lock and hide, mute hotkeys (see `groups`).
    pub fn keep_group_flags(&mut self, ids: &[u64]) {
        let gone = |t: &u64| {
            // (`u64::MAX` itself is no group's flag: nothing to take from.)
            *t >= u64::MAX / 2 && (u64::MAX - 1).checked_sub(*t).is_some_and(|g| !ids.contains(&g))
        };
        let (m, s) = (self.meta.group_muted.clone(), self.meta.group_soloed.clone());
        self.set_group_flags(m.into_iter().filter(|g| ids.contains(g)).collect(), s.into_iter().filter(|g| ids.contains(g)).collect());
        self.meta_dirty |= crate::model::mute_keys::keep_groups(&mut self.meta.mute_keys, ids);
        for list in [&mut self.meta.hidden, &mut self.meta.locked] {
            if list.iter().any(gone) {
                list.retain(|t| !gone(t));
                self.meta_dirty = true;
            }
        }
    }

    pub fn set_scratchpad(&mut self, pad: Vec<crate::model::chords::Abs>) {
        if self.meta.scratchpad != pad {
            self.meta.scratchpad = pad;
            self.meta_dirty = true;
        }
    }

    /// The progression rows changed (an undo step, through the canvas' marks).
    pub fn set_progressions(&mut self, rows: Vec<crate::model::progressions::Progression>) {
        if self.meta.progressions != rows {
            self.meta.progressions = rows;
            self.meta_dirty = true;
        }
    }

    /// The structures changed (as [`Self::set_progressions`]).
    pub fn set_structures(&mut self, all: Vec<crate::model::structures::Structure>) {
        if self.meta.structures != all {
            self.meta.structures = all;
            self.meta_dirty = true;
        }
    }

    /// What plays the chords with the song now, and where the playhead is (see
    /// `ProjectFile::playing`; not an undo step). The playhead alone does not ask for a save (it
    /// moves all the time): it is written with the next, and there is one when a project is left.
    pub fn set_left_off(&mut self, playing: Option<crate::model::structures::Line>, playhead: i64) {
        self.meta.playhead = playhead;
        if self.meta.playing != playing {
            self.meta.playing = playing;
            self.meta_dirty = true;
        }
    }

    /// The 3D view that floats now (see `ProjectFile::floating`; not an undo step). How it stands
    /// alone does not ask for a save, as the playhead does not.
    pub fn set_floating(&mut self, now: Option<crate::model::project::Floating>) {
        let whose = |f: Option<crate::model::project::Floating>| f.map(|f| (f.track, f.slot));
        self.meta_dirty |= whose(self.meta.floating) != whose(now);
        self.meta.floating = now;
    }

    /// The linked copies of notes and hits changed (as [`Self::set_progressions`]).
    pub fn set_note_links(&mut self, all: Vec<crate::model::note_link::Group>) {
        if self.meta.note_links != all {
            self.meta.note_links = all;
            self.meta_dirty = true;
        }
    }

    /// The chord lane's mode: the scratchpad's chords or the key's.
    pub fn set_lane_scratch(&mut self, on: bool) {
        if self.meta.lane_scratch != on {
            self.meta.lane_scratch = on;
            self.meta_dirty = true;
        }
    }

    /// Tracks' own settings changed (see `model::settings`).
    pub fn set_tracks(&mut self, tracks: crate::model::settings::Tracks) {
        if self.meta.tracks != tracks {
            self.meta.tracks = tracks;
            self.meta_dirty = true;
        }
    }

    /// Track `id` gets colour `hex` ("#rrggbb"), or its default again (`None`).
    pub fn set_color(&mut self, id: u64, hex: Option<String>) {
        let k = id.to_string();
        let changed = match hex {
            Some(h) => self.meta.colors.insert(k, h.clone()).as_ref() != Some(&h),
            None => self.meta.colors.remove(&k).is_some(),
        };
        self.meta_dirty |= changed;
    }

    pub fn set_active(&mut self, i: usize) {
        if self.meta.active != i {
            self.meta.active = i;
            self.meta_dirty = true;
        }
    }

    pub fn grid(&self) -> Grid {
        self.meta.grid()
    }

    pub fn set_grid(&mut self, g: Grid) {
        self.meta.grid = g.label();
        self.meta_dirty = true;
    }

    /// The drum row mutes changed (they are saved in the tangents file).
    pub fn note_row_mutes(&mut self, studio: &Studio) {
        self.write_row_mutes(studio);
        self.meta_dirty = true;
    }

    fn write_row_mutes(&mut self, studio: &Studio) {
        self.meta.muted_rows = drums::names_of(&studio.row_mutes_of(studio.base_drums));
        self.meta.drum_mutes = studio
            .all_row_mutes()
            .into_iter()
            .filter(|(t, names)| *t != studio.base_drums && !names.is_empty())
            .map(|(t, names)| (t.0.to_string(), names))
            .collect();
    }

    /// The stopped tracks changed (saved in the tangents file; not an undo step).
    pub fn note_stopped(&mut self, studio: &Studio) {
        let ids = studio.stopped_ids();
        if self.meta.stopped != ids {
            self.meta.stopped = ids;
            self.meta_dirty = true;
        }
    }

    /// The loop switch or region changed (saved in the tangents file; not an undo step).
    pub fn note_loop(&mut self, studio: &Studio) {
        let now = (!studio.looping, studio.region);
        if (self.meta.loop_off, self.meta.loop_region) != now {
            (self.meta.loop_off, self.meta.loop_region) = now;
            self.meta_dirty = true;
        }
    }

    /// Canvas instrument `t`'s shapes locked / hidden (see `canvas_list`).
    pub fn is_locked(&self, t: soundcraft_engine::model::TrackId) -> bool {
        self.meta.locked.contains(&t.0)
    }

    pub fn is_hidden(&self, t: soundcraft_engine::model::TrackId) -> bool {
        self.meta.hidden.contains(&t.0)
    }

    /// Locks or unlocks (`hide` false), or hides or shows (true), canvas instrument `t`'s shapes
    /// (saved in the tangents file; not an undo step).
    pub fn toggle_view_flag(&mut self, t: soundcraft_engine::model::TrackId, hide: bool) {
        let list = if hide { &mut self.meta.hidden } else { &mut self.meta.locked };
        match list.iter().position(|x| *x == t.0) {
            Some(i) => {
                list.remove(i);
            }
            None => list.push(t.0),
        }
        self.meta_dirty = true;
    }

    /// Track `t`'s height set by hand (see `app::heights`), if any.
    pub fn height_of(&self, t: soundcraft_engine::model::TrackId) -> Option<f32> {
        self.meta.heights.get(&t.0).copied()
    }

    /// Sets (or with None forgets) track `t`'s height (saved in the tangents file; not an undo
    /// step).
    pub fn set_height(&mut self, t: soundcraft_engine::model::TrackId, h: Option<f32>) {
        let changed = match h {
            Some(h) => self.meta.heights.insert(t.0, h) != Some(h),
            None => self.meta.heights.remove(&t.0).is_some(),
        };
        self.meta_dirty |= changed;
    }

    /// Changes automation strip `key`'s fold or height (saved in the tangents file; not an undo
    /// step).
    pub fn set_auto_view(&mut self, key: u64, f: impl FnOnce(&mut crate::model::project::AutoView)) {
        let v = self.meta.autos.entry(key).or_default();
        let was = *v;
        f(v);
        self.meta_dirty |= *v != was;
    }

    pub fn hides_unused(&self, t: soundcraft_engine::model::TrackId) -> bool {
        self.meta.hide_unused.contains(&t.0)
    }

    /// Drum track `t` shows only its used rows, or every row again (saved in the tangents file).
    pub fn toggle_hide_unused(&mut self, t: soundcraft_engine::model::TrackId) {
        match self.meta.hide_unused.iter().position(|x| *x == t.0) {
            Some(i) => {
                self.meta.hide_unused.remove(i);
            }
            None => self.meta.hide_unused.push(t.0),
        }
        self.meta_dirty = true;
    }

    /// Changes the project's own words (tags, to-dos; see `model::jottings`): saved with the
    /// next autosave, not an undo step.
    pub fn edit_jottings(&mut self, f: impl FnOnce(&mut ProjectFile)) {
        let before = (self.meta.tags.clone(), self.meta.todos.clone(), self.meta.notes.clone());
        f(&mut self.meta);
        if (&self.meta.tags, &self.meta.todos, &self.meta.notes) != (&before.0, &before.1, &before.2) {
            self.meta_dirty = true;
        }
    }

    /// The notes as typed: kept at once (a save or a new version reads them), written once the
    /// typing settles (`notes_settled`).
    pub fn type_notes(&mut self, text: String) {
        self.meta.notes = text;
    }

    /// The typed notes are to be written (the typing has settled).
    pub fn notes_settled(&mut self) {
        self.meta_dirty = true;
    }

    pub fn rename(&mut self, name: &str) {
        let name = name.trim();
        let name = if name.is_empty() { "untitled" } else { name };
        if self.meta.name != name {
            self.meta.name = name.to_string();
            self.meta_dirty = true;
        }
    }

    /// Notes an engine revision; true when there is something to save.
    pub fn note(&mut self, rev: u64, now: Instant) -> bool {
        if rev != self.saved_rev && self.changed_at.is_none() {
            self.changed_at = Some(now);
        }
        self.pending()
    }

    /// How long the oldest unsaved change has waited (zero when none).
    pub fn waiting(&self, now: Instant) -> Duration {
        self.changed_at.map_or(Duration::ZERO, |t| now.saturating_duration_since(t))
    }

    pub fn pending(&self) -> bool {
        !self.placeholder && self.store.is_some() && (self.changed_at.is_some() || self.meta_dirty)
    }

    /// Saves when the last change has settled (or at once with `force`).
    pub fn autosave(&mut self, studio: &mut Studio, now: Instant, force: bool) -> Res<bool> {
        if !self.pending() {
            return Ok(false);
        }
        let settled = self.changed_at.is_none_or(|t| now.duration_since(t) >= AUTOSAVE_AFTER);
        if !force && !settled {
            return Ok(false);
        }
        self.save(studio).map(|()| true)
    }

    /// Writes session and tangents file now.
    pub fn save(&mut self, studio: &mut Studio) -> Res<()> {
        let Some(store) = self.store.clone().filter(|_| !self.placeholder) else { return Ok(()) };
        studio.save(&store.session_path(&self.meta.id))?;
        let m = &mut self.meta;
        m.updated = project::now();
        m.bars = studio.bars();
        m.bpm = studio.bpm();
        m.synth_instrument = studio.instrument(studio.synth).unwrap_or_default();
        m.drum_instrument = studio.instrument(studio.base_drums).unwrap_or_default();
        self.write_row_mutes(studio);
        let m = &mut self.meta;
        m.active = studio.active;
        m.swing = f64::from(studio.swing());
        if let Some(h) = &self.history {
            m.history_bytes = h.read(|t| t.bytes);
        }
        store.write(m)?;
        // The tile's picture (a failure to write it costs only the picture: it is made again
        // from the files when listed).
        let preview = crate::model::preview::build(studio.engine.session(), m, Some(&store.dir(&m.id)));
        if let Err(e) = crate::model::preview::write(&store, &m.id, &preview) {
            crate::applog::line(&format!("preview: {e}"));
        }
        // Where the saved session keeps its audio, for history steps that name it otherwise.
        if let Some(h) = &self.history {
            for (key, path) in crate::history::saved_audio(&store.session_path(&self.meta.id)) {
                h.note_audio(key, &path);
            }
        }
        self.saved_rev = studio.engine.revision;
        self.changed_at = None;
        self.meta_dirty = false;
        Ok(())
    }
}

impl super::Tangents {
    /// Holds the lock of the project open now (see `lock`), when this app locks at all: a new
    /// project open lets the old one go. A placeholder (the welcome screen's) is not locked.
    pub(super) fn keep_lock(&mut self) {
        let want = match &self.projects.store {
            Some(s) if self.locking && !self.projects.placeholder => Some(s.dir(&self.projects.meta.id)),
            _ => None,
        };
        if self.lock.as_ref().and_then(|l| l.dir()) == want.as_deref() {
            return;
        }
        self.lock = None;
        let Some(dir) = want.filter(|d| d.is_dir()) else { return };
        match crate::lock::take(&dir) {
            Ok(h) => self.lock = Some(h),
            Err(e) => crate::applog::line(&format!("lock: {e}")),
        }
    }
}

/// A project from before the signature red (a tangents file older than version 3) keeps the old
/// violet for its first instrument (`first`), unless that has a colour of its own already. Not
/// marked for saving: opening such a file pins the same colour every time, and a later save
/// writes it down with the new version.
pub fn pin_old_default(meta: &mut ProjectFile, first: Option<soundcraft_engine::model::TrackId>) {
    if meta.version >= project::VERSION {
        return;
    }
    if meta.version < project::SIGNATURE_RED
        && let Some(t) = first
    {
        meta.colors.entry(t.0.to_string()).or_insert_with(|| crate::ui::palette::hex(crate::ui::theme::OLD_FIRST));
    }
    meta.version = project::VERSION;
}

#[cfg(test)]
mod tests {
    use super::Projects;
    use crate::model::notes::NoteKey;
    use crate::model::project::Store;
    use std::time::{Duration, Instant};

    /// A store in a temp folder (gone when the folder returned is dropped).
    fn temp_store() -> (Store, crate::tempdir::TempDir) {
        let dir = crate::tempdir::TempDir::new("tangents-projects");
        (Store::new(dir.to_path_buf()), dir)
    }

    #[test]
    fn autosave_waits_for_quiet_then_round_trips() {
        let (store, _dir) = temp_store();
        let root = store.root().to_path_buf();
        let (mut studio, mut p, note) = Projects::boot(Some(store));
        assert!(note.is_none());
        p.rename("night drive");
        studio.toggle_row_mute(7);
        p.note_row_mutes(&studio);
        studio.set_swing(0.25);
        p.set_swing(studio.swing());
        let n = NoteKey { pitch: 63, start: 240, length: 480 };
        studio.action("add", |s, k| s.add_note(k, &n)).unwrap();
        let t0 = Instant::now();
        assert!(p.note(studio.engine.revision, t0));
        assert!(!p.autosave(&mut studio, t0, false).unwrap(), "not before things settle");
        assert!(p.autosave(&mut studio, t0 + Duration::from_secs(2), false).unwrap());
        assert!(!p.pending());
        let id = p.meta.id.clone();

        let (again, p2, note) = Projects::boot(Some(Store::new(root.clone())));
        assert!(note.is_none());
        assert_eq!(p2.meta.id, id, "the last project opens again");
        assert_eq!(p2.meta.name, "night drive");
        assert_eq!(again.notes(), vec![n]);
        assert!(again.row_mutes()[7] && again.row_mutes().iter().filter(|m| **m).count() == 1, "the muted row stays muted");
        assert_ne!(again.muted_pitches(), 0, "and reaches the pitch filter");
        assert_eq!((p2.meta.swing, again.swing()), (0.25, 0.25), "the shuffle comes back");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn overrides_colours_and_odd_grids_round_trip_and_old_files_open() {
        use crate::model::settings::{TrackSettings, put};
        let (store, _dir) = temp_store();
        let root = store.root().to_path_buf();
        let (mut studio, mut p, _) = Projects::boot(Some(store));
        let (synth, drums) = (studio.synth, studio.base_drums);
        p.set_grid(crate::model::grid::Grid { den: 7, triplet: false });
        let mut tracks = p.meta.tracks.clone();
        put(&mut tracks, synth.0, TrackSettings { root: Some(2), mode: Some("dorian".into()), ..TrackSettings::default() });
        put(&mut tracks, drums.0, TrackSettings { grid: Some("1/13".into()), swing: Some(0.5), ..TrackSettings::default() });
        p.set_tracks(tracks.clone());
        p.set_color(drums.0, Some("#7fe3ff".into()));
        // An old project in 3/4 (from before the metre control went away): it keeps its metre.
        studio.action("metre", |s, k| s.set_meter(k, 3, 4)).unwrap();
        p.save(&mut studio).unwrap();
        let (again, p2, note) = Projects::boot(Some(Store::new(root.clone())));
        assert!(note.is_none());
        assert_eq!((p2.meta.tracks.clone(), p2.grid().label()), (tracks, "1/7".to_string()));
        assert_eq!(p2.meta.colors.get(&drums.0.to_string()).map(String::as_str), Some("#7fe3ff"));
        assert_eq!(again.track_swing(drums), Some(0.5), "the drum track's own shuffle reaches the player");
        assert_eq!(again.meter(), (3, 4));
        let steps = p2.grid().steps_in(again.ticks_per_bar());
        assert_eq!(steps.at(7), 2880, "its grid divides its own bars");
        // A tangents file from before (no overrides, no colours) reads as none.
        let text = std::fs::read_to_string(root.join("projects").join(&p2.meta.id).join(crate::model::project::META_FILE)).unwrap();
        let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
        v.as_object_mut().unwrap().remove("tracks");
        v.as_object_mut().unwrap().remove("colors");
        let old: crate::model::project::ProjectFile = serde_json::from_value(v).unwrap();
        assert!(old.tracks.is_empty() && old.colors.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn new_projects_start_with_the_signature_red_and_older_ones_keep_their_violet() {
        use crate::model::project::{META_FILE, ProjectFile, VERSION};
        use crate::ui::{palette, theme};
        let (store, _dir) = temp_store();
        let root = store.root().to_path_buf();
        let (mut studio, mut p, _) = Projects::boot(Some(store));
        let first = studio.instruments()[0].track.0.to_string();
        assert_eq!(p.meta.version, VERSION);
        assert!(palette::same(theme::instrument(0), theme::SIGNATURE));
        assert!(palette::same(theme::instrument(0), palette::parse_hex("#B84E4D").unwrap()));
        p.save(&mut studio).unwrap();
        let (_, p2, _) = Projects::boot(Some(Store::new(root.clone())));
        assert!(!p2.meta.colors.contains_key(&first), "a new project opens again with the red: nothing pinned");
        // The same file as an older tangents wrote it: its first instrument keeps the violet.
        let path = root.join("projects").join(&p2.meta.id).join(META_FILE);
        let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        v["version"] = 2.into();
        std::fs::write(&path, v.to_string()).unwrap();
        let (_, p3, _) = Projects::boot(Some(Store::new(root.clone())));
        assert_eq!(p3.meta.colors.get(&first).map(String::as_str), Some(palette::hex(theme::OLD_FIRST).as_str()));
        assert_eq!(p3.meta.version, VERSION, "saved from now on as the new version, the violet with it");
        // An older project whose first instrument has a colour of its own keeps that one.
        let mut old = ProjectFile::new("x".into(), 0);
        old.version = 2;
        old.colors.insert("5".into(), "#7fe3ff".into());
        super::pin_old_default(&mut old, Some(soundcraft_engine::model::TrackId(5)));
        assert_eq!(old.colors.get("5").map(String::as_str), Some("#7fe3ff"));
        // And a current file is left alone.
        let mut new = ProjectFile::new("y".into(), 0);
        super::pin_old_default(&mut new, Some(soundcraft_engine::model::TrackId(5)));
        assert!(new.colors.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn without_a_store_nothing_is_written() {
        let (mut studio, mut p, _) = Projects::boot(None);
        studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
        assert!(!p.note(studio.engine.revision, Instant::now()));
        assert!(!p.autosave(&mut studio, Instant::now(), true).unwrap());
    }

    /// While playing, the timer beside the frames ticks only when no frame has for a while.
    #[test]
    fn the_backstop_does_not_tick_twice() {
        use crate::app::{Message, Tangents};
        let (studio, projects, _) = Projects::boot(None);
        let mut a = Tangents::with(studio, projects);
        let t0 = Instant::now();
        let _ = a.update(Message::Tick(t0));
        let _ = a.update(Message::Backstop(t0 + Duration::from_millis(2)));
        assert_eq!(a.last_tick, Some(t0), "a frame just ticked");
        let later = t0 + Duration::from_millis(500);
        let _ = a.update(Message::Backstop(later));
        assert_eq!(a.last_tick, Some(later), "no frames: the timer ticks");
    }

    /// The GameController switch is kept in the prefs and read back at the next start.
    #[test]
    fn the_game_controller_switch_is_kept() {
        use crate::app::controllers::ControlsMsg;
        use crate::app::{Message, Tangents};
        let (store, _dir) = temp_store();
        let (studio, projects, _) = Projects::boot(Some(store.clone()));
        let mut a = Tangents::with(studio, projects);
        assert!(a.ctl.controls.settings().apple_pads, "on by default");
        let _ = a.update(Message::Controls(ControlsMsg::ApplePads));
        assert!(!a.ctl.controls.settings().apple_pads);
        assert!(store.prefs().game_controller_off);
        assert!(!crate::app::controllers::CtlState::new(Some(&store.prefs())).controls.settings().apple_pads);
    }

    /// Autosave waits while a gesture goes on (any of them: the engine's open gesture says so),
    /// unless the change has waited very long.
    #[test]
    fn autosave_waits_for_a_gesture_to_end() {
        use crate::app::{Message, Tangents};
        let (store, _dir) = temp_store();
        let (studio, projects, _) = Projects::boot(Some(store.clone()));
        let mut a = Tangents::with(studio, projects);
        let _ = a.update(Message::Tick(Instant::now()));
        let id = a.projects.meta.id.clone();
        let key = a.studio.gesture("t");
        a.studio.set_bars(&key, 3).unwrap();
        let _ = a.update(Message::Tick(Instant::now()));
        assert!(a.gesture_in_progress());
        let _ = a.update(Message::Tick(Instant::now() + Duration::from_secs(5)));
        assert_ne!(store.read(&id).map(|m| m.bars).unwrap_or(0), 3, "not mid-gesture");
        let _ = a.update(Message::Tick(Instant::now() + Duration::from_secs(40)));
        assert_eq!(store.read(&id).unwrap().bars, 3, "a gesture held very long is saved through");
        a.studio.set_bars(&key, 4).unwrap();
        a.studio.end_gesture();
        assert!(!a.gesture_in_progress());
        let _ = a.update(Message::Tick(Instant::now() + Duration::from_secs(5)));
        assert_eq!(store.read(&id).unwrap().bars, 4, "saved once it ends");
    }

    /// The window locks the project it has open: a new project moves the lock, quitting lets go.
    #[test]
    fn the_app_locks_its_open_project_and_lets_go() {
        use crate::app::{Message, Tangents};
        let (store, _dir) = temp_store();
        let (studio, projects, _) = Projects::boot(Some(store.clone()));
        let mut a = Tangents::with(studio, projects);
        a.projects.save(&mut a.studio).unwrap();
        let first = store.dir(&a.projects.meta.id).join(crate::lock::LOCK_FILE);
        a.keep_lock();
        assert!(!first.exists(), "tests (and the command line) lock nothing");
        a.locking = true;
        a.keep_lock();
        assert!(first.exists(), "the open project is locked");
        let _ = a.update(Message::NewProject);
        let second = store.dir(&a.projects.meta.id).join(crate::lock::LOCK_FILE);
        assert!(!first.exists() && second.exists(), "the lock moves to the project opened");
        let _ = a.update(Message::CloseRequested);
        assert!(!second.exists(), "quitting lets it go");
        drop(a);
    }

    /// A project another tangents holds is not opened here; the one on the screen stays, and
    /// the user is told. Once the other lets go, it opens.
    #[test]
    fn a_project_another_tangents_holds_is_not_opened() {
        use crate::app::{Message, Tangents};
        let (store, _dir) = temp_store();
        let (studio, projects, _) = Projects::boot(Some(store.clone()));
        let mut a = Tangents::with(studio, projects);
        a.projects.save(&mut a.studio).unwrap();
        let first = a.projects.meta.id.clone();
        a.locking = true;
        let _ = a.update(Message::NewProject);
        let second = a.projects.meta.id.clone();
        assert_ne!(first, second);
        // Another tangents: a file of its own, open and locked, as the system sees one.
        let other = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(store.dir(&first).join(crate::lock::LOCK_FILE)).unwrap();
        other.try_lock().unwrap();
        a.status = None;
        let _ = a.update(Message::OpenProject(first.clone()));
        assert_eq!(a.projects.meta.id, second, "the project on the screen stays");
        assert!(a.status.as_ref().is_some_and(|(s, _)| s.contains("open in another tangents")), "{:?}", a.status);
        drop(other);
        let _ = a.update(Message::OpenProject(first.clone()));
        assert_eq!(a.projects.meta.id, first);
        a.locking = false;
        a.lock = None;
    }

    /// A last save that fails keeps the app open and says why; closing again quits anyway.
    #[test]
    fn a_failed_save_on_quit_is_shown_and_a_second_close_quits() {
        use crate::app::{Message, Tangents};
        let dir = crate::tempdir::TempDir::new("tangents-quit");
        // The projects folder cannot be made: a file is where it would be.
        let blocked = dir.join("blocked");
        std::fs::write(&blocked, b"").unwrap();
        let studio = crate::studio::Studio::new().unwrap();
        let rev = studio.engine.revision;
        let projects = Projects::new(Some(Store::new(blocked)), crate::model::project::ProjectFile::new("q".into(), 1), rev);
        let mut a = Tangents::with(studio, projects);
        let _ = a.update(Message::CloseRequested);
        assert!(a.status.as_ref().is_some_and(|s| s.0.starts_with("could not save") && s.0.contains("close again")), "{:?}", a.status);
        assert!(a.quit_anyway);
        let _ = a.update(Message::CloseRequested);
        assert!(a.quit_anyway, "the second close quits (the exit task is iced's)");
    }

    #[test]
    fn new_from_the_open_project_saves_it_copies_it_and_opens_the_copy() {
        use crate::app::{Message, Tangents};
        let (store, _dir) = temp_store();
        let (studio, projects, _) = Projects::boot(Some(store.clone()));
        let mut a = Tangents::with(studio, projects);
        a.name_text = "night drive".into();
        a.projects.rename("night drive");
        let key = a.studio.gesture("t");
        a.studio.set_bars(&key, 3).unwrap();
        a.studio.end_gesture();
        let src = a.projects.meta.id.clone();
        let _ = a.update(Message::CopyProject(src.clone()));
        assert!(a.projects.copying, "copying");
        assert_eq!(store.read(&src).unwrap().bars, 3, "the open project saved first: the copy is what is on the screen");
        // The worker's part, as the task does it.
        let new = crate::model::project::new_id();
        let parent_step = a.projects.history.as_ref().and_then(|h| h.read(|t| t.head().map(str::to_string)));
        assert!(parent_step.is_some());
        let made = store.new_version(&src, &new, "night drive v2").map(|m| m.id);
        let _ = a.update(Message::ProjectCopied(made));
        assert!(!a.projects.copying);
        assert_eq!(a.projects.meta.id, new, "the version opens");
        assert_eq!((a.projects.meta.name.as_str(), a.name_text.as_str()), ("night drive v2", "night drive v2"));
        // It remembers where it came from; its history starts at the state copied, and opening
        // it adds nothing (the state is that step's).
        let l = a.projects.meta.lineage.clone().expect("lineage");
        assert_eq!((l.parent.as_str(), l.parent_name.as_str(), l.family.as_str()), (src.as_str(), "night drive", src.as_str()));
        assert_eq!(l.parent_step, parent_step, "the parent's step then");
        let base = l.base.expect("the common ancestor");
        let h = a.projects.history.as_ref().unwrap();
        let first = h.read(|t| t.steps().next().cloned()).unwrap();
        assert_eq!((first.id.as_str(), first.label.as_str()), (base.step.as_str(), "version of night drive"));
        assert_eq!((first.session.as_str(), first.tangents.as_str()), (base.session.as_str(), base.tangents.as_str()));
        assert_eq!(h.read(|t| (t.len(), t.head().map(str::to_string))), (1, Some(base.step.clone())), "opened at that very state");
        assert!(store.read(&src).unwrap().lineage.is_none(), "the parent is not written to");
        assert_eq!(a.view.popup, Some(crate::state::Popup::Projects), "its name ready to type over");
        assert_eq!(a.studio.bars(), 3);
        assert!(!a.studio.engine.can_undo(), "no undo history");
        // Changing the copy leaves the source as it was.
        let key = a.studio.gesture("t");
        a.studio.set_bars(&key, 5).unwrap();
        a.studio.end_gesture();
        a.projects.save(&mut a.studio).unwrap();
        assert_eq!((store.read(&src).unwrap().bars, store.read(&new).unwrap().bars), (3, 5));
        // A failure says so and leaves the open project open.
        let _ = a.update(Message::ProjectCopied(Err("disk full".into())));
        assert_eq!(a.projects.meta.id, new);
        assert!(a.status.as_ref().is_some_and(|s| format!("{s:?}").contains("disk full")), "{:?}", a.status);
        let _ = std::fs::remove_dir_all(store.root());
    }
}
