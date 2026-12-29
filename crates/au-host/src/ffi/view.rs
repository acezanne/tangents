//! tangents fork: an Audio Unit's own view (its editor), in a window of its own or inside a
//! window of the app's.
//!
//! The view is the unit's Cocoa view (`kAudioUnitProperty_CocoaUI`: a bundle and the name of a
//! class in it that makes the view), or, for a unit that has none, the system's generic view of
//! its parameters. Views that only come from a view controller (version 3 units) get the generic
//! one.
//!
//! What is turned in the view is heard through an event listener on the main run loop; what the
//! host changes is told to the view through the same listener, so it is not heard back.

use super::{AudioUnit, AudioUnitGetParameter, AudioUnitGetProperty, AudioUnitGetPropertyInfo, CFTypeRef, OSStatus, SCOPE_GLOBAL, nest, release, window};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView};
use objc2_foundation::{NSBundle, NSSize, NSString, NSURL};
use soundcraft_dsp::{EditorFit, EditorRoom};
use std::ffi::c_void;
use std::ptr;
use std::sync::{Arc, Mutex, PoisonError};

const PROP_COCOA_UI: u32 = 31;
/// Most view classes read from one unit (the first is used).
const MAX_VIEW_CLASSES: usize = 16;
/// `kAudioUnitEvent_ParameterValueChange`.
const EVENT_PARAMETER_VALUE: u32 = 0;
/// Most edits kept between two idles.
const EDIT_CAP: usize = 4096;
/// Seconds between two calls of the listener, and between two values of one parameter.
const LISTEN_EVERY: f32 = 0.03;
/// The sizes a view may have.
const SIZE: (f64, f64) = (1.0, 16_384.0);

#[repr(C)]
struct AudioUnitParameter {
    unit: AudioUnit,
    id: u32,
    scope: u32,
    element: u32,
}

/// `AudioUnitEvent`: its union's two members (a parameter, a property) have this same shape.
#[repr(C)]
struct AudioUnitEvent {
    ty: u32,
    what: AudioUnitParameter,
}

type Listener = *mut c_void;
type ListenerProc = unsafe extern "C" fn(user: *mut c_void, object: *mut c_void, event: *const AudioUnitEvent, host_time: u64, value: f32);

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AUEventListenerCreate(
        proc_: ListenerProc,
        user: *mut c_void,
        run_loop: CFTypeRef,
        mode: CFTypeRef,
        interval: f32,
        granularity: f32,
        out: *mut Listener,
    ) -> OSStatus;
    fn AUEventListenerAddEventType(listener: Listener, object: *mut c_void, event: *const AudioUnitEvent) -> OSStatus;
    fn AUListenerDispose(listener: Listener) -> OSStatus;
    fn AUParameterListenerNotify(listener: Listener, object: *mut c_void, parameter: *const AudioUnitParameter) -> OSStatus;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRunLoopGetMain() -> CFTypeRef;
    static kCFRunLoopCommonModes: CFTypeRef;
}

// The generic view's class lives here.
#[link(name = "CoreAudioKit", kind = "framework")]
unsafe extern "C" {}

/// What was turned in the view since the last idle: `(parameter, value)`.
type Edits = Mutex<Vec<(u32, f32)>>;

/// The listener's callback, on the main run loop: `user` is the `Edits` the listener was made
/// with.
unsafe extern "C" fn heard(user: *mut c_void, _object: *mut c_void, event: *const AudioUnitEvent, _host_time: u64, value: f32) {
    // SAFETY: `user` is the `Edits` kept alive for as long as the listener (see `listen`);
    // `event` is the system's own, live for the call (or null, handled).
    let (Some(edits), Some(e)) = (unsafe { user.cast::<Edits>().as_ref() }, unsafe { event.as_ref() }) else { return };
    if e.ty != EVENT_PARAMETER_VALUE || e.what.scope != SCOPE_GLOBAL || !value.is_finite() {
        return;
    }
    let mut g = edits.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(slot) = g.iter_mut().find(|(id, _)| *id == e.what.id) {
        slot.1 = value;
    } else if g.len() < EDIT_CAP {
        g.push((e.what.id, value));
    }
}

/// `objc_msgSend` as a function of the given shape. The unit's and the generic view's methods
/// take an `AudioUnit`, whose declared type differs between units, so they are called directly.
macro_rules! send {
    ($ty:ty) => {
        // SAFETY: `objc_msgSend` is called through the signature of the method it is sent for
        // (each use names it); on the 64-bit Apple targets a pointer result needs no other entry.
        unsafe { std::mem::transmute::<unsafe extern "C-unwind" fn(), $ty>(objc2::ffi::objc_msgSend) }
    };
}

/// The view the unit's own view class makes, if it has one.
fn cocoa_view(unit: AudioUnit) -> Option<Retained<NSView>> {
    let each = std::mem::size_of::<CFTypeRef>();
    let mut size = 0u32;
    let mut writable = 0u8;
    // SAFETY: the unit is live (the caller holds the link's lock); out pointers are locals.
    if unsafe { AudioUnitGetPropertyInfo(unit, PROP_COCOA_UI, SCOPE_GLOBAL, 0, &mut size, &mut writable) } != 0 {
        return None;
    }
    // The bundle's place, then one class name or more.
    let n = size as usize / each;
    if !(2..=MAX_VIEW_CLASSES + 1).contains(&n) {
        return None;
    }
    let mut refs: Vec<CFTypeRef> = vec![ptr::null(); n];
    let mut size = (n * each) as u32;
    // SAFETY: `refs` has room for `size` bytes of pointers.
    if unsafe { AudioUnitGetProperty(unit, PROP_COCOA_UI, SCOPE_GLOBAL, 0, refs.as_mut_ptr().cast(), &mut size) } != 0 {
        return None;
    }
    let view = made_by(unit, refs.first().copied().unwrap_or(ptr::null()), refs.get(1).copied().unwrap_or(ptr::null()));
    // The property hands every one of them over owned.
    for r in refs.into_iter().take(size as usize / each) {
        release(r);
    }
    view
}

/// The view made by the class named `class` (a CFString) in the bundle at `place` (a CFURL).
fn made_by(unit: AudioUnit, place: CFTypeRef, class: CFTypeRef) -> Option<Retained<NSView>> {
    // SAFETY: null (handled) or live objects of the kinds the property documents, which are
    // the same objects as `NSURL` and `NSString`; borrowed for this call.
    let (url, name) = unsafe { (place.cast::<NSURL>().as_ref()?, class.cast::<NSString>().as_ref()?) };
    // Loads the bundle's code, as hosting the unit already loaded the unit's.
    let cls = NSBundle::bundleWithURL(url)?.classNamed(name)?;
    let make = sel!(uiViewForAudioUnit:withSize:);
    if !cls.responds_to(make) {
        return None;
    }
    let new = send!(unsafe extern "C-unwind" fn(*const AnyClass, Sel) -> *mut AnyObject);
    // SAFETY: `+new` of a live class: an owned object or null.
    let factory = unsafe { Retained::from_raw(new(cls, sel!(new))) }?;
    let ask = send!(unsafe extern "C-unwind" fn(*const AnyObject, Sel, AudioUnit, NSSize) -> *mut NSView);
    // SAFETY: the factory answers this selector (checked), `-[AUCocoaUIBase
    // uiViewForAudioUnit:withSize:]`, with a view it does not hand over owned (or null); the
    // unit is live; main thread (the caller's).
    unsafe { Retained::retain(ask(Retained::as_ptr(&factory), make, unit, NSSize::new(0.0, 0.0))) }
}

/// The system's view of the unit's parameters.
fn generic_view(unit: AudioUnit) -> Option<Retained<NSView>> {
    let cls = AnyClass::get(c"AUGenericView")?;
    let init = sel!(initWithAudioUnit:);
    if !cls.responds_to(init) {
        return None;
    }
    let alloc = send!(unsafe extern "C-unwind" fn(*const AnyClass, Sel) -> *mut AnyObject);
    // SAFETY: `+alloc` of a live class.
    let raw = unsafe { alloc(cls, sel!(alloc)) };
    if raw.is_null() {
        return None;
    }
    let make = send!(unsafe extern "C-unwind" fn(*mut AnyObject, Sel, AudioUnit) -> *mut NSView);
    // SAFETY: `-[AUGenericView initWithAudioUnit:]` on a fresh allocation, which it uses up:
    // an owned view (an `NSView` subclass) or null; the unit is live; main thread.
    unsafe { Retained::from_raw(make(raw, init, unit)) }
}

fn size_of(view: &NSView) -> (f64, f64) {
    let s = view.frame().size;
    (s.width.clamp(SIZE.0, SIZE.1), s.height.clamp(SIZE.0, SIZE.1))
}

struct Inner {
    /// `None` once the instance is gone.
    unit: Option<AudioUnit>,
    /// The unit's view, one retain held; null when none is shown.
    view: *mut NSView,
    window: Option<window::HostWindow>,
    /// The room of a view shown inside the app's own window, and whether it is shown.
    nest: Option<nest::Nest>,
    nest_shown: bool,
    /// The view's size when last looked at.
    size: (f64, f64),
    /// A size the view took by itself while inside the app's window, until it is asked for.
    wish: Option<(f64, f64)>,
    /// Hears what is turned in the view; null when none.
    listener: Listener,
}

// SAFETY: the unit is only called under the link's mutex, while the instance keeps it alive
// (it clears the link under the lock before disposing of it); the view, window, room and
// listener are only used on the main thread (every path checks).
unsafe impl Send for Inner {}

/// The link between an instance and its editor handle: the instance renders on the audio thread
/// while the view lives on the main thread, as Audio Units allow.
pub(crate) struct ViewLink {
    inner: Mutex<Inner>,
    edits: Arc<Edits>,
}

impl ViewLink {
    pub(super) fn new(unit: AudioUnit) -> ViewLink {
        ViewLink {
            inner: Mutex::new(Inner {
                unit: Some(unit),
                view: ptr::null_mut(),
                window: None,
                nest: None,
                nest_shown: false,
                size: (0.0, 0.0),
                wish: None,
                listener: ptr::null_mut(),
            }),
            edits: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes the unit's view (not yet in any window) and starts hearing the parameters `ids`.
    fn make(&self, g: &mut Inner, ids: &[u32]) -> Result<Retained<NSView>, String> {
        let unit = g.unit.ok_or_else(|| "the plugin is gone".to_string())?;
        let view = cocoa_view(unit).or_else(|| generic_view(unit)).ok_or_else(|| "this audio unit has no view".to_string())?;
        self.edits.lock().unwrap_or_else(PoisonError::into_inner).clear();
        let user = Arc::into_raw(Arc::clone(&self.edits));
        let mut listener: Listener = ptr::null_mut();
        // SAFETY: `heard` has the listener's shape; `user` is a counted reference to the edits,
        // given back in `teardown` after the listener is disposed of; the main run loop and the
        // mode are the system's own; `listener` is a local.
        let st = unsafe {
            AUEventListenerCreate(heard, user.cast_mut().cast(), CFRunLoopGetMain(), kCFRunLoopCommonModes, LISTEN_EVERY, LISTEN_EVERY, &mut listener)
        };
        if st != 0 || listener.is_null() {
            // Shown all the same: only what is turned in it is not heard.
            log::warn!("au: no listener for the view's edits ({st})");
            // SAFETY: the reference made above, which no listener took.
            drop(unsafe { Arc::from_raw(user) });
        } else {
            for &id in ids {
                let event = AudioUnitEvent { ty: EVENT_PARAMETER_VALUE, what: AudioUnitParameter { unit, id, scope: SCOPE_GLOBAL, element: 0 } };
                // SAFETY: a live listener; `event` is a local the call copies.
                unsafe { AUEventListenerAddEventType(listener, ptr::null_mut(), &event) };
            }
            g.listener = listener;
        }
        g.size = size_of(&view);
        g.wish = None;
        Ok(view)
    }

    /// The view shown now.
    fn view(g: &Inner) -> Option<&NSView> {
        // SAFETY: null (handled) or the view we hold a retain of until `teardown`; main thread
        // (callers check).
        unsafe { g.view.as_ref() }
    }

    /// Main thread only (callers check).
    fn teardown(&self, g: &mut Inner) {
        if !g.listener.is_null() {
            // SAFETY: the live listener made in `make`, disposed of on its own run loop's
            // thread, after which it calls no more; then the reference it was given.
            unsafe {
                AUListenerDispose(g.listener);
                drop(Arc::from_raw(Arc::as_ptr(&self.edits)));
            }
            g.listener = ptr::null_mut();
        }
        if !g.view.is_null() {
            // SAFETY: balances the retain taken when the view was kept; nothing uses the
            // pointer after this.
            let view = unsafe { Retained::from_raw(g.view) };
            g.view = ptr::null_mut();
            if let Some(v) = view {
                v.removeFromSuperview();
            }
        }
        if let Some(w) = g.window.take() {
            w.close();
        }
        if let Some(n) = g.nest.take() {
            n.close();
        }
        g.nest_shown = false;
        g.wish = None;
    }

    /// Opens (or raises) the view in a window of its own.
    pub fn open(&self, title: &str, ids: &[u32]) -> Result<(), String> {
        if MainThreadMarker::new().is_none() {
            return Err("plugin editors must be opened on the main thread".into());
        }
        let mut g = self.lock();
        if g.nest.is_some() {
            // Out of the app's window first.
            self.teardown(&mut g);
        }
        if let Some(w) = &g.window {
            w.raise();
            return Ok(());
        }
        let view = self.make(&mut g, ids)?;
        g.view = Retained::into_raw(view);
        let held = window::HostWindow::new(title, g.size.0, g.size.1).and_then(|w| {
            if ViewLink::view(&g).is_some_and(|v| w.hold(v)) {
                Ok(w)
            } else {
                w.close();
                Err("the editor's window could not be made".to_string())
            }
        });
        match held {
            Ok(w) => {
                w.raise();
                g.window = Some(w);
                Ok(())
            }
            Err(e) => {
                self.teardown(&mut g);
                Err(e)
            }
        }
    }

    /// Shows the view in `room`, inside a window of the app's own (see
    /// `soundcraft_dsp::PluginEditor::embed`); again: moves it there.
    pub fn embed(&self, room: EditorRoom, ids: &[u32]) -> Result<EditorFit, String> {
        if MainThreadMarker::new().is_none() {
            return Err("plugin editors must be opened on the main thread".into());
        }
        let mut g = self.lock();
        if g.nest.is_none() {
            // Out of its own window first.
            self.teardown(&mut g);
            let n = nest::Nest::new(room.parent, room.x, room.y, room.w, room.h)?;
            match self.make(&mut g, ids) {
                Ok(view) => {
                    n.hold(&view);
                    n.show(true);
                    g.view = Retained::into_raw(view);
                    g.nest = Some(n);
                    g.nest_shown = true;
                }
                Err(e) => {
                    n.close();
                    self.teardown(&mut g);
                    return Err(e);
                }
            }
        }
        let view = ViewLink::view(&g).ok_or_else(|| "this audio unit has no view".to_string())?;
        // A view that follows the size of what it is in takes the sizes it is given.
        let resizable = view.autoresizingMask().contains(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        if let (Some((w, h)), true) = (room.want, resizable) {
            view.setFrameSize(NSSize::new(w.round().clamp(SIZE.0, SIZE.1), h.round().clamp(SIZE.0, SIZE.1)));
        }
        let size = size_of(view);
        let (scale, cut) = g.nest.as_ref().map_or((1.0, false), |n| n.place(room.x, room.y, room.w, room.h, size));
        g.size = size;
        Ok(EditorFit { size, scale, resizable, cut })
    }

    /// Whether the view is inside the app's window (shown or hidden).
    pub fn embedded(&self) -> bool {
        let g = self.lock();
        !g.view.is_null() && g.nest.is_some()
    }

    /// Hides or shows the embedded view; it stays in its room.
    pub fn embed_shown(&self, shown: bool) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        let mut g = self.lock();
        if g.nest_shown != shown
            && let Some(n) = &g.nest
        {
            n.show(shown);
            g.nest_shown = shown;
        }
    }

    /// The size the embedded view took by itself, once.
    pub fn embed_wish(&self) -> Option<(f64, f64)> {
        self.lock().wish.take()
    }

    pub fn close(&self) {
        if MainThreadMarker::new().is_some() {
            self.teardown(&mut self.lock());
        }
    }

    pub fn is_open(&self) -> bool {
        let g = self.lock();
        match &g.window {
            Some(w) if MainThreadMarker::new().is_some() => w.is_visible(),
            Some(_) => true,
            None => g.nest.is_some() && g.nest_shown,
        }
    }

    /// Main-thread housekeeping: takes the view down when the user closed its window, follows a
    /// view that changed its own size, and returns what was turned in it.
    pub fn idle(&self) -> Vec<(u32, f32)> {
        if MainThreadMarker::new().is_none() {
            return Vec::new();
        }
        let mut g = self.lock();
        if g.window.as_ref().is_some_and(|w| !w.is_visible()) {
            self.teardown(&mut g);
        } else if let Some(now) = ViewLink::view(&g).map(size_of)
            && ((now.0 - g.size.0).abs() > 0.5 || (now.1 - g.size.1).abs() > 0.5)
        {
            g.size = now;
            match &g.window {
                Some(w) => w.resize(now.0, now.1),
                None => g.wish = Some(now),
            }
        }
        drop(g);
        std::mem::take(&mut *self.edits.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The host changed the parameter `id` elsewhere: an open view shows it.
    pub fn told(&self, id: u32) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        let g = self.lock();
        if let (Some(unit), false) = (g.unit, g.listener.is_null()) {
            let p = AudioUnitParameter { unit, id, scope: SCOPE_GLOBAL, element: 0 };
            // SAFETY: a live unit and listener (under the lock); `p` is a local the call
            // copies. Naming our listener as the sender keeps the change from being heard as
            // one made in the view.
            unsafe { AUParameterListenerNotify(g.listener, ptr::null_mut(), &p) };
        }
    }

    /// The parameter `id` as the unit has it now (main thread).
    pub fn value(&self, id: u32) -> Option<f32> {
        MainThreadMarker::new()?;
        let g = self.lock();
        let unit = g.unit?;
        let mut v = 0f32;
        // SAFETY: a live unit (under the lock); `v` is a local `f32`.
        let st = unsafe { AudioUnitGetParameter(unit, id, SCOPE_GLOBAL, 0, &mut v) };
        (st == 0 && v.is_finite()).then_some(v)
    }

    /// The instance is going: no call reaches the unit after this.
    pub(super) fn kill(&self) {
        let mut g = self.lock();
        if !g.view.is_null() || g.window.is_some() || g.nest.is_some() || !g.listener.is_null() {
            if MainThreadMarker::new().is_some() {
                self.teardown(&mut g);
            } else {
                // Views and windows are the main thread's; leave them rather than crash. (None
                // of these has a destructor: forgetting the pointers leaves them alive, the
                // listener's reference to the edits with them.)
                log::warn!("au: editor still open while its plugin is destroyed off the main thread");
                g.view = ptr::null_mut();
                g.window = None;
                g.nest = None;
                g.nest_shown = false;
                g.listener = ptr::null_mut();
            }
        }
        g.unit = None;
    }
}
