//! The bars found in free playing, in the app (the finding itself is `beats`): the parts of the
//! roll's timeline played with the metronome off (see `grid`; no file shown) are read for their
//! tempo map off the UI thread, a second after the last note once there are enough, and again when corrected. The
//! roll draws its faint bar and beat lines where they were found (none ahead of the last note,
//! none while unsure), its strip chooses bars to loop on them, and a bar line dragged in the
//! strip pins it there (the others fit around it).
//!
//! **Corrections** ("found bars" in time & key: ÷2, ×2, shift, 3 ↔ 4, and the pins) are kept with
//! the capture they belong to, as a line appended to it (the latest holds), so a capture loaded
//! again comes back with them. The "found bars" switch hides it all (kept in the prefs).

use super::beats::{self, Corrections, TempoMap};
use super::roll::{GridLine, Phase};
use super::{Tangents, capture};
use std::sync::{Arc, Mutex};

/// Quiet after the last note before the timeline is read again (seconds on the room's clock).
const QUIET: f64 = 1.0;
/// How near a bar line a press in the strip takes it (points).
const GRAB: f32 = 5.0;

/// A reading under way: its number and, when done, what it found.
type Job = Arc<Mutex<Option<Option<TempoMap>>>>;

#[derive(Debug, Default)]
pub struct Found {
    /// Hidden (the switch; kept in the prefs).
    pub off: bool,
    pub map: Option<TempoMap>,
    /// The corrections of the timeline shown, and this visit's while a capture is loaded.
    pub fix: Corrections,
    pub live_fix: Option<Corrections>,
    /// The notes last read: (how many, the last onset); the corrections changed since.
    seen: (usize, f64),
    dirty: bool,
    job: Option<Job>,
    /// A bar line dragged in the strip: from where, to where.
    pub drag: Option<(f64, f64)>,
}

/// A correction from "found bars".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundMsg {
    Half,
    Double,
    Shift,
    Metre,
    /// The switch (true: pressed; the release does nothing).
    Switch(bool),
}

impl Found {
    pub fn new(off: bool) -> Found {
        Found { off, ..Default::default() }
    }

    /// Read again now (the corrections changed, another timeline shown).
    pub fn renew(&mut self) {
        self.dirty = true;
    }

    /// Another timeline: nothing found on it yet.
    pub fn reset(&mut self) {
        (self.map, self.seen, self.dirty, self.job, self.drag) = (None, (0, f64::MIN), true, None, None);
    }
}

impl super::RoomState {
    /// The found map shown now: some part of the timeline off the grid, no file, the switch on,
    /// sure enough.
    pub fn found_map(&self) -> Option<&TempoMap> {
        if !self.any_free() || self.shows_file() || self.found.off {
            return None;
        }
        // Corrected by the player: shown however sure (they said how it goes).
        let corrected = self.found.fix != Corrections::default();
        self.found.map.as_ref().filter(|m| (corrected || m.confidence >= beats::SHOWN) && m.beats.len() >= 2)
    }

    /// The roll's timeline as notes for the finder: those played off the grid.
    fn found_notes(&self) -> Vec<beats::Note> {
        let now = f64::from(self.time);
        self.roll.bars.iter().filter(|b| self.grid_at(b.start).is_none()).map(|b| (b.pitch, b.start, b.end.unwrap_or(now), b.vel)).collect()
    }

    /// The found bar and beat lines from `a` to `b` (the beats only where `min` seconds apart or
    /// more), the dragged line where it is dragged.
    pub fn found_grid(&self, a: f64, b: f64, min: f64) -> Vec<GridLine> {
        let Some(m) = self.found_map() else { return Vec::new() };
        let dense = m.beats.windows(2).next().is_some_and(|w| w[1] - w[0] < min);
        let mut out = Vec::new();
        let mut bar = 0usize;
        for (i, &t) in m.beats.iter().enumerate() {
            let is_bar = m.bar_starts.get(bar) == Some(&i);
            if is_bar {
                bar += 1;
            }
            let t = match self.found.drag {
                Some((from, to)) if is_bar && (t - from).abs() < 1e-6 => to,
                _ => t,
            };
            // (Only where the timeline is off the grid: a part played to the metronome has its.)
            if t >= a && t <= b && (is_bar || !dense) && out.len() < 2000 && self.grid_at(t).is_none() {
                out.push(GridLine { t, bar: is_bar, number: u32::try_from(bar).unwrap_or(0) });
            }
        }
        out
    }
}

/// The timeline read (off the UI thread; in tests at once).
fn start(notes: Vec<beats::Note>, fix: Corrections) -> Job {
    let job: Job = Arc::new(Mutex::new(None));
    let out = Arc::clone(&job);
    let run = move || {
        let m = beats::analyse(&notes, &fix);
        if let Ok(mut o) = out.lock() {
            *o = Some(m);
        }
    };
    if cfg!(test) {
        run();
    } else {
        std::thread::spawn(run);
    }
    job
}

impl Tangents {
    /// Upkeep on every tick: a reading done taken; a new one begun when the notes changed and
    /// have rested a second (and there are enough), or the corrections changed. Nothing when
    /// nothing changed.
    pub(super) fn room_found_tick(&mut self) {
        let r = &mut self.room;
        if let Some(job) = &r.found.job {
            let done = job.lock().ok().and_then(|mut o| o.take());
            match done {
                Some(m) => {
                    r.found.map = m;
                    r.found.job = None;
                }
                None => return,
            }
        }
        if !r.any_free() || r.shows_file() || r.found.off {
            return;
        }
        let seen = (r.roll.bars.len(), r.roll.bars.iter().map(|b| b.start).fold(f64::MIN, f64::max));
        let changed = seen != r.found.seen;
        let rested = r.loaded.is_some() || f64::from(r.time) - seen.1 >= QUIET;
        if r.found.dirty || (changed && rested && seen.0 >= beats::MIN_EVENTS) {
            r.found.seen = seen;
            r.found.dirty = false;
            r.found.job = Some(start(r.found_notes(), r.found.fix.clone()));
        }
    }

    /// A correction from "found bars": kept with the capture, read again.
    pub(super) fn room_found(&mut self, m: FoundMsg) {
        let shown = self.room.found_map().is_some();
        let f = &mut self.room.found;
        match m {
            FoundMsg::Switch(true) => {
                f.off = !f.off;
                f.renew();
                self.room_save_prefs();
                return;
            }
            FoundMsg::Switch(false) => return,
            _ if !shown => return,
            FoundMsg::Half => f.fix.level = (f.fix.level - 1).max(-2),
            FoundMsg::Double => f.fix.level = (f.fix.level + 1).min(2),
            FoundMsg::Shift => {
                // The pins say where bars begin: shifting lets them go.
                f.fix.pins.clear();
                f.fix.shift = (f.fix.shift + 1) % f.map.as_ref().map_or(4, |m| m.beats_per_bar.max(1));
            }
            FoundMsg::Metre => {
                let now = f.map.as_ref().map_or(4, |m| m.beats_per_bar);
                f.fix.metre = Some(if now == 3 { 4 } else { 3 });
                f.fix.shift = 0;
            }
        }
        self.room_found_keep();
    }

    /// The corrections kept (a line appended to the capture shown) and read again.
    fn room_found_keep(&mut self) {
        self.room.found.renew();
        let line = capture::Line::Bars { fix: self.room.found.fix.clone() };
        match self.room.loaded.clone() {
            Some(path) => {
                let mut c = capture::Capture::new(self.room.capture.off);
                c.path = Some(path.into());
                c.waiting_push(&line);
                if let Err(e) = c.flush() {
                    self.status = Some((format!("could not keep the bars: {e}"), std::time::Instant::now()));
                }
            }
            None => self.room_put(&line),
        }
    }

    /// Whether a press in the strip at `t` takes a found bar line (none near a band's end).
    fn room_found_line(&self, t: f64) -> Option<f64> {
        let r = &self.room;
        let near = f64::from(GRAB) / f64::from(r.zoom.max(1e-3));
        if r.loop_span().is_some_and(|(a, b)| (t - a).abs() <= near || (t - b).abs() <= near) {
            return None;
        }
        let m = r.found_map()?;
        m.bar_times().into_iter().filter(|b| (b - t).abs() <= near).min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()))
    }

    /// The strip with a found bar line: pressed on one, it is dragged; let go, it is pinned there
    /// (a pin it was replaced). False: not a bar line's gesture.
    pub(super) fn room_found_strip(&mut self, phase: Phase, t: f64) -> bool {
        match phase {
            Phase::Press => {
                let Some(line) = self.room_found_line(t) else { return false };
                self.room.found.drag = Some((line, line));
                true
            }
            Phase::Drag => {
                let Some(d) = &mut self.room.found.drag else { return false };
                d.1 = t;
                true
            }
            Phase::Let => {
                let Some((from, _)) = self.room.found.drag else { return false };
                let to = t;
                let f = &mut self.room.found;
                let beat = f.map.as_ref().map_or(0.5, |m| 60.0 / m.bpm(None));
                f.fix.pins.retain(|p| (p - from).abs() > beat * 0.3 && (p - to).abs() > beat * 0.3);
                f.fix.pins.push(to);
                f.fix.pins.sort_by(f64::total_cmp);
                // Shown where it was let go until the reading comes.
                if let Some(m) = &mut f.map
                    && let Some(i) = m.bar_starts.iter().copied().find(|i| (m.beats[*i] - from).abs() < 1e-6)
                {
                    m.beats[i] = to;
                }
                f.drag = None;
                self.room_found_keep();
                true
            }
        }
    }

    /// Another timeline shown (a capture loaded or let go): its own corrections, read again.
    pub(super) fn room_found_switch(&mut self, fix: Option<Corrections>) {
        let f = &mut self.room.found;
        match fix {
            Some(fix) => {
                if f.live_fix.is_none() {
                    f.live_fix = Some(f.fix.clone());
                }
                f.fix = fix;
            }
            None => {
                if let Some(live) = f.live_fix.take() {
                    f.fix = live;
                }
            }
        }
        f.reset();
    }

    /// "≈ 92 bpm · 4/4", or what stands in its place.
    pub(super) fn room_found_words(&self) -> String {
        let r = &self.room;
        if r.found.off {
            return "hidden".into();
        }
        if !r.any_free() {
            return "the metronome's".into();
        }
        match r.found_map() {
            Some(m) => format!("≈ {:.0} bpm · {}/{}", m.bpm(None), m.beats_per_bar, r.meter.1),
            None if r.found.job.is_some() => "listening…".into(),
            None => "none yet".into(),
        }
    }
}

impl Tangents {
    /// The look's step `piano-room:found` (`loop`: a loop chosen on two found bars): eight bars
    /// played freely (the tempo swaying 76 … 100 bpm, the left hand's bass on each bar's first
    /// beat, chords, a tune), the bars found and drawn; time & key open.
    pub(super) fn look_room_found(&mut self, with_loop: bool) -> bool {
        let chords: [(u8, [u8; 3]); 4] = [(36, [60, 64, 67]), (33, [60, 64, 69]), (29, [60, 65, 69]), (31, [59, 62, 67])];
        let mut t = 1.0;
        let mut notes: Vec<beats::Note> = Vec::new();
        for k in 0..32usize {
            let beat = 60.0 / (88.0 + 12.0 * (k as f64 * 0.35).sin());
            let (bass, up) = chords[(k / 4) % 4];
            if k % 4 == 0 {
                notes.push((bass, t, t + beat * 1.8, 96));
            }
            if k % 2 == 1 {
                notes.extend(up.map(|p| (p, t, t + beat * 0.8, 64)));
            }
            notes.push((up[k % 3] + 12, t, t + beat * 0.45, 76));
            notes.push((up[(k + 1) % 3] + 12, t + beat * 0.5, t + beat * 0.9, 58));
            t += beat;
        }
        let r = &mut self.room;
        r.roll.bars = notes.iter().map(|&(pitch, start, end, vel)| super::roll::Bar { pitch, start, end: Some(end), vel }).collect();
        r.roll.bars.sort_by(|a, b| a.start.total_cmp(&b.start));
        (r.roll.lo, r.roll.hi) = (33.0, 86.0);
        r.time = (t + 1.5) as f32;
        r.metronome = false;
        r.regions = super::grid::Regions::whole(None);
        r.found.map = beats::analyse(&notes, &r.found.fix);
        r.found.seen = (r.roll.bars.len(), r.roll.bars.iter().map(|b| b.start).fold(f64::MIN, f64::max));
        r.zoom = 46.0;
        r.view = Some(t * 0.55);
        if with_loop && let Some(m) = &r.found.map {
            let bars = m.bar_times();
            if bars.len() > 4 {
                r.band = Some((bars[2], bars[4]));
                r.band_file = false;
            }
        }
        // The panel on sound, where the bars found are (its time group).
        r.panel.expanded = true;
        (r.panel.rest, r.panel.shown) = (crate::ui::crossfader::Rest::Left, 0.0);
        true
    }
}
