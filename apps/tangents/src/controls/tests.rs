use super::*;
use soundcraft_mix::{live_cell, live_value};

fn cc(n: u8) -> Control {
    Control::Midi { port: Some("keys".into()), channel: Some(0), what: MidiWhat::Cc { n } }
}

fn feed(row: u64, control: Control, slew: f32, rate: bool) -> Feed {
    Feed { row, control, slew, rate, cell: live_cell(0.5) }
}

#[test]
fn rows_follow_their_controller_with_slew_and_rate() {
    let mut raw = Raw::default();
    let mut p = Processor::default();
    let plain = feed(1, cc(74), 0.0, false);
    let slewed = feed(2, cc(74), 0.5, false);
    let rate = feed(3, cc(74), 0.0, true);
    let bend = feed(4, Control::Midi { port: None, channel: None, what: MidiWhat::PitchBend }, 0.0, false);
    let feeds = [plain.clone(), slewed.clone(), rate.clone(), bend.clone()];
    p.step(0.004, &raw, &feeds);
    assert_eq!(live_value(&plain.cell), 0.0, "nothing sent: a cc rests at the bottom");
    assert_eq!(live_value(&bend.cell), 0.5, "pitch bend in the middle");
    assert_eq!(live_value(&rate.cell), 0.5, "still: the middle");
    raw.set(cc(74), 1.0);
    // A wildcard row takes any port and channel.
    raw.set(Control::Midi { port: Some("other".into()), channel: Some(3), what: MidiWhat::PitchBend }, 0.8);
    p.step(0.004, &raw, &feeds);
    assert_eq!(live_value(&plain.cell), 1.0, "at once");
    assert!((live_value(&bend.cell) - 0.8).abs() < 1e-6);
    let s = live_value(&slewed.cell);
    assert!(s > 0.0 && s < 0.05, "gliding: {s}");
    assert!(live_value(&rate.cell) > 0.5, "rising fast: above the middle");
    for _ in 0..1000 {
        p.step(0.004, &raw, &feeds);
    }
    assert!(live_value(&slewed.cell) > 0.99, "arrived after four seconds");
    assert!((live_value(&rate.cell) - 0.5).abs() < 1e-3, "at rest again: the middle");
    raw.set(cc(74), 0.0);
    for _ in 0..5 {
        p.step(0.004, &raw, &feeds);
    }
    assert!(live_value(&rate.cell) < 0.5, "falling: below");
}

#[test]
fn a_nudged_stick_moves_its_value_while_pushed_and_holds() {
    let mut raw = Raw::default();
    let mut p = Processor::default();
    let stick = |mode| Control::Pad { pad: None, input: PadInput::Stick { side: Side::Left, axis: Axis::X, mode } };
    let pos = feed(1, stick(StickMode::Position), 0.0, false);
    let nudge = feed(2, stick(StickMode::Nudge), 0.0, false);
    let feeds = [pos.clone(), nudge.clone()];
    p.step(0.01, &raw, &feeds);
    assert_eq!((live_value(&pos.cell), live_value(&nudge.cell)), (0.5, 0.5));
    let sent = Control::Pad { pad: Some("ds4".into()), input: PadInput::Stick { side: Side::Left, axis: Axis::X, mode: StickMode::Position } };
    raw.set(sent.clone(), 1.0);
    for _ in 0..25 {
        p.step(0.01, &raw, &feeds);
    }
    assert_eq!(live_value(&pos.cell), 1.0, "where the stick is");
    assert!((live_value(&nudge.cell) - 0.75).abs() < 1e-3, "a quarter second pushed: a quarter of the way: {}", live_value(&nudge.cell));
    raw.set(sent, 0.5);
    for _ in 0..50 {
        p.step(0.01, &raw, &feeds);
    }
    assert_eq!(live_value(&pos.cell), 0.5, "let go: centred");
    assert!((live_value(&nudge.cell) - 0.75).abs() < 1e-3, "let go: it stays");
}

#[test]
fn learn_takes_the_next_controller_moved() {
    let hub = Hub::default();
    hub.learn(Some(Learn::Pad));
    // A cc is not what it listens for; a stick barely moved is not taken; one pushed is.
    hub.set(cc(7), 0.4);
    let stick = Control::Pad { pad: Some("ds4".into()), input: PadInput::Stick { side: Side::Right, axis: Axis::Y, mode: StickMode::Position } };
    hub.set(stick.clone(), 0.6);
    assert_eq!(hub.learning(), Some(Learn::Pad));
    hub.set(stick.clone(), 0.95);
    assert_eq!(hub.learning(), None);
    assert_eq!(hub.take_learned(), Some(stick.clone()));
    assert_eq!(hub.take_learned(), None, "once");
    hub.set(cc(1), 0.2);
    assert_eq!(hub.take_learned(), None, "not armed");
    hub.learn(Some(Learn::Midi));
    hub.set(cc(2), 0.3);
    assert_eq!(hub.take_learned(), Some(cc(2)));
    hub.set(cc(1), 0.2);
    // Labels and files.
    assert_eq!(cc(74).label(), "cc 74 · ch 1 · keys");
    let nudge = Control::Pad { pad: None, input: PadInput::Stick { side: Side::Left, axis: Axis::X, mode: StickMode::Nudge } };
    assert_eq!(nudge.label(), "left stick x · nudge");
    let text = serde_json::to_string(&nudge).unwrap();
    assert_eq!(serde_json::from_str::<Control>(&text).unwrap(), nudge);
    assert_eq!(dead_zone(0.05, 0.1), 0.0);
    assert!((dead_zone(0.55, 0.1) - 0.5).abs() < 1e-6);
    assert_eq!(dead_zone(-1.0, 0.1), -1.0);
}
