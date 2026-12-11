//! The editors' shared horizontal scrollbar: a slim strip under the drums, as wide as the space
//! the editor block sits in (so its size is that space's width, which the app lays the block out
//! in). It draws a thin rounded thumb under the visible grid only while there is something to
//! scroll, and reports presses and drags; the app turns them into the shared viewport's scroll.

use crate::ui::theme;
use crate::ui::timeline::rounded;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry};
use iced::{Rectangle, Renderer, Size, Theme, mouse};

/// What the pointer did; `x` in the strip's own coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollInput {
    Press {
        x: f32,
    },
    Drag {
        x: f32,
    },
    Release,
    /// Wheel or trackpad over the strip: pixels to scroll by.
    Wheel {
        dx: f32,
    },
    /// The strip, and so the space for the editor block, has a new size.
    Resized(Size),
}

pub struct Scrollbar {
    /// The track (under the visible grid): its left edge and width in the strip's coordinates.
    pub track: (f32, f32),
    /// The thumb's left edge and length in the strip's coordinates; `None`: nothing to scroll.
    pub thumb: Option<(f32, f32)>,
    /// The thumb is being dragged (drawn lit).
    pub dragging: bool,
}

#[derive(Default)]
pub struct Pointer {
    pressed: bool,
    hover: bool,
    size: Size,
}

impl Scrollbar {
    fn on_thumb(&self, x: f32) -> bool {
        self.thumb.is_some_and(|(at, len)| (at - 4.0..=at + len + 4.0).contains(&x))
    }
}

impl canvas::Program<ScrollInput> for Scrollbar {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<ScrollInput>> {
        let size = bounds.size();
        if state.size != size {
            state.size = size;
            return Some(Action::publish(ScrollInput::Resized(size)));
        }
        let at = cursor.position_in(bounds);
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = at?;
                self.thumb?;
                let (x0, w) = self.track;
                if !(x0 - 4.0..=x0 + w + 4.0).contains(&at.x) {
                    return None;
                }
                state.pressed = true;
                Some(Action::publish(ScrollInput::Press { x: at.x }).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                Some(Action::publish(ScrollInput::Release).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                let p = cursor.position()?;
                Some(Action::publish(ScrollInput::Drag { x: p.x - bounds.x }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hover = at.is_some_and(|p| self.on_thumb(p.x));
                (hover != state.hover).then(|| {
                    state.hover = hover;
                    Action::request_redraw()
                })
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                at?;
                self.thumb?;
                let dx = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => -(if x.abs() > y.abs() { x } else { y }) * 16.0,
                    mouse::ScrollDelta::Pixels { x, y } => -(if x.abs() > y.abs() { x } else { y }),
                };
                Some(Action::publish(ScrollInput::Wheel { dx }).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &Pointer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        if let Some((x, len)) = self.thumb {
            let hot = self.dragging || state.hover || state.pressed;
            let h = if hot { theme::THUMB_H_HOT } else { theme::THUMB_H };
            let y = (bounds.height - h) / 2.0;
            rounded(&mut f, Rectangle { x, y, width: len, height: h }, h / 2.0, if hot { theme::thumb_hot() } else { theme::thumb() });
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Pointer, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.pressed {
            return mouse::Interaction::Grabbing;
        }
        match cursor.position_in(bounds) {
            Some(p) if self.on_thumb(p.x) => mouse::Interaction::Grab,
            _ => mouse::Interaction::default(),
        }
    }
}
