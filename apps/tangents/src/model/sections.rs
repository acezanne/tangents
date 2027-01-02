//! Song parts, the arithmetic (pure, unit tested; the app side is `app::sections`). The UI calls
//! them parts, named A, B, C …; in code they are sections, as "parts" already names the piano
//! roll's windows (`model::part_view`).
//!
//! **A section** ([`Section`]) is a chord progression of its own length: steps, each what sounds
//! from its beat on ([`Sounding`]: a chord of the chord field, or off, in a key and scale), the
//! first at beat 0. It is recorded from the chord field (every chord as it came in, and the
//! key and scale changes made meanwhile: the modulations), picked on a lane as auto-automate
//! picks a loop (whole bars by default, see [`default_pick`]), and kept in the tangents file.
//!
//! **Played**, a section loops on its own length like a matrix row's `Cycle`, independent of the
//! arrangement, which loops on underneath: a cycle starts at song beat `anchor` plus whole
//! cycles, counted straight on across the arrangement's wraps ([`Run`]).
//!
//! **The row** of chords and parts at the top of the canvas never wraps: [`fit`] scales its
//! blocks down to the room there is (widths first, then the labels shorten and go).

use crate::model::autoauto::{Capture, Region};
use crate::model::chord_params::Own;
use crate::model::chords::Pick;
use serde::{Deserialize, Serialize};

/// A chord change this close after a bar line still counts as on it (a fraction of a bar).
pub const EARLY: f64 = 1.0 / 16.0;
/// A section's name is at most this many characters.
pub const NAME_CHARS: usize = 6;

/// What sounds: a chord of the field (none: off) in a key (root pitch class) and scale, and how it
/// comes in where it does so in its own way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sounding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick: Option<Pick>,
    pub root: u8,
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<Own>,
}

impl Sounding {
    pub fn key(&self) -> (u8, &str) {
        (self.root, &self.mode)
    }
}

/// Whether a line of stretches says its keys where the chords are off (else those are gaps): it
/// changes key, or is all in another one than `home`, the project's.
pub fn in_keys<'a>(sounds: impl IntoIterator<Item = &'a Sounding>, home: (u8, &str)) -> bool {
    sounds.into_iter().any(|s| s.key() != home)
}

/// From beat `at` on (beats into the section), what sounds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub at: f64,
    #[serde(flatten)]
    pub sound: Sounding,
}

/// A part (see the module notes).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub id: u64,
    pub name: String,
    /// Its length, beats (quarter notes).
    pub beats: f64,
    /// At least one; the first at 0, ascending.
    pub steps: Vec<Step>,
}

impl Section {
    /// Whether its stretches without a chord are shown as their keys (see [`in_keys`]): also where
    /// it has no chord at all, the key being all it is.
    pub fn in_keys(&self, home: (u8, &str)) -> bool {
        in_keys(self.steps.iter().map(|s| &s.sound), home) || self.steps.iter().all(|s| s.sound.pick.is_none())
    }

    /// The stretches as blocks: what sounds, and for how many beats.
    pub fn blocks(&self) -> Vec<(Sounding, f64)> {
        self.segments().into_iter().map(|(a, b, s)| (s.clone(), b - a)).collect()
    }

    /// The part made of `blocks` one after the other (none: it stays as it is, a part has a
    /// chord at the least).
    pub fn set_blocks(&mut self, blocks: &[(Sounding, f64)]) {
        if blocks.is_empty() {
            return;
        }
        let mut at = 0.0;
        self.steps = blocks
            .iter()
            .map(|(sound, beats)| {
                let s = Step { at, sound: sound.clone() };
                at += beats;
                s
            })
            .collect();
        self.beats = at;
    }

    /// The stretches of the cycle: (from, to, what sounds), in beats.
    pub fn segments(&self) -> Vec<(f64, f64, &Sounding)> {
        let n = self.steps.len();
        (0..n)
            .map(|i| {
                let to = self.steps.get(i + 1).map_or(self.beats, |s| s.at);
                (self.steps[i].at, to, &self.steps[i].sound)
            })
            .filter(|s| s.1 > s.0 + 1e-9)
            .collect()
    }
}

/// The step in force at `at` (none before the first).
fn step_at(steps: &[Step], at: f64) -> Option<&Step> {
    let i = steps.partition_point(|s| s.at <= at + 1e-9);
    i.checked_sub(1).and_then(|j| steps.get(j))
}

/// A section as it plays: its steps and length, a cycle starting at song beat `anchor` (song
/// beats counted straight on) plus whole cycles.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub steps: Vec<Step>,
    pub beats: f64,
    pub anchor: f64,
    /// A structure's turns: the song part playing from each beat of the cycle (none: a
    /// progression row), ascending, the first at 0. Empty: no structure.
    pub turns: Turns,
}

/// Which song part plays from which beat (see [`Run::turns`]).
pub type Turns = Vec<(f64, Option<u64>)>;

impl Run {
    pub fn of(s: &Section, anchor: f64) -> Run {
        Run { steps: s.steps.clone(), beats: s.beats.max(1e-9), anchor, turns: Turns::new() }
    }

    /// The turn at song beat `song`: its place among them, and the beats since it began.
    fn turn(&self, song: f64) -> Option<(usize, f64)> {
        let phase = self.phase(song);
        // (A hair before the cycle's end is its start.)
        let phase = if self.beats - phase < 1e-9 { 0.0 } else { phase };
        let i = self.turns.partition_point(|t| t.0 <= phase + 1e-9).checked_sub(1)?;
        Some((i, (phase - self.turns[i].0).max(0.0)))
    }

    /// The song part a structure plays at song beat `song`, and the beats since its turn began.
    pub fn turn_at(&self, song: f64) -> Option<(u64, f64)> {
        let (i, since) = self.turn(song)?;
        self.turns[i].1.map(|id| (id, since))
    }

    /// The song beat a structure's next turn begins at, after `song`.
    pub fn next_turn(&self, song: f64) -> Option<f64> {
        let (i, since) = self.turn(song)?;
        let end = self.turns.get(i + 1).map_or(self.beats, |t| t.0);
        Some(song + end - self.turns[i].0 - since)
    }

    /// Beats into the cycle at song beat `song`.
    pub fn phase(&self, song: f64) -> f64 {
        (song - self.anchor).rem_euclid(self.beats)
    }

    /// What sounds at song beat `song`.
    pub fn at(&self, song: f64) -> Option<&Sounding> {
        step_at(&self.steps, self.phase(song)).map(|s| &s.sound)
    }

    /// The song beat of the next step boundary after `song` (a cycle's end is one).
    pub fn next_change(&self, song: f64) -> f64 {
        let phase = self.phase(song);
        let next = self.steps.iter().map(|s| s.at).find(|a| *a > phase + 1e-9).unwrap_or(self.beats);
        song + (next - phase)
    }
}

/// The longest a mixdown of a part's whole cycle grows to find the arrangement and the part
/// ending together, in bars (see [`mixdown_loops`]).
pub const MIXDOWN_CAP_BARS: i64 = 64;

/// How many arrangement loops a mixdown of a part plays (the part `part` beats long, starting
/// with the first loop; the arrangement `arrangement` beats, bars of `bar` beats): as many as
/// it takes for both to end together (their least common multiple, on the tick grid), so the
/// file holds whole cycles of the part over whole loops; and whether that was reached. Past
/// [`MIXDOWN_CAP_BARS`] (and past one loop) it is cut back to the fewest loops that hold one
/// whole cycle of the part: the part then loops on to the end and does not end with the file.
pub fn mixdown_loops(part: f64, arrangement: f64, bar: f64) -> (u32, bool) {
    let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
    let ticks = |b: f64| ((b * tpq).round() as i64).max(1);
    let (p, a) = (ticks(part), ticks(arrangement));
    let lcm = p / gcd(p, a) * a;
    let loops = lcm / a;
    let cap = ((MIXDOWN_CAP_BARS as f64 * bar * tpq).round() as i64).max(a);
    if lcm <= cap {
        return (u32::try_from(loops).unwrap_or(u32::MAX), true);
    }
    let least = (p + a - 1) / a;
    (u32::try_from(least).unwrap_or(u32::MAX), least * a == lcm)
}

fn gcd(a: i64, b: i64) -> i64 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

/// What sounds over `beats` beats of a part's run from its start: (beat, what sounds from
/// there), the first at 0, each a change from the one before, in the order the player would be
/// told them (see `app::sections`).
pub fn changes(run: &Run, beats: f64) -> Vec<(f64, Sounding)> {
    let mut out: Vec<(f64, Sounding)> = Vec::new();
    if let Some(s) = run.at(run.anchor) {
        out.push((0.0, s.clone()));
    }
    let mut b = run.anchor;
    loop {
        let next = run.next_change(b);
        if next - run.anchor >= beats - 1e-9 || next <= b {
            break;
        }
        if let Some(s) = run.at(next + 1e-6)
            && out.last().is_none_or(|l| l.1 != *s)
        {
            out.push((next - run.anchor, s.clone()));
        }
        b = next;
    }
    out
}

/// The name after `names`: the first free of A … Z, then AA, AB …
pub fn next_name(names: &[&str]) -> String {
    (0usize..).map(letters).find(|n| !names.contains(&n.as_str())).unwrap_or_default()
}

/// A new part of `beats` with `steps`, named after `all` and with an id of its own among them.
pub fn named_next(all: &[Section], beats: f64, steps: Vec<Step>) -> Section {
    let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
    Section { id: all.iter().map(|s| s.id).max().unwrap_or(0) + 1, name: next_name(&names), beats, steps }
}

/// The `i`th name: A … Z, AA … AZ, BA …
fn letters(i: usize) -> String {
    let mut n = i;
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (n % 26) as u8);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// A name typed for a section: trimmed, at most [`NAME_CHARS`] characters (none: empty).
pub fn clean_name(s: &str) -> Option<String> {
    let t: String = s.trim().chars().take(NAME_CHARS).collect();
    (!t.is_empty()).then_some(t)
}

/// The steps of a take (capture beats, ascending) inside region `r`, as a section's: what
/// sounded at its start at 0, then every change inside it, the same thing twice in a row once.
pub fn from_take(steps: &[Step], r: Region) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::new();
    let first = step_at(steps, r.from).or(steps.first());
    let inside = steps.iter().filter(|s| s.at > r.from + 1e-9 && s.at < r.to - 1e-9);
    for (at, s) in first.map(|s| (0.0, s)).into_iter().chain(inside.map(|s| (s.at - r.from, s))) {
        if out.last().is_some_and(|l| l.sound == s.sound) {
            continue;
        }
        out.push(Step { at, sound: s.sound.clone() });
    }
    out
}

/// The default pick of a chord take: whole bars, from the bar the first chosen chord came in
/// (`first`, capture beats; none: the bar the take began in) to the bar line nearest the take's
/// end, at least a bar (the take's end may then have to grow to it: the last chord holds).
pub fn default_pick(c: &Capture, first: Option<f64>) -> Region {
    let bar = c.bar;
    let from = c.floor_to(first.unwrap_or(0.0) + EARLY * bar, bar);
    let to = c.snap(c.end(), bar).max(from + bar);
    Region { from, to, unit: bar }
}

/// How the row of chords and parts is laid out in its room (see [`lane`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// A chord's block width, a part's, the gap between blocks.
    pub chord: f32,
    pub part: f32,
    pub gap: f32,
    pub label: Label,
}

/// How much a chord block says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    /// The numeral and the root's name.
    Full,
    /// The numeral.
    Short,
    /// Its colour alone.
    None,
}

/// The widths part blocks take with room to spare, and the blocks' least.
pub const PART_W: f32 = 64.0;
pub const CHORD_MIN: f32 = 18.0;
pub const PART_MIN: f32 = 20.0;
const GAP: f32 = 3.0;
const GAP_MIN: f32 = 1.0;
/// Between the chords and the parts, at the least.
pub const BETWEEN: f32 = 10.0;

/// A chord block's comfortable least width: under it the lane is crowded (see [`lane`]).
pub const CHORD_COMFY: f32 = 28.0;

/// The chord lane's blocks over a grid `room` wide, `slots` blocks sharing it (off and the
/// chords; in scratchpad mode as many as the key's chords at least, so the chord panel's matrix
/// keeps the same columns), with `parts` part blocks right-aligned after it and `fixed` points for
/// other things (buttons).
///
/// The rule: the chords share half the room. Where that leaves a block narrower than
/// [`CHORD_COMFY`] (many scratchpad chords, a short canvas) the lane is crowded and grows, as far
/// as a comfortable width for each needs, up to all of the room the parts leave at their least
/// ([`PART_MIN`] each, and [`BETWEEN`]); only then do its blocks shrink (to [`CHORD_MIN`], the gap
/// to its least). The parts take what is left after the lane, up to their own width
/// ([`PART_W`]) and never under their least: lane and parts never overlap while the room holds
/// their least widths.
pub fn lane(room: f32, slots: usize, parts: usize, fixed: f32) -> Fit {
    let m = slots.max(1) as f32;
    let free = (room - fixed - BETWEEN).max(0.0);
    // The parts' least width, with the gap they will be drawn with.
    let cap = |gap: f32| (free - parts as f32 * (PART_MIN + gap)).max(0.0);
    let half = (room * 0.5).floor();
    let want = if (half / m - GAP).floor() >= CHORD_COMFY { half } else { m * (CHORD_COMFY + GAP) };
    let w = want.min(cap(GAP));
    let (mut chord, mut gap) = ((w / m - GAP).floor(), GAP);
    if chord < CHORD_MIN {
        gap = GAP_MIN;
        chord = (want.min(cap(GAP_MIN)) / m - GAP_MIN).floor().max(CHORD_MIN);
    }
    let left = free - m * (chord + gap);
    let part = if parts == 0 { PART_W } else { (left / parts as f32 - gap).floor().clamp(PART_MIN, PART_W) };
    let label = match chord {
        w if w >= 46.0 => Label::Full,
        w if w >= 24.0 => Label::Short,
        _ => Label::None,
    };
    Fit { chord, part, gap, label }
}

/// A chord's block over the folded matrix, at the least (where the lane has the room).
pub const CHORD_SHUT: f32 = 35.0;

impl Fit {
    /// The lane with the matrix folded: its `slots` blocks no wider than their `words` need (at
    /// least [`CHORD_SHUT`]), never wider than now; the `parts` get what that leaves of `room`
    /// (`fixed` as in [`lane`]), up to their own width.
    pub fn compact(self, words: f32, room: f32, slots: usize, parts: usize, fixed: f32) -> Fit {
        let chord = words.ceil().max(CHORD_SHUT).min(self.chord);
        let left = room - fixed - BETWEEN - slots as f32 * (chord + self.gap);
        let part = if parts == 0 { self.part } else { (left / parts as f32 - self.gap).floor().clamp(PART_MIN, PART_W) };
        let label = if self.label == Label::Full { Label::Short } else { self.label };
        Fit { chord, part, label, ..self }
    }

    /// A chord column's pitch: a block and the gap after it.
    pub fn pitch(&self) -> f32 {
        self.chord + self.gap
    }

    /// The row's width with these blocks.
    pub fn width(&self, chords: usize, parts: usize, fixed: f32) -> f32 {
        chords as f32 * (self.chord + self.gap) + parts as f32 * (self.part + self.gap) + fixed + BETWEEN
    }
}

#[cfg(test)]
mod tests;
