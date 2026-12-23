//! Note colours: the colouring systems that give each pitch class a colour, octave-invariant and
//! the same in every track (a C in the bass and in the tune share a colour; a chord reads as
//! related hues, a key as a family of them). Ported from the owner's immersion music visualizer
//! (bricked/warpedgolf, 2026-10-16: "it should be possible to switch between different color
//! mappings (well known ones)").
//!
//! Each system is one table C … B of the historical colours, as the sources describe them (the
//! hex values are an interpretation of their words). These are the colours as defined; how they
//! are drawn (their depth, and a lightness guard so each reads on the background) is
//! `ui::note_colour`'s.
//!
//! Also the look's note-colour choices as `prefs.json` keeps them ([`NoteLook`]).

use serde::{Deserialize, Serialize};

/// A colouring system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum System {
    /// The colours of [`System::Fifths`] in their order, a semitone a step: C at red, then C#, D, …
    #[default]
    Chromatic,
    /// The circle of fifths as a hue wheel: C at red, then G, D, A, E, B, F#, C#, G#, D#, A#, F.
    Fifths,
    Scriabin,
    Newton,
    Rimsky,
    Castel,
}

/// SCRIABIN: the clavier à lumières of Prometheus (1910), as in the colour chart usually
/// reproduced from Sabaneev's report (C red, G orange-rose, D yellow, A green, E pearly
/// blue-white, B blue, F# bright blue, Db violet, Ab purple-violet, Eb and Bb steel, F dark red:
/// his circle of fifths).
pub const SCRIABIN: [u32; 12] =
    [0xff0000, 0xce9aff, 0xffff00, 0x656599, 0xe3fbff, 0xac1c02, 0x00ccff, 0xff6500, 0xff00ff, 0x33cc33, 0x8c8a8c, 0x0000fe];

/// NEWTON: the spectrum laid over the scale in Opticks (1704): C red, D orange, E yellow, F green,
/// G blue, A indigo, B violet. He named the seven only: the five chromatic notes are the halfway
/// mixes of their neighbours (see [`newton`]). The indigo is a blue one, to stand apart from the violet.
pub const NEWTON7: [(u8, u32); 7] = [(0, 0xff0000), (2, 0xff8000), (4, 0xffff00), (5, 0x00c040), (7, 0x0050ff), (9, 0x3a2fd0), (11, 0x8f00ff)];

/// RIMSKY-KORSAKOV: his key colours as Yastrebtsev reported them (C white, D sunny yellow, E
/// sapphire blue, F green, G brownish gold, A rose, B steel blue with a gleam, F# grey-green, Db
/// dusky and warm, Eb dark and bluish grey, Ab greyish violet, Bb darkish).
pub const RIMSKY: [u32; 12] =
    [0xffffff, 0x8c7393, 0xffd700, 0x4a5a6e, 0x0f52ba, 0x2e8b57, 0x8fa98f, 0xb8860b, 0x9a7fa6, 0xff9eb5, 0x3d3d55, 0x4a6e8c];

/// CASTEL: Louis-Bertrand Castel's ocular harpsichord (1734): C blue, C# celadon, D green, D#
/// olive, E yellow, F apricot, F# orange, G red, G# crimson, A violet, A# agate (a
/// lavender one, between its neighbours), B indigo (as Newton's).
pub const CASTEL: [u32; 12] =
    [0x0047ab, 0xace1af, 0x00a050, 0x808000, 0xffe000, 0xfbbf8f, 0xff8000, 0xff0000, 0xb0102c, 0x8f00ff, 0x7a6fc0, 0x3a2fd0];

impl System {
    pub const ALL: [System; 6] = [System::Chromatic, System::Fifths, System::Scriabin, System::Newton, System::Rimsky, System::Castel];

    pub fn label(self) -> &'static str {
        match self {
            System::Chromatic => "chromatic",
            System::Fifths => "fifths",
            System::Scriabin => "scriabin",
            System::Newton => "newton",
            System::Rimsky => "rimsky",
            System::Castel => "castel",
        }
    }

    pub fn parse(s: &str) -> Option<System> {
        System::ALL.into_iter().find(|x| x.label() == s)
    }

    /// The pitch class whose colour note `pc` gives to the mixed colour of a chord on `root`: its
    /// own, but in the chromatic system. There a chord's notes lie far apart on the wheel (a
    /// triad's by thirds of it) and would mix to grey, so each counts as far from the root as it
    /// is by fifths: the chords mix as in [`System::Fifths`], from their own root's colour on.
    pub fn mix_pc(self, root: u8, pc: u8) -> u8 {
        match self {
            System::Chromatic => (root % 12 + fifths_index(pc % 12 + 12 - root % 12)) % 12,
            _ => pc % 12,
        }
    }

    /// Pitch class `pc`'s colour as defined (sRGB, 0..1).
    pub fn rgb(self, pc: u8) -> [f32; 3] {
        let pc = pc % 12;
        let table = |t: &[u32; 12]| bytes(t[usize::from(pc)]);
        match self {
            // (The note as many fifths up as this one is semitones.)
            System::Chromatic => fifths(fifths_index(pc)),
            System::Fifths => fifths(pc),
            System::Scriabin => table(&SCRIABIN),
            System::Newton => newton(pc),
            System::Rimsky => table(&RIMSKY),
            System::Castel => table(&CASTEL),
        }
    }
}

fn bytes(hex: u32) -> [f32; 3] {
    [(hex >> 16) & 0xff, (hex >> 8) & 0xff, hex & 0xff].map(|v| v as f32 / 255.0)
}

/// A MIDI pitch's pitch class (C = 0).
pub fn pitch_class(midi: i32) -> u8 {
    midi.rem_euclid(12) as u8
}

/// Pitch class `pc`'s place on the circle of fifths, 0..11 (C 0, G 1, D 2, …, F 11).
pub fn fifths_index(pc: u8) -> u8 {
    (pc % 12) * 7 % 12
}

/// FIFTHS: the hue wheel of the visualizer's festive palette (`holePalette`) at its full
/// strength (no paling): three cosines a third of a turn apart, C at red.
fn fifths(pc: u8) -> [f32; 3] {
    let t = f32::from(fifths_index(pc)) / 12.0 * std::f32::consts::TAU;
    [0.0f32, 1.0 / 3.0, 2.0 / 3.0].map(|o| 0.5 + 0.5 * (t + o * std::f32::consts::TAU).cos())
}

/// NEWTON's colour: one of his seven, or the halfway mix of the two around it.
fn newton(pc: u8) -> [f32; 3] {
    let at = |p: u8| NEWTON7.iter().find(|(q, _)| *q == p).map(|(_, h)| bytes(*h));
    if let Some(c) = at(pc) {
        return c;
    }
    match (at(pc.wrapping_sub(1)), at(pc + 1)) {
        (Some(a), Some(b)) => [0, 1, 2].map(|i| (a[i] + b[i]) / 2.0),
        _ => [0.5; 3],
    }
}

/// What a view colours by: its tracks' colours, or its notes'.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColourBy {
    Track,
    Note,
}

impl ColourBy {
    pub fn label(self) -> &'static str {
        match self {
            ColourBy::Track => "track",
            ColourBy::Note => "note",
        }
    }

    pub fn parse(s: &str) -> Option<ColourBy> {
        [ColourBy::Track, ColourBy::Note].into_iter().find(|x| x.label() == s)
    }
}

/// The look's note colours as the prefs keep them (app-wide): the system, how deep its colours
/// are drawn (percent: 100 the colours as defined, 0 neutral), and what the canvas and the
/// arrangement colour by (one switch for both: the tool palette's, the key n).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct NoteLook {
    pub system: System,
    pub depth: u8,
    pub by: ColourBy,
}

impl Default for NoteLook {
    fn default() -> Self {
        NoteLook { system: System::Chromatic, depth: 100, by: ColourBy::Note }
    }
}

impl NoteLook {
    /// What prefs without an entry were kept with: it was left out while it was the default, by
    /// fifths then. (It is always written now.)
    pub fn unsaved() -> NoteLook {
        NoteLook { system: System::Fifths, ..NoteLook::default() }
    }

    /// The depth as a fraction (0..1).
    pub fn depth(&self) -> f32 {
        f32::from(self.depth.min(100)) / 100.0
    }

    /// Whether the views colour by note.
    pub fn by_note(&self) -> bool {
        self.by == ColourBy::Note
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(c: [f32; 3]) -> String {
        let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    fn row(s: System) -> Vec<String> {
        (0..12).map(|pc| hex(s.rgb(pc))).collect()
    }

    #[test]
    fn a_chromatic_chord_mixes_the_colours_its_like_has_by_fifths() {
        // The root's place on the wheel names the chord by fifths it is like: C# as G, D as D …
        for root in 0..12u8 {
            let like = fifths_index(root);
            assert_eq!(System::Chromatic.rgb(root), System::Fifths.rgb(like));
            for step in 0..12 {
                let c = System::Chromatic.rgb(System::Chromatic.mix_pc(root, root + step));
                let f = System::Fifths.rgb(System::Fifths.mix_pc(like, like + step));
                assert!(c.iter().zip(f).all(|(a, b)| (a - b).abs() < 1e-5), "{root} + {step}: {c:?} {f:?}");
            }
        }
        assert_eq!([0, 4, 7].map(|pc| System::Chromatic.mix_pc(0, pc)), [0, 4, 1]);
        assert_eq!([1, 5, 8].map(|pc| System::Castel.mix_pc(1, pc)), [1, 5, 8], "the others: each note its own");
    }

    #[test]
    fn the_tables_give_c_to_b_as_the_sources_describe() {
        assert_eq!(
            row(System::Scriabin),
            ["#ff0000", "#ce9aff", "#ffff00", "#656599", "#e3fbff", "#ac1c02", "#00ccff", "#ff6500", "#ff00ff", "#33cc33", "#8c8a8c", "#0000fe"]
        );
        assert_eq!(
            row(System::Rimsky),
            ["#ffffff", "#8c7393", "#ffd700", "#4a5a6e", "#0f52ba", "#2e8b57", "#8fa98f", "#b8860b", "#9a7fa6", "#ff9eb5", "#3d3d55", "#4a6e8c"]
        );
        assert_eq!(
            row(System::Castel),
            ["#0047ab", "#ace1af", "#00a050", "#808000", "#ffe000", "#fbbf8f", "#ff8000", "#ff0000", "#b0102c", "#8f00ff", "#7a6fc0", "#3a2fd0"]
        );
    }

    #[test]
    fn newton_names_seven_and_the_chromatic_five_are_halfway_mixes() {
        let n = row(System::Newton);
        assert_eq!([&n[0], &n[2], &n[4], &n[5], &n[7], &n[9], &n[11]], ["#ff0000", "#ff8000", "#ffff00", "#00c040", "#0050ff", "#3a2fd0", "#8f00ff"]);
        // C# between red and orange, D# between orange and yellow, F# green/blue, G# blue/indigo,
        // A# indigo/violet.
        assert_eq!([&n[1], &n[3], &n[6], &n[8], &n[10]], ["#ff4000", "#ffc000", "#0088a0", "#1d40e8", "#6518e8"]);
    }

    #[test]
    fn fifths_go_round_the_wheel_from_red() {
        let order: Vec<u8> = [0u8, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10, 5].iter().map(|pc| fifths_index(*pc)).collect();
        assert_eq!(order, (0..12).collect::<Vec<u8>>(), "C G D A E B F# C# G# D# A# F");
        let c = System::Fifths.rgb(0);
        assert!(c[0] > 0.99 && c[1] < 0.3 && c[2] < 0.3, "C is red: {c:?}");
        // As the festive palette turns: a third of the wheel round (E) blue leads; two thirds
        // (G#) green.
        let e = System::Fifths.rgb(4);
        assert!(e[2] > e[0] && e[2] > e[1], "{e:?}");
        let gs = System::Fifths.rgb(8);
        assert!(gs[1] > gs[0] && gs[1] > gs[2], "{gs:?}");
        // Neighbours on the wheel are close, the tritone far.
        let d = |a: [f32; 3], b: [f32; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<f32>();
        assert!(d(System::Fifths.rgb(0), System::Fifths.rgb(7)) < d(System::Fifths.rgb(0), System::Fifths.rgb(6)));
    }

    #[test]
    fn chromatic_is_fifths_a_semitone_a_step() {
        for (pc, by_fifths) in [0u8, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10, 5].into_iter().enumerate() {
            assert_eq!(System::Chromatic.rgb(pc as u8), System::Fifths.rgb(by_fifths), "{pc}");
        }
        assert_eq!(NoteLook::default().system, System::Chromatic);
    }

    #[test]
    fn every_octave_has_the_same_colours() {
        for s in System::ALL {
            for midi in 0..128 {
                assert_eq!(s.rgb(pitch_class(midi)), s.rgb(pitch_class(midi % 12)), "{s:?} {midi}");
            }
        }
        assert_eq!(pitch_class(-1), 11);
        assert_eq!(pitch_class(60), 0);
    }

    #[test]
    fn the_look_reads_from_older_prefs_and_names_round_trip() {
        let old: NoteLook = serde_json::from_str("{}").unwrap();
        assert_eq!(old, NoteLook::default());
        assert_eq!(old.depth, 100);
        assert_eq!(old.by, ColourBy::Note);
        let some: NoteLook = serde_json::from_str(r#"{"system":"castel","depth":40,"by":"track"}"#).unwrap();
        assert_eq!((some.system, some.depth, some.by), (System::Castel, 40, ColourBy::Track));
        for s in System::ALL {
            assert_eq!(System::parse(s.label()), Some(s));
        }
        assert_eq!(System::parse("goethe"), None);
        assert_eq!(ColourBy::parse("note"), Some(ColourBy::Note));
    }
}
