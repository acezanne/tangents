//! The chord panel's info drawing (see `app::chord_panel`): the chord's tones stacked on a staff
//! as one chord (seconds' heads side by side, accidentals in columns so none collide), a chord
//! diagram on the fretted instrument of the key panel's switch (stacked on its right, as the key
//! panel's), and a keyboard with the chord's keys lit in their note colours, the root stronger.
//! The staff, the switch and the keyboard are the key panel's own pieces (`ui::key_panel`).
//!
//! One composition: the staff and the diagram side by side, the keyboard under them spanning
//! its width. Narrower than [`LEAST_W`] the staff runs across the top and the diagram sits under
//! it. Compact (a short window) the keyboard's keys are smaller, so it is less tall. Over the
//! staff there is room for the chord's name and its notes (the panel writes them there). Given
//! less height than it takes, the keyboard's keys are shorter ([`KEYS_LEAST`]).

use crate::model::fretboard::{Diagram, Shape, pitch_at};
use crate::model::spelling::{Spelled, TabInstrument};
use crate::ui::key_panel::{self as kp, Keys, SWITCH_W, SheetInput, accidental, hair, head, ledgers, staff_lines, switch_rows, text, y_at};
use crate::ui::note_colour;
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path};
use iced::widget::text::Alignment;
use iced::{Element, Point, Rectangle, Renderer, Size, Theme, mouse};

/// The composition's widest (the keyboard under it spans it).
pub const MOST_W: f32 = 330.0;
/// Its least side by side, and stacked.
pub const LEAST_W: f32 = 214.0;
pub const LEAST_STACKED_W: f32 = 120.0;
/// The keyboard's white keys about this wide, and compact.
const KEY_WHITE: f32 = 14.0;
const KEY_WHITE_COMPACT: f32 = 10.5;
/// The keyboard's least height.
const KEYS_LEAST: f32 = 30.0;
/// The lines over the staff: the chord's name, its notes.
pub const NAME_H: f32 = 18.0;
pub const NOTES_H: f32 = 14.0;

pub struct ChordSheet {
    /// The voiced tones as written (ascending).
    pub notes: Vec<Spelled>,
    /// The root's pitch class.
    pub root: u8,
    pub inst: TabInstrument,
    pub diagram: Option<Diagram>,
    /// A short window: smaller keys.
    pub compact: bool,
}

/// The drawing at `size` (as tall as [`boxes`] makes it there).
pub fn view<'a>(s: ChordSheet, size: Size) -> Element<'a, SheetInput> {
    canvas::Canvas::new(s).width(size.width).height(size.height).into()
}

/// The parts' boxes at a width: staff, switch, diagram, keyboard.
#[derive(Clone, Copy, Debug)]
pub struct Boxes {
    pub staff: Rectangle,
    pub switch: Rectangle,
    pub diagram: Rectangle,
    pub keys_at: Point,
    pub keys: Keys,
    pub sp: f32,
    pub size: Size,
}

#[cfg(test)]
impl Boxes {
    pub fn keys_rect(&self) -> Rectangle {
        Rectangle::new(self.keys_at, Size::new(self.keys.width(), self.keys.height()))
    }
}

/// The layout `w` wide (stacked under [`LEAST_W`]; `compact`: smaller keys) for tones from
/// `span.0` to `span.1`, in `most` points of height (more where even its least is taller).
pub fn boxes(w: f32, compact: bool, span: (u8, u8), most: f32) -> Boxes {
    let over = NAME_H + NOTES_H;
    let switch_h = 4.0 * kp::SWITCH_ROW;
    let target = if compact { KEY_WHITE_COMPACT } else { KEY_WHITE };
    let (staff, diagram, switch, top, sp) = if w < LEAST_W {
        let staff = Rectangle::new(Point::new(0.0, over), Size::new(w, 50.0));
        let dw = (w - SWITCH_W - 6.0).clamp(40.0, 90.0);
        let x = ((w - dw - 6.0 - SWITCH_W) / 2.0).floor().max(0.0);
        let row = 84.0;
        let under = over + 54.0;
        let diagram = Rectangle::new(Point::new(x, under), Size::new(dw, row));
        let switch = Rectangle::new(Point::new(x + dw + 6.0, under + ((row - switch_h) / 2.0).floor()), Size::new(SWITCH_W, switch_h));
        (staff, diagram, switch, under + row + 8.0, 6.0)
    } else {
        let row = 96.0;
        let dw = 84.0;
        let switch = Rectangle::new(Point::new(w - SWITCH_W, ((row - switch_h) / 2.0).floor()), Size::new(SWITCH_W, switch_h));
        let diagram = Rectangle::new(Point::new(switch.x - 4.0 - dw, 0.0), Size::new(dw, row));
        let staff = Rectangle::new(Point::new(0.0, over), Size::new((diagram.x - 12.0).max(40.0), row - over));
        (staff, diagram, switch, row + 8.0, 6.5)
    };
    let mut keys = kp::keys_for(w, span.0, span.1, target);
    let room = (most - top - 1.0).floor();
    if keys.height() > room {
        keys.tall = Some(room.max(KEYS_LEAST).min(keys.height()));
    }
    let keys_at = Point::new(((w - keys.width()) / 2.0).floor(), top);
    Boxes { staff, switch, diagram, keys_at, keys, sp, size: Size::new(w, top + keys.height() + 1.0) }
}

impl ChordSheet {
    /// The heads' places: x offset (a second's upper note beside the lower one) per note.
    fn head_shifts(&self, sp: f32) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.notes.len());
        let mut prev: Option<(i32, bool)> = None;
        for n in &self.notes {
            let shifted = prev.is_some_and(|(s, moved)| n.step - s == 1 && !moved);
            out.push(if shifted { sp * 1.3 } else { 0.0 });
            prev = Some((n.step, shifted));
        }
        out
    }

    /// The accidentals' columns (0 nearest the heads), from the top note down: each takes the
    /// first column where no accidental within a sixth sits.
    fn acc_columns(&self) -> Vec<usize> {
        let mut cols = vec![0usize; self.notes.len()];
        let mut placed: Vec<(i32, usize)> = Vec::new();
        for i in (0..self.notes.len()).rev() {
            let n = &self.notes[i];
            if n.acc == 0 {
                continue;
            }
            let c = (0..).find(|c| !placed.iter().any(|(s, pc)| pc == c && (s - n.step).abs() < 6)).unwrap_or(0);
            cols[i] = c;
            placed.push((n.step, c));
        }
        cols
    }

    fn staff(&self, f: &mut Frame, b: Rectangle, sp: f32) {
        let bottom = staff_lines(f, b, sp);
        let cols = self.acc_columns();
        let widest =
            self.notes.iter().zip(&cols).filter(|(n, _)| n.acc != 0).map(|(n, c)| *c as f32 + f32::from(n.acc.unsigned_abs())).fold(0.0, f32::max);
        // The chord a little right of the clef, room for its accidentals before it.
        let cx = (b.x + sp * 4.5 + widest * sp * 1.1 + (b.width - sp * 4.5) / 2.0 - sp * 2.0).min(b.x + b.width - sp * 3.0);
        let shifts = self.head_shifts(sp);
        for ((n, dx), col) in self.notes.iter().zip(&shifts).zip(&cols) {
            ledgers(f, cx + dx, n.step, bottom, sp);
            let y = y_at(bottom, n.step, sp);
            let c = note_colour::of(i32::from(n.midi));
            if n.acc != 0 {
                accidental(f, Point::new(cx - sp * 1.55 - *col as f32 * sp * 1.1, y), n.acc, sp, fade(c, 0.9));
            }
            head(f, Point::new(cx + dx, y), sp, c, n.midi % 12 == self.root % 12, false);
        }
    }

    /// The lowest and highest tones (the keyboard shows them).
    pub fn span(&self) -> (u8, u8) {
        (self.notes.first().map_or(60, |n| n.midi), self.notes.last().map_or(67, |n| n.midi))
    }

    fn diagram(&self, f: &mut Frame, b: Rectangle) {
        let Some(d) = &self.diagram else {
            text(
                f,
                "no shape in reach",
                Point::new(b.x + b.width / 2.0, b.y + b.height / 2.0),
                theme::CAPTION,
                theme::text_faint(),
                Alignment::Center,
            );
            return;
        };
        let strings = self.inst.strings();
        let n = strings.len().max(2);
        let hi = d.frets.iter().flatten().copied().max().unwrap_or(0);
        let shown = hi.saturating_sub(d.base).saturating_add(1).clamp(4, 5);
        let marks = 11.0;
        let foot = 13.0;
        let fs = ((b.height - marks - foot) / f32::from(shown)).min(15.0).floor();
        let gs = ((b.width - 30.0) / (n - 1) as f32).min(15.0).floor();
        let w = gs * (n - 1) as f32;
        let x0 = (b.x + (b.width - w) / 2.0).round() + 0.5;
        let y0 = (b.y + marks).round() + 0.5;
        let x_of = |i: usize| x0 + i as f32 * gs;
        let y_bot = y0 + f32::from(shown) * fs;
        let line = theme::line_strong();
        // Frets, then the nut (thick at the neck's end) or the first fret's number.
        for k in 0..=shown {
            let y = y0 + f32::from(k) * fs;
            let (width, ink) = if k == 0 && d.base == 1 { (2.5, theme::text_dim()) } else { (1.0, line) };
            f.stroke(&Path::line(Point::new(x0, y), Point::new(x0 + w, y)), hair(width, ink));
        }
        if d.base > 1 {
            text(f, &format!("{}fr", d.base), Point::new(x0 - 6.0, y0 + fs / 2.0), theme::CAPTION, theme::text_faint(), Alignment::Right);
        }
        for (i, s) in strings.iter().enumerate() {
            let x = x_of(i);
            // The banjo's short string: dotted up to where it begins (its fifth fret).
            let start = if s.nut > 0 { y0 + f32::from(s.nut.saturating_sub(d.base - 1).min(shown)) * fs } else { y0 };
            if s.nut > 0 {
                let mut y = y0 + 2.0;
                while y < start - 2.0 {
                    f.fill(&Path::circle(Point::new(x, y), 0.6), theme::text_faint());
                    y += 4.0;
                }
            }
            f.stroke(&Path::line(Point::new(x, start), Point::new(x, y_bot)), hair(1.0, line));
        }
        // The barre under the dots.
        if let Some((fret, a, z)) = d.barre
            && fret >= d.base
        {
            let y = y0 + (f32::from(fret - d.base) + 0.5) * fs;
            let r = (fs * 0.34).min(gs * 0.4);
            let bar = Path::rounded_rectangle(Point::new(x_of(a) - r, y - r), Size::new(x_of(z) - x_of(a) + 2.0 * r, 2.0 * r), r.into());
            f.fill(&bar, fade(theme::text_dim(), 0.22));
            f.stroke(&bar, hair(1.0, fade(theme::text_dim(), 0.6)));
        }
        let r = (fs * 0.34).min(gs * 0.42);
        for (i, (s, fr)) in strings.iter().zip(&d.frets).enumerate() {
            let x = x_of(i);
            let top = Point::new(x, y0 - marks / 2.0 - 0.5);
            match fr {
                None => {
                    let k = 2.6;
                    let ink = hair(1.1, theme::text_faint());
                    f.stroke(&Path::line(Point::new(top.x - k, top.y - k), Point::new(top.x + k, top.y + k)), ink);
                    f.stroke(&Path::line(Point::new(top.x - k, top.y + k), Point::new(top.x + k, top.y - k)), ink);
                }
                Some(0) => {
                    let c = note_colour::of(i32::from(s.open));
                    f.stroke(&Path::circle(top, 2.8), hair(1.2, c));
                }
                Some(fr) => {
                    let p = pitch_at(*s, *fr);
                    let c = note_colour::of(i32::from(p));
                    let y = y0 + (f32::from(fr.saturating_sub(d.base)) + 0.5) * fs;
                    let dot = Path::circle(Point::new(x, y), r);
                    let root = p % 12 == self.root % 12;
                    f.fill(&dot, if root { c } else { fade(c, 0.78) });
                    if root {
                        f.stroke(&Path::circle(Point::new(x, y), r + 2.0), hair(1.0, fade(c, 0.7)));
                    }
                }
            }
        }
        let foot_words = match d.shape {
            Shape::Chord => d.code(),
            Shape::RootFifthOctave => "root · fifth · octave".to_string(),
        };
        text(f, &foot_words, Point::new(x0 + w / 2.0, y_bot + foot / 2.0 + 2.0), theme::CAPTION, theme::text_faint(), Alignment::Center);
    }

    fn keys(&self, f: &mut Frame, at: Point, k: &Keys) {
        let midis: Vec<u8> = self.notes.iter().map(|n| n.midi).collect();
        kp::keyboard(f, at, k, &|p| midis.contains(&p), self.root, &|_| false);
    }
}

impl canvas::Program<SheetInput> for ChordSheet {
    type State = ();

    fn update(&self, _: &mut (), event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<SheetInput>> {
        let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event else { return None };
        let at = cursor.position_in(bounds)?;
        switch_rows(boxes(bounds.width, self.compact, self.span(), bounds.height).switch)
            .into_iter()
            .find(|(_, r)| r.contains(at))
            .map(|(t, _)| Action::publish(SheetInput::Tab(t)).and_capture())
    }

    fn draw(&self, _: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let b = boxes(bounds.width, self.compact, self.span(), bounds.height);
        self.staff(&mut f, b.staff, b.sp);
        kp::switch(&mut f, b.switch, self.inst);
        self.diagram(&mut f, b.diagram);
        self.keys(&mut f, b.keys_at, &b.keys);
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, _: &(), bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let Some(at) = cursor.position_in(bounds) else { return mouse::Interaction::default() };
        if switch_rows(boxes(bounds.width, self.compact, self.span(), bounds.height).switch).iter().any(|(_, r)| r.contains(at)) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(step: i32, acc: i8) -> Spelled {
        Spelled { letter: (step % 7) as u8, acc, midi: 60, step }
    }

    #[test]
    fn the_parts_stay_inside_and_apart() {
        for (w, compact) in [(LEAST_W, false), (280.0, false), (MOST_W, false), (LEAST_STACKED_W, true), (180.0, true), (240.0, true)] {
            for (span, most) in [(60, 67), (48, 74), (57, 64)].into_iter().flat_map(|s| [(s, 400.0), (s, 150.0)]) {
                let b = boxes(w, compact, span, most);
                let h = b.size.height;
                for r in [b.staff, b.diagram, b.switch, b.keys_rect()] {
                    assert!(r.x >= -0.01 && r.x + r.width <= w + 0.01 && r.y >= 0.0 && r.y + r.height <= h + 0.01, "{w} {compact}: {r:?}");
                }
                let apart = |a: &Rectangle, c: &Rectangle| a.intersection(c).is_none_or(|i| i.width < 0.5 || i.height < 0.5);
                assert!(apart(&b.staff, &b.diagram) && apart(&b.diagram, &b.switch) && apart(&b.staff, &b.switch), "{w} {compact}");
                let keys = b.keys_rect();
                assert!(keys.y >= b.staff.y + b.staff.height && keys.y >= b.diagram.y + b.diagram.height, "{w} {compact}");
                // The tones are on the keyboard.
                assert!(b.keys.from <= span.0 && b.keys.to >= span.1, "{w} {compact}: {:?}", b.keys);
            }
        }
    }

    #[test]
    fn the_switch_is_stacked_right_of_the_diagram() {
        for (w, compact) in [(LEAST_W, false), (MOST_W, false), (LEAST_STACKED_W, true), (200.0, true)] {
            let b = boxes(w, compact, (60, 67), 400.0);
            let rows = switch_rows(b.switch);
            assert!(rows.windows(2).all(|p| p[0].1.x == p[1].1.x && p[1].1.y > p[0].1.y), "{w}: stacked");
            assert!(b.switch.x >= b.diagram.x + b.diagram.width, "{w}: right of the diagram");
            let (mid_s, mid_d) = (b.switch.center_y(), b.diagram.center_y());
            assert!((mid_s - mid_d).abs() <= 1.0, "{w}: beside it, centred: {mid_s} {mid_d}");
        }
    }

    #[test]
    fn seconds_sit_side_by_side_and_accidentals_do_not_collide() {
        let s = ChordSheet { notes: vec![n(28, 0), n(29, 0), n(30, 0)], root: 0, inst: TabInstrument::Guitar, diagram: None, compact: false };
        // c d e: d beside c, e back in line.
        let sh = s.head_shifts(8.0);
        assert!(sh[0] == 0.0 && sh[1] > 0.0 && sh[2] == 0.0);
        // e♭ g b♭ d♭ (thirds apart): alternate columns where within a sixth.
        let s = ChordSheet { notes: vec![n(30, -1), n(32, 0), n(34, -1), n(36, -1)], root: 3, inst: TabInstrument::Guitar, diagram: None, compact: false };
        let cols = s.acc_columns();
        for i in 0..4 {
            for j in 0..4 {
                if i != j && s.notes[i].acc != 0 && s.notes[j].acc != 0 && (s.notes[i].step - s.notes[j].step).abs() < 6 {
                    assert_ne!(cols[i], cols[j], "{i} {j}: {cols:?}");
                }
            }
        }
    }
}
