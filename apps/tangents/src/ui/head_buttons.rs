//! The track headers' record, mute and solo (the piano roll's, the drums', the audio tracks'):
//! record is the toolbar's record button, smaller (`toolbar::rec_button`: idle, armed while its
//! recording helper is open, recording while a take is on its way), always directly left of
//! solo and mute; these are the rings the canvas list's margin uses ([`controls::ring`]), the
//! mixer's own. From the right a header has mute, solo, record, duplicate and delete, then
//! what else it has; all but mute and solo show under the pointer (see `app::track_heads`).
//!
//! The record button's idle ring is white at rest and dims under the pointer (the toolbar's
//! does the opposite). Its hit is [`REC_HIT`] square round the [`REC_D`] button.

use crate::app::Message;
use crate::ui::controls;
use crate::ui::icons::Icon;
use crate::ui::menu;
use crate::ui::theme::{self, Typeset as _};
use crate::ui::toolbar::{Lamp, rec_button_with};
use iced::widget::{button, container, mouse_area, row, text, tooltip};
use iced::{Alignment, Element, Length};

/// The header record button's side (before: 18), and its hit, as large as the button was.
pub const REC_D: f32 = 15.0;
pub const REC_HIT: f32 = 18.0;
/// The id of a header's record button's hit (what the tests measure).
pub const REC_ID: &str = "head.rec";
/// A mute or solo cell: its width and height (the hit), the ring centred in it.
pub const CELL_W: f32 = 16.0;
pub const CELL_H: f32 = 20.0;
/// The id of a header's mute or solo cell (what the tests measure).
pub const CELL_ID: &str = "head.cell";
/// The ids of a header's delete and duplicate buttons (what the tests measure).
pub const DELETE_ID: &str = "head.delete";
pub const DUPLICATE_ID: &str = "head.duplicate";

/// The lamp of a header's record button: recording while a take is on its way, armed while its
/// helper is open.
pub fn lamp(open: bool, recording: bool) -> Lamp {
    if recording {
        Lamp::Recording
    } else if open {
        Lamp::Armed
    } else {
        Lamp::Off
    }
}

fn tipped<'a>(e: Element<'a, Message>, s: &'static str) -> Element<'a, Message> {
    let tip = container(text(s).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
    tooltip(e, tip, tooltip::Position::Top).gap(4).into()
}

/// A header's line: what it says and its other controls (`rest`), then its record button and its
/// solo and mute, which keep their room in a narrow header; `rest` gives way.
pub fn line<'a>(rest: iced::widget::Row<'a, Message>, rec: Element<'a, Message>, solo_mute: Element<'a, Message>) -> iced::widget::Row<'a, Message> {
    row![container(rest).width(Length::Fill), rec, solo_mute].spacing(8).align_y(Alignment::Center)
}

/// How strongly a header's record button shows, its other controls at `strength`: whole while its
/// helper is `open` or it is `recording`.
pub fn rec_strength(strength: f32, open: bool, recording: bool) -> f32 {
    if open || recording { 1.0 } else { strength }
}

/// A header's record button (its helper `open`, `recording`), its tip over it. Steady: the
/// header has no frames of its own to blink with.
pub fn rec<'a>(open: bool, recording: bool, press: Message, tip: &'static str) -> Element<'a, Message> {
    let b = rec_button_with(lamp(open, recording), 1.0, press.clone(), REC_D, true);
    // A press round the button, inside the hit, is its press too.
    let hit = mouse_area(container(b).center(REC_HIT)).on_press(press).interaction(iced::mouse::Interaction::Pointer);
    tipped(container(hit).id(iced::advanced::widget::Id::new(REC_ID)).into(), tip)
}

/// Delete (where the track can go) and duplicate, left of record.
pub fn delete_duplicate<'a>(delete: Option<(Message, &'static str)>, duplicate: Message) -> Element<'a, Message> {
    let mut r = row![].spacing(6).align_y(Alignment::Center);
    if let Some((press, tip)) = delete {
        let bin = container(menu::icon_button(Icon::Trash, 13.0, Some(press), false)).id(iced::advanced::widget::Id::new(DELETE_ID));
        r = r.push(tipped(bin.into(), tip));
    }
    let copy = container(menu::icon_button(Icon::Duplicate, 13.0, Some(duplicate), false)).id(iced::advanced::widget::Id::new(DUPLICATE_ID));
    r.push(tipped(copy.into(), "duplicate track")).into()
}

fn cell<'a>(on: bool, color: iced::Color, press: Message, tip: &'static str) -> Element<'a, Message> {
    let b = button(container(controls::ring(on, color)).center(Length::Fill))
        .width(CELL_W)
        .height(CELL_H)
        .padding(0)
        .style(theme::icon_button(false))
        .on_press(press);
    tipped(container(b).id(iced::advanced::widget::Id::new(CELL_ID)).into(), tip)
}

/// Solo then mute, the header's last.
pub fn solo_mute<'a>(muted: bool, soloed: bool, mute: Message, solo: Message) -> Element<'a, Message> {
    row![cell(soloed, theme::solo(), solo, "solo"), cell(muted, theme::mute(), mute, "mute")].spacing(0).align_y(Alignment::Center).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Tangents;
    use crate::app::mixer::MixMsg;
    use crate::model::mix::Channel;
    use iced::advanced::widget::{Id, Operation};

    #[test]
    fn the_lamp_is_idle_armed_while_the_helper_is_open_and_recording_while_a_take_runs() {
        assert_eq!(lamp(false, false), Lamp::Off);
        assert_eq!(lamp(true, false), Lamp::Armed);
        assert_eq!(lamp(true, true), Lamp::Recording);
        assert_eq!(lamp(false, true), Lamp::Recording);
    }

    /// The headers' mute and solo cells, in the window: each press is the mixer's own (solo on
    /// the channel the mixer and the inspector solo), and its state is theirs.
    #[test]
    fn in_the_window_the_headers_mute_and_solo_are_the_mixers() {
        struct Cells(Vec<iced::Rectangle>);
        impl Operation for Cells {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
                if id == Some(&Id::new(CELL_ID)) {
                    self.0.push(bounds);
                }
            }
        }
        let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        l.step("size=1440x900").unwrap();
        let _ = l.app.update(Message::AddRollTrack);
        l.settle(&[]);
        let mut c = Cells(Vec::new());
        l.operate(&mut c);
        // A piano roll's header and the drums': solo then mute each, side by side.
        assert!(c.0.len() >= 4 && c.0.len().is_multiple_of(2), "{:?}", c.0);
        // Top to bottom: the piano roll's header, then the drums'.
        let channels = [l.app.studio.roll_channels()[0], Channel::Drums];
        for (pair, ch) in c.0.chunks(2).zip(channels) {
            let [solo, mute] = pair else { panic!("{ch:?}: solo and mute, a pair") };
            assert!((mute.x - (solo.x + solo.width)).abs() <= 0.01 && (solo.y - mute.y).abs() <= 0.01, "{ch:?}: mute beside solo");
            let t = l.app.studio.channel_track(ch).expect("its track");
            assert!(!l.app.studio.soloed(t) && !l.app.studio.muted(t));
            l.step(&format!("click={},{}", solo.center_x(), solo.center_y())).unwrap();
            assert!(l.app.studio.soloed(t), "{ch:?}: soloed, the mixer's solo");
            // The mixer's own solo turns it off again: one state.
            let _ = l.app.update(Message::Mix(MixMsg::Solo(ch)));
            assert!(!l.app.studio.soloed(t), "{ch:?}: the mixer's press undoes the header's");
            l.step(&format!("click={},{}", mute.center_x(), mute.center_y())).unwrap();
            assert!(l.app.studio.muted(t), "{ch:?}: muted");
        }
    }

    /// In the window: in the piano roll's, the drums' and an audio track's header, record is
    /// directly left of solo (then mute), its hit as large as before, on their line.
    #[test]
    fn record_is_directly_left_of_solo_and_mute_in_every_header() {
        struct Found(Vec<iced::Rectangle>, Vec<iced::Rectangle>);
        impl Operation for Found {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
                if id == Some(&Id::new(REC_ID)) {
                    self.0.push(bounds);
                } else if id == Some(&Id::new(CELL_ID)) {
                    self.1.push(bounds);
                }
            }
        }
        const { assert!(REC_D < 18.0 && REC_HIT >= 18.0) };
        let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        l.step("size=1440x900").unwrap();
        let _ = l.app.update(Message::AddRollTrack);
        l.step("msg=rec").unwrap();
        l.settle(&[]);
        let mut f = Found(Vec::new(), Vec::new());
        l.operate(&mut f);
        assert!(f.0.len() >= 3, "a piano roll's, the drums' and the audio track's: {:?}", f.0);
        for rec in &f.0 {
            assert!(rec.width >= 18.0 - 0.01 && rec.height >= 18.0 - 0.01, "the hit: {rec:?}");
            // Its header's solo: the nearest cell on its line to the right.
            let solo =
                f.1.iter().filter(|c| (c.center_y() - rec.center_y()).abs() <= 1.0 && c.x >= rec.x + rec.width).min_by(|a, b| a.x.total_cmp(&b.x));
            let solo = solo.unwrap_or_else(|| panic!("solo right of {rec:?}: {:?}", f.1));
            let gap = solo.x - (rec.x + rec.width);
            assert!((0.0..=8.5).contains(&gap), "directly left: {rec:?} {solo:?}");
        }
    }
}
