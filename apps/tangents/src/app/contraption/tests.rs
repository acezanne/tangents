//! tg-plate and tg-workshop in the app, each as a track's instrument and as an insert: every
//! parameter a lane's, the matrix's and a bound control's; the panels in both themes whatever the
//! settings; presets, the user's own among them, as undo steps; the contraption floating over the
//! whole window, knocked, dragged and heard, the app untouched beside it.

use super::*;
use crate::app::devices;
use crate::app::hotspots::RowKind;
use crate::app::inst_switch::{InstMsg, Pos};
use crate::look::Look;
use crate::model::project::Store;
use crate::ui::theme::Palette;
use iced::{Point, Rectangle, Size};
use soundcraft_dsp::plugins::contraption::is_link;
use soundcraft_dsp::plugins::plate::PLATE_INFO;
use soundcraft_dsp::plugins::workshop::WORKSHOP_INFO;
use soundcraft_playback::Driver;
use std::time::{Duration, Instant};

const CH: Channel = Channel::Inst(0);
const PLAYED: Seat = Seat { ch: CH, slot: None };

fn put(a: &mut Tangents, plugin: &str, insert: bool) -> Seat {
    let _ = a.update(Message::Mix(MixMsg::Tab(CH)));
    if insert {
        let _ = a.update(Message::Mix(MixMsg::AddFx(plugin.into())));
        return Seat { ch: CH, slot: a.studio.effects(CH).last().map(|f| f.slot) };
    }
    let t = a.studio.synth;
    let _ = a.update(Message::Inst(InstMsg::Pick(t.0, if plugin == PLATE_ID { Pos::Plate } else { Pos::Workshop })));
    PLAYED
}

fn app(plugin: &str, insert: bool) -> (Tangents, Seat) {
    let mut a = crate::app::roll::tests_support::app();
    let seat = put(&mut a, plugin, insert);
    (a, seat)
}

fn set_of(a: &Tangents, seat: Seat, id: &str) -> f32 {
    match seat.slot {
        Some(slot) => a.studio.fx_param(seat.ch, slot, id),
        None => a.studio.param_of(a.studio.synth, id),
    }
    .unwrap()
}

/// The app offscreen with a contraption out (none without a GPU: the test is skipped), and its
/// player's driver.
fn look(step: &str) -> Option<(Look, Driver)> {
    let (app, driver) = devices::driven(|| Tangents::boot(None));
    let mut l = Look::new(app).ok()?;
    for s in ["scale=1", "size=1280x800", &format!("msg={step}")] {
        l.step(s).ok()?;
    }
    l.settle(&[]);
    Some((l, driver))
}

fn peak(l: &Look, d: &mut Driver, secs: f32) -> f32 {
    let rate = l.app.studio.engine.session().sample_rate.hz() as f32;
    (0..(secs * rate / 512.0).ceil() as usize).fold(0.0, |peak, _| d.render(512).iter().fold(peak, |m, x| m.max(x.abs())))
}

/// Where the place `at` of the floating contraption's body is in the window (the view at home).
fn seen(l: &Look, body: usize, at: [f32; 2]) -> Point {
    let (_, c) = l.app.con_now(l.app.con_seat().unwrap()).unwrap();
    contraption3d::seen_from_home(&c, Rectangle::with_size(Size::new(1280.0, 800.0)), body, at)
}

#[test]
fn chosen_on_the_switch_or_as_an_effect_it_has_its_panel() {
    for (plugin, rows) in [(PLATE_ID, vec![RowKind::Plate]), (WORKSHOP_ID, vec![RowKind::Workshop])] {
        let (a, _) = app(plugin, false);
        assert_eq!(a.studio.instrument(a.studio.synth).as_deref(), Some(plugin));
        assert_eq!(a.sound_rows(CH), rows);
        let (a, seat) = app(plugin, true);
        assert_eq!(a.con_info(seat).map(|i| i.id), Some(plugin));
        assert_eq!(a.con_info(PLAYED).map(|i| i.id), None, "and only there");
    }
}

#[test]
fn every_parameter_is_a_lane_a_matrix_target_and_a_bound_control() {
    // Everything of a contraption but whose notes strike it, which is chosen like a duck's source.
    let panel = [include_str!("../panel/contraption.rs"), include_str!("../../ui/cymbal_curves.rs")].concat();
    for info in [&PLATE_INFO, &WORKSHOP_INFO] {
        let lane = crate::app::lane::LaneParams::for_instrument(Some(info.id));
        let controls = || info.params.iter().filter(|p| !is_link(p.id));
        assert_eq!(lane.all().iter().map(|p| p.id).collect::<Vec<_>>(), controls().map(|p| p.id).collect::<Vec<_>>());
        let on = [app(info.id, false), app(info.id, true)];
        for p in controls() {
            assert!(crate::app::matrix::find_param(info.id, p.id).is_some(), "{} a matrix target", p.id);
            for (a, seat) in &on {
                let axes = a.con_axes(*seat, &[p.id]);
                assert!(axes.len() == 1 && !axes[0].is_empty(), "{}: its axes", p.id);
            }
            // Its control: named whole, by what it is of its part (`_size` of body 2), or as the
            // second of a place.
            let part = p.id.trim_start_matches(|c: char| c.is_ascii_lowercase()).trim_start_matches(|c: char| c.is_ascii_digit());
            let named = |id: &str| panel.contains(&format!("\"{id}\"")) || panel.contains(&format!("{{i}}{id}\""));
            let second = PLACES.iter().find(|ids| ids[1] == p.id).map(|ids| ids[0]);
            let whole = second.unwrap_or(p.id);
            let first = part.replace("_y", "_x");
            assert!(named(whole) || named(&first), "{} has a control in the panel", p.id);
        }
    }
}

/// A cymbal's presets are a step each, and a point of its lanes is one too, moved in its own units and left alone by
/// the others.
#[test]
fn a_cymbal_is_chosen_and_bent_a_step_at_a_time() {
    use crate::ui::cymbal_curves::{Lane, Moves, moves, upright};
    use soundcraft_dsp::plugins::plate::CYMBALS;
    for insert in [false, true] {
        let (mut a, seat) = app(PLATE_ID, insert);
        for (i, c) in CYMBALS.iter().enumerate() {
            let undo = a.studio.engine.undo_history().len();
            let _ = a.update(Message::Contraption(ConMsg::Cymbal(seat, i)));
            assert!(c.is(|id| set_of(&a, seat, id)), "{}", c.name);
            assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "{}: one step", c.name);
        }
        let _ = a.update(Message::Contraption(ConMsg::Cymbal(seat, 0)));
        let formed = |a: &Tangents| a.con_now(seat).unwrap().1.bodies[0].formed;
        let (was, undo) = (formed(&a), a.studio.engine.undo_history().len());
        let drag = |a: &mut Tangents, point, by: (f32, f32)| {
            for input in [XyInput::Begin(None), XyInput::Drag { dx: by.0, dy: by.1, fine: false }, XyInput::End] {
                let _ = a.update(match moves(point) {
                    Moves::Both(ids) => seat.pad(ids, input),
                    Moves::Up(id) => seat.knob(id, upright(input)),
                });
            }
        };
        // A tenth of the lane up, a twentieth of it out.
        drag(&mut a, (Lane::Shape, 4), (0.05, -0.1));
        let now = formed(&a);
        assert!((now.shape[4] - was.shape[4] - 4.0).abs() < 0.05 && (now.out[4] - was.out[4] - 0.05).abs() < 1e-3, "{now:?}");
        drag(&mut a, (Lane::Offset, 8), (0.5, 0.25));
        let last = formed(&a);
        assert!((last.offset[8] + 1.0).abs() < 0.02, "{last:?}");
        assert_eq!((last.shape, last.thick, last.out), (now.shape, now.thick, now.out));
        assert_eq!(a.studio.engine.undo_history().len(), undo + 2, "a step each");
    }
}

#[test]
fn the_places_are_the_tables_own() {
    let all = |id: &str| PLATE_INFO.param(id).or(WORKSHOP_INFO.param(id)).is_some();
    assert!(PLACES.iter().flatten().all(|id| all(id)));
    let places = |info: &PluginInfo| info.params.iter().filter(|p| p.id.ends_with("_x")).all(|p| place(p.id).is_some());
    assert!(places(&PLATE_INFO) && places(&WORKSHOP_INFO), "every place there is has its pad");
}

#[test]
fn the_panels_build_in_both_themes_whatever_the_settings() {
    for (plugin, insert) in [(PLATE_ID, false), (PLATE_ID, true), (WORKSHOP_ID, false), (WORKSHOP_ID, true)] {
        let (mut a, seat) = app(plugin, insert);
        let info = a.con_info(seat).unwrap();
        a.contraption.open = Some((a.studio.synth, seat.slot));
        for round in 0..3 {
            if round > 0 {
                let all: Vec<(&str, f32)> = info.params.iter().map(|p| (p.id, if round == 1 { p.min } else { p.max })).collect();
                a.con_set(seat, "t", &all);
            }
            for (bench, tab) in Bench::ALL.into_iter().zip(PlateTab::ALL.into_iter().cycle()) {
                (a.contraption.bench, a.contraption.tab) = (bench, tab);
                for p in [Palette::DARK, Palette::LIGHT] {
                    theme::install(p);
                    drop(a.view());
                }
            }
        }
        theme::install(Palette::DARK);
    }
}

#[test]
fn a_preset_is_one_step_and_the_users_own_come_back() {
    let dir = crate::tempdir::TempDir::new("tangents-contraption-presets");
    let (mut a, seat) = app(WORKSHOP_ID, true);
    a.projects.store = Some(Store::new(dir.to_path_buf()));
    let said = |a: &Tangents| a.con_now(seat).unwrap().1;
    for (i, p) in PRESETS.iter().enumerate() {
        let undo = a.studio.engine.undo_history().len();
        let was = said(&a);
        let _ = a.update(Message::Contraption(ConMsg::Load(seat, Preset::Own(i))));
        assert_eq!(said(&a), p.contraption, "{}", p.name);
        if was != p.contraption {
            assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "{}: one step", p.name);
        }
    }
    // One of the user's: the last preset with a wooden first body, kept, left, and brought back.
    let _ = a.update(Message::Contraption(ConMsg::Material(seat, 0, 2)));
    a.con_set(seat, "t", &[("level", -7.0)]);
    let own = said(&a);
    let _ = a.update(Message::Contraption(ConMsg::Save(seat)));
    assert!(a.contraption.mine.is_empty(), "not without a name");
    let _ = a.update(Message::Contraption(ConMsg::Name("  my  first ".into())));
    let _ = a.update(Message::Contraption(ConMsg::Save(seat)));
    assert_eq!(a.contraption.mine.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["my first"]);
    let _ = a.update(Message::Contraption(ConMsg::Load(seat, Preset::Own(0))));
    a.con_set(seat, "t", &[("level", 3.0)]);
    let _ = a.update(Message::Contraption(ConMsg::Load(seat, Preset::Mine("my first".into()))));
    assert_eq!(said(&a), own);
    assert_eq!(set_of(&a, seat, "level"), 3.0, "how loud it is here stays as it is");
    assert_eq!(ContraptionState::new(Some(&*dir), None).mine, a.contraption.mine, "and it is there at the next start");
    let _ = a.update(Message::Contraption(ConMsg::Delete("my first".into())));
    assert!(a.contraption.mine.is_empty() && ContraptionState::new(Some(&*dir), None).mine.is_empty());
}

#[test]
fn an_insert_is_struck_by_its_own_track_or_another() {
    let (mut a, seat) = app(PLATE_ID, true);
    let drums = a.studio.base_drums;
    let _ = a.update(Message::Contraption(ConMsg::Source(seat, Some((drums, Some(38))))));
    assert_eq!((set_of(&a, seat, "source"), set_of(&a, seat, "note")), (drums.0 as f32, 38.0));
    let own = a.studio.synth;
    let _ = a.update(Message::Contraption(ConMsg::Source(seat, Some((own, None)))));
    assert_eq!((set_of(&a, seat, "source"), set_of(&a, seat, "note")), (0.0, -1.0), "its own is the same as none chosen");
}

/// "manually", of tg-plate and tg-workshop, an instrument and an insert: one undo step; the chooser
/// offers it and says it; which exciters notes strike is then nobody's to press.
#[test]
fn struck_manually_is_chosen_on_either_device_wherever_it_stands() {
    for (plugin, insert) in [(PLATE_ID, false), (PLATE_ID, true), (WORKSHOP_ID, false), (WORKSHOP_ID, true)] {
        let (mut a, seat) = app(plugin, insert);
        (a.contraption.tab, a.contraption.bench) = (PlateTab::Exciters, Bench::Exciters);
        assert!(!a.con_manually(seat));
        let undo = a.studio.engine.undo_history().len();
        let _ = a.update(Message::Contraption(ConMsg::Manually(seat)));
        assert_eq!((set_of(&a, seat, "source"), set_of(&a, seat, "note")), (MANUALLY, -1.0), "{plugin}");
        assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "{plugin}: one step");
        assert!(a.con_manually(seat));
        let popup = seat.slot.map_or(crate::state::Popup::StruckBy(CH), |s| crate::state::Popup::DuckSource(CH, s));
        let _ = a.update(Message::Toggle(popup));
        drop(a.view());
        // A project bringing its tracks elsewhere leaves it as it is.
        let t = a.studio.synth;
        let r = a.studio.action("t", |s, k| s.fix_duck_sources(k, &[(t.0, t)], &[]));
        assert!(r.is_ok() && a.con_manually(seat));
        let _ = a.update(Message::Contraption(ConMsg::Source(seat, None)));
        assert_eq!(set_of(&a, seat, "source"), 0.0);
    }
}

/// Through the app's own player: struck "manually", a note played on the track is silent and a click
/// on the model is heard.
#[test]
fn struck_manually_a_key_is_silent_and_a_click_is_heard() {
    for insert in [false, true] {
        let (mut a, mut d) = devices::driven(|| Tangents::boot(None));
        let seat = put(&mut a, PLATE_ID, insert);
        let mut peak = |secs: f32| (0..(secs * 48_000.0 / 512.0) as usize).fold(0.0f32, |peak, _| d.render(512).iter().fold(peak, |m, x| m.max(x.abs())));
        let _ = a.update(Message::Contraption(ConMsg::Manually(seat)));
        if !insert {
            peak(0.2);
            let ch = a.studio.audition_channel(a.studio.synth);
            a.audition.key_down(ch, 60, 127);
            let loud = peak(0.3);
            a.audition.key_up(ch, 60);
            assert!(loud < 1e-6, "a key: {loud}");
        }
        peak(0.2);
        let _ = a.update(Message::Contraption(ConMsg::Hand(Hand::Knock { body: 0, at: [0.6, 0.3], strength: 1.0 })));
        let loud = peak(0.3);
        assert!(loud > 0.003, "insert {insert}: a click: {loud}");
    }
}

#[test]
fn it_floats_over_the_window_one_at_a_time_and_escape_puts_it_away() {
    let Some((mut l, _d)) = look("plate-open") else { return };
    let t = l.app.studio.synth;
    assert_eq!(l.app.contraption.open, Some((t, None)));
    l.step("key=escape").unwrap();
    assert_eq!(l.app.contraption.open, None);
    let _ = l.app.update(Message::Contraption(ConMsg::PopOut(PLAYED)));
    assert!(l.app.con_seat().is_some());
    let _ = l.app.update(Message::Pop(crate::app::pop::PopMsg::PopOut(t.0)));
    assert_eq!(l.app.contraption.open, None, "one thing floats at a time");
    let _ = l.app.update(Message::Contraption(ConMsg::PopOut(PLAYED)));
    let _ = l.app.update(Message::Inst(InstMsg::Pick(t.0, Pos::Synth)));
    assert!(l.app.con_seat().is_none(), "its device gone, nothing floats");
}

/// The sheet is drawn in both themes; scaled up it reaches across the window.
#[test]
fn the_sheet_is_drawn_and_scales_to_the_window() {
    let Some((mut l, _d)) = look("plate-open") else { return };
    l.app.contraption.aura = 0.0;
    let errors = crate::ui::gpu_guard::count();
    for mode in ["dark", "light"] {
        l.step(&format!("msg=theme:{mode}")).unwrap();
        l.settle(&[]);
        let (w, h, out) = l.pixels();
        let open = l.app.contraption.open.take();
        l.settle(&[]);
        let (_, _, away) = l.pixels();
        l.app.contraption.open = open;
        let changed = |x0: u32, x1: u32| {
            let at = |x: u32, y: u32| ((y * w + x) * 4) as usize;
            (h / 3..h * 3 / 4)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .filter(|(x, y)| out[at(*x, *y)..at(*x, *y) + 3] != away[at(*x, *y)..at(*x, *y) + 3])
                .count()
        };
        assert!(changed(w / 2 - 50, w / 2 + 50) > 5000, "{mode}: it is in the middle");
        assert_eq!(changed(0, 40), 0, "{mode}: and not at the edge");
    }
    l.step("msg=theme:dark").unwrap();
    // As near as the wheel brings it (the glide stepped by hand) it goes over the window's edges.
    let edges = |l: &mut Look| {
        let (w, h, out) = l.pixels();
        [w / 40, w - w / 40].map(|x| out[((h / 2 * w + x) * 4) as usize..][..3].to_vec())
    };
    let small = edges(&mut l);
    l.step("wheel=640,420,40").unwrap();
    let t0 = Instant::now();
    for k in 1..200 {
        if l.after_redraw(t0 + Duration::from_millis(16 * k)).0.is_none() {
            break;
        }
    }
    let large = edges(&mut l);
    assert!(small[0] != large[0] && small[1] != large[1], "it fills the window: {small:?} {large:?}");
    assert_eq!(crate::ui::gpu_guard::count(), errors, "no graphics errors");
}

/// The aura dims the arrangement round the sheet, the more of it the higher it is set, and nothing
/// at the window's edges.
#[test]
fn the_aura_dims_the_arrangement_and_leaves_the_edges_alone() {
    let Some((mut l, _d)) = look("plate-open") else { return };
    let mut shot = |aura: f32| {
        l.app.contraption.aura = aura;
        l.settle(&[]);
        l.pixels()
    };
    let (w, _, off) = shot(0.0);
    let (half, full) = (shot(0.5).2, shot(1.0).2);
    let room = l.app.con_room();
    let inside = |i: usize| {
        let (x, y) = ((i % w as usize) as f32, (i / w as usize) as f32);
        x >= room[0] && x < 1280.0 - room[2] && y >= room[1] && y < 800.0 - room[3]
    };
    // (The bar has the slider itself: it is no part of what is dimmed, but it lies inside.)
    let changed = |to: &[u8], within: bool| {
        let pixels = off.chunks(4).zip(to.chunks(4)).enumerate();
        pixels.filter(|(i, (a, b))| inside(*i) == within && (0..3).any(|k| a[k].abs_diff(b[k]) > 3)).count()
    };
    assert_eq!((changed(&half, false), changed(&full, false)), (0, 0), "the toolbar, the rail and the panel stay");
    let (some, more) = (changed(&half, true), changed(&full, true));
    assert!(some > 10_000 && more > some + some / 4, "it reaches further: {some}, {more}");
}

/// The aura goes round the controls as round the model, in both themes, and along when they move;
/// the controls themselves look the same with it and without.
#[test]
fn the_aura_goes_round_the_controls_too() {
    let Some((mut l, _d)) = look("plate-open") else { return };
    let mut bars = Vec::new();
    for turn in [None, Some("wheel=640,420,4")] {
        if let Some(turn) = turn {
            l.step(turn).unwrap();
            let t0 = Instant::now();
            for k in 1..200 {
                if l.after_redraw(t0 + Duration::from_millis(16 * k)).0.is_none() {
                    break;
                }
            }
        }
        let bar = bar_of(&mut l);
        bars.push(bar);
        for mode in ["dark", "light"] {
            l.step(&format!("msg=theme:{mode}")).unwrap();
            // The arrangement as it is and with every drum hit there can be: how much of the
            // difference shows close round the controls (what else is there is in both).
            let shot = |l: &mut Look, aura: f32| {
                l.app.contraption.aura = aura;
                l.settle(&[]);
                l.pixels()
            };
            let (w, _, off) = shot(&mut l, 0.0);
            let on = shot(&mut l, 0.6).2;
            let step = l.app.studio.ticks_per_beat() / 4;
            let all = |s: &mut crate::studio::Studio, k: &str| {
                (0..14).flat_map(|r| (0..16).map(move |i| (r, i))).try_for_each(|(r, i)| s.set_drum_hit(k, r, i * step, step, true).map(drop))
            };
            l.app.studio.action("hits", all).unwrap();
            let on_full = shot(&mut l, 0.6).2;
            let off_full = shot(&mut l, 0.0).2;
            let _ = l.app.update(Message::Undo);
            let round = |a: &[u8], b: &[u8]| -> u32 {
                let line = |y: f32| (bar.x as u32..(bar.x + bar.width) as u32).map(move |x| (x, y as u32));
                let side = |x: f32| ((bar.y + 4.0) as u32..(bar.y + bar.height - 4.0) as u32).map(move |y| (x as u32, y));
                // (Two rows over it: one alone can lie between two of the arrangement's lanes, where nothing changes.)
                let over = line(bar.y - 5.0).chain(line(bar.y - 12.0));
                let near = over.chain(line(bar.y + bar.height + 5.0)).chain(side(bar.x - 5.0)).chain(side(bar.x + bar.width + 5.0));
                near.map(|(x, y)| ((y * w + x) * 4) as usize).map(|i| (0..3).map(|k| u32::from(a[i + k].abs_diff(b[i + k]))).sum::<u32>()).sum()
            };
            let (bare, dimmed) = (round(&off, &off_full), round(&on, &on_full));
            assert!(bare > 10_000 && dimmed * 5 < bare, "{mode}: round the controls {bar:?}: {bare} → {dimmed}");
            // (The bar's foot, clear of the slider: its top is the materials' previews, which
            // stand over its edge with the arrangement between them.)
            let head = |img: &[u8]| -> Vec<u8> {
                let row = |y: u32| ((y * w + bar.x as u32 + 12) * 4) as usize..((y * w + (bar.x + bar.width) as u32 - 12) * 4) as usize;
                let foot = (bar.y + bar.height) as u32;
                (foot - 9..foot - 3).flat_map(|y| img[row(y)].to_vec()).collect()
            };
            let changed = head(&off).iter().zip(head(&on)).map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0);
            assert!(changed <= 12, "{mode}: the controls are not dimmed: {changed}");
        }
    }
    l.step("msg=theme:dark").unwrap();
    assert!(bars[0] != bars[1], "it moved: {bars:?}");
}

/// Where the floating controls lie.
fn bar_of(l: &mut Look) -> Rectangle {
    struct Bar(Option<Rectangle>);
    impl iced::advanced::widget::Operation for Bar {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
            operate(self);
        }
        fn container(&mut self, id: Option<&iced::advanced::widget::Id>, bounds: Rectangle) {
            if id == Some(&iced::advanced::widget::Id::new(crate::app::panel::contraption::BAR_ID)) {
                self.0 = Some(bounds);
            }
        }
    }
    let mut b = Bar(None);
    l.operate(&mut b);
    b.0.expect("the controls")
}

/// How far it dims, and that notes are not to move it, is kept for the next start.
#[test]
fn the_view_is_kept_in_the_prefs() {
    let dir = crate::tempdir::TempDir::new("tangents-contraption-aura");
    let (mut a, _) = app(PLATE_ID, true);
    assert_eq!(a.contraption.aura, AURA);
    a.projects.store = Some(Store::new(dir.to_path_buf()));
    let _ = a.update(Message::Contraption(ConMsg::Aura(0.8)));
    let _ = a.update(Message::Contraption(ConMsg::AuraDone));
    let _ = a.update(Message::Contraption(ConMsg::Animate(false)));
    let kept = ContraptionState::new(None, Some(&Store::new(dir.to_path_buf()).prefs()));
    assert_eq!((kept.aura, kept.animate), (0.8, false));
    assert!(ContraptionState::new(None, None).animate);
}

/// The controls lie under the sheet, wherever it is moved to, and never past the arrangement.
#[test]
fn the_bar_lies_under_the_sheet() {
    let Some((mut l, _d)) = look("plate-open") else { return };
    let undo = l.app.studio.engine.undo_history().len();
    // The lowest corner of the sheet, seen from home, and a point on the bar under it, beside its controls.
    let low = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]].map(|at| seen(&l, 0, at).y).into_iter().fold(0.0, f32::max);
    // The bar takes what is pressed on it: no knock.
    let bar = bar_of(&mut l);
    assert!(bar.y > low - 1.0, "{bar:?} under {low}");
    l.step(&format!("click={},{}", bar.x + 4.0, bar.center_y())).unwrap();
    assert_eq!(l.app.contraption.sent, 0, "the bar's, not the sheet's");
    assert_eq!(l.app.studio.engine.undo_history().len(), undo, "nor the arrangement's");
    assert!(l.app.con_seat().is_some());
}

/// A plate made larger pushes the controls down; made smaller again it leaves them there (they do
/// not swing with a plate whose size is played); scaling the view puts them back under it.
#[test]
fn the_bar_stays_where_a_grown_plate_pushed_it() {
    let Some((mut l, _d)) = look("plate-open") else { return };
    let seat = l.app.con_seat().unwrap();
    let at = |l: &mut Look, size: f32| {
        l.app.con_set(seat, "t", &[("size", size)]);
        l.settle(&[]);
        bar_of(l).y
    };
    let first = bar_of(&mut l).y;
    let grown = at(&mut l, 150.0);
    assert!(grown > first, "pushed down: {first} -> {grown}");
    let back = at(&mut l, 15.0);
    assert_eq!(back, grown, "left where it was pushed");
    // Under the pointer it does not move, however the plate grows; let go, it is pushed.
    let on = bar_of(&mut l);
    l.step(&format!("move={},{}", on.center_x(), on.y + 4.0)).unwrap();
    assert_eq!(at(&mut l, 300.0), grown, "held under the pointer");
    l.step("move=20,790").unwrap();
    l.settle(&[]);
    assert!(bar_of(&mut l).y > grown, "let go, it is pushed on");
    // The view scaled down by hand: under the plate as it is seen now.
    l.app.con_set(seat, "t", &[("size", 15.0)]);
    l.step("wheel=640,420,-4").unwrap();
    l.settle(&[]);
    assert!(bar_of(&mut l).y < grown, "back under it");
}

/// The device brings its contraption up when it is chosen, added or switched on; the panel's row and
/// switching it off put it away.
#[test]
fn it_is_shown_with_its_device() {
    for plugin in [PLATE_ID, WORKSHOP_ID] {
        assert_eq!(app(plugin, false).0.con_seat(), Some(PLAYED), "{plugin} chosen");
        let (mut a, seat) = app(plugin, true);
        assert_eq!(a.con_seat(), Some(seat), "{plugin} added");
        let _ = a.update(Message::Contraption(ConMsg::PopOut(seat)));
        assert_eq!(a.con_seat(), None, "the row hides it");
        let _ = a.update(Message::Contraption(ConMsg::PopOut(seat)));
        assert_eq!(a.con_seat(), Some(seat), "and shows it");
        let _ = a.update(Message::Mix(MixMsg::Bypass(seat.slot.unwrap())));
        assert_eq!(a.con_seat(), None, "off");
        let _ = a.update(Message::Mix(MixMsg::Bypass(seat.slot.unwrap())));
        assert_eq!(a.con_seat(), Some(seat), "on");
    }
}

/// A press on an exciter's spring sets that exciter off; nothing is moved.
#[test]
fn a_press_on_a_spring_sets_its_exciter_off() {
    for step in ["plate-open", "plate-fx-open"] {
        let Some((mut l, mut d)) = look(step) else { return };
        assert!(peak(&l, &mut d, 0.3) < 1e-6, "{step}: silent at first");
        let undo = l.app.studio.engine.undo_history().len();
        let (_, c) = l.app.con_now(l.app.con_seat().unwrap()).unwrap();
        let p = contraption3d::spring_from_home(&c, Rectangle::with_size(Size::new(1280.0, 800.0)), 0);
        l.step(&format!("click={},{}", p.x, p.y)).unwrap();
        let loud = peak(&l, &mut d, 0.3);
        assert!(loud > 0.003, "{step}: heard: {loud}");
        assert_eq!(l.app.events.mem.notes.ring.iter().map(|s| s.v.pitch).collect::<Vec<_>>(), [EXCITER_NOTE], "{step}");
        assert_eq!(l.app.studio.engine.undo_history().len(), undo, "{step}: nothing moved");
    }
}

/// A press on the sheet knocks it and is heard with the transport stopped, whether it is the
/// track's instrument or an effect on it.
#[test]
fn a_press_on_the_sheet_is_heard_as_an_instrument_and_as_an_effect() {
    for step in ["plate-open", "plate-fx-open"] {
        let Some((mut l, mut d)) = look(step) else { return };
        assert!(peak(&l, &mut d, 0.3) < 1e-6, "{step}: silent at first");
        let undo = l.app.studio.engine.undo_history().len();
        let p = seen(&l, 0, [0.6, 0.2]);
        l.step(&format!("click={},{}", p.x, p.y)).unwrap();
        assert_eq!(l.app.contraption.sent, 1, "{step}: one knock");
        let loud = peak(&l, &mut d, 0.3);
        assert!(loud > 0.003, "{step}: heard: {loud}");
        assert_eq!(l.app.studio.engine.undo_history().len(), undo, "{step}: nothing under it was edited");
    }
}

/// So it is on the main output and on an aux return, which have no notes of their own.
#[test]
fn a_knock_is_heard_on_main_and_on_an_aux() {
    let (mut a, mut d) = devices::driven(|| Tangents::boot(None));
    let mut peak = |secs: f32| (0..(secs * 48_000.0 / 512.0) as usize).fold(0.0f32, |peak, _| d.render(512).iter().fold(peak, |m, x| m.max(x.abs())));
    for ch in [Channel::Main, Channel::Aux(0)] {
        let _ = a.update(Message::Mix(MixMsg::Tab(ch)));
        let _ = a.update(Message::Mix(if ch == Channel::Main { MixMsg::AddFx(PLATE_ID.into()) } else { MixMsg::SetAux(0, PLATE_ID.into()) }));
        let slot = if ch == Channel::Main { a.studio.effects(ch).last().map(|f| f.slot) } else { Some(0) };
        let seat = Seat { ch, slot };
        assert_eq!(a.con_seat(), Some(seat), "{ch:?}: shown as it is added");
        peak(0.2);
        let _ = a.update(Message::Contraption(ConMsg::Hand(Hand::Knock { body: 0, at: [0.6, 0.3], strength: 1.0 })));
        let loud = peak(0.3);
        assert!(loud > 0.003, "{ch:?}: heard: {loud}");
        a.con_set(seat, "quiet", &[("level", -36.0)]);
    }
}

/// tg-pop's stick, put together on the bench, is pulled and heard too.
#[test]
fn a_stick_on_the_bench_is_pulled() {
    let Some((mut l, mut d)) = look("workshop:0-open") else { return };
    let p = seen(&l, 1, [0.7, 0.5]);
    l.step(&format!("hold={},{},{},{}", p.x, p.y, p.x + 80.0, p.y + 8.0)).unwrap();
    assert!(peak(&l, &mut d, 0.1) < 1e-6, "held it is silent");
    l.step("release=").unwrap();
    let loud = peak(&l, &mut d, 0.3);
    assert!(loud > 0.003, "let go it sounds: {loud}");
}

/// A mark dragged on the sheet moves its two parameters, one undo step; nothing is knocked.
#[test]
fn a_mark_is_dragged_along_the_sheet() {
    for step in ["plate-open", "plate-fx-open"] {
        let Some((mut l, _d)) = look(step) else { return };
        let seat = l.app.con_seat().unwrap();
        let at = |l: &Look| [set_of(&l.app, seat, "pickup1_x"), set_of(&l.app, seat, "pickup1_y")];
        let undo = l.app.studio.engine.undo_history().len();
        let (from, to) = (at(&l), [0.5, 0.75]);
        let (p, q) = (seen(&l, 0, from), seen(&l, 0, to));
        l.step(&format!("drag={},{},{},{}", p.x, p.y, q.x, q.y)).unwrap();
        let now = at(&l);
        assert!((now[0] - to[0]).abs() < 0.03 && (now[1] - to[1]).abs() < 0.03, "{step}: under the pointer: {now:?}");
        assert_eq!(l.app.studio.engine.undo_history().len(), undo + 1, "{step}: one step");
        assert_eq!(l.app.contraption.sent, 0, "{step}: no knock");
    }
}

/// Well beside the contraption the window is the app's own.
#[test]
fn beside_it_the_app_goes_on_as_ever() {
    let Some((mut l, _d)) = look("plate-open") else { return };
    let bar = contraption3d::seen_from_home(&PRESETS[1].contraption, Rectangle::with_size(Size::new(1280.0, 800.0)), 0, [0.0, 0.0]);
    let kit = l.app.view.canvas_tool;
    // The first of the tools in the rail at the left.
    l.step("click=36,89").unwrap();
    assert!(bar.x > 200.0 && l.app.view.canvas_tool != kit, "the tool was changed");
    assert!(l.app.contraption.open.is_some());
}

/// A frame of the app as it sounds: what was played, the meters, the window.
fn frame(l: &mut Look, d: &mut Driver, now: &mut Instant) -> bool {
    *now += Duration::from_millis(16);
    (0..2).for_each(|_| drop(d.render(512)));
    l.app.meters.tick(&l.app.player, *now);
    l.after_redraw(*now).0.is_some()
}

/// It moves when a note strikes it and rests when still: no frames asked for then. Nor at all when notes
/// are not to be seen.
#[test]
fn a_note_moves_it_and_it_comes_to_rest() {
    for step in ["workshop:4-open", "plate-open"] {
        let Some((mut l, mut d)) = look(step) else { return };
        let mut now = Instant::now();
        frame(&mut l, &mut d, &mut now);
        assert!(!frame(&mut l, &mut d, &mut now), "{step}: at rest it asks for nothing");
        let ch = l.app.studio.audition_channel(l.app.studio.synth);
        let mut moved = |l: &mut Look| {
            l.app.audition.key_down(ch, 60, 100);
            // (The key is on its way for a few frames.)
            let begun = (0..20).position(|_| frame(l, &mut d, &mut now));
            let frames = begun.map_or(0, |_| (0..60 * 60).take_while(|_| frame(l, &mut d, &mut now)).count());
            l.app.audition.key_up(ch, 60);
            frame(l, &mut d, &mut now);
            frames
        };
        let frames = moved(&mut l);
        assert!(frames > 20 && frames < 60 * 60, "{step}: a note moved it, and it settled: {frames} frames");
        let _ = l.app.update(Message::Contraption(ConMsg::Animate(false)));
        assert_eq!(moved(&mut l), 0, "{step}: left still");
    }
}

/// An insert's transducer is seen to play what its channel does, wherever the insert is; and to stop.
#[test]
fn the_transducer_is_seen_to_play() {
    for main in [false, true] {
        let Some((mut l, mut d)) = look("plate-fx-open") else { return };
        if main {
            // On main, which is mixed on a path of its own.
            let _ = l.app.update(Message::Mix(MixMsg::Tab(Channel::Main)));
            let _ = l.app.update(Message::Mix(MixMsg::AddFx(PLATE_ID.into())));
            let slot = l.app.studio.effects(Channel::Main).last().map(|f| f.slot);
            l.app.con_show(Seat { ch: Channel::Main, slot });
        }
        let key = l.app.studio.gesture("t");
        l.app.studio.add_note(&key, &crate::model::notes::NoteKey { pitch: 48, start: 0, length: 960 }).unwrap();
        l.app.studio.end_gesture();
        l.app.sync();
        l.app.player.update_session(l.app.studio.engine.session_arc());
        let mut now = Instant::now();
        l.app.player.play(0, None, None);
        let seat = l.app.con_seat().unwrap();
        let track = l.app.studio.channel_track(seat.ch).unwrap();
        let shake = |l: &Look| l.app.con_sounds(track, seat).map_or(0.0, |r| r.shake);
        let loud = (0..200).any(|_| frame(&mut l, &mut d, &mut now) && shake(&l) > 0.01);
        assert!(loud, "{:?}: it plays", seat.ch);
        l.app.player.stop();
        let frames = (0..60 * 60).take_while(|_| frame(&mut l, &mut d, &mut now) || shake(&l) > 0.0).count();
        assert!(frames < 60 * 60, "{:?}: and it is quiet again", seat.ch);
    }
}

/// Through the app's own player: a loop of kept knocks strikes the plate that was knocked, an
/// instrument or an insert, so its settings are heard in it at once; "manually" leaves it be.
#[test]
fn looped_knocks_follow_the_plates_settings() {
    for insert in [false, true] {
        let (mut a, mut d) = devices::driven(|| Tangents::boot(None));
        let seat = put(&mut a, PLATE_ID, insert);
        let _ = a.update(Message::Contraption(ConMsg::Manually(seat)));
        a.con_set(seat, "t", &[("mix", 100.0)]);
        let key = a.studio.gesture("t");
        let t = a.studio.add_roll_track(&key, None).unwrap();
        a.studio.rolls.push(t);
        let device = (a.studio.channel_track(seat.ch).unwrap(), seat.slot);
        a.studio.add_knock_track(&key, device, t).unwrap();
        let clip = a.studio.roll_tracks()[0].clip;
        let note = crate::model::notes::NoteKey { pitch: 30, start: 0, length: 120 };
        a.studio.add_knocks(&key, clip, &[(note, 127)]).unwrap();
        a.studio.end_gesture();
        // (The new track plays a synth of its own: silent, as the lane makes it.)
        a.midi_step(t, "t", |m| m.internal = false);
        a.sync();
        a.player.update_session(a.studio.engine.session_arc());
        // (A new project's kick is not the plate's.)
        let _ = a.update(Message::Mix(MixMsg::Mute(Channel::Drums)));
        a.player.update_session(a.studio.engine.session_arc());
        let mut heard = |a: &mut Tangents| {
            a.player.play(0, None, None);
            let out: Vec<f32> = (0..40).flat_map(|_| d.render(512)).collect();
            a.player.stop();
            // (Until it has rung out.)
            let quiet = (0..5000).any(|_| d.render(512).iter().all(|x| x.abs() < 1e-5));
            assert!(quiet, "insert {insert}: it rings out");
            out
        };
        let was = heard(&mut a);
        let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak(&was) > 0.003, "insert {insert}: struck ({})", peak(&was));
        a.con_set(seat, "t", &[("size", 25.0), ("material", 3.0)]);
        a.player.update_session(a.studio.engine.session_arc());
        let now = heard(&mut a);
        let apart = was.iter().zip(&now).fold(0.0f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(apart > 0.2 * peak(&was), "insert {insert}: {apart}");
        a.studio.action("t", |s, k| s.set_mute(k, t, true)).unwrap();
        a.player.update_session(a.studio.engine.session_arc());
        assert!(peak(&heard(&mut a)) < 1e-4, "insert {insert}: muted");
    }
}

/// The view a project is left with floats again when it opens, turned, moved and scaled as it was; it
/// does not float in another project, and one put away stays away.
#[test]
fn a_project_opens_with_the_view_it_was_left_with() {
    for step in ["plate-open", "plate-fx-open", "workshop-open", "pop-open"] {
        let dir = crate::tempdir::TempDir::new("tangents-left-floating");
        let store = Store::new(dir.to_path_buf());
        let (app, _d) = devices::driven(|| Tangents::boot(Some(store.clone())));
        let Ok(mut l) = Look::new(app) else { return };
        let begin = Instant::now();
        let mut k = 0;
        // Frames until the view rests.
        let mut rest = |l: &mut Look| {
            for _ in 0..300 {
                k += 1;
                if l.after_redraw(begin + Duration::from_millis(16 * k)).0.is_none() {
                    break;
                }
            }
        };
        for s in ["scale=1", "size=1280x800", &format!("msg={step}")] {
            l.step(s).unwrap();
        }
        rest(&mut l);
        let home = l.app.contraption.eye.now().expect("it was drawn");
        l.step("wheel=640,420,10").unwrap();
        rest(&mut l);
        let near = l.app.contraption.eye.now().unwrap();
        assert!(near.distance < home.distance, "{step}: nearer");
        let left =
            Floating { stand: Some(crate::model::project::Stand { turn: [0.7, 0.2], pan: [0.3, -0.2], ..near }), ..l.app.floating_now().unwrap() };
        l.app.contraption.eye.ask(left.stand);
        rest(&mut l);
        let same = |now: Option<Floating>, what: &str| {
            let (now, was) = (now.expect(what), left.stand.unwrap());
            let stand = now.stand.expect(what);
            assert_eq!((now.track, now.slot, stand.turn, stand.pan), (left.track, left.slot, was.turn, was.pan), "{step}: {what}");
            assert!((stand.distance - was.distance).abs() < 1e-3, "{step}: {what}");
        };
        let id = l.app.projects.meta.id.clone();
        let _ = l.app.update(Message::NewProject);
        assert_eq!(l.app.floating_now(), None, "{step}: not in another project");
        rest(&mut l);
        let _ = l.app.update(Message::OpenProject(id.clone()));
        rest(&mut l);
        same(l.app.floating_now(), "opened again");
        let _ = l.app.update(Message::CloseRequested);
        drop(l);
        let (app, _d) = devices::driven(|| Tangents::boot(Some(store.clone())));
        let Ok(mut l) = Look::new(app) else { return };
        rest(&mut l);
        same(l.app.floating_now(), "started again");
        l.step("key=escape").unwrap();
        let _ = l.app.update(Message::CloseRequested);
        assert_eq!(store.read(&id).unwrap().floating, None, "{step}: put away");
    }
}

/// A view whose device is no longer there does not float.
#[test]
fn a_view_of_a_device_since_gone_does_not_float() {
    let (mut a, seat) = app(PLATE_ID, true);
    let left = a.floating_now().unwrap();
    a.projects.meta.floating = Some(left);
    a.float_again();
    assert_eq!(a.con_seat(), Some(seat));
    a.projects.meta.floating = Some(Floating { slot: Some(9), ..left });
    a.float_again();
    assert_eq!((a.contraption.open, a.pop.open), (None, None));
}

/// A cymbal played with the mouse, in the app: what is held goes on striking, each strike kept; the wheel moves
/// the first exciter's rebound; put away under the hand, it is let go.
#[test]
fn a_cymbal_held_with_the_mouse_goes_on_and_the_wheel_is_the_rebound() {
    for step in ["plate-open", "plate-fx-open"] {
        let Some((mut l, mut d)) = look(step) else { return };
        let seat = l.app.con_seat().unwrap();
        l.app.con_set(seat, "t", &[("body", 1.0)]);
        l.settle(&[]);
        let _ = peak(&l, &mut d, 0.1);
        let (p, q) = (seen(&l, 0, [0.6, 0.85]), seen(&l, 0, [0.7, 0.85]));
        l.step(&format!("hold={},{},{},{}", p.x, p.y, q.x, q.y)).unwrap();
        assert!(peak(&l, &mut d, 0.1) > 0.003, "{step}: struck");
        let _ = peak(&l, &mut d, 2.0);
        assert!(peak(&l, &mut d, 0.3) > 0.003, "{step}: and goes on");
        let notes = l.app.events.body.notes.len();
        let now = std::time::Instant::now();
        (1..=30).for_each(|k| l.app.con_play_tick(now + std::time::Duration::from_millis(k * 20)));
        assert!(l.app.events.body.notes.len() > notes, "{step}: kept");
        l.step(&format!("wheel={},{},3", q.x, q.y)).unwrap();
        assert!(set_of(&l.app, seat, "exciter1_rebound") > 0.0, "{step}: pushed");
        l.step("rpress").unwrap();
        assert!(l.app.contraption.grabbed.is_some() && l.app.contraption.playing.is_some(), "{step}: both hands");
        l.step("rrelease").unwrap();
        l.step("release").unwrap();
        assert!(l.app.contraption.grabbed.is_none() && l.app.contraption.playing.is_none(), "{step}");

        l.step(&format!("hold={},{},{},{}", p.x, p.y, q.x, q.y)).unwrap();
        let _ = l.app.update(Message::Contraption(ConMsg::PopOut(seat)));
        l.app.con_play_tick(std::time::Instant::now());
        assert!(l.app.contraption.playing.is_none(), "{step}: put away");
    }
}

/// The microphones moved by their holder: all it takes along is set, as one step to undo.
#[test]
fn the_microphones_moved_by_hand_are_one_step() {
    use crate::ui::contraption3d::Air;
    use crate::ui::contraption3d::mics::Grip;
    for step in ["plate-mics-open", "plate-fx-mics-open"] {
        let Some((mut l, _)) = look(step) else { return };
        let a = &mut l.app;
        let seat = a.con_seat().unwrap();
        let now = |a: &Tangents| ["mic_turn", "mic_up", "mic_far"].map(|id| set_of(a, seat, id));
        let (was, undo) = (now(a), a.studio.engine.undo_history().len());
        let mut say = |input, values| a.con_msg(ConMsg::Air(Air { grip: Grip::Knot, input, values }));
        say(XyInput::Begin(None), was);
        for k in 1..=3 {
            say(XyInput::Drag { dx: 0.0, dy: 0.0, fine: false }, [10.0 * k as f32, 20.0, 1.0 + k as f32]);
        }
        say(XyInput::End, [30.0, 20.0, 4.0]);
        let at = now(a);
        assert!(at.iter().zip([30.0, 20.0, 4.0]).all(|(a, b)| (a - b).abs() < 1e-3), "{step}: {at:?}");
        assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "{step}");
    }
}
