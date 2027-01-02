use super::*;
use crate::app::chords::ChordMsg;
use crate::app::roll::tests_support::auto_app as app;
use crate::model::chords::{Kind, Pick};
use crate::model::notes::NoteKey;
use soundcraft_engine::model::TrackId;

mod auto;
mod left_off;
mod on_the_sample;

/// The free clock's sample at song beat 0 of the first pass (made up).
const F0: i64 = 1_000_000;

struct Rig {
    a: Tangents,
    lead: TrackId,
    /// Song beats counted straight on, as the made-up clock is.
    beat: f64,
}

/// An app in C major, `bars` bars long, the synth playing C E G on beat 1, the song shown
/// playing from its start on a made-up clock.
fn rig(bars: i64) -> Rig {
    rig_on(app(), bars)
}

/// So, on app `a`.
fn rig_on(mut a: Tangents, bars: i64) -> Rig {
    let lead = a.studio.synth;
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    let r = a.studio.action("bars", |s, k| s.set_bars(k, bars));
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
    // These tests are about when changes come in: jumped to (the lead-in's own are below).
    let mut field = a.projects.meta.chords.clone();
    field.lead = chords::LeadIn::Off;
    a.projects.set_chords(field);
    let mut r = Rig { a, lead, beat: 0.0 };
    r.at(0.0);
    r
}

impl Rig {
    fn spb(&self) -> f64 {
        self.a.samples_per_beat()
    }

    /// The made-up clock at song beat `b` (counted straight on): the timeline wraps, the free
    /// clock does not; the player lands what came in by then; a tick.
    fn at(&mut self, b: f64) {
        self.beat = b;
        let free = F0 + (b * self.spb()).round() as i64;
        let len = self.a.loop_beats();
        let pos = self.a.studio.samples_at((b.rem_euclid(len) * soundcraft_time::TICKS_PER_QUARTER as f64).round() as i64);
        self.a.sections.fake = Some(free);
        self.a.roll_rec.test_position = Some(pos);
        self.a.chords.maps.land(self.lead, Some(free));
        self.a.sections_tick();
    }

    /// Steps of `dt` beats up to song beat `to`.
    fn run(&mut self, to: f64) {
        while self.beat + 0.05 < to {
            let b = (self.beat + 0.05).min(to);
            self.at(b);
        }
        self.at(to);
    }

    /// What the synth's C4 sounds at for a note starting at song beat `b`.
    fn c4_at(&self, b: f64) -> u8 {
        self.a.chords.maps.map(self.lead, 60, true, Some(F0 + (b * self.spb()).round() as i64))
    }

    /// The same for E4: 64 under I, 62 under V, 65 under IV.
    fn e4_at(&self, b: f64) -> u8 {
        self.a.chords.maps.map(self.lead, 64, true, Some(F0 + (b * self.spb()).round() as i64))
    }

    fn pick(&mut self, degree: Option<usize>) {
        let _ = self.a.update(Message::Chords(ChordMsg::Pick(degree.map(|d| (d, Kind::Triad)))));
    }

    fn take(&self) -> &ChordTake {
        self.a.sections.take.as_ref().expect("a take")
    }

    fn degrees(steps: &[Step]) -> Vec<(f64, Option<usize>, u8)> {
        steps.iter().map(|s| ((s.at * 100.0).round() / 100.0, s.sound.pick.as_ref().map(|p| p.degree), s.sound.root)).collect()
    }

    fn section(&self, i: usize) -> &Section {
        &self.a.projects.meta.sections[i]
    }

    fn undo_len(&self) -> usize {
        self.a.studio.engine.undo_history().len()
    }
}

fn sound(d: Option<usize>, root: u8) -> Sounding {
    Sounding { pick: d.map(|degree| Pick { degree, kind: Kind::Triad, mode: None, abs: None }), root, mode: "major".into(), own: None }
}

#[test]
fn a_take_records_each_chord_where_it_comes_in_and_the_modulations() {
    let mut r = rig(8);
    r.run(1.0);
    // V chosen on beat 2: it comes in on the next bar line (song beat 4), and the take begins.
    r.pick(Some(4));
    let t = r.take();
    assert_eq!(t.stage, Stage::Capturing);
    assert!((t.cap.origin - 1.0).abs() < 1e-6);
    assert_eq!(Rig::degrees(&t.steps), vec![(0.0, None, 0), (3.0, Some(4), 0)]);
    assert_eq!(r.c4_at(3.5), 60, "off until the bar");
    assert_eq!(r.c4_at(4.0), 59, "V from the bar: C snaps to B");
    // I chosen in the second bar (beat 6): in at beat 8; then a change of mind before it came
    // in: IV, in at beat 8 instead.
    r.run(6.0);
    r.pick(Some(0));
    r.run(6.5);
    r.pick(Some(3));
    // A modulation to d major at beat 9 (heard at once).
    r.run(9.0);
    let _ = r.a.update(Message::SetRoot(2));
    r.run(13.2);
    assert_eq!(Rig::degrees(&r.take().steps), vec![(0.0, None, 0), (3.0, Some(4), 0), (7.0, Some(3), 0), (8.0, Some(3), 2)]);
    // Space stops it: whole bars from the first chord's bar to the bar line nearest the stop
    // (song beats 4 … 12), heard at once.
    assert!(r.a.sections_space());
    let t = r.take();
    assert_eq!(t.stage, Stage::Picking);
    assert_eq!(t.region, Some(Region { from: 3.0, to: 11.0, unit: 4.0 }));
    assert!(r.a.sections.play.as_ref().is_some_and(|p| p.preview));
    // Song beat 13.2 is 1.2 beats into the pick's second cycle: V in c major, over the project's
    // d major now (a modulation back for the instruments).
    assert_eq!(r.a.sections.sounding, Some(sound(Some(4), 0)));
    assert_eq!(r.c4_at(13.2), 59);
}

#[test]
fn a_take_starts_the_transport_and_its_chord_at_once_when_stopped() {
    let mut r = rig(4);
    r.a.sections.fake = None;
    r.pick(Some(4));
    assert!(r.a.player.is_playing() || r.a.sections.take.is_some(), "the transport started");
    let t = r.take();
    assert_eq!(Rig::degrees(&t.steps), vec![(0.0, Some(4), 0)], "in at once: the chord from the start");
    assert_eq!(t.first, Some(0.0));
    r.a.player.stop();
    // Off by hand starts nothing.
    let mut r = rig(4);
    r.pick(None);
    assert!(r.a.sections.take.is_none());
    // Auto-automate off: no take.
    let mut r = rig(4);
    r.a.look.prefs.auto_automate_off = true;
    r.pick(Some(1));
    assert!(r.a.sections.take.is_none());
    // Nor where the app does not have it, on or not.
    let mut r = rig(4);
    r.a.auto.available = false;
    r.pick(Some(1));
    assert!(!r.a.look.prefs.auto_automate_off && r.a.sections.take.is_none());
}

/// A take begun on song beat 3: I (in on beat 4) then V (in on beat 8), stopped just after
/// beat 12: song bars 2 and 3 picked (capture beats 1 … 9) and heard.
fn two_bar_take(r: &mut Rig) {
    r.run(3.0);
    r.pick(Some(0));
    r.run(7.0);
    r.pick(Some(4));
    r.run(12.05);
    assert!(r.a.sections_space());
}

#[test]
fn keeping_makes_parts_a_then_b_one_undo_step_each_and_they_rename_and_delete() {
    let mut r = rig(4);
    let undo = r.undo_len();
    two_bar_take(&mut r);
    assert_eq!(r.take().region, Some(Region { from: 1.0, to: 9.0, unit: 4.0 }));
    assert!(r.a.sections_enter());
    assert!(r.a.sections.take.is_none());
    assert_eq!(r.a.projects.meta.sections.len(), 1);
    let a = r.section(0).clone();
    assert_eq!((a.name.as_str(), a.beats), ("A", 8.0));
    assert_eq!(a.steps, vec![Step { at: 0.0, sound: sound(Some(0), 0) }, Step { at: 4.0, sound: sound(Some(4), 0) }]);
    assert_eq!(r.undo_len(), undo + 1);
    // It plays on as part A; the field is off in the file.
    assert_eq!(r.a.part_playing(), Some(a.id));
    assert_eq!(r.a.projects.meta.chords.pick, None);
    // A second take: part B.
    r.pick(Some(3));
    r.run(13.0);
    let _ = r.a.update(Message::Section(SectionMsg::Stop));
    let _ = r.a.update(Message::Section(SectionMsg::Keep));
    assert_eq!(r.a.projects.meta.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["A", "B"]);
    assert_eq!(r.undo_len(), undo + 2);
    let b = r.section(1).id;
    // Rename B (typed, kept short), then delete A; undo brings A back, then the old name.
    let _ = r.a.update(Message::Section(SectionMsg::Rename(b)));
    let _ = r.a.update(Message::Section(SectionMsg::Name("chorus!!".into())));
    let _ = r.a.update(Message::Section(SectionMsg::NameDone));
    assert_eq!(r.section(1).name, "chorus");
    let _ = r.a.update(Message::Section(SectionMsg::Delete(a.id)));
    assert_eq!(r.a.projects.meta.sections.len(), 1);
    let _ = r.a.update(Message::Undo);
    assert_eq!(r.a.projects.meta.sections.len(), 2);
    let _ = r.a.update(Message::Undo);
    assert_eq!(r.section(1).name, "B");
    let _ = r.a.update(Message::Redo);
    assert_eq!(r.section(1).name, "chorus");
    // ✕ on a take throws it away: no part, the chord as last chosen.
    r.pick(Some(5));
    r.run(r.beat + 2.0);
    let _ = r.a.update(Message::Section(SectionMsg::Discard));
    assert!(r.a.sections.take.is_none() && r.a.sections.play.is_none());
    assert_eq!(r.a.projects.meta.sections.len(), 2);
    assert_eq!(r.a.projects.meta.chords.pick.as_ref().map(|p| p.degree), Some(5));
}

#[test]
fn a_part_loops_on_its_own_length_across_the_arrangements_wraps() {
    // A one-bar arrangement; part A is I then V, a bar each.
    let mut r = rig(1);
    two_bar_take(&mut r);
    assert!(r.a.sections_enter());
    let _ = r.a.update(Message::Section(SectionMsg::Cancel));
    assert_eq!(r.a.part_playing(), None);
    r.run(13.0);
    let id = r.section(0).id;
    // Clicked on beat 13 (the fourth pass): it comes in at the next bar line, 16.
    let _ = r.a.update(Message::Section(SectionMsg::Play(id)));
    let p = r.a.sections.play.as_ref().unwrap();
    assert!(p.next.as_ref().is_some_and(|n| (n.0 - p.beat - 3.0).abs() < 1e-6), "in three beats");
    assert_eq!(r.e4_at(15.0), 62, "the stopped part's V rings until its off comes in, on 16");
    // Through the wraps the instruments hear I for a bar, V for a bar, I …, the change told
    // ahead of the bar line and in on it.
    for (b, want) in [(16.0, 64), (18.0, 64), (20.0, 62), (23.5, 62), (24.0, 64), (28.0, 62), (32.0, 64)] {
        r.run(b - 0.02);
        assert_eq!(r.e4_at(b), want, "told ahead for song beat {b}");
        r.run(b);
        assert_eq!(r.e4_at(b), want, "at song beat {b}, landed");
        // What a bounce would play now: the chord in force.
        let bounced = r.a.studio.chord_maps.iter().find(|m| m.0 == r.lead).map_or(64, |m| m.1.maps.strong[64]);
        assert_eq!(bounced, want, "bounced at {b}");
    }
    // The part's block shows it playing; the field shows the chord sounding.
    assert_eq!(r.a.part_playing(), Some(id));
    assert_eq!(r.a.sounding_pick().map(|p| p.degree), Some(0));
}

#[test]
fn another_part_comes_in_on_the_next_bar_and_cancel_turns_the_chords_off() {
    let mut r = rig(4);
    two_bar_take(&mut r);
    assert!(r.a.sections_enter());
    // Part B: IV for a bar (chosen on 13, in on 16, stopped on 20).
    r.run(13.0);
    r.pick(Some(3));
    r.run(20.05);
    assert!(r.a.sections_space());
    let _ = r.a.update(Message::Section(SectionMsg::Keep));
    let (a, b) = (r.section(0).id, r.section(1).id);
    assert_eq!(r.section(1).steps.len(), 1);
    // A clicked on 21: in on 24 (I, then V on 28); B clicked on 29: in on 32.
    r.run(21.0);
    let _ = r.a.update(Message::Section(SectionMsg::Play(a)));
    r.run(24.0);
    assert_eq!(r.e4_at(24.0), 64, "A's I");
    r.run(29.0);
    assert_eq!(r.e4_at(29.0), 62, "A's V");
    let _ = r.a.update(Message::Section(SectionMsg::Play(b)));
    assert_eq!(r.a.part_playing(), Some(b), "coming");
    r.run(31.9);
    assert_eq!(r.e4_at(31.9), 62, "A's V until the bar line");
    r.run(32.0);
    assert_eq!(r.e4_at(32.0), 65, "B's IV");
    assert_eq!(r.a.sounding_pick().map(|p| p.degree), Some(3));
    // Cancel: chords off at the next bar, the field off, nothing playing.
    r.run(33.0);
    let _ = r.a.update(Message::Section(SectionMsg::Cancel));
    assert!(r.a.sections.play.is_none() && r.a.sections.sounding.is_none());
    assert_eq!(r.a.projects.meta.chords.pick, None);
    assert_eq!(r.a.sounding_pick(), None);
    assert_eq!(r.e4_at(35.0), 65, "IV until the bar");
    r.run(36.0);
    assert_eq!(r.e4_at(36.0), 64, "as written");
}

#[test]
fn a_chord_by_hand_stops_the_part_and_starts_a_take() {
    let mut r = rig(4);
    two_bar_take(&mut r);
    assert!(r.a.sections_enter());
    assert!(r.a.part_playing().is_some());
    r.run(13.0);
    r.pick(Some(5));
    assert_eq!(r.a.part_playing(), None);
    let t = r.take();
    assert_eq!(t.stage, Stage::Capturing);
    // The take begins with what the part sounded (I on beat 13), vi coming in on 16.
    assert_eq!(Rig::degrees(&t.steps), vec![(0.0, Some(0), 0), (3.0, Some(5), 0)]);
}

#[test]
fn a_part_that_modulates_moves_the_instruments_into_its_key() {
    let mut r = rig(4);
    // I in c major (chosen on 3, in on 4), then I in d major (a modulation on 8), a bar each.
    r.run(3.0);
    r.pick(Some(0));
    r.run(8.0);
    let _ = r.a.update(Message::SetRoot(2));
    r.run(12.05);
    assert!(r.a.sections_space());
    assert!(r.a.sections_enter());
    assert_eq!(r.section(0).steps.iter().map(|s| s.sound.root).collect::<Vec<_>>(), [0, 2]);
    // The project is in d major now: the part's first bar modulates back to c (C, written in d,
    // moves down to Bb and snaps to c's C), its second is d's own I (C snaps to D).
    r.run(12.0);
    assert_eq!(r.c4_at(12.0), 60);
    r.run(16.0);
    assert_eq!(r.c4_at(16.0), 62);
    r.run(20.0);
    assert_eq!(r.c4_at(20.0), 60);
}

#[test]
fn parts_are_saved_with_the_project_and_old_files_load() {
    let mut r = rig(4);
    two_bar_take(&mut r);
    assert!(r.a.sections_enter());
    let text = serde_json::to_string(&r.a.projects.meta).unwrap();
    let back: crate::model::project::ProjectFile = serde_json::from_str(&text).unwrap();
    assert_eq!(back.sections, r.a.projects.meta.sections);
    assert_eq!(back.chords.pick, None, "saved with the chords off: no part plays on open");
    // A file from before parts: none.
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v.as_object_mut().unwrap().remove("sections");
    let old: crate::model::project::ProjectFile = serde_json::from_value(v).unwrap();
    assert!(old.sections.is_empty());
    // Opening a project: no part plays, no take.
    r.pick(Some(2));
    let _ = r.a.update(Message::NewProject);
    assert!(r.a.sections.take.is_none() && r.a.sections.play.is_none() && r.a.sections.sounding.is_none());
}

#[test]
fn undoing_a_kept_part_while_it_plays_stops_it() {
    let mut r = rig(4);
    two_bar_take(&mut r);
    assert!(r.a.sections_enter());
    assert!(r.a.part_playing().is_some());
    let _ = r.a.update(Message::Undo);
    r.run(r.beat + 0.1);
    assert!(r.a.projects.meta.sections.is_empty());
    assert_eq!(r.a.part_playing(), None);
    assert!(r.a.sections.sounding.is_none());
}

#[test]
fn the_lane_and_the_parts_show_in_the_look() {
    let mut a = app();
    for what in ["idle", "recording", "stopped", "parts:8", "playing:B", "menu"] {
        assert!(a.look_chords(what), "{what}");
    }
    assert_eq!(a.projects.meta.sections.len(), 3);
    assert!(!a.look_chords("nonsense"));
}

/// A mixdown of a part plays what the player is told live: the same maps from the same
/// samples, change by change, over the whole of the mixdown (three loops of a four-bar
/// arrangement for a three-bar part: four cycles).
#[test]
fn a_mixdown_of_a_part_changes_on_the_samples_the_live_player_does() {
    let mut r = rig(4);
    let mut field = r.a.projects.meta.chords.clone();
    field.timing = Timing::Now;
    r.a.projects.set_chords(field);
    let steps = vec![
        Step { at: 0.0, sound: sound(Some(0), 0) },
        Step { at: 4.0, sound: sound(Some(4), 0) },
        Step { at: 6.0, sound: sound(Some(5), 0) },
        Step { at: 8.0, sound: sound(Some(3), 0) },
        // A modulation to d major for the last bar.
        Step { at: 10.5, sound: sound(Some(3), 2) },
    ];
    let part = Section { id: 7, name: "A".into(), beats: 12.0, steps };
    r.a.projects.set_sections(vec![part.clone()]);
    let _ = r.a.update(Message::Section(SectionMsg::Play(7)));
    assert_eq!(r.a.part_playing(), Some(7));
    let (loops, whole) = r.a.mixdown_part().map(|p| (p.1, p.2)).unwrap();
    assert_eq!((loops, whole), (3, true));
    let (init, _, changes) = r.a.part_plan(&part, loops);
    let lead = r.lead;
    let mine: Vec<_> = changes.iter().filter(|c| c.track == lead).collect();
    assert!(mine.len() >= 12, "every change of four cycles: {}", mine.len());
    // At the start the live table plays the plan's first maps.
    let first = init.iter().find(|m| m.0 == lead).map(|m| m.1).unwrap();
    for p in [48u8, 60, 64, 67, 71] {
        assert_eq!(r.a.chords.maps.map(lead, p, true, Some(F0)), first.strong[usize::from(p)]);
        assert_eq!(r.a.chords.maps.map(lead, p, false, Some(F0)), first.weak[usize::from(p)]);
    }
    let mut prev = first;
    let mut k = 0;
    let end = 3.0 * 16.0;
    while r.beat < end {
        let next = (r.beat + 0.05).min(end);
        let to = F0 + (next * r.spb()).round() as i64;
        while let Some(c) = mine.get(k).filter(|c| F0 + c.at < to) {
            // Told ahead: the sample before still plays the old maps, the change's the new.
            for p in [48u8, 60, 62, 64, 65, 67, 69, 71] {
                let i = usize::from(p);
                assert_eq!(r.a.chords.maps.map(lead, p, true, Some(F0 + c.at - 1)), prev.strong[i], "before {}", c.at);
                assert_eq!(r.a.chords.maps.map(lead, p, true, Some(F0 + c.at)), c.maps.strong[i], "on {}", c.at);
                assert_eq!(r.a.chords.maps.map(lead, p, false, Some(F0 + c.at)), c.maps.weak[i], "on {} (weak)", c.at);
            }
            prev = c.maps;
            k += 1;
        }
        r.at(next);
    }
    assert_eq!(k, mine.len(), "every change met");
}

/// A rig whose instruments follow by "shift" (so a chord moves C4 a long way: through passing
/// tones), with lead-in `lead` and timing `timing`.
fn lead_rig(lead: chords::LeadIn, timing: Timing) -> Rig {
    let mut r = rig(8);
    let _ = r.a.update(Message::Chords(ChordMsg::Rule(chords::Rule::Shift)));
    let mut field = r.a.projects.meta.chords.clone();
    field.lead = lead;
    field.timing = timing;
    r.a.projects.set_chords(field);
    r
}

#[test]
fn a_chord_by_hand_is_approached_through_its_lead_in() {
    let mut r = lead_rig(chords::LeadIn::Eighth, Timing::Beat);
    r.run(1.2);
    // V chosen on 1.2: in on the next beat, 2; the eighth before it (1.5 … 2) walks C4 to G4 in
    // two sixteenth steps: D4, F4.
    r.pick(Some(4));
    let walk: Vec<u8> = [1.4, 1.5, 1.7, 1.75, 1.99, 2.0, 2.5].iter().map(|b| r.c4_at(*b)).collect();
    assert_eq!(walk, [60, 62, 62, 65, 65, 67, 67]);
    assert!(!r.a.chords.maps.held_lead(r.lead), "held notes stay by default");
    // Held notes on: the table moves them too.
    r.run(2.1);
    let _ = r.a.update(Message::Chords(ChordMsg::LeadHeld));
    r.pick(Some(0));
    assert!(r.a.chords.maps.held_lead(r.lead));
    assert_eq!((r.c4_at(2.5), r.c4_at(2.75), r.c4_at(3.0)), (65, 62, 60), "back down to C4");
}

/// Lead-in off: the table plays exactly what it did before lead-ins, sample for sample: the old
/// chord to the change's sample, the new from it; a part's mixdown plan carries none.
#[test]
fn lead_in_off_changes_nothing() {
    let mut r = lead_rig(chords::LeadIn::Off, Timing::Beat);
    r.run(1.2);
    r.pick(Some(4));
    let at = F0 + (2.0 * r.spb()).round() as i64;
    let plain = soundcraft_mix::PitchMaps::new();
    let maps = |m: &chords::Maps| soundcraft_mix::PitchMap { weak: m.weak, strong: m.strong };
    let v = r.a.studio.chord_maps.iter().find(|m| m.0 == r.lead).map(|m| m.1.maps).unwrap();
    plain.set(r.lead, &soundcraft_mix::PitchMap::identity(), None);
    plain.set(r.lead, &maps(&v), Some(at));
    for k in (-30_000..30_000).step_by(997).chain([-1, 0, 1]) {
        for p in [48u8, 60, 62, 64, 67, 71] {
            for strong in [false, true] {
                assert_eq!(r.a.chords.maps.map(r.lead, p, strong, Some(at + k)), plain.map(r.lead, p, strong, Some(at + k)), "{p} at {k}");
            }
        }
    }
    assert!(!r.a.chords.maps.held_lead(r.lead));
    let part = Section { id: 3, name: "A".into(), beats: 8.0, steps: vec![Step { at: 0.0, sound: sound(Some(0), 0) }, Step { at: 4.0, sound: sound(Some(4), 0) }] };
    let (_, _, changes) = r.a.part_plan(&part, 2);
    assert!(!changes.is_empty() && changes.iter().all(|c| c.lead.is_none()));
}

#[test]
fn a_lead_in_never_reaches_back_past_the_chord_it_leaves() {
    let mut r = lead_rig(chords::LeadIn::Custom, Timing::Beat);
    let mut field = r.a.projects.meta.chords.clone();
    field.lead_custom = 2.0;
    r.a.projects.set_chords(field);
    // vi chosen on 0.1 (in on 1: C4 to A4), then ii on 1.1 (in on 2): two beats of lead-in asked,
    // one since vi came in: from 1 to 2 in four steps, A4 down to D4 by G4, F4, E4.
    r.run(0.1);
    r.pick(Some(5));
    r.run(1.1);
    assert_eq!(r.c4_at(1.05), 69);
    r.pick(Some(1));
    let walk: Vec<u8> = [1.0, 1.25, 1.5, 1.75, 2.0].iter().map(|b| r.c4_at(*b)).collect();
    assert_eq!(walk, [67, 65, 64, 64, 62]);
}

#[test]
fn timing_now_has_no_lead_in() {
    let mut r = lead_rig(chords::LeadIn::Quarter, Timing::Now);
    r.run(1.2);
    r.pick(Some(4));
    assert_eq!((r.c4_at(1.2), r.c4_at(1.3)), (67, 67), "at once");
    assert!(!r.a.chords.maps.held_lead(r.lead));
}

#[test]
fn a_part_approaches_each_change_and_its_wrap_to_the_first_chord() {
    let mut r = lead_rig(chords::LeadIn::Eighth, Timing::Now);
    let part = Section { id: 9, name: "A".into(), beats: 8.0, steps: vec![Step { at: 0.0, sound: sound(Some(0), 0) }, Step { at: 4.0, sound: sound(Some(4), 0) }] };
    r.a.projects.set_sections(vec![part]);
    let _ = r.a.update(Message::Section(SectionMsg::Play(9)));
    // Up to V on 4: D4 and F4 on the way.
    r.run(3.4);
    assert_eq!([3.4, 3.5, 3.75, 4.0].map(|b| r.c4_at(b)), [60, 62, 65, 67]);
    r.run(4.0);
    // The wrap back to I on 8: down by F4 and D4.
    r.run(7.4);
    assert_eq!([7.4, 7.5, 7.75, 8.0].map(|b| r.c4_at(b)), [67, 65, 62, 60]);
    r.run(8.0);
    // And the next cycle.
    r.run(11.4);
    assert_eq!([11.5, 11.75, 12.0].map(|b| r.c4_at(b)), [62, 65, 67]);
}

/// With a lead-in (held notes on and off) a part's mixdown plays what the live player is told:
/// for every change, the same maps on the same samples through its lead-in and from it on.
#[test]
fn a_mixdown_with_lead_ins_plays_what_the_live_player_does() {
    for held in [false, true] {
        let mut r = lead_rig(chords::LeadIn::Eighth, Timing::Now);
        let mut field = r.a.projects.meta.chords.clone();
        field.lead_held = held;
        r.a.projects.set_chords(field);
        let steps = vec![
            Step { at: 0.0, sound: sound(Some(0), 0) },
            Step { at: 4.0, sound: sound(Some(4), 0) },
            Step { at: 6.0, sound: sound(Some(5), 0) },
            Step { at: 8.0, sound: sound(Some(3), 0) },
            Step { at: 10.5, sound: sound(Some(3), 2) },
        ];
        let part = Section { id: 7, name: "A".into(), beats: 12.0, steps };
        r.a.projects.set_sections(vec![part.clone()]);
        let _ = r.a.update(Message::Section(SectionMsg::Play(7)));
        let loops = r.a.mixdown_part().map(|p| p.1).unwrap();
        let (init, _, changes) = r.a.part_plan(&part, loops);
        let lead = r.lead;
        let mine: Vec<_> = changes.iter().filter(|c| c.track == lead).collect();
        assert!(mine.len() >= 12 && mine.iter().all(|c| c.lead.is_some_and(|l| l.held == held && l.steps == 2 && l.scale != 0)));
        // The plan as the render tells it, on its own table (render sample 0 is F0 live).
        let plan = soundcraft_mix::PitchMaps::new();
        plan.set(lead, &init.iter().find(|m| m.0 == lead).unwrap().1, None);
        let mut k = 0;
        let end = f64::from(loops) * r.a.loop_beats();
        while r.beat < end {
            let next = (r.beat + 0.05).min(end);
            let to = F0 + (next * r.spb()).round() as i64;
            while let Some(c) = mine.get(k).filter(|c| F0 + c.lead.unwrap().from < to) {
                let l = c.lead.unwrap();
                plan.set_led(lead, &c.maps, Some(c.at), Some(l));
                let mid = (l.from + c.at) / 2;
                assert_eq!(r.a.chords.maps.held_lead(lead), held, "told with held {held} for {}", c.at);
                for x in [l.from - 1, l.from, mid - 1, mid, mid + 1, c.at - 1, c.at, c.at + 500] {
                    for p in [48u8, 60, 62, 64, 65, 67, 69, 71] {
                        for strong in [false, true] {
                            assert_eq!(r.a.chords.maps.map(lead, p, strong, Some(F0 + x)), plan.map(lead, p, strong, Some(x)), "{p} at {x}, change {}", c.at);
                        }
                    }
                }
                plan.land(lead, Some(c.at + 1));
                k += 1;
            }
            r.at(next);
        }
        assert_eq!(k, mine.len(), "every change met");
    }
}

/// A sounding of an absolute chord (a scratchpad's), in c major.
fn abs_sound(root: u8, minor: bool) -> Sounding {
    let a = chords::Abs { root, kind: Kind::Triad, stack: vec![0, if minor { 3 } else { 4 }, 7], implied: None };
    Sounding { pick: Some(Pick::of_abs(a)), root: 0, mode: "major".into(), own: None }
}

/// What the lead's C4 and E4 sound at for notes starting at each of `beats`.
fn heard(r: &Rig, beats: &[f64]) -> Vec<(u8, u8)> {
    beats.iter().map(|b| (r.c4_at(*b), r.e4_at(*b))).collect()
}

#[test]
fn parts_recorded_in_either_lane_mode_play_the_same_in_the_other() {
    // A take of scratchpad chords (Bb, then Am), the lane in scratchpad mode.
    let mut r = rig(4);
    r.a.projects.set_scratchpad(vec![abs_sound(10, false).pick.unwrap().abs.unwrap(), abs_sound(9, true).pick.unwrap().abs.unwrap()]);
    r.a.projects.set_lane_scratch(true);
    r.run(3.0);
    let _ = r.a.update(Message::Chords(ChordMsg::Key(Some(0))));
    r.run(7.0);
    let _ = r.a.update(Message::Chords(ChordMsg::Key(Some(1))));
    r.run(12.05);
    let steps: Vec<_> = r.take().steps.iter().filter_map(|s| s.sound.pick.as_ref().and_then(|p| p.abs.clone())).collect();
    assert_eq!(steps.iter().map(|a| a.root).collect::<Vec<_>>(), [10, 9], "recorded as the chords themselves");
    assert!(r.a.sections_space());
    let _ = r.a.update(Message::Section(SectionMsg::Keep));
    let id = r.section(0).id;
    // Played with the lane in either mode: the same.
    let beats = [4.5, 8.5, 12.5, 16.5];
    let play = |r: &mut Rig, scratch: bool| {
        r.a.projects.set_lane_scratch(scratch);
        let _ = r.a.update(Message::Section(SectionMsg::Play(id)));
        r.run(r.beat + 16.0);
        let out = heard(r, &beats.map(|b| r.beat - 16.0 + b));
        let _ = r.a.update(Message::Section(SectionMsg::Play(id)));
        out
    };
    let pad = play(&mut r, true);
    let key = play(&mut r, false);
    assert_eq!(pad, key);
    // And a part of the key's chords (I, V) recorded in key mode plays the same in pad mode.
    let mut r = rig(4);
    two_bar_take(&mut r);
    let _ = r.a.update(Message::Section(SectionMsg::Keep));
    let id = r.section(0).id;
    let key = play_part(&mut r, id, false, &beats);
    let pad = play_part(&mut r, id, true, &beats);
    assert_eq!(key, pad);
}

/// Part `id` played for a cycle with the lane in scratchpad mode or not: what the lead hears at
/// `beats` into it.
fn play_part(r: &mut Rig, id: u64, scratch: bool, beats: &[f64]) -> Vec<(u8, u8)> {
    r.a.projects.set_lane_scratch(scratch);
    let _ = r.a.update(Message::Section(SectionMsg::Play(id)));
    let from = r.beat;
    r.run(from + 16.0);
    let at: Vec<f64> = beats.iter().map(|b| from + b).collect();
    let out = heard(r, &at);
    let _ = r.a.update(Message::Section(SectionMsg::Play(id)));
    out
}

#[test]
fn a_mixdown_of_a_scratchpad_progression_changes_on_the_samples_the_live_player_does() {
    let mut r = rig(4);
    let mut field = r.a.projects.meta.chords.clone();
    field.timing = Timing::Now;
    r.a.projects.set_chords(field);
    r.a.projects.set_lane_scratch(true);
    // Outside the key and in it: Bb, E, Am, F.
    let steps = vec![
        Step { at: 0.0, sound: abs_sound(10, false) },
        Step { at: 4.0, sound: abs_sound(4, false) },
        Step { at: 6.0, sound: abs_sound(9, true) },
        Step { at: 8.0, sound: abs_sound(5, false) },
    ];
    let part = Section { id: 9, name: "A".into(), beats: 12.0, steps };
    r.a.projects.set_sections(vec![part.clone()]);
    let _ = r.a.update(Message::Section(SectionMsg::Play(9)));
    assert_eq!(r.a.part_playing(), Some(9));
    let loops = r.a.mixdown_part().map(|p| p.1).unwrap();
    let (init, _, changes) = r.a.part_plan(&part, loops);
    let lead = r.lead;
    let mine: Vec<_> = changes.iter().filter(|c| c.track == lead).collect();
    assert!(mine.len() >= 9, "every change: {}", mine.len());
    let first = init.iter().find(|m| m.0 == lead).map(|m| m.1).unwrap();
    assert_ne!(first.strong[60], 60, "Bb moves c");
    for p in [48u8, 60, 64, 67, 70] {
        assert_eq!(r.a.chords.maps.map(lead, p, true, Some(F0)), first.strong[usize::from(p)]);
    }
    let mut prev = first;
    let mut k = 0;
    let end = 3.0 * 16.0;
    while r.beat < end {
        let next = (r.beat + 0.05).min(end);
        let to = F0 + (next * r.spb()).round() as i64;
        while let Some(c) = mine.get(k).filter(|c| F0 + c.at < to) {
            for p in [48u8, 60, 62, 64, 65, 67, 68, 70, 71] {
                let i = usize::from(p);
                assert_eq!(r.a.chords.maps.map(lead, p, true, Some(F0 + c.at - 1)), prev.strong[i], "before {}", c.at);
                assert_eq!(r.a.chords.maps.map(lead, p, true, Some(F0 + c.at)), c.maps.strong[i], "on {}", c.at);
                assert_eq!(r.a.chords.maps.map(lead, p, false, Some(F0 + c.at)), c.maps.weak[i], "on {} (weak)", c.at);
            }
            prev = c.maps;
            k += 1;
        }
        r.at(next);
    }
    assert_eq!(k, mine.len(), "every change met");
}

#[test]
fn make_this_the_1_is_refused_while_a_part_plays_or_a_take_records_and_parts_stay_as_they_are() {
    let mut r = rig(2);
    two_bar_take(&mut r);
    // A take recording (its pick waiting): refused.
    let notes = r.a.studio.notes();
    r.a.make_the_one(960 * 4);
    assert!(r.a.status.as_ref().is_some_and(|s| s.0.starts_with("can't: a chord take")), "{:?}", r.a.status);
    assert_eq!(r.a.studio.notes(), notes, "nothing turned");
    // Kept, it plays as part A against the song's beats: refused.
    assert!(r.a.sections_enter());
    assert!(r.a.part_playing().is_some());
    r.a.status = None;
    r.a.make_the_one(960 * 4);
    assert!(r.a.status.as_ref().is_some_and(|s| s.0.starts_with("can't: a song part")), "{:?}", r.a.status);
    assert_eq!(r.a.studio.notes(), notes, "nothing turned");
    // Stopped: the arrangement turns; the parts (no place in it) are as they were.
    let parts = r.a.projects.meta.sections.clone();
    let _ = r.a.update(Message::Section(SectionMsg::Cancel));
    r.a.status = None;
    r.a.make_the_one(960 * 4);
    assert!(r.a.status.is_none(), "{:?}", r.a.status);
    assert_ne!(r.a.studio.notes(), notes, "turned");
    assert_eq!(r.a.projects.meta.sections, parts);
}

#[test]
fn a_progression_row_changes_the_chords_when_a_part_with_the_same_changes_does_and_so_does_its_mixdown() {
    use crate::app::super_matrix::SuperMsg;
    use crate::model::progressions::Progression;
    let mut row = Progression { id: 3, name: "row 1".into(), blocks: Vec::new() };
    for (root, minor, beats) in [(10, false, 4.0), (4, false, 2.0), (9, true, 2.5), (5, false, 3.5)] {
        let chord = abs_sound(root, minor).pick.unwrap().abs.unwrap();
        row.insert(usize::MAX, chord, beats);
    }
    let start = |by_row: bool| {
        let mut r = rig(4);
        let mut field = r.a.projects.meta.chords.clone();
        field.timing = Timing::Now;
        r.a.projects.set_chords(field);
        if by_row {
            r.a.projects.set_progressions(vec![row.clone()]);
            let _ = r.a.update(Message::Super(SuperMsg::Play(3)));
            assert_eq!((r.a.row_driving(), r.a.part_playing()), (Some(Line::Row(3)), None), "a row is no part");
        } else {
            r.a.projects.set_sections(vec![Section { id: 9, name: "A".into(), beats: 12.0, steps: row.steps(0, "major") }]);
            let _ = r.a.update(Message::Section(SectionMsg::Play(9)));
        }
        r
    };
    let (mut r, mut by_hand) = (start(true), start(false));
    // The same changes in both mixdowns, on the same samples.
    let (s, loops, _) = r.a.mixdown_part().unwrap();
    let (part, part_loops, _) = by_hand.a.mixdown_part().unwrap();
    assert_eq!(loops, part_loops);
    let (init, _, changes) = r.a.part_plan(&s, loops);
    let (part_init, _, part_changes) = by_hand.a.part_plan(&part, loops);
    assert_eq!((init.len(), changes.len()), (part_init.len(), part_changes.len()));
    assert!(changes.iter().zip(&part_changes).all(|(a, b)| a.at == b.at && a.maps == b.maps));
    // And live, what sounds either side of each of them for three loops of the song.
    let lead = r.lead;
    let mine: Vec<_> = changes.iter().filter(|c| c.track == lead).collect();
    assert!(mine.len() >= 12, "{}", mine.len());
    let (mut k, end) = (0, 48.0);
    while r.beat < end {
        let next = (r.beat + 0.05).min(end);
        let to = F0 + (next * r.spb()).round() as i64;
        while let Some(c) = mine.get(k).filter(|c| F0 + c.at < to) {
            for p in [48u8, 60, 64, 65, 67, 70] {
                let i = usize::from(p);
                assert_eq!(r.a.chords.maps.map(lead, p, true, Some(F0 + c.at)), c.maps.strong[i], "on {}", c.at);
                assert_eq!(by_hand.a.chords.maps.map(lead, p, true, Some(F0 + c.at)), c.maps.strong[i], "by hand on {}", c.at);
            }
            k += 1;
        }
        r.at(next);
        by_hand.at(next);
    }
    assert_eq!(k, mine.len(), "every change met");
}

#[test]
fn a_row_plays_over_the_hands_chord_follows_its_edits_and_gives_way_to_the_hand() {
    use crate::app::super_matrix::SuperMsg;
    let mut r = rig(4);
    let mut row = crate::model::progressions::Progression { id: 1, name: "row 1".into(), blocks: Vec::new() };
    row.insert(0, abs_sound(5, false).pick.unwrap().abs.unwrap(), 4.0);
    r.a.projects.set_progressions(vec![row.clone()]);
    r.pick(Some(4));
    r.run(1.0);
    let hand = r.a.projects.meta.chords.pick.clone();
    let _ = r.a.update(Message::Super(SuperMsg::Play(1)));
    r.run(5.0);
    assert_eq!(r.c4_at(5.0), 60, "f major from the next bar (c is in it), not g's b");
    assert_eq!(r.a.projects.meta.chords.pick, hand, "the hand's stays chosen under it");
    // Its chord changed while it plays: heard.
    row.blocks[0].chord = abs_sound(10, false).pick.unwrap().abs.unwrap();
    r.a.projects.set_progressions(vec![row]);
    let s = r.a.line_section(Line::Row(1)).unwrap();
    r.a.row_play_changed(Line::Row(1), &s);
    r.run(6.0);
    assert_eq!(r.c4_at(6.0), 58, "b flat's");
    // Stopped: the hand's chord again.
    let _ = r.a.update(Message::Super(SuperMsg::Play(1)));
    assert_eq!(r.a.row_driving(), None);
    r.run(9.0);
    assert_eq!(r.c4_at(9.0), 59, "g's b");
    // A chord by hand stops a row.
    let _ = r.a.update(Message::Super(SuperMsg::Play(1)));
    r.run(13.0);
    r.pick(Some(3));
    assert_eq!(r.a.row_driving(), None);
}

#[test]
fn a_structure_changes_the_chords_as_one_long_part_does_and_so_does_its_mixdown() {
    use crate::app::super_matrix::SuperMsg;
    use crate::app::super_structures::StructureMsg;
    use crate::model::progressions::Progression;
    use crate::model::structures::{Item, PartRef, Structure};
    let mut row = Progression { id: 3, name: "row 1".into(), blocks: Vec::new() };
    for (root, beats) in [(10, 4.0), (5, 2.0)] {
        row.insert(usize::MAX, abs_sound(root, false).pick.unwrap().abs.unwrap(), beats);
    }
    // (The song part, of the same id as the row, is in a key of its own.)
    let a = Section { id: 3, name: "A".into(), beats: 4.0, steps: vec![Step { at: 0.0, sound: Sounding { pick: abs_sound(9, true).pick, root: 9, mode: "minor".into(), own: None } }] };
    let it = |part, times| Item { part, times };
    let s = Structure { id: 1, name: "structure 1".into(), items: vec![it(PartRef::Row(3), 2), it(PartRef::Part(3), 1), it(PartRef::Row(8), 5)] };
    let mut steps = row.steps(0, "major");
    steps.extend(row.steps(0, "major").into_iter().map(|s| Step { at: s.at + 6.0, ..s }));
    steps.push(Step { at: 12.0, ..a.steps[0].clone() });
    let start = |structure: bool| {
        let mut r = rig(4);
        let mut field = r.a.projects.meta.chords.clone();
        field.timing = Timing::Now;
        r.a.projects.set_chords(field);
        if structure {
            r.a.projects.set_progressions(vec![row.clone()]);
            r.a.projects.set_sections(vec![a.clone()]);
            r.a.projects.set_structures(vec![s.clone()]);
            let _ = r.a.update(Message::Super(SuperMsg::Structure(StructureMsg::Play(1))));
            assert_eq!((r.a.row_driving(), r.a.part_playing()), (Some(Line::Structure(1)), None));
        } else {
            r.a.projects.set_sections(vec![Section { id: 9, name: "B".into(), beats: 16.0, steps: steps.clone() }]);
            let _ = r.a.update(Message::Section(SectionMsg::Play(9)));
        }
        r
    };
    let (mut r, mut long) = (start(true), start(false));
    let (mine, loops, _) = r.a.mixdown_part().unwrap();
    let (part, part_loops, _) = long.a.mixdown_part().unwrap();
    assert_eq!((mine.beats, &mine.steps, loops), (part.beats, &part.steps, part_loops));
    let (_, _, changes) = r.a.part_plan(&mine, loops);
    let (_, _, part_changes) = long.a.part_plan(&part, loops);
    assert!(!changes.is_empty() && changes.len() == part_changes.len());
    assert!(changes.iter().zip(&part_changes).all(|(a, b)| a.at == b.at && a.maps == b.maps));
    // Live, over two rounds of it.
    let mut heard = std::collections::BTreeSet::new();
    for i in 1..64 {
        let at = f64::from(i) * 0.5 + 0.25;
        r.run(at);
        long.run(at);
        assert_eq!(r.c4_at(at), long.c4_at(at), "at {at}");
        heard.insert(r.c4_at(at));
        // The chords told are the song's; what is laid out does not move with them.
        assert_eq!(r.a.line_section(Line::Structure(1)).unwrap().steps, steps);
    }
    assert!(heard.len() > 1, "{heard:?}");
}

#[test]
fn deleting_a_song_part_takes_it_out_of_the_structures_in_the_same_step() {
    use crate::model::structures::{Item, PartRef, Structure};
    let mut r = rig(4);
    let (key, sound) = (r.a.studio.key(), abs_sound(5, false));
    let parts = (1..3).map(|id| Section { id, name: id.to_string(), beats: 4.0, steps: vec![Step { at: 0.0, sound: Sounding { root: key.0, ..sound.clone() } }] }).collect();
    r.a.projects.set_structures(vec![Structure { id: 1, name: "s".into(), items: [1, 2, 1].map(|id| Item { part: PartRef::Part(id), times: 1 }).to_vec() }]);
    r.a.put_sections("parts", parts);
    let _ = r.a.update(Message::Section(SectionMsg::Delete(1)));
    let left = |r: &Rig| (r.a.projects.meta.sections.len(), r.a.projects.meta.structures[0].items.len());
    assert_eq!(left(&r), (1, 1));
    let _ = r.a.update(Message::Undo);
    assert_eq!(left(&r), (2, 3), "one undo step");
}
