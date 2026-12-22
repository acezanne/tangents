//! OKLCH, the perceptual colour space the look's pickers work in: lightness `l` (0 black to 1
//! white), chroma `c` (0 grey; sRGB reaches about 0.32) and hue `h` (degrees). Equal steps look
//! about equally far apart, so the region of allowed colours is a smooth shape (see
//! `theme_rules`). After Björn Ottosson's Oklab.

use iced::Color;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Oklch {
    pub l: f32,
    pub c: f32,
    pub h: f32,
}

fn to_linear(v: f32) -> f32 {
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

impl Oklch {
    pub const fn new(l: f32, c: f32, h: f32) -> Oklch {
        Oklch { l, c, h }
    }

    /// The OKLCH of an sRGB colour (its alpha ignored).
    pub fn of(color: Color) -> Oklch {
        let (r, g, b) = (to_linear(color.r), to_linear(color.g), to_linear(color.b));
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        let big_l = 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s;
        let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
        let bb = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
        Oklch { l: big_l, c: a.hypot(bb), h: bb.atan2(a).to_degrees().rem_euclid(360.0) }
    }

    /// The linear sRGB channels (may be out of 0..1: outside the gamut).
    fn linear(self) -> [f32; 3] {
        let (a, b) = (self.c * self.h.to_radians().cos(), self.c * self.h.to_radians().sin());
        let l = (self.l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
        let m = (self.l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
        let s = (self.l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
    }

    /// The sRGB colour, if it is one (inside the gamut, give or take a rounding).
    pub fn color(self) -> Option<Color> {
        let lin = self.linear();
        if lin.iter().any(|v| !(-0.000_5..=1.000_5).contains(v)) {
            return None;
        }
        let [r, g, b] = lin.map(|v| to_srgb(v.clamp(0.0, 1.0)));
        Some(Color::from_rgb(r, g, b))
    }

    /// As [`Oklch::clamped`] with no channel cut off at all: near black the little that one
    /// allows would turn the hue.
    pub fn fitted(self) -> Color {
        let fits = |c: f32| Oklch { c, ..self }.linear().iter().all(|v| (-1e-6..=1.000_001).contains(v));
        let (mut lo, mut hi) = (0.0f32, self.c);
        if fits(hi) {
            lo = hi;
        }
        for _ in 0..20 {
            let m = (lo + hi) / 2.0;
            if fits(m) { lo = m } else { hi = m }
        }
        let [r, g, b] = Oklch { c: lo, ..self }.linear().map(|v| to_srgb(v.clamp(0.0, 1.0)));
        Color::from_rgb(r, g, b)
    }

    /// The sRGB colour with its chroma lowered as far as it must be to be one.
    pub fn clamped(self) -> Color {
        if let Some(c) = self.color() {
            return c;
        }
        let (mut lo, mut hi) = (0.0f32, self.c);
        for _ in 0..20 {
            let m = (lo + hi) / 2.0;
            if (Oklch { c: m, ..self }).color().is_some() { lo = m } else { hi = m }
        }
        Oklch { c: lo, ..self }.color().unwrap_or(Color::from_rgb(self.l, self.l, self.l))
    }
}

/// A colour as bytes and back: what a picked colour is once it is kept ("#rrggbb").
pub fn quantize(c: Color) -> Color {
    let [r, g, b] = [c.r, c.g, c.b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color::from_rgb8(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_go_round_through_oklch() {
        for c in [Color::from_rgb8(0xdd, 0xd7, 0xcc), Color::from_rgb8(0x02, 0x02, 0x09), Color::from_rgb8(0xc9, 0xa2, 0xff), Color::WHITE, Color::BLACK] {
            let back = Oklch::of(c).color().unwrap();
            assert!((back.r - c.r).abs() < 1e-3 && (back.g - c.g).abs() < 1e-3 && (back.b - c.b).abs() < 1e-3, "{c:?} {back:?}");
        }
        let w = Oklch::of(Color::WHITE);
        assert!((w.l - 1.0).abs() < 1e-3 && w.c < 1e-3);
        assert!(Oklch::new(0.5, 0.4, 140.0).color().is_none(), "too vivid for sRGB");
        let c = Oklch::new(0.5, 0.4, 140.0).clamped();
        assert!((Oklch::of(c).l - 0.5).abs() < 0.01);
    }
}
