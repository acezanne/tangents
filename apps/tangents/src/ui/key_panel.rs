//! The key panel's drawing (see `app::key_panel`): the scale on a five-line staff with a treble
//! clef, its tablature on a fretted instrument (the instrument switch stacked on its right), and
//! a keyboard with the scale's keys lit in their note colours, the root stronger. All thin vector
//! lines: the clef, the accidentals and the note heads are paths drawn here, no glyphs. The note
//! playing in a preview lights up on all three.
//!
//! Wide (from [`WIDE`]), the staff and the tab sit side by side over the keyboard; narrower they
//! stack: staff, tab, keyboard. The drawing is as tall as its parts need at its width.
//!
//! **The keyboard** ([`keyboard`], shared with the chord panel) has a real piano's proportions:
//! white keys [`KEY_RATIO`] times as long as they are wide, black keys [`BLACK_W`] of a white
//! key's width and [`BLACK_L`] of its length, set where a real keyboard sets them (c♯ and d♯ off
//! centre in the c–e group, f♯ g♯ a♯ in the f–b group; see [`black_centre`]). As many octaves
//! show as the width holds at about the key width asked for ([`keys_for`]), the notes that must
//! show always among them. The white keys are white-ish in both modes.

pub use crate::model::spelling::Part;
use crate::model::spelling::{Spelled, TabInstrument};
use crate::ui::note_colour;
use crate::ui::theme::{self, fade};
use iced::alignment::Vertical;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, Text, path::arc::Elliptical};
use iced::widget::text::Alignment;
use iced::{Color, Element, Length, Pixels, Point, Radians, Rectangle, Renderer, Size, Theme, Vector, mouse};

/// From this width on, staff and tab side by side.
pub const WIDE: f32 = 440.0;
/// The stacked instrument switch: its width, a row's height.
pub const SWITCH_W: f32 = 54.0;
pub const SWITCH_ROW: f32 = 16.0;
/// The keyboard's white keys about this wide (the width sets how many octaves show).
pub const KEY_WHITE: f32 = 12.5;

pub struct Sheet {
    pub notes: Vec<Spelled>,
    pub tab: Vec<(usize, u8)>,
    pub inst: TabInstrument,
    /// The note sounding in a preview (its place in `notes`).
    pub lit: Option<usize>,
    pub root: u8,
    /// The scale's pitch classes.
    pub pcs: [bool; 12],
    /// Only the keyboard, the staff or the tab (none: all three).
    pub one: Option<Part>,
}

/// What the drawing says: an instrument picked in the tab's switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetInput {
    Tab(TabInstrument),
}

/// The drawing `w` wide (as tall as its layout needs, see [`boxes`]).
pub fn view<'a>(s: Sheet, w: f32) -> Element<'a, SheetInput> {
    let h = boxes(w, s.span(), s.one).size.height;
    canvas::Canvas::new(s).width(Length::Fill).height(h).into()
}

/// The parts' boxes at a width: staff, tab (strings), its switch, keyboard.
#[derive(Clone, Copy, Debug)]
pub struct Boxes {
    pub staff: Rectangle,
    pub tab: Rectangle,
    pub switch: Rectangle,
    pub keys_at: Point,
    pub keys: Keys,
    /// The staff's line spacing.
    pub sp: f32,
    /// The tab's string spacing.
    pub string_gap: f32,
    /// The strings' labels' size.
    pub label: f32,
    /// The whole drawing.
    pub size: Size,
}

/// The layout `w` wide for notes from `span.0` to `span.1` (MIDI); with `one` part, that one
/// alone at the top (the others are not drawn, their boxes empty), the drawing as tall whichever
/// it is.
pub fn boxes(w: f32, span: (u8, u8), one: Option<Part>) -> Boxes {
    let keys = keys_for(w, span.0, span.1, KEY_WHITE);
    let switch_h = 4.0 * SWITCH_ROW;
    let (staff, tab, switch, top, sp, string_gap, label) = if let Some(part) = one {
        let switch = Rectangle::new(Point::new(w - SWITCH_W, 0.0), Size::new(SWITCH_W, switch_h));
        let tab = Rectangle::new(Point::ORIGIN, Size::new((w - SWITCH_W - 10.0).max(40.0), switch_h));
        let staff = Rectangle::new(Point::ORIGIN, Size::new(w, switch_h));
        let none = Rectangle::new(Point::ORIGIN, Size::ZERO);
        let (staff, tab, switch) = match part {
            Part::Keyboard => (none, none, none),
            Part::Staff => (staff, none, none),
            Part::Tab => (none, tab, switch),
        };
        (staff, tab, switch, 0.0, 7.0, 10.0, 8.5)
    } else if w >= WIDE {
        let sw = (w * 0.5).floor();
        let row = 76.0;
        let tab = Rectangle::new(Point::new(sw + 18.0, 0.0), Size::new(w - sw - 18.0 - SWITCH_W - 10.0, row));
        let switch = Rectangle::new(Point::new(w - SWITCH_W, (row - switch_h) / 2.0), Size::new(SWITCH_W, switch_h));
        (Rectangle::new(Point::ORIGIN, Size::new(sw, row)), tab, switch, row + 10.0, 8.0, 10.0, theme::CAPTION)
    } else {
        let staff = Rectangle::new(Point::ORIGIN, Size::new(w, 50.0));
        let row = switch_h;
        let tab = Rectangle::new(Point::new(0.0, 54.0), Size::new((w - SWITCH_W - 10.0).max(40.0), row));
        let switch = Rectangle::new(Point::new(w - SWITCH_W, 54.0), Size::new(SWITCH_W, switch_h));
        (staff, tab, switch, 54.0 + row + 10.0, 6.0, 9.0, 8.5)
    };
    let keys_at = Point::new(((w - keys.width()) / 2.0).floor(), top);
    let size = Size::new(w, (top + keys.height() + 1.0).max(if one.is_some() { switch_h } else { 0.0 }));
    Boxes { staff, tab, switch, keys_at, keys, sp, string_gap, label, size }
}

/// The stacked switch's rows in its box: one per instrument, top to bottom.
pub fn switch_rows(r: Rectangle) -> Vec<(TabInstrument, Rectangle)> {
    TabInstrument::ALL
        .into_iter()
        .enumerate()
        .map(|(i, t)| (t, Rectangle::new(Point::new(r.x, r.y + i as f32 * SWITCH_ROW), Size::new(r.width, SWITCH_ROW))))
        .collect()
}

/// The switch stacked in box `r`, `on` chosen: its name bright with an accent tick before it,
/// the others faint. The same control in both panels.
pub fn switch(f: &mut Frame, r: Rectangle, on: TabInstrument) {
    for (t, b) in switch_rows(r) {
        let chosen = t == on;
        let ink = if chosen { theme::text() } else { theme::text_faint() };
        let y = b.y + b.height / 2.0;
        text(f, t.name(), Point::new(b.x + 9.0, y), theme::CAPTION, ink, Alignment::Left);
        if chosen {
            let x = b.x + 2.5;
            f.stroke(&Path::line(Point::new(x, y - 4.5), Point::new(x, y + 4.5)), hair(1.5, fade(theme::accent(), 0.95)));
        }
    }
}

pub fn text(f: &mut Frame, s: &str, at: Point, size: f32, color: Color, align: Alignment) {
    f.fill_text(Text {
        content: s.to_string(),
        position: at,
        color,
        size: Pixels(theme::sz(size)),
        font: theme::body(),
        shaping: theme::shaping(),
        align_x: align,
        align_y: Vertical::Center,
        ..Text::default()
    });
}

pub fn hair(width: f32, color: Color) -> Stroke<'static> {
    Stroke::default().with_width(width).with_color(color)
}

impl Sheet {
    fn colour(&self, midi: u8) -> Color {
        note_colour::of(i32::from(midi))
    }

    /// The lowest and highest notes (the keyboard shows them).
    pub fn span(&self) -> (u8, u8) {
        (self.notes.first().map_or(60, |n| n.midi), self.notes.last().map_or(72, |n| n.midi))
    }

    /// The notes' x positions in a box from `x0` to `x1`, after `lead` points.
    fn xs(&self, x0: f32, x1: f32, lead: f32, most: f32) -> Vec<f32> {
        let n = self.notes.len().max(2);
        let dx = ((x1 - x0 - lead - 8.0) / (n - 1) as f32).min(most);
        (0..self.notes.len()).map(|i| x0 + lead + i as f32 * dx).collect()
    }

    fn staff(&self, f: &mut Frame, b: Rectangle, sp: f32) {
        let bottom = staff_lines(f, b, sp);
        let xs = self.xs(b.x, b.x + b.width, sp * 5.2, sp * 4.4);
        for (i, (n, x)) in self.notes.iter().zip(&xs).enumerate() {
            let y = y_at(bottom, n.step, sp);
            let lit = self.lit == Some(i);
            let c = self.colour(n.midi);
            ledgers(f, *x, n.step, bottom, sp);
            accidental(f, Point::new(*x - sp * 1.55, y), n.acc, sp, fade(c, 0.9));
            head(f, Point::new(*x, y), sp, c, i == 0 || i + 1 == self.notes.len(), lit);
        }
    }

    fn tab(&self, f: &mut Frame, b: Rectangle, gap: f32, label: f32) {
        let strings = self.inst.strings();
        let n = strings.len();
        // The strings centred in the box; the top line is the first string (the last listed).
        let first_y = b.y + (b.height - (n.max(1) - 1) as f32 * gap) / 2.0;
        let y_of = |i: usize| first_y + (n - 1 - i) as f32 * gap;
        let lx = b.x + 14.0;
        let x1 = b.x + b.width;
        let xs = self.xs(lx, x1, 14.0, 30.0);
        let lines = theme::line_strong();
        for (i, s) in strings.iter().enumerate() {
            let y = y_of(i).round() + 0.5;
            // The banjo's short string starts a fifth of the way along, a peg there.
            let start = if s.nut > 0 { lx + (x1 - lx) * 0.1 } else { lx };
            text(f, s.label, Point::new(b.x + 3.0, y), label, theme::text_faint(), Alignment::Center);
            if s.nut > 0 {
                // Dotted up to where the short string begins, its peg there.
                let mut x = lx;
                while x < start - 4.0 {
                    f.fill(&Path::circle(Point::new(x, y), 0.6), theme::text_faint());
                    x += 4.0;
                }
                f.stroke(&Path::circle(Point::new(start, y), 2.0), hair(1.0, theme::text_dim()));
            }
            // The string, broken where a fret number sits on it.
            let mut at = if s.nut > 0 { start + 2.0 } else { lx };
            for (k, (si, fret)) in self.tab.iter().enumerate() {
                if *si != i {
                    continue;
                }
                let x = xs.get(k).copied().unwrap_or(x1);
                let half = if *fret >= 10 { 7.0 } else { 4.5 };
                if x - half > at {
                    f.stroke(&Path::line(Point::new(at, y), Point::new(x - half, y)), hair(1.0, lines));
                }
                at = x + half;
            }
            if x1 > at {
                f.stroke(&Path::line(Point::new(at, y), Point::new(x1, y)), hair(1.0, lines));
            }
        }
        // The tab's bar at its start.
        let (ya, yb) = (y_of(n - 1), y_of(0));
        f.stroke(&Path::line(Point::new(lx, ya), Point::new(lx, yb)), hair(1.0, lines));
        for (k, ((si, fret), x)) in self.tab.iter().zip(&xs).enumerate() {
            let y = y_of(*si);
            let c = self.notes.get(k).map_or_else(theme::text, |n| self.colour(n.midi));
            if self.lit == Some(k) {
                f.fill(&Path::circle(Point::new(*x, y), gap * 0.75), fade(c, 0.28 * theme::glow() + 0.12));
            }
            text(f, &fret.to_string(), Point::new(*x, y), theme::CAPTION + 0.5, c, Alignment::Center);
        }
    }

    fn keys(&self, f: &mut Frame, at: Point, k: &Keys) {
        let lit = self.lit.and_then(|i| self.notes.get(i)).map(|n| n.midi);
        keyboard(f, at, k, &|p| self.pcs[usize::from(p % 12)], self.root, &|p| lit == Some(p));
    }
}

// ---- the keyboard ------------------------------------------------------------------------------

/// A white key's length over its width (a real one: about 150 by 23.5 mm).
pub const KEY_RATIO: f32 = 6.0;
/// A black key's width and length, of a white key's.
pub const BLACK_W: f32 = 0.58;
pub const BLACK_L: f32 = 0.64;

/// A white key's place among the white keys from MIDI 0 (a black key: the white under it).
pub fn white_index(p: u8) -> i32 {
    const AT: [i32; 12] = [0, 0, 1, 1, 2, 3, 3, 4, 4, 5, 5, 6];
    i32::from(p / 12) * 7 + AT[usize::from(p % 12)]
}

/// A black key's centre, in white key widths from its octave's c, as on a real keyboard: the
/// c–e group's three white keys shared by five equal keys (c♯ at 0.9, d♯ at 2.1), the f–b
/// group's four by seven (f♯ at 3 6/7, g♯ at 5, a♯ at 6 1/7). None for a white key.
pub fn black_centre(pc: u8) -> Option<f32> {
    match pc % 12 {
        1 => Some(0.9),
        3 => Some(2.1),
        6 => Some(3.0 + 6.0 / 7.0),
        8 => Some(5.0),
        10 => Some(3.0 + 22.0 / 7.0),
        _ => None,
    }
}

/// A keyboard: from `from` to `to` (white keys at both ends), its white keys `white` wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keys {
    pub from: u8,
    pub to: u8,
    pub white: f32,
    /// The white keys' length where it is not their width's (a low panel's).
    pub tall: Option<f32>,
}

impl Keys {
    pub fn whites(&self) -> usize {
        (white_index(self.to) - white_index(self.from) + 1).max(0) as usize
    }

    pub fn width(&self) -> f32 {
        self.whites() as f32 * self.white
    }

    pub fn height(&self) -> f32 {
        self.tall.unwrap_or_else(|| (self.white * KEY_RATIO).round())
    }

    /// Its keys' boxes with its top left at `at`: the white keys left to right, then the black
    /// ones (each between two of its white keys).
    pub fn rects(&self, at: Point) -> Vec<(u8, Rectangle)> {
        let (ww, h) = (self.white, self.height());
        let first = white_index(self.from);
        let mut out: Vec<(u8, Rectangle)> = (self.from..=self.to)
            .filter(|p| !is_black(*p))
            .map(|p| (p, Rectangle::new(Point::new(at.x + (white_index(p) - first) as f32 * ww, at.y), Size::new(ww, h))))
            .collect();
        for p in (self.from..=self.to).filter(|p| is_black(*p) && *p > self.from && *p < self.to) {
            let c = black_centre(p).unwrap_or(0.0);
            let octave_c = white_index(p - p % 12);
            let cx = at.x + ((octave_c - first) as f32 + c) * ww;
            let bw = (ww * BLACK_W).round().max(2.0);
            out.push((p, Rectangle::new(Point::new(cx - bw / 2.0, at.y), Size::new(bw, (h * BLACK_L).round()))));
        }
        out
    }
}

/// The white key a note sits on or just under (`up`: just over).
fn white_at(p: u8, up: bool) -> u8 {
    if !is_black(p) {
        p
    } else if up {
        p + 1
    } else {
        p - 1
    }
}

/// The keyboard for a box `width` wide that must show `lo` to `hi`: at least an octave and the
/// notes, then as many keys as fit at about `target` points a white key (the notes kept in the
/// middle), each white key as wide as divides the width.
pub fn keys_for(width: f32, lo: u8, hi: u8, target: f32) -> Keys {
    let (lo, hi) = (lo.clamp(21, 108), hi.clamp(21, 108).max(lo.clamp(21, 108)));
    let (mut from, mut to) = (white_at(lo, false), white_at(hi, true));
    let count = |a: u8, b: u8| (white_index(b) - white_index(a) + 1) as usize;
    let next = |p: u8| if p >= 108 { p } else { white_at(p + 1, true) };
    let prev = |p: u8| if p <= 21 { p } else { white_at(p - 1, false) };
    // At least an octave (eight white keys: c to c).
    while count(from, to) < 8 && to < 108 {
        to = next(to);
    }
    let need = count(from, to);
    let fit = (width / target.max(1.0)).floor() as usize;
    let mut extra = fit.saturating_sub(need);
    // The extra keys shared below and above (so the notes sit in the middle).
    let mut below = true;
    while extra > 0 {
        let (a, b) = if below { (prev(from), to) } else { (from, next(to)) };
        if (a, b) == (from, to) {
            if prev(from) == from && next(to) == to {
                break;
            }
        } else {
            (from, to) = (a, b);
            extra -= 1;
        }
        below = !below;
    }
    let n = count(from, to).max(1);
    Keys { from, to, white: (width / n as f32).floor().max(1.0), tall: None }
}

/// Keyboard `k` with its top left at `at`: the keys `inside` in their note colours (a white key a
/// pale wash of its colour with a solid band of it along its foot; a black key filled with it),
/// the root's (`root`, a pitch class) stronger (a taller band and a dot); the keys `lit` (a
/// preview's note sounding) filled. Shared by the key and chord panels.
pub fn keyboard(f: &mut Frame, at: Point, k: &Keys, inside: &dyn Fn(u8) -> bool, root: u8, lit: &dyn Fn(u8) -> bool) {
    let dark = theme::is_dark();
    let ww = k.white;
    for (p, r) in k.rects(at) {
        let c = note_colour::of(i32::from(p));
        let (on, is_root, sounding) = (inside(p), p % 12 == root % 12, lit(p));
        if is_black(p) {
            let shape = Path::rounded_rectangle(r.position(), r.size(), 1.5.into());
            f.fill(&shape, theme::key_black());
            if on || sounding {
                let inset = Rectangle::new(Point::new(r.x + 1.0, r.y + 1.0), Size::new(r.width - 2.0, r.height - 2.0));
                let fill = Path::rounded_rectangle(inset.position(), inset.size(), 1.0.into());
                let a = if sounding { 1.0 } else if is_root { 0.95 } else { 0.72 };
                f.fill(&fill, theme::over(fade(c, a), theme::key_black()));
                if is_root {
                    let d = Point::new(r.x + r.width / 2.0, r.y + r.height - r.width * 0.55);
                    f.fill(&Path::circle(d, (r.width * 0.2).max(1.4)), theme::key_white());
                }
            }
            f.stroke(&shape, hair(0.8, fade(theme::key_black_edge(), if dark { 1.0 } else { 0.0 })));
            continue;
        }
        let key = Rectangle::new(Point::new(r.x + 0.5, r.y), Size::new(r.width - 1.0, r.height));
        let shape = Path::rounded_rectangle(key.position(), key.size(), 1.5.into());
        f.fill(&shape, theme::key_white());
        if on || sounding {
            let wash = if sounding { 0.8 } else if is_root { 0.26 } else { 0.12 };
            f.fill(&shape, fade(c, wash));
            // The band along its foot: the note's colour, solid.
            let bh = (key.height * if is_root { 0.2 } else { 0.12 }).max(3.0).round();
            let band = Rectangle::new(Point::new(key.x + 1.5, key.y + key.height - bh - 1.5), Size::new(key.width - 3.0, bh));
            f.fill(&Path::rounded_rectangle(band.position(), band.size(), 1.0.into()), c);
            if is_root {
                let d = Point::new(key.x + key.width / 2.0, band.y - (ww * 0.42).max(3.0));
                f.fill(&Path::circle(d, (ww * 0.2).max(1.6)), c);
            }
        }
        f.stroke(&shape, hair(if dark { 1.0 } else { 0.8 }, theme::key_white_edge()));
    }
}

/// A five-line staff across box `b` (line spacing `sp`) with its treble clef; the bottom line's
/// y (e4's).
pub fn staff_lines(f: &mut Frame, b: Rectangle, sp: f32) -> f32 {
    let top = b.y + b.height / 2.0 - 2.0 * sp + if b.height > 60.0 { 1.0 } else { -1.0 };
    let bottom = top + 4.0 * sp;
    let lines = theme::line_strong();
    for i in 0..5 {
        let y = (top + i as f32 * sp).round() + 0.5;
        f.stroke(&Path::line(Point::new(b.x, y), Point::new(b.x + b.width, y)), hair(1.0, lines));
    }
    clef(f, Point::new(b.x + sp * 1.5, y_at(bottom, 32, sp)), sp, theme::text_dim());
    bottom
}

/// The y of staff step `step` (middle c is 28; e4, the bottom line, 30).
pub fn y_at(bottom: f32, step: i32, sp: f32) -> f32 {
    bottom - (step - 30) as f32 * sp / 2.0
}

/// The ledger lines a note at `step` needs, centred on `x`: below e4, above f5.
pub fn ledgers(f: &mut Frame, x: f32, step: i32, bottom: f32, sp: f32) {
    let lines = theme::line_strong();
    let mut one = |s: i32| {
        let ly = y_at(bottom, s, sp).round() + 0.5;
        f.stroke(&Path::line(Point::new(x - sp * 1.1, ly), Point::new(x + sp * 1.1, ly)), hair(1.0, lines));
    };
    let mut s = 28;
    while s >= step {
        one(s);
        s -= 2;
    }
    let mut s = 40;
    while s <= step {
        one(s);
        s += 2;
    }
}

pub fn is_black(p: u8) -> bool {
    matches!(p % 12, 1 | 3 | 6 | 8 | 10)
}

/// A whole note's head at `c` (a tilted oval): stroked in its colour, lightly filled; the root's
/// fuller; the one sounding filled with a halo.
pub fn head(f: &mut Frame, c: Point, sp: f32, ink: Color, root: bool, lit: bool) {
    let oval = Path::new(|b| {
        b.ellipse(Elliptical {
            center: c,
            radii: Vector::new(sp * 0.68, sp * 0.46),
            rotation: Radians(-0.35),
            start_angle: Radians(0.0),
            end_angle: Radians(std::f32::consts::TAU),
        });
    });
    if lit {
        f.fill(&Path::circle(c, sp * 1.35), fade(ink, 0.22 * theme::glow() + 0.1));
        f.fill(&oval, ink);
    } else {
        f.fill(&oval, fade(ink, if root { 0.55 } else { 0.22 }));
    }
    f.stroke(&oval, hair(1.2, ink));
}

/// Sharps (`acc` > 0) or flats (< 0) ending at `at` (right edge, centred on the note's line).
pub fn accidental(f: &mut Frame, at: Point, acc: i8, sp: f32, ink: Color) {
    let n = acc.unsigned_abs();
    for k in 0..n {
        let x = at.x - k as f32 * sp * 1.0;
        if acc > 0 {
            sharp(f, Point::new(x, at.y), sp, ink);
        } else {
            flat(f, Point::new(x, at.y), sp, ink);
        }
    }
}

fn sharp(f: &mut Frame, c: Point, sp: f32, ink: Color) {
    let (h, w) = (sp * 1.25, sp * 0.42);
    let s = hair(1.0, ink);
    for dx in [-w * 0.5, w * 0.5] {
        f.stroke(&Path::line(Point::new(c.x + dx, c.y - h + 0.6 * (dx.signum())), Point::new(c.x + dx, c.y + h + 0.6 * dx.signum())), s);
    }
    for dy in [-sp * 0.38, sp * 0.38] {
        f.stroke(&Path::line(Point::new(c.x - w * 1.3, c.y + dy + 1.0), Point::new(c.x + w * 1.3, c.y + dy - 1.0)), hair(1.6, ink));
    }
}

fn flat(f: &mut Frame, c: Point, sp: f32, ink: Color) {
    let x = c.x - sp * 0.3;
    let p = Path::new(|b| {
        b.move_to(Point::new(x, c.y - sp * 1.6));
        b.line_to(Point::new(x, c.y + sp * 0.5));
        b.bezier_curve_to(Point::new(x + sp * 0.9, c.y), Point::new(x + sp * 0.85, c.y - sp * 0.75), Point::new(x, c.y - sp * 0.15));
    });
    f.stroke(&p, hair(1.1, ink));
}

/// A treble clef, its curl around the g line at `g`, `sp` the line spacing: one continuous
/// stroke, from the curl's centre out round the g, up through the top loop, down past the
/// staff to a hook with a dot.
pub fn clef(f: &mut Frame, g: Point, sp: f32, ink: Color) {
    let p = |x: f32, y: f32| Point::new(g.x + x * sp, g.y + y * sp);
    let path = Path::new(|b| {
        b.move_to(p(0.12, 0.28));
        b.bezier_curve_to(p(-0.45, 0.2), p(-0.42, -0.72), p(0.22, -0.82));
        b.bezier_curve_to(p(1.05, -0.92), p(1.25, 0.55), p(0.3, 0.86));
        b.bezier_curve_to(p(-0.75, 1.15), p(-1.35, 0.05), p(-0.78, -0.92));
        b.bezier_curve_to(p(-0.25, -1.85), p(0.95, -2.6), p(0.82, -3.55));
        b.bezier_curve_to(p(0.75, -4.4), p(0.12, -4.45), p(0.0, -3.85));
        b.bezier_curve_to(p(-0.12, -3.2), p(0.35, -0.5), p(0.5, 2.0));
        b.bezier_curve_to(p(0.6, 2.75), p(-0.25, 2.95), p(-0.38, 2.35));
    });
    f.stroke(&path, Stroke::default().with_width(1.3).with_color(ink).with_line_cap(canvas::LineCap::Round));
    f.fill(&Path::circle(p(-0.22, 2.32), sp * 0.24), ink);
}

impl canvas::Program<SheetInput> for Sheet {
    type State = ();

    fn update(&self, _: &mut (), event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<SheetInput>> {
        let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event else { return None };
        let at = cursor.position_in(bounds)?;
        let b = boxes(bounds.width, self.span(), self.one);
        switch_rows(b.switch).into_iter().find(|(_, r)| r.contains(at)).map(|(t, _)| Action::publish(SheetInput::Tab(t)).and_capture())
    }

    fn draw(&self, _: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let b = boxes(bounds.width, self.span(), self.one);
        let shown = |p: Part| self.one.is_none_or(|one| one == p);
        if shown(Part::Staff) {
            self.staff(&mut f, b.staff, b.sp);
        }
        if shown(Part::Tab) {
            self.tab(&mut f, b.tab, b.string_gap, b.label);
            switch(&mut f, b.switch, self.inst);
        }
        if shown(Part::Keyboard) {
            self.keys(&mut f, b.keys_at, &b.keys);
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, _: &(), bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let Some(at) = cursor.position_in(bounds) else { return mouse::Interaction::default() };
        let b = boxes(bounds.width, self.span(), self.one);
        if switch_rows(b.switch).iter().any(|(_, r)| r.contains(at)) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

#[cfg(test)]
mod tests;
