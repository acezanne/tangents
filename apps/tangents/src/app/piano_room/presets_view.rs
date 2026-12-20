//! The presets' choosers at the foot of the room panel's card (condensed and expanded): one a
//! kind, each naming the preset its side matches (or "custom"). Open, a grid of small tiles,
//! each drawn from the preset's own values with thin glowing lines (look & feel: the room in
//! miniature, its colours, light, floor, piano and roll; sound: a struck note's shape, its
//! brightness as partials, its room as a tail), its name under it; a click loads it. The user's
//! own have a pencil (rename) and a bin (delete: a second click on "delete?"); "save as…" at the
//! foot opens the name field (enter saves, escape cancels; a name of the user's asks "overwrite?",
//! a factory's is refused).

use super::RoomMsg;
use super::presets::{Clash, Edit, FIELD_ID, Kind, Look, Named, PresetMsg, Sound, factory_look, factory_sound, msg};
use super::{Tangents, WOOD, background2};
use crate::app::Message;
use crate::model::theme::Mode;
use crate::ui::icons::{Icon, icon};
use crate::ui::room3d::{Gradient, RollMod};
use crate::ui::theme::{self, CAPTION, TEXT_SM, Typeset as _, fade};
use iced::widget::canvas::{self, Frame, Geometry, LineCap, Path, Stroke};
use iced::widget::{Column, Row, button, column, container, row, space, text, text_input};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};

/// The panel's width, a tile's picture's height, tiles a row.
const PANEL_W: f32 = 300.0;
const TILE_H: f32 = 40.0;
const PER_ROW: usize = 3;

impl Tangents {
    /// The two choosers, side by side.
    pub(super) fn room_presets_row(&self) -> Element<'_, Message> {
        let (sound, look) = self.room_preset_names();
        row![self.preset_chooser(Kind::Sound, sound), self.preset_chooser(Kind::Look, look)].spacing(8).width(Length::Fill).into()
    }

    fn preset_chooser(&self, kind: Kind, name: String) -> Element<'_, Message> {
        let open = self.view.popup == Some(kind.popup());
        let custom = name == "custom";
        let words =
            text(name.clone()).type_size(TEXT_SM).color(if custom { theme::text_faint() } else { theme::text_dim() }).wrapping(text::Wrapping::None);
        let label = row![
            text(kind.label()).type_size(CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None),
            container(words).clip(true).width(Length::Fill),
            crate::ui::controls::caret(open),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let trigger = button(label).padding([3, 8]).width(Length::Fill).style(theme::trigger(open)).on_press(msg(PresetMsg::Open(kind)));
        let panel = open.then(|| self.preset_panel(kind, &name));
        let align = if kind == Kind::Sound { crate::ui::popover::Align::Start } else { crate::ui::popover::Align::End };
        let words = match kind {
            Kind::Sound => "sound presets: the instrument, its effects, the click's level, found bars (never the look & feel)",
            Kind::Look => "look & feel presets: floor, light, colours, piano, roll (never the sound)",
        };
        super::panel::tip(crate::ui::popover::anchored(trigger, panel, align, Message::Dismiss), words)
    }

    /// The open chooser: the tiles, then "save as…" or the name field.
    fn preset_panel(&self, kind: Kind, current: &str) -> Element<'_, Message> {
        let p = &self.room.presets;
        let mode = self.look.prefs.mode;
        let tiles: Vec<(String, Element<'_, Message>, bool)> = match kind {
            Kind::Sound => {
                let all = factory_sound().into_iter().map(|n| (n, true)).chain(p.file.sound.iter().cloned().map(|n| (n, false)));
                all.map(|(n, f): (Named<Sound>, bool)| (n.name.clone(), sound_tile(&n.values), f)).collect()
            }
            Kind::Look => {
                let all = factory_look().into_iter().map(|n| (n, true)).chain(p.file.look.iter().cloned().map(|n| (n, false)));
                all.map(|(n, f): (Named<Look>, bool)| (n.name.clone(), look_tile(&n.values, mode), f)).collect()
            }
        };
        let mut grid = Column::new().spacing(6);
        let mut cells: Vec<Element<'_, Message>> = Vec::new();
        let n = tiles.len();
        for (k, (name, pic, factory)) in tiles.into_iter().enumerate() {
            cells.push(self.preset_tile(kind, name, pic, factory, current));
            if cells.len() == PER_ROW || k + 1 == n {
                while cells.len() < PER_ROW {
                    cells.push(space().width(Length::FillPortion(1)).into());
                }
                grid = grid.push(Row::from_vec(std::mem::take(&mut cells)).spacing(6).width(Length::Fill));
            }
        }
        let head = text(format!("{} presets", kind.label())).type_size(CAPTION).color(theme::text_faint());
        let col = column![head, grid, self.preset_foot(kind)].spacing(8).width(Length::Fixed(PANEL_W));
        crate::ui::menu::panel(col)
    }

    /// A tile: its picture, its name (a user's: rename and delete under it).
    fn preset_tile<'a>(&'a self, kind: Kind, name: String, pic: Element<'a, Message>, factory: bool, current: &str) -> Element<'a, Message> {
        let on = name == current;
        let word = text(name.clone()).type_size(CAPTION).color(if on { theme::text() } else { theme::text_dim() }).wrapping(text::Wrapping::None);
        let face = button(column![pic, container(word).clip(true)].spacing(3).align_x(Alignment::Center).width(Length::Fill))
            .padding(4)
            .width(Length::Fill)
            .style(move |t: &Theme, st: button::Status| {
                let base = theme::menu_item(on)(t, st);
                button::Style {
                    border: iced::Border { color: if on { theme::text_dim() } else { theme::line() }, width: 1.0, radius: 6.0.into() },
                    ..base
                }
            })
            .on_press(msg(PresetMsg::Load(kind, name.clone())));
        let foot: Element<'_, Message> = if factory {
            container(text("factory").type_size(CAPTION - 1.0).color(fade(theme::text_faint(), 0.7)))
                .height(18.0)
                .center_x(Length::Fill)
                .align_y(Alignment::Center)
                .into()
        } else {
            let asking = matches!(&self.room.presets.edit, Some(Edit::Delete { kind: k, name: n }) if *k == kind && *n == name);
            let small =
                |i: Icon, m: PresetMsg| button(icon(i, 11.0, theme::text_faint())).padding([2, 4]).style(theme::icon_button(false)).on_press(msg(m));
            if asking {
                let yes = button(text("delete?").type_size(CAPTION).color(theme::rec()))
                    .padding([1, 6])
                    .style(theme::pill)
                    .on_press(msg(PresetMsg::Delete(kind, name.clone())));
                container(super::panel::tip(yes, "click again to delete it")).height(18.0).center_x(Length::Fill).into()
            } else {
                let rename = super::panel::tip(small(Icon::Pencil, PresetMsg::Rename(kind, name.clone())), "rename");
                let bin = super::panel::tip(small(Icon::Trash, PresetMsg::Delete(kind, name.clone())), "delete");
                container(row![rename, bin].spacing(2)).height(18.0).center_x(Length::Fill).into()
            }
        };
        column![face, foot].spacing(1).width(Length::FillPortion(1)).into()
    }

    /// The chooser's foot: "save as…", or the name field with what it would do.
    fn preset_foot(&self, kind: Kind) -> Element<'_, Message> {
        let edit = self.room.presets.edit.as_ref().filter(|e| match e {
            Edit::Save { kind: k, .. } | Edit::Rename { kind: k, .. } => *k == kind,
            Edit::Delete { .. } => false,
        });
        let Some(edit) = edit else {
            let save = crate::ui::controls::action_sm("save as…", Some(msg(PresetMsg::SaveAs(kind))), CAPTION);
            return row![super::panel::tip(save, "keep this side as it is now under a name"), space().width(Length::Fill)].into();
        };
        let (title, value, clash) = match edit {
            Edit::Save { text, clash, .. } => ("save as".to_string(), text.clone(), clash.clone()),
            Edit::Rename { from, text, clash, .. } => (format!("rename {from}"), text.clone(), clash.clone()),
            Edit::Delete { .. } => (String::new(), String::new(), Clash::None),
        };
        let field = text_input("name", &value)
            .id(FIELD_ID)
            .on_input(|t| msg(PresetMsg::Text(t)))
            .on_submit(msg(PresetMsg::Submit))
            .type_size(TEXT_SM)
            .padding([3, 6])
            .width(Length::Fill);
        // Escape cancels even while the field has the focus (which would only let it go).
        let keys: crate::ui::catch::KeyMap<'_, Message> = Box::new(|k: &iced::keyboard::Key, _| {
            matches!(k, iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape)).then(|| msg(PresetMsg::Cancel))
        });
        let field: Element<'_, Message> = crate::ui::catch::catch(field, Some(keys), None).into();
        let ok_words = if clash == Clash::Overwrite { "overwrite" } else { "save" };
        let ok = crate::ui::controls::primary(ok_words, Some(msg(PresetMsg::Submit)));
        let cancel = crate::ui::menu::icon_button(Icon::Close, 11.0, Some(msg(PresetMsg::Cancel)), false);
        let note = match clash {
            Clash::None => "enter saves · esc cancels".to_string(),
            Clash::Overwrite => format!("{} exists: overwrite it?", super::presets::tidy(&value)),
            Clash::Taken => "that name is taken".to_string(),
            Clash::Empty => "a name, please".to_string(),
        };
        let ink = if matches!(clash, Clash::None) { theme::text_faint() } else { theme::accent() };
        column![
            text(title).type_size(CAPTION).color(theme::text_faint()),
            row![field, ok, cancel].spacing(6).align_y(Alignment::Center),
            text(note).type_size(CAPTION).color(ink),
        ]
        .spacing(4)
        .into()
    }
}

// ---- the tiles -------------------------------------------------------------------------------

fn hair(w: f32, c: Color) -> Stroke<'static> {
    Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(w).with_color(c) }
}

/// A thin line with its glow under it.
fn glow(f: &mut Frame, p: &Path, w: f32, c: Color) {
    f.stroke(p, hair(w * 3.5, fade(c, c.a * 0.14)));
    f.stroke(p, hair(w, c));
}

fn rgb(h: Option<&String>) -> Option<Color> {
    h.and_then(|h| crate::model::theme::parse_hex(h)).map(|[r, g, b]| Color::from_rgb8(r, g, b))
}

fn look_tile<'a>(l: &Look, mode: Mode) -> Element<'a, Message> {
    let c: Element<'a, ()> = canvas::Canvas::new(LookTile { look: l.clone(), mode }).width(Length::Fill).height(TILE_H).into();
    c.map(|()| Message::Room(RoomMsg::Metronome(false)))
}

fn sound_tile<'a>(s: &Sound) -> Element<'a, Message> {
    let (bright, room, pressed) = s.character();
    let c: Element<'a, ()> = canvas::Canvas::new(SoundTile { bright, room, pressed }).width(Length::Fill).height(TILE_H).into();
    c.map(|()| Message::Room(RoomMsg::Metronome(false)))
}

/// The room in miniature from a look & feel preset's own values (in the theme mode shown).
pub struct LookTile {
    pub look: Look,
    pub mode: Mode,
}

impl LookTile {
    /// Its colours: background, background 2, lines, wood, pane, note.
    fn colours(&self) -> (Color, Color, Color, Color, Color, Color) {
        let c = if self.mode == Mode::Dark { &self.look.dark } else { &self.look.light };
        let bg = rgb(c.background.as_ref()).unwrap_or_else(theme::background);
        let bg2 = rgb(c.background2.as_ref()).unwrap_or_else(|| background2(bg));
        let lines = rgb(c.lines.as_ref()).unwrap_or_else(theme::text);
        let wood = rgb(self.look.wood.as_ref()).unwrap_or(WOOD);
        let pane = rgb(self.look.holo_colour.as_ref()).unwrap_or(lines);
        let note = rgb(self.look.note_colour.as_ref()).unwrap_or_else(theme::accent);
        (bg, bg2, lines, wood, pane, note)
    }

    fn ground(&self, f: &mut Frame, size: Size, bg: Color, bg2: Color) {
        let c = if self.mode == Mode::Dark { &self.look.dark } else { &self.look.light };
        let g = c.gradient.as_deref().and_then(Gradient::from_label).unwrap_or_default();
        let (w, h) = (size.width, size.height);
        f.fill_rectangle(Point::ORIGIN, size, bg);
        let n = 12;
        for i in 0..n {
            let t = i as f32 / (n - 1) as f32;
            match g {
                Gradient::Plain => {}
                Gradient::Horizontal => {
                    f.fill_rectangle(Point::new(0.0, h * i as f32 / n as f32), Size::new(w, h / n as f32 + 0.5), theme::mix(bg, bg2, t))
                }
                Gradient::Circular => {
                    f.fill(&Path::circle(Point::new(w / 2.0, h / 2.0), (w * w + h * h).sqrt() / 2.0 * (1.0 - t)), theme::mix(bg, bg2, t))
                }
            }
        }
    }
}

impl canvas::Program<()> for LookTile {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let l = &self.look;
        let (bg, bg2, lines, wood, pane, note) = self.colours();
        self.ground(&mut f, bounds.size(), bg, bg2);
        let ink = fade(lines, 0.25 + 0.75 * l.lines.clamp(0.0, 1.0));
        // The floor: planks toward the eye, as far as they reach, fading as long as they fade.
        let horizon = h * 0.7;
        let reach = (0.35 + 0.6 * l.floor.0.clamp(0.0, 1.0)) * w / 2.0;
        for i in 0..5 {
            let t = i as f32 / 4.0;
            let y = horizon + (h - 2.0 - horizon) * t;
            let a = (1.0 - t * (1.0 - l.floor.1.clamp(0.0, 1.0))).clamp(0.1, 1.0) * 0.55;
            f.stroke(
                &Path::line(Point::new(w / 2.0 - reach * (0.6 + 0.4 * t), y), Point::new(w / 2.0 + reach * (0.6 + 0.4 * t), y)),
                hair(0.8, fade(lines, a)),
            );
        }
        if l.hatch_floor {
            for k in 0..4 {
                let x = w / 2.0 - 8.0 + k as f32 * 4.0;
                f.stroke(&Path::line(Point::new(x, horizon + 4.0), Point::new(x + 3.0, horizon + 1.0)), hair(0.7, fade(lines, 0.5)));
            }
        }
        // The piano: its case (the wood where textures show), its glowing lines, its gloss.
        let case = Rectangle::new(Point::new(w * 0.36, h * 0.2), Size::new(w * 0.28, horizon - h * 0.2));
        let body = Path::rectangle(case.position(), case.size());
        if l.textures > 0.0 {
            f.fill(&body, fade(wood, 0.95 * l.textures.clamp(0.0, 1.0)));
            let shine = Path::line(Point::new(case.x + 3.0, case.y + case.height - 3.0), Point::new(case.x + case.width * 0.5, case.y + 3.0));
            f.stroke(&shine, hair(1.0, fade(Color::WHITE, 0.45 * l.gloss.clamp(0.0, 1.0) * l.textures.clamp(0.0, 1.0))));
        }
        if l.hatch_piano {
            for k in 1..6 {
                let x = case.x + case.width * k as f32 / 6.0;
                f.stroke(
                    &Path::line(Point::new(x - 3.0, case.y + case.height - 2.0), Point::new(x + 1.0, case.y + case.height * 0.55)),
                    hair(0.6, fade(lines, 0.45)),
                );
            }
        }
        glow(&mut f, &body, 0.9, ink);
        glow(
            &mut f,
            &Path::line(Point::new(case.x - 3.0, case.y + case.height * 0.62), Point::new(case.x + case.width + 3.0, case.y + case.height * 0.62)),
            0.9,
            ink,
        );
        // The roll mod over it.
        match RollMod::from_label(&l.roll_mod).unwrap_or_default() {
            RollMod::Off => {}
            RollMod::Mechanical => {
                let win = Rectangle::new(Point::new(case.x + case.width * 0.2, case.y + 3.0), Size::new(case.width * 0.6, 5.0));
                f.stroke(&Path::rectangle(win.position(), win.size()), hair(0.8, ink));
                for k in 0..3 {
                    let x = win.x + 2.0 + k as f32 * (win.width - 4.0) / 2.0;
                    f.stroke(&Path::line(Point::new(x, win.y + 1.5), Point::new(x, win.y + 3.5)), hair(1.0, theme::accent()));
                }
            }
            RollMod::Holographic => {
                let top = case.y - 6.0;
                let pane_path = Path::new(|p| {
                    p.move_to(Point::new(case.x + 1.0, case.y + case.height * 0.62));
                    p.line_to(Point::new(case.x + 4.0, top));
                    p.line_to(Point::new(case.x + case.width - 4.0, top));
                    p.line_to(Point::new(case.x + case.width - 1.0, case.y + case.height * 0.62));
                });
                glow(&mut f, &pane_path, 0.9, fade(pane, 0.9));
                for (k, (x, y)) in [(0.3, 0.3), (0.5, 0.15), (0.7, 0.4)].into_iter().enumerate() {
                    let c = match l.note_scale.as_deref().and_then(crate::model::note_colour::System::parse) {
                        Some(s) => {
                            let [r, g, b] = s.rgb([0u8, 4, 7][k]);
                            Color::from_rgb(r, g, b)
                        }
                        None => note,
                    };
                    let px = case.x + case.width * x;
                    let py = top + (case.height * 0.62 + case.y - top) * y;
                    glow(&mut f, &Path::line(Point::new(px, py), Point::new(px, py + 4.0)), 1.4, c);
                }
            }
        }
        // The candles: their glow (warmer across, brighter up), their sticks while shown.
        let warm = theme::mix(Color::from_rgb(1.0, 0.93, 0.8), Color::from_rgb(1.0, 0.62, 0.25), l.candles.0.clamp(0.0, 1.0));
        let bright = l.candles.1.clamp(0.0, 1.0);
        for x in [w * 0.25, w * 0.75] {
            let at = Point::new(x, horizon - 1.0);
            for (r, a) in [(9.0, 0.08), (5.5, 0.16), (3.0, 0.3)] {
                f.fill(&Path::circle(Point::new(at.x, at.y - 7.0), r * (0.6 + 0.6 * bright)), fade(warm, a * (0.35 + 0.65 * bright)));
            }
            if l.candles_shown {
                f.stroke(&Path::line(at, Point::new(at.x, at.y - 5.0)), hair(1.0, ink));
                f.fill(&Path::circle(Point::new(at.x, at.y - 7.0), 1.3), fade(warm, 0.6 + 0.4 * bright));
            }
        }
        vec![f.into_geometry()]
    }
}

/// A sound's character as a glyph: a struck note's shape (its peak flattened and its body
/// lifted as it is compressed), its partials (more and taller as it is brighter), its tail (as
/// long and washed as its room is large).
pub struct SoundTile {
    pub bright: f32,
    pub room: f32,
    pub pressed: f32,
}

impl canvas::Program<()> for SoundTile {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let (b, r, p) = (self.bright.clamp(0.0, 1.0), self.room.clamp(0.0, 1.0), self.pressed.clamp(0.0, 1.0));
        let base = h - 6.0;
        f.stroke(&Path::line(Point::new(4.0, base + 0.5), Point::new(w - 4.0, base + 0.5)), hair(0.8, theme::line_strong()));
        // The note: up at once, then dying away (lifted as it is pressed), to its end.
        let x0 = 7.0;
        let peak = (base - 4.0) * (1.0 - 0.38 * p);
        let floor = peak * (0.18 + 0.5 * p);
        let end = x0 + (w * 0.42) * (0.75 + 0.25 * (1.0 - r));
        let shape = Path::new(|q| {
            q.move_to(Point::new(x0, base));
            q.line_to(Point::new(x0 + 2.5, base - peak));
            let n = 16;
            for i in 1..=n {
                let t = i as f32 / n as f32;
                let level = floor + (peak - floor) * (-4.0 * t).exp() - floor * t * t;
                q.line_to(Point::new(x0 + 2.5 + (end - x0 - 2.5) * t, base - level.max(0.0)));
            }
        });
        glow(&mut f, &shape, 1.1, theme::accent());
        // The room: a tail after it, dotted and washed, as long as the room is large.
        if r > 0.01 {
            let tail = end + (w - 6.0 - end) * r;
            let wash = Path::new(|q| {
                q.move_to(Point::new(end, base));
                q.line_to(Point::new(end, base - floor * 0.9 - 3.0 * r));
                q.quadratic_curve_to(Point::new(end + (tail - end) * 0.3, base - 2.0), Point::new(tail, base));
                q.close();
            });
            f.fill(&wash, fade(theme::accent(), 0.10 + 0.12 * r));
            let n = (3.0 + 8.0 * r).round() as usize;
            for i in 0..n {
                let t = (i as f32 + 0.5) / n as f32;
                let x = end + (tail - end) * t;
                let y = base - (floor * 0.9 + 3.0 * r) * (1.0 - t).powi(2) - 1.5;
                f.fill(&Path::circle(Point::new(x, y), 0.9), fade(theme::accent(), 0.75 * (1.0 - t) + 0.15));
            }
        }
        // The partials, top right: more of them, and the high ones taller, as it is brighter.
        let k = 3 + (b * 7.0).round() as usize;
        let (left, step) = (w * 0.62, (w * 0.34) / 10.0);
        let tilt = 2.4 - 1.9 * b;
        for i in 0..k {
            let x = left + step * i as f32;
            let a = (1.0 / (i as f32 + 1.0)).powf(tilt);
            let top = 4.0 + (h * 0.42) * (1.0 - a);
            f.stroke(&Path::line(Point::new(x, h * 0.48), Point::new(x, top)), hair(1.0, fade(theme::text_dim(), 0.35 + 0.6 * a)));
        }
        vec![f.into_geometry()]
    }
}
