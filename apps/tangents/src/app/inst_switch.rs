//! The instrument switch at the top of an instrument track's inspector (a canvas or a piano roll
//! instrument): "sound", what the track sounds with itself, one of tg-synth · tg-mid · tg-piano ·
//! tg-noise · tg-plate · plug-in · off (and tg-pop and tg-workshop in builds that offer them: see
//! `unfinished`). ("midi out", on or off by itself, the track's notes to a MIDI port
//! and channel (see `midi`), is on the head's icon strip: see `head_switch`.)
//!
//! It is one row: the ones that fit, the chosen one always among them, and a chevron that
//! unfolds them all.
//!
//! - **plug-in** plays a hosted instrument (VST3, CLAP, Audio Units: whatever the engine
//!   hosts; the other built-in instruments that have no place of their own, such as the
//!   sampler, are listed with them). The first time it opens the plug-in chooser; once one
//!   plays, a line under the switch names it, chooses another and opens its window. A chooser
//!   closed without a choice leaves the switch where it was.
//! - **off** makes no sound of its own, here or in a bounce: its notes still go to MIDI out when
//!   that is on, and still are what the editors and the chord field show. It is the track's
//!   own sound turned off (`MidiSetting::internal`), so a project from before the switch whose
//!   "internal" was off opens on "off" with its instrument kept as it was (the dormant choice).
//!   The instrument stays in the session meanwhile, played and not heard (the MIDI out taps
//!   what it is told), so its state is kept as it was.
//! - **Each position remembers its own**: the instrument switched away from is kept whole in
//!   the track's tangents settings (`TrackSettings::dormant`: its parameters, a plug-in's state
//!   as its instance has it), and switching back puts it back as it was. The session holds the
//!   playing one only (its format is SoundCraft's). One switch is one undo step: the session's
//!   instrument and the settings together.
//! - Lanes and matrix rows on the instrument's parameters belong to the track, not to the
//!   instrument: they stay when it is switched away and act again when it is back. Meanwhile a
//!   row shows its parameter as gone (as for an instrument changed by hand), and a lane on a
//!   parameter the playing instrument shares (cutoff, resonance, velocity, level) drives that one.
//! - Switching while playing: the old instrument's instance is let go (its notes with it, so
//!   none hangs); the new one sounds from the next note.
//!
//! Both are plain controls, not bound ones (see `bind`): they choose what the track *is* (its
//! routing, its device), like choosing a kit, and are not automatable.

use crate::ui::theme::Typeset as _;
use super::panel::{Fold, LIST_CHEVRON_W, list_chevron, one_row_fold, unfolding};
use super::{Message, Tangents};
use crate::model::settings::{self, MidiSetting};
use crate::state::Popup;
use crate::studio::{Res, SYNTH};
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu;
use crate::ui::popover::{Align, anchored};
use crate::ui::theme;
use iced::widget::{Row, button, column, container, row, text};
use iced::{Alignment, Element, Length};
use soundcraft_dsp::plugins::{mid::MID_ID, noise::NOISE_ID, piano::PIANO_ID, plate::PLATE_ID, pop::POP_ID, workshop::WORKSHOP_ID};
use soundcraft_engine::model::TrackId;
use soundcraft_mix::INSTRUMENT_SLOT;
use std::sync::atomic::{AtomicBool, Ordering};

/// A position of the switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pos {
    Synth,
    Mid,
    Piano,
    Noise,
    Plate,
    Pop,
    Workshop,
    Plugin,
    Off,
}

/// The switch's positions in order: label, tip.
pub const POSITIONS: [(Pos, &str, &str); 9] = [
    (Pos::Synth, crate::studio::SYNTH_NAME, "tg-synth: two oscillators through a filter, the classic subtractive synth"),
    (Pos::Mid, "tg-mid", "tg-mid: the general midi sounds, a pick of 128"),
    (Pos::Piano, "tg-piano", "tg-piano: a sampled grand piano"),
    (Pos::Noise, "tg-noise", "tg-noise: colours of noise, rain and wind, played from a gamepad's sticks and triggers"),
    (Pos::Plate, "tg-plate", "tg-plate: a sheet of metal floating on springs, knocked by the notes"),
    (Pos::Pop, "tg-pop", "tg-pop: a stick on a sprung plate, plucked and knocked (experimental)"),
    (Pos::Workshop, "tg-workshop", "tg-workshop: a bench for contraptions, plates, bars, strings and sticks (experimental)"),
    (Pos::Plugin, "plug-in", "plug-in: a hosted instrument (vst3, clap, audio units), shaped in its own window"),
    (Pos::Off, "off", "off: no sound of its own, here or in a bounce. its notes still go to midi out"),
];

/// The switch's horizontal padding per option (its words' inset).
const PAD_X: f32 = 6.0;
/// The switch's room beside its "internal" label in the narrowest inspector (a 320 pt panel:
/// about 289 pt of row, less the label and its gap; see `controls::group_rows`). The same at any
/// panel width, so the switch is laid out one way.
const ROOM: f32 = 236.0;

/// Look-only (`msg=inst-six`): a made-up sixth position, to see the switch laid out for more.
static SIXTH: AtomicBool = AtomicBool::new(false);

impl Pos {
    /// The built-in instrument it plays (none: plug-in, off).
    pub fn builtin(self) -> Option<&'static str> {
        match self {
            Pos::Synth => Some(SYNTH),
            Pos::Mid => Some(MID_ID),
            Pos::Piano => Some(PIANO_ID),
            Pos::Noise => Some(NOISE_ID),
            Pos::Plate => Some(PLATE_ID),
            Pos::Pop => Some(POP_ID),
            Pos::Workshop => Some(WORKSHOP_ID),
            Pos::Plugin | Pos::Off => None,
        }
    }

    /// The position of a track playing `plugin` (its own sound on or off).
    pub fn of(plugin: Option<&str>, internal: bool) -> Pos {
        match plugin {
            _ if !internal => Pos::Off,
            None => Pos::Off,
            Some(SYNTH) => Pos::Synth,
            Some(MID_ID) => Pos::Mid,
            Some(PIANO_ID) => Pos::Piano,
            Some(NOISE_ID) => Pos::Noise,
            Some(PLATE_ID) => Pos::Plate,
            Some(POP_ID) => Pos::Pop,
            Some(WORKSHOP_ID) => Pos::Workshop,
            Some(_) => Pos::Plugin,
        }
    }

    /// Whether the switch has it, standing at `now`: what this build offers (see `unfinished`),
    /// and the one that plays whatever it is.
    fn offered(self, now: Pos) -> bool {
        self == now || self.builtin().is_none_or(crate::unfinished::offered)
    }
}

/// Whether `plugin` is one the "plug-in" position plays (not one with a place of its own).
pub fn is_plug_in(plugin: &str) -> bool {
    Pos::of(Some(plugin), true) == Pos::Plugin
}

/// The width of a switch's label ("sound", "kit"), so the switches line up.
const LABEL_W: f32 = 38.0;

/// A switch of the track's sound behind its label ("sound", "kit"): the drums' and the
/// instruments' laid out alike, inset as the option rows' words are.
pub(super) fn labelled<'a>(label: &'a str, switch: Element<'a, Message>) -> Element<'a, Message> {
    let label = container(text(label).type_size(theme::CAPTION).color(theme::text_dim())).padding([3, 0]).width(LABEL_W);
    container(row![label, switch].spacing(8).align_y(Alignment::Start)).padding(iced::Padding { left: 6.0, ..iced::Padding::ZERO }).into()
}

/// The options per capsule of a switch behind its label, all of them shown (the drums', see
/// `drum_switch`).
pub fn rows_for(labels: &[&str]) -> Vec<usize> {
    controls::group_rows(labels, PAD_X, ROOM)
}

/// How the inspector's switch shows these labels, the one at `active` chosen.
#[cfg(test)]
fn fold_for(labels: &[&str], active: usize, open: bool) -> Fold {
    one_row_fold(labels, PAD_X, active, ROOM - LIST_CHEVRON_W, open)
}

#[derive(Debug, Clone)]
pub enum InstMsg {
    /// Track `t`'s switch to a position.
    Pick(u64, Pos),
    /// A plug-in chosen (its plugin id) for track `t`.
    Plugin(u64, String),
}

impl Tangents {
    pub(super) fn inst_msg(&mut self, m: InstMsg) {
        match m {
            InstMsg::Pick(t, pos) => self.inst_pick(TrackId(t), pos),
            InstMsg::Plugin(t, id) => {
                self.view.popup = None;
                let t = TrackId(t);
                let r = self.inst_switch_to(t, &id);
                let ok = r.is_ok();
                self.report(r);
                // A plug-in chosen just now shows its window at once (as choosing an instrument
                // always did); one put back does not.
                if ok && self.player.has_editor(t, INSTRUMENT_SLOT) {
                    let r = self.player.open_editor(t, INSTRUMENT_SLOT).map_err(|e| format!("editor: {e}"));
                    self.report(r);
                }
            }
        }
    }

    /// Track `t`'s switch now.
    pub(super) fn inst_pos(&self, t: TrackId) -> Pos {
        Pos::of(self.studio.instrument(t).as_deref(), self.midi_of(t).internal)
    }

    /// The plug-in the "plug-in" position puts back on `t`: the one it played last, else the
    /// one it plays (its own sound off), else one kept.
    fn plug_in_of(&self, t: TrackId) -> Option<String> {
        let s = self.settings_of(t);
        s.plug_in
            .clone()
            .or_else(|| self.studio.instrument(t).filter(|p| is_plug_in(p)))
            .or_else(|| s.dormant.keys().find(|p| is_plug_in(p)).cloned())
    }

    fn inst_pick(&mut self, t: TrackId, pos: Pos) {
        if self.inst_pos(t) == pos {
            return;
        }
        match (pos, pos.builtin()) {
            (Pos::Off, _) => self.midi_step(t, "instrument off", |m| m.internal = false),
            (_, Some(id)) => {
                let r = self.inst_switch_to(t, id);
                self.report(r);
                if let Some(ch) = self.channel_of_track(t) {
                    self.con_show(super::contraption::Seat { ch, slot: None });
                }
            }
            // The plug-in it had, put back; none (or one no longer there): the chooser.
            _ => {
                let Some(id) = self.plug_in_of(t) else {
                    self.view.popup = Some(Popup::PlugIn(t.0));
                    return;
                };
                if self.inst_switch_to(t, &id).is_err() {
                    self.view.popup = Some(Popup::PlugIn(t.0));
                }
            }
        }
    }

    /// Track `t` plays `plugin`, its own sound on: the one playing kept as it is (a plug-in's
    /// state read from its instance first), `plugin` put back as it was kept (or from its
    /// defaults). One undo step.
    pub(super) fn inst_switch_to(&mut self, t: TrackId, plugin: &str) -> Res<()> {
        let mut s = self.settings_of(t);
        let mut m = s.midi.clone().unwrap_or_default();
        let current = self.studio.engine.session().track(t).and_then(|tr| tr.instrument.clone());
        let same = current.as_ref().is_some_and(|c| c.plugin == plugin);
        if same && m.internal {
            return Ok(());
        }
        let key = self.studio.gesture("instrument");
        let mut r = Ok(());
        if !same {
            let old_rows = self.sound_row_keys(t);
            let old_plugin = current.as_ref().map(|c| c.plugin.clone());
            if let Some(mut ins) = current {
                for (_, _, data) in self.player.capture_states_of(&[(t, INSTRUMENT_SLOT)]) {
                    ins.set_state_bytes(&data);
                }
                s.dormant.insert(ins.plugin.clone(), ins);
            }
            let back = s.dormant.remove(plugin);
            self.player.close_editor(t, INSTRUMENT_SLOT);
            r = self.studio.put_instrument(&key, t, plugin, back.as_ref());
            if r.is_ok() {
                self.swap_dormant_rows(&mut s, t, &old_rows, old_plugin, plugin);
            }
        }
        // A tg-noise cranks the track's two sends from its sticks' edges: made (at off) if missing,
        // in this step (as tg-chop's are).
        if r.is_ok()
            && plugin == NOISE_ID
            && let Some(ch) = self.channel_of_track(t)
        {
            let missing: Vec<usize> = (0..2).filter(|n| !self.has_send(t.0, *n)).collect();
            for n in missing {
                r = r.and_then(|()| self.studio.set_send(&key, ch, n, crate::model::mix::send_db(0.0)));
            }
        }
        if r.is_ok() {
            m.internal = true;
            s.midi = (m != MidiSetting::default()).then_some(m);
            if is_plug_in(plugin) {
                s.plug_in = Some(plugin.to_string());
            }
            let mark = self.new_mark();
            let mut all = self.projects.meta.tracks.clone();
            settings::put(&mut all, t.0, s);
            self.projects.set_tracks(all);
            r = self.mark_settings(&key, mark);
        }
        self.studio.end_gesture();
        if r.is_ok() {
            self.player.update_session(self.studio.engine.session_arc());
            self.apply_midi();
            self.apply_matrix();
        }
        r
    }

    /// Track `t`'s instrument's rows' keys now (see `hotspots::row_key`).
    fn sound_row_keys(&self, t: TrackId) -> Vec<String> {
        let Some(ch) = self.channel_of_track(t) else { return Vec::new() };
        let chan = self.chan_key(ch);
        self.sound_rows(ch).iter().map(|k| super::hotspots::row_key(&chan, k)).collect()
    }

    /// The instrument switch moved track `t` from `old` (its rows' keys were `old_rows`) to
    /// `new`: the hotspots and folds of `old`'s rows that are gone now are kept with it in `s`
    /// (the track's settings, written with the switch), and `new`'s kept ones come back.
    fn swap_dormant_rows(&mut self, s: &mut settings::TrackSettings, t: TrackId, old_rows: &[String], old: Option<String>, new: &str) {
        let new_rows = self.sound_row_keys(t);
        let gone = |k: &String| old_rows.contains(k) && !new_rows.contains(k);
        let m = &self.projects.meta;
        let kept = settings::DormantRows {
            hot: m.hotspots.iter().filter(|k| gone(k)).cloned().collect(),
            folded: m.rows_folded.iter().filter(|k| gone(k)).cloned().collect(),
            hot_folded: m.hot_folded.iter().filter(|k| gone(k)).cloned().collect(),
        };
        let back = s.dormant_rows.remove(new).unwrap_or_default();
        if let Some(old) = old
            && kept != settings::DormantRows::default()
        {
            s.dormant_rows.insert(old, kept);
        }
        let ours = |k: &String| new_rows.contains(k);
        self.projects.edit_rows(|hot, rows, groups| {
            hot.retain(|k| !gone(k));
            rows.retain(|k| !gone(k));
            groups.retain(|k| !gone(k));
            for k in back.hot.into_iter().filter(ours) {
                if !hot.contains(&k) {
                    hot.push(k);
                }
            }
            rows.extend(back.folded.into_iter().filter(ours));
            groups.extend(back.hot_folded.into_iter().filter(ours));
        });
    }

    /// An instrument track's switch: "sound" and its positions, then a line under it: the plug-in playing (its chooser, its
    /// window), or what "off" means. Always the same rows.
    pub(super) fn inst_switch(&self, t: TrackId) -> Element<'_, Message> {
        let all: Vec<Pos> = POSITIONS.iter().map(|p| p.0).collect();
        self.inst_switch_of(t, &all, Some("sound"), ROOM)
    }

    /// Track `t`'s switch of the positions `positions` (in that order) behind `label` (none: the
    /// switch alone), laid out in `room` points, and the line under it. The inspector's has them
    /// all; the piano room's has no "off".
    pub(super) fn inst_switch_of(&self, t: TrackId, positions: &[Pos], label: Option<&'static str>, room: f32) -> Element<'_, Message> {
        let id = t.0;
        let open = self.view.popup == Some(Popup::PlugIn(id));
        let now = self.inst_pos(t);
        // While the chooser is open the switch shows where it is going.
        let shown = if open { Pos::Plugin } else { now };
        let mut options: Vec<(String, bool, Option<Message>, String)> = positions
            .iter()
            .filter(|p| p.offered(now))
            .filter_map(|p| POSITIONS.iter().find(|q| q.0 == *p))
            .map(|(p, label, tip)| ((*label).to_string(), *p == shown, Some(Message::Inst(InstMsg::Pick(id, *p))), (*tip).to_string()))
            .collect();
        if SIXTH.load(Ordering::Relaxed) && label.is_some() {
            options.insert(6, ("tg-sampler".into(), false, None, "a made-up sixth position".into()));
        }
        let labels: Vec<&str> = options.iter().map(|o| o.0.as_str()).collect();
        // One row: the ones that fit, the chosen one always among them, and a chevron that
        // unfolds them all in place (as a drum's sounds, see `panel::variation_switch_of`).
        let active = options.iter().position(|o| o.1).unwrap_or(0);
        let key = format!("{id}.{}", if label.is_some() { "instrument" } else { "room-instrument" });
        let unfolded = self.view.lists_open.contains(&key);
        let fold = one_row_fold(&labels, PAD_X, active, room - LIST_CHEVRON_W, unfolded);
        let whole = matches!(fold, Fold::All(_));
        let (options, rows) = match fold {
            Fold::All(rows) | Fold::Open(rows) => (options, rows),
            Fold::Shut(shown) => (shown.iter().map(|&i| options[i].clone()).collect(), vec![shown.len()]),
        };
        let switch = container(controls::group_tipped(options, [2.0, PAD_X], &rows)).width(Length::Fill);
        let chevron = (!whole).then(|| list_chevron(key.clone(), unfolded));
        let switch = unfolding(key, unfolded, row![switch].push(chevron).align_y(Alignment::Start));
        let internal = match label {
            Some(l) => labelled(l, switch),
            None => switch,
        };
        let internal = anchored(internal, open.then(|| self.plug_in_list(t)), Align::Start, Message::Dismiss);
        column![internal, self.inst_line(t, now)].spacing(6).into()
    }

    /// The line under the switch: the plug-in playing (its name the chooser, its window),
    /// what "off" means, or that tg-pop and tg-workshop are experiments; empty and of no height otherwise.
    fn inst_line(&self, t: TrackId, now: Pos) -> Element<'_, Message> {
        let mut r = Row::new().spacing(6).align_y(Alignment::Center);
        let words = |s: String| text(s).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
        match now {
            Pos::Plugin => {
                let open = self.view.popup == Some(Popup::PlugIn(t.0));
                let name = self.instrument_name(self.studio.instrument(t).as_deref());
                let trigger =
                    button(controls::with_caret(text(name).type_size(theme::TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None), open))
                        .padding([3, 6])
                        .style(theme::trigger(open))
                        .on_press(Message::Toggle(Popup::PlugIn(t.0)));
                r = r.push(crate::ui::audio_header::tip(trigger.into(), "choose another plug-in"));
                if self.player.has_editor(t, INSTRUMENT_SLOT) {
                    let b = button(icon(Icon::Window, 13.0, theme::text_dim()))
                        .padding([3, 6])
                        .style(theme::icon_button(false))
                        .on_press(Message::OpenEditor(super::Part::Synth));
                    r = r.push(crate::ui::audio_header::tip(b.into(), "open its window"));
                }
            }
            Pos::Off if !self.studio.knocked_by(t).is_empty() => {
                let on: Vec<String> = self.studio.knocked_by(t).into_iter().map(|d| self.con_place(d)).collect();
                r = r.push(container(words(format!("its knocks strike {}", on.join(", ")))).padding([0, 6]));
            }
            Pos::Off => {
                let out = self.midi_of(t).out;
                let s = if out { "silent here and in a bounce · its notes go to midi out" } else { "silent here and in a bounce" };
                r = r.push(container(words(s.into())).padding([0, 6]));
            }
            Pos::Pop | Pos::Workshop => r = r.push(container(words("experimental · a physical model".into())).padding([0, 6])),
            _ => {}
        }
        // The track's bend range under it, where its slides go out as a pitch bend (see
        // `slides`).
        let shows = matches!(now, Pos::Plugin | Pos::Off | Pos::Pop | Pos::Workshop) || self.bend_range_applies(t.0);
        let h = if shows { Length::Shrink } else { Length::Fixed(0.0) };
        container(column![r, self.bend_line(t)].spacing(4)).height(h).clip(true).into()
    }

    /// The plug-in chooser: the built-in instruments with no place of their own on the switch,
    /// then the hosted ones.
    fn plug_in_list(&self, t: TrackId) -> Element<'_, Message> {
        let current = self.studio.instrument(t);
        let pick = |p: &crate::studio::Plugin| Message::Inst(InstMsg::Plugin(t.0, p.id.clone()));
        let others = self.builtin.iter().filter(|p| is_plug_in(&p.id) && !crate::model::drums::is_drum_kit(&p.id));
        let mut items: Vec<_> =
            others.map(|p| menu::item(format!("{} (built in)", p.name), pick(p), current.as_deref() == Some(p.id.as_str()))).collect();
        let divider = items.len();
        for p in &self.hosted {
            items.push(menu::item(p.name.clone(), pick(p), current.as_deref() == Some(p.id.as_str())));
        }
        let mut col = column![menu::list(items, Some(divider), 260.0, 320.0)].spacing(6);
        if self.hosted.is_empty() {
            col = col.push(container(menu::caption("no plug-in instruments found")).padding([0, 10]));
        }
        menu::panel(col)
    }
}

/// `msg=inst-six` (look-only): the switch with a made-up sixth position; `msg=inst-six:off`.
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    match name {
        "inst-six" => SIXTH.store(true, Ordering::Relaxed),
        "inst-six:off" => SIXTH.store(false, Ordering::Relaxed),
        _ => return look_pos(app, name),
    }
    Some(true)
}

/// `msg=inst:<synth|mid|piano|noise|plate|pop|workshop|plugin|off|midi>`: the inspected instrument's switch there
/// (`plugin`: its chooser open; `midi`: midi out on, on a made-up port).
fn look_pos(app: &mut Tangents, name: &str) -> Option<bool> {
    let what = name.strip_prefix("inst:")?;
    let t = app.studio.synth;
    let _ = app.update(Message::Mix(super::mixer::MixMsg::Tab(crate::model::mix::Channel::Inst(app.studio.active))));
    let pos = match what {
        "synth" => Pos::Synth,
        "mid" => {
            crate::gm_bank::ensure(true);
            Pos::Mid
        }
        "piano" => {
            crate::piano_samples::ensure(true);
            Pos::Piano
        }
        "noise" => Pos::Noise,
        "plate" => Pos::Plate,
        "pop" => Pos::Pop,
        "workshop" => Pos::Workshop,
        "plugin" => Pos::Plugin,
        // A plug-in playing (the built-in sampler stands in: the look hosts no plug-ins).
        "sampler" => {
            let _ = app.update(Message::Inst(InstMsg::Plugin(t.0, "sampler".into())));
            return Some(true);
        }
        "off" => Pos::Off,
        "midi" => {
            // As `device` sets it up: a port named, never opened.
            app.midi_step(t, "look", |m| {
                m.out = true;
                m.port = Some("look port".into());
            });
            return Some(true);
        }
        _ => return Some(false),
    };
    let _ = app.update(Message::Inst(InstMsg::Pick(t.0, pos)));
    Some(true)
}

#[cfg(test)]
mod tests;
