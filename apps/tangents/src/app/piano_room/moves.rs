//! Chords, keys and lines over the bars looped: what is chosen in the chord sheet transposes the
//! loop, as the chord field does a project's tracks (the arithmetic: `model::loop_moves`).
//!
//! **What moves.** The notes that start in the bars chosen to loop, a file's or what was played;
//! they stay as played ([`RoomState::timeline_notes`]), and are looked up as they are struck (the
//! playing thread asks the plan in [`super::sound::RoomLink`]) and as the roll shows them. The
//! loop goes on being the loop: notes chosen are neither captured nor cut.
//!
//! **What is chosen.** By hand, a chord and a key, for the whole loop or for the bars picked in
//! the roll's chord lane; or a progression row, a part or a structure, which runs on across the
//! loop's ends at its own length. While the loop plays a choice comes in at the next bar, else at
//! once. The hand takes over from a line, as in a project. "off" gives the loop back as played.
//!
//! **The key.** The room's own key, set in its panel, is what the loop's notes are taken to be
//! written in. The chord sheet's is where they are moved to; without a loop there is nothing to
//! move, and it is the room's. "follow chord sheet" (switched on by any change made in the sheet,
//! off by a key chosen in the panel) has the panel, the snap, the typed keys and the code go by
//! the key the sheet has sounding now.
//!
//! Another loop, or none, begins as it was played (following, in the key the sheet had).

use super::made::Bars;
use super::{RoomState, Tangents};
use crate::model::chords::{Abs, Field, Maps, Pick};
use crate::model::loop_moves::{Choice, Hand, Plan, Voice};
use crate::model::sections::{Section, Sounding, Step, named_next};
use crate::model::structures::Line;
use std::sync::Arc;

/// The bars looped, and how the timeline's time is counted in them (quarter notes).
#[derive(Debug, Clone)]
pub struct LoopBars {
    pub span: (f64, f64),
    pub bars: Bars,
    /// The first one's number, how many, their beats, a beat in quarters.
    pub first: i64,
    pub n: i64,
    num: f64,
    beat: f64,
}

impl LoopBars {
    fn new(span: (f64, f64), bars: Bars, (num, den): (u8, u8)) -> LoopBars {
        let first = bars.position(span.0 + 1e-6).0;
        let n = (bars.position(span.1 - 1e-6).0 + 1 - first).max(1);
        LoopBars { span, bars, first, n, num: f64::from(num.max(1)), beat: 4.0 / f64::from(den.max(1)) }
    }

    pub fn bar(&self) -> f64 {
        self.num * self.beat
    }

    pub fn beats(&self) -> f64 {
        self.n as f64 * self.bar()
    }

    /// Quarters into the loop at `t`, on the project's grid (none: outside it).
    fn place(&self, t: f64) -> Option<f64> {
        let (a, b) = self.span;
        (t >= a - 1e-6 && t < b - 1e-6).then(|| self.quarters(t).clamp(0.0, self.beats()))
    }

    fn quarters(&self, t: f64) -> f64 {
        let (k, into) = self.bars.position(t);
        let q = ((k - self.first) as f64 * self.num + into) * self.beat;
        // (To the tick, as a project made from these bars has it.)
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        (q * tpq).round() / tpq
    }

    /// The time `q` quarters into the loop.
    fn time(&self, q: f64) -> f64 {
        let beats = q / self.beat;
        let k = ((beats + 1e-6) / self.num).floor();
        self.bars.time(self.first + k as i64, beats - k * self.num).clamp(self.span.0, self.span.1)
    }

    /// The bar `t` falls in, among the loop's.
    fn bar_at(&self, t: f64) -> i64 {
        self.bars.position(t).0.clamp(self.first, self.first + self.n - 1)
    }
}

/// What the playing thread and the roll ask: the loop and what moves it.
#[derive(Debug, Clone)]
pub struct LoopPlan {
    pub at: LoopBars,
    pub plan: Plan,
}

impl LoopPlan {
    /// The pitch a note played at `pitch` from `start` to `end` sounds at, the loop gone round
    /// `wraps` times.
    pub fn heard(&self, pitch: u8, start: f64, end: f64, wraps: u64) -> u8 {
        let Some(q) = self.at.place(start) else { return pitch };
        let tick = |q: f64| (q * soundcraft_time::TICKS_PER_QUARTER as f64).round() as i64;
        let strong = Maps::strong(tick(q), tick(self.at.quarters(end) - q));
        self.plan.heard(pitch, wraps as f64 * self.at.beats() + q, strong)
    }
}

/// What the plan was made from: made again when it is another.
#[derive(Debug, Clone, PartialEq)]
struct Made {
    line: Option<Line>,
    beats: f64,
    steps: Vec<Step>,
    home: (u8, String),
    field: Field,
}

/// Which bars the loop was counted by.
#[derive(Debug, Clone, PartialEq)]
struct Counted {
    span: (f64, f64),
    clock: Option<super::metronome::Clock>,
    meter: (u8, u8),
    /// A map's beats: how many, the first and the last.
    map: Option<(usize, f64, f64)>,
}

/// The state (see the module notes).
#[derive(Debug, Default)]
pub struct Moves {
    pub hand: Hand,
    /// The line over the loop (the hand's choice waits under it).
    pub line: Option<Line>,
    /// The key the loop was played in, once another was chosen for it.
    home: Option<(u8, String)>,
    /// "follow chord sheet".
    pub follow: bool,
    /// The bar pressed in the chord lane, while it is dragged.
    press: Option<i64>,
    counted: Option<Counted>,
    made: Option<Made>,
    plan: Option<Arc<LoopPlan>>,
    wraps: u64,
    /// The key the snap goes by.
    key: Option<(u8, String)>,
    /// Whose bars these are (a file, a capture loaded).
    of: Option<(bool, Option<String>, Option<std::path::PathBuf>)>,
}

/// What a project made in the room takes along (see [`Tangents::room_along`]).
#[derive(Debug, Default)]
pub struct Along {
    pub pad: Vec<Abs>,
    pub parts: Vec<Section>,
    pub rows: Vec<crate::model::progressions::Progression>,
    pub structures: Vec<crate::model::structures::Structure>,
    pub field: Field,
    /// What plays there.
    pub playing: Option<Line>,
}

/// A stretch of the roll's chord lane.
#[derive(Debug, Clone, PartialEq)]
pub struct LaneBlock {
    pub from: f64,
    pub to: f64,
    pub words: String,
    /// None: off.
    pub ink: Option<iced::Color>,
    /// It sounds now.
    pub on: bool,
}

impl Moves {
    /// The loop's length in quarters (none: 0).
    pub fn loop_beats(&self) -> f64 {
        self.plan.as_ref().map_or(0.0, |p| p.at.beats())
    }
}

/// The chord lane: its blocks, the bars picked in it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lane {
    pub blocks: Vec<LaneBlock>,
    pub picked: Option<(f64, f64)>,
}

impl RoomState {
    /// The key the loop's notes are taken to be written in.
    pub fn home_key(&self) -> (u8, String) {
        self.moves.home.clone().unwrap_or_else(|| (self.root, self.scale.clone()))
    }

    /// The key the chord sheet has: the one chosen in it, else the loop's own.
    pub fn sheet_key(&self) -> (u8, String) {
        self.moves.hand.shown().key.clone().unwrap_or_else(|| self.home_key())
    }

    /// The room's key now: its own, or while it follows the chord sheet, the one sounding there.
    pub fn key_now(&self) -> (u8, String) {
        if !self.moves.follow {
            return (self.root, self.scale.clone());
        }
        match self.sounding() {
            Some(s) => (s.root, s.mode),
            None => self.sheet_key(),
        }
    }

    /// How often the loop has gone round.
    fn wraps(&self) -> u64 {
        self.file.as_ref().or(self.replay.as_ref()).map_or(0, |p| p.wraps())
    }

    /// Whether the loop plays.
    pub fn looping(&self) -> bool {
        self.file.as_ref().or(self.replay.as_ref()).is_some_and(|p| !p.paused())
    }

    /// The beat of the loop's song the playhead is at (outside the bars: their start), counted on
    /// as they go round.
    pub(super) fn song_beat(&self) -> f64 {
        let Some(p) = &self.moves.plan else { return 0.0 };
        self.wraps() as f64 * p.at.beats() + p.at.place(self.head()).unwrap_or(0.0)
    }

    /// What moves the loop now (none: no loop).
    pub fn sounding(&self) -> Option<Sounding> {
        self.moves.plan.as_ref().and_then(|p| p.plan.at(self.song_beat()).cloned())
    }

    pub fn line_on(&self) -> Option<Line> {
        self.moves.line
    }

    /// The line over the loop, and the beat of it that sounds.
    pub fn line_beat(&self) -> Option<(Line, f64)> {
        let (p, song) = (self.moves.plan.as_ref()?, self.song_beat());
        let v = p.plan.voice(song);
        v.line.filter(|l| self.moves.line == Some(*l)).map(|l| (l, v.run.phase(song)))
    }

    /// The pitch a note of the timeline shown sounds at this time round.
    pub fn heard(&self, pitch: u8, start: f64, end: f64) -> u8 {
        self.moves.plan.as_ref().map_or(pitch, |p| p.heard(pitch, start, end, self.wraps()))
    }

    /// The bars looped, counted as the timeline there is.
    fn loop_counted(&self) -> Option<Counted> {
        let span = self.loop_span()?;
        let clock = if self.shows_file() { None } else { self.grid_at(span.0) };
        let map = if self.shows_file() {
            let b = &self.timed.as_ref()?.beats;
            Some((b.len(), b.first()?.0, b.last()?.0))
        } else if clock.is_none() {
            let b = &self.found_map()?.beats;
            Some((b.len(), *b.first()?, *b.last()?))
        } else {
            None
        };
        Some(Counted { span, clock, meter: self.meter, map })
    }

    fn of_now(&self) -> (bool, Option<String>, Option<std::path::PathBuf>) {
        let file = self.shows_file();
        (file, self.loaded.as_ref().map(|p| p.to_string()), self.file_path.clone().filter(|_| file))
    }
}

impl Tangents {
    /// Whether what is chosen in the chord sheet moves a loop.
    pub(in crate::app) fn room_looped(&self) -> bool {
        self.super_in_room() && self.room.loop_span().is_some()
    }

    /// The hand's choice changed by `f`: a line gives way to it.
    fn room_choose(&mut self, f: impl Fn(&mut Choice)) {
        let home = (self.room.root, self.room.scale.clone());
        let m = &mut self.room.moves;
        m.line = None;
        m.hand.choose(f);
        if m.hand.keyed() {
            m.home.get_or_insert(home);
        } else if let Some(home) = m.home.take() {
            (self.room.root, self.room.scale) = home;
        }
        let m = &mut self.room.moves;
        m.follow = true;
        self.room_moves(true);
    }

    /// Chord `a` over the loop, or the bars picked.
    pub(in crate::app) fn room_chord(&mut self, a: Abs) {
        self.room_choose(|c| c.pick = Some(Pick::of_abs(a.clone())));
    }

    /// The loop (or the bars picked) as played.
    pub(in crate::app) fn room_off(&mut self) {
        self.room_choose(|c| *c = Choice::default());
    }

    pub(in crate::app) fn room_is_off(&self) -> bool {
        let m = &self.room.moves;
        m.line.is_none() && if m.hand.picked.is_some() { *m.hand.shown() == Choice::default() } else { m.hand.is_off() }
    }

    /// The key chosen in the chord sheet (see the module notes).
    pub(in crate::app) fn room_sheet_key(&mut self, key: (u8, String)) {
        if !crate::model::scales::is_mode(&key.1) {
            return;
        }
        if self.room.loop_span().is_none() {
            (self.room.root, self.room.scale) = key;
            self.room.moves.follow = true;
            self.room_key_changed();
            return;
        }
        // (A row plays on in it; a part and a structure have keys of their own.)
        let row = self.room.moves.line.filter(|l| matches!(l, Line::Row(_)));
        let home = self.room.home_key();
        let key = (key != home).then_some(key);
        self.room_choose(|c| c.key.clone_from(&key));
        if row.is_some() {
            self.room.moves.line = row;
            self.room_moves(true);
        }
    }

    /// A key chosen in the room's panel: it is the room's again, the loop as it is.
    pub(super) fn room_key_by_hand(&mut self, root: Option<u8>, scale: Option<String>) {
        let was = self.room.key_now();
        let own = (self.room.root, self.room.scale.clone());
        let r = &mut self.room;
        if r.moves.hand.keyed() {
            r.moves.home.get_or_insert(own);
        }
        r.moves.follow = false;
        r.root = root.unwrap_or(was.0) % 12;
        r.scale = scale.filter(|m| crate::model::scales::is_mode(m)).unwrap_or(was.1);
        self.room_moves(false);
        self.room_key_changed();
    }

    pub(super) fn room_follow_sheet(&mut self) {
        self.room.moves.follow = !self.room.moves.follow;
        self.room_key_changed();
    }

    /// `line` over the loop, from its next bar, or from its first with the loop started; it
    /// stops if it plays there.
    pub(in crate::app) fn room_line(&mut self, line: Line) {
        if self.room.moves.line == Some(line) {
            self.room.moves.line = None;
            self.room_moves(true);
            return;
        }
        if self.line_section(line).is_none() {
            return;
        }
        let m = &mut self.room.moves;
        (m.line, m.follow, m.hand.picked) = (Some(line), true, None);
        self.room_moves(true);
        if !self.room.looping()
            && let Some((from, _)) = self.room.loop_span()
        {
            self.room_loop_play(from);
        }
    }

    /// The bars looped play from `from`.
    pub(super) fn room_loop_play(&mut self, from: f64) {
        match &self.room.file {
            Some(f) => {
                f.seek(from);
                f.set_paused(false);
            }
            None => self.room_replay(from),
        }
        self.room_apply_loop();
    }

    /// What is chosen now, as a line of its own.
    fn room_wanted(&self, at: &LoopBars) -> (Option<Line>, Section) {
        let r = &self.room;
        if let Some(s) = r.moves.line.and_then(|l| self.room_section(l)) {
            return (r.moves.line, s);
        }
        let home = r.home_key();
        let steps = r.moves.hand.steps(at.first, at.n, at.bar(), (home.0, &home.1));
        (None, Section { id: 0, name: String::new(), beats: at.beats(), steps })
    }

    fn room_made(&self, at: &LoopBars) -> Made {
        let (line, s) = self.room_wanted(at);
        let field = crate::app::scoped::Scoped::alt(&self.projects).map(|p| p.meta.chords.clone()).unwrap_or_default();
        Made { line, beats: s.beats, steps: s.steps, home: self.room.home_key(), field }
    }

    /// `line` of the room's document (whether or not the chord sheet is open on it).
    fn room_section(&self, line: Line) -> Option<Section> {
        self.super_in_room().then(|| self.line_section(line)).flatten().or_else(|| {
            let made = self.room.moves.made.as_ref().filter(|m| m.line == Some(line))?;
            Some(Section { id: 0, name: String::new(), beats: made.beats, steps: made.steps.clone() })
        })
    }

    /// The plan kept as what is chosen says: each tick, and after a choice (`timed`: it waits for
    /// the next bar while the loop plays).
    pub(super) fn room_moves(&mut self, timed: bool) {
        let Some(counted) = self.room.loop_counted() else { return self.room_moves_end() };
        let of = self.room.of_now();
        if self.room.moves.of.as_ref().is_some_and(|was| *was != of) {
            self.room_moves_end();
        }
        self.room.moves.of = Some(of);
        let wraps = self.room.wraps();
        // As it was (nearly every tick).
        if let Some(p) = self.room.moves.plan.clone()
            && self.room.moves.counted.as_ref() == Some(&counted)
            && wraps >= self.room.moves.wraps
        {
            let due = p.plan.next.as_ref().is_some_and(|n| !self.room.looping() || self.room.song_beat() >= n.0 - 1e-6);
            if !due && self.room.moves.made.as_ref() == Some(&self.room_made(&p.at)) {
                self.room.moves.wraps = wraps;
                return self.room_key_follow();
            }
        }
        // The loop's own count.
        let mut changed = false;
        let old = self.room.moves.plan.take().map(Arc::unwrap_or_clone);
        let mut fresh = wraps < self.room.moves.wraps;
        self.room.moves.wraps = wraps;
        let at = match &old {
            Some(p) if self.room.moves.counted.as_ref() == Some(&counted) => p.at.clone(),
            was => {
                let Some((bars, meter)) = self.room_bars(counted.span) else { return self.room_moves_end() };
                let at = LoopBars::new(counted.span, bars, meter);
                changed = true;
                fresh |= was.as_ref().is_none_or(|w| (w.at.first, w.at.n) != (at.first, at.n) || (w.at.bar() - at.bar()).abs() > 1e-9);
                self.room.moves.counted = Some(counted);
                at
            }
        };
        if self.room.moves.line.is_some_and(|l| self.room_section(l).is_none()) {
            self.room.moves.line = None;
        }
        let made = self.room_made(&at);
        let line = made.line;
        let start = wraps as f64 * at.beats();
        let s = Section { id: 0, name: String::new(), beats: made.beats, steps: made.steps.clone() };
        let voice = |anchor: f64| Voice::new(line, &s, anchor, (made.home.0, &made.home.1), &made.field);
        let mut plan = match old {
            Some(p) => p.plan,
            None => {
                changed = true;
                Plan { now: voice(start), next: None }
            }
        };
        if fresh {
            // Begun again: whatever waited is in, from its beginning.
            plan = Plan { now: voice(start), next: None };
            changed = true;
        } else if self.room.moves.made.as_ref() != Some(&made) {
            let song = start + at.place(self.room.head()).unwrap_or(0.0);
            let other = self.room.moves.made.as_ref().is_none_or(|m| m.line != line) || (line.is_none() && timed);
            if other && self.room.looping() {
                let bar = start + (((song - start) + 1e-6) / at.bar()).floor() * at.bar() + at.bar();
                plan.land(song);
                plan.next = Some((bar, voice(if line.is_some() { bar } else { 0.0 })));
            } else if other {
                plan = Plan { now: voice(if line.is_some() { start } else { 0.0 }), next: None };
            } else {
                // The same line edited: on from the same place in it.
                match &mut plan.next {
                    Some((_, v)) => *v = voice(v.run.anchor),
                    None => plan.now = voice(plan.now.run.anchor),
                }
            }
            changed = true;
        }
        let p = Arc::new(LoopPlan { at, plan });
        self.room.moves.made = Some(made);
        self.room.moves.plan = Some(Arc::clone(&p));
        let song = self.room.song_beat();
        if p.plan.next.as_ref().is_some_and(|n| song >= n.0 - 1e-6 || !self.room.looping()) {
            let mut landed = LoopPlan::clone(&p);
            landed.plan.land(f64::INFINITY);
            self.room.moves.plan = Some(Arc::new(landed));
            changed = true;
        }
        if changed {
            self.room.link.set_moves(self.room.moves.plan.clone());
            // (A project about to take over begins with them.)
            if let Some((track, song)) = self.room.making.as_ref().and_then(super::handover::Making::takes_over) {
                self.room_tell_main(track, song);
            }
        }
        self.room_key_follow();
    }

    /// The loop begins again, on another player: the count with it.
    pub(super) fn room_moves_again(&mut self) {
        self.room.moves.wraps = u64::MAX;
        self.room_moves(false);
    }

    /// No loop: nothing is moved, the key the sheet's while the room follows it.
    pub(super) fn room_moves_end(&mut self) {
        self.room.link.set_moves(None);
        if self.room.moves.plan.is_none() && self.room.moves.hand.is_off() && self.room.moves.line.is_none() {
            return;
        }
        let r = &mut self.room;
        let key = r.sheet_key();
        let follow = r.moves.follow;
        r.moves = Moves { follow, ..Moves::default() };
        if follow && key != (r.root, r.scale.clone()) {
            (r.root, r.scale) = key;
        }
        self.room_key_changed();
    }

    /// The snap, the typed keys and the code go by the room's key as it is now.
    fn room_key_follow(&mut self) {
        let key = self.room.key_now();
        if self.room.moves.key.as_ref() != Some(&key) {
            self.room.moves.key = Some(key);
            self.room.apply_snap();
            self.room_code_follow();
        }
    }

    // ---- the chord lane --------------------------------------------------------------------

    /// The roll's chord lane (none: no loop).
    pub(super) fn room_lane(&self) -> Option<Lane> {
        let r = &self.room;
        let p = r.moves.plan.as_ref()?;
        let from = r.wraps() as f64 * p.at.beats();
        let song = r.song_beat();
        let home = r.home_key();
        let all = p.plan.stretches(from, from + p.at.beats());
        let keyed = all.iter().any(|s| s.2.key() != (home.0, home.1.as_str()));
        let voicing = r.moves.made.as_ref().map_or_else(|| Field::default().voicing, |m| m.field.voicing);
        let blocks = all
            .iter()
            .map(|(a, b, s)| LaneBlock {
                from: p.at.time(a - from),
                to: if b - from >= p.at.beats() - 1e-6 { p.at.span.1 } else { p.at.time(b - from) },
                words: crate::app::sections::stretch_words(s, voicing, keyed, Some((home.0, &home.1))),
                ink: self.stretch_ink(s, keyed),
                on: song >= a - 1e-6 && song < b - 1e-6,
            })
            .collect();
        let bar = |k: i64| p.at.time((k - p.at.first) as f64 * p.at.bar());
        let picked = r.moves.hand.picked.map(|(a, b)| (bar(a), if b + 1 >= p.at.first + p.at.n { p.at.span.1 } else { bar(b + 1) }));
        Some(Lane { blocks, picked })
    }

    /// The chord lane pressed or dragged at `t`: the bars picked there (the one picked alone,
    /// pressed again: none).
    pub(super) fn room_lane_press(&mut self, phase: super::roll::Phase, t: f64) {
        use super::roll::Phase;
        let Some(p) = &self.room.moves.plan else { return };
        let k = p.at.bar_at(t);
        let m = &mut self.room.moves;
        match phase {
            Phase::Press => {
                m.hand.picked = if m.hand.picked == Some((k, k)) { None } else { Some((k, k)) };
                m.press = m.hand.picked.map(|_| k);
            }
            Phase::Drag => {
                if let Some(from) = m.press {
                    m.hand.picked = Some((from.min(k), from.max(k)));
                }
            }
            Phase::Let => m.press = None,
        }
    }

    // ---- into a part, into a project -------------------------------------------------------

    /// What moves the loop now, as a part named after those of `all` (none: nothing does). A line
    /// is one too.
    pub(in crate::app) fn room_as_part(&self, all: &[Section]) -> Option<Section> {
        let p = self.room.moves.plan.as_ref()?;
        let (line, s) = self.room_wanted(&p.at);
        if line.is_none() && self.room.moves.hand.is_off() {
            return None;
        }
        Some(named_next(all, s.beats, s.steps))
    }

    /// What of the room's chords a project made here gets.
    pub(super) fn room_along(&self) -> Along {
        let Some(p) = crate::app::scoped::Scoped::alt(&self.projects) else { return Along::default() };
        let m = &p.meta;
        let mut parts = m.sections.clone();
        let hand = &self.room.moves.hand;
        let playing = match self.room.moves.line {
            Some(l) if matches!(l, Line::Part(_)) || hand.all.key.is_none() => Some(l),
            // (A row or a structure in another key than the project's: as a part, which has its.)
            _ => self.room_as_part(&parts).map(|new| {
                let id = new.id;
                parts.push(new);
                Line::Part(id)
            }),
        };
        Along { pad: m.scratchpad.clone(), parts, rows: m.progressions.clone(), structures: m.structures.clone(), field: m.chords.clone(), playing }
    }

    /// The project's player told what `track` plays when it takes over at song beat `song`.
    pub(super) fn room_tell_main(&mut self, track: soundcraft_engine::model::TrackId, song: f64) {
        let maps = self.room.moves.plan.as_ref().and_then(|p| p.plan.voice(song).maps_at(song).copied()).unwrap_or_else(Maps::identity);
        self.chords.tell_alone(Some((track, maps)));
    }

    /// How far into what moves it the loop is at song beat `song`.
    pub(super) fn room_into(&self, song: f64) -> f64 {
        self.room.moves.plan.as_ref().map_or(0.0, |p| p.plan.voice(song).run.phase(song + 1e-6))
    }

    /// The look's step (see `look_room`): the bars looped, IV over the first, V over the second.
    pub(super) fn look_room_chords(&mut self) -> bool {
        (self.room.root, self.room.scale) = (0, "major".into());
        (self.room.roll_colours, self.room.note_scale) = (true, Some(crate::model::note_colour::System::Fifths));
        self.room_moves(false);
        let Some(first) = self.room.moves.plan.as_ref().map(|p| p.at.first) else { return false };
        for (k, root) in [(first, 5), (first + 1, 7)] {
            self.room.moves.hand.picked = Some((k, k));
            self.room_chord(Abs { root, kind: crate::model::chords::Kind::Triad, stack: vec![0, 4, 7], implied: None });
        }
        self.room.moves.hand.picked = None;
        true
    }

    /// The part of the loop's chords as they are by hand, among the room's parts.
    pub(in crate::app) fn room_new_part(&mut self) {
        let Some(new) = self.room_as_part(&self.super_meta().sections) else { return };
        let words = format!("part {}", new.name);
        self.super_change(&words, |s| s.parts.push(new));
        self.status = Some((words, std::time::Instant::now()));
    }
}

#[cfg(test)]
mod tests;
