//! The plugin's window: tangents' own view of the plate (`tangents::plugin_window`) inside a
//! window of the host's, opened there by `iced_baseview`.
//!
//! [`Hands`] is what the window reaches the plugin through: it reads values from [`Shared`],
//! sets them there, and queues the rest of what it does for the audio thread. Nothing here
//! touches the device or the host's C interface (asking the host to come for the queue is a
//! closure `ffi` hands in).

use crate::device::Shared;
use iced_baseview::baseview::WindowScalePolicy;
use iced_baseview::baseview::dpi::LogicalSize;
use iced_baseview::shell::settings::IcedBaseviewSettings;
use iced_baseview::shell::{PollSubNotifier, open_parented};
use raw_window_handle::HasWindowHandle;
use soundcraft_dsp::ContraptionReading;
use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tangents::plugin_window::{Link, Window};

/// The window's reach into its plugin.
pub struct Hands {
    shared: Arc<Shared>,
    /// Asks the host to come for what was queued (it may not be playing).
    nudge: Box<dyn Fn() + Send + Sync>,
    /// The room the host gave the window that the window has not taken yet (points).
    room: Mutex<Option<(f32, f32)>>,
    /// Whether anything of the window can be seen (kept by `ffi`; it is, until told otherwise).
    seen: Arc<AtomicBool>,
}

impl Hands {
    pub fn new(shared: Arc<Shared>, nudge: Box<dyn Fn() + Send + Sync>) -> Hands {
        Hands { shared, nudge, room: Mutex::new(None), seen: Arc::new(AtomicBool::new(true)) }
    }

    /// The host gave the window this much room (points): the window takes it when it next looks.
    pub fn give_room(&self, room: (f32, f32)) {
        if let Ok(mut held) = self.room.lock() {
            *held = Some(room);
        }
    }

    /// Where whoever watches the window says whether it can be seen.
    pub fn seen(&self) -> &Arc<AtomicBool> {
        &self.seen
    }
}

impl Link for Hands {
    fn instrument(&self) -> bool {
        self.shared.kind.instrument
    }

    fn value(&self, id: &str) -> f32 {
        self.shared.hand_value(id)
    }

    fn hold(&self, id: &str, held: bool) {
        self.shared.hand_hold(id, held);
        (self.nudge)();
    }

    fn set(&self, id: &str, value: f32) {
        self.shared.hand_set(id, value);
        (self.nudge)();
    }

    fn control(&self, controller: u8, value: u8) {
        self.shared.hand_control(controller, value);
    }

    fn wave(&self, into: &mut Vec<f32>) {
        self.shared.wave(into);
    }

    fn sounds(&self) -> Option<ContraptionReading> {
        self.shared.seen()
    }

    fn shown(&self) -> bool {
        self.seen.load(Ordering::Relaxed)
    }

    fn room(&self) -> Option<(f32, f32)> {
        self.room.lock().ok().and_then(|mut held| held.take())
    }
}

/// An open window: closed when this is dropped. To be kept and dropped on the thread that
/// opened it (the host's main thread).
///
/// (What is kept is `iced_baseview`'s handle of the window. Its type cannot be written down:
/// the library's builder hides the program's. So nothing is sent to the window through it; see
/// [`Hands::give_room`].)
pub struct Open {
    _window: Box<dyn Any>,
}

/// Opens the window inside the host's `parent`, `size` points large. `scale`: how many pixels a
/// point is, where the host says (none: as the system has it for that window).
///
/// Panics if no window can be made there (no way to draw, say): for `ffi` to catch.
pub fn open(parent: &impl HasWindowHandle, link: Arc<Hands>, size: (f32, f32), scale: Option<f64>) -> Open {
    let settings = IcedBaseviewSettings::new()
        .with_title("tg-plate")
        .with_size(LogicalSize::new(f64::from(size.0), f64::from(size.1)))
        .with_scale_policy(scale.map_or(WindowScalePolicy::SystemScaleFactor, WindowScalePolicy::ScaleFactor))
        // The host keeps its keys (its space bar still plays): the window types nothing yet.
        .with_ignore_non_modifier_keys(true)
        // Drawn when the window says so (it looks at its plugin at its own pace, and not at all
        // while it cannot be seen), not with every frame of the host's.
        .with_always_redraw(false);
    let link: Arc<dyn Link> = link;
    let window = open_parented(parent, settings, PollSubNotifier::new(), move || {
        iced_baseview::application(move || Window::new(Arc::clone(&link)), Window::update, Window::view)
            .theme(Window::theme)
            .subscription(Window::subscription)
            .run()
    });
    Open { _window: Box::new(window) }
}
