use super::*;
use crate::controls::pads::apply;
use crate::controls::{Control, Hub};

fn dualsense() -> Reading {
    Reading {
        name: "DualSense Wireless Controller".into(),
        sticks: [(0.02, 0.0), (0.0, -1.0)],
        triggers: [0.0, 0.6],
        buttons: vec![
            (PadButton::South, ButtonReading { pressed: true, value: 1.0, analog: false }),
            (PadButton::RightShoulder, ButtonReading { pressed: true, value: 0.4, analog: true }),
        ],
        motion: Some(([0.0, 0.0, -1.0], 0.0)),
        touch: Some([FingerReading { x: 0.5, y: -0.5, touched: true }, FingerReading::default()]),
    }
}

fn pad(input: PadInput) -> Control {
    Control::Pad { pad: Some("DualSense Wireless Controller".into()), input }
}

#[test]
fn a_reading_offers_pressure_motion_and_touchpad_sources() {
    let r = dualsense();
    let info = r.info(true);
    assert_eq!(info.backend, BACKEND);
    assert!(info.extra.contains(&PadInput::Pressure { button: PadButton::RightShoulder }));
    assert!(!info.extra.contains(&PadInput::Pressure { button: PadButton::South }), "a digital button has no pressure");
    for what in [PadMotion::TiltX, PadMotion::TiltY, PadMotion::Twist] {
        assert!(info.extra.contains(&PadInput::Motion { what }));
    }
    assert_eq!(info.extra.iter().filter(|i| matches!(i, PadInput::Touch { .. })).count(), 6, "two fingers: x, y, touched");
    assert!(!r.info(false).extra.iter().any(|i| matches!(i, PadInput::Motion { .. })), "no motion: not offered");
}

#[test]
fn readings_reach_the_hub_as_values() {
    let hub = Hub::default();
    let mut pads = Vec::new();
    for e in dualsense().events() {
        apply(&hub, e, DEAD, &mut pads);
    }
    let near = |c: Control, want: f32| {
        let v = hub.latest(&c).unwrap_or(f32::NAN);
        assert!((v - want).abs() < 1e-4, "{c:?}: {v} (want {want})");
    };
    near(pad(PadInput::Stick { side: Side::Left, axis: Axis::X, mode: crate::controls::StickMode::Position }), 0.5);
    near(pad(PadInput::Stick { side: Side::Right, axis: Axis::Y, mode: crate::controls::StickMode::Position }), 0.0);
    near(pad(PadInput::Trigger { side: Side::Right }), 0.6);
    near(pad(PadInput::Pressure { button: PadButton::RightShoulder }), 0.4);
    // Level and still: every motion source in the middle.
    for what in [PadMotion::TiltX, PadMotion::TiltY, PadMotion::Twist] {
        near(pad(PadInput::Motion { what }), 0.5);
    }
    near(pad(PadInput::Touch { finger: 0, what: TouchWhat::X }), 0.75);
    near(pad(PadInput::Touch { finger: 0, what: TouchWhat::Y }), 0.25);
    near(pad(PadInput::Touch { finger: 0, what: TouchWhat::Touched }), 1.0);
    near(pad(PadInput::Touch { finger: 1, what: TouchWhat::X }), 0.5);
    near(pad(PadInput::Touch { finger: 1, what: TouchWhat::Touched }), 0.0);
}

const DEAD: f32 = crate::controls::DEAD_ZONE;

#[test]
fn motion_maps_tilt_and_twist_to_the_range() {
    // Rolled a quarter turn right: gravity along +x.
    let v = motion_values([1.0, 0.0, 0.0], 0.0);
    assert_eq!(v[0], (PadMotion::TiltX, 1.0));
    assert_eq!(v[1], (PadMotion::TiltY, 0.5));
    // Tipped away: gravity along -y reads as toward 1.
    assert_eq!(motion_values([0.0, -1.0, 0.0], 0.0)[1], (PadMotion::TiltY, 1.0));
    // Turning: half of full twist reads 0.75; beyond full stays at the end.
    assert_eq!(motion_values([0.0; 3], f64::from(TWIST_FULL) / 2.0)[2], (PadMotion::Twist, 0.75));
    assert_eq!(motion_values([0.0; 3], -100.0)[2], (PadMotion::Twist, 0.0));
    // Shaken past 1 g: held at the ends.
    assert_eq!(motion_values([-3.0, 0.0, 0.0], 0.0)[0], (PadMotion::TiltX, 0.0));
}

#[test]
fn only_what_changed_is_sent_again() {
    let r = dualsense();
    let mut seen = HashMap::new();
    let all = changes(None, &r, &mut seen);
    assert_eq!(all.len(), r.events().len(), "the first reading: everything");
    let mut again = HashMap::new();
    assert!(changes(Some(&seen), &r, &mut again).is_empty(), "nothing moved: nothing sent");
    let mut moved = r.clone();
    moved.triggers[1] = 0.9;
    if let Some(t) = moved.touch.as_mut() {
        t[0].touched = false;
    }
    let mut third = HashMap::new();
    let sent = changes(Some(&again), &moved, &mut third);
    assert!(sent.iter().any(|e| matches!(e, PadEvent::Trigger { side: Side::Right, .. })));
    // A finger lifted: touched goes to 0 and its position back to the middle.
    let touch: Vec<_> = sent.iter().filter(|e| matches!(e, PadEvent::Input { input: PadInput::Touch { finger: 0, .. }, .. })).collect();
    assert_eq!(touch.len(), 3, "{sent:?}");
    assert_eq!(sent.len(), 4, "{sent:?}");
}
