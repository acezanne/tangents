//! A project's preview: a compact picture of its arrangement for its tile (see `ui::tile`),
//! drawn from its data, never by opening it. Canvas shapes as polylines in their instruments'
//! colours, hand and piano roll notes as short bars, drum hits as dots on a row per drum
//! track, audio clips as spans, all in the arrangement's own time (0 … 1 across it), plus the
//! facts the tile prints (key, track counts, missing audio).
//!
//! Saved beside the project as `preview.json` (versioned) whenever the project is saved; a
//! project saved before previews existed gets one computed from its files when it is first
//! listed (off the UI thread, kept in memory: its files are not rewritten).

use crate::model::project::{ProjectFile, Store};
use crate::model::scales;
use serde::{Deserialize, Serialize};
use soundcraft_engine::model::{ClipContent, Session, TrackKind};
use std::path::Path;

pub const PREVIEW_FILE: &str = "preview.json";
pub const VERSION: u32 = 1;

/// Most points kept per shape, notes per track, hits per drum track: a few KB in all.
const MAX_POINTS: usize = 48;
const MAX_NOTES: usize = 256;
const MAX_HITS: usize = 384;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Preview {
    pub version: u32,
    /// The arrangement: bars, and beats in a bar.
    pub bars: u32,
    pub beats_per_bar: u32,
    /// "a minor".
    pub key: String,
    /// The canvas shapes: colour and points (time 0…1, height 0…1 from the bottom).
    #[serde(default)]
    pub lines: Vec<Line>,
    /// Notes drawn by hand or on piano roll tracks: colour and (start, length, height), 0…1.
    #[serde(default)]
    pub notes: Vec<Notes>,
    /// Each drum track: colour and hits (time 0…1, row 0…1 from the bottom of the track's row).
    #[serde(default)]
    pub drums: Vec<Hits>,
    /// Each audio track: colour and clips (start, length), 0…1.
    #[serde(default)]
    pub audio: Vec<Spans>,
    /// Track counts: canvas instruments, piano roll instruments, drum tracks, audio tracks.
    pub counts: [u16; 4],
    /// Audio files the project names that are not there.
    #[serde(default)]
    pub missing: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub color: [u8; 3],
    pub points: Vec<[f32; 2]>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Notes {
    /// The track's colour (its own where one is picked, else its place's in the palette).
    pub color: [u8; 3],
    pub notes: Vec<[f32; 3]>,
    /// Each note's pitch class (0 = c), for the tile drawn by note (see `ui::tile::Thumb`).
    /// Added later: a preview saved before has none, and its notes keep the track's colour.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pcs: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hits {
    pub color: [u8; 3],
    pub hits: Vec<[f32; 2]>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spans {
    pub color: [u8; 3],
    pub spans: Vec<[f32; 2]>,
}

/// What a track is to tangents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Canvas,
    Roll,
    Drums,
    Audio,
}

fn rgb(c: iced::Color) -> [u8; 3] {
    let [r, g, b, _] = c.into_rgba8();
    [r, g, b]
}

/// Three decimals: enough for a tile, and short in JSON.
fn q(x: f64) -> f32 {
    ((x.clamp(0.0, 1.0) * 1000.0).round() / 1000.0) as f32
}

/// The preview of the project `meta` whose session is `s` (`dir`: its folder, for its audio).
pub fn build(s: &Session, meta: &ProjectFile, dir: Option<&Path>) -> Preview {
    let meter = s.tempo.meter_at_tick(0);
    let tpb = meter.ticks_per_beat().max(1) as f64;
    let bar = meter.ticks_per_bar().max(1) as f64;
    let beats_per_bar = (bar / tpb).round().max(1.0) as u32;
    let bars = meta.bars.max(1) as u32;
    let total = bar * f64::from(bars);
    let tick = |samples| s.tempo.samples_to_ticks(samples, s.sample_rate) as f64;
    let key = s.key_signatures.iter().find(|(at, _)| *at == 0).and_then(|(_, k)| scales::parse_key(k)).map_or_else(
        || "c minor".to_string(),
        |(root, mode)| format!("{} {mode}", crate::model::harmony::pc_name(root, crate::model::harmony::flat_key(root, &mode))).to_lowercase(),
    );

    let rolls = crate::app::roll_tracks::rolls_in(&meta.tracks);
    let instruments: Vec<_> = s.tracks.iter().filter(|t| t.instrument.is_some()).collect();
    let base_drums = instruments.iter().find(|t| t.name == crate::studio::DRUM_TRACK).or_else(|| instruments.get(1)).map(|t| t.id);
    let kind = |t: &soundcraft_engine::model::Track| -> Option<Kind> {
        // A multitrack group is one audio track, its channels none (see `crate::multitrack`).
        if crate::multitrack::is_member(t) {
            None
        } else if matches!(t.kind, TrackKind::Audio | TrackKind::Folder) {
            Some(Kind::Audio)
        } else if t.instrument.is_none() {
            None
        } else if Some(t.id) == base_drums || crate::drum_tracks::is_extra_name(&t.name) {
            Some(Kind::Drums)
        } else if rolls.contains(&t.id) {
            Some(Kind::Roll)
        } else {
            Some(Kind::Canvas)
        }
    };
    let picked = |id: u64| meta.colors.get(&id.to_string()).and_then(|c| crate::ui::palette::parse_hex(c));

    let mut p = Preview { version: VERSION, bars, beats_per_bar, key, ..Preview::default() };
    let (mut canvas_n, mut roll_n, mut drum_n, mut audio_n) = (0usize, 0usize, 0usize, 0usize);
    let canvas_count = s.tracks.iter().filter(|t| kind(t) == Some(Kind::Canvas)).count();
    // Notes share one pitch range across tracks, so their heights compare.
    let mut melodic: Vec<([u8; 3], Vec<(f64, f64, u8)>)> = Vec::new();
    let mut canvas_colors = Vec::new();
    for t in &s.tracks {
        let Some(k) = kind(t) else { continue };
        let color = match k {
            Kind::Canvas => {
                let c = picked(t.id.0).unwrap_or_else(|| crate::ui::theme::instrument(canvas_n));
                canvas_n += 1;
                canvas_colors.push(rgb(c));
                c
            }
            Kind::Roll => {
                roll_n += 1;
                picked(t.id.0).unwrap_or_else(|| crate::ui::theme::instrument(canvas_count + roll_n - 1))
            }
            Kind::Drums => {
                drum_n += 1;
                picked(t.id.0).unwrap_or_else(|| crate::ui::theme::drum(drum_n - 1))
            }
            Kind::Audio => {
                audio_n += 1;
                picked(t.id.0).unwrap_or_else(|| crate::ui::theme::audio(audio_n - 1))
            }
        };
        let color = rgb(color);
        match k {
            Kind::Audio => {
                let spans = t
                    .clips()
                    .iter()
                    .filter(|c| !c.muted)
                    .map(|c| {
                        let a = tick(c.start) / total;
                        let b = tick(c.start.saturating_add(c.length)) / total;
                        [q(a), q(b - a)]
                    })
                    .filter(|s| s[1] > 0.0)
                    .collect();
                p.audio.push(Spans { color, spans });
            }
            Kind::Drums | Kind::Canvas | Kind::Roll => {
                let mut found = Vec::new();
                for c in t.clips() {
                    let ClipContent::Midi { sequence } = &c.content else { continue };
                    let at = tick(c.start);
                    for n in &sequence.notes {
                        // A canvas track's rendered notes are its shapes: those are drawn as lines.
                        if k == Kind::Canvas && n.channel == crate::studio::RENDER_CHANNEL {
                            continue;
                        }
                        found.push((at + n.start as f64, n.length as f64, n.pitch));
                    }
                }
                found.retain(|n| n.0 < total);
                found.sort_by(|a, b| a.0.total_cmp(&b.0));
                if k == Kind::Drums {
                    // A row per pitch in use, low pitches at the bottom.
                    let mut pitches: Vec<u8> = found.iter().map(|n| n.2).collect();
                    pitches.sort_unstable();
                    pitches.dedup();
                    let span = (pitches.len().max(2) - 1) as f64;
                    let hits = thin(&found, MAX_HITS)
                        .map(|n| [q(n.0 / total), q(pitches.iter().position(|x| *x == n.2).unwrap_or(0) as f64 / span)])
                        .collect();
                    p.drums.push(Hits { color, hits });
                } else if !found.is_empty() {
                    melodic.push((color, found));
                }
            }
        }
    }
    p.counts = [canvas_n, roll_n, drum_n, audio_n].map(|n| u16::try_from(n).unwrap_or(u16::MAX));
    let (lo, hi) = melodic.iter().flat_map(|(_, n)| n.iter().map(|n| n.2)).fold((u8::MAX, 0u8), |(lo, hi), x| (lo.min(x), hi.max(x)));
    let range = f64::from(hi.saturating_sub(lo).max(12));
    let mid = (f64::from(lo) + f64::from(hi)) / 2.0;
    let base = mid - range / 2.0;
    for (color, found) in melodic {
        let notes = thin(&found, MAX_NOTES).map(|n| [q(n.0 / total), q(n.1 / total), q((f64::from(n.2) - base) / range)]).collect();
        let pcs = thin(&found, MAX_NOTES).map(|n| n.2 % 12).collect();
        p.notes.push(Notes { color, notes, pcs });
    }

    // The canvas shapes, in beats and scale degrees: their own height range.
    let beats = total / tpb;
    let flat: Vec<(usize, Vec<crate::model::shapes::Pt>)> = meta.shapes.iter().map(|sh| (sh.inst, sh.flatten())).collect();
    let (dlo, dhi) = flat.iter().flat_map(|(_, f)| f.iter().map(|p| p.d)).fold((f64::MAX, f64::MIN), |(lo, hi), d| (lo.min(d), hi.max(d)));
    if dlo <= dhi {
        let span = (dhi - dlo).max(7.0);
        let base = (dlo + dhi) / 2.0 - span / 2.0;
        for (inst, f) in flat {
            let color = canvas_colors.get(inst).copied().unwrap_or_else(|| rgb(crate::ui::theme::instrument(inst)));
            let step = f.len().div_ceil(MAX_POINTS).max(1);
            let mut points: Vec<[f32; 2]> = f.iter().step_by(step).map(|p| [q(p.t / beats), q((p.d - base) / span)]).collect();
            if let Some(last) = f.last()
                && f.len() > 1
                && (f.len() - 1) % step != 0
            {
                points.push([q(last.t / beats), q((last.d - base) / span)]);
            }
            p.lines.push(Line { color, points });
        }
    }

    if let Some(dir) = dir {
        p.missing = u16::try_from(
            s.sources
                .iter()
                .filter(|src| {
                    let path = Path::new(&src.path);
                    !src.path.is_empty() && !(if path.is_absolute() { path.to_path_buf() } else { dir.join(path) }).exists()
                })
                .count(),
        )
        .unwrap_or(u16::MAX);
    }
    p
}

/// At most `max` of `items`, evenly spread.
fn thin<T: Copy>(items: &[T], max: usize) -> impl Iterator<Item = T> + '_ {
    let step = items.len().div_ceil(max).max(1);
    items.iter().step_by(step).copied()
}

/// The preview saved with project `id` (none if absent, unreadable or of another version).
pub fn read(store: &Store, id: &str) -> Option<Preview> {
    let text = std::fs::read_to_string(store.dir(id).join(PREVIEW_FILE)).ok()?;
    serde_json::from_str::<Preview>(&text).ok().filter(|p| p.version == VERSION)
}

/// Saves `p` beside project `id` (written whole, then moved into place).
pub fn write(store: &Store, id: &str, p: &Preview) -> Result<(), String> {
    let dir = store.dir(id);
    let tmp = dir.join("preview.json.tmp");
    let text = serde_json::to_string(p).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, dir.join(PREVIEW_FILE)).map_err(|e| format!("{}: {e}", dir.display()))
}

/// The preview of project `id` from its files, for a project saved before previews existed:
/// its session is read as a document (no engine, no plugins, no audio).
pub fn compute(store: &Store, id: &str) -> Result<Preview, String> {
    let meta = store.read(id)?;
    let path = store.session_path(id);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = String::from_utf8(bytes).map_err(|_| "the session is not text".to_string())?;
    let session = Session::from_json(&text).map_err(|e| format!("the session cannot be read: {e}"))?;
    Ok(build(&session, &meta, Some(&store.dir(id))))
}

/// The size of project `id`'s folder on disk, in bytes.
pub fn disk_size(store: &Store, id: &str) -> u64 {
    fn size(p: &Path) -> u64 {
        let Ok(entries) = std::fs::read_dir(p) else { return 0 };
        entries
            .flatten()
            .map(|e| match e.metadata() {
                Ok(m) if m.is_dir() => size(&e.path()),
                Ok(m) => m.len(),
                Err(_) => 0,
            })
            .sum()
    }
    size(&store.dir(id))
}

#[cfg(test)]
mod tests;
