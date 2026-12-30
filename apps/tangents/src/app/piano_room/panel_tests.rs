//! The room panel drawn in a window (offscreen) at 960×640 and 1440×900: on screen in every
//! form, moved by its top bar and put back by a double-click, resized by its left edge, the
//! switch's middle there only where two columns fit (see `place`).

use super::place::{self, PanelMsg};
use super::{RoomMsg, Tangents};
use crate::app::Message;
use crate::look::Look;
use crate::ui::section_tabs::Rest;
use iced::Rectangle;

/// The room drawn offscreen at `size` ("WxH").
fn window(size: &str) -> Option<Look> {
    crate::piano_samples::ensure(true);
    let (studio, projects, _) = crate::app::Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    let mut look = Look::new(a).ok()?;
    look.step("scale=1").ok()?;
    look.step(&format!("size={size}")).ok()?;
    look.settle(&[]);
    Some(look)
}

fn card(look: &mut Look, m: PanelMsg) {
    let _ = look.app.update(Message::Room(RoomMsg::Card(m)));
    look.settle(&[]);
}

/// Whole inside the window, clear of the corner's buttons and of the window's foot.
fn on_screen(r: Rectangle, w: f32, h: f32) -> bool {
    r.x >= 0.0 && r.y >= place::floor() - 0.5 && r.x + r.width <= w + 0.5 && r.y + r.height <= h - place::MARGIN + 0.5
}

#[test]
fn the_panel_stays_on_screen_moves_by_its_bar_and_resizes_by_its_edge_at_both_sizes() {
    for (size, w, h) in [("960x640", 960.0, 640.0), ("1440x900", 1440.0, 900.0)] {
        let Some(mut look) = window(size) else {
            eprintln!("no GPU: skipped");
            return;
        };
        // The card: top right, content-high, no taller than it is wide.
        let r = look.app.room_panel_rect();
        assert!(on_screen(r, w, h), "{size}: {r:?}");
        assert!((r.x + r.width - (w - place::SIDE)).abs() < 0.5 && (r.y - place::floor()).abs() < 0.5, "{size}: top right: {r:?}");
        let measured = look.app.room.find.panel_h;
        assert!(measured > 100.0 && measured <= r.width, "{size}: the card {measured} high, {} wide", r.width);
        // Dragged by its top bar far off: it stays whole inside.
        look.step(&format!("drag={},{},{},{}", r.x + r.width / 2.0, r.y + 5.0, -900.0, h + 900.0)).unwrap();
        let moved = look.app.room_panel_rect();
        assert!(moved != r && on_screen(moved, w, h), "{size}: moved {moved:?}");
        assert!(moved.x <= place::EDGE + 0.5, "{size}: to the left edge: {moved:?}");
        // A double-click on the bar: back to its place.
        let bar = format!("click={},{}", moved.x + moved.width / 2.0, moved.y + 5.0);
        look.step(&bar).unwrap();
        look.step(&bar).unwrap();
        assert_eq!(look.app.room_panel_rect(), r, "{size}: back");
        // Expanded: down to the window's foot, over the roll; with a drawer open still inside.
        card(&mut look, PanelMsg::Expand);
        card(&mut look, PanelMsg::Drawer(place::Source::File));
        let e = look.app.room_panel_rect();
        assert!(on_screen(e, w, h) && (e.y + e.height - (h - place::MARGIN)).abs() < 0.5, "{size}: {e:?}");
        assert!(
            (look.app.room.find.panel_h - e.height).abs() < 1.0,
            "{size}: drawn as tall as its place ({} vs {})",
            look.app.room.find.panel_h,
            e.height
        );
        // Resized by its left edge: wider, its right edge kept, still inside.
        look.step(&format!("drag={},{},{},{}", e.x + 3.0, e.y + e.height / 2.0, e.x - 120.0, e.y + e.height / 2.0)).unwrap();
        let wide = look.app.room_panel_rect();
        assert!(wide.width > e.width + 60.0 && (wide.x + wide.width - (e.x + e.width)).abs() < 0.5 && on_screen(wide, w, h), "{size}: {wide:?}");
        // The switch's middle: two columns where they fit (not at 960), else sound.
        card(&mut look, PanelMsg::Section(Rest::Middle));
        let both = look.app.room_panel_rect();
        assert_eq!(look.app.room.panel.two(look.app.room_win()), w > 1000.0, "{size}");
        assert!(on_screen(both, w, h), "{size}: {both:?}");
        if w > 1000.0 {
            assert!(both.width > 2.0 * place::COL_MIN && w - both.width - place::SIDE >= place::CLEAR - 0.5, "{size}: {both:?}");
        } else {
            assert_eq!(look.app.room.panel.rest, Rest::Left, "{size}: no both: as it was");
        }
        // The window made smaller: the panel comes with it.
        look.step("size=900x600").unwrap();
        assert!(on_screen(look.app.room_panel_rect(), 900.0, 600.0), "{size}: {:?}", look.app.room_panel_rect());
    }
}

/// The texts of the window with where they are.
#[derive(Default)]
struct Texts(Vec<(String, Rectangle)>);

impl iced::advanced::widget::Operation for Texts {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }
    fn text(&mut self, _id: Option<&iced::advanced::widget::Id>, bounds: Rectangle, text: &str) {
        self.0.push((text.to_string(), bounds));
    }
}

#[test]
fn the_section_switch_is_laid_out_in_thirds() {
    for size in ["960x640", "1440x900"] {
        let Some(mut look) = window(size) else {
            eprintln!("no GPU: skipped");
            return;
        };
        card(&mut look, PanelMsg::Expand);
        let mut t = Texts::default();
        look.operate(&mut t);
        let at = |w: &str| t.0.iter().find(|(s, _)| s == w).map(|(_, r)| *r).unwrap_or_else(|| panic!("{size}: {w:?}"));
        let (l, r) = (at("SOUND"), at("LOOK & FEEL"));
        assert!((l.center_y() - r.center_y()).abs() < 1.0, "{size}: one row");
        // Each word centred in its third of the row.
        let w = 1.5 * (r.center_x() - l.center_x());
        let x0 = l.center_x() - w / 6.0;
        let p = look.app.room_panel_rect();
        assert!(x0 >= p.x && x0 + w <= p.x + p.width, "{size}: the row inside the panel: {x0}, {w} in {p:?}");
        assert!(w > p.width - place::CHROME - 20.0, "{size}: the row across the column: {w} in {}", p.width);
        // Each word is a target; between them, both, where two columns fit.
        let mut to = |x: f32| {
            look.step(&format!("click={x},{}", l.center_y())).unwrap();
            look.settle(&[]);
            look.app.room.panel.rest
        };
        assert_eq!([to(r.center_x()), to(l.center_x())], [Rest::Right, Rest::Left], "{size}");
        let mid = (l.center_x() + r.center_x()) / 2.0;
        // (Where they do not, each tab is one up to the crossing.)
        let want = if size == "960x640" { [Rest::Right, Rest::Left] } else { [Rest::Middle; 2] };
        assert_eq!([to(mid + 10.0), to(mid - 10.0)], want, "{size}");
    }
}

/// In a window the top band drags the window (not the room's orbit), the corner's buttons and
/// the panel still take their presses, the room below is as it was; fullscreen, no band.
#[test]
fn the_top_band_drags_the_window_unless_fullscreen() {
    let drags = |m: &[Message]| m.iter().any(|m| format!("{m:?}").contains("DragWindow"));
    for (size, w) in [("960x640", 960.0), ("1440x900", 1440.0)] {
        let Some(mut look) = window(size) else { return };
        let band = crate::ui::theme::TOOLBAR_TOP + crate::ui::theme::TOOLBAR_H;
        let m = look.press_messages(iced::Point::new(w * 0.3, band * 0.5));
        assert!(drags(&m), "{size}: the band drags the window: {m:?}");
        let m = look.press_messages(iced::Point::new(w * 0.3, band + 60.0));
        assert!(!drags(&m), "{size}: below it, the room as ever");
        // The panel's own top bar (it lies over the band where they meet) keeps its press.
        let p = look.app.room_panel_rect();
        let m = look.press_messages(iced::Point::new(p.x + p.width * 0.5, p.y + 8.0));
        assert!(!drags(&m), "{size}: the panel keeps its press: {m:?}");
        look.app.fullscreen = true;
        look.settle(&[]);
        let m = look.press_messages(iced::Point::new(w * 0.3, band * 0.5));
        assert!(!drags(&m), "{size}: fullscreen: no band");
    }
}
