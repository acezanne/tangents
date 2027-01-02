//! tg-space in the app: choosing a space (the chooser, "custom…" and drops), loading it off
//! the interface's thread and handing it to the effect, the project's names for the spaces it
//! plays, and the credits (see `crate::spaces`).

use super::{Message, Tangents};
use crate::model::mix::Channel;
use crate::spaces::{self, Entry, Library, Loaded, SpaceRef};
use crate::state::Popup;
use iced::Task;
use soundcraft_dsp::plugins::space::SPACE_INFO;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

pub struct SpacesState {
    pub library: Library,
    /// The data folder (its `spaces` folder is the user's).
    data: Option<PathBuf>,
    /// The spaces loaded (by number), or why one could not be.
    pub loaded: HashMap<u32, Result<Loaded, String>>,
    /// Asked for in this process (loaded, being loaded or failed).
    asked: Vec<u32>,
    /// Loads finished on their threads, for the next tick.
    done: Arc<Mutex<Vec<(u32, Result<Loaded, String>)>>>,
    /// The credits view open.
    pub credits: bool,
    /// Loads on the calling thread (tests).
    pub sync: bool,
}

impl SpacesState {
    pub fn new(data: Option<&std::path::Path>) -> SpacesState {
        SpacesState {
            library: Library::scan(data, spaces::app_dir().as_deref()),
            data: data.map(std::path::Path::to_path_buf),
            loaded: HashMap::new(),
            asked: Vec::new(),
            done: Arc::new(Mutex::new(Vec::new())),
            credits: false,
            sync: false,
        }
    }
}

#[derive(Clone, Debug)]
pub enum SpaceMsg {
    /// Play space `id` in tg-space at insert `slot` of channel `ch`.
    Choose(Channel, usize, String),
    /// "custom…": the file dialog; its answer; a file copied in (its id) or not.
    Custom(Channel, usize),
    Picked(Channel, usize, Option<PathBuf>),
    Imported(Channel, usize, Result<String, String>),
    Credits,
}

impl Tangents {
    pub(super) fn space_msg(&mut self, m: SpaceMsg) -> Task<Message> {
        match m {
            SpaceMsg::Choose(ch, slot, id) => {
                self.view.popup = None;
                self.choose_space(ch, slot, &id);
            }
            SpaceMsg::Custom(ch, slot) => {
                self.view.popup = None;
                if !self.dialogs {
                    return Task::none();
                }
                let dialog = rfd::AsyncFileDialog::new().set_title("choose a space (an impulse response)").add_filter("audio", &spaces::EXTENSIONS);
                return Task::perform(async move { dialog.pick_file().await.map(|h| h.path().to_path_buf()) }, move |p| {
                    Message::Space(SpaceMsg::Picked(ch, slot, p))
                });
            }
            SpaceMsg::Picked(ch, slot, Some(path)) => return self.import_space(ch, slot, path),
            SpaceMsg::Picked(_, _, None) => {}
            SpaceMsg::Imported(ch, slot, r) => match r {
                Ok(id) => {
                    self.rescan_spaces();
                    self.choose_space(ch, slot, &id);
                }
                Err(e) => self.report(Err(e)),
            },
            SpaceMsg::Credits => self.spaces.credits = !self.spaces.credits,
        }
        Task::none()
    }

    /// Copies `path` into the spaces folder (checking it loads, off this thread), then plays it.
    pub(super) fn import_space(&mut self, ch: Channel, slot: usize, path: PathBuf) -> Task<Message> {
        let Some(dir) = self.spaces.library.user.clone() else {
            self.report(Err("no data folder to keep spaces in".into()));
            return Task::none();
        };
        if self.spaces.sync {
            let r = spaces::import(&dir, &path);
            return self.space_msg(SpaceMsg::Imported(ch, slot, r));
        }
        Task::perform(async move { spaces::import(&dir, &path) }, move |r| Message::Space(SpaceMsg::Imported(ch, slot, r)))
    }

    pub(super) fn rescan_spaces(&mut self) {
        self.spaces.library = Library::scan(self.spaces.data.as_deref(), spaces::app_dir().as_deref());
    }

    /// The space number tg-space at `slot` of `ch` plays.
    pub(super) fn space_number(&self, ch: Channel, slot: usize) -> u32 {
        self.studio.fx_param(ch, slot, "space").map_or(0, |v| v.round().max(0.0) as u32)
    }

    /// The space numbered `number`: in the library, or by the project's name for it.
    pub(super) fn space_entry(&self, number: u32) -> Option<&Entry> {
        self.spaces
            .library
            .by_number(number)
            .or_else(|| self.projects.meta.spaces.get(&number.to_string()).and_then(|r| self.spaces.library.find(&r.id)))
    }

    /// What to call space `number`, and whether it is missing (named by the project, not here).
    pub(super) fn space_label(&self, number: u32) -> (String, bool) {
        if let Some(e) = self.space_entry(number) {
            return (e.name.clone(), false);
        }
        match self.projects.meta.spaces.get(&number.to_string()) {
            Some(r) => (r.name.clone(), true),
            None => ("no space".into(), true),
        }
    }

    /// Plays space `id` in tg-space at `slot` of `ch` (one undo step); the project names it.
    pub(super) fn choose_space(&mut self, ch: Channel, slot: usize, id: &str) {
        let Some(e) = self.spaces.library.find(id).cloned() else {
            self.report(Err(format!("{id}: no such space")));
            return;
        };
        let number = e.number();
        let mut names = self.projects.meta.spaces.clone();
        names.insert(number.to_string(), SpaceRef { id: e.id.clone(), name: e.name.clone() });
        self.projects.set_spaces(names);
        let key = self.studio.gesture("space");
        let r = self.studio.set_fx_param(&key, ch, slot, "space", number as f32);
        self.studio.end_gesture();
        self.report(r);
        self.want_space(number);
    }

    /// Loads space `number` (once per process): a file is handed to the effect, every space
    /// gets its shape and credits for the panel.
    pub(super) fn want_space(&mut self, number: u32) {
        if self.spaces.asked.contains(&number) {
            return;
        }
        let Some(entry) = self.space_entry(number).cloned() else { return };
        self.spaces.asked.push(number);
        if self.spaces.sync {
            self.spaces.loaded.insert(number, spaces::load(&entry));
            return;
        }
        let done = Arc::clone(&self.spaces.done);
        std::thread::spawn(move || {
            let r = spaces::load(&entry);
            done.lock().unwrap_or_else(PoisonError::into_inner).push((number, r));
        });
    }

    /// Loads finished since the last tick.
    pub(super) fn spaces_tick(&mut self) {
        let done: Vec<_> = std::mem::take(&mut *self.spaces.done.lock().unwrap_or_else(PoisonError::into_inner));
        for (n, r) in done {
            if let Err(e) = &r {
                self.report(Err(format!("space: {e}")));
            }
            self.spaces.loaded.insert(n, r);
        }
    }

    /// After a project opens (and at start): every space its tg-spaces play is loaded.
    pub(super) fn use_spaces(&mut self) {
        let mut want = Vec::new();
        for ch in self.every_channel() {
            for fx in self.studio.effects(ch) {
                if fx.plugin == SPACE_INFO.id {
                    want.push(self.space_number(ch, fx.slot));
                }
            }
        }
        want.into_iter().for_each(|n| self.want_space(n));
    }

    /// A file dropped while a space chooser is open: it becomes that tg-space's space.
    pub(super) fn space_drop(&mut self, path: PathBuf) -> Option<Task<Message>> {
        let Some(Popup::Space(ch, slot)) = self.view.popup else { return None };
        self.view.popup = None;
        Some(self.import_space(ch, slot, path))
    }
}

#[cfg(test)]
mod tests;
