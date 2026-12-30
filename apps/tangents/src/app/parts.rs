//! Parts: a recorded piano roll part longer than the arrangement, and an audio loop's file,
//! shown whole in the inspector with the window of it that plays.
//!
//! A piano roll take that runs past the arrangement's end (recorded playing through) is kept
//! whole in its track's clip, which stays as long as the part while the arrangement keeps its
//! length (`Studio::parts`; the setting `TrackSettings::part`). The engine plays a window of
//! the clip, cycling at the window's own length (`soundcraft_mix::FreeRun::set_part`): longer
//! than the arrangement it runs on the free clock and plays through the loop wraps, as a long
//! audio loop does; as long or shorter it repeats from the arrangement's start, as a loop's
//! window does. Moving the window rewrites no notes: the player reads it each block, and ends
//! what sounds where the window ends or moves.
//!
//! The inspector's "part" section (`ui::part_editor`) draws the whole part with its window: drag
//! an end to set the loop's start or end, the window to slide it (keeping its length). Drags snap
//! to the part's own grid (`PartSnap`, a quarter note unless set; alt-drag does not snap); a loop
//! is at least one snap step long (a sixteenth with snap off). Each drag is one undo step.
//!
//! "fit arrangement" makes the arrangement the loop's length, rounded up to whole bars: longer,
//! the other tracks play their old bars over and over into the new ones (the "×2" copy,
//! generalised; see `bars`); shorter, it cuts as "−1" does. The part's own track is not copied.
//!
//! **Start**: where in the loop playback begins when the arrangement plays from the top (bars
//! and beats into the window, from its beginning, 1.1 by default), the same control for a
//! piano roll part and an audio loop: a stepper (by the part's snap) and a flag in the part
//! editor to drag (snapped; alt does not snap). It is the loop's anchor read the other way
//! round (`settings::Part::start`; an audio loop's `phase`, see `start_of`), so it rewrites no
//! notes and no audio: the player reads it each block, ending what sounds where it moves (an
//! audio loop's jump is smoothed, see `soundcraft_mix`'s strip). Each change is one undo step.
//! Moving or resizing the window keeps it (from the window's new beginning; past its new end,
//! at the beginning). The roll and the audio lane flag where the loop begins when it does not
//! begin at the top (see `loop_flags`).

use crate::ui::theme::Typeset as _;
use super::audio_view::label;
use super::{Message, Tangents};
use crate::audio_tracks::window_in;
use crate::model::audio::Mode;
use crate::model::part_view::PartView;
use crate::model::settings::{self, PartSnap};
use crate::ui::controls;
use crate::ui::menu::caption;
use crate::ui::part_editor::{Content, Grip, PartEditor, PartInput};
use crate::ui::theme;
use iced::widget::{canvas, column, row, space, text};
use iced::{Alignment, Element, Length};
use soundcraft_engine::model::TrackId;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum PartMsg {
    Input(u64, PartInput),
    Snap(u64, PartSnap),
    /// The arrangement made the loop's length.
    Fit(u64),
    /// The roll steps to the long loop's next (1) or previous (-1) pass.
    Page(u64, i64),
    /// The start a snap step later (1) or earlier (-1).
    Start(u64, i64),
}

/// A window being dragged: what was held, where, the window then, the gesture and its mark.
pub struct PartDrag {
    track: TrackId,
    grip: Grip,
    at: f32,
    window: (i64, i64),
    /// The start then (ticks into the window).
    start: i64,
    key: String,
    mark: u64,
}

/// What a track's part is: its length, its window (from, length), all in ticks; an audio loop's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub len: i64,
    pub window: (i64, i64),
    pub audio: bool,
}

/// The shortest loop at snap step `step` (a sixteenth with snap off).
pub fn shortest(step: Option<i64>) -> i64 {
    step.unwrap_or(soundcraft_time::TICKS_PER_QUARTER / 4).max(1)
}

/// The window after a drag of `grip` by `by` ticks from `window` (from, length) in a part `len`
/// long: an end moves (the other stays), the window slides (keeping its length); snapped to
/// multiples of `step` from the part's start unless `free`; at least [`shortest`] long, inside
/// the part.
pub fn dragged(grip: Grip, window: (i64, i64), len: i64, by: i64, step: Option<i64>, free: bool) -> (i64, i64) {
    let snap = |t: i64| match step.filter(|_| !free) {
        Some(s) => (t as f64 / s as f64).round() as i64 * s,
        None => t,
    };
    let least = shortest(step).min(len);
    let (from, w) = window;
    let end = from + w;
    match grip {
        Grip::Start => {
            let at = snap(from + by).clamp(0, (end - least).max(0));
            (at, end - at)
        }
        Grip::End => {
            let at = snap(end + by).clamp((from + least).min(len), len);
            (from, at - from)
        }
        Grip::Body => (snap(from + by).clamp(0, (len - w).max(0)), w),
        // The start's flag moves no window (see `dragged_start`).
        Grip::Flag => window,
    }
}

/// A start `start` (ticks into a loop `w` long) a step of `step` ticks later (`by` > 0) or
/// earlier, onto the step's grid from the loop's beginning; it stays inside the loop.
pub fn stepped(start: i64, by: i64, step: i64, w: i64) -> i64 {
    let step = step.max(1);
    let to = if by > 0 { (start.div_euclid(step) + 1) * step } else { ((start + step - 1).div_euclid(step) - 1) * step };
    if to < 0 || to >= w { start } else { to }
}

/// The start dragged `by` ticks from `start` in a loop `w` long: on multiples of `step` from
/// the loop's beginning unless `free` (or no step), inside the loop.
pub fn dragged_start(start: i64, by: i64, w: i64, step: Option<i64>, free: bool) -> i64 {
    let last = (w - 1).max(0);
    match step.filter(|_| !free).map(|s| s.max(1)) {
        Some(s) => {
            let at = (((start + by) as f64 / s as f64).round() as i64 * s).max(0);
            if at > last { last / s * s } else { at }
        }
        None => (start + by).clamp(0, last),
    }
}

/// What the window plays, in words, counted from 1: bars where it is whole bars, else beats
/// ("plays bars 2–3 of 4", "plays 6.5 beats from beat 5 of 16").
pub fn window_words(from: i64, w: i64, len: i64, bar: i64) -> String {
    let bar = bar.max(1);
    if from % bar == 0 && w % bar == 0 && len % bar == 0 {
        let (a, b) = (from / bar + 1, (from + w) / bar);
        let span = if a == b { format!("bar {a}") } else { format!("bars {a}–{b}") };
        return format!("plays {span} of {}", len / bar);
    }
    let q = soundcraft_time::TICKS_PER_QUARTER as f64;
    let beat = |t: i64| {
        let b = t as f64 / q;
        if (b - b.round()).abs() < 1e-6 { format!("{}", b.round()) } else { format!("{b:.2}") }
    };
    format!("plays {} beats from beat {} of {}", beat(w), beat(from + soundcraft_time::TICKS_PER_QUARTER), beat(len))
}

/// Whole bars holding `ticks`, bars `bar` long (at least one).
pub fn bars_for(ticks: i64, bar: i64) -> i64 {
    ((ticks + bar.max(1) - 1) / bar.max(1)).max(1)
}

/// A start (ticks into a loop) in bars and beats, counted from 1 as the bars are, with the
/// sixteenth after them where it is not on a beat ("1.1", "15.3", "2.1.3").
pub fn start_words(ticks: i64, bar: i64, beat: i64) -> String {
    let (bar, beat) = (bar.max(1), beat.max(1));
    let (b, rest) = (ticks.div_euclid(bar), ticks.rem_euclid(bar));
    let (k, rest) = (rest / beat, rest % beat);
    let six = soundcraft_time::TICKS_PER_QUARTER / 4;
    if rest == 0 { format!("{}.{}", b + 1, k + 1) } else { format!("{}.{}.{}", b + 1, k + 1, rest / six.max(1) + 1) }
}

/// Opening a file from before version 4 (see `Projects::prepare`): a recorded piano roll part
/// or audio loop longer than the arrangement was anchored where its take began on the song, so
/// played from the top it began with its last bars and then wrapped round to its beginning (see
/// `model::rec_take::kept_anchor`). Nothing else set those starts then (there was no control
/// for them), so such a part or loop now starts at its beginning. Parts and loops as long as
/// the arrangement or shorter keep theirs: they repeat on its bars where they were played.
/// Returns whether anything changed.
pub fn repair_long_starts(studio: &crate::studio::Studio, tracks: &mut settings::Tracks) -> bool {
    let total = studio.total_ticks();
    let bar = studio.ticks_per_bar() as f64;
    let mut changed = false;
    for (id, s) in tracks.iter_mut() {
        if let Some(p) = s.part.as_mut()
            && p.window > total
            && p.anchor != 0
        {
            p.anchor = 0;
            changed = true;
        }
        let Some(phase) = s.phase.filter(|p| *p != 0.0) else { continue };
        let Some(a) = id.parse().ok().and_then(|t| studio.audio_track(TrackId(t))) else { continue };
        let (_, bars) = window_in(s.window.map(|w| (w.from, w.bars)), a.layout.bars);
        if a.layout.mode == Mode::Loop && (bars * bar).round() as i64 > total && phase.rem_euclid(bars.max(1e-9)) != 0.0 {
            s.phase = Some(0.0);
            changed = true;
        }
    }
    changed
}

impl Tangents {
    pub(super) fn part(&mut self, m: PartMsg) {
        match m {
            PartMsg::Snap(t, snap) => {
                // A setting of the moment, not an undo step.
                let mut all = self.projects.meta.tracks.clone();
                let mut s = settings::of(&all, t);
                s.part_snap = (snap != PartSnap::default()).then_some(snap);
                settings::put(&mut all, t, s);
                self.projects.set_tracks(all);
                if self.view.popup == Some(crate::state::Popup::PartSnap(t)) {
                    self.view.popup = None;
                }
            }
            PartMsg::Fit(t) => self.fit_arrangement(TrackId(t)),
            PartMsg::Page(t, by) => {
                let t = TrackId(t);
                let pages = self.part_view(t).map_or(1, |v| v.pages());
                let now = self.part_pages.get(&t).copied().unwrap_or(0);
                self.part_pages.insert(t, (now + by).clamp(0, pages - 1));
                self.apply_views();
            }
            PartMsg::Input(t, i) => self.part_input(TrackId(t), i),
            PartMsg::Start(t, by) => {
                let t = TrackId(t);
                let Some((start, w)) = self.start_of(t) else { return };
                let step = shortest(self.part_snap(t).ticks(self.studio.ticks_per_bar()));
                let to = stepped(start, by, step, w);
                if to == start {
                    return;
                }
                let key = self.studio.gesture("part-start");
                let mark = self.new_mark();
                let r = self.set_start(&key, mark, t, to);
                self.studio.end_gesture();
                self.report(r);
            }
        }
    }

    fn part_input(&mut self, t: TrackId, i: PartInput) {
        match i {
            PartInput::Press { grip, at } => {
                let Some(shown) = self.shown_part(t) else { return };
                let start = self.start_of(t).map_or(0, |s| s.0);
                let key = self.studio.gesture(if grip == Grip::Flag { "part-start" } else { "part-window" });
                let mark = self.new_mark();
                self.part_drag = Some(PartDrag { track: t, grip, at, window: shown.window, start, key, mark });
            }
            PartInput::Drag { at, free } => {
                let Some(d) = &self.part_drag else { return };
                let Some(shown) = self.shown_part(d.track) else { return };
                let by = (f64::from(at - d.at) * shown.len as f64).round() as i64;
                let step = self.part_snap(d.track).ticks(self.studio.ticks_per_bar());
                let (track, key, mark) = (d.track, d.key.clone(), d.mark);
                let r = if d.grip == Grip::Flag {
                    let to = dragged_start(d.start, by, shown.window.1, step, free);
                    self.set_start(&key, mark, track, to)
                } else {
                    let w = dragged(d.grip, d.window, shown.len, by, step, free);
                    self.set_window(&key, mark, track, w)
                };
                self.report(r);
            }
            PartInput::Release => {
                if self.part_drag.take().is_some() {
                    self.studio.end_gesture();
                }
            }
        }
    }

    /// Within gesture `key`, under canvas mark `mark`: track `t`'s window (from, length) ticks.
    /// Its start stays where it is in the window (at its beginning if the window is now
    /// shorter than that).
    pub(super) fn set_window(&mut self, key: &str, mark: u64, t: TrackId, (from, w): (i64, i64)) -> Result<(), String> {
        let Some(shown) = self.shown_part(t) else { return Ok(()) };
        if shown.window == (from, w) {
            return Ok(());
        }
        let start = self.start_of(t).map_or(0, |s| s.0);
        let start = if start < w { start } else { 0 };
        if shown.audio {
            let bar = self.studio.ticks_per_bar().max(1) as f64;
            let whole = (from, w) == (0, shown.len);
            let window = (!whole).then(|| settings::Window { from: from as f64 / bar, bars: w as f64 / bar });
            let phase = self.phase_for(t, start, w);
            return self.set_audio_settings(key, mark, t, |s| (s.window, s.phase) = (window, phase));
        }
        let mut all = self.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        let Some(p) = s.part.as_mut() else { return Ok(()) };
        (p.from, p.window) = (from, w);
        *p = p.with_start(start);
        let part = *p;
        settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        self.mark_settings(key, mark)?;
        self.studio.parts.insert(t, part);
        // Heard at once.
        self.apply_free_run();
        Ok(())
    }

    /// Track `t`'s start, and its loop's length (ticks): where in the loop playback begins when
    /// the arrangement plays from the top (see the module notes). A piano roll part's, or an
    /// audio loop's: its window begins on its phase (or its first tile) and every window length.
    pub(super) fn start_of(&self, t: TrackId) -> Option<(i64, i64)> {
        let shown = self.shown_part(t)?;
        let w = shown.window.1.max(1);
        if !shown.audio {
            let p = self.studio.parts.get(&t)?;
            return Some((p.start(), w));
        }
        let a = self.audio_of(t)?;
        let tpb = self.studio.ticks_per_bar() as f64;
        let anchor = a.layout.phase.map_or(a.clips.first().map_or(0, |c| c.0), |p| (p * tpb).round() as i64);
        Some(((-anchor).rem_euclid(w), w))
    }

    /// Audio loop `t`'s phase (bars) for start `start` in a window `w` ticks long: none where
    /// that is where it is laid out from anyway.
    fn phase_for(&self, t: TrackId, start: i64, w: i64) -> Option<f64> {
        let anchor = (-start).rem_euclid(w.max(1));
        let laid = self.audio_of(t).and_then(|a| a.clips.first().map(|c| c.0)).unwrap_or(0);
        (anchor != 0 || laid != 0).then(|| anchor as f64 / self.studio.ticks_per_bar().max(1) as f64)
    }

    /// Within gesture `key`, under canvas mark `mark`: track `t`'s start (ticks into its loop,
    /// see the module notes), heard at once.
    pub(super) fn set_start(&mut self, key: &str, mark: u64, t: TrackId, start: i64) -> Result<(), String> {
        let Some((now, w)) = self.start_of(t) else { return Ok(()) };
        let start = start.clamp(0, w - 1);
        if start == now {
            return Ok(());
        }
        if self.shown_part(t).is_some_and(|s| s.audio) {
            let phase = self.phase_for(t, start, w);
            self.set_audio_settings(key, mark, t, |s| s.phase = phase)?;
            self.apply_free_run();
            return Ok(());
        }
        let mut all = self.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        let Some(p) = s.part.as_mut() else { return Ok(()) };
        *p = p.with_start(start);
        let part = *p;
        settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        self.mark_settings(key, mark)?;
        self.studio.parts.insert(t, part);
        self.apply_free_run();
        Ok(())
    }

    /// Where track `t`'s loop begins anew in the arrangement (ticks; a long piano roll part's on
    /// the pass the roll shows), flagged in the roll and the audio lane: nowhere while it begins
    /// at the top (its start at its beginning).
    pub(super) fn loop_flags(&self, t: TrackId) -> Vec<i64> {
        if self.start_of(t).is_none_or(|s| s.0 == 0) {
            return Vec::new();
        }
        if self.studio.parts.contains_key(&t) {
            return self.part_view(t).map(|v| v.beginnings()).unwrap_or_default();
        }
        let total = self.studio.total_ticks();
        let Some(a) = self.audio_of(t) else { return Vec::new() };
        let (start, w) = self.start_of(t).unwrap_or((0, 1));
        if w > total {
            // Bar-locked on the free clock: where it begins anew in the pass playing (stopped,
            // the first), as the lane draws that pass.
            let (_, end) = self.studio.loop_range();
            let n = if self.player.is_playing() { crate::model::audio::pass_of(self.player.lap_position(), self.player.position(), end) } else { 0 };
            let at = (-start - n * total).rem_euclid(w);
            return if at < total { vec![at] } else { Vec::new() };
        }
        self.studio.loop_parts(a).into_iter().map(|p| p.0).filter(|&at| at >= 0 && at < total).collect()
    }

    /// "fit arrangement": the arrangement the loop's length in whole bars (see the module notes),
    /// one undo step.
    fn fit_arrangement(&mut self, t: TrackId) {
        let Some(shown) = self.shown_part(t) else { return };
        let bar = self.studio.ticks_per_bar();
        let now = self.studio.bars();
        let bars = bars_for(shown.window.1, bar).min(crate::model::bars::MAX_BARS);
        if bars == now {
            self.status = Some(("the arrangement is the loop's length already".into(), std::time::Instant::now()));
            return;
        }
        let key = self.studio.gesture("fit-arrangement");
        let r = if bars > now { self.grow_in(&key, bars) } else { self.cut_in(&key, bars, 2 * bars == now) };
        self.studio.end_gesture();
        self.report(r);
        super::keep_the_beat(&self.player, &self.studio);
    }

    /// The part editor's snap for track `t`.
    pub(super) fn part_snap(&self, t: TrackId) -> PartSnap {
        self.settings_of(t).part_snap.unwrap_or_default()
    }

    /// Track `t`'s part as the editor shows it: a piano roll part, or an audio loop's file.
    pub(super) fn shown_part(&self, t: TrackId) -> Option<Shown> {
        if let Some(p) = self.studio.parts.get(&t) {
            return Some(Shown { len: p.len, window: (p.from, p.window), audio: false });
        }
        let a = self.audio_of(t).filter(|a| a.source.is_some() && a.layout.mode == Mode::Loop)?;
        let bar = self.studio.ticks_per_bar() as f64;
        let whole = a.layout.bars;
        let (from, bars) = window_in(a.layout.window, whole);
        let ticks = |b: f64| (b * bar).round() as i64;
        Some(Shown { len: ticks(whole).max(1), window: (ticks(from), ticks(bars).max(1)), audio: true })
    }

    /// The parts as the settings say, to the studio (for the piano roll tracks there are).
    pub(super) fn apply_parts(&mut self) {
        let have: Vec<TrackId> = self.studio.roll_tracks().into_iter().map(|i| i.track).collect();
        let parts = have.into_iter().filter_map(|t| self.settings_of(t).part.map(|p| (t, p))).collect();
        self.studio.set_parts(parts);
    }

    /// How the roll shows track `t`'s part (see `model::part_view`): none where the part is
    /// the arrangement exactly (from its start, as long), so nothing needs placing.
    fn part_view(&self, t: TrackId) -> Option<PartView> {
        let p = self.studio.parts.get(&t)?;
        let total = self.studio.total_ticks().max(1);
        let w = p.window.max(1);
        if p.from == 0 && p.anchor == 0 && w == total {
            return None;
        }
        let page = self.part_pages.get(&t).copied().unwrap_or(0);
        let v = PartView { from: p.from, w, anchor: p.anchor, total, page, heard: self.part_heard };
        Some(PartView { page: v.page.clamp(0, v.pages() - 1), ..v })
    }

    /// The roll's views of the parts, as the windows, the arrangement and the pages are; the
    /// edited notes read again through them (the selection keeps what still shows).
    pub(super) fn apply_views(&mut self) {
        let mut views = std::collections::HashMap::new();
        for inst in self.studio.roll_tracks() {
            if let Some(v) = self.part_view(inst.track) {
                views.insert(inst.clip, v);
            }
        }
        if views == self.studio.views {
            return;
        }
        self.studio.views = views;
        self.notes = self.studio.notes();
        let shown = &self.notes;
        self.view.selection.retain(|n| shown.contains(n));
    }

    /// While playing: the roll shows each long loop as the arrangement's pass heard plays it
    /// (see `PartView::heard`), and its page is the one the heard playhead is in; stopped, the
    /// page it was on.
    pub(super) fn follow_parts(&mut self) {
        let heard = self.ear().filter(|_| self.shot_play.is_none()).map(|e| e.pass);
        let mut moved = std::mem::replace(&mut self.part_heard, heard) != heard;
        if heard.is_some() {
            for (t, p) in self.studio.parts.clone() {
                let Some(v) = self.part_view(t).filter(|v| !v.tiled()) else { continue };
                let shown = Shown { len: p.len, window: (p.from, p.window), audio: false };
                let Some(at) = self.part_playhead(t, shown) else { continue };
                let page = v.page_of(at);
                if self.part_pages.get(&t).copied().unwrap_or(0) != page {
                    self.part_pages.insert(t, page);
                    moved = true;
                }
            }
        }
        if moved {
            self.apply_views();
        }
    }

    /// The roll's words for track `t`'s part ("part bars 3–4", "part bar 2, repeated"), and
    /// whether there are passes to step through.
    pub(super) fn part_label(&self, t: TrackId) -> Option<(String, bool)> {
        let v = self.part_view(t)?;
        let bar = self.studio.ticks_per_bar().max(1);
        let (a, b) = v.span();
        // A pass running on past the window's end goes on from its beginning: two stretches.
        let end = v.from + v.w;
        let parts = if b > end { vec![(a, end), (v.from, b - v.w)] } else { vec![(a, b)] };
        let whole = parts.iter().all(|(x, y)| x % bar == 0 && y % bar == 0);
        let q = soundcraft_time::TICKS_PER_QUARTER as f64;
        let said: Vec<String> = parts
            .iter()
            .map(|&(x, y)| {
                let (x, y) = if whole { (x / bar + 1, y / bar) } else { ((x as f64 / q + 1.0).floor() as i64, (y as f64 / q).ceil() as i64) };
                if x == y { format!("{x}") } else { format!("{x}–{y}") }
            })
            .collect();
        let unit = if !whole {
            "beats"
        } else if said.len() == 1 && !said[0].contains('–') {
            "bar"
        } else {
            "bars"
        };
        let words = format!("part {unit} {}", said.join(", "));
        let words = if v.tiled() && v.w < v.total {
            format!("{words}, repeated")
        } else if !v.tiled() {
            format!("{words} · pass {} of {}", v.page + 1, v.pages())
        } else {
            words
        };
        Some((words, !v.tiled()))
    }

    /// The label and pass steps (under the pointer, see `track_heads`) in track `t`'s roll header,
    /// if it shows a part.
    pub(super) fn part_badge(&self, t: TrackId) -> Option<Element<'_, Message>> {
        let (words, paged) = self.part_label(t)?;
        let id = t.0;
        let mut r =
            row![text(words).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None)].spacing(2).align_y(Alignment::Center);
        if paged {
            let v = self.part_view(t)?;
            let playing = self.player.is_playing();
            let step = |by: i64, ok: bool| (ok && !playing).then_some(Message::Part(PartMsg::Page(id, by)));
            r = r.push(crate::ui::veil::veil(self.head_strength(id), || {
                let back = crate::ui::audio_header::tip(
                    crate::ui::menu::icon_button(crate::ui::icons::Icon::ChevronLeft, 12.0, step(-1, v.page > 0), false),
                    "the loop's previous pass (while playing the roll follows the playhead)",
                );
                let on = crate::ui::audio_header::tip(
                    crate::ui::menu::icon_button(crate::ui::icons::Icon::ChevronRight, 12.0, step(1, v.page + 1 < v.pages()), false),
                    "the loop's next pass",
                );
                row![back, on].spacing(2).align_y(Alignment::Center).into()
            }));
        }
        Some(r.into())
    }

    /// Where track `t`'s part is heard now (ticks into it), while playing.
    fn part_playhead(&self, t: TrackId, shown: Shown) -> Option<i64> {
        let (heard, at) = self.heard_head()?;
        let (from, w) = shown.window;
        let total = self.studio.total_ticks();
        let pos = self.studio.ticks_at(at);
        let (clock, anchor) = if shown.audio {
            let a = self.audio_of(t)?;
            let first = self.studio.loop_parts(a).first().map_or(0, |p| p.0);
            if w > total {
                (
                    self.studio.ticks_at(heard),
                    self.studio.locked_loops().into_iter().find(|l| l.0 == t).map_or(first, |l| self.studio.ticks_at(l.1)),
                )
            } else {
                (pos, first)
            }
        } else {
            let anchor = self.studio.parts.get(&t).map_or(0, |p| p.anchor);
            (if w > total { self.studio.ticks_at(heard) } else { pos }, anchor)
        };
        Some(from + (clock - anchor).rem_euclid(w.max(1)))
    }

    /// The "start" stepper of track `t`'s part section: in bars and beats (by the part's snap),
    /// the same for a piano roll part and an audio loop.
    pub(super) fn start_stepper(&self, t: TrackId) -> Element<'_, Message> {
        let id = t.0;
        let (start, w) = self.start_of(t).unwrap_or((0, 1));
        let step = shortest(self.part_snap(t).ticks(self.studio.ticks_per_bar()));
        let by = |k: i64| (stepped(start, k, step, w) != start).then_some(Message::Part(PartMsg::Start(id, k)));
        let words = start_words(start, self.studio.ticks_per_bar(), self.studio.ticks_per_beat());
        crate::ui::audio_header::tip(
            controls::stepper(words, STEPPER_W, by(-1), by(1)),
            "where the loop begins when the arrangement plays from the top,\nin bars and beats (1.1: its beginning). steps by the snap;\nor drag the flag above, alt-drag ignores the snap",
        )
    }

    /// Track `t`'s part snap as a segmented control.
    pub(super) fn snap_choices(&self, t: TrackId) -> Element<'_, Message> {
        let (id, snap) = (t.0, self.part_snap(t));
        controls::group(PartSnap::ALL.into_iter().map(|s| (s.label().to_string(), s == snap, Some(Message::Part(PartMsg::Snap(id, s))))).collect())
    }

    /// The pieces of track `t`'s part section (if it has a part, or is an audio loop): the
    /// waveform or notes strip with its ends, what it plays ("plays bars 1–7 of 7"), "fit
    /// arrangement", and how the strip is handled (its description).
    pub(super) fn part_pieces(&self, t: TrackId) -> Option<PartPieces<'_>> {
        let shown = self.shown_part(t)?;
        let id = t.0;
        let bar = self.studio.ticks_per_bar();
        let (content, color) = if shown.audio {
            let a = self.audio_of(t)?;
            (Content::Audio(a.source.and_then(|s| self.studio.engine.session().pool.get(s)).cloned()), crate::ui::theme::track_ink(self.audio_color(t)))
        } else {
            let clip = self.studio.roll_tracks().into_iter().find(|i| i.track == t)?.clip;
            (Content::Notes(Arc::new(self.studio.part_notes(clip))), crate::ui::theme::track_ink(self.roll_color(t)))
        };
        let editor = PartEditor {
            content,
            len: shown.len,
            bar,
            window: shown.window,
            start: self.start_of(t).map(|s| s.0),
            playhead: self.part_playhead(t, shown),
            color,
            on: Box::new(move |i| Message::Part(PartMsg::Input(id, i))),
        };
        let strip: Element<'_, Message> = canvas(editor).width(Length::Fill).height(40).into();
        let (from, w) = shown.window;
        let fit = bars_for(w, bar);
        let fit_button = crate::ui::audio_header::tip(
            controls::action("fit arrangement", (fit != self.studio.bars()).then_some(Message::Part(PartMsg::Fit(id)))),
            "make the arrangement the loop's length, rounded up to whole bars. growing, the other tracks repeat their bars into the new ones; shrinking cuts as −1 does",
        );
        let note = if shown.audio {
            "drag an end to set the loop, its middle to move it. alt-drag ignores the snap."
        } else if w > self.studio.total_ticks() {
            "longer than the arrangement: it plays through the loop at its own length. the roll shows the pass playing (stopped, step through the passes in its header). drag an end to set the loop, its middle to move it; alt ignores the snap."
        } else {
            "drag an end to set the loop, its middle to move it; alt ignores the snap. the roll shows the loop as heard, repeated: an edit on any repeat edits the one note."
        };
        Some(PartPieces { strip, words: window_words(from, w, shown.len, bar), fit: fit_button, note })
    }

    /// The inspector's "part" section for a piano roll part: its strip, snap, start, what it
    /// plays and "fit arrangement" (its description behind an info icon).
    pub(super) fn part_section(&self, t: TrackId) -> Option<Element<'_, Message>> {
        let p = self.part_pieces(t)?;
        let (info, unfolded) = self.info_pair("part.strip", p.note);
        Some(
            column![
                row![caption("part"), space().width(Length::Fill), info].align_y(Alignment::Center),
                unfolded,
                p.strip,
                row![label("snap"), self.snap_choices(t)].spacing(8).align_y(Alignment::Center),
                row![label("start"), self.start_stepper(t)].spacing(8).align_y(Alignment::Center),
                row![text(p.words).type_size(theme::CAPTION).color(theme::text_dim()).width(Length::Fill), p.fit].spacing(8).align_y(Alignment::Center),
            ]
            .spacing(theme::ITEM_GAP)
            .width(Length::Fill)
            .into(),
        )
    }
}

/// A part section's pieces (see `Tangents::part_pieces`).
pub(super) struct PartPieces<'a> {
    pub strip: Element<'a, Message>,
    pub words: String,
    pub fit: Element<'a, Message>,
    pub note: &'static str,
}

/// Every stepper's value width in the inspector's rows (their arrows line up).
pub(super) const STEPPER_W: f32 = 56.0;

impl Tangents {
    /// The look-only instance's part steps (see `look`): `part` (a piano roll part four bars
    /// long over a two-bar arrangement, the inspector on it), `part-audio` (a four-bar audio loop
    /// over two bars, the inspector on it), `part-window` (the inspected part's window dragged to
    /// bars 2 and 3), `part-short` (the edited part's window on bar 3 alone), `part-next` (the
    /// roll on the edited part's next pass), `part-start` (the inspected part's or loop's start
    /// on bar 2, beat 3: its flags in the part editor, the roll or the audio lane).
    pub(super) fn look_part(&mut self, name: &str) -> bool {
        let r = match name {
            "part" => self.look_roll_part(),
            "part-audio" => self.look_audio_part(),
            "part-window" => {
                let bar = self.studio.ticks_per_bar();
                let t = match self.tab() {
                    crate::model::mix::Channel::Audio(t) => TrackId(t),
                    _ => self.studio.synth,
                };
                let key = self.studio.gesture("part-window");
                let mark = self.new_mark();
                let r = self.set_window(&key, mark, t, (bar, 2 * bar));
                self.studio.end_gesture();
                r
            }
            "part-start" => {
                let t = match self.tab() {
                    crate::model::mix::Channel::Audio(t) => TrackId(t),
                    _ => self.studio.synth,
                };
                let at = self.studio.ticks_per_bar() + 2 * self.studio.ticks_per_beat();
                let key = self.studio.gesture("part-start");
                let mark = self.new_mark();
                let r = self.set_start(&key, mark, t, at);
                self.studio.end_gesture();
                r
            }
            "part-next" => {
                self.part(PartMsg::Page(self.studio.synth.0, 1));
                Ok(())
            }
            "part-short" => {
                let bar = self.studio.ticks_per_bar();
                let t = self.studio.synth;
                let key = self.studio.gesture("part-window");
                let mark = self.new_mark();
                let r = self.set_window(&key, mark, t, (2 * bar, bar));
                self.studio.end_gesture();
                r
            }
            _ => return false,
        };
        self.report(r);
        self.sync();
        true
    }

    fn look_roll_part(&mut self) -> Result<(), String> {
        self.studio.action("bars", |s, k| s.set_bars(k, 2))?;
        self.sync();
        let _ = self.dispatch(Message::AddRollTrack);
        let inst = *self.studio.roll_tracks().first().ok_or("no piano roll track")?;
        let (t, bar) = (inst.track, self.studio.ticks_per_bar());
        let part = settings::Part::whole(4 * bar);
        let key = self.studio.gesture("part");
        self.studio.hold_part(&key, t, Some(part))?;
        // A made-up take: an arpeggio climbing through four chords, one per bar.
        let roots = [48u8, 53, 55, 51];
        let notes: Vec<(crate::model::notes::NoteKey, u8)> = (0..32)
            .map(|k: i64| {
                let root = roots[usize::try_from(k / 8).unwrap_or(0) % 4];
                let step = [0u8, 7, 12, 15, 19, 15, 12, 7][usize::try_from(k % 8).unwrap_or(0)];
                (crate::model::notes::NoteKey { pitch: root + step, start: k * bar / 8, length: bar / 10 }, 100)
            })
            .collect();
        self.studio.add_hand_notes(&key, inst.clip, &notes)?;
        let mut all = self.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        s.part = Some(part);
        settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        let mark = self.new_mark();
        let r = self.mark_settings(&key, mark);
        self.studio.end_gesture();
        self.sync();
        self.set_tab(crate::model::mix::Channel::Roll(t.0));
        r
    }

    fn look_audio_part(&mut self) -> Result<(), String> {
        use crate::audio_tracks::fixtures;
        self.studio.action("bars", |s, k| s.set_bars(k, 2))?;
        let dir = crate::tempdir::TempDir::new("tangents-look-part");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let rate = self.studio.engine.session().sample_rate.hz();
        let wav = dir.join("long loop.wav");
        let r = fixtures::write_wav(&wav, &fixtures::field(4.0 * self.studio.bar_seconds(), rate), rate).and_then(|()| {
            let t = self.studio.action("drop", |s, k| s.import_audio(k, &wav.to_string_lossy()))?;
            self.studio.action("loop", |s, k| {
                s.change_audio(k, t, |l| {
                    l.mode = Mode::Loop;
                    l.bars = 4.0;
                })
            })?;
            Ok(t)
        });
        let _ = std::fs::remove_dir_all(&dir);
        let t = r?;
        self.sync();
        self.set_tab(crate::model::mix::Channel::Audio(t.0));
        Ok(())
    }
}

#[cfg(test)]
mod start_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::roll::tests_support::app;
    use crate::model::notes::NoteKey;
    use crate::model::settings::Part;
    use soundcraft_mix::PartWindow;

    const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

    /// A new piano roll instrument holding a part `bars` long (one undo step), a note at the
    /// start of each of its bars (pitch 60 + bar).
    pub(crate) fn give_part(a: &mut Tangents, bars: i64) -> TrackId {
        let before: Vec<TrackId> = a.studio.roll_tracks().into_iter().map(|i| i.track).collect();
        let _ = a.update(Message::AddRollTrack);
        let inst = a.studio.roll_tracks().into_iter().find(|i| !before.contains(&i.track)).unwrap();
        let (t, bar) = (inst.track, a.studio.ticks_per_bar());
        let part = Part::whole(bars * bar);
        let key = a.studio.gesture("part");
        a.studio.hold_part(&key, t, Some(part)).unwrap();
        let notes: Vec<(NoteKey, u8)> = (0..bars).map(|b| (NoteKey { pitch: 60 + b as u8, start: b * bar, length: Q }, 100)).collect();
        a.studio.add_hand_notes(&key, inst.clip, &notes).unwrap();
        let mut all = a.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        s.part = Some(part);
        settings::put(&mut all, t.0, s);
        a.projects.set_tracks(all);
        let mark = a.new_mark();
        a.mark_settings(&key, mark).unwrap();
        a.studio.end_gesture();
        a.sync();
        t
    }

    fn drag(a: &mut Tangents, t: TrackId, grip: Grip, from: f32, to: f32, free: bool) {
        for i in [
            PartInput::Press { grip, at: from },
            PartInput::Drag { at: (from + to) / 2.0, free },
            PartInput::Drag { at: to, free },
            PartInput::Release,
        ] {
            let _ = a.update(Message::Part(PartMsg::Input(t.0, i)));
        }
        assert!(a.status.is_none(), "{:?}", a.status);
    }

    fn window(a: &Tangents, t: TrackId) -> (i64, i64) {
        let p = a.settings_of(t).part.unwrap();
        (p.from, p.window)
    }

    #[test]
    fn the_handles_and_the_window_move_what_plays_each_drag_one_undo_step() {
        let mut a = app();
        let t = give_part(&mut a, 4);
        let bar = a.studio.ticks_per_bar();
        assert_eq!(a.studio.bars(), 1);
        assert_eq!(a.free_run.part(t), Some(PartWindow { from: 0, len: 4 * bar, anchor: 0, free: true }), "plays through");
        // The end to just past halfway: snapped to the quarter, two bars.
        drag(&mut a, t, Grip::End, 1.0, 0.51, false);
        assert_eq!(window(&a, t), (0, 2 * bar));
        assert_eq!(a.free_run.part(t), Some(PartWindow { from: 0, len: 2 * bar, anchor: 0, free: true }), "heard at once");
        // Slid on by 0.3 of the part (4.8 quarters): five quarters on, as long.
        drag(&mut a, t, Grip::Body, 0.25, 0.55, false);
        assert_eq!(window(&a, t), (5 * Q, 2 * bar));
        // Alt: not snapped.
        drag(&mut a, t, Grip::Body, 0.25, 0.30, true);
        assert_eq!(window(&a, t), (5 * Q + (0.05 * 16.0 * Q as f64).round() as i64, 2 * bar));
        // The start, as far as it goes: a quarter before the end, which stays.
        let end = window(&a, t).0 + 2 * bar;
        drag(&mut a, t, Grip::Start, 0.3, 1.0, false);
        let (from, w) = window(&a, t);
        assert_eq!((from + w, w), (end, Q));
        // Shorter than the arrangement: on the timeline's clock.
        assert!(!a.free_run.part(t).unwrap().free);
        for _ in 0..3 {
            let _ = a.update(Message::Undo);
        }
        assert_eq!(window(&a, t), (0, 2 * bar), "a drag an undo step");
        let _ = a.update(Message::Undo);
        assert_eq!(window(&a, t), (0, 4 * bar));
    }

    #[test]
    fn the_snap_is_a_quarter_until_set_and_fit_takes_the_loops_bars() {
        let mut a = app();
        let t = give_part(&mut a, 4);
        let bar = a.studio.ticks_per_bar();
        assert_eq!(a.part_snap(t), PartSnap::Quarter);
        let _ = a.update(Message::Part(PartMsg::Snap(t.0, PartSnap::Bar)));
        drag(&mut a, t, Grip::End, 1.0, 0.45, false);
        assert_eq!(window(&a, t), (0, 2 * bar), "to the bar");
        drag(&mut a, t, Grip::End, 0.5, 0.5 + 1.0 / 32.0, false);
        assert_eq!(window(&a, t), (0, 2 * bar));
        let _ = a.update(Message::Part(PartMsg::Snap(t.0, PartSnap::Off)));
        drag(&mut a, t, Grip::End, 0.5, 0.0, false);
        assert_eq!(window(&a, t), (0, Q / 4), "a sixteenth at least");
        let _ = a.update(Message::Undo);
        // Two bars: the arrangement grows to two; the part's own notes are not copied.
        let clip = a.studio.roll_tracks().into_iter().find(|i| i.track == t).unwrap().clip;
        let notes = a.studio.hand_notes_of(clip);
        let _ = a.update(Message::Part(PartMsg::Fit(t.0)));
        assert_eq!(a.studio.bars(), 2);
        assert_eq!(a.studio.hand_notes_of(clip), notes);
        assert!(!a.free_run.part(t).unwrap().free, "as long as the arrangement now");
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.bars(), 1, "one undo step");
        assert_eq!(a.studio.hand_notes_of(clip), notes, "the part whole still");
    }

    /// A part longer than the arrangement bounced over passes: its later bars are heard in later
    /// passes; a window of one bar is heard every bar.
    #[test]
    fn a_long_part_bounces_as_it_plays_through_and_its_window_as_it_loops() {
        let dir = crate::tempdir::TempDir::new("tangents-part-bounce");
        std::fs::create_dir_all(&dir).unwrap();
        let mut a = app();
        a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
        let t = give_part(&mut a, 4);
        let bar = a.studio.ticks_per_bar();
        let clip = a.studio.roll_tracks().into_iter().find(|i| i.track == t).unwrap().clip;
        let wav = |a: &mut Tangents, name: &str| {
            let p = dir.join(name);
            let mut job = a.studio.export_job(&p, 2, 0.0, &[]).unwrap();
            while job.step(|| true).unwrap().is_none() {}
            crate::probe::read_wav_left(&p).unwrap()
        };
        // Only bar 3's note: what the part adds is what differs from the part silent.
        let gone: Vec<NoteKey> = a.studio.hand_notes_of(clip).into_iter().map(|n| n.0).filter(|n| n.start != 2 * bar).collect();
        a.studio.action("notes", |s, k| s.delete_hand_notes(k, clip, &gone)).unwrap();
        let with = wav(&mut a, "with.wav");
        let only: Vec<NoteKey> = a.studio.hand_notes_of(clip).into_iter().map(|n| n.0).collect();
        a.studio.action("notes", |s, k| s.delete_hand_notes(k, clip, &only)).unwrap();
        let without = wav(&mut a, "without.wav");
        let n = usize::try_from(a.studio.samples_at(bar)).unwrap();
        assert!(with.len() >= 4 * n && without.len() >= 4 * n);
        let level = |k: usize, x: &[f32], y: &[f32]| -> f32 {
            x[k * n..(k + 1) * n].iter().zip(&y[k * n..(k + 1) * n]).map(|(p, q)| (p - q).abs()).fold(0.0, f32::max)
        };
        let heard: Vec<bool> = (0..4).map(|k| level(k, &with, &without) > 1e-3).collect();
        assert_eq!(heard, [false, false, true, false], "bar 3 of the part, in the second pass");
        // A window of bar 3 alone, shorter than the arrangement: every bar.
        let _ = a.update(Message::Undo);
        let key = a.studio.gesture("w");
        let mark = a.new_mark();
        a.set_window(&key, mark, t, (2 * bar, bar)).unwrap();
        a.studio.end_gesture();
        let looped = wav(&mut a, "looped.wav");
        let heard: Vec<bool> = (0..4).map(|k| level(k, &looped, &without) > 1e-3).collect();
        assert_eq!(heard, [true, true, true, true], "its window, round and round");
    }

    #[test]
    fn ends_move_alone_the_window_slides_whole_and_the_snap_is_a_quarter_by_default() {
        let step = PartSnap::default().ticks(4 * Q);
        assert_eq!(step, Some(Q));
        let len = 16 * Q;
        // The end, a little over a beat later: snapped to the beat.
        assert_eq!(dragged(Grip::End, (0, 4 * Q), len, Q + Q / 3, step, false), (0, 5 * Q));
        // Alt: where the pointer is.
        assert_eq!(dragged(Grip::End, (0, 4 * Q), len, Q + Q / 3, step, true), (0, 5 * Q + Q / 3));
        // The start: the end stays.
        assert_eq!(dragged(Grip::Start, (4 * Q, 4 * Q), len, 2 * Q, step, false), (6 * Q, 2 * Q));
        // Sliding keeps the length, inside the part.
        assert_eq!(dragged(Grip::Body, (4 * Q, 4 * Q), len, 3 * Q, step, false), (7 * Q, 4 * Q));
        assert_eq!(dragged(Grip::Body, (4 * Q, 4 * Q), len, 100 * Q, step, false), (12 * Q, 4 * Q));
        assert_eq!(dragged(Grip::Body, (4 * Q, 4 * Q), len, -100 * Q, step, false), (0, 4 * Q));
    }

    #[test]
    fn a_loop_is_at_least_one_snap_step_long() {
        let len = 16 * Q;
        assert_eq!(dragged(Grip::End, (4 * Q, 4 * Q), len, -10 * Q, Some(Q), false), (4 * Q, Q));
        assert_eq!(dragged(Grip::Start, (4 * Q, 4 * Q), len, 10 * Q, Some(2 * Q), false), (6 * Q, 2 * Q));
        // Snap off: a sixteenth.
        assert_eq!(dragged(Grip::End, (4 * Q, 4 * Q), len, -10 * Q, None, false), (4 * Q, Q / 4));
        assert_eq!(bars_for(9 * Q, 4 * Q), 3);
        assert_eq!(bars_for(8 * Q, 4 * Q), 2);
        assert_eq!(window_words(4 * Q, 8 * Q, 16 * Q, 4 * Q), "plays bars 2–3 of 4");
        assert_eq!(window_words(4 * Q, 4 * Q, 16 * Q, 4 * Q), "plays bar 2 of 4");
        assert_eq!(window_words(4 * Q, 13 * Q / 2, 16 * Q, 4 * Q), "plays 6.50 beats from beat 5 of 16");
    }

    /// The part's notes as kept (not as the roll shows them).
    fn kept(a: &Tangents, t: TrackId) -> Vec<(NoteKey, u8)> {
        let clip = a.studio.roll_tracks().into_iter().find(|i| i.track == t).unwrap().clip;
        let mut n = a.studio.hand_notes_of(clip);
        n.sort_by_key(|x| (x.0.start, x.0.pitch));
        n
    }

    #[test]
    fn the_roll_steps_through_a_long_loop_and_edits_land_in_the_pass_shown() {
        let mut a = app();
        let t = give_part(&mut a, 4);
        let bar = a.studio.ticks_per_bar();
        a.edit_roll(t);
        // Four bars over one: the first pass shows bar 1 of the part.
        assert_eq!(a.notes, vec![NoteKey { pitch: 60, start: 0, length: Q }]);
        assert_eq!(a.part_label(t), Some(("part bar 1 · pass 1 of 4".into(), true)));
        for _ in 0..2 {
            let _ = a.update(Message::Part(PartMsg::Page(t.0, 1)));
        }
        assert_eq!(a.notes, vec![NoteKey { pitch: 62, start: 0, length: Q }], "the third pass: bar 3");
        let before = kept(&a, t);
        // Drawn in the roll at its second beat: in bar 3 of the part.
        let v = a.view.roll();
        let at = iced::Point::new(v.vp.x_of(Q) + 2.0, v.y_of(70) + v.row_h / 2.0);
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Press { at, shift: false }));
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Release { at }));
        let after = kept(&a, t);
        let new: Vec<_> = after.iter().filter(|n| !before.contains(n)).collect();
        assert_eq!(new.len(), 1);
        assert_eq!((new[0].0.pitch, new[0].0.start), (70, 2 * bar + Q));
        assert!(before.iter().all(|n| after.contains(n)), "nothing else changed");
        // Moved on the roll: the part's note moves.
        let shown = NoteKey { pitch: 62, start: 0, length: Q };
        a.studio.action("move", |s, k| s.change_notes(k, &[shown], &[NoteKey { pitch: 64, ..shown }])).unwrap();
        a.sync();
        assert!(kept(&a, t).iter().any(|n| n.0 == NoteKey { pitch: 64, start: 2 * bar, length: Q }));
        assert!(kept(&a, t).iter().any(|n| n.0.pitch == 60 && n.0.start == 0), "bar 1 untouched");
        let _ = a.update(Message::Part(PartMsg::Page(t.0, -2)));
        assert_eq!(a.notes, vec![NoteKey { pitch: 60, start: 0, length: Q }]);
    }

    #[test]
    fn a_short_loop_shows_tiled_and_each_repeat_is_the_one_note() {
        let mut a = app();
        let t = give_part(&mut a, 4);
        let bar = a.studio.ticks_per_bar();
        a.studio.action("bars", |s, k| s.set_bars(k, 4)).unwrap();
        a.sync();
        a.edit_roll(t);
        // The window on bar 3 alone: repeated over the four bars.
        let key = a.studio.gesture("part-window");
        let mark = a.new_mark();
        a.set_window(&key, mark, t, (2 * bar, bar)).unwrap();
        a.studio.end_gesture();
        a.sync();
        let n62 = |start| NoteKey { pitch: 62, start, length: Q };
        assert_eq!(a.notes, vec![n62(0), n62(bar), n62(2 * bar), n62(3 * bar)]);
        assert_eq!(a.part_label(t), Some(("part bar 3, repeated".into(), false)));
        let before = kept(&a, t);
        // The last repeat moved a quarter on and up: the one note moves, every repeat with it.
        a.studio.action("move", |s, k| s.change_notes(k, &[n62(3 * bar)], &[NoteKey { pitch: 63, start: 3 * bar + Q, length: Q }])).unwrap();
        a.sync();
        let after = kept(&a, t);
        assert!(after.iter().any(|n| n.0 == NoteKey { pitch: 63, start: 2 * bar + Q, length: Q }));
        assert_eq!(after.len(), before.len());
        let outside: Vec<_> = before.iter().filter(|n| n.0.start < 2 * bar || n.0.start >= 3 * bar).collect();
        assert!(outside.iter().all(|n| after.contains(n)), "nothing outside the window changes");
        assert_eq!(a.notes.len(), 4);
        // A repeat's velocity: the one note's.
        let shown = a.notes[1];
        a.studio.action("vel", |s, k| s.set_velocities(k, s.synth_clip, &[(shown, 40)])).unwrap();
        assert!(kept(&a, t).iter().any(|n| n.0.pitch == 63 && n.1 == 40));
        assert_eq!(a.studio.shown_hand_notes_of(a.studio.synth_clip).iter().filter(|n| n.1 == 40).count(), 4);
        // Moving the window: the roll shows bar 2 at once.
        let key = a.studio.gesture("part-window");
        let mark = a.new_mark();
        a.set_window(&key, mark, t, (bar, bar)).unwrap();
        a.studio.end_gesture();
        assert_eq!(a.notes.iter().map(|n| n.pitch).collect::<Vec<_>>(), vec![61; 4]);
        assert_eq!(kept(&a, t), after.iter().map(|n| if n.0.start == 2 * bar + Q { (n.0, 40) } else { *n }).collect::<Vec<_>>());
    }
}
