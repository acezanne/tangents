//! Exporting a project into one file to take elsewhere, and importing one (see `crate::bundle`
//! for the file, `.tgp`, and what happens to it).
//!
//! **Export**: "export…" in the project panel and in a tile's menu open the dialog ([`Stage::Ask`]):
//! whether the undo history goes along, whether the audio is trimmed to what is used, whether its
//! custom drum kits do, and a word about third-party plugins it plays. The file dialog follows,
//! then the work, on a thread of its own, its progress and a cancel in the dialog. The open
//! project is saved first: what goes out is what is on the disk.
//!
//! **Import**: the button in the welcome screen's header, or a `.tgp` dropped on the window.
//! Several are taken one after the other. A project that came in whole shows in the grid, the
//! highlight on it; anything to tell (a plugin that is not here, a kit added) is told in the
//! dialog.

use super::gallery::Slot;
use super::{Message, Tangents};
use crate::bundle::{self, Exported, Imported, Options, Survey};
use crate::ui::controls;
use crate::ui::menu::caption;
use crate::ui::theme::{self, TEXT_SM, Typeset as _};
use iced::widget::{Column, column, container, mouse_area, row, space, text};
use iced::{Alignment, Element, Length, Task};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

/// The dialog's width.
const W: f32 = 440.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    History,
    Trim,
    Kits,
}

#[derive(Clone, Debug)]
pub enum BundleMsg {
    /// Export project `id`: the dialog.
    Ask(String),
    Toggle(Choice),
    /// "export…" in it: the file dialog; where to (none: cancelled).
    Export,
    To(Option<PathBuf>),
    /// The import button: the file dialog; the files chosen.
    Import,
    Files(Vec<PathBuf>),
    /// Cancel, done, escape or a press beside the dialog: what runs stops, else it closes.
    Close,
    /// A press beside the dialog while it works: nothing.
    Stay,
    /// The exported file, shown in the file browser.
    Reveal,
    /// The imported project, opened.
    Open,
}

/// What the dialog shows.
enum Stage {
    Ask {
        id: String,
        survey: Survey,
        plugins: Vec<bundle::Plugin>,
        with: Options,
    },
    /// Working on it: "exporting night drive".
    Work(String),
    Exported(Exported),
    Imported {
        it: Imported,
        missing: Vec<String>,
    },
    Failed {
        what: &'static str,
        why: String,
    },
}

enum Made {
    Exported(Exported),
    Imported(Imported),
}

struct Job {
    /// Thousandths.
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    done: Arc<Mutex<Option<Result<Made, String>>>>,
    import: bool,
}

#[derive(Default)]
pub struct BundleState {
    stage: Option<Stage>,
    job: Option<Job>,
    /// Files still to import.
    queue: VecDeque<PathBuf>,
    /// The choices last made (for the next export of this run).
    with: Options,
}

impl BundleState {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn open(&self) -> bool {
        self.stage.is_some()
    }
}

fn msg(m: BundleMsg) -> Message {
    Message::Bundle(m)
}

impl Tangents {
    pub(super) fn bundle_msg(&mut self, m: BundleMsg) -> Task<Message> {
        match m {
            BundleMsg::Ask(id) => {
                self.gallery.menu = None;
                self.view.popup = None;
                let r = self.bundle_ask(id);
                self.report(r);
            }
            BundleMsg::Toggle(c) => {
                if let Some(Stage::Ask { with, .. }) = &mut self.bundle.stage {
                    let on = match c {
                        Choice::History => &mut with.history,
                        Choice::Trim => &mut with.trim,
                        Choice::Kits => &mut with.kits,
                    };
                    *on = !*on;
                    self.bundle.with = *with;
                }
            }
            BundleMsg::Export => {
                let Some(Stage::Ask { survey, .. }) = &self.bundle.stage else { return Task::none() };
                if !self.dialogs {
                    return Task::none();
                }
                let mut d = rfd::AsyncFileDialog::new()
                    .set_title("export project")
                    .set_file_name(bundle::file_for(&survey.name))
                    .add_filter("tangents project", &[bundle::EXTENSION]);
                if let Some(dir) = self.prefs_dir() {
                    d = d.set_directory(dir);
                }
                return Task::perform(d.save_file(), |f| msg(BundleMsg::To(f.map(|f| f.path().to_path_buf()))));
            }
            BundleMsg::To(None) | BundleMsg::Stay => {}
            BundleMsg::To(Some(path)) => self.bundle_export(path),
            BundleMsg::Import => {
                if !self.dialogs {
                    return Task::none();
                }
                let d = rfd::AsyncFileDialog::new().set_title("import projects").add_filter("tangents project", &[bundle::EXTENSION]);
                return Task::perform(d.pick_files(), |f| {
                    msg(BundleMsg::Files(f.unwrap_or_default().iter().map(|f| f.path().to_path_buf()).collect()))
                });
            }
            BundleMsg::Files(files) => {
                self.bundle.queue.extend(files);
                self.bundle_next();
            }
            BundleMsg::Close => {
                if let Some(j) = &self.bundle.job {
                    j.cancel.store(true, Ordering::Relaxed);
                    self.bundle.queue.clear();
                } else {
                    self.bundle.stage = None;
                    self.bundle_next();
                }
            }
            BundleMsg::Reveal => {
                if let Some(Stage::Exported(e)) = &self.bundle.stage {
                    let r = self.export.opener.reveal(&e.file);
                    self.report(r);
                }
            }
            BundleMsg::Open => {
                if let Some(Stage::Imported { it, .. }) = self.bundle.stage.take() {
                    self.bundle.queue.clear();
                    return self.update(Message::Gallery(super::gallery::GalleryMsg::Open(it.id)));
                }
            }
        }
        Task::none()
    }

    /// Opens the export dialog on project `id`.
    fn bundle_ask(&mut self, id: String) -> Result<(), String> {
        if self.bundle.open() {
            return Ok(());
        }
        let store = self.projects.store.as_ref().ok_or("there is no folder for projects")?;
        let open = id == self.projects.meta.id && !self.projects.placeholder;
        let survey = if open { bundle::survey(self.studio.engine.session(), &self.projects.meta) } else { bundle::survey_saved(store, &id)? };
        let known: Vec<crate::studio::Plugin> = self.hosted.iter().chain(&self.hosted_fx).cloned().collect();
        let plugins = bundle::named(&survey.plugins, &known);
        self.bundle.stage = Some(Stage::Ask { id, survey, plugins, with: self.bundle.with });
        Ok(())
    }

    /// Writes the project the dialog is on to `path`, on a thread of its own.
    pub(super) fn bundle_export(&mut self, mut path: PathBuf) {
        if self.bundle.busy() || !matches!(self.bundle.stage, Some(Stage::Ask { .. })) {
            return;
        }
        let Some(Stage::Ask { id, survey, plugins, with }) = self.bundle.stage.take() else { return };
        // (A system's dialog may leave the extension to the app.)
        if !bundle::is_bundle(&path) {
            path.as_mut_os_string().push(format!(".{}", bundle::EXTENSION));
        }
        self.remember_dir(&path);
        // What is on the disk is what goes out: the open project, all of it, first.
        if id == self.projects.meta.id && !self.projects.placeholder {
            if !self.leave_current() {
                return;
            }
            self.history_sync();
            if let Some(h) = &self.projects.history {
                h.flush();
            }
        }
        let Some(store) = self.projects.store.clone() else { return };
        self.bundle_work(format!("exporting {}", survey.name), false, move |tell| {
            bundle::export(&store, &id, &path, with, plugins, tell).map(Made::Exported)
        });
    }

    /// Imports the next file waiting, if nothing else is shown.
    fn bundle_next(&mut self) {
        if self.bundle.open() || self.bundle.busy() {
            return;
        }
        let Some(file) = self.bundle.queue.pop_front() else { return };
        let Some(store) = self.projects.store.clone() else { return };
        self.view.popup = None;
        self.gallery.menu = None;
        let name = crate::kits::stem(&file.to_string_lossy());
        self.bundle_work(format!("importing {name}"), true, move |tell| bundle::import(&store, &file, tell).map(Made::Imported));
    }

    fn bundle_work(&mut self, words: String, import: bool, work: impl FnOnce(&mut dyn FnMut(f32) -> bool) -> Result<Made, String> + Send + 'static) {
        let (progress, cancel, done) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(None)));
        let (p, c, d) = (Arc::clone(&progress), Arc::clone(&cancel), Arc::clone(&done));
        let waker = self.wake.waker();
        let run = move || {
            let mut tell = |f: f32| {
                p.store((f.clamp(0.0, 1.0) * 1000.0) as u32, Ordering::Relaxed);
                !c.load(Ordering::Relaxed)
            };
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&mut tell)));
            *d.lock().unwrap_or_else(PoisonError::into_inner) = Some(r.unwrap_or_else(|_| Err("it failed unexpectedly".into())));
            waker.ping();
        };
        self.bundle.stage = Some(Stage::Work(words));
        self.bundle.job = Some(Job { progress, cancel, done, import });
        if let Err(e) = std::thread::Builder::new().name("project bundle".into()).spawn(run) {
            self.bundle.job = None;
            self.bundle.stage = Some(Stage::Failed { what: "it could not start", why: e.to_string() });
        }
    }

    /// Upkeep: what has finished is shown.
    pub(super) fn bundle_tick(&mut self) {
        let Some(j) = &self.bundle.job else { return };
        let Some(r) = j.done.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
        let (import, cancelled) = (j.import, j.cancel.load(Ordering::Relaxed));
        self.bundle.job = None;
        self.bundle.stage = match r {
            Ok(Made::Exported(e)) => Some(Stage::Exported(e)),
            Ok(Made::Imported(it)) => self.bundle_arrived(it),
            Err(_) if cancelled => None,
            Err(why) => {
                crate::applog::line(&format!("project bundle: {why}"));
                Some(Stage::Failed { what: if import { "it was not imported" } else { "it was not exported" }, why })
            }
        };
        self.bundle_next();
    }

    /// A project has come in: it is in the grid, highlighted. What the dialog says about it, if
    /// there is anything to say.
    fn bundle_arrived(&mut self, it: Imported) -> Option<Stage> {
        if let Some(s) = self.kits.store.as_ref().filter(|_| !it.kits.is_empty()) {
            self.kits.list = s.list();
            self.kits.list.iter().for_each(crate::kits::remember);
        }
        self.rescan_spaces();
        let welcome = self.gallery.welcome.is_some();
        if welcome {
            self.gallery.filter.clear();
            self.gallery.finding = false;
        }
        self.gallery_refresh();
        if welcome && let Some(i) = self.gallery_cells().iter().position(|c| matches!(c, Slot::Project(id) if *id == it.id)) {
            self.gallery.focus = i;
            self.gallery.entry = false;
        }
        let here = |id: &str| self.hosted.iter().chain(&self.hosted_fx).any(|p| p.id == id);
        let missing: Vec<String> = it.plugins.iter().filter(|p| !here(&p.id)).map(|p| p.name.clone()).collect();
        self.status = Some((format!("imported {}", it.name), Instant::now()));
        let quiet = welcome && missing.is_empty() && it.notes.is_empty() && it.kits.is_empty();
        (!quiet).then_some(Stage::Imported { it, missing })
    }

    /// A key while the dialog shows: escape closes, enter is its main button. Nothing else acts.
    pub(super) fn bundle_key(&mut self, e: &iced::keyboard::Event) -> Task<Message> {
        match super::keys::shortcut(e) {
            Some(Message::Escape) => self.bundle_msg(BundleMsg::Close),
            Some(Message::Enter) => match &self.bundle.stage {
                Some(Stage::Ask { .. }) => self.bundle_msg(BundleMsg::Export),
                Some(Stage::Imported { .. }) => self.bundle_msg(BundleMsg::Open),
                Some(Stage::Exported(_) | Stage::Failed { .. }) => self.bundle_msg(BundleMsg::Close),
                _ => Task::none(),
            },
            _ => Task::none(),
        }
    }

    /// The dialog, over the main view and the welcome screen alike.
    pub(super) fn bundle_dialog(&self) -> Option<Element<'_, Message>> {
        let stage = self.bundle.stage.as_ref()?;
        let button = |l: &'static str, m: BundleMsg| controls::action(l, Some(msg(m)));
        let main = |l: &'static str, m: BundleMsg| controls::primary(l, Some(msg(m)));
        let foot = |left: Element<'static, Message>, right: Element<'static, Message>| -> Element<'_, Message> {
            row![space().width(Length::Fill), left, right].spacing(8).align_y(Alignment::Center).into()
        };
        let (title, body, foot): (String, Element<'_, Message>, Element<'_, Message>) = match stage {
            Stage::Ask { survey, plugins, with, .. } => (
                format!("export {}", survey.name),
                ask_view(survey, plugins, with),
                foot(button("cancel", BundleMsg::Close), main("export…", BundleMsg::Export)),
            ),
            Stage::Work(words) => {
                let at = self.bundle.job.as_ref().map_or(0, |j| j.progress.load(Ordering::Relaxed));
                (words.clone(), bar(at as f32 / 1000.0), foot(space().into(), button("cancel", BundleMsg::Close)))
            }
            Stage::Exported(e) => {
                let name = e.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let words = Column::new().spacing(8).push(line(format!("{name} · {}", crate::history::size_text(e.bytes)))).push(notes(&e.notes));
                ("exported".into(), words.into(), foot(button("show in finder", BundleMsg::Reveal), main("done", BundleMsg::Close)))
            }
            Stage::Imported { it, missing } => {
                let mut words = Column::new().spacing(8);
                if !missing.is_empty() {
                    words = words
                        .push(line(format!("it plays plugins that are not here: {}. without them it won't sound the same.", missing.join(", "))));
                }
                for k in &it.kits {
                    words = words.push(line(format!("the kit {k} is now among your kits")));
                }
                (
                    format!("imported {}", it.name),
                    words.push(notes(&it.notes)).into(),
                    foot(button("done", BundleMsg::Close), main("open", BundleMsg::Open)),
                )
            }
            Stage::Failed { what, why } => ((*what).into(), line(why.clone()), foot(space().into(), main("done", BundleMsg::Close))),
        };
        let panel = container(column![text(title).type_size(theme::TEXT_MD), body, foot].spacing(16))
            .padding(theme::PANEL_PAD)
            .width(Length::Fill)
            .max_width(W)
            .style(theme::dialog);
        let scrim =
            mouse_area(container(space()).width(Length::Fill).height(Length::Fill).style(|_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(theme::scrim())),
                ..container::Style::default()
            }));
        // (A press beside it does not stop the work.)
        let scrim = if self.bundle.busy() { scrim.on_press(msg(BundleMsg::Stay)) } else { scrim.on_press(msg(BundleMsg::Close)) };
        Some(iced::widget::stack![scrim, container(panel).center(Length::Fill).padding(48)].into())
    }

    /// A made-up state of the dialog for the look-only instance: `bundle:<ask|work|exported|imported>`.
    pub(super) fn look_bundle(&mut self, what: &str) -> bool {
        let kit = |name: &str| crate::kits::KitRef { id: name.into(), name: name.into() };
        let name = "night drive".to_string();
        self.bundle.stage = Some(match what {
            "ask" => Stage::Ask {
                id: self.projects.meta.id.clone(),
                survey: Survey { name, kits: vec![kit("dusty boxes")], plugins: Vec::new() },
                plugins: ["wide chorus", "tape echo"].map(|n| bundle::Plugin { id: n.into(), name: n.into() }).to_vec(),
                with: Options::default(),
            },
            "work" => Stage::Work(format!("exporting {name}")),
            "exported" => Stage::Exported(Exported { file: PathBuf::from("night drive.tgp"), bytes: 12_400_000, notes: Vec::new() }),
            "imported" => {
                Stage::Imported { it: Imported { name, kits: vec!["dusty boxes".into()], ..Imported::default() }, missing: vec!["tape echo".into()] }
            }
            _ => return false,
        });
        true
    }
}

fn line<'a>(words: String) -> Element<'a, Message> {
    text(words).type_size(TEXT_SM).color(theme::text_dim()).width(Length::Fill).into()
}

fn notes(all: &[String]) -> Element<'_, Message> {
    Column::with_children(all.iter().map(|n| text(n.as_str()).type_size(theme::CAPTION).color(theme::text_faint()).into())).spacing(4).into()
}

/// How far the work is.
fn bar<'a>(at: f32) -> Element<'a, Message> {
    let done = (at.clamp(0.0, 1.0) * 1000.0) as u16;
    let part = |fill: u16, c: iced::Color| {
        container(space()).width(Length::FillPortion(fill)).height(3).style(move |_: &iced::Theme| container::Style {
            background: Some(iced::Background::Color(c)),
            border: iced::Border { radius: 1.5.into(), ..iced::Border::default() },
            ..container::Style::default()
        })
    };
    let mut r = row![].width(Length::Fill);
    if done > 0 {
        r = r.push(part(done, theme::accent()));
    }
    if done < 1000 {
        r = r.push(part(1000 - done, theme::line_strong()));
    }
    container(r).padding([10, 0]).into()
}

/// The export's choices, and what it cannot take along.
fn ask_view<'a>(s: &Survey, plugins: &[bundle::Plugin], with: &Options) -> Element<'a, Message> {
    let choice = |words: String, on: bool, c: Choice, more: &'static str| {
        let more = container(caption(more)).padding(iced::Padding { left: 23.0, ..iced::Padding::ZERO });
        column![super::settings_panel::toggle_line(words, on, msg(BundleMsg::Toggle(c))), more].spacing(2)
    };
    let mut col =
        Column::new().spacing(12).push(choice("include history".into(), with.history, Choice::History, "every undo step goes along")).push(choice(
            "trim unused audio".into(),
            with.trim,
            Choice::Trim,
            if with.history {
                "only the parts of audio files in use, now or in the history"
            } else {
                "only the parts of audio files in use, such as a loop area"
            },
        ));
    if !s.kits.is_empty() {
        let names: Vec<String> = s.kits.iter().map(|k| format!("\u{201c}{}\u{201d}", k.name)).collect();
        let words = format!("include custom {} {}", if names.len() == 1 { "kit" } else { "kits" }, names.join(", "));
        col = col.push(choice(words, with.kits, Choice::Kits, "without it, its drums are silent where the kit isn't"));
    }
    if !plugins.is_empty() {
        let names: Vec<&str> = plugins.iter().map(|p| p.name.as_str()).collect();
        let names = match names.as_slice() {
            [most @ .., last] if !most.is_empty() => format!("{} and {last}", most.join(", ")),
            one => one.concat(),
        };
        let words = format!("it plays third-party plugins. whoever opens it needs {names} too, or it won't sound the same.");
        col = col.push(text(words).type_size(TEXT_SM).color(theme::text()).width(Length::Fill));
    }
    col.push(caption("recorded sessions and mixdowns stay here")).into()
}

#[cfg(test)]
#[path = "project_bundle_tests.rs"]
mod tests;
