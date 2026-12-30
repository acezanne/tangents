//! Structures: parts put one after the other in the chord sheet (the app side is
//! `app::super_structures`), each played its whole length once or more. A part here is one of
//! the sheet's progression rows or, in a project, one of its song parts ([`PartRef`]). Saved
//! with the progression rows.
//!
//! A structure is no player of its own: [`Structure::steps`] lays its parts' chord changes out
//! as one long part's, which plays as a row does, and [`Structure::song_parts`] says which song
//! part plays when: all that goes with a part (the automation tied to it) goes with its turn. It
//! holds nothing of its own but the order. An item whose part is gone or empty takes no
//! time. (Deleting a part takes its items away with it: see [`forget`].)

use super::sections::Step;
use serde::{Deserialize, Serialize};

/// An item plays at the most this many times.
pub const MOST_TIMES: u32 = 99;
/// The most items a structure takes.
pub const MOST_ITEMS: usize = 20;

/// What an item plays, by its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartRef {
    /// A progression row.
    Row(u64),
    /// A song part (`model::sections`).
    Part(u64),
}

/// A line that plays, by its id: a progression row or a structure (of the chord sheet), or a song
/// part (`model::sections`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Line {
    Row(u64),
    Part(u64),
    Structure(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub part: PartRef,
    #[serde(default = "once")]
    pub times: u32,
}

fn once() -> u32 {
    1
}

impl Item {
    /// How often it plays (a file could say anything).
    pub fn times(&self) -> u32 {
        self.times.clamp(1, MOST_TIMES)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Structure {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub items: Vec<Item>,
}

/// One playing of an item: which item, the how manieth time (from 0), where it begins and how
/// long it is (beats).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub item: usize,
    pub time: u32,
    pub start: f64,
    pub beats: f64,
}

impl Structure {
    /// Everything it plays, in order; `len`: a part's length (nothing: gone, or empty).
    pub fn turns(&self, len: impl Fn(PartRef) -> f64) -> Vec<Turn> {
        let mut out = Vec::new();
        let mut start = 0.0;
        for (item, it) in self.items.iter().enumerate() {
            let beats = len(it.part);
            if beats <= 0.0 {
                continue;
            }
            for time in 0..it.times() {
                out.push(Turn { item, time, start, beats });
                start += beats;
            }
        }
        out
    }

    /// Its whole length, beats.
    pub fn beats(&self, len: impl Fn(PartRef) -> f64) -> f64 {
        self.turns(len).last().map_or(0.0, |t| t.start + t.beats)
    }

    /// What plays at `beat` into it (counted round its loop).
    pub fn at(&self, beat: f64, len: impl Fn(PartRef) -> f64) -> Option<Turn> {
        let turns = self.turns(len);
        let total = turns.last().map(|t| t.start + t.beats)?;
        let p = beat.rem_euclid(total);
        turns.into_iter().rev().find(|t| t.start <= p + 1e-9)
    }

    /// The chord changes of all of it, and its length; `part`: a part's own length and changes.
    pub fn steps(&self, part: impl Fn(PartRef) -> Option<(f64, Vec<Step>)>) -> (Vec<Step>, f64) {
        let parts: Vec<_> = self.items.iter().map(|it| part(it.part)).collect();
        let mut out = Vec::new();
        let mut end = 0.0;
        for (it, p) in self.items.iter().zip(&parts) {
            let Some((beats, steps)) = p.as_ref().filter(|p| p.0 > 0.0) else { continue };
            for _ in 0..it.times() {
                out.extend(steps.iter().map(|s| Step { at: end + s.at, sound: s.sound.clone() }));
                end += beats;
            }
        }
        (out, end)
    }

    /// The song part each item that plays is, from the beat it begins at (its times one after
    /// the other are the part looping; see `sections::Run::turns`).
    pub fn song_parts(&self, len: impl Fn(PartRef) -> f64) -> super::sections::Turns {
        let id = |t: &Turn| match self.items.get(t.item).map(|it| it.part) {
            Some(PartRef::Part(id)) => Some(id),
            _ => None,
        };
        self.turns(len).iter().filter(|t| t.time == 0).map(|t| (t.start, id(t))).collect()
    }

    /// Item `from` to land before place `to` (in the structure as it is).
    pub fn shift(&mut self, from: usize, to: usize) {
        if from >= self.items.len() {
            return;
        }
        let it = self.items.remove(from);
        let to = if to > from { to - 1 } else { to };
        self.items.insert(to.min(self.items.len()), it);
    }
}

/// Part `part` is gone: its items go too.
pub fn forget(all: &mut [Structure], part: PartRef) {
    all.iter_mut().for_each(|s| s.items.retain(|i| i.part != part));
}

/// A new, empty structure after `all`: "structure 1", "structure 2" …, the first not taken.
pub fn new_structure(all: &[Structure]) -> Structure {
    let name = (1..).map(|n| format!("structure {n}")).find(|n| !all.iter().any(|s| s.name == *n)).unwrap_or_default();
    Structure { id: all.iter().map(|s| s.id).max().unwrap_or(0) + 1, name, items: Vec::new() }
}

/// The items' widths in a room `room` wide, `want` what each would take: that while they fit;
/// else the widest are cut to one width, the others left as they are.
pub fn fit(want: &[f32], room: f32) -> Vec<f32> {
    if want.iter().sum::<f32>() <= room {
        return want.to_vec();
    }
    let mut sorted = want.to_vec();
    sorted.sort_by(f32::total_cmp);
    let (mut left, mut most) = (room.max(0.0), 0.0);
    for (i, w) in sorted.iter().enumerate() {
        most = left / (sorted.len() - i) as f32;
        if *w > most {
            break;
        }
        left -= w;
    }
    want.iter().map(|w| w.min(most)).collect()
}

#[cfg(test)]
mod tests {
    use super::super::sections::Sounding;
    use super::*;

    const A: PartRef = PartRef::Row(1);
    const B: PartRef = PartRef::Part(1);
    const GONE: PartRef = PartRef::Row(9);

    fn it(part: PartRef, times: u32) -> Item {
        Item { part, times }
    }

    fn structure(items: &[Item]) -> Structure {
        Structure { items: items.to_vec(), ..new_structure(&[]) }
    }

    /// Row 1 is 8 beats long, part 1 is 6.
    fn len(p: PartRef) -> f64 {
        match p {
            A => 8.0,
            B => 6.0,
            _ => 0.0,
        }
    }

    #[test]
    fn it_plays_each_part_as_often_as_it_says_in_order_and_goes_round() {
        let s = structure(&[it(A, 2), it(B, 1), it(A, 1)]);
        let turns: Vec<_> = s.turns(len).iter().map(|t| (t.item, t.time, t.start, t.beats)).collect();
        assert_eq!(turns, [(0, 0, 0.0, 8.0), (0, 1, 8.0, 8.0), (1, 0, 16.0, 6.0), (2, 0, 22.0, 8.0)]);
        assert_eq!(s.beats(len), 30.0);
        let at = |b: f64| s.at(b, len).map(|t| (t.item, t.time));
        assert_eq!(
            [at(0.0), at(7.9), at(8.0), at(16.0), at(29.9), at(30.0), at(38.5)],
            [(0, 0), (0, 0), (0, 1), (1, 0), (2, 0), (0, 0), (0, 1)].map(Some)
        );
    }

    #[test]
    fn a_part_that_is_gone_or_empty_takes_no_time() {
        let s = structure(&[it(GONE, 3), it(B, 1), it(GONE, 1)]);
        assert_eq!((s.beats(len), s.at(5.0, len).map(|t| t.item)), (6.0, Some(1)));
        for none in [structure(&[]), structure(&[it(GONE, 2)])] {
            assert_eq!((none.beats(len), none.at(1.0, len)), (0.0, None));
        }
    }

    #[test]
    fn its_steps_are_its_parts_one_after_the_other() {
        let step = |at: f64, root: u8| Step { at, sound: Sounding { pick: None, root, mode: "major".into(), own: None } };
        let part = |p: PartRef| match p {
            A => Some((8.0, vec![step(0.0, 1), step(4.0, 2)])),
            B => Some((6.0, vec![step(0.0, 3)])),
            _ => None,
        };
        let (steps, beats) = structure(&[it(A, 2), it(GONE, 1), it(B, 1)]).steps(part);
        assert_eq!(steps.iter().map(|s| (s.at, s.sound.root)).collect::<Vec<_>>(), [(0.0, 1), (4.0, 2), (8.0, 1), (12.0, 2), (16.0, 3)]);
        assert_eq!(beats, 22.0);
    }

    #[test]
    fn items_move_and_go_with_their_part() {
        let mut s = structure(&[it(A, 1), it(B, 2), it(GONE, 1)]);
        s.shift(0, 3);
        assert_eq!(s.items, [it(B, 2), it(GONE, 1), it(A, 1)]);
        s.shift(2, 0);
        s.shift(7, 0);
        assert_eq!(s.items, [it(A, 1), it(B, 2), it(GONE, 1)]);
        let mut all = vec![s];
        forget(&mut all, B);
        assert_eq!(all[0].items, [it(A, 1), it(GONE, 1)], "row 1 is not part 1");
    }

    #[test]
    fn it_reads_back_and_from_less() {
        let s = structure(&[it(A, 2), it(B, 1)]);
        let text = serde_json::to_string(&s).unwrap();
        assert!(text.contains(r#"{"part":{"row":1},"times":2}"#), "{text}");
        assert_eq!(serde_json::from_str::<Structure>(&text).unwrap(), s);
        let less: Structure =
            serde_json::from_str(r#"{"id":4,"name":"x","items":[{"part":{"part":2}},{"part":{"row":1},"times":0},{"part":{"row":1},"times":4000}]}"#)
                .unwrap();
        assert_eq!(less.items.iter().map(Item::times).collect::<Vec<_>>(), [1, 1, MOST_TIMES]);
        let next = new_structure(&[Structure { name: "structure 1".into(), ..less }]);
        assert_eq!((next.id, next.name.as_str()), (5, "structure 2"));
    }

    #[test]
    fn the_widest_items_give_way_first() {
        assert_eq!(fit(&[50.0, 80.0], 130.0), [50.0, 80.0]);
        assert_eq!(fit(&[50.0, 80.0, 90.0], 170.0), [50.0, 60.0, 60.0]);
        assert_eq!(fit(&[50.0, 80.0, 90.0], 60.0), [20.0; 3]);
        assert!(fit(&[], 60.0).is_empty());
    }
}
