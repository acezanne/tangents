use super::*;
use crate::extract::bass::tests::{LINE, sung};
use crate::extract::melody::tests::synth;
use crate::extract::retune;

const R: u32 = 48_000;

fn set(bass: bool) -> Set {
    Set { bass, octave: None, gate_db: -28.0, scale: None, root: 60 }
}

/// `x` come in by blocks of a small device buffer, read every quarter second: what it played and
/// when (seconds), and the listener.
fn listen(x: &[f32], set: Set) -> (Vec<(f64, Act)>, Listener) {
    let mut l = Listener::new(R, set);
    let (mut acts, mut out) = (Vec::new(), Vec::new());
    for (i, b) in x.chunks(128).enumerate() {
        l.push(b, &mut out);
        let at = ((i + 1) * 128) as f64 / f64::from(R);
        acts.extend(out.drain(..).map(|a| (at, a)));
        if i % 94 == 93 && l.unread() {
            l.read();
        }
    }
    l.hush(&mut out);
    l.read();
    (acts, l)
}

/// Starts and ends within 40 and 60 ms of each other, the same pitches.
fn same(heard: &[Heard], offline: &[Note]) {
    assert_eq!(heard.len(), offline.len(), "{heard:?} {offline:?}");
    let ms = |a: u64, b: f64| (a as f64 - b).abs() * 1000.0 / f64::from(R);
    for (h, o) in heard.iter().zip(offline) {
        assert_eq!(f64::from(h.pitch), o.pitch.round(), "{h:?} {o:?}");
        assert!(ms(h.from, o.start) < 40.0 && ms(h.to.expect("ended"), o.end) < 60.0, "{h:?} {o:?}");
    }
}

#[test]
fn the_second_reading_gives_the_notes_the_extraction_does() {
    let line = sung(&LINE, 3.5, R, 30.0, 40.0);
    same(&listen(&line, set(true)).1.notes(), &retune(&bass::bass(&line, R), true, None));
    let tune = [(0.1, 0.4, 60.0, 0.5), (0.6, 0.2, 64.0, 0.5), (0.8, 0.3, 67.0, 0.25), (1.3, 0.5, 72.0, 0.5)];
    let tune = synth(&tune, 2.5, R, true);
    same(&listen(&tune, set(false)).1.notes(), &retune(&melody::melody(&tune, R), false, None));
}

#[test]
fn a_note_sounds_before_it_could_be_read_and_every_one_ends() {
    let tune = [(0.3, 0.4, 62.0, 0.5), (0.9, 0.4, 67.0, 0.5)];
    let (acts, _) = listen(&synth(&tune, 1.6, R, true), set(false));
    for n in tune {
        let on = acts.iter().find(|a| a.0 >= n.0).expect("struck");
        assert_eq!(on.1, Act::On { pitch: n.2 as u8, velocity: if let Act::On { velocity, .. } = on.1 { velocity } else { 0 } });
        assert!(on.0 - n.0 < 0.06, "{}", on.0 - n.0);
    }
    // One at a time but for the overlap of a correction, none left sounding.
    let mut down: Vec<u8> = Vec::new();
    for (_, a) in acts {
        match a {
            Act::On { pitch, .. } => down.push(pitch),
            Act::Off { pitch } => down.retain(|p| *p != pitch),
        }
        assert!(down.len() <= 2);
    }
    assert!(down.is_empty());
}

#[test]
fn in_doubt_the_root_plays_and_silence_plays_nothing() {
    let mut nz = crate::extract::drums::tests::Noise(3);
    // A breath: loud, no pitch.
    let breath: Vec<f32> = (0..R as usize).map(|i| if (9_600..19_200).contains(&i) { 0.4 * nz.next() } else { 0.0 }).collect();
    let (acts, _) = listen(&breath, Set { root: 58, ..set(false) });
    assert!(matches!(acts.first(), Some((_, Act::On { pitch: 58, .. }))), "{acts:?}");
    let hiss: Vec<f32> = (0..R as usize).map(|_| 0.002 * nz.next()).collect();
    let (acts, l) = listen(&hiss, set(false));
    assert!(acts.is_empty() && l.notes().is_empty() && !l.unread());
}

#[test]
fn what_is_played_is_in_the_scale() {
    let c_minor = ScaleMap::new(0, "minor");
    let tune = synth(&[(0.2, 0.4, 64.0, 0.5), (0.8, 0.4, 69.0, 0.5)], 1.5, R, true);
    let (acts, l) = listen(&tune, Set { scale: Some(c_minor.clone()), ..set(false) });
    let within = |p: u8| crate::extract::nearest_in_scale(&c_minor, f64::from(p)) == p;
    assert!(acts.iter().all(|a| matches!(a.1, Act::On { pitch, .. } | Act::Off { pitch } if within(pitch))), "{acts:?}");
    assert!(l.notes().len() == 2 && l.notes().iter().all(|n| within(n.pitch)));
}

/// Long past what it keeps of the audio, the notes are all there and the audio is not.
#[test]
fn the_notes_outlast_the_audio() {
    let long = KEEP + 8.0;
    let tune: Vec<_> = (0..(long as usize)).map(|i| (i as f64 + 0.2, 0.5, 60.0 + (i % 5) as f64, 0.5)).collect();
    let (_, l) = listen(&synth(&tune, long + 0.5, R, false), set(false));
    assert!(l.audio.len() as f64 <= KEEP * f64::from(R) * 1.01);
    let got: Vec<u8> = l.notes().iter().map(|n| n.pitch).collect();
    assert_eq!(got, tune.iter().map(|n| n.2 as u8).collect::<Vec<_>>());
}
