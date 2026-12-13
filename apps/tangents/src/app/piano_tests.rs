//! tg-piano in the app: chosen like any instrument, its pads and sliders as gestures, saved with
//! the project, automated, bounced (see `panel::piano`, `piano_samples`).

use crate::app::{Message, Part, Projects, Tangents};
use crate::model::notes::NoteKey;
use crate::ui::knob::{KnobEvent, KnobInput};
use crate::ui::synth_pads::Which;
use crate::ui::xy::XyInput;
use soundcraft_dsp::plugins::piano::PIANO_ID;

fn app() -> Tangents {
    crate::piano_samples::ensure(true);
    let (studio, projects, _) = Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::SetInstrument(Part::Synth, PIANO_ID.into()));
    a
}

/// A chord and a line over two bars on the edited instrument.
fn phrase(a: &mut Tangents) {
    let q = a.studio.ticks_per_beat();
    a.studio
        .action("notes", |s, k| {
            s.set_bars(k, 2)?;
            for p in [48u8, 55, 60, 64] {
                s.add_note(k, &NoteKey { pitch: p, start: 0, length: 4 * q })?;
            }
            for (i, p) in [72u8, 74, 76, 79, 77, 76, 74, 72].iter().enumerate() {
                s.add_note(k, &NoteKey { pitch: *p, start: 4 * q + i as i64 * q / 2, length: q / 2 })?;
            }
            Ok(())
        })
        .unwrap();
}

fn bounce(a: &mut Tangents) -> Vec<f32> {
    let path = crate::tempdir::TempFile::new("tangents-piano", "b.wav");
    a.studio.bounce(&path).unwrap();
    crate::recording::read_wav(&path).unwrap().0.into_iter().next().unwrap()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

#[test]
fn chosen_it_is_the_instrument_and_its_pads_are_gestures() {
    let mut a = app();
    assert_eq!(a.studio.instrument(a.studio.synth).as_deref(), Some(PIANO_ID));
    assert!(a.builtin.iter().any(|p| p.id == PIANO_ID), "listed with the built-in instruments");
    assert_eq!(a.synth_info().map(|i| i.id), Some(PIANO_ID));
    // The dynamics pad dragged to the top right: both parameters, one undo step.
    let _ = a.update(Message::SynthPad(Which::PianoDynamics, XyInput::Begin(Some((1.0, 1.0)))));
    let _ = a.update(Message::SynthPad(Which::PianoDynamics, XyInput::End));
    assert_eq!((a.studio.param("gate"), a.studio.param("compress")), (Some(100.0), Some(100.0)));
    let _ = a.update(Message::Undo);
    assert_eq!((a.studio.param("gate"), a.studio.param("compress")), (Some(0.0), Some(0.0)));
    // A double click puts the filter pad back.
    let _ = a.update(Message::SynthPad(Which::PianoFilter, XyInput::Begin(Some((0.2, 0.5)))));
    let _ = a.update(Message::SynthPad(Which::PianoFilter, XyInput::End));
    assert!(a.studio.param("cutoff").unwrap() < 1_000.0);
    let _ = a.update(Message::SynthPad(Which::PianoFilter, XyInput::Reset));
    assert_eq!((a.studio.param("cutoff"), a.studio.param("resonance")), (Some(20_000.0), Some(0.0)));
}

#[test]
fn the_range_heads_meet_but_never_cross() {
    let mut a = app();
    let knob = |a: &mut Tangents, id: &'static str, input| {
        let _ = a.update(Message::Knob(KnobEvent { id, input }));
    };
    knob(&mut a, "range_hi", KnobInput::Begin);
    knob(&mut a, "range_hi", KnobInput::Drag { dy: 0.5 * crate::ui::fader::DRAG_RANGE_PX, fine: false });
    knob(&mut a, "range_hi", KnobInput::End);
    let hi = a.studio.param("range_hi").unwrap();
    assert!((hi - 63.5).abs() < 0.6, "{hi}");
    knob(&mut a, "range_lo", KnobInput::Begin);
    knob(&mut a, "range_lo", KnobInput::Drag { dy: -crate::ui::fader::DRAG_RANGE_PX, fine: false });
    knob(&mut a, "range_lo", KnobInput::End);
    assert_eq!(a.studio.param("range_lo"), Some(hi), "the low head stops at the high one");
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.param("range_lo"), Some(0.0));
}

#[test]
fn it_is_saved_with_the_project_and_old_projects_are_as_they_were() {
    let mut a = app();
    a.studio
        .action("p", |s, k| {
            s.set_param(k, "autotouch", 150.0)?;
            s.set_param(k, "range_lo", 20.0)?;
            s.set_param(k, "gate", 30.0)
        })
        .unwrap();
    let dir = crate::tempdir::TempDir::new("tangents-piano-save");
    let path = dir.join("session.scraft");
    a.studio.save(&path).unwrap();
    let o = crate::studio::Studio::open(&path).unwrap();
    assert_eq!(o.instrument(o.synth).as_deref(), Some(PIANO_ID));
    assert_eq!((o.param("autotouch"), o.param("range_lo"), o.param("gate")), (Some(150.0), Some(20.0), Some(30.0)));
    // A project made before has its synth as it was.
    let old = crate::studio::Studio::new().unwrap();
    assert_eq!(old.instrument(old.synth).as_deref(), Some(crate::studio::SYNTH));
}

#[test]
fn it_bounces_its_notes_autotouch_and_an_automated_pad_axis_change_the_bounce() {
    let mut a = app();
    phrase(&mut a);
    a.studio.action("p", |s, k| s.set_param(k, "autotouch", 0.0)).unwrap();
    let plain = bounce(&mut a);
    assert!(rms(&plain) > 1e-3, "it sounds");
    a.studio.action("p", |s, k| s.set_param(k, "autotouch", 100.0)).unwrap();
    let touched = bounce(&mut a);
    assert_eq!(touched, bounce(&mut a), "the same every time");
    assert_ne!(touched, plain, "autotouch plays it differently");
    // The filter's cutoff on a lane, low: darker, quieter (the drums play on as they were).
    let end = a.studio.total_ticks();
    a.studio
        .action("lane", |s, k| {
            s.add_point(k, "cutoff", 0, 200.0)?;
            s.add_point(k, "cutoff", end, 200.0).map(drop)
        })
        .unwrap();
    let dark = bounce(&mut a);
    assert!(rms(&dark) < 0.8 * rms(&touched), "{} vs {}", rms(&dark), rms(&touched));
}

/// A demo for the ear: chords and a line on tg-piano at autotouch 100 %, the drums muted,
/// bounced to `$TANGENTS_PIANO_DEMO` (run by hand: `--ignored`).
#[test]
#[ignore]
fn demo_bounce() {
    let Ok(out) = std::env::var("TANGENTS_PIANO_DEMO") else { return };
    let mut a = app();
    let q = a.studio.ticks_per_beat();
    let bar = 4 * q;
    a.studio
        .action("demo", |s, k| {
            s.set_bars(k, 4)?;
            s.set_tempo(k, 92.0)?;
            for (row, start) in s.drum_hits() {
                s.set_drum_hit(k, row, start, q / 4, false)?;
            }
            // Am, F, C, G: a low root and three above, held for the bar.
            for (b, chord) in [[45u8, 57, 60, 64], [41, 57, 60, 65], [48, 55, 60, 64], [43, 55, 59, 62]].iter().enumerate() {
                for p in chord {
                    s.add_note(k, &NoteKey { pitch: *p, start: b as i64 * bar, length: bar - q / 4 })?;
                }
            }
            // The line, in beats (start, length) over the four bars.
            let line = [(76u8, 0, 2), (74, 2, 1), (72, 3, 1), (72, 4, 2), (69, 6, 2), (67, 8, 3), (72, 11, 1), (74, 12, 2), (71, 14, 2)];
            for (p, at, len) in line {
                s.add_note(k, &NoteKey { pitch: p, start: at * q, length: len * q })?;
            }
            s.set_param(k, "autotouch", 100.0)
        })
        .unwrap();
    let path = std::path::PathBuf::from(out);
    let peak = a.studio.bounce(&path).unwrap();
    let (x, rate) = crate::recording::read_wav(&path).unwrap();
    let mut m = soundcraft_dsp::meter::LoudnessMeter::new(rate as f32, x[0].len());
    m.process(&x, x[0].len());
    println!("demo: peak {peak:.2} dbfs, {:.1} lufs", m.integrated_lufs());
}
