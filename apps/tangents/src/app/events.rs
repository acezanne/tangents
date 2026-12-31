//! The events lane: a rolling memory of everything played or changed while the app is open (the
//! arithmetic is `model::events`, the drawing `ui::scope_lane`), over the chord row, as wide as
//! the canvas's grid.
//!
//! **Always there.** The lane shows unless hidden (settings), folded to the auto-automate lane's
//! height: every category on one lane in its own quiet style (chords as blocks, as a chord take
//! draws them). Its chevron, at the right, opens it: a lane per category, each with its name. Left
//! of it "capturing" and five tiny dots, one a category; under the pointer they grow into switches
//! (all on by default; off forgets what was kept), the passages' navigator beside them. A chord
//! take (auto-automate on, see `app::sections`) records in the lane's place while it runs, as it
//! did before.
//!
//! **Time.** Capture beats (see `model::events::Clock`): playing, the song's beats counted
//! straight on; stopped, the tempo on the wall clock, each stopped stretch beginning on a bar
//! line, so the bars hold across all of it. The lane shows the last 16 bars to the bar after the
//! newest thing; while playing it scrolls with the song (frames are drawn then anyway); stopped,
//! it only moves when something new comes in.
//!
//! **Drawn.** Only what happened: a curve shows where it moved (a control at rest draws
//! nothing); no playhead runs across the lane.
//!
//! **Resting.** Folded, the lane is quiet: no ground or outline, a faint hairline through its
//! middle with a tick per bar; the beats and bars show while the pointer is over it (or a pick or
//! drag is under way), and how to pick is its tooltip (see `tips`).
//!
//! **Apply.** Press or drag on the lane to pick a loop (the upper half beats, the lower bars; its
//! handles and body move it, as in a chord take); the window then holds still, and the loop is
//! heard as it would be applied (see `preview`) as soon as the pointer lets go. "apply" and
//! "cancel" show just above the loop (see `events_over`). ✓ applies it:
//! the chords in it become the next part (one undo step), as a chord take's pick does; a loop
//! holding more than chords opens a small menu of what it holds instead (see `notes`), unless
//! there is only one way to apply it, or it holds curves alone (they then go to the automation,
//! everywhere; "to part" ties them to the part playing): then ✓ applies that at once. "more"
//! always opens the menu. ✕ (esc) lets the loop go.
//!
//! **Chords by hand.** What a part, a row or a structure plays is not captured: only chords,
//! keys and scales chosen by hand are; a chord that only goes on under curves makes no menu.
//!
//! **Selected by itself** (`span`): the arrangement's last complete cycle that holds anything;
//! enter applies the selection everywhere, ctrl or cmd enter to the part playing. Idle time is
//! left out of the lane (`span`), thin accent lines show where the arrangement went round.
//!
//! **Notes in** (`notes`, `tap`): the devices' and the computer keyboard's notes, kept whether a track is armed or not.
//! **Curves** (`curves`): bound controls' changes and the devices' controller data.
//! **Audio in** (`audio`): the chosen input above a threshold, off unless switched on.
//!
//! **Scrolling back.** The wheel or a sideways swipe over the lane moves its window back through
//! the memory (as far as the oldest thing kept) and forward to now; scrolled back, it holds
//! still as new things come in, and its hint reads "now ›" (a press there follows again). A loop
//! picks in the window shown.

use super::lit::Mark;
use super::{Message, Tangents};
use crate::model::autoauto::{self as aa, Capture, Region};
use crate::model::events::{self as ev, Cat, EventMemory, EventPrefs, Now};
use crate::model::sections::Sounding;
use crate::ui::icons::{Icon, icon};
use crate::ui::scope_lane::{self, Body, ChordSpan, EventsBody, Lane, LaneInput};
use crate::ui::theme;
use crate::ui::theme::Typeset as _;
use iced::widget::{Column, button, container, pin, row, space, text, tooltip};
use iced::{Alignment, Element, Length};
use std::sync::Arc;
use std::time::Instant;

pub mod audio;
pub mod curves;
pub mod look;
pub mod notes;
pub mod preview;
pub mod span;
pub mod tap;

/// The folded lane's height: 60 % of the auto-automate lane's.
pub const LANE_H: f32 = scope_lane::HEIGHT * 0.6;
/// The lane's tooltip: how a loop is picked.
pub const PICK_TIP: &str = "pick a loop: upper half beats, lower bars";
/// The strip over a picked loop ("apply", "cancel", how long it is): its height, the space
/// between its words and at its ends, the checkmark's size and the space after it.
pub const LOOP_STRIP_H: f32 = 18.0;
const LOOP_STRIP_GAP: f32 = 12.0;
const LOOP_STRIP_PAD: f32 = 8.0;
const CHECK: f32 = 11.0;
const CHECK_GAP: f32 = 4.0;
/// The strip's id, for the window's tests.
pub const LOOP_STRIP_ID: &str = "events.loop";
/// A category's lane, open (tall enough to take picks).
pub const SUB_H: f32 = 44.0;
/// Room above the lane, and between the open lanes.
pub(super) const PAD: f32 = 4.0;
/// The events lane's slot (its lane `PAD` under the slot's top), for the window's tests.
pub const SLOT_ID: &str = "events.slot";
const GAP: f32 = 2.0;
/// Left of the lane: a tiny dot; a category's switch and the gap after it; the navigator's readout;
/// all of it opened (the switches, the navigator, a little air).
const TINY: f32 = 2.0;
const DOT: f32 = 12.0;
const DOT_GAP: f32 = 2.0;
const NAV_READ_W: f32 = 38.0;
const NAV_W: f32 = 5.0 * (DOT + DOT_GAP) + 2.0 * 14.0 + NAV_READ_W + 4.0;
/// The message pill's fade in and out (seconds), its words' side padding and their estimated
/// width each (`TEXT_SM`).
const STATUS_FADE_IN: f32 = 0.18;
const STATUS_FADE_OUT: f32 = 0.5;
const PILL_PAD_X: f32 = 14.0;
/// How often what is too old is let go (seconds).
const EXPIRE_EVERY: f64 = 1.0;

/// Where the loop's curves go, applied while a part plays (see `curves`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyTo {
    Part,
    New,
    Global,
}

#[derive(Debug, Clone)]
pub enum EventsMsg {
    Scoped(ApplyTo),
    Lane(LaneInput),
    /// A category's dot: on or off.
    Toggle(usize),
    /// The chevron: a lane per category, or one.
    Open,
    Apply,
    /// ✕: the loop let go.
    Clear,
    /// Idle time shown or hidden (the open lane's switch).
    Idle,
    /// The strip's link: the selection's curves to the part playing.
    ToPart,
    /// Ctrl or cmd enter: the same, but what a plain enter would end first is ended.
    PartKey,
    /// The pointer over the loop's strip, or off it.
    Over(bool),
    /// The lane shown or hidden (settings).
    Shown(bool),
    /// The dots and the navigator: the pointer over them, a step through the passages kept (less than 0:
    /// older).
    NavHover(bool),
    Step(i64),
    /// ✓'s menu (a loop holding notes) open or shut.
    Menu(bool),
    /// The menu's entries: the chords make a part; the notes a new track, or replace those of
    /// piano roll instrument (track id).
    ApplyChords,
    NotesNew,
    NotesReplace(u64),
    /// Its knocks: a new piano roll instrument playing the contraption knocked, or in place of a
    /// contraption's notes there is.
    KnocksNew,
    KnocksReplace(u64),
    /// The loop's curves of a category (by index: controls, controllers) to automation.
    Curves(usize),
    /// The loop's audio on a new audio track (two: "1+2 separate"), or in place of audio track
    /// (id)'s loop.
    AudioNew,
    AudioReplace(u64),
    /// Audio in's settings: the threshold (dB), the hold (ms), the channels kept.
    Threshold(i32),
    Hold(u32),
    Chans(crate::model::events::audio::Chans),
}

pub struct EventsState {
    pub mem: EventMemory,
    pub prefs: EventPrefs,
    /// The loop picked, capture beats.
    pub region: Option<Region>,
    /// What of its time is shown, and the cycle offered (see `span`).
    pub span: span::Span,
    /// The window held while a loop is picked.
    pinned: Option<(f64, f64)>,
    /// Scrolled back: where the window ends (capture beats; it then holds still). None: it
    /// follows.
    pub back: Option<f64>,
    /// What the lane shows: its raster (capture beats from the window's start), what it draws.
    pub cap: Capture,
    pub body: EventsBody,
    /// What was last made while the song played (made again once when it stops).
    was_playing: bool,
    shown: Option<(u64, (f64, f64), Option<f64>)>,
    /// Where the arrangement went round in the window, from its start.
    loops: Vec<f64>,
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
    /// Audio in (see `audio`).
    pub audio: audio::AudioIn,
    /// The loop picked, heard (see `preview`).
    preview: Option<preview::Heard>,
    /// The pointer over the lane, over its navigator (see `events_nav`).
    pub hovered: bool,
    pub nav_hovered: bool,
    /// The window held while the pointer is over the lane or its navigator.
    frozen: Option<(f64, f64)>,
    /// The passages kept (see `ev::passages`), for the serial and bar they were found at; the
    /// one the navigator stepped to (none: now).
    pub passages: Vec<(f64, f64)>,
    passages_of: Option<(u64, u64)>,
    pub nav: Option<usize>,
}

impl Default for EventsState {
    fn default() -> Self {
        EventsState {
            mem: EventMemory::default(),
            prefs: EventPrefs::default(),
            region: None,
            span: span::Span::default(),
            pinned: None,
            back: None,
            cap: Capture::new(1, [0.0; 2], 0.0, false, 1.0, 4.0, 1.0),
            body: EventsBody::default(),
            was_playing: false,
            shown: None,
            loops: Vec::new(),
            drag_from: None,
            boot: Instant::now(),
            fake_secs: None,
            expired: 0.0,
            log: Arc::new(tap::InLog::default()),
            drained: Vec::with_capacity(tap::LOG_CAP),
            pedal: Vec::new(),
            menu: false,
            audio: audio::AudioIn::default(),
            preview: None,
            hovered: false,
            nav_hovered: false,
            frozen: None,
            passages: Vec::new(),
            passages_of: None,
            nav: None,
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
    /// A loop pick's state, kept at a press (see `quick_tool`).
    pub(super) fn events_pick(&self) -> super::quick_tool::Pick {
        (self.events.region, self.events.drag_from, false, self.events.pinned)
    }

    /// The loop pick as kept: a pick begun since is called off (see `quick_tool`).
    pub(super) fn events_pick_back(&mut self, (region, drag_from, _, pinned): super::quick_tool::Pick) {
        if (self.events.region, self.events.drag_from, self.events.pinned) != (region, drag_from, pinned) {
            (self.events.region, self.events.drag_from, self.events.pinned) = (region, drag_from, pinned);
            self.events.shown = None;
            self.events_refresh();
        }
    }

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
        let song = self.sec_playing().then(|| (self.sec_beat(), self.lap_beats()));
        let n = Now { secs: self.events_secs(), bpm: self.studio.bpm(), bar: self.events_bar().0, song };
        let at = self.events.mem.clock.beat(n);
        if let Some((pos, len)) = song {
            let from = if self.studio.looping { self.studio.lap_ticks().0 as f64 / soundcraft_time::TICKS_PER_QUARTER as f64 } else { 0.0 };
            self.events.mem.laps.played(at, pos - from, len);
        }
        at
    }

    // ---- what comes in --------------------------------------------------------------------

    /// A chord was chosen (by hand or a controller), coming in at free-clock sample `at`
    /// (none: at once); `before` sounded until then.
    pub(super) fn events_chord(&mut self, at: Option<i64>, before: Sounding) {
        if !self.events.mem.is_on(Cat::Chords) {
            return;
        }
        self.events_led_by(true);
        let now = self.events_beat();
        let b = now + self.beats_until(at);
        let secs = self.events_secs();
        let sound = self.hand_sounding();
        self.events.mem.chords.chord(now, b, secs, sound, before);
        self.events.mem.serial += 1;
        self.events_refresh();
    }

    /// The project's key or scale changed; `before` sounded until then.
    pub(super) fn events_key(&mut self, before: Sounding) {
        if !self.events.mem.is_on(Cat::Chords) {
            return;
        }
        self.events_led();
        let b = self.events_beat();
        let secs = self.events_secs();
        // (A modulation chosen by hand sounds on.)
        let (root, mode) = self.hand_key();
        if self.events.mem.chords.ring.is_empty() {
            // The first thing kept: what sounded until now, from a bar back.
            let bar = self.events_bar().0;
            self.events.mem.chords.ring.push(b - bar, secs, before);
        }
        self.events.mem.chords.key(b, secs, root, &mode);
        self.events.mem.serial += 1;
        self.events_refresh();
    }

    /// Every tick: playing, the clock and the window follow the song; what is too old falls off.
    pub(super) fn events_tick(&mut self) {
        self.events_led();
        self.events_drain();
        self.events_audio_tick();
        let secs = self.events_secs();
        if secs - self.events.expired >= EXPIRE_EVERY {
            self.events.expired = secs;
            let audio = self.events_audio_expire(secs);
            if self.events.mem.expire(secs) | audio {
                self.events.mem.serial += 1;
                self.events.span.anew();
                // Scrolled back past what is left: as far back as there is.
                if self.events.back.is_some() {
                    self.events_scroll(0.0);
                }
                self.events_refresh();
            }
        }
        if self.sec_playing() && !self.events.prefs.hidden {
            self.events_beat();
            self.events.was_playing = true;
            self.events_refresh();
        } else if self.events.was_playing {
            self.events.was_playing = false;
            self.events.mem.laps.stopped();
            self.events.shown = None;
            self.events_refresh();
        }
        self.events_preview_tick();
    }

    // ---- what the lane shows --------------------------------------------------------------

    /// The window shown: held while a loop is picked; scrolled back, up to the bar after where
    /// it ends; held while the pointer is over the lane; else following (see `events_live_window`).
    pub(super) fn events_window(&self) -> (f64, f64) {
        if let Some(w) = self.events.pinned {
            return w;
        }
        let (bar, _) = self.events_bar();
        if let Some(b) = self.events.back {
            return ev::window(self.events.span.folds.shown(b), bar);
        }
        self.events.frozen.unwrap_or_else(|| self.events_live_window())
    }

    /// The window following: while the song plays it moves with it (the bar lines pass by),
    /// stopped up to the bar after the newest thing.
    fn events_live_window(&self) -> (f64, f64) {
        let (bar, _) = self.events_bar();
        let end = self.events.span.folds.shown(self.events_live_end());
        if self.sec_playing() { ev::rolling_window(end, bar) } else { ev::window(end, bar) }
    }

    /// The pointer came onto or left the lane or its navigator: over either, the window holds
    /// still (capture goes on); off both, it follows again (a loop picked holds it still).
    fn events_hover(&mut self) {
        let over = self.events.hovered || self.events.nav_hovered || self.events.span.over;
        let frozen = if over { Some(self.events.frozen.unwrap_or_else(|| self.events_live_window())) } else { None };
        if frozen != self.events.frozen {
            self.events.frozen = frozen;
            self.events.shown = None;
        }
        self.events_refresh();
    }

    /// The passages kept, found again when anything kept changed.
    fn events_passages(&mut self) {
        let (bar, _) = self.events_bar();
        let key = (self.events.mem.serial, bar.to_bits());
        if self.events.passages_of != Some(key) {
            self.events.passages = self.events.mem.passages(bar);
            self.events.passages_of = Some(key);
            if self.events.nav.is_some_and(|i| i >= self.events.passages.len()) {
                self.events.nav = None;
            }
        }
    }

    /// The navigator's step: `d` passages older (less than 0) or newer; past the newest, now.
    /// The window only: playing and capture go on. Not while a loop is picked.
    fn events_step(&mut self, d: i64) {
        if self.events.pinned.is_some() {
            return;
        }
        self.events_passages();
        let n = self.events.passages.len() as i64;
        if n == 0 {
            return;
        }
        let at = self.events.nav.map_or(n, |i| i as i64);
        let to = (at + d).clamp(0, n);
        if to >= n {
            self.events.nav = None;
            self.events.back = None;
        } else {
            self.events.nav = Some(to as usize);
            self.events.back = Some(self.events.passages[to as usize].1);
        }
        self.events.shown = None;
        self.events_refresh();
    }

    /// Where the window ends while it follows.
    fn events_live_end(&self) -> f64 {
        let clock = self.events.mem.clock.last();
        if self.sec_playing() { clock } else { self.events.mem.newest().unwrap_or(clock) }
    }

    /// The wheel over the lane: the window moved `d` beats, back as far as the oldest thing kept
    /// (at its left edge), forward to now (following again). A loop picked holds it.
    fn events_scroll(&mut self, d: f64) {
        if self.events.pinned.is_some() {
            return;
        }
        let (bar, _) = self.events_bar();
        // As shown: what is left out is skipped.
        let folds = &self.events.span.folds;
        let live = folds.shown(self.events_live_end());
        let oldest = self.events.mem.oldest().map_or(live, |o| (folds.shown(o) + ev::VIEW_BARS * bar).min(live));
        let end = (self.events.back.map_or(live, |b| folds.shown(b)) + d).max(oldest);
        let back = (ev::window(end, bar).1 < ev::window(live, bar).1 - 1e-9).then(|| folds.real(end, false));
        if back != self.events.back {
            self.events.back = back;
            self.events.nav = None;
            self.events_refresh();
        }
    }

    /// What the lane draws made again (when anything shown changed).
    pub(super) fn events_refresh(&mut self) {
        self.events_fold();
        self.events_offer();
        let win = self.events_window();
        let playing = self.sec_playing();
        // (Playing on with nothing new, idle time hidden: it stands still.)
        let clock = self.events.mem.clock.last();
        let key = (self.events.mem.serial, win, playing.then(|| self.events.span.folds.shown(clock)));
        if self.events.hovered || self.events.nav_hovered {
            self.events_passages();
        }
        if self.events.shown == Some(key) {
            return;
        }
        self.events.shown = Some(key);
        let (bar, beat) = self.events_bar();
        let mut cap = Capture::new(1, [0.0; 2], win.0, false, 1e9, bar, beat);
        cap.push(0.0, [0.0; 2]);
        cap.push(win.1 - win.0, [0.0; 2]);
        let end = if playing { clock } else { self.events.mem.newest().unwrap_or(clock).max(clock) };
        // The stretch of time it shows, and each thing in it where that is shown.
        let folds = &self.events.span.folds;
        let real = (folds.real(win.0, true), folds.real(win.1, false));
        let shown = |b: f64| folds.shown(real.0 + b) - win.0;
        let mut chords = self.event_chord_spans(real, end);
        chords.iter_mut().for_each(|c| (c.from, c.to) = (shown(c.from), shown(c.to)));
        let mut notes = self.event_note_bars(real, end);
        notes.iter_mut().for_each(|n| (n.0, n.1) = (shown(n.0), shown(n.1)));
        let mut curves = self.event_curve_lines(real);
        curves.iter_mut().flat_map(|c| &mut c.2).for_each(|p| p.0 = shown(p.0));
        let mut audio = if self.events.mem.is_on(Cat::Audio) { self.event_audio_shapes(real) } else { Vec::new() };
        audio.iter_mut().flat_map(|a| &mut a.1).for_each(|p| p.0 = shown(p.0));
        let loops = self.events.mem.laps.lines(real.0, real.1, bar);
        self.events.loops = loops.into_iter().filter(|l| !folds.hides(*l)).map(|l| folds.shown(l) - win.0).collect();
        self.events.cap = cap;
        let curve_inks = [cat_ink(Cat::Controls), cat_ink(Cat::Controllers)];
        self.events.body = EventsBody { chords, notes, notes_ink: cat_ink(Cat::Notes), curves, curve_inks, audio, audio_ink: cat_ink(Cat::Audio) };
    }

    /// The chords in the window (`end`: where the last one is drawn to), from its start.
    fn event_chord_spans(&self, win: (f64, f64), end: f64) -> Vec<ChordSpan> {
        let voicing = self.projects.meta.chords.voicing;
        let steps = self.events.mem.chords.stretches(win.0, win.1);
        let first_key = steps.first().map(|(s, _)| (s.sound.root, s.sound.mode.clone()));
        let home = self.studio.key();
        let keyed = crate::model::sections::in_keys(steps.iter().map(|(s, _)| &s.sound), (home.0, &home.1));
        steps
            .iter()
            .enumerate()
            // (Nothing of the hand's while a part has the chords.)
            .filter(|(_, (_, led))| !led)
            .map(|(i, (s, _))| {
                let first = first_key.as_ref().map(|k| (k.0, k.1.as_str()));
                let name = super::sections::stretch_words(&s.sound, voicing, keyed, first);
                let to = steps.get(i + 1).map_or(end.max(s.at), |(n, _)| n.at);
                ChordSpan {
                    from: s.at.max(win.0) - win.0,
                    to: to.min(win.1) - win.0,
                    ink: self.stretch_ink(&s.sound, keyed),
                    name,
                    tones: self.sounding_tones(&s.sound),
                }
            })
            .filter(|c| c.to > c.from)
            .collect()
    }

    // ---- the lane's input -----------------------------------------------------------------

    pub(super) fn events_msg(&mut self, m: EventsMsg) {
        if span::msg(self, &m) {
            return;
        }
        match m {
            EventsMsg::Lane(i) => self.events_input(i),
            EventsMsg::Toggle(i) => {
                let Some(&c) = Cat::ALL.get(i) else { return };
                let on = !self.events.mem.is_on(c);
                if !on && c == Cat::Audio {
                    self.events_audio_forget();
                }
                self.events.mem.set_on(c, on);
                self.events.span.anew();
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
            EventsMsg::NavHover(on) => {
                if on != self.events.nav_hovered {
                    self.events.nav_hovered = on;
                    self.events_hover();
                }
            }
            EventsMsg::Step(d) => self.events_step(d),
            EventsMsg::Menu(open) => {
                if open {
                    self.events_take_offer();
                }
                self.events.menu = open && self.events.region.is_some();
            }
            EventsMsg::ApplyChords => self.events_apply_chords(),
            // (Handled above, see `span`.)
            EventsMsg::Idle | EventsMsg::ToPart | EventsMsg::PartKey | EventsMsg::Over(_) => {}
            EventsMsg::Scoped(to) => self.events_scoped_apply(to),
            EventsMsg::NotesNew => self.events_notes_apply(None, false),
            EventsMsg::NotesReplace(t) => self.events_notes_apply(Some(soundcraft_engine::model::TrackId(t)), false),
            EventsMsg::KnocksNew => self.events_notes_apply(None, true),
            EventsMsg::KnocksReplace(t) => self.events_notes_apply(Some(soundcraft_engine::model::TrackId(t)), true),
            EventsMsg::Curves(i) => {
                if let Some(&c) = Cat::ALL.get(i) {
                    self.events_curves_apply(c);
                }
            }
            EventsMsg::AudioNew => self.events_audio_apply(None),
            EventsMsg::AudioReplace(t) => self.events_audio_apply(Some(soundcraft_engine::model::TrackId(t))),
            EventsMsg::Threshold(db) => {
                self.events.prefs.threshold = Some(db.clamp(ev::audio::THRESHOLD_RANGE.0, ev::audio::THRESHOLD_RANGE.1)).filter(|d| *d != ev::audio::THRESHOLD_DB);
                self.events_audio_settings();
            }
            EventsMsg::Hold(ms) => {
                self.events.prefs.hold = Some(ms.clamp(ev::audio::HOLD_RANGE.0, ev::audio::HOLD_RANGE.1)).filter(|m| *m != ev::audio::HOLD_MS);
                self.events_audio_settings();
            }
            EventsMsg::Chans(c) => {
                self.events.prefs.chans = Some(c).filter(|c| *c != ev::audio::Chans::default());
                self.events_audio_settings();
            }
        }
    }

    /// Audio in's settings changed: kept, and the worker told.
    fn events_audio_settings(&mut self) {
        self.events_save();
        self.events_audio_configure();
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

    /// The settings' rows for audio in (under "events lane"): the channels kept, the threshold
    /// with the input's level against it, the hold.
    pub(super) fn events_audio_rows(&self) -> Vec<Element<'_, Message>> {
        use super::settings_panel as sp;
        use crate::model::events::audio::{Chans, HOLD_RANGE, THRESHOLD_RANGE};
        use crate::ui::controls;
        let p = &self.events.prefs;
        let m = |e: EventsMsg| Message::Events(e);
        let now = p.chans();
        let chans = controls::group_sm(
            Chans::ALL.into_iter().map(|c| (c.word().to_string(), c == now, (c != now).then(|| m(EventsMsg::Chans(c))))).collect(),
            sp::SMALL,
        );
        let th = p.threshold_db();
        let down = (th > THRESHOLD_RANGE.0).then(|| m(EventsMsg::Threshold(th - 2)));
        let up = (th < THRESHOLD_RANGE.1).then(|| m(EventsMsg::Threshold(th + 2)));
        let threshold = controls::stepper(format!("{th} db"), 64.0, down, up);
        let level = if self.events.audio.listening && self.events.audio.level_db > -120.0 {
            format!("in {:.0} db", self.events.audio.level_db)
        } else {
            "in —".to_string()
        };
        let hold = p.hold_ms();
        let down = (hold > HOLD_RANGE.0).then(|| m(EventsMsg::Hold(hold - 250)));
        let up = (hold < HOLD_RANGE.1).then(|| m(EventsMsg::Hold(hold + 250)));
        let hold = controls::stepper(format!("{:.2} s", f64::from(hold) / 1000.0), 64.0, down, up);
        vec![
            sp::setting("audio in", chans),
            sp::setting_valued("threshold", threshold, level),
            sp::setting("hold", hold),
            sp::note("audio in (the lane's last dot) keeps what the chosen input plays above the threshold, from just before it until it has been quiet for the hold. paused while a take records."),
        ]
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
        match input {
            LaneInput::Idle(i) => self.events_idle_press(i),
            LaneInput::Hover(on) => {
                self.hover_item(super::margin::Owner::Events, on.then_some(super::tips::Item::Lane));
                self.events.hovered = on;
                return self.events_hover();
            }
            LaneInput::Scroll(d) => return self.events_scroll(d),
            LaneInput::Now => {
                self.events.back = None;
                self.events.nav = None;
                // Held while the pointer is over it: held at now.
                if self.events.frozen.is_some() {
                    self.events.frozen = Some(self.events_live_window());
                }
            }
            LaneInput::Release => {
                self.events.drag_from = None;
                // The loop as it is now heard, once the pointer lets go.
                if self.events.region != self.events_heard() {
                    self.events_preview();
                }
            }
            LaneInput::Pick { a, b, bars } => {
                let w = self.events_window();
                self.events.pinned = Some(w);
                let c = &self.events.cap;
                let unit = if bars { c.bar } else { c.beat };
                let picked = aa::span_pick(c, a, b, unit);
                self.events.region = Some(self.events_from_lane(picked));
            }
            LaneInput::Grip { grip, to, free } => {
                self.events_take_offer();
                let Some(was) = self.events.region else { return };
                let r = self.events_to_lane(was);
                let r = if grip == aa::Grip::Body { *self.events.drag_from.get_or_insert(r) } else { r };
                let r = self.events_from_lane(aa::moved(&self.events.cap, r, grip, to, free));
                // (The end not taken stays where it is, inside idle time left out too.)
                self.events.region = Some(match grip {
                    aa::Grip::Start => Region { to: was.to, ..r },
                    aa::Grip::End => Region { from: was.from, ..r },
                    aa::Grip::Body => r,
                });
            }
        }
        self.events.shown = None;
        self.events_refresh();
    }

    /// ✕ or escape: the loop let go, the window follows again.
    fn events_clear(&mut self) {
        self.events_unpreview();
        self.events_offer_done();
        self.events.region = None;
        self.events.pinned = None;
        self.events.drag_from = None;
        self.events.menu = false;
        // (The strip goes from under the pointer.)
        self.events.span.over = false;
        if !self.events.hovered && !self.events.nav_hovered {
            self.events.frozen = None;
        }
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
        if !self.events.mem.is_on(Cat::Chords) {
            return Vec::new();
        }
        let steps = self.events.mem.chords.part(r);
        // Something else alone in it, no chord of the hand's under it: none.
        if self.events_loop_more(r) && !self.events_chosen_in(r) && steps.iter().all(|s| s.sound.pick.is_none()) {
            return Vec::new();
        }
        if !steps.is_empty() {
            return steps;
        }
        // Nothing changed there: what sounded all through it (before the first thing kept, that;
        // with nothing kept, what does now), so a part in the key it began in can be made too.
        let first = self.events.mem.chords.ring.first().map(|s| s.v.clone());
        let sound = first.unwrap_or_else(|| self.hand_sounding());
        vec![crate::model::sections::Step { at: 0.0, sound }]
    }

    /// ✓: the loop applied. Only chords in it: they become the next part (one undo step); more
    /// in it: a menu of what it holds (see `notes`), unless it offers one way only, which is
    /// then taken at once.
    pub(super) fn events_apply(&mut self) {
        let Some(r) = self.events_sel() else { return };
        if self.events_loop_more(r) {
            if self.events_curves_only(r) {
                self.events_scoped_apply(ApplyTo::Global);
                return;
            }
            if let Some(e) = self.events_only_way() {
                self.events_msg(e);
                return;
            }
            self.events_take_offer();
            self.events.menu = !self.events.menu;
            return;
        }
        self.events_apply_chords();
    }

    /// The menu's one way to apply the loop, when it offers just one (a word only, such as
    /// controller data no row reads, is no way).
    fn events_only_way(&self) -> Option<EventsMsg> {
        let mut items = self.events_menu_items();
        if items.len() != 1 {
            return None;
        }
        match items.pop()?.on {
            Message::Events(EventsMsg::Menu(_)) => None,
            Message::Events(e) => Some(e),
            _ => None,
        }
    }

    /// Whether loop `r` holds more than chords (✓ then opens a menu).
    fn events_loop_more(&self, r: Region) -> bool {
        let curves = [Cat::Controls, Cat::Controllers].iter().any(|c| {
            let (takes, unmapped) = self.events_loop_takes(r, *c);
            !takes.is_empty() || unmapped > 0
        });
        curves || [false, true].iter().any(|knocks| !self.events_loop_notes(r, *knocks).is_empty()) || self.events_loop_has_audio(r)
    }

    /// The loop's chords become the next part (one undo step).
    fn events_apply_chords(&mut self) {
        let Some(r) = self.events_sel() else { return };
        self.events.menu = false;
        let steps = self.events_loop_steps(r);
        if steps.is_empty() {
            self.status = Some(("nothing in the loop to apply".into(), Instant::now()));
            return;
        }
        let (id, name) = self.new_part(r.beats(), steps);
        self.say_lit(format!("kept as part {name}"), vec![Mark::Part(id)], Vec::new());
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

    /// The slot over the chord row: the events lane, or a chord take's lane while one runs.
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
                let hint = match c {
                    Cat::Chords => format!("{} · {}", c.word(), self.events_hint()),
                    Cat::Audio if self.events.audio.listening => format!("{} · listening", c.word()),
                    _ => c.word().to_string(),
                };
                let lane = self.events_scope(Body::Events(&self.events.body, cats), SUB_H, Some(hint), cat_ink(c), false, c == Cat::Chords);
                let side: Element<'_, Message> = match c {
                    Cat::Chords => self.events_chevron(),
                    Cat::Controls => self.events_idle_toggle(),
                    _ => space().height(20).into(),
                };
                col = col
                    .push(row![container(lane).width(room), container(side).center_x(tail).center_y(SUB_H).width(tail)].align_y(Alignment::Center));
            }
            col.into()
        } else {
            let cats = self.events.mem.on;
            // Quiet: no words but "now ›" while scrolled back (how to pick is its tooltip).
            let hint = (self.events.back.is_some() && self.events.region.is_none()).then(|| scope_lane::NOW.to_string());
            // Its markings show while the navigator is used too.
            let lane = self.events_scope(Body::Events(&self.events.body, cats), LANE_H, hint, theme::accent(), !self.events.nav_hovered, true);
            row![container(lane).width(room), container(self.events_chevron()).center_x(tail).center_y(LANE_H).width(tail)].align_y(Alignment::Center).into()
        };
        // The latest action's message over the lanes (see `status_pill`).
        let body = iced::widget::stack![body, container(self.status_pill(room)).center_x(room).center_y(Length::Fill)].width(Length::Fill);
        container(body).padding(iced::Padding { top: PAD, ..iced::Padding::ZERO }).width(Length::Fill).height(h).clip(true).id(SLOT_ID).into()
    }

    /// The actions' messages show over the lane (else at the window's foot, as before): while
    /// the lane itself shows on the main screen (not hidden, no chord take in its place).
    pub(super) fn status_in_lane(&self) -> bool {
        !self.events.prefs.hidden && self.sections.take.is_none() && self.sess.arr.is_none() && self.sess.page.is_none() && self.chord_scale().is_some()
    }

    /// How much the message shows (0 … 1) at the last tick: fading in as it comes, out before
    /// it goes (see `STATUS_FOR`; the busy tick runs while there is one).
    pub(super) fn status_alpha(&self) -> f32 {
        let Some((_, at)) = &self.status else { return 0.0 };
        let age = self.last_tick.map_or(0.0, |t| t.saturating_duration_since(*at).as_secs_f32());
        let rise = (age / STATUS_FADE_IN).clamp(0.0, 1.0);
        let fall = ((super::STATUS_FOR.as_secs_f32() - age) / STATUS_FADE_OUT).clamp(0.0, 1.0);
        rise.min(fall)
    }

    /// The message as a small pill over the lane, centred in `room`: the ground's colour under
    /// it (the lane dimmed only there), a thin edge; a long one cut short. Nothing takes the
    /// pointer (text and containers only). An empty slot while there is none.
    fn status_pill(&self, room: f32) -> Element<'_, Message> {
        let Some((words, _)) = self.status.as_ref().filter(|_| !self.status_beside()) else { return space().width(0).height(0).into() };
        self.pill(words, room)
    }

    /// The message `words` as a pill in `room`, as strong as it shows now.
    pub(super) fn pill<'a>(&self, words: &str, room: f32) -> Element<'a, Message> {
        let a = self.status_alpha();
        let words = crate::ui::toolbar::cut_in(words, (room - 2.0 * PILL_PAD_X - 12.0).max(46.0), |s| theme::text_w(s, theme::TEXT_SM));
        let pill = text(words).type_size(theme::TEXT_SM).color(theme::fade(theme::text(), a)).wrapping(text::Wrapping::None);
        container(pill)
            .padding([5.0, PILL_PAD_X])
            .style(move |_| container::Style {
                background: Some(iced::Background::Color(theme::fade(theme::popover_fill(), 0.94 * a))),
                border: iced::Border { color: theme::fade(theme::accent(), 0.55 * a), width: 1.0, radius: 999.0.into() },
                shadow: iced::Shadow { color: theme::fade(theme::background(), 0.7 * a), offset: iced::Vector::ZERO, blur_radius: 14.0 },
                ..container::Style::default()
            })
            .into()
    }

    fn events_hint(&self) -> String {
        if self.events.back.is_some() && self.events.region.is_none() {
            return scope_lane::NOW.into();
        }
        if self.events.region.is_none()
            && let Some(r) = self.events.span.offered
        {
            return format!("{} · enter applies it", aa::beats_text(r.beats()));
        }
        match self.events.region {
            Some(r) => {
                if self.events_curves_only(r) {
                    return format!("{} · ✓ to automation, everywhere", aa::beats_text(r.beats()));
                }
                if self.events_loop_more(r) {
                    if self.events_only_way().is_some()
                        && let Some(i) = self.events_menu_items().pop()
                    {
                        return format!("{} · ✓ {}", aa::beats_text(r.beats()), i.label);
                    }
                    return format!("{} · ✓ a menu of what it holds", aa::beats_text(r.beats()));
                }
                let names: Vec<&str> = self.projects.meta.sections.iter().map(|s| s.name.as_str()).collect();
                format!("{} · ✓ makes part {}", aa::beats_text(r.beats()), crate::model::sections::next_name(&names))
            }
            None => PICK_TIP.into(),
        }
    }

    fn events_scope<'a>(&'a self, body: Body<'a>, h: f32, hint: Option<String>, ink: iced::Color, quiet: bool, idle_words: bool) -> Element<'a, Message> {
        let lane = Lane { quiet, idle_words, ..self.events_lane(body, hint, ink) };
        scope_lane::view(lane, h, |i| Message::Events(EventsMsg::Lane(i)))
    }

    /// What the lane shows: no playhead (the shapes just appear).
    fn events_lane<'a>(&'a self, body: Body<'a>, hint: Option<String>, ink: iced::Color) -> Lane<'a> {
        let e = &self.events;
        Lane {
            cap: &e.cap,
            body,
            span: self.events_span(),
            region: self.events_offered_in_sight(self.events_sel()).map(|r| self.events_to_lane(r)),
            head: None,
            ink,
            hint,
            legend: None,
            alpha: 1.0,
            pick: true,
            rolling: None,
            scroll: Some(self.events.back.is_some() && e.region.is_none()),
            quiet: false,
            loops: e.loops.clone(),
            idle: self.events_idle_marks(),
            idle_words: false,
            offered: e.region.is_none(),
        }
    }

    /// The beats the lane shows across: its window, from its start.
    fn events_span(&self) -> (f64, f64) {
        (0.0, self.events.cap.end().max(1e-6))
    }

    /// What is left of the lane, in the margin beside it: at rest only that it captures, the
    /// word's dots the categories' own (see [`Self::events_word`]); while the pointer is there,
    /// the dots at their size, each a switch, then the navigator: older and newer through the
    /// passages kept, where it is between them ("3 / 7"; "now" while following). Opened it is
    /// wider than the margin, over the lane's beginning. Always the same widgets (no width while
    /// hidden), the pointer's area all that shows.
    pub(super) fn events_nav(&self) -> Element<'_, Message> {
        let gutter = crate::model::viewport::GUTTER;
        let e = &self.events;
        let lane = !e.prefs.hidden && self.sections.take.is_none();
        let open = lane && e.nav_hovered;
        let n = e.passages.len();
        let read = match (e.nav, e.back) {
            (Some(i), _) => format!("{} / {n}", i + 1),
            (None, Some(_)) => format!("· / {n}"),
            (None, None) => "now".to_string(),
        };
        let free = e.region.is_none();
        let older = free && e.nav.map_or(n > 0, |i| i > 0);
        let newer = free && (e.nav.is_some() || e.back.is_some());
        let step = |which: Icon, on: bool, d: i64| {
            button(container(icon(which, 10.0, if on { theme::text_dim() } else { theme::text_faint() })).center(14))
                .padding(0)
                .style(theme::icon_button(false))
                .on_press_maybe(on.then_some(Message::Events(EventsMsg::Step(d))))
        };
        let read = text(read).type_size(theme::CAPTION - 1.0).color(theme::text_dim()).wrapping(text::Wrapping::None);
        let nav = row![step(Icon::ChevronLeft, older, -1), container(read).center_x(NAV_READ_W), step(Icon::ChevronRight, newer, 1)];
        let dots = row(Cat::ALL.map(|c| self.events_dot(c))).spacing(DOT_GAP).align_y(Alignment::Center);
        let face = row![dots, nav.align_y(Alignment::Center)].spacing(DOT_GAP).align_y(Alignment::Center);
        let face = container(face).center_y(LANE_H).width(if open { NAV_W } else { 0.0 }).clip(true).style(|_| container::Style {
            background: Some(iced::Background::Color(theme::fade(theme::background(), 0.94))),
            border: iced::Border { radius: 4.0.into(), ..iced::Border::default() },
            ..container::Style::default()
        });
        let word = container(self.events_word()).center_x(if open { 0.0 } else { gutter }).center_y(LANE_H).clip(true);
        let area = iced::widget::mouse_area(row![word, iced::widget::opaque(face)])
            .on_enter(Message::Events(EventsMsg::NavHover(true)))
            .on_exit(Message::Events(EventsMsg::NavHover(false)));
        let h = if lane { self.events_slot_h() } else { 0.0 };
        container(area).padding(iced::Padding { top: PAD, ..iced::Padding::ZERO }).height(h).clip(true).into()
    }

    /// "capturing", its dots one a category, tiny: in its colour while on, bright where the
    /// lane shows something of it; faint while off. All off: "not capturing".
    fn events_word(&self) -> Element<'_, Message> {
        let any = Cat::ALL.iter().any(|c| self.events.mem.is_on(*c));
        let word = |s| text(s).type_size(theme::CAPTION - 1.5).color(theme::text_faint()).wrapping(text::Wrapping::None);
        if !any {
            return row![word("not capturing")].into();
        }
        let dots = Cat::ALL.map(|c| {
            let ink = self.events_dot_ink(c);
            let dot = container(space()).width(TINY).height(TINY).style(move |_| container::Style {
                background: Some(iced::Background::Color(ink)),
                border: iced::Border { radius: (TINY / 2.0).into(), ..iced::Border::default() },
                ..container::Style::default()
            });
            dot.into()
        });
        // On the word's baseline.
        let dots = container(row(dots).spacing(1.5)).padding(iced::Padding { bottom: 2.5, ..iced::Padding::ZERO });
        row![word("capturing"), dots].spacing(1.5).align_y(Alignment::End).into()
    }

    /// A tiny dot's ink (see [`Self::events_word`]).
    fn events_dot_ink(&self, c: Cat) -> iced::Color {
        let b = &self.events.body;
        let came = match c {
            Cat::Chords => b.chords.iter().any(|s| s.ink.is_some()),
            Cat::Notes => !b.notes.is_empty(),
            Cat::Audio => !b.audio.is_empty(),
            Cat::Controls | Cat::Controllers => b.curves.iter().any(|(k, _, points)| *k == c.index() && !points.is_empty()),
        };
        match (self.events.mem.is_on(c), came) {
            (false, _) => theme::fade(theme::text_faint(), 0.5),
            (true, false) => theme::fade(cat_ink(c), 0.45),
            (true, true) => cat_ink(c),
        }
    }

    /// The chevron: a lane per category, or one.
    fn events_chevron(&self) -> Element<'_, Message> {
        let open = self.events.prefs.open;
        let btn = button(container(icon(if open { Icon::ChevronDown } else { Icon::ChevronRight }, 11.0, theme::text())).center(16))
            .padding(2)
            .style(theme::icon_button(false))
            .on_press(Message::Events(EventsMsg::Open));
        let words = if open { "one lane for all" } else { "a lane per category" };
        let tip = container(text(words).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        tooltip(btn, tip, tooltip::Position::Left).gap(4).into()
    }

    /// The open lane's switch for idle time.
    fn events_idle_toggle(&self) -> Element<'_, Message> {
        let on = self.events.prefs.idle;
        let toggle = crate::ui::controls::toggle_in("idle", on, theme::accent(), Some(Message::Events(EventsMsg::Idle)));
        let words = if on { "idle time shown · click: hide it" } else { "idle time hidden · click: show it" };
        crate::ui::audio_header::tip(toggle, words)
    }

    /// Selection `r` while any of it is in the window shown.
    fn events_offered_in_sight(&self, r: Option<Region>) -> Option<Region> {
        let (o, end) = (self.events.cap.origin, self.events.cap.end());
        let folds = &self.events.span.folds;
        r.filter(|r| self.events.region.is_some() || (folds.shown(r.to) > o + 1e-6 && folds.shown(r.from) < o + end - 1e-6))
    }

    /// Where the strip with "apply", "cancel" and the loop's length lies over a lane `room` wide
    /// (its left, from the lane's left edge, and its width): on the loop, from its start to its
    /// end; over one too short for the words as wide as they are, centred, kept within the lane.
    /// None: no loop picked (or the lane is not shown).
    pub(super) fn events_over_at(&self, room: f32) -> Option<(f32, f32)> {
        if self.events.prefs.hidden || self.sections.take.is_some() {
            return None;
        }
        let r = self.events_to_lane(self.events_offered_in_sight(self.events_sel())?);
        let x = |at: f64| scope_lane::x_in(room, self.events_span(), at).clamp(0.0, room);
        let (a, b) = (x(r.from.min(r.to)), x(r.from.max(r.to)));
        let word = |s: &str| theme::text_w(s, theme::TEXT_SM);
        let least = 2.0 * LOOP_STRIP_PAD + CHECK + CHECK_GAP + word("apply") + word("more") + word("cancel") + word(&self.events_loop_length()) + 4.0 * LOOP_STRIP_GAP + 4.0;
        let least = least + self.events_part_name().map_or(0.0, |n| word(&to_part(n)) + LOOP_STRIP_GAP);
        let w = (b - a).max(least).min(room);
        Some((((a + b - w) / 2.0).clamp(0.0, (room - w).max(0.0)), w))
    }

    /// How long the picked loop is, in bars and beats (none picked: nothing).
    fn events_loop_length(&self) -> String {
        self.events_sel().map_or_else(String::new, |r| bars_beats(r.beats().abs(), self.events_bar()))
    }

    /// Over the window, between the toolbar (or the key panel) and the lane: on a
    /// picked loop a strip on the secondary ground with "apply", "cancel" and its length, and the lane's tooltip above its right end while the pointer
    /// rests on it. Always the same widgets (empty and no width while they do not show), so the
    /// tree keeps its shape.
    pub(super) fn events_over_layer(&self) -> Element<'_, Message> {
        let room = self.chord_room();
        let main = self.sess.arr.is_none() && self.sess.page.is_none();
        let at = self.events_over_at(room).filter(|_| main);
        // The lane's top left in the window (the history's timeline is wider than the rail).
        let side = if self.hist.rewind.is_some() { self.rewind_width() - theme::RAIL_W } else { 0.0 };
        let left = self.canvas_origin().0 + side + crate::model::viewport::GUTTER;
        let y = super::tool_row::TOP + self.key_panel_h() + PAD - LOOP_STRIP_H;
        let (x, w) = at.map_or((left, 0.0), |(x, w)| (left + x, w));
        let picked = at.is_some();
        let what = if picked { format!("{}\n", self.events_hint()) } else { String::new() };
        let apply_words = format!(
            "{what}apply the loop (enter): its curves become automation everywhere, chords chosen in it the next part; more than one kind of thing in it, a menu (controller data no matrix row reads is shown, not applied)"
        );
        let apply = loop_link(true, "apply", picked.then_some(EventsMsg::Apply), apply_words);
        // Made only while the menu is open (it reads the loop's contents).
        let items = if self.events.menu { self.events_menu_items() } else { Vec::new() };
        let menu = (!items.is_empty()).then(|| crate::ui::menu::panel(crate::ui::menu::list(items, None, 320.0, 200.0)));
        let more = loop_link(false, "more", picked.then_some(EventsMsg::Menu(!self.events.menu)), "every way to apply what the loop holds".into());
        let more = crate::ui::popover::anchored(more, menu, crate::ui::popover::Align::Start, Message::Events(EventsMsg::Menu(false)));
        // (No width while no part plays or the loop holds no curves.)
        let part = self.events_part_name().filter(|_| picked).map(to_part);
        let part_on = part.is_some();
        let part = loop_link(false, part.unwrap_or_default(), part_on.then_some(EventsMsg::ToPart), format!("its curves for this part alone ({TO_PART_KEY})"));
        let part = container(part).width(if part_on { Length::Shrink } else { Length::Fixed(0.0) }).clip(true);
        let cancel = loop_link(false, "cancel", picked.then_some(EventsMsg::Clear), "let the loop go (esc)".into());
        let long = text(self.events_loop_length()).type_size(theme::TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None);
        let part = row![part, space().width(if part_on { LOOP_STRIP_GAP } else { 0.0 })];
        let line = row![apply, row![part, more], cancel, space().width(Length::Fill), long].spacing(LOOP_STRIP_GAP).align_y(Alignment::Center);
        let line = iced::widget::mouse_area(container(line).padding([0.0, LOOP_STRIP_PAD]).center_y(Length::Fill))
            .on_enter(Message::Events(EventsMsg::Over(true)))
            .on_exit(Message::Events(EventsMsg::Over(false)));
        let strip = container(line)
            .width(w)
            .height(LOOP_STRIP_H)
            .clip(true)
            .id(LOOP_STRIP_ID)
            .style(|_| container::Style {
                background: Some(iced::Background::Color(theme::secondary_ground())),
                border: iced::Border { radius: iced::border::top(4.0), ..iced::Border::default() },
                ..container::Style::default()
            });
        // The tooltip (see `tips`): after its delay, while no loop is picked.
        let tip_on = main
            && !picked
            && self.events.region.is_none()
            && self.tips.hover.is_some_and(|(o, i, since)| {
                o == super::margin::Owner::Events && i == super::tips::Item::Lane && since.elapsed() >= super::tips::DELAY
            });
        let tip_w = PICK_TIP.chars().count() as f32 * 6.2 + 18.0;
        let tip = container(text(PICK_TIP).type_size(theme::CAPTION).color(theme::text()).wrapping(text::Wrapping::None))
            .padding([3, 8])
            .style(theme::popover);
        let tip = container(tip).width(if tip_on { Length::Shrink } else { Length::Fixed(0.0) }).clip(true);
        iced::widget::stack![
            pin(strip).x(x).y(y).width(Length::Fill).height(Length::Fill),
            pin(tip).x(left + (room - tip_w).max(0.0)).y(y).width(Length::Fill).height(Length::Fill),
        ]
        .into()
    }

    /// A category's dot: filled in its colour while on, a ring while off; audio in, while the
    /// input is tapped, a thin halo round it ("listening").
    fn events_dot(&self, c: Cat) -> Element<'_, Message> {
        let on = self.events.mem.is_on(c);
        let ink = cat_ink(c);
        let listening = c == Cat::Audio && self.events.audio.listening;
        let dot = container(space()).width(7).height(7).style(move |_| container::Style {
            background: on.then_some(iced::Background::Color(ink)),
            border: iced::Border { color: if on { ink } else { theme::text_faint() }, width: 1.0, radius: 4.0.into() },
            ..container::Style::default()
        });
        let halo = container(dot).center(11).style(move |_| container::Style {
            border: iced::Border { color: if listening { theme::fade(ink, 0.6) } else { iced::Color::TRANSPARENT }, width: 1.0, radius: 6.0.into() },
            ..container::Style::default()
        });
        let b = button(container(halo).center(DOT)).padding(0).style(theme::icon_button(false)).on_press(Message::Events(EventsMsg::Toggle(c.index())));
        let kept = &self.events.mem.audio;
        let state = match (on, c) {
            (true, Cat::Audio) if listening => format!(
                "listening to the input, {:.0} s kept ({:.1} mb) · click: off, forgets it",
                kept.total_secs(),
                kept.bytes() as f64 / 1e6
            ),
            (true, Cat::Audio) if self.devices.cfg.input.is_none() => "on, but no input device is chosen (settings → audio)".into(),
            (true, _) => "kept · click: off, forgets it".into(),
            (false, _) => "off · click: keep".into(),
        };
        let words = format!("{}: {} ({state})", c.word(), c.tip());
        let tip = container(text(words).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        tooltip(b, tip, tooltip::Position::Bottom).gap(4).into()
    }
}

/// The key that applies the loop's curves to the part playing.
const TO_PART_KEY: &str = if cfg!(target_os = "macos") { "⌘ return" } else { "ctrl enter" };

/// The link's words for part `name`.
fn to_part(name: &str) -> String {
    format!("to part {name}")
}

/// "apply" (`main`: a checkmark in the accent before it) or "cancel" on a picked loop's strip:
/// plain words, brighter under the pointer.
fn loop_link<'a>(main: bool, word: impl text::IntoFragment<'a>, m: Option<EventsMsg>, words: String) -> Element<'a, Message> {
    let word = text(word).type_size(theme::TEXT_SM).wrapping(text::Wrapping::None);
    let mut face = row![].spacing(CHECK_GAP).align_y(Alignment::Center);
    if main {
        face = face.push(icon(Icon::Check, CHECK, theme::accent()));
    }
    let btn = button(container(face.push(word)).center_y(Length::Fill)).height(LOOP_STRIP_H).padding(0).style(move |_, status| button::Style {
        background: None,
        text_color: match status {
            button::Status::Hovered | button::Status::Pressed => theme::text(),
            _ if main => theme::fade(theme::text(), 0.85),
            _ => theme::text_dim(),
        },
        ..button::Style::default()
    });
    let tip = container(text(words).type_size(theme::CAPTION)).padding([4, 8]).max_width(360).style(theme::popover);
    tooltip(btn.on_press_maybe(m.map(Message::Events)), tip, tooltip::Position::Top).gap(4).into()
}

/// `beats` (quarter notes) in bars and beats of `bar` and `beat` quarters: "2 bars 1 beat".
fn bars_beats(beats: f64, (bar, beat): (f64, f64)) -> String {
    let beat = beat.max(1e-9);
    let per = (bar / beat).round().max(1.0);
    let all = (beats / beat * 100.0).round() / 100.0;
    let bars = (all / per).floor();
    let rest = ((all - bars * per) * 100.0).round() / 100.0;
    let word = |n: f64, one: &str| format!("{n} {one}{}", if n == 1.0 { "" } else { "s" });
    match (bars > 0.0, rest > 0.0) {
        (true, true) => format!("{} {}", word(bars, "bar"), word(rest, "beat")),
        (true, false) => word(bars, "bar"),
        _ => word(rest, "beat"),
    }
}

/// How big a message's pill is, its words cut to `room`.
pub(super) fn pill_size(words: &str, room: f32) -> iced::Size {
    iced::Size::new((theme::text_w(words, theme::TEXT_SM) + 2.0 * PILL_PAD_X + 2.0).min(room), theme::TEXT_SM * 1.3 + 10.0)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod switch_tests;
