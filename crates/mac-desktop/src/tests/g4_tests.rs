use crate::*;

/// A blank 128 GB sparse disk (Drives > Create > 128 GB) goes on the
/// G4's ATA bus at its full size through the app's builder.
#[test]
fn the_g4_takes_a_128_gb_disk() {
    let mut p = presets::PRESETS
        .iter()
        .find(|m| m.id == "g4-sawtooth-450")
        .expect("preset")
        .profile();
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing G4 boot ROM");
        return;
    }
    let dir_scratch = mac_core::fixtures::ScratchDir::new("g4-128gb");
    let dir = dir_scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let image = dir.join("blank.hda");
    let size = mac_core::sparse::MAX_SIZE;
    assert_eq!(size, 128 << 30);
    drop(mac_core::sparse::SparseImage::create(&image, size).unwrap());
    p.scsi_hd = Some(image.to_string_lossy().into_owned());
    let (mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let Mac::G4(g4) = &mac else {
        panic!("not the G4");
    };
    let drive = g4.g4.bus.keylargo.ata[0].drive(0).expect("the disk");
    assert_eq!(drive.blocks(), 1 << 28);
    drop(mac);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A USB card in `[slots.pci]` goes into its slot at start-up with the
/// `nvramrc` line that has Open Firmware probe the slots; without the
/// card the line is gone again. (Built only: the boot is
/// `ppc-g4`'s `a_usb_mouse_on_a_pci_card_moves_the_pointer`.)
#[test]
fn a_pci_card_in_the_profile_goes_into_the_g4_with_its_probe_line() {
    let mut p = presets::PRESETS
        .iter()
        .find(|m| m.id == "g4-sawtooth-450")
        .expect("preset")
        .profile();
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing G4 boot ROM");
        return;
    }
    p.slots.pci.insert("3".into(), "usb".into());
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let Mac::G4(g4) = &mut mac else {
        panic!("not the G4");
    };
    assert!(g4.g4.pci_card("3").is_some_and(|c| c.name() == "usb"));
    assert!(g4.g4.pci_card("2").is_none());
    let script = |nv: &[u8]| {
        ppc_g4::nvram::variables(nv)
            .into_iter()
            .find(|(k, _)| k == "nvramrc")
            .map(|(_, v)| v)
            .unwrap_or_default()
    };
    let image = g4.nvram_image();
    assert!(script(&image).contains(ppc_g4::nvram::PROBE_SCRIPT));
    // The same NVRAM in a machine without the card loses the line.
    let mut bare = ppc_g4::Sawtooth::new(64);
    assert!(bare.load_rom(&std::fs::read(p.rom_path()).unwrap()));
    assert!(bare.load_nvram_image(&image));
    assert!(bare.sync_slot_probe());
    assert!(!script(&bare.nvram_image()).contains(ppc_g4::nvram::PROBE_SCRIPT));
}

/// The start-up disk set to a disk on the 53C875 card goes into the
/// G4's NVRAM as `boot-device` (the card and disk by unit address);
/// Automatic leaves the NVRAM's own. Skipped without the boot ROM.
#[test]
fn the_g4_writes_the_profiles_start_up_disk_into_its_nvram() {
    let mut p = presets::PRESETS
        .iter()
        .find(|m| m.id == "g4-sawtooth-450")
        .expect("preset")
        .profile();
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing G4 boot ROM");
        return;
    }
    let boot = |mac: &Mac| {
        let Mac::G4(g4) = mac else {
            panic!("not the G4");
        };
        ppc_g4::nvram::variables(&g4.nvram_image())
            .into_iter()
            .find(|(k, _)| k == "boot-device")
            .map(|(_, v)| v)
    };
    let (mac, _media, _warn) = build_machine(&p).expect("builds");
    let own = boot(&mac);
    // The card with a ROM that fits (made up: the machine is only
    // built) and a disk at ID 0.
    let dir_scratch = mac_core::fixtures::ScratchDir::new("g4-boot");
    let dir = dir_scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let rom = dir.join("scsi.rom");
    std::fs::write(
        &rom,
        mac_core::pci_rom::build_open_firmware(0x1000, 0x000F, 0x01_0000, &[0], 0x800),
    )
    .unwrap();
    let disk = dir.join("disk.hda");
    drop(mac_core::sparse::SparseImage::create(&disk, 20 << 20).unwrap());
    p.slots.pci.insert("3".into(), "scsi-53c875".into());
    p.slots
        .pci_rom
        .insert("3".into(), rom.to_string_lossy().into_owned());
    p.slots
        .pci_scsi
        .entry("3".into())
        .or_default()
        .insert("0".into(), disk.to_string_lossy().into_owned());
    p.boot_device = "pci-scsi:3:0".into();
    let (mac, _media, _warn) = build_machine(&p).expect("builds");
    assert_eq!(
        boot(&mac).as_deref(),
        Some(r"/pci@f2000000/@13/@0:,\\:tbxi")
    );
    p.boot_device = "cd".into();
    let (mac, _media, _warn) = build_machine(&p).expect("builds");
    assert_eq!(boot(&mac).as_deref(), Some(r"cd:,\\:tbxi"));
    p.boot_device.clear();
    let (mac, _media, _warn) = build_machine(&p).expect("builds");
    assert_eq!(boot(&mac), own, "Automatic keeps the NVRAM's");
    drop(mac);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A Rage 128 PCI card in a slot is the machine's second screen (what
/// the app's second window shows): none without the card, no picture
/// before the card has a mode. Skipped without the boot ROM or the
/// card's ROM in `roms/PowerPC/expansion/`.
#[test]
fn a_pci_display_card_is_the_second_screen() {
    let mut p = presets::PRESETS
        .iter()
        .find(|m| m.id == "g4-sawtooth-450")
        .expect("preset")
        .profile();
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing G4 boot ROM");
        return;
    }
    let mut out = Vec::new();
    let (mac, _media, _warn) = build_machine(&p).expect("builds");
    assert_eq!(
        mac.second_screen(&mut out),
        None,
        "no card, no second screen"
    );
    let dir = config::repo_root()
        .join("roms")
        .join(mac_core::pci_rom::EXPANSION_DIR);
    let info = mac_devices::pci::Card::info("rage128-pci").expect("a card");
    if info.find_rom(&dir).is_none() {
        mac_core::fixtures::skip(
            "missing the expansion ROM for the rage128-pci card (roms/PowerPC/expansion)",
        );
        return;
    }
    p.slots.pci.insert("4".into(), "rage128-pci".into());
    let (mac, _media, _warn) = build_machine(&p).expect("builds");
    assert_eq!(
        mac.second_screen(&mut out),
        Some(None),
        "the card, no mode yet"
    );
}

/// The Anubus Virtual Display needs no ROM file: in a slot it is the
/// second screen, with the profile's start-up size (`anubus_size`, one
/// of its own added to the card's list) as the driver's default mode;
/// on a G4 without its AGP Rage 128 it is the main screen. Skipped
/// without the boot ROM.
#[test]
fn an_anubus_display_takes_the_profiles_start_up_size() {
    let mut p = presets::PRESETS
        .iter()
        .find(|m| m.id == "g4-sawtooth-450")
        .expect("preset")
        .profile();
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing G4 boot ROM");
        return;
    }
    p.slots.pci.insert("4".into(), "anubus-gfx".into());
    p.slots.anubus_size = "2560x1080".into();
    assert!(!crate::validate::blocked(&p));
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.iter().all(|w| !w.contains("PCI slot")), "{warn:?}");
    assert_eq!(
        mac.second_screen(&mut Vec::new()),
        Some(None),
        "the card, not yet opened"
    );
    let Mac::G4(g4) = &mut mac else {
        panic!("a G4");
    };
    let Some(mac_devices::pci::Card::Anubus(c)) = g4.g4.pci_card("4") else {
        panic!("the card");
    };
    assert_eq!(c.modes().last(), Some(&(2560, 1080)));
    assert_eq!(c.driver.preferred, Some((11, 130)));
    // A size that is none: said, and the card starts as it comes.
    p.slots.anubus_size = "wide".into();
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(
        warn.iter().any(|w| w.contains("starts at 640x480")),
        "{warn:?}"
    );
    let Mac::G4(g4) = &mut mac else {
        panic!("a G4");
    };
    let Some(mac_devices::pci::Card::Anubus(c)) = g4.g4.pci_card("4") else {
        panic!("the card");
    };
    assert_eq!((c.modes().len(), c.driver.preferred), (10, None));
    // Without the AGP Rage 128 it is the main window's screen.
    p.slots.anubus_size.clear();
    p.slots.agp_video = false;
    assert!(!crate::validate::blocked(&p));
    let (mac, _media, _) = build_machine(&p).expect("builds");
    assert_eq!(mac.second_screen(&mut Vec::new()), None, "no second window");
}

/// The Anubus Virtual Display's built-in 3D: a machine built from a
/// profile has the engine unless the profile turns it off or has a
/// 3dfx card, on the rasteriser the profile names; with its video on
/// its picture is the main window's, placed by the scale, and the
/// display's own comes back when it goes off. Skipped without the
/// boot ROM.
#[test]
fn an_anubus_displays_3d_engine_is_built_and_has_the_main_window() {
    use mac_devices::pci::{Card, PciCard};
    use mac_devices::voodoo2::raster::RasterBackend;
    use mac_devices::voodoo2::reg;
    let mut p = presets::PRESETS
        .iter()
        .find(|m| m.id == "g4-sawtooth-450")
        .expect("preset")
        .profile();
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing G4 boot ROM");
        return;
    }
    fn card(mac: &mut Mac) -> &mut mac_devices::anubus_gfx::AnubusGfx {
        let Mac::G4(g4) = mac else {
            panic!("a G4");
        };
        match g4.g4.pci_card("2") {
            Some(Card::Anubus(c)) => c,
            _ => panic!("the card"),
        }
    }
    p.slots.agp_video = false;
    p.slots.pci.insert("2".into(), "anubus-gfx".into());
    p.slots.anubus_size = "5120x1440".into();
    // Turned off, or beside a 3dfx card: no engine.
    p.slots.anubus_3d = false;
    let (mut mac, _media, _) = build_machine(&p).expect("builds");
    assert!(card(&mut mac).engine().is_none());
    assert!(mac.voodoo2_status().is_empty());
    p.slots.anubus_3d = true;
    p.slots.pci.insert("3".into(), "voodoo2".into());
    let (mut mac, _media, _) = build_machine(&p).expect("builds");
    assert!(card(&mut mac).engine().is_none(), "the Voodoo2 does the 3D");
    assert_eq!(mac.voodoo2_status().len(), 1);
    p.slots.pci.remove("3");
    // A pair when the profile says: a third PCI function.
    {
        use mac_devices::pci::PciCard;
        let (mut mac, _media, _) = build_machine(&p).expect("builds");
        assert!(!card(&mut mac).pair_3d());
        assert_eq!(card(&mut mac).functions(), 2);
        p.slots.anubus_3d_pair = true;
        let (mut mac, _media, _) = build_machine(&p).expect("builds");
        assert!(card(&mut mac).pair_3d());
        assert_eq!(card(&mut mac).functions(), 3);
        p.slots.anubus_3d_pair = false;
    }
    // By default: the engine, listed with the 3D engines of the
    // machine under the card's slot, on the rasteriser asked for (or
    // on the CPU, saying why).
    p.slots.voodoo2_raster = config::voodoo2_raster_setting(RasterBackend::GpuCompute);
    assert!(!crate::validate::blocked(&p));
    let (mut mac, _media, _) = build_machine(&p).expect("builds");
    let status = mac.voodoo2_status();
    assert_eq!(status.len(), 1);
    assert_eq!(status[0].slot, "2");
    assert!(
        status[0].backend == RasterBackend::GpuCompute || status[0].note.is_some(),
        "{:?}",
        status[0].note
    );
    assert!(!mac.has_second_screen(), "one card, one window");
    // The display on at 5120x1440: the main window's picture.
    let c = card(&mut mac);
    assert!(c.set_mode(mac_devices::anubus_gfx::Mode {
        width: 5120,
        height: 1440,
        format: mac_devices::anubus_gfx::PixelFormat::Xrgb8888,
    }));
    c.set_enabled(true);
    mac.step_frame();
    assert_eq!(mac.screen_size(), (5120, 1440));
    let mut seen = u64::MAX;
    mac.picture_change(&mut seen);
    mac.step_frame();
    assert_eq!(
        mac.picture_change(&mut seen),
        mac_devices::pci::PictureChange::Same,
        "an idle desktop is not sent again"
    );
    // A game turns the engine's video on at 640x480 and fills its
    // screen: that is the picture now, in the middle of a 5120x1440
    // window at three times its size.
    let c = card(&mut mac);
    c.function_mut(1).expect("the 3D function").write(0x40, 1);
    let mut w = |i: usize, v: u32| c.write(8, (i * 4) as u32, v, !0, &mut []);
    w(reg::FBI_INIT0, 1);
    w(reg::VIDEO_DIMENSIONS, 480 << 16 | 640);
    w(reg::CLIP_LEFT_RIGHT, 640);
    w(reg::CLIP_LOWY_HIGHY, 480);
    w(reg::COLOR1, 0x00FF_0000);
    w(reg::FBZ_MODE, 1 << 14 | 0x200 | 0x400);
    w(reg::FASTFILL_CMD, 0);
    w(reg::SWAPBUFFER_CMD, 1);
    mac.step_frame();
    assert_eq!(mac.screen_size(), (640, 480));
    let fb = mac.framebuffer();
    assert_eq!((fb.width, fb.height), (640, 480));
    assert_eq!(fb.data[..4], [0, 0, 0xFF, 0], "red, as XRGB bytes");
    for scale in [Scale::Fit, Scale::Integer] {
        let r = crate::viewport::picture(scale, 5120, 1440, 0, 640, 480);
        assert_eq!((r.x, r.y, r.w, r.h), (1600, 0, 1920, 1440), "{scale:?}");
    }
    for scale in [Scale::Stretch, Scale::Desktop] {
        let r = crate::viewport::picture(scale, 5120, 1440, 0, 640, 480);
        assert_eq!((r.x, r.y, r.w, r.h), (0, 0, 5120, 1440), "{scale:?}");
    }
    let r = crate::viewport::picture(Scale::X1, 640, 480, 0, 640, 480);
    assert_eq!((r.x, r.y, r.w, r.h), (0, 0, 640, 480), "1:1");
    // The game leaves: the desktop again, sent whole.
    card(&mut mac).write(8, (reg::FBI_INIT0 * 4) as u32, 0, !0, &mut []);
    mac.step_frame();
    assert_eq!(mac.screen_size(), (5120, 1440));
    assert_eq!(
        mac.picture_change(&mut seen),
        mac_devices::pci::PictureChange::All
    );
}

/// A Voodoo2 with its video output on has the main window (its
/// pass-through takes the monitor over): the machine's frame is the
/// card's front buffer, and the display card's again once the output
/// goes off. On each rasteriser the profile can choose
/// (`voodoo2_raster`): the card draws with it, or says why not.
/// Skipped without the G4 boot ROM.
#[test]
fn a_voodoo2_takes_the_main_screen_while_its_output_is_on() {
    use mac_devices::voodoo2::raster::RasterBackend;
    let mut p = presets::PRESETS
        .iter()
        .find(|m| m.id == "g4-sawtooth-450")
        .expect("preset")
        .profile();
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing G4 boot ROM");
        return;
    }
    p.slots.pci.insert("2".into(), "voodoo2".into());
    for b in RasterBackend::ALL {
        p.slots.voodoo2_raster = config::voodoo2_raster_setting(b);
        let (mut mac, _media, _warn) = build_machine(&p).expect("builds");
        let status = mac.voodoo2_status();
        assert_eq!(status.len(), 1, "one Voodoo2");
        assert_eq!(status[0].slot, "2");
        if RasterBackend::from_env().is_none() {
            assert!(
                status[0].backend == b || status[0].note.is_some(),
                "{b:?}: {status:?}"
            );
        }
        voodoo2_takes_the_screen(&mut mac);
        // Switched while it runs, to the reference.
        mac.set_voodoo2_raster(RasterBackend::Cpu);
        assert_eq!(mac.voodoo2_status()[0].backend, RasterBackend::Cpu);
        voodoo2_takes_the_screen(&mut mac);
    }
}

/// The profile's 3dfx rasteriser (`voodoo2_raster`) reaches a
/// Voodoo4's and a Voodoo5's 3D engine: each draws with it or says why
/// not, shows on the Expansion Slots page under its slot, and switches
/// back to the reference while the Mac runs. Skipped without the G4
/// boot ROM.
#[test]
fn a_voodoo4_or_5_takes_the_profiles_rasteriser() {
    use mac_devices::voodoo2::raster::RasterBackend;
    let mut p = presets::PRESETS
        .iter()
        .find(|m| m.id == "g4-sawtooth-450")
        .expect("preset")
        .profile();
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing G4 boot ROM");
        return;
    }
    for card in ["voodoo4", "voodoo5"] {
        p.slots.pci.clear();
        p.slots.pci.insert("2".into(), card.into());
        for b in RasterBackend::ALL {
            p.slots.voodoo2_raster = config::voodoo2_raster_setting(b);
            let (mut mac, _media, _warn) = build_machine(&p).expect("builds");
            let status = mac.voodoo2_status();
            assert_eq!(status.len(), 1, "{card}: one 3D engine");
            assert_eq!(status[0].slot, "2");
            if RasterBackend::from_env().is_none() {
                assert!(
                    status[0].backend == b || status[0].note.is_some(),
                    "{card} {b:?}: {status:?}"
                );
            }
            mac.step_frame();
            mac.set_voodoo2_raster(RasterBackend::Cpu);
            let now = &mac.voodoo2_status()[0];
            assert_eq!((now.backend, &now.note), (RasterBackend::Cpu, &None));
            mac.step_frame();
        }
    }
}

fn voodoo2_takes_the_screen(mac: &mut Mac) {
    use mac_devices::pci::PciCard;
    use mac_devices::voodoo2::reg;
    mac.step_frame();
    let main = mac.screen_size();
    let set = |mac: &mut Mac, i: usize, v: u32| {
        let Mac::G4(g4) = mac else { panic!("the G4") };
        let Some(mac_devices::pci::Card::Voodoo2(v2)) = g4.g4.pci_card("2") else {
            panic!("the card");
        };
        v2.config_mut().cfg[0x40] = 1;
        v2.write(0, (i * 4) as u32, v, !0, &mut []);
    };
    // 640x480, red over the front buffer, the output on.
    set(mac, reg::VIDEO_DIMENSIONS, 480 << 16 | 640);
    set(mac, reg::CLIP_LEFT_RIGHT, 640);
    set(mac, reg::CLIP_LOWY_HIGHY, 480);
    set(mac, reg::COLOR1, 0x00FF_0000);
    set(mac, reg::FBZ_MODE, 0x200);
    set(mac, reg::FASTFILL_CMD, 0);
    set(mac, reg::FBI_INIT0, 1);
    mac.step_frame();
    assert_eq!(mac.screen_size(), (640, 480));
    let fb = mac.framebuffer();
    assert_eq!(
        &fb.data[..4],
        &[0x00, 0x00, 0xFF, 0x00],
        "red (xRGB, little-endian)"
    );
    set(mac, reg::FBI_INIT0, 0);
    mac.step_frame();
    assert_eq!(mac.screen_size(), main, "the display card's again");
}

/// A Rage 128 PCI card in the profile gets its ROM from
/// `roms/PowerPC/expansion/` by itself (skipped without one there).
#[test]
fn a_rom_backed_card_finds_its_rom_in_the_expansion_folder() {
    let mut p = presets::PRESETS
        .iter()
        .find(|m| m.id == "g4-sawtooth-450")
        .expect("preset")
        .profile();
    let dir = config::repo_root()
        .join("roms")
        .join(mac_core::pci_rom::EXPANSION_DIR);
    let info = mac_devices::pci::Card::info("rage128-pci").unwrap();
    if !p.rom_path().is_file() || info.find_rom(&dir).is_none() {
        mac_core::fixtures::skip("missing G4 boot ROM or a Rage 128 Mac card ROM");
        return;
    }
    p.slots.pci.insert("4".into(), "rage128-pci".into());
    assert!(!validate::blocked(&p), "{:?}", validate::check(&p));
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let Mac::G4(g4) = &mut mac else {
        panic!("not the G4");
    };
    let p = g4.g4.bus.bridges[1]
        .slots
        .cards
        .iter()
        .find(|c| c.dev == 0x1A)
        .unwrap();
    assert!(p.rom.as_ref().is_some_and(|r| r.len() >= 0x8000));
}

/// The seeded G4/450 preset builds through the same path as the app,
/// with the real boot ROM and the Mac OS 9.2.2 CD at SCSI ID 3 (the
/// ATAPI drive), and reaches the Finder; the USB keyboard opens a
/// window (skipped without the files and in debug builds).
#[test]
fn the_g4_preset_starts_mac_os_9_2_2_from_a_cd_to_the_finder() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = presets::PRESETS
        .iter()
        .find(|m| m.id == "g4-sawtooth-450")
        .expect("preset")
        .profile();
    let cd = mac_core::fixtures::locate(config::resolve(
        "disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso",
    ));
    if !p.rom_path().is_file() || !cd.is_file() {
        mac_core::fixtures::skip("missing G4 boot ROM or Mac OS 9.2.2 CD image");
        return;
    }
    p.set_scsi_cd(3, Some(cd.to_string_lossy().into_owned()));
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let Mac::G4(g4) = &mac else {
        panic!("not the G4");
    };
    assert_eq!(g4.g4.cpu_mhz(), 450);
    assert_eq!(g4.g4.bus.ram.len(), 128 << 20);
    // 40 guest seconds to the desktop at 100 MIPS (about 2,400 frames).
    let mut frames = 0;
    while !mac.finder_running() {
        assert!(frames < 6000, "no desktop after {frames} frames");
        mac.step_frame();
        frames += 1;
    }
    assert_eq!(mac.screen_size(), (800, 600));
    // "Ut" then Command-O in the CD's window: Utilities opens.
    let before = mac.framebuffer().data.to_vec();
    for (code, down) in [(0x20, true), (0x20, false), (0x11, true), (0x11, false)] {
        mac.key_event(code, down);
        for _ in 0..5 {
            mac.step_frame();
        }
    }
    for _ in 0..60 {
        mac.step_frame();
    }
    mac.key_event(0x37, true);
    mac.key_event(0x1F, true);
    mac.key_event(0x1F, false);
    mac.key_event(0x37, false);
    for _ in 0..240 {
        mac.step_frame();
    }
    let after = mac.framebuffer().data;
    let changed = before
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        changed > 20_000,
        "a window opened ({changed} pixels changed)"
    );
    assert!(mac.fault().is_none());
}
