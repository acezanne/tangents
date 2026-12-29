//! The engine side of tangents: builds and opens sessions and turns every edit into engine
//! commands. Nothing here knows about the window; the engine's session is the only copy of the
//! document, and everything shown is read back from it.
//!
//! A tangents session has instrument tracks "synth" (then "synth 2", "synth 3"... added from the
//! canvas' swatches) and "drums", each with one MIDI clip that starts at 0 and is as long as the
//! arrangement (so the bar count is the clips' length). One instrument is *active*: `synth` and
//! `synth_clip` name it, and the piano roll, synth pane and automation lane work on it. Tempo
//! and meter are the engine's tempo map at tick 0, root and mode its key signature at 0
//! ("C minor"). Drum hits are notes in the drum clip, on the notes of the drum instrument's map
//! ([`crate::model::drums`]).
//!
//! There can be several drum tracks (see `drum_tracks`): the *default* one ("drums",
//! [`Studio::base_drums`]) and up to three more ("drums 2"...). `drums` and `drum_clip` name the
//! one being edited (the drum grid last touched, or the drum tab inspected), like `synth` names the
//! active instrument; every drum edit works on it.
//!
//! Drum row mutes are not in the session: they are a runtime pitch filter on the drum track
//! (`soundcraft_mix::NoteMutes`, shared with the player), worked out from the muted rows and the
//! current drum map; a bounce leaves the muted rows' hits out of a copy of the session.
//!
//! Two layers of notes share each instrument clip: notes drawn by hand in the piano roll, and
//! notes rendered from canvas shapes ([`crate::model::render`]). Engine notes have no ids, so
//! the layer is kept in the note itself: rendered notes carry MIDI channel [`RENDER_CHANNEL`]
//! (the instruments ignore a clip note's channel: every note plays on channel 1), hand-drawn
//! ones channel 0. A third layer holds the notes a track's code pattern generates (see
//! `pattern`): channel 14, or 13 for named notes that play exactly as written
//! (`soundcraft_mix::PATTERN_CHANNELS`, `VERBATIM_CHANNEL`); a long pattern's later passes sit
//! past the clip's end (see `soundcraft_mix::FreeRun::set_passes`). Every hand edit looks only
//! at its own layer; a re-render replaces only the rendered layer, a pattern's apply only the
//! generated one (by difference, so unchanged notes stay put). Being in the session, both layers
//! save, play, bounce and undo together. The canvas shapes themselves live in the tangents file;
//! the session only holds a *canvas mark* (the first instrument track's comment) that names the
//! shape snapshot the rendered notes belong to, so an undo or redo tells the app which shapes to
//! show (see `app::canvas`).
//!
//! Undo: every user action is one undo step. An action of several commands runs them as one
//! merged gesture under a fresh key ([`Studio::gesture`]); a drag keeps its key until release.

use crate::model::automation::LanePoint;
use crate::model::drums::{self, DRUM_SYNTH, DrumMap, RowMutes};
use crate::model::notes::NoteKey;
use crate::model::render::Rendered;
use crate::model::scales;
use serde_json::{Value, json};
use soundcraft_dsp::plugins::contraption::KNOCK;
use soundcraft_engine::Engine;
use soundcraft_engine::model::{ClipContent, ClipId, TrackId, b64};
use soundcraft_mix::{NoteMutes, Swing};
use std::collections::HashMap;
use std::sync::Arc;

mod note_links;
pub use note_links::LaneSpan;
mod rotate;
mod timing;
pub use timing::{NoteTiming, NudgeId};

/// The built-in instrument the synth track starts with.
pub const SYNTH: &str = "subtractive_synth";
/// Its name wherever tangents shows it, beside its siblings tg-mid and tg-piano (the engine's
/// is "Subtractive Synth"; the plugin id above stays, so projects open as they were).
pub const SYNTH_NAME: &str = "tg-synth";
/// The built-in drum sampler's name wherever tangents shows it (the engine's is "Drum Sampler";
/// its plugin id stays, so projects open as they were).
pub const DRUMS_NAME: &str = "tg-drums";
pub const SYNTH_TRACK: &str = "synth";

/// A built-in instrument's name as tangents shows it (lowercase; the synth's is [`SYNTH_NAME`],
/// the drum sampler's [`DRUMS_NAME`]).
pub fn shown_name(id: &str, name: &str) -> String {
    match id {
        SYNTH => SYNTH_NAME.to_string(),
        crate::model::drums::DRUM_SAMPLER => DRUMS_NAME.to_string(),
        _ => name.to_lowercase(),
    }
}
pub const DRUM_TRACK: &str = "drums";
/// The most tracks of every kind together (instruments, drum tracks, audio tracks; the main
/// and the aux returns do not count).
pub const MAX_TRACKS: usize = 16;
// Every per-track table the player shares has a slot for each track there can be, and the
// audition port a channel for each: none can run out.
const _: () = assert!(
    soundcraft_mix::NOTE_MUTE_TRACKS >= MAX_TRACKS
        && soundcraft_mix::SWING_TRACKS >= MAX_TRACKS
        && soundcraft_mix::GRAIN_TRACKS >= MAX_TRACKS
        && soundcraft_mix::FREE_RUN_TRACKS >= MAX_TRACKS
        && soundcraft_mix::LIVE_TARGETS >= MAX_TRACKS
);
/// The input port auditions come from. Which track a channel of it reaches is told at run time
/// (`soundcraft_mix::LiveTargets`, see [`Studio::audition_channel`]), not kept in the session:
/// a track is addressed by what it is, whatever its input route says.
pub const AUDITION_PORT: &str = "tangents audition";
/// The note channel (0-based, as clip notes store it) that marks a rendered note.
pub const RENDER_CHANNEL: u8 = 15;
/// The canvas mark's prefix in the first instrument track's comment.
const MARK_PREFIX: &str = "tangents canvas ";
/// Velocity of drawn notes and hits.
pub const VELOCITY: u8 = 100;

pub type Res<T> = Result<T, String>;

/// A hosted instrument plugin the engine found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugin {
    pub id: String,
    pub name: String,
}

/// The note channel of a generated note (a code pattern's, see the module text).
pub const PATTERN_CHANNEL: u8 = 14;

/// Which layer of a clip a note is in (see the module text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// Drawn or placed by hand.
    Hand,
    /// From a canvas shape.
    Rendered,
    /// From a code pattern.
    Generated,
}

impl Layer {
    fn of(channel: u8) -> Layer {
        if channel == RENDER_CHANNEL {
            Layer::Rendered
        } else if soundcraft_mix::PATTERN_CHANNELS.contains(&channel) {
            Layer::Generated
        } else {
            Layer::Hand
        }
    }
}

/// A drum hit, whole: row, start, length, velocity and the sound variation it plays.
pub type FullHit = (usize, i64, i64, u8, u8);

/// A note of a clip as the session holds it.
#[derive(Clone, Copy, Debug)]
struct Raw {
    key: NoteKey,
    layer: Layer,
    velocity: u8,
    channel: u8,
    /// Its release velocity: a drum hit's sound variation (see `soundcraft_mix::variation_of`).
    release: u8,
}

/// An instrument track and its clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inst {
    pub track: TrackId,
    pub clip: ClipId,
}

pub struct Studio {
    pub engine: Engine,
    /// The active instrument's track and clip.
    pub synth: TrackId,
    pub synth_clip: ClipId,
    /// The active instrument's place in [`Studio::instruments`].
    pub active: usize,
    /// The drum track being edited and its clip (see the module text), and the default drum track.
    pub drums: TrackId,
    pub drum_clip: ClipId,
    pub base_drums: TrackId,
    /// The track the automation lane edits when not the synth's: a drum track's variance lane
    /// (see `app::variance`).
    pub lane_track: Option<TrackId>,
    /// Every track added from now on gets a tg-basics as its first insert (a project's: new or
    /// opened; the tests' bare studio not). See [`Studio::add_basics`].
    pub basics_on_new: bool,
    gestures: u64,
    /// Muted drum rows per drum track, and the pitch filter the player (and nothing in the
    /// session) reads.
    pub(crate) row_mutes: HashMap<TrackId, RowMutes>,
    note_mutes: Arc<NoteMutes>,
    /// The shuffle (swing) amount, 0 to 1, shared with the player: a playing warp of time, kept
    /// out of the session (notes stay on the grid) and saved in the tangents file.
    swing: Arc<Swing>,
    /// Tracks with their own shuffle (also in `swing`, kept here to move it to a shared one and
    /// to bounce).
    track_swing: HashMap<TrackId, f32>,
    /// Audio tracks time-stretched the 90s sampler way, as their settings ask (one-shots or
    /// not), and the shared table the player and the bounce stretch the one-shots by (see
    /// [`Studio::set_grains`]).
    grain_sets: HashMap<TrackId, soundcraft_mix::GrainSet>,
    grains: Arc<soundcraft_mix::Grains>,
    grains_told: Vec<TrackId>,
    /// Audio loops whose seams play as cut, their crossfade off (see `soundcraft_mix`'s
    /// `seams`; told to the player in the grains table), and those told so.
    cut_seams: Vec<TrackId>,
    cuts_told: Vec<TrackId>,
    /// Loops' windows and phases, as the settings say (see `audio_tracks::LoopExtra`).
    pub(crate) loop_extras: HashMap<TrackId, crate::audio_tracks::LoopExtra>,
    /// Piano roll parts, as the settings say (see `app::parts`): their clips hold the whole part
    /// (at least the arrangement long), are not cut or copied with the bars, and play a window.
    pub(crate) parts: HashMap<TrackId, crate::model::settings::Part>,
    /// How the piano roll shows the part clips (see `model::part_view`; the app keeps them as
    /// the windows, the arrangement and the playhead go): the roll's reads and edits
    /// ([`Studio::notes`], [`Studio::notes_of`], [`Studio::shown_hand_notes_of`], the edits on
    /// the edited instrument, [`Studio::set_velocities`]) are in the arrangement's ticks.
    pub(crate) views: HashMap<ClipId, crate::model::part_view::PartView>,
    /// Loops that keep their pitch at any tempo, as the settings say, and their stretched
    /// copies (see `stretching`).
    pub(crate) keep_pitch: Vec<TrackId>,
    pub(crate) stretch: crate::stretching::Cache,
    /// The track each channel of the audition port reaches, shared with the player.
    targets: Arc<soundcraft_mix::LiveTargets>,
    /// Instrument tracks whose own sound is off (they only go to MIDI out): silent in a bounce.
    pub(crate) silent: Vec<TrackId>,
    /// Instrument tracks the chord field re-pitches, and how (the latest chord, landed or not):
    /// what a bounce plays (see `app::chords`).
    pub(crate) chord_maps: Vec<(TrackId, crate::model::depth::Voiced)>,
    /// The depth they are set to (what moves it is the matrix's, see `app::chord_auto`).
    pub(crate) chord_depth: soundcraft_mix::PitchDepth,
    /// Tracks whose code pattern spans several passes, and how many (see
    /// `soundcraft_mix::FreeRun::set_passes`): what a bounce plays.
    pub(crate) pattern_passes: Vec<(TrackId, u32)>,
    /// Tracks stopped by their play/stop, and the table the player reads (see `track_stops`).
    pub(crate) stopped: Vec<TrackId>,
    pub(crate) stops: Arc<soundcraft_mix::Stops>,
    /// The piano roll instruments (their kind is in the tangents file; the app keeps this in
    /// step, see `app::roll_tracks`): left out of [`Studio::instruments`], the canvas' list.
    pub rolls: Vec<TrackId>,
    /// While a piano roll take loops a window of its own or plays through, the range the
    /// transport loops instead of the arrangement (see `app::roll_record`).
    pub loop_hold: Option<(i64, i64)>,
    /// The loop switch, and the loop region (ticks; see `app::loop_region`): transport state, never
    /// a bounce's.
    pub looping: bool,
    pub region: Option<(i64, i64)>,
}

fn run(e: &mut Engine, id: &str, params: &Value) -> Res<Value> {
    e.execute(id, params).map_err(|err| format!("{id}: {err}"))
}

fn add_track(e: &mut Engine, name: &str, instrument: &str) -> Res<u64> {
    let t = run(e, "track.new", &json!({"kind": "instrument", "format": "stereo", "name": name, "instrument": instrument}))?;
    t["tracks"][0].as_u64().ok_or_else(|| "track.new returned no track".into())
}

/// The engine's own instruments (`engine.plugins`), as it lists them at run time, as far as this
/// build offers them.
fn builtin_instruments(e: &mut Engine) -> Vec<Plugin> {
    let Ok(list) = run(e, "engine.plugins", &json!({})) else { return Vec::new() };
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["instrument"].as_bool() == Some(true))
        .filter_map(|p| {
            let id = p["id"].as_str().filter(|id| crate::unfinished::offered(id))?;
            Some(Plugin { id: id.to_string(), name: shown_name(id, p["name"].as_str()?) })
        })
        .collect()
}

/// A new project's aux 1 space: the generated plate (no files needed).
pub const NEW_SPACE: u32 = 5;
/// A new project's aux 2 echo, in sync: a dotted eighth (the fourth of tg-dub's note values).
pub const NEW_DUB_RATE: f32 = 3.0 / 7.0;

/// A new project's key (root pitch class, scale) and shuffle (see [`Studio::new_project`]).
pub const NEW_KEY: (u8, &str) = (9, "minor");
pub const NEW_SHUFFLE: f32 = 0.07;
/// A new project's tg-brick on main: the pad at its horizontal centre (`character` 0.5) and 25 %
/// up from its bottom (`amount` 0.25; see `ui::brick`, up is amount, across is character).
pub const NEW_BRICK: (f32, f32) = (0.5, 0.25);
/// The owner's chosen starting sound, 16 Dec 2026: the synth's parameters in a new project that
/// differ from tg-synth's own defaults (amp_attack 5, amp_release 300, cutoff 2000,
/// filter_attack 5, filter_env_amount 30, osc1_wave 0, resonance 20).
pub const NEW_SYNTH_SOUND: [(&str, f32); 7] = [
    ("amp_attack", 1.659_830_5),
    ("amp_release", 6.279_469_5),
    ("cutoff", 860.886_54),
    ("filter_attack", 202.749_94),
    ("filter_env_amount", -35.263_32),
    ("osc1_wave", 1.0),
    ("resonance", 73.004_89),
];

/// A project saved while tg-stack had its former name: its inserts take the new one, so every
/// place that knows the effect by its id finds it. A project that was unchanged stays so (the
/// name goes into the file with its next save).
fn rename_former_effects(engine: &mut Engine) {
    use soundcraft_dsp::plugins::stack::{FORMER_ID, STACK_INFO};
    let former = |s: &soundcraft_engine::model::Session| s.tracks.iter().flat_map(|t| &t.mixer.inserts).flatten().any(|i| i.plugin == FORMER_ID);
    if !former(engine.session()) {
        return;
    }
    let clean = !engine.is_dirty();
    for i in engine.session_mut().tracks.iter_mut().flat_map(|t| &mut t.mixer.inserts).flatten() {
        if i.plugin == FORMER_ID {
            i.plugin = STACK_INFO.id.to_string();
        }
    }
    if clean {
        engine.mark_clean();
    }
}

impl Studio {
    /// A new project: 120 bpm in 4/4, C minor, one bar, the subtractive synth (empty) and the
    /// built-in drum kit with a kick on every beat. The session is then handed to a fresh engine
    /// so its undo history starts empty: undo can never take the tracks or clips away.
    pub fn new() -> Res<Studio> {
        let mut e = Engine::default();
        run(&mut e, "event.tempo", &json!({"bpm": 120}))?;
        run(&mut e, "event.meter", &json!({"numerator": 4, "denominator": 4}))?;
        run(&mut e, "event.add_key_change", &json!({"key": scales::key_text(0, "minor"), "at": 0}))?;
        let builtin = builtin_instruments(&mut e);
        let kit = drums::default_instrument(builtin.iter().map(|p| p.id.as_str()));
        let synth = add_track(&mut e, SYNTH_TRACK, SYNTH)?;
        let drums = add_track(&mut e, DRUM_TRACK, kit)?;
        let bar = {
            let s = e.session();
            s.tempo.tick_to_samples(s.tempo.meter_at_tick(0).ticks_per_bar(), s.sample_rate)
        };
        for t in [synth, drums] {
            run(&mut e, "midi.new_clip", &json!({"track": t, "start": 0, "length": bar}))?;
        }
        let mut studio = Studio::from_engine(Engine::new(e.session().clone()))?;
        let kick = drums::map_for(kit).note(0);
        let tpb = studio.ticks_per_bar();
        let beat = studio.engine.session().tempo.meter_at_tick(0).ticks_per_beat();
        for start in (0..tpb).step_by(usize::try_from(beat).unwrap_or(960)) {
            let p = json!({"clip": studio.drum_clip.0, "pitch": kick, "start_ticks": start, "length_ticks": beat / 4, "velocity": VELOCITY});
            run(&mut studio.engine, "midi.note_add", &p)?;
        }
        Ok(Studio::from_engine(Engine::new(studio.engine.session().clone()))?.monitored())
    }

    /// A new project as the app starts one: [`Studio::new`] with its mix set up. tg-space on
    /// aux 1 (the generated plate), tg-dub on aux 2 (a dotted eighth, in time with the tempo),
    /// both fully wet; tg-brick on main at its transparent default. No track sends yet, so it
    /// sounds as before until a send is pushed. In A minor ([`NEW_KEY`]), with a little shuffle
    /// ([`NEW_SHUFFLE`]; the shuffle lives in the tangents file, so whoever saves the new project
    /// takes it from [`Studio::swing`]). The defaults are the project's first state, not steps to
    /// undo.
    pub fn new_project() -> Res<Studio> {
        Studio::new_project_with(|_, _| Ok(()))
    }

    /// [`Studio::new_project`] with `more` done to it (in a gesture of its own) before its
    /// history starts: a project made from something (the piano room's bars) is new all the same.
    pub fn new_project_with(more: impl FnOnce(&mut Studio, &str) -> Res<()>) -> Res<Studio> {
        let mut s = Studio::new()?;
        s.action("new mix", |s, k| {
            use crate::model::mix::Channel;
            s.set_key(k, NEW_KEY.0, NEW_KEY.1)?;
            s.set_aux_effect(k, 0, soundcraft_dsp::plugins::space::SPACE_INFO.id)?;
            s.set_fx_param(k, Channel::Aux(0), 0, "space", NEW_SPACE as f32)?;
            s.set_aux_effect(k, 1, soundcraft_dsp::plugins::dub::DUB_INFO.id)?;
            s.set_fx_param(k, Channel::Aux(1), 0, "sync", 1.0)?;
            s.set_fx_param(k, Channel::Aux(1), 0, "rate", NEW_DUB_RATE)?;
            let slot = s.add_effect(k, Channel::Main, soundcraft_dsp::plugins::brick::BRICK_INFO.id)?;
            s.store_defaults(k, Channel::Main, slot)?;
            s.set_fx_param(k, Channel::Main, slot, "character", NEW_BRICK.0)?;
            s.set_fx_param(k, Channel::Main, slot, "amount", NEW_BRICK.1)?;
            for (id, v) in NEW_SYNTH_SOUND {
                s.set_param(k, id, v)?;
            }
            // A channel strip on every track.
            for t in [s.synth, s.drums] {
                s.add_basics(k, t)?;
            }
            Ok(())
        })?;
        s.action("made", more)?;
        let mut s = Studio::from_engine(Engine::new(s.engine.session().clone()))?.monitored();
        s.set_swing(NEW_SHUFFLE);
        s.basics_on_new = true;
        Ok(s)
    }

    /// Opens a saved session (see [`Studio::save`]).
    pub fn open(path: &std::path::Path) -> Res<Studio> {
        let mut e = Engine::default();
        let path = path.to_str().ok_or("the project path is not Unicode")?;
        run(&mut e, "session.open", &json!({"path": path}))?;
        let mut s = Studio::from_engine(e)?.monitored();
        s.basics_on_new = true;
        Ok(s)
    }

    /// A session read some other way (a step of the history), its audio decoded, as
    /// [`Studio::open`] makes it.
    pub fn from_session(s: soundcraft_engine::model::Session) -> Res<Studio> {
        let mut st = Studio::from_engine(Engine::new(s))?.monitored();
        st.basics_on_new = true;
        Ok(st)
    }

    /// A session's arrangement as a studio (see `app::arrange_doc`): the project's tracks, each
    /// with a clip for every pass it played. `rolls`: its piano roll instruments. A track with no
    /// clips (stopped all through) is no channel; nothing of the loop (shuffle, parts, the
    /// matrix) plays in it: the arrangement has all of that written out.
    pub(crate) fn arranged(engine: Engine, rolls: Vec<TrackId>) -> Studio {
        let mut st = Studio::empty();
        st.engine = engine;
        st.rolls = rolls;
        let instruments = st.engine.session().tracks.iter().filter(|t| t.instrument.is_some());
        let drums = crate::drum_tracks::main_among(instruments).map(|t| (t.id, t.clips().first().map(|c| c.id)));
        if let Some((track, clip)) = drums {
            (st.drums, st.base_drums, st.drum_clip) = (track, track, clip.unwrap_or(ClipId(0)));
        }
        if let Some(first) = st.instruments().first().copied() {
            (st.synth, st.synth_clip) = (first.track, first.clip);
        }
        st
    }

    /// Finds the drum track (by name, else the second instrument track) and the instruments (the
    /// other instrument tracks, in order; the first is active) and their clips.
    pub(crate) fn from_engine(mut engine: Engine) -> Res<Studio> {
        rename_former_effects(&mut engine);
        let s = engine.session();
        let instruments: Vec<_> = s.tracks.iter().filter(|t| t.instrument.is_some()).collect();
        let drum_track = crate::drum_tracks::main_among(instruments.iter().copied()).or_else(|| instruments.get(1).copied()).ok_or("the session has no drum track")?;
        let (drums, drum_clip) = (drum_track.id, drum_track.clips().first().map(|c| c.id).ok_or("the drum track has no clip")?);
        let mut studio = Studio {
            engine,
            synth: TrackId(0),
            synth_clip: ClipId(0),
            active: 0,
            drums,
            drum_clip,
            base_drums: drums,
            lane_track: None,
            basics_on_new: false,
            gestures: 0,
            row_mutes: HashMap::new(),
            note_mutes: Arc::default(),
            swing: Arc::default(),
            track_swing: HashMap::new(),
            grain_sets: HashMap::new(),
            grains: Arc::default(),
            grains_told: Vec::new(),
            cut_seams: Vec::new(),
            cuts_told: Vec::new(),
            loop_extras: HashMap::new(),
            parts: HashMap::new(),
            views: HashMap::new(),
            keep_pitch: Vec::new(),
            stretch: crate::stretching::Cache::default(),
            targets: Arc::new(soundcraft_mix::LiveTargets::new(AUDITION_PORT)),
            silent: Vec::new(),
            chord_maps: Vec::new(),
            chord_depth: soundcraft_mix::PitchDepth::default(),
            pattern_passes: Vec::new(),
            stopped: Vec::new(),
            stops: Arc::default(),
            rolls: Vec::new(),
            loop_hold: None,
            looping: true,
            region: None,
        };
        let first = *studio.instruments().first().ok_or("the session has no synth track")?;
        (studio.synth, studio.synth_clip) = (first.track, first.clip);
        Ok(studio)
    }

    /// Every track plays live MIDI (auditions) on its own channel. A runtime flag, not part of
    /// the document or its undo history.
    fn monitored(mut self) -> Studio {
        self.monitor_all();
        self
    }

    /// Turns input monitoring on for every instrument (after one is added).
    pub fn monitor_all(&mut self) {
        let mut tracks: Vec<u64> = self.instruments().iter().chain(self.roll_tracks().iter()).map(|i| i.track.0).collect();
        tracks.extend(self.drum_tracks().iter().map(|d| d.track.0));
        if let Err(e) = run(&mut self.engine, "mix.input_monitor", &json!({"tracks": tracks, "value": true})) {
            log_note(&e);
        }
    }

    /// The instruments: every instrument track but the drum tracks that has a clip, in session order.
    pub fn instruments(&self) -> Vec<Inst> {
        let s = self.engine.session();
        s.tracks
            .iter()
            .filter(|t| t.instrument.is_some() && t.id != self.base_drums && !crate::drum_tracks::is_extra(t))
            .filter(|t| !self.rolls.contains(&t.id))
            .filter_map(|t| t.clips().first().map(|c| (t.id, c.id)))
            .map(|(track, clip)| Inst { track, clip })
            .collect()
    }

    /// The piano roll instruments, top to bottom as shown: the newest on top.
    pub fn roll_tracks(&self) -> Vec<Inst> {
        let s = self.engine.session();
        let mut out: Vec<Inst> = s
            .tracks
            .iter()
            .filter(|t| t.instrument.is_some() && self.rolls.contains(&t.id))
            .filter_map(|t| t.clips().first().map(|c| Inst { track: t.id, clip: c.id }))
            .collect();
        out.reverse();
        out
    }

    pub fn is_roll_track(&self, t: TrackId) -> bool {
        self.rolls.contains(&t) && self.engine.session().track(t).is_some()
    }

    /// Edits piano roll instrument `t` from now on (the notes, the panel): it is the "synth"
    /// until a canvas instrument is made active again. Nothing if it is not one.
    pub fn focus_roll(&mut self, t: TrackId) {
        if let Some(i) = self.roll_tracks().into_iter().find(|i| i.track == t) {
            (self.synth, self.synth_clip) = (i.track, i.clip);
        }
    }

    /// Every instrument's written pitches (all its clips' notes, drawn and rendered), by track id.
    pub fn instrument_pitches(&self) -> Vec<(u64, Vec<u8>)> {
        let s = self.engine.session();
        self.instruments()
            .iter()
            .filter_map(|i| s.track(i.track))
            .map(|t| {
                let pitches = t.clips().iter().flat_map(|c| match &c.content {
                    ClipContent::Midi { sequence } => sequence.notes.iter().map(|n| n.pitch).collect(),
                    _ => Vec::new(),
                });
                (t.id.0, pitches.collect())
            })
            .collect()
    }

    /// Makes the `i`th instrument active (the first if there is no such one).
    pub fn set_active(&mut self, i: usize) {
        let all = self.instruments();
        let i = if i < all.len() { i } else { 0 };
        if let Some(inst) = all.get(i) {
            (self.active, self.synth, self.synth_clip) = (i, inst.track, inst.clip);
        }
    }

    /// Re-finds the active instrument after an undo or redo (one may have come or gone).
    pub fn refresh_active(&mut self) {
        // The main drum track by name, should it have been replaced (a track brought over in its
        // place, or that undone).
        if self.engine.session().track(self.base_drums).is_none()
            && let Some(t) = crate::drum_tracks::main_among(self.engine.session().tracks.iter().filter(|t| t.instrument.is_some()))
        {
            self.base_drums = t.id;
        }
        if !self.drum_tracks().iter().any(|d| d.track == self.drums) {
            self.focus_drums(self.base_drums);
        }
        if let Some(r) = self.roll_tracks().into_iter().find(|i| i.track == self.synth) {
            self.synth_clip = r.clip;
            return;
        }
        let all = self.instruments();
        match all.iter().position(|i| i.track == self.synth) {
            Some(i) => (self.active, self.synth_clip) = (i, all[i].clip),
            None => self.set_active(0),
        }
    }

    /// Uses `targets` (one table for the app's life, like the row mutes), every channel free:
    /// the tracks of this project take them as they are auditioned.
    pub fn share_live_targets(&mut self, targets: Arc<soundcraft_mix::LiveTargets>) {
        for c in 0..soundcraft_mix::LIVE_TARGETS {
            targets.set(c, None);
        }
        self.targets = targets;
    }

    /// The audition port's channels and the tracks they reach (for the player).
    pub fn live_targets(&self) -> Arc<soundcraft_mix::LiveTargets> {
        Arc::clone(&self.targets)
    }

    /// The channel (1-based) of the audition port that reaches track `t`: its own while it is
    /// there, given the first time it is asked for. Channels of tracks that went are free again
    /// (an undo that brings one back gives it a channel anew). There are as many channels as
    /// tracks can be ([`MAX_TRACKS`]).
    pub fn audition_channel(&self, t: TrackId) -> u8 {
        if let Some(c) = self.targets.channel_of(t) {
            return c + 1;
        }
        let s = self.engine.session();
        let mut free = None;
        for c in 0..soundcraft_mix::LIVE_TARGETS {
            let gone = match u8::try_from(c).ok().and_then(|c| self.targets.track(c)) {
                Some(other) => s.track(other).is_none(),
                None => true,
            };
            if gone {
                self.targets.set(c, None);
                free = free.or(Some(c));
            }
        }
        let c = free.unwrap_or(soundcraft_mix::LIVE_TARGETS - 1);
        self.targets.set(c, Some(t));
        u8::try_from(c + 1).unwrap_or(16)
    }

    /// The audition channel (1-based) of the active instrument.
    pub fn channel(&self) -> u8 {
        self.audition_channel(self.synth)
    }

    /// Tracks of every kind (see [`MAX_TRACKS`]): a multitrack group is one, its channels none
    /// (see `crate::multitrack`).
    pub fn track_count(&self) -> usize {
        use soundcraft_engine::model::TrackKind as K;
        let s = self.engine.session();
        s.tracks.iter().filter(|t| matches!(t.kind, K::Instrument | K::Audio | K::Midi | K::Folder) && !crate::multitrack::is_member(t)).count()
    }

    /// An error when no track can be added (at [`MAX_TRACKS`]).
    pub fn room_for_a_track(&self) -> Res<()> {
        if self.track_count() >= MAX_TRACKS { Err(format!("{MAX_TRACKS} tracks at most")) } else { Ok(()) }
    }

    /// Adds an instrument track ("synth 2", ...) with the built-in synth and an empty clip as long
    /// as the arrangement; returns its place in the list. Monitor it after the gesture
    /// ([`Studio::monitor_all`]).
    pub fn add_instrument(&mut self, key: &str) -> Res<usize> {
        let n = self.instruments().len();
        let names: Vec<String> = self.engine.session().tracks.iter().map(|t| t.name.clone()).collect();
        let k = (n + 1..).find(|k| !names.contains(&format!("{SYNTH_TRACK} {k}"))).unwrap_or(n + 1);
        self.add_instrument_named(key, &format!("{SYNTH_TRACK} {k}"))
    }

    /// [`Studio::add_instrument`] under the name `name` (never a drum track's: "drums 2" would
    /// make it one).
    pub fn add_instrument_named(&mut self, key: &str, name: &str) -> Res<usize> {
        self.room_for_a_track()?;
        let n = self.instruments().len();
        let name = if crate::drum_tracks::is_extra_name(name) || name == DRUM_TRACK { format!("{name} melody") } else { name.to_string() };
        let p = json!({"kind": "instrument", "format": "stereo", "name": name, "instrument": SYNTH});
        let t = self.merged(key, "track.new", &p)?;
        let track = t["tracks"][0].as_u64().ok_or("track.new returned no track")?;
        let end = self.samples_at(self.total_ticks());
        self.merged(key, "midi.new_clip", &json!({"track": track, "start": 0, "length": end}))?;
        self.basics_for_new(key, TrackId(track))?;
        Ok(n)
    }

    /// Deletes instrument track `t` in gesture `key` (its rendered notes go with it; the app
    /// moves the canvas shapes). The last instrument stays.
    pub fn remove_instrument(&mut self, key: &str, t: TrackId) -> Res<()> {
        let all = self.instruments();
        if all.len() < 2 || !all.iter().any(|i| i.track == t) {
            return Err("the last instrument stays".into());
        }
        let mark = self.canvas_mark();
        self.merged(key, "track.delete", &json!({"tracks": [t.0]}))?;
        // The canvas mark lives on the first instrument: it moves to the new first.
        self.set_canvas_mark(key, mark)?;
        if self.synth == t {
            self.set_active(0);
        }
        Ok(())
    }

    /// Starts a fresh undo history on the same document (after a project was repaired on open).
    pub fn reset_history(&mut self) {
        let session = self.engine.session().clone();
        self.engine = Engine::new(session);
        self.monitor_all();
    }

    /// An empty stand-in (no tracks), on which every edit reports an error. Only for when the real
    /// one is not at hand: iced's boot function is `Fn`, so the studio built in `main` is handed
    /// over through an `Option` that could, in principle, already be empty.
    pub fn empty() -> Studio {
        Studio {
            engine: Engine::default(),
            synth: TrackId(0),
            synth_clip: ClipId(0),
            active: 0,
            drums: TrackId(0),
            drum_clip: ClipId(0),
            base_drums: TrackId(0),
            lane_track: None,
            basics_on_new: false,
            gestures: 0,
            row_mutes: HashMap::new(),
            note_mutes: Arc::default(),
            swing: Arc::default(),
            track_swing: HashMap::new(),
            grain_sets: HashMap::new(),
            grains: Arc::default(),
            grains_told: Vec::new(),
            cut_seams: Vec::new(),
            cuts_told: Vec::new(),
            loop_extras: HashMap::new(),
            parts: HashMap::new(),
            views: HashMap::new(),
            keep_pitch: Vec::new(),
            stretch: crate::stretching::Cache::default(),
            targets: Arc::new(soundcraft_mix::LiveTargets::new(AUDITION_PORT)),
            silent: Vec::new(),
            chord_maps: Vec::new(),
            chord_depth: soundcraft_mix::PitchDepth::default(),
            pattern_passes: Vec::new(),
            stopped: Vec::new(),
            stops: Arc::default(),
            rolls: Vec::new(),
            loop_hold: None,
            looping: true,
            region: None,
        }
    }

    // ---- reading ---------------------------------------------------------------------------

    fn raw(&self, clip: ClipId) -> Vec<Raw> {
        match self.engine.session().find_clip(clip).map(|(_, c)| &c.content) {
            Some(ClipContent::Midi { sequence }) => sequence
                .notes
                .iter()
                .map(|n| Raw {
                    key: NoteKey { pitch: n.pitch, start: n.start, length: n.length },
                    layer: Layer::of(n.channel),
                    velocity: n.velocity,
                    channel: n.channel,
                    release: n.release_velocity,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The active instrument's hand-drawn notes.
    pub fn notes(&self) -> Vec<NoteKey> {
        self.notes_of(self.synth_clip)
    }

    /// A clip's notes as the chord field moves them (all layers, but the pitches a code pattern
    /// keeps to itself), each with where it sounds and shows: a part's in its window (the others
    /// are not played), the rest (and the notes shapes send a part's track) where they are
    /// written.
    pub fn chord_notes_of(&self, i: Inst) -> Vec<crate::model::depth::ClipNote> {
        let window = self.part_windows().into_iter().find(|w| w.0 == i.track).map(|w| w.1);
        let (view, total) = (self.views.get(&i.clip), self.total_ticks());
        let sent = |r: &Raw| window.is_some() && r.layer == Layer::Generated;
        self.raw(i.clip)
            .into_iter()
            .filter(|r| r.channel != soundcraft_mix::VERBATIM_CHANNEL)
            // Past the arrangement's end nothing plays (but a long pattern's later passes).
            .filter(|r| window.is_some() || r.key.start < total || soundcraft_mix::PATTERN_CHANNELS.contains(&r.channel))
            .filter(|r| sent(r) || window.is_none_or(|w| (w.from..w.from + w.len).contains(&r.key.start)))
            .map(|r| crate::model::depth::ClipNote {
                start: r.key.start,
                pitch: r.key.pitch,
                length: r.key.length,
                at: window.filter(|_| !sent(&r)).map_or(r.key.start, |w| w.anchor + r.key.start - w.from),
                shown: view.filter(|_| !sent(&r)).map_or_else(|| vec![r.key.start], |v| v.shown(r.key.start)),
            })
            .collect()
    }

    /// A clip's hand-drawn notes (a part's as the roll shows it: see `views`).
    pub fn notes_of(&self, clip: ClipId) -> Vec<NoteKey> {
        let notes = self.layer(clip, Layer::Hand);
        match self.views.get(&clip) {
            Some(v) => crate::model::part_view::show_all(v, &notes),
            None => notes,
        }
    }

    /// [`Studio::hand_notes_of`] as the roll shows them (a part's repeats, its pass).
    pub fn shown_hand_notes_of(&self, clip: ClipId) -> Vec<(NoteKey, u8)> {
        let all = self.hand_notes_of(clip);
        let Some(v) = self.views.get(&clip) else { return all };
        let mut out: Vec<(NoteKey, u8)> = all.into_iter().flat_map(|(k, vel)| v.show(k).into_iter().map(move |s| (s, vel))).collect();
        out.sort_by_key(|n| (n.0.start, n.0.pitch));
        out
    }

    /// The part's notes under shown notes `keys` of `clip` (each once); as they are for a clip
    /// with no view. Refused past a long window's end.
    fn backs(&self, clip: ClipId, keys: &[NoteKey]) -> Res<Vec<NoteKey>> {
        let Some(v) = self.views.get(&clip) else { return Ok(keys.to_vec()) };
        let mut out = Vec::new();
        for k in keys {
            let b = v.back(*k).ok_or("past the end of the part's loop")?;
            if !out.contains(&b) {
                out.push(b);
            }
        }
        Ok(out)
    }

    /// The active instrument's notes rendered from canvas shapes.
    pub fn ghosts(&self) -> Vec<NoteKey> {
        self.layer(self.synth_clip, Layer::Rendered)
    }

    fn layer(&self, clip: ClipId, layer: Layer) -> Vec<NoteKey> {
        self.raw(clip).into_iter().filter(|r| r.layer == layer).map(|r| r.key).collect()
    }

    /// A clip's generated notes (a code pattern's), every pass.
    pub fn generated_of(&self, clip: ClipId) -> Vec<crate::pattern::notes::Gen> {
        let mut out: Vec<crate::pattern::notes::Gen> = self
            .raw(clip)
            .into_iter()
            .filter(|r| r.layer == Layer::Generated)
            .map(|r| crate::pattern::notes::Gen {
                start: r.key.start,
                length: r.key.length,
                pitch: r.key.pitch,
                velocity: r.velocity,
                verbatim: r.channel == soundcraft_mix::VERBATIM_CHANNEL,
                var: soundcraft_mix::variation_of(r.release),
            })
            .collect();
        out.sort();
        out
    }

    /// Makes a clip's generated layer `want`: removes what is not wanted, adds what is missing,
    /// leaving the other layers alone.
    pub fn replace_generated(&mut self, key: &str, clip: ClipId, want: &[crate::pattern::notes::Gen]) -> Res<()> {
        // What is wanted and not there yet, counted (a multiset).
        let mut missing: HashMap<crate::pattern::notes::Gen, usize> = HashMap::new();
        for g in want {
            *missing.entry(*g).or_default() += 1;
        }
        let mut gone = Vec::new();
        for (i, r) in self.raw(clip).into_iter().enumerate() {
            if r.layer != Layer::Generated {
                continue;
            }
            let g = crate::pattern::notes::Gen {
                start: r.key.start,
                length: r.key.length,
                pitch: r.key.pitch,
                velocity: r.velocity,
                verbatim: r.channel == soundcraft_mix::VERBATIM_CHANNEL,
                var: soundcraft_mix::variation_of(r.release),
            };
            match missing.get_mut(&g).filter(|n| **n > 0) {
                Some(n) => *n -= 1,
                None => gone.push(i),
            }
        }
        if !gone.is_empty() {
            self.merged(key, "midi.note_delete", &json!({"clip": clip.0, "indices": gone}))?;
        }
        let mut new: Vec<crate::pattern::notes::Gen> = missing.into_iter().flat_map(|(g, n)| std::iter::repeat_n(g, n)).collect();
        new.sort();
        for g in &new {
            let channel = if g.verbatim { soundcraft_mix::VERBATIM_CHANNEL } else { PATTERN_CHANNEL };
            let n = NoteKey { pitch: g.pitch, start: g.start, length: g.length };
            self.add_in_var(key, clip, &n, g.velocity, channel, g.var)?;
        }
        Ok(())
    }

    /// A drum track's generated hits (a code pattern's), every pass: (row, start, length).
    #[cfg(test)]
    pub fn generated_hits_of(&self, t: TrackId) -> Vec<(usize, i64, i64)> {
        let map = self.drum_map_of(t);
        let Some(clip) = self.drum_tracks().into_iter().find(|d| d.track == t).map(|d| d.clip) else { return Vec::new() };
        self.generated_of(clip).into_iter().filter_map(|g| map.row_of(g.pitch).map(|row| (row, g.start, g.length))).collect()
    }

    /// Every instrument's rendered notes, sorted.
    pub fn rendered(&self) -> Vec<Rendered> {
        let mut out: Vec<Rendered> = self
            .instruments()
            .iter()
            .enumerate()
            .flat_map(|(i, inst)| self.layer(inst.clip, Layer::Rendered).into_iter().map(move |key| Rendered { inst: i, key }))
            .collect();
        out.sort();
        out
    }

    /// The canvas mark in the session (0 if none).
    pub fn canvas_mark(&self) -> u64 {
        self.canvas_mark_in(self.engine.session())
    }

    /// The canvas mark in session `s` of this project (one of its history's, say): on its first
    /// instrument, as [`Studio::instruments`] finds it.
    pub fn canvas_mark_in(&self, s: &soundcraft_engine::model::Session) -> u64 {
        let first = s.tracks.iter().find(|t| {
            t.instrument.is_some()
                && t.id != self.base_drums
                && !crate::drum_tracks::is_extra(t)
                && !self.rolls.contains(&t.id)
                && !t.clips().is_empty()
        });
        first.and_then(|t| t.comments.strip_prefix(MARK_PREFIX)).and_then(|n| n.trim().parse().ok()).unwrap_or(0)
    }

    pub fn set_canvas_mark(&mut self, key: &str, mark: u64) -> Res<()> {
        if self.canvas_mark() == mark {
            return Ok(());
        }
        let first = *self.instruments().first().ok_or("no instrument")?;
        self.merged(key, "track.comments", &json!({"track": first.track.0, "comments": format!("{MARK_PREFIX}{mark}")})).map(drop)
    }

    /// Whether a piano roll instrument holds rendered notes: never rightly (the canvas renders
    /// only into its own instruments), but a project opened before its piano roll instruments
    /// were known had shapes rendered into them (see [`Studio::replace_rendered`]).
    pub fn rolls_hold_rendered(&self) -> bool {
        self.roll_tracks().iter().any(|r| !self.layer(r.clip, Layer::Rendered).is_empty())
    }

    /// Makes the rendered layer of every instrument `notes`: removes what is not wanted, adds what
    /// is missing (each as a multiset), leaving the hand-drawn notes alone. A piano roll
    /// instrument's rendered layer, which should not be there, goes (its other layers stay).
    pub fn replace_rendered(&mut self, key: &str, notes: &[Rendered]) -> Res<()> {
        for r in self.roll_tracks() {
            let stray = self.layer(r.clip, Layer::Rendered);
            self.delete_in(key, r.clip, &stray, Layer::Rendered)?;
        }
        for (i, inst) in self.instruments().into_iter().enumerate() {
            let want: Vec<NoteKey> = notes.iter().filter(|n| n.inst == i).map(|n| n.key).collect();
            let have = self.layer(inst.clip, Layer::Rendered);
            let gone = multiset_minus(&have, &want);
            let new = multiset_minus(&want, &have);
            self.delete_in(key, inst.clip, &gone, Layer::Rendered)?;
            let new: Vec<(NoteKey, u8)> = new.into_iter().map(|n| (n, VELOCITY)).collect();
            self.add_notes(key, inst.clip, &new, RENDER_CHANNEL, 0)?;
        }
        Ok(())
    }

    /// The drum hits: (row, start tick). Notes that are no row's note in the current map are
    /// left out.
    pub fn drum_hits(&self) -> Vec<(usize, i64)> {
        self.drum_hits_of(self.drums)
    }

    /// A drum track's hits (see [`Studio::drum_hits`]).
    pub fn drum_hits_of(&self, t: TrackId) -> Vec<(usize, i64)> {
        let map = self.drum_map_of(t);
        let Some(clip) = self.drum_tracks().into_iter().find(|d| d.track == t).map(|d| d.clip) else { return Vec::new() };
        self.raw(clip).into_iter().filter(|r| r.layer == Layer::Hand).filter_map(|r| map.row_of(r.key.pitch).map(|row| (row, r.key.start))).collect()
    }

    pub fn drum_map(&self) -> &'static DrumMap {
        self.drum_map_of(self.drums)
    }

    pub fn drum_map_of(&self, t: TrackId) -> &'static DrumMap {
        drums::map_for(self.instrument(t).as_deref().unwrap_or(DRUM_SYNTH))
    }

    pub fn bpm(&self) -> f64 {
        self.engine.session().tempo.tempo_at_tick(0)
    }

    /// Time signature (numerator, denominator).
    pub fn meter(&self) -> (u32, u32) {
        let m = self.engine.session().tempo.meter_at_tick(0);
        (m.numerator, m.denominator)
    }

    pub fn ticks_per_bar(&self) -> i64 {
        self.engine.session().tempo.meter_at_tick(0).ticks_per_bar().max(1)
    }

    pub fn ticks_per_beat(&self) -> i64 {
        self.engine.session().tempo.meter_at_tick(0).ticks_per_beat().max(1)
    }

    /// Length of the synth clip in ticks.
    fn clip_ticks(&self) -> i64 {
        let s = self.engine.session();
        // A piano roll part's clip may be longer (see [`Studio::parts`]): the drums' then.
        let clip = if self.parts.contains_key(&self.synth) { self.drum_clip } else { self.synth_clip };
        s.find_clip(clip).map_or(0, |(_, c)| {
            s.tempo.samples_to_ticks(c.start.saturating_add(c.length), s.sample_rate) - s.tempo.samples_to_ticks(c.start, s.sample_rate)
        })
    }

    /// The arrangement's length in bars.
    pub fn bars(&self) -> i64 {
        ((self.clip_ticks() as f64 / self.ticks_per_bar() as f64).round() as i64).max(1)
    }

    pub fn total_ticks(&self) -> i64 {
        self.bars() * self.ticks_per_bar()
    }

    /// Root pitch class and mode, from the key signature at 0 (C minor without one).
    pub fn key(&self) -> (u8, String) {
        self.engine.session().key_signatures.iter().find(|(at, _)| *at == 0).and_then(|(_, k)| scales::parse_key(k)).unwrap_or((0, "minor".into()))
    }

    /// A track's instrument plugin id.
    pub fn instrument(&self, track: TrackId) -> Option<String> {
        self.engine.session().track(track)?.instrument.as_ref().map(|i| i.plugin.clone())
    }

    /// A synth parameter's stored value (its default if unset).
    pub fn param(&self, id: &str) -> Option<f32> {
        self.param_of(self.synth, id)
    }

    /// A built-in instrument parameter's stored value on `track` (its default if unset).
    pub fn param_of(&self, track: TrackId, id: &str) -> Option<f32> {
        let ins = self.engine.session().track(track)?.instrument.as_ref()?;
        let info = soundcraft_dsp::plugin_info(&ins.plugin)?.param(id)?;
        Some(ins.params.get(id).copied().unwrap_or(info.default))
    }

    pub fn muted(&self, track: TrackId) -> bool {
        self.engine.session().track(track).is_some_and(|t| t.mixer.mute)
    }

    /// The arrangement on the timeline in samples (the loop).
    pub fn loop_range(&self) -> (i64, i64) {
        let s = self.engine.session();
        (0, s.tempo.tick_to_samples(self.total_ticks(), s.sample_rate))
    }

    pub fn ticks_at(&self, samples: i64) -> i64 {
        let s = self.engine.session();
        s.tempo.samples_to_ticks(samples, s.sample_rate)
    }

    pub fn samples_at(&self, ticks: i64) -> i64 {
        let s = self.engine.session();
        s.tempo.tick_to_samples(ticks, s.sample_rate)
    }

    // ---- gestures --------------------------------------------------------------------------

    /// A fresh undo key: every command run with it (until [`Studio::end_gesture`]) is one undo step.
    pub fn gesture(&mut self, what: &str) -> String {
        self.gestures += 1;
        format!("tangents-{what}-{}", self.gestures)
    }

    pub fn end_gesture(&mut self) {
        self.engine.end_merge();
    }

    /// Runs `f` as one undo step.
    pub fn action<T>(&mut self, what: &str, f: impl FnOnce(&mut Studio, &str) -> Res<T>) -> Res<T> {
        let key = self.gesture(what);
        let r = f(self, &key);
        self.end_gesture();
        r
    }

    /// One command of gesture `key`. A first command that changed nothing must not open the
    /// gesture: the next one would then fold into the previous, unrelated undo step.
    pub(crate) fn merged(&mut self, key: &str, id: &str, params: &Value) -> Res<Value> {
        let starting = self.engine.merge_key() != Some(key);
        let before = self.engine.session_arc();
        let r = self.engine.execute_merged(id, params, key).map_err(|err| format!("{id}: {err}"));
        if starting && Arc::ptr_eq(&before, &self.engine.session_arc()) {
            self.engine.end_merge();
        }
        r
    }

    // ---- notes -------------------------------------------------------------------------------

    fn index_of(&self, clip: ClipId, k: &NoteKey, layer: Layer) -> Option<usize> {
        self.raw(clip).iter().position(|r| r.key == *k && r.layer == layer)
    }

    /// Adds a note; `channel` 0 for a hand-drawn one, [`RENDER_CHANNEL`] for a rendered one.
    fn add_in(&mut self, key: &str, clip: ClipId, n: &NoteKey, velocity: u8, channel: u8) -> Res<()> {
        self.add_in_var(key, clip, n, velocity, channel, 0)
    }

    /// [`Studio::add_in`] for a drum hit naming sound variation `var`.
    fn add_in_var(&mut self, key: &str, clip: ClipId, n: &NoteKey, velocity: u8, channel: u8, var: u8) -> Res<()> {
        let p = json!({
            "clip": clip.0, "pitch": n.pitch, "start_ticks": n.start, "length_ticks": n.length.max(1), "velocity": velocity, "channel": channel,
            "release_velocity": soundcraft_mix::release_for(var),
        });
        self.merged(key, "midi.note_add", &p).map(drop)
    }

    /// Deletes notes of one layer.
    fn delete_in(&mut self, key: &str, clip: ClipId, keys: &[NoteKey], layer: Layer) -> Res<()> {
        let mut pool: HashMap<NoteKey, Vec<usize>> = HashMap::new();
        for (i, r) in self.raw(clip).into_iter().enumerate().rev() {
            if r.layer == layer {
                pool.entry(r.key).or_default().push(i);
            }
        }
        let mut indices: Vec<usize> = keys.iter().filter_map(|k| pool.get_mut(k).and_then(Vec::pop)).collect();
        indices.sort_unstable();
        if indices.is_empty() {
            return Ok(());
        }
        let raw = self.raw(clip);
        let gone: Vec<NudgeId> = indices.iter().filter_map(|i| raw.get(*i)).map(|r| (r.channel, r.key.start, r.key.pitch)).collect();
        self.merged(key, "midi.note_delete", &json!({"clip": clip.0, "indices": indices}))?;
        // Their manual offsets go with them (unless a note just like one is still there).
        let have = self.nudges_of(clip);
        let left = self.raw(clip);
        let clear: Vec<(NudgeId, Option<f64>)> = gone
            .into_iter()
            .filter(|id| have.contains_key(id) && !left.iter().any(|r| (r.channel, r.key.start, r.key.pitch) == *id))
            .map(|id| (id, None))
            .collect();
        self.set_nudges(key, clip, &clear)
    }

    /// Changes notes of one layer in place: each `(old, new)` pair, keeping its velocity (and
    /// channel, so its layer).
    fn edit_in(&mut self, key: &str, clip: ClipId, pairs: &[(NoteKey, NoteKey)], layer: Layer) -> Res<()> {
        // Manual offsets move with their notes (see `timing`).
        let raw = self.raw(clip);
        let ids: Vec<(NudgeId, NudgeId)> = pairs
            .iter()
            .filter_map(|(o, n)| raw.iter().find(|r| r.key == *o && r.layer == layer).map(|r| ((r.channel, o.start, o.pitch), (r.channel, n.start, n.pitch))))
            .collect();
        let carry = self.carried(clip, &ids);
        for (old, new) in pairs.iter().filter(|(a, b)| a != b) {
            let i = self.index_of(clip, old, layer).ok_or("a note being edited is gone")?;
            let p = json!({"clip": clip.0, "index": i, "pitch": new.pitch, "start_ticks": new.start, "length_ticks": new.length.max(1)});
            self.merged(key, "midi.note_edit", &p)?;
        }
        self.set_nudges(key, clip, &carry)
    }

    pub fn add_note(&mut self, key: &str, n: &NoteKey) -> Res<()> {
        let n = self.backs(self.synth_clip, &[*n])?;
        self.add_in(key, self.synth_clip, &n[0], VELOCITY, 0)
    }

    pub fn delete_notes(&mut self, key: &str, keys: &[NoteKey]) -> Res<()> {
        let keys: Vec<NoteKey> = keys.iter().filter_map(|k| self.backs(self.synth_clip, &[*k]).ok()).flatten().collect();
        let mut once = Vec::new();
        for k in keys {
            if !once.contains(&k) {
                once.push(k);
            }
        }
        self.delete_in(key, self.synth_clip, &once, Layer::Hand)
    }

    /// Moves or resizes notes: `old[i]` becomes `new[i]` (a part's repeats of one note move it
    /// once).
    pub fn change_notes(&mut self, key: &str, old: &[NoteKey], new: &[NoteKey]) -> Res<()> {
        let clip = self.synth_clip;
        let mut pairs: Vec<(NoteKey, NoteKey)> = Vec::new();
        for (o, n) in old.iter().zip(new) {
            let (o, n) = (self.backs(clip, &[*o])?[0], self.backs(clip, &[*n])?[0]);
            if !pairs.iter().any(|p| p.0 == o) {
                pairs.push((o, n));
            }
        }
        self.edit_in(key, clip, &pairs, Layer::Hand)
    }

    /// Clip `clip`'s hand-layer notes with their velocities (an instrument's piano-roll notes, a
    /// drum track's hits as notes).
    /// The rendered notes' velocities in `clip`.
    #[cfg(test)]
    pub fn raw_velocities(&self, clip: ClipId) -> Vec<u8> {
        self.raw(clip).into_iter().filter(|r| r.layer == Layer::Rendered).map(|r| r.velocity).collect()
    }

    pub fn hand_notes_of(&self, clip: ClipId) -> Vec<(NoteKey, u8)> {
        self.raw(clip).into_iter().filter(|r| r.layer == Layer::Hand).map(|r| (r.key, r.velocity)).collect()
    }

    /// Gives `clip`'s hand-layer notes the velocities `notes` name (1–127), in gesture `key`.
    pub fn set_velocities(&mut self, key: &str, clip: ClipId, notes: &[(NoteKey, u8)]) -> Res<()> {
        let mut parts: Vec<(NoteKey, u8)> = Vec::new();
        for (k, v) in notes {
            let b = self.backs(clip, &[*k])?[0];
            if !parts.iter().any(|p| p.0 == b) {
                parts.push((b, *v));
            }
        }
        for (k, v) in &parts {
            let i = self.index_of(clip, k, Layer::Hand).ok_or("a note being edited is gone")?;
            self.merged(key, "midi.note_edit", &json!({"clip": clip.0, "index": i, "velocity": (*v).clamp(1, 127)}))?;
        }
        Ok(())
    }

    /// Adds hand-layer notes with their velocities to the edited instrument's clip.
    pub fn add_notes_with(&mut self, key: &str, notes: &[(NoteKey, u8)]) -> Res<()> {
        let clip = self.synth_clip;
        let mut parts: Vec<(NoteKey, u8)> = Vec::new();
        for (k, v) in notes {
            let b = self.backs(clip, &[*k])?[0];
            if !parts.iter().any(|p| p.0 == b) {
                parts.push((b, *v));
            }
        }
        // A copy of a kept knock is one too (see `add_knocks`).
        let knocks: Vec<(u8, u8)> =
            self.raw(clip).iter().filter(|r| r.layer == Layer::Hand && soundcraft_mix::variation_of(r.release) == KNOCK).map(|r| (r.key.pitch, r.velocity)).collect();
        let (struck, plain): (Vec<_>, Vec<_>) = parts.into_iter().partition(|(k, v)| knocks.contains(&(k.pitch, *v)));
        self.add_notes(key, clip, &plain, 0, 0)?;
        self.add_notes(key, clip, &struck, 0, KNOCK)
    }

    /// Takes every note of `clip` but the hand-drawn ones away (rendered, generated).
    pub fn keep_only_hand_notes(&mut self, key: &str, clip: ClipId) -> Res<()> {
        let indices: Vec<usize> = self.raw(clip).iter().enumerate().filter(|(_, r)| r.layer != Layer::Hand).map(|(i, _)| i).collect();
        if indices.is_empty() {
            return Ok(());
        }
        self.merged(key, "midi.note_delete", &json!({"clip": clip.0, "indices": indices})).map(drop)
    }

    /// Takes every note of `clip` away but its hand-drawn `keep` (as stored, each as a
    /// multiset): a track split off keeps only what was picked (see `app::duplicate`).
    pub fn keep_only(&mut self, key: &str, clip: ClipId, keep: &[NoteKey]) -> Res<()> {
        let mut pool = keep.to_vec();
        let indices: Vec<usize> = self
            .raw(clip)
            .iter()
            .enumerate()
            .filter(|(_, r)| match pool.iter().position(|k| r.layer == Layer::Hand && *k == r.key) {
                Some(p) => {
                    pool.swap_remove(p);
                    false
                }
                None => true,
            })
            .map(|(i, _)| i)
            .collect();
        if indices.is_empty() {
            return Ok(());
        }
        self.merged(key, "midi.note_delete", &json!({"clip": clip.0, "indices": indices})).map(drop)
    }

    /// The notes of `clip` as stored behind `shown` (as the roll shows them: a part's repeats
    /// of one note are that note, once).
    pub fn stored_keys(&self, clip: ClipId, shown: &[NoteKey]) -> Res<Vec<NoteKey>> {
        self.backs(clip, shown)
    }

    /// Takes every hand-layer note of `clip` away (the rendered and generated layers stay).
    pub fn clear_hand_notes(&mut self, key: &str, clip: ClipId) -> Res<()> {
        let indices: Vec<usize> = self.raw(clip).iter().enumerate().filter(|(_, r)| r.layer == Layer::Hand).map(|(i, _)| i).collect();
        if indices.is_empty() {
            return Ok(());
        }
        self.merged(key, "midi.note_delete", &json!({"clip": clip.0, "indices": indices})).map(drop)
    }

    /// Adds many hand-layer notes, each with its velocity, to `clip` in gesture `key` (a drum
    /// track's as plain hits, sound variation 0).
    pub fn add_hand_notes(&mut self, key: &str, clip: ClipId, notes: &[(NoteKey, u8)]) -> Res<()> {
        self.add_notes(key, clip, notes, 0, 0)
    }

    /// [`Studio::add_hand_notes`] for knocks on a contraption: notes that strike it even while it is
    /// struck "manually" only (they name the variation [`KNOCK`], which any other device ignores).
    pub fn add_knocks(&mut self, key: &str, clip: ClipId, notes: &[(NoteKey, u8)]) -> Res<()> {
        self.add_notes(key, clip, notes, 0, KNOCK)
    }

    /// Adds many notes on `channel` (so of its layer) naming variation `var`, each with its velocity, to `clip` in
    /// gesture `key`. The first goes through the engine command, which opens the gesture's undo
    /// step; the rest join the clip at once: a command per note copies the session each time,
    /// too slow for a whole MIDI file.
    fn add_notes(&mut self, key: &str, clip: ClipId, notes: &[(NoteKey, u8)], channel: u8, var: u8) -> Res<()> {
        let Some((first, rest)) = notes.split_first() else { return Ok(()) };
        self.add_in_var(key, clip, &first.0, first.1.clamp(1, 127), channel, var)?;
        if rest.is_empty() {
            return Ok(());
        }
        let Some(ClipContent::Midi { sequence }) = self.engine.session_mut().find_clip_mut(clip).map(|c| &mut c.content) else {
            return Err("not a MIDI clip".into());
        };
        sequence.notes.extend(rest.iter().map(|(k, v)| soundcraft_midi::Note {
            pitch: k.pitch.min(127),
            velocity: (*v).clamp(1, 127),
            release_velocity: soundcraft_mix::release_for(var),
            channel,
            start: k.start.max(0),
            length: k.length.max(1),
        }));
        sequence.sort();
        Ok(())
    }

    /// A clip's rendered notes with their velocities.
    pub fn rendered_notes_of(&self, clip: ClipId) -> Vec<(NoteKey, u8)> {
        self.raw(clip).into_iter().filter(|r| r.layer == Layer::Rendered).map(|r| (r.key, r.velocity)).collect()
    }

    /// Gives `clip`'s rendered notes that still have the velocity a render gives
    /// ([`VELOCITY`]) the velocities `notes` name. Only inside a gesture that added them (its undo
    /// step holds the document from before): the velocities join that step.
    pub fn set_rendered_velocities(&mut self, clip: ClipId, notes: &[(NoteKey, u8)]) -> Res<()> {
        let want: HashMap<NoteKey, u8> = notes.iter().copied().collect();
        let stale = |r: &Raw| r.layer == Layer::Rendered && r.velocity == VELOCITY && want.get(&r.key).is_some_and(|v| *v != VELOCITY);
        if !self.raw(clip).iter().any(stale) {
            return Ok(());
        }
        let Some(ClipContent::Midi { sequence }) = self.engine.session_mut().find_clip_mut(clip).map(|c| &mut c.content) else {
            return Err("not a MIDI clip".into());
        };
        for n in sequence.notes.iter_mut().filter(|n| Layer::of(n.channel) == Layer::Rendered && n.velocity == VELOCITY) {
            if let Some(v) = want.get(&NoteKey { pitch: n.pitch, start: n.start, length: n.length }) {
                n.velocity = (*v).clamp(1, 127);
            }
        }
        Ok(())
    }

    /// Every note of `clip`, any layer, as it sounds: (start, end) ticks.
    pub fn note_spans(&self, clip: ClipId) -> Vec<(i64, i64)> {
        self.raw(clip).iter().map(|r| (r.key.start, r.key.end())).collect()
    }

    /// Whether `clip` holds slide events (see `soundcraft_mix::slides`).
    pub fn has_slides(&self, clip: ClipId) -> bool {
        match self.engine.session().find_clip(clip).map(|(_, c)| &c.content) {
            Some(ClipContent::Midi { sequence }) => sequence.ctrls.iter().any(|c| soundcraft_mix::slide_cents(c).is_some()),
            _ => false,
        }
    }

    /// `clip`'s slide events become `events` (ticks, cents), within gesture `key`.
    pub fn set_slides(&mut self, key: &str, clip: ClipId, events: &[(i64, i32)]) -> Res<()> {
        let list: Vec<[i64; 2]> = events.iter().map(|(t, c)| [*t, i64::from(*c)]).collect();
        self.merged(key, "midi.slides", &json!({"clip": clip.0, "events": list})).map(drop)
    }

    /// Track `t`'s bend range as set (semitones; see `soundcraft_mix::slides`).
    pub fn bend_range(&self, t: TrackId) -> f64 {
        let d = f64::from(soundcraft_mix::BEND_RANGE_DEFAULT);
        self.engine.session().edit.values.get(&soundcraft_mix::range_key(t)).copied().filter(|v| v.is_finite()).unwrap_or(d)
    }

    /// Audio track `t`'s gain as set (0 silence, 1 as it is, 2 twice as loud).
    pub fn gain(&self, t: TrackId) -> f64 {
        f64::from(soundcraft_mix::gain_set(self.engine.session(), t))
    }

    /// Sets audio track `t`'s gain, within gesture `key`.
    pub fn set_gain(&mut self, key: &str, t: TrackId, gain: f64) -> Res<()> {
        self.merged(key, "mix.track_gain", &json!({"track": t.0, "gain": gain})).map(drop)
    }

    /// Sets track `t`'s bend range (semitones), within gesture `key`.
    pub fn set_bend_range(&mut self, key: &str, t: TrackId, semis: f64) -> Res<()> {
        let v = (semis.round() != f64::from(soundcraft_mix::BEND_RANGE_DEFAULT)).then_some(semis);
        self.merged(key, "midi.bend_range", &json!({"track": t.0, "semitones": v})).map(drop)
    }

    /// Renames track `t`. A drum track given a name that does not tell it is one stays one by a
    /// mark (see `drum_tracks`).
    pub fn rename_track(&mut self, key: &str, t: TrackId, name: &str) -> Res<()> {
        if self.engine.session().track(t).is_some_and(|x| x.name == name) {
            return Ok(());
        }
        use crate::drum_tracks::{EXTRA_MARK, MAIN_MARK, is_extra_name};
        let mark = if t == self.base_drums {
            (name != DRUM_TRACK).then_some(MAIN_MARK)
        } else {
            (self.is_drum_track(t) && !is_extra_name(name)).then_some(EXTRA_MARK)
        };
        self.merged(key, "track.rename", &json!({"track": t.0, "name": name}))?;
        match mark {
            Some(mark) => self.merged(key, "track.comments", &json!({"track": t.0, "comments": mark})).map(drop),
            None => Ok(()),
        }
    }

    // ---- drums ---------------------------------------------------------------------------------

    /// The hit of `row` inside the cell `start..start + step`, if any.
    pub fn drum_hit_in(&self, row: usize, start: i64, step: i64) -> Option<NoteKey> {
        let note = self.drum_map().note(row);
        self.raw(self.drum_clip)
            .into_iter()
            .filter(|r| r.layer == Layer::Hand)
            .map(|r| r.key)
            .find(|k| k.pitch == note && k.start >= start && k.start < start + step)
    }

    /// Adds hits to drum track `t`: (row, start, length, velocity, sound variation).
    pub fn add_drum_hits(&mut self, key: &str, t: TrackId, hits: &[FullHit]) -> Res<()> {
        let clip = self.drum_tracks().into_iter().find(|d| d.track == t).ok_or("no such drum track")?.clip;
        let map = self.drum_map_of(t);
        for &(row, start, length, velocity, var) in hits {
            self.add_in_var(key, clip, &NoteKey { pitch: map.note(row), start, length }, velocity.max(1), 0, var)?;
        }
        Ok(())
    }

    /// Gives hits `(row, start)` of drum track `t` sound variation `var` (one each).
    pub fn set_drum_variation(&mut self, key: &str, t: TrackId, hits: &[(usize, i64)], var: u8) -> Res<()> {
        let clip = self.drum_clip_of(t)?;
        let map = self.drum_map_of(t);
        let release = soundcraft_mix::release_for(var);
        for &(row, start) in hits {
            let pitch = map.note(row);
            // Looked up afresh each time: an edit re-sorts the clip.
            let at =
                self.raw(clip).iter().position(|r| r.layer == Layer::Hand && r.key.pitch == pitch && r.key.start == start && r.release != release);
            if let Some(i) = at {
                self.merged(key, "midi.note_edit", &json!({"clip": clip.0, "index": i, "release_velocity": release}))?;
            }
        }
        Ok(())
    }

    /// Drum track `t`'s clip.
    pub(crate) fn drum_clip_of(&self, t: TrackId) -> Res<ClipId> {
        Ok(self.drum_tracks().into_iter().find(|d| d.track == t).ok_or("no such drum track")?.clip)
    }

    /// Drum track `t`'s hand-placed hits, whole: (row, start, length, velocity, variation).
    pub fn drum_hits_full(&self, t: TrackId) -> Vec<FullHit> {
        let map = self.drum_map_of(t);
        let Ok(clip) = self.drum_clip_of(t) else { return Vec::new() };
        self.raw(clip)
            .into_iter()
            .filter(|r| r.layer == Layer::Hand)
            .filter_map(|r| map.row_of(r.key.pitch).map(|row| (row, r.key.start, r.key.length, r.velocity, soundcraft_mix::variation_of(r.release))))
            .collect()
    }

    /// Takes hits `(row, start)` of drum track `t` away (one each).
    pub fn delete_drum_hits(&mut self, key: &str, t: TrackId, hits: &[(usize, i64)]) -> Res<()> {
        let clip = self.drum_clip_of(t)?;
        let map = self.drum_map_of(t);
        let mut pool = self.drum_hits_full(t);
        let mut keys = Vec::new();
        for h in hits {
            if let Some(i) = pool.iter().position(|p| (p.0, p.1) == *h) {
                let p = pool.swap_remove(i);
                keys.push(NoteKey { pitch: map.note(p.0), start: p.1, length: p.2 });
            }
        }
        self.delete_in(key, clip, &keys, Layer::Hand)
    }

    /// Moves hits of drum track `t`: `from[i]` goes to `to[i]`, keeping its length and velocity.
    pub fn move_drum_hits(&mut self, key: &str, t: TrackId, from: &[(usize, i64)], to: &[(usize, i64)]) -> Res<()> {
        let mut pool = self.drum_hits_full(t);
        let (mut gone, mut add) = (Vec::new(), Vec::new());
        for (f, d) in from.iter().zip(to).filter(|(f, d)| f != d) {
            if let Some(i) = pool.iter().position(|p| (p.0, p.1) == *f) {
                let p = pool.swap_remove(i);
                gone.push(*f);
                add.push((d.0, d.1, p.2, p.3, p.4));
            }
        }
        // Manual offsets move with their hits (see `timing`).
        let clip = self.drum_clip_of(t)?;
        let map = self.drum_map_of(t);
        let ids: Vec<(NudgeId, NudgeId)> = gone.iter().zip(&add).map(|(f, d)| ((0, f.1, map.note(f.0)), (0, d.1, map.note(d.0)))).collect();
        let carry = self.carried(clip, &ids);
        self.delete_drum_hits(key, t, &gone)?;
        self.add_drum_hits(key, t, &add)?;
        self.set_nudges(key, clip, &carry)
    }

    /// Leaves one hit of drum track `t` at each of `at` (a move or a copy landed on others).
    pub fn dedupe_drum_hits(&mut self, key: &str, t: TrackId, at: &[(usize, i64)]) -> Res<()> {
        let hits = self.drum_hits_of(t);
        let mut seen: Vec<(usize, i64)> = Vec::new();
        let mut extra = Vec::new();
        for h in at {
            if seen.contains(h) {
                continue;
            }
            seen.push(*h);
            let n = hits.iter().filter(|x| *x == h).count();
            extra.extend(std::iter::repeat_n(*h, n.saturating_sub(1)));
        }
        if extra.is_empty() { Ok(()) } else { self.delete_drum_hits(key, t, &extra) }
    }

    /// Puts a hit in a cell (`on`) or takes the one there away.
    pub fn set_drum_hit(&mut self, key: &str, row: usize, start: i64, step: i64, on: bool) -> Res<bool> {
        self.set_drum_hit_in(key, row, start, step, on, 0)
    }

    /// [`Studio::set_drum_hit`], a new hit playing variation `var`.
    pub fn set_drum_hit_in(&mut self, key: &str, row: usize, start: i64, step: i64, on: bool, var: u8) -> Res<bool> {
        match (on, self.drum_hit_in(row, start, step)) {
            (true, None) => {
                let n = NoteKey { pitch: self.drum_map().note(row), start, length: step.max(1) };
                self.add_in_var(key, self.drum_clip, &n, VELOCITY, 0, var).map(|()| true)
            }
            (false, Some(k)) => self.delete_in(key, self.drum_clip, &[k], Layer::Hand).map(|()| true),
            _ => Ok(false),
        }
    }

    // ---- drum row mutes ----------------------------------------------------------------------

    /// The edited drum track's row mutes.
    pub fn row_mutes(&self) -> RowMutes {
        self.row_mutes_of(self.drums)
    }

    pub fn row_mutes_of(&self, t: TrackId) -> RowMutes {
        self.row_mutes.get(&t).copied().unwrap_or_default()
    }

    pub fn set_row_mutes_of(&mut self, t: TrackId, mutes: RowMutes) {
        self.row_mutes.insert(t, mutes);
        self.apply_row_mutes();
    }

    /// Mutes or unmutes a row of the edited drum track; returns whether it is muted now. Not an
    /// undo step.
    pub fn toggle_row_mute(&mut self, row: usize) -> bool {
        self.toggle_row_mute_of(self.drums, row)
    }

    pub fn toggle_row_mute_of(&mut self, t: TrackId, row: usize) -> bool {
        let m = self.row_mutes.entry(t).or_default();
        let Some(m) = m.get_mut(row) else { return false };
        *m = !*m;
        let on = *m;
        self.apply_row_mutes();
        on
    }

    /// The pitches the edited drum track must not strike: the muted rows' notes in its map.
    pub fn muted_pitches(&self) -> u128 {
        self.muted_pitches_of(self.drums)
    }

    pub fn muted_pitches_of(&self, t: TrackId) -> u128 {
        drums::muted_pitches(self.drum_map_of(t), &self.row_mutes_of(t))
    }

    /// The pitches of drum track `t` whose mute the modulation matrix drives: the mixer plays
    /// those as it says, a bounce too.
    pub fn driven_mutes(&self, t: TrackId) -> u128 {
        self.engine.modulation.as_ref().map_or(0, |m| m.mutes_on(t))
    }

    /// Hands the filter every drum track's muted pitches in its current map (after a mute, an
    /// instrument switch, an undo of one). Lock-free; the player hears it from its next block.
    pub fn apply_row_mutes(&self) {
        let drums = self.drum_tracks();
        // Slots of tracks that went (or of another project's) are let go of first: with at
        // most `MAX_TRACKS` drum tracks, as many as the filter has slots, there is always room.
        self.note_mutes.retain(|t| drums.iter().any(|d| d.track == t));
        for d in drums {
            let _ = self.note_mutes.set(d.track, self.muted_pitches_of(d.track));
        }
    }

    /// The pitch filter, for the player.
    pub fn note_mutes(&self) -> Arc<NoteMutes> {
        Arc::clone(&self.note_mutes)
    }

    /// Uses `mutes` as the filter (one filter for the app's life, whichever project is open).
    pub fn share_note_mutes(&mut self, mutes: Arc<NoteMutes>) {
        self.note_mutes = mutes;
        self.apply_row_mutes();
    }

    /// The shuffle amount, 0 (straight) to 1 (the off-beat 16ths half a 16th late).
    pub fn swing(&self) -> f32 {
        self.swing.get()
    }

    pub fn set_swing(&self, amount: f32) {
        self.swing.set(amount);
    }

    /// The shared amount, for the player.
    pub fn swing_arc(&self) -> Arc<Swing> {
        Arc::clone(&self.swing)
    }

    /// Uses `swing` (one for the app's life, like the row mutes), set to this project's amounts.
    pub fn share_swing(&mut self, swing: Arc<Swing>) {
        swing.set(self.swing.get());
        swing.clear_tracks();
        for (t, a) in &self.track_swing {
            swing.set_track(*t, Some(*a));
        }
        self.swing = swing;
    }

    /// Gives track `t` its own shuffle, or lets it follow the global one (`None`).
    pub fn set_track_swing(&mut self, t: TrackId, amount: Option<f32>) {
        match amount {
            Some(a) => self.track_swing.insert(t, a.clamp(0.0, 1.0)),
            None => self.track_swing.remove(&t),
        };
        if !self.swing.set_track(t, amount) {
            // Full only with tracks that went: let them follow the global amount (their own
            // comes back with them, from the settings) and try again. With at most
            // `MAX_TRACKS` tracks, as many as the table has slots, there is then room.
            let s = self.engine.session();
            let gone: Vec<TrackId> = self.track_swing.keys().copied().filter(|x| s.track(*x).is_none()).collect();
            for g in gone {
                self.track_swing.remove(&g);
                self.swing.set_track(g, None);
            }
            let _ = self.swing.set_track(t, amount);
        }
    }

    /// The shuffle track `t` plays with (its own, else the global one).
    pub fn track_swing_of(&self, t: TrackId) -> f32 {
        self.swing.amount_for(t)
    }

    /// How track `t`'s notes play around the grid: its shuffle, its time warp.
    pub fn groove(&self, t: TrackId) -> soundcraft_mix::Groove<'_> {
        soundcraft_mix::Groove { swing: f64::from(self.swing.amount_for(t)), warp: self.engine.warps.as_deref().and_then(|w| w.of(t)) }
    }

    /// The tracks with their own shuffle.
    pub fn tracks_with_swing(&self) -> Vec<TrackId> {
        self.track_swing.keys().copied().collect()
    }

    /// The audio tracks' time stretches (from their settings; the rest have none). One-shots
    /// play and bounce stretched from now on; a change of length needs a lay-out
    /// ([`Studio::lay_out`]), which reads them.
    pub fn set_grains(&mut self, sets: impl IntoIterator<Item = (TrackId, soundcraft_mix::GrainSet)>) {
        self.grain_sets = sets.into_iter().collect();
        self.tell_grains();
    }

    /// Track `t`'s time stretch, if its settings ask for one.
    pub fn grain_of(&self, t: TrackId) -> Option<soundcraft_mix::GrainSet> {
        // A group's channel: the group's (see `crate::multitrack`).
        self.grain_sets.get(&t).or_else(|| self.grain_sets.get(&self.shown_as(t))).copied()
    }

    /// The one-shots that stretch, as played: (track, stretch).
    pub(crate) fn stretched_one_shots(&self) -> Vec<(TrackId, soundcraft_mix::GrainSet)> {
        let s = self.engine.session();
        let one_shot = |t: TrackId| s.track(t).and_then(|t| t.clips().iter().find(|c| c.is_audio()).map(|c| c.loop_id.is_none())).unwrap_or(false);
        // A group's stretch is each of its channels'.
        let mut out: Vec<_> =
            self.grain_sets.iter().flat_map(|(t, g)| self.playing_tracks(*t).into_iter().map(|m| (m, *g))).filter(|(t, _)| one_shot(*t)).collect();
        out.sort_by_key(|(t, _)| t.0);
        out
    }

    /// Brings the shared table up to date (only what changed, so a track playing on is never
    /// let go of for a moment). After a change of mode, an undo or an open.
    pub fn tell_grains(&mut self) {
        let want = self.stretched_one_shots();
        for t in self.grains_told.iter().filter(|t| !want.iter().any(|(w, _)| w == *t)) {
            self.grains.set(*t, None);
        }
        // Only tracks that are there, at most `MAX_TRACKS`, as many as the table has slots.
        for (t, g) in &want {
            let _ = self.grains.set(*t, Some(*g));
        }
        self.grains_told = want.into_iter().map(|(t, _)| t).collect();
        // A group's channels play as it does.
        let cut: Vec<TrackId> = self.cut_seams.iter().flat_map(|t| self.playing_tracks(*t)).collect();
        for t in self.cuts_told.iter().filter(|t| !cut.contains(t)) {
            self.grains.set_plain_seams(*t, false);
        }
        for t in &cut {
            let _ = self.grains.set_plain_seams(*t, true);
        }
        self.cuts_told = cut;
    }

    /// The audio loops whose seams play as cut (their settings' crossfade off); the others'
    /// are crossfaded.
    pub fn set_cut_seams(&mut self, tracks: impl IntoIterator<Item = TrackId>) {
        self.cut_seams = tracks.into_iter().collect();
        self.tell_grains();
    }

    /// Whether loop `t`'s seams are crossfaded.
    pub fn crossfades(&self, t: TrackId) -> bool {
        !(self.cut_seams.contains(&t) || self.cut_seams.contains(&self.shown_as(t)))
    }

    /// The shared table, for the player.
    pub fn grains_arc(&self) -> Arc<soundcraft_mix::Grains> {
        Arc::clone(&self.grains)
    }

    /// Uses `grains` (one for the app's life, like the shuffle), set to this project's.
    pub fn share_grains(&mut self, grains: Arc<soundcraft_mix::Grains>) {
        grains.clear();
        self.grains = grains;
        self.grains_told.clear();
        self.cuts_told.clear();
        self.tell_grains();
    }

    /// Track `t`'s own shuffle, if it has one.
    #[cfg(test)]
    pub fn track_swing(&self, t: TrackId) -> Option<f32> {
        self.track_swing.get(&t).copied()
    }

    // ---- arrangement -----------------------------------------------------------------------------

    /// Every clip (instruments of both kinds and drum tracks).
    fn clips(&self) -> Vec<ClipId> {
        self.instruments().iter().chain(self.roll_tracks().iter()).map(|i| i.clip).chain(self.drum_tracks().iter().map(|d| d.clip)).collect()
    }

    /// Every track (instruments of both kinds and drum tracks).
    fn tracks(&self) -> Vec<TrackId> {
        self.instruments().iter().chain(self.roll_tracks().iter()).map(|i| i.track).chain(self.drum_tracks().iter().map(|d| d.track)).collect()
    }

    /// Takes the hand notes `keys` out of `clip`.
    pub fn delete_hand_notes(&mut self, key: &str, clip: ClipId, keys: &[NoteKey]) -> Res<()> {
        self.delete_in(key, clip, keys, Layer::Hand)
    }

    /// Sets every clip to `ticks` long.
    /// A piano roll part's clip holds the whole part (see [`Studio::parts`]).
    fn fit_clips(&mut self, key: &str, ticks: i64) -> Res<()> {
        let owned: Vec<(ClipId, i64)> = self.part_clips().into_iter().map(|(c, p)| (c, p.len)).collect();
        for clip in self.clips() {
            let len = owned.iter().find(|(c, _)| *c == clip).map_or(ticks, |(_, l)| ticks.max(*l));
            let end = self.samples_at(len);
            self.merged(key, "edit.trim_clip", &json!({"clip": clip.0, "end": end}))?;
        }
        Ok(())
    }

    /// The piano roll parts' clips and parts.
    pub(crate) fn part_clips(&self) -> Vec<(ClipId, crate::model::settings::Part)> {
        self.roll_tracks().into_iter().filter_map(|i| self.parts.get(&i.track).map(|p| (i.clip, *p))).collect()
    }

    /// The piano roll parts' windows as the player plays them: on the free clock while longer
    /// than the arrangement (see `soundcraft_mix::FreeRun::set_part`).
    pub fn part_windows(&self) -> Vec<(TrackId, soundcraft_mix::PartWindow)> {
        let total = self.total_ticks();
        let have: Vec<TrackId> = self.roll_tracks().into_iter().map(|i| i.track).collect();
        let mut out: Vec<(TrackId, soundcraft_mix::PartWindow)> = self
            .parts
            .iter()
            .filter(|(t, _)| have.contains(t))
            .map(|(t, p)| (*t, soundcraft_mix::PartWindow { from: p.from, len: p.window.max(1), anchor: p.anchor, free: p.window > total }))
            .collect();
        out.sort_by_key(|(t, _)| t.0);
        out
    }

    /// The piano roll parts, as the settings say (see [`Studio::parts`]).
    pub fn set_parts(&mut self, parts: HashMap<TrackId, crate::model::settings::Part>) {
        self.parts = parts;
    }

    /// Within gesture `key`: piano roll track `t`'s part `part` (none: it has none), its clip as
    /// long as the part (at least the arrangement).
    pub(crate) fn hold_part(&mut self, key: &str, t: TrackId, part: Option<crate::model::settings::Part>) -> Res<()> {
        match part {
            Some(p) => self.parts.insert(t, p),
            None => self.parts.remove(&t),
        };
        let total = self.total_ticks();
        self.fit_clips(key, total)
    }

    /// A clip's notes, every layer: (start, length, pitch), ticks from its start.
    pub(crate) fn part_notes(&self, clip: ClipId) -> Vec<(i64, i64, u8)> {
        self.raw(clip).into_iter().map(|r| (r.key.start, r.key.length, r.key.pitch)).collect()
    }

    /// Makes the arrangement `bars` long. Shortening drops notes and hits that start after the new
    /// end and shortens notes that reach past it.
    pub fn set_bars(&mut self, key: &str, bars: i64) -> Res<()> {
        let audio = self.audio_layouts();
        self.set_bars_of_clips(key, bars)?;
        self.lay_out_all(key, &audio)
    }

    fn set_bars_of_clips(&mut self, key: &str, bars: i64) -> Res<()> {
        let bars = bars.clamp(1, 999);
        let end = bars * self.ticks_per_bar();
        if bars < self.bars() {
            let owned: Vec<ClipId> = self.part_clips().into_iter().map(|(c, _)| c).collect();
            for clip in self.instruments().iter().chain(self.roll_tracks().iter()).map(|i| i.clip).filter(|c| !owned.contains(c)) {
                for layer in [Layer::Hand, Layer::Rendered] {
                    let notes = self.layer(clip, layer);
                    let gone: Vec<NoteKey> = notes.iter().copied().filter(|n| n.start >= end).collect();
                    self.delete_in(key, clip, &gone, layer)?;
                    let cut: Vec<(NoteKey, NoteKey)> =
                        notes.iter().filter(|n| n.start < end && n.end() > end).map(|n| (*n, NoteKey { length: end - n.start, ..*n })).collect();
                    self.edit_in(key, clip, &cut, layer)?;
                }
            }
            for clip in self.drum_tracks().iter().map(|d| d.clip) {
                let hits: Vec<NoteKey> = self.layer(clip, Layer::Hand).into_iter().filter(|k| k.start >= end).collect();
                self.delete_in(key, clip, &hits, Layer::Hand)?;
            }
            // Automation points past the new end go too (the last one inside holds).
            let from = self.samples_at(end) + 1;
            for t in self.tracks() {
                for param in self.automated(t) {
                    if self.lane_points(t, &param).iter().any(|p| p.at >= from) {
                        let p = json!({"track": t.0, "param": lane_id(&param), "start": from, "end": i64::MAX / 2});
                        self.merged(key, "automation.clear", &p)?;
                    }
                }
            }
        }
        self.fit_clips(key, end)
    }

    /// "+" on the bars: one bar more, a copy of the last. Every hand-drawn note and drum hit that
    /// starts in the last bar is copied a bar later (with its velocity and variation; a copy
    /// reaching past the new end is cut there), and so is every automation point in it. The
    /// rendered notes are left to the canvas (its shapes are copied by the app, which renders them
    /// again). Returns the start of the copied bar (ticks).
    pub fn duplicate_last_bar(&mut self, key: &str) -> Res<i64> {
        let bar = self.ticks_per_bar();
        let end = self.total_ticks();
        let from = end - bar;
        let new_end = end + bar;
        let audio = self.audio_layouts();
        self.fit_clips(key, new_end)?;
        // Loops go on into the new bar; one-shots stay where they are (not copied).
        self.lay_out_all(key, &audio)?;
        self.copy_hand_notes(key, from, end, bar, new_end)?;
        let (a, b) = (self.samples_at(from), self.samples_at(end));
        for t in self.tracks() {
            for param in self.automated(t) {
                let points: Vec<LanePoint> = self.lane_points(t, &param).into_iter().filter(|p| p.at >= a && p.at < b).collect();
                for p in points {
                    let at = self.samples_at(p.ticks + bar);
                    self.write_point_of(key, t, &param, at, p.value, None)?;
                }
            }
        }
        Ok(end)
    }

    /// Copies every hand-drawn note and drum hit of every clip that starts in `from..to` (ticks)
    /// `by` later, all of it (velocity, channel, a hit's variation); a copy reaching past `end`
    /// is cut there.
    fn copy_hand_notes(&mut self, key: &str, from: i64, to: i64, by: i64, end: i64) -> Res<()> {
        // A piano roll part plays its own window: its notes are not copied.
        let owned: Vec<ClipId> = self.part_clips().into_iter().map(|(c, _)| c).collect();
        for clip in self.clips().into_iter().filter(|c| !owned.contains(c)) {
            let Some(ClipContent::Midi { sequence }) = self.engine.session().find_clip(clip).map(|(_, c)| &c.content) else { continue };
            let copies: Vec<(u8, u8, u8, u8, i64, i64)> = sequence
                .notes
                .iter()
                .filter(|n| Layer::of(n.channel) == Layer::Hand && n.start >= from && n.start < to)
                .map(|n| (n.pitch, n.velocity, n.release_velocity, n.channel, n.start, n.length))
                .collect();
            for (pitch, velocity, release, channel, start, length) in copies {
                let start = start + by;
                let p = json!({
                    "clip": clip.0, "pitch": pitch, "start_ticks": start, "length_ticks": length.min(end - start).max(1),
                    "velocity": velocity, "channel": channel, "release_velocity": release,
                });
                self.merged(key, "midi.note_add", &p)?;
            }
        }
        Ok(())
    }

    /// "×2" on the bars (see [`Studio::tile`]). Returns the old end (ticks).
    #[cfg(test)]
    pub fn double(&mut self, key: &str) -> Res<i64> {
        let end = self.total_ticks();
        self.tile(key, 2 * end)
    }

    /// The arrangement `new_end` ticks long (whole bars, longer than now), the old one played
    /// over and over into it, so it plays as the old arrangement round and round: every
    /// hand-drawn note and drum hit (with its velocity and variation; the last copy cut at the
    /// new end) and every automation lane (see [`Studio::tile_lanes`]); audio loops run on into
    /// the new bars, one-shots stay where they are; a piano roll part plays its own window (not
    /// copied). The rendered and generated notes are left to the app (it copies the canvas
    /// shapes and renders them again). Returns the old end (ticks).
    pub fn tile(&mut self, key: &str, new_end: i64) -> Res<i64> {
        let end = self.total_ticks();
        let audio = self.audio_layouts();
        self.fit_clips(key, new_end)?;
        self.lay_out_all(key, &audio)?;
        let mut at = end;
        while at < new_end {
            self.copy_hand_notes(key, 0, end.min(new_end - at), at, new_end)?;
            at += end;
        }
        self.tile_lanes(key, end, new_end)?;
        Ok(end)
    }

    /// Every automation lane played over and over from `end` to `new_end` (ticks): its points up
    /// to `end` copied every `end` on, those reaching the new end left out. The wraps are kept as
    /// they sounded: where the value just before the end is not the value at the start, a point
    /// just before each seam holds it and one on the seam starts the copy (a lane holds its first
    /// value before its first point and ramps between points).
    fn tile_lanes(&mut self, key: &str, end: i64, new_end: i64) -> Res<()> {
        let (l, last) = (self.samples_at(end), self.samples_at(new_end));
        for t in self.tracks() {
            for param in self.automated(t) {
                let mut pts: Vec<(i64, f32)> = self.lane_points(t, &param).into_iter().filter(|p| p.at <= l).map(|p| (p.at, p.value)).collect();
                let Some(&(first_at, head)) = pts.first() else { continue };
                let before = lane_value(&pts, l - 1);
                let at_end = pts.len() > 1 && pts.last().is_some_and(|p| p.0 == l);
                if at_end {
                    // The copy of the start (or the point below) takes its place.
                    self.delete_points_of(key, t, &param, &[l])?;
                    pts.pop();
                }
                let seam = (before - head).abs() > 1e-6;
                if (seam || at_end) && pts.last().is_some_and(|p| p.0 < l - 1) {
                    self.write_point_of(key, t, &param, l - 1, before, None)?;
                    pts.push((l - 1, before));
                }
                let mut by = l;
                while by < last {
                    if seam && first_at > 0 {
                        self.write_point_of(key, t, &param, by, head, None)?;
                    }
                    for &(at, value) in pts.iter().filter(|p| p.0 + by < last) {
                        self.write_point_of(key, t, &param, at + by, value, None)?;
                    }
                    by += l;
                }
            }
        }
        Ok(())
    }

    /// Tempo at the start; the clips are kept the same number of bars long, and automation
    /// points (kept in samples by the engine) stay on their beats.
    pub fn set_tempo(&mut self, key: &str, bpm: f64) -> Res<()> {
        let audio = self.audio_layouts();
        self.set_tempo_of_clips(key, bpm)?;
        // Loops fit the new tempo; one-shots keep their speed and their bar.
        self.lay_out_all(key, &audio)
    }

    fn set_tempo_of_clips(&mut self, key: &str, bpm: f64) -> Res<()> {
        let ticks = self.total_ticks();
        let lanes: Vec<(TrackId, String, Vec<LanePoint>)> = self
            .tracks()
            .into_iter()
            .flat_map(|t| self.automated(t).into_iter().map(move |p| (t, p)))
            .map(|(t, p)| {
                let pts = self.lane_points(t, &p);
                (t, p, pts)
            })
            .collect();
        self.merged(key, "event.tempo", &json!({"bpm": bpm, "at": 0}))?;
        for (t, param, pts) in lanes {
            self.clear_lane_of(key, t, &param)?;
            for p in pts {
                let at = self.samples_at(p.ticks);
                self.merged(key, "automation.set_point", &json!({"track": t.0, "param": lane_id(&param), "at": at, "value": p.value}))?;
            }
        }
        self.fit_clips(key, ticks)
    }

    /// Time signature; the arrangement keeps its number of bars.
    pub fn set_meter(&mut self, key: &str, num: u32, den: u32) -> Res<()> {
        let bars = self.bars();
        let audio = self.audio_layouts();
        self.merged(key, "event.meter", &json!({"numerator": num, "denominator": den, "at": 0}))?;
        let ticks = bars * self.ticks_per_bar();
        self.fit_clips(key, ticks)?;
        self.lay_out_all(key, &audio)
    }

    pub fn set_key(&mut self, key: &str, root: u8, mode: &str) -> Res<()> {
        self.merged(key, "event.add_key_change", &json!({"key": scales::key_text(root, mode), "at": 0})).map(drop)
    }

    // ---- sound ----------------------------------------------------------------------------------

    pub fn set_param(&mut self, key: &str, id: &str, value: f32) -> Res<()> {
        self.merged(key, "mix.instrument_param", &json!({"track": self.synth.0, "param": id, "value": value})).map(drop)
    }

    /// A parameter of the instrument on track `t` (any track's: a bound control's write, see
    /// `app::bind`).
    pub fn set_param_of(&mut self, key: &str, t: TrackId, id: &str, value: f32) -> Res<()> {
        self.merged(key, "mix.instrument_param", &json!({"track": t.0, "param": id, "value": value})).map(drop)
    }

    /// A parameter of the drum track's (built-in) instrument, such as its `kit`.
    pub fn set_drum_param(&mut self, key: &str, id: &str, value: f32) -> Res<()> {
        self.set_drum_param_of(key, self.drums, id, value)
    }

    /// [`Studio::set_drum_param`] of drum track `t` (nothing when it is so already).
    pub fn set_drum_param_of(&mut self, key: &str, t: TrackId, id: &str, value: f32) -> Res<()> {
        if self.param_of(t, id) == Some(value) {
            return Ok(());
        }
        self.merged(key, "mix.instrument_param", &json!({"track": t.0, "param": id, "value": value})).map(drop)
    }

    /// The engine's own instruments.
    pub fn builtin_instruments(&mut self) -> Vec<Plugin> {
        builtin_instruments(&mut self.engine)
    }

    pub fn set_mute(&mut self, key: &str, track: TrackId, on: bool) -> Res<()> {
        self.merged(key, "mix.mute", &json!({"tracks": [track.0], "value": on})).map(drop)
    }

    pub fn set_synth_instrument(&mut self, key: &str, plugin: &str) -> Res<()> {
        self.put_instrument(key, self.synth, plugin, None)
    }

    /// A new tg-noise's own settings: its seed (the track, so each track's noise is its own and
    /// a bounce repeats), and its pump's key: the main drum track's bass drum (none on the main
    /// drum track itself).
    fn noise_defaults(&self, t: TrackId) -> serde_json::Map<String, Value> {
        let mut m = serde_json::Map::new();
        m.insert("seed".into(), json!((t.0 % 65_536) as f32));
        let d = self.base_drums;
        if d != t && self.engine.session().track(d).is_some() {
            m.insert("source".into(), json!(d.0 as f32));
            m.insert("note".into(), json!(f32::from(self.drum_map_of(d).note(0))));
        }
        m
    }

    /// Track `t` plays instrument `plugin`: as `back` kept it (a built-in's parameters, a
    /// plug-in's state), or from its defaults (see `app::inst_switch`).
    pub fn put_instrument(&mut self, key: &str, t: TrackId, plugin: &str, back: Option<&soundcraft_engine::model::Insert>) -> Res<()> {
        let back = back.filter(|b| b.plugin == plugin);
        let mut p = json!({"track": t.0, "plugin": plugin});
        // A built-in's parameters (those it still has); a plug-in keeps its own in its state.
        if let (Some(b), Some(info)) = (back, soundcraft_dsp::plugin_info(plugin)) {
            let params: serde_json::Map<String, Value> =
                b.params.iter().filter(|(k, v)| info.param(k).is_some() && v.is_finite()).map(|(k, v)| (k.clone(), json!(v))).collect();
            if !params.is_empty() {
                p["params"] = Value::Object(params);
            }
        }
        if back.is_none() && plugin == soundcraft_dsp::plugins::noise::NOISE_ID {
            p["params"] = Value::Object(self.noise_defaults(t));
        }
        self.merged(key, "mix.instrument", &p)?;
        if let Some(state) = back.and_then(|b| b.state.clone()) {
            self.merged(key, "mix.insert_state", &json!({"track": t.0, "slot": "instrument", "state": state}))?;
        }
        Ok(())
    }

    /// Switches the drum instrument and moves the hits onto its map's notes.
    pub fn set_drum_instrument(&mut self, key: &str, plugin: &str) -> Res<()> {
        let from = self.drum_map();
        self.merged(key, "mix.instrument", &json!({"track": self.drums.0, "plugin": plugin}))?;
        let moves = drums::remap(from, self.drum_map());
        // Hand-placed hits and a pattern's alike.
        let mut r = Ok(());
        for layer in [Layer::Hand, Layer::Generated] {
            let pairs: Vec<(NoteKey, NoteKey)> = self
                .raw(self.drum_clip)
                .into_iter()
                .filter(|r| r.layer == layer)
                .filter_map(|r| moves.iter().find(|(a, _)| *a == r.key.pitch).map(|(_, b)| (r.key, NoteKey { pitch: *b, ..r.key })))
                .collect();
            r = r.and_then(|()| self.edit_in(key, self.drum_clip, &pairs, layer));
        }
        // tg-ducks listening to a row stay on it.
        r = r.and_then(|()| self.follow_duck_rows(key, self.drums, &moves));
        self.apply_row_mutes();
        r
    }

    pub fn undo(&mut self) -> Res<()> {
        self.engine.end_merge();
        if !self.engine.can_undo() {
            return Ok(());
        }
        let r = run(&mut self.engine, "edit.undo", &json!({})).map(drop);
        // It may have switched the drum instrument back or forth, or taken an instrument away.
        self.after_history();
        r
    }

    pub fn redo(&mut self) -> Res<()> {
        self.engine.end_merge();
        if !self.engine.can_redo() {
            return Ok(());
        }
        let r = run(&mut self.engine, "edit.redo", &json!({})).map(drop);
        // It may have switched the drum instrument back or forth, or brought an instrument back.
        self.after_history();
        r
    }

    /// After the document went back or forth in its history (an undo, a redo, a step read back
    /// from disk): the drum rows' mutes and the active instrument follow it.
    pub fn after_history(&mut self) {
        self.apply_row_mutes();
        self.refresh_active();
    }

    // ---- automation -------------------------------------------------------------------------

    /// The track the lane edits: [`Studio::lane_track`] while it is there, else the synth.
    pub fn lane_owner(&self) -> TrackId {
        self.lane_track.filter(|t| self.engine.session().track(*t).is_some()).unwrap_or(self.synth)
    }

    /// The points of the lane on parameter `param` of `track` (an instrument parameter, or a
    /// drum track's `variance:intensity` / `variance:predict`), in time order.
    pub fn lane_points(&self, track: TrackId, param: &str) -> Vec<LanePoint> {
        let Some(tr) = self.engine.session().track(track) else { return Vec::new() };
        let Some(lane) = tr.lane(&auto_param(param)) else { return Vec::new() };
        lane.points.iter().map(|p| LanePoint { at: p.at, ticks: self.ticks_at(p.at), value: p.value }).collect()
    }

    /// The parameters of `track` that have automation (a lane with points): instrument ones by
    /// id, variance ones as `variance:<id>`.
    pub fn automated(&self, track: TrackId) -> Vec<String> {
        let Some(tr) = self.engine.session().track(track) else { return Vec::new() };
        let mut out: Vec<String> = tr
            .automation
            .iter()
            .filter(|l| !l.points.is_empty())
            .filter_map(|l| {
                soundcraft_mix::instrument_lane_param(&l.param)
                    .map(str::to_string)
                    .or_else(|| soundcraft_mix::variance_lane_param(&l.param).map(|p| format!("{VARIANCE_LANE}{p}")))
            })
            .collect();
        out.dedup();
        out
    }

    /// What instrument parameter `param` of `track` sounds like at `at` (samples): its lane's
    /// value there, else the stored value, else the descriptor's default.
    pub fn sounding(&self, track: TrackId, param: &str, at: i64) -> Option<f32> {
        let tr = self.engine.session().track(track)?;
        if let Some(p) = param.strip_prefix(VARIANCE_LANE) {
            return soundcraft_mix::variance_lane(tr, p).map(|l| l.value_at(at, 0.0));
        }
        soundcraft_mix::instrument_value(tr, param, at).or_else(|| self.param_of(track, param))
    }

    /// Moves points: each `(old, new)` pair; `new.ticks` is where it goes. Removed first, then
    /// written, so points shifted onto each other's old places stay.
    /// Returns where they are now (samples), in order.
    pub fn move_points(&mut self, key: &str, param: &str, changes: &[(LanePoint, LanePoint)]) -> Res<Vec<i64>> {
        let t = self.lane_owner();
        let ats: Vec<i64> = changes.iter().map(|(o, _)| o.at).collect();
        self.delete_points_of(key, t, param, &ats)?;
        let mut out = Vec::with_capacity(changes.len());
        for (o, n) in changes {
            let at = if n.ticks == o.ticks { o.at } else { self.samples_at(n.ticks) };
            self.write_point_of(key, t, param, at, n.value, None)?;
            out.push(at);
        }
        Ok(out)
    }

    /// Adds (or replaces) the point at `ticks`; returns its position in samples.
    pub fn add_point(&mut self, key: &str, param: &str, ticks: i64, value: f32) -> Res<i64> {
        let at = self.samples_at(ticks);
        self.write_point_of(key, self.lane_owner(), param, at, value, None)?;
        Ok(at)
    }

    /// Writes a point at `at` samples (a knob turned on an automated parameter). With `from` (the
    /// previous point of the same pass, while playing), the points between are replaced.
    pub fn write_point(&mut self, key: &str, param: &str, at: i64, value: f32, from: Option<i64>) -> Res<f32> {
        self.write_point_of(key, self.lane_owner(), param, at, value, from)
    }

    pub(crate) fn write_point_of(&mut self, key: &str, t: TrackId, param: &str, at: i64, value: f32, from: Option<i64>) -> Res<f32> {
        let mut p = json!({"track": t.0, "param": lane_id(param), "at": at.max(0), "value": value});
        if let Some(from) = from.filter(|f| *f < at) {
            p["from"] = json!(from);
        }
        let r = self.merged(key, "automation.set_point", &p)?;
        Ok(r["value"].as_f64().unwrap_or(f64::from(value)) as f32)
    }

    pub fn delete_points(&mut self, key: &str, param: &str, ats: &[i64]) -> Res<()> {
        self.delete_points_of(key, self.lane_owner(), param, ats)
    }

    fn delete_points_of(&mut self, key: &str, t: TrackId, param: &str, ats: &[i64]) -> Res<()> {
        for at in ats {
            self.merged(key, "automation.clear", &json!({"track": t.0, "param": lane_id(param), "start": at, "end": at + 1}))?;
        }
        Ok(())
    }

    /// Removes the lane owner's points on `param` from `from` to `to` ticks (both included).
    pub fn clear_span(&mut self, key: &str, param: &str, from: i64, to: i64) -> Res<()> {
        let (start, end) = (self.samples_at(from), self.samples_at(to) + 1);
        self.merged(key, "automation.clear", &json!({"track": self.lane_owner().0, "param": lane_id(param), "start": start, "end": end})).map(drop)
    }

    /// Removes every point of the lane owner's lane on `param`.
    pub fn clear_lane(&mut self, key: &str, param: &str) -> Res<()> {
        self.clear_lane_of(key, self.lane_owner(), param)
    }

    /// Removes every point of `t`'s lane the automation commands call `id` (see `auto_strip`).
    pub(crate) fn clear_lane_id(&mut self, key: &str, t: TrackId, id: &str) -> Res<()> {
        self.merged(key, "automation.clear", &json!({"track": t.0, "param": id, "start": 0, "end": i64::MAX / 2})).map(drop)
    }

    fn clear_lane_of(&mut self, key: &str, t: TrackId, param: &str) -> Res<()> {
        // An explicit range: without one the engine would clear only its edit selection.
        self.merged(key, "automation.clear", &json!({"track": t.0, "param": lane_id(param), "start": 0, "end": i64::MAX / 2})).map(drop)
    }

    // ---- plugins ----------------------------------------------------------------------------

    /// Hosted instrument plugins (VST3, CLAP and Audio Units), by name.
    pub fn hosted_instruments(&mut self) -> Vec<Plugin> {
        self.hosted_plugins(true)
    }

    /// The scanned third-party plugins (VST3, CLAP, Audio Units) that are instruments, or effects.
    pub fn hosted_plugins(&mut self, instruments: bool) -> Vec<Plugin> {
        let mut out = Vec::new();
        // The look-only instance scans nobody's plugins.
        if crate::isolation::on() {
            return out;
        }
        for cmd in ["engine.vst3_plugins", "engine.clap_plugins", "engine.au_plugins"] {
            let Ok(list) = run(&mut self.engine, cmd, &json!({})) else { continue };
            for p in list.as_array().into_iter().flatten() {
                if p["is_instrument"].as_bool() == Some(instruments)
                    && let (Some(id), Some(name)) = (p["id"].as_str(), p["name"].as_str())
                {
                    out.push(Plugin { id: id.to_string(), name: name.to_string() });
                }
            }
        }
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
        out.dedup_by(|a, b| a.id == b.id);
        // The same plugin in two formats: say which is which.
        let names: Vec<String> = out.iter().map(|p| p.name.clone()).collect();
        for p in &mut out {
            if names.iter().filter(|n| **n == p.name).count() > 1
                && let Some((format, _)) = p.id.split_once(':')
            {
                p.name = format!("{} · {format}", p.name);
            }
        }
        out
    }

    /// The id of an installed Surge XT VST3 instrument, from the engine's VST3 scan.
    pub fn find_surge_vst3(&mut self) -> Option<String> {
        if crate::isolation::on() {
            return None;
        }
        let list = run(&mut self.engine, "engine.vst3_plugins", &json!({})).ok()?;
        list.as_array()?
            .iter()
            .find(|p| p["name"].as_str() == Some("Surge XT") && p["is_instrument"].as_bool() == Some(true))
            .and_then(|p| p["id"].as_str().map(str::to_string))
    }

    /// Stores plugin states read from the player on the track (`mix.insert_state`), so the
    /// session, a save or a bounce keeps what was changed in the plugin's own window.
    pub fn store_plugin_states(&mut self, states: soundcraft_playback::PluginStates) -> Res<()> {
        for (t, slot, data) in states {
            let slot = if slot == soundcraft_mix::INSTRUMENT_SLOT { json!("instrument") } else { json!(slot) };
            run(&mut self.engine, "mix.insert_state", &json!({"track": t.0, "slot": slot, "state": b64::encode(&data)}))?;
        }
        Ok(())
    }

    // ---- files ------------------------------------------------------------------------------------

    /// Writes the session to `path` without changing the open document or its history.
    pub fn save(&mut self, path: &std::path::Path) -> Res<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        if let Some(dir) = path.parent() {
            self.mark_copies_saved(&dir.join(crate::audio_files::FOLDER));
        }
        let path = path.to_str().ok_or("the project path is not Unicode")?;
        run(&mut self.engine, "session.save_copy", &json!({"path": path, "replace": true})).map(drop)
    }

    /// Files copied into the project's audio folder `dir` (see `crate::audio_files`) are saved
    /// as they are: their sources are marked as on disk, so a save names them rather than
    /// writing their audio again beside them.
    fn mark_copies_saved(&mut self, dir: &std::path::Path) {
        let s = self.engine.session();
        let copied = |src: &soundcraft_engine::model::Source| {
            let p = std::path::Path::new(&src.path);
            src.unsaved && p.is_absolute() && p.starts_with(dir) && p.is_file() && s.pool.get(src.id).is_some()
        };
        let ids: Vec<_> = s.sources.iter().filter(|src| copied(src)).map(|src| src.id).collect();
        if ids.is_empty() {
            return;
        }
        for src in self.engine.session_mut().sources.iter_mut().filter(|src| ids.contains(&src.id)) {
            src.unsaved = false;
        }
    }

    /// Values a hosted plugin's own window gave parameters the project stores (see
    /// `app::control_panel`): stored with its state, which is no undo step either.
    pub fn follow_params(&mut self, track: TrackId, slot: usize, values: &[(String, f32)]) {
        if values.is_empty() {
            return;
        }
        let Some(t) = self.engine.session_mut().track_mut(track) else { return };
        let ins = if slot == soundcraft_mix::INSTRUMENT_SLOT { t.instrument.as_mut() } else { t.mixer.inserts.get_mut(slot).and_then(Option::as_mut) };
        if let Some(ins) = ins {
            for (id, v) in values {
                if let Some(p) = ins.params.get_mut(id) {
                    *p = *v;
                }
            }
        }
    }

    /// What a bounce to `path` plays, as `file.bounce_mix` parameters, and the session to bounce
    /// when it is not the open one (muted drum rows are left out of a copy, stopped tracks are
    /// muted in it).
    fn bounce_params(&self, path: &str) -> (Value, Option<soundcraft_engine::model::Session>) {
        let (start, end) = self.loop_range();
        // The shuffle plays in the bounce as it does live (the engine's `swing`, tangents fork).
        let tracks: serde_json::Map<String, Value> = self.track_swing.iter().map(|(t, a)| (t.0.to_string(), json!(f64::from(*a)))).collect();
        // So does the time stretch of one-shots (`soundcraft_mix::Grains`).
        let grains: serde_json::Map<String, Value> =
            self.stretched_one_shots().iter().map(|(t, g)| (t.0.to_string(), json!([g.stretch, g.grain]))).collect();
        // And loops longer than the arrangement play their first pass, bar-locked.
        let cut_seams: Vec<u64> = self.cuts_told.iter().map(|t| t.0).collect();
        let locked: serde_json::Map<String, Value> = self.locked_loops().iter().map(|(t, a)| (t.0.to_string(), json!(a))).collect();
        // And piano roll parts play their window.
        let parts: serde_json::Map<String, Value> =
            self.part_windows().into_iter().map(|(t, w)| (t.0.to_string(), json!([w.from, w.len, w.anchor, w.free]))).collect();
        // And tracks whose own sound is off are silent (they only go to MIDI out).
        let silent: Vec<u64> = self.silent.iter().filter(|t| self.engine.session().track(**t).is_some()).map(|t| t.0).collect();
        // And the chord field's chord, as chosen now.
        let pitch_maps: serde_json::Map<String, Value> = self
            .chord_maps
            .iter()
            .filter(|(t, m)| !m.is_identity() && self.engine.session().track(*t).is_some())
            .map(|(t, m)| (t.0.to_string(), json!(m.maps.weak.iter().chain(&m.maps.strong).collect::<Vec<_>>())))
            .collect();
        // And the notes it moves or not by itself, at its depth.
        let pitch_notes: serde_json::Map<String, Value> = self
            .chord_maps
            .iter()
            .filter(|(t, _)| self.engine.session().track(*t).is_some())
            .filter_map(|(t, m)| Some((t, m.notes.as_ref()?)))
            .map(|(t, n)| {
                let flat = |m: &soundcraft_mix::PitchMap| m.weak.iter().chain(&m.strong).copied().collect::<Vec<u8>>();
                let notes: Vec<Value> = n.notes().iter().map(|n| json!([n.start, n.pitch, n.was, n.to, n.limit])).collect();
                (t.0.to_string(), json!({"base": flat(n.base()), "limits": flat(n.limits()), "notes": notes, "own": n.own_depth().map(|d| json!([d.percent, d.dim]))}))
            })
            .collect();
        // And code patterns longer than the arrangement go on pass after pass.
        let pass = self.total_ticks();
        let evolve: serde_json::Map<String, Value> = self
            .pattern_passes
            .iter()
            .filter(|(t, n)| *n > 1 && self.engine.session().track(*t).is_some())
            .map(|(t, n)| (t.0.to_string(), json!([n, pass])))
            .collect();
        let p = json!({"path": path, "start": start, "end": end, "swing": f64::from(self.swing()), "swing_tracks": tracks, "grains": grains, "cut_seams": cut_seams, "locked": locked, "silent": silent, "pitch_maps": pitch_maps, "pitch_notes": pitch_notes, "pitch_depth": [self.chord_depth.percent, self.chord_depth.dim], "evolve": evolve, "parts": parts});
        let muted: Vec<(ClipId, u128)> =
            self.drum_tracks().iter().map(|d| (d.clip, self.muted_pitches_of(d.track) & !self.driven_mutes(d.track))).filter(|(_, m)| *m != 0).collect();
        if muted.is_empty() && self.stopped.is_empty() {
            return (p, None);
        }
        let mut session = self.engine.session().clone();
        // Stopped tracks are silent, as they are heard (see `track_stops`).
        for t in &self.stopped {
            if let Some(track) = session.track_mut(*t) {
                track.mixer.mute = true;
            }
        }
        for (clip, muted) in muted {
            if let Some(ClipContent::Midi { sequence }) = session.find_clip_mut(clip).map(|c| &mut c.content) {
                sequence.notes.retain(|n| !NoteMutes::muted(muted, n.pitch));
            }
        }
        (p, Some(session))
    }

    /// tg-piano's samples and tg-mid's bank, read (and waited for) before a bounce plays a
    /// track that has them.
    fn ready_samples(&self) {
        let uses = |id: &str| self.engine.session().tracks.iter().any(|t| t.instrument.as_ref().is_some_and(|i| i.plugin == id));
        if uses(soundcraft_dsp::plugins::piano::PIANO_ID) {
            crate::piano_samples::ensure(true);
        }
        if uses(soundcraft_dsp::plugins::mid::MID_ID) {
            crate::gm_bank::ensure(true);
        }
    }

    /// Renders the arrangement offline through the engine to `path`; returns the peak in dBFS.
    /// Muted drum rows stay silent: their hits are left out of a copy of the session, which is
    /// bounced instead (the open document and its history stay as they are).
    pub fn bounce(&mut self, path: &std::path::Path) -> Res<f64> {
        let path = path.to_str().ok_or("the bounce path is not Unicode")?;
        // Loops keeping their pitch play their stretched copies: all made first; tg-piano's
        // samples are read.
        self.settle_stretches();
        self.ready_samples();
        let (p, session) = self.bounce_params(path);
        let v = match session {
            None => run(&mut self.engine, "file.bounce_mix", &p)?,
            Some(session) => {
                let mut e = Engine::new(session);
                e.stretches = self.engine.stretches.clone();
                e.variance = self.engine.variance.clone();
                e.modulation = self.engine.modulation.clone();
                e.warps = self.engine.warps.clone();
                run(&mut e, "file.bounce_mix", &p)?
            }
        };
        Ok(v["peak_db"].as_f64().unwrap_or(f64::NEG_INFINITY))
    }

    /// The export to `path`, not rendered yet (it renders on any thread, a block at a time):
    /// the arrangement `passes` times as playback loops it, everything live playing applies, the
    /// one-shots in `free` keeping on across the wraps (track, repeats at its end), then a tail
    /// of at most `tail_secs` until silence. A 24-bit WAV at the session rate.
    pub fn export_job(
        &mut self,
        path: &std::path::Path,
        passes: u32,
        tail_secs: f64,
        free: &[(TrackId, bool)],
    ) -> Res<soundcraft_engine::io::Bounce> {
        let path = path.to_str().ok_or("the mixdown path is not Unicode")?;
        self.settle_stretches();
        self.ready_samples();
        let (mut p, session) = self.bounce_params(path);
        let free: serde_json::Map<String, Value> = free.iter().map(|(t, r)| (t.0.to_string(), json!(r))).collect();
        if let Some(o) = p.as_object_mut() {
            o.insert("passes".into(), json!(passes.max(1)));
            o.insert("tail".into(), json!(tail_secs));
            o.insert("free".into(), Value::Object(free));
            o.insert("format".into(), json!("wav"));
            o.insert("bit_depth".into(), json!("24"));
        }
        let job = match session {
            None => soundcraft_engine::cmd::bounce_job(&self.engine, &p),
            Some(session) => {
                let mut e = Engine::new(session);
                e.stretches = self.engine.stretches.clone();
                e.variance = self.engine.variance.clone();
                e.modulation = self.engine.modulation.clone();
                e.warps = self.engine.warps.clone();
                soundcraft_engine::cmd::bounce_job(&e, &p)
            }
        };
        job.map_err(|e| e.to_string())
    }
}

/// `a` without the notes of `b` (each note of `b` takes away one equal note of `a`).
fn multiset_minus(a: &[NoteKey], b: &[NoteKey]) -> Vec<NoteKey> {
    let mut pool: HashMap<NoteKey, usize> = HashMap::new();
    for k in b {
        *pool.entry(*k).or_default() += 1;
    }
    a.iter()
        .filter(|n| match pool.get_mut(*n) {
            Some(c) if *c > 0 => {
                *c -= 1;
                false
            }
            _ => true,
        })
        .copied()
        .collect()
}

/// How the lane names a drum track's variance parameters: `variance:intensity`,
/// `variance:predict` (the automation commands' name too).
pub const VARIANCE_LANE: &str = "variance:";

/// A lane's value at `at` (samples) from its points `(at, value)` in time order: the first value
/// before the first point, the last after the last, a straight ramp between.
fn lane_value(points: &[(i64, f32)], at: i64) -> f32 {
    let i = points.partition_point(|p| p.0 <= at);
    match (i.checked_sub(1).and_then(|j| points.get(j)), points.get(i)) {
        (Some(a), Some(b)) if b.0 > a.0 => a.1 + (b.1 - a.1) * ((at - a.0) as f64 / (b.0 - a.0) as f64) as f32,
        (Some(a), _) => a.1,
        (None, Some(b)) => b.1,
        (None, None) => 0.0,
    }
}

/// The automation commands' name for the lane on parameter `param` (see [`Studio::lane_points`]).
fn lane_id(param: &str) -> String {
    if param.starts_with(VARIANCE_LANE) { param.to_string() } else { format!("instrument:{param}") }
}

/// The session's lane parameter for `param` (see [`Studio::lane_points`]).
fn auto_param(param: &str) -> soundcraft_engine::model::AutoParam {
    match param.strip_prefix(VARIANCE_LANE) {
        Some(p) => soundcraft_mix::variance_param(p),
        None => soundcraft_mix::instrument_param(param),
    }
}

fn log_note(e: &str) {
    crate::applog::line(e);
}

#[cfg(test)]
mod tests {
    use super::{Studio, VELOCITY};
    use crate::model::drums::{DRUM_SYNTH_MAP, GM_MAP};
    use crate::model::notes::NoteKey;

    const Q: i64 = 960;

    #[test]
    fn a_new_project_starts_with_the_owners_sound_and_the_brick_at_the_pad_spot() {
        use crate::model::mix::Channel;
        use super::{NEW_BRICK, NEW_SYNTH_SOUND};
        let s = Studio::new_project().unwrap();
        for (id, v) in NEW_SYNTH_SOUND {
            assert_eq!(s.param(id), Some(v), "{id}");
        }
        // Parameters not in the table keep tg-synth's own defaults.
        assert_eq!(s.param("amp_decay"), Some(200.0));
        assert_eq!(s.param("level"), Some(-6.0));
        assert_eq!(s.fx_param(Channel::Main, 0, "character"), Some(NEW_BRICK.0));
        assert_eq!(s.fx_param(Channel::Main, 0, "amount"), Some(0.25));
        assert_eq!(NEW_BRICK.0, 0.5);
    }

    #[test]
    fn a_new_project_is_one_bar_of_kicks_at_120_in_4_4() {
        let s = Studio::new().unwrap();
        assert_eq!(s.bars(), 1);
        assert_eq!(s.meter(), (4, 4));
        assert!((s.bpm() - 120.0).abs() < 1e-9);
        assert!(s.notes().is_empty());
        let hits = s.drum_hits();
        assert_eq!(hits, vec![(0, 0), (0, Q), (0, 2 * Q), (0, 3 * Q)]);
        assert_eq!(s.key(), (0, "minor".to_string()));
        assert!(!s.engine.can_undo(), "setup is not undoable");
        assert_eq!(s.loop_range().1, 96_000, "one bar at 120 bpm and 48 kHz");
    }

    #[test]
    fn bars_tempo_and_meter_keep_the_clips_in_step() {
        let mut s = Studio::new().unwrap();
        s.action("bar", |s, k| s.set_bars(k, 3)).unwrap();
        assert_eq!(s.bars(), 3);
        s.action("tempo", |s, k| s.set_tempo(k, 140.0)).unwrap();
        assert_eq!(s.bars(), 3, "a tempo change keeps the bars");
        assert!(s.loop_range().1 < 3 * 96_000);
        s.action("meter", |s, k| s.set_meter(k, 7, 8)).unwrap();
        assert_eq!(s.bars(), 3);
        assert_eq!(s.total_ticks(), 3 * 7 * Q / 2);
        s.undo().unwrap();
        assert_eq!(s.meter(), (4, 4), "one undo per action");
        s.undo().unwrap();
        assert!((s.bpm() - 120.0).abs() < 1e-9);
        assert_eq!(s.bars(), 3);
        s.undo().unwrap();
        assert_eq!(s.bars(), 1);
    }

    #[test]
    fn shortening_drops_what_lies_beyond() {
        let mut s = Studio::new().unwrap();
        s.action("bar", |s, k| s.set_bars(k, 2)).unwrap();
        let late = NoteKey { pitch: 60, start: 5 * Q, length: Q };
        let across = NoteKey { pitch: 62, start: 3 * Q, length: 2 * Q };
        s.action("add", |s, k| s.add_note(k, &late).and_then(|()| s.add_note(k, &across))).unwrap();
        s.action("hit", |s, k| s.set_drum_hit(k, 1, 6 * Q, Q / 4, true)).unwrap();
        s.action("cut", |s, k| s.set_bars(k, 1)).unwrap();
        assert_eq!(s.notes(), vec![NoteKey { length: Q, ..across }]);
        assert!(s.drum_hits().iter().all(|h| h.1 < 4 * Q));
        s.undo().unwrap();
        assert_eq!(s.notes().len(), 2, "undo brings them back");
    }

    #[test]
    fn note_changes_are_one_undo_step_each() {
        let mut s = Studio::new().unwrap();
        let a = NoteKey { pitch: 60, start: 0, length: 240 };
        let b = NoteKey { pitch: 64, start: 480, length: 240 };
        s.action("add", |s, k| s.add_note(k, &a).and_then(|()| s.add_note(k, &b))).unwrap();
        let moved = [NoteKey { pitch: 62, start: 240, ..a }, NoteKey { pitch: 66, start: 720, ..b }];
        s.action("move", |s, k| s.change_notes(k, &[a, b], &moved)).unwrap();
        assert_eq!(s.notes(), moved.to_vec());
        s.action("resize", |s, k| s.change_notes(k, &moved[..1], &[NoteKey { length: 720, ..moved[0] }])).unwrap();
        assert_eq!(s.notes()[0].length, 720);
        s.undo().unwrap();
        s.undo().unwrap();
        assert_eq!(s.notes(), vec![a, b]);
        s.undo().unwrap();
        assert!(s.notes().is_empty());
        s.redo().unwrap();
        assert_eq!(s.notes(), vec![a, b]);
    }

    #[test]
    fn drum_hits_toggle_and_follow_the_instrument_map() {
        let mut s = Studio::new().unwrap();
        // Whatever the default kit, start from the synthesised one.
        s.action("inst", |s, k| s.set_drum_instrument(k, crate::model::drums::DRUM_SYNTH)).unwrap();
        let rim = 2;
        assert!(s.action("hit", |s, k| s.set_drum_hit(k, rim, 0, 240, true)).unwrap());
        assert!(!s.action("hit", |s, k| s.set_drum_hit(k, rim, 0, 240, true)).unwrap(), "already there");
        assert!(s.drum_hits().contains(&(rim, 0)));
        assert_eq!(s.drum_map(), &DRUM_SYNTH_MAP);
        // A hosted kit: the rim moves to GM 37, the row stays.
        let Some(other) = s.hosted_instruments().into_iter().next() else { return };
        s.action("inst", |s, k| s.set_drum_instrument(k, &other.id)).unwrap();
        assert_eq!(s.drum_map(), &GM_MAP);
        assert!(s.drum_hits().contains(&(rim, 0)));
        assert!(s.drum_hit_in(rim, 0, 240).is_some_and(|k| k.pitch == 37));
        s.undo().unwrap();
        assert_eq!(s.drum_map(), &DRUM_SYNTH_MAP);
        assert!(s.drum_hits().contains(&(rim, 0)));
        let _ = VELOCITY;
    }

    #[test]
    fn key_and_params_are_undoable() {
        let mut s = Studio::new().unwrap();
        s.action("key", |s, k| s.set_key(k, 7, "dorian")).unwrap();
        assert_eq!(s.key(), (7, "dorian".to_string()));
        let before = s.param("cutoff").unwrap();
        let key = s.gesture("knob");
        for v in [500.0, 800.0, 1200.0] {
            s.set_param(&key, "cutoff", v).unwrap();
        }
        s.end_gesture();
        assert!((s.param("cutoff").unwrap() - 1200.0).abs() < 1e-3);
        s.undo().unwrap();
        assert!((s.param("cutoff").unwrap() - before).abs() < 1e-3, "a knob turn is one undo step");
        s.undo().unwrap();
        assert_eq!(s.key().0, 0);
    }

    #[test]
    fn rendered_notes_are_a_layer_of_their_own_and_survive_a_reopen() {
        use crate::model::render::Rendered;
        let mut s = Studio::new().unwrap();
        let hand = NoteKey { pitch: 60, start: 0, length: 240 };
        s.action("hand", |s, k| s.add_note(k, &hand)).unwrap();
        let i = s.action("inst", |s, k| s.add_instrument(k)).unwrap();
        assert_eq!((i, s.instruments().len()), (1, 2));
        assert_ne!(s.audition_channel(s.instruments()[0].track), s.audition_channel(s.instruments()[1].track));
        // The same note on both layers of the first instrument, one on the second.
        let notes = [Rendered { inst: 0, key: hand }, Rendered { inst: 1, key: NoteKey { pitch: 67, start: 480, length: 480 } }];
        s.action("render", |s, k| {
            s.replace_rendered(k, &notes)?;
            s.set_canvas_mark(k, 7)
        })
        .unwrap();
        assert_eq!(s.notes(), vec![hand], "the hand-drawn layer is unchanged");
        assert_eq!(s.rendered(), notes.to_vec());
        assert_eq!(s.canvas_mark(), 7);
        // Deleting the hand-drawn note leaves the rendered twin.
        s.action("del", |s, k| s.delete_notes(k, &[hand])).unwrap();
        assert!(s.notes().is_empty() && s.ghosts() == vec![hand]);
        // A re-render by difference: the unchanged note stays, the other goes.
        s.action("render", |s, k| s.replace_rendered(k, &notes[..1])).unwrap();
        assert_eq!(s.rendered(), notes[..1].to_vec());
        s.undo().unwrap();
        let dir = crate::tempdir::TempDir::new("tangents-layers");
        let path = dir.join("session.scraft");
        s.save(&path).unwrap();
        let o = Studio::open(&path).unwrap();
        assert_eq!(o.rendered(), notes.to_vec(), "the layer mark (the note channel) is saved");
        assert!(o.notes().is_empty());
        assert_eq!((o.instruments().len(), o.canvas_mark()), (2, 7));
        let _ = std::fs::remove_dir_all(dir);
        // Undoing the instrument takes it away and the first becomes active again.
        let mut u = Studio::new().unwrap();
        u.action("inst", |s, k| s.add_instrument(k)).unwrap();
        u.set_active(1);
        u.undo().unwrap();
        assert_eq!((u.instruments().len(), u.active, u.synth), (1, 0, u.instruments()[0].track));
    }

    #[test]
    fn save_and_open_round_trip() {
        let mut s = Studio::new().unwrap();
        let n = NoteKey { pitch: 67, start: 480, length: 960 };
        s.action("edit", |s, k| {
            s.add_note(k, &n)?;
            s.set_bars(k, 2)?;
            s.set_tempo(k, 128.0)?;
            s.set_meter(k, 3, 4)?;
            s.set_key(k, 2, "phrygian")?;
            s.set_param(k, "resonance", 55.0)?;
            s.set_drum_hit(k, 7, 240, 240, true).map(drop)
        })
        .unwrap();
        let dir = crate::tempdir::TempDir::new("tangents-studio");
        let path = dir.join("session.scraft");
        s.save(&path).unwrap();
        let o = Studio::open(&path).unwrap();
        assert_eq!(o.notes(), s.notes());
        assert_eq!(o.drum_hits(), s.drum_hits());
        assert_eq!((o.bars(), o.meter(), o.key()), (2, (3, 4), (2, "phrygian".to_string())));
        assert!((o.bpm() - 128.0).abs() < 1e-9);
        assert!((o.param("resonance").unwrap() - 55.0).abs() < 1e-3);
        assert!(!o.engine.can_undo());
        let _ = std::fs::remove_dir_all(dir);
    }
}
