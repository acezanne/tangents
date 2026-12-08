//! tangents fork: the session record: what the main output plays, captured to a WAV file for as
//! long as it is on, through stops and starts of the transport.
//!
//! The audio thread hands each rendered block of the main mix (at the session rate, after the
//! main fader, without the metronome click) to a [`SessionTap`]: a preallocated lock-free ring
//! of interleaved stereo samples (the take recorder's ring). It never locks or allocates; frames
//! that do not fit are counted, and owed as silence so the file keeps its timing. A writer thread
//! ([`SessionCapture`]) streams the ring into a 32-bit float WAV, rewriting its header every
//! second so a crash leaves a playable file, and notes where sound begins and ends (for trimming
//! silence, [`copy_frames`]).
//!
//! The capture is at the session rate: when that changes (the device's rate changed and the
//! engine with it) the tap stops taking blocks and says so ([`SessionCapture::ended`]).

use crate::record::CaptureRing;
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

/// Seconds the ring holds.
const RING_SECONDS: usize = 8;
/// Above this (about -80 dBFS) a sample counts as sound, for trimming.
const LOUD: f32 = 1e-4;
const HEADER: u64 = 44;

/// The audio thread's side: what it writes each block into.
pub struct SessionTap {
    ring: CaptureRing,
    armed: AtomicBool,
    /// The session rate the capture runs at.
    rate: AtomicU32,
    /// The rate changed: the capture ended there.
    ended: AtomicBool,
    /// Frames offered while armed, and those lost to a full ring.
    frames: AtomicU64,
    dropped: AtomicU64,
    /// Samples owed as silence (the audio thread's only).
    owed: AtomicUsize,
}

impl SessionTap {
    /// A tap whose ring holds a few seconds at `rate`.
    pub fn new(rate: u32) -> SessionTap {
        SessionTap::with_capacity((rate.max(8000) as usize).saturating_mul(2 * RING_SECONDS))
    }

    /// A tap whose ring holds `samples` (stereo interleaved: frames × 2).
    pub fn with_capacity(samples: usize) -> SessionTap {
        SessionTap {
            ring: CaptureRing::new(samples),
            armed: AtomicBool::new(false),
            rate: AtomicU32::new(0),
            ended: AtomicBool::new(false),
            frames: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            owed: AtomicUsize::new(0),
        }
    }

    /// The audio thread: `n` frames of the main output `channels` (the first two; a mono one
    /// twice) at `rate`, less the click `click` summed into every channel. Real-time safe.
    pub fn write(&self, channels: &[Vec<f32>], n: usize, click: Option<&[f32]>, rate: u32) {
        if !self.armed.load(Ordering::Acquire) {
            return;
        }
        if rate != self.rate.load(Ordering::Relaxed) {
            self.ended.store(true, Ordering::Release);
            self.armed.store(false, Ordering::Release);
            return;
        }
        let Some(l) = channels.first() else { return };
        let r = channels.get(1).unwrap_or(l);
        let sample = |i: usize| {
            let (f, c) = (i / 2, if i.is_multiple_of(2) { l } else { r });
            let v = c.get(f).copied().unwrap_or(0.0) - click.and_then(|k| k.get(f)).copied().unwrap_or(0.0);
            if v.is_finite() { v } else { 0.0 }
        };
        let mut owed = self.owed.load(Ordering::Relaxed);
        owed -= self.ring.push(owed, |_| 0.0);
        let want = n * 2;
        let kept = if owed == 0 { self.ring.push(want, sample) } else { 0 };
        owed = owed.saturating_add(want - kept);
        self.owed.store(owed, Ordering::Relaxed);
        self.frames.fetch_add(n as u64, Ordering::Relaxed);
        self.dropped.fetch_add(((want - kept) / 2) as u64, Ordering::Relaxed);
    }

    /// Starts taking blocks at `rate` (the ring emptied, the counts at 0).
    fn arm(&self, rate: u32) {
        let mut scrap = Vec::new();
        self.ring.pop_all(&mut scrap);
        self.rate.store(rate, Ordering::Relaxed);
        self.ended.store(false, Ordering::Relaxed);
        self.frames.store(0, Ordering::Relaxed);
        self.dropped.store(0, Ordering::Relaxed);
        self.owed.store(0, Ordering::Relaxed);
        self.armed.store(true, Ordering::Release);
    }

    fn disarm(&self) {
        self.armed.store(false, Ordering::Release);
    }
}

/// A finished capture: its file, its length, where sound begins and ends, and the frames lost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Captured {
    pub path: PathBuf,
    pub frames: u64,
    /// The first and last frame (inclusive) above silence, if any.
    pub sound: Option<(u64, u64)>,
    /// Frames a full ring lost (written as silence).
    pub dropped: u64,
    pub rate: u32,
}

/// A capture while it runs: the tap it arms, and the thread writing its file.
pub struct SessionCapture {
    tap: Arc<SessionTap>,
    stop: Arc<AtomicBool>,
    writer: Option<std::thread::JoinHandle<Result<(u64, Option<(u64, u64)>), String>>>,
    path: PathBuf,
    rate: u32,
}

impl SessionCapture {
    /// Creates `path` (a new file) and captures what `tap` is given at `rate` into it.
    pub fn start(tap: Arc<SessionTap>, path: &Path, rate: u32) -> Result<SessionCapture, String> {
        let err = |e: std::io::Error| format!("{}: {e}", path.display());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(err)?;
        }
        let mut file = BufWriter::new(File::options().write(true).create_new(true).open(path).map_err(err)?);
        file.write_all(&header(rate, 0)).map_err(err)?;
        let stop = Arc::new(AtomicBool::new(false));
        tap.arm(rate);
        let (t, s, p) = (Arc::clone(&tap), Arc::clone(&stop), path.to_path_buf());
        let writer = std::thread::Builder::new().name("session writer".into()).spawn(move || write_capture(&t, &s, file, rate).map_err(|e| format!("{}: {e}", p.display())));
        match writer {
            Ok(w) => Ok(SessionCapture { tap, stop, writer: Some(w), path: path.to_path_buf(), rate }),
            Err(e) => {
                tap.disarm();
                Err(e.to_string())
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Seconds captured so far.
    pub fn seconds(&self) -> f64 {
        self.tap.frames.load(Ordering::Relaxed) as f64 / f64::from(self.rate.max(1))
    }

    /// Frames lost to a full ring so far.
    pub fn dropped(&self) -> u64 {
        self.tap.dropped.load(Ordering::Relaxed)
    }

    /// Whether the session rate changed, which ended the capture.
    pub fn ended(&self) -> bool {
        self.tap.ended.load(Ordering::Acquire)
    }

    /// Stops capturing and completes the file.
    pub fn finish(mut self) -> Result<Captured, String> {
        self.tap.disarm();
        self.stop.store(true, Ordering::Release);
        let (frames, sound) = match self.writer.take().map(std::thread::JoinHandle::join) {
            Some(Ok(r)) => r?,
            Some(Err(_)) => return Err("the session writer stopped unexpectedly".into()),
            None => (0, None),
        };
        Ok(Captured { path: self.path.clone(), frames, sound, dropped: self.tap.dropped.load(Ordering::Relaxed), rate: self.rate })
    }
}

impl Drop for SessionCapture {
    /// Dropped unfinished (the app quitting): the file is completed all the same.
    fn drop(&mut self) {
        self.tap.disarm();
        self.stop.store(true, Ordering::Release);
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
    }
}

/// The writer thread: drains the ring into `file` until told to stop, then drains it once more.
fn write_capture(tap: &SessionTap, stop: &AtomicBool, mut file: BufWriter<File>, rate: u32) -> std::io::Result<(u64, Option<(u64, u64)>)> {
    let mut buf: Vec<f32> = Vec::with_capacity(1 << 16);
    let mut bytes: Vec<u8> = Vec::with_capacity(1 << 18);
    let (mut frames, mut sound, mut since_header) = (0u64, None::<(u64, u64)>, 0u64);
    loop {
        let last = stop.load(Ordering::Acquire);
        buf.clear();
        tap.ring.pop_all(&mut buf);
        bytes.clear();
        for (i, f) in buf.as_chunks::<2>().0.iter().enumerate() {
            let at = frames + i as u64;
            if f.iter().any(|x| x.abs() > LOUD) {
                sound = Some(sound.map_or((at, at), |(a, _)| (a, at)));
            }
            for x in f {
                bytes.extend_from_slice(&x.to_le_bytes());
            }
        }
        file.write_all(&bytes)?;
        frames += (buf.len() / 2) as u64;
        since_header += (buf.len() / 2) as u64;
        if since_header >= u64::from(rate) || last {
            since_header = 0;
            file.flush()?;
            let f = file.get_mut();
            let end = f.stream_position()?;
            f.seek(SeekFrom::Start(0))?;
            f.write_all(&header(rate, frames))?;
            f.seek(SeekFrom::Start(end))?;
        }
        if last {
            file.flush()?;
            file.get_ref().sync_all()?;
            return Ok((frames, sound));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A 32-bit float stereo WAV header for `frames` frames at `rate`.
fn header(rate: u32, frames: u64) -> [u8; HEADER as usize] {
    let data = u32::try_from(frames.saturating_mul(8)).unwrap_or(u32::MAX - 36);
    let mut h = [0u8; HEADER as usize];
    let mut put = |at: usize, b: &[u8]| h[at..at + b.len()].copy_from_slice(b);
    put(0, b"RIFF");
    put(4, &data.saturating_add(36).to_le_bytes());
    put(8, b"WAVEfmt ");
    put(16, &16u32.to_le_bytes());
    put(20, &3u16.to_le_bytes());
    put(22, &2u16.to_le_bytes());
    put(24, &rate.to_le_bytes());
    put(28, &(rate.saturating_mul(8)).to_le_bytes());
    put(32, &8u16.to_le_bytes());
    put(34, &32u16.to_le_bytes());
    put(36, b"data");
    put(40, &data.to_le_bytes());
    h
}

/// Copies frames `range` (inclusive; none: all) of a capture at `src` to a new file `dst`.
pub fn copy_frames(src: &Path, dst: &Path, rate: u32, range: Option<(u64, u64)>) -> Result<u64, String> {
    let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let mut from = File::open(src).map_err(|e| err(src, e))?;
    let total = from.metadata().map_err(|e| err(src, e))?.len().saturating_sub(HEADER) / 8;
    let (a, b) = range.map_or((0, total), |(a, b)| (a.min(total), (b + 1).min(total)));
    let frames = b.saturating_sub(a);
    from.seek(SeekFrom::Start(HEADER + a * 8)).map_err(|e| err(src, e))?;
    let mut to = BufWriter::new(File::options().write(true).create_new(true).open(dst).map_err(|e| err(dst, e))?);
    to.write_all(&header(rate, frames)).map_err(|e| err(dst, e))?;
    let copied = std::io::copy(&mut from.take(frames * 8), &mut to).map_err(|e| err(dst, e))?;
    to.flush().map_err(|e| err(dst, e))?;
    to.get_ref().sync_all().map_err(|e| err(dst, e))?;
    Ok(copied / 8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(p: &Path) -> Vec<f32> {
        let b = std::fs::read(p).unwrap();
        assert_eq!(&b[0..4], b"RIFF");
        let n = u32::from_le_bytes([b[40], b[41], b[42], b[43]]) as usize;
        b[44..44 + n].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tangents-session-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_capture_is_what_was_played_less_the_click_and_trims() {
        let d = dir("plain");
        let tap = Arc::new(SessionTap::new(48_000));
        // Not armed: nothing taken.
        tap.write(&[vec![1.0; 4]], 4, None, 48_000);
        let cap = SessionCapture::start(Arc::clone(&tap), &d.join("s.wav"), 48_000).unwrap();
        let mut played = Vec::new();
        for block in 0..50usize {
            // Silence, sound, silence (stopped and started again in between: the blocks go on).
            let loud = (10..30).contains(&block);
            let l: Vec<f32> = (0..64).map(|i| if loud { ((block * 64 + i) as f32 * 0.01).sin() * 0.5 } else { 0.0 }).collect();
            let r: Vec<f32> = l.iter().map(|x| -x).collect();
            let click: Vec<f32> = vec![if block == 20 { 0.25 } else { 0.0 }; 64];
            let with_click: Vec<Vec<f32>> = vec![l.iter().zip(&click).map(|(a, c)| a + c).collect(), r.iter().zip(&click).map(|(a, c)| a + c).collect()];
            tap.write(&with_click, 64, Some(&click), 48_000);
            for (a, b) in l.iter().zip(&r) {
                played.extend([*a, *b]);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!((cap.seconds() - 50.0 * 64.0 / 48_000.0).abs() < 1e-9);
        let done = cap.finish().unwrap();
        assert_eq!((done.frames, done.dropped), (50 * 64, 0));
        let got = read(&done.path);
        assert_eq!(got.len(), played.len());
        assert!(got.iter().zip(&played).all(|(a, b)| (a - b).abs() < 1e-6), "what was played, without the click");
        let (a, b) = done.sound.unwrap();
        assert!((10 * 64..11 * 64).contains(&a) && (29 * 64..30 * 64).contains(&b), "{a} {b}");
        let trimmed = d.join("t.wav");
        assert_eq!(copy_frames(&done.path, &trimmed, 48_000, done.sound).unwrap(), b - a + 1);
        let want = &played[(a as usize) * 2..=(b as usize) * 2 + 1];
        let t = read(&trimmed);
        assert!(t.len() == want.len() && t.iter().zip(want).all(|(x, y)| (x - y).abs() < 1e-6));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_full_ring_counts_its_losses_and_keeps_the_timing() {
        let d = dir("full");
        // A ring of 256 samples (128 frames), written faster than the writer drains it.
        let tap = Arc::new(SessionTap::with_capacity(256));
        let cap = SessionCapture::start(Arc::clone(&tap), &d.join("s.wav"), 48_000).unwrap();
        for _ in 0..40 {
            tap.write(&[vec![0.5; 64], vec![0.5; 64]], 64, None, 48_000);
        }
        assert!(cap.dropped() > 0);
        let done = cap.finish().unwrap();
        assert!(done.dropped > 0 && done.frames <= 40 * 64, "{done:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_change_of_rate_ends_the_capture() {
        let d = dir("rate");
        let tap = Arc::new(SessionTap::new(48_000));
        let cap = SessionCapture::start(Arc::clone(&tap), &d.join("s.wav"), 48_000).unwrap();
        tap.write(&[vec![0.5; 64]], 64, None, 48_000);
        assert!(!cap.ended());
        tap.write(&[vec![0.5; 64]], 64, None, 44_100);
        tap.write(&[vec![0.5; 64]], 64, None, 44_100);
        assert!(cap.ended());
        let done = cap.finish().unwrap();
        assert_eq!(done.frames, 64, "the blocks at the new rate are not taken");
        // Dropped unfinished (quitting): the file is complete.
        let cap = SessionCapture::start(Arc::clone(&tap), &d.join("q.wav"), 48_000).unwrap();
        tap.write(&[vec![0.25; 64]], 64, None, 48_000);
        drop(cap);
        assert_eq!(read(&d.join("q.wav")).len(), 128);
        let _ = std::fs::remove_dir_all(&d);
    }
}
