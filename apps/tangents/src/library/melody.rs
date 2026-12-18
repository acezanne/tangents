//! Search by notes: a port of urtext's matcher (`src/match/` and `scripts/parse/streams.mjs` in
//! the owner's urtext), kept to its numbers and its order of work.
//!
//! **The corpus.** Every part of every file (a track and channel pair) is pulled apart into
//! monophonic voices (a part that is already a line stays one; one with overlaps is split
//! greedily by pitch proximity, at most six); each voice of five notes or more is a stream, and a
//! file of two to five voices gets one more stream of all its notes in time order (lines that
//! pass between voices). Streams lie end to end in one array per field (pitch, onset in 1/192
//! quarter, duration in 1/48 quarter), a pitch of 0 between them as a wall. The same line again
//! (a doubling, a part beside its score, the same file from two sources) is kept once: the
//! library's cleaner source first.
//!
//! **The index.** Every note's next two intervals, each clipped to ±23 semitones, make a key
//! (transposition free, rhythm free); a counting sort lists each key's notes.
//!
//! **A search.** The query is one line (the top note where notes start together). Its 3-note
//! keys vote for diagonals (where the corpus note under the query's first would be), near
//! diagonals pooled; the strongest diagonals, up to a fixed amount of alignment work, are each
//! aligned note by note in the pitch domain (local alignment: a match +1, an octave +.45, a step
//! or two +.15, wrong −.55, a query note skipped −.7, a corpus note skipped −.3) under the one or
//! two transpositions the diagonal itself suggests. A query of seven notes or more also walks
//! the all-voices streams greedily (each next note within seven, a fifth of them may be absent).
//! Each candidate is scored on pitch (exact, near, wrong, missing, extra notes), with rhythm
//! (inter-onset ratios against their median, so tempo free) and a small lift for a line that
//! enters after a rest or opens the movement deciding between equals. The hits are gathered per
//! file (its best place, how many equally good places), and the same passage of the same work
//! from another file folds into the better-ranked one.
//!
//! Deviations from urtext: the files are read by the room's MIDI reader (ticks normalised by it;
//! the same notes); bar numbers are not kept; works are keyed by catalogue number (urtext: BWV);
//! the cleaner source's rank stands for urtext's score/sequence/performance rank; notes played
//! live count as one chord when they start within [`CHORD`] of each other (urtext's roll: 1 ms).

use super::Library;
use super::notes::{self, ppq};
use std::collections::{HashMap, HashSet};

/// Onsets in 1/192 quarter, durations in 1/48 quarter (urtext's corpus).
pub const TICK: i64 = 192;
const DUR: f64 = 48.0;
/// Stream kinds.
pub const VOICE: u8 = 0;
pub const MERGED: u8 = 1;
/// Notes played within this many seconds of each other start together (a chord: its top note).
pub const CHORD: f64 = 0.03;

/// A note of a part (onset and duration in quarters), urtext's `{p, t, d}`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QNote {
    pub p: u8,
    pub t: f64,
    pub d: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stream {
    pub work: u32,
    pub kind: u8,
}

/// The notes of the whole library, and their index.
pub struct Corpus {
    pub p: Vec<u8>,
    pub t: Vec<i32>,
    pub d: Vec<u16>,
    pub starts: Vec<u32>,
    pub streams: Vec<Stream>,
    /// Per work (piece): its fold key (catalogue number) and rank (lower: cleaner source).
    pub works: Vec<(String, u8)>,
    start: Vec<u32>,
    post: Vec<u32>,
}

impl std::fmt::Debug for Corpus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Corpus").field("notes", &self.p.len()).field("streams", &self.starts.len()).finish_non_exhaustive()
    }
}

// ---- voices (urtext's streams.mjs) ----

fn overlap_ratio(notes: &[QNote]) -> f64 {
    let c = notes.windows(2).filter(|w| w[1].t < w[0].t + w[0].d.min(8.0) * 0.6 - 0.02).count();
    c as f64 / notes.len().max(1) as f64
}

fn top_line(notes: &[QNote]) -> Vec<QNote> {
    let mut o: Vec<QNote> = Vec::new();
    for n in notes {
        if o.last().is_some_and(|l| n.t - l.t < 0.02) {
            continue;
        }
        o.push(*n);
    }
    o
}

/// The voice of `v` a note `n` joins (its cost), the voices `used` at this onset excluded.
fn nearest(v: &[Vec<QNote>], used: &[usize], n: &QNote, max: usize) -> (Option<usize>, f64) {
    let (mut best, mut cost) = (None, 1e9);
    for (j, voice) in v.iter().enumerate() {
        if used.contains(&j) {
            continue;
        }
        let Some(l) = voice.last() else { continue };
        let over = l.t + l.d - n.t;
        let tol = (l.d * 0.3).min(0.12);
        if over > tol && v.len() < max {
            continue;
        }
        let gap = (n.t - (l.t + l.d)).max(0.0);
        let c = f64::from(n.p.abs_diff(l.p)) + gap.min(8.0) * 0.7 + if over > tol { 20.0 } else { 0.0 };
        if c < cost {
            (cost, best) = (c, Some(j));
        }
    }
    (best, cost)
}

/// A part as monophonic voices, highest first (urtext's `separate`, at most `max` voices).
pub fn separate(notes_in: &[QNote], max: usize) -> Vec<Vec<QNote>> {
    let mut notes = notes_in.to_vec();
    notes.sort_by(|a, b| a.t.total_cmp(&b.t).then(b.p.cmp(&a.p)));
    if overlap_ratio(&notes) < 0.04 {
        return vec![top_line(&notes)];
    }
    let mut v: Vec<Vec<QNote>> = Vec::new();
    let mut i = 0;
    while i < notes.len() {
        let mut e = i;
        while e < notes.len() && notes[e].t - notes[i].t < 0.02 {
            e += 1;
        }
        let mut used: Vec<usize> = Vec::new();
        for n in &notes[i..e] {
            match nearest(&v, &used, n, max) {
                (Some(b), cost) if cost < 13.0 || v.len() >= max => {
                    v[b].push(*n);
                    used.push(b);
                }
                _ => {
                    v.push(vec![*n]);
                    used.push(v.len() - 1);
                }
            }
        }
        i = e;
    }
    let mean = |a: &Vec<QNote>| a.iter().map(|n| f64::from(n.p)).sum::<f64>() / a.len().max(1) as f64;
    v.sort_by(|a, b| mean(b).total_cmp(&mean(a)));
    v
}

// ---- the corpus and its index (urtext's build-corpus.mjs and corpus.js) ----

const CLIP: i32 = 23;
const BASE: i32 = 47;
const KEYS: usize = (BASE * BASE) as usize;

fn ivl(d: i32) -> i32 {
    d.clamp(-CLIP, CLIP) + CLIP
}

pub fn gram_key(a: i32, b: i32) -> usize {
    (ivl(a) * BASE + ivl(b)) as usize
}

/// urtext's `lineKey`: a line's intervals hashed two ways, with its work's number and length.
fn line_key(notes: &[QNote], work: &str) -> (String, usize, i32, i32) {
    let (mut h, mut g) = (5381i32, 52711i32);
    for w in notes.windows(2) {
        let d = i32::from(w[1].p) - i32::from(w[0].p);
        h = h.wrapping_mul(33) ^ d;
        g = g.wrapping_mul(37).wrapping_add(d);
    }
    (work.to_string(), notes.len(), h, g)
}

/// Builds the corpus as the library's files are added to it (see [`Corpus::from_library`]).
#[derive(Default)]
pub struct Builder {
    c: CorpusParts,
    seen: HashSet<(String, usize, i32, i32)>,
}

#[derive(Default)]
struct CorpusParts {
    p: Vec<u8>,
    t: Vec<i32>,
    d: Vec<u16>,
    starts: Vec<u32>,
    streams: Vec<Stream>,
}

impl Builder {
    fn add_stream(&mut self, notes: &[QNote], work: u32, kind: u8, key: &str) -> bool {
        if notes.len() < 5 {
            return false;
        }
        if kind == VOICE && !self.seen.insert(line_key(notes, key)) {
            return false;
        }
        let c = &mut self.c;
        c.starts.push(c.p.len() as u32);
        c.streams.push(Stream { work, kind });
        for n in notes {
            c.p.push(n.p.max(1));
            c.t.push((n.t * TICK as f64).round() as i32);
            c.d.push((n.d * DUR).round().clamp(0.0, 65535.0) as u16);
        }
        c.p.push(0);
        c.t.push(0);
        c.d.push(0);
        true
    }

    /// Work `work`'s parts (each a list of notes in quarters); `key` its catalogue number.
    pub fn add_work(&mut self, work: u32, parts: &[Vec<QNote>], key: &str) {
        let mut all: Vec<QNote> = Vec::new();
        let mut nv = 0;
        for part in parts.iter().filter(|p| !p.is_empty()) {
            all.extend_from_slice(part);
            for v in separate(part, 6) {
                if self.add_stream(&v, work, VOICE, key) {
                    nv += 1;
                }
            }
        }
        if nv > 1 && nv <= 5 {
            all.sort_by(|a, b| a.t.total_cmp(&b.t).then(b.p.cmp(&a.p)));
            self.add_stream(&all, work, MERGED, key);
        }
    }

    pub fn finish(self, works: Vec<(String, u8)>) -> Corpus {
        let c = self.c;
        let (start, post) = build_index(&c.p);
        Corpus { p: c.p, t: c.t, d: c.d, starts: c.starts, streams: c.streams, works, start, post }
    }
}

/// The 3-note interval index: a counting sort over the corpus.
fn build_index(p: &[u8]) -> (Vec<u32>, Vec<u32>) {
    let key_at = |i: usize| {
        let (a, b, c) = (p[i], p[i + 1], p[i + 2]);
        (a != 0 && b != 0 && c != 0).then(|| gram_key(i32::from(b) - i32::from(a), i32::from(c) - i32::from(b)))
    };
    let n = p.len();
    let mut start = vec![0u32; KEYS + 1];
    for i in 0..n.saturating_sub(2) {
        if let Some(k) = key_at(i) {
            start[k + 1] += 1;
        }
    }
    for i in 0..KEYS {
        start[i + 1] += start[i];
    }
    let mut fill = start.clone();
    let mut post = vec![0u32; start[KEYS] as usize];
    for i in 0..n.saturating_sub(2) {
        if let Some(k) = key_at(i) {
            post[fill[k] as usize] = i as u32;
            fill[k] += 1;
        }
    }
    (start, post)
}

/// A file's parts as urtext's reader has them: notes per (track, channel), in quarters.
pub fn parts_of(read: &notes::Read) -> Vec<Vec<QNote>> {
    let q = ppq() as f64;
    let mut parts: Vec<Vec<QNote>> = vec![Vec::new(); usize::from(read.parts)];
    for n in &read.notes {
        if let Some(p) = parts.get_mut(usize::from(n.part)) {
            p.push(QNote { p: n.pitch, t: n.tick as f64 / q, d: n.len as f64 / q });
        }
    }
    parts
}

/// A catalogue number as a fold key ("bwv 846", "op 2 no 1").
pub fn fold_key(catalogue: Option<&str>) -> String {
    super::text::norm(catalogue.unwrap_or(""))
}

impl Corpus {
    /// Every file of the library, the cleaner sources first (their lines kept where the same
    /// line comes again).
    pub fn from_library(lib: &Library) -> Corpus {
        let mut order: Vec<usize> = (0..lib.pieces.len()).collect();
        order.sort_by_key(|k| (lib.pieces[*k].priority, *k));
        let mut b = Builder::default();
        for k in order {
            let p = &lib.pieces[k];
            let Some(read) = lib.path(k).and_then(|f| std::fs::read(f).ok()).and_then(|bytes| notes::read(&bytes).ok()) else { continue };
            b.add_work(k as u32, &parts_of(&read), &fold_key(p.catalogue.as_deref()));
        }
        let works = lib.pieces.iter().map(|p| (fold_key(p.catalogue.as_deref()), p.priority)).collect();
        b.finish(works)
    }

    pub fn len(&self) -> usize {
        self.p.len()
    }

    pub fn is_empty(&self) -> bool {
        self.p.is_empty()
    }

    /// The stream holding corpus note `pos`.
    pub fn stream_of(&self, pos: usize) -> usize {
        self.starts.partition_point(|s| (*s as usize) <= pos).saturating_sub(1)
    }

    /// Corpus note `pos`'s onset in the reader's ticks.
    pub fn tick_of(&self, pos: usize) -> i64 {
        i64::from(self.t.get(pos).copied().unwrap_or(0)) * ppq() / TICK
    }

    fn pitch(&self, j: i64) -> i32 {
        usize::try_from(j).ok().and_then(|j| self.p.get(j)).map_or(0, |p| i32::from(*p))
    }
}

// ---- alignment (urtext's align.js) ----

const MATCH: f32 = 1.0;
const OCTAVE: f32 = 0.45;
const NEAR: f32 = 0.15;
const WRONG: f32 = -0.55;
const SKIP_QUERY: f32 = -0.7;
const SKIP_CORPUS: f32 = -0.3;
const MAXM: usize = 128;
const W: usize = 256;

fn sub(q: i32, c: i32) -> f32 {
    match (q - c).abs() {
        0 => MATCH,
        12 | 24 => OCTAVE,
        d if d <= 2 => NEAR,
        _ => WRONG,
    }
}

/// A query note and the corpus note it is paired with (None: not in the corpus).
pub type Pair = (usize, Option<usize>);

/// Local alignment of `q` (already transposed onto the corpus) against corpus notes
/// `from..to`: every query note placed, corpus notes on either side free.
fn align_window(q: &[i32], c: &Corpus, from: usize, to: usize) -> (f32, Vec<Pair>) {
    let m = q.len().min(MAXM);
    let n = to.saturating_sub(from).min(W);
    let st = m + 1;
    let mut h = vec![0f32; st * (n + 1)];
    let mut tb = vec![0u8; st * (n + 1)];
    for i in 1..=m {
        h[i] = h[i - 1] + SKIP_QUERY;
        tb[i] = 2;
    }
    for j in 1..=n {
        let cp = i32::from(c.p[from + j - 1]);
        let (o, r) = ((j - 1) * st, j * st);
        for i in 1..=m {
            let diag = if cp != 0 { h[o + i - 1] + sub(q[i - 1], cp) } else { -1e9 };
            let up = h[r + i - 1] + SKIP_QUERY;
            let left = h[o + i] + if i == m { 0.0 } else { SKIP_CORPUS };
            let (mut v, mut t) = (diag, 1u8);
            if up > v {
                (v, t) = (up, 2);
            }
            if left > v {
                (v, t) = (left, 3);
            }
            h[r + i] = v;
            tb[r + i] = t;
        }
    }
    let (mut best, mut best_j) = (-1e9f32, 0);
    for j in 0..=n {
        if h[j * st + m] > best {
            (best, best_j) = (h[j * st + m], j);
        }
    }
    let mut pairs = Vec::new();
    let (mut i, mut j) = (m, best_j);
    while i > 0 {
        let t = if j > 0 { tb[j * st + i] } else { 2 };
        match t {
            1 => {
                pairs.push((i - 1, Some(from + j - 1)));
                i -= 1;
                j -= 1;
            }
            2 => {
                pairs.push((i - 1, None));
                i -= 1;
            }
            _ => j -= 1,
        }
    }
    pairs.reverse();
    (best, pairs)
}

/// How well the rhythm agrees over the matched notes (1: the same up to tempo), and the tempo
/// ratio: inter-onset ratios, the median taken out.
fn rhythm_agreement(pairs: &[Pair], qt: &[f64], c: &Corpus) -> (f64, f64) {
    let mut r = Vec::new();
    let mut prev: Option<(usize, usize)> = None;
    for &(i, j) in pairs {
        let Some(j) = j else { continue };
        if let Some((pi, pj)) = prev {
            let a = qt[i] - qt[pi];
            let b = f64::from(c.t[j] - c.t[pj]) / TICK as f64;
            if a > 0.0 && b > 0.0 {
                r.push((b / a).log2());
            }
        }
        prev = Some((i, j));
    }
    if r.is_empty() {
        return (0.0, 1.0);
    }
    let mut s = r.clone();
    s.sort_by(f64::total_cmp);
    let med = s[s.len() >> 1];
    let agree = r
        .iter()
        .map(|x| {
            let d = (x - med).abs();
            if d < 0.09 {
                1.0
            } else if d < 0.3 {
                0.5
            } else {
                0.0
            }
        })
        .sum::<f64>()
        / r.len() as f64;
    (agree, 2f64.powf(med))
}

// ---- search (urtext's search.js) ----

/// A note of the query: its pitch and onset (any unit: rhythm is compared as ratios).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QueryNote {
    pub p: u8,
    pub t: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// The alignment work allowed (cells).
    pub cells: f64,
    pub results: usize,
    pub retro: bool,
    pub invert: bool,
    /// Onsets this close make a chord (urtext: 1e-3).
    pub chord: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options { cells: 1.5e6, results: 25, retro: false, invert: false, chord: 1e-3 }
    }
}

/// A place found.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// The piece (its index in the library).
    pub work: usize,
    pub stream: usize,
    pub first: usize,
    pub last: usize,
    /// The transposition onto the corpus (semitones).
    pub t: i32,
    pub pairs: Vec<Pair>,
    pub exact: usize,
    pub near: usize,
    pub wrong: usize,
    pub miss: usize,
    pub extra: usize,
    pub pitch: f64,
    pub rhythm: f64,
    pub tempo: f64,
    pub score: f64,
    pub hop: bool,
    pub merged: bool,
    pub form: &'static str,
    pub occurrences: usize,
    /// Other works the same passage folded in from.
    pub also: Vec<usize>,
}

/// The query as one line: the top note where notes start together.
pub fn melodise(notes: &[QueryNote], chord: f64) -> Vec<QueryNote> {
    let mut s = notes.to_vec();
    s.sort_by(|a, b| a.t.total_cmp(&b.t).then(b.p.cmp(&a.p)));
    let mut out: Vec<QueryNote> = Vec::new();
    for n in s {
        if out.last().is_some_and(|l| (n.t - l.t).abs() < chord) {
            continue;
        }
        out.push(n);
    }
    out
}

/// The strongest diagonals the query's keys vote for, up to `cap`.
fn diagonal_votes(c: &Corpus, q: &[i32], cap: usize) -> Vec<i64> {
    let m = q.len();
    let n = c.len();
    let mut votes = vec![0u8; n + 4 * 256];
    let mut touched: Vec<usize> = Vec::new();
    const TOUCH_MAX: usize = 1 << 22;
    for i in 0..m.saturating_sub(2) {
        let k = gram_key(q[i + 1] - q[i], q[i + 2] - q[i + 1]);
        for &pos in &c.post[c.start[k] as usize..c.start[k + 1] as usize] {
            let Some(d) = (pos as usize + 256).checked_sub(i) else { continue };
            if votes[d] == 0 && touched.len() < TOUCH_MAX {
                touched.push(d);
            }
            votes[d] = votes[d].saturating_add(1);
        }
    }
    let v_at = |d: usize, votes: &[u8]| {
        let at = |x: Option<usize>| x.and_then(|x| votes.get(x)).map_or(0, |v| usize::from(*v >> 1));
        usize::from(votes[d]) + at(d.checked_sub(1)) + at(Some(d + 1)) + at(d.checked_sub(2)) + at(Some(d + 2))
    };
    let mut counts = vec![0usize; m + 3];
    for &d in &touched {
        counts[v_at(d, &votes).min(m + 2)] += 1;
    }
    let (mut need, mut acc) = (m + 2, 0usize);
    while need > 1 && acc + counts[need] < cap {
        acc += counts[need];
        need -= 1;
    }
    let room = cap.saturating_sub(acc);
    let stride = if counts[need] > room { counts[need] as f64 / room.max(1) as f64 } else { 1.0 };
    let mut tick = 0f64;
    let mut cand = Vec::new();
    for &d in &touched {
        let v = v_at(d, &votes).min(m + 2);
        if v > need {
            cand.push(d as i64 - 256);
        } else if v == need {
            if tick % stride < 1.0 {
                cand.push(d as i64 - 256);
            }
            tick += 1.0;
        }
    }
    cand
}

/// A candidate before scoring: its pairs and transposition.
struct Cand {
    pairs: Vec<Pair>,
    t: i32,
}

fn eval_diagonal(c: &Corpus, q: &[i32], pos: i64, seen: &mut HashSet<i64>) -> Option<Cand> {
    let m = q.len();
    let from = (pos - 3).max(0) as usize;
    let to = (pos + m as i64 + 6).clamp(0, c.len() as i64) as usize;
    // The transpositions the diagonal suggests, in order of their first appearance.
    let mut tally: Vec<(i32, usize)> = Vec::new();
    for (i, qi) in q.iter().enumerate() {
        let cp = c.pitch(pos + i as i64);
        if cp == 0 {
            continue;
        }
        let t = cp - qi;
        match tally.iter_mut().find(|x| x.0 == t) {
            Some(x) => x.1 += 1,
            None => tally.push((t, 1)),
        }
    }
    tally.sort_by_key(|x| std::cmp::Reverse(x.1));
    let mut best: Option<(f32, Cand)> = None;
    for &(t, _) in tally.iter().take(2) {
        if !seen.insert(pos * 256 + i64::from(t) + 128) {
            continue;
        }
        let shifted: Vec<i32> = q.iter().map(|x| x + t).collect();
        let (score, pairs) = align_window(&shifted, c, from, to);
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, Cand { pairs, t }));
        }
    }
    best.map(|b| b.1)
}

const REACH: usize = 7;

/// Lines that pass between voices: a greedy walk through the all-voices streams.
fn hop_candidates(c: &Corpus, q: &[i32], cap: usize) -> Vec<Cand> {
    let m = q.len();
    let max_miss = m / 5;
    let need = m - max_miss;
    let mut out: Vec<(usize, Cand)> = Vec::new();
    for s in 0..c.starts.len() {
        if c.streams[s].kind != MERGED {
            continue;
        }
        let a = c.starts[s] as usize;
        let b = c.starts.get(s + 1).map_or(c.len(), |x| *x as usize) - 1;
        for anchor in 0..2 {
            for j in a..b {
                if let Some(h) = hop_from(c, q, j, b, anchor, max_miss)
                    && h.0 >= need
                {
                    out.push(h);
                }
            }
        }
    }
    out.sort_by_key(|x| std::cmp::Reverse(x.0));
    out.into_iter().take(cap).map(|x| x.1).collect()
}

/// The walk from corpus note `j` as the query's note `anchor` (0 or 1): notes found, the pairs.
fn hop_from(c: &Corpus, q: &[i32], j: usize, b: usize, anchor: usize, max_miss: usize) -> Option<(usize, Cand)> {
    let find = |from: usize, want: i32| {
        let end = (from + REACH + 1).min(b);
        (from + 1..end).find(|&x| i32::from(c.p[x]) == want)
    };
    let t = i32::from(c.p[j]) - q[anchor];
    let k = find(j, q[anchor + 1] + t)?;
    let (mut pos, mut got, mut miss) = (k, 2, anchor);
    let mut pairs: Vec<Pair> = if anchor == 1 { vec![(0, None), (1, Some(j)), (2, Some(k))] } else { vec![(0, Some(j)), (1, Some(k))] };
    for (i, qi) in q.iter().enumerate().skip(anchor + 2) {
        match find(pos, qi + t) {
            Some(x) => {
                pos = x;
                got += 1;
                pairs.push((i, Some(x)));
            }
            None => {
                miss += 1;
                if miss > max_miss {
                    return None;
                }
                pairs.push((i, None));
            }
        }
    }
    (miss <= max_miss).then_some((got, Cand { pairs, t }))
}

fn score(c: &Corpus, h: Cand, q: &[i32], qt: &[f64], uniform: bool, hop: bool) -> Option<Hit> {
    let m = q.len();
    let (mut exact, mut near, mut wrong) = (0, 0, 0);
    let (mut first, mut last) = (None, 0);
    for &(i, j) in &h.pairs {
        let Some(j) = j else { continue };
        first.get_or_insert(j);
        last = j;
        let d = i32::from(c.p[j]) - h.t - q[i];
        if d == 0 {
            exact += 1;
        } else if d.abs() <= 2 || d % 12 == 0 {
            near += 1;
        } else {
            wrong += 1;
        }
    }
    let first = first?;
    if exact < m.min(3) {
        return None;
    }
    let miss = m - exact - near - wrong;
    let extra = (last - first + 1).saturating_sub(exact + near + wrong);
    let pitch = ((exact as f64 + near as f64 * 0.35 - wrong as f64 * 0.25 - miss as f64 * 0.35 - extra as f64 * if hop { 0.01 } else { 0.15 })
        / m as f64)
        .max(0.0);
    if pitch < 0.3 {
        return None;
    }
    let (agree, tempo) = rhythm_agreement(&h.pairs, qt, c);
    let f = first as i64;
    let prev_end = if c.pitch(f - 1) != 0 { i64::from(c.t[first - 1]) + i64::from(c.d[first - 1]) * (TICK / 48) } else { -1 };
    let opening = if c.pitch(f - 1) == 0 || c.pitch(f - 2) == 0 || c.pitch(f - 3) == 0 { 1.0 } else { 0.0 };
    let rest = if prev_end < i64::from(c.t[first]) - TICK / 8 { 1.0 } else { 0.0 };
    let w = if uniform { 0.04 } else { 0.2 };
    let total = pitch * (0.96 - w) + agree * w + rest * 0.015 + opening * 0.03 - if hop { 0.05 } else { 0.0 };
    let stream = c.stream_of(first);
    let s = c.streams[stream];
    Some(Hit {
        work: s.work as usize,
        stream,
        first,
        last,
        t: h.t,
        pairs: h.pairs,
        exact,
        near,
        wrong,
        miss,
        extra,
        pitch,
        rhythm: agree,
        tempo,
        score: total,
        hop,
        merged: s.kind == MERGED,
        form: "",
        occurrences: 1,
        also: Vec::new(),
    })
}

/// The query's forms: as played, and (when asked) inverted and backwards.
fn variants(line: &[QueryNote], o: &Options) -> Vec<(Vec<i32>, Vec<f64>, &'static str)> {
    let mut v = vec![(line.iter().map(|n| i32::from(n.p)).collect(), line.iter().map(|n| n.t).collect(), "")];
    if o.invert {
        let p0 = i32::from(line[0].p);
        v.push((line.iter().map(|n| 2 * p0 - i32::from(n.p)).collect(), line.iter().map(|n| n.t).collect(), "inverted"));
    }
    if o.retro {
        let end = line.iter().map(|n| n.t).fold(f64::MIN, f64::max);
        v.push((line.iter().rev().map(|n| i32::from(n.p)).collect(), line.iter().rev().map(|n| end - n.t).collect(), "retrograde"));
    }
    v
}

/// The places in `c` that match the notes `notes`, best first (none under three notes).
pub fn search(c: &Corpus, notes: &[QueryNote], o: &Options) -> Vec<Hit> {
    let line = melodise(notes, o.chord);
    if line.len() < 3 || c.is_empty() {
        return Vec::new();
    }
    let mut raw = Vec::new();
    for (q, qt, form) in variants(&line, o) {
        let m = q.len();
        let cap = (o.cells / (m * (m + 9)) as f64).min(40000.0).round() as usize;
        let iois: Vec<f64> = qt.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        let uniform = iois.iter().all(|x| (x - iois[0]).abs() < 1e-3);
        let mut seen = HashSet::new();
        for pos in diagonal_votes(c, &q, cap) {
            if let Some(h) = eval_diagonal(c, &q, pos, &mut seen).and_then(|h| score(c, h, &q, &qt, uniform, false)) {
                raw.push(Hit { form, ..h });
            }
        }
        if m >= 7 {
            for h in hop_candidates(c, &q, 400) {
                if let Some(h) = score(c, h, &q, &qt, uniform, true) {
                    raw.push(Hit { form, ..h });
                }
            }
        }
    }
    gather(c, raw, o.results)
}

/// One line per file (its best place, how many equally good places it has), then the same
/// passage of the same work from another file folded into the better-ranked one.
fn gather(c: &Corpus, mut raw: Vec<Hit>, want: usize) -> Vec<Hit> {
    raw.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.first.cmp(&b.first)));
    let mut order: Vec<usize> = Vec::new();
    let mut by: HashMap<usize, (Hit, HashSet<i64>)> = HashMap::new();
    for h in raw {
        let spot = (f64::from(c.t[h.first]) / (TICK / 4) as f64).round() as i64;
        match by.get_mut(&h.work) {
            Some((best, spots)) => {
                if h.pitch >= best.pitch - 0.001 && (h.score - best.score).abs() < 0.12 {
                    spots.insert(spot);
                }
            }
            None => {
                order.push(h.work);
                by.insert(h.work, (h, HashSet::from([spot])));
            }
        }
    }
    let mut lines: Vec<Hit> = order
        .into_iter()
        .filter_map(|w| by.remove(&w))
        .map(|(mut h, spots)| {
            h.occurrences = spots.len();
            h.score += (0.01 * (h.occurrences as f64).log2()).min(0.04) - if h.merged { 0.02 } else { 0.0 };
            h
        })
        .collect();
    let rank = |w: usize| c.works.get(w).map_or(u8::MAX, |x| x.1);
    lines.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.occurrences.cmp(&a.occurrences)).then(rank(a.work).cmp(&rank(b.work))));
    fold(c, lines, want)
}

fn fold(c: &Corpus, lines: Vec<Hit>, want: usize) -> Vec<Hit> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<Hit> = Vec::new();
    for h in lines {
        let mut key = c.works.get(h.work).map_or(String::new(), |w| w.0.clone()) + ":";
        let mut j = h.first.saturating_sub(3);
        while j < h.last + 3 && j + 1 < c.len() {
            let (a, b) = (c.p[j], c.p[j + 1]);
            if a != 0 && b != 0 {
                key += &format!("{},", i32::from(b) - i32::from(a));
            } else {
                key += "x,";
            }
            j += 1;
        }
        if let Some(&f) = seen.get(&key) {
            let kept = &mut out[f];
            if !kept.also.contains(&h.work) {
                kept.also.push(h.work);
            }
            let r = |w: usize| c.works.get(w).map_or(u8::MAX, |x| x.1);
            if r(h.work) < r(kept.work) {
                let mut also = std::mem::take(&mut kept.also);
                also.retain(|w| *w != h.work);
                also.push(kept.work);
                *kept = Hit { also, ..h };
            }
            continue;
        }
        seen.insert(key, out.len());
        out.push(h);
        if out.len() >= want * 4 {
            break;
        }
    }
    out.truncate(want);
    out
}
