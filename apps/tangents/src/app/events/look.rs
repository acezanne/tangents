//! The look steps (`msg=events`, `events:open`, `events:menu`, `events:pick` (a loop picked),
//! `events:apply-<chords|notes|curves>` (and applied: lit), `events:chords[-menu]`,
//! `events:cycle[-open]` (played round, idle time between, the last cycle marked)): the lane with made-up content
//! in every category, stopped, on a made-up wall clock.

use super::super::{Message, Tangents};
use super::EventsMsg;
use crate::model::chords::{Kind, Pick};
use crate::model::events::{Cat, CurvePoint, Note};
use crate::model::matrix::{Slot, Source, Target, What};
use crate::model::sections::Sounding;
use crate::ui::scope_lane::LaneInput;

/// A made-up controller on a made-up port (cc `n`).
fn cc(n: u8) -> crate::controls::Control {
    crate::controls::Control::Midi { port: Some("knobs".into()), channel: None, what: crate::controls::MidiWhat::Cc { n } }
}

/// Whether `name` was one of the events lane's look steps (and it was done).
pub fn look(app: &mut Tangents, name: &str) -> bool {
    if !matches!(name, "events" | "events:open" | "events:menu" | "events:pick" | "events:apply-chords" | "events:apply-notes" | "events:apply-curves" | "events:chords" | "events:chords-menu" | "events:cycle" | "events:cycle-open") {
        return false;
    }
    app.events.fake_secs = Some(0.0);
    fill(app);
    if name.starts_with("events:chords") {
        fill_chord_settings(app);
    }
    if name.starts_with("events:cycle") {
        fill_cycles(app);
    }
    app.events.prefs.open = matches!(name, "events:open" | "events:cycle-open");
    app.events.shown = None;
    app.events_refresh();
    if name.ends_with("menu") || name == "events:pick" || name.starts_with("events:apply") {
        let end = app.events.mem.newest().unwrap_or(0.0);
        let at = app.events_to_lane(crate::model::autoauto::Region { from: end - 30.0, to: end - 14.0, unit: 4.0 });
        let (a, b) = (at.from, at.to);
        let _ = app.update(Message::Events(EventsMsg::Lane(LaneInput::Pick { a, b, bars: true })));
        let _ = app.update(Message::Events(EventsMsg::Lane(LaneInput::Release)));
        let apply = match name {
            "events:pick" => return true,
            "events:apply-chords" => EventsMsg::ApplyChords,
            "events:apply-notes" => EventsMsg::NotesNew,
            "events:apply-curves" => EventsMsg::Curves(Cat::Controls.index()),
            _ => EventsMsg::Apply,
        };
        let _ = app.update(Message::Events(apply));
        // (Lit a while ago: as it shows.)
        app.lit_ago(std::time::Duration::from_millis(900));
    }
    true
}

/// A phrase, nine bars of nothing, then curves, over an arrangement of four bars going round.
fn fill_cycles(app: &mut Tangents) {
    let mem = &mut app.events.mem;
    mem.chords = Default::default();
    mem.audio = Default::default();
    mem.notes = Default::default();
    for (i, step) in [0u8, 4, 7, 12, 11, 7, 4, 2].into_iter().enumerate() {
        let n = Note { pitch: 60 + step, vel: 90, ch: 0, port: 5, len: Some(0.8), song: None, knock: None };
        mem.notes.on(20.0 + i as f64, 0.0, n);
    }
    for i in 0..=96 {
        mem.laps.played(f64::from(i), f64::from(i % 16), 16.0);
    }
    mem.serial += 1;
    app.events.span.anew();
    app.events_tick();
}

/// The chords and the chord field's settings alone: the depth coming up and down again, the rule,
/// the timing and the inversion stepping.
fn fill_chord_settings(app: &mut Tangents) {
    use crate::model::chord_params::ChordParam;
    let mem = &mut app.events.mem;
    mem.notes = Default::default();
    mem.controllers = Default::default();
    mem.controls = Default::default();
    let mut put = |p: ChordParam, at: f64, v: f32| mem.controls.push(&vec![super::super::chord_auto::target(p)], at, 0.0, CurvePoint { v, song: None });
    for i in 0..=48 {
        let t = f64::from(i) / 48.0;
        put(ChordParam::Depth, 64.0 + 24.0 * t, (std::f64::consts::PI * t).sin().powi(2) as f32);
    }
    for (p, steps) in [
        (ChordParam::Rule, [(66.0, 0.0f32, 0.5f32), (74.0, 0.5, 1.0), (82.0, 1.0, 0.0)]),
        (ChordParam::Timing, [(70.0, 1.0, 0.5), (78.0, 0.5, 1.0), (90.0, 1.0, 0.0)]),
        (ChordParam::Inversion, [(68.0, 0.0, 0.33), (80.0, 0.33, 0.67), (88.0, 0.67, 0.0)]),
    ] {
        for (at, from, to) in steps {
            put(p, at - 1.0 / 32.0, from);
            put(p, at, to);
        }
    }
    mem.serial += 1;
}

/// `status:<words>` (`_` for spaces): an action's message, as after an action (see
/// `status_pill`).
pub fn status(app: &mut Tangents, name: &str) -> bool {
    let Some(words) = name.strip_prefix("status:") else { return false };
    app.status = Some((words.replace('_', " "), std::time::Instant::now()));
    true
}

/// Twelve bars of made-up playing, stopped, ending near capture beat 96; ten bars before them a
/// few older notes (the wheel scrolls back to them).
fn fill(app: &mut Tangents) {
    let (root, mode) = app.studio.key();
    let synth = app.studio.synth.0;
    let level = Target { track: synth, what: What::Param { slot: Slot::Instrument, param: "level".into() } };
    app.edit_matrix("look", |m| {
        m.add_row(Source::Control { control: cc(74) }, vec![level.clone()]);
    });
    let mem = &mut app.events.mem;
    let sound = |d: usize| Sounding { pick: Some(Pick { degree: d, kind: Kind::Triad, mode: None, abs: None }), root, mode: mode.clone(), own: None };
    for (i, d) in [0usize, 5, 3, 4, 0, 5].into_iter().enumerate() {
        mem.chords.ring.push(48.0 + i as f64 * 8.0, 0.0, sound(d));
    }
    // A phrase: a rising figure over two bars, again an octave down.
    for (k, base) in [(-48.0, 55u8), (0.0, 60), (16.0, 48)] {
        for (i, step) in [0u8, 4, 7, 12, 11, 7, 4, 2].into_iter().enumerate() {
            let at = 52.0 + k + i as f64;
            let n = Note { pitch: base + step, vel: 60 + (i as u8 * 8), ch: 0, port: 5, len: Some(0.8), song: None, knock: None };
            mem.notes.on(at, 0.0, n);
        }
    }
    // The level swept up and back; cc 74 (mapped) and cc 75 (not) wobbling.
    for i in 0..=32 {
        let at = 68.0 + f64::from(i) * 0.5;
        let t = f64::from(i) / 32.0;
        let v = (std::f64::consts::PI * t).sin() as f32;
        mem.controls.push(&vec![level.clone()], at, 0.0, CurvePoint { v: 0.1 + 0.8 * v, song: None });
        let w = 0.5 + 0.35 * (t * 9.0).sin() as f32;
        mem.controllers.push(&cc(74), at + 8.0, 0.0, CurvePoint { v: w, song: None });
        mem.controllers.push(&cc(75), at + 10.0, 0.0, CurvePoint { v: 1.0 - w * 0.8, song: None });
    }
    // Audio in: three phrases sung or played (made up: no files), the last still coming in.
    for (i, (at, beats)) in [(50.0, 5.0), (60.0, 3.0), (84.0, 6.0)].into_iter().enumerate() {
        let rate = 48_000;
        let n = (beats * 0.5 * f64::from(rate) / crate::model::events::audio::PEAK_FRAMES as f64) as usize;
        let peaks = (0..n)
            .map(|k| {
                // Syllables: each a quick rise and a decay, the phrase fading out.
                let t = k as f32 / n as f32;
                let syl = (t * (2.0 + i as f32)).fract();
                let env = (syl * 6.0).min(1.0) * (-syl * 2.5).exp();
                0.003 + 0.45 * env * (1.0 - 0.6 * t)
            })
            .collect();
        let frames = n * crate::model::events::audio::PEAK_FRAMES;
        let file = std::path::PathBuf::from(format!("look-{i}.wav"));
        let seg = crate::model::events::audio::Segment { id: i as u64 + 1, file, rate, channels: 1, frames, peaks, done: i < 2, song: None };
        let _ = mem.audio.put(at, 0.0, 120.0, seg);
    }
    for c in Cat::ALL {
        mem.on[c.index()] = true;
    }
    mem.serial += 1;
    // An input chosen (the look's own, detached): audio in listens.
    app.devices.cfg.input = Some("look input".into());
    app.events_tick();
}
