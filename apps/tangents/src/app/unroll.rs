//! Sessions, stage 2: a recorded session unrolled into a linear arrangement (see
//! `app::arrangement` for where it is kept, compared and exported).
//!
//! **From what.** The project as it was on the history step the recording began on (read back
//! from the history, never the project as it is now; a step no longer there falls back to the
//! project as it is, with a caveat), opened headless, and the session's event log.
//!
//! **Clips.** The recording's playing stretches are cut into the loop's passes
//! (`model::unroll::pieces`); every track gets one clip per pass, as it played that pass:
//! - MIDI: the notes heard, with the shuffle and the time warp baked into their times (to the nearest tick), the
//!   chord field's re-pitching applied, a code pattern's pass for that pass, a piano roll part's
//!   window as it falls on the pass (on the free clock when it plays through), and the drum row
//!   mutes in force at each hit (muted hits are left out). Sound variations ride along.
//! - Audio: loops and one-shots as laid out in the pass; one-shots that keep playing and
//!   bar-locked long loops on the free clock, cut at the pass lines.
//! - Stopped tracks have no clips; tracks whose own sound is off are muted.
//!
//! **Lanes.** Mutes and solos become each track's mute lane (heard: muted, or another soloed);
//! the pointer's moves of faders, pans, sends, instrument and effect parameters (tg-chop's
//! included) become the parameter's lane, held between moves; the modulation matrix (its curves
//! and its controller rows, with the controllers' logged values) is evaluated every 10 ms and
//! written into the lanes of its targets, so nothing of the matrix runs in the arrangement.
//! A parameter with a lane of its own in the loop keeps that lane, tiled pass by pass, and its
//! moves are left out (as the lane won while playing).
//!
//! **The free clock.** Parts that play through, code pattern passes, one-shots that keep playing,
//! bar-locked loops and the matrix count passes on the free clock, which starts where playback
//! started. A session begun on a running loop does not know how long it had run: it is taken as
//! starting with the session (a caveat says so when it matters).
//!
//! Not carried over (listed in `arrangement.json`): drum variance (the written hits play), the
//! keep-pitch stretch of loops (they play vari-speed), the performance panel and the matrix's
//! velocity targets, MIDI out.

use super::Tangents;
use crate::model::drums::DrumMap;
use crate::model::project::Store;
use crate::model::sessions::SessionMeta;
use crate::model::unroll::{self as un, ArrangeMeta, ArrangedTrack, Event, Piece};
use crate::studio::Studio;
use soundcraft_engine::model::soundcraft_midi::{Note, Sequence};
use soundcraft_engine::model::{AutoParam, AutomationLane, AutomationMode, AutomationPoint, Clip, ClipContent, Session, Track, TrackKind};
use soundcraft_mix::{ModConnection, ModLink, ModParam, ModTarget, Modulation, PartWindow};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// The matrix is read this often (frames) for its lanes.
const MOD_STEP: i64 = 480;
/// A move this long after the one before starts from where that one left the control.
const HOLD: i64 = 1024;

/// Opens project `project` of `store` headless as it was on history step `step` (none, or a step
/// that cannot be read: as it is now, with the caveat why). Nothing of it is written.
pub fn open_snapshot(store: &Store, project: &str, step: Option<&str>) -> Result<(Tangents, Option<String>), String> {
    let dir = store.dir(project);
    let from_step = step.map(|st| {
        let h = crate::history::History::open(&dir);
        let r = h.load(st).map(|state| (h.read(|t| t.steps().cloned().collect::<Vec<_>>()), state));
        (h, r)
    });
    let (studio, meta, caveat) = match from_step {
        Some((h, Ok((_, state)))) => {
            let mut s = state.session;
            let file = store.session_path(project);
            let missing = soundcraft_engine::io::decode_missing_sources(&mut s, &file);
            if !missing.is_empty() {
                // Audio that has moved since (into the project, when it was saved).
                for src in &mut s.sources {
                    if let Some(p) = h.read(|t| t.alias(&crate::history::AudioKey::of(src)).map(str::to_string)) {
                        src.path = p;
                    }
                }
                let _ = soundcraft_engine::io::decode_missing_sources(&mut s, &file);
            }
            let studio = Studio::from_session(s)?;
            let (studio, meta) = super::Projects::prepare(store, studio, state.meta)?;
            (studio, meta, None)
        }
        Some((_, Err(e))) => {
            let (st, m) = super::Projects::load(store, project)?;
            (st, m, Some(format!("the step the recording began on could not be read ({e}): unrolled from the project as it is now")))
        }
        None => {
            let (st, m) = super::Projects::load(store, project)?;
            (st, m, Some("no history step was recorded: unrolled from the project as it is now".to_string()))
        }
    };
    let rev = studio.engine.revision;
    let mut p = super::Projects::new(Some(store.clone()), meta, rev);
    p.history = None;
    let mut a = Tangents::with(studio, p);
    a.dialogs = false;
    a.agent_mode();
    Ok((a, caveat))
}

/// The loop as the snapshot plays it: everything the loop engine does on the fly, read out.
struct Loop {
    s: Session,
    start: i64,
    end: i64,
    pass_ticks: i64,
    swing: BTreeMap<u64, f64>,
    warps: Option<Arc<soundcraft_mix::Warps>>,
    parts: BTreeMap<u64, PartWindow>,
    passes: BTreeMap<u64, u32>,
    chords: BTreeMap<u64, crate::model::depth::Voiced>,
    stopped: Vec<u64>,
    silent: Vec<u64>,
    locked: BTreeMap<u64, i64>,
    free: BTreeMap<u64, bool>,
    drums: BTreeMap<u64, &'static DrumMap>,
    /// The matrix's table, where it moves the chord field's depth.
    depth: Option<Depths>,
}

/// The chord field's depth as the matrix moved it (its curves; a controller where it rests).
struct Depths {
    table: Arc<Modulation>,
    set: soundcraft_mix::PitchDepth,
    session: Session,
}

impl Depths {
    /// The depth `at` samples into piece `p`.
    fn at(&self, p: &Piece, at: f64) -> soundcraft_mix::PitchDepth {
        let d = at as i64;
        let mut out = Vec::new();
        self.table.look(self.table.passes_at(&self.session, p.from + d, Some(p.clock + d)), &mut out);
        let of = |k: ModParam| self.table.targets().iter().position(|t| t.param == k).and_then(|i| out.get(i)).copied().filter(|v| !v.is_nan());
        soundcraft_mix::PitchDepth { percent: of(ModParam::ChordDepth).unwrap_or(self.set.percent), dim: of(ModParam::ChordDim).map_or(self.set.dim, |v| v >= 0.5) }
    }
}

impl Loop {
    fn of(a: &Tangents) -> Loop {
        let st = &a.studio;
        let s = st.engine.session().clone();
        let (start, end) = st.loop_range();
        let sw = st.swing_arc();
        let ids: Vec<u64> = s.tracks.iter().map(|t| t.id.0).collect();
        Loop {
            start,
            end,
            pass_ticks: st.total_ticks(),
            swing: ids.iter().map(|t| (*t, f64::from(sw.amount_for(soundcraft_engine::model::TrackId(*t))))).collect(),
            warps: st.engine.warps.clone(),
            parts: st.part_windows().into_iter().map(|(t, w)| (t.0, w)).collect(),
            passes: st.pattern_passes.iter().filter(|(_, n)| *n > 1).map(|(t, n)| (t.0, *n)).collect(),
            chords: st.chord_maps.iter().filter(|(_, m)| !m.is_identity()).map(|(t, m)| (t.0, m.clone())).collect(),
            stopped: st.stopped_sounding().iter().map(|t| t.0).collect(),
            silent: st.silent.iter().map(|t| t.0).collect(),
            locked: st.locked_loops().into_iter().map(|(t, at)| (t.0, at)).collect(),
            free: super::audio::free_tracks(st, &a.projects.meta.tracks).into_iter().map(|(t, r)| (t.0, r)).collect(),
            drums: st.drum_tracks().iter().map(|d| (d.track.0, st.drum_map_of(d.track))).collect(),
            depth: a.matrix.table.clone().filter(|_| a.depth_moves()).map(|table| Depths { table, set: st.chord_depth, session: s.clone() }),
            s,
        }
    }

    fn len(&self) -> i64 {
        self.end - self.start
    }

    fn ticks_f(&self, samples: f64) -> f64 {
        let whole = samples.floor();
        let a = self.s.tempo.samples_to_ticks_f(whole as i64, self.s.sample_rate);
        let b = self.s.tempo.samples_to_ticks_f(whole as i64 + 1, self.s.sample_rate);
        a + (b - a) * (samples - whole)
    }

    /// Where tick `t` (fractional) falls, in samples (fractional).
    fn samples_f(&self, t: f64) -> f64 {
        let whole = t.floor();
        let a = self.s.tempo.tick_to_samples(whole as i64, self.s.sample_rate) as f64;
        let b = self.s.tempo.tick_to_samples(whole as i64 + 1, self.s.sample_rate) as f64;
        a + (b - a) * (t - whole)
    }

    /// Where timeline tick `t` sounds on track `track`, swung (samples, fractional).
    fn swung(&self, track: u64, t: f64) -> f64 {
        let amount = self.swing.get(&track).copied().unwrap_or(0.0);
        self.samples_f(if amount > 0.0 { soundcraft_mix::swung_tick(t, amount) } else { t })
    }
}

impl Loop {
    /// Where note `idx` of `notes`, moved to start at clip tick `start`, starts and ends on track
    /// `track` (samples, fractional), its clip from tick `base` on, playing within `bounds`; `by`
    /// ticks later all of it.
    fn heard(&self, track: u64, (notes, idx): (&[Note], usize), start: i64, (base, bounds, by): (i64, (i64, i64), f64)) -> (f64, f64) {
        let n = Note { start, ..notes[idx] };
        let (on_t, len) = ((base + start) as f64 + by, n.length as f64);
        let Some(warp) = self.warps.as_deref().and_then(|w| w.of(soundcraft_engine::model::TrackId(track))) else {
            return (self.swung(track, on_t), self.swung(track, on_t + len));
        };
        let groove = soundcraft_mix::Groove { swing: self.swing.get(&track).copied().unwrap_or(0.0), warp: Some(warp) };
        let (on, off) = soundcraft_mix::note_ticks(&groove, (notes, idx), &n, base, bounds);
        (self.samples_f(on + by), self.samples_f(off + by))
    }
}

/// A note heard in a piece: when (samples after the piece's start), how long (samples), the note.
type Heard = (f64, f64, Note);

/// The notes track `t` plays in piece `p` (written clips, a pattern's pass, the shuffle).
fn clip_notes(l: &Loop, t: &Track, p: &Piece) -> Vec<Heard> {
    timeline_notes(l, t, p, |_| true)
}

/// [`clip_notes`] of the notes on the channels `takes` has.
fn timeline_notes(l: &Loop, t: &Track, p: &Piece, takes: impl Fn(u8) -> bool) -> Vec<Heard> {
    let sr = l.s.sample_rate;
    let pass = l.passes.get(&t.id.0).map(|n| (p.pass(l.len()).rem_euclid(i64::from(*n)), l.pass_ticks));
    let chase = p.clock == p.from;
    let (from, to) = (p.from as f64, p.to as f64);
    let mut out = Vec::new();
    for clip in t.clips().iter().filter(|c| !c.muted) {
        let ClipContent::Midi { sequence } = &clip.content else { continue };
        let base = l.s.tempo.samples_to_ticks(clip.start, sr);
        let clip_end = clip.end() as f64;
        for (i, n) in sequence.notes.iter().enumerate().filter(|(_, n)| takes(n.channel)) {
            let mut start = n.start;
            if let Some((k, ticks)) = pass.filter(|(_, t)| *t > 0)
                && soundcraft_mix::PATTERN_CHANNELS.contains(&n.channel)
            {
                let q = start.div_euclid(ticks);
                if q != k {
                    continue;
                }
                start -= q * ticks;
            }
            let (on, off) = l.heard(t.id.0, (&sequence.notes, i), start, (base, soundcraft_mix::WARP_OPEN, 0.0));
            let off = off.min(clip_end).min(to);
            if on >= clip_end {
                continue;
            }
            if (from..to).contains(&on) {
                out.push((on - from, off - on, *n));
            } else if chase && on < from && off > from {
                out.push((0.0, off - from, *n));
            }
        }
    }
    out
}

/// The notes a piano roll part's window plays in piece `p` (see `soundcraft_mix::PartWindow`), and
/// those canvas shapes send to the track, which play on the timeline (see `sends`).
fn part_notes(l: &Loop, t: &Track, p: &Piece, w: PartWindow) -> Vec<Heard> {
    let Some((clip, seq)) = t.clips().iter().find_map(|c| if let ClipContent::Midi { sequence } = &c.content { Some((c, sequence)) } else { None })
    else {
        return Vec::new();
    };
    let _ = clip;
    let clock = if w.free { p.clock } else { p.from };
    let (ca, cb) = (l.ticks_f(clock as f64), l.ticks_f((clock + p.len()) as f64));
    let loop_from = l.ticks_f(p.from as f64);
    let len = w.len.max(1);
    let sent = |ch: u8| soundcraft_mix::PATTERN_CHANNELS.contains(&ch);
    let mut out = timeline_notes(l, t, p, sent);
    let mut j = ((ca - w.anchor as f64) / len as f64).floor() as i64 - 1;
    loop {
        let cs = w.anchor + j * len;
        if cs as f64 >= cb {
            break;
        }
        for (i, n) in seq.notes.iter().enumerate().filter(|(_, n)| !sent(n.channel) && (w.from..w.from + len).contains(&n.start)) {
            let rel = n.start - w.from;
            let on = (cs + rel) as f64;
            if !(ca..cb).contains(&on) {
                continue;
            }
            // (Warped where it is in the clip, as its window plays it.)
            let by = loop_from + (on - ca) - n.start as f64;
            let (a, b) = l.heard(t.id.0, (&seq.notes, i), n.start, (0, (w.from, w.from + len), by));
            let a = a.max(p.from as f64);
            let b = b.min(l.swung(t.id.0, loop_from + ((cs + len) as f64 - ca))).min(p.to as f64);
            out.push((a - p.from as f64, b - a, *n));
        }
        j += 1;
    }
    out
}

/// Re-pitches by the chord field and leaves out the hits of muted rows (at the time each
/// sounds), as the loop did.
fn finish_notes(l: &Loop, t: &Track, p: &Piece, rows: &[(u64, Vec<bool>)], heard: Vec<Heard>) -> Vec<Heard> {
    let map = l.chords.get(&t.id.0);
    let drums = l.drums.get(&t.id.0);
    let tpq = soundcraft_engine::model::time::TICKS_PER_QUARTER;
    heard
        .into_iter()
        .filter_map(|(at, len, mut n)| {
            if let (Some(d), Some(muted)) = (drums, un::at(rows, u64::try_from(p.at + at as i64).unwrap_or(0))) {
                let off = muted.iter().enumerate().any(|(row, m)| *m && d.note(row) == n.pitch);
                if off {
                    return None;
                }
            }
            if let Some(m) = map
                && n.channel != soundcraft_mix::VERBATIM_CHANNEL
            {
                let on_t = l.ticks_f(p.from as f64 + at);
                let strong = (on_t.round() as i64).rem_euclid(tpq) == 0 || n.length >= tpq;
                let (pitch, gain) = m.played(n.pitch & 0x7F, n.start, strong, l.depth.as_ref().map_or(m.depth, |d| d.at(p, at)));
                n.pitch = pitch;
                n.velocity = soundcraft_mix::gained(n.velocity, gain);
            }
            Some((at, len, n))
        })
        .collect()
}

/// A MIDI clip at `at` (arrangement samples) `len` long of the notes heard (and the clip's
/// controllers in the range).
fn midi_clip(arr: &mut Session, name: String, p: &Piece, heard: &[Heard]) -> Clip {
    let sr = arr.sample_rate;
    let t0 = arr.tempo.samples_to_ticks_f(p.at, sr);
    let ticks = |s: f64| {
        let whole = s.floor();
        let a = arr.tempo.samples_to_ticks_f(whole as i64, sr);
        let b = arr.tempo.samples_to_ticks_f(whole as i64 + 1, sr);
        a + (b - a) * (s - whole)
    };
    let mut seq = Sequence::default();
    for (at, len, n) in heard {
        let on = ticks(p.at as f64 + at) - t0;
        let off = ticks(p.at as f64 + at + len.max(0.0)) - t0;
        let start = on.round() as i64;
        seq.notes.push(Note { start: start.max(0), length: ((off.round() as i64) - start).max(1), ..*n });
    }
    seq.notes.sort_by_key(|n| (n.start, n.pitch));
    let id = arr.new_clip_id();
    Clip::midi(id, name, p.at, p.len().max(1), seq)
}

/// The audio of `c` (a clip of the loop) from its timeline position `pos` for `n` samples,
/// placed at arrangement sample `at`.
fn audio_piece(arr: &mut Session, c: &Clip, pos: i64, n: i64, at: i64, name: &str) -> Option<Clip> {
    let ClipContent::Audio { source, offset } = c.content else { return None };
    let a = pos.max(c.start);
    let b = (pos + n).min(c.end());
    if b <= a {
        return None;
    }
    let stretch = if c.stretch.is_finite() && c.stretch > 0.0 { c.stretch } else { 1.0 };
    let mut out = c.clone();
    out.id = arr.new_clip_id();
    out.name = name.to_string();
    out.start = at + (a - pos);
    out.length = b - a;
    out.loop_id = None;
    out.group = None;
    out.content = ClipContent::Audio { source, offset: offset + ((a - c.start) as f64 / stretch).round() as i64 };
    if a > c.start {
        out.fade_in = soundcraft_engine::model::Fade::default();
    }
    if b < c.end() {
        out.fade_out = soundcraft_engine::model::Fade::default();
    }
    out.gain_env.clear();
    Some(out)
}

/// An audio track's clips in piece `p`: as laid out in the pass, or on the free clock (a
/// one-shot that keeps playing, a bar-locked loop), cut where they jump.
fn audio_clips(l: &Loop, arr: &mut Session, t: &Track, p: &Piece, name: &str) -> Vec<Clip> {
    let id = t.id.0;
    let audio: Vec<&Clip> = t.clips().iter().filter(|c| matches!(c.content, ClipContent::Audio { .. }) && !c.muted).collect();
    let on_clock = l.locked.get(&id).map(|a| (true, *a, true)).or_else(|| l.free.get(&id).map(|r| (false, 0, *r)));
    let Some((locked, anchor, repeat)) = on_clock else {
        return audio.iter().filter_map(|c| audio_piece(arr, c, p.from, p.len(), p.at, name)).collect();
    };
    let Some(c) = audio.first() else { return Vec::new() };
    let mut out = Vec::new();
    let mut d = 0i64;
    while d < p.len() {
        let room = usize::try_from(p.len() - d).unwrap_or(usize::MAX);
        let clock = p.clock + d;
        let (pos, run) = if locked {
            soundcraft_mix::locked_at(c.start, c.length, anchor, clock, room)
        } else {
            soundcraft_mix::cycle_at(c.start, c.length, clock, room, repeat)
        };
        let run = i64::try_from(run).unwrap_or(1).max(1);
        if let Some(pos) = pos
            && let Some(clip) = audio_piece(arr, c, pos, run, p.at + d, name)
        {
            out.push(clip);
        }
        d += run;
    }
    out
}

/// Lane points `(param, value)` for a matrix target at `v` (its units); none for what has no
/// lane (a drum row's velocity; its mute is in the clips' notes, see [`Played::row_mutes`]).
fn lane_values(t: &Track, p: &ModParam, v: f32) -> Vec<(AutoParam, f32)> {
    match p {
        ModParam::Volume => vec![(AutoParam::Volume, v)],
        ModParam::Pan if t.mixer.pan.len() >= 2 => {
            let (l, r) = crate::model::mix::pans_for(v);
            vec![(AutoParam::Pan(0), l), (AutoParam::Pan(1), r)]
        }
        ModParam::Pan => vec![(AutoParam::Pan(0), v)],
        ModParam::Send(i) => vec![(AutoParam::SendLevel(*i), v)],
        ModParam::Plugin { slot, param } if *slot == soundcraft_mix::INSTRUMENT_SLOT => vec![(soundcraft_mix::instrument_param(param), v)],
        ModParam::Plugin { slot, param } => {
            u8::try_from(*slot).map(|s| vec![(AutoParam::Plugin { slot: s, param: param.clone() }, v)]).unwrap_or_default()
        }
        ModParam::Variance(w) => {
            let which = if *w == 0 { soundcraft_mix::VARIANCE_INTENSITY } else { soundcraft_mix::VARIANCE_PREDICT };
            vec![(soundcraft_mix::variance_param(which), v)]
        }
        ModParam::AuxSolo => vec![(soundcraft_mix::aux_solo_param(), v)],
        ModParam::Gain => vec![(soundcraft_mix::gain_param(), v)],
        ModParam::Velocity(_) | ModParam::RowMute(_) | ModParam::BendRange | ModParam::ChordDepth | ModParam::ChordDim => Vec::new(),
    }
}

/// Lanes being made: by track, by parameter (its label), the lane and whence it came.
#[derive(Default)]
struct Lanes {
    by: BTreeMap<u64, BTreeMap<String, AutomationLane>>,
}

impl Lanes {
    fn has(&self, track: u64, p: &AutoParam) -> bool {
        self.by.get(&track).is_some_and(|m| m.contains_key(&format!("{p:?}")))
    }

    fn lane(&mut self, track: u64, p: &AutoParam) -> &mut AutomationLane {
        self.by.entry(track).or_default().entry(format!("{p:?}")).or_insert_with(|| AutomationLane::new(p.clone()))
    }

    fn push(&mut self, track: u64, p: &AutoParam, at: i64, v: f32) {
        self.lane(track, p).points.push(AutomationPoint { at, value: v });
    }
}

/// The loop's own lanes, tiled pass by pass.
fn tile_lanes(l: &Loop, pieces: &[Piece], lanes: &mut Lanes) {
    for t in &l.s.tracks {
        for lane in t.automation.iter().filter(|x| !x.points.is_empty()) {
            for p in pieces {
                let first = lane.value_at(p.from, 0.0);
                lanes.push(t.id.0, &lane.param, p.at, first);
                for pt in lane.points.iter().filter(|x| x.at > p.from && x.at < p.to) {
                    lanes.push(t.id.0, &lane.param, p.at + (pt.at - p.from), pt.value);
                }
                lanes.push(t.id.0, &lane.param, p.at + p.len() - 1, lane.value_at(p.to - 1, first));
            }
        }
    }
}

/// The matrix as it played into its targets' lanes. Returns what it could not carry.
fn matrix_lanes(l: &Loop, played: Played, lanes: &mut Lanes) -> Vec<String> {
    for (target, s) in played.targets.iter().zip(played.series) {
        let Some(t) = l.s.track(target.track) else { continue };
        for (at, v) in un::thin(&s, 1e-3 * (1.0 + s.iter().map(|x| x.1.abs()).fold(0.0, f32::max))) {
            for (param, x) in lane_values(t, &target.param, v) {
                lanes.push(t.id.0, &param, at, x);
            }
        }
    }
    played.lost
}

/// The matrix's targets as they played: each one's values over the arrangement, and what could
/// not be carried.
#[derive(Default)]
struct Played {
    targets: Vec<ModTarget>,
    series: Vec<Vec<(i64, f32)>>,
    lost: Vec<String>,
}

/// The mixer's modulation cell, in samples: a hit plays by the mute's value at its end.
const CELL: i64 = 128;

impl Played {
    /// Track `track`'s muted rows over time (`own`, their own mutes): a row whose mute the matrix
    /// drives as it had it (a hit in a cell plays as at the cell's end, see `Mods::muted`).
    fn row_mutes(&self, track: soundcraft_engine::model::TrackId, map: Option<&DrumMap>, own: Vec<(u64, Vec<bool>)>) -> Vec<(u64, Vec<bool>)> {
        let Some(map) = map else { return own };
        let mut driven: Vec<(usize, Vec<(u64, bool)>)> = Vec::new();
        for (t, s) in self.targets.iter().zip(&self.series).filter(|(t, _)| t.track == track) {
            let ModParam::RowMute(pitch) = t.param else { continue };
            let Some(row) = map.row_of(pitch) else { continue };
            let mut line: Vec<(u64, bool)> = Vec::new();
            let mut from = 0;
            for (at, v) in s {
                if line.last().is_none_or(|x| x.1 != (*v >= 0.5)) {
                    line.push((from, *v >= 0.5));
                }
                from = u64::try_from(at + 1 - (CELL - 1)).unwrap_or(0);
            }
            driven.push((row, line));
        }
        if driven.is_empty() {
            return own;
        }
        let mut marks: Vec<u64> = own.iter().map(|x| x.0).chain(driven.iter().flat_map(|d| d.1.iter().map(|x| x.0))).collect();
        marks.sort_unstable();
        marks.dedup();
        marks
            .into_iter()
            .map(|f| {
                let mut now = un::at(&own, f).cloned().unwrap_or_default();
                now.resize(crate::model::drums::ROWS.len(), false);
                for (row, line) in &driven {
                    if let (Some(m), Some(on)) = (now.get_mut(*row), un::at(line, f)) {
                        *m = *on;
                    }
                }
                (f, now)
            })
            .collect()
    }
}

/// The modulation matrix as it played: its curve rows and its controller rows (fed the logged
/// values), evaluated every [`MOD_STEP`] while playing.
fn matrix_played(a: &Tangents, l: &Loop, pieces: &[Piece], events: &[Event]) -> Played {
    let mut lost = Vec::new();
    let mut conns: Vec<ModConnection> = a.matrix_built().conns.into_iter().filter(|c| c.live.is_none() && c.scope.parts.is_none()).collect();
    let mut cells: Vec<(Arc<AtomicU32>, Vec<(u64, f32)>)> = Vec::new();
    let logged = un::cells(events);
    for r in a.projects.meta.matrix.rows.iter().filter(|r| r.enabled) {
        let crate::model::matrix::Source::Control { .. } = &r.source else { continue };
        if !r.parts.is_empty() {
            continue;
        }
        let targets: Vec<ModLink> =
            r.targets.iter().filter_map(|k| a.resolve_target(&k.target).ok().map(|target| ModLink { target, min: k.min, max: k.max })).collect();
        let values = logged.get(&r.id).cloned().unwrap_or_default();
        if targets.is_empty() || values.is_empty() {
            continue;
        }
        let st = r.standard();
        let cell = soundcraft_mix::live_cell(values[0].1);
        cells.push((Arc::clone(&cell), values));
        conns.push(ModConnection {
            signal: Arc::from(Vec::new()),
            ratio: 1.0,
            depth: st.depth,
            gain: st.gain,
            targets,
            live: Some(cell),
            driven: None,
            scope: soundcraft_mix::ModScope::default(),
        });
    }
    if a.projects.meta.matrix.rows.iter().any(|r| r.enabled && !r.parts.is_empty()) {
        lost.push("matrix rows tied to parts".to_string());
    }
    if !a.matrix_built().drivers.is_empty() {
        lost.push("the performance panel's drives of the matrix".to_string());
    }
    let table = Modulation::new(0, l.pass_ticks, conns);
    if table.is_empty() {
        return Played { lost, ..Played::default() };
    }
    let targets: Vec<ModTarget> = table.targets().to_vec();
    if targets.iter().any(|t| matches!(t.param, ModParam::Velocity(_))) {
        lost.push("matrix rows on drum row velocities".to_string());
    }
    let mut out = Vec::with_capacity(targets.len());
    let mut series: Vec<Vec<(i64, f32)>> = vec![Vec::new(); targets.len()];
    for p in pieces {
        let mut d = 0;
        while d <= p.len() {
            let frame = u64::try_from(p.at + d).unwrap_or(0);
            for (cell, values) in &cells {
                if let Some(v) = un::at(values, frame) {
                    cell.store(v.to_bits(), Ordering::Relaxed);
                }
            }
            let passes = table.passes_at(&l.s, p.from + d.min(p.len() - 1), Some(p.clock + d));
            table.evaluate(passes, &mut out);
            for (s, v) in series.iter_mut().zip(&out) {
                s.push((p.at + d.min(p.len() - 1), *v));
            }
            d += MOD_STEP;
        }
    }
    Played { targets, series, lost }
}

/// The pointer's moves (and device bindings), each target's lane: where it was, then each move,
/// held in between. Targets with a lane already (the loop's, the matrix's) are left out.
fn move_lanes(a: &Tangents, l: &Loop, events: &[Event], lanes: &mut Lanes) -> Vec<String> {
    let mut lost = Vec::new();
    for (target, values) in un::moves(events).into_values() {
        let Ok(t) = serde_json::from_value::<crate::model::matrix::Target>(target) else { continue };
        let Ok(resolved) = a.resolve_target(&t) else {
            lost.push(format!("moves of {}", a.target_label(&t)));
            continue;
        };
        let Some(track) = l.s.track(resolved.track) else { continue };
        let first = a.target_travel(&t).unwrap_or(values[0].1);
        let params = lane_values(track, &resolved.param, resolved.range.value(first));
        if params.is_empty() {
            lost.push(format!("moves of {}", a.target_label(&t)));
            continue;
        }
        if params.iter().any(|(p, _)| lanes.has(track.id.0, p)) {
            lost.push(format!("moves of {} (its lane plays)", a.target_label(&t)));
            continue;
        }
        let mut last = (0i64, first);
        let mut points = vec![(0i64, first)];
        for (f, v) in values {
            let f = i64::try_from(f).unwrap_or(0);
            if f - last.0 > HOLD {
                points.push((f - 1, last.1));
            }
            points.push((f, v));
            last = (f, v);
        }
        for (at, v) in points {
            for (p, x) in lane_values(track, &resolved.param, resolved.range.value(v)) {
                lanes.push(track.id.0, &p, at, x);
            }
        }
    }
    lost
}

/// Each track's mute lane: heard mutes (mute and solo), and always for a track whose own sound
/// is off.
fn mute_lanes(l: &Loop, events: &[Event], lanes: &mut Lanes) {
    let heard = un::heard_mutes(events);
    for t in &l.s.tracks {
        let id = t.id.0;
        if l.silent.contains(&id) {
            lanes.push(id, &AutoParam::Mute, 0, 1.0);
            continue;
        }
        let Some(line) = heard.get(&id).filter(|line| line.iter().any(|x| x.1)) else { continue };
        for (f, on) in line {
            lanes.push(id, &AutoParam::Mute, i64::try_from(*f).unwrap_or(0), if *on { 1.0 } else { 0.0 });
        }
    }
}

/// What the free clock's guess touches (see the module notes).
fn uses_free_clock(l: &Loop, a: &Tangents) -> bool {
    !l.passes.is_empty() || l.parts.values().any(|w| w.free) || !l.locked.is_empty() || !l.free.is_empty() || !a.matrix_built().conns.is_empty()
}

/// The tracks' clips for every piece.
fn lay_clips(l: &Loop, arr: &mut Session, pieces: &[Piece], events: &[Event], played: &Played) {
    let tracks = l.s.tracks.clone();
    for t in &tracks {
        if t.kind == TrackKind::Master || t.clips().is_empty() {
            continue;
        }
        let rows = played.row_mutes(t.id, l.drums.get(&t.id.0).copied(), un::row_mutes(events, t.id.0));
        let mut clips = Vec::new();
        if !l.stopped.contains(&t.id.0) {
            for (i, p) in pieces.iter().enumerate() {
                let name = format!("{} {}", t.name, i + 1);
                if t.clips().iter().any(|c| matches!(c.content, ClipContent::Midi { .. })) {
                    let heard = match l.parts.get(&t.id.0) {
                        Some(w) => part_notes(l, t, p, *w),
                        None => clip_notes(l, t, p),
                    };
                    let heard = finish_notes(l, t, p, &rows, heard);
                    clips.push(midi_clip(arr, name, p, &heard));
                } else {
                    clips.extend(audio_clips(l, arr, t, p, &name));
                }
            }
        }
        clips.sort_by_key(|c| c.start);
        if let Some(track) = arr.track_mut(t.id) {
            track.playlists.truncate(1);
            track.active_playlist = 0;
            if let Some(pl) = track.playlists.first_mut() {
                pl.clips = clips;
            }
        }
    }
}

/// Session `meta` (its events `events`) unrolled on the snapshot app `a`: the arrangement and
/// its file's description.
pub fn unroll(a: &Tangents, meta: &SessionMeta, events: &[Event]) -> (Session, ArrangeMeta) {
    let l = Loop::of(a);
    let segs = un::segments(events, meta.frames);
    let pieces = un::pieces(&segs, l.start, l.end);
    let mut arr = l.s.clone();
    arr.name = format!("{} · {}", a.projects.meta.name.trim(), meta.name.trim());
    let played = matrix_played(a, &l, &pieces, events);
    lay_clips(&l, &mut arr, &pieces, events, &played);
    let mut lanes = Lanes::default();
    tile_lanes(&l, &pieces, &mut lanes);
    let mut not_carried = matrix_lanes(&l, played, &mut lanes);
    not_carried.extend(move_lanes(a, &l, events, &mut lanes));
    mute_lanes(&l, events, &mut lanes);
    for t in &mut arr.tracks {
        t.mixer.mute = false;
        t.mixer.solo = false;
        t.automation = lanes.by.remove(&t.id.0).map(|m| m.into_values().map(tidy).collect()).unwrap_or_default();
        if !t.automation.is_empty() {
            t.mixer.automation_mode = AutomationMode::Read;
        }
        // The engine plays lanes on the parameters an insert stores: one an older project does
        // not store (tg-basics' send side, a parameter added since) is stored at its default.
        for lane in &t.automation {
            if let AutoParam::Plugin { slot, param } = &lane.param
                && let Some(Some(ins)) = t.mixer.inserts.get_mut(usize::from(*slot))
                && !ins.params.contains_key(param)
                && let Some(p) = soundcraft_dsp::plugin_info(&ins.plugin).and_then(|i| i.param(param))
            {
                ins.params.insert(param.clone(), p.default);
            }
        }
    }
    let st = &a.studio;
    for t in &l.s.tracks {
        if st.engine.variance.as_ref().is_some_and(|v| v.get(t.id).is_some()) {
            not_carried.push(format!("drum variance on {}: the written hits play", t.name));
        }
        if st.keep_pitch.contains(&t.id) {
            not_carried.push(format!("keep-pitch on {}: it plays vari-speed", t.name));
        }
    }
    let mut caveats = Vec::new();
    if meta.edited {
        caveats.push("edited while recording: the arrangement is the project as it was when the recording began; only the master is exact".into());
    }
    let first_pos = events.iter().find_map(|e| if let un::Ev::Start { pos } = e.ev { Some(pos) } else { None });
    if first_pos.is_some() && uses_free_clock(&l, a) {
        caveats.push("free-running parts, passes and matrix curves start counting with the session".into());
    }
    let (root, mode) = st.key();
    let tracks = arr
        .tracks
        .iter()
        // A multitrack group is one audio track, its clips its channels' (see `crate::multitrack`).
        .filter(|t| t.kind != TrackKind::Master && !crate::multitrack::is_member(t))
        .map(|t| ArrangedTrack {
            id: t.id.0,
            name: t.name.clone(),
            kind: if crate::multitrack::is_group(t) { "audio".into() } else { format!("{:?}", t.kind).to_lowercase() },
            clips: if crate::multitrack::is_group(t) {
                crate::multitrack::members_in(&arr, t.id).first().and_then(|m| arr.track(*m)).map_or(0, |m| m.clips().len())
            } else {
                t.clips().len()
            },
            lanes: t.automation.iter().map(|x| x.param.label()).collect(),
        })
        .collect();
    let am = ArrangeMeta {
        format: un::FORMAT,
        session: meta.id.clone(),
        made: crate::model::project::now(),
        from_step: meta.start_step.clone(),
        rate: meta.rate,
        frames: meta.frames,
        bpm: st.bpm(),
        beats_per_bar: st.meter().0,
        key: crate::model::scales::key_text(root, &mode),
        tracks,
        not_carried,
        caveats,
        grains: st.stretched_one_shots().into_iter().map(|(t, g)| (t.0, g.stretch, g.grain)).collect(),
        comparison: None,
        rolls: st.rolls.iter().map(|t| t.0).collect(),
        edited: None,
    };
    (arr, am)
}

/// A lane's points in time order, one per time (the last written wins).
fn tidy(mut l: AutomationLane) -> AutomationLane {
    l.points.sort_by_key(|p| p.at);
    let mut out: Vec<AutomationPoint> = Vec::with_capacity(l.points.len());
    for p in l.points {
        match out.last_mut() {
            Some(last) if last.at == p.at => *last = p,
            _ => out.push(p),
        }
    }
    l.points = out;
    l.enabled = true;
    l
}

#[cfg(test)]
#[path = "unroll_tests.rs"]
mod tests;
