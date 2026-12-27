use crate::*;

/// The 6100, 7100 and 8100 from their default profiles, on a blank 4 MB ROM
/// (no Apple files): the disks on Curio's bus by ID, the empty CD-ROM
/// drive at ID 3, the start-up disk in Cuda's PRAM, the RAM in SIMMs
/// on top of the board's 8 MB, and the ROM, RAM and monitor checked.
#[test]
fn the_7100_and_8100_build_with_their_disks_on_their_buses() {
    let dir = mac_core::fixtures::ScratchDir::new("pdm-build");
    let rom = dir.join("blank.rom");
    let disk = |name: &str| {
        // (A driver descriptor map's signature: a partitioned disk.)
        let mut image = vec![0u8; 1 << 20];
        image[..2].copy_from_slice(b"ER");
        let path = dir.join(name);
        std::fs::write(&path, image).unwrap();
        path.to_string_lossy().into_owned()
    };
    for (id, model) in [
        ("pm6100", ppc_pdm::Model::Pm6100),
        ("pm7100", ppc_pdm::Model::Pm7100),
        ("pm8100", ppc_pdm::Model::Pm8100),
    ] {
        std::fs::write(&rom, vec![0u8; ppc_pdm::ROM_SIZE]).unwrap();
        let mut p = crate::defaults::default_profile(id, &Default::default()).unwrap();
        assert_eq!((p.ram_kb, p.video.width, p.video.height), (40960, 640, 480));
        p.rom = Some(rom.to_string_lossy().into_owned());
        p.scsi_hd = Some(disk("boot.hda"));
        p.set_scsi_disk(5, Some(disk("second.hda")));
        p.startup_scsi_id = Some(0);
        let (mut mac, _media, warn) = build_machine(&p).expect("builds");
        let Mac::Pdm(m) = &mut mac else {
            panic!("not a PDM Power Mac");
        };
        assert_eq!(m.pm.bus.model, model);
        assert_eq!(m.pm.bus.simm_bytes(), 32 << 20);
        // The 7100's one bus is Curio's; the 8100's disks and CD-ROM
        // drive go on its internal bus, Curio's being the external.
        let bus = &m.pm.bus;
        let (main, other) = if model == ppc_pdm::Model::Pm8100 {
            (&bus.targets2, &bus.targets)
        } else {
            (&bus.targets, &bus.targets2)
        };
        assert!(main.has_target(0), "{warn:?}");
        assert!(main.has_target(5));
        assert!(main.is_cdrom(3));
        assert!(!other.has_target(0) && !other.has_target(5));
        assert_eq!(
            bus.cuda.startup_record,
            Some(mac_devices::rtc::startup_record_for_scsi_bus(0, 0))
        );
        assert_eq!(mac.screen_size(), (640, 480));
        assert!(!mac.has_floppy());
        assert_eq!(mac.audio_channels(), 2);
        // A frame runs, and Restart starts it again with the disks.
        mac.step_frame();
        mac.reset();
        assert_eq!(mac.reset_count(), 1);
        assert!(mac.scsi().has_target(0));
        // External: on the 8100 ID 5 moves to Curio's bus, its data
        // still found by ID; the 7100 has one bus.
        p.scsi_external = [5].into();
        let (mac, _, _) = build_machine(&p).expect("builds");
        let Mac::Pdm(m) = &mac else { unreachable!() };
        let two = model == ppc_pdm::Model::Pm8100;
        assert!(m.pm.bus.targets.has_target(5), "{id}");
        assert!(!m.pm.bus.targets2.has_target(5), "{id}");
        assert_eq!(m.pm.bus.targets.has_target(0), !two, "{id}");
        assert!(mac.hd_data(5).is_some() && mac.hd_data(0).is_some());
        p.scsi_external.clear();
        // What is refused: a RAM size the board does not take, a
        // monitor it has not, a ROM of another size.
        for kb in [12288, 65536] {
            p.ram_kb = kb;
            assert!(build_machine(&p).err().unwrap().contains("RAM"), "{id}");
        }
        if model == ppc_pdm::Model::Pm6100 {
            // One pair of SIMMs: 32 and 128 MB do not exist; the board's
            // 8 MB alone and 72 MB (a 64 MB bank at 128 MB) do.
            for kb in [32768, 131072] {
                p.ram_kb = kb;
                assert!(build_machine(&p).err().unwrap().contains("RAM"), "{id}");
            }
            p.ram_kb = 8192;
            let (mac, _, _) = build_machine(&p).expect("8 MB builds");
            let Mac::Pdm(m) = &mac else { unreachable!() };
            assert!(m.pm.bus.sockets.is_empty());
            p.ram_kb = 73728;
            let (mac, _, _) = build_machine(&p).expect("72 MB builds");
            let Mac::Pdm(m) = &mac else { unreachable!() };
            assert_eq!(m.pm.bus.sockets, [64 << 20]);
            assert!(m.pm.bus.ram_index(ppc_pdm::SOCKET_BASE_6100).is_some());
        } else {
            // 32 MB: the SIMMs' 24 MB in two banks.
            p.ram_kb = 32768;
            let (mac, _, _) = build_machine(&p).expect("32 MB builds");
            let Mac::Pdm(m) = &mac else { unreachable!() };
            assert_eq!(m.pm.bus.sockets, [16 << 20, 8 << 20]);
            p.ram_kb = 131072;
            build_machine(&p).expect("128 MB builds");
        }
        p.video.width = 832;
        p.video.height = 624;
        assert!(build_machine(&p).err().unwrap().contains("not 832x624"));
        (p.video.width, p.video.height) = (640, 480);
        std::fs::write(&rom, vec![0u8; 0x10_0000]).unwrap();
        assert!(build_machine(&p).err().unwrap().contains("4 MB ROM"));
    }
}

/// Each default profile with the PDM ROM (9FEB69B3) and a scratch copy
/// of the System 7.5.3 start-up volume (bare HFS, wrapped with the
/// SCSI driver at the build): the window title, the Finder at 640x480
/// with the empty CD-ROM drive at ID 3, a picture that is not black,
/// Cuda polling the keyboard and mouse, the Mac OS's `Time` found in
/// low memory through the page table; then F5 and F9 (the quick save
/// and load) and the Finder still running after.
#[test]
fn the_7100_and_8100_default_profiles_boot_7_5_3_to_the_finder_and_quick_save() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    for (id, title) in [
        ("pm6100", "Power Macintosh 6100/60"),
        ("pm7100", "Power Macintosh 7100/66"),
        ("pm8100", "Power Macintosh 8100/80"),
    ] {
        let mut p = config::default_profiles()
            .into_iter()
            .find(|(f, _)| *f == format!("{id}.toml"))
            .expect("seeded")
            .1;
        assert_eq!(p.scsi_hd.as_deref(), Some("disks/Startup_7.5.3.hfv"));
        let hfv =
            config::resolve("disks/Macintosh/System Software/Startup Volumes/Startup 7.5.3.hfv");
        let driver = config::resolve("disks/apple_scsi_driver.bin");
        if !mac_core::fixtures::exists(p.rom_path())
            || !mac_core::fixtures::exists(&hfv)
            || !mac_core::fixtures::exists(&driver)
        {
            return;
        }
        let tmp = mac_core::fixtures::ScratchDir::new("pdm-desktop");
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
        p.name = format!("test-{id}-{}", std::process::id());
        let (mac, media, warn) = build_machine(&p).expect("builds");
        assert!(warn.is_empty(), "{warn:?}");
        let mut a = App::new(mac, media, p, None, false, "software".into(), None);
        assert!(
            a.title().contains(&format!(" — {title} — ")),
            "{}",
            a.title()
        );
        let mut at = 0;
        let mut pcm = Vec::new();
        while !a.mac.finder_running() {
            a.mac.step_frame();
            a.mac.drain_audio(&mut pcm);
            at += 1;
            assert!(at < 6000, "{id}: no Finder");
        }
        // The chime reached the app: over half a second of loud sound.
        let loud = pcm.iter().filter(|s| s.unsigned_abs() > 2000).count() / 2;
        assert!(loud > 22_050, "{id}: {loud} loud frames");
        a.run_frames(300);
        let Mac::Pdm(m) = &mut a.mac else {
            panic!("not a PDM Power Mac");
        };
        assert!(m.scsi().is_cdrom(3), "the empty CD-ROM drive");
        // The 8100 started from its internal bus, the 7100 from Curio's.
        let (main, other) = if id == "pm8100" {
            (&m.pm.bus.targets2, &m.pm.bus.targets)
        } else {
            (&m.pm.bus.targets, &m.pm.bus.targets2)
        };
        assert!(main.blocks_read > 1000, "{id}: {}", main.blocks_read);
        assert_eq!(other.blocks_read, 0, "{id}");
        assert!(m.pm.bus.cuda.autopoll, "Cuda polls the Apple Desktop Bus");
        assert_ne!(m.low_memory(), 0, "low memory is mapped away from 0");
        // The app's keyboard and mouse reach the Mac OS: a key goes down
        // and up in `KeyMap` (`$174`), the pointer moves right and down,
        // and the button shows in `MBState` (`$172`, bit 7 set while up).
        const J: u8 = 0x26;
        let low = |a: &App, at: u32| {
            let Mac::Pdm(m) = &a.mac else { unreachable!() };
            m.pm.peek_logical(at).expect("low memory")
        };
        let key_down = |a: &App| low(a, 0x174 + u32::from(J / 8)) >> (J % 8) & 1 != 0;
        let clock = i64::from(m.pm.bus.cuda.seconds);
        let time = i64::from(a.mac.low_time().expect("Time"));
        assert!((time - clock).abs() < 5, "{id}: Time {time}, clock {clock}");
        let was = pointer(&a);
        for (down, amount) in [(true, 3), (false, 3)] {
            a.mac.key_event(J, down);
            a.mac.mouse_button(down);
            for _ in 0..10 {
                a.mac.mouse_move(amount, amount);
                a.run_frames(1);
            }
            assert_eq!(key_down(&a), down, "{id}: the key");
            assert_eq!(low(&a, 0x172) & 0x80 == 0, down, "{id}: the button");
        }
        let now = pointer(&a);
        assert!(now.0 > was.0 && now.1 > was.1, "{id}: {was:?} to {now:?}");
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
        assert!(a.mac.finder_running(), "{id}: the Finder after F9");
        assert!(lit(&a) > 640 * 480 / 2);
        let _ = std::fs::remove_file(saved);
        eprintln!("{id}: the Finder at frame {at}");
    }
}

/// Where the Mac OS of a PDM machine has the pointer.
fn pointer(a: &App) -> (i32, i32) {
    let Mac::Pdm(m) = &a.mac else {
        panic!("not a PDM Power Mac");
    };
    m.pm.pointer()
}

/// F9 with a state from before the format changed, or from a sibling model
/// on the same ROM: a message that says why and what to do, and the Mac
/// goes on as it was. (Until 2026-12-27 the first was called "not a save
/// state of this emulator", and the second turned a 7100 into an 8100.)
#[test]
fn quick_load_explains_a_state_it_cannot_load() {
    let dir = mac_core::fixtures::ScratchDir::new("pdm-old-state");
    let rom = dir.join("blank.rom");
    std::fs::write(&rom, vec![0u8; ppc_pdm::ROM_SIZE]).unwrap();
    let app = |id: &str| {
        let mut p = crate::defaults::default_profile(id, &Default::default()).unwrap();
        p.rom = Some(rom.to_string_lossy().into_owned());
        p.scsi_hd = None;
        p.scsi_cd.clear();
        p.name = format!("test-old-state-{id}-{}", std::process::id());
        let (mac, media, _) = build_machine(&p).expect("builds");
        App::new(mac, media, p, None, false, "software".into(), None)
    };
    for (id, sibling) in [
        ("pm6100", "pm7100"),
        ("pm7100", "pm8100"),
        ("pm8100", "pm6100"),
    ] {
        let mut a = app(id);
        a.run_frames(2);
        let now = a.mac.save_state();
        let mut old = now.clone();
        old[6] = b'C';
        let foreign = app(sibling).mac.save_state();
        let sibling = format!("Power Macintosh {}", &sibling[2..]);
        for (state, says) in [
            (&old, "another version of the emulator"),
            (&foreign, &sibling),
        ] {
            std::fs::create_dir_all(a.quick_path().parent().unwrap()).unwrap();
            std::fs::write(a.quick_path(), state).unwrap();
            a.notices.borrow_mut().clear();
            a.quick_load();
            let _ = std::fs::remove_file(a.quick_path());
            let said = a.notices.borrow().join("\n");
            assert!(
                said.starts_with("Cannot load the state: ") && said.contains(says),
                "{id}: {said}"
            );
            assert!(a.stopped.is_none());
            assert!(a.mac.save_state() == now, "{id}: the Mac goes on");
        }
    }
}
