use crate::*;

/// A running G4 (an empty ROM: it is never started here) in an `App`.
fn g4_app() -> App {
    let preset = ppc_g4::presets::preset("g4-sawtooth-500-max").unwrap();
    let g4 = crate::g4::G4Machine::new(&vec![0; ppc_g4::ROM_SIZE], preset).unwrap();
    let profile = config::model_profile(config::model_info("g4sawtooth").unwrap());
    App::new(
        Mac::G4(Box::new(g4)),
        Media::default(),
        profile,
        None,
        false,
        "software".into(),
        None,
    )
}

/// Changes that need a cold reboot (memory, a hard disk, the model)
/// wait in the loaded configuration, marked by section; the running
/// machine and its configuration are untouched and nothing is asked
/// (a question would block this test). The application's own settings
/// are taken at once.
#[test]
fn the_windows_carry_the_applications_name_and_icon() {
    let a = g4_app();
    assert!(
        a.title().starts_with("Anubus — Power Macintosh G4 — "),
        "{}",
        a.title()
    );
    assert!(mac_ui::window::icon(ICON).is_some(), "128x128 RGBA");
    assert_eq!(ICON.len(), 128 * 128 * 4);
}

#[test]
fn cold_changes_wait_and_live_ones_are_taken() {
    let mut a = g4_app();
    let running = a.profile.clone();
    assert_eq!(a.cold_sections(), builder::ColdSections::default());

    a.change(|p| p.ram_kb *= 2);
    assert_eq!(a.profile, running, "the running configuration is untouched");
    assert!(matches!(a.mac, Mac::G4(_)), "no new machine");
    assert_eq!(
        a.loaded.as_ref().map(|l| l.ram_kb),
        Some(running.ram_kb * 2)
    );
    let c = a.cold_sections();
    assert!(c.cpu && !c.drives && c.any(), "{c:?}");
    assert!(a.title().contains("cold reboot"), "{}", a.title());

    a.change(|p| p.set_scsi_disk(1, Some("disks/data.hda".into())));
    let c = a.cold_sections();
    assert!(c.cpu && c.drives, "{c:?}");
    assert_eq!(a.profile, running);

    // A live setting alongside: taken by the running Mac, and kept in
    // the loaded configuration with the cold ones.
    a.change(|p| p.mouse_sensitivity = 2.0);
    assert_eq!(a.profile.mouse_sensitivity, 2.0);
    assert_eq!(a.loaded.as_ref().map(|l| l.mouse_sensitivity), Some(2.0));
    assert!(a.cold_sections().cpu);

    // Undoing the cold changes leaves nothing waiting.
    let (ram, disk) = (running.ram_kb, running.scsi_hd2.clone());
    a.change(|p| {
        p.ram_kb = ram;
        p.scsi_hd2 = disk;
    });
    assert!(
        a.loaded.is_none(),
        "{:?}",
        a.loaded.as_ref().map(|l| l.ram_kb)
    );
    assert_eq!(a.cold_sections(), builder::ColdSections::default());
}

/// Save writes what F12 shows (the loaded configuration) without
/// touching the running Mac; saving the running one makes its file the
/// running one's.
#[test]
fn save_writes_the_loaded_configuration_and_leaves_the_mac_alone() {
    let mut a = g4_app();
    let running = a.profile.clone();
    a.change(|p| p.ram_kb *= 2);
    let file = std::env::temp_dir().join(format!("loaded-{}.toml", std::process::id()));
    let shown = a.shown_config();
    a.save_config_to(&file, &shown);
    let saved = config::load(&file).unwrap();
    assert_eq!(saved.ram_kb, running.ram_kb * 2);
    assert_eq!(a.profile, running, "the running Mac is unchanged");
    assert!(a.loaded.is_some(), "still waits for the cold reboot");
    assert_eq!(a.shown_path.as_ref(), Some(&file));
    // Back to the running configuration, saved: it is the running file.
    let ram = running.ram_kb;
    a.change(|p| p.ram_kb = ram);
    let shown = a.shown_config();
    a.save_config_to(&file, &shown);
    assert_eq!(a.profile_path.as_ref(), Some(&file));
    assert!(a.shown_path.is_none() && !a.dirty);
    let _ = std::fs::remove_file(&file);
}

/// Cold Reboot starts the Mac with the loaded configuration; until then
/// floppy disks put in go to both the running and the loaded one.
#[test]
fn cold_reboot_takes_the_loaded_configuration() {
    let mut p = config::model_profile(config::model_info("iici").unwrap());
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing IIci ROM");
        return;
    }
    p.ram_kb = 8192;
    let (mac, media, _) = build_machine(&p).expect("builds");
    let mut a = App::new(mac, media, p.clone(), None, false, "software".into(), None);
    a.change(|p| p.ram_kb = 16384);
    assert_eq!(a.profile.ram_kb, 8192);
    // A floppy put in now: in the Mac at once, and in both
    // configurations.
    let dir_scratch = mac_core::fixtures::ScratchDir::new("coldboot");
    let dir = dir_scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let disk = dir.join("Now.dsk");
    std::fs::write(
        &disk,
        mac_core::hfs_write::build_empty_volume("Now", 800 * 1024, 0).unwrap(),
    )
    .unwrap();
    a.insert_floppy_path(0, &disk);
    assert!(a.mac.floppy_data(1).is_some(), "in the drive at once");
    assert!(a.profile.floppy1.is_some());
    assert_eq!(a.loaded.as_ref().unwrap().floppy1, a.profile.floppy1);
    assert!(!a.cold_sections().media, "a floppy never waits");

    a.cold_reboot();
    assert_eq!(
        a.profile.ram_kb, 16384,
        "started with the loaded configuration"
    );
    assert!(a.loaded.is_none());
    assert_eq!(a.cold_sections(), builder::ColdSections::default());
    assert!(
        a.profile.floppy1.is_some(),
        "the floppy stayed in the configuration"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Choosing a Macintosh II family model while a compact 68000 Mac runs, or
/// the other way, waits for a cold reboot: the Processor page is marked and
/// the note names the Mac that is loaded and the one that would be.
#[test]
fn a_change_between_a_compact_mac_and_a_mac_ii_waits_for_a_cold_reboot() {
    let of = |id: &str| config::model_profile(config::model_info(id).expect(id));
    let compact = ["mac128k", "mac512k", "macplus", "se", "sefdhd", "classic"];
    let two = [
        "se30",
        "iix",
        "iicx",
        "iici",
        "iisi",
        "classicii",
        "lcii",
        "lciii",
    ];
    for c in compact {
        for t in two {
            for (running, shown) in [(of(c), of(t)), (of(t), of(c))] {
                let cold = builder::cold_sections(&running, &shown, |_| false);
                assert!(
                    cold.cpu && cold.any(),
                    "{} to {}",
                    running.model,
                    shown.model
                );
                let [first, second] = panel::cold_note(&running, &shown);
                assert!(first.ends_with(&format!("{}.", panel::model_name(&running))));
                assert_eq!(
                    second,
                    format!(
                        "A cold reboot is required to load the {}.",
                        panel::model_name(&shown)
                    )
                );
                assert_ne!(panel::model_name(&running), panel::model_name(&shown));
            }
        }
    }
}

/// The same between every two models the app offers, 68000, 68030, 68040
/// and PowerPC alike: a model of another family (another processor) never
/// loads into the running machine, and the note names both.
#[test]
fn a_change_to_a_model_of_another_processor_waits_for_a_cold_reboot() {
    let models: Vec<_> = config::MODELS.iter().filter(|m| m.available).collect();
    assert!(models.iter().any(|m| m.cpu == "750") && models.iter().any(|m| m.cpu == "601"));
    let mut pairs = 0;
    for a in &models {
        for b in &models {
            if a.cpu == b.cpu {
                continue;
            }
            let (running, shown) = (config::model_profile(a), config::model_profile(b));
            let cold = builder::cold_sections(&running, &shown, |_| false);
            assert!(cold.cpu && cold.any(), "{} to {}", a.id, b.id);
            let [first, second] = panel::cold_note(&running, &shown);
            assert!(
                first.ends_with(&format!("{}.", panel::model_name(&running))),
                "{} to {}: {first}",
                a.id,
                b.id
            );
            assert_eq!(
                second,
                format!(
                    "A cold reboot is required to load the {}.",
                    panel::model_name(&shown)
                ),
                "{} to {}",
                a.id,
                b.id
            );
            pairs += 1;
        }
    }
    assert!(pairs > 100, "{pairs} pairs");
}
