//! tg-match in the app: its panel, and the analyses behind it.
//!
//! **The panel** (see [`Tangents::tg_match`]): the reference's slot ("choose…": an audio file,
//! analysed whole as soon as it is chosen; its name, length and loudness), the mix's ("analyse"
//! on a mixdown's page, "listen" in a project), the graph of the two average spectra and the
//! correction applied (`ui::matching`), and the device's seven settings as bound controls.
//!
//! **What is analysed.** The reference: the whole file, at its own sample rate. The mix, on a
//! mixdown's page: the mixdown's capture as it sounds in front of this tg-match (its pad undone,
//! through the chain's effects before it). In a project there is no finished file: "listen" takes
//! what plays for [`LISTEN_S`] seconds off the session tap (the main mix in front of its
//! mastering preview, as a mixdown records it) into a temporary file, then analyses that through
//! the mastering effects before this tg-match. The tap serves one capture: listening is refused
//! while a mixdown records, and ends when one is armed.
//!
//! **Where it runs.** Every analysis is a thread of its own ([`Job`]) with its progress and a
//! cancel, looked at on the app's tick; nothing of it is on the UI thread or the audio thread.
//!
//! **Where it is kept.** A finished analysis is written into the insert's own parameters (the
//! profile's bands, loudness, side and length; see `soundcraft_dsp::plugins::matching`), and the
//! reference's file name into the insert's name, in one command: one undo step, saved with the
//! project or the mixdown like any setting, and the reference file is not needed again. The
//! audio itself is never copied.

use super::mastering_panel::MasterMsg;
use super::mixer::Target;
use super::scoped::Scoped;
#[cfg(test)]
use super::sessions::SessMsg;
use super::{Message, Tangents};
use crate::model::mix::Channel;
use crate::model::sessions as ss;
use crate::tempdir::TempDir;
use crate::ui::controls;
use crate::ui::fader::Fader;
use crate::ui::matching::{self as graph_ui, Graph};
use crate::ui::pads;
use crate::ui::theme::{self, TEXT_SM, Typeset as _};
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Element, Length, Task};
use soundcraft_dsp::plugins::brick::BRICK_INFO;
use soundcraft_dsp::plugins::matching::curve::{Plan, Settings, smoothing_octaves};
use soundcraft_dsp::plugins::matching::profile::{BANDS, Profile, band_hz, band_pos, has_data};
use soundcraft_dsp::plugins::matching::{MATCH_INFO, Side, profile_of, settings_of, stored};
use soundcraft_engine::model::Insert;
use soundcraft_playback::session_rec::SessionCapture;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

mod work;

#[cfg(test)]
mod tests;

/// How long "listen" listens, seconds.
pub const LISTEN_S: u32 = 20;

/// The file types "choose…" offers (what `craft_audio` decodes from memory).
const EXTENSIONS: [&str; 6] = ["wav", "aif", "aiff", "flac", "mp3", "ogg"];

/// Which tg-match: the project's (`page` none) or a mixdown's chain's (its session's id), in
/// which project, on which channel and in which slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    project: String,
    page: Option<String>,
    ch: Channel,
    slot: usize,
}

/// An analysis under way.
struct Job {
    place: Place,
    side: Side,
    /// The reference's file name.
    name: Option<String>,
    /// What was listened to is analysed (its messages say so).
    listened: bool,
    /// Progress, in thousandths.
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    done: Arc<Mutex<Option<Result<Profile, String>>>>,
    /// Its thread (tests wait for it).
    #[cfg(test)]
    thread: Option<std::thread::JoinHandle<()>>,
}

/// The project being listened to.
struct Listening {
    place: Place,
    capture: SessionCapture,
    /// The temporary folder its file is in.
    dir: TempDir,
    /// The frames wanted.
    frames: u64,
    rate: u32,
}

/// tg-match's work in the app: one analysis or one listening at a time, and what the last one
/// that could not be done said.
#[derive(Default)]
pub struct Matching {
    job: Option<Job>,
    listen: Option<Listening>,
    said: Option<(Place, String)>,
}

impl Matching {
    /// Wants quick ticks: listening or analysing.
    pub fn busy(&self) -> bool {
        self.job.is_some() || self.listen.is_some()
    }
}

#[derive(Debug, Clone)]
pub enum MatchMsg {
    /// "choose…" of the tg-match in a channel's slot: the file dialog.
    Choose(Channel, usize),
    /// The dialog's answer: the file is analysed as the reference.
    Picked(Channel, usize, Option<PathBuf>),
    /// "analyse": a mixdown's capture as it sounds in front of this tg-match.
    Analyse(Channel, usize),
    /// "listen": the project's mix as it plays, for a while.
    Listen(Channel, usize),
    /// The analysis or the listening under way called off.
    Cancel,
    /// A finished analysis taken in (the app's own, from its tick).
    Done,
    /// A switch (level) set: one undo step.
    Set(Channel, usize, &'static str, f32),
}

/// `1:05` of `secs`.
fn length(secs: f32) -> String {
    ss::clock(f64::from(secs.max(0.0)))
}

/// `30 hz`, `1.2 khz`, `16 khz`.
fn hz_text(hz: f32) -> String {
    if hz >= 9950.0 {
        format!("{:.0} khz", hz / 1000.0)
    } else if hz >= 1000.0 {
        format!("{:.1} khz", hz / 1000.0)
    } else {
        format!("{hz:.0} hz")
    }
}

/// How fine the correction follows the difference: `1/3 oct` … `8 oct`.
fn smoothing_text(v: f32) -> String {
    let oct = smoothing_octaves(v);
    if oct < 0.4 {
        "1/3 oct".into()
    } else if oct < 0.95 {
        format!("1/{:.0} oct", 1.0 / oct)
    } else {
        format!("{oct:.1} oct")
    }
}

/// The reference's file name `ins` (a tg-match) carries: its name, unless that is still a new
/// insert's.
fn reference_name(ins: &Insert) -> Option<String> {
    (!ins.preset.is_empty() && ins.preset != Insert::new(&ins.plugin).preset).then(|| ins.preset.clone())
}

/// The highest frequency `p` was heard at, if it ends under `hz`.
fn ends_under(p: &Profile, hz: f32) -> Option<f32> {
    let top = (0..BANDS).rfind(|i| p.bands.get(*i).is_some_and(|db| has_data(*db)))?;
    (((top + 1) as f32) < band_pos(hz)).then(|| band_hz(top))
}

impl Tangents {
    /// The place of the tg-match in `slot` of `ch`, in the document that stands in now.
    fn match_place(&self, ch: Channel, slot: usize) -> Place {
        let page = self.sess.page.as_ref().filter(|_| self.page_scoped()).map(|p| p.meta.id.clone());
        Place { project: Scoped::main(&self.projects).meta.id.clone(), page, ch, slot }
    }

    /// The mastering effects in front of main's `slot`, in the document that stands in now, each
    /// hosted one at the state its player holds.
    fn match_before(&self, slot: usize) -> Vec<Insert> {
        let ch = Channel::Main;
        let s = &*self.studio;
        let chain: Vec<usize> = s.effects(ch).iter().map(|f| f.slot).filter(|at| *at < slot && s.in_mastering(ch, *at)).collect();
        let hosted: Vec<_> = s
            .channel_track(ch)
            .map(|t| {
                chain
                    .iter()
                    .filter(|at| s.insert(ch, **at).is_some_and(|i| soundcraft_dsp::plugin_info(&i.plugin).is_none()))
                    .map(|at| (t, *at))
                    .collect()
            })
            .unwrap_or_default();
        let states = if hosted.is_empty() { Vec::new() } else { self.player.capture_states_of(&hosted) };
        let of = |at: usize| {
            let mut ins = s.insert(ch, at)?;
            if let Some((_, _, data)) = states.iter().find(|x| x.1 == at) {
                ins.set_state_bytes(data);
            }
            Some(ins)
        };
        chain.into_iter().filter_map(of).collect()
    }

    pub(super) fn match_msg(&mut self, m: MatchMsg) -> Task<Message> {
        match m {
            MatchMsg::Choose(ch, slot) => {
                if !self.dialogs || self.matching.busy() {
                    return Task::none();
                }
                let dialog = rfd::AsyncFileDialog::new().set_title("choose a reference track").add_filter("audio", &EXTENSIONS);
                return Task::perform(async move { dialog.pick_file().await.map(|h| h.path().to_path_buf()) }, move |p| {
                    Message::Match(MatchMsg::Picked(ch, slot, p))
                });
            }
            MatchMsg::Picked(ch, slot, Some(path)) => {
                let r = self.match_reference(ch, slot, path);
                self.match_say(ch, slot, r);
            }
            MatchMsg::Picked(_, _, None) => {}
            MatchMsg::Analyse(ch, slot) => {
                let r = self.match_mixdown(ch, slot);
                self.match_say(ch, slot, r);
            }
            MatchMsg::Listen(ch, slot) => {
                let r = self.match_listen(ch, slot);
                self.match_say(ch, slot, r);
            }
            MatchMsg::Cancel => self.match_cancel(),
            MatchMsg::Done => self.match_done(),
            MatchMsg::Set(ch, slot, id, v) => {
                let r = self.studio.action("tg-match", |s, k| s.set_fx_param(k, ch, slot, id, v));
                self.report(r);
            }
        }
        Task::none()
    }

    /// What starting something said: nothing, or why not (shown in the panel).
    fn match_say(&mut self, ch: Channel, slot: usize, r: Result<(), String>) {
        self.matching.said = r.err().map(|e| (self.match_place(ch, slot), e));
    }

    fn match_free(&self) -> Result<(), String> {
        if self.matching.busy() { Err("an analysis is already under way".into()) } else { Ok(()) }
    }

    /// The file at `path` analysed as the reference of the tg-match in `slot` of `ch`.
    pub(super) fn match_reference(&mut self, ch: Channel, slot: usize, path: PathBuf) -> Result<(), String> {
        self.match_free()?;
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let place = self.match_place(ch, slot);
        self.match_spawn(place, Side::Reference, Some(name), false, move |tell| work::reference(&path, tell))
    }

    /// The open mixdown's capture analysed as the mix of the tg-match in `slot` of its chain.
    fn match_mixdown(&mut self, ch: Channel, slot: usize) -> Result<(), String> {
        self.match_free()?;
        let page = self.sess.page.as_ref().filter(|_| self.page_scoped());
        let Some((p, m)) = page.and_then(|p| Some((p, p.meta.mastering.as_ref()?))) else { return Err("no mixdown is open".into()) };
        let (master, pad, rate, bpm) = (p.dir.join(ss::MASTER), m.pad_db, p.meta.rate, p.meta.bpm);
        let before = self.match_before(slot);
        let place = self.match_place(ch, slot);
        self.match_spawn(place, Side::Mix, None, false, move |tell| work::mixdown(&master, pad, rate, bpm, &before, tell))
    }

    /// Starts listening to the project for the tg-match in `slot` of `ch`.
    fn match_listen(&mut self, ch: Channel, slot: usize) -> Result<(), String> {
        self.match_free()?;
        if ch != Channel::Main || !self.studio.in_mastering(ch, slot) {
            return Err("it listens to the whole mix: put it in main's mastering preview".into());
        }
        if self.sess.live.is_some() {
            return Err("a mixdown is being recorded: listen once it is done".into());
        }
        let rate = self.studio.engine.session().sample_rate.hz();
        let dir = TempDir::new("tangents-match");
        let capture = SessionCapture::start(Arc::clone(&self.sess.tap), &dir.join("heard.wav"), rate)?;
        let place = self.match_place(ch, slot);
        self.matching.listen = Some(Listening { place, capture, dir, frames: u64::from(LISTEN_S) * u64::from(rate), rate });
        Ok(())
    }

    /// A mixdown is being armed: the tap is its own now.
    pub(super) fn match_listen_end(&mut self) {
        if let Some(l) = self.matching.listen.take() {
            self.matching.said = Some((l.place, "listening ended: a mixdown is being recorded".into()));
        }
    }

    fn match_cancel(&mut self) {
        self.matching.listen = None;
        self.matching.said = None;
        if let Some(j) = &self.matching.job {
            j.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// `run` on a thread of its own, as the analysis of `side` for `place`.
    fn match_spawn(
        &mut self,
        place: Place,
        side: Side,
        name: Option<String>,
        listened: bool,
        run: impl FnOnce(&mut dyn FnMut(f32) -> bool) -> Result<Profile, String> + Send + 'static,
    ) -> Result<(), String> {
        let (progress, cancel, done) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(None)));
        let (at, stop, end) = (Arc::clone(&progress), Arc::clone(&cancel), Arc::clone(&done));
        let waker = self.wake.waker();
        let thread = std::thread::Builder::new()
            .name("tg-match analysis".into())
            .spawn(move || {
                let mut tell = |x: f32| {
                    at.store((x * 1000.0) as u32, Ordering::Relaxed);
                    !stop.load(Ordering::Relaxed)
                };
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut tell)))
                    .unwrap_or_else(|_| Err("the analysis failed unexpectedly".into()));
                *end.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
                waker.ping();
            })
            .map_err(|e| e.to_string())?;
        // (It runs on by itself: what it leaves is looked at on the tick.)
        #[cfg(not(test))]
        drop(thread);
        self.matching.job = Some(Job {
            place,
            side,
            name,
            listened,
            progress,
            cancel,
            done,
            #[cfg(test)]
            thread: Some(thread),
        });
        Ok(())
    }

    /// Upkeep: enough was listened to (it is analysed), an analysis ended (it is taken in).
    pub(super) fn match_tick(&mut self) {
        if let Some(l) = &self.matching.listen {
            if l.capture.ended() {
                let place = l.place.clone();
                self.matching.listen = None;
                self.matching.said = Some((place, "listening ended: the sample rate changed".into()));
            } else if l.capture.frames() >= l.frames {
                self.match_heard();
            }
        }
        let Some(j) = &self.matching.job else { return };
        if j.done.lock().unwrap_or_else(PoisonError::into_inner).is_none() {
            return;
        }
        // Its document may be gone (another project, the mixdown's page closed): let go of.
        let project = Scoped::main(&self.projects).meta.id == j.place.project;
        let page = self.sess.page.as_ref().filter(|p| p.doc.is_some()).map(|p| &p.meta.id);
        let on_page = j.place.page.is_some();
        if !project || j.place.page.as_ref().is_some_and(|id| page != Some(id)) {
            self.matching.job = None;
            return;
        }
        let done = Message::Match(MatchMsg::Done);
        let _ = if on_page { self.master_msg(MasterMsg::Inner(Box::new(done))) } else { self.handle(done) };
    }

    /// What was listened to goes to its analysis, through the mastering effects before the
    /// tg-match as they are now.
    fn match_heard(&mut self) {
        let Some(l) = self.matching.listen.take() else { return };
        let Listening { place, capture, dir, rate, .. } = l;
        let file = capture.path().to_path_buf();
        let r = capture.finish().and_then(|_| {
            let before = self.match_before(place.slot);
            let bpm = self.studio.bpm();
            self.match_spawn(place.clone(), Side::Mix, None, true, move |tell| {
                let r = work::heard(&file, rate, bpm, &before, tell);
                drop(dir);
                r
            })
        });
        self.matching.said = r.err().map(|e| (place, e));
    }

    /// The finished analysis into its tg-match's parameters (and the reference's name with
    /// them): one undo step. What could not be analysed is said in the panel.
    fn match_done(&mut self) {
        let Some(job) = self.matching.job.take() else { return };
        let Some(r) = job.done.lock().unwrap_or_else(PoisonError::into_inner).take() else {
            self.matching.job = Some(job);
            return;
        };
        let Place { ch, slot, .. } = job.place;
        let profile = match r {
            Ok(p) => p,
            Err(e) if e == work::CANCELLED => return,
            Err(e) => {
                let e = if job.listened && e.contains("silent") { format!("{e} (play the song while it listens)") } else { e };
                self.matching.said = Some((job.place, e));
                return;
            }
        };
        if self.studio.insert(ch, slot).is_none_or(|i| i.plugin != MATCH_INFO.id) {
            self.status = Some(("tg-match is not where it was: its analysis was let go of".into(), std::time::Instant::now()));
            return;
        }
        let values = stored(job.side, &profile);
        let r = self.studio.action("tg-match", |s, k| s.set_fx_params(k, ch, slot, &values, job.name.as_deref()));
        self.report(r);
        self.matching.said = None;
    }

    /// tg-match's panel: the reference and the mix (what each is, and its action), what is under
    /// way, the graph, and the settings.
    pub(super) fn tg_match(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        let target = Target::Fx(ch, slot);
        let ink = self.channel_color(ch);
        let head = self.player.position();
        let kept = |id: &str| self.studio.fx_param(ch, slot, id);
        let (reference, mix) = (profile_of(Side::Reference, kept), profile_of(Side::Mix, kept));
        let set = settings_of(|id| self.studio.fx_sounding(ch, slot, id, head));
        let plan = Plan::of(&reference, &mix, &set);
        let place = self.match_place(ch, slot);
        let job = self.matching.job.as_ref().filter(|j| j.place == place);
        let listening = self.matching.listen.as_ref().filter(|l| l.place == place);
        let free = !self.matching.busy();
        let small = |s: String, c: iced::Color| text(s).type_size(theme::CAPTION).color(c);
        let facts = |p: &Profile| p.known().then(|| format!("{} · {} lufs", length(p.secs), crate::ui::brick::lufs_text(p.lufs)));
        let entry = |title: &'static str, what: String, facts: Option<String>, action: Element<'static, Message>| {
            let title = small(title.into(), theme::text_faint()).wrapping(text::Wrapping::None);
            let mut words = column![title, text(what).type_size(TEXT_SM).color(theme::text()).wrapping(text::Wrapping::None)].spacing(1);
            if let Some(f) = facts {
                words = words.push(small(f, theme::text_dim()).wrapping(text::Wrapping::None));
            }
            row![container(words).width(Length::Fill).clip(true), action].spacing(8).align_y(Alignment::Center)
        };
        // The reference: what it is, and "choose…".
        let name = self.studio.insert(ch, slot).and_then(|i| reference_name(&i));
        let what = match (name, reference.known()) {
            (Some(n), true) => n,
            (None, true) => "analysed".into(),
            _ => "none yet".into(),
        };
        let choose = controls::action("choose…", free.then_some(Message::Match(MatchMsg::Choose(ch, slot))));
        let mut col = column![entry("reference", what, facts(&reference), choose)].spacing(8);
        // The mix: a mixdown's file is analysed; a project is listened to.
        let on_page = place.page.is_some();
        let (label, press) =
            if on_page { ("analyse".to_string(), MatchMsg::Analyse(ch, slot)) } else { (format!("listen {LISTEN_S} s"), MatchMsg::Listen(ch, slot)) };
        let what = if mix.known() { if on_page { "analysed" } else { "listened to" } } else { "not yet" };
        col = col.push(entry("mix", what.into(), facts(&mix), controls::action(label, free.then_some(Message::Match(press)))));
        // What is under way, with its cancel.
        let under_way = match (job, listening) {
            (Some(j), _) => {
                let what = if j.side == Side::Reference { "the reference" } else { "the mix" };
                Some(format!("analysing {what}… {:.0}%", f64::from(j.progress.load(Ordering::Relaxed)) / 10.0))
            }
            (None, Some(l)) => Some(format!("listening… {:.0} of {LISTEN_S} s · play the song", l.capture.seconds().floor())),
            _ => None,
        };
        if let Some(words) = under_way {
            let cancel = controls::action("cancel", Some(Message::Match(MatchMsg::Cancel)));
            col = col.push(row![small(words, theme::accent()), space().width(Length::Fill), cancel].spacing(8).align_y(Alignment::Center));
        }
        if let Some((_, e)) = self.matching.said.as_ref().filter(|(p, _)| *p == place) {
            col = col.push(small(e.clone(), theme::error()));
        }
        // The graph, and under it what is done to the level and the side.
        let both = reference.known() && mix.known();
        let under = if both {
            (format!("level {:+.1} db", set.amount * plan.level_db), format!("side {:+.1} db", set.amount * plan.side_db))
        } else {
            Default::default()
        };
        let graph = graph_ui::view(Graph { reference, mix, plan, amount: set.amount, ink });
        col = col.push(pads::alone(Some("spectrum"), graph, under, self.pad_side(false)));
        for note in self.match_notes(ch, slot, &reference, &mix, &plan, &set) {
            col = col.push(small(note, theme::text_faint()));
        }
        // The settings: six sliders and the level's switch.
        let inner = pads::inner(self.pane_w());
        let width = ((inner - 5.0 * 4.0) / 6.0).floor().clamp(34.0, super::panel::PARAM_W);
        let setting = |id: &'static str, label: &str, says: &dyn Fn(f32) -> String| {
            let Some(p) = MATCH_INFO.param(id) else { return Element::from(space()) };
            let v = self.moved_or(&self.param_press(target, id, ch), 0, kept(id).unwrap_or(p.default));
            let mut f = Fader::new(p.to_normalized(v), says(v));
            f.label = Some(label.to_string());
            f.width = width;
            f.height = super::panel::PARAM_H;
            f.automated = self.studio.fx_automated(ch, slot, id);
            f.color = ink;
            self.param_bound(target, id, ch, f)
        };
        let percent = |v: f32| format!("{:.0}%", v * 100.0);
        let sliders = row![
            setting("amount", "amount", &percent),
            setting("smoothing", "smooth", &smoothing_text),
            setting("limit", "limit", &|v| format!("{v:.1} db")),
            setting("width", "width", &percent),
            setting("low", "low", &hz_text),
            setting("high", "high", &hz_text),
        ]
        .spacing(4);
        let level = kept("level").unwrap_or(1.0) >= 0.5;
        let switch = self.bound_toggle(
            self.mix_axes(target, "level", ch),
            None,
            level,
            move |on, mark, press| {
                button(row![controls::led(on, theme::accent(), true), text("level").type_size(TEXT_SM)].spacing(5).align_y(Alignment::Center))
                    .padding([2, 4])
                    .style(controls::toggle_style_mark(on, mark))
                    .on_press(press)
                    .into()
            },
            move |i| Message::Match(MatchMsg::Set(ch, slot, "level", i as f32)),
        );
        let says = small("match the loudness".into(), theme::text_faint()).wrapping(text::Wrapping::None);
        col.push(sliders).push(row![switch, space().width(Length::Fill), says].spacing(10).align_y(Alignment::Center)).into()
    }

    /// What the panel says about the match as it is: a reference or a mix without a side, a
    /// reference that ends early, and a level raised with no limiter after it.
    fn match_notes(&self, ch: Channel, slot: usize, reference: &Profile, mix: &Profile, plan: &Plan, set: &Settings) -> Vec<String> {
        let mut notes = Vec::new();
        if !(reference.known() && mix.known()) {
            return notes;
        }
        if !reference.has_side() {
            notes.push("a mono reference: the width is left as it is".into());
        } else if !mix.has_side() {
            notes.push("a mono mix stays mono".into());
        }
        if let Some(hz) = ends_under(reference, set.high_hz) {
            notes.push(format!("the reference ends at {}: the correction fades out above it", hz_text(hz)));
        }
        let limited = self.studio.effects(ch).iter().any(|f| f.slot > slot && !f.bypass && f.plugin == BRICK_INFO.id);
        if set.amount * plan.level_db > 0.5 && !limited {
            notes.push("louder than it was: put tg-brick after it to hold the peaks".into());
        }
        notes
    }

    /// The screenshot state `match`: main's tg-match with a reference and a mix analysed (a
    /// brighter, wider, louder reference), as if both had just been done.
    pub(crate) fn look_match(&mut self, slot: usize) {
        let shape = |tilt: f32, bump: f32| {
            std::array::from_fn(|i| {
                let x = i as f32;
                if (6..=61).contains(&i) {
                    -34.0 - 0.38 * x + tilt * (x - 30.0) + bump * (-(x - 20.0).powi(2) / 40.0).exp() + 1.2 * (x * 0.9).sin()
                } else {
                    -150.0
                }
            })
        };
        let reference = Profile { bands: shape(0.16, -2.0), lufs: -9.6, side_db: -8.5, secs: 222.0 };
        let mix = Profile { bands: shape(0.0, 4.0), lufs: -14.3, side_db: -11.0, secs: LISTEN_S as f32 };
        let mut values = stored(Side::Reference, &reference);
        values.extend(stored(Side::Mix, &mix));
        let r = self.studio.action("look", |s, k| s.set_fx_params(k, Channel::Main, slot, &values, Some("reference.wav")));
        self.report(r);
    }

    /// Waits for the analysis under way and takes it in (tests: no sleeping).
    #[cfg(test)]
    pub(super) fn match_wait(&mut self) {
        if let Some(t) = self.matching.job.as_mut().and_then(|j| j.thread.take()) {
            let _ = t.join();
        }
        self.match_tick();
    }
}

/// The message of a mixdown's panel's own control (see `mastering_panel`).
#[cfg(test)]
pub(super) fn on_page(m: MatchMsg) -> Message {
    Message::Sess(SessMsg::Master(MasterMsg::Inner(Box::new(Message::Match(m)))))
}
