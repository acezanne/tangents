//! The app's undo and redo over the editing history on disk (see `history`).
//!
//! The engine's own undo stacks stay the fast path: every step on them is also a step of the
//! history. After each update the stacks are compared with what was seen (each engine step has a
//! serial): a step new on the undo stack becomes a history step once its gesture has ended (its
//! state is the next entry's document, or the document now), a step that moved between the
//! stacks moves the history's current step. When the engine has nothing left to undo (older
//! steps, or a project just reopened), undo reads the step before from disk and makes it the
//! document as an undo would (`Engine::step_to`): the player plays on with it, plugin instances
//! that stay keep running, canvas shapes, grid, track settings and matrix come back with it
//! through its canvas mark. Redo past the engine's stack reads the next step the same way.
//!
//! Trimming ("trim history" in the projects popup) keeps the last days, the last steps or only
//! the project as it is; it is not undoable. Unused audio goes to the trash.

use super::Tangents;
use super::canvas::Snapshot;
use crate::history::{AudioKey, History, InUse, KEEPS, Keep, Survey};
use soundcraft_engine::model::Session;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

#[derive(Debug, Clone)]
pub enum HistoryMsg {
    /// Open or fold the trim choices (measuring what each frees).
    ToggleTrim,
    /// A trim choice pressed: the first press arms it, the second trims.
    Trim(usize),
}

/// What the app knows of the engine's stacks and the history's current step.
#[derive(Default)]
pub struct HistLink {
    /// Each engine step's history step (by serial).
    steps: HashMap<u64, String>,
    /// The step the bottom of the engine's undo stack leads from (the current one when it is empty).
    floor: Option<String>,
    /// The history's current step.
    pub(super) head: Option<String>,
    /// The stacks and whether a gesture was open, as last seen.
    seen: (Vec<u64>, Vec<u64>, bool),
    /// The audio of every source seen in this run, for steps read back from disk.
    audio: HashMap<AudioKey, Arc<soundcraft_engine::model::SourceAudio>>,
    pub trim_open: bool,
    pub survey: Option<Survey>,
    survey_rx: Option<Receiver<Result<Survey, String>>>,
    pub armed: Option<usize>,
    /// Put before every new step's label ("agent: " for the command line's steps).
    pub(super) prefix: String,
    /// The timeline, while open.
    pub rewind: Option<super::rewind::Rewind>,
    /// How long the last step read back from disk took to put in (ms).
    pub load_ms: f32,
}

impl HistLink {
    /// A survey or trim is under way.
    pub fn busy(&self) -> bool {
        self.survey_rx.is_some()
    }
}

/// A step's name from its engine entry: the tangents gesture that made it ("draw shape"), else
/// the engine's command ("add note").
fn label_of(e: &soundcraft_engine::StackEntry) -> String {
    let from_gesture =
        e.gesture.as_deref().and_then(|g| g.strip_prefix("tangents-")).and_then(|g| g.rsplit_once('-')).map(|(what, _)| what.replace('-', " "));
    from_gesture.unwrap_or_else(|| e.label.to_lowercase())
}

impl Tangents {
    /// Ties the open project's history to its engine: the opened state becomes (or is) its
    /// current step, and where the saved session found its audio is noted.
    pub(super) fn attach_history(&mut self) {
        // The timeline closes with the project it showed.
        if self.hist.rewind.is_some() {
            self.rewind_close();
        }
        self.hist = HistLink::default();
        let Some(h) = &self.projects.history else { return };
        // The engine's own steps so far are not in the history: it starts here.
        self.studio.engine.clear_undo();
        let session = self.studio.engine.session_arc();
        if let Some(store) = &self.projects.store {
            for (key, path) in crate::history::saved_audio(&store.session_path(&self.projects.meta.id)) {
                h.note_audio(key, &path);
            }
        }
        let head = h.opened(Arc::clone(&session), &self.projects.meta, self.studio.canvas_mark());
        let top = h.read(|t| t.steps().map(|s| s.mark).max().unwrap_or(0));
        self.canvas.reserve(top);
        self.keep_audio(&session);
        self.hist.floor = head.clone();
        self.hist.head = head;
        let (u, r) = self.studio.engine.stack_serials();
        self.hist.seen = (u, r, false);
    }

    /// Remembers the audio of `s`'s sources for the rest of the run.
    fn keep_audio(&mut self, s: &Session) {
        for src in &s.sources {
            if let Some(a) = s.pool.get(src.id) {
                self.hist.audio.entry(AudioKey::of(src)).or_insert_with(|| Arc::clone(a));
            }
        }
    }

    /// The tangents file as it was at `doc`: now's, with the shapes, grid, track settings and
    /// matrix of the snapshot under `doc`'s canvas mark.
    fn meta_at(&self, doc: &Session) -> crate::model::project::ProjectFile {
        let mut m = self.projects.meta.clone();
        if let Some(s) = self.canvas.snapshot(self.studio.canvas_mark_in(doc)) {
            m.shapes = s.shapes.clone();
            m.grid = s.grid.label();
            m.tracks = s.tracks.clone();
            m.matrix = s.matrix.clone();
            m.sections = s.sections.clone();
            m.scratchpad = s.scratchpad.clone();
            m.progressions = s.progressions.clone();
            m.structures = s.structures.clone();
            m.note_links = s.note_links.clone();
            m.chords.depth = s.depth;
            m.chords = s.chord_set.onto(&m.chords);
        }
        m
    }

    /// After every update: new engine steps become history steps, undo and redo move its
    /// current step.
    pub(super) fn history_sync(&mut self) {
        if self.projects.history.is_none() {
            return;
        }
        let (u, r) = self.studio.engine.stack_serials();
        let open = self.studio.engine.merge_key().is_some();
        if self.hist.seen.0 == u && self.hist.seen.1 == r && self.hist.seen.2 == open {
            return;
        }
        // The bottom of the undo stack: what its first step leads from.
        if let Some(first) = u.first().and_then(|s| self.hist.steps.get(s))
            && let Some(h) = &self.projects.history
        {
            let below = h.read(|t| t.step(first).and_then(|s| s.parent.clone()));
            if below.is_some() {
                self.hist.floor = below;
            }
        }
        let mut parent = self.hist.floor.clone();
        let mut made = false;
        for (i, s) in u.iter().enumerate() {
            if let Some(id) = self.hist.steps.get(s) {
                parent = Some(id.clone());
                continue;
            }
            let last = i + 1 == u.len();
            if last && open {
                // Its gesture goes on: written once it ends.
                break;
            }
            let Some(entry) = self.studio.engine.history_entry(*s) else { break };
            let (doc, meta) = if last {
                (self.studio.engine.session_arc(), self.projects.meta.clone())
            } else {
                let Some(next) = self.studio.engine.history_entry(u[i + 1]) else { break };
                let m = self.meta_at(&next.doc);
                (next.doc, m)
            };
            let label = format!("{}{}", self.hist.prefix, label_of(&entry));
            // On the undo stack an entry holds the document before its step.
            let row = self.drum_row_changed(&entry.doc, &doc);
            parent = Some(self.add_step(parent, (&label, row), doc, &meta, *s));
            made = true;
        }
        let head = match u.last() {
            Some(s) => self.hist.steps.get(s).cloned().or_else(|| self.hist.head.clone()),
            None => self.hist.floor.clone(),
        };
        // Steps undone before they were written (a gesture, then undo at once): their state is
        // on the redo stack.
        let mut after = head.clone();
        for s in r.iter().rev() {
            if let Some(id) = self.hist.steps.get(s) {
                after = Some(id.clone());
                continue;
            }
            let Some(entry) = self.studio.engine.history_entry(*s) else { break };
            let meta = self.meta_at(&entry.doc);
            let label = format!("{}{}", self.hist.prefix, label_of(&entry));
            after = Some(self.add_step(after, (&label, None), Arc::clone(&entry.doc), &meta, *s));
            made = true;
        }
        if let (Some(h), Some(id)) = (&self.projects.history, &head)
            && (made || self.hist.head.as_ref() != Some(id))
        {
            h.set_head(id);
        }
        self.hist.head = head;
        self.hist.seen = (u, r, open);
    }

    /// The engine's redo steps forgotten for good (a take thrown away, a gesture cancelled), in
    /// the history on disk as well: redo must not lead to them again, now or after the project
    /// is opened anew, when what they need (a take's files) is gone.
    pub(super) fn drop_redo(&mut self) {
        let (_, redo) = self.studio.engine.stack_serials();
        for serial in redo {
            if let Some(id) = self.hist.steps.remove(&serial)
                && let Some(h) = &self.projects.history
            {
                h.forget(&id);
            }
        }
        self.studio.engine.drop_redo();
    }

    /// A new history step: `what` is its label and the drum row it changed (if one alone).
    fn add_step(
        &mut self,
        parent: Option<String>,
        what: (&str, Option<String>),
        doc: Arc<Session>,
        meta: &crate::model::project::ProjectFile,
        serial: u64,
    ) -> String {
        self.keep_audio(&doc);
        let mark = self.studio.canvas_mark_in(&doc);
        let Some(h) = &self.projects.history else { return String::new() };
        let id = h.append_about(parent, what.0, what.1, doc, meta, mark);
        self.hist.steps.insert(serial, id.clone());
        id
    }

    /// The drum row a step from `before` to `after` changed, when it changed one row alone (of
    /// one drum track): its shorthand ("bd"). The timeline shows it beside the step.
    fn drum_row_changed(&self, before: &Session, after: &Session) -> Option<String> {
        use soundcraft_engine::model::ClipContent;
        let mut found: Option<&'static str> = None;
        for d in self.studio.drum_tracks() {
            let notes = |s: &Session| match s.find_clip(d.clip).map(|(_, c)| &c.content) {
                Some(ClipContent::Midi { sequence }) => sequence.notes.clone(),
                _ => Vec::new(),
            };
            let (a, b) = (notes(before), notes(after));
            if a == b {
                continue;
            }
            let mut pitches: Vec<u8> = a.iter().chain(b.iter()).map(|n| n.pitch).collect();
            pitches.sort_unstable();
            pitches.dedup();
            let map = self.studio.drum_map_of(d.track);
            for p in pitches {
                if a.iter().filter(|n| n.pitch == p).eq(b.iter().filter(|n| n.pitch == p)) {
                    continue;
                }
                let name = map.row_of(p).and_then(|r| crate::model::drums::ROWS.get(r).copied())?;
                if found.is_some_and(|f| f != name) {
                    return None;
                }
                found = Some(name);
            }
        }
        found.map(str::to_string)
    }

    /// Undo (`redo` false) or redo past what the engine holds: the step before (or after) the
    /// current one, read from disk. Nothing to go to is not an error.
    pub(super) fn history_jump(&mut self, redo: bool) -> Result<(), String> {
        self.history_sync();
        let Some(h) = &self.projects.history else { return Ok(()) };
        let Some(head) = self.hist.head.clone() else { return Ok(()) };
        let target = h.read(|t| if redo { t.redo_child(&head) } else { t.parent(&head) }.map(str::to_string));
        let Some(target) = target else { return Ok(()) };
        let state = h.load(&target).map_err(|e| format!("history damaged here: {e}"))?;
        let label = h.read(|t| t.step(if redo { &target } else { &head }).map(|s| s.label.clone()).unwrap_or_default());
        self.restore(&target, state, &label, redo)
    }

    /// Makes step `id`'s state the document, as an undo (or redo) of `label` would.
    fn restore(&mut self, id: &str, state: crate::history::State, label: &str, redo: bool) -> Result<(), String> {
        let old = self.hist.head.clone();
        let (serial, missing) = self.restore_state(state, label, redo);
        let named = if redo { Some(id.to_string()) } else { old };
        if let Some(n) = named {
            self.hist.steps.insert(serial, n);
        }
        if !redo {
            self.hist.floor = Some(id.to_string());
        }
        self.studio.after_history();
        self.history_sync();
        if let Some(h) = &self.projects.history {
            h.set_head(id);
        }
        self.hist.head = Some(id.to_string());
        match missing {
            Some(m) => Err(format!("missing media: {m}")),
            None => Ok(()),
        }
    }

    /// Puts a step's state in as the document (its audio found, its canvas snapshot kept under
    /// its mark): the engine step's serial, and the first source whose audio is missing.
    fn restore_state(&mut self, state: crate::history::State, label: &str, redo: bool) -> (u64, Option<String>) {
        let mut s = state.session;
        // The session's name is its file's, not part of a step.
        s.name.clone_from(&self.studio.engine.session().name);
        for src in &s.sources.clone() {
            if let Some(a) = self.hist.audio.get(&AudioKey::of(src)) {
                s.pool.insert(src.id, Arc::clone(a));
            }
        }
        let file = self.projects.store.as_ref().map(|st| st.session_path(&self.projects.meta.id)).unwrap_or_default();
        let mut missing = soundcraft_engine::io::decode_missing_sources(&mut s, &file);
        if !missing.is_empty()
            && let Some(h) = &self.projects.history
        {
            // Audio that has moved since (into the project, when it was saved).
            let mut moved = false;
            for src in &mut s.sources {
                if s.pool.get(src.id).is_none()
                    && let Some(p) = h.read(|t| t.alias(&AudioKey::of(src)).map(str::to_string))
                {
                    src.path = p;
                    moved = true;
                }
            }
            if moved {
                missing = soundcraft_engine::io::decode_missing_sources(&mut s, &file);
            }
        }
        // Audio read now is kept for the rest of the run (scrubbing back is then quick).
        self.keep_audio(&s);
        let mark = self.studio.canvas_mark_in(&s);
        let m = &state.meta;
        let serial = self.studio.engine.step_to(s, label, redo);
        let mut tracks = m.tracks.clone();
        // A step an older tangents wrote: its long parts' and loops' starts as on opening it.
        if m.version < crate::model::project::VERSION {
            super::parts::repair_long_starts(&self.studio, &mut tracks);
        }
        self.canvas.keep(mark, Snapshot { shapes: m.shapes.clone(), grid: m.grid(), tracks, chord_set: crate::model::chord_params::Set::of(&m.chords), matrix: m.matrix.clone(), sections: m.sections.clone(), scratchpad: m.scratchpad.clone(), progressions: m.progressions.clone(), structures: m.structures.clone(),
            note_links: m.note_links.clone(),
            group_muted: m.group_muted.clone(),
            group_soloed: m.group_soloed.clone(),
            depth: m.chords.depth,
        });
        (serial, missing.into_iter().next())
    }

    /// Makes step `id` (anywhere in the history, another line too) the document, as the
    /// timeline does: like undo or redo to it, the player playing on. The engine's own stacks
    /// start afresh there (undo and redo then read the steps around it from disk). `write`:
    /// the history records it as current now (else only once the handle stops, see
    /// `History::commit_head`). Adds no step.
    pub(super) fn history_goto(&mut self, id: &str, write: bool) -> Result<(), String> {
        self.finish_typing();
        self.history_sync();
        let Some(h) = &self.projects.history else { return Ok(()) };
        if self.hist.head.as_deref() == Some(id) {
            if write {
                h.commit_head(id);
            }
            return Ok(());
        }
        let started = std::time::Instant::now();
        let state = h.load(id).map_err(|e| format!("history damaged here: {e}"))?;
        let label = h.read(|t| t.step(id).map(|s| s.label.clone()).unwrap_or_default());
        let (_, missing) = self.restore_state(state, &label, true);
        self.studio.engine.clear_undo();
        self.hist.steps.clear();
        self.hist.floor = Some(id.to_string());
        self.hist.head = Some(id.to_string());
        let (u, r) = self.studio.engine.stack_serials();
        self.hist.seen = (u, r, false);
        self.studio.after_history();
        if let Some(h) = &self.projects.history {
            if write {
                h.commit_head(id);
            } else {
                h.preview_head(id);
            }
        }
        self.hist.load_ms = started.elapsed().as_secs_f32() * 1000.0;
        match missing {
            Some(m) => Err(format!("missing media: {m}")),
            None => Ok(()),
        }
    }

    /// Whether undo (`redo` false) or redo has a step to go to, in memory or on disk.
    pub(super) fn can_step(&self, redo: bool) -> bool {
        let held = if redo { self.studio.engine.can_redo() } else { self.studio.engine.can_undo() };
        held || self.hist.head.as_deref().is_some_and(|head| {
            self.projects.history.as_ref().is_some_and(|h| h.read(|t| if redo { t.redo_child(head).is_some() } else { t.parent(head).is_some() }))
        })
    }

    /// Problems writing the history, for the status line.
    pub(super) fn history_tick(&mut self) {
        if let Some(t) = self.projects.history.as_ref().and_then(History::take_trouble) {
            self.status = Some((t, std::time::Instant::now()));
        }
        if let Some(rx) = &self.hist.survey_rx
            && let Ok(r) = rx.try_recv()
        {
            self.hist.survey_rx = None;
            match r {
                Ok(s) => self.hist.survey = Some(s),
                Err(e) => self.report(Err(e)),
            }
        }
    }

    /// The audio the project uses as it is (its sources' files, and the saved session's).
    fn in_use(&self) -> InUse {
        let Some(store) = &self.projects.store else { return InUse::default() };
        let dir = store.dir(&self.projects.meta.id);
        let mut files: Vec<_> = self.studio.engine.session().sources.iter().map(|s| dir.join(&s.path)).collect();
        files.extend(saved_sources(&store.session_path(&self.projects.meta.id)).into_iter().map(|p| dir.join(p)));
        InUse { files }
    }

    pub(super) fn history_msg(&mut self, m: HistoryMsg) {
        match m {
            HistoryMsg::ToggleTrim => {
                self.hist.trim_open = !self.hist.trim_open;
                self.hist.armed = None;
                if self.hist.trim_open {
                    self.measure_history();
                }
            }
            HistoryMsg::Trim(i) => {
                if self.hist.armed != Some(i) {
                    self.hist.armed = Some(i);
                    return;
                }
                self.hist.armed = None;
                if let Some(k) = KEEPS.get(i).copied() {
                    let r = self.trim_history(k, crate::history::system_trash());
                    self.report(r);
                }
            }
        }
    }

    /// Asks the worker what the history holds and what each trim frees.
    fn measure_history(&mut self) {
        if self.projects.history.is_none() {
            return;
        }
        // The saved session is what is measured against: save now.
        let r = self.projects.save(&mut self.studio);
        self.report(r);
        let in_use = self.in_use();
        let Some(h) = &self.projects.history else { return };
        self.hist.survey = None;
        self.hist.survey_rx = Some(h.survey_later(in_use));
    }

    /// Trims the history to `keep` (see `History::trim`); the engine's own stacks start afresh,
    /// the history's current step stays.
    pub(super) fn trim_history(&mut self, keep: Keep, trash: Option<std::path::PathBuf>) -> Result<(), String> {
        if self.rec.take.is_some() {
            return Err("not while recording".into());
        }
        self.finish_typing();
        self.history_sync();
        let r = self.projects.save(&mut self.studio);
        self.report(r);
        let in_use = self.in_use();
        let Some(h) = &self.projects.history else { return Ok(()) };
        let aside = trash.is_none();
        let freed = h.trim(keep, in_use, trash)?;
        self.studio.engine.clear_undo();
        let head = h.read(|t| t.head().map(str::to_string));
        self.hist.steps.clear();
        self.hist.floor = head.clone();
        self.hist.head = head;
        let (u, r) = self.studio.engine.stack_serials();
        self.hist.seen = (u, r, false);
        self.hist.trim_open = false;
        self.hist.survey = None;
        let r = self.projects.save(&mut self.studio);
        self.report(r);
        // Audio that could not go to the system's trash is still on the disk, and said so.
        let text = if aside && freed.audio_files > 0 {
            format!(
                "history trimmed: {} freed, {} of audio set aside in {}/{}",
                crate::history::size_text(freed.objects),
                crate::history::size_text(freed.audio),
                crate::history::DIR,
                crate::history::TRIMMED
            )
        } else {
            format!("history trimmed: {} freed", crate::history::size_text(freed.total()))
        };
        self.status = Some((text, std::time::Instant::now()));
        Ok(())
    }
}

/// The paths the sources of the saved session file at `path` name.
fn saved_sources(path: &std::path::Path) -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct Src {
        path: String,
    }
    #[derive(serde::Deserialize)]
    struct Sources {
        #[serde(default)]
        sources: Vec<Src>,
    }
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    serde_json::from_str::<Sources>(&text).map(|s| s.sources.into_iter().map(|x| x.path).collect()).unwrap_or_default()
}

pub mod timeline;

#[cfg(test)]
mod tests;
