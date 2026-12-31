//! "make this the 1": the arrangement turned round so the playhead's place becomes its start
//! (bar 1's downbeat), from the playhead handle's right-click menu (see `context`).
//!
//! The arrangement is a loop; what was drawn or recorded sometimes turns out to start in the
//! wrong place. Turning it by `off` ticks (the playhead snapped to the grid, or to the nearest
//! bar) moves everything on the timeline together, each within its own loop, so that playing
//! from the new start sounds as playing from the old place did, round and round:
//!
//! - **canvas shapes** (instruments' shapes, modulation curves, groups, block chords): each
//!   moved whole; one across the cut is kept twice, once each side (itself and a copy at the
//!   end, each standing out past the arrangement's start or end where it is silent; see
//!   `model::rotate::turned_shapes`), so every shape stays editable as drawn. A note held across
//!   the cut is two notes, one each side (nothing reaches past the arrangement's end; one that
//!   only rings on past it, by its ink or a length of its own, stops there, and the status
//!   line says so);
//! - **hand-drawn notes and drum hits** of every instrument and drum track, with velocity,
//!   variation and manual timing (`Studio::turn_notes`); a note across the cut is split (one
//!   struck a hair before it lands on it whole), a hit cut at the end;
//! - **automation lanes** of every track (`Studio::turn_lanes`), to the sample;
//! - **piano roll parts and audio loops**: their start (see `parts`), so no notes or audio
//!   move; a piano roll take kept whole lets go (its notes are the track's own, turned);
//! - **audio one-shots**: their start;
//! - **the matrix**: a curve is turned by where its rows read it (its speed), an auto-automate
//!   loop by its own phase (`matrix::Cycle::at`); rows on shapes' transforms go with the shapes
//!   (a copy gets copies of them);
//! - **imported notes' details** (`settings::Detail`), with their notes.
//!
//! Untouched, as they are not on the timeline: the chord field (a choice, no places in time),
//! the song parts (each a progression in beats of its own cycle, with no place in the
//! arrangement: `model::sections::Section`), the scratchpad (chords, no times), the lane-scratch
//! switch, tempo, metre and key (set at the start only), the performance panel, drum variance's
//! settings. A part *playing* does have a place: its cycle is anchored to the transport's beats
//! counted straight on (`model::sections::Run::anchor`), as a chord take's recording is; the
//! turn moves the transport under it, so it is refused while a part plays or a take records
//! (stopped, a part played again starts on the new bar lines). Drum variance draws its dice
//! per bar of the timeline and pass of the free clock (`soundcraft_mix`'s `variance`), so after
//! a turn the same music meets other bars' dice: which variation plays where is decided anew.
//!
//! What cannot be turned so it sounds the same is refused before anything changes, with a
//! "can't: …" in the status line: a song part playing or a chord take recording, a code
//! pattern (it counts its bars from the start), a canvas shape as a matrix source (its curve
//! holds its ends), a curve read at two speeds, a loop that does not divide the arrangement, an
//! audio loop that starts late, a one-shot across the cut or kept playing across wraps, an
//! imported note across the cut, a shape that would render otherwise (one standing out past the
//! ends, or off its grid), the 1 off an 8th with shuffle on.
//!
//! **Physics** is asked about, not refused. A ball's path is solved over the arrangement from
//! its start, so physics that plays may play out differently from the new start. *Playing*
//! physics ([`Tangents::live_physics`]) is a matrix row switched on with targets that reads a
//! tangent, or has a physics transformer that changes anything; a tangent with no such row, a
//! row switched off or with no targets, does not count. A tangent's ball on its shape's notes
//! does not count either: it starts at its shape's start every pass and moves with the shape,
//! and what it plays is checked with the rest of the rendered notes. Tangents hold settings and
//! ids only, no times (their frame is their shape's own span), so there is nothing of theirs to
//! turn; a shape kept twice gets the copy's tangents new ids and rows (`physics::keep`). With
//! physics playing, once every other check has passed, the menu asks "physics tangents will
//! play out differently · turn anyway" (enter turns, esc cancels, nothing changed); turned, the
//! matrix is built again (the balls' paths solved from the new start) and the status line says
//! "physics re-solved". A tangent drawn by hand (`Tangent::curve`, see `bend`) has no ball: its
//! row reads its curve, held from its end round to its start, so it turns with its shape and is
//! not asked about; a turn that would cut its shape in two (kept twice) is refused.
//!
//! One undo step for all of it (session and tangents file: the canvas mark). The playhead goes
//! to the new start; playing, the transport goes back by `off` with the music (see
//! `Player::shift`), so what is heard goes on.

use super::Tangents;
use crate::model::matrix::{self, Matrix, Source};
use crate::model::rotate;
use crate::model::settings::{self, Detail, Details};
use crate::model::shapes::Shape;
use soundcraft_engine::model::TrackId;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

type Res<T> = Result<T, String>;

/// Rendered notes as compared: (instrument, start, pitch, length).
type Played = BTreeSet<(usize, i64, u8, i64)>;

/// `notes` with those that meet at `seam` on one pitch as one: the halves of a held note the
/// arrangement's old end cut.
fn healed(notes: &Played, seam: i64) -> Played {
    let mut out = notes.clone();
    for &(inst, start, pitch, length) in notes.iter().filter(|n| n.1 + n.3 == seam) {
        let rest = notes.iter().find(|n| (n.0, n.1, n.2) == (inst, seam, pitch));
        if let Some(rest) = rest {
            out.remove(&(inst, start, pitch, length));
            out.remove(rest);
            out.insert((inst, start, pitch, length + rest.3));
        }
    }
    out
}

/// How many notes of `want` ring past the new end (`len`) and are cut there in `got`; none if
/// anything else differs than that and notes that ring on over `seam`, where the old end was.
fn tails_cut(want: &Played, got: &Played, seam: i64, len: i64) -> Option<usize> {
    let mut longer: Vec<_> = got.difference(want).collect();
    let mut cut = 0;
    for &(inst, start, pitch, length) in want.difference(got) {
        let rings_on = |g: &&(usize, i64, u8, i64)| (g.0, g.1, g.2) == (inst, start, pitch) && start + length == seam && g.3 > length;
        if let Some(i) = longer.iter().position(rings_on) {
            longer.swap_remove(i);
        } else if start == 0 && got.iter().any(|g| g.0 == inst && g.2 == pitch && g.1 + g.3 == len) {
            cut += 1;
        } else {
            return None;
        }
    }
    longer.is_empty().then_some(cut)
}

/// What the turn will set, worked out (and checked) before anything changes.
struct Plan {
    off: i64,
    shapes: Vec<Shape>,
    matrix: Matrix,
    tracks: settings::Tracks,
    /// Piano roll parts and audio loops: (track, new start).
    starts: Vec<(TrackId, i64)>,
    /// Audio one-shots: (track, new start in bars).
    shots: Vec<(TrackId, f64)>,
    /// Notes that rang on past the new end, cut there (see [`Tangents::same_notes`]).
    tails: usize,
}

impl Tangents {
    /// Where "make this the 1" would put the start for the playhead at `head` (ticks): the
    /// playhead on the grid, or (`bar`) on the nearest bar line; none at the start.
    pub(super) fn one_at(&self, head: i64, bar: bool) -> Option<i64> {
        let len = self.studio.total_ticks().max(1);
        let at = if bar {
            let b = self.studio.ticks_per_bar().max(1);
            (head as f64 / b as f64).round() as i64 * b
        } else {
            self.steps().snap(head)
        };
        let off = at.rem_euclid(len);
        (off != 0).then_some(off)
    }

    /// "make this the 1" at `off` ticks (see the module notes): one undo step, or a refusal (or
    /// the question about physics, see [`Tangents::turn_the_one`]).
    #[cfg(test)]
    pub(super) fn make_the_one(&mut self, off: i64) {
        self.turn_the_one(off, false, iced::Point::ORIGIN);
    }

    /// [`Tangents::make_the_one`]; with physics playing and not yet `sure`, the question
    /// instead (a menu at `at`).
    pub(super) fn turn_the_one(&mut self, off: i64, sure: bool, at: iced::Point) {
        let plan = match self.one_plan(off) {
            Ok(p) => p,
            Err(why) => {
                self.status = Some((format!("can't: {why}"), std::time::Instant::now()));
                return;
            }
        };
        let physics = self.live_physics();
        if physics && !sure {
            self.ctx.menu = Some(super::context::CtxMenu { at, kind: super::context::MenuKind::OneAsk { off } });
            return;
        }
        let key = self.studio.gesture("make-the-1");
        let tails = plan.tails;
        let r = self.turn_in(&key, plan);
        self.studio.end_gesture();
        if r.is_ok() {
            self.turn_links(off);
        }
        self.report(r);
        self.view.shape_sel.clear();
        self.view.anchor_sel = None;
        self.view.point_sel.clear();
        self.view.selection.clear();
        self.view.drum_sel.clear();
        self.sync();
        if physics {
            // The balls' paths solved again from the new start, shown and heard alike.
            self.apply_matrix();
            if self.status.is_none() {
                self.status = Some(("physics re-solved".into(), std::time::Instant::now()));
            }
        }
        if tails > 0 && self.status.is_none() {
            let what = if tails == 1 { "a note that rang".into() } else { format!("{tails} notes that rang") };
            self.status =
                Some((format!("{what} past the new end {}", if tails == 1 { "stops there" } else { "stop there" }), std::time::Instant::now()));
        }
        if self.player.is_playing() {
            // The session just handed over; the transport follows the music back.
            self.player.shift(self.studio.samples_at(off));
        } else {
            self.player.locate(self.studio.loop_range().0);
        }
    }

    /// Within gesture `key`: everything turned as `plan` says.
    fn turn_in(&mut self, key: &str, plan: Plan) -> Res<()> {
        let off = plan.off;
        self.studio.turn_notes(key, off)?;
        self.studio.turn_lanes(key, off)?;
        self.projects.set_tracks(plan.tracks);
        self.apply_parts();
        let mark = self.new_mark();
        for (t, start) in plan.starts {
            self.set_start(key, mark, t, start)?;
        }
        for (t, bars) in plan.shots {
            self.studio.change_audio(key, t, |l| l.start = bars)?;
        }
        self.projects.set_matrix(plan.matrix);
        self.commit_laid(key, mark, plan.shapes)
    }

    /// The turn by `off` worked out, or why it cannot be.
    fn one_plan(&self, off: i64) -> Res<Plan> {
        let len = self.studio.total_ticks();
        if off <= 0 || off >= len {
            return Err("the 1 is there already".into());
        }
        self.one_refusal(off)?;
        let q = soundcraft_time::TICKS_PER_QUARTER as f64;
        let (off_b, len_b) = (off as f64 / q, len as f64 / q);
        let span = |s: &Shape| {
            let a = s.bounds()?;
            let b = crate::model::shape_xf::applied(s, 1.0).bounds().unwrap_or(a);
            Some((a.0.min(b.0), a.1.max(b.1)))
        };
        let shapes = rotate::turned_shapes(&self.canvas.shapes, off_b, len_b, span);
        let tracks = self.turned_tracks(off, len)?;
        let tails = self.same_notes(&shapes, &tracks, off, len)?;
        let matrix = self.turned_matrix(off_b, len_b)?;
        let (starts, shots) = self.turned_audio(off, len)?;
        Ok(Plan { off, shapes, matrix, tracks, starts, shots, tails })
    }

    /// Why the arrangement cannot be turned by `off` (see the module notes), if so.
    fn one_refusal(&self, off: i64) -> Res<()> {
        let meta = &self.projects.meta;
        // A song part plays against the transport's beats counted straight on (and a chord take
        // records on them): turned under it while it plays, it would go on out of step with
        // the music. Stopped, a part starts again on the new bar lines when played.
        if self.sections.take.is_some() {
            return Err("a chord take is recording: keep it or throw it away first".into());
        }
        if self.sections.play.is_some() && self.sec_playing() {
            return Err("a song part is playing: stop it first".into());
        }
        if meta.tracks.values().any(|s| s.pattern.is_some()) {
            return Err("a code pattern counts its bars from the start".into());
        }
        let m = &meta.matrix;
        if m.rows.iter().any(|r| r.enabled && !r.targets.is_empty() && matches!(r.source, Source::Shape { .. })) {
            return Err("a canvas shape drives the matrix: its curve would not turn round".into());
        }
        // A tangent drawn by hand is read as its curve, held from its end round to its start:
        // it turns with its shape, unless the shape is cut in two at the new start.
        let q = soundcraft_time::TICKS_PER_QUARTER as f64;
        let cut = |id: u64| {
            let across = |s: &Shape| s.bounds().is_some_and(|b| b.0 < off as f64 / q - 1e-9 && b.1 > off as f64 / q + 1e-9);
            crate::model::physics::find(&self.canvas.shapes, id).is_some_and(|(_, t)| t.curve.is_some())
                && crate::model::physics::carriers(&self.canvas.shapes, id).any(across)
        };
        if m.rows.iter().any(|r| r.enabled && !r.targets.is_empty() && matches!(r.source, Source::Tangent { id } if cut(id))) {
            return Err("a tangent drawn by hand would be cut in two at the new start".into());
        }
        let eighth = soundcraft_time::TICKS_PER_QUARTER / 2;
        let swung = meta.swing > 1e-9 || meta.tracks.values().any(|s| s.swing.is_some_and(|w| w > 1e-9));
        if swung && off % eighth != 0 {
            return Err("with shuffle on, the 1 goes on an 8th".into());
        }
        if self.studio.engine.session().key_signatures.iter().any(|k| k.0 > 0) {
            return Err("a key change past the start would move".into());
        }
        let len = self.studio.total_ticks();
        for p in self.studio.parts.values() {
            if p.window <= len && len % p.window.max(1) != 0 {
                return Err("a piano roll part's loop does not divide the arrangement".into());
            }
        }
        Ok(())
    }

    /// Whether physics plays (see the module notes): a row switched on with targets that reads a
    /// tangent there is, or has a physics transformer that changes anything.
    pub(super) fn live_physics(&self) -> bool {
        let shapes = &self.canvas.shapes;
        self.projects.meta.matrix.rows.iter().filter(|r| r.enabled && !r.targets.is_empty()).any(|r| {
            // A tangent drawn by hand has no ball: its curve turns with its shape.
            r.physics().is_some_and(|p| !p.is_default())
                || matches!(r.source, Source::Tangent { id } if crate::model::physics::find(shapes, id).is_some_and(|(_, t)| t.curve.is_none()))
        })
    }

    /// The track settings turned: a piano roll take kept whole lets go (its notes, turned, are
    /// the track's own); imported notes' details move with their notes.
    fn turned_tracks(&self, off: i64, len: i64) -> Res<settings::Tracks> {
        let mut tracks = self.projects.meta.tracks.clone();
        for s in tracks.values_mut() {
            s.take = None;
            if let Some(d) = &s.detail {
                let mut out = Vec::with_capacity(d.0.len());
                for x in d.0.iter() {
                    let (mut at, mut key) = (x.at(), x.key());
                    let to = rotate::turned(at.start, off, len);
                    if to + at.length > len || key.start - at.start + to < 0 || key.start - at.start + to + key.length > len {
                        return Err("an imported note crosses the new 1".into());
                    }
                    key.start += to - at.start;
                    at.start = to;
                    out.push(Detail::new(at, key, x.velocity()));
                }
                s.detail = Some(Details(Arc::new(out)));
            }
        }
        Ok(tracks)
    }

    /// Checks the turned shapes render the old notes turned (a held note across the cut in two).
    /// Only what the arrangement's end does to a note may differ, as nothing reaches past it:
    /// two halves the old end made may be one note again, one that rang into it (by its ink or
    /// a length of its own) may ring on, and one that rings past the new end is cut there.
    /// Returns how many are.
    fn same_notes(&self, shapes: &[Shape], tracks: &settings::Tracks, off: i64, len: i64) -> Res<usize> {
        let both = |old: &[Shape], new: &[Shape]| -> (Played, Played) {
            let played = |shapes: &[Shape], tracks: &settings::Tracks| super::canvas::render_for(&self.studio, shapes, self.view.grid, tracks);
            let want = played(old, &self.projects.meta.tracks)
                .iter()
                .flat_map(|r| {
                    let (inst, pitch) = (r.inst, r.key.pitch);
                    rotate::turned_note(r.key.start, r.key.length, off, len, true).into_iter().map(move |(s, l)| (inst, s, pitch, l))
                })
                .collect();
            (want, played(new, tracks).iter().map(|r| (r.inst, r.key.start, r.key.pitch, r.key.length)).collect())
        };
        let (want, got) = both(&self.canvas.shapes, shapes);
        if want == got {
            return Ok(0);
        }
        // As the grid has them, without ink and lengths of their own: the same.
        let bare = |v: &[Shape]| -> Vec<Shape> {
            let mut v = v.to_vec();
            for s in &mut v {
                s.ink = None;
                s.anchors.iter_mut().filter_map(|a| a.note.as_mut()).for_each(|m| m.len = None);
            }
            v
        };
        let seam = len - off;
        let (a, b) = both(&bare(&self.canvas.shapes), &bare(shapes));
        let same = a == b || healed(&a, seam) == healed(&b, seam);
        let cut =
            same.then(|| tails_cut(&want, &got, seam, len).or_else(|| tails_cut(&healed(&want, seam), &healed(&got, seam), seam, len))).flatten();
        cut.ok_or_else(|| "a shape would play otherwise there (it stands out past the ends, or off its grid)".into())
    }

    /// The matrix turned: each curve by where its rows read it, each auto-automate loop by its
    /// phase (`off` and the arrangement `len` in beats).
    fn turned_matrix(&self, off: f64, len: f64) -> Res<Matrix> {
        let mut m = self.projects.meta.matrix.clone();
        // Each curve's turn (a part of its cycle): none read by a loop only.
        let mut phase: BTreeMap<u64, Option<f64>> = BTreeMap::new();
        for r in &m.rows {
            let Source::Curve { id } = r.source else { continue };
            let p = match r.cycle {
                Some(_) => None,
                None => Some((off * matrix::speed_ratio(r.standard().speed) / len).rem_euclid(1.0)),
            };
            let same = |a: Option<f64>, b: Option<f64>| match (a, b) {
                (None, None) => true,
                (Some(a), Some(b)) => (a - b).abs() < 1e-9 || (a - b).abs() > 1.0 - 1e-9,
                (Some(x), None) | (None, Some(x)) => x.abs() < 1e-9 || x > 1.0 - 1e-9,
            };
            match phase.get(&id) {
                Some(q) if !same(*q, p) => return Err("a curve is read at two speeds".into()),
                Some(_) => {}
                None => {
                    phase.insert(id, p);
                }
            }
        }
        for c in &mut m.curves {
            // A curve no row reads turns with the arrangement, as it is drawn across it.
            let p = phase.get(&c.id).copied().unwrap_or(Some((off / len).rem_euclid(1.0)));
            let Some(p) = p else { continue };
            let turned = rotate::turned_curve(&c.strokes, p);
            let n = matrix::points_for(len);
            let (a, b) = (matrix::curve_signal(&c.strokes, n), matrix::curve_signal(&turned, n));
            let k = (p * n as f64).round() as usize;
            let err: f32 = (0..n).map(|i| (b[i] - a[(i + k) % n]).abs()).sum::<f32>() / n as f32;
            if err > 0.01 {
                return Err(format!("the curve \"{}\" would not turn round cleanly", c.name));
            }
            c.strokes = turned;
        }
        for r in &mut m.rows {
            if let Some(c) = r.cycle.as_mut() {
                c.at = (c.at - off).rem_euclid(c.beats.max(1e-9));
            }
        }
        Ok(m)
    }

    /// Piano roll parts' and audio loops' new starts, and one-shots' new places (bars).
    fn turned_audio(&self, off: i64, len: i64) -> Res<(Vec<(TrackId, i64)>, Vec<(TrackId, f64)>)> {
        let mut starts = Vec::new();
        for t in self.studio.parts.keys() {
            if let Some((start, w)) = self.start_of(*t) {
                starts.push((*t, (start + off).rem_euclid(w.max(1))));
            }
        }
        let mut shots = Vec::new();
        let tpb = self.studio.ticks_per_bar().max(1);
        for a in self.studio.audio_tracks().into_iter().filter(|a| a.source.is_some()) {
            let s = self.settings_of(a.track);
            match a.layout.mode {
                crate::model::audio::Mode::Loop => {
                    let Some((start, w)) = self.start_of(a.track) else { continue };
                    if w <= len && len % w != 0 {
                        return Err("an audio loop does not divide the arrangement".into());
                    }
                    if a.layout.phase.is_none() && a.clips.first().is_some_and(|c| c.0 > 0) {
                        return Err("an audio loop starts after the arrangement's start".into());
                    }
                    starts.push((a.track, (start + off).rem_euclid(w.max(1))));
                }
                crate::model::audio::Mode::OneShot => {
                    if s.keep.is_some() {
                        return Err("a one-shot keeps playing across the wraps".into());
                    }
                    let Some(&(at, ticks)) = a.clips.first() else { continue };
                    let end = (at + ticks).min(len);
                    let fits = (at >= off && at + ticks <= len) || end <= off;
                    if !fits {
                        return Err("an audio one-shot plays across the new 1".into());
                    }
                    shots.push((a.track, rotate::turned(at, off, len) as f64 / tpb as f64));
                }
            }
        }
        Ok((starts, shots))
    }
}

#[cfg(test)]
mod tests;
