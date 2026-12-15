//! The census of the app's controls that are not built as bound controls (see `bind`): a scan
//! of the sources under `src/app` for the raw control widgets (iced's sliders, the app's fader,
//! xy pad, range slider and effect pads) outside the builders, compared file by file with the
//! list below, each with its reason. A new raw call site fails the test: make it a bound
//! control (`bound_hslider`, `bound_fader`, `bound_pad`, `bound_range`), or list it with a
//! reason. A listed one that is gone fails too: take it off the list. The "stage N" entries
//! are the migration still to do.
//!
//! A call counts as bound when its line calls a builder (`bound_pad(`, `bound_fader(`,
//! `bound_range(`): the builders take the widget drawn with the input mapping they give.
//! `Fader::new` builds a fader's look (a bound fader is given one), so it is not counted;
//! `fader::view(` is what wires one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The raw control widgets' calls.
const CALLS: &[&str] = &[
    "vertical_slider(",
    "slider(",
    "fader::view(",
    "xy::view(",
    "brick::interact",
    "range::view(",
    "synth_pads::view(",
    "brick::view(",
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
];

/// Each raw call site allowed: the file (under `src/app`), the call, how many, and why.
const ALLOWED: &[(&str, &str, usize, &str)] = &[
    (
        "audio_view.rs",
        "fader::view(",
        2,
        "stage 5: an audio track's stretch and grain (no matrix target yet); the recording helper's input gain (settings)",
    ),
    ("brush.rs", "slider(", 2, "tool default: the brush's smoothing and expression"),
    ("brush.rs", "vertical_slider(", 1, "tool default: the brush's size and pressure"),
    ("controllers.rs", "slider(", 1, "settings: a controller's dead zone"),
    ("look_feel.rs", "slider(", 1, "settings: look & feel (note colours' depth)"),
    ("matrix_view.rs", "slider(", 4, "the matrix window: a row's own gain and slew; stage 3: a row's physics settings (through the tables)"),
    ("matrix_view.rs", "xy::view(", 2, "the matrix window: a row's own transformer (speed, depth)"),
    ("multitrack.rs", "fader::view(", 1, "stage 3: a multitrack group's channel level (a mixer strip)"),
    ("multitrack.rs", "pan::view(", 1, "stage 3: a multitrack group's channel pan (a mixer strip)"),
    ("panel.rs", "basics_ui::eq(", 1, "bound inline: each band's handle sends a bound pad's message (tg-basics' graph)"),
    ("panel.rs", "fader::view(", 3, "stage 3: the mixer strip's volume faders (two); ui: tg-basics' makeup while auto (a press takes over)"),
    ("panel.rs", "pan::view(", 1, "stage 3: the mixer strip's pan"),
    ("panel.rs", "slider(", 1, "stage 3: the pan popover"),
    ("panel.rs", "xy::view(", 1, "stage 3: the sends pad"),
    ("physics.rs", "slider(", 1, "stage 3: a tangent's physics settings (through the tables)"),
    ("settings_view.rs", "slider(", 1, "settings: a track's swing override"),
    ("tips.rs", "slider(", 2, "stage 5: the selection's velocity and a brush stroke's expression (the tips panel)"),
    ("variance.rs", "variance::view(", 1, "stage 3: the variance pad"),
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
    if ["bound_pad(", "bound_fader(", "bound_range(", "bound_hslider("].iter().any(|b| code.contains(b)) {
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
