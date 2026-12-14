use super::*;
use crate::app::roll::tests_support::app;
use crate::ui::synth_pads::Which;
use crate::ui::xy::XyInput;

type App = Tangents;

/// The synth's filter pad: its press and its two targets (cutoff across, resonance up).
fn filter(a: &App) -> (Message, Target, Target) {
    let press = Message::SynthPad(Which::Filter, XyInput::Begin(None));
    let t = a.control_targets(&press).expect("targets");
    (press, t[0].clone(), t[1].clone())
}

fn ramp(t: f64) -> f64 {
    t
}

/// The song's beat `b` as ticks.
fn beat(b: f64) -> i64 {
    (b * soundcraft_time::TICKS_PER_QUARTER as f64).round() as i64
}

#[test]
fn a_pad_nothing_automates_has_no_route_and_no_dot() {
    let a = app();
    let (press, _, _) = filter(&a);
    let g = a.pad_glide(&press, (0.3, 0.4));
    assert!(g.route.is_none() && g.dot.is_none() && !g.live);
    assert_eq!(a.matrix.routes.made.get(), 0, "nothing worked out");
}

#[test]
fn two_loops_of_different_lengths_draw_over_their_common_period() {
    let mut a = app();
    let (press, x, y) = filter(&a);
    a.add_route_curve(x, Some(3.0), ramp);
    a.add_route_curve(y, Some(2.0), |t| 1.0 - t);
    let r = a.pad_glide(&press, (0.5, 0.5)).route.expect("a route");
    let beats = a.arrangement_beats();
    assert!(r.closed);
    assert!((r.period * beats - 6.0).abs() < 1e-6, "{} beats", r.period * beats);
    // Half way through the across loop: half way up the cutoff's travel (the pad's own taper).
    let (cx, cy) = r.at(1.5 / beats);
    assert!((cx - 0.5).abs() < 0.03, "{cx}");
    assert!((cy - 0.25).abs() < 0.03, "{cy}");
}

#[test]
fn equal_lengths_and_a_loop_against_the_arrangement() {
    let mut a = app();
    let (press, x, y) = filter(&a);
    let beats = a.arrangement_beats();
    // Both over the arrangement: one pass.
    a.add_route_curve(x.clone(), None, ramp);
    a.add_route_curve(y.clone(), None, ramp);
    let r = a.pad_glide(&press, (0.5, 0.5)).route.expect("a route");
    assert!((r.period - 1.0).abs() < 1e-9 && r.closed);
    // The diagonal: across and up together.
    assert!(r.pts.iter().all(|(x, y)| (x - y).abs() < 0.03));
    // A loop of 3 beats up instead: the common period of 3 beats and the arrangement.
    a.edit_matrix("t", |m| m.rows.retain(|r| !r.targets.iter().any(|l| l.target == y)));
    a.add_route_curve(y, Some(3.0), ramp);
    let r = a.pad_glide(&press, (0.5, 0.5)).route.expect("a route");
    let b = r.period * beats;
    assert!(r.closed && (b / 3.0 - (b / 3.0).round()).abs() < 1e-6 && (b / beats - (b / beats).round()).abs() < 1e-6, "{b}");
    assert!(b <= crate::model::xy_route::CAP * beats + 1e-6);
}

#[test]
fn the_dot_is_where_the_automation_is_at_the_playhead() {
    let mut a = app();
    let (press, x, y) = filter(&a);
    a.add_route_curve(x, Some(3.0), ramp);
    a.add_route_curve(y, Some(2.0), ramp);
    // Stopped at the start: the dot rests at the loops' start.
    let g = a.pad_glide(&press, (0.5, 0.5));
    let (dx, dy) = g.dot.expect("a dot");
    assert!(dx < 0.03 && dy < 0.03, "{dx} {dy}");
    assert_eq!(g.breath, 1.0, "still when stopped");
    // At song beat 7.5: 1.5 into the 3 beat loop (half), 1.5 into the 2 beat one (three quarters).
    a.shot_play = Some(beat(7.5));
    let (dx, dy) = a.pad_glide(&press, (0.5, 0.5)).dot.expect("a dot");
    assert!((dx - 0.5).abs() < 0.03, "{dx}");
    assert!((dy - 0.75).abs() < 0.03, "{dy}");
    // On the drawn route.
    let r = a.pad_glide(&press, (0.5, 0.5)).route.expect("route");
    let near = r.pts.iter().map(|p| (p.0 - dx).hypot(p.1 - dy)).fold(f32::INFINITY, f32::min);
    assert!(near < 0.01, "{near}");
}

#[test]
fn one_axis_draws_a_straight_stroke_at_the_others_place() {
    let mut a = app();
    let (press, x, _) = filter(&a);
    a.add_route_curve(x, Some(4.0), ramp);
    let g = a.pad_glide(&press, (0.3, 0.62));
    let r = g.route.expect("a route");
    let y0 = r.pts[0].1;
    assert!((y0 - 0.62).abs() < 0.005, "{y0}");
    assert!(r.pts.iter().all(|p| p.1 == y0), "flat");
    let xs: Vec<f32> = r.pts.iter().map(|p| p.0).collect();
    assert!(xs.iter().copied().fold(1.0, f32::min) < 0.05 && xs.iter().copied().fold(0.0, f32::max) > 0.9);
    // The dot moves along it.
    a.shot_play = Some(beat(2.0));
    let (dx, dy) = a.pad_glide(&press, (0.3, 0.62)).dot.expect("a dot");
    assert!((dx - 0.5).abs() < 0.03 && (dy - y0).abs() < 1e-6, "{dx} {dy}");
}

#[test]
fn a_lane_draws_its_route_over_the_arrangement() {
    let mut a = app();
    let (press, _, _) = filter(&a);
    let len = a.studio.total_ticks();
    a.studio
        .action("lane", |s, k| {
            s.add_point(k, "cutoff", 0, 200.0)?;
            s.add_point(k, "cutoff", len, 8000.0).map(drop)
        })
        .unwrap();
    a.automated = a.studio.automated(a.studio.synth);
    let r = a.pad_glide(&press, (0.5, 0.5)).route.expect("a lane's route");
    assert!((r.period - 1.0).abs() < 1e-9);
    let xs: Vec<f32> = r.pts.iter().map(|p| p.0).collect();
    assert!(xs.windows(2).all(|w| w[1] >= w[0] - 1e-4), "rising across the pass");
    // The puck as the pad puts it at the playhead, and the dot there: the same.
    a.shot_play = Some(len / 3);
    let dot = a.pad_glide(&press, (0.5, 0.5)).dot.expect("dot");
    let info = a.synth_info().expect("synth");
    let sounding = a.studio.sounding(a.studio.synth, "cutoff", a.studio.samples_at(len / 3)).expect("sounding");
    let want = info.param("cutoff").expect("cutoff").to_normalized(sounding);
    assert!((dot.0 - want).abs() < 0.01, "{} vs {want}", dot.0);
}

#[test]
fn the_route_is_made_again_only_when_the_automation_changes() {
    let mut a = app();
    let (press, x, y) = filter(&a);
    a.add_route_curve(x, Some(3.0), ramp);
    let first = a.pad_glide(&press, (0.5, 0.5)).route.expect("route");
    let made = a.matrix.routes.made.get();
    // Again, and with the playhead elsewhere: the same route, nothing worked out.
    let again = a.pad_glide(&press, (0.5, 0.5)).route.expect("route");
    a.shot_play = Some(beat(5.0));
    let played = a.pad_glide(&press, (0.5, 0.5)).route.expect("route");
    assert_eq!((again.key, played.key), (first.key, first.key));
    assert_eq!(a.matrix.routes.made.get(), made);
    // An edit that is not the automation: kept.
    let _ = a.update(Message::AddDrumTrack);
    assert_eq!(a.pad_glide(&press, (0.5, 0.5)).route.expect("route").key, first.key);
    // The still axis moved by hand: drawn again there.
    let moved = a.pad_glide(&press, (0.5, 0.8)).route.expect("route");
    assert_ne!(moved.key, first.key);
    // The automation changed: a new route.
    let before = a.matrix.routes.made.get();
    a.add_route_curve(y, Some(2.0), ramp);
    let new = a.pad_glide(&press, (0.5, 0.8)).route.expect("route");
    assert_ne!(new.key, moved.key);
    assert_eq!(a.matrix.routes.made.get(), before + 1);
    // An undo takes it back: the one-axis route again (a new drawing of it).
    let _ = a.update(Message::Undo);
    let undone = a.pad_glide(&press, (0.5, 0.8)).route.expect("route");
    assert!(undone.pts.iter().all(|p| (p.1 - 0.8).abs() < 0.005));
}

#[test]
fn a_pad_only_controllers_move_is_live_without_a_route() {
    let mut a = app();
    let (press, x, _) = filter(&a);
    let _ = a.update(Message::Perf(crate::app::perf::PerfMsg::Add(crate::model::matrix::PerfKind::Pad)));
    let id = a.projects.meta.matrix.perf.last().expect("pad").id;
    let source = crate::model::matrix::Source::Control { control: crate::controls::Control::Panel { id, axis: 0 } };
    assert!(a.source_status(&source).is_none());
    a.edit_matrix("t", |m| {
        m.add_row(source, vec![x]);
    });
    let g = a.pad_glide(&press, (0.5, 0.5));
    assert!(g.route.is_none() && g.dot.is_none());
    assert!(g.live, "a dot with a tail, no route");
}

#[test]
fn a_performance_pad_driven_by_curves_has_its_route() {
    let mut a = app();
    let _ = a.update(Message::Perf(crate::app::perf::PerfMsg::Add(crate::model::matrix::PerfKind::Pad)));
    let id = a.projects.meta.matrix.perf.last().expect("pad").id;
    assert!(a.perf_glide(id, [0.5, 0.5]).route.is_none());
    a.add_route_curve(Target { track: 0, what: What::Perf { id, axis: 1 } }, None, ramp);
    let r = a.perf_glide(id, [0.25, 0.5]).route.expect("route");
    assert!(r.pts.iter().all(|p| (p.0 - 0.25).abs() < 0.005), "up only, at its place across");
    assert!(r.pts.last().is_some_and(|p| p.1 > 0.95));
}
