//! The setup screen: where tangents lives on this computer and where it keeps its files (the
//! work is `setup`'s). It shows at a first start, before the welcome screen (an owner with a
//! data folder already counts as set up), and any time from settings → help & credits
//! ("setup…" by the data folder). Closing it without a choice at a first start is "just run
//! from here" on the system's data folder, remembered.
//!
//! A page of its own over the whole window: the wordmark at the top, centred and half the window
//! wide, then one column of three cards, the choices, each with its LED and unfolding its
//! options (the settings' grid) while chosen; local and portable may both be ticked, "just run
//! from here" is the card lit when neither is. A local install also offers tg-plate as a plugin
//! for other music programs: a toggle for each format the system has, each with its folder,
//! preset to where the system's hosts look (see `setup::plugins`). A choice that cannot be done here is
//! greyed with the reason. The work runs on its own thread; under the choices its step, a bar and
//! a cancel (nothing written for a while: said, with the choice to wait on). Closing the app
//! meanwhile asks first, then stops the work cleanly;
//! something already there that differs waits for an inline say-so (it is moved aside, kept);
//! afterwards what was made is listed, with "open the installed copy" (which quits this one).
//!
//! **Inert in the look-only instance** (and wherever [`SetupState::inert`]): the screen is drawn
//! from made-up places in its own data folder (see [`look_step`]); nothing is ever done.

use super::settings_panel::{self as sp, inset, note};
use super::{Message, Tangents};
use crate::portable::Os;
use crate::setup::copying::{self, Meter, Size, Told, Watch};
use crate::setup::plugins::{self, Format, PluginAt};
use crate::setup::{self, CANCELLED, Chosen, Here, Install, Made, Places, Remembered, Request, What};
use crate::ui::controls::{action_sm, primary};
use crate::ui::icons::Icon;
use crate::ui::theme::{self, CAPTION, TEXT_MD, TEXT_SM, Typeset as _};
use crate::ui::wordmark::{self, Wordmark};
use iced::widget::{Column, button, canvas, column, container, row, space, text, tooltip};
use iced::{Alignment, Element, Length, Padding, Task};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

/// The column of cards' widest.
const W: f32 = 640.0;
/// The wordmark's share of the window's width, its least and most width, and its width for a
/// height of one.
const LOGO_SHARE: f32 = 0.5;
const LOGO_W: (f32, f32) = (240.0, 900.0);
const LOGO_ASPECT: f32 = 3.0;
/// The wordmark's width at which its tube is drawn at the welcome screen's weight (narrower:
/// thinner, never under [`LOGO_THIN`]).
const LOGO_FULL: f32 = 760.0;
const LOGO_THIN: f32 = 0.5;
/// A card's padding, and a card's title.
const CARD_PAD: f32 = 12.0;
const TITLE: f32 = 16.0;
/// Between cards.
const CARD_GAP: f32 = 12.0;
/// The line at rest.
static REST: wordmark::Bend = [(0.0, 0.0); wordmark::HANDLES.len()];

/// A folder picked by hand, for which line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Program,
    Data,
    Portable,
    Other,
    /// Where a plugin format goes.
    Plugin(Format),
}

#[derive(Clone, Debug)]
pub enum SetupMsg {
    Open,
    /// At a first start.
    First,
    Close,
    Local,
    Portable,
    /// Neither: just run from here.
    RunHere,
    Here(Here),
    Desktop,
    Menu,
    /// A plugin format, placed or not.
    Plugin(Format),
    CopyData,
    Drive(PathBuf),
    Pick(Pick),
    Picked(Pick, Option<PathBuf>),
    Go,
    /// The say-so: what is in the way is moved aside.
    Aside,
    /// No say-so.
    Back,
    Launch,
    Remove,
    RemoveYes,
    /// The work under way stopped, what is half made removed.
    Cancel,
    /// Stalled: waited on.
    WaitOn,
    /// Closing the app while it works: stop it and quit, or stay.
    QuitYes,
    QuitNo,
    /// Nothing (the wordmark's picture, pressed).
    Still,
}

/// A run's progress, shared with its thread.
#[derive(Debug)]
pub struct Job {
    pub step: &'static str,
    pub meter: Meter,
    pub done: Option<Finished>,
    stop: Arc<AtomicBool>,
}

impl Job {
    fn new(now: Instant) -> Job {
        Job { step: "starting", meter: Meter::new(Size::default(), now), done: None, stop: Arc::default() }
    }

    fn told(&mut self, t: Told, now: Instant) {
        match t {
            Told::Total(all) => self.meter = Meter::new(all, now),
            Told::Step(words, writing) => {
                self.step = words;
                self.meter.step(writing, now);
            }
            Told::Done(size) => self.meter.at(size, now),
        }
    }
}

/// Closing the app while the work runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quit {
    #[default]
    No,
    Asked,
    /// Once the work has stopped.
    Then,
}

/// How a run ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Finished {
    pub made: Vec<Made>,
    pub error: Option<String>,
    pub program: Option<PathBuf>,
    /// What happens next (the data folder from the next start).
    pub note: Option<String>,
    /// Where the copy is.
    pub at: Option<PathBuf>,
    /// Half-made copies of an earlier run that were removed, and any that could not be.
    pub cleared: Vec<PathBuf>,
    pub left: Vec<PathBuf>,
    /// Nothing done: these are in the way (the say-so is asked).
    pub in_way: Vec<PathBuf>,
}

/// A plugin format on the screen: whether it is placed, and in which folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginPick {
    pub format: Format,
    pub on: bool,
    pub at: Option<PathBuf>,
    /// This copy of the app carries it (without: greyed, never placed).
    pub have: bool,
}

#[derive(Debug, Default)]
pub struct SetupState {
    pub open: bool,
    /// Shown at a first start: closing it remembers running from here.
    pub first: bool,
    /// Nothing is done (the look-only instance; tests that say so).
    pub inert: bool,
    pub places: Option<Places>,
    /// The data folder in use.
    pub data_now: Option<PathBuf>,
    pub drives: Vec<PathBuf>,
    pub local: bool,
    pub program: Option<PathBuf>,
    pub data: Option<PathBuf>,
    pub desktop: bool,
    pub menu: bool,
    /// The plugin formats this system has, as chosen (placed with a local install).
    pub plugins: Vec<PluginPick>,
    pub portable: bool,
    pub at: Option<PathBuf>,
    pub copy_data: bool,
    pub here: Here,
    /// Things in the way, waiting for the say-so.
    pub confirm: Vec<PathBuf>,
    pub job: Option<Arc<Mutex<Job>>>,
    /// It was told to stop.
    pub stopping: bool,
    pub quit: Quit,
    pub done: Option<Finished>,
    pub remembered: Option<Remembered>,
    /// Remove: what it would delete, listed before the say-so.
    pub removing: Option<Vec<Made>>,
    /// Why each choice cannot be done here (worked out on each change, not each frame).
    pub why_local: Vec<String>,
    pub why_plugins: Vec<String>,
    pub why_portable: Vec<String>,
    pub why_here: Vec<String>,
    /// Sizes: the app, the data folder (a copy of it).
    pub sizes: (u64, u64),
    /// The free space where the program and the portable copy go (read on each change, not each
    /// frame), and that the portable copy will be slow.
    pub free: (Option<u64>, Option<u64>),
    pub slow: Option<String>,
}

impl SetupState {
    /// What is asked, as chosen.
    pub fn request(&self) -> Request {
        let local = self.local.then(|| setup::Local {
            program: self.program.clone().unwrap_or_default(),
            data: self.data.clone().unwrap_or_default(),
            desktop: self.desktop,
            menu: self.menu,
        });
        let portable = (self.portable && self.at.is_some())
            .then(|| setup::Portable { at: self.at.clone().unwrap_or_default(), copy_from: self.copy_data.then(|| self.data_now.clone()).flatten() });
        let plugins = if self.local { self.plugins_asked() } else { Vec::new() };
        Request { local, plugins, portable, here: self.here.clone() }
    }

    /// The plugins ticked, each with its folder.
    fn plugins_asked(&self) -> Vec<PluginAt> {
        let asked = self.plugins.iter().filter(|k| k.on && k.have);
        asked.filter_map(|k| Some(PluginAt { format: k.format, folder: k.at.clone()? })).collect()
    }

    fn running(&self) -> bool {
        self.job.is_some()
    }

    /// Works out what can be done (each change; the checks write probe files).
    fn refresh(&mut self) {
        let Some(p) = self.places.clone() else { return };
        let r = self.request();
        let why = |plan: &Result<setup::Plan, String>| match plan {
            Ok(plan) => setup::problems(plan, &p),
            Err(e) => vec![e.clone()],
        };
        let l = r.local.clone().unwrap_or_else(|| setup::Local {
            program: self.program.clone().unwrap_or_default(),
            data: self.data.clone().unwrap_or_default(),
            desktop: false,
            menu: false,
        });
        self.why_local = why(&setup::plan_local(&l, &p));
        let asked = self.plugins_asked();
        self.why_plugins = if asked.is_empty() { Vec::new() } else { why(&plugins::plan_plugins(&asked, &p)) };
        let copy = r.portable.or_else(|| self.at.clone().map(|at| setup::Portable { at, copy_from: None })).map(|pt| setup::plan_portable(&pt, &p));
        self.why_portable = copy.as_ref().map(why).unwrap_or_default();
        self.slow = copy.and_then(|c| setup::slow_words(&c.ok()?, &p));
        let free = |at: &Option<PathBuf>| at.as_deref().and_then(p.free);
        self.free = (free(&self.program), free(&self.at));
        self.why_here = why(&setup::plan_here(&self.here, &p));
    }

    /// Whether "set up" can go.
    fn ready(&self) -> bool {
        let none = !self.local && !self.portable;
        let local = !self.local || (self.why_local.is_empty() && self.why_plugins.is_empty());
        let portable = !self.portable || (self.at.is_some() && self.why_portable.is_empty());
        let here = !none || self.why_here.is_empty();
        local && portable && here && !self.running()
    }
}

impl Tangents {
    pub(super) fn setup_msg(&mut self, m: SetupMsg) -> Task<Message> {
        match m {
            SetupMsg::Open | SetupMsg::First => {
                let places = if crate::isolation::on() { look_places() } else { Places::this() };
                let data = self.projects.store.as_ref().map(|s| s.data().to_path_buf());
                self.setup_open(places, data, matches!(m, SetupMsg::First), crate::isolation::on());
            }
            SetupMsg::Close => self.setup_close(),
            SetupMsg::Pick(which) => return self.setup_pick(which),
            SetupMsg::Go => self.setup_go(false),
            SetupMsg::Aside => self.setup_go(true),
            SetupMsg::Launch => return self.setup_launch(),
            SetupMsg::Remove => self.setup.removing = Some(self.setup.remembered.as_ref().map(Remembered::local_made).unwrap_or_default()),
            SetupMsg::RemoveYes => self.setup_remove(),
            SetupMsg::Cancel => self.setup_stop(),
            SetupMsg::WaitOn => {
                if let Some(job) = &self.setup.job {
                    job.lock().unwrap_or_else(PoisonError::into_inner).meter.wait_on(self.setup_now());
                }
            }
            SetupMsg::QuitYes => {
                self.setup_stop();
                self.setup.quit = Quit::Then;
            }
            SetupMsg::QuitNo => self.setup.quit = Quit::No,
            SetupMsg::Still => return Task::none(),
            m => self.setup_choose(m),
        }
        // (Nothing is looked up on a drive being written to.)
        if !self.setup.running() {
            self.setup.refresh();
        }
        Task::none()
    }

    /// Opens the screen on `places` (`data`: the data folder in use).
    pub(crate) fn setup_open(&mut self, places: Places, data: Option<PathBuf>, first: bool, inert: bool) {
        self.view.popup = None;
        let remembered = places.system_root.as_deref().and_then(Remembered::read);
        self.setup = SetupState {
            open: true,
            first,
            inert,
            drives: setup::drives(&places),
            program: places.default_program(),
            data: remembered.as_ref().and_then(|r| r.data.clone()).or_else(|| places.system_root.clone()),
            desktop: places.os == Os::Windows,
            menu: places.os != Os::Mac,
            plugins: places
                .plugin_formats()
                .into_iter()
                .map(|format| {
                    let have = places.plugin(format).is_some();
                    PluginPick { format, on: have, at: places.default_plugin_folder(format), have }
                })
                .collect(),
            here: if data.as_deref().is_some_and(crate::portable::is) { Here::ThisFolder } else { Here::System },
            sizes: (
                places.source().map(|s| setup::size_of(&s, setup::How::Plain)).unwrap_or(0),
                data.as_deref().map(|d| setup::size_of(d, setup::How::Data)).unwrap_or(0),
            ),
            data_now: data,
            places: Some(places),
            remembered,
            ..SetupState::default()
        };
        self.setup.at = self.setup.drives.first().cloned();
        self.setup.refresh();
    }

    /// Closed: at a first start without a choice, running from here on the system's folder is
    /// remembered.
    fn setup_close(&mut self) {
        if self.setup.running() {
            return;
        }
        let unchosen = self.setup.first && self.setup.done.is_none();
        if unchosen && !self.setup.inert {
            let sys = self.setup.places.as_ref().and_then(|p| p.system_root.clone());
            if let Some(s) = sys {
                let r = Remembered::default().write(&s);
                self.report(r);
            }
        }
        self.setup.open = false;
        self.setup.confirm.clear();
        self.setup.removing = None;
    }

    fn setup_choose(&mut self, m: SetupMsg) {
        let s = &mut self.setup;
        if s.running() {
            return;
        }
        s.done = None;
        s.confirm.clear();
        s.removing = None;
        match m {
            // A greyed choice is not taken (it may still be let go).
            SetupMsg::Local => s.local = !s.local && s.why_local.is_empty(),
            SetupMsg::Portable => s.portable = !s.portable,
            SetupMsg::RunHere => (s.local, s.portable) = (false, false),
            SetupMsg::Here(h) => {
                (s.local, s.portable) = (false, false);
                s.here = h;
            }
            SetupMsg::Desktop => s.desktop = !s.desktop,
            SetupMsg::Menu => s.menu = !s.menu,
            SetupMsg::Plugin(f) => {
                if let Some(k) = s.plugins.iter_mut().find(|k| k.format == f) {
                    k.on = !k.on && k.have;
                }
            }
            SetupMsg::CopyData => s.copy_data = !s.copy_data,
            SetupMsg::Drive(d) => s.at = Some(d),
            SetupMsg::Picked(which, Some(d)) => match which {
                Pick::Program => s.program = Some(d),
                Pick::Data => s.data = Some(d),
                Pick::Portable => s.at = Some(d),
                Pick::Plugin(f) => {
                    if let Some(k) = s.plugins.iter_mut().find(|k| k.format == f) {
                        k.at = Some(d);
                    }
                }
                Pick::Other => {
                    (s.local, s.portable) = (false, false);
                    s.here = Here::Other(d);
                }
            },
            _ => {}
        }
    }

    /// The system's folder chooser (never inert, nor in tests).
    fn setup_pick(&mut self, which: Pick) -> Task<Message> {
        if self.setup.inert || !self.dialogs || self.setup.running() {
            return Task::none();
        }
        let title = match which {
            Pick::Program => "where the program goes",
            Pick::Data => "where tangents keeps its files",
            Pick::Portable => "the drive or folder for a portable copy",
            Pick::Other => "where tangents keeps its files",
            Pick::Plugin(Format::Clap) => "where the clap plugin goes",
            Pick::Plugin(Format::Vst3) => "where the vst3 plugin goes",
            Pick::Plugin(Format::Au) => "where the au plugin goes",
        };
        let dialog = rfd::AsyncFileDialog::new().set_title(title);
        Task::perform(async move { dialog.pick_folder().await.map(|h| h.path().to_path_buf()) }, move |p| Message::Setup(SetupMsg::Picked(which, p)))
    }

    /// Set up: the work on its own thread (it asks first when something is in the way).
    fn setup_go(&mut self, aside: bool) {
        let s = &mut self.setup;
        if s.inert || !s.ready() {
            return;
        }
        let Some(places) = s.places.clone() else { return };
        let req = s.request();
        s.confirm.clear();
        s.done = None;
        (s.stopping, s.quit) = (false, Quit::No);
        let job = Job::new(Instant::now());
        let stop = Arc::clone(&job.stop);
        let job = Arc::new(Mutex::new(job));
        let shared = Arc::clone(&job);
        let waker = self.wake.waker();
        let spawned = std::thread::Builder::new().name("tangents setup".into()).spawn(move || {
            // (The app looks at it while there is a job: no waking for each piece.)
            let tell = |t: Told| shared.lock().unwrap_or_else(PoisonError::into_inner).told(t, Instant::now());
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&req, &places, aside, &Watch::new(&tell, &stop))));
            let done = r.unwrap_or_else(|_| Finished { error: Some("setting up failed unexpectedly".into()), ..Finished::default() });
            shared.lock().unwrap_or_else(PoisonError::into_inner).done = Some(done);
            waker.ping();
        });
        match spawned {
            Ok(_) => self.setup.job = Some(job),
            Err(e) => self.report(Err(format!("setup: {e}"))),
        }
    }

    fn setup_now(&self) -> Instant {
        self.last_tick.unwrap_or_else(Instant::now)
    }

    /// The work under way told to stop.
    fn setup_stop(&mut self) {
        if let Some(job) = &self.setup.job {
            job.lock().unwrap_or_else(PoisonError::into_inner).stop.store(true, Ordering::Relaxed);
            self.setup.stopping = true;
        }
    }

    /// The app is asked to close: true when it stays open for now, the work under way first (it
    /// asks; stopping already, it quits once stopped; closed yet again, at once).
    pub(super) fn setup_holds_quit(&mut self) -> bool {
        let s = &mut self.setup;
        if !s.running() || s.quit == Quit::Then {
            return false;
        }
        s.quit = if s.stopping { Quit::Then } else { Quit::Asked };
        true
    }

    /// Upkeep: a finished run is shown, and what is remembered read again. True: it was the last
    /// thing before quitting.
    pub(super) fn setup_tick(&mut self) -> bool {
        let Some(job) = &self.setup.job else { return false };
        let Some(done) = job.lock().unwrap_or_else(PoisonError::into_inner).done.take() else { return false };
        let s = &mut self.setup;
        s.job = None;
        s.stopping = false;
        let quit = std::mem::take(&mut s.quit) == Quit::Then;
        if done.in_way.is_empty() {
            s.done = Some(done);
        } else {
            s.confirm = done.in_way;
        }
        s.remembered = s.places.as_ref().and_then(|p| p.system_root.as_deref()).and_then(Remembered::read);
        s.refresh();
        quit
    }

    /// Opens the installed copy and quits this one.
    fn setup_launch(&mut self) -> Task<Message> {
        let Some(program) = self.setup.done.as_ref().and_then(|d| d.program.clone()) else { return Task::none() };
        if self.setup.inert {
            return Task::none();
        }
        match setup::launch(&program) {
            Ok(()) => self.close_requested(),
            Err(e) => {
                self.report(Err(e));
                Task::none()
            }
        }
    }

    /// Removes the local install: only what was recorded made; the owner's files stay.
    fn setup_remove(&mut self) {
        let Some(items) = self.setup.removing.take() else { return };
        if self.setup.inert {
            return;
        }
        let Some(sys) = self.setup.places.as_ref().and_then(|p| p.system_root.clone()) else { return };
        let left = setup::remove(&items);
        let mut r = self.setup.remembered.clone().unwrap_or_default();
        r.installs.retain(|i| i.kind != "local");
        r.choice = if r.installs.is_empty() { Chosen::RunHere } else { Chosen::Portable };
        if items.iter().any(|m| m.what == What::Pointer) {
            r.data = None;
        }
        let wrote = r.write(&sys);
        self.report(wrote);
        self.setup.remembered = Some(r);
        let line = if left.is_empty() { "the local install was removed. your projects and settings stay".to_string() } else { left.join(" · ") };
        self.status = Some((line, std::time::Instant::now()));
    }

    /// The setup screen, while open (a page over every screen; nothing while closed).
    pub(crate) fn setup_layer(&self) -> Element<'_, Message> {
        if !self.setup.open {
            return space().width(0).height(0).into();
        }
        let k = |m: SetupMsg| Message::Setup(m);
        let close = crate::ui::menu::icon_button(Icon::Reset, 11.0, (!self.setup.running()).then(|| k(SetupMsg::Close)), false);
        let close =
            tooltip(close, container(text("close  esc").type_size(CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Bottom).gap(4);
        let window = self.view.window_size();
        // (Half the window, whatever its size; a window not measured yet counts as a small one.)
        let logo_w = (if window.width > 0.0 { window.width * LOGO_SHARE } else { LOGO_W.0 }).clamp(LOGO_W.0, LOGO_W.1);
        let weight = (logo_w / LOGO_FULL).clamp(LOGO_THIN, 1.0);
        let mark = Wordmark {
            bend: &REST,
            phase: self.gallery.mark.phase,
            handles: false,
            weight,
            glow: None,
            window: iced::Size::ZERO,
            seen: None,
            away: false,
        };
        let logo: Element<'_, wordmark::MarkInput> = canvas(mark).width(logo_w).height(logo_w / LOGO_ASPECT).into();
        // (A still picture here: what it says goes nowhere.)
        let logo = iced::widget::opaque(logo.map(|_| Message::Setup(SetupMsg::Still)));
        let words = if self.setup.first {
            "welcome. where should tangents live on this computer, and where should it keep your work?"
        } else {
            "where tangents lives on this computer, and where it keeps your work."
        };
        let title = text("setup").type_size(TEXT_SM).font(theme::heading()).color(theme::text_faint());
        let intro = container(text(words).type_size(TEXT_MD).color(theme::text_dim()).center()).max_width(W * 0.75);
        let head = column![logo, space().height(4), title, intro].spacing(8).align_x(Alignment::Center).width(Length::Fill);
        let body = container(self.setup_body()).width(Length::Fill).max_width(W);
        let page = column![head, body].spacing(28).align_x(Alignment::Center).width(Length::Fill);
        let page = theme::scroll(
            container(page).padding(Padding { top: 36.0, right: 24.0 + theme::SCROLL_GUTTER, bottom: 48.0, left: 24.0 }).center_x(Length::Fill),
        );
        let ground = container(page).width(Length::Fill).height(Length::Fill).style(|_: &iced::Theme| container::Style {
            background: Some(iced::Background::Color(theme::background())),
            ..container::Style::default()
        });
        let corner = container(close).padding(theme::PANEL_PAD).align_right(Length::Fill);
        iced::widget::stack![iced::widget::opaque(ground), corner].into()
    }

    fn setup_body(&self) -> Element<'_, Message> {
        let mut all = vec![self.setup_local(), self.setup_portable(), self.setup_here()];
        if self.setup.first {
            all.push(
                container(
                    text("closing this runs tangents from here, its files in the system's usual place. setup stays in settings → help & credits.")
                        .type_size(TEXT_SM)
                        .color(theme::text_faint())
                        .center(),
                )
                .center_x(Length::Fill)
                .into(),
            );
        }
        all.push(self.setup_foot());
        Column::with_children(all).spacing(CARD_GAP).width(Length::Fill).into()
    }

    fn shown(&self, p: &Path) -> String {
        self.setup.places.as_ref().map_or_else(|| p.display().to_string(), |pl| pl.shown(p))
    }

    fn setup_local(&self) -> Element<'_, Message> {
        let s = &self.setup;
        let k = |m: SetupMsg| Message::Setup(m);
        let os = s.places.as_ref().map_or(Os::this(), |p| p.os);
        let blocked = !s.why_local.is_empty();
        let mut rows = Vec::new();
        if s.local {
            let program = s.program.as_deref().map(|p| self.shown(&program_path(os, p))).unwrap_or_else(|| "—".into());
            rows.push(path_row("program", program, k(SetupMsg::Pick(Pick::Program))));
            let data = s.data.as_deref().map(|p| self.shown(p)).unwrap_or_else(|| "—".into());
            rows.push(path_row("app data", data, k(SetupMsg::Pick(Pick::Data))));
            match os {
                Os::Windows => {
                    rows.push(sp::sub_toggle_line("desktop shortcut", s.desktop, k(SetupMsg::Desktop)));
                    rows.push(sp::sub_toggle_line("start menu entry", s.menu, k(SetupMsg::Menu)));
                }
                Os::Other => {
                    rows.push(sp::sub_toggle_line("application menu entry", s.menu, k(SetupMsg::Menu)));
                    rows.push(sp::sub_toggle_line("desktop icon", s.desktop, k(SetupMsg::Desktop)));
                }
                Os::Mac => rows.push(note("copied to applications (your own, if the shared one cannot be written to). macos may ask you to confirm opening it the first time.")),
            }
            rows.push(note(format!("needs about {}{}", setup::mb(s.sizes.0), free_words(s.free.0))));
            rows.extend(self.setup_plugins());
        }
        rows.extend(reasons(&s.why_local));
        card(
            "install on this computer",
            "a copy in the system's place for programs, ready to open like any other",
            s.local,
            (!blocked || s.local).then(|| k(SetupMsg::Local)),
            rows,
        )
    }

    /// A local install's plugins: a line for each format this system has, its toggle and its
    /// folder (greyed, and said, when this copy of the app carries none).
    fn setup_plugins(&self) -> Vec<Element<'_, Message>> {
        let s = &self.setup;
        let k = |m: SetupMsg| Message::Setup(m);
        if s.plugins.is_empty() {
            return Vec::new();
        }
        let mut rows = vec![space().height(4).into(), sp::heading("tg-plate as a plugin")];
        let have = s.plugins.iter().any(|p| p.have);
        for p in &s.plugins {
            let folder = p.at.as_deref().map(|d| self.shown(&d.join(p.format.file()))).unwrap_or_else(|| "—".into());
            let toggle = p.have.then(|| k(SetupMsg::Plugin(p.format)));
            let change = (p.have && p.on).then(|| k(SetupMsg::Pick(Pick::Plugin(p.format))));
            rows.push(plugin_row(p.format.label(), p.on, folder, toggle, change));
        }
        rows.push(note(if have {
            "the plate as an effect and as an instrument in other music programs. they find it at their next scan."
        } else {
            "this copy of tangents has no plugins with it."
        }));
        rows.extend(reasons(&s.why_plugins));
        rows
    }

    fn setup_portable(&self) -> Element<'_, Message> {
        let s = &self.setup;
        let k = |m: SetupMsg| Message::Setup(m);
        let mut rows = Vec::new();
        if s.portable {
            if s.drives.is_empty() {
                rows.push(sub(dim_line("no removable drive found")));
            }
            for d in &s.drives {
                let name = d.file_name().map_or_else(|| self.shown(d), |n| n.to_string_lossy().to_lowercase());
                rows.push(sp::sub_toggle_line(name, s.at.as_ref() == Some(d), k(SetupMsg::Drive(d.clone()))));
            }
            let other = s.at.as_ref().filter(|a| !s.drives.contains(a)).map(|a| self.shown(a));
            rows.push(sub(row![
                action_sm("any folder…", (!s.inert).then(|| k(SetupMsg::Pick(Pick::Portable))), TEXT_SM),
                small(other.unwrap_or_default())
            ]
            .spacing(10)
            .align_y(Alignment::Center)));
            if let Some(at) = &s.at {
                rows.push(note(format!("makes {} with the app and its tangents-data folder", self.shown(&at.join(setup::APP_DIR)))));
            }
            rows.push(sp::sub_toggle_line("copy my projects and settings there", s.copy_data, k(SetupMsg::CopyData)));
            let need = s.sizes.0 + if s.copy_data { s.sizes.1 } else { 0 };
            rows.push(note(format!("this computer's build only · needs about {}{}", setup::mb(need), free_words(s.free.1))));
            rows.extend(s.slow.clone().map(note));
            rows.extend(reasons(&s.why_portable));
        }
        card("make a portable copy", "tangents and its files in one folder on a drive, to carry along", s.portable, Some(k(SetupMsg::Portable)), rows)
    }

    fn setup_here(&self) -> Element<'_, Message> {
        let s = &self.setup;
        let k = |m: SetupMsg| Message::Setup(m);
        let on = !s.local && !s.portable;
        let mut rows = Vec::new();
        if on {
            let p = s.places.as_ref();
            let beside = p.and_then(Places::beside).map(|b| self.shown(&b.join(crate::portable::DIR))).unwrap_or_default();
            let here_blocked = p.and_then(Places::beside).is_none_or(|b| !setup::writable_at(&b));
            let this = format!("in this folder · {beside}");
            rows.push(if here_blocked {
                sub(dim_line(format!("{this} · cannot be written to")))
            } else {
                sp::sub_toggle_line(this, s.here == Here::ThisFolder, k(SetupMsg::Here(Here::ThisFolder)))
            });
            let sys = p.and_then(|p| p.system_root.as_deref()).map(|d| self.shown(d)).unwrap_or_default();
            rows.push(sp::sub_toggle_line(format!("the system location · {sys}"), s.here == Here::System, k(SetupMsg::Here(Here::System))));
            let other = match &s.here {
                Here::Other(d) => format!("other… · {}", self.shown(d)),
                _ => "other…".into(),
            };
            rows.push(sp::sub_toggle_line(other, matches!(s.here, Here::Other(_)), k(SetupMsg::Pick(Pick::Other))));
            rows.push(note("nothing is installed. the files are kept there from the next start."));
            if s.here != Here::ThisFolder {
                rows.extend(reasons(&s.why_here));
            }
        }
        card("just run from here", "nothing installed: only where the files are kept", on, Some(k(SetupMsg::RunHere)), rows)
    }

    /// Under the choices: the say-so, the progress, the result, removal, and the button.
    fn setup_foot(&self) -> Element<'_, Message> {
        let s = &self.setup;
        let k = |m: SetupMsg| Message::Setup(m);
        let mut rows: Vec<Element<'_, Message>> = Vec::new();
        if !s.confirm.is_empty() {
            rows.push(inset(text("already there, and different:").type_size(TEXT_SM).color(theme::text())));
            rows.extend(s.confirm.iter().map(|p| note(self.shown(p))));
            rows.push(note("they are moved aside (renamed, kept), never overwritten or deleted."));
            rows.push(inset(
                row![primary("move aside and set up", Some(k(SetupMsg::Aside))), action_sm("cancel", Some(k(SetupMsg::Back)), TEXT_SM)].spacing(10),
            ));
        } else if let Some(job) = &s.job {
            rows.extend(self.setup_progress(&job.lock().unwrap_or_else(PoisonError::into_inner)));
        } else if let Some(done) = &s.done {
            rows.extend(self.setup_done(done));
        } else {
            let go = s.ready().then(|| k(SetupMsg::Go));
            rows.push(inset(
                row![primary("set up", go), action_sm("not now", Some(k(SetupMsg::Close)), TEXT_SM)].spacing(10).align_y(Alignment::Center),
            ));
        }
        rows.extend(self.setup_remove_rows());
        Column::with_children(rows).spacing(sp::ROW_GAP).padding(Padding { top: 6.0, ..Padding::ZERO }).into()
    }

    /// The work under way: its step, how far it is, and the ways out of it.
    fn setup_progress(&self, job: &Job) -> Vec<Element<'static, Message>> {
        let s = &self.setup;
        let k = |m: SetupMsg| Some(Message::Setup(m));
        let (m, now) = (&job.meter, self.setup_now());
        let mut rows: Vec<Element<'static, Message>> = Vec::new();
        let step = if s.stopping { "stopping, and removing what is half made" } else { job.step };
        let mut line = row![text(step).type_size(TEXT_SM).color(theme::text())].spacing(10).align_y(Alignment::Center);
        if m.total.files > 0 {
            line = line.push(space().width(Length::Fill)).push(small(format!(
                "{} of {} · {} of {} files",
                if m.done.bytes == 0 { "0 mb".into() } else { setup::mb(m.done.bytes) },
                setup::mb(m.total.bytes),
                m.done.files,
                m.total.files
            )));
        }
        rows.push(inset(line));
        rows.push(inset(bar(m.fraction())));
        if s.stopping {
            return rows;
        }
        let stalled = m.stalled(now);
        if let Some(secs) = stalled {
            rows.push(note(format!("stalled: nothing was written for {secs} seconds. the drive may be busy, or gone.")));
        } else if let Some(left) = m.slow(now) {
            rows.push(note(format!("this drive is slow: {} left", copying::about(left))));
        }
        let mut ways = row![].spacing(10).align_y(Alignment::Center);
        if s.quit == Quit::Asked {
            rows.push(inset(text("quit while it is copying? the copy stops and what is half made is removed.").type_size(TEXT_SM).color(theme::text())));
            ways = ways.push(primary("stop and quit", k(SetupMsg::QuitYes))).push(action_sm("keep copying", k(SetupMsg::QuitNo), TEXT_SM));
        } else {
            if stalled.is_some() {
                ways = ways.push(action_sm("keep waiting", k(SetupMsg::WaitOn), TEXT_SM));
            }
            ways = ways.push(action_sm("cancel", k(SetupMsg::Cancel), TEXT_SM));
        }
        rows.push(inset(ways));
        rows
    }

    fn setup_done(&self, done: &Finished) -> Vec<Element<'_, Message>> {
        let k = |m: SetupMsg| Message::Setup(m);
        let mut rows: Vec<Element<'_, Message>> = Vec::new();
        let kept = if done.made.is_empty() { "nothing was left there." } else { "left there:" };
        let head = match (&done.error, &done.at) {
            (Some(e), _) if e == CANCELLED => format!("cancelled. {kept}"),
            (Some(e), _) => format!("stopped while {e}"),
            (None, _) if done.made.is_empty() => "done: nothing needed making.".into(),
            (None, Some(at)) => format!("done: {}", self.shown(at)),
            (None, None) => "done. made:".into(),
        };
        rows.push(inset(text(head).type_size(TEXT_SM).color(theme::text())));
        if done.error.as_ref().is_some_and(|e| e != CANCELLED) {
            rows.push(note(kept));
        }
        for m in &done.made {
            let what = match m.what {
                What::Program => "program",
                What::Folder => "folder",
                What::Shortcut => "shortcut",
                What::Pointer => "data folder pointer",
                What::Data => "data folder",
                What::MovedAside => "moved aside, kept",
                What::Plugin => "plugin",
            };
            rows.push(note(format!("{what} · {}", self.shown(&m.path))));
        }
        rows.extend(done.cleared.iter().map(|p| note(format!("removed, left half made before · {}", self.shown(p)))));
        rows.extend(done.left.iter().map(|p| note(format!("half made, could not be removed · {}", self.shown(p)))));
        if let Some(n) = &done.note {
            rows.push(note(n.clone()));
        }
        let open = done.program.as_ref().filter(|_| done.error.is_none()).map(|_| k(SetupMsg::Launch));
        let mut buttons = row![].spacing(10);
        if open.is_some() {
            buttons = buttons.push(primary("open the installed copy", open));
        }
        if done.error.is_some() {
            buttons = buttons.push(primary("try again", self.setup.ready().then(|| k(SetupMsg::Go))));
        }
        buttons = buttons.push(action_sm("close", Some(k(SetupMsg::Close)), TEXT_SM));
        rows.push(inset(buttons));
        if done.program.is_some() && done.error.is_none() && cfg!(target_os = "macos") {
            rows.push(note("opening it quits this one. macos may ask you to confirm opening a copied app."));
        }
        rows
    }

    fn setup_remove_rows(&self) -> Vec<Element<'_, Message>> {
        let s = &self.setup;
        let k = |m: SetupMsg| Message::Setup(m);
        let installed = s.remembered.as_ref().map(Remembered::local_made).unwrap_or_default();
        if installed.is_empty() {
            return Vec::new();
        }
        let mut rows: Vec<Element<'_, Message>> = vec![space().height(6).into()];
        match &s.removing {
            Some(items) => {
                rows.push(inset(text("remove local install deletes:").type_size(TEXT_SM).color(theme::text())));
                rows.extend(items.iter().map(|m| note(self.shown(&m.path))));
                rows.push(note("your projects and settings stay where they are."));
                rows.push(inset(
                    row![primary("remove", Some(k(SetupMsg::RemoveYes))), action_sm("cancel", Some(k(SetupMsg::Back)), TEXT_SM)].spacing(10),
                ));
            }
            None => rows.push(inset(action_sm("remove local install…", (!s.running()).then(|| k(SetupMsg::Remove)), TEXT_SM))),
        }
        rows
    }
}

/// The work on the setup thread: each part's plan run, what it made recorded beside the
/// remembered choice.
fn work(req: &Request, places: &Places, aside: bool, w: &Watch) -> Finished {
    let sys = places.system_root.as_deref();
    let mut done = Finished::default();
    let mut r = sys.and_then(Remembered::read).unwrap_or_default();
    let when = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    let planned = setup::plans(req, places);
    let failed = planned.as_ref().err().cloned();
    let parts = planned.unwrap_or_default();
    // Looked at again just before: it may have changed since the choices were.
    let why = parts.iter().flat_map(|(_, p)| setup::problems(p, places)).next();
    if let Some(e) = failed.or(why) {
        done.error = Some(format!("looking at what is there: {e}"));
        return done;
    }
    if !aside {
        done.in_way = parts.iter().flat_map(|(_, p)| setup::conflicts(p)).collect();
        if !done.in_way.is_empty() {
            return done;
        }
    }
    (w.tell)(Told::Total(parts.iter().fold(Size::default(), |n, (_, p)| n.plus(setup::need(p).size))));
    for (kind, plan) in parts {
        let program = plan.program.clone();
        let out = setup::run(&plan, places.os, sys, aside, w);
        // (Its plugins are the local install's: removed with it.)
        let recorded = if kind == setup::PLUGINS { "local" } else { kind };
        if kind != "here" && !out.made.is_empty() {
            r.installs.push(Install { kind: recorded.into(), when: when.clone(), made: out.made.clone() });
        }
        done.at = match &req.portable {
            Some(pt) if kind == "portable" => Some(pt.at.join(setup::APP_DIR)),
            _ if kind == setup::PLUGINS => done.at.take(),
            _ => program.clone(),
        };
        done.program = done.program.or(program);
        done.made.extend(out.made);
        done.cleared.extend(out.cleared);
        done.left.extend(out.left);
        if out.error.is_some() {
            done.error = out.error;
            break;
        }
    }
    // Stopped or failed with nothing made: nothing was chosen.
    if done.error.is_some() && done.made.is_empty() {
        return done;
    }
    r.choice = req.chosen();
    r.data = match (&req.local, &req.here) {
        (Some(l), _) => Some(l.data.clone()).filter(|d| Some(d.as_path()) != sys),
        (None, Here::Other(d)) if req.portable.is_none() => Some(d.clone()),
        (None, Here::ThisFolder) if req.portable.is_none() => places.beside().map(|b| b.join(crate::portable::DIR)),
        _ => None,
    };
    if let Some(s) = sys
        && let Err(e) = r.write(s)
    {
        done.error = done.error.or(Some(format!("noting the choice: {e}")));
    }
    if done.error.is_some() {
        return done;
    }
    if req.chosen() == Chosen::RunHere {
        done.note = Some("tangents keeps its files there from the next start.".into());
    } else if req.local.as_ref().is_some_and(|l| Some(l.data.as_path()) != sys) {
        done.note = Some("the installed copy keeps its files in the chosen folder from its first start.".into());
    }
    done
}

/// " · N free", when known.
fn free_words(free: Option<u64>) -> String {
    free.map(|f| format!(" · {} free", setup::mb(f))).unwrap_or_default()
}

/// A thin line, filled as far as `done` (0 … 1).
fn bar(done: f32) -> Element<'static, Message> {
    let part = |share: f32, c: iced::Color| {
        container(space()).width(Length::FillPortion(((share * 1000.0).round() as u16).max(1))).height(2).style(theme::hairline(c))
    };
    row![part(done, theme::accent()), part(1.0 - done, theme::line_strong())].width(Length::Fill).into()
}

/// Where the program ends up in folder `at`.
fn program_path(os: Os, at: &Path) -> PathBuf {
    match os {
        Os::Mac => at.join("tangents.app"),
        Os::Windows => at.join(setup::APP_DIR).join("tangents.exe"),
        Os::Other => at.join(setup::APP_DIR).join("tangents"),
    }
}

/// A choice's card: its LED, its name and a line about it (the whole head is the toggle; greyed,
/// no press, when it cannot be done here), its options under them while it has any. Lit in the
/// accent while chosen.
fn card<'a>(name: &'static str, about: &'static str, on: bool, press: Option<Message>, rows: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let enabled = press.is_some();
    let dimmed = |c: iced::Color| if enabled { c } else { theme::fade(c, crate::ui::controls::DISABLED) };
    let words = column![
        text(name).type_size(TITLE).font(theme::name()).color(dimmed(if on { theme::text() } else { theme::text_dim() })),
        text(about).type_size(TEXT_SM).color(dimmed(theme::text_faint())),
    ]
    .spacing(2);
    let line = row![crate::ui::controls::led(on, theme::accent(), enabled), words].spacing(12).align_y(Alignment::Center);
    let head = button(line).padding([6.0, sp::INSET]).width(Length::Fill).style(crate::ui::controls::toggle_style(false)).on_press_maybe(press);
    let mut all = column![head].spacing(sp::ROW_GAP + 2.0);
    if !rows.is_empty() {
        all = all.push(Column::with_children(rows).spacing(sp::ROW_GAP).padding(Padding { bottom: 4.0, ..Padding::ZERO }));
    }
    container(all).padding(CARD_PAD).width(Length::Fill).style(if on { theme::card_lit } else { theme::card }).into()
}

/// A plugin format's line: its toggle in the label column, where it goes, and "change…"
/// (greyed without a press: this copy carries none).
fn plugin_row<'a>(label: &'static str, on: bool, path: String, toggle: Option<Message>, change: Option<Message>) -> Element<'a, Message> {
    let enabled = toggle.is_some();
    let ink = if !enabled {
        theme::fade(theme::text_dim(), crate::ui::controls::DISABLED)
    } else if on {
        theme::text()
    } else {
        theme::text_dim()
    };
    let line =
        row![crate::ui::controls::led(on, theme::accent(), enabled), text(label).type_size(TEXT_MD).color(ink)].spacing(8).align_y(Alignment::Center);
    let led = button(line).padding([4.0, sp::INSET]).width(sp::LABEL_W).style(crate::ui::controls::toggle_style(on)).on_press_maybe(toggle);
    let place = text(path).type_size(TEXT_SM).color(if on && enabled { theme::text() } else { theme::text_faint() }).width(Length::Fill);
    container(row![led, place, action_sm("change…", change, TEXT_SM)].spacing(sp::COL_GAP).align_y(Alignment::Center))
        .padding(Padding { right: sp::INSET, ..Padding::ZERO })
        .into()
}

/// A path and its "change…".
fn path_row<'a>(label: &'static str, path: String, change: Message) -> Element<'a, Message> {
    sp::setting(
        label,
        row![text(path).type_size(TEXT_SM).color(theme::text()).width(Length::Fill), action_sm("change…", Some(change), TEXT_SM)]
            .spacing(10)
            .align_y(Alignment::Center),
    )
}

fn small<'a>(words: impl Into<String>) -> Element<'a, Message> {
    text(words.into()).type_size(TEXT_SM).color(theme::text_faint()).into()
}

/// A line that cannot be chosen: greyed words.
fn dim_line<'a>(words: impl Into<String>) -> Element<'a, Message> {
    let ink = theme::fade(theme::text_dim(), crate::ui::controls::DISABLED);
    let line = row![crate::ui::controls::led(false, theme::accent(), false), text(words.into()).type_size(TEXT_MD).color(ink)]
        .spacing(8)
        .align_y(Alignment::Center);
    container(line).padding([4.0, sp::INSET]).into()
}

/// One indent in.
fn sub<'a>(e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(e).padding(Padding { left: sp::INDENT, ..Padding::ZERO }).into()
}

/// Why a choice cannot be done here.
fn reasons<'a>(why: &[String]) -> Vec<Element<'a, Message>> {
    why.iter().map(|w| note(format!("unavailable: {w}"))).collect()
}

// ---- the look-only instance -------------------------------------------------------------------

fn look_plenty(_: &Path) -> Option<u64> {
    Some(412 * 1024 * 1_048_576)
}

fn look_little(_: &Path) -> Option<u64> {
    Some(4 * 1_048_576)
}

/// Made-up places in the look-only instance's own folder: an applications folder, a home, a
/// drive called stick, and the app (a few files, its plugins among them) in downloads. Shown as if at `/`.
fn look_places() -> Places {
    let Some(base) = crate::isolation::root().map(|r| r.join("setup-look")) else { return Places::nowhere() };
    let home = base.join("Users/you");
    let app = base.join("Users/you/Downloads/tangents.app/Contents/MacOS/tangents");
    for d in
        [base.join("Applications"), base.join("Volumes/stick"), home.join("Library/Application Support/tangents/projects/a"), home.join("Desktop")]
    {
        let _ = std::fs::create_dir_all(d);
    }
    if let Some(dir) = app.parent() {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(&app, vec![0u8; 180 * 1024]);
    }
    // (The plugins it carries: a file each will do.)
    let carried = base.join("Users/you/Downloads/tangents.app/Contents/Resources").join(plugins::DIR);
    let _ = std::fs::create_dir_all(&carried);
    for f in Format::ALL {
        let _ = std::fs::write(carried.join(f.file()), [0u8; 16]);
    }
    let h = home.display().to_string();
    let env = move |k: &str| (k == "HOME" || k == "USERPROFILE").then(|| h.clone());
    let mut p = Places::for_os(Os::Mac, env, Some(app));
    p.programs = vec![base.join("Applications"), home.join("Applications")];
    p.volume_roots = vec![base.join("Volumes")];
    p.free = look_plenty;
    p.shown_root = Some(base);
    p
}

/// The look steps (`msg=setup`, `setup:first`, `setup:<local|local-bare|portable|both|here-folder|
/// here-other|none|progress|slow|stalled|quit|failed|confirm|done|remove>`): the screen on the made-up places.
pub fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    let what = if name == "setup" { "" } else { name.strip_prefix("setup:")? };
    let places = look_places();
    let data = places.system_root.clone();
    app.setup_open(places, data, what == "first", true);
    let s = &mut app.setup;
    let base = s.places.as_ref().and_then(|p| p.shown_root.clone()).unwrap_or_default();
    match what {
        "" | "first" => {}
        "local" => s.local = true,
        "local-bare" => {
            // A copy of the app without its plugins.
            s.local = true;
            for k in &mut s.plugins {
                (k.on, k.have) = (false, false);
            }
        }
        "portable" => (s.portable, s.copy_data) = (true, true),
        "both" => (s.local, s.portable) = (true, true),
        "here-folder" => s.here = Here::ThisFolder,
        "here-other" => s.here = Here::Other(base.join("Users/you/Music/tangents")),
        "none" => {
            // No drive, too little space for the app.
            if let Some(p) = s.places.as_mut() {
                p.free = look_little;
                p.volume_roots.clear();
            }
            s.drives.clear();
            s.at = None;
            (s.local, s.portable) = (true, true);
        }
        "progress" | "stalled" | "quit" => {
            s.portable = true;
            look_job(s, what);
        }
        "slow" => {
            s.portable = true;
            if let Some(p) = s.places.as_mut() {
                p.fs = |_| Some(copying::Fs::Fat32);
            }
        }
        "failed" => {
            s.portable = true;
            let file = base.join("Users/you/Downloads/tangents.app/Contents/Resources/samples/piano/c4.flac");
            let error = Some(format!("copying the app: {}: no space left on device", s.places.as_ref().map(|p| p.shown(&file)).unwrap_or_default()));
            let cleared = vec![base.join("Volumes/stick/tangents/.tangents.app.tangents-partial-4711")];
            s.done = Some(Finished { error, cleared, ..Finished::default() });
        }
        "confirm" => {
            s.local = true;
            s.confirm = vec![base.join("Applications/tangents.app")];
        }
        "done" | "remove" => look_done(s, &base, what == "remove"),
        _ => return Some(false),
    }
    s.refresh();
    Some(true)
}

/// A made-up copy under way, on a slow drive.
fn look_job(s: &mut SetupState, what: &str) {
    let ago = |secs| Instant::now().checked_sub(std::time::Duration::from_secs(secs)).unwrap_or_else(Instant::now);
    let mut job = Job::new(ago(240));
    job.told(Told::Total(Size { bytes: 159 << 20, files: 2104 }), ago(240));
    job.told(Told::Step("copying the app", true), ago(240));
    job.told(Told::Done(Size { bytes: 61 << 20, files: 812 }), ago(if what == "stalled" { 42 } else { 0 }));
    s.quit = if what == "quit" { Quit::Asked } else { Quit::No };
    s.job = Some(Arc::new(Mutex::new(job)));
}

fn look_done(s: &mut SetupState, base: &Path, removing: bool) {
    s.local = true;
    s.portable = true;
    let made = vec![
        Made { path: base.join("Applications/tangents.app"), what: What::Program },
        Made { path: base.join("Volumes/stick/tangents"), what: What::Folder },
        Made { path: base.join("Volumes/stick/tangents/tangents.app"), what: What::Program },
        Made { path: base.join("Volumes/stick/tangents/tangents-data"), what: What::Data },
    ];
    let local = Install { kind: "local".into(), when: "2026-12-21 15:30".into(), made: made[..1].to_vec() };
    s.remembered = Some(Remembered { choice: Chosen::LocalAndPortable, data: None, installs: vec![local] });
    if removing {
        s.removing = s.remembered.as_ref().map(Remembered::local_made);
    } else {
        s.done = Some(Finished { made, program: Some(base.join("Applications/tangents.app")), at: Some(base.join("Volumes/stick/tangents")), ..Finished::default() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tempdir::TempDir;

    fn plenty(_: &Path) -> Option<u64> {
        Some(1 << 40)
    }

    /// Places all inside `base` (Linux layout, so every step can run here).
    fn places(base: &Path) -> Places {
        let b = base.display().to_string();
        let env = move |k: &str| match k {
            "HOME" => Some(format!("{b}/home")),
            "USER" => Some("u".into()),
            _ => None,
        };
        let mut p = Places::for_os(Os::Other, env, Some(base.join("dl/tangents")));
        p.volume_roots = vec![base.join("media")];
        p.free = plenty;
        p.fs = |_| None;
        p
    }

    fn app() -> Tangents {
        let (studio, projects, _) = super::super::Projects::boot(None);
        let mut a = Tangents::with(studio, projects);
        a.dialogs = false;
        a
    }

    fn wait(a: &mut Tangents) {
        for _ in 0..500 {
            a.setup_tick();
            if a.setup.job.is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("setup did not finish");
    }

    fn files(dir: &Path) -> usize {
        std::fs::read_dir(dir).map(|es| es.flatten().map(|e| if e.path().is_dir() { 1 + files(&e.path()) } else { 1 }).sum()).unwrap_or(0)
    }

    #[test]
    fn the_look_only_instance_is_inert() {
        let dir = TempDir::new("tangents-setup-inert");
        std::fs::create_dir_all(dir.join("dl")).unwrap();
        std::fs::write(dir.join("dl/tangents"), "exe").unwrap();
        std::fs::create_dir_all(dir.join("media/stick")).unwrap();
        let before = files(&dir);
        let mut a = app();
        a.setup_open(places(&dir), None, true, true);
        for m in [
            SetupMsg::Local,
            SetupMsg::Portable,
            SetupMsg::Go,
            SetupMsg::Aside,
            SetupMsg::Launch,
            SetupMsg::Pick(Pick::Other),
            SetupMsg::Remove,
            SetupMsg::RemoveYes,
        ] {
            let _ = a.update(Message::Setup(m));
        }
        assert!(a.setup.job.is_none() && a.setup.done.is_none());
        let _ = a.update(Message::Setup(SetupMsg::Close));
        assert!(!a.setup.open);
        assert_eq!(files(&dir), before, "nothing made, nothing remembered");
        // The tests' own places are nowhere: nothing to install from.
        assert!(Places::this().exe.is_none());
    }

    #[test]
    fn a_first_start_closed_runs_from_here_remembered() {
        let dir = TempDir::new("tangents-setup-close");
        let mut a = app();
        let p = places(&dir);
        let sys = p.system_root.clone().unwrap();
        a.setup_open(p, None, true, false);
        assert!(a.setup.open && a.setup.first);
        assert!(!a.setup.local && !a.setup.portable, "just run from here, until something is ticked");
        let _ = a.update(Message::Setup(SetupMsg::Close));
        assert_eq!(Remembered::read(&sys), Some(Remembered::default()));
        assert!(!setup::needs_setup(Some(&sys), false));
        // Escape closes it too, and it takes every other key.
        a.setup_open(places(&dir), None, false, false);
        assert!(a.setup.open);
    }

    #[test]
    fn a_local_install_from_the_screen_then_removed() {
        let dir = TempDir::new("tangents-setup-screen");
        std::fs::create_dir_all(dir.join("dl")).unwrap();
        std::fs::write(dir.join("dl/tangents"), "exe").unwrap();
        let mut a = app();
        let p = places(&dir);
        let sys = p.system_root.clone().unwrap();
        a.setup_open(p, None, false, false);
        let _ = a.update(Message::Setup(SetupMsg::Local));
        assert!(a.setup.why_local.is_empty(), "{:?}", a.setup.why_local);
        assert!(a.setup.ready());
        let _ = a.update(Message::Setup(SetupMsg::Go));
        wait(&mut a);
        let done = a.setup.done.clone().unwrap();
        assert_eq!(done.error, None);
        let prog = dir.join("home/.local/opt/tangents/tangents");
        assert_eq!(done.program.as_deref(), Some(prog.as_path()));
        assert!(prog.exists() && dir.join("home/.local/share/applications/tangents.desktop").exists());
        let r = Remembered::read(&sys).unwrap();
        assert_eq!((r.choice, r.installs.len()), (Chosen::Local, 1));
        // Again: the same things there, nothing in the way, nothing new.
        let _ = a.update(Message::Setup(SetupMsg::Go));
        assert!(a.setup.confirm.is_empty());
        wait(&mut a);
        // Remove: listed first, then only those go; the data folder stays.
        let _ = a.update(Message::Setup(SetupMsg::Remove));
        let listed = a.setup.removing.clone().unwrap();
        assert!(listed.iter().any(|m| m.path == prog));
        let _ = a.update(Message::Setup(SetupMsg::RemoveYes));
        assert!(!prog.exists() && !dir.join("home/.local/share/applications/tangents.desktop").exists());
        assert!(sys.exists(), "the data folder stays");
        assert!(Remembered::read(&sys).unwrap().local_made().is_empty());
    }

    /// A copy of the app that carries plugins offers them with a local install, ticked, each in
    /// its system folder; an unticked format is not placed, a folder that cannot be written to
    /// holds "set up" back, and removing the install takes the plugins along.
    #[test]
    fn a_local_install_places_the_plugins_ticked() {
        let dir = TempDir::new("tangents-setup-screen-plugins");
        for f in [
            "dl/tangents/bin/tangents",
            "dl/tangents/Resources/plugins/tangents.clap",
            "dl/tangents/Resources/plugins/tangents.vst3/Contents/tangents.so",
        ] {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let mut a = app();
        let mut p = places(&dir);
        p.exe = Some(dir.join("dl/tangents/bin/tangents"));
        a.setup_open(p, None, false, false);
        let picks: Vec<(Format, bool)> = a.setup.plugins.iter().map(|k| (k.format, k.on)).collect();
        assert_eq!(picks, [(Format::Clap, true), (Format::Vst3, true)]);
        assert!(a.setup.request().plugins.is_empty(), "none without a local install");
        let _ = a.update(Message::Setup(SetupMsg::Local));
        let _ = a.update(Message::Setup(SetupMsg::Plugin(Format::Vst3)));
        // Somewhere that cannot be written to: said, and nothing goes.
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::create_dir_all(dir.join("closed")).unwrap();
        std::fs::set_permissions(dir.join("closed"), std::fs::Permissions::from_mode(0o555)).unwrap();
        let _ = a.update(Message::Setup(SetupMsg::Picked(Pick::Plugin(Format::Clap), Some(dir.join("closed")))));
        let (why, ready, local) = (a.setup.why_plugins.clone(), a.setup.ready(), a.setup.why_local.clone());
        std::fs::set_permissions(dir.join("closed"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!why.is_empty() && !ready, "{why:?}");
        assert!(local.is_empty(), "the install itself is not greyed for it");
        let own = dir.join("my plugins");
        let _ = a.update(Message::Setup(SetupMsg::Picked(Pick::Plugin(Format::Clap), Some(own.clone()))));
        assert!(a.setup.ready(), "{:?}", a.setup.why_plugins);
        let _ = a.update(Message::Setup(SetupMsg::Go));
        wait(&mut a);
        let done = a.setup.done.clone().unwrap();
        assert_eq!(done.error, None);
        assert_eq!(done.program, Some(dir.join("home/.local/opt/tangents/bin/tangents")), "the program is still the one to open");
        assert!(own.join("tangents.clap").exists() && !dir.join("home/.vst3").exists(), "the ticked format only, where chosen");
        let _ = a.update(Message::Setup(SetupMsg::Remove));
        assert!(a.setup.removing.clone().unwrap().iter().any(|m| m.path == own.join("tangents.clap")), "listed before it goes");
        let _ = a.update(Message::Setup(SetupMsg::RemoveYes));
        assert!(!own.join("tangents.clap").exists());
    }

    #[test]
    fn something_in_the_way_waits_for_the_say_so() {
        let dir = TempDir::new("tangents-setup-confirm");
        std::fs::create_dir_all(dir.join("dl")).unwrap();
        std::fs::write(dir.join("dl/tangents"), "exe").unwrap();
        let theirs = dir.join("home/.local/opt/tangents/tangents");
        std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
        std::fs::write(&theirs, "another tangents").unwrap();
        let mut a = app();
        a.setup_open(places(&dir), None, false, false);
        let _ = a.update(Message::Setup(SetupMsg::Local));
        let _ = a.update(Message::Setup(SetupMsg::Go));
        wait(&mut a);
        assert_eq!(a.setup.confirm, std::slice::from_ref(&theirs));
        assert!(a.setup.job.is_none());
        let _ = a.update(Message::Setup(SetupMsg::Back));
        assert!(a.setup.confirm.is_empty());
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "another tangents");
        let _ = a.update(Message::Setup(SetupMsg::Go));
        wait(&mut a);
        let _ = a.update(Message::Setup(SetupMsg::Aside));
        wait(&mut a);
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "exe");
        let aside = a.setup.done.as_ref().unwrap().made.iter().find(|m| m.what == What::MovedAside).cloned().unwrap();
        assert_eq!(std::fs::read_to_string(aside.path).unwrap(), "another tangents");
    }

    /// Closing the app during a copy asks; then the copy is stopped, and the app closes once it
    /// has.
    #[test]
    fn quitting_during_a_copy_asks_then_stops_it() {
        let dir = TempDir::new("tangents-setup-quit");
        let mut a = app();
        a.setup_open(places(&dir), None, false, false);
        assert!(!a.setup_holds_quit(), "nothing under way");
        let job = Arc::new(Mutex::new(Job::new(Instant::now())));
        a.setup.job = Some(Arc::clone(&job));
        let _ = a.update(Message::CloseRequested);
        assert_eq!((a.setup.quit, a.setup.stopping), (Quit::Asked, false));
        let _ = a.update(Message::Setup(SetupMsg::QuitNo));
        assert_eq!(a.setup.quit, Quit::No);
        let _ = a.update(Message::CloseRequested);
        let _ = a.update(Message::Setup(SetupMsg::QuitYes));
        assert!(job.lock().unwrap().stop.load(Ordering::Relaxed) && a.setup.stopping);
        assert!(!a.setup_tick(), "not before it has stopped");
        job.lock().unwrap().done = Some(Finished { error: Some(CANCELLED.into()), ..Finished::default() });
        assert!(a.setup_tick(), "then it quits");
        assert!(a.setup.job.is_none() && a.busy_reasons().iter().all(|r| *r != "setup"));
    }

    /// A failure leaves the choices as they were and can be tried again; nothing made, nothing
    /// is remembered as chosen.
    #[test]
    fn a_failed_copy_can_be_tried_again() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = TempDir::new("tangents-setup-retry");
        std::fs::create_dir_all(dir.join("dl")).unwrap();
        std::fs::create_dir_all(dir.join("media/stick")).unwrap();
        let exe = dir.join("dl/tangents");
        std::fs::write(&exe, "exe").unwrap();
        let mode = |m| std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o000);
        let mut a = app();
        let p = places(&dir);
        let sys = p.system_root.clone().unwrap();
        a.setup_open(p, None, false, false);
        let _ = a.update(Message::Setup(SetupMsg::Portable));
        let _ = a.update(Message::Setup(SetupMsg::Go));
        wait(&mut a);
        let done = a.setup.done.clone().unwrap();
        let e = done.error.unwrap();
        assert!(e.starts_with("copying the app: ") && e.contains(&exe.display().to_string()), "{e}");
        assert!(done.made.is_empty() && !dir.join("media/stick/tangents").exists());
        assert_eq!(Remembered::read(&sys), None);
        assert!(a.setup.ready());
        mode(0o755);
        let _ = a.update(Message::Setup(SetupMsg::Go));
        wait(&mut a);
        let done = a.setup.done.clone().unwrap();
        assert_eq!((done.error, done.at), (None, Some(dir.join("media/stick/tangents"))));
    }

    #[test]
    fn unavailable_choices_are_greyed_with_why() {
        let dir = TempDir::new("tangents-setup-grey");
        let mut a = app();
        a.setup_open(places(&dir), None, false, false);
        assert!(a.setup.drives.is_empty());
        assert!(!a.setup.why_local.is_empty(), "no program to copy: {:?}", a.setup.why_local);
        let _ = a.update(Message::Setup(SetupMsg::Local));
        assert!(!a.setup.local, "a greyed choice cannot be ticked");
        let _ = a.update(Message::Setup(SetupMsg::Portable));
        assert!(!a.setup.ready(), "no drive chosen");
        assert!(a.view.popup.is_none());
    }
}
