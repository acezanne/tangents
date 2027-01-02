//! tg-plate's window as a plugin shows it in another host (see `apps/tangents-clap`): the app's
//! own views of the plate, played by hand as in the app, over a [`Link`] to the plugin instead of
//! the app's project.
//!
//! **What is here so far.** The plate over all of the window: live (the 3D model, knocked,
//! turned and scaled as in the app, its marks dragged along it, shaken by what it sounds) or as
//! the schematic the inspector draws (lines, still), chosen at the upper left. The panels, the
//! controls under the plate and the gamepad are to come.
//!
//! **The link.** The window never touches the device. It reads the parameters' values, says
//! which it takes hold of, moves and lets go (a host records that as automation), sends what the
//! hand does as the controllers the device takes it by, and reads what the device last did. All
//! of that is the plugin's to carry between the host's threads.
//!
//! **Time.** Nothing tells a window in a host that a parameter moved or the plate sounded, so it
//! looks: [`Window::subscription`] ticks, and each tick reads the link again and has the window
//! drawn. A window that cannot be seen is not ticked ([`Link::shown`]), and one whose ticks are
//! long in being taken (the host's main thread, which draws it, has its hands full) is ticked
//! less often: the window is never what keeps its host from its own work.

use crate::app::contraption::PlateTab;
use crate::ui::contraption3d::{self, Air, Hand, Handle};
use crate::ui::controls;
use crate::ui::knob::KnobInput;
use crate::ui::object3d::camera::Eye;
use crate::ui::place_pad::Mark;
use crate::ui::theme;
use crate::ui::xy::{self, XyInput};
use iced::widget::{container, row, stack};
use iced::{Element, Length, Size, Subscription, Task, Theme};
use soundcraft_dsp::plugins::contraption::{Contraption, ContraptionReading, hand};
use soundcraft_dsp::plugins::plate;
use soundcraft_dsp::plugins::pop::aim_value;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How often the window looks at the link.
const LOOK: Duration = Duration::from_millis(33);
const LOOK_PAD: Duration = Duration::from_millis(16);
/// And while the plate is in its eco mode.
const LOOK_ECO: Duration = Duration::from_millis(66);
/// A look taken later than this was kept waiting: the thread that draws the window is busy.
const LATE: Duration = Duration::from_millis(50);
/// The longest the window rests between two looks for that.
const REST_MOST: Duration = Duration::from_millis(1000);
/// The window's first size, and the least it is useful at (points).
pub const SIZE: (f32, f32) = (1100.0, 680.0);
/// The room the bar under the plate takes of the plate's place.
const BAR_ROOM: f32 = 124.0;
pub const LEAST: (f32, f32) = (760.0, 480.0);

/// What a window needs of the plugin it is the window of. Called on the window's thread only;
/// what it reaches is shared with the host's other threads.
pub trait Link: Send + Sync + 'static {
    /// Played by notes only, with no sound coming in (so: no transducer on the plate).
    fn instrument(&self) -> bool;
    /// The parameter's value now, in the device's own units (its default if there is none such).
    fn value(&self, id: &str) -> f32;
    /// The hand takes hold of the parameter (`true`) or lets it go: what it sets between the
    /// two is one gesture to the host.
    fn hold(&self, id: &str, held: bool);
    /// Sets the parameter, in the device's own units: the device and the host both hear of it.
    fn set(&self, id: &str, value: f32);
    /// A controller message to the device (the hand's, see [`hand`]).
    fn control(&self, controller: u8, value: u8);
    /// What the device last did as it sounded (none: it has not played yet).
    fn sounds(&self) -> Option<ContraptionReading>;
    /// The last of what the device played, oldest first, for the line under the wordmark
    /// (left empty: none is drawn).
    fn wave(&self, into: &mut Vec<f32>);
    /// Whether anything of the window can be seen now (asked from any thread). A window that
    /// cannot be is neither looked at nor drawn.
    fn shown(&self) -> bool {
        true
    }
    /// The room the host has given the window since this was last asked (points; none: the same
    /// as before). The window makes itself that large.
    fn room(&self) -> Option<(f32, f32)>;
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// Time to look at the link again (and when that was said).
    Look(Instant),
    /// The live model (`true`) or the schematic.
    Live(bool),
    Hand(Hand),
    /// A drag on what is placed at these two parameters.
    Mark(&'static [&'static str; 2], XyInput),
    /// The microphones moved by their holder.
    Air(Air),
    /// A control of the panel or the bar.
    Panel(panel::PanelMsg),
    /// How the window looks.
    Display(display::DisplayMsg),
    /// The gamepad's section.
    Pad(gamepad::PadMsg),
    /// Nothing to do (a press on what cannot be moved).
    Idle,
}

pub struct Window {
    link: Arc<dyn Link>,
    live: bool,
    /// The plate as its parameters last said it, and what it last did.
    plate: Contraption,
    sounds: Option<ContraptionReading>,
    /// How many of the hand's strikes were sent (1 … 127, round and round: the device takes a
    /// changed number as a new strike).
    sent: u8,
    /// The panel's tab, whether it shows two columns, and whether notes move the exciters.
    tab: PlateTab,
    two: bool,
    animate: bool,
    /// The plate's wobble is shown tamer.
    calm: bool,
    /// The window's size (points), as the host last gave it.
    size: (f32, f32),
    pad: gamepad::Pad,
    /// How the model stands.
    eye: Eye,
    display_open: bool,
    /// The last of what the device played, for the line under the wordmark.
    wave: Vec<f32>,
    /// How long the looks rest beyond their pace (milliseconds), for the thread that sends them.
    rest: Arc<AtomicU64>,
}

impl Window {
    pub fn new(link: Arc<dyn Link>) -> Window {
        display::dress();
        let plate = plate_of(link.as_ref());
        Window {
            sounds: link.sounds(),
            link,
            live: true,
            plate,
            sent: 0,
            tab: PlateTab::default(),
            two: false,
            animate: true,
            calm: false,
            size: SIZE,
            pad: gamepad::Pad::default(),
            eye: Eye::default(),
            display_open: false,
            wave: Vec::new(),
            rest: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Look(said) => {
                self.rest.store(rest_after(said.elapsed()).as_millis() as u64, Ordering::Relaxed);
                display::dress();
                self.link.wave(&mut self.wave);
                self.pad_tick(Instant::now());
                self.plate = plate_of(self.link.as_ref());
                self.sounds = self.link.sounds();
                if let Some((w, h)) = self.link.room() {
                    self.size = (w.max(LEAST.0), h.max(LEAST.1));
                    return iced::window::resize(iced::window::Id::unique(), Size::new(w.max(LEAST.0), h.max(LEAST.1)));
                }
            }
            Msg::Live(on) => self.live = on,
            Msg::Panel(m) => {
                self.panel_update(m);
                self.plate = plate_of(self.link.as_ref());
            }
            Msg::Display(m) => self.display_update(m),
            Msg::Hand(h) => self.hand(h),
            Msg::Pad(m) => {
                self.pad_update(m);
                self.plate = plate_of(self.link.as_ref());
            }
            Msg::Mark(ids, input) => {
                self.mark(ids, input);
                self.plate = plate_of(self.link.as_ref());
            }
            Msg::Air(air) => {
                self.air(air);
                self.plate = plate_of(self.link.as_ref());
            }
            Msg::Idle => {}
        }
        Task::none()
    }

    /// What the hand did, to the device.
    fn hand(&mut self, h: Hand) {
        self.sent = self.sent % 127 + 1;
        for (controller, value) in hand_controls(h, self.sent) {
            self.link.control(controller, value);
        }
    }

    /// A drag on a mark, as its pad in the app takes one: both of its parameters held from the
    /// press to the release, moved together.
    fn mark(&self, ids: &'static [&'static str; 2], input: XyInput) {
        let [Some(x), Some(y)] = ids.map(panel::param) else { return };
        let at = (x.to_normalized(self.link.value(x.id)), y.to_normalized(self.link.value(y.id)));
        let to = match input {
            XyInput::Begin(to) => {
                ids.iter().for_each(|id| self.link.hold(id, true));
                to
            }
            XyInput::Drag { dx, dy, fine } => Some(xy::dragged(at, dx, dy, fine)),
            XyInput::End => {
                ids.iter().for_each(|id| self.link.hold(id, false));
                None
            }
            XyInput::Reset | XyInput::Context(_) => None,
        };
        if let Some(to) = to.filter(|to| *to != at) {
            self.link.set(x.id, x.from_normalized(to.0));
            self.link.set(y.id, y.from_normalized(to.1));
        }
    }

    /// The microphones moved: all the parameters of the part taken held from the press to the release.
    fn air(&self, air: Air) {
        let params = air.grip.ids().iter().filter_map(|id| panel::param(id)).zip(air.values);
        match air.input {
            XyInput::Begin(_) => params.for_each(|(p, _)| self.link.hold(p.id, true)),
            XyInput::End => params.for_each(|(p, _)| self.link.hold(p.id, false)),
            XyInput::Drag { .. } => {
                for (p, v) in params.map(|(p, v)| (p, p.clamp(v))).filter(|(p, v)| *v != self.link.value(p.id)) {
                    self.link.set(p.id, v);
                }
            }
            XyInput::Reset => params.for_each(|(p, v)| panel::set_once(self.link.as_ref(), p, v)),
            XyInput::Context(_) => {}
        }
    }

    /// What is placed on the plate, and the parameters that place each.
    fn marks(&self) -> Vec<(Mark, soundcraft_dsp::plugins::contraption::Spot, &'static [&'static str; 2])> {
        crate::app::contraption::marks(&self.plate, true, !self.link.instrument())
    }

    pub fn view(&self) -> Element<'_, Msg> {
        let marks = self.marks();
        let handles: Vec<Handle> = marks.iter().map(|(mark, at, _)| Handle { mark: *mark, body: at.body.unwrap_or(0), at: [at.x, at.y] }).collect();
        let model: Element<'_, Msg> = if self.live {
            let ids: Vec<_> = marks.iter().map(|(_, _, ids)| *ids).collect();
            contraption3d::view(contraption3d::View {
                contraption: self.plate,
                springs: false,
                body: theme::accent(),
                inlay: theme::curve_ink(crate::model::theme::CurveColour::Pink),
                dark: theme::is_dark(),
                handles,
                sounds: self.sounds,
                animate: self.animate,
                calm: self.calm,
                set_off: self.pad.struck,
                // (Nothing round it to dim: the window is its own.)
                aura: 0.0,
                // (The bar lies over its foot.)
                room: [0.0, 0.0, 0.0, BAR_ROOM],
                back: theme::background(),
                eye: Some(&self.eye),
                on_hand: Msg::Hand,
                on_wheel: Box::new(|wheel, dir, fine| Msg::Panel(panel::PanelMsg::Fade(wheel.id(), KnobInput::Step { dir, fine }))),
                on_air: Box::new(Msg::Air),
                on_mark: Box::new(move |i, input| ids.get(i).map_or(Msg::Idle, |ids| Msg::Mark(ids, input))),
            })
        } else {
            container(contraption3d::wire(self.plate, handles, theme::text_dim()))
                .padding(iced::Padding { top: 48.0, right: 48.0, bottom: BAR_ROOM, left: 48.0 })
                .into()
        };
        let choice = controls::group(vec![
            ("live 3d".to_string(), self.live, Some(Msg::Live(true))),
            ("schematic".to_string(), !self.live, Some(Msg::Live(false))),
        ]);
        let back = |_: &Theme| container::Style { background: Some(theme::background().into()), ..container::Style::default() };
        let bar = container(self.bar(self.size.0 - self.panel_width()))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .align_bottom(Length::Fill)
            .padding(16);
        let plate = stack![container(model).width(Length::Fill).height(Length::Fill).style(back), bar, container(choice).padding(14)];
        row![plate, self.panel()].into()
    }

    pub fn theme(&self) -> Theme {
        theme::theme()
    }

    pub fn subscription(&self) -> Subscription<Msg> {
        // (Oftener while a gamepad pushes things along.)
        let every = if self.pad.on() {
            LOOK_PAD
        } else if self.link.value("eco") >= 0.5 {
            LOOK_ECO
        } else {
            LOOK
        };
        Subscription::run_with(Looks { link: Arc::clone(&self.link), every, rest: Arc::clone(&self.rest) }, looks)
    }
}

/// How long the looks rest after one that was taken `late`: none while the window is drawn as
/// soon as it asks, else four times as long as it was kept waiting (so that at least that share
/// of the thread's time is not the window's), a second at most.
fn rest_after(late: Duration) -> Duration {
    if late < LATE { Duration::ZERO } else { (late * 4).min(REST_MOST) }
}

/// What the looks are sent by: a thread of their own that sleeps between them.
struct Looks {
    link: Arc<dyn Link>,
    every: Duration,
    rest: Arc<AtomicU64>,
}

impl Hash for Looks {
    /// (One window has one link: only the pace tells two of its subscriptions apart.)
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.every.hash(state);
    }
}

/// The looks as a stream: one each `every`, later by the rest asked for, and none while the
/// window cannot be seen. The thread ends with the stream.
fn looks(l: &Looks) -> iced::futures::channel::mpsc::UnboundedReceiver<Msg> {
    let (tx, rx) = iced::futures::channel::mpsc::unbounded();
    let (link, every, rest) = (Arc::clone(&l.link), l.every, Arc::clone(&l.rest));
    let sent = std::thread::Builder::new().name("tg-plate looks".into()).spawn(move || {
        while !tx.is_closed() {
            std::thread::sleep(every + Duration::from_millis(rest.load(Ordering::Relaxed)));
            if link.shown() && tx.unbounded_send(Msg::Look(Instant::now())).is_err() {
                break;
            }
        }
    });
    if sent.is_err() {
        // (No thread to be had: the window stays as it was first drawn.)
        crate::applog::line("tg-plate's window: no thread for its looks");
    }
    rx
}

/// The plate the link's parameters say.
fn plate_of(link: &dyn Link) -> Contraption {
    plate::of(|id| Some(link.value(id)))
}

/// What the hand did as the controllers the device takes it by, the `n`th strike sent (as the
/// app sends them to a track's device, see `app::contraption`).
fn hand_controls(h: Hand, n: u8) -> Vec<(u8, u8)> {
    let share = |v: f32| (v.clamp(0.0, 1.0) * 127.0).round() as u8;
    let body = |b: usize| u8::try_from(b).unwrap_or(0);
    let aim = |a: f32| aim_value(2.0 * a - 1.0);
    match h {
        Hand::Grab => vec![(hand::HOLD, 127)],
        Hand::Drop => vec![(hand::HOLD, 0)],
        Hand::Knock { body: b, at, strength } => {
            vec![
                (hand::WITH, 0),
                (hand::BODY, body(b)),
                (hand::X, aim(at[0])),
                (hand::Y, aim(at[1])),
                (hand::HARD, share(strength)),
                (hand::KNOCK, n),
            ]
        }
        Hand::Trigger { exciter, strength } => {
            vec![(hand::WITH, u8::try_from(exciter + 1).unwrap_or(0)), (hand::HARD, share(strength)), (hand::KNOCK, n)]
        }
        Hand::Play { body: b, at, strength } => vec![
            (hand::WITH, 0),
            (hand::BODY, body(b)),
            (hand::X, aim(at[0])),
            (hand::Y, aim(at[1])),
            (hand::HARD, share(strength)),
            (hand::KNOCK, n),
            (hand::KEEP, 127),
        ],
        Hand::Aim { body: b, at } => vec![(hand::BODY, body(b)), (hand::X, aim(at[0])), (hand::Y, aim(at[1]))],
        Hand::Rest => vec![(hand::KEEP, 0)],
        Hand::Roll { exciter: e, press, strength } => {
            vec![(hand::WITH, u8::try_from(e + 1).unwrap_or(0)), (hand::HARD, share(strength)), (hand::ROLL, share(press))]
        }
        Hand::Held { on, strength } => vec![(hand::HARD, share(strength)), (hand::HELD, u8::from(on[0]) | u8::from(on[1]) << 1)],
        Hand::Twang { body: b, at, strength } => {
            vec![(hand::BODY, body(b)), (hand::X, aim(at[0])), (hand::Y, aim(at[1])), (hand::HARD, share(strength)), (hand::PLUCK, n)]
        }
        Hand::Pull { body: b, pull, height } => vec![
            (hand::HOLD, 0),
            (hand::BODY, body(b)),
            (hand::X, aim_value(pull[0])),
            (hand::Y, aim_value(pull[1])),
            (hand::HARD, share(height)),
            (hand::PLUCK, n),
        ],
    }
}

/// Where the plugin is, told by its host: the fonts are looked for inside it (a macOS bundle's
/// `Contents/Resources/fonts`, as in the app's), before the places the app looks in.
pub fn found_at(plugin: &std::path::Path) {
    crate::ui::fonts::also_in(plugin.join("Contents").join("Resources").join("fonts"));
}

mod display;
mod gamepad;
mod panel;
#[cfg(test)]
mod tests;
