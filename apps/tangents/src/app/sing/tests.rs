use super::*;
use crate::app::roll::tests_support::app;
use crate::app::roll_record::RollRecMsg;
use crate::extract::melody::tests::synth;
use crate::state::Editor;
use crate::ui::canvas::CanvasInput;
use soundcraft_playback::record::Recorder;

const RATE: u32 = 48_000;

/// An app whose worker its ticks step, two bars, hearing a detached input.
struct Rig {
    a: Tangents,
    x: Vec<f32>,
    /// Frames fed.
    at: usize,
}

fn rig(x: Vec<f32>) -> Rig {
    let mut a = app();
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    a.sing.inline = true;
    a.use_recorder(Recorder::detached(RATE, 1));
    a.rec.fake_clock = Some((0, 0));
    Rig { a, x, at: 0 }
}

fn canvas(x: Vec<f32>) -> Rig {
    let mut r = rig(x);
    let _ = r.a.update(Message::SetEditor(Editor::Canvas));
    let _ = r.a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    r.a.studio.reset_history();
    r.a.shot_play = Some(0);
    let _ = r.a.update(Message::Tick(Instant::now()));
    let _ = r.a.update(Message::Sing(SingMsg::Canvas));
    assert!(r.a.sing.listening());
    r
}

impl Rig {
    /// The ticks that go by in `s` seconds.
    fn ticks(&self, s: f64) -> i64 {
        (s * self.a.studio.bpm() / 60.0 * soundcraft_time::TICKS_PER_QUARTER as f64).round() as i64
    }

    /// Plays on to `s` seconds, the input coming in meanwhile, `tick` after each 20 ms.
    fn to(&mut self, s: f64, tick: impl Fn(&mut Tangents, i64)) {
        while (self.at as f64) < s * f64::from(RATE) {
            let to = self.at + RATE as usize / 50;
            let data: Vec<f32> = (self.at..to).map(|i| self.x.get(i).copied().unwrap_or(0.0)).collect();
            self.a.rec.recorder.as_ref().unwrap().feed(&data, ns_of(self.at));
            self.at = to;
            self.a.rec.fake_clock = Some((0, ns_of(to)));
            let now = self.ticks(to as f64 / f64::from(RATE));
            tick(&mut self.a, now);
        }
    }

    fn sing_to(&mut self, s: f64) {
        self.to(s, |a, now| {
            a.shot_play = Some(now % a.studio.total_ticks());
            let _ = a.update(Message::Tick(Instant::now()));
        });
    }

    fn sung(&self) -> &[Played] {
        &self.a.mplay.round.sung
    }
}

fn ns_of(frame: usize) -> u64 {
    (frame as f64 * 1e9 / f64::from(RATE)) as u64
}

fn sounding(a: &Tangents) -> Vec<u8> {
    let port = a.audition.port();
    a.audition.held().pitches(|p, _| p == port)
}

#[test]
fn a_note_sung_sounds_at_once_and_is_the_rounds_where_it_was_sung() {
    // (c minor's c and eb.)
    let mut r = canvas(synth(&[(0.5, 0.4, 60.0, 0.5), (1.0, 0.3, 63.0, 0.5)], 2.0, RATE, true));
    r.sing_to(0.4);
    assert!(sounding(&r.a).is_empty() && r.sung().is_empty());
    r.sing_to(0.6);
    assert_eq!(sounding(&r.a), [60]);
    assert!(r.sung().len() == 1 && r.sung()[0].to.is_none(), "{:?}", r.sung());
    r.sing_to(1.8);
    assert!(sounding(&r.a).is_empty());
    let near = |a: i64, s: f64| (a - r.ticks(s)).abs() < r.ticks(0.04);
    let n = r.sung();
    assert_eq!(n.iter().map(|n| n.pitch).collect::<Vec<_>>(), [60, 63]);
    let d = crate::extract::degree_of(&r.a.inst_scale(r.a.studio.active), 63);
    assert!(r.a.canvas_view().showing(d, d, r.a.view.roll_size.height).is_none(), "scrolled to");
    assert!(near(n[0].from, 0.5) && near(n[0].to.unwrap(), 0.9) && near(n[1].from, 1.0), "{n:?}");
}

#[test]
fn tab_keeps_the_line_and_what_follows_is_a_new_one() {
    let mut r = canvas(synth(&[(0.3, 0.4, 60.0, 0.5), (1.5, 0.3, 67.0, 0.5)], 2.5, RATE, true));
    r.sing_to(1.0);
    let before = r.a.canvas.shapes.len();
    let _ = r.a.update(Message::AutoTab);
    assert!(r.a.canvas.shapes.len() > before, "kept");
    assert!(r.sung().is_empty());
    r.sing_to(2.2);
    assert_eq!(r.sung().iter().map(|n| n.pitch).collect::<Vec<_>>(), [67], "the kept note is not drawn again");
}

/// Each round has its own notes, a note held over the loop's turn ends with its round; stopping
/// to listen leaves the ghost.
#[test]
fn the_loop_going_round_begins_a_new_line() {
    let lap = {
        let r = rig(Vec::new());
        r.a.studio.total_ticks() as f64 / r.ticks(1.0) as f64
    };
    let mut r = canvas(synth(&[(lap - 0.5, 0.8, 60.0, 0.5), (lap + 0.8, 0.3, 63.0, 0.5)], lap + 1.5, RATE, true));
    r.sing_to(lap + 1.4);
    let total = r.a.studio.total_ticks();
    let kept = &r.a.mplay.kept.last().expect("the first round").sung;
    assert!(kept.len() == 1 && kept[0].to == Some(total), "{kept:?}");
    assert_eq!(r.sung().iter().map(|n| n.pitch).collect::<Vec<_>>(), [63]);
    let _ = r.a.update(Message::Sing(SingMsg::Canvas));
    assert!(!r.a.sing.listening() && r.sung().len() == 1);
}

#[test]
fn another_editor_stops_the_listening_and_its_note() {
    let mut r = canvas(synth(&[(0.2, 2.0, 60.0, 0.5)], 2.5, RATE, true));
    r.sing_to(0.6);
    assert!(!sounding(&r.a).is_empty());
    let _ = r.a.update(Message::SetEditor(Editor::Roll));
    assert!(!r.a.sing.listening() && sounding(&r.a).is_empty());
}

#[test]
fn a_piano_roll_take_is_the_notes_heard() {
    let mut r = rig(synth(&[(0.5, 0.4, 60.0, 0.5), (1.1, 0.5, 64.0, 0.5)], 3.0, RATE, true));
    let _ = r.a.update(Message::AddRollTrack);
    let t = r.a.studio.roll_tracks().last().unwrap().track;
    r.a.set_midi_rec(t, |m| m.audio = true);
    r.a.roll_rec.test_position = Some(0);
    let _ = r.a.update(Message::RollRec(RollRecMsg::Toggle(t.0)));
    assert!(r.a.roll_rec.take.is_some() && r.a.sing.listening(), "{:?}", r.a.roll_rec.note);
    r.to(2.5, |a, now| {
        a.roll_rec.test_position = Some(a.studio.samples_at(now));
        a.sing_follow();
        a.roll_rec_tick();
    });
    r.a.roll_rec.test_events = Some(Vec::new());
    assert!(r.a.rec_space(), "space stops it");
    r.a.roll_rec_tick();
    assert!(!r.a.sing.listening());
    let played = &r.a.rec.lane.as_ref().unwrap().played;
    assert_eq!(played.iter().map(|n| n.0.pitch).collect::<Vec<_>>(), [60, 64]);
    assert!((played[0].0.start - r.ticks(0.5)).abs() < r.ticks(0.04) && (played[1].0.length - r.ticks(0.5)).abs() < r.ticks(0.06), "{played:?}");
}

/// Choosing a MIDI input while the audio input is recorded starts the take again from it.
#[test]
fn another_input_takes_the_take_over() {
    let mut r = rig(Vec::new());
    let _ = r.a.update(Message::AddRollTrack);
    let t = r.a.studio.roll_tracks().last().unwrap().track;
    r.a.roll_rec.test_position = Some(0);
    let _ = r.a.update(Message::RollRec(RollRecMsg::Toggle(t.0)));
    let plain = r.a.roll_helper_h(t);
    assert!(!r.a.sing.listening());
    let _ = r.a.update(Message::Sing(SingMsg::Input(t.0, true)));
    assert!(r.a.sing.listening() && r.a.roll_rec.take.is_some() && r.a.roll_helper_h(t) > plain);
    let _ = r.a.update(Message::OnRoll(t.0, crate::app::roll_tracks::RollMsg::Input(None)));
    assert!(!r.a.sing.listening() && r.a.roll_rec.take.is_some());
}

/// Off, the line is drawn and not heard; switched off while a note sounds, that one ends.
#[test]
fn live_notes_off_are_drawn_and_not_heard() {
    let mut r = canvas(synth(&[(0.3, 0.6, 60.0, 0.5), (1.1, 0.4, 63.0, 0.5)], 2.0, RATE, true));
    let t = r.a.studio.instruments()[r.a.studio.active].track.0;
    r.sing_to(0.6);
    assert_eq!(sounding(&r.a), [60]);
    let _ = r.a.update(Message::Sing(SingMsg::Hear(t, false)));
    assert!(sounding(&r.a).is_empty());
    r.sing_to(1.3);
    assert!(sounding(&r.a).is_empty());
    assert_eq!(r.sung().iter().map(|n| n.pitch).collect::<Vec<_>>(), [60, 63]);
}

/// The canvas' quantize: on the grid to begin with, a grid of its own, or off, where it was sung.
#[test]
fn what_is_kept_is_on_the_grid_chosen_or_on_none() {
    use crate::model::settings::Quant;
    for (q, step) in [(Quant::Grid, 240), (Quant::Quarter, 960), (Quant::Off, 1)] {
        let mut r = canvas(synth(&[(0.57, 0.5, 60.0, 0.5)], 1.6, RATE, true));
        let t = r.a.studio.instruments()[r.a.studio.active].track;
        r.a.set_midi_rec(t, |m| m.sing.quantize = q);
        r.sing_to(1.5);
        let sung = r.sung()[0];
        let _ = r.a.update(Message::AutoTab);
        let got: Vec<_> = r.a.studio.rendered().into_iter().map(|n| n.key).collect();
        assert_eq!(got.len(), 1, "{q:?}: {got:?}");
        assert_eq!(got[0].start % step, 0, "{q:?}");
        if q == Quant::Off {
            assert_eq!((got[0].start, got[0].start + got[0].length), (sung.from, sung.to.unwrap()));
        }
    }
}
