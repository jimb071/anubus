use crate::*;

/// The 8500 from its default profile, on a blank 4 MB ROM (no Apple
/// files): disks on both buses by ID, the empty CD-ROM drive at ID 3,
/// the start-up disk in the extended PRAM, and the ROM, RAM and
/// monitor checked.
#[test]
fn the_8500_builds_with_disks_on_both_buses() {
    let dir = mac_core::fixtures::ScratchDir::new("pm8500-build");
    let rom = dir.join("blank.rom");
    std::fs::write(&rom, vec![0u8; ppc_tnt::ROM_SIZE]).unwrap();
    let disk = |name: &str| {
        // (A driver descriptor map's signature: a partitioned disk.)
        let mut image = vec![0u8; 1 << 20];
        image[..2].copy_from_slice(b"ER");
        let path = dir.join(name);
        std::fs::write(&path, image).unwrap();
        path.to_string_lossy().into_owned()
    };
    let mut p = crate::defaults::default_profile("pm8500", &Default::default()).unwrap();
    assert_eq!((p.ram_kb, p.video.width, p.video.height), (65536, 640, 480));
    p.rom = Some(rom.to_string_lossy().into_owned());
    p.scsi_hd = Some(disk("boot.hda"));
    p.set_scsi_disk(2, Some(disk("ext.hda")));
    p.scsi_external = [2].into();
    p.startup_scsi_id = Some(0);
    p.network.ethernet = false;
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    let Mac::Tnt(m) = &mut mac else {
        panic!("not the 8500");
    };
    let bus = &m.pm.bus;
    assert!(bus.internal.has_target(0), "{warn:?}");
    assert!(bus.internal.is_cdrom(3));
    assert!(!bus.internal.has_target(2));
    assert!(bus.external.has_target(2));
    assert_eq!(
        bus.startup_record,
        Some(mac_devices::rtc::startup_record_for_scsi_bus(0, 0))
    );
    assert_eq!(mac.screen_size(), (640, 480));
    assert!(!mac.has_floppy());
    assert_eq!(mac.audio_channels(), 2);
    // The other two monitors and the 4 MB of video RAM.
    p.video.vram_kb = 4096;
    for (w, h) in [(832, 624), (512, 384)] {
        (p.video.width, p.video.height) = (w, h);
        let (mac, _, _) = build_machine(&p).expect("builds");
        let Mac::Tnt(m) = &mac else { panic!() };
        assert_eq!(
            Some(m.pm.bus.control.monitor),
            crate::pm8500::monitor_for(w, h)
        );
    }
    // What is refused: a ROM of another size, a RAM size the board
    // does not take, a monitor it has not.
    (p.video.width, p.video.height) = (640, 480);
    p.ram_kb = 24576;
    assert!(build_machine(&p).err().unwrap().contains("RAM"));
    p.ram_kb = 65536;
    p.video.width = 800;
    assert!(build_machine(&p).err().unwrap().contains("not 800x480"));
    p.video.width = 640;
    std::fs::write(&rom, vec![0u8; 0x10_0000]).unwrap();
    assert!(build_machine(&p).err().unwrap().contains("4 MB ROM"));
}

/// The 8500's default profile with its ROM (96CD923D) and a scratch
/// copy of the System 7.5.3 start-up volume (bare HFS, wrapped with the
/// SCSI driver at the build): the window title, the Finder at 640x480
/// with the empty CD-ROM drive at ID 3 on the internal bus, a picture
/// that is not black, Cuda polling the keyboard and mouse; then F5 and
/// F9 (the quick save and load) and the Finder still running after.
#[test]
fn the_8500_default_profile_boots_7_5_3_to_the_finder_and_quick_saves() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "pm8500.toml")
        .expect("seeded")
        .1;
    let hfv = config::resolve("disks/Macintosh/System Software/Startup Volumes/Startup 7.5.3.hfv");
    let driver = config::resolve("disks/apple_scsi_driver.bin");
    if !mac_core::fixtures::exists(p.rom_path())
        || !mac_core::fixtures::exists(&hfv)
        || !mac_core::fixtures::exists(&driver)
    {
        return;
    }
    let tmp = mac_core::fixtures::ScratchDir::new("pm8500-desktop");
    let system = tmp.join("Startup_7.5.3.hfv");
    mac_core::fixtures::copy(&hfv, &system).unwrap();
    p.rom = Some(
        mac_core::fixtures::locate(p.rom_path())
            .to_string_lossy()
            .into_owned(),
    );
    p.scsi_hd = Some(system.to_string_lossy().into_owned());
    p.scsi_driver = Some(
        mac_core::fixtures::locate(&driver)
            .to_string_lossy()
            .into_owned(),
    );
    p.name = format!("test-pm8500-{}", std::process::id());
    let (mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    let mut a = App::new(mac, media, p, None, false, "software".into(), None);
    assert!(
        a.title().contains(" — Power Macintosh 8500/120 — "),
        "{}",
        a.title()
    );
    let mut at = 0;
    while !a.mac.finder_running() {
        a.mac.step_frame();
        at += 1;
        assert!(at < 6000, "no Finder");
    }
    a.run_frames(300);
    let Mac::Tnt(m) = &mut a.mac else {
        panic!("not the 8500");
    };
    assert!(m.pm.bus.internal.is_cdrom(3), "the empty CD-ROM drive");
    assert!(m.pm.bus.cuda.autopoll, "Cuda polls the Apple Desktop Bus");
    assert_eq!(a.mac.screen_size(), (640, 480));
    let lit = |a: &App| {
        let f = a.mac.framebuffer();
        f.data.chunks(4).filter(|px| px[..3] != [0, 0, 0]).count()
    };
    assert!(lit(&a) > 640 * 480 / 2, "the desktop is drawn");
    a.quick_save();
    let saved = a.quick_path();
    assert!(saved.is_file(), "F5 wrote the state");
    a.run_frames(120);
    a.quick_load();
    assert!(a.stopped.is_none(), "{:?}", a.stopped);
    a.run_frames(120);
    assert!(a.mac.finder_running(), "the Finder after F9");
    assert!(lit(&a) > 640 * 480 / 2);
    let _ = std::fs::remove_file(saved);
    eprintln!("8500: the Finder at frame {at}");
}

/// The app keeps the 8500's NVRAM in `pram/nvram-pm8500.bin` between
/// sessions, and from the second start on its extended PRAM turns the ROM's
/// dynamic-recompilation 68k emulator on. That second start once ended in a
/// "bus error" (Cuda answered I2C probes of absent chips; see
/// docs/power-mac-8500.md). Two sessions here, each ended as quitting ends
/// it (`flush_media` writes the NVRAM file and the disk), the second built
/// from what the first wrote.
#[test]
fn the_8500_starts_again_with_the_nvram_its_last_session_kept() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let hfv = config::resolve("disks/Macintosh/System Software/Startup Volumes/Startup 7.5.3.hfv");
    let driver = config::resolve("disks/apple_scsi_driver.bin");
    let base = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "pm8500.toml")
        .expect("seeded")
        .1;
    if !mac_core::fixtures::exists(base.rom_path())
        || !mac_core::fixtures::exists(&hfv)
        || !mac_core::fixtures::exists(&driver)
    {
        return;
    }
    let tmp = mac_core::fixtures::ScratchDir::new("pm8500-two-sessions");
    let system = tmp.join("Startup_7.5.3.hfv");
    mac_core::fixtures::copy(&hfv, &system).unwrap();
    let nvram = config::pm8500_nvram_path();
    std::fs::create_dir_all(config::pram_dir()).unwrap();
    let _ = std::fs::remove_file(&nvram);
    // The PRAM is a window of the NVRAM with a file of its own, which any
    // 8500 test that ran before may have left.
    let _ = std::fs::remove_file(config::pram_path("pm8500"));
    for session in 1..=2 {
        let mut p = base.clone();
        p.rom = Some(
            mac_core::fixtures::locate(p.rom_path())
                .to_string_lossy()
                .into_owned(),
        );
        p.scsi_hd = Some(system.to_string_lossy().into_owned());
        p.scsi_driver = Some(
            mac_core::fixtures::locate(&driver)
                .to_string_lossy()
                .into_owned(),
        );
        p.name = format!("test-pm8500-sessions-{}", std::process::id());
        let (mac, media, warn) = build_machine(&p).expect("builds");
        assert!(warn.is_empty(), "{warn:?}");
        let mut a = App::new(mac, media, p, None, false, "software".into(), None);
        let dr_cache = {
            let Mac::Tnt(m) = &a.mac else {
                panic!("not the 8500");
            };
            m.pm.bus.nvram[0x13B1] >> 4
        };
        let mut at = 0;
        while !a.mac.finder_running() {
            a.mac.step_frame();
            at += 1;
            assert!(at < 6000, "session {session}: no Finder");
        }
        a.run_frames(300);
        let Mac::Tnt(m) = &a.mac else {
            panic!("not the 8500");
        };
        let ram = &m.pm.bus.ram;
        assert_eq!(
            u16::from_be_bytes([ram[0xAF0], ram[0xAF1]]),
            0,
            "session {session}: a system error (DSErrCode)"
        );
        if session == 1 {
            assert_eq!(dr_cache, 0, "the first session starts with no NVRAM");
        } else {
            assert_ne!(dr_cache, 0, "the second runs the DR emulator");
            assert_eq!(m.pm.bus.nvram[0x13B1] >> 4, 7, "with its 512 KB cache");
        }
        assert!(a.mac.finder_running(), "session {session}: the Finder");
        a.flush_media();
        assert!(nvram.is_file(), "session {session}: the NVRAM kept");
        eprintln!("8500 session {session}: the Finder at frame {at}");
    }
    let _ = std::fs::remove_file(&nvram);
}
