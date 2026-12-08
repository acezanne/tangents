//! The audio tracks' views: their headers and lanes (above the drum tracks), the inspector's
//! playback section and summary, and the highlight while a file is dragged over the window.

use super::audio::AudioMsg;
use super::settings::Ov;
use super::{Message, Tangents};
use crate::model::settings::{GRAIN_MS, Keep};
use crate::audio_tracks::AudioTrack;
use crate::model::audio::{self, Mode};
use crate::ui::audio_header::Header;
use crate::ui::audio_lane::{self, AudioLane};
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
            natural += crate::model::drums::HEADER_H + audio_lane::height(folded);
            let header = Header {
                track: t.0,
                name: self.studio.engine.session().track(t).map_or_else(|| "audio".into(), |x| x.name.to_lowercase()),
                color: self.audio_color(t),
                collapsed: folded,
                what: self.audio_what(a),
                missing: a.missing,
                muted: self.studio.muted(t),
                empty: a.source.is_none(),
                rec_open: self.rec.open == Some(t),
                recording: self.rec.take.as_ref().is_some_and(|k| k.track == t),
            };
            out.push(self.headed(header.view(), unit));
            out.push(self.audio_lane(a, folded));
            if self.rec.open == Some(t) {
                natural += HELPER_H;
                out.push(self.headed(self.rec_helper(t), unit));
            }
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
        let locked = self.studio.locked_loops().into_iter().find(|l| l.0 == t).map(|l| l.1);
        let keep = if locked.is_some() { Some(true) } else { self.keep_of(t).map(crate::model::settings::Keep::repeats) };
        // While playing, where the one-shot that keeps on (or the long loop) sounds now: its own
        // clock, folded into its region (as the engine plays it, see `soundcraft_mix::FreeRun`).
        let sounding = keep.filter(|_| self.player.is_playing()).and_then(|repeat| {
            let clip = s.track(t)?.clips().iter().find(|c| c.is_audio())?;
            let (at, _) = match locked {
                Some(anchor) => soundcraft_mix::locked_at(clip.start, clip.length, anchor, self.player.free_position(), 1),
                None => soundcraft_mix::cycle_at(clip.start, clip.length, self.player.free_position(), 1, repeat),
            };
            // A long loop's windows are drawn from its anchor (`Studio::loop_parts`): the same
            // place in the first one that reaches into the arrangement.
            at.map(|p| match locked {
                Some(_) => {
                    let first = self.studio.loop_parts(a).first().map_or(0, |w| w.0);
                    let len = self.studio.ticks_at(clip.length);
                    let x = first + self.studio.ticks_at(p - clip.start);
                    if x < 0 { x + len } else { x }
                }
                None => self.studio.ticks_at(p),
            })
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
            color: self.audio_color(t),
            muted: self.studio.muted(t),
            time: self.time_of(t),
            head: self.head(),
            collapsed: folded,
            keep,
            sounding,
            caches: self.audio_caches.get(&t),
        };
        let w = self.view.block(self.studio.total_ticks()).width();
        let h = audio_lane::height(folded);
        let e: Element<'_, _> = canvas(lane).width(w).height(h).into();
        let e = e.map(move |i| msg(AudioMsg::Lane(t.0, i)));
        if a.source.is_some() || folded {
            return e;
        }
        // Empty (from the add menu): what it waits for, quietly in the lane.
        let words = container(note("drop an audio file on the window, choose one above, or record")).center_x(w).center_y(h);
        iced::widget::stack![e, words].into()
    }

    /// Under an audio track's name in the inspector: what it is and its file.
    pub(super) fn audio_summary(&self, t: TrackId) -> Element<'_, Message> {
        let Some(a) = self.audio_of(t) else { return space().into() };
        let mut r = row![caption(self.audio_what(a))].spacing(8).align_y(Alignment::Center);
        if a.missing {
            r = r.push(text("file missing").size(theme::CAPTION).color(theme::MUTE));
        }
        r.into()
    }

    /// The inspector's playback section: loop or one-shot; a loop's length in cycles, or a
    /// one-shot's pitch.
    pub(super) fn playback(&self, t: TrackId) -> Element<'_, Message> {
        let Some(a) = self.audio_of(t).filter(|a| a.source.is_some()) else { return space().into() };
        let id = t.0;
        let mode = a.layout.mode;
        let mut seg = Row::new().spacing(2).padding(2);
        for m in [Mode::Loop, Mode::OneShot] {
            seg = seg.push(button(text(m.label()).size(theme::CAPTION)).padding([3, 12]).style(theme::segment(m == mode)).on_press(msg(AudioMsg::SetMode(id, m))));
        }
        let mut body = Column::new().spacing(theme::ITEM_GAP + 2.0);
        body = body.push(row![label("plays as"), container(seg).style(theme::segments)].spacing(8).align_y(Alignment::Center));
        let step = |m: AudioMsg, i: Icon| {
            button(container(icon(i, 11.0, theme::TEXT_DIM)).center(Length::Fill)).width(22).height(22).padding(0).style(theme::icon_button(false)).on_press(msg(m))
        };
        match mode {
            Mode::Loop => {
                let bars = a.layout.bars;
                let mut choices = Row::new().spacing(2).padding(2);
                for b in audio::LOOP_CHOICES {
                    let text_of = if (b - 0.5).abs() < 1e-6 { "½".to_string() } else { format!("{b}") };
                    choices = choices.push(button(text(text_of).size(theme::CAPTION)).padding([3, 9]).style(theme::segment((b - bars).abs() < 1e-6)).on_press(msg(AudioMsg::SetBars(id, b))));
                }
                let value = row![
                    step(AudioMsg::StepBars(id, false), Icon::ChevronLeft),
                    container(text(audio::bars_text(bars)).size(TEXT_SM)).width(62).center_x(62),
                    step(AudioMsg::StepBars(id, true), Icon::ChevronRight)
                ]
                .align_y(Alignment::Center);
                body = body.push(row![label("length"), value].spacing(8).align_y(Alignment::Center));
                body = body.push(row![label("bars"), container(choices).style(theme::segments)].spacing(8).align_y(Alignment::Center));
                body = body.push(self.window_rows(a));
                body = body.push(note("fitted to the tempo by speed: its pitch follows the tempo. it repeats to the end."));
            }
            Mode::OneShot => {
                let st = a.layout.semitones;
                let value = row![
                    step(AudioMsg::Pitch(id, -1.0), Icon::ChevronLeft),
                    container(text(audio::pitch_text(st)).size(TEXT_SM)).width(62).center_x(62),
                    step(AudioMsg::Pitch(id, 1.0), Icon::ChevronRight)
                ]
                .align_y(Alignment::Center);
                let mut r = row![label("pitch"), value].spacing(8).align_y(Alignment::Center);
                if st.abs() >= 0.05 {
                    r = r.push(button(text("reset").size(theme::CAPTION)).padding([2, 8]).style(theme::pill).on_press(msg(AudioMsg::PitchReset(id))));
                }
                body = body.push(r);
                body = body.push(self.time_faders(t));
                let keep = self.keep_of(t);
                let toggle = |label: &'static str, on: bool, m: Option<Message>| {
                    let live = m.is_some();
                    let b = button(text(label).size(theme::CAPTION).color(if live { theme::TEXT } else { theme::TEXT_FAINT }))
                        .padding([3, 10])
                        .style(theme::segment(on && live));
                    match m {
                        Some(m) => b.on_press(m),
                        None => b,
                    }
                };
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
        container(column![caption("playback"), body].spacing(theme::ITEM_GAP)).padding(theme::CARD_PAD).width(Length::Fill).style(theme::card).into()
    }

    /// A loop's window into its file: the whole file faint, the window lit; its length and where
    /// it sits, a bar at a time.
    fn window_rows<'a>(&'a self, a: &'a AudioTrack) -> Element<'a, Message> {
        use super::audio::WindowStep as W;
        let id = a.track.0;
        let whole = a.layout.bars;
        let (from, bars) = crate::audio_tracks::window_in(a.layout.window, whole);
        let step = |m: W, i: Icon, on: bool| {
            let b = button(container(icon(i, 11.0, if on { theme::TEXT_DIM } else { theme::TEXT_FAINT })).center(Length::Fill)).width(22).height(22).padding(0).style(theme::icon_button(false));
            if on { b.on_press(msg(AudioMsg::Window(id, m))) } else { b }
        };
        let audio = a.source.and_then(|s| self.studio.engine.session().pool.get(s)).cloned();
        let overview = crate::ui::take_overview::Overview { audio, window: (from / whole.max(1e-9), bars / whole.max(1e-9)), bars: whole, color: self.audio_color(a.track) };
        let strip: Element<'_, Message> = canvas(overview).width(Length::Fill).height(26).into();
        let length = row![
            step(W::Shorter, Icon::ChevronLeft, bars > 0.5 + 1e-9),
            container(text(audio::bars_text(bars)).size(TEXT_SM)).width(62).center_x(62),
            step(W::Longer, Icon::ChevronRight, bars < whole - 1e-9)
        ]
        .align_y(Alignment::Center);
        let place = row![
            step(W::Earlier, Icon::ChevronLeft, from > 1e-9),
            container(text(format!("bar {}", (from + 1.0).floor())).size(TEXT_SM)).width(62).center_x(62),
            step(W::Later, Icon::ChevronRight, from + bars < whole - 1e-9)
        ]
        .align_y(Alignment::Center);
        let mut r = row![label("plays"), length, place].spacing(8).align_y(Alignment::Center);
        if a.layout.window.is_some() {
            r = r.push(button(text("whole").size(theme::CAPTION)).padding([2, 8]).style(theme::pill).on_press(msg(AudioMsg::Window(id, W::Whole))));
        }
        column![strip, r].spacing(6).into()
    }

    /// A one-shot's time stretch: its length (25 to 800 %; off: vari-speed) and grain (5 to
    /// 120 ms), as two faders.
    fn time_faders(&self, t: TrackId) -> Element<'_, Message> {
        let s = self.settings_of(t);
        let on = s.stretch.is_some();
        let color = self.audio_color(t);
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
            text("loops fit the tempo · longer files play once").size(theme::CAPTION).color(theme::TEXT_DIM)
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

/// The recording helper's height under its track.
const HELPER_H: f32 = 112.0;

impl Tangents {
    /// The recording helper under audio track `t`: input channel, mono or stereo, gain with its
    /// meter, monitoring; bars to wait, bars to record (or until stopped); start; then the
    /// take's countdown or progress, or a quiet note.
    fn rec_helper(&self, t: TrackId) -> Element<'_, Message> {
        use super::record::RecMsg as R;
        let id = t.0;
        let rec = self.rec_of(t);
        let busy = self.rec.take.is_some();
        let m = |r: R| Message::Rec(r);
        let step = |r: R, i: Icon| button(container(icon(i, 11.0, theme::TEXT_DIM)).center(Length::Fill)).width(20).height(20).padding(0).style(theme::icon_button(false)).on_press(m(r));
        let value = |s: String| container(text(s).size(TEXT_SM)).width(54).center_x(54);
        let toggle = |label: &'static str, on: bool, r: R| button(text(label).size(theme::CAPTION)).padding([3, 10]).style(theme::segment(on)).on_press(m(r));
        let n = self.input_channels();
        let input = row![step(R::Channel(id, false), Icon::ChevronLeft), value(super::record::inputs_text(&rec, n)), step(R::Channel(id, true), Icon::ChevronRight)].align_y(Alignment::Center);
        let channels = row![toggle("mono", !rec.stereo, R::Stereo(id)), toggle("stereo", rec.stereo, R::Stereo(id))].spacing(2);
        let mut gain = Fader::new(((rec.gain_db - super::record::GAIN_RANGE.0) / (super::record::GAIN_RANGE.1 - super::record::GAIN_RANGE.0)) as f32, format!("{:+.0} db", rec.gain_db));
        (gain.origin, gain.color, gain.width, gain.height, gain.top_readout) = (0.5, self.audio_color(t), 30.0, 84.0, true);
        gain.meter = Some(self.rec.meter);
        let gain = fader::view(gain, move |i| Message::Rec(R::Gain(id, i)));
        let monitor = row![toggle("monitor", rec.monitor, R::Monitor(id)), toggle("click", rec.click, R::Click(id))].spacing(2);
        let wait = row![label("wait"), step(R::Wait(id, false), Icon::ChevronLeft), value(audio::bars_text(f64::from(rec.wait))), step(R::Wait(id, true), Icon::ChevronRight)].align_y(Alignment::Center);
        let length = match rec.bars {
            Some(b) => row![step(R::Bars(id, false), Icon::ChevronLeft), value(audio::bars_text(f64::from(b))), step(R::Bars(id, true), Icon::ChevronRight)].align_y(Alignment::Center),
            None => row![value("until stopped".into())].align_y(Alignment::Center),
        };
        let record = row![label("record"), length, toggle("until stopped", rec.bars.is_none(), R::UntilStopped(id))].spacing(6).align_y(Alignment::Center);
        let start = button(row![icon(Icon::Record, 12.0, theme::TEXT), text(if busy { "recording" } else { "start" }).size(theme::CAPTION)].spacing(6).align_y(Alignment::Center))
            .padding([4, 12])
            .style(theme::pill);
        let start = if busy { start } else { start.on_press(m(R::Start(id))) };
        let left = column![row![label("input"), input, channels, monitor].spacing(8).align_y(Alignment::Center), row![wait, record, start].spacing(14).align_y(Alignment::Center)].spacing(8);
        let status: Element<'_, Message> = match self.take_status() {
            Some((words, progress)) => {
                let bar: Element<'_, Message> = match progress {
                    Some(p) => {
                        let lit = (p * 1000.0).round() as u16;
                        row![
                            container(space()).width(Length::FillPortion(lit.max(1))).height(2).style(theme::hairline(self.audio_color(t))),
                            container(space()).width(Length::FillPortion((1000 - lit).max(1))).height(2).style(theme::hairline(theme::LINE))
                        ]
                        .into()
                    }
                    None => container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::LINE)).into(),
                };
                column![text(words).size(theme::CAPTION).color(theme::TEXT), bar].spacing(4).width(Length::Fill).into()
            }
            None => note_owned(self.rec.note.clone().unwrap_or_else(|| "starts on a bar line after the wait; space stops a take, esc cancels it. monitoring is off: a built-in microphone hears the speakers.".into())),
        };
        let body = row![column![left, status].spacing(10).width(Length::Fill), gain].spacing(16).align_y(Alignment::Start);
        container(body).padding([8, 12]).height(HELPER_H).width(Length::Fill).style(theme::card).into()
    }
}

fn note_owned<'a>(s: String) -> Element<'a, Message> {
    text(s).size(theme::CAPTION).color(theme::TEXT_FAINT).into()
}

fn label<'a>(s: &'static str) -> Element<'a, Message> {
    container(text(s).size(TEXT_SM).color(theme::TEXT_DIM)).width(64).into()
}

fn note<'a>(s: &'static str) -> Element<'a, Message> {
    text(s).size(theme::CAPTION).color(theme::TEXT_FAINT).into()
}
