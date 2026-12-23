use super::*;
use iced::keyboard::{self, Key, Location, Modifiers, key};
use std::path::{Path, PathBuf};

fn escape() -> Message {
    Message::Key(keyboard::Event::KeyPressed {
        key: Key::Named(key::Named::Escape),
        modified_key: Key::Named(key::Named::Escape),
        physical_key: key::Physical::Code(key::Code::Escape),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    })
}

/// Licences a crate may carry for tangents to ship it under the GPL, version 3 or later (SPDX
/// ids; an "or" needs one of them allowed, an "and" all).
const ALLOWED: [&str; 21] = [
    "MIT",
    "MIT-0",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "0BSD",
    "Unlicense",
    "CC0-1.0",
    "BSL-1.0",
    "MPL-2.0",
    "Unicode-3.0",
    "Unicode-DFS-2016",
    "CDLA-Permissive-2.0",
    "LGPL-2.1-or-later",
    "LGPL-3.0-or-later",
    "LGPL-3.0",
    "GPL-3.0-or-later",
    "GPL-3.0-only",
];

/// Whether `licence` (an SPDX expression, `/` read as "or") leaves a way to ship under
/// [`ALLOWED`] licences. An expression that does not read is not allowed.
fn allowed(licence: &str) -> bool {
    let spaced = licence.replace('/', " OR ").replace('(', " ( ").replace(')', " ) ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut at = 0;
    any_of(&tokens, &mut at) == Some(true) && at == tokens.len()
}

/// `a OR b OR ...` (None: it does not read).
fn any_of(t: &[&str], at: &mut usize) -> Option<bool> {
    let mut ok = all_of(t, at)?;
    while t.get(*at) == Some(&"OR") {
        *at += 1;
        ok |= all_of(t, at)?;
    }
    Some(ok)
}

/// `a AND b AND ...`.
fn all_of(t: &[&str], at: &mut usize) -> Option<bool> {
    let mut ok = one(t, at)?;
    while t.get(*at) == Some(&"AND") {
        *at += 1;
        ok &= one(t, at)?;
    }
    Some(ok)
}

/// `( ... )`, `id` or `id WITH exception`.
fn one(t: &[&str], at: &mut usize) -> Option<bool> {
    let id = *t.get(*at)?;
    *at += 1;
    if id == "(" {
        let ok = any_of(t, at)?;
        (t.get(*at) == Some(&")")).then(|| *at += 1)?;
        return Some(ok);
    }
    if matches!(id, "OR" | "AND" | "WITH" | ")") {
        return None;
    }
    if t.get(*at) == Some(&"WITH") {
        let ex = *t.get(*at + 1)?;
        *at += 2;
        return Some(ALLOWED.contains(&format!("{id} WITH {ex}").as_str()));
    }
    Some(ALLOWED.contains(&id))
}

#[test]
fn the_credits_say_what_the_owner_wrote_in_order() {
    let head: Vec<&str> = NAMES.iter().map(Line::words).collect();
    assert_eq!(
        head,
        [
            "created and/or directed by andré cezanne",
            "engineered by claude fable 5.2 and opus 5.5",
            "source code available on github",
            "based on soundcraft",
        ]
    );
    assert_eq!(
        LINEAGE.join(" "),
        "in the lineage of cakewalk 2.0, sonic foundry acid, cool edit pro, cubase vst 3.5, ableton live, soundrop, thumbjam, garageband for ipad and strudel"
    );
    assert_eq!(LICENCE.words(), "gnu general public license, version 3 or later");
    // Lowercase throughout (the addresses aside).
    for w in head.iter().chain(LINEAGE.iter()).chain([LICENCE.words(), BUNDLED_NOTE].iter()) {
        assert_eq!(*w, w.to_lowercase());
    }
    for b in &BUNDLED {
        for w in [b.name, b.used_by, b.author, b.licence] {
            assert_eq!(w, w.to_lowercase(), "{w}");
        }
    }
}

#[test]
fn the_links_are_the_exact_addresses() {
    assert_eq!(NAMES[2], Line::Link("source code available on github", "https://github.com/acezanne/tangents"));
    assert_eq!(NAMES[3], Line::Link("based on soundcraft", "https://github.com/storytold/soundcraft"));
    assert!(matches!(NAMES[0], Line::Text(_)) && matches!(NAMES[1], Line::Text(_)));
    assert_eq!(LICENCE, Line::Link("gnu general public license, version 3 or later", "https://www.gnu.org/licenses/gpl-3.0.html"));
}

#[test]
fn settings_open_the_credits_escape_closes_them_and_links_open_in_the_browser() {
    let mut a = Tangents::boot(None);
    let _ = a.update(Message::Toggle(crate::state::Popup::Settings));
    let _ = a.update(Message::Credits(CreditsMsg::Open));
    assert!(a.credits.open && a.view.popup.is_none(), "the settings make way");
    assert!(a.credits_dialog().is_some());
    let _ = a.update(Message::Credits(CreditsMsg::Link(SOURCE_URL)));
    let _ = a.update(Message::Credits(CreditsMsg::Link(SOUNDCRAFT_URL)));
    assert_eq!(a.credits.opener.shown(), [PathBuf::from(SOURCE_URL), PathBuf::from(SOUNDCRAFT_URL)], "nothing launched in tests");
    let _ = a.update(Message::Credits(CreditsMsg::Crates));
    assert!(a.credits.crates);
    let _ = a.update(escape());
    assert!(!a.credits.open && !a.credits.crates, "escape closes");
    assert!(a.credits_dialog().is_none());
}

/// The folders under `assets/samples` and `assets/devices`.
fn asset_dirs() -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let mut out = Vec::new();
    for top in ["samples", "devices"] {
        for e in std::fs::read_dir(root.join(top)).unwrap().flatten() {
            if e.path().is_dir() {
                out.push(format!("{top}/{}", e.file_name().to_string_lossy()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn every_bundled_asset_folder_has_a_credit_and_every_credit_its_folder() {
    let dirs = asset_dirs();
    assert!(dirs.len() >= 4, "{dirs:?}");
    for d in &dirs {
        assert!(BUNDLED.iter().any(|b| b.dir == Some(d.as_str())), "assets/{d} ships with the app but has no entry in the credits");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    for b in &BUNDLED {
        if let Some(d) = b.dir.filter(|d| !super::OPTIONAL_DIRS.contains(d)) {
            assert!(root.join(d).is_dir(), "{} names assets/{d}, which is not there", b.name);
        }
    }
}

#[test]
fn licence_expressions_are_read_as_spdx() {
    for ok in [
        "MIT",
        "MIT OR Apache-2.0",
        "MIT/Apache-2.0",
        "Apache-2.0 OR GPL-2.0-only",
        "(MIT OR Apache-2.0) AND Unicode-3.0",
        "Apache-2.0 WITH LLVM-exception OR MIT",
    ] {
        assert!(allowed(ok), "{ok}");
    }
    for no in ["GPL-2.0-only", "MIT AND GPL-2.0-only", "", "MIT OR", "Proprietary", "(MIT", "Apache-2.0 WITH Other-exception"] {
        assert!(!allowed(no), "{no}");
    }
    assert_eq!(group_name("MIT/Apache-2.0"), group_name("Apache-2.0 OR MIT"));
    assert_eq!(group_name("Apache-2.0 OR MIT"), "apache-2.0 or mit");
}

#[test]
fn every_crate_carries_a_licence_tangents_may_ship_under_the_gpl() {
    let list = crates(CRATES);
    assert!(list.len() > 100, "the list is there: {}", list.len());
    let bad: Vec<String> = list.iter().filter(|c| !allowed(&c.licence)).map(|c| format!("{} {} ({})", c.name, c.version, c.licence)).collect();
    assert!(bad.is_empty(), "crates whose licence is not on the allow-list: {bad:?}");
    let grouped: usize = by_licence(&list).iter().map(|g| g.1.len()).sum();
    assert_eq!(grouped, list.len(), "every crate in one group");
}

/// The crate list as `cargo tree` gives it now (see the module text).
fn generated() -> String {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = std::process::Command::new(cargo)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["tree", "--offline", "-p", "tangents", "--target", "all", "-e", "normal,build", "--prefix", "none", "-f", "{p}\t{l}\t{r}"])
        .output()
        .expect("cargo tree runs");
    assert!(out.status.success(), "cargo tree: {}", String::from_utf8_lossy(&out.stderr));
    let mut rows: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            // A crate met again is marked, not listed again.
            let mut f = l.strip_suffix(" (*)").unwrap_or(l).split('\t');
            let (p, lic, repo) = (f.next()?, f.next().unwrap_or(""), f.next().unwrap_or(""));
            let mut words = p.split_whitespace();
            let (name, version) = (words.next()?, words.next()?.trim_start_matches('v'));
            let rest: Vec<&str> = words.collect();
            // The workspace's own crates (a path source) are tangents and soundcraft themselves.
            let local = rest.iter().any(|w| w.starts_with("(/") || w.get(2..3) == Some(":") && w.starts_with('('));
            (!local).then(|| format!("{name}\t{version}\t{lic}\t{}", repo.trim_end_matches('/')))
        })
        .collect();
    rows.sort();
    rows.dedup();
    let mut s = String::from(
        "# The crates the tangents package links or builds with (normal and build dependencies, every\n\
         # platform), less the workspace's own: name, version, licence, repository. Generated by\n\
         # app::credits::tests; rewrite with\n\
         # TANGENTS_WRITE_CRATES=1 cargo test --release --offline -p tangents the_crate_list_is_current\n",
    );
    for r in rows {
        s.push_str(&r);
        s.push('\n');
    }
    s
}

#[test]
fn the_crate_list_is_current() {
    let now = generated();
    if std::env::var_os("TANGENTS_WRITE_CRATES").is_some() {
        std::fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/app/credits/crates.tsv"), &now).unwrap();
        return;
    }
    if now != CRATES {
        let (was, is) = (crates(CRATES), crates(&now));
        let gone: Vec<String> = was.iter().filter(|c| !is.contains(c)).map(|c| format!("{} {}", c.name, c.version)).collect();
        let new: Vec<String> = is.iter().filter(|c| !was.contains(c)).map(|c| format!("{} {}", c.name, c.version)).collect();
        panic!("src/app/credits/crates.tsv is stale (gone: {gone:?}, new: {new:?}); rewrite it with TANGENTS_WRITE_CRATES=1");
    }
}
