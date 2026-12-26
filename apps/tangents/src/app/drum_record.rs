//! Playing a drum track live and recording it, as a piano roll instrument records (see
//! `app::roll_record`, whose record pass, take and lane it shares; the arithmetic is
//! `model::drum_take`).
//!
//! **Armed.** The rec button in a drum track's header records at once (playback starting if it
//! was stopped) and opens the helper under the header: the input, add | replace (add, an
//! overdub, by default), timing played | grid, then the take's lane (the rows squeezed, the hits
//! as marks against the beat). While the helper is open the track is armed:
//! - its MIDI input (the chooser; all inputs by default) plays its pads, General MIDI drum notes
//!   finding their rows (`model::drum_take::row_for_note`), through the engine's live path
//!   (`LiveTargets::set_pads`: each key strikes its row's note with the row's variation; a muted
//!   pad or a key with no row strikes nothing);
//! - the home row of the computer keyboard (a s d f g h j k l ; ', by place) plays the pads on
//!   the app's own port, shift accenting; the normal shortcuts of those keys wait until the
//!   helper closes (with cmd, ctrl or alt they are shortcuts as ever; a focused text field keeps
//!   its typing). The key letters show faintly by the rows' names.
//!
//! **Hearing the earlier passes.** While the take records over the looping arrangement, the hits
//! played so far are heard on the next passes: the track as ✓ would keep it so far (adding: the
//! track's hits with the take's; replacing: the take's alone, so the track's own are silent from
//! the start) is made in a dry run (the document and its history untouched) and handed to the
//! player alone, again whenever another hit is in. A hit joins once the playhead has passed where
//! it will sound, so it never sounds twice in the pass it was played in.
//!
//! **Kept.** Stopped, the whole bars played are picked and placed as ✓ would keep them (one undo
//! step, taken back on ✕): see `model::drum_take::kept` (quantise, offsets, folding several
//! passes, same-step rules). There is no input-latency compensation: the hits are where the
//! audio thread stamped their MIDI, as a piano roll take's notes are.

use crate::ui::theme::Typeset as _;
use super::roll_record::{RollRecMsg, RollTake};
use super::{Message, Tangents};
use crate::model::drum_take::{self as dt, Hit, Struck};
use crate::model::notes::NoteKey;
use crate::model::rec_take;
use crate::ui::controls;
use crate::ui::theme;
use iced::keyboard::{self, key::Code, key::Physical};
use iced::widget::{column, container, row, text};
use iced::{Alignment, Element, Length};
use soundcraft_engine::model::TrackId;
use soundcraft_playback::midi::RecordedMidi;
use std::path::PathBuf;
use std::sync::Arc;

/// How long a hit's mark is in the take's lane (beats).
const MARK: f64 = 1.0 / 16.0;

/// A drum track's recording side (in `RollRec`).
#[derive(Default)]
pub struct DrumRec {
    /// Home row keys down: (key, note, channel 1-based).
    held: Vec<(Code, u8, u8)>,
    /// The session the player hears while a take records (the take's earlier passes in it).
    pub preview: Option<Arc<soundcraft_engine::model::Session>>,
    /// How many hits the preview holds (none: it is due).
    heard: Option<usize>,
    /// The pads the devices strike, as last handed to the engine.
    pads: Option<Vec<Option<(u8, u8)>>>,
    /// The stopped take's hits as played.
    pub struck: Vec<Struck>,
}

/// The rec button's message.
pub fn toggle(t: u64) -> Message {
    Message::RollRec(RollRecMsg::Toggle(t))
}

impl Tangents {
    pub(super) fn is_drum_track(&self, t: TrackId) -> bool {
        self.studio.drum_tracks().iter().any(|d| d.track == t)
    }

    /// The drum track whose recording helper is open (armed).
    pub(super) fn drum_armed(&self) -> Option<TrackId> {
        self.roll_rec.open.filter(|t| self.is_drum_track(*t))
    }

    /// The take's grid on drum track `t`: its steps, its shuffle, a tick in ms, the timing.
    fn drum_take_grid(&self, t: TrackId) -> dt::Grid<'_> {
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        dt::Grid {
            steps: self.grid_of(t).steps_in(self.studio.ticks_per_bar()),
            groove: self.studio.groove(t),
            map: self.studio.drum_map_of(t),
            lap: if self.studio.looped_region().is_some() { self.studio.lap_ticks() } else { (0, self.studio.total_ticks()) },
            ms_per_tick: 60_000.0 / (self.studio.bpm().max(1.0) * tpq),
            hard: self.midi_rec_of(t).drum_grid,
        }
    }

    // ---- live -------------------------------------------------------------------------------

    /// After every update: the devices strike the armed drum track's pads (or play as they are).
    pub(super) fn route_drum_pads(&mut self) {
        let want = self.drum_armed().map(|t| {
            let map = self.studio.drum_map_of(t);
            let mutes = self.row_mutes_heard(t);
            let vars: Vec<u8> = (0..crate::model::drums::ROWS.len()).map(|r| self.active_variation(t, r)).collect();
            (0..128u8)
                .map(|n| dt::row_for_note(map, n).filter(|r| !mutes[*r]).map(|r| (map.note(r), vars.get(r).copied().unwrap_or(0))))
                .collect::<Vec<_>>()
        });
        if want == self.roll_rec.drum.pads {
            return;
        }
        let arr = want.as_ref().and_then(|v| <&[Option<(u8, u8)>; 128]>::try_from(v.as_slice()).ok());
        self.studio.live_targets().set_pads(arr);
        self.roll_rec.drum.pads = want;
    }

    /// A key event for the armed drum track's pads; Some when it took it (no shortcut acts).
    pub(super) fn drum_key(&mut self, event: &keyboard::Event) -> Option<()> {
        match event {
            keyboard::Event::KeyReleased { physical_key: Physical::Code(code), .. } => {
                let i = self.roll_rec.drum.held.iter().position(|h| h.0 == *code)?;
                let (_, note, channel) = self.roll_rec.drum.held.swap_remove(i);
                self.audition.key_up(channel, note);
                Some(())
            }
            keyboard::Event::KeyPressed { physical_key: Physical::Code(code), modifiers, repeat, .. } => {
                let t = self.drum_armed()?;
                if modifiers.command() || modifiers.control() || modifiers.alt() {
                    return None;
                }
                let row = dt::key_row(*code)?;
                if *repeat || self.row_mutes_heard(t)[row] {
                    return Some(());
                }
                self.drum_strike(t, *code, row, if modifiers.shift() { dt::ACCENT } else { dt::KEY_VELOCITY });
                Some(())
            }
            _ => None,
        }
    }

    /// Whether key `code` is a pad of an armed drum track.
    pub(super) fn drum_takes(&self, code: Code) -> bool {
        self.drum_armed().is_some() && dt::key_row(code).is_some()
    }

    /// Row `row` of drum track `t` struck from key `code`: its variation named, its note on the
    /// app's port (the realtime path, as the piano roll's computer keyboard).
    fn drum_strike(&mut self, t: TrackId, code: Code, row: usize, velocity: u8) {
        let channel = self.studio.audition_channel(t);
        let note = self.studio.drum_map_of(t).note(row);
        let var = self.active_variation(t, row);
        if var > 0 {
            self.audition.control(channel, soundcraft_dsp::plugins::drum_sampler::VARIATION_CC, var);
        }
        // The same key again (its release lost): the first ends.
        if let Some(i) = self.roll_rec.drum.held.iter().position(|h| h.0 == code) {
            let (_, n, ch) = self.roll_rec.drum.held.swap_remove(i);
            self.audition.key_up(ch, n);
        }
        self.audition.key_down(channel, note, velocity);
        self.roll_rec.drum.held.push((code, note, channel));
    }

    /// After every update: the keys held end once nothing is armed; the preview goes once no
    /// drum take records.
    pub(super) fn drum_rec_follow(&mut self) {
        if self.drum_armed().is_none() {
            self.release_drum_keys();
        }
        let recording = self.rec.lane.as_ref().is_some_and(|l| l.drums && l.stage != super::rec_lane::Stage::Picking);
        if !recording {
            self.drum_preview_clear();
        }
    }

    /// Every pad the home row holds ends (the window lost focus, nothing armed).
    pub(super) fn release_drum_keys(&mut self) {
        for (_, note, channel) in std::mem::take(&mut self.roll_rec.drum.held) {
            self.audition.key_up(channel, note);
        }
    }

    #[cfg(test)]
    pub(super) fn drum_keys_held(&self) -> usize {
        self.roll_rec.drum.held.len()
    }

    // ---- the take ---------------------------------------------------------------------------

    /// The hits of a take's events (a key still down until timeline sample `now`), on drum track
    /// `t`'s rows; and how many gaps the input had.
    fn drum_struck(&self, take: &RollTake, events: &[RecordedMidi], now: i64) -> (Vec<Struck>, usize) {
        let t = take.track;
        let (played, gaps) = self.take_played(take, events, now);
        let map = self.studio.drum_map_of(t);
        // (A row whose mute is automated: what was struck, as the automation plays it.)
        let mutes = self.row_mutes_fixed(t);
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let spb = self.samples_per_beat().max(1.0);
        let t0 = self.studio.ticks_at(take.start) as f64;
        let struck = played
            .iter()
            .filter_map(|p| {
                let row = dt::row_for_note(map, p.pitch).filter(|r| !mutes[*r])?;
                Some(Struck { row, at: t0 + (p.start - take.start) as f64 / spb * tpq, velocity: p.velocity })
            })
            .collect();
        (struck, gaps)
    }

    /// A drum take began: the preview is due (replacing, the track's hits go silent at once).
    pub(super) fn drum_take_began(&mut self) {
        self.roll_rec.drum.struck.clear();
        self.roll_rec.drum.heard = None;
        self.drum_capture_tick(0.0);
    }

    /// Add or replace, or the timing, changed while a take records: the preview again.
    pub(super) fn drum_preview_due(&mut self) {
        self.roll_rec.drum.heard = None;
    }

    /// The timing changed on `t`: a take recording hears it next; a picked one is placed again.
    pub(super) fn drum_timing_changed(&mut self, t: TrackId) {
        let Some(l) = self.rec.lane.as_mut().filter(|l| l.track == t && l.drums) else { return };
        match l.stage {
            super::rec_lane::Stage::Picking => {
                l.dirty = true;
                self.rec_lane_apply();
            }
            _ => self.drum_preview_due(),
        }
    }

    /// Each tick while a drum take records (at capture beat `beat`): its hits to the lane, and
    /// those whose place the playhead has passed into the preview.
    pub(super) fn drum_capture_tick(&mut self, beat: f64) {
        let Some(take) = &self.roll_rec.take else { return };
        let t = take.track;
        let spb = self.samples_per_beat().max(1.0);
        let now = take.start + (beat * spb).round() as i64;
        let events: &[RecordedMidi] = match &self.roll_rec.test_events {
            Some(e) => e,
            None => &take.events,
        };
        let (struck, _) = self.drum_struck(take, events, now);
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let origin = self.rec.lane.as_ref().map_or(0.0, |l| l.cap.origin);
        let notes = struck.iter().map(|s| (s.at / tpq - origin, s.at / tpq - origin + MARK, s.row as u8)).collect();
        self.rec_lane_capture(beat, Some(notes));
        let g = self.drum_take_grid(t);
        let now_tick = (origin + beat) * tpq;
        let heard: Vec<(Hit, f64)> = struck
            .iter()
            .map(|s| (dt::quantise(s, &g), s.at))
            .filter(|(h, _)| g.heard(h) <= now_tick)
            .collect();
        if self.roll_rec.drum.heard != Some(heard.len()) {
            self.drum_preview(&heard);
        }
    }

    /// The take's hits `heard` so far placed on its track in a dry run, handed to the player.
    fn drum_preview(&mut self, heard: &[(Hit, f64)]) {
        self.roll_rec.drum.heard = Some(heard.len());
        let Some(l) = self.rec.lane.as_ref().filter(|l| l.drums) else { return };
        let (t, add) = (l.track, l.add);
        if add && heard.is_empty() {
            self.drum_preview_clear();
            return;
        }
        let total = self.studio.total_ticks();
        let heard: Vec<(Hit, f64)> = heard.iter().map(|(h, at)| (Hit { start: h.start + l.folded_by(h.start), ..*h }, *at)).collect();
        let new = dt::kept(&heard, (0, i64::MAX / 4), total, 0.0, false);
        let res = self.drum_placed(t, add, &new, true);
        self.report(res.map(drop));
    }

    /// `new` placed on drum track `t` (adding: over its hits; else in their place): one undo
    /// step, or (`dry`) the preview's session, the document untouched.
    fn drum_placed(&mut self, t: TrackId, add: bool, new: &[Hit], dry: bool) -> Result<(), String> {
        let old: Vec<(usize, i64)> = self.studio.drum_hits_full(t).iter().map(|h| (h.0, h.1)).collect();
        let gone = if add { dt::displaced(&old, new) } else { old };
        let hits: Vec<crate::studio::FullHit> = new.iter().map(|h| (h.row, h.start, h.len, h.velocity, self.active_variation(t, h.row))).collect();
        let nudges: Vec<((usize, i64), f64)> = new.iter().filter_map(|h| h.ms.map(|ms| ((h.row, h.start), ms))).collect();
        let edit = |s: &mut crate::studio::Studio, k: &str| -> Result<(), String> {
            s.delete_drum_hits(k, t, &gone)?;
            s.add_drum_hits(k, t, &hits)?;
            nudges.iter().try_for_each(|(h, ms)| s.set_hit_nudges(k, t, &[*h], Some(*ms)))
        };
        if !dry {
            self.studio.action("record", edit)?;
            self.sync();
            return Ok(());
        }
        let run = self.studio.engine.dry_begin();
        let key = self.studio.gesture("drum-take");
        let r = edit(&mut self.studio, &key);
        self.studio.end_gesture();
        let session = self.studio.engine.dry_end(run);
        r?;
        self.roll_rec.drum.preview = Some(session);
        self.hand_shown_session();
        Ok(())
    }

    /// The preview gone: the document's session to the player again.
    fn drum_preview_clear(&mut self) {
        self.roll_rec.drum.heard = None;
        if self.roll_rec.drum.preview.take().is_some() {
            self.hand_shown_session();
        }
    }

    /// The stopped drum take to the lane: its hits as played.
    pub(super) fn finish_drum_capture(&mut self, take: &RollTake, confirmed: bool) {
        let spb = self.samples_per_beat().max(1.0);
        let end = self.rec.lane.as_ref().map_or(0.0, |l| l.cap.end());
        let (struck, gaps) = self.drum_struck(take, &take.events, take.start + (end * spb).round() as i64);
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let origin = self.rec.lane.as_ref().map_or(0.0, |l| l.cap.origin);
        let played = struck.iter().map(|s| (NoteKey { pitch: s.row as u8, start: s.at.round() as i64, length: 1 }, s.velocity)).collect();
        let shown = struck.iter().map(|s| (s.at / tpq - origin, s.at / tpq - origin + MARK, s.row as u8)).collect();
        self.roll_rec.drum.struck = struck;
        let incomplete = gaps > 0 || take.uncollected > 0 || !confirmed;
        self.drum_preview_clear();
        self.rec_lane_roll(played, shown, incomplete);
    }

    /// The piece `r` (capture beats) of the lane's drum take kept on its track: one undo step.
    pub(super) fn place_drum_selection(&mut self, r: crate::model::autoauto::Region) -> Result<Vec<PathBuf>, String> {
        let lane = self.rec.lane.as_ref().ok_or("no take")?;
        let t = lane.track;
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let s0 = ((lane.cap.origin + r.from) * tpq).round() as i64;
        let l = (r.beats() * tpq).round().max(1.0) as i64;
        let early = rec_take::EARLY * self.studio.ticks_per_bar() as f64;
        let add = lane.add;
        let repeat = !add || self.rec_repeat();
        let g = self.drum_take_grid(t);
        // Heard in a loop region's later round: back where it sounded.
        let by = lane.folded_by(s0);
        let s0 = s0 + by;
        let take: Vec<(Hit, f64)> =
            self.roll_rec.drum.struck.iter().map(|s| (dt::quantise(s, &g), s.at)).map(|(h, at)| (Hit { start: h.start + by, ..h }, at + by as f64)).collect();
        let new = dt::kept(&take, (s0, l), self.studio.total_ticks(), early, repeat);
        if !self.is_drum_track(t) {
            return Err("the drum track is gone".into());
        }
        self.drum_placed(t, add, &new, false)?;
        Ok(Vec::new())
    }

    // ---- the view ---------------------------------------------------------------------------

    /// The recording helper of drum track `t`, under its header: the input, add or replace,
    /// the timing and the keys, then the take's lane.
    pub(super) fn drum_rec_helper(&self, t: TrackId) -> Element<'_, Message> {
        use super::audio_view::{HELPER_GAP, HELPER_H, HELPER_PAD, HELPER_ROW_H, label};
        let id = t.0;
        let rec = self.midi_rec_of(t);
        let add = !rec.drum_replace;
        let m = |a: bool| Message::RollRec(RollRecMsg::Add(id, a));
        let mode = controls::group(vec![("add".into(), add, (!add).then(|| m(true))), ("replace".into(), !add, add.then(|| m(false)))]);
        let mode = crate::ui::audio_header::tip(mode, "add layers the take over the track's hits (heard as you go round); replace silences them");
        let g = |grid: bool| Message::RollRec(RollRecMsg::Grid(id, grid));
        let timing = controls::group(vec![
            ("played".into(), !rec.drum_grid, rec.drum_grid.then(|| g(false))),
            ("grid".into(), rec.drum_grid, (!rec.drum_grid).then(|| g(true))),
        ]);
        let timing = crate::ui::audio_header::tip(timing, "played keeps each hit's feel as its micro-timing offset; grid puts it hard on the step");
        let note = self.roll_rec.note.as_deref().filter(|_| !self.rec.lane.as_ref().is_some_and(|l| l.track == t));
        let words = note.map_or_else(|| "keys  a s d f g h j k l ; '  · shift accents".to_string(), str::to_string);
        let words =
            container(text(words).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None)).width(Length::Fill).clip(true);
        let first = row![label("input"), self.input_chooser(t, true), mode, label("timing"), timing, words]
            .spacing(12)
            .align_y(Alignment::Center)
            .height(HELPER_ROW_H);
        let body = column![first, self.rec_lane_view(t)].spacing(HELPER_GAP).padding([HELPER_PAD, 10.0]).width(Length::Fill);
        container(body).height(HELPER_H).width(Length::Fill).clip(true).style(theme::secondary_card).into()
    }
}

impl Tangents {
    /// The look's drum take (see `look_rec`): on the default drum track, begun `origin` beats
    /// in, `len` beats long, a made-up groove (kick on the beats, snare on 2 and 4, eighth hats a
    /// little loose); `recording` (armed, mid-take), `stopped` (the whole bars picked and heard)
    /// or `kept` (kept, the offsets on the grid).
    pub(super) fn look_rec_drums(&mut self, stage: &str, origin: f64, len: f64) -> bool {
        let t = self.studio.drums;
        let all = self.studio.drum_hits_of(t);
        let r = self.studio.action("look", |s, k| s.delete_drum_hits(k, t, &all));
        self.report(r);
        self.sync();
        self.roll_rec.open = Some(t);
        self.rec_lane_begin(t, true, origin, true);
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let mut struck = Vec::new();
        for i in 0..(len * 2.0) as usize {
            let b = i as f64 * 0.5;
            let wobble = 0.03 * (((i * 7) % 5) as f64 - 2.0) / 2.0;
            let at = |row: usize, d: f64, v: u8| Struck { row, at: (origin + b + d).max(0.0) * tpq, velocity: v };
            if i % 2 == 0 {
                struck.push(at(0, 0.01, 110));
            }
            if i % 4 == 2 {
                struck.push(at(1, -0.02, 100));
            }
            struck.push(at(7, wobble, if i % 2 == 0 { 90 } else { 60 }));
        }
        let shown: Vec<(f64, f64, u8)> = struck.iter().map(|s| (s.at / tpq - origin, s.at / tpq - origin + MARK, s.row as u8)).collect();
        let open = super::rec_lane::OPEN;
        if stage == "recording" {
            if let Some(l) = &mut self.rec.lane {
                l.opened = std::time::Instant::now().checked_sub(open).unwrap_or_else(std::time::Instant::now);
                l.cap.push(len, [0.0; 2]);
                l.head = Some(len);
                l.span = l.cap.span();
                l.notes = shown;
            }
            return true;
        }
        self.rec_lane_stopped(len);
        let played = struck.iter().map(|s| (NoteKey { pitch: s.row as u8, start: s.at.round() as i64, length: 1 }, s.velocity)).collect();
        self.roll_rec.drum.struck = struck;
        self.rec_lane_roll(played, shown, false);
        if let Some(l) = &mut self.rec.lane {
            l.span = l.cap.span();
            l.opened = std::time::Instant::now().checked_sub(open).unwrap_or_else(std::time::Instant::now);
        }
        if stage == "kept" {
            self.rec_lane_keep();
        } else {
            self.shot_play = Some(self.studio.ticks_per_bar() / 2);
        }
        true
    }
}

#[cfg(test)]
mod tests;
