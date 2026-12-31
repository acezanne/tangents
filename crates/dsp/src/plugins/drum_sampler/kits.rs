//! The Drum Sampler's bundled kits (four drum machines and the acoustic tg-live): WAV files compiled into the binary and decoded once.
//!
//! The files live in `crates/dsp/assets/drum_kits/` (provenance, licence and pad tables in its
//! README; regenerate them with `crates/dsp/tools/prepare_drum_kits.py`, which also writes
//! `table.rs`: the files and, per kit and pad, its variations). Each file is embedded once with
//! `include_bytes!`, however many pads or kits use it, so every host of this crate (live playback,
//! offline bounce, the headless CLI, the web build) has them without install paths or a sample
//! hand-over. The first instance decodes every file into a process-wide table; later instances
//! share it, so switching kits or variations never allocates or touches a file.

use super::table::{FILES, VARIATIONS};
use std::sync::OnceLock;

/// Pads per kit, in [`super::PADS`] order.
pub(crate) const PAD_COUNT: usize = 14;
/// Bundled kits.
pub(crate) const KIT_COUNT: usize = 5;
/// The bundled kits' numbers as the `kit` parameter has them, in the order of [`VARIATIONS`].
pub(crate) const BUNDLED: [usize; KIT_COUNT] = [0, 1, 2, 3, super::LIVE_KIT];

/// Kit `kit`'s (a `kit` parameter value's) pads in [`VARIATIONS`]; none for the custom kit.
fn pads(kit: usize) -> Option<&'static [&'static [(&'static str, usize)]; PAD_COUNT]> {
    VARIATIONS.get(BUNDLED.iter().position(|k| *k == kit)?)
}

/// One decoded hit: mono frames at their own rate.
#[derive(Debug, Default)]
pub(crate) struct Hit {
    pub(crate) rate: f32,
    pub(crate) data: Vec<f32>,
}

/// Every bundled file, decoded.
#[derive(Debug)]
pub(crate) struct Kits {
    hits: Vec<Hit>,
}

impl Kits {
    /// Kit `kit`'s pad `pad` as variation `var` plays it: a variation the pad lacks is its own
    /// sound (variation 0).
    pub(crate) fn hit(&self, kit: usize, pad: usize, var: usize) -> Option<&Hit> {
        let vars = pads(kit)?.get(pad)?;
        let (_, file) = vars.get(var).or(vars.first())?;
        self.hits.get(*file)
    }
}

/// The names of kit `kit`'s pad `pad`'s variations, its own sound ("1") first; empty for a kit
/// or pad there is not. `kit` is a value of the `kit` parameter.
pub fn variation_names(kit: usize, pad: usize) -> impl Iterator<Item = &'static str> {
    pads(kit).and_then(|k| k.get(pad)).into_iter().flat_map(|v| v.iter()).map(|(n, _)| *n)
}

/// The decoded kits, shared by every instance (decoded on first use, off the audio thread: the
/// plugin calls this from its constructor).
pub(crate) fn kits() -> &'static Kits {
    static KITS: OnceLock<Kits> = OnceLock::new();
    KITS.get_or_init(|| Kits { hits: FILES.iter().map(|bytes| decode_wav(bytes).unwrap_or_default()).collect() })
}

/// The WAV file of kit `kit`'s pad `pad`'s variation `var`, as bundled (tangents fork: a host
/// copies it into a kit of the user's). `kit` is a value of the `kit` parameter.
pub fn file(kit: usize, pad: usize, var: usize) -> Option<&'static [u8]> {
    let (_, f) = pads(kit)?.get(pad)?.get(var)?;
    FILES.get(*f).copied()
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Decodes a RIFF WAVE file (PCM 16/24/32-bit integer or 32-bit float, any channel count, mixed
/// down to mono). `None` for anything else or a malformed file.
pub(crate) fn decode_wav(b: &[u8]) -> Option<Hit> {
    if b.get(0..4)? != b"RIFF" || b.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut fmt = None;
    let mut data: Option<&[u8]> = None;
    let mut pos = 12usize;
    while pos.checked_add(8)? <= b.len() {
        let id = b.get(pos..pos + 4)?;
        let size = u32_at(b, pos + 4)? as usize;
        let start = pos + 8;
        let body = b.get(start..start.saturating_add(size).min(b.len()))?;
        match id {
            b"fmt " => {
                let mut tag = u16_at(body, 0)?;
                if tag == 0xFFFE {
                    tag = u16_at(body, 24)?;
                }
                fmt = Some((tag, u16_at(body, 2)?, u32_at(body, 4)?, u16_at(body, 12)?, u16_at(body, 14)?));
            }
            b"data" => data = Some(body),
            _ => {}
        }
        pos = start.checked_add(size)?.checked_add(size & 1)?;
    }
    let (tag, channels, rate, align, bits) = fmt?;
    let (channels, align) = (usize::from(channels), usize::from(align));
    let width = usize::from(bits / 8);
    if channels == 0 || rate == 0 || width == 0 || align < channels * width {
        return None;
    }
    let sample = |s: &[u8]| -> Option<f32> {
        Some(match (tag, width) {
            (1, 2) => f32::from(i16::from_le_bytes(s.try_into().ok()?)) / 32_768.0,
            (1, 3) => {
                let (&lo, &mid, &hi) = (s.first()?, s.get(1)?, s.get(2)?);
                (i32::from_le_bytes([0, lo, mid, hi]) >> 8) as f32 / 8_388_608.0
            }
            (1, 4) => i32::from_le_bytes(s.try_into().ok()?) as f32 / 2_147_483_648.0,
            (3, 4) => {
                let v = f32::from_le_bytes(s.try_into().ok()?);
                if v.is_finite() { v.clamp(-4.0, 4.0) } else { 0.0 }
            }
            _ => return None,
        })
    };
    let data = data?;
    let scale = 1.0 / channels as f32;
    let mut out = Vec::with_capacity(data.len() / align);
    for frame in data.chunks_exact(align) {
        let mut acc = 0.0;
        for c in 0..channels {
            acc += sample(frame.get(c * width..(c + 1) * width)?)?;
        }
        out.push(acc * scale);
    }
    Some(Hit { rate: rate as f32, data: out })
}
