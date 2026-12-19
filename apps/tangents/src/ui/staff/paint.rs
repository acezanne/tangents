//! Drawing a laid-out system: staff lines, brace, clefs, key and time signatures, bar lines,
//! and each voice's events (noteheads, accidentals, ledger lines, dots, stems, flags, beams,
//! rests, triplet marks); ties last, across bars and systems.

use super::{BarPlace, SP, System, bottom, glyphs};
use crate::notation::{Bar, Clef, Event, Key, Score, Value, Voice};
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Frame, LineCap, Path, Stroke};
use iced::{Color, Font, Pixels, Point};
use std::collections::HashMap;

/// The glyph size: one em is four spaces.
const SIZE: f32 = SP * 4.0;
const STEM_W: f32 = 1.1;
const STEM_LEN: f32 = SP * 3.5;
const BEAM_T: f32 = SP * 0.5;
const BEAM_GAP: f32 = SP * 0.75;

/// The inks.
struct Ink {
    line: Color,
    bar: Color,
    glyph: Color,
    tie: Color,
    /// The halo's strength (dark: a faint glow; light: hardly any).
    halo: f32,
}

fn ink() -> Ink {
    let dark = theme::is_dark();
    Ink {
        line: theme::ink(if dark { 92 } else { 120 }),
        bar: theme::ink(if dark { 140 } else { 170 }),
        glyph: fade(theme::text(), 0.95),
        tie: theme::text_dim(),
        halo: if dark { 1.0 } else { 0.35 },
    }
}

/// A line of interface text.
pub(super) fn caption(f: &mut Frame, at: Point, text: &str, color: Color) {
    f.fill_text(canvas::Text { content: text.to_string(), position: at, color, size: Pixels(13.0), font: Font::DEFAULT, ..canvas::Text::default() });
}

/// "f major (from the file)", "e♭ minor (estimated)".
pub(super) fn key_name(k: Key) -> String {
    const MAJOR: [&str; 15] = ["c♭", "g♭", "d♭", "a♭", "e♭", "b♭", "f", "c", "g", "d", "a", "e", "b", "f♯", "c♯"];
    const MINOR: [&str; 15] = ["a♭", "e♭", "b♭", "f", "c", "g", "d", "a", "e", "b", "f♯", "c♯", "g♯", "d♯", "a♯"];
    let i = usize::try_from(i32::from(k.fifths.clamp(-7, 7)) + 7).unwrap_or(7);
    let (name, mode) = if k.minor { (MINOR[i], "minor") } else { (MAJOR[i], "major") };
    format!("{name} {mode} ({})", if k.guessed { "estimated" } else { "from the file" })
}

fn hline(f: &mut Frame, x0: f32, x1: f32, y: f32, w: f32, c: Color) {
    f.stroke(&Path::line(Point::new(x0, y), Point::new(x1, y)), Stroke::default().with_color(c).with_width(w));
}

fn vline(f: &mut Frame, x: f32, y0: f32, y1: f32, w: f32, c: Color) {
    f.stroke(&Path::line(Point::new(x, y0), Point::new(x, y1)), Stroke::default().with_color(c).with_width(w));
}

/// A glyph at `size`, origin at (`x`, `y`), with a faint halo.
fn glyph_sized(f: &mut Frame, c: char, x: f32, y: f32, size: f32, color: Color) {
    let Some(p) = glyphs::path(c, size, Point::new(x, y)) else {
        return;
    };
    let halo = ink().halo;
    f.stroke(&p, Stroke::default().with_color(fade(color, 0.10 * halo)).with_width(2.2));
    f.fill(&p, color);
}

fn glyph(f: &mut Frame, c: char, x: f32, y: f32, color: Color) {
    glyph_sized(f, c, x, y, SIZE, color);
}

/// A staff position's y (0: the bottom line, one a step).
fn y_at(bottom: f32, pos: i32) -> f32 {
    bottom - pos as f32 * SP / 2.0
}

/// The diatonic number of a clef's bottom line.
fn base(clef: Clef) -> i32 {
    match clef {
        Clef::Treble => 30,
        Clef::Bass => 18,
    }
}

/// A tie's end: a note that starts or ends one, where it is drawn.
#[derive(Debug, Clone, Copy)]
pub(super) struct TiePoint {
    sys: usize,
    staff: usize,
    midi: u8,
    x_left: f32,
    x_right: f32,
    y: f32,
    up: bool,
    starts: bool,
    ends: bool,
}

/// One system; the tie ends it holds.
pub(super) fn system(f: &mut Frame, score: &Score, sys: &System, index: usize, final_bar: bool) -> Vec<TiePoint> {
    let ink = ink();
    let top = sys.top;
    let (b0, b1) = (bottom(top, 0), bottom(top, 1));
    for s in 0..2 {
        for l in 0..5 {
            let y = bottom(top, s) - l as f32 * SP;
            hline(f, sys.left, sys.right, y, 3.0, fade(ink.line, 0.12 * ink.halo));
            hline(f, sys.left, sys.right, y, 0.9, ink.line);
        }
    }
    vline(f, sys.left, top, b1, 1.0, ink.bar);
    // The brace: one em spans the system's height.
    let h = b1 - top;
    let bx = sys.left - SP * 0.5 - glyphs::bounds(glyphs::BRACE, h)[2];
    glyph_sized(f, glyphs::BRACE, bx, b1, h, ink.glyph);
    header(f, score, sys, &ink);
    if let Some(first) = sys.bars.first().and_then(|p| score.bars.get(p.index)) {
        caption(f, Point::new(sys.left - SP * 0.4, top - SP * 3.2), &first.number.to_string(), theme::text_faint());
    }
    let mut ties = Vec::new();
    for (k, place) in sys.bars.iter().enumerate() {
        let Some(bar) = score.bars.get(place.index) else { continue };
        let last = final_bar && k + 1 == sys.bars.len();
        if last {
            vline(f, place.x1 - SP * 0.9, top, b1, 1.0, ink.bar);
            vline(f, place.x1 - SP * 0.25, top, b1, SP * 0.5, ink.glyph);
        } else {
            vline(f, place.x1, top, b1, 1.0, ink.bar);
        }
        for (s, b) in [b0, b1].into_iter().enumerate() {
            ties.extend(staff_bar(f, bar, place, s, b, index));
        }
    }
    ties
}

/// Clefs, key signature, time signature.
fn header(f: &mut Frame, score: &Score, sys: &System, ink: &Ink) {
    let h = sys.header;
    let (b0, b1) = (bottom(sys.top, 0), bottom(sys.top, 1));
    glyph(f, glyphs::G_CLEF, h.clef_x, y_at(b0, 2), ink.glyph);
    glyph(f, glyphs::F_CLEF, h.clef_x, y_at(b1, 6), ink.glyph);
    const SHARPS: [i32; 7] = [8, 5, 9, 6, 3, 7, 4];
    const FLATS: [i32; 7] = [4, 7, 3, 6, 2, 5, 1];
    let k = score.key.fifths;
    let (sign, places) = if k >= 0 { (glyphs::SHARP, SHARPS) } else { (glyphs::FLAT, FLATS) };
    let step = glyphs::width(sign, SIZE).max(SP * 0.9) + SP * 0.15;
    for (i, pos) in places.iter().take(k.unsigned_abs() as usize).enumerate() {
        let x = h.key_x + i as f32 * step;
        glyph(f, sign, x, y_at(b0, *pos), ink.glyph);
        glyph(f, sign, x, y_at(b1, *pos - 2), ink.glyph);
    }
    let (Some(tx), Some(bar)) = (h.time_x, sys.bars.first().and_then(|p| score.bars.get(p.index))) else {
        return;
    };
    for b in [b0, b1] {
        time_number(f, u32::from(bar.meter.num), tx + SP * 1.1, y_at(b, 6), ink.glyph);
        time_number(f, u32::from(bar.meter.den), tx + SP * 1.1, y_at(b, 2), ink.glyph);
    }
}

/// A time signature's number centred on `cx`, its digits' centre line at `y`.
fn time_number(f: &mut Frame, n: u32, cx: f32, y: f32, color: Color) {
    let digits: Vec<char> = n.to_string().chars().filter_map(|d| char::from_u32(glyphs::TIME_0 + d.to_digit(10).unwrap_or(0))).collect();
    let w: f32 = digits.iter().map(|d| glyphs::width(*d, SIZE)).sum();
    let mut x = cx - w / 2.0;
    for d in digits {
        let left = glyphs::bounds(d, SIZE)[0];
        glyph(f, d, x - left, y, color);
        x += glyphs::width(d, SIZE);
    }
}

/// One event's place: its notehead column, stem direction, positions.
#[derive(Debug, Clone, Copy)]
struct Geo {
    x: f32,
    w: f32,
    up: bool,
    lo: i32,
    hi: i32,
    /// Where the stem ends (y).
    end: f32,
}

impl Geo {
    fn stem_x(&self) -> f32 {
        if self.up { self.x + self.w - STEM_W / 2.0 } else { self.x + STEM_W / 2.0 }
    }
}

fn head(v: Value) -> char {
    match v {
        Value::Whole => glyphs::HEAD_WHOLE,
        Value::Half => glyphs::HEAD_HALF,
        _ => glyphs::HEAD_BLACK,
    }
}

/// A staff's part of a bar.
fn staff_bar(f: &mut Frame, bar: &Bar, place: &BarPlace, s: usize, bottom: f32, sys: usize) -> Vec<TiePoint> {
    let Some(staff) = bar.staves.get(s) else {
        return Vec::new();
    };
    let base = base(staff.clef);
    let mut ties = Vec::new();
    for voice in &staff.voices {
        let geos = geometry(voice, place, base, bottom);
        beams(f, voice, &geos);
        for (i, (ev, g)) in voice.events.iter().zip(&geos).enumerate() {
            if ev.is_rest() {
                rest(f, ev, place, bottom);
                continue;
            }
            let beamed = voice.beams.iter().any(|b| b.contains(&i));
            chord(f, ev, g, base, bottom, beamed);
            for n in &ev.notes {
                let pos = n.pitch.diatonic() - base;
                let (x_left, x_right) = (g.x, g.x + g.w);
                ties.push(TiePoint {
                    sys,
                    staff: s,
                    midi: n.midi,
                    x_left,
                    x_right,
                    y: y_at(bottom, pos),
                    up: g.up,
                    starts: n.tie,
                    ends: n.continued,
                });
            }
        }
        triplets(f, voice, &geos, bottom);
    }
    ties
}

/// Each event's place, stem directions by beam group, beamed stems' ends on their beam.
fn geometry(voice: &Voice, place: &BarPlace, base: i32, bottom: f32) -> Vec<Geo> {
    let w = glyphs::width(glyphs::HEAD_BLACK, SIZE).max(SP * 1.1);
    let mut geos: Vec<Geo> = voice
        .events
        .iter()
        .map(|e| {
            let pos: Vec<i32> = e.notes.iter().map(|n| n.pitch.diatonic() - base).collect();
            let (lo, hi) = (pos.iter().copied().min().unwrap_or(4), pos.iter().copied().max().unwrap_or(4));
            let wide = if e.dur.value == Value::Whole { glyphs::width(glyphs::HEAD_WHOLE, SIZE).max(w) } else { w };
            Geo { x: place.x_of(e.at), w: wide, up: 4 - lo > hi - 4, lo, hi, end: 0.0 }
        })
        .collect();
    for group in &voice.beams {
        let lo = group.iter().map(|&i| geos[i].lo).min().unwrap_or(4);
        let hi = group.iter().map(|&i| geos[i].hi).max().unwrap_or(4);
        for &i in group {
            geos[i].up = 4 - lo > hi - 4;
        }
    }
    for (g, e) in geos.iter_mut().zip(&voice.events) {
        let extra = f32::from(e.dur.value.beams().saturating_sub(1)) * SP * 0.6;
        let mid = y_at(bottom, 4);
        g.end = if g.up { (y_at(bottom, g.hi) - STEM_LEN - extra).min(mid) } else { (y_at(bottom, g.lo) + STEM_LEN + extra).max(mid) };
    }
    for group in &voice.beams {
        beam_line(&mut geos, group, voice);
    }
    geos
}

/// Puts a beam group's stem ends on one straight beam: its slope from the outer stems' natural
/// ends, at most a space over the group, moved so no stem gets shorter.
fn beam_line(geos: &mut [Geo], group: &[usize], voice: &Voice) {
    let (Some(&a), Some(&b)) = (group.first(), group.last()) else { return };
    let levels = group.iter().map(|&i| voice.events[i].dur.value.beams()).max().unwrap_or(1);
    let up = geos[a].up;
    let shift = f32::from(levels.saturating_sub(1)) * BEAM_GAP * if up { -1.0 } else { 1.0 };
    let (xa, xb) = (geos[a].stem_x(), geos[b].stem_x());
    let dx = (xb - xa).max(1.0);
    let slope = ((geos[b].end - geos[a].end) / dx).clamp(-SP / dx, SP / dx);
    let offsets = group.iter().map(|&i| geos[i].end + shift - slope * (geos[i].stem_x() - xa));
    let y0 = if up { offsets.fold(f32::MAX, f32::min) } else { offsets.fold(f32::MIN, f32::max) };
    for &i in group {
        geos[i].end = y0 + slope * (geos[i].stem_x() - xa);
    }
}

/// Draws the beams of a voice.
fn beams(f: &mut Frame, voice: &Voice, geos: &[Geo]) {
    let color = ink().glyph;
    for group in &voice.beams {
        let up = geos[group[0]].up;
        let toward = if up { 1.0 } else { -1.0 };
        let level = |i: usize| voice.events[i].dur.value.beams();
        let max = group.iter().map(|&i| level(i)).max().unwrap_or(1);
        for l in 0..max {
            let off = l as f32 * BEAM_GAP * toward;
            for (k, &i) in group.iter().enumerate() {
                if level(i) <= l {
                    continue;
                }
                let next = group.get(k + 1).copied().filter(|&j| level(j) > l);
                let prev = k.checked_sub(1).map(|p| group[p]).filter(|&j| level(j) > l);
                let (x0, x1) = match (prev, next) {
                    (_, Some(j)) => (geos[i].stem_x(), geos[j].stem_x()),
                    (Some(_), None) => continue,
                    (None, None) if k == 0 => (geos[i].stem_x(), geos[i].stem_x() + SP * 1.1),
                    (None, None) => (geos[i].stem_x() - SP * 1.1, geos[i].stem_x()),
                };
                let y = |x: f32| {
                    let (a, b) = (geos[group[0]], geos[group[group.len() - 1]]);
                    let dx = (b.stem_x() - a.stem_x()).max(1.0);
                    a.end + (b.end - a.end) * (x - a.stem_x()) / dx + off
                };
                let (xa, xb) = (x0 - STEM_W / 2.0, x1 + STEM_W / 2.0);
                let p = Path::new(|p| {
                    p.move_to(Point::new(xa, y(x0)));
                    p.line_to(Point::new(xb, y(x1)));
                    p.line_to(Point::new(xb, y(x1) + BEAM_T * toward));
                    p.line_to(Point::new(xa, y(x0) + BEAM_T * toward));
                    p.close();
                });
                f.fill(&p, color);
            }
        }
    }
}

/// A "3" over (or under) each triplet group.
fn triplets(f: &mut Frame, voice: &Voice, geos: &[Geo], bottom: f32) {
    let color = ink().tie;
    for group in &voice.triplets {
        let notes: Vec<&Geo> = group.iter().filter(|&&i| !voice.events[i].is_rest()).map(|&i| &geos[i]).collect();
        let Some(first) = notes.first() else { continue };
        let up = first.up;
        let cx =
            (group.iter().map(|&i| geos[i].x).fold(f32::MAX, f32::min) + group.iter().map(|&i| geos[i].x + geos[i].w).fold(f32::MIN, f32::max)) / 2.0;
        let size = SIZE * 0.8;
        let w = glyphs::width(glyphs::TUPLET_3, size);
        let y = if up {
            notes.iter().map(|g| g.end).fold(f32::MAX, f32::min).min(y_at(bottom, 10)) - SP * 0.8
        } else {
            notes.iter().map(|g| g.end).fold(f32::MIN, f32::max).max(y_at(bottom, -2)) + SP * 1.6
        };
        glyph_sized(f, glyphs::TUPLET_3, cx - w / 2.0, y, size, color);
    }
}

/// A chord: ledger lines, noteheads (seconds side by side), accidentals, dots, stem, flag.
fn chord(f: &mut Frame, ev: &Event, g: &Geo, base: i32, bottom: f32, beamed: bool) {
    let ink = ink();
    let mut pos: Vec<i32> = ev.notes.iter().map(|n| n.pitch.diatonic() - base).collect();
    pos.sort_unstable();
    // Seconds: every other note of a cluster on the far side of the stem.
    let mut shifted = vec![false; pos.len()];
    let order: Vec<usize> = if g.up { (0..pos.len()).collect() } else { (0..pos.len()).rev().collect() };
    for k in 1..order.len() {
        let (i, j) = (order[k], order[k - 1]);
        shifted[i] = (pos[i] - pos[j]).abs() == 1 && !shifted[j];
    }
    let side = if g.up { g.w - STEM_W } else { -(g.w - STEM_W) };
    for (k, &p) in pos.iter().enumerate() {
        let x = g.x + if shifted[k] { side } else { 0.0 };
        ledgers(f, x, g.w, p, bottom, ink.line);
        glyph(f, head(ev.dur.value), x, y_at(bottom, p), ink.glyph);
    }
    accidentals(f, ev, g, base, bottom);
    dots(f, ev, g, &pos, bottom, shifted.iter().any(|s| *s) && g.up);
    if ev.dur.value == Value::Whole {
        return;
    }
    let from = if g.up { y_at(bottom, g.lo) - SP * 0.15 } else { y_at(bottom, g.hi) + SP * 0.15 };
    let sx = g.stem_x();
    f.stroke(
        &Path::line(Point::new(sx, from), Point::new(sx, g.end)),
        Stroke::default().with_color(ink.glyph).with_width(STEM_W).with_line_cap(LineCap::Butt),
    );
    let beams = ev.dur.value.beams();
    if !beamed && beams > 0 {
        let flags = if g.up { glyphs::FLAGS_UP } else { glyphs::FLAGS_DOWN };
        glyph(f, flags[usize::from(beams - 1).min(2)], sx - STEM_W / 2.0, g.end, ink.glyph);
    }
}

fn ledgers(f: &mut Frame, x: f32, w: f32, p: i32, bottom: f32, color: Color) {
    let lines: Vec<i32> = if p <= -2 { (p..=-2).filter(|l| l % 2 == 0).collect() } else { (10..=p).filter(|l| l % 2 == 0).collect() };
    for l in lines {
        hline(f, x - SP * 0.4, x + w + SP * 0.4, y_at(bottom, l), 1.1, color);
    }
}

/// Accidentals left of the chord, in columns so close ones do not collide.
fn accidentals(f: &mut Frame, ev: &Event, g: &Geo, base: i32, bottom: f32) {
    let color = ink().glyph;
    let mut notes: Vec<(i32, i8)> = ev.notes.iter().filter_map(|n| n.accidental.map(|a| (n.pitch.diatonic() - base, a))).collect();
    notes.sort_by_key(|n| -n.0);
    let mut placed: Vec<(usize, i32)> = Vec::new();
    for (p, a) in notes {
        let c = match a {
            -2 => glyphs::DOUBLE_FLAT,
            -1 => glyphs::FLAT,
            0 => glyphs::NATURAL,
            1 => glyphs::SHARP,
            _ => glyphs::DOUBLE_SHARP,
        };
        let col = (0..4).find(|c| !placed.iter().any(|(pc, pp)| pc == c && (pp - p).abs() < 6)).unwrap_or(3);
        placed.push((col, p));
        let b = glyphs::bounds(c, SIZE);
        let x = g.x - SP * 0.25 - col as f32 * SP * 1.1 - b[2];
        glyph(f, c, x, y_at(bottom, p), color);
    }
}

/// Augmentation dots, each in the space of its note (a note on a line: the space above).
fn dots(f: &mut Frame, ev: &Event, g: &Geo, pos: &[i32], bottom: f32, wide: bool) {
    let color = ink().glyph;
    let x0 = g.x + g.w * if wide { 2.0 } else { 1.0 } + SP * 0.35;
    for &p in pos {
        let p = if p % 2 == 0 { p + 1 } else { p };
        for d in 0..ev.dur.dots {
            glyph(f, glyphs::DOT, x0 + f32::from(d) * SP * 0.5, y_at(bottom, p), color);
        }
    }
}

fn rest(f: &mut Frame, ev: &Event, place: &BarPlace, bottom: f32) {
    let color = ink().glyph;
    let i = match ev.dur.value {
        Value::Whole => 0,
        Value::Half => 1,
        Value::Quarter => 2,
        Value::Eighth => 3,
        Value::Sixteenth => 4,
        Value::ThirtySecond => 5,
    };
    let c = glyphs::RESTS[i];
    let y = y_at(bottom, if ev.dur.value == Value::Whole { 6 } else { 4 });
    let x = if ev.bar_rest { (place.x0 + place.x1) / 2.0 - glyphs::width(c, SIZE) / 2.0 } else { place.x_of(ev.at) };
    glyph(f, c, x, y, color);
    for d in 0..ev.dur.dots {
        glyph(f, glyphs::DOT, x + glyphs::width(c, SIZE) + SP * (0.35 + 0.5 * f32::from(d)), y_at(bottom, 5), color);
    }
}

/// Every tie: from a note that starts one to the next note of its staff and pitch that ends
/// one; across a system break, a half tie at each side.
pub(super) fn ties(f: &mut Frame, points: &[TiePoint], systems: &[System]) {
    let color = ink().tie;
    let mut open: HashMap<(usize, u8), TiePoint> = HashMap::new();
    for p in points {
        if p.ends
            && let Some(a) = open.remove(&(p.staff, p.midi))
        {
            if a.sys == p.sys {
                arc(f, a.x_right + SP * 0.15, p.x_left - SP * 0.15, a.y, a.up, color);
            } else {
                let right = systems.get(a.sys).map_or(a.x_right + SP * 3.0, |s| s.right);
                arc(f, a.x_right + SP * 0.15, right - SP * 0.3, a.y, a.up, color);
                arc(f, p.x_left - SP * 3.0, p.x_left - SP * 0.15, p.y, p.up, color);
            }
        }
        if p.starts {
            open.insert((p.staff, p.midi), *p);
        }
    }
}

/// A tie from `x0` to `x1` beside notes at `y`: under them for stems up, over for stems down; a
/// thin crescent.
fn arc(f: &mut Frame, x0: f32, x1: f32, y: f32, up: bool, color: Color) {
    if x1 <= x0 {
        return;
    }
    let side = if up { 1.0 } else { -1.0 };
    let y = y + side * SP * 0.6;
    let depth = side * (SP * 0.5 + (x1 - x0) * 0.04).min(SP * 1.3);
    let (a, b) = (Point::new(x0, y), Point::new(x1, y));
    let c = |k: f32, d: f32| Point::new(x0 + (x1 - x0) * k, y + d);
    let p = Path::new(|p| {
        p.move_to(a);
        p.bezier_curve_to(c(0.25, depth), c(0.75, depth), b);
        p.bezier_curve_to(c(0.75, depth * 0.72), c(0.25, depth * 0.72), a);
        p.close();
    });
    f.fill(&p, color);
}
