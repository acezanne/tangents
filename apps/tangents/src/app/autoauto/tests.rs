use super::*;
use crate::ui::knob::KnobInput;
use crate::ui::xy::XyInput;
use crate::ui::knob::KnobEvent;
use crate::app::hotspots::{RowKind, row_key};
use crate::app::roll::tests_support::auto_app as app;
use crate::model::matrix::Slot;
use soundcraft_time::Range;

type App = Tangents;

/// The shipped switch off: nothing opens under a moved control and a chosen chord starts no
/// take, whatever the prefs file asks for; what it says is kept.
#[test]
fn with_the_app_not_having_it_a_prefs_file_asking_for_it_leaves_it_off() {
    use crate::model::project::{Prefs, Store};
    let dir = crate::tempdir::TempDir::new("auto-automate-off");
    for off in [false, true] {
        let mut text = serde_json::to_value(Prefs::default()).unwrap();
        text["theme"]["auto_automate_off"] = off.into();
        std::fs::write(dir.join("prefs.json"), text.to_string()).unwrap();
        let store = Store::new(dir.to_path_buf());
        assert_eq!(store.prefs().theme.auto_automate_off, off, "the file is read");
        let mut a = Tangents::boot(Some(store));
        assert_eq!(a.auto.available, AUTO_AUTOMATE_AVAILABLE);
        a.auto.available = false;
        assert_eq!(a.look.prefs.auto_automate_off, off, "the saved choice is known");
        assert!(!a.auto_on(), "and ignored");
        gesture(&mut a);
        assert!(a.auto.lane.is_none(), "no lane");
        assert!(!a.look_auto("slider:stopped"), "nor made up");
        let _ = a.update(Message::Look(crate::app::look_feel::LookMsg::ShapesAsCurves(false)));
        assert_eq!(Store::new(dir.to_path_buf()).prefs().theme.auto_automate_off, off, "kept when the look is saved");
        // The feature there, the choice counts again.
        a.auto.available = true;
        assert_eq!(a.auto_on(), !off);
    }
}

/// A control's automation menu has the switch only where the app has the feature.
#[test]
fn the_automation_menu_has_its_entry_only_where_the_app_has_it() {
    use crate::look::Look;
    struct Texts(Vec<String>);
    impl iced::advanced::widget::Operation for Texts {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
            operate(self);
        }
        fn text(&mut self, _id: Option<&iced::advanced::widget::Id>, _bounds: iced::Rectangle, text: &str) {
            self.0.push(text.to_string());
        }
    }
    let Ok(mut l) = Look::new(Tangents::boot(None)) else { return };
    let bounds = iced::Rectangle { x: 480.0, y: 380.0, width: 30.0, height: 120.0 };
    let spot = crate::ui::knob::Spot { at: iced::Point::new(500.0, 400.0), bounds };
    let m = crate::app::bind::strip_volume(&l.app, Channel::Inst(0), KnobInput::Context(spot));
    let _ = l.app.update(m);
    for on in [false, true] {
        l.app.auto.available = on;
        l.settle(&[]);
        let mut t = Texts(Vec::new());
        l.operate(&mut t);
        assert!(t.0.iter().any(|s| s == "draw a shape"), "the menu is open");
        assert_eq!(t.0.iter().any(|s| s.contains("auto-automate")), on, "{:?}", t.0);
    }
}

/// A row of the synth's inspector, as the rows wrap its messages.
fn row(a: &App, kind: &RowKind) -> RowAt {
    let ch = Channel::Inst(0);
    RowAt { key: row_key(&a.chan_key(ch), kind), hot: false, ch }
}

fn fader(a: &mut App, id: &'static str, input: KnobInput) {
    let kind = if matches!(id, "osc_mix" | "level") { RowKind::Osc } else { RowKind::Envs };
    let m = Message::InRow(row(a, &kind), Box::new(crate::app::bind::inst_knob(a, id, input)));
    let _ = a.update(m);
}

/// Time passes by `secs` (the lane's clock), then a tick.
fn later(a: &mut App, secs: f64) {
    a.auto.skew += Duration::from_secs_f64(secs);
    let _ = a.update(Message::Tick(Instant::now()));
}

fn level(a: &App) -> f32 {
    a.studio.param_of(a.studio.synth, "level").unwrap()
}

fn level_target(a: &App) -> Target {
    Target { track: a.studio.synth.0, what: What::Param { slot: Slot::Instrument, param: "level".into() } }
}

/// The level down to the bottom, held for two beats (120 bpm: a beat is half a second), up to
/// the top, held a beat, let go.
fn gesture(a: &mut App) {
    fader(a, "level", KnobInput::Begin);
    fader(a, "level", KnobInput::Drag { dy: 2000.0, fine: false });
    for _ in 0..4 {
        later(a, 0.245);
    }
    fader(a, "level", KnobInput::Drag { dy: -4000.0, fine: false });
    later(a, 0.25);
    later(a, 0.25);
    fader(a, "level", KnobInput::End);
}

/// The grace runs out.
fn stop(a: &mut App) {
    later(a, GRACE.as_secs_f64() + 0.05);
}

fn lane(a: &mut App, i: LaneInput) {
    let _ = a.update(Message::Auto(AutoMsg::Lane(i)));
}

#[test]
fn a_moved_fader_opens_a_lane_that_captures_against_the_beat_and_stops_after_the_grace() {
    let mut a = app();
    let t = level_target(&a);
    fader(&mut a, "level", KnobInput::Begin);
    assert!(a.auto.lane.is_none(), "a press alone opens nothing");
    fader(&mut a, "level", KnobInput::End);
    gesture(&mut a);
    let l = a.auto.lane.as_ref().expect("open");
    assert_eq!(l.targets, vec![t]);
    assert_eq!(l.row, row(&a, &RowKind::Osc));
    assert!(l.capturing(), "the grace runs");
    stop(&mut a);
    let l = a.auto.lane.as_ref().unwrap();
    assert!(!l.capturing());
    assert!(!l.cap.playing && l.cap.origin == 0.0, "stopped: a free clock on a bar line");
    // Beats at 120 bpm: the bottom from 0 to about 2, the top from 2 until the let go at 3.
    assert!((l.cap.end() - 3.0).abs() < 0.05, "trimmed back to the let go: {}", l.cap.end());
    assert!(l.cap.value_at(0, 1.0) < 0.01 && l.cap.value_at(0, 1.9) < 0.01);
    assert!(l.cap.value_at(0, 2.5) > 0.99);
    assert_eq!(l.cap.span(), (0.0, l.cap.end()));
}

#[test]
fn with_no_pick_the_lane_fades_and_the_edit_is_as_without_it() {
    let run = |on: bool| {
        let mut a = app();
        let _ = a.update(Message::Look(crate::app::look_feel::LookMsg::AutoAutomate(on)));
        a.studio.reset_history();
        gesture(&mut a);
        stop(&mut a);
        assert_eq!(a.auto.lane.is_some(), on, "a lane only when on");
        later(&mut a, FADE.as_secs_f64() + 0.1);
        later(&mut a, 1.0);
        assert!(a.auto.lane.is_none(), "faded");
        assert!(a.matrix.preview.is_empty() && a.projects.meta.matrix.rows.is_empty());
        (level(&a), a.studio.engine.undo_history().len())
    };
    let (on, off) = (run(true), run(false));
    assert_eq!(on, off, "the same value, the same undo steps");
}

#[test]
fn the_pointer_on_the_lane_keeps_it() {
    let mut a = app();
    gesture(&mut a);
    stop(&mut a);
    lane(&mut a, LaneInput::Hover(true));
    later(&mut a, FADE.as_secs_f64() * 2.0);
    assert!(a.auto.lane.as_ref().is_some_and(|l| l.closing.is_none()), "kept while the pointer is on it");
    lane(&mut a, LaneInput::Hover(false));
    later(&mut a, FADE.as_secs_f64() - 1.0);
    assert!(a.auto.lane.as_ref().is_some_and(|l| l.closing.is_none()), "the wait starts again on leaving");
    later(&mut a, 1.5);
    assert!(a.auto.lane.as_ref().is_none_or(|l| l.closing.is_some()));
}

#[test]
fn switched_off_nothing_opens_and_another_control_or_an_undo_closes_it() {
    let mut a = app();
    let _ = a.update(Message::Look(crate::app::look_feel::LookMsg::AutoAutomate(false)));
    assert!(a.look.prefs.auto_automate_off);
    gesture(&mut a);
    assert!(a.auto.lane.is_none());
    let _ = a.update(Message::Look(crate::app::look_feel::LookMsg::AutoAutomate(true)));
    gesture(&mut a);
    stop(&mut a);
    lane(&mut a, LaneInput::Pick { a: 0.5, b: 0.5, bars: false });
    assert!(!a.matrix.preview.is_empty(), "previewing");
    let before = level(&a);
    // Another control: the loop stops, nothing undone; its own lane opens under its own row.
    fader(&mut a, "osc_mix", KnobInput::Begin);
    fader(&mut a, "osc_mix", KnobInput::Drag { dy: -30.0, fine: false });
    assert!(a.matrix.preview.is_empty());
    assert_eq!(level(&a), before);
    assert_eq!(a.auto.lane.as_ref().unwrap().row, row(&a, &RowKind::Osc));
    fader(&mut a, "osc_mix", KnobInput::End);
    stop(&mut a);
    // Not from a row (a controller, the matrix): no capture.
    let _ = a.update(Message::Knob(KnobEvent { id: "level", input: KnobInput::Begin }));
    let _ = a.update(Message::Knob(KnobEvent { id: "level", input: KnobInput::Drag { dy: 30.0, fine: false } }));
    let _ = a.update(Message::Knob(KnobEvent { id: "level", input: KnobInput::End }));
    assert_eq!(a.auto.lane.as_ref().unwrap().row, row(&a, &RowKind::Osc), "still the mix's lane");
    // That edit (as any other) closes it; so does an undo.
    later(&mut a, 0.1);
    later(&mut a, 1.0);
    assert!(a.auto.lane.is_none());
    gesture(&mut a);
    stop(&mut a);
    let _ = a.update(Message::Undo);
    later(&mut a, 1.0);
    assert!(a.auto.lane.is_none());
}

#[test]
fn a_pick_previews_its_loop_on_the_parameter() {
    let mut a = app();
    let t = level_target(&a);
    gesture(&mut a);
    stop(&mut a);
    // A drag over the upper half: beats 1 … 3.
    lane(&mut a, LaneInput::Pick { a: 1.2, b: 2.6, bars: false });
    let r = a.auto.lane.as_ref().unwrap().region.unwrap();
    assert_eq!((r.from, r.to), (1.0, 3.0));
    // Stopped: the loop's own clock from the pick on. Its first beat is the bottom.
    assert!(a.auto_preview_travel(&t).unwrap() < 0.05);
    later(&mut a, 0.75);
    assert!(a.auto_preview_travel(&t).unwrap() > 0.95, "its second beat: the top");
    later(&mut a, 0.5);
    assert!(a.auto_preview_travel(&t).unwrap() < 0.05, "round again");
    assert!(a.moved_target(&t).is_some(), "the control shows it");
    assert!(a.matrix_built().conns.iter().any(|c| c.live.is_some()), "a live connection sounds it");
    // The handles and the body.
    lane(&mut a, LaneInput::Grip { grip: aa::Grip::End, to: 2.2, free: false });
    assert_eq!(a.auto.lane.as_ref().unwrap().region.unwrap().to, 2.0);
    lane(&mut a, LaneInput::Grip { grip: aa::Grip::Body, to: 0.6, free: false });
    lane(&mut a, LaneInput::Grip { grip: aa::Grip::Body, to: -0.4, free: false });
    assert_eq!(a.auto.lane.as_ref().unwrap().region.unwrap().from, 1.0, "the body moves from where it was taken");
    lane(&mut a, LaneInput::Release);
    // Bars on the lower half.
    lane(&mut a, LaneInput::Pick { a: 1.0, b: 1.0, bars: true });
    assert_eq!(a.auto.lane.as_ref().unwrap().region.unwrap(), Region { from: 0.0, to: 4.0, unit: 4.0 });
}

#[test]
fn discard_puts_the_value_back() {
    let mut a = app();
    let start = level(&a);
    a.studio.reset_history();
    gesture(&mut a);
    stop(&mut a);
    assert!((level(&a) - start).abs() > 0.1);
    lane(&mut a, LaneInput::Pick { a: 1.0, b: 1.0, bars: false });
    let _ = a.update(Message::Auto(AutoMsg::Discard));
    assert_eq!(level(&a), start, "where it was before the first movement");
    assert!(a.matrix.preview.is_empty() && a.projects.meta.matrix.rows.is_empty());
    assert_eq!(a.studio.engine.undo_history().len(), 0, "the hand's steps forgotten");
    assert!(!a.studio.engine.can_redo());
    later(&mut a, 1.0);
    assert!(a.auto.lane.is_none(), "closed");
}

/// One long note over the arrangement on the synth.
fn content(a: &mut App) {
    let key = a.studio.gesture("notes");
    let len = a.studio.total_ticks();
    a.studio.add_note(&key, &crate::model::notes::NoteKey { pitch: 57, start: 0, length: len - 10 }).unwrap();
    a.studio.end_gesture();
    let _ = a.update(Message::Tick(Instant::now()));
}

fn bounce(a: &App) -> Vec<f32> {
    let (s, e) = a.studio.loop_range();
    let mut r = soundcraft_mix::RangeRender::new(a.studio.engine.session(), None, Range::new(s, e), 1024);
    r.set_modulation(a.studio.engine.modulation.clone());
    let mut out = Vec::new();
    while let Some((c, n)) = r.next_block(a.studio.engine.session()) {
        out.extend_from_slice(&c[0][..n]);
    }
    out
}

/// Each beat's loudness, its first and last tenth left out.
fn beats_rms(a: &App, x: &[f32]) -> Vec<f32> {
    let beat = usize::try_from(a.studio.samples_at(soundcraft_time::TICKS_PER_QUARTER)).unwrap();
    x.chunks(beat)
        .filter(|c| c.len() > beat / 2)
        .map(|c| {
            let c = &c[c.len() / 10..c.len() * 9 / 10];
            (c.iter().map(|v| v * v).sum::<f32>() / c.len().max(1) as f32).sqrt()
        })
        .collect()
}

#[test]
fn keep_makes_a_looping_take_that_a_bounce_plays_in_one_undo_step() {
    let mut a = app();
    content(&mut a);
    let t = level_target(&a);
    let start = level(&a);
    a.studio.reset_history();
    let flat = beats_rms(&a, &bounce(&a));
    gesture(&mut a);
    stop(&mut a);
    lane(&mut a, LaneInput::Pick { a: 1.2, b: 2.6, bars: false });
    let _ = a.update(Message::Auto(AutoMsg::Keep));
    assert!(a.matrix.preview.is_empty(), "the preview gives way to the take");
    let m = &a.projects.meta.matrix;
    assert_eq!(m.rows.len(), 1);
    let r = &m.rows[0];
    assert_eq!(r.targets[0].target, t);
    assert_eq!(r.cycle, Some(Cycle { beats: 2.0, at: 1.0 }), "two beats, a cycle from song beat 1");
    assert_eq!(m.curves[0].name, "auto · level");
    // The hand's steps taken back: one step, the value where it was.
    assert_eq!(a.studio.engine.undo_history().len(), 1);
    assert_eq!(level(&a), start);
    // Played: quieter on song beats 1 and 3 (the level's bottom), loud on 0 and 2.
    let rms = beats_rms(&a, &bounce(&a));
    assert_eq!(rms.len(), 4, "a bar");
    assert!(rms[0] > rms[1] * 2.0 && rms[2] > rms[3] * 2.0, "{rms:?}");
    assert!(rms[0] > flat[0] * 1.5 && rms[2] > flat[2] * 1.5 && rms[1] < flat[1] && rms[3] < flat[3], "{rms:?} vs {flat:?}");
    // A second keep on the same control replaces its take; other rows stay.
    a.edit_matrix("other", |m| {
        let c = m.add_curve();
        m.add_row(Source::Curve { id: c }, vec![t.clone()]);
    });
    later(&mut a, 1.0);
    gesture(&mut a);
    stop(&mut a);
    lane(&mut a, LaneInput::Pick { a: 0.0, b: 0.0, bars: true });
    let _ = a.update(Message::Auto(AutoMsg::Keep));
    let cycles = |a: &App| a.projects.meta.matrix.rows.iter().filter_map(|r| r.cycle).collect::<Vec<_>>();
    assert_eq!(a.projects.meta.matrix.rows.len(), 2, "replaced, the other kept");
    assert_eq!(cycles(&a), vec![Cycle { beats: 4.0, at: 0.0 }]);
    // Undo takes it away (the first take back).
    let _ = a.update(Message::Undo);
    assert_eq!(cycles(&a), vec![Cycle { beats: 2.0, at: 1.0 }]);
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert!(a.projects.meta.matrix.rows.is_empty());
    let back = beats_rms(&a, &bounce(&a));
    assert!(back.iter().zip(&flat).all(|(x, y)| (x - y).abs() < 1e-4), "as before: {back:?} vs {flat:?}");
}

#[test]
fn an_xy_pad_captures_both_axes_and_keeps_a_take_each() {
    let mut a = app();
    let r = row(&a, &RowKind::SynthPads);
    let pad = |a: &mut App, i: XyInput| {
        let m = Message::InRow(r.clone(), Box::new(crate::app::bind::inst_pad(a, crate::ui::synth_pads::Which::Filter, i)));
        let _ = a.update(m);
    };
    pad(&mut a, XyInput::Begin(None));
    pad(&mut a, XyInput::Drag { dx: 0.3, dy: 0.2, fine: false });
    later(&mut a, 0.5);
    pad(&mut a, XyInput::Drag { dx: -0.5, dy: -0.4, fine: false });
    later(&mut a, 0.5);
    pad(&mut a, XyInput::End);
    stop(&mut a);
    let l = a.auto.lane.as_ref().unwrap();
    assert_eq!(l.cap.axes, 2);
    assert_eq!(l.names, vec!["cutoff".to_string(), "resonance".to_string()]);
    let (x0, y0) = (l.cap.value_at(0, 0.5), l.cap.value_at(1, 0.5));
    assert!(l.cap.value_at(0, 1.5) < x0 && l.cap.value_at(1, 1.5) > y0, "both traces moved");
    lane(&mut a, LaneInput::Pick { a: 0.0, b: 2.0, bars: false });
    let _ = a.update(Message::Auto(AutoMsg::Keep));
    let m = &a.projects.meta.matrix;
    assert_eq!(m.rows.len(), 2);
    assert_eq!(m.curves.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["auto · cutoff", "auto · resonance"]);
}

#[test]
fn a_capture_resumes_within_the_grace_and_starts_again_after() {
    let mut a = app();
    gesture(&mut a);
    later(&mut a, 0.3);
    // Touched again within the grace: the same capture.
    fader(&mut a, "level", KnobInput::Begin);
    fader(&mut a, "level", KnobInput::Drag { dy: 100.0, fine: false });
    later(&mut a, 0.5);
    fader(&mut a, "level", KnobInput::End);
    stop(&mut a);
    let end = a.auto.lane.as_ref().unwrap().cap.end();
    assert!(end > 4.0, "one capture over both: {end}");
    // After it stopped: a new one.
    fader(&mut a, "level", KnobInput::Begin);
    fader(&mut a, "level", KnobInput::Drag { dy: -100.0, fine: false });
    let l = a.auto.lane.as_ref().unwrap();
    assert!(l.capturing() && l.cap.end() < 0.5);
}

#[test]
fn the_lane_records_without_a_rolling_indicator() {
    let mut a = app();
    gesture(&mut a);
    let l = a.auto.lane.as_ref().expect("open");
    assert!(l.capturing(), "it records");
    let _ = a.auto_lane_view(a.auto.lane.as_ref().unwrap(), 1.0);
    stop(&mut a);
    let _ = a.auto_lane_view(a.auto.lane.as_ref().unwrap(), 1.0);
}

#[test]
fn a_lane_below_the_lists_view_scrolls_up_into_it_and_one_in_view_does_not() {
    // A list 200 high, unscrolled: a lane from 150 to 210 needs 18 more (8 of room under it).
    assert_eq!(reveal_offset(200.0, 0.0, 150.0, 60.0), Some(18.0));
    assert_eq!(reveal_offset(200.0, 0.0, 40.0, 60.0), None, "in view: left alone");
    // Above the view: back up to its top.
    assert_eq!(reveal_offset(200.0, 100.0, 50.0, 60.0), Some(42.0));
    // Taller than the view: its top shows.
    assert_eq!(reveal_offset(40.0, 0.0, 100.0, 60.0), Some(92.0));
}
