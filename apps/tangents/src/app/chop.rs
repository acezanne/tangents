//! tg-chop in the app: its samples (the bundled two, a user's file chosen or dropped on a slot,
//! copied into the project), the slots' buttons held to audition, and loading the samples off
//! the interface's thread (see `crate::chop_samples`). The panel is drawn in `panel`.

use super::{Message, Tangents};
use crate::chop_samples::{self, ChopRef};
use crate::model::matrix::{Slot, Target, What};
use crate::model::mix::Channel;
use iced::Task;
use soundcraft_dsp::plugins::chop::CHOP_INFO;
use std::path::PathBuf;
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex, PoisonError};

/// A slot's parameters: its gate, trim and sample number.
pub const SLOT_IDS: [[&str; 3]; 2] = [["left", "left_trim", "left_sample"], ["right", "right_trim", "right_sample"]];
/// The slots' buttons, as the gamepad's bumpers name them.
pub const SLOT_KEYS: [&str; 2] = ["l1", "r1"];

#[derive(Default)]
pub struct ChopState {
    /// The rate the bundled samples were published at (none: not yet).
    published: Option<u32>,
    /// Loads finished on their threads (what could not be read), for the next tick.
    done: Arc<Mutex<Vec<String>>>,
    /// The slot last pointed at (a dropped file goes to it).
    pub pointed: Option<(Channel, usize, usize)>,
    /// Loads on the calling thread (tests).
    pub sync: bool,
}

#[derive(Clone, Debug)]
pub enum ChopMsg {
    /// A slot's button pressed or let go (held: the sample plays).
    Hold(Channel, usize, usize, bool),
    /// The slot pointed at (or none).
    Point(Option<(Channel, usize, usize)>),
    /// A slot's file button: the dialog; its answer; a file copied in (its file name) or not.
    File(Channel, usize, usize),
    Picked(Channel, usize, usize, Option<PathBuf>),
    Imported(Channel, usize, usize, Result<String, String>),
    /// A slot back to its bundled sample.
    Default(Channel, usize, usize),
}

impl Tangents {
    pub(super) fn chop_msg(&mut self, m: ChopMsg) -> Task<Message> {
        match m {
            ChopMsg::Hold(ch, slot, side, on) => self.chop_hold(ch, slot, side, on),
            ChopMsg::Point(p) => self.chop.pointed = p,
            ChopMsg::File(ch, slot, side) => {
                if !self.dialogs {
                    return Task::none();
                }
                let dialog = rfd::AsyncFileDialog::new().set_title("choose a sample for tg-chop").add_filter("audio", &chop_samples::EXTENSIONS);
                return Task::perform(async move { dialog.pick_file().await.map(|h| h.path().to_path_buf()) }, move |p| {
                    Message::Chop(ChopMsg::Picked(ch, slot, side, p))
                });
            }
            ChopMsg::Picked(ch, slot, side, Some(path)) => return self.import_chop(ch, slot, side, path),
            ChopMsg::Picked(..) => {}
            ChopMsg::Imported(ch, slot, side, r) => match r {
                Ok(file) => self.use_chop_file(ch, slot, side, &file),
                Err(e) => self.report(Err(e)),
            },
            ChopMsg::Default(ch, slot, side) => {
                let n = chop_samples::BUNDLED[side].number;
                let r = self.studio.action("tg-chop sample", |s, k| s.set_fx_param(k, ch, slot, SLOT_IDS[side][2], n as f32));
                self.report(r);
            }
        }
        Task::none()
    }

    /// The sample number a slot plays.
    pub(super) fn chop_number(&self, ch: Channel, slot: usize, side: usize) -> u32 {
        self.studio.fx_param(ch, slot, SLOT_IDS[side][2]).map_or(chop_samples::BUNDLED[side].number, |v| v.round().max(0.0) as u32)
    }

    /// What a slot's sample is called.
    pub(super) fn chop_name(&self, ch: Channel, slot: usize, side: usize) -> String {
        chop_samples::name_of(self.chop_number(ch, slot, side), &self.projects.meta.chop).unwrap_or_else(|| "missing".into())
    }

    /// The target a slot's gate is (for holding it).
    fn chop_gate(&self, ch: Channel, slot: usize, side: usize) -> Option<Target> {
        let track = self.studio.channel_track(ch)?.0;
        let plugin = self.studio.insert(ch, slot)?.plugin;
        let slot = Slot::Insert { slot: u8::try_from(slot).ok()?, plugin };
        Some(Target { track, what: What::Param { slot, param: SLOT_IDS[side][0].to_string() } })
    }

    /// Whether a slot's button is held.
    pub(super) fn chop_held(&self, ch: Channel, slot: usize, side: usize) -> bool {
        self.chop_gate(ch, slot, side).is_some_and(|t| self.matrix.held.iter().any(|(h, _)| *h == t))
    }

    /// A slot's button pressed or let go: held, its gate is on, live (no undo step).
    fn chop_hold(&mut self, ch: Channel, slot: usize, side: usize, on: bool) {
        let Some(t) = self.chop_gate(ch, slot, side) else { return };
        let had = self.matrix.held.iter().any(|(h, _)| *h == t);
        if on && !had {
            self.matrix.held.push((t, Arc::new(AtomicU32::new(1.0f32.to_bits()))));
        } else if !on && had {
            self.matrix.held.retain(|(h, _)| *h != t);
        } else {
            return;
        }
        self.apply_matrix();
    }

    /// Copies `path` into the project's chop folder (checking it loads, off this thread), then
    /// the slot plays it.
    fn import_chop(&mut self, ch: Channel, slot: usize, side: usize, path: PathBuf) -> Task<Message> {
        let Some(store) = &self.projects.store else {
            self.report(Err("tg-chop keeps its samples with the project: no project folder here".into()));
            return Task::none();
        };
        let dir = store.dir(&self.projects.meta.id);
        if self.chop.sync {
            let r = chop_samples::import(&dir, &path);
            return self.chop_msg(ChopMsg::Imported(ch, slot, side, r));
        }
        Task::perform(async move { chop_samples::import(&dir, &path) }, move |r| Message::Chop(ChopMsg::Imported(ch, slot, side, r)))
    }

    /// The slot plays `file` (in the project's chop folder): numbered, named by the project,
    /// loaded; one undo step for the slot's number.
    fn use_chop_file(&mut self, ch: Channel, slot: usize, side: usize, file: &str) {
        let mut refs = self.projects.meta.chop.clone();
        let n =
            refs.iter().find(|(_, r)| r.file == file).and_then(|(k, _)| k.parse::<u32>().ok()).unwrap_or_else(|| chop_samples::next_number(&refs));
        let name = std::path::Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or(file).to_lowercase();
        refs.insert(n.to_string(), ChopRef { file: file.to_string(), name });
        self.projects.set_chop(refs);
        let r = self.studio.action("tg-chop sample", |s, k| s.set_fx_param(k, ch, slot, SLOT_IDS[side][2], n as f32));
        self.report(r);
        self.load_chop(true);
    }

    /// Publishes the bundled samples (once, at the engine's rate) and the project's own (`all`:
    /// again), off this thread unless `sync`.
    pub(super) fn load_chop(&mut self, all: bool) {
        let rate = self.studio.engine.session().sample_rate.as_f64().round() as u32;
        let bundled = self.chop.published != Some(rate);
        let project = self.projects.store.as_ref().map(|s| s.dir(&self.projects.meta.id));
        let refs = self.projects.meta.chop.clone();
        if !bundled && (!all || refs.is_empty()) {
            return;
        }
        self.chop.published = Some(rate);
        let work = move || {
            let mut bad = if bundled { chop_samples::publish_bundled(rate) } else { Vec::new() };
            if let Some(p) = project {
                bad.extend(chop_samples::publish_project(&p, &refs, rate));
            }
            bad
        };
        if self.chop.sync {
            let bad = work();
            self.chop_report(bad);
            return;
        }
        let done = Arc::clone(&self.chop.done);
        std::thread::spawn(move || {
            let bad = work();
            done.lock().unwrap_or_else(PoisonError::into_inner).extend(bad);
        });
    }

    fn chop_report(&mut self, bad: Vec<String>) {
        if let Some(e) = bad.first() {
            let more = if bad.len() > 1 { format!(" (and {} more)", bad.len() - 1) } else { String::new() };
            self.report(Err(format!("tg-chop: {e}{more}")));
        }
    }

    /// Loads finished since the last tick.
    pub(super) fn chop_tick(&mut self) {
        let bad: Vec<String> = std::mem::take(&mut *self.chop.done.lock().unwrap_or_else(PoisonError::into_inner));
        self.chop_report(bad);
    }

    /// A file dropped while a tg-chop panel shows: it goes to the slot last pointed at, if that
    /// panel is the one showing.
    pub(super) fn chop_drop(&mut self, path: PathBuf) -> Option<Task<Message>> {
        let (ch, slot, side) = self.chop.pointed?;
        let shown = ch == self.tab() && self.studio.insert(ch, slot).is_some_and(|i| i.plugin == CHOP_INFO.id);
        if !shown {
            return None;
        }
        Some(self.import_chop(ch, slot, side, path))
    }
}

#[cfg(test)]
mod tests;
