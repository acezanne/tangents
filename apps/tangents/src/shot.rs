//! `--screenshot <file.png>` and `--screenshot-surge <file.png>`: the window captures itself with
//! iced's `window::screenshot`, writes a PNG and closes. A way to check the look, and plugin hosting
//! under iced's event loop, without any outside tool.

use iced::window::Screenshot;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long the plain capture waits for the window, fonts and layout to settle.
const SETTLE: Duration = Duration::from_millis(800);
/// How long the Surge capture plays with the editor open before it captures.
const SURGE_RUN: Duration = Duration::from_secs(2);

/// Which capture to make.
#[derive(Clone, Debug)]
pub enum Plan {
    Window(PathBuf),
    /// Switch to Surge XT, play, open its editor, run the tick loop a while, report, capture.
    Surge(PathBuf),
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
        match &self.plan {
            Plan::Window(p) | Plan::Surge(p) => p,
        }
    }

    pub fn is_surge(&self) -> bool {
        matches!(self.plan, Plan::Surge(_))
    }

    /// Whether the Surge setup should run now (once, after the window has settled).
    pub fn surge_due(&self, now: Instant) -> bool {
        self.is_surge() && !self.surge_started && now.duration_since(self.started) >= SETTLE
    }

    /// Whether it is time to ask for the screenshot.
    pub fn due(&self, now: Instant) -> bool {
        let wait = if self.is_surge() { SETTLE + SURGE_RUN } else { SETTLE };
        !self.requested && now.duration_since(self.started) >= wait
    }
}

/// Writes the window's pixels to a PNG at full (physical) resolution.
pub fn save(path: &Path, shot: &Screenshot) -> Result<(), String> {
    let (w, h) = (shot.size.width, shot.size.height);
    let buf = image::RgbaImage::from_raw(w, h, shot.rgba.to_vec()).ok_or("screenshot size does not match its pixels")?;
    buf.save(path).map_err(|e| e.to_string())
}
