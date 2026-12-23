use crate::*;

fn profile() -> Profile {
    config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "g3bw.toml")
        .expect("a Blue and White G3 profile")
        .1
}

/// The seeded profile: 128 MB, the Rage 128 card in the 66 MHz slot as
/// its display, Open Firmware paths for the start-up disk.
#[test]
fn the_blue_and_white_g3_profile_is_seeded_and_valid() {
    let p = profile();
    assert!(p.is_g3() && p.is_g3bw() && !p.is_g4());
    assert_eq!(p.ram_kb, 131_072);
    assert_eq!(
        p.slots.pci.get("J12").map(String::as_str),
        Some("rage128-pci")
    );
    assert!(!config::own_video(&p) && !config::g3_onboard_video(&p));
    assert!(p.network.ethernet, "built-in Ethernet with the NAT");
    let l = validate::limits("g3bw");
    assert_eq!(l.pci_slots, ["J12", "J11", "J10", "J9"]);
    assert_eq!(
        l.pci_slots,
        ppc_g3::pci_slots(ppc_g3::Board::Yosemite)
            .iter()
            .map(|s| s.name)
            .collect::<Vec<_>>()
    );
    assert!(l.ram_kb.contains(&p.ram_kb) && !l.ram_kb.contains(&32768));
    assert!(config::g3_nvram_path_for("g3bw").ends_with("nvram-g3bw.bin"));
    assert_ne!(config::g3_nvram_path_for("g3bw"), config::g3_nvram_path());
    assert_eq!(
        config::g3_nvram_path_for("g3beige"),
        config::g3_nvram_path()
    );
    assert_eq!(
        mac_core::rom_db::primary_for("g3bw").and_then(|e| e.crc32),
        Some(0x35C1_363F)
    );
    // Open Firmware starts this machine: the choice is a path, the
    // hard disk on the Ultra ATA controller or the CD-ROM drive, the
    // master on the built-in ATA bus.
    use ppc_g3::yosemite::{BOOT_MASTER, BOOT_ULTRA};
    let path = |p: &Profile| config::boot_device_path(p);
    assert_eq!(path(&p).as_deref(), Some(BOOT_MASTER), "no disk: the CD");
    let mut q = p.clone();
    q.scsi_hd = Some("disk.hda".into());
    assert_eq!(path(&q).as_deref(), Some(BOOT_ULTRA));
    q.boot_device = "cd".into();
    assert_eq!(path(&q).as_deref(), Some(BOOT_MASTER));
    q.boot_device = "enet:0".into();
    assert_eq!(path(&q).as_deref(), Some("enet:0"));
    // Without a display card the machine has no screen: blocked.
    let mut blind = p.clone();
    blind.slots.pci.clear();
    assert!(validate::blocked(&blind));
    // A second hard disk is the Ultra ATA controller's slave: no
    // remark about it.
    let mut two = p.clone();
    two.scsi_hd2 = Some("b.hda".into());
    assert!(!validate::check(&two)
        .iter()
        .any(|i| i.text.contains("Ultra ATA") || i.text.contains("ID 1")));
    // A Beige G3 slot name is not one of this machine's.
    let mut wrong = p.clone();
    wrong.slots.pci.insert("A1".into(), "usb".into());
    assert!(!validate::check(&wrong).is_empty());
}

/// The preset (`presets::PRESETS`, seeded as `g3-blue-white.toml` and
/// listed on F12 > Configurations): it is the model's profile under the
/// preset's name, it survives being written and read as TOML, and
/// choosing it is choosing a machine that may start.
#[test]
fn the_blue_and_white_g3_preset_is_seeded_round_trips_and_may_start() {
    let seeded = config::default_profiles();
    let (_, p) = seeded
        .iter()
        .find(|(f, _)| *f == "g3-blue-white.toml")
        .expect("the preset's profile is seeded");
    let preset = presets::PRESETS
        .iter()
        .find(|m| m.id == "g3-blue-white")
        .expect("the preset");
    assert_eq!(*p, preset.profile());
    assert_eq!(p.name, preset.name);
    assert!(preset.available() && p.is_g3bw());
    assert_eq!((p.ram_kb, preset.hw.screen), (131_072, (640, 480, 8)));
    // The only difference from the model's own profile is the name.
    let mut plain = profile();
    plain.name = p.name.clone();
    assert_eq!(*p, plain);
    // The first G3 preset is still the Beige one (other tests and the
    // list's order rely on it).
    let first = presets::PRESETS.iter().find(|m| m.id.starts_with("g3"));
    assert_eq!(first.map(|m| m.model), Some("g3beige"));
    // Written to a file and read back, as the Configurations page does.
    let dir = mac_core::fixtures::ScratchDir::new("g3bw-preset");
    let file = dir.join("g3-blue-white.toml");
    config::save(&file, p).expect("saved");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("model = \"g3bw\""), "{text}");
    assert!(text.contains("J12 = \"rage128-pci\""), "{text}");
    let back = config::load(&file).expect("loaded");
    assert_eq!(back, *p);
    let blockers = validate::config_blockers(&back);
    assert!(blockers.is_empty(), "{blockers:?}");
    assert_eq!(
        config::boot_device_path(&back).as_deref(),
        Some(ppc_g3::yosemite::BOOT_MASTER)
    );
}

/// The machine is built on the Yosemite board: a 1 MB ROM, the hard
/// disk as the Ultra ATA controller's master and the CD-ROM drive as
/// the built-in ATA bus's, the card in `J12` as the picture.
#[test]
fn the_blue_and_white_g3_builds_on_its_own_board() {
    let dir = config::resolve("roms").join(mac_core::pci_rom::EXPANSION_DIR);
    let info = mac_devices::pci::Card::info("rage128-pci").expect("a card");
    if info.find_rom(&dir).is_none() {
        mac_core::fixtures::skip(
            "missing the expansion ROM for the rage128-pci card (roms/PowerPC/expansion)",
        );
        return;
    }
    let scratch = mac_core::fixtures::ScratchDir::new("g3bw-desktop-build");
    let rom = scratch.join("boot.rom");
    std::fs::write(&rom, vec![0u8; ppc_g3::yosemite::ROM_SIZE]).unwrap();
    let hd = scratch.join("disk.hda");
    std::fs::write(&hd, vec![0x11u8; 64 * 512]).unwrap();
    let cd = scratch.join("disc.iso");
    std::fs::write(&cd, vec![0u8; 16 * 2048]).unwrap();
    let mut p = profile();
    p.rom = Some(rom.to_string_lossy().into_owned());
    p.scsi_hd = Some(hd.to_string_lossy().into_owned());
    p.set_scsi_cd(3, Some(cd.to_string_lossy().into_owned()));
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    assert_eq!(media.hd.len(), 1);
    let Mac::G3(g) = &mac else {
        panic!("not a G3");
    };
    assert_eq!(g.g3.bus.board, ppc_g3::Board::Yosemite);
    assert!(g.card_is_main_screen() && g.has_disc());
    assert!(g.disks_on_ultra_ata());
    let kind = |cell: usize, unit: usize| {
        let bus = g.g3.bus.ata_bus(cell).expect("the bus");
        bus.drives[unit].as_ref().map(|d| d.kind)
    };
    use mac_devices::ata::Kind;
    assert_eq!(kind(ppc_g3::ULTRA_ATA_CELL, 0), Some(Kind::Disk));
    assert_eq!(kind(ppc_g3::ULTRA_ATA_CELL, 1), None);
    assert_eq!(kind(0, 0), Some(Kind::CdRom));
    assert_eq!(kind(0, 1), None);
    assert!(g.g3.bus.ata[1].drives.iter().all(Option::is_none));
    assert!(g.disk_data(0).is_some_and(|d| d[0] == 0x11));
    assert_eq!(
        ppc_g3::nvram_chrp::variables(&g.g3.bus.nvram)
            .iter()
            .find(|(k, _)| k == "boot-device")
            .map(|(_, v)| v.as_str()),
        Some(ppc_g3::yosemite::BOOT_ULTRA)
    );
    // A 4 MB ROM is the Beige G3's; 32 MB is not offered here.
    let beige = scratch.join("beige.rom");
    std::fs::write(&beige, vec![0u8; 0x40_0000]).unwrap();
    let mut q = p.clone();
    q.rom = Some(beige.to_string_lossy().into_owned());
    let err = build_machine(&q).err().expect("refused");
    assert!(err.contains("1 MB boot ROM"), "{err}");
    let mut q = p.clone();
    q.ram_kb = 32768;
    assert!(build_machine(&q).is_err());
}

/// Mac OS 9.2.2 starts from the profile's hard disk to the Finder, on
/// the Rage 128 card. Needs the boot ROM (the image out of Apple's
/// firmware update, see `mac_core::fw_update`), the card's ROM and the
/// disk; skipped without them and in debug builds.
#[test]
fn the_blue_and_white_g3_profile_starts_mac_os_9_from_its_disk() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let rom = mac_core::fixtures::locate(config::resolve(
        "roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom",
    ));
    let disk = mac_core::fixtures::locate(config::resolve("disks/G4_9.2.2_Sparse_2047MB_ID0.hda"));
    let dir = config::resolve("roms").join(mac_core::pci_rom::EXPANSION_DIR);
    let info = mac_devices::pci::Card::info("rage128-pci").expect("a card");
    if !rom.is_file() || !disk.is_file() || info.find_rom(&dir).is_none() {
        mac_core::fixtures::skip(
            "missing Blue and White G3 boot ROM, Mac OS 9.2.2 disk or Rage 128 card ROM",
        );
        return;
    }
    // A copy: starting the system writes to its disk.
    let scratch = mac_core::fixtures::ScratchDir::new("g3bw-desktop");
    let copy = scratch.join("disk.hda");
    mac_core::fixtures::copy(&disk, &copy).expect("copy the disk");
    let mut p = profile();
    p.rom = Some(rom.to_string_lossy().into_owned());
    p.scsi_hd = Some(copy.to_string_lossy().into_owned());
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut frames = 0;
    while frames < 20_000 && !mac.finder_running() {
        mac.step_frame();
        frames += 1;
    }
    eprintln!("Blue and White G3 (desktop): Finder after {frames} frames");
    assert!(mac.finder_running(), "no Finder after {frames} frames");
    assert_eq!(mac.screen_size(), (640, 480));
    assert!(mac.fault().is_none());
}

fn g4_profile() -> Profile {
    config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "g4yikes.toml")
        .expect("a Power Mac G4 (PCI Graphics) profile")
        .1
}

/// The Power Mac G4 (PCI Graphics): a model and a preset of its own on
/// the Blue and White G3's board and boot ROM, which the ROM registry
/// lists for it; its NVRAM in its own file.
#[test]
fn the_power_mac_g4_pci_profile_and_preset_are_seeded_and_valid() {
    let p = g4_profile();
    assert!(p.is_g3() && p.is_g3bw() && p.is_g4_pci() && !p.is_g4());
    assert!(!profile().is_g4_pci());
    assert_eq!(p.ram_kb, 131_072);
    assert_eq!(
        p.slots.pci.get("J12").map(String::as_str),
        Some("rage128-pci")
    );
    assert_eq!(p.rom, profile().rom, "the Blue and White G3's boot ROM");
    let blockers = validate::config_blockers(&p);
    assert!(blockers.is_empty(), "{blockers:?}");
    let info = config::model_info("g4yikes").expect("a model");
    assert_eq!(
        (info.name, info.cpu, info.available),
        ("Power Macintosh G4 (PCI Graphics)", "7400", true)
    );
    let e = mac_core::rom_db::primary_for("g4yikes").expect("a ROM for it");
    assert_eq!(e.crc32, Some(0x35C1_363F));
    assert!(e.models.contains(&"g3bw"));
    assert_eq!(
        config::g3_nvram_path_for("g4yikes"),
        config::pram_dir().join("nvram-g4yikes.bin")
    );
    assert_ne!(
        config::g3_nvram_path_for("g4yikes"),
        config::g3_nvram_path_for("g3bw")
    );
    assert_eq!(
        validate::limits("g4yikes").ram_kb,
        validate::limits("g3bw").ram_kb
    );
    assert_eq!(
        config::boot_device_path(&p).as_deref(),
        Some(ppc_g3::yosemite::BOOT_MASTER),
        "no disk: the CD"
    );
    let preset = presets::PRESETS
        .iter()
        .find(|p| p.id == "g4-pci")
        .expect("the preset");
    assert_eq!((preset.model, preset.hw.cpu), ("g4yikes", "7400"));
    let q = preset.profile();
    assert!(q.is_g4_pci());
    let blockers = validate::config_blockers(&q);
    assert!(blockers.is_empty(), "{blockers:?}");
    assert!(config::default_profiles()
        .iter()
        .any(|(f, _)| *f == "g4-pci.toml"));
}

/// It is built with a 7400 on the Yosemite board, the disks where the
/// Blue and White has them.
#[test]
fn the_power_mac_g4_pci_builds_with_a_7400() {
    let dir = config::resolve("roms").join(mac_core::pci_rom::EXPANSION_DIR);
    let info = mac_devices::pci::Card::info("rage128-pci").expect("a card");
    if info.find_rom(&dir).is_none() {
        mac_core::fixtures::skip(
            "missing the expansion ROM for the rage128-pci card (roms/PowerPC/expansion)",
        );
        return;
    }
    let scratch = mac_core::fixtures::ScratchDir::new("g4pci-desktop-build");
    let rom = scratch.join("boot.rom");
    std::fs::write(&rom, vec![0u8; ppc_g3::yosemite::ROM_SIZE]).unwrap();
    let hd = scratch.join("disk.hda");
    std::fs::write(&hd, vec![0x11u8; 64 * 512]).unwrap();
    let mut p = g4_profile();
    p.rom = Some(rom.to_string_lossy().into_owned());
    p.scsi_hd = Some(hd.to_string_lossy().into_owned());
    let (mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let Mac::G3(g) = &mac else {
        panic!("not a ppc-g3 machine");
    };
    assert!(g.g3.is_g4());
    assert_eq!(g.g3.bus.board, ppc_g3::Board::Yosemite);
    assert!(g.card_is_main_screen() && g.disks_on_ultra_ata());
    // (A blank image has no processor test to widen: NVRAM holds the
    // start-up disk alone.)
    let vars = ppc_g3::nvram_chrp::variables(&g.g3.bus.nvram);
    let get = |k: &str| vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(get("boot-device"), Some(ppc_g3::yosemite::BOOT_ULTRA));
    assert_eq!(get("nvramrc"), None);
    // The same profile as a Blue and White has a 750.
    let mut q = p.clone();
    q.model = "g3bw".into();
    let (mac, _, _) = build_machine(&q).expect("builds");
    let Mac::G3(g) = &mac else {
        panic!("not a ppc-g3 machine");
    };
    assert!(!g.g3.is_g4());
    let mut q = p.clone();
    q.ram_kb = 32768;
    let err = build_machine(&q).err().expect("refused");
    assert!(err.contains("G4 (PCI Graphics) RAM"), "{err}");
}

/// Mac OS 9.2.2 starts through the Power Mac G4 (PCI Graphics)
/// profile at the app's speed, on the Blue and White G3's boot ROM
/// let onto the 7400 and named `PowerMac1,2` by `nvramrc`. Needs the
/// same files as the Blue and White's test.
#[test]
fn the_power_mac_g4_pci_profile_starts_mac_os_9_from_its_disk() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let rom = mac_core::fixtures::locate(config::resolve(
        "roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom",
    ));
    let disk = mac_core::fixtures::locate(config::resolve("disks/G4_9.2.2_Sparse_2047MB_ID0.hda"));
    let dir = config::resolve("roms").join(mac_core::pci_rom::EXPANSION_DIR);
    let info = mac_devices::pci::Card::info("rage128-pci").expect("a card");
    if !rom.is_file() || !disk.is_file() || info.find_rom(&dir).is_none() {
        mac_core::fixtures::skip(
            "missing Blue and White G3 boot ROM, Mac OS 9.2.2 disk or Rage 128 card ROM",
        );
        return;
    }
    let scratch = mac_core::fixtures::ScratchDir::new("g4pci-desktop");
    let copy = scratch.join("disk.hda");
    mac_core::fixtures::copy(&disk, &copy).expect("copy the disk");
    let mut p = g4_profile();
    p.rom = Some(rom.to_string_lossy().into_owned());
    p.scsi_hd = Some(copy.to_string_lossy().into_owned());
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    {
        let Mac::G3(g) = &mac else {
            panic!("not a ppc-g3 machine");
        };
        assert!(g.g3.is_g4());
        let vars = ppc_g3::nvram_chrp::variables(&g.g3.bus.nvram);
        assert!(vars
            .iter()
            .any(|(k, v)| k == "nvramrc" && v.contains(ppc_g3::yosemite::G4_MODEL)));
    }
    let mut frames = 0;
    while frames < 20_000 && !mac.finder_running() {
        mac.step_frame();
        frames += 1;
    }
    eprintln!("Power Mac G4 (PCI Graphics, desktop): Finder after {frames} frames");
    assert!(mac.finder_running(), "no Finder after {frames} frames");
    assert!(mac.fault().is_none());
}
