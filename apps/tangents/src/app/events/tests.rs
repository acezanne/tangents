use super::*;
use crate::app::chords::ChordMsg;
use crate::app::roll::tests_support::app;
use crate::model::chords::Kind;

const F0: i64 = 1_000_000;

/// An app in C major, 8 bars, auto-automate off (no chord take: the events lane alone), the
/// song shown playing from its start on a made-up clock.
fn rig() -> Tangents {
    let mut a = app();
    a.look.prefs.auto_automate_off = true;
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    let r = a.studio.action("bars", |s, k| s.set_bars(k, 8));
    a.report(r);
    let mut field = a.projects.meta.chords.clone();
    field.lead = crate::model::chords::LeadIn::Off;
    field.timing = crate::model::chords::Timing::Now;
    a.projects.set_chords(field);
    a.events.fake_secs = Some(0.0);
    // The key set up above is kept too: let it go.
    a.events.mem.chords.ring.clear();
    at(&mut a, 0.0);
    a
}

/// The made-up clock at song beat `b` (counted straight on), a tick.
fn at(a: &mut Tangents, b: f64) {
    let free = F0 + (b * a.samples_per_beat()).round() as i64;
    let len = a.loop_beats();
    let pos = a.studio.samples_at((b.rem_euclid(len) * soundcraft_time::TICKS_PER_QUARTER as f64).round() as i64);
    a.sections.fake = Some(free);
    a.roll_rec.test_position = Some(pos);
    a.sections_tick();
    a.events_tick();
}

fn pick(a: &mut Tangents, degree: Option<usize>) {
    let _ = a.update(Message::Chords(ChordMsg::Pick(degree.map(|d| (d, Kind::Triad)))));
}

fn lane(a: &mut Tangents, i: LaneInput) {
    let _ = a.update(Message::Events(EventsMsg::Lane(i)));
}

#[test]
fn the_lane_shows_by_default_folded_at_the_auto_automate_lanes_height() {
    let a = app();
    assert!(!a.events.prefs.hidden && !a.events.prefs.open);
    assert!((a.events_h() - (crate::ui::scope_lane::HEIGHT + PAD)).abs() < 1e-6);
    assert!(Cat::ALL.iter().all(|c| a.events.mem.is_on(*c)), "every category on by default");
}

#[test]
fn chords_played_are_kept_shown_and_a_loop_of_them_makes_a_part_in_one_undo_step() {
    let mut a = rig();
    assert!(a.sections.take.is_none());
    at(&mut a, 1.0);
    pick(&mut a, Some(4));
    at(&mut a, 5.0);
    pick(&mut a, Some(3));
    at(&mut a, 9.0);
    pick(&mut a, Some(0));
    at(&mut a, 12.0);
    assert!(a.sections.take.is_none(), "auto-automate off: no chord take");
    let kept: Vec<Option<usize>> = a.events.mem.chords.ring.iter().map(|s| s.v.pick.as_ref().map(|p| p.degree)).collect();
    assert_eq!(kept, vec![Some(4), Some(3), Some(0)], "off, chosen over at once, never sounded");
    // The lane draws them, named.
    let names: Vec<&str> = a.events.body.chords.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["V", "IV", "I"], "{names:?}");
    assert!(a.events.head.is_some(), "playing: the beam at the song");
    // A loop of bars from the second bar to the third's end (capture beats from the window).
    let o = a.events.cap.origin;
    let (s, e) = (a.events.mem.chords.ring.iter().next().unwrap().at, a.events.mem.chords.ring.iter().nth(2).unwrap().at);
    lane(&mut a, LaneInput::Pick { a: s - o + 0.1, b: e - o - 0.1, bars: false });
    lane(&mut a, LaneInput::Release);
    let r = a.events.region.expect("a loop");
    assert!((r.from - s).abs() < 1e-6 && (r.to - e).abs() < 1e-6, "{r:?} {s} {e}");
    // The window holds while it is picked, the song playing on.
    let w = a.events.cap.origin;
    at(&mut a, 40.0);
    assert_eq!(a.events.cap.origin, w);
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::Events(EventsMsg::Apply));
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "one undo step");
    let part = a.projects.meta.sections.last().expect("a part");
    assert_eq!(part.name, "A");
    assert!((part.beats - (e - s)).abs() < 1e-6);
    let steps: Vec<(f64, Option<usize>)> =
        part.steps.iter().map(|s| ((s.at * 100.0).round() / 100.0, s.sound.pick.as_ref().map(|p| p.degree))).collect();
    assert_eq!(steps, vec![(0.0, Some(4)), (4.0, Some(3))]);
    assert!(a.events.region.is_none(), "applied: the loop let go");
    let _ = a.update(Message::Undo);
    assert!(a.projects.meta.sections.is_empty(), "undone");
    let _ = a.update(Message::Redo);
    assert_eq!(a.projects.meta.sections.len(), 1);
}

#[test]
fn stopped_chords_and_key_changes_lie_on_the_tempo_grid() {
    let mut a = rig();
    a.sections.fake = None;
    a.roll_rec.test_position = None;
    a.events.fake_secs = Some(100.0);
    pick(&mut a, Some(1));
    // 120 bpm: two beats a second.
    a.events.fake_secs = Some(102.0);
    let _ = a.update(Message::SetRoot(2));
    let ring: Vec<(f64, Option<usize>, u8)> =
        a.events.mem.chords.ring.iter().map(|s| (s.at, s.v.pick.as_ref().map(|p| p.degree), s.v.root)).collect();
    assert_eq!(ring.iter().map(|r| (r.1, r.2)).collect::<Vec<_>>(), vec![(Some(1), 0), (Some(1), 2)], "{ring:?}");
    assert!((ring[1].0 - ring[0].0 - 4.0).abs() < 1e-6, "{ring:?}");
    assert!(a.events.head.is_none(), "stopped: no beam");
    // Stopped, nothing new: what the lane shows is not made again.
    let shown = a.events.shown;
    a.events.fake_secs = Some(130.0);
    a.events_tick();
    assert_eq!(a.events.shown, shown);
}

#[test]
fn a_category_switched_off_keeps_nothing_and_the_choice_is_kept_in_the_prefs() {
    let mut a = rig();
    let _ = a.update(Message::Events(EventsMsg::Toggle(Cat::Chords.index())));
    assert!(!a.events.mem.is_on(Cat::Chords));
    pick(&mut a, Some(4));
    assert!(a.events.mem.chords.ring.is_empty());
    assert!(!a.events.prefs.is_on(Cat::Chords), "kept for the prefs");
    if let Some(store) = &a.projects.store {
        assert!(!store.prefs().events.unwrap_or_default().is_on(Cat::Chords), "and written");
    }
    let _ = a.update(Message::Events(EventsMsg::Open));
    assert!(a.events.prefs.open);
    assert!(a.events_h() > 4.0 * SUB_H);
    a.events_show(false);
    assert_eq!(a.events_h(), 0.0);
    a.events_show(true);
}

#[test]
fn with_auto_automate_on_a_chord_take_records_in_the_lanes_place() {
    let mut a = rig();
    a.look.prefs.auto_automate_off = false;
    at(&mut a, 1.0);
    pick(&mut a, Some(4));
    assert!(a.sections.take.is_some(), "the chord take, as before");
    assert!(a.events_slot_h() >= a.events_h());
    assert!(!a.events.mem.chords.ring.is_empty(), "and the events lane keeps it too");
}

/// The cost of capture while nothing happens, measured (run with `--nocapture` for the
/// numbers): stopped, with every category on and with every one off, the upkeep ticks make
/// nothing new to show and ask for no frames.
#[test]
fn idle_capture_makes_nothing_new_to_show_and_asks_for_no_frames() {
    const TICKS: u32 = 1200;
    let mut reasons = Vec::new();
    for on in [true, false] {
        let mut a = app();
        for c in Cat::ALL {
            a.events.mem.set_on(c, on);
        }
        a.events_refresh();
        let mut refreshed = 0;
        let t0 = Instant::now();
        for i in 0..TICKS {
            // A minute of the slow idle tick's worth, on a made-up wall clock.
            a.events.fake_secs = Some(f64::from(i) * 0.05);
            let before = a.events.shown;
            a.events_tick();
            refreshed += u32::from(a.events.shown != before);
        }
        let per = t0.elapsed() / TICKS;
        eprintln!(
            "events capture {}: {refreshed} refreshes in {TICKS} idle ticks, {per:?} a tick; a chord entry {} bytes, cap {} ({} kB)",
            if on { "on" } else { "off" },
            std::mem::size_of::<crate::model::events::Stamped<Sounding>>(),
            ev::CHORDS_CAP,
            std::mem::size_of::<crate::model::events::Stamped<Sounding>>() * ev::CHORDS_CAP / 1024
        );
        assert_eq!(refreshed, 0, "nothing new: nothing made again");
        assert!(a.events.head.is_none());
        reasons.push((a.frame_reasons(), a.busy_reasons()));
    }
    assert_eq!(reasons[0], reasons[1], "capture on asks for nothing capture off does not");
    assert!(reasons[0].0.is_empty(), "{:?}", reasons[0]);
}
