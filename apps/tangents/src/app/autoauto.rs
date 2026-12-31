//! Auto-automate™: move a control in the inspector (or the hotspots panel) and a little
//! oscilloscope lane opens under its row, drawing what the hand did against the beat; pick a
//! piece of it and it loops at once; keep it and it becomes a matrix take that loops that piece.
//! Not in the app for now: [`AUTO_AUTOMATE_AVAILABLE`] is false, so nothing here happens and
//! nothing offers it. Available, it is on by default, switched in look & feel (and from a
//! control's automation menu); off, nothing here happens. The arithmetic is `model::autoauto`, the drawing `ui::scope_lane`.
//!
//! **Which controls.** The sliders, faders and xy pads of the inspector's rows (and of the same
//! rows in the hotspots panel) that the matrix can reach (see `context::control_targets`): the
//! synth's pads and faders, the drum sampler's levels and the chosen pad's, the effects' pads
//! and sliders, and so on; moved by the pointer (a press and drag, or the wheel); the stepped
//! ones too (aux solo's switch, tg-synth's waves, the effects' toggles and choices: kept in whole
//! steps, see `model::autoauto`). Not mutes, the chord or part blocks (a chord take records
//! those, see `sections`), not the canvas' or the look's sliders, not a gamepad's, a
//! controller's or the phone's movement. A row's controls send their messages wrapped in
//! [`Message::InRow`](super::Message::InRow), so the lane knows which row to open under.
//!
//! **Capturing.** The lane opens at the control's first real change (a press alone does
//! nothing) and records its value(s) against beats while the control is held, touched again or
//! wheeled, a flat line while it rests in the hand; it stops [`GRACE`] after the last let go
//! (trimmed back to that let go). Playing, the beats are the song's (the raster follows its
//! beats and bars, counted straight on across its loop); stopped, a free clock at the project's
//! tempo starts on a bar line at the first movement. At `model::autoauto::CAP_BARS` bars it
//! stops and says so. The control changes the sound as always: the edit is the usual undo step.
//!
//! **Then** the lane waits for a pick: a click or drag on its upper half picks beats, on its
//! lower half bars; the pick loops at once (the parameter follows it live, through a live
//! connection of the matrix, so it sounds playing or stopped, and the control moves with it).
//! Its handles resize it, its body shifts it. ✓ keeps it: what the hand did is taken back and a
//! curve with a row looping the piece (`matrix::Cycle`) is put on the parameter (an xy pad: one
//! per axis), replacing an earlier auto-automate row on it (other rows stay), one undo step
//! "auto automate · <parameter>". It is then in the control's automation menu and the matrix
//! like any take. ✕ discards: the value goes back to where it was before the first movement
//! (the hand's steps undone and forgotten). With no pick, the lane fades [`FADE`] after the
//! capture stopped (not while the pointer is on it) and the movement stays as the ordinary
//! edit it was. Moving another control closes the lane (a loop being previewed stops; nothing
//! is undone); so does any other edit, an undo or a redo. Touching the same control again
//! after the capture stopped starts a new capture in the same lane.

use crate::ui::theme::Typeset as _;
use super::hotspots::HotMsg;
use super::mixer::MixMsg;
use super::{Message, Tangents};
use crate::model::autoauto::{self as aa, Capture, Region, Unwrap};
use crate::model::matrix::{Cycle, Source, Target, What};
use crate::model::mix::Channel;
use crate::model::movement as mv;
use crate::ui::icons::{Icon, icon};
use crate::ui::scope_lane::{self, Lane, LaneInput};
use crate::ui::theme;
use iced::widget::{button, column, container, row, space, text, tooltip};
use iced::{Alignment, Element, Length};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Whether the app has auto-automate at all. False: it is off whatever the prefs say (what they
/// say is read and kept), a chosen chord starts no take (see `sections`; the events lane keeps
/// the chords), and its row in the settings, its entry in a control's automation menu and its
/// look steps are gone. True brings all of it back as it was.
pub const AUTO_AUTOMATE_AVAILABLE: bool = false;

/// After the last let go, the capture goes on this long for a touch again (then it stops).
pub const GRACE: Duration = Duration::from_millis(900);
/// With nothing picked, the lane fades this long after the capture stopped.
pub const FADE: Duration = Duration::from_secs(5);
const OPEN: Duration = Duration::from_millis(180);
const CLOSE: Duration = Duration::from_millis(240);
/// The ease of the time axis' rescaling (seconds).
const EASE: f64 = 0.12;
/// A curve made from a pick is thinned to within this of the travel.
const THIN: f32 = 0.004;

/// The row a control's message came from: its key (see `hotspots::row_key`), whether in the
/// hotspots panel, and its channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowAt {
    pub key: String,
    pub hot: bool,
    pub ch: Channel,
}

/// Where a bound control sits, for its lane (see `bind`): an inspector row (or the same row in
/// the hotspots panel), or a popup (its key starts with [`POPUP`]; its channel gives the lane its
/// colour).
pub type HostAt = RowAt;

/// The keys of popups as hosts.
pub const POPUP: &str = "popup · ";

/// The keys of the mixer's strips as hosts (their lane opens under the strips, see
/// [`Tangents::auto_slot_for`]).
pub const MIXER: &str = "mixer · ";

/// The keys of the controls outside rows that have a place of their own for their lane (the
/// inspector head's sends pad, the variance pad): `place · <what>`.
pub const PLACE: &str = "place · ";

impl RowAt {
    /// Popup `name` as a host, its lane in channel `ch`'s colour.
    pub fn popup(name: &str, ch: Channel) -> RowAt {
        RowAt { key: format!("{POPUP}{name}"), hot: false, ch }
    }

    /// Channel `ch`'s mixer strip (its channel key `chan`, see `hotspots::chan_key`) as a host:
    /// its volume, its pan, the pan's popover.
    pub fn strip(chan: &str, ch: Channel) -> RowAt {
        RowAt { key: format!("{MIXER}{chan}"), hot: false, ch }
    }

    /// Place `name` (outside the rows: the inspector head, the variance section) as a host.
    pub fn place(name: &str, ch: Channel) -> RowAt {
        RowAt { key: format!("{PLACE}{name}"), hot: false, ch }
    }
}

#[derive(Debug, Clone)]
pub enum AutoMsg {
    Lane(LaneInput),
    Keep,
    Discard,
}

/// A control's touch, as auto-automate reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Press,
    Move,
    Release,
    Wheel,
}

/// A press with nothing moved yet.
#[derive(Debug)]
struct Armed {
    row: RowAt,
    targets: Vec<Target>,
    links: Vec<Vec<Target>>,
    rest: Vec<f32>,
    history: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stage {
    /// Recording: `held` while the control is held; `released`: the last let go (time, beat).
    Capturing { held: bool, released: Option<(Instant, f64)> },
    /// Stopped (since then): waiting for a pick, or a pick looping.
    Stopped { since: Instant },
}

/// The lane open (see the module notes).
#[derive(Debug)]
pub struct AutoLane {
    pub row: RowAt,
    /// Per axis, its first target (what the capture reads), and all it moves (a slider on
    /// several selected shapes: each of them; kept as one row with a link each).
    pub targets: Vec<Target>,
    pub links: Vec<Vec<Target>>,
    /// The parameters' short names (per axis).
    pub names: Vec<String>,
    pub cap: Capture,
    pub stage: Stage,
    pub region: Option<Region>,
    /// The loop previewed: its cells (per axis) and when it began.
    preview: Option<(Vec<Arc<AtomicU32>>, Instant)>,
    /// The undo history's length before the first movement, and when the capture stopped.
    history: usize,
    after: usize,
    /// The free clock's start (the first movement), and the song's clock while playing.
    t0: Instant,
    song: Option<Unwrap>,
    opened: Instant,
    closing: Option<Instant>,
    /// The time axis shown (eased towards the capture's span) and when it was eased.
    span: (f64, f64),
    eased: Instant,
    hover: bool,
    /// The beam head now (capture beats).
    head: Option<f64>,
    /// The loop as it was when its body was taken (a drag shifts it from there).
    drag_from: Option<Region>,
}

#[derive(Debug)]
pub struct AutoState {
    /// [`AUTO_AUTOMATE_AVAILABLE`]; the feature's own tests set it.
    pub available: bool,
    pub lane: Option<AutoLane>,
    /// The row the message being handled came from (see the module notes).
    row: Option<RowAt>,
    armed: Option<Armed>,
    /// The clock moved on by this much (tests and the look-only instance).
    pub skew: Duration,
    /// A lane opened in a scrolling panel waits to be scrolled into view (see
    /// [`Tangents::auto_reveal`]), once the hand has let go (`let_go`) or the capture stopped.
    reveal: bool,
    let_go: bool,
}

impl Default for AutoState {
    fn default() -> AutoState {
        AutoState {
            available: AUTO_AUTOMATE_AVAILABLE,
            lane: None,
            row: None,
            armed: None,
            skew: Duration::ZERO,
            reveal: false,
            let_go: false,
        }
    }
}

/// The inspector's (and the hotspots panel's) scrolling list, and the open lane's slot in it.
pub const INSPECTOR_SCROLL: &str = "tangents-inspector";
pub const AUTO_SLOT: &str = "tangents-auto-slot";
/// Room left under a lane scrolled into view.
const REVEAL_MARGIN: f32 = 8.0;

/// The scroll offset that brings a lane into view: a list `view_h` high scrolled to `offset`, the
/// lane's slot `top` from the list's top (unscrolled), the lane `h` high once open. `None`: it is
/// in view already. Only ever scrolls as far as needed (down to show its bottom, or up to its top).
pub fn reveal_offset(view_h: f32, offset: f32, top: f32, h: f32) -> Option<f32> {
    let bottom = top + h + REVEAL_MARGIN;
    if top < offset {
        Some((top - REVEAL_MARGIN).max(0.0))
    } else if bottom > offset + view_h {
        // Not past its top (a lane taller than the list shows its top).
        Some((bottom - view_h).min(top - REVEAL_MARGIN).max(0.0))
    } else {
        None
    }
}

/// Finds the inspector's list and the open lane's slot, then scrolls the list so the lane shows
/// (see [`reveal_offset`]); nothing if the slot is not in the list.
struct Reveal {
    h: f32,
    list: Option<(iced::Rectangle, iced::Rectangle, iced::Vector)>,
    slot: Option<iced::Rectangle>,
}

impl iced::advanced::widget::Operation for Reveal {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::advanced::widget::Id>,
        bounds: iced::Rectangle,
        content: iced::Rectangle,
        translation: iced::Vector,
        _state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if id == Some(&iced::advanced::widget::Id::new(INSPECTOR_SCROLL)) {
            self.list = Some((bounds, content, translation));
        }
    }

    fn container(&mut self, id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle) {
        if id == Some(&iced::advanced::widget::Id::new(AUTO_SLOT)) {
            self.slot = Some(bounds);
        }
    }

    fn finish(&self) -> iced::advanced::widget::operation::Outcome<()> {
        use iced::advanced::widget::operation::{Outcome, scrollable};
        let (Some((list, content, t)), Some(slot)) = (self.list, self.slot) else { return Outcome::None };
        // Only a slot inside the list (the inspector head's is above it).
        if slot.y < content.y || slot.y > content.y + content.height {
            return Outcome::None;
        }
        match reveal_offset(list.height, t.y, slot.y - content.y, self.h) {
            Some(y) => Outcome::Chain(Box::new(scrollable::scroll_to(
                iced::advanced::widget::Id::new(INSPECTOR_SCROLL),
                scrollable::AbsoluteOffset { x: None, y: Some(y) },
            ))),
            None => Outcome::None,
        }
    }
}

/// `m`'s touch, if it is a slider's or a pad's (through the hotspots panel's `Via` too).
fn touch_of(m: &Message) -> Option<Touch> {
    match m {
        Message::Bound(e) => e.touch(),
        Message::Hot(HotMsg::Via(_, inner)) => touch_of(inner),
        _ => None,
    }
}

fn eased(t: Instant, now: Instant, d: Duration) -> f32 {
    let f = (now.saturating_duration_since(t).as_secs_f32() / d.as_secs_f32()).clamp(0.0, 1.0);
    // Ease out.
    1.0 - (1.0 - f) * (1.0 - f)
}

impl AutoLane {
    /// 0 … 1: how far open it is now.
    pub fn openness(&self, now: Instant) -> f32 {
        match self.closing {
            Some(t) => 1.0 - eased(t, now, CLOSE),
            None => eased(self.opened, now, OPEN),
        }
    }

    pub fn capturing(&self) -> bool {
        matches!(self.stage, Stage::Capturing { .. })
    }
}

impl Tangents {
    /// Whether auto-automate is on: the app has it, and it is not switched off (see `look_feel`).
    pub(super) fn auto_on(&self) -> bool {
        self.auto.available && !self.look.prefs.auto_automate_off
    }

    fn auto_now(&self) -> Instant {
        Instant::now() + self.auto.skew
    }

    /// Whether the lane animates (frames wanted): capturing, opening or closing, its time axis
    /// still easing, or a pick's loop previewed (it moves the control, playing or stopped).
    /// Waiting for a pick (the pointer resting on it, or until it fades) nothing on it moves.
    pub(super) fn auto_live(&self) -> bool {
        let now = self.auto_now();
        self.auto.lane.as_ref().is_some_and(|l| {
            l.capturing() || l.closing.is_some() || l.openness(now) < 1.0 || !l.cap.eased(l.span) || l.preview.is_some()
        })
    }

    /// The lane just opened in the inspector (or the hotspots panel), scrolled into view once the
    /// hand has let go of the control (a release, or the capture stopped: never under a pointer
    /// still dragging a pad): the scroll it needs, as a task; none when nothing waits.
    pub(super) fn auto_reveal(&mut self) -> Option<iced::Task<Message>> {
        let lane = self.auto.lane.as_ref()?;
        if !self.auto.reveal || !(self.auto.let_go || !lane.capturing()) {
            return None;
        }
        self.auto.reveal = false;
        let op = Reveal { h: scope_lane::HEIGHT + GAP, list: None, slot: None };
        Some(iced::advanced::widget::operate(op).discard())
    }

    /// A message from a row: unwrapped, its row noted for this message only.
    pub(super) fn auto_unwrap(&mut self, m: Message) -> Message {
        match m {
            // A bound control carries its host (see `bind`).
            Message::Bound(e) => {
                self.auto.row = e.host.clone();
                Message::Bound(e)
            }
            Message::InRow(row, inner) => {
                let inner = self.auto_unwrap(*inner);
                self.auto.row = Some(row);
                inner
            }
            m => {
                self.auto.row = None;
                m
            }
        }
    }

    /// Before a message is handled: a control's touch from a row arms (or resumes) a capture;
    /// another control's closes the lane; an undo or redo closes it.
    pub(super) fn auto_before(&mut self, m: &Message) -> Option<(Touch, Vec<Target>)> {
        if matches!(m, Message::Undo | Message::Redo) {
            self.auto_close(false);
        }
        let row = self.auto.row.take()?;
        if !self.auto_on() || self.movement.taking() || self.ctx.picking.is_some() {
            return None;
        }
        let touch = touch_of(m)?;
        let (press, None) = super::movement::as_press(m)? else { return None };
        let skip = |t: &Target| matches!(t.what, What::Perf { .. } | What::Chord | What::Part);
        // Per axis all it moves: a bound control's axes (see `bind`), else one target each.
        let links: Vec<Vec<Target>> = match super::bind::bound_in(m) {
            Some(e) => e.axes.clone(),
            None => self.control_targets(&press)?.into_iter().map(|t| vec![t]).collect(),
        };
        let links: Vec<Vec<Target>> = links.into_iter().filter(|a| a.first().is_some_and(|t| !skip(t))).collect();
        let targets: Vec<Target> = links.iter().filter_map(|a| a.first().cloned()).collect();
        if targets.is_empty() {
            return None;
        }
        if !matches!(touch, Touch::Press | Touch::Wheel) {
            return Some((touch, targets));
        }
        let same = self.auto.lane.as_ref().filter(|l| l.closing.is_none() && l.links == links && l.row == row);
        if let Some(l) = same
            && l.capturing()
        {
            // Touched again within the grace: the capture goes on.
            if let Some(AutoLane { stage: Stage::Capturing { held, .. }, .. }) = &mut self.auto.lane {
                *held = true;
            }
            return Some((touch, targets));
        }
        // Another control, or this one after its capture stopped: a new capture is armed; at its
        // first movement the lane goes (see `auto_open`).
        self.auto.armed = None;
        let rest = targets.iter().map(|t| self.target_travel(t).unwrap_or(0.5)).collect();
        let history = self.studio.engine.undo_history().len();
        self.auto.armed = Some(Armed { row, targets: targets.clone(), links, rest, history });
        Some((touch, targets))
    }

    /// After a message was handled: the capture follows the control (opening the lane at its
    /// first real change), a let go starts the grace.
    pub(super) fn auto_after(&mut self, touch: Option<(Touch, Vec<Target>)>) {
        let Some((touch, targets)) = touch else { return };
        let now = self.auto_now();
        if let Some(a) = self.auto.armed.take_if(|a| a.targets == targets) {
            let values: Vec<f32> = a.targets.iter().zip(&a.rest).map(|(t, r)| self.target_travel(t).unwrap_or(*r)).collect();
            if values.iter().zip(&a.rest).any(|(v, r)| (v - r).abs() > 1e-4) {
                self.auto_open(a, now);
            } else if !matches!(touch, Touch::Release | Touch::Wheel) {
                self.auto.armed = Some(a);
                return;
            }
        }
        let Some(lane) = self.auto.lane.as_ref().filter(|l| l.targets == targets && l.capturing()) else { return };
        let _ = lane;
        let beat = self.auto_beat(now);
        self.auto_sample(beat);
        self.auto.let_go |= touch == Touch::Release;
        if matches!(touch, Touch::Release | Touch::Wheel)
            && let Some(AutoLane { stage: Stage::Capturing { held, released }, .. }) = &mut self.auto.lane
        {
            *held = false;
            *released = Some((now, beat));
        }
    }

    /// The lane opens on `a`'s row: the capture begins (its first point the rest, the second
    /// the value now).
    fn auto_open(&mut self, a: Armed, now: Instant) {
        // The lane open goes (a loop being previewed stops, nothing is undone).
        self.auto_close(true);
        let playing = self.player.is_playing();
        let song = self.arrangement_beats();
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let bar = self.studio.ticks_per_bar() as f64 / tpq;
        let beat = self.studio.ticks_per_beat() as f64 / tpq;
        let (origin, unwrap) = if playing {
            let mut u = Unwrap::new(self.lap_beats());
            (u.beats(self.song_beat()), Some(u))
        } else {
            (0.0, None)
        };
        let mut rest = [0.5f32; 2];
        for (k, r) in a.rest.iter().take(2).enumerate() {
            rest[k] = *r;
        }
        let mut cap = Capture::new(a.targets.len(), rest, origin, playing, song, bar, beat);
        // A choice, a switch, a stepper: kept in whole steps (see `model::autoauto`).
        for (k, t) in a.targets.iter().take(2).enumerate() {
            cap = cap.stepped(k, self.target_steps(t));
        }
        let names = a.targets.iter().map(|t| self.param_short(t)).collect();
        let span = cap.span();
        // In a scrolling panel, the lane is brought into view once the hand lets go.
        self.auto.reveal = !a.row.key.starts_with(POPUP) && !a.row.key.starts_with(MIXER) && !a.row.key.starts_with(PLACE);
        self.auto.let_go = false;
        self.auto.lane = Some(AutoLane {
            row: a.row,
            targets: a.targets,
            links: a.links,
            names,
            cap,
            stage: Stage::Capturing { held: true, released: None },
            region: None,
            preview: None,
            history: a.history,
            after: 0,
            t0: now,
            song: unwrap,
            opened: now,
            closing: None,
            span,
            eased: now,
            hover: false,
            head: Some(0.0),
            drag_from: None,
        });
        self.auto_sample(0.0);
    }

    /// `t`'s number of whole steps as the matrix moves it (0: continuous).
    pub(super) fn target_steps(&self, t: &Target) -> u32 {
        match self.resolve_target(t).map(|r| r.range) {
            Ok(soundcraft_mix::ModRange::Steps { min, max }) => (max - min).abs().round() as u32,
            _ => 0,
        }
    }

    /// The song's position now, beats from the arrangement's start (within its loop).
    pub(super) fn song_beat(&self) -> f64 {
        self.studio.ticks_at(self.player.position()) as f64 / soundcraft_time::TICKS_PER_QUARTER as f64
    }

    /// The capture's beat now: the song's (counted on from the first movement) while it plays,
    /// else the free clock's.
    fn auto_beat(&mut self, now: Instant) -> f64 {
        let playing = self.player.is_playing();
        let pos = self.song_beat();
        let bpm = self.studio.bpm().max(1.0);
        let Some(l) = &mut self.auto.lane else { return 0.0 };
        match &mut l.song {
            Some(u) if playing => u.beats(pos) - l.cap.origin,
            _ => now.saturating_duration_since(l.t0).as_secs_f64() * bpm / 60.0,
        }
    }

    /// One point of the capture at `beat`: the control's value(s) now.
    fn auto_sample(&mut self, beat: f64) {
        let Some(l) = &self.auto.lane else { return };
        let mut v = l.cap.rest;
        for (k, t) in l.targets.iter().take(2).enumerate() {
            if let Some(x) = self.target_travel(t) {
                v[k] = x;
            }
        }
        let Some(l) = &mut self.auto.lane else { return };
        if l.cap.push(beat, v) {
            l.head = Some(beat);
        }
    }

    /// Each tick: the capture records holding still and stops after the grace; the loop
    /// previewed moves its parameter; the lane fades with nothing picked; it eases and closes.
    pub(super) fn auto_tick(&mut self) {
        let Some(l) = &self.auto.lane else { return };
        let now = self.auto_now();
        if let Some(t) = l.closing {
            if now.saturating_duration_since(t) >= CLOSE {
                self.auto.lane = None;
            }
            return;
        }
        // Another edit, an undo or a redo since it stopped: it goes.
        if !l.capturing() && self.studio.engine.undo_history().len() != l.after {
            self.auto_close(false);
            return;
        }
        match l.stage {
            Stage::Capturing { held, released } => {
                let beat = self.auto_beat(now);
                self.auto_sample(beat);
                let full = self.auto.lane.as_ref().is_some_and(|l| l.cap.full);
                let done = released.filter(|(t, _)| !held && now.saturating_duration_since(*t) >= GRACE);
                if full || done.is_some() {
                    self.auto_stop(now, done.map(|d| d.1));
                }
            }
            Stage::Stopped { since } => {
                if l.region.is_none() && !l.hover && now.saturating_duration_since(since) >= FADE {
                    self.auto_close(false);
                    return;
                }
                self.auto_play(now);
            }
        }
        if let Some(l) = &mut self.auto.lane {
            let target = l.cap.span();
            let dt = now.saturating_duration_since(l.eased).as_secs_f64();
            let k = 1.0 - (-dt / EASE).exp();
            l.span = (l.span.0 + (target.0 - l.span.0) * k, l.span.1 + (target.1 - l.span.1) * k);
            l.eased = now;
        }
    }

    /// The capture stops (at the last let go, `until`, if given: what came after is dropped).
    fn auto_stop(&mut self, now: Instant, until: Option<f64>) {
        let after = self.studio.engine.undo_history().len();
        let Some(l) = &mut self.auto.lane else { return };
        if let Some(u) = until {
            let last = [0, 1].map(|k| l.cap.value_at(k, u));
            l.cap.points.retain(|p| p.0 <= u);
            l.cap.push(u, last);
        }
        l.stage = Stage::Stopped { since: now };
        l.after = after;
        l.head = None;
    }

    /// The loop previewed: its cells set to where the loop is now, the beam head with it.
    fn auto_play(&mut self, now: Instant) {
        let playing = self.player.is_playing();
        let pos = self.song_beat();
        let bpm = self.studio.bpm().max(1.0);
        let Some(l) = &mut self.auto.lane else { return };
        let (Some(r), Some((cells, began))) = (l.region, &l.preview) else { return };
        let phase = match &mut l.song {
            Some(u) if playing => aa::loop_phase(&l.cap, r, u.beats(pos)),
            _ if playing => aa::loop_phase(&l.cap, r, pos),
            _ => (now.saturating_duration_since(*began).as_secs_f64() * bpm / 60.0).rem_euclid(r.beats().max(1e-9)),
        };
        for (k, c) in cells.iter().enumerate() {
            c.store(aa::loop_value(&l.cap, r, k, phase).to_bits(), Ordering::Relaxed);
        }
        l.head = Some(r.from + phase);
    }

    /// Where the loop previewed has target `t` now (travel), if it has it.
    pub(super) fn auto_preview_travel(&self, t: &Target) -> Option<f32> {
        let l = self.auto.lane.as_ref()?;
        let (cells, _) = l.preview.as_ref()?;
        let k = l.links.iter().position(|a| a.contains(t))?;
        Some(soundcraft_mix::live_value(cells.get(k)?))
    }

    /// The lane closes (animated): a loop previewed stops, nothing is undone. `now`: at once.
    fn auto_close(&mut self, at_once: bool) {
        self.auto.armed = None;
        let now = self.auto_now();
        self.auto_unpreview();
        if at_once {
            self.auto.lane = None;
        } else if let Some(l) = &mut self.auto.lane
            && l.closing.is_none()
        {
            l.closing = Some(now);
            l.head = None;
        }
    }

    /// Switched off: the lane goes at once.
    pub(super) fn auto_close_now(&mut self) {
        self.auto_close(true);
    }

    fn auto_unpreview(&mut self) {
        if let Some(l) = &mut self.auto.lane
            && l.preview.take().is_some()
        {
            self.matrix.preview.clear();
            // Shapes tried under the loop play and show as the matrix has them again.
            self.set_overlay(Vec::new());
            self.apply_matrix();
        }
    }

    pub(super) fn auto_msg(&mut self, m: AutoMsg) {
        match m {
            AutoMsg::Lane(input) => self.auto_lane_input(input),
            AutoMsg::Keep => self.auto_keep(),
            AutoMsg::Discard => self.auto_discard(),
        }
    }

    fn auto_lane_input(&mut self, input: LaneInput) {
        let now = self.auto_now();
        let Some(l) = self.auto.lane.as_mut().filter(|l| l.closing.is_none()) else { return };
        match input {
            LaneInput::Scroll(_) | LaneInput::Now | LaneInput::Idle(_) => return,
            LaneInput::Hover(on) => {
                l.hover = on;
                // Leaving it starts the fade's wait again.
                if !on && let Stage::Stopped { since } = &mut l.stage {
                    *since = now;
                }
                return;
            }
            LaneInput::Release => {
                l.drag_from = None;
                return;
            }
            _ if l.capturing() => return,
            LaneInput::Pick { a, b, bars } => {
                let unit = if bars { l.cap.bar } else { l.cap.beat };
                l.region = Some(aa::span_pick(&l.cap, a, b, unit));
            }
            LaneInput::Grip { grip, to, free } => {
                let Some(r) = l.region else { return };
                // The body moves from where it was when the drag began.
                let r = if grip == aa::Grip::Body { *l.drag_from.get_or_insert(r) } else { r };
                l.region = Some(aa::moved(&l.cap, r, grip, to, free));
            }
        }
        self.auto_preview_start(now);
        self.auto_overlay();
    }

    /// The loop starts sounding (if it is not already): a live cell per axis on its target.
    fn auto_preview_start(&mut self, now: Instant) {
        let Some(l) = &mut self.auto.lane else { return };
        if l.preview.is_some() {
            return;
        }
        let cells: Vec<Arc<AtomicU32>> = (0..l.targets.len()).map(|k| super::movement::mod_cell(l.cap.value_at(k, l.cap.end()))).collect();
        self.matrix.preview = l.links.iter().zip(&cells).flat_map(|(a, c)| a.iter().map(|t| (t.clone(), Arc::clone(c)))).collect();
        l.preview = Some((cells, now));
        self.auto_play(now);
        self.apply_matrix();
        self.auto_overlay();
    }

    /// The loop picked as the rows a keep would make on the targets the app renders (canvas
    /// shapes' values, see `shape_targets`): laid over the matrix so the shapes play and show
    /// the loop at once (rendered again, out of the history, as the pick changes).
    fn auto_overlay(&mut self) {
        let Some(l) = &self.auto.lane else { return };
        let Some(r) = l.region.filter(|_| l.preview.is_some()) else { return };
        if !l.links.iter().flatten().any(|t| self.io_kind(t) == super::bind::IoKind::Rendered) {
            return;
        }
        let lp = aa::as_loop(&l.cap, r);
        let m = &self.projects.meta.matrix;
        let overlay = l
            .links
            .iter()
            .enumerate()
            .filter(|(_, a)| a.iter().any(|t| self.io_kind(t) == super::bind::IoKind::Rendered))
            .filter_map(|(k, a)| {
                let stroke = lp.curves.get(k).and_then(|pts| mv::stroke(&mv::thin(pts, THIN)))?;
                let mut row = crate::model::matrix::Row::new(0, Source::Curve { id: u64::MAX }, a.clone());
                row.cycle = Some(Cycle { beats: lp.beats, at: lp.at });
                Some(super::shape_targets::Overlay { row, strokes: vec![stroke], replaces: earlier_takes(m, a).into_iter().map(|x| x.0).collect() })
            })
            .collect();
        self.set_overlay(overlay);
    }

    /// The hand's steps since the capture began taken back and forgotten.
    fn auto_take_back(&mut self, history: usize) {
        let mut guard = 0;
        while self.studio.engine.undo_history().len() > history && self.studio.engine.can_undo() && guard < 256 {
            self.history(false);
            guard += 1;
        }
        self.drop_redo();
        // The app as the document now is (the canvas's shapes under its restored mark), before
        // anything is made on top of it.
        self.sync();
    }

    /// ✓: the loop kept as a matrix take on the control (see the module notes).
    fn auto_keep(&mut self) {
        let Some(l) = &self.auto.lane else { return };
        let Some(r) = l.region.filter(|_| !l.capturing()) else { return };
        let lp = aa::as_loop(&l.cap, r);
        let (links, names, history) = (l.links.clone(), l.names.clone(), l.history);
        let (targets, rest) = (l.targets.clone(), l.cap.rest);
        self.auto_unpreview();
        self.auto_take_back(history);
        self.row_mutes_back(&targets, &rest);
        let title = if names.len() > 1 { super::movement::common_prefix(&names) } else { names[0].clone() };
        let what = format!("auto-automate · {}", title.trim());
        let takes = links.into_iter().zip(names).enumerate().map(|(k, (a, n))| LoopTake { links: a, name: n, curve: lp.curves.get(k).cloned(), cycle: Cycle { beats: lp.beats, at: lp.at } }).collect();
        self.put_loop_takes(&what, takes, &[]);
        self.auto_close(false);
    }

    /// Loops as auto-automate keeps them, one undo step `what` (the events lane applies its
    /// loops this way too, see `events`): per take, an earlier auto-automate take on its targets
    /// goes (other rows stay), and its curve goes on them, cycling.
    ///
    /// `parts`: the song parts they are tied to (none: they always count). They replace only
    /// earlier takes tied alike; one tied to more parts goes on in the others.
    pub(super) fn put_loop_takes(&mut self, what: &str, takes: Vec<LoopTake>, parts: &[u64]) {
        let free: Vec<bool> = takes.iter().map(|t| t.links.iter().any(|l| self.part_scopes(l))).collect();
        self.edit_matrix(what, |m| {
            for (t, scoped) in takes.into_iter().zip(free) {
                let parts = if scoped { parts } else { &[] };
                // An earlier auto-automate take on it goes; other rows stay.
                let mut old = earlier_takes(m, &t.links);
                old.retain(|(row, _)| {
                    let Some(r) = m.row_mut(*row) else { return false };
                    if parts.is_empty() || r.parts.is_empty() {
                        return parts.is_empty() == r.parts.is_empty();
                    }
                    let left: Vec<u64> = r.parts.iter().copied().filter(|p| !parts.contains(p)).collect();
                    let gone = left.is_empty();
                    if !gone {
                        r.parts = left;
                    }
                    gone
                });
                m.rows.retain(|r| !old.iter().any(|(row, _)| *row == r.id));
                m.curves.retain(|c| !old.iter().any(|(_, curve)| *curve == c.id));
                let Some(stroke) = t.curve.as_ref().and_then(|pts| mv::stroke(&mv::thin(pts, THIN))) else { continue };
                let curve = m.add_curve();
                if let Some(c) = m.curve_mut(curve) {
                    c.name = format!("{CURVE_PREFIX}{}", t.name);
                    c.strokes = vec![stroke];
                }
                // One row, a link on each target (several selected shapes move together).
                if let Some(row) = m.add_row(Source::Curve { id: curve }, t.links)
                    && let Some(r) = m.row_mut(row)
                {
                    r.cycle = Some(t.cycle);
                    r.parts = parts.to_vec();
                }
            }
        });
    }

    /// ✕: the parameter back where it was before the first movement, the lane closed.
    fn auto_discard(&mut self) {
        let Some(l) = &self.auto.lane else { return };
        if l.capturing() {
            return;
        }
        let (targets, rest, history) = (l.targets.clone(), l.cap.rest, l.history);
        self.auto_unpreview();
        self.auto_take_back(history);
        self.row_mutes_back(&targets, &rest);
        self.auto_close(false);
    }

    // ---- the view ---------------------------------------------------------------------------

    /// The height of the lane's slot under row (or host) `row` now.
    pub(super) fn auto_slot_h(&self, row: &RowAt) -> f32 {
        let now = self.auto_now();
        // None in the piano room (it has no timeline: see `piano_room::doc`).
        let lane = self.auto.lane.as_ref().filter(|l| l.row == *row && !self.room_scoped());
        (scope_lane::HEIGHT + GAP) * lane.map_or(0.0, |l| l.openness(now))
    }

    /// The lane's slot under row `row`: always there (no height, closed), so the row's
    /// controls keep their place in the widget tree when it opens.
    pub(super) fn auto_slot(&self, row: &RowAt) -> Element<'_, Message> {
        let now = self.auto_now();
        let lane = self.auto.lane.as_ref().filter(|l| l.row == *row);
        let lane = lane.filter(|_| !self.room_scoped());
        let open = lane.map_or(0.0, |l| l.openness(now));
        let h = self.auto_slot_h(row);
        let inner: Element<'_, Message> = match lane {
            Some(l) if h >= 1.0 => self.auto_lane_view(l, open),
            _ => space().into(),
        };
        let slot = container(inner).width(Length::Fill).height(h).clip(true);
        // The open lane's slot is found by its id to scroll it into view (see `auto_reveal`).
        if lane.is_some() { slot.id(AUTO_SLOT).into() } else { slot.into() }
    }

    /// One slot for a block of hosts (the hosts `of` accepts: the mixer's strips): the lane of
    /// whichever of them it is on; always there, as [`Self::auto_slot`].
    pub(super) fn auto_slot_for(&self, of: impl Fn(&RowAt) -> bool) -> Element<'_, Message> {
        match self.auto.lane.as_ref().map(|l| &l.row).filter(|r| of(r)) {
            Some(row) => self.auto_slot(row),
            None => container(space()).width(Length::Fill).height(0.0).clip(true).into(),
        }
    }

    fn auto_lane_view<'a>(&'a self, l: &'a AutoLane, open: f32) -> Element<'a, Message> {
        let stopped = !l.capturing() && l.closing.is_none();
        let hint = if l.cap.full {
            Some(format!("{} bars: full", aa::CAP_BARS))
        } else if stopped && l.region.is_none() {
            Some("pick a loop: beats above, bars below".to_string())
        } else {
            l.region.filter(|_| stopped).map(|r| format!("loop {}", aa::beats_text(r.beats())))
        };
        let legend = (l.targets.len() > 1).then(|| (axis_word(&l.names, 0), axis_word(&l.names, 1)));
        let lane = Lane {
            cap: &l.cap,
            body: scope_lane::Body::Trace,
            span: l.span,
            region: l.region,
            head: l.head,
            ink: theme::track_ink(self.channel_color(l.row.ch)),
            hint,
            legend,
            alpha: open,
            pick: stopped,
            // No "ROLLING" here: the growing trace in the record colour says it records.
            rolling: None,
            scroll: None,
            quiet: false,
            loops: Vec::new(),
            idle: Vec::new(),
            idle_words: false,
            offered: false,
        };
        let scope = scope_lane::view(lane, scope_lane::HEIGHT, |i| Message::Auto(AutoMsg::Lane(i)));
        let keep = stopped && l.region.is_some();
        let b = |which: Icon, on: bool, m: Message, words: &'static str| -> Element<'a, Message> {
            let c = if on { theme::text() } else { theme::text_faint() };
            let btn = button(container(icon(which, 12.0, c)).center(16)).padding(2).style(theme::icon_button(false)).on_press_maybe(on.then_some(m));
            let tip = container(text(words).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
            tooltip(btn, tip, tooltip::Position::Left).gap(4).into()
        };
        let buttons = column![
            b(Icon::Check, keep, Message::Auto(AutoMsg::Keep), "keep loop"),
            b(Icon::Reset, stopped, Message::Auto(AutoMsg::Discard), "discard"),
        ]
        .spacing(4);
        let body = row![container(scope).width(Length::Fill), container(buttons).height(scope_lane::HEIGHT).center_y(scope_lane::HEIGHT)]
            .spacing(4)
            .align_y(Alignment::Center);
        container(body).padding(iced::Padding { top: GAP, ..iced::Padding::ZERO }).into()
    }
}

impl Tangents {
    /// The look-only instance's steps (see `look`): `auto:<slider|pad|shape|strip|sends|wave|aux>[-hot][:<stage>][:playing]`,
    /// a made-up capture on the synth's mix fader (its oscillators' row) or its filter pad, in
    /// its inspector or (`-hot`) the hotspots panel (gather the row there first), or (`shape`)
    /// on the selected canvas shapes' y offset, in their panel; the stage is
    /// `capturing` (mid-movement, the default), `stopped` (the hint) or `loop` (a loop picked and
    /// previewed); `playing`: begun at the song's bar 2, beat 3 and a half (bar numbers).
    /// None of it while the app does not have the feature.
    pub(super) fn look_auto(&mut self, what: &str) -> bool {
        use super::hotspots::{RowKind, row_key, via};
        if !self.auto.available {
            return false;
        }
        let mut parts = what.split(':');
        let kind = parts.next().unwrap_or("slider");
        let stage = parts.next().unwrap_or("capturing");
        let playing = parts.next() == Some("playing");
        let hot = kind.ends_with("-hot");
        let pad = kind.starts_with("pad");
        let ch = Channel::Inst(0);
        // `shape`: the selected canvas shapes' y offset, its lane in their panel.
        let on_shape = kind == "shape";
        // `aux`: main's aux solo switch (a stepped lane under its heading; main made first).
        if kind == "aux" {
            if self.studio.main_track().is_none() {
                let r = self.studio.action("main", |s, k| s.track_for_edit(k, Channel::Main).map(drop));
                self.report(r);
            }
            let _ = self.update(Message::Mix(MixMsg::Tab(Channel::Main)));
        } else if !hot && !on_shape {
            let _ = self.update(Message::Mix(MixMsg::Tab(ch)));
        }
        let (row_kind, press) = if pad {
            (RowKind::SynthPads, super::bind::pad_press(self.inst_axes(ch, &crate::ui::synth_pads::Which::Filter.ids())))
        } else {
            (RowKind::Osc, super::bind::knob_press(self.inst_axes(ch, &["osc_mix"])))
        };
        let press = if hot { via(ch, press) } else { press };
        let shape_links = on_shape.then(|| {
            let ids: Vec<u64> = self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i)).map(|s| s.id).collect();
            self.shape_binding(&ids, crate::model::shape_xf::Field::Dy).map(|b| b.targets())
        });
        // `strip`: the synth's volume on its mixer strip (its lane under the strips); `sends`:
        // its sends pad (under the inspector's head).
        let own = match kind {
            "strip" => Some((self.volume_axes(ch), self.strip_host(ch))),
            "sends" => Some((self.sends_axes(ch), self.sends_host(ch))),
            // `wave`: oscillator 1's wave (stepped, under the oscillators' row).
            "wave" => Some((self.inst_axes(ch, &["osc1_wave"]), RowAt { key: row_key(&self.chan_key(ch), &RowKind::Osc), hot: false, ch })),
            "aux" => Some((self.aux_solo_target().map(|t| vec![vec![t]]).unwrap_or_default(), self.aux_solo_host())),
            _ => None,
        };
        let (targets, links, row) = match (own, shape_links) {
            (Some((links, row)), _) => (links.iter().filter_map(|a| a.first().cloned()).collect(), links, row),
            (None, Some(Some(links))) => (links.iter().filter_map(|a| a.first().cloned()).collect(), links, self.shape_panel_host()),
            (None, Some(None)) => return false,
            (None, None) => {
                let Some(targets) = self.control_targets(&press).filter(|t| !t.is_empty()) else { return false };
                let links = targets.iter().map(|t| vec![t.clone()]).collect();
                (targets, links, RowAt { key: row_key(&self.chan_key(ch), &row_kind), hot, ch })
            }
        };
        let now = self.auto_now();
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let (bar, beat) = (self.studio.ticks_per_bar() as f64 / tpq, self.studio.ticks_per_beat() as f64 / tpq);
        let song = self.arrangement_beats();
        let len = if stage == "capturing" { 9.5 } else { 12.0 };
        let now_v: Vec<f32> = targets.iter().map(|t| self.target_travel(t).unwrap_or(0.5)).collect();
        // A hand's gesture: a slow swell with a wobble, landing where the control is now.
        let shape = |k: usize, t: f64| -> f32 {
            let w = std::f64::consts::TAU;
            let v = if k == 0 {
                0.5 + 0.3 * (w * t / 5.0).sin() + 0.08 * (w * t * 0.9).sin() * (t / len)
            } else {
                0.45 + 0.28 * (w * t / 3.2 + 1.0).cos()
            };
            v as f32
        };
        let origin = if playing { 6.5 } else { 0.0 };
        let mut rest = [0.5f32; 2];
        for (k, r) in rest.iter_mut().enumerate().take(targets.len()) {
            *r = shape(k, 0.0);
        }
        let mut cap = Capture::new(targets.len(), rest, origin, playing, song, bar, beat);
        for (k, t) in targets.iter().take(2).enumerate() {
            cap = cap.stepped(k, self.target_steps(t));
        }
        let n = (len * 24.0) as usize;
        for i in 0..=n {
            let t = len * i as f64 / n as f64;
            let mut v = [0.0f32; 2];
            for (k, x) in v.iter_mut().enumerate().take(targets.len()) {
                *x = shape(k, t) + (now_v[k] - shape(k, len)) * (t / len) as f32;
            }
            cap.push(t, v);
        }
        let names = targets.iter().map(|t| self.param_short(t)).collect();
        let bpm = self.studio.bpm().max(1.0);
        let secs = |b: f64| Duration::from_secs_f64(b * 60.0 / bpm);
        let capturing = stage == "capturing";
        let span = cap.span();
        let region = (stage == "loop").then(|| aa::span_pick(&cap, 4.2, 7.6, beat));
        self.auto_close(true);
        self.auto.lane = Some(AutoLane {
            row,
            targets,
            links,
            names,
            cap,
            stage: if capturing { Stage::Capturing { held: true, released: None } } else { Stage::Stopped { since: now } },
            region,
            preview: None,
            history: self.studio.engine.undo_history().len(),
            after: self.studio.engine.undo_history().len(),
            t0: now.checked_sub(secs(len)).unwrap_or(now),
            song: None,
            opened: now.checked_sub(Duration::from_secs(1)).unwrap_or(now),
            closing: None,
            span,
            eased: now,
            hover: false,
            head: capturing.then_some(len),
            drag_from: None,
        });
        if region.is_some() {
            self.auto_preview_start(now.checked_sub(secs(1.4)).unwrap_or(now));
        }
        true
    }
}

/// Above the lane, the gap to the row's controls.
const GAP: f32 = 6.0;

/// Auto-automate's curves are named so ("auto · cutoff").
pub const CURVE_PREFIX: &str = "auto · ";

/// A loop to keep on the matrix (see [`Tangents::put_loop_takes`]): the targets it moves, its
/// parameter's short name, its curve (x 0…1 across a cycle, the travel), its cycle.
pub struct LoopTake {
    pub links: Vec<Target>,
    pub name: String,
    pub curve: Option<Vec<(f64, f32)>>,
    pub cycle: Cycle,
}

/// The auto-automate takes on exactly `targets` (rows with a cycle from a curve auto-automate
/// named): (row, curve).
fn earlier_takes(m: &crate::model::matrix::Matrix, targets: &[Target]) -> Vec<(u64, u64)> {
    let same = |r: &crate::model::matrix::Row| r.targets.len() == targets.len() && r.targets.iter().all(|l| targets.contains(&l.target));
    m.rows
        .iter()
        .filter(|r| r.cycle.is_some() && same(r))
        .filter_map(|r| match r.source {
            Source::Curve { id } => m.curve(id).filter(|c| c.name.starts_with(CURVE_PREFIX)).map(|_| (r.id, id)),
            _ => None,
        })
        .collect()
}

/// An xy pad's axis as the legend says it: what differs from the other axis' name.
fn axis_word(names: &[String], k: usize) -> &str {
    let n = names.get(k).map_or("", String::as_str);
    let common = super::movement::common_prefix(names);
    let rest = n.get(common.len()..).unwrap_or(n).trim();
    if rest.is_empty() { n } else { rest }
}

/// A row's message without its row (for tests probing the window).
#[cfg(test)]
pub fn unrow(m: Message) -> Message {
    match m {
        Message::InRow(_, inner) => unrow(*inner),
        m => m,
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod window_tests;
