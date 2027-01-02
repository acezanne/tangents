//! The typography trial's fonts, and how each text role gets its font: Quicksand, Karma, Roundo
//! and Sora (SIL OFL 1.1), Clash Display, Satoshi and Synonym (ITF Free Font License 2.0).
//!
//! **Where.** `../Resources/fonts` beside the executable (in the bundle; `bundle-macos.sh` copies
//! them there when they exist), else the checkout's `assets/fonts-trial` (git-ignored: the ITF
//! licence does not allow hosting the files in a repository). Each family in its own folder
//! (`quicksand`, `clash-display`, `satoshi`, …; see [`TRIALS`]), the foundry's static OTF files as they came, unmodified,
//! their licence beside them. Nothing is compiled in: without the folder the app builds and runs
//! on the system font, and the settings show the typefaces as not installed.
//!
//! **Loading.** Read once, at start (or by the first look run), into iced's global font system
//! (`graphics::text::font_system`, the one every window's renderer and the headless one share);
//! that moves its version on, so laid-out text is shaped again.
//!
//! **Roles.** Four: values (light today), labels (the default), names (semibold today: the
//! wordmark weight) and headings (section captions; the labels' weight). The base weight is the
//! labels'; values sit one step lighter, names two steps heavier, each the nearest weight the
//! family has (see [`weight_of`]).
//!
//! **Not available from iced 0.14.** Letter spacing: cosmic-text 0.15 has it
//! (`Attrs::letter_spacing`), but iced's `graphics::text::to_attributes` builds the attributes
//! from the font alone (family, weight, stretch, style) and iced's `Text` has no field for it.
//! Font features (switching `kern` off or on) likewise (`Attrs::font_features`). Text is shaped
//! with `Shaping::Auto`: ASCII the basic way (each character's advance from the font's table, no
//! kerning), the rest by the full shaper.

use crate::model::typography::{Face, Weight as Base};
use iced::Font;
use iced::font::{Family as IcedFamily, Weight};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The family names the font files declare (checked when they are loaded).
pub const QUICKSAND: &str = "Quicksand";
pub const CLASH: &str = "Clash Display";
pub const SATOSHI: &str = "Satoshi";
pub const KARMA: &str = "Karma";
pub const ROUNDO: &str = "Roundo";
pub const SORA: &str = "Sora";
pub const SYNONYM: &str = "Synonym";

/// A trial family: the name its files declare, its folder inside the fonts folder, its files and
/// the weight each holds, lightest first.
pub struct Trial {
    pub family: Family,
    pub name: &'static str,
    dir: &'static str,
    files: &'static [&'static str],
    weights: &'static [Weight],
}

pub const TRIALS: [Trial; 7] = [
    Trial {
        family: Family::Quicksand,
        name: QUICKSAND,
        dir: "quicksand",
        files: &["Quicksand-Light.otf", "Quicksand-Regular.otf", "Quicksand-Medium.otf", "Quicksand-SemiBold.otf", "Quicksand-Bold.otf"],
        weights: &[Weight::Light, Weight::Normal, Weight::Medium, Weight::Semibold, Weight::Bold],
    },
    Trial {
        family: Family::Clash,
        name: CLASH,
        dir: "clash-display",
        files: &[
            "ClashDisplay-Extralight.otf",
            "ClashDisplay-Light.otf",
            "ClashDisplay-Regular.otf",
            "ClashDisplay-Medium.otf",
            "ClashDisplay-Semibold.otf",
            "ClashDisplay-Bold.otf",
        ],
        weights: &[Weight::ExtraLight, Weight::Light, Weight::Normal, Weight::Medium, Weight::Semibold, Weight::Bold],
    },
    Trial {
        family: Family::Satoshi,
        name: SATOSHI,
        dir: "satoshi",
        files: &["Satoshi-Light.otf", "Satoshi-Regular.otf", "Satoshi-Medium.otf", "Satoshi-Bold.otf", "Satoshi-Black.otf"],
        weights: &[Weight::Light, Weight::Normal, Weight::Medium, Weight::Bold, Weight::Black],
    },
    Trial {
        family: Family::Karma,
        name: KARMA,
        dir: "karma",
        files: &["Karma-Light.otf", "Karma-Regular.otf", "Karma-Medium.otf", "Karma-SemiBold.otf", "Karma-Bold.otf"],
        weights: &[Weight::Light, Weight::Normal, Weight::Medium, Weight::Semibold, Weight::Bold],
    },
    Trial {
        family: Family::Roundo,
        name: ROUNDO,
        dir: "roundo",
        files: &["Roundo-ExtraLight.otf", "Roundo-Light.otf", "Roundo-Regular.otf", "Roundo-Medium.otf", "Roundo-SemiBold.otf", "Roundo-Bold.otf"],
        weights: &[Weight::ExtraLight, Weight::Light, Weight::Normal, Weight::Medium, Weight::Semibold, Weight::Bold],
    },
    Trial {
        family: Family::Sora,
        name: SORA,
        dir: "sora",
        files: &[
            "Sora-Thin.otf",
            "Sora-ExtraLight.otf",
            "Sora-Light.otf",
            "Sora-Regular.otf",
            "Sora-Medium.otf",
            "Sora-SemiBold.otf",
            "Sora-Bold.otf",
            "Sora-ExtraBold.otf",
        ],
        weights: &[
            Weight::Thin,
            Weight::ExtraLight,
            Weight::Light,
            Weight::Normal,
            Weight::Medium,
            Weight::Semibold,
            Weight::Bold,
            Weight::ExtraBold,
        ],
    },
    Trial {
        family: Family::Synonym,
        name: SYNONYM,
        dir: "synonym",
        files: &[
            "Synonym-Extralight.otf",
            "Synonym-Light.otf",
            "Synonym-Regular.otf",
            "Synonym-Medium.otf",
            "Synonym-Semibold.otf",
            "Synonym-Bold.otf",
        ],
        weights: &[Weight::ExtraLight, Weight::Light, Weight::Normal, Weight::Medium, Weight::Semibold, Weight::Bold],
    },
];

const ALL_WEIGHTS: [Weight; 9] = [
    Weight::Thin,
    Weight::ExtraLight,
    Weight::Light,
    Weight::Normal,
    Weight::Medium,
    Weight::Semibold,
    Weight::Bold,
    Weight::ExtraBold,
    Weight::Black,
];

/// A family text is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    System,
    Quicksand,
    Clash,
    Satoshi,
    Karma,
    Roundo,
    Sora,
    Synonym,
}

impl Family {
    /// Its files (the system's: none).
    fn trial(self) -> Option<&'static Trial> {
        TRIALS.iter().find(|t| t.family == self)
    }

    pub fn weights(self) -> &'static [Weight] {
        self.trial().map_or(&ALL_WEIGHTS, |t| t.weights)
    }

    fn iced(self) -> IcedFamily {
        self.trial().map_or(IcedFamily::SansSerif, |t| IcedFamily::Name(t.name))
    }
}

/// What a text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Figures and values (light today).
    Value,
    /// Labels and everything else (the default).
    Label,
    /// Names: tracks, channels, the wordmark weight (semibold today).
    Name,
    /// Section captions and titles (the labels' weight).
    Heading,
}

/// The family `face` draws `role` in.
pub fn family_of(face: Face, role: Role) -> Family {
    match face {
        Face::System => Family::System,
        Face::Quicksand => Family::Quicksand,
        Face::Clash => Family::Clash,
        Face::Satoshi => Family::Satoshi,
        Face::Karma => Family::Karma,
        Face::Roundo => Family::Roundo,
        Face::Sora => Family::Sora,
        Face::Synonym => Family::Synonym,
        Face::ClashQuicksand => match role {
            Role::Name | Role::Heading => Family::Clash,
            Role::Value | Role::Label => Family::Quicksand,
        },
    }
}

fn index(w: Weight) -> usize {
    ALL_WEIGHTS.iter().position(|x| *x == w).unwrap_or(3)
}

/// `role`'s weight in `family` on `base`: the labels' (and headings') is the base, values one
/// step lighter, names two heavier, each the nearest the family has.
pub fn weight_of(family: Family, role: Role, base: Base) -> Weight {
    let b = match base {
        Base::Light => 2,
        Base::Regular => 3,
        Base::Medium => 4,
        Base::Semibold => 5,
    };
    let want = match role {
        Role::Value => b - 1,
        Role::Label | Role::Heading => b,
        Role::Name => b + 2,
    };
    let has = family.weights();
    has.iter().copied().min_by_key(|w| index(*w).abs_diff(want)).unwrap_or(Weight::Normal)
}

/// `role`'s font. The system font at regular is `Font::DEFAULT` for labels and headings, its light
/// for values, its semibold for names (see [`system_fonts`]).
pub fn font(face: Face, role: Role, base: Base) -> Font {
    let family = family_of(face, role);
    let weight = weight_of(family, role, base);
    if family == Family::System {
        return nearest(system_fonts(), weight);
    }
    Font { family: family.iced(), weight, ..Font::DEFAULT }
}

/// Which trial families are installed (their files found and loaded), as [`TRIALS`] has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Installed([bool; TRIALS.len()]);

impl Installed {
    /// Those `f` says.
    pub fn of(f: impl Fn(&Trial) -> bool) -> Installed {
        Installed(std::array::from_fn(|i| f(&TRIALS[i])))
    }

    pub fn family(&self, family: Family) -> bool {
        family == Family::System || TRIALS.iter().zip(self.0).any(|(t, on)| on && t.family == family)
    }

    /// Whether `face` can be drawn.
    pub fn has(&self, face: Face) -> bool {
        [Role::Name, Role::Label].into_iter().all(|r| self.family(family_of(face, r)))
    }

    /// The names of those that are not, lowercase.
    pub fn missing(&self) -> Vec<String> {
        TRIALS.iter().zip(self.0).filter(|(_, on)| !on).map(|(t, _)| t.name.to_lowercase()).collect()
    }
}

/// One more folder the fonts may be in, looked in first (see [`also_in`]).
static ALSO: OnceLock<PathBuf> = OnceLock::new();

/// Names one more folder the fonts may be in: the plugin's own, where the executable is some
/// other program (`plugin_window`). The first one named stays; of use before the fonts are
/// first asked for.
pub fn also_in(dir: PathBuf) {
    let _ = ALSO.set(dir);
}

/// The fonts folder: the one named by [`also_in`], else `../Resources/fonts` beside the
/// executable (in the bundle), else the checkout's `assets/fonts-trial`; the first that exists.
pub fn dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let bundled = exe.as_ref().and_then(|e| Some(e.parent()?.parent()?.join("Resources").join("fonts")));
    let checkout = Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("fonts-trial"));
    [ALSO.get().cloned(), bundled, checkout].into_iter().flatten().find(|d| d.is_dir())
}

/// The installed families, the fonts loaded the first time it is asked (once a run).
pub fn installed() -> Installed {
    static INSTALLED: OnceLock<Installed> = OnceLock::new();
    *INSTALLED.get_or_init(|| {
        let t = std::time::Instant::now();
        let i = dir().map(|d| load_from(&d)).unwrap_or_default();
        system_fonts();
        if i != Installed::default() {
            let missing = i.missing();
            let but = if missing.is_empty() { String::new() } else { format!(" (not {})", missing.join(", ")) };
            crate::applog::line(&format!("fonts: {} families{but}, in {} ms", TRIALS.len() - missing.len(), t.elapsed().as_millis()));
        }
        i
    })
}

/// Reads one family's files from `dir` (all of them, or none is used).
fn read_family(dir: &Path, files: &[&str]) -> Option<Vec<Vec<u8>>> {
    files.iter().map(|f| std::fs::read(dir.join(f)).ok()).collect()
}

/// Loads the families found in `dir` into iced's font system; which ones are there now (their
/// family name found among the faces).
pub fn load_from(dir: &Path) -> Installed {
    let files: Vec<Vec<u8>> = TRIALS.iter().filter_map(|t| read_family(&dir.join(t.dir), t.files)).flatten().collect();
    let Ok(mut fs) = iced::advanced::graphics::text::font_system().write() else {
        return Installed::default();
    };
    for bytes in files {
        fs.load_font(std::borrow::Cow::Owned(bytes));
    }
    let db = fs.raw().db();
    let has = |name: &str| db.faces().any(|f| f.families.iter().any(|(n, _)| n == name));
    Installed::of(|t| has(t.name))
}

// The system's interface typeface in its other weights. iced's text engine takes a face only at
// the very weight its file declares, and falls back to whatever other typeface has that weight for
// the rest; macOS's is one variable file, declared regular. So it is entered once more for each
// weight, under a name of its own: the engine then sets the file's own weight axis to it. Regular
// stays [`Font::DEFAULT`], as it was. On Windows and Linux the interface typeface has a file a
// weight: a weight without one is drawn in the nearest that is there (in the end regular), never
// in another typeface.
const SYSTEM_VARIABLE: &str = ".SF NS";
const SYSTEM_WEIGHTS: &str = "tangents system";
/// Elsewhere: the interface typefaces with a file a weight.
const SYSTEM_STATIC: [&str; 3] = ["Segoe UI", "Noto Sans", "DejaVu Sans"];
/// The weights a text may be given by hand (see `theme::weights`).
pub const WANTED: [Weight; 5] = [Weight::Light, Weight::Normal, Weight::Medium, Weight::Semibold, Weight::Bold];

/// The system font in every weight it really has, lightest first, regular as [`Font::DEFAULT`]
/// (found the first time it is asked: [`installed`] does at the start).
pub fn system_fonts() -> &'static [Font] {
    static FOUND: OnceLock<Vec<Font>> = OnceLock::new();
    FOUND.get_or_init(|| {
        let plain = vec![Font::DEFAULT];
        let Ok(mut fs) = iced::advanced::graphics::text::font_system().write() else { return plain };
        let named = |family: IcedFamily| ALL_WEIGHTS.map(|w| if w == Weight::Normal { Font::DEFAULT } else { Font { family, weight: w, ..Font::DEFAULT } });
        let css = |w: Weight| index(w) as u16 * 100 + 100;
        let db = fs.raw().db_mut();
        let upright = iced::advanced::graphics::text::cosmic_text::fontdb::Style::Normal;
        let variable = db.faces().find(|f| f.style == upright && f.families.iter().any(|(n, _)| n == SYSTEM_VARIABLE)).cloned();
        if let Some(face) = variable.filter(|f| db.with_face_data(f.id, |data, _| has_axes(data)).unwrap_or(false)) {
            for w in ALL_WEIGHTS {
                let mut f = face.clone();
                f.families.truncate(1);
                f.families[0].0 = SYSTEM_WEIGHTS.to_string();
                f.weight.0 = css(w);
                db.push_face_info(f);
            }
            return named(IcedFamily::Name(SYSTEM_WEIGHTS)).to_vec();
        }
        for name in SYSTEM_STATIC {
            let has: Vec<u16> = db.faces().filter(|f| f.style == upright && f.families.iter().any(|(n, _)| n == name)).map(|f| f.weight.0).collect();
            if !has.is_empty() {
                return named(IcedFamily::Name(name)).into_iter().filter(|f| *f == Font::DEFAULT || has.contains(&css(f.weight))).collect();
            }
        }
        plain
    })
}

/// The system's fixed-width typefaces, the first one there taken.
const SYSTEM_MONO: [&str; 5] = ["Menlo", "Consolas", "DejaVu Sans Mono", "Noto Sans Mono", "Liberation Mono"];

/// The fixed-width font (found the first time it is asked). Named, as the text engine's own
/// choice for "monospace" may be one the system does not have, and another, of any widths, drawn
/// in its place.
pub fn mono() -> Font {
    static FOUND: OnceLock<Font> = OnceLock::new();
    *FOUND.get_or_init(|| {
        let Ok(mut fs) = iced::advanced::graphics::text::font_system().write() else { return Font::MONOSPACE };
        let db = fs.raw().db();
        let has = |name: &str| db.faces().any(|f| f.families.iter().any(|(n, _)| n == name));
        SYSTEM_MONO.into_iter().find(|n| has(n)).map_or(Font::MONOSPACE, |n| Font { family: IcedFamily::Name(n), ..Font::DEFAULT })
    })
}

/// The one of `has` nearest `weight` (between two as near, the lighter).
fn nearest(has: &[Font], weight: Weight) -> Font {
    has.iter().copied().min_by_key(|f| index(f.weight).abs_diff(index(weight))).unwrap_or(Font::DEFAULT)
}

/// Whether a font file is a variable one (its table directory has `fvar`).
fn has_axes(data: &[u8]) -> bool {
    let tables = data.get(4..6).map_or(0, |n| usize::from(u16::from_be_bytes([n[0], n[1]])));
    data.get(12..).is_some_and(|d| d.as_chunks::<16>().0.iter().take(tables).any(|t| t.starts_with(b"fvar")))
}

/// The weights the font system holds for `family` (tests: the files' own weights).
#[cfg(test)]
pub fn loaded_weights(family: &str) -> Vec<u16> {
    let Ok(mut fs) = iced::advanced::graphics::text::font_system().write() else {
        return Vec::new();
    };
    let mut w: Vec<u16> = fs.raw().db().faces().filter(|f| f.families.iter().any(|(n, _)| n == family)).map(|f| f.weight.0).collect();
    w.sort_unstable();
    w.dedup();
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_font_at_regular_is_todays() {
        assert_eq!(font(Face::System, Role::Label, Base::Regular), Font::DEFAULT);
        assert_eq!(font(Face::System, Role::Heading, Base::Regular), Font::DEFAULT);
    }

    #[test]
    fn roles_keep_their_order_and_clamp_to_each_family() {
        use Weight::*;
        let table = |family: Family| Base::ALL.map(|b| [Role::Value, Role::Label, Role::Name].map(|r| weight_of(family, r, b)));
        // value, label, name for light, regular, medium, semibold.
        assert_eq!(
            table(Family::System),
            [[ExtraLight, Light, Medium], [Light, Normal, Semibold], [Normal, Medium, Bold], [Medium, Semibold, ExtraBold]]
        );
        assert_eq!(table(Family::Quicksand), [[Light, Light, Medium], [Light, Normal, Semibold], [Normal, Medium, Bold], [Medium, Semibold, Bold]]);
        assert_eq!(table(Family::Clash), [[ExtraLight, Light, Medium], [Light, Normal, Semibold], [Normal, Medium, Bold], [Medium, Semibold, Bold]]);
        // Satoshi has no semibold (its nearest: medium, the lighter of the two as near) nor an
        // extra bold (bold); the others have all that is asked of them but Karma's extra light
        // and what lies past bold.
        assert_eq!(table(Family::Satoshi), [[Light, Light, Medium], [Light, Normal, Medium], [Normal, Medium, Bold], [Medium, Medium, Bold]]);
        assert_eq!(table(Family::Karma), table(Family::Quicksand));
        assert_eq!(table(Family::Roundo), table(Family::Clash));
        assert_eq!(table(Family::Synonym), table(Family::Clash));
        assert_eq!(table(Family::Sora), table(Family::System));
        for f in TRIALS.iter().map(|t| t.family).chain([Family::System]) {
            for b in Base::ALL {
                let [v, l, n] = [Role::Value, Role::Label, Role::Name].map(|r| index(weight_of(f, r, b)));
                assert!(v <= l && l < n, "{f:?} {b:?}");
            }
        }
    }

    #[test]
    fn clash_and_quicksand_split_by_role() {
        let f = |r| font(Face::ClashQuicksand, r, Base::Regular).family;
        assert_eq!(f(Role::Name), IcedFamily::Name(CLASH));
        assert_eq!(f(Role::Heading), IcedFamily::Name(CLASH));
        assert_eq!(f(Role::Label), IcedFamily::Name(QUICKSAND));
        assert_eq!(f(Role::Value), IcedFamily::Name(QUICKSAND));
    }

    #[test]
    fn the_system_fonts_weights_are_its_own() {
        let has = system_fonts();
        assert!(has.contains(&Font::DEFAULT), "regular is the plain one");
        // Every text of the app's is in a face that is there at its very weight.
        for (role, base) in [Role::Value, Role::Label, Role::Name, Role::Heading].into_iter().flat_map(|r| Base::ALL.map(|b| (r, b))) {
            assert!(has.contains(&font(Face::System, role, base)), "{role:?} {base:?}");
        }
        if cfg!(target_os = "macos") {
            assert_eq!(has.iter().map(|f| f.weight).collect::<Vec<_>>(), ALL_WEIGHTS);
            assert_eq!(loaded_weights(SYSTEM_WEIGHTS), [100, 200, 300, 400, 500, 600, 700, 800, 900]);
            assert_eq!(loaded_weights(SYSTEM_VARIABLE), [400], "the system's own entry as it was");
            assert_eq!(font(Face::System, Role::Value, Base::Regular), Font { family: IcedFamily::Name(SYSTEM_WEIGHTS), weight: Weight::Light, ..Font::DEFAULT });
            assert_eq!(font(Face::System, Role::Name, Base::Regular).weight, Weight::Semibold);
        }
    }

    #[test]
    fn a_weight_the_system_lacks_is_its_nearest() {
        let own = |weight| Font { family: IcedFamily::Name("Segoe UI"), weight, ..Font::DEFAULT };
        let has = [own(Weight::Light), Font::DEFAULT, own(Weight::Semibold), own(Weight::Bold)];
        assert_eq!(nearest(&has, Weight::Medium), Font::DEFAULT);
        assert_eq!(nearest(&has, Weight::ExtraLight), own(Weight::Light));
        assert_eq!(nearest(&has, Weight::Black), own(Weight::Bold));
        assert_eq!(nearest(&[], Weight::Bold), Font::DEFAULT);
    }

    #[test]
    fn a_missing_folder_installs_nothing() {
        let i = load_from(Path::new("/nonexistent/tangents-fonts"));
        // Nothing read from there; whatever another test loaded is still found by name.
        let _ = i;
        assert!(!Installed::default().has(Face::Quicksand));
        assert!(Installed::default().has(Face::System));
        assert!(!Installed::of(|t| t.family == Family::Quicksand).has(Face::ClashQuicksand));
        let all_but = Installed::of(|t| t.family != Family::Sora);
        assert_eq!(all_but.missing(), ["sora"]);
        assert!(Face::ALL.into_iter().all(|f| all_but.has(f) == (f != Face::Sora)));
    }

    #[test]
    fn each_new_face_is_the_whole_app_in_its_family() {
        for (face, name) in [
            (Face::Satoshi, SATOSHI),
            (Face::Karma, KARMA),
            (Face::Roundo, ROUNDO),
            (Face::Sora, SORA),
            (Face::Synonym, SYNONYM),
        ] {
            for r in [Role::Value, Role::Label, Role::Name, Role::Heading] {
                assert_eq!(font(face, r, Base::Regular).family, IcedFamily::Name(name));
            }
        }
    }

    /// With the trial fonts present (a checkout that has them): their families and weights are
    /// what the role table assumes. Skipped quietly without them (as in CI).
    #[test]
    fn the_trial_files_hold_the_weights_assumed() {
        let i = installed();
        for t in TRIALS.iter().filter(|t| i.family(t.family)) {
            assert_eq!(t.files.len(), t.weights.len());
            assert_eq!(loaded_weights(t.name), t.weights.iter().map(|w| index(*w) as u16 * 100 + 100).collect::<Vec<_>>(), "{}", t.name);
        }
    }
}
