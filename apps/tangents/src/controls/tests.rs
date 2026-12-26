use super::*;
use soundcraft_mix::{live_cell, live_value};

fn cc(n: u8) -> Control {
    Control::Midi { port: Some("keys".into()), channel: Some(0), what: MidiWhat::Cc { n } }
}

fn feed(row: u64, control: Control, slew: f32, rate: bool) -> Feed {
    Feed { row, control, slew, rate, cell: live_cell(0.5), offset: 0.0, lift: None, physics: None }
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

#[test]
fn one_pad_is_read_from_one_backend_only() {
    use super::pads::{FakePads, Merged, PadBackend, PadEvent, PadInfo};
    let info = |name: &str, backend| PadInfo {
        name: name.into(),
        sticks: vec![(Side::Left, Axis::X)],
        triggers: Vec::new(),
        buttons: Vec::new(),
        extra: Vec::new(),
        backend,
    };
    let stick = |name: &str, value| PadEvent::Stick { pad: name.into(), side: Side::Left, axis: Axis::X, value };
    // GameController knows the DualSense; gilrs knows it too (by its own name) and a second pad.
    let apple = FakePads {
        queue: vec![PadEvent::Connected(info("DualSense Wireless Controller", "gamecontroller")), stick("DualSense Wireless Controller", 1.0)],
        connected: Vec::new(),
    };
    let gilrs = FakePads {
        queue: vec![
            PadEvent::Connected(info("PS5 Controller", "gilrs")),
            stick("PS5 Controller", -1.0),
            PadEvent::Connected(info("8BitDo Pro 2", "gilrs")),
            stick("8BitDo Pro 2", 0.5),
        ],
        connected: Vec::new(),
    };
    let mut m = Merged { first: apple, second: gilrs };
    let mut sent = Vec::new();
    m.poll(&mut |e| sent.push(e));
    let names: Vec<&str> = sent.iter().map(PadEvent::pad).collect();
    assert_eq!(
        names,
        ["DualSense Wireless Controller", "DualSense Wireless Controller", "8BitDo Pro 2", "8BitDo Pro 2"],
        "gilrs's DualSense is dropped"
    );
    let listed: Vec<(String, &str)> = m.pads().into_iter().map(|p| (p.name, p.backend)).collect();
    assert_eq!(listed, [("DualSense Wireless Controller".to_string(), "gamecontroller"), ("8BitDo Pro 2".to_string(), "gilrs")]);
}

#[test]
fn a_row_learnt_on_one_backend_reads_the_other() {
    assert_eq!(super::pads::canonical("PS5 Controller"), super::pads::canonical("DualSense Wireless Controller"));
    assert_eq!(super::pads::canonical("PS4 Controller"), super::pads::canonical("DUALSHOCK 4 Wireless Controller"));
    assert_eq!(super::pads::canonical("8BitDo Pro 2"), "8BitDo Pro 2");
    // A row saved with gilrs's old name for the pad, the value sent under GameController's.
    let input = PadInput::Trigger { side: Side::Right };
    let row = Control::Pad { pad: Some("PS5 Controller".into()), input };
    let mut raw = Raw::default();
    raw.set(Control::Pad { pad: Some("DualSense Wireless Controller".into()), input }, 0.8);
    assert_eq!(raw.latest(&row), Some(0.8));
    let other = Control::Pad { pad: Some("Xbox Wireless Controller".into()), input };
    assert_eq!(raw.latest(&other), None, "another pad's row does not read it");
}

#[test]
fn new_pad_sources_feed_rows_rest_and_learn() {
    use super::pads::{FakePads, PadBackend, PadEvent, apply};
    let hub = Hub::default();
    let name = "DualSense Wireless Controller";
    let tilt = Control::Pad { pad: Some(name.into()), input: PadInput::Motion { what: PadMotion::TiltX } };
    let touch_x = Control::Pad { pad: None, input: PadInput::Touch { finger: 1, what: TouchWhat::X } };
    let touched = Control::Pad { pad: None, input: PadInput::Touch { finger: 0, what: TouchWhat::Touched } };
    let pressure = Control::Pad { pad: None, input: PadInput::Pressure { button: PadButton::South } };
    // Before anything is sent: motion and a finger's position rest in the middle, the rest at 0.
    assert_eq!((tilt.rest(), touch_x.rest(), touched.rest(), pressure.rest()), (0.5, 0.5, 0.0, 0.0));
    let ev = |input, value| PadEvent::Input { pad: name.into(), input, value };
    hub.learn(Some(Learn::Pad));
    let mut fake = FakePads {
        queue: vec![
            ev(PadInput::Motion { what: PadMotion::TiltX }, 0.6),
            ev(PadInput::Pressure { button: PadButton::South }, 0.3),
            ev(PadInput::Motion { what: PadMotion::TiltX }, 0.9),
            ev(PadInput::Touch { finger: 1, what: TouchWhat::X }, 2.0),
        ],
        connected: Vec::new(),
    };
    let mut pads = Vec::new();
    fake.poll(&mut |e| apply(&hub, e, DEAD_ZONE, &mut pads));
    assert_eq!(hub.take_learned(), Some(tilt.clone()), "a tilt well off level is learnt; slight moves are not");
    let feeds = vec![feed(1, tilt.clone(), 0.0, false), feed(2, touch_x.clone(), 0.0, false), feed(3, pressure.clone(), 0.0, false)];
    let mut p = Processor::default();
    hub.with_raw(|r| p.step(0.004, r, &feeds));
    assert_eq!(live_value(&feeds[0].cell), 0.9);
    assert_eq!(live_value(&feeds[1].cell), 1.0, "held to the range");
    assert_eq!(live_value(&feeds[2].cell), 0.3);
    assert!(super::thread::wants_motion(&feeds), "a row on tilt: sensors on");
    assert!(!super::thread::wants_motion(&feeds[1..]), "none: off");
    assert_eq!(tilt.label(), "tilt x · dualsense wireless controller");
    assert_eq!(touch_x.label(), "touchpad finger 2 x");
    assert_eq!(pressure.label(), "south (a, cross) pressure");
}

/// `unsafe` is allowed in `controls/apple_pads.rs` only (the narrow exception; the crate's lint
/// is "deny", not "forbid", for its sake): this fails if the word appears as code in any other
/// source file of tangents.
#[test]
fn no_unsafe_outside_apple_pads() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).expect("src readable").flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let allowed = src.join("controls").join("apple_pads.rs");
    let declared = src.join("controls").join("mod.rs");
    let mut files = Vec::new();
    walk(&src, &mut files);
    assert!(files.len() > 50, "found the sources ({})", files.len());
    let mut found = Vec::new();
    for f in files.iter().filter(|f| **f != allowed) {
        let text = std::fs::read_to_string(f).expect("readable");
        let lines: Vec<&str> = text.lines().collect();
        for (n, line) in lines.iter().enumerate() {
            // The one allowance: on the declaration of `apple_pads` itself.
            if *f == declared && line.trim() == "#[allow(unsafe_code)]" && lines.get(n + 1).is_some_and(|l| l.trim() == "pub mod apple_pads;") {
                continue;
            }
            // Code only: a comment or a string may say the word ("an unsafe path").
            let code = line.split("//").next().unwrap_or("");
            let code: String = code.split('"').step_by(2).collect();
            let words = code.split(|c: char| !(c.is_alphanumeric() || c == '_'));
            if words.into_iter().any(|w| w == "unsafe" || w == "unsafe_code") {
                found.push(format!("{}:{}: {line}", f.display(), n + 1));
            }
        }
    }
    assert!(found.is_empty(), "unsafe outside apple_pads.rs:\n{}", found.join("\n"));
}

/// The thread polls fast only while a row is on a controller or learning is armed.
#[test]
fn the_thread_polls_slowly_when_nothing_is_served() {
    use super::thread::wait;
    assert_eq!(wait(true, false), TICK);
    assert_eq!(wait(false, true), TICK);
    assert!(wait(false, false) >= TICK * 10);
}

/// A stick leaving its rest wakes the app only while the app moves something with it itself; what was
/// sent before that is told apart.
#[test]
fn a_watched_stick_wakes_the_app() {
    let hub = Hub::default();
    let woken = std::sync::Arc::new(AtomicU32::new(0));
    let w = std::sync::Arc::clone(&woken);
    hub.set_wake(Some(std::sync::Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    })));
    let stick = Control::Pad { pad: Some("p".into()), input: PadInput::Stick { side: Side::Left, axis: Axis::X, mode: StickMode::Position } };
    hub.set_from_device(stick.clone(), 0.9);
    assert_eq!(woken.load(Ordering::Relaxed), 0);
    hub.watch(true);
    let since = hub.with_raw(|r| r.count);
    assert_eq!(hub.latest_since(&stick, since), None, "sent before");
    hub.set_from_device(stick.clone(), 0.8);
    assert_eq!((woken.load(Ordering::Relaxed), hub.latest_since(&stick, since)), (1, Some(0.8)));
    hub.set_from_device(stick, 0.5);
    assert_eq!(woken.load(Ordering::Relaxed), 1, "back at rest");
}
