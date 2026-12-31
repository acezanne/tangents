//! The hand-over: "make project" lets the room's loop play on while the project is made, and
//! the project takes over on a loop boundary, in time, with no gap and nothing played twice.
//!
//! **Waiting.** The bars chosen loop on (started from their first bar when nothing played them).
//! The button reads "making…"; esc calls it off (the room loops on, the half-made project goes,
//! nothing is written, no `made` line). One step a tick: the project is built (see `made`), then
//! the project's player is given it (its instruments made, their states and samples loaded,
//! through the player's own `update_session`), its row mutes and shuffle in place.
//!
//! **The switch.** The room's loop is a file player stepping on the clock (`midi_play`): it says
//! where it had played to and when, so its next loop ends are known on the output clock
//! (`soundcraft_playback::clock`). The first end at least [`LEAD`] away (and the output's buffer
//! twice) is the switch: the room's loop is told to stop there (what is due before it is sent,
//! its notes let go, nothing after), the room's click to stop there, and the project's player
//! to start at the loop's first bar, looping the bars, heard from the moment the room's next
//! note would have been heard (`Player::play_at`: the room's MIDI is heard a device buffer and
//! the output latency after it is sent). When that moment comes the editor takes the project
//! as "new project" opens one, its player left playing, and the room slides away; the room's
//! piano rings out meanwhile (its notes were let go, its tails go on) and is freed when the
//! slide is over.
//!
//! **Otherwise** (the two players on different devices or rates, the loop not running): the
//! room stops at the loop's end and the project opens and plays from its first bar (said in the
//! status line).

use super::made::{self, Fitted, Take};
use super::{FilePlay, Tangents};
use crate::app::scoped::Scoped;
use crate::studio::Studio;
use soundcraft_engine::model::TrackId;
use std::time::Instant;

/// The least time from now to the switch (ns), besides two of the output's buffers.
pub const LEAD: u64 = 60_000_000;
/// The room's click stops this much before the switch (ns): its last beat is the loop's last.
const CLICK_EARLY: u64 = 3_000_000;

/// A project being made while the room loops on.
pub struct Making {
    pub take: Take,
    pub fitted: Fitted,
    /// Built (not opened yet), and its track.
    pub built: Option<(Studio, TrackId)>,
    /// The switch's output time, once the project's player waits for it.
    pub at: Option<u64>,
    /// Why the project opens at the loop's end instead (no switch in time).
    pub fallback: Option<String>,
    /// The beat of the loop's song (see `moves`) the switch is at.
    song: f64,
    /// The open project's shuffle, as it was (the players share one).
    swing: f32,
}

impl Making {
    /// The new track and the beat of the loop's song it goes on from, once its player waits.
    pub fn takes_over(&self) -> Option<(TrackId, f64)> {
        self.at?;
        self.built.as_ref().map(|b| (b.1, self.song))
    }
}

/// The room's loop on the output clock: where it had played to and when, its bars, speed and
/// the ends gone round.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopClock {
    pub ns: u64,
    pub played: f64,
    pub span: (f64, f64),
    pub speed: f64,
    pub wraps: u64,
}

impl LoopClock {
    /// When the loop's end number `wrap` (counted as `FilePlay::wraps` counts) is reached.
    pub fn end_ns(&self, wrap: u64) -> u64 {
        let (a, b) = self.span;
        let rounds = wrap.saturating_sub(self.wraps + 1) as f64;
        let secs = ((b - self.played).max(0.0) + rounds * (b - a)) / self.speed.max(1e-6);
        self.ns + (secs * 1e9).round() as u64
    }

    /// The first loop end at least `lead` ns after `now`: its number and when.
    pub fn next_end(&self, now: u64, lead: u64) -> (u64, u64) {
        let mut wrap = self.wraps + 1;
        while self.end_ns(wrap) < now.saturating_add(lead) && wrap < self.wraps + 10_000 {
            wrap += 1;
        }
        (wrap, self.end_ns(wrap))
    }
}

/// When a MIDI message sent to a player is heard after it is sent (ns): a device buffer (the
/// audio thread plays what arrived a buffer late, so it is never early) and the output latency.
pub fn heard_after(p: &soundcraft_playback::Player) -> u64 {
    let rate = f64::from(p.device_rate.max(1));
    let buffer = f64::from(p.device_buffer_running.or(p.device_buffer).unwrap_or(512));
    let late = p.reported_latency().map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(0));
    (buffer / rate * 1e9).round() as u64 + late
}

/// Whether the project's player can take over from the room's in time: one device, one rate.
pub fn same_output(room: &soundcraft_playback::Player, main: &soundcraft_playback::Player) -> Result<(), String> {
    if room.device_rate != main.device_rate {
        return Err(format!("the room plays at {} Hz, the project at {} Hz", room.device_rate, main.device_rate));
    }
    if room.device_name != main.device_name || room.silent != main.silent {
        return Err("the room and the project play on different outputs".into());
    }
    Ok(())
}

impl Tangents {
    /// The room's loop playing now (a file's or what was played, played again).
    fn room_loop(&self) -> Option<&FilePlay> {
        let r = &self.room;
        r.file.as_ref().or(r.replay.as_ref()).filter(|p| !p.paused())
    }

    /// The room's loop on the output clock (see [`LoopClock`]).
    pub(super) fn room_loop_clock(&self) -> Option<LoopClock> {
        let span = self.room.loop_span()?;
        let p = self.room_loop()?;
        let (played, ns) = p.seen();
        Some(LoopClock { ns, played, span, speed: p.speed(), wraps: p.wraps() })
    }

    /// "make project": the bars chosen loop on (from their first bar if nothing played them)
    /// while the project is made (see the module notes).
    pub(super) fn room_make(&mut self) {
        if self.room.making.is_some() {
            return;
        }
        let Some(take) = self.room_take() else { return };
        if self.room_loop().is_none() {
            let from = take.span.0;
            self.room_loop_play(from);
        }
        let fitted = made::fit(&take);
        let swing = Scoped::main(&self.studio).swing();
        self.room.making = Some(Making { take, fitted, built: None, at: None, fallback: None, song: 0.0, swing });
    }

    /// Upkeep while a project is made (each tick).
    pub(super) fn room_making_tick(&mut self) {
        if self.room.making.is_some() {
            let clock = self.room_loop_clock();
            self.room_making_step(soundcraft_playback::clock::now_ns(), clock);
        }
    }

    /// One step of the making at output time `now` with the room's loop at `clock` (see the
    /// module notes).
    pub(super) fn room_making_step(&mut self, now: u64, clock: Option<LoopClock>) {
        let Some((built, at, fallback)) = self.room.making.as_ref().map(|m| (m.built.is_some(), m.at, m.fallback.is_some())) else { return };
        if !built {
            let built = self.room_channel_now().ok_or_else(|| "the room has no sound".to_string()).and_then(|c| {
                let path = Scoped::main(&self.projects).store.as_ref().map_or_else(|| super::doc::ID.to_string(), |s| super::doc::dir(s).to_string_lossy().into_owned());
                let Some(m) = &self.room.making else { return Err("called off".into()) };
                made::build(&m.take, &m.fitted, &c, &path)
            });
            match built {
                Ok(b) => {
                    if let Some(m) = &mut self.room.making {
                        m.built = Some(b);
                    }
                }
                Err(e) => {
                    self.room.making = None;
                    self.status = Some((format!("no project made: {e}"), Instant::now()));
                }
            }
            return;
        }
        if at.is_none() && !fallback {
            let ready = match (Scoped::alt(&self.player), clock) {
                (Some(room), Some(c)) => same_output(room, Scoped::main(&self.player)).map(|()| c),
                (_, _) => Err("the loop is not playing".into()),
            };
            match ready {
                Ok(c) => self.room_arm(now, c),
                Err(why) => self.room_fall_back(why),
            }
            return;
        }
        match at {
            Some(at) if now >= at => self.room_switch(),
            Some(_) => {}
            None if self.room_loop().is_none() => self.room_fallback_open(),
            None => {}
        }
    }

    /// The project's player given the project, waiting for the switch at the first loop end far
    /// enough off; the room's loop and click told to stop there.
    fn room_arm(&mut self, now: u64, c: LoopClock) {
        let main = Scoped::main(&self.player);
        let rate = f64::from(main.device_rate.max(1));
        let buffer = f64::from(main.device_buffer_running.or(main.device_buffer).unwrap_or(512));
        let lead = LEAD + (2.0 * buffer / rate * 1e9) as u64;
        let (wrap, end) = c.next_end(now, lead);
        let at = end + Scoped::alt(&self.player).map_or(0, heard_after);
        let note_mutes = Scoped::main(&self.studio).note_mutes();
        let swing = Scoped::main(&self.studio).swing_arc();
        let Some((studio, track)) = self.room.making.as_mut().and_then(|m| m.built.as_mut()) else { return };
        let track = *track;
        studio.share_note_mutes(note_mutes);
        studio.share_swing(swing);
        let base = studio.base_drums;
        let mut mutes = studio.row_mutes_of(base);
        mutes[0] = true;
        studio.set_row_mutes_of(base, mutes);
        let (session, (from, to)) = (studio.engine.session_arc(), studio.loop_range());
        let p = Scoped::main(&self.player);
        p.stop();
        p.silence();
        p.close_editors();
        p.anew();
        // The chords as they are at the switch, there before its first note.
        let song = wrap as f64 * self.room.moves.loop_beats();
        self.room_tell_main(track, song);
        let p = Scoped::main(&self.player);
        p.update_session(session);
        p.play_at(from, None, Some(soundcraft_time::Range::new(from, to)), at);
        if let Some(l) = self.room_loop() {
            l.end_at_wrap(Some(wrap));
        }
        // The room's click ends there too (its beats given again with that end).
        self.room.click_until = Some(at.saturating_sub(CLICK_EARLY));
        self.room_click_sync();
        if let Some(m) = &mut self.room.making {
            (m.at, m.song) = (Some(at), song);
        }
    }

    /// No switch in time: the room's loop ends at its next end, then the project opens.
    fn room_fall_back(&mut self, why: String) {
        if let Some(l) = self.room_loop() {
            l.end_at_wrap(Some(l.wraps() + 1));
        }
        if let Some(m) = &mut self.room.making {
            m.fallback = Some(why);
        }
    }

    /// The switch is heard: the editor opens the project its player already plays.
    fn room_switch(&mut self) {
        let Some(Making { take, fitted, built: Some((studio, track)), song, .. }) = self.room.making.take() else { return };
        self.room.handing = Some(self.room_into(song));
        let r = self.room_open_made(studio, track, &take, &fitted);
        self.room.handing = None;
        if let Err(e) = r {
            self.status = Some((format!("no project made: {e}"), Instant::now()));
        }
    }

    /// The fall-back: the room's loop is over; the project opens and plays from its first bar.
    fn room_fallback_open(&mut self) {
        let Some(Making { take, fitted, built: Some((studio, track)), fallback, .. }) = self.room.making.take() else { return };
        self.room_click_stop();
        match self.room_open_made(studio, track, &take, &fitted) {
            Ok(_) => {
                super::super::loop_region::play_from(&self.player, &self.studio, 0);
                let why = fallback.unwrap_or_default();
                self.status = Some((format!("the project starts at its first bar ({why})"), Instant::now()));
            }
            Err(e) => self.status = Some((format!("no project made: {e}"), Instant::now())),
        }
    }

    /// Esc while making: called off. The room loops on; the project's player has the open
    /// project again; nothing was written.
    pub(super) fn room_making_cancel(&mut self) {
        let Some(m) = self.room.making.take() else { return };
        if let Some(l) = self.room_loop() {
            l.end_at_wrap(None);
        }
        if m.at.is_some() {
            let session = Scoped::main(&self.studio).engine.session_arc();
            let p = Scoped::main(&self.player);
            p.stop();
            p.silence();
            p.close_editors();
            p.anew();
            p.update_session(session);
            let s = Scoped::main(&self.studio);
            s.set_swing(m.swing);
            s.apply_row_mutes();
            // The open project's chords again.
            self.chords.tell_alone(None);
            self.apply_chords(false);
        }
        // The click again where the room's timeline is.
        if self.room.click_until.take().is_some() {
            self.room_click_sync();
        }
        self.status = Some(("making the project called off".into(), Instant::now()));
    }

    /// The look's steps (see `look_room`): a tune played on the metronome's bars at 96, bars 2
    /// and 3 chosen; `make`: as it is; `making`: "make project" pressed, the project built;
    /// `made`: the switch come (on a made-up loop clock), the editor showing the project.
    pub(super) fn look_room_make(&mut self, what: &str) -> bool {
        let r = &mut self.room;
        (r.metronome, r.clock_t0, r.code.bpm) = (true, 0.0, 96.0);
        let c = r.music();
        r.regions = super::grid::Regions::whole(Some(c));
        let beat = c.beat_len();
        let tune: [(f64, u8, f64); 14] = [
            (0.0, 48, 2.0), (0.0, 64, 1.0), (1.0, 67, 1.0), (2.0, 72, 1.5), (3.5, 71, 0.5),
            (4.0, 45, 2.0), (4.0, 69, 1.0), (5.0, 72, 1.0), (6.0, 76, 2.0),
            (8.0, 41, 2.0), (8.0, 65, 1.0), (9.0, 69, 1.0), (10.0, 72, 1.0), (11.0, 74, 1.0),
        ];
        r.roll.bars = (0..2)
            .flat_map(|k| tune.iter().map(move |&(b, p, len)| (b + 12.0 * f64::from(k), p, len)))
            .map(|(b, p, len)| super::roll::Bar { pitch: p, start: b * beat, end: Some((b + len) * beat), vel: 88 })
            .collect();
        (r.roll.lo, r.roll.hi) = (40.0, 78.0);
        r.time = (c.bar_start(6) + 0.3) as f32;
        (r.band, r.band_file) = (Some((c.bar_start(1), c.bar_start(3))), false);
        r.zoom = 70.0;
        r.view = Some(c.bar_start(2) + 0.6);
        if what == "piano-room:make" {
            return true;
        }
        self.room_make();
        let span = (c.bar_start(1), c.bar_start(3));
        let now = soundcraft_playback::clock::now_ns();
        let lc = LoopClock { ns: now, played: span.0, span, speed: 1.0, wraps: 0 };
        self.room_making_step(now, Some(lc));
        if what == "piano-room:making" {
            return true;
        }
        self.room_making_step(now, Some(lc));
        let Some(at) = self.room.making.as_ref().and_then(|m| m.at) else { return false };
        let (welcome, room) = (self.gallery.welcome.is_some(), self.room.open);
        self.room_making_step(at, None);
        self.slide_follow(welcome, room);
        self.room_free();
        self.slide = None;
        true
    }
}
