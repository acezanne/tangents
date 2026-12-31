//! A project made from the bars chosen in the room: "make project" by the roll's controls, there
//! while bars are chosen to loop.
//!
//! **The project** is what "new project" makes (the same path: the open project left as that
//! leaves it, a new tangents file, a clean history), with the room's tempo, signature, key root
//! and scale, as many bars long as were chosen, and one more piano roll instrument, "piano room
//! capture": the room's channel copied whole through the engine's session import (the
//! instrument and every parameter, a hosted plug-in's state as its instance has it, the effects
//! with theirs, the fader) holding the notes of the bars chosen. The default drum track's kick
//! row is muted (its pad's mute; the other rows play).
//!
//! **The notes** are those of the timeline shown: what was played (by hand, the devices, the
//! code, a file played on the room's clock), a capture loaded (a file's spans read from the file
//! if it is still there), or a file's own notes while a file shows. Each note's start and end go
//! through the bars to a bar and a place in it (in beats) and onto the project's grid there: on
//! the metronome's grid that is a plain copy; on bars found in free playing the feel inside each
//! beat is kept and the rubato between beats flattened to the one tempo (the selection's average,
//! to 0.1 bpm). Piano roll instruments hold notes only, so the sustain pedal is played into
//! them: a note let go under the pedal sounds on until the pedal comes up (or it is struck
//! again), as a recorded take keeps it (see `crate::midi_rec::sustained`).
//!
//! The room's tempo counts the signature's beats (an eighth in 6/8); the project's counts
//! quarter notes, so it is the room's × 4 / the denominator (the same in 4/4).
//!
//! **The chords** come along: the scratchpad, the parts, the rows and the structures as they are.
//! The notes stay as played; what moves the loop is chosen in the project: the line that plays
//! over it, or, for chords and keys chosen by hand, a new part made of them (see
//! `moves::room_along`).
//!
//! The capture gets a `made` line (the span, how many bars, the tempo, the project's name).

use super::beats::TempoMap;
use super::metronome::Clock;
use super::{Tangents, capture};
use crate::app::scoped::Scoped;
use crate::studio::{Res, Studio};
use serde_json::json;
use soundcraft_engine::model::{ClipContent, Session, TrackId, TrackKind};

/// The new track's name.
pub const TRACK: &str = "piano room capture";
/// Ticks to a quarter note.
const PPQ: i64 = soundcraft_midi::PPQ as i64;

/// How the timeline's time is counted in bars: the metronome's clock or a map of beats (found in
/// free playing, or a file's own).
#[derive(Debug, Clone)]
pub enum Bars {
    Clock(Clock),
    Map(TempoMap),
}

impl Bars {
    /// The bar `t` falls in and how far into it (beats).
    pub fn position(&self, t: f64) -> (i64, f64) {
        match self {
            Bars::Clock(c) => {
                let n = f64::from(c.num.max(1));
                let b = c.beats_at(t);
                let k = (b / n).floor();
                (k as i64, b - k * n)
            }
            Bars::Map(m) => m.position(t).unwrap_or((0, 0.0)),
        }
    }

    /// The time `into` beats into bar `bar` (the inverse of [`Self::position`], within the bars
    /// a map has).
    pub fn time(&self, bar: i64, into: f64) -> f64 {
        match self {
            Bars::Clock(c) => c.bar_start(bar) + into * c.beat_len(),
            Bars::Map(m) => {
                let most = m.bar_starts.len().saturating_sub(1);
                let k = usize::try_from(bar).unwrap_or(0).min(most);
                let on = (bar - k as i64) as f64 * f64::from(m.beats_per_bar.max(1));
                m.time_of_beat(m.bar_starts.get(k).map_or(0.0, |s| *s as f64) + on + into)
            }
        }
    }
}

/// What the bars chosen hold, as the room has them.
#[derive(Debug, Clone)]
pub struct Take {
    /// The bars chosen (seconds on the timeline shown).
    pub span: (f64, f64),
    pub bars: Bars,
    /// (pitch, start, end, velocity), seconds on the timeline.
    pub notes: Vec<(u8, f64, f64, u8)>,
    /// The sustain pedal's moves (time, 0 … 127).
    pub pedal: Vec<(f64, u8)>,
    /// The project's tempo (quarter notes a minute), signature, key (root, scale).
    pub bpm: f64,
    pub meter: (u8, u8),
    pub key: (u8, String),
}

/// The bars chosen on the project's grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Fitted {
    /// (pitch, start, length, velocity), ticks from the project's start.
    pub notes: Vec<(u8, i64, i64, u8)>,
    pub bars: u32,
    /// Notes the sustain pedal lengthened.
    pub lengthened: usize,
}

/// Each note's end with the pedal played into it: let go while the pedal is down, it sounds on
/// until the pedal comes up or the same key is struck again (whichever is first; a pedal never
/// let up holds it to `last`).
pub fn sustained(notes: &[(u8, f64, f64, u8)], pedal: &[(f64, u8)], last: f64) -> Vec<f64> {
    let down = |t: f64| pedal.iter().rev().find(|p| p.0 <= t).is_some_and(|p| p.1 >= 64);
    notes
        .iter()
        .map(|&(p, s, e, _)| {
            if !down(e) {
                return e;
            }
            let up = pedal.iter().find(|q| q.0 > e && q.1 < 64).map_or(last.max(e), |q| q.0);
            let again = notes.iter().filter(|n| n.0 == p && n.1 > s && n.1 >= e).map(|n| n.1).fold(f64::INFINITY, f64::min);
            up.min(again)
        })
        .collect()
}

/// The take on the project's grid (see the module notes): the notes starting in the bars
/// chosen, each start and end placed by bar and beat, cut at the project's end.
pub fn fit(take: &Take) -> Fitted {
    let (a, b) = take.span;
    let (num, den) = (i64::from(take.meter.0.max(1)), i64::from(take.meter.1.max(1)));
    let beat = PPQ * 4 / den;
    let bar = beat * num;
    let first = take.bars.position(a + 1e-6).0;
    let bars = (take.bars.position(b - 1e-6).0 + 1 - first).max(1);
    let total = bars * bar;
    let ends = sustained(&take.notes, &take.pedal, b);
    let tick = |t: f64| {
        let (k, into) = take.bars.position(t);
        (k - first) * bar + (into * beat as f64).round() as i64
    };
    let mut lengthened = 0;
    let mut notes = Vec::new();
    for (&(p, s, e, v), &end) in take.notes.iter().zip(&ends) {
        if s < a - 1e-6 || s >= b - 1e-6 {
            continue;
        }
        lengthened += usize::from(end > e + 1e-9);
        let at = tick(s).clamp(0, total - 1);
        let to = tick(end).min(total);
        notes.push((p, at, (to - at).max(1), v.clamp(1, 127)));
    }
    notes.sort_by_key(|n| (n.1, n.0));
    Fitted { notes, bars: u32::try_from(bars).unwrap_or(1), lengthened }
}

/// The session the engine imports the room's channel from: the room's session with only its
/// instrument's track (and the main), that track's first MIDI clip over the project's `ticks`
/// from 0 holding `notes`, no automation.
pub fn donor(room: &Session, track: TrackId, notes: &[(u8, i64, i64, u8)], here: &Session, ticks: i64) -> Session {
    let mut s = room.clone();
    s.tracks.retain(|t| t.kind == TrackKind::Master || t.id == track);
    let len = here.tempo.tick_to_samples(ticks, here.sample_rate).max(1);
    for t in s.tracks.iter_mut().filter(|t| t.id == track) {
        t.automation.clear();
        let mut kept = false;
        for p in &mut t.playlists {
            p.clips.retain(|c| {
                let keep = !kept && matches!(c.content, ClipContent::Midi { .. });
                kept |= keep;
                keep
            });
            for c in &mut p.clips {
                (c.start, c.length) = (0, len);
                if let ClipContent::Midi { sequence } = &mut c.content {
                    sequence.notes = notes
                        .iter()
                        .map(|&(pitch, start, length, velocity)| soundcraft_midi::Note { pitch, velocity, release_velocity: 64, channel: 0, start, length })
                        .collect();
                    sequence.ctrls.clear();
                    sequence.sort();
                }
            }
        }
    }
    s
}

/// The room's channel as the project gets it: its session, its instrument's track, its plug-ins'
/// states as their instances have them (the built-in ones keep theirs in their parameters).
pub struct Channel {
    pub session: Session,
    pub track: TrackId,
    pub states: soundcraft_playback::PluginStates,
}

/// The new project's studio (see the module notes) and its new track.
pub fn build(take: &Take, fitted: &Fitted, room: &Channel, path: &str) -> Res<(Studio, TrackId)> {
    let mut new = None;
    let studio = Studio::new_project_with(|s, k| {
        s.set_tempo(k, take.bpm)?;
        s.set_meter(k, u32::from(take.meter.0), u32::from(take.meter.1))?;
        s.set_key(k, take.key.0, &take.key.1)?;
        s.set_bars(k, i64::from(fitted.bars))?;
        let d = donor(&room.session, room.track, &fitted.notes, s.engine.session(), s.total_ticks());
        let text = d.to_json().map_err(|e| format!("the room's sound cannot be read: {e}"))?;
        let r = s.merged(k, "file.import_session_data", &json!({"path": path, "session": text}))?;
        let t = TrackId(r["tracks"][0].as_u64().ok_or("the room's sound did not come over")?);
        s.merged(k, "track.rename", &json!({"track": t.0, "name": TRACK}))?;
        s.store_plugin_states(room.states.iter().filter(|x| x.0 == room.track).map(|(_, slot, data)| (t, *slot, data.clone())).collect())?;
        new = Some(t);
        Ok(())
    })?;
    Ok((studio, new.ok_or("no track was made")?))
}

/// One decimal.
fn tenth(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// A file's beats as a map of bars (its own grid while it shows).
fn file_map(s: &super::midi_play::Schedule, at: f64) -> Option<(TempoMap, u8)> {
    let beats: Vec<f64> = s.beats.iter().map(|b| b.0).collect();
    let bar_starts: Vec<usize> = s.beats.iter().enumerate().filter(|(_, b)| b.1).map(|(i, _)| i).collect();
    let k = bar_starts.partition_point(|i| beats[*i] <= at + 1e-6).checked_sub(1)?;
    let n = bar_starts.get(k + 1).map_or(4, |e| e - bar_starts[k]);
    // The beat's note value from its length in ticks (that bar's first beat's).
    let i = bar_starts[k].min(beats.len().saturating_sub(2));
    let den = s.source.as_ref().and_then(|src| src.beats.get(i..i + 2).map(|w| (PPQ * 4) / (w[1].0 - w[0].0).max(1))).unwrap_or(4);
    let num = u8::try_from(n).unwrap_or(4).clamp(1, 12);
    Some((TempoMap { beats, bar_starts, beats_per_bar: num, confidence: 1.0 }, u8::try_from(den).unwrap_or(4)))
}

impl Tangents {
    /// The bars at `span` of the timeline shown, and their signature.
    pub(super) fn room_bars(&self, span: (f64, f64)) -> Option<(Bars, (u8, u8))> {
        let r = &self.room;
        if r.shows_file() {
            let (map, den) = file_map(r.timed.as_ref()?, span.0)?;
            let meter = (map.beats_per_bar, den);
            return Some((Bars::Map(map), meter));
        }
        // On the grid where the bars begin: that part's own clock (see `grid`).
        if let Some(c) = r.grid_at(span.0) {
            return Some((Bars::Clock(c), (c.num, c.den)));
        }
        let m = r.found_map()?.clone();
        let meter = (m.beats_per_bar, r.meter.1);
        Some((Bars::Map(m), meter))
    }

    /// What the bars chosen hold (see the module notes); none without bars chosen.
    pub(super) fn room_take(&self) -> Option<Take> {
        let r = &self.room;
        let span = r.loop_span()?;
        let (bars, meter) = self.room_bars(span)?;
        let bpm = match &bars {
            Bars::Clock(c) => c.bpm,
            Bars::Map(m) => m.bpm(Some(span)),
        };
        let bpm = tenth(bpm * 4.0 / f64::from(meter.1.max(1)));
        // The notes as they were played, and the key they were played in (see `moves`).
        let (key, notes) = (r.home_key(), r.timeline_notes());
        let mut pedal = Vec::new();
        if r.shows_file() {
            for a in r.ahead.iter().filter(|a| a.pitch < 0.0) {
                pedal.extend([(a.on, 127), (a.off, 0)]);
            }
        } else {
            pedal.clone_from(&r.roll.pedal);
        }
        Some(Take { span, bars, notes, pedal, bpm, meter, key })
    }

    /// The room's channel (see [`Channel`]).
    pub(super) fn room_channel_now(&mut self) -> Option<Channel> {
        let states = self.in_room(|a| {
            let ch = a.tab();
            let mut slots: Vec<(TrackId, usize)> = Vec::new();
            if let Some(t) = a.studio.channel_track(ch) {
                if a.studio.instrument(t).is_some_and(|p| soundcraft_dsp::plugin_info(&p).is_none()) {
                    slots.push((t, soundcraft_mix::INSTRUMENT_SLOT));
                }
                slots.extend(a.studio.effects(ch).into_iter().filter(|fx| soundcraft_dsp::plugin_info(&fx.plugin).is_none()).map(|fx| (t, fx.slot)));
            }
            if slots.is_empty() { Vec::new() } else { a.player.capture_states_of(&slots) }
        })?;
        let s = Scoped::alt(&self.studio)?;
        Some(Channel { session: s.engine.session().clone(), track: s.synth, states })
    }

    /// The project's name: "piano room" and when.
    fn made_name() -> String {
        format!("piano room {}", chrono::Local::now().format("%Y-%m-%d %H.%M"))
    }

    /// The project made from the bars chosen and opened at once (see the module notes): what
    /// "new project" does, with the room's bars. Its name, or why not.
    #[cfg(test)]
    pub(super) fn room_make_project(&mut self) -> Result<String, String> {
        let take = self.room_take().ok_or("choose bars to loop first")?;
        let fitted = fit(&take);
        let channel = self.room_channel_now().ok_or("the room has no sound")?;
        let path = Scoped::main(&self.projects).store.as_ref().map_or_else(|| super::doc::ID.to_string(), |s| super::doc::dir(s).to_string_lossy().into_owned());
        let (studio, track) = build(&take, &fitted, &channel, &path)?;
        self.room_open_made(studio, track, &take, &fitted)
    }

    /// `studio` (made by [`build`]) opened as a new project, the kick muted, the `made` line
    /// kept, the room left for the editor.
    pub(super) fn room_open_made(&mut self, studio: Studio, track: TrackId, take: &Take, fitted: &Fitted) -> Result<String, String> {
        if !self.leave_current() {
            return Err("the open project could not be kept".into());
        }
        let name = Self::made_name();
        let n = name.clone();
        let along = self.room_along();
        self.install_new(studio, move |m| {
            m.name = n;
            (m.scratchpad, m.sections, m.progressions, m.structures) = (along.pad, along.parts, along.rows, along.structures);
            (m.chords.inversion, m.chords.voicing, m.chords.rule) = (along.field.inversion, along.field.voicing, along.field.rule);
            m.playing = along.playing;
            let mut s = crate::model::settings::of(&m.tracks, track.0);
            (s.roll, s.roll_chords) = (true, true);
            crate::model::settings::put(&mut m.tracks, track.0, s);
        });
        // The kick's pad muted on the default drum track (a performance toggle, as by hand).
        let base = self.studio.base_drums;
        let mut mutes = self.studio.row_mutes_of(base);
        mutes[0] = true;
        self.studio.set_row_mutes_of(base, mutes);
        self.projects.note_row_mutes(&self.studio);
        let r = self.projects.save(&mut self.studio);
        self.report(r);
        self.edit_roll(track);
        if fitted.lengthened > 0 {
            let n = fitted.lengthened;
            self.status = Some((format!("{n} note{} lengthened to the pedal's release", if n == 1 { "" } else { "s" }), std::time::Instant::now()));
        }
        self.room_made_line(take, fitted, &name);
        // To the editor: the room slides away, the welcome screen stays behind.
        self.gallery.welcome = None;
        self.room.to_main = true;
        self.room_leave();
        Ok(name)
    }

    /// The `made` line in the capture shown (a capture loaded: appended to it).
    fn room_made_line(&mut self, take: &Take, fitted: &Fitted, name: &str) {
        let line = capture::Line::Made {
            t: f64::from(self.room.time),
            from: take.span.0,
            to: take.span.1,
            bars: fitted.bars,
            bpm: take.bpm,
            name: name.to_string(),
        };
        match self.room.loaded.clone() {
            Some(path) => {
                let mut c = capture::Capture::new(self.room.capture.off);
                c.path = Some(path.into());
                c.waiting_push(&line);
                if let Err(e) = c.flush() {
                    self.status = Some((format!("could not keep the capture: {e}"), std::time::Instant::now()));
                }
            }
            None => self.room_put(&line),
        }
    }

    /// "make project"'s words and tip (the bars chosen or not, a project on its way).
    pub(super) fn room_make_words(&self) -> (&'static str, &'static str) {
        match (&self.room.making, self.room.loop_span()) {
            (Some(_), _) => ("making… takes over at the next bar", "esc cancels: the room loops on"),
            (None, Some(_)) => ("make project", "start a project from these bars"),
            (None, None) => ("make project", "choose bars to loop in the strip above, then start a project from them"),
        }
    }

}
