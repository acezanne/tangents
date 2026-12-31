//! The bottom roll in the app (see `timeline` for the pane's physics): what it shows, its
//! playhead, scrubbing and gliding over a midi file or what was played, the notes crossed
//! sounding, the zoom, and one transport for the file and the capture.
//!
//! **What it shows.** A midi file while one is loaded (its notes on its own clock, the playhead
//! on its place); else what was played this visit (see `capture`; a capture chosen from the
//! list instead), on the room's clock, the playhead on now while it follows (notes are born at
//! it) or where it was left.
//!
//! **Scrubbing.** A grab pauses the file (or the capture playing again) and it stays paused; the
//! pane let go glides on. Moving the head past what there is stops it (a capture's view brought
//! up to now follows again). A note played by hand, a device or the code brings a capture's view
//! back to now (unless a capture plays again).
//!
//! **The transport** (space, the roll's play button): the file while one is loaded (pause, play
//! on); else the capture played again from the playhead (from its start while following), paused
//! and played on; with neither, a file played before plays again from its start.

use super::roll::{RollInput, Shown};
use super::timeline::{self, Hold, Strike};
use super::{RoomMsg, Tangents, sound};
use crate::app::Message;
use std::time::Instant;

impl super::RoomState {
    /// Real seconds for the pane's physics.
    pub(super) fn secs(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.epoch).as_secs_f64()
    }

    /// The live timeline's time at `at` (the room's clock less the rests skipped; where it
    /// stands in a rest).
    pub(super) fn clock_at(&self, at: Instant) -> f64 {
        if let Some(p) = self.rest {
            return p;
        }
        self.since.map_or(f64::from(self.time), |s| at.saturating_duration_since(s).as_secs_f64() - self.skip)
    }

    /// The time at the playhead: the file's place, the capture's played again, else where the
    /// view stands (now while it follows).
    pub fn head(&self) -> f64 {
        if let Some(f) = &self.file {
            return f.position();
        }
        if let Some(p) = &self.replay {
            return p.position();
        }
        self.view.unwrap_or(f64::from(self.time))
    }

    /// Whether the roll shows a midi file (else what was played).
    pub fn shows_file(&self) -> bool {
        self.file.is_some()
    }

    /// How far the playhead can go: a file's start to its end, what was played from its first
    /// note to now (a capture loaded: to its end).
    pub fn bounds(&self) -> (f64, f64) {
        if let (Some(_), Some(s)) = (&self.file, &self.timed) {
            return (0.0, s.length());
        }
        let now = f64::from(self.time);
        match (self.loaded.is_some(), self.roll.span(now)) {
            (true, Some((a, b))) => (a.min(0.0), b),
            (false, Some((a, _))) => (a.min(0.0), now),
            (_, None) => (0.0, now),
        }
    }

    /// Every note of the timeline shown, as played: (pitch, start, end, velocity).
    pub fn timeline_notes(&self) -> Vec<(u8, f64, f64, u8)> {
        if self.shows_file() {
            return self.ahead.iter().filter(|a| a.pitch >= 0.0).map(|a| (a.pitch.clamp(0.0, 127.0) as u8, a.on, a.off, a.vel)).collect();
        }
        let now = f64::from(self.time);
        self.roll.bars.iter().map(|b| (b.pitch, b.start, b.end.unwrap_or(now), b.vel)).collect()
    }

    /// The notes in view on a roll `w` wide.
    pub fn shown(&self, w: f32) -> Vec<Shown> {
        let head = self.head();
        let (a, b) = timeline::window(head, self.zoom, self.playhead, w);
        if self.shows_file() {
            return self
                .ahead
                .iter()
                .filter(|n| n.pitch >= 0.0 && n.on <= b && n.off >= a)
                .map(|n| Shown { pitch: self.heard(n.pitch.clamp(0.0, 127.0) as u8, n.on, n.off), start: n.on, end: n.off, held: n.on <= head && head < n.off })
                .collect();
        }
        let now = f64::from(self.time);
        self.roll
            .bars
            .iter()
            .filter(|n| n.start <= b && n.end.unwrap_or(now) >= a)
            .map(|n| Shown { pitch: self.heard(n.pitch, n.start, n.end.unwrap_or(now)), start: n.start, end: n.end.unwrap_or(now), held: n.end.is_none() })
            .collect()
    }

    /// Whether the roll moves on its own now: the head running (a file or a capture playing, or
    /// following now with a note in view), the pane gliding, scrubbed notes still to let go.
    pub fn roll_moving(&self, w: f32) -> bool {
        if self.glide.moving() || !self.voices.is_empty() || self.hold.is_some() {
            return true;
        }
        if self.file.as_ref().is_some_and(|f| !f.paused()) || self.replay.as_ref().is_some_and(|p| !p.paused()) {
            return true;
        }
        // (In a rest the roll stands still.)
        if self.file.is_some() || self.replay.is_some() || self.view.is_some() || self.rest.is_some() {
            return false;
        }
        let (a, _) = timeline::window(f64::from(self.time), self.zoom, self.playhead, w);
        self.roll.bars.iter().rev().any(|b| b.end.is_none_or(|e| e >= a))
    }
}

impl Tangents {
    /// The roll's width (it spans the window).
    pub(super) fn room_roll_w(&self) -> f32 {
        self.view.window_w.max(1.0)
    }

    /// A message of the roll's canvas, at `now`.
    pub(super) fn room_roll(&mut self, i: RollInput, now: Instant) {
        let r = &mut self.room;
        match i {
            RollInput::Resize(dy) => r.roll_h = (r.roll_h - dy).clamp(super::ROLL_MIN, super::ROLL_MAX),
            RollInput::Done | RollInput::HeadDone => self.room_save_prefs(),
            RollInput::Grab(x) => {
                // Caught: the glide stops, what plays pauses (to play on after, see `sync`).
                self.room_scrub_begin();
                let r = &mut self.room;
                r.glide = timeline::Glide::default();
                if let Some(f) = &r.file {
                    f.set_paused(true);
                } else if let Some(p) = &r.replay {
                    p.set_paused(true);
                } else {
                    r.view = Some(r.head());
                }
                let head = r.head();
                let secs = r.secs(now);
                r.hold = Some(Hold::new(x, head, secs));
                self.room_click();
            }
            RollInput::Move(x) => {
                let secs = r.secs(now);
                let zoom = r.zoom;
                let Some(h) = &mut r.hold else { return };
                let last = h.samples.last().copied();
                let to = h.moved(x, zoom, secs);
                let speed = last.map_or(1.0, |(t, p)| (to - p).abs() / (secs - t).max(1.0 / 120.0));
                self.room_move_head(to, speed, now);
            }
            RollInput::Let(_) => {
                let secs = r.secs(now);
                if let Some(h) = r.hold.take() {
                    r.glide = timeline::Glide { v: h.release(secs, r.zoom) };
                    r.glide_at = Some(now);
                    if !r.glide.moving() {
                        self.room_scrub_end();
                    } else {
                        self.room_glide_hand_back();
                    }
                }
            }
            RollInput::Head(share) => r.playhead = share.clamp(0.0, 1.0),
            RollInput::Wheel { dx, dy, zoom: true } => {
                let d = if dy != 0.0 { dy } else { dx };
                r.zoom = timeline::wheel_zoom(r.zoom, d / 40.0);
                self.room_save_prefs();
            }
            RollInput::Wheel { dx, dy, zoom: false } => {
                r.glide = timeline::Glide::default();
                // Sideways swipes (or the plain wheel) move time: right or down, on.
                let px = if dx.abs() >= dy.abs() { -dx } else { -dy };
                let d = f64::from(px) / f64::from(r.zoom.max(1e-3));
                let dt = r.wheel_at.map_or(1.0 / 60.0, |t| now.saturating_duration_since(t).as_secs_f64().clamp(1.0 / 120.0, 0.25));
                r.wheel_at = Some(now);
                if r.file.is_none() && r.replay.is_none() {
                    r.view = Some(r.head());
                }
                let to = r.head() + d;
                self.room_move_head(to, d.abs() / dt, now);
            }
            RollInput::Strip(phase, t) => self.room_strip(phase, t),
            RollInput::Lane(phase, t) => self.room_lane_press(phase, t),
        }
    }

    /// The playhead moved to `to` by hand or by the glide (`speed`: time a second): the file (or
    /// the capture played again, or the view) goes there, every note whose start is crossed
    /// sounds. False if it stopped at an end.
    pub(super) fn room_move_head(&mut self, to: f64, speed: f64, now: Instant) -> bool {
        let r = &mut self.room;
        let (a, b) = r.bounds();
        let at = to.clamp(a, b.max(a));
        let from = r.head();
        let notes = r.timeline_notes();
        let crossed = timeline::crossings(notes.iter().enumerate().map(|(i, n)| (i, n.1)), from, at);
        if let Some(f) = &r.file {
            f.seek(at);
        } else if let Some(p) = &r.replay {
            p.seek(at);
        } else {
            // Up to now: it follows again.
            r.view = (at < f64::from(r.time) - 1e-6 || r.loaded.is_some()).then_some(at);
        }
        let secs = r.secs(now);
        let damper = r.scrub_vel;
        self.room_click_scrub(from, at);
        for i in crossed {
            let (p, s, e, v) = notes[i];
            let p = self.room.heard(p, s, e);
            self.room_strike(p, timeline::damped(v, damper), timeline::scrub_len(e - s, speed), secs);
        }
        if self.room.file.is_some() {
            self.room_seed(false);
        }
        (at - to).abs() < 1e-9
    }

    /// A scrubbed note struck through the room's instrument (never snapped again, never
    /// captured), let go after `len` seconds.
    fn room_strike(&mut self, pitch: u8, vel: u8, len: f64, secs: f64) {
        let r = &mut self.room;
        let Some(s) = &mut r.sound else { return };
        match r.voices.strike(pitch, secs, len) {
            Strike::Full => {}
            Strike::Again => {
                s.up(pitch);
                s.down(pitch, vel);
            }
            Strike::New => {
                if let Some(p) = r.link.snap.on(sound::FROM_REPLAY, pitch) {
                    s.down(p, vel);
                }
            }
        }
    }

    /// Upkeep on every tick: the glide moves on (stopping at an end), scrubbed notes let go when
    /// due.
    pub(super) fn room_glide(&mut self, now: Instant) {
        let r = &mut self.room;
        let gliding = r.hold.is_none() && r.glide.moving();
        if gliding {
            let dt = r.glide_at.map_or(1.0 / 60.0, |t| now.saturating_duration_since(t).as_secs_f64().min(0.25));
            let speed = r.glide.v.abs();
            let d = r.glide.step(dt, r.zoom);
            let to = r.head() + d;
            if !self.room_move_head(to, speed, now) {
                self.room.glide = timeline::Glide::default();
            }
        }
        // The glide eased into playback, or at rest: what was playing plays on.
        if gliding && !self.room_glide_hand_back() && !self.room.glide.moving() {
            self.room_click();
        }
        self.room.glide_at = Some(now);
        let secs = self.room.secs(now);
        let due = self.room.voices.due(secs);
        self.room_unstrike(&due);
    }

    fn room_unstrike(&mut self, pitches: &[u8]) {
        let r = &mut self.room;
        let Some(s) = &mut r.sound else { return };
        for &p in pitches {
            if let Some(p) = r.link.snap.off(sound::FROM_REPLAY, p) {
                s.up(p);
            }
        }
    }

    /// Every scrubbed note let go, the glide stopped.
    pub(super) fn room_scrub_quiet(&mut self) {
        self.room.glide = timeline::Glide::default();
        self.room.hold = None;
        let all = self.room.voices.all();
        self.room_unstrike(&all);
    }

    /// The zoom slider (0 … 1 along it).
    pub(super) fn room_zoom(&mut self, p: f32) {
        self.room.zoom = timeline::zoom_at(p);
    }

    /// "fit": everything there is shown around the playhead (it does not move).
    pub(super) fn room_fit(&mut self) {
        let r = &mut self.room;
        let (a, b) = if r.shows_file() { r.bounds() } else { r.roll.span(f64::from(r.time)).unwrap_or((0.0, f64::from(r.time))) };
        let w = self.view.window_w.max(1.0);
        r.zoom = timeline::fit(a, b, r.head(), r.playhead, w);
        self.room_save_prefs();
    }

    /// The one transport (space, the roll's play button): see the module's words.
    pub(super) fn room_transport(&mut self) {
        let r = &mut self.room;
        if let Some(f) = &r.file {
            f.set_paused(!f.paused());
            return;
        }
        if let Some(p) = &r.replay {
            let (_, end) = r.bounds();
            if p.paused() && p.position() >= end - 1e-3 {
                p.seek(r.roll.span(end).map_or(0.0, |s| s.0));
            }
            p.set_paused(!p.paused());
            return;
        }
        // The metronome on, the live timeline plays: paused, it holds where it is; played again,
        // it goes on from there (see `sync`).
        if r.metronome && r.view.is_none() {
            r.view = Some(r.head());
            self.room_click_sync();
            return;
        }
        if r.metronome && r.roll.is_empty() {
            let head = r.head();
            self.room_live_on(head);
            self.room_click_sync();
            return;
        }
        if !r.roll.is_empty() {
            let from = match r.view {
                Some(v) => v,
                None => r.roll.span(f64::from(r.time)).map_or(0.0, |s| s.0),
            };
            self.room_replay(from);
            return;
        }
        if let Some(s) = r.schedule.clone() {
            self.room_play(s);
        }
    }

    /// What was played, played again from `from` (on the room's clock) through the room's own
    /// source (never captured again).
    pub(super) fn room_replay(&mut self, from: f64) {
        use super::midi_play::{Event, FilePlay, Schedule};
        self.room_stop_replay();
        let now = f64::from(self.room.time);
        let mut events: Vec<Event> = Vec::new();
        for b in &self.room.roll.bars {
            let end = b.end.unwrap_or(now);
            events.push(Event { at: b.start, kind: 0x90, d1: b.pitch, d2: b.vel.max(1) });
            events.push(Event { at: end.max(b.start + 0.01), kind: 0x80, d1: b.pitch, d2: 0 });
        }
        events.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.kind.cmp(&b.kind)));
        let Some(out) = self.room_out(sound::FROM_REPLAY) else { return };
        super::trace::say(format_args!("what was played plays again from {from:.3} s ({} notes)", events.len() / 2));
        self.room_moves_again();
        let p = FilePlay::start(Schedule { events, beats: Vec::new(), source: None }, out);
        p.seek(from);
        p.set_loop(self.room_loop_span());
        self.room.view = Some(from);
        self.room.replay = Some(p);
    }

    pub(super) fn room_stop_replay(&mut self) {
        if let Some(p) = self.room.replay.take() {
            let at = p.position();
            p.stop();
            super::trace::say(format_args!("what played again stopped at {at:.3} s (its notes let go)"));
            self.room.view = Some(at);
        }
    }

    /// The roll's controls at its bottom left: the zoom slider, "fit", play/pause, the capture's
    /// dot.
    pub(super) fn room_roll_corner(&self) -> iced::Element<'_, Message> {
        use crate::ui::theme::{self, Typeset as _};
        use iced::widget::{button, container, row, slider, text, tooltip};
        let r = &self.room;
        let tip = |e: iced::Element<'static, Message>, t: String| -> iced::Element<'static, Message> {
            tooltip(e, container(text(t).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Top).gap(4).into()
        };
        let zoom = slider(0.0..=1.0, timeline::zoom_pos(r.zoom), |p| Message::Room(RoomMsg::RollZoom(p)))
            .on_release(Message::Room(RoomMsg::RollZoomDone))
            .step(0.001_f32)
            .width(110)
            .style(theme::zoom_slider);
        let fit = button(text("fit").type_size(theme::CAPTION)).padding([2, 8]).style(theme::pill).on_press(Message::Room(RoomMsg::RollFit));
        let playing = r.file.as_ref().is_some_and(|f| !f.paused()) || r.replay.as_ref().is_some_and(|p| !p.paused()) || (r.metronome && r.advancing());
        let can = r.file.is_some() || r.replay.is_some() || !r.roll.is_empty() || r.schedule.is_some() || r.metronome;
        let glyph = if playing { crate::ui::icons::Icon::Pause } else { crate::ui::icons::Icon::Play };
        let play = crate::ui::menu::icon_button(glyph, 18.0, can.then_some(Message::Room(RoomMsg::RollPlay)), playing);
        let what = if r.shows_file() { "the file" } else { "what was played" };
        let rec = self.room_capture_dot();
        // "make project": there (pressable) while bars are chosen to loop.
        let (words, tip_words) = self.room_make_words();
        let make = button(text(words).type_size(theme::CAPTION))
            .padding([2, 8])
            .style(theme::pill)
            .on_press_maybe((r.loop_span().is_some() && r.making.is_none()).then_some(Message::Room(RoomMsg::Make)));
        row![
            tip(zoom.into(), "zoom across  ⌘ + wheel".into()),
            tip(fit.into(), "fit everything around the playhead".into()),
            tip(play, format!("play or pause {what} from the playhead (space)")),
            rec,
            tip(make.into(), tip_words.into()),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center)
        .into()
    }
}
