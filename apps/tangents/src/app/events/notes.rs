//! The events lane's notes in: MIDI notes played on the devices (see `tap`), kept whether a
//! track is armed or not, with their velocities; the sustain pedal holds them on as it does a
//! take (a key let go while it is down ends when it comes up).
//!
//! **Apply.** A loop holding notes: ✓ opens a small menu of what the loop holds ("chords →
//! part …" where it holds chords too, "notes → new track", "notes → replace in …" per piano roll
//! instrument). The notes become a part of the loop's length as a replacing take's piece does
//! (`model::rec_take::replaced`): its start sounding where the song was when they were played
//! (stopped, on the bar), one undo step.

use super::super::Tangents;
use super::super::lit::Mark;
use super::Cat;
use crate::model::autoauto::Region;
use crate::model::events::{LoopNote, Note};
use crate::model::notes::NoteKey;
use crate::model::rec_take;
use crate::model::settings;
use soundcraft_engine::model::TrackId;
use std::time::Instant;

/// How far back a note may have begun and still reach into the window (beats).
const REACH: f64 = 64.0;

impl Tangents {
    /// What the devices played since the last tick, kept (nothing to do while nothing came).
    pub(in crate::app) fn events_drain(&mut self) {
        let mut raw = std::mem::take(&mut self.events.drained);
        self.events.log.drain(&mut raw);
        if raw.is_empty() {
            self.events.drained = raw;
            return;
        }
        let now = self.events_beat();
        let secs = self.events_secs();
        let per = self.studio.bpm() / 60.0;
        let song = self.sec_playing().then(|| (self.sec_beat(), self.loop_beats().max(1e-9)));
        let wall = Instant::now();
        let (notes, controllers) = (self.events.mem.is_on(Cat::Notes), self.events.mem.is_on(Cat::Controllers));
        for m in &raw {
            let age = wall.saturating_duration_since(m.when).as_secs_f64();
            let at = now - age * per;
            let song = song.map(|(b, len)| (b - age * per).rem_euclid(len));
            if super::tap::is_note(m.kind(), m.bytes[1]) {
                if notes {
                    self.events_note(m, at, secs - age, song);
                }
            } else if controllers {
                self.events_controller(m, at, secs - age, song);
            }
        }
        raw.clear();
        self.events.drained = raw;
        self.events.mem.serial += 1;
        self.events_refresh();
    }

    /// One message of the notes category, at capture beat `at`.
    fn events_note(&mut self, m: &super::tap::Raw, at: f64, secs: f64, song: Option<f64>) {
        let [_, d1, d2] = m.bytes;
        let who = (m.port, m.channel());
        let e = &mut self.events;
        match m.kind() {
            0x90 if d2 > 0 => {
                if let Some((_, keys)) = e.pedal.iter_mut().find(|p| p.0 == who) {
                    keys.retain(|k| *k != d1);
                }
                e.mem.notes.on(at, secs, Note { pitch: d1, vel: d2, ch: who.1, port: who.0, len: None, song });
            }
            0x80 | 0x90 => match e.pedal.iter_mut().find(|p| p.0 == who) {
                Some((_, keys)) => {
                    if !keys.contains(&d1) {
                        keys.push(d1);
                    }
                }
                None => {
                    e.mem.notes.off(at, who.0, who.1, d1);
                }
            },
            0xB0 if d1 == 64 && d2 >= 64 => {
                if !e.pedal.iter().any(|p| p.0 == who) {
                    e.pedal.push((who, Vec::new()));
                }
            }
            0xB0 if d1 == 64 => {
                if let Some(i) = e.pedal.iter().position(|p| p.0 == who) {
                    let (_, keys) = e.pedal.swap_remove(i);
                    for k in keys {
                        e.mem.notes.off(at, who.0, who.1, k);
                    }
                }
            }
            _ => {}
        }
    }

    /// The notes in the window (`end`: where one still held is drawn to): (from, to, pitch,
    /// velocity) from its start.
    pub(in crate::app) fn event_note_bars(&self, win: (f64, f64), end: f64) -> Vec<(f64, f64, u8, u8)> {
        if !self.events.mem.is_on(Cat::Notes) {
            return Vec::new();
        }
        self.events
            .mem
            .notes
            .ring
            .range(win.0 - REACH, win.1)
            .map(|s| (s.at - win.0, s.at + s.v.len.unwrap_or((end - s.at).max(0.0)) - win.0, s.v.pitch, s.v.vel))
            .filter(|n| n.1 > 0.0)
            .collect()
    }

    /// A little before a loop's start counts as in it (as a take's pick: a sixteenth of a bar).
    fn events_early(&self) -> f64 {
        rec_take::EARLY * self.events_bar().0
    }

    /// The notes struck in loop `r` (none while the category is off).
    pub(in crate::app) fn events_loop_notes(&self, r: Region) -> Vec<LoopNote> {
        if !self.events.mem.is_on(Cat::Notes) {
            return Vec::new();
        }
        let now = self.events.mem.clock.last().max(self.events.mem.newest().unwrap_or(0.0));
        self.events.mem.notes.in_loop(r, self.events_early(), now)
    }

    /// The loop's notes made a part (see the module notes): the notes, and the part (none: plain
    /// notes, as long as the arrangement and on its start).
    fn events_notes_part(&self, r: Region) -> (Vec<(NoteKey, u8)>, Option<settings::Part>) {
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let ticks = |b: f64| (b * tpq).round() as i64;
        let l = ticks(r.beats()).max(1);
        let total = self.studio.total_ticks();
        let keys: Vec<(NoteKey, u8)> = self
            .events_loop_notes(r)
            .iter()
            .map(|&(a, len, pitch, v)| (NoteKey { pitch, start: ticks(a), length: ticks(len).max(1) }, v.max(1)))
            .collect();
        let mut s = rec_take::replaced(&keys, 0, l, total);
        // Where the song was at the loop's start; played stopped, its place in the bar.
        let song = self.events.mem.notes.song_at(r, self.events_early()).unwrap_or_else(|| r.from.rem_euclid(self.events_bar().0.max(1e-9)));
        s.anchor = rec_take::kept_anchor(ticks(song), l, total);
        let part = (s.len != total || s.anchor != 0).then_some(settings::Part { len: s.len, from: 0, window: s.len, anchor: s.anchor });
        (s.notes, part)
    }

    /// The menu's notes entries: the loop's notes on a new piano roll instrument (`into` none)
    /// or in place of piano roll instrument `into`'s. One undo step.
    pub(in crate::app) fn events_notes_apply(&mut self, into: Option<TrackId>) {
        let Some(r) = self.events.region else { return };
        self.events.menu = false;
        let (notes, part) = self.events_notes_part(r);
        if notes.is_empty() {
            self.status = Some(("no notes in the loop".into(), Instant::now()));
            return;
        }
        let res = match into {
            None => self.events_notes_new(&notes, part),
            Some(t) => self.events_notes_replace(t, &notes, part).map(|name| (t, name)),
        };
        match res {
            Ok((t, name)) => {
                self.say_lit(format!("{} notes → {name}", notes.len()), vec![Mark::Track(t.0)], Vec::new());
                self.events_clear();
            }
            Err(e) => self.report(Err(e)),
        }
    }

    fn track_name(&self, t: TrackId) -> String {
        self.studio.engine.session().track(t).map(|x| x.name.clone()).unwrap_or_default()
    }

    /// A new piano roll instrument (as `add_roll_track` makes one) holding `notes`.
    fn events_notes_new(&mut self, notes: &[(NoteKey, u8)], part: Option<settings::Part>) -> Result<(TrackId, String), String> {
        let key = self.studio.gesture("events notes");
        let r = (|| -> Result<TrackId, String> {
            let t = self.studio.add_roll_track(&key, None)?;
            self.studio.rolls.push(t);
            let mut tracks = self.projects.meta.tracks.clone();
            let mut st = settings::of(&tracks, t.0);
            (st.roll, st.roll_chords) = (true, true);
            st.part = part;
            settings::put(&mut tracks, t.0, st);
            self.projects.set_tracks(tracks);
            let clip = self.studio.roll_tracks().into_iter().find(|i| i.track == t).ok_or("the new track has no clip")?.clip;
            self.studio.hold_part(&key, t, part)?;
            self.studio.add_hand_notes(&key, clip, notes)?;
            self.rerender(&key)?;
            let mark = self.new_mark();
            self.mark_settings(&key, mark)?;
            Ok(t)
        })();
        self.studio.end_gesture();
        let t = r?;
        self.sync();
        self.studio.monitor_all();
        self.player.update_session(self.studio.engine.session_arc());
        self.edit_roll(t);
        Ok((t, self.track_name(t)))
    }

    /// Piano roll instrument `t`'s notes replaced by `notes`, its part by `part` (as a replacing
    /// take's piece, see `roll_record::place_roll_selection`).
    fn events_notes_replace(&mut self, t: TrackId, notes: &[(NoteKey, u8)], part: Option<settings::Part>) -> Result<String, String> {
        let clip = self.studio.roll_tracks().into_iter().find(|i| i.track == t).ok_or("that piano roll instrument is gone")?.clip;
        let had = self.studio.parts.get(&t).copied();
        let gone: Vec<NoteKey> = self.studio.hand_notes_of(clip).iter().map(|n| n.0).collect();
        let key = self.studio.gesture("events notes");
        let res = (|| -> Result<(), String> {
            let (s, k) = (&mut self.studio, key.as_str());
            if part != had {
                s.hold_part(k, t, part)?;
            }
            s.delete_hand_notes(k, clip, &gone)?;
            s.add_hand_notes(k, clip, notes)?;
            self.rerender(&key)?;
            let mut all = self.projects.meta.tracks.clone();
            let mut st = settings::of(&all, t.0);
            if st.part == part && st.take.is_none() {
                return Ok(());
            }
            st.part = part;
            st.take = None;
            settings::put(&mut all, t.0, st);
            self.projects.set_tracks(all);
            let mark = self.new_mark();
            self.mark_settings(&key, mark)
        })();
        self.studio.end_gesture();
        res?;
        self.sync();
        Ok(self.track_name(t))
    }

    /// ✓'s menu: what the loop holds, each a way to apply it.
    pub(in crate::app) fn events_menu_items(&self) -> Vec<crate::ui::menu::Item> {
        use super::super::Message;
        use super::EventsMsg;
        use crate::ui::menu::item;
        let Some(r) = self.events.region else { return Vec::new() };
        let m = |e: EventsMsg| Message::Events(e);
        // While a part plays: where the curves (and with a new part the chords) go.
        let mut items = self.events_scope_items(r);
        let scoped = !items.is_empty();
        if !scoped && !self.events_loop_steps(r).is_empty() {
            let names: Vec<&str> = self.projects.meta.sections.iter().map(|s| s.name.as_str()).collect();
            items.push(item(format!("chords → part {}", crate::model::sections::next_name(&names)), m(EventsMsg::ApplyChords), false));
        }
        if !self.events_loop_notes(r).is_empty() {
            items.push(item("notes → new track", m(EventsMsg::NotesNew), false));
            for i in self.studio.roll_tracks() {
                items.push(item(format!("notes → replace in {}", self.track_name(i.track)), m(EventsMsg::NotesReplace(i.track.0)), false));
            }
        }
        items.extend(self.events_audio_items(r));
        for c in [Cat::Controls, Cat::Controllers] {
            let (takes, unmapped) = self.events_loop_takes(r, c);
            let n = takes.len();
            if n > 0 && scoped {
                // (Offered above.)
            } else if n > 0 {
                let rest = if unmapped > 0 { format!(" ({unmapped} not mapped, left out)") } else { String::new() };
                items.push(item(format!("{} → automation · {n}{rest}", c.word()), m(EventsMsg::Curves(c.index())), false));
            } else if unmapped > 0 {
                items.push(item(format!("{}: {unmapped} not mapped, not applied", c.word()), m(EventsMsg::Menu(false)), false));
            }
        }
        items
    }
}
