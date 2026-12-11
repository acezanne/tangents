//! An out-of-tree check on real recordings: `TANGENTS_SUNG_WAVS` names WAV files (separated by
//! `:`), `TANGENTS_SUNG_BPM` their tempo (default 120). Each file's notes, as the melody and the
//! bass line (retuned, octave auto) find them, are printed (seconds, beats, pitch) for comparing by ear or with a hand-made list. No
//! recording is kept in the repository.

use super::{bass, melody, retune};
use crate::recording::read_wav;
use std::path::Path;

fn name(m: f64) -> String {
    const N: [&str; 12] = ["c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b"];
    let r = m.round() as i64;
    format!("{}{}", N[r.rem_euclid(12) as usize], r.div_euclid(12) - 1)
}

fn print(what: &str, notes: &[melody::Note], rate: u32, bpm: f64) {
    let r = f64::from(rate);
    println!("  {what}: {} notes", notes.len());
    for n in notes {
        let (s, e) = (n.start / r, n.end / r);
        println!("    {s:6.3}-{e:6.3} s  beat {:5.2}-{:5.2}  {:5.1} {:4} v{}", s * bpm / 60.0, e * bpm / 60.0, n.pitch, name(n.pitch), n.velocity);
    }
}

#[test]
#[ignore = "reads the recordings named in TANGENTS_SUNG_WAVS"]
fn sung_recordings() {
    let Ok(list) = std::env::var("TANGENTS_SUNG_WAVS") else { return };
    let bpm: f64 = std::env::var("TANGENTS_SUNG_BPM").ok().and_then(|b| b.parse().ok()).unwrap_or(120.0);
    for p in list.split(':').filter(|p| !p.is_empty()) {
        let Ok((chans, rate)) = read_wav(Path::new(p)) else {
            println!("{p}: unreadable");
            continue;
        };
        let k = chans.len().max(1) as f32;
        let len = chans.iter().map(Vec::len).max().unwrap_or(0);
        let mono: Vec<f32> = (0..len).map(|i| chans.iter().map(|c| c.get(i).copied().unwrap_or(0.0)).sum::<f32>() / k).collect();
        println!("{p}");
        print("melody", &melody::melody(&mono, rate), rate, bpm);
        print("bass", &retune(&bass::bass(&mono, rate), true, None), rate, bpm);
    }
}
