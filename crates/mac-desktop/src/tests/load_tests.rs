use crate::*;

/// Loading a saved configuration while a Mac runs (F12's Load, the
/// Quickstart picker, a double-click, Load From...) only shows it: the
/// running machine, its configuration and its file stay as they were.
#[test]
fn loading_a_configuration_leaves_the_running_mac_alone() {
    let preset = ppc_g4::presets::preset("g4-sawtooth-500-max").unwrap();
    let g4 = crate::g4::G4Machine::new(&vec![0; ppc_g4::ROM_SIZE], preset).unwrap();
    let profile = config::model_profile(config::model_info("g4sawtooth").unwrap());
    let running = std::env::temp_dir().join(format!("running-{}.toml", std::process::id()));
    let mut app = App::new(
        Mac::G4(Box::new(g4)),
        Media::default(),
        profile.clone(),
        Some(running.clone()),
        false,
        "software".into(),
        None,
    );
    let mut other = config::model_profile(config::model_info("iici").unwrap());
    other.name = "Another Mac".into();
    let file = std::env::temp_dir().join(format!("other-{}.toml", std::process::id()));
    config::save(&file, &other).unwrap();

    app.show_profile_file(&file);
    assert!(matches!(app.mac, Mac::G4(_)), "the machine was not rebuilt");
    assert_eq!(app.profile, profile);
    assert_eq!(app.profile_path.as_ref(), Some(&running));
    assert!(app.loaded.is_none());
    assert_eq!(app.shown_path.as_ref(), Some(&file));
    assert!(app
        .toast
        .as_ref()
        .is_some_and(|t| t.0.contains("unchanged")));
    // The running configuration's own file is not a "shown" one.
    config::save(&running, &profile).unwrap();
    app.show_profile_file(&running);
    assert!(app.shown_path.is_none());
    assert_eq!(app.profile, profile);
    let _ = std::fs::remove_file(&running);
    let _ = std::fs::remove_file(&file);
    // No window: dialogs have no parent.
    assert!(app.dialog_parent().is_none());
}
