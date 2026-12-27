use super::*;
use crate::app::Message;
use crate::app::midi::MidiMsg;
use crate::device_data::tests::{KIT, SYNTH};
use crate::model::matrix::{Slot, Target, What};
use soundcraft_playback::midi_out::Sink;

/// What the fake port was sent, message by message.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<Vec<u8>>>>);

impl Sink for Log {
    fn send(&mut self, _port: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.lock().unwrap().push(bytes.to_vec());
        Ok(())
    }
}

impl Log {
    fn take(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

fn acme() -> DeviceRef {
    DeviceRef { manufacturer: "Acme".into(), device: "Box One".into(), user: true }
}

/// An app whose synth (or drum) track sends to a fake port on channel 1 and plays the test
/// device (read already; nothing is listed from disk).
fn app(log: &Log, drums: bool) -> (Tangents, TrackId) {
    let mut a = crate::app::roll::tests_support::app();
    let l = log.clone();
    a.midi.test_sink = Some(Box::new(move || Box::new(l.clone())));
    a.midi_msg(MidiMsg::Enable("synth box".into()));
    let t = if drums { a.studio.drums } else { a.studio.synth };
    a.midi_msg(MidiMsg::Out(t.0));
    // No listing from disk in tests.
    a.gear.scan = Some(Arc::default());
    a.gear.loaded.insert(acme(), Arc::new(device_data::parse(SYNTH, Some(KIT))));
    a.make_lane_infos();
    a.device_msg(DeviceMsg::Choose(t.0, Some(acme())));
    (a, t)
}

fn key(a: &Tangents, t: TrackId, name: &str) -> String {
    a.device_of(t).unwrap().params.iter().find(|p| p.name == name).unwrap().key()
}

/// Parameter `k`'s bar: its input as the bar sends it (a bound control, see `bind`).
fn bar_of(a: &Tangents, t: TrackId, k: &str, i: BarInput) -> Message {
    let axes = a.device_target(t.0, k).map(|tg| vec![vec![tg]]).unwrap_or_default();
    let host = Some(crate::app::autoauto::RowAt::place(&format!("device t{} {k}", t.0), crate::model::mix::Channel::Inst(0)));
    crate::app::bind::bar_msg(axes, host, i, Message::Device(DeviceMsg::Bar(t.0, k.to_string(), i)))
}

fn bar(a: &mut Tangents, t: TrackId, k: &str, i: BarInput) {
    let m = bar_of(a, t, k, i);
    let _ = a.update(m);
}

#[test]
fn a_parameter_is_unset_until_moved_then_sent_deduplicated_and_kept_as_one_step() {
    let log = Log::default();
    let (mut a, t) = app(&log, false);
    let cutoff = key(&a, t, "Cutoff");
    assert!(a.midi_of(t).values.is_empty() && log.take().is_empty(), "chosen: unset, nothing sent");
    a.device_msg(DeviceMsg::SendAll(t.0));
    assert!(log.take().is_empty(), "send all: only set values");
    // Pressed at the start: sent at once, on cc 74, channel 1.
    bar(&mut a, t, &cutoff, BarInput::Begin(0.0));
    assert_eq!(log.take(), [vec![0xB0, 74, 0]]);
    // The same value again: nothing; another goes at once or, within the gap, when it is over
    // (the gap's arithmetic: `the_outbox_sends_each_value_once_and_at_most_every_gap`).
    bar(&mut a, t, &cutoff, BarInput::Move(0.0));
    assert!(log.take().is_empty());
    bar(&mut a, t, &cutoff, BarInput::Move(1.0));
    let mut sent = log.take();
    std::thread::sleep(GAP + Duration::from_millis(5));
    a.device_tick();
    sent.extend(log.take());
    assert_eq!(sent, [vec![0xB0, 74, 127]], "once");
    assert!(a.midi_of(t).values.is_empty(), "not kept while dragged");
    // Let go: kept (it was sent: not again), one undo step back to unset.
    bar(&mut a, t, &cutoff, BarInput::End);
    assert!(log.take().is_empty());
    assert_eq!(a.midi_of(t).values.get(&cutoff), Some(&127));
    let _ = a.update(Message::Undo);
    assert!(a.midi_of(t).values.is_empty());
    let _ = a.update(Message::Redo);
    assert_eq!(a.midi_of(t).values.get(&cutoff), Some(&127));
    // Unset: kept no more, nothing sent for it.
    a.device_msg(DeviceMsg::Unset(t.0, cutoff.clone()));
    a.device_msg(DeviceMsg::SendAll(t.0));
    assert!(log.take().is_empty());
}

#[test]
fn send_all_sends_every_set_value_14_bit_nrpn_in_order_with_the_null_reset_when_asked() {
    let log = Log::default();
    let (mut a, t) = app(&log, false);
    let (cutoff, detune, wave) = (key(&a, t, "Cutoff"), key(&a, t, "Detune"), key(&a, t, "Wave"));
    bar(&mut a, t, &detune, BarInput::Begin(0.5));
    bar(&mut a, t, &detune, BarInput::End);
    assert_eq!(log.take(), [vec![0xB0, 99, 1], vec![0xB0, 98, 7], vec![0xB0, 6, 64], vec![0xB0, 38, 0]], "8192 at the middle");
    bar(&mut a, t, &cutoff, BarInput::Begin(1.0));
    bar(&mut a, t, &cutoff, BarInput::End);
    // A stepped parameter: travel snaps to its settings (sine, the last).
    bar(&mut a, t, &wave, BarInput::Begin(0.9));
    bar(&mut a, t, &wave, BarInput::End);
    assert_eq!(a.midi_of(t).values.get(&wave), Some(&3));
    let _ = log.take();
    a.device_msg(DeviceMsg::SendAll(t.0));
    let all = log.take();
    assert!(all.contains(&vec![0xB0, 74, 127]) && all.contains(&vec![0xB0, 70, 3]), "{all:?}");
    // The NRPN already selected on the channel: its value only.
    let nrpn: Vec<&Vec<u8>> = all.iter().filter(|m| matches!(m[1], 99 | 98 | 6 | 38)).collect();
    assert_eq!(nrpn, [&vec![0xB0, 6, 64], &vec![0xB0, 38, 0]]);
    // The null reset after each value: selected again every time.
    a.device_msg(DeviceMsg::NrpnNull(t.0));
    a.device_msg(DeviceMsg::SendAll(t.0));
    a.device_msg(DeviceMsg::SendAll(t.0));
    let all = log.take();
    let nrpn: Vec<&[u8]> = all.iter().filter(|m| matches!(m[1], 99 | 98 | 6 | 38)).map(|m| &m[1..]).collect();
    let once: [&[u8]; 6] = [&[99, 1], &[98, 7], &[6, 64], &[38, 0], &[99, 127], &[98, 127]];
    assert_eq!(&nrpn[nrpn.len() - 6..], once, "{nrpn:?}");
    // Through the other address when asked.
    a.device_msg(DeviceMsg::Via(t.0, wave.clone(), Some(Via::Nrpn)));
    bar(&mut a, t, &wave, BarInput::Begin(0.0));
    bar(&mut a, t, &wave, BarInput::End);
    let msgs = log.take();
    assert!(msgs.contains(&vec![0xB0, 99, 2]) && msgs.contains(&vec![0xB0, 98, 3]) && msgs.contains(&vec![0xB0, 6, 0]), "{msgs:?}");
}

#[test]
fn the_device_and_its_values_are_saved_with_the_track_and_kept_when_its_file_is_gone() {
    let log = Log::default();
    let (mut a, t) = app(&log, false);
    let cutoff = key(&a, t, "Cutoff");
    bar(&mut a, t, &cutoff, BarInput::Begin(0.5));
    bar(&mut a, t, &cutoff, BarInput::End);
    a.device_msg(DeviceMsg::Pin(t.0, cutoff.clone()));
    let saved = serde_json::to_string(&a.projects.meta.tracks).unwrap();
    assert!(saved.contains("Box One") && saved.contains(&cutoff) && saved.contains("pinned"), "{saved}");
    let back: std::collections::BTreeMap<String, crate::model::settings::TrackSettings> = serde_json::from_str(&saved).unwrap();
    assert_eq!(back, a.projects.meta.tracks);
    // The file gone: said so, the values kept, nothing sent.
    a.gear.loaded.clear();
    a.gear.index = Some(Arc::new(Index { entries: Vec::new(), dataset: None, user: None }));
    assert!(a.device_missing(t) && a.device_section(t).is_some());
    assert_eq!(a.midi_of(t).values.get(&cutoff), Some(&64));
    let _ = log.take();
    a.device_msg(DeviceMsg::SendAll(t.0));
    assert!(log.take().is_empty());
    // Another device: the old values go (one step, undone with it).
    a.device_msg(DeviceMsg::Choose(t.0, Some(generic_ref())));
    assert!(a.midi_of(t).values.is_empty() && a.device_of(t).is_some());
    let _ = a.update(Message::Undo);
    assert_eq!(a.midi_of(t).device, Some(acme()));
    assert_eq!(a.midi_of(t).values.get(&cutoff), Some(&64));
}

#[test]
fn lanes_and_the_matrix_reach_a_device_parameter_by_its_address() {
    let log = Log::default();
    let (mut a, t) = app(&log, false);
    let target = Target { track: t.0, what: What::Param { slot: Slot::Instrument, param: "cc:74".into() } };
    let offers = a.matrix_offers();
    let o = offers.iter().find(|o| o.target == target).expect("offered");
    assert!(o.label().contains("device") && o.label().contains("cutoff"), "{}", o.label());
    assert!(a.resolve_target(&target).is_ok());
    // A right click on its bar opens the automation menu on it.
    let cutoff = key(&a, t, "Cutoff");
    let press = bar_of(&a, t, &cutoff, BarInput::Begin(0.0));
    assert_eq!(a.control_targets(&press), Some(vec![target.clone()]));
    let spot = crate::ui::knob::Spot { at: iced::Point::new(10.0, 10.0), bounds: iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(80.0, 16.0)) };
    bar(&mut a, t, &cutoff, BarInput::Context(spot));
    assert_eq!(a.movement.menu.as_ref().map(|m| m.targets.clone()), Some(vec![target.clone()]), "its move menu");
    // The lane shows it on its track.
    let _ = a.update(Message::LaneVariance(t.0, "cc:74".into()));
    assert_eq!(a.lane_info().map(|p| p.id), Some("cc:74"));
    // Without "midi out": neither.
    a.midi_msg(MidiMsg::Out(t.0));
    assert!(a.device_lane_params(t).is_empty() && a.resolve_target(&target).is_err());
}

#[test]
fn a_drum_track_sends_its_rows_on_the_devices_drum_notes_when_asked() {
    let log = Log::default();
    let (mut a, t) = app(&log, true);
    assert_eq!(a.device_notes(t), None);
    a.device_msg(DeviceMsg::DeviceNotes(t.0));
    let map = a.studio.drum_map_of(t);
    let notes = a.device_notes(t).unwrap();
    assert_eq!(notes, [(map.note(0), 36), (map.note(1), 38)], "kick and snare, found by name");
}

#[test]
fn the_outbox_sends_each_value_once_and_at_most_every_gap() {
    let mut o = Outbox::default();
    let (c, n) = (DeviceAddr::Cc7(1), DeviceAddr::Nrpn14(0, 1));
    let t0 = Instant::now();
    assert!(o.offer(1, c, 10, t0));
    assert!(!o.offer(1, c, 10, t0), "the same value");
    assert!(!o.offer(1, c, 11, t0 + GAP / 2), "too soon: it waits");
    assert!(!o.offer(1, c, 12, t0 + GAP / 2), "the latest waits");
    assert!(o.offer(1, n, 5, t0), "another parameter has its own gap");
    assert!(o.offer(2, c, 11, t0), "and another track");
    assert!(o.due(t0 + GAP / 2).is_empty());
    assert_eq!(o.due(t0 + GAP), [(1, c, 12)]);
    assert!(o.due(t0 + GAP * 3).is_empty());
    assert!(!o.settle(1, c, 12, t0 + GAP * 3), "let go on what was sent: nothing");
    assert!(o.settle(1, c, 13, t0 + GAP * 3));
    o.forget(1);
    assert!(o.offer(1, c, 13, t0 + GAP * 3), "forgotten: sent again");
}

#[test]
fn a_parameters_usage_reads_as_one_line_for_its_tooltip() {
    use crate::app::device_view::usage_text;
    use crate::device_data::usage;
    assert_eq!(usage_text(&usage::parse("0-63: Off; 64-127: On")).as_deref(), Some("0–63 off; 64–127 on"));
    assert_eq!(usage_text(&[]), None);
}

/// A device bar is a bound control (see `bind`): moved while playing, auto-automate's lane opens
/// under it; a picked loop kept is a row on its address; the drag is one undo step; discarded,
/// its value goes back.
#[test]
fn a_device_bar_moved_while_playing_opens_its_lane_and_a_kept_loop_is_a_row_on_it() {
    use crate::app::autoauto::{AutoMsg, GRACE};
    use crate::ui::scope_lane::LaneInput;
    let later = |a: &mut Tangents, secs: f64| {
        a.auto.skew += std::time::Duration::from_secs_f64(secs);
        let _ = a.update(Message::Tick(Instant::now()));
    };
    let log = Log::default();
    let (mut a, t) = app(&log, false);
    a.auto.available = true;
    let (player, _driver) = soundcraft_playback::Player::driven(a.studio.engine.session_arc());
    crate::app::scoped::Scoped::set_main(&mut a.player, player);
    let (s, e) = a.studio.loop_range();
    a.player.play(s, None, Some(soundcraft_time::Range::new(s, e)));
    a.studio.reset_history();
    let cutoff = key(&a, t, "Cutoff");
    let target = Target { track: t.0, what: What::Param { slot: Slot::Instrument, param: "cc:74".into() } };
    let gesture = |a: &mut Tangents| {
        bar(a, t, &cutoff, BarInput::Begin(0.2));
        later(a, 0.5);
        bar(a, t, &cutoff, BarInput::Move(0.8));
        later(a, 0.5);
        bar(a, t, &cutoff, BarInput::End);
        later(a, GRACE.as_secs_f64() + 0.05);
    };
    gesture(&mut a);
    let l = a.auto.lane.as_ref().expect("the lane open");
    assert!(l.row.key.contains(&format!("device t{} {cutoff}", t.0)), "under its bar: {:?}", l.row);
    assert_eq!(l.targets, vec![target.clone()]);
    assert_eq!(a.studio.engine.undo_history().len(), 1, "the drag one step");
    let _ = a.update(Message::Auto(AutoMsg::Lane(LaneInput::Pick { a: 0.0, b: 1.0, bars: false })));
    later(&mut a, 0.1);
    let _ = a.update(Message::Auto(AutoMsg::Keep));
    let rows = &a.projects.meta.matrix.rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].targets[0].target, target);
    assert!(a.midi_of(t).values.is_empty(), "the hand's value taken back: unset again");
    // Discarded: back where it was.
    let _ = a.update(Message::Undo);
    later(&mut a, 1.0);
    gesture(&mut a);
    let _ = a.update(Message::Auto(AutoMsg::Lane(LaneInput::Pick { a: 0.0, b: 1.0, bars: false })));
    later(&mut a, 0.1);
    let _ = a.update(Message::Auto(AutoMsg::Discard));
    assert!(a.midi_of(t).values.is_empty() && a.projects.meta.matrix.rows.is_empty());
}
