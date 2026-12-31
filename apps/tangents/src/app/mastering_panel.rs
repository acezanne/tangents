//! The mastering panel at the right of a mixdown's page: the mixdown's own mastering chain (see
//! `model::sessions::Mastering`), its effects in order with their controls, added, removed,
//! dragged and switched as on main's fx list. The file is played through it, and exported through
//! it (`session_export`); it is kept with the mixdown and never touches the project's.
//!
//! **A document of its own.** The chain is main's of a small studio with nothing else, which
//! stands in for the project's while the panel's controls are built and while their messages are
//! handled (see `scoped`, as the piano room's does): the inspector's own rows and bound controls
//! work on it unchanged, whatever the effects are. Its player holds the instances, the plug-ins'
//! windows and the meters; it has no output of its own: the thread that reads the file runs it
//! (`soundcraft_playback::Driver::feed`), and what comes out is heard on the project's output.
//!
//! What has no place here is inert, as in the piano room: automation, the hotspots' flame, a
//! gamepad's mapping, the effects' menu.
//!
//! A contraption popped out of one floats over the page ([`Tangents::master_float`]); a knock on it
//! is heard while the mixdown plays, as its other effects are.
//!
//! A mixdown recorded before there was a mastering preview has none of this: its mastering is in
//! the file.

use super::contraption::Whose;
use super::scoped::{Scope, Scoped};
use super::session_page::Page;
use super::sessions::SessMsg;
use super::{Message, Tangents};
use crate::model::mix::Channel;
use crate::model::sessions::{self as ss, Mastering, SessionMeta};
use crate::studio::Studio;
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::caption;
use crate::ui::theme::{self, CAPTION, Typeset as _};
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Element, Length, Padding, Task};
use serde_json::json;
use soundcraft_engine::Engine;
use soundcraft_engine::model::{ChannelFormat, Insert, Session, TrackId, TrackKind};
use soundcraft_playback::mastered::Through;
use soundcraft_playback::{Driver, Player};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Quiet time after the last change before the chain is written.
const SAVE_AFTER: Duration = Duration::from_millis(800);
/// The panel's width, open, and its controls' (as wide as an inspector's); folded.
const PANEL_W: f32 = 344.0;
pub(super) const CONTROLS_W: f32 = PANEL_W;
const FOLDED_W: f32 = 34.0;
/// A window narrower than this has it folded at first.
const FOLD_UNDER: f32 = 1200.0;

/// A mixdown's chain while its page is open: what runs its player, the revision the player has,
/// and since when a change waits to be written.
pub struct Doc {
    driver: Arc<Mutex<Driver>>,
    /// What the hand does to a contraption among its effects, on the way to its player.
    pub(super) audition: super::audition::Audition,
    rev: u64,
    changed: Option<Instant>,
}

/// The studio of a chain: main with `chain` as its mastering preview, and nothing else.
fn studio_of(meta: &SessionMeta, chain: &[Insert]) -> Result<Studio, String> {
    let rate = soundcraft_time::SampleRate::new(meta.rate).map_err(|e| e.to_string())?;
    let mut s = Session::new(meta.name.clone(), rate);
    s.edit.click = false;
    let main = s.add_track(TrackKind::Master, ChannelFormat::Stereo, None);
    if let Some(t) = s.track_mut(main) {
        t.name = "main".into();
        for (slot, ins) in t.mixer.inserts.iter_mut().zip(chain) {
            let mut ins = ins.clone();
            soundcraft_mix::mastering::mark(&mut ins, true);
            *slot = Some(ins);
        }
    }
    let mut engine = Engine::new(s);
    engine.execute("event.tempo", &json!({"bpm": meta.bpm, "at": 0})).map_err(|e| e.to_string())?;
    let mut studio = Studio::empty();
    studio.engine = engine;
    Ok(studio)
}

/// The slots of `ch`'s hosted effects.
fn hosted(s: &Studio, ch: Channel) -> Vec<(TrackId, usize)> {
    let Some(t) = s.channel_track(ch) else { return Vec::new() };
    s.effects(ch).into_iter().filter(|f| soundcraft_dsp::plugin_info(&f.plugin).is_none()).map(|f| (t, f.slot)).collect()
}

/// Main's mastering preview in `s`, each hosted effect at the state `player` holds.
fn mastering_of(s: &Studio, player: &Player) -> Vec<Insert> {
    let ch = Channel::Main;
    let slots: Vec<(TrackId, usize)> = hosted(s, ch).into_iter().filter(|(_, slot)| s.in_mastering(ch, *slot)).collect();
    let states = if slots.is_empty() { Vec::new() } else { player.capture_states_of(&slots) };
    let of = |slot: usize| {
        let mut ins = s.insert(ch, slot)?;
        if let Some((_, _, data)) = states.iter().find(|x| x.1 == slot) {
            ins.set_state_bytes(data);
        }
        Some(ins)
    };
    s.effects(ch).iter().filter(|f| s.in_mastering(ch, f.slot)).filter_map(|f| of(f.slot)).collect()
}

impl Tangents {
    /// Whether a mixdown's chain stands in for the project's document now.
    pub(super) fn page_scoped(&self) -> bool {
        self.page_doc() && self.room_scoped()
    }

    /// Whether the document beside the project's is a mixdown's chain (else the piano room's).
    pub(super) fn page_doc(&self) -> bool {
        self.sess.page.as_ref().is_some_and(|p| p.doc.is_some())
    }

    /// The project's mastering preview as it is now.
    pub(super) fn project_mastering(&self) -> Vec<Insert> {
        mastering_of(Scoped::main(&self.studio), Scoped::main(&self.player))
    }

    /// The open page's chain made ready (nothing for a mixdown with its mastering recorded in).
    pub(super) fn master_open(&mut self) {
        let Some((meta, m)) = self.sess.page.as_ref().and_then(|p| Some((p.meta.clone(), p.meta.mastering.clone()?))) else { return };
        // (The piano room sliding away has the place until then.)
        if Scoped::alt(&self.studio).is_some() {
            self.room_free();
        }
        let studio = match studio_of(&meta, &m.chain) {
            Ok(s) => s,
            Err(e) => {
                self.report(Err(e));
                return;
            }
        };
        let (player, driver) = Player::driven(studio.engine.session_arc());
        player.set_click(Some(false));
        player.set_live_targets(studio.live_targets());
        let audition = super::audition::Audition::new(&player, None);
        player.update_session(studio.engine.session_arc());
        let rev = studio.engine.revision;
        let file = crate::model::project::ProjectFile::new("mixdown".into(), crate::model::project::now());
        let mut projects = super::Projects::new(None, file, rev);
        projects.placeholder = true;
        Scoped::set_alt(&mut self.studio, Some(studio));
        Scoped::set_alt(&mut self.player, Some(player));
        Scoped::set_alt(&mut self.projects, Some(projects));
        Scoped::set_alt(&mut self.meters, Some(super::mixer::Meters::default()));
        Scoped::set_alt(&mut self.fx_seen, Some(None));
        let narrow = self.view.window_w > 0.0 && self.view.window_w < FOLD_UNDER;
        if let Some(p) = &mut self.sess.page {
            p.doc = Some(Doc { driver: Arc::new(Mutex::new(driver)), audition, rev, changed: None });
            p.folded = narrow;
        }
    }

    /// The page's chain let go of (`keep`: written first).
    pub(super) fn master_close(&mut self, keep: bool) {
        if !self.page_doc() {
            return;
        }
        self.con_leave(Whose::Page);
        if keep {
            self.master_save();
        }
        if let Some(v) = &mut self.sess.arr {
            v.listening = None;
        }
        if let Some(p) = Scoped::alt_mut(&mut self.player) {
            p.close_editors();
        }
        // The reader first, so the instances go here, on this thread.
        if let Some(p) = &mut self.sess.page {
            p.listening = None;
            p.doc = None;
        }
        Scoped::set_alt(&mut self.studio, None);
        Scoped::set_alt(&mut self.projects, None);
        Scoped::set_alt(&mut self.player, None);
        Scoped::set_alt(&mut self.meters, None);
        Scoped::set_alt(&mut self.fx_seen, None);
        self.view.fx_open.clear();
        self.view.tuners.clear();
    }

    /// What the page's file is heard through (none: as it is).
    pub(super) fn page_through(&self) -> Option<Through> {
        let p = self.sess.page.as_ref()?;
        let driver = Arc::clone(&p.doc.as_ref()?.driver);
        Some(p.meta.mastering.as_ref()?.through(driver))
    }

    /// The chain as it is now, into the page's description and its file.
    pub(super) fn master_save(&mut self) {
        let (Some(s), Some(player)) = (Scoped::alt(&self.studio), Scoped::alt(&self.player)) else { return };
        if !self.page_doc() {
            return;
        }
        let chain = mastering_of(s, player);
        let Some(p) = &mut self.sess.page else { return };
        if let Some(d) = &mut p.doc {
            d.changed = None;
        }
        let Some(m) = &mut p.meta.mastering else { return };
        if m.chain == chain {
            return;
        }
        m.chain = chain;
        let r = ss::write(&p.dir, &p.meta);
        self.report(r);
    }

    /// The project's mastering preview as it is now, in place of the page's chain.
    fn master_copy(&mut self) {
        let chain = self.project_mastering();
        let Some(p) = &mut self.sess.page else { return };
        let (playing, folded) = (p.listening.is_some(), p.folded);
        p.at = p.head();
        self.master_close(false);
        let Some(p) = &mut self.sess.page else { return };
        if let Some(m) = &mut p.meta.mastering {
            m.chain = chain;
        }
        let r = ss::write(&p.dir, &p.meta);
        self.report(r);
        self.master_open();
        if let Some(p) = &mut self.sess.page {
            p.folded = folded;
        }
        if playing {
            self.listen_toggle();
        }
    }

    /// Upkeep: the plug-ins' windows, the meters, the chain written once a change settles.
    pub(super) fn master_tick(&mut self, now: Instant) {
        if !self.page_doc() {
            return;
        }
        let listening =
            self.sess.page.as_ref().is_some_and(|p| p.listening.is_some()) || self.sess.arr.as_ref().is_some_and(|v| v.listening.is_some());
        if let Some(p) = Scoped::alt(&self.player) {
            let edited = !p.idle().is_empty() | !p.changed_states().is_empty();
            if let Some(d) = self.sess.page.as_mut().and_then(|p| p.doc.as_mut()) {
                if edited {
                    d.changed = Some(now);
                }
                // At rest nothing reads the file: what was sent to the player is taken here.
                if !listening {
                    d.driver.lock().unwrap_or_else(PoisonError::into_inner).render_into(&mut [0.0; 2]);
                }
            }
        }
        if let (Some(m), Some(p)) = (Scoped::alt_mut(&mut self.meters), Scoped::alt(&self.player)) {
            m.tick(p, now);
        }
        let settled = self.sess.page.as_ref().and_then(|p| p.doc.as_ref()).and_then(|d| d.changed);
        let gesture = Scoped::alt(&self.studio).is_some_and(|s| s.engine.merge_key().is_some()) || self.bind.held();
        if settled.is_some_and(|t| now.saturating_duration_since(t) >= SAVE_AFTER) && !gesture {
            self.master_save();
        }
    }

    pub(super) fn master_msg(&mut self, m: MasterMsg) -> Task<Message> {
        match m {
            MasterMsg::Fold => {
                if let Some(p) = &mut self.sess.page {
                    p.folded = !p.folded;
                }
            }
            MasterMsg::Copy => self.master_copy(),
            MasterMsg::Inner(m) => return self.master_inner(*m),
        }
        Task::none()
    }

    /// A message of the panel's effects (the inspector's own rows and controls), handled with the
    /// mixdown's document in place; what has no place here goes nowhere (see the module notes).
    fn master_inner(&mut self, m: Message) -> Task<Message> {
        use super::bind::BoundInput;
        use crate::ui::knob::{KnobEvent, KnobInput};
        if !self.page_doc() {
            return Task::none();
        }
        match m {
            Message::InRow(_, m) => return self.master_inner(*m),
            // Popups are the view's.
            Message::Toggle(_) | Message::Dismiss => return self.handle(m),
            Message::Hot(_) | Message::Ctx(_) | Message::PadMap(_) => return Task::none(),
            Message::Bound(ref e) if e.spot().is_some() || matches!(e.input, BoundInput::Knob(KnobInput::Lane)) => return Task::none(),
            Message::Knob(KnobEvent { input: KnobInput::Lane | KnobInput::Context(_), .. }) => return Task::none(),
            _ => {}
        }
        let last = self.last_rev;
        let task = {
            let _g = Scope::enter(&self.scope_on);
            self.handle(m)
        };
        if self.last_rev != last {
            // (Something read this document as the project's: the project is read again.)
            self.last_rev = Scoped::main(&self.studio).engine.revision.wrapping_add(1);
        }
        self.master_heard();
        task.map(inner)
    }

    /// The player has the document as it is now; a change is noted, to be written.
    fn master_heard(&mut self) {
        {
            // (Effects in another order keep their instances.)
            let _g = Scope::enter(&self.scope_on);
            self.follow_moved_inserts();
        }
        let (Some(s), Some(d)) = (Scoped::alt(&self.studio), self.sess.page.as_mut().and_then(|p| p.doc.as_mut())) else { return };
        if s.engine.revision == d.rev {
            return;
        }
        d.rev = s.engine.revision;
        d.changed = Some(Instant::now());
        if let Some(p) = Scoped::alt(&self.player) {
            p.update_session(s.engine.session_arc());
        }
    }

    /// The panel (nothing for a mixdown with its mastering recorded in).
    pub(super) fn master_panel<'a>(&'a self, p: &'a Page) -> Element<'a, Message> {
        if p.doc.is_none() {
            return space().width(0).height(0).into();
        }
        let send = |m: MasterMsg| Message::Sess(SessMsg::Master(m));
        let chevron = icon(if p.folded { Icon::ChevronLeft } else { Icon::ChevronRight }, 14.0, theme::text_dim());
        let fold = button(container(chevron).center(20)).padding(2).style(theme::icon_button(false)).on_press(send(MasterMsg::Fold));
        let tip = container(text(if p.folded { "show the mastering" } else { "fold" }).type_size(CAPTION)).padding([4, 8]).style(theme::popover);
        let fold = iced::widget::tooltip(fold, tip, iced::widget::tooltip::Position::Left).gap(4);
        let (width, body): (f32, Element<'_, Message>) = if p.folded {
            (FOLDED_W, container(fold).center_x(Length::Fill).padding(Padding { top: 10.0, ..Padding::ZERO }).into())
        } else {
            let head = row![caption("mastering"), space().width(Length::Fill), fold].align_y(Alignment::Center);
            let effects = {
                let _g = Scope::enter(&self.scope_on);
                self.effects().map(inner)
            };
            let words = text("this mixdown's own: the recording is played and exported through it").type_size(CAPTION).color(theme::text_faint());
            let copy = controls::action("copy from project", Some(send(MasterMsg::Copy)));
            let list = column![words, effects, copy].spacing(12).width(Length::Fill);
            let list = theme::scroll(container(list).padding(Padding { left: 14.0, right: super::panel::INSPECTOR_RIGHT, bottom: 14.0, top: 0.0 }))
                .height(Length::Fill);
            let head = container(head).padding(Padding { top: 10.0, left: 14.0, right: 7.0, bottom: 4.0 });
            (PANEL_W, column![head, list].into())
        };
        let panel = container(body).padding(1).width(width).height(Length::Fill).style(theme::panel);
        container(panel).padding(Padding { right: theme::OUTER, bottom: theme::OUTER, ..Padding::ZERO }).height(Length::Fill).into()
    }

    /// A contraption among the chain's effects floating over the page, its bar beside the panel.
    pub(super) fn master_float(&self) -> Option<Element<'_, Message>> {
        let page = self.sess.page.as_ref().filter(|p| p.doc.is_some())?;
        let panel = if page.folded { FOLDED_W } else { PANEL_W };
        let edges = [theme::OUTER, theme::TOOLBAR_TOP + theme::TOOLBAR_H, panel + 2.0 * theme::OUTER, theme::OUTER];
        let _g = Scope::enter(&self.scope_on);
        Some(self.con_float(edges, self.contraption.aura, theme::background())?.map(inner))
    }

    /// Whether the hosted effect in `slot` of `ch` could not be made (sound passes through it).
    pub(super) fn fx_absent(&self, ch: Channel, slot: usize) -> bool {
        self.studio.channel_track(ch).is_some_and(|t| self.player.absent(t, slot))
    }
}

impl Tangents {
    /// Screenshots: a mixdown's panel folded or open, or tg-plate added to it.
    pub(super) fn look_mastering(&mut self, name: &str) -> bool {
        let m = if name == "session-mastering-plate" {
            let id = soundcraft_dsp::plugins::plate::PLATE_ID;
            MasterMsg::Inner(Box::new(Message::Mix(super::mixer::MixMsg::AddMastering(id.into()))))
        } else {
            MasterMsg::Fold
        };
        let _ = self.update(Message::Sess(SessMsg::Master(m)));
        true
    }

    /// Screenshots: main inspected, an effect in its inserts and another in its mastering preview.
    pub(super) fn look_main_sections(&mut self) -> bool {
        use super::mixer::MixMsg;
        for m in [MixMsg::Tab(Channel::Main), MixMsg::AddFx("eq_1band".into()), MixMsg::AddMastering("trim".into())] {
            let _ = self.dispatch(Message::Mix(m));
        }
        self.view.fx_open.clear();
        self.studio.main_inserts() == 1
    }
}

/// The panel's messages.
#[derive(Debug, Clone)]
pub enum MasterMsg {
    /// Folded or open.
    Fold,
    /// The project's mastering preview in place of the chain.
    Copy,
    /// One of its effects' controls.
    Inner(Box<Message>),
}

fn inner(m: Message) -> Message {
    Message::Sess(SessMsg::Master(MasterMsg::Inner(Box::new(m))))
}

/// What a recording starting now keeps of its mastering, main's fader at `fader_db`.
pub(super) fn kept(fader_db: f32, chain: Vec<Insert>) -> Mastering {
    Mastering { chain, ..Mastering::new(fader_db) }
}

#[cfg(test)]
mod tests;
