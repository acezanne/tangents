//! The room's presets, two kinds kept strictly apart: a **sound** preset holds every setting of
//! the panel's sound side, a **look & feel** preset every setting of its look & feel side;
//! loading one never touches the other side. Neither holds the panel's place or size, the
//! sources (midi in, file, code, captures), the key, the tempo or the metre (the card's).
//!
//! - **sound**: the instrument (its plug-in id and every parameter; a hosted plug-in's state
//!   too), the effects in their order (each one's id, parameters, bypass; a hosted one's state),
//!   the click's level, the found bars' switch.
//! - **look & feel**: the floor and candles pads, the candles shown, both hatchings, both theme
//!   modes' background, gradient, second background and lines colours, the piano's lines,
//!   textures, wood and gloss, the roll mod, the note colours in the roll, the pane's eight
//!   sliders, its colour, the notes' fixed colour and colour system, the notes' travel and the
//!   extension.
//!
//! **The chooser** (see `presets_view`) names the preset the side matches now: the one last
//! chosen while it still matches, else the first that does, else "custom". So a manual change
//! shows "custom" at once, and moving it back shows the name again.
//!
//! **Factory presets** (four a kind, made of values the room has; "default" is the room as it
//! starts) are read-only: never renamed, deleted or overwritten, and their names are not taken.
//!
//! **Kept** app-wide in `room_presets.json` beside `prefs.json` in the data folder: versioned,
//! every field optional (a missing one is its default), unknown fields kept as they were. A file
//! that cannot be read is put aside (`room_presets.unreadable-<time>.json`, said so) and the
//! room carries on with the factory presets; one that cannot even be put aside is never written.
//!
//! **Loading goes the hand's way**: look & feel through the room's own fields and its prefs, as
//! its pads and sliders do; the sound through the instrument switch's own message (when the
//! instrument changes) and the studio's parameter and effect commands the inspector's controls
//! use, on the room's document, then its player, its saving and its spaces as after any edit
//! there. The room has no undo (its keys play the piano), so a load is not undoable, as no
//! change in the room is.

use super::{CANDLES, GLOSS, HOLO, LINES, RoomMsg, RoomState, TEXTURES, Tangents};
use crate::app::Message;
use crate::app::scoped::Scoped;
use crate::model::project::RoomColors;
use crate::state::Popup;
use crate::ui::room3d::{Gradient, RollMod, scene};
use iced::Task;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use soundcraft_dsp::plugins::piano::{AUTOTOUCH, HD_PARAM, PIANO_ID};
use soundcraft_dsp::plugins::space::SPACE_INFO;
use soundcraft_engine::model::{Insert, TrackId};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The presets' file in the data folder.
pub const FILE: &str = "room_presets.json";
/// The file's format (a newer one is read as far as it is understood, its version kept).
pub const VERSION: u32 = 1;
/// A name's longest.
pub const NAME_MAX: usize = 24;

/// The two kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Sound,
    Look,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Sound => "sound",
            Kind::Look => "look & feel",
        }
    }

    pub fn popup(self) -> Popup {
        match self {
            Kind::Sound => Popup::RoomSoundPresets,
            Kind::Look => Popup::RoomLookPresets,
        }
    }

    fn at(self) -> usize {
        match self {
            Kind::Sound => 0,
            Kind::Look => 1,
        }
    }
}

// ---- the values ------------------------------------------------------------------------------

/// A look & feel preset: every setting of the panel's look & feel side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub floor: (f32, f32),
    pub candles: (f32, f32),
    pub candles_shown: bool,
    pub hatch_floor: bool,
    pub dark: RoomColors,
    pub light: RoomColors,
    pub lines: f32,
    pub textures: f32,
    pub wood: Option<String>,
    pub gloss: f32,
    pub hatch_piano: bool,
    pub roll_mod: String,
    pub roll_colours: bool,
    pub holo: [f32; 8],
    pub holo_colour: Option<String>,
    pub note_colour: Option<String>,
    pub note_scale: Option<String>,
    pub holo_toward: bool,
    pub holo_extension: bool,
    /// Fields of a later version, kept as they were.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for Look {
    fn default() -> Look {
        Look {
            floor: scene::FLOOR_PAD,
            candles: CANDLES,
            candles_shown: true,
            hatch_floor: false,
            dark: RoomColors::default(),
            light: RoomColors::default(),
            lines: LINES,
            textures: TEXTURES,
            wood: None,
            gloss: GLOSS,
            hatch_piano: false,
            roll_mod: RollMod::Off.label().to_string(),
            roll_colours: false,
            holo: HOLO.map(|h| h.1),
            holo_colour: None,
            note_colour: None,
            note_scale: None,
            holo_toward: false,
            holo_extension: false,
            extra: BTreeMap::new(),
        }
    }
}

fn hex(h: Option<&String>) -> Option<String> {
    h.filter(|h| crate::model::theme::parse_hex(h).is_some()).cloned()
}

fn unit(v: f32, d: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { d }
}

fn pad(v: (f32, f32), d: (f32, f32)) -> (f32, f32) {
    (unit(v.0, d.0), unit(v.1, d.1))
}

fn colours(c: &RoomColors) -> RoomColors {
    RoomColors {
        background: hex(c.background.as_ref()),
        lines: hex(c.lines.as_ref()),
        gradient: c.gradient.clone().filter(|g| Gradient::from_label(g).is_some_and(|g| g != Gradient::Plain)),
        background2: hex(c.background2.as_ref()),
    }
}

impl Look {
    /// The room's look & feel now.
    pub fn of(r: &RoomState) -> Look {
        Look {
            floor: r.floor,
            candles: r.candles,
            candles_shown: r.candles_shown,
            hatch_floor: r.hatch_floor,
            dark: r.dark.clone(),
            light: r.light.clone(),
            lines: r.lines,
            textures: r.textures,
            wood: r.wood.clone(),
            gloss: r.gloss,
            hatch_piano: r.hatch_piano,
            roll_mod: r.roll_mod.label().to_string(),
            roll_colours: r.roll_colours,
            holo: r.holo,
            holo_colour: r.holo_colour.clone(),
            note_colour: r.note_colour.clone(),
            note_scale: r.note_scale.map(|s| s.label().to_string()),
            holo_toward: r.holo_toward,
            holo_extension: r.holo_extension,
            extra: BTreeMap::new(),
        }
    }

    /// Its values put in `r` (each made sound as the prefs' are when read: a value out of range
    /// clamped, a colour or a name not understood its default).
    pub fn put(&self, r: &mut RoomState) {
        let d = Look::default();
        r.floor = pad(self.floor, d.floor);
        r.candles = pad(self.candles, d.candles);
        r.candles_shown = self.candles_shown;
        r.hatch_floor = self.hatch_floor;
        r.dark = colours(&self.dark);
        r.light = colours(&self.light);
        r.lines = unit(self.lines, d.lines);
        r.textures = unit(self.textures, d.textures);
        r.wood = hex(self.wood.as_ref());
        r.gloss = unit(self.gloss, d.gloss);
        r.hatch_piano = self.hatch_piano;
        r.roll_mod = RollMod::from_label(&self.roll_mod).unwrap_or_default();
        r.roll_colours = self.roll_colours;
        for (i, v) in r.holo.iter_mut().enumerate() {
            *v = unit(self.holo[i], HOLO[i].1);
        }
        r.holo_colour = hex(self.holo_colour.as_ref());
        r.note_colour = hex(self.note_colour.as_ref());
        r.note_scale = self.note_scale.as_deref().and_then(crate::model::note_colour::System::parse);
        r.holo_toward = self.holo_toward;
        r.holo_extension = self.holo_extension;
    }

    /// The same look & feel (later versions' fields aside).
    pub fn same(&self, o: &Look) -> bool {
        Look { extra: BTreeMap::new(), ..self.clone() } == Look { extra: BTreeMap::new(), ..o.clone() }
    }
}

/// A sound preset: every setting of the panel's sound side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    /// The instrument (`None`: tg-piano at its defaults).
    pub instrument: Option<Insert>,
    /// The effects, in their order.
    pub effects: Vec<Insert>,
    pub click_level: f32,
    pub found_bars: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for Sound {
    fn default() -> Sound {
        Sound { instrument: None, effects: Vec::new(), click_level: super::metronome::LEVEL, found_bars: true, extra: BTreeMap::new() }
    }
}

/// An insert as a preset keeps it: a built-in's every parameter (stored, else its default), no
/// state of its own; a hosted plug-in's parameters and state as they are.
pub fn kept(i: &Insert) -> Insert {
    let mut o = Insert {
        plugin: i.plugin.clone(),
        params: i.params.clone(),
        bypass: i.bypass,
        active: true,
        preset: String::new(),
        state: i.state.clone(),
        sample: None,
    };
    if let Some(info) = soundcraft_dsp::plugin_info(&i.plugin) {
        o.params =
            info.params.iter().map(|p| (p.id.to_string(), i.params.get(p.id).copied().filter(|v| v.is_finite()).unwrap_or(p.default))).collect();
        o.state = None;
    }
    o
}

/// `plugin` (a built-in) at its defaults, then `set`.
fn built_in(plugin: &str, set: &[(&str, f32)]) -> Insert {
    let mut i = kept(&Insert {
        plugin: plugin.to_string(),
        params: BTreeMap::new(),
        bypass: false,
        active: true,
        preset: String::new(),
        state: None,
        sample: None,
    });
    for (k, v) in set {
        i.params.insert((*k).to_string(), *v);
    }
    i
}

/// tg-piano as the room starts it (its hd samples on where they are installed), then `set`.
fn piano(set: &[(&str, f32)]) -> Insert {
    let mut i = built_in(PIANO_ID, &[(HD_PARAM, if crate::piano_hd::available() { 1.0 } else { 0.0 })]);
    for (k, v) in set {
        i.params.insert((*k).to_string(), *v);
    }
    i
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1.0e-4 * a.abs().max(b.abs()).max(1.0)
}

/// The same insert as a preset sees it: plug-in, bypass and parameters (a hosted one's state
/// aside: it is the plug-in's own and changes as it likes).
fn same_insert(a: &Insert, b: &Insert) -> bool {
    let (a, b) = (kept(a), kept(b));
    a.plugin == b.plugin
        && a.bypass == b.bypass
        && a.params.len() == b.params.len()
        && a.params.iter().all(|(k, v)| b.params.get(k).is_some_and(|w| close(*v, *w)))
}

impl Sound {
    /// Its instrument (tg-piano as the room starts it, when it names none).
    pub fn instrument(&self) -> Insert {
        self.instrument.as_ref().map_or_else(|| piano(&[]), kept)
    }

    pub fn same(&self, o: &Sound) -> bool {
        same_insert(&self.instrument(), &o.instrument())
            && self.effects.len() == o.effects.len()
            && self.effects.iter().zip(&o.effects).all(|(a, b)| same_insert(a, b))
            && close(self.click_level, o.click_level)
            && self.found_bars == o.found_bars
    }

    /// How bright (0 … 1), how much room (0 … 1) and how pressed (0 … 1) it sounds, for its
    /// tile: the instrument's cutoff, the effects' reverb, its compressing.
    pub fn character(&self) -> (f32, f32, f32) {
        let ins = self.instrument();
        let get = |i: &Insert, k: &str| i.params.get(k).copied();
        let bright = get(&ins, "cutoff").map_or(0.75, |c| ((c.max(20.0) / 20.0).ln() / 1000f32.ln()).clamp(0.0, 1.0));
        let room = self
            .effects
            .iter()
            .filter(|f| {
                !f.bypass
                    && (f.plugin == SPACE_INFO.id
                        || soundcraft_dsp::plugin_info(&f.plugin).is_some_and(|i| i.category == soundcraft_dsp::Category::Reverb))
            })
            .map(|f| {
                let f = kept(f);
                let mix = get(&f, "mix").map_or(0.3, |m| m / 100.0);
                let size = get(&f, "size").unwrap_or(0.5);
                let decay = get(&f, "decay").unwrap_or(0.5);
                (mix * 1.6 * (0.4 + 0.6 * (size + decay) / 2.0)).clamp(0.0, 1.0)
            })
            .fold(0.0f32, f32::max);
        let pressed = get(&ins, "compress").map_or(0.0, |c| c / 100.0).clamp(0.0, 1.0);
        (bright, room, pressed)
    }
}

/// A named preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de> + Default"))]
pub struct Named<T> {
    pub name: String,
    #[serde(default)]
    pub values: T,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

fn named<T>(name: &str, values: T) -> Named<T> {
    Named { name: name.to_string(), values, extra: BTreeMap::new() }
}

/// The presets' file: the user's own presets of each kind.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PresetFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub sound: Vec<Named<Sound>>,
    #[serde(default)]
    pub look: Vec<Named<Look>>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

// ---- the factory's ---------------------------------------------------------------------------

/// The factory's sound presets: the room as it starts, felt (soft, dull, a small room), a night
/// hall (a large, long reverb), pressed (compressed and gated, a little darker).
pub fn factory_sound() -> Vec<Named<Sound>> {
    let space = |set: &[(&str, f32)]| built_in(SPACE_INFO.id, set);
    let with = |instrument: Insert, effects: Vec<Insert>| Sound { instrument: Some(instrument), effects, ..Sound::default() };
    vec![
        named("default", with(piano(&[]), Vec::new())),
        named(
            "felt",
            with(piano(&[("cutoff", 2200.0), (AUTOTOUCH, 70.0), ("compress", 25.0)]), vec![space(&[("size", 0.3), ("decay", 0.35), ("mix", 20.0)])]),
        ),
        named("night hall", with(piano(&[]), vec![space(&[("size", 0.85), ("decay", 0.8), ("pre_delay", 25.0), ("mix", 42.0)])])),
        named("pressed", with(piano(&[("compress", 65.0), ("gate", 12.0), ("cutoff", 9000.0)]), Vec::new())),
    ]
}

/// The factory's look & feel presets: the room as it starts; candlelight (bright warm candles,
/// the wood lit and glossy, a short floor); blueprint (deep blue, pale blue lines, hatched, the
/// paper roll); aurora (a round gradient, the holographic pane in sea green, notes coloured by
/// fifths in the roll too, candles hidden).
pub fn factory_look() -> Vec<Named<Look>> {
    let c = |bg: &str, lines: &str, gradient: Option<&str>, bg2: Option<&str>| RoomColors {
        background: Some(bg.to_string()),
        lines: Some(lines.to_string()),
        gradient: gradient.map(str::to_string),
        background2: bg2.map(str::to_string),
    };
    let d = Look::default;
    vec![
        named("default", d()),
        named("candlelight", Look { candles: (0.85, 0.9), lines: 0.3, textures: 1.0, gloss: 0.92, floor: (0.35, 0.6), ..d() }),
        named(
            "blueprint",
            Look {
                dark: c("#0b1a33", "#9cc4ff", None, None),
                light: c("#e8eef8", "#1f3f78", None, None),
                hatch_piano: true,
                hatch_floor: true,
                roll_mod: RollMod::Mechanical.label().to_string(),
                candles: (0.1, 0.3),
                ..d()
            },
        ),
        named(
            "aurora",
            Look {
                dark: c("#04070c", "#cfeee6", Some("circular"), Some("#0d2b2a")),
                light: c("#eef6f4", "#1d4a42", Some("circular"), Some("#cfe9e3")),
                roll_mod: RollMod::Holographic.label().to_string(),
                holo_colour: Some("#7fe8d0".to_string()),
                note_scale: Some("fifths".to_string()),
                roll_colours: true,
                candles_shown: false,
                lines: 0.8,
                floor: (0.8, 0.7),
                ..d()
            },
        ),
    ]
}

// ---- the file --------------------------------------------------------------------------------

/// The user's presets in `data`: none when there is no file; one that cannot be read is put
/// aside (the words say where; `Err` when even that failed: never write over it).
pub fn read(data: &Path) -> (PresetFile, Result<Option<String>, String>) {
    let path = data.join(FILE);
    let Ok(text) = std::fs::read_to_string(&path) else { return (PresetFile::default(), Ok(None)) };
    match serde_json::from_str::<PresetFile>(&text) {
        Ok(f) => (f, Ok(None)),
        Err(e) => {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let aside = data.join(format!("room_presets.unreadable-{secs}.json"));
            match std::fs::rename(&path, &aside) {
                Ok(()) => (
                    PresetFile::default(),
                    Ok(Some(format!("piano room presets: {FILE} could not be read ({e}); kept aside as {}", aside.display()))),
                ),
                Err(r) => (
                    PresetFile::default(),
                    Err(format!("piano room presets: {FILE} could not be read ({e}) nor kept aside ({r}): it is left as it is and not written")),
                ),
            }
        }
    }
}

/// Writes `f` in `data` (through a temporary file).
pub fn write(data: &Path, f: &PresetFile) -> Result<(), String> {
    std::fs::create_dir_all(data).map_err(|e| format!("{}: {e}", data.display()))?;
    let f = PresetFile { version: f.version.max(VERSION), ..f.clone() };
    let text = serde_json::to_string_pretty(&f).map_err(|e| e.to_string())?;
    let tmp: PathBuf = data.join("room_presets.json.tmp");
    let path = data.join(FILE);
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

// ---- the state -------------------------------------------------------------------------------

/// What a name typed clashes with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clash {
    None,
    /// A preset of the user's: saving again overwrites it.
    Overwrite,
    /// A factory preset's (never taken), or (renaming) another of the user's.
    Taken,
    /// Nothing typed.
    Empty,
}

/// An action under way in a chooser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// "save as…": the name typed.
    Save { kind: Kind, text: String, clash: Clash },
    /// A preset of the user's renamed.
    Rename { kind: Kind, from: String, text: String, clash: Clash },
    /// A preset of the user's to delete (a second click does).
    Delete { kind: Kind, name: String },
}

/// The room's presets.
#[derive(Debug, Default)]
pub struct Presets {
    /// The user's (the factory's are made when asked: tg-piano's hd follows what is installed).
    pub file: PresetFile,
    /// The file read (once a run, as the room first opens).
    pub read: bool,
    /// The file could not be read nor put aside: never written over.
    pub stuck: bool,
    /// The preset last chosen (or saved) of each kind.
    pub chosen: [Option<String>; 2],
    pub edit: Option<Edit>,
}

/// The name field's id (focused as it opens).
pub const FIELD_ID: &str = "room-preset-name";

#[derive(Debug, Clone)]
pub enum PresetMsg {
    /// A chooser opened or closed.
    Open(Kind),
    Load(Kind, String),
    SaveAs(Kind),
    Rename(Kind, String),
    /// Delete: the first click asks, the second deletes.
    Delete(Kind, String),
    /// The name field's text.
    Text(String),
    /// Enter (or the field's button).
    Submit,
    /// Escape (or the ✕).
    Cancel,
}

/// A name as kept: trimmed, lowercase, not too long.
pub fn tidy(name: &str) -> String {
    name.trim().to_lowercase().chars().take(NAME_MAX).collect()
}

impl Presets {
    /// The names of `kind`'s presets: the factory's, then the user's.
    pub fn names(&self, kind: Kind) -> (Vec<String>, Vec<String>) {
        match kind {
            Kind::Sound => (factory_sound().into_iter().map(|n| n.name).collect(), self.file.sound.iter().map(|n| n.name.clone()).collect()),
            Kind::Look => (factory_look().into_iter().map(|n| n.name).collect(), self.file.look.iter().map(|n| n.name.clone()).collect()),
        }
    }

    pub fn is_factory(kind: Kind, name: &str) -> bool {
        match kind {
            Kind::Sound => factory_sound().iter().any(|n| n.name == name),
            Kind::Look => factory_look().iter().any(|n| n.name == name),
        }
    }

    fn is_users(&self, kind: Kind, name: &str) -> bool {
        self.names(kind).1.iter().any(|n| n == name)
    }

    /// The sound preset named.
    pub fn sound(&self, name: &str) -> Option<Sound> {
        factory_sound().into_iter().chain(self.file.sound.iter().cloned()).find(|n| n.name == name).map(|n| n.values)
    }

    pub fn look(&self, name: &str) -> Option<Look> {
        factory_look().into_iter().chain(self.file.look.iter().cloned()).find(|n| n.name == name).map(|n| n.values)
    }

    /// The name the chooser shows for a side that is `now`: the chosen one while it matches,
    /// else the first matching one, else "custom".
    pub fn current_sound(&self, now: Option<&Sound>) -> String {
        let Some(now) = now else { return "custom".into() };
        let all: Vec<Named<Sound>> = factory_sound().into_iter().chain(self.file.sound.iter().cloned()).collect();
        current(&all, self.chosen[Kind::Sound.at()].as_deref(), |v| v.same(now))
    }

    pub fn current_look(&self, now: &Look) -> String {
        let all: Vec<Named<Look>> = factory_look().into_iter().chain(self.file.look.iter().cloned()).collect();
        current(&all, self.chosen[Kind::Look.at()].as_deref(), |v| v.same(now))
    }
}

fn current<T>(all: &[Named<T>], chosen: Option<&str>, matches: impl Fn(&T) -> bool) -> String {
    if let Some(c) = chosen
        && all.iter().any(|n| n.name == c && matches(&n.values))
    {
        return c.to_string();
    }
    all.iter().find(|n| matches(&n.values)).map_or_else(|| "custom".to_string(), |n| n.name.clone())
}

// ---- the app ---------------------------------------------------------------------------------

impl Tangents {
    /// The room's sound now (none while the room has no document).
    pub(in crate::app) fn room_sound_now(&self) -> Option<Sound> {
        let s = Scoped::alt(&self.studio)?;
        let t = s.synth;
        let ch = self.room_channel();
        let instrument = s.engine.session().track(t)?.instrument.as_ref().map(kept);
        let effects = s.effects(ch).into_iter().filter_map(|f| s.insert(ch, f.slot)).map(|i| kept(&i)).collect();
        Some(Sound { instrument, effects, click_level: self.room.click_level, found_bars: !self.room.found.off, extra: BTreeMap::new() })
    }

    /// The name each chooser shows now.
    pub(super) fn room_preset_names(&self) -> (String, String) {
        let p = &self.room.presets;
        (p.current_sound(self.room_sound_now().as_ref()), p.current_look(&Look::of(&self.room)))
    }

    /// The presets' file read, once a run (the room's first opening).
    pub(super) fn room_presets_read(&mut self) {
        if self.room.presets.read {
            return;
        }
        self.room.presets.read = true;
        let Some(store) = Scoped::main(&self.projects).store.clone() else { return };
        let (file, said) = read(store.data());
        self.room.presets.file = file;
        match said {
            Ok(None) => {}
            Ok(Some(words)) => self.report(Err(words)),
            Err(words) => {
                self.room.presets.stuck = true;
                self.report(Err(words));
            }
        }
    }

    /// The user's presets written (nothing without a data folder, or over a file not understood).
    fn room_presets_write(&mut self) {
        let Some(store) = Scoped::main(&self.projects).store.clone() else { return };
        if self.room.presets.stuck {
            self.report(Err(format!("piano room presets: {FILE} is not written over (it could not be read)")));
            return;
        }
        let r = write(store.data(), &self.room.presets.file);
        self.report(r);
    }

    pub(super) fn preset_msg(&mut self, m: PresetMsg) -> Task<Message> {
        let focus = || iced::advanced::widget::operate(iced::advanced::widget::operation::focusable::focus(FIELD_ID.into()));
        match m {
            PresetMsg::Open(kind) => {
                let p = kind.popup();
                self.view.popup = if self.view.popup == Some(p) { None } else { Some(p) };
                self.room.presets.edit = None;
            }
            PresetMsg::Load(kind, name) => {
                self.room.presets.edit = None;
                self.room_preset_load(kind, &name);
            }
            PresetMsg::SaveAs(kind) => {
                self.room.presets.edit = Some(Edit::Save { kind, text: String::new(), clash: Clash::None });
                return focus();
            }
            PresetMsg::Rename(kind, name) => {
                if Presets::is_factory(kind, &name) || !self.room.presets.is_users(kind, &name) {
                    return Task::none();
                }
                self.room.presets.edit = Some(Edit::Rename { kind, text: name.clone(), from: name, clash: Clash::None });
                return focus();
            }
            PresetMsg::Delete(kind, name) => self.room_preset_delete(kind, name),
            PresetMsg::Text(t) => {
                if let Some(Edit::Save { text, clash, .. } | Edit::Rename { text, clash, .. }) = &mut self.room.presets.edit {
                    *text = t.chars().take(NAME_MAX).collect();
                    *clash = Clash::None;
                }
            }
            PresetMsg::Submit => self.room_preset_submit(),
            PresetMsg::Cancel => self.room.presets.edit = None,
        }
        Task::none()
    }

    /// A preset loaded on its side (the other side as it is).
    pub(super) fn room_preset_load(&mut self, kind: Kind, name: &str) {
        match kind {
            Kind::Look => {
                let Some(l) = self.room.presets.look(name) else { return };
                l.put(&mut self.room);
                // As the hand's changes: a picker of a colour now inert closes; kept.
                let mode = self.look.prefs.mode;
                if self.room.colour_open.is_some_and(|w| !self.room.colour_enabled(w, mode)) {
                    self.room.colour_open = None;
                }
                self.room_save_prefs();
            }
            Kind::Sound => {
                let Some(s) = self.room.presets.sound(name) else { return };
                self.room_sound_put(&s);
            }
        }
        self.room.presets.chosen[kind.at()] = Some(name.to_string());
    }

    /// The sound put on the room's document: the instrument by its switch (when it changes),
    /// its parameters and the effects by the studio's commands, as one step; the click's level
    /// and the found bars' switch as theirs do.
    pub(in crate::app) fn room_sound_put(&mut self, p: &Sound) {
        use crate::app::inst_switch::{InstMsg, Pos};
        let Some(t) = self.room_track() else { return };
        let want = p.instrument();
        let playing = Scoped::alt(&self.studio).and_then(|s| s.instrument(t));
        if playing.as_deref() != Some(want.plugin.as_str()) {
            let pos = Pos::of(Some(&want.plugin), true);
            let m = if pos == Pos::Plugin { InstMsg::Plugin(t.0, want.plugin.clone()) } else { InstMsg::Pick(t.0, pos) };
            let _ = self.room_inner(Message::Inst(m));
        }
        let last = self.last_rev;
        let r = self.in_room(|a| a.room_sound_rest(t, &want, &p.effects));
        if let Some(r) = r {
            self.report(r.map_err(|e| format!("piano room preset: {e}")));
        }
        self.room_doc_after(last, true);
        self.in_room(|a| {
            a.use_spaces();
            a.want_piano_hd();
        });
        if !close(self.room.click_level, p.click_level) {
            self.room.click_level = unit(p.click_level, super::metronome::LEVEL);
            self.room_save_prefs();
            self.room_click();
        }
        if self.room.found.off == p.found_bars {
            self.room_found(super::found::FoundMsg::Switch(true));
        }
    }

    /// In the room's scope: the instrument's parameters (or a hosted one's state) and the
    /// effects as `fx` has them, one step: the chain kept where its plug-ins are the same, else
    /// made again.
    fn room_sound_rest(&mut self, t: TrackId, ins: &Insert, fx: &[Insert]) -> Result<(), String> {
        let ch = self.room_channel();
        let now = self.studio.effects(ch);
        let same_chain = now.len() == fx.len() && now.iter().zip(fx).all(|(a, b)| a.plugin == b.plugin);
        if !same_chain {
            for f in &now {
                self.player.close_editor(t, f.slot);
            }
        }
        let ours = self.studio.instrument(t).as_deref() == Some(ins.plugin.as_str());
        self.studio.action("room sound preset", |s, k| {
            if ours {
                put_insert(s, k, t, None, ins)?;
            }
            if same_chain {
                for (f, n) in fx.iter().zip(&now) {
                    put_insert(s, k, t, Some(n.slot), f)?;
                }
            } else {
                for f in now.iter().rev() {
                    s.remove_effect(k, ch, f.slot)?;
                }
                for f in fx {
                    let slot = s.add_effect(k, ch, &f.plugin)?;
                    s.store_defaults(k, ch, slot)?;
                    put_insert(s, k, t, Some(slot), f)?;
                }
            }
            Ok(())
        })
    }

    /// Enter in the name field: saved (or renamed), unless the name clashes (a user's preset of
    /// that name asks once to be overwritten).
    fn room_preset_submit(&mut self) {
        let Some(edit) = self.room.presets.edit.clone() else { return };
        match edit {
            Edit::Save { kind, text, clash } => {
                let name = tidy(&text);
                let next = if name.is_empty() {
                    Clash::Empty
                } else if Presets::is_factory(kind, &name) {
                    Clash::Taken
                } else if self.room.presets.is_users(kind, &name) && clash != Clash::Overwrite {
                    Clash::Overwrite
                } else {
                    self.room_preset_save(kind, &name);
                    self.room.presets.edit = None;
                    return;
                };
                self.room.presets.edit = Some(Edit::Save { kind, text, clash: next });
            }
            Edit::Rename { kind, from, text, .. } => {
                let name = tidy(&text);
                if name == from {
                    self.room.presets.edit = None;
                    return;
                }
                let clash = if name.is_empty() {
                    Clash::Empty
                } else if Presets::is_factory(kind, &name) || self.room.presets.is_users(kind, &name) {
                    Clash::Taken
                } else {
                    let p = &mut self.room.presets;
                    match kind {
                        Kind::Sound => p.file.sound.iter_mut().filter(|n| n.name == from).for_each(|n| n.name.clone_from(&name)),
                        Kind::Look => p.file.look.iter_mut().filter(|n| n.name == from).for_each(|n| n.name.clone_from(&name)),
                    }
                    if p.chosen[kind.at()].as_deref() == Some(from.as_str()) {
                        p.chosen[kind.at()] = Some(name);
                    }
                    p.edit = None;
                    self.room_presets_write();
                    return;
                };
                self.room.presets.edit = Some(Edit::Rename { kind, from, text, clash });
            }
            Edit::Delete { .. } => {}
        }
    }

    /// The side as it is now kept as `name` (one of the user's of that name replaced).
    fn room_preset_save(&mut self, kind: Kind, name: &str) {
        match kind {
            Kind::Look => {
                let v = Look::of(&self.room);
                let list = &mut self.room.presets.file.look;
                match list.iter_mut().find(|n| n.name == name) {
                    Some(n) => n.values = Look { extra: std::mem::take(&mut n.values.extra), ..v },
                    None => list.push(named(name, v)),
                }
            }
            Kind::Sound => {
                // A hosted plug-in's state as its instance has it (see `doc::room_save`).
                self.room_save();
                let Some(v) = self.room_sound_now() else { return };
                let list = &mut self.room.presets.file.sound;
                match list.iter_mut().find(|n| n.name == name) {
                    Some(n) => n.values = Sound { extra: std::mem::take(&mut n.values.extra), ..v },
                    None => list.push(named(name, v)),
                }
            }
        }
        self.room.presets.chosen[kind.at()] = Some(name.to_string());
        self.room_presets_write();
    }

    /// The bin of a user's preset: the first click asks, the second deletes.
    fn room_preset_delete(&mut self, kind: Kind, name: String) {
        let p = &mut self.room.presets;
        if Presets::is_factory(kind, &name) || !p.is_users(kind, &name) {
            return;
        }
        let asked = matches!(&p.edit, Some(Edit::Delete { kind: k, name: n }) if *k == kind && *n == name);
        if !asked {
            p.edit = Some(Edit::Delete { kind, name });
            return;
        }
        match kind {
            Kind::Sound => p.file.sound.retain(|n| n.name != name),
            Kind::Look => p.file.look.retain(|n| n.name != name),
        }
        if p.chosen[kind.at()].as_deref() == Some(name.as_str()) {
            p.chosen[kind.at()] = None;
        }
        p.edit = None;
        self.room_presets_write();
    }
}

impl Tangents {
    /// The look's steps (see `look_room`): `piano-room:presets:<sound|look>` (that chooser
    /// open), `piano-room:presets-save:<sound|look>` (so, its name field open on a made-up
    /// name), `piano-room:presets-mine` (two made-up presets of the user's of each kind, in
    /// memory), `piano-room:preset:<sound|look>:<name>` (that preset loaded).
    pub(super) fn look_room_presets(&mut self, what: &str) -> bool {
        let kind = |k: &str| match k {
            "sound" => Some(Kind::Sound),
            "look" => Some(Kind::Look),
            _ => None,
        };
        if let Some(k) = what.strip_prefix("piano-room:presets:").and_then(kind) {
            self.view.popup = Some(k.popup());
            return true;
        }
        if let Some(k) = what.strip_prefix("piano-room:presets-save:").and_then(kind) {
            self.view.popup = Some(k.popup());
            self.room.presets.edit = Some(Edit::Save { kind: k, text: "late rain".into(), clash: Clash::None });
            return true;
        }
        if what == "piano-room:presets-mine" {
            let mut warm = Look::of(&self.room);
            (warm.candles, warm.textures, warm.lines) = ((1.0, 0.7), 0.8, 0.5);
            let mut cold = Look::of(&self.room);
            (cold.roll_mod, cold.hatch_piano) = (RollMod::Holographic.label().into(), true);
            self.room.presets.file.look = vec![named("ember", warm), named("frost", cold)];
            let near = Sound { instrument: Some(piano(&[("cutoff", 5000.0)])), ..Sound::default() };
            let wide = Sound {
                instrument: Some(piano(&[])),
                effects: vec![built_in(SPACE_INFO.id, &[("size", 1.0), ("decay", 1.0), ("mix", 60.0)])],
                ..Sound::default()
            };
            self.room.presets.file.sound = vec![named("close up", near), named("wide", wide)];
            return true;
        }
        let Some(rest) = what.strip_prefix("piano-room:preset:") else { return false };
        let Some((k, name)) = rest.split_once(':') else { return false };
        let Some(k) = kind(k) else { return false };
        self.room_preset_load(k, name);
        true
    }
}

/// Within gesture `k`: `f` as the instrument (`slot` none) or the insert in `slot` of track `t`:
/// a built-in's parameters, a hosted plug-in's parameters and state; the bypass.
fn put_insert(s: &mut crate::studio::Studio, k: &str, t: TrackId, slot: Option<usize>, f: &Insert) -> Result<(), String> {
    let f = kept(f);
    let info = soundcraft_dsp::plugin_info(&f.plugin);
    for (id, v) in &f.params {
        if info.is_some_and(|i| i.param(id).is_none()) {
            continue;
        }
        match slot {
            None => s.set_param_of(k, t, id, *v)?,
            Some(n) => s.set_track_fx_param(k, t, n, id, *v)?,
        }
    }
    if let Some(state) = &f.state {
        let at = slot.map_or_else(|| json!("instrument"), |n| json!(n));
        s.merged(k, "mix.insert_state", &json!({"track": t.0, "slot": at, "state": state}))?;
    }
    if let Some(n) = slot {
        let ch = crate::model::mix::Channel::Inst(s.active);
        if s.insert(ch, n).is_some_and(|i| i.bypass != f.bypass) {
            s.set_bypass(k, ch, n, f.bypass)?;
        }
    }
    Ok(())
}

/// The message of a chooser's action.
pub fn msg(m: PresetMsg) -> Message {
    Message::Room(RoomMsg::Preset(m))
}
