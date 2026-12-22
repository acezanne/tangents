//! The typography trial's fonts: Quicksand (SIL OFL 1.1) and Clash Display (ITF Free Font
//! License 2.0), and how each text role gets its font.
//!
//! **Where.** `../Resources/fonts` beside the executable (in the bundle; `bundle-macos.sh` copies
//! them there when they exist), else the checkout's `assets/fonts-trial` (git-ignored: the Clash
//! Display licence does not allow hosting the files in a repository). Each family in its own
//! folder (`quicksand`, `clash-display`), the foundry's static OTF files as they came, unmodified,
//! their licence beside them. Nothing is compiled in: without the folder the app builds and runs
//! on the system font, and the settings show the two typefaces as not installed.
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
//! Font features (switching `kern` off or on) likewise (`Attrs::font_features`). What iced does
//! offer is the shaping: `Shaping::Auto` (today's) shapes ASCII text the basic way (each
//! character's advance from the font's table: no kerning at all), `Shaping::Advanced` runs the
//! full shaper (harfrust), which applies the font's own kerning. So "kerning on" is advanced
//! shaping, and off is today's.

use crate::model::typography::{Face, Weight as Base};
use iced::Font;
use iced::font::{Family as IcedFamily, Weight};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The family names the font files declare (checked when they are loaded).
pub const QUICKSAND: &str = "Quicksand";
pub const CLASH: &str = "Clash Display";

/// The folders inside the fonts folder, and their files.
const QUICKSAND_DIR: &str = "quicksand";
const CLASH_DIR: &str = "clash-display";
const QUICKSAND_FILES: [&str; 5] =
    ["Quicksand-Light.otf", "Quicksand-Regular.otf", "Quicksand-Medium.otf", "Quicksand-SemiBold.otf", "Quicksand-Bold.otf"];
const CLASH_FILES: [&str; 6] = [
    "ClashDisplay-Extralight.otf",
    "ClashDisplay-Light.otf",
    "ClashDisplay-Regular.otf",
    "ClashDisplay-Medium.otf",
    "ClashDisplay-Semibold.otf",
    "ClashDisplay-Bold.otf",
];

/// The weights each family's files hold (the system font's: see [`system_fonts`]).
pub const QUICKSAND_WEIGHTS: [Weight; 5] = [Weight::Light, Weight::Normal, Weight::Medium, Weight::Semibold, Weight::Bold];
pub const CLASH_WEIGHTS: [Weight; 6] = [Weight::ExtraLight, Weight::Light, Weight::Normal, Weight::Medium, Weight::Semibold, Weight::Bold];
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
}

impl Family {
    pub fn weights(self) -> &'static [Weight] {
        match self {
            Family::System => &ALL_WEIGHTS,
            Family::Quicksand => &QUICKSAND_WEIGHTS,
            Family::Clash => &CLASH_WEIGHTS,
        }
    }

    fn iced(self) -> IcedFamily {
        match self {
            Family::System => IcedFamily::SansSerif,
            Family::Quicksand => IcedFamily::Name(QUICKSAND),
            Family::Clash => IcedFamily::Name(CLASH),
        }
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

/// Which trial families are installed (their files found and loaded).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Installed {
    pub quicksand: bool,
    pub clash: bool,
}

impl Installed {
    /// Whether `face` can be drawn.
    pub fn has(&self, face: Face) -> bool {
        match face {
            Face::System => true,
            Face::Quicksand => self.quicksand,
            Face::Clash => self.clash,
            Face::ClashQuicksand => self.quicksand && self.clash,
        }
    }
}

/// The fonts folder: `../Resources/fonts` beside the executable (in the bundle), else the
/// checkout's `assets/fonts-trial`; the first that exists.
pub fn dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let bundled = exe.as_ref().and_then(|e| Some(e.parent()?.parent()?.join("Resources").join("fonts")));
    let checkout = Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("fonts-trial"));
    [bundled, checkout].into_iter().flatten().find(|d| d.is_dir())
}

/// The installed families, the fonts loaded the first time it is asked (once a run).
pub fn installed() -> Installed {
    static INSTALLED: OnceLock<Installed> = OnceLock::new();
    *INSTALLED.get_or_init(|| {
        let t = std::time::Instant::now();
        let i = dir().map(|d| load_from(&d)).unwrap_or_default();
        system_fonts();
        if i.quicksand || i.clash {
            crate::applog::line(&format!("fonts: quicksand {}, clash display {}, in {} ms", i.quicksand, i.clash, t.elapsed().as_millis()));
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
    let quicksand = read_family(&dir.join(QUICKSAND_DIR), &QUICKSAND_FILES);
    let clash = read_family(&dir.join(CLASH_DIR), &CLASH_FILES);
    let Ok(mut fs) = iced::advanced::graphics::text::font_system().write() else {
        return Installed::default();
    };
    for bytes in quicksand.into_iter().chain(clash).flatten() {
        fs.load_font(std::borrow::Cow::Owned(bytes));
    }
    let db = fs.raw().db();
    let has = |name: &str| db.faces().any(|f| f.families.iter().any(|(n, _)| n == name));
    Installed { quicksand: has(QUICKSAND), clash: has(CLASH) }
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
        for f in [Family::System, Family::Quicksand, Family::Clash] {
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
        assert!(!Installed { quicksand: true, clash: false }.has(Face::ClashQuicksand));
    }

    /// With the trial fonts present (a checkout that has them): their families and weights are
    /// what the role table assumes. Skipped quietly without them (as in CI).
    #[test]
    fn the_trial_files_hold_the_weights_assumed() {
        let i = installed();
        if i.quicksand {
            assert_eq!(loaded_weights(QUICKSAND), QUICKSAND_WEIGHTS.map(|w| index(w) as u16 * 100 + 100).to_vec());
        }
        if i.clash {
            assert_eq!(loaded_weights(CLASH), CLASH_WEIGHTS.map(|w| index(w) as u16 * 100 + 100).to_vec());
        }
    }
}
