//! A piano roll take longer than the arrangement, kept whole, as a long audio take is: it plays
//! through (the arrangement grows to hold it, as recorded), or it loops (the arrangement keeps
//! its length, and a window of the take as long as the arrangement chooses which part plays).
//! The inspector shows the choice under "take": "plays as" play through or loop; looping, an
//! overview of the take with its window lit, dragged along a bar at a time, and the window's
//! place stepped a bar at a time. Each change rewrites the take's notes in the clip from the
//! kept take: one undo step (a drag is one).
//!
//! In the loop, the window's notes sound where they were played in the arrangement's loop (bar
//! `b` of the take at bar `b` modulo the arrangement), as the audio take's window keeps the bar
//! it was recorded from. Notes crossing the window's edges, or the arrangement's end, are cut
//! there.
//!
//! The kept take knows the notes it put in the clip. Editing the notes by hand is allowed: once
//! one of those is moved, deleted or reshaped, the take no longer chooses ("take edited") and
//! the notes are the track's own; undoing the edit brings the choice back. A new take on the
//! track lets the kept one go.

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::audio::bars_text;
use crate::model::notes::NoteKey;
use crate::model::settings::{self, KeptTake};
use crate::ui::controls;
use crate::ui::menu::caption;
use crate::ui::theme;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{Column, canvas as canvas_widget, column, row, text};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use soundcraft_engine::model::TrackId;
use std::collections::HashSet;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TakeMsg {
    /// Plays through (true) or loops a window (false).
    Through(u64, bool),
    /// The window a bar earlier (false) or later (true).
    Step(u64, bool),
    /// The overview pressed or dragged at a fraction of its width: the window centres there.
    Drag(u64, f32),
    Release(u64),
}

/// A window drag on its way: its track and its gesture.
#[derive(Default)]
pub struct TakeDrag {
    pub(super) on: Option<(TrackId, String)>,
}

/// The window's notes of take `k` starting on bar `from`, where they sound in the arrangement's
/// loop: bar `b` at bar `b` modulo the arrangement's bars; cut at the window's edges and the
/// arrangement's end.
pub fn window_notes(k: &KeptTake, from: i64) -> Vec<(NoteKey, u8)> {
    let len = k.bars.max(1) * k.bar_ticks;
    let (a, b) = (from * k.bar_ticks, from * k.bar_ticks + len);
    let mut out: Vec<(NoteKey, u8)> = Vec::new();
    for &(start, length, pitch, velocity) in &k.notes {
        let (s, e) = (start.max(a), (start + length).min(b));
        if s >= e {
            continue;
        }
        let at = s.rem_euclid(len);
        let n = NoteKey { pitch, start: at, length: (at + e - s).min(len) - at };
        if !out.iter().any(|(o, _)| *o == n) {
            out.push((n, velocity));
        }
    }
    out
}

/// Take `k`'s notes playing through: as recorded, cut at the grown arrangement's end.
pub fn through_notes(k: &KeptTake) -> Vec<(NoteKey, u8)> {
    let end = k.grown * k.bar_ticks;
    k.notes
        .iter()
        .filter(|n| n.0 < end)
        .map(|&(start, length, pitch, velocity)| (NoteKey { pitch, start, length: length.min(end - start).max(1) }, velocity))
        .collect()
}

/// The first bar of a window of take `k` centred at `frac` of its span, a whole bar, inside it.
pub fn window_at(k: &KeptTake, frac: f32) -> i64 {
    let span = (k.end_bar - k.first_bar).max(1);
    let centre = f64::from(frac.clamp(0.0, 1.0)) * span as f64;
    let first = (centre - k.bars as f64 / 2.0).round() as i64;
    k.first_bar + first.clamp(0, (span - k.bars).max(0))
}

impl Tangents {
    /// Track `t`'s kept take, and whether it still chooses the notes (none of those it put in
    /// the clip was edited by hand).
    pub(super) fn kept_take(&self, t: TrackId) -> Option<(Arc<KeptTake>, bool)> {
        let k = self.settings_of(t).take?;
        let clip = self.studio.roll_tracks().into_iter().find(|i| i.track == t)?.clip;
        let have: HashSet<(u8, i64, i64)> =
            self.studio.hand_notes_of(clip).into_iter().map(|n| n.0).collect::<Vec<_>>().iter().map(|n| (n.pitch, n.start, n.length)).collect();
        let attached = k.placed.iter().all(|p| have.contains(p));
        Some((k, attached))
    }

    /// Within gesture `key`: track `t`'s take `k` plays through (`window` none) or loops from
    /// bar `window`. Its notes in the clip are written again from the kept take, the
    /// arrangement takes its length, and the take is kept with what it placed.
    pub(super) fn place_take(&mut self, key: &str, t: TrackId, mut k: KeptTake, window: Option<i64>) -> Result<(), String> {
        let clip = self.studio.roll_tracks().into_iter().find(|i| i.track == t).ok_or("the piano roll instrument is gone")?.clip;
        let have: HashSet<NoteKey> = self.studio.hand_notes_of(clip).into_iter().map(|n| n.0).collect::<Vec<_>>().into_iter().collect();
        let gone: Vec<NoteKey> =
            k.placed.iter().map(|&(pitch, start, length)| NoteKey { pitch, start, length }).filter(|n| have.contains(n)).collect();
        self.studio.delete_hand_notes(key, clip, &gone)?;
        let bars = if window.is_some() { k.bars } else { k.grown };
        if self.studio.bars() != bars {
            let old = self.studio.total_ticks() as f64;
            self.studio.set_bars(key, bars)?;
            // The matrix's curves stay where they are in time (past the end nothing is cut: the
            // take may play through again).
            let k = old / self.studio.total_ticks().max(1) as f64;
            let matrix = crate::model::bars::retimed_curves(&self.projects.meta.matrix, |s| crate::model::bars::scaled_strokes(s, k));
            self.projects.set_matrix(matrix);
        }
        let have: HashSet<NoteKey> = self.studio.hand_notes_of(clip).into_iter().map(|n| n.0).collect::<Vec<_>>().into_iter().collect();
        let notes: Vec<(NoteKey, u8)> = match window {
            Some(w) => window_notes(&k, w),
            None => through_notes(&k),
        }
        .into_iter()
        .filter(|(n, _)| !have.contains(n))
        .collect();
        self.studio.add_hand_notes(key, clip, &notes)?;
        k.window = window;
        k.placed = notes.iter().map(|(n, _)| (n.pitch, n.start, n.length)).collect();
        self.keep_take(key, t, Some(k))
    }

    /// Within gesture `key`: track `t` keeps take `k` (none: lets its take go), under a mark of
    /// the settings, and the shapes render again.
    pub(super) fn keep_take(&mut self, key: &str, t: TrackId, k: Option<KeptTake>) -> Result<(), String> {
        let mut all = self.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        s.take = k.map(Arc::new);
        settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        let mark = self.new_mark();
        self.mark_settings(key, mark)?;
        self.rerender(key)
    }

    pub(super) fn roll_take(&mut self, m: TakeMsg) {
        let id = match m {
            TakeMsg::Through(id, _) | TakeMsg::Step(id, _) | TakeMsg::Drag(id, _) | TakeMsg::Release(id) => id,
        };
        let t = TrackId(id);
        if let TakeMsg::Release(_) = m {
            if self.take_drag.on.take().is_some() {
                self.studio.end_gesture();
            }
            return;
        }
        let Some((k, true)) = self.kept_take(t) else { return };
        let k = (*k).clone();
        let last = (k.end_bar - k.bars).max(k.first_bar);
        let window = match m {
            TakeMsg::Through(_, true) => None,
            TakeMsg::Through(_, false) => Some(k.window.unwrap_or(k.first_bar)),
            TakeMsg::Step(_, later) => {
                let Some(w) = k.window else { return };
                Some((w + if later { 1 } else { -1 }).clamp(k.first_bar, last))
            }
            TakeMsg::Drag(_, frac) => {
                if k.window.is_none() {
                    return;
                }
                Some(window_at(&k, frac))
            }
            TakeMsg::Release(_) => return,
        };
        if window == k.window {
            // A drag that has not moved yet still opens its gesture, so the whole drag is one.
            if let TakeMsg::Drag(..) = m
                && self.take_drag.on.is_none()
            {
                self.take_drag.on = Some((t, self.studio.gesture("take window")));
            }
            return;
        }
        let r = if let TakeMsg::Drag(..) = m {
            let key = match &self.take_drag.on {
                Some((dt, key)) if *dt == t => key.clone(),
                _ => {
                    let key = self.studio.gesture("take window");
                    self.take_drag.on = Some((t, key.clone()));
                    key
                }
            };
            self.place_take(&key, t, k, window)
        } else {
            let key = self.studio.gesture(if matches!(m, TakeMsg::Through(..)) { "take plays as" } else { "take window" });
            let r = self.place_take(&key, t, k, window);
            self.studio.end_gesture();
            r
        };
        self.report(r);
        self.clamp_view();
    }

    /// The inspector's take card for piano roll instrument `t`, while it keeps a take.
    pub(super) fn take_card(&self, t: TrackId) -> Option<Element<'_, Message>> {
        let (k, attached) = self.kept_take(t)?;
        let id = t.0;
        let m = Message::RollTake;
        let label = super::audio_view::label;
        let note = |s: String| -> Element<'_, Message> { text(s).type_size(theme::CAPTION).color(theme::text_faint()).into() };
        let mut body = Column::new().spacing(theme::ITEM_GAP + 2.0);
        if !attached {
            body = body.push(note("take edited: its notes are the track's own now. undo the edit to choose again.".into()));
        } else {
            let through = k.window.is_none();
            let seg = controls::group(vec![
                ("loop".into(), !through, through.then(|| m(TakeMsg::Through(id, false)))),
                ("play through".into(), through, (!through).then(|| m(TakeMsg::Through(id, true)))),
            ]);
            body = body.push(row![label("plays as"), seg].spacing(8).align_y(Alignment::Center));
            let span = k.end_bar - k.first_bar;
            match k.window {
                None => body = body.push(note(format!("the whole take, {}: the arrangement grows to hold it.", bars_text(span as f64)))),
                Some(w) => {
                    let total = (k.end_bar - k.first_bar).max(1) as f64;
                    let strip = Strip {
                        notes: Arc::clone(&k),
                        window: ((w - k.first_bar) as f64 / total, k.bars as f64 / total),
                        color: crate::ui::theme::track_ink(self.roll_color(t)),
                        id,
                        by_note: self.look.prefs.note_colours.by_note(),
                    };
                    let strip: Element<'_, Message> = canvas_widget(strip).width(Length::Fill).height(26).into();
                    let last = (k.end_bar - k.bars).max(k.first_bar);
                    let place = controls::stepper(
                        format!("bar {}", w - k.first_bar + 1),
                        56.0,
                        (w > k.first_bar).then(|| m(TakeMsg::Step(id, false))),
                        (w < last).then(|| m(TakeMsg::Step(id, true))),
                    );
                    let length = text(bars_text(k.bars as f64)).type_size(theme::TEXT_SM).color(theme::text_dim());
                    body = body.push(column![strip, row![label("plays"), length, place].spacing(8).align_y(Alignment::Center)].spacing(6));
                    body = body.push(note(format!("a window of the {} take loops: drag it to choose which part plays.", bars_text(span as f64))));
                }
            }
        }
        Some(column![caption("take"), body].spacing(theme::ITEM_GAP).width(Length::Fill).into())
    }
}

/// The take in a thin strip: its notes as small bars, the window lit and the rest faint, bar
/// ticks along the bottom. Pressed or dragged, the window follows (a bar at a time).
struct Strip {
    notes: Arc<KeptTake>,
    /// The window as fractions of the take: (from, length).
    window: (f64, f64),
    color: Color,
    id: u64,
    /// Its notes in their pitch classes' colours (see `ui::note_colour`), else in `color`.
    by_note: bool,
}

impl canvas::Program<Message> for Strip {
    type State = bool;

    fn update(&self, dragging: &mut bool, event: &canvas::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<Message>> {
        let frac = |p: Point| (p.x - bounds.x) / bounds.width.max(1.0);
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_over(bounds)?;
                *dragging = true;
                Some(canvas::Action::publish(Message::RollTake(TakeMsg::Drag(self.id, frac(p)))).and_capture())
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) if *dragging => {
                let p = cursor.position()?;
                Some(canvas::Action::publish(Message::RollTake(TakeMsg::Drag(self.id, frac(p)))).and_capture())
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if *dragging => {
                *dragging = false;
                Some(canvas::Action::publish(Message::RollTake(TakeMsg::Release(self.id))))
            }
            _ => None,
        }
    }

    fn draw(&self, _: &bool, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let (w, h) = (bounds.width, bounds.height);
        let mut f = Frame::new(renderer, bounds.size());
        let k = &self.notes;
        let (lo, hi) = (self.window.0 as f32 * w, (self.window.0 + self.window.1) as f32 * w);
        f.fill_rectangle(Point::new(lo, 0.0), Size::new((hi - lo).max(1.0), h), theme::fade(self.color, 0.08));
        for x in [lo, hi] {
            f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, h)), Stroke::default().with_width(1.0).with_color(theme::fade(self.color, 0.6)));
        }
        let bars = (k.end_bar - k.first_bar).max(1);
        if bars <= 256 {
            for b in 1..bars {
                let x = b as f32 / bars as f32 * w;
                f.stroke(
                    &Path::line(Point::new(x, h - 3.0), Point::new(x, h)),
                    Stroke::default().with_width(1.0).with_color(theme::fade(theme::text(), 0.18)),
                );
            }
        }
        let (p0, p1) = k.notes.iter().fold((u8::MAX, 0u8), |(a, b), n| (a.min(n.2), b.max(n.2)));
        let rows = f32::from(p1.saturating_sub(p0)) + 1.0;
        let (from, len) = (k.first_bar * k.bar_ticks, (bars * k.bar_ticks) as f32);
        for &(start, length, pitch, _) in &k.notes {
            let x = (start - from) as f32 / len * w;
            let nw = (length as f32 / len * w).max(1.0);
            let y = 2.0 + (1.0 - (f32::from(pitch - p0) + 0.5) / rows) * (h - 7.0);
            let lit = x + nw > lo && x < hi;
            let c = if self.by_note { crate::ui::note_colour::of(i32::from(pitch)) } else { self.color };
            f.fill_rectangle(Point::new(x, y - 0.75), Size::new(nw, 1.5), theme::fade(c, if lit { 0.85 } else { 0.25 }));
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, dragging: &bool, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if *dragging {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod tests;
