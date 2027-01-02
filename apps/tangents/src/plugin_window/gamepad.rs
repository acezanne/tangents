//! A gamepad on the plate of a plugin's window: the app's own mapping (`app::plate_pad`: sticks
//! place the exciters, bumpers set them off, triggers size the plate, the sticks pressed go
//! through the heads' materials, the d-pad through thickness and the plate's material, the
//! touchpad pressed switches snap back; on a cymbal the bumpers' pulse, the triggers' rebound and roll), set through the window's [`Link`] as its hand is.
//!
//! **Nothing is read until it is switched on** in the window: only then are the system's
//! gamepads opened (a host may be asked for leave to read them), by the app's own reader
//! (`controls::thread`). The reader is one for the whole host however many windows are open, and
//! stops with the last window that has it on. It is not known which window a pad is meant
//! for: each one that is switched on is played, so it is for one at a time.

use super::panel::{param, set_once};
use super::{Msg, Window};
use crate::app::plate_pad::{BRING_IN, FIRST, HEADS, LONGEST, MATERIAL, Moves, Plays, STRIKE, TAP, pushes};
use crate::controls::pads::canonical;
use crate::controls::thread::{Controls, Settings};
use crate::controls::{Control, Hub, PadButton, PadInput};
use crate::ui::chevron;
use crate::ui::contraption3d::Hand;
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{Column, button, column, container, row, space, text};
use iced::{Alignment, Element, Length};
use soundcraft_dsp::plugins::contraption::{EXCITERS, Kind};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Instant;

const HOW_MANY: &str = "exciters";

/// What the gamepad's section did.
#[derive(Clone, Debug)]
pub enum PadMsg {
    /// The gamepad plays this plate, or not.
    On(bool),
    /// Its settings and how to set it up, shown or folded away.
    Open(bool),
    Snap(bool),
}

/// The host's one reader of the gamepads, while any window has its gamepad on.
struct Reader {
    hub: Arc<Hub>,
    controls: Mutex<Controls>,
}

impl Reader {
    /// The one there is, or a new one.
    fn shared() -> Arc<Reader> {
        static READER: Mutex<Weak<Reader>> = Mutex::new(Weak::new());
        let mut held = READER.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(reader) = held.upgrade() {
            return reader;
        }
        let controls = Controls::start(Settings::default());
        // (Its sticks and triggers are followed all the time, not only its buttons.)
        controls.hub.watch(true);
        let reader = Arc::new(Reader { hub: Arc::clone(&controls.hub), controls: Mutex::new(controls) });
        *held = Arc::downgrade(&reader);
        reader
    }

    /// The first gamepad connected, and why there may be none.
    fn pad(&self) -> (Option<String>, Option<String>) {
        let status = self.controls.lock().unwrap_or_else(PoisonError::into_inner).status();
        (status.pads.first().map(|p| p.name.clone()), status.pad_error)
    }
}

/// A window's gamepad.
#[derive(Default)]
pub struct Pad {
    reader: Option<Arc<Reader>>,
    open: bool,
    /// The sticks and triggers hold what they move away from where it was, and let it back.
    snap: bool,
    /// The hub's count when it was switched on: what a stick sent before is no push.
    since: u64,
    /// The gamepad there is, and why there may be none.
    name: Option<String>,
    error: Option<String>,
    /// A push under way: what it has moved, and when it last went on.
    push: Option<(Moves, Instant)>,
    /// What is left to go of a tap of the d-pad.
    tap: f32,
    /// How often its bumpers have set each exciter off, for the picture.
    pub struck: [(u32, f32); EXCITERS],
    /// How hard the exciters are rolled and which bumpers are held, on a cymbal.
    rolls: [f32; EXCITERS],
    down: [bool; EXCITERS],
    grabs: bool,
    /// What it last chose ("plate: copper"), said in its section.
    said: Option<String>,
}

impl Pad {
    pub fn on(&self) -> bool {
        self.reader.is_some()
    }
}

impl Window {
    pub(super) fn pad_update(&mut self, msg: PadMsg) {
        match msg {
            PadMsg::Open(open) => self.pad.open = open,
            PadMsg::Snap(snap) => self.pad.snap = snap,
            PadMsg::On(true) if !self.pad.on() => {
                let reader = Reader::shared();
                self.pad.since = reader.hub.with_raw(|r| r.count);
                // (What was pressed before is not for this plate.)
                reader.hub.take_presses();
                self.pad.reader = Some(reader);
            }
            PadMsg::On(true) => {}
            PadMsg::On(false) => {
                self.pad_rest();
                self.pad = Pad { open: self.pad.open, snap: self.pad.snap, ..Pad::default() };
            }
        }
    }

    /// Whether the plate has its second exciter; `wanted` and it has not: it is brought in.
    fn pad_second(&mut self, wanted: bool) -> bool {
        if self.link.value(HOW_MANY) >= 0.5 {
            return true;
        }
        if wanted && let Some(p) = param(HOW_MANY) {
            set_once(self.link.as_ref(), p, 1.0);
            self.pad.said = Some("the second exciter is on".into());
        }
        false
    }

    fn pad_strike(&mut self, exciter: usize) {
        if let Some((count, hard)) = self.pad.struck.get_mut(exciter) {
            (*count, *hard) = (count.wrapping_add(1), STRIKE);
        }
        self.hand(Hand::Trigger { exciter, strength: STRIKE });
    }

    /// The next (or the last) of the choices of `id`, round and round.
    fn pad_next(&mut self, id: &'static str, on: bool) {
        let Some(p) = param(id) else { return };
        let many = p.choices.len().max(1);
        let now = self.link.value(id).round().max(0.0) as usize;
        let next = (now + if on { 1 } else { many - 1 }) % many;
        set_once(self.link.as_ref(), p, next as f32);
        let whose = HEADS.iter().position(|h| *h == id).map_or("plate".to_string(), |e| format!("exciter {}", e + 1));
        self.pad.said = Some(format!("{whose}: {}", p.choices.get(next).copied().unwrap_or_default()));
    }

    fn pad_press(&mut self, button: PadButton) {
        match button {
            PadButton::LeftShoulder => self.pad_strike(0),
            PadButton::RightShoulder => {
                self.pad_second(true);
                self.pad_strike(1);
            }
            PadButton::LeftThumb => self.pad_next(HEADS[0], true),
            // (Brought in, it is first seen as it is.)
            PadButton::RightThumb => {
                if self.pad_second(true) {
                    self.pad_next(HEADS[1], true);
                }
            }
            PadButton::DPadLeft | PadButton::DPadRight => self.pad_next(MATERIAL, button == PadButton::DPadRight),
            PadButton::DPadUp | PadButton::DPadDown => self.pad.tap = if button == PadButton::DPadUp { TAP } else { -TAP },
            PadButton::Touchpad if self.pad_round() => self.pad_grab(true),
            PadButton::Touchpad => self.pad.snap = !self.pad.snap,
            _ => {}
        }
    }

    /// Sets what a push has moved to where it has it now.
    fn pad_write(&self, moves: &Moves) {
        for (id, n) in &moves.at {
            let Some(p) = param(id) else { continue };
            // (Back home is the very value it had, not that of its rounded travel.)
            let home = moves.home.iter().find(|h| h.0 == *id && h.1 == *n).map(|h| h.2);
            let to = p.clamp(home.unwrap_or_else(|| p.from_normalized(*n)));
            if to != self.link.value(id) {
                self.link.set(id, to);
            }
        }
    }

    /// The device told which exciters are held, if others are than before.
    fn pad_hold(&mut self, on: [bool; EXCITERS]) {
        if std::mem::replace(&mut self.pad.down, on) != on {
            self.hand(Hand::Held { on, strength: STRIKE });
        }
    }

    /// The device told how hard its exciters are rolled, those that changed.
    fn pad_roll(&mut self, rolls: [f32; EXCITERS]) {
        let was = std::mem::replace(&mut self.pad.rolls, rolls);
        for exciter in (0..EXCITERS).filter(|e| was[*e] != rolls[*e]) {
            self.hand(Hand::Roll { exciter, press: rolls[exciter], strength: STRIKE });
        }
    }

    /// Whether a cymbal is played.
    fn pad_round(&self) -> bool {
        self.link.value("body") >= 0.5
    }

    /// The touchpad holds the cymbal, or lets go of it.
    fn pad_grab(&mut self, on: bool) {
        if std::mem::replace(&mut self.pad.grabs, on) != on {
            self.hand(if on { Hand::Grab } else { Hand::Drop });
        }
    }

    /// No gamepad any more: nothing is held, nothing pushed.
    fn pad_rest(&mut self) {
        self.pad_hold([false; EXCITERS]);
        self.pad_grab(false);
        self.pad_roll([0.0; EXCITERS]);
        self.pad_let_go();
    }

    /// Everything at rest: what snaps back is back, and the push is over.
    fn pad_let_go(&mut self) {
        let Some((mut moves, _)) = self.pad.push.take() else { return };
        self.pad.tap = 0.0;
        if moves.let_go(self.pad.snap) {
            self.pad_write(&moves);
        }
        for (id, _) in &moves.at {
            self.link.hold(id, false);
        }
    }

    /// At each look: its presses are acted on, and what its sticks, triggers and d-pad push goes on.
    pub(super) fn pad_tick(&mut self, now: Instant) {
        let Some(reader) = self.pad.reader.clone() else { return };
        (self.pad.name, self.pad.error) = reader.pad();
        let presses = reader.hub.take_presses();
        let Some(pad) = self.pad.name.clone() else {
            self.pad_rest();
            return;
        };
        for press in presses {
            if let Control::Pad { pad: Some(from), input: PadInput::Button { button } } = press
                && canonical(&from) == canonical(&pad)
            {
                self.pad_press(button);
            }
        }
        let yaw = self.eye.now().filter(|_| self.live).map(|s| s.turn[0]);
        let plays = Plays { round: self.pad_round(), yaw, shape: self.link.value("shape"), rolls: self.pad.rolls };
        let mut pushed = pushes(&reader.hub, &pad, self.pad.since, self.pad.tap, plays);
        let second = pushed.round && pushed.triggers[1] > 0.0;
        if (pushed.right > 0.0 || second) && !self.pad_second(second || pushed.right >= BRING_IN) {
            pushed.what.retain(|(id, _)| !id.starts_with("exciter2"));
        }
        // A cymbal's bumpers go on striking while they are held, and its triggers roll.
        self.pad_hold(pushed.down.map(|d| d && pushed.round));
        self.pad_roll(pushed.rolls);
        self.pad_grab(pushed.grab && pushed.round);
        if pushed.what.is_empty() {
            self.pad_let_go();
            return;
        }
        let (mut moves, last) = self.pad.push.take().unwrap_or_else(|| (Moves::default(), now.checked_sub(FIRST).unwrap_or(now)));
        // What joins in is taken hold of: one gesture until everything rests.
        for (id, _) in &pushed.what {
            if !moves.at.iter().any(|(i, _)| i == id)
                && let Some(p) = param(id)
            {
                let v = self.link.value(id);
                let at = p.to_normalized(v);
                moves.at.push((*id, at));
                if !moves.home.iter().any(|h| h.0 == *id) {
                    moves.home.push((*id, at, v));
                }
                self.link.hold(id, true);
            }
        }
        let dt = now.saturating_duration_since(last).min(LONGEST).as_secs_f32();
        moves.go(dt, &pushed, self.pad.snap, &mut self.pad.tap);
        self.pad_write(&moves);
        self.pad.push = Some((moves, now));
    }

    /// The gamepad's section at the top of the panel: its icon and what it is doing, switched on
    /// and off there, and unfolded its snap back switch and how it is set up and played.
    pub(super) fn pad_section(&self) -> Element<'_, Msg> {
        let pad = &self.pad;
        let (ink, words) = match (pad.on(), &pad.name) {
            (false, _) => (theme::text_faint(), "gamepad off".to_string()),
            (true, None) => (theme::text_dim(), pad.error.clone().map_or("no gamepad connected".to_string(), |e| e.to_lowercase())),
            (true, Some(name)) => (theme::text(), format!("{} plays this plate", name.to_lowercase())),
        };
        let quiet = |words: String, ink| text(words).type_size(theme::CAPTION).color(ink);
        let said = pad.said.clone().filter(|_| pad.on() && pad.name.is_some());
        let status = column![quiet(words, ink)].push(said.map(|said| quiet(said, theme::text_faint())));
        let switch = controls::toggle("on", pad.on(), Some(Msg::Pad(PadMsg::On(!pad.on()))));
        let fold = button(chevron::fold("gamepad", pad.open, 12.0, theme::text_dim()))
            .padding(3)
            .style(theme::icon_button(false))
            .on_press(Msg::Pad(PadMsg::Open(!pad.open)));
        let head = row![icon(Icon::Gamepad, 22.0, ink), container(status).width(Length::Fill), switch, fold].spacing(8).align_y(Alignment::Center);
        let mut col = Column::new().spacing(6).push(head);
        if pad.open {
            let snap = controls::toggle("snap back", pad.snap, Some(Msg::Pad(PadMsg::Snap(!pad.snap))));
            col = col.push(row![snap, space().width(Length::Fill)]);
            let round = self.plate.bodies[0].kind == Kind::Cymbal;
            let plays = if round {
                ["sticks: exciter 1 and 2 over the cymbal, as you see it", "l1 r1: strike, held: on the beat · l2 r2: roll, with l1 r1: rebound"]
            } else {
                ["sticks: exciter 1 and 2 over the plate, as you see it", "l1 r1: set them off · l2 r2: smaller, bigger"]
            };
            for line in plays.into_iter().chain([
                "sticks pressed: the next head · d-pad: thicker, thinner, the plate's material",
                if round { "touchpad pressed: it is grabbed, and damped until you let go" } else { "touchpad pressed: snap back (let go, all is back where it was)" },
                "to set up: connect the gamepad by cable or without, then switch it on here. the host may ask whether it may read game controllers. it plays every window it is on in, so keep it to one.",
            ]) {
                col = col.push(quiet(line.to_string(), theme::text_faint()));
            }
        }
        container(col).padding([8, 10]).width(Length::Fill).style(theme::card).into()
    }
}

#[cfg(test)]
impl Window {
    /// The gamepad switched on over a reader stepped by hand (no real controller).
    pub(super) fn pad_on_by_hand(&mut self) {
        let controls = Controls::manual(Settings::default());
        self.pad.reader = Some(Arc::new(Reader { hub: Arc::clone(&controls.hub), controls: Mutex::new(controls) }));
    }

    /// What a fake gamepad did, into the reader.
    pub(super) fn pad_feed(&mut self, events: Vec<crate::controls::pads::PadEvent>) {
        let mut fake = crate::controls::pads::FakePads { queue: events, connected: Vec::new() };
        if let Some(reader) = &self.pad.reader {
            reader.controls.lock().unwrap().step(0.016, Some(&mut fake));
        }
    }

    pub(super) fn pad_holds(&self) -> [bool; EXCITERS] {
        self.pad.down
    }

    #[cfg(test)]
    pub(super) fn pad_grabs(&self) -> bool {
        self.pad.grabs
    }

    pub(super) fn pad_snaps(&self) -> bool {
        self.pad.snap
    }
}
