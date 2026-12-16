//! A track's own settings (key, scale, grid, shuffle; see `model::settings`) and its colour:
//! what the app reads them for, and what changing them does.
//!
//! - Key and scale (instruments): the instrument's shapes render in its own scale; the canvas'
//!   pitch lines and the piano roll's scale hints follow the *active* instrument's.
//! - Grid: the track's shapes render on it, and its editor snaps and draws lines on it (the piano
//!   roll, lane and canvas the active instrument's; each drum grid its own track's).
//! - Shuffle: the track plays with its own amount (the engine's per-track swing).
//!
//! A change of key, scale or grid re-renders under a fresh canvas mark, so it is one undo step
//! with the notes it changes (and undo brings the old setting back). The shuffle, like the
//! global one, is a playing control and not an undo step; so is the colour.
//!
//! The colour picker's custom colours are the app's, not the project's: kept in the prefs, and
//! filling or clearing a slot is not an undo step either.

use super::{Message, Tangents};
use crate::model::grid::Grid;
use crate::model::render::ScaleMap;
use crate::model::settings::{self, Effective, Global, TrackSettings};
use crate::ui::{palette, theme};
use iced::Color;
use soundcraft_engine::model::TrackId;

/// While the system colour panel is open: the track it colours, the colour last taken from it,
/// and, when it was opened from an empty custom slot, that slot and the colour it started at.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorPanel {
    pub track: TrackId,
    pub last: String,
    pub slot: Option<(usize, String)>,
}

/// One override changed (`None`: follow the global setting again).
#[derive(Debug, Clone, PartialEq)]
pub enum Ov {
    Root(Option<u8>),
    Mode(Option<String>),
    Grid(Option<Grid>),
    Swing(Option<f32>),
    /// An audio one-shot keeps playing across wraps (see `settings::Keep`).
    Keep(Option<settings::Keep>),
}

impl Tangents {
    /// The project's own settings.
    pub(super) fn global(&self) -> Global {
        let (root, mode) = self.studio.key();
        Global { root, mode, grid: self.view.grid, swing: self.studio.swing() }
    }

    pub(super) fn settings_of(&self, t: TrackId) -> TrackSettings {
        settings::of(&self.projects.meta.tracks, t.0)
    }

    /// What track `t` plays and draws with.
    pub(super) fn effective(&self, t: TrackId) -> Effective {
        self.settings_of(t).effective(&self.global())
    }

    pub(super) fn grid_of(&self, t: TrackId) -> Grid {
        self.effective(t).grid
    }

    /// The active instrument's grid.
    pub(super) fn grid_of_active(&self) -> Grid {
        self.grid_of(self.studio.synth)
    }

    /// The active instrument's key and scale.
    pub(super) fn key_of_active(&self) -> (u8, String) {
        let e = self.effective(self.studio.synth);
        (e.root, e.mode)
    }

    /// Instrument `i`'s scale.
    pub(super) fn inst_scale(&self, i: usize) -> ScaleMap {
        match self.studio.instruments().get(i) {
            Some(inst) => {
                let e = self.effective(inst.track);
                ScaleMap::new(e.root, &e.mode)
            }
            None => self.scale_map(),
        }
    }

    /// The track the panel's override section is for: the inspected instrument or drum track.
    pub(super) fn override_track(&self) -> Option<(TrackId, bool)> {
        use crate::model::mix::Channel;
        let ch = self.tab();
        let drums = matches!(ch, Channel::Drums | Channel::DrumTrack(_));
        if !drums && !matches!(ch, Channel::Inst(_) | Channel::Roll(_)) {
            return None;
        }
        self.studio.channel_track(ch).map(|t| (t, drums))
    }

    /// Changes one of track `t`'s overrides.
    pub(super) fn set_override(&mut self, t: TrackId, ov: Ov) {
        let old = self.settings_of(t);
        let mut s = old.clone();
        match ov {
            Ov::Swing(a) => {
                s.swing = a.map(|a| f64::from(a.clamp(0.0, 1.0)));
                self.studio.set_track_swing(t, a);
                let mut all = self.projects.meta.tracks.clone();
                settings::put(&mut all, t.0, s);
                self.projects.set_tracks(all);
                return;
            }
            Ov::Root(r) => s.root = r.map(|r| r % 12),
            Ov::Mode(m) => s.mode = m,
            Ov::Grid(g) => s.grid = g.map(Grid::label),
            Ov::Keep(k) => s.keep = k,
        }
        self.view.popup = None;
        if s == old {
            return;
        }
        let mut all = self.projects.meta.tracks.clone();
        settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        // Re-render (the track's shapes may change) under a fresh mark: one undo step.
        let shapes = self.canvas.shapes.clone();
        self.edit_shapes("override", shapes);
        self.clamp_view();
        // A piano roll instrument's snap follows its key and scale.
        self.apply_chords(false);
    }

    // ---- colours ---------------------------------------------------------------------------

    /// Track `t`'s picked colour, if it has one.
    fn picked(&self, t: TrackId) -> Option<Color> {
        self.projects.meta.colors.get(&t.0.to_string()).and_then(|c| palette::parse_hex(c))
    }

    /// Instrument `i`'s colour.
    pub(super) fn inst_color(&self, i: usize) -> Color {
        self.studio.instruments().get(i).and_then(|inst| self.picked(inst.track)).unwrap_or_else(|| theme::instrument(i))
    }

    /// Every instrument's colour, in order.
    pub(super) fn inst_colors(&self) -> Vec<Color> {
        self.studio.instruments().iter().enumerate().map(|(i, inst)| self.picked(inst.track).unwrap_or_else(|| theme::instrument(i))).collect()
    }

    /// Every instrument's colour as drawn (see `theme::track_ink`).
    pub(super) fn inst_inks(&self) -> Vec<Color> {
        self.inst_colors().into_iter().map(theme::track_ink).collect()
    }

    /// Drum track `t`'s colour.
    pub(super) fn drum_color(&self, t: TrackId) -> Color {
        self.picked(t).unwrap_or_else(|| theme::drum(self.studio.drum_number(t)))
    }

    /// Audio track `t`'s colour.
    pub(super) fn audio_color(&self, t: TrackId) -> Color {
        self.picked(t).unwrap_or_else(|| theme::audio(self.studio.audio_number(t)))
    }

    /// Track `t`'s picked colour, if it has one.
    pub(super) fn picked_color(&self, t: TrackId) -> Option<Color> {
        self.picked(t)
    }

    /// Main's colour (main can have its own too).
    pub(super) fn main_color(&self) -> Color {
        self.studio.channel_track(crate::model::mix::Channel::Main).and_then(|t| self.picked(t)).unwrap_or(theme::main_channel())
    }

    /// Gives track `t` a colour, or its default again. Not an undo step.
    pub(super) fn set_color(&mut self, t: TrackId, c: Option<Color>) {
        self.projects.set_color(t.0, c.map(palette::hex));
        if c.is_none() {
            self.view.popup = None;
        }
    }

    /// The colour picker's "system…": the OS colour panel, for the inspected track (and, from an
    /// empty custom slot, for that slot too). False where there is no panel (or in tests).
    pub(super) fn open_system_colors(&mut self, t: TrackId, start: Color, slot: Option<usize>) -> bool {
        if !self.dialogs || !super::os_color::open(start) {
            return false;
        }
        // The panel is shared: a slot it was filling before keeps what it got.
        self.panel_color(None);
        self.view.popup = None;
        let h = palette::hex(start);
        self.color_panel = Some(ColorPanel { track: t, last: h.clone(), slot: slot.map(|s| (s, h)) });
        true
    }

    /// While the OS colour panel is open: its colour goes to the track it was opened for.
    pub(super) fn poll_system_colors(&mut self) {
        if self.color_panel.is_some() {
            self.panel_color(super::os_color::read());
        }
    }

    /// The colour panel shows `c` (`None`: it was closed). A new colour goes to the track; once
    /// closed, the last one also fills the custom slot it was opened from, if it changed (closed
    /// without a change, the slot stays empty).
    pub(super) fn panel_color(&mut self, c: Option<Color>) {
        let Some(mut p) = self.color_panel.take() else { return };
        match c {
            Some(c) => {
                let h = palette::hex(c);
                if h != p.last {
                    self.projects.set_color(p.track.0, Some(h.clone()));
                    p.last = h;
                }
                self.color_panel = Some(p);
            }
            None => {
                if let Some((slot, start)) = p.slot
                    && p.last != start
                {
                    self.set_custom(slot, palette::parse_hex(&p.last));
                }
            }
        }
    }

    /// A click on custom slot `slot` for track `t`: a filled one gives the track its colour; an
    /// empty one opens the system colour panel to fill it (where there is none, it takes the hex
    /// field's colour, or else the track's own) and gives the track that colour too.
    pub(super) fn pick_custom(&mut self, t: TrackId, slot: usize) {
        let Some(&held) = self.custom_colors.get(slot) else { return };
        if let Some(c) = held {
            self.set_color(t, Some(c));
            return;
        }
        let start = self.track_color(t);
        if self.open_system_colors(t, start, Some(slot)) {
            return;
        }
        let c = palette::parse_hex(&self.view.color_text).unwrap_or(start);
        self.set_custom(slot, Some(c));
        self.set_color(t, Some(c));
    }

    /// Custom slot `slot` holds `c` now (`None`: empty again), saved in the prefs at once.
    pub(super) fn set_custom(&mut self, slot: usize, c: Option<Color>) {
        let Some(held) = self.custom_colors.get_mut(slot) else { return };
        *held = c;
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.custom_colors = palette::customs_to(&self.custom_colors);
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    /// The messages of this module.
    pub(super) fn settings_message(&mut self, m: Message) {
        match m {
            Message::ToggleOverrides => self.view.toggle_head(crate::state::HeadPanel::Overrides),
            Message::Override(t, ov) => self.set_override(TrackId(t), ov),
            Message::SetColor(t, c) => self.set_color(TrackId(t), c),
            Message::ColorText(s) => self.view.color_text = s,
            Message::ColorTyped(t) => {
                if let Some(c) = palette::parse_hex(&self.view.color_text) {
                    self.set_color(TrackId(t), Some(c));
                    self.view.popup = None;
                }
            }
            Message::SystemColor(t) => {
                let start = self.track_color(TrackId(t));
                self.open_system_colors(TrackId(t), start, None);
            }
            Message::CustomColor(t, slot) => self.pick_custom(TrackId(t), slot),
            Message::ClearCustom(slot) => self.set_custom(slot, None),
            _ => {}
        }
    }

    /// Track `t`'s colour, whatever kind of track it is.
    pub(super) fn track_color(&self, t: TrackId) -> Color {
        if self.studio.is_drum_track(t) {
            return self.drum_color(t);
        }
        if self.studio.is_audio_track(t) {
            return self.audio_color(t);
        }
        if self.studio.is_roll_track(t) {
            return self.roll_color(t);
        }
        match self.studio.instruments().iter().position(|i| i.track == t) {
            Some(i) => self.inst_color(i),
            None => self.main_color(),
        }
    }
}

/// Gives the studio's audio tracks the time stretches of `tracks` (see `Studio::set_grains`).
/// Also their loops' windows and phases (`Studio::set_loop_extras`).
pub fn apply_grains(studio: &mut crate::studio::Studio, tracks: &settings::Tracks) {
    studio.set_grains(tracks.iter().filter_map(|(id, s)| Some((TrackId(id.parse().ok()?), s.grain_set()?))));
    studio.set_keep_pitch(tracks.iter().filter(|(_, s)| s.keep_pitch).filter_map(|(id, _)| Some(TrackId(id.parse().ok()?))));
    studio.set_cut_seams(tracks.iter().filter(|(_, s)| s.cut_seams).filter_map(|(id, _)| Some(TrackId(id.parse().ok()?))));
    studio.set_loop_extras(tracks.iter().filter_map(|(id, s)| {
        let extra = crate::audio_tracks::LoopExtra { window: s.window.map(|w| (w.from, w.bars)), phase: s.phase };
        (extra != crate::audio_tracks::LoopExtra::default()).then(|| Some((TrackId(id.parse().ok()?), extra)))?
    }));
}

/// Gives the studio's tracks the shuffle amounts of `tracks` (and the others none of their own).
pub fn apply_swings(studio: &mut crate::studio::Studio, tracks: &settings::Tracks) {
    for t in studio.tracks_with_swing() {
        studio.set_track_swing(t, None);
    }
    for (id, s) in tracks {
        // Only tracks that are there: the settings keep those of removed tracks for an undo.
        if let (Ok(id), Some(a)) = (id.parse::<u64>(), s.swing)
            && studio.engine.session().track(TrackId(id)).is_some()
        {
            studio.set_track_swing(TrackId(id), Some(a as f32));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Ov;
    use crate::app::Message;
    use crate::app::roll::tests_support::app;
    use crate::model::grid::{CYCLE, Grid, Steps};
    use crate::model::notes::NoteKey;
    use crate::model::shapes::{Anchor, Pt, Shape};
    use crate::ui::canvas::CanvasInput;
    use crate::ui::palette;

    fn line(inst: usize, t0: f64, t1: f64, d: f64) -> Shape {
        Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst,
            anchors: vec![Anchor::corner(Pt::new(t0, d)), Anchor::corner(Pt::new(t1, d))],
            ..Default::default()
        }
    }

    #[test]
    fn plus_copies_the_last_bar_of_every_track_in_one_undo_step() {
        let mut a = app();
        let extra = a.studio.action("setup", |s, k| {
            s.add_note(k, &NoteKey { pitch: 60, start: 3 * 960, length: 960 })?;
            s.add_note(k, &NoteKey { pitch: 62, start: 0, length: 240 })?;
            s.set_drum_hit(k, 0, 0, 240, true)?;
            s.set_drum_hit(k, 2, 1920, 240, true)?;
            s.add_point(k, "cutoff", 960, 0.3)?;
            s.add_drum_track(k, crate::model::drums::DRUM_SYNTH)
        });
        let extra = extra.unwrap();
        a.studio.focus_drums(extra);
        a.studio.action("hit", |s, k| s.set_drum_hit(k, 1, 480, 240, true).map(drop)).unwrap();
        a.edit_shapes("draw", vec![line(0, 1.0, 3.0, 2.0)]);
        let hits = |a: &crate::app::Tangents| a.studio.drum_hits_of(a.studio.base_drums).len() + a.studio.drum_hits_of(extra).len();
        let (notes, rendered, h, points) =
            (a.studio.notes().len(), a.studio.rendered().len(), hits(&a), a.studio.lane_points(a.studio.synth, "cutoff").len());
        let _ = a.update(Message::Canvas(CanvasInput::Bars(crate::model::bars::BarStep::Add)));
        assert_eq!(a.studio.bars(), 2);
        assert_eq!(a.studio.notes().len(), 2 * notes);
        assert!(a.studio.notes().contains(&NoteKey { pitch: 60, start: 3 * 960 + CYCLE, length: 960 }));
        assert_eq!(hits(&a), 2 * h, "every drum track's hits doubled");
        assert_eq!(a.studio.drum_hits_of(extra), vec![(1, 480), (1, 480 + CYCLE)]);
        assert_eq!(a.studio.lane_points(a.studio.synth, "cutoff").len(), 2 * points);
        assert_eq!(a.canvas.shapes.len(), 2);
        assert_eq!(a.studio.rendered().len(), 2 * rendered, "the copied shape renders");
        let _ = a.update(Message::Undo);
        assert_eq!((a.studio.bars(), a.studio.notes().len(), hits(&a), a.canvas.shapes.len()), (1, notes, h, 1), "one undo step");
        assert!(a.status.is_none(), "{:?}", a.status);
    }

    #[test]
    fn an_instrument_renders_in_its_own_key_and_grid_and_undo_brings_the_global_back() {
        let mut a = app();
        let _ = a.update(Message::AddInstrument);
        a.edit_shapes("draw", vec![line(0, 0.7, 2.2, 0.0), line(1, 0.7, 2.2, 0.0)]);
        let first = |a: &crate::app::Tangents, i: usize| a.studio.rendered().into_iter().filter(|n| n.inst == i).map(|n| n.key).collect::<Vec<_>>();
        let (zero, one) = (first(&a, 0), first(&a, 1));
        assert_eq!(zero, one, "both on the project's key and grid");
        let t1 = a.studio.instruments()[1].track;
        let _ = a.update(Message::Override(t1.0, Ov::Root(Some(2))));
        let _ = a.update(Message::Override(t1.0, Ov::Grid(Some(Grid { den: 7, triplet: false }))));
        assert_eq!(first(&a, 0), zero, "the other instrument stays");
        let one = first(&a, 1);
        assert!(one.iter().all(|n| n.pitch == zero[0].pitch + 2), "its own root: {one:?}");
        let seven = Steps::per_cycle(7);
        let on_seven = |t: i64| (0..=7).any(|k| seven.at(k) == t);
        assert!(one.iter().all(|n| on_seven(n.start) && on_seven(n.end())), "on its own 1/7 grid: {one:?}");
        assert!(zero.iter().all(|n| n.start % 240 == 0) && zero != one);
        // The piano roll and canvas lines follow the active instrument.
        a.set_active(1);
        assert_eq!((a.key_of_active().0, a.grid_of_active().den), (2, 7));
        a.set_active(0);
        assert_eq!((a.key_of_active().0, a.grid_of_active().den), (0, 16));
        let _ = a.update(Message::Undo);
        assert_eq!(a.grid_of(t1), Grid::default(), "undo brings the global grid back");
        assert_eq!(a.effective(t1).root, 2);
        let _ = a.update(Message::Undo);
        assert_eq!(first(&a, 1), zero, "and the key, with the notes");
        assert!(a.projects.meta.tracks.is_empty());
    }

    #[test]
    fn a_track_shuffles_on_its_own_without_an_undo_step() {
        let mut a = app();
        let t = a.studio.base_drums;
        let undo = a.studio.engine.can_undo();
        let _ = a.update(Message::Override(t.0, Ov::Swing(Some(0.6))));
        assert_eq!(a.studio.track_swing(t), Some(0.6));
        assert_eq!(a.effective(t).swing, 0.6);
        assert_eq!(a.effective(a.studio.synth).swing, a.studio.swing(), "the others follow the global one");
        assert_eq!(a.studio.engine.can_undo(), undo, "not an undo step");
        assert_eq!(crate::model::settings::of(&a.projects.meta.tracks, t.0).swing, Some(0.6_f32 as f64));
        let _ = a.update(Message::Override(t.0, Ov::Swing(None)));
        assert_eq!(a.studio.track_swing(t), None);
        assert!(a.projects.meta.tracks.is_empty());
    }

    #[test]
    fn a_drum_track_steps_on_its_own_grid() {
        let mut a = app();
        let t = a.studio.base_drums;
        let _ = a.update(Message::Override(t.0, Ov::Grid(Some(Grid { den: 7, triplet: false }))));
        let steps = a.grid_of(t).steps_in(a.studio.ticks_per_bar());
        assert_eq!(steps, Steps::per_cycle(7));
        for k in [0, 3, 6] {
            a.studio.action("hit", |s, key| s.set_drum_hit(key, 7, steps.at(k), steps.len(k), true).map(drop)).unwrap();
        }
        let hits = a.studio.drum_hits_of(t);
        assert!([0, 1646, 3291].iter().all(|at| hits.contains(&(7, *at))), "{hits:?}");
    }

    #[test]
    fn the_grid_field_takes_1_to_67_and_ignores_the_rest() {
        let mut a = app();
        let _ = a.update(Message::Toggle(crate::state::Popup::Grid));
        for bad in ["0", "68", "x"] {
            let _ = a.update(Message::GridText(bad.into()));
            let _ = a.update(Message::GridTyped);
            assert_eq!(a.view.grid, Grid::default(), "{bad}");
        }
        let _ = a.update(Message::GridText("13".into()));
        let _ = a.update(Message::GridTyped);
        assert_eq!((a.view.grid.label(), a.projects.meta.grid.as_str()), ("1/13".to_string(), "1/13"));
        assert!(a.view.popup.is_none());
    }

    #[test]
    fn colours_change_without_an_undo_step_and_come_back_with_the_project() {
        let mut a = app();
        let t = a.studio.synth;
        let pink = palette::PALETTE[7];
        let _ = a.update(Message::SetColor(t.0, Some(pink)));
        assert!(palette::same(a.inst_color(0), pink));
        assert!(!a.studio.engine.can_undo());
        let _ = a.update(Message::Toggle(crate::state::Popup::Colour));
        let _ = a.update(Message::ColorText("#12345".into()));
        let _ = a.update(Message::ColorTyped(t.0));
        assert!(palette::same(a.inst_color(0), pink), "a bad hex changes nothing");
        let _ = a.update(Message::ColorText("7fe3ff".into()));
        let _ = a.update(Message::ColorTyped(t.0));
        assert_eq!(a.projects.meta.colors.get(&t.0.to_string()).map(String::as_str), Some("#7fe3ff"));
        let d = a.studio.base_drums;
        let _ = a.update(Message::SetColor(d.0, Some(pink)));
        assert!(palette::same(a.drum_color(d), pink));
        let _ = a.update(Message::SetColor(t.0, None));
        assert!(palette::same(a.inst_color(0), crate::ui::theme::instrument(0)), "back to its default");
    }

    #[test]
    fn a_new_arrangement_s_synth_is_the_signature_red() {
        let a = app();
        assert!(palette::same(a.inst_color(0), crate::ui::theme::SIGNATURE));
        assert_eq!(palette::hex(a.inst_color(0)), "#b84e4d");
        assert!(a.projects.meta.colors.is_empty(), "a default, not a picked colour");
    }

    #[test]
    fn an_empty_custom_slot_takes_the_picked_colour_and_gives_it_to_the_track() {
        let mut a = app();
        let t = a.studio.synth;
        // No colour panel here (tests): the slot takes the hex field's colour.
        let _ = a.update(Message::Toggle(crate::state::Popup::Colour));
        let _ = a.update(Message::ColorText("#123456".into()));
        let _ = a.update(Message::CustomColor(t.0, 2));
        assert_eq!(a.custom_colors[2].map(palette::hex).as_deref(), Some("#123456"));
        assert_eq!(a.projects.meta.colors.get(&t.0.to_string()).map(String::as_str), Some("#123456"));
        assert!(!a.studio.engine.can_undo(), "neither is an undo step");
        // A filled slot gives its colour, whatever the hex field says.
        let d = a.studio.base_drums;
        let _ = a.update(Message::ColorText("#ffffff".into()));
        let _ = a.update(Message::CustomColor(d.0, 2));
        assert_eq!(palette::hex(a.drum_color(d)), "#123456");
        assert_eq!(a.custom_colors[2].map(palette::hex).as_deref(), Some("#123456"), "the slot keeps its colour");
        // Right click empties it; the track keeps the colour it got.
        let _ = a.update(Message::ClearCustom(2));
        assert!(a.custom_colors.iter().all(Option::is_none));
        assert_eq!(palette::hex(a.drum_color(d)), "#123456");
        // Past the slots: nothing.
        let _ = a.update(Message::CustomColor(t.0, palette::CUSTOM_SLOTS));
        let _ = a.update(Message::ClearCustom(palette::CUSTOM_SLOTS));
    }

    #[test]
    fn the_colour_panel_fills_its_slot_when_closed_and_a_cancel_fills_nothing() {
        use super::ColorPanel;
        let mut a = app();
        let t = a.studio.synth;
        let start = palette::hex(a.inst_color(0));
        // Opened from slot 5 and closed with no change: the slot stays empty.
        a.color_panel = Some(ColorPanel { track: t, last: start.clone(), slot: Some((5, start.clone())) });
        a.panel_color(palette::parse_hex(&start));
        a.panel_color(None);
        assert!(a.custom_colors[5].is_none() && a.color_panel.is_none());
        assert!(a.projects.meta.colors.is_empty());
        // Dialled in: the track follows as the colour moves; closing saves the last one in the slot.
        a.color_panel = Some(ColorPanel { track: t, last: start.clone(), slot: Some((5, start.clone())) });
        a.panel_color(palette::parse_hex("#203040"));
        a.panel_color(palette::parse_hex("#405060"));
        assert_eq!(palette::hex(a.inst_color(0)), "#405060");
        assert!(a.custom_colors[5].is_none(), "not before the panel closes");
        a.panel_color(None);
        assert_eq!(a.custom_colors[5].map(palette::hex).as_deref(), Some("#405060"));
        // "system…" (no slot) only colours the track.
        a.color_panel = Some(ColorPanel { track: t, last: "#405060".into(), slot: None });
        a.panel_color(palette::parse_hex("#506070"));
        a.panel_color(None);
        assert_eq!(palette::hex(a.inst_color(0)), "#506070");
        assert_eq!(a.custom_colors.iter().filter(|c| c.is_some()).count(), 1);
    }

    #[test]
    fn custom_colours_are_the_app_s_and_kept_in_the_prefs() {
        use crate::app::Tangents;
        use crate::app::projects::Projects;
        use crate::model::project::Store;
        let root = crate::tempdir::TempDir::new("tangents-customs");
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        a.dialogs = false;
        let t = a.studio.synth;
        let _ = a.update(Message::ColorText("#a1b2c3".into()));
        let _ = a.update(Message::CustomColor(t.0, 0));
        let _ = a.update(Message::ColorText("#c3b2a1".into()));
        let _ = a.update(Message::CustomColor(t.0, 9));
        let prefs = Store::new(root.to_path_buf()).prefs();
        assert_eq!(prefs.custom_colors.len(), 10);
        assert_eq!((prefs.custom_colors[0].as_deref(), prefs.custom_colors[9].as_deref()), (Some("#a1b2c3"), Some("#c3b2a1")));
        // Another start of the app (another project, even) has them.
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let b = Tangents::with(studio, projects);
        assert_eq!(b.custom_colors[9].map(palette::hex).as_deref(), Some("#c3b2a1"));
        // Cleared, they leave the file.
        let _ = a.update(Message::ClearCustom(9));
        let _ = a.update(Message::ClearCustom(0));
        assert!(Store::new(root.to_path_buf()).prefs().custom_colors.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }
}
