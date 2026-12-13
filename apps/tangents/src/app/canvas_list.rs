//! The canvas's instruments, small in its lower left corner (over the lowest pitch rows, clear
//! of the zoom controls under the rail): a colour dot, the name and the number of shapes each,
//! the active one bright, muted ones (or the others while some are soloed) faint. A click on
//! one makes it the active channel (the inspector follows), selects all its shapes (select
//! tool), and fits the canvas to them: zoomed across to their span, centred on their pitches.
//! Neither the click nor the fit is an undo step.
//!
//! The list is text on the canvas, no panel behind it: only the row under the pointer gets a
//! faint backing (and the active one its name's pill). Each row has four small toggles, shown
//! while the pointer is on the row (and always while on): lock (its shapes cannot be selected, moved, cut or erased; drawn receded), hide (its
//! shapes and note marks are not drawn nor picked; it still sounds), both view settings kept
//! per instrument in the tangents file; and mute and solo, the mixer's own (an undo step each).

use super::{Message, Tangents};
use crate::model::mix::Channel;
use crate::model::shapes::Shape;
use crate::model::viewport::{GUTTER, MAX_PX_PER_BEAT, MIN_PX_PER_BEAT, Viewport, grid_room};
use crate::state::CanvasTool;
use crate::ui::theme;
use crate::ui::icons::{Icon, icon};
use iced::widget::{Column, button, container, mouse_area, row, text};
use iced::{Alignment, Element, Length, Padding};

/// The most instruments listed (the rest summed up in a line).
const MOST: usize = 6;

/// A row's toggles' side, and the glyph in it.
const TOGGLE: f32 = 20.0;
const GLYPH: f32 = 15.0;

/// One of a row's toggles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    Lock,
    Hide,
    Mute,
    Solo,
}

impl Tangents {
    /// Per canvas instrument: (locked, hidden).
    pub(super) fn inst_flags(&self) -> Vec<(bool, bool)> {
        self.studio.instruments().iter().map(|i| (self.projects.is_locked(i.track), self.projects.is_hidden(i.track))).collect()
    }

    /// Whether a shape may be edited (selected, moved, cut, erased): its instrument neither
    /// locked nor hidden. Owns what it needs, so it may be held while the app changes.
    pub(super) fn editable_mask(&self) -> impl Fn(&Shape) -> bool + use<> {
        let flags = self.inst_flags();
        move |s: &Shape| flags.get(s.inst).is_none_or(|(l, h)| !l && !h)
    }

    /// Whether shape `s` may be edited (see [`Tangents::editable_mask`]).
    pub(super) fn shape_editable(&self, s: &Shape) -> bool {
        self.editable_mask()(s)
    }

    /// A row's toggle pressed: lock or hide (view settings in the tangents file, not undo
    /// steps; the selection lets go of the shapes they take out of reach), mute or solo (the
    /// mixer's own, an undo step each).
    pub(super) fn canvas_flag(&mut self, i: usize, f: Flag) {
        let Some(t) = self.studio.instruments().get(i).map(|x| x.track) else { return };
        match f {
            Flag::Lock | Flag::Hide => {
                self.projects.toggle_view_flag(t, f == Flag::Hide);
                let usable = self.editable_mask();
                let shapes = &self.canvas.shapes;
                let before = self.view.shape_sel.len();
                self.view.shape_sel.retain(|k| shapes.get(*k).is_some_and(&usable));
                if self.view.shape_sel.len() != before {
                    self.view.anchor_sel = None;
                }
            }
            Flag::Mute => self.mix(super::mixer::MixMsg::Mute(Channel::Inst(i))),
            Flag::Solo => self.mix(super::mixer::MixMsg::Solo(Channel::Inst(i))),
        }
    }

    /// The list, for the canvas's lower left corner (None: no instruments). A row's toggles
    /// (lock, hide, mute, solo) show while the pointer is on it; one that is on shows always.
    /// About where the list is in a canvas `size` big (its rows with their toggles), so a
    /// selection's panel can keep off it (see `tips`).
    pub(super) fn canvas_list_reach(&self, size: iced::Size) -> Option<iced::Rectangle> {
        let insts = self.studio.instruments();
        let rows = insts.len().min(MOST) + usize::from(insts.len() > MOST);
        let longest = (0..insts.len().min(MOST)).map(|i| self.channel_name(Channel::Inst(i)).chars().count()).max()?;
        let (row_h, w) = (22.0, 40.0 + longest as f32 * 7.5 + 4.0 * (TOGGLE + 2.0));
        let h = rows as f32 * row_h + 6.0;
        Some(iced::Rectangle::new(iced::Point::new(0.0, size.height - h), iced::Size::new(GUTTER + 4.0 + w, h)))
    }

    pub(super) fn canvas_list(&self) -> Option<Element<'_, Message>> {
        let insts = self.studio.instruments();
        if insts.is_empty() {
            return None;
        }
        let colors = self.inst_inks();
        let heard = self.heard_instruments();
        let flags = self.inst_flags();
        let active = self.studio.active;
        let mut col = Column::new().spacing(0);
        for (i, inst) in insts.iter().enumerate().take(MOST) {
            let n = self.canvas.shapes.iter().filter(|s| s.inst == i).count();
            let on = i == active;
            let quiet = !heard.get(i).copied().unwrap_or(true);
            let (locked, hidden) = flags.get(i).copied().unwrap_or_default();
            let ink = if on {
                theme::text()
            } else if quiet || hidden {
                theme::text_faint()
            } else {
                theme::text_dim()
            };
            let color = colors.get(i).copied().unwrap_or(theme::text_dim());
            let dot = container(iced::widget::space().width(7).height(7)).style(move |_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(if quiet || hidden { theme::fade(color, 0.4) } else { color })),
                border: iced::Border { radius: 3.5.into(), ..iced::Border::default() },
                ..container::Style::default()
            });
            let name = text(self.channel_name(Channel::Inst(i))).size(theme::TEXT_MD).color(ink).wrapping(text::Wrapping::None);
            let count = text(n.to_string()).size(theme::TEXT_SM).color(theme::text_faint());
            let line = row![dot, name, count].spacing(6).align_y(Alignment::Center);
            let pick = button(line).padding([2, 5]).style(theme::icon_button(on)).on_press(Message::CanvasInst(i));
            let hover = self.view.list_hover == Some(i);
            let (muted, soloed) = (self.studio.muted(inst.track), self.studio.soloed(inst.track));
            let toggles = [
                (Flag::Lock, locked, Icon::Lock, theme::text(), if locked { "unlock shapes" } else { "lock shapes" }),
                (Flag::Hide, hidden, if hidden { Icon::EyeOff } else { Icon::Eye }, theme::text(), if hidden { "show shapes" } else { "hide shapes" }),
                (Flag::Mute, muted, Icon::Mute, theme::mute(), "mute"),
                (Flag::Solo, soloed, Icon::Solo, theme::solo(), "solo"),
            ];
            let mut r = row![pick].spacing(2).align_y(Alignment::Center);
            for (f, lit, glyph, lit_ink, tip) in toggles {
                if !(hover || lit) {
                    r = r.push(iced::widget::space().width(TOGGLE).height(TOGGLE));
                    continue;
                }
                let b = button(container(icon(glyph, GLYPH, if lit { lit_ink } else { theme::text_faint() })).center(Length::Fill))
                    .width(TOGGLE)
                    .height(TOGGLE)
                    .padding(0)
                    .style(theme::icon_button(false))
                    .on_press(Message::CanvasFlag(i, f));
                let tip = container(text(tip).size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
                r = r.push(iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Top).gap(4));
            }
            // Text on the canvas; only the row under the pointer gets a faint backing, so its
            // toggles read over the shapes (the active one has its own, the name's pill).
            let r = container(r).style(move |_: &iced::Theme| container::Style {
                background: hover.then(|| iced::Background::Color(theme::fade(theme::background(), 0.72))),
                border: iced::Border { radius: 6.0.into(), ..iced::Border::default() },
                ..container::Style::default()
            });
            let r = mouse_area(r).on_enter(Message::CanvasListHover(Some(i))).on_exit(Message::CanvasListLeave(i));
            col = col.push(r);
        }
        if insts.len() > MOST {
            col = col.push(
                container(text(format!("+{} more", insts.len() - MOST)).size(theme::TEXT_SM).color(theme::text_faint()))
                    .padding(Padding { left: 18.0, ..Padding::ZERO }),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Projects;
    use crate::model::project::Store;
    use crate::model::shapes::{Anchor, Pt};
    use crate::model::transform::Mods;
    use crate::ui::canvas::CanvasInput;

    fn line(inst: usize, d: f64) -> Shape {
        Shape::new(inst, vec![Anchor::corner(Pt::new(0.0, d)), Anchor::corner(Pt::new(2.0, d))])
    }

    fn app(root: &std::path::Path) -> Tangents {
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        let _ = a.update(Message::SetEditor(crate::state::Editor::Canvas));
        let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
        let _ = a.update(Message::AddInstrument);
        a.edit_shapes("setup", vec![line(0, 0.0), line(1, 2.0)]);
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
        a
    }

    fn click(a: &mut Tangents, t: f64, d: f64) {
        let (x, y) = a.canvas_view().to_screen(Pt::new(t, d));
        let p = iced::Point::new(x, y);
        let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods: Mods::default(), double: false }));
        let _ = a.update(Message::Canvas(CanvasInput::Release { at: p }));
    }

    #[test]
    fn a_locked_or_hidden_instruments_shapes_are_out_of_reach_and_the_flags_are_kept() {
        let root = crate::tempdir::TempDir::new("canvas-flags");
        let mut a = app(&root);
        a.view.shape_sel = vec![0, 1];
        let steps = a.studio.engine.can_undo();
        let _ = a.update(Message::CanvasFlag(1, Flag::Lock));
        assert_eq!(a.view.shape_sel, vec![0], "the selection lets go of it");
        assert_eq!(a.studio.engine.can_undo(), steps);
        click(&mut a, 1.0, 2.0);
        assert!(a.view.shape_sel.is_empty(), "a click passes it over");
        let _ = a.update(Message::SelectAll);
        assert_eq!(a.view.shape_sel, vec![0], "select all too");
        // The knife leaves it whole.
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Knife));
        click(&mut a, 1.0, 2.0);
        assert_eq!(a.canvas.shapes.len(), 2);
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
        // Unlocked, hidden: the same, and it still sounds.
        let _ = a.update(Message::CanvasFlag(1, Flag::Lock));
        let _ = a.update(Message::CanvasFlag(1, Flag::Hide));
        click(&mut a, 1.0, 2.0);
        assert!(a.view.shape_sel.is_empty());
        assert!(a.studio.rendered().iter().any(|r| r.inst == 1), "a hidden instrument is heard");
        a.projects.save(&mut a.studio).unwrap();
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let b = Tangents::with(studio, projects);
        assert_eq!(b.inst_flags(), vec![(false, false), (false, true)], "kept in the tangents file");
        // Shown again: in reach.
        let _ = a.update(Message::CanvasFlag(1, Flag::Hide));
        click(&mut a, 1.0, 2.0);
        assert_eq!(a.view.shape_sel, vec![1]);
    }

    #[test]
    fn mute_and_solo_are_the_mixers_own() {
        let root = crate::tempdir::TempDir::new("canvas-mute");
        let mut a = app(&root);
        let t = a.studio.instruments()[1].track;
        let _ = a.update(Message::CanvasFlag(1, Flag::Mute));
        assert!(a.studio.muted(t));
        let _ = a.update(Message::Mix(crate::app::mixer::MixMsg::Mute(Channel::Inst(1))));
        assert!(!a.studio.muted(t), "the mixer's mute is the same switch");
        let _ = a.update(Message::Undo);
        assert!(a.studio.muted(t), "an undo step each, as in the mixer");
        let _ = a.update(Message::CanvasFlag(0, Flag::Solo));
        assert!(a.studio.soloed(a.studio.instruments()[0].track));
        assert_eq!(a.quiet(), vec![false, true]);
    }
}
