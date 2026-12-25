//! A MIDI file dropped on the main window (see `crate::midi_file` for the reading and the layout).
//!
//! A drop is a MIDI file when its name ends in .mid, .midi or .smf (any case), or it has no
//! extension and starts with "MThd"; anything else (audio, folders, zips) goes where it went
//! before. Of several files dropped at once only the first is taken, and the status bar says so.
//!
//! # Untouched projects take the file whole
//!
//! A project is *untouched* when nothing was done to it since it was made: no undo or redo
//! history, its two tracks only (the synth and the drums, no audio), no notes on the synth (of
//! any layer), the drums holding just the new-project kick on every beat, no canvas shapes, and
//! still one bar of 4/4 at 120 bpm. Dropping a *reasonable* file there (at most
//! [`midi_file::AUTO_MAX_CHANNELS`] channels and [`midi_file::AUTO_MAX_BARS`] bars) imports it
//! without asking, in one undo step: the arrangement takes the file's meter, first tempo and
//! length; channel 10 replaces the drums' kick pattern (a file without drums clears it); the
//! first other channel goes onto the synth track, renamed after it, and every further one onto a
//! new instrument track named after it.
//!
//! # Otherwise, the dialog
//!
//! A row per channel: its name, note count, range and a strip of its notes, the track it goes to
//! (an existing track of its kind, a new one, or nowhere) and whether it replaces that track's
//! notes or adds to them. A file shorter than the arrangement repeats to fill it; a longer one
//! either expands the arrangement or gives a section of the arrangement's length, picked on a
//! picture of the whole file. The tempo stays the arrangement's or becomes the file's first
//! (later changes are not followed: the notes keep their beats; the dialog says when there are
//! any). "preview" plays the result from a copy of the session, the chosen tracks' own
//! instruments and new tracks' default synth included, without touching the project; "import"
//! makes it one undo step, escape or "cancel" leave.
//!
//! # Melodies become shapes
//!
//! As "extract melody to shape" does, every melodic channel goes onto the canvas as shapes of
//! its track (in the track's colour, playing like any drawn shape and usable as a matrix
//! source); the drums go onto the drum grid as hits. The shapes are the notes' only source, so
//! nothing plays twice. Unlike extract nothing is snapped to the project's grid or scale where
//! it can be helped: the track takes a grid and a scale its notes lie on, a chord is split into
//! voices, long lines into a section's shapes at most, and the rendered notes take the file's
//! velocities; see `crate::midi_shapes` for the rules and what is snapped when they cannot
//! hold. An untouched project also takes the file's key (the major or minor one that holds most
//! of its notes). "replaces" takes the track's shapes and piano-roll notes away first.
//!

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::midi_file::{self, Fit, MidiFile};
use crate::midi_shapes;
use crate::model::grid::Grid;
use crate::model::notes::NoteKey;
use crate::model::settings::{self, Detail, Details, Global, Tracks};
use crate::model::shapes::Shape;
use crate::studio::{DRUM_TRACK, Res, Studio, VELOCITY};
use crate::ui::controls::group;
use crate::ui::menu::{self, caption, item};
use crate::ui::midi_overview::{Section, Strip};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, TEXT_SM};
use iced::widget::{Column, button, canvas, column, container, mouse_area, row, space, text};
use iced::{Alignment, Element, Length, Padding};
use soundcraft_engine::Engine;
use soundcraft_engine::model::{ClipContent, ClipId, TrackId};
use std::path::Path;
use std::time::{Duration, Instant};

/// Drops this close together are one drop of several files.
const SAME_DROP: Duration = Duration::from_millis(800);
/// The dialog's width at most.
const W: f32 = 860.0;

/// Where a channel goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Skip,
    /// A new track: a drum track for the drums, a canvas shape instrument (shapes) otherwise.
    New,
    /// A new piano roll instrument: the notes as they are, no shapes.
    NewRoll,
    /// An existing track (a piano roll instrument takes plain notes).
    Track(TrackId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiDropMsg {
    /// Row's target.
    Target(usize, Target),
    /// Row replaces (true) or adds to its track's notes.
    Replace(usize, bool),
    /// Opens a row's target chooser (none: closes it).
    Menu(Option<usize>),
    /// A longer file: expand the arrangement (true) or take a section.
    Expand(bool),
    /// The section's first bar.
    Section(i64),
    /// Take the file's tempo.
    TakeTempo(bool),
    Preview,
    Import,
    Cancel,
}

/// A channel's choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub target: Target,
    pub replace: bool,
}

pub struct MidiDialog {
    /// The file's name, as dropped.
    pub name: String,
    pub file: MidiFile,
    /// One per channel of the file.
    pub rows: Vec<Choice>,
    pub expand: bool,
    pub section: i64,
    pub take_tempo: bool,
    pub menu: Option<usize>,
    /// The preview plays.
    pub preview: bool,
}

#[derive(Default)]
pub struct MidiDropState {
    pub dialog: Option<MidiDialog>,
    /// When the last MIDI file was dropped (several files dropped at once come in a burst).
    last: Option<Instant>,
}

/// One channel's part of an import: where its notes go, already laid out for the arrangement.
pub struct Part {
    pub target: Target,
    pub replace: bool,
    /// A new track's name, or the name an existing one takes (the untouched synth).
    pub name: Option<String>,
    pub drums: bool,
    pub notes: Vec<midi_file::FileNote>,
}

/// An import, worked out: the arrangement's new meter, tempo and length (none: as it is) and
/// the parts.
pub struct Plan {
    pub meter: Option<(u32, u32)>,
    /// The project's key (an untouched project takes the file's).
    pub key: Option<(u8, String)>,
    pub bpm: Option<f64>,
    pub bars: Option<i64>,
    pub parts: Vec<Part>,
}

/// Whether `path` is a MIDI file by name, or nameless and starting like one.
pub fn is_midi_path(path: &Path) -> bool {
    if midi_file::has_midi_extension(path) {
        return true;
    }
    if path.extension().is_some() || !path.is_file() {
        return false;
    }
    let mut head = [0u8; 4];
    std::fs::File::open(path).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).is_ok() && midi_file::is_smf(&head)
}

/// Reads a dropped MIDI file.
pub fn read_path(path: &Path) -> Res<MidiFile> {
    let len = std::fs::metadata(path).map_err(|e| format!("could not read the midi file: {e}"))?.len();
    if len > midi_file::MAX_BYTES {
        return Err("this midi file is too large to import".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("could not read the midi file: {e}"))?;
    midi_file::read(&bytes)
}

/// A name a melodic track may have: never a drum track's ("drums", "drums 2"), and not one
/// another track has.
fn track_name(s: &Studio, name: &str, but: Option<TrackId>) -> String {
    let name = if name == DRUM_TRACK || crate::drum_tracks::is_extra_name(name) { format!("{name} melody") } else { name.to_string() };
    let taken: Vec<String> = s.engine.session().tracks.iter().filter(|t| Some(t.id) != but).map(|t| t.name.clone()).collect();
    midi_file::unique(name, &taken)
}

/// `name` (tidied) as track `t`'s, a number after it if another track has it; a melodic track's is
/// never a drum track's (see [`track_name`]).
pub(super) fn name_for(s: &Studio, name: &str, t: TrackId) -> String {
    if !s.is_drum_track(t) && s.engine.session().track(t).is_some_and(|x| x.instrument.is_some()) {
        return track_name(s, name, Some(t));
    }
    let taken: Vec<String> = s.engine.session().tracks.iter().filter(|x| x.id != t).map(|x| x.name.clone()).collect();
    midi_file::unique(name.to_string(), &taken)
}

/// What an import leaves besides the engine's changes: the canvas' shapes and the tracks'
/// settings as they are to be, details included (the shapes still to be rendered, see
/// [`render_into`] and `Tangents::commit`).
pub struct Imported {
    pub said: Vec<String>,
    pub shapes: Vec<Shape>,
    pub tracks: Tracks,
    /// Per melodic track: the notes its new shapes render and play.
    pub shaped: Vec<(ClipId, Vec<Detail>)>,
}

/// The canvas and its grid as an import finds them.
pub struct CanvasNow<'a> {
    pub shapes: &'a [Shape],
    pub tracks: &'a Tracks,
    pub grid: Grid,
    /// Its shapes as curves, not steps (see `model::fit_curve`).
    pub curves: bool,
}

/// Carries `plan` out on `s` in gesture `key`: the arrangement, the tracks, the drum hits; the
/// melodic channels become shapes (see `crate::midi_shapes`), returned with the settings their
/// tracks need, for the caller to render.
pub fn apply(s: &mut Studio, key: &str, plan: &Plan, kit: &str, now: &CanvasNow) -> Res<Imported> {
    if let Some((n, d)) = plan.meter
        && s.meter() != (n, d)
    {
        s.set_meter(key, n, d)?;
    }
    if let Some(bpm) = plan.bpm
        && (s.bpm() - bpm).abs() > 1e-9
    {
        s.set_tempo(key, bpm)?;
    }
    if let Some(bars) = plan.bars
        && bars != s.bars()
    {
        s.set_bars(key, bars)?;
    }
    if let Some((root, mode)) = &plan.key
        && s.key() != (*root, mode.clone())
    {
        s.set_key(key, *root, mode)?;
    }
    let (root, mode) = s.key();
    let global = Global { root, mode, grid: now.grid, swing: 0.0 };
    let (bar, total) = (s.ticks_per_bar(), s.total_ticks());
    let mut out = Imported { said: Vec::new(), shapes: now.shapes.to_vec(), tracks: now.tracks.clone(), shaped: Vec::new() };
    for p in &plan.parts {
        let (track, clip) = match (p.target, p.drums) {
            (Target::Skip, _) => continue,
            (Target::New, true) => {
                let t = s.add_drum_track(key, kit)?;
                (t, s.drum_tracks().into_iter().find(|d| d.track == t).ok_or("the new drum track has no clip")?.clip)
            }
            (Target::New, false) => {
                let name = track_name(s, p.name.as_deref().unwrap_or("midi"), None);
                let i = s.add_instrument_named(key, &name)?;
                let inst = s.instruments().get(i).copied().ok_or("the new track is missing")?;
                (inst.track, inst.clip)
            }
            (Target::NewRoll, _) => {
                let t = s.add_roll_track(key, None)?;
                let name = track_name(s, p.name.as_deref().unwrap_or("midi"), Some(t));
                s.rename_track(key, t, &name)?;
                s.rolls.push(t);
                let mut own = settings::of(&out.tracks, t.0);
                (own.roll, own.roll_chords) = (true, true);
                settings::put(&mut out.tracks, t.0, own);
                (t, s.roll_tracks().into_iter().find(|i| i.track == t).ok_or("the new track has no clip")?.clip)
            }
            (Target::Track(t), true) => (t, s.drum_tracks().into_iter().find(|d| d.track == t).ok_or("that drum track is gone")?.clip),
            (Target::Track(t), false) if s.is_roll_track(t) => {
                (t, s.roll_tracks().into_iter().find(|i| i.track == t).ok_or("that track is gone")?.clip)
            }
            (Target::Track(t), false) => {
                let clip = s.instruments().into_iter().find(|i| i.track == t).ok_or("that track is gone")?.clip;
                if let Some(name) = &p.name {
                    let name = track_name(s, name, Some(t));
                    s.rename_track(key, t, &name)?;
                }
                (t, clip)
            }
        };
        let name = s.engine.session().track(track).map(|t| t.name.clone()).unwrap_or_default();
        if p.drums {
            if p.replace && matches!(p.target, Target::Track(_)) {
                s.clear_hand_notes(key, clip)?;
            }
            let map = s.drum_map_of(track);
            let hits: Vec<(NoteKey, u8)> = midi_file::drum_hits(&p.notes)
                .0
                .iter()
                .map(|&(row, start, length, v)| (NoteKey { pitch: map.note(row), start, length }, v))
                .collect();
            s.add_hand_notes(key, clip, &hits)?;
            if !hits.is_empty() {
                out.said.push(format!("{} hits → {name}", hits.len()));
            }
            continue;
        }
        if s.is_roll_track(track) {
            // A piano roll instrument: the notes as they are.
            if p.replace && matches!(p.target, Target::Track(_)) {
                s.clear_hand_notes(key, clip)?;
            }
            let notes: Vec<(NoteKey, u8)> = p.notes.iter().map(|n| (n.key(), n.velocity)).collect();
            s.add_hand_notes(key, clip, &notes)?;
            if !notes.is_empty() {
                out.said.push(format!("{} notes → {name}", notes.len()));
            }
            continue;
        }
        let inst = s.instruments().iter().position(|i| i.track == track).ok_or("that track is gone")?;
        if p.replace && matches!(p.target, Target::Track(_)) {
            s.clear_hand_notes(key, clip)?;
            out.shapes.retain(|x| x.inst != inst);
        }
        // A track keeping shapes of its own keeps its grid and scale too: they would move them.
        let own = settings::of(&out.tracks, track.0);
        let e = own.effective(&global);
        let free = !out.shapes.iter().any(|x| x.inst == inst);
        let cx = midi_shapes::Context { bar, total, grid: e.grid, root: e.root, mode: &e.mode, free };
        let shaped = midi_shapes::shape_channel(&p.notes, inst, &cx);
        let mut own = own;
        if free {
            own.grid = Some(shaped.grid.label());
            own.root = Some(shaped.scale.0);
            own.mode = Some(shaped.scale.1.clone());
        }
        // The track's detail: what it had for shapes it keeps, and the file's.
        let mut detail: Vec<Detail> = if p.replace { Vec::new() } else { own.detail.as_ref().map(|d| d.0.to_vec()).unwrap_or_default() };
        detail.extend(shaped.notes.iter().copied());
        own.detail = (!detail.is_empty()).then(|| Details(std::sync::Arc::new(detail)));
        settings::put(&mut out.tracks, track.0, own);
        if shaped.notes.is_empty() {
            continue;
        }
        let mut words = format!("{} notes in {} shapes", shaped.notes.len(), shaped.shapes.len());
        if shaped.voices > 1 {
            words += &format!(" ({} voices)", shaped.voices);
        }
        if shaped.lost + shaped.doubled > 0 {
            words += &format!(", {} not played", shaped.lost + shaped.doubled);
        }
        out.said.push(format!("{words} → {name}"));
        let map = crate::model::render::ScaleMap::new(shaped.scale.0, &shaped.scale.1);
        out.shapes.extend(crate::model::fit_curve::from_notes(shaped.shapes, now.curves, &map, shaped.grid.steps_in(bar), total));
        out.shaped.push((clip, shaped.notes));
    }
    Ok(out)
}

/// Renders an import's shapes into `s` (in gesture `key`) without the app: what
/// `Tangents::commit` does, for the preview and the headless report.
pub fn render_into(s: &mut Studio, key: &str, im: &Imported, grid: Grid) -> Res<()> {
    let notes = super::canvas::render_for(s, &im.shapes, grid, &im.tracks);
    s.replace_rendered(key, &notes)?;
    super::canvas::set_detail_velocities(s, &im.tracks)
}

/// The whole file into an untouched project (see the module text).
pub fn auto_plan(s: &Studio, f: &MidiFile) -> Plan {
    let tpb = f.own_tpb();
    let len = f.bars(tpb) * tpb;
    let mut parts = Vec::new();
    let mut synth = s.instruments().first().map(|i| i.track);
    let drums = f.channel(midi_file::DRUM_CHANNEL);
    if drums.is_none() {
        // The new project's kicks go: the file says what plays.
        parts.push(Part { target: Target::Track(s.base_drums), replace: true, name: None, drums: true, notes: Vec::new() });
    }
    for c in &f.channels {
        let notes = midi_file::place(&c.notes, len, len, Fit::Expand, tpb);
        let (target, name) = if c.is_drums() {
            (Target::Track(s.base_drums), None)
        } else if let Some(t) = synth.take() {
            (Target::Track(t), Some(c.name.clone()))
        } else {
            (Target::New, Some(c.name.clone()))
        };
        parts.push(Part { target, replace: true, name, drums: c.is_drums(), notes });
    }
    let melodic = f.channels.iter().filter(|c| !c.is_drums()).flat_map(|c| c.notes.iter());
    let key = (f.channels.iter().any(|c| !c.is_drums())).then(|| midi_shapes::key_of(melodic)).map(|(r, m)| (r, m.to_string()));
    Plan {
        meter: f.meter.filter(|&(n, d)| midi_file::meter_ok(n, d)),
        key,
        bpm: f.bpm.map(clamp_bpm),
        bars: Some(f.bars(tpb).min(midi_file::MAX_BARS)),
        parts,
    }
}

impl Tangents {
    /// A dropped file: true if it was a MIDI file (taken, or refused with a word why).
    pub(super) fn midi_dropped(&mut self, path: &Path) -> bool {
        if !is_midi_path(path) {
            return false;
        }
        let now = Instant::now();
        let burst = self.midi_drop.last.is_some_and(|t| now.duration_since(t) < SAME_DROP);
        self.midi_drop.last = Some(now);
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if burst {
            self.status = Some((format!("several files dropped: only the first is imported, not {name}"), now));
            return true;
        }
        if self.midi_drop.dialog.is_some() {
            self.status = Some(("finish or cancel the midi import first".into(), now));
            return true;
        }
        let file = match read_path(path) {
            Ok(f) => f,
            Err(e) => {
                self.report(Err(format!("{name}: {e}")));
                return true;
            }
        };
        if file.channels.is_empty() {
            self.status = Some((format!("{name}: no notes to import"), now));
            return true;
        }
        if self.untouched() && file.reasonable(file.own_tpb()) {
            self.auto_import(&name, &file);
        } else {
            self.open_midi_dialog(name, file);
        }
        true
    }

    /// Whether nothing was done to the project since it was made (see the module text).
    pub(super) fn untouched(&self) -> bool {
        let s = &self.studio;
        if s.engine.can_undo() || s.engine.can_redo() || !self.canvas.shapes.is_empty() {
            return false;
        }
        let (inst, drums) = (s.instruments(), s.drum_tracks());
        if s.track_count() != 2 || inst.len() != 1 || drums.len() != 1 {
            return false;
        }
        if s.bars() != 1 || (s.bpm() - 120.0).abs() > 1e-6 || s.meter() != (4, 4) {
            return false;
        }
        let no_notes = inst.first().is_some_and(|i| {
            matches!(s.engine.session().find_clip(i.clip).map(|(_, c)| &c.content), Some(ClipContent::Midi { sequence }) if sequence.notes.is_empty())
        });
        let beat = soundcraft_time::TICKS_PER_QUARTER;
        let kicks: Vec<crate::studio::FullHit> = (0..4).map(|k| (0, k * beat, beat / 4, VELOCITY, 0)).collect();
        no_notes && drums.first().is_some_and(|d| s.drum_hits_full(d.track) == kicks)
    }

    fn kit(&self) -> &'static str {
        crate::model::drums::default_instrument(self.builtin.iter().map(|p| p.id.as_str()))
    }

    fn auto_import(&mut self, name: &str, f: &MidiFile) {
        let plan = auto_plan(&self.studio, f);
        match self.run_import(&plan) {
            Ok(said) => {
                self.after_import();
                let tempo = f.bpm.map_or_else(String::new, |b| format!(" at {} bpm", super::fmt_bpm(clamp_bpm(b))));
                let bars = self.studio.bars();
                self.status = Some((format!("{name}: {bars} bars{tempo} · {}", said.join(", ")), Instant::now()));
            }
            Err(e) => self.import_failed(e),
        }
    }

    /// `plan` as one undo step: the engine's changes, then the shapes onto the canvas under a
    /// fresh mark (with the tracks' settings and details they need), rendered.
    fn run_import(&mut self, plan: &Plan) -> Res<Vec<String>> {
        let kit = self.kit();
        let key = self.studio.gesture("midi-import");
        let r = (|| -> Res<Vec<String>> {
            let now = CanvasNow { shapes: &self.canvas.shapes, tracks: &self.projects.meta.tracks, grid: self.view.grid, curves: !self.look.prefs.shapes_as_steps };
            let im = apply(&mut self.studio, &key, plan, kit, &now)?;
            self.projects.set_tracks(im.tracks.clone());
            let mark = self.new_mark();
            self.commit(&key, mark, im.shapes.clone())?;
            Ok(im.said)
        })();
        self.studio.end_gesture();
        r
    }

    /// The studio changed under the player and the views.
    fn after_import(&mut self) {
        self.studio.monitor_all();
        super::hand_session(&self.player, &self.studio);
        self.sync();
    }

    /// An import that failed half way is taken back.
    fn import_failed(&mut self, e: String) {
        if self.studio.engine.undo_label().is_some_and(|l| l.contains("midi-import")) {
            let _ = self.studio.undo();
            self.sync();
        }
        self.report(Err(format!("midi import: {e}")));
    }

    fn open_midi_dialog(&mut self, name: String, file: MidiFile) {
        let base = self.studio.base_drums;
        let rows = file
            .channels
            .iter()
            .map(
                |c| if c.is_drums() { Choice { target: Target::Track(base), replace: true } } else { Choice { target: Target::New, replace: false } },
            )
            .collect();
        self.view.popup = None;
        self.midi_drop.dialog = Some(MidiDialog { name, file, rows, expand: true, section: 0, take_tempo: false, menu: None, preview: false });
    }

    /// The dialog's choices as an import.
    pub(super) fn dialog_plan(&self, d: &MidiDialog) -> Plan {
        let tpb = self.studio.ticks_per_bar();
        let (file_bars, arr_bars) = (d.file.bars(tpb), self.studio.bars());
        let (fit, bars) = if file_bars <= arr_bars {
            (Fit::Fill, None)
        } else if d.expand {
            (Fit::Expand, Some(file_bars.min(midi_file::MAX_BARS)))
        } else {
            (Fit::Section(d.section.clamp(0, file_bars - arr_bars)), None)
        };
        let len = bars.unwrap_or(arr_bars) * tpb;
        let parts = d
            .file
            .channels
            .iter()
            .zip(&d.rows)
            .map(|(c, r)| Part {
                target: r.target,
                replace: r.replace,
                name: (matches!(r.target, Target::New | Target::NewRoll) && !c.is_drums()).then(|| c.name.clone()),
                drums: c.is_drums(),
                notes: midi_file::place(&c.notes, file_bars * tpb, len, fit, tpb),
            })
            .collect();
        Plan { meter: None, key: None, bpm: d.take_tempo.then_some(d.file.bpm).flatten().map(clamp_bpm), bars, parts }
    }

    pub(super) fn midi_drop_msg(&mut self, m: MidiDropMsg) {
        let Some(d) = self.midi_drop.dialog.as_mut() else { return };
        match m {
            MidiDropMsg::Target(i, t) => {
                if let Some(r) = d.rows.get_mut(i) {
                    r.target = t;
                }
                d.menu = None;
            }
            MidiDropMsg::Replace(i, on) => {
                if let Some(r) = d.rows.get_mut(i) {
                    r.replace = on;
                }
            }
            MidiDropMsg::Menu(m) => {
                d.menu = m;
                return;
            }
            MidiDropMsg::Expand(on) => d.expand = on,
            MidiDropMsg::Section(b) => d.section = b.max(0),
            MidiDropMsg::TakeTempo(on) => d.take_tempo = on,
            MidiDropMsg::Preview => {
                if d.preview {
                    self.stop_preview();
                } else {
                    self.preview();
                }
                return;
            }
            MidiDropMsg::Import => return self.import_dialog(),
            MidiDropMsg::Cancel => {
                self.stop_preview();
                self.midi_drop.dialog = None;
                return;
            }
        }
        // A change while the preview plays is heard at once.
        if self.midi_drop.dialog.as_ref().is_some_and(|d| d.preview) {
            self.preview();
        }
    }

    /// Escape: closes a chooser, else cancels.
    pub(super) fn midi_drop_escape(&mut self) {
        match self.midi_drop.dialog.as_mut() {
            Some(d) if d.menu.is_some() => d.menu = None,
            Some(_) => self.midi_drop_msg(MidiDropMsg::Cancel),
            None => {}
        }
    }

    /// The import on a copy of the session.
    pub(super) fn preview_studio(&self) -> Res<Studio> {
        let d = self.midi_drop.dialog.as_ref().ok_or("no midi import")?;
        let plan = self.dialog_plan(d);
        let mut s = Studio::from_engine(Engine::new(self.studio.engine.session().clone()))?;
        s.basics_on_new = self.studio.basics_on_new;
        let key = s.gesture("midi-preview");
        let now = CanvasNow { shapes: &self.canvas.shapes, tracks: &self.projects.meta.tracks, grid: self.view.grid, curves: !self.look.prefs.shapes_as_steps };
        let r = apply(&mut s, &key, &plan, self.kit(), &now).and_then(|im| render_into(&mut s, &key, &im, self.view.grid));
        s.end_gesture();
        r?;
        s.monitor_all();
        Ok(s)
    }

    /// Plays the import from a copy of the session (or hands the playing player the new copy).
    fn preview(&mut self) {
        let s = match self.preview_studio() {
            Ok(s) => s,
            Err(e) => return self.report(Err(format!("preview: {e}"))),
        };
        let (start, end) = s.loop_range();
        self.player.update_session(s.engine.session_arc());
        let range = soundcraft_time::Range::new(start, end);
        if self.player.is_playing() {
            self.player.set_loop(Some(range));
        } else {
            self.player.play(start, None, Some(range));
        }
        if let Some(d) = self.midi_drop.dialog.as_mut() {
            d.preview = true;
        }
    }

    /// Stops the preview; the player gets the project's own session back.
    fn stop_preview(&mut self) {
        if let Some(d) = self.midi_drop.dialog.as_mut()
            && d.preview
        {
            d.preview = false;
            self.player.stop();
            self.player.update_session(self.studio.engine.session_arc());
        }
    }

    fn import_dialog(&mut self) {
        self.stop_preview();
        let Some(d) = self.midi_drop.dialog.as_ref() else { return };
        let plan = self.dialog_plan(d);
        let new = plan.parts.iter().filter(|p| matches!(p.target, Target::New | Target::NewRoll)).count();
        if self.studio.track_count() + new > crate::studio::MAX_TRACKS {
            let room = crate::studio::MAX_TRACKS.saturating_sub(self.studio.track_count());
            return self.report(Err(format!("room for {room} more tracks: send fewer channels to new tracks")));
        }
        if plan.parts.iter().all(|p| p.target == Target::Skip) {
            return self.report(Err("every channel is skipped: nothing to import".into()));
        }
        let name = d.name.clone();
        match self.run_import(&plan) {
            Ok(said) => {
                self.midi_drop.dialog = None;
                self.after_import();
                self.status = Some((format!("{name}: {}", said.join(", ")), Instant::now()));
            }
            Err(e) => self.import_failed(e),
        }
    }

    // ---- the dialog --------------------------------------------------------------------------

    pub(super) fn midi_dialog(&self) -> Option<Element<'_, Message>> {
        let d = self.midi_drop.dialog.as_ref()?;
        let k = Message::MidiFile;
        let tpb = self.studio.ticks_per_bar();
        let (file_bars, arr_bars) = (d.file.bars(tpb), self.studio.bars());
        let red = theme::SIGNATURE;

        let mut head = format!("{} channels · {file_bars} bars", d.file.channels.len());
        if let Some(b) = d.file.bpm {
            head.push_str(&format!(" · {} bpm", super::fmt_bpm(b)));
        }
        if let Some((n, den)) = d.file.meter {
            head.push_str(&format!(" · {n}/{den}"));
        }
        let top = row![text(format!("import {}", d.name)).type_size(theme::TEXT_MD), space().width(Length::Fill), caption(head)]
            .spacing(12)
            .align_y(Alignment::Center);

        let mut body = Column::new().spacing(12);
        // Length.
        if file_bars < arr_bars {
            body = body.push(caption(format!("the file is {file_bars} bars, the arrangement {arr_bars}: it repeats to fill it")));
        } else if file_bars > arr_bars {
            let opts = vec![
                (format!("expand the arrangement to {} bars", file_bars.min(midi_file::MAX_BARS)), d.expand, Some(k(MidiDropMsg::Expand(true)))),
                (format!("pick {arr_bars} {}", if arr_bars == 1 { "bar" } else { "bars" }), !d.expand, Some(k(MidiDropMsg::Expand(false)))),
            ];
            body = body.push(
                row![caption(format!("the file is longer than the arrangement ({arr_bars} bars)")), group(opts)]
                    .spacing(12)
                    .align_y(Alignment::Center),
            );
            if !d.expand {
                let first = d.section.clamp(0, file_bars - arr_bars);
                let picker = Section { channels: &d.file.channels, bars: file_bars, tpb, window: (first, arr_bars), color: red }
                    .view(110.0, move |b| k(MidiDropMsg::Section(b)));
                body = body.push(picker);
                body = body.push(caption(format!("bars {}–{}: drag the window", first + 1, first + arr_bars)));
            }
        }
        // Tempo.
        if let Some(b) = d.file.bpm
            && (b - self.studio.bpm()).abs() > 1e-6
        {
            let opts = vec![
                (format!("keep {} bpm", super::fmt_bpm(self.studio.bpm())), !d.take_tempo, Some(k(MidiDropMsg::TakeTempo(false)))),
                (format!("take the file's {} bpm", super::fmt_bpm(clamp_bpm(b))), d.take_tempo, Some(k(MidiDropMsg::TakeTempo(true)))),
            ];
            body = body.push(row![caption("tempo"), group(opts)].spacing(12).align_y(Alignment::Center));
        }
        if d.file.later_tempos > 0 {
            body = body.push(caption(format!(
                "the file changes tempo {} more {}: not followed, the notes keep their beats",
                d.file.later_tempos,
                if d.file.later_tempos == 1 { "time" } else { "times" }
            )));
        }
        if let Some((n, den)) = d.file.meter
            && (n, den) != self.studio.meter()
        {
            let (an, ad) = self.studio.meter();
            body = body.push(caption(format!("the file is in {n}/{den}: laid into the arrangement's {an}/{ad} bars")));
        }

        // The channels.
        let mut list = Column::new().spacing(6);
        for (i, (c, r)) in d.file.channels.iter().zip(&d.rows).enumerate() {
            list = list.push(self.channel_row(d, i, c, *r, file_bars * tpb));
            if c.is_drums() && r.target != Target::Skip {
                let folded = midi_file::drum_hits(&c.notes).1;
                if !folded.is_empty() {
                    let words: Vec<String> = folded.iter().map(|(g, row, n)| format!("{g} → {row} ({n})")).collect();
                    list = list.push(
                        container(caption(format!("folded onto the kit's rows: {}", words.join(", "))))
                            .padding(Padding { left: 24.0, ..Padding::ZERO }),
                    );
                }
            }
        }
        body = body.push(container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line())));
        body = body.push(theme::scroll(container(list).padding(Padding { right: theme::SCROLL_GUTTER, ..Padding::ZERO })).height(Length::Fill));
        for w in d.file.warnings.iter().take(3) {
            body = body.push(caption(format!("the file is damaged: {w}")));
        }

        let preview = if d.preview { "stop preview" } else { "preview" };
        let foot = row![
            button(text(preview).type_size(TEXT_SM)).padding([5, 14]).style(theme::pill).on_press(k(MidiDropMsg::Preview)),
            caption("notes go onto the piano roll as they are, chords and velocities kept"),
            space().width(Length::Fill),
            button(text("cancel").type_size(TEXT_SM)).padding([5, 14]).style(theme::pill).on_press(k(MidiDropMsg::Cancel)),
            button(text("import").type_size(TEXT_SM)).padding([5, 18]).style(theme::pill_primary).on_press(k(MidiDropMsg::Import)),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let panel = container(column![top, body, foot].spacing(14))
            .padding(theme::PANEL_PAD)
            .width(Length::Fill)
            .max_width(W)
            .height(Length::Fill)
            .max_height(680)
            .style(theme::dialog);
        let scrim = mouse_area(container(space()).width(Length::Fill).height(Length::Fill).style(|_: &iced::Theme| container::Style {
            background: Some(iced::Background::Color(crate::ui::theme::scrim())),
            ..container::Style::default()
        }))
        .on_press(k(MidiDropMsg::Menu(None)));
        Some(iced::widget::stack![scrim, container(panel).center(Length::Fill).padding(48)].into())
    }

    fn channel_row<'a>(&'a self, d: &'a MidiDialog, i: usize, c: &'a midi_file::Channel, r: Choice, len: i64) -> Element<'a, Message> {
        let k = Message::MidiFile;
        let range = c.range().map_or_else(String::new, |(lo, hi)| {
            if c.is_drums() {
                String::new()
            } else {
                format!(" · {}–{}", soundcraft_midi::note_name(lo).to_lowercase(), soundcraft_midi::note_name(hi).to_lowercase())
            }
        });
        let words = column![
            text(c.name.clone()).type_size(TEXT_SM),
            caption(format!("ch {} · {} {}{range}", c.channel + 1, c.notes.len(), if c.is_drums() { "hits" } else { "notes" }))
        ]
        .spacing(2)
        .width(190);
        let strip = canvas(Strip { channel: c, len, color: if r.target == Target::Skip { theme::text_faint() } else { theme::text() } })
            .width(Length::Fill)
            .height(26);

        // The tracks it may go to.
        let s = &self.studio;
        let tracks: Vec<TrackId> = if c.is_drums() {
            s.drum_tracks().iter().map(|d| d.track).collect()
        } else {
            s.instruments().iter().chain(s.roll_tracks().iter()).map(|i| i.track).collect()
        };
        let name_of = |t: TrackId| s.engine.session().track(t).map_or_else(|| "?".into(), |x| x.name.to_lowercase());
        let label = match r.target {
            Target::Skip => "skip".to_string(),
            Target::New => {
                if c.is_drums() {
                    "new drum track".into()
                } else {
                    "new shape track".into()
                }
            }
            Target::NewRoll => "new piano roll track".into(),
            Target::Track(t) => name_of(t),
        };
        let open = d.menu == Some(i);
        let trigger = button(crate::ui::controls::with_caret(text(label).type_size(theme::CAPTION), open))
            .padding([3, 8])
            .width(150)
            .style(theme::trigger(open))
            .on_press(k(MidiDropMsg::Menu(if open { None } else { Some(i) })));
        let panel = open.then(|| {
            let mut items: Vec<menu::Item> =
                tracks.iter().map(|&t| item(name_of(t), k(MidiDropMsg::Target(i, Target::Track(t))), r.target == Target::Track(t))).collect();
            items.push(item(
                if c.is_drums() { "new drum track" } else { "new canvas shape instrument (shapes)" },
                k(MidiDropMsg::Target(i, Target::New)),
                r.target == Target::New,
            ));
            if !c.is_drums() {
                items.push(item("new piano roll instrument (notes)", k(MidiDropMsg::Target(i, Target::NewRoll)), r.target == Target::NewRoll));
            }
            items.push(item("skip", k(MidiDropMsg::Target(i, Target::Skip)), r.target == Target::Skip));
            let divider = Some(tracks.len());
            menu::panel(menu::list(items, divider, 260.0, 280.0))
        });
        let target = anchored(trigger, panel, Align::End, k(MidiDropMsg::Menu(None)));
        let mode: Element<'_, Message> = if matches!(r.target, Target::Track(_)) {
            group(vec![
                ("replace".into(), r.replace, Some(k(MidiDropMsg::Replace(i, true)))),
                ("add".into(), !r.replace, Some(k(MidiDropMsg::Replace(i, false)))),
            ])
        } else {
            space().width(110).into()
        };
        row![words, strip, target, container(mode).width(120).align_right(120)].spacing(12).align_y(Alignment::Center).into()
    }
}

/// A file's tempo, within what the toolbar allows.
fn clamp_bpm(b: f64) -> f64 {
    b.clamp(super::edit::BPM_MIN, super::edit::BPM_MAX)
}

#[cfg(test)]
mod tests;
