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

use crate::history::Tree;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A step of the current line.
    Line,
    /// A fork from the line step below it: `steps` long, ending at the row's step.
    Fork { steps: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The step it goes to (a fork's: its newest step).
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
}

impl Row {
    pub fn is_fork(&self) -> bool {
        matches!(self.kind, Kind::Fork { .. })
    }
}

/// Labels of steps that are not edits: where the project was opened, a version began.
fn quiet(label: &str) -> bool {
    label == "opened" || label == "history starts" || label.starts_with("version of ")
}

/// The timeline's rows, newest first (top to bottom).
pub fn rows(t: &Tree) -> Vec<Row> {
    let Some(head) = t.head() else { return Vec::new() };
    let before = t.line();
    let after = t.redo_line();
    let line: Vec<&crate::history::Step> = before.iter().chain(after.iter()).copied().collect();
    let mut out = Vec::with_capacity(line.len() + 8);
    for (i, s) in line.iter().enumerate() {
        let later = i >= before.len();
        out.push(Row {
            id: s.id.clone(),
            label: s.label.clone(),
            time: s.time.clone(),
            kind: Kind::Line,
            later,
            here: s.id == head,
            quiet: quiet(&s.label),
            folded: 0,
        });
        let next = line.get(i + 1).map(|n| n.id.as_str());
        let mut forks: Vec<(&str, usize)> = t.children(&s.id).into_iter().filter(|c| Some(*c) != next).map(|c| t.tip_from(c)).collect();
        if forks.is_empty() {
            continue;
        }
        // Oldest first, so the newest ends up nearest the line step above.
        forks.sort_by(|a, b| step_time(t, a.0).cmp(step_time(t, b.0)).then(t.visited(a.0).cmp(&t.visited(b.0))));
        let tiny: Vec<&str> = forks.iter().filter(|f| f.1 == 1).map(|f| f.0).collect();
        let newest_tiny = tiny.last().copied();
        for (tip, n) in forks {
            if n == 1 && Some(tip) != newest_tiny {
                continue;
            }
            let Some(st) = t.step(tip) else { continue };
            out.push(Row {
                id: tip.to_string(),
                label: st.label.clone(),
                time: st.time.clone(),
                kind: Kind::Fork { steps: n },
                later,
                here: false,
                quiet: false,
                folded: if n == 1 { tiny.len() - 1 } else { 0 },
            });
        }
    }
    out.reverse();
    out
}

fn step_time<'a>(t: &'a Tree, id: &str) -> &'a str {
    t.step(id).map_or("", |s| s.time.as_str())
}

/// A step's time as the timeline shows it, in local time: today the time alone ("14:05"),
/// before today the day too ("3 dec 14:05"), another year the year ("3 dec 2025").
pub fn when(time: &str, now: chrono::DateTime<chrono::Local>) -> String {
    let Ok(t) = chrono::DateTime::parse_from_rfc3339(time) else { return String::new() };
    let t = t.with_timezone(&chrono::Local);
    if t.date_naive() == now.date_naive() {
        t.format("%H:%M").to_string()
    } else if t.format("%Y").to_string() == now.format("%Y").to_string() {
        t.format("%-d %b %H:%M").to_string().to_lowercase()
    } else {
        t.format("%-d %b %Y").to_string().to_lowercase()
    }
}
