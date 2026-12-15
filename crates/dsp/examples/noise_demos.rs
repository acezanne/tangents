//! Offline demo renders of tg-noise: `cargo run --release --example noise_demos -- <out dir>`.
use soundcraft_dsp::Plugin;
use soundcraft_dsp::plugins::noise::Noise;
use std::io::Write;

const SR: f32 = 48_000.0;

/// A keyframe: at `t` seconds, set these params (glided by the plugin's smoothers).
type Key = (f32, Vec<(&'static str, f32)>);

fn render(secs: f32, keys: &[Key], kicks: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut n = Noise::with_seed(7);
    n.prepare(SR, 512, 2);
    let (mut l, mut r) = (vec![], vec![]);
    let frames = (secs * SR) as usize;
    let blk = 480;
    let mut done = 0;
    while done < frames {
        let t = done as f32 / SR;
        // Linear interpolation between keyframes for each param.
        let mut ids: Vec<&str> = keys.iter().flat_map(|k| k.1.iter().map(|p| p.0)).collect();
        ids.sort();
        ids.dedup();
        for id in ids {
            let pts: Vec<(f32, f32)> = keys.iter().filter_map(|k| k.1.iter().find(|p| p.0 == id).map(|p| (k.0, p.1))).collect();
            let v = match pts.iter().position(|p| p.0 > t) {
                None => pts.last().unwrap().1,
                Some(0) => pts[0].1,
                Some(i) => pts[i - 1].1 + (pts[i].1 - pts[i - 1].1) * (t - pts[i - 1].0) / (pts[i].0 - pts[i - 1].0),
            };
            n.set_param(id, v);
        }
        let k = blk.min(frames - done);
        for kt in kicks {
            let at = (kt * SR) as usize;
            if at >= done && at < done + k {
                n.key_on(at - done, 36, 110);
            }
        }
        let mut io = vec![vec![0.0; k], vec![0.0; k]];
        n.process(&mut io, k);
        l.extend_from_slice(&io[0]);
        r.extend_from_slice(&io[1]);
        done += k;
    }
    (l, r)
}

fn write(path: &str, l: &[f32], r: &[f32]) {
    let n = l.len();
    let mut f = std::fs::File::create(path).unwrap();
    let data = (n * 4) as u32;
    f.write_all(b"RIFF").unwrap();
    f.write_all(&(36 + data).to_le_bytes()).unwrap();
    f.write_all(b"WAVEfmt ").unwrap();
    for v in [16u32, 0x0002_0001, SR as u32, SR as u32 * 4, 0x0010_0004] {
        f.write_all(&v.to_le_bytes()).unwrap();
    }
    f.write_all(b"data").unwrap();
    f.write_all(&data.to_le_bytes()).unwrap();
    for i in 0..n {
        for v in [l[i], r[i]] {
            f.write_all(&((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).unwrap();
        }
    }
    let rms = (l.iter().chain(r).map(|v| v * v).sum::<f32>() / (2 * n) as f32).sqrt();
    let peak = l.iter().chain(r).fold(0.0f32, |a, v| a.max(v.abs()));
    println!("{path}: rms {:.1} dbfs, peak {:.1} dbfs", 20.0 * rms.max(1e-9).log10(), 20.0 * peak.max(1e-9).log10());
}

fn main() {
    let dir = std::env::args().nth(1).expect("out dir");
    std::fs::create_dir_all(&dir).unwrap();
    let p = |name: &str| format!("{dir}/{name}.wav");
    let base = vec![("level", 0.6)];
    let go = |name: &str, secs: f32, keys: Vec<Key>, kicks: &[f32]| {
        let (l, r) = render(secs, &keys, kicks);
        write(&p(name), &l, &r);
    };
    go("pink-centre", 8.0, vec![(0.0, base.clone())], &[]);
    go("color-sweep", 10.0, vec![(0.0, vec![("level", 0.6), ("color", 0.0)]), (10.0, vec![("color", 1.0)])], &[]);
    go("focus-whistle", 8.0, vec![(0.0, vec![("level", 0.6), ("focus", 0.5)]), (3.0, vec![("focus", 1.0)]), (8.0, vec![("focus", 1.0)])], &[]);
    go("rain-light", 10.0, vec![(0.0, vec![("level", 0.6), ("grain", 0.75), ("drop", 0.7)])], &[]);
    go("rain-heavy", 10.0, vec![(0.0, vec![("level", 0.6), ("grain", 1.0), ("drop", 0.3)])], &[]);
    go("drizzle-to-drops", 10.0, vec![(0.0, vec![("level", 0.6), ("grain", 0.95), ("drop", 0.0)]), (10.0, vec![("drop", 1.0)])], &[]);
    go("swell", 10.0, vec![(0.0, vec![("level", 0.6), ("grain", 0.1), ("drop", 0.5)])], &[]);
    go(
        "lift",
        8.0,
        vec![(0.0, vec![("level", 0.6), ("lift", 0.0)]), (2.0, vec![("lift", 0.0)]), (5.0, vec![("lift", 1.0)]), (5.5, vec![("lift", 0.0)])],
        &[],
    );
    let kicks: Vec<f32> = (0..16).map(|i| i as f32 * 0.5).collect();
    go("pump", 8.0, vec![(0.0, vec![("level", 0.6), ("pump", 0.0)]), (4.0, vec![("pump", 0.0)]), (4.1, vec![("pump", 1.0)])], &kicks);
}
