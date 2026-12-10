use super::*;
use crate::model::matrix::What;

fn t(track: u64) -> Target {
    Target { track, what: What::Volume }
}

#[test]
fn a_take_keeps_a_lane_per_target_and_only_goes_forward() {
    let mut take = Take::default();
    take.touch(&t(1), 0.1, 0.2);
    take.touch(&t(2), 0.1, 0.9);
    take.touch(&t(1), 0.1, 0.3);
    take.touch(&t(1), 0.05, 0.5);
    take.touch(&t(1), 0.2, 1.4);
    assert_eq!(take.lane(&t(1)).unwrap().points, vec![(0.1, 0.3), (0.2, 1.0)]);
    assert_eq!(take.lanes.len(), 2);
}

#[test]
fn thinning_keeps_the_shape_and_its_jumps() {
    // A slow ramp, then a jump, then flat.
    let mut pts: Vec<(f64, f32)> = (0..=100).map(|k| (k as f64 * 0.003, k as f32 * 0.005)).collect();
    pts.push((0.3015, 0.9));
    pts.extend((1..=50).map(|k| (0.3015 + k as f64 * 0.003, 0.9)));
    let thin = thin(&pts, 0.004);
    assert!(thin.len() <= 6, "{thin:?}");
    // The ramp's ends and both sides of the jump are kept.
    assert!(thin.contains(&(0.3, 0.5)) && thin.contains(&(0.3015, 0.9)), "{thin:?}");
    assert_eq!(thin.first(), pts.first());
    assert_eq!(thin.last(), pts.last());
}

#[test]
fn a_take_within_one_pass_is_placed_where_it_was_played() {
    let f = fit(&[(2.25, 0.1), (2.5, 0.8)], Length::Bars(4));
    assert_eq!(f.points, vec![(0.25, 0.1), (0.5, 0.8)]);
    assert_eq!(f.speed, 0);
}

#[test]
fn looping_the_last_whole_pass_wins() {
    // From 0.5 through three wraps to 3.2: passes 1 and 2 are whole; 2 wins.
    let pts: Vec<(f64, f32)> = (0..=27).map(|k| (0.5 + k as f64 * 0.1, if k >= 15 { 0.9 } else { 0.1 })).collect();
    let f = fit(&pts, Length::Arrangement);
    assert!(f.points.iter().all(|p| p.1 == 0.9), "{f:?}");
    assert!(f.points.first().unwrap().0 < 1e-6 && (f.points.last().unwrap().0 - 1.0).abs() < 1e-6);
    // No whole pass: 0.6 … 1.3; the later pass wins its part, the earlier fills the rest.
    let f = fit(&[(0.6, 0.2), (0.9, 0.3), (1.1, 0.7), (1.3, 0.8)], Length::Arrangement);
    assert_eq!(f.points.len(), 4, "{f:?}");
    assert!((f.points[0].0 - 0.1).abs() < 1e-9 && f.points[0].1 == 0.7 && f.points[3].1 == 0.3);
}

#[test]
fn until_stopped_over_passes_plays_slower_and_says_so() {
    // 2.4 passes from the start of pass 0: ÷3, the last 0.6 held.
    let f = fit(&[(0.0, 0.0), (2.4, 1.0)], Length::UntilStopped);
    assert_eq!(crate::model::matrix::speed(f.speed).1, "÷3");
    assert!((f.points[1].0 - 0.8).abs() < 1e-9, "{f:?}");
    assert!(f.note.unwrap().contains("÷3"));
    // Within a pass: as played.
    assert_eq!(fit(&[(0.2, 0.0), (0.7, 1.0)], Length::UntilStopped).speed, 0);
}

#[test]
fn a_stroke_is_corner_anchors_and_one_point_holds() {
    assert!(stroke(&[]).is_none());
    assert_eq!(stroke(&[(0.5, 0.25)]).unwrap().anchors.len(), 2);
    assert_eq!(stroke(&[(0.0, 0.0), (1.0, 1.0)]).unwrap().anchors[1].at, Pt::new(1.0, 1.0));
}
