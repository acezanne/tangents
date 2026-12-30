//! Autorepeat in the editors (see `model::autorepeat` for the rules): a note drawn (a drum hit,
//! a piano roll note) or a canvas shape finished shows its
//! repeats as ghosts (dashed outlines, never played, saved or hit); tab fills them in (one undo
//! step) and selects the source and the fills, so micro-timing, velocity or a drag act on all.
//! Stage 1 fills the bar; tab again fills stage 2 (the bar's pattern in every bar after it). A
//! note (or short shape) starting in the second half of its bar suggests at once the same note
//! in every other bar of the arrangement, before and after it; one tab fills them all.
//!
//! **Dismissed** by escape and by anything else that edits, selects, changes the tool, the
//! editor or the track (and by the source erased: an edit). Moving the playhead, playing,
//! stopping, zooming and scrolling keep it.
//!
//! **What a fill copies**: a hit's velocity and variation, a note's velocity, and the manual
//! timing offset (micro-timing) of either; a shape is copied whole (its velocity, transform,
//! smooth, block chord…) with a fresh id, and, as a duplicate's copy, rows of its own on the
//! matrix when the source has rows.
//!
//! On by default on the drum grids, the canvas and in the piano rolls. Two settings turn it off,
//! one for the grids and the canvas, one for the piano rolls (the large roll's button column has
//! that one too); both are kept in the app's preferences.

use super::Tangents;
use crate::model::autorepeat::{self as ar, Ctx, Note};
use crate::model::notes::NoteKey;
use crate::model::shapes::Shape;
use soundcraft_engine::model::TrackId;

/// Where a suggestion is.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// A drum track's grid: lanes are its rows.
    Drums(TrackId),
    /// The piano roll of an instrument: lanes are pitches.
    Roll(TrackId),
    /// The canvas: lanes unused; notes stand for shapes (see [`Suggest::shapes`]).
    Canvas,
}

/// A suggestion showing: its stage, the pattern so far (the source and what was filled), and
/// the ghosts, each with the pattern note it copies.
#[derive(Clone, Debug)]
pub struct Suggest {
    pub place: Place,
    pub stage: u8,
    pub pattern: Vec<Note>,
    pub ghosts: Vec<(Note, Note)>,
    /// The canvas: the source shapes' ids (the pattern), and each ghost's shape and shift
    /// (beats).
    pub shapes: Vec<u64>,
    pub shape_ghosts: Vec<(u64, f64)>,
    /// Stage 2's period (ticks; the canvas: beats in `beats_period`).
    period: i64,
    beats_period: f64,
    /// The last single note drawn (a second one in its lane sets the interval).
    prev: Option<Note>,
    /// What the app looked like when it was made: anything else dismisses it.
    sig: Sig,
}

/// What a suggestion lives with: the document's revision, the selections, the tools, the
/// editor and the edited tracks.
#[derive(Clone, Debug, PartialEq)]
struct Sig {
    rev: u64,
    drum_sel: Vec<(usize, i64)>,
    selection: Vec<NoteKey>,
    shape_sel: Vec<usize>,
    tools: (crate::state::Tool, crate::state::CanvasTool, crate::state::Editor),
    tracks: (TrackId, TrackId),
}

#[derive(Debug, Default)]
pub struct AutoRepeat {
    pub suggest: Option<Suggest>,
    /// A shape just made, waiting for its drawing to finish.
    pending: Option<u64>,
    /// The shapes' ids as last seen (a new one is a shape made).
    ids: Vec<u64>,
    /// On in the piano rolls (the default), and the drum grids' and canvas' setting turned off.
    pub roll_on: bool,
    pub off: bool,
}

impl AutoRepeat {
    /// From the app's preferences.
    pub fn new(prefs: Option<&crate::model::project::Prefs>) -> AutoRepeat {
        AutoRepeat { roll_on: prefs.is_none_or(|p| !p.autorepeat_roll_off), off: prefs.is_some_and(|p| p.autorepeat_off), ..AutoRepeat::default() }
    }
}

impl Tangents {
    fn sig(&self) -> Sig {
        Sig {
            rev: self.studio.engine.revision,
            drum_sel: self.view.drum_sel.clone(),
            selection: self.view.selection.clone(),
            shape_sel: self.view.shape_sel.clone(),
            tools: (self.view.tool, self.view.canvas_tool, self.view.editor),
            tracks: (self.studio.drums, self.studio.synth),
        }
    }

    /// The document moved on from revision `was` by a mark alone (see `note_links`): a suggestion
    /// just made for it stays.
    pub(super) fn autorepeat_marked(&mut self, was: u64) {
        if let Some(s) = self.ar.suggest.as_mut().filter(|s| s.sig.rev == was) {
            s.sig.rev = self.studio.engine.revision;
        }
    }

    /// The musical context in ticks: a quarter note, the bar, the arrangement's end.
    fn ar_ctx(&self) -> Ctx {
        let q = soundcraft_time::TICKS_PER_QUARTER;
        Ctx { beat: q, bar: self.studio.ticks_per_bar().max(1), end: self.studio.total_ticks(), tol: q / 16 }
    }

    /// A suggestion for notes `made` in `place` (its notes there now: `all`): stage 1, else
    /// stage 2; none when neither has anything.
    fn suggest_notes_in(&mut self, place: Place, made: Vec<Note>, all: Vec<Note>) {
        let ctx = self.ar_ctx();
        // A second single note in the lane while one shows: the pair's distance.
        let prev = match &self.ar.suggest {
            Some(s) if s.place == place => s.prev,
            _ => None,
        };
        let existing: Vec<Note> = all.iter().filter(|n| !made.contains(n)).copied().collect();
        let single = if let [n] = made[..] { Some(n) } else { None };
        let mut s = Suggest {
            place,
            stage: 1,
            pattern: made.clone(),
            ghosts: Vec::new(),
            shapes: Vec::new(),
            shape_ghosts: Vec::new(),
            period: ctx.bar,
            beats_period: 0.0,
            prev: single,
            sig: self.sig(),
        };
        // In the second half of its bar: every other bar at once (see the model's notes).
        if let Some(n) = single.filter(|n| ar::takes_every_bar(n, prev.as_ref(), &ctx)) {
            s.stage = 2;
            s.ghosts = ar::every_bar(&n, &all, &ctx).into_iter().map(|g| (g, n)).collect();
        } else if let Some(series) = ar::series(&made, &existing, prev.as_ref(), &ctx) {
            s.ghosts = ar::stage1(&series, &all, &ctx).into_iter().map(|g| (g, series.from)).collect();
        }
        if s.ghosts.is_empty() {
            s.stage = 2;
            s.ghosts = stage2_of(&made, ctx.bar, &all, &ctx);
        }
        self.ar.suggest = (!s.ghosts.is_empty()).then_some(s);
    }

    /// After a paint on drum track `t`: the hits it made.
    pub(super) fn suggest_hits(&mut self, t: TrackId, made: &[(usize, i64)]) {
        if self.ar.off || made.is_empty() {
            return;
        }
        let steps = self.grid_of(t).steps_in(self.studio.ticks_per_bar());
        let note = |h: &(usize, i64)| Note { lane: h.0 as i64, start: h.1, len: steps.len(steps.index(h.1)) };
        let all: Vec<Note> = self.studio.drum_hits_of(t).iter().map(note).collect();
        self.suggest_notes_in(Place::Drums(t), made.iter().map(note).collect(), all);
    }

    /// After a paint in the piano roll: the notes it made (while the roll's toggle is on).
    pub(super) fn suggest_roll(&mut self, made: &[NoteKey]) {
        if !self.ar.roll_on || made.is_empty() {
            return;
        }
        let note = |n: &NoteKey| Note { lane: i64::from(n.pitch), start: n.start, len: n.length };
        let all: Vec<Note> = self.notes.iter().map(note).collect();
        self.suggest_notes_in(Place::Roll(self.studio.synth), made.iter().map(note).collect(), all);
    }

    /// Shapes `ids` were just made at once, not drawn (the play strip's round kept, see
    /// `margin_play`): their repeats suggested as for a shape drawn.
    pub(super) fn suggest_made(&mut self, ids: &[u64]) {
        self.ar.ids = self.canvas.shapes.iter().map(|s| s.id).collect();
        self.ar.pending = None;
        if !self.ar.off {
            self.suggest_shapes(ids);
        }
    }

    /// The canvas' shapes as they are now: none of them waits to be suggested from (a loop placed
    /// from the phone repeats already).
    pub(super) fn autorepeat_seen(&mut self) {
        self.ar.ids = self.canvas.shapes.iter().map(|s| s.id).collect();
        self.ar.pending = None;
    }

    /// A shape finished drawing (shape `id`): its repeats (see `model::autorepeat::shape_plan`).
    fn suggest_shape(&mut self, id: u64) {
        self.suggest_shapes(&[id]);
    }

    /// So for shapes `ids` together (their span as one).
    fn suggest_shapes(&mut self, ids: &[u64]) {
        let srcs: Vec<&Shape> = ids.iter().filter_map(|id| self.canvas.shapes.iter().find(|s| s.id == *id)).collect();
        let Some((t0, t1)) = srcs.iter().filter_map(|s| s.bounds()).fold(None, |acc: Option<(f64, f64)>, b| Some(acc.map_or((b.0, b.1), |a| (a.0.min(b.0), a.1.max(b.1))))) else {
            return;
        };
        let q = soundcraft_time::TICKS_PER_QUARTER as f64;
        let bar = self.studio.ticks_per_bar() as f64 / q;
        let end = self.studio.total_ticks() as f64 / q;
        let plan = ar::shape_plan(t0, t1, bar, end);
        let stage1: Vec<(u64, f64)> =
            plan.stage1.iter().filter(|d| !srcs.iter().all(|s| self.shape_there(s, **d))).flat_map(|d| srcs.iter().map(move |s| (s.id, *d))).collect();
        let ids: Vec<u64> = srcs.iter().map(|s| s.id).collect();
        let mut s = Suggest {
            place: Place::Canvas,
            stage: 1,
            pattern: Vec::new(),
            ghosts: Vec::new(),
            shapes: ids.clone(),
            shape_ghosts: stage1,
            period: 0,
            beats_period: plan.period,
            prev: None,
            sig: self.sig(),
        };
        if plan.every_bar {
            // The second-half rule: every other bar at once, nothing after the fill.
            s.stage = 2;
        } else if s.shape_ghosts.is_empty() {
            s.stage = 2;
            s.shape_ghosts = self.shape_stage2(&ids, plan.period);
        }
        self.ar.suggest = (!s.shape_ghosts.is_empty()).then_some(s);
    }

    /// Whether a shape equal to `src` moved by `dt` beats is on the canvas.
    fn shape_there(&self, src: &Shape, dt: f64) -> bool {
        let Some(b) = src.bounds() else { return false };
        self.canvas.shapes.iter().any(|x| {
            x.id != src.id
                && x.inst == src.inst
                && x.anchors.len() == src.anchors.len()
                && x.block.is_some() == src.block.is_some()
                && x.bounds().is_some_and(|c| {
                    (c.0 - b.0 - dt).abs() < 1e-6 && (c.1 - b.1 - dt).abs() < 1e-6 && (c.2 - b.2).abs() < 1e-6 && (c.3 - b.3).abs() < 1e-6
                })
        })
    }

    /// Stage 2 on the canvas: the shapes `ids` (a bar's pattern from the first one's bar, or one
    /// long shape) repeated every `period` beats to the canvas' end.
    fn shape_stage2(&self, ids: &[u64], period: f64) -> Vec<(u64, f64)> {
        let q = soundcraft_time::TICKS_PER_QUARTER as f64;
        let bar = self.studio.ticks_per_bar() as f64 / q;
        let end = self.studio.total_ticks() as f64 / q;
        let shapes: Vec<&Shape> = ids.iter().filter_map(|id| self.canvas.shapes.iter().find(|s| s.id == *id)).collect();
        let Some(first) = shapes.iter().filter_map(|s| s.bounds()).map(|b| b.0).min_by(f64::total_cmp) else { return Vec::new() };
        // A pattern shorter than a bar starts at its bar; a long shape where it starts.
        let from = if period <= bar + 1e-9 { (first / bar + 1e-9).floor() * bar } else { first };
        let mut out = Vec::new();
        for d in ar::stage2_shifts(from, period, end) {
            for s in &shapes {
                if s.bounds().is_some_and(|b| b.0 + d < end - 1e-9) && !self.shape_there(s, d) {
                    out.push((s.id, d));
                }
            }
        }
        out
    }

    /// The canvas' ghosts: each a copy of its shape where it would go (as it shows).
    pub(super) fn canvas_ghosts(&self) -> Vec<Shape> {
        let Some(s) = self.ar.suggest.as_ref().filter(|s| s.place == Place::Canvas) else { return Vec::new() };
        let k = self.per_semitone();
        s.shape_ghosts
            .iter()
            .filter_map(|(id, d)| {
                let src = self.canvas.shapes.iter().find(|x| x.id == *id)?;
                Some(crate::model::shape_xf::applied(&src.shifted(*d, 0.0), k).into_owned())
            })
            .collect()
    }

    /// Drum track `t`'s ghosts: (row, tick).
    pub(super) fn drum_ghosts(&self, t: TrackId) -> Vec<(usize, i64)> {
        match &self.ar.suggest {
            Some(s) if s.place == Place::Drums(t) => s.ghosts.iter().map(|(g, _)| (g.lane as usize, g.start)).collect(),
            _ => Vec::new(),
        }
    }

    /// The piano roll's ghosts (the edited instrument's).
    pub(super) fn roll_ghosts(&self) -> Vec<NoteKey> {
        match &self.ar.suggest {
            Some(s) if s.place == Place::Roll(self.studio.synth) => {
                s.ghosts.iter().map(|(g, _)| NoteKey { pitch: u8::try_from(g.lane).unwrap_or(60), start: g.start, length: g.len }).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Tab: the ghosts filled in (one undo step), the source and the fills selected, and stage
    /// 2 suggested after stage 1. False: no suggestion (tab does what it did).
    pub(super) fn autorepeat_tab(&mut self) -> bool {
        let Some(s) = self.ar.suggest.take() else { return false };
        let filled = match s.place {
            Place::Drums(t) => self.fill_hits(t, &s),
            Place::Roll(t) => self.fill_notes(t, &s),
            Place::Canvas => self.fill_shapes(&s),
        };
        let Some(pattern) = filled else { return true };
        if s.stage == 1 {
            self.next_stage(s, pattern);
        }
        true
    }

    /// After stage 1's fill: stage 2's ghosts, if the part has bars after this one.
    fn next_stage(&mut self, s: Suggest, pattern: Pattern) {
        let mut next = Suggest { stage: 2, sig: self.sig(), ..s };
        match pattern {
            Pattern::Notes(p) => {
                let ctx = self.ar_ctx();
                let all: Vec<Note> = match next.place {
                    Place::Drums(t) => {
                        let steps = self.grid_of(t).steps_in(self.studio.ticks_per_bar());
                        self.studio.drum_hits_of(t).iter().map(|h| Note { lane: h.0 as i64, start: h.1, len: steps.len(steps.index(h.1)) }).collect()
                    }
                    _ => self.notes.iter().map(|n| Note { lane: i64::from(n.pitch), start: n.start, len: n.length }).collect(),
                };
                next.ghosts = stage2_of(&p, next.period, &all, &ctx);
                next.pattern = p;
                if next.ghosts.is_empty() {
                    return;
                }
            }
            Pattern::Shapes(ids) => {
                next.shape_ghosts = self.shape_stage2(&ids, next.beats_period);
                next.shapes = ids;
                if next.shape_ghosts.is_empty() {
                    return;
                }
            }
        }
        self.ar.suggest = Some(next);
    }

    /// The hits filled on drum track `t` (each a copy of its pattern hit: velocity, variation,
    /// timing offset), selected; the pattern now.
    fn fill_hits(&mut self, t: TrackId, s: &Suggest) -> Option<Pattern> {
        let full = self.studio.drum_hits_full(t);
        let of = |n: &Note| full.iter().find(|f| f.0 as i64 == n.lane && f.1 == n.start).copied();
        let add: Vec<crate::studio::FullHit> =
            s.ghosts.iter().filter_map(|(g, src)| of(src).map(|f| (g.lane as usize, g.start, f.2, f.3, f.4))).collect();
        let at: Vec<(usize, i64)> = add.iter().map(|h| (h.0, h.1)).collect();
        let nudges: Vec<((usize, i64), f64)> = s
            .ghosts
            .iter()
            .filter_map(|(g, src)| self.studio.hit_nudge(t, (src.lane as usize, src.start)).map(|ms| ((g.lane as usize, g.start), ms)))
            .collect();
        let r = self.studio.action("autorepeat", |st, k| {
            st.add_drum_hits(k, t, &add).and_then(|()| st.dedupe_drum_hits(k, t, &at))?;
            nudges.iter().try_for_each(|(h, ms)| st.set_hit_nudges(k, t, &[*h], Some(*ms)))
        });
        if r.is_err() {
            self.report(r);
            return None;
        }
        self.autos_filled(t, s.pattern.iter().map(|n| n.start).min().unwrap_or(0), &s.ghosts.iter().map(|(g, src)| g.start - src.start).collect::<Vec<_>>());
        self.link_filled(t, &s.ghosts.iter().map(|(g, src)| ((g.lane as u8, g.start), (src.lane as u8, src.start))).collect::<Vec<_>>());
        let mut pattern = s.pattern.clone();
        pattern.extend(s.ghosts.iter().map(|(g, _)| *g));
        self.view.drum_sel = pattern.iter().map(|n| (n.lane as usize, n.start)).collect();
        self.view.focus = crate::state::Focus::Drums;
        self.sync();
        Some(Pattern::Notes(pattern))
    }

    /// The notes filled in the piano roll of `t` (velocity and timing offset copied), selected.
    fn fill_notes(&mut self, t: TrackId, s: &Suggest) -> Option<Pattern> {
        if t != self.studio.synth {
            return None;
        }
        let clip = self.studio.synth_clip;
        let vel = self.studio.shown_hand_notes_of(clip);
        let key = |n: &Note| NoteKey { pitch: u8::try_from(n.lane).unwrap_or(60), start: n.start, length: n.len };
        let copies: Vec<(NoteKey, u8)> =
            s.ghosts.iter().map(|(g, src)| (key(g), vel.iter().find(|x| x.0 == key(src)).map_or(crate::studio::VELOCITY, |x| x.1))).collect();
        let nudges: Vec<(NoteKey, f64)> =
            s.ghosts.iter().filter_map(|(g, src)| self.studio.note_nudge(clip, &key(src)).map(|ms| (key(g), ms))).collect();
        let r = self.studio.action("autorepeat", |st, k| {
            st.add_notes_with(k, &copies)?;
            nudges.iter().try_for_each(|(n, ms)| st.set_note_nudges(k, clip, &[*n], Some(*ms)))
        });
        if r.is_err() {
            self.report(r);
            return None;
        }
        self.autos_filled(t, s.pattern.iter().map(|n| n.start).min().unwrap_or(0), &s.ghosts.iter().map(|(g, src)| g.start - src.start).collect::<Vec<_>>());
        self.link_filled(t, &s.ghosts.iter().map(|(g, src)| ((g.lane as u8, g.start), (src.lane as u8, src.start))).collect::<Vec<_>>());
        let mut pattern = s.pattern.clone();
        pattern.extend(s.ghosts.iter().map(|(g, _)| *g));
        self.sync();
        self.view.selection = pattern.iter().map(key).collect();
        self.view.focus = crate::state::Focus::Notes;
        Some(Pattern::Notes(pattern))
    }

    /// The shapes filled on the canvas (copies with fresh ids), selected.
    fn fill_shapes(&mut self, s: &Suggest) -> Option<Pattern> {
        let mut all = self.canvas.shapes.clone();
        let first = all.len();
        let of: Vec<(usize, f64)> =
            s.shape_ghosts.iter().filter_map(|(id, d)| Some((self.canvas.shapes.iter().position(|x| x.id == *id)?, *d))).collect();
        let copies: Vec<Shape> = of.iter().map(|(i, d)| self.canvas.shapes[*i].shifted(*d, 0.0)).collect();
        if copies.is_empty() {
            return None;
        }
        // Copies of a group are a group of their own (see `model::group`).
        let copies = crate::model::group::renumbered(copies, &all);
        all.extend(copies);
        // And linked to what they copy (see `model::link`).
        of.iter().enumerate().for_each(|(k, (i, _))| crate::model::link::join(&mut all, *i, first + k));
        let sources: Vec<usize> = s.shapes.iter().filter_map(|id| self.canvas.shapes.iter().position(|x| x.id == *id)).collect();
        let spans = self.shape_spans(&sources);
        self.edit_shapes("autorepeat", all);
        let shifts: Vec<i64> = of.iter().map(|(_, d)| (d * soundcraft_time::TICKS_PER_QUARTER as f64).round() as i64).collect();
        for (t, a, _) in spans {
            self.autos_filled(t, a, &shifts);
        }
        let mut sel = sources;
        sel.extend(first..self.canvas.shapes.len());
        self.view.shape_sel = sel.clone();
        self.view.anchor_sel = None;
        self.ar.ids = self.canvas.shapes.iter().map(|x| x.id).collect();
        Some(Pattern::Shapes(sel.iter().filter_map(|i| self.canvas.shapes.get(*i)).map(|x| x.id).collect()))
    }

    /// Escape: the suggestion goes (escape then does what it does).
    pub(super) fn autorepeat_dismiss(&mut self) {
        self.ar.suggest = None;
        self.ar.pending = None;
    }

    /// After every message (`drawing`: one of the canvas' own, or one that drops a chord on
    /// it): a shape just made waits for its drawing to finish, then is suggested; anything else
    /// that changed dismisses the suggestion.
    pub(super) fn autorepeat_follow(&mut self, drawing: bool) {
        let ids: Vec<u64> = self.canvas.shapes.iter().map(|s| s.id).collect();
        if ids != self.ar.ids {
            let new: Vec<u64> = ids.iter().filter(|id| !self.ar.ids.contains(id)).copied().collect();
            let one_more = ids.len() == self.ar.ids.len() + 1;
            self.ar.ids = ids;
            let made = match new[..] {
                [id] if drawing && one_more && !self.ar.off => Some(id),
                _ => None,
            };
            // A shape being drawn changes as it is drawn: it stays the one waiting.
            if made.is_some() || self.ar.pending.is_some_and(|p| !self.ar.ids.contains(&p)) || !drawing {
                self.ar.pending = made;
            }
        }
        if let Some(id) = self.ar.pending
            && self.canvas.drag.is_none()
            && self.canvas.curve.is_none()
        {
            self.ar.pending = None;
            // (A shape that goes round the end has no room for repeats.)
            if self.canvas.shapes.iter().any(|s| s.id == id && s.wrap) {
                self.ar.suggest = None;
            } else {
                self.suggest_shape(id);
            }
            return;
        }
        // A curve begun is a new drawing: the last one's ghosts go (and escape is the curve's).
        if self.canvas.curve.is_some() || self.ar.suggest.as_ref().is_some_and(|s| s.sig != self.sig()) {
            self.ar.suggest = None;
        }
    }

    /// The setting: autorepeat on or off in the piano rolls (kept in the preferences).
    pub(super) fn toggle_roll_autorepeat(&mut self) {
        self.ar.roll_on = !self.ar.roll_on;
        if !self.ar.roll_on && self.ar.suggest.as_ref().is_some_and(|s| matches!(s.place, Place::Roll(_))) {
            self.ar.suggest = None;
        }
        self.write_autorepeat_prefs();
    }

    /// The setting: autorepeat on the drum grids and the canvas on or off.
    pub(super) fn toggle_autorepeat_off(&mut self) {
        self.ar.off = !self.ar.off;
        if self.ar.off && self.ar.suggest.as_ref().is_some_and(|s| !matches!(s.place, Place::Roll(_))) {
            self.ar.suggest = None;
        }
        self.write_autorepeat_prefs();
    }

    /// Screenshots (see `look_step`): `drums` (a hi-hat on the first off-beat of four bars: its
    /// ghosts), `second-half` (a clap on beat 4 of bar 2: every other bar's beat 4), `canvas` (a line
    /// in bar 1 of four), `roll` (the toggle on, a note on the first
    /// off-beat), `tab` (a tab pressed).
    pub(super) fn look_autorepeat(&mut self, what: &str) -> bool {
        let q = self.studio.ticks_per_beat();
        if self.studio.bars() < 4 && self.studio.action("bars", |s, k| s.set_bars(k, 4)).is_err() {
            return false;
        }
        self.sync();
        match what {
            "drums" => {
                let t = self.studio.drums;
                let hat = 7;
                let gone: Vec<(usize, i64)> = self.studio.drum_hits_of(t).into_iter().filter(|h| h.0 == hat).collect();
                let r = self
                    .studio
                    .action("look", |s, k| s.delete_drum_hits(k, t, &gone).and_then(|()| s.add_drum_hits(k, t, &[(hat, q / 2, q / 4, 100, 0)])));
                self.report(r);
                self.sync();
                self.suggest_hits(t, &[(hat, q / 2)]);
            }
            "second-half" => {
                // A clap on beat 4 of bar 2: beat 4 in bars 1, 3 and 4 at once.
                let t = self.studio.drums;
                let clap = 3;
                let at = self.studio.ticks_per_bar() + 3 * q;
                let gone: Vec<(usize, i64)> = self.studio.drum_hits_of(t).into_iter().filter(|h| h.0 == clap).collect();
                let r = self.studio.action("look", |s, k| s.delete_drum_hits(k, t, &gone).and_then(|()| s.add_drum_hits(k, t, &[(clap, at, q / 4, 100, 0)])));
                self.report(r);
                self.sync();
                self.suggest_hits(t, &[(clap, at)]);
            }
            "canvas" => {
                self.set_editor(crate::state::Editor::Canvas);
                let mut all = self.canvas.shapes.clone();
                let at = |t: f64, d: f64| crate::model::shapes::Anchor::corner(crate::model::shapes::Pt::new(t, d));
                all.push(Shape::new(0, vec![at(0.5, 2.0), at(1.5, 6.0), at(3.0, 3.0)]));
                self.edit_shapes("look", all);
                let Some(id) = self.canvas.shapes.last().map(|s| s.id) else { return false };
                self.sync();
                self.suggest_shape(id);
            }
            "roll" => {
                if !self.ar.roll_on {
                    self.toggle_roll_autorepeat();
                }
                let n = NoteKey { pitch: 57, start: q / 2, length: q / 4 };
                let r = self.studio.action("look", |s, k| s.add_notes_with(k, &[(n, 100)]));
                self.report(r);
                self.sync();
                self.suggest_roll(&[n]);
            }
            "tab" => {
                let _ = self.autorepeat_tab();
            }
            _ => return false,
        }
        true
    }

    fn write_autorepeat_prefs(&mut self) {
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.autorepeat_roll_off = !self.ar.roll_on;
            prefs.autorepeat_off = self.ar.off;
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }
}

/// A fill's pattern: notes, or shapes by id.
enum Pattern {
    Notes(Vec<Note>),
    Shapes(Vec<u64>),
}

/// Stage 2's ghosts of `pattern`, each with the pattern note it copies.
fn stage2_of(pattern: &[Note], period: i64, all: &[Note], ctx: &Ctx) -> Vec<(Note, Note)> {
    let ghosts = ar::stage2(pattern, period, all, ctx);
    let Some(first) = pattern.iter().map(|n| n.start).min() else { return Vec::new() };
    let b0 = ctx.bar_start(first);
    ghosts
        .into_iter()
        .filter_map(|g| {
            let k = (g.start - b0).div_euclid(period.max(1));
            let src = pattern.iter().find(|p| p.lane == g.lane && p.start + k * period == g.start)?;
            Some((g, *src))
        })
        .collect()
}

#[cfg(test)]
mod tests;
