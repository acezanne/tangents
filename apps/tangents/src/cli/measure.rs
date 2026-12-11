//! How loud a bounce is, for an agent that cannot listen: its length, sample peak, RMS and
//! integrated loudness (ITU-R BS.1770, through the DSP crate's meter).

use serde_json::{Value, json};
use std::path::Path;

/// Below this a level reads as silence.
const FLOOR_DB: f64 = -120.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    pub rate: u32,
    pub frames: u64,
    pub channels: usize,
    pub peak_db: f64,
    pub rms_db: f64,
    pub lufs: f64,
}

fn db(x: f64) -> f64 {
    if x > 0.0 { (20.0 * x.log10()).max(FLOOR_DB) } else { FLOOR_DB }
}

/// One decimal (and no "-0.0"), so the same audio prints the same.
fn round1(x: f64) -> f64 {
    let r = (x * 10.0).round() / 10.0;
    if r == 0.0 { 0.0 } else { r }
}

impl Level {
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / f64::from(self.rate.max(1))
    }

    pub fn silent(&self) -> bool {
        self.peak_db <= -90.0
    }

    pub fn json(&self) -> Value {
        json!({
            "seconds": (self.seconds() * 1000.0).round() / 1000.0,
            "frames": self.frames,
            "rate": self.rate,
            "channels": self.channels,
            "peak_db": round1(self.peak_db),
            "rms_db": round1(self.rms_db),
            "lufs": round1(self.lufs),
            "silent": self.silent(),
        })
    }

    /// "mix    4.000 s  peak -3.1 dBFS  rms -17.9 dB  -14.2 LUFS".
    pub fn line(&self, what: &str) -> String {
        if self.silent() {
            return format!("{what:<12} {:.3} s  silent", self.seconds());
        }
        format!(
            "{what:<12} {:.3} s  peak {:.1} dBFS  rms {:.1} dB  {:.1} LUFS",
            self.seconds(),
            round1(self.peak_db),
            round1(self.rms_db),
            round1(self.lufs)
        )
    }
}

/// Measures the audio file at `path` (a bounce).
pub fn measure(path: &Path) -> Result<Level, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let (_, buf) = craft_audio::decode(&bytes, ext.as_deref()).map_err(|e| format!("{}: {e}", path.display()))?;
    let frames = buf.frames();
    let channels = buf.channels.len();
    let (mut peak, mut sum) = (0.0f64, 0.0f64);
    for c in &buf.channels {
        for x in c.iter().take(frames) {
            let x = f64::from(*x);
            peak = peak.max(x.abs());
            sum += x * x;
        }
    }
    let n = (frames * channels.max(1)) as f64;
    let rms = if n > 0.0 { (sum / n).sqrt() } else { 0.0 };
    let mut meter = soundcraft_dsp::meter::LoudnessMeter::new(buf.sample_rate as f32, channels.max(1));
    meter.process(&buf.channels, frames);
    let lufs = f64::from(meter.integrated_lufs());
    let lufs = if lufs.is_finite() { lufs.max(FLOOR_DB) } else { FLOOR_DB };
    Ok(Level { rate: buf.sample_rate, frames: frames as u64, channels, peak_db: db(peak), rms_db: db(rms), lufs })
}
