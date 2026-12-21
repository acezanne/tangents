//! A section switch drawn as a DJ mixer's crossfader: a word at each end of one hairline (the
//! active one bright, the other dim), a small upright cap with a line down its middle riding
//! the line, a faint "a" and "b" by the line's ends. No ticks on the line; two faint crossfade
//! curves cross it instead (one falling from the left, one rising toward the right, crossing in
//! the middle), the active side's a little brighter.
//!
//! Three rests: left, right and (where the host allows it) the middle. The cap is dragged along
//! the line (a press on the line away from the cap takes it there first) and published where it
//! is let go, with the rest nearest to it; a click on a word jumps to that end at once, a click
//! on the line to the middle at once (the cap does not move while a press on the line is still a
//! click). Only a drag let go between rests has the host slide the cap on into its rest (see
//! [`ease`]); the host gives its place back as [`Fader::shown`]. No hover pills on the words, no
//! tooltip: the words and the line say what they do.
//!
//! Its own kind of control, apart from the app's ring sliders (see `ring`): it switches what is
//! shown, it does not set a value. The row sits on the base background (a rounded band of the
//! window's darkest ground behind word, line and word), and its two words are in capitals, a
//! little smaller: the one place the app's labels are not lowercase, as a mixer's own lettering.
//! The other end's word is dim, not faint (a choice, not disabled). Each part is a target over
//! its whole area and the row's height: a word's selects its end, a click on the line the
//! middle (a drag moves the cap).

use crate::ui::key_panel::text as draw_text;
use crate::ui::theme::{self, Typeset as _, fade};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, Path, Stroke};
use iced::widget::text::Alignment as Align;
use iced::widget::{button, container, row, text};
use iced::{Alignment, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};

/// The line's band (the canvas' height).
pub const HEIGHT: f32 = 26.0;
/// The cap: an upright rounded rectangle.
const CAP_W: f32 = 9.0;
const CAP_H: f32 = 17.0;
/// The line's inset at either end (half a cap and a little).
const INSET: f32 = CAP_W / 2.0 + 3.0;
/// How far the curves swing above and below the line.
const SWING: f32 = 7.0;
/// The words' size (capitals: a little smaller than the text round them).
const WORDS: f32 = theme::TEXT_SM - 1.0;
/// The band's padding round the row.
const BAND_PAD: [u16; 2] = [1, 6];

/// Where the cap rests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Rest {
    #[default]
    Left,
    Middle,
    Right,
}

impl Rest {
    /// Its place along the line (0 … 1).
    pub fn at(self) -> f32 {
        match self {
            Rest::Left => 0.0,
            Rest::Middle => 0.5,
            Rest::Right => 1.0,
        }
    }

    /// The rest nearest to `x` (0 … 1); without the middle, the nearer end.
    pub fn nearest(x: f32, middle: bool) -> Rest {
        if middle {
            if x < 0.25 {
                Rest::Left
            } else if x > 0.75 {
                Rest::Right
            } else {
                Rest::Middle
            }
        } else if x < 0.5 {
            Rest::Left
        } else {
            Rest::Right
        }
    }
}

/// What the switch did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FaderInput {
    /// A word clicked: to that end.
    Jump(Rest),
    /// The cap let go at `from` (0 … 1): to the rest nearest to it.
    Release { from: f32, to: Rest },
}

/// The switch as drawn now.
#[derive(Clone, Copy, Debug)]
pub struct Fader<'a> {
    pub left: &'a str,
    pub right: &'a str,
    /// The rest chosen (its words lit: both in the middle).
    pub rest: Rest,
    /// The cap's place (0 … 1; between rests while it slides).
    pub shown: f32,
    /// The middle rest is there.
    pub middle: bool,
}

/// The eased share of a slide `t` (0 … 1) of the way: quick away, settling in.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// The switch in thirds of its row: the left word centred in the first, the line with its cap
/// the second, the right word centred in the last. Each third is a target over its whole area:
/// a word's selects its end, the line's (a click, not a drag) the middle.
pub fn switch<'a, M: Clone + 'a>(f: Fader<'a>, on: impl Fn(FaderInput) -> M + 'a) -> Element<'a, M> {
    let (left, line, right) = parts(f, [(Length::FillPortion(1), 0.0); 2], on);
    container(row![left, line, right].align_y(Alignment::Center)).padding(BAND_PAD).style(band).into()
}

/// The id of [`switch_over`]'s band (what the window's geometry tests measure).
pub const BAND_ID: &str = "crossfader.band";
/// A word's cell in [`switch_over`] (its word centred in it).
const WORD_CELL: f32 = 72.0;

/// The switch across two columns, `left` and `right` wide with the room between them the
/// line's: the band spans both, each word centred over its own column, the line between them.
/// A word's target runs from the band's end to the line.
pub fn switch_over<'a, M: Clone + 'a>(f: Fader<'a>, left: f32, right: f32, on: impl Fn(FaderInput) -> M + 'a) -> Element<'a, M> {
    let lead = |col: f32| (col / 2.0 - WORD_CELL / 2.0).max(0.0);
    let cell = |col: f32| (Length::Fixed(lead(col) + WORD_CELL), lead(col));
    let (l, line, r) = parts(f, [cell(left), cell(right)], on);
    let r = row![l, line, r].align_y(Alignment::Center);
    container(r).padding([BAND_PAD[0], 0]).width(Length::Fill).style(band).id(iced::advanced::widget::Id::new(BAND_ID)).into()
}

/// The words (each a target `cells[i].0` wide, the row's height, its word centred in what is
/// left after `cells[i].1` at the band's end) and the line between them.
fn parts<'a, M: Clone + 'a>(f: Fader<'a>, cells: [(Length, f32); 2], on: impl Fn(FaderInput) -> M + 'a) -> (Element<'a, M>, Element<'a, M>, Element<'a, M>) {
    let lit = |r: Rest| f.rest == r || f.rest == Rest::Middle;
    let word = |w: &'a str, r: Rest, (width, lead): (Length, f32)| -> Element<'a, M> {
        // The other end's word dim (readable, not faint: it is a choice, not disabled).
        let ink = if lit(r) { theme::text() } else { theme::text_dim() };
        let words = container(text(label(w)).type_size(WORDS).color(ink).wrapping(text::Wrapping::None)).center(Length::Fill);
        let pad = if r == Rest::Left { iced::Padding { left: lead, ..iced::Padding::ZERO } } else { iced::Padding { right: lead, ..iced::Padding::ZERO } };
        // (No hover pill: a word is its own target, plain.)
        button(words).padding(pad).width(width).height(HEIGHT).style(bare).on_press(on(FaderInput::Jump(r))).into()
    };
    let line: Element<'a, FaderInput> =
        canvas::Canvas::new(Line { rest: f.rest, shown: f.shown.clamp(0.0, 1.0), middle: f.middle }).width(Length::FillPortion(1)).height(HEIGHT).into();
    let (left, right) = (word(f.left, Rest::Left, cells[0]), word(f.right, Rest::Right, cells[1]));
    (left, line.map(on), right)
}

/// An end's word as shown: in capitals.
pub fn label(w: &str) -> String {
    w.to_uppercase()
}

/// A word's button: no ground in any state.
fn bare(_theme: &Theme, _status: button::Status) -> button::Style {
    button::Style::default()
}

/// The band behind the row: the crossfader background set in look & feel (by default the base
/// background: the window's darkest ground; light: its paper), rounded. Only colours its words,
/// line and cap read on may be set (see `theme_rules`), so they keep the text's ink.
pub fn band(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(iced::Background::Color(theme::crossfader_bg())),
        border: iced::Border { radius: theme::RADIUS_SM.into(), ..iced::Border::default() },
        ..container::Style::default()
    }
}

struct Line {
    rest: Rest,
    shown: f32,
    middle: bool,
}

#[derive(Default)]
pub struct State {
    /// The cap held: where it is (0 … 1) and the pointer's offset from its centre.
    held: Option<(f32, f32)>,
    /// Where the press was (canvas points) and whether it has moved since (a drag, not a click).
    pressed: Option<(f32, bool)>,
    hover: bool,
}

/// How far the pointer moves before a press on the line is a drag (not a click).
const CLICK_SLOP: f32 = 3.0;

/// The line's ends in a canvas `w` wide.
fn ends(w: f32) -> (f32, f32) {
    (INSET, (w - INSET).max(INSET + 1.0))
}

/// The cap's centre at `x` (0 … 1) in a canvas `w` wide.
fn cap_x(x: f32, w: f32) -> f32 {
    let (a, b) = ends(w);
    a + (b - a) * x
}

/// The share along the line at `px` (canvas points).
fn share(px: f32, w: f32) -> f32 {
    let (a, b) = ends(w);
    ((px - a) / (b - a)).clamp(0.0, 1.0)
}

impl Line {
    /// The cap's place: where it is held once a press has become a drag (a press that may
    /// still be a click leaves it where it rests: a click lands it at its rest at once).
    fn place(&self, state: &State) -> f32 {
        match (state.held, state.pressed) {
            (Some(h), Some((_, true))) => h.0,
            _ => self.shown,
        }
    }

    fn on_cap(&self, state: &State, p: Point, w: f32) -> bool {
        (p.x - cap_x(self.place(state), w)).abs() <= CAP_W / 2.0 + 3.0
    }
}

impl canvas::Program<FaderInput> for Line {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<FaderInput>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                // On the cap: picked up where it is; elsewhere on the line: brought there.
                let grip = if self.on_cap(state, p, bounds.width) { p.x - cap_x(self.place(state), bounds.width) } else { 0.0 };
                state.held = Some((share(p.x - grip, bounds.width), grip));
                state.pressed = Some((p.x, false));
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some((_, grip)) = state.held {
                    let p = cursor.position()?;
                    if let Some((at, moved)) = &mut state.pressed {
                        *moved |= (p.x - bounds.x - *at).abs() > CLICK_SLOP;
                    }
                    state.held = Some((share(p.x - bounds.x - grip, bounds.width), grip));
                    return Some(Action::request_redraw().and_capture());
                }
                let hover = cursor.position_in(bounds).is_some_and(|p| self.on_cap(state, p, bounds.width));
                (hover != state.hover).then(|| {
                    state.hover = hover;
                    Action::request_redraw()
                })
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let (from, _) = state.held.take()?;
                let dragged = state.pressed.take().is_some_and(|(_, moved)| moved);
                // A click on the line: the middle, at once (from there: no slide); where there is
                // none, nothing: the cap stays.
                if !dragged {
                    if !self.middle {
                        return Some(Action::request_redraw().and_capture());
                    }
                    return Some(Action::publish(FaderInput::Release { from: Rest::Middle.at(), to: Rest::Middle }).and_capture());
                }
                Some(Action::publish(FaderInput::Release { from, to: Rest::nearest(from, self.middle) }).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let w = bounds.width;
        let y = (HEIGHT / 2.0).round() + 0.5;
        let (a, b) = ends(w);
        // The crossfade curves: the left's falling, the right's rising, crossing on the line.
        let (ka, kb) = match self.rest {
            Rest::Left => (0.3, 0.15),
            Rest::Right => (0.15, 0.3),
            Rest::Middle => (0.22, 0.22),
        };
        let curve = |sign: f32| {
            Path::new(|p| {
                let n = 32;
                for i in 0..=n {
                    let t = i as f32 / n as f32;
                    let pt = Point::new(a + (b - a) * t, y - sign * SWING * (std::f32::consts::PI * t).cos());
                    if i == 0 { p.move_to(pt) } else { p.line_to(pt) }
                }
            })
        };
        let thin = |c: iced::Color| Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(1.0).with_color(c) };
        f.stroke(&curve(1.0), thin(fade(theme::text(), ka * 0.6)));
        f.stroke(&curve(-1.0), thin(fade(theme::text(), kb * 0.6)));
        // The line, plain: no ticks.
        f.stroke(&Path::line(Point::new(a, y), Point::new(b, y)), thin(fade(theme::text(), 0.3)));
        // The helper marks by the ends.
        let mark = fade(theme::text_faint(), 0.7);
        draw_text(&mut f, "a", Point::new(a - INSET + 1.0, y + SWING + 3.0), theme::CAPTION - 1.5, mark, Align::Left);
        draw_text(&mut f, "b", Point::new(b + INSET - 1.0, y + SWING + 3.0), theme::CAPTION - 1.5, mark, Align::Right);
        // The cap: a halo of the ground, a faint glass body, a thin edge, a line down its middle.
        let held = state.held.is_some();
        let edge = if held {
            1.0
        } else if state.hover {
            0.8
        } else {
            0.62
        };
        let cx = cap_x(self.place(state), w).round();
        let top = Point::new(cx - CAP_W / 2.0, y - CAP_H / 2.0);
        let size = Size::new(CAP_W, CAP_H);
        let halo = Path::rounded_rectangle(Point::new(top.x - 2.0, top.y - 2.0), Size::new(CAP_W + 4.0, CAP_H + 4.0), 4.0.into());
        f.fill(&halo, fade(theme::crossfader_bg(), 0.8));
        let cap = Path::rounded_rectangle(top, size, 2.5.into());
        f.fill(&cap, fade(theme::text(), if held || state.hover { 0.16 } else { 0.1 }));
        f.stroke(&cap, Stroke::default().with_width(1.0).with_color(fade(theme::text(), edge)));
        f.stroke(&Path::line(Point::new(cx + 0.5, top.y + 3.5), Point::new(cx + 0.5, top.y + CAP_H - 3.5)), thin(fade(theme::text(), edge * 0.9)));
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.held.is_some() {
            return mouse::Interaction::Grabbing;
        }
        match cursor.position_in(bounds) {
            Some(p) if self.on_cap(state, p, bounds.width) => mouse::Interaction::Grab,
            Some(_) => mouse::Interaction::Pointer,
            None => mouse::Interaction::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Line, Rest, State, ease};
    use iced::widget::canvas::{Event, Program};
    use iced::{Point, Rectangle, Size, mouse};

    #[test]
    fn the_words_are_capitals_on_the_base_background_band_in_both_modes() {
        assert_eq!(super::label("sound"), "SOUND");
        assert_eq!(super::label("look & feel"), "LOOK & FEEL");
        use crate::ui::theme::{Palette, background, scoped};
        for p in [Palette::DARK, Palette::LIGHT] {
            let (bg, want) = scoped(p, || (super::band(&iced::Theme::Dark).background, background()));
            assert_eq!(bg, Some(iced::Background::Color(want)));
        }
        assert_ne!(scoped(Palette::DARK, background), scoped(Palette::LIGHT, background), "the mode's own tone");
        // A colour of its own (set in look & feel): the band in it.
        let tone = iced::Color::from_rgb8(0x16, 0x18, 0x1e);
        let bg = scoped(Palette { crossfader: Some(tone), ..Palette::DARK }, || super::band(&iced::Theme::Dark).background);
        assert_eq!(bg, Some(iced::Background::Color(tone)));
    }

    #[test]
    fn three_rests_and_without_the_middle_only_the_ends() {
        assert_eq!([Rest::Left, Rest::Middle, Rest::Right].map(Rest::at), [0.0, 0.5, 1.0]);
        assert_eq!(Rest::nearest(0.1, true), Rest::Left);
        assert_eq!(Rest::nearest(0.45, true), Rest::Middle);
        assert_eq!(Rest::nearest(0.6, true), Rest::Middle);
        assert_eq!(Rest::nearest(0.9, true), Rest::Right);
        assert_eq!(Rest::nearest(0.45, false), Rest::Left);
        assert_eq!(Rest::nearest(0.55, false), Rest::Right);
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert!(ease(0.5) > 0.5, "quick away, settling in");
    }

    /// The cap pressed at `from` and let go at `to` (canvas points along a 200 pt line): what
    /// was published, as its debug words.
    fn drag(line: &Line, from: f32, to: f32) -> String {
        let bounds = Rectangle::new(Point::new(100.0, 50.0), Size::new(200.0, super::HEIGHT));
        let at = |x: f32| mouse::Cursor::Available(Point::new(100.0 + x, 50.0 + super::HEIGHT / 2.0));
        let mut st = State::default();
        let _ = line.update(&mut st, &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), bounds, at(from));
        let _ = line.update(&mut st, &Event::Mouse(mouse::Event::CursorMoved { position: Point::new(100.0 + to, 60.0) }), bounds, at(to));
        let out = line.update(&mut st, &Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)), bounds, at(to));
        format!("{out:?}")
    }

    #[test]
    fn the_cap_dragged_snaps_to_the_nearest_rest_on_release() {
        let line = Line { rest: Rest::Left, shown: 0.0, middle: true };
        let cap = super::cap_x(0.0, 200.0);
        assert!(drag(&line, cap, 105.0).contains("to: Middle"), "{}", drag(&line, cap, 105.0));
        assert!(drag(&line, cap, 190.0).contains("to: Right"));
        assert!(drag(&line, 150.0, 20.0).contains("to: Left"), "a press on the line away from the cap takes it too");
        let narrow = Line { middle: false, ..line };
        assert!(drag(&narrow, cap, 105.0).contains("to: Right"), "no middle: the nearer end");
        assert!(drag(&narrow, cap, 90.0).contains("to: Left"));
        // A click on the line (no drag), wherever on it: the middle; without one, nothing.
        assert!(drag(&line, 30.0, 31.0).contains("to: Middle") && drag(&line, 190.0, 190.0).contains("to: Middle"));
        assert!(!drag(&narrow, 190.0, 190.0).contains("Release"), "no middle: a click moves nothing");
        // A click lands at once: published from the middle itself (nothing to slide).
        assert!(drag(&line, 30.0, 31.0).contains("from: 0.5"), "{}", drag(&line, 30.0, 31.0));
    }

    #[test]
    fn a_press_on_the_line_leaves_the_cap_at_rest_until_it_becomes_a_drag() {
        let line = Line { rest: Rest::Left, shown: 0.0, middle: true };
        let bounds = Rectangle::new(Point::new(100.0, 50.0), Size::new(200.0, super::HEIGHT));
        let at = |x: f32| mouse::Cursor::Available(Point::new(100.0 + x, 50.0 + super::HEIGHT / 2.0));
        let mut st = State::default();
        let _ = line.update(&mut st, &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), bounds, at(150.0));
        assert_eq!(line.place(&st), 0.0, "pressed: still at rest (no frame half way)");
        let _ = line.update(&mut st, &Event::Mouse(mouse::Event::CursorMoved { position: Point::new(260.0, 60.0) }), bounds, at(160.0));
        assert!(line.place(&st) > 0.5, "dragged: under the pointer");
    }
}
