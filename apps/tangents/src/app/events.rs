//! The events lane: a rolling memory of everything played or changed while the app is open (the
//! arithmetic is `model::events`, the drawing `ui::scope_lane`), under the chord row, as wide as
//! the canvas's grid.
//!
//! **Always there.** The lane shows unless hidden (settings), folded to the auto-automate lane's
//! height: every category on one lane in its own quiet style (chords as blocks, as a chord take
//! draws them). Its chevron opens it: a lane per category, each with its name. The dots at its
//! right switch the categories on and off (all on by default; off forgets what was kept). A chord
//! take (auto-automate on, see `app::sections`) records in the lane's place while it runs, as it
//! did under the chord row before.
//!
//! **Time.** Capture beats (see `model::events::Clock`): playing, the song's beats counted
//! straight on; stopped, the tempo on the wall clock, each stopped stretch beginning on a bar
//! line, so the bars hold across all of it. The lane shows the last 16 bars to the bar after the
//! newest thing; while playing it scrolls with the song (frames are drawn then anyway); stopped,
//! it only moves when something new comes in.
//!
//! **Apply.** Press or drag on the lane to pick a loop (the upper half beats, the lower bars; its
//! handles and body move it, as in a chord take); the window then holds still. ✓ applies it:
//! the chords in it become the next part (one undo step), as a chord take's pick does; a loop
//! holding notes played in opens a small menu of what it holds instead (see `notes`). ✕ (esc)
//! lets the loop go.
//!
//! **Notes in** (`notes`, `tap`): the devices' notes, kept whether a track is armed or not.
//! **Curves** (`curves`): bound controls' changes and the devices' controller data.

use super::{Message, Tangents};
use crate::model::autoauto::{self as aa, Capture, Region};
use crate::model::events::{self as ev, Cat, EventMemory, EventPrefs, Now};
use crate::model::sections::Sounding;
use crate::ui::icons::{Icon, icon};
use crate::ui::scope_lane::{self, Body, ChordSpan, EventsBody, Lane, LaneInput};
use crate::ui::theme;
use crate::ui::theme::Typeset as _;
use iced::widget::{Column, button, column, container, row, space, text, tooltip};
use iced::{Alignment, Element, Length};
use std::sync::Arc;
use std::time::Instant;

pub mod curves;
pub mod notes;
pub mod tap;

/// The folded lane's height: the auto-automate lane's.
pub const LANE_H: f32 = scope_lane::HEIGHT;
/// A category's lane, open (tall enough to take picks).
pub const SUB_H: f32 = 44.0;
/// Room above the lane, and between the open lanes.
const PAD: f32 = 4.0;
const GAP: f32 = 2.0;
/// How often what is too old is let go (seconds).
const EXPIRE_EVERY: f64 = 1.0;

#[derive(Debug, Clone)]
pub enum EventsMsg {
    Lane(LaneInput),
    /// A category's dot: on or off.
    Toggle(usize),
    /// The chevron: a lane per category, or one.
    Open,
    Apply,
    /// ✕: the loop let go.
    Clear,
    /// The lane shown or hidden (settings).
    Shown(bool),
    /// ✓'s menu (a loop holding notes) open or shut.
    Menu(bool),
    /// The menu's entries: the chords make a part; the notes a new track, or replace those of
    /// piano roll instrument (track id).
    ApplyChords,
    NotesNew,
    NotesReplace(u64),
    /// The loop's curves of a category (by index: controls, controllers) to automation.
    Curves(usize),
}

pub struct EventsState {
    pub mem: EventMemory,
    pub prefs: EventPrefs,
    /// The loop picked, capture beats.
    pub region: Option<Region>,
    /// The window held while a loop is picked.
    pinned: Option<(f64, f64)>,
    /// What the lane shows: its raster (capture beats from the window's start), what it draws.
    pub cap: Capture,
    pub body: EventsBody,
    pub head: Option<f64>,
    shown: Option<(u64, (f64, f64))>,
    drag_from: Option<Region>,
    boot: Instant,
    /// Tests: the wall clock (seconds).
    pub fake_secs: Option<f64>,
    expired: f64,
    /// The devices' messages, as the feed's tap hands them over (see `tap`).
    pub log: Arc<tap::InLog>,
    /// What a tick drained (kept to be reused).
    drained: Vec<tap::Raw>,
    /// The keys let go while a sustain pedal is down, by (port, channel).
    pedal: Vec<((u8, u8), Vec<u8>)>,
    /// ✓'s menu open.
    pub menu: bool,
}

impl Default for EventsState {
    fn default() -> Self {
        EventsState {
            mem: EventMemory::default(),
            prefs: EventPrefs::default(),
            region: None,
            pinned: None,
            cap: Capture::new(1, [0.0; 2], 0.0, false, 1.0, 4.0, 1.0),
            body: EventsBody::default(),
            head: None,
            shown: None,
            drag_from: None,
            boot: Instant::now(),
            fake_secs: None,
            expired: 0.0,
            log: Arc::new(tap::InLog::default()),
            drained: Vec::with_capacity(tap::LOG_CAP),
            pedal: Vec::new(),
            menu: false,
        }
    }
}

impl EventsState {
    /// From the prefs (the categories switched as kept).
    pub fn with(prefs: EventPrefs) -> EventsState {
        let mut s = EventsState { prefs, ..EventsState::default() };
        for c in Cat::ALL {
            s.mem.on[c.index()] = s.prefs.is_on(c);
        }
        s.tell_log();
        s
    }

    /// The tap keeps the categories kept.
    fn tell_log(&self) {
        self.log.set_kept(self.mem.is_on(Cat::Notes), self.mem.is_on(Cat::Controllers));
    }
}

/// A category's ink (palette colours; chords the accent, as the chord take's lane).
pub fn cat_ink(c: Cat) -> iced::Color {
    let p = |i: usize| theme::track_ink(crate::ui::palette::PALETTE[i]);
    match c {
        Cat::Chords => theme::accent(),
        Cat::Controls => p(12),
        Cat::Controllers => p(9),
        Cat::Notes => p(11),
        Cat::Audio => p(13),
    }
}

impl Tangents {
    // ---- the clock ------------------------------------------------------------------------

    fn events_secs(&self) -> f64 {
        self.events.fake_secs.unwrap_or_else(|| Instant::now().saturating_duration_since(self.events.boot).as_secs_f64())
    }

    fn events_bar(&self) -> (f64, f64) {
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        (self.studio.ticks_per_bar() as f64 / tpq, self.studio.ticks_per_beat() as f64 / tpq)
    }

    /// The capture beat now.
    pub(super) fn events_beat(&mut self) -> f64 {
        let song = self.sec_playing().then(|| (self.sec_beat(), self.loop_beats()));
        let n = Now { secs: self.events_secs(), bpm: self.studio.bpm(), bar: self.events_bar().0, song };
        self.events.mem.clock.beat(n)
    }

    // ---- what comes in --------------------------------------------------------------------

    /// A chord was chosen (by hand or a controller), coming in at free-clock sample `at`
    /// (none: at once); `before` sounded until then.
    pub(super) fn events_chord(&mut self, at: Option<i64>, before: Sounding) {
        if !self.events.mem.is_on(Cat::Chords) {
            return;
        }
        let now = self.events_beat();
        let b = now + self.beats_until(at);
        let secs = self.events_secs();
        let sound = self.hand_sounding();
        self.events.mem.chords.chord(now, b, secs, sound, before);
        self.events.mem.serial += 1;
        self.events_refresh();
    }

    /// The key or scale changed.
    pub(super) fn events_key(&mut self) {
        if !self.events.mem.is_on(Cat::Chords) {
            return;
        }
        let b = self.events_beat();
        let secs = self.events_secs();
        let (root, mode) = self.studio.key();
        if self.events.mem.chords.ring.is_empty() {
            // The first thing kept: what sounded, in the new key.
            let s = Sounding { pick: self.projects.meta.chords.pick.clone(), root, mode: mode.clone() };
            self.events.mem.chords.ring.push(b, secs, s);
        } else {
            self.events.mem.chords.key(b, secs, root, &mode);
        }
        self.events.mem.serial += 1;
        self.events_refresh();
    }

    /// Every tick: playing, the clock and the window follow the song; what is too old falls off.
    pub(super) fn events_tick(&mut self) {
        self.events_drain();
        let secs = self.events_secs();
        if secs - self.events.expired >= EXPIRE_EVERY {
            self.events.expired = secs;
            if self.events.mem.expire(secs) {
                self.events_refresh();
            }
        }
        if self.sec_playing() && !self.events.prefs.hidden {
            self.events_beat();
            self.events_refresh();
        } else if self.events.head.is_some() {
            self.events.head = None;
            self.events.shown = None;
            self.events_refresh();
        }
    }

    // ---- what the lane shows --------------------------------------------------------------

    /// The window shown: held while a loop is picked, else up to the bar after the newest.
    fn events_window(&self) -> (f64, f64) {
        if let Some(w) = self.events.pinned {
            return w;
        }
        let (bar, _) = self.events_bar();
        let clock = self.events.mem.clock.last();
        let end = if self.sec_playing() { clock } else { self.events.mem.newest().unwrap_or(clock) };
        ev::window(end, bar)
    }

    /// What the lane draws made again (when anything shown changed).
    pub(super) fn events_refresh(&mut self) {
        let win = self.events_window();
        let playing = self.sec_playing();
        let key = (self.events.mem.serial, win);
        if !playing && self.events.shown == Some(key) {
            return;
        }
        self.events.shown = Some(key);
        let (bar, beat) = self.events_bar();
        let mut cap = Capture::new(1, [0.0; 2], win.0, false, 1e9, bar, beat);
        cap.push(0.0, [0.0; 2]);
        cap.push(win.1 - win.0, [0.0; 2]);
        let clock = self.events.mem.clock.last();
        let end = if playing { clock } else { self.events.mem.newest().unwrap_or(clock).max(clock) };
        self.events.head = playing.then_some(clock - win.0);
        let chords = self.event_chord_spans(win, end);
        let notes = self.event_note_bars(win, end);
        let curves = self.event_curve_lines(win, end);
        self.events.cap = cap;
        let curve_inks = [cat_ink(Cat::Controls), cat_ink(Cat::Controllers)];
        self.events.body = EventsBody { chords, notes, notes_ink: cat_ink(Cat::Notes), curves, curve_inks };
    }

    /// The chords in the window (`end`: where the last one is drawn to), from its start.
    fn event_chord_spans(&self, win: (f64, f64), end: f64) -> Vec<ChordSpan> {
        let voicing = self.projects.meta.chords.voicing;
        let steps = self.events.mem.chords.steps(win.0, win.1);
        let first_key = steps.first().map(|s| (s.sound.root, s.sound.mode.clone()));
        steps
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let (_, mut name) = super::sections::sounding_words(&s.sound, voicing);
                if first_key.as_ref().is_some_and(|k| (k.0, &k.1) != (s.sound.root, &s.sound.mode)) {
                    let root = crate::model::scales::NOTE_NAMES[usize::from(s.sound.root % 12)].to_lowercase();
                    name = format!("{name} · {root} {}", s.sound.mode);
                }
                let to = steps.get(i + 1).map_or(end.max(s.at), |n| n.at);
                ChordSpan {
                    from: s.at.max(win.0) - win.0,
                    to: to.min(win.1) - win.0,
                    ink: self.sounding_ink(&s.sound),
                    name,
                    tones: self.sounding_tones(&s.sound),
                }
            })
            .filter(|c| c.to > c.from)
            .collect()
    }

    // ---- the lane's input -----------------------------------------------------------------

    pub(super) fn events_msg(&mut self, m: EventsMsg) {
        match m {
            EventsMsg::Lane(i) => self.events_input(i),
            EventsMsg::Toggle(i) => {
                let Some(&c) = Cat::ALL.get(i) else { return };
                let on = !self.events.mem.is_on(c);
                self.events.mem.set_on(c, on);
                self.events.prefs.set_on(c, on);
                self.events.tell_log();
                if !on && c == Cat::Notes {
                    self.events.pedal.clear();
                }
                self.events_save();
                self.events_refresh();
            }
            EventsMsg::Open => {
                self.events.prefs.open = !self.events.prefs.open;
                self.events_save();
            }
            EventsMsg::Apply => self.events_apply(),
            EventsMsg::Clear => self.events_clear(),
            EventsMsg::Shown(on) => self.events_show(on),
            EventsMsg::Menu(open) => self.events.menu = open && self.events.region.is_some(),
            EventsMsg::ApplyChords => self.events_apply_chords(),
            EventsMsg::NotesNew => self.events_notes_apply(None),
            EventsMsg::NotesReplace(t) => self.events_notes_apply(Some(soundcraft_engine::model::TrackId(t))),
            EventsMsg::Curves(i) => {
                if let Some(&c) = Cat::ALL.get(i) {
                    self.events_curves_apply(c);
                }
            }
        }
    }

    /// The lane shown or hidden (settings).
    fn events_show(&mut self, on: bool) {
        self.events.prefs.hidden = !on;
        if !on {
            self.events_clear();
        }
        self.events_save();
    }

    /// The settings' switch: shown or hidden.
    pub(super) fn events_shown_switch(&self) -> Element<'_, Message> {
        let on = !self.events.prefs.hidden;
        crate::ui::controls::group_sm(
            [(true, "shown"), (false, "hidden")]
                .into_iter()
                .map(|(v, w)| (w.to_string(), on == v, (on != v).then_some(Message::Events(EventsMsg::Shown(v)))))
                .collect(),
            super::settings_panel::SMALL,
        )
    }

    fn events_save(&mut self) {
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            let p = (self.events.prefs != EventPrefs::default()).then(|| self.events.prefs.clone());
            if prefs.events == p {
                return;
            }
            prefs.events = p;
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    fn events_input(&mut self, input: LaneInput) {
        let o = self.events.cap.origin;
        let local = |r: Region| Region { from: r.from - o, to: r.to - o, unit: r.unit };
        let global = |r: Region| Region { from: r.from + o, to: r.to + o, unit: r.unit };
        match input {
            LaneInput::Hover(_) => return,
            LaneInput::Release => self.events.drag_from = None,
            LaneInput::Pick { a, b, bars } => {
                let w = self.events_window();
                self.events.pinned = Some(w);
                let c = &self.events.cap;
                let unit = if bars { c.bar } else { c.beat };
                self.events.region = Some(global(aa::span_pick(c, a, b, unit)));
            }
            LaneInput::Grip { grip, to, free } => {
                let Some(r) = self.events.region.map(local) else { return };
                let r = if grip == aa::Grip::Body { *self.events.drag_from.get_or_insert(r) } else { r };
                self.events.region = Some(global(aa::moved(&self.events.cap, r, grip, to, free)));
            }
        }
        self.events.shown = None;
        self.events_refresh();
    }

    /// ✕ or escape: the loop let go, the window follows again.
    fn events_clear(&mut self) {
        self.events.region = None;
        self.events.pinned = None;
        self.events.drag_from = None;
        self.events.menu = false;
        self.events_refresh();
    }

    /// Escape: a loop picked is let go. Whether it took the key.
    pub(super) fn events_escape(&mut self) -> bool {
        if self.events.menu {
            self.events.menu = false;
            return true;
        }
        if self.events.region.is_none() {
            return false;
        }
        self.events_clear();
        true
    }

    /// The chords of the loop as a part's steps (none: no chords in it).
    fn events_loop_steps(&self, r: Region) -> Vec<crate::model::sections::Step> {
        if self.events.mem.is_on(Cat::Chords) { self.events.mem.chords.part(r) } else { Vec::new() }
    }

    /// ✓: the loop applied. Only chords in it: they become the next part (one undo step); notes
    /// in it: a menu of what it holds (see `notes`).
    pub(super) fn events_apply(&mut self) {
        let Some(r) = self.events.region else { return };
        let curves = [Cat::Controls, Cat::Controllers].iter().any(|c| {
            let (takes, unmapped) = self.events_loop_takes(r, *c);
            !takes.is_empty() || unmapped > 0
        });
        if curves || !self.events_loop_notes(r).is_empty() {
            self.events.menu = !self.events.menu;
            return;
        }
        self.events_apply_chords();
    }

    /// The loop's chords become the next part (one undo step).
    fn events_apply_chords(&mut self) {
        let Some(r) = self.events.region else { return };
        self.events.menu = false;
        let steps = self.events_loop_steps(r);
        if steps.is_empty() {
            self.status = Some(("nothing in the loop to apply".into(), Instant::now()));
            return;
        }
        let (_, name) = self.new_part(r.beats(), steps);
        self.status = Some((format!("kept as part {name}"), Instant::now()));
        self.events_clear();
    }

    // ---- view -----------------------------------------------------------------------------

    /// The lane's height (none while hidden).
    pub(super) fn events_h(&self) -> f32 {
        match (self.events.prefs.hidden, self.events.prefs.open) {
            (true, _) => 0.0,
            (false, false) => LANE_H + PAD,
            (false, true) => SUB_H * 5.0 + GAP * 4.0 + PAD,
        }
    }

    /// The slot under the chord row: the events lane, or a chord take's lane while one runs.
    pub(super) fn events_slot_h(&self) -> f32 {
        if self.sections.take.is_some() { self.take_lane_h().max(self.events_h()) } else { self.events_h() }
    }

    pub(super) fn events_slot(&self, room: f32) -> Element<'_, Message> {
        let h = self.events_slot_h();
        if self.sections.take.is_some() {
            return container(self.take_lane()).width(Length::Fill).height(h).into();
        }
        if self.events.prefs.hidden {
            return container(space()).width(Length::Fill).height(0).into();
        }
        let tail = crate::model::viewport::TAIL;
        let body: Element<'_, Message> = if self.events.prefs.open {
            let mut col = Column::new().spacing(GAP);
            for c in Cat::ALL {
                let mut cats = [false; 5];
                cats[c.index()] = true;
                let hint = if c == Cat::Chords { format!("{} · {}", c.word(), self.events_hint()) } else { c.word().to_string() };
                let lane = self.events_scope(Body::Events(&self.events.body, cats), SUB_H, hint, cat_ink(c));
                let side: Element<'_, Message> = if c == Cat::Chords { self.events_buttons() } else { space().height(20).into() };
                let side = column![side, self.events_dot(c)].spacing(4).align_x(Alignment::Center);
                col = col
                    .push(row![container(lane).width(room), container(side).center_x(tail).center_y(SUB_H).width(tail)].align_y(Alignment::Center));
            }
            col.into()
        } else {
            let cats = self.events.mem.on;
            let lane = self.events_scope(Body::Events(&self.events.body, cats), LANE_H, self.events_hint(), theme::accent());
            let dots = row(Cat::ALL.map(|c| self.events_dot(c))).spacing(2);
            let side = column![self.events_buttons(), dots].spacing(6).align_x(Alignment::Center);
            row![container(lane).width(room), container(side).center_x(tail).center_y(LANE_H).width(tail)].align_y(Alignment::Center).into()
        };
        container(body).padding(iced::Padding { top: PAD, ..iced::Padding::ZERO }).width(Length::Fill).height(h).clip(true).into()
    }

    fn events_hint(&self) -> String {
        match self.events.region {
            Some(r) => {
                let names: Vec<&str> = self.projects.meta.sections.iter().map(|s| s.name.as_str()).collect();
                format!("{} · ✓ makes part {}", aa::beats_text(r.beats()), crate::model::sections::next_name(&names))
            }
            None => "pick a loop: upper half beats, lower bars".into(),
        }
    }

    fn events_scope<'a>(&'a self, body: Body<'a>, h: f32, hint: String, ink: iced::Color) -> Element<'a, Message> {
        let e = &self.events;
        let lane = Lane {
            cap: &e.cap,
            body,
            span: e.cap.span(),
            region: e.region.map(|r| Region { from: r.from - e.cap.origin, to: r.to - e.cap.origin, unit: r.unit }),
            head: e.head,
            ink,
            hint: Some(hint),
            legend: None,
            alpha: 1.0,
            pick: true,
            rolling: None,
        };
        scope_lane::view(lane, h, |i| Message::Events(EventsMsg::Lane(i)))
    }

    /// ✓ ✕ and the chevron.
    fn events_buttons(&self) -> Element<'_, Message> {
        let picked = self.events.region.is_some();
        let open = self.events.prefs.open;
        let check = small_button(Icon::Check, picked, EventsMsg::Apply, "apply the loop: its chords make the next part; notes or curves in it, a menu (controller data no matrix row reads is shown, not applied)");
        // Made only while the menu is open (it reads the loop's contents).
        let items = if self.events.menu { self.events_menu_items() } else { Vec::new() };
        let menu = (!items.is_empty()).then(|| crate::ui::menu::list(items, None, 190.0, 200.0));
        let check = crate::ui::popover::anchored(check, menu, crate::ui::popover::Align::End, Message::Events(EventsMsg::Menu(false)));
        row![
            check,
            small_button(Icon::Reset, picked, EventsMsg::Clear, "let the loop go (esc)"),
            small_button(
                if open { Icon::ChevronDown } else { Icon::ChevronRight },
                true,
                EventsMsg::Open,
                if open { "one lane for all" } else { "a lane per category" }
            ),
        ]
        .spacing(0)
        .into()
    }

    /// A category's dot: filled in its colour while on, a ring while off.
    fn events_dot(&self, c: Cat) -> Element<'_, Message> {
        let on = self.events.mem.is_on(c);
        let ink = cat_ink(c);
        let dot = container(space()).width(7).height(7).style(move |_| container::Style {
            background: on.then_some(iced::Background::Color(ink)),
            border: iced::Border { color: if on { ink } else { theme::text_faint() }, width: 1.0, radius: 4.0.into() },
            ..container::Style::default()
        });
        let b = button(container(dot).center(10)).padding(0).style(theme::icon_button(false)).on_press(Message::Events(EventsMsg::Toggle(c.index())));
        let words = format!("{}: {} ({})", c.word(), c.tip(), if on { "kept · click: off, forgets it" } else { "off · click: keep" });
        let tip = container(text(words).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        tooltip(b, tip, tooltip::Position::Left).gap(4).into()
    }
}

fn small_button<'a>(which: Icon, on: bool, m: EventsMsg, words: &'static str) -> Element<'a, Message> {
    let c = if on { theme::text() } else { theme::text_faint() };
    let btn = button(container(icon(which, 11.0, c)).center(16))
        .padding(2)
        .style(theme::icon_button(false))
        .on_press_maybe(on.then_some(Message::Events(m)));
    let tip = container(text(words).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
    tooltip(btn, tip, tooltip::Position::Left).gap(4).into()
}

#[cfg(test)]
mod tests;
