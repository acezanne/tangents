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

use super::{Message, Tangents};
use crate::controls::Control;
use crate::model::matrix::PerfKind;
use crate::remote::qr::QrCode;
use crate::remote::{self, Ctl, Server};
use crate::ui::controls::led;
use crate::ui::qr::QrView;
use crate::ui::theme;
use iced::widget::{button, canvas, column, row, text, text_input};
use iced::{Alignment, Element, Length};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::Arc;

/// The QR code's side on the panel.
const QR_SIDE: f32 = 132.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhoneMsg {
    /// The LED: on or off.
    Toggle,
    /// Typing in the link's field (it is there to be selected and copied; typing changes nothing).
    Link(String),
}

#[derive(Default)]
pub struct PhoneState {
    pub server: Option<Server>,
    link: String,
    qr: Option<QrCode>,
    pub error: Option<String>,
    /// The look-only instance: the address shown in place of a server's (none is started).
    stand_in: Option<String>,
    /// The value of each control the devices have from the app (or sent themselves).
    sent: BTreeMap<u64, [f32; 2]>,
    /// When the network's address was last looked at (it may change while the link is on).
    checked: Option<std::time::Instant>,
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
        let sink: remote::Sink = Arc::new(move |id, v| {
            hub.set(Control::Panel { id, axis: 0 }, v[0]);
            hub.set(Control::Panel { id, axis: 1 }, v[1]);
        });
        match Server::start(ip, sink) {
            Ok(s) => {
                self.phone.link = s.url();
                self.phone.qr = QrCode::encode(self.phone.link.as_bytes());
                self.phone.sent.clear();
                self.phone.error = None;
                self.phone.server = Some(s);
                self.phone_tick();
            }
            Err(e) => self.phone.error = Some(format!("the phone link could not start: {e}")),
        }
    }

    pub(super) fn phone_stop(&mut self) {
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
    }

    /// The LED and its word, for the panel's header.
    pub(super) fn phone_button(&self) -> Element<'_, Message> {
        let on = self.phone.server.is_some() || self.phone.stand_in.is_some();
        let word = text("phone").size(theme::CAPTION).color(if on { theme::TEXT } else { theme::TEXT_DIM });
        button(row![led(on, theme::SIGNATURE, true), word].spacing(5).align_y(Alignment::Center))
            .padding([3, 6])
            .style(crate::ui::controls::toggle_style(on))
            .on_press(Message::Phone(PhoneMsg::Toggle))
            .into()
    }

    /// The link while it is on (or why it could not start), for the top of the panel.
    pub(super) fn phone_block(&self) -> Option<Element<'_, Message>> {
        if let Some(e) = &self.phone.error {
            return Some(text(e.clone()).size(theme::CAPTION).color(theme::TEXT_DIM).into());
        }
        let (address, n) = match (&self.phone.server, &self.phone.stand_in) {
            (Some(s), _) => (s.address().to_string(), s.devices()),
            (None, Some(a)) => (a.clone(), 0),
            (None, None) => return None,
        };
        let devices = match n {
            0 => "no device yet".to_string(),
            1 => "1 device".to_string(),
            n => format!("{n} devices"),
        };
        let words = column![
            text(format!("on · {address}")).size(theme::TEXT_SM),
            text_input("", &self.phone.link).on_input(|t| Message::Phone(PhoneMsg::Link(t))).size(theme::CAPTION).padding([2, 4]).style(theme::field),
            text(format!("scan with a phone or tablet on the same network · {devices}")).size(theme::CAPTION).color(theme::TEXT_FAINT),
            text(format!("a new link each time; at most {} devices", remote::MAX_DEVICES)).size(theme::CAPTION).color(theme::TEXT_FAINT),
        ]
        .spacing(4)
        .width(Length::Fill);
        let code: Element<'_, Message> = match &self.phone.qr {
            Some(q) => canvas(QrView { code: q }).width(QR_SIDE).height(QR_SIDE).into(),
            None => text("the link is too long for a code").size(theme::CAPTION).into(),
        };
        Some(row![code, words].spacing(12).align_y(Alignment::Center).into())
    }
}

#[cfg(test)]
mod tests;
