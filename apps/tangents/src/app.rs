//! The tangents window: top bar, note grid, playhead and status line, all hand-painted. Every
//! edit is an engine command; the player gets the new session after each one.

use crate::paint::{self, white};
use crate::shot::Shot;
use crate::studio::{self, HIGH_PITCH, LOW_PITCH, Note, STEP_TICKS, Studio};
use egui::{Align2, Color32, Key, Painter, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use soundcraft_engine::model::TrackId;
use soundcraft_mix::INSTRUMENT_SLOT;
use soundcraft_playback::Player;

const MARGIN: f32 = 28.0;
const BAR_H: f32 = 56.0;
const LABELS_W: f32 = 40.0;
const HINT: &str = "click a cell to add or remove a note  ·  drag to paint  ·  space plays  ·  cmd z undo  ·  shift cmd z redo";

/// One press-drag-release on the grid: adds notes, or (when it began on a note) removes them.
struct Gesture {
    erase: bool,
    key: String,
    last: Option<(u8, i64)>,
}

pub struct TangentsApp {
    studio: Studio,
    player: Player,
    surge: Option<String>,
    last_rev: u64,
    status: Option<String>,
    gesture: Option<Gesture>,
    gestures: u64,
    /// Plugins whose state changed in their editor and is still to be stored (see `poll_editor`).
    pending_states: Vec<(TrackId, usize)>,
    shot: Option<Shot>,
}

impl TangentsApp {
    pub fn new(mut studio: Studio, shot: Option<Shot>) -> TangentsApp {
        let player = Player::new(studio.engine.session_arc());
        let surge = studio.find_surge_vst3();
        let last_rev = studio.engine.revision;
        TangentsApp { studio, player, surge, last_rev, status: None, gesture: None, gestures: 0, pending_states: Vec::new(), shot }
    }

    fn report(&mut self, r: Result<(), String>) {
        if let Err(e) = r {
            self.status = Some(e);
        }
    }

    /// Hands the player the engine's session whenever it changed.
    fn sync(&mut self, ctx: &egui::Context) {
        if self.studio.engine.revision != self.last_rev {
            self.last_rev = self.studio.engine.revision;
            self.player.update_session(self.studio.engine.session_arc());
            ctx.request_repaint();
        }
    }

    fn toggle_play(&mut self) {
        if self.player.is_playing() {
            self.player.stop();
            return;
        }
        let Some((start, end)) = self.studio.clip_range() else {
            self.status = Some("the clip is gone".into());
            return;
        };
        let pos = self.player.position();
        let from = if (start..end).contains(&pos) { pos } else { start };
        self.player.update_session(self.studio.engine.session_arc());
        self.player.play(from, None, Some(soundcraft_time::Range::new(start, end)));
    }

    fn keys(&mut self, ctx: &egui::Context) {
        let (space, z, cmd, shift) = ctx.input(|i| (i.key_pressed(Key::Space), i.key_pressed(Key::Z), i.modifiers.command, i.modifiers.shift));
        if space {
            self.toggle_play();
        }
        if z && cmd {
            let r = if shift { self.studio.redo() } else { self.studio.undo() };
            self.report(r);
        }
    }

    /// Services plugin editor windows every frame, as SoundCraft's own UI does: `idle` keeps them
    /// responsive, and a plugin's state is stored in the session once a change in its window
    /// settles (the first frame it reports none) or the window closes.
    fn poll_editor(&mut self) {
        let edits = self.player.idle();
        let reported: Vec<(TrackId, usize)> =
            edits.iter().filter(|e| e.1 == INSTRUMENT_SLOT).map(|e| (e.0, e.1)).chain(self.player.changed_states()).collect();
        for k in &reported {
            if !self.pending_states.contains(k) {
                self.pending_states.push(*k);
            }
        }
        let player = &self.player;
        let (due, rest): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.pending_states).into_iter().partition(|&(t, s)| !reported.contains(&(t, s)) || !player.editor_open(t, s));
        self.pending_states = rest;
        if !due.is_empty() {
            let states = self.player.capture_states_of(&due);
            let r = self.studio.store_plugin_states(states);
            self.report(r);
        }
    }

    fn switch_instrument(&mut self, plugin: &str) {
        if self.studio.instrument().as_deref() == Some(plugin) {
            return;
        }
        self.player.close_editor(self.studio.track, INSTRUMENT_SLOT);
        let r = self.studio.set_instrument(plugin);
        self.report(r);
        // The player makes the plugin's instance (and its editor) when it gets the session.
        self.last_rev = self.studio.engine.revision;
        self.player.update_session(self.studio.engine.session_arc());
    }

    fn open_editor(&mut self) {
        let t = self.studio.track;
        if !self.player.has_editor(t, INSTRUMENT_SLOT) {
            self.status = Some("this instrument has no window of its own here".into());
            return;
        }
        if let Err(e) = self.player.open_editor(t, INSTRUMENT_SLOT) {
            self.status = Some(format!("editor: {e}"));
        }
    }

    fn top_bar(&mut self, ui: &Ui, r: Rect) {
        let p = ui.painter().clone();
        let mid = r.center().y;
        let word = paint::text(&p, pos2(r.left(), mid), Align2::LEFT_CENTER, "tangents", 30.0, Color32::WHITE);
        let c = pos2(word.right() + 44.0, mid);
        let play = ui.interact(Rect::from_center_size(c, vec2(44.0, 44.0)), ui.scope_id().with("play"), Sense::click());
        paint::play_button(&p, c, 19.0, self.player.is_playing(), play.hovered());
        if play.clicked() {
            self.toggle_play();
        }
        let bpm = paint::text(&p, pos2(c.x + 40.0, mid + 1.0), Align2::LEFT_CENTER, &format!("{:.0}", self.studio.bpm()), 22.0, Color32::WHITE);
        paint::text(&p, pos2(bpm.right() + 5.0, mid + 3.0), Align2::LEFT_CENTER, "bpm", 13.0, white(150));
        let mut right = r.right();
        if self.surge.is_some() {
            right = self.editor_button(ui, &p, right, mid) - 12.0;
        }
        self.switcher(ui, &p, right, mid);
    }

    /// The "editor" pill, right-aligned at `right`; returns its left edge.
    fn editor_button(&mut self, ui: &Ui, p: &Painter, right: f32, mid: f32) -> f32 {
        let enabled = self.studio.instrument().is_some_and(|i| i.starts_with("vst3:"));
        let w = paint::text_width(p, "editor", 14.0) + 48.0;
        let r = Rect::from_min_max(pos2(right - w, mid - 16.0), pos2(right, mid + 16.0));
        let resp = ui.interact(r, ui.scope_id().with("editor"), Sense::click());
        let hover = enabled && resp.hovered();
        paint::pill(p, r, if hover { 34 } else { 14 }, if enabled { 70 } else { 30 });
        let a = if enabled { 255 } else { 90 };
        paint::window_icon(p, pos2(r.left() + 20.0, mid), a);
        paint::text(p, pos2(r.left() + 32.0, mid), Align2::LEFT_CENTER, "editor", 14.0, white(a));
        if enabled && resp.clicked() {
            self.open_editor();
        }
        r.left()
    }

    /// The instrument switcher: a segmented pill ending at `right`.
    fn switcher(&mut self, ui: &Ui, p: &Painter, right: f32, mid: f32) {
        let mut options = vec![("synth", studio::SYNTH.to_string())];
        if let Some(id) = &self.surge {
            options.push(("surge xt", id.clone()));
        }
        let widths: Vec<f32> = options.iter().map(|(l, _)| paint::text_width(p, l, 14.0) + 30.0).collect();
        let total: f32 = widths.iter().sum::<f32>() + 8.0;
        let outer = Rect::from_min_max(pos2(right - total, mid - 18.0), pos2(right, mid + 18.0));
        paint::pill(p, outer, 12, 50);
        let current = self.studio.instrument();
        let mut x = outer.left() + 4.0;
        let mut pick = None;
        for ((label, id), w) in options.iter().zip(widths) {
            let seg = Rect::from_min_max(pos2(x, mid - 14.0), pos2(x + w, mid + 14.0));
            let resp = ui.interact(seg, ui.scope_id().with(("instrument", label)), Sense::click());
            let on = current.as_deref() == Some(id.as_str());
            if on || resp.hovered() {
                p.rect_filled(seg, 14.0, white(if on { 48 } else { 18 }));
            }
            paint::text(p, seg.center(), Align2::CENTER_CENTER, label, 14.0, white(if on { 255 } else { 170 }));
            if resp.clicked() {
                pick = Some(id.clone());
            }
            x += w;
        }
        if let Some(id) = pick {
            self.switch_instrument(&id);
        }
    }

    /// The cell under `pos`: (pitch, step).
    fn cell_at(grid: Rect, steps: i64, pos: Pos2) -> Option<(u8, i64)> {
        if !grid.contains(pos) {
            return None;
        }
        let rows = f32::from(HIGH_PITCH - LOW_PITCH + 1);
        let row = ((pos.y - grid.top()) / grid.height() * rows).floor().clamp(0.0, rows - 1.0) as u8;
        let step = ((pos.x - grid.left()) / grid.width() * steps as f32).floor().clamp(0.0, steps as f32 - 1.0) as i64;
        Some((HIGH_PITCH - row, step))
    }

    /// Click toggles a cell; a drag paints (or, begun on a note, erases) across cells. A gesture
    /// is one undo step.
    fn grid_input(&mut self, ui: &Ui, grid: Rect, steps: i64) {
        let resp = ui.interact(grid, ui.scope_id().with("grid"), Sense::click_and_drag());
        if !resp.is_pointer_button_down_on() {
            if self.gesture.take().is_some() {
                self.studio.end_gesture();
            }
            return;
        }
        let Some(cell) = ui.ctx().pointer_interact_pos().and_then(|p| Self::cell_at(grid, steps, p)) else { return };
        let notes = self.studio.notes();
        let hit = studio::note_at(&notes, cell.0, cell.1);
        let g = self.gesture.get_or_insert_with(|| {
            self.gestures += 1;
            Gesture { erase: hit.is_some(), key: format!("tangents-grid-{}", self.gestures), last: None }
        });
        if g.last == Some(cell) {
            return;
        }
        g.last = Some(cell);
        let (erase, key) = (g.erase, g.key.clone());
        let r = match (erase, hit) {
            (true, Some(n)) => self.studio.delete_note(n.index, &key),
            (false, None) => self.studio.add_note(cell.0, cell.1, &key),
            _ => Ok(()),
        };
        self.report(r);
    }

    fn draw_grid(&self, p: &Painter, grid: Rect, steps: i64, hover: Option<(u8, i64)>) {
        p.rect_filled(grid.expand(12.0), 20.0, white(7));
        p.rect_stroke(grid.expand(12.0), 20.0, Stroke::new(1.0, white(22)), egui::StrokeKind::Inside);
        let rows = usize::from(HIGH_PITCH - LOW_PITCH + 1);
        let row_h = grid.height() / rows as f32;
        let col_w = grid.width() / steps as f32;
        for (row, pitch) in (LOW_PITCH..=HIGH_PITCH).rev().enumerate() {
            let y = grid.top() + row as f32 * row_h;
            let lane = Rect::from_min_size(pos2(grid.left(), y), vec2(grid.width(), row_h));
            if pitch % 12 == 0 {
                p.rect_filled(lane, 0.0, white(12));
                paint::text(p, pos2(grid.left() - 16.0, lane.center().y), Align2::RIGHT_CENTER, &format!("C{}", pitch / 12 - 1), 11.0, white(150));
            } else if matches!(pitch % 12, 1 | 3 | 6 | 8 | 10) {
                p.rect_filled(lane, 0.0, Color32::from_black_alpha(28));
            }
            if row > 0 {
                p.hline(grid.x_range(), y, Stroke::new(1.0, white(if pitch % 12 == 11 { 22 } else { 7 })));
            }
        }
        for s in 1..steps {
            let a = if s * STEP_TICKS % soundcraft_time::TICKS_PER_QUARTER == 0 { 30 } else { 9 };
            p.vline(grid.left() + s as f32 * col_w, grid.y_range(), Stroke::new(1.0, white(a)));
        }
        if let Some((pitch, step)) = hover {
            let row = f32::from(HIGH_PITCH - pitch);
            let r = Rect::from_min_size(pos2(grid.left() + step as f32 * col_w, grid.top() + row * row_h), vec2(col_w, row_h));
            p.rect_filled(r.shrink2(vec2(1.5, 1.0)), row_h / 2.0, white(22));
        }
        let tick_w = col_w / STEP_TICKS as f32;
        for n in self.studio.notes().iter().filter(|n| (LOW_PITCH..=HIGH_PITCH).contains(&n.pitch)) {
            paint::note(p, note_rect(grid, row_h, tick_w, n));
        }
    }

    fn draw_playhead(&self, p: &Painter, grid: Rect) {
        let Some((start, end)) = self.studio.clip_range() else { return };
        let frac = ((self.player.position() - start) as f32 / (end - start).max(1) as f32).clamp(0.0, 1.0);
        let x = grid.left() + frac * grid.width();
        p.vline(x, grid.y_range(), Stroke::new(1.5, Color32::WHITE));
        p.circle_filled(pos2(x, grid.top() - 4.0), 4.0, Color32::WHITE);
    }

    fn status_line(&self, p: &Painter, r: Rect) {
        let (msg, color) = match &self.status {
            Some(e) => (e.as_str(), paint::ERROR),
            None => (HINT, white(120)),
        };
        paint::text(p, pos2(r.left(), r.bottom() - 18.0), Align2::LEFT_CENTER, msg, 12.0, color);
        let name = match self.studio.instrument().as_deref() {
            Some(studio::SYNTH) => "subtractive synth",
            Some(i) if Some(i) == self.surge.as_deref() => "surge xt  ·  vst3",
            Some(_) => "plugin",
            None => "no instrument",
        };
        paint::text(p, pos2(r.right(), r.bottom() - 18.0), Align2::RIGHT_CENTER, &format!("{name}  ·  1 bar  ·  4/4"), 12.0, white(120));
    }
}

fn note_rect(grid: Rect, row_h: f32, tick_w: f32, n: &Note) -> Rect {
    let y = grid.top() + f32::from(HIGH_PITCH - n.pitch) * row_h;
    let x0 = grid.left() + n.start as f32 * tick_w;
    let x1 = (grid.left() + (n.start + n.length) as f32 * tick_w).min(grid.right());
    Rect::from_min_max(pos2(x0 + 2.0, y + 1.5), pos2(x1 - 2.0, y + row_h - 1.5))
}

/// Where the note grid sits in a window of `full`.
fn grid_rect(full: Rect) -> Rect {
    let inner = full.shrink(MARGIN);
    Rect::from_min_max(pos2(inner.left() + LABELS_W, inner.top() + BAR_H + 36.0), pos2(inner.right() - 12.0, inner.bottom() - 40.0))
}

impl eframe::App for TangentsApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }

    fn on_exit(&mut self) {
        self.player.close_editors();
    }
}

impl TangentsApp {
    /// One frame of the whole window.
    fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.poll_editor();
        self.keys(&ctx);
        let full = ui.max_rect();
        paint::background(ui.painter(), full);
        let inner = full.shrink(MARGIN);
        self.top_bar(ui, Rect::from_min_size(inner.left_top(), vec2(inner.width(), BAR_H)));
        let steps = (self.studio.ticks_per_bar() / STEP_TICKS).max(1);
        let grid = grid_rect(full);
        self.grid_input(ui, grid, steps);
        self.sync(&ctx);
        let hover = ctx.pointer_hover_pos().and_then(|p| Self::cell_at(grid, steps, p));
        let p = ui.painter().clone();
        self.draw_grid(&p, grid, steps, hover);
        self.draw_playhead(&p, grid);
        self.status_line(&p, inner);
        if self.player.is_playing() {
            ctx.request_repaint();
        } else if self.player.any_editor_open() {
            // Editor windows are native windows egui never hears from: keep polling them.
            ctx.request_repaint_after_secs(0.03);
        }
        if let Some(shot) = &mut self.shot {
            shot.frame(&ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{TangentsApp, grid_rect};
    use crate::studio::{STEP_TICKS, Studio};
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};

    const SCREEN: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1120.0, 720.0));

    /// Drives the real frame function with synthetic input, as the window would.
    struct Harness {
        ctx: egui::Context,
        app: TangentsApp,
    }

    impl Harness {
        fn new() -> Harness {
            let studio = Studio::new().unwrap();
            Harness { ctx: egui::Context::default(), app: TangentsApp::new(studio, None) }
        }

        fn run(&mut self, events: Vec<Event>) {
            let raw = RawInput { screen_rect: Some(SCREEN), events, ..Default::default() };
            let app = &mut self.app;
            let _ = self.ctx.run_ui(raw, |ui| app.frame(ui));
        }

        fn pointer(&mut self, at: Pos2, pressed: Option<bool>) {
            let mut ev = vec![Event::PointerMoved(at)];
            if let Some(pressed) = pressed {
                ev.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            }
            self.run(ev);
        }

        fn click(&mut self, at: Pos2) {
            self.pointer(at, None);
            self.pointer(at, Some(true));
            self.pointer(at, Some(false));
            self.pointer(at, None);
        }

        fn drag(&mut self, path: &[Pos2]) {
            self.pointer(path[0], None);
            self.pointer(path[0], Some(true));
            for p in &path[1..] {
                self.pointer(*p, None);
            }
            self.pointer(path[path.len() - 1], Some(false));
            self.pointer(path[path.len() - 1], None);
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
            self.run(vec![Event::ModifiersChanged(modifiers), ev(true), ev(false)]);
            self.run(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        }

        fn has(&self, pitch: u8, step: i64) -> bool {
            self.app.studio.notes().iter().any(|n| n.pitch == pitch && n.start == step * STEP_TICKS)
        }
    }

    /// The centre of the cell for `pitch` at `step`.
    fn cell(pitch: u8, step: i64) -> Pos2 {
        let g = grid_rect(SCREEN);
        let rows = f32::from(super::HIGH_PITCH - super::LOW_PITCH + 1);
        let row = f32::from(super::HIGH_PITCH - pitch);
        g.left_top() + vec2((step as f32 + 0.5) * g.width() / 16.0, (row + 0.5) * g.height() / rows)
    }

    #[test]
    fn clicks_drags_and_undo_go_through_the_engine() {
        let mut h = Harness::new();
        h.run(vec![]);
        let seeded = h.app.studio.notes().len();
        assert!(!h.has(40, 3));
        h.click(cell(40, 3));
        assert!(h.has(40, 3), "a click on an empty cell adds a note");
        assert_eq!(h.app.studio.notes().len(), seeded + 1);
        h.click(cell(40, 3));
        assert!(!h.has(40, 3), "a click on a note removes it");
        h.drag(&[cell(44, 1), cell(44, 2), cell(44, 3), cell(44, 4)]);
        assert!((1..=4).all(|s| h.has(44, s)), "a drag paints every cell it crosses");
        h.key(Key::Z, Modifiers::COMMAND);
        assert!((1..=4).all(|s| !h.has(44, s)), "one undo takes the whole drag back");
        h.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
        assert!((1..=4).all(|s| h.has(44, s)), "redo brings it back");
        // The player was handed the edited session.
        assert_eq!(h.app.last_rev, h.app.studio.engine.revision);
    }

    /// With Surge XT installed, switching hands the player a hosted VST3 instance that has its own
    /// editor; switching back restores the built-in synth. Passes trivially where Surge XT is absent.
    #[test]
    fn switching_to_surge_hosts_a_vst3_with_an_editor() {
        let mut h = Harness::new();
        let Some(surge) = h.app.surge.clone() else { return };
        h.app.switch_instrument(&surge);
        assert_eq!(h.app.studio.instrument().as_deref(), Some(surge.as_str()));
        assert!(h.app.player.has_editor(h.app.studio.track, soundcraft_mix::INSTRUMENT_SLOT));
        h.app.switch_instrument(crate::studio::SYNTH);
        assert_eq!(h.app.studio.instrument().as_deref(), Some(crate::studio::SYNTH));
        assert_eq!(h.app.status, None);
    }
}
