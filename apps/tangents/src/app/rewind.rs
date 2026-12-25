//! The history timeline (drawn by `ui::rewind`): the toolbar's clock opens it; the clock becomes
//! the handle of a slider running down from it, the tool rail gives way to it and the editors
//! are narrowed and re-fitted beside it (the synth pane folds too when the window is too narrow
//! for both); escape or the clock closes it and gives everything back as it was.
//!
//! Moving the handle (a drag, a press on a step, the up and down keys) makes the project that
//! step at once, the whole window following, as undo and redo do (`Tangents::history_goto`): the
//! player plays on with it. A drag loads at most one step a frame, the latest under the pointer;
//! the history records where the handle stops. Nothing is lost by going back: editing there
//! starts a fork, and the later steps stay as the other line (a "shadow version"), shown offset
//! beside the step it left from. A press on a fork switches to that line. Any row's version
//! button makes a new version of the project from that step, the project staying where it is.
//!
//! A mixdown made from the project is a marker among the steps (see `timeline`): a press on it
//! shows its file in the system's file browser (`reveal`); one whose file is gone is dimmed,
//! says so, and does nothing.
//!
//! A drag held near the top or bottom edge scrolls the timeline (at every frame, faster nearer
//! the edge), the handle following the row under the still pointer; the up and down keys keep
//! the current row in view.

use super::history::timeline::{self, Row};
use super::{Message, Tangents};
use crate::model::viewport::Viewport;
use crate::ui::rewind::{ROW_H, RewindInput};
use crate::ui::theme;
use iced::Task;

/// The least room the editors keep beside the open timeline before the synth pane folds.
const MIN_EDITORS_W: f32 = 420.0;

#[derive(Debug, Clone)]
pub enum RewindMsg {
    /// The clock: open or close.
    Toggle,
    Input(RewindInput),
    /// A version from a step was made (its name), or not.
    Made(Result<String, String>),
}

/// The open timeline.
#[derive(Debug, Clone)]
pub struct Rewind {
    /// Points scrolled off the top, and the timeline's height.
    pub scroll: f32,
    pub height: f32,
    /// A press on the line is being dragged.
    pub dragging: bool,
    /// The step a drag has the handle on, not loaded yet (at the next frame).
    pub pending: Option<String>,
    /// The row the handle is drawn on while dragging (ahead of the loads).
    pub handle: Option<usize>,
    /// Where a drag's pointer is (its height in the timeline), and when the last frame was.
    pub pointer: Option<f32>,
    last_frame: Option<std::time::Instant>,
    /// The editors' zoom before it opened, and whether it folded the synth pane.
    vp: Viewport,
    folded_pane: bool,
    /// Steps loaded while open, and their time in all (ms).
    pub loads: (u32, f32),
}

impl Tangents {
    /// The timeline's rows (newest first), the mixdowns' markers among them.
    pub(super) fn rewind_rows(&self) -> Vec<Row> {
        let Some(h) = self.projects.history.as_ref() else { return Vec::new() };
        let rows = h.read(timeline::rows);
        let arts = self
            .projects
            .meta
            .artifacts
            .iter()
            .map(|a| {
                let present = a.present();
                let time = chrono::DateTime::from_timestamp(a.created, 0).map(|d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string()).unwrap_or_default();
                (Row::artifact(&a.id, &a.file_name(), time, a.detail(present), !present), a.step.clone())
            })
            .collect();
        timeline::with_artifacts(rows, arts)
    }

    /// A mixdown's marker pressed: its file shown, if it is still there.
    pub(super) fn rewind_reveal(&mut self, id: &str) {
        let Some(a) = self.projects.meta.artifacts.iter().find(|a| a.id == id) else { return };
        if !a.present() {
            return;
        }
        let path = std::path::PathBuf::from(&a.path);
        let r = self.export.opener.reveal(&path);
        self.report(r);
    }

    /// The main window's width (as told, else from the layout).
    pub(super) fn window_width(&self) -> f32 {
        if self.view.window_w > 0.0 {
            return self.view.window_w;
        }
        let side = if self.hist.rewind.is_some() { self.rewind_width_at(1440.0) } else { theme::RAIL_W };
        self.view.room + side + 2.0 * theme::GAP + 2.0 * theme::OUTER
    }

    /// The timeline's track, from its left edge: under the toolbar's clock.
    pub(super) fn rewind_track_x(&self) -> f32 {
        self.rewind_track_at(self.window_width())
    }

    fn rewind_track_at(&self, window_w: f32) -> f32 {
        let (root, mode) = self.studio.key();
        let mode: &str = crate::model::scales::mode_names().into_iter().find(|m| *m == mode).unwrap_or("minor");
        let key = crate::model::scales::NOTE_NAMES[usize::from(root % 12)].to_lowercase();
        let x = crate::ui::toolbar::clock_x(
            window_w,
            &self.projects.meta.name,
            &key,
            mode,
            &self.view.grid.label(),
            self.session_readout().is_some(),
            !self.sess.listed.is_empty(),
        );
        x - theme::OUTER
    }

    fn rewind_width_at(&self, window_w: f32) -> f32 {
        self.rewind_track_at(window_w) + crate::ui::rewind::RIGHT_W
    }

    /// The timeline's width.
    pub(super) fn rewind_width(&self) -> f32 {
        self.rewind_width_at(self.window_width())
    }

    pub(super) fn rewind_msg(&mut self, m: RewindMsg) -> Task<Message> {
        match m {
            RewindMsg::Toggle => {
                if self.hist.rewind.is_some() {
                    self.rewind_close();
                } else {
                    self.rewind_open();
                }
            }
            RewindMsg::Input(i) => return self.rewind_input(i),
            RewindMsg::Made(r) => {
                self.projects.copying = false;
                match r {
                    Ok(name) => {
                        self.status = Some((
                            format!("made the version “{name}” (in the projects list); this project stays as it is"),
                            std::time::Instant::now(),
                        ));
                        self.gallery_refresh();
                    }
                    Err(e) => self.report(Err(format!("could not make the version: {e}"))),
                }
            }
        }
        Task::none()
    }

    /// Opens the timeline (not on a session's page, nor without a history).
    pub(super) fn rewind_open(&mut self) {
        if self.projects.history.is_none() || self.sess.arr.is_some() || self.sess.page.is_some() || self.session_readout().is_some() {
            return;
        }
        self.finish_typing();
        self.history_sync();
        self.view.popup = None;
        let extra = self.rewind_width() - theme::RAIL_W;
        let folded_pane = self.view.synth_open && self.view.avail_w > 0.0 && self.view.avail_w - extra < MIN_EDITORS_W;
        if folded_pane {
            self.view.synth_open = false;
        }
        self.hist.rewind = Some(Rewind {
            scroll: 0.0,
            height: 0.0,
            dragging: false,
            pending: None,
            handle: None,
            pointer: None,
            last_frame: None,
            vp: self.view.vp,
            folded_pane,
            loads: (0, 0.0),
        });
        // The editors are re-fitted to the room left once laid out (see `fit_if_needed`).
        self.view.needs_fit = true;
        self.rewind_follow();
    }

    /// Closes the timeline: where the handle is stays (written), the rail, the pane and the
    /// editors' zoom come back.
    pub(super) fn rewind_close(&mut self) {
        self.rewind_settle();
        let Some(r) = self.hist.rewind.take() else { return };
        if r.folded_pane {
            self.view.synth_open = true;
        }
        self.view.needs_fit = false;
        self.view.glide = None;
        self.view.vp = r.vp;
    }

    /// Loads where a drag left the handle (if not yet) and writes it as the current step.
    fn rewind_settle(&mut self) {
        let pending = self.hist.rewind.as_mut().and_then(|r| {
            r.dragging = false;
            r.handle = None;
            r.pointer = None;
            r.pending.take()
        });
        if let Some(id) = pending {
            let r = self.history_goto(&id, true);
            self.report(r);
        } else if let (Some(h), Some(id)) = (&self.projects.history, &self.hist.head) {
            h.commit_head(id);
        }
    }

    /// At every frame while open: a drag held near an edge scrolls, and the step a drag left the
    /// handle on is loaded.
    pub(super) fn rewind_tick(&mut self) {
        let now = std::time::Instant::now();
        let dt = self.hist.rewind.as_mut().map_or(0.0, |r| r.last_frame.replace(now).map_or(0.0, |t| (now - t).as_secs_f32()));
        // A stall (or the first frame) is not a long scroll.
        self.rewind_edge_scroll(dt.min(0.1));
        let Some(id) = self.hist.rewind.as_mut().and_then(|r| r.pending.take()) else { return };
        self.rewind_load(&id, false);
    }

    /// `dt` seconds of a drag held near an edge: scrolled that way, the handle on the line row
    /// now under the pointer.
    pub(super) fn rewind_edge_scroll(&mut self, dt: f32) {
        let Some(rw) = self.hist.rewind.as_ref() else { return };
        let Some(y) = rw.pointer.filter(|_| rw.dragging) else { return };
        let v = crate::ui::rewind::edge_speed(y, rw.height);
        if v == 0.0 || dt <= 0.0 {
            return;
        }
        let rows = self.rewind_rows();
        let Some(rw) = self.hist.rewind.as_mut() else { return };
        rw.scroll = (rw.scroll + v * dt).clamp(0.0, crate::ui::rewind::max_scroll(rows.len(), rw.height));
        Self::rewind_aim(rw, &rows, y);
    }

    /// The handle onto the line row under a drag at `y` (loaded at the next frame).
    fn rewind_aim(rw: &mut Rewind, rows: &[Row], y: f32) {
        if let Some(i) = crate::ui::rewind::line_row(rows, y, rw.scroll)
            && rw.handle != Some(i)
        {
            rw.handle = Some(i);
            rw.pending = Some(rows[i].id.clone());
        }
    }

    /// Each row's tracks' colours as drawn, for the tracks still in the project.
    pub(super) fn rewind_inks(&self, rows: &[Row]) -> Vec<Vec<iced::Color>> {
        let session = self.studio.engine.session();
        rows.iter()
            .map(|r| {
                r.tracks
                    .iter()
                    .map(|t| soundcraft_engine::model::TrackId(*t))
                    .filter(|t| session.track(*t).is_some())
                    .map(|t| theme::track_ink(self.track_color(t)))
                    .collect()
            })
            .collect()
    }

    fn rewind_load(&mut self, id: &str, write: bool) {
        let r = self.history_goto(id, write);
        let ms = self.hist.load_ms;
        if let Some(rw) = self.hist.rewind.as_mut() {
            rw.loads = (rw.loads.0 + 1, rw.loads.1 + ms);
        }
        self.report(r);
    }

    fn rewind_input(&mut self, i: RewindInput) -> Task<Message> {
        let Some(rw) = self.hist.rewind.as_ref() else { return Task::none() };
        let dragging = rw.dragging;
        match i {
            RewindInput::Resized(s) => {
                if let Some(rw) = self.hist.rewind.as_mut() {
                    rw.height = s.height;
                }
                self.rewind_follow();
            }
            RewindInput::Wheel(dy) => {
                let n = self.rewind_rows().len();
                if let Some(rw) = self.hist.rewind.as_mut() {
                    rw.scroll = (rw.scroll + dy).clamp(0.0, crate::ui::rewind::max_scroll(n, rw.height));
                }
            }
            RewindInput::Press(row) => {
                let rows = self.rewind_rows();
                let Some(r) = rows.get(row) else { return Task::none() };
                if r.is_artifact() {
                    let id = r.id.clone();
                    self.rewind_reveal(&id);
                } else if r.is_fork() {
                    // Another line: it becomes the current one.
                    let id = r.id.clone();
                    self.rewind_load(&id, true);
                    self.rewind_follow();
                } else {
                    let id = r.id.clone();
                    if let Some(rw) = self.hist.rewind.as_mut() {
                        rw.dragging = true;
                        rw.handle = Some(row);
                    }
                    // A press alone jumps there at once.
                    self.rewind_load(&id, false);
                }
            }
            RewindInput::Drag(y) if dragging => {
                let rows = self.rewind_rows();
                if let Some(rw) = self.hist.rewind.as_mut() {
                    rw.pointer = Some(y);
                    Self::rewind_aim(rw, &rows, y);
                }
            }
            RewindInput::Drag(_) => {}
            RewindInput::Release => self.rewind_settle(),
            RewindInput::Version(row) => {
                let rows = self.rewind_rows();
                if let Some(r) = rows.get(row).filter(|r| !r.is_artifact()) {
                    let id = r.id.clone();
                    return self.version_from_step(&id);
                }
            }
        }
        Task::none()
    }

    /// Up (newer) or down (older) a step of the current line.
    fn rewind_step(&mut self, up: bool) {
        let rows = self.rewind_rows();
        let Some(at) = rows.iter().position(|r| r.here) else { return };
        let next = if up { (0..at).rev().find(|i| rows[*i].is_line()) } else { (at + 1..rows.len()).find(|i| rows[*i].is_line()) };
        if let Some(i) = next {
            let id = rows[i].id.clone();
            self.rewind_load(&id, true);
            self.rewind_follow();
        }
    }

    /// Scrolls so the current step shows.
    fn rewind_follow(&mut self) {
        let rows = self.rewind_rows();
        let Some(at) = rows.iter().position(|r| r.here) else { return };
        let Some(rw) = self.hist.rewind.as_mut() else { return };
        if rw.height <= 0.0 {
            return;
        }
        let y = crate::ui::rewind::row_y(at, rw.scroll);
        if y < ROW_H {
            rw.scroll -= ROW_H - y;
        } else if y > rw.height - ROW_H {
            rw.scroll += y - (rw.height - ROW_H);
        }
        rw.scroll = rw.scroll.clamp(0.0, crate::ui::rewind::max_scroll(rows.len(), rw.height));
    }

    /// While the timeline is open it takes escape (with nothing else open) and the up and down
    /// keys.
    pub(super) fn rewind_takes(&mut self, m: &Message) -> bool {
        if self.hist.rewind.is_none() {
            return false;
        }
        match m {
            Message::Escape if self.view.popup.is_none() && self.ctx.menu.is_none() => {
                self.rewind_close();
                true
            }
            Message::Nudge(n) if n.steps == 0 && n.beats == 0 && n.semitones != 0 => {
                self.rewind_step(n.semitones > 0);
                true
            }
            _ => false,
        }
    }

    /// A new version of the project from step `id` (any line), made in the background: named as
    /// "new version" names, the project staying where it is.
    pub(super) fn version_from_step(&mut self, id: &str) -> Task<Message> {
        match self.version_job(id) {
            Ok(job) => Task::perform(async move { job() }, |r| Message::Rewind(RewindMsg::Made(r))),
            Err(e) => {
                self.report(Err(e));
                Task::none()
            }
        }
    }

    /// What [`Tangents::version_from_step`] runs: everything read now, the copy left to do.
    pub(super) fn version_job(&mut self, id: &str) -> Result<impl FnOnce() -> Result<String, String> + Send + 'static, String> {
        if self.projects.copying {
            return Err("a version is being made".into());
        }
        let store = self.projects.store.clone().ok_or("this project is not kept")?;
        self.history_sync();
        // The copy takes the project's audio as saved.
        let r = self.projects.save(&mut self.studio);
        self.report(r);
        let h = self.projects.history.as_ref().ok_or("this project has no history")?;
        h.flush();
        let state = h.load(id).map_err(|e| format!("history damaged here: {e}"))?;
        let (label, mark) = h.read(|t| t.step(id).map(|s| (s.label.clone(), s.mark))).unwrap_or_default();
        let aliases: Vec<(u64, String)> = state
            .session
            .sources
            .iter()
            .filter_map(|s| h.read(|t| t.alias(&crate::history::AudioKey::of(s)).map(|p| (s.id.0, p.to_string()))))
            .collect();
        let all = store.list();
        let names: Vec<String> = all.iter().map(|p| p.name.clone()).collect();
        let family: Vec<String> = all.iter().filter(|p| p.family() == self.projects.meta.family()).map(|p| p.name.clone()).collect();
        let name = crate::model::project::Store::version_name(&self.projects.meta.name, &family, &names);
        let from = self.projects.meta.id.clone();
        let new = crate::model::project::new_id();
        let step = id.to_string();
        self.projects.copying = true;
        Ok(move || store.version_at(&from, &new, &name, (&step, &label, mark), state, &aliases).map(|_| name))
    }
}

/// For pictures (`--screenshot`'s `msg=history-fork`): a few edits, three of them undone, then
/// two others from there (a fork), and the project back where it was.
/// [`made_up_history`] with two mixdowns on it: one of part a at the current step (its file in
/// the data folder), and one older whose file is gone, made at the second step.
pub(crate) fn made_up_mixdowns(a: &mut Tangents) -> bool {
    made_up_history(a);
    let Some(store) = a.projects.store.clone() else { return false };
    let dir = store.data().join("mixdowns");
    let file = dir.join("night drive.wav");
    if std::fs::create_dir_all(&dir).is_err() || crate::audio_tracks::fixtures::write_wav(&file, &vec![0.0; 48_000 * 32], 48_000).is_err() {
        return false;
    }
    a.record_mixdown(&file, Some("A".into()), None);
    let rows = a.rewind_rows();
    let early = rows.iter().rev().filter(|r| r.is_line()).nth(2).map(|r| r.id.clone());
    let mut gone = a.projects.meta.artifacts[0].clone();
    gone.id = crate::history::new_step_id();
    gone.path = dir.join("first idea.wav").to_string_lossy().into_owned();
    gone.part = None;
    gone.seconds = 16.0;
    gone.created -= 3600;
    gone.step = early;
    a.projects.add_artifact(gone);
    true
}

pub(crate) fn made_up_history(a: &mut Tangents) {
    use crate::model::shapes::{Anchor, Pt, Shape};
    let settle = |a: &mut Tangents| {
        a.sync();
        a.history_sync();
    };
    let line = |at: f64, pitch: f64| Shape::new(0, vec![Anchor::corner(Pt::new(at, pitch)), Anchor::corner(Pt::new(at + 2.0, pitch + 3.0))]);
    let mut shapes = a.canvas.shapes.clone();
    for (i, bpm) in [118.0, 122.0, 124.0].into_iter().enumerate() {
        let _ = a.studio.action("tempo", |s, k| s.set_tempo(k, bpm));
        settle(a);
        shapes.push(line(i as f64 * 4.0, 3.0 + i as f64));
        a.edit_shapes("draw-shape", shapes.clone());
        settle(a);
    }
    let _ = a.studio.action("key", |s, k| s.set_key(k, 2, "dorian"));
    settle(a);
    let _ = a.studio.action("bars", |s, k| s.set_bars(k, 8));
    settle(a);
    for _ in 0..3 {
        let _ = a.update(Message::Undo);
    }
    let _ = a.studio.action("key", |s, k| s.set_key(k, 9, "minor"));
    settle(a);
    let _ = a.studio.action("bars", |s, k| s.set_bars(k, 6));
    settle(a);
    if let Some(h) = &a.projects.history {
        h.flush();
    }
}
