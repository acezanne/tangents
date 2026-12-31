//! The audio tracks' views: their headers and lanes (above the drum tracks), the inspector's
//! playback section and summary, and the highlight while a file is dragged over the window.

use crate::ui::theme::Typeset as _;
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
    /// header has "+ audio". Each row with its track.
    pub(super) fn audio_rows(&self, unit: f32) -> (Vec<(u64, Element<'_, Message>)>, f32) {
        let mut out = Vec::new();
        let mut natural = 0.0;
        for a in &self.audio {
            let t = a.track;
            let folded = self.audio_folded(t.0);
            natural += crate::model::drums::HEADER_H + self.lane_h(t);
            let header = Header {
                track: t.0,
                name: self.studio.engine.session().track(t).map_or_else(|| "audio".into(), |x| x.name.to_lowercase()),
                color: crate::ui::theme::track_ink(self.audio_color(t)),
                collapsed: folded,
                what: self.audio_what(a),
                missing: a.missing,
                muted: self.studio.muted(t),
                soloed: self.studio.soloed(t),
                empty: a.source.is_none(),
                rec_open: self.rec.open == Some(t),
                recording: self.rec.lane.as_ref().is_some_and(|l| l.track == t),
                extract: self.extract_open(t.0).then(|| self.extract_panel(t.0)),
                loop_open: self.loops.dialog.as_ref().is_some_and(|d| matches!(d.origin, super::loop_dialog::Origin::Track(x) if x == t)),
                strength: self.head_strength(t.0),
            };
            out.push((t.0, self.headed(Some(t), header.view(), unit)));
            // The recording helper under the header, over the waveform, as wide as the lane.
            if self.rec.open == Some(t) {
                natural += HELPER_H;
                out.push((t.0, self.rec_helper_placed(t, unit)));
            }
            out.push((t.0, self.with_auto_strip(t.0, self.track_area(t.0, folded, self.audio_lane(a, folded)), folded)));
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
            let n = crate::model::audio::pass_of(self.player.lap_position(), self.player.position(), end);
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
            timing: self.item_nudge(super::timing::Item::Audio(t)).map(|v| v as f32),
            marks: self.look.prefs.timing.marks,
            flags: self.loop_flags(t),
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
                    container(text(l).type_size(9).color(theme::text_faint()))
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

    /// Audio track `t`'s lane's height (see `heights`).
    fn audio_lane_height(&self, t: TrackId, folded: bool) -> f32 {
        if folded { audio_lane::FOLDED_H } else { self.audio_body_h(t) }
    }

    /// Under an audio track's name in the inspector: what it is and its file.
    pub(super) fn audio_summary(&self, t: TrackId) -> Element<'_, Message> {
        let Some(a) = self.audio_of(t) else { return space().into() };
        let mut r = row![caption(self.audio_what(a))].spacing(8).align_y(Alignment::Center);
        if a.missing {
            r = r.push(text("file missing").type_size(theme::CAPTION).color(theme::mute()));
        }
        let line = row![container(r).width(Length::Fill).clip(true), self.input_head(t)].spacing(8).align_y(Alignment::Center);
        let open = self.view.input_open;
        column![line].push(open.then(|| self.input_section(t))).spacing(HELPER_GAP).into()
    }

    /// The input section's head, at the right of the track's line: the monitor dot, "input" and
    /// the chevron that opens the section.
    fn input_head(&self, t: TrackId) -> Element<'_, Message> {
        use super::record::RecMsg as R;
        let open = self.view.input_open;
        let on = self.monitoring(t);
        let color = theme::track_ink(self.audio_color(t));
        let dot = button(controls::led(on, color, true)).padding(DOT_PAD).style(controls::toggle_style(on)).on_press(Message::Rec(R::Monitor(t.0)));
        let dot = crate::ui::audio_header::tip(dot.into(), "monitor: hear the input through this track");
        let ink = if open { theme::text() } else { theme::text_dim() };
        let words = row![
            text("input").type_size(theme::CAPTION).color(ink),
            crate::ui::chevron::fold("audio.input", open, theme::CHEVRON, theme::text_dim())
        ];
        let fold = button(words.spacing(4).align_y(Alignment::Center)).padding(iced::Padding { top: 3.0, bottom: 3.0, left: 4.0, right: 0.0 });
        let line = row![dot, fold.style(theme::bare).on_press(Message::Rec(R::Fold))].align_y(Alignment::Center);
        // The chevron's arms (not its box) on the inspector's right edge.
        super::panel::hang(line, 0.0, super::panel::CHEVRON_MARGIN)
    }

    /// The input section: the recording helper's controls for track `t`, on two lines (what is
    /// taken; its gain and monitoring), and why there is no input.
    fn input_section(&self, t: TrackId) -> Element<'_, Message> {
        let c = self.input_controls(t, &self.rec.side, PICKS_PER_LINE);
        // (A toggle's words on the inspector's right edge.)
        let end = |e| super::panel::hang(e, 0.0, super::panel::TOGGLE_INSET);
        let mut body = column![
            row![c.source, space().width(Length::Fill), end(c.multi)].spacing(8).align_y(Alignment::Center),
            row![text("gain").type_size(theme::CAPTION).color(theme::text_dim()), c.gain, space().width(Length::Fill), end(c.monitor)].spacing(8).align_y(Alignment::Center)
        ]
        .spacing(HELPER_GAP);
        if let Some(n) = &self.rec.note {
            body = body.push(text(n.as_str()).type_size(theme::CAPTION).color(theme::text_faint()));
        }
        body.width(Length::Fill).into()
    }

    /// What audio track `t` is, in words.
    pub(super) fn audio_words(&self, t: TrackId) -> Option<String> {
        self.audio_of(t).map(|a| self.audio_what(a))
    }

    /// The inspector's playback section: loop or one-shot. A loop's waveform first (its ends
    /// and middle dragged), what it plays and "fit arrangement" under it; then one grid, a
    /// label column and a control column every control starts on: plays as, length (and its
    /// quick choices), start (and the snap's chooser), seams and tempo, transpose, pitch; a
    /// faint line of what matters now. A one-shot: plays as, pitch, its time stretch, what
    /// happens when the loop wraps. The long descriptions are behind info icons (see
    /// `ui::info`).
    pub(super) fn playback(&self, t: TrackId) -> Element<'_, Message> {
        let Some(a) = self.audio_of(t).filter(|a| a.source.is_some()) else { return space().into() };
        let id = t.0;
        let mode = a.layout.mode;
        let seg = controls::group(
            [Mode::Loop, Mode::OneShot].into_iter().map(|m| (m.label().to_string(), m == mode, Some(msg(AudioMsg::SetMode(id, m))))).collect(),
        );
        let color = crate::ui::theme::track_ink(self.audio_color(t));
        let mut body = Column::new().spacing(PLAYBACK_GAP);
        match mode {
            Mode::Loop => {
                // The waveform, what it plays, "fit arrangement" (and how to handle it: info).
                if let Some(p) = self.part_pieces(t) {
                    let (info, unfolded) = self.info_pair("playback.wave", p.note);
                    let line = row![text(p.words).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None), space().width(Length::Fill), p.fit, info]
                        .spacing(6)
                        .align_y(Alignment::Center);
                    body = body.push(column![p.strip, line, unfolded].spacing(4)).push(space().height(4));
                }
                body = body.push(grid_row("plays as", seg));
                let bars = a.layout.bars;
                let choices = controls::group_padded(
                    audio::LOOP_CHOICES
                        .into_iter()
                        .map(|b| (if (b - 0.5).abs() < 1e-6 { "½".to_string() } else { format!("{b}") }, (b - bars).abs() < 1e-6, Some(msg(AudioMsg::SetBars(id, b)))))
                        .collect(),
                    [2.0, 7.0],
                );
                let value = controls::stepper(audio::bars_text(bars), STEPPER_W, Some(msg(AudioMsg::StepBars(id, false))), Some(msg(AudioMsg::StepBars(id, true))));
                // The quick choices beside the stepper where the column has room, else under it.
                if self.playback_room() >= LENGTH_ROW_W {
                    body = body.push(grid_row("length", row![value, space().width(8), choices].align_y(Alignment::Center).into()));
                } else {
                    body = body.push(grid_row("length", value));
                    body = body.push(grid_row("", choices));
                }
                body = body.push(grid_row("start", row![self.start_stepper(t), space().width(Length::Fill), self.snap_chooser(t)].align_y(Alignment::Center).into()));
                let keep = self.studio.keeps_pitch(t);
                // Where it wraps, a few milliseconds crossfaded so it does not click.
                let xf = controls::toggle_in("crossfade", self.studio.crossfades(t), color, Some(msg(AudioMsg::Crossfade(id))));
                let xf = crate::ui::audio_header::tip(xf, "crossfade where the loop wraps, so it does not click");
                let fitted = if keep {
                    "fitted to the tempo by a clean time stretch: its pitch stays as recorded. it repeats to the end."
                } else {
                    "fitted to the tempo by speed: its pitch follows the tempo. it repeats to the end."
                };
                let (tempo_info, tempo_text) = self.info_pair("playback.tempo", fitted);
                let keep_toggle = controls::toggle_in("keep pitch", keep, color, Some(msg(AudioMsg::KeepPitch(id))));
                body = body.push(grid_row(
                    "seams",
                    row![xf, space().width(14), text("tempo").type_size(TEXT_SM).color(theme::text_dim()), space().width(8), keep_toggle, space().width(Length::Fill), tempo_info]
                        .align_y(Alignment::Center)
                        .into(),
                ));
                body = body.push(tempo_text);
                // Transposing (experimental, see `transpose`): only while it keeps its pitch.
                let tr = self.settings_of(t).transpose.unwrap_or_default();
                let on = |m: AudioMsg| keep.then(|| msg(m));
                let says = if keep { self.transpose_note(t) } else { "transposing needs keep pitch.".to_string() };
                let (tr_info, tr_text) = self.info_pair("playback.transpose", says);
                body = body.push(grid_row(
                    "transpose",
                    row![
                        controls::toggle_in("follow key", keep && tr.follow_key, color, on(AudioMsg::FollowKey(id))),
                        controls::toggle_in("follow chords", keep && tr.follow_chords, color, on(AudioMsg::FollowChords(id))),
                        space().width(Length::Fill),
                        tr_info
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .into(),
                ));
                let pitch = controls::stepper(if tr.pitch == 0 { "0".to_string() } else { format!("{:+}", tr.pitch) }, STEPPER_W, on(AudioMsg::LoopPitch(id, -1)), on(AudioMsg::LoopPitch(id, 1)));
                body = body.push(grid_row("pitch", pitch));
                body = body.push(tr_text);
                body = body.push(status(self.loop_status(t, keep)));
            }
            Mode::OneShot => {
                body = body.push(grid_row("plays as", seg));
                let st = a.layout.semitones;
                let value = controls::stepper(audio::pitch_text(st), STEPPER_W, Some(msg(AudioMsg::Pitch(id, -1.0))), Some(msg(AudioMsg::Pitch(id, 1.0))));
                // Its reset's place kept (empty at 0): the row keeps its shape.
                let reset: Element<'_, Message> =
                    if st.abs() >= 0.05 { controls::action("reset", Some(msg(AudioMsg::PitchReset(id)))) } else { space().width(0).into() };
                body = body.push(grid_row("pitch", row![value, space().width(8), reset].align_y(Alignment::Center).into()));
                body = body.push(self.time_faders(t));
                let keep = self.keep_of(t);
                let toggle = |label: &'static str, on: bool, m: Option<Message>| controls::toggle_in(label, on && m.is_some(), color, m);
                let flip = Ov::Keep(if keep.is_some() { None } else { Some(Keep::Repeat) });
                let repeat = keep.map(|k| Message::Override(id, Ov::Keep(Some(if k.repeats() { Keep::Once } else { Keep::Repeat }))));
                let stretched = self.settings_of(t).stretch.is_some();
                let mut says = String::new();
                if stretched {
                    says.push_str("stretched in grains, the 90s sampler way: pitch leaves its length alone. long stretches stutter and buzz at the grain rate. double-click stretch for plain speed again. ");
                }
                says.push_str(match keep {
                    None if stretched => "plays once, off the grid, starting again with every loop. drag it along time; alt places it freely.",
                    None => "plays once at its own speed, off the grid, starting again with every loop. pitch changes its speed too: higher is shorter. drag it along time; alt places it freely.",
                    Some(Keep::Repeat) => "keeps playing through the loop on its own clock, and starts again at its own end. stop and play to start it over.",
                    Some(Keep::Once) => "keeps playing through the loop on its own clock, once; then silent until playback starts again.",
                });
                let (info, unfolded) = self.info_pair("playback.oneshot", says);
                let toggles = row![
                    toggle("keep playing", keep.is_some(), Some(Message::Override(id, flip))),
                    toggle("repeat", keep.is_none_or(Keep::repeats), repeat),
                    space().width(Length::Fill),
                    info
                ]
                .spacing(4)
                .align_y(Alignment::Center);
                body = body.push(grid_row("loop wraps", toggles.into()));
                body = body.push(unfolded);
            }
        }
        // Its header ("playback") is the inspector's row's (see `panel::rows`).
        body.width(Length::Fill).into()
    }

    /// The playback grid's width (one inspector column's, inside its margins).
    fn playback_room(&self) -> f32 {
        self.col_w() - 2.0 - (theme::PANEL_PAD - 1.0) - 1.0 - super::panel::INSPECTOR_RIGHT
    }

    /// The faint line under a loop's grid: where its pitch is and how it is fitted.
    fn loop_status(&self, t: TrackId, keep: bool) -> String {
        if keep {
            let now = self.transpose_note(t);
            let first = now.split(". ").next().unwrap_or("").trim_end_matches('.');
            format!("{first} · fitted by time stretch, repeats to the end")
        } else {
            "fitted by speed: its pitch follows the tempo · repeats to the end".to_string()
        }
    }

    /// An audio loop's snap: a compact chooser ("snap 1/4"), its list in a popover.
    fn snap_chooser(&self, t: TrackId) -> Element<'_, Message> {
        use super::parts::PartMsg;
        use crate::model::settings::PartSnap;
        use crate::state::Popup;
        let (id, snap) = (t.0, self.part_snap(t));
        let open = self.view.popup == Some(Popup::PartSnap(id));
        let words = row![text("snap").type_size(theme::CAPTION).color(theme::text_faint()), text(snap.label()).type_size(TEXT_SM)].spacing(5).align_y(Alignment::Center);
        let trigger = button(controls::with_caret(words, open)).padding([3, 8]).style(theme::trigger(open)).on_press(Message::Toggle(Popup::PartSnap(id)));
        let trigger = crate::ui::audio_header::tip(trigger.into(), "snap: what the loop's ends, its start and its drags step by");
        let list = open.then(|| {
            let items = PartSnap::ALL.into_iter().map(|s| crate::ui::menu::item(s.label(), Message::Part(PartMsg::Snap(id, s)), s == snap)).collect();
            crate::ui::menu::panel(crate::ui::menu::list(items, None, 96.0, 300.0))
        });
        crate::ui::popover::anchored(trigger, list, crate::ui::popover::Align::End, Message::Dismiss).into()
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
            text("drop audio to add a track").type_size(theme::TEXT_MD).font(theme::name()).color(ink),
            text("loops fit the tempo · longer files play once · midi files become notes").type_size(theme::CAPTION).color(theme::text_dim())
        ]
        .spacing(6)
        .align_x(Alignment::Center);
        let words = container(words).padding([18, 28]).style(theme::dialog);
        let frame = container(container(words).center(Length::Fill)).width(Length::Fill).height(Length::Fill).style(move |_| container::Style {
            // A veil of deep space over the window, so the words read over the lanes.
            background: Some(iced::Color { r: 0.02, g: 0.02, b: 0.06, a: 0.62 }.into()),
            border: Border { color: theme::fade(ink, 0.55), width: 1.0, radius: 14.0.into() },
            ..container::Style::default()
        });
        Some(container(frame).padding(theme::OUTER + 4.0).width(Length::Fill).height(Length::Fill).into())
    }
}

/// The room round the monitor dot that presses it too.
const DOT_PAD: f32 = 5.0;
/// The multitrack picks side by side in the inspector; more go on another line.
const PICKS_PER_LINE: usize = 8;

/// A track's input controls, the same in the recording helper and in the inspector.
struct InputControls<'a> {
    /// The input channel with mono or stereo; in multitrack, the channels to pick.
    source: Element<'a, Message>,
    multi: Element<'a, Message>,
    gain: Element<'a, Message>,
    monitor: Element<'a, Message>,
}

/// The recording helper's height: the input row, the take's lane under it.
pub const HELPER_H: f32 = HELPER_ROW_H + HELPER_GAP + super::rec_lane::LANE_H + 2.0 * HELPER_PAD;
pub(super) const HELPER_ROW_H: f32 = 24.0;
pub(super) const HELPER_GAP: f32 = 6.0;
pub(super) const HELPER_PAD: f32 = 6.0;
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

    /// Track `t`'s input controls, metered by `levels`, the multitrack picks `per_line` to a line.
    fn input_controls(&self, t: TrackId, levels: &super::record::Levels, per_line: usize) -> InputControls<'_> {
        use super::record::RecMsg as R;
        let id = t.0;
        let rec = self.rec_of(t);
        let m = |r: R| Message::Rec(r);
        let color = crate::ui::theme::track_ink(self.audio_color(t));
        let toggle = |label: &'static str, on: bool, r: R| controls::toggle_in(label, on, color, Some(m(r)));
        let n = self.input_channels();
        let source = if rec.multi {
            // Multitrack: the input channels to pick instead of one (or a pair).
            self.picks_row(t, &rec, color, &levels.chans, per_line)
        } else {
            let input = controls::stepper(super::record::inputs_text(&rec, n), 46.0, Some(m(R::Channel(id, false))), Some(m(R::Channel(id, true))));
            let channels = controls::group(vec![
                ("mono".into(), !rec.stereo, (rec.stereo).then(|| m(R::Stereo(id)))),
                ("stereo".into(), rec.stereo, (!rec.stereo).then(|| m(R::Stereo(id)))),
            ]);
            row![input, channels].spacing(8).align_y(Alignment::Center).into()
        };
        let mut gain = Fader::new(
            ((rec.gain_db - super::record::GAIN_RANGE.0) / (super::record::GAIN_RANGE.1 - super::record::GAIN_RANGE.0)) as f32,
            format!("{:+.0} db", rec.gain_db),
        );
        (gain.origin, gain.color, gain.width, gain.height, gain.horizontal) = (0.5, color, 112.0, HELPER_ROW_H, true);
        gain.meter = Some(levels.meter);
        let gain = row![
            fader::view(gain, move |i| Message::Rec(R::Gain(id, i))),
            container(text(format!("{:+.0} db", rec.gain_db)).type_size(theme::CAPTION).color(theme::text_dim())).width(38)
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        let monitor = toggle("monitor", self.monitoring(t), R::Monitor(id));
        let multi = toggle("multi", rec.multi, R::Multi(id));
        InputControls { source, multi, gain: gain.into(), monitor }
    }

    /// The recording helper of audio track `t`: the input (channel, mono or stereo, multitrack,
    /// the gain lying down with its meter, monitoring) and the take's words; under them the
    /// take's lane (see `rec_lane`).
    fn rec_helper(&self, t: TrackId) -> Element<'_, Message> {
        let c = self.input_controls(t, &self.rec.levels, usize::MAX);
        let words = self.rec_words(t, self.rec.note.as_deref());
        let first = row![label("input"), c.source, c.multi, c.gain, c.monitor, words];
        let first = first.spacing(8).align_y(Alignment::Center).height(HELPER_ROW_H);
        let body = column![first, self.rec_lane_view(t)].spacing(HELPER_GAP).padding([HELPER_PAD, 10.0]).width(Length::Fill);
        container(body).height(HELPER_H).width(Length::Fill).clip(true).style(theme::secondary_card).into()
    }
}

impl Tangents {
    /// The multitrack picks: a small toggle per input channel ("1", "2", ...), lit when picked,
    /// a hairline under its number showing what comes in (`levels`); `per_line` to a line.
    fn picks_row(&self, t: TrackId, rec: &crate::model::settings::Rec, color: iced::Color, levels: &[Option<f32>], per_line: usize) -> Element<'_, Message> {
        use super::record::RecMsg as R;
        let n = self.input_channels().min(crate::multitrack::MAX_PICKS);
        let mut lines = Column::new().spacing(2);
        let mut r = Row::new().spacing(1).align_y(Alignment::Center);
        for i in 0..n {
            if i > 0 && i % per_line == 0 {
                let full = std::mem::replace(&mut r, Row::new().spacing(1).align_y(Alignment::Center));
                lines = lines.push(container(full).padding(1).style(controls::capsule));
            }
            let on = rec.picks & (1 << i) != 0;
            let level = levels.get(i).copied().flatten().map_or(0.0, crate::model::mix::db_to_pos);
            let lit = (level * 1000.0).round() as u16;
            let meter = row![
                container(space()).width(Length::FillPortion(lit.max(1))).height(1.5).style(theme::hairline(if lit > 0 {
                    color
                } else {
                    theme::line()
                })),
                container(space()).width(Length::FillPortion(1000u16.saturating_sub(lit).max(1))).height(1.5).style(theme::hairline(theme::line()))
            ];
            let words = text(format!("{}", i + 1)).type_size(theme::CAPTION).color(if on { theme::text() } else { theme::text_faint() });
            let body = column![container(words).center_x(Length::Fill), meter].spacing(1).width(Length::Fill);
            r = r.push(button(body).width(20).padding([1, 2]).style(controls::option_style(on)).on_press(Message::Rec(R::Pick(t.0, i))));
        }
        lines.push(container(r).padding(1).style(controls::capsule)).into()
    }
}

/// The playback grid's rows' height and the room between them; a loop's length row's width
/// with its quick choices beside the stepper (else they go under it).
const PLAYBACK_ROW_H: f32 = 26.0;
const PLAYBACK_GAP: f32 = 2.0;
const LENGTH_ROW_W: f32 = 272.0;
use super::parts::STEPPER_W;

/// A row of the playback grid: its label in the label column, `control` from the control
/// column's left edge, one row's height.
fn grid_row<'a>(name: &'static str, control: Element<'a, Message>) -> Element<'a, Message> {
    container(row![label(name), control].spacing(8).align_y(Alignment::Center)).width(Length::Fill).height(PLAYBACK_ROW_H).align_y(Alignment::Center).into()
}

/// The faint one-line state under the grid (cut where it is too long).
fn status<'a>(s: String) -> Element<'a, Message> {
    container(text(s).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None)).width(Length::Fill).clip(true).into()
}

pub(super) fn label<'a>(s: &'static str) -> Element<'a, Message> {
    container(text(s).type_size(TEXT_SM).color(theme::text_dim())).width(64).into()
}

pub(super) fn note<'a>(s: &'static str) -> Element<'a, Message> {
    text(s).type_size(theme::CAPTION).color(theme::text_faint()).into()
}

#[cfg(test)]
mod helper_tests {
    use super::{HELPER_H, helper_span};
    use crate::model::viewport::{GUTTER, TAIL};

    #[test]
    fn the_helper_lines_up_with_the_waveform() {
        // A long lane: exactly the lane's span (the gutter's end to the lane's right edge).
        assert_eq!(helper_span(GUTTER + 1200.0), (GUTTER, 1200.0));
        // A short one lends the helper its tail, no more.
        assert_eq!(helper_span(GUTTER + 300.0), (GUTTER, 300.0 + TAIL));
    }

    // The input row and the lane, no more (it fits a 640-point window with room to spare).
    const _: () = assert!(HELPER_H < 130.0);
}
