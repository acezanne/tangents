//! The grid of a capture's timeline: which parts of it were played to the metronome, and to
//! which.
//!
//! A session mixes parts played freely with parts played to the click, at any tempo and
//! signature. So being on the grid, the tempo and the signature are not one setting of the room:
//! they belong to **regions** of the timeline, each from where it begins to where the next
//! does, kept in the capture as it is made (a `grid` line for each, see `capture`).
//!
//! - **On the grid** (the metronome was on while it was played): the region has the clock that
//!   clicked ([`Clock`]: tempo, signature, where its bar 1 is). The roll always shows its bars
//!   and beats there, the metronome clicks on them when it is played again, bars are chosen to
//!   loop on them.
//! - **Off the grid** (the metronome was off): no clock, no metronome lines, never a click when
//!   it is played again, whatever the switch says. Bars may be found in it later (see `found`).
//!
//! A region begins while the room follows now (never while something is played back): when the
//! metronome is switched, the tempo or the signature changed. One begun with nothing played in
//! the one before takes its place (switching back and forth leaves no empty regions behind).
//!
//! A later "edit and refine" works on a span of this timeline as a piece: a region is the unit
//! it would select (its clock is all a piano roll needs to lay the span's notes on bars).

use super::capture::Line;
use super::metronome::Clock;
use super::roll::GridLine;

/// A part of the timeline, from `from` on (to the next region's `from`): on the grid of `clock`,
/// or off the grid (None).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub from: f64,
    pub clock: Option<Clock>,
}

/// Whether two regions' grids are the same to the ear and the eye.
fn alike(a: Option<Clock>, b: Option<Clock>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => (a.bpm - b.bpm).abs() < 1e-6 && a.num == b.num && a.den == b.den && (a.t0 - b.t0).abs() < 1e-6,
        _ => false,
    }
}

/// A timeline's regions in order (the first holds what is before it too).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Regions(Vec<Region>);

impl Regions {
    /// One region over everything.
    pub fn whole(clock: Option<Clock>) -> Regions {
        Regions(vec![Region { from: 0.0, clock }])
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn all(&self) -> &[Region] {
        &self.0
    }

    #[cfg(test)]
    pub fn last(&self) -> Option<&Region> {
        self.0.last()
    }

    fn index(&self, t: f64) -> Option<usize> {
        if self.0.is_empty() {
            return None;
        }
        Some(self.0.partition_point(|r| r.from <= t).saturating_sub(1))
    }

    /// The region `t` is in, and where it ends (infinity: the last).
    pub fn at(&self, t: f64) -> Option<(Region, f64)> {
        let i = self.index(t)?;
        Some((self.0[i], self.0.get(i + 1).map_or(f64::INFINITY, |n| n.from)))
    }

    /// Whether any part is on the grid, any off it.
    pub fn any_grid(&self) -> bool {
        self.0.iter().any(|r| r.clock.is_some())
    }

    pub fn any_free(&self) -> bool {
        self.0.iter().any(|r| r.clock.is_none())
    }

    /// The timeline goes on from `now` with `clock` (None: off the grid). Nothing when the last
    /// region is already that; with nothing `played` in the last region it is that one that
    /// changes. The region begun or changed, if any.
    pub fn follow(&mut self, now: f64, clock: Option<Clock>, played: impl FnOnce(f64) -> bool) -> Option<Region> {
        match self.0.last_mut() {
            Some(last) if alike(last.clock, clock) => None,
            Some(last) if !played(last.from) => {
                last.clock = clock;
                let r = *last;
                // (The same as the one before it again: one region.)
                if self.0.len() >= 2 && alike(self.0[self.0.len() - 2].clock, clock) {
                    self.0.pop();
                }
                Some(r)
            }
            Some(last) => {
                let from = now.max(last.from);
                self.0.push(Region { from, clock });
                self.0.last().copied()
            }
            None => {
                self.0.push(Region { from: 0.0, clock });
                self.0.last().copied()
            }
        }
    }

    /// The bar and beat lines of the parts on the grid from `a` to `b` (see [`Clock::grid`]).
    pub fn lines(&self, a: f64, b: f64, min: f64, max: usize) -> Vec<GridLine> {
        let mut out = Vec::new();
        for (i, r) in self.0.iter().enumerate() {
            let from = if i == 0 { f64::NEG_INFINITY } else { r.from };
            let to = self.0.get(i + 1).map_or(f64::INFINITY, |n| n.from);
            let (Some(c), true) = (r.clock, from <= b && to > a) else { continue };
            // (A line on the next region's start is the next's.)
            let room = max.saturating_sub(out.len());
            out.extend(c.grid(a.max(from), b.min(to), min, room).into_iter().filter(|l| l.t < to));
        }
        out
    }

    /// A midi file's timeline as regions, all on the grid: its own beats (`s.beats`, from its
    /// tempo and signature meta events, or as fixed), bar 1 at its start. A tempo or signature
    /// change begins a region of its own, from the beat it falls on (a change within a beat:
    /// that beat its own region). None without two beats (one made by hand).
    pub fn file(s: &super::midi_play::Schedule) -> Regions {
        let b = &s.beats;
        if b.len() < 2 {
            return Regions::default();
        }
        // The beats' ticks, for each beat's note value.
        let ticks = s.source.as_ref().map(|src| &src.beats).filter(|t| t.len() == b.len());
        let q4 = i64::from(soundcraft_midi::PPQ) * 4;
        let bars: Vec<usize> = std::iter::once(0).chain((1..b.len()).filter(|i| b[*i].1)).collect();
        let mut out: Vec<Region> = Vec::new();
        for i in 0..b.len() {
            // This beat's length and note value (the last: the one before's).
            let j = i.min(b.len() - 2);
            let len = (b[j + 1].0 - b[j].0).max(1e-6);
            let den = ticks.map_or(4, |t| u8::try_from((q4 / (t[j + 1].0 - t[j].0).max(1)).clamp(1, 64)).unwrap_or(4));
            // Its bar: where it begins, how many beats (the last, cut short at the file's end:
            // the one before's).
            let k = bars.partition_point(|s| *s <= i) - 1;
            let num = match (bars.get(k + 1), k.checked_sub(1)) {
                (Some(next), _) => next - bars[k],
                (None, Some(p)) => bars[k] - bars[p],
                (None, None) => b.len() - bars[k],
            };
            let num = u8::try_from(num.clamp(1, 255)).unwrap_or(4);
            let clock = Clock { bpm: 60.0 / len, num, den, t0: b[i].0 - (i - bars[k]) as f64 * len };
            // The region before goes on where this beat is one of its own, on the same count.
            let same = out.last().and_then(|r| r.clock).is_some_and(|c| {
                let at = c.beats_at(b[i].0);
                (c.bpm - clock.bpm).abs() < 1e-6 * c.bpm && c.num == num && c.den == den && (at - at.round()).abs() < 1e-6 && c.accent(at.round() as i64) == (i == bars[k])
            });
            if !same {
                out.push(Region { from: b[i].0, clock: Some(clock) });
            }
        }
        Regions(out)
    }

    /// A region as a capture's line.
    pub fn line(r: &Region) -> Line {
        let c = r.clock;
        Line::Grid { t: r.from, on: c.is_some(), bpm: c.map(|c| c.bpm), num: c.map(|c| c.num), den: c.map(|c| c.den), t0: c.map(|c| c.t0) }
    }

    /// A capture's regions: its `grid` lines; of a capture made before there were any, what its
    /// tempo, signature and metronome lines say (the metronome on from a line that says so, or
    /// from the start when its first note has a bar; its bar 1 where it was switched on).
    pub fn read(lines: &[Line]) -> Regions {
        let mut out: Vec<Region> = Vec::new();
        for l in lines {
            if let Line::Grid { t, on, bpm, num, den, t0 } = l {
                let clock = match (on, bpm, num, den, t0) {
                    (true, Some(bpm), Some(num), Some(den), Some(t0)) if *bpm > 0.0 => {
                        Some(Clock { bpm: *bpm, num: (*num).max(1), den: (*den).max(1), t0: *t0 })
                    }
                    _ => None,
                };
                // (Lines are appended in time; a later one for the same moment replaces.)
                out.retain(|r| r.from < *t - 1e-9);
                if !out.last().is_some_and(|r| alike(r.clock, clock)) {
                    out.push(Region { from: t.max(0.0), clock });
                }
            }
        }
        if out.is_empty() {
            return Regions::legacy(lines);
        }
        if let Some(first) = out.first_mut() {
            first.from = 0.0;
        }
        Regions(out)
    }

    /// See [`Regions::read`].
    fn legacy(lines: &[Line]) -> Regions {
        let (mut bpm, mut meter) = (120.0f64, (4u8, 4u8));
        let first_bar = lines.iter().find_map(|l| if let Line::On { bar, .. } = l { Some(bar.is_some()) } else { None }).unwrap_or(false);
        let (mut on, mut t0) = (first_bar, 0.0f64);
        let mut out = Regions::default();
        let mut started = false;
        let mut notes_since = false;
        for l in lines {
            let at = match l {
                Line::Start { bpm: b, meter: m, .. } => {
                    (bpm, meter) = (f64::from(*b), *m);
                    Some(0.0)
                }
                Line::Tempo { t, bpm: b } => {
                    let b = f64::from(*b);
                    if (b - bpm).abs() > 1e-6 {
                        t0 = Clock { bpm, num: meter.0, den: meter.1, t0 }.retempo(*t, b).t0;
                        bpm = b;
                    }
                    Some(*t)
                }
                Line::Meter { t, num, den } => {
                    if (*num, *den) != meter {
                        (meter, t0) = ((*num, *den), *t);
                    }
                    Some(*t)
                }
                Line::Metronome { t, on: o } => {
                    if *o && !on {
                        t0 = *t;
                    }
                    on = *o;
                    Some(*t)
                }
                Line::On { .. } => {
                    notes_since = true;
                    None
                }
                _ => None,
            };
            if let Some(t) = at {
                let clock = on.then_some(Clock { bpm: bpm.max(1.0), num: meter.0.max(1), den: meter.1.max(1), t0 });
                if out.follow(t, clock, |_| notes_since || !started).is_some() {
                    notes_since = false;
                }
                started = true;
            }
        }
        if out.is_empty() {
            out = Regions::whole(None);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(bpm: f64, num: u8, t0: f64) -> Clock {
        Clock { bpm, num, den: 4, t0 }
    }

    #[test]
    fn regions_follow_the_metronome_and_a_region_nothing_was_played_in_is_changed_in_place() {
        let mut g = Regions::default();
        assert_eq!(g.follow(0.0, None, |_| false), Some(Region { from: 0.0, clock: None }));
        assert_eq!(g.follow(1.0, None, |_| true), None, "the same: nothing");
        // Nothing played yet: the first region itself goes on the grid.
        g.follow(2.0, Some(clock(120.0, 4, 2.0)), |_| false);
        assert_eq!(g.all().len(), 1);
        assert_eq!(g.at(-1.0).unwrap().0.clock, Some(clock(120.0, 4, 2.0)), "the first holds what is before it");
        // Played to it, then the metronome off, on again at another tempo, off, on, off: toggled
        // without playing leaves one region for it.
        g.follow(10.0, None, |_| true);
        g.follow(11.0, Some(clock(90.0, 3, 11.0)), |_| false);
        g.follow(12.0, None, |_| false);
        g.follow(13.0, Some(clock(90.0, 3, 13.0)), |_| false);
        g.follow(14.0, None, |_| false);
        assert_eq!(g.all().len(), 2, "{g:?}");
        g.follow(20.0, Some(clock(90.0, 3, 20.0)), |_| true);
        assert_eq!(g.all().iter().map(|r| r.from).collect::<Vec<_>>(), vec![0.0, 10.0, 20.0]);
        assert_eq!(g.at(15.0), Some((Region { from: 10.0, clock: None }, 20.0)));
        assert_eq!(g.at(25.0).unwrap().1, f64::INFINITY);
        assert!(g.any_grid() && g.any_free());
        // Back on what the region before it was, nothing played in between: one region again.
        let mut h = Regions::whole(Some(clock(120.0, 4, 0.0)));
        h.follow(5.0, None, |_| true);
        h.follow(6.0, Some(clock(120.0, 4, 0.0)), |_| false);
        assert_eq!(h, Regions::whole(Some(clock(120.0, 4, 0.0))));
    }

    #[test]
    fn the_lines_are_each_regions_own_and_none_where_it_is_off_the_grid() {
        let mut g = Regions::whole(Some(clock(120.0, 4, 0.0)));
        g.follow(4.0, None, |_| true);
        g.follow(8.0, Some(clock(60.0, 3, 8.0)), |_| true);
        let l = g.lines(0.0, 14.0, 0.0, 1000);
        let at: Vec<f64> = l.iter().map(|l| l.t).collect();
        assert_eq!(at, vec![0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0]);
        let bars: Vec<f64> = l.iter().filter(|l| l.bar).map(|l| l.t).collect();
        assert_eq!(bars, vec![0.0, 2.0, 8.0, 11.0, 14.0], "4/4 at 120, then 3/4 at 60 from its own bar 1");
        assert!(g.lines(4.0, 7.9, 0.0, 1000).is_empty(), "off the grid: no lines");
    }

    #[test]
    fn a_capture_keeps_its_regions_and_one_made_before_them_is_read_from_its_older_lines() {
        let mut g = Regions::whole(None);
        g.follow(3.0, Some(clock(96.0, 4, 3.0)), |_| true);
        g.follow(9.5, Some(clock(140.0, 7, 9.5)), |_| true);
        g.follow(12.0, None, |_| true);
        let lines: Vec<Line> = g.all().iter().map(Regions::line).collect();
        let text: String = lines.iter().map(|l| serde_json::to_string(l).unwrap() + "\n").collect();
        assert!(text.contains(r#""k":"grid""#), "{text}");
        assert_eq!(Regions::read(&super::super::capture::lines(&text)), g);
        // A capture of before: the metronome's lines, the tempo kept on its count.
        let old = r#"{"k":"start","at":"2026-12-01T10:00:00+01:00","bpm":120.0,"meter":[4,4],"instrument":null}
{"k":"on","t":1.0,"p":60,"v":90,"src":"hand"}
{"k":"off","t":1.5,"p":60,"src":"hand"}
{"k":"tempo","t":4.0,"bpm":120.0}
{"k":"meter","t":4.0,"num":4,"den":4}
{"k":"metronome","t":4.0,"on":true}
{"k":"instrument","t":4.0,"id":null}
{"k":"on","t":4.5,"p":62,"v":90,"src":"hand","bar":[1,2]}
{"k":"tempo","t":6.0,"bpm":60.0}
{"k":"meter","t":6.0,"num":4,"den":4}
{"k":"metronome","t":6.0,"on":true}
{"k":"on","t":7.0,"p":62,"v":90,"src":"hand","bar":[2,1]}
{"k":"metronome","t":9.0,"on":false}
{"k":"a line of a later version","t":9.5}
{"k":"end","t":10.0}
"#;
        let r = Regions::read(&super::super::capture::lines(old));
        let got: Vec<(f64, Option<(f64, f64)>)> = r.all().iter().map(|r| (r.from, r.clock.map(|c| (c.bpm, c.t0)))).collect();
        // At 6 s, four beats in at 120: the same beat at 60 puts bar 1 at 2 s.
        assert_eq!(got, vec![(0.0, None), (4.0, Some((120.0, 4.0))), (6.0, Some((60.0, 2.0))), (9.0, None)]);
        // Before any such line, the first note's bar says the metronome was on from the start.
        let on = r#"{"k":"start","at":"x","bpm":100.0,"meter":[3,4],"instrument":null}
{"k":"on","t":1.0,"p":60,"v":90,"src":"hand","bar":[1,2]}
"#;
        assert_eq!(Regions::read(&super::super::capture::lines(on)), Regions::whole(Some(Clock { bpm: 100.0, num: 3, den: 4, t0: 0.0 })));
        assert_eq!(Regions::read(&[]), Regions::whole(None));
    }
}
