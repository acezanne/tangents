//! tangents fork: the window an Audio Unit's view is shown in when it is not inside the app's
//! own (as the VST3 host's: titled, closable, floating above the app's windows).

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSBackingStoreType, NSFloatingWindowLevel, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

/// Holds one retain of the window; main thread only.
pub struct HostWindow {
    window: *mut NSWindow,
}

// SAFETY: the pointer is only dereferenced on the main thread (every method checks
// `MainThreadMarker`); the struct merely carries the retain between threads' locks.
unsafe impl Send for HostWindow {}

impl HostWindow {
    fn get(&self) -> Option<&NSWindow> {
        MainThreadMarker::new()?;
        // SAFETY: we hold a retain of this window (from `new`) until `close`.
        unsafe { self.window.as_ref() }
    }

    pub fn new(title: &str, w: f64, h: f64) -> Result<HostWindow, String> {
        let mtm = MainThreadMarker::new().ok_or_else(|| "not on the main thread".to_string())?;
        let _app = NSApplication::sharedApplication(mtm);
        let rect = NSRect::new(NSPoint::new(200.0, 200.0), NSSize::new(w, h));
        // Not minimizable: a minimized editor would stay in the Dock like another app.
        let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable;
        // SAFETY: a freshly allocated window on the main thread; valid rect and style.
        let window =
            unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect, style, NSBackingStoreType::Buffered, false) };
        // SAFETY: we keep our own retain and release it in `close`, so AppKit must not
        // release the window when the user closes it.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&NSString::from_str(title));
        window.setLevel(NSFloatingWindowLevel);
        window.setHidesOnDeactivate(true);
        window.setExcludedFromWindowsMenu(true);
        window.setCollectionBehavior(NSWindowCollectionBehavior::Transient | NSWindowCollectionBehavior::IgnoresCycle);
        window.center();
        Ok(HostWindow { window: Retained::into_raw(window) })
    }

    /// Puts the unit's view in the window, at its corner. False without a content view.
    pub fn hold(&self, view: &NSView) -> bool {
        let Some(content) = self.get().and_then(|w| w.contentView()) else { return false };
        content.addSubview(view);
        view.setFrameOrigin(NSPoint::new(0.0, 0.0));
        true
    }

    /// The size of what the window shows.
    pub fn resize(&self, w: f64, h: f64) {
        if let Some(win) = self.get() {
            win.setContentSize(NSSize::new(w, h));
        }
    }

    pub fn raise(&self) {
        if let Some(w) = self.get() {
            w.makeKeyAndOrderFront(None);
        }
    }

    pub fn is_visible(&self) -> bool {
        self.get().is_some_and(|w| w.isVisible())
    }

    pub fn close(self) {
        if let Some(w) = self.get() {
            w.orderOut(None);
            w.close();
        }
        if MainThreadMarker::new().is_some() {
            // SAFETY: balances the retain taken in `new`; nothing uses the pointer after this.
            drop(unsafe { Retained::from_raw(self.window) });
        }
    }
}
