use super::*;

#[test]
fn the_sound_row_steps_and_finds_its_sounds() {
    assert_eq!(sound_label(0), "piano · acoustic grand piano");
    assert_eq!(sound_label(PROGRAMS), "kits · standard kit");
    assert_eq!(step_in(&(0..SOUND_COUNT).collect::<Vec<_>>(), 0, -1), Some(0), "held at the start");
    assert_eq!(step_in(&(0..SOUND_COUNT).collect::<Vec<_>>(), 7, 1), Some(8), "across a family's end");
    assert_eq!(step_family(1, 1), 9, "the same place in the next family");
    assert_eq!(step_family(127, 1), PROGRAMS + 7, "into the kits");
    assert_eq!(step_family(PROGRAMS + 11, -1), 127, "the family's last where it has fewer");
    assert_eq!(matches("nylon")[0], 24);
    assert_eq!(matches("kit").len(), SOUND_COUNT - PROGRAMS);
    assert!(matches("zzz").is_empty());
    let m = matches("bass");
    assert_eq!(step_in(&m, 999, 1), m.first().copied(), "a sound not among the matches: the first");
}

#[test]
fn the_pads_say_their_values_in_lowercase() {
    let info = soundcraft_dsp::plugin_info(soundcraft_dsp::plugins::mid::MID_ID).unwrap();
    assert_eq!(pad_values(info, Which::MidFilter, 1.0, 0.0), ("open".to_string(), "0%".to_string()));
    assert!(pad_values(info, Which::MidFilter, 0.4, 0.5).0.ends_with("hz"));
    assert_eq!(pad_values(info, Which::MidSpace, 0.0, 0.0), ("no chorus".to_string(), "no reverb".to_string()));
    assert_eq!(pad_values(info, Which::MidSpace, 0.5, 1.0), ("chorus 50%".to_string(), "reverb 100%".to_string()));
}
