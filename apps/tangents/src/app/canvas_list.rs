//! The canvas's instruments, small in its lower left corner (over the lowest pitch rows, clear
//! of the zoom controls under the rail): a colour dot, the name and the number of shapes each,
//! the active one bright, muted ones (or the others while some are soloed) faint. A click on
//! one makes it the active channel (the inspector follows), selects all its shapes (select
//! tool), and fits the canvas to them: zoomed across to their span, centred on their pitches.
//! Neither the click nor the fit is an undo step.

use super::{Message, Tangents};
use crate::model::mix::Channel;
use crate::model::shapes::Shape;
use crate::model::viewport::{GUTTER, MAX_PX_PER_BEAT, MIN_PX_PER_BEAT, Viewport, grid_room};
use crate::state::CanvasTool;
use crate::ui::theme;
use iced::widget::{Column, button, container, row, text};
use iced::{Alignment, Element, Length, Padding};

/// The most instruments listed (the rest summed up in a line).
const MOST: usize = 6;

impl Tangents {
    /// The list, for the canvas's lower left corner (None: no instruments).
    pub(super) fn canvas_list(&self) -> Option<Element<'_, Message>> {
        let insts = self.studio.instruments();
        if insts.is_empty() {
            return None;
        }
        let colors = self.inst_colors();
        let heard = self.heard_instruments();
        let active = self.studio.active;
        let mut col = Column::new().spacing(0);
        for i in 0..insts.len().min(MOST) {
            let n = self.canvas.shapes.iter().filter(|s| s.inst == i).count();
            let on = i == active;
            let quiet = !heard.get(i).copied().unwrap_or(true);
            let ink = if on {
                theme::text()
            } else if quiet {
                theme::text_faint()
            } else {
                theme::text_dim()
            };
            let color = colors.get(i).copied().unwrap_or(theme::text_dim());
            let dot = container(iced::widget::space().width(6).height(6)).style(move |_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(if quiet { theme::fade(color, 0.4) } else { color })),
                border: iced::Border { radius: 3.0.into(), ..iced::Border::default() },
                ..container::Style::default()
            });
            let name = text(self.channel_name(Channel::Inst(i))).size(theme::CAPTION - 1.0).color(ink).wrapping(text::Wrapping::None);
            let count = text(n.to_string()).size(theme::CAPTION - 1.0).color(theme::text_faint());
            let line = row![dot, name, count].spacing(5).align_y(Alignment::Center);
            col = col.push(button(line).padding([1, 4]).style(theme::icon_button(on)).on_press(Message::CanvasInst(i)));
        }
        if insts.len() > MOST {
            col = col.push(
                container(text(format!("+{} more", insts.len() - MOST)).size(theme::CAPTION - 1.0).color(theme::text_faint()))
                    .padding(Padding { left: 15.0, ..Padding::ZERO }),
            );
        }
        let pad = Padding { left: GUTTER + 4.0, bottom: 6.0, ..Padding::ZERO };
        Some(container(col).padding(pad).align_left(Length::Fill).align_bottom(Length::Fill).into())
    }

    /// Instrument `i` from the list: active, its shapes selected, the canvas fitted to them.
    pub(super) fn canvas_inst(&mut self, i: usize) {
        if i >= self.studio.instruments().len() {
            return;
        }
        self.set_tab(Channel::Inst(i));
        self.set_canvas_tool(CanvasTool::Select);
        self.view.shape_sel = self.canvas.shapes.iter().enumerate().filter(|(_, s)| s.inst == i).map(|(k, _)| k).collect();
        self.view.anchor_sel = None;
        let span = self.canvas.shapes.iter().filter(|s| s.inst == i).filter_map(Shape::bounds).fold(
            None,
            |acc: Option<(f64, f64, f64, f64)>, (t0, t1, lo, hi)| {
                Some(acc.map_or((t0, t1, lo, hi), |(a, b, c, d)| (a.min(t0), b.max(t1), c.min(lo), d.max(hi))))
            },
        );
        let Some((t0, t1, lo, hi)) = span else { return };
        // Across: the span with a little air, zoomed to fill the grid.
        let avail = self.view.avail();
        let room = grid_room(avail) - 8.0;
        let beats = ((t1 - t0) as f32).max(0.25) * 1.1;
        if room > 0.0 {
            let ppb = (room / beats).clamp(MIN_PX_PER_BEAT, MAX_PX_PER_BEAT);
            let scroll_x = (t0 as f32 * ppb - room * 0.05).max(0.0);
            self.view.vp = Viewport { px_per_beat: ppb, scroll_x }.clamped(self.studio.total_ticks(), avail);
            self.save_zoom();
        }
        // Up and down: centred on its pitches.
        let h = self.view.roll_size.height;
        if h > crate::model::notes::RULER_H {
            self.view.canvas_scroll_y = self.canvas_view().centred_on(lo, hi, h);
        }
    }
}
