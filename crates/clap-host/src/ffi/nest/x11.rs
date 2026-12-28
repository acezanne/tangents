//! tangents fork: a room for a plugin's editor inside a window of the app's own, on X11: a child
//! window of the app's window (it cuts what is larger than the room) and, inside it, the window
//! the plugin parents its GUI in, at the editor's own size and centred. X11 cannot scale another
//! program's picture, so an editor that takes no other size keeps its own and is cut at the
//! room's edges.

use super::hostwin::display;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask, Window, WindowClass};

pub const SUPPORTED: bool = true;

pub struct Nest {
    outer: Window,
    inner: Window,
}

/// A place and a size as X11 takes them.
fn px(v: f64) -> i32 {
    v.round().clamp(-16_384.0, 16_384.0) as i32
}

fn len(v: f64) -> u32 {
    v.round().clamp(1.0, 16_384.0) as u32
}

impl Nest {
    /// A room at `x`, `y` of `w` by `h` pixels in the window `parent` (its id), hidden until
    /// [`Nest::show`].
    pub fn new(parent: usize, x: f64, y: f64, w: f64, h: f64) -> Result<Nest, String> {
        let (conn, visual, background) = display().ok_or_else(|| "plugin editors need an X11 display (XWayland on Wayland desktops)".to_string())?;
        let parent = Window::try_from(parent).ok().filter(|p| *p != 0).ok_or_else(|| "no window to show the editor in".to_string())?;
        let err = |e: &dyn std::fmt::Display| format!("cannot make room for the editor: {e}");
        let outer = conn.generate_id().map_err(|e| err(&e))?;
        let inner = conn.generate_id().map_err(|e| err(&e))?;
        let aux = CreateWindowAux::new().background_pixel(background).event_mask(EventMask::STRUCTURE_NOTIFY);
        let make = |id: Window, parent: Window, x: i32, y: i32| {
            conn.create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                id,
                parent,
                x as i16,
                y as i16,
                len(w) as u16,
                len(h) as u16,
                0,
                WindowClass::INPUT_OUTPUT,
                visual,
                &aux,
            )
            .map(|_| ())
            .map_err(|e| err(&e))
        };
        make(outer, parent, px(x), px(y))?;
        make(inner, outer, 0, 0)?;
        let _ = conn.map_window(inner);
        // A round trip, so the windows exist before the plugin (on its own connection) parents
        // its GUI in them; a parent that is not there fails here.
        conn.get_input_focus().map_err(|e| err(&e))?.reply().map_err(|e| err(&e))?;
        Ok(Nest { outer, inner })
    }

    /// What the plugin parents its GUI in: the inner window's id.
    pub fn handle(&self) -> usize {
        self.inner as usize
    }

    /// Moves the room, with an editor of the size `content` in it. Returns how much the picture
    /// is scaled (never, here) and whether its edges are cut.
    pub fn place(&self, x: f64, y: f64, w: f64, h: f64, content: (f64, f64)) -> (f64, bool) {
        let Some((conn, ..)) = display() else { return (1.0, false) };
        let (cw, ch) = content;
        let _ = conn.configure_window(self.outer, &ConfigureWindowAux::new().x(px(x)).y(px(y)).width(len(w)).height(len(h)));
        let _ =
            conn.configure_window(self.inner, &ConfigureWindowAux::new().x(px((w - cw) / 2.0)).y(px((h - ch) / 2.0)).width(len(cw)).height(len(ch)));
        let _ = conn.flush();
        (1.0, cw > w + 1.0 || ch > h + 1.0)
    }

    pub fn show(&self, shown: bool) {
        let Some((conn, ..)) = display() else { return };
        let _ = if shown { conn.map_window(self.outer) } else { conn.unmap_window(self.outer) };
        let _ = conn.flush();
    }

    /// Call after the plugin's GUI is destroyed.
    pub fn close(self) {
        let Some((conn, ..)) = display() else { return };
        let _ = conn.destroy_window(self.outer);
        let _ = conn.flush();
    }
}
