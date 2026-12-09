//! Track colours: the palette of the colour picker, and colours as text ("#rrggbb").
//!
//! 32 inks in eight hue columns (coral, amber, lime, mint, cyan, blue, violet, pink), four tints
//! each, pale to deep. They are vector-display inks like the default ones (the default colours
//! are among them, but for the first instrument's signature red, which has a row of its own above
//! them), light enough to glow on the deep-space background without going neon. Under the palette
//! are sixteen custom colours of the user's own, app-wide. A track keeps its default colour until
//! one is picked; picked colours are saved in the tangents file by track id.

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

/// The tangents signature colours: a row of eight above the palette, filled over time. The
/// empty ones show as faint rings.
pub const SIGNATURES: [Option<Color>; 8] = [Some(crate::ui::theme::SIGNATURE), None, None, None, None, None, None, None];

/// The custom colours under the palette: two rows of eight, kept app-wide in the prefs.
pub const CUSTOM_SLOTS: usize = 16;
pub type Customs = [Option<Color>; CUSTOM_SLOTS];

/// The custom colours as the prefs keep them (unreadable ones and those past the slots are
/// dropped).
pub fn customs_from(saved: &[Option<String>]) -> Customs {
    let mut out = [None; CUSTOM_SLOTS];
    for (slot, s) in out.iter_mut().zip(saved) {
        *slot = s.as_deref().and_then(parse_hex);
    }
    out
}

/// The custom colours for the prefs: up to the last filled slot (none at all when all are empty).
pub fn customs_to(c: &Customs) -> Vec<Option<String>> {
    let n = c.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
    c[..n].iter().map(|s| s.map(hex)).collect()
}

/// Whether a picker slot holding `slot` shows the selected ring for the track colour `current`
/// (the same in all three groups; an empty slot never does).
pub fn ringed(slot: Option<Color>, current: Color) -> bool {
    slot.is_some_and(|c| same(c, current))
}

#[cfg(test)]
mod tests {
    use super::{CUSTOM_SLOTS, PALETTE, SIGNATURES, customs_from, customs_to, hex, parse_hex, ringed, same};
    use crate::ui::theme;

    /// In the palette, or in the signature row.
    fn pickable(c: iced::Color) -> bool {
        PALETTE.iter().chain(SIGNATURES.iter().flatten()).any(|p| same(*p, c))
    }

    #[test]
    fn the_signature_row_starts_with_the_red_and_waits_for_seven_more() {
        assert_eq!(SIGNATURES.len(), 8);
        assert_eq!(SIGNATURES[0].map(hex).as_deref(), Some("#b84e4d"));
        assert!(SIGNATURES[1..].iter().all(Option::is_none));
        assert!(!PALETTE.iter().any(|p| same(*p, theme::SIGNATURE)), "not twice in the picker");
    }

    #[test]
    fn custom_colours_go_to_the_prefs_and_back() {
        let mut c = [None; CUSTOM_SLOTS];
        assert!(customs_to(&c).is_empty(), "nothing in the file while all are empty");
        c[0] = parse_hex("#123456");
        c[5] = parse_hex("#abcdef");
        let saved = customs_to(&c);
        assert_eq!(saved.len(), 6, "up to the last filled slot");
        assert_eq!(saved[5].as_deref(), Some("#abcdef"));
        assert_eq!(customs_from(&saved).map(|s| s.map(hex)), c.map(|s| s.map(hex)));
        // Junk and slots past the sixteen are dropped.
        let mut odd = vec![Some("nope".to_string()), None, Some("#ff0000".into())];
        odd.resize(20, Some("#00ff00".into()));
        let back = customs_from(&odd);
        assert!(back[0].is_none() && back[1].is_none());
        assert_eq!(back[2].map(hex).as_deref(), Some("#ff0000"));
        assert_eq!(back.len(), CUSTOM_SLOTS);
    }

    #[test]
    fn the_selected_ring_is_on_every_slot_of_the_current_colour_in_all_three_groups() {
        let red = theme::SIGNATURE;
        let mut customs = [None; CUSTOM_SLOTS];
        customs[3] = Some(red);
        customs[4] = parse_hex("#ffc9c0");
        let rings = |current| {
            let sig = SIGNATURES.iter().filter(|s| ringed(**s, current)).count();
            let pal = PALETTE.iter().filter(|p| ringed(Some(**p), current)).count();
            let cus = customs.iter().filter(|s| ringed(**s, current)).count();
            (sig, pal, cus)
        };
        assert_eq!(rings(red), (1, 0, 1), "the signature red and the custom slot holding it");
        assert_eq!(rings(PALETTE[0]), (0, 1, 1), "a palette pink and its custom copy");
        assert_eq!(rings(PALETTE[9]), (0, 1, 0));
        assert_eq!(rings(parse_hex("#010203").unwrap_or(red)), (0, 0, 0), "a colour from elsewhere: no ring");
        assert!(!ringed(None, red), "an empty slot never");
    }

    #[test]
    fn the_palette_has_32_distinct_inks_with_the_defaults_among_them() {
        let names: std::collections::BTreeSet<String> = PALETTE.iter().map(|c| hex(*c)).collect();
        assert_eq!(names.len(), 32, "no colour twice");
        for c in theme::INSTRUMENTS.iter().chain((0..4).map(theme::drum).collect::<Vec<_>>().iter()) {
            assert!(pickable(*c), "{} is in the palette", hex(*c));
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
                assert!(pickable(*c), "{kind}: {} is in the palette", hex(*c));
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
