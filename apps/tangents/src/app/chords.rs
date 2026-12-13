//! The chord field: a slim row over the editors to re-pitch what the instrument tracks play,
//! live (see `model::chords`).
//!
//! Folded, the row is "off" and the basic chord of each scale degree (the active instrument's
//! scale, or the mode borrowed). Unfolded (the chevron, kept app-wide), the whole matrix and the
//! options: inversion, mode borrowed, rule, voicing, pin lowest, timing.
//!
//! The chosen chord becomes, per instrument track, two maps from written to sounding pitch in a
//! table the player reads when a note starts (`soundcraft_mix::PitchMaps`): nothing in the
//! clips, shapes or history changes, and a note ends at the pitch it started with. Each track
//! realises the chord in its own key and scale (or its root and the borrowed mode). The maps are
//! worked out again whenever the document changes (the lowest track may be another one now).
//! While playing, a new chord comes in at the next beat or bar (or now); the button pulses
//! until it has. A mixdown plays the chord chosen when it starts, or, while a part plays, a whole
//! cycle of the part (see `app::export`). Choosing is not an undo step;
//! the choice and options are saved with the project.
//!
//! Keys: shift 1…9 choose the basic chord of degrees 1…9, shift ` turns the field off.

use super::{Message, Tangents};
use crate::model::chords::{self, Kind, Maps, Pick, Role, Rule, Timing, Voicing};
use crate::model::sections::Label;
use crate::state::Popup;
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::{self, caption};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme;
use iced::widget::{Column, Row, button, column, container, row, space, text};
use iced::{Alignment, Element, Length, Padding};
use soundcraft_engine::model::TrackId;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// The folded row's height: its chord and part blocks and a little air.
pub const ROW_H: f32 = super::sections::BLOCK_H + 6.0;
/// A matrix row's height.
const CELL_H: f32 = 22.0;
/// An options line's height.
const OPTION_H: f32 = 26.0;
/// The width of the matrix's row labels.
const LABEL_W: f32 = 52.0;

#[derive(Clone, Debug, PartialEq)]
pub enum ChordMsg {
    /// A cell: (degree, kind); none: off.
    Pick(Option<(usize, Kind)>),
    /// Shift and a digit: the basic chord of that degree (from 0); none: off.
    Key(Option<usize>),
    Inversion(usize),
    /// The mode the matrix borrows from (none: the track's own).
    Borrow(Option<String>),
    Rule(Rule),
    Voicing(Voicing),
    PinLowest,
    Timing(Timing),
    /// Fold or unfold the matrix.
    Open,
    /// An instrument's role (by track id; follow is the default).
    Role(u64, Role),
}

/// The player's pitch maps and what the app last told them.
pub struct ChordState {
    pub maps: Arc<soundcraft_mix::PitchMaps>,
    told: HashMap<TrackId, Maps>,
    /// The free-clock sample the latest change waits for, while it waits.
    at: Option<i64>,
    /// Since when the app runs (the pending pulse's clock).
    since: Instant,
    /// The matrix is unfolded (kept app-wide).
    pub open: bool,
}

impl Default for ChordState {
    fn default() -> Self {
        ChordState { maps: Arc::new(soundcraft_mix::PitchMaps::new()), told: HashMap::new(), at: None, since: Instant::now(), open: false }
    }
}

impl Tangents {
    /// The messages of the chord field.
    pub(super) fn chord_msg(&mut self, m: ChordMsg) {
        self.chord_choose(m, true);
    }

    /// The basic chord of degree `d` (from 0; none: off) chosen by a controller (see
    /// `chord_drive`): as shift and a digit choose it, but it never begins a take.
    pub(super) fn chord_by_control(&mut self, d: Option<usize>) {
        self.chord_choose(ChordMsg::Key(d), false);
    }

    /// A message of the chord field; `begin`: a chord chosen may begin a take (by hand).
    fn chord_choose(&mut self, m: ChordMsg, begin: bool) {
        let mut field = self.projects.meta.chords.clone();
        let borrow = field.borrow.clone();
        let mut timed = false;
        // A chord chosen by hand (a chord, or off): what sounded until it comes in.
        let mut hand: Option<(bool, crate::model::sections::Sounding)> = None;
        let before = self.sections.sounding.clone().unwrap_or_else(|| self.hand_sounding());
        match m {
            ChordMsg::Pick(p) => {
                field.pick = p.map(|(degree, kind)| Pick { degree, kind, mode: borrow });
                timed = true;
                hand = Some((p.is_some(), before));
            }
            ChordMsg::Key(d) => {
                let (root, mode) = self.key_of_active();
                let len = chords::Scale::of(root, borrow.as_deref().unwrap_or(&mode)).map_or(0, |s| s.len());
                match d {
                    Some(d) if d >= len => return,
                    _ => {}
                }
                field.pick = d.map(|degree| Pick { degree, kind: Kind::Triad, mode: borrow });
                timed = true;
                hand = Some((d.is_some(), before));
            }
            ChordMsg::Inversion(i) => {
                field.inversion = i;
                timed = true;
            }
            ChordMsg::Borrow(b) => {
                field.borrow = b;
                self.view.popup = None;
            }
            ChordMsg::Rule(r) => {
                field.rule = r;
                timed = true;
            }
            ChordMsg::Voicing(v) => {
                field.voicing = v;
                timed = true;
            }
            ChordMsg::PinLowest => {
                field.pin_lowest = !field.pin_lowest;
                timed = true;
            }
            ChordMsg::Timing(t) => field.timing = t,
            ChordMsg::Open => {
                self.chords.open = !self.chords.open;
                if let Some(store) = &self.projects.store {
                    let mut prefs = store.prefs();
                    prefs.chords_open = self.chords.open;
                    let r = store.write_prefs(&prefs);
                    self.report(r);
                }
                return;
            }
            ChordMsg::Role(t, role) => {
                self.set_chord_role(TrackId(t), role);
                return;
            }
        }
        // By hand, a part playing stops; a take records the chord where it comes in.
        if hand.is_some() {
            self.sections_hand();
        }
        let at = self.chord_landing();
        self.projects.set_chords(field);
        self.apply_chords(timed);
        if let Some((chord, before)) = hand {
            self.sections_chosen(chord, at, before, begin);
        }
    }

    /// The chord sounding now: a part's, else the field's choice.
    pub(super) fn sounding_pick(&self) -> Option<&Pick> {
        match &self.sections.sounding {
            Some(s) => s.pick.as_ref(),
            None => self.projects.meta.chords.pick.as_ref(),
        }
    }

    /// The key and scale track `t` hears now: its own; but while a part plays in another key
    /// than the project's, a track in the project's key hears the part's, through the
    /// modulation (the map from the one to the other) that goes with it.
    pub(super) fn heard_key(&self, t: TrackId) -> (u8, String, Option<[u8; 128]>) {
        let e = self.effective(t);
        match &self.sections.sounding {
            Some(s) if (s.root, s.mode.as_str()) != (e.root, e.mode.as_str()) && (e.root, &e.mode) == (self.studio.key().0, &self.studio.key().1) => {
                let m = chords::Scale::of(e.root, &e.mode).zip(chords::Scale::of(s.root, &s.mode)).map(|(a, b)| chords::modulation(&a, &b));
                (s.root, s.mode.clone(), m)
            }
            _ => (e.root, e.mode, None),
        }
    }

    /// Track `t`'s role in the chord field when it has none of its own: follow; but a piano roll
    /// instrument from before they took part (see `settings::TrackSettings::roll_chords`)
    /// ignores the chords, so an old project sounds as it did.
    pub(super) fn default_chord_role(&self, t: TrackId) -> Role {
        if self.studio.is_roll_track(t) && !self.settings_of(t).roll_chords { Role::Ignore } else { Role::Follow }
    }

    /// Track `t`'s role in the chord field: its own, else the default.
    pub(super) fn chord_role_of(&self, t: TrackId) -> Role {
        self.settings_of(t).chord_role.unwrap_or_else(|| self.default_chord_role(t))
    }

    /// Track `t`'s role, an undo step like its other settings.
    fn set_chord_role(&mut self, t: TrackId, role: Role) {
        let mut s = self.settings_of(t);
        s.chord_role = (role != self.default_chord_role(t)).then_some(role);
        if s == self.settings_of(t) {
            return;
        }
        let key = self.studio.gesture("chord role");
        let mark = self.new_mark();
        let mut all = self.projects.meta.tracks.clone();
        crate::model::settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        let r = self.mark_settings(&key, mark);
        self.studio.end_gesture();
        self.report(r);
        self.apply_chords(false);
    }

    /// The instrument track pinned to the bass tone, if any: of the canvas instruments and the
    /// piano roll instruments that take part (not ignoring the chords).
    pub(super) fn chord_lowest(&self) -> Option<TrackId> {
        if !self.projects.meta.chords.pin_lowest {
            return None;
        }
        let mut tracks = self.studio.instrument_pitches();
        for r in self.studio.roll_tracks() {
            if self.chord_role_of(r.track) != Role::Ignore {
                tracks.push((r.track.0, self.studio.notes_of(r.clip).iter().map(|n| n.pitch).collect()));
            }
        }
        chords::lowest(&tracks).map(TrackId)
    }

    /// What track `t` plays of the chosen chord (by its role; `lowest` the track pinned to the
    /// bass tone).
    pub(super) fn chord_maps_of(&self, t: TrackId, lowest: Option<TrackId>) -> Maps {
        let field = &self.projects.meta.chords;
        let role = chords::role_of(self.chord_role_of(t), lowest == Some(t));
        let (root, mode, modulated) = self.heard_key(t);
        let m = self
            .sounding_pick()
            .and_then(|p| chords::realise(p, root, &mode, field.voicing))
            .map_or_else(Maps::identity, |(scale, chord)| chords::maps(&scale, &chord, field.inversion, field.rule, role));
        match modulated {
            Some(k) if role != Role::Ignore => m.after(&k),
            _ => m,
        }
    }

    /// What every instrument track plays of the chord sounding now: the canvas instruments, then
    /// the piano roll instruments. These take their snap to scale, then the chord as their role
    /// takes it (see `roll_tracks::roll_sound`); live input plays through the same map, so a key
    /// sounds as the take recorded with it will play back: the take keeps the keys struck
    /// (snapped), and only the player moves them to the chord, once. A new chord comes in on
    /// its beat or bar as the canvas instruments' does; a snap change at once.
    pub(super) fn wanted_maps(&self) -> Vec<(TrackId, Maps)> {
        let mut want = self.chord_maps();
        for t in self.studio.roll_tracks().iter().map(|i| i.track) {
            want.push((t, self.roll_sound(t).unwrap_or_else(Maps::identity)));
        }
        want
    }

    /// [`Self::wanted_maps`] while `s` sounds (a part's step), as the player would be told.
    pub(super) fn maps_for(&mut self, s: crate::model::sections::Sounding) -> Vec<(TrackId, Maps)> {
        let keep = self.sections.sounding.replace(s);
        let want = self.wanted_maps();
        self.sections.sounding = keep;
        want
    }

    /// What each canvas instrument track plays of the chosen chord.
    fn chord_maps(&self) -> Vec<(TrackId, Maps)> {
        let lowest = self.chord_lowest();
        self.studio.instruments().iter().map(|inst| (inst.track, self.chord_maps_of(inst.track, lowest))).collect()
    }

    /// Tells the player's table what the field asks for now. `timed`: a new choice, which waits
    /// for the next beat or bar while playing (by the timing); otherwise (an edit, an undo) a
    /// change waits for the moment the last choice waits for, if it still does, else comes in
    /// at once.
    pub(super) fn apply_chords(&mut self, timed: bool) {
        let at = if timed { self.chord_landing() } else { self.chords.at.filter(|_| self.chords_pending()) };
        self.apply_chords_at(at);
    }

    /// Tells the player's table what the field (or a part) asks for, coming in at free-clock
    /// sample `at` (none: at once).
    pub(super) fn apply_chords_at(&mut self, at: Option<i64>) {
        let want = self.wanted_maps();
        let rolls = self.studio.roll_tracks().iter().map(|i| i.track).collect::<Vec<_>>();
        let mut changed = false;
        for (t, m) in &want {
            let cur = self.chords.told.get(t).copied().unwrap_or_else(Maps::identity);
            if cur != *m && self.chords.maps.set(*t, &soundcraft_mix::PitchMap { weak: m.weak, strong: m.strong }, at) {
                self.chords.told.insert(*t, *m);
                changed = true;
            }
            if rolls.contains(t) {
                self.chords.maps.set_live(*t, !m.is_identity());
            }
        }
        let keep: Vec<TrackId> = want.iter().map(|w| w.0).collect();
        self.chords.maps.retain(|t| keep.contains(&t));
        self.chords.told.retain(|t, _| keep.contains(t));
        if changed {
            self.chords.at = at;
        }
        self.studio.chord_maps = want.into_iter().filter(|(_, m)| !m.is_identity()).collect();
        // Loops following the chords land with them (see `transpose`).
        let pending = self.chords.at.filter(|_| self.chords_pending());
        self.apply_transpose(if changed { at } else { pending });
    }

    /// The free-clock sample a choice made now comes in at (none: at once).
    fn chord_landing(&self) -> Option<i64> {
        let timing = self.projects.meta.chords.timing;
        if timing == Timing::Now || !self.sec_playing() {
            return None;
        }
        let pos = self.timeline_now();
        let tick = self.studio.ticks_at(pos);
        let ticks = chords::landing(timing, tick, self.studio.ticks_per_beat(), self.studio.ticks_per_bar(), self.studio.total_ticks());
        let wait = (self.studio.samples_at(tick + ticks) - pos).max(0);
        Some(self.sec_free() + wait)
    }

    /// Whether a chosen chord still waits to come in.
    /// The quiet pulse of something waiting to come in on the beat or bar (a chosen chord, an
    /// armed track): 0.1 to 0.8, about once a second.
    pub(super) fn pending_pulse(&self) -> f32 {
        0.45 + 0.35 * (self.chords.since.elapsed().as_secs_f32() * std::f32::consts::TAU * 1.2).sin()
    }

    pub(super) fn chords_pending(&self) -> bool {
        self.player.is_playing() && self.chords.told.keys().any(|t| self.chords.maps.pending(*t))
    }

    /// Stopped, a waiting chord comes in.
    pub(super) fn chords_tick(&mut self) {
        if !self.player.is_playing() {
            for t in self.chords.told.keys() {
                self.chords.maps.land(*t, None);
            }
        }
    }

    // ---- view -------------------------------------------------------------------------------

    /// The field's height as laid out.
    pub(super) fn chords_h(&self) -> f32 {
        let lane = self.take_lane_h();
        if !self.chords.open {
            return ROW_H + lane;
        }
        let rows = self.chord_scale().map_or(0, |s| s.matrix(self.projects.meta.chords.voicing).len());
        ROW_H + lane + rows as f32 * CELL_H + 2.0 * OPTION_H + 8.0
    }

    /// The scale the field shows: the active instrument's, or its root in the borrowed mode.
    pub(super) fn chord_scale(&self) -> Option<chords::Scale> {
        let (root, mode) = self.key_of_active();
        chords::Scale::of(root, self.projects.meta.chords.borrow.as_deref().unwrap_or(&mode))
    }

    /// A chord's tint: by note (the look's switch), its root `pc`'s colour; by track, none (the
    /// accent, as before).
    pub(super) fn chord_tint(&self, pc: u8) -> Option<iced::Color> {
        self.look.prefs.note_colours.by_note().then(|| root_ink(pc))
    }

    /// The folded row's tints, left to right: "off" (always neutral), then each degree's basic
    /// chord (its root's colour by note).
    pub(super) fn chord_row_tints(&self) -> Vec<Option<iced::Color>> {
        let Some(scale) = self.chord_scale() else { return Vec::new() };
        std::iter::once(None).chain((0..scale.len()).map(|d| self.chord_tint(scale.pc(d as i64)))).collect()
    }

    /// The room the chord row has across (the editors' block, from the bars' left edge).
    fn chord_room(&self) -> f32 {
        let w = self.view.block(self.studio.total_ticks()).width() - crate::model::viewport::GUTTER;
        if w > 0.0 && w < 1.0e5 { w } else { 1200.0 }
    }

    /// The chord field (folded: one row, the take's lane under it while there is one; unfolded:
    /// the matrix and the options too). The row: "off" and the basic chord of each degree as
    /// blocks washed in their roots' colours, the parts at its right (see `sections`), all on one
    /// line, scaled down to the room there is (see `model::sections::fit`).
    pub(super) fn chord_field(&self) -> Element<'_, Message> {
        let field = &self.projects.meta.chords;
        let msg = Message::Chords;
        let Some(scale) = self.chord_scale() else { return space().height(ROW_H).into() };
        let pending = self.chords_pending();
        // A quiet pulse while the chosen chord waits for its beat or bar.
        let glow = if pending { self.pending_pulse() } else { 1.0 };
        let sounding = self.sounding_pick();
        let current = |p: &Pick| sounding == Some(p);
        let tint = |pc: u8| self.chord_tint(pc);
        let row_tints = self.chord_row_tints();
        let chevron_w = 20.0 + 6.0;
        let parts = self.projects.meta.sections.len();
        let fixed = chevron_w + if self.part_playing().is_some() { super::sections::CANCEL_W } else { 0.0 };
        let fit = crate::model::sections::fit(self.chord_room(), scale.len() + 1, parts, fixed);
        let label_for = |numeral: String, name: String, root: Option<iced::Color>| -> Element<'_, Message> {
            match fit.label {
                Label::Full => row![
                    text(numeral).size(theme::TEXT_SM).wrapping(text::Wrapping::None),
                    text(name).size(9.5).color(root.unwrap_or_else(theme::text_faint)).wrapping(text::Wrapping::None)
                ]
                .spacing(3)
                .align_y(Alignment::End)
                .into(),
                Label::Short => text(numeral).size(if fit.chord < 32.0 { theme::CAPTION } else { theme::TEXT_SM }).wrapping(text::Wrapping::None).into(),
                Label::None => space().into(),
            }
        };
        // One chord at a time: off, then the basic chords, a block each.
        let mut chords_row = Row::new().spacing(fit.gap).align_y(Alignment::Center);
        let off_on = sounding.is_none();
        let off_label: Element<'_, Message> = if fit.label == Label::None { space().into() } else { text("off").size(theme::CAPTION).into() };
        chords_row = chords_row.push(block(off_label, off_on, 1.0, Some(theme::text_dim()), fit.chord, msg(ChordMsg::Pick(None))));
        for d in 0..scale.len() {
            let p = Pick { degree: d, kind: Kind::Triad, mode: field.borrow.clone() };
            let root = row_tints.get(d + 1).copied().flatten();
            let on = current(&p);
            let label = label_for(scale.numeral(d), scale.note_name(d).to_lowercase(), root);
            chords_row = chords_row.push(block(label, on, if on { glow } else { 1.0 }, root, fit.chord, msg(ChordMsg::Pick(Some((d, Kind::Triad))))));
        }
        let mut top = Row::new().spacing(0).align_y(Alignment::Center).push(chords_row);
        // What plays now (on the active instrument), quietly, where there is room for it.
        let (root, mode, _) = self.heard_key(self.studio.synth);
        let chosen = sounding.and_then(|p| chords::realise(p, root, &mode, field.voicing));
        let spare = self.chord_room() - fit.width(scale.len() + 1, parts, fixed);
        if let Some((s, c)) = chosen.as_ref().filter(|_| spare > 150.0) {
            let tones: Vec<String> = c.tones.iter().map(|t| crate::model::scales::NOTE_NAMES[usize::from(*t)].to_lowercase()).collect();
            let name = c.name.clone().unwrap_or_else(|| s.numeral(c.degree));
            top = top.push(space().width(10));
            // By note: a dot of its root's colour before its name.
            if let Some(ink) = tint(s.pc(c.degree as i64)) {
                top = top.push(dot(ink)).push(space().width(5));
            }
            top = top
                .push(text(name).size(theme::TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None))
                .push(space().width(4))
                .push(text(tones.join(" ")).size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None));
            if pending && spare > 210.0 {
                top = top.push(space().width(4)).push(text(format!("next {}", timing_word(field.timing))).size(theme::CAPTION).color(theme::text_faint()));
            }
        }
        let chevron = button(
            container(icon(if self.chords.open { Icon::ChevronDown } else { Icon::ChevronRight }, 11.0, theme::text_faint())).center(Length::Fill),
        )
        .width(20)
        .height(20)
        .padding(0)
        .style(theme::icon_button(self.chords.open))
        .on_press(msg(ChordMsg::Open));
        let chevron = crate::ui::audio_header::tip(chevron.into(), "all chords and the options");
        // In pick mode the chords and the parts are targets too (see `chord_drive`).
        let parts_row = if self.projects.meta.sections.is_empty() { self.parts_row(&fit) } else { self.pickable(self.parts_row(&fit)) };
        let top = row![self.pickable(container(top).clip(true).into()), space().width(Length::Fill), space().width(crate::model::sections::BETWEEN), parts_row, space().width(6), chevron]
            .align_y(Alignment::Center)
            .height(ROW_H);
        // The take's lane under the row (no height without one).
        let top = column![top, self.take_lane()];
        if !self.chords.open {
            return top.into();
        }
        // The matrix: a row per kind, a column per degree; the same one choice, so its cells
        // share one frame.
        let mut grid = Column::new().spacing(0).padding([2, 4]);
        for r in scale.matrix(field.voicing) {
            let mut line = Row::new().spacing(4).align_y(Alignment::Center).height(CELL_H);
            line = line.push(container(caption(r.label.clone())).width(LABEL_W));
            for (d, c) in r.cells.iter().enumerate() {
                let Some(c) = c else {
                    line = line.push(space().width(CELL_W));
                    continue;
                };
                let p = Pick { degree: d, kind: r.kind, mode: field.borrow.clone() };
                let on = current(&p);
                let words = c.name.clone().unwrap_or_else(|| {
                    c.tones.iter().map(|t| crate::model::scales::NOTE_NAMES[usize::from(*t)].to_lowercase()).collect::<Vec<_>>().join(" ")
                });
                let words = text(words).size(theme::CAPTION).wrapping(text::Wrapping::None);
                let root = tint(scale.pc(d as i64));
                // By note: a short bar of the root's colour before the name.
                let label: Element<'_, Message> = match root {
                    Some(ink) => row![bar(ink), words].spacing(4).align_y(Alignment::Center).into(),
                    None => words.into(),
                };
                let g = if on { glow } else { 1.0 };
                let cell = cell_button(label, on, g, msg(ChordMsg::Pick(Some((d, r.kind))))).style(theme::chord_block(on, g, root));
                line = line.push(cell.width(CELL_W));
            }
            grid = grid.push(line);
        }
        let grid = container(grid).style(|_| container::Style {
            border: iced::Border { color: theme::line_strong(), width: 1.0, radius: 10.0.into() },
            ..container::Style::default()
        });
        // The options: groups of one of a few, a toggle, the borrowed mode's chooser.
        let opt = |label: String, on: bool, m: ChordMsg| (label, on, Some(msg(m)));
        let tones = chosen.as_ref().map_or(3, |(_, c)| c.tones.len()).max(1);
        let mut inversion = Vec::new();
        for i in 0..tones {
            let word = match i {
                0 => "root".to_string(),
                1 => "1st".into(),
                2 => "2nd".into(),
                3 => "3rd".into(),
                n => format!("{n}th"),
            };
            inversion.push(opt(word, field.inversion % tones == i, ChordMsg::Inversion(i)));
        }
        let inversion = controls::group_padded(inversion, [1.0, 7.0]);
        let borrowing = self.view.popup == Some(Popup::ChordMode);
        let borrow_label = field.borrow.clone().unwrap_or_else(|| "own scale".into());
        let borrow = anchored(
            button(controls::with_caret(
                text(borrow_label).size(theme::CAPTION).color(if field.borrow.is_some() { theme::text() } else { theme::text_dim() }),
                borrowing,
            ))
            .padding([2, 7])
            .style(theme::trigger(borrowing))
            .on_press(Message::Toggle(Popup::ChordMode)),
            borrowing.then(|| {
                menu::modes_menu(field.borrow.as_deref().unwrap_or(&mode), &self.view.mode_filter, |m| Message::Chords(ChordMsg::Borrow(Some(m))))
            }),
            Align::Start,
            Message::Dismiss,
        );
        let mut borrow_row = row![caption("mode"), borrow].spacing(6).align_y(Alignment::Center);
        if field.borrow.is_some() {
            borrow_row = borrow_row.push(controls::action("own", Some(msg(ChordMsg::Borrow(None)))));
        }
        let voicing = controls::group_padded(
            vec![
                opt("shell".into(), field.voicing == Voicing::Shell, ChordMsg::Voicing(Voicing::Shell)),
                opt("full".into(), field.voicing == Voicing::Full, ChordMsg::Voicing(Voicing::Full)),
            ],
            [1.0, 7.0],
        );
        let line1 = row![caption("inversion"), inversion, space().width(14), borrow_row, space().width(14), caption("voicing"), voicing]
            .spacing(6)
            .align_y(Alignment::Center)
            .height(OPTION_H);
        let rule = controls::group_padded(
            vec![
                opt("snap".into(), field.rule == Rule::Snap, ChordMsg::Rule(Rule::Snap)),
                opt("shift".into(), field.rule == Rule::Shift, ChordMsg::Rule(Rule::Shift)),
                opt("shift + snap strong".into(), field.rule == Rule::ShiftSnap, ChordMsg::Rule(Rule::ShiftSnap)),
            ],
            [1.0, 7.0],
        );
        let timing = controls::group_padded(
            vec![
                opt("now".into(), field.timing == Timing::Now, ChordMsg::Timing(Timing::Now)),
                opt("next beat".into(), field.timing == Timing::Beat, ChordMsg::Timing(Timing::Beat)),
                opt("next bar".into(), field.timing == Timing::Bar, ChordMsg::Timing(Timing::Bar)),
            ],
            [1.0, 7.0],
        );
        let pin = controls::toggle("pin lowest to root", field.pin_lowest, Some(msg(ChordMsg::PinLowest)));
        let mut line2 = row![caption("rule"), rule, space().width(14), pin, space().width(14), caption("timing"), timing]
            .spacing(6)
            .align_y(Alignment::Center)
            .height(OPTION_H);
        // A chord holding every scale note leaves snapping nothing to do.
        if field.rule != Rule::Shift && chosen.as_ref().is_some_and(|(s, c)| s.covered_by(c)) {
            line2 = line2
                .push(space().width(10))
                .push(text("every scale note is a chord tone: snap changes nothing").size(theme::CAPTION).color(theme::text_faint()));
        }
        column![top, grid, line1, line2].spacing(0).padding(Padding { bottom: 8.0, ..Padding::ZERO }).into()
    }

    /// The inspector's chord role row for instrument track `t` (in the override section).
    pub(super) fn chord_role_row(&self, t: TrackId) -> Element<'_, Message> {
        let own = self.chord_role_of(t);
        let id = t.0;
        let opt = |label: &'static str, r: Role| (label.to_string(), own == r, Some(Message::Chords(ChordMsg::Role(id, r))));
        let mut r = row![controls::group(vec![opt("follow", Role::Follow), opt("root only", Role::Root), opt("ignore", Role::Ignore)])]
            .align_y(Alignment::Center);
        if own == Role::Follow && self.chord_lowest() == Some(t) {
            r = r
                .push(space().width(8))
                .push(text("lowest: plays the root").size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None));
        }
        r.into()
    }
}

/// A matrix cell's width.
const CELL_W: f32 = 58.0;

fn timing_word(t: Timing) -> &'static str {
    match t {
        Timing::Now => "now",
        Timing::Beat => "beat",
        Timing::Bar => "bar",
    }
}

/// A matrix cell, lit in the accent when chosen (`glow` its strength: the pulse).
fn cell_button<'a>(label: Element<'a, Message>, on: bool, glow: f32, press: Message) -> iced::widget::Button<'a, Message> {
    button(container(label).center_x(Length::Fill)).padding([2, 7]).height(CELL_H - 4.0).style(theme::chord_block(on, glow, None)).on_press(press)
}

/// A block of the chord row, `w` wide: its label over a colour bar of `tint` (none: the
/// accent), washed in it, lit when `on` (`glow` its strength).
fn block<'a>(label: Element<'a, Message>, on: bool, glow: f32, tint: Option<iced::Color>, w: f32, press: Message) -> Element<'a, Message> {
    let ink = tint.unwrap_or_else(theme::accent);
    let bar = container(space()).width(Length::Fill).height(3).style(theme::fill(theme::fade(ink, if on { 0.95 * glow } else { 0.5 })));
    let body = column![container(label).center_x(Length::Fill).center_y(Length::Fill).height(Length::Fill), bar]
        .padding(Padding { top: 2.0, right: 3.0, bottom: 3.0, left: 3.0 });
    button(body).width(w).height(super::sections::BLOCK_H).padding(0).style(theme::chord_block(on, glow, tint)).on_press(press).into()
}

/// A chord's colour by note: its root's (see `ui::note_colour`), the one source of every note
/// colour.
pub fn root_ink(pc: u8) -> iced::Color {
    crate::ui::note_colour::of(i32::from(pc))
}

/// A small dot of `ink` (the chord playing's root).
fn dot<'a>(ink: iced::Color) -> Element<'a, Message> {
    container(space()).width(6).height(6).style(move |_| container::Style {
        background: Some(iced::Background::Color(ink)),
        border: iced::Border { radius: 3.0.into(), ..iced::Border::default() },
        ..container::Style::default()
    })
    .into()
}

/// A short upright bar of `ink` before a matrix cell's name.
fn bar<'a>(ink: iced::Color) -> Element<'a, Message> {
    container(space()).width(2).height(9).style(move |_| container::Style {
        background: Some(iced::Background::Color(theme::fade(ink, 0.85))),
        border: iced::Border { radius: 1.0.into(), ..iced::Border::default() },
        ..container::Style::default()
    })
    .into()
}

/// Keeps the field's unfolded state from the app's settings.
pub fn open_from_prefs(prefs: &crate::model::project::Prefs) -> bool {
    prefs.chords_open
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::roll::tests_support::app;
    use crate::model::notes::NoteKey;

    /// Two instruments: a bass line low (C2 E2) and chords higher (C4 E4 G4).
    fn two_instruments() -> (Tangents, TrackId, TrackId) {
        let mut a = app();
        let lead = a.studio.synth;
        let _ = a.update(Message::AddInstrument);
        let bass = a.studio.synth;
        a.studio
            .action("notes", |s, k| {
                for (pitch, start) in [(36, 0), (40, 960)] {
                    s.add_note(k, &NoteKey { pitch, start, length: 480 })?;
                }
                Ok(())
            })
            .unwrap();
        a.studio.set_active(0);
        let lead_track = a.studio.synth;
        assert_eq!(lead_track, lead);
        a.studio
            .action("notes", |s, k| {
                for pitch in [60, 64, 67] {
                    s.add_note(k, &NoteKey { pitch, start: 0, length: 480 })?;
                }
                Ok(())
            })
            .unwrap();
        let _ = a.update(Message::Tick(Instant::now()));
        (a, lead, bass)
    }

    fn told(a: &Tangents, t: TrackId, pitch: u8) -> u8 {
        a.chords.maps.map(t, pitch, false, None)
    }

    #[test]
    fn choosing_a_chord_repitches_followers_and_pins_the_lowest() {
        let (mut a, lead, bass) = two_instruments();
        // The project's key: C minor (the default) unless set; use C major.
        let _ = a.update(Message::SetRoot(0));
        let _ = a.update(Message::SetMode("major".into()));
        assert_eq!(a.chord_lowest(), None, "pin lowest is off in a new project");
        let _ = a.update(Message::Chords(ChordMsg::PinLowest));
        assert_eq!(a.chord_lowest(), Some(bass));
        let _ = a.update(Message::Chords(ChordMsg::Pick(Some((4, Kind::Triad)))));
        // Stopped: at once. The lead snaps to G B D; the bass plays G in its octave.
        assert_eq!((told(&a, lead, 60), told(&a, lead, 64), told(&a, lead, 67)), (59, 62, 67));
        assert_eq!((told(&a, bass, 36), told(&a, bass, 40)), (43, 43));
        // First inversion: the bass plays B.
        let _ = a.update(Message::Chords(ChordMsg::Inversion(1)));
        assert_eq!(told(&a, bass, 36), 47);
        // Pin lowest off: the bass follows the rule.
        let _ = a.update(Message::Chords(ChordMsg::PinLowest));
        assert_eq!(told(&a, bass, 36), 35);
        // Roles: the lead ignores, then plays the root only (an undo step each).
        let _ = a.update(Message::Chords(ChordMsg::Role(lead.0, Role::Ignore)));
        assert_eq!(told(&a, lead, 64), 64);
        let _ = a.update(Message::Chords(ChordMsg::Role(lead.0, Role::Root)));
        assert_eq!(told(&a, lead, 64), 71, "B, the bass tone of the first inversion, in E4's octave");
        let _ = a.update(Message::Undo);
        assert_eq!(told(&a, lead, 64), 64, "undo brings ignore back");
        // Shift: diatonic by the chord's degree.
        let _ = a.update(Message::Chords(ChordMsg::Role(lead.0, Role::Follow)));
        let _ = a.update(Message::Chords(ChordMsg::Rule(Rule::Shift)));
        assert_eq!(told(&a, lead, 60), 67);
        // Off: every note as written; the bounce gets nothing.
        let _ = a.update(Message::Chords(ChordMsg::Pick(None)));
        assert_eq!((told(&a, lead, 60), told(&a, bass, 36)), (60, 36));
        assert!(a.studio.chord_maps.is_empty());
    }

    #[test]
    fn the_lowest_track_is_found_again_after_an_edit() {
        let (mut a, lead, bass) = two_instruments();
        let _ = a.update(Message::Chords(ChordMsg::PinLowest));
        let _ = a.update(Message::Chords(ChordMsg::Pick(Some((0, Kind::Triad)))));
        assert_eq!(a.chord_lowest(), Some(bass));
        // The lead goes lower than the bass.
        a.studio.set_active(0);
        a.studio
            .action("low", |s, k| {
                for pitch in [24, 25, 26, 27] {
                    s.add_note(k, &NoteKey { pitch, start: 0, length: 480 })?;
                }
                Ok(())
            })
            .unwrap();
        let _ = a.update(Message::Tick(Instant::now()));
        assert_eq!(a.chord_lowest(), Some(lead));
        let (root, _) = a.studio.key();
        assert_eq!(told(&a, lead, 26) % 12, root, "the lead now plays the root (I)");
    }

    #[test]
    fn keys_choose_basic_chords_and_off() {
        let (mut a, lead, _) = two_instruments();
        let _ = a.update(Message::SetRoot(0));
        let _ = a.update(Message::SetMode("major".into()));
        let _ = a.update(Message::Chords(ChordMsg::Key(Some(3))));
        assert_eq!(a.projects.meta.chords.pick, Some(Pick { degree: 3, kind: Kind::Triad, mode: None }));
        assert_eq!(told(&a, lead, 64), 65, "IV: F A C");
        let _ = a.update(Message::Chords(ChordMsg::Key(Some(9))));
        assert_eq!(a.projects.meta.chords.pick.as_ref().map(|p| p.degree), Some(3), "no tenth degree: nothing");
        let _ = a.update(Message::Chords(ChordMsg::Key(None)));
        assert_eq!(a.projects.meta.chords.pick, None);
    }

    #[test]
    fn a_borrowed_chord_remembers_its_mode() {
        let (mut a, lead, _) = two_instruments();
        let _ = a.update(Message::SetRoot(0));
        let _ = a.update(Message::SetMode("major".into()));
        let _ = a.update(Message::Chords(ChordMsg::Borrow(Some("minor".into()))));
        let _ = a.update(Message::Chords(ChordMsg::Pick(Some((3, Kind::Triad)))));
        // iv of C minor: F Ab C. E4 snaps to Eb? No: to F (64: Eb is not a tone; F 65, C 60).
        assert_eq!(told(&a, lead, 64), 65);
        assert_eq!(told(&a, lead, 67), 68, "G to Ab");
        // Back to the own scale for the matrix: the chosen chord keeps its mode.
        let _ = a.update(Message::Chords(ChordMsg::Borrow(None)));
        assert_eq!(a.projects.meta.chords.pick.as_ref().and_then(|p| p.mode.as_deref()), Some("minor"));
        assert_eq!(told(&a, lead, 67), 68);
        assert_eq!(a.studio.key(), (0, "major".into()), "the project key stays");
    }

    #[test]
    fn choosing_is_not_an_undo_step() {
        let (mut a, lead, _) = two_instruments();
        let _ = a.update(Message::Chords(ChordMsg::Pick(Some((4, Kind::Seventh)))));
        let before = told(&a, lead, 60);
        assert_ne!(before, 60);
        let notes = a.studio.notes();
        let _ = a.update(Message::Undo);
        assert!(a.projects.meta.chords.pick.is_some(), "undo leaves the chord");
        assert_ne!(a.studio.notes(), notes, "it undid the last note edit instead");
    }

    #[test]
    fn a_waiting_chord_comes_in_when_stopped() {
        let (mut a, lead, _) = two_instruments();
        let _ = a.update(Message::SetRoot(0));
        let _ = a.update(Message::SetMode("major".into()));
        // As if playing: a change waiting for a far moment.
        let m = soundcraft_mix::PitchMap::identity();
        let mut up = m;
        up.weak[60] = 72;
        assert!(a.chords.maps.set(lead, &up, Some(i64::MAX - 1)));
        assert!(a.chords.maps.pending(lead));
        a.chords.told.insert(lead, Maps { weak: up.weak, strong: up.strong });
        // Stopped, the tick lands it.
        a.chords_tick();
        assert!(!a.chords.maps.pending(lead));
        assert_eq!(a.chords.maps.map(lead, 60, false, Some(0)), 72);
    }

    #[test]
    fn the_field_is_saved_with_the_project() {
        let (mut a, _, _) = two_instruments();
        let _ = a.update(Message::Chords(ChordMsg::Pick(Some((1, Kind::Ninth)))));
        let _ = a.update(Message::Chords(ChordMsg::Voicing(Voicing::Full)));
        let _ = a.update(Message::Chords(ChordMsg::Timing(Timing::Beat)));
        let text = serde_json::to_string(&a.projects.meta).unwrap();
        let back: crate::model::project::ProjectFile = serde_json::from_str(&text).unwrap();
        assert_eq!(back.chords, a.projects.meta.chords);
        assert_eq!(back.chords.pick, Some(Pick { degree: 1, kind: Kind::Ninth, mode: None }));
    }
}
