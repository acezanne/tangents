//! The hotspots: gathering rows, their order, their controls driving their own channel, the
//! folds kept with the project, rows that go, the tab's ways in (see the module text).

use super::{HotMsg, RowKind, row_key, via};
use crate::app::mixer::MixMsg;
use crate::app::{Message, Projects, Tangents};
use crate::model::mix::Channel;
use crate::ui::knob::KnobInput;
use crate::ui::synth_pads::Which;
use crate::ui::xy::XyInput;

fn app() -> Tangents {
    let (studio, projects, _) = Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a
}

fn hot(a: &mut Tangents, ch: Channel, kind: &RowKind) {
    let key = row_key(&a.chan_key(ch), kind);
    let _ = a.update(Message::Hot(HotMsg::Flame(key)));
}

/// Effect `plugin` added to `ch`: its slot.
fn add_fx(a: &mut Tangents, ch: Channel, plugin: &str) -> usize {
    let _ = a.update(Message::Mix(MixMsg::Tab(ch)));
    let _ = a.update(Message::Mix(MixMsg::AddFx(plugin.into())));
    a.studio.effects(ch).iter().rev().find(|f| f.plugin == plugin).map(|f| f.slot).unwrap()
}

fn groups(a: &Tangents) -> Vec<(Channel, Vec<RowKind>)> {
    a.hot_groups()
}

#[test]
fn a_flame_gathers_a_row_and_takes_it_out_again_no_undo_step() {
    let mut a = app();
    let steps = a.studio.engine.undo_history().len();
    hot(&mut a, Channel::Inst(0), &RowKind::SynthPads);
    assert_eq!(groups(&a), vec![(Channel::Inst(0), vec![RowKind::SynthPads])]);
    let key = row_key(&a.chan_key(Channel::Inst(0)), &RowKind::SynthPads);
    assert!(a.is_hot(&key) && a.projects.meta.hotspots == vec![key.clone()]);
    hot(&mut a, Channel::Inst(0), &RowKind::SynthPads);
    assert!(groups(&a).is_empty() && !a.is_hot(&key));
    assert_eq!(a.studio.engine.undo_history().len(), steps, "a view setting, not an undo step");
}

#[test]
fn groups_follow_the_mixer_and_rows_their_inspector() {
    let mut a = app();
    let _ = a.update(Message::AddInstrument);
    let _ = a.update(Message::AddAudio);
    let audio = a.studio.audio_channels()[0];
    let slot = add_fx(&mut a, audio, "tg-space");
    // Gathered backwards: the order is the mixer's and the inspectors', not the gathering's.
    hot(&mut a, audio, &RowKind::Fx(slot, "tg-space".into()));
    hot(&mut a, audio, &RowKind::Playback);
    hot(&mut a, Channel::Inst(1), &RowKind::Output);
    hot(&mut a, Channel::Inst(1), &RowKind::SynthPads);
    hot(&mut a, Channel::Drums, &RowKind::DrumPad);
    hot(&mut a, Channel::Inst(0), &RowKind::Osc);
    let got: Vec<Channel> = groups(&a).iter().map(|g| g.0).collect();
    assert_eq!(got, vec![Channel::Inst(0), Channel::Inst(1), audio, Channel::Drums]);
    assert_eq!(groups(&a)[1].1, vec![RowKind::SynthPads, RowKind::Output]);
    assert_eq!(groups(&a)[2].1, vec![RowKind::Playback, RowKind::Fx(slot, "tg-space".into())]);
    // A renamed track keeps its rows (they are known by its id).
    let t = a.studio.channel_track(Channel::Inst(1)).unwrap();
    a.studio.action("rename", |s, k| s.rename_track(k, t, "bass")).unwrap();
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    assert_eq!(groups(&a)[1].1.len(), 2);
}

#[test]
fn a_pad_in_the_hotspots_moves_its_own_instrument_one_undo_step() {
    let mut a = app();
    let _ = a.update(Message::AddInstrument);
    let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Inst(0))));
    let _ = a.update(Message::Hot(HotMsg::Toggle));
    let (first, second) = (a.studio.channel_track(Channel::Inst(0)).unwrap(), a.studio.channel_track(Channel::Inst(1)).unwrap());
    let cutoff = |a: &Tangents, t| a.studio.param_of(t, "cutoff").unwrap();
    let (before0, before1) = (cutoff(&a, first), cutoff(&a, second));
    let steps = a.studio.engine.undo_history().len();
    let pad = |i| via(Channel::Inst(1), Message::SynthPad(Which::Filter, i));
    let _ = a.update(pad(XyInput::Begin(Some((0.1, 0.5)))));
    let _ = a.update(pad(XyInput::Drag { dx: 0.05, dy: 0.0, fine: false }));
    let _ = a.update(pad(XyInput::End));
    assert!(cutoff(&a, second) < before1, "the second instrument's filter closed");
    assert_eq!(cutoff(&a, first), before0, "the inspected one's not");
    assert_eq!((a.studio.synth, a.studio.active, a.tab()), (first, 0, Channel::Inst(0)), "still the first one inspected");
    assert!(a.view.hotspots);
    assert_eq!(a.studio.engine.undo_history().len(), steps + 1, "one undo step");
    // Its inspector shows it: the same value where the pad is drawn.
    let press = via(Channel::Inst(1), Message::SynthPad(Which::Filter, XyInput::Begin(None)));
    let s = a.scope(Channel::Inst(1), true);
    let (x, _) = a.synth_pad_in(second, &s.automated, Which::Filter, &press);
    let info = soundcraft_dsp::plugin_info(crate::studio::SYNTH).unwrap().param("cutoff").unwrap();
    assert!((info.from_normalized(x) - cutoff(&a, second)).abs() < 1.0);
    let _ = a.update(Message::Undo);
    assert_eq!(cutoff(&a, second), before1);
    // A fader too (a knob's message), and a double-click puts it back.
    let level = |a: &Tangents| a.studio.param_of(second, "level").unwrap();
    let start = level(&a);
    let k = |i| via(Channel::Inst(1), super::knob("level", i));
    let _ = a.update(k(KnobInput::Begin));
    let _ = a.update(k(KnobInput::Drag { dy: -40.0, fine: false }));
    let _ = a.update(k(KnobInput::End));
    assert!(level(&a) != start && a.studio.param_of(first, "level") == Some(start));
    let _ = a.update(k(KnobInput::Reset));
    assert_eq!(level(&a), start);
}

#[test]
fn an_effect_in_the_hotspots_is_its_channels_even_where_it_reads_the_inspected_one() {
    let mut a = app();
    let _ = a.update(Message::AddAudio);
    let audio = a.studio.audio_channels()[0];
    // tg-tune's pads say only their slot: the inspected channel's, in the inspector.
    let slot = add_fx(&mut a, audio, "tg-tune");
    let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Inst(0))));
    let pad = |i| via(audio, Message::Mix(MixMsg::Tune(slot, crate::ui::tune::Which::Pitch, i)));
    let [x, _] = crate::ui::tune::Which::Pitch.ids();
    let before = a.studio.fx_param(audio, slot, x).unwrap();
    let _ = a.update(pad(XyInput::Begin(Some((0.9, 0.9)))));
    let _ = a.update(pad(XyInput::End));
    assert!(a.studio.fx_param(audio, slot, x).unwrap() != before, "the audio track's tg-tune moved");
    assert_eq!(a.tab(), Channel::Inst(0));
    // Its switch too.
    let _ = a.update(via(audio, Message::Mix(MixMsg::Bypass(slot))));
    assert!(a.studio.effects(audio)[0].bypass);
}

#[test]
fn removing_an_effect_or_a_track_drops_its_rows_silently() {
    let mut a = app();
    let _ = a.update(Message::AddAudio);
    let audio = a.studio.audio_channels()[0];
    let slot = add_fx(&mut a, audio, "tg-dub");
    hot(&mut a, audio, &RowKind::Fx(slot, "tg-dub".into()));
    hot(&mut a, audio, &RowKind::Playback);
    hot(&mut a, Channel::Inst(0), &RowKind::Envs);
    let fold = row_key(&a.chan_key(audio), &RowKind::Fx(slot, "tg-dub".into()));
    let _ = a.update(Message::Hot(HotMsg::HotFold(fold.clone())));
    assert_eq!(a.projects.meta.hotspots.len(), 3);
    let _ = a.update(Message::Mix(MixMsg::RemoveFx(slot)));
    assert_eq!(groups(&a)[1].1, vec![RowKind::Playback], "the effect's row went");
    assert!(!a.projects.meta.hot_folded.contains(&fold), "its fold too");
    let _ = a.update(Message::Mix(MixMsg::RemoveTrack(audio)));
    assert_eq!(groups(&a), vec![(Channel::Inst(0), vec![RowKind::Envs])], "the track's rows went");
    // Another instrument on the channel: the synth's rows go.
    let _ = a.update(Message::SetInstrument(crate::app::Part::Synth, soundcraft_dsp::plugins::piano::PIANO_ID.into()));
    assert!(groups(&a).is_empty());
}

#[test]
fn a_duplicated_track_has_no_hotspots_of_its_own() {
    let mut a = app();
    hot(&mut a, Channel::Inst(0), &RowKind::SynthPads);
    let _ = a.update(Message::Mix(MixMsg::DuplicateTrack(Channel::Inst(0))));
    assert_eq!(a.studio.instruments().len(), 2);
    assert_eq!(groups(&a).len(), 1);
    assert_eq!(a.projects.meta.hotspots.len(), 1);
}

#[test]
fn hotspots_and_folds_are_kept_with_the_project_and_an_old_one_has_none() {
    use crate::model::project::Store;
    let root = crate::tempdir::TempDir::new("tangents-hotspots");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    // A new project: none, everything open, nothing about them in its file.
    assert!(a.projects.meta.hotspots.is_empty() && a.projects.meta.rows_folded.is_empty());
    let json = serde_json::to_string(&a.projects.meta).unwrap();
    assert!(!json.contains("hotspots") && !json.contains("rows_folded") && !json.contains("hot_folded"));
    hot(&mut a, Channel::Inst(0), &RowKind::SynthPads);
    hot(&mut a, Channel::Inst(0), &RowKind::Output);
    let chan = a.chan_key(Channel::Inst(0));
    let _ = a.update(Message::Hot(HotMsg::Fold(row_key(&chan, &RowKind::Osc))));
    let _ = a.update(Message::Hot(HotMsg::HotFold(chan.clone())));
    a.projects.save(&mut a.studio).unwrap();
    let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let b = Tangents::with(again, p2);
    assert_eq!(b.projects.meta.hotspots, a.projects.meta.hotspots);
    assert!(b.projects.meta.rows_folded.contains(&row_key(&chan, &RowKind::Osc)));
    assert!(b.projects.meta.hot_folded.contains(&chan));
    assert_eq!(b.hot_groups()[0].1, vec![RowKind::SynthPads, RowKind::Output]);
    // A file from before hotspots: none, nothing folded.
    let old: crate::model::project::ProjectFile = serde_json::from_str(&json).unwrap();
    assert!(old.hotspots.is_empty() && old.rows_folded.is_empty() && old.hot_folded.is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_tab_by_its_flame_h_ctrl_tab_and_the_pads_d_pad() {
    use crate::controls::PadButton;
    let mut a = app();
    let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Inst(0))));
    // h: there and back.
    let h = iced::keyboard::Event::KeyPressed {
        key: iced::keyboard::Key::Character("h".into()),
        modified_key: iced::keyboard::Key::Character("h".into()),
        physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyH),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::default(),
        text: None,
        repeat: false,
    };
    let m = crate::app::keys::shortcut(&h).unwrap();
    assert!(matches!(m, Message::Hot(HotMsg::Toggle)));
    let _ = a.update(m.clone());
    assert!(a.view.hotspots);
    let _ = a.update(m);
    assert!(!a.view.hotspots && a.tab() == Channel::Inst(0), "back where it was");
    // The d-pad's left from the first channel: the hotspots; right: the first channel again.
    let _ = a.pad_key("pad", PadButton::DPadLeft);
    assert!(a.view.hotspots);
    let _ = a.pad_key("pad", PadButton::DPadRight);
    assert!(!a.view.hotspots && a.tab() == Channel::Inst(0));
    // Left from the hotspots: main (round).
    let _ = a.update(Message::Mix(MixMsg::CycleTab(false)));
    let _ = a.update(Message::Mix(MixMsg::CycleTab(false)));
    assert!(!a.view.hotspots && a.tab() == Channel::Main);
    // A channel's dot leaves the hotspots; a group's name goes to its inspector.
    let _ = a.update(Message::Hot(HotMsg::Toggle));
    let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Drums)));
    assert!(!a.view.hotspots && a.tab() == Channel::Drums);
    let _ = a.update(Message::Hot(HotMsg::Toggle));
    let _ = a.update(Message::Hot(HotMsg::Jump(Channel::Inst(0))));
    assert!(!a.view.hotspots && a.tab() == Channel::Inst(0));
}

#[test]
fn inspector_folds_are_the_rows_and_the_effects_keep_their_own_opening() {
    let mut a = app();
    let chan = a.chan_key(Channel::Inst(0));
    let key = row_key(&chan, &RowKind::Osc);
    let _ = a.update(Message::Hot(HotMsg::Fold(key.clone())));
    assert!(a.projects.meta.rows_folded.contains(&key));
    let _ = a.update(Message::Hot(HotMsg::Fold(key.clone())));
    assert!(a.projects.meta.rows_folded.is_empty());
    // An effect opens as it did: the one chosen (here, the one just added).
    let slot = add_fx(&mut a, Channel::Inst(0), "tg-dub");
    assert_eq!(a.view.fx_open, Some(slot));
    let _ = a.update(Message::Mix(MixMsg::Expand(slot)));
    assert_eq!(a.view.fx_open, None);
}

/// Through the window's real widgets: a pad in the hotspots panel drags at the first press,
/// and again after a flame and a fold changed the panel.
mod window {
    use super::*;
    use crate::look::Look;
    use iced::{Event, Point, mouse};

    const PRESS: Event = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

    fn to(look: &mut Look, p: Point) {
        look.step(&format!("move={},{}", p.x, p.y)).unwrap();
    }

    /// Pressed at `from` (the pad's values then), moved by `by`, let go.
    fn drag(look: &mut Look, from: Point, by: (f32, f32), at: impl Fn(&Look) -> (f32, f32)) -> (f32, f32) {
        to(look, from);
        look.settle(&[PRESS]);
        let pressed = at(look);
        for k in 1..=6 {
            let f = k as f32 / 6.0;
            to(look, Point::new(from.x + by.0 * f, from.y + by.1 * f));
        }
        look.settle(&[RELEASE]);
        pressed
    }

    /// Where the first instrument's filter pad is in the hotspots panel.
    fn find_pad(look: &mut Look) -> Option<Point> {
        // Under the mixer and its tabs (a dot's press, let go, would leave the hotspots); the
        // "connected" section above them folded, as by default.
        let x = look.app.view.window_w - look.app.view.pane_w + 70.0;
        let mut y = 360.0;
        while y < 880.0 {
            let p = Point::new(x, y);
            let hit = look.press_messages(p).into_iter().map(crate::app::autoauto::unrow).any(|m| {
                matches!(m, Message::Hot(HotMsg::Via(Channel::Inst(0), ref inner)) if matches!(crate::app::bind::applied(inner), Message::SynthPad(Which::Filter, XyInput::Begin(_))))
            });
            look.settle(&[RELEASE]);
            if hit {
                // The probe's press is no first click of a double-click.
                std::thread::sleep(std::time::Duration::from_millis(400));
                // Well inside the pad (it is `pads::PAD_H` tall), so either drag has room.
                return Some(Point::new(x, y + 40.0));
            }
            y += 12.0;
        }
        None
    }

    #[test]
    fn a_pad_in_the_hotspots_drags_at_the_first_press_and_after_the_panel_changed() {
        let Ok(mut look) = Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let a = &mut look.app;
        let _ = a.update(Message::AddInstrument);
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Inst(1))));
        hot(a, Channel::Inst(0), &RowKind::SynthPads);
        hot(a, Channel::Inst(0), &RowKind::Output);
        let _ = a.update(Message::Hot(HotMsg::Toggle));
        a.studio.reset_history();
        look.settle(&[]);
        let t = look.app.studio.channel_track(Channel::Inst(0)).unwrap();
        let at = |look: &Look| (look.app.studio.param_of(t, "cutoff").unwrap(), look.app.studio.param_of(t, "resonance").unwrap());
        let Some(p) = find_pad(&mut look) else { panic!("the pad is in the hotspots panel") };
        look.app.studio.reset_history();
        let start = at(&look);
        let pressed = drag(&mut look, p, (30.0, -30.0), at);
        assert!(pressed != start, "the press put the puck there");
        let moved = at(&look);
        assert!(moved.0 > pressed.0 && moved.1 > pressed.1, "moved by the first drag: {pressed:?} → {moved:?}");
        assert_eq!(look.app.studio.engine.undo_history().len(), 1, "one undo step");
        assert_eq!(look.app.studio.active, 1, "the inspected instrument stays the second");
        // A flame and a fold change the panel (nothing held): the next drag is a first press too.
        let chan = look.app.chan_key(Channel::Inst(0));
        let _ = look.app.update(Message::Hot(HotMsg::HotFold(row_key(&chan, &RowKind::Output))));
        hot(&mut look.app, Channel::Inst(1), &RowKind::Osc);
        look.settle(&[]);
        let p = find_pad(&mut look).expect("still there");
        let pressed = drag(&mut look, p, (-40.0, 20.0), at);
        let again = at(&look);
        assert!(again.0 < pressed.0 && again.1 < pressed.1, "moved again: {pressed:?} → {again:?}");
        assert_eq!(look.app.studio.engine.undo_history().len(), 2);
        assert!(look.app.view.hotspots, "the hotspots still shown");
    }
}
