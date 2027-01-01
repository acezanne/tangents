//! A drum track's two effect chains in the window (the model: `crate::drum_fx`).
//!
//! - The fx tab of a drum track has a small `a | b` switch by its caption: the chain it shows,
//!   and that everything there edits (add, order, bypass, presets, remove). Which one shows is
//!   the view's, per track, not saved. Under the switch a line says which rows the chain has.
//! - A row on b has its name in italics in the drum grid; an alt click on a name moves the row to
//!   the other chain (one undo step). A row the device has no sound for stays where it is.
//! - The chosen pad's header in the inspector has the same choice.
//!
//! A hosted plug-in's rows cannot be split: an alt click does nothing, and b is there but cannot be chosen.

use super::mixer::{Displays, MixMsg};
use super::{Message, Tangents};
use crate::drum_fx::{has, names};
use crate::mixer::Fx;
use crate::model::drums::ROWS;
use crate::model::mix::Channel;
use crate::ui::controls;
use crate::ui::theme;
use crate::ui::theme::Typeset as _;
use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Element, Length};
use soundcraft_engine::model::TrackId;

/// The alt click as the help names it.
pub(super) const ALT_CLICK: &str = if cfg!(target_os = "macos") { "⌥ click" } else { "alt click" };

/// The options' padding (vertical, horizontal): in the fx tab, and in a pad's header.
const PAD: [f32; 2] = [2.0, 9.0];
const HEAD_PAD: [f32; 2] = [0.0, 6.0];

/// Two options, a and b, `on_b` chosen; `b`: b can be. `tips`: under each.
fn a_or_b<'a>(on_b: bool, b: bool, pad: [f32; 2], tips: [String; 2], pick: impl Fn(bool) -> Message) -> Element<'a, Message> {
    let [tip_a, tip_b] = tips;
    let options = vec![("a".to_string(), !on_b, Some(pick(false)), tip_a), ("b".to_string(), on_b, b.then(|| pick(true)), tip_b)];
    controls::group_tipped(options, pad, &[2])
}

impl Tangents {
    /// Whether the panel shows (and edits) chain b of `ch`.
    pub(super) fn shows_chain_b(&self, ch: Channel) -> bool {
        self.studio.channel_track(ch).is_some_and(|t| self.view.chain_b.contains(&t.0) && self.studio.has_chain_b(t))
    }

    /// The effects the panel shows of `ch`: a drum track's chain shown, any other's all.
    pub(super) fn chain_shown(&self, ch: Channel) -> Vec<Fx> {
        self.studio.chain(ch, self.shows_chain_b(ch))
    }

    /// What the effects' displays show, of the chain `ch`'s insert `slot` is on.
    pub(super) fn displays(&self, ch: Channel, slot: usize) -> &Displays {
        if self.studio.on_chain_b(ch, slot) { &self.meters.fx_b } else { &self.meters.fx }
    }

    /// Shows chain b (`b`) or a of `ch` in the panel.
    pub(super) fn show_chain(&mut self, ch: Channel, b: bool) {
        let Some(t) = self.studio.channel_track(ch) else { return };
        self.view.chain_b.retain(|x| *x != t.0);
        if b && self.studio.has_chain_b(t) {
            self.view.chain_b.push(t.0);
        }
    }

    /// The rows of drum track `t` on chain b, to show in its grid (None: it cannot be split).
    pub(super) fn chain_marks(&self, t: TrackId) -> Option<u16> {
        self.studio.has_chain_b(t).then(|| self.studio.rows_b(t))
    }

    /// Row `row` of drum track `t` goes through chain b (`b`) or a: one undo step.
    pub(super) fn set_row_chain(&mut self, t: TrackId, row: usize, b: bool) {
        let now = self.studio.rows_b(t);
        if row >= ROWS.len() || !self.studio.has_chain_b(t) || has(now, row) == b {
            return;
        }
        let r = self.studio.action("row-chain", |s, k| s.set_rows_b(k, t, now ^ (1 << row)));
        self.report(r);
    }

    /// The other chain for row `row` of drum track `t` (not one its device has no sound for).
    pub(super) fn toggle_row_chain(&mut self, t: TrackId, row: usize) {
        if !self.studio.drum_map_of(t).sounds(row) {
            return;
        }
        self.set_row_chain(t, row, !has(self.studio.rows_b(t), row));
    }

    /// The fx tab's head of a drum track: its caption, the switch, and which rows go through the
    /// chain shown (the line is always there, empty and of no height with nothing to say).
    pub(super) fn chain_head(&self, ch: Channel) -> Element<'_, Message> {
        let Some(t) = self.studio.channel_track(ch) else { return space().into() };
        let (can, on_b, rows) = (self.studio.has_chain_b(t), self.shows_chain_b(ch), self.studio.rows_b(t));
        let tips = if can {
            ["chain a: every row that is not on b".to_string(), "chain b: the rows in italics in the drum grid".to_string()]
        } else {
            ["chain a: every row".to_string(), "only tangents' own drum kits have a chain b: a plug-in's rows cannot be split".to_string()]
        };
        let switch = a_or_b(on_b, can, PAD, tips, move |b| Message::Mix(MixMsg::ShowChain(ch, b)));
        let says = match (on_b, can) {
            (true, _) if rows == 0 => format!("no row on b yet: {ALT_CLICK} a row's name in the drum grid to send it here"),
            (true, _) => names(rows).join(" · "),
            (false, true) if rows != 0 => names(!rows).join(" · "),
            (false, false) if rows != 0 => "every row, while a plug-in plays".to_string(),
            _ => String::new(),
        };
        let quiet = says.is_empty();
        let line = container(text(says).type_size(theme::CAPTION).color(theme::text_faint()))
            .height(if quiet { Length::Fixed(0.0) } else { Length::Shrink })
            .clip(quiet);
        let head = row![crate::ui::menu::caption("fx"), space().width(Length::Fill), switch].align_y(Alignment::Center);
        column![head, line].spacing(if quiet { 0 } else { 4 }).width(Length::Fill).into()
    }

    /// The chosen pad's chain, in its header (None: the track cannot be split).
    pub(super) fn pad_chain(&self, t: TrackId) -> Option<Element<'_, Message>> {
        let rows = self.chain_marks(t)?;
        let pad = self.view.pad;
        let name = ROWS.get(pad).copied()?;
        let tips = [format!("{name} goes through effect chain a"), format!("{name} goes through effect chain b")];
        Some(a_or_b(has(rows, pad), true, HEAD_PAD, tips, move |b| Message::Mix(MixMsg::PadChain(t.0, pad, b))))
    }

    /// The screenshot states `drum-chains` (two rows on b, chain a shown with two effects),
    /// `drum-chains-b` (its chain b, with its two), `drum-chains-pad` (a row on b chosen in the
    /// pads), `drum-chains-plugin` (so, but on a plug-in, made up: b cannot be chosen) and
    /// `drum-chains-none` (chain b shown, empty). None: not one of them.
    pub(super) fn look_drum_chains(&mut self, name: &str) -> Option<bool> {
        let state = name.strip_prefix("drum-chains")?;
        let ch = Channel::Drums;
        let t = self.studio.base_drums;
        let _ = self.update(Message::Mix(MixMsg::Tab(ch)));
        if state == "-none" {
            let _ = self.update(Message::Mix(MixMsg::ShowChain(ch, true)));
            self.show_fx_tab();
            return Some(true);
        }
        for (b, plugins) in [(false, ["saturator", "eq_1band"]), (true, ["tg-space", "phaser"])] {
            let _ = self.update(Message::Mix(MixMsg::ShowChain(ch, b)));
            for p in plugins {
                let _ = self.update(Message::Mix(MixMsg::AddFx(p.into())));
            }
        }
        for row in [1, 3, 7] {
            let _ = self.update(Message::Mix(MixMsg::PadChain(t.0, row, true)));
        }
        self.show_chain(ch, state == "-b");
        self.view.fx_open = self.studio.chain(ch, true).first().map(|f| f.slot).into_iter().collect();
        if state == "-pad" {
            self.view.pad = 1;
            let _ = self.update(Message::Insp(super::inspector_tabs::InspMsg::Tab(super::inspector_tabs::InspTab::Sound)));
        }
        if state == "-plugin"
            && let Some(tr) = self.studio.engine.session_mut().track_mut(t)
        {
            tr.instrument = Some(soundcraft_engine::model::Insert::new("clap:none.drums"));
        }
        Some(matches!(state, "" | "-b" | "-pad" | "-plugin"))
    }
}

#[cfg(test)]
mod tests;
