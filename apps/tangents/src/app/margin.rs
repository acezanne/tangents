//! Marquees begun in the margins around the editors (see `ui::margin`): the editors' candidates
//! for a press none of them took, the nearest one's marquee, and which editor follows it.

use super::{Message, Tangents};
use crate::state::{CanvasTool, Editor, Tool};
use crate::ui::margin::Margin;
use std::time::{Duration, Instant};

/// How long a candidate waits for the press to be found in the margin (the same event's
/// messages come at once; an older one was a press something took).
const FRESH: Duration = Duration::from_millis(150);

/// Which editor a margin marquee is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Canvas,
    Roll,
    /// A piano roll instrument's lane (track id).
    Lane(u64),
    /// A drum track's grid (track id).
    Drums(u64),
    /// The events lane (its tooltip only: see `app::events`).
    Events,
}

/// The candidates of the latest press (when, how far, whose, the message that starts its
/// marquee) and the editor whose margin marquee is held.
#[derive(Default)]
pub struct MarginState {
    candidates: Vec<(Instant, f32, Owner, Message)>,
    pub owner: Option<Owner>,
}

impl Tangents {
    /// Editor `owner` did not take a press `dist` from its grid; `start` begins its marquee.
    pub(super) fn margin_candidate(&mut self, owner: Owner, dist: f32, start: Message) {
        let now = Instant::now();
        self.margin.candidates.retain(|c| now.duration_since(c.0) <= FRESH);
        self.margin.candidates.push((now, dist, owner, start));
    }

    /// A press in the margin that nothing took: a marquee on the nearest editor that offered.
    pub(super) fn margin_press(&mut self) -> iced::Task<Message> {
        let now = Instant::now();
        let fresh = std::mem::take(&mut self.margin.candidates).into_iter().filter(|c| now.duration_since(c.0) <= FRESH);
        let Some((_, _, owner, start)) = fresh.min_by(|a, b| a.1.total_cmp(&b.1)) else { return iced::Task::none() };
        self.margin.owner = Some(owner);
        self.dispatch(start)
    }

    /// The button came up: the margin marquee (its editor's release has ended it) is over.
    pub(super) fn margin_release(&mut self) {
        self.margin.owner = None;
    }

    /// Editor `o`'s part in a margin marquee: armed while it selects (the select tool on) and no
    /// margin marquee is held; the owner of the one held.
    pub(super) fn margin_of(&self, o: Owner) -> Margin {
        let selecting = match o {
            Owner::Canvas => self.view.editor == Editor::Canvas && self.view.canvas_tool == CanvasTool::Select,
            Owner::Roll => self.view.editor == Editor::Roll && self.roll_tool() == Tool::Select,
            // The piano roll lanes (on the canvas's screen too: see `roll_tool`).
            Owner::Lane(_) => self.roll_tool() == Tool::Select,
            Owner::Drums(_) => self.drum_selecting(),
            Owner::Events => false,
        };
        Margin { armed: selecting && self.margin.owner.is_none(), owner: self.margin.owner == Some(o), carry: self.carrying() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::roll::tests_support::app;
    use crate::model::notes::NoteKey;
    use crate::model::viewport::GUTTER;
    use crate::ui::piano_roll::RollInput;
    use iced::Point;

    const S: i64 = 240;

    /// An app with four notes on the roll, a step apart (pitches 66 down to 63), the select tool on.
    fn notes() -> Tangents {
        let mut a = app();
        let r = a.studio.action("notes", |s, k| {
            for (i, p) in (63..=66).rev().enumerate() {
                s.add_note(k, &NoteKey { pitch: p, start: i as i64 * S, length: S })?;
            }
            Ok(())
        });
        a.report(r);
        a.sync();
        let _ = a.update(Message::SetTool(Tool::Select));
        a
    }

    #[test]
    fn a_press_in_the_margin_marquees_on_the_nearest_editor() {
        let mut a = notes();
        assert!(a.margin_of(Owner::Roll).armed);
        let v = a.view.roll();
        // Left of the keys, beside pitch 66: clamped onto the grid's left edge (the roll), and
        // farther, the canvas offered too.
        let from = Point::new(GUTTER, v.y_of(66));
        let _ = a.update(Message::Canvas(crate::ui::canvas::CanvasInput::Outside { at: from, dist: 80.0, mods: Default::default() }));
        let _ = a.update(Message::Roll(RollInput::Outside { at: from, dist: 30.0, shift: false }));
        let _ = a.update(Message::MarginPress);
        assert_eq!(a.margin.owner, Some(Owner::Roll));
        assert!(!a.margin_of(Owner::Roll).armed && a.margin_of(Owner::Roll).owner);
        let _ = a.update(Message::Roll(RollInput::Drag { at: Point::new(v.vp.x_of(2 * S) - 4.0, v.y_of(64)), shift: false }));
        let _ = a.update(Message::Roll(RollInput::Release { at: Point::new(v.vp.x_of(2 * S) - 4.0, v.y_of(64)) }));
        let _ = a.update(Message::MarginRelease);
        assert_eq!(a.notes.len(), 4, "{:?}", a.notes);
        let mut got: Vec<u8> = a.view.selection.iter().map(|n| n.pitch).collect();
        got.sort_unstable();
        assert_eq!(got, [65, 66], "the notes it touched");
        assert_eq!(a.margin.owner, None);
        assert!(a.canvas.drag.is_none(), "the canvas was farther");
    }

    #[test]
    fn a_press_something_took_or_the_draw_tool_starts_nothing() {
        let mut a = notes();
        let _ = a.update(Message::Roll(RollInput::Outside { at: Point::new(GUTTER, 100.0), dist: 3.0, shift: false }));
        // A button took that press: no margin press. Later, one with no fresh candidates.
        std::thread::sleep(FRESH + Duration::from_millis(30));
        let _ = a.update(Message::MarginPress);
        assert_eq!(a.margin.owner, None);
        assert!(a.drag.is_none());
        let _ = a.update(Message::SetTool(Tool::Draw));
        assert!(!a.margin_of(Owner::Roll).armed, "only the select tool");
    }

    #[test]
    fn a_drum_grids_candidate_does_not_take_the_focus_until_it_wins() {
        let mut a = notes();
        let t = a.studio.base_drums.0;
        let at = Point::new(GUTTER, 4.0);
        let _ = a.update(Message::OnDrums(t, Box::new(Message::Drums(crate::ui::drums::DrumInput::Outside { at, dist: 5.0, shift: false }))));
        assert_ne!(a.view.focus, crate::state::Focus::Drums);
        let _ = a.update(Message::MarginPress);
        assert_eq!(a.margin.owner, Some(Owner::Drums(t)));
        assert_eq!(a.drum_marquee(), Some((at, at)));
        assert_eq!(a.view.focus, crate::state::Focus::Drums, "won: the grid has the keyboard");
    }
}
