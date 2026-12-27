//! Whether the plugin's window can be seen, kept up to date for it.
//!
//! A window on macOS that nothing of can be seen (its host is in the background and has put
//! its plugins' windows away, another window covers it) must not be drawn: a frame for it waits
//! up to a second for a place to go, on the host's main thread, and a window that draws as often
//! as ours stops its host. Nothing tells the window when it is covered or shown again, so a
//! timer of the main thread's own looks ten times a second, which costs nothing.
//!
//! Elsewhere a window counts as seen always.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Looks, while it lives, whether the window in the host's `parent` can be seen, and keeps the
/// answer in `seen`. To be made and dropped on the host's main thread.
pub(super) struct Watch {
    #[cfg(target_os = "macos")]
    _timer: mac::Timer,
}

impl Watch {
    /// SAFETY contract for callers: on macOS `parent` is null or the host's `NSView`, alive
    /// for the call, and the call is on the main thread. (Elsewhere it is not looked at.)
    pub(super) unsafe fn new(parent: *mut std::ffi::c_void, seen: Arc<AtomicBool>) -> Option<Watch> {
        #[cfg(target_os = "macos")]
        // SAFETY: per this function's contract.
        return unsafe { mac::Timer::new(parent, seen) }.map(|timer| Watch { _timer: timer });
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (parent, seen);
            Some(Watch {})
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::rc::Retained;
    use objc2_app_kit::{NSView, NSWindowOcclusionState};
    use objc2_core_foundation::{CFAbsoluteTimeGetCurrent, CFRetained, CFRunLoop, CFRunLoopTimer, CFRunLoopTimerContext, kCFRunLoopCommonModes};
    use std::ffi::c_void;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Seconds between two looks.
    const EVERY: f64 = 0.1;

    /// What the timer looks at and where it writes.
    struct Told {
        view: Retained<NSView>,
        seen: Arc<AtomicBool>,
    }

    pub(super) struct Timer {
        timer: CFRetained<CFRunLoopTimer>,
        told: *mut Told,
    }

    impl Timer {
        /// SAFETY contract for callers: `parent` is null or an `NSView`, alive for the call, and
        /// the call is on the main thread.
        pub(super) unsafe fn new(parent: *mut c_void, seen: Arc<AtomicBool>) -> Option<Timer> {
            // SAFETY: null or a live `NSView`, per this function's contract; it is retained here
            // and so outlives the timer.
            let view = unsafe { Retained::retain(parent.cast::<NSView>()) }?;
            seen.store(shown(&view), Ordering::Relaxed);
            let told = Box::into_raw(Box::new(Told { view, seen }));
            let mut context = CFRunLoopTimerContext { version: 0, info: told.cast(), retain: None, release: None, copyDescription: None };
            // SAFETY: the context is valid for the call (the timer copies it); its `info` is the
            // box above, freed only in `drop`, after the timer was stopped; `look` is of the type
            // the timer calls.
            let timer = unsafe { CFRunLoopTimer::new(None, CFAbsoluteTimeGetCurrent() + EVERY, EVERY, 0, 0, Some(look), &mut context) };
            let (Some(timer), Some(main)) = (timer, CFRunLoop::main()) else {
                // SAFETY: made by `Box::into_raw` above and given to no timer that lives.
                drop(unsafe { Box::from_raw(told) });
                return None;
            };
            // SAFETY: the constant is one of the system's, there from the start.
            main.add_timer(Some(&timer), unsafe { kCFRunLoopCommonModes });
            Some(Timer { timer, told })
        }
    }

    impl Drop for Timer {
        fn drop(&mut self) {
            // (Stopped first: it is not called again, and this is the thread it is called on.)
            self.timer.invalidate();
            // SAFETY: made by `Box::into_raw` in `new`, freed nowhere else, and the timer that
            // read it is stopped.
            drop(unsafe { Box::from_raw(self.told) });
        }
    }

    /// The timer's call, on the main thread.
    unsafe extern "C-unwind" fn look(_timer: *mut CFRunLoopTimer, info: *mut c_void) {
        // SAFETY: `info` is the `Told` its timer was made with, alive until the timer is stopped.
        let told = unsafe { &*info.cast::<Told>() };
        told.seen.store(shown(&told.view), Ordering::Relaxed);
    }

    /// Whether anything of what is in `view` can be seen.
    fn shown(view: &NSView) -> bool {
        !view.isHiddenOrHasHiddenAncestor() && view.window().is_some_and(|window| window.occlusionState().contains(NSWindowOcclusionState::Visible))
    }
}
