//! The tangents application, Elm style: state, [`Message`], `update`, `view`, `subscription`.
//!
//! The engine is the only copy of the document. After every change of its revision, `sync`
//! re-reads notes and hits, re-resolves the selection, hands the player the new session and
//! schedules an autosave. `update` (and so player upkeep) runs on the main thread: iced's winit
//! shell polls the application from the event loop, subscriptions only feed messages back there.
//!
//! The pieces: `roll`, `canvas` and `drums` decide what pointer input on the editors does
//! (`canvas` also keeps canvas shapes and their rendered notes in step), `keys` maps the
//! keyboard, `edit` holds the toolbar and pane actions, `audition` plays notes briefly,
//! `projects` keeps the project on disk, `shots` runs the screenshot modes, `view` lays it out.

pub mod add_hover;
pub mod agent;
mod auto_carry;
mod auto_strip;
pub mod autoauto;
pub mod edge_handles;
pub mod events;
mod autorepeat;
mod links;
mod lit;
mod live_keys;
pub mod tempo_lock;
mod stairs;
mod wrap_draw;
pub mod bind;
pub mod audio;
mod audio_view;
mod audition;
mod aux_solo;
mod row_mutes;
pub mod mute_keys;
mod bars;
mod basics;
mod bend;
mod block_chords;
mod block_voices;
mod groups;
mod head_name;
mod head_switch;
mod brick;
mod brush;
mod draw_aids;
mod slides;
pub mod bring;
mod canvas;
pub mod canvas_list;
mod caps_lock;
mod carry;
mod canvas_edit;
pub mod corner;
mod control_panel;
pub mod credits;
mod bug;
mod object;
mod pop;
pub(crate) mod piano_room;
pub(crate) mod scoped;
mod chop;
pub mod chords;
mod chord_auto;
mod chord_drive;
pub mod chord_panel;
pub mod reveal;
pub mod computer_keys;
pub mod context;
pub(crate) mod contraption;
pub mod controllers;
mod device;
mod device_view;
pub mod devices;
mod drum_fx;
mod drum_variations;
mod drums;
pub mod drum_record;
mod dub;
mod duck;
mod duplicate;
pub mod fx_folds;
mod fx_order;
mod edit;
pub mod export;
pub mod extract;
pub mod gallery;
pub mod heights;
mod fit_lanes;
mod follow;
pub mod history;
pub mod keys;
pub mod nav;
pub mod quick_tool;
pub mod key_panel;
pub mod kit_add;
pub mod kits;
mod kits_view;
mod knife;
mod lane;
pub mod look_feel;
pub mod look_type;
mod margin;
mod margin_play;
pub mod matrix;
mod matrix_view;
pub mod super_matrix;
mod super_panel;
mod super_parts;
mod super_played;
mod super_structures;
mod super_view;
pub(crate) mod wall;
mod bright_block;
pub mod matrix_window;
mod midi;
mod midi_monitor;
pub mod midi_drop;
pub mod mixer;
pub mod movement;
mod multitrack;
mod note_clip;
mod note_links;
mod note_repeat;
mod shape_clip;
pub mod sing;
pub(crate) mod shape_panel;
mod new_mix;
mod os_color;
pub(crate) mod pad_map;
mod pad_keys;
pub(crate) mod plate_pad;
pub mod hotspots;
pub mod inspector_tabs;
mod xf_panel;
mod shape_live;
mod shape_targets;
mod the_one;
#[cfg(test)]
mod depth_tests;
#[cfg(test)]
mod drum_shape_tests;
#[cfg(test)]
mod mid_tests;
#[cfg(test)]
mod noise_tests;
#[cfg(test)]
mod piano_tests;
#[cfg(test)]
mod heard_sync_tests;
#[cfg(test)]
mod live_path_tests;
#[cfg(test)]
mod seam_tests;
#[cfg(test)]
mod xf_tests;
#[cfg(test)]
mod switch_tests;
#[cfg(test)]
mod idle_tests;
#[cfg(test)]
mod inspector_tests;
#[cfg(test)]
mod glow_tests;
#[cfg(test)]
mod object_tests;
#[cfg(test)]
mod pop_tests;
#[cfg(test)]
mod bug_tests;
pub mod inst_switch;
pub mod drum_switch;
mod panel;
/// A plate parameter's value in words, as its slider in the panel says it (for the plugin's window).
pub(crate) use panel::contraption::words_of as plate_words;
mod panel_parts;
pub mod parts;
pub mod pattern;
pub mod sends;
mod sensors;
pub mod perf;
pub mod watchdog;
pub mod loop_dialog;
mod collect;
pub mod phone;
mod pad_glow;
mod playing;
mod accidentals;
mod note_handles;
mod note_len;
mod points;
mod projects;
pub mod loop_region;
pub mod rec_lane;
pub mod record;
pub mod rewind;
mod rig;
mod roll;
pub mod roll_record;
pub mod roll_take;
pub mod roll_tracks;
mod mastering_panel;
mod matching;
mod session_page;
mod session_export;
mod session_strips;
mod session_loop;
mod scroll_fade;
pub(crate) mod project_index;
pub(crate) mod project_panel;
pub(crate) mod todo_pick;
pub(crate) mod chime;
pub(crate) mod slide;
pub(crate) mod lead;
pub(crate) mod entrance;
pub mod sections;
pub mod sessions;
pub mod unroll;
pub mod arrangement;
mod arrange_doc;
mod arrange_view;
mod settings;
pub mod settings_panel;
pub(crate) mod setup_view;
pub mod settings_side;
pub mod tool_row;
mod settings_view;
mod shots;
mod space;
mod spectrum;
mod stack;
mod time_warp;
mod timing;
mod tips;
pub mod physics;
mod tools;
mod track_heads;
mod transpose;
mod tune;
pub mod variance;
mod view;
pub(crate) mod wake;
mod xy_route;
pub mod zoom;
#[cfg(test)]
mod zoom_bench;

pub use lane::lane_params;
pub use projects::Projects;

use crate::model::automation::LanePoint;
use crate::model::notes::{self, NoteKey};
use crate::model::project::Store;
use crate::shot::{Plan, Shot};
use crate::state::{CanvasTool, Editor, Popup, Tool, View};
use crate::studio::{Plugin, Studio};
use crate::ui::drums::DrumInput;
use crate::ui::knob::KnobEvent;
use crate::ui::lane::LaneInput;
use crate::ui::piano_roll::RollInput;
use crate::ui::scrollbar::ScrollInput;
use crate::ui::{drums as drum_ui, piano_roll, theme};
use audition::Audition;
use iced::keyboard;
use iced::{Size, Subscription, Task, Theme, time, window};
use soundcraft_engine::model::TrackId;
use soundcraft_mix::INSTRUMENT_SLOT;
use soundcraft_playback::Player;
use std::time::{Duration, Instant};

/// Upkeep tick while something needs servicing (an editor window, auditions, a pending save).
const BUSY_TICK: Duration = Duration::from_millis(30);
/// Upkeep tick while playing, next to the per-frame one (frames stop when the window is hidden).
const PLAY_TICK: Duration = Duration::from_millis(33);
/// Upkeep tick when idle: stores late plugin states, notices trouble.
const IDLE_TICK: Duration = Duration::from_millis(500);
/// Upkeep tick for what only shows the sound (the meters and their displays, the picture behind
/// the window) once the transport has rested a while with nothing played live: a sound that
/// goes on by itself while stopped (an effect's hiss, a delay singing) is drawn ten times a
/// second, not every frame.
const AMBIENT_TICK: Duration = Duration::from_millis(100);
/// How long after the transport stops, or after something was played live, the sound's
/// displays still get every frame (a stop's meters falling, a key's spectrum).
const LIVELY_FOR: Duration = Duration::from_secs(3);
/// How long an error stays in the toast.
pub(crate) const STATUS_FOR: Duration = Duration::from_secs(6);
/// A change waiting this long is saved even while a gesture goes on.
const GESTURE_SAVE_AFTER: Duration = Duration::from_secs(30);

/// One of the two tracks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Synth,
    Drums,
}

#[derive(Debug, Clone)]
pub enum Message {
    TogglePlay,
    Undo,
    Redo,
    Escape,
    SelectAll,
    DeleteSelection,
    /// Cmd g, cmd shift g: the canvas selection grouped (true) or ungrouped (see `groups`).
    Group(bool),
    Nudge(keys::Nudge),
    Zoom(f32),
    /// Zoom up and down by a factor (shift alt + / −).
    ZoomVBy(f32),
    /// The zoom sliders (each 0 to 1 along its travel), and "fit".
    ZoomH(f32),
    ZoomV(f32),
    ZoomFit,
    /// The arrangement's edge handles (see `edge_handles`).
    Edge(edge_handles::EdgeMsg),
    /// The playhead to the arrangement's start (playing on if it plays).
    ToStart,
    SetTool(Tool),
    /// Open (or close) a popover; `Dismiss` closes whichever is open.
    Toggle(Popup),
    Dismiss,
    NewProject,
    OpenProject(String),
    /// First press arms, second deletes.
    DeleteProject(String),
    /// A new project from project `id`: a full copy (see `Store::copy_project`), then opened.
    CopyProject(String),
    /// The copy is made (its id), or why not.
    ProjectCopied(Result<String, String>),
    NameInput(String),
    NameDone,
    SetRoot(u8),
    SetMode(String),
    /// The key panel (see `key_panel`).
    KeyPanel(key_panel::KeyMsg),
    /// The inspected track's name edited in the inspector's head (see `head_name`).
    HeadName(head_name::NameMsg),
    /// tg-mid's sound row and picker (see `panel::mid`).
    Mid(panel::mid::MidMsg),
    ModeFilter(String),
    TempoInput(String),
    TempoDone,
    /// Wheel over the tempo: +1 / -1 bpm.
    TempoStep(f64),
    /// The lock beside the tempo (see `tempo_lock`).
    TempoLock,
    /// A drag on the tempo: points moved (down positive), and whether finely (shift).
    TempoDrag(f32, bool),
    TempoDragEnd,
    /// The shuffle amount, 0 to 1 (saved with the project; not an undo step).
    SetSwing(f32),
    SetGrid(crate::model::grid::Grid),
    /// The grid menu's number field: its text, and return (a grid of that many steps a cycle,
    /// for the global grid or the inspected track's, whichever menu is open).
    GridText(String),
    GridTyped,
    /// The track head's "overrides" panel (see `head_switch`): open it (another one open closes)
    /// or fold it; change one of a track's overrides (by track id).
    ToggleOverrides,
    Override(u64, settings::Ov),
    /// A track's colour (by track id): a picked one, or its default again; the hex field's text
    /// and return; the system colour panel.
    SetColor(u64, Option<iced::Color>),
    ColorText(String),
    ColorTyped(u64),
    SystemColor(u64),
    /// A custom colour slot clicked for a track (by track id): a filled one gives its colour, an
    /// empty one is filled from the colour panel; a slot emptied again (right click).
    CustomColor(u64, usize),
    ClearCustom(usize),
    Fullscreen,
    SetInstrument(Part, String),
    OpenEditor(Part),
    ToggleMute(Part),
    /// The mute hotkeys: pressed, their marks and their menu (see `mute_keys`).
    MuteKey(mute_keys::MuteKeyMsg),
    /// Mute or unmute a row of the default drum track. Not an undo step.
    ToggleRowMute(usize),
    /// A drum track's message: edit that drum track (`studio.drums`), then do it. Each drum
    /// track's header and grid send theirs through this.
    OnDrums(u64, Box<Message>),
    /// The hotspots: the panel, its rows' flames and folds, and the controls shown there (see
    /// `hotspots`).
    Hot(hotspots::HotMsg),
    /// The inspector's tabs, columns and peek (see `inspector_tabs`).
    Insp(inspector_tabs::InspMsg),
    /// A key between the screens (see `nav`), once no text field has focus.
    Nav(nav::NavMsg),
    /// A description's info icon: its text unfolded under its row, or folded (by key; see
    /// `ui::info`).
    Info(&'static str),
    /// Add a piano roll instrument (an undo step).
    AddRollTrack,
    /// The computer keyboard's notes end (the window lost focus).
    KeysRelease,
    /// One of the app's windows got the focus (true) or lost it: losing it ends the computer
    /// keyboard's notes too (see `KeysRelease`); the welcome screen's sway waits for it.
    Focus(bool),
    /// A canvas instrument's hand-drawn notes to a new piano roll instrument (an undo step).
    MoveHandNotes(u64),
    /// A piano roll instrument's message (its header and lane), by track id.
    OnRoll(u64, roll_tracks::RollMsg),
    /// The linked copies on a drum or piano roll track (by id): scissors, pen, a deleted note
    /// brought back (see `note_links`).
    NoteLinks(u64, crate::ui::note_links::LinkInput),
    /// Add a drum track (on top); remove the edited one (not the default; an undo step).
    AddDrumTrack,
    RemoveDrumTrack,
    /// A copy of the edited drum track, above it.
    DuplicateDrumTrack,
    /// Show only the edited drum track's used rows, or every row.
    ToggleHideUnused,
    /// The drum instrument's `kit` choice.
    DrumKit(f32),
    /// The drum switch in a drum track's inspector (see `drum_switch`).
    DrumSwitch(drum_switch::DrumSwitchMsg),
    /// Custom drum kits: the chooser, the kit editor, a hit's variation (see `kits`).
    Kits(kits::KitMsg),
    /// tg-space's chooser, custom spaces and credits (see `space`).
    Space(space::SpaceMsg),
    /// tg-chop's samples and its slots' buttons (see `chop`).
    Chop(chop::ChopMsg),
    /// tg-match's reference, analysis and listening (see `matching`).
    Match(matching::MatchMsg),
    /// A device panel's gamepad icon and gyro switch (see `pad_map`).
    PadMap(pad_map::PadMapMsg),
    ToggleSynthPane,
    ToggleDrums,
    Knob(KnobEvent),
    /// One of the built-in synth's two pads (filter, filter envelope; see `ui::synth_pads`).
    SynthPad(crate::ui::synth_pads::Which, crate::ui::xy::XyInput),
    /// tg-noise's lift button held (true) or let go.
    NoiseLift(bool),
    /// The panel's mixer and inspector.
    Mix(mixer::MixMsg),
    /// A choice parameter (wave shape) set to an index.
    Choice(&'static str, f32),
    Roll(RollInput),
    Canvas(crate::ui::canvas::CanvasInput),
    Drums(DrumInput),
    Lane(LaneInput),
    /// The editors' shared horizontal scrollbar.
    Scroll(ScrollInput),
    /// Fold or unfold the automation lane.
    ToggleLane,
    /// Show a parameter in the lane.
    LaneParam(String),
    /// A drum track's variance parameter in the lane (`variance:intensity`, `variance:predict`).
    LaneVariance(u64, String),
    LaneFilter(String),
    /// Remove every point of the lane's parameter.
    ClearLane,
    /// The lane's wave stamp on or off.
    LaneStamp,
    /// Piano roll or canvas (tab toggles).
    SetEditor(Editor),
    /// Tab: autorepeat's ghosts filled in, else piano roll or canvas (see `autorepeat`).
    AutoTab,
    /// Autorepeat on the drum grids and the canvas on or off (the settings).
    ToggleAutorepeatOff,
    /// Drawing past the arrangement's end wraps round to its start, or not (the settings).
    ToggleWrapDraw,
    /// Autorepeat in the piano rolls, on or off (the settings', the large roll's).
    ToggleRollAutorepeat,
    SetCanvasTool(CanvasTool),
    /// The smoothing new brush strokes get (the brush's slider); `BrushSmoothDone` keeps it.
    BrushSmooth(f32),
    BrushSmoothDone,
    /// The expression new brush strokes get (the brush's second slider); `BrushExpressionDone`
    /// keeps it. `BrushTip`: their tip (a flat nib's angle in degrees; none: round), kept.
    BrushExpression(f32),
    BrushExpressionDone,
    BrushTip(Option<f32>),
    /// A drawing tool's aids (its option strip; see `draw_aids`), kept.
    DrawAid(draw_aids::AidMsg),
    /// The tool switcher down the left or across over the editor (its own button), kept.
    /// The wave tool's kind (it becomes the tool); `w` (shift: back): the wave tool, or its
    /// next kind when it is the tool.
    WaveKind(crate::model::wave::WaveKind),
    WaveKey(bool),
    /// The arrangement's context menu and pick mode (see `context`).
    Ctx(context::CtxMsg),
    ToggleSnap,
    /// The loop switch (see `loop_region`).
    ToggleLoop,
    /// The view follows the playhead or stays put (see `follow`).
    ToggleFollow,
    /// Track or note colours on the canvas and in the arrangement (see `look_feel`).
    ToggleNoteColours,
    /// Add an instrument (and make it active). With [`Message::AddDrumTrack`] and
    /// [`Message::AddAudio`], the choices of the rail's add menu.
    AddInstrument,
    /// Add an empty audio track (on top), for a file to be dropped or chosen into.
    AddAudio,
    /// Return: finishes a curve being placed.
    Enter,
    /// The canvas: duplicate the selected shapes; mirror them in time or in pitch.
    Duplicate,
    /// Cmd c, cmd x, cmd v: the selected notes or hits to the app's clipboard, and back into the
    /// playhead's bar (see `note_clip`).
    Copy,
    Cut,
    Paste,
    Mirror(crate::state::Axis),
    Key(keyboard::Event),
    /// The same from a window, with what was done about it on the way (see `live_keys`).
    LiveKey(window::Id, keyboard::Event, live_keys::Done),
    /// Player upkeep (and the screenshot modes' clock).
    Tick(Instant),
    /// The timer beside the frames while playing: a tick only when frames have stopped coming
    /// (a hidden window), so upkeep does not run twice a frame.
    Backstop(Instant),
    /// A scroll wheel or trackpad turn a widget took (the scrollbars show, see `scroll_fade`).
    Scrolled,
    /// A wheel or trackpad turn in the window's margin right of the panel: the inspector scrolls
    /// by it (see `scroll_fade`).
    MarginWheel(iced::mouse::ScrollDelta),
    /// The project panel (see `project_panel`).
    Project(project_panel::PanelMsg),
    /// "Create to-do" with a capture, and the ripples (see `todo_pick`).
    Todo(todo_pick::TodoMsg),
    /// Where the controls lit at this time are (see `lit`).
    Lit(Instant, Vec<(usize, iced::Rectangle)>),
    /// A panel's folding section has opened (its key): scrolled into view (see `ui::unfold`).
    Unfolded(String),
    /// The quick tool switch (see `quick_tool`).
    Quick(quick_tool::QuickMsg),
    /// The settings' "open log folder".
    OpenLogFolder,
    /// The settings' "open data folder".
    OpenDataFolder,
    /// A device's control panel and its mapping (see `control_panel`).
    Panel(control_panel::PanelMsg),
    /// The credits (see `credits`).
    Credits(credits::CreditsMsg),
    /// The setup screen (see `setup_view`).
    Setup(setup_view::SetupMsg),
    /// The 3D object experiment (see `object`).
    Object(object::ObjMsg),
    Pop(pop::PopMsg),
    /// tg-plate and tg-workshop (see `contraption`).
    Contraption(contraption::ConMsg),
    /// The bug, out or away (see `bug`); how much it dances (its slider), and the slider let go.
    Bug,
    BugDance(f32),
    BugDanceDone,
    /// The piano room (see `piano_room`).
    Room(piano_room::RoomMsg),
    /// tg-piano's hd samples switch (its panel).
    PianoHd(crate::ui::switch::SwitchInput),
    /// A press on the title strip: move the window.
    DragWindow,
    /// The picture behind the window: the next style, or off (kept app-wide).
    NextVisual,
    /// The window's close button: editors and a last save go first.
    CloseRequested,
    Screenshot(window::Screenshot),
    /// Audio tracks: files dropped or chosen, their headers, lanes and playback settings.
    Audio(audio::AudioMsg),
    /// Recording into an audio track (its helper bar, see `record`).
    Rec(record::RecMsg),
    /// A piano roll instrument's recording helper (see `roll_record`).
    RollRec(roll_record::RollRecMsg),
    /// A take's lane (see `rec_lane`).
    RecLane(rec_lane::RecLaneMsg),
    RollTake(roll_take::TakeMsg),
    /// The inspector's part editor (see `parts`).
    Part(parts::PartMsg),
    /// A left press in the editors' margin that nothing took, and its release (see `margin`).
    MarginPress,
    MarginRelease,
    /// The rounds' tip by the canvas' play strip (see `margin_play`).
    Strip(margin_play::StripMsg),
    /// Notes heard in the audio input (see `sing`).
    Sing(sing::SingMsg),
    /// The hover tooltip's and selection panel's controls (see `tips`).
    Tip(tips::TipMsg),
    /// Physics tangents and the matrix's physics transformer (see `physics`).
    Phys(physics::PhysMsg),
    /// A track's MIDI out and own sound; the enabled output ports (see `midi`).
    Midi(midi::MidiMsg),
    /// An instrument track's instrument switch (see `inst_switch`).
    Inst(inst_switch::InstMsg),
    /// A "midi out" track's device (see `device`).
    Device(device::DeviceMsg),
    /// "connected devices" (see `rig`).
    Rig(rig::RigMsg),
    /// The chord field (see `chords`).
    Chords(chords::ChordMsg),
    /// Song parts: a chord take's lane, the parts (see `sections`).
    Section(sections::SectionMsg),
    /// The events lane (see `events`).
    Events(events::EventsMsg),
    /// The toolbar's export and session record (see `export`).
    Export(export::ExportMsg),
    /// The audio devices (the settings popup).
    Devices(devices::AudioMsg),
    /// Notes from an audio track (its header's popup).
    Extract(extract::ExtractMsg),
    Pattern(pattern::PatternMsg),
    /// The inspected drum track's variance section.
    Variance(variance::VarianceMsg),
    /// What a window's own events said (keys, its close button, files dropped on it, its moves),
    /// by window: the matrix window's go to it, the main window's are the messages above.
    In(window::Id, Box<Message>),
    /// A window moved or was resized (the matrix window's place is remembered).
    Moved(iced::Point),
    Resized(Size),
    /// The matrix window and what is in it (see `matrix_window`).
    Matrix(matrix_window::MatrixMsg),
    /// The super matrix window (see `super_matrix`).
    Super(super_matrix::SuperMsg),
    /// The controllers' settings (MIDI inputs, the gamepads' dead zone).
    Controls(controllers::ControlsMsg),
    /// A gamepad's general control pressed: its name and the button (see `pad_keys`).
    PadKey(String, crate::controls::PadButton),
    /// The canvas's instrument list: instrument `.0` active, its shapes selected and in view.
    CanvasInst(usize),
    /// A canvas instrument's toggle in the list (lock, hide, mute, solo; see `canvas_list`),
    /// and the pointer over a row or leaving it.
    CanvasFlag(usize, canvas_list::Flag),
    CanvasListHover(Option<usize>),
    /// The layers list's groups opened or folded.
    GroupsOpen(bool),
    CanvasListLeave(usize),
    /// A track's header handle (drag: its height; double click: its own again; see `heights`).
    TrackHeight(u64, heights::HeightMsg),
    /// An automation strip's, by track (the canvas' lane's own: `auto_strip::CANVAS`).
    Autos(u64, auto_strip::AutoMsg),
    /// The performance panel.
    Perf(perf::PerfMsg),
    Wall(wall::WallMsg),
    /// The audio loop dialog (see `loop_dialog`).
    Loop(loop_dialog::LoopMsg),
    /// The pointer on or off the toolbar's add button or its menu, or the button pressed (see
    /// `add_hover`).
    AddHover(add_hover::AddHoverMsg),
    /// The pointer came over this track's header or lane, or over none (see `track_heads`).
    TrackHover(Option<u64>),
    /// The projects as tiles: the dropdown and the welcome screen.
    Gallery(gallery::GalleryMsg),
    /// A control's automation menu, its recording helper and curve editor.
    Move(movement::MoveMsg),
    /// A control row's message, with the row it came from (see `autoauto`).
    InRow(autoauto::RowAt, Box<Message>),
    /// A bound control's input (see `bind`).
    Bound(Box<bind::BoundEvent>),
    /// Auto-automate's lane (see `autoauto`).
    Auto(autoauto::AutoMsg),
    /// The dialog of a dropped MIDI file (see `midi_drop`).
    MidiFile(midi_drop::MidiDropMsg),
    /// Bringing tracks over from another project (see `bring`).
    Bring(bring::BringMsg),
    /// The phone link (see `phone`).
    Phone(phone::PhoneMsg),
    /// The settings' tabs and the look & feel (see `look_feel`).
    Look(look_feel::LookMsg),
    /// The editing history: trimming it (see `history`).
    History(history::HistoryMsg),
    /// The history's timeline (see `rewind`).
    Rewind(rewind::RewindMsg),
    /// Session recording and a session's page (see `sessions`, `session_page`).
    Sess(sessions::SessMsg),
}

/// A knob being turned: its normalised travel and undo key.
struct KnobTurn {
    n: f32,
    key: String,
    /// On an automated parameter: the last point this turn wrote (it writes at the playhead).
    last: Option<i64>,
}

pub struct Tangents {
    /// The project's studio, player and file; while the piano room builds or edits its sound,
    /// the room's (see `scoped`).
    pub studio: scoped::Scoped<Studio>,
    pub player: scoped::Scoped<Player>,
    /// The switch of the three (see `scoped::Scope`).
    scope_on: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Ticks the app when another thread has something for it (see `wake`).
    wake: wake::Wake,
    audition: Audition,
    /// The computer keyboard's notes, and what hears those played live (see `live_keys`).
    live: std::sync::Arc<live_keys::LiveKeys>,
    pub view: View,
    pub projects: scoped::Scoped<Projects>,
    last_rev: u64,
    /// The table of stretched loops last handed to the player (see `stretching`).
    stretches_sent: Option<std::sync::Arc<soundcraft_mix::Stretches>>,
    /// Read from the studio at every revision: the active instrument's hand-drawn notes and its
    /// rendered ones (the piano roll's ghosts).
    notes: Vec<NoteKey>,
    ghosts: Vec<NoteKey>,
    /// The canvas: shapes, what is being drawn, their history.
    canvas: canvas::CanvasState,
    hits: Vec<(usize, i64)>,
    pub status: Option<(String, Instant)>,
    /// The keys between the screens' memory (see `nav`).
    pub(crate) nav: nav::Nav,
    drag: Option<roll::Drag>,
    paint: Option<drums::Paint>,
    /// The select tool's drag on the drum grid: moving hits, or a marquee.
    drum_drag: Option<drums::DrumDrag>,
    knob: Option<KnobTurn>,
    /// A mixer fader, pan or panel parameter being moved: its undo key and value (travel, or pan).
    fader: Option<(String, f32)>,
    /// A one-shot's stretch or grain fader being moved: its undo key, canvas mark and travel.
    stretching: Option<(String, u64, f32)>,
    /// The xy pad being dragged: its gesture's key and where the puck is (the sends' travel).
    xy: Option<(String, (f32, f32))>,
    /// A tg- effect's pad held (tg-brick's, tg-tune's two): its gesture, its insert slot and
    /// parameters (across, up), and the puck's place.
    pad_drag: Option<(String, (usize, [&'static str; 2]), (f32, f32))>,
    /// The channel of the effect whose pad `pad_drag` is (the hotspots panel shows several).
    pad_drag_on: Option<crate::model::mix::Channel>,
    /// The last lane point the pad wrote while playing, in samples.
    pad_written: Option<i64>,
    /// A springing pad's drag (see `pad_input_on`): the undo history's length when it began.
    pad_spring: Option<usize>,
    /// tg-noise's lift button held with the mouse: its gesture and the value to put back.
    lift_hold: Option<(String, f32)>,
    /// tg-brick shows its loudness readout (app-wide, in `prefs.json`).
    brick_lufs: bool,
    /// tg-match's analysis or listening under way (see `matching`).
    matching: matching::Matching,
    /// The arrangement's context menu and the modulation pick mode.
    ctx: context::CtxState,
    phys: physics::PhysState,
    /// The meters in the mixer's faders.
    /// (While a mixdown's page is open: its chain's too, see `mastering_panel`.)
    meters: scoped::Scoped<mixer::Meters>,
    lane_drag: Option<lane::LaneDrag>,
    /// The synth instrument's automatable parameters, the ones with automation, and the points of
    /// the lane's parameter (read at every revision).
    lane_params: lane::LaneParams,
    automated: Vec<String>,
    lane_points: Vec<LanePoint>,
    lane_caches: crate::ui::lane::Caches,
    /// The tempo field's text and its typing's undo key.
    tempo_text: String,
    tempo_key: Option<String>,
    /// The unrounded tempo of a drag on the tempo field (its undo key is `tempo_key`).
    tempo_drag: Option<f64>,
    name_text: String,
    /// The inspected track's name while it is typed (see `head_name`).
    head_name: Option<head_name::Typing>,
    /// A project whose delete button was pressed once.
    delete_armed: Option<String>,
    hosted: Vec<Plugin>,
    /// The scanned effect plugins (the effect chooser's second part).
    hosted_fx: Vec<Plugin>,
    /// The engine's own instruments.
    builtin: Vec<Plugin>,
    /// The key held on the gutter, the drum row being previewed.
    held_key: Option<u8>,
    held_row: Option<usize>,
    /// The key panel's scale preview while it plays (see `key_panel`).
    scale_preview: Option<key_panel::Preview>,
    /// Screenshots only: the playhead drawn as if playing there (ticks).
    shot_play: Option<i64>,
    /// Screenshots only: the drum gutter cell drawn as if the pointer were over it.
    shot_hover: Option<(usize, crate::model::drums::GutterZone)>,
    /// Plugins whose state changed in their editor and is still to be stored (see `poll_editor`).
    pending_states: Vec<(TrackId, usize)>,
    /// The session as last seen by `fx_order` (to tell chains put in another order).
    fx_seen: scoped::Scoped<Option<std::sync::Arc<soundcraft_engine::model::Session>>>,
    /// The automation strips (see `auto_strip`).
    autos: auto_strip::Autos,
    roll_caches: piano_roll::Caches,
    /// Each drum track's grid layers, and its hits (the edited one's are also `hits`).
    drum_caches: std::collections::HashMap<TrackId, drum_ui::Caches>,
    all_hits: std::collections::HashMap<TrackId, Vec<(usize, i64)>>,
    /// Micro-timing: the notes' timings as they play, a nudge under way (see `timing`).
    timing: timing::TimingState,
    /// A burst of shift + scroll over a note handle (see `accidentals`).
    accidental: accidentals::AccidentalState,
    /// The audio tracks (read at every revision), each lane's own layers, their files' onsets.
    audio: Vec<crate::audio_tracks::AudioTrack>,
    audio_caches: std::collections::HashMap<TrackId, crate::ui::audio_lane::Caches>,
    onsets: std::collections::HashMap<soundcraft_engine::model::SourceId, Vec<usize>>,
    /// The multitrack takes' channels, by track (see `multitrack`).
    stacks: std::collections::HashMap<TrackId, multitrack::Stack>,
    audio_drag: Option<audio::AudioDrag>,
    /// Recording: the helper, the input, a take on its way.
    rec: record::RecState,
    roll_rec: roll_record::RollRec,
    /// Notes heard in the audio input (see `sing`).
    sing: sing::Sing,
    take_drag: roll_take::TakeDrag,
    part_drag: Option<parts::PartDrag>,
    /// The pass of each long part the roll shows (see `parts`).
    part_pages: std::collections::HashMap<TrackId, i64>,
    /// While playing, the arrangement's pass heard: the long parts show it as it sounds (see
    /// `parts::follow_parts`).
    part_heard: Option<i64>,
    margin: margin::MarginState,
    /// Playing in the canvas' margin (see `margin_play`).
    mplay: margin_play::MarginPlay,
    tips: tips::Tips,
    /// MIDI out: the shared table, the sender, the ports.
    midi: midi::MidiState,
    /// "midi out" devices: their files, the parameter sends (see `device`).
    pub(crate) gear: device::DeviceUi,
    /// "connected devices" and the devices on the MIDI interfaces (see `rig`).
    pub(crate) rig: rig::RigState,
    /// The chord field's table and what it was told (see `chords`).
    chords: chords::ChordState,
    /// The export and the session record (see `export`).
    export: export::ExportState,
    /// The audio devices chosen, and the systems listed (see `devices`).
    devices: devices::DeviceState,
    /// An extraction of notes from audio under way (see `extract`).
    extract: extract::ExtractState,
    pattern: pattern::PatternState,
    pub(crate) kits: kits::KitsState,
    /// tg-space's spaces (see `space`).
    pub(crate) spaces: space::SpacesState,
    /// tg-chop's samples (see `chop`).
    pub(crate) chop: chop::ChopState,
    /// The device panels' gamepad mapping (see `pad_map`).
    pub(crate) pad_map: pad_map::PadMapState,
    /// A dropped MIDI file's dialog (see `midi_drop`).
    pub(crate) midi_drop: midi_drop::MidiDropState,
    /// Bringing tracks over from another project (see `bring`).
    pub(crate) bring: bring::BringState,
    /// The devices' control panels (see `control_panel`).
    pub(crate) panels: control_panel::PanelsState,
    /// The credits dialog (see `credits`).
    pub(crate) credits: credits::CreditsState,
    /// The setup screen (see `setup_view`).
    pub(crate) setup: setup_view::SetupState,
    /// The 3D object experiment (see `object`).
    pub(crate) object: object::ObjectState,
    pub(crate) pop: pop::PopState,
    /// tg-plate and tg-workshop: what floats, the bench, the user's contraptions.
    pub(crate) contraption: contraption::ContraptionState,
    /// The bug: out or not, how much it dances, what it reflects (see `bug`).
    pub(crate) bug: bug::BugState,
    /// The piano room (see `piano_room`).
    pub(crate) room: piano_room::RoomState,
    /// The phone link (see `phone`).
    pub(crate) phone: phone::PhoneState,
    /// The global modulation matrix's table (see `matrix`).
    pub(crate) matrix: matrix::MatrixState,
    /// The tracks' time warps (see `time_warp`).
    warp: time_warp::WarpState,
    /// The aux solo's hold key (see `aux_solo`).
    aux_hold: aux_solo::AuxHold,
    /// The controllers: their thread, the rows' cells (see `controllers`).
    pub(crate) ctl: controllers::CtlState,
    /// Autorepeat: the suggestion showing, and its settings (see `autorepeat`).
    pub(crate) ar: autorepeat::AutoRepeat,
    /// The performance panel's pointer state (see `perf`).
    pub(crate) perf: perf::PerfUi,
    /// The plugin wall (see `wall`).
    pub(crate) wall: wall::WallUi,
    /// The overload watchdog and its dog in the toolbar (see `watchdog`).
    pub(crate) guard: watchdog::WatchdogUi,
    /// The audio loop dialog (see `loop_dialog`).
    pub(crate) loops: loop_dialog::LoopUi,
    pub(crate) gallery: gallery::Gallery,
    pub(crate) movement: movement::MoveUi,
    /// Auto-automate's lane (see `autoauto`).
    pub(crate) auto: autoauto::AutoState,
    /// A bound control held (see `bind`).
    pub(crate) bind: bind::BindState,
    /// Song parts: a chord take, the part playing (see `sections`).
    pub(crate) sections: sections::SectionState,
    /// The events lane's memory (see `events`).
    pub(crate) events: events::EventsState,
    /// The windows, and the matrix window's own state (see `matrix_window`).
    pub(crate) mx: matrix_window::MatrixUi,
    /// The super matrix window (see `super_matrix`).
    pub(crate) super_ui: super_matrix::SuperUi,
    /// The toolbar's add menu opening on hover (see `add_hover`).
    add_hover: add_hover::AddHover,
    /// The track headers' controls, shown under the pointer (see `track_heads`).
    pub(crate) heads: track_heads::TrackHeads,
    /// Drum variance: the player's table and what feeds it (see `variance`).
    variance: variance::VarianceState,
    /// The editors' column's height at the last layout (for "fit"; see `zoom`).
    editors_h: std::cell::Cell<f32>,
    /// Whether the tracks under the editor scrolled when last laid out (see `heights`).
    lanes_scroll: std::cell::Cell<bool>,
    /// Room made for the tracks under the canvas (see `fit_lanes`).
    lane_fit: fit_lanes::LaneFit,
    /// Session recording, the open project's sessions, a session's page (see `sessions`).
    pub(crate) sess: sessions::SessState,
    /// Copied notes or hits (see `note_clip`): the app's own clipboard, kept across projects.
    pub(crate) note_clip: Option<note_clip::NoteClip>,
    /// Copied canvas shapes, beside the notes they render (see `shape_clip`).
    pub(crate) shape_clip: Option<shape_clip::ShapeClip>,
    /// Where the copied notes came from, to link what is pasted (see `note_links`).
    pub(crate) link_clip: Option<note_links::Origin>,
    /// Notes or hits dragged to another editor (see `carry`).
    carry: carry::CarryState,
    /// System dialogs may open (never in tests).
    dialogs: bool,
    /// A file is being dragged over the window.
    drop_hover: bool,
    /// The one-shots that keep playing across wraps, shared with the player, and what it was
    /// last told (track, repeats).
    free_run: std::sync::Arc<soundcraft_mix::FreeRun>,
    free_told: Vec<TrackId>,
    /// The piano roll parts the player has been told of (see `parts`).
    parts_told: Vec<TrackId>,
    /// Screenshots only: the pointer as if over this point of a drum track's grid.
    shot_point: Option<(TrackId, iced::Point)>,
    /// The look's palette (from the prefs' theme; see `ui::theme`), and iced's theme made of it.
    palette: theme::Palette,
    theme: Theme,
    /// The look & feel as the prefs keep it, and the settings panel's tab (see `look_feel`).
    look: look_feel::LookState,
    fullscreen: bool,
    shot: Option<Shot>,
    /// The main output's picture behind the window.
    spectrum: spectrum::Spectrum,
    /// Stays true while every `update` so far ran on the thread named "main".
    on_main_thread: bool,
    /// While the system colour panel is open: what it colours (see `settings::ColorPanel`).
    color_panel: Option<settings::ColorPanel>,
    /// The colour picker's custom colours (app-wide, from the prefs).
    custom_colors: crate::ui::palette::Customs,
    /// The editing history's link to the engine's undo (see `history`).
    pub(crate) hist: history::HistLink,
    /// The piano roll instruments' lanes (see `roll_tracks`).
    pub(crate) rolls_ui: roll_tracks::RollsUi,
    /// When upkeep last ran (see `Message::Backstop`).
    pub(crate) last_tick: Option<Instant>,
    /// The last tick at which the transport played or something was played live (see
    /// `Tangents::lively`).
    lively_at: Option<Instant>,
    /// When something was last scrolled, while its thumb still shows (see `scroll_fade`).
    pub(crate) scroll_seen: Option<Instant>,
    /// The last scroll came from the margin right of the panel: the inspector's thumb shows
    /// though the pointer is not over it (until the fade ends).
    pub(crate) scroll_from_margin: bool,
    /// The slide between the welcome and main screens, while it runs (see `slide`).
    pub(crate) slide: Option<slide::Slide>,
    /// A press held in the timeline header (see `loop_region`).
    pub(crate) header: loop_region::HeaderState,
    /// Where the screens' way-back dots were laid out (see `lead`).
    pub(crate) dots: lead::Dots,
    /// The project panel's own state (see `project_panel`).
    pub(crate) pp: project_panel::ProjectPanel,
    pub(crate) todo: todo_pick::TodoPick,
    /// What the last apply changed, lit for a moment.
    pub(crate) lit: Option<lit::Lit>,
    /// The quick tool switch (see `quick_tool`).
    pub(crate) qt: quick_tool::QuickTool,
    /// The last save before quitting failed: the next close quits anyway.
    pub(crate) quit_anyway: bool,
    /// The windowed app locks the project it has open (see `lock`); the lock held now.
    pub(crate) locking: bool,
    pub(crate) lock: Option<crate::lock::Held>,
}

/// Gives the player the studio's session after an edit. While it loops, the loop follows the
/// arrangement: more or fewer bars, or another tempo (the player keeps the playhead on its beat
/// across a tempo change, and wraps on the new bar line from then on).
pub(crate) fn hand_session(player: &Player, studio: &Studio) {
    player.update_session(studio.engine.session_arc());
    if player.is_playing() {
        player.set_bounds(studio.bounds());
    }
}

/// After the arrangement got shorter while playing with the playhead past its new end: the
/// playhead moves a whole number of the new lengths back, to the same place in the bar, so the
/// beat goes on (left alone, the player would wrap to the start at once).
pub(crate) fn keep_the_beat(player: &Player, studio: &Studio) {
    let end = studio.loop_range().1;
    let at = player.position();
    if player.is_playing() && end > 0 && at >= end {
        player.locate(at % end);
    }
}

/// A window's own events, tagged with the window: key presses no widget took (a focused text
/// field keeps its typing), files dragged over it and dropped on it (on the main window they
/// become audio tracks), its moves and resizes.
pub(crate) fn window_event(e: iced::Event, status: iced::event::Status, id: window::Id) -> Option<Message> {
    let m = match e {
        iced::Event::Keyboard(k) if status == iced::event::Status::Ignored => Message::Key(k),
        // A key let go always counts (the computer keyboard's note ends), and so does focus
        // going to another app.
        iced::Event::Keyboard(k @ iced::keyboard::Event::KeyReleased { .. }) => Message::Key(k),
        iced::Event::Window(window::Event::Unfocused) => return Some(Message::Focus(false)),
        iced::Event::Window(window::Event::Focused) => return Some(Message::Focus(true)),
        iced::Event::Window(window::Event::FileHovered(_)) => Message::Audio(audio::AudioMsg::Hover(true)),
        iced::Event::Window(window::Event::FilesHoveredLeft) => Message::Audio(audio::AudioMsg::Hover(false)),
        iced::Event::Window(window::Event::FileDropped(p)) => Message::Audio(audio::AudioMsg::Dropped(p)),
        iced::Event::Window(window::Event::Moved(p)) => Message::Moved(p),
        iced::Event::Window(window::Event::Resized(s)) => Message::Resized(s),
        // Esc a field took: a to-do being edited goes back as it was (see `project_panel`).
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape), .. }) => {
            Message::Project(project_panel::PanelMsg::Escape)
        }
        // A turn some widget took: a scrollbar shows (see `scroll_fade`).
        iced::Event::Mouse(iced::mouse::Event::WheelScrolled { .. }) if status == iced::event::Status::Captured => Message::Scrolled,
        // A drag in the chord panel ends wherever the button comes up.
        // (So does a press or drag begun on the peeking panel: see `inspector_tabs`.)
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => Message::Chords(chords::ChordMsg::Panel(chord_panel::PanelMsg::Release)),
        // A press, wherever it lands: one begun on the peeking panel keeps it while held.
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)) => Message::Insp(inspector_tabs::InspMsg::Button(true)),
        _ => return None,
    };
    Some(Message::In(id, Box::new(m)))
}

/// Opens the main window and runs until it closes (the matrix window is a second one, opened
/// from the toolbar; see `matrix_window`). `store`: where projects live (none: nothing is
/// read or written).
pub fn run(store: Option<Store>, plan: Option<Plan>) -> iced::Result {
    let store = std::cell::Cell::new(Some(store));
    let boot = move || {
        let shot = plan.clone().map(Shot::new);
        // A plain launch with somewhere to keep projects starts on the welcome screen.
        let store = store.take().flatten();
        let welcome = shot.is_none() && store.is_some();
        let mut app = if welcome { Tangents::boot_welcome(store) } else { Tangents::boot(store) };
        // The window locks the project it has open (the command line leaves it alone).
        app.locking = shot.is_none() && !crate::isolation::offline();
        app.keep_lock();
        // A first start: the setup screen before the welcome screen (never in screenshots,
        // tests or the look-only instance; see `setup::needs_setup`).
        if welcome && !crate::isolation::offline() && crate::setup::first_start() {
            let _ = app.setup_msg(setup_view::SetupMsg::First);
        }
        app.shot = shot;
        if app.shot.is_none() {
            app.rolls_ui.keys.lock = Some(Box::new(caps_lock::read));
            app.lock_follow(None);
        }
        let mut task = Task::none();
        if let Some(plan) = app.shot.as_ref().map(|s| s.plan.clone()) {
            shots::stage(&mut app, &plan);
            if plan.scene == crate::shot::Scene::Typing {
                task = keys::focus_in(keys::MAIN_ROOT, view::NAME_ID);
            }
        }
        // A daemon opens its windows itself: the main one first, then what boot asked for (as
        // `iced::application` did). Closing it quits (see `CloseRequested`); the matrix window
        // may come and go.
        let (id, open) = window::open(main_window());
        app.mx.main = Some(id);
        let mut task = Some(task);
        (app, open.then(move |_| task.take().unwrap_or_else(Task::none)))
    };
    iced::daemon(boot, Tangents::update, Tangents::view_window)
        .title(|t: &Tangents, id| t.title(id))
        .theme(|t: &Tangents, _| t.theme.clone())
        .style(|_: &Tangents, t| theme::base(t))
        .subscription(Tangents::subscription)
        .run()
}

/// The look-only instance (`look`): a scene staged as the windowed screenshots stage it.
pub(crate) fn stage_scene(app: &mut Tangents, scene: crate::shot::Scene) {
    shots::stage(app, &Plan { path: std::path::PathBuf::new(), scene });
}

/// The look-only instance's `msg=` steps: a few actions by name (false: no such name).
/// `msg=subselect` (see `look_step`).
fn look_subselect(app: &mut Tangents) {
    let _ = app.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
    let Some(i) = app.canvas.shapes.iter().position(|s| !s.is_made() && s.anchors.len() >= 3) else { return };
    let n = app.canvas.shapes[i].anchors.len();
    app.view.shape_sel = vec![i];
    app.view.anchor_sel = None;
    app.view.point_sel = (0..n.div_ceil(2)).map(|a| (i, a)).collect();
}

/// `msg=cut` (see `look_step`).
fn look_cut(app: &mut Tangents) {
    let _ = app.update(Message::SetCanvasTool(crate::state::CanvasTool::Knife));
    let Some((i, (t0, t1, lo, hi))) = app.canvas.shapes.iter().enumerate().find_map(|(i, s)| s.bounds().filter(|_| !s.is_made()).map(|b| (i, b)))
    else {
        return;
    };
    let v = app.canvas_view();
    let (x, y0) = v.to_screen(crate::model::shapes::Pt::new((t0 + t1) / 2.0, hi + 2.0));
    let (_, y1) = v.to_screen(crate::model::shapes::Pt::new((t0 + t1) / 2.0, lo - 2.0));
    // A click of the knife where the shape passes the middle of its span.
    let shown = app.shown_shapes().into_owned();
    let screen = move |q: crate::model::shapes::Pt| v.to_screen(q);
    let Some(p) = crate::model::cut::crossings(&shown[i], (x, y0), (x, y1), screen).first().and_then(|c| crate::model::cut::point_on(&shown[i], *c)) else { return };
    let (px, py) = v.to_screen(p);
    app.view.snap = false;
    app.knife_cut(iced::Point::new(px, py), iced::Point::new(px, py), false);
    let _ = app.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
    app.view.shape_sel = vec![i + 1];
}

/// The look steps for tg-noise (see `look_step`): the instrument chosen, busy, held by a pad, or
/// with its key chooser open.
fn look_noise(app: &mut Tangents, name: &str) -> bool {
    use crate::controls::{Axis, Control, PadInput, Side, StickMode};
    use crate::model::mix::Channel;
    let _ = app.update(Message::Mix(mixer::MixMsg::Tab(Channel::Inst(0))));
    let t = app.studio.synth;
    let _ = app.update(Message::Inst(inst_switch::InstMsg::Pick(t.0, inst_switch::Pos::Noise)));
    if name == "noise-busy" {
        let r = app.studio.action("look", |s, k| {
            for (id, v) in [("level", 0.7), ("color", 0.22), ("focus", 0.16), ("grain", 0.82), ("drop", 0.7), ("pump", 0.45), ("lift", 0.3), ("gate", 1.0), ("width", 0.8)] {
                s.set_param(k, id, v)?;
            }
            Ok(())
        });
        app.report(r);
    }
    if name == "noise-held" {
        let ch = Channel::Inst(0);
        let pad = pad_map::made_up_pad();
        let hub = &app.ctl.controls.hub;
        for (input, v) in [
            (PadInput::Stick { side: Side::Left, axis: Axis::X, mode: StickMode::Position }, 0.2),
            (PadInput::Stick { side: Side::Left, axis: Axis::Y, mode: StickMode::Position }, 0.75),
            (PadInput::Stick { side: Side::Right, axis: Axis::X, mode: StickMode::Position }, 0.92),
            (PadInput::Stick { side: Side::Right, axis: Axis::Y, mode: StickMode::Position }, 0.3),
            (PadInput::Trigger { side: Side::Left }, 0.4),
            (PadInput::Trigger { side: Side::Right }, 0.8),
        ] {
            hub.set(Control::Pad { pad: Some(pad.name.clone()), input }, v);
        }
        app.pad_map.shown = Some(pad);
        if !app.pad_device(ch, pad_map::INST_SLOT).is_some_and(|d| d.armed) {
            let _ = app.update(Message::PadMap(pad_map::PadMapMsg::Toggle(ch, pad_map::INST_SLOT)));
        }
        app.ctl.controls.step(0.0, None);
    }
    if name == "noise-pick" {
        let _ = app.update(Message::Toggle(crate::state::Popup::NoiseKey(Channel::Inst(0))));
    }
    true
}

/// The settings' look steps: `settings-tab:<audio|look|help>`, `settings-tldr:<id>` (a long
/// explanation unfolded: see `settings_panel::tldr`), `settings-type` (the typography group
/// unfolded). `None` if `name` is none of them; false if it does not read.
fn settings_step(app: &mut Tangents, name: &str) -> Option<bool> {
    if let Some(t) = name.strip_prefix("settings-tab:") {
        let t = match t {
            "audio" => look_feel::SettingsTab::AudioMidi,
            "look" => look_feel::SettingsTab::LookFeel,
            "help" => look_feel::SettingsTab::HelpCredits,
            _ => return Some(false),
        };
        app.look_msg(look_feel::LookMsg::Tab(t));
        return Some(true);
    }
    if let Some(id) = name.strip_prefix("settings-tldr:") {
        let Some(id) = app.tldrs().into_iter().find(|t| *t == id) else { return Some(false) };
        app.look_msg(look_feel::LookMsg::Note(id));
        return Some(true);
    }
    if name == "settings-type" {
        app.look_msg(look_feel::LookMsg::TypeFold);
        return Some(true);
    }
    None
}

/// The look steps the modules answer themselves (`None`: none of theirs): the hotspots, note
/// handles, inspector tabs, block chords (a chord dragged onto the canvas, a shape's menu,
/// modulation curves), groups, a physics tangent's curve edited by hand (`bend`), creating a
/// to-do and the ripples (`todo_pick`), the instrument switch's positions, shapes' offset and
/// scale (`xf_panel`), the kit editor.
fn modules_look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    let steps: [fn(&mut Tangents, &str) -> Option<bool>; 19] = [
        watchdog::look_step,
        hotspots::look_step,
        slides::look_step,
        sends::look_step,
        note_handles::look_step,
        inspector_tabs::look_step,
        block_chords::look_step,
        groups::look_step,
        links::look_step,
        note_links::look_step,
        tempo_lock::look_step,
        bend::look_step,
        todo_pick::look_step,
        inst_switch::look_step,
        xf_panel::look_step,
        shape_panel::pulse::look_step,
        setup_view::look_step,
        kits_view::look_step,
        control_panel::look_step,
    ];
    steps.into_iter().find_map(|step| step(app, name))
}

pub(crate) fn look_step(app: &mut Tangents, name: &str) -> bool {
    use crate::controls::{Axis, Control, PadInput, Side, StickMode};
    use crate::model::mix::Channel;
    use crate::state::Popup;
    if name.starts_with("part") {
        return app.look_part(name);
    }
    if let Some(done) = modules_look_step(app, name) {
        return done;
    }
    // Manual micro-timing (`nudge:<hit|note|shape|audio>:<i>:<ms>`) and its marks
    // (`timing-marks:<all|manual|off>`, see `timing`).
    // Auto-automate's lane, made up (see `autoauto`).
    // The arrangement `n` bars long.
    if let Some(n) = name.strip_prefix("bars=").and_then(|n| n.parse::<i64>().ok()) {
        let ok = app.studio.action("bars", |s, k| s.set_bars(k, n)).is_ok();
        app.sync();
        return ok;
    }
    if let Some(done) = app.look_drum_chains(name) {
        return done;
    }
    if let Some(what) = name.strip_prefix("auto:") {
        return app.look_auto(what);
    }
    // An xy pad's automation drawn on it, made up (see `xy_route`).
    if let Some(what) = name.strip_prefix("xy-path:") {
        return app.look_xy_path(what);
    }
    // A take's lane, made up (see `rec_lane`).
    if let Some(what) = name.strip_prefix("rec:") {
        return app.look_rec(what);
    }
    // The chord row, a chord take's lane, parts (see `sections`).
    if let Some(what) = name.strip_prefix("chords:panel") {
        return app.look_chord_panel(what);
    }
    if let Some(what) = name.strip_prefix("chords:") {
        return app.look_chords(what);
    }
    // The key panel (see `key_panel`).
    if let Some(what) = name.strip_prefix("key-panel") {
        return app.look_key_panel(what);
    }
    // The super matrix window (see `super_matrix`).
    if let Some(spec) = name.strip_prefix("super:") {
        return app.look_super(spec);
    }
    if let Some(spec) = name.strip_prefix("nudge:") {
        return app.look_nudge(spec);
    }
    if name == "timing-demo" {
        return app.look_timing_demo();
    }
    if let Some(m) = name.strip_prefix("timing-marks:") {
        let m = match m {
            "all" => crate::model::timing::Marks::All,
            "manual" => crate::model::timing::Marks::Manual,
            "off" => crate::model::timing::Marks::Off,
            _ => return false,
        };
        app.look_msg(look_feel::LookMsg::Marks(m));
        return true;
    }
    // The look in light or dark mode, the typography trial (see `look_type::look_step`).
    if let Some(done) = look_type::look_step(app, name) {
        return done;
    }
    // Made-up matrix rows (each a new curve on the synth's pan), so the toolbar's matrix button
    // shows its connections: `matrix-rows:<n>`, one undo step.
    if let Some(n) = name.strip_prefix("matrix-rows:") {
        let Ok(n) = n.parse::<usize>() else { return false };
        let track = app.studio.synth.0;
        // With parts kept, every other row is tied to the first two of them.
        let parts: Vec<u64> = app.projects.meta.sections.iter().take(2).map(|p| p.id).collect();
        app.edit_matrix("look-rows", |m| {
            for k in 0..n {
                let curve = m.add_curve();
                let target = crate::model::matrix::Target { track, what: crate::model::matrix::What::Pan };
                let Some(id) = m.add_row(crate::model::matrix::Source::Curve { id: curve }, vec![target]) else { break };
                if let Some(r) = m.row_mut(id).filter(|_| k % 2 == 1) {
                    r.parts.clone_from(&parts);
                }
            }
        });
        return true;
    }
    // Made-up matrix rows from the canvas's shapes, each in its shape's instrument's colour
    // (curves where there are no shapes), on the synth's pan: `matrix-shapes:<n>`; and row `i`
    // bypassed: `matrix-off:<i>` (the toolbar's ring of jacks shows both).
    if let Some(n) = name.strip_prefix("matrix-shapes:") {
        let Ok(n) = n.parse::<usize>() else { return false };
        let (track, shapes) = (app.studio.synth.0, app.canvas.shapes.len());
        app.edit_matrix("look-rows", |m| {
            for k in 0..n {
                let source = if shapes > 0 {
                    crate::model::matrix::Source::Shape { index: k % shapes }
                } else {
                    crate::model::matrix::Source::Curve { id: m.add_curve() }
                };
                let target = crate::model::matrix::Target { track, what: crate::model::matrix::What::Pan };
                if m.add_row(source, vec![target]).is_none() {
                    break;
                }
            }
        });
        return true;
    }
    if let Some(i) = name.strip_prefix("matrix-off:") {
        let Some(id) = i.parse::<usize>().ok().and_then(|i| app.projects.meta.matrix.rows.get(i)).map(|r| r.id) else { return false };
        app.edit_matrix("look-off", |m| {
            if let Some(r) = m.row_mut(id) {
                r.enabled = false;
            }
        });
        return true;
    }
    // The settings: a tab, a long explanation unfolded, the typography unfolded.
    if let Some(ok) = settings_step(app, name) {
        return ok;
    }
    // The note colours: a system, a depth (percent), track or note colours (the canvas and the
    // arrangement share the switch; `canvas-colours:` and `arrangement-colours:` are the same).
    if let Some(v) = name.strip_prefix("note-colours:") {
        let Some(s) = crate::model::note_colour::System::parse(v) else { return false };
        app.look_msg(look_feel::LookMsg::System(s));
        return true;
    }
    if let Some(v) = name.strip_prefix("note-depth:") {
        let Ok(d) = v.parse::<u8>() else { return false };
        app.look_msg(look_feel::LookMsg::Depth(f32::from(d.min(100)) / 100.0));
        return true;
    }
    if let Some(v) = ["colour-by:", "canvas-colours:", "arrangement-colours:"].iter().find_map(|p| name.strip_prefix(p)) {
        let Some(by) = crate::model::note_colour::ColourBy::parse(v) else { return false };
        app.look_msg(look_feel::LookMsg::By(by));
        return true;
    }
    if let Some(r) = name.strip_prefix("picker:") {
        let Some(role) = look_role(r) else { return false };
        app.look_msg(look_feel::LookMsg::Open(role));
        return true;
    }
    if let Some(g) = name.strip_prefix("gradient:") {
        let Some(g) = crate::ui::room3d::Gradient::from_label(g) else { return false };
        app.look_msg(look_feel::LookMsg::Gradient(g));
        return true;
    }
    if let Some((r, c)) = name.strip_prefix("colour:").and_then(|s| s.split_once(':')) {
        let (Some(role), Some(c)) = (look_role(r), crate::ui::palette::parse_hex(c)) else { return false };
        app.look_msg(look_feel::LookMsg::Swatch(role, c));
        return true;
    }
    // A canvas instrument's toggle in the list (`lock:<i>`, `hide:<i>`, `mute:<i>`, `solo:<i>`),
    // and the pointer on its row (`list-hover:<i>`).
    for (p, f) in [("lock:", canvas_list::Flag::Lock), ("hide:", canvas_list::Flag::Hide), ("mute:", canvas_list::Flag::Mute), ("solo:", canvas_list::Flag::Solo)] {
        if let Some(i) = name.strip_prefix(p) {
            let Ok(i) = i.parse::<usize>() else { return false };
            let _ = app.update(Message::CanvasFlag(i, f));
            return true;
        }
    }
    // The automation strips' (see `auto_strip::autos_look`).
    if let Some(ok) = app.autos_look(name) {
        return ok;
    }
    // Track i's height (the lanes under the editor, top to bottom) set by hand: `height:<i>:<px>`.
    if let Some((i, h)) = name.strip_prefix("height:").and_then(|s| s.split_once(':')) {
        let (Ok(i), Ok(h)) = (i.parse::<usize>(), h.parse::<f32>()) else { return false };
        let Some(t) = app.lane_tracks().get(i).copied() else { return false };
        app.set_track_height(t, Some(h));
        return true;
    }
    if let Some(i) = name.strip_prefix("list-hover:") {
        let Ok(i) = i.parse::<usize>() else { return false };
        let _ = app.update(Message::CanvasListHover(Some(i)));
        return true;
    }
    // The first canvas shape of a kind selected (its panel): `select-kind:<line|curve|wave|brush>`
    // (a wave drawn first where there is none); `select-all`: every shape.
    // Physics tangents (see `physics::look_step`).
    if physics::look_step(app, name) {
        return true;
    }
    if let Some(k) = name.strip_prefix("select-kind:") {
        return tips::look_select_kind(app, k);
    }
    if name == "select-all" {
        let _ = app.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
        app.view.shape_sel = (0..app.canvas.shapes.len()).collect();
        return true;
    }
    // A canvas tool by name (`tool:brush`, `tool:knife` …).
    if let Some(t) = name.strip_prefix("tool:") {
        let Some(&(t, _, _)) = crate::state::CANVAS_TOOLS.iter().find(|c| c.1.split(' ').next() == Some(t)) else { return false };
        let _ = app.update(Message::SetCanvasTool(t));
        return true;
    }
    // The piano roll or the canvas above the drums.
    if let Some(e) = name.strip_prefix("editor:") {
        let e = match e {
            "roll" => crate::state::Editor::Roll,
            "canvas" => crate::state::Editor::Canvas,
            _ => return false,
        };
        let _ = app.dispatch(Message::SetEditor(e));
        return true;
    }
    // A gamepad's general control pressed (see `pad_keys`), on the made-up pad.
    if let Some(b) = name.strip_prefix("pad:") {
        use crate::controls::PadButton;
        let button = match b {
            "left" => PadButton::DPadLeft,
            "right" => PadButton::DPadRight,
            "up" => PadButton::DPadUp,
            "down" => PadButton::DPadDown,
            "cross" => PadButton::South,
            "triangle" => PadButton::North,
            "square" => PadButton::West,
            "circle" => PadButton::East,
            _ => return false,
        };
        let pad = app.pad_map.shown.clone().unwrap_or_else(pad_map::made_up_pad).name;
        let _ = app.update(Message::PadKey(pad, button));
        return true;
    }
    let one = match name {
        // Brush strokes with expression (see `brush::look_ink`).
        "ink" => {
            brush::look_ink(app);
            return true;
        }
        // Part of a shape's points subselected (the first shape with three points or more: its
        // first half), the select tool on (see `points`).
        "subselect" => {
            look_subselect(app);
            return true;
        }
        // The knife across the first shape's middle: two pieces, the right one selected.
        "cut" => {
            look_cut(app);
            return true;
        }
        // A line across the whole arrangement, selected (its box's handles over the pitch
        // gutter and the bar buttons).
        "full-width" => {
            let _ = app.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
            let beats = app.studio.total_ticks() as f64 / app.studio.ticks_per_beat().max(1) as f64;
            let mut shapes = app.canvas.shapes.clone();
            // Rising across the middle of the editor's height (in view whatever its zoom).
            let (v, h) = (app.canvas_view(), app.view.roll_size.height);
            let (lo, hi) = (v.to_pt(0.0, h * 0.62).d.round(), v.to_pt(0.0, h * 0.4).d.round());
            let line = vec![crate::model::shapes::Anchor::corner(crate::model::shapes::Pt::new(0.0, lo)), crate::model::shapes::Anchor::corner(crate::model::shapes::Pt::new(beats, hi))];
            shapes.push(crate::model::shapes::Shape::new(app.studio.active, line));
            app.edit_shapes("look", shapes);
            app.view.shape_sel = vec![app.canvas.shapes.len() - 1];
            return true;
        }
        // Three rising lines on the first instrument, the last two selected (the select tool
        // on): to split off to a new track (see `duplicate`); `split-off` does so.
        "split" => {
            let _ = app.dispatch(Message::SetEditor(crate::state::Editor::Canvas));
            let _ = app.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
            let (v, h) = (app.canvas_view(), app.view.roll_size.height);
            let d = |y: f32| v.to_pt(0.0, h * y).d.round();
            let line = |t: f64, a: f32, b: f32| {
                use crate::model::shapes::{Anchor, Pt, Shape};
                Shape::new(0, vec![Anchor::corner(Pt::new(t, d(a))), Anchor::corner(Pt::new(t + 3.0, d(b)))])
            };
            app.edit_shapes("look", vec![line(0.0, 0.7, 0.5), line(4.0, 0.6, 0.3), line(8.0, 0.5, 0.2)]);
            app.view.shape_sel = vec![1, 2];
            return true;
        }
        "split-off" => Message::Ctx(context::CtxMsg::SplitOff(true)),
        // The last shape selected (its panel), the select tool on.
        "select-last" => {
            let _ = app.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
            app.view.shape_sel = app.canvas.shapes.len().checked_sub(1).into_iter().collect();
            return true;
        }
        "fit" => Message::ZoomFit,
        "perf" => Message::Perf(perf::PerfMsg::Toggle),
        "wall" => Message::Wall(wall::WallMsg::Toggle),
        "perf-pad" => Message::Perf(perf::PerfMsg::Add(crate::model::matrix::PerfKind::Pad)),
        "perf-slider" => Message::Perf(perf::PerfMsg::Add(crate::model::matrix::PerfKind::Slider)),
        "phone" => Message::Phone(phone::PhoneMsg::Toggle),
        "matrix" => Message::Matrix(matrix_window::MatrixMsg::Open),
        "super" => Message::Super(super_matrix::SuperMsg::Open),
        // The matrix's picker on its "chords" kind (the chord and part selectors), a new curve
        // and the chord picked; `matrix-pick` alone: every kind.
        "matrix-pick" | "matrix-chords" => {
            use matrix_window::{MatrixMsg, PickMsg, SourcePick};
            let _ = app.update(Message::Matrix(MatrixMsg::Open));
            let _ = app.update(Message::Matrix(MatrixMsg::Pick(PickMsg::Open)));
            if name == "matrix-chords" {
                let chords = Some(matrix::Kind::Chords);
                let _ = app.update(Message::Matrix(MatrixMsg::Pick(PickMsg::Kind(chords))));
                let _ = app.update(Message::Matrix(MatrixMsg::Pick(PickMsg::Source(SourcePick::NewCurve))));
                let t = crate::model::matrix::Target { track: 0, what: crate::model::matrix::What::Chord };
                let _ = app.update(Message::Matrix(MatrixMsg::Pick(PickMsg::Target(t))));
            }
            return true;
        }
        "settings" => Message::Toggle(Popup::Settings),
        // The credits (`credits-crates`: the crates' list unfolded).
        "credits" => Message::Credits(credits::CreditsMsg::Open),
        "credits-crates" => {
            let _ = app.update(Message::Credits(credits::CreditsMsg::Open));
            Message::Credits(credits::CreditsMsg::Crates)
        }
        "projects" => Message::Toggle(Popup::Projects),
        "add" => Message::Toggle(Popup::Add),
        "export" => Message::Toggle(Popup::Export),
        // The mixdown of a part or a structure (`chords:panel:parts` makes some).
        "export-part" | "export-structure" => {
            let _ = app.update(Message::Toggle(Popup::Export));
            Message::Export(export::ExportMsg::What(if name == "export-part" { export::What::Part } else { export::What::Structure }))
        }
        "history" => Message::History(history::HistoryMsg::ToggleTrim),
        // The history's timeline (the clock).
        "timeline" => Message::Rewind(rewind::RewindMsg::Toggle),
        // A made-up history: steps, an undo back and a fork from there (see `rewind`).
        "history-fork" => {
            rewind::made_up_history(app);
            return true;
        }
        // So, with two mixdowns on it: one there, one whose file is gone (see `made_up_mixdowns`).
        "mixdowns" => return rewind::made_up_mixdowns(app),
        "add-roll" => Message::AddRollTrack,
        // A piano roll instrument with a few notes, a chord chosen (V), its override section
        // open: its chord role, and where its notes sound drawn faintly beside them.
        "roll-chords" => {
            let _ = app.update(Message::AddRollTrack);
            let Some(r) = app.studio.roll_tracks().last().copied() else { return false };
            let q = app.studio.ticks_per_beat();
            let notes: Vec<_> = [(0, 48), (q, 52), (2 * q, 55), (3 * q, 60), (4 * q, 53), (6 * q, 57)]
                .iter()
                .map(|&(start, pitch)| (crate::model::notes::NoteKey { pitch, start, length: q }, 100))
                .collect();
            let res = app.studio.action("look", |s, k| s.add_hand_notes(k, r.clip, &notes));
            app.report(res);
            app.sync();
            let _ = app.update(Message::Chords(chords::ChordMsg::Pick(Some((4, crate::model::chords::Kind::Triad)))));
            app.view.head_open = Some(crate::state::HeadPanel::Overrides);
            app.view.shape_sel.clear();
            return true;
        }
        // The drum pads' hit marks (see `pad_glow`): shown playing just after bar 2's second
        // beat, the drums inspected.
        "pad-hits" => {
            app.shot_play = Some(app.studio.ticks_per_bar() + app.studio.ticks_per_beat() + 40);
            Message::Mix(mixer::MixMsg::Tab(Channel::Drums))
        }
        // The inspector on the drums, on main.
        "tab:drums" => Message::Mix(mixer::MixMsg::Tab(Channel::Drums)),
        "tab:main" => Message::Mix(mixer::MixMsg::Tab(Channel::Main)),
        // The inspected track's head: one of its switch's panels open (see `head_switch`).
        "head:overrides" | "head:variance" | "head:pattern" => {
            app.view.head_open = Some(match name {
                "head:overrides" => crate::state::HeadPanel::Overrides,
                "head:variance" => crate::state::HeadPanel::Variance,
                _ => crate::state::HeadPanel::Pattern,
            });
            return true;
        }
        // The drums inspected, midi out on, on a made-up port (never opened).
        "midi-out:drums" => {
            let t = app.studio.drums;
            app.midi_step(t, "look", |m| {
                m.out = true;
                m.port = Some("look port".into());
            });
            Message::Mix(mixer::MixMsg::Tab(Channel::Drums))
        }
        // The drums inspected, their variance panel open.
        "variance-open" => {
            app.view.head_open = Some(crate::state::HeadPanel::Variance);
            Message::Mix(mixer::MixMsg::Tab(Channel::Drums))
        }
        // Main's aux solo switched on (see `aux_solo`).
        "aux-solo" => Message::Mix(mixer::MixMsg::AuxSolo(crate::ui::switch::SwitchInput::Press)),
        // The synth's drawn notes moved to a piano roll track of their own.
        "move-notes" => Message::MoveHandNotes(app.studio.synth.0),
        // Every drum, audio and piano roll lane folded to its one line.
        "fold-all" => {
            app.view.folded_drums = app.studio.drum_tracks().iter().map(|d| d.track.0).collect();
            app.view.folded_audio = app.studio.audio_tracks().iter().map(|a| a.track.0).collect();
            app.rolls_ui.folded = app.studio.roll_tracks().iter().map(|r| r.track.0).collect();
            return true;
        }
        "escape" => Message::Dismiss,
        // Full screen (the app's flag; the look has no real window).
        "fullscreen" => Message::Fullscreen,
        "play" => Message::TogglePlay,
        // Sessions: armed; recording 1:23 (made up) on its third pass; a made-up finished one
        // in the project; the toolbar's list; the newest one's page.
        "session-arm" => return app.look_session(None),
        "session-rec" => return app.look_session(Some((83.0, 3))),
        // (`-old`: with its mastering recorded in; `-limited`: its peaks were.)
        "session-made" => return app.look_session_made(true, false),
        "session-made-old" => return app.look_session_made(false, false),
        "session-made-limited" => return app.look_session_made(true, true),
        // A mixdown's mastering panel folded or open; main's two sections with an effect in each.
        // (`-plate`: tg-plate added to it.)
        "session-mastering-fold" | "session-mastering-plate" => return app.look_mastering(name),
        "main-sections" => return app.look_main_sections(),
        "project-panel" => return app.look_project_panel(),
        // The 3D object experiment (see `object::look_object`).
        "object-section" | "object" => return app.look_object(name),
        // tg-pop and its floating contraption (see `pop::look_pop`).
        "pop" | "pop-open" | "pop-wood" => return app.look_pop(name),
        // tg-plate and tg-workshop (see `contraption::look_contraption`).
        _ if name.starts_with("plate") || name.starts_with("workshop") => return app.look_contraption(name),
        // The piano room (see `piano_room::look_room`).
        _ if name.starts_with("piano-room") => return app.look_room(name),
        // The bug (see `bug::look_bug`).
        "bug" => return app.look_bug(None),
        _ if name.starts_with("bug-dance:") => return app.look_bug_dance(&name["bug-dance:".len()..]),
        _ if name.starts_with("bug:") => return app.look_bug(Some(&name["bug:".len()..])),
        _ if name.starts_with("object:") => return app.look_object(name),
        // Sessions, stage 2: one unrolled (its page), its arrangement, a lane open, zoomed in.
        "session-unrolled" => return app.look_session_unrolled(),
        "arrangement" | "arr-lane" | "arr-zoom-in" | "arr-loop" => return app.look_arrangement(name),
        "session-export" | "session-head" | "session-loop" | "session-todo" | "session-todos" => return app.look_session_page(name),
        _ if name.starts_with("session-style:") || name.starts_with("session-zoom:") => return app.look_session_page(name),
        "sessions" => Message::Toggle(Popup::Sessions),
        // Copy and paste, a drag across editors (see `note_clip`, `carry`): the first bar's
        // hits selected and copied, four bars, the playhead in bar 3; a paste; a hit dragged
        // over a second drum track (the ghost).
        "paste-setup" => return app.look_paste_setup(),
        // Autorepeat (see `autorepeat::look_autorepeat`): `autorepeat:<drums|canvas|roll|tab>`.
        _ if name.starts_with("autorepeat:") => return app.look_autorepeat(&name["autorepeat:".len()..]),
        // The canvas' play strip (see `margin_play::look_strip`): `strip:<play|rounds|kept>`.
        _ if name.starts_with("sing:") => return app.look_sing(&name["sing:".len()..]),
        _ if name.starts_with("strip:") => return app.look_strip(&name["strip:".len()..]),
        // Wrap-around drawing (see `wrap_draw::look_wrap`): `wrap:<draw|done>`.
        _ if name.starts_with("wrap:") => return app.look_wrap(&name["wrap:".len()..]),
        "paste" => Message::Paste,
        "carry-ghost" => return app.look_carry_ghost(),
        "session-page" => {
            let Some(id) = app.sess.listed.last().map(|m| m.id.clone()) else { return false };
            Message::Sess(sessions::SessMsg::Open(id))
        }
        // The welcome screen as at start (the open project saved and left), and fake projects.
        "welcome" => {
            let _ = app.update(Message::Gallery(gallery::GalleryMsg::Close));
            app.welcome_as_at_start();
            return true;
        }
        // The welcome screen's filter typed (`filter:` alone: open, empty).
        f if f.starts_with("filter:") => Message::Gallery(gallery::GalleryMsg::Filter(f["filter:".len()..].into())),
        m if m.starts_with("move-") => return app.look_movement(m),
        // The welcome wordmark: its gradient at a phase (seconds), a handle moved by (dx, dy)
        // design units.
        // The welcome screen's glow pad at (x, y), each -1 … 1 (0,0: the centre, no glow).
        g if g.starts_with("glowpad:") => {
            let v: Vec<f32> = g["glowpad:".len()..].split(',').filter_map(|x| x.trim().parse().ok()).collect();
            let [x, y] = v[..] else { return false };
            app.look.prefs.glow = crate::model::theme::GlowPos::of(x, y);
            return true;
        }
        g if g.starts_with("glow:") => {
            let Ok(s) = g["glow:".len()..].parse::<f32>() else { return false };
            app.gallery.mark.set_phase(s);
            return true;
        }
        b if b.starts_with("bend:") => {
            let v: Vec<f32> = b["bend:".len()..].split(',').filter_map(|x| x.trim().parse().ok()).collect();
            let [i, dx, dy] = v[..] else { return false };
            let i = i as usize;
            if i >= crate::ui::wordmark::HANDLES.len() {
                return false;
            }
            let at = crate::ui::wordmark::handle_at(&app.gallery.mark.bend, i);
            app.gallery.mark.bend(crate::ui::wordmark::Moved { handle: i, to: (at.0 + dx, at.1 + dy) });
            return true;
        }
        // The welcome ↔ main slide held part way: `slide:<welcome|main>:<0..1>`.
        sl if sl.starts_with("slide:") => {
            let mut it = sl["slide:".len()..].split(':');
            let toward = match it.next() {
                Some("welcome") => slide::Toward::Welcome,
                Some("main") => slide::Toward::Main,
                Some("room") => slide::Toward::Room,
                // The room's first entrance (see `entrance`), whether or not it has been seen.
                Some("room-first") => return app.look_entrance(it.next()),
                Some("room-back") => slide::Toward::RoomBack,
                Some("room-main") => slide::Toward::RoomMain,
                _ => return false,
            };
            let Some(share) = it.next().and_then(|x| x.parse::<f32>().ok()) else { return false };
            app.freeze_slide(toward, share);
            return true;
        }
        // The toolbar's squiggle: to the welcome screen (sliding).
        "home" => Message::Gallery(gallery::GalleryMsg::Home),
        "welcome-back" => {
            app.show_welcome(true);
            return true;
        }
        // Bringing tracks over: the chooser, a project opened by name, a survey run here (the
        // look runs no tasks).
        "bring:versions" | "bring:projects" => Message::Bring(bring::BringMsg::Choose(name == "bring:versions")),
        b if b.starts_with("open:") || b.starts_with("bring-from:") => {
            let (verb, want) = b.split_once(':').unwrap_or_default();
            let Some(store) = app.projects.store.clone() else { return false };
            let Some(id) = store.list().into_iter().find(|p| p.name == want).map(|p| p.id) else { return false };
            if verb == "open" {
                Message::OpenProject(id)
            } else {
                return app.look_bring(&id);
            }
        }
        // An extraction from an audio track, run to its end: `extract:<track>:<melody|bass|drums>`.
        b if b.starts_with("extract:") => return app.look_extract(&b["extract:".len()..]),
        // A custom kit whose kick has three variations, its panel showing them.
        "variations" => return app.look_variations(),
        "fixtures" => {
            let r = gallery::fixtures::make(app);
            app.report(r);
            return true;
        }
        // As many more of them (`fixtures-many:120`).
        f if f.starts_with("fixtures-many:") => {
            let Ok(n) = f["fixtures-many:".len()..].parse() else { return false };
            let r = gallery::fixtures::many(app, n);
            app.report(r);
            return true;
        }
        // Multitrack recording (see `multitrack`): the helper, a take recording, a kept take.
        "multi-rec" | "multi-live" | "multi" | "multi-mixer" | "multi-chop" => return app.look_multi(name),
        // The loop dialog on a dropped file (a made-up beat at 124 bpm), analysed, its loops
        // suggested; or on the audio track made from it, its loop marked.
        "loop-drop" | "loop-track" => return app.look_loop(name == "loop-track"),
        // An audio track with its recording helper open.
        "rec" => {
            let _ = app.update(Message::AddAudio);
            let Some(t) = app.audio.last().map(|x| x.track.0) else { return false };
            Message::Rec(record::RecMsg::Toggle(t))
        }
        // The main channel's effects with tg-space or tg-dub on, and its popover open.
        "space" | "dub" | "space-pick" | "dub-mode" | "brick" | "brick-premium" | "tune" | "match" => {
            let id = match name {
                "brick" | "brick-premium" => "tg-brick",
                "tune" => "tg-tune",
                "match" => "tg-match",
                n if n.starts_with("space") => "tg-space",
                _ => "tg-dub",
            };
            let _ = app.update(Message::Mix(mixer::MixMsg::Tab(Channel::Main)));
            let _ = app.update(Message::Mix(mixer::MixMsg::AddFx(id.into())));
            let Some(slot) = app.studio.effects(Channel::Main).iter().find(|f| f.plugin == id).map(|f| f.slot) else { return false };
            match name {
                "space-pick" => Message::Toggle(Popup::Space(Channel::Main, slot)),
                "dub-mode" => Message::Toggle(Popup::DubMode(Channel::Main, slot)),
                "brick-premium" => {
                    app.look_brick_premium(slot);
                    return true;
                }
                // tg-match with a reference and a mix analysed.
                "match" => {
                    app.look_match(slot);
                    return true;
                }
                _ => return true,
            }
        }
        // The synth's effects with tg-duck on (its trace as two bars of kicks leave it), and
        // its "ducked by" chooser open.
        // Two more tg-ducks on the synth (the third does not duck, and says so).
        // The synth sending to a MIDI device with its parameters by name (the dataset's minilogue
        // xd), its chooser open; the drums on the TR-8S's notes.
        "device" | "device-pick" | "device-drums" => {
            let drums = name == "device-drums";
            let ch = if drums { Channel::Drums } else { Channel::Inst(0) };
            let _ = app.update(Message::Mix(mixer::MixMsg::Tab(ch)));
            let Some(t) = app.studio.channel_track(ch) else { return false };
            let (maker, device) = if drums { ("Roland", "TR-8S") } else { ("KORG", "minilogue xd") };
            if !app.look_device(t, maker, device, name == "device-pick") {
                return false;
            }
            if drums {
                app.device_msg(device::DeviceMsg::DeviceNotes(t.0));
            }
            return true;
        }
        // "connected devices" with a minilogue xd on the look's port (channel 3), sent to by
        // the synth, and a generic box on an interface that is not there.
        // The picture behind the window in a style, showing the test signal.
        v if v.starts_with("visual:") => {
            let Some(style) = crate::model::project::Visual::parse(&v["visual:".len()..]) else { return false };
            app.spectrum.set_style(style);
            let rate = app.studio.engine.session().sample_rate.as_f64() as f32;
            app.spectrum.show(&crate::ui::spectrum::demo_signal(rate, crate::ui::spectrum::FFT_N), rate);
            return true;
        }
        "rig" => {
            let _ = app.update(Message::Mix(mixer::MixMsg::Tab(Channel::Inst(0))));
            let Some(t) = app.studio.channel_track(Channel::Inst(0)) else { return false };
            if !app.look_device(t, "KORG", "minilogue xd", false) {
                return false;
            }
            let id = crate::device_data::DeviceRef { manufacturer: "KORG".into(), device: "minilogue xd".into(), user: false };
            let name = app.rig.rig.add("look port", Some(id));
            for _ in 0..2 {
                app.rig.rig.step_channel("look port", &name, true);
            }
            app.rig.rig.add("studio box", None);
            app.use_rig(t, "look port", &name);
            app.rig.folded = false;
            return true;
        }
        // The project left for a new one and opened again from the store (`install`), as the
        // welcome screen and the projects list open one.
        "reopen" => {
            // Saved into the look's own data folder (a throwaway one unless given).
            let id = app.projects.meta.id.clone();
            app.projects.placeholder = false;
            if app.projects.save(&mut app.studio).is_err() {
                return false;
            }
            // Left for the welcome screen as at start, then opened from it.
            app.welcome_as_at_start();
            // As at start: the welcome screen is all that was ever laid out (no editor size).
            app.view.roll_size = iced::Size::ZERO;
            let _ = app.update(Message::Gallery(gallery::GalleryMsg::Open(id.clone())));
            return app.projects.meta.id == id;
        }
        "duck-more" => {
            let _ = app.update(Message::Mix(mixer::MixMsg::Tab(Channel::Inst(0))));
            for _ in 0..2 {
                let _ = app.update(Message::Mix(mixer::MixMsg::AddFx("tg-duck".into())));
            }
            return true;
        }
        // A chain of three on the synth (saturator, eq 1-band, phaser), all folded: to drag
        // into another order (see `fx_order`).
        "fx-chain" => {
            let _ = app.update(Message::Mix(mixer::MixMsg::Tab(Channel::Inst(0))));
            for id in ["saturator", "eq_1band", "phaser"] {
                let _ = app.update(Message::Mix(mixer::MixMsg::AddFx(id.into())));
            }
            app.view.fx_open.clear();
            return true;
        }
        // The synth's effects with tg-chop on; busy: its pads off centre, a 1/16 repeat
        // playing (made up) and its left slot held; gate: so, the right pad up (the gate);
        // sends: so, the right pad in its last fifth down (the phaser, the sends cranked).
        "chop" | "chop-busy" | "chop-gate" | "chop-sends" => {
            let ch = Channel::Inst(0);
            let _ = app.update(Message::Mix(mixer::MixMsg::Tab(ch)));
            if !app.studio.effects(ch).iter().any(|f| f.plugin == "tg-chop") {
                let _ = app.update(Message::Mix(mixer::MixMsg::AddFx("tg-chop".into())));
            }
            let Some(slot) = app.studio.effects(ch).iter().find(|f| f.plugin == "tg-chop").map(|f| f.slot) else { return false };
            if name != "chop" {
                let shape = match name {
                    "chop-gate" => 0.6,
                    "chop-sends" => -0.95,
                    _ => -0.4,
                };
                let r = app.studio.action("look", |s, k| {
                    for (id, v) in [("repeat", -0.5), ("shift", -0.3), ("pitch", 5.0), ("shape", shape), ("lowpass", 0.35), ("left_trim", -4.5)] {
                        s.set_fx_param(k, ch, slot, id, v)?;
                    }
                    Ok(())
                });
                app.report(r);
                if let Some(t) = app.studio.channel_track(ch) {
                    let reading = soundcraft_dsp::ChopReading { repeat: Some("1/16"), phase: 0.4, shift: -2, sounding: [true, false] };
                    app.meters.fx.chops.insert(t, (slot, reading));
                    app.meters.frozen = true;
                }
                let _ = app.update(Message::Chop(chop::ChopMsg::Hold(ch, slot, 0, true)));
                app.crank_tick();
            }
            return true;
        }
        // tg-stack on main (its panel in view at any size), open; busy: pushed hard,
        // scooped, on the 2×15 ribbon, well worn, the input +12 db, the room feedback on at 8;
        // tuner: its tuner open, reading a made-up e2 4 cents sharp (`-tuned`: an a2 in tune).
        // `stack-wah`, `stack-fuzz`: that pedal on, its pads moved (the fuzz starved into its
        // danger zone); `stack-floor`: both, the fuzz first, the gain at 9.
        "stack" | "stack-busy" | "stack-tuner" | "stack-tuned" | "stack-wah" | "stack-fuzz" | "stack-floor" => {
            let ch = Channel::Main;
            let _ = app.update(Message::Mix(mixer::MixMsg::Tab(ch)));
            let id = soundcraft_dsp::plugins::stack::STACK_INFO.id;
            if !app.studio.effects(ch).iter().any(|f| f.plugin == id) {
                let _ = app.update(Message::Mix(mixer::MixMsg::AddFx(id.into())));
            }
            let Some(slot) = app.studio.effects(ch).iter().find(|f| f.plugin == id).map(|f| f.slot) else { return false };
            app.view.fx_open = [slot].into();
            if name == "stack-busy" {
                let r = app.studio.action("look", |s, k| {
                    let set = [("master", 0.45), ("normal", 0.85), ("brite", 0.6), ("bass", 0.7), ("mid", 0.25), ("treble", 0.75), ("presence", 0.8)];
                    for (id, v) in set.into_iter().chain([("condition", 0.78), ("cab", 1.0), ("input", 12.0), ("feedback", 1.0), ("feedback_amount", 8.0)]) {
                        s.set_fx_param(k, ch, slot, id, v)?;
                    }
                    Ok(())
                });
                app.report(r);
            }
            if let "stack-wah" | "stack-fuzz" | "stack-floor" = name {
                let wah = [("wah", 1.0), ("wah_sens", 0.7), ("wah_peak", 0.75), ("wah_decay", 0.55), ("wah_start", 0.35), ("wah_mode", 3.0), ("wah_boost", 1.0)];
                let fuzz = [("fuzz", 1.0), ("fuzz_drive", 0.8), ("fuzz_gate", 0.45), ("fuzz_comp", 0.7), ("fuzz_stab", 0.35), ("fuzz_level", 0.4)];
                let both = [("gain", 9.0), ("order", 1.0)];
                let set: Vec<(&str, f32)> = match name {
                    "stack-wah" => wah.to_vec(),
                    "stack-fuzz" => fuzz.to_vec(),
                    _ => wah.into_iter().chain(fuzz).chain(both).collect(),
                };
                let r = app.studio.action("look", |s, k| set.iter().try_for_each(|(id, v)| s.set_fx_param(k, ch, slot, id, *v)));
                app.report(r);
            }
            if let ("stack-tuner" | "stack-tuned", Some(t)) = (name, app.studio.channel_track(ch)) {
                let _ = app.update(Message::Mix(mixer::MixMsg::Tuner(ch, slot)));
                let shown = if name == "stack-tuner" { (40, 4.0) } else { (45, -1.0) };
                let mut tuner = crate::ui::stack::Tuner::default();
                (tuner.slot, tuner.shown) = (slot, Some(shown));
                app.meters.fx.amps.insert(t, tuner);
                app.meters.frozen = true;
            }
            return true;
        }
        // tg-piano on the synth, its panel shown; busy: the filter half shut with some resonance,
        // gated and squeezed, a narrower dynamic range, autotouch pushed.
        "piano" | "piano-busy" => {
            crate::piano_samples::ensure(true);
            let _ = app.update(Message::SetInstrument(Part::Synth, soundcraft_dsp::plugins::piano::PIANO_ID.into()));
            let _ = app.update(Message::Mix(mixer::MixMsg::Tab(Channel::Inst(0))));
            if name == "piano-busy" {
                let r = app.studio.action("look", |s, k| {
                    for (id, v) in [("cutoff", 2_400.0), ("resonance", 35.0), ("gate", 40.0), ("compress", 65.0), ("range_lo", 24.0), ("range_hi", 110.0), ("autotouch", 150.0)] {
                        s.set_param(k, id, v)?;
                    }
                    Ok(())
                });
                app.report(r);
            }
            return true;
        }
        // tg-mid on the synth, its panel shown; busy: a string sound, the filter part shut with some
        // resonance, chorus and reverb, a slower attack and longer release; pick: its sound picker
        // open on a search.
        "mid" | "mid-busy" | "mid-pick" => {
            crate::gm_bank::ensure(true);
            let _ = app.update(Message::SetInstrument(Part::Synth, soundcraft_dsp::plugins::mid::MID_ID.into()));
            let _ = app.update(Message::Mix(mixer::MixMsg::Tab(Channel::Inst(0))));
            if name == "mid-busy" {
                let r = app.studio.action("look", |s, k| {
                    let set = [("sound", 48.0), ("cutoff", 3_200.0), ("resonance", 40.0), ("chorus", 55.0), ("reverb", 35.0), ("attack", 45.0)];
                    for (id, v) in set.into_iter().chain([("release", 30.0), ("octave", 1.0), ("fine", -12.0), ("velocity", 70.0), ("level", -4.0)]) {
                        s.set_param(k, id, v)?;
                    }
                    Ok(())
                });
                app.report(r);
            }
            if name == "mid-pick" {
                let r = app.studio.action("look", |s, k| s.set_param(k, "sound", 33.0));
                app.report(r);
                let _ = app.update(Message::Toggle(crate::state::Popup::MidSound));
            }
            return true;
        }
        // The synth's tg-basics (added if the project has none); busy: bands moved, a fifth
        // added, the filters in, compressing (its reduction made up), a chorus.
        // The send side: busy, before the fader at -6 db (shown, the channel side's dot lit; or
        // the channel side shown, the send side's dot lit).
        "basics" | "basics-busy" | "basics-send" | "basics-send-dot" => {
            let ch = Channel::Inst(0);
            let _ = app.update(Message::Mix(mixer::MixMsg::Tab(ch)));
            if !app.studio.effects(ch).iter().any(|f| f.plugin == "tg-basics") {
                let _ = app.update(Message::Mix(mixer::MixMsg::AddFx("tg-basics".into())));
            }
            let Some(slot) = app.studio.effects(ch).iter().find(|f| f.plugin == "tg-basics").map(|f| f.slot) else { return false };
            app.view.fx_open = [slot].into();
            if name == "basics-busy" {
                let r = app.studio.action("look", |s, k| {
                    for (id, v) in [
                        ("highpass", 0.18),
                        ("lowpass", 0.12),
                        ("b1_gain", 3.0),
                        ("b2_gain", -4.5),
                        ("b2_q", 2.2),
                        ("b3_gain", 2.5),
                        ("b4_gain", -2.0),
                        ("b5_on", 1.0),
                        ("b5_freq", 0.62),
                        ("b5_gain", 6.0),
                        ("b5_q", 4.0),
                        ("comp_character", 0.35),
                        ("comp_amount", 0.55),
                        ("mod_depth", 0.4),
                        ("mod_rate", 0.3),
                        ("saturation", 0.35),
                    ] {
                        s.set_fx_param(k, ch, slot, id, v)?;
                    }
                    Ok(())
                });
                app.report(r);
                if let Some(t) = app.studio.channel_track(ch) {
                    let reading = soundcraft_dsp::BasicsReading { gr_db: 6.5, makeup_db: 4.0 };
                    app.meters.fx.basics.insert(t, (slot, reading));
                    app.meters.frozen = true;
                }
            }
            app.look_basics_send(ch, slot, name);
            return true;
        }
        // tg-chop's gamepad icon: armed with no pad (dim); held by a made-up DualSense, its
        // sticks and left trigger moved, the gyro on.
        "chop-pad-armed" | "chop-pad" => {
            let ch = Channel::Inst(0);
            let _ = app.update(Message::Mix(mixer::MixMsg::Tab(ch)));
            if !app.studio.effects(ch).iter().any(|f| f.plugin == "tg-chop") {
                let _ = app.update(Message::Mix(mixer::MixMsg::AddFx("tg-chop".into())));
            }
            let Some(slot) = app.studio.effects(ch).iter().find(|f| f.plugin == "tg-chop").map(|f| f.slot) else { return false };
            if name == "chop-pad" {
                let pad = pad_map::made_up_pad();
                let hub = &app.ctl.controls.hub;
                for (input, v) in [
                    (PadInput::Stick { side: Side::Left, axis: Axis::X, mode: StickMode::Position }, 0.25),
                    (PadInput::Stick { side: Side::Left, axis: Axis::Y, mode: StickMode::Position }, 0.7),
                    (PadInput::Stick { side: Side::Right, axis: Axis::X, mode: StickMode::Position }, 0.8),
                    (PadInput::Trigger { side: Side::Left }, 0.45),
                ] {
                    hub.set(Control::Pad { pad: Some(pad.name.clone()), input }, v);
                }
                app.pad_map.shown = Some(pad);
            }
            if !app.pad_device(ch, slot).is_some_and(|d| d.armed) {
                let _ = app.update(Message::PadMap(pad_map::PadMapMsg::Toggle(ch, slot)));
            }
            if name == "chop-pad" && !app.pad_device(ch, slot).is_some_and(|d| d.gyro) {
                let _ = app.update(Message::PadMap(pad_map::PadMapMsg::Gyro(ch, slot)));
            }
            app.ctl.controls.step(0.0, None);
            return true;
        }
        "noise" | "noise-busy" | "noise-held" | "noise-pick" => return look_noise(app, name),
        _ if name == "events" || name.starts_with("events:") => return events::look::look(app, name),
        "duck" | "duck-pick" => {
            let ch = Channel::Inst(0);
            let _ = app.update(Message::Mix(mixer::MixMsg::Tab(ch)));
            if !app.studio.effects(ch).iter().any(|f| f.plugin == "tg-duck") {
                let _ = app.update(Message::Mix(mixer::MixMsg::AddFx("tg-duck".into())));
            }
            let Some(slot) = app.studio.effects(ch).iter().find(|f| f.plugin == "tg-duck").map(|f| f.slot) else { return false };
            if let Some(t) = app.studio.channel_track(ch) {
                let trace = duck::look_trace(&app.studio, ch, slot);
                app.meters.fx.ducks.insert(t, trace);
                app.meters.frozen = true;
            }
            match name {
                "duck-pick" => Message::Toggle(Popup::DuckSource(ch, slot)),
                _ => return true,
            }
        }
        _ => return false,
    };
    let _ = app.update(one);
    true
}

impl Tangents {
    /// The look-only instance: the main window's id (no window is opened).
    pub(crate) fn set_main_window(&mut self, id: window::Id) {
        self.mx.main = Some(id);
    }

    /// The matrix window's id, while it is open.
    pub(crate) fn matrix_window(&self) -> Option<window::Id> {
        self.mx.window
    }

    pub(crate) fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Changes the look to `p`: installed for everything that draws (canvas caches redraw, see
    /// `theme::generation`) and iced's own theme remade of it.
    pub(crate) fn set_palette(&mut self, p: theme::Palette) {
        self.palette = p;
        theme::install(p);
        self.theme = theme::theme();
    }
}

/// A look & feel colour by its short name (look steps).
fn look_role(name: &str) -> Option<crate::ui::theme_rules::Role> {
    use crate::ui::theme_rules::Role;
    Some(match name {
        "background" => Role::Background,
        "background2" => Role::Background2,
        "panel" => Role::Panel,
        "secondary" | "mixer" => Role::Secondary,
        "accent" => Role::Accent,
        _ => return None,
    })
}

/// The main window, as it always opened.
pub fn main_window() -> window::Settings {
    window::Settings {
        size: Size::new(1280.0, 800.0),
        min_size: Some(Size::new(crate::ui::toolbar::MIN_WINDOW_W, 560.0)),
        // Editors are closed and the project saved before the window goes.
        exit_on_close_request: false,
        // No grey title bar: deep space runs under the traffic lights, and the toolbar sits
        // beside them (`theme::TOOLBAR_TOP`). The title is hidden: it would sit on the
        // transport, and the toolbar shows the project's name.
        #[cfg(target_os = "macos")]
        platform_specific: window::settings::PlatformSpecific { title_hidden: true, titlebar_transparent: true, fullsize_content_view: true },
        icon: window_icon(),
        ..window::Settings::default()
    }
}

/// The window's icon (its title bar and taskbar on Windows and Linux; macOS shows the bundle's),
/// drawn by `app_icon`.
fn window_icon() -> Option<window::Icon> {
    let img = image::load_from_memory(include_bytes!("../../assets/icon-window.png")).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    window::icon::from_rgba(img.into_raw(), w, h).ok()
}

impl Tangents {
    /// The app on the last project of `store` (or a new one).
    /// The app at start on the welcome screen: a stand-in project (not saved) behind it.
    pub fn boot_welcome(store: Option<Store>) -> Tangents {
        let (studio, projects, note) = Projects::placeholder(store);
        let mut app = Tangents::with(studio, projects);
        // A portable or pointed-to folder passed over is said once here too.
        let said: Vec<String> = [crate::portable::notice(), crate::setup::notice(), note].into_iter().flatten().collect();
        if !said.is_empty() {
            app.status = Some((said.join(" · "), Instant::now()));
        }
        app.show_welcome(false);
        app
    }

    pub fn boot(store: Option<Store>) -> Tangents {
        let (studio, projects, note) = Projects::boot(store);
        let mut app = Tangents::with(studio, projects);
        app.apply_chords(false);
        app.resume();
        app.float_again();
        // A portable or pointed-to folder passed over is said once (see `portable`, `setup`).
        let said: Vec<String> = [crate::portable::notice(), crate::setup::notice(), note].into_iter().flatten().collect();
        if !said.is_empty() {
            app.status = Some((said.join(" · "), Instant::now()));
        }
        app
    }

    pub fn with(mut studio: Studio, projects: Projects) -> Tangents {
        // The audio devices chosen on this machine (missing ones fall back to the defaults).
        let (audio_cfg, rate_as_is) = projects.store.as_ref().map(|s| s.prefs()).map(|p| (p.audio, p.device_rate_as_is)).unwrap_or_default();
        let player = devices::open_player(&studio, &audio_cfg, rate_as_is);
        // The project's rate the output was opened for (see `devices::rate_due`).
        let asked_rate = (!rate_as_is).then(|| studio.engine.session().sample_rate.hz());
        // The drum row mutes: one shared pitch filter for the app's life (see `Studio`).
        player.set_note_mutes(studio.note_mutes());
        // The shuffle: one shared amount too.
        player.set_swing(studio.swing_arc());
        // Which track each audition channel reaches: one shared table too.
        player.set_live_targets(studio.live_targets());
        // The click only while a take asks for it (see `record`).
        player.set_click(Some(false));
        // The one-shots that keep playing: one shared set too (see `apply_free_run`).
        let free_run = std::sync::Arc::new(soundcraft_mix::FreeRun::default());
        player.set_free_run(std::sync::Arc::clone(&free_run));
        // Drum variations, written ahead bar by bar (see `variance`).
        let variance = variance::VarianceState::default();
        player.set_variance(std::sync::Arc::clone(&variance.table));
        // The one-shots that time-stretch: the studio's table (see `Studio::set_grains`).
        player.set_grains(studio.grains_arc());
        // Tracks stopped by their play/stop: the studio's table (see `track_stops`).
        player.set_stops(studio.stops_arc());
        // The overload watchdog: told by the callback, read by the toolbar's dog (see `watchdog`).
        let guard = watchdog::WatchdogUi::default();
        player.set_watchdog(std::sync::Arc::clone(&guard.table));
        // Tracks sent to MIDI out and tracks kept silent: one shared table (see `midi`).
        let midi = midi::MidiState::default();
        player.set_midi_out(std::sync::Arc::clone(&midi.out));
        // Instrument tracks re-pitched by the chord field: one shared table (see `chords`).
        // What the main output plays, for session recording, and a session's master played
        // back: one shared tap and one listener (see `sessions`).
        let export_state = export::ExportState::default();
        let sess = sessions::SessState::new(studio.engine.session().sample_rate.hz());
        player.set_session_tap(std::sync::Arc::clone(&sess.tap));
        player.set_listen(std::sync::Arc::clone(&sess.listen));
        // The look: the prefs' theme, installed before anything is drawn.
        let look = look_feel::LookState { prefs: projects.store.as_ref().map(|s| s.prefs().theme).unwrap_or_default(), ..look_feel::LookState::default() };
        let palette = theme::Palette::from_prefs(&look.prefs);
        theme::install(palette);
        crate::ui::note_colour::install(look.prefs.note_colours);
        // The typography (the trial fonts loaded once, if they are there: see `ui::fonts`).
        theme::install_type(look.prefs.typography);
        theme::install_playhead(look.prefs.playhead());
        let custom_colors = crate::ui::palette::customs_from(&projects.store.as_ref().map(|s| s.prefs().custom_colors).unwrap_or_default());
        let mut chord_state = chords::ChordState::default();
        chord_state.open = projects.store.as_ref().is_some_and(|s| chords::open_from_prefs(&s.prefs()));
        chord_state.panel.hover_play = projects.store.as_ref().is_some_and(|s| s.prefs().chords_hover_play);
        let panels = projects.store.as_ref().map(|s| control_panel::PanelsState::load(&s.prefs())).unwrap_or_default();
        let brick_lufs = projects.store.as_ref().is_some_and(|s| s.prefs().brick_lufs);
        let event_prefs = projects.store.as_ref().and_then(|s| s.prefs().events).unwrap_or_default();
        let events_state = events::EventsState::with(event_prefs);
        let matrix_place = projects.store.as_ref().and_then(|s| s.prefs().matrix_window);
        let super_prefs = projects.store.as_ref().map(|s| s.prefs());
        let super_ui = super_matrix::SuperUi::new(&super_prefs.unwrap_or_default());
        let loop_place = projects.store.as_ref().and_then(|s| s.prefs().loop_dialog);
        let ctl = controllers::CtlState::new(projects.store.as_ref().map(|s| s.prefs()).as_ref());
        let ar = autorepeat::AutoRepeat::new(projects.store.as_ref().map(|s| s.prefs()).as_ref());
        player.set_pitch_maps(std::sync::Arc::clone(&chord_state.maps));
        // The MIDI devices, opened once: the instruments play them, the controllers read them
        // through a tap. Tests never open devices, even on a store.
        let devices = projects.store.as_ref().filter(|_| !crate::isolation::offline()).map(|s| s.prefs().midi_inputs_off);
        let audition = Audition::new(&player, devices);
        // Pressed gamepad buttons and keys played on a device tick the app at once (it does not
        // poll for them quickly).
        let wake = wake::Wake::default();
        let waker = wake.waker();
        ctl.controls.hub.set_wake(Some(std::sync::Arc::new(move || waker.ping())));
        // The piano roll's live display hears them too (see `audition::Held`).
        let controls_tap = crate::controls::midi_in::tap(std::sync::Arc::clone(&ctl.controls.hub), std::sync::Arc::clone(audition.feed().ports()));
        // So do the events lane and the canvas, and the computer keyboard is heard by the same
        // (see `live_keys`).
        let ear = std::sync::Arc::new(live_keys::Ear::new(std::sync::Arc::clone(audition.held()), std::sync::Arc::clone(&events_state.log), midi_monitor::sounds(std::sync::Arc::clone(audition.feed().ports()), studio.live_targets(), std::sync::Arc::clone(&chord_state.maps))));
        let live = live_keys::LiveKeys::new(std::sync::Arc::clone(audition.feed()), audition.port(), std::sync::Arc::clone(&ear), wake.waker());
        // And the settings' midi monitor, with what each key comes out as.
        let monitor_tap =
            midi_monitor::tap(std::sync::Arc::clone(&ctl.monitor), std::sync::Arc::clone(audition.feed().ports()), studio.live_targets(), std::sync::Arc::clone(&chord_state.maps));
        let waker = wake.waker();
        // The piano room's piano hears them too while it is there (see `piano_room::sound`).
        let room_link = std::sync::Arc::new(piano_room::sound::RoomLink::default());
        let room_tap = std::sync::Arc::clone(&room_link);
        audition.feed().set_tap(Some(std::sync::Arc::new(move |port: u8, bytes: &[u8]| {
            ear.hear(port, bytes);
            controls_tap(port, bytes);
            monitor_tap(port, bytes);
            room_tap.hear(port, bytes);
            waker.ping();
        })));
        let spectrum =
            spectrum::Spectrum::new(player.scope(), projects.store.as_ref().map_or(crate::model::project::Visual::Spectrum, |s| s.prefs().visual()));
        let hosted = studio.hosted_instruments();
        let kits_state = kits::KitsState::new(projects.store.as_ref().map(|s| s.data()));
        let projects_data = projects.store.as_ref().map(|s| s.data().to_path_buf());
        let hosted_fx = studio.hosted_effects();
        let builtin = studio.builtin_instruments();
        // The piano roll instruments' kind first: the active instrument is one of the canvas'.
        studio.rolls = roll_tracks::rolls_in(&projects.meta.tracks);
        studio.set_active(projects.meta.active);
        let tab = crate::model::mix::Channel::parse(&projects.meta.tab, studio.active);
        let wave_kind = projects.store.as_ref().and_then(|s| s.prefs().wave_kind).unwrap_or_default();
        let prefs = projects.store.as_ref().map(|s| s.prefs());
        let brush_smooth = brush::saved(prefs.as_ref());
        let (brush_expression, brush_tip) = brush::saved_ink(prefs.as_ref());
        let view = View {
            grid: projects.grid(),
            editor: Editor::opened(&projects.meta.editor),
            tab,
            wave_kind,
            brush_smooth,
            brush_expression,
            brush_tip,
            draw_aids: prefs.as_ref().map(|p| p.draw_aids.clone()).unwrap_or_default(),
            // (A kept `tools_layout` is read and ignored: the switcher is down the left only.)
            tab_inst: prefs.as_ref().and_then(|p| p.tab_instrument).unwrap_or_default(),
            wrap_off: prefs.as_ref().is_some_and(|p| p.wrap_draw_off),
            follow_off: prefs.as_ref().is_some_and(|p| p.follow_off),
            ..View::default()
        }
            .with_zoom(projects.meta.zoom)
            .with_home(projects.fresh);
        let canvas = canvas::CanvasState::new(&projects.meta, studio.canvas_mark(), projects.grid());
        let scope_on = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut app = Tangents {
            last_rev: studio.engine.revision,
            stretches_sent: None,
            notes: studio.notes(),
            ghosts: studio.ghosts(),
            canvas,
            hits: studio.drum_hits(),
            tempo_text: fmt_bpm(studio.bpm()),
            name_text: projects.meta.name.clone(),
            head_name: None,
            studio: scoped::Scoped::new(studio, &scope_on),
            player: scoped::Scoped::new(player, &scope_on),
            scope_on: std::sync::Arc::clone(&scope_on),
            wake,
            audition,
            view,
            projects: scoped::Scoped::new(projects, &scope_on),
            status: None,
            nav: nav::Nav::default(),
            drag: None,
            paint: None,
            drum_drag: None,
            knob: None,
            fader: None,
            stretching: None,
            xy: None,
            pad_drag: None,
            pad_drag_on: None,
            pad_written: None,
            pad_spring: None,
            lift_hold: None,
            brick_lufs,
            matching: matching::Matching::default(),
            ctx: context::CtxState::default(),
            phys: physics::PhysState::default(),
            meters: scoped::Scoped::new(mixer::Meters::default(), &scope_on),
            lane_drag: None,
            lane_params: lane::LaneParams::Unavailable(String::new()),
            automated: Vec::new(),
            lane_points: Vec::new(),
            lane_caches: crate::ui::lane::Caches::default(),
            tempo_key: None,
            tempo_drag: None,
            delete_armed: None,
            hosted,
            hosted_fx,
            builtin,
            held_key: None,
            held_row: None,
            scale_preview: None,
            shot_hover: None,
            shot_play: None,
            pending_states: Vec::new(),
            fx_seen: scoped::Scoped::new(None, &scope_on),
            autos: auto_strip::Autos::default(),
            roll_caches: piano_roll::Caches::default(),
            drum_caches: std::collections::HashMap::new(),
            all_hits: std::collections::HashMap::new(),
            timing: timing::TimingState::default(),
            accidental: accidentals::AccidentalState::default(),
            audio: Vec::new(),
            audio_caches: std::collections::HashMap::new(),
            onsets: std::collections::HashMap::new(),
            stacks: std::collections::HashMap::new(),
            audio_drag: None,
            rec: record::RecState::default(),
            header: loop_region::HeaderState::default(),
            roll_rec: roll_record::RollRec::default(),
            sing: sing::Sing::default(),
            take_drag: roll_take::TakeDrag::default(),
            part_drag: None,
            part_pages: std::collections::HashMap::new(),
            part_heard: None,
            margin: margin::MarginState::default(),
            mplay: margin_play::MarginPlay::default(),
            tips: tips::Tips::default(),
            parts_told: Vec::new(),
            midi,
            gear: device::DeviceUi::default(),
            rig: rig::folded_by_default(),
            chords: chord_state,
            export: export_state,
            devices: devices::DeviceState::new(audio_cfg, rate_as_is, asked_rate),
            extract: extract::ExtractState::default(),
            pattern: pattern::PatternState::default(),
            kits: kits_state,
            spaces: space::SpacesState::new(projects_data.as_deref()),
            chop: chop::ChopState::default(),
            pad_map: pad_map::PadMapState::default(),
            midi_drop: midi_drop::MidiDropState::default(),
            bring: bring::BringState::default(),
            panels,
            credits: credits::CreditsState::default(),
            setup: setup_view::SetupState::default(),
            object: object::ObjectState::default(),
            pop: pop::PopState::default(),
            contraption: contraption::ContraptionState::new(projects_data.as_deref(), prefs.as_ref()),
            bug: bug::BugState::new(prefs.as_ref()),
            room: piano_room::RoomState::new(prefs.as_ref(), room_link),
            phone: phone::PhoneState::default(),
            matrix: matrix::MatrixState::default(),
            warp: time_warp::WarpState::default(),
            aux_hold: aux_solo::AuxHold::default(),
            ctl,
            ar,
            perf: perf::PerfUi::default(),
            wall: wall::WallUi::default(),
            guard,
            loops: loop_dialog::LoopUi::new(loop_place),
            gallery: gallery::Gallery::default(),
            movement: movement::MoveUi::default(),
            auto: autoauto::AutoState::default(),
            bind: bind::BindState::default(),
            sections: sections::SectionState::default(),
            live: std::sync::Arc::new(live),
            events: events_state,
            mx: matrix_window::MatrixUi::new(matrix_place),
            super_ui,
            add_hover: add_hover::AddHover::default(),
            heads: track_heads::TrackHeads::default(),
            variance,
            editors_h: std::cell::Cell::new(0.0),
            lanes_scroll: std::cell::Cell::new(false),
            lane_fit: fit_lanes::LaneFit::default(),
            sess,
            note_clip: None,
            shape_clip: None,
            link_clip: None,
            carry: carry::CarryState::default(),
            dialogs: true,
            drop_hover: false,
            free_run,
            free_told: Vec::new(),
            shot_point: None,
            palette,
            look,
            theme: theme::theme(),
            fullscreen: false,
            shot: None,
            color_panel: None,
            custom_colors,
            spectrum,
            on_main_thread: true,
            hist: history::HistLink::default(),
            rolls_ui: roll_tracks::RollsUi::default(),
            last_tick: None,
            lively_at: None,
            scroll_seen: None,
            scroll_from_margin: false,
            slide: None,
            dots: lead::Dots::default(),
            pp: project_panel::ProjectPanel::default(),
            todo: todo_pick::TodoPick::default(),
            lit: None,
            qt: quick_tool::QuickTool::default(),
            quit_anyway: false,
            locking: false,
            lock: None,
        };
        app.canvas.rendered = app.studio.rendered();
        app.read_drum_tracks();
        app.read_audio_tracks();
        app.apply_free_run();
        app.load_device_prefs();
        app.load_rig_prefs();
        app.load_inspector_prefs();
        app.load_midi_prefs();
        app.refresh_lane();
        app.use_kits(false);
        app.use_spaces();
        app.load_chop(true);
        crate::piano_samples::ensure(false);
        crate::gm_bank::ensure(false);
        app.apply_transpose(None);
        app.apply_matrix();
        app.adopt_xf_automation();
        app.attach_history();
        app.sync_rolls();
        // Its code patterns' notes to show, and their passes for the player and a bounce.
        app.read_patterns();
        app.refresh_sessions();
        app
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        self.on_main_thread &= std::thread::current().name() == Some("main");
        if let Message::LiveKey(id, event, done) = message {
            return self.live_key(id, event, done);
        }
        // The main window's own event (a key, a press, a drop: see `window_event`) is the message
        // it wraps, taken out here. Handed on wrapped it came back through this function (see
        // `window_msg`), and all that follows a message ran twice for every key and press.
        let message = match message {
            Message::In(id, m) if self.in_main(id) && !matches!(*m, Message::Resized(_) | Message::Moved(_)) => *m,
            m => m,
        };
        // A row's control: its row noted, and auto-automate's capture (see `autoauto`).
        let message = self.auto_unwrap(message);
        let message = self.lock_lower(message);
        let touch = self.auto_before(&message);
        // The events lane keeps every bound control's change (see `events::curves`).
        let ev_before = self.events_control_before(&message);
        let control = movement::is_control(&message).then(|| message.clone());
        // What may draw a shape (autorepeat waits for it, see `autorepeat`).
        let drawing = matches!(message, Message::Canvas(_) | Message::Enter | Message::Chords(_));
        // The piano room's first entrance: a press or a key skips to its end (see `entrance`).
        if self.entrance_running()
            && matches!(&message, Message::Key(iced::keyboard::Event::KeyPressed { .. }) | Message::Insp(inspector_tabs::InspMsg::Button(true)))
        {
            self.entrance_skip();
            return Task::none();
        }
        // While the screens slide, keys wait (see `slide`).
        if self.sliding() && matches!(&message, Message::Key(iced::keyboard::Event::KeyPressed { .. })) {
            return Task::none();
        }
        let welcomed = self.gallery.welcome.is_some();
        let roomed = self.room.open;
        let screen_before = self.screen();
        // The left button held anywhere in the window: a drag may be under way (see `nav`).
        match &message {
            Message::Insp(inspector_tabs::InspMsg::Button(true)) => self.nav.held = true,
            Message::Chords(chords::ChordMsg::Panel(chord_panel::PanelMsg::Release)) => self.nav.held = false,
            _ => {}
        }
        // Notes typed in the project panel are written before anything else happens (a
        // project left or copied keeps them; see `project_panel`).
        if self.pp.notes_typed.is_some() && !matches!(message, Message::Project(_) | Message::Tick(_) | Message::Backstop(_) | Message::In(..) | Message::Scrolled) {
            self.notes_flush();
        }
        self.note_links_base();
        let length = self.length_now();
        let zoomed = matches!(message, Message::ZoomH(_));
        let task = self.dispatch(message);
        self.slide_follow(welcomed, roomed);
        self.settings_side_follow();
        self.head_name_follow();
        self.heads_follow();
        self.nav_after(screen_before);
        if let Some(m) = &control {
            self.movement_after(m);
        }
        self.auto_after(touch);
        self.events_control_after(ev_before);
        self.note_links_follow();
        self.sync();
        self.autorepeat_follow(drawing);
        self.warp_follow();
        self.timing_follow();
        self.prune_rows();
        self.route_live_input();
        self.roll_live_tick();
        self.keys_follow();
        self.drum_rec_follow();
        self.sing_follow();
        self.strip_follow();
        self.keys_publish();
        self.history_sync();
        self.keep_lock();
        self.feed_variance();
        self.session_after(control.as_ref());
        self.carry_settle(false);
        self.key_panel_follow();
        self.chord_panel_follow(std::time::Instant::now());
        // The super matrix follows what it is attached to (closed with it); its rows and
        // structures play from the chord panel and the lane too, without it.
        let task = Task::batch([task, self.super_follow(Instant::now())]);
        // Room for the tracks under the canvas (see `fit_lanes`).
        self.autos_follow();
        self.lane_fit_follow();
        self.length_follow(&length);
        self.corner_follow(zoomed);
        // Where the controls just applied to are (see `lit`).
        let task = match self.lit_look() {
            Some(look) => Task::batch([task, look]),
            None => task,
        };
        // A lane just opened low in the inspector: scrolled into view (see `autoauto`).
        match self.auto_reveal() {
            Some(reveal) => Task::batch([task, reveal]),
            None => task,
        }
    }

    fn dispatch(&mut self, mut message: Message) -> Task<Message> {
        // A session's page takes escape and play.
        if self.page_takes(&message) {
            return Task::none();
        }
        // The history's timeline takes escape and the up and down keys while open.
        if self.rewind_takes(&message) {
            return Task::none();
        }
        // The key panel takes escape and the up and down keys while open.
        if let Some(task) = self.key_panel_takes(&message) {
            return task;
        }
        // The chord panel takes escape while open.
        if self.chord_panel_takes(&message) {
            return Task::none();
        }
        // tg-mid's sound picker takes the up and down keys while open.
        if let Some(task) = self.mid_takes(&message) {
            return task;
        }
        // The aux solo's automation menu wants main's track: made first if need be.
        let aux_menu = |m: &Message| {
            matches!(bind::bound_in(m).and_then(|e| e.apply.as_deref()), Some(Message::Mix(mixer::MixMsg::AuxSolo(crate::ui::switch::SwitchInput::Context(_)))))
        };
        if aux_menu(&message) && self.studio.main_track().is_none() {
            let r = self.studio.action("main", |s, k| s.track_for_edit(k, crate::model::mix::Channel::Main).map(drop));
            self.report(r);
            // Its target now that main has a track.
            if let Message::Bound(e) = &mut message {
                e.axes = self.aux_solo_target().map(|t| vec![vec![t]]).unwrap_or_default();
            }
        }
        // An automation strip's tab takes the curve tools' and the clipboard's keys.
        if self.autos_takes(&message) {
            return Task::none();
        }
        // A control's right click (its automation menu), and the hand on a modulated control.
        if let Some(task) = self.movement_takes(&message) {
            return task;
        }
        // Pick mode takes a control's press (and what follows it).
        if let Some(task) = self.pick_takes(&message) {
            return task;
        }
        self.handle(message)
    }

    /// A message past the interceptors (the session's page, the history's timeline, a
    /// control's menu, pick mode): what it does.
    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Ctx(m) => return self.ctx_msg(m),
            Message::KeyPanel(m) => return self.key_msg(m),
            Message::MuteKey(m) => return self.mute_key_msg(m),
            Message::HeadName(m) => return self.head_name_msg(m),
            Message::Mid(m) => return self.mid_msg(m),
            Message::Hot(m) => return self.hot_msg(m),
            Message::Insp(m) => return self.insp_msg(m),
            Message::Nav(n) => self.nav_msg(n),
            Message::Info(key) => {
                if !self.view.info_open.remove(key) {
                    self.view.info_open.insert(key);
                }
            }
            Message::Roll(input) => self.roll_input(input),
            Message::Canvas(input) => self.canvas_input(input),
            Message::Drums(input) => self.drum_input(input),
            Message::Lane(input) => self.lane_input(input),
            Message::Scroll(input) => self.scroll_input(input),
            Message::Knob(k) => self.knob(k),
            Message::SynthPad(w, i) => self.synth_pad(w, i),
            Message::NoiseLift(on) => self.noise_lift(on),
            Message::Mix(m) => self.mix(m),
            // A drum header's handle is no edit: no focus.
            Message::OnDrums(_, m) if matches!(*m, Message::TrackHeight(..) | Message::NoteLinks(..) | Message::MuteKey(..) | Message::Ctx(context::CtxMsg::SendNotes(_))) => return self.dispatch(*m),
            Message::OnDrums(t, m) => {
                // A press the grid did not take is only a candidate (see `margin`): no focus.
                if let Message::Drums(crate::ui::drums::DrumInput::Outside { at, dist, shift }) = *m {
                    let start = Message::OnDrums(t, Box::new(Message::Drums(crate::ui::drums::DrumInput::Marquee { at, shift })));
                    self.margin_candidate(margin::Owner::Drums(t), dist, start);
                    return Task::none();
                }
                // Nor is a drag from another editor passing over, or let go on it (see `carry`).
                match *m {
                    Message::Drums(crate::ui::drums::DrumInput::CarryOver { at, window }) => {
                        self.carry_over(carry::Dest::Drums(t), at, window);
                        return Task::none();
                    }
                    Message::Drums(crate::ui::drums::DrumInput::CarryDrop { at, copy }) => {
                        self.carry_drop(carry::Dest::Drums(t), at, copy);
                        return Task::none();
                    }
                    _ => {}
                }
                // Hovering is no edit either.
                if let Message::Drums(crate::ui::drums::DrumInput::Hover(hit)) = *m {
                    self.hover_item(margin::Owner::Drums(t), hit.map(|h| tips::Item::Hit(h.0, h.1)));
                    return Task::none();
                }
                self.focus_drums(soundcraft_engine::model::TrackId(t));
                return self.dispatch(*m);
            }
            Message::Key(event) => {
                self.lock_follow(Some(&event));
                self.repeat_mods(&event);
                // The quick tool switch: its key let go ends it, escape puts it away.
                if self.quick_key_up(&event) {
                    return Task::none();
                }
                if self.qt.phase.is_some()
                    && let iced::keyboard::Event::KeyPressed { key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape), .. } = &event
                {
                    self.quick_escape();
                    return Task::none();
                }
                // The text size, on every screen and over every dialog.
                if let Some(up) = keys::type_size_key(&event) {
                    self.type_msg(look_type::TypeMsg::Size(up));
                    return Task::none();
                }
                // The keys between the screens, on every screen (see `nav`).
                if let Some(n) = nav::nav_key(&event).filter(|_| !self.repeat_holds(&event)) {
                    return self.nav_pressed(n);
                }
                // A key let go ends its note wherever focus went meanwhile.
                // The piano room takes every key while it shows (see `piano_room`).
                if self.room.open {
                    return self.room_key(&event);
                }
                if matches!(event, iced::keyboard::Event::KeyReleased { .. }) {
                    // The aux solo's hold key too (see `aux_solo`).
                    if let Some(m) = self.aux_hold_key(&event).flatten() {
                        return self.update(m);
                    }
                    let _ = self.drum_key(&event);
                    let _ = self.computer_key(&event);
                    return Task::none();
                }
                // The setup screen takes no shortcuts but escape (over the welcome screen too).
                if self.setup.open {
                    if matches!(keys::shortcut(&event), Some(Message::Escape)) {
                        return self.setup_msg(setup_view::SetupMsg::Close);
                    }
                    return Task::none();
                }
                // The welcome screen takes every key.
                if self.gallery.welcome.is_some() {
                    return self.welcome_key(&event);
                }
                // The MIDI import dialog takes no shortcuts but escape (a chooser closes, else
                // it cancels).
                if self.midi_drop.dialog.is_some() {
                    if matches!(keys::shortcut(&event), Some(Message::Escape)) {
                        self.midi_drop_escape();
                    }
                    return Task::none();
                }
                // The loop dialog takes no shortcuts but escape (it cancels).
                if self.loops.dialog.is_some() {
                    if matches!(keys::shortcut(&event), Some(Message::Escape)) {
                        return self.loop_msg(loop_dialog::LoopMsg::Cancel);
                    }
                    return Task::none();
                }
                // The control panels' dialog takes no shortcuts but escape.
                if self.panels.dialog_open() {
                    if matches!(keys::shortcut(&event), Some(Message::Escape)) {
                        self.panel_escape();
                    }
                    return Task::none();
                }
                // The credits take no shortcuts but escape.
                if self.credits.open {
                    if matches!(keys::shortcut(&event), Some(Message::Escape)) {
                        self.credits_msg(credits::CreditsMsg::Close);
                    }
                    return Task::none();
                }
                // The bring dialog takes no shortcuts but escape.
                if self.bring.dialog.is_some() {
                    if matches!(keys::shortcut(&event), Some(Message::Escape)) {
                        self.bring.dialog = None;
                    }
                    return Task::none();
                }
                // The kit editor takes no shortcuts but escape (its choosers close).
                if self.kits.editor.is_some() {
                    if matches!(keys::shortcut(&event), Some(Message::Escape)) {
                        return self.kits_msg(kits::KitMsg::ClosePopup);
                    }
                    return Task::none();
                }
                // Creating a to-do takes every key (the window's top layer has them; esc cancels).
                if self.todo.phase.is_some() {
                    if matches!(keys::shortcut(&event), Some(Message::Escape)) {
                        return self.todo_msg(todo_pick::TodoMsg::Cancel);
                    }
                    return Task::none();
                }
                // The context menu and pick mode take no shortcuts but escape.
                if self.ctx.menu.is_some() || self.ctx.picking.is_some() {
                    // (A mute hotkey's menu waits for the key.)
                    if let Some(task) = self.mute_key_typed(&event) {
                        return task;
                    }
                    match keys::shortcut(&event) {
                        Some(Message::Escape) => {
                            self.ctx_escape();
                        }
                        // The question before a turn with physics (see `the_one`): enter turns.
                        Some(Message::Enter) => {
                            if let Some(context::CtxMenu { kind: context::MenuKind::OneAsk { off }, .. }) = self.ctx.menu {
                                return self.update(Message::Ctx(context::CtxMsg::TheOneAnyway(off)));
                            }
                        }
                        _ => {}
                    }
                    return Task::none();
                }
                // A note key down and a modifier repeating it: no shortcut acts (see `note_repeat`).
                if self.repeat_press(&event).is_some() {
                    return Task::none();
                }
                // The aux solo's hold key (as the switch's control input, see `aux_solo`).
                if let Some(m) = self.aux_hold_key(&event) {
                    return m.map_or_else(Task::none, |m| self.update(m));
                }
                // An armed drum track's home row plays its pads (see `drum_record`), then the
                // computer keyboard takes its keys (see `computer_keys`).
                if self.drum_key(&event).is_some() || self.computer_key(&event).is_some() {
                    return Task::none();
                }
                return match keys::shortcut(&event) {
                    // Keys a text field lets through (tab, cmd d) act only when none has focus.
                    Some(m) if keys::passes_text_fields(&m) => keys::unless_typing(m),
                    Some(m) => self.dispatch(m),
                    None => Task::none(),
                };
            }
            Message::Tick(now) => return self.tick(now),
            Message::Backstop(now) => {
                if self.last_tick.is_none_or(|t| now.saturating_duration_since(t) >= PLAY_TICK) {
                    return self.tick(now);
                }
            }
            Message::Scrolled => self.scrolled(),
            Message::MarginWheel(d) => return self.margin_wheel(d),
            Message::Project(m) => return self.project_panel_msg(m),
            Message::Todo(m) => return self.todo_msg(m),
            Message::Lit(since, found) => self.lit_found(since, &found),
            // (The fx tab's round opened it: the list stays where it is.)
            Message::Unfolded(key) if self.opened_by_round(&key) => {}
            Message::Unfolded(key) => return crate::ui::unfold::reveal(&key),
            Message::Quick(m) => return self.quick_msg(m),
            Message::CloseRequested => return self.close_requested(),
            Message::AddRollTrack => self.add_roll_track(),
            Message::RollRec(m) => {
                self.roll_record(m);
                self.sync();
            }
            Message::RecLane(m) => {
                self.rec_lane_msg(m);
                self.sync();
            }
            Message::RollTake(m) => self.roll_take(m),
            Message::Part(m) => self.part(m),
            Message::MarginPress => return self.margin_press(),
            Message::MarginRelease => self.margin_release(),
            Message::Strip(m) => self.strip_msg(m),
            Message::Sing(m) => {
                self.sing_msg(m);
                self.sync();
            }
            Message::Tip(m) => self.tip_msg(m),
            Message::Phys(m) => self.physics_msg(m),
            Message::Focus(on) => {
                self.view.focused = on;
                // Caps lock may have been pressed while another app was in front.
                self.lock_follow(None);
                if !on {
                    return self.update(Message::KeysRelease);
                }
            }
            Message::KeysRelease => {
                self.quick_lost();
                self.release_computer_keys();
                self.room_release_typed();
                self.strip_release();
                self.release_drum_keys();
                if let Some(m) = self.aux_hold_lost() {
                    return self.update(m);
                }
            }
            Message::MoveHandNotes(t) => self.move_hand_notes(soundcraft_engine::model::TrackId(t)),
            Message::OnRoll(t, m) => self.roll_msg(t, m),
            Message::NoteLinks(t, m) => self.note_link_msg(t, m),
            Message::OpenDataFolder => {
                if let Some(store) = &self.projects.store {
                    let r = open_folder(store.data());
                    self.report(r);
                }
            }
            Message::OpenLogFolder => {
                if let Some(d) = crate::applog::dir() {
                    let r = std::fs::create_dir_all(&d).map_err(|e| e.to_string()).and_then(|()| open_folder(&d));
                    self.report(r);
                }
            }
            Message::Screenshot(s) => return shots::taken(self, &s),
            Message::Midi(m) => self.midi_msg(m),
            Message::Inst(m) => self.inst_msg(m),
            Message::DrumSwitch(m) => self.drum_switch_msg(m),
            Message::Device(m) => self.device_msg(m),
            Message::Rig(m) => self.rig_msg(m),
            Message::Chords(m) => {
                if matches!(m, chords::ChordMsg::Panel(chord_panel::PanelMsg::Release)) {
                    self.peek_button(false);
                }
                self.chord_msg(m)
            }
            Message::Section(m) => return self.section_msg(m),
            Message::Events(m) => self.events_msg(m),
            Message::Export(m) => return self.export_msg(m),
            Message::Devices(m) => return self.devices_msg(m),
            Message::Extract(m) => self.extract_msg(m),
            Message::MidiFile(m) => self.midi_drop_msg(m),
            Message::Bring(m) => return self.bring_msg(m),
            Message::Panel(m) => return self.wiring_msg(m),
            Message::Credits(m) => self.credits_msg(m),
            Message::Setup(m) => return self.setup_msg(m),
            Message::Object(m) => self.object_msg(m),
            Message::Pop(m) => self.pop_msg(m),
            Message::Contraption(m) => self.con_msg(m),
            Message::Bug => self.bug.out = !self.bug.out,
            Message::BugDance(v) => self.bug.dance = v.clamp(0.0, 1.0),
            Message::BugDanceDone => self.keep_bug_dance(),
            Message::Room(m) => return self.room_msg(m),
            Message::PianoHd(i) => self.piano_hd_msg(i),
            Message::Phone(m) => self.phone_msg(m),
            Message::Look(m) => self.look_msg(m),
            Message::History(m) => self.history_msg(m),
            Message::Rewind(m) => return self.rewind_msg(m),
            Message::Sess(m) => return self.sess_msg(m),
            Message::Pattern(m) => self.pattern_msg(m),
            Message::Kits(m) => return self.kits_msg(m),
            Message::Space(m) => return self.space_msg(m),
            Message::Chop(m) => return self.chop_msg(m),
            Message::Match(m) => return self.match_msg(m),
            Message::PadMap(m) => self.pad_map_msg(m),
            Message::Variance(m) => self.variance_msg(m),
            Message::Rec(m) => {
                self.record(m);
                self.sync();
            }
            Message::Audio(m) => {
                let task = self.audio(m);
                self.sync();
                return task;
            }
            Message::DragWindow => return self.main_window_task(window::drag),
            Message::In(id, m) => return self.window_msg(id, *m),
            Message::Moved(_) | Message::Resized(_) => {}
            Message::Matrix(m) => return self.matrix_msg(m),
            Message::Super(m) => return self.super_msg(m),
            Message::Controls(controllers::ControlsMsg::CopyMonitor) => return iced::clipboard::write(self.ctl.monitor.report()),
            Message::Controls(m) => self.controls_msg(m),
            Message::PadKey(pad, button) => return self.pad_key(&pad, button),
            Message::CanvasInst(i) => self.canvas_inst(i),
            Message::CanvasFlag(i, f) => self.canvas_flag(i, f),
            Message::CanvasListHover(i) => self.view.list_hover = i,
            Message::GroupsOpen(on) => self.view.groups_open = on,
            Message::TrackHeight(t, m) => return self.height_msg(t, m),
            Message::Autos(t, m) => return self.autos_msg(t, m),
            Message::CanvasListLeave(i) => {
                if self.view.list_hover == Some(i) {
                    self.view.list_hover = None;
                }
            }
            Message::Perf(m) => self.perf_msg(m),
            Message::Wall(m) => return self.wall_msg(m),
            Message::Loop(m) => return self.loop_msg(m),
            Message::AddHover(m) => return self.add_hover_msg(m),
            Message::TrackHover(t) => self.heads.over = t,
            Message::Gallery(m) => return self.gallery_msg(m),
            Message::Move(m) => return self.move_msg(m),
            Message::Auto(m) => self.auto_msg(m),
            Message::InRow(_, m) => return self.handle(*m),
            Message::Bound(e) => return self.bound_msg(*e),
            Message::ZoomH(_) | Message::ZoomV(_) | Message::ZoomVBy(_) | Message::ZoomFit => self.zoom_msg(&message),
            Message::Edge(m) => self.edge_msg(m),
            Message::ToStart => self.jump_to_start(),
            Message::ToggleLoop => self.toggle_loop(),
            Message::ToggleFollow => self.toggle_follow(),
            Message::NextVisual => self.next_visual(),
            other => return self.edit(other),
        }
        Task::none()
    }

    /// What wants every frame (the playhead, something moving): the reasons' names, empty when
    /// nothing does. Each is cheap to ask and must fall silent once its motion has settled (see
    /// `idle_tests`, which holds every state the app can rest in to that).
    pub(crate) fn frame_reasons(&self) -> Vec<&'static str> {
        let scrubbing = self.hist.rewind.as_ref().is_some_and(|r| r.dragging);
        let lively = self.lively();
        [
            ("playing", self.player.is_playing()),
            ("screenshot", self.shot.is_some()),
            ("spectrum", lively && self.spectrum.live()),
            ("meters", lively && self.meters.live()),
            ("mastering meters", scoped::Scoped::alt(&self.meters).is_some_and(mixer::Meters::live)),
            ("history scrub", scrubbing),
            ("pad glow", self.pad_glow_live()),
            ("auto-automate lane", self.auto_live()),
            ("rec lane", self.rec_lane_live()),
            ("sections", self.sections_live()),
            ("super matrix", self.super_live()),
            ("zoom glide", self.zoom_gliding()),
            ("draw edge scroll", self.wrap_scrolling()),
            ("scroll fade", self.scroll_fading()),
            ("track heads", self.heads_fading()),
            ("slide", self.sliding()),
            ("peek slide", self.peek_sliding()),
            ("settings slide", self.settings_side_sliding()),
            ("piano room", self.room_frames()),
            ("plate pad", self.plate_pad_moving()),
            ("watchdog pulse", self.watchdog_pulsing()),
        ]
        .into_iter()
        .chain(self.todo_frames())
        .filter_map(|(n, on)| on.then_some(n))
        .collect()
    }

    /// What only shows the sound and is still moving while the transport rests and nothing is
    /// played live: the reasons for the [`AMBIENT_TICK`], empty when nothing does.
    pub(crate) fn ambient_reasons(&self) -> Vec<&'static str> {
        let input = ("input section", self.input_shown().is_some() && self.rec.side.meter.live());
        if self.lively() {
            return if input.1 { vec![input.0] } else { Vec::new() };
        }
        [("spectrum", self.spectrum.live()), ("meters", self.meters.live()), input].into_iter().filter_map(|(n, on)| on.then_some(n)).collect()
    }

    /// Whether the transport plays, or did (or something was played live) within
    /// [`LIVELY_FOR`] of the last tick.
    fn lively(&self) -> bool {
        self.player.is_playing()
            || self.shot.is_some()
            || self.last_tick.zip(self.lively_at).is_some_and(|(t, l)| t.saturating_duration_since(l) < LIVELY_FOR)
    }

    /// What wants the quick ([`BUSY_TICK`]) upkeep tick: the reasons' names, empty when nothing
    /// does (the slow idle tick runs then).
    pub(crate) fn busy_reasons(&self) -> Vec<&'static str> {
        [
            ("plug-in editor", self.player.any_editor_open()),
            ("plugin wall", self.wall.open),
            // A tooltip waiting for its delay.
            ("tip", self.tip_pending()),
            // The track headers' indent held through a click (see `view::header_indent`).
            ("header indent", self.indent_holding()),
            ("colour panel", self.color_panel.is_some()),
            ("plug-in states", !self.pending_states.is_empty()),
            ("audition", self.audition.busy()),
            // Its strikes go to the events lane as they fall.
            ("note repeat", self.keys_repeating()),
            // Its level, and the notes as they come.
            ("audio to notes", self.sing.listening()),
            ("key preview", self.preview_live()),
            ("chord panel", self.chord_panel_live()),
            ("chord sheet", self.super_waiting()),
            ("autosave", self.projects.pending()),
            ("project panel", self.project_panel_busy()),
            ("export", self.export.busy()),
            ("device scan", self.devices.scanning()),
            ("extract", self.extract.busy()),
            ("setup", self.setup.job.is_some()),
            ("kits", self.kits.busy()),
            ("stretching", self.studio.stretching()),
            ("status", self.status.is_some()),
            ("controllers", self.controls_busy()),
            ("control panel pad", self.panel_pad_moving()),
            ("live shapes", self.canvas.live.pending()),
            ("roll live", self.roll_live_busy()),
            ("history", self.hist.busy()),
            ("session", self.sess.busy()),
            ("tg-match", self.matching.busy()),
            ("add hover", self.add_hover.busy()),
            ("peek", self.peek_waiting()),
            ("events preview", self.events_preview_live()),
            // Telling a quick click of the tool switch from a hold.
            ("tool switch", self.qt.waiting()),
        ]
        .into_iter()
        .filter_map(|(n, on)| on.then_some(n))
        .collect()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let upkeep = if !self.frame_reasons().is_empty() {
            // Every frame for a smooth playhead, plus a timer for when frames stop coming.
            Subscription::batch([window::frames().map(Message::Tick), time::every(PLAY_TICK).map(Message::Backstop)])
        } else if !self.busy_reasons().is_empty() {
            time::every(BUSY_TICK).map(Message::Tick)
        } else if !self.ambient_reasons().is_empty() {
            time::every(AMBIENT_TICK).map(Message::Tick)
        } else {
            time::every(IDLE_TICK).map(Message::Tick)
        };
        // The welcome wordmark's gradient, only while it shows.
        let glow = if self.room.open {
            // The piano room's candles flicker while it shows (and only then).
            time::every(piano_room::FLAME_TICK).map(|t| Message::Room(piano_room::RoomMsg::Flame(t)))
        } else if self.gallery.welcome.is_some() {
            let glow = time::every(gallery::mark::GLOW_TICK).map(|t| Message::Gallery(gallery::GalleryMsg::Glow(t)));
            // The wave behind the wordmark, only while the window has the focus (see `sway`).
            let sway = if self.welcome_sways() {
                time::every(gallery::sway::SWAY_TICK).map(|t| Message::Gallery(gallery::GalleryMsg::Sway(t)))
            } else {
                Subscription::none()
            };
            Subscription::batch([glow, sway])
        } else {
            Subscription::none()
        };
        Subscription::batch([
            upkeep,
            glow,
            // Something another thread has for the app (see `wake`).
            self.wake.subscription().map(|()| Message::Tick(Instant::now())),
            // Keys, close buttons, drops and moves by window: each window's go to it.
            live_keys::events(&self.live),
            // The pointer's moves, only while the folded panel peeks (see `inspector_tabs`).
            if self.view.peek.shown { iced::event::listen_with(inspector_tabs::peek_event) } else { Subscription::none() },
            window::close_requests().map(|id| Message::In(id, Box::new(Message::CloseRequested))),
        ])
    }

    /// The window's close button: plugin editors close (their last states kept), a session
    /// being recorded is ended and kept, the project is saved, then the app quits. When that last
    /// save fails the app stays open with the reason shown: closing again quits anyway.
    /// A copy under way (see `setup_view`) is asked about first.
    fn close_requested(&mut self) -> Task<Message> {
        if self.setup_holds_quit() {
            return Task::none();
        }
        // What plays is noted while it does, to open so again.
        self.note_left_off();
        // The matrix window's place is kept for next time.
        self.keep_matrix_place();
        // The super matrix' too, and what plays from it stops.
        self.super_silence();
        self.keep_super_place();
        // A session being recorded is ended and kept in the project.
        self.end_session(None, false);
        self.player.close_editors();
        self.poll_editor();
        // The piano room's sound is kept too (see `piano_room::doc`).
        self.room_save();
        // And a mixdown's mastering, and its arrangement as edited.
        self.master_save();
        self.arr_save_now();
        // So is what was played there (see `piano_room::capture`).
        self.room_capture_close();
        if let Err(e) = self.projects.save(&mut self.studio)
            && !self.quit_anyway
        {
            self.quit_anyway = true;
            self.report(Err(format!("could not save: {e}. close again to quit without saving")));
            return Task::none();
        }
        // What MIDI out left sounding ends (a completion sound's notes too); the controllers let
        // go of their devices.
        self.chime_stop();
        // Audio in's files go (see `events::audio`).
        self.events_audio_quit();
        self.midi.sender = None;
        self.ctl.controls.stop();
        self.phone_stop();
        // The project is let go (a running app no longer holds it), for good.
        self.locking = false;
        self.lock = None;
        iced::exit()
    }

    /// A gesture is in progress: an engine gesture still open (a drag, a typed tempo, a pass),
    /// or a press held on an editor, a control, the panel or the matrix window.
    /// The window is in fullscreen (as the app asked for it).
    #[cfg(test)]
    pub(crate) fn is_fullscreen(&self) -> bool {
        self.fullscreen
    }

    /// Light or dark, as shown.
    #[cfg(test)]
    pub(crate) fn look_mode(&self) -> crate::model::theme::Mode {
        self.look.prefs.mode
    }

    pub(crate) fn gesture_in_progress(&self) -> bool {
        self.studio.engine.merge_key().is_some()
            || self.drag.is_some()
            || self.canvas.drag.is_some()
            || self.paint.is_some()
            || self.drum_drag.is_some()
            || self.knob.is_some()
            || self.fader.is_some()
            || self.stretching.is_some()
            || self.xy.is_some()
            || self.pad_drag.is_some()
            || self.lane_drag.is_some()
            || self.tempo_key.is_some()
            || self.audio_drag.is_some()
            || self.mx.held()
            || self.perf.held()
    }

    /// The log folder (see `crate::applog`), when there is one.
    pub fn log_folder(&self) -> Option<std::path::PathBuf> {
        crate::applog::dir()
    }

    pub fn report(&mut self, r: Result<(), String>) {
        if let Err(e) = r {
            crate::applog::line(&e);
            self.status = Some((e, Instant::now()));
        }
    }

    pub fn track(&self, part: Part) -> TrackId {
        match part {
            Part::Synth => self.studio.synth,
            Part::Drums => self.studio.drums,
        }
    }

    /// Every drum track's hits, and its own grid layers. A grid never borrows another's layers:
    /// two grids drawing one cached layer (with its row names) in the same frame make iced's
    /// text renderer recycle a staging buffer the frame still uses, and wgpu aborts the app.
    fn read_drum_tracks(&mut self) {
        let tracks = self.studio.drum_tracks();
        self.all_hits = tracks.iter().map(|d| (d.track, self.studio.drum_hits_of(d.track))).collect();
        self.drum_caches.retain(|t, _| tracks.iter().any(|d| d.track == *t));
        for d in &tracks {
            self.drum_caches.entry(d.track).or_default();
        }
    }

    /// After any change of the engine's document: read it back, keep the selection on the same
    /// notes, hand the player the session, note it for autosave.
    fn sync(&mut self) {
        self.fit_pane();
        if self.studio.engine.revision == self.last_rev {
            return;
        }
        self.last_rev = self.studio.engine.revision;
        self.studio.refresh_active();
        self.adopt_canvas_mark();
        // An undo may bring a piano roll instrument back (its kind is in the tangents file).
        self.sync_rolls();
        // An undo may bring other stretches back, and a mode change makes a one-shot of a loop.
        settings::apply_grains(&mut self.studio, &self.projects.meta.tracks);
        // An undo may bring another MIDI setting back, a track may have come or gone.
        self.apply_midi();
        // The lowest track may be another now, a scale or role may have changed.
        self.apply_chords(false);
        // A tg-piano with its hd samples on: they load (once, off this thread).
        self.want_piano_hd();
        // An undo may bring another matrix back; a track, effect or shape may have come or gone.
        self.apply_matrix();
        self.canvas.rendered = self.studio.rendered();
        // A loop being tried on shapes renders again on the new document (see `shape_targets`).
        if self.canvas.preview.is_some() {
            self.preview_render();
        }
        self.ghosts = self.studio.ghosts();
        self.notes = self.studio.notes();
        self.hits = self.studio.drum_hits();
        let hits = &self.hits;
        self.view.drum_sel.retain(|h| hits.contains(h));
        self.read_drum_tracks();
        self.read_audio_tracks();
        self.apply_free_run();
        // Through the parts' views (which the free run's settings just placed).
        self.notes = self.studio.notes();
        // A track may have gone (its stop goes with it) or come back with an undo.
        self.studio.apply_stops();
        self.projects.note_stopped(&self.studio);
        self.read_patterns();
        self.view.selection = notes::resolve(&self.view.selection, &self.notes);
        self.refresh_lane();
        // Effects put in another order: the player's instances and the view follow them.
        self.follow_moved_inserts();
        self.hand_shown_session();
        self.stretch_tick();
        if self.tempo_key.is_none() {
            self.tempo_text = fmt_bpm(self.studio.bpm());
        }
        self.projects.note(self.last_rev, Instant::now());
        self.clamp_view();
    }

    /// Keeps the shared viewport inside the arrangement after a size or length change.
    fn clamp_view(&mut self) {
        if self.view.avail_w > 0.0 {
            self.view.vp = match self.wrap_max_scroll() {
                // A stroke drawn on past the end: the view may scroll into the extension.
                Some(max) => crate::model::viewport::Viewport { scroll_x: self.view.vp.scroll_x.clamp(0.0, max), ..self.view.vp },
                None => self.view.vp.clamped(self.studio.total_ticks(), self.view.avail()),
            };
        }
        let h = self.view.roll_size.height;
        if h > 0.0 {
            self.view.scroll_y = self.view.scroll_y.clamp(0.0, self.view.roll().max_scroll_y(h));
            self.view.canvas_row_h = self.canvas_row_h_now();
            self.view.canvas_scroll_y = self.view.canvas_scroll_y.clamp(0.0, self.canvas_view().max_scroll_y(h));
        }
    }

    /// Once the editor block's width is known after a project opens: the default zoom, or less
    /// if the arrangement would overflow it.
    fn fit_if_needed(&mut self) {
        if self.view.needs_fit && self.view.avail_w > 0.0 {
            self.view.glide = None;
            // (Not `new_home`: at the start the canvas is laid out, and that spent, before the
            // width is known.)
            let top = if self.projects.fresh { crate::model::viewport::NEW_PX_PER_BEAT } else { crate::model::viewport::DEFAULT_PX_PER_BEAT };
            self.view.vp = self.view.vp.fitting_to(self.studio.total_ticks(), self.studio.ticks_per_beat(), self.view.avail(), top);
            self.view.needs_fit = false;
        }
    }

    /// The shared scrollbar: its strip's width is the editor block's space; a press on the
    /// thumb grabs it, one beside it jumps the thumb there (centred), dragging moves it.
    fn scroll_input(&mut self, input: ScrollInput) {
        let total = self.studio.total_ticks();
        let avail = self.view.avail();
        let track_x = self.view.block(total).left + crate::model::viewport::GUTTER;
        match input {
            ScrollInput::Resized(size) => {
                self.view.avail_w = size.width;
                self.view.room = size.width + if self.view.synth_open { self.view.pane_w } else { crate::ui::theme::PANE_HANDLE_W };
                self.fit_pane();
                self.fit_if_needed();
                self.clamp_view();
            }
            ScrollInput::Press { x } => {
                let Some((at, len)) = self.view.vp.thumb(total, avail) else { return };
                let on = x - track_x;
                let grab = if (at..=at + len).contains(&on) { on - at } else { len / 2.0 };
                self.view.thumb_grab = Some(grab);
                self.view.vp = self.view.vp.with_thumb_at(on - grab, total, avail);
                self.scroll_glide();
            }
            ScrollInput::Drag { x } => {
                if let Some(grab) = self.view.thumb_grab {
                    self.view.vp = self.view.vp.with_thumb_at(x - track_x - grab, total, avail);
                    self.scroll_glide();
                }
            }
            ScrollInput::Release => self.view.thumb_grab = None,
            ScrollInput::Wheel { dx } => {
                self.view.vp = self.view.vp.scrolled(dx, total, avail);
                self.scroll_glide();
            }
        }
    }

    /// The playhead in ticks: while playing, where the output is heard now (see
    /// `playing::heard_head`), the one place the roll, the canvas, the drum grid, the scroll and
    /// the lit notes all follow.
    fn head_ticks(&self) -> i64 {
        self.shot_play.unwrap_or_else(|| self.studio.ticks_at(self.heard_head().map_or_else(|| self.player.position(), |h| h.1)))
    }

    /// Whether the transport runs (or a screenshot shows it running).
    fn playing(&self) -> bool {
        self.player.is_playing() || self.shot_play.is_some()
    }

    /// Whether "to the start" may jump now: not while a take records (its bars are counted on
    /// the clock a jump restarts).
    pub(super) fn can_jump(&self) -> bool {
        !self.rec.lane.as_ref().is_some_and(|l| l.stage != rec_lane::Stage::Picking)
    }

    /// The playhead to the arrangement's start. Playing, it plays on from there as a fresh
    /// start would: the free-running clock restarts too, so keep-playing one-shots start again
    /// and code patterns go back to their first pass. Stopped, the next play starts there, and
    /// the effects' tails still ringing after the stop end (see `Player::stop`). The view
    /// scrolls back to the start.
    pub(super) fn jump_to_start(&mut self) {
        if !self.can_jump() {
            return;
        }
        let (start, _) = self.studio.loop_range();
        self.player.locate(start);
        self.end_glide();
        self.view.vp = crate::model::viewport::Viewport { scroll_x: 0.0, ..self.view.vp };
    }

    fn toggle_play(&mut self) {
        if self.player.is_playing() {
            self.player.stop();
            return;
        }
        let from = self.start_at(self.player.position());
        // What sounds: a preview's session while there is one (see `shape_targets`).
        match &self.canvas.preview {
            Some(p) => self.player.update_session(std::sync::Arc::clone(&p.session)),
            None => self.player.update_session(self.studio.engine.session_arc()),
        }
        loop_region::play_from(&self.player, &self.studio, from);
    }

    /// Services plugin editor windows, as SoundCraft's own UI does every frame: `idle` keeps them
    /// responsive, and a plugin's state is stored in the session once a change in its window
    /// settles (the first tick it reports none) or the window closes.
    fn poll_editor(&mut self) {
        let edits = self.player.idle();
        self.follow_edits(&edits);
        let reported: Vec<(TrackId, usize)> =
            edits.iter().filter(|e| e.1 == INSTRUMENT_SLOT).map(|e| (e.0, e.1)).chain(self.player.changed_states()).collect();
        for k in &reported {
            if !self.pending_states.contains(k) {
                self.pending_states.push(*k);
            }
        }
        let player = &self.player;
        let (due, rest): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.pending_states).into_iter().partition(|&(t, s)| !reported.contains(&(t, s)) || !player.editor_open(t, s));
        self.pending_states = rest;
        if !due.is_empty() {
            let states = self.player.capture_states_of(&due);
            let r = self.studio.store_plugin_states(states);
            self.report(r);
            self.follow_editor(&due);
        }
        self.tell_editors();
    }

    /// Player upkeep, auditions, autosave, following the playhead, then the screenshot modes.
    /// Loops keeping their pitch: copies asked for or taken in, and a changed table (or another
    /// studio's) handed to the player.
    pub(super) fn stretch_tick(&mut self) {
        self.studio.sync_stretches();
        let table = self.studio.stretch_table();
        if self.stretches_sent.as_ref().is_none_or(|s| !std::sync::Arc::ptr_eq(s, &table)) {
            self.player.set_stretches(std::sync::Arc::clone(&table));
            self.stretches_sent = Some(table);
        }
    }

    fn tick(&mut self, now: Instant) -> Task<Message> {
        self.wake.woke();
        self.last_tick = Some(now);
        if self.player.is_playing() || self.shot.is_some() || self.audition.busy() || !self.audition.held().pitches(|_, _| true).is_empty() {
            self.lively_at = Some(now);
        }
        self.zoom_tick(now);
        self.scroll_fade_tick();
        self.slide_tick();
        self.nav_tick();
        self.quick_tick();
        self.peek_tick(now);
        self.settings_side_tick(now);
        self.room_tick(now);
        self.project_panel_tick(now);
        self.gallery_poll();
        self.move_tick();
        self.auto_tick();
        self.shape_preview_tick();
        self.live_tick();
        self.wall_tick();
        self.poll_editor();
        if self.studio.stretching() {
            self.stretch_tick();
        }
        self.poll_system_colors();
        self.preview_tick(now);
        self.chord_panel_follow(now);
        self.audition.tick(now);
        self.kits_tick(now);
        self.spaces_tick();
        self.chop_tick();
        self.pad_map_tick();
        self.crank_tick();
        self.rewind_tick();
        self.wrap_tick();
        self.match_tick();
        let hover = self.add_hover_tick(now);
        self.sync();
        self.follow_parts();
        self.spectrum.tick(now, self.studio.engine.session().sample_rate.as_f64() as f32);
        self.meters.tick(&self.player, now);
        self.master_tick(now);
        self.rec_tick();
        self.roll_rec_tick();
        self.rec_lane_tick();
        self.midi_tick();
        self.device_tick();
        self.rig_tick();
        self.watchdog_tick(now);
        self.physics_tick();
        if crate::ui::gpu_guard::take_new() > 0 {
            self.status = Some(("a frame could not be drawn (a graphics error, written to the log)".into(), Instant::now()));
        }
        self.chords_tick();
        self.drive_tick();
        self.chord_steps_tick();
        self.sections_tick();
        self.note_left_off();
        self.mod_part_tick();
        self.events_tick();
        self.devices_tick();
        // What the audio thread logged, written from here (see `applog::install_logger`).
        crate::applog::write_held();
        self.extract_tick();
        if self.setup_tick() {
            return self.close_requested();
        }
        self.controls_tick();
        self.phone_tick();
        self.history_tick();
        self.session_tick(now);
        self.carry_settle(true);
        if self.status.as_ref().is_some_and(|s| now.duration_since(s.1) > STATUS_FOR) {
            self.status = None;
        }
        self.lit_tick();
        // Not in the middle of a gesture (a save there would write a whole, consistent state,
        // only a needless one, and stall the drag); one held very long is saved through.
        if !self.gesture_in_progress() || self.projects.waiting(now) > GESTURE_SAVE_AFTER {
            let r = self.projects.autosave(&mut self.studio, now, false).map(drop);
            self.report(r);
        }
        self.follow_playhead();
        // The gamepads' general controls (see `pad_keys`), as if pressed in the window.
        let mut tasks = vec![hover];
        for m in self.pad_keys_tick() {
            tasks.push(self.update(m));
        }
        // And what one pushes about on a tg-plate (see `plate_pad`).
        for m in self.plate_pad_tick(now) {
            tasks.push(self.update(m));
        }
        let export = self.export_tick();
        tasks.push(export);
        tasks.push(shots::tick(self, now));
        tasks.push(self.todo_tick(now));
        Task::batch(tasks)
    }
}

pub fn fmt_bpm(bpm: f64) -> String {
    if (bpm - bpm.round()).abs() < 0.05 { format!("{:.0}", bpm.round()) } else { format!("{bpm:.1}") }
}

/// Opens `dir` in the system's file browser (Finder, Explorer, the desktop's).
fn open_folder(dir: &std::path::Path) -> Result<(), String> {
    if crate::isolation::on() {
        return Err("the look-only instance opens nothing".into());
    }
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(opener).arg(dir).spawn().map_err(|e| format!("could not open {}: {e}", dir.display()))?;
    // Waited for elsewhere, so it is not left behind.
    let _ = std::thread::Builder::new().name("tangents opener".into()).spawn(move || child.wait());
    Ok(())
}
