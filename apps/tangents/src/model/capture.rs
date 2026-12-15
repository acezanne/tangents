//! A to-do's capture (see `app::todo_pick`): the window's pixels as the window gives them
//! (physical pixels, RGBA, with its scale factor), cut to the region picked (logical points),
//! kept as a PNG, and made small again to be drawn (a thumbnail, see `ui::shot_view`).
//!
//! Only the app's own window is ever captured: the pixels come from its renderer.

use std::path::Path;
use std::sync::Arc;

/// An image: RGBA bytes, `w` × `h` pixels.
#[derive(Clone, PartialEq)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub rgba: Arc<Vec<u8>>,
}

impl std::fmt::Debug for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pixels({}x{})", self.w, self.h)
    }
}

/// The longest side a kept capture has (pixels); a larger one is made smaller first.
pub const KEEP_MAX: u32 = 1600;
/// The least size of a picked region (points): a click is never a sliver.
pub const MIN_SIDE: f32 = 8.0;
/// The box around a click that finds no element (points).
pub const CLICK_BOX: (f32, f32) = (160.0, 100.0);

/// A rectangle in points: x, y, w, h.
pub type Rect = (f32, f32, f32, f32);

/// The rectangle between two points of a drag, clamped into a `win` window.
pub fn drag_rect(a: (f32, f32), b: (f32, f32), win: (f32, f32)) -> Rect {
    let (x0, x1) = (a.0.min(b.0).clamp(0.0, win.0), a.0.max(b.0).clamp(0.0, win.0));
    let (y0, y1) = (a.1.min(b.1).clamp(0.0, win.1), a.1.max(b.1).clamp(0.0, win.1));
    (x0, y0, x1 - x0, y1 - y0)
}

/// The default box around a click at `p` ([`CLICK_BOX`]), moved to stay inside a `win` window.
pub fn click_box(p: (f32, f32), win: (f32, f32)) -> Rect {
    let (w, h) = (CLICK_BOX.0.min(win.0), CLICK_BOX.1.min(win.1));
    let x = (p.0 - w / 2.0).clamp(0.0, (win.0 - w).max(0.0));
    let y = (p.1 - h / 2.0).clamp(0.0, (win.1 - h).max(0.0));
    (x, y, w, h)
}

/// `r` at least [`MIN_SIDE`] each way (grown about its centre), inside a `win` window.
pub fn at_least(r: Rect, win: (f32, f32)) -> Rect {
    let w = r.2.max(MIN_SIDE).min(win.0);
    let h = r.3.max(MIN_SIDE).min(win.1);
    let x = (r.0 + r.2 / 2.0 - w / 2.0).clamp(0.0, (win.0 - w).max(0.0));
    let y = (r.1 + r.3 / 2.0 - h / 2.0).clamp(0.0, (win.1 - h).max(0.0));
    (x, y, w, h)
}

/// The pixels of region `r` (points) in an image `img_w` × `img_h` taken at `scale`: x, y, w, h
/// in pixels, inside the image (none if nothing is left).
pub fn crop_px(r: Rect, scale: f32, img_w: u32, img_h: u32) -> Option<(u32, u32, u32, u32)> {
    let s = if scale > 0.0 { scale } else { 1.0 };
    let x0 = (r.0 * s).round().clamp(0.0, img_w as f32) as u32;
    let y0 = (r.1 * s).round().clamp(0.0, img_h as f32) as u32;
    let x1 = ((r.0 + r.2) * s).round().clamp(0.0, img_w as f32) as u32;
    let y1 = ((r.1 + r.3) * s).round().clamp(0.0, img_h as f32) as u32;
    (x1 > x0 && y1 > y0).then(|| (x0, y0, x1 - x0, y1 - y0))
}

/// Region `r` (points) cut out of a capture `img` taken at `scale`; none if it is outside.
pub fn crop(img: &Pixels, r: Rect, scale: f32) -> Option<Pixels> {
    let (x, y, w, h) = crop_px(r, scale, img.w, img.h)?;
    if img.rgba.len() < (img.w * img.h * 4) as usize {
        return None;
    }
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for row in y..y + h {
        let at = ((row * img.w + x) * 4) as usize;
        out.extend_from_slice(&img.rgba[at..at + (w * 4) as usize]);
    }
    Some(Pixels { w, h, rgba: Arc::new(out) })
}

/// The size of a `w` × `h` image fitted into `max_w` × `max_h`, keeping its aspect (never
/// larger than it is).
pub fn fit(w: f32, h: f32, max_w: f32, max_h: f32) -> (f32, f32) {
    if w <= 0.0 || h <= 0.0 {
        return (0.0, 0.0);
    }
    let k = (max_w / w).min(max_h / h).min(1.0);
    (w * k, h * k)
}

/// The size `img` is shown at, fitted into `max_w` × `max_h` points (taken at `scale`, so a
/// region shows about as large as it was, never larger).
pub fn shown(img: &Pixels, scale: f32, max_w: f32, max_h: f32) -> (f32, f32) {
    let s = if scale > 0.0 { scale } else { 1.0 };
    fit(img.w as f32 / s, img.h as f32 / s, max_w, max_h)
}

/// `img` made at most `max` pixels on its longest side (an average of the pixels each new one
/// covers); as it is when already small enough.
pub fn shrink(img: &Pixels, max: u32) -> Pixels {
    let long = img.w.max(img.h);
    if long <= max || max == 0 {
        return img.clone();
    }
    let (w, h) = (((img.w as u64 * max as u64) / long as u64).max(1) as u32, ((img.h as u64 * max as u64) / long as u64).max(1) as u32);
    let mut out = vec![0u8; (w * h * 4) as usize];
    for ty in 0..h {
        let (sy0, sy1) = (ty * img.h / h, ((ty + 1) * img.h / h).max(ty * img.h / h + 1).min(img.h));
        for tx in 0..w {
            let (sx0, sx1) = (tx * img.w / w, ((tx + 1) * img.w / w).max(tx * img.w / w + 1).min(img.w));
            let mut sum = [0u32; 4];
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let i = ((sy * img.w + sx) * 4) as usize;
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += u32::from(img.rgba[i + c]);
                    }
                }
            }
            let n = ((sy1 - sy0) * (sx1 - sx0)).max(1);
            let o = ((ty * w + tx) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (sum[c] / n) as u8;
            }
        }
    }
    Pixels { w, h, rgba: Arc::new(out) }
}

/// `img` as a PNG file at `path` (its folder made if need be).
pub fn write_png(img: &Pixels, path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let buf = image::RgbaImage::from_raw(img.w, img.h, img.rgba.to_vec()).ok_or("the capture's size does not match its pixels")?;
    let tmp = path.with_extension("png.tmp");
    buf.save_with_format(&tmp, image::ImageFormat::Png).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The PNG at `path`, read.
pub fn read_png(path: &Path) -> Result<Pixels, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).map_err(|e| format!("{}: {e}", path.display()))?.to_rgba8();
    let (w, h) = img.dimensions();
    Ok(Pixels { w, h, rgba: Arc::new(img.into_raw()) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test picture: each pixel's red its x, green its y.
    fn ramp(w: u32, h: u32) -> Pixels {
        let mut v = Vec::new();
        for y in 0..h {
            for x in 0..w {
                v.extend_from_slice(&[x as u8, y as u8, 7, 255]);
            }
        }
        Pixels { w, h, rgba: Arc::new(v) }
    }

    #[test]
    fn a_region_crops_the_same_place_at_scale_one_and_two() {
        // A 100 × 60 point window: 100 × 60 pixels at scale 1, 200 × 120 at scale 2.
        let r = (10.0, 20.0, 30.0, 15.0);
        assert_eq!(crop_px(r, 1.0, 100, 60), Some((10, 20, 30, 15)));
        assert_eq!(crop_px(r, 2.0, 200, 120), Some((20, 40, 60, 30)));
        let one = crop(&ramp(100, 60), r, 1.0).unwrap();
        assert_eq!((one.w, one.h), (30, 15));
        assert_eq!(&one.rgba[..4], &[10, 20, 7, 255], "its first pixel is the region's corner");
        let two = crop(&ramp(200, 120), r, 2.0).unwrap();
        assert_eq!((two.w, two.h), (60, 30));
        assert_eq!(&two.rgba[..2], &[20, 40]);
        let last = two.rgba.len() - 4;
        assert_eq!(&two.rgba[last..last + 2], &[79, 69]);
        // Over the edge: cut at it; outside: nothing.
        assert_eq!(crop_px((90.0, 50.0, 30.0, 30.0), 2.0, 200, 120), Some((180, 100, 20, 20)));
        assert_eq!(crop_px((120.0, 0.0, 10.0, 10.0), 1.0, 100, 60), None);
    }

    #[test]
    fn drags_clicks_and_fits() {
        assert_eq!(drag_rect((50.0, 40.0), (10.0, 10.0), (100.0, 100.0)), (10.0, 10.0, 40.0, 30.0));
        assert_eq!(drag_rect((-5.0, 90.0), (20.0, 130.0), (100.0, 100.0)), (0.0, 90.0, 20.0, 10.0));
        // A click's box: centred on it, moved inside the window at its edges.
        assert_eq!(click_box((500.0, 300.0), (960.0, 640.0)), (420.0, 250.0, 160.0, 100.0));
        assert_eq!(click_box((5.0, 630.0), (960.0, 640.0)), (0.0, 540.0, 160.0, 100.0));
        assert_eq!(at_least((10.0, 10.0, 2.0, 40.0), (100.0, 100.0)), (7.0, 10.0, 8.0, 40.0));
        assert_eq!(fit(560.0, 180.0, 280.0, 180.0), (280.0, 90.0));
        assert_eq!(fit(100.0, 50.0, 280.0, 180.0), (100.0, 50.0), "never larger");
        assert_eq!(shown(&ramp(200, 100), 2.0, 280.0, 180.0), (100.0, 50.0));
    }

    #[test]
    fn a_large_capture_is_made_smaller_and_kept_as_a_png() {
        let big = ramp(240, 120);
        let small = shrink(&big, 60);
        assert_eq!((small.w, small.h), (60, 30));
        // Each new pixel the average of the 4 × 4 it covers: x 0..3 → 1 (1.5 floored).
        assert_eq!(&small.rgba[..3], &[1, 1, 7]);
        assert_eq!(shrink(&small, 100), small);
        let dir = crate::tempdir::TempDir::new("tangents-capture");
        let path = dir.to_path_buf().join("todos").join("3.png");
        write_png(&small, &path).unwrap();
        let back = read_png(&path).unwrap();
        assert_eq!(back, small);
        assert!(!path.with_extension("png.tmp").exists());
    }
}
