use super::*;

#[test]
fn a_script_reads_its_picture_scene_folder_and_steps() {
    let args: Vec<String> = ["out.png", "populated", "--data-dir", "/tmp/x", "size=800x600", "click=10,20"].iter().map(|s| s.to_string()).collect();
    let s = parse(&args).unwrap();
    assert_eq!(s.out, PathBuf::from("out.png"));
    assert_eq!(s.scene, crate::shot::Scene::Populated);
    assert_eq!(s.data, Some(PathBuf::from("/tmp/x")));
    assert_eq!(s.steps, ["size=800x600", "click=10,20"]);
    let s = parse(&["o.png".to_string(), "msg=perf".to_string()]).unwrap();
    assert_eq!((s.scene, s.steps.len()), (crate::shot::Scene::Plain, 1));
    assert!(parse(&["o.png".to_string(), "nonsense".to_string()]).is_err());
}

#[test]
fn keys_read_as_the_window_would_send_them() {
    let (down, _) = keys::events("cmd+z").unwrap();
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { modifiers, physical_key, .. }) = down else { panic!("a press") };
    assert!(modifiers.logo());
    assert_eq!(physical_key, iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyZ));
    assert!(keys::events("hyper+q").is_err());
}

#[test]
fn the_window_moves_from_the_welcome_screen_and_the_toolbar_band() {
    let drags = |look: &mut Look, x: f32, y: f32| look.press_messages(Point::new(x, y)).iter().any(|m| matches!(m, Message::DragWindow));
    // No GPU here: nothing to check.
    let Ok(mut look) = Look::new(Tangents::boot_welcome(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    look.settle(&[]);
    assert!(drags(&mut look, 720.0, 12.0), "the wordmark's band");
    assert!(drags(&mut look, 1400.0, 500.0), "the empty background");
    assert!(drags(&mut look, 200.0, 870.0), "under the tiles");
    // The editor: its toolbar band, between its controls.
    let Ok(mut look) = Look::new(Tangents::boot(None)) else { return };
    look.settle(&[]);
    assert!(drags(&mut look, 600.0, 12.0), "over the toolbar");
    assert!(!drags(&mut look, 720.0, 500.0), "not from the editors");
    // A dialog over it all (its scrim covers the toolbar): the window's top still moves it.
    assert!(crate::app::look_step(&mut look.app, "bring:versions"));
    look.settle(&[]);
    assert!(look.app.bring.dialog.is_some(), "the dialog is open");
    assert!(drags(&mut look, 720.0, 12.0), "over a dialog's scrim");
    assert!(!drags(&mut look, 720.0, 450.0), "not from the dialog");
}

/// The welcome wordmark's handles take their drags (the window does not move), the band
/// around them still moves the window, and a drag bends the word.
#[test]
fn the_wordmarks_handles_take_their_drags_and_the_band_still_moves_the_window() {
    let Ok(mut look) = Look::new(Tangents::boot_welcome(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    look.step("size=1440x900").unwrap();
    // A press and its release (a handle pressed lets go before the next).
    let drags = |look: &mut Look, x: f32, y: f32| {
        let moved = look.press_messages(Point::new(x, y)).iter().any(|m| matches!(m, Message::DragWindow));
        look.settle(&[iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))]);
        moved
    };
    // Where the g's loop ends and the crossbar's hook start, as drawn at this size (found within
    // a few points, should the layout shift a little).
    let handle_near = |look: &mut Look, x: f32, y: f32| {
        (-6..=6).flat_map(|i| (-6..=6).map(move |j| (x + i as f32, y + j as f32))).find(|(x, y)| !drags(look, *x, *y))
    };
    let g = handle_near(&mut look, 663.0, 252.0).expect("the g's handle takes the press");
    assert!(handle_near(&mut look, 400.0, 98.0).is_some(), "the hook's handle too");
    assert!(drags(&mut look, 720.0, 12.0), "the band's top moves the window");
    assert!(drags(&mut look, 1200.0, 200.0), "beside the word too");
    assert!(drags(&mut look, 760.0, 190.0), "so does the line itself, off its handles");
    // A drag bends it (and the welcome screen goes on working).
    look.app.gallery.mark.bend = crate::ui::wordmark::Bend::default();
    look.step(&format!("drag={},{},{},{}", g.0, g.1, g.0 + 30.0, g.1 + 20.0)).unwrap();
    assert_ne!(look.app.gallery.mark.bend, crate::ui::wordmark::Bend::default(), "bent");
    assert!(look.app.gallery.welcome.is_some());
}

/// The welcome screen has the toolbar's fullscreen and settings buttons, where the editor has
/// them; both act there, and settings close back to the welcome screen.
#[test]
fn every_screen_has_the_corner_where_the_toolbar_has_it() {
    use crate::model::theme::Mode;
    use crate::state::Popup;
    let Ok(mut welcome) = Look::new(Tangents::boot_welcome(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    let Ok(mut editor) = Look::new(Tangents::boot(None)) else { return };
    let Ok(mut room) = Look::new(Tangents::boot_welcome(None)) else { return };
    room.step("msg=piano-room").unwrap();
    for look in [&mut welcome, &mut editor, &mut room] {
        look.step("size=1440x900").unwrap();
    }
    // A click (a button acts on its release): whether it opened settings, toggled fullscreen,
    // switched light and dark, and did not move the window; then put back as it was.
    let at = |look: &mut Look, x: f32, y: f32| {
        let pressed = look.press_messages(Point::new(x, y));
        assert!(!pressed.iter().any(|m| matches!(m, Message::DragWindow)), "the window stays");
        let full = look.app.is_fullscreen();
        let mode = look.app.look_mode();
        look.settle(&[iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))]);
        let r = (look.app.view.popup == Some(Popup::Settings), look.app.is_fullscreen() != full, look.app.look_mode() != mode);
        look.app.view.popup = None;
        if r.1 {
            let _ = look.app.update(Message::Fullscreen);
        }
        if r.2 {
            let _ = look.app.update(Message::Look(crate::app::look_feel::LookMsg::Mode(mode)));
        }
        look.settle(&[]);
        r
    };
    // Light/dark, fullscreen and the gear at the same spots in all three, in either mode; in
    // the room they make way for its way-back dot at the right end (see `app::lead`).
    let slot = crate::app::lead::ROOM_DOT_SLOT;
    for (look, dx) in [(&mut welcome, 0.0), (&mut editor, 0.0), (&mut room, slot)] {
        for mode in [Mode::Dark, Mode::Light] {
            let _ = look.app.update(Message::Look(crate::app::look_feel::LookMsg::Mode(mode)));
            look.settle(&[]);
            assert_eq!(at(look, 1401.0 - dx, 46.0), (true, false, false), "settings");
            assert_eq!(at(look, 1367.0 - dx, 46.0), (false, true, false), "fullscreen");
            assert_eq!(at(look, 1333.0 - dx, 46.0), (false, false, true), "light/dark");
        }
        let _ = look.app.update(Message::Look(crate::app::look_feel::LookMsg::Mode(Mode::Dark)));
    }
    assert!(room.app.room.open, "still in the room");
    // The room's dot, right of the gear: back to the welcome screen.
    room.draw();
    let dot = room.app.dots.room.get().expect("the room's dot drawn");
    assert!(dot.x > 1401.0 && (dot.y - 46.0).abs() < 12.0, "right of the corner's buttons: {dot:?}");
    room.step(&format!("click={},{}", dot.x, dot.y)).unwrap();
    assert!(!room.app.room.open, "the dot leaves the room");
    room.step("msg=piano-room").unwrap();
    assert!(room.app.room.open);
    // In the room: the settings open over it, esc closes them and stays.
    let _ = room.app.update(Message::Toggle(Popup::Settings));
    room.settle(&[]);
    assert_eq!(at(&mut room, 1401.0 - slot, 46.0), (false, false, false), "the lit gear closes them");
    let _ = room.app.update(Message::Toggle(Popup::Settings));
    room.step("key=escape").unwrap();
    assert!(room.app.view.popup.is_none() && room.app.room.open, "back to the room");
    // From the welcome screen: settings open over it, esc closes them back to it.
    let a = &mut welcome.app;
    assert!(a.gallery.welcome.is_some());
    let _ = a.update(Message::Toggle(Popup::Settings));
    assert_eq!(a.view.popup, Some(Popup::Settings));
    welcome.settle(&[]);
    welcome.step("key=escape").unwrap();
    assert!(welcome.app.view.popup.is_none() && welcome.app.gallery.welcome.is_some(), "back to the welcome screen");
    // Fullscreen toggles.
    let _ = welcome.app.update(Message::Fullscreen);
    assert!(welcome.app.is_fullscreen());
    let _ = welcome.app.update(Message::Fullscreen);
    assert!(!welcome.app.is_fullscreen());
}
