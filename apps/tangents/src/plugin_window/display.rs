//! How the plugins' windows look: light or dark, and the accent and the ground picked in two
//! small fields. One choice for all the windows of a host as long as it runs (each window may
//! have its own thread, and the theme's palette is a thread's own: [`dress`] at each look).
//!
//! **The fields.** Across: the hue. In the dark it is the wordmark's own run of inks, cyan
//! through blue and violet to pink, and a little more at both ends; up: lighter. In the light
//! the wordmark's inks do not carry on paper, so the accent's field is a printer's: the inks
//! of plates and figures in an old journal (aubergine, ink blue, a sea green, forest, sepia,
//! oxblood), darker downwards, and the ground's is papers (rose, manila, cream, ivory, a green
//! and a blue grey), whiter upwards. Whatever is picked is kept to the theme's rules
//! (`ui::theme_rules`): text stays readable on every ground.

use super::{Msg, Window};
use crate::model::theme::Mode;
use crate::ui::controls;
use crate::ui::oklch::Oklch;
use crate::ui::theme::{self, Palette, Typeset as _};
use crate::ui::theme_rules::{self, Role};
use iced::widget::canvas::{self, Action, Frame, Path, Stroke};
use iced::widget::{Column, button, container, row, space, text};
use iced::{Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::sync::{Mutex, PoisonError};

const FIELD_H: f32 = 40.0;
const COLS: usize = 60;
const ROWS: usize = 8;

/// Which of the two fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Accent,
    Ground,
}

#[derive(Clone, Debug)]
pub enum DisplayMsg {
    /// The section shown or folded away.
    Open(bool),
    Light(bool),
    /// A point of a field (0 … 1 across and up).
    Pick(Which, f32, f32),
    /// Both colours as they come.
    Plain,
}

/// What is chosen: light or dark, and the points picked in the fields (none: as it comes).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chosen {
    pub light: bool,
    pub accent: Option<(f32, f32)>,
    pub ground: Option<(f32, f32)>,
}

static CHOSEN: Mutex<Chosen> = Mutex::new(Chosen { light: false, accent: None, ground: None });

pub fn chosen() -> Chosen {
    *CHOSEN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn choose(f: impl FnOnce(&mut Chosen)) {
    f(&mut CHOSEN.lock().unwrap_or_else(PoisonError::into_inner));
}

/// The colour between the stops `at` (each a lightness, chroma and hue) at `x` (0 … 1 across them).
fn between(at: &[[f32; 3]], x: f32) -> [f32; 3] {
    let x = x.clamp(0.0, 1.0) * (at.len() - 1) as f32;
    let i = (x.floor() as usize).min(at.len() - 2);
    let t = x - i as f32;
    [0, 1, 2].map(|k| at[i][k] + (at[i + 1][k] - at[i][k]) * t)
}

/// The printer's inks, and the papers (lightness, chroma, hue).
const INKS: [[f32; 3]; 6] =
    [[0.36, 0.10, 330.0], [0.36, 0.12, 264.0], [0.40, 0.075, 205.0], [0.40, 0.085, 150.0], [0.42, 0.07, 70.0], [0.38, 0.13, 25.0]];
const PAPERS: [[f32; 3]; 6] =
    [[0.92, 0.018, 20.0], [0.91, 0.03, 75.0], [0.93, 0.024, 90.0], [0.95, 0.012, 100.0], [0.93, 0.014, 160.0], [0.92, 0.014, 250.0]];

/// The colour of a field at a point, before the theme's rules.
pub fn wanted(mode: Mode, which: Which, x: f32, y: f32) -> Oklch {
    let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
    // The wordmark's inks run from about 215° to 345°: that, and a little more.
    let hue = 180.0 + 200.0 * x;
    match (mode, which) {
        (Mode::Dark, Which::Accent) => Oklch::new(0.62 + 0.26 * y, 0.15, hue),
        (Mode::Dark, Which::Ground) => Oklch::new(0.05 + 0.17 * y, 0.03 + 0.02 * y, hue),
        (Mode::Light, Which::Accent) => {
            let [l, c, h] = between(&INKS, x);
            Oklch::new(l - 0.08 + 0.2 * y, c, h)
        }
        (Mode::Light, Which::Ground) => {
            let [l, c, h] = between(&PAPERS, x);
            Oklch::new(l - 0.08 + 0.1 * y, c * (1.4 - 0.6 * y), h)
        }
    }
}

/// The palette of a choice: the mode's own, its ground and accent where they were picked (the
/// panel and the secondary ground keep their distance from the ground), all kept to the rules.
pub fn palette(c: Chosen) -> Palette {
    let mode = if c.light { Mode::Light } else { Mode::Dark };
    let d = Palette::defaults(mode);
    let mut p = d;
    if let Some((x, y)) = c.ground {
        let want = wanted(mode, Which::Ground, x, y);
        p.background = theme_rules::nearest(&p, Role::Background, want).unwrap_or(d.background);
        let ground = Oklch::of(p.background);
        let lifted = |was: Color| Oklch { l: ground.l + Oklch::of(was).l - Oklch::of(d.background).l, ..ground }.fitted();
        (p.panel, p.secondary) = (lifted(d.panel), Oklch { c: Oklch::of(d.secondary).c.max(ground.c), ..Oklch::of(lifted(d.secondary)) }.fitted());
    }
    if let Some((x, y)) = c.accent {
        p.accent = wanted(mode, Which::Accent, x, y).fitted();
    }
    theme_rules::repaired(p)
}

/// The choice's palette installed on this thread, if it is not.
pub fn dress() {
    theme::install(palette(chosen()));
}

/// The side of the display button's icon.
const ICON: f32 = 16.0;
/// How many slices a quarter's run of colours is drawn in.
const SLICES: usize = 6;

/// The display button's icon: a circle in quarters, black and white at the left (dark or
/// light), the two fields' runs of colour at the right (the accent's over the ground's).
struct Quartered {
    mode: Mode,
    ring: Color,
}

impl<M> canvas::Program<M> for Quartered {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (c, r) = (Point::new(bounds.width / 2.0, bounds.height / 2.0), bounds.width.min(bounds.height) / 2.0 - 1.0);
        // (Angles run clockwise from the right, as the screen's y runs down.)
        let mut wedge = |from: f32, to: f32, ink: Color| {
            let on = |deg: f32| Point::new(c.x + r * deg.to_radians().cos(), c.y + r * deg.to_radians().sin());
            let steps = ((to - from) / 7.5).ceil().max(1.0) as usize;
            let slice = Path::new(|p| {
                p.move_to(c);
                (0..=steps).for_each(|i| p.line_to(on(from + (to - from) * i as f32 / steps as f32)));
                p.close();
            });
            f.fill(&slice, ink);
        };
        wedge(180.0, 270.0, Color::BLACK);
        wedge(90.0, 180.0, Color::WHITE);
        for i in 0..SLICES {
            let (a, b) = (90.0 * i as f32 / SLICES as f32, 90.0 * (i + 1) as f32 / SLICES as f32 + 0.5);
            let x = (i as f32 + 0.5) / SLICES as f32;
            wedge(270.0 + a, 270.0 + b, wanted(self.mode, Which::Accent, x, 0.5).fitted());
            wedge(a, (a + 90.0 / SLICES as f32 + 0.5).min(90.0), wanted(self.mode, Which::Ground, x, 1.0).fitted());
        }
        f.stroke(&Path::circle(c, r), Stroke::default().with_width(1.0).with_color(self.ring));
        vec![f.into_geometry()]
    }
}

/// A field: its colours, and a ring where the choice is.
struct Field {
    which: Which,
    mode: Mode,
    at: Option<(f32, f32)>,
    ring: Color,
}

impl canvas::Program<DisplayMsg> for Field {
    type State = bool;

    fn update(&self, held: &mut bool, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<DisplayMsg>> {
        let at = |p: Point| {
            DisplayMsg::Pick(self.which, ((p.x - bounds.x) / bounds.width).clamp(0.0, 1.0), (1.0 - (p.y - bounds.y) / bounds.height).clamp(0.0, 1.0))
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_over(bounds)?;
                *held = true;
                Some(Action::publish(at(p)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if *held => Some(Action::publish(at(cursor.position()?)).and_capture()),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if *held => {
                *held = false;
                None
            }
            _ => None,
        }
    }

    fn draw(&self, _held: &bool, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width / COLS as f32, bounds.height / ROWS as f32);
        for r in 0..ROWS {
            for k in 0..COLS {
                let c = wanted(self.mode, self.which, (k as f32 + 0.5) / COLS as f32, 1.0 - (r as f32 + 0.5) / ROWS as f32).fitted();
                // (A hair wider than its cell: no seams between them.)
                f.fill_rectangle(Point::new(k as f32 * w, r as f32 * h), Size::new(w + 0.6, h + 0.6), c);
            }
        }
        if let Some((x, y)) = self.at {
            let p = Point::new(x * bounds.width, (1.0 - y) * bounds.height);
            f.stroke(&Path::circle(p, 5.0), Stroke::default().with_width(1.5).with_color(self.ring));
        }
        f.stroke(&Path::rectangle(Point::ORIGIN, bounds.size()), Stroke::default().with_width(1.0).with_color(theme::fade(self.ring, 0.25)));
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, _held: &bool, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if cursor.is_over(bounds) { mouse::Interaction::Crosshair } else { mouse::Interaction::default() }
    }
}

impl Window {
    pub(super) fn display_update(&mut self, msg: DisplayMsg) {
        match msg {
            DisplayMsg::Open(open) => self.display_open = open,
            // (A point of the one mode's field is another colour in the other's.)
            DisplayMsg::Light(light) => choose(|c| *c = Chosen { light, accent: None, ground: None }),
            DisplayMsg::Pick(Which::Accent, x, y) => choose(|c| c.accent = Some((x, y))),
            DisplayMsg::Pick(Which::Ground, x, y) => choose(|c| c.ground = Some((x, y))),
            DisplayMsg::Plain => choose(|c| (c.accent, c.ground) = (None, None)),
        }
        dress();
    }

    /// The button at the panel's top right that unfolds the section.
    pub(super) fn display_button(&self) -> Element<'_, Msg> {
        let mode = if chosen().light { Mode::Light } else { Mode::Dark };
        let icon = canvas::Canvas::new(Quartered { mode, ring: theme::text_dim() }).width(ICON).height(ICON);
        button(icon).padding(4).style(theme::icon_button(self.display_open)).on_press(Msg::Display(DisplayMsg::Open(!self.display_open))).into()
    }

    /// The section: light or dark, the accent's field and the ground's.
    pub(super) fn display_section(&self) -> Element<'_, Msg> {
        let c = chosen();
        let mode = if c.light { Mode::Light } else { Mode::Dark };
        let quiet = |words: &str| text(words.to_string()).type_size(theme::CAPTION).color(theme::text_faint());
        let modes = controls::group(vec![
            ("dark".to_string(), !c.light, Some(Msg::Display(DisplayMsg::Light(false)))),
            ("light".to_string(), c.light, Some(Msg::Display(DisplayMsg::Light(true)))),
        ]);
        let plain = (c.accent.is_some() || c.ground.is_some()).then(|| {
            button(text("as it comes").type_size(theme::CAPTION)).padding([2, 8]).style(theme::pill).on_press(Msg::Display(DisplayMsg::Plain))
        });
        let field = |which, at| {
            let field = Field { which, mode, at, ring: theme::text() };
            Element::from(canvas::Canvas::new(field).width(Length::Fill).height(FIELD_H)).map(Msg::Display)
        };
        let col = Column::new()
            .spacing(6)
            .push(row![modes, space().width(Length::Fill)].push(plain).align_y(iced::Alignment::Center))
            .push(quiet("accent"))
            .push(field(Which::Accent, c.accent))
            .push(quiet("background"))
            .push(field(Which::Ground, c.ground));
        container(col).padding([8, 10]).width(Length::Fill).style(theme::card).into()
    }
}
