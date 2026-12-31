//! The piano room's loop moved by chords, keys and lines, the arithmetic (pure, unit tested; the
//! app side is `app::piano_room::moves`).
//!
//! The notes stay as played; what sounds is looked up as each one starts. **A voice** ([`Voice`])
//! is what moves them: a [`Run`] of what sounds from which beat (chords and keys chosen by hand,
//! one loop long; or a progression row, song part or structure at its own length), each step with
//! its maps from played to sounding pitch, made as a project's tracks have them. **A plan**
//! ([`Plan`]) is the voice now and the one to come, from which beat on. Beats are quarter notes
//! from the loop's first bar, counted straight on as it goes round.
//!
//! **By hand** ([`Hand`]): a chord and a key for the whole loop, and other ones for single bars.

use crate::model::chords::{self, Field, Maps, Pick, Role, Scale};
use crate::model::sections::{Run, Section, Sounding, Step};
use crate::model::structures::Line;
use std::collections::BTreeMap;

/// What a note played in key `home` sounds at where `s` does, by the settings of `field`.
pub fn maps_of(s: &Sounding, home: (u8, &str), field: &Field) -> Maps {
    let field = s.own.map_or_else(|| field.clone(), |own| own.onto(field));
    let chord = s.pick.as_ref().and_then(|p| chords::realise(p, s.root, &s.mode, field.voicing));
    let maps = chord.map_or_else(Maps::identity, |(scale, chord)| chords::maps(&scale, &chord, field.inversion, field.rule, Role::Follow));
    if s.key() == home {
        return maps;
    }
    match Scale::of(home.0, home.1).zip(Scale::of(s.root, &s.mode)) {
        Some((from, to)) => maps.after(&chords::modulation(&from, &to)),
        None => maps,
    }
}

/// What moves the loop's notes from a beat on (see the module notes).
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    /// The line playing (none: by hand).
    pub line: Option<Line>,
    pub run: Run,
    /// Each step's.
    maps: Vec<Maps>,
}

impl Voice {
    pub fn new(line: Option<Line>, s: &Section, anchor: f64, home: (u8, &str), field: &Field) -> Voice {
        Voice { line, run: Run::of(s, anchor), maps: s.steps.iter().map(|s| maps_of(&s.sound, home, field)).collect() }
    }

    /// The maps at song beat `song`.
    pub fn maps_at(&self, song: f64) -> Option<&Maps> {
        let phase = self.run.phase(song);
        // (A hair before the cycle's end is its start, as a step's own beat is within it.)
        let phase = if self.run.beats - phase < 1e-6 { 0.0 } else { phase };
        let i = self.run.steps.partition_point(|s| s.at <= phase + 1e-6);
        self.maps.get(i.checked_sub(1)?)
    }

    /// Whether it moves nothing: every note as played.
    #[cfg(test)]
    pub fn is_identity(&self) -> bool {
        self.maps.iter().all(Maps::is_identity)
    }
}

/// The voice now, and the one to come from a beat on.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub now: Voice,
    pub next: Option<(f64, Voice)>,
}

impl Plan {
    /// The voice at song beat `song`.
    pub fn voice(&self, song: f64) -> &Voice {
        match &self.next {
            Some((from, v)) if song >= *from - 1e-6 => v,
            _ => &self.now,
        }
    }

    /// The pitch a note played at `pitch`, starting at song beat `song`, sounds at (`strong`: see
    /// [`Maps::strong`]).
    pub fn heard(&self, pitch: u8, song: f64, strong: bool) -> u8 {
        let i = usize::from(pitch & 0x7F);
        self.voice(song).maps_at(song).map_or(pitch, |m| if strong { m.strong[i] } else { m.weak[i] })
    }

    /// What sounds at song beat `song`.
    pub fn at(&self, song: f64) -> Option<&Sounding> {
        self.voice(song).run.at(song + 1e-6)
    }

    /// The song reached beat `song`: the voice waiting for it is in.
    pub fn land(&mut self, song: f64) -> bool {
        if self.next.as_ref().is_some_and(|n| song >= n.0 - 1e-6)
            && let Some((_, v)) = self.next.take()
        {
            self.now = v;
            return true;
        }
        false
    }

    /// What sounds from song beat `from` to `to`: (from, to, what), one after the other.
    pub fn stretches(&self, from: f64, to: f64) -> Vec<(f64, f64, Sounding)> {
        let mut out: Vec<(f64, f64, Sounding)> = Vec::new();
        let mut b = from;
        while b < to - 1e-6 && out.len() < 512 {
            let mut end = self.voice(b).run.next_change(b + 1e-6);
            if let Some((at, _)) = &self.next
                && *at > b + 1e-6
            {
                end = end.min(*at);
            }
            let end = end.max(b + 1e-3).min(to);
            if let Some(s) = self.at(b) {
                match out.last_mut() {
                    Some(l) if l.2 == *s => l.1 = end,
                    _ => out.push((b, end, s.clone())),
                }
            }
            b = end;
        }
        out
    }
}

/// A chord and a key chosen by hand (none: off, the key the loop was played in).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub pick: Option<Pick>,
    pub key: Option<(u8, String)>,
}

/// What is chosen by hand over the loop: for all of it, for single bars (by their number on the
/// timeline), and the bars picked in the chord lane, which the next choice is for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hand {
    pub all: Choice,
    pub bars: BTreeMap<i64, Choice>,
    /// The first and the last.
    pub picked: Option<(i64, i64)>,
}

impl Hand {
    pub fn at(&self, bar: i64) -> &Choice {
        self.bars.get(&bar).unwrap_or(&self.all)
    }

    /// The choice shown and set next: the first picked bar's, else the whole loop's.
    pub fn shown(&self) -> &Choice {
        self.picked.map_or(&self.all, |p| self.at(p.0))
    }

    /// The choice changed by `f`: the picked bars', or the whole loop's, every bar with it.
    pub fn choose(&mut self, f: impl Fn(&mut Choice)) {
        if let Some((a, b)) = self.picked {
            for k in a..=b {
                let mut c = self.at(k).clone();
                f(&mut c);
                self.bars.insert(k, c);
            }
        } else {
            f(&mut self.all);
            self.bars.values_mut().for_each(f);
        }
    }

    pub fn keyed(&self) -> bool {
        self.all.key.is_some() || self.bars.values().any(|c| c.key.is_some())
    }

    /// Nothing is chosen.
    pub fn is_off(&self) -> bool {
        let off = Choice::default();
        self.all == off && self.bars.values().all(|c| *c == off)
    }

    /// As steps over `n` bars of `len` beats, the first bar `first`, played in key `home`.
    pub fn steps(&self, first: i64, n: i64, len: f64, home: (u8, &str)) -> Vec<Step> {
        let mut out: Vec<Step> = Vec::new();
        for i in 0..n.max(1) {
            let c = self.at(first + i);
            let (root, mode) = c.key.as_ref().map_or((home.0, home.1), |k| (k.0, k.1.as_str()));
            let sound = Sounding { pick: c.pick.clone(), root, mode: mode.into(), own: None };
            if out.last().is_none_or(|l| l.sound != sound) {
                out.push(Step { at: i as f64 * len, sound });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::chords::{Abs, Kind};

    const C: (u8, &str) = (0, "major");

    fn triad(root: u8, third: u8) -> Pick {
        Pick::of_abs(Abs { root, kind: Kind::Triad, stack: vec![0, third, 7], implied: None })
    }

    fn voice(hand: &Hand, n: i64) -> Voice {
        let s = Section { id: 0, name: String::new(), beats: n as f64 * 4.0, steps: hand.steps(3, n, 4.0, C) };
        Voice::new(None, &s, 0.0, C, &Field::default())
    }

    #[test]
    fn a_chord_moves_the_loop_to_its_tones_and_off_gives_it_back() {
        let mut h = Hand::default();
        assert!(voice(&h, 2).is_identity() && h.is_off());
        h.choose(|c| c.pick = Some(triad(5, 4)));
        let p = Plan { now: voice(&h, 2), next: None };
        let heard: Vec<u8> = [60, 64, 67].iter().map(|n| p.heard(*n, 1.0, true) % 12).collect();
        assert!(heard.iter().all(|p| [5, 9, 0].contains(p)), "{heard:?}");
        h.choose(|c| *c = Choice::default());
        assert!(voice(&h, 2).is_identity());
    }

    #[test]
    fn a_key_moves_every_note_to_its_place_in_it() {
        let mut h = Hand::default();
        h.choose(|c| c.key = Some((2, "major".into())));
        let p = Plan { now: voice(&h, 1), next: None };
        assert_eq!([60, 64, 65, 71].map(|n| p.heard(n, 0.0, false)), [62, 66, 67, 73]);
        // To the parallel minor the third goes down.
        h.choose(|c| c.key = Some((0, "minor".into())));
        assert_eq!(voice(&h, 1).maps[0].weak[64], 63);
    }

    #[test]
    fn bars_picked_take_their_own_choice_and_one_for_all_replaces_it() {
        let mut h = Hand { picked: Some((4, 4)), ..Hand::default() };
        h.choose(|c| c.pick = Some(triad(7, 4)));
        let steps = h.steps(3, 3, 4.0, C);
        assert_eq!(steps.iter().map(|s| (s.at, s.sound.pick.is_some())).collect::<Vec<_>>(), [(0.0, false), (4.0, true), (8.0, false)]);
        h.picked = None;
        h.choose(|c| c.pick = Some(triad(5, 4)));
        assert_eq!(h.steps(3, 3, 4.0, C).len(), 1, "one chord all through");
    }

    #[test]
    fn a_change_waits_for_its_beat_and_a_longer_line_goes_on_across_the_loops_ends() {
        let mut h = Hand::default();
        let now = voice(&h, 1);
        h.choose(|c| c.key = Some((2, "major".into())));
        // Two bars of D then C, from beat 4 of a loop a bar long.
        let steps = vec![h.steps(0, 1, 4.0, C).remove(0), Step { at: 4.0, sound: now.run.steps[0].sound.clone() }];
        let line = Section { id: 0, name: String::new(), beats: 8.0, steps };
        let mut p = Plan { now, next: Some((4.0, Voice::new(Some(Line::Row(1)), &line, 4.0, C, &Field::default()))) };
        assert_eq!([0.0, 3.9, 4.0, 7.0, 8.0, 12.0].map(|b| p.heard(60, b, false)), [60, 60, 62, 62, 60, 62]);
        assert_eq!(p.stretches(0.0, 12.0).iter().map(|s| (s.0, s.1, s.2.root)).collect::<Vec<_>>(), [(0.0, 4.0, 0), (4.0, 8.0, 2), (8.0, 12.0, 0)]);
        assert!(!p.land(3.0) && p.land(4.0) && p.next.is_none());
        assert_eq!(p.now.line, Some(Line::Row(1)));
    }
}
