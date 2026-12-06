//! The top bar, built from stock iced widgets in tangents' styles: wordmark, play button, tempo,
//! the instrument switch and the editor button.

use crate::app::Message;
use crate::ui::theme::{self, white};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{button, canvas as canvas_widget, container, row, space, text};
use iced::{Alignment, Color, Element, Length, Padding, Point, Rectangle, Renderer, Size, Theme, mouse};

/// Height of the bar.
pub const HEIGHT: f32 = 56.0;

/// What the bar shows; read from the app state each `view`.
pub struct Toolbar<'a> {
    pub playing: bool,
    pub bpm: f64,
    /// The track's instrument plugin id.
    pub instrument: Option<String>,
    /// Surge XT's plugin id, when its VST3 is installed.
    pub surge: Option<&'a str>,
}

impl<'a> Toolbar<'a> {
    pub fn view(self) -> Element<'a, Message> {
        let wordmark = text("tangents").size(30).font(theme::WORDMARK).color(Color::WHITE);
        let play = button(canvas_widget(Glyph::Play { playing: self.playing }).width(44).height(44))
            .padding(0)
            .width(44)
            .height(44)
            .style(theme::play_button)
            .on_press(Message::TogglePlay);
        // Bottom-aligned boxes put the small label's baseline a little low; lift it onto the number's.
        let unit = container(text("bpm").size(13).color(white(150))).padding(Padding::ZERO.bottom(2));
        let tempo = row![text(format!("{:.0}", self.bpm)).size(22), unit].spacing(5).align_y(Alignment::End);
        let mut bar = row![wordmark, space().width(22), play, space().width(18), tempo, space().width(Length::Fill)].align_y(Alignment::Center);
        if let Some(surge) = self.surge {
            bar = bar.push(self.switch(surge)).push(space().width(12)).push(self.editor_button());
        }
        container(bar).height(HEIGHT).align_y(Alignment::Center).into()
    }

    /// "synth | surge xt": a segmented switch, the current instrument lit.
    fn switch(&self, surge: &'a str) -> Element<'a, Message> {
        let options = [("synth", crate::studio::SYNTH), ("surge xt", surge)];
        let segments = options.into_iter().map(|(label, id)| {
            let on = self.instrument.as_deref() == Some(id);
            button(text(label).size(14)).padding([6, 15]).style(theme::segment(on)).on_press(Message::SetInstrument(id.to_string())).into()
        });
        container(row(segments).spacing(0)).padding(4).style(theme::segmented_track).into()
    }

    /// Opens the plugin's own window; enabled only for a VST3 instrument.
    fn editor_button(&self) -> Element<'a, Message> {
        let enabled = self.instrument.as_deref().is_some_and(|i| i.starts_with("vst3:"));
        let label =
            row![canvas_widget(Glyph::Window { enabled }).width(12).height(10), text("editor").size(14)].spacing(8).align_y(Alignment::Center);
        button(label).padding([8, 18]).style(theme::pill_button).on_press_maybe(enabled.then_some(Message::OpenEditor)).into()
    }
}

/// Small vector glyphs drawn in place rather than taken from a font.
#[derive(Clone, Copy)]
enum Glyph {
    Play { playing: bool },
    Window { enabled: bool },
}

impl<M> canvas::Program<M> for Glyph {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let c = f.center();
        match *self {
            Glyph::Play { playing: true } => {
                for dx in [-4.5, 4.5] {
                    let r = Rectangle::new(Point::new(c.x + dx - 2.0, c.y - 7.0), Size::new(4.0, 14.0));
                    f.fill(&Path::rounded_rectangle(r.position(), r.size(), 2.0.into()), Color::WHITE);
                }
            }
            Glyph::Play { playing: false } => {
                let tri = Path::new(|p| {
                    p.move_to(Point::new(c.x - 4.5, c.y - 8.0));
                    p.line_to(Point::new(c.x + 8.5, c.y));
                    p.line_to(Point::new(c.x - 4.5, c.y + 8.0));
                    p.close();
                });
                f.fill(&tri, Color::WHITE);
            }
            Glyph::Window { enabled } => {
                let color = white(if enabled { 255 } else { 90 });
                let stroke = Stroke::default().with_width(1.2).with_color(color);
                let r = Rectangle::new(Point::new(0.6, 0.6), Size::new(bounds.width - 1.2, bounds.height - 1.2));
                f.stroke(&Path::rounded_rectangle(r.position(), r.size(), 2.0.into()), stroke);
                f.stroke(&Path::line(Point::new(r.x, r.y + 3.0), Point::new(r.x + r.width, r.y + 3.0)), stroke);
            }
        }
        vec![f.into_geometry()]
    }
}
