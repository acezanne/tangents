//! A part's changes come in on the very sample its bar begins, as the player counts it: a note
//! struck there takes the new chord (a change a few samples late leaves it, and a note as long
//! as the arrangement keeps the old chord for all of it).

use super::*;

/// Tempos at which neither a beat nor a tick is a whole number of samples.
const TEMPOS: [f64; 4] = [148.0, 133.0, 97.3, 171.0];

/// An app in C major, two bars long at `bpm`, over a player driven by hand, with a part that
/// goes from I to V and back every two bars.
fn driven(bpm: f64) -> (Tangents, soundcraft_playback::Driver, Section) {
    let (mut a, driver) = crate::app::devices::driven(app);
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    a.studio.action("two bars", |s, k| s.set_bars(k, 2)).unwrap();
    a.studio.action("tempo", |s, k| s.set_tempo(k, bpm)).unwrap();
    let mut field = a.projects.meta.chords.clone();
    field.lead = chords::LeadIn::Off;
    a.projects.set_chords(field);
    let step = |at: f64, d: usize| Step { at, sound: sound(Some(d), 0) };
    let part = Section { id: 1, name: "A".into(), beats: 16.0, steps: vec![step(0.0, 0), step(8.0, 4)] };
    a.projects.set_sections(vec![part.clone()]);
    a.sync();
    (a, driver, part)
}

#[test]
fn a_note_on_the_bar_line_takes_the_chord_that_comes_in_there() {
    for bpm in TEMPOS {
        let (mut a, mut driver, _) = driven(bpm);
        let lead = a.studio.synth;
        let lap = a.studio.loop_range().1;
        let _ = a.update(Message::Section(SectionMsg::Play(1)));
        let c4 = |a: &Tangents, at: i64| a.chords.maps.map(lead, 60, true, Some(at));
        // (Callbacks of uneven sizes, so the app reads the clock at all sorts of samples.)
        let mut sizes = [512usize, 480, 333, 701].into_iter().cycle();
        for pass in 1..=12 {
            let line = pass * lap;
            while a.player.free_position() + 2048 < line {
                let _ = driver.render(sizes.next().unwrap_or(512));
                let _ = a.update(Message::Tick(Instant::now()));
            }
            // Under I C4 is C, under V it is B.
            let (before, after) = if pass % 2 == 1 { (60, 59) } else { (59, 60) };
            assert_eq!((c4(&a, line - 1), c4(&a, line)), (before, after), "{bpm} bpm, pass {pass}");
            while a.player.free_position() < line {
                let _ = driver.render(256);
                let _ = a.update(Message::Tick(Instant::now()));
            }
        }
    }
}

#[test]
fn a_mixdown_puts_a_parts_changes_on_the_same_samples() {
    for bpm in TEMPOS {
        let (mut a, _driver, part) = driven(bpm);
        let lap = a.studio.loop_range().1;
        let (_, _, changes) = a.part_plan(&part, 12);
        let lead = a.studio.synth;
        let at: Vec<i64> = changes.iter().filter(|c| c.track == lead).map(|c| c.at).collect();
        assert_eq!(at, (1..12).map(|pass| pass * lap).collect::<Vec<_>>(), "{bpm} bpm");
    }
}
