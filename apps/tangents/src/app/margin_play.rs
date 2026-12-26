//! Playing the active canvas instrument in the canvas' left margin (the strip, see
//! `ui::play_strip`; the arithmetic is `model::margin_play`).
//!
//! **Playing.** A press on the strip sounds the line under it on the active instrument, snapped
//! to its scale (shift: the nearest semitone), at velocity 100, for as long as it is held;
//! moving up or down while held glides to the next note (the new one on, then the old one off,
//! as a finger along keys). The notes go out on the app's own MIDI port, the realtime live path
//! the computer keyboard and the drum pads play on, so every kind of instrument plays them (an
//! instrument switched off with midi out sends them out). Stopped, that is all it does.
//!
//! **Rounds.** While the arrangement plays, every note played is drawn on the canvas at once as
//! a ghost (autorepeat's dashed look, in the instrument's colour, never hit, saved or heard):
//! the step line that would render exactly the notes played, on the grid, growing with the
//! playhead while a note is held. One pass of the arrangement is a round: when the playhead goes
//! back (the loop going round, or a jump back) the round ends (a note held then ends there) and
//! a new one starts; a round with notes is kept, the last eight of them, each on the
//! instrument it was played on. Stopping keeps the round as it is (the ghost stays, ready to be
//! kept); starting again begins a new one.
//!
//! **Played elsewhere.** Notes played on the active canvas instrument from a MIDI device or the
//! computer keyboard join the round as the strip's do (they sound by their own way; see
//! `live_keys` for how they come here). Several may be held at once: a chord's notes lie on
//! lines of their own (`mp::lines`).
//!
//! **Keeping.** Tab, once nothing is held, makes the ghost shown real: one undo step, the
//! shapes (several, grouped, where the playing had gaps) on the instrument the round was played
//! on, selected; autorepeat then suggests their repeats as for a shape drawn, so the next tab
//! fills them. Escape lets the round go (with no round, the kept ones). Playing dismisses an
//! autorepeat suggestion showing; while a round's ghost shows, tab is the round's.
//!
//! **The rounds' tip.** Under the ruler, on the grid's corner by the strip, while there is a round or kept ones:
//! `‹  round 3 of 5  ›  ·  tab keeps  ·  esc clears` (the round being played: `this round`). ‹
//! and › (or the left and right arrows while the pointer is on the strip or the tip) step through
//! the kept rounds, the one chosen shown as the ghost (fainter); ✕ clears them. It shows for
//! [`TIP_FOR`] after the last note or step, while the pointer is on the strip or the tip, and
//! goes once a round is kept until the next note. An earlier round shows only while the tip
//! does (so tab never keeps one that cannot be seen). Nothing ticks for it: it goes at the next
//! tick after its time, at rest the idle one. Nothing of this is saved; it all goes with the
//! project.

use crate::ui::theme::Typeset as _;
use super::events::tap::Raw;
use super::{Message, Tangents};
use crate::model::margin_play::{self as mp, Played, Round};
use crate::model::shapes::Shape;
use crate::ui::play_strip::StripInput;
use crate::ui::theme;
use iced::widget::{button, container, mouse_area, pin, row, text};
use iced::{Alignment, Element, Length};
use std::time::{Duration, Instant};

/// How long the rounds' tip shows after the last note played or round stepped.
pub const TIP_FOR: Duration = Duration::from_secs(8);
/// How far back (ticks) the playhead must go to count as going round.
const BACK: i64 = soundcraft_time::TICKS_PER_QUARTER / 4;

/// The rounds' tip's buttons and the pointer on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripMsg {
    Back,
    Forward,
    Clear,
    TipHover(bool),
}

/// The note the strip holds.
#[derive(Clone, Copy, Debug)]
struct Held {
    pitch: u8,
    channel: u8,
    inst: usize,
    /// Its note is in the round (it was played while the arrangement played, and the round has
    /// not gone round since).
    open: bool,
}

#[derive(Default)]
pub struct MarginPlay {
    held: Option<Held>,
    /// The notes held on the devices and the computer keyboard, and the port each came on.
    live: Vec<(u8, Held)>,
    /// What came from there, on its way (empty between updates).
    heard: Vec<Raw>,
    /// The round being played, and the kept ones (oldest first).
    pub round: Round,
    pub kept: Vec<Round>,
    /// The kept round chosen in the tip (none: the round being played, or with none the last
    /// kept one).
    shown: Option<usize>,
    /// The playhead as last seen playing (a jump back is the loop going round).
    last: Option<i64>,
    was_playing: bool,
    /// When a note was last played or a round stepped (the tip shows a while after).
    touched: Option<Instant>,
    /// The pointer on the strip, on the tip.
    on_strip: bool,
    on_tip: bool,
    /// A round was just kept: the tip rests until the next note.
    done: bool,
}

/// Which round the tip and tab are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Current,
    Kept(usize),
}

impl Tangents {
    // ---- playing ----------------------------------------------------------------------------

    pub(super) fn strip_input(&mut self, input: StripInput) {
        match input {
            StripInput::Press { d, free } => self.strip_press(d, free),
            StripInput::Move { d, free } => self.strip_move(d, free),
            StripInput::Release => self.strip_release(),
            StripInput::Hover(on) => {
                self.mplay.on_strip = on;
                if on && self.mplay.done {
                    self.mplay.done = false;
                }
            }
        }
    }

    /// The pitch at degree `d` on the active instrument (its track's channel), if it has one.
    fn strip_pitch(&self, d: f64, free: bool) -> Option<(u8, u8, usize)> {
        let inst = self.studio.active;
        let track = self.studio.instruments().get(inst)?.track;
        let pitch = mp::pitch_at(&self.inst_scale(inst), d, free)?;
        Some((pitch, self.studio.audition_channel(track), inst))
    }

    fn strip_press(&mut self, d: f64, free: bool) {
        self.strip_follow();
        self.strip_release();
        let Some((pitch, channel, inst)) = self.strip_pitch(d, free) else { return };
        self.audition.key_down(channel, pitch, mp::VELOCITY);
        let open = self.strip_began(pitch, inst, self.head_ticks());
        self.mplay.held = Some(Held { pitch, channel, inst, open });
    }

    /// A note was struck on canvas instrument `inst` at `at`, on the strip or elsewhere; true
    /// when it is in the round.
    fn strip_began(&mut self, pitch: u8, inst: usize, at: i64) -> bool {
        // Playing dismisses autorepeat's ghosts.
        self.autorepeat_dismiss();
        let open = self.playing();
        if open {
            self.strip_note_on(pitch, inst, at);
        }
        self.mplay.touched = Some(Instant::now());
        self.mplay.done = false;
        self.mplay.shown = None;
        open
    }

    /// Held note `h` was let go at `at`.
    fn strip_ended(&mut self, h: Held, at: i64) {
        if h.open {
            self.strip_note_off(h.pitch, at);
        }
        self.mplay.touched = Some(Instant::now());
    }

    /// A note starts in the round at `at` (a round of another instrument is kept first).
    fn strip_note_on(&mut self, pitch: u8, inst: usize, at: i64) {
        let m = &mut self.mplay;
        if m.round.inst != inst && !m.round.notes.is_empty() {
            let done = std::mem::take(&mut m.round);
            mp::keep(&mut m.kept, done);
        }
        m.round.inst = inst;
        let from = at.clamp(0, self.studio.total_ticks());
        self.mplay.round.notes.push(Played { pitch, from, to: None });
    }

    /// The round's held note of `pitch` ends at `at`.
    fn strip_note_off(&mut self, pitch: u8, at: i64) {
        if let Some(n) = self.mplay.round.notes.iter_mut().rev().find(|n| n.to.is_none() && n.pitch == pitch) {
            n.to = Some(at.max(n.from));
        }
    }

    /// Every note held in the round ends there at `at`; what is held is in it no more.
    fn strip_close(&mut self, at: i64) {
        for n in self.mplay.round.notes.iter_mut().filter(|n| n.to.is_none()) {
            n.to = Some(at.max(n.from));
        }
        self.strip_shut();
    }

    /// What is held is in the round no more.
    fn strip_shut(&mut self) {
        let m = &mut self.mplay;
        m.held.iter_mut().chain(m.live.iter_mut().map(|l| &mut l.1)).for_each(|h| h.open = false);
    }

    /// Whether a note is held, on the strip or elsewhere.
    fn strip_holding(&self) -> bool {
        self.mplay.held.is_some() || !self.mplay.live.is_empty()
    }

    // ---- played elsewhere -------------------------------------------------------------------

    /// The notes played on the devices and the computer keyboard since the last update.
    fn strip_listen(&mut self) {
        let mut raw = std::mem::take(&mut self.mplay.heard);
        self.live.ear().canvas().drain(&mut raw);
        if !raw.is_empty() {
            let now = self.head_ticks();
            let per_sec = self.studio.bpm() / 60.0 * soundcraft_time::TICKS_PER_QUARTER as f64;
            let wall = Instant::now();
            for m in raw.drain(..) {
                let at = now - (wall.saturating_duration_since(m.when).as_secs_f64() * per_sec).round() as i64;
                match (m.kind(), m.bytes) {
                    (0x90, [_, pitch, vel]) if vel > 0 => self.live_began(m.port, m.channel() + 1, pitch, at),
                    (0x80 | 0x90, [_, pitch, _]) => self.live_ended(m.port, m.channel() + 1, pitch, at),
                    _ => {}
                }
            }
        }
        self.mplay.heard = raw;
        // A key whose release never came (its device was pulled out) is held no more.
        if !self.mplay.live.is_empty() {
            let keys = std::sync::Arc::clone(self.audition.held());
            let gone = |l: &(u8, Held)| !keys.pitches(|p, c| (p, c + 1) == (l.0, l.1.channel)).contains(&l.1.pitch);
            self.live_drop(gone);
        }
    }

    fn live_began(&mut self, port: u8, channel: u8, pitch: u8, at: i64) {
        let track = if port == self.live.port() { Some(self.studio.synth) } else { self.live_track().0 };
        let inst = self.studio.active;
        // Only what plays the canvas instrument in front.
        if track.is_none() || self.studio.instruments().get(inst).map(|i| i.track) != track {
            return;
        }
        self.live_ended(port, channel, pitch, at);
        let open = self.strip_began(pitch, inst, at);
        self.mplay.live.push((port, Held { pitch, channel, inst, open }));
    }

    fn live_ended(&mut self, port: u8, channel: u8, pitch: u8, at: i64) {
        let Some(i) = self.mplay.live.iter().position(|(p, h)| (*p, h.channel, h.pitch) == (port, channel, pitch)) else { return };
        let (_, h) = self.mplay.live.swap_remove(i);
        self.strip_ended(h, at);
    }

    /// The live notes that are `gone` end now.
    fn live_drop(&mut self, gone: impl Fn(&(u8, Held)) -> bool) {
        let ended: Vec<_> = self.mplay.live.extract_if(.., |l| gone(l)).collect();
        for (_, h) in ended {
            self.strip_ended(h, self.strip_now());
        }
    }

    /// The playhead, or where it stopped.
    fn strip_now(&self) -> i64 {
        if self.playing() { self.head_ticks() } else { self.mplay.last.unwrap_or_else(|| self.head_ticks()) }
    }

    fn strip_move(&mut self, d: f64, free: bool) {
        let Some(h) = self.mplay.held else { return };
        let Some((pitch, channel, inst)) = self.strip_pitch(d, free) else { return };
        if pitch == h.pitch || inst != h.inst {
            return;
        }
        // Legato: the next note on, then the last one off.
        self.audition.key_down(channel, pitch, mp::VELOCITY);
        self.audition.key_up(h.channel, h.pitch);
        let open = self.playing();
        if open {
            let now = self.head_ticks();
            if h.open {
                self.strip_note_off(h.pitch, now);
            }
            self.strip_note_on(pitch, inst, now);
        }
        self.mplay.held = Some(Held { pitch, channel, inst, open });
        self.mplay.touched = Some(Instant::now());
    }

    /// The held note ends (the button up, the window's focus lost, the project left).
    pub(super) fn strip_release(&mut self) {
        let Some(h) = self.mplay.held.take() else { return };
        self.audition.key_up(h.channel, h.pitch);
        self.strip_ended(h, self.strip_now());
    }

    /// After every message: the transport followed. Starting begins a round; going back (the loop
    /// round) ends it and begins another; stopping ends a held note's part in it.
    pub(super) fn strip_follow(&mut self) {
        // Another instrument in front: the held note ends.
        if self.mplay.held.is_some_and(|h| h.inst != self.studio.active) {
            self.strip_release();
        }
        let active = self.studio.active;
        if self.mplay.live.iter().any(|l| l.1.inst != active) {
            self.live_drop(|l| l.1.inst != active);
        }
        let playing = self.playing();
        let now = self.head_ticks();
        let total = self.studio.total_ticks();
        match (self.mplay.was_playing, playing) {
            (false, true) => self.strip_new_round(),
            (true, true) if self.mplay.last.is_some_and(|l| now < l - BACK) => {
                // Gone round: a note held ends where the loop turned (at the end, going round
                // the whole arrangement).
                let last = self.mplay.last.unwrap_or(total);
                self.strip_close(if last >= total / 2 { total } else { last });
                self.strip_new_round();
            }
            (true, false) => {
                let at = self.mplay.last.unwrap_or(now);
                self.strip_close(at);
            }
            _ => {}
        }
        self.mplay.was_playing = playing;
        self.mplay.last = playing.then_some(now);
        self.strip_listen();
    }

    /// The round ends (kept if it has notes) and a new one begins; a held note is in neither.
    fn strip_new_round(&mut self) {
        self.strip_shut();
        let m = &mut self.mplay;
        let done = std::mem::take(&mut m.round);
        m.round.inst = done.inst;
        mp::keep(&mut m.kept, done);
        m.shown = None;
    }

    /// The instrument changed, the project closed: the held note ends.
    pub(super) fn strip_forget(&mut self) {
        self.strip_release();
        self.mplay = MarginPlay::default();
    }

    // ---- the ghost, the tip -----------------------------------------------------------------

    /// Whether the rounds' tip shows (see the module notes).
    pub(super) fn strip_tip_shows(&self) -> bool {
        let m = &self.mplay;
        if m.done || (m.round.notes.is_empty() && m.kept.is_empty()) {
            return false;
        }
        let now = self.last_tick.unwrap_or_else(Instant::now);
        m.on_strip || m.on_tip || m.touched.is_some_and(|t| now.saturating_duration_since(t) < TIP_FOR)
    }

    fn strip_choice(&self) -> Option<Choice> {
        let m = &self.mplay;
        let tip = self.strip_tip_shows();
        match m.shown {
            Some(i) if tip && i < m.kept.len() => Some(Choice::Kept(i)),
            _ if !m.round.notes.is_empty() && !m.done => Some(Choice::Current),
            _ if tip => m.kept.len().checked_sub(1).map(Choice::Kept),
            _ => None,
        }
    }

    fn strip_round(&self, c: Choice) -> Option<&Round> {
        match c {
            Choice::Current => Some(&self.mplay.round),
            Choice::Kept(i) => self.mplay.kept.get(i),
        }
    }

    /// Round `r`'s notes placed on its instrument's grid (a held one ending at `now`), and the
    /// shapes that render them.
    fn round_shapes(&self, r: &Round, now: i64) -> Vec<Shape> {
        let Some(inst) = self.studio.instruments().get(r.inst).map(|i| i.track) else { return Vec::new() };
        let steps = self.grid_of(inst).steps_in(self.studio.ticks_per_bar());
        let scale = self.inst_scale(r.inst);
        let shapes = mp::lines(&r.notes).into_iter().flat_map(|l| mp::shapes_of(&mp::placed(&l, steps, self.studio.total_ticks(), now), r.inst, &scale));
        self.shapes_from_notes(shapes.collect(), &scale, steps)
    }

    /// The ghost for the canvas, and whether it is an earlier round's.
    pub(super) fn strip_ghost(&self) -> (Vec<Shape>, bool) {
        let Some(c) = self.strip_choice() else { return (Vec::new(), false) };
        let Some(r) = self.strip_round(c) else { return (Vec::new(), false) };
        (self.round_shapes(r, self.head_ticks()), matches!(c, Choice::Kept(_)))
    }

    /// The tip's words: which round, how many.
    fn strip_tip_words(&self) -> Option<String> {
        let c = self.strip_choice()?;
        let n = self.mplay.kept.len();
        Some(match c {
            Choice::Current => "this round".into(),
            Choice::Kept(i) => format!("round {} of {n}", i + 1),
        })
    }

    // ---- keys and the tip's buttons ---------------------------------------------------------

    /// Tab: the round shown kept (true), unless none shows (false: tab does what it did). While
    /// a note is held tab waits (taken, nothing done).
    pub(super) fn strip_tab(&mut self) -> bool {
        let Some(c) = self.strip_choice() else { return false };
        if self.strip_holding() {
            return true;
        }
        let Some(r) = self.strip_round(c).cloned() else { return false };
        self.strip_keep(r);
        match c {
            Choice::Current => self.mplay.round.notes.clear(),
            Choice::Kept(i) => {
                self.mplay.kept.remove(i);
            }
        }
        self.mplay.shown = None;
        self.mplay.done = true;
        true
    }

    /// Round `r` on the canvas as shapes: one undo step, selected; autorepeat suggests for them.
    fn strip_keep(&mut self, r: Round) {
        let mut shapes = self.round_shapes(&r, self.studio.total_ticks());
        if shapes.is_empty() {
            return;
        }
        if shapes.len() > 1 {
            let g = crate::model::group::next_id(&self.canvas.shapes);
            shapes.iter_mut().for_each(|s| s.group = vec![g]);
        }
        let mut all = self.canvas.shapes.clone();
        let n = all.len();
        all.extend(shapes);
        self.edit_shapes("play", all);
        self.view.shape_sel = (n..self.canvas.shapes.len()).collect();
        self.view.anchor_sel = None;
        self.view.focus = crate::state::Focus::Notes;
        let ids: Vec<u64> = self.canvas.shapes[n..].iter().map(|s| s.id).collect();
        self.suggest_made(&ids);
    }

    /// Escape: the round being played goes, else (the tip showing) the kept ones. False: none.
    pub(super) fn strip_escape(&mut self) -> bool {
        match self.strip_choice() {
            Some(Choice::Current) => {
                self.mplay.round.notes.clear();
                self.strip_shut();
                true
            }
            Some(Choice::Kept(_)) => {
                self.strip_clear();
                true
            }
            None => false,
        }
    }

    fn strip_clear(&mut self) {
        self.mplay.kept.clear();
        self.mplay.shown = None;
    }

    /// The left and right arrows step through the rounds while the pointer is on the strip or
    /// the tip and it shows.
    pub(super) fn strip_takes_arrows(&self) -> bool {
        (self.mplay.on_strip || self.mplay.on_tip) && self.strip_tip_shows()
    }

    /// One round back (`by` −1) or on (+1): the kept ones, oldest first, then the round being
    /// played if it has notes.
    pub(super) fn strip_step(&mut self, by: i64) {
        let Some(c) = self.strip_choice() else { return };
        let n = self.mplay.kept.len() as i64;
        let current = !self.mplay.round.notes.is_empty();
        let last = if current { n } else { n - 1 };
        let at = match c {
            Choice::Current => n,
            Choice::Kept(i) => i as i64,
        };
        let to = (at + by).clamp(0, last.max(0));
        self.mplay.shown = (to < n).then_some(to as usize);
        self.mplay.touched = Some(Instant::now());
    }

    pub(super) fn strip_msg(&mut self, m: StripMsg) {
        match m {
            StripMsg::Back => self.strip_step(-1),
            StripMsg::Forward => self.strip_step(1),
            StripMsg::Clear => {
                self.strip_clear();
                if self.mplay.round.notes.is_empty() {
                    self.mplay.done = true;
                }
            }
            StripMsg::TipHover(on) => self.mplay.on_tip = on,
        }
    }

    /// The rounds' tip over the editors' column, under the canvas' ruler by the strip (`top`:
    /// the canvas' top in the column). Always one layer (empty while it does not show).
    pub(super) fn strip_tip_layer(&self, top: f32) -> Element<'_, Message> {
        let Some(words) = self.strip_tip_words().filter(|_| self.strip_tip_shows()) else {
            return iced::widget::Space::new().width(Length::Fill).height(Length::Fill).into();
        };
        let c = self.strip_choice();
        let n = self.mplay.kept.len();
        let can_back = match c {
            Some(Choice::Current) => n > 0,
            Some(Choice::Kept(i)) => i > 0,
            None => false,
        };
        let can_on = matches!(c, Some(Choice::Kept(i)) if i + 1 < n || !self.mplay.round.notes.is_empty());
        let small = |s: &'static str, on: bool, m: StripMsg| {
            let t = text(s).type_size(theme::CAPTION).color(if on { theme::text() } else { theme::text_faint() });
            button(t).padding([0, 5]).style(theme::icon_button(false)).on_press_maybe(on.then_some(Message::Strip(m)))
        };
        let faint = |s: String| text(s).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
        let hint = if self.strip_holding() { "· let go, then tab keeps" } else { "· tab keeps · esc clears" };
        let body = row![
            small("‹", can_back, StripMsg::Back),
            text(words).type_size(theme::CAPTION).color(theme::text()).wrapping(text::Wrapping::None),
            small("›", can_on, StripMsg::Forward),
            faint(hint.into()),
            small("✕", n > 0, StripMsg::Clear),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        let tip = container(body).padding([2, 6]).style(theme::popover);
        let tip = mouse_area(tip).on_enter(Message::Strip(StripMsg::TipHover(true))).on_exit(Message::Strip(StripMsg::TipHover(false)));
        // On the grid's top left corner: clear of the rail's submenu over the margin and of
        // the edge handles in it.
        let x = crate::model::viewport::GUTTER + 6.0;
        pin(tip).x(x).y(top + crate::model::notes::RULER_H + 4.0).into()
    }

    /// Screenshots (see `look_step`): `play` (shown playing in bar 2, a phrase played, its last
    /// note held: the ghost growing), `rounds` (three rounds kept, the second chosen in the
    /// tip), `kept` (the phrase kept with tab: autorepeat's suggestion).
    pub(super) fn look_strip(&mut self, what: &str) -> bool {
        self.set_editor(crate::state::Editor::Canvas);
        if self.studio.bars() < 4 && self.studio.action("bars", |s, k| s.set_bars(k, 4)).is_err() {
            return false;
        }
        self.sync();
        let q = soundcraft_time::TICKS_PER_QUARTER;
        let s = q / 4;
        let n = |pitch: u8, from: i64, to: i64| Played { pitch, from, to: Some(to) };
        let phrase = vec![n(57, 0, 2 * s), n(60, 2 * s, 3 * s), n(64, 3 * s, q + 2 * s), n(62, q + 2 * s, 2 * q), n(60, 3 * q, 4 * q - s)];
        let inst = self.studio.active;
        let now = Instant::now();
        match what {
            "play" | "kept" => {
                let mut notes = phrase;
                notes.push(Played { pitch: 64, from: 4 * q + s, to: Some(5 * q) });
                notes.push(Played { pitch: 67, from: 5 * q, to: None });
                self.mplay.round = Round { inst, notes };
                let at = 6 * q + 2 * s;
                self.shot_play = Some(at);
                self.mplay.was_playing = true;
                self.mplay.last = Some(at);
                self.mplay.held = Some(Held { pitch: 67, channel: 1, inst, open: true });
                self.mplay.touched = Some(now);
                if what == "kept" {
                    self.mplay.held = None;
                    self.strip_note_off(67, 7 * q);
                    self.shot_play = None;
                    self.mplay.was_playing = false;
                    self.mplay.last = None;
                    return self.strip_tab();
                }
            }
            "rounds" => {
                for k in 0..3u8 {
                    let notes = phrase.iter().map(|p| Played { pitch: p.pitch + [0, 3, 5][usize::from(k)], ..*p }).collect();
                    self.mplay.kept.push(Round { inst, notes });
                }
                self.mplay.shown = Some(1);
                self.mplay.touched = Some(now);
                self.mplay.on_strip = true;
            }
            _ => return false,
        }
        true
    }

    /// Tests and looks: the strip's state.
    #[cfg(test)]
    pub(super) fn strip_held(&self) -> Option<u8> {
        self.mplay.held.map(|h| h.pitch)
    }
}

#[cfg(test)]
mod tests;
