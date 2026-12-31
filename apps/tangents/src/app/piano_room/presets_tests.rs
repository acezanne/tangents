//! The room's presets: each kind loads its own side only, "custom" after a change by hand,
//! save as, overwrite, rename and delete, the factory's read-only, the file (round trip, unknown
//! fields kept, a corrupt one put aside), and the census that every setting of each side is a
//! preset's (see `presets`). All in throwaway data folders.

use super::found::FoundMsg;
use super::presets::{self, Clash, Edit, FILE, Kind, Look, PresetFile, PresetMsg, Presets, Sound};
use super::{RoomColour, RoomMsg, Slider};
use crate::app::scoped::Scoped;
use crate::app::{Message, Projects, Tangents};
use crate::model::project::Store;
use crate::tempdir::TempDir;
use crate::ui::color_picker::PickerInput;
use crate::ui::knob::KnobInput;
use crate::ui::range::RangeInput;
use crate::ui::room3d::{Gradient, RollMod};
use crate::ui::xy::XyInput;
use std::collections::BTreeSet;

fn app(dir: &TempDir) -> Tangents {
    crate::piano_samples::ensure(true);
    let (studio, projects, _) = Projects::boot(Some(Store::new(dir.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    a
}

fn room(a: &mut Tangents, m: RoomMsg) {
    let _ = a.update(Message::Room(m));
}

fn preset(a: &mut Tangents, m: PresetMsg) {
    room(a, RoomMsg::Preset(m));
}

fn sound(a: &Tangents) -> Sound {
    a.room_sound_now().expect("the room's document")
}

fn names(a: &Tangents) -> (String, String) {
    a.room_preset_names()
}

fn effects(a: &Tangents) -> Vec<String> {
    sound(a).effects.into_iter().map(|f| f.plugin).collect()
}

fn on_disk(dir: &TempDir) -> PresetFile {
    serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).expect("written")).expect("read")
}

#[test]
fn a_sound_preset_leaves_the_look_and_feel_and_a_look_preset_the_sound() {
    let dir = TempDir::new("tangents-room-presets-apart");
    let mut a = app(&dir);
    assert_eq!(names(&a), ("default".to_string(), "default".to_string()), "the room as it starts is the default of each");
    // The look & feel changed by hand first; then a sound preset.
    room(&mut a, RoomMsg::HatchFloor(true));
    let look = Look::of(&a.room);
    preset(&mut a, PresetMsg::Load(Kind::Sound, "night hall".into()));
    assert!(Look::of(&a.room).same(&look), "the look & feel as it was");
    assert_eq!(effects(&a), vec![soundcraft_dsp::plugins::space::SPACE_INFO.id.to_string()]);
    assert_eq!(names(&a).0, "night hall");
    let mix = Scoped::alt(&a.studio).and_then(|s| s.fx_param(a.room_channel(), 0, "mix"));
    assert!(mix.is_some_and(|m| (m - 42.0).abs() < 1e-3), "{mix:?}");
    // Another one: the chain made again where its plug-ins differ, kept where they are the same.
    preset(&mut a, PresetMsg::Load(Kind::Sound, "felt".into()));
    assert_eq!(names(&a).0, "felt");
    assert!(a.room_param("cutoff").is_some_and(|c| (c - 2200.0).abs() < 1e-2));
    preset(&mut a, PresetMsg::Load(Kind::Sound, "pressed".into()));
    assert!(effects(&a).is_empty() && names(&a).0 == "pressed");
    // A look & feel preset: the sound as it was.
    let heard = sound(&a);
    preset(&mut a, PresetMsg::Load(Kind::Look, "aurora".into()));
    assert!(sound(&a).same(&heard), "the sound as it was");
    assert_eq!(a.room.roll_mod, RollMod::Holographic);
    assert!(!a.room.candles_shown && a.room.roll_colours);
    assert_eq!(names(&a), ("pressed".to_string(), "aurora".to_string()));
    // Kept as the hand's changes are: in the prefs (the look & feel), the room's document (the
    // sound, written when it is let go).
    let kept = Scoped::main(&a.projects).store.as_ref().unwrap().prefs().piano_room.unwrap();
    assert_eq!(kept.roll_mod.as_deref(), Some("holographic"));
    let _ = a.update(Message::Room(RoomMsg::Leave));
    let _ = a.update(Message::Tick(std::time::Instant::now() + std::time::Duration::from_secs(2)));
    let mut b = app(&dir);
    assert_eq!(names(&b), ("pressed".to_string(), "aurora".to_string()), "both read back");
    // Back to the defaults.
    preset(&mut b, PresetMsg::Load(Kind::Sound, "default".into()));
    preset(&mut b, PresetMsg::Load(Kind::Look, "default".into()));
    assert_eq!(names(&b), ("default".to_string(), "default".to_string()));
}

#[test]
fn custom_shows_once_a_setting_differs_and_the_name_again_when_it_is_back() {
    let dir = TempDir::new("tangents-room-presets-custom");
    let mut a = app(&dir);
    room(&mut a, RoomMsg::HatchPiano(true));
    assert_eq!(names(&a), ("default".to_string(), "custom".to_string()));
    room(&mut a, RoomMsg::HatchPiano(true));
    assert_eq!(names(&a).1, "default");
    room(&mut a, RoomMsg::ClickLevel(RangeInput::Drag(0, -0.2)));
    assert_eq!(names(&a), ("custom".to_string(), "default".to_string()));
    room(&mut a, RoomMsg::ClickLevel(RangeInput::Reset(0)));
    assert_eq!(names(&a).0, "default");
    // A fader of the instrument, as the panel sends it.
    for input in [KnobInput::Begin, KnobInput::Drag { dy: 30.0, fine: false }, KnobInput::End] {
        let m = a.in_room(|a| crate::app::bind::inst_knob(a, "cutoff", input)).unwrap();
        room(&mut a, RoomMsg::Inner(Box::new(m)));
    }
    assert_eq!(names(&a).0, "custom");
}

#[test]
fn save_as_overwrite_rename_and_delete_each_one_step() {
    let dir = TempDir::new("tangents-room-presets-manage");
    let mut a = app(&dir);
    room(&mut a, RoomMsg::HatchFloor(true));
    // Save as: the field, a name, enter.
    preset(&mut a, PresetMsg::Open(Kind::Look));
    preset(&mut a, PresetMsg::SaveAs(Kind::Look));
    preset(&mut a, PresetMsg::Text("  Pencil Floor ".into()));
    preset(&mut a, PresetMsg::Submit);
    assert!(a.room.presets.edit.is_none());
    assert_eq!(names(&a).1, "pencil floor", "tidied, and chosen");
    assert_eq!(on_disk(&dir).look.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["pencil floor"]);
    assert!(on_disk(&dir).sound.is_empty(), "the other kind untouched");
    // Escape cancels.
    preset(&mut a, PresetMsg::SaveAs(Kind::Look));
    preset(&mut a, PresetMsg::Cancel);
    assert!(a.room.presets.edit.is_none());
    // The same name again: asked, then overwritten.
    room(&mut a, RoomMsg::HatchPiano(true));
    preset(&mut a, PresetMsg::SaveAs(Kind::Look));
    preset(&mut a, PresetMsg::Text("pencil floor".into()));
    preset(&mut a, PresetMsg::Submit);
    assert!(matches!(&a.room.presets.edit, Some(Edit::Save { clash: Clash::Overwrite, .. })));
    assert!(!on_disk(&dir).look[0].values.hatch_piano, "not yet");
    preset(&mut a, PresetMsg::Submit);
    assert!(a.room.presets.edit.is_none() && on_disk(&dir).look[0].values.hatch_piano, "overwritten");
    // Rename.
    preset(&mut a, PresetMsg::Rename(Kind::Look, "pencil floor".into()));
    preset(&mut a, PresetMsg::Text("graphite".into()));
    preset(&mut a, PresetMsg::Submit);
    assert_eq!(on_disk(&dir).look[0].name, "graphite");
    assert_eq!(names(&a).1, "graphite");
    // A sound of the user's, too.
    room(&mut a, RoomMsg::ClickLevel(RangeInput::Drag(0, -0.3)));
    room(&mut a, RoomMsg::ClickLevel(RangeInput::End(0)));
    preset(&mut a, PresetMsg::SaveAs(Kind::Sound));
    preset(&mut a, PresetMsg::Text("quiet click".into()));
    preset(&mut a, PresetMsg::Submit);
    assert_eq!(on_disk(&dir).sound[0].name, "quiet click");
    assert_eq!(on_disk(&dir).look.len(), 1);
    // Delete: the first click asks, the second deletes.
    preset(&mut a, PresetMsg::Delete(Kind::Look, "graphite".into()));
    assert_eq!(on_disk(&dir).look.len(), 1, "asked only");
    preset(&mut a, PresetMsg::Delete(Kind::Look, "graphite".into()));
    assert!(on_disk(&dir).look.is_empty());
    assert_eq!(names(&a).1, "custom", "what it was is no preset now");
    assert_eq!(on_disk(&dir).sound.len(), 1, "the sound's own kept");
    // Read back in a new run.
    let b = app(&dir);
    assert_eq!(b.room.presets.names(Kind::Sound).1, ["quiet click"]);
    assert_eq!(names(&b).0, "quiet click");
}

#[test]
fn the_factory_presets_are_read_only() {
    let dir = TempDir::new("tangents-room-presets-factory");
    let mut a = app(&dir);
    for kind in [Kind::Sound, Kind::Look] {
        let (factory, mine) = a.room.presets.names(kind);
        assert!((3..=4).contains(&factory.len()) && factory[0] == "default" && mine.is_empty(), "{factory:?}");
        assert!(factory.iter().all(|n| *n == n.to_lowercase()));
        // Neither renamed nor deleted.
        preset(&mut a, PresetMsg::Rename(kind, "default".into()));
        assert!(a.room.presets.edit.is_none());
        preset(&mut a, PresetMsg::Delete(kind, factory[1].clone()));
        preset(&mut a, PresetMsg::Delete(kind, factory[1].clone()));
        assert_eq!(a.room.presets.names(kind).0, factory);
        // Nor overwritten: the name is taken.
        preset(&mut a, PresetMsg::SaveAs(kind));
        preset(&mut a, PresetMsg::Text("Default".into()));
        preset(&mut a, PresetMsg::Submit);
        preset(&mut a, PresetMsg::Submit);
        assert!(matches!(&a.room.presets.edit, Some(Edit::Save { clash: Clash::Taken, .. })), "{kind:?}");
        preset(&mut a, PresetMsg::Cancel);
        // A user's renamed to a factory name: refused.
        preset(&mut a, PresetMsg::SaveAs(kind));
        preset(&mut a, PresetMsg::Text("mine".into()));
        preset(&mut a, PresetMsg::Submit);
        preset(&mut a, PresetMsg::Rename(kind, "mine".into()));
        preset(&mut a, PresetMsg::Text(factory[2].clone()));
        preset(&mut a, PresetMsg::Submit);
        assert!(matches!(&a.room.presets.edit, Some(Edit::Rename { clash: Clash::Taken, .. })));
        preset(&mut a, PresetMsg::Cancel);
    }
    assert!(!std::fs::read_to_string(dir.join(FILE)).unwrap().contains("\"default\""), "never written as the user's");
}

#[test]
fn the_file_round_trips_keeps_unknown_fields_and_a_corrupt_one_is_put_aside() {
    // Round trip, a later version's fields kept, a field missing its default.
    let dir = TempDir::new("tangents-room-presets-file");
    let text = r#"{"version": 7, "mood": "kept", "look": [{"name": "dim", "values": {"lines": 0.2, "sparkle": 3}, "tag": "x"}], "sound": [{"name": "plain"}]}"#;
    std::fs::write(dir.join(FILE), text).unwrap();
    let (f, said) = presets::read(&dir);
    assert!(matches!(said, Ok(None)));
    assert_eq!(f.look[0].values.lines, 0.2);
    assert_eq!(f.look[0].values.gloss, Look::default().gloss, "missing: its default");
    assert!(f.sound[0].values.same(&Sound::default()));
    presets::write(&dir, &f).unwrap();
    let back: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap();
    assert_eq!(back["version"], 7, "a later version stays");
    assert_eq!(back["mood"], "kept");
    assert_eq!(back["look"][0]["tag"], "x");
    assert_eq!(back["look"][0]["values"]["sparkle"], 3);
    assert_eq!(presets::read(&dir).0, f, "the same read back");
    // A corrupt file: the room works on the factory's, the file put aside, never written over.
    let dir = TempDir::new("tangents-room-presets-corrupt");
    std::fs::write(dir.join(FILE), "{ not json").unwrap();
    let mut a = app(&dir);
    assert!(a.room.presets.names(Kind::Look).1.is_empty() && a.room.presets.names(Kind::Look).0.len() >= 3);
    let aside: Vec<_> = std::fs::read_dir(&*dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("room_presets.unreadable-"))
        .collect();
    assert_eq!(aside.len(), 1, "{aside:?}");
    assert_eq!(std::fs::read_to_string(dir.join(&aside[0])).unwrap(), "{ not json");
    assert!(!dir.join(FILE).exists());
    preset(&mut a, PresetMsg::Load(Kind::Look, "blueprint".into()));
    assert_eq!(names(&a).1, "blueprint");
    // Saving now writes a new file beside the one put aside.
    preset(&mut a, PresetMsg::SaveAs(Kind::Look));
    preset(&mut a, PresetMsg::Text("blue".into()));
    preset(&mut a, PresetMsg::Submit);
    assert_eq!(on_disk(&dir).look[0].name, "blue");
    assert_eq!(std::fs::read_to_string(dir.join(&aside[0])).unwrap(), "{ not json");
    // Nothing of the presets in the prefs.
    assert!(!std::fs::read_to_string(dir.join("prefs.json")).unwrap_or_default().contains("blue"));
}

// ---- the census --------------------------------------------------------------------------------

/// Every message of the room: the side whose preset covers it ("look", "sound"), or why none
/// does.
const MESSAGES: &[(&str, &str)] = &[
    ("Enter", "not: going in"),
    ("Leave", "not: going out"),
    ("Flame", "not: the clock"),
    ("Pointer", "not: playing the keys, the eye"),
    ("Card", "not: the panel's form, place and size"),
    ("Inner", "sound"),
    ("Input", "not: a source (midi in)"),
    ("Candles", "look"),
    ("CandlesShown", "look"),
    ("ColourOpen", "not: ui only (a picker opened)"),
    ("ColourPick", "look"),
    ("ColourReset", "look"),
    ("Roll", "not: the bottom roll's view"),
    ("Floor", "look"),
    ("Root", "not: the card's key"),
    ("Scale", "not: the card's key"),
    ("FollowSheet", "not: the card's key"),
    ("SnapLive", "not: the card's key"),
    ("SnapFile", "not: a source (file)"),
    ("HatchPiano", "look"),
    ("HatchFloor", "look"),
    ("RollMod", "look"),
    ("Lines", "look"),
    ("Textures", "look"),
    ("Gloss", "look"),
    ("Holo", "look"),
    ("Gradient", "look"),
    ("NoteScale", "look"),
    ("HoloToward", "look"),
    ("HoloExtension", "look"),
    ("MidiSpeed", "not: a source (file)"),
    ("MidiFixed", "not: a source (file)"),
    ("Find", "not: the library's search"),
    ("FileChoose", "not: a source (file)"),
    ("FileChosen", "not: a source (file)"),
    ("Capture", "not: a source (captures)"),
    ("CaptureLoad", "not: a source (captures)"),
    ("CaptureReveal", "not: a source (captures)"),
    ("FilePlay", "not: a source (file)"),
    ("FileStop", "not: a source (file)"),
    ("CodeEdit", "not: a source (code)"),
    ("CodePlay", "not: a source (code)"),
    ("CodeBpm", "not: a source (code)"),
    ("Bpm", "not: the card's tempo"),
    ("Meter", "not: the card's metre"),
    ("Metronome", "not: the card's metronome"),
    ("ClickLevel", "sound"),
    ("RollZoom", "not: the bottom roll's view"),
    ("RollZoomDone", "not: the bottom roll's view"),
    ("RollFit", "not: the bottom roll's view"),
    ("RollPlay", "not: the bottom roll's transport"),
    ("ScrubVel", "not: a source (file)"),
    ("Found", "sound"),
    ("RollColours", "look"),
    ("Make", "not: an action (a project made)"),
    ("Preset", "not: the presets themselves"),
];

/// Every field of the room's prefs: the preset field that holds it ("look.<field>",
/// "sound.<field>"), or why none does.
const PREFS: &[(&str, &str)] = &[
    ("candles", "look.candles"),
    ("roll_h", "not: the bottom roll's height (a size)"),
    ("candles_hidden", "look.candles_shown"),
    ("dark", "look.dark"),
    ("light", "look.light"),
    ("candle_at", "not: where the candles stand (dragged on the floor, a place)"),
    ("floor", "look.floor"),
    ("key", "not: the card's key"),
    ("snap_live", "not: the card's key"),
    ("snap_file", "not: a source (file)"),
    ("piano", "not: read from old prefs only"),
    ("lines", "look.lines"),
    ("textures", "look.textures"),
    ("hatch_piano", "look.hatch_piano"),
    ("hatch_floor", "look.hatch_floor"),
    ("roll_mod", "look.roll_mod"),
    ("wood", "look.wood"),
    ("gloss", "look.gloss"),
    ("holo", "look.holo"),
    ("holo_tail", "look.holo"),
    ("holo_toward", "look.holo_toward"),
    ("holo_extension", "look.holo_extension"),
    ("midi_speed", "not: a source (file)"),
    ("midi_fixed", "not: a source (file)"),
    ("holo_colour", "look.holo_colour"),
    ("note_colour", "look.note_colour"),
    ("note_scale", "look.note_scale"),
    ("panel", "not: the panel's form, place and size"),
    ("code", "not: a source (code)"),
    ("code_bpm", "not: a source (code)"),
    ("roll_zoom", "not: the bottom roll's view"),
    ("playhead", "not: the bottom roll's view"),
    ("scrub_vel", "not: a source (file)"),
    ("bpm", "not: the card's tempo"),
    ("meter", "not: the card's metre"),
    ("metronome", "not: the card's metronome"),
    ("click_level", "sound.click_level"),
    ("metronome_at", "not: where the metronome stands (a place)"),
    ("capture_off", "not: a source (captures)"),
    ("found_bars_off", "sound.found_bars"),
    ("roll_colours", "look.roll_colours"),
];

/// The sound preset's fields from the room's document (not the prefs).
const DOC: &[&str] = &["instrument", "effects"];

/// The names in `src`'s block that opens with `open` (to its first line `}`): each line's
/// first word at `indent` (a `pub ` before it aside; comments and attributes skipped).
fn block_names(src: &str, open: &str, indent: &str) -> Vec<String> {
    let start = src.find(open).unwrap_or_else(|| panic!("{open} not found"));
    let mut out = Vec::new();
    for line in src[start + open.len()..].lines().skip(1) {
        if line.starts_with('}') {
            break;
        }
        let Some(rest) = line.strip_prefix(indent) else { continue };
        if rest.starts_with([' ', '/', '#']) {
            continue;
        }
        let rest = rest.strip_prefix("pub ").unwrap_or(rest);
        let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if !name.is_empty() {
            out.push(name);
        }
    }
    out
}

/// The `RoomMsg::X` the functions named use in `src` (each function's body to the next one).
fn used(src: &str, fns: &[&str]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for f in fns {
        let at = src.find(&format!("fn {f}(")).unwrap_or_else(|| panic!("fn {f} not found"));
        let body = &src[at + 3..];
        let end = ["\n    fn ", "\n    pub(super) fn ", "\n    pub(crate) fn ", "\n    pub fn ", "\nfn ", "\npub", "\n}"]
            .iter()
            .filter_map(|m| body.find(m))
            .min()
            .unwrap_or(body.len());
        let body = &body[..end];
        for (i, _) in body.match_indices("RoomMsg::") {
            let name: String = body[i + 9..].chars().take_while(|c| c.is_alphanumeric()).collect();
            out.insert(name);
        }
    }
    out
}

#[test]
fn every_setting_of_each_side_is_its_presets_and_nothing_else_is() {
    let room_src = include_str!("../piano_room.rs");
    let prefs_src = include_str!("../../model/project.rs");
    let panel_src = include_str!("panel.rs");
    // Every message classified (a new one fails here until it is), none listed that is gone.
    let variants = block_names(room_src, "pub enum RoomMsg {", "    ");
    let listed: Vec<String> = MESSAGES.iter().map(|m| m.0.to_string()).collect();
    assert_eq!(variants.iter().collect::<BTreeSet<_>>(), listed.iter().collect::<BTreeSet<_>>(), "RoomMsg's variants: classify each in MESSAGES");
    let side = |name: &str| MESSAGES.iter().find(|m| m.0 == name).map_or("?", |m| m.1);
    // What each side of the panel sends is that side's (ui-only aside).
    let look_fns = ["room_look", "room_floor_pad", "room_candles_pad", "room_gradient", "room_colours", "room_model", "room_roll_mod", "room_holo"];
    for v in used(panel_src, &look_fns) {
        assert!(side(&v) == "look" || side(&v).starts_with("not: ui only"), "the look & feel side sends RoomMsg::{v}: {}", side(&v));
    }
    for v in used(panel_src, &["room_sound", "room_found_rows"]) {
        assert!(side(&v) == "sound", "the sound side sends RoomMsg::{v}: {}", side(&v));
    }
    assert!(
        panel_src.contains("inner(self.inst_switch_of") && panel_src.contains("inner(self.effects())"),
        "the instrument and effects are the inspector's (RoomMsg::Inner)"
    );
    // Every prefs field classified; each one mapped is a preset's field, and every preset field
    // is mapped (or from the room's document).
    let fields = block_names(prefs_src, "pub struct PianoRoomPrefs {", "    ");
    let listed: Vec<String> = PREFS.iter().map(|p| p.0.to_string()).collect();
    assert_eq!(fields.iter().collect::<BTreeSet<_>>(), listed.iter().collect::<BTreeSet<_>>(), "PianoRoomPrefs' fields: classify each in PREFS");
    let keys = |v: serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<BTreeSet<_>>();
    let look_keys = keys(serde_json::to_value(Look::default()).unwrap());
    let sound_keys = keys(serde_json::to_value(Sound::default()).unwrap());
    let mapped = |kind: &str| PREFS.iter().filter_map(|p| p.1.strip_prefix(kind)).map(str::to_string).collect::<BTreeSet<_>>();
    assert_eq!(mapped("look."), look_keys, "the look & feel preset holds exactly the look & feel side's settings");
    let mut sound_mapped = mapped("sound.");
    sound_mapped.extend(DOC.iter().map(|s| s.to_string()));
    assert_eq!(sound_mapped, sound_keys, "the sound preset holds exactly the sound side's settings");
}

/// Each setting of each side moved by hand (as its control sends it): its own side's preset
/// sees the change, the other's does not.
#[test]
fn every_hand_change_is_seen_by_its_own_kind_only() {
    let dir = TempDir::new("tangents-room-presets-census");
    let mut a = app(&dir);
    // Each in an order that lets it act (the gloss once textures show, the pane's once it is the
    // roll mod, the second background once there is a gradient).
    let look: Vec<RoomMsg> = vec![
        RoomMsg::Candles(XyInput::Begin(Some((0.4, 0.6)))),
        RoomMsg::CandlesShown(true),
        RoomMsg::Floor(XyInput::Begin(Some((0.1, 0.9)))),
        RoomMsg::HatchFloor(true),
        RoomMsg::HatchPiano(true),
        RoomMsg::Gradient(Gradient::Circular),
        RoomMsg::ColourPick(RoomColour::Background, PickerInput::Field(0.6, 0.2)),
        RoomMsg::ColourPick(RoomColour::Background2, PickerInput::Field(0.3, 0.3)),
        RoomMsg::ColourPick(RoomColour::Lines, PickerInput::Field(0.8, 0.8)),
        RoomMsg::ColourReset(RoomColour::Lines),
        RoomMsg::Lines(RangeInput::Drag(0, -0.4)),
        RoomMsg::Textures(RangeInput::Drag(0, 0.5)),
        RoomMsg::Gloss(RangeInput::Drag(0, -0.5)),
        RoomMsg::ColourPick(RoomColour::Wood, PickerInput::Field(0.5, 0.5)),
        RoomMsg::RollMod(RollMod::Holographic),
        RoomMsg::Holo(Slider::Holo(0), RangeInput::Drag(0, 0.3)),
        RoomMsg::Holo(Slider::Holo(7), RangeInput::Drag(0, 0.3)),
        RoomMsg::ColourPick(RoomColour::Pane, PickerInput::Field(0.2, 0.7)),
        RoomMsg::ColourPick(RoomColour::Note, PickerInput::Field(0.7, 0.4)),
        RoomMsg::NoteScale(Some(crate::model::note_colour::System::Fifths)),
        RoomMsg::HoloToward(true),
        RoomMsg::HoloExtension(true),
        RoomMsg::RollColours(true),
    ];
    // The instrument's fader held first (its drag is the change).
    let begin = a.in_room(|a| crate::app::bind::inst_knob(a, "cutoff", KnobInput::Begin)).unwrap();
    room(&mut a, RoomMsg::Inner(Box::new(begin)));
    let drag = a.in_room(|a| crate::app::bind::inst_knob(a, "cutoff", KnobInput::Drag { dy: 25.0, fine: false })).unwrap();
    let end = a.in_room(|a| crate::app::bind::inst_knob(a, "cutoff", KnobInput::End)).unwrap();
    let sounds: Vec<RoomMsg> = vec![
        RoomMsg::Inner(Box::new(drag)),
        RoomMsg::Inner(Box::new(Message::Mix(crate::app::mixer::MixMsg::AddFx(soundcraft_dsp::plugins::space::SPACE_INFO.id.into())))),
        RoomMsg::ClickLevel(RangeInput::Drag(0, -0.25)),
        RoomMsg::Found(FoundMsg::Switch(true)),
    ];
    let mut seen = BTreeSet::new();
    for (side, list) in [("look", look), ("sound", sounds)] {
        for m in list {
            let name: String = format!("{m:?}").chars().take_while(|c| c.is_alphanumeric()).collect();
            let (l0, s0) = (Look::of(&a.room), sound(&a));
            room(&mut a, m);
            let (l1, s1) = (Look::of(&a.room), sound(&a));
            let (look_moved, sound_moved) = (!l1.same(&l0), !s1.same(&s0));
            assert_eq!((look_moved, sound_moved), (side == "look", side == "sound"), "RoomMsg::{name} ({side})");
            seen.insert(name);
        }
    }
    room(&mut a, RoomMsg::Inner(Box::new(end)));
    // Every message of a side tried here.
    let sides: BTreeSet<String> = MESSAGES.iter().filter(|m| m.1 == "look" || m.1 == "sound").map(|m| m.0.to_string()).collect();
    assert_eq!(seen, sides, "a hand change for each look and sound message");
}

// ---- in a window -----------------------------------------------------------------------------

/// The texts of the window with where they are.
#[derive(Default)]
struct Texts(Vec<(String, iced::Rectangle)>);

impl iced::advanced::widget::Operation for Texts {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }
    fn text(&mut self, _id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle, text: &str) {
        self.0.push((text.to_string(), bounds));
    }
}

fn texts(look: &mut crate::look::Look) -> Vec<(String, iced::Rectangle)> {
    let mut t = Texts::default();
    look.operate(&mut t);
    t.0
}

/// Clicked tiles load their preset (the other side as it was); the choosers sit on the
/// condensed card, which stays no taller than it is wide; "custom" after a change.
#[test]
fn in_a_window_the_choosers_show_their_tiles_and_a_click_loads_one() {
    for size in ["960x640", "1440x900"] {
        let dir = TempDir::new("tangents-room-presets-window");
        let a = app(&dir);
        let Ok(mut look) = crate::look::Look::new(a) else {
            eprintln!("no GPU: skipped");
            return;
        };
        look.step("scale=1").unwrap();
        look.step(&format!("size={size}")).unwrap();
        look.settle(&[]);
        let r = look.app.room_panel_rect();
        assert!(look.app.room.find.panel_h <= r.width, "{size}: the card {} high, {} wide", look.app.room.find.panel_h, r.width);
        let at = |t: &[(String, iced::Rectangle)], w: &str| t.iter().find(|(s, _)| s == w).map(|(_, r)| *r);
        let t = texts(&mut look);
        let chooser = at(&t, "sound").unwrap_or_else(|| panic!("{size}: the sound chooser"));
        assert!(r.contains(chooser.center()), "{size}: on the card");
        assert_eq!(t.iter().filter(|(s, _)| s == "default").count(), 2, "{size}: both name the default");
        // Open the sound chooser by its trigger: its tiles.
        look.step(&format!("click={},{}", chooser.center_x(), chooser.center_y())).unwrap();
        assert_eq!(look.app.view.popup, Some(Kind::Sound.popup()), "{size}");
        let t = texts(&mut look);
        for name in ["default", "felt", "night hall", "pressed", "save as…"] {
            assert!(at(&t, name).is_some(), "{size}: {name}");
        }
        let before = Look::of(&look.app.room);
        let tile = at(&t, "night hall").unwrap();
        look.step(&format!("click={},{}", tile.center_x(), tile.center_y() - 12.0)).unwrap();
        assert_eq!(look.app.room_preset_names().0, "night hall", "{size}: loaded by its tile");
        assert!(Look::of(&look.app.room).same(&before), "{size}: the look & feel as it was");
        // The look & feel's chooser: a tile loads it, the sound as it was.
        let heard = look.app.room_sound_now().unwrap();
        let _ = look.app.update(super::presets::msg(PresetMsg::Open(Kind::Look)));
        look.settle(&[]);
        let t = texts(&mut look);
        let tile = at(&t, "blueprint").unwrap_or_else(|| panic!("{size}: blueprint"));
        look.step(&format!("click={},{}", tile.center_x(), tile.center_y() - 12.0)).unwrap();
        assert_eq!(look.app.room_preset_names(), ("night hall".to_string(), "blueprint".to_string()), "{size}");
        assert!(look.app.room_sound_now().unwrap().same(&heard), "{size}: the sound as it was");
        // Changed by hand: "custom".
        let _ = look.app.update(Message::Room(RoomMsg::HatchFloor(true)));
        look.settle(&[]);
        assert!(texts(&mut look).iter().any(|(s, _)| s == "custom"), "{size}");
        assert!(Presets::is_factory(Kind::Look, "blueprint"));
    }
}
