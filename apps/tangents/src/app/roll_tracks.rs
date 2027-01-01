//! Piano roll instruments in the app: their lanes (between the audio tracks and the drum tracks),
//! each a header over a piano roll of its own (see `crate::roll_tracks` for the tracks).
//!
//! A lane is the piano roll's canvas (`ui::piano_roll`) in its lane form: no ruler, half-wide
//! keys, and left of them small controls (taller / shorter rows, an octave up / down, fit). Its
//! editing is the piano roll's (`app::roll`): while a lane is handled its track is the edited
//! instrument (`Studio::focus_roll`) and its own view (scroll, row height, size) stands in for
//! the editor's, so draw, select, move, resize, delete, nudge and undo are the same code. Velocity
//! is an alt-drag up or down on a note, shown as brightness.
//!
//! Each lane looks at its own rows: by default an octave of the track's key from its root in
//! octave 2 (c2 … b2), with three rows to spare above and below. The view is kept per track in
//! the tangents file, never an undo step.

use crate::model::depth::Voiced;
use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::harmony;
use crate::model::notes::{NoteKey, PITCH_MAX};
use crate::model::scales;
use crate::model::settings;
use crate::state::Focus;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu;
use crate::ui::piano_roll::{Caches, LaneControl, PianoRoll, RollInput};
use crate::ui::theme;
use crate::ui::veil::veil;
use iced::widget::{button, canvas, column, container, row, space, text};
use iced::{Alignment, Element, Length, Size};
use soundcraft_engine::model::TrackId;
use std::collections::HashMap;

/// A lane's height.
pub const LANE_H: f32 = 190.0;
/// The id of a lane's box (what the window's geometry tests measure).
pub const LANE_ID: &str = "roll.lane";
/// The strip over a lane: what is played live (over the keys) and what the notes spell (over
/// the grid).
pub const STRIP_H: f32 = 20.0;
/// A header's width besides its scale's words and what may come and go (estimated, a little
/// generous): name, the keys' button, snap, the input, extract, delete, duplicate, record, solo, mute,
/// paddings; a part's badge; a caption's letter.
const SNAP_ROW_REST: f32 = 394.0;
const PART_BADGE_W: f32 = 60.0;
const CAPTION_CH: f32 = 5.8;
/// A header narrower than this has its controls closer together.
const NARROW: f32 = 560.0;
/// What the audio input is called among a helper's inputs (see `app::sing`).
const AUDIO_INPUT: &str = "audio input";
/// How long the live display keeps what was played after the keys went up.
pub const LINGER: std::time::Duration = std::time::Duration::from_millis(1200);
/// The rows a default view shows: an octave and its top note, three to spare on each side.
pub const DEFAULT_ROWS: u8 = 19;
/// Row heights a lane may have.
const ROW_MIN: f32 = 4.0;
const ROW_MAX: f32 = 28.0;
/// The rows above the one a kept view's scroll counts from (pitch 119, once the top row).
const ROWS_OVER_KEPT: f32 = (PITCH_MAX - 119) as f32;

/// The lanes' own state (not in the document).
#[derive(Default)]
pub struct RollsUi {
    /// Each lane's own canvas layers. Never shared: two lanes drawing one layer in a frame make
    /// iced reuse one text cache at two versions, and wgpu aborts the app ("staging buffer is
    /// still mapped"). A lane without its own draws uncached.
    caches: HashMap<u64, Caches>,
    /// Each lane's size, as last laid out.
    pub sizes: HashMap<u64, Size>,
    pub folded: Vec<u64>,
    /// Where live input was last sent ([`Tangents::live_track`]).
    routed: Option<(Option<TrackId>, Option<String>)>,
    /// The computer keyboard (see `computer_keys`).
    pub keys: super::computer_keys::ComputerKeys,
    /// What the live display shows (see [`Tangents::roll_live_tick`]).
    pub live: LiveWords,
    /// Each lane's labels, with what they were worked out from (a hash): drawn every frame,
    /// worked out when the notes, the bars or the key change.
    labels: std::cell::RefCell<HashMap<u64, (u64, std::rc::Rc<Vec<harmony::Label>>)>>,
}

/// The live display's pitches (as they sound), and since when no key is down.
#[derive(Default)]
pub struct LiveWords {
    pub pitches: Vec<u8>,
    /// The keys struck for them, where the track's snap moved them (else empty).
    pub keys: Vec<u8>,
    pub gone: Option<std::time::Instant>,
}

impl RollsUi {
    fn caches(&self, t: u64) -> Option<&Caches> {
        self.caches.get(&t)
    }

    /// Whether lane `t` has layers of its own (tests).
    #[cfg(test)]
    pub(super) fn has_caches(&self, t: u64) -> bool {
        self.caches.contains_key(&t)
    }
}

#[derive(Debug, Clone)]
pub enum RollMsg {
    Lane(RollInput),
    Fold,
    Mute,
    Remove,
    /// The MIDI input it listens to: none for every input, `Some("")` for none.
    Input(Option<String>),
    /// The note input icon pressed (caps lock turns it on, for every instrument; see
    /// `computer_keys`).
    Keys,
    /// Its notes as shapes on a new canvas shape instrument (an undo step).
    Extract,
    /// Snap on or off (an undo step).
    Snap,
    /// Snap on, to the chord that sounds (true) or the scale (an undo step).
    SnapTo(bool),
    /// Its key and scale: the inspector's overrides, open.
    Scale,
}

/// The piano roll instruments `tracks` names (in id order).
pub fn rolls_in(tracks: &settings::Tracks) -> Vec<TrackId> {
    let mut rolls: Vec<TrackId> = tracks.iter().filter(|(_, s)| s.roll).filter_map(|(id, _)| id.parse().ok().map(TrackId)).collect();
    rolls.sort();
    rolls
}

/// A default view: (scroll, row height) for a lane `h` tall showing the octave from `root`'s
/// pitch class in octave 2, three rows to spare above and below.
pub fn default_view(root: u8, h: f32) -> (f32, f32) {
    let low = (36 + root % 12).saturating_sub(3);
    view_on(low, low + DEFAULT_ROWS - 1, h)
}

/// The view showing pitches `lo..=hi` in a lane `h` tall.
pub fn view_on(lo: u8, hi: u8, h: f32) -> (f32, f32) {
    let hi = hi.min(PITCH_MAX).max(lo);
    let rows = f32::from(hi - lo + 1);
    let row_h = (h / rows).clamp(ROW_MIN, ROW_MAX);
    (f32::from(PITCH_MAX - hi) * row_h, row_h)
}

/// The lowest and highest pitch a view shows in a lane `h` tall.
#[cfg(test)]
pub fn shown(view: (f32, f32), h: f32) -> (i32, i32) {
    let top = i32::from(PITCH_MAX) - (view.0 / view.1).floor() as i32;
    let bottom = i32::from(PITCH_MAX) - ((view.0 + h - 1.0) / view.1).floor() as i32;
    (bottom, top)
}

fn max_scroll(row_h: f32, h: f32) -> f32 {
    (crate::model::notes::rows() * row_h - h).max(0.0)
}

impl Tangents {
    /// The piano roll instruments' kind, from the tangents file into the studio (after an undo
    /// or redo, an add or a project opening).
    pub(super) fn sync_rolls(&mut self) {
        let rolls = rolls_in(&self.projects.meta.tracks);
        if rolls != self.studio.rolls {
            self.studio.rolls = rolls;
            self.studio.refresh_active();
        }
        let live: Vec<u64> = self.studio.roll_tracks().iter().map(|i| i.track.0).collect();
        self.rolls_ui.caches.retain(|t, _| live.contains(t));
        for t in live {
            self.rolls_ui.caches.entry(t).or_default();
        }
    }

    /// Adds a piano roll instrument (an undo step) and edits it.
    pub(super) fn add_roll_track(&mut self) {
        self.view.popup = None;
        let key = self.studio.gesture("keys-add");
        let r = self.studio.add_roll_track(&key, None).and_then(|t| {
            let mut tracks = self.projects.meta.tracks.clone();
            let mut s = settings::of(&tracks, t.0);
            (s.roll, s.roll_chords) = (true, true);
            settings::put(&mut tracks, t.0, s);
            self.projects.set_tracks(tracks);
            let mark = self.new_mark();
            self.mark_settings(&key, mark)?;
            Ok(t)
        });
        self.studio.end_gesture();
        match r {
            Ok(t) => {
                self.sync_rolls();
                self.studio.monitor_all();
                self.player.update_session(self.studio.engine.session_arc());
                self.edit_roll(t);
            }
            Err(e) => self.report(Err(e)),
        }
    }

    /// Makes piano roll instrument `t` the edited one: its notes take the keys, the panel shows it.
    pub(super) fn edit_roll(&mut self, t: TrackId) {
        if self.studio.synth != t {
            self.view.selection.clear();
        }
        self.studio.focus_roll(t);
        self.notes = self.studio.notes();
        self.ghosts = Vec::new();
        self.view.focus = Focus::Roll;
        self.set_tab(crate::model::mix::Channel::Roll(t.0));
    }

    pub(super) fn roll_msg(&mut self, t: u64, m: RollMsg) {
        let track = TrackId(t);
        // A drum track's recording helper chooses its input too.
        let input = matches!(m, RollMsg::Input(_)) && self.is_drum_track(track);
        if !self.studio.is_roll_track(track) && !input {
            return;
        }
        match m {
            RollMsg::Lane(input) => self.roll_lane_input(track, input),
            RollMsg::Fold => {
                if let Some(i) = self.rolls_ui.folded.iter().position(|x| *x == t) {
                    self.rolls_ui.folded.remove(i);
                } else {
                    self.rolls_ui.folded.push(t);
                }
            }
            RollMsg::Mute => {
                let on = !self.studio.muted(track);
                let r = self.studio.action("mute", |s, k| s.set_mute(k, track, on));
                self.report(r);
            }
            RollMsg::Remove => {
                let name = self.studio.engine.session().track(track).map(|x| x.name.clone()).unwrap_or_default();
                let r = self.studio.action("keys-remove", |s, k| s.remove_roll_track(k, track));
                match r {
                    Ok(()) => self.status = Some((format!("{name} removed  ·  ⌘z brings it back"), std::time::Instant::now())),
                    Err(e) => self.report(Err(e)),
                }
                if self.view.focus == Focus::Roll && !self.studio.is_roll_track(self.studio.synth) {
                    self.view.focus = Focus::Notes;
                }
            }
            RollMsg::Extract => match self.extract_roll(TrackId(t)) {
                Ok(words) => self.status = Some((words, std::time::Instant::now())),
                Err(e) => self.report(Err(format!("extract to shapes: {e}"))),
            },
            RollMsg::Snap => self.set_roll_snap(track, |s| s.snap = !s.snap),
            RollMsg::SnapTo(chord) => {
                self.view.popup = None;
                self.set_roll_snap(track, |s| (s.snap, s.snap_chord) = (true, chord));
            }
            RollMsg::Scale => {
                self.edit_roll(track);
                self.view.head_open = Some(crate::state::HeadPanel::Overrides);
            }
            RollMsg::Keys => {
                self.edit_roll(TrackId(t));
                self.press_note_input();
            }
            RollMsg::Input(which) => {
                self.view.popup = None;
                // A device chosen: no longer the audio input's notes.
                self.sing_msg(super::sing::SingMsg::Input(t, false));
                let mut tracks = self.projects.meta.tracks.clone();
                let mut s = settings::of(&tracks, t);
                s.midi_in = which;
                settings::put(&mut tracks, t, s);
                self.projects.set_tracks(tracks);
                self.route_live_input();
            }
        }
    }

    /// A canvas instrument's hand-drawn notes (from the piano roll view, no longer shown) move to
    /// a new piano roll instrument: a copy of the track (its instrument, its plugin states, its
    /// mixer and settings) holding only those notes, named "keys …"; the canvas instrument keeps
    /// its shapes. One undo step.
    pub(super) fn move_hand_notes(&mut self, src: TrackId) {
        let Some(inst) = self.studio.instruments().into_iter().find(|i| i.track == src) else { return };
        if self.studio.notes_of(inst.clip).is_empty() {
            return;
        }
        if let Err(e) = self.studio.room_for_a_track() {
            self.report(Err(format!("no room for a piano roll instrument: {e}")));
            return;
        }
        let inserts = self.studio.engine.session().track(src).map_or(0, |x| x.mixer.inserts.len());
        let mut slots = vec![(src, soundcraft_mix::INSTRUMENT_SLOT)];
        slots.extend((0..inserts).map(|s| (src, s)));
        let states = self.player.capture_states_of(&slots);
        let key = self.studio.gesture("move-notes");
        let r = self.studio.duplicate_track(&key, src, states).and_then(|copy| {
            let clip = self.studio.engine.session().track(copy).and_then(|t| t.clips().first().map(|c| c.id)).ok_or("the copy has no clip")?;
            self.studio.keep_only_hand_notes(&key, clip)?;
            self.studio.clear_hand_notes(&key, inst.clip)?;
            let names: Vec<String> = self.studio.engine.session().tracks.iter().map(|t| t.name.clone()).collect();
            let name = std::iter::once(crate::roll_tracks::ROLL_TRACK.to_string())
                .chain((2..).map(|k| format!("{} {k}", crate::roll_tracks::ROLL_TRACK)))
                .find(|n| !names.contains(n))
                .unwrap_or_default();
            self.studio.rename_track(&key, copy, &name)?;
            let mut tracks = self.projects.meta.tracks.clone();
            let mut s = settings::of(&tracks, src.0);
            // What belongs to the shapes stays with them; the notes keep following the chords
            // as they did (the instrument's role).
            (s.detail, s.pattern, s.code) = (None, None, None);
            (s.roll, s.roll_chords) = (true, true);
            settings::put(&mut tracks, copy.0, s);
            self.projects.set_tracks(tracks);
            if let Some(hex) = self.projects.meta.colors.get(&src.0.to_string()).cloned() {
                self.projects.set_color(copy.0, Some(hex));
            }
            let mark = self.new_mark();
            self.mark_settings(&key, mark)?;
            Ok(copy)
        });
        self.studio.end_gesture();
        match r {
            Ok(copy) => {
                self.sync_rolls();
                self.studio.monitor_all();
                self.player.update_session(self.studio.engine.session_arc());
                self.edit_roll(copy);
            }
            Err(e) => self.report(Err(e)),
        }
    }

    /// Piano roll instrument `t`'s snap to scale, when it is on (not the snap to the chord, which
    /// moves live keys only: see `chords::Tangents::live_snap`): the pitch each written pitch
    /// sounds at. The key and scale are the track's (its override, else the project's); the
    /// nearest pitch of the scale, ties going down (`harmony::snap_map`).
    pub(super) fn roll_snap(&self, t: TrackId) -> Option<[u8; 128]> {
        let s = self.settings_of(t);
        if !self.studio.is_roll_track(t) || !s.snap || s.snap_chord {
            return None;
        }
        let e = self.effective(t);
        Some(crate::model::harmony::snap_map(e.root, &e.mode))
    }

    /// What piano roll instrument `t`'s written pitches sound at: its snap to scale, then the
    /// chord field as its role takes it (none: as written). What the player plays it by (at a
    /// transposition depth, as last told: see `chords::Tangents::wanted_maps`).
    pub(super) fn roll_sound(&self, t: TrackId) -> Option<Voiced> {
        if !self.studio.is_roll_track(t) {
            return None;
        }
        if self.chords.moves || self.projects.meta.chords.depth.percent() < crate::model::depth::FULL {
            return self.chord_map(t).cloned();
        }
        let m = self.roll_maps(t, self.chord_lowest());
        (!m.is_identity()).then(|| m.into())
    }

    /// Piano roll instrument `t`'s maps, all of the chord applied: its snap to scale, then the
    /// chord field (`lowest` the track pinned to the bass tone).
    pub(super) fn roll_maps(&self, t: TrackId, lowest: Option<TrackId>) -> crate::model::chords::Maps {
        let chord = self.chord_maps_of(t, lowest);
        match self.roll_snap(t) {
            Some(s) => crate::model::chords::Maps {
                weak: std::array::from_fn(|p| chord.weak[usize::from(s[p] & 0x7F)]),
                strong: std::array::from_fn(|p| chord.strong[usize::from(s[p] & 0x7F)]),
            },
            None => chord,
        }
    }

    /// Notes as they sound on piano roll instrument `t` (its snap to scale and the chord it
    /// follows; as written without).
    /// Notes landing on one pitch where they overlap become one, from the first start to the
    /// last end.
    pub(super) fn sounding_notes(&self, t: TrackId, notes: &[NoteKey]) -> Vec<NoteKey> {
        match self.roll_sound(t) {
            Some(m) => heard_pitches(notes.iter().map(|n| (*n, 0)), &m).into_iter().map(|n| n.0).collect(),
            None => notes.to_vec(),
        }
    }

    /// Changes piano roll instrument `t`'s snap: one undo step. The notes stay as written; to the
    /// scale, they sound snapped (see [`Self::roll_snap`]).
    fn set_roll_snap(&mut self, t: TrackId, change: impl FnOnce(&mut settings::TrackSettings)) {
        let mut s = self.settings_of(t);
        change(&mut s);
        if s == self.settings_of(t) {
            return;
        }
        let key = self.studio.gesture(if s.snap_chord { "snap to chord" } else { "snap to scale" });
        let mark = self.new_mark();
        let mut all = self.projects.meta.tracks.clone();
        settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        let r = self.mark_settings(&key, mark);
        self.studio.end_gesture();
        self.report(r);
        self.apply_chords(false);
    }

    /// The inspector's line for a canvas instrument holding hand-drawn notes (none otherwise).
    pub(super) fn hand_notes_line(&self) -> Option<Element<'_, Message>> {
        let inst = self.studio.instruments().into_iter().find(|i| i.track == self.studio.synth)?;
        let n = self.studio.notes_of(inst.clip).len();
        (n > 0).then(|| {
            let words = if n == 1 { "1 drawn note".to_string() } else { format!("{n} drawn notes") };
            row![
                text(words).type_size(theme::CAPTION).color(theme::text_faint()),
                button(text("move notes to a piano roll track").type_size(theme::CAPTION))
                    .padding([2, 8])
                    .style(theme::pill)
                    .on_press(Message::MoveHandNotes(inst.track.0)),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
        })
    }

    /// Cmd d in a lane: a copy of the selected notes a bar later (as far as fits, else a grid
    /// step), velocities kept, selected. One undo step.
    pub(super) fn duplicate_notes(&mut self) {
        let sel = crate::model::notes::resolve(&self.view.selection, &self.notes);
        if sel.is_empty() {
            return;
        }
        let total = self.studio.total_ticks();
        let bar = self.studio.ticks_per_bar();
        let end = sel.iter().map(NoteKey::end).max().unwrap_or(0);
        let start = sel.iter().map(|n| n.start).min().unwrap_or(0);
        let d = if end + bar <= total { bar } else { (end - start).max(1) };
        if end + d > total {
            return;
        }
        let vel = self.studio.shown_hand_notes_of(self.studio.synth_clip);
        let copies: Vec<(NoteKey, u8)> = sel
            .iter()
            .map(|n| {
                let v = vel.iter().find(|x| x.0 == *n).map_or(crate::studio::VELOCITY, |x| x.1);
                (NoteKey { start: n.start + d, ..*n }, v)
            })
            .collect();
        // Manual timing offsets go with the copies (see `timing`).
        let clip = self.studio.synth_clip;
        let nudges: Vec<(NoteKey, f64)> =
            sel.iter().filter_map(|n| self.studio.note_nudge(clip, n).map(|ms| (NoteKey { start: n.start + d, ..*n }, ms))).collect();
        let r = self.studio.action("duplicate", |s, k| {
            s.add_notes_with(k, &copies)?;
            nudges.iter().try_for_each(|(n, ms)| s.set_note_nudges(k, clip, &[*n], Some(*ms)))
        });
        if r.is_ok() {
            self.view.selection = copies.iter().map(|c| c.0).collect();
            let from: Vec<(u8, i64)> = sel.iter().map(|n| (n.pitch, n.start)).collect();
            self.autos_carry(self.studio.synth, start, end, d);
            self.link_copied(self.studio.synth, &from, self.studio.synth, d);
        }
        self.report(r);
    }

    /// The track live MIDI from the devices plays on, and the device it takes (None: every
    /// one; Some(None): none). The rule: the instrument being edited plays, the way an audio
    /// track hears its input only while its helper is open: the piano roll instrument being
    /// edited, else the canvas instrument in front. A piano roll instrument takes the input its
    /// header chooses; a canvas instrument every device.
    pub(super) fn live_track(&self) -> (Option<TrackId>, Option<String>) {
        // The piano room hears the devices while it is open: the project's tracks hear none.
        if self.room.open {
            return (None, None);
        }
        // A drum track's recording helper open: its pads play (see `drum_record`).
        let t = self.drum_armed().unwrap_or(self.studio.synth);
        if self.studio.engine.session().track(t).is_none() {
            return (None, None);
        }
        if !self.studio.is_roll_track(t) && !self.is_drum_track(t) {
            return (Some(t), None);
        }
        match self.projects.meta.tracks.get(&t.0.to_string()).and_then(|s| s.midi_in.as_deref()) {
            None => (Some(t), None),
            Some("") => (None, None),
            Some(d) => (Some(t), Some(d.to_string())),
        }
    }

    /// Live MIDI input goes where [`Self::live_track`] says. A track that no longer hears a
    /// device lets go of the notes it held (the engine does, at once).
    pub(super) fn route_live_input(&mut self) {
        self.route_drum_pads();
        let want = self.live_track();
        if self.rolls_ui.routed.as_ref() == Some(&want) {
            return;
        }
        self.studio.live_targets().set_devices(want.0, want.1.as_deref());
        self.rolls_ui.routed = Some(want);
    }

    /// Lane `t`'s view: its own, or the key's default octave.
    pub(super) fn roll_view_of(&self, t: TrackId) -> (f32, f32) {
        let h = self.lane_height(t);
        let kept = self.settings_of(t).roll_view.map(|(y, row_h)| (y + ROWS_OVER_KEPT * row_h, row_h));
        kept.unwrap_or_else(|| default_view(self.effective(t).root, h))
    }

    pub(super) fn lane_height(&self, t: TrackId) -> f32 {
        self.rolls_ui.sizes.get(&t.0).map_or_else(|| self.roll_body_h(t), |s| s.height).max(1.0)
    }

    pub(super) fn set_roll_view(&mut self, t: TrackId, v: (f32, f32)) {
        let h = self.lane_height(t);
        let row_h = v.1.clamp(ROW_MIN, ROW_MAX);
        let kept = (v.0.clamp(0.0, max_scroll(row_h, h)) - ROWS_OVER_KEPT * row_h, row_h);
        let mut tracks = self.projects.meta.tracks.clone();
        let mut s = settings::of(&tracks, t.0);
        if s.roll_view == Some(kept) {
            return;
        }
        s.roll_view = Some(kept);
        settings::put(&mut tracks, t.0, s);
        self.projects.set_tracks(tracks);
    }

    /// Runs `f` with lane `t` standing in for the piano roll editor (see the module text).
    fn in_lane<T>(&mut self, t: TrackId, f: impl FnOnce(&mut Tangents) -> T) -> T {
        let v = self.roll_view_of(t);
        let size = self.rolls_ui.sizes.get(&t.0).copied().unwrap_or(Size::new(self.view.roll_size.width, self.roll_body_h(t)));
        let saved = (self.view.scroll_y, self.view.row_h, self.view.roll_size, self.view.roll_top);
        (self.view.scroll_y, self.view.row_h, self.view.roll_size, self.view.roll_top) = (v.0, v.1, size, 0.0);
        let out = f(self);
        let now = (self.view.scroll_y, self.view.row_h);
        (self.view.scroll_y, self.view.row_h, self.view.roll_size, self.view.roll_top) = saved;
        if now != v {
            self.set_roll_view(t, now);
        }
        out
    }

    fn roll_lane_input(&mut self, t: TrackId, input: RollInput) {
        match input {
            RollInput::Resized(size) => {
                self.rolls_ui.sizes.insert(t.0, size);
            }
            RollInput::Control(c) => self.lane_control(t, c),
            RollInput::Wheel { at, dx, dy, zoom, lines } => {
                if zoom || dx.abs() > dy.abs() {
                    // Across: as every lane (the shared zoom and scroll).
                    self.wheel(at, dx, dy, zoom, lines);
                } else {
                    let v = self.roll_view_of(t);
                    self.set_roll_view(t, (v.0 + dy, v.1));
                }
            }
            RollInput::RowsWheel { at, dy } => {
                let v = self.roll_view_of(t);
                let factor = (1.0 - dy * 0.004).clamp(0.5, 2.0);
                self.zoom_rows(t, v, v.1 * factor, at.y);
            }
            RollInput::Bars(_) | RollInput::AutoRepeat | RollInput::Header { .. } => {}
            RollInput::CarryOver { at, window } => self.carry_over(super::carry::Dest::Lane(t.0), at, window),
            RollInput::CarryDrop { at, copy } => self.carry_drop(super::carry::Dest::Lane(t.0), at, copy),
            RollInput::Hover(k) => self.hover_item(super::margin::Owner::Lane(t.0), k.map(super::tips::Item::Note)),
            RollInput::Outside { at, dist, shift } => {
                self.margin_candidate(super::margin::Owner::Lane(t.0), dist, Message::OnRoll(t.0, RollMsg::Lane(RollInput::Marquee { at, shift })));
            }
            RollInput::Press { .. }
            | RollInput::VelocityPress { .. }
            | RollInput::Marquee { .. }
            | RollInput::TimingWheel { .. }
            | RollInput::AltPress { .. } => {
                self.edit_roll(t);
                self.in_lane(t, |a| a.roll_input(input));
                self.view.focus = Focus::Roll;
            }
            RollInput::Drag { .. } | RollInput::Release { .. } => {
                if self.studio.synth == t {
                    self.in_lane(t, |a| a.roll_input(input));
                }
            }
        }
    }

    /// Rows `row_h` tall, the row under `y` staying where it is.
    fn zoom_rows(&mut self, t: TrackId, v: (f32, f32), row_h: f32, y: f32) {
        let row_h = row_h.clamp(ROW_MIN, ROW_MAX);
        let rows = (y + v.0) / v.1;
        self.set_roll_view(t, (rows * row_h - y, row_h));
    }

    pub(super) fn lane_control(&mut self, t: TrackId, c: LaneControl) {
        let v = self.roll_view_of(t);
        let h = self.lane_height(t);
        match c {
            LaneControl::ZoomIn => self.zoom_rows(t, v, v.1 * 1.25, h / 2.0),
            LaneControl::ZoomOut => self.zoom_rows(t, v, v.1 / 1.25, h / 2.0),
            LaneControl::OctaveUp => self.set_roll_view(t, (v.0 - 12.0 * v.1, v.1)),
            LaneControl::OctaveDown => self.set_roll_view(t, (v.0 + 12.0 * v.1, v.1)),
            LaneControl::Fit => {
                let clip = self.studio.roll_tracks().into_iter().find(|i| i.track == t).map(|i| i.clip);
                let notes = clip.map(|c| self.studio.notes_of(c)).unwrap_or_default();
                let pitches: Vec<u8> = notes.iter().chain(&self.sent_notes(t)).map(|n| n.pitch).collect();
                let fit = match (pitches.iter().min(), pitches.iter().max()) {
                    (Some(lo), Some(hi)) => view_on(lo.saturating_sub(2), hi.saturating_add(2), h),
                    _ => default_view(self.effective(t).root, h),
                };
                self.set_roll_view(t, fit);
            }
        }
    }

    /// Piano roll instrument `t`'s colour.
    pub(super) fn roll_color(&self, t: TrackId) -> iced::Color {
        let n = self.studio.instruments().len() + self.studio.roll_tracks().iter().rev().position(|i| i.track == t).unwrap_or(0);
        self.picked_color(t).unwrap_or_else(|| theme::instrument(n))
    }

    /// The piano roll instruments' headers and lanes, top to bottom, and their natural height.
    /// Each row with its track.
    pub(super) fn roll_rows(&self, unit: f32) -> (Vec<(u64, Element<'_, Message>)>, f32) {
        let mut out = Vec::new();
        let mut natural = 0.0;
        for inst in self.studio.roll_tracks() {
            let t = inst.track;
            let folded = self.rolls_ui.folded.contains(&t.0);
            natural += crate::model::drums::HEADER_H + if folded { 0.0 } else { self.lane_h(t) };
            out.push((t.0, self.headed(Some(t), self.roll_header(t, folded, unit), unit)));
            // The recording helper under the header, as wide as the lane (as an audio track's).
            if self.roll_rec.open == Some(t) {
                natural += self.roll_helper_h(t);
                let (left, w) = super::audio_view::helper_span(unit);
                let rest = (unit + crate::model::viewport::TAIL - left - w).max(0.0);
                out.push((t.0, row![space().width(left), container(self.roll_rec_helper(t)).width(w), space().width(rest)].into()));
            }
            // Folded or not, one widget: a fold mid-drag (see `fit_lanes`) keeps the tracks
            // below where they were in the column, their handles' presses held.
            if folded {
                natural += crate::model::drums::OVERVIEW_H;
                out.push((t.0, super::context::object(self.roll_folded(t, inst.clip))));
            } else {
                let lane = self.with_auto_strip(t.0, self.track_area(t.0, false, self.roll_lane(t, inst.clip)), false);
                out.push((t.0, column![self.roll_strip(t, inst.clip), lane].into()));
            }
        }
        (out, natural)
    }

    /// `width`: the header's (the scale's words give way in a narrow one, see `snap_toggle`).
    fn roll_header(&self, t: TrackId, folded: bool, width: f32) -> Element<'_, Message> {
        let id = t.0;
        let msg = move |m: RollMsg| Message::OnRoll(id, m);
        let name = self.studio.engine.session().track(t).map_or_else(|| "keys".into(), |x| x.name.to_lowercase());
        let chevron = button(
            row![
                theme::fold_chevron(id, folded),
                theme::dot(crate::ui::theme::track_ink(self.roll_color(t)), 6.0),
                text(name).type_size(theme::TEXT_MD).font(theme::name()).wrapping(text::Wrapping::None)
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([4.0, theme::CHEVRON_PAD_X])
        .style(theme::trigger(false))
        .on_press(msg(RollMsg::Fold));
        let chevron = super::heights::handle(chevron, id);
        let muted = self.studio.muted(t);
        let mut r = row![chevron].spacing(8).align_y(Alignment::Center);
        // What of a part the roll shows (see `parts`).
        let badge = self.part_badge(t);
        let badged = badge.is_some();
        if let Some(b) = badge {
            r = r.push(b);
        }
        r = r.push(space().width(Length::Fill));
        let keys = self.rolls_ui.keys.on;
        let hint = (keys && self.studio.synth == t).then(|| self.keys_hint());
        // What the rest of the row takes (estimated), so the scale's words leave it its room.
        let taken = SNAP_ROW_REST + if badged { PART_BADGE_W } else { 0.0 } + hint.as_ref().map_or(0.0, |h| theme::text_w(h, theme::CAPTION) + 8.0);
        // Only under the pointer (see `track_heads`): the choosers, extract, delete, duplicate.
        let strength = self.head_strength(id);
        let ch = crate::model::mix::Channel::Roll(id);
        r = r.push(veil(strength, || {
            // Closer together in a narrow header.
            let mut r = row![].spacing(if width < NARROW { 2 } else { 8 }).align_y(Alignment::Center);
            if let Some(h) = hint {
                r = r.push(text(h).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None));
            }
            r = r.push(crate::ui::audio_header::tip(
                menu::icon_button(Icon::Typing, 14.0, Some(msg(RollMsg::Keys)), keys),
                "caps lock turns note input on: the letter rows play the scale, ↑ ↓ octave, ← → velocity, held with a note alt repeats it on the grid, ctrl at half the rate, shift in triplets",
            ));
            r = r.push(self.snap_toggle(t, ((width - taken) / CAPTION_CH).floor().max(8.0) as usize));
            r = r.push(self.input_chooser(t, false));
            r = r.push(crate::ui::audio_header::tip(
                menu::icon_button(Icon::Extract, 14.0, Some(msg(RollMsg::Extract)), false),
                "extract to shapes: a canvas shape instrument with these notes (this track stays)",
            ));
            let delete = (msg(RollMsg::Remove), "remove this piano roll instrument (undo brings it back)");
            r.push(crate::ui::head_buttons::delete_duplicate(Some(delete), Message::Mix(super::mixer::MixMsg::DuplicateTrack(ch)))).into()
        }));
        // Record directly left of solo and mute; armed or recording it stays.
        let rec_open = self.roll_rec.open == Some(t);
        let recording = self.rec.lane.as_ref().is_some_and(|l| l.track == t);
        let rec = veil(crate::ui::head_buttons::rec_strength(strength, rec_open, recording), || {
            crate::ui::head_buttons::rec(
                rec_open,
                recording,
                super::roll_record::toggle(id),
                "record from the midi inputs and the computer keyboard: at once; again stops, then keeps the piece picked",
            )
        });
        let solo = Message::Mix(super::mixer::MixMsg::Solo(ch));
        let solo_mute = crate::ui::head_buttons::solo_mute(muted, self.studio.soloed(t), msg(RollMsg::Mute), solo);
        let r = crate::ui::head_buttons::line(r, rec, solo_mute);
        let line = container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line()));
        column![line, container(r).padding([0.0, theme::HEADER_PAD_X]).height(crate::model::drums::HEADER_H - 1.0).align_y(Alignment::Center)].into()
    }

    /// The keys held on the inputs that play the edited piano roll instrument, as struck: the
    /// computer keyboard and auditions on its channel, and the connected devices its input takes.
    fn live_held(&self) -> Vec<u8> {
        let t = self.studio.synth;
        if !self.studio.is_roll_track(t) {
            return Vec::new();
        }
        let app = self.audition.port();
        let channel = self.studio.audition_channel(t).saturating_sub(1);
        let (target, device) = self.live_track();
        let devices = self.audition.devices();
        let ports = self.audition.feed().ports();
        self.audition.held().pitches(|port, ch| {
            if port == app {
                return ch == channel;
            }
            target == Some(t) && ports.name(port).is_some_and(|n| devices.iter().any(|d| d == n) && device.as_deref().is_none_or(|d| d == n))
        })
    }

    /// Keys `held` on the edited roll as they sound: snapped when it snaps.
    fn live_sounding(&self, held: &[u8]) -> Vec<u8> {
        let Some(m) = self.chords.maps.live_map(self.studio.synth) else { return held.to_vec() };
        let mut p: Vec<u8> = held.iter().map(|x| m[usize::from(*x & 0x7F)]).collect();
        p.sort_unstable();
        p.dedup();
        p
    }

    /// After every update: what the live display shows. It follows the keys; once they are all
    /// up it keeps the last for [`LINGER`], so it can be read (and its key button pressed).
    pub(super) fn roll_live_tick(&mut self) {
        // Keys a device held when it went away are let go.
        let app = self.audition.port();
        let devices = self.audition.devices();
        let ports = std::sync::Arc::clone(self.audition.feed().ports());
        self.audition.held().forget(|p| p == app || ports.name(p).is_some_and(|n| devices.iter().any(|d| d == n)));
        let held = self.live_held();
        let now = self.live_sounding(&held);
        let live = &mut self.rolls_ui.live;
        if !now.is_empty() {
            live.keys = if held == now { Vec::new() } else { held };
            (live.pitches, live.gone) = (now, None);
        } else if !live.pitches.is_empty() {
            let since = *live.gone.get_or_insert_with(std::time::Instant::now);
            if since.elapsed() >= LINGER {
                *live = LiveWords::default();
            }
        }
    }

    /// Whether the live display wants frequent ticks: a piano roll instrument is edited and it
    /// shows something played.
    pub(super) fn roll_live_busy(&self) -> bool {
        // A key played on a device ticks the app at once (see `wake`): no quick poll for it.
        self.studio.is_roll_track(self.studio.synth) && !self.rolls_ui.live.pitches.is_empty()
    }

    /// The strip over lane `t`: left, over the keys, what is played live (the edited lane only)
    /// with the key button; over the grid, what its notes spell.
    /// The chord strip over lane `t`'s grid: what the roll recognises in `notes` as they sound
    /// (chords applied), each label's chord block.
    fn strip_of(&self, t: TrackId, notes: &[NoteKey], flats: bool) -> Strip {
        let sounding = self.sounding_notes(t, notes);
        let bar = self.studio.ticks_per_bar();
        let labels = self.labels_of(t, &sounding, bar, flats);
        let by_note = self.look.prefs.note_colours.by_note();
        let voicing = self.projects.meta.chords.voicing;
        // Each label's chord (none: a note, or a shape the chord field has no kind for), its
        // tint and colour line as the lane's blocks have them, and whether the scratchpad has it.
        let chords = labels
            .iter()
            .map(|l| {
                let a = harmony::abs_of(&l.text);
                let tint = a.as_ref().and_then(|a| self.chord_tint(a.root)).or_else(|| harmony::root_of(&l.text).and_then(|pc| self.chord_tint(pc)));
                let inks = a.as_ref().filter(|_| by_note).map(|a| a.tones(voicing).iter().map(|pc| super::chords::root_ink(*pc)).collect()).unwrap_or_default();
                let kept = a.as_ref().is_some_and(|a| self.in_scratchpad(a));
                // A chord's words as the lane's and the matrix's blocks have them ("Am7"), its bass kept.
                // Spelled as the roll spells them in its key ("Bbmaj7" in f, "A#" in b).
                let words = if a.is_some() { capitalised(&l.text) } else { l.text.clone() };
                StripChord { abs: a, tint, inks, kept, note: harmony::is_note(&l.text), words }
            })
            .collect();
        Strip { labels, chords, vp: self.view.vp, muted: self.studio.muted(t), by_note }
    }

    fn roll_strip(&self, t: TrackId, clip: soundcraft_engine::model::ClipId) -> Element<'_, Message> {
        let (root, mode) = self.studio.key();
        let e = self.effective(t);
        let flats = harmony::flat_key(e.root, &e.mode);
        let editing = self.studio.synth == t;
        let notes: Vec<NoteKey> = if editing { self.notes.clone() } else { self.studio.notes_of(clip) };
        let strip = self.strip_of(t, &notes, flats);
        let w = self.view.block(self.studio.total_ticks()).width();
        let labels: Element<'_, Message> = canvas(strip).width(w).height(STRIP_H).into();
        // Over the keys.
        let live = &self.rolls_ui.live;
        let shown = if editing { live.pitches.as_slice() } else { &[] };
        let words = match (live.keys.as_slice(), shown) {
            // One pitch from another key than its own: the snap moved it.
            ([.., key], [one]) => format!("{}→{}", harmony::pc_name(key % 12, flats), harmony::note_name(*one, flats)),
            _ => harmony::held_words(shown, flats).unwrap_or_default(),
        };
        let color = if live.gone.is_some() { theme::text_faint() } else { theme::text_dim() };
        // The key button's place is kept when it is not there: nothing moves when it comes.
        let key: Element<'_, Message> = match shown {
            [one] if one % 12 != root % 12 => {
                let pc = one % 12;
                let name = harmony::pc_name(pc, harmony::flat_key(pc, &mode));
                let b = button(icon(Icon::Tonic, 11.0, theme::text_dim()))
                    .padding(0)
                    .width(14)
                    .height(14)
                    .style(theme::icon_button(false))
                    .on_press(Message::SetRoot(pc));
                iced::widget::tooltip(
                    b,
                    container(text(format!("set key to {name}")).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
                    iced::widget::tooltip::Position::Top,
                )
                .gap(4)
                .into()
            }
            _ => space().width(14).height(14).into(),
        };
        let cell = row![text(words).type_size(theme::CAPTION).color(color).wrapping(text::Wrapping::None).width(Length::Fill), key]
            .spacing(2)
            .align_y(Alignment::Center)
            .padding([0.0, 4.0]);
        let cell = container(cell).width(crate::model::viewport::GUTTER).height(STRIP_H).clip(true);
        iced::widget::stack![labels, cell].into()
    }

    /// Lane `t`'s labels (see `harmony::labels`), worked out again only when what they come
    /// from changed.
    fn labels_of(&self, t: TrackId, sounding: &[NoteKey], bar: i64, flats: bool) -> std::rc::Rc<Vec<harmony::Label>> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (sounding, bar, flats).hash(&mut h);
        let h = h.finish();
        let mut cache = self.rolls_ui.labels.borrow_mut();
        if let Some((k, l)) = cache.get(&t.0)
            && *k == h
        {
            return std::rc::Rc::clone(l);
        }
        let l = std::rc::Rc::new(harmony::labels(sounding, bar, flats));
        cache.insert(t.0, (h, std::rc::Rc::clone(&l)));
        l
    }

    /// The header's snap: its LED and "snap", then what it snaps to, the scale (faint while it is
    /// the project's) or the chord: a chooser of the two, with the way to the inspector's key and
    /// scale. The scale's words are cut short with "…" past `most` letters (a narrow header).
    fn snap_toggle(&self, t: TrackId, most: usize) -> Element<'_, Message> {
        let id = t.0;
        let own = self.settings_of(t);
        let on = own.snap;
        let e = self.effective(t);
        let toggle = button(
            row![
                crate::ui::controls::led(on, theme::accent(), true),
                text("snap").type_size(theme::CAPTION).color(if on { theme::text() } else { theme::text_dim() })
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([2, 4])
        .style(theme::trigger(false))
        .on_press(Message::OnRoll(id, RollMsg::Snap));
        let flats = crate::model::harmony::flat_key(e.root, &e.mode);
        let scale = format!("{} {}", crate::model::harmony::pc_name(e.root, flats), e.mode);
        // Its own scale is said in the brighter ink, the project's in the fainter one.
        let own_words = own.snap_chord || own.root.is_some() || own.mode.is_some();
        let words = if own.snap_chord { "chord".to_string() } else { crate::ui::toolbar::cut_to(&scale, most) };
        let popup = crate::state::Popup::RollSnap(id);
        let open = self.view.popup == Some(popup);
        let words = text(words).type_size(theme::CAPTION).color(if own_words { theme::text_dim() } else { theme::text_faint() }).wrapping(text::Wrapping::None);
        let trigger = button(crate::ui::controls::with_caret(words, open)).padding([2, 4]).style(theme::trigger(open)).on_press(Message::Toggle(popup));
        let list = open.then(|| {
            let entries = [
                (format!("scale · {scale}"), RollMsg::SnapTo(false), !own.snap_chord),
                ("chord · live input only".to_string(), RollMsg::SnapTo(true), own.snap_chord),
                ("key and scale of this track…".to_string(), RollMsg::Scale, false),
            ];
            let mut col = iced::widget::Column::new().spacing(1).width(Length::Fixed(280.0));
            for (label, m, on) in entries {
                let b = button(text(label).type_size(theme::TEXT_SM)).padding([5, 10]).width(Length::Fill).style(theme::menu_item(on));
                col = col.push(b.on_press(Message::OnRoll(id, m)));
            }
            menu::panel(container(col))
        });
        let tip = if own.snap_chord {
            "snap to chord: live input sounds at the nearest tone of the chord that is on (as struck while none is); written notes go by the track's chord role"
        } else {
            "snap to scale: notes and live input sound at the nearest pitch of the scale (the notes stay as written)"
        };
        row![
            crate::ui::audio_header::tip(toggle.into(), tip),
            crate::ui::popover::anchored(trigger, list, crate::ui::popover::Align::End, Message::Dismiss),
        ]
        .spacing(0)
        .align_y(Alignment::Center)
        .into()
    }

    /// The header's MIDI input chooser: "all inputs", each port, "none" (`rec`: the recording
    /// helper's, the same choice).
    pub(super) fn input_chooser(&self, t: TrackId, rec: bool) -> Element<'_, Message> {
        let id = t.0;
        let popup = if rec { crate::state::Popup::RollRecInput(id) } else { crate::state::Popup::RollInput(id) };
        let chosen = self.settings_of(t).midi_in;
        // (In the recording helper the audio input is one of them, see `sing`.)
        let listens = rec && !self.is_drum_track(t);
        let sings = listens && self.roll_sings(t);
        let words = match chosen.as_deref() {
            _ if sings => AUDIO_INPUT.to_string(),
            None => "all inputs".to_string(),
            Some("") => "no input".to_string(),
            Some(p) => p.to_lowercase(),
        };
        let open = self.view.popup == Some(popup);
        let trigger = button(crate::ui::controls::with_caret(text(words).type_size(theme::CAPTION).wrapping(text::Wrapping::None), open))
            .padding([2, 8])
            .style(theme::trigger(open))
            .on_press(Message::Toggle(popup));
        let list = open.then(|| {
            let mut col = iced::widget::Column::new().spacing(1).width(Length::Fixed(220.0));
            let mut entries: Vec<(String, Option<String>)> = vec![("all inputs".into(), None)];
            let devices = self.audition.devices();
            // A port is named with its devices (see `connected devices`).
            for p in &devices {
                entries.push((self.rig.rig.label(p), Some(p.clone())));
            }
            // The device chosen stays listed while it is unplugged or switched off.
            if let Some(c) = chosen.as_ref().filter(|c| !c.is_empty() && !devices.contains(c)) {
                entries.push((format!("{} · not connected", c.to_lowercase()), Some(c.clone())));
            }
            entries.push(("none".into(), Some(String::new())));
            let item = |label: String, on: bool, m: Message| button(text(label).type_size(theme::TEXT_SM)).padding([5, 10]).width(Length::Fill).style(theme::menu_item(on)).on_press(m);
            for (label, v) in entries {
                let on = v == chosen && !sings;
                col = col.push(item(label, on, Message::OnRoll(id, RollMsg::Input(v))));
            }
            if listens {
                col = col.push(item(AUDIO_INPUT.into(), sings, Message::Sing(super::sing::SingMsg::Input(id, true))));
            }
            menu::panel(container(col))
        });
        crate::ui::popover::anchored(trigger, list, crate::ui::popover::Align::End, Message::Dismiss).into()
    }

    fn roll_lane(&self, t: TrackId, clip: soundcraft_engine::model::ClipId) -> Element<'_, Message> {
        let id = t.0;
        let program = self.lane_program(t, clip);
        let w = self.view.block(self.studio.total_ticks()).width();
        let e: Element<'_, RollInput> = canvas(program).width(w).height(self.roll_body_h(t)).into();
        let e = self.with_links(t, e.map(move |m| Message::OnRoll(id, RollMsg::Lane(m))), (w, self.roll_body_h(t)), false);
        let e = self.with_tips(super::margin::Owner::Lane(id), e, w);
        // (In a box with an id: what the window's geometry tests measure.)
        container(e).id(iced::advanced::widget::Id::new(LANE_ID)).into()
    }

    /// Lane `t`'s canvas as it is drawn now.
    fn lane_program(&self, t: TrackId, clip: soundcraft_engine::model::ClipId) -> Lane<'_> {
        let id = t.0;
        let e = self.effective(t);
        let v = self.roll_view_of(t);
        let editing = self.studio.synth == t;
        let notes: Vec<NoteKey> = if editing { self.notes.clone() } else { self.studio.notes_of(clip) };
        let velocities: Vec<(NoteKey, u8)> = self.studio.shown_hand_notes_of(clip).into_iter().filter(|n| n.1 != crate::studio::VELOCITY).collect();
        // The notes canvas shapes send here, drawn as a code pattern's (see `sends`).
        let sent = self.sent_notes(t);
        let lit = self.lit_in(t, &[notes.as_slice(), &sent].concat());
        // Snapped or following the chord, where a note sounds is drawn faintly beside it (the
        // note stays where it is written, which is what is edited).
        let sound = self.roll_sound(t);
        let ghosts: Vec<NoteKey> = match &sound {
            Some(m) => notes
                .iter()
                .filter_map(|n| {
                    let p = m.heard(n.pitch, n.start, n.length);
                    (p != n.pitch).then_some(NoteKey { pitch: p, ..*n })
                })
                .collect(),
            None => Vec::new(),
        };
        Lane {
            repeats: if editing { self.roll_ghosts() } else { Vec::new() },
            // A take on its way shows what is played as it is played, faintly (as it sounds).
            provisional: self.provisional_notes(t),
            sent,
            ghosts,
            notes,
            velocities,
            lit,
            selection: if editing { self.view.selection.clone() } else { Vec::new() },
            color: crate::ui::theme::track_ink(self.roll_color(t)),
            view: crate::model::notes::RollView { vp: self.view.vp, scroll_y: v.0, row_h: v.1, top: 0.0 },
            time: self.time_of(t),
            bars: self.studio.bars(),
            scale: scales::pitch_classes(e.root, &e.mode),
            root: e.root,
            head: self.head(),
            tool: self.roll_tool(),
            marquee: if editing { self.drag.as_ref().and_then(super::roll::Drag::marquee) } else { None },
            sounding: if editing { self.held_key } else { None },
            muted: self.studio.muted(t),
            focused: editing && self.view.focus == Focus::Roll,
            caches: self.rolls_ui.caches(id),
            margin: self.margin_of(super::margin::Owner::Lane(id)),
            timing: self.note_marks(clip, 0),
            marks: self.look.prefs.timing.marks,
            by_note: self.look.prefs.note_colours.by_note(),
            sound,
            flags: self.loop_flags(t),
        }
    }
}

impl Tangents {
    /// The notes canvas shapes send to piano roll track `t` (see `sends`).
    fn sent_notes(&self, t: TrackId) -> Vec<NoteKey> {
        self.shown_generated(t).iter().map(|g| NoteKey { pitch: g.pitch, start: g.start, length: g.length }).collect()
    }

    /// A folded piano roll instrument's one line, as a folded drum track's: its notes drawn
    /// small in its colour across the arrangement, pitch up over the track's own range (so a
    /// bass line reads unlike chords), length as length, velocity as brightness.
    fn roll_folded(&self, t: TrackId, clip: soundcraft_engine::model::ClipId) -> Element<'_, Message> {
        let mut notes: Vec<(i64, i64, u8, u8)> = if self.studio.synth == t {
            self.notes.iter().map(|n| (n.start, n.length, n.pitch, crate::studio::VELOCITY)).collect()
        } else {
            self.studio.notes_of(clip).into_iter().map(|n| (n.start, n.length, n.pitch, crate::studio::VELOCITY)).collect()
        };
        for (k, v) in self.studio.shown_hand_notes_of(clip) {
            for n in notes.iter_mut().filter(|n| (n.0, n.1, n.2) == (k.start, k.length, k.pitch)) {
                n.3 = v;
            }
        }
        notes.extend(self.shown_generated(t).iter().map(|g| (g.start, g.length, g.pitch, g.velocity)));
        notes.sort_unstable();
        let program = Folded {
            notes,
            color: crate::ui::theme::track_ink(self.roll_color(t)),
            time: self.time_of(t),
            head: self.head(),
            muted: self.studio.muted(t),
            by_note: self.look.prefs.note_colours.by_note(),
            sound: self.roll_sound(t),
        };
        let w = self.view.block(self.studio.total_ticks()).width();
        canvas(program).width(w).height(crate::model::drums::OVERVIEW_H).into()
    }
}

/// A folded piano roll lane: its notes in one line (see [`Tangents::roll_folded`]).
struct Folded {
    notes: Vec<(i64, i64, u8, u8)>,
    color: iced::Color,
    time: crate::ui::timeline::Time,
    head: crate::ui::timeline::Head,
    muted: bool,
    /// By note: each in the colour of the pitch it sounds at (see `PianoRoll::ink_of`).
    by_note: bool,
    sound: Option<Voiced>,
}

impl Folded {
    fn ink(&self, &(start, length, pitch, _): &(i64, i64, u8, u8)) -> iced::Color {
        let c = if self.by_note {
            let p = self.sound.as_ref().map_or(pitch, |m| m.heard(pitch, start, length));
            crate::ui::note_colour::of(i32::from(p))
        } else {
            self.color
        };
        if self.muted { theme::fade(c, 0.35) } else { c }
    }
}

impl canvas::Program<Message> for Folded {
    type State = ();

    fn draw(&self, _: &(), renderer: &iced::Renderer, _: &iced::Theme, bounds: iced::Rectangle, _: iced::mouse::Cursor) -> Vec<canvas::Geometry> {
        use crate::ui::timeline;
        let size = bounds.size();
        let mut f = canvas::Frame::new(renderer, size);
        let area = timeline::body(size.width, 0.0, size.height);
        f.with_clip(area, |f| {
            timeline::grid(f, &self.time, 0.0, size.height, size.width);
            let lo = self.notes.iter().map(|n| n.2).min();
            let hi = self.notes.iter().map(|n| n.2).max();
            if let (Some(lo), Some(hi)) = (lo, hi) {
                let r = iced::Rectangle { x: area.x, y: 1.0, width: area.width, height: (size.height - 2.0).max(1.0) };
                let vp = &self.time.vp;
                crate::ui::midi_overview::note_lines(f, self.notes.iter().copied(), (lo, hi), |t| vp.x_of(t), r, |n| self.ink(n));
            }
        });
        timeline::gutter(&mut f, 0.0, size.height);
        crate::ui::region::dim(&mut f, &self.time, (0.0, size.height), size.width);
        timeline::playhead(&mut f, &self.time, timeline::Head { marker: false, ..self.head }, (0.0, size.height), size.width);
        vec![f.into_geometry()]
    }
}

/// The labels over a lane's grid: each recognised chord a block over its stretch, drawn as the
/// chord lane's and the chord panel's (see `ui::chord_block`), its words where they fit (else
/// its colour alone, as the lane's crowded blocks); a single note's name as quiet words where it
/// fits (see `harmony::lay_out`). The pointer on a chord the scratchpad does not have shows a
/// small "+" at its right end that adds it (an undo step); one the scratchpad has wears a small
/// dot instead. The "+" shows on hover only: on every block it would crowd a busy part.
struct Strip {
    labels: std::rc::Rc<Vec<harmony::Label>>,
    chords: Vec<StripChord>,
    vp: crate::model::viewport::Viewport,
    muted: bool,
    /// By note: each label in its root's colour (see `chords::root_ink`).
    by_note: bool,
}

/// What a label's block shows.
struct StripChord {
    abs: Option<crate::model::chords::Abs>,
    tint: Option<iced::Color>,
    inks: Vec<iced::Color>,
    /// In the scratchpad already.
    kept: bool,
    /// A single note's name, not a chord.
    note: bool,
    /// Its words on the block.
    words: String,
}

/// A chord's words with its root and bass capitalised ("am7" → "Am7", "c/e" → "C/E").
fn capitalised(words: &str) -> String {
    let mut up = true;
    words
        .chars()
        .map(|c| {
            let c2 = if up { c.to_ascii_uppercase() } else { c };
            up = c == '/';
            c2
        })
        .collect()
}

/// About how wide a caption's character is.
const CHAR_W: f32 = 6.0;
/// The "+" button's width at a block's right end.
const ADD_W: f32 = 14.0;

impl Strip {
    /// The chords' blocks: (label, its box), those in view.
    fn blocks(&self, width: f32, height: f32) -> Vec<(usize, iced::Rectangle)> {
        let gutter = crate::model::viewport::GUTTER;
        self.labels
            .iter()
            .enumerate()
            .filter(|(i, _)| self.chords.get(*i).is_some_and(|c| !c.note))
            .filter_map(|(i, l)| {
                let x0 = self.vp.x_of(l.start) + 1.0;
                let x1 = self.vp.x_of(l.start + l.length) - 1.0;
                let x1 = x1.min(crate::ui::timeline::right(width) - 1.0);
                (x1 > gutter && x0 < width && x1 - x0 >= 4.0).then(|| (i, iced::Rectangle::new(iced::Point::new(x0, 1.5), iced::Size::new(x1 - x0, height - 3.0))))
            })
            .collect()
    }

    /// The "+" of block `r`: its right end (a narrow block: all of it).
    fn add_box(r: iced::Rectangle) -> iced::Rectangle {
        if r.width < 2.5 * ADD_W { r } else { iced::Rectangle::new(iced::Point::new(r.x + r.width - ADD_W, r.y), iced::Size::new(ADD_W, r.height)) }
    }

    /// The block under `p` whose chord could be added.
    fn addable_at(&self, p: iced::Point, size: iced::Size) -> Option<(usize, iced::Rectangle)> {
        self.blocks(size.width, size.height).into_iter().find(|(i, r)| r.contains(p) && self.chords[*i].abs.is_some() && !self.chords[*i].kept)
    }
}

/// The strip's state: the block the pointer is on.
#[derive(Default)]
struct StripState {
    hover: Option<usize>,
}

impl canvas::Program<Message> for Strip {
    type State = StripState;

    fn update(&self, state: &mut StripState, event: &canvas::Event, bounds: iced::Rectangle, cursor: iced::mouse::Cursor) -> Option<canvas::Action<Message>> {
        use iced::mouse;
        let at = cursor.position_in(bounds);
        match event {
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hover = at.and_then(|p| self.blocks(bounds.width, bounds.height).into_iter().find(|(_, r)| r.contains(p)).map(|(i, _)| i));
                if hover != state.hover {
                    state.hover = hover;
                    return Some(canvas::Action::request_redraw());
                }
                None
            }
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = at?;
                let (i, r) = self.addable_at(p, bounds.size())?;
                if !Self::add_box(r).contains(p) {
                    return None;
                }
                let a = self.chords[i].abs.clone()?;
                Some(canvas::Action::publish(Message::Chords(super::chords::ChordMsg::Panel(super::chord_panel::PanelMsg::Add(a)))).and_capture())
            }
            _ => None,
        }
    }

    fn mouse_interaction(&self, _: &StripState, bounds: iced::Rectangle, cursor: iced::mouse::Cursor) -> iced::mouse::Interaction {
        let Some(p) = cursor.position_in(bounds) else { return iced::mouse::Interaction::default() };
        match self.addable_at(p, bounds.size()) {
            Some((_, r)) if Self::add_box(r).contains(p) => iced::mouse::Interaction::Pointer,
            _ => iced::mouse::Interaction::default(),
        }
    }

    fn draw(&self, state: &StripState, renderer: &iced::Renderer, theme_: &iced::Theme, bounds: iced::Rectangle, _: iced::mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut f = canvas::Frame::new(renderer, bounds.size());
        let gutter = crate::model::viewport::GUTTER;
        let ink = |words: &str| {
            let c = harmony::root_of(words).filter(|_| self.by_note).map_or_else(theme::text_faint, super::chords::root_ink);
            if self.muted { theme::fade(c, 0.5) } else { c }
        };
        // The notes' names: only those single notes kept by the layout.
        let kept = harmony::lay_out(&self.labels, |t| self.vp.x_of(t), |s| s.chars().count() as f32 * CHAR_W, 6.0);
        let blocks = self.blocks(bounds.width, bounds.height);
        let right = crate::ui::timeline::right(bounds.width);
        f.with_clip(iced::Rectangle::new(iced::Point::new(gutter, 0.0), iced::Size::new((right - gutter).max(0.0), bounds.height)), |f| {
            f.fill_rectangle(iced::Point::new(gutter, 0.0), iced::Size::new((right - gutter).max(0.0), bounds.height), theme::secondary_ground());
            for (i, r) in &blocks {
                let c = &self.chords[*i];
                let hot = state.hover == Some(*i);
                let adding = hot && c.abs.is_some() && !c.kept;
                let room = r.width - 6.0 - if adding { ADD_W } else { 0.0 } - if c.kept { 6.0 } else { 0.0 };
                let words = (crate::ui::chord_block::words_w(&c.words) <= room).then_some(c.words.as_str());
                let tint = c.tint.map(|t| if self.muted { theme::fade(t, 0.5) } else { t });
                let mut body = *r;
                if adding && r.width >= 2.5 * ADD_W {
                    body.width -= ADD_W - 2.0;
                }
                crate::ui::chord_block::draw(f, theme_, body, &crate::ui::chord_block::Block { words, tint, inks: &c.inks, on: false, hot });
                if adding {
                    let b = Strip::add_box(*r);
                    let ctr = iced::Point::new(b.x + b.width / 2.0, b.y + b.height / 2.0 - 0.5);
                    let rr = canvas::Path::rounded_rectangle(iced::Point::new(b.x + 1.0, b.y), iced::Size::new(b.width - 1.0, b.height), theme::BLOCK_RADIUS.into());
                    f.fill(&rr, theme::fade(tint.unwrap_or_else(theme::accent), 0.25));
                    f.stroke(&rr, canvas::Stroke::default().with_width(1.0).with_color(theme::fade(tint.unwrap_or_else(theme::accent), 0.8)));
                    let k = 3.5;
                    let s = canvas::Stroke::default().with_width(1.3).with_color(theme::text());
                    f.stroke(&canvas::Path::line(iced::Point::new(ctr.x - k, ctr.y), iced::Point::new(ctr.x + k, ctr.y)), s);
                    f.stroke(&canvas::Path::line(iced::Point::new(ctr.x, ctr.y - k), iced::Point::new(ctr.x, ctr.y + k)), s);
                } else if c.kept && r.width >= 16.0 {
                    // In the scratchpad: a small dot in its top right corner.
                    f.fill(&canvas::Path::circle(iced::Point::new(r.x + r.width - 4.5, r.y + 4.5), 1.6), theme::fade(theme::text(), 0.6));
                }
            }
            for i in kept {
                let l = &self.labels[i];
                if !self.chords.get(i).is_some_and(|c| c.note) {
                    continue;
                }
                let x = self.vp.x_of(l.start) + 2.0;
                if x > bounds.width || x + l.text.len() as f32 * CHAR_W < gutter {
                    continue;
                }
                crate::ui::piano_roll::label(
                    f,
                    &l.text,
                    iced::Point::new(x, bounds.height / 2.0),
                    theme::CAPTION,
                    ink(&l.text),
                    iced::alignment::Horizontal::Left.into(),
                );
            }
        });
        vec![f.into_geometry()]
    }
}

/// A lane's canvas: the piano roll in its lane form, over lists made for the frame.
struct Lane<'a> {
    notes: Vec<NoteKey>,
    /// Autorepeat's ghosts (see `autorepeat`).
    repeats: Vec<NoteKey>,
    ghosts: Vec<NoteKey>,
    provisional: Vec<NoteKey>,
    /// What canvas shapes send here (see `sends`).
    sent: Vec<NoteKey>,
    velocities: Vec<(NoteKey, u8)>,
    lit: Vec<(NoteKey, f32)>,
    selection: Vec<NoteKey>,
    color: iced::Color,
    view: crate::model::notes::RollView,
    time: crate::ui::timeline::Time,
    bars: i64,
    scale: [bool; 12],
    root: u8,
    head: crate::ui::timeline::Head,
    tool: crate::state::Tool,
    marquee: Option<iced::Rectangle>,
    sounding: Option<u8>,
    muted: bool,
    focused: bool,
    caches: Option<&'a Caches>,
    margin: crate::ui::margin::Margin,
    timing: Vec<(NoteKey, f32, bool)>,
    marks: crate::model::timing::Marks,
    by_note: bool,
    /// What the notes sound at (see `Tangents::roll_sound`); the ghosts are drawn there already.
    sound: Option<Voiced>,
    /// Where its part's loop begins anew (see `Tangents::loop_flags`).
    flags: Vec<i64>,
}

impl Lane<'_> {
    fn roll(&self) -> PianoRoll<'_> {
        PianoRoll {
            notes: &self.notes,
            ghosts: &self.ghosts,
            generated: self.provisional.iter().chain(&self.sent).copied().collect(),
            repeats: self.repeats.clone(),
            color: self.color,
            selection: &self.selection,
            view: self.view,
            time: self.time,
            bars: self.bars,
            scale: self.scale,
            root: self.root,
            head: self.head,
            tool: self.tool,
            marquee: self.marquee,
            sounding: self.sounding,
            muted: self.muted,
            focused: self.focused,
            caches: self.caches,
            lit: self.lit.clone(),
            lane: true,
            velocities: &self.velocities,
            margin: self.margin,
            timing: self.timing.clone(),
            marks: self.marks,
            by_note: self.by_note,
            sound: self.sound.clone(),
            ghost_sound: None,
            flags: self.flags.clone(),
            autorepeat: None,
        }
    }
}

impl canvas::Program<RollInput> for Lane<'_> {
    type State = crate::ui::piano_roll::Pointer;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<canvas::Action<RollInput>> {
        self.roll().update(state, event, bounds, cursor)
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &iced::Renderer,
        theme: &iced::Theme,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        self.roll().draw(state, renderer, theme, bounds, cursor)
    }

    fn mouse_interaction(&self, state: &Self::State, bounds: iced::Rectangle, cursor: iced::mouse::Cursor) -> iced::mouse::Interaction {
        self.roll().mouse_interaction(state, bounds, cursor)
    }
}

impl Tangents {
    /// "extract to shapes": piano roll instrument `t`'s notes as canvas shapes on a new canvas
    /// shape instrument named after it, through the MIDI import's shaping (`midi_shapes`: its
    /// grid and scale fit to the notes, their timing and velocities kept as the track's detail).
    /// One undo step; the source track stays as it is and keeps playing, as an audio track's
    /// extract leaves its source.
    pub(super) fn extract_roll(&mut self, t: TrackId) -> Result<String, String> {
        let clip = self.studio.roll_tracks().into_iter().find(|i| i.track == t).ok_or("the piano roll instrument is gone")?.clip;
        // As they sound: snapped to the scale when the track snaps.
        let hand = self.studio.hand_notes_of(clip);
        let hand = match self.roll_snap(t) {
            Some(m) => snapped_pitches(hand, &m),
            None => hand,
        };
        let notes: Vec<crate::midi_file::FileNote> =
            hand.into_iter().map(|(k, v)| crate::midi_file::FileNote { start: k.start, pitch: k.pitch, length: k.length, velocity: v }).collect();
        if notes.is_empty() {
            return Err("no notes to extract".into());
        }
        self.studio.room_for_a_track()?;
        let source = self.studio.engine.session().track(t).map_or_else(|| "keys".into(), |x| x.name.clone());
        let name = format!("{source} shapes");
        let (root, mode) = self.studio.key();
        let global = settings::Global { root, mode, grid: self.view.grid, swing: 0.0 };
        let (bar, total) = (self.studio.ticks_per_bar(), self.studio.total_ticks());
        let key = self.studio.gesture("extract-shapes");
        let r = (|| -> Result<(usize, usize), String> {
            let inst = self.studio.add_instrument_named(&key, &name)?;
            let track = self.studio.instruments().get(inst).ok_or("the new track is missing")?.track;
            let mut own = settings::of(&self.projects.meta.tracks, track.0);
            let e = own.effective(&global);
            let cx = crate::midi_shapes::Context { bar, total, grid: e.grid, root: e.root, mode: &e.mode, free: true };
            let shaped = crate::midi_shapes::shape_channel(&notes, inst, &cx);
            own.grid = Some(shaped.grid.label());
            own.root = Some(shaped.scale.0);
            own.mode = Some(shaped.scale.1.clone());
            own.detail = (!shaped.notes.is_empty()).then(|| settings::Details(std::sync::Arc::new(shaped.notes.clone())));
            let mut tracks = self.projects.meta.tracks.clone();
            settings::put(&mut tracks, track.0, own);
            self.projects.set_tracks(tracks);
            let mut all = self.canvas.shapes.clone();
            let n = shaped.shapes.len();
            let map = crate::model::render::ScaleMap::new(shaped.scale.0, &shaped.scale.1);
            all.extend(self.shapes_from_notes(shaped.shapes, &map, shaped.grid.steps_in(bar)));
            let mark = self.new_mark();
            self.commit(&key, mark, all)?;
            Ok((shaped.notes.len(), n))
        })();
        self.studio.end_gesture();
        let (played, shapes) = match r {
            Ok(x) => x,
            Err(e) => {
                if self.studio.engine.undo_label().is_some_and(|l| l.contains("extract-shapes")) {
                    let _ = self.studio.undo();
                }
                self.sync();
                return Err(e);
            }
        };
        self.studio.monitor_all();
        super::hand_session(&self.player, &self.studio);
        self.sync();
        Ok(format!("extract to shapes: {played} notes in {shapes} {} → {}", if shapes == 1 { "shape" } else { "shapes" }, name.to_lowercase()))
    }
}

/// `notes` at the pitches `map` gives them; where two then overlap on one pitch they become
/// one, from the first start to the last end, at the louder velocity. In start order.
pub fn snapped_pitches(notes: impl IntoIterator<Item = (NoteKey, u8)>, map: &[u8; 128]) -> Vec<(NoteKey, u8)> {
    merged(notes.into_iter().map(|(n, v)| (NoteKey { pitch: map[usize::from(n.pitch & 0x7F)], ..n }, v)).collect())
}

/// `notes` at the pitches they sound at through `maps` (a strong note by the strong map, see
/// `chords::Maps::heard`), merged as [`snapped_pitches`] does.
pub fn heard_pitches(notes: impl IntoIterator<Item = (NoteKey, u8)>, maps: &Voiced) -> Vec<(NoteKey, u8)> {
    merged(notes.into_iter().map(|(n, v)| (NoteKey { pitch: maps.heard(n.pitch, n.start, n.length), ..n }, v)).collect())
}

/// Notes on one pitch where they overlap become one.
pub fn merged(mut moved: Vec<(NoteKey, u8)>) -> Vec<(NoteKey, u8)> {
    moved.sort_by_key(|(n, _)| (n.pitch, n.start));
    let mut out: Vec<(NoteKey, u8)> = Vec::with_capacity(moved.len());
    for (n, v) in moved {
        match out.last_mut() {
            Some((last, lv)) if last.pitch == n.pitch && n.start < last.end() => {
                last.length = last.length.max(n.end() - last.start);
                *lv = (*lv).max(v);
            }
            _ => out.push((n, v)),
        }
    }
    out.sort_by_key(|(n, _)| (n.start, n.pitch));
    out
}

#[cfg(test)]
mod colour_tests;
#[cfg(test)]
mod tests;
