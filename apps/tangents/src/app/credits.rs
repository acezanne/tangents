//! The credits: who made tangents, where it comes from, and everything third-party it carries.
//!
//! Opened from the settings' "help & credits" tab (its "credits" button), it is a dialog over
//! the window in the app's dialog style (a scrim, a panel 48 points in from the window's edges,
//! scrolling where the window is short); escape, its close button or a press on the scrim
//! closes it. One quiet column: the wordmark small at the top, the names as its centre, the
//! lineage as a hand-wrapped paragraph, the licence, then the bundled material as a two-column
//! list (name, then author · licence) and, folded, the open source crates the app is built
//! from, grouped by licence.
//!
//! **Links** open in the system's browser (see `reveal`); nothing is fetched by the app. In tests
//! and the look-only instance they are only remembered.
//!
//! **The crates** are a checked-in generated list (`credits/crates.tsv`): every crate the
//! `tangents` package links or builds with (normal and build dependencies, every platform),
//! less the workspace's own. A test regenerates it with `cargo tree` and fails when the file is
//! stale (`TANGENTS_WRITE_CRATES=1` rewrites it); another fails when a crate's licence is not
//! one tangents may ship under the GPL (the tests' allow-list).

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::ui::icons::Icon;
use crate::ui::menu::caption;
use crate::ui::theme::{self, CAPTION, TEXT_MD, TEXT_SM};
use crate::ui::wordmark::{Bend, Wordmark};
use iced::widget::{Column, button, canvas, column, container, mouse_area, row, space, text, tooltip};
use iced::{Alignment, Element, Length, Padding};

/// The panel's widest, and the bundled list's name column.
const W: f32 = 560.0;
const NAME_W: f32 = 210.0;
/// The small logo's size.
const LOGO: (f32, f32) = (150.0, 50.0);

/// A line of the credits' head: words, or words that open an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Text(&'static str),
    Link(&'static str, &'static str),
}

impl Line {
    pub fn words(&self) -> &'static str {
        match self {
            Line::Text(w) | Line::Link(w, _) => w,
        }
    }
}

/// Where the source code is.
pub const SOURCE_URL: &str = "https://github.com/acezanne/tangents";
/// What tangents is based on.
pub const SOUNDCRAFT_URL: &str = "https://github.com/storytold/soundcraft";
/// The licence's text.
pub const LICENCE_URL: &str = "https://www.gnu.org/licenses/gpl-3.0.html";

/// The names, in order: the credits' centre.
pub const NAMES: [Line; 4] = [
    Line::Text("created and/or directed by andré cezanne"),
    Line::Text("engineered by claude fable 5.2 and opus 5.5"),
    Line::Link("source code available on github", SOURCE_URL),
    Line::Link("based on soundcraft", SOUNDCRAFT_URL),
];

/// The lineage, wrapped by hand (one sentence).
pub const LINEAGE: [&str; 3] = [
    "in the lineage of cakewalk 2.0, sonic foundry acid,",
    "cool edit pro, cubase vst 3.5, ableton live,",
    "soundrop, thumbjam, garageband for ipad and strudel",
];

/// The licence line.
pub const LICENCE: Line = Line::Link("gnu general public license, version 3 or later", LICENCE_URL);

/// One third-party thing the app ships: what it is, what in tangents uses it, who made it,
/// its licence, where it comes from, and (for files shipped beside the app) its folder under
/// `apps/tangents/assets`.
#[derive(Clone, Copy, Debug)]
pub struct Bundled {
    pub name: &'static str,
    pub used_by: &'static str,
    pub author: &'static str,
    pub licence: &'static str,
    pub link: Option<&'static str>,
    pub dir: Option<&'static str>,
}

/// Folders that may be missing (kept out of git: large; installed beside the app when they are
/// there). Their credit shows only where they are.
pub const OPTIONAL_DIRS: [&str; 2] = ["samples/piano-hd", "library"];

/// Whether `dir` (under the assets) is there: in the bundle's resources, or in the checkout.
pub fn present(dir: &str) -> bool {
    let exe = std::env::current_exe().ok();
    let bundled = exe.as_ref().and_then(|e| Some(e.parent()?.parent()?.join("Resources").join(dir)));
    let checkout = Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(dir));
    [bundled, checkout].into_iter().flatten().any(|d| d.is_dir())
}

/// Everything third-party the app ships, read from each item's own licence file or README (see
/// `ATTRIBUTION.md`, "tangents").
pub const BUNDLED: [Bundled; 12] = [
    Bundled {
        name: "upright piano kw",
        used_by: "tg-piano",
        author: "gonzalo and roberto, freepats project",
        licence: "cc0 1.0",
        link: Some("http://freepats.zenvoid.org/Piano/acoustic-grand-piano.html#UprightKW"),
        dir: Some("samples/piano"),
    },
    Bundled {
        name: "upright piano kw, high resolution",
        used_by: "tg-piano (hd)",
        author: "gonzalo and roberto, freepats project",
        licence: "cc0 1.0",
        link: Some("http://freepats.zenvoid.org/Piano/acoustic-grand-piano.html#UprightKW"),
        dir: Some("samples/piano-hd"),
    },
    Bundled {
        name: "generaluser gs 2.0.3",
        used_by: "tg-mid",
        author: "s. christian collins",
        licence: "generaluser gs license v2.0",
        link: Some("https://www.schristiancollins.com"),
        dir: Some("samples/gm"),
    },
    Bundled {
        name: "dub siren",
        used_by: "tg-chop",
        author: "zoltan87, freesound",
        licence: "cc0 1.0",
        link: Some("https://freesound.org/people/zoltan87/sounds/187768/"),
        dir: Some("samples/chop"),
    },
    Bundled {
        name: "airhorn",
        used_by: "tg-chop",
        author: "jacksonacademyashmore, freesound",
        licence: "cc0 1.0",
        link: Some("https://freesound.org/people/jacksonacademyashmore/sounds/414208/"),
        dir: Some("samples/chop"),
    },
    Bundled {
        name: "midi guide device data",
        used_by: "midi out devices",
        author: "pencil research and contributors",
        licence: "cc by-sa 4.0",
        link: Some(crate::device_data::CREDIT_URL),
        dir: Some("devices/midi-guide"),
    },
    Bundled {
        name: "mutopia project midi files",
        used_by: "the piano room's library (bach, beethoven's piano sonatas)",
        author: "the mutopia project's maintainers, each piece's own",
        licence: "public domain, cc by 3.0, cc by-sa 2.5 · 3.0 · 4.0",
        link: Some("https://www.mutopiaproject.org"),
        dir: Some("library"),
    },
    Bundled {
        name: "pdmx scores (midi)",
        used_by: "the piano room's library (bach)",
        author: "musescore users, via pdmx: long, novack, berg-kirkpatrick, mcauley",
        licence: "cc0 1.0, public domain mark; the dataset cc by 4.0",
        link: Some("https://zenodo.org/records/15571083"),
        dir: Some("library"),
    },
    Bundled {
        name: "mcksamplepacks drum one-shots",
        used_by: "tg-808, tg-909, tg-707, tg-606",
        author: "mckaudio",
        licence: "cc0 1.0",
        link: Some("https://github.com/MckAudio/MckSamplePacks"),
        dir: None,
    },
    Bundled {
        name: "gogodze phu vol ii",
        used_by: "tg-live",
        author: "karoryfer samples",
        licence: "cc0 1.0",
        link: Some("https://github.com/sfzinstruments/karoryfer.gogodze-phu-vol-ii"),
        dir: None,
    },
    Bundled {
        name: "virtuosity drums",
        used_by: "tg-live",
        author: "versilian studios and karoryfer samples, played by austin mcmahon",
        licence: "cc0 1.0",
        link: Some("https://github.com/sfzinstruments/virtuosity_drums"),
        dir: None,
    },
    Bundled {
        name: "iced icon font",
        used_by: "the interface's toolkit",
        author: "the iced authors, made with fontello",
        licence: "inside iced_graphics, mit",
        link: Some("https://github.com/iced-rs/iced"),
        dir: None,
    },
];

/// What the bundled list says under itself.
pub const BUNDLED_NOTE: &str = "text is set in the system's own font; the logo, icons and the drum synth are drawn or made in code.";

/// The generated list of crates (see the module text).
pub const CRATES: &str = include_str!("credits/crates.tsv");

/// One crate of [`CRATES`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crate {
    pub name: String,
    pub version: String,
    pub licence: String,
    pub repository: String,
}

/// The crates of `tsv` (comment lines start with `#`).
pub fn crates(tsv: &str) -> Vec<Crate> {
    tsv.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut f = l.split('\t').map(str::to_string);
            let mut next = || f.next().unwrap_or_default();
            Crate { name: next(), version: next(), licence: next(), repository: next() }
        })
        .collect()
}

/// A licence expression as one group's name: `/` read as "or", simple alternatives sorted, in
/// lowercase ("MIT/Apache-2.0" and "Apache-2.0 OR MIT" are one group).
pub fn group_name(licence: &str) -> String {
    let e = licence.replace('/', " OR ");
    let words: Vec<&str> = e.split_whitespace().collect();
    let plain = !e.contains(['(', ')']) && !words.iter().any(|w| *w == "AND" || *w == "WITH");
    if !plain {
        return words.join(" ").to_lowercase();
    }
    let mut alts: Vec<&str> = words.into_iter().filter(|w| *w != "OR").collect();
    alts.sort_unstable();
    alts.dedup();
    alts.join(" or ").to_lowercase()
}

/// The crates grouped by licence, the largest group first: (group, its crates as "name version").
pub fn by_licence(list: &[Crate]) -> Vec<(String, Vec<String>)> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for c in list {
        let g = group_name(&c.licence);
        let entry = format!("{} {}", c.name, c.version);
        match groups.iter_mut().find(|(n, _)| *n == g) {
            Some((_, v)) => v.push(entry),
            None => groups.push((g, vec![entry])),
        }
    }
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    groups
}

#[derive(Debug, Clone)]
pub enum CreditsMsg {
    Open,
    Close,
    /// An address to open in the browser.
    Link(&'static str),
    /// The crates' list: unfold or fold.
    Crates,
    /// The library's full list of files and attributions (its `LICENSES.md`), in the system's
    /// viewer.
    LibraryList,
}

#[derive(Debug, Default)]
pub struct CreditsState {
    pub open: bool,
    /// The crates' list unfolded.
    pub crates: bool,
    pub opener: super::reveal::Opener,
}

impl Tangents {
    pub(super) fn credits_msg(&mut self, m: CreditsMsg) {
        match m {
            CreditsMsg::Open => {
                // The settings make way.
                self.view.popup = None;
                self.credits.open = true;
            }
            CreditsMsg::Close => {
                self.credits.open = false;
                self.credits.crates = false;
            }
            CreditsMsg::Link(url) => {
                let r = self.credits.opener.open(url);
                self.report(r);
            }
            CreditsMsg::Crates => self.credits.crates = !self.credits.crates,
            CreditsMsg::LibraryList => {
                let Some(d) = crate::library::dir() else { return };
                let path = d.join(crate::library::LICENSES);
                let r = self.credits.opener.open(&path.to_string_lossy());
                self.report(r);
            }
        }
    }

    /// The credits dialog, while open.
    pub(super) fn credits_dialog(&self) -> Option<Element<'_, Message>> {
        if !self.credits.open {
            return None;
        }
        let k = |m: CreditsMsg| Message::Credits(m);
        let close = crate::ui::menu::icon_button(Icon::Reset, 11.0, Some(k(CreditsMsg::Close)), false);
        let close =
            tooltip(close, container(text("close  esc").type_size(CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Bottom).gap(4);
        let top = row![space().width(Length::Fill), close];
        let body = theme::scroll(container(self.credits_body()).padding(Padding { right: theme::SCROLL_GUTTER, ..Padding::ZERO }))
            .height(Length::Shrink);
        let panel = container(column![top, body].spacing(0)).padding(theme::PANEL_PAD).width(Length::Fill).max_width(W).style(theme::popover);
        let scrim =
            mouse_area(container(space()).width(Length::Fill).height(Length::Fill).style(|_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(theme::scrim())),
                ..container::Style::default()
            }))
            .on_press(k(CreditsMsg::Close));
        Some(iced::widget::stack![scrim, container(panel).center(Length::Fill).padding(48)].into())
    }

    fn credits_body(&self) -> Element<'_, Message> {
        let logo: Element<'_, crate::ui::wordmark::MarkInput> =
            canvas(Wordmark { bend: &REST, phase: self.gallery.mark.phase, handles: false, weight: 0.55, glow: None, window: iced::Size::ZERO, seen: None, away: false }).width(LOGO.0).height(LOGO.1).into();
        let logo = logo.map(|_| Message::Credits(CreditsMsg::Close));
        let mut names = Column::new().spacing(6).align_x(Alignment::Center);
        for (i, l) in NAMES.iter().enumerate() {
            // The two names brightest; the two addresses under them, quieter.
            names = names.push(if i < 2 { text(l.words()).type_size(TEXT_MD).color(theme::text()).into() } else { link(*l) });
        }
        let lineage =
            LINEAGE.iter().fold(Column::new().spacing(3).align_x(Alignment::Center), |c, l| c.push(text(*l).type_size(TEXT_SM).color(theme::text_dim())));
        let licence =
            column![link(LICENCE), caption("its text, the notices and the attributions ship with the app")].spacing(2).align_x(Alignment::Center);
        let head =
            column![container(logo).center_x(Length::Fill), space().height(10), names, space().height(16), lineage, space().height(16), licence,]
                .align_x(Alignment::Center)
                .width(Length::Fill);
        column![head, space().height(26), rule(), bundled_list(), rule(), self.crates_section()].spacing(14).width(Length::Fill).into()
    }

    /// "N open source crates", folded; unfolded, grouped by licence.
    fn crates_section(&self) -> Element<'_, Message> {
        let list = crates(CRATES);
        let on = self.credits.crates;
        let chevron = crate::ui::icons::icon(if on { Icon::ChevronDown } else { Icon::ChevronRight }, 11.0, theme::text_faint());
        let head = button(row![chevron, text(format!("{} open source crates", list.len())).type_size(TEXT_SM)].spacing(6).align_y(Alignment::Center))
            .padding([3, 6])
            .style(theme::menu_item(false))
            .on_press(Message::Credits(CreditsMsg::Crates));
        let mut col = column![head, caption("the libraries tangents is built from, beside its own and soundcraft's crates")].spacing(4);
        if on {
            for (group, names) in by_licence(&list) {
                col = col.push(space().height(6));
                col = col.push(text(format!("{group} · {}", names.len())).type_size(CAPTION).color(theme::text_dim()));
                col = col.push(text(names.join(", ")).type_size(CAPTION).color(theme::text_faint()));
            }
        }
        super::panel::unfolding("credits.crates", on, col)
    }
}

/// The logo's line at rest.
static REST: Bend = [(0.0, 0.0); crate::ui::wordmark::HANDLES.len()];

/// A line that opens its address, the address faint beside it.
fn link<'a>(l: Line) -> Element<'a, Message> {
    let Line::Link(words, url) = l else { return text(l.words()).type_size(TEXT_SM).into() };
    let shown = url.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.").trim_end_matches('/');
    let line =
        row![text(words).type_size(TEXT_SM), text(shown.to_lowercase()).type_size(CAPTION).color(theme::text_faint())].spacing(8).align_y(Alignment::Center);
    button(line).padding([2, 8]).style(theme::menu_item(false)).on_press(Message::Credits(CreditsMsg::Link(url))).into()
}

fn rule<'a>() -> Element<'a, Message> {
    container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line())).into()
}

/// The bundled material: name (and what uses it) on the left, author · licence on the right; a
/// row opens its source.
fn bundled_list<'a>() -> Element<'a, Message> {
    let mut list = column![caption("bundled material")].spacing(2);
    for b in BUNDLED.iter().filter(|b| b.dir.is_none_or(|d| !OPTIONAL_DIRS.contains(&d) || present(d))) {
        let left = column![
            text(b.name).type_size(TEXT_SM),
            text(format!("{} · {}", b.used_by, if b.dir.is_some() { "beside the app" } else { "compiled in" }))
                .type_size(CAPTION)
                .color(theme::text_faint())
        ]
        .spacing(1)
        .width(NAME_W);
        let right = text(format!("{} · {}", b.author, b.licence)).type_size(CAPTION).color(theme::text_dim()).width(Length::Fill);
        let line = row![left, right].spacing(12).align_y(Alignment::Start);
        let open = b.link.map(|u| Message::Credits(CreditsMsg::Link(u)));
        list = list.push(button(line).padding([4, 8]).width(Length::Fill).style(theme::menu_item(false)).on_press_maybe(open));
    }
    // The library's files are many: each one's terms and credit in its own list.
    let full = crate::library::dir().is_some().then(|| Message::Credits(CreditsMsg::LibraryList));
    let words = text("every file, its licence and its credit · opens licenses.md").type_size(CAPTION).color(theme::text_faint());
    let more = row![text("the library's full list").type_size(TEXT_SM), words].spacing(12).align_y(Alignment::Center);
    list = list.push(button(more).padding([4, 8]).width(Length::Fill).style(theme::menu_item(false)).on_press_maybe(full));
    list = list.push(container(caption(BUNDLED_NOTE)).padding([4, 8]));
    list.into()
}

#[cfg(test)]
mod tests;
