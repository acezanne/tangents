//! What is drawn behind the panels: the theme's backdrop. For now there is one, plain: the
//! theme's main background, flat. (The starfield and nebulae of deep space are gone, in both
//! modes; more backdrops can come here later.)

use crate::ui::theme;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{Widget, tree};
use iced::{Element, Length, Rectangle, Renderer, Size, mouse};

pub struct Backdrop;

impl<Message, Theme> Widget<Message, Theme, Renderer> for Backdrop {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _tree: &mut tree::Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn draw(
        &self,
        _tree: &tree::Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        renderer.fill_quad(renderer::Quad { bounds: layout.bounds(), ..renderer::Quad::default() }, theme::background());
    }
}

impl<'a, Message: 'a, Theme: 'a> From<Backdrop> for Element<'a, Message, Theme, Renderer> {
    fn from(b: Backdrop) -> Self {
        Element::new(b)
    }
}
