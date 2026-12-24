//! The phone link from the app's side (see `crate::remote` for the server): the "phone" LED in
//! the performance panel's header switches it on and off (off at every start, off on quit), and
//! while it is on the panel shows the QR code of the link, the address and how many devices are
//! there.
//!
//! At every tick the panel and the server meet: what devices moved goes into the panel's saved
//! values and, like a drag on the panel, to the controllers' hub (the server's thread already
//! told the hub at once; this is the same value again, and it steps the hub where nothing else
//! does, in tests); then the panel's controls and the values the app changed (not those the
//! devices sent, so nothing echoes back) go to the server. While the link is on the app ticks
//! often, so a phone's move shows on the panel within a few tens of milliseconds.
//!
//! An open recording helper is mirrored on every device's page (see `rec`), and the mobile
//! canvas plays an instrument from there (see `mobile_canvas`; its settings, the secure link and
//! the event log: `setup`).

use super::{Message, Tangents};
use crate::controls::Control;
use crate::model::matrix::PerfKind;
use crate::remote::qr::QrCode;
use crate::remote::{self, Ctl, Server};
use crate::ui::controls::led;
use crate::ui::qr::QrView;
use crate::ui::theme;
use crate::ui::theme::{Ruled as _, Typeset as _};
use iced::widget::{button, canvas, column, row, text, text_input};
use iced::{Alignment, Element, Length};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::Arc;

/// The QR code's side on the panel.
/// The code's side: small in the panel; clicked, large enough to scan from across a desk.
const QR_SIDE: f32 = 76.0;
const QR_BIG: f32 = 140.0;
/// The block's words: three lines (and the gap under the block).
const WORDS_H: f32 = 64.0;
const BLOCK_PAD: f32 = 8.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhoneMsg {
    /// The LED: on or off.
    Toggle,
    /// Typing in the link's field (it is there to be selected and copied; typing changes nothing).
    Link(String),
    /// The code: small or large.
    Enlarge,
    /// The secure link: on or off.
    Secure,
}

#[derive(Default)]
pub struct PhoneState {
    pub server: Option<Server>,
    link: String,
    pub(super) qr: Option<QrCode>,
    pub error: Option<String>,
    /// The code is shown large.
    big: bool,
    /// The look-only instance: the address shown in place of a server's (none is started).
    stand_in: Option<String>,
    /// The value of each control the devices have from the app (or sent themselves).
    sent: BTreeMap<u64, [f32; 2]>,
    /// When the network's address was last looked at (it may change while the link is on).
    checked: Option<std::time::Instant>,
    canvas: mobile_canvas::Canvas,
    setup: setup::Setup,
    /// Tests: a link on loopback follows the "network" too.
    #[cfg(test)]
    follow_loopback: bool,
}

/// How often the link looks whether the computer's address on the network changed.
const RECHECK: std::time::Duration = std::time::Duration::from_secs(3);

impl Tangents {
    pub(super) fn phone_msg(&mut self, m: PhoneMsg) {
        match m {
            PhoneMsg::Toggle if self.phone.server.is_some() || self.phone.stand_in.is_some() => self.phone_stop(),
            PhoneMsg::Toggle => match remote::lan_address() {
                Ok(ip) => self.phone_start(ip),
                Err(e) => self.phone.error = Some(e),
            },
            PhoneMsg::Link(_) => {}
            PhoneMsg::Enlarge => self.phone.big = !self.phone.big,
            PhoneMsg::Secure => self.phone_secure_toggle(),
        }
    }

    /// Starts the server on `ip`.
    pub(super) fn phone_start(&mut self, ip: IpAddr) {
        // The look-only instance serves nothing: a documentation address stands in, so the
        // block shows as it would.
        if crate::isolation::on() {
            self.phone.stand_in = Some(format!("{ip}:8800"));
            self.phone.link = format!("http://{ip}:8800/");
            self.phone.qr = QrCode::encode(self.phone.link.as_bytes());
            self.phone.error = None;
            return;
        }
        let hub = Arc::clone(&self.ctl.controls.hub);
        // A move from a device ticks the app (it does not poll the link quickly).
        let waker = self.wake.waker();
        let sink: remote::Sink = Arc::new(move |id, v| {
            hub.set(Control::Panel { id, axis: 0 }, v[0]);
            hub.set(Control::Panel { id, axis: 1 }, v[1]);
            waker.ping();
        });
        let waker = self.wake.waker();
        let jam = remote::Jam::new(Arc::new(self.audition.sender()), Arc::new(move || waker.ping()));
        match Server::start(ip, sink, jam) {
            Ok(s) => {
                self.phone.link = s.url();
                self.phone.qr = QrCode::encode(self.phone.link.as_bytes());
                self.phone.sent.clear();
                self.phone.error = None;
                s.set_look(mobile_canvas::look());
                // (What a phone left untried on the link before is gone with its lane.)
                self.phone_canvas_drop();
                self.phone.server = Some(s);
                self.phone_setup_start();
                self.phone_tick();
            }
            Err(e) => self.phone.error = Some(format!("the phone link could not start: {e}")),
        }
    }

    pub(super) fn phone_stop(&mut self) {
        self.phone_canvas_drop();
        self.phone.server = None;
        self.phone.stand_in = None;
        self.phone.qr = None;
        self.phone.error = None;
    }

    /// The network changed under the link (`now`: the computer's address now): on the new
    /// address it starts again, with a new link to show; with none it says so and waits.
    pub(super) fn phone_recheck(&mut self, now: Result<IpAddr, String>) {
        let Some(on) = self.phone.server.as_ref().map(Server::ip) else { return };
        // A link on this computer only (tests) does not follow the network.
        #[cfg(test)]
        let loopback_too = self.phone.follow_loopback;
        #[cfg(not(test))]
        let loopback_too = false;
        if on.is_some_and(|ip| ip.is_loopback()) && !loopback_too {
            return;
        }
        match now {
            Ok(ip) if Some(ip) != on => self.phone_start(ip),
            Ok(_) => self.phone.error = None,
            Err(e) => self.phone.error = Some(format!("the network changed: {e}")),
        }
    }

    /// The panel and the server meet (see the module text).
    pub(super) fn phone_tick(&mut self) {
        if self.phone.server.is_some() && self.phone.checked.is_none_or(|t| t.elapsed() >= RECHECK) {
            self.phone.checked = Some(std::time::Instant::now());
            self.phone_recheck(remote::lan_address());
        }
        let moved = match &self.phone.server {
            Some(s) => s.take_from_devices(),
            None => return,
        };
        if !moved.is_empty() {
            let mut perf = self.projects.meta.perf.clone();
            for &(id, v) in &moved {
                perf.values.insert(id, v);
                self.phone.sent.insert(id, v);
            }
            self.projects.set_perf(perf);
            for (id, v) in moved {
                self.set_panel_value(id, v);
            }
        }
        let layout: Vec<Ctl> =
            self.projects.meta.matrix.perf.iter().map(|c| Ctl { id: c.id, name: c.name.clone(), pad: c.kind == PerfKind::Pad }).collect();
        let changed: Vec<(u64, [f32; 2])> =
            layout.iter().map(|c| (c.id, self.projects.meta.perf.value(c.id))).filter(|(id, v)| self.phone.sent.get(id) != Some(v)).collect();
        if let Some(s) = &self.phone.server {
            s.publish(&layout, &changed);
        }
        self.phone.sent.extend(changed);
        self.phone_rec_tick();
        self.phone_canvas_tick();
        self.phone_setup_tick();
    }

    /// The LED and its word, for the panel's header.
    pub(super) fn phone_button(&self) -> Element<'_, Message> {
        self.phone_button_sized(theme::CAPTION)
    }

    /// [`Self::phone_button`] with its word at `size` (the settings').
    pub(super) fn phone_button_sized(&self, size: f32) -> Element<'_, Message> {
        let on = self.phone.server.is_some() || self.phone.stand_in.is_some();
        let word = text("phone").type_size(size).color(if on { theme::text() } else { theme::text_dim() });
        button(row![led(on, theme::SIGNATURE, true), word].spacing(5).align_y(Alignment::Center))
            .padding([3, 6])
            .style(crate::ui::controls::toggle_style(on))
            .on_press(Message::Phone(PhoneMsg::Toggle))
            .into()
    }

    /// The link while it is on (or why it could not start), for the top of the panel.
    pub(super) fn phone_block(&self) -> Option<Element<'_, Message>> {
        self.phone_block_sized(theme::CAPTION)
    }

    /// [`Self::phone_block`] with its words at `size` (the settings').
    pub(super) fn phone_block_sized(&self, size: f32) -> Option<Element<'_, Message>> {
        if let Some(e) = &self.phone.error {
            return Some(text(e.clone()).type_size(size).color(theme::text_dim()).into());
        }
        let (address, n) = match (&self.phone.server, &self.phone.stand_in) {
            (Some(s), _) => {
                // (The one the code leads to: the secure link has its own port.)
                let shown = self.phone.link.split('/').nth(2).unwrap_or_default();
                (shown.to_string(), s.devices())
            }
            (None, Some(a)) => (a.clone(), 0),
            (None, None) => return None,
        };
        let devices = match n {
            0 => "no device yet".to_string(),
            1 => "1 device".to_string(),
            n => format!("{n} devices"),
        };
        let words = column![
            text(format!("on · {address} · {devices}")).type_size(size).wrapping(iced::widget::text::Wrapping::None),
            row![
                text_input("", &self.phone.link).on_input(|t| Message::Phone(PhoneMsg::Link(t))).ruled(size, [2.0, 4.0]),
                self.phone_secure_button(size),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(format!("scan on the same network · a new link each time · at most {}", remote::MAX_DEVICES))
                .type_size(size)
                .color(theme::text_dim()),
        ]
        .spacing(4)
        .width(Length::Fill);
        let side = if self.phone.big { QR_BIG } else { QR_SIDE };
        let code: Element<'_, Message> = match &self.phone.qr {
            Some(q) => {
                let code = iced::widget::mouse_area(canvas(QrView { code: q }).width(side).height(side))
                    .on_press(Message::Phone(PhoneMsg::Enlarge))
                    .interaction(iced::mouse::Interaction::ZoomIn);
                crate::ui::audio_header::tip(code.into(), if self.phone.big { "smaller" } else { "larger, to scan" })
            }
            None => text("the link is too long for a code").type_size(size).into(),
        };
        Some(row![code, words].spacing(12).align_y(Alignment::Center).into())
    }

    /// The secure link's switch.
    fn phone_secure_button(&self, size: f32) -> Element<'_, Message> {
        let on = self.phone.setup.secure;
        let word = text("https").type_size(size).color(if on { theme::text() } else { theme::text_dim() });
        let b = button(row![led(on, theme::SIGNATURE, true), word].spacing(5).align_y(Alignment::Center))
            .padding([0, 4])
            .style(crate::ui::controls::toggle_style(on))
            .on_press(Message::Phone(PhoneMsg::Secure));
        crate::ui::audio_header::tip(b.into(), "a secure link, for the phone's motion sensors (the phone's settings say how)")
    }

    /// The block's height in the performance panel while it shows (none while it does not).
    pub(super) fn phone_block_h(&self) -> f32 {
        if self.phone.error.is_some() {
            return 24.0;
        }
        if self.phone.server.is_none() && self.phone.stand_in.is_none() {
            return 0.0;
        }
        let side = if self.phone.qr.is_none() {
            0.0
        } else if self.phone.big {
            QR_BIG
        } else {
            QR_SIDE
        };
        side.max(WORDS_H) + BLOCK_PAD
    }
}

mod event_log;
pub(super) mod mobile_canvas;
mod rec;
mod setup;

#[cfg(test)]
mod tests;
