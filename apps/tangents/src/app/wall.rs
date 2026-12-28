//! The plugin wall: every third-party plugin's own editor in the project side by side in the
//! main window, in place of the page under the toolbar, so none of them needs a window of its
//! own opened and closed. A try-out: offered in builds with the `workshop` feature only (see
//! `unfinished::WALL`).
//!
//! **Opening.** The toolbar's round button after the chord sheet's, or the key `p`; again (or
//! escape) closes it. Closed, the editors stay made and hidden, so the wall is back at once;
//! opening a plugin's own window from elsewhere takes it out of the wall until the wall next
//! opens (an editor has one place at a time).
//!
//! **Tiles.** One per plugin with an editor, in the tracks' order (a track's instrument, then
//! its effects), packed like masonry with no scrolling (see `layout`): every editor at its own
//! size while there is room, all scaled down together when there is not. A tile's head has
//! smaller, larger, its own size and minimize; a drag on the head's grip resizes too. Making one
//! larger makes the others smaller. With cmd (ctrl off macOS) a click on the head sets the
//! editor's own size, with alt it minimizes; a double click sets its own size too. Minimized
//! tiles are names in a row at the foot, a click brings one back. "instruments / fx / both"
//! picks which are shown at all. None of this is kept in the project yet.
//!
//! **How an editor fits its tile** is the host's (`PluginEditor::embed`): one that takes sizes
//! is asked for the tile's; one that does not is scaled as a picture on macOS and keeps its size
//! (cut at the tile's edges) on X11. An editor that asks for a size of its own gets it as its
//! new own size. A plugin whose editor cannot be put inside the window (an Audio Unit, a CLAP
//! plugin with a floating window only) is a name at the foot that says so.
//!
//! The editors are native views over the window's picture: nothing of ours can be drawn over
//! them, which is why the tiles' heads sit beside them, not on them.

use super::{Message, Tangents};
use iced::{Point, Rectangle, Size, Task};
use soundcraft_dsp::{EditorFit, EditorRoom};
use soundcraft_engine::model::TrackId;
use soundcraft_mix::INSTRUMENT_SLOT;
use std::cell::Cell;

pub mod layout;
mod view;

/// A plugin's place in the project: its track and its slot there.
pub type Key = (TrackId, usize);

/// A tile's head, the gap between tiles and a tile's least width (its head's buttons).
pub const HEAD_H: f32 = 26.0;
pub const TILE_GAP: f32 = 10.0;
pub const TILE_MIN_W: f32 = 190.0;
/// The line over the tiles (its switch), and the wall's margin.
pub const BAR_H: f32 = 30.0;
pub const PAD: f32 = 14.0;
/// A minimized tile.
pub const SMALL: Size = Size::new(190.0, 26.0);
pub const SMALL_GAP: f32 = 6.0;
/// What smaller and larger multiply a tile's size by, and how far that goes either way.
const STEP: f32 = 1.2;
const FACTORS: (f32, f32) = (0.25, 4.0);
/// A drag on the grip: this many points double the tile.
const DRAG_DOUBLE: f32 = 240.0;
/// An editor's size before it has said its own.
const GUESS: Size = Size::new(480.0, 320.0);

/// Which plugins the wall shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Show {
    Instruments,
    Fx,
    #[default]
    Both,
}

impl Show {
    fn takes(self, slot: usize) -> bool {
        match self {
            Show::Both => true,
            Show::Instruments => slot == INSTRUMENT_SLOT,
            Show::Fx => slot != INSTRUMENT_SLOT,
        }
    }
}

#[derive(Debug, Clone)]
pub enum WallMsg {
    /// The toolbar's button and the key: open or close.
    Toggle,
    /// The main window's own view to put editors in, and its pixels a point (none: this
    /// platform's windows take none).
    Parent(Option<usize>, f32),
    Show(Show),
    /// Smaller or larger by a step.
    Step(Key, bool),
    OwnSize(Key),
    Minimize(Key, bool),
    /// A click on a tile's head: with a modifier, its shortcut.
    Head(Key),
    /// The grip held, the pointer while it is (in the window), let go.
    Grip(Key),
    Drag(Point),
    Release,
}

/// One plugin on the wall.
#[derive(Debug, Clone)]
pub struct Tile {
    pub key: Key,
    /// "track · plugin".
    pub name: String,
    /// The editor's own size, in points, once it has said it.
    pub own: Option<Size>,
    /// What the user made of that size.
    pub factor: f32,
    pub minimized: bool,
    /// How the editor sits in its tile, as the host last said.
    pub fit: Option<EditorFit>,
    /// Why it is not on the wall (no editor, or one that cannot be put inside the window).
    pub out: Option<String>,
    /// The room it was last given.
    room: Option<EditorRoom>,
}

impl Tile {
    /// The size it wants: its own, times the user's factor.
    pub fn want(&self) -> Size {
        let own = self.own.unwrap_or(GUESS);
        Size::new(own.width * self.factor, own.height * self.factor)
    }
}

#[derive(Default)]
pub struct WallUi {
    pub open: bool,
    pub show: Show,
    pub tiles: Vec<Tile>,
    /// The main window's view for the editors and its pixels a point, once asked for.
    parent: Option<(Option<usize>, f32)>,
    asked: bool,
    /// The wall's room in the window, as last laid out (see `view`).
    pub area: Cell<Size>,
    /// The grip held: the tile, its factor then, and where the pointer was first seen.
    grab: Option<(Key, f32, Option<Point>)>,
}

/// The wall laid out for its tiles.
pub struct Laid {
    /// The tiles on the wall (indices into `WallUi::tiles`), each with its tile's rectangle
    /// and its editor's, from the wall's top left.
    pub tiles: Vec<(usize, Rectangle, Rectangle)>,
    /// The foot's small tiles: minimized ones and those that cannot be on the wall.
    pub small: Vec<(usize, Point)>,
    pub scale: f32,
    pub over: bool,
}

impl WallUi {
    fn tile_mut(&mut self, key: Key) -> Option<&mut Tile> {
        self.tiles.iter_mut().find(|t| t.key == key)
    }

    /// On the wall as a tile (not at the foot, not filtered out).
    fn on_wall(&self, t: &Tile) -> bool {
        self.show.takes(t.key.1) && !t.minimized && t.out.is_none()
    }

    /// The wall for a room of `area`.
    pub fn laid(&self, area: Size) -> Laid {
        let shown: Vec<usize> = (0..self.tiles.len()).filter(|&i| self.show.takes(self.tiles[i].key.1)).collect();
        let (big, small): (Vec<usize>, Vec<usize>) = shown.into_iter().partition(|&i| self.on_wall(&self.tiles[i]));
        let inner = Size::new((area.width - 2.0 * PAD).max(1.0), (area.height - BAR_H - PAD).max(1.0));
        let (foot_h, foot) = layout::foot(small.len(), inner.width, SMALL, SMALL_GAP);
        let room = Size::new(inner.width, (inner.height - if small.is_empty() { 0.0 } else { foot_h + TILE_GAP }).max(1.0));
        let wants: Vec<Size> = big.iter().map(|&i| self.tiles[i].want()).collect();
        let plan = layout::plan(room, &wants, HEAD_H, TILE_GAP, TILE_MIN_W);
        let origin = (PAD, BAR_H);
        let tiles = big
            .iter()
            .zip(&plan.tiles)
            .zip(&wants)
            .map(|((&i, r), want)| {
                let r = Rectangle::new(Point::new(r.x + origin.0, r.y + origin.1), r.size());
                (i, r, layout::content(r, *want, plan.scale, HEAD_H))
            })
            .collect();
        let foot_y = area.height - PAD - foot_h;
        let small = small.iter().zip(foot).map(|(&i, p)| (i, Point::new(p.x + PAD, p.y + foot_y))).collect();
        Laid { tiles, small, scale: plan.scale, over: plan.over }
    }
}

/// The view of a window to put editors in, where the hosts can (see `EditorRoom::parent`).
fn native_parent(w: &dyn iced::window::Window) -> Option<usize> {
    use iced::window::raw_window_handle::RawWindowHandle;
    match w.window_handle().ok()?.as_raw() {
        RawWindowHandle::AppKit(h) => Some(h.ns_view.as_ptr() as usize),
        RawWindowHandle::Xlib(h) => usize::try_from(h.window).ok(),
        RawWindowHandle::Xcb(h) => usize::try_from(h.window.get()).ok(),
        _ => None,
    }
}

impl Tangents {
    /// The wall's top left in the main window (see `view`: it stands where the page does).
    fn wall_origin() -> Point {
        use crate::ui::theme;
        Point::new(0.0, theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP)
    }

    pub(super) fn wall_msg(&mut self, m: WallMsg) -> Task<Message> {
        match m {
            WallMsg::Toggle => {
                self.wall.open = !self.wall.open;
                self.wall.grab = None;
                // What kept a plugin off the wall is asked again each time it opens.
                self.wall.tiles.iter_mut().for_each(|t| t.out = None);
                if !self.wall.open {
                    self.wall_hide();
                } else if !std::mem::replace(&mut self.wall.asked, true) {
                    return self.main_window_task(|id| {
                        iced::window::run(id, native_parent)
                            .then(move |parent| iced::window::scale_factor(id).map(move |scale| Message::Wall(WallMsg::Parent(parent, scale))))
                    });
                }
            }
            WallMsg::Parent(parent, scale) => {
                // X11 counts in pixels, a view on macOS in points.
                let per_point = if cfg!(target_os = "macos") { 1.0 } else { scale.max(0.1) };
                self.wall.parent = Some((parent, per_point));
            }
            WallMsg::Show(s) => self.wall.show = s,
            WallMsg::Step(k, up) => {
                if let Some(t) = self.wall.tile_mut(k) {
                    t.factor = (t.factor * if up { STEP } else { 1.0 / STEP }).clamp(FACTORS.0, FACTORS.1);
                }
            }
            WallMsg::OwnSize(k) => {
                if let Some(t) = self.wall.tile_mut(k) {
                    t.factor = 1.0;
                }
            }
            WallMsg::Minimize(k, on) => {
                if let Some(t) = self.wall.tile_mut(k) {
                    t.minimized = on;
                }
            }
            WallMsg::Head(k) => {
                let mods = self.rolls_ui.keys.mods;
                if mods.alt() {
                    return self.wall_msg(WallMsg::Minimize(k, true));
                } else if mods.command() {
                    return self.wall_msg(WallMsg::OwnSize(k));
                }
            }
            WallMsg::Grip(k) => self.wall.grab = self.wall.tiles.iter().find(|t| t.key == k).map(|t| (k, t.factor, None)),
            WallMsg::Drag(p) => {
                if let Some((k, from, at)) = &mut self.wall.grab {
                    let first = *at.get_or_insert(p);
                    let factor = (*from * 2f32.powf((p.x - first.x) / DRAG_DOUBLE)).clamp(FACTORS.0, FACTORS.1);
                    let k = *k;
                    if let Some(t) = self.wall.tile_mut(k) {
                        t.factor = factor;
                    }
                }
            }
            WallMsg::Release => self.wall.grab = None,
        }
        Task::none()
    }

    /// Escape closes the wall (true: it did).
    pub(super) fn wall_escape(&mut self) -> bool {
        let open = self.wall.open;
        if open {
            let _ = self.wall_msg(WallMsg::Toggle);
        }
        open
    }

    pub(super) fn wall_held(&self) -> bool {
        self.wall.grab.is_some()
    }

    /// Every editor on the wall hidden (they stay made).
    fn wall_hide(&mut self) {
        for t in &mut self.wall.tiles {
            if self.player.editor_embedded(t.key.0, t.key.1) {
                self.player.editor_embed_shown(t.key.0, t.key.1, false);
            }
        }
    }

    /// The project's third-party plugins as tiles: new ones added, gone ones dropped, in the
    /// tracks' order (a track's instrument before its effects).
    fn wall_sync(&mut self) {
        let session = self.studio.engine.session_arc();
        let mut keys: Vec<(Key, String)> = Vec::new();
        for t in &session.tracks {
            let inst = t.instrument.iter().map(|i| (INSTRUMENT_SLOT, i));
            let fx = t.mixer.inserts.iter().enumerate().filter_map(|(i, x)| Some((i, x.as_ref()?)));
            for (slot, ins) in inst.chain(fx).filter(|(_, i)| soundcraft_mix::is_third_party(&i.plugin)) {
                let plugin = self.hosted.iter().chain(&self.hosted_fx).find(|p| p.id == ins.plugin).map_or("plugin", |p| p.name.as_str());
                keys.push(((t.id, slot), format!("{} · {}", t.name.to_lowercase(), plugin.to_lowercase())));
            }
        }
        let mut old = std::mem::take(&mut self.wall.tiles);
        self.wall.tiles = keys
            .into_iter()
            .map(|(key, name)| match old.iter().position(|t| t.key == key) {
                Some(i) => Tile { name, ..old.swap_remove(i) },
                None => Tile { key, name, own: None, factor: 1.0, minimized: false, fit: None, out: None, room: None },
            })
            .collect();
    }

    /// The wall's upkeep, every tick while it is open: its tiles follow the project, and each
    /// editor is put where its tile is.
    pub(super) fn wall_tick(&mut self) {
        if !self.wall.open {
            return;
        }
        // The wall stands where the main screen's page is: gone with it.
        if self.screen() != super::nav::Screen::Main || self.sess.page.is_some() || self.sess.arr.is_some() {
            let _ = self.wall_msg(WallMsg::Toggle);
            return;
        }
        // Nothing of ours shows over an editor: while one of the toolbar's menus is open they
        // are out of its way.
        if self.view.popup.is_some() {
            self.wall_hide();
            return;
        }
        self.wall_sync();
        let Some((parent, per_point)) = self.wall.parent else { return };
        let area = self.wall.area.get();
        if area.width < 1.0 || area.height < 1.0 {
            return;
        }
        let origin = Tangents::wall_origin();
        let k = f64::from(per_point);
        // An editor with no size of its own yet is made first (in the whole wall's room, moved
        // to its tile below in this same tick); one that asked for a size has it as its own.
        for i in 0..self.wall.tiles.len() {
            let (key, on_wall) = (self.wall.tiles[i].key, self.wall.on_wall(&self.wall.tiles[i]));
            let embedded = self.player.editor_embedded(key.0, key.1);
            if let Some((w, h)) = self.player.editor_embed_wish(key.0, key.1).filter(|_| embedded) {
                let t = &mut self.wall.tiles[i];
                (t.own, t.factor, t.room) = (Some(Size::new((w / k) as f32, (h / k) as f32)), 1.0, None);
            }
            if !on_wall {
                if embedded {
                    self.player.editor_embed_shown(key.0, key.1, false);
                }
                continue;
            }
            if embedded && self.wall.tiles[i].own.is_some() {
                self.player.editor_embed_shown(key.0, key.1, true);
                continue;
            }
            let made = match parent {
                None => Err("plugin windows cannot be shown inside this window here".to_string()),
                Some(_) if !self.player.has_editor(key.0, key.1) => Err("no window of its own".to_string()),
                Some(parent) => {
                    let whole = EditorRoom {
                        parent,
                        x: f64::from(origin.x) * k,
                        y: f64::from(origin.y) * k,
                        w: f64::from(area.width) * k,
                        h: f64::from(area.height) * k,
                        want: None,
                    };
                    self.player.embed_editor(key.0, key.1, whole)
                }
            };
            let t = &mut self.wall.tiles[i];
            t.room = None;
            match made {
                Ok(fit) => (t.own, t.fit) = (Some(Size::new((fit.size.0 / k) as f32, (fit.size.1 / k) as f32)), Some(fit)),
                Err(e) => t.out = Some(e),
            }
        }
        let Some(parent) = parent else { return };
        let laid = self.wall.laid(area);
        for (i, _, c) in laid.tiles {
            let t = &self.wall.tiles[i];
            let key = t.key;
            let room = EditorRoom {
                parent,
                x: f64::from(origin.x + c.x) * k,
                y: f64::from(origin.y + c.y) * k,
                w: f64::from(c.width) * k,
                h: f64::from(c.height) * k,
                want: Some((f64::from(c.width) * k, f64::from(c.height) * k)),
            };
            if t.room == Some(room) {
                continue;
            }
            let fit = self.player.embed_editor(key.0, key.1, room);
            let t = &mut self.wall.tiles[i];
            t.room = Some(room);
            match fit {
                Ok(fit) => t.fit = Some(fit),
                Err(e) => t.out = Some(e),
            }
        }
    }
}

#[cfg(test)]
mod tests;
