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
