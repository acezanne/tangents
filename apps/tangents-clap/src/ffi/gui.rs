//! CLAP's window extension (`clap.gui`) over [`crate::window`]: the plugin's window inside one
//! the host gives it. Embedded only: a host that can only show a plugin's window floating
//! beside its own gets none, and shows its own controls as before.
//!
//! All of it is called on the host's main thread, per CLAP; the [`Gui`] of an instance is
//! touched nowhere else.
//!
//! **Sizes.** The window counts in points. A host on macOS does too; on Windows and X11 it
//! counts in pixels and says how many a point is (`set_scale`; one, until it does).

use super::seen::Watch;
use super::{Instance, instance, named};
use crate::window::{self, Open};
use clap_sys::ext::gui::{CLAP_WINDOW_API_COCOA, CLAP_WINDOW_API_WIN32, CLAP_WINDOW_API_X11, clap_gui_resize_hints, clap_plugin_gui, clap_window};
use clap_sys::plugin::clap_plugin;
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};
use std::ffi::{CStr, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tangents::plugin_window::{LEAST, SIZE};

/// The kind of window this system's hosts embed a plugin's in (none: no window here).
const API: Option<&CStr> = if cfg!(target_os = "macos") {
    Some(CLAP_WINDOW_API_COCOA)
} else if cfg!(target_os = "windows") {
    Some(CLAP_WINDOW_API_WIN32)
} else if cfg!(any(target_os = "linux", target_os = "freebsd")) {
    Some(CLAP_WINDOW_API_X11)
} else {
    None
};

/// Whether the host counts the window in pixels (and tells the scale) or in points.
const IN_PIXELS: bool = !cfg!(target_os = "macos");

/// An instance's window, as far as the host has brought it.
pub(super) struct Gui {
    /// Between the host's `create` and `destroy`.
    made: bool,
    /// Pixels a point, as the host said.
    scale: f64,
    /// The window's size in points.
    size: (f32, f32),
    open: Option<Open>,
    /// Looks whether the open window can be seen.
    watch: Option<Watch>,
}

impl Gui {
    pub(super) fn new() -> Gui {
        Gui { made: false, scale: 1.0, size: SIZE, open: None, watch: None }
    }

    /// Closes the window, if it is open.
    pub(super) fn close(&mut self) {
        self.watch = None;
        self.open = None;
        self.made = false;
    }

    /// Points as the host counts them, and back.
    fn out(&self, points: f32) -> u32 {
        (f64::from(points) * self.scale).round().max(1.0) as u32
    }

    fn back(&self, counted: u32) -> f32 {
        (f64::from(counted) / self.scale) as f32
    }
}

/// The instance behind `plugin` with its window's state.
///
/// SAFETY contract for callers: `plugin` is null or a live plugin of ours, the call is one of
/// `clap.gui`'s or `destroy` (all on the host's main thread, never two at once), and the borrow
/// ends with that call.
#[allow(clippy::mut_from_ref)]
unsafe fn gui<'a>(plugin: *const clap_plugin) -> Option<(&'a Instance, &'a mut Gui)> {
    // SAFETY: a live plugin of ours or null, per this function's contract.
    let it = unsafe { instance(plugin) }?;
    // SAFETY: per this function's contract no other borrow of the window's state is alive.
    Some((it, unsafe { &mut *it.gui.get() }))
}

/// The host's window as baseview takes one.
struct Parent(RawWindowHandle);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the host's own window, which per CLAP it keeps until it has called
        // `gui.destroy` (where ours, its child, is closed).
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}

impl Parent {
    /// SAFETY contract for callers: `window` is the host's, valid for the call, and its `api`
    /// was checked to be [`API`] (so the union holds that system's kind of window).
    unsafe fn of(window: &clap_window) -> Option<Parent> {
        #[cfg(target_os = "macos")]
        // SAFETY: the api is cocoa, so the union holds an NSView (or null).
        let raw = RawWindowHandle::AppKit(raw_window_handle::AppKitWindowHandle::new(std::ptr::NonNull::new(unsafe { window.specific.cocoa })?));
        #[cfg(target_os = "windows")]
        // SAFETY: the api is win32, so the union holds an HWND (or null).
        let raw = RawWindowHandle::Win32(raw_window_handle::Win32WindowHandle::new(std::num::NonZeroIsize::new(
            unsafe { window.specific.win32 } as isize
        )?));
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        // SAFETY: the api is x11, so the union holds a window's number.
        let raw = RawWindowHandle::Xlib(raw_window_handle::XlibWindowHandle::new(unsafe { window.specific.x11 }));
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux", target_os = "freebsd")))]
        let raw = {
            let _ = window;
            return None;
        };
        Some(Parent(raw))
    }
}

pub(super) static GUI: clap_plugin_gui = clap_plugin_gui {
    is_api_supported: Some(is_api_supported),
    get_preferred_api: Some(get_preferred_api),
    create: Some(create),
    destroy: Some(destroy),
    set_scale: Some(set_scale),
    get_size: Some(get_size),
    can_resize: Some(can_resize),
    get_resize_hints: Some(get_resize_hints),
    adjust_size: Some(adjust_size),
    set_size: Some(set_size),
    set_parent: Some(set_parent),
    set_transient: Some(set_transient),
    suggest_title: Some(suggest_title),
    show: Some(show),
    hide: Some(hide),
};

/// Whether a window of kind `api` is one we can be embedded in.
///
/// SAFETY contract for callers: `api` is null or a zero-ended name valid for the call.
unsafe fn ours(api: *const c_char, floating: bool) -> bool {
    // SAFETY: per this function's contract.
    !floating && API.is_some_and(|name| unsafe { named(api, name) })
}

unsafe extern "C" fn is_api_supported(_plugin: *const clap_plugin, api: *const c_char, floating: bool) -> bool {
    // SAFETY: the host passes null or a zero-ended name valid for the call.
    unsafe { ours(api, floating) }
}

unsafe extern "C" fn get_preferred_api(_plugin: *const clap_plugin, api: *mut *const c_char, floating: *mut bool) -> bool {
    let Some(name) = API else {
        return false;
    };
    if api.is_null() || floating.is_null() {
        return false;
    }
    // SAFETY: neither is null and, per CLAP, each is room for one value the host owns.
    unsafe {
        api.write(name.as_ptr());
        floating.write(false);
    }
    true
}

unsafe extern "C" fn create(plugin: *const clap_plugin, api: *const c_char, floating: bool) -> bool {
    // SAFETY: a live plugin of ours, in a call of `clap.gui`; the name as above.
    let (Some((_, gui)), true) = (unsafe { gui(plugin) }, unsafe { ours(api, floating) }) else {
        return false;
    };
    gui.close();
    gui.made = true;
    true
}

unsafe extern "C" fn destroy(plugin: *const clap_plugin) {
    // SAFETY: a live plugin of ours, in a call of `clap.gui`.
    if let Some((_, gui)) = unsafe { gui(plugin) } {
        gui.close();
    }
}

unsafe extern "C" fn set_scale(plugin: *const clap_plugin, scale: f64) -> bool {
    // SAFETY: a live plugin of ours, in a call of `clap.gui`.
    let Some((_, gui)) = (unsafe { gui(plugin) }) else {
        return false;
    };
    if !IN_PIXELS || !(scale.is_finite() && scale > 0.0) {
        return false;
    }
    gui.scale = scale;
    true
}

unsafe extern "C" fn get_size(plugin: *const clap_plugin, width: *mut u32, height: *mut u32) -> bool {
    // SAFETY: a live plugin of ours, in a call of `clap.gui`.
    let Some((_, gui)) = (unsafe { gui(plugin) }) else {
        return false;
    };
    if width.is_null() || height.is_null() {
        return false;
    }
    // SAFETY: neither is null and, per CLAP, each is room for one number the host owns.
    unsafe {
        width.write(gui.out(gui.size.0));
        height.write(gui.out(gui.size.1));
    }
    true
}

unsafe extern "C" fn can_resize(_plugin: *const clap_plugin) -> bool {
    true
}

unsafe extern "C" fn get_resize_hints(_plugin: *const clap_plugin, hints: *mut clap_gui_resize_hints) -> bool {
    if hints.is_null() {
        return false;
    }
    // SAFETY: not null and, per CLAP, room for one `clap_gui_resize_hints` the host owns.
    unsafe {
        hints.write(clap_gui_resize_hints {
            can_resize_horizontally: true,
            can_resize_vertically: true,
            preserve_aspect_ratio: false,
            aspect_ratio_width: 1,
            aspect_ratio_height: 1,
        });
    }
    true
}

unsafe extern "C" fn adjust_size(plugin: *const clap_plugin, width: *mut u32, height: *mut u32) -> bool {
    // SAFETY: a live plugin of ours, in a call of `clap.gui`.
    let Some((_, gui)) = (unsafe { gui(plugin) }) else {
        return false;
    };
    if width.is_null() || height.is_null() {
        return false;
    }
    // SAFETY: neither is null and, per CLAP, each holds one number of the host's, ours to change.
    unsafe {
        width.write(width.read().max(gui.out(LEAST.0)));
        height.write(height.read().max(gui.out(LEAST.1)));
    }
    true
}

unsafe extern "C" fn set_size(plugin: *const clap_plugin, width: u32, height: u32) -> bool {
    // SAFETY: a live plugin of ours, in a call of `clap.gui`.
    let Some((it, gui)) = (unsafe { gui(plugin) }) else {
        return false;
    };
    gui.size = (gui.back(width).max(LEAST.0), gui.back(height).max(LEAST.1));
    it.hands.give_room(gui.size);
    true
}

unsafe extern "C" fn set_parent(plugin: *const clap_plugin, window: *const clap_window) -> bool {
    // SAFETY: a live plugin of ours, in a call of `clap.gui`; the host's window, valid for the call.
    let (Some((it, gui)), Some(window)) = (unsafe { gui(plugin) }, unsafe { window.as_ref() }) else {
        return false;
    };
    // SAFETY: the window's api is null or a zero-ended name, and the union is read only once it
    // is known to be ours.
    let Some(parent) = (unsafe { ours(window.api, false).then(|| Parent::of(window)).flatten() }) else {
        return false;
    };
    if !gui.made {
        return false;
    }
    gui.watch = None;
    gui.open = None;
    it.hands.seen().store(true, Ordering::Relaxed);
    let (link, size, scale) = (Arc::clone(&it.hands), gui.size, IN_PIXELS.then_some(gui.scale));
    // (A window that cannot be made panics inside the libraries that make it; the host must
    // not be taken down with it, so it is caught here and the host told there is none.)
    gui.open = catch_unwind(AssertUnwindSafe(|| window::open(&parent, link, size, scale))).ok();
    if gui.open.is_some() {
        // SAFETY: on macOS the window's api was checked to be cocoa above, so the union holds the
        // host's `NSView` (or null), valid for this call, which is on the main thread.
        gui.watch = unsafe { Watch::new(seen_in(window), Arc::clone(it.hands.seen())) };
    }
    gui.open.is_some()
}

/// What [`Watch`] looks at: the host's view on macOS, nothing elsewhere.
///
/// SAFETY contract for callers: on macOS the window's api was checked to be cocoa.
unsafe fn seen_in(window: &clap_window) -> *mut std::ffi::c_void {
    #[cfg(target_os = "macos")]
    // SAFETY: the api is cocoa, so the union holds an `NSView` (or null).
    return unsafe { window.specific.cocoa };
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        std::ptr::null_mut()
    }
}

unsafe extern "C" fn set_transient(_plugin: *const clap_plugin, _window: *const clap_window) -> bool {
    false
}

unsafe extern "C" fn suggest_title(_plugin: *const clap_plugin, _title: *const c_char) {}

unsafe extern "C" fn show(plugin: *const clap_plugin) -> bool {
    // SAFETY: a live plugin of ours, in a call of `clap.gui`.
    if let Some((it, _)) = unsafe { gui(plugin) } {
        it.hands.seen().store(true, Ordering::Relaxed);
    }
    true
}

/// (A hidden window is not drawn. On macOS [`Watch`] sees for itself whether it is.)
unsafe extern "C" fn hide(plugin: *const clap_plugin) -> bool {
    // SAFETY: a live plugin of ours, in a call of `clap.gui`.
    if let Some((it, _)) = unsafe { gui(plugin) } {
        it.hands.seen().store(false, Ordering::Relaxed);
    }
    true
}
