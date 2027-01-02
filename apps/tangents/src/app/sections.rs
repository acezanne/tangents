//! Song parts from the chord field: record a progression, keep a piece of it as a part (A, B,
//! C …), loop a part. The arithmetic is `model::sections` (in code "sections": "parts" already
//! names the piano roll's windows); the lane is auto-automate's (`ui::scope_lane`).
//!
//! **Recording.** With auto-automate on (the app does not have it for now: see
//! `autoauto::AUTO_AUTOMATE_AVAILABLE`), choosing a chord in the field (a click,
//! shift and a digit, a matrix cell) also opens a lane under the field, as wide as it, and
//! records the progression: every chord as it comes in (on the beat or bar the field's timing
//! waits for: that is when it is heard, so that is where it is drawn and kept), and the key and
//! scale changes made in the toolbar meanwhile (the modulations: they are heard at once). The
//! transport starts if it was stopped (the chord then comes in at once, on the playhead). The
//! lane draws each chord as a block in its root's note colour (off: a dotted empty stretch),
//! named where it fits, beats along its top, bars along its bottom, the whole take always across.
//!
//! **Stopping.** Space, the stop button at the lane's right, or a press in the lane (which then
//! picks at once). The pick is whole bars: from the bar the first chosen chord came in to the bar
//! line nearest the stop, at least a bar (see `model::sections::default_pick`). It loops at once
//! as a part would, in place against the song; press or drag in the upper half for beats, the
//! lower for bars, drag its handles (alt: freely) or its body. ✓ (enter) keeps it as the next
//! part (one undo step) and it plays on as that part; ✕ (esc) throws the take away: the chord
//! stays as last chosen. Choosing a chord while a pick waits starts a new take (the old one is
//! thrown away); choosing off ends the pick, thrown away.
//!
//! **Parts.** At the right of the chord row, one block each: its name over its progression (a
//! strip of its chords' colours, each as long as it lasts). A click plays it: it loops on its own
//! length, independent of the arrangement, which loops on underneath following its chords, keys
//! and scales. Playing, another part comes in at the next bar line (the field's timing: next
//! beat or now come in on the beat or at once, the part's bars then lined up with the song's);
//! stopped, at once, and the transport starts. The chord field shows the chord sounding; the
//! part shows its playhead. The ✕ beside the parts stops it: the chord field goes back to off
//! and the arrangement loops as it is. Choosing a chord by hand meanwhile stops the part too (and
//! starts a take). Right-click a part: rename, delete (undo steps). A part chosen when a
//! project is left is chosen when it opens again, the playhead where it was (see
//! [`Tangents::resume`]). "create mixdown" while a part plays renders one whole cycle of it (loops of
//! the arrangement until both end together, within a cap; see `app::export`), each change on
//! the sample the live player would put it on. A controller or a curve can choose the part too
//! (the matrix's "part" selector, see `chord_drive`): it never starts the transport.

use crate::ui::theme::{Ruled as _, Typeset as _};
use super::{Message, Tangents};
use crate::model::autoauto::{self as aa, Capture, Region, Unwrap};
use super::chord_auto::SetAt;
use crate::model::chord_params::{Over, Set};
use crate::model::chords::{self, Timing};
use crate::model::structures::{self, Line, PartRef};
use crate::model::sections::{self as sec, Fit, Run, Section, Sounding, Step, Turns};
use crate::state::Popup;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu;
use crate::ui::popover::{Align, anchored};
use crate::ui::scope_lane::{self, Body, ChordSpan, Lane, LaneInput};
use crate::ui::theme;
use iced::widget::{Row, button, column, container, mouse_area, row, space, stack, text, text_input, tooltip};
use iced::{Alignment, Element, Length, Task};
use std::time::{Duration, Instant};

/// The take's lane's height.
pub const LANE_H: f32 = 64.0;
/// A part block's height (the chord blocks' too).
pub const BLOCK_H: f32 = 28.0;
/// The ease of the time axis' rescaling (seconds), and the lane's sliding out.
const EASE: f64 = 0.12;
const OPEN: Duration = Duration::from_millis(200);
/// A part's next chord is told to the player this long before it comes in (seconds): more than
/// a frame or two, less than any chord lasts.
pub(super) const AHEAD: f64 = 0.15;
/// The rename field's id.
pub const NAME_ID: &str = "tangents-part-name";
/// The stop button's width beside the parts.
pub const CANCEL_W: f32 = 22.0;

#[derive(Debug, Clone)]
pub enum SectionMsg {
    /// The part in place i (from 0), or none, by its key (see `keys`).
    Key(Option<usize>),
    Lane(LaneInput),
    /// The take's stop button.
    Stop,
    Keep,
    Discard,
    /// A part's block: play it.
    Play(u64),
    /// A structure's block: play it.
    PlayStructure(u64),
    /// The ✕ beside the parts: the part stops, chords off.
    Cancel,
    /// A part's right-click menu.
    Menu(u64),
    Rename(u64),
    Name(String),
    NameDone,
    Delete(u64),
    /// A new part: the arrangement's length of the chord and the key there are now.
    New,
    /// A bar without a chord in the key there is now, at the end of this part.
    AddKey(u64),
}

/// Where a take is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Capturing,
    /// Stopped: its piece picked (or being picked) and heard.
    Picking,
}

/// A chord take (see the module notes).
pub struct ChordTake {
    /// The raster and the picks' room (its points only mark time).
    pub cap: Capture,
    /// What sounded from when, capture beats, ascending (the first at 0).
    pub steps: Vec<Step>,
    /// Where the first chord chosen came in (capture beats).
    pub first: Option<f64>,
    pub stage: Stage,
    pub region: Option<Region>,
    pub span: (f64, f64),
    pub head: Option<f64>,
    eased: Instant,
    pub opened: Instant,
    /// The song's beats counted straight on (capture beat 0 is `cap.origin` in it).
    song: Unwrap,
    drag_from: Option<Region>,
    dirty: bool,
    /// What the lane draws (made from the steps each tick).
    pub spans: Vec<ChordSpan>,
}

/// The id a progression row or a structure has as a [`Section`] (parts' start at 1): it plays and
/// is mixed down as a part does, but is none (see `super_matrix`).
pub const ROW_PART: u64 = 0;

/// A part (or a take's pick) cued to play: which part (none: the pick, or a progression row),
/// which line of the super matrix' (a row or a structure: see `super_matrix`), and how.
#[derive(Clone, Debug, PartialEq)]
pub struct Cued {
    pub id: Option<u64>,
    pub row: Option<Line>,
    pub run: Run,
}

impl Cued {
    /// It is `steps` over `beats` now, if it was not: on at the place in it reached at song beat
    /// `at` (none: it has not begun).
    fn run_on(&mut self, steps: &[Step], beats: f64, turns: &Turns, at: Option<f64>) {
        let r = &mut self.run;
        if r.steps == steps && (r.beats - beats).abs() <= 1e-9 && r.turns == *turns {
            return;
        }
        if let Some(beat) = at {
            r.anchor = beat - r.phase(beat);
        }
        (r.steps, r.beats) = (steps.to_vec(), beats.max(1e-9));
        r.turns.clone_from(turns);
    }

    /// The part playing in it at song beat `song` (a structure's: the one whose turn it is), and
    /// the beats since that began.
    pub fn part_at(&self, song: f64) -> Option<(u64, f64)> {
        self.id.map(|id| (id, song - self.run.anchor)).or_else(|| self.run.turn_at(song))
    }
}

/// What plays the chords (see the module notes).
pub struct Play {
    pub now: Cued,
    /// The part to come, from song beat `.0` on.
    pub next: Option<(f64, Cued)>,
    /// A take's pick heard (else a part).
    pub preview: bool,
    song: Unwrap,
    /// What the player was last told, and the song beat it comes in at while it waits.
    told: Option<Sounding>,
    pending: Option<f64>,
    /// The song beat the last change told comes in at (a lead-in never reaches back past it).
    came: f64,
    /// The song beat at the last tick (counted straight on), and whether the song played.
    pub beat: f64,
    was_playing: bool,
}

impl Play {
    fn at(&self, song: f64) -> Option<Sounding> {
        match &self.next {
            Some((from, c)) if song >= *from - 1e-9 => c.run.at(song).cloned(),
            _ => self.now.run.at(song).cloned(),
        }
    }

    fn next_change(&self, song: f64) -> f64 {
        let own = self.now.run.next_change(song);
        match &self.next {
            Some((from, _)) if *from > song + 1e-9 => own.min(*from),
            Some((_, c)) => c.run.next_change(song),
            None => own,
        }
    }

    /// The part playing at song beat `song`, and the beats since its first cycle began.
    pub fn part_at(&self, song: f64) -> Option<(u64, f64)> {
        let c = self.next.as_ref().filter(|n| song >= n.0 - 1e-9).map_or(&self.now, |n| &n.1);
        c.part_at(song)
    }

    /// The part to come: from which song beat, and what it is cued as there (another chosen, or
    /// a structure's next turn; the same one may begin again).
    pub fn part_next(&self) -> Option<(f64, Option<(u64, f64)>)> {
        let turn = self.now.run.next_turn(self.beat);
        match &self.next {
            Some((from, c)) if turn.is_none_or(|t| *from <= t + 1e-9) => Some((*from, c.part_at(*from))),
            _ => turn.map(|t| (t, self.now.part_at(t))),
        }
    }

    /// The progression row or structure heard (or coming), if any.
    pub fn row(&self) -> Option<Line> {
        self.next.as_ref().map_or(self.now.row, |n| n.1.row)
    }

    /// The progression row or structure heard at the last tick, and the beats since its first cycle began.
    pub fn row_now(&self) -> Option<(Line, f64)> {
        self.now.row.map(|id| (id, self.beat - self.now.run.anchor))
    }

    /// Progression row or structure `id` plays on as `steps` over `beats` from now (it was changed), at the
    /// place in it reached.
    fn row_changed(&mut self, id: Line, steps: &[Step], beats: f64, turns: &Turns) {
        let beat = self.beat;
        for (c, coming) in std::iter::once((&mut self.now, false)).chain(self.next.as_mut().map(|n| (&mut n.1, true))) {
            if c.row == Some(id) {
                c.run_on(steps, beats, turns, (!coming).then_some(beat));
            }
        }
    }

    /// Part `s` was changed (in the chord panel, by an undo): it plays on so, at the place in it
    /// reached.
    fn part_changed(&mut self, s: &Section) {
        let beat = self.beat;
        for (c, coming) in std::iter::once((&mut self.now, false)).chain(self.next.as_mut().map(|n| (&mut n.1, true))) {
            if c.id == Some(s.id) {
                c.run_on(&s.steps, s.beats, &Turns::new(), (!coming).then_some(beat));
            }
        }
    }

    /// The part heard (or coming), if any.
    pub fn part(&self) -> Option<u64> {
        self.next.as_ref().map_or(self.now.id, |n| n.1.id)
    }
}

#[derive(Default)]
pub struct SectionState {
    pub take: Option<ChordTake>,
    pub play: Option<Play>,
    /// What a part plays now, over the chord field's own choice (and the project key).
    pub sounding: Option<Sounding>,
    /// The part being renamed, and its name as typed.
    pub renaming: Option<(u64, String)>,
    /// What plays is noted in the project (see [`Tangents::note_left_off`]): from when the window
    /// has opened it (the command line only reads what was noted).
    pub noted: bool,
    /// A progression row brought back with the project, waiting for the song to start (else a
    /// stop ends a row).
    pub row_waits: bool,
    /// Tests: the free clock's sample now, the song as if playing.
    pub fake: Option<i64>,
}

/// A chord's root (pitch class) and name as the lane and the parts show it: the numeral of a
/// basic chord, else its name (none: off).
pub fn sounding_words(s: &Sounding, voicing: chords::Voicing) -> (Option<u8>, String) {
    let Some(p) = &s.pick else { return (None, "off".into()) };
    // A scratchpad chord: its numeral in the part's key where it has one, else its symbol.
    if let Some(a) = &p.abs {
        let words = chords::Scale::of(s.root, &s.mode).and_then(|sc| a.numeral(&sc)).unwrap_or_else(|| a.name().unwrap_or_else(|| a.symbol()));
        return (Some(a.root), words);
    }
    match chords::realise(p, s.root, &s.mode, voicing) {
        Some((scale, c)) => {
            let name = if c.kind == chords::Kind::Triad { scale.numeral(c.degree) } else { c.name.clone().unwrap_or_else(|| scale.numeral(c.degree)) };
            (Some(scale.pc(c.degree as i64)), name)
        }
        None => (None, "?".into()),
    }
}

/// A key and scale in words: "g major", "eb minor".
pub fn key_words((root, mode): (u8, &str)) -> String {
    let flats = crate::model::harmony::flat_key(root, mode);
    format!("{} {mode}", crate::model::harmony::pc_name(root, flats))
}

/// A stretch of a line in words: its chord, with its key where that is not the line's `first`; the
/// chords off, its key where the line says its keys (`keyed`, see `sections::in_keys`), else "off".
pub fn stretch_words(s: &Sounding, voicing: chords::Voicing, keyed: bool, first: Option<(u8, &str)>) -> String {
    if s.pick.is_none() && keyed {
        return key_words(s.key());
    }
    let (_, name) = sounding_words(s, voicing);
    if first.is_some_and(|k| k != s.key()) { format!("{name} · {}", key_words(s.key())) } else { name }
}

impl Tangents {
    /// The chord take's pick, kept at a press (see `quick_tool`).
    pub(super) fn take_pick(&self) -> Option<super::quick_tool::Pick> {
        self.sections.take.as_ref().map(|t| (t.region, t.drag_from, t.dirty, None))
    }

    /// The chord take's pick as kept (see `quick_tool`).
    pub(super) fn take_pick_back(&mut self, p: Option<super::quick_tool::Pick>) {
        if let (Some(t), Some((region, drag_from, dirty, _))) = (self.sections.take.as_mut(), p) {
            (t.region, t.drag_from, t.dirty) = (region, drag_from, dirty);
        }
    }

    // ---- the clock ------------------------------------------------------------------------

    /// Whether the song plays (tests: a made-up clock).
    pub(super) fn sec_playing(&self) -> bool {
        self.sections.fake.is_some() || self.player.is_playing()
    }

    /// The free clock's sample now.
    pub(super) fn sec_free(&self) -> i64 {
        self.sections.fake.unwrap_or_else(|| self.player.free_position())
    }

    /// The free clock's sample and the timeline's, of one moment: read one after the other, the
    /// audio thread may play a block in between.
    pub(super) fn sec_clocks(&self) -> (i64, i64) {
        let read = || (self.sec_free(), self.timeline_now());
        let mut was = read();
        for _ in 0..8 {
            let now = read();
            if now == was {
                break;
            }
            was = now;
        }
        was
    }

    /// The song's beat now (within its loop).
    pub(super) fn sec_beat(&self) -> f64 {
        self.beat_at(self.timeline_now())
    }

    /// The song's beat (within its loop) at sample `pos` of the timeline.
    fn beat_at(&self, pos: i64) -> f64 {
        self.studio.ticks_at(pos) as f64 / soundcraft_time::TICKS_PER_QUARTER as f64
    }

    /// The arrangement loop's length, beats.
    pub(super) fn loop_beats(&self) -> f64 {
        let (a, b) = self.studio.loop_range();
        (self.studio.ticks_at(b) - self.studio.ticks_at(a)) as f64 / soundcraft_time::TICKS_PER_QUARTER as f64
    }

    /// Beats from now until free-clock sample `at` (none: now).
    pub(super) fn beats_until(&self, at: Option<i64>) -> f64 {
        at.map_or(0.0, |at| ((at - self.sec_free()) as f64 / self.samples_per_beat().max(1.0)).max(0.0))
    }

    /// What the chord field and the key make sound now, by hand.
    pub(super) fn hand_sounding(&self) -> Sounding {
        let (root, mode) = self.hand_key();
        Sounding { pick: self.projects.meta.chords.pick.clone(), root, mode, own: None }
    }

    /// The part playing or coming, if any.
    pub(super) fn part_playing(&self) -> Option<u64> {
        self.sections.play.as_ref().filter(|p| !p.preview).and_then(Play::part)
    }

    /// The progression row or structure the chords follow, if one plays with the song.
    pub(super) fn row_driving(&self) -> Option<Line> {
        self.sections.play.as_ref().filter(|p| !p.preview).and_then(Play::row)
    }

    /// Progression row or structure `row`, as `s` (its id [`ROW_PART`]), plays with the song as a part does;
    /// the chord chosen by hand stays chosen under it. `at_once`: from the bar line just
    /// passed (the song has only started), else by the chords' timing.
    pub(super) fn row_play_with(&mut self, row: Line, s: &Section, at_once: bool) {
        if self.sections.take.is_some() {
            self.take_close();
        }
        // A part playing gives way (the hand's chord is off under it).
        let before = self.hand_sounding();
        self.play_cued(s, Some(row), before, at_once);
    }

    /// The row's chords as they are now (it, or the key, changed while it plays).
    pub(super) fn row_play_changed(&mut self, row: Line, s: &Section) {
        let turns = self.line_turns(row);
        if let Some(p) = &mut self.sections.play {
            p.row_changed(row, &s.steps, s.beats, &turns);
        }
    }

    /// The row stops: the chord chosen by hand (or none) again, at its next beat or bar.
    pub(super) fn row_play_stop(&mut self) {
        if self.row_driving().is_some() {
            self.sections.play = None;
            self.sections.sounding = None;
            self.apply_chords(true);
        }
    }

    // ---- left and opened again ---------------------------------------------------------------

    /// What plays the chords with the song now, where the playhead is, and the 3D view that
    /// floats, noted in the project.
    pub(super) fn note_left_off(&mut self) {
        if !self.sections.noted {
            return;
        }
        let playing = self.part_playing().map(Line::Part).or_else(|| self.row_driving());
        let playhead = self.studio.ticks_at(self.timeline_now()).max(0);
        self.projects.set_left_off(playing, playhead);
        let floating = self.floating_now();
        self.projects.set_floating(floating);
    }

    /// The project just opened as it was left: the playhead where it was, and the part, row or
    /// structure that played (one since gone: none) chosen again, so play sounds as it would have
    /// after a stop there.
    pub(super) fn resume(&mut self) {
        self.sections.noted = true;
        self.player.locate(self.studio.samples_at(self.projects.meta.playhead.max(0)));
        let Some(line) = self.projects.meta.playing else { return };
        let Some(s) = self.line_section(line) else { return };
        let row = (!matches!(line, Line::Part(_))).then_some(line);
        self.sections.row_waits = matches!(line, Line::Row(_));
        self.play_cued(&s, row, self.hand_sounding(), false);
    }

    /// The project just handed over by the piano room, playing: its line goes on `into` beats
    /// into it from the project's first bar.
    pub(super) fn resume_handed(&mut self, into: f64) {
        self.sections.noted = true;
        let Some(line) = self.projects.meta.playing else { return };
        let Some(s) = self.line_section(line) else { return };
        let row = (!matches!(line, Line::Part(_))).then_some(line);
        self.play_cued_at(&s, row, self.hand_sounding(), true, Some(-into));
    }

    // ---- recording ------------------------------------------------------------------------

    /// A chord chosen by hand is about to be told: a part playing stops (the hand takes over).
    pub(super) fn sections_hand(&mut self) {
        // So does the events lane's loop heard (a preview with no take: see `events::preview`).
        let take = self.sections.take.is_some();
        if self.sections.play.as_ref().is_some_and(|p| !p.preview || !take) {
            self.sections.play = None;
            self.sections.sounding = None;
        }
    }

    /// A chord was chosen by hand (`chord`: a chord, else off), coming in at free-clock sample
    /// `at` (none: at once); `before` sounded until then. A take starts (when `begin`: a
    /// controller's choice never starts one), records it, or (a pick waiting) makes way.
    pub(super) fn sections_chosen(&mut self, chord: bool, at: Option<i64>, before: Sounding, begin: bool) {
        match self.sections.take.as_ref().map(|t| t.stage) {
            None if chord && begin && self.auto_on() => self.take_begin(at, before),
            None => {}
            Some(Stage::Capturing) => {
                let b = self.take_beat() + self.beats_until(at);
                let now = self.hand_sounding();
                if let Some(t) = &mut self.sections.take {
                    chord_at(&mut t.steps, b, now);
                    t.first.get_or_insert(b);
                }
                self.take_spans();
            }
            Some(Stage::Picking) => {
                self.take_close();
                self.apply_chords(false);
                if chord && begin && self.auto_on() {
                    self.take_begin(at, before);
                }
            }
        }
    }

    /// The key or scale changed: a take records the modulation at once.
    pub(super) fn sections_key(&mut self) {
        if !self.sections.take.as_ref().is_some_and(|t| t.stage == Stage::Capturing) {
            return;
        }
        let b = self.take_beat();
        let (root, mode) = self.hand_key();
        if let Some(t) = &mut self.sections.take {
            key_at(&mut t.steps, b, root, &mode);
        }
        self.take_spans();
    }

    /// A take begins now (the transport starting if stopped), its chord coming in at `at`.
    fn take_begin(&mut self, at: Option<i64>, before: Sounding) {
        if !self.sec_playing() && self.sections.fake.is_none() {
            self.toggle_play();
        }
        let until = self.beats_until(at);
        let pos = self.sec_beat();
        let mut song = Unwrap::new(self.lap_beats());
        let origin = song.beats(pos);
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let (bar, beat) = (self.studio.ticks_per_bar() as f64 / tpq, self.studio.ticks_per_beat() as f64 / tpq);
        let mut cap = Capture::new(1, [0.0; 2], origin, true, self.arrangement_beats(), bar, beat);
        cap.push(0.0, [0.0; 2]);
        let mut steps = vec![Step { at: 0.0, sound: before }];
        chord_at(&mut steps, until, self.hand_sounding());
        let now = Instant::now();
        self.sections.take = Some(ChordTake {
            span: cap.span(),
            cap,
            steps,
            first: Some(until),
            stage: Stage::Capturing,
            region: None,
            head: Some(0.0),
            eased: now,
            opened: now,
            song,
            drag_from: None,
            dirty: false,
            spans: Vec::new(),
        });
        self.take_spans();
    }

    /// What the lane draws, from the take's steps: each chord to the next (the last to the
    /// take's end), named, in its colour; a modulation named with its key.
    fn take_spans(&mut self) {
        let Some(t) = &self.sections.take else { return };
        let voicing = self.chord_set().voicing;
        let first_key = t.steps.first().map(|s| (s.sound.root, s.sound.mode.clone()));
        let home = self.studio.key();
        let keyed = sec::in_keys(t.steps.iter().map(|s| &s.sound), (home.0, &home.1));
        let end = t.cap.end().max(t.head.unwrap_or(0.0));
        let spans: Vec<ChordSpan> = t
            .steps
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let name = stretch_words(&s.sound, voicing, keyed, first_key.as_ref().map(|k| (k.0, k.1.as_str())));
                let tones = self.sounding_tones(&s.sound);
                ChordSpan { from: s.at, to: t.steps.get(i + 1).map_or(end, |n| n.at), ink: self.stretch_ink(&s.sound, keyed), name, tones }
            })
            .collect();
        if let Some(t) = &mut self.sections.take {
            t.spans = spans;
        }
    }

    /// The take's beat now (capture beats; stopped: its end).
    fn take_beat(&mut self) -> f64 {
        let pos = self.sec_beat();
        let Some(t) = &mut self.sections.take else { return 0.0 };
        if t.stage != Stage::Capturing {
            return t.cap.end();
        }
        t.song.beats(pos) - t.cap.origin
    }

    /// Recording stops: the take is the lane's, its whole bars picked and heard.
    fn take_stop(&mut self) {
        let end = self.take_beat();
        let hand = self.hand_sounding();
        let Some(t) = self.sections.take.as_mut().filter(|t| t.stage == Stage::Capturing) else { return };
        t.cap.push(end.max(t.cap.end()), [0.0; 2]);
        // A chord still waiting for its bar never sounded in the take.
        let end = t.cap.end();
        t.steps.retain(|s| s.at <= end + 1e-9);
        if t.steps.is_empty() {
            t.steps.push(Step { at: 0.0, sound: hand });
        }
        let Some(t) = &mut self.sections.take else { return };
        t.stage = Stage::Picking;
        t.head = None;
        let r = sec::default_pick(&t.cap, t.first.filter(|f| *f <= end + 1e-9));
        // The last chord holds to the pick's end.
        t.cap.push(r.to, [0.0; 2]);
        t.region = Some(r);
        self.take_spans();
        self.take_preview();
    }

    /// The pick heard: it loops in place against the song, as a part.
    fn take_preview(&mut self) {
        let playing = self.sec_playing();
        let Some(t) = &mut self.sections.take else { return };
        t.dirty = false;
        let Some(r) = t.region else { return };
        let run = Run { steps: sec::from_take(&t.steps, r), beats: r.beats().max(1e-9), anchor: t.cap.origin + r.from, turns: Turns::new() };
        let song = t.song;
        self.sections.play = Some(Play {
            now: Cued { id: None, row: None, run },
            next: None,
            preview: true,
            song,
            told: None,
            pending: None,
            came: 0.0,
            beat: 0.0,
            was_playing: playing,
        });
        self.play_tick();
    }

    /// The events lane's loop's chords heard (see `events::preview`): `(steps, beats, at)` loop
    /// from song beat `at` on, as a take's pick does; None stops them (the hand's chord again).
    /// Never over a chord take or a part playing. Whether they play.
    pub(super) fn events_chords_heard(&mut self, run: Option<(Vec<Step>, f64, f64)>) -> bool {
        if self.sections.take.is_some() || self.sections.play.as_ref().is_some_and(|p| !p.preview) {
            return false;
        }
        let Some((steps, beats, anchor)) = run else {
            if self.sections.play.take().is_some() {
                self.sections.sounding = None;
                self.apply_chords(false);
            }
            return false;
        };
        let playing = self.sec_playing();
        let run = Run { steps, beats: beats.max(1e-9), anchor, turns: Turns::new() };
        self.sections.play = Some(Play {
            now: Cued { id: None, row: None, run },
            next: None,
            preview: true,
            song: Unwrap::new(self.lap_beats()),
            told: None,
            pending: None,
            came: 0.0,
            beat: 0.0,
            was_playing: playing,
        });
        self.play_tick();
        true
    }

    /// ✓: the pick becomes the next part (one undo step) and plays on as it.
    fn take_keep(&mut self) {
        let Some(t) = &self.sections.take else { return };
        let (Stage::Picking, Some(r)) = (t.stage, t.region) else { return };
        let steps = sec::from_take(&t.steps, r);
        let (id, name) = self.new_part(r.beats(), steps);
        self.sections.take = None;
        if let Some(p) = &mut self.sections.play {
            p.preview = false;
            p.now.id = Some(id);
        }
        // The hand's chord is off under the part.
        self.chords_off_quietly();
        self.status = Some((format!("kept as part {name}"), Instant::now()));
    }

    /// ✕: the take thrown away; the chord as last chosen.
    fn take_discard(&mut self) {
        if self.sections.take.is_none() {
            return;
        }
        self.take_close();
        self.apply_chords(false);
        self.status = Some(("take thrown away".into(), Instant::now()));
    }

    /// The take and its pick's sound gone (the caller tells the player).
    fn take_close(&mut self) {
        self.sections.take = None;
        if self.sections.play.as_ref().is_some_and(|p| p.preview) {
            self.sections.play = None;
            self.sections.sounding = None;
        }
    }

    /// Space taken by a movement or a take on its way (it stops; the arrangement plays on).
    pub(super) fn space_taken(&mut self) -> bool {
        self.move_space() || self.rec_space() || self.sections_space()
    }

    /// Escape taken by a take (audio, piano roll or chords) or a part's rename.
    pub(super) fn lane_escape(&mut self) -> bool {
        self.rec_escape() || self.sections_escape() || self.events_escape() || self.bars_escape()
    }

    /// Space: a take recording stops. Whether it took the key.
    pub(super) fn sections_space(&mut self) -> bool {
        if !self.sections.take.as_ref().is_some_and(|t| t.stage == Stage::Capturing) {
            return false;
        }
        self.take_stop();
        true
    }

    /// Enter: a picked take kept. Whether it took the key.
    pub(super) fn sections_enter(&mut self) -> bool {
        if !self.sections.take.as_ref().is_some_and(|t| t.stage == Stage::Picking) {
            return false;
        }
        self.take_keep();
        true
    }

    /// Escape: a rename called off, else a take thrown away. Whether it took the key.
    pub(super) fn sections_escape(&mut self) -> bool {
        if self.sections.renaming.take().is_some() {
            return true;
        }
        if self.sections.take.is_none() {
            return false;
        }
        self.take_discard();
        true
    }

    fn take_input(&mut self, input: LaneInput) {
        let Some(t) = &self.sections.take else { return };
        if t.stage == Stage::Capturing && matches!(input, LaneInput::Pick { .. }) {
            self.take_stop();
        }
        let Some(t) = self.sections.take.as_mut().filter(|t| t.stage == Stage::Picking) else { return };
        match input {
            LaneInput::Hover(_) | LaneInput::Scroll(_) | LaneInput::Now | LaneInput::Idle(_) => {}
            LaneInput::Release => {
                t.drag_from = None;
                if t.dirty {
                    self.take_preview();
                }
            }
            LaneInput::Pick { a, b, bars } => {
                let unit = if bars { t.cap.bar } else { t.cap.beat };
                t.region = Some(aa::span_pick(&t.cap, a, b, unit));
                t.dirty = true;
            }
            LaneInput::Grip { grip, to, free } => {
                let Some(r) = t.region else { return };
                let r = if grip == aa::Grip::Body { *t.drag_from.get_or_insert(r) } else { r };
                t.region = Some(aa::moved(&t.cap, r, grip, to, free));
                t.dirty = true;
            }
        }
    }

    // ---- parts ----------------------------------------------------------------------------

    /// A new part of `beats` with `steps` (one undo step), named next: its id and name.
    pub(super) fn new_part(&mut self, beats: f64, steps: Vec<Step>) -> (u64, String) {
        let (all, id, name) = self.with_part(beats, steps);
        self.put_sections(&format!("part {name}"), all);
        (id, name)
    }

    /// The parts with a new one of `beats` with `steps`, named next: its id and name. (Not the
    /// id of a part deleted that a row could still be tied to: see `SectionMsg::Delete`.)
    pub(super) fn with_part(&self, beats: f64, steps: Vec<Step>) -> (Vec<Section>, u64, String) {
        let mut all = self.projects.meta.sections.clone();
        let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
        let name = sec::next_name(&names);
        let id = all.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        all.push(Section { id, name: name.clone(), beats, steps });
        (all, id, name)
    }

    /// The parts as `all`, one undo step `label`.
    fn put_sections(&mut self, label: &str, all: Vec<Section>) {
        let key = self.studio.gesture(label);
        self.projects.set_sections(all);
        let mark = self.new_mark();
        let r = self.mark_settings(&key, mark);
        self.studio.end_gesture();
        self.report(r);
    }

    /// The chord field off and in the project's key in the file, without telling the player (a part plays over it).
    fn chords_off_quietly(&mut self) {
        let mut field = self.projects.meta.chords.clone();
        (field.pick, field.key) = (None, None);
        self.projects.set_chords(field);
    }

    /// The part `id` (none: off) chosen by a controller (see `chord_drive`): it plays as a
    /// click on its block plays it, but the transport is not started; off stops the one
    /// playing.
    pub(super) fn part_by_control(&mut self, id: Option<u64>) {
        match id {
            None if self.part_playing().is_some() => self.part_cancel(),
            None => {}
            Some(id) if self.part_playing() != Some(id) => self.part_play_with(id, false),
            Some(_) => {}
        }
    }

    /// Part `id` plays (see the module notes).
    fn part_play(&mut self, id: u64) {
        self.part_play_with(id, true);
    }

    /// Part `id` plays; `start`: the transport starts if stopped.
    fn part_play_with(&mut self, id: u64, start: bool) {
        let Some(s) = self.projects.meta.sections.iter().find(|s| s.id == id).cloned() else { return };
        if self.sections.take.is_some() {
            self.take_close();
        }
        let before = self.hand_sounding();
        self.chords_off_quietly();
        let playing = self.sec_playing();
        self.play_cued(&s, None, before, false);
        if start && !playing && self.sections.fake.is_none() {
            self.toggle_play();
        }
    }

    /// Structure `id` plays with the song as a part does (its parts' changes one after the other;
    /// see `super_structures`), the transport starting if stopped.
    fn structure_play(&mut self, id: u64) {
        let line = Line::Structure(id);
        let Some(s) = self.line_section(line) else { return };
        self.view.popup = None;
        self.super_ui.solo = None;
        self.chord_preview_stop();
        let playing = self.sec_playing();
        self.row_play_with(line, &s, false);
        if !playing && self.sections.fake.is_none() {
            self.toggle_play();
        }
    }

    /// Whether something in the lane's right plays: a part, a row or a structure (its ✕ shows).
    pub(super) fn parts_playing(&self) -> bool {
        self.part_playing().is_some() || self.row_driving().is_some()
    }

    /// The beats until the part, row or structure cued comes in (none waiting: 0).
    pub(super) fn parts_wait(&self) -> f64 {
        self.sections.play.as_ref().and_then(|p| p.next.as_ref().map(|n| (n.0 - p.beat).max(0.0))).unwrap_or(0.0)
    }

    /// Part `s` (or, with `row`, that progression row or structure) cued: at the chords' timing
    /// while the song plays, on the bar line there when it does not (or `at_once`); `before`
    /// holds until then.
    fn play_cued(&mut self, s: &Section, row: Option<Line>, before: Sounding, at_once: bool) {
        self.play_cued_at(s, row, before, at_once, None);
    }

    /// The same; `begun`: the song beat its cycle began at, where it goes on from another player.
    fn play_cued_at(&mut self, s: &Section, row: Option<Line>, before: Sounding, at_once: bool, begun: Option<f64>) {
        let playing = self.sec_playing();
        let pos = self.sec_beat();
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let (bar, beat) = (self.studio.ticks_per_bar() as f64 / tpq, self.studio.ticks_per_beat() as f64 / tpq);
        let timing = self.timing_of(s.steps.first().map(|s| &s.sound));
        let loop_len = self.lap_beats();
        let mut play = self.sections.play.take().filter(|p| !p.preview).unwrap_or_else(|| {
            // Until it comes in, what the hand chose holds.
            let hold = Run { steps: vec![Step { at: 0.0, sound: before }], beats: 1e9, anchor: 0.0, turns: Turns::new() };
            Play { now: Cued { id: None, row: None, run: hold }, next: None, preview: false, song: Unwrap::new(loop_len), told: None, pending: None, came: 0.0, beat: 0.0, was_playing: playing }
        });
        let song = play.song.beats(pos);
        let bar_line = ((song + 1e-9) / bar).floor() * bar;
        let (anchor, from) = if !playing || at_once {
            (bar_line, song)
        } else {
            match timing {
                Timing::Bar => (bar_line + bar, bar_line + bar),
                Timing::Beat => (bar_line, ((song + 1e-9) / beat).floor() * beat + beat),
                Timing::Now => (bar_line, song),
            }
        };
        let anchor = begun.unwrap_or(anchor);
        let turns = row.map(|l| self.line_turns(l)).unwrap_or_default();
        let cued = Cued { id: row.is_none().then_some(s.id), row, run: Run { turns, ..Run::of(s, anchor) } };
        if from <= song + 1e-9 {
            play.now = cued;
            play.next = None;
            play.told = None;
            play.pending = None;
        } else {
            play.next = Some((from, cued));
        }
        play.preview = false;
        self.sections.play = Some(play);
        self.play_tick();
    }

    /// The part stops: the chord field off (at its next beat or bar), the arrangement as it is.
    fn part_cancel(&mut self) {
        if self.sections.take.is_some() {
            self.take_close();
        }
        self.sections.play = None;
        self.sections.sounding = None;
        self.chords_off_quietly();
        self.apply_chords(true);
    }

    /// Each tick: what plays told to the player a little ahead of when it comes in (ahead of
    /// its lead-in, with one: see `model::chords::lead_window`), and with it the chord
    /// settings a row moves in steps (see `chord_auto`): a step between two chords is told as
    /// a change of its own, with no lead-in.
    fn play_tick(&mut self) {
        let playing = self.sec_playing();
        let clocks = self.sec_clocks();
        let pos = self.beat_at(clocks.1);
        let spb = self.samples_per_beat().max(1.0);
        let rate = f64::from(self.studio.engine.session().sample_rate.hz().max(1));
        let bar = self.studio.ticks_per_bar() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
        let lap = self.lap_beats();
        let set_beat = self.set_now().beat;
        let Some(mut play) = self.sections.play.take() else { return };
        let p = &mut play;
        p.song.len = lap;
        let song = p.song.beats(pos);
        p.beat = song;
        // Played again after a stop: a part starts over on the bar line there.
        if playing && !p.was_playing && !p.preview {
            let line = ((song + 1e-9) / bar).floor() * bar;
            if let Some((_, c)) = p.next.take() {
                p.now = c;
            }
            p.now.run.anchor = line;
            p.told = None;
            p.pending = None;
            p.came = line;
        }
        p.was_playing = playing;
        if p.pending.is_some_and(|b| song >= b - 1e-6) {
            p.pending = None;
        }
        if p.next.as_ref().is_some_and(|n| song >= n.0 - 1e-9)
            && let Some((_, c)) = p.next.take()
        {
            p.now = c;
        }
        let set_at = |p: &Play, b: f64| SetAt { beat: set_beat + (b - song), part: p.part_at(b) };
        let was = self.chords.over;
        let now = self.over_at(set_at(p, song), playing || self.shot_play.is_some());
        let want = p.at(song);
        let mut tell: Option<(Sounding, Over, Option<i64>, Option<(i64, u8)>)> = None;
        if p.pending.is_none() && want.is_some() && (p.told != want || now != was) {
            tell = want.clone().map(|w| (w, now, None, None));
            p.told = want;
            p.came = song;
        } else if p.pending.is_none() && playing {
            let b = p.next_change(song);
            // A step before the chord's change comes first.
            let step = self.next_step(set_at(p, song), &now, (b - song).min(AHEAD * rate / spb)).filter(|s| s.0 < b - song - 1e-6);
            if let Some((d, over)) = step {
                let at = self.step_in(clocks, d);
                tell = want.map(|w| (w, over, Some(at), None));
                p.pending = Some(song + d);
                p.came = song + d;
            } else {
                let base = Set::of(&self.field_of(p.at(b + 1e-6).as_ref()));
                let over = self.over_at(set_at(p, b + 1e-6), true);
                let window = chords::lead_window(over.on(base).lead_beats(), b - p.came, spb);
                let early = window.map_or(0.0, |w| w.0 as f64);
                // (Not past a step still to come before the change.)
                let clear = self.next_step(set_at(p, song), &now, b - song - 1e-6).is_none_or(|s| s.0 >= b - song - 1e-6);
                if ((b - song) * spb - early) / rate < AHEAD && clear {
                    let then = p.at(b + 1e-6);
                    if then.is_some() && (then != p.told || over != now) {
                        let at = self.free_in(clocks, b - song);
                        let window = window.filter(|_| then != p.told);
                        tell = then.clone().map(|w| (w, over, Some(at), window.map(|(len, steps)| (at - len, steps))));
                        p.told = then;
                        p.pending = Some(b);
                        p.came = b;
                    }
                }
            }
        }
        self.sections.play = Some(play);
        if let Some((s, over, at, lead)) = tell {
            self.sections.sounding = Some(s);
            self.chords.over = over;
            self.apply_chords_led(at, lead);
        }
    }

    /// Each tick: the take's lane follows the song; a part plays on; a part gone (undone,
    /// deleted) stops.
    pub(super) fn sections_tick(&mut self) {
        let gone = self.part_playing().is_some_and(|id| !self.projects.meta.sections.iter().any(|s| s.id == id));
        if gone {
            self.part_cancel();
        }
        if let Some(p) = self.sections.play.as_mut().filter(|p| !p.preview) {
            self.projects.meta.sections.iter().for_each(|s| p.part_changed(s));
        }
        self.take_tick();
        self.play_tick();
    }

    fn take_tick(&mut self) {
        let now = Instant::now();
        let playing = self.sec_playing() || self.shot_play.is_some();
        let pos = self.sec_beat();
        let lap = self.lap_beats();
        let Some(t) = &mut self.sections.take else { return };
        t.song.len = lap;
        if t.stage == Stage::Capturing {
            // The transport stopped another way: so does the take.
            if !playing {
                self.take_stop();
                return;
            }
            let b = t.song.beats(pos) - t.cap.origin;
            if t.cap.push(b, [0.0; 2]) && b >= t.cap.end() - 1e-9 {
                t.head = Some(b);
            }
            if t.cap.full {
                self.take_stop();
                return;
            }
        }
        let Some(t) = &mut self.sections.take else { return };
        let target = t.cap.span();
        let dt = now.saturating_duration_since(t.eased).as_secs_f64();
        let k = 1.0 - (-dt / EASE).exp();
        t.span = (t.span.0 + (target.0 - t.span.0) * k, t.span.1 + (target.1 - t.span.1) * k);
        t.eased = now;
        if t.stage == Stage::Picking {
            let song = t.song.beats(pos);
            t.head = t.region.filter(|_| playing).map(|r| r.from + aa::loop_phase(&t.cap, r, song));
        }
        self.take_spans();
    }

    /// Whether the lane or a part animates (frames wanted): a take recording, the lane opening
    /// or its time axis still easing, or a part (or a pick) heard while the song plays. Stopped,
    /// a lane waiting for its pick and a part chosen are still: nothing on them moves (the
    /// upkeep tick goes on serving them).
    pub(super) fn sections_live(&self) -> bool {
        let take = self.sections.take.as_ref().is_some_and(|t| {
            t.stage == Stage::Capturing || t.opened.elapsed() < OPEN || !t.cap.eased(t.span) || (t.head.is_some() && self.sec_playing())
        });
        take || (self.sections.play.is_some() && self.sec_playing())
    }

    pub(super) fn section_msg(&mut self, m: SectionMsg) -> Task<Message> {
        match m {
            SectionMsg::Lane(i) => self.take_input(i),
            SectionMsg::Stop => self.take_stop(),
            SectionMsg::Keep => self.take_keep(),
            SectionMsg::Discard => self.take_discard(),
            SectionMsg::Play(id) => {
                self.view.popup = None;
                self.part_play(id);
            }
            SectionMsg::PlayStructure(id) => self.structure_play(id),
            SectionMsg::Cancel => self.part_cancel(),
            // Alt and a digit: the part of that place, if there is one; alt `: none.
            SectionMsg::Key(Some(i)) => {
                if let Some(id) = self.projects.meta.sections.get(i).map(|s| s.id) {
                    self.part_play(id);
                }
            }
            SectionMsg::Key(None) if self.part_playing().is_some() || matches!(self.row_driving(), Some(Line::Structure(_))) => self.part_cancel(),
            SectionMsg::Key(None) => {}
            SectionMsg::Menu(id) => {
                self.view.popup = if self.view.popup == Some(Popup::PartMenu(id)) { None } else { Some(Popup::PartMenu(id)) };
            }
            SectionMsg::New => {
                let sound = self.hand_sounding();
                let (_, name) = self.new_part(self.arrangement_beats(), vec![Step { at: 0.0, sound }]);
                self.status = Some((format!("part {name}"), Instant::now()));
            }
            SectionMsg::AddKey(id) => {
                let sound = Sounding { pick: None, ..self.hand_sounding() };
                let bar = self.studio.ticks_per_bar() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
                self.part_edit("part key", id, |b| b.push((sound, bar)));
            }
            SectionMsg::Rename(id) => {
                self.view.popup = None;
                let name = self.projects.meta.sections.iter().find(|s| s.id == id).map(|s| s.name.clone());
                if let Some(n) = name {
                    self.sections.renaming = Some((id, n));
                    return super::keys::select_all_in(super::keys::MAIN_ROOT, NAME_ID);
                }
            }
            SectionMsg::Name(s) => {
                if let Some(r) = &mut self.sections.renaming {
                    r.1 = s.chars().take(sec::NAME_CHARS).collect();
                }
            }
            SectionMsg::NameDone => {
                if let Some((id, name)) = self.sections.renaming.take()
                    && let Some(name) = sec::clean_name(&name)
                {
                    let mut all = self.projects.meta.sections.clone();
                    if let Some(s) = all.iter_mut().find(|s| s.id == id).filter(|s| s.name != name) {
                        s.name = name.clone();
                        self.put_sections(&format!("rename part {name}"), all);
                    }
                }
            }
            SectionMsg::Delete(id) => {
                self.view.popup = None;
                let mut all = self.projects.meta.sections.clone();
                let name = all.iter().find(|s| s.id == id).map(|s| s.name.clone()).unwrap_or_default();
                all.retain(|s| s.id != id);
                let label = format!("delete part {name}");
                // (In the same step: a structure it is in loses it.)
                let mut structures = self.projects.meta.structures.clone();
                structures::forget(&mut structures, PartRef::Part(id));
                self.projects.set_structures(structures);
                if self.projects.meta.matrix.rows.iter().any(|r| r.parts.contains(&id)) {
                    // The rows tied to it alone go with it (one step), the others lose the tie.
                    self.projects.set_sections(all);
                    self.edit_matrix(&label, |m| {
                        m.rows.retain(|r| r.parts != [id]);
                        m.rows.iter_mut().for_each(|r| r.parts.retain(|p| *p != id));
                    });
                } else {
                    self.put_sections(&label, all);
                }
                if self.part_playing() == Some(id) {
                    self.part_cancel();
                }
            }
        }
        Task::none()
    }

    // ---- the view -------------------------------------------------------------------------

    /// A sounding's colour: its root's by note (the look's switch), the accent by track; off
    /// none.
    pub(super) fn sounding_ink(&self, s: &Sounding) -> Option<iced::Color> {
        let (root, _) = sounding_words(s, self.chord_set().voicing);
        root.map(|pc| self.chord_tint(pc).unwrap_or_else(theme::accent))
    }

    /// A stretch's colour: its chord's; without one, its key's root's where the line says its keys
    /// (`keyed`, see `sections::in_keys`).
    pub(super) fn stretch_ink(&self, s: &Sounding, keyed: bool) -> Option<iced::Color> {
        if s.pick.is_none() && keyed { Some(self.chord_tint(s.root % 12).unwrap_or_else(theme::accent)) } else { self.sounding_ink(s) }
    }

    /// Whether part `s` shows its keys where its chords are off.
    pub(super) fn part_keyed(&self, s: &Section) -> bool {
        let home = if self.super_in_room() { self.room.home_key() } else { self.studio.key() };
        s.in_keys((home.0, &home.1))
    }

    /// A sounding's other tones' colours (after its root), by note; by track or off none.
    pub(super) fn sounding_tones(&self, s: &Sounding) -> Vec<iced::Color> {
        let Some(p) = &s.pick else { return Vec::new() };
        chords::realise(p, s.root, &s.mode, self.chord_set().voicing).map_or_else(Vec::new, |(_, c)| self.chord_inks(&c).into_iter().skip(1).collect())
    }

    /// The take's lane's height now (it slides out).
    pub(super) fn take_lane_h(&self) -> f32 {
        let Some(t) = &self.sections.take else { return 0.0 };
        let k = (Instant::now().saturating_duration_since(t.opened).as_secs_f32() / OPEN.as_secs_f32()).clamp(0.0, 1.0);
        LANE_H * (1.0 - (1.0 - k) * (1.0 - k)) + 4.0
    }

    /// The take's lane over the chord row (no height without a take), its buttons at its right.
    pub(super) fn take_lane(&self) -> Element<'_, Message> {
        let h = self.take_lane_h();
        let Some(t) = self.sections.take.as_ref().filter(|_| h >= 1.0) else {
            return container(space()).width(Length::Fill).height(h).into();
        };
        let picking = t.stage == Stage::Picking;
        let names: Vec<&str> = self.projects.meta.sections.iter().map(|s| s.name.as_str()).collect();
        let next = sec::next_name(&names);
        let hint = match (t.stage, t.region) {
            (Stage::Capturing, _) => "recording the progression · space stops · esc throws away".to_string(),
            (Stage::Picking, Some(r)) => format!("{} · keep as part {next}", bars_words(r, t.cap.bar)),
            (Stage::Picking, None) => "pick a piece".to_string(),
        };
        let lane = Lane {
            cap: &t.cap,
            body: Body::Chords(&t.spans),
            span: t.span,
            region: t.region,
            head: t.head,
            ink: theme::accent(),
            hint: Some(hint),
            legend: None,
            alpha: 1.0,
            pick: true,
            rolling: (t.stage == Stage::Capturing).then(|| crate::ui::rolling::angle(Instant::now().saturating_duration_since(t.opened))),
            scroll: None,
            quiet: false,
            loops: Vec::new(),
            idle: Vec::new(),
            idle_words: false,
            offered: false,
        };
        let scope = scope_lane::view(lane, LANE_H, |i| Message::Section(SectionMsg::Lane(i)));
        let keep = format!("keep the piece as part {next} (enter)");
        let buttons = if picking {
            column![
                lane_button(Icon::Check, t.region.is_some(), Message::Section(SectionMsg::Keep), keep),
                lane_button(Icon::Reset, true, Message::Section(SectionMsg::Discard), "throw the take away: the chord stays (esc)".into()),
            ]
        } else {
            column![
                lane_button(Icon::Stop, true, Message::Section(SectionMsg::Stop), "stop recording and pick a piece (space)".into()),
                lane_button(Icon::Reset, true, Message::Section(SectionMsg::Discard), "throw the take away (esc)".into()),
            ]
        }
        .spacing(4);
        let body = row![container(scope).width(Length::Fill), container(buttons).height(LANE_H).center_y(LANE_H)].spacing(4).align_y(Alignment::Center);
        container(body).padding(iced::Padding { top: 4.0, ..iced::Padding::ZERO }).width(Length::Fill).height(h).clip(true).into()
    }

    /// The parts at the right of the chord row and right of them the structures, `fit` wide each,
    /// the last on the canvas's right edge, and before them the ✕ that stops the one playing (no width while none plays, so the
    /// row keeps its shape and the parts never move).
    pub(super) fn parts_row(&self, fit: &Fit) -> Element<'_, Message> {
        let mut r = Row::new().spacing(fit.gap).align_y(Alignment::Center);
        let playing = self.parts_playing();
        let stop = button(container(icon(Icon::Reset, 11.0, theme::text_dim())).center(Length::Fill))
            .width(CANCEL_W)
            .height(BLOCK_H)
            .padding(0)
            .style(theme::icon_button(false))
            .on_press_maybe(playing.then_some(Message::Section(SectionMsg::Cancel)));
        let stop = crate::ui::audio_header::tip(stop.into(), "stop the part: chords off, the arrangement loops as it is");
        r = r.push(container(stop).width(if playing { CANCEL_W } else { 0.0 }).clip(true));
        for s in &self.projects.meta.sections {
            r = r.push(self.part_block(s, fit.part));
        }
        for s in &self.projects.meta.structures {
            r = r.push(self.structure_block(s, fit.part));
        }
        r.into()
    }

    /// A structure's block: as a part's, but only outlined, its strip its parts one by one in
    /// their first chords' colours, a gap between them.
    fn structure_block<'a>(&'a self, s: &'a structures::Structure, w: f32) -> Element<'a, Message> {
        let line = Line::Structure(s.id);
        let play = self.sections.play.as_ref().filter(|p| !p.preview);
        let on = play.is_some_and(|p| p.now.row == Some(line) && p.next.is_none());
        let coming = play.is_some_and(|p| p.next.as_ref().is_some_and(|n| n.1.row == Some(line)));
        let glow = if coming { self.pending_pulse() } else { 1.0 };
        let turns = s.turns(|p| self.part_beats(p));
        let total = turns.last().map_or(0.0, |t| t.start + t.beats);
        let quarter = |b: f64| ((b * 4.0).round() as u16).max(1);
        let mut strip = Row::new().spacing(2).height(3);
        for t in &turns {
            let tint = s.items.get(t.item).and_then(|it| self.part_tint(it.part));
            let c = tint.map_or_else(|| theme::ink(18), |c| theme::fade(c, if on { 0.95 } else { 0.6 }));
            strip = strip.push(container(space()).width(Length::FillPortion(quarter(t.beats))).height(3).style(theme::fill(c)));
        }
        let strip: Element<'_, Message> = match play.filter(|_| on && total > 0.0) {
            Some(p) => {
                let done = ((p.now.run.phase(p.beat) / total * 1000.0).round() as u16).clamp(1, 999);
                let head = container(space()).width(2).height(9).style(theme::fill(theme::text()));
                stack![
                    container(strip).height(9).center_y(9),
                    row![space().width(Length::FillPortion(done)), head, space().width(Length::FillPortion(1000 - done))].height(9)
                ]
                .into()
            }
            None => container(strip).height(9).center_y(9).into(),
        };
        // "structure 2" is "s2" where only that fits.
        let short = || match s.name.strip_prefix("structure ") {
            Some(n) => format!("s{n}"),
            None => s.name.chars().take(if w >= 40.0 { 6 } else { 2 }).collect(),
        };
        let words = if theme::text_w(&s.name, theme::CAPTION) <= w - 10.0 { s.name.clone() } else { short() };
        let ink = if on { theme::text() } else { theme::text_dim() };
        let name = text(words).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None);
        let body = column![container(name).center_x(Length::Fill).height(Length::Fill).center_y(Length::Fill), strip].padding([2, 4]);
        let b = button(body).width(w).height(BLOCK_H).padding(0).clip(true).style(theme::structure_block(on || coming, glow));
        let block = b.on_press_maybe((total > 0.0).then_some(Message::Section(SectionMsg::PlayStructure(s.id))));
        let bar = self.studio.ticks_per_bar() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
        let what = format!("{} · {} · click plays it", s.name, super::super_structures::bars(total, bar));
        tooltip(block, container(text(what).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Bottom).gap(4).into()
    }

    /// A part's block: its name over its progression (a strip of its chords' colours), lit and
    /// with a playhead while it plays; a click plays it, a right-click opens its menu.
    fn part_block<'a>(&'a self, s: &'a Section, w: f32) -> Element<'a, Message> {
        let id = s.id;
        let play = self.sections.play.as_ref().filter(|p| !p.preview);
        let on = play.is_some_and(|p| p.now.id == Some(id) && p.next.is_none());
        let coming = play.is_some_and(|p| p.next.as_ref().is_some_and(|n| n.1.id == Some(id)));
        let glow = if coming { self.pending_pulse() } else { 1.0 };
        let keyed = self.part_keyed(s);
        let tint = s.steps.iter().find_map(|st| self.stretch_ink(&st.sound, keyed));
        let quarter = |b: f64| ((b * 4.0).round() as u16).max(1);
        let mut strip = Row::new().spacing(1).height(5);
        for (a, b, sound) in s.segments() {
            let c = self.stretch_ink(sound, keyed).map_or_else(|| theme::ink(18), |c| theme::fade(c, if on { 0.95 } else { 0.7 }));
            strip = strip.push(container(space()).width(Length::FillPortion(quarter(b - a))).height(5).style(theme::fill(c)));
        }
        let strip: Element<'_, Message> = match play.filter(|_| on) {
            Some(p) => {
                let phase = p.now.run.phase(p.beat) / s.beats.max(1e-9);
                let done = ((phase * 1000.0).round() as u16).clamp(1, 999);
                let head = container(space()).width(2).height(9).style(theme::fill(theme::text()));
                stack![
                    container(strip).height(9).center_y(9),
                    row![space().width(Length::FillPortion(done)), head, space().width(Length::FillPortion(1000 - done))].height(9)
                ]
                .into()
            }
            None => container(strip).height(9).center_y(9).into(),
        };
        let renaming = self.sections.renaming.as_ref().filter(|r| r.0 == id);
        let words = if w >= 40.0 { s.name.clone() } else { s.name.chars().take(2).collect() };
        let name: Element<'_, Message> = match renaming {
            Some((_, typed)) => text_input("name", typed)
                .id(NAME_ID)
                .on_input(|t| Message::Section(SectionMsg::Name(t)))
                .on_submit(Message::Section(SectionMsg::NameDone))
                .ruled(theme::CAPTION, [0.0, 2.0])
                .into(),
            None => text(words).type_size(theme::TEXT_SM).color(if on { theme::text() } else { theme::text_dim() }).wrapping(text::Wrapping::None).into(),
        };
        let body = column![container(name).center_x(Length::Fill).height(Length::Fill).center_y(Length::Fill), strip].padding([2, 4]);
        let block: Element<'_, Message> = if renaming.is_some() {
            container(body).width(w).height(BLOCK_H).style(move |t| {
                let st = theme::chord_block(true, 1.0, tint)(t, button::Status::Active);
                container::Style { background: st.background, border: st.border, ..container::Style::default() }
            })
            .into()
        } else {
            let b = button(body).width(w).height(BLOCK_H).padding(0).style(theme::chord_block(on || coming, glow, tint)).on_press(Message::Section(SectionMsg::Play(id)));
            mouse_area(b).on_right_press(Message::Section(SectionMsg::Menu(id))).into()
        };
        let open = self.view.popup == Some(Popup::PartMenu(id));
        let menu = open.then(|| {
            self.with_todo(menu::list(
                vec![menu::item("rename", Message::Section(SectionMsg::Rename(id)), false), menu::item("delete", Message::Section(SectionMsg::Delete(id)), false)],
                None,
                150.0,
                120.0,
            ))
        });
        let what = format!("part {} · {} · click plays it (alt and its place's digit too), right-click renames or deletes", s.name, bars_words(Region { from: 0.0, to: s.beats, unit: 1.0 }, self.studio.ticks_per_bar() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64));
        let tipped = tooltip(block, container(text(what).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Bottom).gap(4);
        Self::lit_box(anchored(tipped, menu, Align::End, Message::Dismiss).into(), self.lit_id(|m| *m == super::lit::Mark::Part(id)))
    }

    /// The look-only instance's steps (see `look`): `chords:<idle|recording|stopped|parts:<n>|
    /// playing:<letter>[:<n>]|menu|matrix[:<custom|seventh|off|now>[:<n>]]>`: a made-up chord take in a four-bar arrangement in C major (I,
    /// then V, vi and IV a bar each, begun half a bar in) mid-take (`recording`) or stopped with
    /// its whole bars picked and heard (`stopped`); `n` parts made up (two to five bars of the
    /// same progression, turned), `playing:B` the second of three (or `n`) playing half way in, `menu`
    /// the first's right-click menu; `idle`: the chord row alone, V chosen.
    pub(super) fn look_chords(&mut self, what: &str) -> bool {
        let r = self.studio.action("bars", |s, k| s.set_bars(k, 4));
        self.report(r);
        let _ = self.update(Message::SetRoot(0));
        let _ = self.update(Message::SetMode("major".into()));
        self.sync();
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let bar = self.studio.ticks_per_bar() as f64 / tpq;
        let chord = |d: usize| Sounding { pick: Some(chords::Pick { degree: d, kind: chords::Kind::Triad, mode: None, abs: None }), root: 0, mode: "major".into(), own: None };
        let mut parts = what.split(':');
        let stage = parts.next().unwrap_or("idle");
        let arg = parts.next();
        let made = |n: usize| -> Vec<Section> {
            let prog = [0usize, 4, 5, 3, 1, 2, 6];
            (0..n)
                .map(|i| {
                    let bars = 2 + (i % 4);
                    let steps = (0..bars).map(|b| Step { at: b as f64 * bar, sound: chord(prog[(b + i) % prog.len()]) }).collect();
                    Section { id: i as u64 + 1, name: char::from(b'A' + (i % 26) as u8).to_string(), beats: bars as f64 * bar, steps }
                })
                .collect()
        };
        match stage {
            "idle" => {
                // V chosen (as a click would, without the take it starts).
                let mut field = self.projects.meta.chords.clone();
                field.pick = Some(chords::Pick { degree: 4, kind: chords::Kind::Triad, mode: None, abs: None });
                self.projects.set_chords(field);
                self.apply_chords(false);
            }
            "recording" | "stopped" => {
                let origin = bar / 2.0;
                let now = Instant::now().checked_sub(OPEN).unwrap_or_else(Instant::now);
                let mut song = Unwrap::new(self.lap_beats());
                let _ = song.beats(origin);
                let mut cap = Capture::new(1, [0.0; 2], origin, true, self.arrangement_beats(), bar, 1.0);
                let len = if stage == "recording" { 13.0 } else { 18.5 };
                cap.push(0.0, [0.0; 2]);
                cap.push(len, [0.0; 2]);
                let mut steps = vec![Step { at: 0.0, sound: Sounding { pick: None, root: 0, mode: "major".into(), own: None } }];
                for (i, d) in [0usize, 4, 5, 3].iter().enumerate() {
                    steps.push(Step { at: 2.0 + i as f64 * bar, sound: chord(*d) });
                }
                // A modulation to d major in the last bar.
                steps.push(Step { at: 2.0 + 4.0 * bar, sound: Sounding { root: 2, ..chord(4) } });
                steps.retain(|s| s.at <= len);
                self.sections.take = Some(ChordTake {
                    span: cap.span(),
                    cap,
                    steps,
                    first: Some(2.0),
                    stage: Stage::Capturing,
                    region: None,
                    head: Some(len),
                    eased: now,
                    opened: now,
                    song,
                    drag_from: None,
                    dirty: false,
                    spans: Vec::new(),
                });
                // Shown playing (so the take goes on, and the pick's playhead shows).
                self.shot_play = Some(self.studio.ticks_per_bar() * 3 / 2);
                self.take_spans();
                if stage == "stopped" {
                    if let Some(t) = &mut self.sections.take {
                        t.stage = Stage::Picking;
                        t.head = None;
                        let r = sec::default_pick(&t.cap, t.first);
                        t.cap.push(r.to, [0.0; 2]);
                        t.region = Some(r);
                        t.span = t.cap.span();
                        t.head = Some(r.from + 5.5);
                    }
                    self.take_spans();
                    self.take_preview();
                }
                self.projects.set_sections(made(2));
            }
            "parts" => {
                let n = arg.and_then(|a| a.parse().ok()).unwrap_or(3);
                self.projects.set_sections(made(n));
            }
            "playing" => {
                let all = made(parts.next().and_then(|a| a.parse().ok()).unwrap_or(3).max(3));
                self.projects.set_sections(all.clone());
                let which = arg.and_then(|a| a.chars().next()).filter(char::is_ascii_uppercase).map_or(1, |c| (c as u8 - b'A') as usize);
                let Some(s) = all.get(which.min(all.len() - 1)) else { return false };
                // Half way through it.
                let run = Run::of(s, -s.beats / 2.0);
                let song = Unwrap::new(self.lap_beats());
                self.sections.play = Some(Play {
                    now: Cued { id: Some(s.id), row: None, run },
                    next: None,
                    preview: false,
                    song,
                    told: None,
                    pending: None,
                    came: 0.0,
                    beat: 0.0,
                    was_playing: false,
                });
                self.play_tick();
            }
            "menu" => {
                self.projects.set_sections(made(3));
                self.view.popup = Some(Popup::PartMenu(1));
            }
            "matrix" => {
                // V chosen, the matrix unfolded; `custom`: a custom lead-in of a dotted eighth
                // (3/16) with held notes moving; `seventh`: G7 chosen, full voicing (its line
                // through four tones); `off`: the lead-in off (held notes faint); `now`: timing
                // now (its word).
                let mut field = self.projects.meta.chords.clone();
                field.pick = Some(chords::Pick { degree: 4, kind: chords::Kind::Triad, mode: None, abs: None });
                match arg {
                    Some("custom") => {
                        field.lead = chords::LeadIn::Custom;
                        field.lead_custom = 0.75;
                        field.lead_held = true;
                    }
                    Some("seventh") => {
                        field.pick = Some(chords::Pick { degree: 4, kind: chords::Kind::Seventh, mode: None, abs: None });
                        field.voicing = chords::Voicing::Full;
                    }
                    Some("off") => field.lead = chords::LeadIn::Off,
                    Some("now") => field.timing = Timing::Now,
                    _ => {}
                }
                self.projects.set_chords(field);
                self.chords.open = true;
                self.projects.set_sections(made(parts.next().and_then(|a| a.parse().ok()).unwrap_or(3)));
                self.apply_chords(false);
            }
            _ => return false,
        }
        true
    }
}

/// A chord `now` coming in at capture beat `b`: a chord waiting later than that never comes
/// (the newer choice replaces it), the same beat is replaced.
fn chord_at(steps: &mut Vec<Step>, b: f64, now: Sounding) {
    steps.retain(|s| s.at < b - 1e-9);
    if steps.last().is_some_and(|l| l.sound == now) {
        return;
    }
    steps.push(Step { at: b.max(0.0), sound: now });
}

/// The key and scale `root` `mode` from capture beat `b` on: the chord in force there goes on in
/// it, and a chord still waiting comes in in it.
fn key_at(steps: &mut Vec<Step>, b: f64, root: u8, mode: &str) {
    let i = steps.partition_point(|s| s.at <= b + 1e-9);
    let Some(prev) = i.checked_sub(1).and_then(|j| steps.get(j)).cloned() else { return };
    for s in &mut steps[i..] {
        s.sound.root = root;
        s.sound.mode = mode.to_string();
    }
    let sound = Sounding { root, mode: mode.to_string(), ..prev.sound.clone() };
    if sound == prev.sound {
        return;
    }
    if (prev.at - b).abs() < 1e-9 {
        steps[i - 1].sound = sound;
    } else {
        steps.insert(i, Step { at: b, sound });
    }
}

/// A piece's length as words: "2 bars", "6 beats".
fn bars_words(r: Region, bar: f64) -> String {
    let bars = r.beats() / bar;
    if (bars - bars.round()).abs() < 1e-9 && bars >= 1.0 {
        let n = bars.round() as i64;
        if n == 1 { "1 bar".into() } else { format!("{n} bars") }
    } else {
        aa::beats_text(r.beats())
    }
}

/// An icon button at the lane's right, its tooltip to the left.
fn lane_button<'a>(which: Icon, on: bool, m: Message, words: String) -> Element<'a, Message> {
    let c = if on { theme::text() } else { theme::text_faint() };
    let btn = button(container(icon(which, 12.0, c)).center(16)).padding(2).style(theme::icon_button(false)).on_press_maybe(on.then_some(m));
    let tip = container(text(words).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
    tooltip(btn, tip, tooltip::Position::Left).gap(4).into()
}

#[cfg(test)]
mod tests;
