//! The fx tab clicked while it shows: all the chain's effects folded, then all open, then as they
//! were before the first click, and round again. A step that would change nothing is passed over
//! (all of them folded already: the first click opens them). Any other fold or change of the
//! chain in between ends the round; the next click begins one from how the effects are then.

use super::Tangents;
use super::hotspots::{RowKind, row_key};
use crate::model::mix::Channel;
use crate::ui::icons::Icon;

/// The effects shown: each one's slot, and whether it is open.
type Folds = Vec<(usize, bool)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Folded,
    Open,
    AsBefore,
}

/// A round under way: whose effects, how they were before it, and where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Round {
    ch: Channel,
    was: Folds,
    step: Step,
}

impl Round {
    /// The effects as the round has them now.
    fn folds(&self) -> Folds {
        match self.step {
            Step::AsBefore => self.was.clone(),
            step => self.was.iter().map(|(slot, _)| (*slot, step == Step::Open)).collect(),
        }
    }
}

/// The round after a click, `now` the effects shown on `ch`. None: none to fold.
fn next(round: Option<&Round>, ch: Channel, now: &Folds) -> Option<Round> {
    if now.is_empty() {
        return None;
    }
    let begun = round.filter(|r| r.ch == ch && r.step != Step::AsBefore && r.folds() == *now);
    let mut r = begun.cloned().unwrap_or_else(|| Round { ch, was: now.clone(), step: Step::AsBefore });
    for _ in 0..3 {
        r.step = match r.step {
            Step::AsBefore => Step::Folded,
            Step::Folded => Step::Open,
            Step::Open => Step::AsBefore,
        };
        if r.folds() != *now {
            break;
        }
    }
    Some(r)
}

impl Tangents {
    fn fx_folds(&self) -> Folds {
        let ch = self.tab();
        self.chain_shown(ch).iter().map(|fx| (fx.slot, self.fx_shown_open(ch, fx.slot))).collect()
    }

    /// The fx tab clicked while it shows: its effects' next folds.
    pub(super) fn fx_folds_next(&mut self) {
        let ch = self.tab();
        let round = next(self.view.fx_folds.as_ref(), ch, &self.fx_folds());
        if let Some(r) = &round {
            self.view.popup = None;
            self.set_fx_open(ch, &r.folds());
        }
        self.view.fx_folds = round;
    }

    /// The fx tab's icon: its effects all folded, all open, or some.
    pub(super) fn fx_folds_icon(&self) -> Icon {
        let folds = self.fx_folds();
        match folds.iter().filter(|(_, open)| *open).count() {
            0 => Icon::StackFolded,
            n if n == folds.len() => Icon::StackOpen,
            _ => Icon::StackMixed,
        }
    }

    /// Whether the section `key` (see `ui::unfold`) is an effect the round just opened.
    pub(super) fn opened_by_round(&self, key: &str) -> bool {
        let ch = self.tab();
        self.view.fx_folds.as_ref().is_some_and(|r| r.ch == ch)
            && self.chain_shown(ch).into_iter().any(|fx| row_key(&self.chan_key(ch), &RowKind::Fx(fx.slot, fx.plugin)) == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CH: Channel = Channel::Inst(0);

    /// The folds after each of `n` clicks.
    fn clicks(from: &Folds, n: usize) -> Vec<Folds> {
        let (mut round, mut now) = (None, from.clone());
        (0..n)
            .map(|_| {
                round = next(round.as_ref(), CH, &now);
                now = round.as_ref().map_or_else(Vec::new, Round::folds);
                now.clone()
            })
            .collect()
    }

    #[test]
    fn a_round_folds_all_opens_all_and_puts_them_back() {
        let was = vec![(0, true), (2, false)];
        let (folded, open) = (vec![(0, false), (2, false)], vec![(0, true), (2, true)]);
        assert_eq!(clicks(&was, 4), [folded.clone(), open.clone(), was, folded.clone()]);
        // No click without a change: all folded or all open before it, the round has two steps.
        assert_eq!(clicks(&folded, 3), [open.clone(), folded.clone(), open.clone()]);
        assert_eq!(clicks(&open, 3), [folded.clone(), open.clone(), folded]);
        assert_eq!(next(None, CH, &Vec::new()), None);
    }

    #[test]
    fn a_fold_by_hand_in_between_begins_a_new_round() {
        let was = vec![(0, true), (1, false), (2, false)];
        let r = next(None, CH, &was);
        // The last one opened by hand: that is what the third click brings back.
        let now = vec![(0, false), (1, false), (2, true)];
        let r = next(r.as_ref(), CH, &now);
        assert_eq!(r.as_ref().map(Round::folds), Some(vec![(0, false), (1, false), (2, false)]));
        assert_eq!(r.map(|r| r.was), Some(now));
    }
}
