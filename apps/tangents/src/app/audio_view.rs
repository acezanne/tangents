//! The audio tracks' views: their headers and lanes (above the drum tracks), the inspector's
//! playback section and summary, and the highlight while a file is dragged over the window.

use super::audio::AudioMsg;
use super::settings::Ov;
use super::{Message, Tangents};
use crate::audio_tracks::AudioTrack;
use crate::model::audio::{self, Mode};
use crate::model::settings::{GRAIN_MS, Keep};
use crate::ui::audio_header::Header;
use crate::ui::audio_lane::{self, AudioLane};
use crate::ui::controls;
use crate::ui::fader::{self, Fader};
use crate::ui::icons::{Icon, icon};
use crate::ui::knob::KnobInput;
use crate::ui::menu::caption;
use crate::ui::theme::{self, TEXT_SM};
use iced::widget::{Column, Row, button, canvas, column, container, row, space, text};
use iced::{Alignment, Border, Element, Length};
use soundcraft_engine::model::TrackId;

fn msg(m: AudioMsg) -> Message {
    Message::Audio(m)
}

impl Tangents {
    /// "loop · 2 bars", "one-shot · 7.3 s".
    fn audio_what(&self, a: &AudioTrack) -> String {
        if a.source.is_none() {
            return "empty".into();
        }
        match a.layout.mode {
            Mode::Loop => format!("loop · {}", audio::bars_text(a.layout.bars)),
            Mode::OneShot => {
                let rate = f64::from(self.studio.engine.session().sample_rate.hz().max(1));
                let secs = a.frames as f64 * a.layout.stretch.unwrap_or_else(|| audio::stretch_for(a.layout.semitones)) / rate;
                let pitch = if a.layout.semitones.abs() < 0.05 { String::new() } else { format!(" · {}", audio::pitch_text(a.layout.semitones)) };
                let stretch = a.layout.stretch.map_or_else(String::new, |s| format!(" · {}", audio::stretch_text(s)));
                format!("one-shot · {secs:.1} s{pitch}{stretch}")
            }
        }
    }

    /// The audio tracks' headers and lanes, top to bottom, and their height together. The first
    /// header has "+ audio".
    pub(super) fn audio_rows(&self, unit: f32) -> (Vec<Element<'_, Message>>, f32) {
        let mut out = Vec::new();
        let mut natural = 0.0;
        for a in &self.audio {
            let t = a.track;
            let folded = self.view.folded_audio.contains(&t.0);
            natural += crate::model::drums::HEADER_H + self.audio_lane_height(a.track, folded);
            let header = Header {
                track: t.0,
                name: self.studio.engine.session().track(t).map_or_else(|| "audio".into(), |x| x.name.to_lowercase()),
                color: crate::ui::theme::track_ink(self.audio_color(t)),
                collapsed: folded,
                what: self.audio_what(a),
                missing: a.missing,
                muted: self.studio.muted(t),
                empty: a.source.is_none(),
                rec_open: self.rec.open == Some(t),
                recording: self.rec.take.as_ref().is_some_and(|k| k.track == t),
                extract: self.extract_open(t.0).then(|| self.extract_panel(t.0)),
            };
            out.push(self.headed(header.view(), unit));
            // The recording helper under the header, over the waveform, as wide as the lane.
            if self.rec.open == Some(t) {
                natural += HELPER_H;
                out.push(self.rec_helper_placed(t, unit));
            }
            out.push(self.audio_lane(a, folded));
        }
        (out, natural)
    }

    fn audio_lane<'a>(&'a self, a: &'a AudioTrack, folded: bool) -> Element<'a, Message> {
        let t = a.track;
        let s = self.studio.engine.session();
        let audio = a.source.and_then(|id| s.pool.get(id)).cloned();
        let tpb = self.studio.ticks_per_bar();
        // The ticks the whole file spans as it plays: a loop's length, or the one-shot's clip.
        let span = match a.layout.mode {
            Mode::Loop => (a.layout.bars * tpb as f64).round() as i64,
            Mode::OneShot => a.clips.first().map_or(0, |c| c.1),
        };
        // A group plays as its first channel (see `crate::multitrack`).
        let first = self.studio.playing_tracks(t).first().copied().unwrap_or(t);
        let locked = self.studio.locked_loops().into_iter().find(|l| l.0 == first).map(|l| l.1);
        let keep = if locked.is_some() { Some(true) } else { self.keep_of(t).map(crate::model::settings::Keep::repeats) };
        // While playing, what the one-shot that keeps on (or the long loop) plays during this
        // pass of the arrangement, on its own clock (as the engine plays it, see
        // `soundcraft_mix::FreeRun`). Stopped: the first pass, drawn as laid out.
        let pass = keep.filter(|_| self.player.is_playing()).and_then(|repeat| {
            let clip = s.track(first)?.clips().iter().find(|c| c.is_audio())?;
            let (_, end) = self.studio.loop_range();
            let n = crate::model::audio::pass_of(self.player.free_position(), self.player.position(), end);
            let free = match locked {
                Some(anchor) => crate::model::audio::Free::Locked { anchor },
                None => crate::model::audio::Free::Cycle { repeat },
            };
            let segs = crate::model::audio::pass_segments(free, clip.start, clip.length, end, n);
            Some(segs.into_iter().map(|(a, b, own)| (self.studio.ticks_at(a), self.studio.ticks_at(b), self.studio.ticks_at(own))).collect())
        });
        // A loop is drawn as whole windows from its phase; its clips may start in its window.
        let parts = if a.layout.mode == Mode::Loop { self.studio.loop_parts(a) } else { a.clips.clone() };
        let offset = if a.layout.mode == Mode::Loop {
            let (from, _) = crate::audio_tracks::window_in(a.layout.window, a.layout.bars);
            (from / a.layout.bars.max(1e-9) * a.frames as f64).round() as i64
        } else {
            0
        };
        let lane = AudioLane {
            audio,
            frames: a.frames,
            clips: parts,
            span,
            offset,
            looped: a.layout.mode == Mode::Loop,
            locked: locked.is_some(),
            onsets: a.source.and_then(|id| self.onsets.get(&id)).map_or(&[], Vec::as_slice),
            color: crate::ui::theme::track_ink(self.audio_color(t)),
            muted: self.studio.muted(t),
            time: self.time_of(t),
            head: self.head(),
            collapsed: folded,
            keep,
            pass,
            caches: self.audio_caches.get(&t),
            stack: self.stacks.get(&t).and_then(|s| s.audio.clone()),
            quiet: self.multi_of(t).map_or_else(Vec::new, |m| crate::multitrack::heard(&m.chans)),
            live: self.live_stack(t),
        };
        // A multitrack take's channel numbers in the gutter, beside their bands (if they fit).
        let labels: Vec<String> = match (&lane.live, &lane.stack) {
            (Some(_), _) => self.rec.take.as_ref().and_then(|k| k.multi.clone()).unwrap_or_default().iter().map(|i| format!("{}", i + 1)).collect(),
            (None, Some(_)) => self.multi_of(t).map(|m| m.chans.iter().map(crate::multitrack::label).collect()).unwrap_or_default(),
            _ => Vec::new(),
        };
        let w = self.view.block(self.studio.total_ticks()).width();
        let h = self.audio_lane_height(t, folded);
        let e: Element<'_, _> = canvas(lane).width(w).height(h).into();
        let e = e.map(move |i| msg(AudioMsg::Lane(t.0, i)));
        let band = (h - 3.0) / labels.len().max(1) as f32;
        if !labels.is_empty() && !folded && band >= 10.0 {
            let mut col = Column::new().padding(iced::Padding { top: 1.5, ..iced::Padding::ZERO });
            for l in labels {
                col = col.push(
                    container(text(l).size(9).color(theme::text_faint()))
                        .width(crate::model::viewport::GUTTER - 8.0)
                        .height(band)
                        .align_x(iced::alignment::Horizontal::Right)
                        .align_y(iced::alignment::Vertical::Center),
                );
            }
            return iced::widget::stack![e, col].into();
        }
        if a.source.is_some() || folded {
            return e;
        }
        // Empty (from the add menu): what it waits for, quietly in the lane.
        let words = container(note("drop an audio file on the window, choose one above, or record")).center_x(w).center_y(h);
        iced::widget::stack![e, words].into()
    }

    /// Audio track `t`'s lane's height: a group's (or a multitrack take's while it records)
    /// grows a little with its channels, so their bands stay readable.
    fn audio_lane_height(&self, t: TrackId, folded: bool) -> f32 {
        let live = self.rec.take.as_ref().filter(|k| k.track == t).and_then(|k| k.multi.as_ref()).map(Vec::len);
        let n = live.or_else(|| self.multi_of(t).map(|g| g.chans.len())).unwrap_or(1);
        audio_lane::stacked_height(folded, n)
    }

    /// Under an audio track's name in the inspector: what it is and its file.
    pub(super) fn audio_summary(&self, t: TrackId) -> Element<'_, Message> {
        let Some(a) = self.audio_of(t) else { return space().into() };
        let mut r = row![caption(self.audio_what(a))].spacing(8).align_y(Alignment::Center);
        if a.missing {
            r = r.push(text("file missing").size(theme::CAPTION).color(theme::mute()));
        }
        r.into()
    }

    /// The inspector's playback section: loop or one-shot; a loop's length in cycles, or a
    /// one-shot's pitch.
    pub(super) fn playback(&self, t: TrackId) -> Element<'_, Message> {
        let Some(a) = self.audio_of(t).filter(|a| a.source.is_some()) else { return space().into() };
        let id = t.0;
        let mode = a.layout.mode;
        let seg = controls::group(
            [Mode::Loop, Mode::OneShot].into_iter().map(|m| (m.label().to_string(), m == mode, Some(msg(AudioMsg::SetMode(id, m))))).collect(),
        );
        let mut body = Column::new().spacing(theme::ITEM_GAP + 2.0);
        body = body.push(row![label("plays as"), seg].spacing(8).align_y(Alignment::Center));
        match mode {
            Mode::Loop => {
                let bars = a.layout.bars;
                let choices = controls::group_padded(
                    audio::LOOP_CHOICES
                        .into_iter()
                        .map(|b| {
                            (
                                if (b - 0.5).abs() < 1e-6 { "½".to_string() } else { format!("{b}") },
                                (b - bars).abs() < 1e-6,
                                Some(msg(AudioMsg::SetBars(id, b))),
                            )
                        })
                        .collect(),
                    [2.0, 7.0],
                );
                let value = controls::stepper(
                    audio::bars_text(bars),
                    56.0,
                    Some(msg(AudioMsg::StepBars(id, false))),
                    Some(msg(AudioMsg::StepBars(id, true))),
                );
                body = body.push(row![label("length"), value].spacing(8).align_y(Alignment::Center));
                body = body.push(row![label("bars"), choices].spacing(8).align_y(Alignment::Center));
                if let Some(part) = self.part_section(t) {
                    body = body.push(part);
                }
                let keep = self.studio.keeps_pitch(t);
                let color = crate::ui::theme::track_ink(self.audio_color(t));
                body = body.push(
                    row![label("tempo"), controls::toggle_in("keep pitch", keep, color, Some(msg(AudioMsg::KeepPitch(id))))]
                        .spacing(8)
                        .align_y(Alignment::Center),
                );
                body = body.push(note(if keep {
                    "fitted to the tempo by a clean time stretch: its pitch stays as recorded. it repeats to the end."
                } else {
                    "fitted to the tempo by speed: its pitch follows the tempo. it repeats to the end."
                }));
                // Transposing (experimental, see `transpose`): only while it keeps its pitch.
                let tr = self.settings_of(t).transpose.unwrap_or_default();
                let on = |m: AudioMsg| keep.then(|| msg(m));
                body = body.push(
                    row![
                        label("transpose"),
                        controls::toggle_in("follow key", keep && tr.follow_key, color, on(AudioMsg::FollowKey(id))),
                        controls::toggle_in("follow chords", keep && tr.follow_chords, color, on(AudioMsg::FollowChords(id))),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
                let pitch = controls::stepper(
                    if tr.pitch == 0 { "0".to_string() } else { format!("{:+}", tr.pitch) },
                    56.0,
                    on(AudioMsg::LoopPitch(id, -1)),
                    on(AudioMsg::LoopPitch(id, 1)),
                );
                body = body.push(row![label("pitch"), pitch].spacing(8).align_y(Alignment::Center));
                if keep {
                    body = body.push(iced::widget::text(self.transpose_note(t)).size(theme::CAPTION).color(theme::text_faint()));
                } else {
                    body = body.push(note("transposing needs keep pitch."));
                }
            }
            Mode::OneShot => {
                let st = a.layout.semitones;
                let value = controls::stepper(audio::pitch_text(st), 56.0, Some(msg(AudioMsg::Pitch(id, -1.0))), Some(msg(AudioMsg::Pitch(id, 1.0))));
                let mut r = row![label("pitch"), value].spacing(8).align_y(Alignment::Center);
                if st.abs() >= 0.05 {
                    r = r.push(controls::action("reset", Some(msg(AudioMsg::PitchReset(id)))));
                }
                body = body.push(r);
                body = body.push(self.time_faders(t));
                let keep = self.keep_of(t);
                let color = crate::ui::theme::track_ink(self.audio_color(t));
                let toggle = |label: &'static str, on: bool, m: Option<Message>| controls::toggle_in(label, on && m.is_some(), color, m);
                let flip = Ov::Keep(if keep.is_some() { None } else { Some(Keep::Repeat) });
                let repeat = keep.map(|k| Message::Override(id, Ov::Keep(Some(if k.repeats() { Keep::Once } else { Keep::Repeat }))));
                let toggles = row![
                    toggle("keep playing", keep.is_some(), Some(Message::Override(id, flip))),
                    toggle("repeat", keep.is_none_or(Keep::repeats), repeat)
                ]
                .spacing(4);
                body = body.push(row![label("loop wraps"), toggles].spacing(8).align_y(Alignment::Center));
                if self.settings_of(t).stretch.is_some() {
                    body = body.push(note("stretched in grains, the 90s sampler way: pitch leaves its length alone. long stretches stutter and buzz at the grain rate. double-click stretch for plain speed again."));
                }
                body = body.push(note(match keep {
                    None if self.settings_of(t).stretch.is_some() => "plays once, off the grid, starting again with every loop. drag it along time; alt places it freely.",
                    None => "plays once at its own speed, off the grid, starting again with every loop. pitch changes its speed too: higher is shorter. drag it along time; alt places it freely.",
                    Some(Keep::Repeat) => "keeps playing through the loop on its own clock, and starts again at its own end. stop and play to start it over.",
                    Some(Keep::Once) => "keeps playing through the loop on its own clock, once; then silent until playback starts again.",
                }));
            }
        }
        column![caption("playback"), body].spacing(theme::ITEM_GAP).width(Length::Fill).into()
    }

    /// A one-shot's time stretch: its length (25 to 800 %; off: vari-speed) and grain (5 to
    /// 120 ms), as two faders.
    fn time_faders(&self, t: TrackId) -> Element<'_, Message> {
        let s = self.settings_of(t);
        let on = s.stretch.is_some();
        let color = crate::ui::theme::track_ink(self.audio_color(t));
        let mut stretch = Fader::new(audio::stretch_travel(s.stretch.unwrap_or(1.0)), s.stretch.map_or_else(|| "off".into(), audio::stretch_text));
        stretch.origin = audio::stretch_travel(1.0);
        stretch.label = Some("stretch".into());
        stretch.dim = !on;
        let ms = s.grain.unwrap_or(GRAIN_MS);
        let mut grain = Fader::new(audio::grain_travel(ms), audio::grain_text(ms));
        grain.label = Some("grain".into());
        grain.dim = !on;
        let mut faders = Row::new().spacing(6);
        for (mut f, m) in [(stretch, AudioMsg::Stretch as fn(u64, KnobInput) -> AudioMsg), (grain, AudioMsg::Grain)] {
            (f.color, f.width, f.height) = (color, 52.0, 90.0);
            let id = t.0;
            faders = faders.push(fader::view(f, move |i| msg(m(id, i))));
        }
        row![label("time"), faders].spacing(8).align_y(Alignment::Start).into()
    }

    /// While a file is over the window: a thin luminous frame and a quiet line.
    pub(super) fn drop_highlight(&self) -> Option<Element<'_, Message>> {
        if !self.drop_hover {
            return None;
        }
        let ink = theme::audio(self.audio.len());
        let words = column![
            text("drop audio to add a track").size(theme::TEXT_MD).font(theme::WORDMARK).color(ink),
            text("loops fit the tempo · longer files play once · midi files become notes").size(theme::CAPTION).color(theme::text_dim())
        ]
        .spacing(6)
        .align_x(Alignment::Center);
        let words = container(words).padding([18, 28]).style(theme::popover);
        let frame = container(container(words).center(Length::Fill)).width(Length::Fill).height(Length::Fill).style(move |_| container::Style {
            // A veil of deep space over the window, so the words read over the lanes.
            background: Some(iced::Color { r: 0.02, g: 0.02, b: 0.06, a: 0.62 }.into()),
            border: Border { color: theme::fade(ink, 0.55), width: 1.0, radius: 14.0.into() },
            ..container::Style::default()
        });
        Some(container(frame).padding(theme::OUTER + 4.0).width(Length::Fill).height(Length::Fill).into())
    }
}

/// The recording helper's height: two rows, the countdown or progress bar under them.
pub const HELPER_H: f32 = 2.0 * HELPER_ROW_H + HELPER_GAP + 2.0 * HELPER_PAD + HELPER_BAR;
pub(super) const HELPER_ROW_H: f32 = 24.0;
pub(super) const HELPER_GAP: f32 = 6.0;
pub(super) const HELPER_PAD: f32 = 6.0;
/// The bar and the room over it.
const HELPER_BAR: f32 = 2.0 + 5.0;
/// The least the helper's rows need; a lane narrower than this lends the helper its tail.
const HELPER_MIN_W: f32 = 600.0;

/// The helper's left inset and width under a header `unit` wide: from the lane's left edge
/// (the gutter's end) to its right edge, as the waveform; wider only as far as the tail allows
/// when the lane is too short for the rows.
pub fn helper_span(unit: f32) -> (f32, f32) {
    let lane = (unit - crate::model::viewport::GUTTER).max(0.0);
    (crate::model::viewport::GUTTER, lane.max(HELPER_MIN_W.min(lane + crate::model::viewport::TAIL)))
}

impl Tangents {
    /// The helper set where the waveform lane is (see [`helper_span`]), the row as wide as a
    /// header's.
    fn rec_helper_placed(&self, t: TrackId, unit: f32) -> Element<'_, Message> {
        let (left, w) = helper_span(unit);
        let rest = (unit + crate::model::viewport::TAIL - left - w).max(0.0);
        row![space().width(left), container(self.rec_helper(t)).width(w), space().width(rest)].into()
    }

    /// The recording helper of audio track `t`, two rows: the input (channel, mono or stereo,
    /// the gain lying down with its meter, monitoring, the click), then the take (bars to wait,
    /// bars to record or until stopped, start) with a quiet note or the take's words at the
    /// end. Under them a thin bar: the count-in filling from mint to orange, then the take in
    /// red.
    fn rec_helper(&self, t: TrackId) -> Element<'_, Message> {
        use super::record::RecMsg as R;
        let id = t.0;
        let rec = self.rec_of(t);
        let busy = self.rec.take.is_some();
        let m = |r: R| Message::Rec(r);
        let color = crate::ui::theme::track_ink(self.audio_color(t));
        let toggle = |label: &'static str, on: bool, r: R| controls::toggle_in(label, on, color, Some(m(r)));
        let n = self.input_channels();
        let input = controls::stepper(super::record::inputs_text(&rec, n), 46.0, Some(m(R::Channel(id, false))), Some(m(R::Channel(id, true))));
        let channels = controls::group(vec![
            ("mono".into(), !rec.stereo, (rec.stereo).then(|| m(R::Stereo(id)))),
            ("stereo".into(), rec.stereo, (!rec.stereo).then(|| m(R::Stereo(id)))),
        ]);
        let mut gain = Fader::new(
            ((rec.gain_db - super::record::GAIN_RANGE.0) / (super::record::GAIN_RANGE.1 - super::record::GAIN_RANGE.0)) as f32,
            format!("{:+.0} db", rec.gain_db),
        );
        (gain.origin, gain.color, gain.width, gain.height, gain.horizontal) = (0.5, crate::ui::theme::track_ink(self.audio_color(t)), 112.0, HELPER_ROW_H, true);
        gain.meter = Some(self.rec.meter);
        let gain = row![
            fader::view(gain, move |i| Message::Rec(R::Gain(id, i))),
            container(text(format!("{:+.0} db", rec.gain_db)).size(theme::CAPTION).color(theme::text_dim())).width(38)
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        let monitor = row![toggle("monitor", rec.monitor, R::Monitor(id)), toggle("click", rec.click, R::Click(id))].spacing(2);
        let wait = row![
            label("wait"),
            controls::stepper(audio::bars_text(f64::from(rec.wait)), 46.0, Some(m(R::Wait(id, false))), Some(m(R::Wait(id, true))))
        ]
        .align_y(Alignment::Center);
        // How long: a fixed length (its stepper) or until stopped, one of the two.
        let fixed = rec.bars.is_some();
        let how = controls::group(vec![
            ("bars".into(), fixed, (!fixed).then(|| m(R::UntilStopped(id)))),
            ("until stopped".into(), !fixed, fixed.then(|| m(R::UntilStopped(id)))),
        ]);
        let mut record = row![text("record").size(TEXT_SM).color(theme::text_dim()), how].spacing(6).align_y(Alignment::Center);
        if let Some(b) = rec.bars {
            record = record.push(controls::stepper(audio::bars_text(f64::from(b)), 46.0, Some(m(R::Bars(id, false))), Some(m(R::Bars(id, true)))));
        }
        let start = button(
            row![icon(Icon::Record, 12.0, theme::rec()), text(if busy { "recording" } else { "start" }).size(theme::CAPTION)]
                .spacing(6)
                .align_y(Alignment::Center),
        )
        .padding([2, 10])
        .style(theme::pill_primary);
        let start = if busy { start } else { start.on_press(m(R::Start(id))) };
        // The words at the end of the take's row: the take's, else the last note, else a hint.
        let status = self.take_status();
        let words = match &status {
            Some((w, _)) => text(w.clone()).size(theme::CAPTION).color(theme::text()),
            None => text(self.rec.note.clone().unwrap_or_else(|| "space stops a take · esc cancels".into()))
                .size(theme::CAPTION)
                .color(theme::text_faint()),
        };
        let words = container(words.wrapping(text::Wrapping::None)).width(Length::Fill).clip(true);
        let multi = toggle("multi", rec.multi, R::Multi(id));
        // Multitrack: the input channels to pick instead of one (or a pair).
        let first = if rec.multi {
            row![label("input"), self.picks_row(t, &rec, color), multi, gain, monitor]
        } else {
            row![label("input"), input, channels, multi, gain, monitor]
        };
        let first = first.spacing(8).align_y(Alignment::Center).height(HELPER_ROW_H);
        let second = row![wait, record, start, words].spacing(12).align_y(Alignment::Center).height(HELPER_ROW_H);
        let bar = progress_bar(status.map(|s| s.1));
        let body = column![first, second, bar].spacing(HELPER_GAP).padding([HELPER_PAD, 10.0]).width(Length::Fill);
        container(body).height(HELPER_H).width(Length::Fill).clip(true).style(theme::card).into()
    }
}

impl Tangents {
    /// The multitrack picks: a small toggle per input channel ("1", "2", ...), lit when picked,
    /// a hairline under its number showing what comes in.
    fn picks_row(&self, t: TrackId, rec: &crate::model::settings::Rec, color: iced::Color) -> Element<'_, Message> {
        use super::record::RecMsg as R;
        let n = self.input_channels().min(crate::multitrack::MAX_PICKS);
        let mut r = Row::new().spacing(1).align_y(Alignment::Center);
        for i in 0..n {
            let on = rec.picks & (1 << i) != 0;
            let level = self.rec.chan_levels.get(i).copied().flatten().map_or(0.0, crate::model::mix::db_to_pos);
            let lit = (level * 1000.0).round() as u16;
            let meter = row![
                container(space()).width(Length::FillPortion(lit.max(1))).height(1.5).style(theme::hairline(if lit > 0 {
                    color
                } else {
                    theme::line()
                })),
                container(space()).width(Length::FillPortion(1000u16.saturating_sub(lit).max(1))).height(1.5).style(theme::hairline(theme::line()))
            ];
            let words = text(format!("{}", i + 1)).size(theme::CAPTION).color(if on { theme::text() } else { theme::text_faint() });
            let body = column![container(words).center_x(Length::Fill), meter].spacing(1).width(Length::Fill);
            r = r.push(button(body).width(20).padding([1, 2]).style(controls::option_style(on)).on_press(Message::Rec(R::Pick(t.0, i))));
        }
        container(r).padding(1).style(controls::capsule).into()
    }
}

/// The colour and fill of the helper's bar: counting in, mint turning to orange as the take
/// nears, filling as the wait passes; recording, red, filling over a fixed length (whole when it
/// runs until stopped); nothing else, no bar.
pub fn bar_look(p: Option<super::record::Progress>) -> Option<(iced::Color, f32)> {
    use super::record::Progress;
    match p? {
        Progress::Waiting(t) => Some((theme::countdown(t), t)),
        Progress::Recording(Some(t)) => Some((theme::rec(), t)),
        Progress::Recording(None) => Some((theme::rec(), 1.0)),
    }
}

pub(super) fn progress_bar<'a>(p: Option<super::record::Progress>) -> Element<'a, Message> {
    let Some((color, t)) = bar_look(p) else { return space().height(2).into() };
    let lit = (t * 1000.0).round() as u16;
    row![
        container(space()).width(Length::FillPortion(lit.max(1))).height(2).style(theme::hairline(color)),
        container(space()).width(Length::FillPortion(1000u16.saturating_sub(lit).max(1))).height(2).style(theme::hairline(theme::line()))
    ]
    .into()
}

pub(super) fn label<'a>(s: &'static str) -> Element<'a, Message> {
    container(text(s).size(TEXT_SM).color(theme::text_dim())).width(64).into()
}

pub(super) fn note<'a>(s: &'static str) -> Element<'a, Message> {
    text(s).size(theme::CAPTION).color(theme::text_faint()).into()
}

#[cfg(test)]
mod helper_tests {
    use super::{HELPER_H, bar_look, helper_span};
    use crate::app::record::Progress;
    use crate::model::viewport::{GUTTER, TAIL};
    use crate::ui::theme;

    #[test]
    fn the_helper_lines_up_with_the_waveform_and_is_two_rows_tall() {
        // A long lane: exactly the lane's span (the gutter's end to the lane's right edge).
        assert_eq!(helper_span(GUTTER + 1200.0), (GUTTER, 1200.0));
        // A short one lends the helper its tail, no more.
        assert_eq!(helper_span(GUTTER + 300.0), (GUTTER, 300.0 + TAIL));
    }

    // Two rows and the bar, no third row.
    const _: () = assert!(HELPER_H < 80.0);

    #[test]
    fn the_bar_counts_in_from_mint_to_orange_then_records_in_red() {
        assert_eq!(bar_look(None), None);
        assert_eq!(bar_look(Some(Progress::Waiting(0.0))), Some((theme::countdown(0.0), 0.0)));
        assert_eq!(bar_look(Some(Progress::Recording(Some(0.25)))), Some((theme::rec(), 0.25)));
        assert_eq!(bar_look(Some(Progress::Recording(None))), Some((theme::rec(), 1.0)), "until stopped: whole");
    }
}
