//! Slides in the app: a slide handle's drag (one undo step, the ring first), the bend it puts in
//! the track's clip, what each built-in instrument plays of it (the mixdown and the live path),
//! the bend range where it applies (and the clamp), the overlap warning, old projects as they
//! were.

use super::super::roll::tests_support::app;
use crate::app::{Message, Part, Tangents};
use crate::model::canvas::slide_spot;
use crate::model::note_grips::slide::{SlideSide, slides_at, with_slide};
use crate::model::shapes::{Anchor, Pt, Shape};
use crate::model::transform::Mods;
use crate::state::{CanvasTool, Editor};
use crate::ui::canvas::CanvasInput;
use iced::Point;
use soundcraft_playback::Player;

/// Flat for a beat, up a scale's octave (seven lines) over two, flat for two.
fn ramp() -> Shape {
    let pts = [(0.0, 0.1), (1.0, 0.1), (3.0, 7.1), (5.0, 7.1)];
    Shape::new(0, pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect())
}

fn setup(instrument: Option<&str>) -> Tangents {
    let mut a = app();
    if let Some(i) = instrument {
        crate::piano_samples::ensure(true);
        crate::gm_bank::ensure(true);
        let _ = a.update(Message::SetInstrument(Part::Synth, i.into()));
    }
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    a.sync();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.edit_shapes("setup", vec![ramp()]);
    a.studio.reset_history();
    a.view.shape_sel = vec![0];
    a
}

fn screen(a: &Tangents, p: Pt) -> Point {
    let (x, y) = a.canvas_view().to_screen(p);
    Point::new(x, y)
}

fn drag(a: &mut Tangents, pts: &[Point], mods: Mods) {
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: pts[0], mods, double: false }));
    for p in &pts[1..] {
        let _ = a.update(Message::Canvas(CanvasInput::Drag { at: *p, mods }));
    }
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: pts[pts.len() - 1] }));
}

/// The synth track's slide events (ticks, cents).
fn slide_events(a: &Tangents) -> Vec<(i64, i32)> {
    let clip = a.studio.instruments()[0].clip;
    let s = a.studio.engine.session();
    match s.find_clip(clip).map(|(_, c)| &c.content) {
        Some(soundcraft_engine::model::ClipContent::Midi { sequence }) => {
            sequence.ctrls.iter().filter_map(|c| soundcraft_mix::slide_cents(c).map(|v| (c.tick, v))).collect()
        }
        _ => Vec::new(),
    }
}

/// The ramp with a slide out of its first note over `len` beats.
fn slid(a: &mut Tangents, len: f64) {
    let s = with_slide(&a.canvas.shapes[0], 0.0, SlideSide::Out, len);
    a.edit_shapes("slide", vec![s]);
}

#[test]
fn dragging_a_slide_handle_marks_a_stretch_one_undo_step_and_back_removes_it() {
    let mut a = setup(None);
    assert!(slide_events(&a).is_empty());
    let h = a.shown_note_grips(false).unwrap()[0];
    let (x, y) = slide_spot(a.canvas_view(), &h, SlideSide::Out);
    // The ring is taken first: a press at its centre holds the note.
    let ring = screen(&a, h.at);
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: ring, mods: Mods::default(), double: false }));
    assert!(matches!(&a.canvas.drag, Some(crate::app::canvas::CanvasDrag::Edit(d)) if matches!(d.what, crate::app::canvas_edit::Grip::Note { .. })));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: ring }));
    // The slide handle, dragged along the curve to 2.1 beats: on the grid.
    let to = screen(&a, Pt::new(2.1, 4.0));
    drag(&mut a, &[Point::new(x, y), Point::new(x + 5.0, y), to], Mods::default());
    let len = slides_at(&a.canvas.shapes[0], 0.0)[1];
    assert!((len - 2.0).abs() < 0.13, "{len}");
    let ev = slide_events(&a);
    assert!(ev.len() > 10, "the bend follows the curve: {ev:?}");
    assert_eq!(ev.first(), Some(&(0, 0)));
    assert_eq!(ev.last().map(|e| e.1), Some(0), "back to zero");
    // One undo step.
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0], ramp());
    assert!(slide_events(&a).is_empty());
    let _ = a.update(Message::Redo);
    assert_eq!(slides_at(&a.canvas.shapes[0], 0.0)[1], len);
    // Dragged back to the note: gone.
    let h = a.shown_note_grips(false).unwrap()[0];
    let (x, y) = slide_spot(a.canvas_view(), &h, SlideSide::Out);
    let back = screen(&a, Pt::new(-0.2, 0.0));
    drag(&mut a, &[Point::new(x, y), Point::new(x - 5.0, y), back], Mods::default());
    assert_eq!(slides_at(&a.canvas.shapes[0], 0.0), [0.0; 2]);
    assert!(slide_events(&a).is_empty());
}

#[test]
fn a_slide_is_kept_through_copy_and_a_project_without_one_loads_and_bounces_as_before() {
    let mut a = setup(None);
    let mix = |a: &Tangents| {
        let end = a.studio.samples_at(a.studio.total_ticks());
        soundcraft_mix::render_range(a.studio.engine.session(), soundcraft_time::Range::new(0, end), 512).into_iter().next().unwrap_or_default()
    };
    let before = mix(&a);
    // A shape as an old project saved it (no slide fields) reads and writes the same.
    let json = serde_json::to_string(&ramp()).unwrap();
    assert!(!json.contains("slide"));
    assert_eq!(serde_json::from_str::<Shape>(&json).unwrap(), ramp());
    // A slide on and off again: bit for bit as it was.
    slid(&mut a, 2.0);
    assert_ne!(mix(&a), before);
    let s = with_slide(&a.canvas.shapes[0], 0.0, SlideSide::Out, 0.0);
    a.edit_shapes("off", vec![s]);
    assert!(slide_events(&a).is_empty());
    assert_eq!(mix(&a), before, "bit for bit");
    // A copy of the shape keeps its slide (it is on the note's anchor).
    let s = with_slide(&a.canvas.shapes[0], 0.0, SlideSide::In, 0.5);
    let copy = serde_json::from_str::<Shape>(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(slides_at(&copy, 0.0), [0.5, 0.0]);
}

/// The left channel of the mixdown.
fn mixdown(a: &Tangents) -> Vec<f32> {
    let end = a.studio.samples_at(a.studio.total_ticks());
    soundcraft_mix::render_range(a.studio.engine.session(), soundcraft_time::Range::new(0, end), 512).into_iter().next().unwrap_or_default()
}

/// What a device at the session's rate hears (left), in callbacks of irregular sizes.
fn live(a: &Tangents, frames: usize) -> Vec<f32> {
    let rate = a.studio.engine.session().sample_rate.hz();
    let (player, mut driver) = Player::driven_at(a.studio.engine.session_arc(), rate);
    player.play(0, None, None);
    let calls = [441, 512, 37, 1024, 999];
    let (mut out, mut k) = (Vec::new(), 0);
    while out.len() < frames {
        out.extend(driver.render(calls[k % calls.len()]).chunks(2).map(|f| f[0]));
        k += 1;
    }
    out.truncate(frames);
    out
}

/// Bins of [`spectrum`] an octave.
const PER_OCT: usize = 48;

/// The log-magnitude spectrum of `x` between beats `from` and `to` (Hann-windowed, at most
/// 4096 samples) on a log-frequency grid from 40 Hz, [`PER_OCT`] bins an octave, seven
/// octaves: pitch moves it sideways whatever the timbre (a detuned tone, band noise).
fn spectrum(a: &Tangents, x: &[f32], (from, to): (f64, f64)) -> Vec<f64> {
    let q = a.studio.ticks_per_beat() as f64;
    let i = |b: f64| (a.studio.samples_at((b * q) as i64) as usize).min(x.len());
    let frame = &x[i(from)..i(to)];
    let frame = &frame[..frame.len().min(4096)];
    let sr = f64::from(a.studio.engine.session().sample_rate.hz());
    let n = frame.len() as f64;
    (0..7 * PER_OCT)
        .map(|k| {
            let w = std::f64::consts::TAU * 40.0 * 2f64.powf(k as f64 / PER_OCT as f64) / sr;
            let (mut re, mut im) = (0.0, 0.0);
            for (t, v) in frame.iter().enumerate() {
                let hann = 0.5 - 0.5 * (std::f64::consts::TAU * t as f64 / n).cos();
                let v = f64::from(*v) * hann;
                re += v * (w * t as f64).cos();
                im -= v * (w * t as f64).sin();
            }
            (re.hypot(im) + 1e-9).ln()
        })
        .collect::<Vec<f64>>()
        .pipe_whiten()
}

trait Whiten {
    fn pipe_whiten(self) -> Vec<f64>;
}

impl Whiten for Vec<f64> {
    /// Less its local mean (a third of an octave either side): the partials, not the timbre's
    /// envelope (a filter that stays put).
    fn pipe_whiten(self) -> Vec<f64> {
        let r = PER_OCT / 3;
        (0..self.len())
            .map(|k| {
                let w = &self[k.saturating_sub(r)..(k + r + 1).min(self.len())];
                (self[k] - w.iter().sum::<f64>() / w.len() as f64).max(0.0)
            })
            .collect()
    }
}

/// How far up (a frequency ratio) spectrum `b` is from `a`: the shift that lines them up best.
fn ratio(a: &[f64], b: &[f64]) -> f64 {
    let mean = |x: &[f64]| x.iter().sum::<f64>() / x.len() as f64;
    let (ma, mb) = (mean(a), mean(b));
    let score = |s: i64| {
        let (mut sum, mut n) = (0.0, 0);
        for (k, va) in a.iter().enumerate() {
            if let Some(vb) = usize::try_from(k as i64 + s).ok().and_then(|j| b.get(j)) {
                sum += (va - ma) * (vb - mb);
                n += 1;
            }
        }
        sum / f64::from(n.max(1))
    };
    let span = PER_OCT as i64 * 3 / 2;
    let best = (-span / 2..=span).max_by(|x, y| score(*x).total_cmp(&score(*y))).unwrap_or(0);
    2f64.powf(best as f64 / PER_OCT as f64)
}

#[test]
fn each_built_in_instrument_follows_the_slide_and_the_live_path_is_the_mixdown() {
    use soundcraft_dsp::plugins::{mid::MID_ID, noise::NOISE_ID, piano::PIANO_ID, pop::POP_ID};
    for inst in [crate::studio::SYNTH, MID_ID, PIANO_ID, NOISE_ID, POP_ID] {
        let mut a = setup(Some(inst));
        let noise = inst == NOISE_ID;
        if noise {
            for (p, v) in [("level", 1.0), ("gate", 1.0), ("focus", 1.0)] {
                a.studio.action("p", |s, k| s.set_param(k, p, v)).unwrap();
            }
        }
        // tg-pop is plucked: its stick is made to ring through the stretch and heard itself. The
        // plate, which no slide retunes, is damped, and small and thick, so that its own modes
        // are far above the notes (near one of them the stick's fundamental is held to the note
        // while its overtones go their own way, and this measure follows the overtones).
        if inst == POP_ID {
            for (p, v) in [
                ("stick_damping", 0.0005),
                ("plate_damping", 0.3),
                ("plate_size", 8.0),
                ("plate_thickness", 10.0),
                ("pickup_on", 1.0),
                ("release", 0.0),
            ] {
                a.studio.action("p", |s, k| s.set_param(k, p, v)).unwrap();
            }
        }
        let plain = mixdown(&a);
        // Over a stretch to 3.5 beats the curve climbs an octave from the first note.
        slid(&mut a, 3.5);
        let off = mixdown(&a);
        let low = spectrum(&a, &off, (0.2, 0.8));
        let top = ratio(&low, &spectrum(&a, &off, (3.05, 3.45)));
        let was = ratio(&spectrum(&a, &plain, (0.2, 0.8)), &low);
        // Half way up the climb: between (the bend follows the curve, not a jump).
        let mid = ratio(&low, &spectrum(&a, &off, (1.9, 2.1)));
        eprintln!("{inst}: as it was {was:.3}, half way up {mid:.3}, at the stretch's top {top:.3} (an octave: 2)");
        assert!((was - 1.0).abs() < 0.02, "{inst}: the note itself as it was ({was})");
        let tol = if noise { 0.06 } else { 0.02 };
        assert!((top / 2.0 - 1.0).abs() < tol, "{inst}: an octave up at the stretch's top: {top}");
        assert!(mid > 1.15 && mid < 1.75, "{inst}: half way: {mid}");
        // The live path plays the mixdown.
        let peak = off.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let diff = |a: &Tangents, off: &[f32]| live(a, off.len()).iter().zip(off).map(|(h, o)| (h - o.clamp(-1.0, 1.0)).abs()).fold(0.0f32, f32::max);
        let d = diff(&a, &off);
        if noise {
            // tg-noise's live path is not the mixdown sample for sample even without a slide (a
            // note opens its gate at the start of the block it falls in, and noise once apart
            // stays apart): the band it plays follows the slide alike.
            let heard = live(&a, off.len());
            let (l0, l1) = (spectrum(&a, &heard, (0.2, 0.8)), spectrum(&a, &heard, (3.05, 3.45)));
            let live_top = ratio(&l0, &l1);
            eprintln!("{inst}: live: at the stretch's top {live_top:.3} (the mixdown's {top:.3}; samples apart by {d:.2e})");
            assert!((live_top / top - 1.0).abs() < 0.03, "{inst}: live follows the slide as the mixdown");
        } else {
            assert!(d <= peak * 1.0e-4, "{inst}: live as the mixdown ({d} of {peak})");
        }
    }
}

#[test]
fn the_bend_range_shows_where_it_applies_and_a_stretch_past_it_is_marked_clamped() {
    let mut a = setup(None);
    let t = a.studio.instruments()[0].track;
    slid(&mut a, 3.5);
    assert!(!a.bend_range_applies(t.0), "a built-in: its own ±12");
    let marks = a.slide_marks();
    assert_eq!(marks.len(), 1);
    assert!(marks[0].clamped.is_empty() && !marks[0].warn);
    // On a plug-in (one that takes the bend as MIDI): its range, ±2 by default.
    a.inst_switch_to(t, "sampler").unwrap();
    a.sync();
    assert!(a.bend_range_applies(t.0));
    let marks = a.slide_marks();
    assert_eq!(marks[0].clamped.len(), 1, "past ±2: {marks:?}");
    // The bend range, set to 12: within it.
    a.studio.action("range", |s, k| s.set_bend_range(k, t, 12.0)).unwrap();
    assert_eq!(a.studio.bend_range(t), 12.0);
    assert!(a.slide_marks()[0].clamped.is_empty());
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.bend_range(t), 2.0);
}

#[test]
fn a_slide_over_another_note_of_the_track_is_marked_and_nothing_is_blocked() {
    let mut a = setup(None);
    slid(&mut a, 2.0);
    assert!(!a.slide_marks()[0].warn);
    // Another curve on the same track sounding meanwhile.
    let other = Shape::new(0, vec![Anchor::corner(Pt::new(1.0, -3.1)), Anchor::corner(Pt::new(1.5, -3.1))]);
    let mut shapes = a.canvas.shapes.clone();
    shapes.push(other);
    a.edit_shapes("other", shapes);
    a.view.shape_sel = vec![0];
    let marks = a.slide_marks();
    assert!(marks[0].warn, "{marks:?}");
    assert!(!slide_events(&a).is_empty(), "still slides");
}

/// A brush stroke carries ink even when its expression is off: it slides like any curve.
#[test]
fn a_brush_stroke_whose_ink_does_not_play_slides_like_any_curve() {
    let mut a = setup(None);
    let mut s = a.canvas.shapes[0].clone();
    s.ink = Some(serde_json::from_str(r#"{"speed":[0.0,0.0]}"#).unwrap());
    assert!(!s.ink.as_ref().unwrap().shows());
    a.edit_shapes("ink", vec![s]);
    slid(&mut a, 2.0);
    assert!(!slide_events(&a).is_empty(), "the stroke's slide reaches the clip");
}
