use super::*;
use crate::look::Look;
use crate::model::project::Store;
use iced::mouse;

/// An app on a saved project in a temp folder.
fn app() -> (Tangents, crate::tempdir::TempDir) {
    let dir = crate::tempdir::TempDir::new("tangents-todo");
    let store = Store::new(dir.to_path_buf());
    let (studio, projects, _) = super::super::projects::Projects::boot(Some(store));
    let mut a = Tangents::with(studio, projects);
    a.projects.placeholder = true;
    let _ = a.update(Message::NewProject);
    a.projects.rename("night drive");
    a.projects.save(&mut a.studio).unwrap();
    a.view.window_w = 960.0;
    a.view.window_h = 640.0;
    (a, dir)
}

fn t(a: &mut Tangents, m: TodoMsg) -> Task<Message> {
    a.update(Message::Todo(m))
}

fn panel(a: &mut Tangents, m: super::super::project_panel::PanelMsg) {
    let _ = a.update(Message::Project(m));
}

/// A made-up capture of a `w` × `h` point window at scale 2: each pixel's red its x in points,
/// green its y (both wrapping at 256).
fn screenshot(w: u32, h: u32) -> window::Screenshot {
    let (pw, ph) = (w * 2, h * 2);
    let mut v = Vec::with_capacity((pw * ph * 4) as usize);
    for y in 0..ph {
        for x in 0..pw {
            v.extend_from_slice(&[(x / 2) as u8, (y / 2) as u8, 40, 255]);
        }
    }
    window::Screenshot::new(v, Size::new(pw, ph), 2.0)
}

/// "Create to-do", the capture given, an area dragged: the popup.
fn picked(a: &mut Tangents, r: Rectangle) {
    let _ = t(a, TodoMsg::Start);
    assert!(matches!(a.todo.phase, Some(Phase::Arming { .. })));
    let _ = t(a, TodoMsg::Shot(screenshot(960, 640)));
    assert_eq!(a.todo.phase, Some(Phase::Picking));
    let _ = t(a, TodoMsg::Pick(PickEvent::Area(r)));
    assert_eq!(a.todo.phase, Some(Phase::Naming));
}

fn shots_dir(a: &Tangents) -> std::path::PathBuf {
    a.projects.store.as_ref().unwrap().dir(&a.projects.meta.id).join(jottings::SHOTS_DIR)
}

fn files(d: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> =
        std::fs::read_dir(d).map(|r| r.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn create(a: &mut Tangents, words: &str, r: Rectangle) -> u64 {
    picked(a, r);
    let _ = t(a, TodoMsg::Input(words.into()));
    let _ = t(a, TodoMsg::Create);
    assert_eq!(a.todo.phase, None);
    a.projects.meta.todos.iter().find(|t| t.text == words).expect("made").id
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rectangle {
    Rectangle::new(Point::new(x, y), Size::new(w, h))
}

#[test]
fn create_writes_the_todo_and_its_capture_cancel_and_an_empty_enter_leave_nothing() {
    let (mut a, _d) = app();
    picked(&mut a, rect(100.0, 60.0, 200.0, 120.0));
    // The popup's capture: the region cut out at scale 2.
    let crop = a.todo.crop.clone().unwrap();
    assert_eq!((crop.w, crop.h), (400, 240));
    assert_eq!(&crop.rgba[..2], &[100, 60], "its first pixel is the region's corner");
    let _ = t(&mut a, TodoMsg::Input("the kick is too loud".into()));
    let _ = t(&mut a, TodoMsg::Create);
    let todo = a.projects.meta.todos.last().unwrap().clone();
    assert_eq!(todo.text, "the kick is too loud");
    let r = todo.region.unwrap();
    assert_eq!((r.win_w, r.win_h), (960.0, 640.0));
    assert!((r.x - 100.0 / 960.0).abs() < 1e-6 && (r.w - 200.0 / 960.0).abs() < 1e-6);
    assert_eq!(todo.shot.as_deref(), Some(jottings::shot_path(todo.id).as_str()));
    assert!(todo.context.as_deref().is_some_and(|c| c.contains("canvas") || c.contains("piano roll")));
    // The file: a PNG of the region.
    let back = capture::read_png(&shots_dir(&a).join(format!("{}.png", todo.id))).unwrap();
    assert_eq!((back.w, back.h), (400, 240));
    assert_eq!(a.status.as_ref().map(|s| s.0.as_str()), Some("to-do added"));
    assert!(a.view.popup.is_none(), "no panel opens");
    // Kept in the project's file.
    a.projects.save(&mut a.studio).unwrap();
    let read = a.projects.store.as_ref().unwrap().read(&a.projects.meta.id).unwrap();
    assert_eq!(read.todos.last(), Some(&todo));
    // Esc: nothing made, nothing written.
    let n = a.projects.meta.todos.len();
    picked(&mut a, rect(10.0, 10.0, 50.0, 50.0));
    let _ = t(&mut a, TodoMsg::Input("never".into()));
    let _ = t(&mut a, TodoMsg::Cancel);
    // An empty enter cancels too.
    picked(&mut a, rect(10.0, 10.0, 50.0, 50.0));
    let _ = t(&mut a, TodoMsg::Input("   ".into()));
    let _ = t(&mut a, TodoMsg::Create);
    assert_eq!(a.todo.phase, None);
    assert!(a.todo.crop.is_none() && a.todo.window.is_none());
    assert_eq!(a.projects.meta.todos.len(), n);
    assert_eq!(files(&shots_dir(&a)), vec![format!("{}.png", todo.id)]);
}

#[test]
fn deleting_a_todo_or_emptying_it_removes_its_capture() {
    use super::super::project_panel::PanelMsg;
    let (mut a, _d) = app();
    let one = create(&mut a, "one", rect(0.0, 0.0, 40.0, 40.0));
    let two = create(&mut a, "two", rect(0.0, 0.0, 40.0, 40.0));
    assert_eq!(files(&shots_dir(&a)).len(), 2);
    panel(&mut a, PanelMsg::TodoDelete(one));
    assert_eq!(files(&shots_dir(&a)), vec![format!("{two}.png")]);
    panel(&mut a, PanelMsg::TodoEdit(two));
    panel(&mut a, PanelMsg::TodoEditInput(String::new()));
    panel(&mut a, PanelMsg::TodoEditDone);
    assert!(a.projects.meta.todos.is_empty());
    assert!(!shots_dir(&a).exists(), "the emptied folder goes too");
}

#[test]
fn a_new_version_takes_the_open_todos_captures_and_reopening_shows_them() {
    let (mut a, _d) = app();
    let open = create(&mut a, "open", rect(0.0, 0.0, 40.0, 40.0));
    let done = create(&mut a, "done", rect(0.0, 0.0, 40.0, 40.0));
    panel(&mut a, super::super::project_panel::PanelMsg::TodoToggle(done));
    a.projects.save(&mut a.studio).unwrap();
    let store = a.projects.store.clone().unwrap();
    let id = crate::model::project::new_id();
    let v = store.new_version(&a.projects.meta.id, &id, "night drive v2").unwrap();
    assert_eq!(v.todos.iter().map(|t| t.id).collect::<Vec<_>>(), vec![open]);
    assert_eq!(files(&store.dir(&id).join(jottings::SHOTS_DIR)), vec![format!("{open}.png")]);
    // The original keeps both.
    assert_eq!(files(&shots_dir(&a)).len(), 2);
    // Opened again (nothing read yet): the panel reads the capture, for its chip.
    a.open_project(&id);
    assert_eq!(a.projects.meta.id, id);
    a.todo.thumbs.clear();
    let _ = a.update(Message::Toggle(crate::state::Popup::Projects));
    let t0 = a.projects.meta.todos[0].clone();
    let thumb = a.todo_thumb(&t0).expect("read from the version's folder");
    assert_eq!((thumb.w, thumb.h), (80, 80));
}

#[test]
fn ripples_start_on_done_only_grander_for_the_last_capped_and_never_when_off() {
    use super::super::project_panel::PanelMsg;
    let (mut a, _d) = app();
    a.look.prefs.ripples = true;
    for w in ["a", "b", "c", "d", "e", "f"] {
        a.projects.edit_jottings(|m| {
            jottings::add_todo(&mut m.todos, w, 1);
        });
    }
    let ids: Vec<u64> = a.projects.meta.todos.iter().map(|t| t.id).collect();
    let toggle = |a: &mut Tangents, id: u64| {
        let _ = a.update(Message::Todo(TodoMsg::Spot(Point::new(40.0, 300.0))));
        panel(a, PanelMsg::TodoToggle(id));
    };
    toggle(&mut a, ids[0]);
    assert_eq!(a.todo.sets.len(), 1);
    assert_eq!(a.todo.sets[0].at, Point::new(40.0, 300.0), "from the checkbox");
    assert!(!a.todo.sets[0].grand);
    assert!(a.frame_reasons().contains(&"ripples"));
    // Undone: none; deleted: none.
    toggle(&mut a, ids[0]);
    panel(&mut a, PanelMsg::TodoDelete(ids[1]));
    assert_eq!(a.todo.sets.len(), 1);
    // At most four at once: the oldest goes.
    for id in &ids[2..5] {
        toggle(&mut a, *id);
    }
    toggle(&mut a, ids[0]);
    assert_eq!(a.todo.sets.len(), MAX_SETS);
    // The last open one: grander.
    toggle(&mut a, ids[5]);
    assert!(a.projects.meta.todos.iter().all(|t| t.done));
    assert!(a.todo.sets.last().unwrap().grand);
    // Off, as they are by default: no new ones come.
    a.look.prefs.ripples = false;
    a.todo.sets.clear();
    toggle(&mut a, ids[5]);
    toggle(&mut a, ids[5]);
    assert!(a.todo.sets.is_empty());
    assert!(!a.frame_reasons().contains(&"ripples"));
}

#[test]
fn a_todo_done_is_quiet_and_still_also_where_both_were_on_before() {
    // Prefs of before say nothing where both were on, and hold these where they were off.
    for kept in ["{}", r#"{"ripples_off":true,"chime_off":true}"#] {
        let (mut a, _d) = app();
        a.look.prefs = serde_json::from_str(kept).unwrap();
        a.projects.edit_jottings(|m| {
            jottings::add_todo(&mut m.todos, "a", 1);
        });
        let id = a.projects.meta.todos[0].id;
        panel(&mut a, super::super::project_panel::PanelMsg::TodoToggle(id));
        assert!(a.projects.meta.todos[0].done);
        assert!(a.todo.sets.is_empty() && a.todo.chimes.is_empty(), "{kept}");
    }
}

#[test]
fn ripples_end_after_their_last_ring_and_ask_for_no_more_frames() {
    let (mut a, _d) = app();
    a.look.prefs.ripples = true;
    a.projects.edit_jottings(|m| {
        jottings::add_todo(&mut m.todos, "a", 1);
    });
    let id = a.projects.meta.todos[0].id;
    let t0 = Instant::now() + Duration::from_secs(1);
    let _ = a.update(Message::Tick(t0));
    panel(&mut a, super::super::project_panel::PanelMsg::TodoToggle(id));
    assert!(a.todo.sets[0].grand, "the only open one: the grand set");
    let life = ripples::set_life(true);
    let at = |s: f32| t0 + Duration::from_secs_f32(s);
    let _ = a.update(Message::Tick(at(life - 0.2)));
    assert!(a.frame_reasons().contains(&"ripples"));
    assert!(!a.halo().sets.is_empty());
    let _ = a.update(Message::Tick(at(life + 0.2)));
    assert!(a.todo.sets.is_empty());
    assert!(a.halo().is_empty());
    assert!(!a.frame_reasons().contains(&"ripples"));
}

#[test]
fn show_closes_the_panel_and_outlines_the_region_scaled_to_the_window_for_a_moment() {
    let (mut a, _d) = app();
    let id = create(&mut a, "here", rect(96.0, 64.0, 192.0, 128.0));
    let _ = a.update(Message::Toggle(crate::state::Popup::Projects));
    // In a window twice as large: twice the rectangle.
    a.view.window_w = 1920.0;
    a.view.window_h = 1280.0;
    let t0 = Instant::now() + Duration::from_secs(1);
    let _ = a.update(Message::Tick(t0));
    let _ = t(&mut a, TodoMsg::Show(id));
    assert!(a.view.popup.is_none());
    let (r, _) = a.halo().flash.unwrap();
    assert!((r.x - 192.0).abs() < 0.01 && (r.width - 384.0).abs() < 0.01 && (r.height - 256.0).abs() < 0.01, "{r:?}");
    assert!(a.frame_reasons().contains(&"to-do outline"));
    let _ = a.update(Message::Tick(t0 + Duration::from_secs_f32(ripples::FLASH + 0.1)));
    assert!(a.todo.flash.is_none() && !a.frame_reasons().contains(&"to-do outline"));
}

#[test]
fn without_a_capture_picking_goes_on_after_a_while_and_the_todo_has_no_file() {
    let (mut a, _d) = app();
    let _ = t(&mut a, TodoMsg::Start);
    a.todo.phase = Some(Phase::Arming { frames: 2, since: Instant::now() - ARM_TIMEOUT * 2, asked: true });
    let _ = a.update(Message::Tick(Instant::now()));
    assert_eq!(a.todo.phase, Some(Phase::Picking));
    let _ = t(&mut a, TodoMsg::Pick(PickEvent::Area(rect(0.0, 0.0, 50.0, 50.0))));
    let _ = t(&mut a, TodoMsg::Input("no picture".into()));
    let _ = t(&mut a, TodoMsg::Create);
    let todo = a.projects.meta.todos.last().unwrap();
    assert!(todo.shot.is_none() && todo.region.is_some());
    assert!(!shots_dir(&a).exists());
}

// ---- through the window's widgets (offscreen) --------------------------------------------

fn look() -> Option<Look> {
    Look::new(Tangents::boot(None)).ok()
}

fn has(l: &mut Look, s: &str) -> bool {
    l.texts().iter().any(|t| t.contains(s))
}

#[test]
fn every_right_click_menu_ends_with_create_todo_and_an_empty_place_has_it_alone() {
    use super::super::context::{CtxMenu, MenuKind};
    let Some(mut l) = look() else { return };
    l.step("size=1440x900").unwrap();
    let close = |l: &mut Look| {
        l.app.ctx.menu = None;
        l.app.movement.menu = None;
        l.app.kits.menu = None;
        l.app.view.popup = None;
        l.settle(&[]);
    };
    let at = Point::new(500.0, 400.0);
    // The arrangement's menu, the playhead's, and the small one.
    for kind in [MenuKind::Arrange { shape: None, under: Default::default() }, MenuKind::Head { ticks: 0 }, MenuKind::Todo] {
        l.app.ctx.menu = Some(CtxMenu { at, kind: kind.clone() });
        l.settle(&[]);
        assert!(has(&mut l, "create to-do"), "{kind:?}");
        close(&mut l);
    }
    assert!(!has(&mut l, "create to-do"));
    // A control's menu (a fader's right click).
    let spot = crate::ui::knob::Spot { at, bounds: rect(480.0, 380.0, 30.0, 120.0) };
    let m = crate::app::bind::strip_volume(&l.app, crate::model::mix::Channel::Inst(0), crate::ui::knob::KnobInput::Context(spot));
    let _ = l.app.update(m);
    l.settle(&[]);
    assert!(l.app.movement.menu.is_some());
    assert!(has(&mut l, "record movement") && has(&mut l, "create to-do"));
    close(&mut l);
    // A drum hit's variation menu.
    l.app.kits.menu =
        Some(super::super::kits::HitMenu { track: l.app.studio.drums, row: 0, hits: vec![(0, 0)], at: Point::new(40.0, 20.0), current: 0 });
    l.settle(&[]);
    assert!(has(&mut l, "variation") && has(&mut l, "create to-do"));
    close(&mut l);
    // A song part's menu, a scratchpad chord's.
    l.step("msg=chords:menu").unwrap();
    assert!(has(&mut l, "rename") && has(&mut l, "create to-do"));
    close(&mut l);
    l.step("msg=chords:panel:pad=3:menu=0").unwrap();
    assert!(has(&mut l, "move right") && has(&mut l, "create to-do"));
    close(&mut l);
    // A right click nothing takes (the window's top edge): the small menu, alone.
    l.step("rclick=720,3").unwrap();
    assert_eq!(l.app.ctx.menu.as_ref().map(|m| m.kind.clone()), Some(MenuKind::Todo));
    assert!(has(&mut l, "create to-do"));
    // Chosen: the menu closes, the window is captured, then pick mode.
    let _ = l.app.update(Message::Todo(TodoMsg::Start));
    l.settle(&[]);
    assert!(l.app.ctx.menu.is_none());
    assert_eq!(l.app.todo.phase, Some(Phase::Picking));
}

#[test]
fn not_on_the_welcome_screen() {
    let Some(mut l) = look() else { return };
    l.step("msg=welcome").unwrap();
    assert!(!l.app.todo_offered());
    let _ = l.app.update(Message::Todo(TodoMsg::Start));
    let _ = l.app.update(Message::Todo(TodoMsg::Menu(Point::new(10.0, 10.0))));
    assert!(l.app.todo.phase.is_none() && l.app.ctx.menu.is_none());
}

#[test]
fn pick_mode_takes_every_input_keeps_the_transport_and_esc_cancels() {
    let Some(mut l) = look() else { return };
    l.step("size=1440x900").unwrap();
    l.step("msg=todo-start").unwrap();
    // The window was captured (the offscreen picture, at its scale), before the veil.
    assert_eq!(l.app.todo.phase, Some(Phase::Picking));
    let (img, scale) = l.app.todo.window.clone().expect("the window's pixels");
    assert_eq!((img.w, img.h, scale), (2880, 1800, 2.0));
    assert!(has(&mut l, HINT));
    l.rest_pointer(Point::new(700.0, 400.0));
    assert_eq!(l.interaction(), Some(mouse::Interaction::Crosshair));
    // A press anywhere (the play button, the rail, the inspector): nothing underneath hears it.
    for p in [Point::new(720.0, 30.0), Point::new(40.0, 300.0), Point::new(1300.0, 500.0)] {
        let ms = l.press_messages(p);
        assert!(ms.iter().all(|m| matches!(m, Message::Todo(_))), "{ms:?}");
    }
    // No shortcut acts (space would play).
    l.step("key=space").unwrap();
    assert!(!l.app.player.is_playing());
    l.step("key=escape").unwrap();
    assert_eq!(l.app.todo.phase, None);
    assert!(!has(&mut l, HINT));
    // A right click cancels too, and opens nothing.
    l.step("msg=todo-start").unwrap();
    l.step("rclick=300,300").unwrap();
    assert_eq!(l.app.todo.phase, None);
    assert!(l.app.ctx.menu.is_none());
}

#[test]
fn a_drag_picks_its_rectangle_a_click_the_element_under_it_and_enter_creates() {
    let Some(mut l) = look() else { return };
    l.step("size=960x640").unwrap();
    l.step("scale=1").unwrap();
    l.step("msg=todo-start").unwrap();
    l.step("drag=100,120,400,300").unwrap();
    assert_eq!(l.app.todo.phase, Some(Phase::Naming));
    assert_eq!(l.app.todo.region, Some((100.0, 120.0, 300.0, 180.0)));
    let crop = l.app.todo.crop.clone().unwrap();
    assert_eq!((crop.w, crop.h), (300, 180), "scale 1: a pixel a point");
    assert!(has(&mut l, "enter creates · esc cancels"));
    // The field has the keys: typing is no shortcut (s would switch the snap).
    let snap = l.app.view.snap;
    l.step("type=fix this").unwrap();
    assert_eq!(l.app.todo.text, "fix this");
    assert_eq!(l.app.view.snap, snap);
    l.step("key=enter").unwrap();
    assert_eq!(l.app.todo.phase, None);
    assert_eq!(l.app.projects.meta.todos.last().map(|t| t.text.as_str()), Some("fix this"));
    assert_eq!(l.app.status.as_ref().map(|s| s.0.as_str()), Some("to-do added"));
    // A click: the element there (the play button), not a box around the click.
    l.step("scale=2").unwrap();
    l.step("msg=todo-start").unwrap();
    let play = Point::new(480.0, crate::ui::theme::TOOLBAR_TOP + crate::ui::theme::TOOLBAR_H / 2.0);
    l.step(&format!("click={},{}", play.x, play.y)).unwrap();
    assert_eq!(l.app.todo.phase, Some(Phase::Naming));
    let r = l.app.todo.region.unwrap();
    assert!(r.0 <= play.x && play.x <= r.0 + r.2 && r.1 <= play.y && play.y <= r.1 + r.3, "{r:?}");
    assert_ne!(r, capture::click_box((play.x, play.y), (960.0, 640.0)), "an element was found");
    assert!(r.2 * r.3 < 0.6 * 960.0 * 640.0);
    let crop = l.app.todo.crop.clone().unwrap();
    assert_eq!((crop.w, crop.h), ((r.2 * 2.0).round() as u32, (r.3 * 2.0).round() as u32), "scale 2: two pixels a point");
    l.step("key=escape").unwrap();
    assert_eq!(l.app.todo.phase, None);
}

#[test]
fn the_crop_is_the_windows_own_pixels_at_scale_one_and_two() {
    let Some(mut l) = look() else { return };
    l.step("size=960x640").unwrap();
    for s in [1u32, 2] {
        l.step(&format!("scale={s}")).unwrap();
        l.step("msg=todo-start").unwrap();
        let (whole, _) = l.app.todo.window.clone().unwrap();
        l.step("drag=200,100,300,150").unwrap();
        let crop = l.app.todo.crop.clone().unwrap();
        assert_eq!((crop.w, crop.h), (100 * s, 50 * s));
        // The crop's first row is the window's row 100 (points), from x 200.
        let row = ((100 * s * whole.w + 200 * s) * 4) as usize;
        assert_eq!(&crop.rgba[..(crop.w * 4) as usize], &whole.rgba[row..row + (crop.w * 4) as usize]);
        l.step("key=escape").unwrap();
    }
}

#[test]
fn a_todo_done_plays_a_soft_run_up_the_key_on_the_preview_voice_and_lets_every_note_go() {
    use super::super::chime::{self, MAX_RUNS};
    use super::super::project_panel::PanelMsg;
    let (mut a, _d) = app();
    (a.look.prefs.ripples, a.look.prefs.chime) = (true, true);
    for w in ["a", "b", "c"] {
        a.projects.edit_jottings(|m| {
            jottings::add_todo(&mut m.todos, w, 1);
        });
    }
    let ids: Vec<u64> = a.projects.meta.todos.iter().map(|t| t.id).collect();
    let sounding = |a: &Tangents| a.audition.held().pitches(|_, _| true);
    let (root, mode) = a.studio.key();
    let run: Vec<u8> = chime::run(root, &mode, false).iter().map(|n| n.pitch).collect();
    let rev = a.studio.engine.revision;
    let t0 = Instant::now() + Duration::from_secs(1);
    let _ = a.update(Message::Tick(t0));
    // Done: the run starts on the scale preview's instrument and channel.
    panel(&mut a, PanelMsg::TodoToggle(ids[0]));
    assert_eq!(a.todo.chimes.len(), 1);
    assert!(a.frame_reasons().contains(&"completion sound"));
    assert_eq!(sounding(&a), vec![run[0]], "its first note at once");
    let ch = a.studio.audition_channel(a.preview_track().unwrap());
    assert!(a.audition.held().pitches(|_, c| c + 1 == ch || c == ch).contains(&run[0]));
    // Halfway: the lower notes are struck, in order, softly.
    let _ = a.update(Message::Tick(t0 + Duration::from_secs_f32(chime::SPAN * 0.5)));
    let heard = a.audition.held().struck(Instant::now(), Duration::from_secs(5), |_, _| true);
    assert!(heard.len() > 2 && heard.len() < run.len(), "{heard:?}");
    assert!(heard.iter().all(|h| h.1 <= chime::VEL_LOW), "soft: {heard:?}");
    // All played: the run is done, its frames stop; each note ends by its own length.
    let _ = a.update(Message::Tick(t0 + Duration::from_secs_f32(chime::SPAN + 0.05)));
    assert!(a.todo.chimes.is_empty() && !a.frame_reasons().contains(&"completion sound"));
    let mut all = sounding(&a);
    all.sort_unstable();
    assert!(all.iter().all(|p| run.contains(p)) && all.contains(run.last().unwrap()), "{all:?}");
    a.audition.tick(Instant::now() + Duration::from_secs(5));
    assert!(sounding(&a).is_empty() && !a.audition.busy(), "every note let go");
    // Nothing else moved: the transport, the document.
    assert!(!a.player.is_playing());
    assert_eq!(a.studio.engine.revision, rev);
    // Undone, deleted: silent.
    panel(&mut a, PanelMsg::TodoToggle(ids[0]));
    panel(&mut a, PanelMsg::TodoDelete(ids[1]));
    assert!(a.todo.chimes.is_empty() && sounding(&a).is_empty());
    // Quick completions: at most two runs, the oldest ending with its notes.
    for _ in 0..3 {
        panel(&mut a, PanelMsg::TodoToggle(ids[0]));
        panel(&mut a, PanelMsg::TodoToggle(ids[0]));
    }
    assert_eq!(a.todo.chimes.len(), MAX_RUNS);
    // The last open one done: the grand run, ending on the tonic an octave up.
    panel(&mut a, PanelMsg::TodoToggle(ids[0]));
    panel(&mut a, PanelMsg::TodoToggle(ids[2]));
    let grand = &a.todo.chimes.last().unwrap().notes;
    assert_eq!(grand.len(), chime::run(root, &mode, true).len());
    assert_eq!(grand[grand.len() - 3].pitch, chime::tonic(root) + 12);
    // Another project mid-run: every run ends, nothing sounds on.
    let _ = a.update(Message::NewProject);
    assert!(a.todo.chimes.is_empty());
    assert!(sounding(&a).is_empty(), "{:?}", sounding(&a));
    // The sound alone off: silent, the ripples still come.
    a.projects.edit_jottings(|m| {
        jottings::add_todo(&mut m.todos, "x", 1);
        jottings::add_todo(&mut m.todos, "y", 1);
    });
    let x = a.projects.meta.todos[0].id;
    a.look.prefs.chime = false;
    a.todo.sets.clear();
    panel(&mut a, PanelMsg::TodoToggle(x));
    assert!(a.todo.chimes.is_empty() && sounding(&a).is_empty());
    assert_eq!(a.todo.sets.len(), 1);
}
