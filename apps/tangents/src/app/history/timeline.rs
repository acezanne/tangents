//! The history timeline's rows, read from the tree (see `history`): the current line, newest at
//! the top, and the forks leaving it.
//!
//! The current line runs from the first step kept to the end of what redo would bring back
//! (following the line used last at every fork). Steps after the current one (redo-able) are
//! `later`. A fork (steps made after going back to an earlier step and editing: a "shadow
//! version") is one row, just above the step it left from: its newest step's label and time and
//! how many steps it has; choosing it makes that line the current one.
//!
//! Tidy rule for many small forks: at one step, forks of a single step (an undo, then one other
//! edit) show only the newest as a row; the others are counted on it (`folded`), and stay on disk.
//! A trim that keeps days or steps lets them age out; longer forks always keep their newest step.

//!
//! Mute and solo noise: a run of mute and solo steps one after another (nothing else between, no
//! fork leaving it, not across the current step) is one row, "mute · 5 toggles", going to the
//! run's last step; a run that ends where it began (its last state is the state before it: the
//! same objects, see `history`) shows no row at all, unless the project is at its end. The steps
//! stay on disk as they are (old histories and new alike): undo and redo still walk them one by
//! one; on the timeline the row below a run is the state before it.
//!
//! Mixdowns (the project's artifacts, see `model::artifacts`) are markers among the steps, not
//! steps: each just above the step the project was on when it was made (the newest on top);
//! one whose step is not on the timeline (trimmed, or on another line) by its time. A press on
//! one shows its file; the handle never stops on one.

use crate::history::{Step, Tree};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A step of the current line.
    Line,
    /// A fork from the line step below it: `steps` long, ending at the row's step.
    Fork { steps: usize },
    /// A mixdown made there (its artifact's id is the row's), its file gone or not.
    Artifact { missing: bool },
}

/// What kind of edit a step was (from its label), for the timeline's faint icons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    /// Notes, hits, shapes drawn or moved.
    Draw,
    /// A parameter, knob, pad or automation.
    Param,
    /// Mute, solo, volume, pan, sends.
    Mix,
    /// Tracks and bars, tempo, key: the arrangement's frame.
    Structure,
    /// Instruments, kits, effects.
    Sound,
    /// Recorded, imported or extracted.
    Record,
    /// Made by the command line (an agent).
    Agent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The step it goes to (a fork's: its newest step; a run of toggles: its last).
    pub id: String,
    pub label: String,
    /// UTC, RFC 3339 (see `history::now_utc`).
    pub time: String,
    pub kind: Kind,
    /// After the current step: redo brings it back.
    pub later: bool,
    /// The current step.
    pub here: bool,
    /// Where the project was opened or a version started (shown quietly).
    pub quiet: bool,
    /// One-step forks at the same step counted on this one (see the tidy rule).
    pub folded: usize,
    /// The tracks it changed (a run of toggles: all of theirs), as the history recorded them.
    pub tracks: Vec<u64>,
    /// The drum row it changed, when one alone ("bd"; newer steps only).
    pub row: Option<String>,
    pub category: Option<Category>,
    /// A change to the project as a whole (tempo, key, bars...): shown in the accent colour.
    pub general: bool,
    /// Mute and solo steps folded into this row (0: a single step).
    pub toggles: usize,
    /// A mixdown's length and part, or "file missing" (empty for steps).
    pub detail: String,
}

impl Row {
    pub fn is_fork(&self) -> bool {
        matches!(self.kind, Kind::Fork { .. })
    }

    /// A step of the current line (not a fork, not a mixdown).
    pub fn is_line(&self) -> bool {
        self.kind == Kind::Line
    }

    pub fn is_artifact(&self) -> bool {
        matches!(self.kind, Kind::Artifact { .. })
    }

    /// A mixdown's row: `id`, its file's name, made at `time` (RFC 3339) with `detail`.
    pub fn artifact(id: &str, name: &str, time: String, detail: String, missing: bool) -> Row {
        Row {
            id: id.to_string(),
            label: name.to_string(),
            time,
            kind: Kind::Artifact { missing },
            later: false,
            here: false,
            quiet: false,
            folded: 0,
            tracks: Vec::new(),
            row: None,
            category: None,
            general: false,
            toggles: 0,
            detail,
        }
    }
}

/// `rows` (newest first) with the mixdowns' rows in their places: each `(row, step)` just above
/// its step's line row, else above the newest line row no newer than it, else last (see the
/// module notes). `arts` oldest first.
pub fn with_artifacts(mut rows: Vec<Row>, arts: Vec<(Row, Option<String>)>) -> Vec<Row> {
    for (a, step) in arts {
        let at = step
            .as_deref()
            .and_then(|s| rows.iter().position(|r| r.is_line() && r.id == s))
            .or_else(|| rows.iter().position(|r| r.is_line() && r.time.as_str() <= a.time.as_str()))
            .unwrap_or(rows.len());
        rows.insert(at, a);
    }
    rows
}

/// Labels of steps that are not edits: where the project was opened, a version began.
fn quiet(label: &str) -> bool {
    label == "opened" || label == "history starts" || label.starts_with("version of ")
}

/// A label without the command line's "agent: " and with words apart ("fx add").
fn plain(label: &str) -> String {
    label.strip_prefix("agent: ").unwrap_or(label).replace('-', " ")
}

/// A mute or solo step.
fn toggle(label: &str) -> Option<&'static str> {
    match plain(label).as_str() {
        "mute" => Some("mute"),
        "solo" => Some("solo"),
        _ => None,
    }
}

/// Labels (their first words) of changes to the project as a whole.
const GENERAL: [&str; 15] = [
    "tempo",
    "bpm",
    "key",
    "bars",
    "bar",
    "double",
    "halve",
    "meter",
    "metre",
    "shuffle",
    "swing",
    "grid",
    "part window",
    "fit arrangement",
    "duplicate bar",
];

/// What kind of edit a label names, from its first words (none: not known).
pub fn category(label: &str) -> Option<Category> {
    use Category::{Draw, Mix, Param, Record, Sound, Structure};
    if label.starts_with("agent: ") {
        return Some(Category::Agent);
    }
    const TABLE: [(&str, Category); 58] = [
        ("automation take", Record),
        ("automation", Param),
        ("instrument add", Structure),
        ("instrument remove", Structure),
        ("drums add", Structure),
        ("drums remove", Structure),
        ("audio add", Structure),
        ("audio remove", Structure),
        ("lane add", Structure),
        ("lane delete", Structure),
        ("add roll", Structure),
        ("duplicate bar", Structure),
        ("part window", Structure),
        ("fit arrangement", Structure),
        ("tempo", Structure),
        ("bpm", Structure),
        ("key", Structure),
        ("bars", Structure),
        ("double", Structure),
        ("halve", Structure),
        ("shuffle", Structure),
        ("mute", Mix),
        ("solo", Mix),
        ("volume", Mix),
        ("vol", Mix),
        ("pan", Mix),
        ("sends", Mix),
        ("send", Mix),
        ("aux", Mix),
        ("monitor", Mix),
        ("param", Param),
        ("knob", Param),
        ("pad", Param),
        ("lane", Param),
        ("variation", Param),
        ("velocity", Param),
        ("tune", Param),
        ("keep pitch", Param),
        ("fx", Sound),
        ("instrument", Sound),
        ("kit", Sound),
        ("drive", Sound),
        ("eq", Sound),
        ("space", Sound),
        ("brick", Sound),
        ("stretch", Sound),
        ("sample", Sound),
        ("record", Record),
        ("extract", Record),
        ("midi import", Record),
        ("bring", Record),
        ("dub", Record),
        ("take", Record),
        ("render", Record),
        ("bounce", Record),
        ("audio", Record),
        ("drums", Draw),
        ("draw", Draw),
    ];
    let l = plain(label);
    let words = |p: &str| l == p || l.starts_with(&format!("{p} "));
    if let Some((_, c)) = TABLE.iter().find(|(p, _)| words(p)) {
        return Some(*c);
    }
    const DRAW: [&str; 17] = [
        "shape",
        "anchor",
        "move",
        "nudge",
        "delete",
        "duplicate",
        "transform",
        "smooth",
        "simplify",
        "variance",
        "notes",
        "note",
        "hit",
        "hits",
        "paste",
        "cut",
        "mirror",
    ];
    let first = l.split(' ').next().unwrap_or("");
    let last = l.rsplit(' ').next().unwrap_or("");
    (DRAW.contains(&first) || DRAW.contains(&last)).then_some(Draw)
}

/// Whether a label names a change to the project as a whole.
pub fn general(label: &str) -> bool {
    let l = plain(label);
    GENERAL.iter().any(|p| l == *p || l.starts_with(&format!("{p} ")))
}

fn row_of(s: &Step, kind: Kind, later: bool, head: &str) -> Row {
    Row {
        id: s.id.clone(),
        label: s.label.clone(),
        time: s.time.clone(),
        kind,
        later,
        here: s.id == head,
        quiet: quiet(&s.label),
        folded: 0,
        tracks: s.tracks.clone(),
        row: s.row.clone(),
        category: category(&s.label),
        general: general(&s.label),
        toggles: 0,
        detail: String::new(),
    }
}

/// The same state (the same objects; never for a step not yet written).
fn same_state(a: &Step, b: &Step) -> bool {
    a.written() && b.written() && a.session == b.session && a.tangents == b.tangents
}

/// The timeline's rows, newest first (top to bottom), runs of mute and solo folded.
pub fn rows(t: &Tree) -> Vec<Row> {
    rows_with(t, true)
}

/// [`rows`], with runs of mute and solo steps folded or not (one row a step).
pub fn rows_with(t: &Tree, fold: bool) -> Vec<Row> {
    let Some(head) = t.head() else { return Vec::new() };
    let before = t.line();
    let after = t.redo_line();
    let line: Vec<&Step> = before.iter().chain(after.iter()).copied().collect();
    // Each line step's forks (its other children's lines), as rows.
    let forks_of = |i: usize| -> Vec<Row> {
        let s = line[i];
        let next = line.get(i + 1).map(|n| n.id.as_str());
        let mut forks: Vec<(&str, usize)> = t.children(&s.id).into_iter().filter(|c| Some(*c) != next).map(|c| t.tip_from(c)).collect();
        // Oldest first, so the newest ends up nearest the line step above.
        forks.sort_by(|a, b| step_time(t, a.0).cmp(step_time(t, b.0)).then(t.visited(a.0).cmp(&t.visited(b.0))));
        let tiny = forks.iter().filter(|f| f.1 == 1).count();
        let newest_tiny = forks.iter().rev().find(|f| f.1 == 1).map(|f| f.0);
        let later = i >= before.len();
        let mut out = Vec::new();
        for (tip, n) in forks {
            if n == 1 && Some(tip) != newest_tiny {
                continue;
            }
            let Some(st) = t.step(tip) else { continue };
            let mut r = row_of(st, Kind::Fork { steps: n }, later, "");
            r.quiet = false;
            r.folded = if n == 1 { tiny - 1 } else { 0 };
            out.push(r);
        }
        out
    };
    let mut out = Vec::with_capacity(line.len() + 8);
    let mut i = 0;
    while i < line.len() {
        let later = i >= before.len();
        // A run of toggles from here: it ends at the current step, at a fork, or before
        // anything else.
        let mut j = i;
        if fold && toggle(&line[i].label).is_some() {
            while j + 1 < line.len() && toggle(&line[j + 1].label).is_some() && line[j].id != head && t.children(&line[j].id).len() < 2 {
                j += 1;
            }
        }
        if j == i {
            out.push(row_of(line[i], Kind::Line, later, head));
            out.extend(forks_of(i));
            i += 1;
            continue;
        }
        let run = &line[i..=j];
        let last = line[j];
        let unchanged = i > 0 && same_state(line[i - 1], last) && t.children(&last.id).len() < 2;
        if !unchanged || last.id == head {
            let mut kinds: Vec<&str> = run.iter().filter_map(|s| toggle(&s.label)).collect();
            kinds.sort_unstable();
            kinds.dedup();
            let mut r = row_of(last, Kind::Line, later, head);
            r.label = format!("{} · {} toggles{}", kinds.join(", "), run.len(), if unchanged { ", no change" } else { "" });
            let mut tracks: Vec<u64> = run.iter().flat_map(|s| s.tracks.iter().copied()).collect();
            tracks.sort_unstable();
            tracks.dedup();
            r.tracks = tracks;
            r.toggles = run.len();
            r.category = Some(Category::Mix);
            out.push(r);
        }
        out.extend(forks_of(j));
        i = j + 1;
    }
    out.reverse();
    out
}

fn step_time<'a>(t: &'a Tree, id: &str) -> &'a str {
    t.step(id).map_or("", |s| s.time.as_str())
}

/// A step's time as the timeline shows it, relative to `now`: "now", "4 min", "2 h", "yesterday",
/// "3 d", then the day ("12 dec"), another year's with the year ("4 mar 2020").
pub fn ago(time: &str, now: chrono::DateTime<chrono::Local>) -> String {
    let Ok(t) = chrono::DateTime::parse_from_rfc3339(time) else { return String::new() };
    let t = t.with_timezone(&chrono::Local);
    let secs = (now - t).num_seconds().max(0);
    let days = (now.date_naive() - t.date_naive()).num_days();
    if secs < 60 {
        "now".into()
    } else if secs < 3600 {
        format!("{} min", secs / 60)
    } else if days == 0 || secs < 6 * 3600 {
        format!("{} h", secs / 3600)
    } else if days == 1 {
        "yesterday".into()
    } else if days < 7 {
        format!("{days} d")
    } else if t.format("%Y").to_string() == now.format("%Y").to_string() {
        t.format("%-d %b").to_string().to_lowercase()
    } else {
        t.format("%-d %b %Y").to_string().to_lowercase()
    }
}

/// A step's full date and time, in local time ("11 dec 2026 14:05"): beside the current or
/// hovered row's relative time.
pub fn full(time: &str) -> String {
    let Ok(t) = chrono::DateTime::parse_from_rfc3339(time) else { return String::new() };
    t.with_timezone(&chrono::Local).format("%-d %b %Y %H:%M").to_string().to_lowercase()
}
