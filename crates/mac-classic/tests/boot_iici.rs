//! Macintosh IIci bring-up: the ROM identifies the machine, runs its power-on
//! test, starts the Mac OS and boots from the SCSI disk. The test needs the
//! IIci ROM and `disks/System_7.0.1.hda` and skips when either is missing (and
//! in debug builds, which are far too slow for several thousand frames).
//!
//! It also checks that the Finder desktop is on the colour display (a
//! non-blank frame with both black and white pixels) and that a save state
//! restores the same picture.

use mac_classic::mac2::MacIIci;
use mac_classic::Guest68k;
use mac_core::colorfb::Depth;
use mac_core::Machine;
use mac_devices::nubus::vreg;

/// A path inside the repository (tests run from the crate directory).
fn repo(rel: &str) -> std::path::PathBuf {
    mac_core::fixtures::locate(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    )
}

fn rom() -> Option<Vec<u8>> {
    mac_core::fixtures::read_any(&[
        repo("roms/MacIIci_368CADFE.rom"),
        repo("roms/68020-68030/MacIIci_368CADFE.rom"),
    ])
}

#[test]
fn the_iici_rom_boots_from_the_scsi_disk() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(repo("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    let mut m = MacIIci::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    for _ in 0..6000 {
        m.step_frame();
    }
    // The ROM chose the IIci's hardware table (not the "unknown machine"
    // fallback) and left the power-on test for the Mac OS start-up: the
    // interrupt mask is open, the CPU runs from RAM, and the disk was read.
    assert!(
        m.bus.scsi.blocks_read > 500,
        "only {} SCSI blocks read; pc={:08X}",
        m.bus.scsi.blocks_read,
        m.cpu.pc
    );
    assert!(
        !(0x4084_3D00..0x4084_4800).contains(&m.cpu.pc),
        "the ROM is in its error console at {:08X}",
        m.cpu.pc
    );
    assert_eq!(
        m.bus.bus_errors, 14,
        "only the empty NuBus slots fault (one probe each)"
    );
}

fn picture(m: &MacIIci) -> Vec<u32> {
    let mut px = Vec::new();
    m.color_frame().expect("colour display").to_xrgb(&mut px);
    px
}

#[test]
fn the_finder_desktop_is_on_the_colour_display_and_survives_a_save_state() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(repo("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    let mut m = MacIIci::new(rom.clone(), 8 << 20);
    m.bus.scsi.attach_disk(0, hda.clone());
    for _ in 0..6000 {
        m.step_frame();
    }
    let px = picture(&m);
    assert_eq!(px.len(), 640 * 480);
    let black = px.iter().filter(|&&p| p == 0).count();
    let white = px.iter().filter(|&&p| p == 0x00FF_FFFF).count();
    assert!(
        black > 10_000 && white > 10_000,
        "not a desktop: {black} black, {white} white pixels, vdac written {}, depth {:?}, first {:08X?}",
        m.bus.rbv.vdac_written,
        m.bus.video_depth(),
        &px[..4]
    );
    let state = m.save_state();
    for _ in 0..30 {
        m.step_frame();
    }
    let after = picture(&m);
    let mut r = MacIIci::new(rom, 8 << 20);
    r.load_state(&state).expect("state loads");
    for _ in 0..30 {
        r.step_frame();
    }
    assert!(picture(&r) == after, "the restored machine diverged");
    assert_eq!(r.bus.scsi.blocks_read, m.bus.scsi.blocks_read);
}

/// Guest low memory: (MTemp v, h) and (RawMouse v, h), the mouse button
/// state byte ($172, bit 7 set = up) and Ticks.
fn lowmem(m: &mut MacIIci) -> ((i16, i16), (i16, i16), u8, u32) {
    let off = m.cpu.mmu.test(&mut m.bus, 0, 5, false).1.phys as usize;
    let w = |a: usize| i16::from_be_bytes([m.bus.ram[off + a], m.bus.ram[off + a + 1]]);
    let ticks = u32::from_be_bytes(m.bus.ram[off + 0x16A..off + 0x16E].try_into().unwrap());
    (
        (w(0x828), w(0x82A)),
        (w(0x82C), w(0x82E)),
        m.bus.ram[off + 0x172],
        ticks,
    )
}

#[test]
fn the_guest_cursor_follows_mouse_motion_and_the_button_and_ticks_run_at_60_hz() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(repo("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    let mut m = MacIIci::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    for _ in 0..6000 {
        m.step_frame();
    }
    assert!(m.finder_running());
    let (t0, _, up, ticks0) = lowmem(&mut m);
    assert_eq!(up & 0x80, 0x80, "the button starts up");
    for _ in 0..30 {
        m.mouse_move(5, 3);
        m.step_frame();
    }
    for _ in 0..30 {
        m.step_frame();
    }
    let (t1, raw, _, ticks1) = lowmem(&mut m);
    assert!(
        t1.0 > t0.0 + 40 && t1.1 > t0.1 + 40,
        "MTemp did not move: {t0:?} -> {t1:?}"
    );
    assert_eq!(raw, t1, "the cursor task copies MTemp to RawMouse");
    // Ticks: about 60 per 60 frames.
    assert!(
        (ticks1 - ticks0).abs_diff(60) < 12 && ticks1 > ticks0,
        "{ticks0} -> {ticks1} ticks in 60 frames"
    );
    m.mouse_button(true);
    for _ in 0..30 {
        m.step_frame();
    }
    assert_eq!(lowmem(&mut m).2 & 0x80, 0, "the button reads down");
    m.mouse_button(false);
    for _ in 0..30 {
        m.step_frame();
    }
    assert_eq!(lowmem(&mut m).2 & 0x80, 0x80, "and up again");
}

/// Names of the mounted volumes (the VCB queue, read through the OS 24-bit map).
fn volumes(m: &MacIIci) -> Vec<String> {
    let mut out = Vec::new();
    let mut v = m.bus.l32(0x358) & 0xFF_FFFF;
    for _ in 0..16 {
        if v == 0 || v >= 0x80_0000 {
            break;
        }
        let n = usize::from(m.bus.l8(v + 44));
        out.push(
            (0..n.min(27))
                .map(|i| char::from(m.bus.l8(v + 45 + i as u32)))
                .collect(),
        );
        v = m.bus.l32(v) & 0xFF_FFFF;
    }
    out
}

fn run(m: &mut MacIIci, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

#[test]
fn floppies_mount_eject_swap_and_save_on_the_iici() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Ok(hda), Ok(boot_floppy)) = (
        rom(),
        mac_core::fixtures::read(repo("disks/System_7.0.1.hda")),
        mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")),
    ) else {
        return;
    };
    let mut m = MacIIci::new(rom.clone(), 8 << 20);
    m.bus.scsi.attach_disk(0, hda.clone());
    run(&mut m, 6000);
    assert!(m.finder_running());
    assert!(m.floppy_data(1).is_none());

    // Insert: the volume appears and its sectors are read through the driver.
    assert!(m.insert_floppy_now(1, boot_floppy.clone()));
    run(&mut m, 200);
    assert!(
        volumes(&m).iter().any(|v| v == "System Tools"),
        "{:?}",
        volumes(&m)
    );
    assert!(m.fd_io[0][0] > 10, "sectors read: {:?}", m.fd_io);

    // A disk saved in the middle of this comes back identically.
    let state = m.save_state();
    let mut r = MacIIci::new(rom, 8 << 20);
    r.load_state(&state).expect("state loads");
    assert_eq!(r.floppy_data(1).map(<[u8]>::len), Some(boot_floppy.len()));
    run(&mut r, 30);
    run(&mut m, 30);
    assert_eq!(volumes(&r), volumes(&m));

    // Eject: the guest unmounts it, the media leaves, the volume is gone and
    // the guest wrote to it on the way out.
    m.eject_floppy(1);
    run(&mut m, 200);
    assert!(m.floppy_data(1).is_none());
    let back = m.take_ejected(1).expect("the disk came out");
    assert_eq!(back.len(), boot_floppy.len());
    assert!(
        !volumes(&m).iter().any(|v| v == "System Tools"),
        "{:?}",
        volumes(&m)
    );
    assert!(m.fd_io[0][1] > 0, "nothing was written back: {:?}", m.fd_io);

    // Swap a blank formatted disk for another: the machine keeps running.
    let blank = mac_core::hfs_write::build_empty_volume("Blank One", 800 * 1024, 0).unwrap();
    assert!(m.insert_floppy_now(1, blank));
    run(&mut m, 200);
    assert!(
        volumes(&m).iter().any(|v| v == "Blank One"),
        "{:?}",
        volumes(&m)
    );
    let (_, _, _, ticks0) = lowmem(&mut m);
    assert!(m.swap_floppy(1, boot_floppy.clone()));
    run(&mut m, 400);
    let v = volumes(&m);
    assert!(v.iter().any(|v| v == "System Tools"), "{v:?}");
    assert!(!v.iter().any(|v| v == "Blank One"), "{v:?}");
    assert!(lowmem(&mut m).3 > ticks0 + 300, "the guest stalled");

    // A 1.44 MB high-density disk (2,880 sectors) mounts and reads like the
    // 400K/800K ones.
    let hd = mac_core::hfs_write::build_empty_volume("HD Disk", 1_474_560, 0).unwrap();
    assert_eq!(hd.len(), 2880 * 512);
    m.eject_floppy(1);
    run(&mut m, 200);
    let reads = m.fd_io[0][0];
    assert!(m.insert_floppy_now(1, hd));
    run(&mut m, 200);
    assert!(
        volumes(&m).iter().any(|v| v == "HD Disk"),
        "{:?}",
        volumes(&m)
    );
    assert!(m.fd_io[0][0] > reads, "the 1.44 MB disk was never read");
    // ... and a real one from the repository, with a populated catalog.
    if let Ok(real) = mac_core::fixtures::read(repo("disks/games-standin.dsk")) {
        assert_eq!(real.len(), 2880 * 512);
        m.eject_floppy(1);
        run(&mut m, 200);
        assert!(m.insert_floppy_now(1, real));
        run(&mut m, 200);
        assert!(
            volumes(&m).iter().any(|v| v == "Games #1"),
            "{:?}",
            volumes(&m)
        );
    }
    m.eject_floppy(1);
    run(&mut m, 200);

    // The external drive takes a disk once the Finder is up.
    let second = mac_core::hfs_write::build_empty_volume("Second", 800 * 1024, 0).unwrap();
    assert!(m.queue_floppy2(second));
    run(&mut m, 200);
    assert!(
        volumes(&m).iter().any(|v| v == "Second"),
        "{:?}",
        volumes(&m)
    );
    assert!(m.floppy_data(2).is_some());
}

#[test]
fn a_nubus_colour_card_runs_the_finder_through_its_own_slot_manager_driver() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(repo("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    let mut m = MacIIci::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    assert!(m.install_card("C", "color-video", 4096));
    assert!(
        !m.install_card("B", "color-video", 4096),
        "slot $B is the on-board video"
    );
    run(&mut m, 6000);
    assert!(m.finder_running());
    // The Slot Manager read the Declaration ROM, loaded the 68k driver from it and the
    // Mac OS used it: Control calls reached the card registers (SetMode, SetEntries)
    // and the Finder drew into its video RAM.
    let card = m
        .bus
        .nubus
        .card(0xC)
        .and_then(|c| c.as_any().downcast_ref::<mac_devices::nubus::VideoCard>())
        .expect("the card");
    assert!(card.reg_writes > 4, "the driver never programmed the card");
    assert!(
        card.vram_writes > 50_000,
        "nothing was drawn: {}",
        card.vram_writes
    );
    assert_eq!(card.size(), (640, 480), "the 1-bit start-up mode");
    // The picture comes from the card (the on-board video senses no monitor).
    let px = picture(&m);
    assert_eq!(px.len(), 640 * 480);
    let black = px.iter().filter(|&&p| p == 0).count();
    let white = px.iter().filter(|&&p| p == 0x00FF_FFFF).count();
    assert!(
        black > 10_000 && white > 10_000,
        "{black} black, {white} white"
    );
    // The guest's main screen is the card, not a 32x32 placeholder: its pixel map is 640x480
    // with rowBytes 80.
    let l32 = |a: u32| m.bus.l32(a);
    let w16 = |a: u32| m.bus.l16(a);
    let gd = l32(0x8A4);
    let gdev = l32(gd & 0xFF_FFFF) & 0xFF_FFFF;
    let pm = l32(l32(gdev + 22) & 0xFF_FFFF) & 0xFF_FFFF;
    assert_eq!(w16(pm + 4) & 0x3FFF, 80, "rowBytes");
    assert_eq!((w16(pm + 10), w16(pm + 12)), (480, 640), "bounds");
}

#[test]
fn a_scsi_cdrom_image_mounts_beside_the_boot_disk_and_ejects() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Ok(hda), Ok(driver)) = (
        rom(),
        mac_core::fixtures::read(repo("disks/System_7.0.1.hda")),
        mac_core::fixtures::read(repo("disks/apple_scsi_driver.bin")),
    ) else {
        return;
    };
    // A small Apple-partitioned HFS disc (volume "Untitled") at SCSI ID 3.
    let cd = mac_core::hda::blank_hda(&driver, 2);
    let mut m = MacIIci::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    m.bus.scsi.attach_cdrom(3, cd);
    run(&mut m, 6000);
    assert!(m.finder_running());
    assert!(m.bus.scsi.cdrom_present(3));
    assert!(
        m.bus.scsi.selections.iter().any(|(id, _)| *id == 3),
        "the ROM looked at the CD-ROM"
    );
    let v = volumes(&m);
    assert!(
        v.iter().any(|n| n == "Untitled"),
        "the CD volume is on the desktop: {v:?}"
    );
    assert!(m.bus.scsi.eject_cdrom(3));
    assert!(!m.bus.scsi.cdrom_present(3));
}

#[test]
fn nubus_card_state_survives_a_save_state_round_trip() {
    // No guest runs here, so any ROM image will do.
    let mut m = MacIIci::new(vec![0u8; 0x8_0000], 4 << 20);
    assert!(m.install_card("D", "color-video", 2048));
    {
        use mac_devices::nubus::vreg;
        let slot_d = 0xFD00_0000u32;
        // Palette entry 5 = (10, 20, 30), 8 bits per pixel, 832x624, and some pixels.
        let bus = &mut m.bus.nubus;
        assert!(bus.write8(slot_d + vreg::RES, 2));
        assert!(bus.write8(slot_d + vreg::DEPTH, 8));
        assert!(bus.write8(slot_d + vreg::CLUT_INDEX, 5));
        for c in [10, 20, 30] {
            assert!(bus.write8(slot_d + vreg::CLUT_DATA, c));
        }
        assert!(bus.write8(slot_d + 0x1234, 0xA5));
        assert!(bus.write8(slot_d + 0x1_F000, 0x5A));
    }
    let before = m
        .bus
        .nubus
        .card(0xD)
        .and_then(|c| c.as_any().downcast_ref::<mac_devices::nubus::VideoCard>())
        .map(|v| (v.size(), v.depth(), *v.clut(), v.vram_kb()))
        .expect("card");
    let state = m.save_state();
    let frame_before = {
        let f = m.color_frame().expect("card frame");
        let mut px = Vec::new();
        f.to_xrgb(&mut px);
        px
    };

    // Restore into a machine without the card, and into one with a different one.
    for other in [None, Some(("E", 512))] {
        let mut n = MacIIci::new(vec![0u8; 0x8_0000], 4 << 20);
        if let Some((slot, kb)) = other {
            assert!(n.install_card(slot, "color-video", kb));
        }
        n.load_state(&state).expect("loads");
        assert!(n.bus.nubus.card(0xE).is_none() || other.is_none());
        let after = n
            .bus
            .nubus
            .card(0xD)
            .and_then(|c| c.as_any().downcast_ref::<mac_devices::nubus::VideoCard>())
            .map(|v| (v.size(), v.depth(), *v.clut(), v.vram_kb()))
            .expect("the card came back");
        assert_eq!(before, after);
        assert_eq!(after.0, (832, 624));
        assert_eq!(after.2[5], [10, 20, 30]);
        assert_eq!(n.bus.nubus.read8(0xFD00_0000 + 0x1234), Some(0xA5));
        assert_eq!(n.bus.nubus.read8(0xFD00_0000 + 0x1_F000), Some(0x5A));
        let f = n.color_frame().expect("card frame");
        let mut px = Vec::new();
        f.to_xrgb(&mut px);
        assert_eq!(px, frame_before, "the same picture");
        assert_eq!(n.save_state(), state, "and the same state again");
    }
    // A damaged state is refused, not half applied.
    let mut bad = state.clone();
    bad.truncate(bad.len() - 100);
    assert!(MacIIci::new(vec![0u8; 0x8_0000], 4 << 20)
        .load_state(&bad)
        .is_err());
}

#[test]
fn a_packed_host_folder_mounts_on_the_iici_with_its_files_and_forks_visible() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Ok(hda), Ok(driver)) = (
        rom(),
        mac_core::fixtures::read(repo("disks/System_7.0.1.hda")),
        mac_core::fixtures::read(repo("disks/apple_scsi_driver.bin")),
    ) else {
        return;
    };
    // A host folder with a MacBinary file (data + resource fork, type/creator), a plain
    // text file and a nested folder.
    let dir_scratch = mac_core::fixtures::ScratchDir::new("iici-pack");
    let dir = dir_scratch.path().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("More")).unwrap();
    let mb = mac_core::macbinary::MacBinary {
        name: b"Installer Part 1".to_vec(),
        file_type: *b"dImg",
        creator: *b"ddsk",
        flags: 0,
        created: 0,
        modified: 0,
        data: vec![0x5A; 3000],
        rsrc: vec![0xA5; 700],
        version: 2,
        ..Default::default()
    };
    std::fs::write(dir.join("Part1.part.bin"), mac_core::macbinary::encode(&mb)).unwrap();
    std::fs::write(dir.join("Notes.txt"), b"hello from the host").unwrap();
    std::fs::write(dir.join("More").join("Inner.sit"), vec![3u8; 500]).unwrap();
    let packed = mac_core::hostpack::pack_folder(&dir, Some("HostPack"), &driver, 0).unwrap();
    assert_eq!((packed.files, packed.folders, packed.macbinary), (3, 1, 1));
    let _ = std::fs::remove_dir_all(&dir);

    let mut m = MacIIci::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    m.bus.scsi.attach_disk(3, packed.hda);
    run(&mut m, 6000);
    assert!(m.finder_running());
    let vols = m.mounted_volumes();
    let vref = vols
        .iter()
        .find(|(n, _)| n == "HostPack")
        .unwrap_or_else(|| panic!("the packed volume is mounted: {vols:?}"))
        .1;
    // Ask the guest's own File Manager for the root folder's contents.
    // Let the Finder finish setting the new volume up (its Desktop files), then ask.
    run(&mut m, 300);
    assert!(m.step_to_event_call(50_000_000), "the Toolbox is idle");
    let mut items = Vec::new();
    for i in 1..=10 {
        match m.catalog_entry(vref, 2, i) {
            // The Finder adds its invisible Desktop DB / Desktop DF files.
            Ok(e) if e.name.starts_with("Desktop ") => {}
            Ok(e) => items.push(e),
            Err(code) => {
                assert_eq!(code, -43, "fnfErr after the last item");
                break;
            }
        }
    }
    let names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(items.len(), 3, "{names:?}");
    let by = |n: &str| {
        items
            .iter()
            .find(|e| e.name == n)
            .unwrap_or_else(|| panic!("{n} in {names:?}"))
    };
    let part = by("Installer Part 1");
    assert_eq!((&part.file_type, &part.creator), (b"dImg", b"ddsk"));
    assert_eq!((part.data_len, part.rsrc_len), (3000, 700), "both forks");
    assert!(!part.is_dir);
    let txt = by("Notes.txt");
    assert_eq!((&txt.file_type, &txt.creator), (b"TEXT", b"ttxt"));
    assert_eq!(txt.data_len, 19);
    assert!(by("More").is_dir);
}

/// With the screen on a NuBus card the cursor's VBL task hangs on the card's
/// slot: the card interrupts at each vertical blank and its driver's handler
/// runs the slot's VBL tasks.
#[test]
fn the_cursor_follows_the_mouse_with_the_screen_on_a_nubus_card() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(repo("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    let mut m = MacIIci::new(rom, 8 << 20);
    assert!(m.install_card("C", "color-video", 4096));
    m.bus.scsi.attach_disk(0, hda);
    for _ in 0..6000 {
        m.step_frame();
    }
    assert!(m.finder_running());
    let (t0, _, _, _) = lowmem(&mut m);
    for _ in 0..30 {
        m.mouse_move(5, 3);
        m.step_frame();
    }
    for _ in 0..30 {
        m.step_frame();
    }
    let (t1, raw, _, _) = lowmem(&mut m);
    assert!(
        t1.0 > t0.0 + 40 && t1.1 > t0.1 + 40,
        "MTemp did not move: {t0:?} -> {t1:?}"
    );
    assert_eq!(raw, t1, "the cursor task copies MTemp to RawMouse");
    for _ in 0..50_000 {
        m.step();
    }
    assert_eq!(
        m.bus.nubus.irq_lines(),
        0,
        "the handler cleared the interrupt"
    );
}

/// The Anubus NuBus display with monitor settings on the IIci: the Mac
/// starts on one screen of the size the card was given (the ROM opens the
/// video sResource parameter RAM names, which the machine keeps on the
/// card's setting), and after the driver's SetDefaultMode names another
/// setting a restart comes up at that size.
#[test]
fn the_iici_starts_on_the_anubus_display_at_its_size_and_at_another_after_a_restart() {
    use mac_devices::nubus::vreg;
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(repo("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    let mut m = MacIIci::new(rom, 8 << 20);
    assert!(m.install_card_sized("D", "anubus-gfx", 32 * 1024, Some((800, 600))));
    assert!(
        !m.install_card_sized("E", "anubus-gfx", 32 * 1024, Some((801, 600))),
        "an odd width is no screen"
    );
    m.bus.scsi.attach_disk(0, hda);
    let card = |m: &MacIIci| {
        let (slot, c) = m.bus.nubus.video_card().expect("the card");
        (slot, c.size(), c.opens, c.start_id().expect("settings"))
    };
    let id = |m: &MacIIci, size| {
        let (_, c) = m.bus.nubus.video_card().expect("the card");
        c.sp_id_of(size).expect("a setting")
    };
    let (id_800, id_1024) = (id(&m, (800, 600)), id(&m, (1024, 768)));
    // The menu bar is white from edge to edge, the desktop below is not.
    let white = |m: &MacIIci, y: usize| {
        let f = m.color_frame().expect("a colour frame");
        let w = f.width as usize;
        let mut px = Vec::new();
        f.to_xrgb(&mut px);
        (
            w,
            px[y * w..(y + 1) * w]
                .iter()
                .filter(|p| *p & 0xFF_FFFF == 0xFF_FFFF)
                .count(),
        )
    };
    run(&mut m, 6000);
    assert!(m.finder_running());
    assert_eq!(
        card(&m),
        (0xD, (800, 600), 1, id_800),
        "one screen, 800x600"
    );
    assert_eq!(m.screen_size(), (800, 600));
    assert_eq!((m.pram()[0x80], m.pram()[0x81]), (0xD, id_800));
    let (w, n) = white(&m, 2);
    assert!(w == 800 && n > 600, "{n} white of {w} in the menu bar");
    let (_, n) = white(&m, 590);
    assert!(n < 600, "{n} white at the bottom");

    // What the driver's SetDefaultMode does: the setting for the next start.
    assert!(m.bus.nubus.write8(0xFDD0_0000 + vreg::DEFAULT, id_1024));
    assert_eq!(m.card_selected_size(), Some((1024, 768)));
    assert_eq!(m.screen_size(), (800, 600), "nothing changes until then");
    m.reset();
    run(&mut m, 6000);
    assert!(m.finder_running());
    assert_eq!(
        card(&m),
        (0xD, (1024, 768), 1, id_1024),
        "one screen, 1024x768"
    );
    assert_eq!((m.pram()[0x80], m.pram()[0x81]), (0xD, id_1024));
    let (w, n) = white(&m, 2);
    assert!(w == 1024 && n > 800, "{n} white of {w} in the menu bar");
    let (_, n) = white(&m, 760);
    assert!(n < 800, "{n} white at the bottom");
    // And once more, with what that start left in parameter RAM.
    m.reset();
    run(&mut m, 6000);
    assert!(m.finder_running());
    assert_eq!(
        card(&m),
        (0xD, (1024, 768), 1, id_1024),
        "one screen, 1024x768, again"
    );
    let (w, n) = white(&m, 2);
    assert!(w == 1024 && n > 800, "{n} white of {w} in the menu bar");
}

/// The drive is empty at power-on; a disc put in while the Finder runs is
/// mounted by the Mac's own CD-ROM driver (System 7.5.3), leaves when the
/// Mac is asked to eject it, and mounts again when it goes back in.
#[test]
fn a_cd_goes_in_and_out_of_the_running_iici() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let cd_path = std::env::var("IICI_CD").map_or_else(
        |_| repo("disks/Macintosh/System Software/Installation CD/Mac_OS_8.0.iso"),
        std::path::PathBuf::from,
    );
    let (Some(rom), Ok(cd), Ok(disk)) = (
        rom(),
        mac_core::fixtures::read(cd_path),
        mac_core::fixtures::read(repo("disks/Quadra_2047MB_ID1.hda")),
    ) else {
        return;
    };
    if !disk.starts_with(b"MCSPARSE") {
        mac_core::fixtures::skip("disks/Quadra_2047MB_ID1.hda is not a sparse image");
        return;
    }
    let dir_scratch = mac_core::fixtures::ScratchDir::new("iici-cdswap");
    let dir = dir_scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).expect("temp dir");
    let copy = dir.join("disk.hda");
    std::fs::write(&copy, &disk).expect("copy the disk");
    let mut m = MacIIci::new(rom, 8 << 20);
    let img = mac_core::sparse::SparseImage::open(&copy).expect("sparse image");
    m.bus
        .scsi
        .attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
    m.bus.scsi.attach_empty_cdrom(3);
    let mut frames = 0;
    while !m.finder_running() && frames < 9000 {
        m.step_frame();
        frames += 1;
    }
    assert!(m.finder_running(), "no Finder after {frames} frames");
    run(&mut m, 1200);
    // Return dismisses a "not shut down properly" notice, if there is one.
    m.key_event(0x24, true);
    run(&mut m, 10);
    m.key_event(0x24, false);
    run(&mut m, 600);
    let mounted = |m: &MacIIci| volumes(m).iter().any(|v| v == "Mac OS 8");
    let wait = |m: &mut MacIIci, frames: u32, want: &dyn Fn(&MacIIci) -> bool| {
        for _ in 0..frames {
            if want(m) {
                return true;
            }
            m.step_frame();
        }
        want(m)
    };
    assert!(!mounted(&m));
    assert!(!m.eject_cd(3), "nothing to eject");

    assert!(m.insert_cd(3, cd.clone()));
    assert!(wait(&mut m, 2400, &mounted), "{:?}", volumes(&m));
    run(&mut m, 300);

    assert!(m.eject_cd(3));
    assert!(
        wait(&mut m, 1200, &|m| !m.cd_present(3)),
        "the Mac ejects the disc"
    );
    assert!(!mounted(&m), "{:?}", volumes(&m));

    run(&mut m, 300);
    assert!(m.insert_cd(3, cd));
    assert!(wait(&mut m, 2400, &mounted), "{:?}", volumes(&m));
    assert!(m.fault().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A copy of the System 7.0.1 disk written again by the disk manager's
/// writer (`mac_files`: every file and folder kept with its ID, Finder info
/// and dates, the boot blocks and the blessed System Folder, plus a new
/// folder holding a file with a Mac Roman name) starts the IIci to the
/// Finder, and the guest's File Manager sees the new items.
#[test]
fn the_iici_starts_from_a_volume_the_disk_manager_rewrote() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = rom() else {
        return;
    };
    let src = repo("disks/System_7.0.1.hda");
    if !mac_core::fixtures::exists(&src) {
        return;
    }
    let dir_scratch = mac_core::fixtures::ScratchDir::new("iici-rewrite");
    let dir = dir_scratch.path().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("System_7.0.1.hda");
    mac_core::fixtures::copy(&src, &path).unwrap();
    let mut doc = mac_files::Document::open(&path, None).unwrap();
    let blessed = doc.model.info.finder_info;
    let folder = doc.model.make_folder(2, "Rewritten", 0).unwrap();
    doc.model
        .add_file(
            folder,
            mac_files::NewFile {
                name: "Café™ Notes".into(),
                file_type: *b"TEXT",
                creator: *b"ttxt",
                data: b"written on the host".to_vec(),
                ..Default::default()
            },
            0,
        )
        .unwrap();
    doc.save(1_700_000_000).unwrap();
    assert_eq!(doc.model.info.finder_info, blessed, "still blessed");
    let hda = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let mut m = MacIIci::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    run(&mut m, 6000);
    assert!(m.finder_running(), "no Finder from the rewritten disk");
    let vols = m.mounted_volumes();
    let vref = vols
        .iter()
        .find(|(n, _)| n == "System 7.0.1")
        .or_else(|| vols.first())
        .unwrap_or_else(|| panic!("a volume is mounted: {vols:?}"))
        .1;
    run(&mut m, 300);
    assert!(m.step_to_event_call(50_000_000), "the Toolbox is idle");
    let mut root = Vec::new();
    for i in 1..=40 {
        match m.catalog_entry(vref, 2, i) {
            Ok(e) => root.push(e),
            Err(code) => {
                assert_eq!(code, -43, "fnfErr after the last item");
                break;
            }
        }
    }
    let names: Vec<&str> = root.iter().map(|e| e.name.as_str()).collect();
    assert!(names.contains(&"System Folder"), "{names:?}");
    assert!(
        root.iter().any(|e| e.name == "Rewritten" && e.is_dir),
        "{names:?}"
    );
    let inside = m
        .catalog_entry(vref, folder, 1)
        .unwrap_or_else(|code| panic!("the new folder lists its file: {code}"));
    // The helper reads names as Latin-1: compare the Mac Roman bytes.
    let raw: Vec<u8> = inside.name.chars().map(|c| c as u8).collect();
    assert_eq!(
        raw,
        mac_core::hfs_read::to_mac_roman("Café™ Notes").unwrap()
    );
    assert_eq!((&inside.file_type, &inside.creator), (b"TEXT", b"ttxt"));
    assert_eq!(inside.data_len, 19);
}

/// A blank hard disk the disk manager made (`mac_files::blank`: partition
/// map, the driver taken from the System 7.0.1 disk, an empty HFS volume),
/// with a file copied in, attached as SCSI ID 1 beside the start-up disk:
/// the IIci's System 7 mounts it and its File Manager lists the file.
#[test]
fn the_iici_mounts_a_blank_disk_the_disk_manager_made() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = rom() else {
        return;
    };
    let system = repo("disks/System_7.0.1.hda");
    if !mac_core::fixtures::exists(&system) {
        return;
    }
    let dir_scratch = mac_core::fixtures::ScratchDir::new("iici-blank");
    let dir = dir_scratch.path().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("New.hda");
    let spec = mac_files::blank::Spec {
        name: "Fresh Disk".into(),
        kind: mac_files::blank::Kind::HardDisk(20),
        floppy: mac_files::blank::FloppyFormat::Raw,
        driver: Some(mac_files::blank::driver_from_file(&system).unwrap()),
    };
    let mut doc = mac_files::blank::create(&path, &spec, 1_700_000_000).unwrap();
    doc.model
        .add_file(
            2,
            mac_files::NewFile {
                name: "Hello".into(),
                file_type: *b"TEXT",
                creator: *b"ttxt",
                data: b"made on the host".to_vec(),
                ..Default::default()
            },
            0,
        )
        .unwrap();
    doc.save(1_700_000_100).unwrap();
    let blank = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let mut m = MacIIci::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, std::fs::read(&system).unwrap());
    m.bus.scsi.attach_disk(1, blank);
    run(&mut m, 6000);
    assert!(m.finder_running(), "no Finder");
    let vols = m.mounted_volumes();
    let vref = vols
        .iter()
        .find(|(n, _)| n == "Fresh Disk")
        .unwrap_or_else(|| panic!("the new disk is mounted: {vols:?}"))
        .1;
    run(&mut m, 300);
    assert!(m.step_to_event_call(50_000_000), "the Toolbox is idle");
    // The Finder adds its Desktop files beside it.
    let root: Vec<_> = (1..=10)
        .map_while(|i| m.catalog_entry(vref, 2, i).ok())
        .collect();
    let e = root
        .iter()
        .find(|e| e.name == "Hello")
        .unwrap_or_else(|| panic!("the new disk lists its file: {root:?}"));
    assert_eq!((&e.file_type, e.data_len), (b"TEXT", 16));
}

/// After a burst of random mouse motion, clicks and key presses the IIci's
/// pointer still follows the mouse and the keyboard still types. Without
/// `MacIIci::unwedge_adb` the ROM's ADB manager ended up polling the empty
/// address 4 forever (every seed here froze), as it did in Cap'n Magneto's
/// Save dialog.
#[test]
fn mouse_and_keyboard_survive_an_input_storm() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(repo("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    for seed in 1..=4u64 {
        let mut m = MacIIci::new(rom.clone(), 8 << 20);
        m.bus.scsi.attach_disk(0, hda.clone());
        run(&mut m, 3000);
        assert!(m.finder_running(), "seed {seed}: no Finder");
        let mut rng = seed;
        let mut next = move || {
            rng = rng
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (rng >> 33) as i32
        };
        let mut held: Vec<u8> = Vec::new();
        let mut button = false;
        for _ in 0..600 {
            match next() % 6 {
                0 | 1 => m.mouse_move((next() % 600 - 300) as i16, (next() % 400 - 200) as i16),
                2 => {
                    button = !button;
                    m.mouse_button(button);
                }
                3 => {
                    let k = [0x00u8, 0x0B, 0x31, 0x38, 0x24][(next() % 5) as usize];
                    if let Some(i) = held.iter().position(|&h| h == k) {
                        held.remove(i);
                        m.key_event(k, false);
                    } else {
                        held.push(k);
                        m.key_event(k, true);
                    }
                }
                _ => {}
            }
            for _ in 0..(next() % 3) {
                m.step_frame();
            }
        }
        for k in held {
            m.key_event(k, false);
        }
        m.mouse_button(false);
        run(&mut m, 240);
        // The pointer follows the mouse (RawMouse moves).
        let mut moved = false;
        for _ in 0..4 {
            let before = lowmem(&mut m).1;
            m.mouse_move(-20, -10);
            run(&mut m, 40);
            let mid = lowmem(&mut m).1;
            m.mouse_move(20, 10);
            run(&mut m, 40);
            moved |= before != mid || mid != lowmem(&mut m).1;
        }
        assert!(
            moved,
            "seed {seed}: the pointer is frozen ({})",
            m.bus.adb.debug_state()
        );
        // A key goes down in the guest's KeyMap ($174) and up again.
        let off = m.cpu.mmu.test(&mut m.bus, 0, 5, false).1.phys as usize;
        let keymap = |m: &MacIIci| m.bus.ram[off + 0x174..off + 0x184].to_vec();
        let a_down = |map: &[u8]| map[0] & 1 != 0; // key code 0 ('A')
        assert!(
            keymap(&m).iter().all(|&b| b == 0),
            "seed {seed}: keys left down after the storm: {:02X?} ({}; steered {})",
            keymap(&m),
            m.bus.adb.debug_state(),
            m.adb_unwedged
        );
        m.key_event(0x00, true);
        run(&mut m, 60);
        assert!(
            a_down(&keymap(&m)),
            "seed {seed}: the keyboard is not heard"
        );
        m.key_event(0x00, false);
        run(&mut m, 60);
        assert!(!a_down(&keymap(&m)), "seed {seed}: the key stayed down");
        eprintln!("seed {seed}: steered the ADB scan {} times", m.adb_unwedged);
    }
}

/// The second start of a IIci keeps the PRAM the first one left (as the
/// desktop does, `pram/pram-iici.bin`). The emulated IIci is the one
/// without the optional parity chip: VIA1 PA4 reads 0 as a CPU ID bit. When
/// it read 1 ("IIci with parity"), System 7.5 tested the missing chip on
/// every start with valid PRAM and stopped at "Parity has been disabled
/// because the parity circuitry is not functioning" (the first start, whose
/// PRAM the ROM had just reset, did not ask).
#[test]
fn a_second_start_with_the_saved_pram_reaches_the_finder() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = rom() else {
        return;
    };
    let Ok(disk) = mac_core::fixtures::read(repo("disks/Quadra_2047MB_ID1.hda")) else {
        return;
    };
    if !disk.starts_with(b"MCSPARSE") {
        mac_core::fixtures::skip("disks/Quadra_2047MB_ID1.hda is not a sparse image");
        return;
    }
    let dir_scratch = mac_core::fixtures::ScratchDir::new("iici-pram");
    let dir = dir_scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let start = |pram: Option<[u8; 256]>| {
        let copy = dir.join("disk.hda");
        std::fs::write(&copy, &disk).unwrap();
        let mut m = MacIIci::new(rom.clone(), 8 << 20);
        if let Some(p) = pram {
            m.set_pram(&p);
        }
        let img = mac_core::sparse::SparseImage::open(&copy).unwrap();
        m.bus
            .scsi
            .attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
        let mut frames = 0;
        while !m.finder_running() && frames < 6000 {
            m.step_frame();
            frames += 1;
        }
        m
    };
    let mut first = start(None);
    assert!(first.finder_running(), "the first start");
    let pram = *first.pram();
    assert_eq!(&pram[0x0C..0x10], b"NuMc", "the ROM set up its PRAM");
    let mut second = start(Some(pram));
    assert!(
        second.finder_running(),
        "the second start stopped before the Finder (the parity alert?)"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// StuffIt Expander 4.0.2, running in the emulated Mac, unpacks a classic
/// StuffIt archive the disk manager's writer made (`mac_core::sit_write`,
/// LZW): a folder holding a file with a Mac Roman name and both forks.
///
/// The archive goes into the System Folder's Startup Items on a copy of the
/// System 7.0.1 disk with Expander's creator (`SITx`), so the Finder opens
/// it with Expander at start-up; Expander 4.0.2 is copied onto the disk
/// from the Mini vMac StuffIt volume and the Desktop files are removed so
/// the Finder finds it. The guest's File Manager then lists what Expander
/// made in Startup Items.
#[test]
fn stuffit_expander_in_the_mac_unpacks_an_archive_the_writer_made() {
    use mac_core::macfile::MacFile;
    use mac_core::sit_write::{Entry, Method};
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = rom() else {
        return;
    };
    let (system, stuffit) = (
        repo("disks/System_7.0.1.hda"),
        repo("disks/Macintosh/Mac-On-Stick/StuffIt.hfv"),
    );
    if !mac_core::fixtures::exists(&system) || !mac_core::fixtures::exists(&stuffit) {
        return;
    }
    let dir_scratch = mac_core::fixtures::ScratchDir::new("iici-sit");
    let dir = dir_scratch.path().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("System_7.0.1.hda");
    mac_core::fixtures::copy(&system, &path).unwrap();
    let tools = dir.join("StuffIt.hfv");
    mac_core::fixtures::copy(&stuffit, &tools).unwrap();

    // The archive: "Unstuffed" holding a text file and a two-fork file.
    let text = b"Packed on the host by mac_core::sit_write.\r".repeat(200);
    let mut note = MacFile::new(b"Note", *b"TEXT", *b"ttxt");
    note.data = text.clone();
    let mut forked = MacFile::new(
        &mac_core::hfs_read::to_mac_roman("Café™").unwrap(),
        *b"TEXT",
        *b"ttxt",
    );
    forked.data = b"data fork ".repeat(300);
    forked.rsrc = (0..3000u32).map(|i| (i % 7) as u8).collect();
    let folder = MacFile {
        name: b"Unstuffed".to_vec(),
        ..MacFile::default()
    };
    let sit = mac_core::sit_write::write(
        &[Entry::Folder(
            folder,
            vec![Entry::File(note), Entry::File(forked.clone())],
        )],
        Method::Lzw,
    )
    .unwrap();
    let mut archive = mac_core::sit_write::as_file(sit, b"Test.sit");
    archive.set_creator(*b"SITx");

    let src = mac_files::Document::open(&tools, None).unwrap();
    let app = src
        .model
        .lookup(&["StuffIt Expander™ 4.0.2", "StuffIt Expander™"])
        .expect("Expander 4.0.2 on the StuffIt volume")
        .cnid;
    let mut doc = mac_files::Document::open(&path, None).unwrap();
    mac_files::transfer::copy_between(&src, &[app], &mut doc.model, 2, 0).unwrap();
    for n in ["Desktop DB", "Desktop DF"] {
        if let Some(id) = doc.model.find(2, n).map(|n| n.cnid) {
            doc.model.delete(id, 0).unwrap();
        }
    }
    let startup = doc
        .model
        .lookup(&["System Folder", "Startup Items"])
        .unwrap()
        .cnid;
    doc.model.add_mac_file(startup, archive, 0).unwrap();
    doc.save(1_700_000_000).unwrap();
    let hda = std::fs::read(&path).unwrap();

    let mut m = MacIIci::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    run(&mut m, 6000);
    assert!(m.finder_running(), "no Finder");
    let vref = m.mounted_volumes().first().expect("the boot volume").1;
    // Expander starts, expands, and (by default) quits.
    let mut found = None;
    for _ in 0..12 {
        run(&mut m, 1000);
        if !m.step_to_event_call(50_000_000) {
            continue;
        }
        found = (1..=10).find_map(|i| {
            m.catalog_entry(vref, startup, i)
                .ok()
                .filter(|e| e.name == "Unstuffed" && e.is_dir)
        });
        if found.is_some() {
            break;
        }
    }
    let Some(unstuffed) = found else {
        let px = picture(&m);
        let gray: Vec<u8> = px
            .iter()
            .map(|p| ((((p >> 16) & 255) * 3 + ((p >> 8) & 255) * 6 + (p & 255)) / 10) as u8)
            .collect();
        let shot = dir.join("screen.png");
        std::fs::write(
            &shot,
            mac_core::image::encode_gray_png(640, (gray.len() / 640) as u32, &gray),
        )
        .unwrap();
        let listed: Vec<String> = (1..=10)
            .filter_map(|i| m.catalog_entry(vref, startup, i).ok())
            .map(|e| e.name)
            .collect();
        panic!(
            "Expander made nothing in Startup Items ({listed:?}); the screen is in {}",
            shot.display()
        );
    };
    let items: Vec<mac_classic::mac2::CatalogEntry> = (1..=10)
        .filter_map(|i| m.catalog_entry(vref, unstuffed.id, i).ok())
        .collect();
    let names: Vec<Vec<u8>> = items
        .iter()
        .map(|e| e.name.chars().map(|c| c as u8).collect())
        .collect();
    assert_eq!(items.len(), 2, "{names:?}");
    let note = items.iter().find(|e| e.name == "Note").expect("Note");
    assert_eq!(
        (&note.file_type, &note.creator, note.data_len as usize),
        (b"TEXT", b"ttxt", text.len())
    );
    let cafe = mac_core::hfs_read::to_mac_roman("Café™").unwrap();
    let f = items
        .iter()
        .find(|e| e.name.chars().map(|c| c as u8).collect::<Vec<u8>>() == cafe)
        .expect("Café™");
    assert_eq!(
        (f.data_len as usize, f.rsrc_len as usize),
        (forked.data.len(), forked.rsrc.len())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The screen the Mac reports (`screen_size`, the status bar's readout) and
/// the frame it hands to the window follow a mode switch through the card's
/// driver in the same step, without a restart: 640x480 at 8 bits to
/// 1024x768 at 16 and at 32 bits (`cscSwitchMode`).
#[test]
fn the_reported_screen_follows_a_mode_switch_through_the_driver_at_once() {
    let Some(rom) = rom() else {
        return;
    };
    let mut m = MacIIci::new(rom.clone(), 8 << 20);
    assert!(m.install_card_sized("C", "anubus-gfx", 32 * 1024, Some((640, 480))));
    let regs = 0xFCC0_0000;
    let shown = |m: &MacIIci| {
        let f = m.color_frame().expect("the card's frame");
        assert!(f.vram.len() >= f.stride * f.height as usize);
        (m.screen_size(), (f.width, f.height), f.stride, f.depth)
    };
    let (_, card) = m.bus.nubus.video_card().expect("the card");
    let small = card.sp_id_of((640, 480)).expect("640x480");
    let big = u32::from(card.sp_id_of((1024, 768)).expect("1024x768"));
    // The driver's Open and cscSetMode, as its code writes the registers.
    assert!(m.bus.nubus.write8(regs + vreg::ACTIVE, small));
    assert!(m.bus.nubus.write8(regs + vreg::DEPTH, 8));
    assert_eq!(shown(&m), ((640, 480), (640, 480), 640, Depth::Bpp8));
    for (mode, stride, depth) in [(0x84u16, 2048, Depth::Bpp16), (0x85, 4096, Depth::Bpp24)] {
        let mut rec = [0u8; 12];
        rec[..2].copy_from_slice(&mode.to_be_bytes());
        rec[2..6].copy_from_slice(&big.to_be_bytes());
        for (i, b) in rec.iter().enumerate() {
            assert!(m.bus.nubus.write8(regs + vreg::MBOX + i as u32, *b));
        }
        assert!(m.bus.nubus.write8(regs + vreg::CALL, 10));
        assert_eq!(shown(&m), ((1024, 768), (1024, 768), stride, depth));
    }
    // A save state taken now comes back at that size and depth.
    let state = m.save_state();
    let mut again = MacIIci::new(rom, 8 << 20);
    assert!(again.install_card_sized("C", "anubus-gfx", 32 * 1024, Some((640, 480))));
    again.load_state(&state).expect("the state loads");
    assert_eq!(
        shown(&again),
        ((1024, 768), (1024, 768), 4096, Depth::Bpp24)
    );
}

/// The IIci with 24-bit addressing and its screen on the Anubus display in
/// millions of colours reaches the Finder (the user's configuration: the
/// colour depth Monitors saved, restored during the next start-up).
///
/// It used to stop while the extensions loaded, the top of the screen
/// filled with stripes: PC Exchange draws its start-up icon from a pixel map
/// made with NewPixMap, which copies the screen's, and the card's modes
/// declared `vpVersion` 4 (base address 32-bit clean). The copy, pointed at
/// a locked handle's 24-bit pointer, kept the 4, QuickDraw read `$A0xx_xxxx`
/// in 32-bit mode, and the bus error handler ran the stack down through low
/// memory into the card.
#[test]
fn the_iici_in_millions_with_24_bit_addressing_gets_past_an_extension_that_copies_the_screens_pixel_map(
) {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = rom() else {
        return;
    };
    let Ok(disk) = mac_core::fixtures::read(repo("disks/Quadra_2047MB_ID1.hda")) else {
        return;
    };
    if !disk.starts_with(b"MCSPARSE") {
        mac_core::fixtures::skip("disks/Quadra_2047MB_ID1.hda is not a sparse image");
        return;
    }
    let dir_scratch = mac_core::fixtures::ScratchDir::new("iici-millions");
    let dir = dir_scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let start = |pram: Option<[u8; 256]>| {
        let copy = dir.join("disk.hda");
        std::fs::write(&copy, &disk).unwrap();
        let mut m = MacIIci::new(rom.clone(), 8 << 20);
        assert!(m.install_card_sized("C", "anubus-gfx", 32 * 1024, Some((640, 480))));
        if let Some(p) = pram {
            m.set_pram(&p);
        }
        let img = mac_core::sparse::SparseImage::open(&copy).unwrap();
        m.bus
            .scsi
            .attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
        let mut frames = 0;
        while !m.finder_running() && frames < 8000 {
            m.step_frame();
            frames += 1;
        }
        run(&mut m, 300);
        m
    };
    // The main screen as QuickDraw has it: the pixel map's base address, row
    // bytes, version and pixel size, and the device's flags.
    let screen = |m: &MacIIci| {
        let gd = m.bus.l32(m.bus.l32(0x8A4));
        let pm = m.bus.l32(m.bus.l32(gd + 22));
        (
            m.bus.l32(pm),
            m.bus.l16(pm + 4) & 0x3FFF,
            m.bus.l16(pm + 14),
            m.bus.l16(pm + 32),
            m.bus.l16(gd + 20) & 0x0100,
        )
    };
    let mut first = start(None);
    assert!(first.finder_running(), "the first start");
    let mut pram = *first.pram();
    assert_eq!(&pram[0x0C..0x10], b"NuMc", "the ROM set up its PRAM");
    assert_eq!(pram[0x8A] & 0x20, 0, "24-bit addressing");
    // Slot $C's record ($46 + 8 for each slot from $9): the board ID, then
    // the depth mode Monitors saves. $85 is millions.
    let rec = 0x46 + 8 * (0xC - 0x9);
    assert_eq!(pram[rec..rec + 2], [0, 1], "the card's board ID");
    pram[rec + 2] = 0x85;
    let mut second = start(Some(pram));
    // The size is the card's 640x480 unless the disk this copy was made of
    // has a size saved for the card (the system then switches to it while
    // it starts): the test is about the depth, at whichever size.
    let card = second.bus.nubus.video_card().expect("the card").1;
    let (w, h) = card.size();
    assert_eq!(card.depth(), Depth::Bpp24);
    assert!((w, h) == (640, 480) || card.switches > 0, "{w}x{h}");
    assert!(
        second.finder_running(),
        "the start in millions stopped before the Finder"
    );
    assert_eq!(second.fault(), None);
    assert_eq!(
        screen(&second),
        (0xC000_0000, 4 * w as u16, 0, 32, 0x0100),
        "base, row bytes, pmVersion, pixel size, the device's 32-bit flag"
    );
    assert_eq!(second.screen_size(), (w, h));
    // The Finder's desktop is on the card: the menu bar's white first row.
    let px = picture(&second);
    let w = w as usize;
    assert_eq!(px.len(), w * h as usize);
    assert!(px[8 * w + w / 2..8 * w + w / 2 + 80]
        .iter()
        .all(|p| *p == 0xFF_FFFF));
    let _ = std::fs::remove_dir_all(&dir);
}

/// With the on-board video's monitor left connected the IIci has two
/// screens under System 7.0.1: the RBV's 640x480 with the menu bar and the
/// Anubus display's 1024x768, each a `GDevice` with its own driver.
#[test]
fn the_iici_has_two_screens_with_the_on_board_video_beside_the_anubus_display() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(repo("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    let mut m = MacIIci::new(rom, 8 << 20);
    assert!(m.install_card_sized("D", "anubus-gfx", 32 * 1024, Some((1024, 768))));
    m.keep_onboard_video();
    m.bus.scsi.attach_disk(0, hda);
    run(&mut m, 6000);
    assert!(m.finder_running());
    assert!(!m.cpu.halted && m.fault().is_none());
    let screens = m.screens();
    assert_eq!(screens.len(), 2, "{screens:x?}");
    let on_board = screens
        .iter()
        .find(|s| s.1 == [0, 0, 480, 640])
        .unwrap_or_else(|| panic!("no 640x480 main screen: {screens:x?}"));
    let card = screens
        .iter()
        .find(|s| s.0 .1 == 0xD000_0000)
        .unwrap_or_else(|| panic!("no screen on the card: {screens:x?}"));
    assert_ne!(on_board.0 .0, card.0 .0, "two drivers");
    let [top, left, bottom, right] = card.1;
    assert_eq!(
        (bottom - top, right - left, card.0 .2, card.0 .3),
        (768, 1024, 128, 1),
        "the card's screen: {screens:x?}"
    );
    // System 7.0.1 has no Display Manager to place a screen it has no
    // 'scrn' entry for: the card's rectangle starts at (0, 0) like the
    // main screen's until Monitors arranges the two.
    assert_eq!((top, left), (0, 0), "{screens:x?}");
    let (_, c) = m.bus.nubus.video_card().expect("the card");
    assert_eq!((c.size(), c.opens), ((1024, 768), 1));
    assert_eq!(m.screen_size(), (640, 480), "the machine's picture");
}

/// Clean installs from the System Software collection, made in this
/// emulator (docs/storage-and-hfs.md, "Blank disks and the System 7.5.3
/// Installer"): System
/// 7.5.3 from its installer onto a blank 80 MB disk, and the same disk
/// after the System 7.5.5 Update. Each starts the IIci on its own with the
/// chime, reaches the Finder, and Special > Shut Down ends at the
/// switch-off message. The image is read into memory: nothing is written
/// back to it.
#[test]
fn clean_installs_of_system_7_5_start_the_iici_on_their_own_and_shut_down() {
    use mac_core::sysver::{boot_system, BootSystem, Version};
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = rom() else {
        return;
    };
    let dir = "disks/Macintosh/System Software (extracted)/Installed Base Images";
    for (file, want) in [
        ("System 7.5.3 - IIci 80MB.hda", Version::new(7, 5, 3)),
        ("System 7.5.5 - IIci 80MB.hda", Version::new(7, 5, 5)),
    ] {
        let Ok(disk) = mac_core::fixtures::read(repo(&format!("{dir}/{file}"))) else {
            continue;
        };
        assert_eq!(boot_system(&disk), Some(BootSystem::Hfs(want)), "{file}");
        let mut m = MacIIci::new(rom.clone(), 8 << 20);
        m.bus.scsi.attach_disk(0, disk);

        // The chime, in the first four seconds.
        let (mut loud, mut audio) = (0, Vec::new());
        for _ in 0..240 {
            m.step_frame();
            audio.clear();
            m.drain_audio(&mut audio);
            if audio.iter().any(|s| s.unsigned_abs() > 2000) {
                loud += 1;
            }
        }
        assert!(loud >= 10, "{file}: the chime ({loud} loud frames)");

        let mut frames = 240;
        while !m.finder_running() && frames < 8000 {
            m.step_frame();
            frames += 1;
        }
        assert!(
            m.finder_running(),
            "{file}: no Finder after {frames} frames"
        );
        let vols = m.mounted_volumes();
        assert!(
            vols.iter().any(|(n, _)| n == "Macintosh HD"),
            "{file}: {vols:?}"
        );
        // The Finder opens its windows (and on a first start builds its
        // desktop file) before it takes a click in the menu bar.
        run(&mut m, 3000);

        // Special (the fifth menu) > Shut Down (its last item).
        point_at(&mut m, 231, 9);
        m.mouse_button(true);
        run(&mut m, 10);
        point_at(&mut m, 250, 139);
        m.mouse_button(false);
        let dark = |m: &MacIIci, x0: usize, y0: usize, x1: usize, y1: usize| {
            let mut px = Vec::new();
            m.color_frame().expect("the RBV's frame").to_xrgb(&mut px);
            let n = (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .filter(|&(x, y)| px[y * 640 + x] & 0xFF < 0x80)
                .count();
            n as f64 / ((x1 - x0) * (y1 - y0)) as f64
        };
        let mut frames = 0;
        while dark(&m, 0, 260, 640, 480) < 0.95 && frames < 2400 {
            run(&mut m, 30);
            frames += 30;
        }
        assert!(
            dark(&m, 0, 260, 640, 480) > 0.95,
            "{file}: the black screen after {frames} frames"
        );
        let mut frames = 0;
        while dark(&m, 110, 100, 460, 180) > 0.2 && frames < 1200 {
            run(&mut m, 30);
            frames += 30;
        }
        assert!(
            dark(&m, 110, 100, 460, 180) < 0.2,
            "{file}: the switch-off message ({:.2} dark after {frames} frames)",
            dark(&m, 110, 100, 460, 180)
        );
        assert!(!m.cpu.halted && m.fault().is_none(), "{file}");
    }
}

/// Steer the pointer (low memory `$830` Mouse: v, h) to (x, y) by small
/// moves (the Mac OS accelerates fast ones).
fn point_at(m: &mut MacIIci, x: i16, y: i16) {
    for _ in 0..800 {
        let off = m.cpu.mmu.test(&mut m.bus, 0, 5, false).1.phys as usize;
        let w = |a: usize| i16::from_be_bytes([m.bus.ram[off + a], m.bus.ram[off + a + 1]]);
        let (dx, dy) = (x - w(0x832), y - w(0x830));
        if dx == 0 && dy == 0 {
            break;
        }
        let step = |d: i16| d.signum() * if d.abs() > 24 { 4 } else { 1 };
        m.mouse_move(step(dx), step(dy));
        run(m, 2);
    }
    run(m, 10);
}
