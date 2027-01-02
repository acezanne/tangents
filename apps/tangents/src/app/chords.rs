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

use crate::model::chord_params::{ChordParam, Own};
use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::depth::{self, Voiced};
use crate::model::chords::{self, Abs, Kind, LeadIn, Maps, Pick, Role, Rule, Timing, Voicing};
use crate::model::sections::Label;
use crate::ui::controls;
use crate::ui::chevron;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::caption;
use crate::ui::fader;
use crate::ui::knob::KnobInput;
use crate::ui::theme;
use iced::widget::{Row, button, column, container, mouse_area, row, space, text};
use iced::{Alignment, Element, Length, Padding};
use soundcraft_engine::model::TrackId;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// The air over and under the row's blocks, together.
const AIR: f32 = 6.0;
/// Between the events lane and the row, while that lane shows.
const OVER: f32 = 6.0;

#[derive(Clone, Debug, PartialEq)]
pub enum ChordMsg {
    /// A cell: (degree, kind); none: off.
    Pick(Option<(usize, Kind)>),
    /// Shift and a digit: the basic chord of that degree (from 0); none: off.
    Key(Option<usize>),
    /// A modulation: this key and scale from the next beat or bar on, as a chord comes in, with
    /// the chord chosen or none (none, or the project's own: back to it).
    Modulate(Option<(u8, String)>),
    Inversion(usize),
    /// The mode the matrix borrows from (none: the track's own).
    Borrow(Option<String>),
    Rule(Rule),
    Voicing(Voicing),
    PinLowest,
    Timing(Timing),
    /// The lead-in before a change (see `model::chords::lead_window`).
    Lead(LeadIn),
    /// The custom lead-in a place shorter (-1) or longer (+1) along its note values.
    LeadCustom(i32),
    /// Held notes move through the lead-in too, or not.
    LeadHeld,
    /// The transposition depth's slider (see `model::depth`).
    Depth(KnobInput),
    /// Its velocity dimming, on or off.
    DepthDim,
    /// The transition's settings for every chord, or chords in parts by their own.
    Everywhere,
    /// Fold or unfold the matrix.
    Open,
    /// An instrument's role (by track id; follow is the default).
    Role(u64, Role),
    /// An absolute chord chosen (a scratchpad chord, from the panel or the lane).
    Abs(Abs),
    /// The chord panel's own (see `chord_panel`).
    Panel(super::chord_panel::PanelMsg),
}

/// The transition's settings in `f` changed by `m` (depth and its dimming apart: a slider's drag
/// is one step); whether it is a message of theirs.
fn transition_edit(f: &mut chords::Field, m: &ChordMsg) -> bool {
    match m {
        ChordMsg::Rule(r) => f.rule = *r,
        ChordMsg::PinLowest => f.pin_lowest = !f.pin_lowest,
        ChordMsg::Timing(t) => f.timing = *t,
        ChordMsg::Lead(l) => f.lead = *l,
        ChordMsg::LeadCustom(by) => {
            f.lead = LeadIn::Custom;
            f.lead_custom = chords::lead_stepped(f.lead_custom, *by);
        }
        _ => return false,
    }
    true
}

impl ChordState {
    /// The player told of one track alone, at full depth (a project taking over from the piano
    /// room), or of none: whatever it was told before is gone.
    pub(super) fn tell_alone(&mut self, track: Option<(TrackId, Maps)>) {
        self.maps.retain(|t| track.as_ref().is_some_and(|k| k.0 == t));
        self.told.clear();
        self.told_live.clear();
        if let Some((t, m)) = track {
            self.maps.set_depth(depth::Depth::default().now());
            let _ = self.maps.set_played(t, (&depth::mixed(&m), None), None, None, None);
            self.told.insert(t, m.into());
        }
    }
}

/// The player's pitch maps and what the app last told them.
pub struct ChordState {
    pub maps: Arc<soundcraft_mix::PitchMaps>,
    told: HashMap<TrackId, Voiced>,
    /// What live input plays through, as last told (none: keys as struck).
    told_live: HashMap<TrackId, [u8; 128]>,
    /// The free-clock sample the latest change waits for, while it waits.
    pub(super) at: Option<i64>,
    /// Its lead-in (see `model::chords::lead_window`): the free-clock sample it starts at, its
    /// steps.
    lead: Option<(i64, u8)>,
    /// When the latest change told comes in (free clock; none: stopped), and the one before:
    /// a lead-in never reaches back past the chord it leaves.
    last: Option<i64>,
    prev: Option<i64>,
    /// Since when the app runs (the pending pulse's clock).
    since: Instant,
    /// The matrix is unfolded (kept app-wide).
    pub open: bool,
    /// The depth slider held: its travel, its gesture and mark.
    depth_turn: Option<(f32, String, u64)>,
    /// The rows moving the stepped settings, those settings as last told, and whether every
    /// note's threshold is told (the depth moves; see `chord_auto`).
    pub(super) rows: Vec<super::chord_auto::SetRow>,
    pub(super) over: crate::model::chord_params::Over,
    pub(super) moves: bool,
    /// The chord panel's passing state (see `chord_panel`).
    pub panel: super::chord_panel::PanelState,
}

impl Default for ChordState {
    fn default() -> Self {
        ChordState {
            maps: Arc::new(soundcraft_mix::PitchMaps::new()),
            told: HashMap::new(),
            told_live: HashMap::new(),
            at: None,
            lead: None,
            last: None,
            prev: None,
            since: Instant::now(),
            open: false,
            depth_turn: None,
            rows: Vec::new(),
            over: Default::default(),
            moves: false,
            panel: super::chord_panel::PanelState::default(),
        }
    }
}

impl Tangents {
    /// The messages of the chord field.
    pub(super) fn chord_msg(&mut self, m: ChordMsg) {
        if let ChordMsg::Panel(p) = m {
            self.panel_msg(p);
            return;
        }
        self.chord_click(m, false);
    }

    /// A chord clicked (`panel`: in the chord panel's matrix or scratchpad, else on the lane).
    /// On the lane it is only chosen, as by its key. In the panel it also sounds, stopped or
    /// playing, as a short preview on the scale preview's instrument (see
    /// `chord_panel::chord_preview`, silent while recording); the panel's clicks never start a
    /// take while stopped (browsing chords there is listening, not recording), playing they are
    /// recorded as the lane's are.
    pub(super) fn chord_click(&mut self, m: ChordMsg, panel: bool) {
        let heard = match &m {
            ChordMsg::Pick(Some((d, k))) => self.cell_abs(*d, *k),
            ChordMsg::Abs(a) => Some(a.clone()),
            _ => None,
        };
        self.chord_choose(m, !panel || self.player.is_playing());
        if let Some(a) = heard.filter(|_| panel) {
            self.chord_preview(&a);
        }
    }

    /// The basic chord of degree `d` (from 0; none: off) chosen by a controller (see
    /// `chord_drive`): as shift and a digit choose it, but it never begins a take.
    pub(super) fn chord_by_control(&mut self, d: Option<usize>) {
        self.chord_choose(ChordMsg::Key(d), false);
    }

    /// A message of the chord field; `begin`: a chord chosen may begin a take (by hand).
    fn chord_choose(&mut self, m: ChordMsg, begin: bool) {
        // A chord picked in a part: the transition block sets its own (see `panel_parts`).
        if self.picked_open().is_some() {
            let mut f = self.shown_field();
            if transition_edit(&mut f, &m) {
                self.put_own(Own::of(&f));
                return;
            }
        }
        let mut field = self.projects.meta.chords.clone();
        let borrow = field.borrow.clone();
        let mut timed = false;
        // A chord chosen by hand (a chord, or off): what sounded until it comes in.
        let mut hand: Option<(bool, crate::model::sections::Sounding)> = None;
        let before = self.sections.sounding.clone().unwrap_or_else(|| self.hand_sounding());
        // (The events lane keeps the hand's choices alone, not what a part plays.)
        let by_hand = self.hand_sounding();
        match m {
            ChordMsg::Pick(p) => {
                field.pick = p.map(|(degree, kind)| Pick { degree, kind, mode: borrow, abs: None });
                timed = true;
                hand = Some((p.is_some(), before));
            }
            ChordMsg::Abs(a) => {
                field.pick = Some(Pick::of_abs(a));
                timed = true;
                hand = Some((true, before));
            }
            // In scratchpad mode the digits choose the scratchpad's chords.
            ChordMsg::Key(Some(d)) if self.projects.meta.lane_scratch => {
                let Some(a) = self.projects.meta.scratchpad.get(d).cloned() else { return };
                field.pick = Some(Pick::of_abs(a));
                timed = true;
                hand = Some((true, before));
            }
            ChordMsg::Key(d) => {
                let (root, mode) = self.chord_key();
                let len = chords::Scale::of(root, borrow.as_deref().unwrap_or(&mode)).map_or(0, |s| s.len());
                match d {
                    Some(d) if d >= len => return,
                    _ => {}
                }
                field.pick = d.map(|degree| Pick { degree, kind: Kind::Triad, mode: borrow, abs: None });
                timed = true;
                hand = Some((d.is_some(), before));
            }
            ChordMsg::Modulate(to) => {
                field.key = to.map(|(r, m)| (r % 12, m)).filter(|k| *k != self.studio.key());
                // (Chosen again: nothing, unless a part plays, which the hand takes over from.)
                if self.sections.play.is_none() && field.key == self.projects.meta.chords.key {
                    return;
                }
                timed = true;
                hand = Some((true, before));
            }
            ChordMsg::Inversion(i) => {
                field.inversion = i;
                timed = true;
            }
            ChordMsg::Borrow(b) => {
                field.borrow = b;
                self.view.popup = None;
            }
            ChordMsg::Rule(_) | ChordMsg::PinLowest => timed = transition_edit(&mut field, &m),
            ChordMsg::Timing(_) | ChordMsg::Lead(_) | ChordMsg::LeadCustom(_) => {
                transition_edit(&mut field, &m);
            }
            ChordMsg::Everywhere => field.everywhere = !field.everywhere,
            ChordMsg::Voicing(v) => {
                field.voicing = v;
                timed = true;
            }
            ChordMsg::LeadHeld => field.lead_held = !field.lead_held,
            ChordMsg::Depth(i) => {
                self.depth_input(i);
                return;
            }
            ChordMsg::DepthDim => {
                let d = self.shown_field().depth;
                self.depth_step(depth::Depth { dim: !d.dim, ..d });
                return;
            }
            ChordMsg::Panel(_) => return,
            ChordMsg::Open => {
                self.chords.open = !self.chords.open;
                if !self.chords.open {
                    self.chord_preview_stop();
                }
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
        self.put_chord_field(field, hand.is_none());
        self.apply_chords(timed);
        if let Some((chord, before)) = hand {
            self.sections_chosen(chord, at, before, begin);
            self.events_chord(at, by_hand);
        }
    }

    /// The chord field becomes `field`; its `settings` changed: one undo step (choosing a chord
    /// is none).
    fn put_chord_field(&mut self, field: chords::Field, settings: bool) {
        if !settings || self.projects.meta.chords == field {
            self.projects.set_chords(field);
            return;
        }
        self.studio.end_gesture();
        let key = self.studio.gesture("chord settings");
        self.projects.set_chords(field);
        let mark = self.new_mark();
        let r = self.mark_settings(&key, mark);
        self.studio.end_gesture();
        self.report(r);
    }

    /// The chord sounding now: a part's, else the field's choice.
    pub(super) fn sounding_pick(&self) -> Option<&Pick> {
        match &self.sections.sounding {
            Some(s) => s.pick.as_ref(),
            None => self.projects.meta.chords.pick.as_ref(),
        }
    }

    /// The key and scale sounding now: a part's, else the modulation chosen by hand, else the
    /// project's.
    pub(super) fn sounding_key(&self) -> (u8, String) {
        match &self.sections.sounding {
            Some(s) => (s.root, s.mode.clone()),
            None => self.hand_key(),
        }
    }

    /// The key and scale chosen by hand: the modulation, else the project's.
    pub(super) fn hand_key(&self) -> (u8, String) {
        self.projects.meta.chords.key.clone().unwrap_or_else(|| self.studio.key())
    }

    /// The key and scale the chords to choose are in: the active instrument's, moved with the
    /// modulation chosen where it is in the project's.
    pub(super) fn chord_key(&self) -> (u8, String) {
        let own = self.key_of_active();
        if own == self.studio.key() { self.hand_key() } else { own }
    }

    /// The key and scale track `t` hears now: its own; but while a part plays in another key
    /// than the project's, or one is chosen by hand, a track in the project's key hears that,
    /// through the modulation (the map from the one to the other) that goes with it.
    pub(super) fn heard_key(&self, t: TrackId) -> (u8, String, Option<[u8; 128]>) {
        let e = self.effective(t);
        let own = (e.root, e.mode);
        let to = self.sounding_key();
        if to == own || own != self.studio.key() {
            return (own.0, own.1, None);
        }
        let m = chords::Scale::of(own.0, &own.1).zip(chords::Scale::of(to.0, &to.1)).map(|(a, b)| chords::modulation(&a, &b));
        (to.0, to.1, m)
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

    /// What live input on piano roll instrument `t` plays through: its snap, to the scale or to
    /// the nearest tone of the chord that sounds (none on: as struck), whatever the track's role
    /// in the chord field. None: keys as struck.
    pub(super) fn live_snap(&self, t: TrackId) -> Option<[u8; 128]> {
        let s = self.settings_of(t);
        if !(s.snap && s.snap_chord && self.studio.is_roll_track(t)) {
            return self.roll_snap(t);
        }
        let (root, mode, _) = self.heard_key(t);
        let (scale, chord) = chords::realise(self.sounding_pick()?, root, &mode, self.chord_set().voicing)?;
        Some(chords::maps(&scale, &chord, 0, Rule::Snap, Role::Follow).weak)
    }

    /// The free-clock sample the latest change came in at, if it has within the last second.
    pub(super) fn chord_came_in(&self) -> Option<i64> {
        let now = self.sec_free();
        let rate = self.studio.engine.session().sample_rate.as_f64() as i64;
        self.chords.last.filter(|l| (0..rate).contains(&(now - l)))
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

    /// The depth slider's input: a drag is one undo step, as is a wheel step or a reset (100 %).
    fn depth_input(&mut self, i: KnobInput) {
        let now = self.shown_field().depth;
        match i {
            KnobInput::Begin => {
                self.studio.end_gesture();
                let key = self.studio.gesture("transpose depth");
                self.chords.depth_turn = Some((now.percent() / depth::FULL, key, self.new_mark()));
            }
            KnobInput::Drag { dy, fine } => {
                let Some((n, key, mark)) = &mut self.chords.depth_turn else { return };
                *n = fader::dragged(*n, dy, fine);
                let (to, key, mark) = (now.at(*n * depth::FULL), key.clone(), *mark);
                self.put_depth(to, &key, mark);
            }
            KnobInput::End => {
                if self.chords.depth_turn.take().is_some() {
                    self.studio.end_gesture();
                }
            }
            KnobInput::Reset => self.depth_step(now.at(depth::FULL)),
            KnobInput::Step { dir, fine } => self.depth_step(now.at(now.percent() + f32::from(dir) * if fine { 1.0 } else { 5.0 })),
            // No automation yet.
            KnobInput::Lane | KnobInput::Context(_) => {}
        }
    }

    /// The transposition depth becomes `to`: one undo step.
    fn depth_step(&mut self, to: depth::Depth) {
        self.chords.depth_turn = None;
        self.studio.end_gesture();
        let key = self.studio.gesture("transpose depth");
        let mark = self.new_mark();
        self.put_depth(to, &key, mark);
        self.studio.end_gesture();
    }

    /// Within gesture `key`, the depth becomes `to` under `mark` (see `mark_settings`); it is
    /// heard at once.
    fn put_depth(&mut self, to: depth::Depth, key: &str, mark: u64) {
        let mut f = self.shown_field();
        if f.depth == to {
            return;
        }
        if self.picked_open().is_some() {
            f.depth = to;
            self.set_own(Own::of(&f));
        } else {
            self.projects.set_depth(to);
        }
        let r = self.mark_settings(key, mark);
        self.report(r);
        self.apply_chords(false);
    }

    /// The instrument track pinned to the bass tone, if any: of the canvas instruments and the
    /// piano roll instruments that take part (not ignoring the chords).
    pub(super) fn chord_lowest(&self) -> Option<TrackId> {
        if !self.chord_set().pin_lowest {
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
        let field = self.chord_set();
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
    /// takes it (see `roll_tracks::roll_sound`). Live input sounds as
    /// struck unless the track snaps it, to the scale or to the chord (see [`Self::live_snap`]),
    /// and a take is kept at the pitches heard; the role is for playback only. A new chord comes in on
    /// its beat or bar as the canvas instruments' does; a snap change at once.
    ///
    /// Under 100 % of the transposition depth, only some of the notes follow the chord, ranked
    /// over all these tracks together (see `model::depth`); a roll's snap to scale always holds.
    pub(super) fn wanted_maps(&self) -> Vec<(TrackId, Voiced)> {
        let lowest = self.chord_lowest();
        let (insts, rolls) = (self.studio.instruments(), self.studio.roll_tracks());
        let full = insts.iter().map(|i| (*i, self.chord_maps_of(i.track, lowest))).chain(rolls.iter().map(|i| (*i, self.roll_maps(i.track, lowest))));
        // (The chord's own depth, where it has one: see `chord_auto`.)
        let own = self.own_depth();
        let set = if own.is_some() { self.chord_depth() } else { self.projects.meta.chords.depth };
        let moves = self.depth_moves();
        if set.percent() >= depth::FULL && !moves {
            return full.map(|(i, m)| (i.track, m.into())).collect();
        }
        let (ids, tracks): (Vec<TrackId>, Vec<depth::Track>) = full.map(|(i, full)| (i.track, self.depth_track(i, full))).unzip();
        let voiced = depth::voiced(&tracks, &set, moves, self.studio.ticks_per_beat(), self.studio.ticks_per_bar());
        ids.into_iter().zip(voiced).map(|(t, v)| (t, match own {
            Some(d) => v.at_depth(d),
            None => v,
        })).collect()
    }

    /// Instrument `i` as the transposition depth ranks it: `full` its maps, all of the chord
    /// applied.
    fn depth_track(&self, i: crate::studio::Inst, full: Maps) -> depth::Track {
        let base = self.roll_snap(i.track).map_or_else(Maps::identity, |s| Maps { weak: s, strong: s });
        let (root, mode, modulated) = self.heard_key(i.track);
        // A modulation moves every note: the depth is the chord's.
        let base = match modulated.filter(|_| self.chord_role_of(i.track) != Role::Ignore) {
            Some(k) => Maps { weak: k, strong: k }.after(&base.weak),
            None => base,
        };
        let voicing = self.chord_set().voicing;
        let chord = self.sounding_pick().and_then(|p| chords::realise(p, root, &mode, voicing)).map(|(_, c)| c.full).unwrap_or_default();
        depth::Track { notes: if full == base { Vec::new() } else { self.studio.chord_notes_of(i) }, base, full, chord }
    }

    /// Tells the player's table what the field asks for now. `timed`: a new choice, which waits
    /// for the next beat or bar while playing (by the timing); otherwise (an edit, an undo) a
    /// change waits for the moment the last choice waits for, if it still does, else comes in
    /// at once.
    pub(super) fn apply_chords(&mut self, timed: bool) {
        if timed {
            let at = self.chord_landing();
            // The settings as the rows have them where it comes in (see `chord_auto`).
            let wait = self.beats_until(at);
            let part = self.sections.play.as_ref().and_then(|p| p.part_at(p.beat + wait));
            let place = super::chord_auto::SetAt { beat: self.set_now().beat + wait, part };
            self.chords.over = self.over_at(place, self.sec_playing());
            // The lead-in: from the change's moment back, never past the chord it leaves.
            let since = self.chord_since(at);
            let lead = at.zip(since).and_then(|(a, since)| {
                let spb = self.samples_per_beat().max(1.0);
                chords::lead_window(self.chord_set().lead_beats(), since, spb).map(|(len, steps)| (a - len, steps))
            });
            self.apply_chords_led(at, lead);
        } else {
            let pending = self.chords_pending();
            let (at, lead) = if pending { (self.chords.at, self.chords.lead) } else { (None, None) };
            self.apply_chords_led(at, lead);
        }
    }

    /// Beats from when the chord in force came in to free-clock sample `at` (none: unknown, or
    /// no moment to wait for).
    fn chord_since(&self, at: Option<i64>) -> Option<f64> {
        let at = at?;
        let from = if self.chords_pending() { self.chords.prev } else { self.chords.last };
        let spb = self.samples_per_beat().max(1.0);
        Some(from.map_or(f64::INFINITY, |f| (at - f) as f64 / spb))
    }

    /// The incoming scale track `t` walks along in a lead-in: the chord sounding's (its
    /// borrowed mode on the track's root), else the key the track hears.
    pub(super) fn lead_scale(&self, t: TrackId) -> u16 {
        let (root, mode, _) = self.heard_key(t);
        // A chord from outside the key: the scale it brings.
        if let Some(s) = self.sounding_pick().and_then(|p| p.abs.as_ref()).and_then(|a| a.implied.as_ref()).and_then(chords::Implied::scale) {
            return s.mask();
        }
        let mode = self.sounding_pick().and_then(|p| p.mode.clone()).unwrap_or(mode);
        chords::Scale::of(root, &mode).map_or(0, |s| s.mask())
    }

    /// Tells the player's table what the field (or a part) asks for, coming in at free-clock
    /// sample `at` (none: at once), with a lead-in from free-clock sample `lead.0` in `lead.1`
    /// steps (none: jumped to; the field's held-notes switch goes with it).
    pub(super) fn apply_chords_led(&mut self, at: Option<i64>, lead: Option<(i64, u8)>) {
        let lead = lead.filter(|_| at.is_some());
        let was_pending = self.chords_pending();
        self.chords.moves = self.depth_moves();
        let set = self.projects.meta.chords.depth.now();
        self.chords.maps.set_depth(set);
        self.studio.chord_depth = set;
        let want = self.wanted_maps();
        let rolls = self.studio.roll_tracks().iter().map(|i| i.track).collect::<Vec<_>>();
        let held = self.projects.meta.chords.lead_held;
        let mut changed = false;
        for (t, m) in &want {
            let cur = self.chords.told.get(t).cloned().unwrap_or_else(|| Maps::identity().into());
            let led = lead.map(|(from, steps)| soundcraft_mix::PitchLead { from, steps, scale: self.lead_scale(*t), held });
            let live = if rolls.contains(t) { self.live_snap(*t) } else { None };
            let same = cur.same_told(m) && self.chords.told_live.get(t) == live.as_ref();
            if !same && self.chords.maps.set_played(*t, (&depth::mixed(&m.maps), m.notes.clone()), live.as_ref(), at, led) {
                self.chords.told.insert(*t, m.clone());
                match live {
                    Some(l) => self.chords.told_live.insert(*t, l),
                    None => self.chords.told_live.remove(t),
                };
                changed = true;
            }
        }
        let keep: Vec<TrackId> = want.iter().map(|w| w.0).collect();
        self.chords.maps.retain(|t| keep.contains(&t));
        self.chords.told.retain(|t, _| keep.contains(t));
        self.chords.told_live.retain(|t, _| keep.contains(t));
        if changed {
            self.chords.at = at;
            self.chords.lead = lead;
            if !was_pending {
                self.chords.prev = self.chords.last;
            }
            self.chords.last = at.or_else(|| self.sec_playing().then(|| self.sec_free()));
        }
        self.studio.chord_maps = want.into_iter().filter(|(_, m)| !m.is_identity()).collect();
        // Loops following the chords land with them (see `transpose`).
        let pending = self.chords.at.filter(|_| self.chords_pending());
        self.apply_transpose(if changed { at } else { pending });
    }

    /// The free-clock sample a choice made now comes in at (none: at once).
    fn chord_landing(&self) -> Option<i64> {
        let timing = self.timing_now();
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
        self.chord_row_top() + self.chord_row_h() + self.chord_panel_h()
    }

    /// The height of the row's chord and part blocks: a little lower with the matrix folded.
    pub(super) fn chord_block_h(&self) -> f32 {
        if self.chords.open { super::sections::BLOCK_H } else { super::sections::BLOCK_H_SHUT }
    }

    /// The row's height: its blocks and a little air.
    pub(super) fn chord_row_h(&self) -> f32 {
        self.chord_block_h() + AIR
    }

    /// Where the row begins in the field: under the events lane (or a take's), clear of it.
    pub(super) fn chord_row_top(&self) -> f32 {
        let lane = self.events_slot_h();
        if lane > 0.0 { lane + OVER } else { 0.0 }
    }

    /// The scale the field shows: the active instrument's (moved with the modulation chosen, see
    /// [`Self::chord_key`]), or its root in the borrowed mode.
    pub(super) fn chord_scale(&self) -> Option<chords::Scale> {
        let (root, mode) = self.chord_key();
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

    /// A chord's colour-bar inks (see [`theme::chord_bar`]): by note, its root's colour, then
    /// its other tones' in stack order (the tones it has as voiced now); by track none (the
    /// accent, as before).
    pub(super) fn chord_inks(&self, c: &chords::Chord) -> Vec<iced::Color> {
        if !self.look.prefs.note_colours.by_note() {
            return Vec::new();
        }
        c.tones.iter().map(|pc| root_ink(*pc)).collect()
    }

    /// The room the chord row's blocks have across: the visible grid's width, so the last part
    /// ends on the canvas's right edge (the row starts at the bars' left edge). The chevron sits
    /// past it, in the tail where the bar buttons are.
    pub(super) fn chord_room(&self) -> f32 {
        let w = self.view.block(self.studio.total_ticks()).grid_w;
        if w > 0.0 && w < 1.0e5 { w } else { 1200.0 }
    }

    /// The chord row's geometry from the bars' left edge: where the parts end (the grid's right
    /// edge) and the chevron's centre (the middle of the tail: the bar buttons' column).
    pub(super) fn chord_row_geometry(&self) -> (f32, f32) {
        let room = self.chord_room();
        (room, room + crate::model::viewport::TAIL / 2.0)
    }

    /// The unfolded chord lane's blocks (see `model::sections::lane`): half the grid shared by off and the
    /// chords unless crowded. In scratchpad mode there are as many places as the key's chords at
    /// least, so the chord panel's matrix (whose columns sit under the lane's blocks) keeps its
    /// columns whatever the lane shows.
    pub(super) fn lane_fit(&self) -> crate::model::sections::Fit {
        let degrees = self.chord_scale().map_or(7, |s| s.len());
        let n = if self.projects.meta.lane_scratch { self.projects.meta.scratchpad.len() } else { degrees };
        let parts = self.projects.meta.sections.len() + self.projects.meta.structures.len();
        let fixed = if self.parts_playing() { super::sections::CANCEL_W } else { 0.0 };
        crate::model::sections::lane(self.chord_room(), n.max(degrees) + 1, parts, fixed)
    }

    /// The blocks as the lane shows them now: [`Self::lane_fit`]'s over the unfolded matrix; folded,
    /// close together at the left, each as wide as the widest of `words` needs.
    fn lane_fit_now(&self, words: &[String], parts: usize, fixed: f32) -> crate::model::sections::Fit {
        let fit = self.lane_fit();
        if self.chords.open {
            return fit;
        }
        let widest = words.iter().map(|w| theme::text_w(w, theme::TEXT_SM)).fold(0.0, f32::max);
        fit.compact(widest + 10.0, self.chord_room(), words.len() + 1, parts, fixed)
    }

    /// The chord field: one row, the events lane (or a take's) over it (the chord panel,
    /// unfolded by the chevron, is laid out under it by the editors; see `chord_panel`). The
    /// row: "off" and the basic chord of each degree (or, in scratchpad mode, the scratchpad's
    /// chords in order) as blocks washed in their roots' colours, the parts right-aligned to the
    /// grid's right edge (see `sections`), all on one line, the chords sharing half the grid
    /// unless crowded (see [`Self::lane_fit`]); the chevron in the tail beside it, over the bar
    /// buttons.
    pub(super) fn chord_field(&self) -> Element<'_, Message> {
        let field = &self.projects.meta.chords;
        let msg = Message::Chords;
        let row_h = self.chord_row_h();
        let Some(scale) = self.chord_scale() else { return space().height(self.chord_row_top() + row_h).into() };
        let pending = self.chords_pending();
        // A quiet pulse while the chosen chord waits for its beat or bar.
        let glow = if pending { self.pending_pulse() } else { 1.0 };
        let sounding = self.sounding_pick();
        let current = |p: &Pick| sounding == Some(p);
        let tint = |pc: u8| self.chord_tint(pc);
        let row_tints = self.chord_row_tints();
        let scratch = self.projects.meta.lane_scratch;
        let pad = &self.projects.meta.scratchpad;
        let n_chords = if scratch { pad.len() } else { scale.len() };
        let parts = self.projects.meta.sections.len() + self.projects.meta.structures.len();
        let fixed = if self.parts_playing() { super::sections::CANCEL_W } else { 0.0 };
        let (room, _) = self.chord_row_geometry();
        let (key_root, key_mode) = self.panel_key();
        let words: Vec<String> = if scratch {
            pad.iter().map(|a| a.numeral(&scale).unwrap_or_else(|| a.name_in(key_root, &key_mode))).collect()
        } else {
            (0..scale.len()).map(|d| scale.numeral(d)).collect()
        };
        let fit = self.lane_fit_now(&words, parts, fixed);
        let label_for = |numeral: String, name: String, root: Option<iced::Color>| -> Element<'_, Message> {
            match fit.label {
                Label::Full => row![
                    text(numeral).type_size(theme::TEXT_SM).wrapping(text::Wrapping::None),
                    text(name).type_size(9.5).color(root.unwrap_or_else(theme::text_faint)).wrapping(text::Wrapping::None)
                ]
                .spacing(3)
                .align_y(Alignment::End)
                .into(),
                Label::Short => text(numeral).type_size(if fit.chord < 32.0 { theme::CAPTION } else { theme::TEXT_SM }).wrapping(text::Wrapping::None).into(),
                Label::None => space().into(),
            }
        };
        // One chord at a time: off, then the chords, a block each.
        let mut chords_row = Row::new().spacing(fit.gap).align_y(Alignment::Center);
        let off_on = sounding.is_none();
        let size = (fit.chord, self.chord_block_h());
        chords_row = chords_row.push(off_block(fit.label != Label::None, off_on, size, msg(ChordMsg::Pick(None))));
        if scratch {
            let chosen = sounding.and_then(|p| p.abs.as_ref());
            let voicing = field.voicing;
            for a in pad {
                let on = chosen == Some(a);
                let root = tint(a.root);
                let inks = if self.look.prefs.note_colours.by_note() { a.tones(voicing).iter().map(|pc| root_ink(*pc)).collect() } else { Vec::new() };
                let name = a.name_in(key_root, &key_mode);
                let label = match a.numeral(&scale) {
                    Some(num) => label_for(num, name, root),
                    None if fit.label == Label::None => space().into(),
                    None => text(name).type_size(if fit.chord < 40.0 { theme::CAPTION } else { theme::TEXT_SM }).wrapping(text::Wrapping::None).into(),
                };
                chords_row = chords_row.push(block(label, on, if on { glow } else { 1.0 }, root, inks, size, msg(ChordMsg::Abs(a.clone()))));
            }
            if pad.is_empty() {
                let dragging = self.chords.panel.dragging;
                let words = if dragging {
                    "drop it here"
                } else if self.chords.open {
                    "drag chords here from the matrix"
                } else {
                    "the scratchpad is empty: open all chords (the chevron) and drag some in"
                };
                chords_row = chords_row.push(space().width(6)).push(text(words).type_size(theme::CAPTION).color(if dragging { theme::text_dim() } else { theme::text_faint() }).wrapping(text::Wrapping::None));
            }
        } else {
            for d in 0..scale.len() {
                let p = Pick { degree: d, kind: Kind::Triad, mode: field.borrow.clone(), abs: None };
                let root = row_tints.get(d + 1).copied().flatten();
                let inks = scale.chord(d, Kind::Triad, field.voicing).map(|c| self.chord_inks(&c)).unwrap_or_default();
                let on = current(&p);
                let label = label_for(scale.numeral(d), scale.note_name(d).to_lowercase(), root);
                chords_row = chords_row.push(block(label, on, if on { glow } else { 1.0 }, root, inks, size, msg(ChordMsg::Pick(Some((d, Kind::Triad))))));
            }
        }
        let mut top = Row::new().spacing(0).align_y(Alignment::Center).push(chords_row);
        // What plays now (on the active instrument), quietly, where there is room for it.
        let (root, mode, _) = self.heard_key(self.studio.synth);
        let chosen = sounding.and_then(|p| chords::realise(p, root, &mode, field.voicing));
        let spare = room - fit.width(n_chords + 1, parts, fixed) - if scratch && pad.is_empty() { 360.0 } else { 0.0 };
        // The key it is in, away from the project's.
        let key = self.sounding_key();
        if key != self.studio.key() && spare > 150.0 {
            top = top.push(space().width(10));
            top = top.push(text(super::sections::key_words((key.0, &key.1))).type_size(theme::TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None));
        }
        if let Some((s, c)) = chosen.as_ref().filter(|_| spare > 250.0 || (spare > 150.0 && key == self.studio.key())) {
            let tones: Vec<String> = c.tones.iter().map(|t| crate::model::scales::NOTE_NAMES[usize::from(*t)].to_lowercase()).collect();
            let name = c.name.clone().unwrap_or_else(|| s.numeral(c.degree));
            top = top.push(space().width(10));
            // By note: a dot of its root's colour before its name.
            if let Some(ink) = tint(c.full.first().copied().unwrap_or(0)) {
                top = top.push(dot(ink)).push(space().width(5));
            }
            top = top
                .push(text(name).type_size(theme::TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None))
                .push(space().width(4))
                .push(text(tones.join(" ")).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None));
            if pending && spare > 210.0 {
                top = top.push(space().width(4)).push(text(format!("next {}", timing_word(field.timing))).type_size(theme::CAPTION).color(theme::text_faint()));
            }
        }
        let chevron = button(
            container(chevron::fold("chords", self.chords.open, 11.0, theme::text_faint())).center(Length::Fill),
        )
        .width(CHEVRON)
        .height(CHEVRON)
        .padding(0)
        .style(theme::icon_button(self.chords.open))
        .on_press(msg(ChordMsg::Open));
        let chevron = crate::ui::audio_header::tip(chevron.into(), "all chords, the scratchpad and the options");
        // In pick mode the chords and the parts are targets too (see `chord_drive`).
        let parts_row = if self.projects.meta.sections.is_empty() { self.parts_row(&fit) } else { self.pickable(self.parts_row(&fit)) };
        // In scratchpad mode a chord dragged from the panel may be dropped on the lane.
        let drop_here = scratch && self.chords.panel.dragging && self.chords.panel.over_lane;
        let chords_part = container(top).clip(true).style(move |_| container::Style {
            border: iced::Border { color: if drop_here { theme::fade(theme::accent(), 0.7) } else { iced::Color::TRANSPARENT }, width: 1.0, radius: theme::RADIUS_SM.into() },
            ..container::Style::default()
        });
        let pm = |m: super::chord_panel::PanelMsg| Message::Chords(ChordMsg::Panel(m));
        let chords_part = mouse_area(chords_part)
            .on_enter(pm(super::chord_panel::PanelMsg::OverLane(true)))
            .on_exit(pm(super::chord_panel::PanelMsg::OverLane(false)));
        let blocks = row![self.pickable(chords_part.into()), space().width(Length::Fill), space().width(crate::model::sections::BETWEEN), parts_row]
            .align_y(Alignment::Center)
            .width(room)
            .height(row_h);
        let tail = crate::model::viewport::TAIL;
        // The lane's mode toggle at the tail's left, right of the row; the chevron on its middle.
        let ends = iced::widget::stack![
            container(self.lane_toggle()).align_left(tail).center_y(row_h),
            container(chevron).center_x(tail).center_y(row_h)
        ]
        .width(tail)
        .height(row_h);
        let top = row![blocks, ends].align_y(Alignment::Center).height(row_h);
        // The events lane over the row (a chord take's lane in its place while one runs).
        let over = self.chord_row_top() - self.events_slot_h();
        column![self.events_slot(room), space().height(over), top].into()
    }

    /// The lane's mode toggle, right of the chord row (at the tail's left, beside the chevron):
    /// the key's chords (a staircase of blocks) or the scratchpad's (blocks in a tray).
    pub(super) fn lane_toggle(&self) -> Element<'_, Message> {
        let scratch = self.projects.meta.lane_scratch;
        let ink = if scratch { theme::text() } else { theme::text_faint() };
        let b = button(container(icon(if scratch { Icon::ChordsPad } else { Icon::ChordsKey }, 13.0, ink)).center(Length::Fill))
            .width(CHEVRON)
            .height(CHEVRON)
            .padding(0)
            .style(theme::icon_button(scratch))
            .on_press(Message::Chords(ChordMsg::Panel(super::chord_panel::PanelMsg::LaneMode)));
        let tip = if scratch { "the lane plays the scratchpad's chords · click for the key's chords" } else { "the lane plays the key's chords · click for the scratchpad's" };
        crate::ui::audio_header::tip(b.into(), tip)
    }

    /// The note colours' switch (by note or by track), drawn in the colours it goes to, in the margin left of the chord row; no
    /// width while the compact tool row lies over it.
    pub(super) fn note_colours_toggle(&self) -> Element<'_, Message> {
        let notes = self.look.prefs.note_colours.by_note();
        let b = button(container(self.note_colour_lines().view(13.0)).center(Length::Fill))
            .width(CHEVRON)
            .height(CHEVRON)
            .padding(0)
            .style(theme::icon_button(notes))
            .on_press(Message::ToggleNoteColours);
        let b = crate::ui::audio_header::tip(b.into(), if notes { "note colours  n" } else { "track colours  n" });
        container(b).width(if self.tools_compact() && self.panel_over_margin() { 0.0 } else { CHEVRON }).clip(true).into()
    }

    /// The switch's lines (see `ui::colour_lines`): the tracks' colours in the tabs' order, the
    /// instruments' default ones after them.
    pub(super) fn note_colour_lines(&self) -> crate::ui::colour_lines::Lines {
        let tracks: Vec<iced::Color> =
            self.tab_order().into_iter().filter(|ch| *ch != crate::model::mix::Channel::Main).map(|ch| self.channel_color(ch)).collect();
        let spare = theme::INSTRUMENTS.into_iter().map(theme::track_ink);
        crate::ui::colour_lines::Lines::of(self.look.prefs.note_colours.by_note(), &crate::ui::note_colour::table(), &tracks, spare)
    }

    /// A choice of chord setting `p` as a bound control (see `bind`): its options, the one set,
    /// the edit of picking one; while something moves it, the one it is on is lit.
    pub(super) fn chord_choice<'a>(&'a self, p: ChordParam, options: &'a [&'a str], own: usize, pad: [f32; 2], apply: impl Fn(usize) -> ChordMsg + 'a) -> Element<'a, Message> {
        self.bound_segments(
            vec![vec![super::chord_auto::target(p)]],
            None,
            move |driven, pick| {
                let marks: Vec<_> = (0..options.len()).map(|k| super::panel::seg_mark(driven, own, k)).collect();
                let on = driven.unwrap_or(own);
                controls::group_marked(options.iter().enumerate().map(|(k, w)| (w.to_string(), k == on, Some(pick(k)))).collect(), pad, &marks)
            },
            move |k| Message::Chords(apply(k)),
        )
    }

    /// Chord setting `p`'s switch as a bound control, `own` as set, `apply` switching it.
    pub(super) fn chord_switch<'a>(&'a self, p: ChordParam, label: &'a str, own: bool, apply: ChordMsg) -> Element<'a, Message> {
        let axes = vec![vec![super::chord_auto::target(p)]];
        self.bound_toggle(axes, None, own, move |on, mark, press| controls::toggle_marked(label, on, Some(press), mark), move |_| Message::Chords(apply.clone()))
    }

    /// The lead-in's options (see `model::chords::lead_window`): off, an eighth, a quarter or a
    /// custom length (its stepper live only then); and whether held notes move too (live only
    /// with a lead-in). Always the same widgets, whatever is chosen.
    pub(super) fn lead_groups(&self, pad: [f32; 2]) -> (Element<'_, Message>, Element<'_, Message>) {
        const LEADS: [LeadIn; 4] = [LeadIn::Off, LeadIn::Eighth, LeadIn::Quarter, LeadIn::Custom];
        let field = self.shown_field();
        let msg = Message::Chords;
        let own = LEADS.iter().position(|l| *l == field.lead).unwrap_or(0);
        let lead = self.chord_choice(ChordParam::Lead, &["off", "1/8", "1/4", "custom"], own, pad, |k| ChordMsg::Lead(LEADS[k.min(3)]));
        let lead = crate::ui::audio_header::tip(lead, "lead-in: before a chord change, notes walk to the new chord through the scale's tones between");
        let axes = vec![vec![super::chord_auto::target(ChordParam::LeadLength)]];
        let shown = self.shown_set();
        let custom = shown.lead == LeadIn::Custom;
        let driven = self.driven_step(&axes);
        let len = chords::lead_stepped(field.lead_custom, 0);
        let first = (len - chords::LEAD_CUSTOM[0]).abs() < 1e-9;
        let last = (len - chords::LEAD_CUSTOM[chords::LEAD_CUSTOM.len() - 1]).abs() < 1e-9;
        let words = driven.and_then(|k| chords::LEAD_CUSTOM.get(k)).map_or_else(|| chords::lead_words(len), |l| chords::lead_words(*l));
        let (down, up) = (custom && !first, custom && !last);
        let stepper = self.bound_stepper(axes, None, |by| controls::stepper(words, 34.0, down.then(|| by(-1)), up.then(|| by(1))), move |by| msg(ChordMsg::LeadCustom(i32::from(by))));
        let ink = match (driven.is_some(), custom) {
            (true, _) => theme::accent(),
            (_, true) => theme::text(),
            _ => theme::text_faint(),
        };
        let stepper = container(stepper).style(move |_| container::Style { text_color: Some(ink), ..container::Style::default() });
        let stepper = crate::ui::audio_header::tip(stepper.into(), "the custom lead-in's length: 1/32 to a bar, in note values");
        let on = shown.lead != LeadIn::Off;
        let held = controls::toggle("held notes", field.lead_held, on.then(|| msg(ChordMsg::LeadHeld)));
        let held = crate::ui::audio_header::tip(held, "held notes: notes already sounding move through the lead-in too, struck again on each step");
        (row![caption("lead-in"), lead, stepper].spacing(6).align_y(Alignment::Center).into(), held)
    }

    /// The transposition depth (see `model::depth`): its slider and percent, and the velocity
    /// dimming's switch.
    pub(super) fn depth_groups(&self, slider_w: f32) -> (Element<'_, Message>, Element<'_, Message>) {
        let d = self.shown_field().depth;
        let on = |i: KnobInput| Message::Chords(ChordMsg::Depth(i));
        let axes = vec![vec![super::chord_auto::target(ChordParam::Depth)]];
        let driven = axes.first().and_then(|a| a.first()).and_then(|t| self.read_shown(t)).map(|s| s.0 as f32);
        let shown = driven.unwrap_or(d.percent());
        let words = format!("{shown:.0}%");
        let mut f = fader::Fader::new(shown / depth::FULL, words.clone());
        f.horizontal = true;
        f.fill = true;
        f.height = DEPTH_H;
        let slider = container(self.bound_fader(axes, None, f, on)).width(slider_w);
        let ink = if driven.is_some() { theme::accent() } else { theme::text() };
        let value = container(text(words).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None)).width(DEPTH_VALUE_W);
        let value = mouse_area(value).on_double_click(on(KnobInput::Reset));
        let r = row![caption("depth"), slider, value].spacing(6).align_y(Alignment::Center);
        let r = crate::ui::audio_header::tip(r.into(), "depth: how many of the notes the chord moves do move: first those landing on its root, then the fifth, the third, the rest");
        let dim = self.chord_switch(ChordParam::Dim, "velocity dimming", d.dim, ChordMsg::DepthDim);
        let dim = crate::ui::audio_header::tip(dim, "velocity dimming: a note about to move plays quieter, and comes back once it has moved");
        (r, dim)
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
                .push(text("lowest: plays the root").type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None));
        }
        r.into()
    }
}

/// A chord block's foot under its label: the colour bar and the room under it, half each.
pub(super) const BLOCK_FOOT: f32 = 6.0;
/// The depth slider's size at most, and its percent's room.
pub(super) const DEPTH_W: f32 = 120.0;
const DEPTH_H: f32 = 18.0;
pub(super) const DEPTH_VALUE_W: f32 = 32.0;
/// The chevron's size.
const CHEVRON: f32 = 20.0;

fn timing_word(t: Timing) -> &'static str {
    match t {
        Timing::Now => "now",
        Timing::Beat => "beat",
        Timing::Bar => "bar",
    }
}

/// A chord's block's body: its label (as far from the block's top as from the bar) over a colour bar (`inks`: its root's colour, then its
/// other tones'; see [`theme::chord_bar`]; none: `tint`, else the accent).
pub(super) fn block_body<'a>(label: Element<'a, Message>, on: bool, glow: f32, tint: Option<iced::Color>, inks: Vec<iced::Color>) -> Element<'a, Message> {
    let alpha = if on { 0.95 * glow } else { 0.5 };
    let inks = if inks.is_empty() { vec![tint.unwrap_or_else(theme::accent)] } else { inks };
    let bar = container(space()).width(Length::Fill).height(BLOCK_FOOT / 2.0).style(move |_| container::Style {
        background: Some(theme::chord_bar(&inks, alpha)),
        ..container::Style::default()
    });
    column![container(label).center_x(Length::Fill).center_y(Length::Fill).height(Length::Fill), bar]
        .padding(Padding { top: 0.0, right: 3.0, bottom: BLOCK_FOOT / 2.0, left: 3.0 })
        .into()
}

/// A chord's block, in the lane, the panel and the scratchpad alike, `size` (width, height):
/// its body (see [`block_body`]) washed in `tint` (none: the accent), lit when `on` (`glow` its
/// strength); a button pressing `press`.
pub(super) fn block<'a>(label: Element<'a, Message>, on: bool, glow: f32, tint: Option<iced::Color>, inks: Vec<iced::Color>, size: (f32, f32), press: Message) -> Element<'a, Message> {
    super::context::object(button(block_body(label, on, glow, tint, inks)).width(size.0).height(size.1).padding(0).style(theme::chord_block(on, glow, tint)).on_press(press))
}

/// The lane's "off" (`named`: there is room for the word): a block as quiet as the others when it
/// is what is chosen too, only its word and its bar brighter then.
fn off_block<'a>(named: bool, on: bool, size: (f32, f32), press: Message) -> Element<'a, Message> {
    let word: Element<'a, Message> = if named { text("off").type_size(theme::CAPTION).into() } else { space().into() };
    let tint = Some(theme::text_dim());
    let style = theme::chord_block(false, 1.0, tint);
    let b = button(block_body(word, on, 0.75, tint, Vec::new())).width(size.0).height(size.1).padding(0).style(move |t, status| {
        let quiet = style(t, status);
        button::Style { text_color: if on { theme::text() } else { quiet.text_color }, ..quiet }
    });
    super::context::object(b.on_press(press))
}

/// The same block as a plain container, for a `mouse_area` to drive (the chord panel's, which
/// can be dragged): `hot` the pointer on it.
pub(super) fn plain_block<'a>(label: Element<'a, Message>, on: bool, glow: f32, tint: Option<iced::Color>, inks: Vec<iced::Color>, size: (f32, f32), hot: bool) -> Element<'a, Message> {
    block_frame(block_body(label, on, glow, tint, inks), (on, glow, hot), tint, size, theme::BLOCK_RADIUS)
}

/// [`plain_block`]'s ground and edge round `body`, its corners `round`: squarer than the app's
/// blocks it stands close to its neighbours, and its quiet edge thins with the corners (none
/// where they touch).
pub(super) fn block_frame<'a>(body: Element<'a, Message>, (on, glow, hot): (bool, f32, bool), tint: Option<iced::Color>, size: (f32, f32), round: f32) -> Element<'a, Message> {
    let status = if hot { button::Status::Hovered } else { button::Status::Active };
    let edge = if on || hot { 1.0 } else { (round / theme::BLOCK_RADIUS).min(1.0) };
    container(body)
        .width(size.0)
        .height(size.1)
        .style(move |t| {
            let st = theme::chord_block(on, glow, tint)(t, status);
            let border = iced::Border { width: st.border.width * edge, radius: round.into(), ..st.border };
            container::Style { background: st.background, border, shadow: st.shadow, text_color: Some(st.text_color), ..container::Style::default() }
        })
        .into()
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
        assert_eq!(a.projects.meta.chords.pick, Some(Pick { degree: 3, kind: Kind::Triad, mode: None, abs: None }));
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
        a.chords.told.insert(lead, Maps { weak: up.weak, strong: up.strong }.into());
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
        assert_eq!(back.chords.pick, Some(Pick { degree: 1, kind: Kind::Ninth, mode: None, abs: None }));
    }

    /// The look's note colours by note (they may start either way).
    fn by_note(a: &mut Tangents) {
        if !a.look.prefs.note_colours.by_note() {
            let _ = a.update(Message::ToggleNoteColours);
        }
        assert!(a.look.prefs.note_colours.by_note());
    }

    #[test]
    fn a_chords_line_is_its_root_then_a_gradient_through_its_other_tones() {
        let (mut a, _, _) = two_instruments();
        let _ = a.update(Message::SetRoot(0));
        let _ = a.update(Message::SetMode("major".into()));
        by_note(&mut a);
        let scale = a.chord_scale().unwrap();
        let ink = |pc: u8| root_ink(pc);
        // G: g, then b and d from just past the middle to the end.
        let g = scale.chord(4, Kind::Triad, Voicing::Shell).unwrap();
        let inks = a.chord_inks(&g);
        assert_eq!(inks, vec![ink(7), ink(11), ink(2)]);
        let stops = theme::chord_bar_stops(&inks);
        assert_eq!(stops.iter().map(|s| s.0).collect::<Vec<_>>(), [0.0, 0.5, 0.505, 1.0]);
        assert_eq!(stops.iter().map(|s| s.1).collect::<Vec<_>>(), [ink(7), ink(7), ink(11), ink(2)]);
        // G7 shell has four tones; full voicing's 13th seven: the root twice and six more (eight
        // stops, iced's most), evenly over the second half.
        let g7 = scale.chord(4, Kind::Seventh, Voicing::Shell).unwrap();
        assert_eq!(theme::chord_bar_stops(&a.chord_inks(&g7)).len(), 5);
        let g13 = scale.chord(4, Kind::Thirteenth, Voicing::Full).unwrap();
        let st = theme::chord_bar_stops(&a.chord_inks(&g13));
        assert_eq!(st.len(), 8);
        assert!(st.windows(2).all(|w| w[0].0 < w[1].0) && st[7].0 == 1.0);
        // The shell 13th: the notes it has as voiced now (g b f e).
        let shell = scale.chord(4, Kind::Thirteenth, Voicing::Shell).unwrap();
        assert_eq!(a.chord_inks(&shell), vec![ink(7), ink(11), ink(5), ink(4)]);
        // A fifth: g then d alone over the second half; one ink: a plain fill.
        let five = scale.chord(4, Kind::Fifth, Voicing::Shell).unwrap();
        assert_eq!(theme::chord_bar_stops(&a.chord_inks(&five)).iter().map(|s| s.1).collect::<Vec<_>>(), [ink(7), ink(7), ink(2), ink(2)]);
        assert!(matches!(theme::chord_bar(&a.chord_inks(&g), 0.5), iced::Background::Gradient(_)));
        assert_eq!(theme::chord_bar(&[ink(7)], 0.5), iced::Background::Color(theme::fade(ink(7), 0.5)));
        // By track: no note colours, the accent as before.
        let _ = a.update(Message::ToggleNoteColours);
        assert!(a.chord_inks(&g).is_empty());
    }

    #[test]
    fn the_row_and_the_matrix_draw_the_same_blocks() {
        // One block function draws both (see `block`); what it is given for a chord is the same
        // in the row and in the matrix's triad row: its tint and its line's inks.
        let (mut a, _, _) = two_instruments();
        by_note(&mut a);
        let field = a.projects.meta.chords.clone();
        let scale = a.chord_scale().unwrap();
        let rows = scale.matrix(field.voicing);
        let triads = rows.iter().find(|r| r.kind == Kind::Triad).unwrap();
        let tints = a.chord_row_tints();
        for d in 0..scale.len() {
            let row = scale.chord(d, Kind::Triad, field.voicing).unwrap();
            let cell = triads.cells[d].as_ref().unwrap();
            assert_eq!(a.chord_inks(&row), a.chord_inks(cell), "degree {d}");
            assert_eq!(tints[d + 1], a.chord_tint(scale.pc(d as i64)), "degree {d}");
        }
        // The view builds with the matrix open and closed.
        let _ = a.chord_field();
        a.chords.open = true;
        let _ = a.chord_field();
    }

    #[test]
    fn the_parts_end_on_the_canvas_edge_and_the_chevron_sits_over_the_bar_buttons() {
        use crate::model::viewport::GUTTER;
        let (mut a, _, _) = two_instruments();
        for bars in [1, 4, 16] {
            let r = a.studio.action("bars", |s, k| s.set_bars(k, bars));
            a.report(r);
            for avail in [560.0, 700.0, 900.0, 1240.0, 1700.0] {
                for open in [false, true] {
                    a.view.avail_w = avail;
                    a.view.synth_open = open;
                    let block = a.view.block(a.studio.total_ticks());
                    let (parts_right, chevron) = a.chord_row_geometry();
                    let what = format!("{bars} bars in {avail}, inspector {open}");
                    // The editors' canvases are the block wide; the grid ends `TAIL` before.
                    assert!((GUTTER + parts_right - crate::ui::timeline::right(block.width())).abs() < 0.01, "{what}");
                    let (_, buttons) = crate::ui::piano_roll::tail_buttons(iced::Size::new(block.width(), 400.0));
                    assert!(buttons.iter().all(|(_, c)| (c.x - GUTTER - chevron).abs() < 0.01), "{what}");
                }
            }
        }
        // Crowded: seven chords, off and eight parts, one playing (its ✕), fit in the room left at
        // 960 × 640 with the inspector open.
        a.view.avail_w = 960.0 - theme::RAIL_W - a.view.pane_w;
        a.view.synth_open = true;
        let (room, _) = a.chord_row_geometry();
        let fit = crate::model::sections::lane(room, 8, 8, crate::app::sections::CANCEL_W);
        assert!(fit.width(8, 8, crate::app::sections::CANCEL_W) <= room + 0.5, "{fit:?} in {room}");
    }

    #[test]
    fn lead_in_options_are_saved_and_old_files_load_an_eighth() {
        let (mut a, _, _) = two_instruments();
        assert_eq!(a.projects.meta.chords.lead, LeadIn::Off, "a new project: off");
        let _ = a.update(Message::Chords(ChordMsg::LeadCustom(1)));
        assert_eq!((a.projects.meta.chords.lead, a.projects.meta.chords.lead_beats()), (LeadIn::Custom, 1.0), "3/16 to 1/4");
        let _ = a.update(Message::Chords(ChordMsg::LeadHeld));
        let text = serde_json::to_string(&a.projects.meta).unwrap();
        let back: crate::model::project::ProjectFile = serde_json::from_str(&text).unwrap();
        assert_eq!(back.chords, a.projects.meta.chords);
        assert!(back.chords.lead_held);
        // A file from before lead-ins.
        let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let c = v["chords"].as_object_mut().unwrap();
        for k in ["lead", "lead_custom", "lead_held"] {
            c.remove(k);
        }
        let old: crate::model::project::ProjectFile = serde_json::from_value(v).unwrap();
        assert_eq!((old.chords.lead, old.chords.lead_beats(), old.chords.lead_held), (LeadIn::Eighth, 0.5, false));
        let _ = a.update(Message::Chords(ChordMsg::Lead(LeadIn::Off)));
        assert_eq!(a.projects.meta.chords.lead_beats(), 0.0);
    }

    #[test]
    fn the_note_colours_switch_shows_the_colouring_it_goes_to() {
        use crate::ui::colour_lines::TRACKS;
        let (mut a, _, _) = two_instruments();
        if a.look.prefs.note_colours.by_note() {
            let _ = a.update(Message::ToggleNoteColours);
        }
        let l = a.note_colour_lines();
        let table = crate::ui::note_colour::table();
        assert!(!l.upright && l.inks.iter().all(|c| table.contains(c)), "by track: level lines in the note colours");
        let _ = a.update(Message::ToggleNoteColours);
        let l = a.note_colour_lines();
        let tracks: Vec<_> = a.tab_order().into_iter().filter(|c| *c != crate::model::mix::Channel::Main).map(|c| a.channel_color(c)).collect();
        assert!(l.upright && l.inks.len() == TRACKS, "by note: upright ones");
        assert!(tracks.len() >= 3 && l.inks[..3] == tracks[..3], "the tracks' own, in their order: {l:?}");
        // A track's colour picked shows at once.
        let picked = iced::Color::from_rgb8(1, 200, 3);
        let t = a.studio.instruments()[0].track;
        a.set_color(t, Some(picked));
        assert_eq!(a.note_colour_lines().inks[0], theme::track_ink(picked));
    }
}
