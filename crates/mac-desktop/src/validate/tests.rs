/// A disk on the PCI SCSI card as the start-up disk needs the card in
/// that slot, a usable ROM and an image at the ID.
#[test]
fn the_g4_takes_up_to_2_gb_and_the_others_keep_their_limits() {
    let ram = |model: &str, mb: usize| {
        let mut p = crate::config::model_profile(crate::config::model_info(model).unwrap());
        p.ram_kb = mb * 1024;
        check(&p)
            .into_iter()
            .filter(|i| i.severity == Severity::Block && i.text.contains("RAM"))
            .count()
            == 0
    };
    for mb in [256, 512, 1024, 1536, 2048] {
        assert!(ram("g4sawtooth", mb), "{mb} MB on the G4");
    }
    assert!(!ram("g4sawtooth", 3072), "3 GB on the G4");
    assert!(!ram("g4sawtooth", 1000), "not a DIMM size");
    assert!(ram("g3beige", 256) && !ram("g3beige", 512), "the G3");
    assert!(ram("iici", 32) && !ram("iici", 1024), "the IIci");
    assert!(ram("classic", 4) && !ram("classic", 8), "the Classic");
    // The TOML keeps 2 GB as written.
    let mut p = crate::config::model_profile(crate::config::model_info("g4sawtooth").unwrap());
    p.ram_kb = 2048 * 1024;
    let back: Profile = toml::from_str(&toml::to_string(&p).unwrap()).unwrap();
    assert_eq!(back.ram_kb, 2_097_152);
    assert_eq!(back.g4_config().ram_mb, 2048);
}

#[test]
fn the_128k_and_512k_take_their_own_memory_and_no_hard_disk() {
    let info = |id: &str| crate::config::model_info(id).unwrap();
    let blocks = |p: &Profile| -> Vec<String> {
        check(p)
            .into_iter()
            .filter(|i| i.severity == Severity::Block)
            .map(|i| i.text)
            .collect()
    };
    let mut p = crate::config::model_profile(info("mac128k"));
    assert_eq!((p.ram_kb, p.model()), (128, mac_classic::Model::Mac128K));
    assert_eq!(p.name, "Macintosh 128K (128 KB)");
    assert!(p.is_mac128k() && blocks(&p).is_empty(), "{:?}", blocks(&p));
    assert!(p.rom_path().ends_with("68000/Mac128-512_28BA61CE.rom"));
    p.ram_kb = 512;
    assert!(blocks(&p)[0].contains("128 KB"), "{:?}", blocks(&p));
    let mut p = crate::config::model_profile(info("mac512k"));
    assert!(blocks(&p).is_empty());
    p.scsi_hd = Some("disks/System_7.0.1.hda".into());
    assert!(blocks(&p).iter().any(|t| t.contains("no SCSI port")));
    p.scsi_hd = None;
    p.startup_scsi_id = Some(0);
    assert!(check(&p).iter().any(|i| i.text.contains("no SCSI port")));
    // `set_model` keeps the two apart by the RAM; the TOML keeps the id.
    let mut q = Profile {
        ram_kb: 128,
        ..Profile::default()
    };
    q.set_model(mac_classic::Model::Mac128K);
    assert_eq!(q.model, "mac128k");
    q.ram_kb = 512;
    q.set_model(mac_classic::Model::Mac128K);
    assert_eq!(q.model, "mac512k");
    let back: Profile = toml::from_str(&toml::to_string(&q).unwrap()).unwrap();
    assert_eq!((back.model.as_str(), back.ram_kb), ("mac512k", 512));
    // Each has a default configuration seeded into configs/, with no
    // hard disk.
    for (file, model, kb) in [
        ("mac128k.toml", "mac128k", 128),
        ("mac512k.toml", "mac512k", 512),
    ] {
        let (_, p) = crate::config::default_profiles()
            .into_iter()
            .find(|(f, _)| *f == file)
            .expect(file);
        assert_eq!(
            (p.model.as_str(), p.ram_kb, p.scsi_hd.as_deref()),
            (model, kb, None)
        );
        assert!(!blocked(&p), "{file}: {:?}", check(&p));
    }
}

#[test]
fn the_start_up_scsi_id_needs_a_scsi_mac_and_a_disk_or_disc_at_that_id() {
    let mut p = crate::config::model_profile(crate::config::model_info("iici").unwrap());
    let warnings = |p: &Profile| -> Vec<String> {
        check(p)
            .into_iter()
            .filter(|i| {
                i.text.contains("start-up SCSI ID") || i.text.starts_with("Start-up SCSI ID")
            })
            .inspect(|i| assert_eq!(i.severity, Severity::Warn))
            .map(|i| i.text)
            .collect()
    };
    p.scsi_hd = Some("disks/System_7.0.1.hda".into());
    p.scsi_hd2 = None;
    p.startup_scsi_id = Some(0);
    assert!(warnings(&p).is_empty(), "{:?}", warnings(&p));
    p.startup_scsi_id = Some(1);
    assert!(warnings(&p)[0].contains("no hard disk or disc"));
    // The CD-ROM drive counts with a disc in it.
    p.set_scsi_cd(1, Some("disks/System.toast".into()));
    assert!(warnings(&p).is_empty(), "{:?}", warnings(&p));
    p.startup_scsi_id = Some(7);
    assert!(warnings(&p)[0].contains("0 to 6"));
    let mut g4 = crate::config::model_profile(crate::config::model_info("g4sawtooth").unwrap());
    g4.startup_scsi_id = Some(0);
    assert!(warnings(&g4)[0].contains("68k Macs"));
    // Not set: nothing said, and nothing written to the profile.
    p.startup_scsi_id = None;
    assert!(warnings(&p).is_empty());
    assert!(!toml::to_string(&p).unwrap().contains("startup_scsi_id"));
    p.startup_scsi_id = Some(2);
    let back: Profile = toml::from_str(&toml::to_string(&p).unwrap()).unwrap();
    assert_eq!(back.startup_scsi_id, Some(2));
}

/// The Beige G3's start-up disk choices are taken without a word when the
/// drive has something in it, and explained when not.
#[test]
fn the_beige_g3s_start_up_disk_choices_are_checked() {
    let mut p = crate::config::model_profile(crate::config::model_info("g3beige").unwrap());
    let said = |p: &mut Profile, choice: &str| -> Vec<String> {
        p.boot_device = choice.into();
        check(p)
            .into_iter()
            .filter(|i| i.text.starts_with("Start-up disk"))
            .map(|i| i.text)
            .collect()
    };
    assert!(said(&mut p, "hd")[0].contains("none at ID 0"));
    assert!(said(&mut p, "scsi:2")[0].contains("no hard disk"));
    assert!(said(&mut p, "scsi:1")[0].contains("2 to 6"));
    p.scsi_hd = Some("ata.hda".into());
    p.set_scsi_disk(2, Some("scsi.hda".into()));
    for choice in ["", "hd", "scsi:2"] {
        assert_eq!(said(&mut p, choice), [""; 0], "{choice:?}");
    }
    assert!(said(&mut p, "pci-scsi:A1:0")[0].contains("no SCSI card"));
    assert!(said(&mut p, "pci-scsi:J9:0")[0].contains("no such slot"));
    let mut g4 = crate::config::model_profile(crate::config::model_info("g4sawtooth").unwrap());
    assert!(said(&mut g4, "scsi:2")[0].contains("ignores"));
}

#[test]
fn a_card_start_up_disk_needs_the_card_its_rom_and_the_disk() {
    let mut p = crate::config::model_profile(crate::config::model_info("g4sawtooth").unwrap());
    let start = |v: &[Issue]| -> Vec<String> {
        v.iter()
            .filter(|i| i.severity == Severity::Block && i.text.starts_with("Start-up disk"))
            .map(|i| i.text.clone())
            .collect()
    };
    p.boot_device = "pci-scsi:5:0".into();
    assert!(start(&check(&p))[0].contains("no such slot"));
    p.boot_device = "pci-scsi:2:0".into();
    assert!(start(&check(&p))[0].contains("no SCSI card"));
    p.slots.pci.insert("2".into(), "scsi-53c875".into());
    let dir = std::env::temp_dir().join(format!("boot-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rom = dir.join("scsi.rom");
    std::fs::write(
        &rom,
        mac_core::pci_rom::build_open_firmware(0x1000, 0x000F, 0x01_0000, &[0], 0x800),
    )
    .unwrap();
    p.slots
        .pci_rom
        .insert("2".into(), rom.to_string_lossy().into_owned());
    let issues = start(&check(&p));
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert!(issues[0].contains("no disk"));
    let disk = dir.join("disk.hda");
    drop(mac_core::sparse::SparseImage::create(&disk, 20 << 20).unwrap());
    p.slots
        .pci_scsi
        .entry("2".into())
        .or_default()
        .insert("0".into(), disk.to_string_lossy().into_owned());
    assert!(start(&check(&p)).is_empty(), "{:?}", check(&p));
    // Another model ignores it, with a warning.
    let se = crate::config::Profile {
        boot_device: "hd".into(),
        ..Default::default()
    };
    assert!(check(&se).iter().any(|i| i.text.contains("ignores it")));
    let _ = std::fs::remove_dir_all(&dir);
}

use super::*;

/// A video card's monitor can be any size up to 5120x1440; a width past
/// 4095 pixels stops at 16-bit colour.
#[test]
fn the_video_card_takes_screens_up_to_5120x1440() {
    let mut p = Profile {
        model: "quadra700".into(),
        ram_kb: 8192,
        fpu: true,
        ..Profile::default()
    };
    p.slots.nubus.insert("D".into(), "color-video".into());
    p.video.depth = 8;
    for (w, h) in mac_core::colorfb::SCREEN_SIZES {
        p.video.width = w;
        p.video.height = h;
        let issues = check(&p);
        assert!(
            !issues
                .iter()
                .any(|i| i.text.contains("video card can show")),
            "{w}x{h}: {issues:?}"
        );
        assert!(!blocked(&p), "{w}x{h}");
    }
    p.video.width = 5120;
    p.video.height = 1440;
    // 5120 wide: 256 colours (direct colour does not start there).
    p.video.depth = 16;
    assert!(check(&p).iter().any(|i| i.text.contains("stops at 8-bit")));
    p.video.depth = 8;
    assert!(!check(&p).iter().any(|i| i.text.contains("stops at")));
    // 3840 wide: thousands, not millions; 3440 wide: millions.
    p.video.width = 3840;
    p.video.depth = 24;
    assert!(check(&p).iter().any(|i| i.text.contains("stops at 16-bit")));
    p.video.depth = 16;
    assert!(!check(&p).iter().any(|i| i.text.contains("stops at")));
    p.video.width = 3440;
    p.video.depth = 24;
    assert!(!check(&p).iter().any(|i| i.text.contains("stops at")));
    p.video.width = 6000;
    assert!(check(&p)
        .iter()
        .any(|i| i.text.contains("video card can show")));
}
use crate::config::VideoCfg;

fn has(p: &Profile, sev: Severity, needle: &str) -> bool {
    check(p)
        .iter()
        .any(|i| i.severity == sev && i.text.contains(needle))
}

/// The Beige G3 takes the modes its Mac OS driver offers: up to
/// 1600x1200 with the DDC monitor, up to 1024x768 without it.
#[test]
fn the_g3_display_goes_to_1600x1200_with_ddc_and_1024x768_without() {
    let mut p = Profile {
        model: "g3beige".into(),
        ram_kb: 65536,
        fpu: true,
        ..Profile::default()
    };
    p.video.depth = 8;
    let set = |p: &mut Profile, w: u32, h: u32| {
        p.video.width = w;
        p.video.height = h;
    };
    for (w, h) in [(1024, 768), (1152, 870), (1280, 1024), (1600, 1200)] {
        set(&mut p, w, h);
        assert!(check(&p).is_empty(), "{w}x{h}: {:?}", check(&p));
        assert!(!blocked(&p), "{w}x{h}");
    }
    // Larger than the driver goes: blocked, with the real ceiling.
    for (w, h) in [(1920, 1080), (1920, 1200), (2560, 1440)] {
        set(&mut p, w, h);
        assert!(blocked(&p), "{w}x{h}");
        let text = &check(&p)[0].text;
        assert!(text.contains("up to 1600x1200"), "{text}");
        assert!(text.contains(&format!("{w}x{h} is too large")), "{text}");
        assert!(!text.contains("1024x768 only"), "{text}");
    }
    // Within the ceiling but not a mode: a warning, not a block.
    set(&mut p, 1440, 900);
    assert!(!blocked(&p));
    assert!(check(&p)[0].text.contains("not a mode"));
    // 1600x1200 in thousands needs 4 MB of video RAM, in millions more
    // than the chip can have.
    set(&mut p, 1600, 1200);
    p.video.depth = 16;
    let text = &check(&p)[0].text;
    assert!(text.contains("give the chip 4 MB"), "{text}");
    assert!(!blocked(&p));
    p.video.vram_kb = 4 * 1024;
    assert!(check(&p).is_empty(), "{:?}", check(&p));
    p.video.depth = 24;
    p.video.vram_kb = 6 * 1024;
    let text = &check(&p)[0].text;
    assert!(text.contains("no video RAM option holds it"), "{text}");
    p.video.vram_kb = 0;
    // Without DDC: the sense-line monitor stops at 1024x768.
    p.video.no_ddc = true;
    p.video.depth = 8;
    set(&mut p, 1024, 768);
    assert!(!blocked(&p), "{:?}", check(&p));
    for (w, h) in [(1152, 870), (1280, 1024), (1600, 1200)] {
        set(&mut p, w, h);
        assert!(blocked(&p), "{w}x{h}");
        let text = &check(&p)[0].text;
        assert!(
            text.contains("Without DDC") && text.contains("1024x768"),
            "{text}"
        );
        assert!(text.contains("DDC monitor for up to 1600x1200"), "{text}");
    }
    assert_eq!(g3_modes(true).last(), Some(&(1024, 768)));
    assert_eq!(g3_modes(false).last(), Some(&(1600, 1200)));
}

#[test]
fn the_stock_profiles_are_valid() {
    for (_, p) in crate::config::default_profiles() {
        let blockers = config_blockers(&p);
        assert!(blockers.is_empty(), "{}: {blockers:?}", p.name);
    }
}

/// The test matrix's profiles (`configs/matrix-*.toml`, kept with the
/// user's profiles and listed in docs/test-matrix.md) load and nothing
/// blocks them. Their ROMs and disks are not needed for this.
#[test]
fn the_test_matrix_profiles_load_and_are_valid() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../configs");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("matrix-") && n.ends_with(".toml"))
                })
                .collect()
        })
        .unwrap_or_default();
    if paths.is_empty() {
        mac_core::fixtures::skip("no configs/matrix-*.toml");
        return;
    }
    paths.sort();
    for path in paths {
        let p = crate::config::load(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        let blockers: Vec<_> = check(&p)
            .into_iter()
            .filter(|i| i.severity == Severity::Block)
            .collect();
        assert!(blockers.is_empty(), "{path:?}: {blockers:?}");
    }
}

#[test]
fn an_fpu_in_a_68000_mac_is_blocked_with_the_model_that_has_one() {
    let mut p = Profile {
        fpu: true,
        ..Profile::default()
    };
    assert!(has(
        &p,
        Severity::Block,
        "Requires Macintosh SE/30 or higher"
    ));
    assert!(blocked(&p));
    p.model = "iici".into();
    p.ram_kb = 8192;
    assert!(!blocked(&p));
}

/// The Anubus Virtual Display: one at most, and a start-up size that
/// is not one is said (the card then starts at 640x480).
#[test]
fn the_anubus_display_is_one_card_with_a_size_it_takes() {
    let mut p = Profile {
        model: "g4sawtooth".into(),
        ram_kb: 131072,
        ..Profile::default()
    };
    p.slots.pci.insert("4".into(), "anubus-gfx".into());
    assert!(!blocked(&p));
    assert!(has(
        &p,
        Severity::Warn,
        "its ROM and Mac OS driver built in"
    ));
    assert!(!has(&p, Severity::Warn, "starts at 640x480"));
    // Its 3D engine: said, left out beside a 3dfx card, or off.
    assert!(has(&p, Severity::Warn, "built-in 3D is a Voodoo2's engine"));
    p.slots.pci.insert("3".into(), "voodoo2".into());
    assert!(has(&p, Severity::Warn, "built-in 3D is left out"));
    assert!(!has(
        &p,
        Severity::Warn,
        "built-in 3D is a Voodoo2's engine"
    ));
    p.slots.pci.remove("3");
    p.slots.anubus_3d = false;
    assert!(!has(&p, Severity::Warn, "built-in 3D"));
    p.slots.anubus_3d = true;
    p.slots.anubus_size = "1920x1080".into();
    assert!(!has(&p, Severity::Warn, "starts at 640x480"));
    p.slots.anubus_size = "1921x1080".into();
    assert!(has(&p, Severity::Warn, "starts at 640x480"));
    assert!(!blocked(&p));
    p.slots.pci.insert("3".into(), "anubus-gfx".into());
    assert!(has(
        &p,
        Severity::Block,
        "one Anubus Virtual Display at most"
    ));
    // Two display cards beside the AGP Rage 128: one has no window.
    // Without the Rage 128 the first is the main window's and the
    // other the second window's.
    p.slots.pci.insert("3".into(), "voodoo4".into());
    assert!(has(&p, Severity::Warn, "its picture is not shown"));
    p.slots.agp_video = false;
    assert!(!has(&p, Severity::Warn, "its picture is not shown"));
}

#[test]
fn ram_limits_follow_the_model() {
    let mut p = Profile {
        ram_kb: 8192,
        ..Profile::default()
    };
    assert!(has(&p, Severity::Block, "1 MB, 2 MB, 4 MB"));
    p.model = "iici".into();
    assert!(!blocked(&p));
    p.ram_kb = 200 * 1024;
    assert!(has(&p, Severity::Block, "1 to 128 MB"));
    p.ram_kb = 1500;
    assert!(blocked(&p));
}

#[test]
fn a_g4_without_its_agp_rage_128_needs_a_pci_display_card() {
    let mut p = Profile {
        model: "g4sawtooth".into(),
        ram_kb: 131072,
        ..Profile::default()
    };
    assert!(!blocked(&p), "the Rage 128 is there by default");
    p.slots.agp_video = false;
    assert!(has(&p, Severity::Block, "needs a display card"));
    p.slots.pci.insert("2".into(), "voodoo2".into());
    assert!(blocked(&p), "a Voodoo2 only passes a picture through");
    for card in ["voodoo4", "voodoo5", "rage128-pci", "anubus-gfx"] {
        p.slots.pci.insert("4".into(), card.into());
        assert!(!has(&p, Severity::Block, "needs a display card"), "{card}");
    }
    // The AGP card: the Radeon 7500 starts (with a warning), a name
    // the G4 does not take does not, and another machine is warned.
    p.slots.pci.clear();
    p.slots.agp_video = true;
    p.slots.gpu = "radeon7500".into();
    assert!(!blocked(&p));
    assert!(has(&p, Severity::Warn, "Radeon 7500"));
    p.slots.gpu = "radeon9000".into();
    assert!(has(&p, Severity::Block, "not an AGP card the G4 takes"));
    let mut iici = Profile {
        model: "iici".into(),
        ..Profile::default()
    };
    iici.slots.gpu = "radeon7500".into();
    assert!(has(&iici, Severity::Warn, "no AGP slot"));
    // The G3 does not read the G4's setting.
    let g3 = Profile {
        model: "g3beige".into(),
        ram_kb: 131072,
        slots: crate::config::SlotsCfg {
            agp_video: false,
            ..Default::default()
        },
        ..Profile::default()
    };
    assert!(!has(&g3, Severity::Block, "needs a display card"));
}

/// The NuBus Macs: the Anubus display is a card for their slots (under
/// its older name too), it is the only screen unless the on-board
/// video is kept, and a Mac with neither is refused.
#[test]
fn a_nubus_mac_takes_the_anubus_display_and_needs_one_screen() {
    for model in ["quadra700", "iici"] {
        let mut p = Profile {
            model: model.into(),
            ram_kb: 8192,
            ..Profile::default()
        };
        let slot = limits(model).nubus[0];
        assert!(!blocked(&p), "{model}: {:?}", check(&p));
        p.slots.onboard_video = Some(false);
        assert!(has(&p, Severity::Block, "would have no screen"), "{model}");
        for card in ["anubus-gfx", "color-video"] {
            p.slots.nubus.insert(slot.into(), card.into());
            p.slots.onboard_video = Some(false);
            assert!(!blocked(&p), "{model} {card}: {:?}", check(&p));
            assert!(!has(&p, Severity::Warn, "not emulated"), "{model} {card}");
            assert!(!has(&p, Severity::Warn, "two screens"));
            assert!(!crate::config::nubus_onboard_video(&p));
            p.slots.onboard_video = None;
            assert!(!crate::config::nubus_onboard_video(&p), "the card alone");
            p.slots.onboard_video = Some(true);
            assert!(crate::config::nubus_onboard_video(&p));
            assert!(has(&p, Severity::Warn, "two screens"), "{model} {card}");
        }
        p.slots.nubus.insert(slot.into(), "ethernet".into());
        assert!(has(&p, Severity::Warn, "only anubus-gfx is"));
        assert!(crate::config::nubus_onboard_video(&p), "no display card");
    }
}

#[test]
fn a_g3_without_its_onboard_video_needs_a_pci_display_card() {
    let mut p = Profile {
        model: "g3beige".into(),
        ram_kb: 131072,
        ..Profile::default()
    };
    assert!(!blocked(&p), "the on-board ATI is there by default");
    p.slots.onboard_video = Some(true);
    assert!(!blocked(&p));
    p.slots.onboard_video = Some(false);
    assert!(has(&p, Severity::Block, "on-board ATI video the G3 needs"));
    p.slots.pci.insert("A1".into(), "voodoo2".into());
    assert!(blocked(&p), "a Voodoo2 only passes a picture through");
    p.slots.pci.clear();
    for card in ["voodoo4", "voodoo5", "rage128-pci", "anubus-gfx"] {
        p.slots.pci.insert("B1".into(), card.into());
        assert!(!has(&p, Severity::Block, "needs a display card"), "{card}");
        assert!(has(&p, Severity::Warn, "On-board video is off"), "{card}");
    }
    // The card is the main window's: a second display card has the
    // second window, a third none.
    p.slots.pci.insert("A1".into(), "voodoo4".into());
    assert!(!has(&p, Severity::Warn, "its picture is not shown"));
    p.slots.onboard_video = None;
    assert!(has(&p, Severity::Warn, "its picture is not shown"));
    // The G4 does not read the G3's setting.
    let g4 = Profile {
        model: "g4sawtooth".into(),
        ram_kb: 131072,
        slots: crate::config::SlotsCfg {
            onboard_video: Some(false),
            ..Default::default()
        },
        ..Profile::default()
    };
    assert!(!has(&g4, Severity::Block, "needs a display card"));
}

#[test]
fn pci_cards_go_in_the_power_macs_own_slots() {
    let mut p = Profile {
        model: "g4sawtooth".into(),
        ram_kb: 131072,
        ..Profile::default()
    };
    p.slots.pci.insert("2".into(), "usb".into());
    assert!(!blocked(&p), "{:?}", check(&p));
    p.slots.pci.insert("A1".into(), "usb".into());
    assert!(blocked(&p), "the G3's slot name on the G4");
    p.slots.pci.clear();
    p.slots.pci.insert("3".into(), "voodoo".into());
    assert!(blocked(&p), "no such card");
    p.slots.pci.clear();
    p.model = "g3beige".into();
    p.slots.pci.insert("C1".into(), "usb".into());
    let v = check(&p);
    assert!(!blocked(&p), "{v:?}");
    assert!(v
        .iter()
        .any(|i| i.severity == Severity::Warn && i.text.contains("USB")));
    p.model = "quadra700".into();
    assert!(blocked(&p), "no PCI on a Quadra");
    // A card that needs a ROM: blocked with a file that is no ROM, or
    // a ROM for another card; a fitting one (here made up) passes.
    p.model = "g4sawtooth".into();
    p.slots.pci.clear();
    p.slots.pci.insert("2".into(), "scsi-53c875".into());
    let dir = std::env::temp_dir().join(format!("pci-rom-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let junk = dir.join("junk.rom");
    std::fs::write(&junk, [0u8; 4096]).unwrap();
    p.slots
        .pci_rom
        .insert("2".into(), junk.to_string_lossy().into_owned());
    assert!(blocked(&p), "not a ROM");
    let other = dir.join("other.rom");
    let rom = mac_core::pci_rom::build_open_firmware(0x1002, 0x5245, 0x03_0000, &[0], 0x800);
    std::fs::write(&other, &rom).unwrap();
    p.slots
        .pci_rom
        .insert("2".into(), other.to_string_lossy().into_owned());
    let v = check(&p);
    assert!(v.iter().any(|i| i.text.contains("1002:5245")), "{v:?}");
    let fits = dir.join("scsi.rom");
    let rom = mac_core::pci_rom::build_open_firmware(0x1000, 0x000F, 0x01_0000, &[0], 0x800);
    std::fs::write(&fits, &rom).unwrap();
    p.slots
        .pci_rom
        .insert("2".into(), fits.to_string_lossy().into_owned());
    assert!(!blocked(&p), "{:?}", check(&p));
    // Disks on the card: sparse images only, IDs 0 to 6.
    let raw = dir.join("raw.hda");
    std::fs::write(&raw, [0u8; 512]).unwrap();
    let mut disks = std::collections::BTreeMap::new();
    disks.insert("0".to_string(), raw.to_string_lossy().into_owned());
    p.slots.pci_scsi.insert("2".into(), disks.clone());
    assert!(blocked(&p), "a raw image");
    let sparse = dir.join("sparse.hda");
    drop(mac_core::sparse::SparseImage::create(&sparse, 8 << 20).unwrap());
    disks.insert("0".to_string(), sparse.to_string_lossy().into_owned());
    p.slots.pci_scsi.insert("2".into(), disks.clone());
    assert!(!blocked(&p), "{:?}", check(&p));
    disks.insert("7".to_string(), sparse.to_string_lossy().into_owned());
    p.slots.pci_scsi.insert("2".into(), disks);
    assert!(blocked(&p), "ID 7 is the card's");
    p.slots.pci_scsi.clear();
    p.slots.pci_scsi.insert("3".into(), Default::default());
    assert!(blocked(&p), "disks for a slot without a SCSI card");
    let _ = std::fs::remove_dir_all(&dir);
    // The names match the machines' own slot tables.
    let g3: Vec<&str> = ppc_g3::PCI_SLOTS.iter().map(|s| s.name).collect();
    let g4: Vec<&str> = ppc_g4::PCI_SLOTS.iter().map(|s| s.name).collect();
    assert_eq!(limits("g3beige").pci_slots, &g3[..]);
    assert_eq!(limits("g4sawtooth").pci_slots, &g4[..]);
}

#[test]
fn the_quadra_700_has_nubus_slots_d_and_e_and_4_or_8_mb() {
    let mut p = Profile {
        model: "quadra700".into(),
        ram_kb: 8192,
        fpu: true,
        ..Profile::default()
    };
    assert!(!blocked(&p), "{:?}", check(&p));
    p.ram_kb = 4096;
    assert!(!blocked(&p));
    p.ram_kb = 69632;
    assert!(!blocked(&p), "68 MB boots");
    p.ram_kb = 20480;
    assert!(has(&p, Severity::Block, "4 MB, 8 MB, 16 MB, 68 MB"));
    p.ram_kb = 8192;
    p.slots.nubus.insert("D".into(), "ethernet".into());
    p.slots.nubus.insert("E".into(), "ethernet".into());
    assert!(!blocked(&p), "slots $D and $E exist");
    p.slots.nubus.insert("C".into(), "ethernet".into());
    assert!(has(&p, Severity::Block, "NuBus slots D, E only"));
}

#[test]
fn the_quadra_900_limits_cover_power_of_two_ram_to_256_mb_and_slots_a_to_e() {
    let l = limits("quadra900");
    assert_eq!(l.max_ram_kb, 256 * 1024);
    assert_eq!(l.ram_kb.len(), 7);
    for mb in [4usize, 8, 16, 32, 64, 128, 256] {
        assert!(l.ram_kb.contains(&(mb * 1024)), "{mb} MB");
    }
    assert_eq!(l.nubus, &["A", "B", "C", "D", "E"]);
    assert_eq!(l.max_depth, 24);
    // Every size it lists can be started, with cards in slots $A to $E.
    let mut p = Profile {
        model: "quadra900".into(),
        ram_kb: 16384,
        fpu: true,
        ..Profile::default()
    };
    for &kb in l.ram_kb {
        p.ram_kb = kb;
        assert!(!blocked(&p), "{kb} KB: {:?}", check(&p));
    }
    p.slots.nubus.insert("A".into(), "anubus-gfx".into());
    p.slots.nubus.insert("E".into(), "ethernet".into());
    assert!(!blocked(&p), "slots $A and $E exist: {:?}", check(&p));
    p.slots.nubus.insert("9".into(), "ethernet".into());
    assert!(has(&p, Severity::Block, "NuBus slots A, B, C, D, E only"));
    p.slots.nubus.remove("9");
    p.ram_kb = 20480;
    assert!(has(
        &p,
        Severity::Block,
        "4 MB, 8 MB, 16 MB, 32 MB, 64 MB, 128 MB, 256 MB"
    ));
}

#[test]
fn the_quadra_700_on_board_video_goes_up_to_24_bit_at_640x480() {
    let mut p = Profile {
        model: "quadra700".into(),
        ram_kb: 8192,
        fpu: true,
        video: VideoCfg {
            width: 640,
            height: 480,
            depth: 24,
            vram_kb: 0,
            no_accel: false,
            no_ddc: false,
        },
        ..Profile::default()
    };
    for depth in [1, 2, 4, 8, 16, 24] {
        p.video.depth = depth;
        assert!(check(&p).is_empty(), "{depth}-bit: {:?}", check(&p));
    }
    p.video.width = 832;
    p.video.height = 624;
    assert!(
        blocked(&p) || !check(&p).is_empty(),
        "832x624 is beyond the DAFB limit"
    );
}

#[test]
fn colour_video_and_slots_need_a_colour_model() {
    let mut p = Profile {
        video: VideoCfg {
            width: 640,
            height: 480,
            depth: 8,
            vram_kb: 0,
            no_accel: false,
            no_ddc: false,
        },
        ..Profile::default()
    };
    assert!(has(&p, Severity::Block, "1-bit black-and-white"));
    assert!(has(&p, Severity::Block, "Requires Macintosh IIx or higher"));
    p.slots.nubus.insert("9".into(), "color-video".into());
    assert!(has(&p, Severity::Block, "no NuBus slots"));
    p.slots.nubus.clear();
    // On the IIci: 24-bit and 1024x768 are warnings (a card is needed), a
    // slot that does not exist is a block.
    p.model = "iici".into();
    p.ram_kb = 8192;
    p.video.depth = 24;
    p.video.width = 1024;
    p.video.height = 768;
    assert!(has(&p, Severity::Warn, "needs a NuBus video card"));
    assert!(!blocked(&p));
    p.slots.nubus.insert("9".into(), "ethernet".into());
    assert!(has(&p, Severity::Block, "NuBus slots C, D, E only"));
    p.slots.nubus.remove("9");
    p.slots.nubus.insert("E".into(), "ethernet".into());
    assert!(!blocked(&p), "slot E exists on the IIci");
}

/// The 8500: its RAM sizes, its three monitors, 2 or 4 MB of video
/// RAM, no floppy, and disks on the external bus by ID.
#[test]
fn the_power_macintosh_8500_settings_are_checked() {
    let mut p = crate::defaults::default_profile("pm8500", &Default::default()).unwrap();
    assert!(config_blockers(&p).is_empty(), "{:?}", config_blockers(&p));
    for kb in PM8500_RAM_KB {
        p.ram_kb = kb;
        assert!(!blocked(&p), "{kb} KB");
    }
    p.ram_kb = 24576;
    assert!(blocked(&p), "24 MB is not a size here");
    p.ram_kb = 65536;
    for (w, h) in [(512, 384), (640, 480), (832, 624)] {
        (p.video.width, p.video.height) = (w, h);
        assert!(!blocked(&p), "{w}x{h}");
    }
    (p.video.width, p.video.height) = (1024, 768);
    assert!(has(&p, Severity::Block, "not 1024x768"));
    (p.video.width, p.video.height) = (640, 480);
    p.video.vram_kb = 4096;
    assert!(!blocked(&p));
    p.video.vram_kb = 1024;
    assert!(has(&p, Severity::Block, "2 or 4 MB of video RAM"));
    p.video.vram_kb = 0;
    p.floppy1 = Some("disks/a.img".into());
    assert!(!blocked(&p));
    p.floppy1 = None;
    // The external bus: a disk there, the CD-ROM drive at 3, nothing at 5.
    p.set_scsi_disk(2, Some("disks/b.hda".into()));
    p.scsi_external = [2, 3].into();
    assert!(!has(&p, Severity::Warn, "External SCSI"));
    p.scsi_external.insert(5);
    assert!(has(&p, Severity::Warn, "External SCSI ID 5"));
    p.scsi_external = [7].into();
    assert!(has(&p, Severity::Block, "External SCSI ID 7"));
    let other = Profile {
        model: "quadra700".into(),
        ram_kb: 20480,
        scsi_external: [0].into(),
        ..Profile::default()
    };
    assert!(has(&other, Severity::Warn, "this model has one bus"));
    // The 8100 has an external bus (Curio's); the 6100 and 7100 have one
    // bus.
    for (model, two) in [("pm8100", true), ("pm7100", false), ("pm6100", false)] {
        let mut p = crate::defaults::default_profile(model, &Default::default()).unwrap();
        p.set_scsi_disk(2, Some("disks/b.hda".into()));
        p.scsi_external = [2].into();
        assert_eq!(!has(&p, Severity::Warn, "one bus"), two, "{model}");
        assert!(!blocked(&p), "{model}");
    }
}

#[test]
fn a_serial_link_that_cannot_be_read_is_reported() {
    let mut p = Profile {
        model: "quadra700".into(),
        ram_kb: 20480,
        ..Profile::default()
    };
    p.printer = false;
    p.network.modem_link = "tcp:bbs.example:23".into();
    assert!(!has(&p, Severity::Warn, "host link"));
    p.network.modem_link = "dial:555".into();
    assert!(has(
        &p,
        Severity::Warn,
        "modem port's host link is not used"
    ));
    p.network.modem_link.clear();
    p.network.printer_link = "listen:9100".into();
    p.printer = true;
    assert!(has(&p, Severity::Warn, "ImageWriter hears nothing"));
}

#[test]
fn the_wombat_memory_sizes_are_the_board_and_four_simms() {
    use mac_classic::quadra700::{wombat_banks, Wombat};
    for kb in WOMBAT_RAM_KB {
        for m in [Wombat::Quadra650, Wombat::Quadra800, Wombat::Centris650] {
            assert!(wombat_banks(m, kb * 1024).is_some(), "{m:?} {kb} KB");
        }
    }
    for kb in WOMBAT_610_RAM_KB {
        for m in [Wombat::Centris610, Wombat::Quadra610] {
            assert!(wombat_banks(m, kb * 1024).is_some(), "{m:?} {kb} KB");
        }
    }
    for id in ["centris610", "quadra610"] {
        let l = limits(id);
        assert_eq!(l.max_ram_kb, *WOMBAT_610_RAM_KB.last().unwrap(), "{id}");
        assert_eq!(l.nubus, &["E"]);
    }
    // The Centris 610's 68LC040 has no FPU; asking for one is refused.
    let c610 = Profile {
        model: "centris610".into(),
        ram_kb: 8192,
        fpu: true,
        ..Profile::default()
    };
    assert!(has(&c610, Severity::Block, "68LC040"));
    let mut q610 = Profile {
        model: "quadra610".into(),
        ..c610.clone()
    };
    q610.network.ethernet = true;
    assert!(!has(&q610, Severity::Block, "FPU"));
    assert!(!has(&q610, Severity::Warn, "Ethernet is emulated only"));
    assert!(has(
        &Profile {
            ram_kb: 72 * 1024,
            ..q610.clone()
        },
        Severity::Block,
        "RAM"
    ));
    let l = limits("quadra800");
    assert_eq!(l.max_ram_kb, *WOMBAT_RAM_KB.last().unwrap());
    let mut p = Profile {
        model: "quadra650".into(),
        ram_kb: 40960,
        fpu: true,
        ..Profile::default()
    };
    p.network.ethernet = true;
    assert!(!has(&p, Severity::Warn, "Ethernet is emulated only"));
    assert!(!has(&p, Severity::Block, "not emulated yet"));
}

/// A model listed but not emulated is blocked; none is at present,
/// and the 7100 and 8100 pass with their sizes and are held to them.
#[test]
fn models_that_are_not_emulated_are_blocked() {
    for m in crate::config::MODELS {
        let p = crate::defaults::default_profile(m.id, &Default::default()).unwrap();
        assert_eq!(
            has(&p, Severity::Block, "not emulated yet"),
            !m.available,
            "{}",
            m.id
        );
    }
    for id in ["pm7100", "pm8100"] {
        let mut p = crate::defaults::default_profile(id, &Default::default()).unwrap();
        assert!(
            config_blockers(&p).is_empty(),
            "{id}: {:?}",
            config_blockers(&p)
        );
        p.video.width = 832;
        p.video.height = 624;
        assert!(
            has(&p, Severity::Block, "drives the 13-inch display"),
            "{id}"
        );
        p.video.width = 640;
        p.video.height = 480;
        p.ram_kb = 32768;
        assert!(config_blockers(&p).is_empty(), "{id}: 32 MB is offered");
        p.ram_kb = 65536;
        assert!(
            !config_blockers(&p).is_empty(),
            "{id}: 64 MB is not offered"
        );
        p.ram_kb = 40960;
        // The 6100 takes one pair of SIMMs: its 8 MB alone and 72 MB are
        // offered, 32 MB (a 24 MB pair) and 128 MB are not.
        if id == "pm7100" {
            let mut p = crate::defaults::default_profile("pm6100", &Default::default()).unwrap();
            assert!(config_blockers(&p).is_empty(), "{:?}", config_blockers(&p));
            for (kb, offered) in [
                (8192, true),
                (16384, true),
                (24576, true),
                (32768, false),
                (40960, true),
                (73728, true),
                (131072, false),
            ] {
                p.ram_kb = kb;
                assert_eq!(config_blockers(&p).is_empty(), offered, "6100: {kb} KB");
            }
        }
        p.floppy1 = Some("disks/Mine.dsk".into());
        assert!(
            has(&p, Severity::Warn, "floppy drive (SWIM3) is not emulated"),
            "{id}"
        );
    }
}
