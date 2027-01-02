//! Which parts of its audio files a project uses, and a file with the rest made silence.
//!
//! A loop with a window into its file (the loop area chosen in its panel) uses that window; a
//! loop without one, and a one-shot, use the whole file, as does anything else that names it (a
//! sampler, room tone). Every playlist of every track counts, muted or not. A little is kept on
//! both sides ([`MARGIN`]) for the crossfades at a loop's seams.

use crate::audio_tracks::window_in;
use crate::model::settings::Tracks;
use soundcraft_engine::model::{RoomTone, SourceId, Track};
use soundcraft_time::{SampleRate, TempoMap};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::rc::Rc;

/// Kept on both sides of what a loop plays, seconds.
const MARGIN: f64 = 0.25;

/// Parts of a file, as fractions of its length (so they hold at the file's own rate): in order,
/// apart from each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts(Vec<(f64, f64)>);

impl Parts {
    pub fn add(&mut self, from: f64, to: f64) {
        let (from, to) = (from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
        if to.partial_cmp(&from) != Some(std::cmp::Ordering::Greater) || self.0.iter().any(|p| p.0 <= from && to <= p.1) {
            return;
        }
        self.0.push((from, to));
        self.0.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out: Vec<(f64, f64)> = Vec::with_capacity(self.0.len());
        for p in std::mem::take(&mut self.0) {
            match out.last_mut() {
                Some(l) if p.0 <= l.1 => l.1 = l.1.max(p.1),
                _ => out.push(p),
            }
        }
        self.0 = out;
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn whole(&self) -> bool {
        self.0 == [(0.0, 1.0)]
    }

    /// How much of the file they are.
    pub fn share(&self) -> f64 {
        self.0.iter().map(|p| p.1 - p.0).sum()
    }

    /// In frames of a file `frames` long.
    fn frames(&self, frames: u64) -> Vec<(u64, u64)> {
        self.0.iter().map(|p| ((p.0 * frames as f64).floor() as u64, ((p.1 * frames as f64).ceil() as u64).min(frames))).collect()
    }
}

/// A state's tracks, and what says how they play.
pub struct State<'a> {
    pub tracks: &'a [Rc<Track>],
    pub settings: &'a Tracks,
    pub tempo: &'a TempoMap,
    pub rate: SampleRate,
    pub room_tone: Option<&'a RoomTone>,
}

/// Tells `mark` every part of a source `state` uses. `frames`: a source's length.
pub fn parts(state: &State, frames: impl Fn(SourceId) -> Option<u64>, mut mark: impl FnMut(SourceId, f64, f64)) {
    let bar = state.tempo.tick_to_samples(state.tempo.meter_at_tick(0).ticks_per_bar().max(1), state.rate).max(1) as f64;
    let margin = MARGIN * f64::from(state.rate.hz());
    for t in state.tracks {
        for i in super::inserts(t) {
            if let Some(s) = i.sample {
                mark(s, 0.0, 1.0);
            }
        }
        let of = |id: u64| state.settings.get(&id.to_string()).and_then(|s| s.window);
        // A group's channels loop as the group does (see `crate::multitrack`).
        let window = of(t.id.0).or_else(|| t.folder.and_then(|f| of(f.0)));
        for c in t.playlists.iter().flat_map(|p| &p.clips) {
            let Some(source) = c.source() else { continue };
            let Some(n) = frames(source).filter(|n| *n > 0).map(|n| n as f64) else { continue };
            let soundcraft_engine::model::ClipContent::Audio { offset, .. } = c.content else { continue };
            let Some(w) = window.filter(|_| c.loop_id.is_some() && c.stretch.is_finite() && c.stretch > 0.0) else {
                mark(source, 0.0, 1.0);
                continue;
            };
            // The window, as `audio_tracks::lay_out` lays it out; and the tile itself.
            let whole = (n * c.stretch / bar).max(1e-9);
            let (from, bars) = window_in(Some((w.from, w.bars)), whole);
            mark(source, from / whole - margin / n, (from + bars) / whole + margin / n);
            let at = offset as f64;
            mark(source, (at - margin) / n, (at + c.length as f64 / c.stretch + margin) / n);
        }
    }
    if let Some(r) = state.room_tone {
        mark(r.source, 0.0, 1.0);
    }
}

/// Where the sound is in a WAV file.
struct Layout {
    data: u64,
    frames: u64,
    frame_bytes: u64,
    /// The byte silence is made of.
    zero: u8,
}

/// The layout of the WAV `f`, when its samples are ones silence can be written into (integer or
/// float PCM).
fn wav(f: &mut (impl Read + Seek)) -> Option<Layout> {
    let len = f.seek(SeekFrom::End(0)).ok()?;
    f.seek(SeekFrom::Start(0)).ok()?;
    let mut head = [0u8; 12];
    f.read_exact(&mut head).ok()?;
    if &head[..4] != b"RIFF" || &head[8..] != b"WAVE" {
        return None;
    }
    let (mut at, mut form) = (12u64, None);
    while at + 8 <= len {
        f.seek(SeekFrom::Start(at)).ok()?;
        let mut h = [0u8; 8];
        f.read_exact(&mut h).ok()?;
        let size = u64::from(u32::from_le_bytes([h[4], h[5], h[6], h[7]]));
        match &h[..4] {
            b"fmt " if size >= 16 => {
                let mut b = [0u8; 26];
                let n = usize::try_from(size.min(26)).ok()?;
                f.read_exact(&mut b[..n]).ok()?;
                let word = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
                // The format, or the one an extensible header names.
                let tag = if word(0) == 0xfffe { word(24) } else { word(0) };
                let (channels, align, bits) = (word(2), word(12), word(14));
                let plain = (tag == 1 || tag == 3)
                    && channels > 0
                    && align > 0
                    && bits % 8 == 0
                    && u32::from(align) == u32::from(channels) * u32::from(bits / 8);
                form = Some(plain.then_some((u64::from(align), if bits == 8 { 128 } else { 0 }))?);
            }
            b"data" => {
                let (frame_bytes, zero) = form?;
                let bytes = size.min(len - at - 8);
                return Some(Layout { data: at + 8, frames: bytes / frame_bytes, frame_bytes, zero });
            }
            _ => {}
        }
        at += 8 + size + size % 2;
    }
    None
}

/// Writes the audio file `from` into `to` with all but `parts` of it silent, the same length.
/// True when it is now a WAV of 32-bit floats where it was another kind (one silence cannot be
/// written into), false when it is the kind it was. `tell`: bytes read; an error stops.
pub fn write(from: &Path, parts: &Parts, to: &mut impl Write, tell: &mut dyn FnMut(u64) -> Result<(), String>) -> Result<bool, String> {
    let e = |e: std::io::Error| super::err(from, e);
    let mut f = std::fs::File::open(from).map_err(e)?;
    let len = f.metadata().map_err(e)?.len();
    let silence = if parts.whole() { None } else { wav(&mut f) };
    if silence.is_none()
        && !parts.whole()
        && let Some(b) = decoded(from, parts, len)
    {
        tell(len)?;
        to.write_all(&b).map_err(|e| e.to_string())?;
        return Ok(true);
    }
    // The stretches of bytes to keep: all but the sound outside the parts.
    let mut keep: Vec<(u64, u64)> = Vec::new();
    let mut zero = 0;
    if let Some(l) = &silence {
        zero = l.zero;
        keep.push((0, l.data));
        keep.extend(parts.frames(l.frames).into_iter().map(|(a, b)| (l.data + a * l.frame_bytes, l.data + b * l.frame_bytes)));
        keep.push((l.data + l.frames * l.frame_bytes, len));
    } else {
        keep.push((0, len));
    }
    f.seek(SeekFrom::Start(0)).map_err(e)?;
    let mut buf = vec![0u8; 1 << 18];
    let mut at = 0u64;
    loop {
        let n = f.read(&mut buf).map_err(e)?;
        if n == 0 {
            return Ok(false);
        }
        // What of this block is kept stays; the gaps between are silenced.
        let end = at + n as u64;
        let mut quiet = at;
        for (a, b) in keep.iter().filter(|k| k.1 > at && k.0 < end).copied().chain([(end, end)]) {
            if a > quiet {
                buf[(quiet - at) as usize..(a.min(end) - at) as usize].fill(zero);
            }
            quiet = quiet.max(b.min(end));
        }
        to.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        at = end;
        tell(n as u64)?;
    }
}

/// The file decoded, silenced outside `parts`, as a WAV of 32-bit floats; none when it cannot
/// be, or when that would be larger than the file as it is.
fn decoded(from: &Path, parts: &Parts, len: u64) -> Option<Vec<u8>> {
    let bytes = std::fs::read(from).ok()?;
    let ext = from.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let (_, mut buf) = craft_audio::decode(&bytes, ext.as_deref()).ok()?;
    let frames = buf.frames();
    let kept = parts.share() * frames as f64 * buf.channels.len() as f64 * 4.0;
    if frames == 0 || kept >= len as f64 {
        return None;
    }
    let keep = parts.frames(frames as u64);
    for c in &mut buf.channels {
        let mut quiet = 0usize;
        for (a, b) in keep.iter().map(|k| (k.0 as usize, k.1 as usize)).chain([(c.len(), c.len())]) {
            if let Some(x) = c.get_mut(quiet..a) {
                x.fill(0.0);
            }
            quiet = b;
        }
    }
    crate::recording::wav_bytes(&buf.channels, buf.sample_rate).ok()
}
