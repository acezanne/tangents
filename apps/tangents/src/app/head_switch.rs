//! The track head's rows under the name and the icon strip, one layout for drum and instrument
//! tracks (so switching between them moves nothing):
//!
//! 1. while "midi out" is on (its toggle at the icon strip's right, see `panel::action_strip`),
//!    its channel and port in one row; off, the row is there, empty and of no height;
//! 2. a three-way switch, **overrides · variance · code pattern**, each segment with an LED lit
//!    while that is active on the track: some global setting overridden (see `settings_view`),
//!    variance on (see `variance`), a code pattern applied (see `pattern`). A press opens that
//!    panel under the switch; again folds it; another segment switches to its panel (one open at
//!    a time, `View::head_open`: the view's, not saved, no undo step). A segment that does not
//!    apply to the track (variance on an instrument, a code pattern on a piano roll instrument)
//!    stays, dim and disabled, its tip saying why, so the switch has one shape;
//! 3. the track's sound: "sound" and its source (see `inst_switch`, `drum_switch`; a drum
//!    track's kits under it).
//!
//! Then the instrument's panels and the effects, as before (see `panel`).

use super::pattern::PatternMsg;
use super::variance::VarianceMsg;
use super::{Message, Tangents};
use crate::model::mix::Channel;
use crate::state::HeadPanel;
use crate::ui::controls::{self, Mark};
use crate::ui::theme;
use crate::ui::theme::Typeset as _;
use iced::widget::{Row, button, column, container, row, space, text};
use iced::advanced::widget::Id;
use iced::{Alignment, Element, Length, Padding};

/// The room between the switch and the panel it opens: a small gap, the panel's corners round
/// as the capsule's ends (a square-topped panel under a capsule's round ends would not join).
const PANEL_GAP: f32 = 6.0;
/// A segment's padding (vertical, horizontal), as the sound switches' options.
const SEG_PAD: [f32; 2] = [2.0, 7.0];
/// The head's rows hang past the inspector's content by an option row's inset at the left and
/// by its inset and a chevron's margin at the right (see `panel::row_edge`): the switch and the
/// panels are brought back to the content's edges.
const TO_CONTENT: Padding = Padding {
    top: 0.0,
    bottom: 0.0,
    left: super::panel::ROW_INSET,
    right: super::panel::ROW_INSET + super::panel::CHEVRON_MARGIN,
};
/// How far `panel::row_edge` pulls the inspector's rows up (into the list's clip).
const ROW_LIFT: f32 = 4.0;
/// The ids of the switch's capsule, of each of its segments and of the open panel's well (what
/// the window's geometry tests measure).
pub const SWITCH_ID: &str = "head.switch";
pub const SEGMENT_ID: &str = "head.segment";
pub const WELL_ID: &str = "head.well";
/// The room between a segment's LED and its word.
const LED_GAP: f32 = 5.0;

/// A segment of the switch, as it shows for a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub panel: HeadPanel,
    /// It applies to this track (else dim and disabled).
    pub fits: bool,
    /// Its LED: active on the track.
    pub active: bool,
    /// Its panel is the one open.
    pub open: bool,
}

/// The segments' words, in order.
pub const LABELS: [(HeadPanel, &str); 3] =
    [(HeadPanel::Overrides, "overrides"), (HeadPanel::Variance, "variance"), (HeadPanel::Pattern, "code pattern")];

/// The message a segment's press sends: the messages that folded the old sections.
fn press(p: HeadPanel) -> Message {
    match p {
        HeadPanel::Overrides => Message::ToggleOverrides,
        HeadPanel::Variance => Message::Variance(VarianceMsg::Fold),
        HeadPanel::Pattern => Message::Pattern(PatternMsg::Toggle),
    }
}

/// A segment's tip: what it is, what its LED says; or why it does not apply.
fn tip(p: HeadPanel, fits: bool, drums: bool) -> &'static str {
    match (p, fits) {
        (HeadPanel::Overrides, _) if drums => "overrides: this track's own grid and shuffle, not the project's. lit: some are its own",
        (HeadPanel::Overrides, _) => "overrides: this track's own key, scale, grid, shuffle and chord part, not the project's. lit: some are its own",
        (HeadPanel::Variance, true) => "variance: the drums vary as they play, around what is written. lit: on",
        (HeadPanel::Variance, false) => "variance: for drum tracks only",
        (HeadPanel::Pattern, true) => "code pattern: the track's notes from a line of code. lit: a pattern is applied",
        (HeadPanel::Pattern, false) => "code pattern: for canvas instruments and drum tracks (a piano roll instrument plays its own notes)",
    }
}

/// A panel's slot: `body` while its segment is open, on the secondary background (a padded
/// well, as the drum pad's, see `theme::secondary_well`) the content's width, just under the
/// switch; else empty and of no height.
fn slot<'a>(s: &Segment, body: Option<Element<'a, Message>>) -> Element<'a, Message> {
    match body.filter(|_| s.open) {
        Some(b) => {
            let well = container(b).padding(theme::WELL_PAD).width(Length::Fill).style(theme::secondary_well(false)).id(Id::new(WELL_ID));
            container(well).padding(Padding { top: PANEL_GAP, ..TO_CONTENT }).width(Length::Fill).into()
        }
        None => container(space()).height(0).width(Length::Fill).into(),
    }
}

impl Tangents {
    /// The inspected track's segments (none but for instrument and drum tracks).
    pub(super) fn head_segments(&self) -> Option<[Segment; 3]> {
        // An arrangement has none of the loop's own switches (see `arrange_doc`).
        if self.arr_scoped() {
            return None;
        }
        let (t, drums) = self.override_track()?;
        let seg =
            |panel: HeadPanel, fits: bool, active: bool| Segment { panel, fits, active: fits && active, open: fits && self.view.head_is(panel) };
        Some([
            seg(HeadPanel::Overrides, true, self.overridden(t, drums)),
            seg(HeadPanel::Variance, drums, drums && self.variance_on(t)),
            seg(HeadPanel::Pattern, self.pattern_fits(t), self.pattern_applied(t)),
        ])
    }

    /// Whether track `t` overrides a setting its "overrides" panel shows: key, scale, grid,
    /// shuffle, its chord part (a drum track: grid and shuffle). (Not `TrackSettings::overrides`,
    /// which also counts what a track keeps elsewhere, such as its midi out.)
    fn overridden(&self, t: soundcraft_engine::model::TrackId, drums: bool) -> bool {
        let s = self.settings_of(t);
        s.grid.is_some() || s.swing.is_some() || (!drums && (s.root.is_some() || s.mode.is_some() || s.chord_role.is_some()))
    }

    /// The three-way switch: one capsule the content's width, its three segments sharing it
    /// equally, an LED and a word in each one's middle.
    fn head_switch(&self, segments: [Segment; 3], drums: bool) -> Element<'_, Message> {
        let mut r = Row::new().align_y(Alignment::Center).width(Length::Fill);
        for (i, (s, (_, label))) in segments.iter().zip(LABELS).enumerate() {
            if i > 0 {
                r = r.push(container(space()).width(1).height(10).style(theme::hairline(theme::line_strong())));
            }
            let words = row![controls::led(s.active, theme::accent(), s.fits), text(label).type_size(theme::CAPTION).wrapping(text::Wrapping::None)]
                .spacing(LED_GAP)
                .align_y(Alignment::Center);
            let b = button(container(words).center_x(Length::Fill))
                .width(Length::Fill)
                .padding(SEG_PAD)
                .style(controls::option_style_mark(s.open, true, Mark::None))
                .on_press_maybe(s.fits.then(|| press(s.panel)));
            let seg = crate::ui::audio_header::tip(b.into(), tip(s.panel, s.fits, drums));
            r = r.push(container(seg).width(Length::Fill).id(Id::new(SEGMENT_ID)));
        }
        let capsule = container(r).padding(1).width(Length::Fill).style(controls::capsule).id(Id::new(SWITCH_ID));
        container(capsule).padding(TO_CONTENT).width(Length::Fill).into()
    }

    /// The panels under the switch: each in a slot of its own, the open one shown, the others
    /// empty and of no height (the tree keeps its shape: the code pattern's editor its state).
    fn head_panels(&self, segments: [Segment; 3]) -> Element<'_, Message> {
        let [o, v, p] = segments;
        let track = self.studio.channel_track(self.tab()).map_or(0, |t| t.0);
        let slot = |s: &Segment, body| super::panel::unfolding(format!("head.{track}.{:?}", s.panel), s.open, slot(s, body));
        column![slot(&o, self.overrides_body()), slot(&v, self.variance_body()), slot(&p, self.pattern_body())].into()
    }

    /// The inspected track's three-way switch alone, the content's width (for the head's right
    /// column in two columns: see `panel::two_column_inspector`); none but for instrument and
    /// drum tracks.
    pub(super) fn head_switch_alone(&self) -> Option<Element<'_, Message>> {
        let drums = matches!(self.tab(), Channel::Drums | Channel::DrumTrack(_));
        let segments = self.head_segments()?;
        let capsule = self.head_switch(segments, drums);
        // (Its padding brings it back from a row's edge; here it is on the content's own.)
        Some(container(capsule).padding(Padding { left: -TO_CONTENT.left, right: -TO_CONTENT.right, ..Padding::ZERO }).into())
    }

    /// The inspected instrument or drum track's rows under the head (see the module's doc); the
    /// switch's slot empty where it is in the head (`switch` false: two columns).
    pub(super) fn track_head(&self, switch: bool) -> Option<Element<'_, Message>> {
        let ch = self.tab();
        if !matches!(ch, Channel::Inst(_) | Channel::Roll(_) | Channel::Drums | Channel::DrumTrack(_)) {
            return None;
        }
        let t = self.studio.channel_track(ch)?;
        let drums = matches!(ch, Channel::Drums | Channel::DrumTrack(_));
        let segments = self.head_segments()?;
        // (Given back the room the inspector's rows are pulled up by, `panel::row_edge`: the
        // first of them, the switch's capsule or the midi out row, whole under the list's top.)
        let switch = if switch { self.head_switch(segments, drums) } else { container(space()).height(0).width(Length::Fill).into() };
        let wire = crate::model::control_panel::Seat { track: t.0, at: crate::model::control_panel::At::Midi };
        let wire = self.midi_of(t).out.then(|| container(self.panel_section(wire, TO_CONTENT)).padding(Padding { top: 6.0, bottom: 8.0, ..Padding::ZERO }));
        let top = column![self.midi_out_detail(t)].push(wire).push(column![switch, self.head_panels(segments)])
            .padding(Padding { top: ROW_LIFT, ..Padding::ZERO });
        Some(top.into())
    }

    /// The inspected instrument or drum track's sound chooser (the instrument switch, the
    /// kit's), first in the sound tab (see `inspector_tabs`).
    pub(super) fn sound_chooser(&self) -> Option<Element<'_, Message>> {
        let ch = self.tab();
        if !matches!(ch, Channel::Inst(_) | Channel::Roll(_) | Channel::Drums | Channel::DrumTrack(_)) {
            return None;
        }
        let t = self.studio.channel_track(ch)?;
        self.head_segments()?;
        Some(if matches!(ch, Channel::Drums | Channel::DrumTrack(_)) { self.drum_switch(t) } else { self.inst_switch(t) })
    }
}

#[cfg(test)]
mod tests;
