//! "object": a graphics experiment at the bottom of an instrument's inspector. Its pop-out
//! button floats a sample 3D object (see `ui::object3d`) in the middle of the window, over the
//! arrangement, on no ground of its own: spun by dragging, zoomed by the wheel, panned with
//! shift- or right-drag, home again on a double click. A quiet line over it picks the surface
//! (glossy, chrome, glass) and closes it; escape closes it too.
//!
//! UI state only (not saved). The layer is always in the window's stack (nothing while closed),
//! so the stack's shape never changes; its view (turn, zoom) is the widget's own and starts
//! over each time it pops out.
//!
//! Hidden from the interface (the owner's ask, 2026-12-23): the section is shown only once a look
//! step asked for it (`look_object`); nothing in the window leads to it.

use super::{Message, Tangents};
use crate::model::theme::CurveColour;
use crate::ui::icons::{Icon, icon};
use crate::ui::object3d::{self, Material};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Element, Length, Padding};

#[derive(Debug, Default)]
pub struct ObjectState {
    /// The inspector shows the section (look steps only).
    pub shown: bool,
    /// The inspector's section unfolded.
    pub section_open: bool,
    /// The object floating in the window.
    pub open: bool,
    pub material: Material,
}

#[derive(Debug, Clone)]
pub enum ObjMsg {
    /// The section's header: fold or unfold.
    Section,
    /// The pop-out button: float the object, or put it away.
    PopOut,
    Close,
    Material(Material),
}

/// The floating view's share of the window, and its widest.
const SHARE_W: f32 = 0.66;
const SHARE_H: f32 = 0.62;
const MAX_W: f32 = 1180.0;
/// Its quiet line's height.
const BAR_H: f32 = 30.0;

impl Tangents {
    pub(super) fn object_msg(&mut self, m: ObjMsg) {
        let o = &mut self.object;
        match m {
            ObjMsg::Section => o.section_open = !o.section_open,
            ObjMsg::PopOut => o.open = !o.open,
            ObjMsg::Close => o.open = false,
            ObjMsg::Material(k) => o.material = k,
        }
    }

    /// Escape closes the floating object: whether it did.
    pub(super) fn object_escape(&mut self) -> bool {
        std::mem::take(&mut self.object.open)
    }

    /// The inspector's section, on an instrument track (the last thing in the inspector).
    pub(super) fn object_section(&self) -> Option<Element<'_, Message>> {
        if !self.object.shown || !matches!(self.tab(), crate::model::mix::Channel::Inst(_) | crate::model::mix::Channel::Roll(_)) {
            return None;
        }
        let o = &self.object;
        let msg = |m| Message::Object(m);
        let label = row![
            text("object").type_size(theme::CAPTION).color(if o.section_open { theme::text_dim() } else { theme::text_faint() }),
            text("experiment").type_size(theme::CAPTION).color(theme::text_faint()),
        ]
        .spacing(7)
        .align_y(Alignment::Center);
        let chevron = icon(if o.section_open { Icon::ChevronDown } else { Icon::ChevronRight }, 11.0, theme::text_faint());
        let fold = button(row![label, space().width(Length::Fill), chevron].align_y(Alignment::Center))
            .padding([4, 6])
            .width(Length::Fill)
            .style(theme::trigger(false))
            .on_press(msg(ObjMsg::Section));
        let pop = button(icon(Icon::Expand, 11.0, if o.open { theme::text() } else { theme::text_dim() }))
            .padding([4, 6])
            .style(theme::icon_button(o.open))
            .on_press(msg(ObjMsg::PopOut));
        let head = row![fold, pop].spacing(2).align_y(Alignment::Center);
        if !o.section_open {
            return Some(super::panel::unfolding("object", false, column![head].spacing(6)));
        }
        let words = if o.open { "floating in the middle of the window: drag to turn it" } else { "a sample 3d object, drawn live on the gpu" };
        let open = button(
            row![icon(Icon::Expand, 12.0, theme::text_dim()), text(if o.open { "put it away" } else { "pop out" }).type_size(theme::TEXT_SM)]
                .spacing(8)
                .align_y(Alignment::Center),
        )
        .padding([4, 10])
        .style(theme::trigger(o.open))
        .on_press(msg(ObjMsg::PopOut));
        let body = column![text(words).type_size(theme::CAPTION).color(theme::text_faint()), open]
            .spacing(8)
            .padding(Padding { left: 6.0, ..Padding::ZERO });
        Some(super::panel::unfolding("object", true, column![head, body].spacing(6)))
    }

    /// The window's layer for the floating object: nothing while it is put away.
    pub(super) fn object_layer(&self) -> Element<'_, Message> {
        if !self.object.open {
            return space().into();
        }
        let object = object3d::Object {
            material: self.object.material,
            body: theme::curve_ink(CurveColour::Cyan),
            inlay: theme::curve_ink(CurveColour::Pink),
            dark: theme::is_dark(),
        };
        let material = self.object.material;
        iced::widget::responsive(move |size| {
            let w = (size.width * SHARE_W).clamp(200.0, MAX_W);
            let h = (size.height * SHARE_H).max(160.0);
            let view = object3d::view(object, w, h);
            container(column![Self::object_bar(material), view].align_x(Alignment::Center).spacing(2)).center(Length::Fill).into()
        })
        .into()
    }

    /// The quiet line over the object: its name, the surfaces, close.
    fn object_bar<'a>(material: Material) -> Element<'a, Message> {
        let mut r = row![text("object").type_size(theme::CAPTION).color(theme::text_faint()), space().width(6)].spacing(4).align_y(Alignment::Center);
        for k in Material::ALL {
            let on = k == material;
            let b = button(text(k.name()).type_size(theme::CAPTION).color(if on { theme::text() } else { theme::text_dim() }))
                .padding([3, 8])
                .style(theme::menu_item(on))
                .on_press(Message::Object(ObjMsg::Material(k)));
            r = r.push(b);
        }
        let close = button(text("×").type_size(theme::TEXT_SM).color(theme::text_dim()))
            .padding([1, 7])
            .style(theme::menu_item(false))
            .on_press(Message::Object(ObjMsg::Close));
        let r = r.push(space().width(4)).push(close);
        container(r).padding([2, 8]).height(BAR_H).align_y(Alignment::Center).style(theme::popover).into()
    }

    /// The look-only instance's steps: `object` (the section open and the object out),
    /// `object:<glossy|chrome|glass>` (so, in that surface), `object-section` (the section only).
    pub(super) fn look_object(&mut self, what: &str) -> bool {
        self.object.shown = true;
        self.object.section_open = true;
        if what == "object-section" {
            return true;
        }
        self.object.open = true;
        if let Some(k) = what.strip_prefix("object:") {
            match Material::ALL.into_iter().find(|m| m.name() == k) {
                Some(m) => self.object.material = m,
                None => return false,
            }
        }
        true
    }
}
