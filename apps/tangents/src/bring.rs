//! Bringing tracks over from another project (another version of this one, mostly): what the
//! other project offers, read from its saved files only (it is never opened in the engine), off
//! the UI thread; and the session the engine imports them from. The app side (the dialog, the one
//! undo step, the tangents settings, shapes and matrix rows) is `app::bring`.
//!
//! # What comes with a track
//!
//! The engine track whole (instrument and its state, hosted plugin chunks included, clips and
//! notes, fader, pan, inserts and their state, sends: see the engine's `file.import_session_data`),
//! the track's tangents settings, its colour, an instrument's canvas shapes, a drum track's row
//! mutes, and the matrix rows whose targets are all on the track, with their curves (or its own
//! shapes, or a controller). Rows that also reach other tracks, the performance panel, or read
//! another track's shape stay behind, and the dialog says so. Project-wide things stay: tempo,
//! key, length, main and aux effects.
//!
//! # Time
//!
//! Content keeps its beats. A track's notes and hits are laid into this arrangement as a dropped
//! MIDI file is with "fill" (`midi_file::place`): shorter, repeated whole and cut at the end;
//! longer, cut. Audio keeps its bars (a loop is laid out again at this tempo). A key or a meter
//! that differs is only said.
//!
//! # Audio
//!
//! A file whose bytes are already one of this project's sources is not copied again: the brought
//! clips play that source. Others come in as new sources, copied into this project's
//! `Audio Files` when it is next saved. A missing file is tolerated (its track says so).
//!
//! # Identity
//!
//! Each track has a lineage id (`settings::lineage`), the same in every version. A track whose
//! lineage is here too can be brought "as new" (the default) or "replace mine": in its place,
//! and rows on the old one that still have their parameter move to it.

use crate::model::preview::{self, Preview};
use crate::model::project::{ProjectFile, Store};
use crate::model::settings;
use crate::studio::{Res, Studio};
use serde_json::{Value, json};
use soundcraft_engine::model::TrackId;
use soundcraft_engine::model::{ClipContent, Session, Track, TrackKind};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// What a track is to tangents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Canvas,
    Roll,
    Drums,
    Audio,
}

/// The kind of each track of a session, as tangents tells them apart (see `model::preview`),
/// and the main drum track.
pub fn kinds(s: &Session, meta: &ProjectFile) -> (Vec<(u64, Kind)>, Option<u64>) {
    let rolls = crate::app::roll_tracks::rolls_in(&meta.tracks);
    let instruments: Vec<&Track> = s.tracks.iter().filter(|t| t.instrument.is_some()).collect();
    let base = crate::drum_tracks::main_among(instruments.iter().copied()).or_else(|| instruments.get(1).copied()).map(|t| t.id.0);
    let out = s
        .tracks
        .iter()
        .filter_map(|t| {
            // A multitrack group (see `crate::multitrack`) is not brought over yet: neither it
            // nor its channels are offered.
            let k = if crate::multitrack::is_member(t) || crate::multitrack::is_group(t) {
                return None;
            } else if t.kind == TrackKind::Audio {
                Kind::Audio
            } else if t.instrument.is_none() || t.kind == TrackKind::Master {
                return None;
            } else if Some(t.id.0) == base || crate::drum_tracks::is_extra(t) {
                Kind::Drums
            } else if rolls.iter().any(|r| r.0 == t.id.0) {
                Kind::Roll
            } else {
                Kind::Canvas
            };
            Some((t.id.0, k))
        })
        .collect();
    (out, base)
}

/// This project, as the survey compares with it.
#[derive(Clone, Debug, Default)]
pub struct Here {
    pub bpm: f64,
    pub bars: i64,
    pub meter: (u32, u32),
    pub key: String,
    /// Its tracks by lineage id, and their kinds.
    pub lineages: HashMap<String, (u64, Kind)>,
    /// Its audio sources: id and file.
    pub audio: Vec<(u64, PathBuf)>,
}

/// A track the other project offers.
#[derive(Clone, Debug)]
pub struct Offered {
    pub id: u64,
    pub kind: Kind,
    pub name: String,
    pub color: [u8; 3],
    /// Its content alone, drawn as a tile draws a project.
    pub preview: Preview,
    pub lineage: String,
    /// The track here with the same lineage (and kind): "replace mine" is offered.
    pub here: Option<u64>,
    /// Its place among the other project's canvas instruments (its shapes').
    pub inst: Option<usize>,
    /// The other project's main drum track.
    pub main_drums: bool,
    /// The matrix rows that come with it, and why others on it do not.
    pub rows: Vec<u64>,
    pub left: Vec<String>,
    /// Its audio files not found.
    pub missing: usize,
}

/// What another project offers to bring over.
#[derive(Clone, Debug)]
pub struct Offer {
    pub name: String,
    pub session_path: PathBuf,
    pub session: Session,
    pub meta: ProjectFile,
    pub tracks: Vec<Offered>,
    /// How its time, meter and key differ from here, said plainly.
    pub notes: Vec<String>,
    /// Its sources whose audio is here already: (theirs, ours).
    pub reuse: BTreeMap<u64, u64>,
}

fn rgb(c: iced::Color) -> [u8; 3] {
    let [r, g, b, _] = c.into_rgba8();
    [r, g, b]
}

/// The audio's identity, for telling equal audio files apart: its samples (to 24 bits, so a
/// copy saved in another sample format is the same), else its bytes.
fn content(path: &Path) -> Option<(u64, String)> {
    let bytes = std::fs::read(path).ok()?;
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_lowercase);
    let Ok((_, buf)) = craft_audio::decode(&bytes, ext.as_deref()) else {
        return Some((bytes.len() as u64, crate::history::hash_of(&bytes)));
    };
    let mut q = Vec::with_capacity(8 + buf.channels.iter().map(Vec::len).sum::<usize>() * 4);
    q.extend_from_slice(&buf.sample_rate.to_le_bytes());
    q.extend_from_slice(&(buf.channels.len() as u32).to_le_bytes());
    for c in &buf.channels {
        q.extend(c.iter().flat_map(|v| ((f64::from(*v) * 8_388_608.0).round() as i32).to_le_bytes()));
    }
    Some((u64::MAX, crate::history::hash_of(&q)))
}

fn bpm_text(b: f64) -> String {
    if b.fract().abs() < 1e-6 { format!("{b:.0}") } else { format!("{b:.1}") }
}

/// Reads project `from` (its tangents file and session) and lays out what it offers to `here`.
pub fn survey(store: &Store, from: &str, here: &Here) -> Result<Offer, String> {
    let meta = store.read(from)?;
    let session_path = store.session_path(from);
    let text = soundcraft_engine::io::read_session_text(&session_path).map_err(|e| e.to_string())?;
    let session = Session::from_json(&text).map_err(|e| format!("its session cannot be read: {e}"))?;
    let (kinds, base) = kinds(&session, &meta);
    // Each track's colour as the other project shows it (its own, else its kind's by order).
    let mut n = [0usize; 4];
    let canvas_count = kinds.iter().filter(|k| k.1 == Kind::Canvas).count();
    let mut tracks = Vec::new();
    let dir = store.dir(from);
    for (id, kind) in &kinds {
        let Some(t) = session.track(soundcraft_engine::model::TrackId(*id)) else { continue };
        let own = meta.colors.get(&id.to_string()).and_then(|c| crate::ui::palette::parse_hex(c));
        let (color, inst) = match kind {
            Kind::Canvas => {
                n[0] += 1;
                (own.unwrap_or_else(|| crate::ui::theme::instrument(n[0] - 1)), Some(n[0] - 1))
            }
            Kind::Roll => {
                n[1] += 1;
                (own.unwrap_or_else(|| crate::ui::theme::instrument(canvas_count + n[1] - 1)), None)
            }
            Kind::Drums => {
                n[2] += 1;
                (own.unwrap_or_else(|| crate::ui::theme::drum(n[2] - 1)), None)
            }
            Kind::Audio => {
                n[3] += 1;
                (own.unwrap_or_else(|| crate::ui::theme::audio(n[3] - 1)), None)
            }
        };
        let lineage = settings::lineage(&meta.tracks, &meta.id, *id);
        let (rows, left) = rows_of(&meta, *id, inst);
        let missing = sources_of(t)
            .into_iter()
            .filter_map(|sid| session.source(sid))
            .filter(|src| soundcraft_engine::io::stored_path(&src.path, &session_path).map_or(true, |p| !p.is_file()))
            .count();
        tracks.push(Offered {
            id: *id,
            kind: *kind,
            name: t.name.clone(),
            color: rgb(color),
            preview: alone(&session, &meta, *id, inst, &dir),
            lineage: lineage.clone(),
            here: here.lineages.get(&lineage).filter(|h| h.1 == *kind).map(|h| h.0),
            inst,
            main_drums: Some(*id) == base,
            rows,
            left,
            missing,
        });
    }
    // Its audio that is here already, by content.
    let mut ours: HashMap<(u64, String), u64> = HashMap::new();
    for (id, p) in &here.audio {
        if let Some(c) = content(p) {
            ours.entry(c).or_insert(*id);
        }
    }
    let mut reuse = BTreeMap::new();
    if !ours.is_empty() {
        for src in &session.sources {
            if let Some(c) = soundcraft_engine::io::stored_path(&src.path, &session_path).ok().and_then(|p| content(&p))
                && let Some(h) = ours.get(&c)
            {
                reuse.insert(src.id.0, *h);
            }
        }
    }
    let mut notes = Vec::new();
    let bpm = session.tempo.tempo_at_tick(0);
    if (bpm - here.bpm).abs() > 0.05 {
        notes.push(format!("{} bpm there, {} here: notes keep their beats, loops follow this tempo", bpm_text(bpm), bpm_text(here.bpm)));
    }
    let m = session.tempo.meter_at_tick(0);
    if (m.numerator, m.denominator) != here.meter {
        notes.push(format!("{}/{} there, {}/{} here: placed by beats", m.numerator, m.denominator, here.meter.0, here.meter.1));
    }
    let bars = meta.bars.max(1);
    if bars < here.bars {
        notes.push(format!("{bars} {} there, {} here: repeated to fill", if bars == 1 { "bar" } else { "bars" }, here.bars));
    } else if bars > here.bars {
        notes.push(format!("{bars} bars there, {} here: cut at the end", here.bars));
    }
    let key = full_key(&session);
    if key != here.key {
        notes.push(format!("in {key} there, {} here: not changed", here.key));
    }
    Ok(Offer { name: meta.name.clone(), session_path, session, meta, tracks, notes, reuse })
}

/// "a minor", as the tiles say it.
pub fn full_key(s: &Session) -> String {
    s.key_signatures.iter().find(|(at, _)| *at == 0).and_then(|(_, k)| crate::model::scales::parse_key(k)).map_or_else(
        || "c minor".to_string(),
        |(root, mode)| format!("{} {mode}", crate::model::harmony::pc_name(root, crate::model::harmony::flat_key(root, &mode))).to_lowercase(),
    )
}

/// The sources track `t` plays (its clips' and its sampler's).
fn sources_of(t: &Track) -> Vec<soundcraft_engine::model::SourceId> {
    let mut v: Vec<_> = t.playlists.iter().flat_map(|p| p.clips.iter().filter_map(|c| c.source())).collect();
    v.extend(t.instrument.as_ref().and_then(|i| i.sample));
    v.sort_by_key(|s| s.0);
    v.dedup();
    v
}

/// Track `id`'s content alone: the session with every other track's clips taken away, and the
/// canvas shapes of only its instrument (`inst`).
fn alone(s: &Session, meta: &ProjectFile, id: u64, inst: Option<usize>, dir: &Path) -> Preview {
    let mut s = s.clone();
    for t in s.tracks.iter_mut().filter(|t| t.id.0 != id) {
        for p in &mut t.playlists {
            p.clips.clear();
        }
    }
    let mut m = meta.clone();
    m.shapes.retain(|sh| Some(sh.inst) == inst);
    preview::build(&s, &m, Some(dir))
}

/// The rows that come with track `id` (canvas instrument `inst`), and why the others on it stay.
fn rows_of(meta: &ProjectFile, id: u64, inst: Option<usize>) -> (Vec<u64>, Vec<String>) {
    use crate::model::matrix::Source;
    let (mut rows, mut left) = (Vec::new(), Vec::new());
    for r in &meta.matrix.rows {
        let on = r.targets.iter().filter(|l| l.target.track == id && !matches!(l.target.what, crate::model::matrix::What::Perf { .. })).count();
        if on == 0 {
            continue;
        }
        if on < r.targets.len() {
            left.push("a row that also moves other tracks".to_string());
            continue;
        }
        match &r.source {
            Source::Shape { index } if meta.shapes.get(*index).map(|s| Some(s.inst)) != Some(inst) => {
                left.push("a row read from another track's shape".to_string());
            }
            _ => rows.push(r.id),
        }
    }
    (rows, left)
}

/// The session the engine imports `picked` from (see the module notes): only those tracks, each
/// MIDI clip laid into `arr` ticks (this arrangement) as a whole from 0, audio clips kept in
/// beats at `here`'s tempo, and every source's path absolute.
pub fn donor(offer: &Offer, picked: &[u64], here: &Session, arr: i64) -> Session {
    let mut s = offer.session.clone();
    let theirs = (s.tempo.clone(), s.sample_rate);
    let file = (offer.meta.bars.max(1)) * s.tempo.meter_at_tick(0).ticks_per_bar().max(1);
    let to_here = |samples: i64| here.tempo.tick_to_samples(theirs.0.samples_to_ticks(samples, theirs.1), here.sample_rate);
    s.tracks.retain(|t| t.kind == TrackKind::Master || picked.contains(&t.id.0));
    for t in &mut s.tracks {
        // Its automation by the same rule, a point a note of no length.
        for lane in &mut t.automation {
            let at: Vec<(i64, i64)> = lane.points.iter().map(|p| (theirs.0.samples_to_ticks(p.at, theirs.1), 1)).collect();
            let mut points: Vec<_> = fill(&at, file, arr)
                .into_iter()
                .map(|(i, tick, _)| soundcraft_engine::model::AutomationPoint {
                    at: here.tempo.tick_to_samples(tick, here.sample_rate),
                    value: lane.points[i].value,
                })
                .collect();
            points.dedup_by_key(|p| p.at);
            lane.points = points;
        }
        for p in &mut t.playlists {
            let mut midi = Vec::new();
            for c in &mut p.clips {
                match &mut c.content {
                    ClipContent::Midi { sequence } => {
                        let at = theirs.0.samples_to_ticks(c.start, theirs.1);
                        let notes: Vec<_> = sequence.notes.iter().map(|n| (n.start + at, *n)).collect();
                        midi.push((c.clone(), notes));
                    }
                    _ => {
                        let (a, b) = (to_here(c.start), to_here(c.start.saturating_add(c.length)));
                        c.start = a;
                        c.length = (b - a).max(1);
                    }
                }
            }
            if midi.is_empty() {
                continue;
            }
            // Its MIDI as one clip over this arrangement, the notes laid in as a dropped file's.
            p.clips.retain(|c| !matches!(c.content, ClipContent::Midi { .. }));
            let (mut first, _) = midi[0].clone();
            let all: Vec<(i64, _)> = midi.into_iter().flat_map(|(_, n)| n).collect();
            let placed = fill(&all.iter().map(|(at, n)| (*at, n.length.max(1))).collect::<Vec<_>>(), file, arr);
            let notes = placed
                .into_iter()
                .map(|(i, start, length)| {
                    let mut n = all[i].1;
                    n.start = start;
                    n.length = length;
                    n
                })
                .collect();
            if let ClipContent::Midi { sequence } = &mut first.content {
                sequence.notes = notes;
                sequence.ctrls.retain(|e| e.tick < arr.min(file));
                sequence.sort();
            }
            first.start = 0;
            first.length = here.tempo.tick_to_samples(arr, here.sample_rate).max(1);
            p.clips.insert(0, first);
        }
    }
    let dir = offer.session_path.clone();
    for src in &mut s.sources {
        if let Ok(p) = soundcraft_engine::io::stored_path(&src.path, &dir) {
            src.path = p.to_string_lossy().into_owned();
        }
    }
    s
}

/// The "fill" rule of a dropped MIDI file (`midi_file::place` with `Fit::Fill`) for notes given
/// as (start, length) ticks: the `file` ticks repeat whole to fill `arr`, each repeat's notes cut
/// at its end, the last at the arrangement's. Each kept note: (its index, start, length).
pub fn fill(notes: &[(i64, i64)], file: i64, arr: i64) -> Vec<(usize, i64, i64)> {
    let (file, arr) = (file.max(1), arr.max(1));
    let mut out = Vec::new();
    let mut at = 0;
    while at < arr {
        let end = (arr - at).min(file);
        for (i, (start, length)) in notes.iter().enumerate() {
            if (0..end).contains(start) {
                out.push((i, start + at, (*length).min(end - start).max(1)));
            }
        }
        at += file;
    }
    out.sort_by_key(|x| (x.1, x.0));
    out
}

/// `name`, or with a number after it when it is taken (never a drum track's name).
pub fn free_name(name: &str, taken: &[String]) -> String {
    let free = |n: &String| !taken.contains(n) && !crate::drum_tracks::is_extra_name(n) && n != crate::studio::DRUM_TRACK;
    let name = name.to_string();
    std::iter::once(name.clone()).chain((2..100).map(|n| format!("{name} {n}"))).find(free).unwrap_or(name)
}

impl Studio {
    /// Imports `picked` of `offer` in gesture `key` (see [`donor`]), named as tangents tells its
    /// tracks apart (a drum track "drums 2"...), the canvas mark comment of the other project
    /// cleared: each picked track and its new one, in the other project's order.
    pub fn bring_in(&mut self, key: &str, offer: &Offer, picked: &[u64]) -> Res<Vec<(u64, TrackId)>> {
        let donor = donor(offer, picked, self.engine.session(), self.total_ticks());
        let order: Vec<u64> = donor.tracks.iter().filter(|t| t.kind != TrackKind::Master).map(|t| t.id.0).collect();
        let text = donor.to_json().map_err(|e| format!("the tracks cannot be read: {e}"))?;
        let reuse: serde_json::Map<String, Value> = offer.reuse.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
        let p = json!({"path": offer.session_path.to_string_lossy(), "session": text, "reuse": reuse});
        let r = self.merged(key, "file.import_session_data", &p)?;
        let new: Vec<TrackId> = r["tracks"].as_array().map(|a| a.iter().filter_map(Value::as_u64).map(TrackId).collect()).unwrap_or_default();
        if new.len() != order.len() {
            return Err("the tracks did not come over".into());
        }
        let pairs: Vec<(u64, TrackId)> = order.into_iter().zip(new).collect();
        for (from, t) in &pairs {
            let drums = offer.tracks.iter().any(|o| o.id == *from && o.kind == Kind::Drums);
            let s = self.engine.session();
            let Some(tr) = s.track(*t) else { continue };
            let (now, marked) = (tr.name.clone(), !tr.comments.is_empty());
            let theirs = offer.session.track(TrackId(*from)).map_or_else(|| now.clone(), |x| x.name.clone());
            let taken: Vec<String> = s.tracks.iter().filter(|x| x.id != *t).map(|x| x.name.clone()).collect();
            let name = if drums { crate::duplicate::copy_name("", true, &taken) } else { free_name(&theirs, &taken) };
            if name != now {
                self.merged(key, "track.rename", &json!({"track": t.0, "name": name}))?;
            }
            if marked {
                self.merged(key, "track.comments", &json!({"track": t.0, "comments": ""}))?;
            }
            if drums {
                // Its rows on chain b, kept by the track's number (see `drum_fx`).
                self.set_rows_b(key, *t, soundcraft_mix::drum_chains::rows_set(&offer.session, TrackId(*from)))?;
            }
        }
        Ok(pairs)
    }

    /// In gesture `key`: track `new` takes `old`'s place (moved there, `old` deleted). The main
    /// drum track's place is its name's too.
    pub fn take_place(&mut self, key: &str, new: TrackId, old: TrackId) -> Res<()> {
        let pos = self.engine.session().track_index(old).ok_or("no such track")?;
        let (name, comments) = self.engine.session().track(old).map(|t| (t.name.clone(), t.comments.clone())).unwrap_or_default();
        self.merged(key, "track.move", &json!({"track": new.0, "to": pos}))?;
        self.merged(key, "track.delete", &json!({"tracks": [old.0]}))?;
        // Its name too ("drums 2" stays "drums 2", the main drum track "drums").
        self.merged(key, "track.rename", &json!({"track": new.0, "name": name}))?;
        if [crate::drum_tracks::MAIN_MARK, crate::drum_tracks::EXTRA_MARK].contains(&comments.as_str()) {
            self.merged(key, "track.comments", &json!({"track": new.0, "comments": comments}))?;
        }
        if old == self.base_drums {
            self.base_drums = new;
        }
        if self.drums == old {
            self.focus_drums(new);
        }
        if self.synth == old {
            self.synth = new;
        }
        self.refresh_active();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
