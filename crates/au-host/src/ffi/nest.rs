//! tangents fork: a room for a plugin's editor inside a window of the app's own, on macOS: a
//! view in the window's content view that cuts at its edges and, inside it, the view that holds
//! the unit's own. The inner view's bounds keep the editor's own size while its frame is as
//! large as fits the room, so AppKit scales the picture and the pointer with it: an editor that
//! takes no other size still fits any room.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::NSView;
use objc2_foundation::{NSPoint, NSRect, NSSize};

/// Holds one retain of each view; main thread only.
pub struct Nest {
    outer: *mut NSView,
    inner: *mut NSView,
}

// SAFETY: the pointers are only dereferenced on the main thread (every method checks
// `MainThreadMarker`); the struct merely carries the retains between threads' locks.
unsafe impl Send for Nest {}

/// The room in `parent`'s own coordinates: given from the top left corner, which is where a
/// flipped view counts from; any other counts from the bottom.
fn room(parent: &NSView, x: f64, y: f64, w: f64, h: f64) -> NSRect {
    let y = if parent.isFlipped() { y } else { parent.bounds().size.height - y - h };
    NSRect::new(NSPoint::new(x, y), NSSize::new(w.max(1.0), h.max(1.0)))
}

/// The view `v` is in.
fn above(v: &NSView) -> Option<Retained<NSView>> {
    // SAFETY: main thread (callers come through `Nest::views`, which checks); a superview is
    // retained by AppKit while `v` is in it, and returned retained.
    unsafe { v.superview() }
}

impl Nest {
    fn views(&self) -> Option<(&NSView, &NSView)> {
        MainThreadMarker::new()?;
        // SAFETY: we hold a retain of each view (from `new`) until `close`.
        unsafe { Some((self.outer.as_ref()?, self.inner.as_ref()?)) }
    }

    /// A room at `x`, `y` (from the top left) of `w` by `h` points in the view `parent` (an
    /// `NSView*`), hidden until [`Nest::show`].
    pub fn new(parent: usize, x: f64, y: f64, w: f64, h: f64) -> Result<Nest, String> {
        let mtm = MainThreadMarker::new().ok_or_else(|| "plugin editors must be opened on the main thread".to_string())?;
        // SAFETY: null (handled) or the live content view of the app's window, as
        // `EditorRoom::parent` asks; main thread (checked).
        let parent = unsafe { (parent as *const NSView).as_ref() }.ok_or_else(|| "no window to show the editor in".to_string())?;
        let outer = NSView::initWithFrame(NSView::alloc(mtm), room(parent, x, y, w, h));
        outer.setWantsLayer(true);
        outer.setClipsToBounds(true);
        outer.setHidden(true);
        let inner = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w.max(1.0), h.max(1.0))));
        outer.addSubview(&inner);
        parent.addSubview(&outer);
        Ok(Nest { outer: Retained::into_raw(outer), inner: Retained::into_raw(inner) })
    }

    /// Puts the unit's view in the room, at its corner.
    pub fn hold(&self, view: &NSView) {
        if let Some((_, inner)) = self.views() {
            inner.addSubview(view);
            view.setFrameOrigin(NSPoint::new(0.0, 0.0));
        }
    }

    /// Moves the room, with an editor of the size `content` in it. Returns how much the picture
    /// is scaled and whether its edges are cut (never, here).
    pub fn place(&self, x: f64, y: f64, w: f64, h: f64, content: (f64, f64)) -> (f64, bool) {
        let Some((outer, inner)) = self.views() else { return (1.0, false) };
        if let Some(parent) = above(outer) {
            outer.setFrame(room(&parent, x, y, w, h));
        }
        let (cw, ch) = (content.0.max(1.0), content.1.max(1.0));
        let fit = (w / cw).min(h / ch);
        // A point or two of difference is not worth a scaled (softer) picture.
        let scale = if (fit - 1.0).abs() * cw.max(ch) < 2.0 { 1.0 } else { fit };
        let (fw, fh) = (cw * scale, ch * scale);
        inner.setFrame(NSRect::new(NSPoint::new(((w - fw) / 2.0).round(), ((h - fh) / 2.0).round()), NSSize::new(fw, fh)));
        inner.setBounds(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(cw, ch)));
        (scale, false)
    }

    /// Hidden, the keys go back to the app's own view.
    pub fn show(&self, shown: bool) {
        let Some((outer, _)) = self.views() else { return };
        outer.setHidden(!shown);
        if !shown && let (Some(window), Some(parent)) = (outer.window(), above(outer)) {
            window.makeFirstResponder(Some(&parent));
        }
    }

    /// Call after the unit's view is taken out.
    pub fn close(self) {
        if let Some((outer, _)) = self.views() {
            if let (Some(window), Some(parent)) = (outer.window(), above(outer)) {
                window.makeFirstResponder(Some(&parent));
            }
            outer.removeFromSuperview();
            // SAFETY: balances the retains taken in `new`; nothing uses the pointers after this.
            unsafe {
                drop(Retained::from_raw(self.outer));
                drop(Retained::from_raw(self.inner));
            }
        }
    }
}
