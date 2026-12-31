//! What of the events lane's time is shown, and the piece of it offered (the arithmetic is
//! `model::events::axis`).
//!
//! **Idle time** is left out unless the lane's "idle" switch (shown while it is open, app-wide in
//! the prefs) is on: a bar after the last thing kept the lane stands still while the song plays
//! on, and moves again with the next. Two short strokes mark where time was left out; a press on
//! them shows that stretch alone, another hides it again. Only the drawing leaves it out: loops
//! are kept, heard and applied in the time things were captured in.
//!
//! **The cycle offered.** The last complete round of the arrangement (or the loop region) that
//! holds anything is selected by itself. A round that ends while the lane stands still is not
//! offered: what was selected when it stopped stays. The piece is not heard and does not hold the lane still; a drag
//! or a press picks another piece as ever, its handles make it the hand's. Applied or let go, the
//! next one offered begins after it.
//!
//! **Keys.** Enter applies the selection everywhere (curves; without any, as "apply" does), ctrl
//! or cmd enter its curves to the part playing.

use super::super::Tangents;
use super::{ApplyTo, Cat, EventsMsg};
use crate::model::autoauto::Region;
use crate::model::events as ev;
use crate::model::events::axis::{Folds, join};
use crate::state::{Editor, Focus};
use crate::ui::scope_lane::IdleMark;
use std::time::Instant;

/// A note held longer than this (beats) no longer counts as something happening (its end was
/// lost).
const HELD: f64 = 64.0;

/// The lane's time as shown (see the module notes).
#[derive(Default)]
pub struct Span {
    /// The passages kept, grown as things come in; what they were found for (the memory's
    /// serial, the bar). None: to be found anew.
    passages: Vec<(f64, f64)>,
    found: Option<(u64, u64)>,
    /// What is left out, as shown now (held while the window is).
    pub folds: Folds,
    /// The gaps shown by hand, by where they begin.
    open: Vec<f64>,
    /// The cycle offered, what it was found for, and where the last one applied or let go ended.
    pub offered: Option<Region>,
    looked: Option<(u64, (u64, i64))>,
    done: f64,
    /// The pointer over the loop's strip.
    pub over: bool,
}

impl Span {
    /// The passages are found anew (something fell off).
    pub fn anew(&mut self) {
        self.found = None;
    }
}

impl Tangents {
    // ---- a part has the chords --------------------------------------------------------------

    /// A part, row or structure that came in over the hand's chord, or let go, told to the
    /// memory: what it plays is not the hand's.
    pub(in crate::app) fn events_led(&mut self) {
        self.events_led_by(false);
    }

    /// [`Self::events_led`]; `chosen`: a chord chosen by hand stopped it (then the chord from
    /// before it does not sound on: the same one again is a choice).
    pub(super) fn events_led_by(&mut self, chosen: bool) {
        let led = self.parts_playing();
        if led == self.events.mem.chords.is_led() || !self.events.mem.is_on(Cat::Chords) {
            return;
        }
        let now = self.events_beat();
        if led {
            // Cued: from where it comes in.
            let wait = self.parts_wait();
            self.events.mem.chords.led_from(now + wait);
        } else {
            let hand = (!chosen).then(|| self.hand_sounding());
            self.events.mem.chords.led_to(now, hand.as_ref());
        }
        self.events.mem.serial += 1;
    }

    // ---- idle time ----------------------------------------------------------------------------

    /// The passages kept, with what came in since, and what is left out between them (not while
    /// the window is held).
    pub(super) fn events_fold(&mut self) {
        let (bar, _) = self.events_bar();
        let e = &mut self.events;
        let of = (e.mem.serial, bar.to_bits());
        if e.span.found != Some(of) {
            let grown = e.span.found.is_some_and(|f| f.1 == of.1) && !e.span.passages.is_empty() && {
                let spans = &mut e.span.passages;
                e.mem.newest_spans().all(|s| s.1 < spans.last().map_or(0.0, |l| l.0) || join(spans, s, bar))
            };
            if !grown {
                e.span.passages = e.mem.passages(bar);
            }
            e.span.found = Some(of);
        }
        let now = e.mem.clock.last();
        if let Some(from) = e.mem.notes.held(now, HELD) {
            let _ = join(&mut e.span.passages, (from, now), bar);
        }
        if e.pinned.is_none() && e.frozen.is_none() {
            self.events_fold_now();
        }
    }

    fn events_fold_now(&mut self) {
        let (bar, _) = self.events_bar();
        let s = &mut self.events.span;
        s.folds = if self.events.prefs.idle {
            Folds::default()
        } else if s.passages.is_empty() {
            // Nothing kept yet: the lane waits.
            Folds { gaps: vec![ev::axis::Gap { from: bar, to: f64::INFINITY, open: false }] }
        } else {
            s.open.retain(|o| *o >= s.passages[0].0);
            Folds::of(&s.passages, bar, &s.open)
        };
    }

    /// The marks of the idle time left out (or shown by hand), from the window's start.
    pub(super) fn events_idle_marks(&self) -> Vec<IdleMark> {
        let (bar, _) = self.events_bar();
        let (o, now) = (self.events.cap.origin, self.events.mem.clock.last());
        let s = &self.events.span;
        if s.passages.is_empty() {
            return Vec::new();
        }
        let long = |to: f64, from: f64| ((to - from) / bar + 1e-6).floor() as i64;
        let gaps = s.folds.gaps.iter().filter(|g| g.to.is_finite() || long(now, g.from) >= 1);
        gaps.map(|g| IdleMark { at: s.folds.shown(g.from) - o, bars: g.to.is_finite().then(|| long(g.to, g.from)), open: g.open }).collect()
    }

    /// Mark `i` pressed: its idle time shown, or hidden again. What is left of it stays where it
    /// is while the window is held.
    pub(super) fn events_idle_press(&mut self, i: usize) {
        let mark = self.events_idle_marks().get(i).copied();
        let Some(m) = mark else { return };
        let at = m.at + self.events.cap.origin;
        let s = &mut self.events.span;
        let Some(from) = s.folds.gaps.iter().map(|g| g.from).find(|f| (s.folds.shown(*f) - at).abs() < 1e-6) else { return };
        if m.open {
            s.open.retain(|o| (o - from).abs() > 1e-6)
        } else {
            s.open.push(from)
        }
        self.events_refold();
    }

    /// What is left out found again, a window held keeping its left edge.
    fn events_refold(&mut self) {
        let was = self.events.span.folds.clone();
        self.events_fold_now();
        let folds = &self.events.span.folds;
        for w in [&mut self.events.pinned, &mut self.events.frozen].into_iter().flatten() {
            let left = folds.shown(was.real(w.0, false));
            *w = (left, left + w.1 - w.0);
        }
        self.events.shown = None;
    }

    /// The switch: idle time shown or hidden.
    pub(super) fn events_idle_switch(&mut self) {
        self.events.prefs.idle = !self.events.prefs.idle;
        self.events.span.open.clear();
        self.events_save();
        self.events_refold();
        self.events_refresh();
    }

    /// Loop `r` (capture beats) as the lane shows it, from the window's start.
    pub(super) fn events_to_lane(&self, r: Region) -> Region {
        let (f, o) = (&self.events.span.folds, self.events.cap.origin);
        Region { from: f.shown(r.from) - o, to: f.shown(r.to) - o, unit: r.unit }
    }

    /// The loop the lane shows as `r`, in capture beats.
    pub(super) fn events_from_lane(&self, r: Region) -> Region {
        let (f, o) = (&self.events.span.folds, self.events.cap.origin);
        Region { from: f.real(r.from + o, true), to: f.real(r.to + o, false), unit: r.unit }
    }

    // ---- the cycle offered --------------------------------------------------------------------

    /// What is selected: the loop picked, else the cycle offered.
    pub(in crate::app) fn events_sel(&self) -> Option<Region> {
        self.events.region.or(self.events.span.offered)
    }

    /// The last complete cycle that holds anything, looked for again when a cycle ended or
    /// something came in; held while the pointer is on the lane or the strip.
    pub(super) fn events_offer(&mut self) {
        let (bar, _) = self.events_bar();
        let e = &mut self.events;
        if e.region.is_some() || e.frozen.is_some() {
            return;
        }
        let of = (e.mem.serial, e.mem.laps.count());
        if e.span.looked == Some(of) {
            return;
        }
        e.span.looked = Some(of);
        let since = e.span.done.max(e.mem.oldest().unwrap_or(f64::INFINITY) - e.mem.laps.longest());
        let (spans, folds) = (&e.span.passages, &e.span.folds);
        // (One that ended in idle time left out: the lane stood still by then, nothing new is
        // offered on it.)
        let holds = |a: f64, b: f64| !folds.hides(b) && spans.iter().rev().take_while(|s| s.1 >= a).any(|s| s.0 < b);
        e.span.offered = e.mem.laps.last_cycle(since, holds).map(|(from, to)| Region { from, to, unit: bar });
    }

    /// The selection is done with (applied, or let go): the next one offered begins after it.
    pub(super) fn events_offer_done(&mut self) {
        if let Some(r) = self.events_sel() {
            self.events.span.done = self.events.span.done.max(r.to);
        }
        self.events.span.offered = None;
        self.events.span.looked = None;
    }

    /// The cycle offered becomes the hand's loop (a handle taken, the menu opened): the window
    /// holds still under it.
    pub(super) fn events_take_offer(&mut self) {
        if self.events.region.is_none()
            && let Some(r) = self.events.span.offered
        {
            self.events.pinned = Some(self.events_window());
            self.events.region = Some(r);
        }
    }

    /// Escape with nothing else to close: the cycle offered goes (the key is not taken).
    pub(in crate::app) fn events_offer_escape(&mut self) {
        if self.events.span.offered.is_some() {
            self.events_offer_done();
        }
    }

    // ---- the keys -----------------------------------------------------------------------------

    /// Whether the keys may act on the selection: the lane in sight, nothing open over it.
    fn events_keyed(&self) -> bool {
        self.events_sel().is_some() && self.status_in_lane() && self.view.popup.is_none()
    }

    /// Whether loop `r` holds points of curves (cheap: not whether they can be applied).
    pub(super) fn events_has_curves(&self, r: Region) -> bool {
        let m = &self.events.mem;
        (m.is_on(Cat::Controls) && m.controls.curves.iter().any(|c| c.moved_in(r.from, r.to)))
            || (m.is_on(Cat::Controllers) && m.controllers.curves.iter().any(|c| c.moved_in(r.from, r.to)))
    }

    /// Enter: the selection applied everywhere. Its curves go to the automation at once, what
    /// else it holds is said to be left; without curves as "apply" does. Whether it took the key.
    pub(in crate::app) fn events_enter(&mut self) -> bool {
        if !self.events_keyed() {
            return false;
        }
        let Some(r) = self.events_sel() else { return false };
        if self.events_all_takes(r).is_empty() {
            self.events_apply();
            return true;
        }
        let left = self.events_left(r);
        self.events_scoped_apply(ApplyTo::Global);
        self.events_say_left(&left);
        true
    }

    /// Ctrl or cmd enter: a take or a curve being placed ends as enter ends it, else the
    /// selection goes to the part.
    fn events_part_key(&mut self) {
        if self.view.focus == Focus::Autos && self.mx.curve.placing.is_some() {
            self.finish_placing();
        } else if self.rec_lane_enter() || self.sections_enter() {
        } else if self.view.editor == Editor::Canvas && self.curve_open() {
            self.finish_curve();
        } else {
            self.events_to_part();
        }
    }

    /// The selection's curves applied to the part playing.
    pub(super) fn events_to_part(&mut self) {
        if !self.events_keyed() {
            return;
        }
        let Some(r) = self.events_sel() else { return };
        let why = if self.events_part(r).is_none() {
            "no part is playing"
        } else if self.events_all_takes(r).is_empty() {
            "no controls moved in the selection"
        } else {
            let left = self.events_left(r);
            self.events_scoped_apply(ApplyTo::Part);
            self.events_say_left(&left);
            return;
        };
        self.status = Some((why.into(), Instant::now()));
    }

    /// What loop `r` holds beside curves, in words.
    fn events_left(&self, r: Region) -> Vec<&'static str> {
        let mut left = Vec::new();
        if self.events_chosen_in(r) {
            left.push("chords");
        }
        if [false, true].iter().any(|k| !self.events_loop_notes(r, *k).is_empty()) {
            left.push("notes");
        }
        if self.events_loop_has_audio(r) {
            left.push("audio");
        }
        left
    }

    fn events_say_left(&mut self, left: &[&str]) {
        if let Some((words, _)) = self.status.as_mut().filter(|_| !left.is_empty()) {
            words.push_str(&format!(" · {} not applied", left.join(" and ")));
        }
    }

    /// Whether the hand chose a chord, key or scale in loop `r`.
    pub(super) fn events_chosen_in(&self, r: Region) -> bool {
        self.events.mem.is_on(Cat::Chords) && self.events.mem.chords.chosen_in(r)
    }

    /// The name of the part the selection's curves may be tied to, for the strip's link.
    pub(super) fn events_part_name(&self) -> Option<&str> {
        let r = self.events_sel().filter(|r| self.events_has_curves(*r))?;
        let id = self.events_part(r)?;
        self.projects.meta.sections.iter().find(|s| s.id == id).map(|s| s.name.as_str())
    }

    /// The pointer came onto the loop's strip, or left it: the lane holds still under it.
    pub(super) fn events_over(&mut self, on: bool) {
        if on != self.events.span.over {
            self.events.span.over = on;
            self.events_hover();
        }
    }

    /// "apply" pressed: the only kind of thing in the selection being curves, they go to the
    /// automation at once.
    pub(super) fn events_curves_only(&self, r: Region) -> bool {
        self.events_left(r).is_empty() && !self.events_all_takes(r).is_empty()
    }
}

/// The messages of this module.
pub(super) fn msg(app: &mut Tangents, m: &EventsMsg) -> bool {
    match m {
        EventsMsg::Idle => app.events_idle_switch(),
        EventsMsg::ToPart => app.events_to_part(),
        EventsMsg::PartKey => app.events_part_key(),
        EventsMsg::Over(on) => app.events_over(*on),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests;
