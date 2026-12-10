//! The scenes, and the windowed captures (`--screenshot <file.png> typing` and
//! `--screenshot-surge <file.png>`; every other `--screenshot` is drawn offscreen: see `look`):
//! the window captures itself with iced's `window::screenshot`, writes a PNG and closes. A way to check the look, and
//! plugin hosting under iced's event loop, without any outside tool. Nothing is read from or
//! written to the user's projects.

use iced::window::Screenshot;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long the capture waits for the window, fonts and layout to settle.
const SETTLE: Duration = Duration::from_millis(900);
/// How long the Surge capture plays with the editor open before it captures.
const SURGE_RUN: Duration = Duration::from_secs(2);
/// How long the typing scene waits for keys from outside.
const TYPING: Duration = Duration::from_secs(5);

/// What is on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    /// A new project, as the app opens without saved projects.
    Plain,
    /// Notes, drum hits, a selection, two bars, the synth pane open.
    Populated,
    /// The populated project lengthened to eight bars: wider than the window, so the editors
    /// scroll (scrolled part way, the scrollbar showing).
    Scroll,
    /// The same with the drum grid collapsed and the synth pane folded away.
    Collapsed,
    /// The populated project with the mode list open and filtered.
    Menu,
    /// The drum instrument list open.
    DrumMenu,
    /// The populated project with two drum rows muted and the pointer (simulated) over a row's
    /// name, so its speaker shows.
    DrumMute,
    /// The populated project with automation on the synth's cutoff (and resonance), the lane
    /// showing the cutoff with a point selected and the keyboard on the lane.
    Automation,
    /// The same with the lane folded to its header.
    AutomationCollapsed,
    /// The project list open with its name field focused, held for a few seconds so keys can be
    /// typed into the window from outside (checks that text fields take typing).
    Typing,
    /// Surge XT as the synth: playing, its editor open; reports whether it worked.
    Surge,
    /// A new project with the canvas shown, empty.
    Canvas,
    /// The demo with shapes in three instruments on the canvas, one selected.
    CanvasShapes,
    /// The same while playing, the playhead mid-arrangement (fixed, not running).
    CanvasPlaying,
    /// The demo and shapes with the piano roll shown: the shapes' notes as ghosts.
    RollGhosts,
    /// Shape editing: the curve selected, an anchor of it selected with its handles out.
    CanvasAnchors,
    /// Shape editing: several shapes selected, the transform box around them.
    CanvasBox,
    /// Shape editing: shapes rotated, skewed and mirrored, the rotated one selected.
    CanvasTransformed,
    /// The populated project with the spectrum showing a test signal (bass, a chord of saws, a
    /// little noise) and some shuffle.
    Spectrum,
    /// The panel on the drums' tab: the pad mixer, a pad chosen, two pads muted.
    PanelDrums,
    /// The panel on the main output's tab: the aux returns (a reverb, opened; a delay) and an
    /// insert.
    PanelMain,
    /// The synth's tab with its sends set: the xy pad in the head.
    PanelXy,
    /// The effect chooser open on the drums' tab.
    PanelFxMenu,
    /// The main tab with two inserts, one opened to its parameters.
    PanelFx,
    /// Three instruments with shapes on the canvas, the mixer's meters lit (fixed readings), some
    /// strips panned and set.
    PanelMeters,
    /// Several drum tracks: the meters scene with a second drum track (the mixer's strips).
    Drums2Mixer,
    /// Two drum tracks stacked, each its own kit and hits.
    Drums2Stacked,
    /// The same, the top one showing only its used rows.
    Drums2Hide,
    /// The same, the pointer over an empty cell of the default grid (the ghost hit).
    Drums2Ghost,
    /// Three instruments on the canvas, the second soloed: the others recede.
    SoloDim,
    /// A one-bar project, its grid centred under the play button: with the panel open, and
    /// folded.
    CyclesCentred,
    CyclesCentredFolded,
    /// The synth's override section open, its key overridden.
    CyclesOverride,
    /// The grid menu open, a number typed in its field.
    CyclesGridMenu,
    /// Two drum tracks, the added one on 1/7, the default on 1/16.
    CyclesDrumsOdd,
    /// The colour picker open on the synth's tab.
    CyclesColour,
    /// Audio tracks (made-up audio) above the drums: a one-bar loop over four bars and a
    /// field recording as a one-shot from bar 2, running past the end; the loop inspected.
    AudioLanes,
    /// The same, the one-shot inspected (its pitch shifted).
    AudioOneShot,
    /// The same with the meters lit: the audio tracks' strips in the mixer.
    AudioMixer,
    /// A file dragged over the window: the drop highlight.
    AudioDrop,
    /// The one-shot inspected, keeping playing across wraps (fading into the edge).
    AudioKeep,
}

impl Scene {
    pub fn parse(s: &str) -> Option<Scene> {
        Some(match s {
            "plain" => Scene::Plain,
            "populated" => Scene::Populated,
            "scroll" => Scene::Scroll,
            "collapsed" => Scene::Collapsed,
            "menu" => Scene::Menu,
            "drum-menu" => Scene::DrumMenu,
            "drum-mute" => Scene::DrumMute,
            "automation" => Scene::Automation,
            "automation-collapsed" => Scene::AutomationCollapsed,
            "typing" => Scene::Typing,
            "canvas" => Scene::Canvas,
            "canvas-shapes" => Scene::CanvasShapes,
            "canvas-playing" => Scene::CanvasPlaying,
            "roll-ghosts" => Scene::RollGhosts,
            "canvas-anchors" => Scene::CanvasAnchors,
            "canvas-box" => Scene::CanvasBox,
            "canvas-transformed" => Scene::CanvasTransformed,
            "spectrum" => Scene::Spectrum,
            "panel-drums" => Scene::PanelDrums,
            "panel-main" => Scene::PanelMain,
            "panel-xy" => Scene::PanelXy,
            "panel-fx-menu" => Scene::PanelFxMenu,
            "panel-fx" => Scene::PanelFx,
            "panel-meters" => Scene::PanelMeters,
            "drums2-mixer" => Scene::Drums2Mixer,
            "drums2-stacked" => Scene::Drums2Stacked,
            "drums2-hide" => Scene::Drums2Hide,
            "drums2-ghost" => Scene::Drums2Ghost,
            "solo-dim" => Scene::SoloDim,
            "cycles-centred" => Scene::CyclesCentred,
            "cycles-centred-folded" => Scene::CyclesCentredFolded,
            "cycles-override" => Scene::CyclesOverride,
            "cycles-grid-menu" => Scene::CyclesGridMenu,
            "cycles-drums-odd" => Scene::CyclesDrumsOdd,
            "cycles-colour" => Scene::CyclesColour,
            "audio-lanes" => Scene::AudioLanes,
            "audio-one-shot" => Scene::AudioOneShot,
            "audio-mixer" => Scene::AudioMixer,
            "audio-drop" => Scene::AudioDrop,
            "audio-keep" => Scene::AudioKeep,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub path: PathBuf,
    pub scene: Scene,
}

/// A capture in progress.
#[derive(Debug)]
pub struct Shot {
    pub plan: Plan,
    /// The screenshot task is out.
    pub requested: bool,
    pub started: Instant,
    /// Surge capture: whether the setup ran, what `open_editor` returned, the loudest track meter
    /// peak seen so far.
    pub surge_started: bool,
    pub editor: Option<Result<(), String>>,
    pub peak: f32,
}

impl Shot {
    pub fn new(plan: Plan) -> Shot {
        Shot { plan, requested: false, started: Instant::now(), surge_started: false, editor: None, peak: 0.0 }
    }

    pub fn path(&self) -> &Path {
        &self.plan.path
    }

    pub fn is_surge(&self) -> bool {
        self.plan.scene == Scene::Surge
    }

    /// Whether the Surge setup should run now (once, after the window has settled).
    pub fn surge_due(&self, now: Instant) -> bool {
        self.is_surge() && !self.surge_started && now.duration_since(self.started) >= SETTLE
    }

    /// Whether it is time to ask for the screenshot.
    pub fn due(&self, now: Instant) -> bool {
        let wait = match self.plan.scene {
            Scene::Surge => SETTLE + SURGE_RUN,
            Scene::Typing => SETTLE + TYPING,
            _ => SETTLE,
        };
        !self.requested && now.duration_since(self.started) >= wait
    }
}

/// Writes the window's pixels to a PNG at full (physical) resolution.
pub fn save(path: &Path, shot: &Screenshot) -> Result<(), String> {
    let (w, h) = (shot.size.width, shot.size.height);
    let buf = image::RgbaImage::from_raw(w, h, shot.rgba.to_vec()).ok_or("screenshot size does not match its pixels")?;
    buf.save(path).map_err(|e| e.to_string())
}
