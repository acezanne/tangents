//! Notes from a voice or an instrument as it comes in: what "audio to notes" plays and draws
//! (see `app::sing`), one note at a time.
//!
//! Two readings of the same audio:
//!
//! - **The quick one** ([`Listener::push`]) plays along: a note is struck when the level comes
//!   over the gate, as soon as a window as short as the range allows agrees on a pitch, and in
//!   doubt (no pitch after [`DOUBT`], a consonant, a breath) at the root near middle c. It is
//!   then corrected without a break: the next pitch on, the last one off. Early rather than
//!   right: what it plays is snapped to the scale, so a wrong guess is a note of it.
//! - **The second one** ([`Listener::read`]) is the extraction of "extract melody to shape" and
//!   "extract bass to canvas" itself ([`super::melody`], [`super::bass`]) on all that came in,
//!   its level and pitch tracks kept from one reading to the next, so that reading again costs
//!   little. Its notes take the place of the quick one's (see [`Listener::notes`]).
//!
//! The audio kept is bounded ([`KEEP`]): past that, notes read are settled and their audio goes.
//! Everything here is pure; positions are frames of the input since the listener began.

use super::bass::{self, Band};
use super::melody::{self, Note};
use super::pitch::{self, Frame, Search, Stream};
use crate::model::render::ScaleMap;

/// The level's and the quick pitch's step (seconds).
const STEP: f64 = 0.0025;
/// How long a struck note waits for a pitch before it sounds at the root (seconds): a melody's,
/// a bass line's.
const DOUBT: [f64; 2] = [0.020, 0.040];
/// How fast the level falls (the time to 1/e, seconds): a melody's, a bass line's.
const FALL: [f64; 2] = [0.012, 0.022];
/// A note ends this far under the gate, or under its loudest (dB).
const UNDER_GATE: f32 = 6.0;
const UNDER_PEAK: f32 = 26.0;
/// A level this many times its least over [`DIP`] strikes the note anew, [`AGAIN`] after it began
/// at the soonest (seconds).
const RISE: f32 = 2.0;
const DIP: f64 = 0.04;
const AGAIN: f64 = 0.07;
/// How much of a window may lie before the note it is read for.
const BEFORE: f64 = 0.35;
/// How periodic a window must be for its pitch to be played: a short one, a longer one.
const SURE: [f64; 2] = [0.88, 0.8];
/// How many steps in a row must agree before a sounding note is corrected, and before it is by an
/// octave (more often a misreading).
const AGREE: usize = 4;
const AGREE_OCTAVE: usize = 10;
/// How far the pitch moves before it is another note (semitones).
const MOVED: f64 = 0.65;
/// The most audio kept, and how much stays when some goes (seconds).
const KEEP: f64 = 24.0;
const STAYS: f64 = 10.0;
/// A quick note the second reading did not find goes after this (seconds).
const UNFOUND: f64 = 0.25;
/// Notes as near the end of what was read are still sounding (seconds).
const AT_END: f64 = 0.06;

/// The windows the quick reading looks through, shortest first: a melody's, a bass line's.
const QUICK: [[Search; 2]; 2] = [
    [
        Search { min_hz: 150.0, max_hz: 1600.0, threshold: 0.12, unvoiced: 0.3, relative: 0.0, min_window: 0.0 },
        Search { min_hz: 75.0, max_hz: 1200.0, ..pitch::MELODY },
    ],
    [Search { min_hz: 75.0, max_hz: 500.0, ..pitch::MELODY }, Search { min_hz: 38.0, max_hz: 400.0, ..pitch::MELODY }],
];

/// What the player chose.
#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    /// A bass line, sung or played (else a melody), as the extraction's two kinds.
    pub bass: bool,
    /// Octaves up or down (none: auto, as the extraction's: a bass line into c2-b2).
    pub octave: Option<i8>,
    /// The level a note is struck at (dBFS).
    pub gate_db: f32,
    /// What the notes snap to (none: the nearest semitone).
    pub scale: Option<ScaleMap>,
    /// What sounds in doubt.
    pub root: u8,
}

impl Set {
    fn kind(&self) -> usize {
        usize::from(self.bass)
    }

    fn snap(&self, m: f64) -> u8 {
        match &self.scale {
            Some(s) => super::nearest_in_scale(s, m),
            None => m.round().clamp(0.0, 127.0) as u8,
        }
    }
}

/// The pitch of `root` (0..12) nearest middle c.
pub fn root_near_middle_c(root: u8) -> u8 {
    let r = root % 12;
    if r > 6 { 48 + r } else { 60 + r }
}

/// What the quick reading plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    On { pitch: u8, velocity: u8 },
    Off { pitch: u8 },
}

/// A note heard: its start and end (none while it sounds), frames of the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub from: u64,
    pub to: Option<u64>,
    pub pitch: u8,
    pub velocity: u8,
}

/// The quick reading's note.
struct Sounding {
    /// The level came over the gate here.
    struck: u64,
    peak: f32,
    /// What sounds (none: still waiting for a pitch), and its pitch as sung (none: in doubt).
    pitch: Option<u8>,
    sung: Option<f64>,
    /// The pitch the last windows agree on instead, and how many.
    next: Option<(u8, usize)>,
}

pub struct Listener {
    rate: u32,
    set: Set,
    /// Frames taken in so far, and those before the first kept.
    now: u64,
    from: u64,
    /// What came in, and in the band the level is read in; the pitch track the extraction reads.
    audio: Vec<f32>,
    level_band: Vec<f32>,
    frames: Vec<Frame>,
    bands: [Band; 2],
    track: Stream,
    /// The quick reading: its level's band, windows, their latest frames, the level with its past.
    quick_band: Band,
    quick: [Stream; 2],
    latest: [Option<Frame>; 2],
    fresh: Vec<Frame>,
    waiting: Vec<f32>,
    level: f32,
    past: Vec<f32>,
    sounding: Option<Sounding>,
    drafts: Vec<Heard>,
    /// Where the level was over the gate.
    spans: Vec<(u64, Option<u64>)>,
    /// How far the line is moved (semitones), and its offset from the semitones.
    shift: Option<f64>,
    /// How far the second reading moves it: from the next note on (a sounding one would jump).
    shift_next: Option<f64>,
    tuning: f64,
    /// Notes whose audio is gone (as sung), and all of them as last read, up to where.
    settled: Vec<Note>,
    read: Vec<Heard>,
    read_to: u64,
}

fn db(x: f32) -> f32 {
    20.0 * (x + 1e-10).log10()
}

impl Listener {
    pub fn new(rate: u32, set: Set) -> Listener {
        let rate = rate.max(8_000);
        let k = set.kind();
        let quick = QUICK[k].map(|s| Stream::new(rate, &s, Some(STEP)));
        let track = Stream::new(rate, if set.bass { &pitch::VOICE } else { &pitch::MELODY }, None);
        let quick_band = Band::new(rate, if set.bass { (40.0, 900.0) } else { (80.0, 5000.0_f32.min(rate as f32 * 0.4)) });
        Listener {
            rate,
            now: 0,
            from: 0,
            audio: Vec::new(),
            level_band: Vec::new(),
            frames: Vec::new(),
            bands: [Band::new(rate, bass::LEVEL_BAND), Band::new(rate, bass::PITCH_BAND)],
            track,
            quick_band,
            quick,
            latest: [None; 2],
            fresh: Vec::new(),
            waiting: Vec::new(),
            level: 0.0,
            past: Vec::new(),
            sounding: None,
            drafts: Vec::new(),
            spans: Vec::new(),
            shift: None,
            shift_next: None,
            tuning: 0.0,
            settled: Vec::new(),
            read: Vec::new(),
            read_to: 0,
            set,
        }
    }

    /// The choices changed while it listens (melody or bass takes a new listener).
    pub fn change(&mut self, set: Set) {
        if set.octave != self.set.octave {
            (self.shift, self.shift_next) = (None, None);
        }
        self.set = Set { bass: self.set.bass, ..set };
    }

    fn samples(&self, seconds: f64) -> u64 {
        (seconds * f64::from(self.rate)).round() as u64
    }

    /// The level now (dBFS).
    pub fn level_db(&self) -> f32 {
        db(self.level)
    }

    /// Frames taken in so far.
    pub fn now(&self) -> u64 {
        self.now
    }

    /// Whether anything came over the gate that the second reading has not seen.
    pub fn unread(&self) -> bool {
        self.spans.last().is_some_and(|s| s.1.is_none_or(|e| e + self.samples(0.1) > self.read_to))
    }

    /// More of the input (mono); what to play goes to `out`.
    pub fn push(&mut self, more: &[f32], out: &mut Vec<Act>) {
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.extend_from_slice(more);
        let step = (self.samples(STEP) as usize).max(1);
        let whole = waiting.len() / step * step;
        for block in waiting[..whole].chunks_exact(step) {
            self.block(block, out);
        }
        waiting.drain(..whole);
        self.waiting = waiting;
        self.trim();
    }

    fn block(&mut self, block: &[f32], out: &mut Vec<Act>) {
        // For the second reading: the level's band and the pitch track, as the extraction makes
        // them.
        self.audio.extend_from_slice(block);
        if self.set.bass {
            let at = self.level_band.len();
            self.level_band.extend_from_slice(block);
            self.bands[0].process(&mut self.level_band[at..]);
            let mut voice = block.to_vec();
            self.bands[1].process(&mut voice);
            self.track.push(&voice, &mut self.frames);
        } else {
            self.track.push(block, &mut self.frames);
        }
        // The quick one.
        let mut heard = block.to_vec();
        self.quick_band.process(&mut heard);
        for (stream, latest) in self.quick.iter_mut().zip(&mut self.latest) {
            self.fresh.clear();
            stream.push(&heard, &mut self.fresh);
            *latest = self.fresh.last().copied().or(*latest);
        }
        self.now += block.len() as u64;
        let peak = heard.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let fall = (-STEP / FALL[self.set.kind()]).exp() as f32;
        self.level = peak.max(self.level * fall);
        let dip = (DIP / STEP) as usize;
        if self.past.len() >= dip {
            self.past.remove(0);
        }
        let least = self.past.iter().copied().fold(f32::INFINITY, f32::min);
        self.past.push(self.level);
        self.follow(least, out);
    }

    /// The quick reading after one step: `least`, the level's least just before.
    fn follow(&mut self, least: f32, out: &mut Vec<Act>) {
        let level = db(self.level);
        let Some(mut s) = self.sounding.take() else {
            if level >= self.set.gate_db {
                self.strike();
            }
            return;
        };
        s.peak = s.peak.max(level);
        if level < (self.set.gate_db - UNDER_GATE).max(s.peak - UNDER_PEAK) {
            self.silence(&s, out);
            return;
        }
        let since = self.now.saturating_sub(s.struck);
        if s.pitch.is_some() && since > self.samples(AGAIN) && self.level > least * RISE && level > s.peak - 12.0 {
            self.silence(&s, out);
            self.strike();
            return;
        }
        let guess = self.guess(s.struck);
        match s.pitch {
            None => {
                if let Some(m) = guess {
                    self.sound(&mut s, Some(m), out);
                } else if since >= self.samples(DOUBT[self.set.kind()]) {
                    self.sound(&mut s, None, out);
                }
            }
            Some(now) => {
                let moved = guess.filter(|m| s.sung.is_none_or(|was| (m - was).abs() > MOVED)).map(|m| (m, self.place(m)));
                match moved {
                    Some((m, p)) if p != now => {
                        let n = s.next.filter(|n| n.0 == p).map_or(1, |n| n.1 + 1);
                        s.next = Some((p, n));
                        let need = match s.sung {
                            None => 1,
                            Some(_) if p.abs_diff(now).is_multiple_of(12) => AGREE_OCTAVE,
                            Some(_) => AGREE,
                        };
                        if n >= need {
                            self.sound(&mut s, Some(m), out);
                        }
                    }
                    // In doubt it guessed right.
                    Some((m, _)) => (s.sung, s.next) = (Some(m), None),
                    None => s.next = None,
                }
            }
        }
        self.sounding = Some(s);
    }

    fn strike(&mut self) {
        self.shift = self.shift_next.take().or(self.shift);
        self.sounding = Some(Sounding { struck: self.now, peak: db(self.level), pitch: None, sung: None, next: None });
        self.spans.push((self.now, None));
    }

    /// The pitch the latest windows hear of a note struck at `struck`: the longer one's if it is
    /// sure, else the shorter's. (Only windows that lie in the note, or nearly.)
    fn guess(&self, struck: u64) -> Option<f64> {
        (0..2).rev().find_map(|i| {
            let f = self.latest[i]?;
            let window = self.quick[i].window();
            let early = struck as f64 - window * BEFORE;
            (f.at - window / 2.0 >= early && f.clarity >= SURE[i]).then(|| f.f0.map(pitch::midi_of)).flatten()
        })
    }

    /// Where the sung pitch `m` is played.
    fn place(&mut self, m: f64) -> u8 {
        let set = &self.set;
        let one = [Note { start: 0.0, end: 1.0, pitch: m, velocity: 100 }];
        let shift = *self.shift.get_or_insert_with(|| super::octave_shift(&one, set.bass, set.octave));
        set.snap(m + shift - self.tuning)
    }

    /// The note sounds at sung pitch `m` from now on (none: in doubt), what it sounded at before
    /// let go after.
    fn sound(&mut self, s: &mut Sounding, m: Option<f64>, out: &mut Vec<Act>) {
        let pitch = m.map_or(self.set.root, |m| self.place(m));
        // (From the gate to the loudest there is.)
        let velocity = (100.0 + (s.peak + 12.0) * 1.5).clamp(50.0, 120.0) as u8;
        out.push(Act::On { pitch, velocity });
        let from = if s.pitch.is_some() { self.now } else { s.struck };
        if let Some(was) = s.pitch {
            out.push(Act::Off { pitch: was });
            self.end_draft();
        }
        self.drafts.push(Heard { from, to: None, pitch, velocity });
        (s.pitch, s.sung, s.next) = (Some(pitch), m, None);
    }

    fn end_draft(&mut self) {
        let now = self.now;
        if let Some(d) = self.drafts.last_mut() {
            d.to = d.to.or(Some(now));
        }
    }

    fn silence(&mut self, s: &Sounding, out: &mut Vec<Act>) {
        if let Some(pitch) = s.pitch {
            out.push(Act::Off { pitch });
            self.end_draft();
        }
        if let Some(l) = self.spans.last_mut() {
            l.1 = l.1.or(Some(self.now));
        }
    }

    /// What sounds ends (the listening stops).
    pub fn hush(&mut self, out: &mut Vec<Act>) {
        if let Some(s) = self.sounding.take() {
            self.silence(&s, out);
        }
    }

    /// The extraction's notes in the audio kept, in frames since the beginning.
    fn extracted(&self) -> Vec<Note> {
        let from = self.from as f64;
        let frames: Vec<Frame> = self.frames.iter().filter(|f| f.at >= from).map(|f| Frame { at: f.at - from, ..*f }).collect();
        let notes = if self.set.bass {
            bass::notes_of(&self.level_band, &frames, self.rate)
        } else {
            melody::notes_of(&self.audio, &frames, self.track.window(), self.rate)
        };
        // Nothing the gate kept out: a hum between the notes is none.
        let over = |n: &Note| self.spans.iter().any(|s| (s.0 as f64) < n.end + from && s.1.is_none_or(|e| e as f64 > n.start + from));
        notes.into_iter().filter(over).map(|n| Note { start: n.start + from, end: n.end + from, ..n }).collect()
    }

    /// The second reading of all that came in.
    pub fn read(&mut self) {
        let mut all = self.settled.clone();
        all.extend(self.extracted());
        self.tuning = super::tuning_of(&all);
        let shift = super::octave_shift(&all, self.set.bass, self.set.octave);
        if !all.is_empty() {
            self.shift_next = Some(shift);
        }
        let open = self.now.saturating_sub(self.samples(AT_END)) as f64;
        let sounding = self.sounding.is_some();
        self.read = all
            .iter()
            .map(|n| Heard {
                from: n.start.max(0.0) as u64,
                to: (!sounding || n.end < open).then_some(n.end.max(0.0) as u64),
                pitch: self.set.snap(n.pitch + shift - self.tuning),
                velocity: n.velocity,
            })
            .collect();
        self.read_to = self.now;
    }

    /// The notes heard: as the second reading has them, and the quick one's since.
    pub fn notes(&self) -> Vec<Heard> {
        let mut out = self.read.clone();
        // (One the reading heard to its end, still sounding then, ended since.)
        let ended = self.spans.last().and_then(|s| s.1);
        if let Some(l) = out.last_mut().filter(|l| l.to.is_none()) {
            l.to = ended;
        }
        let near = self.samples(0.03);
        let over = |a: u64, d: &Heard| self.read.iter().any(|r| r.to.is_none_or(|e| a + near < e) && d.to.is_none_or(|e| e > r.from));
        let since = self.read_to.saturating_sub(self.samples(UNFOUND));
        let late: Vec<Heard> =
            self.drafts.iter().filter(|d| d.to.is_none_or(|e| e > since) && d.from >= since && !over(d.from, d)).copied().collect();
        // One the reading holds ends where a later quick one begins.
        if let (Some(l), Some(d)) = (out.last_mut().filter(|l| l.to.is_none()), late.first()) {
            l.to = Some(d.from);
        }
        out.extend(late);
        out
    }

    /// Past [`KEEP`], the notes up to [`STAYS`] before now are settled and their audio goes.
    fn trim(&mut self) {
        if self.now - self.from < self.samples(KEEP) {
            return;
        }
        let notes = self.extracted();
        let limit = (self.now - self.samples(STAYS)) as f64;
        // Cut in a rest, or where one note follows another.
        let last = notes.iter().rposition(|n| n.end <= limit);
        let cut = match last {
            Some(i) => notes.get(i + 1).map_or(limit, |n| ((notes[i].end + n.start) / 2.0).min(limit)),
            None => notes.first().map_or(limit, |n| (n.start - f64::from(self.rate) * 0.05).min(limit)),
        };
        let cut = (cut.max(self.from as f64) as u64).max(if last.is_none() && limit as u64 > self.from + self.samples(KEEP - STAYS) {
            limit as u64
        } else {
            0
        });
        self.settled.extend(notes.into_iter().filter(|n| n.end <= cut as f64 + 1.0));
        let gone = (cut - self.from) as usize;
        self.audio.drain(..gone.min(self.audio.len()));
        self.level_band.drain(..gone.min(self.level_band.len()));
        self.frames.retain(|f| f.at >= cut as f64);
        self.drafts.retain(|d| d.to.is_none_or(|e| e > cut));
        self.spans.retain(|s| s.1.is_none_or(|e| e > cut));
        self.from = cut;
    }
}

#[cfg(test)]
mod tests;
