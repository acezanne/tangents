//! A drum sound into a kit of the user's, from the inspector's switch of the chosen drum's
//! sounds (a bundled kit's takes or a custom kit's variations: see `panel::rows`).
//!
//! A right click on one opens a menu at the pointer: the user's kits (not the one the sound is
//! in) and "new kit with this sound…", which asks for a name. In the kit it goes on the same
//! drum, after the sounds there: nothing is replaced, and the hits' variation numbers stay. The
//! kit gets a copy of the sample as it is, without the pad's tune, decay, pan, level or filters.
//! The track stays on the kit it plays.
//!
//! As with the kit editor's "save", a kit written is not an undo step (kits are the user's,
//! across projects): the editor takes a sound out again.
//!
//! On a bundled kit the switch is a bound control: its own right click menu (recording a
//! movement, the matrix) is the last entry.

use super::bind::{BoundEvent, BoundInput};
use super::context::{CtxMenu, MENU_W, MenuKind, NAME_MAX, Under, entry, hairline, short, wrap};
use super::kits::KitMsg;
use super::{Message, Tangents};
use crate::kits::{Kit, ROLES, Source, Store, stem};
use crate::model::drums::{DRUM_SAMPLER, ROWS};
use crate::ui::knob::Spot;
use crate::ui::menu;
use crate::ui::theme::{self, Ruled as _, TEXT_SM, Typeset as _};
use iced::widget::{Column, button, container, row, text, text_input};
use iced::{Alignment, Element, Length, Point, Task};
use soundcraft_dsp::plugins::drum_sampler::{CUSTOM_KIT, KITS, variation_file, variation_names};
use soundcraft_engine::model::TrackId;
use std::sync::Arc;
use std::time::Instant;

/// Id of the new kit's name field.
const NAME_ID: &str = "tangents-new-kit-name";
/// The longest kit name (as in the kit editor).
const NAME_LEN: usize = 60;

/// A sound in the switch: drum track `track`'s row `row`, variation `var` of the kit it plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundAt {
    pub track: TrackId,
    pub row: usize,
    pub var: usize,
}

#[derive(Debug, Clone)]
pub enum SoundMsg {
    /// A right click on a sound, at this place in the window.
    Menu(SoundAt, Point),
    /// Into the kit of this id.
    Add(SoundAt, String),
    /// "new kit…": its name asked for, typed, given.
    New,
    Name(String),
    Create,
}

fn msg(m: SoundMsg) -> Message {
    Message::Kits(KitMsg::Sound(m))
}

/// `e`, sound `at` in the switch: a right click on it opens its menu.
pub(super) fn sound_area<'a>(at: SoundAt, e: Element<'a, Message>) -> Element<'a, Message> {
    crate::ui::context_area::context_area(e, move |p| msg(SoundMsg::Menu(at, p))).into()
}

impl Tangents {
    /// The bundled kit drum track `t` plays (none: a custom one, or another instrument).
    fn bundled_kit(&self, t: TrackId) -> Option<usize> {
        if self.studio.instrument(t).as_deref() != Some(DRUM_SAMPLER) {
            return None;
        }
        Some(self.studio.param_of(t, "kit").unwrap_or(0.0).round().max(0.0) as usize).filter(|k| *k != CUSTOM_KIT)
    }

    /// Sound `at`'s file name and bytes.
    fn sound_of(&self, at: SoundAt) -> Option<(String, Source)> {
        if let Some(kit) = self.custom_kit_of(at.track) {
            let file = kit.on_row(at.row)?.samples.get(at.var)?;
            let path = self.kits.store.as_ref()?.sample_path(&kit.id, file)?;
            return Some((file.clone(), Source::File(path)));
        }
        let kit = self.bundled_kit(at.track)?;
        let bytes = variation_file(kit, at.row, at.var)?;
        let mut name = format!("{} {}", KITS.get(kit)?, ROLES.get(at.row)?);
        // (The pad's own sound is its variation "1".)
        if at.var > 0 {
            name = format!("{name} {}", variation_names(kit, at.row).nth(at.var)?);
        }
        Some((format!("{name}.wav"), Source::Bytes(Arc::new(bytes.to_vec()))))
    }

    pub(super) fn sound_msg(&mut self, m: SoundMsg) -> Task<Message> {
        match m {
            SoundMsg::Menu(sound, at) => {
                // In pick mode a right click ends it.
                if self.ctx.picking.is_some() {
                    self.open_context(at, None, Under::Object);
                    return Task::none();
                }
                self.view.popup = None;
                self.movement.menu = None;
                self.ctx.menu = Some(CtxMenu { at, kind: MenuKind::DrumSound { sound, name: None } });
            }
            SoundMsg::Add(at, id) => {
                self.ctx.menu = None;
                self.add_sound(at, &id);
            }
            SoundMsg::New => {
                if let Some(CtxMenu { kind: MenuKind::DrumSound { name, .. }, .. }) = &mut self.ctx.menu {
                    *name = Some("new kit".into());
                    return super::keys::select_all_in(super::keys::MAIN_ROOT, NAME_ID);
                }
            }
            SoundMsg::Name(s) => {
                if let Some(CtxMenu { kind: MenuKind::DrumSound { name, .. }, .. }) = &mut self.ctx.menu {
                    *name = Some(s.chars().take(NAME_LEN).collect());
                }
            }
            SoundMsg::Create => {
                if let Some(CtxMenu { kind: MenuKind::DrumSound { sound, name: Some(name) }, .. }) = self.ctx.menu.take() {
                    self.new_kit_with(sound, &name);
                }
            }
        }
        Task::none()
    }

    /// Sound `at` into kit `id`, on its drum, after the sounds there.
    fn add_sound(&mut self, at: SoundAt, id: &str) {
        let Some(store) = self.kits.store.clone() else { return };
        let Some((file, source)) = self.sound_of(at) else { return };
        let name = self.kits.find(id).map_or_else(String::new, |k| k.name.clone());
        match store.add_sample(id, at.row, &file, &source) {
            Ok(kit) => {
                self.kit_stored(&store, &kit);
                // The patterns of the tracks on it know its variations by their count.
                let key = self.studio.gesture("kit patterns");
                let r = self.regenerate(&key);
                self.studio.end_gesture();
                self.report(r);
                self.sound_added(at, &file, &kit);
            }
            Err(e) => self.report(Err(format!("not added to \"{name}\": {e}"))),
        }
    }

    /// A new kit called `name` with sound `at` on its drum, the other drums empty.
    fn new_kit_with(&mut self, at: SoundAt, name: &str) {
        let Some(store) = self.kits.store.clone() else {
            self.report(Err("kits need the tangents data folder".into()));
            return;
        };
        let Some((file, source)) = self.sound_of(at) else { return };
        let mut kit = Kit::new(Store::new_id(), store.free_number(), name.trim());
        kit.tidy();
        let Some(inst) = kit.instruments.iter_mut().find(|i| i.row == at.row) else { return };
        inst.samples = vec![crate::kits::sample_file_name(&file, &[])];
        let sources: Vec<Vec<Source>> = kit.instruments.iter().map(|i| if i.row == at.row { vec![source.clone()] } else { Vec::new() }).collect();
        if let Err(e) = store.save(&kit, &sources) {
            self.report(Err(format!("the kit was not saved: {e}")));
            return;
        }
        self.kit_stored(&store, &kit);
        self.sound_added(at, &file, &kit);
    }

    fn sound_added(&mut self, at: SoundAt, file: &str, kit: &Kit) {
        let drum = kit.on_row(at.row).map_or("", |i| i.name.as_str());
        self.status = Some((format!("{} added to \"{}\": {drum} {}", stem(file), kit.name, kit.variations(at.row)), Instant::now()));
    }

    /// Sound `at`'s menu, opened at `place`; `name`: a new kit's, being typed.
    pub(super) fn sound_menu(&self, at: SoundAt, name: Option<&str>, place: Point) -> Element<'_, Message> {
        let title = self.sound_of(at).map_or_else(String::new, |(file, _)| stem(&file));
        let mut col = Column::new().spacing(6).push(text(short(&title, NAME_MAX)).type_size(TEXT_SM).color(theme::text()));
        col = col.push(hairline());
        if let Some(name) = name {
            let field = text_input("name", name)
                .id(NAME_ID)
                .on_input(|s| msg(SoundMsg::Name(s)))
                .on_submit(msg(SoundMsg::Create))
                .ruled(TEXT_SM, [5.0, 10.0]);
            let create = button(text("create").type_size(TEXT_SM)).padding([4, 12]).style(theme::pill_primary).on_press(msg(SoundMsg::Create));
            col = col.push(menu::caption("new kit with this sound")).push(row![field, create].spacing(8).align_y(Alignment::Center));
            return self.with_todo(container(col).width(MENU_W));
        }
        col = col.push(menu::caption("add to kit"));
        let own = self.custom_kit_of(at.track).map(|k| k.id.as_str());
        let mut list = Column::new().spacing(1).width(Length::Fill);
        for k in self.kits.list.iter().filter(|k| Some(k.id.as_str()) != own) {
            list = list.push(entry(&short(&k.name, NAME_MAX), msg(SoundMsg::Add(at, k.id.clone()))));
        }
        list = list.push(entry("new kit with this sound…", msg(SoundMsg::New)));
        col = col.push(list);
        // The switch's own menu, where it is a bound control.
        if self.bundled_kit(at.track).is_some()
            && let Some(ch) = self.channel_of_track(at.track)
            && let Some(id) = ROWS.get(at.row).map(|r| format!("{r}_var"))
        {
            let spot = Spot { at: place, bounds: iced::Rectangle::new(place, iced::Size::new(1.0, 1.0)) };
            let bound = BoundEvent { axes: self.inst_axes(ch, &[id.as_str()]), input: BoundInput::Context(spot), host: None, apply: None };
            col = col.push(hairline()).push(entry("movement and modulation…", wrap(Message::Bound(Box::new(bound)))));
        }
        self.with_todo(container(col).width(MENU_W))
    }
}

#[cfg(test)]
mod tests;
