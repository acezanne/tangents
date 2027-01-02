//! The bar buttons right of the canvas and the piano roll (see `model::bars`): "+4", "+1", "×2",
//! "/2", "−1" and "−4", each one undo step ("+4" is "+1" four times over, "−4" cuts as "−1").
//!
//! **×2** copies everything in the first half into the second, so the doubled arrangement plays
//! as the old one twice:
//! - the canvas shapes (each whole, with its instrument, wave and envelope; the instruments'
//!   mutes and modes are the tracks', and cover the copies), and the notes they render;
//! - the hand-drawn notes of every instrument (canvas and piano roll) and every drum hit, with
//!   velocity and variation; a note or hit that would reach past the new end is cut there;
//! - every automation lane (synth parameters and drum variance), wrap and all;
//! - the matrix's curves (they span the arrangement: each is squeezed into both halves, so a row
//!   plays as it did at any speed); a movement take is a curve, so it repeats too. Not an
//!   auto-automate loop: it plays on its own cycle, counted from the arrangement's start straight
//!   on, so it is left as it is and goes on as it did (one longer than the arrangement plays
//!   through, a shorter one keeps looping; see `bars::retimed_curves`);
//! - the details of notes an imported MIDI file rendered (timing and velocity), onto the copies;
//! - audio loops run on into the second half (as long as the loop divides the old length, it is
//!   the same); code patterns render again over the new length.
//!
//! What cannot be: an audio one-shot is one clip and plays once; a matrix row that reads a canvas
//! shape reads that one shape (the copy is another); drum variance is decided step by step and
//! plays a variation of its own in the second half; a piano roll take kept whole lets go (its
//! notes, doubled, are the track's own). A shape that starts before the end and runs past it
//! keeps running into the second half (only its copy is cut, at the new end). The loop is the
//! arrangement, so it stays the whole of it.
//!
//! **/2** and **−1** cut the arrangement: everything that starts at or past the new end goes
//! (notes, hits, automation points, the canvas shapes, and for /2 the second half of every
//! matrix curve, the first stretched over the pass, an auto-automate loop left whole as for ×2);
//! notes reaching past it are cut; an undo brings it all back. ×2 then /2 is the arrangement as
//! it was.
//!
//! **Playing**, the loop follows the new length at once (`hand_session`): ×2 plays on into the
//! second half; a cut with the playhead past the new end moves it to the same place in the bar
//! a whole number of the new lengths earlier, so the beat goes on.

use super::Tangents;
use crate::model::bars::{self, BarStep};
use crate::model::settings::Details;
use std::sync::Arc;

impl Tangents {
    /// The open project and its arrangement's length, as an update begins.
    pub(super) fn length_now(&self) -> (String, i64) {
        (self.projects.meta.id.clone(), self.studio.bars())
    }

    /// The arrangement grew or shrank in this update, whatever did it (a bar button, a kept
    /// take, a loop's "fit arrangement", an agent, undo, …), the project the same: as "fit" does,
    /// once nothing is held.
    pub(super) fn length_follow(&mut self, was: &(String, i64)) {
        let now = self.length_now();
        if now.0 != was.0 {
            self.view.length_changed = false;
        } else if now.1 != was.1 {
            self.view.length_changed = true;
        }
        if self.view.length_changed && !self.gesture_in_progress() {
            self.view.length_changed = false;
            self.zoom_msg(&super::Message::ZoomFit);
        }
    }

    /// A bar button pressed: what it does, unless it cannot (then it says why).
    /// Escape: the canvas's bar buttons folded again. Whether it took the key.
    pub(super) fn bars_escape(&mut self) -> bool {
        std::mem::take(&mut self.view.bars_open)
    }

    pub(super) fn bar_step(&mut self, step: BarStep) {
        let bars = self.studio.bars();
        if let Some(why) = step.refusal(bars) {
            self.status = Some((why.to_string(), std::time::Instant::now()));
            return;
        }
        match step {
            BarStep::Add => self.add_bars(1),
            BarStep::Add4 => self.add_bars(4),
            BarStep::Double => self.double_bars(),
            BarStep::Halve | BarStep::Remove | BarStep::Remove4 => self.cut_bars(step.bars_after(bars), step == BarStep::Halve),
        }
    }

    /// "+1" (`n` 1) and "+4": `n` bars, each a copy of the last one (see
    /// `Studio::duplicate_last_bar`; the canvas shapes starting in the last bar are copied too,
    /// whole), in one gesture: one undo step.
    fn add_bars(&mut self, n: usize) {
        let key = self.studio.gesture("duplicate-bar");
        let q = soundcraft_time::TICKS_PER_QUARTER as f64;
        let bar = self.studio.ticks_per_bar() as f64 / q;
        let mut shapes = self.canvas.shapes.clone();
        let r = (0..n)
            .try_for_each(|_| {
                let end = self.studio.duplicate_last_bar(&key)?;
                shapes = crate::model::shapes::with_last_bar_copied(&shapes, end as f64 / q, bar);
                Ok(())
            })
            .and_then(|()| {
                // The matrix's curves stay where they are in time, the last bar's played again.
                let (new, b) = (self.studio.total_ticks() as f64 / q, bar);
                for k in (0..n).rev().map(|k| k as f64) {
                    let to = new - k * b;
                    let matrix = bars::retimed_curves(&self.projects.meta.matrix, |s| bars::grown_strokes(s, to - b, to, b));
                    self.projects.set_matrix(matrix);
                }
                // A fresh mark: undo takes the copied shapes away with the bars.
                let mark = self.new_mark();
                self.commit(&key, mark, shapes)
            });
        self.studio.end_gesture();
        if r.is_ok() {
            let (b, end) = (self.studio.ticks_per_bar(), self.studio.total_ticks());
            let last = end - n as i64 * b;
            self.link_bars(last - b, last, &(1..=n as i64).map(|k| k * b).collect::<Vec<_>>());
        }
        self.report(r);
    }

    /// "×2" (see the module notes).
    fn double_bars(&mut self) {
        let key = self.studio.gesture("double-bars");
        let r = self.grow_in(&key, 2 * self.studio.bars());
        self.studio.end_gesture();
        self.report(r);
    }

    /// Within gesture `key`: the arrangement `bars` long (more than now), the old one played over
    /// and over into the new bars (the ×2 copy, generalised: 4 → 12 triples, 4 → 6 copies the
    /// first half once more; see the module notes and `Studio::tile`).
    pub(super) fn grow_in(&mut self, key: &str, bars: i64) -> Result<(), String> {
        let new_end = bars * self.studio.ticks_per_bar();
        let end = self.studio.tile(key, new_end)?;
        let q = soundcraft_time::TICKS_PER_QUARTER as f64;
        let shapes = bars::tiled_shapes(&self.canvas.shapes, end as f64 / q, new_end as f64 / q);
        let times = new_end as f64 / end.max(1) as f64;
        let matrix = bars::retimed_curves(&self.projects.meta.matrix, |s| bars::tiled_strokes(s, times));
        let mut tracks = self.projects.meta.tracks.clone();
        for s in tracks.values_mut() {
            s.take = None;
            if let Some(d) = &s.detail {
                s.detail = Some(Details(Arc::new(bars::tiled_details(&d.0, end, new_end))));
            }
        }
        self.projects.set_tracks(tracks);
        self.projects.set_matrix(matrix);
        // A fresh mark: undo brings back the shapes, the curves and the settings before.
        let mark = self.new_mark();
        self.commit_laid(key, mark, shapes)?;
        let later: Vec<i64> = (1..).map(|k| k * end).take_while(|at| *at < new_end).collect();
        self.link_bars(0, end, &later);
        Ok(())
    }

    /// "−1", "−4" and "/2": the arrangement `bars` long (see the module notes); `halve`, the matrix's
    /// curves keep their first half (an auto-automate loop stays whole).
    fn cut_bars(&mut self, bars: i64, halve: bool) {
        let key = self.studio.gesture("bars");
        let r = self.cut_in(&key, bars, halve);
        self.studio.end_gesture();
        self.report(r);
        super::keep_the_beat(&self.player, &self.studio);
    }

    /// Within gesture `key`: the arrangement `bars` long (fewer than now), what starts past the
    /// new end removed (see the module notes).
    pub(super) fn cut_in(&mut self, key: &str, bars: i64, halve: bool) -> Result<(), String> {
        let old = self.studio.total_ticks() as f64;
        self.studio.set_bars(key, bars)?;
        let new = self.studio.total_ticks() as f64;
        let beats = self.studio.total_ticks() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
        let shapes = bars::cut_shapes(&self.canvas.shapes, beats);
        let matrix = bars::retimed_curves(&self.projects.meta.matrix, |s| if halve { bars::halved_strokes(s) } else { bars::kept_strokes(s, old, new) });
        if shapes == self.canvas.shapes && matrix == self.projects.meta.matrix {
            return self.rerender(key);
        }
        self.projects.set_matrix(matrix);
        let mark = self.new_mark();
        self.commit(key, mark, shapes)
    }
}

#[cfg(test)]
mod tests {
    use crate::app::roll::tests_support::app;
    use crate::app::{Message, Tangents};
    use crate::model::bars::BarStep;
    use crate::model::matrix::Curve;
    use crate::model::notes::NoteKey;
    use crate::model::shapes::{Anchor, Pt, Shape};
    use crate::ui::canvas::CanvasInput;

    const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

    fn press(a: &mut Tangents, step: BarStep) {
        let _ = a.update(Message::Canvas(CanvasInput::Bars(step)));
    }

    fn line(inst: usize, pts: &[(f64, f64)]) -> Shape {
        Shape::new(inst, pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect())
    }

    /// Everything time-based, as compared: shapes, curves, hand notes, rendered notes, drum hits
    /// (with variation), the cutoff lane's value every sixteenth over the arrangement (its points
    /// may differ where they sound the same), the audio clips, the bars.
    #[derive(Debug, PartialEq)]
    struct Content {
        bars: i64,
        shapes: Vec<Shape>,
        curves: Vec<Vec<Shape>>,
        hand: Vec<(NoteKey, u8)>,
        rendered: Vec<NoteKey>,
        hits: Vec<crate::studio::FullHit>,
        lane: Vec<f32>,
        audio: Vec<(i64, i64)>,
    }

    fn content(a: &Tangents) -> Content {
        let s = &a.studio;
        let clip = s.instruments()[0].clip;
        let mut hand = s.hand_notes_of(clip);
        hand.sort_by_key(|(n, _)| (n.start, n.pitch));
        let mut rendered: Vec<NoteKey> = s.rendered().into_iter().map(|r| r.key).collect();
        rendered.sort_by_key(|n| (n.start, n.pitch));
        let mut hits = s.drum_hits_full(s.drums);
        hits.sort_by_key(|h| (h.1, h.0));
        Content {
            bars: s.bars(),
            shapes: a.canvas.shapes.clone(),
            curves: a.projects.meta.matrix.curves.iter().map(|c| c.strokes.clone()).collect(),
            hand,
            rendered,
            hits,
            lane: lane(a, s.total_ticks()),
            audio: s.audio_tracks().into_iter().flat_map(|t| t.clips).collect(),
        }
    }

    /// Two bars of everything: shapes, a curve, hand notes, drum hits on two variations, a cutoff
    /// lane that starts late and ends high (so the wrap jumps), a bar-long audio loop.
    fn filled() -> (Tangents, crate::tempdir::TempFile) {
        let mut a = app();
        let bar = a.studio.ticks_per_bar();
        a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
        let rate = a.studio.engine.session().sample_rate.hz();
        let wav = crate::audio_tracks::tests::wav("loop.wav", 2.0, rate);
        let r = a.studio.action("fill", |s, k| {
            s.add_note(k, &NoteKey { pitch: 60, start: 0, length: Q })?;
            s.add_note(k, &NoteKey { pitch: 67, start: bar + Q, length: 2 * Q })?;
            let d = s.drums;
            s.add_drum_hits(k, d, &[(0, 0, Q / 4, 110, 0), (1, Q, Q / 4, 90, 2), (0, bar + 2 * Q, Q / 4, 70, 1)])?;
            s.add_point(k, "cutoff", Q, 400.0)?;
            s.add_point(k, "cutoff", bar + 3 * Q, 6000.0)?;
            s.import_audio(k, wav.to_str().unwrap()).map(drop)
        });
        r.unwrap();
        // The curve first, so the shapes' mark keeps it (an undo goes back to that mark).
        let mut m = a.projects.meta.matrix.clone();
        m.curves.push(Curve { id: 7, name: "sweep".into(), strokes: vec![line(0, &[(0.1, 0.3), (0.8, 0.9)])] });
        a.projects.set_matrix(m);
        a.edit_shapes("shapes", vec![line(0, &[(0.0, 0.0), (2.0, 3.0)]), line(0, &[(4.5, 1.0), (7.0, 2.0)])]);
        assert!(a.status.is_none(), "{:?}", a.status);
        (a, wav)
    }

    /// The view "fit" gives here, and the one there is.
    fn fitted(a: &mut Tangents) -> [(crate::model::viewport::Viewport, f32); 2] {
        a.finish_glide();
        let is = (a.view.vp, a.view.v_zoom);
        let _ = a.update(Message::ZoomFit);
        a.finish_glide();
        [is, (a.view.vp, a.view.v_zoom)]
    }

    #[test]
    fn a_changed_length_is_fitted_whatever_changed_it_and_undone_too() {
        let mut a = app();
        a.editors_h.set(900.0);
        let steps = [BarStep::Add, BarStep::Add4, BarStep::Double, BarStep::Halve, BarStep::Remove, BarStep::Remove4];
        let mut all: Vec<Message> = vec![];
        for s in steps {
            all.extend([Message::Roll(crate::ui::piano_roll::RollInput::Bars(s)), Message::Undo, Message::Redo]);
        }
        for m in all {
            let _ = a.update(Message::ZoomH(0.9));
            let _ = a.update(Message::ZoomV(0.9));
            a.finish_glide();
            let bars = a.studio.bars();
            let _ = a.update(m.clone());
            assert_ne!(a.studio.bars(), bars, "{m:?}");
            let [is, fit] = fitted(&mut a);
            assert_eq!(is, fit, "{m:?}");
        }
    }

    #[test]
    fn content_alone_and_another_project_leave_the_view() {
        let mut a = app();
        let _ = a.update(Message::ZoomH(0.9));
        a.finish_glide();
        let was = a.view.vp;
        let r = a.studio.action("note", |s, k| s.add_notes_with(k, &[(NoteKey { pitch: 60, start: 0, length: 240 }, 100)]));
        r.unwrap();
        let _ = a.update(Message::Tick(std::time::Instant::now()));
        let _ = a.update(Message::Undo);
        a.finish_glide();
        assert_eq!(a.view.vp, was);
        // Another project, of another length: opened as it always was.
        let before = ("another".to_string(), a.studio.bars() + 3);
        a.length_follow(&before);
        a.finish_glide();
        assert_eq!(a.view.vp, was);
        // Changed while something is held: fitted once it is let go.
        let before = (a.length_now().0, a.studio.bars() + 3);
        a.tempo_key = Some("held".into());
        a.length_follow(&before);
        assert!(a.view.length_changed && a.view.vp == was && a.view.glide.is_none());
        a.tempo_key = None;
        let now = a.length_now();
        a.length_follow(&now);
        let [is, fit] = fitted(&mut a);
        assert!(is == fit && is.0 != was && !a.view.length_changed);
    }

    #[test]
    fn doubling_copies_every_kind_into_the_second_half() {
        let (mut a, _wav) = filled();
        let one = content(&a);
        let l = a.studio.total_ticks();
        press(&mut a, BarStep::Double);
        assert!(a.status.is_none(), "{:?}", a.status);
        let two = content(&a);
        assert_eq!(two.bars, 4);
        let beats = l as f64 / Q as f64;
        // Shapes: the old ones, then each a pass later.
        let moved: Vec<Shape> = one.shapes.iter().map(|s| s.shifted(beats, 0.0)).collect();
        assert_eq!(two.shapes, [one.shapes.clone(), moved].concat());
        // Notes, rendered notes and hits: the first half as before, the second the same a pass on.
        let halves = |v: &[(i64, String)]| -> (Vec<String>, Vec<String>) {
            let first = v.iter().filter(|x| x.0 < l).map(|x| format!("{} {}", x.0, x.1)).collect();
            let second = v.iter().filter(|x| x.0 >= l).map(|x| format!("{} {}", x.0 - l, x.1)).collect();
            (first, second)
        };
        let hand: Vec<(i64, String)> = two.hand.iter().map(|(n, v)| (n.start, format!("{} {} {v}", n.pitch, n.length))).collect();
        let rendered: Vec<(i64, String)> = two.rendered.iter().map(|n| (n.start, format!("{} {}", n.pitch, n.length))).collect();
        let hits: Vec<(i64, String)> = two.hits.iter().map(|h| (h.1, format!("{} {} {} {}", h.0, h.2, h.3, h.4))).collect();
        for (what, v, n) in [("hand notes", hand, one.hand.len()), ("rendered", rendered, one.rendered.len()), ("hits", hits, one.hits.len())] {
            let (first, second) = halves(&v);
            assert_eq!(first.len(), n, "{what}: the first half as it was");
            assert_eq!(first, second, "{what}: the second half is the first");
        }
        assert!(two.hits.iter().any(|h| h.1 >= l && h.4 == 2), "a hit's variation is copied");
        // The lane: the first pass as before, the wrap's jump kept, then the same again.
        assert_eq!(two.lane.len(), 2 * one.lane.len());
        for (k, v) in one.lane.iter().enumerate() {
            let (a1, a2) = (two.lane[k], two.lane[k + one.lane.len()]);
            assert!((v - a1).abs() < 1.0 && (v - a2).abs() < 1.0, "cutoff at sixteenth {k}: {v} | {a1} | {a2}");
        }
        // The curve plays twice over; the audio loop runs on.
        let c1 = crate::model::matrix::curve_signal(&one.curves[0], 400);
        let c2 = crate::model::matrix::curve_signal(&two.curves[0], 800);
        assert!((0..800).all(|k| (c2[k] - c1[k % 400]).abs() < 0.01), "the curve twice");
        assert_eq!(two.audio.len(), 2 * one.audio.len(), "the loop fills the new half: {:?}", two.audio);
        // ×2 then /2: as it was. Undo and redo of the doubling.
        press(&mut a, BarStep::Halve);
        assert_eq!(content(&a), one, "×2 then /2");
        let _ = a.update(Message::Undo);
        assert_eq!(content(&a), two, "undo of /2");
        let _ = a.update(Message::Undo);
        assert_eq!(content(&a), one, "undo of ×2: everything as it was");
        let _ = a.update(Message::Redo);
        assert_eq!(content(&a), two, "redo");
    }

    /// The synth's cutoff lane every sixteenth up to `end` (ticks).
    fn lane(a: &Tangents, end: i64) -> Vec<f32> {
        let pts = a.studio.lane_points(a.studio.synth, "cutoff");
        (0..end).step_by(Q as usize / 4).map(|t| crate::model::automation::value_at(&pts, t as f64).unwrap_or(0.0)).collect()
    }

    /// `got` is `one` (an arrangement `l` ticks long) played over and over to `new_end`: the
    /// shapes tiled, the notes and hits of each pass those of the first (cut at the new end),
    /// the lane the same in every pass.
    fn assert_tiled(one: &Content, got: &Content, l: i64, new_end: i64) {
        let beats = |t: i64| t as f64 / Q as f64;
        assert_eq!(got.bars * l / one.bars, new_end);
        assert_eq!(got.shapes, crate::model::bars::tiled_shapes(&one.shapes, beats(l), beats(new_end)));
        let passes = |v: Vec<(i64, i64, String)>, first: Vec<(i64, i64, String)>| {
            let mut want: Vec<String> = Vec::new();
            let mut by = 0;
            while by < new_end {
                want.extend(first.iter().filter(|x| x.0 + by < new_end).map(|x| format!("{} {} {}", x.0 + by, x.1.min(new_end - x.0 - by), x.2)));
                by += l;
            }
            let mut got: Vec<String> = v.iter().map(|x| format!("{} {} {}", x.0, x.1, x.2)).collect();
            want.sort();
            got.sort();
            assert_eq!(got, want);
        };
        let hand = |c: &Content| c.hand.iter().map(|(n, v)| (n.start, n.length, format!("{} {v}", n.pitch))).collect::<Vec<_>>();
        let hits = |c: &Content| c.hits.iter().map(|h| (h.1, h.2, format!("{} {} {}", h.0, h.3, h.4))).collect::<Vec<_>>();
        passes(hand(got), hand(one));
        passes(hits(got), hits(one));
        let n = one.lane.len();
        assert!(got.lane.iter().enumerate().all(|(i, v)| (v - one.lane[i % n]).abs() < 1e-3), "the lane, pass by pass");
    }

    /// "fit arrangement" on a piano roll part: the arrangement the part's bars, the other tracks
    /// tiled (×2, ×3, and one and a half times), the part not; one undo step.
    #[test]
    fn fitting_to_a_part_tiles_the_other_tracks_into_any_length() {
        for bars in [4, 6, 3] {
            let (mut a, _wav) = filled();
            let t = crate::app::parts::tests::give_part(&mut a, bars);
            let one = content(&a);
            let l = a.studio.total_ticks();
            let clip = a.studio.roll_tracks().into_iter().find(|i| i.track == t).unwrap().clip;
            let part = a.studio.hand_notes_of(clip);
            let _ = a.update(Message::Part(crate::app::parts::PartMsg::Fit(t.0)));
            assert!(a.status.is_none(), "{:?}", a.status);
            let got = content(&a);
            assert_eq!(got.bars, bars);
            assert_tiled(&one, &got, l, bars * a.studio.ticks_per_bar());
            assert_eq!(a.studio.hand_notes_of(clip), part, "the part is not copied");
            let _ = a.update(Message::Undo);
            assert_eq!(content(&a), one, "one undo step");
        }
    }

    /// Fitting to a shorter part cuts as "/2" does.
    #[test]
    fn fitting_to_a_shorter_part_cuts() {
        let (mut a, _wav) = filled();
        let t = crate::app::parts::tests::give_part(&mut a, 1);
        let (mut b, _wav2) = filled();
        let _ = crate::app::parts::tests::give_part(&mut b, 1);
        let _ = a.update(Message::Part(crate::app::parts::PartMsg::Fit(t.0)));
        press(&mut b, BarStep::Halve);
        assert_eq!(content(&a), content(&b));
    }

    #[test]
    fn cutting_removes_what_starts_past_the_end_and_undo_brings_it_back() {
        let (mut a, _wav) = filled();
        let one = content(&a);
        press(&mut a, BarStep::Remove);
        let cut = content(&a);
        assert_eq!(cut.bars, 1);
        assert_eq!(cut.shapes.len(), 1, "the shape in the second bar goes, as its notes do");
        let bar = a.studio.ticks_per_bar();
        assert_eq!(cut.hand, one.hand.iter().filter(|n| n.0.start < bar).copied().collect::<Vec<_>>());
        assert_eq!(cut.hits, one.hits.iter().filter(|h| h.1 < bar).copied().collect::<Vec<_>>());
        assert!(cut.hits.len() < one.hits.len());
        let _ = a.update(Message::Undo);
        assert_eq!(content(&a), one);
        press(&mut a, BarStep::Halve);
        assert_eq!(content(&a).curves[0], crate::model::bars::halved_strokes(&one.curves[0]), "the curve's first half over the pass");
    }

    /// The doubled arrangement bounced is the old one exported as two passes (no tail).
    #[test]
    fn a_doubled_bounce_is_the_old_one_played_twice() {
        use crate::studio::Studio;
        let dir = crate::tempdir::TempDir::new("tangents-double-bounce");
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Studio::new().unwrap();
        let bar = s.ticks_per_bar();
        s.action("fill", |s, k| {
            s.set_bars(k, 2)?;
            s.add_note(k, &NoteKey { pitch: 57, start: Q / 2, length: Q })?;
            s.add_note(k, &NoteKey { pitch: 64, start: bar + Q, length: 3 * Q })?;
            let d = s.drums;
            s.add_drum_hits(k, d, &[(1, Q, Q / 4, 100, 0), (2, bar + 2 * Q, Q / 4, 80, 0)])?;
            s.add_point(k, "cutoff", Q, 300.0)?;
            s.add_point(k, "cutoff", 2 * bar - Q, 7000.0).map(drop)
        })
        .unwrap();
        let twice = dir.join("twice.wav");
        let mut job = s.export_job(&twice, 2, 0.0, &[]).unwrap();
        while job.step(|| true).unwrap().is_none() {}
        s.action("double", |s, k| s.double(k).map(drop)).unwrap();
        let doubled = dir.join("doubled.wav");
        s.bounce(&doubled).unwrap();
        let (a, b) = (crate::probe::read_wav_left(&twice).unwrap(), crate::probe::read_wav_left(&doubled).unwrap());
        let n = usize::try_from(s.loop_range().1).unwrap();
        assert!(a.len() >= n && b.len() >= n, "{} {} {n}", a.len(), b.len());
        let rms = |x: &mut dyn Iterator<Item = f32>| -> f32 {
            let (sum, k) = x.fold((0.0f64, 0usize), |(s, k), v| (s + f64::from(v * v), k + 1));
            (sum / k.max(1) as f64).sqrt() as f32
        };
        let level = rms(&mut a[..n].iter().copied());
        let diff = rms(&mut a[..n].iter().zip(&b[..n]).map(|(x, y)| x - y));
        assert!(level > 0.01, "it sounds: {level}");
        assert!(diff < level * 0.01, "the same within 1%: {diff} against {level}");
    }

    /// What matrix row `row` sends at song beat `b`, counted from the arrangement's start straight
    /// on across its loop (as the free clock counts it).
    fn heard(a: &Tangents, row: u64, b: f64) -> f32 {
        let r = a.projects.meta.matrix.rows.iter().find(|r| r.id == row).unwrap();
        let sig = a.row_signal(r).unwrap();
        soundcraft_mix::sample_signal(&sig, b / a.arrangement_beats() * a.row_ratio(r))
    }

    /// The owner's case: a one-bar arrangement with auto-automate loops, one four bars long, one
    /// two beats from beat 1, one three beats (off the bar lines), and a curve across the
    /// arrangement. ×2: every loop goes on as it did (the long one plays through, not cut to a
    /// bar and repeated), the curve plays twice; ×2 then /2 and an undo: the matrix as it was.
    #[test]
    fn auto_automate_loops_play_on_through_doubling() {
        use crate::model::matrix::{Cycle, Source, Target, What};
        let mut a = app();
        assert_eq!(a.studio.bars(), 1);
        let target = Target { track: a.studio.synth.0, what: What::Volume };
        let mut m = a.projects.meta.matrix.clone();
        let mut rows = Vec::new();
        for cycle in [Some(Cycle { beats: 16.0, at: 0.0 }), Some(Cycle { beats: 2.0, at: 1.0 }), Some(Cycle { beats: 3.0, at: 0.0 }), None] {
            let id = m.add_curve();
            m.curve_mut(id).unwrap().strokes = vec![line(0, &[(0.0, 0.1), (0.3, 0.9), (0.6, 0.2), (1.0, 0.7)])];
            let row = m.add_row(Source::Curve { id }, vec![target.clone()]).unwrap();
            m.row_mut(row).unwrap().cycle = cycle;
            rows.push(row);
        }
        a.projects.set_matrix(m);
        a.edit_shapes("shapes", vec![line(0, &[(0.0, 0.0), (2.0, 3.0)])]);
        let one = a.projects.meta.matrix.clone();
        let beats: Vec<f64> = (0..256).map(|k| f64::from(k) / 8.0).collect();
        let before: Vec<Vec<f32>> = rows.iter().map(|&r| beats.iter().map(|&b| heard(&a, r, b)).collect()).collect();
        press(&mut a, BarStep::Double);
        assert!(a.status.is_none(), "{:?}", a.status);
        assert_eq!(a.studio.bars(), 2);
        for (k, &r) in rows.iter().enumerate() {
            let after: Vec<f32> = beats.iter().map(|&b| heard(&a, r, b)).collect();
            let worst = before[k].iter().zip(&after).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
            assert!(worst < 0.02, "row {k}: off by {worst} after ×2");
        }
        let strokes = |m: &crate::model::matrix::Matrix| m.curves.iter().map(|c| c.strokes.clone()).collect::<Vec<_>>();
        let (was, now) = (strokes(&one), strokes(&a.projects.meta.matrix));
        assert_eq!(now[..3], was[..3], "the loops as they were");
        assert_ne!(now[3], was[3], "the curve across the arrangement twice over");
        let two = a.projects.meta.matrix.clone();
        press(&mut a, BarStep::Halve);
        assert_eq!(a.projects.meta.matrix, one, "×2 then /2");
        let _ = a.update(Message::Undo);
        assert_eq!(a.projects.meta.matrix, two, "undo of /2");
        let _ = a.update(Message::Undo);
        assert_eq!(a.projects.meta.matrix, one, "undo of ×2");
    }

    #[test]
    fn the_buttons_refuse_at_their_limits() {
        let mut a = app();
        assert_eq!(a.studio.bars(), 1);
        for step in [BarStep::Halve, BarStep::Remove] {
            press(&mut a, step);
            assert_eq!(a.studio.bars(), 1, "{step:?} at one bar");
            assert!(a.status.take().is_some(), "it says why");
        }
        press(&mut a, BarStep::Add);
        press(&mut a, BarStep::Add);
        press(&mut a, BarStep::Halve);
        assert_eq!(a.studio.bars(), 3, "an odd count does not halve");
        a.status = None;
        a.studio.action("bars", |s, k| s.set_bars(k, 500)).unwrap();
        press(&mut a, BarStep::Double);
        assert_eq!(a.studio.bars(), 500, "doubled would pass 999");
        a.studio.action("bars", |s, k| s.set_bars(k, 499)).unwrap();
        press(&mut a, BarStep::Double);
        assert_eq!(a.studio.bars(), 998);
        press(&mut a, BarStep::Halve);
        assert_eq!(a.studio.bars(), 499);
        // Four more would pass 999; four fewer would leave none.
        a.studio.action("bars", |s, k| s.set_bars(k, 996)).unwrap();
        press(&mut a, BarStep::Add4);
        assert_eq!(a.studio.bars(), 996, "+4 at 996");
        assert!(a.status.take().is_some(), "it says why");
        a.studio.action("bars", |s, k| s.set_bars(k, 4)).unwrap();
        press(&mut a, BarStep::Remove4);
        assert_eq!(a.studio.bars(), 4, "−4 at four bars");
        assert!(a.status.take().is_some(), "it says why");
    }

    /// "+4" is "+1" four times over in one undo step; "−4" cuts four bars as "−1" cuts one.
    #[test]
    fn four_bars_on_and_off_each_one_undo_step() {
        let (mut a, _wav) = filled();
        let one = content(&a);
        press(&mut a, BarStep::Add4);
        assert!(a.status.is_none(), "{:?}", a.status);
        let four = content(&a);
        assert_eq!(four.bars, one.bars + 4);
        let (mut b, _wav2) = filled();
        for _ in 0..4 {
            press(&mut b, BarStep::Add);
        }
        assert_eq!(content(&b), four, "as four +1s");
        let _ = a.update(Message::Undo);
        assert_eq!(content(&a), one, "one undo step");
        let _ = a.update(Message::Redo);
        assert_eq!(content(&a), four, "and redo");
        press(&mut a, BarStep::Remove4);
        assert_eq!(content(&a).bars, one.bars);
        let _ = a.update(Message::Undo);
        assert_eq!(content(&a), four, "−4 undone in one step");
    }

    /// The six buttons in the tail beside the grid: one column where the editor has room,
    /// else two by two; each whole in the tail and on the editor, none touching another.
    #[test]
    fn the_six_buttons_fit_the_tail() {
        use crate::model::viewport::TAIL;
        use crate::ui::piano_roll::tail_buttons;
        for h in [200.0, 240.0, 300.0, 400.0, 700.0] {
            let (label, b) = tail_buttons(iced::Size::new(900.0, h));
            let column = b.iter().all(|(_, c)| (c.x - label.x).abs() < 0.01);
            assert_eq!(column, h >= 300.0, "{h}: one column where there is room");
            if column {
                assert!(b.windows(2).all(|w| w[0].1.y < w[1].1.y), "{h}: top to bottom: +4 +1 ×2 /2 −1 −4");
            }
            for (s, c) in b {
                assert!((c.x - label.x).abs() + 14.0 <= TAIL / 2.0 + 0.01, "{h}: {s:?} in the tail");
                assert!(c.y - 14.0 > label.y && c.y + 14.0 <= h, "{h}: {s:?} under the label, on the editor");
            }
            for (i, (s, c)) in b.iter().enumerate() {
                for (t, d) in &b[i + 1..] {
                    assert!(c.distance(*d) >= 29.0, "{h}: {s:?} and {t:?} apart");
                }
            }
        }
    }

    #[test]
    fn the_label_counts_bars_one_bar_singular() {
        use crate::ui::piano_roll::bars_words;
        assert_eq!((bars_words(1), bars_words(2), bars_words(16)), ("1 bar".into(), "2 bars".into(), "16 bars".into()));
    }

    /// In the window, small and large: on the canvas only the "+/−" toggle shows under the
    /// label; pressed, the six show and still change the bars (staying open); a press
    /// elsewhere, or escape, folds them.
    #[test]
    fn in_the_window_the_canvas_bar_buttons_fold_under_one_toggle() {
        use crate::ui::piano_roll::folding_buttons;
        let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        for size in ["960x640", "1440x900"] {
            look.step(&format!("size={size}")).unwrap();
            let _ = look.app.update(Message::SetEditor(crate::state::Editor::Canvas));
            look.settle(&[]);
            let (ox, oy) = look.app.canvas_origin();
            let (_, toggle, six) = folding_buttons(look.app.view.roll_size, look.app.bars_shift());
            let at = |p: iced::Point| format!("click={},{}", ox + p.x, oy + p.y);
            // Where a button is now (the tail follows the grid's end as the bars change).
            let now = |look: &crate::look::Look, s: BarStep| {
                let (ox, oy) = look.app.canvas_origin();
                let c = folding_buttons(look.app.view.roll_size, look.app.bars_shift()).2.iter().find(|b| b.0 == s).unwrap().1;
                format!("click={},{}", ox + c.x, oy + c.y)
            };
            for (_, c) in six {
                assert!(oy + c.y + 14.0 <= look.app.view.window_h && ox + c.x + 14.0 <= look.app.view.window_w, "{size}: inside the window");
            }
            // At rest: the six are not there.
            let bars = look.app.studio.bars();
            let add = six.iter().find(|(s, _)| *s == BarStep::Add).unwrap().1;
            look.step(&at(add)).unwrap();
            assert_eq!(look.app.studio.bars(), bars, "{size}: folded: no +1 there");
            assert!(!look.app.view.bars_open);
            look.step(&at(toggle)).unwrap();
            assert!(look.app.view.bars_open, "{size}: the toggle opens them");
            look.step(&now(&look, BarStep::Add)).unwrap();
            look.step(&now(&look, BarStep::Add)).unwrap();
            assert_eq!(look.app.studio.bars(), bars + 2, "{size}: +1 twice, open all the while");
            assert!(look.app.view.bars_open);
            look.step(&now(&look, BarStep::Remove)).unwrap();
            assert_eq!(look.app.studio.bars(), bars + 1, "{size}: −1");
            // Pressed again: folded; escape and a press elsewhere fold them too.
            let (ox, oy) = look.app.canvas_origin();
            let toggle = folding_buttons(look.app.view.roll_size, look.app.bars_shift()).1;
            let at = |p: iced::Point| format!("click={},{}", ox + p.x, oy + p.y);
            look.step(&at(toggle)).unwrap();
            assert!(!look.app.view.bars_open, "{size}: the toggle folds them");
            look.step(&at(toggle)).unwrap();
            look.step("key=escape").unwrap();
            assert!(!look.app.view.bars_open, "{size}: escape folds them");
            look.step(&at(toggle)).unwrap();
            look.step(&format!("click={},{}", ox + toggle.x - 200.0, oy + toggle.y)).unwrap();
            assert!(!look.app.view.bars_open, "{size}: a press elsewhere folds them");
            let r = look.app.studio.action("bars", |s, k| s.set_bars(k, bars));
            look.app.report(r);
        }
    }
}
