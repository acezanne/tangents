//! The Drum Sampler's four bundled kits: WAV files compiled into the binary and decoded once.
//!
//! The files live in `crates/dsp/assets/drum_kits/` (provenance, licence and pad tables in its
//! README; regenerate them with `crates/dsp/tools/prepare_drum_kits.py`). They are embedded with
//! `include_bytes!` so every host of this crate (live playback, offline bounce, the headless CLI,
//! the web build) has them without install paths or a sample hand-over. The first instance decodes
//! all four kits into a process-wide table; later instances share it, so switching kits never
//! allocates or touches a file.

use std::sync::OnceLock;

/// Pads per kit, in [`super::PADS`] order.
pub(crate) const PAD_COUNT: usize = 14;
/// Kits, in the order of the `kit` parameter's choices.
pub(crate) const KIT_COUNT: usize = 4;

macro_rules! kit {
    ($dir:literal) => {
        [
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/bd.wav")).as_slice(),
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/sd.wav")).as_slice(),
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/rim.wav")).as_slice(),
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/cp.wav")).as_slice(),
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/lt.wav")).as_slice(),
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/mt.wav")).as_slice(),
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/ht.wav")).as_slice(),
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/hh.wav")).as_slice(),
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/oh.wav")).as_slice(),
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/rd.wav")).as_slice(),
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/cr.wav")).as_slice(),
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/tb.wav")).as_slice(),
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/sh.wav")).as_slice(),
            include_bytes!(concat!("../../../assets/drum_kits/", $dir, "/cb.wav")).as_slice(),
        ]
    };
}

static FILES: [[&[u8]; PAD_COUNT]; KIT_COUNT] = [kit!("tg_808"), kit!("tg_909"), kit!("tg_707"), kit!("tg_606")];

/// One decoded hit: mono frames at their own rate.
#[derive(Debug, Default)]
pub(crate) struct Hit {
    pub(crate) rate: f32,
    pub(crate) data: Vec<f32>,
}

pub(crate) type Kits = [[Hit; PAD_COUNT]; KIT_COUNT];

/// The decoded kits, shared by every instance (decoded on first use, off the audio thread: the
/// plugin calls this from its constructor).
pub(crate) fn kits() -> &'static Kits {
    static KITS: OnceLock<Kits> = OnceLock::new();
    KITS.get_or_init(|| FILES.map(|kit| kit.map(|bytes| decode_wav(bytes).unwrap_or_default())))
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
