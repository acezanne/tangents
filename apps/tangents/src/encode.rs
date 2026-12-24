//! "Export audio": a recorded session's master (32-bit float stereo WAV: as recorded, or rendered
//! through its mastering, see `model::sessions::heard`)
//! written in another file format, on the caller's thread (the app's runs it off the UI's; see
//! `app::session_export`), with progress and a cancel.
//!
//! - WAV: the master as it is, byte for byte.
//! - AIFF: 24-bit, written here.
//! - MP3: LAME (the crate `mp3lame-encoder`), constant bitrate, its best quality.
//! - AAC: the system's own encoder (macOS: `/usr/bin/afconvert`), constant bitrate, in an `.m4a`.
//!   Other systems have none to call: the choice says so.
//!
//! The rate stays the recording's where the format has it (MP3: 32, 44.1 and 48 kHz; AAC: 44.1
//! and 48); otherwise it is converted to 44.1 kHz from its multiples, else to 48. The file is
//! written beside where it goes (`….part`) and takes its name when it is whole; cancelled or
//! failed, nothing is left.

use mp3lame_encoder::{Bitrate, Builder, DualPcm, FlushGap, Mode, Quality, VbrMode, max_required_buffer_size};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// The system's audio converter.
const AFCONVERT: &str = "/usr/bin/afconvert";
/// The master's header, bytes, and a frame's.
const HEADER: u64 = 44;
const FRAME: u64 = 8;
const FRAME24: u64 = 6;
/// Seconds worked on at a time, and read around them for the rate conversion.
const BLOCK_SECS: u64 = 4;
const PAD_SECS: u64 = 1;

/// What an export is written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    #[default]
    Wav,
    Aiff,
    Mp3High,
    Mp3Low,
    AacHigh,
    AacLow,
}

impl Format {
    pub const ALL: [Format; 6] = [Format::Wav, Format::Aiff, Format::Mp3High, Format::Mp3Low, Format::AacHigh, Format::AacLow];

    pub fn label(self) -> &'static str {
        match self {
            Format::Wav => "WAV",
            Format::Aiff => "AIFF",
            Format::Mp3High => "MP3 high",
            Format::Mp3Low => "MP3 low",
            Format::AacHigh => "AAC high",
            Format::AacLow => "AAC low",
        }
    }

    /// What it is, in a few words.
    pub fn about(self) -> &'static str {
        match self {
            Format::Wav => "32-bit float, exactly as recorded",
            Format::Aiff => "24-bit",
            Format::Mp3High => "320 kbps, constant",
            Format::Mp3Low => "160 kbps, constant",
            Format::AacHigh => "256 kbps",
            Format::AacLow => "128 kbps",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Wav => "wav",
            Format::Aiff => "aiff",
            Format::Mp3High | Format::Mp3Low => "mp3",
            Format::AacHigh | Format::AacLow => "m4a",
        }
    }

    /// Why it cannot be written here (none: it can).
    pub fn unavailable(self) -> Option<&'static str> {
        (matches!(self, Format::AacHigh | Format::AacLow) && !cfg!(target_os = "macos")).then_some("AAC needs macOS")
    }

    /// The rate a recording at `rate` is written at.
    pub fn rate(self, rate: u32) -> u32 {
        let has = match self {
            Format::Wav | Format::Aiff => return rate,
            Format::Mp3High | Format::Mp3Low => [32_000, 44_100, 48_000].contains(&rate),
            Format::AacHigh | Format::AacLow => [44_100, 48_000].contains(&rate),
        };
        if has {
            rate
        } else if rate.is_multiple_of(11_025) {
            44_100
        } else {
            48_000
        }
    }
}

/// A master on disk, read a stretch at a time.
pub struct Master {
    file: File,
    pub frames: u64,
    pub rate: u32,
    /// Three bytes a sample (24-bit), else four (float).
    pcm24: bool,
    /// What the samples read are multiplied by.
    pub gain: f32,
}

impl Master {
    pub fn open(path: &Path) -> Result<Master, String> {
        let say = |e: String| format!("the recording: {e}");
        let mut file = File::open(path).map_err(|e| say(e.to_string()))?;
        let mut head = [0u8; HEADER as usize];
        file.read_exact(&mut head).map_err(|e| say(e.to_string()))?;
        let half = |i: usize| u16::from_le_bytes([head[i], head[i + 1]]);
        let kind = (half(20), half(22), half(34));
        if &head[..4] != b"RIFF" || &head[8..12] != b"WAVE" || ![(3, 2, 32), (1, 2, 24)].contains(&kind) {
            return Err(say("not a session's master".into()));
        }
        // (Its header's length can be a second behind what was written.)
        let len = file.metadata().map_err(|e| say(e.to_string()))?.len();
        let rate = u32::from_le_bytes([head[24], head[25], head[26], head[27]]).max(1);
        let pcm24 = kind.2 == 24;
        Ok(Master { file, frames: len.saturating_sub(HEADER) / if pcm24 { FRAME24 } else { FRAME }, rate, pcm24, gain: 1.0 })
    }

    /// Up to `n` frames from `from` on, left and right in turn (fewer at the end).
    pub fn read(&mut self, from: u64, n: usize) -> Vec<f32> {
        let n = u64::try_from(n).unwrap_or(0).min(self.frames.saturating_sub(from));
        let mut raw = Vec::new();
        let frame = if self.pcm24 { FRAME24 } else { FRAME };
        if n == 0 || self.file.seek(SeekFrom::Start(HEADER + from * frame)).is_err() || (&mut self.file).take(n * frame).read_to_end(&mut raw).is_err() {
            return Vec::new();
        }
        if self.pcm24 {
            let gain = self.gain;
            return raw.as_chunks::<3>().0.iter().map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0 * gain).collect();
        }
        let sample = |b: &[u8; 4]| Some(f32::from_le_bytes(*b)).filter(|x| x.is_finite()).unwrap_or(0.0);
        raw.as_chunks::<4>().0.iter().map(sample).collect()
    }

    /// Block `i` ([`BLOCK_SECS`] long) at `rate`, as two channels; none past the end.
    fn block(&mut self, i: u64, rate: u32) -> Option<[Vec<f32>; 2]> {
        let own = u64::from(self.rate);
        let from = i * BLOCK_SECS * own;
        if from >= self.frames {
            return None;
        }
        let lead = if self.rate == rate { 0 } else { from.min(PAD_SECS * own) };
        let tail = if self.rate == rate { 0 } else { PAD_SECS * own };
        let x = self.read(from - lead, usize::try_from(lead + BLOCK_SECS * own + tail).unwrap_or(0));
        let ch = [0, 1].map(|c| x.iter().skip(c).step_by(2).copied().collect::<Vec<f32>>());
        if self.rate == rate {
            return Some(ch);
        }
        // Whole seconds are whole frames at both rates: the blocks meet exactly.
        let done = soundcraft_dsp::offline::resample(&ch, self.rate, rate);
        let skip = usize::try_from(lead / own * u64::from(rate)).unwrap_or(0);
        let left = (self.frames - from) as f64 / own as f64 * f64::from(rate);
        let n = (left.round() as u64).min(BLOCK_SECS * u64::from(rate)) as usize;
        let mut done = done.into_iter().map(|c| c.into_iter().skip(skip).take(n).collect::<Vec<f32>>());
        Some([done.next()?, done.next()?])
    }
}

/// How an export says how far it is (0 … 1); false: cancelled.
pub type Tell<'a> = &'a mut dyn FnMut(f32) -> bool;

pub const CANCELLED: &str = "export cancelled";

/// The master at `from` written to `to` as `format`, titled `title`; its length in seconds.
pub fn export(format: Format, from: &Path, title: &str, to: &Path, tell: Tell<'_>) -> Result<f64, String> {
    if let Some(why) = format.unavailable() {
        return Err(why.into());
    }
    let mut m = Master::open(from)?;
    let secs = m.frames as f64 / f64::from(m.rate);
    let part = part_of(to);
    let r = match format {
        Format::Wav => copy(from, &part, tell),
        Format::Aiff => create(&part).and_then(|w| aiff(&mut m, w, tell)),
        Format::Mp3High => create(&part).and_then(|w| mp3(&mut m, Bitrate::Kbps320, format, title, w, tell)),
        Format::Mp3Low => create(&part).and_then(|w| mp3(&mut m, Bitrate::Kbps160, format, title, w, tell)),
        Format::AacHigh => aac(&m, 256, format, from, &part, tell),
        Format::AacLow => aac(&m, 128, format, from, &part, tell),
    };
    let r = r.and_then(|()| std::fs::rename(&part, to).map_err(|e| format!("{}: {e}", to.display())));
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r.map(|()| secs)
}

/// Where `to` is written until it is whole.
fn part_of(to: &Path) -> PathBuf {
    let mut name = to.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    to.with_file_name(name)
}

fn create(p: &Path) -> Result<BufWriter<File>, String> {
    File::create(p).map(BufWriter::new).map_err(|e| format!("{}: {e}", p.display()))
}

fn copy(from: &Path, to: &Path, tell: Tell<'_>) -> Result<(), String> {
    let mut r = File::open(from).map_err(|e| e.to_string())?;
    let len = r.metadata().map_err(|e| e.to_string())?.len().max(1);
    let mut w = File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let mut done = 0u64;
    loop {
        if !tell(done as f32 / len as f32) {
            return Err(CANCELLED.into());
        }
        let n = std::io::copy(&mut (&mut r).take(8 << 20), &mut w).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        done += n;
    }
}

/// A whole number of Hz as the 80-bit float an AIFF keeps its rate in.
fn extended(rate: u32) -> [u8; 10] {
    let mut out = [0u8; 10];
    if rate > 0 {
        let top = rate.ilog2();
        out[..2].copy_from_slice(&((16_383 + top) as u16).to_be_bytes());
        out[2..].copy_from_slice(&(u64::from(rate) << (63 - top)).to_be_bytes());
    }
    out
}

/// A sample as 24 bits (over full scale: held there).
fn bits24(x: f32) -> i32 {
    (f64::from(x) * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32
}

/// An AIFF's header: `frames` stereo 24-bit frames at `rate` follow it.
fn aiff_header(frames: u64, rate: u32) -> Result<Vec<u8>, String> {
    let data = u32::try_from(frames * 6).ok().filter(|d| *d < u32::MAX - 64).ok_or("too long for an AIFF (4 GB at most)")?;
    let mut h = Vec::with_capacity(54);
    h.extend_from_slice(b"FORM");
    h.extend_from_slice(&(46 + data).to_be_bytes());
    h.extend_from_slice(b"AIFFCOMM");
    h.extend_from_slice(&18u32.to_be_bytes());
    h.extend_from_slice(&2u16.to_be_bytes());
    h.extend_from_slice(&((data / 6).to_be_bytes()));
    h.extend_from_slice(&24u16.to_be_bytes());
    h.extend_from_slice(&extended(rate));
    h.extend_from_slice(b"SSND");
    h.extend_from_slice(&(8 + data).to_be_bytes());
    h.extend_from_slice(&[0; 8]);
    Ok(h)
}

fn aiff(m: &mut Master, mut w: impl Write, tell: Tell<'_>) -> Result<(), String> {
    let say = |e: std::io::Error| e.to_string();
    w.write_all(&aiff_header(m.frames, m.rate)?).map_err(say)?;
    let mut at = 0;
    while at < m.frames {
        if !tell(at as f32 / m.frames as f32) {
            return Err(CANCELLED.into());
        }
        let x = m.read(at, 1 << 16);
        if x.is_empty() {
            return Err("the recording could not be read to its end".into());
        }
        let bytes: Vec<u8> = x.iter().flat_map(|s| bits24(*s).to_be_bytes().into_iter().skip(1)).collect();
        w.write_all(&bytes).map_err(say)?;
        at += x.len() as u64 / 2;
    }
    w.flush().map_err(say)
}

/// An ID3v2.3 tag with the title alone (UTF-16, so any name fits). The encoder's own would take
/// Latin letters only.
fn id3(title: &str) -> Vec<u8> {
    let mut text = vec![1, 0xff, 0xfe];
    text.extend(title.encode_utf16().take(500).flat_map(u16::to_le_bytes));
    let len = text.len() as u32;
    let mut out = b"ID3\x03\x00\x00".to_vec();
    let all = len + 10;
    out.extend([21, 14, 7, 0].map(|s| (all >> s & 0x7f) as u8));
    out.extend_from_slice(b"TIT2");
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend(text);
    out
}

fn mp3(m: &mut Master, brate: Bitrate, format: Format, title: &str, mut w: impl Write, tell: Tell<'_>) -> Result<(), String> {
    let say = |e: &dyn std::fmt::Display| format!("the MP3 encoder: {e}");
    let rate = format.rate(m.rate);
    let mut b = Builder::new().ok_or("the MP3 encoder could not start")?;
    b.set_num_channels(2).map_err(|e| say(&e))?;
    b.set_sample_rate(rate).map_err(|e| say(&e))?;
    b.set_brate(brate).map_err(|e| say(&e))?;
    b.set_mode(Mode::JointStereo).map_err(|e| say(&e))?;
    b.set_vbr_mode(VbrMode::Off).map_err(|e| say(&e))?;
    b.set_quality(Quality::Best).map_err(|e| say(&e))?;
    // (Filling in its "Info" frame afterwards is not offered without unsafe code; left empty it
    // would only mislead a player.)
    b.set_to_write_vbr_tag(false).map_err(|e| say(&e))?;
    let mut enc = b.build().map_err(|e| say(&e))?;
    let io = |e: std::io::Error| e.to_string();
    w.write_all(&id3(title)).map_err(io)?;
    let blocks = m.frames.div_ceil(BLOCK_SECS * u64::from(m.rate)).max(1);
    let mut out: Vec<u8> = Vec::new();
    for i in 0.. {
        let Some([left, right]) = m.block(i, rate) else { break };
        // A second at a time, so a cancel is quick (this is the slow part).
        let n = left.len().div_ceil(rate as usize).max(1);
        for (j, (l, r)) in left.chunks(rate as usize).zip(right.chunks(rate as usize)).enumerate() {
            if !tell((i as f32 + j as f32 / n as f32) / blocks as f32) {
                return Err(CANCELLED.into());
            }
            out.clear();
            out.reserve(max_required_buffer_size(l.len()));
            enc.encode_to_vec(DualPcm { left: l, right: r }, &mut out).map_err(|e| say(&e))?;
            w.write_all(&out).map_err(io)?;
        }
    }
    out.clear();
    out.reserve(max_required_buffer_size(0).max(7200));
    enc.flush_to_vec::<FlushGap>(&mut out).map_err(|e| say(&e))?;
    w.write_all(&out).map_err(io)?;
    w.flush().map_err(io)
}

/// The converter's command: `from` to `to`, AAC at a constant `kbps`, at `rate`.
fn aac_command(from: &Path, to: &Path, kbps: u32, rate: u32) -> Command {
    let mut c = Command::new(AFCONVERT);
    c.args(["-f", "m4af", "-d", &format!("aac@{rate}"), "-s", "0", "-b", &(kbps * 1000).to_string(), "-q", "127"]).arg(from).arg(to);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    c
}

/// A master whose header says less than its file has (a recording cut off: see
/// `model::sessions::recover`), copied beside `to` with a right one; none needed otherwise.
fn mended(m: &Master, from: &Path, to: &Path) -> Result<Option<PathBuf>, String> {
    let say = |e: std::io::Error| e.to_string();
    let data = u32::try_from(m.frames * FRAME).map_err(|_| "too long for the system's AAC encoder")?;
    let mut f = File::open(from).map_err(say)?;
    let mut head = [0u8; HEADER as usize];
    f.read_exact(&mut head).map_err(say)?;
    if head[40..44] == data.to_le_bytes() {
        return Ok(None);
    }
    head[4..8].copy_from_slice(&(data.saturating_add(36)).to_le_bytes());
    head[40..44].copy_from_slice(&data.to_le_bytes());
    let mut name = to.file_name().unwrap_or_default().to_os_string();
    name.push(".wav");
    let path = to.with_file_name(name);
    let made = File::create(&path).and_then(|mut w| {
        w.write_all(&head)?;
        std::io::copy(&mut f.take(u64::from(data)), &mut w)
    });
    if let Err(e) = made {
        let _ = std::fs::remove_file(&path);
        return Err(e.to_string());
    }
    Ok(Some(path))
}

fn aac(m: &Master, kbps: u32, format: Format, from: &Path, to: &Path, tell: Tell<'_>) -> Result<(), String> {
    let mended = mended(m, from, to)?;
    let r = afconvert(m, kbps, format, mended.as_deref().unwrap_or(from), to, tell);
    if let Some(p) = mended {
        let _ = std::fs::remove_file(p);
    }
    r
}

fn afconvert(m: &Master, kbps: u32, format: Format, from: &Path, to: &Path, tell: Tell<'_>) -> Result<(), String> {
    let mut child = aac_command(from, to, kbps, format.rate(m.rate)).spawn().map_err(|e| format!("the system's AAC encoder: {e}"))?;
    let whole = (m.frames as f64 / f64::from(m.rate) * f64::from(kbps) * 125.0).max(1.0);
    loop {
        // It says nothing as it goes: the file's size tells.
        let at = std::fs::metadata(to).map_or(0.0, |f| f.len() as f64 / whole);
        if !tell(at.min(0.99) as f32) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(CANCELLED.into());
        }
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(_)) => {
                let mut why = String::new();
                let _ = child.stderr.take().map(|mut e| e.read_to_string(&mut why));
                let why = why.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("it failed").to_string();
                return Err(format!("the system's AAC encoder: {why}"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A master of `secs` seconds at `rate`: a tone at the left, half as loud at the right.
    fn master(dir: &Path, rate: u32, secs: f64) -> (PathBuf, Vec<f32>) {
        let n = (f64::from(rate) * secs) as u32;
        let x: Vec<f32> = (0..n).flat_map(|i| [1.0, 0.5].map(|k| k * 0.8 * (f64::from(i) * 440.0 * std::f64::consts::TAU / f64::from(rate)).sin() as f32)).collect();
        let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend([3u16, 2].into_iter().flat_map(u16::to_le_bytes));
        wav.extend([rate, rate * 8].into_iter().flat_map(u32::to_le_bytes));
        wav.extend([8u16, 32].into_iter().flat_map(u16::to_le_bytes));
        wav.extend_from_slice(b"data\0\0\0\0");
        wav.extend(x.iter().flat_map(|s| s.to_le_bytes()));
        let p = dir.join("master.wav");
        std::fs::write(&p, wav).unwrap();
        (p, x)
    }

    fn be32(b: &[u8], at: usize) -> u32 {
        u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    #[test]
    fn a_wav_is_the_master_byte_for_byte() {
        let d = crate::tempdir::TempDir::new("tangents-encode-wav");
        let (from, _) = master(&d, 48_000, 0.3);
        let to = d.join("out.wav");
        assert_eq!(export(Format::Wav, &from, "x", &to, &mut |_| true), Ok(0.3));
        assert_eq!(std::fs::read(&to).unwrap(), std::fs::read(&from).unwrap());
    }

    #[test]
    fn an_aiff_reads_back_its_header_and_samples() {
        let d = crate::tempdir::TempDir::new("tangents-encode-aiff");
        let (from, x) = master(&d, 44_100, 0.5);
        let to = d.join("out.aiff");
        export(Format::Aiff, &from, "x", &to, &mut |_| true).unwrap();
        let b = std::fs::read(&to).unwrap();
        let frames = x.len() as u32 / 2;
        assert_eq!((&b[..4], be32(&b, 4) as usize, &b[8..16]), (&b"FORM"[..], b.len() - 8, &b"AIFFCOMM"[..]));
        assert_eq!((be32(&b, 16), &b[20..22], be32(&b, 22), &b[26..28]), (18, &[0, 2][..], frames, &[0, 24][..]));
        // 44100 as an 80-bit float, as every AIFF at that rate has it.
        assert_eq!(b[28..38], [0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
        assert_eq!(extended(48_000), [0x40, 0x0e, 0xbb, 0x80, 0, 0, 0, 0, 0, 0]);
        assert_eq!((&b[38..42], be32(&b, 42), be32(&b, 46), be32(&b, 50)), (&b"SSND"[..], 8 + frames * 6, 0, 0));
        assert_eq!(b.len() as u32, 54 + frames * 6);
        for (s, raw) in x.iter().zip(b[54..].chunks(3)) {
            let v = i32::from_be_bytes([raw[0], raw[1], raw[2], 0]) >> 8;
            assert!((v as f32 / 8_388_608.0 - s).abs() < 2e-7);
        }
        assert_eq!((bits24(1.7), bits24(-1.7), bits24(0.0)), (8_388_607, -8_388_608, 0), "over full scale it is held");
    }

    /// The frame header at `at`: its bitrate (kbps), rate, and length in bytes.
    fn frame(b: &[u8], at: usize) -> (u32, u32, usize) {
        assert!(b[at] == 0xff && b[at + 1] & 0xfe == 0xfa, "mpeg-1 layer 3 at {at}: {:x?}", &b[at..at + 4]);
        let kbps = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320][usize::from(b[at + 2] >> 4)];
        let rate = [44_100, 48_000, 32_000][usize::from(b[at + 2] >> 2 & 3)];
        assert_ne!(b[at + 3] >> 6, 3, "stereo");
        (kbps, rate, (144_000 * kbps / rate + u32::from(b[at + 2] >> 1 & 1)) as usize)
    }

    #[test]
    fn an_mp3_is_titled_and_every_frame_has_the_bitrate_asked_for() {
        let d = crate::tempdir::TempDir::new("tangents-encode-mp3");
        for (own, written) in [(48_000, 48_000), (44_100, 44_100), (96_000, 48_000), (88_200, 44_100)] {
            let (from, _) = master(&d, own, 1.5);
            for (format, kbps) in [(Format::Mp3High, 320), (Format::Mp3Low, 160)] {
                let mut m = Master::open(&from).unwrap();
                let mut b = Vec::new();
                let brate = if kbps == 320 { Bitrate::Kbps320 } else { Bitrate::Kbps160 };
                mp3(&mut m, brate, format, "nächt 夜", &mut b, &mut |_| true).unwrap();
                assert_eq!(&b[..5], b"ID3\x03\x00");
                let tag = 10 + b[6..10].iter().fold(0usize, |n, x| n << 7 | usize::from(*x));
                assert_eq!(&b[10..14], b"TIT2");
                let title: Vec<u16> = b[23..tag].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                assert_eq!(String::from_utf16(&title).unwrap(), "nächt 夜");
                let (mut at, mut n) = (tag, 0);
                while at + 4 <= b.len() {
                    let (k, r, len) = frame(&b, at);
                    assert_eq!((k, r), (kbps, written));
                    (at, n) = (at + len, n + 1);
                }
                assert_eq!(at, b.len(), "whole frames to the end");
                let secs = f64::from(n) * 1152.0 / f64::from(written);
                assert!((1.5..1.62).contains(&secs), "{secs}");
            }
        }
    }

    #[test]
    fn a_converted_rate_joins_its_blocks_without_a_seam() {
        let d = crate::tempdir::TempDir::new("tangents-encode-rate");
        let (from, _) = master(&d, 96_000, 9.0);
        let mut m = Master::open(&from).unwrap();
        let mut l = Vec::new();
        for i in 0.. {
            let Some([a, b]) = m.block(i, 48_000) else { break };
            assert_eq!(a.len(), b.len());
            l.extend(a);
        }
        assert_eq!(l.len(), 9 * 48_000);
        for i in [4, 8].map(|s| s * 48_000).into_iter().flat_map(|s| s - 200..s + 200) {
            let want = 0.8 * (i as f64 * 440.0 * std::f64::consts::TAU / 48_000.0).sin() as f32;
            assert!((l[i] - want).abs() < 2e-3, "{i}: {} {want}", l[i]);
        }
    }

    #[test]
    fn aac_asks_the_system_for_a_constant_bitrate() {
        let args = |kbps| -> Vec<String> {
            let c = aac_command(Path::new("/a b/in.wav"), Path::new("/a b/out.m4a.part"), kbps, 48_000);
            assert_eq!(c.get_program(), AFCONVERT);
            c.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
        };
        assert_eq!(args(256), ["-f", "m4af", "-d", "aac@48000", "-s", "0", "-b", "256000", "-q", "127", "/a b/in.wav", "/a b/out.m4a.part"]);
        assert_eq!(args(128)[7], "128000");
        assert_eq!((Format::AacHigh.rate(96_000), Format::AacLow.rate(44_100), Format::AacLow.rate(32_000)), (48_000, 44_100, 48_000));
        assert_eq!((Format::Mp3Low.rate(32_000), Format::Aiff.rate(96_000)), (32_000, 96_000));
    }

    #[test]
    fn a_master_cut_off_gets_a_right_header_for_the_system() {
        let d = crate::tempdir::TempDir::new("tangents-encode-mend");
        let (from, x) = master(&d, 48_000, 0.2);
        let m = Master::open(&from).unwrap();
        let p = mended(&m, &from, &d.join("out.part")).unwrap().unwrap();
        let b = std::fs::read(&p).unwrap();
        assert_eq!(b[40..44], (x.len() as u32 * 4).to_le_bytes());
        assert_eq!(b[44..], std::fs::read(&from).unwrap()[44..]);
        assert_eq!(mended(&m, &p, &d.join("again.part")), Ok(None), "a right one is used as it is");
    }

    #[test]
    fn cancelled_or_failed_it_leaves_nothing() {
        let d = crate::tempdir::TempDir::new("tangents-encode-cancel");
        let (from, _) = master(&d, 48_000, 2.0);
        for f in [Format::Wav, Format::Aiff, Format::Mp3High] {
            let to = d.join(format!("out.{}", f.extension()));
            assert_eq!(export(f, &from, "x", &to, &mut |_| false), Err(CANCELLED.to_string()));
            assert!(!to.exists() && !part_of(&to).exists());
            assert!(export(f, &d.join("none.wav"), "x", &to, &mut |_| true).is_err());
        }
    }
}
