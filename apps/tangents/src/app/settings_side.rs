//! The settings panel off the main screen's right edge: the gear (⌘ , / ctrl ,) slides it in
//! under the toolbar, as tall as the room under it, and the rest of the main screen is squeezed
//! beside it, as the history's timeline squeezes it from the left (see `rewind`): the editors
//! are narrowed and re-fitted once it is in, the inspector folds where the window is too narrow
//! for both and comes back when it goes. Escape, its close button and the gear again slide it
//! out; the editors' zoom is given back as it was.
//!
//! What is open is still the settings popup (`Popup::Settings`): everything that closes a
//! popup closes it, and while it is open the quick tool switch waits, as for any popup. The
//! welcome screen and the piano room keep it hanging from their corner's gear (see `corner`).
//!
//! The slide runs on the frames while it moves ([`SLIDE`], eased out), then nothing ticks.
//! Its ground has faint pinstripes ([`Pinstripes`], drawn once per size and mode).

use super::nav::Screen;
use super::settings_panel::PANEL_W;
use super::{Message, Tangents};
use crate::model::viewport::Viewport;
use crate::state::Popup;
use crate::ui::theme;
use iced::widget::canvas::{self, Cache, Frame, Geometry, Path, Stroke};
use iced::widget::{container, space};
use iced::{Color, Element, Length, Padding, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::cell::Cell;
use std::time::{Duration, Instant};

/// How long the panel takes to slide in or out.
pub const SLIDE: Duration = Duration::from_millis(220);
/// The least room the editors keep beside the panel before the inspector folds (the
/// timeline's, see `rewind`).
const MIN_EDITORS_W: f32 = 420.0;
/// The panel's room: the panel and the window's right margin after it (the inspector's fold
/// edge is the gap before it).
pub const ROOM_W: f32 = PANEL_W + theme::OUTER;
/// The pinstripes: apart (points), and their ink (of 255).
const STRIPE_GAP: f32 = 5.0;
const STRIPE_INK: u8 = 7;
/// The id of the panel's room (what the tests measure).
pub const SIDE_ID: &str = "settings.side";

/// The panel's place.
#[derive(Clone, Copy, Debug, Default)]
pub struct Side {
    /// In (or sliding in).
    pub open: bool,
    /// How far in it is (0 … 1).
    pub shown: f32,
    /// A slide under way: where it began, and its first frame's time.
    pub slide: Option<(f32, Option<Instant>)>,
    /// The inspector folded to make room (it comes back with the panel's going).
    pub folded_pane: bool,
    /// The editors' zoom before it came.
    pub vp: Option<Viewport>,
}

impl Tangents {
    /// The settings are open on the main screen.
    fn settings_side_wanted(&self) -> bool {
        self.view.popup == Some(Popup::Settings) && self.screen() == Screen::Main
    }

    /// After every message: the panel comes or goes with the settings popup.
    pub(super) fn settings_side_follow(&mut self) {
        let want = self.settings_side_wanted();
        let side = self.view.settings_side;
        if want == side.open {
            return;
        }
        let mut s = Side { open: want, slide: Some((side.shown, None)), ..side };
        if want {
            s.folded_pane = self.view.synth_open && self.view.avail_w > 0.0 && self.view.avail_w - ROOM_W < MIN_EDITORS_W;
            if s.folded_pane {
                self.view.synth_open = false;
            }
            s.vp = Some(self.view.vp);
        } else {
            if std::mem::take(&mut s.folded_pane) {
                self.view.synth_open = true;
            }
            if let Some(vp) = s.vp.take() {
                self.view.needs_fit = false;
                self.view.glide = None;
                self.view.vp = vp;
            }
        }
        self.view.settings_side = s;
    }

    /// Moves the slide on at `now` (a frame while it moves). Once in, the editors are re-fitted
    /// to the room left (at their next layout).
    pub(super) fn settings_side_tick(&mut self, now: Instant) {
        let s = &mut self.view.settings_side;
        let Some((from, since)) = s.slide else { return };
        let since = since.unwrap_or(now);
        s.slide = Some((from, Some(since)));
        let t = now.saturating_duration_since(since).as_secs_f32() / SLIDE.as_secs_f32();
        let to = if s.open { 1.0 } else { 0.0 };
        s.shown = from + (to - from) * super::slide::eased(t, 0.5, super::slide::Ends::Out);
        if t >= 1.0 {
            s.shown = to;
            s.slide = None;
            if s.open {
                self.view.needs_fit = true;
            }
        }
    }

    /// The slide, if one is under way, run to its end (the look-only instance's pictures).
    pub(crate) fn finish_settings_slide(&mut self) {
        let now = Instant::now();
        self.settings_side_tick(now);
        self.settings_side_tick(now + SLIDE);
    }

    /// The panel sliding (a reason for frames).
    pub(crate) fn settings_side_sliding(&self) -> bool {
        self.view.settings_side.slide.is_some()
    }

    /// The panel's room at the main screen's right, as wide as it is in (always there, empty
    /// while out: the tree keeps its shape). The panel keeps its width while it slides: the
    /// room shows its left part, clipped.
    pub(super) fn settings_side_view(&self) -> Element<'_, Message> {
        let s = &self.view.settings_side;
        let w = (s.shown * ROOM_W).round();
        let inner: Element<'_, Message> = if w >= 1.0 && (s.open || s.slide.is_some()) {
            let panel = self.settings_panel_side();
            container(panel).padding(Padding { right: theme::OUTER, bottom: theme::OUTER, ..Padding::ZERO }).width(ROOM_W).height(Length::Fill).into()
        } else {
            space().width(0).height(0).into()
        };
        container(inner).padding(Padding { right: -(ROOM_W - w), ..Padding::ZERO }).width(w).height(Length::Fill).clip(true).id(SIDE_ID).into()
    }
}

/// The settings panel's ground: thin vertical lines in the ink, faint, inside its rounded
/// edge (`radius`).
pub struct Pinstripes {
    pub radius: f32,
}

#[derive(Default)]
pub struct StripeState {
    cache: Cache,
    ink: Cell<Option<Color>>,
}

/// The vertical span inside a rounded rectangle `h` tall (corners `r`) at `x` from its nearer
/// side edge: (top, bottom).
fn inside(x: f32, h: f32, r: f32) -> (f32, f32) {
    let inset = if x < r { r - (r * r - (r - x) * (r - x)).max(0.0).sqrt() } else { 0.0 };
    (inset, h - inset)
}

impl<M> canvas::Program<M> for Pinstripes {
    type State = StripeState;

    fn draw(&self, state: &StripeState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let ink = theme::ink(STRIPE_INK);
        if state.ink.replace(Some(ink)) != Some(ink) {
            state.cache.clear();
        }
        let geometry = state.cache.draw(renderer, bounds.size(), |f: &mut Frame| {
            let Size { width, height } = bounds.size();
            let path = Path::new(|b| {
                let mut x = STRIPE_GAP;
                while x < width - 1.0 {
                    let edge = x.min(width - x);
                    let (top, bottom) = inside(edge, height, self.radius);
                    let px = x.round() + 0.5;
                    b.move_to(Point::new(px, top + 1.0));
                    b.line_to(Point::new(px, bottom - 1.0));
                    x += STRIPE_GAP;
                }
            });
            f.stroke(&path, Stroke::default().with_width(1.0).with_color(ink));
        });
        vec![geometry]
    }
}

/// The pinstripes as an element filling what it is laid in.
pub fn pinstripes<'a>() -> Element<'a, Message> {
    canvas::Canvas::new(Pinstripes { radius: theme::RADIUS }).width(Length::Fill).height(Length::Fill).into()
}

#[cfg(test)]
mod tests;
