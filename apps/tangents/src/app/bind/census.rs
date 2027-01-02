//! The census of the app's controls that are not built as bound controls (see `bind`): a scan
//! of the sources under `src/app` for the raw control widgets (iced's sliders, the app's fader,
//! xy pad, range slider and effect pads) outside the builders, compared file by file with the
//! list below, each with its reason. A new raw call site fails the test: make it a bound
//! control (`bound_hslider`, `bound_fader`, `bound_pad`, `bound_range`, `bound_knob`), or list it with a
//! reason. A listed one that is gone fails too: take it off the list. The "stage N" entries
//! are the migration still to do; "owner decision" ones wait for the owner (see stage 4's
//! report), "routing", "settings" and "ui only" ones stay as they are.
//!
//! A call counts as bound when its line calls a builder (`bound_pad(`, `bound_fader(`,
//! `bound_range(`, `bound_knob(`, `bound_switch(`, `bound_segments(`, `bound_toggle(`, `bound_stepper(`): the
//! builders take the widget drawn with the input mapping they give. The stepped controls drawn
//! inside a builder's closure use the marked variants (`controls::toggle_marked`,
//! `group_marked`), so a raw `controls::toggle(` or `group(` is always one not bound.
//! `Fader::new` builds a fader's look (a bound fader is given one), so it is not counted;
//! `fader::view(` is what wires one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The raw control widgets' calls.
const CALLS: &[&str] = &[
    "place_pad::view(",
    "vertical_slider(",
    "slider(",
    "fader::view(",
    "xy::view(",
    "brick::interact",
    "range::view(",
    "synth_pads::view(",
    "brick::view(",
    "brick_bands::view(",
    "space::view(",
    "dub::view(",
    "duck_ui::view(",
    "chop_ui::view(",
    "basics_ui::pad(",
    "basics_ui::eq(",
    "amp_ui::view(",
    "tune_ui::view(",
    "variance::view(",
    "pan::view(",
    // The stepped controls (stage 4): toggles, choices in segments, steppers, switches.
    "controls::toggle(",
    "controls::toggle_low(",
    "toggle_in(",
    "controls::group(",
    "controls::group_around(",
    "controls::group_sm(",
    "group_padded(",
    "group_tipped(",
    "controls::stepper(",
    "switch::view(",
];

/// Each raw call site allowed: the file (under `src/app`), the call, how many, and why.
const ALLOWED: &[(&str, &str, usize, &str)] = &[
    ("session_export.rs", "controls::group_sm(", 1, "ui only: the file format an export is written in"),
    ("session_strips.rs", "vertical_slider(", 1, "ui only: a strip's vertical zoom (how it is seen)"),
    ("session_strips.rs", "controls::group(", 1, "ui only: how the strip draws the sound"),
    ("arrange_view.rs", "controls::group(", 2, "ui only: the notes coloured by track or by note (the look); the lanes' tool, pointer or pencil"),
    ("audio_view.rs", "controls::group(", 2, "owner decision: an audio track's loop or one-shot; settings: the recording helper's mono or stereo"),
    ("audio_view.rs", "group_padded(", 1, "owner decision: an audio loop's bars"),
    ("audio_view.rs", "controls::stepper(", 4, "owner decision: an audio loop's bars and pitch (twice); settings: the recording helper's input"),
    (
        "audio_view.rs",
        "toggle_in(",
        6,
        "owner decision: an audio track's crossfade, keep pitch, follow key and chords, keep playing and repeat; settings: the recording helper's monitor and multi",
    ),
    ("chord_panel.rs", "controls::toggle(", 1, "ui only: play on hover"),
    ("chord_panel.rs", "controls::toggle_low(", 1, "settings: whether the transition's settings hold for every chord"),
    ("chords.rs", "controls::group(", 1, "routing: an instrument's chord role"),
    ("chords.rs", "controls::toggle(", 1, "owner decision: the lead-in's held notes (they change the sound, and are not a target yet)"),
    ("device_view.rs", "controls::toggle(", 3, "routing: a midi device's send on open, drum notes, nrpn null"),
    ("devices.rs", "controls::group_sm(", 1, "settings: the audio device's rate (follow project · leave as is)"),
    ("drum_fx.rs", "group_tipped(", 1, "routing: the chain a drum track's fx tab shows, or the one a pad is on (a · b)"),
    ("drum_record.rs", "controls::group(", 2, "recording setting: a drum take's add or replace, and its timing played or grid"),
    ("drum_switch.rs", "group_tipped(", 2, "routing: the drum switch (internal · plug-in · off) and its kits, as the instrument switch (the kits the drum header's kit group, plain there too)"),
    ("export.rs", "controls::group(", 1, "settings: what a mixdown renders"),
    ("export.rs", "controls::stepper(", 1, "settings: the export's repeats"),
    ("extract.rs", "controls::group(", 2, "settings: an extraction's octave and source"),
    ("extract.rs", "controls::toggle(", 1, "settings: an extraction's options"),
    ("inst_switch.rs", "group_tipped(", 1, "routing: the instrument switch (owner decision)"),
    ("kits_view.rs", "controls::group(", 1, "settings: the kit editor's sorted sets (owner decision: kit choice)"),
    ("look_type.rs", "controls::group_sm(", 2, "ui only: the typography trial (typeface, in two capsules; weight)"),
    ("look_type.rs", "controls::stepper(", 1, "ui only: the typography trial (text size)"),
    ("events.rs", "controls::group_sm(", 2, "settings: the events lane shown or hidden; audio in's channels"),
    ("events.rs", "controls::stepper(", 2, "settings: audio in's threshold and hold"),
    ("events.rs", "toggle_in(", 1, "ui only: idle time shown or hidden in the open lane (nothing that sounds)"),
    ("look_feel.rs", "controls::group_sm(", 10, "settings: look & feel (mode; the background's gradient; drawing: autorepeat (twice), wrap round, shapes from notes; auto-automate; timing; note colours by)"),
    ("matrix_view.rs", "controls::group(", 3, "the matrix window: a stick's mode, the picker's filters (ui only)"),
    ("matrix_view.rs", "controls::toggle(", 2, "the matrix window: a row's own tangent and rate shaping (not a target)"),
    ("movement.rs", "controls::group(", 4, "ui only: the move menu's own options (wait, length, detail, modes)"),
    ("panel.rs", "controls::group_around(", 2, "owner decision: a drum row's variation (folded to one row, and unfolded)"),
    ("panel.rs", "controls::stepper(", 1, "routing: midi out's channel"),
    ("panel.rs", "controls::toggle(", 3, "routing: midi out; a gamepad's mapping: spring and gyro → sends"),
    ("panel.rs", "toggle_in(", 2, "owner decision: the head's mute and solo, the mixer strip's own (not matrix targets there either: the strip's beads are plain buttons)"),
    ("parts.rs", "controls::group(", 1, "owner decision: a part's snap"),
    ("parts.rs", "controls::stepper(", 1, "owner decision: a part's start"),
    ("piano_room/panel.rs", "controls::group(", 3, "ui only: a dropped midi file's tempo (as written or fixed), the piano room's holographic notes' colouring, their direction and the pane's extension (kept in the prefs)"),
    ("piano_room/panel.rs", "range::view(", 5, "ui only: a dropped midi file's speed, the roll's scrub velocity damper, the metronome's click level, how the piano room's piano and its holographic pane are drawn (lines, textures, gloss; the pane's sliders; kept in the prefs). The room's sound is the inspector's own bound controls on the room's document (see `piano_room::doc`)"),
    ("panel/contraption.rs", "slider(", 1, "ui only: how far the arrangement round a floating contraption is dimmed (kept in the prefs)"),
    ("panel/contraption.rs", "controls::toggle(", 7, "ui only: whether the notes that strike a floating contraption move its exciters and whether it is drawn moving less (kept in the prefs), whether what a gamepad moves of it snaps back (kept in the project); in the bar under tg-plate, exciter 1's `on`, which is always on and says nothing, and exciter 2's, which is drawn inside the bound builder of the plate's `exciters` (see `con_picked`); so are the sensors' `on` there, inside the bound builders of the plate's `sensors` and of the workshop's `sensor1_on` and `sensor2_on`"),
    ("piano_room/scrub.rs", "slider(", 1, "ui only: the piano room's roll zoom (kept in the prefs)"),
    ("super_view.rs", "controls::toggle(", 3, "ui only: the chord sheet's grid lit by the notes held, its bright fills and dimming of off-scale chords"),
    ("super_view.rs", "group_padded(", 1, "ui only: the chord sheet's columns' order"),
    ("wall/view.rs", "controls::group(", 1, "ui only: which plugins' editors the plugin wall shows (instruments, fx or both)"),
    ("super_panel.rs", "controls::group(", 3, "ui only: the chord sheet's columns' first root, and its names' colour (auto, high contrast, fixed); in the piano room, how a chord takes the loop's notes along, a setting of its own document, where nothing can be automated"),
    ("super_panel.rs", "controls::group_sm(", 1, "ui only: the chord sheet's names' weights"),
    ("super_panel.rs", "slider(", 1, "ui only: the chord sheet's display options (dimming, shades, font size, dark tint, flip threshold; kept in the prefs)"),
    ("key_panel.rs", "controls::group_sm(", 2, "ui only: what the panel chooses, the project's key or a modulation; the key's notes on a staff or as tablature (the chord sheet's narrow form)"),
    ("piano_room/panel.rs", "xy::view(", 2, "ui only: the piano room's candles and floor (kept in the prefs)"),
    ("rec_lane.rs", "toggle_in(", 1, "ui only: a take lane's repeat (its pick's playback)"),
    ("rig.rs", "controls::stepper(", 1, "settings: a device's midi channel"),
    ("roll_record.rs", "controls::group(", 1, "ui only: a recording's replace or add"),
    ("roll_record.rs", "controls::stepper(", 1, "recording setting: what a take's notes snap to"),
    ("roll_take.rs", "controls::group(", 1, "owner decision: a piano roll take's loop or play through"),
    ("roll_take.rs", "controls::stepper(", 1, "owner decision: a piano roll take's window"),
    ("sing.rs", "controls::group(", 1, "settings: audio to notes: a lead or a bass line sung"),
    ("sing.rs", "controls::stepper(", 3, "settings: audio to notes: the input channel heard, the octave the notes are moved by, what they snap to"),
    ("sing.rs", "controls::toggle(", 1, "settings: audio to notes: whether the notes sound while they come in"),
    ("sing.rs", "fader::view(", 1, "settings: audio to notes: the input's level a note is struck at"),
    ("tips.rs", "controls::group(", 1, "owner decision: drum variation (the tips panel)"),
    (
        "audio_view.rs",
        "fader::view(",
        2,
        "stage 5: an audio track's stretch and grain (no matrix target yet); the recording helper's input gain (settings)",
    ),
    ("bug.rs", "vertical_slider(", 1, "ui only: how much the bug dances (kept in the prefs)"),
    ("brush.rs", "vertical_slider(", 1, "tool default: the brush's size and pressure"),
    ("controllers.rs", "slider(", 1, "settings: a controller's dead zone"),
    ("look_feel.rs", "slider(", 5, "settings: look & feel (note colours' depth; transitions: speed, easing; ghost note and playhead opacity: UI only)"),
    ("matrix_view.rs", "fader::view(", 1, "a matrix row's own gain, in the window and, the same one, on a derivative's targets in the shape panel (the row's own shaping, not a target)"),
    ("matrix_view.rs", "slider(", 1, "the matrix window: a row's own slew (the row's own shaping, not a target)"),
    ("matrix_view.rs", "xy::view(", 2, "the matrix window: a row's own transformer (speed, depth)"),
    ("panel.rs", "basics_ui::eq(", 2, "bound inline: each band's handle sends a bound pad's message (tg-basics' graph, and tg-brick premium's)"),
    ("panel.rs", "brick_bands::view(", 1, "bound inline: each band's puck sends a bound pad's message (tg-brick premium's band pad); its crossovers are not bound"),
    ("panel.rs", "fader::view(", 1, "ui: tg-basics' makeup while auto (a press takes over)"),
    ("settings_view.rs", "slider(", 1, "settings: a track's swing override"),
    ("time_warp.rs", "slider(", 1, "tool default: the amount of the shuffle its button draws into a time warp's curve (the curve is the sound's)"),
    ("tips.rs", "slider(", 2, "stage 5: the selection's velocity and a brush stroke's expression (the tips panel)"),
    ("zoom.rs", "slider(", 1, "ui only: the horizontal zoom"),
    ("zoom.rs", "vertical_slider(", 1, "ui only: the vertical zoom"),
];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("src readable").flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Whether `file` (relative to `src/app`) is scanned: not the builders, not tests.
fn scanned(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    !(file == "bind.rs" || file.starts_with("bind/") || name == "tests.rs" || name.ends_with("_tests.rs") || file.contains("/tests/"))
}

/// The raw calls on a line of code (its comment cut off), each once per occurrence.
fn calls_on(line: &str) -> Vec<&'static str> {
    let code = line.split("//").next().unwrap_or("");
    if ["bound_pad(", "bound_fader(", "bound_range(", "bound_hslider(", "bound_knob(", "bound_switch(", "bound_segments(", "bound_toggle(", "bound_stepper("]
        .iter()
        .any(|b| code.contains(b))
    {
        return Vec::new();
    }
    let mut out = Vec::new();
    for call in CALLS {
        for (i, _) in code.match_indices(call) {
            let before = code[..i].chars().next_back();
            // `slider(` alone: iced's (not `vertical_slider(`, not a method `.slider(`, not a
            // function's own name).
            if *call == "slider(" && (before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.') || code.contains("fn ")) {
                continue;
            }
            out.push(*call);
        }
    }
    out
}

/// Per (file, call): the raw call sites found, as `file:line`.
fn census() -> BTreeMap<(String, &'static str), Vec<String>> {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("app");
    let mut files = Vec::new();
    walk(&app, &mut files);
    assert!(files.len() > 50, "found the sources ({})", files.len());
    let mut found: BTreeMap<(String, &'static str), Vec<String>> = BTreeMap::new();
    for f in files {
        let rel = f.strip_prefix(&app).expect("under src/app").to_string_lossy().replace('\\', "/");
        if !scanned(&rel) {
            continue;
        }
        let text = std::fs::read_to_string(&f).expect("readable");
        for (n, line) in text.lines().enumerate() {
            for call in calls_on(line) {
                found.entry((rel.clone(), call)).or_default().push(format!("{rel}:{}", n + 1));
            }
        }
    }
    found
}

#[test]
fn the_scan_tells_raw_calls_from_bound_ones() {
    assert_eq!(calls_on("let s = slider(0.0..=1.0, v, f);"), vec!["slider("]);
    assert_eq!(calls_on("vertical_slider(0.0..=1.0, v, on)"), vec!["vertical_slider("]);
    assert!(calls_on("let r = self.slider(s, \"x\", r, &ids, v);").is_empty());
    assert!(calls_on("fn slider(&self) -> Element<'_, Message> {").is_empty());
    assert!(calls_on("self.bound_pad(axes, None, |on| synth_pads::view(pad, on), apply)").is_empty());
    assert!(calls_on("self.bound_knob(axes, host, |on| pan::view(p, on), apply)").is_empty());
    assert!(calls_on("// fader::view(f, on) in a comment").is_empty());
    assert_eq!(calls_on("self.pickable(fader::view(f, move |i| m(i)))"), vec!["fader::view("]);
}

/// Every raw control call site under `src/app` is listed with its reason (see the module
/// notes); the list says which controls are not bound controls yet.
#[test]
fn every_raw_control_outside_the_builders_is_listed() {
    let found = census();
    let mut wrong = Vec::new();
    for ((file, call), sites) in &found {
        let listed = ALLOWED.iter().find(|(f, c, _, _)| f == file && c == call).map_or(0, |a| a.2);
        if sites.len() != listed {
            wrong.push(format!("{file} `{call}`: {} found, {listed} listed: {}", sites.len(), sites.join(", ")));
        }
    }
    for (file, call, n, _) in ALLOWED {
        if !found.contains_key(&((*file).to_string(), *call)) {
            wrong.push(format!("{file} `{call}`: none found, {n} listed (take it off the list)"));
        }
    }
    assert!(
        wrong.is_empty(),
        "raw controls outside the bound builders (bind one, or list it in bind/census.rs with its reason):\n{}",
        wrong.join("\n")
    );
    assert!(ALLOWED.iter().all(|a| !a.3.is_empty()), "every entry has its reason");
}
