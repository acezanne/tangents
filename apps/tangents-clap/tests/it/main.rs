//! The built library, loaded as a host loads it: through tangents' own CLAP host
//! (`soundcraft_clap_host`), which finds it in a folder, asks what is in it, makes the plugins and
//! plays them. What the host is told and what it hears are checked against the devices themselves.

use soundcraft_dsp::{Plugin, Unit};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tangents_clap::params::host_id;

const FX: &str = "clap:audio.tangents.tg-plate.fx";
const INSTRUMENT: &str = "clap:audio.tangents.tg-plate.instrument";
const BLOCK: usize = 256;

/// A folder with the library in it as `tangents.clap`, told to the host once.
fn installed() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let name = if cfg!(target_os = "macos") {
            "libtangents_clap.dylib"
        } else if cfg!(windows) {
            "tangents_clap.dll"
        } else {
            "libtangents_clap.so"
        };
        let built = built(name).expect("the built library");
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("tangents-clap-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        if cfg!(target_os = "macos") {
            let inside = dir.join("tangents.clap/Contents/MacOS");
            std::fs::create_dir_all(&inside).unwrap();
            std::fs::copy(&built, inside.join("tangents")).unwrap();
        } else {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::copy(&built, dir.join("tangents.clap")).unwrap();
        }
        assert_eq!(soundcraft_clap_host::add_search_dir(&dir), tangents_clap::kinds::KINDS.len());
        dir
    })
}

/// The library as cargo built it for these tests. Cargo builds it first but does not say where:
/// beside this test binary's folder, or (newer cargos) in a folder of its own under the same
/// profile's `build/tangents-clap`. Of those there may be builds left from before: the newest is ours.
fn built(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut found: Vec<PathBuf> = Vec::new();
    for dir in exe.ancestors().skip(1).take(5) {
        found.extend([dir.join(name), dir.join("deps").join(name)]);
        let builds = std::fs::read_dir(dir.join("build").join(env!("CARGO_PKG_NAME"))).into_iter().flatten().flatten();
        found.extend(builds.map(|build| build.path().join("out").join(name)));
    }
    let made = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    found.into_iter().filter_map(|p| Some((made(&p)?, p))).max().map(|(_, p)| p)
}

fn hosted(id: &str) -> Box<dyn Plugin> {
    installed();
    let mut p = soundcraft_clap_host::create(id).unwrap_or_else(|| panic!("the host cannot make {id}"));
    p.prepare(48_000.0, BLOCK, 2);
    p
}

/// The host's id for the device's parameter `id`.
fn num(id: &str) -> String {
    host_id(id).to_string()
}

/// A sound to shake a plate with: clicks and a tone, the two sides apart.
fn sound(block: usize) -> Vec<Vec<f32>> {
    let at = |i: usize, side: f32| {
        let n = (block * BLOCK + i) as f32;
        0.2 * (n * 0.031 * side).sin() + if (block * BLOCK + i).is_multiple_of(1000) { 0.5 } else { 0.0 }
    };
    vec![(0..BLOCK).map(|i| at(i, 1.0)).collect(), (0..BLOCK).map(|i| at(i, 1.3)).collect()]
}

fn peak(io: &[Vec<f32>]) -> f32 {
    io.iter().flatten().fold(0.0, |p, x| p.max(x.abs()))
}

#[test]
fn a_host_finds_the_effect_and_the_instrument() {
    let found = soundcraft_clap_host::scan_paths(&[installed().to_path_buf()]);
    let fx = found.iter().find(|d| d.id == FX).expect("the effect");
    let instrument = found.iter().find(|d| d.id == INSTRUMENT).expect("the instrument");
    assert_eq!((fx.name.as_str(), fx.vendor.as_str()), ("tg-plate", "tangents"));
    assert!(!fx.is_instrument && instrument.is_instrument);
    assert!(fx.features.iter().any(|f| f == "reverb"));
    assert_eq!(fx.version, env!("CARGO_PKG_VERSION"));
}

#[test]
fn the_host_is_told_the_devices_controls_in_the_apps_words() {
    installed();
    let device = soundcraft_dsp::plugin_info("tg-plate").unwrap();
    let fx = soundcraft_clap_host::plugin_info(FX).unwrap();
    let instrument = soundcraft_clap_host::plugin_info(INSTRUMENT).unwrap();
    assert!(instrument.params.len() < fx.params.len() && fx.params.len() < device.params.len());

    let material = fx.param(&num("material")).unwrap();
    assert_eq!((material.name, material.unit), ("material", Unit::Choice));
    let own: Vec<String> = device.param("material").unwrap().choices.iter().map(|c| c.to_lowercase()).collect();
    assert_eq!(material.choices, own);

    // A control that spans decades goes by its travel; the rest by the device's own values.
    let springs = fx.param(&num("springs")).unwrap();
    assert_eq!((springs.min, springs.max), (0.0, 1.0));
    let level = fx.param(&num("level")).unwrap();
    let own = device.param("level").unwrap();
    assert_eq!((level.min, level.max, level.default), (own.min, own.max, own.default));

    // Nothing that names a track of a tangents project, and for the instrument no sound coming in.
    assert!(fx.param(&num("source")).is_none() && fx.param(&num("mix")).is_some());
    assert!(instrument.param(&num("mix")).is_none() && instrument.param(&num("drive")).is_none());
}

#[test]
fn the_host_reads_the_value_a_control_has_now() {
    let (id, info) = (num("level"), { installed(); soundcraft_clap_host::plugin_info(FX).unwrap() });
    // Windows are the main thread's, and so are their questions: a host's is named so.
    let ask = move || {
        let mut p = hosted(FX);
        let mut editor = p.editor().expect("it has a window");
        let level = info.param(&id).unwrap();
        assert_eq!(editor.value(&id), Some(level.default));
        let to = level.min + 0.25 * (level.max - level.min);
        p.set_param(&id, to);
        p.process(&mut sound(0), BLOCK);
        assert!((editor.value(&id).unwrap() - to).abs() < 1e-3);
        assert_eq!(editor.value("no such"), None);
        let material = info.param(&num("material")).unwrap();
        assert_eq!(editor.value_text(&num("material"), 2.0).as_deref(), Some(material.choices[2]));
    };
    std::thread::Builder::new().name("main".into()).spawn(ask).unwrap().join().unwrap();
}

#[test]
fn the_instrument_is_played_by_the_hosts_notes() {
    let mut p = hosted(INSTRUMENT);
    let mut io = vec![vec![0.0; BLOCK]; 2];
    p.process(&mut io, BLOCK);
    assert_eq!(peak(&io), 0.0, "silent until it is struck");
    p.note_on(32, 57, 110);
    let mut loudest = 0.0f32;
    for _ in 0..8 {
        io.iter_mut().for_each(|c| c.fill(0.0));
        p.process(&mut io, BLOCK);
        loudest = loudest.max(peak(&io));
    }
    assert!(loudest > 1e-4, "a note strikes it: {loudest}");
    assert!(io[0] != io[1], "its two pickups hear it apart");
}

#[test]
fn the_effect_in_a_host_sounds_as_the_device_does_in_the_app() {
    let mut inside = soundcraft_dsp::create("tg-plate").unwrap();
    inside.prepare(48_000.0, BLOCK, 2);
    inside.reset();
    let mut outside = hosted(FX);
    // Away from the defaults: a choice, a control by its travel, one by its value.
    let device = soundcraft_dsp::plugin_info("tg-plate").unwrap();
    let travel = device.param("size").unwrap().to_normalized(40.0);
    let size = device.param("size").unwrap().from_normalized(travel);
    for (id, own, hosts) in [("material", 3.0, 3.0), ("size", size, travel), ("mix", 80.0, 80.0)] {
        assert!(inside.set_param(id, own));
        assert!(outside.set_param(&num(id), hosts), "{id}");
    }
    let mut heard = 0.0f32;
    for block in 0..24 {
        let (mut a, mut b) = (sound(block), sound(block));
        if block == 6 {
            inside.note_on(100, 64, 90);
            outside.note_on(100, 64, 90);
        }
        inside.process(&mut a, BLOCK);
        outside.process(&mut b, BLOCK);
        assert!(a == b, "block {block} differs");
        heard = heard.max(peak(&b));
    }
    assert!(heard > 1e-3);
}

#[test]
fn a_host_keeps_the_settings_and_brings_them_back() {
    let mut a = hosted(FX);
    const SET: [(&str, f32); 3] = [("material", 6.0), ("damping", 0.7), ("high_cut", 0.4)];
    for (id, value) in SET {
        assert!(a.set_param(&num(id), value));
    }
    // (The values reach the plugin with the next block.)
    a.process(&mut sound(0), BLOCK);
    let kept = a.save_state().expect("its settings");
    assert!(kept.starts_with(b"tangents-clap 1\ntg-plate\n"));

    let mut b = hosted(FX);
    assert!(b.load_state(&kept));
    assert!(!b.load_state(b"not settings"), "anything else is refused");
    for id in ["material", "damping", "high_cut", "level"] {
        // (As near as a value is after going to the device's own units and back.)
        let (was, is) = (a.param(&num(id)).unwrap(), b.param(&num(id)).unwrap());
        assert!((was - is).abs() < 1e-5, "{id}: {was} kept, {is} brought back");
    }
    // And they are what plays, not only what is shown: as one set to the same by hand.
    let mut c = hosted(FX);
    for (id, value) in SET {
        assert!(c.set_param(&num(id), value));
    }
    for block in 0..8 {
        let (mut x, mut y) = (sound(block), sound(block));
        b.process(&mut x, BLOCK);
        c.process(&mut y, BLOCK);
        assert!(x == y, "block {block} differs");
    }
}

mod as_vst3 {
    //! The same library in a VST3 bundle, through tangents' own VST3 host: what `clap-wrapper`
    //! makes of the CLAP plugins.

    use super::{BLOCK, built, sound};
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    /// The classes of the library packed as `tangents.vst3` (as `bundle.sh` packs it).
    fn classes() -> &'static [soundcraft_vst3_host::Vst3Descriptor] {
        static CLASSES: OnceLock<Vec<soundcraft_vst3_host::Vst3Descriptor>> = OnceLock::new();
        CLASSES.get_or_init(|| {
            let (name, inside, as_name) = if cfg!(target_os = "macos") {
                ("libtangents_clap.dylib", "Contents/MacOS".to_string(), "tangents")
            } else if cfg!(windows) {
                ("tangents_clap.dll", format!("Contents/{}-win", std::env::consts::ARCH), "tangents.vst3")
            } else {
                ("libtangents_clap.so", format!("Contents/{}-linux", std::env::consts::ARCH), "tangents.so")
            };
            let built = built(name).expect("the built library");
            let bundle: PathBuf =
                Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("tangents-vst3-install-{}", std::process::id())).join("tangents.vst3");
            let _ = std::fs::remove_dir_all(&bundle);
            std::fs::create_dir_all(bundle.join(&inside)).unwrap();
            std::fs::copy(&built, bundle.join(&inside).join(as_name)).unwrap();
            let dir = bundle.parent().unwrap();
            assert_eq!(soundcraft_vst3_host::add_search_dir(dir), tangents_clap::kinds::KINDS.len(), "the host finds both in the bundle");
            soundcraft_vst3_host::scan_paths(&[dir.to_path_buf()])
        })
    }

    #[test]
    fn both_plugins_are_there_an_effect_and_an_instrument() {
        let classes = classes();
        assert_eq!(classes.len(), tangents_clap::kinds::KINDS.len(), "{classes:?}");
        let named = |name: &str| classes.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no {name} among {classes:?}"));
        assert!(!named("tg-plate").is_instrument);
        assert!(named("tg-plate (instrument)").is_instrument);
        assert_ne!(named("tg-plate").class_id, named("tg-plate (instrument)").class_id);
    }

    #[test]
    fn the_effect_rings_on_after_the_sound_and_shows_its_parameters() {
        let class = classes().iter().find(|c| !c.is_instrument).unwrap();
        let mut p = soundcraft_vst3_host::instantiate(&class.id).unwrap();
        p.prepare(48_000.0, BLOCK, 2);
        let shown = soundcraft_vst3_host::plugin_info(&class.id).map_or(0, |i| i.params.len());
        assert!(shown > 10, "{shown} parameters");
        let mut io = sound(BLOCK);
        p.process(&mut io, BLOCK);
        let mut rest = vec![vec![0.0_f32; BLOCK]; 2];
        for _ in 0..8 {
            rest.iter_mut().for_each(|c| c.fill(0.0));
            p.process(&mut rest, BLOCK);
        }
        let peak = rest.iter().flatten().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(peak > 1e-5, "the plate still rings: {peak}");
    }
}
