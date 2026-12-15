//! The settings' typography group (look & feel): the typeface, the text size, the base weight,
//! letter spacing and kerning, each applied at once and kept in `prefs.json`; a reset; a small
//! specimen in the three roles. A trial: the owner gets a feel for the typefaces before one is
//! chosen for the beta (see `ui::fonts`, `model::typography`). Only the text changes: rows,
//! paddings and widths stay as they are, so a larger size shows where the layout breaks.

use super::look_feel::LookMsg;
use super::{Message, Tangents};
use crate::model::typography::{Face, SIZE_MAX, SIZE_MIN, Typography, Weight};
use crate::ui::controls;
use crate::ui::menu::caption;
use crate::ui::theme::{self, CAPTION, TEXT_MD, TEXT_SM, Typeset as _};
use iced::widget::{Column, column, container, row, space, text};
use iced::{Alignment, Element, Length};

#[derive(Debug, Clone, PartialEq)]
pub enum TypeMsg {
    Face(Face),
    /// The text size one step up (true) or down.
    Size(bool),
    Weight(Weight),
    Kerning(bool),
    /// All of it at once (look steps).
    Set(Typography),
    Reset,
}

/// What the spacing control says (see `ui::fonts`).
pub const NO_SPACING: &str = "letter spacing: not supported by the text engine yet.";

impl Tangents {
    pub(super) fn type_msg(&mut self, m: TypeMsg) {
        let t = &mut self.look.prefs.typography;
        match m {
            TypeMsg::Face(f) => t.face = f,
            TypeMsg::Size(up) => *t = t.stepped(up),
            TypeMsg::Weight(w) => t.weight = w,
            TypeMsg::Kerning(on) => t.kerning = on,
            TypeMsg::Set(n) => *t = n,
            TypeMsg::Reset => *t = Typography::default(),
        }
        *t = t.clamped();
        theme::install_type(*t);
        self.save_look();
    }

    /// The typography group.
    pub(super) fn typography_section(&self) -> Element<'_, Message> {
        let t = self.look.prefs.typography;
        let installed = crate::ui::fonts::installed();
        let msg = |m: TypeMsg| Message::Look(LookMsg::Type(m));
        let labelled = |label: &'static str, e: Element<'static, Message>| -> Element<'static, Message> {
            row![text(label).type_size(TEXT_SM).color(theme::text_dim()).width(64), e, space().width(Length::Fill)]
                .spacing(8)
                .padding([2, 6])
                .align_y(Alignment::Center)
                .into()
        };
        // Two capsules, one under the other: the four do not fit the dialog's width in one.
        let face_group = |faces: [Face; 2]| {
            controls::group(
                faces.into_iter().map(|f| (f.label().to_string(), t.face == f, (installed.has(f) && t.face != f).then(|| msg(TypeMsg::Face(f))))).collect(),
            )
        };
        let [a, b, c, d] = Face::ALL;
        let faces: Element<'static, Message> = column![face_group([a, b]), face_group([c, d])].spacing(4).into();
        let missing = !installed.has(Face::ClashQuicksand);
        let size = controls::stepper(
            format!("{} %", t.size),
            48.0,
            (t.size > SIZE_MIN).then(|| msg(TypeMsg::Size(false))),
            (t.size < SIZE_MAX).then(|| msg(TypeMsg::Size(true))),
        );
        let weights = controls::group(
            Weight::ALL.into_iter().map(|w| (w.label().to_string(), t.weight == w, (t.weight != w).then(|| msg(TypeMsg::Weight(w))))).collect(),
        );
        let spacing = controls::stepper(format!("{} %", t.spacing), 48.0, None, None);
        let kerning = controls::group(
            [(false, "off"), (true, "on")].into_iter().map(|(v, w)| (w.to_string(), t.kerning == v, (t.kerning != v).then(|| msg(TypeMsg::Kerning(v))))).collect(),
        );
        let reset = row![controls::action("reset typography", (!t.is_default()).then(|| msg(TypeMsg::Reset))), space().width(Length::Fill)];
        let note = |s: &'static str| text(s).type_size(CAPTION).color(theme::text_faint());
        Column::new()
            .spacing(4)
            .push(caption("typography"))
            .push(labelled("font", faces))
            .push(note(if missing { "quicksand, clash display: not installed (assets/fonts-trial)." } else { "clash + quicksand: names and headings in clash display." }))
            .push(labelled("size", size))
            .push(labelled("weight", weights))
            .push(labelled("spacing", spacing))
            .push(note(NO_SPACING))
            .push(labelled("kerning", kerning))
            .push(note("on: the fonts' own kerning (full text shaping). off: today's, unkerned."))
            .push(reset)
            .push(specimen())
            .into()
    }
}

/// The look steps of the look: `theme:<light|dark>` (the look in that mode, its default
/// colours), and the typography: `type:font=quicksand,size=120,weight=medium,spacing=4,kerning=on`
/// (any of them, the others as they are) or `type:reset`. `None` if `name` is neither; false
/// if it does not read.
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    if let Some(m) = name.strip_prefix("theme:") {
        let mode = match m {
            "light" => crate::model::theme::Mode::Light,
            "dark" => crate::model::theme::Mode::Dark,
            _ => return Some(false),
        };
        app.look_msg(LookMsg::Mode(mode));
        return Some(true);
    }
    let v = name.strip_prefix("type:")?;
    let mut t = app.look.prefs.typography;
    if v == "reset" {
        t = Typography::default();
    } else {
        for kv in v.split(',') {
            let Some((k, v)) = kv.split_once('=') else { return Some(false) };
            if !t.set(k.trim(), v.trim()) {
                return Some(false);
            }
        }
    }
    app.type_msg(TypeMsg::Set(t));
    Some(true)
}

/// The specimen: a name, a label and a value in their roles, the alphabet and the digits.
fn specimen<'a>() -> Element<'a, Message> {
    let col = column![
        text("drum sampler · tg-808").type_size(TEXT_MD).font(theme::name()).color(theme::text()),
        text("output · system default").type_size(TEXT_SM).color(theme::text_dim()),
        text("2.00 khz · 132 bpm").type_size(TEXT_MD).font(theme::light()).color(theme::text()),
        text("abcdefghijklmnopqrstuvwxyz 0123456789").type_size(TEXT_SM).color(theme::text_dim()),
    ]
    .spacing(4);
    container(col).padding([8, 10]).width(Length::Fill).style(theme::card).into()
}

#[cfg(test)]
mod tests;
