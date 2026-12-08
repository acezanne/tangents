//! Track colours: the palette of the colour picker, and colours as text ("#rrggbb").
//!
//! 32 inks in eight hue columns (coral, amber, lime, mint, cyan, blue, violet, pink), four tints
//! each, pale to deep. They are vector-display inks like the default ones (all six instrument
//! colours and the four drum pinks are among them), light enough to glow on the deep-space
//! background without going neon. A track keeps its default colour until one is picked; picked
//! colours are saved in the tangents file by track id.

use iced::Color;

const fn rgb(hex: u32) -> Color {
    Color::from_rgb8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Columns of the palette (its hues); it has four rows (tints).
pub const COLUMNS: usize = 8;

/// The palette, row by row (pale, ink, vivid, deep), each row through the hues.
pub const PALETTE: [Color; 32] = [
    // pale
    rgb(0xffc9c0),
    rgb(0xffe1b8),
    rgb(0xf2f5b4),
    rgb(0xc4f7d6),
    rgb(0xc0f2ff),
    rgb(0xd4e0ff),
    rgb(0xe6d4ff),
    rgb(0xffc8e8),
    // ink
    rgb(0xffae9a),
    rgb(0xffc47a),
    rgb(0xe6ef7a),
    rgb(0x93efb2),
    rgb(0x7fe3ff),
    rgb(0xa8bfff),
    rgb(0xd2b0ff),
    rgb(0xff9ed6),
    // vivid
    rgb(0xff8a78),
    rgb(0xffa94d),
    rgb(0xcde35c),
    rgb(0x5fe39b),
    rgb(0x45cdf5),
    rgb(0x7f9bff),
    rgb(0xe29aff),
    rgb(0xff8fd8),
    // deep
    rgb(0xe0625a),
    rgb(0xdb8b3c),
    rgb(0xa3c040),
    rgb(0x3dbf7a),
    rgb(0x2ea6d6),
    rgb(0x5f78e8),
    rgb(0xa77bff),
    rgb(0xff7aa8),
];

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// "#rrggbb" (lowercase).
pub fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b))
}

/// Reads "#rrggbb", "rrggbb" or the short "#rgb" (case-insensitive, spaces around ignored).
pub fn parse_hex(text: &str) -> Option<Color> {
    let t = text.trim();
    let t = t.strip_prefix('#').unwrap_or(t);
    if !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(t, 16).ok()?;
    match t.len() {
        6 => Some(rgb(v)),
        3 => {
            let (r, g, b) = ((v >> 8) & 0xf, (v >> 4) & 0xf, v & 0xf);
            Some(rgb(((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11)))
        }
        _ => None,
    }
}

/// Whether two colours are the same to the byte (what the file keeps).
pub fn same(a: Color, b: Color) -> bool {
    hex(a) == hex(b)
}

#[cfg(test)]
mod tests {
    use super::{PALETTE, hex, parse_hex, same};
    use crate::ui::theme;

    #[test]
    fn the_palette_has_32_distinct_inks_with_the_defaults_among_them() {
        let names: std::collections::BTreeSet<String> = PALETTE.iter().map(|c| hex(*c)).collect();
        assert_eq!(names.len(), 32, "no colour twice");
        for c in theme::INSTRUMENTS.iter().chain((0..4).map(theme::drum).collect::<Vec<_>>().iter()) {
            assert!(PALETTE.iter().any(|p| same(*p, *c)), "{} is in the palette", hex(*c));
        }
        // Light enough to glow on the background: none darker than a mid grey.
        for c in PALETTE {
            assert!(0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b > 0.35, "{}", hex(c));
        }
    }

    #[test]
    fn sixteen_tracks_of_a_kind_each_have_their_own_default_colour_from_the_palette() {
        for (kind, list) in [("instrument", &theme::INSTRUMENTS), ("drums", &theme::DRUMS)] {
            let names: std::collections::BTreeSet<String> = list.iter().map(|c| hex(*c)).collect();
            assert_eq!(names.len(), 16, "{kind}: no colour twice");
            for c in list {
                assert!(PALETTE.iter().any(|p| same(*p, *c)), "{kind}: {} is in the palette", hex(*c));
            }
        }
        let names: std::collections::BTreeSet<String> = theme::AUDIO.iter().map(|c| hex(*c)).collect();
        assert_eq!(names.len(), 16, "audio: no colour twice");
        // Neighbours (the next track added) are told apart: not the same hue column and tint.
        for list in [&theme::INSTRUMENTS, &theme::DRUMS, &theme::AUDIO] {
            for w in list.windows(2) {
                let d = (w[0].r - w[1].r).abs() + (w[0].g - w[1].g).abs() + (w[0].b - w[1].b).abs();
                assert!(d > 0.15, "{} next to {}", hex(w[0]), hex(w[1]));
            }
        }
    }

    #[test]
    fn hex_round_trips_and_rejects_junk() {
        for c in PALETTE {
            assert_eq!(parse_hex(&hex(c)).map(hex), Some(hex(c)));
        }
        assert_eq!(parse_hex(" FF9ED6 ").map(hex).as_deref(), Some("#ff9ed6"));
        assert_eq!(parse_hex("#abc").map(hex).as_deref(), Some("#aabbcc"));
        for bad in ["", "#", "#12345", "#1234567", "#gg0000", "red", "+12345"] {
            assert!(parse_hex(bad).is_none(), "{bad:?}");
        }
    }
}
