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
