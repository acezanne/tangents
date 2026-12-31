//! The room's own document: a studio and a project file of its own (one instrument channel and
//! its effects), with its own player, sitting beside the project's while the room has its sound
//! (see `scoped`). The panel's sound section shows the inspector's own controls on it: the
//! instrument switch, the instrument's rows, the channel's effects and its fader (and, over the
//! room, the contraption popped out of one: [`Tangents::room_float`]), built with the
//! switch on ([`Tangents::room_scope`]) and their messages handled with it on
//! ([`Tangents::room_inner`]), so they read and edit the room's document and never the project's.
//!
//! What the room has no place for is inert there: automation (the move menu, a lane shown,
//! auto-automate's lane), the hotspots' flame, the effects' menu, a gamepad's mapping, undo
//! (the room's keys play the piano).
//!
//! **Kept.** It is saved as a project is (the session and its tangents file) in the app's data
//! folder, `<data>/piano-room/`, apart from the projects (so never listed among them): a short
//! while after the last change, when the room's sound is let go, and when the app quits; read
//! back when the room opens. Without a data folder (tests, the look) nothing is written. A first
//! visit (or one that cannot be read) starts on tg-piano at its defaults, its hd samples on when
//! they are installed.

use super::sound::RoomSound;
use crate::app::scoped::{Scope, Scoped};
use crate::app::{Message, Tangents};
use crate::model::mix::Channel;
use crate::model::project::{META_FILE, ProjectFile, SESSION_FILE, Store};
use crate::studio::Studio;
use crate::ui::theme;
use iced::{Element, Task};
use soundcraft_dsp::plugins::piano::{HD_PARAM, PIANO_ID};
use soundcraft_engine::model::TrackId;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// The room's document's id (its tangents file names it).
pub(super) const ID: &str = "piano-room";
/// Quiet time after the last change before the room's document is written.
const SAVE_AFTER: Duration = Duration::from_millis(1500);
/// The inspector width the room's panel lays the inspector's controls out for at its default
/// column width (its content as wide as a 316 pt inspector's); a column resized wider or
/// narrower takes them with it (see `pane_w`).
pub const PANE_W: f32 = 316.0;

/// Where the room's document is kept in the data folder of `store`.
pub fn dir(store: &Store) -> PathBuf {
    store.data().join(ID)
}

/// The room's studio and file: as kept in `store`'s data folder, else new (tg-piano, hd on
/// when installed).
fn open(store: Option<&Store>) -> (Studio, ProjectFile) {
    let (mut studio, meta) = match store.map(read) {
        Some(Ok(doc)) => doc,
        _ => fresh(),
    };
    no_pattern(&mut studio);
    (studio, meta)
}

/// The room's document plays nothing of its own: the new project's kick on every beat (which a
/// document made before this was kept with) goes, else the metronome's transport plays it.
fn no_pattern(studio: &mut Studio) {
    let hits: Vec<_> = studio.drum_tracks().into_iter().map(|d| (d.track, studio.drum_hits_of(d.track))).filter(|(_, h)| !h.is_empty()).collect();
    if hits.is_empty() {
        return;
    }
    let _ = studio.action("no pattern", |s, k| hits.iter().try_for_each(|(t, h)| s.delete_drum_hits(k, *t, h)));
}

fn read(store: &Store) -> Result<(Studio, ProjectFile), String> {
    let d = dir(store);
    let session = d.join(SESSION_FILE);
    if !session.is_file() {
        return Err("none kept".into());
    }
    let text = std::fs::read_to_string(d.join(META_FILE)).map_err(|e| e.to_string())?;
    let meta: ProjectFile = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let studio = Studio::open(&session)?;
    crate::app::Projects::prepare(store, studio, meta)
}

fn fresh() -> (Studio, ProjectFile) {
    let mut studio = Studio::new().unwrap_or_else(|_| Studio::empty());
    let _ = studio.action("piano", |s, k| s.set_synth_instrument(k, PIANO_ID));
    if crate::piano_hd::available() {
        // The room plays the high-resolution samples when they are there.
        let _ = studio.action("hd", |s, k| s.set_param(k, HD_PARAM, 1.0));
    }
    (studio, ProjectFile::new(ID.into(), crate::model::project::now()))
}

impl Tangents {
    /// Whether the room's document stands in for the project's now (see `scoped`).
    pub(crate) fn room_scoped(&self) -> bool {
        self.scope_on.load(Ordering::Relaxed) && Scoped::alt(&self.studio).is_some()
    }

    /// The room's document in place until the guard goes (for its panel's controls).
    pub(in crate::app) fn room_scope(&self) -> Scope {
        Scope::enter(&self.scope_on)
    }

    /// `f` with the room's document in place (None: the room has none now).
    pub(super) fn in_room<R>(&mut self, f: impl FnOnce(&mut Tangents) -> R) -> Option<R> {
        Scoped::alt(&self.studio)?;
        let _g = Scope::enter(&self.scope_on);
        Some(f(self))
    }

    /// The inspector's width, as its controls are laid out (the room's panel's, in its scope).
    pub(in crate::app) fn pane_w(&self) -> f32 {
        if self.page_scoped() {
            crate::app::mastering_panel::CONTROLS_W
        } else if self.arr_scoped() {
            self.col_w()
        } else if self.room_scoped() {
            self.room_col() + PANE_W - super::place::COL_W
        } else {
            self.col_w()
        }
    }

    /// The room's floating layer: a contraption of its instrument's or an effect's (see
    /// `contraption`), its bar over the roll and beside the panel, on the side with more space.
    pub(super) fn room_float(&self) -> Element<'_, Message> {
        let _g = self.room_scope();
        let (win, panel) = (self.room_win(), self.room_panel_rect());
        let (before, after) = (panel.x, win.w - panel.x - panel.width);
        let (left, right) = if before >= after { (0.0, win.w - panel.x) } else { (panel.x + panel.width, 0.0) };
        let edges = [left + theme::OUTER, theme::TOOLBAR_TOP + theme::TOOLBAR_H, right + theme::OUTER, self.room.roll_h + theme::OUTER];
        match self.con_float(edges, self.contraption.aura, self.room_ground()) {
            Some(e) => e.map(|m| Message::Room(super::RoomMsg::Inner(Box::new(m)))),
            None => iced::widget::space().width(0).height(0).into(),
        }
    }

    /// The audition that reaches the studio in place: the room's in its scope, a mixdown's in its.
    pub(in crate::app) fn audition_now(&mut self) -> &mut crate::app::audition::Audition {
        let (page, room) = (self.page_scoped(), self.room_scoped());
        let beside = if page {
            self.sess.page.as_mut().and_then(|p| p.doc.as_mut()).map(|d| &mut d.audition)
        } else {
            self.room.sound.as_mut().filter(|_| room).map(|s| &mut s.audition)
        };
        beside.unwrap_or(&mut self.audition)
    }

    /// The room's channel (its one instrument).
    pub(super) fn room_channel(&self) -> Channel {
        Channel::Inst(Scoped::alt(&self.studio).map_or(0, |s| s.active))
    }

    /// The room's instrument's track.
    pub(super) fn room_track(&self) -> Option<TrackId> {
        Scoped::alt(&self.studio).map(|s| s.synth)
    }

    /// A parameter of the room's instrument.
    #[cfg(test)]
    pub(crate) fn room_param(&self, id: &str) -> Option<f32> {
        let s = Scoped::alt(&self.studio)?;
        s.param_of(s.synth, id)
    }

    /// The room's sound made: its document read (or new), its player on the app's output, its
    /// way in. The player the caller's `open` makes (and its audio thread, when the caller runs
    /// it).
    pub(super) fn room_doc_make(
        &mut self,
        open_player: impl FnOnce(std::sync::Arc<soundcraft_engine::model::Session>) -> (soundcraft_playback::Player, Option<soundcraft_playback::Driver>),
    ) -> Option<RoomSound> {
        let store = Scoped::main(&self.projects).store.clone();
        let (studio, meta) = open(store.as_ref());
        let (player, driver) = open_player(studio.engine.session_arc());
        super::trace::say(format_args!("the room's player opened on {} (the project's is on {})", super::trace::who(&player), super::trace::who(Scoped::main(&self.player))));
        player.set_live_targets(studio.live_targets());
        // The room's click is its own (see `sync`): never the document's, whose transport
        // never runs here.
        player.set_click(Some(false));
        let channel = studio.audition_channel(studio.synth);
        let sound = RoomSound::new(&player, channel, driver);
        // Never saved as a project, never with a history: kept by `room_save` only.
        let mut projects = crate::app::Projects::new(None, meta, studio.engine.revision);
        projects.store = store;
        projects.placeholder = true;
        self.room.doc_rev = studio.engine.revision;
        self.room.doc_changed = None;
        Scoped::set_alt(&mut self.studio, Some(studio));
        Scoped::set_alt(&mut self.player, Some(player));
        Scoped::set_alt(&mut self.projects, Some(projects));
        Scoped::set_alt(&mut self.meters, Some(crate::app::mixer::Meters::default()));
        Scoped::set_alt(&mut self.fx_seen, Some(None));
        self.in_room(|a| a.want_piano_hd());
        Some(sound)
    }

    /// The room's document kept and let go (its player closes).
    pub(super) fn room_doc_drop(&mut self) {
        // (A mixdown's chain is not the room's, see `mastering_panel`.)
        if self.page_doc() || self.arr_live() {
            return;
        }
        self.con_leave(crate::app::contraption::Whose::Room);
        self.room_save();
        if let Some(p) = Scoped::alt_mut(&mut self.player) {
            p.close_editors();
            super::trace::say(format_args!("the room's player closed (was on {})", super::trace::who(p)));
        }
        Scoped::set_alt(&mut self.projects, None);
        Scoped::set_alt(&mut self.player, None);
        Scoped::set_alt(&mut self.studio, None);
        Scoped::set_alt(&mut self.meters, None);
        Scoped::set_alt(&mut self.fx_seen, None);
    }

    /// The app's output is about to open again (another device, rate or buffer): the room's
    /// player, while there is one, is kept (its plug-ins' states) and closed; what it was handed
    /// (its MIDI feed, the click) for the one [`Self::room_output_open`] opens.
    pub(in crate::app) fn room_output_close(&mut self) -> Option<soundcraft_playback::Handed> {
        if self.page_doc() || self.arr_live() {
            return None;
        }
        Scoped::alt(&self.player)?;
        self.room_save();
        let old = Scoped::set_alt(&mut self.player, None)?;
        old.stop();
        old.close_editors();
        let handed = old.handed_over();
        super::trace::say(format_args!("the room's player closed for another output (was on {})", super::trace::who(&old)));
        drop(old);
        Some(handed)
    }

    /// The room's player open again on the app's output as it is now, handed what the old one
    /// had; the click goes on from the playhead.
    pub(in crate::app) fn room_output_open(&mut self, handed: Option<soundcraft_playback::Handed>) {
        let (Some(handed), Some(session)) = (handed, Scoped::alt(&self.studio).map(|s| s.engine.session_arc())) else { return };
        let main = Scoped::main(&self.player);
        let rate = (!main.silent).then_some(main.device_rate);
        let cfg = self.devices.cfg.clone();
        let (player, driver) = super::open_player(&cfg, rate)(session);
        // (Its MIDI feed and the click's beats with it: they are on the output clock, which is
        // the same for every output.)
        player.hand_over(&handed);
        super::trace::say(format_args!("the room's player opened again on {}", super::trace::who(&player)));
        if let Some(s) = &mut self.room.sound {
            s.driver = driver;
        }
        Scoped::set_alt(&mut self.player, Some(player));
        self.room_click_sync();
    }

    /// The room's document written now, as a project is (see the module notes); nothing without
    /// a data folder or a document.
    pub(in crate::app) fn room_save(&mut self) {
        if self.page_doc() || self.arr_live() {
            return;
        }
        let Some(store) = Scoped::main(&self.projects).store.clone() else { return };
        let d = dir(&store);
        let r = self.in_room(|a| {
            // A plug-in's state as its instance has it (the built-in ones keep theirs in their
            // parameters).
            let ch = a.tab();
            let mut slots: Vec<(TrackId, usize)> = Vec::new();
            if let Some(t) = a.studio.channel_track(ch) {
                if a.studio.instrument(t).is_some_and(|p| soundcraft_dsp::plugin_info(&p).is_none()) {
                    slots.push((t, soundcraft_mix::INSTRUMENT_SLOT));
                }
                slots.extend(a.studio.effects(ch).into_iter().filter(|fx| soundcraft_dsp::plugin_info(&fx.plugin).is_none()).map(|fx| (t, fx.slot)));
            }
            if !slots.is_empty() {
                let states = a.player.capture_states_of(&slots);
                a.studio.store_plugin_states(states)?;
            }
            a.studio.save(&d.join(SESSION_FILE))?;
            let mut meta = a.projects.meta.clone();
            meta.updated = crate::model::project::now();
            let text = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
            let tmp = d.join("tangents.json.tmp");
            std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
            std::fs::rename(&tmp, d.join(META_FILE)).map_err(|e| format!("{}: {e}", d.display()))
        });
        if let Some(r) = r {
            self.room.doc_changed = None;
            self.report(r.map_err(|e| format!("piano room: {e}")));
        }
    }

    /// Upkeep: a plug-in's window kept responsive, the document written once a change settles.
    pub(super) fn room_doc_tick(&mut self, now: Instant) {
        if let Some(p) = Scoped::alt_mut(&mut self.player) {
            let _ = p.idle();
        }
        // What the effects' displays and the floating contraption show of the sound.
        if let (Some(m), Some(p)) = (Scoped::alt_mut(&mut self.meters), Scoped::alt(&self.player)) {
            m.tick(p, now);
        }
        // A sound picked in tg-mid's list, heard for a moment.
        if let Some(s) = &mut self.room.sound {
            s.audition.tick(now);
        }
        let settled = self.room.doc_changed.is_some_and(|t| now.saturating_duration_since(t) >= SAVE_AFTER);
        let gesture = Scoped::alt(&self.studio).is_some_and(|s| s.engine.merge_key().is_some()) || self.bind.held();
        if settled && !gesture {
            self.room_save();
        }
    }

    /// A message of the room's panel's sound controls (the inspector's own): handled with the
    /// room's document in place; what has no place in the room goes nowhere (see the module
    /// notes).
    pub(super) fn room_inner(&mut self, m: Message) -> Task<Message> {
        use crate::app::bind::BoundInput;
        use crate::ui::knob::KnobInput;
        let lane = |i: &BoundInput| matches!(i, BoundInput::Knob(KnobInput::Lane));
        match m {
            Message::InRow(_, m) => return self.room_inner(*m),
            // Popups are the view's.
            Message::Toggle(_) | Message::Dismiss => return self.handle(m),
            // The room's own rows fold.
            Message::Hot(crate::app::hotspots::HotMsg::Fold(_)) => {}
            Message::Hot(_) | Message::Ctx(_) | Message::PadMap(_) => return Task::none(),
            Message::Bound(ref e) if e.spot().is_some() || lane(&e.input) => return Task::none(),
            Message::Knob(crate::ui::knob::KnobEvent { input: KnobInput::Lane | KnobInput::Context(_), .. }) => return Task::none(),
            _ => {}
        }
        let structural =
            matches!(m, Message::Inst(_) | Message::Mix(crate::app::mixer::MixMsg::AddFx(_) | crate::app::mixer::MixMsg::RemoveFx(_) | crate::app::mixer::MixMsg::MoveFx(..)));
        // A switch of the instrument lets every note go first (none hangs on the old one).
        if matches!(m, Message::Inst(_))
            && let Some(s) = &mut self.room.sound
        {
            s.quiet();
            self.room.link.snap.clear();
        }
        let last = self.last_rev;
        let Some(task) = self.in_room(|a| a.handle(m)) else { return Task::none() };
        self.room_doc_after(last, structural);
        task.map(|m| Message::Room(super::RoomMsg::Inner(Box::new(m))))
    }

    /// After an edit of the room's document (the project's revision was `last` before it): what
    /// the project's side derived from its document as it was, the routing again after a
    /// `structural` one, the room's player on the document now (and its saving due).
    pub(super) fn room_doc_after(&mut self, last: u64, structural: bool) {
        if self.last_rev != last {
            // (Something read the room's document as the project's: read the project again.)
            self.last_rev = Scoped::main(&self.studio).engine.revision.wrapping_add(1);
        }
        self.refresh_lane();
        if structural {
            self.apply_midi();
            self.apply_matrix();
        }
        self.room_doc_heard();
    }

    /// The room's player has its document as it is now; a change is noted (to be kept).
    pub(super) fn room_doc_heard(&mut self) {
        let Some(s) = Scoped::alt(&self.studio) else { return };
        let rev = s.engine.revision;
        if rev != self.room.doc_rev {
            self.room.doc_rev = rev;
            if let Some(p) = Scoped::alt(&self.player) {
                p.update_session(s.engine.session_arc());
            }
        }
        self.room.doc_changed = Some(Instant::now());
    }
}
