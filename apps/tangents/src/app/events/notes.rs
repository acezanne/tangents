//! The events lane's notes in: notes played on the devices and the computer keyboard (see `tap`), kept whether a
//! track is armed or not, with their velocities; the sustain pedal holds them on as it does a
//! take (a key let go while it is down ends when it comes up).
//!
//! **Apply.** A loop holding notes: ✓ opens a small menu of what the loop holds ("chords →
//! part …" where it holds chords too, "notes → new track", "notes → replace in …" per piano roll
//! instrument). The notes become a part of the loop's length as a replacing take's piece does
//! (`model::rec_take::replaced`): its start sounding where the song was when they were played
//! (stopped, on the bar), one undo step.
//!
//! **Knocks.** The mouse's knocks on a floating contraption (`app::contraption`), and the exciters it sets
//! off there, are kept with the notes, each as the note its place has. ✓ offers them apart: on a
//! new piano roll instrument that is silent itself and whose notes strike the very contraption that
//! was knocked, as it is set when they play (see `crate::knocks`), or in place of the notes of one
//! there is (or of an instrument that is a contraption: they then strike that one). They are told from
//! played notes (see `Studio::add_knocks`), so they strike a contraption that is struck "manually"
//! only too.

use super::super::Tangents;
use super::super::contraption::BY_PLACE;
use super::super::lit::Mark;
use super::Cat;
use crate::knocks::Device;
use crate::model::autoauto::Region;
use crate::model::chords::Role;
use crate::model::events::{LoopNote, Note};
use crate::model::notes::NoteKey;
use crate::model::rec_take;
use crate::model::settings;
use soundcraft_engine::model::TrackId;
use soundcraft_playback::repeat::{Strike, When};
use std::time::Instant;

/// How far back a note may have begun and still reach into the window (beats).
const REACH: f64 = 64.0;
/// The port knocks are kept under (no device's), and how long one is written (beats): it rings on
/// by itself.
const KNOCKS: u8 = u8::MAX;
const KNOCK_LONG: f64 = 0.125;

/// What a track of knocks is called.
const KNOCKS_TRACK: &str = "knocks";

impl Tangents {
    /// The strikes of the keys held to repeat, as messages of the app's port, and how long ago
    /// (seconds) each was: those that have come by now.
    fn events_strikes(&mut self) -> Vec<(super::tap::Raw, f64)> {
        self.strikes_come();
        let (wall, free) = (Instant::now(), self.player.free_position());
        let rate = self.studio.engine.session().sample_rate.as_f64().max(1.0);
        let port = self.live.port();
        let come = |s: &mut Strike| !matches!(s.when, When::Stopped(at) if at > wall);
        let struck = self.rolls_ui.keys.struck.lane.extract_if(.., come);
        struck
            .map(|s| {
                let age = match s.when {
                    When::Playing(at) => (free - at).max(0) as f64 / rate,
                    When::Stopped(at) => wall.saturating_duration_since(at).as_secs_f64(),
                };
                let kind = if s.on { 0x90 } else { 0x80 };
                (super::tap::Raw { port, bytes: [kind | s.channel, s.pitch, s.velocity], when: wall }, age)
            })
            .collect()
    }

    /// What was played since the last tick, kept (nothing to do while nothing came).
    pub(in crate::app) fn events_drain(&mut self) {
        let mut raw = std::mem::take(&mut self.events.drained);
        self.events.log.drain(&mut raw);
        let struck = self.events_strikes();
        if raw.is_empty() && struck.is_empty() {
            self.events.drained = raw;
            return;
        }
        let now = self.events_beat();
        let secs = self.events_secs();
        let per = self.studio.bpm() / 60.0;
        let song = self.sec_playing().then(|| (self.sec_beat(), self.loop_beats().max(1e-9)));
        let wall = Instant::now();
        let (notes, controllers) = (self.events.mem.is_on(Cat::Notes), self.events.mem.is_on(Cat::Controllers));
        let mut all: Vec<_> = raw.iter().map(|m| (*m, wall.saturating_duration_since(m.when).as_secs_f64())).chain(struck).collect();
        // The oldest first.
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (m, age) in &all {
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
                e.mem.notes.on(at, secs, Note { pitch: d1, vel: d2, ch: who.1, port: who.0, len: None, song, knock: None });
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

    /// A knock on the contraption in `slot` of track `t`, `ago` beats ago, as the note it is (see the module
    /// notes).
    pub(in crate::app) fn events_knock(&mut self, t: TrackId, slot: Option<usize>, pitch: u8, vel: u8, ago: f64) {
        if !self.events.mem.is_on(Cat::Notes) {
            return;
        }
        let (at, secs) = (self.events_beat() - ago, self.events_secs() - ago * 60.0 / self.studio.bpm().max(1.0));
        let song = self.sec_playing().then(|| (self.sec_beat() - ago).rem_euclid(self.loop_beats().max(1e-9)));
        let note = Note { pitch, vel: vel.max(1), ch: 0, port: KNOCKS, len: Some(KNOCK_LONG), song, knock: Some((t.0, slot)) };
        self.events.mem.notes.on(at, secs, note);
        self.events.mem.serial += 1;
        self.events_refresh();
    }

    /// The notes struck in loop `r` (none while the category is off): the devices', or the
    /// knocks.
    pub(in crate::app) fn events_loop_notes(&self, r: Region, knocks: bool) -> Vec<LoopNote> {
        if !self.events.mem.is_on(Cat::Notes) {
            return Vec::new();
        }
        let now = self.events.mem.clock.last().max(self.events.mem.newest().unwrap_or(0.0));
        self.events.mem.notes.in_loop(r, self.events_early(), now, |n| n.knock.is_some() == knocks)
    }

    /// The loop's notes made a part (see the module notes): the notes, and the part (none: plain
    /// notes, as long as the arrangement and on its start).
    fn events_notes_part(&self, r: Region, knocks: bool) -> (Vec<(NoteKey, u8)>, Option<settings::Part>) {
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let ticks = |b: f64| (b * tpq).round() as i64;
        let l = ticks(r.beats()).max(1);
        let total = self.studio.total_ticks();
        let keys: Vec<(NoteKey, u8)> = self
            .events_loop_notes(r, knocks)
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
    /// or in place of piano roll instrument `into`'s; or so its knocks. One undo step.
    pub(in crate::app) fn events_notes_apply(&mut self, into: Option<TrackId>, knocks: bool) {
        let Some(r) = self.events_sel() else { return };
        self.events.menu = false;
        let (notes, part) = self.events_notes_part(r, knocks);
        if notes.is_empty() {
            self.status = Some(("no notes in the loop".into(), Instant::now()));
            return;
        }
        let of = if knocks { self.events_knocked(r) } else { None };
        if knocks && of.is_none() {
            self.status = Some(("what was knocked is gone".into(), Instant::now()));
            return;
        }
        let res = match into {
            None => self.events_notes_new(&notes, part, of),
            Some(t) => self.events_notes_replace(t, &notes, part, knocks).map(|name| (t, name)),
        };
        match res {
            Ok((t, name)) => {
                self.say_lit(format!("{} {} → {name}", notes.len(), if knocks { "knocks" } else { "notes" }), vec![Mark::Track(t.0)], Vec::new());
                self.events_clear();
            }
            Err(e) => self.report(Err(e)),
        }
    }

    fn track_name(&self, t: TrackId) -> String {
        self.studio.engine.session().track(t).map(|x| x.name.clone()).unwrap_or_default()
    }

    /// The contraption the loop's last knock was on that is still there.
    fn events_knocked(&self, r: Region) -> Option<Device> {
        let early = self.events_early();
        let mut on: Vec<_> = self.events.mem.notes.ring.range(r.from - early, r.to - early).filter_map(|s| s.v.knock).collect();
        on.reverse();
        let there = |d: &Device| {
            let ch = self.channel_of_track(d.0);
            ch.is_some_and(|ch| self.con_info(super::super::contraption::Seat { ch, slot: d.1 }).is_some())
        };
        on.into_iter().map(|(t, slot)| (TrackId(t), slot)).find(there)
    }

    /// Whether track `t`'s instrument is a contraption.
    fn plays_contraption(&self, t: TrackId) -> bool {
        self.studio.instrument(t).is_some_and(|p| crate::mixer::BOTH.contains(&p.as_str()))
    }

    /// The piano roll instruments whose notes the loop's knocks may take the place of: those whose
    /// knocks strike what the loop's did, and those that play a contraption themselves.
    fn events_knockable(&self, r: Region) -> Vec<TrackId> {
        let linked = self.events_knocked(r).map(|d| self.studio.knock_tracks(d)).unwrap_or_default();
        self.studio.roll_tracks().into_iter().map(|i| i.track).filter(|t| linked.contains(t) || self.plays_contraption(*t)).collect()
    }

    /// A new piano roll instrument (as `add_roll_track` makes one) holding `notes`; `of`: silent, its
    /// notes knocks on that contraption, whatever the chords are.
    fn events_notes_new(&mut self, notes: &[(NoteKey, u8)], part: Option<settings::Part>, of: Option<Device>) -> Result<(TrackId, String), String> {
        let key = self.studio.gesture("events notes");
        let r = (|| -> Result<TrackId, String> {
            let t = match of {
                Some(d) => {
                    let t = self.studio.add_roll_track_named(&key, KNOCKS_TRACK, None)?;
                    self.studio.add_knock_track(&key, d, t)?;
                    t
                }
                None => self.studio.add_roll_track(&key, None)?,
            };
            self.studio.rolls.push(t);
            let mut tracks = self.projects.meta.tracks.clone();
            let mut st = settings::of(&tracks, t.0);
            (st.roll, st.roll_chords) = (true, true);
            if of.is_some() {
                st.chord_role = Some(Role::Ignore);
                st.midi = Some(settings::MidiSetting { internal: false, ..settings::MidiSetting::default() });
            }
            st.part = part;
            settings::put(&mut tracks, t.0, st);
            self.projects.set_tracks(tracks);
            let clip = self.studio.roll_tracks().into_iter().find(|i| i.track == t).ok_or("the new track has no clip")?.clip;
            self.studio.hold_part(&key, t, part)?;
            if of.is_some() {
                self.studio.add_knocks(&key, clip, notes)?;
            } else {
                self.studio.add_hand_notes(&key, clip, notes)?;
            }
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
        if of.is_some() {
            // Knocks are places, not pitches near the key: the lane opens on them.
            self.lane_control(t, crate::ui::piano_roll::LaneControl::Fit);
        }
        Ok((t, self.track_name(t)))
    }

    /// Piano roll instrument `t`'s notes replaced by `notes`, its part by `part` (as a replacing
    /// take's piece, see `roll_record::place_roll_selection`); `knocks`: they are a contraption's,
    /// and if the track plays one itself its notes go by place from now on.
    fn events_notes_replace(&mut self, t: TrackId, notes: &[(NoteKey, u8)], part: Option<settings::Part>, knocks: bool) -> Result<String, String> {
        let clip = self.studio.roll_tracks().into_iter().find(|i| i.track == t).ok_or("that piano roll instrument is gone")?.clip;
        let had = self.studio.parts.get(&t).copied();
        let gone: Vec<NoteKey> = self.studio.hand_notes_of(clip).iter().map(|n| n.0).collect();
        let own = knocks && self.plays_contraption(t);
        let key = self.studio.gesture("events notes");
        let res = (|| -> Result<(), String> {
            let (s, k) = (&mut self.studio, key.as_str());
            if own {
                s.set_param_of(k, t, "notes", BY_PLACE)?;
            }
            if part != had {
                s.hold_part(k, t, part)?;
            }
            s.delete_hand_notes(k, clip, &gone)?;
            if knocks { s.add_knocks(k, clip, notes) } else { s.add_hand_notes(k, clip, notes) }?;
            self.rerender(&key)?;
            let mut all = self.projects.meta.tracks.clone();
            let mut st = settings::of(&all, t.0);
            let role = if knocks { Some(Role::Ignore) } else { st.chord_role };
            if st.part == part && st.take.is_none() && st.chord_role == role {
                return Ok(());
            }
            st.chord_role = role;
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
        let Some(r) = self.events_sel() else { return Vec::new() };
        let m = |e: EventsMsg| Message::Events(e);
        // While a part plays: where the curves (and with a new part the chords) go.
        let mut items = self.events_scope_items(r);
        let scoped = !items.is_empty();
        if !scoped && !self.events_loop_steps(r).is_empty() {
            let names: Vec<&str> = self.projects.meta.sections.iter().map(|s| s.name.as_str()).collect();
            items.push(item(format!("chords → part {}", crate::model::sections::next_name(&names)), m(EventsMsg::ApplyChords), false));
        }
        if !self.events_loop_notes(r, true).is_empty() {
            items.push(item("knocks → new track", m(EventsMsg::KnocksNew), false));
            for t in self.events_knockable(r) {
                items.push(item(format!("knocks → replace in {}", self.track_name(t)), m(EventsMsg::KnocksReplace(t.0)), false));
            }
        }
        if !self.events_loop_notes(r, false).is_empty() {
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
