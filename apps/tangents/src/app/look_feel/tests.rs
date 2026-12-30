use super::*;
use crate::app::roll::tests_support::app;
use crate::look::Look;
use crate::model::project::Store;
use crate::state::Popup;
use crate::ui::color_picker::PickerInput;

fn look(m: LookMsg) -> Message {
    Message::Look(m)
}

#[test]
fn the_look_is_kept_per_mode_in_the_prefs_with_its_resets() {
    let root = crate::tempdir::TempDir::new("tangents-look-prefs");
    let boot = || {
        let (studio, projects, _) = super::super::projects::Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        a.dialogs = false;
        a
    };
    let mut a = boot();
    assert_eq!(a.palette, Palette::DARK);
    // Dark: an accent from the swatches; then a drag in the background's field, kept on release.
    let cyan = theme_rules::swatches(Mode::Dark, Role::Accent)[1];
    let _ = a.update(look(LookMsg::Swatch(Role::Accent, cyan)));
    let _ = a.update(look(LookMsg::Open(Role::Background)));
    let _ = a.update(look(LookMsg::Pick(Role::Background, PickerInput::Hue(250.0))));
    let _ = a.update(look(LookMsg::Pick(Role::Background, PickerInput::Field(0.5, 0.12))));
    let bg = a.palette.background;
    assert_ne!(bg, Palette::DARK.background, "live while dragging");
    assert!(Store::new(root.to_path_buf()).prefs().theme.dark.background.is_none(), "not kept before the release");
    let _ = a.update(look(LookMsg::Pick(Role::Background, PickerInput::Release)));
    // Light: its own colours.
    let _ = a.update(look(LookMsg::Mode(Mode::Light)));
    assert_eq!(a.palette.mode, Mode::Light);
    let panel = theme_rules::swatches(Mode::Light, Role::Panel)[1];
    let _ = a.update(look(LookMsg::Swatch(Role::Panel, panel)));
    let kept = Store::new(root.to_path_buf()).prefs().theme;
    assert_eq!(kept.mode, Mode::Light);
    assert_eq!(kept.dark.accent.as_deref(), Some(crate::ui::palette::hex(cyan).as_str()));
    assert_eq!(kept.dark.background.as_deref(), Some(crate::ui::palette::hex(bg).as_str()));
    assert_eq!(kept.light.panel.as_deref(), Some(crate::ui::palette::hex(panel).as_str()));
    assert!(kept.light.background.is_none() && kept.light.accent.is_none());
    // Another start: the same look.
    let b = boot();
    assert_eq!(b.palette, a.palette);
    assert_eq!(b.palette.panel, panel);
    // Resets: one colour, then all of the mode shown; the other mode keeps its own.
    let _ = a.update(look(LookMsg::Reset(Role::Panel)));
    assert_eq!(a.palette, Palette::LIGHT);
    let _ = a.update(look(LookMsg::Mode(Mode::Dark)));
    assert_eq!(a.palette.accent, cyan);
    let _ = a.update(look(LookMsg::ResetAll));
    assert_eq!(a.palette, Palette::DARK);
    let kept = Store::new(root.to_path_buf()).prefs().theme;
    assert!(kept.dark.is_default() && kept.light.is_default());
    assert_eq!(kept, ThemePrefs::default(), "the defaults leave nothing in the file");
    // A swatch equal to the default stores nothing either.
    let _ = a.update(look(LookMsg::Swatch(Role::Accent, Palette::DARK.accent)));
    assert!(a.look.prefs.dark.accent.is_none());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn switching_the_mode_redraws_every_cached_picture() {
    let mut a = app();
    let g = theme::generation();
    let _ = a.update(look(LookMsg::Mode(Mode::Light)));
    assert!(theme::generation() > g, "canvas caches key on the generation");
    assert_eq!(theme::current().mode, Mode::Light);
    assert!(theme::luminance(theme::text()) < 0.05);
    let g = theme::generation();
    let _ = a.update(look(LookMsg::Mode(Mode::Light)));
    assert_eq!(theme::generation(), g, "no change, no redraw");
    let _ = a.update(look(LookMsg::Mode(Mode::Dark)));
    assert!(theme::generation() > g);
    assert_eq!(theme::current(), Palette::DARK);
}

#[test]
fn a_forbidden_swatch_does_nothing() {
    let mut a = app();
    let _ = a.update(look(LookMsg::Mode(Mode::Light)));
    let _ = a.update(look(LookMsg::Swatch(Role::Background, iced::Color::BLACK)));
    assert_eq!(a.palette, Palette::LIGHT);
    let _ = a.update(look(LookMsg::Mode(Mode::Dark)));
}

#[test]
fn the_settings_tab_is_remembered_for_the_run() {
    let mut a = app();
    assert_eq!(a.look.tab, SettingsTab::AudioMidi);
    let _ = a.update(Message::Toggle(Popup::Settings));
    let _ = a.update(look(LookMsg::Tab(SettingsTab::LookFeel)));
    let _ = a.update(Message::Toggle(Popup::Settings));
    assert!(a.view.popup.is_none());
    let _ = a.update(Message::Toggle(Popup::Settings));
    assert_eq!(a.look.tab, SettingsTab::LookFeel, "opened again where it was");
}

#[test]
fn the_settings_show_three_tabs_no_instruments_and_the_code_only_while_the_remote_is_on() {
    let Ok(mut l) = Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    let _ = l.app.update(Message::Toggle(Popup::Settings));
    l.settle(&[]);
    let texts = l.texts();
    for t in ["AUDIO & MIDI", "LOOK & FEEL", "HELP & CREDITS", "audio", "midi inputs", "gamepads", "phone / browser remote"] {
        assert!(texts.iter().any(|x| x == t), "{t} in {texts:?}");
    }
    let has = |texts: &[String], s: &str| texts.iter().any(|x| x.contains(s));
    let gone = |texts: &[String]| !texts.iter().any(|x| x == "instruments") && !has(texts, "synth instrument") && !has(texts, "plugin instruments");
    assert!(gone(&texts), "{texts:?}");
    assert!(!has(&texts, "scan on the same network"), "off at the start: no code");
    assert!(l.app.phone.qr.is_none());
    // On (loopback only, in tests): the code and its words.
    l.app.phone_start(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
    l.settle(&[]);
    assert!(l.app.phone.qr.is_some());
    assert!(has(&l.texts(), "scan on the same network"));
    let _ = l.app.update(Message::Phone(super::super::phone::PhoneMsg::Toggle));
    l.settle(&[]);
    assert!(l.app.phone.qr.is_none() && !has(&l.texts(), "scan on the same network"), "off again: gone");
    // The other tabs.
    let _ = l.app.update(look(LookMsg::Tab(SettingsTab::LookFeel)));
    l.settle(&[]);
    let texts = l.texts();
    for t in ["dark", "light", "main background", "panel background", "secondary background", "accent"] {
        assert!(texts.iter().any(|x| x == t), "{t} in {texts:?}");
    }
    let _ = l.app.update(look(LookMsg::Tab(SettingsTab::HelpCredits)));
    l.settle(&[]);
    let texts = l.texts();
    assert!(has(&texts, "keys") && has(&texts, "version") && texts.iter().any(|x| x == "credits"), "{texts:?}");
    assert!(gone(&texts));
    // Its "credits" button opens the credits (see `credits`): the names in order, then the
    // bundled material, the settings gone.
    let _ = l.app.update(Message::Credits(super::super::credits::CreditsMsg::Open));
    l.settle(&[]);
    let texts = l.texts();
    let at = |s: &str| texts.iter().position(|x| x == s).unwrap_or_else(|| panic!("{s} in {texts:?}"));
    let order = [
        at("created and/or directed by andré cezanne"),
        at("engineered by claude fable 5.2 and opus 5.5"),
        at("source code available on github"),
        at("based on soundcraft"),
        at("in the lineage of cakewalk 2.0, sonic foundry acid,"),
        at("gnu general public license, version 3 or later"),
        at("bundled material"),
        at("midi guide device data"),
    ];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    assert!(!texts.iter().any(|x| x == "HELP & CREDITS"), "the settings made way");
}

#[test]
fn the_note_colours_are_kept_in_the_prefs_and_redraw_the_canvas() {
    use crate::model::note_colour::{ColourBy, NoteLook, System};
    let root = crate::tempdir::TempDir::new("tangents-note-colours");
    let boot = || {
        let (studio, projects, _) = super::super::projects::Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        a.dialogs = false;
        a
    };
    let mut a = boot();
    assert_eq!(a.look.prefs.note_colours, NoteLook::default());
    assert!(a.look.prefs.note_colours.by_note(), "note colours by default");
    let g = theme::generation();
    let _ = a.update(look(LookMsg::System(System::Scriabin)));
    assert!(theme::generation() > g, "cached drawings redraw");
    // The depth: live while dragged, kept on release.
    let _ = a.update(look(LookMsg::Depth(0.42)));
    assert_eq!(crate::ui::note_colour::look().depth, 42);
    assert_eq!(Store::new(root.to_path_buf()).prefs().theme.note_colours.depth, 100, "not kept before the release");
    let _ = a.update(look(LookMsg::DepthDone));
    // The tool palette's switch (and the key n): one switch for the canvas and the arrangement.
    let _ = a.update(Message::ToggleNoteColours);
    let kept = Store::new(root.to_path_buf()).prefs().theme.note_colours;
    assert_eq!(kept, NoteLook { system: System::Scriabin, depth: 42, by: ColourBy::Track });
    let _ = a.update(Message::ToggleNoteColours);
    assert!(a.look.prefs.note_colours.by_note());
    // Another start: the same.
    let b = boot();
    assert_eq!(b.look.prefs.note_colours, NoteLook { system: System::Scriabin, depth: 42, by: ColourBy::Note });
    assert_eq!(crate::ui::note_colour::look(), b.look.prefs.note_colours);
}

#[test]
fn the_transitions_speed_and_easing_are_kept_on_release_and_reset() {
    let root = crate::tempdir::TempDir::new("tangents-transitions-prefs");
    let boot = || {
        let (studio, projects, _) = super::super::projects::Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        a.dialogs = false;
        a
    };
    let mut a = boot();
    assert_eq!(a.look.prefs.transitions, Transitions::default());
    let _ = a.update(look(LookMsg::TransitionSpeed(150.0)));
    let _ = a.update(look(LookMsg::TransitionEasing(80.0)));
    assert_eq!(a.look.prefs.transitions, Transitions { speed: 150, easing: 80 }, "live while dragging");
    assert!(Store::new(root.to_path_buf()).prefs().theme.transitions.is_default(), "not kept before the release");
    let _ = a.update(look(LookMsg::TransitionsDone));
    assert_eq!(Store::new(root.to_path_buf()).prefs().theme.transitions, Transitions { speed: 150, easing: 80 });
    // Out of range: kept in it.
    let _ = a.update(look(LookMsg::TransitionSpeed(1000.0)));
    assert_eq!(a.look.prefs.transitions.speed, Transitions::SPEED_MAX);
    // A new run reads them back, and its slides go at that pace.
    let b = boot();
    assert_eq!(b.look.prefs.transitions, Transitions { speed: 150, easing: 80 });
    let s = b.slide_for(crate::app::slide::Toward::Main, std::time::Instant::now());
    assert_eq!(s.pace, b.look.prefs.transitions);
    // The reset: the designed pace, nothing in the prefs.
    let _ = a.update(look(LookMsg::TransitionsReset));
    assert!(Store::new(root.to_path_buf()).prefs().theme.transitions.is_default());
}

#[test]
fn the_playhead_opacity_is_kept_and_runs_from_nothing_to_solid() {
    use crate::ui::timeline::{head_line, head_mark};
    let root = crate::tempdir::TempDir::new("tangents-playhead-opacity");
    let store = || Store::new(root.to_path_buf());
    let mut a = Tangents::boot(Some(store()));
    let all = || [head_line(true).a, head_line(false).a, head_mark().a];
    let default = all();
    assert!(default[0] < default[1] && default[1] < default[2], "fainter playing than parked: {default:?}");
    let _ = a.update(look(LookMsg::Playhead(0.6)));
    assert!(all().iter().zip(default).all(|(now, was)| *now > was && *now < 1.0), "{:?}", all());
    assert_eq!(store().prefs().theme.playhead_opacity, None, "not kept while dragged");
    let _ = a.update(look(LookMsg::PlayheadDone));
    assert_eq!(store().prefs().theme.playhead_opacity, Some(60));
    let _ = a.update(look(LookMsg::Playhead(1.0)));
    assert_eq!(all(), [1.0; 3]);
    let _ = a.update(look(LookMsg::Playhead(0.0)));
    assert_eq!(all(), [0.0; 3]);
    // The next start draws with what was kept.
    let _ = Tangents::boot(Some(store()));
    assert!(all().iter().all(|v| *v > 0.0 && *v < 1.0), "{:?}", all());
}

#[test]
fn the_ghost_note_opacity_is_kept_and_zero_hides_the_ghosts() {
    let root = crate::tempdir::TempDir::new("tangents-ghost-opacity");
    let boot = || Tangents::boot(Some(Store::new(root.to_path_buf())));
    let mut a = boot();
    assert_eq!(a.look.prefs.ghost_opacity, None, "unset: the default");
    assert!((a.look.prefs.ghost() - f32::from(crate::model::theme::GHOST_DEFAULT) / 100.0).abs() < 1e-6);
    let _ = a.update(look(LookMsg::Ghost(0.3)));
    assert_eq!(Store::new(root.to_path_buf()).prefs().theme.ghost_opacity, None, "not kept while dragged");
    let _ = a.update(look(LookMsg::GhostDone));
    assert_eq!(Store::new(root.to_path_buf()).prefs().theme.ghost_opacity, Some(30));
    drop(a);
    let mut a = boot();
    assert_eq!(a.look.prefs.ghost_opacity, Some(30), "the next start has it");
    let _ = a.update(look(LookMsg::Ghost(0.0)));
    assert_eq!(a.look.prefs.ghost(), 0.0);
    // In the window: a held line's ghost note shows at the default and not at 0.
    a.look.prefs.ghost_opacity = None;
    let Ok(mut l) = Look::new(a) else {
        eprintln!("no GPU: skipped");
        return;
    };
    for step in ["size=1440x900", "msg=editor:canvas", "msg=tool:line", "drag=500,450,900,450", "key=escape", "msg=tool:curve"] {
        l.step(step).unwrap();
    }
    assert_eq!(l.app.canvas.shapes.len(), 1, "a line drawn");
    l.settle(&[]);
    let shown = l.pixels();
    let _ = l.app.update(look(LookMsg::Ghost(0.0)));
    l.settle(&[]);
    let hidden = l.pixels();
    assert_ne!(shown.2, hidden.2, "the ghosts were drawn, and at 0 they are not");
    let _ = l.app.update(look(LookMsg::Ghost(0.9)));
    l.settle(&[]);
    assert_ne!(l.pixels().2, hidden.2);
}

#[test]
fn the_backgrounds_gradient_is_kept_per_mode_and_its_colour_answers_only_with_it() {
    let root = crate::tempdir::TempDir::new("tangents-look-gradient");
    let boot = || {
        let (studio, projects, _) = super::super::projects::Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        a.dialogs = false;
        a
    };
    let mut a = boot();
    assert_eq!(a.palette.gradient, Gradient::Plain, "plain at first");
    let _ = a.update(look(LookMsg::Open(Role::Background2)));
    assert_eq!(a.look.open, None, "no second colour while plain");
    let _ = a.update(look(LookMsg::Gradient(Gradient::Circular)));
    // Unset, the second colour follows the first.
    let shade = theme::second_background();
    let _ = a.update(look(LookMsg::Swatch(Role::Background, theme_rules::swatches(Mode::Dark, Role::Background)[4])));
    assert_ne!(theme::second_background(), shade);
    let _ = a.update(look(LookMsg::Open(Role::Background2)));
    assert_eq!(a.look.open, Some(Role::Background2));
    let blue = theme_rules::swatches(Mode::Dark, Role::Background2)[1];
    let _ = a.update(look(LookMsg::Swatch(Role::Background2, blue)));
    let b = boot();
    assert_eq!((b.palette.gradient, theme::second_background()), (Gradient::Circular, blue), "another start: the same");
    let _ = a.update(look(LookMsg::Mode(Mode::Light)));
    assert_eq!(a.palette.gradient, Gradient::Plain, "the other mode has its own");
    let _ = a.update(look(LookMsg::Mode(Mode::Dark)));
    let _ = a.update(look(LookMsg::Open(Role::Background2)));
    let _ = a.update(look(LookMsg::Gradient(Gradient::Plain)));
    assert_eq!(a.look.open, None, "plain: its picker shuts");
    let _ = a.update(look(LookMsg::ResetAll));
    assert_eq!(a.palette, Palette::DARK);
}
