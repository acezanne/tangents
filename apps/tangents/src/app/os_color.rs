//! The system colour panel, for a track's custom colour (macOS only).
//!
//! iced has no colour panel of its own, so on macOS tangents shows AppKit's shared
//! `NSColorPanel` through the safe `objc2-app-kit` bindings (no `unsafe`). The panel does not
//! call back: while it is open the app reads its colour on every tick and gives it to the track
//! it was opened for, until the panel is closed. Elsewhere there is no system panel, and the
//! picker's hex field is the custom colour.

use iced::Color;

/// Whether this system has a colour panel.
pub const AVAILABLE: bool = cfg!(target_os = "macos");

#[cfg(target_os = "macos")]
mod mac {
    use iced::Color;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSColor, NSColorPanel, NSColorSpace};

    pub fn open(start: Color) -> bool {
        let Some(mtm) = MainThreadMarker::new() else { return false };
        let panel = NSColorPanel::sharedColorPanel(mtm);
        panel.setShowsAlpha(false);
        let c = NSColor::colorWithSRGBRed_green_blue_alpha(f64::from(start.r), f64::from(start.g), f64::from(start.b), 1.0);
        panel.setColor(&c);
        panel.makeKeyAndOrderFront(None);
        true
    }

    pub fn read() -> Option<Color> {
        let mtm = MainThreadMarker::new()?;
        if !NSColorPanel::sharedColorPanelExists(mtm) {
            return None;
        }
        let panel = NSColorPanel::sharedColorPanel(mtm);
        if !panel.isVisible() {
            return None;
        }
        let c = panel.color().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
        Some(Color::from_rgb(c.redComponent() as f32, c.greenComponent() as f32, c.blueComponent() as f32))
    }
}

/// Shows the panel starting at `start`; false where there is none (or off the main thread).
pub fn open(start: Color) -> bool {
    #[cfg(target_os = "macos")]
    {
        mac::open(start)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = start;
        false
    }
}

/// The panel's colour while it is open (none once closed).
pub fn read() -> Option<Color> {
    #[cfg(target_os = "macos")]
    {
        mac::read()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}
