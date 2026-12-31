//! The inspector's rows and their headers, and the hotspots panel (see `hotspots`).
//!
//! A row: a header one text line high (its words at the left, a hairline to the right through
//! the words' middle, then the row's own buttons, the flame and the chevron) over its controls.
//! The same row, built for the hotspots panel, sends its controls' messages through
//! `HotMsg::Via` (its channel's), and folds there on its own.

use crate::ui::theme::Typeset as _;
use super::{PANE_CHROME, SYNTH_FADER_H, Tangents, hang, param_fader};
use crate::app::basics::Path;
use crate::app::bind::{knob_press, pad_press};
use crate::app::contraption::Seat;
use crate::app::hotspots::{HotMsg, RowKind, row_key, via};
use crate::app::mixer::{MixMsg, Target};
use crate::app::{Message, Part};
use crate::model::drums::{DRUM_SAMPLER, ROWS};
use crate::model::mix::Channel;
use crate::studio::SYNTH;
use crate::ui::controls;
use crate::ui::flame::{Flame, flame};
use crate::ui::chevron;
use crate::ui::icons::{Icon, icon};
use crate::ui::knob::KnobEvent;
use crate::ui::menu::caption;
use crate::ui::pads;
use crate::ui::synth_pane::{WAVES, readout};
use crate::ui::theme::{self, TEXT_SM};
use crate::app::panel::{WAVE_GAP, WAVE_LABEL};
use iced::widget::{Column, Row, button, column, container, row, space, text, tooltip};
use iced::{Alignment, Element, Length, Padding};
use soundcraft_dsp::PluginInfo;
use soundcraft_engine::model::TrackId;

/// tg-basics' side switch's dot (see [`Tangents::basics_sides`]).
const DOT: f32 = 4.0;
/// Between a row's header and its controls, and between rows.
const HEAD_GAP: f32 = 4.0;
const ROW_GAP: f32 = 8.0;
/// A header's line, tall enough to hit: all of it but its buttons folds the row.
const HEAD_H: f32 = 20.0;
/// The header's glyphs (the flame, the chevron) and the room round them.
const HEAD_GLYPH: f32 = 11.0;
const HEAD_PAD: f32 = 2.0;
/// The room round an effect's switch's light that switches it too.
const SWITCH_PAD: f32 = 5.0;
/// The drum sampler's pad level fader's width and height.
const PAD_W: f32 = 18.0;
/// A line of lying sliders or switches in tg-synth's rows.
const LINE_H: f32 = 22.0;

/// Whose rows are built, and where: `ch`'s (its track `track`, its instrument's automated
/// parameters), in its inspector or in the hotspots panel (`hot`).
pub(in crate::app) struct Scope {
    pub ch: Channel,
    pub track: TrackId,
    pub automated: Vec<String>,
    pub hot: bool,
}

/// A tooltip in the panel's style.
fn tip<'a>(e: impl Into<Element<'a, Message>>, words: &'static str) -> Element<'a, Message> {
    let t = container(text(words).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
    tooltip(e, t, tooltip::Position::Bottom).gap(4).into()
}

/// A header's hairline: across the room left, through the middle of the words.
fn hairline<'a>() -> Element<'a, Message> {
    // One point under the box's middle: the middle of the lowercase words.
    let line = container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line()));
    container(line).padding(Padding { top: 1.0, ..Padding::ZERO }).width(Length::Fill).into()
}

/// A header's small glyph button.
fn glyph<'a>(g: Element<'a, Message>, m: Message) -> Element<'a, Message> {
    button(container(g).center(HEAD_GLYPH)).padding(HEAD_PAD).style(theme::icon_button(false)).on_press(m).into()
}

/// A row's header: `lead` (its words, or an effect's switch and name), a hairline, `extras`, the
/// flame (`hot`: lit) and the chevron (`open`), and under them, folded, its line (`under`: see
/// `summary`). Wherever none of its buttons is, a click sends `fold`.
/// (A chain's row is dragged by its first two parts: see `ui::fx_chain`, which reads this shape.)
pub(in crate::app) fn row_head<'a>(
    lead: Element<'a, Message>,
    extras: Vec<Element<'a, Message>>,
    key: String,
    hot: bool,
    open: bool,
    fold: Message,
    under: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let chevron = chevron::fold(&key, open, HEAD_GLYPH, theme::text_dim());
    let f = flame(if hot { Flame::On } else { Flame::Off(theme::text_faint()) }, HEAD_GLYPH);
    let f = tip(glyph(f, Message::Hot(HotMsg::Flame(key))), if hot { "remove from hotspots" } else { "add to hotspots" });
    let chevron = tip(container(container(chevron).center(HEAD_GLYPH)).padding(HEAD_PAD), if open { "collapse" } else { "expand" });
    let mut r = row![lead, hairline()].spacing(6).height(HEAD_H).align_y(Alignment::Center);
    for e in extras {
        r = r.push(e);
    }
    let bar = column![r.push(row![f, chevron].spacing(0))].push(under);
    // The glyphs' grounds hang into the margin: the chevron's glyph on the inspector's edge.
    hang(button(bar).padding(0).width(Length::Fill).style(theme::bare).on_press(fold), 0.0, HEAD_PAD)
}

/// A header's words.
fn words<'a>(s: String) -> Element<'a, Message> {
    text(s).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None).into()
}

impl Tangents {
    /// `ch`'s scope: in its inspector, or in the hotspots panel (`hot`).
    pub(in crate::app) fn scope(&self, ch: Channel, hot: bool) -> Scope {
        let track = self.studio.channel_track(ch).unwrap_or(self.studio.synth);
        // (The room's document's: see `piano_room::doc`.)
        let automated = if track == self.studio.synth && !self.room_scoped() { self.automated.clone() } else { self.studio.automated(track) };
        Scope { ch, track, automated, hot }
    }

    /// Rows `kinds` of `s`, one under the other.
    /// The drum pads' levels and the chosen pad's panel go as one: the pads' line across closes
    /// the panel's top (see [`Tangents::drum_pad_well`]).
    pub(in crate::app) fn inspector_rows(&self, s: &Scope, kinds: &[RowKind]) -> Element<'_, Message> {
        self.rows_after(Column::new(), s, kinds).into()
    }

    /// Rows `kinds` of `s` under what `c` has.
    pub(in crate::app) fn rows_after<'a>(&'a self, c: Column<'a, Message>, s: &Scope, kinds: &[RowKind]) -> Column<'a, Message> {
        let mut c = c.spacing(ROW_GAP);
        let mut i = 0;
        while let Some(k) = kinds.get(i) {
            let next = kinds.get(i + 1);
            if matches!(k, RowKind::DrumLevels) && matches!(next, Some(RowKind::DrumPad)) {
                let lidded = self.row_open(s, k);
                c = c.push(column![self.row(s, k), self.drum_pad_well(s, lidded)]);
                i += 2;
            } else {
                c = c.push(if matches!(k, RowKind::DrumPad) { self.drum_pad_well(s, false) } else { self.row(s, k) });
                i += 1;
            }
        }
        c.width(Length::Fill)
    }

    /// The chosen drum pad's row on the secondary background, a padded panel; `lidded`: the
    /// pads' line across just over it closes its top (square corners there).
    fn drum_pad_well(&self, s: &Scope, lidded: bool) -> Element<'_, Message> {
        container(self.row(s, &RowKind::DrumPad))
            .padding(Padding { top: 8.0, bottom: theme::WELL_PAD, left: theme::WELL_PAD, right: theme::WELL_PAD })
            .width(Length::Fill)
            .style(theme::secondary_well(lidded))
            .into()
    }

    /// Whether row `kind` of `s` is open (its controls shown).
    fn row_open(&self, s: &Scope, kind: &RowKind) -> bool {
        self.row_fold(s, kind).0
    }

    /// Row `kind` of `s`: whether it is open, and the message that folds it.
    fn row_fold(&self, s: &Scope, kind: &RowKind) -> (bool, Message) {
        let key = row_key(&self.chan_key(s.ch), kind);
        let meta = &self.projects.meta;
        match kind {
            _ if s.hot => (!meta.hot_folded.contains(&key), Message::Hot(HotMsg::HotFold(key))),
            RowKind::Fx(slot, _) => (self.fx_shown_open(s.ch, *slot), Message::Mix(MixMsg::Expand(*slot))),
            RowKind::Aux(n) => (self.view.aux_open == Some(*n), Message::Mix(MixMsg::ExpandAux(*n))),
            _ => (!meta.rows_folded.contains(&key), Message::Hot(HotMsg::Fold(key))),
        }
    }

    /// A row: its header and, open, its controls.
    pub(super) fn row<'a>(&'a self, s: &Scope, kind: &RowKind) -> Element<'a, Message> {
        let key = row_key(&self.chan_key(s.ch), kind);
        let key_at = key.clone();
        let name = format!("{}{key}", if s.hot { "hot." } else { "" });
        let hot = self.is_hot(&key);
        let (open, fold) = self.row_fold(s, kind);
        let (ch, hot_row) = (s.ch, s.hot);
        let wrap = move |e: Element<'a, Message>| -> Element<'a, Message> { if hot_row { e.map(move |m| via(ch, m)) } else { e } };
        let (lead, extras) = self.row_lead(s, kind);
        let under = (!open).then(|| self.summary_line(s, kind));
        let head = row_head(wrap(lead), extras.into_iter().map(wrap).collect(), key, hot, open, fold, under);
        let mut col = column![head].spacing(HEAD_GAP).width(Length::Fill);
        // Its controls' messages say which row they came from (auto-automate's lane opens
        // under it); the lane's slot is always there, closed (see `autoauto`).
        if open {
            let at = crate::app::autoauto::RowAt { key: key_at, hot: s.hot, ch: s.ch };
            let slot = self.auto_slot(&at);
            let body = wrap(self.row_body(s, kind)).map(move |m| Message::InRow(at.clone(), Box::new(m)));
            col = col.push(column![body, slot].spacing(0));
        }
        // An effect's output parts it from the next.
        let out = match kind {
            RowKind::Fx(slot, _) => Some((s.ch, *slot)),
            RowKind::Aux(n) => Some((Channel::Aux(*n), 0)),
            _ => None,
        };
        if let Some((ch, slot)) = out {
            let level = self.studio.channel_track(ch).map(|t| self.meters.fx_out(t, slot)).unwrap_or_default();
            col = col.push(self.level_line(level, ch, "output"));
        }
        super::unfolding(name, open, col)
    }

    /// A header's left part and its own buttons (an effect's switch, gamepad and bin; an aux's
    /// chooser and bin).
    fn row_lead(&self, s: &Scope, kind: &RowKind) -> (Element<'_, Message>, Vec<Element<'_, Message>>) {
        match kind {
            RowKind::Fx(slot, plugin) => {
                let slot = *slot;
                // tg-basics' send side (see `basics::Path`): its switch, bypass and bin act on
                // the side shown.
                let sends = self.basics_sends(s.ch, slot);
                let send = sends && self.basics_path(s.ch, slot) == Path::Send;
                let bypass = if send {
                    self.studio.fx_param(s.ch, slot, "send.bypass").unwrap_or(0.0) >= 0.5
                } else {
                    self.studio.insert(s.ch, slot).is_some_and(|i| i.bypass)
                };
                let name = if send { format!("{} · send", self.fx_name(plugin)) } else { self.fx_name(plugin) };
                // Among the hotspots, which show no switch, one on a drum track's chain b says so.
                let name = if s.hot && self.studio.on_chain_b(s.ch, slot) { format!("{name} · b") } else { name };
                let press = if send { Message::Mix(MixMsg::BasicsSet(s.ch, slot, "send.bypass", if bypass { 0.0 } else { 1.0 })) } else { Message::Mix(MixMsg::Bypass(slot)) };
                let lit = if send { self.channel_color(Channel::Aux(0)) } else { theme::accent() };
                // Its on/off switch is the light alone (lit: it plays; hollow: bypassed); its
                // name folds it, as the rest of the header.
                let switch = button(controls::led(!bypass, lit, true)).padding(SWITCH_PAD).style(controls::toggle_style(!bypass)).on_press(press);
                let name = text(name).type_size(TEXT_SM).color(if bypass { theme::text_faint() } else { theme::text() }).wrapping(text::Wrapping::None);
                let title = row![tip(switch, if bypass { "switch on" } else { "switch off" }), name].spacing(1).align_y(Alignment::Center);
                let mut extras = Vec::new();
                if sends {
                    extras.push(self.basics_sides(s.ch, slot));
                }
                // tg-stack's tuner: its row opens under the header.
                if plugin == soundcraft_dsp::plugins::stack::STACK_INFO.id {
                    let open = self.view.tuners.contains(&(s.ch, slot));
                    let fork = icon(Icon::Fork, HEAD_GLYPH, if open { theme::text() } else { theme::text_faint() });
                    let b = button(container(fork).center(HEAD_GLYPH))
                        .padding(HEAD_PAD)
                        .style(theme::icon_button(open))
                        .on_press(Message::Mix(MixMsg::Tuner(s.ch, slot)));
                    extras.push(tip(b, if open { "close the tuner" } else { "tuner: the note going into the amp" }));
                }
                // (A hosted plug-in's is on its control panel.)
                if let Some(pad) = self.pad_icon(s.ch, slot).filter(|_| !soundcraft_mix::is_third_party(plugin)) {
                    extras.push(pad);
                }
                // On the send side the bin takes that side back to its defaults (the insert, and
                // the channel's side, stay).
                let bin = glyph(icon(Icon::Trash, HEAD_GLYPH, theme::text_faint()), Message::Mix(if send { MixMsg::BasicsResetSend(s.ch, slot) } else { MixMsg::RemoveFx(slot) }));
                extras.push(if send { tip(bin, "send side back to its defaults") } else { bin });
                (hang(title, SWITCH_PAD, 0.0), extras)
            }
            RowKind::Aux(n) => {
                let bin = glyph(icon(Icon::Trash, HEAD_GLYPH, theme::text_faint()), Message::Mix(MixMsg::ClearAux(*n)));
                (self.aux_lead(*n), vec![bin])
            }
            RowKind::NoiseDeck => {
                // The gamepad icon: the panel holds the pad (see `pad_map`).
                let extras = self.pad_icon(s.ch, crate::app::pad_map::INST_SLOT).into_iter().collect();
                (words(kind.words().to_string()), extras)
            }
            // Its gamepad icon, as an effect's.
            RowKind::Plate => {
                let extras = self.pad_icon(s.ch, crate::app::pad_map::INST_SLOT).into_iter().collect();
                (words(kind.words().to_string()), extras)
            }
            RowKind::PopStick => (words(kind.words().to_string()), vec![self.pop_out_button(s.track)]),
            RowKind::DrumPad => {
                let pad = ROWS.get(self.view.pad).copied().unwrap_or("bd");
                let info = soundcraft_dsp::plugin_info(DRUM_SAMPLER);
                let full = info.and_then(|i| i.param(&format!("{pad}_level"))).map_or(pad, |p| p.name.trim_end_matches(" Level"));
                (words(format!("{pad} · {}", full.to_lowercase())), self.pad_chain(s.track).into_iter().collect())
            }
            RowKind::Plugin => {
                let id = self.studio.instrument(s.track);
                let name = id.as_deref().and_then(soundcraft_dsp::plugin_info).map_or_else(|| "sound".into(), |i| i.name.to_lowercase());
                (words(name), Vec::new())
            }
            k => (words(k.words().to_string()), Vec::new()),
        }
    }

    /// tg-basics' `channel · send` switch: which side its controls show and edit (see
    /// `basics::Path`). A dot after the side not shown while that side does something (the
    /// send's in the auxes' colour); its room is always kept.
    fn basics_sides(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        let shown = self.basics_path(ch, slot);
        let side = |p: Path, label: &'static str| -> Element<'_, Message> {
            let on = shown == p;
            let busy = !on && self.basics_active(ch, slot, p);
            let colour = if p == Path::Send { self.channel_color(Channel::Aux(0)) } else { self.channel_color(ch) };
            let dot = container(space()).width(DOT).height(DOT).style(move |_| container::Style {
                background: busy.then_some(iced::Background::Color(colour)),
                border: iced::Border { radius: (DOT / 2.0).into(), ..iced::Border::default() },
                ..container::Style::default()
            });
            let words = text(label).type_size(theme::CAPTION).wrapping(text::Wrapping::None);
            button(row![words, dot].spacing(3).align_y(Alignment::Center))
                .padding([0, 5])
                .style(controls::option_style(on))
                .on_press(Message::Mix(MixMsg::BasicsPath(ch, slot, p)))
                .into()
        };
        let line = container(space()).width(1).height(9).style(theme::hairline(theme::line_strong()));
        let sides = container(row![side(Path::Channel, "channel"), line, side(Path::Send, "send")].align_y(Alignment::Center)).padding(1).style(controls::capsule);
        tip(sides, "channel: the channel's own sound · send: only what it sends to the auxes")
    }

    /// An effect's name: a built-in's, or the scanned plugin's.
    pub(super) fn fx_name(&self, plugin: &str) -> String {
        soundcraft_dsp::plugin_info(plugin).map_or_else(
            || self.hosted_fx.iter().find(|p| p.id == plugin).map_or_else(|| "plugin".into(), |p| p.name.to_lowercase()),
            |i| i.name.to_lowercase(),
        )
    }

    /// A row's controls.
    fn row_body(&self, s: &Scope, kind: &RowKind) -> Element<'_, Message> {
        let info = self.studio.instrument(s.track).as_deref().and_then(soundcraft_dsp::plugin_info);
        match kind {
            RowKind::SynthPads | RowKind::Osc | RowKind::Envs => match info {
                Some(info) if info.id == SYNTH => self.synth_row(info, s, kind),
                _ => space().into(),
            },
            RowKind::PianoPads | RowKind::Touch => match info {
                Some(info) => self.piano_row(info, s, kind),
                None => space().into(),
            },
            RowKind::MidSound | RowKind::MidPads | RowKind::MidShape => match info {
                Some(info) => self.mid_row(info, s, kind),
                None => space().into(),
            },
            RowKind::NoiseDeck | RowKind::NoiseUnder => match info {
                Some(info) => self.noise_row(info, s, kind),
                None => space().into(),
            },
            RowKind::PopStick | RowKind::PopPlate | RowKind::PopPickup | RowKind::PopPlay => match info {
                Some(info) => self.pop_row(info, s, kind),
                None => space().into(),
            },
            RowKind::Plate | RowKind::Workshop => self.contraption(Seat { ch: s.ch, slot: None }),
            RowKind::Plugin => match (s.ch, info) {
                (Channel::Drums | Channel::DrumTrack(_), Some(info)) => self.generic(info, |p| self.studio.param_of(s.track, p.id), Target::Drums, s.ch),
                (Channel::Drums | Channel::DrumTrack(_), None) => self.hosted_note_of(s.track, Part::Drums),
                _ => self.hosted_note_of(s.track, Part::Synth),
            },
            RowKind::DrumLevels => self.drum_levels(s),
            RowKind::DrumPad => self.drum_pad(s),
            RowKind::Channels => self.submixer(s.track).unwrap_or_else(|| space().into()),
            RowKind::Playback => self.playback(s.track),
            RowKind::Fx(slot, _) => self.fx_body(s.ch, *slot),
            RowKind::Aux(n) => self.aux_body(*n),
        }
    }

    /// The built-in synth's rows: its two pads (the filter: cutoff across, resonance up; its
    /// envelope: amount across, attack up) between glide and velocity, under them the filter's
    /// type and slope and the ladder's drive, the voice (poly or mono), the oscillators (the
    /// waves; pitch, detune, mix, level; the sub and the drift), the two envelopes side by side
    /// (each its shape over a, d, s, r). The grid's faders on one column grid.
    fn synth_row(&self, info: &'static PluginInfo, s: &Scope, kind: &RowKind) -> Element<'_, Message> {
        use crate::ui::synth_pads::{self, Which};
        let head = self.player.position();
        let automated = |id: &str| s.automated.iter().any(|a| a == id);
        let value = |id: &str| {
            let p = info.param(id)?;
            // An automated parameter shows what sounds at the playhead (it follows playback).
            let v = if automated(id) { self.studio.sounding(s.track, id, head) } else { self.studio.param_of(s.track, id) }.unwrap_or(p.default);
            Some(self.moved_or(&knob_press(self.inst_axes(s.ch, &[p.id])), 0, v))
        };
        let ink = self.channel_color(s.ch);
        let travel = |id: &str| info.param(id).map_or(0.5, |p| p.to_normalized(value(id).unwrap_or(p.default)));
        // A switch's own setting (what it is driven to shows on the switch itself).
        let picked = |id: &str| value(id).unwrap_or(0.0).round() as usize;
        // One column grid: eight columns across the inspector (four a half).
        let inner = self.pane_w() - PANE_CHROME - 10.0;
        let cw = ((inner - pads::PAD_GAP) / 8.0).floor();
        let in_lane = |id: &str| s.track == self.studio.synth && self.view.lane_param == id;
        // A fader on the grid (`beside`: none), or beside pads that side (see `pads::flanked`).
        let fader_at = |id: &'static str, label: &str, beside: Option<f32>| -> Element<'_, Message> {
            let Some(p) = info.param(id) else { return space().width(cw).into() };
            let v = value(id).unwrap_or(p.default);
            let mut f = param_fader(p, v, label);
            f.automated = automated(id);
            f.in_lane = in_lane(id);
            match beside {
                Some(side) => {
                    f.width = super::CHOP_FADER_W;
                    pads::fit_beside(&mut f, side);
                }
                None => (f.width, f.height) = (cw, SYNTH_FADER_H),
            }
            self.bound_fader(self.inst_axes(s.ch, &[id]), None, f, move |input| Message::Knob(KnobEvent { id, input }))
        };
        let fader = |id: &'static str, label: &str| fader_at(id, label, None);
        let faders = |ids: &[(&'static str, &str)]| ids.iter().fold(Row::new(), |r, (id, label)| r.push(fader(id, label)));
        // One lying in a line of its own: its name, the slider, its value.
        let lying = |id: &'static str, words: &'static str| -> Element<'_, Message> {
            let Some(b) = self.binding(self.inst_axes(s.ch, &[id]), id, Some(words)) else { return space().into() };
            let look = crate::app::bind::SliderLook { label_w: 28.0, lead: 0.0, value_w: 30.0, height: LINE_H, gap: 6.0, cut: false, stacked: false };
            self.bound_hslider(&b, None, look)
        };
        fn halves<'a>(a: Element<'a, Message>, b: Element<'a, Message>) -> Element<'a, Message> {
            row![container(a).width(Length::FillPortion(1)), container(b).width(Length::FillPortion(1))].spacing(pads::PAD_GAP).into()
        }
        match kind {
            RowKind::SynthPads => {
                let side = self.pad_side(true);
                let pad = |which: Which| {
                    let axes = self.inst_axes(s.ch, &which.ids());
                    let press = pad_press(axes.clone());
                    let (x, y) = self.synth_pad_in(s.track, &s.automated, which, &press);
                    let auto = which.ids().iter().any(|id| automated(id));
                    let route = self.pad_glide(&press, (x, y));
                    let pad = synth_pads::Pad {
                        which,
                        x,
                        y,
                        poles: match (picked("filter_type"), picked("filter_slope")) {
                            (0, 0) => synth_pads::Poles::Two,
                            (0, _) => synth_pads::Poles::Four,
                            (_, slope) => synth_pads::Poles::Ladder { steep: slope > 0 },
                        },
                        decay: travel("filter_decay"),
                        sustain: travel("filter_sustain"),
                        ink,
                        automated: auto,
                        route,
                    };
                    let [a, b] = which.ids();
                    let say = |id: &str| info.param(id).map(|p| readout(p, p.from_normalized(if id == a { x } else { y }))).unwrap_or_default();
                    let values = (say(a), say(b));
                    let pad = self.bound_pad(axes, None, |on| synth_pads::view(pad, on), move |i| Message::SynthPad(which, i));
                    pads::cell(Some(which.name()), pad, values, side)
                };
                // Glide left of the pads, velocity right of them (as tg-basics' compress and
                // modulate row: `pads::flanked`).
                let glide = tip(fader_at("glide", "glide", Some(side)), "glide: each note slides\nfrom the pitch before it");
                let vel = fader_at("velocity", "vel", Some(side));
                let pads = pads::flanked(pads::inner(self.pane_w()), side, glide, pad(Which::Filter), pad(Which::Env), vel);
                // Under them in one line the filter's type and slope, and in another the ladder's
                // drive (the clean filter has none, and takes no room for it).
                let kind = self.synth_switch(s, "filter_type", &["clean", "ladder"], picked("filter_type"));
                let kind = tip(kind, "clean: a plain filter that adds nothing\nladder: saturates, keeps its low end, and\nsings by itself at full resonance");
                let slope = self.synth_switch(s, "filter_slope", &["12", "24 db"], picked("filter_slope"));
                let slope = tip(slope, "how steeply the filter falls above\nits cutoff, in decibels an octave");
                let mut under = column![row![kind, slope].spacing(8).align_y(Alignment::Center).height(LINE_H)].spacing(4);
                if picked("filter_type") > 0 {
                    under = under.push(lying("drive", "how hard the ladder is fed"));
                }
                column![pads, under].spacing(4).into()
            }
            RowKind::Osc => {
                // The voice (poly or mono) over the waves at the left, pitch, detune, mix and level at the right.
                // (Its left edge the waves', after their labels.)
                let voice = tip(
                    self.synth_switch(s, "voice", &["poly", "mono"], picked("voice")),
                    "poly: chords, a voice a note\nmono: one note at a time; a note\nplayed while one is held slides\nto it with no new attack, and\nletting it go returns to the held one",
                );
                let voice = container(voice).padding(Padding { left: WAVE_LABEL + WAVE_GAP, ..Padding::ZERO });
                let mut waves = Column::new().spacing(4).push(voice);
                for (id, label) in WAVES {
                    if let Some(p) = info.param(id) {
                        waves = waves.push(self.waves(p, label, s.track));
                    }
                }
                let main = halves(
                    container(waves).height(SYNTH_FADER_H).center_y(SYNTH_FADER_H).into(),
                    faders(&[("osc2_semitones", "pitch"), ("osc2_detune", "detune"), ("osc_mix", "mix"), ("level", "level")]).into(),
                );
                // Under them what thickens them: the sub and the drift, lying.
                let sub = lying("sub", "a square wave an octave\nunder the first oscillator");
                let drift = lying("drift", "pitch and cutoff wander a little,\neach note its own way");
                column![main, halves(sub, drift)].spacing(4).into()
            }
            _ => {
                let env = |title: &'static str, ids: [&'static str; 4]| -> Element<'_, Message> {
                    let adsr = crate::ui::adsr::Shape { adsr: ids.map(travel), ink };
                    column![
                        caption(title),
                        container(crate::ui::adsr::view(adsr)).width(4.0 * cw),
                        faders(&[(ids[0], "a"), (ids[1], "d"), (ids[2], "s"), (ids[3], "r")])
                    ]
                    .spacing(3)
                    .into()
                };
                halves(
                    env("filter env", ["filter_attack", "filter_decay", "filter_sustain", "filter_release"]),
                    env("amp env", ["amp_attack", "amp_decay", "amp_sustain", "amp_release"]),
                )
            }
        }
    }

    /// One of tg-synth's switches in words ("poly | mono", the filter's), parameter `id`, as a
    /// bound choice (the move menu, pick mode, a stepped lane under its row, controllers, its
    /// driven mark); `own` is its own setting.
    fn synth_switch(&self, s: &Scope, id: &'static str, modes: &'static [&'static str], own: usize) -> Element<'_, Message> {
        self.bound_segments(
            self.inst_axes(s.ch, &[id]),
            None,
            move |driven, pick| {
                let options = modes.iter().enumerate().map(|(i, m)| (m.to_string(), i == driven.unwrap_or(own), Some(pick(i)))).collect();
                let marks: Vec<controls::Mark> = (0..modes.len())
                    .map(|i| match driven {
                        Some(d) if d == i => controls::Mark::Driven,
                        Some(_) if i == own => controls::Mark::Own,
                        _ => controls::Mark::None,
                    })
                    .collect();
                controls::group_marked(options, [2.0, 8.0], &marks)
            },
            move |i| Message::Choice(id, i as f32),
        )
    }

    /// The drum sampler's levels: a level fader per pad under its mute.
    fn drum_levels(&self, s: &Scope) -> Element<'_, Message> {
        let Some(info) = soundcraft_dsp::plugin_info(DRUM_SAMPLER) else { return space().into() };
        let (mutes, own) = (self.row_mutes_heard(s.track), self.studio.row_mutes_of(s.track));
        let pink = theme::track_ink(self.drum_color(s.track));
        // Each pad's hit mark: its track lit up to its level as it sounds (see `pad_glow`).
        let glow = self.pad_glow(s.track, ROWS.len());
        let mut r = Row::new().spacing(0);
        // Under the levels a dot per pad, as the mixer's tabs: the chosen pad's lit in the accent,
        // its line dropping to the line across, and its panel (the next row) under that.
        let mut tabs = Row::new().spacing(0);
        let chosen = theme::accent();
        for (row_i, name) in ROWS.iter().enumerate() {
            let Some(p) = info.param(&format!("{name}_level")) else { continue };
            let muted = mutes.get(row_i).copied().unwrap_or(false);
            let v = self.studio.param_of(s.track, p.id).unwrap_or(p.default);
            let v = self.moved_or(&knob_press(self.inst_axes(s.ch, &[p.id])), 0, v);
            let mut f = param_fader(p, v, name);
            f.color = pink;
            f.width = PAD_W;
            f.height = 92.0;
            f.dim = muted;
            f.chosen = self.view.pad == row_i;
            f.readout = format!("{v:+.0}");
            if let Some(g) = glow.get(row_i).copied().filter(|g| *g > 0.0) {
                let travel = f.value.max(0.15);
                f.meter = Some(crate::model::mix::Meter::hit(travel * g, g));
            }
            let id = p.id;
            let fader = self.bound_fader(self.inst_axes(s.ch, &[id]), None, f, move |i| Message::Mix(MixMsg::Param(Target::Drums, id, i)));
            // The pad's toggle: lit while it plays, hollow when muted.
            let t = s.track;
            let dot = self.bound_toggle(
                vec![vec![Self::row_mute_target(t, row_i)]],
                None,
                own.get(row_i).copied().unwrap_or(false),
                move |muted, _, press| {
                    button(container(controls::led(!muted, pink, true)).center(Length::Fill))
                        .width(PAD_W)
                        .height(14)
                        .padding(0)
                        .style(controls::toggle_style(!muted))
                        .on_press(press)
                        .into()
                },
                move |i| Message::Mix(MixMsg::RowMute(t.0, row_i, i == 1)),
            );
            // Each pad an equal share of the width, its fader centred in it: the pads span the
            // inspector at any width. 14 pads at their 18 points fit the narrowest inspector.
            r = r.push(container(column![dot, fader].align_x(Alignment::Center)).width(Length::Fill).center_x(Length::Fill));
            let on = self.view.pad == row_i;
            let tab = super::tab_dot(if on { chosen } else { pink }, on, muted);
            let tab = super::tab_button(tab, Length::Fill, super::TAB_ROW_H, Message::Mix(MixMsg::PickPad(row_i)), (*name).to_string());
            tabs = tabs.push(container(super::tab_cell(tab, Length::Fill, (super::TAB_ROW_H, super::TAB_DROP), on, chosen)).width(Length::Fill));
        }
        column![r.width(Length::Fill), tabs.width(Length::Fill), super::tab_rule(chosen)].width(Length::Fill).into()
    }

    /// The chosen drum pad's controls, under its variations' switch: as tg-basics' row round its
    /// equalizer, its lowpass at the left and its highpass at the right (sliders as tall as the
    /// others), between them its tune, attack, decay, pan and level.
    fn drum_pad(&self, s: &Scope) -> Element<'_, Message> {
        let Some(info) = soundcraft_dsp::plugin_info(DRUM_SAMPLER) else { return space().into() };
        let pink = theme::track_ink(self.drum_color(s.track));
        let pad = ROWS.get(self.view.pad).copied().unwrap_or("bd");
        let fader = |suffix: &str, label: &str, w: Length| -> Element<'_, Message> {
            let Some(p) = info.param(&format!("{pad}_{suffix}")) else { return space().width(w).into() };
            let v = self.studio.param_of(s.track, p.id).unwrap_or(p.default);
            let v = self.moved_or(&knob_press(self.inst_axes(s.ch, &[p.id])), 0, v);
            let mut f = param_fader(p, v, label);
            f.color = pink;
            if matches!(suffix, "hp" | "lp") {
                f.width = super::CHOP_FADER_W;
            }
            let id = p.id;
            container(self.bound_fader(self.inst_axes(s.ch, &[id]), None, f, move |i| Message::Mix(MixMsg::Param(Target::Drums, id, i))))
                .width(w)
                .center_x(w)
                .into()
        };
        // The filters set a little apart from the sound's own controls, as tg-basics' flank its graph.
        let mut sel = Row::new().push(fader("lp", "lp", Length::Shrink)).push(space().width(pads::PAD_GAP));
        for (suffix, label) in [("tune", "tune"), ("attack", "attack"), ("decay", "decay"), ("pan", "pan"), ("level", "level")] {
            sel = sel.push(fader(suffix, label, Length::FillPortion(1)));
        }
        let sel = sel.push(space().width(pads::PAD_GAP)).push(fader("hp", "hp", Length::Shrink)).width(Length::Fill);
        // Its variations, when it has more than one: a switch on top (a custom kit's, see
        // `drum_variations`; a bundled kit's, see `kit_variations`). Always the same two rows,
        // the top one empty and of no height when the pad has none.
        let top = self.variation_switch_of(s.track, self.view.pad).or_else(|| self.kit_variations(s, pad));
        let shown = top.is_some();
        let top = container(top.unwrap_or_else(|| space().into()))
            .padding(Padding { bottom: if shown { 10.0 } else { 0.0 }, ..Padding::ZERO })
            .height(if shown { Length::Shrink } else { Length::Fixed(0.0) })
            .clip(!shown);
        column![top, sel].into()
    }

    /// Pad `pad`'s variations in the bundled kit playing (see
    /// `soundcraft_dsp::plugins::drum_sampler::variation_names`), as a bound choice on its
    /// `<pad>_var` (the move menu, pick mode, a stepped lane, controllers, its driven mark; a
    /// change is heard from the next hit). None for a pad with one sound, or the custom kit.
    pub(in crate::app) fn kit_variations(&self, s: &Scope, pad: &str) -> Option<Element<'_, Message>> {
        use soundcraft_dsp::plugins::drum_sampler::{CUSTOM_KIT, PADS, variation_names};
        let kit = self.studio.param_of(s.track, "kit").unwrap_or(0.0).round().max(0.0) as usize;
        let at = PADS.iter().position(|p| *p == pad)?;
        let names: Vec<&'static str> = variation_names(kit, at).collect();
        if kit == CUSTOM_KIT || names.len() < 2 {
            return None;
        }
        let id = soundcraft_dsp::plugin_info(DRUM_SAMPLER)?.param(&format!("{pad}_var"))?.id;
        // One the pad lacks plays its own sound, the first.
        let count = names.len();
        let first_if_none = move |v: usize| if v < count { v } else { 0 };
        let own = first_if_none(self.studio.param_of(s.track, id).unwrap_or(0.0).round().max(0.0) as usize);
        let rows = controls::group_rows(&names, 8.0, self.pane_w() - super::INSPECTOR_CHROME - super::PAD_WELL_CHROME);
        let track = s.track.0;
        // (A tip would lie over an open menu.)
        let tips = self.ctx.menu.is_none();
        let seg = self.bound_segments(
            self.inst_axes(s.ch, &[id]),
            None,
            move |driven, pick| {
                let driven = driven.map(first_if_none);
                let options = names
                    .iter()
                    .enumerate()
                    .map(|(i, n)| {
                        let tip = if !tips {
                            String::new()
                        } else if i == 0 {
                            format!("{n}: the pad's own sound")
                        } else {
                            format!("{n}: another take of it, from the next hit")
                        };
                        ((*n).to_string(), i == driven.unwrap_or(own), Some(pick(i)), tip)
                    })
                    .collect();
                let marks: Vec<controls::Mark> = (0..count)
                    .map(|i| match driven {
                        Some(d) if d == i => controls::Mark::Driven,
                        Some(_) if i == own => controls::Mark::Own,
                        _ => controls::Mark::None,
                    })
                    .collect();
                // A right click on one: into a kit, and the choice's own menu (see `kit_add`).
                let around = |v, b| crate::app::kit_add::sound_area(crate::app::kit_add::SoundAt { track: s.track, row: at, var: v }, b);
                controls::group_tipped_marked_around(options, [2.0, 8.0], &rows, &marks, around)
            },
            move |i| Message::Mix(MixMsg::DrumChoice(track, id, i as f32)),
        );
        Some(seg)
    }

    /// The hotspots panel's head: its name.
    pub(super) fn hotspots_head(&self) -> Element<'_, Message> {
        let name = row![flame(Flame::Fire, 14.0), text("hotspots").type_size(15).font(theme::name())].spacing(8).align_y(Alignment::Center);
        row![name, space().width(Length::Fill)].align_y(Alignment::Center).into()
    }

    /// The hotspots panel: each channel with any, in the mixer's order (its dot, its name, which
    /// goes to its inspector, a hairline and its fold), its rows under it.
    pub(super) fn hotspots_panel(&self) -> Element<'_, Message> {
        let groups = self.hot_groups();
        if groups.is_empty() {
            let says = "no hotspots yet. the flame on any control row's header gathers that row here, from every channel: one small controller.";
            return text(says).type_size(theme::CAPTION).color(theme::text_dim()).into();
        }
        let mut col = Column::new().spacing(ROW_GAP + 6.0).width(Length::Fill);
        for (ch, kinds) in groups {
            let chan = self.chan_key(ch);
            let open = !self.projects.meta.hot_folded.contains(&chan);
            let color = self.channel_color(ch);
            let key = format!("hot.group.{chan}");
            let name = button(row![theme::dot(color, 7.0), text(self.channel_name(ch)).type_size(TEXT_SM)].spacing(7).align_y(Alignment::Center))
                .padding([1, 4])
                .style(theme::icon_button(false))
                .on_press(Message::Hot(HotMsg::Jump(ch)));
            let chevron = chevron::fold(("hot.group", &chan), open, HEAD_GLYPH, theme::text_dim());
            let chevron = tip(glyph(chevron, Message::Hot(HotMsg::HotFold(chan))), if open { "collapse" } else { "expand" });
            let line = container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::fade(color, 0.5)));
            let head = hang(row![tip(name, "open its inspector"), line, chevron].spacing(6).align_y(Alignment::Center), 4.0, HEAD_PAD);
            let mut group = column![head].spacing(ROW_GAP).width(Length::Fill);
            if open {
                let s = self.scope(ch, true);
                group = group.push(self.inspector_rows(&s, &kinds));
            }
            col = col.push(super::unfolding(key, open, group));
        }
        col.into()
    }
}
