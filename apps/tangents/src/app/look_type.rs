//! The settings' typography group (look & feel): the typeface, the text size, the base weight,
//! letter spacing and kerning, each applied at once and kept in `prefs.json`; a reset; a small
//! specimen in the three roles. A trial: the owner gets a feel for the typefaces before one is
//! chosen for the beta (see `ui::fonts`, `model::typography`). Only the text changes: rows,
//! paddings and widths stay as they are, so a larger size shows where the layout breaks.

use super::look_feel::LookMsg;
use super::settings_panel as sp;
use super::{Message, Tangents};
use crate::model::typography::{Face, SIZE_MAX, SIZE_MIN, Typography, Weight};
use crate::ui::controls;
use crate::ui::theme::{self, TEXT_MD, TEXT_SM, Typeset as _};
use iced::widget::{Column, column, container, text};
use iced::{Element, Length};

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

    /// The typography group: folded by default (its heading a disclosure); open, the face, size,
    /// weight, spacing and kerning on the settings' grid, a reset and the specimen.
    pub(super) fn typography_section(&self) -> Element<'_, Message> {
        let open = self.look.type_open;
        let fold = sp::disclosure("typography", open, Message::Look(LookMsg::TypeFold));
        if !open {
            return super::panel::unfolding("look.type", false, column![fold]);
        }
        let t = self.look.prefs.typography;
        let installed = crate::ui::fonts::installed();
        let msg = |m: TypeMsg| Message::Look(LookMsg::Type(m));
        // Capsules one under the other: they do not fit the dialog's width in one.
        let face_group = |faces: &[Face]| {
            controls::group_sm(
                faces.iter().map(|&f| (f.label().to_string(), t.face == f, (installed.has(f) && t.face != f).then(|| msg(TypeMsg::Face(f))))).collect(),
                sp::SMALL,
            )
        };
        let (paired, whole) = Face::ALL.split_at(4);
        let faces: Element<'static, Message> = Column::with_children(paired.chunks(2).chain(whole.chunks(3)).map(face_group)).spacing(4).into();
        let missing = installed.missing();
        let note = if missing.is_empty() {
            "clash + quicksand: names and headings in clash display.".to_string()
        } else {
            format!("{}: not installed (assets/fonts-trial).", missing.join(", "))
        };
        let size = controls::stepper(
            format!("{} %", t.size),
            48.0,
            (t.size > SIZE_MIN).then(|| msg(TypeMsg::Size(false))),
            (t.size < SIZE_MAX).then(|| msg(TypeMsg::Size(true))),
        );
        let weights = controls::group_sm(
            Weight::ALL.into_iter().map(|w| (w.label().to_string(), t.weight == w, (t.weight != w).then(|| msg(TypeMsg::Weight(w))))).collect(),
            sp::SMALL,
        );
        let spacing = controls::stepper(format!("{} %", t.spacing), 48.0, None, None);
        let kerning = controls::group_sm(
            [(false, "off"), (true, "on")].into_iter().map(|(v, w)| (w.to_string(), t.kerning == v, (t.kerning != v).then(|| msg(TypeMsg::Kerning(v))))).collect(),
            sp::SMALL,
        );
        let rows = Column::new()
            .spacing(sp::ROW_GAP)
            .push(sp::setting("font", faces))
            .push(sp::note(note))
            .push(sp::setting("size", size))
            .push(sp::setting("weight", weights))
            .push(sp::setting("spacing", spacing))
            .push(sp::note(NO_SPACING))
            .push(sp::setting("kerning", kerning))
            .push(sp::note("on: the fonts' own kerning (full text shaping). off: unkerned."))
            .push(sp::inset(controls::action_sm("reset typography", (!t.is_default()).then(|| msg(TypeMsg::Reset)), sp::SMALL)))
            .push(sp::inset(specimen()));
        super::panel::unfolding("look.type", true, column![fold, rows].spacing(sp::ROW_GAP + 4.0))
    }
}

/// The look steps of the look: `glow:<x>,<y>` (the welcome glow pad), `theme:<light|dark>` (the look in that mode, its default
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
    if let Some(v) = name.strip_prefix("glow:") {
        // `glow:<x>,<y>`: the welcome glow pad at that place (-1 … 1 each way).
        let at = v.split_once(',').and_then(|(x, y)| Some((x.trim().parse::<f32>().ok()?, y.trim().parse::<f32>().ok()?)));
        let Some((x, y)) = at else { return Some(false) };
        app.look_msg(LookMsg::Glow(crate::ui::glow_pad::PadInput::Move(crate::model::theme::GlowPos::of(x, y))));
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
