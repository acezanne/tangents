//! On a midi device's parameters, with a fake port and a fake gamepad (a hosted plug-in needs a
//! library on disk: its side is tried by hand, and in `soundcraft_mix`'s strip tests).

use super::*;
use crate::app::midi::MidiMsg;
use crate::app::pad_map::PadMapMsg;
use crate::model::matrix::Source;
use crate::model::project::Store;

/// An app whose synth sends midi, no device chosen, its panels kept in `dir`.
fn app(dir: &std::path::Path) -> (Tangents, Seat) {
    let mut a = Tangents::boot(Some(Store::new(dir.to_path_buf())));
    a.dialogs = false;
    a.gear.scan = Some(std::sync::Arc::default());
    let t = a.studio.synth;
    a.midi_msg(MidiMsg::Out(t.0));
    (a, Seat { track: t.0, at: At::Midi })
}

/// What the fake port was sent.
#[derive(Clone, Default)]
struct Log(std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>);

impl soundcraft_playback::midi_out::Sink for Log {
    fn send(&mut self, _port: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.lock().unwrap().push(bytes.to_vec());
        Ok(())
    }
}

fn send(a: &mut Tangents, m: PanelMsg) {
    let _ = a.update(Message::Panel(m));
}

/// The dialog open on the layout, `names` dragged each onto a control's axis; their keys.
fn wired(a: &mut Tangents, seat: Seat, names: &[(&str, &'static str, usize)]) -> Vec<String> {
    send(a, PanelMsg::Choose(seat, "gamepad"));
    assert!(a.panels.dialog_open());
    let all = a.reaches(seat);
    names
        .iter()
        .map(|(name, part, axis)| {
            let r = all.iter().find(|r| r.name.ends_with(name)).unwrap_or_else(|| panic!("no {name}"));
            send(a, PanelMsg::Take(r.param.clone(), r.name.clone()));
            for x in [0.0, 30.0] {
                send(a, PanelMsg::Pointer(Point::new(x, 0.0)));
            }
            send(a, PanelMsg::Over(part, *axis, true));
            send(a, PanelMsg::Drop);
            r.param.clone()
        })
        .collect()
}

/// A control's input as its view sends it.
fn input(a: &mut Tangents, seat: Seat, id: &str, input: crate::app::bind::BoundInput, m: PanelMsg) {
    let part = a.panel_in(seat).unwrap().1.part(id).unwrap();
    let axes = a.panel_axes(seat, part);
    let e = crate::app::bind::BoundEvent { axes, input, host: None, apply: Some(Box::new(Message::Panel(m))) };
    let _ = a.update(Message::Bound(Box::new(e)));
}

fn slide(a: &mut Tangents, seat: Seat, id: &'static str, i: KnobInput) {
    input(a, seat, id, crate::app::bind::BoundInput::Knob(i), PanelMsg::Slide(seat, id, i));
}

fn value(a: &Tangents, seat: Seat, key: &str) -> Option<u16> {
    a.midi_of(TrackId(seat.track)).values.get(key).copied()
}

#[test]
fn a_chosen_layout_opens_the_dialog_and_is_remembered_for_that_device() {
    let dir = crate::tempdir::TempDir::new("tangents-panels");
    let (mut a, seat) = app(&dir);
    assert!(a.panel_in(seat).is_none());
    let k = wired(&mut a, seat, &[("cutoff", "l2", 0), ("resonance", "left", 1)]);
    assert!(a.midi_of(TrackId(seat.track)).device.is_some(), "none was chosen: the generic one is");
    send(&mut a, PanelMsg::Close);
    let want = a.panel_in(seat).unwrap().0.clone();
    assert_eq!(want.wires.iter().map(|w| w.param.clone()).collect::<Vec<_>>(), k);
    // Another project, another track: shown as soon as the device is chosen.
    let (mut b, seat) = app(&dir);
    assert!(b.panel_in(seat).is_none(), "no device yet");
    b.device_msg(crate::app::device::DeviceMsg::Choose(seat.track, Some(crate::app::device::generic_ref())));
    assert_eq!(b.panel_in(seat).map(|p| p.0.clone()), Some(want));
    send(&mut b, PanelMsg::Remove(seat));
    assert!(b.panel_in(seat).is_none());
    assert!(Store::new(dir.to_path_buf()).prefs().control_panels.is_empty());
}

#[test]
fn a_parameter_clicked_waits_for_a_control_and_one_dropped_nowhere_goes_back() {
    let dir = crate::tempdir::TempDir::new("tangents-panels");
    let (mut a, seat) = app(&dir);
    send(&mut a, PanelMsg::Choose(seat, "gamepad"));
    let r = a.reaches(seat).swap_remove(3);
    let take = |a: &mut Tangents| send(a, PanelMsg::Take(r.param.clone(), r.name.clone()));
    let taken = |a: &Tangents| a.panels.dialog.as_ref().unwrap().take.is_some();
    let wires = |a: &Tangents| a.panel_in(seat).unwrap().0.wires.len();
    // Clicked: it stays taken until a control is clicked.
    take(&mut a);
    send(&mut a, PanelMsg::Drop);
    assert!(taken(&a) && wires(&a) == 0);
    send(&mut a, PanelMsg::Over("r1", 0, true));
    send(&mut a, PanelMsg::Drop);
    assert!(!taken(&a) && wires(&a) == 1);
    // Dragged and let go over nothing.
    take(&mut a);
    send(&mut a, PanelMsg::Pointer(Point::ORIGIN));
    send(&mut a, PanelMsg::Pointer(Point::new(50.0, 0.0)));
    send(&mut a, PanelMsg::Drop);
    assert!(!taken(&a) && wires(&a) == 1);
    // Escape puts one taken back, then closes.
    take(&mut a);
    a.panel_escape();
    assert!(a.panels.dialog_open() && !taken(&a));
    a.panel_escape();
    assert!(!a.panels.dialog_open());
}

#[test]
fn a_control_moves_each_parameter_over_its_range_as_one_undo_step_and_is_captured() {
    let dir = crate::tempdir::TempDir::new("tangents-panels");
    let (mut a, seat) = app(&dir);
    let k = wired(&mut a, seat, &[("cutoff", "l2", 0), ("resonance", "l2", 0)]);
    for (end, v) in [(End::Min, 0.75), (End::Max, 0.25)] {
        send(&mut a, PanelMsg::Range(k[1].clone(), RangeInput::Set(end, v)));
        assert_eq!(a.control_at(seat, cp::GAMEPAD.part("l2").unwrap(), 0), if end == End::Min { 0.0 } else { 1.0 }, "the end moved is what sounds");
    }
    send(&mut a, PanelMsg::Range(k[1].clone(), RangeInput::Done));
    send(&mut a, PanelMsg::Close);
    a.studio.reset_history();
    slide(&mut a, seat, "l2", KnobInput::Begin);
    for (beat, dy) in [(1.0, 5000.0), (2.0, -5000.0)] {
        a.sections.fake = Some((beat * a.samples_per_beat()) as i64);
        a.roll_rec.test_position = a.sections.fake;
        a.sections_tick();
        slide(&mut a, seat, "l2", KnobInput::Drag { dy, fine: false });
    }
    slide(&mut a, seat, "l2", KnobInput::End);
    let (x, y) = (value(&a, seat, &k[0]).unwrap(), value(&a, seat, &k[1]).unwrap());
    assert_eq!(x, 127);
    assert!((f32::from(y) / 127.0 - 0.25).abs() < 0.01, "turned round, at its end: {y}");
    assert_eq!(a.studio.engine.undo_history().len(), 1);
    // The events lane has each parameter's own movement.
    let targets: Vec<Target> = k.iter().map(|k| a.device_target(seat.track, k).unwrap()).collect();
    let curves = &a.events.mem.controls.curves;
    for (t, (low, high)) in targets.iter().zip([(0.0, 1.0), (0.25, 0.75)]) {
        let c = curves.iter().find(|c| c.key == vec![t.clone()]).expect("captured");
        let v: Vec<f32> = c.ring.range(f64::MIN, f64::MAX).map(|s| s.v.v).collect();
        let (lo, hi) = v.iter().fold((1.0f32, 0.0f32), |(l, h), v| (l.min(*v), h.max(*v)));
        assert!((lo - low).abs() < 0.01 && (hi - high).abs() < 0.01, "{lo} to {hi}");
    }
}

#[test]
fn a_button_is_its_most_while_held_and_rows_move_the_control() {
    let dir = crate::tempdir::TempDir::new("tangents-panels");
    let (mut a, seat) = app(&dir);
    let k = wired(&mut a, seat, &[("cutoff", "l1", 0), ("resonance", "r2", 0)]);
    send(&mut a, PanelMsg::Close);
    let hold = |a: &mut Tangents, on: bool| {
        input(a, seat, "l1", crate::app::bind::BoundInput::Switch(crate::ui::switch::SwitchInput::Hold(on)), PanelMsg::Hold(seat, "l1", on));
    };
    let t = a.device_target(seat.track, &k[0]).unwrap();
    hold(&mut a, true);
    assert_eq!(a.target_travel(&t), Some(1.0));
    hold(&mut a, false);
    assert_eq!(value(&a, seat, &k[0]), Some(0));
    // A matrix row on the parameter moves the slider wired to it.
    let r2 = cp::GAMEPAD.part("r2").unwrap();
    let t = a.device_target(seat.track, &k[1]).unwrap();
    let cc = Control::Midi { port: None, channel: None, what: crate::controls::MidiWhat::Cc { n: 1 } };
    a.edit_matrix("row", |m| {
        m.add_row(Source::Control { control: cc.clone() }, vec![t]);
    });
    // (As seen while it plays.)
    a.shot_play = Some(0);
    for v in [0.8, 0.3] {
        a.ctl.controls.hub.set(cc.clone(), v);
        a.ctl.controls.step(1.0, None);
        a.move_tick();
        assert!((a.control_at(seat, r2, 0) - v).abs() < 0.01);
    }
}

#[test]
fn the_gamepad_moves_the_wired_parameters_over_their_ranges() {
    let dir = crate::tempdir::TempDir::new("tangents-panels");
    let (mut a, seat) = app(&dir);
    let k = wired(&mut a, seat, &[("cutoff", "l2", 0), ("resonance", "left", 0)]);
    send(&mut a, PanelMsg::Range(k[0].clone(), RangeInput::Set(End::Max, 0.5)));
    send(&mut a, PanelMsg::Range(k[0].clone(), RangeInput::Done));
    a.shot_play = Some(0);
    a.pad_map.shown = Some(crate::app::pad_map::made_up_pad());
    let ch = a.channel_of_track(TrackId(seat.track)).unwrap();
    let log = Log::default();
    let l = log.clone();
    a.midi.test_sink = Some(Box::new(move || Box::new(l.clone())));
    a.midi_msg(MidiMsg::Enable("synth box".into()));
    a.midi_msg(MidiMsg::Port(seat.track, "synth box".into()));
    let toggle = PadMapMsg::Toggle(ch, crate::app::pad_map::MIDI_SLOT);
    let _ = a.update(Message::PadMap(toggle));
    a.pad_map_tick();
    let t: Vec<Target> = k.iter().map(|k| a.device_target(seat.track, k).unwrap()).collect();
    let sounds = |a: &mut Tangents, i: usize| {
        a.move_tick();
        a.resolve_target(&t[i]).unwrap().range.travel(a.moved_target(&t[i]).unwrap())
    };
    assert!(a.holds_pad(ch, crate::app::pad_map::MIDI_SLOT));
    // At rest: a trigger at its least, a stick in its middle.
    assert!(sounds(&mut a, 0) < 0.01 && (sounds(&mut a, 1) - 0.5).abs() < 0.01);
    // The slider on the screen moves the trigger's value, and nothing is stored.
    slide(&mut a, seat, "l2", KnobInput::Begin);
    slide(&mut a, seat, "l2", KnobInput::Drag { dy: -5000.0, fine: false });
    slide(&mut a, seat, "l2", KnobInput::End);
    assert!((sounds(&mut a, 0) - 0.5).abs() < 0.01, "{}", sounds(&mut a, 0));
    assert_eq!(a.target_travel(&t[0]), Some(0.5));
    assert_eq!(a.control_at(seat, cp::GAMEPAD.part("l2").unwrap(), 0), 1.0);
    // While the song rests it is sent as it moves (not the stick, which was not touched).
    assert!(!a.player.is_playing());
    assert_eq!(log.0.lock().unwrap().iter().flatten().collect::<Vec<_>>(), [&0xB0, &74, &64], "half of its range");
    // Rewired while held: live at once.
    send(&mut a, PanelMsg::Unwire(k[0].clone()));
    a.move_tick();
    assert!(a.moved_target(&t[0]).is_none());
    // Its panel gone, the pad is free.
    send(&mut a, PanelMsg::Remove(seat));
    assert!(a.pad_holder().is_none() && a.projects.meta.pad_devices.is_empty());
}
