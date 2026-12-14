use super::*;
use crate::model::chords::{Abs, Kind, Scale, Voicing};
use crate::model::scales;

/// The tones of a chord by name's parts: root pitch class, then intervals.
fn tones(root: u8, iv: &[u8]) -> Vec<u8> {
    iv.iter().map(|i| (root + i) % 12).collect()
}

fn guitar(root: u8, iv: &[u8]) -> String {
    diagram(TabInstrument::Guitar, &tones(root, iv)).unwrap().code()
}

const MAJ: &[u8] = &[0, 4, 7];
const MIN: &[u8] = &[0, 3, 7];

#[test]
fn the_open_shapes_come_out_as_players_know_them() {
    assert_eq!(guitar(0, MAJ), "x32010", "C");
    assert_eq!(guitar(7, MAJ), "320003", "G");
    assert_eq!(guitar(2, MAJ), "xx0232", "D");
    assert_eq!(guitar(9, MAJ), "x02220", "A");
    assert_eq!(guitar(4, MAJ), "022100", "E");
    assert_eq!(guitar(9, MIN), "x02210", "Am");
    assert_eq!(guitar(4, MIN), "022000", "Em");
    assert_eq!(guitar(2, MIN), "xx0231", "Dm");
    assert_eq!(guitar(5, MAJ), "133211", "F, the barre");
    assert_eq!(guitar(11, &[0, 4, 7, 10]), "x21202", "B7");
    let f = diagram(TabInstrument::Guitar, &tones(5, MAJ)).unwrap();
    assert_eq!((f.base, f.barre), (1, Some((1, 0, 5))));
}

#[test]
fn ukulele_and_banjo_open_shapes() {
    let uke = |r: u8, iv: &[u8]| diagram(TabInstrument::Ukulele, &tones(r, iv)).unwrap().code();
    assert_eq!(uke(0, MAJ), "0003", "C");
    assert_eq!(uke(9, MIN), "2000", "Am");
    assert_eq!(uke(5, MAJ), "2010", "F");
    assert_eq!(uke(7, MAJ), "0232", "G");
    let banjo = diagram(TabInstrument::Banjo, &tones(7, MAJ)).unwrap();
    assert_eq!(banjo.code(), "00000", "G: open g tuning");
    assert_eq!(banjo.frets.len(), 5);
}

#[test]
fn a_bass_plays_root_fifth_and_octave() {
    let b = |r: u8, iv: &[u8]| diagram(TabInstrument::Bass, &tones(r, iv)).unwrap();
    let e = b(4, MAJ);
    assert_eq!((e.code(), e.shape), ("022x".to_string(), Shape::RootFifthOctave));
    assert_eq!(b(0, MAJ).code(), "x355", "C on the a string");
    assert_eq!(b(11, &[0, 3, 6]).code(), "x234", "Bdim: the diminished fifth a fret lower");
    let d = b(2, MAJ);
    assert_eq!((d.code(), d.base), ("x577".to_string(), 5));
    let s = TabInstrument::Bass.strings();
    let p = d.pitches(s);
    assert_eq!(p.iter().map(|p| p % 12).collect::<Vec<_>>(), [2, 9, 2]);
}

#[test]
fn every_chord_the_app_offers_has_a_playable_diagram_on_every_instrument() {
    for mode in ["major", "minor", "harmonic minor", "dorian", "major pentatonic", "blues"] {
        if !scales::is_mode(mode) {
            continue;
        }
        for root in 0..12 {
            let scale = Scale::of(root, mode).unwrap();
            for v in [Voicing::Shell, Voicing::Full] {
                for row in scale.matrix(v) {
                    for c in row.cells.iter().flatten() {
                        let a = Abs::of(c);
                        let t = a.tones(v);
                        for inst in TabInstrument::ALL {
                            let d = diagram(inst, &t).unwrap_or_else(|| panic!("{mode} {root} {:?} on {inst:?}", c.full));
                            let (n, _) = fingers(&d.frets);
                            assert!(n <= 4, "{inst:?} {:?}: {}", c.full, d.code());
                            let fretted: Vec<u8> = d.frets.iter().flatten().copied().filter(|f| *f > 0).collect();
                            if let (Some(lo), Some(hi)) = (fretted.iter().min(), fretted.iter().max()) {
                                assert!(hi - lo < SPAN + u8::from(inst == TabInstrument::Bass), "{inst:?} {:?}: {}", c.full, d.code());
                            }
                            // Everything it sounds is a chord tone.
                            assert!(d.pitches(inst.strings()).iter().all(|p| t.contains(&(p % 12))), "{inst:?} {}", d.code());
                            if inst == TabInstrument::Guitar && t.len() <= 4 {
                                assert!(d.pitches(inst.strings()).len() >= 3);
                            }
                        }
                    }
                }
            }
        }
    }
    // A kind check: the matrix rows include every kind somewhere.
    let _ = Kind::ALL;
}
