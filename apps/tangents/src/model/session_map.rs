//! A whole recorded session as a welcome tile draws a project (see `ui::tile`): the project as it
//! was when the recording began, laid out pass after pass along the recording's time, only what
//! was heard (track mutes and solos, drum rows muted, stopped tracks and silences left out), and
//! what the log says of the chords and parts over time.
//!
//! What it shows is as written: the notes and shapes of the arrangement, not the chord field's
//! re-pitching of them, a pattern's variations or a part's own window; the log holds none of
//! those (unrolling works them out, see `app::unroll`).

use crate::model::preview::{self, Hits, Line, Notes, Preview, Spans, Whole};
use crate::model::project::ProjectFile;
use crate::model::sessions::SessionMeta;
use crate::model::unroll::{self as un, Ev, Event, Piece, Sounded};
use soundcraft_engine::model::Session;
use std::collections::BTreeMap;

/// At most this many notes or hits a track (an hour of sixteenths): past it, evenly fewer.
const MOST: usize = 24_000;

/// What held over a stretch of the recording (0 … 1 across it).
#[derive(Clone, Debug, PartialEq)]
pub struct Span<T> {
    pub from: f32,
    pub to: f32,
    pub what: T,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionMap {
    /// The session as one long arrangement.
    pub picture: Preview,
    pub chords: Vec<Span<Sounded>>,
    pub parts: Vec<Span<String>>,
    /// The log says which chords and parts sounded (older recordings' does not).
    pub harmony: bool,
    /// The log says when it played (else nothing can be laid out over time).
    pub played: bool,
}

/// The loop the recording went round, samples: the project's region or its whole arrangement; or,
/// where the log's passes came round at another pace, as long as they did.
pub fn lap(region: Option<(i64, i64)>, whole: i64, events: &[Event]) -> (i64, i64) {
    let (start, end) = region.filter(|(a, b)| a < b && *b <= whole).unwrap_or((0, whole));
    let at: Vec<i64> = events.iter().filter(|e| matches!(e.ev, Ev::Pass { .. })).filter_map(|e| i64::try_from(e.f).ok()).collect();
    let mut gaps: Vec<i64> = at.windows(2).map(|w| w[1] - w[0]).filter(|g| *g > 0).collect();
    gaps.sort_unstable();
    match gaps.get(gaps.len() / 2) {
        Some(g) if (g - (end - start)).abs() * 100 > end - start => (start, start + g),
        _ => (start, end),
    }
}

/// Everything needed to lay the loop out along the recording.
struct Layout {
    pieces: Vec<Piece>,
    /// The whole arrangement (what the loop's fractions are of) and the recording, samples.
    whole: f64,
    frames: f64,
    mutes: BTreeMap<u64, Vec<(u64, bool)>>,
    stopped: Vec<u64>,
}

impl Layout {
    /// Where in the recording the loop's fractions `a..b` play in piece `p` (samples).
    fn placed(&self, p: &Piece, a: f32, b: f32) -> Option<(f64, f64)> {
        let (a, b) = (f64::from(a) * self.whole, f64::from(b) * self.whole);
        let (a, b) = (a.max(p.from as f64), b.min(p.to as f64));
        (b >= a && a < p.to as f64).then_some((p.at as f64 + a - p.from as f64, p.at as f64 + b - p.from as f64))
    }

    /// The parts of `from..to` (samples) in which track `t` was heard.
    fn heard(&self, t: u64, from: f64, to: f64) -> Vec<(f64, f64)> {
        if self.stopped.contains(&t) {
            return Vec::new();
        }
        let Some(line) = self.mutes.get(&t) else { return vec![(from, to)] };
        let mut out: Vec<(f64, f64)> = Vec::new();
        let mut on = !un::at(line, from.max(0.0) as u64).copied().unwrap_or(false);
        let mut at = from;
        for (f, muted) in line.iter().filter(|(f, _)| (*f as f64) > from && (*f as f64) < to) {
            if on == *muted {
                if on {
                    out.push((at, *f as f64));
                }
                (on, at) = (!on, *f as f64);
            }
        }
        if on {
            out.push((at, to));
        }
        out
    }

    /// Whether track `t` is heard at sample `at`, and until when (before `to`).
    fn heard_until(&self, t: u64, at: f64, to: f64) -> Option<f64> {
        self.heard(t, at, to.max(at + 1.0)).first().filter(|h| h.0 <= at + 0.5).map(|h| h.1.min(to))
    }

    fn part(&self, x: f64) -> f32 {
        (x / self.frames).clamp(0.0, 1.0) as f32
    }
}

fn thinned<T: Copy>(v: &[T]) -> Vec<T> {
    v.iter().step_by(v.len().div_ceil(MOST).max(1)).copied().collect()
}

/// A track's notes, pass after pass; one starting while the track is muted is not there, one
/// muted on its way ends there.
fn notes(l: &Layout, t: u64, n: &Notes) -> Notes {
    let mut all = Vec::new();
    for p in &l.pieces {
        for (i, v) in n.notes.iter().enumerate() {
            let starts = f64::from(v[0]) * l.whole >= p.from as f64 - 0.5;
            let Some((a, b)) = l.placed(p, v[0], v[0] + v[1]).filter(|_| starts) else { continue };
            if let Some(b) = l.heard_until(t, a, b) {
                all.push(([l.part(a), l.part(b) - l.part(a), v[2]], n.pcs.get(i).copied().unwrap_or(0)));
            }
        }
    }
    let all = thinned(&all);
    Notes { color: n.color, notes: all.iter().map(|x| x.0).collect(), pcs: all.iter().map(|x| x.1).collect() }
}

/// A drum track's hits, those of a row muted then left out (`pitches`: each hit's; `row`: the
/// pitch of a row).
fn hits(l: &Layout, t: u64, h: &Hits, pitches: &[u8], rows: &[(u64, Vec<bool>)], row: impl Fn(usize) -> u8) -> Hits {
    let mut all = Vec::new();
    for p in &l.pieces {
        for (i, v) in h.hits.iter().enumerate() {
            let starts = f64::from(v[0]) * l.whole >= p.from as f64 - 0.5;
            let Some((a, _)) = l.placed(p, v[0], v[0]).filter(|_| starts) else { continue };
            let quiet = un::at(rows, a as u64).is_some_and(|m| m.iter().enumerate().any(|(r, off)| *off && Some(&row(r)) == pitches.get(i)));
            if !quiet && l.heard_until(t, a, a).is_some() {
                all.push([l.part(a), v[1]]);
            }
        }
    }
    Hits { color: h.color, hits: thinned(&all) }
}

fn spans(l: &Layout, t: u64, s: &Spans) -> Spans {
    let mut out = Vec::new();
    for p in &l.pieces {
        for v in &s.spans {
            let Some((a, b)) = l.placed(p, v[0], v[0] + v[1]) else { continue };
            out.extend(l.heard(t, a, b).into_iter().filter(|h| h.1 > h.0).map(|h| [l.part(h.0), l.part(h.1) - l.part(h.0)]));
        }
    }
    Spans { color: s.color, spans: out }
}

/// The parts of the polyline `pts` between `x0` and `x1`, cut at both.
fn cut(pts: &[[f32; 2]], x0: f32, x1: f32) -> Vec<Vec<[f32; 2]>> {
    let mut out: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut run: Vec<[f32; 2]> = Vec::new();
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let dx = b[0] - a[0];
        // Where along the segment it is inside.
        let (mut t0, mut t1) = (0.0f32, 1.0f32);
        if dx.abs() < 1e-9 {
            if a[0] < x0 || a[0] > x1 {
                t1 = -1.0;
            }
        } else {
            let (p, q) = ((x0 - a[0]) / dx, (x1 - a[0]) / dx);
            t0 = t0.max(p.min(q));
            t1 = t1.min(p.max(q));
        }
        if t1 <= t0 {
            if run.len() > 1 {
                out.push(std::mem::take(&mut run));
            }
            run.clear();
            continue;
        }
        let at = |t: f32| [a[0] + dx * t, a[1] + (b[1] - a[1]) * t];
        if run.is_empty() || t0 > 0.0 {
            if run.len() > 1 {
                out.push(std::mem::take(&mut run));
            }
            run = vec![at(t0)];
        }
        run.push(at(t1));
        if t1 < 1.0 {
            out.push(std::mem::take(&mut run));
        }
    }
    if run.len() > 1 {
        out.push(run);
    }
    out
}

fn lines(l: &Layout, t: u64, s: &Line, out: &mut Vec<Line>) {
    let (lo, hi) = s.points.iter().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(p[0]), m.1.max(p[0])));
    for p in &l.pieces {
        let Some((a, b)) = l.placed(p, lo, hi) else { continue };
        // A recording's sample as the loop's fraction, and back.
        let back = |x: f64| ((x - p.at as f64 + p.from as f64) / l.whole) as f32;
        for (h0, h1) in l.heard(t, a, b) {
            for pts in cut(&s.points, back(h0), back(h1)) {
                let points = pts.iter().map(|q| [l.part(f64::from(q[0]) * l.whole - p.from as f64 + p.at as f64), q[1]]).collect();
                out.push(Line { color: s.color, points, scale: s.scale.clone() });
            }
        }
    }
}

/// What `pick` says of the events, as stretches up to the next that says something.
fn stretches<T: PartialEq>(events: &[Event], frames: f64, pick: impl Fn(&Ev) -> Option<Option<T>>) -> Vec<Span<T>> {
    let mut out: Vec<Span<T>> = Vec::new();
    let mut now: Option<(f32, T)> = None;
    let end = |now: Option<(f32, T)>, to: f32, out: &mut Vec<Span<T>>| {
        if let Some((from, what)) = now.filter(|n| to > n.0) {
            out.push(Span { from, to, what });
        }
    };
    for e in events {
        let Some(what) = pick(&e.ev) else { continue };
        let at = (e.f as f64 / frames).clamp(0.0, 1.0) as f32;
        if now.as_ref().map(|n| &n.1) == what.as_ref() {
            continue;
        }
        end(now.take(), at, &mut out);
        now = what.map(|w| (at, w));
    }
    end(now, 1.0, &mut out);
    out
}

/// The stretches the transport stood still in cut out of `v`: nothing sounded then.
fn while_playing<T: Clone>(v: Vec<Span<T>>, played: &[(f32, f32)]) -> Vec<Span<T>> {
    v.into_iter()
        .flat_map(|s| {
            played
                .iter()
                .map(move |(a, b)| Span { from: s.from.max(*a), to: s.to.min(*b), what: s.what.clone() })
                .filter(|s| s.to > s.from)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Session `meta` (its events `events`) on the project `file`, `session` as it was when it began.
pub fn build(session: &Session, file: &ProjectFile, meta: &SessionMeta, events: &[Event]) -> SessionMap {
    // The history keeps a step without its bars (the list's summary): the session knows them.
    let file = ProjectFile { bars: meta.loop_bars.max(1), ..file.clone() };
    let bar = session.tempo.meter_at_tick(0).ticks_per_bar().max(1);
    let samples = |t: i64| session.tempo.tick_to_samples(t, session.sample_rate);
    let whole = samples(bar * file.bars).max(1);
    let region = file.loop_region.filter(|_| !file.loop_off).map(|(a, b)| (samples(a), samples(b)));
    let (start, end) = lap(region, whole, events);
    let segs = un::segments(events, meta.frames);
    let frames = meta.frames.max(1) as f64;
    let l = Layout { pieces: un::pieces(&segs, start, end), whole: whole as f64, frames, mutes: un::heard_mutes(events), stopped: file.stopped.clone() };
    let Whole { preview: one, lines: line_t, notes: note_t, drums: drum_t, pitches, audio: audio_t } = preview::whole(session, &file);
    let mut p = Preview { lines: Vec::new(), notes: Vec::new(), drums: Vec::new(), audio: Vec::new(), ..one.clone() };
    p.bars = meta.bars.ceil().max(1.0) as u32;
    p.notes = one.notes.iter().zip(&note_t).map(|(n, t)| notes(&l, *t, n)).collect();
    p.audio = one.audio.iter().zip(&audio_t).map(|(s, t)| spans(&l, *t, s)).collect();
    for ((h, t), pitch) in one.drums.iter().zip(&drum_t).zip(&pitches) {
        let plugin = session.tracks.iter().find(|x| x.id.0 == *t).and_then(|x| x.instrument.as_ref()).map(|i| i.plugin.as_str());
        let map = crate::model::drums::map_for(plugin.unwrap_or(crate::model::drums::DRUM_SYNTH));
        p.drums.push(hits(&l, *t, h, pitch, &un::row_mutes(events, *t), |r| map.note(r)));
    }
    for (s, t) in one.lines.iter().zip(&line_t) {
        lines(&l, *t, s, &mut p.lines);
    }
    let played: Vec<(f32, f32)> = segs.iter().map(|s| (l.part(s.from as f64), l.part(s.to as f64))).collect();
    let chords = stretches(events, frames, |e| if let Ev::Chord(c) = e { Some(c.root.map(|_| c.clone())) } else { None });
    let parts = stretches(events, frames, |e| if let Ev::Part { name } = e { Some(name.clone()) } else { None });
    SessionMap {
        picture: p,
        played: !played.is_empty(),
        chords: while_playing(chords, &played),
        parts: while_playing(parts, &played),
        harmony: events.iter().any(|e| matches!(e.ev, Ev::Chord(_) | Ev::Part { .. })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(f: u64, ev: Ev) -> Event {
        Event { f, ev }
    }

    /// A loop of 1000 samples, four passes, track 1 muted from 1500 to 2500, stopped at 3500.
    fn events() -> Vec<Event> {
        vec![
            ev(0, Ev::Start { pos: 0 }),
            ev(0, Ev::Mute { track: 1, on: false }),
            ev(1000, Ev::Pass { n: 2 }),
            ev(1500, Ev::Mute { track: 1, on: true }),
            ev(2000, Ev::Pass { n: 3 }),
            ev(2500, Ev::Mute { track: 1, on: false }),
            ev(3000, Ev::Pass { n: 4 }),
            ev(3500, Ev::Transport { play: false, pos: 500 }),
        ]
    }

    fn layout() -> Layout {
        let e = events();
        Layout { pieces: un::pieces(&un::segments(&e, 4000), 0, 1000), whole: 1000.0, frames: 4000.0, mutes: un::heard_mutes(&e), stopped: vec![9] }
    }

    #[test]
    fn notes_come_round_with_the_passes_and_only_while_heard() {
        let n = Notes { color: [1, 2, 3], notes: vec![[0.0, 0.25, 0.1], [0.4, 0.3, 0.9]], pcs: vec![0, 7] };
        let got = notes(&layout(), 1, &n);
        let at: Vec<(i32, i32, u8)> = got.notes.iter().zip(&got.pcs).map(|(v, pc)| ((v[0] * 4000.0).round() as i32, (v[1] * 4000.0).round() as i32, *pc)).collect();
        // The second of pass 2 is cut by the mute; both of pass 3 start muted; the last ends
        // where the transport stopped.
        assert_eq!(at, [(0, 250, 0), (400, 300, 7), (1000, 250, 0), (1400, 100, 7), (3000, 250, 0), (3400, 100, 7)]);
        assert_eq!(notes(&layout(), 2, &n).notes.len(), 8, "another track was never muted");
        assert!(notes(&layout(), 9, &n).notes.is_empty(), "a stopped track");
    }

    #[test]
    fn a_muted_rows_hits_are_left_out_while_it_is() {
        let h = Hits { color: [0; 3], hits: vec![[0.1, 0.0], [0.6, 1.0]] };
        let rows = [(0, vec![false, false]), (1000, vec![false, true]), (2000, vec![false, false])];
        let got = hits(&layout(), 2, &h, &[36, 38], &rows, |r| [36, 38][r]);
        let at: Vec<i32> = got.hits.iter().map(|v| (v[0] * 4000.0).round() as i32).collect();
        assert_eq!(at, [100, 600, 1100, 2100, 2600, 3100]);
    }

    #[test]
    fn shapes_and_audio_are_cut_where_the_track_is_muted_or_the_loop_ends() {
        let s = Line { color: [0; 3], points: vec![[0.0, 0.0], [1.0, 1.0]], scale: None };
        let mut out = Vec::new();
        lines(&layout(), 1, &s, &mut out);
        let ends: Vec<(i32, i32)> = out.iter().map(|l| ((l.points[0][0] * 4000.0).round() as i32, (l.points[l.points.len() - 1][0] * 4000.0).round() as i32)).collect();
        assert_eq!(ends, [(0, 1000), (1000, 1500), (2500, 3000), (3000, 3500)]);
        assert!((out[1].points[1][1] - 0.5).abs() < 1e-3, "cut half way up");
        let a = spans(&layout(), 1, &Spans { color: [0; 3], spans: vec![[0.0, 1.0]] });
        assert_eq!(a.spans.len(), 4);
    }

    #[test]
    fn a_line_leaving_and_coming_back_is_cut_in_pieces() {
        let pts = [[0.0, 0.0], [0.6, 0.6], [0.2, 0.8], [0.9, 1.0]];
        let got = cut(&pts, 0.1, 0.5);
        assert_eq!(got.len(), 2);
        assert!(got.iter().flatten().all(|p| (0.1 - 1e-6..=0.5 + 1e-6).contains(&p[0])));
        assert!(cut(&pts, 2.0, 3.0).is_empty());
    }

    #[test]
    fn the_loop_is_the_region_or_the_pace_of_the_passes() {
        let e = events();
        assert_eq!(lap(None, 1000, &e), (0, 1000));
        assert_eq!(lap(Some((500, 1500)), 4000, &e), (500, 1500));
        assert_eq!(lap(None, 4000, &e), (0, 1000), "it went round quicker than the whole arrangement");
        assert_eq!(lap(None, 4000, &[]), (0, 4000));
    }

    #[test]
    fn chords_and_parts_hold_until_the_next_and_not_while_stopped() {
        let c = |w: &str| Ev::Chord(Sounded { root: Some(0), tones: vec![0, 4, 7], words: w.into() });
        let e = [ev(0, c("i")), ev(1000, c("i")), ev(2000, c("iv")), ev(3000, Ev::Chord(Sounded::default()))];
        let got = stretches(&e, 4000.0, |e| if let Ev::Chord(c) = e { Some(c.root.map(|_| c.words.clone())) } else { None });
        let said: Vec<(f32, f32, &str)> = got.iter().map(|s| (s.from, s.to, s.what.as_str())).collect();
        assert_eq!(said, [(0.0, 0.5, "i"), (0.5, 0.75, "iv")]);
        let kept = while_playing(got, &[(0.0, 0.25), (0.6, 1.0)]);
        assert_eq!(kept.iter().map(|s| (s.from, s.to)).collect::<Vec<_>>(), [(0.0, 0.25), (0.6, 0.75)]);
    }

    #[test]
    fn the_log_reads_chords_and_parts() {
        let e = un::parse("{\"f\":0,\"k\":\"chord\",\"root\":7,\"tones\":[7,11,2],\"words\":\"V\"}\n{\"f\":5,\"k\":\"part\",\"name\":\"A\"}\n{\"f\":9,\"k\":\"part\",\"name\":null}");
        assert_eq!(e[0].ev, Ev::Chord(Sounded { root: Some(7), tones: vec![7, 11, 2], words: "V".into() }));
        assert_eq!((&e[1].ev, &e[2].ev), (&Ev::Part { name: Some("A".into()) }, &Ev::Part { name: None }));
    }
}
