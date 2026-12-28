//! tangents fork: a room for a plugin's editor inside a window of the app's own is made on
//! macOS and X11 only so far.

pub const SUPPORTED: bool = false;

pub struct Nest;

impl Nest {
    pub fn new(_parent: usize, _x: f64, _y: f64, _w: f64, _h: f64) -> Result<Nest, String> {
        Err("plugin editors are not shown inside the window on this platform yet".into())
    }
    pub fn handle(&self) -> usize {
        0
    }
    pub fn place(&self, _x: f64, _y: f64, _w: f64, _h: f64, _content: (f64, f64)) -> (f64, bool) {
        (1.0, false)
    }
    pub fn show(&self, _shown: bool) {}
    pub fn close(self) {}
}
