//! The chord field's settings as they are moved (matrix rows, a controller, the hand on one, a
//! loop tried): see `model::chord_params`.
//!
//! **Depth and its dimming** are the mixer's: it reads them as each note starts (see
//! `soundcraft_mix::PitchMaps`), so a depth curve carries a chord's notes over one by one, the
//! same live and in a mixdown.
//!
//! **The others** (rule, pin lowest, timing, lead-in and its length, inversion, voicing) change in
//! steps. They are read on a grid of [`GRID`] a beat of the song, so playback and a mixdown step
//! at the same places, and the player is told a step a little ahead, as a part's chords are (see
//! `sections::play_tick`): notes starting from the step on play the new maps, a note already
//! sounding keeps the pitch it started with. A step has no lead-in. Timing is read when a chord is
//! chosen, the lead-in where the change comes in. While a chord chosen by hand waits for its beat
//! or bar, steps wait with it.
//!
//! **Parts.** Rows tied to parts count while their part plays (`model::matrix::Row::parts`);
//! [`Tangents::mod_part_tick`] tells the mixer which part that is. In a structure that is the
//! part whose turn it is, begun anew with each turn (see `model::sections::Run::turns`).

use super::Tangents;
use crate::model::chord_params::{ChordParam, Over, Set};
use crate::model::chords::Field;
use crate::model::depth::{Depth, Voiced};
use crate::model::matrix::{Link, Source, Standard, Target, What};
use crate::model::sections::Sounding;
use soundcraft_mix::{ModScope, PartNow, PitchDepth};
use std::sync::Arc;

/// Steps are found on this many places a beat.
const GRID: f64 = 48.0;

/// A row (its link) moving one of the stepped settings, as last built from the matrix.
#[derive(Clone, Debug)]
pub struct SetRow {
    param: ChordParam,
    row: u64,
    /// The source over its cycle (none: a controller, read live).
    signal: Option<Arc<[f32]>>,
    ratio: f64,
    st: Standard,
    link: Link,
    scope: ModScope,
}

/// Where in the song a step is read: beats of the arrangement counted straight on, and the part
/// playing there with the beats since it began.
#[derive(Clone, Copy, Debug)]
pub struct SetAt {
    pub beat: f64,
    pub part: Option<(u64, f64)>,
}

impl SetAt {
    fn after(self, beats: f64) -> SetAt {
        SetAt { beat: self.beat + beats, part: self.part.map(|(id, b)| (id, b + beats)) }
    }
}

pub fn target(p: ChordParam) -> Target {
    Target { track: 0, what: What::ChordSet { param: p } }
}

impl Tangents {
    /// The rows moving the stepped settings, after every change of the matrix (see `drive_build`).
    pub(super) fn chord_rows_build(&mut self) {
        let mut out = Vec::new();
        for r in self.projects.meta.matrix.rows.iter().filter(|r| r.enabled && self.source_status(&r.source).is_none()) {
            for l in &r.targets {
                let What::ChordSet { param } = l.target.what else { continue };
                if param.per_note() {
                    continue;
                }
                let signal = match r.source {
                    Source::Control { .. } => None,
                    _ => match self.row_signal(r) {
                        Some(s) => Some(s.into()),
                        None => continue,
                    },
                };
                out.push(SetRow { param, row: r.id, signal, ratio: self.row_ratio(r), st: r.standard(), link: l.clone(), scope: self.row_scope(r) });
            }
        }
        self.chords.rows = out;
    }

    /// What ties row `r` to parts, as the mixer takes it.
    pub(super) fn row_scope(&self, r: &crate::model::matrix::Row) -> ModScope {
        ModScope { parts: (!r.parts.is_empty()).then(|| r.parts.as_slice().into()), from_start: r.cycle.is_some() }
    }

    /// The settings a chord sounding as `s` comes in with: its own transition, where it has one
    /// and the project's do not hold everywhere (see `model::chord_params::Own`), else those.
    pub(super) fn field_of(&self, s: Option<&Sounding>) -> Field {
        let field = &self.projects.meta.chords;
        s.and_then(|s| s.own).filter(|_| !field.everywhere).map_or_else(|| field.clone(), |own| own.onto(field))
    }

    /// The stepped settings' own values, of the chord sounding.
    fn chord_base(&self) -> Set {
        Set::of(&self.field_of(self.sections.sounding.as_ref()))
    }

    /// The transposition depth of the chord sounding, unmoved.
    pub(super) fn chord_depth(&self) -> Depth {
        self.field_of(self.sections.sounding.as_ref()).depth
    }

    /// The depth the player's table is told with the chord sounding: its own, where that is not
    /// the project's. (Moved, depth and dimming are the mixer's for every chord.)
    pub(super) fn own_depth(&self) -> Option<PitchDepth> {
        let own = self.chord_depth();
        let moved = self.depth_moves() || self.param_moves(ChordParam::Dim);
        (own != self.projects.meta.chords.depth && !moved).then(|| own.now())
    }

    /// The stepped settings as the player was last told them.
    pub(super) fn chord_set(&self) -> Set {
        // (The rows are the project's: they do not move the piano room's document.)
        if self.room_scoped() {
            return self.chord_base();
        }
        self.chords.over.on(self.chord_base())
    }

    /// When a chord chosen now comes in (moved, else as set).
    pub(super) fn timing_now(&self) -> crate::model::chords::Timing {
        self.timing_of(None)
    }

    /// When a part whose first chord is `first` comes in, played now (moved, else as set for
    /// that chord).
    pub(super) fn timing_of(&self, first: Option<&Sounding>) -> crate::model::chords::Timing {
        self.over_at(self.set_now(), self.sec_playing()).on(Set::of(&self.field_of(first))).timing
    }

    /// The song's place now, as the rows count it.
    pub(super) fn set_now(&self) -> SetAt {
        let part = self.sections.play.as_ref().and_then(|p| p.part_at(p.beat));
        SetAt { beat: self.mod_passes() * self.arrangement_beats(), part }
    }

    /// Arrangement passes now, as the matrix's table counts them.
    fn mod_passes(&self) -> f64 {
        let s = self.studio.engine.session();
        let clock = self.sections.fake.unwrap_or_else(|| self.heard_now().0);
        let pos = self.shot_play.map_or_else(|| self.timeline_now(), |t| self.studio.samples_at(t));
        soundcraft_mix::Modulation::new(0, self.studio.total_ticks(), Vec::new()).passes_at(s, pos, Some(self.lap_clock(clock)))
    }

    /// The stepped settings' moved values at `at` (`playing`: curves count).
    pub(super) fn over_at(&self, at: SetAt, playing: bool) -> Over {
        let mut out = Over::default();
        let on_grid = |b: f64| (b * GRID + 1e-6).floor() / GRID;
        let song = self.arrangement_beats().max(1e-9);
        for p in ChordParam::ALL.into_iter().filter(|p| !p.per_note()) {
            let cell = |cells: &[(Target, Arc<std::sync::atomic::AtomicU32>)]| {
                cells.iter().find(|c| c.0.what == What::ChordSet { param: p }).map(|c| soundcraft_mix::live_value(&c.1))
            };
            let held = cell(&self.matrix.hand).or_else(|| cell(&self.matrix.preview));
            let v = held.or_else(|| {
                let ties = |r: &SetRow| r.scope.parts.as_ref().map(|parts| at.part.is_some_and(|(id, _)| parts.contains(&id)));
                let rows = || self.chords.rows.iter().filter(move |r| r.param == p && (playing || r.signal.is_none()));
                let tied = rows().any(|r| ties(r) == Some(true));
                let mut sum: Option<f32> = None;
                for r in rows().filter(|r| ties(r).unwrap_or(false) == tied && ties(r) != Some(false)) {
                    let raw = match &r.signal {
                        None => self.live_value(r.row),
                        Some(sig) => {
                            let since = at.part.filter(|_| tied && r.scope.from_start).map(|(_, b)| b);
                            Some(soundcraft_mix::sample_signal(sig, on_grid(since.unwrap_or(at.beat)) / song * r.ratio))
                        }
                    };
                    let Some(raw) = raw else { continue };
                    let x = r.link.map(r.st.apply(raw));
                    sum = Some(sum.map_or(x, |s| s + x - (r.link.min + r.link.max) / 2.0));
                }
                sum
            });
            out.0[p.index()] = v.map(|v| p.range().value(v.clamp(0.0, 1.0)));
        }
        out
    }

    /// Whether curves move any of the stepped settings.
    pub(super) fn chord_curves(&self) -> bool {
        self.chords.rows.iter().any(|r| r.signal.is_some())
    }

    /// The first step after `at` within `beats`: how many beats on, and the settings there.
    pub(super) fn next_step(&self, at: SetAt, was: &Over, beats: f64) -> Option<(f64, Over)> {
        if !self.chord_curves() {
            return None;
        }
        let first = (at.beat * GRID + 1e-6).floor() + 1.0;
        (0u32..).map(|k| (first + f64::from(k)) / GRID - at.beat).take_while(|d| *d <= beats + 1e-9).find_map(|d| {
            let o = self.over_at(at.after(d), true);
            (o != *was).then_some((d, o))
        })
    }

    /// The free-clock sample a step `d` beats on from `clocks` (see [`Tangents::sec_clocks`])
    /// comes in at: on its grid, whatever part of a tick the clock was at.
    pub(super) fn step_in(&self, clocks: (i64, i64), d: f64) -> i64 {
        let beat = self.studio.ticks_at(clocks.1) as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
        self.free_in(clocks, ((beat + d) * GRID).round() / GRID - beat)
    }

    /// Each tick with no part playing: the settings stepping under the chord chosen by hand (see
    /// the module notes; a part's are told with its chords).
    pub(super) fn chord_steps_tick(&mut self) {
        self.depth_follow();
        if self.sections.play.is_some() {
            return;
        }
        let playing = self.sec_playing() || self.shot_play.is_some();
        if self.chords.rows.is_empty() && self.chords.over == Over::default() && self.matrix.hand.is_empty() && self.matrix.preview.is_empty() {
            return;
        }
        // Something told already waits for its moment.
        if playing && self.chords.at.is_some_and(|a| self.sec_free() < a) {
            return;
        }
        let at = self.set_now();
        let now = self.over_at(at, playing);
        if now != self.chords.over {
            self.chords.over = now;
            self.apply_chords_led(None, None);
        } else if self.sec_playing() {
            let spb = self.samples_per_beat().max(1.0);
            let rate = self.studio.engine.session().sample_rate.as_f64();
            if let Some((d, over)) = self.next_step(at, &now, super::sections::AHEAD * rate / spb) {
                let when = self.step_in(self.sec_clocks(), d);
                self.chords.over = over;
                self.apply_chords_led(Some(when), None);
                // Also when no note is moved elsewhere by it: the step is told.
                self.chords.at = Some(when);
            }
        }
    }

    /// Whether anything moves the depth (then every note's threshold is told, see
    /// `model::depth::voiced`).
    pub(super) fn depth_moves(&self) -> bool {
        self.param_moves(ChordParam::Depth)
    }

    fn param_moves(&self, p: ChordParam) -> bool {
        let t = target(p);
        let cells = self.matrix.hand.iter().chain(&self.matrix.preview).any(|c| c.0 == t);
        cells
            || self
                .projects
                .meta
                .matrix
                .rows
                .iter()
                .any(|r| r.enabled && r.targets.iter().any(|l| l.target == t) && self.source_status(&r.source).is_none())
    }

    /// The depth as it is now: moved, else as set.
    pub(super) fn depth_now(&self) -> PitchDepth {
        let d = self.projects.meta.chords.depth.now();
        let v = |p| self.moved_target(&target(p));
        PitchDepth { percent: v(ChordParam::Depth).map_or(d.percent, f32::round), dim: v(ChordParam::Dim).map_or(d.dim, |x| x >= 0.5) }
    }

    /// The editors draw the notes where the depth has them now; the thresholds are told when
    /// something begins to move it, and taken back after.
    fn depth_follow(&mut self) {
        let moves = self.depth_moves();
        if moves != self.chords.moves {
            self.apply_chords(false);
        }
        let d = if moves { self.depth_now() } else { self.own_depth().unwrap_or_else(|| self.projects.meta.chords.depth.now()) };
        let stale = |v: &Voiced| v.notes.is_some() && v.depth != d;
        for (_, v) in self.studio.chord_maps.iter_mut().filter(|m| stale(&m.1)) {
            v.depth = d;
        }
    }

    /// Tells the mixer which part plays, for the rows tied to parts: the one now, and the one to
    /// come from the sample its chords come in at.
    pub(super) fn mod_part_tick(&mut self) {
        let (free, spb) = (self.sec_free(), self.samples_per_beat().max(1.0));
        let pass = self.studio.samples_at(self.studio.total_ticks()) as f64;
        let told = self.sections.play.as_ref().filter(|p| !p.preview && self.sec_playing()).map(|p| {
            let at = |song: f64| free + ((song - p.beat) * spb).round() as i64;
            let part = |song: f64, c: Option<(u64, f64)>| c.map(|(id, since)| PartNow { id, from: at(song - since), pass });
            (part(p.beat, p.now.part_at(p.beat)), p.part_next().map(|(from, c)| (at(from), part(from, c))))
        });
        let (now, next) = told.unwrap_or((None, None));
        // The clock is read in whole ticks: a hair's difference is the same moment.
        let near = |a: i64, b: i64| (a - b).abs() as f64 <= spb / 200.0;
        let same = |a: Option<PartNow>, b: Option<PartNow>| match (a, b) {
            (Some(a), Some(b)) => a.id == b.id && a.pass == b.pass && near(a.from, b.from),
            (a, b) => a == b,
        };
        let was = self.matrix.part_told;
        // What has come goes on from the moment told, not from a new reading.
        let now = [was.0, was.1.and_then(|n| n.1)].into_iter().flatten().find(|p| same(Some(*p), now)).or(now);
        let kept = same(was.0, now)
            && match (was.1, next) {
                (Some(a), Some(b)) => near(a.0, b.0) && same(a.1, b.1),
                (a, b) => a == b,
            };
        // What was to come has come: it goes on from the moment told, not from a new reading.
        let came = next.is_none() && was.1.is_some_and(|(at, p)| at <= free && same(p, now));
        if kept || came {
            return;
        }
        self.matrix.part.set(now, next);
        self.matrix.part_told = (now, next);
    }
}
