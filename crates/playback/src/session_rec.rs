//! tangents fork: the session record: what the main output plays, captured to a WAV file for as
//! long as it is on, through stops and starts of the transport.
//!
//! The audio thread hands each rendered block of the main mix (at the session rate, before
//! main's mastering preview, without the metronome click: `MixEngine::captured`) to a [`SessionTap`]: a preallocated lock-free ring
//! of interleaved stereo samples (the take recorder's ring). It never locks or allocates; frames
//! that do not fit are counted, and owed as silence so the file keeps its timing. A writer thread
//! ([`SessionCapture`]) streams the ring into a WAV (32-bit float, or 24-bit: see below), rewriting its header every
//! second so a crash leaves a playable file, and notes where sound begins and ends (for trimming
//! silence, [`copy_frames`]).
//!
//! The capture is at the session rate: when that changes (the device's rate changed and the
//! engine with it) the tap stops taking blocks and says so ([`SessionCapture::ended`]).
//!
//! **Cued** ([`SessionCapture::start_cued`]): the tap waits, taking nothing, until the audio
//! thread next starts the loop over ([`SessionTap::cue`]: playback starting, or the loop
//! wrapping), and takes blocks from that block on, so the file starts exactly there. Loop wraps
//! after that are counted, with the frame each happened at. A capture may also keep a peak file
//! beside it: one byte per [`PEAK_FRAMES`] frames, the louder channel's peak (square root
//! scaled to 0…255), written as it goes, so a long file's picture needs no second read.
//!
//! **Listening** ([`Listen`], [`Listening`]): a file of this kind played back through the
//! output, added after the main mix (so never captured), streamed from disk by a reader thread
//! through a lock-free ring; a seek starts a new reader (a generation count tells the audio
//! thread to drop what the old one queued). The reader finds the samples by the file's chunks
//! ([`Form`]), so a file an export wrote (a bounce: a longer header) plays as well as a capture.
//!
//! **Kept with a pad** ([`SessionCapture::start_cued`] with a gain): the file is 24-bit, written
//! `gain` times what was tapped (a pad leaves headroom over full scale), and an emergency limiter
//! in the writer thread ([`Limiter`]) holds what would still not fit; [`Captured::limited`] says
//! whether it ever had to. Such a file is played through its mastering (see `crate::mastered`).

use crate::Driver;
use crate::mastered::{Mastered, Through};
use crate::record::CaptureRing;
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Seconds the ring holds.
const RING_SECONDS: usize = 8;
/// Above this (about -80 dBFS) a sample counts as sound, for trimming.
const LOUD: f32 = 1e-4;
pub(crate) const HEADER: u64 = 44;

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
    /// Waiting for the loop to start over (see [`SessionTap::cue`]); took its first block.
    cued: AtomicBool,
    begun: AtomicBool,
    /// Loop wraps since it began, and the frame the last one happened at.
    wraps: AtomicU64,
    last_wrap: AtomicU64,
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
            cued: AtomicBool::new(false),
            begun: AtomicBool::new(false),
            wraps: AtomicU64::new(0),
            last_wrap: AtomicU64::new(0),
        }
    }

    /// The audio thread: the loop starts over here (`wrap`: it wrapped; else playback started).
    /// A cued capture begins with the next block; a running one counts a wrap. Real-time safe.
    pub fn cue(&self, wrap: bool) {
        if self.cued.load(Ordering::Acquire) {
            if self.cued.swap(false, Ordering::AcqRel) {
                self.begun.store(true, Ordering::Release);
                self.armed.store(true, Ordering::Release);
            }
            return;
        }
        if wrap && self.armed.load(Ordering::Acquire) {
            self.last_wrap.store(self.frames.load(Ordering::Relaxed), Ordering::Relaxed);
            self.wraps.fetch_add(1, Ordering::AcqRel);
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

    /// The audio thread: whether it takes the next block.
    pub fn armed(&self) -> bool {
        self.armed.load(Ordering::Acquire)
    }

    /// Starts taking blocks at `rate` (the ring emptied, the counts at 0), now or (`cued`) from
    /// the next [`SessionTap::cue`].
    fn arm(&self, rate: u32, cued: bool) {
        let mut scrap = Vec::new();
        self.ring.pop_all(&mut scrap);
        self.rate.store(rate, Ordering::Relaxed);
        self.ended.store(false, Ordering::Relaxed);
        self.frames.store(0, Ordering::Relaxed);
        self.dropped.store(0, Ordering::Relaxed);
        self.owed.store(0, Ordering::Relaxed);
        self.wraps.store(0, Ordering::Relaxed);
        self.last_wrap.store(0, Ordering::Relaxed);
        self.begun.store(!cued, Ordering::Release);
        self.cued.store(cued, Ordering::Release);
        self.armed.store(!cued, Ordering::Release);
    }

    fn disarm(&self) {
        self.cued.store(false, Ordering::Release);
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
    /// The emergency limiter had to hold peaks (a 24-bit capture only).
    pub limited: bool,
}

/// What a writer thread comes back with: the frames, where sound begins and ends, whether peaks
/// were limited.
type Written = (u64, Option<(u64, u64)>, bool);

/// One byte of a peak file stands for this many frames.
pub const PEAK_FRAMES: u64 = 1024;

/// A capture while it runs: the tap it arms, and the thread writing its file.
pub struct SessionCapture {
    tap: Arc<SessionTap>,
    stop: Arc<AtomicBool>,
    writer: Option<std::thread::JoinHandle<Result<Written, String>>>,
    path: PathBuf,
    rate: u32,
}

impl SessionCapture {
    /// Creates `path` (a new file) and captures what `tap` is given at `rate` into it.
    pub fn start(tap: Arc<SessionTap>, path: &Path, rate: u32) -> Result<SessionCapture, String> {
        SessionCapture::open(tap, path, rate, None, false, None)
    }

    /// As [`SessionCapture::start`], from the loop's next start (see [`SessionTap::cue`]), with
    /// a peak file at `peaks` (see [`PEAK_FRAMES`]; of the sound as tapped). `gain`: a 24-bit file
    /// at that gain, its peaks limited if they must be (see the module notes); none: a float file.
    pub fn start_cued(tap: Arc<SessionTap>, path: &Path, rate: u32, peaks: Option<&Path>, gain: Option<f32>) -> Result<SessionCapture, String> {
        SessionCapture::open(tap, path, rate, peaks, true, gain)
    }

    fn open(tap: Arc<SessionTap>, path: &Path, rate: u32, peaks: Option<&Path>, cued: bool, gain: Option<f32>) -> Result<SessionCapture, String> {
        let err = |e: std::io::Error| format!("{}: {e}", path.display());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(err)?;
        }
        let mut file = BufWriter::new(File::options().write(true).create_new(true).open(path).map_err(err)?);
        file.write_all(&header(rate, 0, gain.is_some())).map_err(err)?;
        let peaks = match peaks {
            Some(p) => {
                Some(BufWriter::new(File::options().write(true).create(true).truncate(true).open(p).map_err(|e| format!("{}: {e}", p.display()))?))
            }
            None => None,
        };
        let stop = Arc::new(AtomicBool::new(false));
        tap.arm(rate, cued);
        let (t, s, p) = (Arc::clone(&tap), Arc::clone(&stop), path.to_path_buf());
        let writer = std::thread::Builder::new()
            .name("session writer".into())
            .spawn(move || write_capture(&t, &s, file, peaks, rate, gain).map_err(|e| format!("{}: {e}", p.display())));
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

    /// Frames captured so far (the file's clock: an event now lands at this frame).
    pub fn frames(&self) -> u64 {
        self.tap.frames.load(Ordering::Relaxed)
    }

    /// Whether the audio has begun to come (a cued capture: the loop has started over).
    pub fn begun(&self) -> bool {
        self.tap.begun.load(Ordering::Acquire)
    }

    /// Loop wraps since it began, and the frame of the last one.
    pub fn wraps(&self) -> (u64, u64) {
        (self.tap.wraps.load(Ordering::Acquire), self.tap.last_wrap.load(Ordering::Relaxed))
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
        let (frames, sound, limited) = match self.writer.take().map(std::thread::JoinHandle::join) {
            Some(Ok(r)) => r?,
            Some(Err(_)) => return Err("the session writer stopped unexpectedly".into()),
            None => (0, None, false),
        };
        Ok(Captured { path: self.path.clone(), frames, sound, dropped: self.tap.dropped.load(Ordering::Relaxed), rate: self.rate, limited })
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

/// A peak (0…1) as a peak file's byte.
fn peak_byte(p: f32) -> u8 {
    (p.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8
}

/// A peak file's byte as a peak (0…1).
pub fn peak_of(b: u8) -> f32 {
    let x = f32::from(b) / 255.0;
    x * x
}

/// Reads a peak file (empty when it is not there).
pub fn read_peaks(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_default()
}

/// The frames a capture file at `path` holds, from its size (a file a crash left: its header may
/// be a second behind).
pub fn frames_in(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len().saturating_sub(HEADER) / frame_bytes(path))
}

/// The bytes of one frame of the capture at `path`: 6 (24-bit), else 8 (float).
pub fn frame_bytes(path: &Path) -> u64 {
    let mut h = [0u8; HEADER as usize];
    let read = File::open(path).and_then(|mut f| f.read_exact(&mut h));
    if read.is_ok() && h[34..36] == 24u16.to_le_bytes() { 6 } else { 8 }
}

/// The most a 24-bit sample holds.
const FULL: f32 = 8_388_607.0 / 8_388_608.0;

/// The emergency limiter: exactly transparent until a frame would not fit in the file, then its
/// gain drops at once (both sides together) and comes back over about a tenth of a second.
struct Limiter {
    gain: f32,
    back: f32,
    engaged: bool,
}

impl Limiter {
    fn new(rate: u32) -> Limiter {
        Limiter { gain: 1.0, back: 1.0 - (-1.0 / (0.03 * rate.max(1) as f32)).exp(), engaged: false }
    }

    fn frame(&mut self, f: [f32; 2]) -> [f32; 2] {
        if self.gain < 1.0 {
            self.gain += (1.0 - self.gain) * self.back;
            if self.gain > 0.9999 {
                self.gain = 1.0;
            }
        }
        let peak = f[0].abs().max(f[1].abs());
        if peak * self.gain > FULL {
            self.gain = FULL / peak;
            self.engaged = true;
        }
        if self.gain < 1.0 { f.map(|x| x * self.gain) } else { f }
    }
}

/// `x` (within full scale) as a 24-bit sample's bytes.
fn bytes24(x: f32) -> [u8; 3] {
    let b = ((f64::from(x) * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32).to_le_bytes();
    [b[0], b[1], b[2]]
}

/// The writer thread: drains the ring into `file` (and the peaks into `peaks`) until told to
/// stop, then drains it once more.
fn write_capture(
    tap: &SessionTap,
    stop: &AtomicBool,
    mut file: BufWriter<File>,
    mut peaks: Option<BufWriter<File>>,
    rate: u32,
    gain: Option<f32>,
) -> std::io::Result<Written> {
    let mut limiter = Limiter::new(rate);
    let mut buf: Vec<f32> = Vec::with_capacity(1 << 16);
    let mut bytes: Vec<u8> = Vec::with_capacity(1 << 18);
    let mut peak_bytes: Vec<u8> = Vec::with_capacity(1 << 10);
    let (mut frames, mut sound, mut since_header) = (0u64, None::<(u64, u64)>, 0u64);
    let mut peak = 0.0f32;
    loop {
        let last = stop.load(Ordering::Acquire);
        buf.clear();
        tap.ring.pop_all(&mut buf);
        bytes.clear();
        peak_bytes.clear();
        for (i, f) in buf.as_chunks::<2>().0.iter().enumerate() {
            let at = frames + i as u64;
            if f.iter().any(|x| x.abs() > LOUD) {
                sound = Some(sound.map_or((at, at), |(a, _)| (a, at)));
            }
            peak = peak.max(f[0].abs()).max(f[1].abs());
            match gain {
                Some(g) => limiter.frame(f.map(|x| x * g)).iter().for_each(|x| bytes.extend_from_slice(&bytes24(*x))),
                None => f.iter().for_each(|x| bytes.extend_from_slice(&x.to_le_bytes())),
            }
            if (at + 1).is_multiple_of(PEAK_FRAMES) {
                peak_bytes.push(peak_byte(peak));
                peak = 0.0;
            }
        }
        file.write_all(&bytes)?;
        frames += (buf.len() / 2) as u64;
        since_header += (buf.len() / 2) as u64;
        if last && !frames.is_multiple_of(PEAK_FRAMES) {
            peak_bytes.push(peak_byte(peak));
        }
        if let Some(p) = &mut peaks {
            p.write_all(&peak_bytes)?;
        }
        if since_header >= u64::from(rate) || last {
            since_header = 0;
            file.flush()?;
            let f = file.get_mut();
            let end = f.stream_position()?;
            f.seek(SeekFrom::Start(0))?;
            f.write_all(&header(rate, frames, gain.is_some()))?;
            f.seek(SeekFrom::Start(end))?;
            if let Some(p) = &mut peaks {
                p.flush()?;
            }
        }
        if last {
            file.flush()?;
            file.get_ref().sync_all()?;
            if let Some(p) = &mut peaks {
                p.flush()?;
            }
            return Ok((frames, sound, limiter.engaged));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Seconds the listening ring holds.
const LISTEN_SECONDS: usize = 2;
/// The most a listening reader reads at once, in samples.
const LISTEN_CHUNK: usize = 1 << 14;

/// A capture file played back through the output (see the module notes): the audio thread's side.
pub struct Listen {
    ring: CaptureRing,
    on: AtomicBool,
    /// The reader generation asked for, and the one the audio thread serves.
    want: AtomicU64,
    have: AtomicU64,
    /// Frames played in the generation served.
    played: AtomicU64,
}

impl Listen {
    pub fn new(rate: u32) -> Listen {
        Listen {
            ring: CaptureRing::new((rate.max(8000) as usize).saturating_mul(2 * LISTEN_SECONDS)),
            on: AtomicBool::new(false),
            want: AtomicU64::new(0),
            have: AtomicU64::new(0),
            played: AtomicU64::new(0),
        }
    }

    /// The audio thread: what the reader queued, added to `out` (interleaved, `channels` wide;
    /// the file's left and right to the first two, both to a mono output). Real-time safe.
    pub fn mix_into(&self, out: &mut [f32], channels: usize) {
        let want = self.want.load(Ordering::Acquire);
        if want != self.have.load(Ordering::Relaxed) {
            self.ring.clear();
            self.played.store(0, Ordering::Relaxed);
            self.have.store(want, Ordering::Release);
        }
        if !self.on.load(Ordering::Acquire) {
            return;
        }
        let ch = channels.max(1);
        let frames = out.len() / ch;
        let n = self.ring.pop_with(frames * 2, |i, v| {
            let (f, side) = (i / 2, i % 2);
            let at = if ch == 1 { f } else { f * ch + side };
            if let Some(x) = out.get_mut(at) {
                *x += if ch == 1 { 0.5 * v } else { v };
            }
        });
        self.played.fetch_add((n / 2) as u64, Ordering::AcqRel);
    }
}

/// The part of what is listened to that playback goes round (`round`), or ends after: frames
/// `from` to `to`. Started before it, playback goes into it; started at or past its end, it
/// plays on to the end of the file as if there were none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lap {
    pub from: u64,
    pub to: u64,
    pub round: bool,
}

impl Lap {
    /// Whether a playback begun at frame `start` meets it.
    pub fn holds(self, start: u64) -> bool {
        self.from < self.to && start < self.to
    }

    /// Where a playhead begun at frame `start` is `moved` frames later.
    pub fn at(self, start: u64, moved: u64) -> u64 {
        let p = start.saturating_add(moved);
        if !self.holds(start) || p < self.to {
            p
        } else if self.round {
            self.from + (p - self.to) % (self.to - self.from)
        } else {
            self.to
        }
    }
}

/// A capture file being listened to (see [`Listen`]): its reader thread. Dropped, it stops.
pub struct Listening {
    listen: Arc<Listen>,
    stop: Arc<AtomicBool>,
    reader: Option<std::thread::JoinHandle<()>>,
    generation: u64,
    from: u64,
    total: u64,
    /// What it goes round or ends after (one it met when it began).
    lap: Option<Lap>,
}

impl Listening {
    /// Plays the WAV file at `path` through `listen` from frame `from`: a capture, or a file
    /// written elsewhere (a bounce: its samples are found by its chunks, see [`Form`]). A file
    /// this cannot play is refused, never played as noise.
    pub fn start(listen: &Arc<Listen>, path: &Path, from: u64) -> Result<Listening, String> {
        Listening::start_lap(listen, path, from, None)
    }

    /// As [`Listening::start`], round `lap` or to its end (see [`Lap`]).
    pub fn start_lap(listen: &Arc<Listen>, path: &Path, from: u64, lap: Option<Lap>) -> Result<Listening, String> {
        let err = |e: std::io::Error| format!("{}: {e}", path.display());
        let mut file = File::open(path).map_err(err)?;
        let form = Form::of(&mut file).map_err(|e| format!("{}: {e}", path.display()))?;
        let total = form.frames;
        let from = from.min(total);
        let lap = lap.map(|l| Lap { to: l.to.min(total), ..l }).filter(|l| l.holds(from));
        file.seek(SeekFrom::Start(form.data + from * form.frame_bytes())).map_err(err)?;
        Listening::read(listen, (from, total, lap), move |l, s, generation| read_into(l, s, file, generation, (from, total, lap), form))
    }

    /// As [`Listening::start`], a 24-bit capture through its mastering (see [`Through`]): little is
    /// queued ahead, so a change of its settings is heard at once.
    pub fn start_through(listen: &Arc<Listen>, path: &Path, from: u64, through: &Through) -> Result<Listening, String> {
        Listening::start_through_lap(listen, path, from, through, None)
    }

    /// As [`Listening::start_through`], round `lap` or to its end (see [`Lap`]): the effects run
    /// on over the seam, as they would over a cut.
    pub fn start_through_lap(listen: &Arc<Listen>, path: &Path, from: u64, through: &Through, lap: Option<Lap>) -> Result<Listening, String> {
        let mastered = Mastered::open_lap(path, from, through, lap)?;
        let at = (mastered.from(), mastered.total(), mastered.lap());
        Listening::read(listen, at, move |l, s, generation| read_mastered(l, s, mastered, generation))
    }

    /// Plays what `driver` renders through `listen`, `total` frames of it at the output's rate
    /// (the driver's player is the caller's: its transport started where this is to begin, its
    /// device rate the output's). Little is queued ahead, so an edit of what it plays is heard
    /// at once. [`Listening::position`] counts from 0.
    pub fn start_driven(listen: &Arc<Listen>, driver: Arc<Mutex<Driver>>, total: u64, rate: u32) -> Result<Listening, String> {
        Listening::read(listen, (0, total, None), move |l, s, generation| read_driven(l, s, &driver, generation, total, rate))
    }

    fn read(
        listen: &Arc<Listen>,
        (from, total, lap): (u64, u64, Option<Lap>),
        read: impl FnOnce(&Listen, &AtomicBool, u64) + Send + 'static,
    ) -> Result<Listening, String> {
        let generation = listen.want.fetch_add(1, Ordering::AcqRel) + 1;
        listen.on.store(true, Ordering::Release);
        let stop = Arc::new(AtomicBool::new(false));
        let (l, s) = (Arc::clone(listen), Arc::clone(&stop));
        let reader = std::thread::Builder::new()
            .name("session listen".into())
            .spawn(move || read(&l, &s, generation))
            .map_err(|e| e.to_string())?;
        Ok(Listening { listen: Arc::clone(listen), stop, reader: Some(reader), generation, from, total, lap })
    }

    /// The frame being heard (the audio thread's count of what it played; round a lap, where
    /// in it).
    pub fn position(&self) -> u64 {
        let served = self.listen.have.load(Ordering::Acquire) == self.generation;
        let played = if served { self.listen.played.load(Ordering::Acquire) } else { 0 };
        self.lap.map_or(self.from.saturating_add(played), |l| l.at(self.from, played)).min(self.total)
    }

    /// The file's length in frames.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Played to its end, or to its lap's (never while it goes round one).
    pub fn finished(&self) -> bool {
        match self.lap {
            Some(l) if l.round => false,
            Some(l) => self.position() >= l.to,
            None => self.position() >= self.total,
        }
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if self.listen.want.load(Ordering::Acquire) == self.generation {
            self.listen.on.store(false, Ordering::Release);
        }
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
    }
}

/// How a WAV file keeps its samples, and where (read from its chunks: a file an export wrote has
/// more of a header than a capture's [`HEADER`] bytes, and a float one a `fact` chunk before its
/// samples).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Form {
    /// The byte its samples start at, and the frames it holds.
    data: u64,
    frames: u64,
    /// 1 or 2.
    channels: usize,
    /// Bytes of one sample (2, 3 or 4), and whether they are floats.
    width: usize,
    float: bool,
}

impl Form {
    fn frame_bytes(&self) -> u64 {
        (self.channels * self.width) as u64
    }

    /// Reads `file`'s chunks up to its samples (the file is left there).
    fn of(file: &mut File) -> Result<Form, String> {
        let io = |e: std::io::Error| e.to_string();
        let len = file.metadata().map_err(io)?.len();
        let mut head = [0u8; 12];
        file.seek(SeekFrom::Start(0)).map_err(io)?;
        file.read_exact(&mut head).map_err(|_| "not a WAV file".to_string())?;
        if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
            return Err("not a WAV file".into());
        }
        let u16_at = |b: &[u8], at: usize| b.get(at..at + 2).map_or(0, |v| u16::from_le_bytes([v[0], v[1]]));
        let mut at = 12u64;
        let mut fmt: Option<(u16, usize, usize)> = None;
        loop {
            let mut chunk = [0u8; 8];
            file.seek(SeekFrom::Start(at)).map_err(io)?;
            file.read_exact(&mut chunk).map_err(|_| "a WAV file without samples".to_string())?;
            let size = u64::from(u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
            let body = at + 8;
            match &chunk[0..4] {
                b"fmt " => {
                    let mut f = [0u8; 40];
                    let n = usize::try_from(size).unwrap_or(usize::MAX).min(f.len());
                    file.read_exact(&mut f[..n]).map_err(io)?;
                    // (An extensible format names its samples in its sub-format.)
                    let tag = if u16_at(&f, 0) == 0xFFFE && n >= 26 { u16_at(&f, 24) } else { u16_at(&f, 0) };
                    fmt = Some((tag, usize::from(u16_at(&f, 2)), usize::from(u16_at(&f, 14))));
                }
                b"data" => {
                    let (tag, channels, bits) = fmt.ok_or("a WAV file without a format")?;
                    let (float, width) = match (tag, bits) {
                        (3, 32) => (true, 4),
                        (1, 16 | 24 | 32) => (false, bits / 8),
                        _ => return Err(format!("its samples cannot be played here (format {tag}, {bits} bits)")),
                    };
                    if !(1..=2).contains(&channels) {
                        return Err(format!("{channels} channels cannot be played here"));
                    }
                    // A capture a crash left has a header a second behind: its size is the file's.
                    let rest = len.saturating_sub(body);
                    let held = if body == HEADER || size > rest { rest } else { size };
                    return Ok(Form { data: body, frames: held / (channels * width) as u64, channels, width, float });
                }
                _ => {}
            }
            at = body + size + (size & 1);
        }
    }

    /// The sample kept in `b` (its `width` bytes).
    fn sample(&self, b: &[u8]) -> f32 {
        match (self.float, b) {
            (true, [a, b, c, d]) => f32::from_le_bytes([*a, *b, *c, *d]),
            (false, [a, b]) => f32::from(i16::from_le_bytes([*a, *b])) / 32_768.0,
            (false, [a, b, c]) => (i32::from_le_bytes([0, *a, *b, *c]) >> 8) as f32 / 8_388_608.0,
            (false, [a, b, c, d]) => i32::from_le_bytes([*a, *b, *c, *d]) as f32 / 2_147_483_648.0,
            _ => 0.0,
        }
    }
}

/// The reader: `file`'s frames (kept as `form` says) from `at` to its end, or round its lap or
/// to the lap's end, into the ring, once the audio thread serves its generation, as room frees
/// up. A mono file goes to both sides.
fn read_into(listen: &Listen, stop: &AtomicBool, mut file: File, generation: u64, (mut at, total, lap): (u64, u64, Option<Lap>), form: Form) {
    let (width, channels) = (form.width, form.channels);
    let mut bytes = vec![0u8; LISTEN_CHUNK * 4];
    let end = lap.map_or(total, |l| l.to);
    while !stop.load(Ordering::Acquire) {
        if at >= end {
            // Round the lap: on from its start.
            let Some(l) = lap.filter(|l| l.round) else { return };
            if file.seek(SeekFrom::Start(form.data + l.from * form.frame_bytes())).is_err() {
                return;
            }
            at = l.from;
        }
        let left = end - at;
        if listen.have.load(Ordering::Acquire) != generation {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        let room = listen.ring.room() & !1;
        if room < 1024 {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        let frames = (room.min(LISTEN_CHUNK) / 2).min(usize::try_from(left).unwrap_or(usize::MAX));
        let Some(chunk) = bytes.get_mut(..frames * channels * width) else { return };
        if file.read_exact(chunk).is_err() {
            return;
        }
        let pushed = listen.ring.push(frames * 2, |i| {
            let at = if channels == 1 { i / 2 } else { i } * width;
            chunk.get(at..at + width).map_or(0.0, |b| form.sample(b))
        });
        // (What the ring did not take is read again.)
        let taken = (pushed / 2) as u64;
        if taken < frames as u64 && file.seek(SeekFrom::Start(form.data + (at + taken) * form.frame_bytes())).is_err() {
            return;
        }
        at += taken;
    }
}

/// Seconds of a mastered capture queued ahead.
const AHEAD_SECONDS: f64 = 0.15;

/// As [`read_into`], through the mastering.
fn read_mastered(listen: &Listen, stop: &AtomicBool, mut m: Mastered, generation: u64) {
    let ahead = (f64::from(m.rate()) * AHEAD_SECONDS) as usize * 2;
    let mut out: Vec<f32> = Vec::new();
    while !stop.load(Ordering::Acquire) {
        if listen.have.load(Ordering::Acquire) != generation {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        if listen.ring.queued() >= ahead {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        if !matches!(m.next(&mut out), Ok(true)) {
            return;
        }
        listen.ring.push(out.len(), |i| out.get(i).copied().unwrap_or(0.0));
    }
}

/// Frames a driven player renders at once.
const DRIVEN_BLOCK: usize = 256;

/// As [`read_mastered`], what `driver` renders: `left` frames, in blocks as a device asks for.
fn read_driven(listen: &Listen, stop: &AtomicBool, driver: &Mutex<Driver>, generation: u64, mut left: u64, rate: u32) {
    let ahead = (f64::from(rate) * AHEAD_SECONDS) as usize * 2;
    let mut out = vec![0.0f32; DRIVEN_BLOCK * 2];
    while left > 0 && !stop.load(Ordering::Acquire) {
        if listen.have.load(Ordering::Acquire) != generation {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        if listen.ring.queued() >= ahead {
            std::thread::sleep(Duration::from_millis(3));
            continue;
        }
        let frames = DRIVEN_BLOCK.min(usize::try_from(left).unwrap_or(usize::MAX));
        let Some(block) = out.get_mut(..frames * 2) else { return };
        block.fill(0.0);
        driver.lock().unwrap_or_else(PoisonError::into_inner).render_into(block);
        listen.ring.push(block.len(), |i| block.get(i).copied().unwrap_or(0.0));
        left -= frames as u64;
    }
}

/// A stereo WAV header for `frames` frames at `rate`: 24-bit (`pcm24`) or 32-bit float.
pub(crate) fn header(rate: u32, frames: u64, pcm24: bool) -> [u8; HEADER as usize] {
    let (frame, format, bits) = if pcm24 { (6u16, 1u16, 24u16) } else { (8, 3, 32) };
    let data = u32::try_from(frames.saturating_mul(u64::from(frame))).unwrap_or(u32::MAX - 36);
    let mut h = [0u8; HEADER as usize];
    let mut put = |at: usize, b: &[u8]| h[at..at + b.len()].copy_from_slice(b);
    put(0, b"RIFF");
    put(4, &data.saturating_add(36).to_le_bytes());
    put(8, b"WAVEfmt ");
    put(16, &16u32.to_le_bytes());
    put(20, &format.to_le_bytes());
    put(22, &2u16.to_le_bytes());
    put(24, &rate.to_le_bytes());
    put(28, &(rate.saturating_mul(u32::from(frame))).to_le_bytes());
    put(32, &frame.to_le_bytes());
    put(34, &bits.to_le_bytes());
    put(36, b"data");
    put(40, &data.to_le_bytes());
    h
}

/// Copies frames `range` (inclusive; none: all) of a capture at `src` to a new file `dst`.
pub fn copy_frames(src: &Path, dst: &Path, rate: u32, range: Option<(u64, u64)>) -> Result<u64, String> {
    let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let mut from = File::open(src).map_err(|e| err(src, e))?;
    let size = frame_bytes(src);
    let total = from.metadata().map_err(|e| err(src, e))?.len().saturating_sub(HEADER) / size;
    let (a, b) = range.map_or((0, total), |(a, b)| (a.min(total), (b + 1).min(total)));
    let frames = b.saturating_sub(a);
    from.seek(SeekFrom::Start(HEADER + a * size)).map_err(|e| err(src, e))?;
    let mut to = BufWriter::new(File::options().write(true).create_new(true).open(dst).map_err(|e| err(dst, e))?);
    to.write_all(&header(rate, frames, size == 6)).map_err(|e| err(dst, e))?;
    let copied = std::io::copy(&mut from.take(frames * size), &mut to).map_err(|e| err(dst, e))?;
    to.flush().map_err(|e| err(dst, e))?;
    to.get_ref().sync_all().map_err(|e| err(dst, e))?;
    Ok(copied / size)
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
            let with_click: Vec<Vec<f32>> =
                vec![l.iter().zip(&click).map(|(a, c)| a + c).collect(), r.iter().zip(&click).map(|(a, c)| a + c).collect()];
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

    #[test]
    fn a_cued_capture_begins_at_the_cue_and_counts_wraps_with_peaks() {
        let d = dir("cued");
        let tap = Arc::new(SessionTap::new(48_000));
        let cap = SessionCapture::start_cued(Arc::clone(&tap), &d.join("m.wav"), 48_000, Some(&d.join("m.peaks")), None).unwrap();
        // Before the cue nothing is taken; the loop wrapping begins it.
        tap.write(&[vec![0.9; 64]], 64, None, 48_000);
        assert!(!cap.begun() && cap.frames() == 0);
        tap.cue(true);
        assert!(cap.begun() && cap.wraps().0 == 0, "the wrap that begins it is not a pass");
        tap.write(&[vec![0.9; 64]], 64, None, 48_000);
        assert_eq!(cap.frames(), 64);
        let tap2 = Arc::new(SessionTap::new(48_000));
        let cap2 = SessionCapture::start_cued(Arc::clone(&tap2), &d.join("n.wav"), 48_000, Some(&d.join("n.peaks")), None).unwrap();
        tap2.write(&[vec![0.9; 64]], 64, None, 48_000);
        assert!(!cap2.begun() && cap2.frames() == 0, "nothing before the cue");
        tap2.cue(false);
        assert!(cap2.begun());
        for _ in 0..40 {
            tap2.write(&[vec![0.25; 64], vec![-0.5; 64]], 64, None, 48_000);
        }
        tap2.cue(true);
        tap2.write(&[vec![0.25; 64]], 64, None, 48_000);
        tap2.cue(true);
        assert_eq!(cap2.wraps(), (2, 41 * 64));
        let done = cap2.finish().unwrap();
        assert_eq!(done.frames, 41 * 64);
        assert_eq!(frames_in(&d.join("n.wav")), 41 * 64);
        let peaks = read_peaks(&d.join("n.peaks"));
        assert_eq!(peaks.len() as u64, (41 * 64u64).div_ceil(PEAK_FRAMES));
        assert!((peak_of(peaks[0]) - 0.5).abs() < 0.01, "the louder channel: {}", peak_of(peaks[0]));
        drop(cap);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// What `listen` plays of the file at `path` from frame `from`: the first `frames` frames.
    fn heard(path: &Path, from: u64, frames: usize) -> Vec<f32> {
        heard_lap(path, from, frames, None)
    }

    fn heard_lap(path: &Path, from: u64, frames: usize, lap: Option<Lap>) -> Vec<f32> {
        let listen = Arc::new(Listen::new(48_000));
        let empty = listen.ring.room();
        let _l = Listening::start_lap(&listen, path, from, lap).unwrap();
        listen.mix_into(&mut [0.0; 2], 2);
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while empty - listen.ring.room() < frames * 2 && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut out = vec![0.0f32; frames * 2];
        listen.mix_into(&mut out, 2);
        out
    }

    /// A WAV file as an export writes it: `fmt` as given, then (`fact`) a fact chunk, an odd-sized
    /// chunk of something else, and the samples.
    fn wav(path: &Path, tag: u16, channels: u16, bits: u16, fact: bool, data: &[u8]) {
        let mut body = Vec::new();
        let mut chunk = |id: &[u8; 4], b: &[u8]| {
            body.extend_from_slice(id);
            body.extend_from_slice(&(b.len() as u32).to_le_bytes());
            body.extend_from_slice(b);
            body.extend(std::iter::repeat_n(0, b.len() % 2));
        };
        let align = channels * bits / 8;
        let mut fmt = Vec::new();
        for v in [tag, channels] {
            fmt.extend(v.to_le_bytes());
        }
        fmt.extend(48_000u32.to_le_bytes());
        fmt.extend((48_000 * u32::from(align)).to_le_bytes());
        for v in [align, bits] {
            fmt.extend(v.to_le_bytes());
        }
        if fact {
            fmt.extend(0u16.to_le_bytes());
        }
        chunk(b"fmt ", &fmt);
        if fact {
            chunk(b"fact", &(data.len() as u32 / u32::from(align)).to_le_bytes());
            chunk(b"note", b"odd");
        }
        chunk(b"data", data);
        let mut file = b"RIFF".to_vec();
        file.extend((body.len() as u32 + 4).to_le_bytes());
        file.extend(b"WAVE");
        file.extend(body);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, file).unwrap();
    }

    /// Round a lap the file is heard on from the lap's start, and the playhead is where the
    /// sound is; without going round it ends at the lap's end; begun past it, it plays on.
    #[test]
    fn listening_goes_round_a_lap_or_ends_at_its_end() {
        let d = dir("listen-lap");
        let frames = 1000usize;
        // Every frame its own number, both sides.
        let x: Vec<u8> = (0..frames).flat_map(|i| [i as f32, i as f32]).flat_map(f32::to_le_bytes).collect();
        wav(&d.join("f.wav"), 3, 2, 32, true, &x);
        let lefts = |v: Vec<f32>| v.iter().step_by(2).map(|x| *x as usize).collect::<Vec<_>>();
        let round = Lap { from: 200, to: 264, round: true };
        // Into the lap from before it, then round it.
        let got = lefts(heard_lap(&d.join("f.wav"), 150, 300, Some(round)));
        let want: Vec<usize> = (150..264).chain((200..264).cycle()).take(300).collect();
        assert_eq!(got, want);
        // The playhead: where the sound is.
        assert_eq!([0, 113, 114, 114 + 64 + 3].map(|moved| round.at(150, moved)), [150, 263, 200, 203]);
        // To the lap's end and no further.
        let listen = Arc::new(Listen::new(48_000));
        let l = Listening::start_lap(&listen, &d.join("f.wav"), 150, Some(Lap { round: false, ..round })).unwrap();
        let (mut out, mut all) = (vec![0.0f32; 128], Vec::new());
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !l.finished() && std::time::Instant::now() < until {
            let at = l.position();
            out.fill(0.0);
            listen.mix_into(&mut out, 2);
            let n = (l.position() - at) as usize;
            all.extend_from_slice(&out[..n * 2]);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!((l.position(), lefts(all)), (264, (150..264).collect::<Vec<_>>()));
        // Begun past a lap: on to the end of the file, as without one.
        assert_eq!(lefts(heard_lap(&d.join("f.wav"), 900, 100, Some(round))), (900..1000).collect::<Vec<_>>());
        let past = Listening::start_lap(&listen, &d.join("f.wav"), 900, Some(round)).unwrap();
        assert_eq!((round.at(900, 50), past.finished()), (950, false));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn listening_finds_the_samples_of_a_file_written_elsewhere() {
        let d = dir("listen-forms");
        let frames = 2000usize;
        let x: Vec<f32> = (0..frames * 2).map(|i| ((i / 2) as f32 * 0.02).sin() * if i % 2 == 0 { 0.5 } else { -0.25 }).collect();
        let near = |a: &[f32], b: &[f32], tol: f32| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= tol);
        // A float file with more of a header than a capture's (a bounce): its samples, not its header's tail.
        let floats: Vec<u8> = x.iter().flat_map(|v| v.to_le_bytes()).collect();
        wav(&d.join("f.wav"), 3, 2, 32, true, &floats);
        assert_eq!(heard(&d.join("f.wav"), 100, 512), x[200..200 + 1024]);
        let all = Listening::start(&Arc::new(Listen::new(48_000)), &d.join("f.wav"), 0).unwrap();
        assert_eq!(all.total(), frames as u64);
        // Whole-number files, and a mono one on both sides.
        let i16s: Vec<u8> = x.iter().flat_map(|v| ((v * 32_767.0) as i16).to_le_bytes()).collect();
        wav(&d.join("16.wav"), 1, 2, 16, false, &i16s);
        assert!(near(&heard(&d.join("16.wav"), 100, 512), &x[200..200 + 1024], 1e-4));
        let i24s: Vec<u8> = x.iter().flat_map(|v| ((v * 8_388_607.0) as i32).to_le_bytes().into_iter().take(3)).collect();
        wav(&d.join("24.wav"), 1, 2, 24, true, &i24s);
        assert!(near(&heard(&d.join("24.wav"), 100, 512), &x[200..200 + 1024], 1e-6));
        let mono: Vec<u8> = x.iter().step_by(2).flat_map(|v| v.to_le_bytes()).collect();
        wav(&d.join("m.wav"), 3, 1, 32, true, &mono);
        let both: Vec<f32> = x[200..200 + 1024].iter().step_by(2).flat_map(|v| [*v, *v]).collect();
        assert_eq!(heard(&d.join("m.wav"), 100, 512), both);
        // What cannot be played is refused, not played as noise.
        wav(&d.join("8.wav"), 1, 2, 8, false, &[0; 64]);
        wav(&d.join("6ch.wav"), 3, 6, 32, true, &[0; 96]);
        std::fs::write(d.join("no.wav"), b"not a wave file at all").unwrap();
        for f in ["8.wav", "6ch.wav", "no.wav"] {
            assert!(Listening::start(&Arc::new(Listen::new(48_000)), &d.join(f), 0).is_err(), "{f}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn listening_plays_what_a_driven_player_renders_and_ends_with_it() {
        use soundcraft_model::{ChannelFormat, Clip, Session, SourceAudio, SourceId, TrackKind};
        // A click at frame 1500 of a session, played from frame 1000 for 2000 frames.
        let mut s = Session::default();
        s.edit.click = false;
        let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
        let mut x = vec![0.0f32; 48_000];
        x[1500] = 1.0;
        s.pool.insert(SourceId(5), Arc::new(SourceAudio::new(craft_audio::AudioBuffer { sample_rate: 48_000, channels: vec![x] })));
        let id = s.new_clip_id();
        s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(id, "click", SourceId(5), 0, 0, 48_000));
        let (player, driver) = crate::Player::driven(Arc::new(s));
        player.play(1000, None, None);
        let listen = Arc::new(Listen::new(48_000));
        let l = Listening::start_driven(&listen, Arc::new(Mutex::new(driver)), 2000, 48_000).unwrap();
        let mut heard = Vec::new();
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while !l.finished() && std::time::Instant::now() < until {
            let mut out = vec![0.0f32; 2 * 64];
            let before = l.position();
            listen.mix_into(&mut out, 2);
            let got = (l.position() - before) as usize;
            heard.extend_from_slice(&out[..got * 2]);
            if got == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert!(l.finished() && heard.len() == 4000, "{} samples", heard.len());
        let loud: Vec<usize> = heard.chunks(2).enumerate().filter(|(_, f)| f[0].abs() > 0.25).map(|(i, _)| i).collect();
        assert_eq!(loud, [500], "the click, where the transport has it");
    }

    #[test]
    fn listening_plays_the_file_from_a_frame_and_a_seek_drops_the_old_queue() {
        let d = dir("listen");
        let tap = Arc::new(SessionTap::new(48_000));
        let cap = SessionCapture::start(Arc::clone(&tap), &d.join("m.wav"), 48_000).unwrap();
        let ramp: Vec<f32> = (0..4096).map(|i| i as f32 / 4096.0).collect();
        tap.write(&[ramp.clone(), ramp.clone()], 4096, None, 48_000);
        let done = cap.finish().unwrap();
        let listen = Arc::new(Listen::new(48_000));
        let mut out = vec![0.0f32; 2 * 256];
        let empty = listen.ring.room();
        // The audio thread serves the new generation, then the reader fills the ring.
        let l = Listening::start(&listen, &done.path, 1000).unwrap();
        listen.mix_into(&mut out, 2);
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while listen.ring.room() == empty && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
        }
        out.iter_mut().for_each(|x| *x = 0.0);
        listen.mix_into(&mut out, 2);
        assert!((out[0] - 1000.0 / 4096.0).abs() < 1e-6 && (out[1] - 1000.0 / 4096.0).abs() < 1e-6, "{}", out[0]);
        assert_eq!(l.position(), 1256);
        // A seek: the old queue goes, the new one starts where asked.
        drop(l);
        let l = Listening::start(&listen, &done.path, 3000).unwrap();
        assert_eq!(l.position(), 3000);
        out.iter_mut().for_each(|x| *x = 0.0);
        listen.mix_into(&mut out, 2);
        assert!(out.iter().all(|x| *x == 0.0), "nothing of the old reader");
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while listen.ring.room() == empty && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
        }
        listen.mix_into(&mut out, 2);
        assert!((out[0] - 3000.0 / 4096.0).abs() < 1e-6);
        assert_eq!((l.total(), l.finished()), (4096, false));
        drop(l);
        // Stopped: nothing more is added.
        out.iter_mut().for_each(|x| *x = 0.0);
        listen.mix_into(&mut out, 2);
        assert!(out.iter().all(|x| *x == 0.0));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A 24-bit capture is what was tapped at its pad, to a 24-bit step, and nothing is limited up
    /// to the pad's headroom; over it the peaks are held and it says so.
    #[test]
    fn a_padded_capture_is_exact_below_its_headroom_and_limited_above() {
        let d = dir("pad");
        let pad = 0.25f32;
        let take = |name: &str, x: &[f32]| {
            let tap = Arc::new(SessionTap::new(48_000));
            let cap = SessionCapture::start_cued(Arc::clone(&tap), &d.join(name), 48_000, None, Some(pad)).unwrap();
            tap.cue(false);
            tap.write(&[x.to_vec(), x.iter().map(|v| v * 0.5).collect()], x.len(), None, 48_000);
            let done = cap.finish().unwrap();
            let b = std::fs::read(&done.path).unwrap();
            assert_eq!((b.len() as u64, frames_in(&done.path)), (HEADER + 6 * done.frames, done.frames));
            let s: Vec<f32> = b[44..].as_chunks::<3>().0.iter().map(|c| (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_608.0).collect();
            (done, s)
        };
        // Up to +12 dBFS less a hair.
        let x: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.03).sin() * 3.99).collect();
        let (done, got) = take("a.wav", &x);
        assert!(!done.limited);
        for (i, v) in x.iter().enumerate() {
            assert!((got[2 * i] - v * pad).abs() < 2e-7 && (got[2 * i + 1] - v * pad * 0.5).abs() < 2e-7, "{i}");
        }
        // One peak at +18: held, both sides by the same, and the sound before it untouched.
        let mut y = x.clone();
        y[2400] = 8.0;
        let (done, held) = take("b.wav", &y);
        assert!(done.limited);
        assert_eq!(held[..4800], got[..4800]);
        assert!(held.iter().all(|v| v.abs() <= 1.0) && held[4800] > 0.999 && (held[4801] - held[4800] * 0.5).abs() < 1e-6);
        assert!((held[9598] - got[9598]).abs() < got[9598].abs() * 0.3 + 1e-4, "it lets go");
        // A cut keeps the format.
        assert_eq!(copy_frames(&done.path, &d.join("c.wav"), 48_000, Some((10, 19))).unwrap(), 10);
        assert_eq!((frame_bytes(&d.join("c.wav")), frames_in(&d.join("c.wav"))), (6, 10));
        let _ = std::fs::remove_dir_all(&d);
    }
}
