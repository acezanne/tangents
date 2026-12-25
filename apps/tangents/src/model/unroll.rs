//! Unrolling a session (stage 2), the parts that need no app: the event log read back as typed
//! events, the playing stretches of the recording cut into the loop's passes ([`Piece`]), the
//! mutes, solos and drum row mutes as they stood over time, the arrangement's file
//! (`arrangement.json`, [`ArrangeMeta`]) and the comparison of two recordings ([`compare`]).
//! The baking itself is `app::unroll`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// The arrangement's files in a session's folder.
pub const SESSION_FILE: &str = "arrangement.scraft";
pub const META_FILE: &str = "arrangement.json";
/// The arrangement bounced for the comparison (and the view's listening).
pub const BOUNCE_FILE: &str = "arrangement.wav";
pub const FORMAT: u32 = 1;

/// One event of the log (the kinds unrolling reads).
#[derive(Clone, Debug, PartialEq)]
pub enum Ev {
    Start {
        pos: i64,
    },
    Transport {
        play: bool,
        pos: i64,
    },
    Mute {
        track: u64,
        on: bool,
    },
    Solo {
        track: u64,
        on: bool,
    },
    /// The starting state of a drum track's row mutes.
    Rows {
        track: u64,
        muted: Vec<bool>,
    },
    Row {
        track: u64,
        row: usize,
        on: bool,
    },
    /// A control moved by the pointer: its target (as the matrix names it) and travel.
    Move {
        target: Value,
        v: f32,
    },
    /// A live connection's value (a matrix row on a controller, a device binding).
    Cell {
        row: u64,
        v: f32,
        target: Option<Value>,
    },
    Pass {
        n: u64,
    },
    /// The chord sounding from here on (no root: off).
    Chord(Sounded),
    /// The part (or progression, or structure) playing from here on (none: none).
    Part {
        name: Option<String>,
    },
}

/// A chord as the log keeps it: its root and voiced tones (pitch classes) and its words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sounded {
    pub root: Option<u8>,
    pub tones: Vec<u8>,
    pub words: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// The master frame it landed at.
    pub f: u64,
    pub ev: Ev,
}

fn u(v: &Value, k: &str) -> Option<u64> {
    v.get(k).and_then(Value::as_u64)
}

fn b(v: &Value, k: &str) -> Option<bool> {
    v.get(k).and_then(Value::as_bool)
}

fn x(v: &Value, k: &str) -> Option<f32> {
    v.get(k).and_then(Value::as_f64).map(|f| f as f32)
}

/// One line of the log as an event (none: a header, a kind not read here, a torn line).
fn event(line: &str) -> Option<Event> {
    let v: Value = serde_json::from_str(line).ok()?;
    let f = u(&v, "f")?;
    let pos = v.get("pos").and_then(Value::as_i64).unwrap_or(0);
    let ev = match v.get("k")?.as_str()? {
        "start" => Ev::Start { pos },
        "transport" => Ev::Transport { play: b(&v, "play")?, pos },
        "mute" => Ev::Mute { track: u(&v, "track")?, on: b(&v, "on")? },
        "solo" => Ev::Solo { track: u(&v, "track")?, on: b(&v, "on")? },
        "rows" => Ev::Rows { track: u(&v, "track")?, muted: v.get("muted")?.as_array()?.iter().map(|m| m.as_bool().unwrap_or(false)).collect() },
        "row" => Ev::Row { track: u(&v, "track")?, row: usize::try_from(u(&v, "row")?).ok()?, on: b(&v, "on")? },
        "move" => Ev::Move { target: v.get("target")?.clone(), v: x(&v, "v")? },
        "cell" => Ev::Cell { row: u(&v, "row")?, v: x(&v, "v")?, target: v.get("target").cloned() },
        "pass" => Ev::Pass { n: u(&v, "n")? },
        "chord" => Ev::Chord(Sounded {
            root: u(&v, "root").map(|r| (r % 12) as u8),
            tones: v.get("tones").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).map(|t| (t % 12) as u8).collect(),
            words: v.get("words").and_then(Value::as_str).unwrap_or_default().to_string(),
        }),
        "part" => Ev::Part { name: v.get("name").and_then(Value::as_str).map(str::to_string) },
        _ => return None,
    };
    Some(Event { f, ev })
}

/// The log's events in order (lines that cannot be read are skipped, as stage 1 says).
pub fn parse(text: &str) -> Vec<Event> {
    let mut out: Vec<Event> = text.lines().filter_map(event).collect();
    out.sort_by_key(|e| e.f);
    out
}

/// A stretch of the recording while the transport played: master frames `from..to`, the
/// transport at `pos` (samples) when it began.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub from: u64,
    pub to: u64,
    pub pos: i64,
}

/// The playing stretches of a recording `frames` long.
pub fn segments(events: &[Event], frames: u64) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut open: Option<(u64, i64)> = None;
    for e in events {
        match e.ev {
            Ev::Start { pos } => open = Some((e.f, pos)),
            Ev::Transport { play: true, pos } if open.is_none() => open = Some((e.f, pos)),
            Ev::Transport { play: false, .. } => {
                if let Some((a, pos)) = open.take() {
                    out.push(Segment { from: a, to: e.f.min(frames), pos });
                }
            }
            _ => {}
        }
    }
    if let Some((a, pos)) = open {
        out.push(Segment { from: a, to: frames, pos });
    }
    out.retain(|s| s.to > s.from);
    out
}

/// One pass of the loop (or the part of one) as it played: from arrangement sample `at`, loop
/// samples `from..to`, with the free clock at `clock` (where playback started plus what has
/// played since, through the wraps; see `soundcraft_mix::FreeRun`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub at: i64,
    pub from: i64,
    pub to: i64,
    pub clock: i64,
}

impl Piece {
    pub fn len(&self) -> i64 {
        self.to - self.from
    }

    /// The pass of the free clock it is (0: the first since playback started).
    pub fn pass(&self, loop_len: i64) -> i64 {
        soundcraft_mix::pass_at(self.clock, self.from, loop_len)
    }
}

/// The pieces the playing stretches make of the loop `start..end` (samples): each stretch from
/// its transport position to the loop's end, then whole passes, the last one cut where it stops.
/// The free clock starts with each stretch at its transport position (a session begun on a
/// running loop: as if playback had started there; see the module notes of `app::unroll`).
pub fn pieces(segs: &[Segment], start: i64, end: i64) -> Vec<Piece> {
    let len = end - start;
    let mut out = Vec::new();
    if len <= 0 {
        return out;
    }
    for s in segs {
        let mut at = i64::try_from(s.from).unwrap_or(i64::MAX);
        let stop = i64::try_from(s.to).unwrap_or(i64::MAX);
        let mut pos = if (start..end).contains(&s.pos) { s.pos } else { start };
        let mut clock = pos;
        while at < stop {
            let n = (end - pos).min(stop - at);
            out.push(Piece { at, from: pos, to: pos + n, clock });
            at += n;
            clock += n;
            pos = start;
        }
    }
    out
}

/// Each track's mute as heard (muted, or not soloed while another track is) over time: its
/// changes `(frame, muted)`, the first at the first event. Tracks never named stay out.
pub fn heard_mutes(events: &[Event]) -> BTreeMap<u64, Vec<(u64, bool)>> {
    let mut mute: BTreeMap<u64, bool> = BTreeMap::new();
    let mut solo: BTreeMap<u64, bool> = BTreeMap::new();
    let mut out: BTreeMap<u64, Vec<(u64, bool)>> = BTreeMap::new();
    for e in events {
        match e.ev {
            Ev::Mute { track, on } => {
                mute.insert(track, on);
            }
            Ev::Solo { track, on } => {
                solo.insert(track, on);
            }
            _ => continue,
        }
        let any_solo = solo.values().any(|s| *s);
        let tracks: Vec<u64> = mute.keys().chain(solo.keys()).copied().collect();
        for t in tracks {
            let off = mute.get(&t).copied().unwrap_or(false) || (any_solo && !solo.get(&t).copied().unwrap_or(false));
            let line = out.entry(t).or_default();
            match line.last_mut() {
                Some(last) if last.1 == off => {}
                Some(last) if last.0 == e.f => last.1 = off,
                _ => line.push((e.f, off)),
            }
        }
    }
    out
}

/// A drum track's muted rows over time: `(frame, rows)` from the start.
pub fn row_mutes(events: &[Event], track: u64) -> Vec<(u64, Vec<bool>)> {
    let mut out: Vec<(u64, Vec<bool>)> = vec![(0, Vec::new())];
    for e in events {
        let mut now = out.last().map(|l| l.1.clone()).unwrap_or_default();
        match &e.ev {
            Ev::Rows { track: t, muted } if *t == track => now.clone_from(muted),
            Ev::Row { track: t, row, on } if *t == track => {
                if now.len() <= *row {
                    now.resize(row + 1, false);
                }
                now[*row] = *on;
            }
            _ => continue,
        }
        out.push((e.f, now));
    }
    out
}

/// What held at `frame` in a time line of changes (the first entry before it).
pub fn at<T>(line: &[(u64, T)], frame: u64) -> Option<&T> {
    let i = line.partition_point(|p| p.0 <= frame);
    i.checked_sub(1).and_then(|j| line.get(j)).map(|p| &p.1)
}

/// The pointer's moves by target (its JSON as the key): the target and its `(frame, travel)`.
pub fn moves(events: &[Event]) -> BTreeMap<String, (Value, Vec<(u64, f32)>)> {
    let mut out: BTreeMap<String, (Value, Vec<(u64, f32)>)> = BTreeMap::new();
    for e in events {
        let (target, v) = match &e.ev {
            Ev::Move { target, v } => (target, *v),
            // A device binding has its parameter alone: its value is a travel, as a move's.
            Ev::Cell { target: Some(target), v, .. } => (target, *v),
            _ => continue,
        };
        out.entry(target.to_string()).or_insert_with(|| (target.clone(), Vec::new())).1.push((e.f, v));
    }
    out
}

/// The matrix rows' live values `(frame, value)`, by row.
pub fn cells(events: &[Event]) -> BTreeMap<u64, Vec<(u64, f32)>> {
    let mut out: BTreeMap<u64, Vec<(u64, f32)>> = BTreeMap::new();
    for e in events {
        if let Ev::Cell { row, v, target: None } = e.ev {
            out.entry(row).or_default().push((e.f, v));
        }
    }
    out
}

/// Breakpoints with the ones a straight line through their neighbours gives (within `eps`) left
/// out; the first and last stay.
pub fn thin(points: &[(i64, f32)], eps: f32) -> Vec<(i64, f32)> {
    let mut out: Vec<(i64, f32)> = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        let next = points.get(i + 1);
        if let (Some(a), Some(c)) = (out.last(), next)
            && c.0 > a.0
        {
            let t = (p.0 - a.0) as f64 / (c.0 - a.0) as f64;
            let line = a.1 + (c.1 - a.1) * t as f32;
            if (line - p.1).abs() <= eps {
                continue;
            }
        }
        out.push(*p);
    }
    out
}

/// A track of the arrangement as its file lists it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArrangedTrack {
    pub id: u64,
    pub name: String,
    pub kind: String,
    pub clips: usize,
    /// Its automation lanes (their labels).
    pub lanes: Vec<String>,
}

/// How the arrangement compares with the recorded master.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    /// Every loud window within the tolerance.
    pub matches: bool,
    /// Windows compared (either side above the floor), and how many were within the tolerance.
    pub windows: usize,
    pub within: usize,
    /// The largest difference of level (dB) and the mean one, over the loud windows.
    pub max_db: f32,
    pub mean_db: f32,
    /// The largest differences, by time range (seconds) and how many dB.
    pub worst: Vec<(f64, f64, f32)>,
    /// How much later the recording is (ms): the output's own delay (a limiter's look-ahead,
    /// say), which a bounce does not have; taken out before comparing.
    #[serde(default)]
    pub lag_ms: f64,
}

/// `arrangement.json`: what was made, from what, and what did not come along.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArrangeMeta {
    pub format: u32,
    pub session: String,
    /// When it was made (unix seconds), and the project's history step it was made from (none:
    /// the project as it was then, the step being gone).
    pub made: i64,
    pub from_step: Option<String>,
    pub rate: u32,
    pub frames: u64,
    pub bpm: f64,
    pub beats_per_bar: u32,
    pub key: String,
    pub tracks: Vec<ArrangedTrack>,
    /// What is not carried over, in words.
    pub not_carried: Vec<String>,
    /// Caveats (edited while recording, a guessed free clock).
    pub caveats: Vec<String>,
    /// One-shots time-stretched in grains: (track, stretch, grain seconds), played as they were.
    #[serde(default)]
    pub grains: Vec<(u64, f64, f64)>,
    #[serde(default)]
    pub comparison: Option<Comparison>,
    /// Its piano roll instruments (track ids): which of its instruments the panel shows as keys.
    #[serde(default)]
    pub rolls: Vec<u64>,
    /// When it was last edited in its view (unix seconds; none: as unrolled). An edited
    /// arrangement is its own: the comparison is of how it was unrolled.
    #[serde(default)]
    pub edited: Option<i64>,
}

impl ArrangeMeta {
    pub fn read(dir: &Path) -> Result<ArrangeMeta, String> {
        let p = dir.join(META_FILE);
        let t = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        serde_json::from_str(&t).map_err(|e| format!("{}: {e}", p.display()))
    }

    pub fn write(&self, dir: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = dir.join("arrangement.json.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, dir.join(META_FILE)).map_err(|e| format!("{}: {e}", dir.display()))
    }

    /// "matches the recording", or "differs from the recording in: 0:12–0:14 (4.1 db), …".
    pub fn comparison_text(&self) -> Option<String> {
        let c = self.comparison.as_ref()?;
        if self.edited.is_some() {
            return Some("edited since it was unrolled: it is its own now, no longer compared with the recording".into());
        }
        if c.matches {
            return Some(format!("matches the recording (within {TOLERANCE_DB:.1} db, largest {:.1} db)", c.max_db));
        }
        let ranges: Vec<String> = c
            .worst
            .iter()
            .map(|(a, b, db)| format!("{}–{} ({db:.1} db)", super::sessions::clock(*a), super::sessions::clock(b.max(a + 1.0))))
            .collect();
        Some(format!("differs from the recording in: {}", ranges.join(", ")))
    }
}

/// A stereo float WAV read whole: its rate and interleaved samples (a mono file: twice).
pub fn read_wav(path: &Path) -> Result<(u32, Vec<f32>), String> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let bad = || format!("{}: not a WAV file this reads", path.display());
    if b.get(0..4) != Some(b"RIFF") || b.get(8..12) != Some(b"WAVE") {
        return Err(bad());
    }
    let (mut at, mut fmt, mut data) = (12usize, None, None);
    while at + 8 <= b.len() {
        let id = &b[at..at + 4];
        let len = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
        let body = at + 8;
        let end = (body + len).min(b.len());
        if id == b"fmt " {
            fmt = Some(&b[body..end]);
        } else if id == b"data" {
            data = Some(&b[body..end]);
        }
        at = body + len + (len & 1);
    }
    let (fmt, data) = (fmt.ok_or_else(bad)?, data.ok_or_else(bad)?);
    let word = |i: usize| fmt.get(i..i + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]));
    let tag = word(0);
    let channels = usize::from(word(2).max(1));
    let rate = fmt.get(4..8).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    let bits = word(14);
    let float = tag == 3 || (tag == 0xFFFE && fmt.get(24..26) == Some(&[3, 0]));
    let samples: Vec<f32> = match (float, bits) {
        (true, 32) => data.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect(),
        (false, 16) => data.as_chunks::<2>().0.iter().map(|c| f32::from(i16::from_le_bytes(*c)) / 32_768.0).collect(),
        (false, 24) => data.as_chunks::<3>().0.iter().map(|c| (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_608.0).collect(),
        _ => return Err(bad()),
    };
    let stereo: Vec<f32> = samples
        .chunks(channels)
        .flat_map(|f| {
            let l = f.first().copied().unwrap_or(0.0);
            [l, f.get(1).copied().unwrap_or(l)]
        })
        .collect();
    Ok((rate, stereo))
}

/// The comparison's window (frames at 48 kHz: about 85 ms) and what counts as quiet.
pub const WINDOW_SECONDS: f64 = 0.085;
pub const FLOOR_DB: f32 = -50.0;
/// How far a window's level may be from the recording's and still match.
pub const TOLERANCE_DB: f32 = 3.0;

fn level_db(s: &[f32]) -> f32 {
    if s.is_empty() {
        return -144.0;
    }
    let e: f64 = s.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / s.len() as f64;
    (10.0 * e.max(1e-15).log10()) as f32
}

/// Compares `got` with `want` (both stereo interleaved at `rate`) window by window: each loud
/// window's level difference in dB. Timing is not compared below a window, so the residue a
/// live recording carries (block-sized moves, the output latency) does not count.
pub fn compare(want: &[f32], got: &[f32], rate: u32) -> Comparison {
    let lag = lag_of(want, got, rate);
    let got: Vec<f32> = std::iter::repeat_n(0.0, lag * 2).chain(got.iter().copied()).take(got.len()).collect();
    let mut c = compare_aligned(want, &got, rate);
    c.lag_ms = lag as f64 * 1000.0 / f64::from(rate.max(1));
    c
}

/// Frames the recording `want` is later than `got` (0 to 100 ms), from their envelopes (the
/// first minute, in blocks of 32 frames).
fn lag_of(want: &[f32], got: &[f32], rate: u32) -> usize {
    const B: usize = 32;
    let env = |s: &[f32]| -> Vec<f32> { s.chunks(B * 2).take(rate as usize * 60 / B).map(|c| c.iter().map(|v| v.abs()).sum()).collect() };
    let (a, b) = (env(want), env(got));
    let most = (rate as usize / 10) / B;
    let score = |k: usize| -> f64 { b.iter().zip(a.iter().skip(k)).map(|(x, y)| f64::from(*x) * f64::from(*y)).sum() };
    let best = (0..=most).map(|k| (k, score(k))).fold((0, f64::MIN), |m, x| if x.1 > m.1 * (1.0 + 1e-9) { x } else { m });
    best.0 * B
}

fn compare_aligned(want: &[f32], got: &[f32], rate: u32) -> Comparison {
    let w = ((f64::from(rate) * WINDOW_SECONDS) as usize).max(64) * 2;
    let n = want.len().max(got.len()).div_ceil(w);
    let mut diffs: Vec<(usize, f32)> = Vec::new();
    for i in 0..n {
        let r = i * w..(i + 1) * w;
        let a = level_db(want.get(r.start.min(want.len())..r.end.min(want.len())).unwrap_or(&[]));
        let b = level_db(got.get(r.start.min(got.len())..r.end.min(got.len())).unwrap_or(&[]));
        if a.max(b) < FLOOR_DB {
            continue;
        }
        diffs.push((i, (a.max(FLOOR_DB - 10.0) - b.max(FLOOR_DB - 10.0)).abs()));
    }
    let within = diffs.iter().filter(|d| d.1 <= TOLERANCE_DB).count();
    let max_db = diffs.iter().map(|d| d.1).fold(0.0, f32::max);
    let mean_db = if diffs.is_empty() { 0.0 } else { diffs.iter().map(|d| d.1).sum::<f32>() / diffs.len() as f32 };
    // The worst windows, neighbours joined into ranges.
    let secs = (w / 2) as f64 / f64::from(rate.max(1));
    let mut bad: Vec<(usize, f32)> = diffs.iter().copied().filter(|d| d.1 > TOLERANCE_DB).collect();
    bad.sort_by_key(|d| d.0);
    let mut ranges: Vec<(usize, usize, f32)> = Vec::new();
    for (i, d) in bad {
        match ranges.last_mut() {
            Some(r) if r.1 + 1 >= i => {
                r.1 = i;
                r.2 = r.2.max(d);
            }
            _ => ranges.push((i, i, d)),
        }
    }
    ranges.sort_by(|a, b| b.2.total_cmp(&a.2));
    let worst = ranges.iter().take(3).map(|r| (r.0 as f64 * secs, (r.1 + 1) as f64 * secs, r.2)).collect();
    Comparison { matches: within == diffs.len(), windows: diffs.len(), within, max_db, mean_db, worst, lag_ms: 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = r#"{"kind":"tangents-session-log","format":1,"rate":48000}
{"f":0,"ms":0,"k":"start","pos":0,"step":"a","playing":true}
{"f":0,"ms":0,"k":"mute","track":1,"on":false,"init":true}
{"f":0,"ms":0,"k":"mute","track":2,"on":false,"init":true}
{"f":0,"ms":0,"k":"rows","track":2,"muted":[false,true]}
{"f":1000,"ms":20,"k":"mute","track":1,"on":true}
{"f":2000,"ms":40,"k":"solo","track":2,"on":true}
{"f":2500,"ms":50,"k":"row","track":2,"row":0,"on":true}
{"f":3000,"ms":60,"k":"move","target":{"track":1,"what":{"kind":"volume"}},"v":0.5}
{"f":3500,"ms":70,"k":"cell","row":9,"v":0.25}
{"f":4000,"ms":80,"k":"transport","play":false,"pos":4000}
{"f":6000,"ms":120,"k":"transport","play":true,"pos":100}
{"f":7000,"ms":140,"k":"mo"#;

    #[test]
    fn the_log_reads_as_events_segments_and_pieces() {
        let ev = parse(LOG);
        assert_eq!(ev.len(), 11, "the header and the torn line skipped");
        let segs = segments(&ev, 9000);
        assert_eq!(segs, vec![Segment { from: 0, to: 4000, pos: 0 }, Segment { from: 6000, to: 9000, pos: 100 }]);
        // A loop of 1500 samples: whole passes, then from where the transport was.
        let p = pieces(&segs, 0, 1500);
        let short: Vec<(i64, i64, i64)> = p.iter().map(|p| (p.at, p.from, p.to)).collect();
        assert_eq!(short, vec![(0, 0, 1500), (1500, 0, 1500), (3000, 0, 1000), (6000, 100, 1500), (7400, 0, 1500), (8900, 0, 100)]);
        assert_eq!(p.iter().map(|p| p.pass(1500)).collect::<Vec<_>>(), vec![0, 1, 2, 0, 1, 2]);
        // Mutes as heard: the solo silences the others.
        let m = heard_mutes(&ev);
        assert_eq!(m[&1], vec![(0, false), (1000, true)]);
        assert_eq!(m[&2], vec![(0, false)]);
        let rows = row_mutes(&ev, 2);
        assert_eq!(at(&rows, 100).unwrap(), &vec![false, true]);
        assert_eq!(at(&rows, 2600).unwrap(), &vec![true, true]);
        assert_eq!(moves(&ev).values().next().unwrap().1, vec![(3000, 0.5)]);
        assert_eq!(cells(&ev)[&9], vec![(3500, 0.25)]);
    }

    #[test]
    fn thinning_keeps_the_corners() {
        let p = [(0, 0.0), (10, 1.0), (20, 2.0), (30, 2.0), (40, 2.0), (50, 0.0)];
        assert_eq!(thin(&p, 1e-4), vec![(0, 0.0), (20, 2.0), (40, 2.0), (50, 0.0)]);
    }

    #[test]
    fn the_comparison_finds_where_two_recordings_differ() {
        let rate = 8000;
        let tone: Vec<f32> = (0..rate * 4).flat_map(|i| [((i as f32) * 0.05).sin() * 0.5; 2]).collect();
        let c = compare(&tone, &tone, rate as u32);
        assert!(c.matches && c.windows > 40 && c.max_db < 1e-3);
        let mut quiet = tone.clone();
        for v in &mut quiet[(rate * 2) as usize * 2..(rate * 3) as usize * 2] {
            *v *= 0.25;
        }
        let c = compare(&tone, &quiet, rate as u32);
        assert!(!c.matches && (c.max_db - 12.04).abs() < 0.1, "{c:?}");
        let (a, b, _) = c.worst[0];
        assert!((a - 2.0).abs() < 0.1 && (b - 3.0).abs() < 0.1, "{a} {b}");
    }
}
