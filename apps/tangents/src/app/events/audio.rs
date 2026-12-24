//! The events lane's audio in (stage 4, separable: with its category off the input is not
//! tapped at all). The arithmetic is `model::events::audio`.
//!
//! **Source.** The take recorder's input (see `app::record`; opened when audio in is switched
//! on and an input device is chosen in the settings). Its callback copies the first two channels
//! into the recorder's tap ([`InputTap`]: a preallocated lock-free ring, nothing else); a worker
//! thread ([`Capturer`], every [`STEP_MS`] ms while tapped) gates it (threshold, pre-roll, hold)
//! and writes each segment to its own WAV file in the data folder's `events-audio/`; the app's
//! tick takes in what the worker made (an atomic count says whether it made anything).
//!
//! **Beside takes.** While a take records through the same input, the tap is off (a segment
//! under way ends there); it comes back after.
//!
//! **Files.** Removed as their segments fall out of the memory (600 s, or the cap of
//! `MAX_SECS` of audio), when the category is switched off, on quit, and at the next start (a
//! stale sweep of the folder). A loop applied copies its piece into the project's takes, so the
//! files' going never breaks a project.

use super::super::Tangents;
use super::super::lit::Mark;
use super::Cat;
use crate::model::events::audio::{self as ea, Chans, Edge, Gate, GateSet, PreRoll, Segment};
use crate::model::rec_take;
use crate::recording;
use soundcraft_engine::model::TrackId;
use soundcraft_playback::record::InputTap;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How often the worker takes in the tap (milliseconds).
pub const STEP_MS: u64 = 20;
/// Frames the gate looks at at once.
const BLOCK: usize = 256;
/// The folder in the data folder.
pub const FOLDER: &str = "events-audio";

/// What the worker made since the app last looked: a segment (its peaks only those new).
#[derive(Clone, Debug)]
pub struct News {
    pub seg: Segment,
    /// Its first frame, on the worker's count of frames taken in.
    pub start: u64,
}

/// What the worker hands over.
#[derive(Debug, Default)]
pub struct Out {
    pub news: Vec<News>,
    /// Frames taken in so far, and when.
    pub total: u64,
    pub when: Option<Instant>,
}

/// A segment being written.
struct Writing {
    seg: Segment,
    file: BufWriter<File>,
    acc: (f32, usize),
    start: u64,
    /// Peaks already handed over.
    told: usize,
}

/// The worker's state: the tap, the gate, the pre-roll, the segment being written.
pub struct Capturer {
    tap: Option<Arc<InputTap>>,
    dir: PathBuf,
    gate: Gate,
    pre: PreRoll,
    chans: Chans,
    scratch: Vec<f32>,
    picked: Vec<f32>,
    cur: Option<Writing>,
    total: u64,
    next: u64,
    out: Arc<Mutex<Out>>,
    made: Arc<AtomicU64>,
    level: Arc<AtomicU32>,
    /// Problems writing (the latest), for the app to show.
    pub trouble: Option<String>,
}

impl Capturer {
    fn new(dir: PathBuf, out: Arc<Mutex<Out>>, made: Arc<AtomicU64>, level: Arc<AtomicU32>) -> Capturer {
        Capturer {
            tap: None,
            dir,
            gate: Gate::new(GateSet::new(ea::THRESHOLD_DB, ea::HOLD_MS, 48_000)),
            pre: PreRoll::new(1, 1),
            chans: Chans::One,
            scratch: Vec::new(),
            picked: Vec::new(),
            cur: None,
            total: 0,
            next: 1,
            out,
            made,
            level,
            trouble: None,
        }
    }

    /// The tap read and the gate's settings (a change ends a segment under way; the buffers
    /// are made here, once, for the tap's rate).
    fn configure(&mut self, tap: Option<Arc<InputTap>>, threshold_db: i32, hold_ms: u32, chans: Chans) {
        let same_tap = match (&self.tap, &tap) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let rate = tap.as_ref().map_or(48_000, |t| t.rate);
        let set = GateSet::new(threshold_db, hold_ms, rate);
        if same_tap && set == self.gate.set && chans == self.chans {
            return;
        }
        self.close();
        let have = tap.as_ref().map_or(1, |t| t.channels);
        let width = chans.picks(have).len();
        (self.gate, self.chans) = (Gate::new(set), chans);
        self.pre = PreRoll::new((ea::PRE_ROLL_SECS * f64::from(rate)).round() as usize, width);
        if !same_tap {
            let room = tap.as_ref().map_or(0, |t| (t.rate as usize) * t.channels * 2);
            self.scratch = Vec::with_capacity(room);
            self.picked = Vec::with_capacity(BLOCK * 2);
            self.tap = tap;
        }
    }

    /// One round: what the tap holds taken in, gated, written. Off: a segment under way ends.
    pub fn step(&mut self) {
        let Some(tap) = self.tap.clone() else { return };
        if !tap.is_on() {
            self.close();
            self.gate.reset();
            self.pre.clear();
            return;
        }
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.clear();
        let room = scratch.capacity();
        tap.pop_with(room, |_, x| scratch.push(x));
        let ch = tap.channels.max(1);
        for block in scratch.chunks(BLOCK * ch) {
            self.block(block, ch, tap.rate);
        }
        self.scratch = scratch;
        if let Some(w) = &mut self.cur
            && let Err(e) = w.file.flush()
        {
            self.trouble = Some(e.to_string());
        }
        self.publish();
    }

    /// A block of the tap's frames (`ch` wide).
    fn block(&mut self, block: &[f32], ch: usize, rate: u32) {
        let picks = self.chans.picks(ch);
        self.picked.clear();
        for f in block.chunks_exact(ch) {
            self.picked.extend(picks.iter().map(|&p| f.get(p).copied().unwrap_or(0.0)));
        }
        let frames = block.len() / ch;
        let peak = self.picked.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let was = f32::from_bits(self.level.load(Ordering::Relaxed));
        if peak > was {
            self.level.store(peak.to_bits(), Ordering::Relaxed);
        }
        let start = self.total;
        self.total += frames as u64;
        match self.gate.block(peak, frames) {
            None if !self.gate.is_open() => {
                let picked = std::mem::take(&mut self.picked);
                self.pre.push(&picked);
                self.picked = picked;
            }
            None => self.write_picked(),
            Some(Edge::Open) => {
                self.open(start, picks.len(), rate);
                self.write_picked();
            }
            Some(Edge::Close) => {
                self.write_picked();
                self.close();
            }
        }
        // A segment as long as the memory's cap ends there.
        if self.cur.as_ref().is_some_and(|w| w.seg.frames as f64 >= ea::MAX_SECS * f64::from(rate)) {
            self.close();
            self.gate.reset();
        }
    }

    fn open(&mut self, at: u64, width: usize, rate: u32) {
        let id = self.next;
        self.next += 1;
        let path = self.dir.join(format!("in-{}-{id}.wav", std::process::id()));
        let made = std::fs::create_dir_all(&self.dir).and_then(|()| File::create(&path));
        let file = match made {
            Ok(f) => f,
            Err(e) => {
                self.trouble = Some(format!("{}: {e}", path.display()));
                self.pre.clear();
                return;
            }
        };
        let mut file = BufWriter::new(file);
        // Sizes unknown yet (read as "to the end" until the segment ends).
        if let Err(e) = file.write_all(&header(width, rate, u32::MAX)) {
            self.trouble = Some(e.to_string());
            return;
        }
        let pre = (self.pre.len() / width.max(1)) as u64;
        let seg = Segment { id, file: path, rate, channels: width, frames: 0, peaks: Vec::new(), done: false, song: None };
        let mut w = Writing { seg, file, acc: (0.0, 0), start: at.saturating_sub(pre), told: 0 };
        let pre: Vec<f32> = self.pre.drain().collect();
        write(&mut w, &pre);
        self.cur = Some(w);
    }

    fn write_picked(&mut self) {
        if let Some(w) = &mut self.cur {
            write(w, &self.picked);
        }
    }

    /// The segment under way finished (its header's sizes written).
    fn close(&mut self) {
        let Some(mut w) = self.cur.take() else { return };
        let bytes = (w.seg.frames * w.seg.channels * 4) as u64;
        let r = (|| -> std::io::Result<()> {
            w.file.flush()?;
            let f = w.file.get_mut();
            let data = u32::try_from(bytes).unwrap_or(u32::MAX);
            f.seek(SeekFrom::Start(4))?;
            f.write_all(&data.saturating_add(36).to_le_bytes())?;
            f.seek(SeekFrom::Start(40))?;
            f.write_all(&data.to_le_bytes())?;
            f.flush()
        })();
        if let Err(e) = r {
            self.trouble = Some(e.to_string());
        }
        w.seg.done = true;
        self.tell(&mut w);
    }

    /// What changed handed over.
    fn publish(&mut self) {
        if let Some(mut w) = self.cur.take() {
            self.tell(&mut w);
            self.cur = Some(w);
        }
        let mut out = self.out.lock().unwrap_or_else(PoisonError::into_inner);
        (out.total, out.when) = (self.total, Some(Instant::now()));
    }

    fn tell(&mut self, w: &mut Writing) {
        let s = &w.seg;
        let new = s.peaks.get(w.told..).unwrap_or_default().to_vec();
        let mut seg = Segment { id: s.id, file: s.file.clone(), rate: s.rate, channels: s.channels, frames: s.frames, peaks: new, done: s.done, song: None };
        w.told = w.seg.peaks.len();
        let mut out = self.out.lock().unwrap_or_else(PoisonError::into_inner);
        match out.news.iter_mut().find(|n| n.seg.id == seg.id) {
            Some(n) => {
                let mut peaks = std::mem::take(&mut n.seg.peaks);
                peaks.append(&mut seg.peaks);
                n.seg = Segment { peaks, ..seg };
            }
            None => out.news.push(News { seg, start: w.start }),
        }
        (out.total, out.when) = (self.total, Some(Instant::now()));
        drop(out);
        self.made.fetch_add(1, Ordering::Release);
    }
}

/// Frames written on, their peaks taken.
fn write(w: &mut Writing, samples: &[f32]) {
    let width = w.seg.channels.max(1);
    let mut bytes = [0u8; 4 * BLOCK * 2];
    for chunk in samples.chunks(BLOCK * 2) {
        for (o, x) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(chunk) {
            *o = x.to_le_bytes();
        }
        if w.file.write_all(&bytes[..chunk.len() * 4]).is_err() {
            return;
        }
    }
    ea::peaks(samples, width, &mut w.acc, &mut w.seg.peaks);
    w.seg.frames += samples.len() / width;
}

/// A 32-bit float WAV header, `data` bytes of samples.
fn header(channels: usize, rate: u32, data: u32) -> Vec<u8> {
    let ch = u16::try_from(channels.max(1)).unwrap_or(2);
    let mut b = Vec::with_capacity(44);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&data.saturating_add(36).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&ch.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * u32::from(ch) * 4).to_le_bytes());
    b.extend_from_slice(&(ch * 4).to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    b
}

/// The worker thread (while tapped).
struct Worker {
    quit: Arc<AtomicBool>,
    handle: std::thread::JoinHandle<()>,
}

/// The app's side of audio in.
pub struct AudioIn {
    /// Tests: the folder (else the data folder's [`FOLDER`]).
    pub dir: Option<PathBuf>,
    /// Tests: the worker's rounds are the tick's (no thread).
    pub inline: bool,
    work: Option<Arc<Mutex<Capturer>>>,
    out: Arc<Mutex<Out>>,
    made: Arc<AtomicU64>,
    seen: u64,
    level: Arc<AtomicU32>,
    worker: Option<Worker>,
    tap: Option<Arc<InputTap>>,
    /// The data folder's leftovers removed (once).
    swept: bool,
    /// The input opened for it (once a choice: not again and again when it fails).
    tried: bool,
    /// The input tapped now.
    pub listening: bool,
    /// The input's level lately (dB; the settings show it against the threshold).
    pub level_db: f32,
}

impl Default for AudioIn {
    fn default() -> Self {
        AudioIn {
            dir: None,
            inline: false,
            work: None,
            out: Arc::new(Mutex::new(Out::default())),
            made: Arc::new(AtomicU64::new(0)),
            seen: 0,
            level: Arc::new(AtomicU32::new(0)),
            worker: None,
            tap: None,
            swept: false,
            tried: false,
            listening: false,
            level_db: -180.0,
        }
    }
}

impl AudioIn {
    fn stop_worker(&mut self) {
        if let Some(w) = self.worker.take() {
            w.quit.store(true, Ordering::Release);
            let _ = w.handle.join();
        }
    }
}

impl Drop for AudioIn {
    fn drop(&mut self) {
        if let Some(t) = &self.tap {
            t.set_on(false);
        }
        self.stop_worker();
    }
}

fn remove(files: Vec<PathBuf>) {
    for f in files {
        let _ = std::fs::remove_file(f);
    }
}

impl Tangents {
    /// The folder segments go into (none: no data folder, nothing tapped).
    pub(in crate::app) fn events_audio_dir(&self) -> Option<PathBuf> {
        self.events.audio.dir.clone().or_else(|| self.projects.store.as_ref().map(|s| s.data().join(FOLDER)))
    }

    /// Whether the input is to be tapped: the category on, an input chosen, a folder, and no
    /// take recording through it.
    fn events_audio_wanted(&self) -> bool {
        self.events.mem.is_on(Cat::Audio) && self.devices.cfg.input.is_some() && self.events_audio_dir().is_some() && self.rec.take.is_none()
    }

    /// Every tick: the tap switched as wanted; what the worker made taken in (nothing to do
    /// while it made nothing).
    pub(in crate::app) fn events_audio_tick(&mut self) {
        if !self.events.audio.swept {
            self.events.audio.swept = true;
            if let Some(dir) = self.events_audio_dir() {
                sweep(&dir);
            }
        }
        let want = self.events_audio_wanted();
        if want && self.rec.recorder.is_none() && !self.events.audio.tried {
            self.events.audio.tried = true;
            self.open_input();
        }
        let tap = self.rec.recorder.as_ref().map(soundcraft_playback::record::Recorder::tap).filter(|_| want);
        match tap {
            Some(t) => self.events_audio_listen(t),
            None if self.events.audio.listening => self.events_audio_deaf(),
            None => {}
        }
        if self.events.audio.inline
            && let Some(w) = &self.events.audio.work
        {
            w.lock().unwrap_or_else(PoisonError::into_inner).step();
        }
        if self.events.audio.listening {
            let peak = f32::from_bits(self.events.audio.level.swap(0, Ordering::Relaxed));
            self.events.audio.level_db = ea::lin_to_db(peak);
        }
        let made = self.events.audio.made.load(Ordering::Acquire);
        if made != self.events.audio.seen {
            self.events.audio.seen = made;
            self.events_audio_take_in();
        }
    }

    /// Tapping `tap` (on, its worker running, its settings given).
    fn events_audio_listen(&mut self, tap: Arc<InputTap>) {
        let a = &mut self.events.audio;
        let new = !a.tap.as_ref().is_some_and(|t| Arc::ptr_eq(t, &tap));
        if new {
            if let Some(old) = &a.tap {
                old.set_on(false);
            }
            a.tap = Some(Arc::clone(&tap));
        }
        if a.work.is_none() {
            let Some(dir) = self.events_audio_dir() else { return };
            let a = &mut self.events.audio;
            a.work = Some(Arc::new(Mutex::new(Capturer::new(dir, Arc::clone(&a.out), Arc::clone(&a.made), Arc::clone(&a.level)))));
        }
        if new || !self.events.audio.listening {
            self.events_audio_configure();
        }
        let a = &mut self.events.audio;
        if !tap.is_on() {
            tap.set_on(true);
        }
        a.listening = true;
        if !a.inline && a.worker.is_none()
            && let Some(work) = &a.work
        {
            let (work, quit) = (Arc::clone(work), Arc::new(AtomicBool::new(false)));
            let q = Arc::clone(&quit);
            let spawned = std::thread::Builder::new().name("events audio".into()).spawn(move || {
                while !q.load(Ordering::Acquire) {
                    work.lock().unwrap_or_else(PoisonError::into_inner).step();
                    std::thread::sleep(Duration::from_millis(STEP_MS));
                }
            });
            match spawned {
                Ok(handle) => a.worker = Some(Worker { quit, handle }),
                Err(e) => self.report(Err(format!("audio in: {e}"))),
            }
        }
    }

    /// The tap let go (a segment under way ends; the worker stops).
    fn events_audio_deaf(&mut self) {
        let a = &mut self.events.audio;
        a.listening = false;
        if let Some(t) = &a.tap {
            t.set_on(false);
        }
        a.stop_worker();
        if let Some(w) = &a.work {
            w.lock().unwrap_or_else(PoisonError::into_inner).step();
        }
    }

    /// The worker told the threshold, hold and channels.
    pub(in crate::app) fn events_audio_configure(&mut self) {
        let p = &self.events.prefs;
        let (th, hold, chans) = (p.threshold_db(), p.hold_ms(), p.chans());
        if let Some(w) = &self.events.audio.work {
            w.lock().unwrap_or_else(PoisonError::into_inner).configure(self.events.audio.tap.clone(), th, hold, chans);
        }
    }

    /// What the worker made, kept: a new segment placed by when its first frame came in.
    fn events_audio_take_in(&mut self) {
        let (news, total, when) = {
            let mut out = self.events.audio.out.lock().unwrap_or_else(PoisonError::into_inner);
            (std::mem::take(&mut out.news), out.total, out.when)
        };
        if news.is_empty() {
            return;
        }
        let now = self.events_beat();
        let secs = self.events_secs();
        let bpm = self.studio.bpm();
        let per = bpm / 60.0;
        let since = when.map_or(0.0, |w| w.elapsed().as_secs_f64());
        let song = self.sec_playing().then(|| (self.sec_beat(), self.loop_beats().max(1e-9)));
        let mut gone = Vec::new();
        for n in news {
            // More of one kept: its peaks carried on.
            if let Some(k) = self.events.mem.audio.segs.iter_mut().find(|k| k.seg.id == n.seg.id) {
                k.seg.peaks.extend_from_slice(&n.seg.peaks);
                (k.seg.frames, k.seg.done) = (n.seg.frames, n.seg.done);
                k.beats = k.seg.beats(bpm);
                continue;
            }
            let ago = (total.saturating_sub(n.start)) as f64 / f64::from(n.seg.rate.max(1)) + since;
            let at = now - ago * per;
            let song = song.map(|(b, len)| (b - ago * per).rem_euclid(len));
            gone.extend(self.events.mem.audio.put(at, secs - ago, bpm, Segment { song, ..n.seg }));
        }
        remove(gone);
        self.events.mem.serial += 1;
        self.events_refresh();
    }

    /// Category off, or quit: every segment let go, its file removed.
    pub(in crate::app) fn events_audio_forget(&mut self) {
        self.events_audio_deaf();
        let files = self.events.mem.audio.clear();
        remove(files);
        self.events.audio.out.lock().unwrap_or_else(PoisonError::into_inner).news.clear();
        self.events.audio.tried = false;
    }

    /// Quit: as off, and the folder emptied.
    pub(in crate::app) fn events_audio_quit(&mut self) {
        self.events_audio_forget();
        if let Some(dir) = self.events_audio_dir() {
            sweep(&dir);
        }
    }

    /// The segments too old let go (their files removed). Whether any were.
    pub(in crate::app) fn events_audio_expire(&mut self, secs: f64) -> bool {
        let gone = self.events.mem.audio.expire(secs);
        let any = !gone.is_empty();
        remove(gone);
        any
    }

    /// The audio in the window, from its start: per segment, whether it is still growing and
    /// its envelope (capture beat, peak), at most a point per 1/16 of a beat.
    pub(in crate::app) fn event_audio_shapes(&self, win: (f64, f64)) -> Vec<(bool, Vec<(f64, f32)>)> {
        let bpm = self.studio.bpm();
        let step = 1.0 / 16.0;
        self.events
            .mem
            .audio
            .in_range(win.0, win.1)
            .map(|k| {
                let per_peak = ea::PEAK_FRAMES as f64 / f64::from(k.seg.rate.max(1)) * bpm / 60.0;
                let mut pts: Vec<(f64, f32)> = Vec::new();
                for (i, &p) in k.seg.peaks.iter().enumerate() {
                    let b = k.at + i as f64 * per_peak;
                    if b < win.0 - step || b > win.1 + step {
                        continue;
                    }
                    let col = ((b - win.0) / step).floor() * step;
                    match pts.last_mut() {
                        Some(l) if (l.0 - col).abs() < 1e-9 => l.1 = l.1.max(p),
                        _ => pts.push((col, p)),
                    }
                }
                (!k.seg.done, pts)
            })
            .collect()
    }

    /// The loop's audio: the segments in it, laid where they were played (planar, at the
    /// input's rate). None: no audio in it.
    fn events_loop_audio(&self, r: crate::model::autoauto::Region) -> Result<Option<(Vec<Vec<f32>>, u32)>, String> {
        let files: Vec<(f64, PathBuf)> = self.events.mem.audio.in_range(r.from, r.to).map(|k| (k.at, k.seg.file.clone())).collect();
        if files.is_empty() {
            return Ok(None);
        }
        let mut parts = Vec::new();
        let (mut rate, mut width) = (0, 1);
        for (at, f) in files {
            let (chs, rt) = recording::read_wav(&f)?;
            (rate, width) = (rt, width.max(chs.len()));
            parts.push((at, chs));
        }
        let bpm = self.studio.bpm();
        let frames = ea::loop_frames(r, bpm, rate);
        Ok(Some((ea::lay(r.from, frames, bpm, rate, &parts, width), rate)))
    }

    /// Whether loop `r` holds audio.
    pub(in crate::app) fn events_loop_has_audio(&self, r: crate::model::autoauto::Region) -> bool {
        self.events.mem.is_on(Cat::Audio) && self.events.mem.audio.in_range(r.from, r.to).next().is_some()
    }

    /// The menu's audio entries: the loop's audio on a new audio track (two with "1+2
    /// separate"), or in place of audio track `into`'s loop. One undo step.
    pub(in crate::app) fn events_audio_apply(&mut self, into: Option<TrackId>) {
        let Some(r) = self.events.region else { return };
        self.events.menu = false;
        match self.events_audio_place(r, into) {
            Ok((n, made)) => {
                self.say_lit(format!("audio → {n}"), made.into_iter().map(|t| Mark::Track(t.0)).collect(), Vec::new());
                self.events_clear();
            }
            Err(e) => self.report(Err(e)),
        }
    }

    fn events_audio_place(&mut self, r: crate::model::autoauto::Region, into: Option<TrackId>) -> Result<(String, Vec<TrackId>), String> {
        let (piece, rate) = self.events_loop_audio(r)?.ok_or("no audio in the loop")?;
        let (bar, _) = self.events_bar();
        let reps = rec_take::audio_repeats(r.beats() / bar);
        let piece: Vec<Vec<f32>> = piece.iter().map(|c| c.repeat(reps as usize)).collect();
        let bars = r.beats() * f64::from(reps) / bar;
        let arrangement = self.studio.total_ticks() as f64 / self.studio.ticks_per_bar().max(1) as f64;
        let song = self.events_song_at(r);
        let phase = rec_take::audio_phase(song / bar, bars, arrangement);
        // Separate: a track per channel (a new one each; replacing, the first in place).
        let split = self.events.prefs.chans() == Chans::Separate && piece.len() == 2 && into.is_none();
        let pieces: Vec<Vec<Vec<f32>>> = if split { piece.into_iter().map(|c| vec![c]).collect() } else { vec![piece] };
        let dir = self.takes_dir();
        let id = crate::model::project::new_id();
        let mut files = Vec::new();
        for (i, p) in pieces.iter().enumerate() {
            let path = dir.join(format!("events-{id}-{}.wav", i + 1));
            recording::write_wav(&path, p, rate)?;
            files.push(path);
        }
        let key = self.studio.gesture("events audio");
        let res = (|| -> Result<Vec<TrackId>, String> {
            let mut made = Vec::new();
            for f in &files {
                let t = match into {
                    Some(t) => t,
                    None => self.studio.add_audio_track(&key)?,
                };
                let path = f.to_str().ok_or("the take's path is not text")?.to_string();
                self.place_audio_take_in(&key, t, &[path], None, bars, phase)?;
                made.push(t);
            }
            Ok(made)
        })();
        self.studio.end_gesture();
        let made = match res {
            Ok(m) => m,
            Err(e) => {
                remove(files);
                return Err(e);
            }
        };
        self.sync();
        let words = match (into, made.as_slice()) {
            (Some(t), _) => format!("replaced in {}", self.events_track_name(t)),
            (None, [_]) => "a new track".into(),
            (None, m) => format!("{} new tracks", m.len()),
        };
        Ok((words, made))
    }

    fn events_track_name(&self, t: TrackId) -> String {
        self.studio.engine.session().track(t).map(|x| x.name.clone()).unwrap_or_default()
    }

    /// ✓'s menu: the audio entries.
    pub(in crate::app) fn events_audio_items(&self, r: crate::model::autoauto::Region) -> Vec<crate::ui::menu::Item> {
        use super::super::Message;
        use super::EventsMsg;
        use crate::ui::menu::item;
        if !self.events_loop_has_audio(r) {
            return Vec::new();
        }
        let new = if self.events.prefs.chans() == Chans::Separate { "audio → two new tracks (1+2 separate)" } else { "audio → new track" };
        let mut items = vec![item(new, Message::Events(EventsMsg::AudioNew), false)];
        for a in self.studio.audio_tracks() {
            items.push(item(format!("audio → replace in {}", self.events_track_name(a.track)), Message::Events(EventsMsg::AudioReplace(a.track.0)), false));
        }
        items
    }
}

/// The folder's leftovers (an earlier run's) removed.
fn sweep(dir: &Path) {
    if let Ok(list) = std::fs::read_dir(dir) {
        for e in list.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "wav") {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

#[cfg(test)]
mod tests;
