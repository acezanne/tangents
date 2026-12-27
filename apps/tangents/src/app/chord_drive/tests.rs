use super::*;
use crate::app::Message;
use crate::app::chords::ChordMsg;
use crate::app::context::CtxMsg;
use crate::app::roll::tests_support::auto_app as app;
use crate::app::sections::SectionMsg;
use crate::controls::{Control, MidiWhat};
use crate::model::chords::{Kind, Pick, Timing};
use crate::model::matrix::{Target, zone_middle};
use crate::model::notes::NoteKey;
use crate::model::sections::{Section, Sounding, Step};
use crate::model::shapes::{Anchor, Pt, Shape};
use soundcraft_engine::model::TrackId;
use std::time::Instant;

/// The free clock's sample at song beat 0 (made up).
const F0: i64 = 1_000_000;
const CC: Control = Control::Midi { port: None, channel: None, what: MidiWhat::Cc { n: 1 } };

struct Rig {
    a: Tangents,
    lead: TrackId,
    beat: f64,
}

/// An app in C major, four bars, the synth playing C E G, shown playing on a made-up clock.
fn rig() -> Rig {
    let mut a = app();
    let lead = a.studio.synth;
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    let r = a.studio.action("bars", |s, k| s.set_bars(k, 4));
    a.report(r);
    a.studio
        .action("notes", |s, k| {
            for pitch in [60, 64, 67] {
                s.add_note(k, &NoteKey { pitch, start: 0, length: 480 })?;
            }
            Ok(())
        })
        .unwrap();
    let _ = a.update(Message::Tick(Instant::now()));
    let mut r = Rig { a, lead, beat: 0.0 };
    r.at(0.0);
    r
}

impl Rig {
    fn spb(&self) -> f64 {
        self.a.samples_per_beat()
    }

    /// The made-up clock at song beat `b`; a tick of the selectors and the parts.
    fn at(&mut self, b: f64) {
        self.beat = b;
        let free = F0 + (b * self.spb()).round() as i64;
        let len = self.a.loop_beats();
        let pos = self.a.studio.samples_at((b.rem_euclid(len) * soundcraft_time::TICKS_PER_QUARTER as f64).round() as i64);
        self.a.sections.fake = Some(free);
        self.a.roll_rec.test_position = Some(pos);
        self.a.chords.maps.land(self.lead, Some(free));
        self.a.drive_tick();
        self.a.sections_tick();
    }

    /// E4 as the synth plays it for a note starting at song beat `b`: 64 as written (and under
    /// I), 62 under V, 65 under IV.
    fn e4_at(&self, b: f64) -> u8 {
        self.a.chords.maps.map(self.lead, 64, true, Some(F0 + (b * self.spb()).round() as i64))
    }

    /// A controller row (a MIDI CC) on `what`, the full range: its id.
    fn controller_on(&mut self, what: What) -> u64 {
        let mut id = None;
        self.a.edit_matrix("row", |m| id = m.add_row(Source::Control { control: CC }, vec![Target { track: 0, what }]));
        id.unwrap()
    }

    /// The controller sent to `v` (0 … 1), then a tick.
    fn cc(&mut self, v: f32) {
        self.a.ctl.controls.hub.set(CC, v);
        self.a.ctl.controls.step(0.0, None);
        let b = self.beat;
        self.at(b);
    }

    fn degree(&self) -> Option<usize> {
        self.a.projects.meta.chords.pick.as_ref().map(|p| p.degree)
    }
}

fn chord(d: usize) -> Sounding {
    Sounding { pick: Some(Pick { degree: d, kind: Kind::Triad, mode: None, abs: None }), root: 0, mode: "major".into(), own: None }
}

#[test]
fn the_matrix_offers_the_chord_and_the_part_as_selectors() {
    let r = rig();
    let offers = r.a.matrix_offers();
    for what in [What::Chord, What::Part] {
        let o = offers.iter().find(|o| o.target.what == what).expect("offered");
        assert_eq!(o.kind, crate::app::matrix::Kind::Chords);
        assert!(o.label().starts_with("chords · "), "{}", o.label());
        assert_eq!(r.a.target_status(&o.target), None, "always there");
        assert!(r.a.resolve_target(&o.target).is_err(), "the engine never sees it");
    }
    // Off and the seven chords of c major, named as the chord row names them.
    assert_eq!(r.a.selector_options(&What::Chord), 8);
    let t = Target { track: 0, what: What::Chord };
    assert_eq!(r.a.target_text(&t, 0.0), "off");
    assert_eq!(r.a.target_text(&t, zone_middle(5, 8)), "V");
    assert_eq!(r.a.target_text(&t, 1.0), "vii°");
    assert_eq!(r.a.selector_options(&What::Part), 1, "no parts: off alone");
}

#[test]
fn a_controller_chooses_chords_in_zones_on_the_fields_timing_without_a_lane() {
    let mut r = rig();
    assert!(r.a.auto_on(), "a hand's chord would open the lane");
    let _ = r.controller_on(What::Chord);
    r.at(1.0);
    // Where it rests is not a choice.
    r.cc(0.0);
    assert_eq!(r.degree(), None);
    // To V's zone on beat 1: the field's timing (next bar) brings it in on beat 4.
    r.cc(zone_middle(5, 8));
    assert_eq!(r.degree(), Some(4));
    assert!(r.a.sections.take.is_none(), "no lane opened");
    assert_eq!(r.e4_at(3.5), 64, "not yet");
    assert_eq!(r.e4_at(4.0), 62, "V from the bar");
    // Resting on the edge to vi, wobbling: V stays.
    for v in [0.749, 0.752, 0.748, 0.753] {
        r.cc(v);
        assert_eq!(r.degree(), Some(4), "at {v}");
    }
    // Well into IV's zone (from 5.0, timing now): at once.
    let mut field = r.a.projects.meta.chords.clone();
    field.timing = Timing::Now;
    r.a.projects.set_chords(field);
    r.at(5.0);
    r.cc(zone_middle(4, 8));
    assert_eq!(r.degree(), Some(3));
    assert_eq!(r.e4_at(5.0), 65, "IV now");
    // Down to off.
    r.cc(0.02);
    assert_eq!(r.degree(), None);
    assert!(r.a.sections.take.is_none());
}

#[test]
fn a_take_already_recording_records_the_controllers_chords() {
    let mut r = rig();
    let _ = r.controller_on(What::Chord);
    r.cc(0.0);
    r.at(1.0);
    // A click on I begins the take (in on beat 4).
    let _ = r.a.update(Message::Chords(ChordMsg::Pick(Some((0, Kind::Triad)))));
    assert!(r.a.sections.take.is_some());
    r.at(6.0);
    // The controller to V on beat 6: in on beat 8, recorded there.
    r.cc(zone_middle(5, 8));
    let steps: Vec<(f64, Option<usize>)> =
        r.a.sections.take.as_ref().unwrap().steps.iter().map(|s| ((s.at * 100.0).round() / 100.0, s.sound.pick.as_ref().map(|p| p.degree))).collect();
    assert_eq!(steps, vec![(0.0, None), (3.0, Some(0)), (7.0, Some(4))]);
}

#[test]
fn a_controller_plays_parts_and_off_stops_them_without_starting_the_transport() {
    let mut r = rig();
    let a = Section { id: 1, name: "A".into(), beats: 4.0, steps: vec![Step { at: 0.0, sound: chord(0) }] };
    let b = Section { id: 2, name: "B".into(), beats: 4.0, steps: vec![Step { at: 0.0, sound: chord(4) }] };
    r.a.projects.set_sections(vec![a, b]);
    let _ = r.controller_on(What::Part);
    assert_eq!(r.a.selector_options(&What::Part), 3);
    r.cc(0.0);
    r.at(1.0);
    r.cc(0.9);
    assert_eq!(r.a.part_playing(), Some(2), "B, coming on the bar");
    r.at(4.0);
    assert_eq!(r.e4_at(4.0), 62, "B's V");
    r.cc(0.5);
    assert_eq!(r.a.part_playing(), Some(1));
    r.cc(0.1);
    assert_eq!(r.a.part_playing(), None, "off: stopped");
    assert!(r.a.sections.take.is_none());
    // Stopped (no made-up clock): a part comes in at once, the transport stays stopped.
    r.a.sections.fake = None;
    r.cc(0.9);
    assert_eq!(r.a.part_playing(), Some(2));
    assert!(!r.a.player.is_playing());
}

#[test]
fn a_curve_chooses_the_chord_as_the_song_plays() {
    let mut r = rig();
    let mut row = None;
    r.a.edit_matrix("curve", |m| {
        let id = m.add_curve();
        m.curve_mut(id).unwrap().strokes = vec![Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(1.0, 1.0))])];
        row = m.add_row(Source::Curve { id }, vec![Target { track: 0, what: What::Chord }]);
    });
    assert!(row.is_some());
    let mut field = r.a.projects.meta.chords.clone();
    field.timing = Timing::Now;
    r.a.projects.set_chords(field);
    // Stopped: nothing.
    r.a.drive_tick();
    assert_eq!(r.degree(), None);
    // Shown playing three quarters through: the rising curve is in the seventh zone (vi).
    let ticks = r.a.studio.total_ticks() * 3 / 4 + 10;
    r.a.shot_play = Some(ticks);
    let pos = r.a.studio.samples_at(ticks);
    r.a.rec.fake_clock = Some((pos, 0));
    r.a.drive_tick();
    assert_eq!(r.degree(), Some(5));
    assert!(r.a.sections.take.is_none());
}

#[test]
fn a_chord_or_part_block_clicked_in_pick_mode_connects_the_shape_to_the_selector() {
    let mut r = rig();
    let _ = r.a.update(Message::SetEditor(crate::state::Editor::Canvas));
    r.a.edit_shapes("setup", vec![Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 1.0)), Anchor::corner(Pt::new(4.0, 5.0))])]);
    let _ = r.a.update(Message::Ctx(CtxMsg::AddTarget(0)));
    assert_eq!(r.a.ctx.picking, Some(0));
    let _ = r.a.update(Message::Chords(ChordMsg::Pick(Some((4, Kind::Triad)))));
    assert_eq!(r.degree(), None, "connected, not chosen");
    assert!(r.a.sections.take.is_none());
    let row = r.a.projects.meta.matrix.rows.last().unwrap();
    assert_eq!(row.targets[0].target, Target { track: 0, what: What::Chord });
    assert!(r.a.ctx.picking.is_none() && !r.a.swallow_pending(), "nothing left waiting for a release");
    // And a part's block.
    r.a.projects.set_sections(vec![Section { id: 1, name: "A".into(), beats: 4.0, steps: vec![Step { at: 0.0, sound: chord(0) }] }]);
    let _ = r.a.update(Message::Ctx(CtxMsg::AddTarget(0)));
    let _ = r.a.update(Message::Section(SectionMsg::Play(1)));
    assert_eq!(r.a.part_playing(), None, "connected, not played");
    let row = r.a.projects.meta.matrix.rows.last().unwrap();
    assert_eq!(row.targets[0].target, Target { track: 0, what: What::Part });
    // Saved and read back with the project's file.
    let text = serde_json::to_string(&r.a.projects.meta).unwrap();
    let back: crate::model::project::ProjectFile = serde_json::from_str(&text).unwrap();
    assert_eq!(back.matrix, r.a.projects.meta.matrix);
}
