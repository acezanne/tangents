//! `--screenshot <file.png>`: the window captures one of its first frames to a PNG and closes.
//! A way to check the look without any outside tool.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Frames to let pass before the capture, so fonts and layout have settled.
const SETTLE_FRAMES: u32 = 10;

pub struct Shot {
    path: PathBuf,
    frames: u32,
    requested: bool,
    done: Arc<AtomicBool>,
}

impl Shot {
    pub fn new(path: PathBuf) -> Shot {
        Shot { path, frames: 0, requested: false, done: Arc::new(AtomicBool::new(false)) }
    }

    /// Call once per frame.
    pub fn frame(&mut self, ctx: &egui::Context) {
        self.frames += 1;
        if self.done.load(Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if !self.requested && self.frames >= SETTLE_FRAMES {
            self.requested = true;
            let (path, done, repaint) = (self.path.clone(), Arc::clone(&self.done), ctx.clone());
            let cb = egui::ScreenshotCallback::new(move |img| {
                match save(&path, &img) {
                    Ok(()) => println!("screenshot: {}", path.display()),
                    Err(e) => eprintln!("screenshot: {e}"),
                }
                done.store(true, Ordering::Relaxed);
                repaint.request_repaint();
            });
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(cb));
        }
        ctx.request_repaint();
    }
}

fn save(path: &std::path::Path, img: &egui::ColorImage) -> Result<(), String> {
    let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    let [w, h] = img.size;
    let (w, h) = (u32::try_from(w).map_err(|e| e.to_string())?, u32::try_from(h).map_err(|e| e.to_string())?);
    let buf = image::RgbaImage::from_raw(w, h, bytes).ok_or("screenshot size does not match its pixels")?;
    buf.save(path).map_err(|e| e.to_string())
}
